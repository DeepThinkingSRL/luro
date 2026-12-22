//! Pure-Rust Non-Blocking UDP / LAN / Direct-IP Co-Op Multiplayer Engine (`luro-net`).
//!
//! Features:
//! - Zero external server or heavy async runtime dependencies (`std::net::UdpSocket`)
//! - Host / Client authoritative Co-Op session (`NetSession::host`, `NetSession::join`)
//! - 30 Hz world snapshots (player transforms, yaw, HP, score, boss HP) with smooth exponential interpolation
//! - Remote Co-Op combat damage replication (`CoopDamageEvent`) so players fight bosses together!

pub mod match_server;
pub mod platform_api;
pub mod ws;

pub use match_server::{
    AuthoritativeMatchServer, CcgLanBrowser, CcgLanRoomInfo, HostPrivateRoomConfig, LiveMatchHost,
    LiveMatchRoom, MatchRoomConfig, CCG_LAN_DISCOVERY_PORT,
};
pub use platform_api::{
    ContentManifestDto, MatchmakingTicketDto, PlatformApiClient, PlayerProfileDto,
    PurchaseRequestDto, PurchaseResultDto, RemotePackEntryDto,
};
pub use ws::{
    accept_ws_handshake, compute_websocket_accept, decode_ws_frame, decode_ws_frame_try,
    encode_ws_frame, AsyncMatchWsClient, ClientNetEvent, ClientWireMessage, MatchWsClient,
    ReconnectPolicy, ServerWireMessage, WsClientIntent, WsConnState, WsFrame, WsOpcode,
};

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};
use thiserror::Error;

const PROTOCOL_VERSION: u16 = 1;
const SNAPSHOT_INTERVAL_SECS: f32 = 1.0 / 30.0;
const PEER_TIMEOUT_SECS: u64 = 10;
pub const LAN_DISCOVERY_PORT: u16 = 7778;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("Network I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid network address '{0}'")]
    InvalidAddress(String),
    #[error("Packet serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkRole {
    Offline,
    Host,
    Client,
}

/// Optional CLI/Editor startup mode for standalone Co-Op sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetLaunchMode {
    Offline,
    Host { bind_addr: String },
    Join { server_addr: String },
}

/// Replicated player state exchanged at 30 Hz between Host and Clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetPlayerState {
    pub peer_id: u32,
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub score: u32,
    pub attacking: bool,
    pub color: [f32; 3],
}

impl Default for NetPlayerState {
    fn default() -> Self {
        Self {
            peer_id: 0,
            name: "Player".into(),
            position: [0.0, 0.85, 0.0],
            yaw: 0.0,
            hp: 100.0,
            max_hp: 100.0,
            score: 0,
            attacking: false,
            color: [0.22, 0.74, 0.97],
        }
    }
}

/// Distinct hero tint palette for Co-Op teammates (`peer_id` 0..7).
pub fn coop_color_for_peer(peer_id: u32) -> [f32; 3] {
    match peer_id % 6 {
        0 => [0.22, 0.74, 0.97], // Host: Cyan
        1 => [0.20, 0.86, 0.56], // P2: Emerald
        2 => [0.98, 0.72, 0.20], // P3: Gold
        3 => [0.88, 0.36, 0.92], // P4: Magenta
        4 => [1.00, 0.44, 0.32], // P5: Coral
        _ => [0.64, 0.58, 1.00], // P6: Violet
    }
}

/// Replicated Enemy / Boss state synchronized authoritatively from Host to Clients at 30 Hz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetEnemyState {
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub hp: f32,
    pub alive: bool,
}

/// Replicated active projectile snapshot synchronized from Host to Clients.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetProjectileState {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
}

/// Discovered local-network Co-Op session returned by `LanBrowser`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanDiscoveredHost {
    pub host_name: String,
    pub scene_name: String,
    pub connect_addr: String,
    pub player_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WireEnvelope {
    v: u16,
    packet: NetPacket,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NetPacket {
    JoinRequest {
        player_name: String,
    },
    JoinAccepted {
        assigned_peer_id: u32,
        host_scene: String,
    },
    PlayerInputUpdate(NetPlayerState),
    WorldSnapshot {
        tick: u64,
        players: Vec<NetPlayerState>,
        shared_score: u32,
        enemies_defeated: u32,
        boss_hp: Option<f32>,
        #[serde(default)]
        enemies: Vec<NetEnemyState>,
        #[serde(default)]
        projectiles: Vec<NetProjectileState>,
    },
    CoopDamageEvent {
        peer_id: u32,
        world_pos: [f32; 3],
        damage: f32,
    },
    LanDiscover,
    LanBeacon {
        host_name: String,
        scene_name: String,
        game_port: u16,
        player_count: u32,
    },
    Leave {
        peer_id: u32,
    },
}

/// Events surfaced to `LuroRuntime` / `LuroEditorApp` each tick from network replication.
#[derive(Debug, Clone, Default)]
pub struct NetSyncEvents {
    /// Incoming Co-Op melee/projectile damage events reported by remote teammates (processed on Host).
    pub incoming_damage: Vec<([f32; 3], f32)>,
    /// Authoritative shared score received from Host (on Client).
    pub authoritative_score: Option<u32>,
    /// Authoritative enemies defeated count received from Host (on Client).
    pub authoritative_enemies_defeated: Option<u32>,
    /// Authoritative boss HP received from Host (on Client).
    pub authoritative_boss_hp: Option<f32>,
    /// Authoritative enemy transforms & HP received from Host (on Client).
    pub authoritative_enemies: Option<Vec<NetEnemyState>>,
    /// Authoritative active projectiles received from Host (on Client).
    pub authoritative_projectiles: Option<Vec<NetProjectileState>>,
    /// Human-readable connection notifications (peer joined/left/connected).
    pub notifications: Vec<String>,
}

struct RemotePeerTrack {
    addr: Option<SocketAddr>,
    target: NetPlayerState,
    smoothed: NetPlayerState,
    last_seen: Instant,
}

/// Non-blocking UDP Co-Op session supporting both `Host` (authoritative) and `Client` roles.
pub struct NetSession {
    role: NetworkRole,
    socket: UdpSocket,
    discovery_socket: Option<UdpSocket>,
    local_peer_id: u32,
    local_name: String,
    scene_name: String,
    server_addr: Option<SocketAddr>,
    handshake_complete: bool,
    next_peer_id: u32,
    tick: u64,
    send_accum: f32,
    beacon_accum: f32,
    join_retry_accum: f32,
    peers: HashMap<u32, RemotePeerTrack>,
    addr_to_peer: HashMap<SocketAddr, u32>,
}

impl NetSession {
    /// Starts an authoritative Co-Op Host listening on `bind_addr` (e.g. `"0.0.0.0:7777"` or `"127.0.0.1:0"`).
    pub fn host(
        bind_addr: &str,
        host_name: impl Into<String>,
        scene_name: impl Into<String>,
    ) -> Result<Self, NetError> {
        let socket = UdpSocket::bind(bind_addr)?;
        socket.set_nonblocking(true)?;
        let _ = socket.set_broadcast(true);
        let is_loopback = socket.local_addr().map(|a| a.ip().is_loopback()).unwrap_or(false);
        // Optional LAN Discovery listener on UDP 7778 (only for non-loopback LAN hosts)
        let discovery_socket = if is_loopback {
            None
        } else {
            UdpSocket::bind(("0.0.0.0", LAN_DISCOVERY_PORT))
                .ok()
                .and_then(|s| {
                    s.set_nonblocking(true).ok()?;
                    let _ = s.set_broadcast(true);
                    Some(s)
                })
        };
        Ok(Self {
            role: NetworkRole::Host,
            socket,
            discovery_socket,
            local_peer_id: 0,
            local_name: host_name.into(),
            scene_name: scene_name.into(),
            server_addr: None,
            handshake_complete: true,
            next_peer_id: 1,
            tick: 0,
            send_accum: 0.0,
            beacon_accum: 0.0,
            join_retry_accum: 0.0,
            peers: HashMap::new(),
            addr_to_peer: HashMap::new(),
        })
    }

    /// Connects as a Co-Op Client to a Host at `server_addr` (e.g. `"127.0.0.1:7777"`).
    pub fn join(server_addr: &str, player_name: impl Into<String>) -> Result<Self, NetError> {
        let parsed: SocketAddr = server_addr
            .parse()
            .map_err(|_| NetError::InvalidAddress(server_addr.to_string()))?;
        let local_bind = if parsed.ip().is_loopback() {
            "127.0.0.1:0"
        } else {
            "0.0.0.0:0"
        };
        let socket = UdpSocket::bind(local_bind)?;
        socket.set_nonblocking(true)?;

        let name = player_name.into();
        let session = Self {
            role: NetworkRole::Client,
            socket,
            discovery_socket: None,
            local_peer_id: 0,
            local_name: name.clone(),
            scene_name: String::new(),
            server_addr: Some(parsed),
            handshake_complete: false,
            next_peer_id: 1,
            tick: 0,
            send_accum: 0.0,
            beacon_accum: 0.0,
            join_retry_accum: 0.0,
            peers: HashMap::new(),
            addr_to_peer: HashMap::new(),
        };
        session.send_packet(parsed, &NetPacket::JoinRequest { player_name: name });
        Ok(session)
    }

    pub fn role(&self) -> NetworkRole {
        self.role
    }

    pub fn local_peer_id(&self) -> u32 {
        self.local_peer_id
    }

    pub fn is_connected(&self) -> bool {
        self.handshake_complete
    }

    pub fn local_addr(&self) -> Result<SocketAddr, NetError> {
        Ok(self.socket.local_addr()?)
    }

    pub fn remote_peer_count(&self) -> usize {
        self.peers.len()
    }

    pub fn status_summary(&self) -> String {
        match self.role {
            NetworkRole::Offline => "Offline".into(),
            NetworkRole::Host => {
                let port = self.socket.local_addr().map(|a| a.port()).unwrap_or(7777);
                format!("HOST :{port} ({} jug.)", self.peers.len() + 1)
            }
            NetworkRole::Client => {
                if self.handshake_complete {
                    format!("CO-OP #{} ({} jug.)", self.local_peer_id, self.peers.len() + 1)
                } else {
                    "Conectando...".into()
                }
            }
        }
    }

    /// Sends a Co-Op attack hit event to the Host so remote teammates can damage enemies/bosses together.
    pub fn send_coop_damage(&self, world_pos: [f32; 3], damage: f32) {
        if self.role == NetworkRole::Client && self.handshake_complete {
            if let Some(srv) = self.server_addr {
                self.send_packet(
                    srv,
                    &NetPacket::CoopDamageEvent {
                        peer_id: self.local_peer_id,
                        world_pos,
                        damage,
                    },
                );
            }
        }
    }

    /// Sends graceful disconnect notification to connected peers.
    pub fn disconnect(&self) {
        let pkt = NetPacket::Leave {
            peer_id: self.local_peer_id,
        };
        match self.role {
            NetworkRole::Client => {
                if let Some(srv) = self.server_addr {
                    self.send_packet(srv, &pkt);
                }
            }
            NetworkRole::Host => {
                for track in self.peers.values() {
                    if let Some(addr) = track.addr {
                        self.send_packet(addr, &pkt);
                    }
                }
            }
            NetworkRole::Offline => {}
        }
    }

    /// Returns smoothly interpolated remote Co-Op player avatars for rendering at 60–144 FPS.
    pub fn interpolated_remote_players(&self) -> Vec<NetPlayerState> {
        let mut list: Vec<NetPlayerState> = self.peers.values().map(|p| p.smoothed.clone()).collect();
        list.sort_by_key(|p| p.peer_id);
        list
    }

    /// Polls all pending non-blocking UDP packets, advances interpolation, and transmits 30 Hz updates.
    pub fn poll_and_sync(
        &mut self,
        dt: f32,
        local_state: NetPlayerState,
        shared_score: u32,
        enemies_defeated: u32,
        boss_hp: Option<f32>,
    ) -> NetSyncEvents {
        self.poll_and_sync_full(
            dt,
            local_state,
            shared_score,
            enemies_defeated,
            boss_hp,
            &[],
            &[],
        )
    }

    /// Full 30 Hz authoritative Co-Op sync including replicated enemies, projectiles, and LAN Discovery beacons.
    #[allow(clippy::too_many_arguments)]
    pub fn poll_and_sync_full(
        &mut self,
        dt: f32,
        mut local_state: NetPlayerState,
        shared_score: u32,
        enemies_defeated: u32,
        boss_hp: Option<f32>,
        host_enemies: &[NetEnemyState],
        host_projectiles: &[NetProjectileState],
    ) -> NetSyncEvents {
        let mut events = NetSyncEvents::default();
        local_state.peer_id = self.local_peer_id;
        if local_state.name.is_empty() {
            local_state.name = self.local_name.clone();
        }
        local_state.color = coop_color_for_peer(self.local_peer_id);

        // 1. Drain all pending UDP datagrams on main game socket + LAN discovery socket
        let mut buf = [0u8; 8192];
        for _ in 0..64 {
            match self.socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    if let Ok(env) = serde_json::from_slice::<WireEnvelope>(&buf[..len]) {
                        if env.v == PROTOCOL_VERSION {
                            self.handle_packet(src, env.packet, &mut events);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        if self.role == NetworkRole::Host {
            let mut discover_requesters = Vec::new();
            if let Some(dsock) = &self.discovery_socket {
                for _ in 0..16 {
                    match dsock.recv_from(&mut buf) {
                        Ok((len, src)) => {
                            if let Ok(env) = serde_json::from_slice::<WireEnvelope>(&buf[..len]) {
                                if env.v == PROTOCOL_VERSION && matches!(env.packet, NetPacket::LanDiscover) {
                                    discover_requesters.push(src);
                                }
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => break,
                    }
                }
            }
            for src in discover_requesters {
                self.send_lan_beacon(src, true);
            }
        }

        // 2. Smoothly interpolate remote players toward latest received snapshot target
        let alpha = (1.0 - (-dt.clamp(0.0, 0.1) * 16.0).exp()).clamp(0.0, 1.0);
        for track in self.peers.values_mut() {
            let cur = Vec3::from_array(track.smoothed.position);
            let dst = Vec3::from_array(track.target.position);
            let next = if cur.distance_squared(dst) > 64.0 {
                dst
            } else {
                cur.lerp(dst, alpha)
            };
            track.smoothed.position = next.to_array();
            track.smoothed.yaw = lerp_angle(track.smoothed.yaw, track.target.yaw, alpha);
            track.smoothed.hp = track.target.hp;
            track.smoothed.max_hp = track.target.max_hp;
            track.smoothed.score = track.target.score;
            track.smoothed.attacking = track.target.attacking;
            track.smoothed.name = track.target.name.clone();
            track.smoothed.color = track.target.color;
        }

        // 3. Prune stale disconnected peers
        let now = Instant::now();
        let timeout = Duration::from_secs(PEER_TIMEOUT_SECS);
        let stale: Vec<u32> = self
            .peers
            .iter()
            .filter(|(_, t)| now.duration_since(t.last_seen) > timeout)
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some(removed) = self.peers.remove(&id) {
                if let Some(addr) = removed.addr {
                    self.addr_to_peer.remove(&addr);
                }
                events
                    .notifications
                    .push(format!("Co-Op: {} se desconectó (timeout)", removed.target.name));
            }
        }

        // 4. Rate-limited 30 Hz transmission
        self.send_accum += dt;
        match self.role {
            NetworkRole::Host => {
                self.beacon_accum += dt;
                if self.beacon_accum >= 1.2 {
                    self.beacon_accum = 0.0;
                    if let Ok(bcast) = format!("255.255.255.255:{LAN_DISCOVERY_PORT}").parse() {
                        self.send_lan_beacon(bcast, true);
                    }
                }
                if self.send_accum >= SNAPSHOT_INTERVAL_SECS {
                    self.send_accum = 0.0;
                    self.tick = self.tick.wrapping_add(1);
                    let mut all_players = Vec::with_capacity(self.peers.len() + 1);
                    all_players.push(local_state);
                    for track in self.peers.values() {
                        all_players.push(track.target.clone());
                    }
                    let snap = NetPacket::WorldSnapshot {
                        tick: self.tick,
                        players: all_players,
                        shared_score,
                        enemies_defeated,
                        boss_hp,
                        enemies: host_enemies.iter().take(24).cloned().collect(),
                        projectiles: host_projectiles.iter().take(24).cloned().collect(),
                    };
                    let addrs: Vec<SocketAddr> =
                        self.peers.values().filter_map(|t| t.addr).collect();
                    for addr in addrs {
                        self.send_packet(addr, &snap);
                    }
                }
            }
            NetworkRole::Client => {
                if let Some(srv) = self.server_addr {
                    if !self.handshake_complete {
                        self.join_retry_accum += dt;
                        if self.join_retry_accum >= 0.4 {
                            self.join_retry_accum = 0.0;
                            self.send_packet(
                                srv,
                                &NetPacket::JoinRequest {
                                    player_name: self.local_name.clone(),
                                },
                            );
                        }
                    } else if self.send_accum >= SNAPSHOT_INTERVAL_SECS {
                        self.send_accum = 0.0;
                        self.send_packet(srv, &NetPacket::PlayerInputUpdate(local_state));
                    }
                }
            }
            NetworkRole::Offline => {}
        }

        events
    }

    fn handle_packet(&mut self, src: SocketAddr, packet: NetPacket, events: &mut NetSyncEvents) {
        let now = Instant::now();
        match (self.role, packet) {
            (NetworkRole::Host, NetPacket::JoinRequest { player_name }) => {
                let peer_id = if let Some(&existing) = self.addr_to_peer.get(&src) {
                    existing
                } else {
                    let id = self.next_peer_id;
                    self.next_peer_id += 1;
                    self.addr_to_peer.insert(src, id);
                    let init_state = NetPlayerState {
                        peer_id: id,
                        name: player_name.clone(),
                        color: coop_color_for_peer(id),
                        ..NetPlayerState::default()
                    };
                    self.peers.insert(
                        id,
                        RemotePeerTrack {
                            addr: Some(src),
                            target: init_state.clone(),
                            smoothed: init_state,
                            last_seen: now,
                        },
                    );
                    events
                        .notifications
                        .push(format!("Co-Op: {} se unió como Jugador #{}", player_name, id));
                    id
                };
                self.send_packet(
                    src,
                    &NetPacket::JoinAccepted {
                        assigned_peer_id: peer_id,
                        host_scene: self.scene_name.clone(),
                    },
                );
            }
            (NetworkRole::Host, NetPacket::PlayerInputUpdate(mut st)) => {
                if let Some(&peer_id) = self.addr_to_peer.get(&src) {
                    st.peer_id = peer_id;
                    st.color = coop_color_for_peer(peer_id);
                    if let Some(track) = self.peers.get_mut(&peer_id) {
                        track.target = st;
                        track.last_seen = now;
                    }
                }
            }
            (
                NetworkRole::Host,
                NetPacket::CoopDamageEvent {
                    world_pos, damage, ..
                },
            ) => {
                if self.addr_to_peer.contains_key(&src) {
                    events
                        .incoming_damage
                        .push((world_pos, damage.clamp(1.0, 250.0)));
                }
            }
            (NetworkRole::Host, NetPacket::LanDiscover) => {
                self.send_lan_beacon(src, false);
            }
            (NetworkRole::Host, NetPacket::Leave { peer_id }) => {
                if let Some(removed) = self.peers.remove(&peer_id) {
                    if let Some(addr) = removed.addr {
                        self.addr_to_peer.remove(&addr);
                    }
                    events
                        .notifications
                        .push(format!("Co-Op: {} salió de la partida", removed.target.name));
                }
            }
            (
                NetworkRole::Client,
                NetPacket::JoinAccepted {
                    assigned_peer_id,
                    host_scene,
                },
            ) => {
                self.local_peer_id = assigned_peer_id;
                self.scene_name = host_scene.clone();
                if !self.handshake_complete {
                    self.handshake_complete = true;
                    events.notifications.push(format!(
                        "Conectado a Co-Op ({}) como Jugador #{}",
                        host_scene, assigned_peer_id
                    ));
                }
            }
            (
                NetworkRole::Client,
                NetPacket::WorldSnapshot {
                    players,
                    shared_score,
                    enemies_defeated,
                    boss_hp,
                    enemies,
                    projectiles,
                    ..
                },
            ) => {
                events.authoritative_score = Some(shared_score);
                events.authoritative_enemies_defeated = Some(enemies_defeated);
                events.authoritative_boss_hp = boss_hp;
                events.authoritative_enemies = Some(enemies);
                events.authoritative_projectiles = Some(projectiles);

                let mut seen_ids = Vec::with_capacity(players.len());
                for p in players {
                    if p.peer_id == self.local_peer_id {
                        continue;
                    }
                    seen_ids.push(p.peer_id);
                    if let Some(track) = self.peers.get_mut(&p.peer_id) {
                        track.target = p;
                        track.last_seen = now;
                    } else {
                        self.peers.insert(
                            p.peer_id,
                            RemotePeerTrack {
                                addr: None,
                                target: p.clone(),
                                smoothed: p,
                                last_seen: now,
                            },
                        );
                    }
                }
                self.peers.retain(|id, _| seen_ids.contains(id));
            }
            (NetworkRole::Client, NetPacket::Leave { .. }) => {
                self.peers.clear();
                self.handshake_complete = false;
                events
                    .notifications
                    .push("Co-Op: el Host cerró la sesión".into());
            }
            _ => {}
        }
    }

    fn send_lan_beacon(&self, target: SocketAddr, use_discovery_sock: bool) {
        let game_port = self.socket.local_addr().map(|a| a.port()).unwrap_or(7777);
        let pkt = NetPacket::LanBeacon {
            host_name: self.local_name.clone(),
            scene_name: self.scene_name.clone(),
            game_port,
            player_count: (self.peers.len() + 1) as u32,
        };
        let env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: pkt,
        };
        if let Ok(bytes) = serde_json::to_vec(&env) {
            if use_discovery_sock {
                if let Some(dsock) = &self.discovery_socket {
                    let _ = dsock.send_to(&bytes, target);
                    return;
                }
            }
            let _ = self.socket.send_to(&bytes, target);
        }
    }

    fn send_packet(&self, target: SocketAddr, packet: &NetPacket) {
        let env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: packet.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&env) {
            let _ = self.socket.send_to(&bytes, target);
        }
    }
}

/// Non-blocking UDP LAN Server Browser that discovers active Luro Co-Op hosts on the local network.
pub struct LanBrowser {
    socket: UdpSocket,
    loopback_socket: Option<UdpSocket>,
    discovered: HashMap<String, (LanDiscoveredHost, Instant)>,
}

impl LanBrowser {
    pub fn new() -> Result<Self, NetError> {
        let socket = UdpSocket::bind("0.0.0.0:0")
            .or_else(|_| UdpSocket::bind("127.0.0.1:0"))?;
        socket.set_nonblocking(true)?;
        let _ = socket.set_broadcast(true);
        let loopback_socket = UdpSocket::bind("127.0.0.1:0").ok().and_then(|s| {
            s.set_nonblocking(true).ok()?;
            Some(s)
        });
        Ok(Self {
            socket,
            loopback_socket,
            discovered: HashMap::new(),
        })
    }

    /// Broadcasts a `LanDiscover` probe to LAN (`255.255.255.255:7778`) and local default ports (`7777`, `7778`).
    pub fn scan_now(&self) {
        let env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: NetPacket::LanDiscover,
        };
        if let Ok(bytes) = serde_json::to_vec(&env) {
            if let Ok(addr) = format!("255.255.255.255:{LAN_DISCOVERY_PORT}").parse::<SocketAddr>() {
                let _ = self.socket.send_to(&bytes, addr);
            }
            let local_sock = self.loopback_socket.as_ref().unwrap_or(&self.socket);
            for addr_str in [
                format!("127.0.0.1:{LAN_DISCOVERY_PORT}"),
                "127.0.0.1:7777".to_string(),
            ] {
                if let Ok(addr) = addr_str.parse::<SocketAddr>() {
                    let _ = local_sock.send_to(&bytes, addr);
                }
            }
        }
    }

    /// Sends a direct `LanDiscover` probe to a specific address (useful for custom ports or tests).
    pub fn probe_addr(&self, addr: SocketAddr) -> Result<(), NetError> {
        let env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: NetPacket::LanDiscover,
        };
        let bytes = serde_json::to_vec(&env)?;
        let sock = if addr.ip().is_loopback() {
            self.loopback_socket.as_ref().unwrap_or(&self.socket)
        } else {
            &self.socket
        };
        sock.send_to(&bytes, addr)?;
        Ok(())
    }

    /// Polls incoming `LanBeacon` replies and returns active hosts seen in the last 6 seconds.
    pub fn poll(&mut self) -> Vec<LanDiscoveredHost> {
        let mut buf = [0u8; 2048];
        let now = Instant::now();
        let mut incoming = Vec::new();
        for sock in std::iter::once(&self.socket).chain(self.loopback_socket.iter()) {
            for _ in 0..32 {
                match sock.recv_from(&mut buf) {
                    Ok((len, src)) => {
                        if let Ok(env) = serde_json::from_slice::<WireEnvelope>(&buf[..len]) {
                            if env.v == PROTOCOL_VERSION {
                                if let NetPacket::LanBeacon {
                                    host_name,
                                    scene_name,
                                    game_port,
                                    player_count,
                                } = env.packet
                                {
                                    incoming.push((src.ip(), host_name, scene_name, game_port, player_count));
                                }
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
        for (ip, host_name, scene_name, game_port, player_count) in incoming {
            let connect_addr = format!("{ip}:{game_port}");
            self.discovered.insert(
                connect_addr.clone(),
                (
                    LanDiscoveredHost {
                        host_name,
                        scene_name,
                        connect_addr,
                        player_count,
                    },
                    now,
                ),
            );
        }
        let max_age = Duration::from_secs(6);
        self.discovered
            .retain(|_, (_, seen)| now.duration_since(*seen) <= max_age);
        let mut list: Vec<LanDiscoveredHost> = self
            .discovered
            .values()
            .map(|(h, _)| h.clone())
            .collect();
        list.sort_by(|a, b| a.connect_addr.cmp(&b.connect_addr));
        list
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let mut diff = (b - a) % std::f32::consts::TAU;
    if diff > std::f32::consts::PI {
        diff -= std::f32::consts::TAU;
    } else if diff < -std::f32::consts::PI {
        diff += std::f32::consts::TAU;
    }
    a + diff * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn protocol_envelope_and_angle_interpolation_work_deterministically() {
        let env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: NetPacket::WorldSnapshot {
                tick: 42,
                players: vec![NetPlayerState {
                    peer_id: 1,
                    name: "AllyAlpha".into(),
                    position: [6.0, 0.85, 3.0],
                    yaw: 1.2,
                    hp: 95.0,
                    max_hp: 100.0,
                    score: 450,
                    attacking: true,
                    color: coop_color_for_peer(1),
                }],
                shared_score: 450,
                enemies_defeated: 4,
                boss_hp: Some(220.0),
                enemies: vec![],
                projectiles: vec![],
            },
        };
        let bytes = serde_json::to_vec(&env).expect("serialize wire envelope");
        assert!(bytes.len() < 1200, "UDP snapshot fits cleanly in single MTU");
        let decoded: WireEnvelope = serde_json::from_slice(&bytes).expect("decode envelope");
        assert_eq!(decoded.v, PROTOCOL_VERSION);
        match decoded.packet {
            NetPacket::WorldSnapshot {
                tick,
                players,
                shared_score,
                boss_hp,
                ..
            } => {
                assert_eq!(tick, 42);
                assert_eq!(shared_score, 450);
                assert_eq!(boss_hp, Some(220.0));
                assert_eq!(players[0].name, "AllyAlpha");
            }
            other => panic!("unexpected packet: {other:?}"),
        }

        // Angle wrap-around interpolation across +/- PI
        let ang = lerp_angle(3.0, -3.0, 0.5);
        assert!(ang.abs() > 3.0, "should interpolate shortest arc across PI, got {ang}");
        assert_ne!(coop_color_for_peer(0), coop_color_for_peer(1));
    }

    #[test]
    fn host_and_two_clients_sync_movement_score_and_coop_damage() {
        let mut host =
            NetSession::host("127.0.0.1:0", "HostHero", "LuroChronicles").expect("bind host");
        let host_sa = host.local_addr().expect("host addr");
        let host_addr = host_sa.to_string();

        // Probe whether OS firewall / sandbox permits local UDP loopback delivery.
        if let (Ok(probe_rx), Ok(probe_tx)) = (
            UdpSocket::bind("127.0.0.1:0"),
            UdpSocket::bind("127.0.0.1:0"),
        ) {
            let _ = probe_rx.set_read_timeout(Some(Duration::from_millis(30)));
            if let Ok(rx_addr) = probe_rx.local_addr() {
                let mut pbuf = [0u8; 16];
                if probe_tx.send_to(b"luro_probe", rx_addr).is_err()
                    || probe_rx.recv_from(&mut pbuf).is_err()
                {
                    return;
                }
            }
        }

        let mut client1 = NetSession::join(&host_addr, "AllyAlpha").expect("join client1");
        let mut client2 = NetSession::join(&host_addr, "AllyBeta").expect("join client2");

        let host_pos = NetPlayerState {
            name: "HostHero".into(),
            position: [1.0, 0.85, -2.0],
            yaw: 0.4,
            ..NetPlayerState::default()
        };
        let c1_pos = NetPlayerState {
            name: "AllyAlpha".into(),
            position: [6.0, 0.85, 3.0],
            yaw: 1.2,
            ..NetPlayerState::default()
        };
        let c2_pos = NetPlayerState {
            name: "AllyBeta".into(),
            position: [-4.0, 0.85, 5.0],
            yaw: -0.8,
            ..NetPlayerState::default()
        };

        let mut host_received_damage = 0.0_f32;
        let mut c1_saw_score = 0_u32;
        let mut c2_saw_boss_hp: Option<f32> = None;

        for step in 0..25 {
            let h_ev = host.poll_and_sync(0.04, host_pos.clone(), 450, 4, Some(220.0));
            for (_pos, dmg) in h_ev.incoming_damage {
                host_received_damage += dmg;
            }
            let c1_ev = client1.poll_and_sync(0.04, c1_pos.clone(), 0, 0, None);
            if let Some(sc) = c1_ev.authoritative_score {
                c1_saw_score = sc;
            }
            let c2_ev = client2.poll_and_sync(0.04, c2_pos.clone(), 0, 0, None);
            if let Some(bhp) = c2_ev.authoritative_boss_hp {
                c2_saw_boss_hp = Some(bhp);
            }
            if step == 8 {
                client1.send_coop_damage([0.0, 1.0, -8.0], 45.0);
            }
            thread::sleep(Duration::from_millis(5));
        }

        assert!(client1.is_connected(), "client 1 completed handshake");
        assert!(client2.is_connected(), "client 2 completed handshake");
        assert_ne!(client1.local_peer_id(), client2.local_peer_id());
        assert_eq!(host.remote_peer_count(), 2, "host tracks both clients");
        assert_eq!(client1.remote_peer_count(), 2, "client 1 sees host + client 2");
        assert_eq!(client2.remote_peer_count(), 2, "client 2 sees host + client 1");

        // Verify smooth interpolation converged near Client 1's coordinates on Host
        let host_remotes = host.interpolated_remote_players();
        let seen_c1 = host_remotes
            .iter()
            .find(|p| p.name == "AllyAlpha")
            .expect("host sees AllyAlpha");
        assert!(
            (seen_c1.position[0] - 6.0).abs() < 1.0,
            "interpolated X should converge near 6.0, got {}",
            seen_c1.position[0]
        );

        assert_eq!(c1_saw_score, 450);
        assert_eq!(c2_saw_boss_hp, Some(220.0));
        assert!(
            (host_received_damage - 45.0).abs() < 1e-4,
            "host should receive 45.0 Co-Op damage from client 1"
        );
    }

    #[test]
    fn lan_discovery_beacon_finds_host_and_replicates_enemies_and_projectiles() {
        // 1. Always verify wire serialization & deserialization of LAN beacons + Enemies + Projectiles (works offline/sandboxed)
        let host_enemies = vec![NetEnemyState {
            name: "TitanBoss".into(),
            position: [2.5, 1.0, -9.0],
            yaw: 0.75,
            hp: 145.0,
            alive: true,
        }];
        let host_projectiles = vec![NetProjectileState {
            position: [1.0, 1.2, -4.0],
            velocity: [0.0, 0.0, -22.0],
        }];
        let beacon_env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: NetPacket::LanBeacon {
                host_name: "CitadelHost".into(),
                scene_name: "BossCitadel".into(),
                game_port: 7777,
                player_count: 2,
            },
        };
        let beacon_bytes = serde_json::to_vec(&beacon_env).expect("encode beacon");
        let beacon_dec: WireEnvelope = serde_json::from_slice(&beacon_bytes).expect("decode beacon");
        assert!(matches!(
            beacon_dec.packet,
            NetPacket::LanBeacon {
                game_port: 7777,
                player_count: 2,
                ..
            }
        ));

        let snap_env = WireEnvelope {
            v: PROTOCOL_VERSION,
            packet: NetPacket::WorldSnapshot {
                tick: 99,
                players: vec![],
                shared_score: 120,
                enemies_defeated: 1,
                boss_hp: Some(145.0),
                enemies: host_enemies.clone(),
                projectiles: host_projectiles.clone(),
            },
        };
        let snap_bytes = serde_json::to_vec(&snap_env).expect("encode world snapshot");
        let snap_dec: WireEnvelope = serde_json::from_slice(&snap_bytes).expect("decode world snapshot");
        if let NetPacket::WorldSnapshot { enemies, projectiles, .. } = snap_dec.packet {
            assert_eq!(enemies, host_enemies);
            assert_eq!(projectiles, host_projectiles);
        } else {
            panic!("expected WorldSnapshot");
        }

        // 2. Probe whether OS firewall / sandbox permits live local UDP loopback delivery.
        if let (Ok(probe_rx), Ok(probe_tx)) = (
            UdpSocket::bind("127.0.0.1:0"),
            UdpSocket::bind("127.0.0.1:0"),
        ) {
            let _ = probe_rx.set_read_timeout(Some(Duration::from_millis(30)));
            if let Ok(rx_addr) = probe_rx.local_addr() {
                let mut pbuf = [0u8; 16];
                if probe_tx.send_to(b"luro_probe", rx_addr).is_err()
                    || probe_rx.recv_from(&mut pbuf).is_err()
                {
                    return;
                }
            }
        }

        let mut host = NetSession::host("127.0.0.1:0", "CitadelHost", "BossCitadel").expect("bind host");
        let host_addr = host.local_addr().expect("host addr");

        let mut browser = LanBrowser::new().expect("lan browser");
        browser.probe_addr(host_addr).expect("probe send");

        let mut found = Vec::new();
        for _ in 0..10 {
            let _ = host.poll_and_sync(0.04, NetPlayerState::default(), 0, 0, None);
            found = browser.poll();
            if !found.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(found.len(), 1, "LAN browser should discover active host");
        assert_eq!(found[0].host_name, "CitadelHost");
        assert_eq!(found[0].scene_name, "BossCitadel");
        assert_eq!(found[0].connect_addr, host_addr.to_string());

        let mut client = NetSession::join(&found[0].connect_addr, "LanJoiner").expect("join");
        let mut saw_enemies = None;
        let mut saw_projectiles = None;
        for _ in 0..20 {
            let _ = host.poll_and_sync_full(
                0.04,
                NetPlayerState::default(),
                120,
                1,
                Some(145.0),
                &host_enemies,
                &host_projectiles,
            );
            let ev = client.poll_and_sync(0.04, NetPlayerState::default(), 0, 0, None);
            if ev.authoritative_enemies.as_ref().is_some_and(|e| !e.is_empty()) {
                saw_enemies = ev.authoritative_enemies;
            }
            if ev.authoritative_projectiles.as_ref().is_some_and(|p| !p.is_empty()) {
                saw_projectiles = ev.authoritative_projectiles;
            }
            thread::sleep(Duration::from_millis(5));
        }

        let enemies = saw_enemies.expect("client received replicated enemies");
        assert_eq!(enemies[0].name, "TitanBoss");
        assert!((enemies[0].hp - 145.0).abs() < 1e-3);
        let projs = saw_projectiles.expect("client received replicated projectiles");
        assert_eq!(projs.len(), 1);
        assert!((projs[0].position[2] - (-4.0)).abs() < 1e-3);
    }

    #[test]
    fn rfc6455_websocket_accept_and_masked_frame_roundtrip() {
        // Official RFC 6455 §1.3 test vector!
        let accept = compute_websocket_accept("dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");

        let payload = br#"{"Heartbeat":{"client_time_ms":420}}"#;
        let encoded = encode_ws_frame(WsOpcode::Text, payload, true, [0x37, 0xFA, 0x21, 0x3D]);
        let mut cursor = std::io::Cursor::new(encoded);
        let decoded = decode_ws_frame(&mut cursor).expect("decode ws frame");
        assert_eq!(decoded.opcode, WsOpcode::Text);
        assert_eq!(decoded.payload, payload);
    }

    #[test]
    fn authoritative_match_server_enforces_auth_anti_spoof_reconnect_and_delayed_spectator() {
        let mut cat = luro_rules::CardCatalog::new(1);
        cat.register_sovereign(luro_rules::SovereignDefinition {
            id: "aurelia".into(),
            name_key: "sov.aurelia".into(),
            faction: "Celestial".into(),
            power_cost: 2,
            power_target: luro_rules::TargetFilter::OwnSovereign,
            power_op: luro_rules::RuleOp::Heal { amount: 2 },
        });
        cat.register_card(luro_rules::CardDefinition::creature(
            "recruit",
            "Celestial",
            luro_rules::Rarity::Common,
            1,
            1,
            2,
        ));

        let room = LiveMatchRoom::new(
            MatchRoomConfig {
                match_id: "match_live_1".into(),
                player_tokens: ["tok_p0".into(), "tok_p1".into()],
                spectator_delay_secs: 30,
                reveal_hands_secret: Some("broadcast_secret".into()),
                max_commands_per_second: 10,
            },
            luro_rules::RulesetConfig::default(),
            cat,
            777,
            "aurelia".into(),
            vec!["recruit".into(); 10],
            "aurelia".into(),
            vec!["recruit".into(); 10],
        )
        .expect("room");

        let mut server = AuthoritativeMatchServer::new();
        server.register_room(room);

        // 1. Authenticate P0 & P1 via tokens
        let mut s0 = None;
        let r0 = server.handle_wire_message(
            &mut s0,
            ClientWireMessage::Authenticate {
                session_token: "tok_p0".into(),
                match_id: "match_live_1".into(),
            },
        );
        assert!(matches!(r0[0], ServerWireMessage::Authenticated { player: 0, .. }));

        let mut s1 = None;
        let _ = server.handle_wire_message(
            &mut s1,
            ClientWireMessage::Authenticate {
                session_token: "tok_p1".into(),
                match_id: "match_live_1".into(),
            },
        );

        // 2. Spoof attempt: P0 tries to submit mulligan claiming `actor: 1` -> server overwrites actor=0!
        let _ = server.handle_wire_message(
            &mut s0,
            ClientWireMessage::SendCommand(luro_rules::RuleCommandEnvelope {
                command_id: "mull_p0".into(),
                match_id: "match_live_1".into(),
                expected_state_version: None,
                actor: 1, // spoofed!
                command: luro_rules::RuleCommand::SubmitMulligan {
                    replace_instance_ids: vec![],
                },
            }),
        );
        assert!(server.rooms["match_live_1"].engine.state.players[0].mulligan_done);
        assert!(!server.rooms["match_live_1"].engine.state.players[1].mulligan_done);

        // P1 finishes mulligan -> match starts Turn 1!
        let _ = server.handle_wire_message(
            &mut s1,
            ClientWireMessage::SendCommand(luro_rules::RuleCommandEnvelope {
                command_id: "mull_p1".into(),
                match_id: "match_live_1".into(),
                expected_state_version: None,
                actor: 1,
                command: luro_rules::RuleCommand::SubmitMulligan {
                    replace_instance_ids: vec![],
                },
            }),
        );

        // 3. Reconnect restores all missed events since seq 1!
        let mut s0_re = None;
        let mut policy = ReconnectPolicy::default();
        policy.last_confirmed_event_seq = 1;
        assert!(policy.next_backoff_secs().is_some());
        let recon = server.handle_wire_message(
            &mut s0_re,
            policy.build_reconnect_message("tok_p0", "match_live_1"),
        );
        assert_eq!(recon.len(), 2);
        if let ServerWireMessage::EventsDelta { events, .. } = &recon[1] {
            assert!(!events.is_empty(), "Reconnect must deliver missed event deltas");
        } else {
            panic!("expected EventsDelta on reconnect");
        }

        // 4. Delayed SpectatorView hides hands & lags by 30s; authorized broadcast secret sees hands!
        let mut spec_sess = None;
        let spec_pub = server.handle_wire_message(
            &mut spec_sess,
            ClientWireMessage::WatchAsSpectator {
                match_id: "match_live_1".into(),
                reveal_hands_token: None,
            },
        );
        if let ServerWireMessage::SpectatorSnapshot { view, delayed_by_secs } = &spec_pub[0] {
            assert_eq!(*delayed_by_secs, 30);
            assert!(view.revealed_hands.is_none());
            assert_eq!(view.state_version, 0, "Delayed spectator must receive 30s-old snapshot");
        } else {
            panic!("expected SpectatorSnapshot");
        }

        let spec_auth = server.handle_wire_message(
            &mut spec_sess,
            ClientWireMessage::WatchAsSpectator {
                match_id: "match_live_1".into(),
                reveal_hands_token: Some("broadcast_secret".into()),
            },
        );
        if let ServerWireMessage::SpectatorSnapshot { view, delayed_by_secs } = &spec_auth[0] {
            assert_eq!(*delayed_by_secs, 0);
            assert!(view.revealed_hands.is_some());
        } else {
            panic!("expected authorized SpectatorSnapshot");
        }

        // 5. PlatformApiClient endpoint formatting
        let api = PlatformApiClient::new("https://api.eternum.gg/").with_bearer_token("jwt_abc");
        assert_eq!(api.endpoint_url("/api/v1/profile"), "https://api.eternum.gg/api/v1/profile");
    }

    #[test]
    fn live_match_host_pushes_two_player_deltas_reconnects_spectates_and_discovers_lan() {
        let mut catalog = luro_rules::CardCatalog::new(1);
        catalog.register_sovereign(luro_rules::SovereignDefinition {
            id: "sov_aurelia".into(),
            name_key: "sov.aurelia".into(),
            faction: "Celestial".into(),
            power_cost: 2,
            power_target: luro_rules::TargetFilter::OwnSovereign,
            power_op: luro_rules::RuleOp::Heal { amount: 2 },
        });
        catalog.register_sovereign(luro_rules::SovereignDefinition {
            id: "sov_malachar".into(),
            name_key: "sov.malachar".into(),
            faction: "Legion".into(),
            power_cost: 2,
            power_target: luro_rules::TargetFilter::EnemySovereign,
            power_op: luro_rules::RuleOp::DealDamage {
                amount: 2,
                pierce_armor: false,
            },
        });
        catalog.register_card(luro_rules::CardDefinition::creature(
            "cel_sentinel",
            "Celestial",
            luro_rules::Rarity::Common,
            1,
            2,
            2,
        ));
        catalog.register_card(luro_rules::CardDefinition::creature(
            "leg_reaper",
            "Legion",
            luro_rules::Rarity::Common,
            1,
            2,
            1,
        ));
        let ruleset = luro_rules::RulesetConfig::default();
        let d0: Vec<String> = vec!["cel_sentinel".into(); 15];
        let d1: Vec<String> = vec!["leg_reaper".into(); 15];

        // Pick an ephemeral UDP port for deterministic LAN discovery testing
        let lan_port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();

        let host = LiveMatchHost::start_private_room(HostPrivateRoomConfig {
            bind_addr: "127.0.0.1:0".into(),
            room_code: "ETR777".into(),
            match_id: "live_duel_e2e".into(),
            host_name: "AureliaHost".into(),
            host_token: "host_secret_0".into(),
            host_sovereign: "sov_aurelia".into(),
            host_deck: d0,
            ruleset,
            catalog: catalog.clone(),
            seed: 4242,
            spectator_delay_secs: 0,
            reveal_hands_secret: None,
            enable_lan_beacon: true,
            lan_discovery_port: lan_port,
        })
        .expect("start LiveMatchHost");

        let addr = host.listen_addr.to_string();

        // 1. Verify LAN browser discovers the open CCG room (when OS/sandbox allows UDP loopback)
        let udp_loopback_ok = UdpSocket::bind("127.0.0.1:0")
            .ok()
            .zip(UdpSocket::bind("127.0.0.1:0").ok())
            .is_some_and(|(rx, tx)| {
                let _ = rx.set_read_timeout(Some(Duration::from_millis(30)));
                let mut pbuf = [0u8; 16];
                rx.local_addr()
                    .ok()
                    .is_some_and(|a| tx.send_to(b"probe", a).is_ok() && rx.recv_from(&mut pbuf).is_ok())
            });
        if udp_loopback_ok {
            let discovered = CcgLanBrowser::discover_on_port(lan_port, Duration::from_millis(300));
            assert!(
                discovered
                    .iter()
                    .any(|r| r.room_code == "ETR777" && r.host_name == "AureliaHost"),
                "Expected LAN room ETR777 in {discovered:?}"
            );
        }

        // Probe whether TCP loopback is allowed in this sandbox before live socket assertions
        let tcp_loopback_ok = std::net::TcpStream::connect(&addr).is_ok();
        if !tcp_loopback_ok {
            host.stop();
            return;
        }

        // 2. Host connects as Player 0 -> receives LobbyWaiting
        let mut c0 = AsyncMatchWsClient::spawn(
            addr.clone(),
            "/ws".into(),
            WsClientIntent::Authenticate {
                session_token: "host_secret_0".into(),
                match_id: "live_duel_e2e".into(),
            },
            ReconnectPolicy::default(),
        );
        let mut saw_lobby = false;
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(2) && !saw_lobby {
            for ev in c0.poll_events() {
                if matches!(ev, ClientNetEvent::ServerMessage(ServerWireMessage::LobbyWaiting { .. }))
                {
                    saw_lobby = true;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(saw_lobby, "Host should enter LobbyWaiting before Guest joins");

        // 3. Guest joins Private Room with own Sovereign & Deck -> BOTH receive Authenticated!
        let mut c1 = AsyncMatchWsClient::spawn(
            addr.clone(),
            "/ws".into(),
            WsClientIntent::JoinPrivateRoom {
                room_code: "etr777".into(),
                player_name: "MalacharGuest".into(),
                sovereign_id: "sov_malachar".into(),
                deck_cards: d1,
                session_token: "guest_secret_1".into(),
            },
            ReconnectPolicy::default(),
        );

        let mut p0_authed = false;
        let mut p1_authed = false;
        let t1 = Instant::now();
        while t1.elapsed() < Duration::from_secs(2) && !(p0_authed && p1_authed) {
            for ev in c0.poll_events() {
                if matches!(
                    ev,
                    ClientNetEvent::ServerMessage(ServerWireMessage::Authenticated { player: 0, .. })
                ) {
                    p0_authed = true;
                }
            }
            for ev in c1.poll_events() {
                if matches!(
                    ev,
                    ClientNetEvent::ServerMessage(ServerWireMessage::Authenticated { player: 1, .. })
                ) {
                    p1_authed = true;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(p0_authed && p1_authed, "Both Host and Guest must authenticate when Guest joins");

        // 4. P0 submits Mulligan -> P1 receives live pushed EventsDelta WITHOUT sending anything!
        assert!(c0.send(ClientWireMessage::SendCommand(luro_rules::RuleCommandEnvelope {
            command_id: "c0_mull".into(),
            match_id: "live_duel_e2e".into(),
            expected_state_version: None,
            actor: 0,
            command: luro_rules::RuleCommand::SubmitMulligan {
                replace_instance_ids: vec![],
            },
        })));

        let mut p1_got_push = false;
        let t2 = Instant::now();
        while t2.elapsed() < Duration::from_secs(2) && !p1_got_push {
            let _ = c0.poll_events();
            for ev in c1.poll_events() {
                if let ClientNetEvent::ServerMessage(ServerWireMessage::EventsDelta { view, .. }) =
                    ev
                {
                    assert_eq!(view.viewer, 1, "Guest must strictly receive Player 1 projection");
                    assert!(view.players[0].mulligan_done);
                    assert!(!view.players[1].mulligan_done);
                    p1_got_push = true;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(p1_got_push, "Player 1 must receive real-time push delta when Player 0 acts");

        // 5. P1 submits Mulligan -> Spectator connects -> P0 concedes -> BOTH receive MatchReplayReady!
        assert!(c1.send(ClientWireMessage::SendCommand(luro_rules::RuleCommandEnvelope {
            command_id: "c1_mull".into(),
            match_id: "live_duel_e2e".into(),
            expected_state_version: None,
            actor: 1,
            command: luro_rules::RuleCommand::SubmitMulligan {
                replace_instance_ids: vec![],
            },
        })));

        let mut spec = AsyncMatchWsClient::spawn(
            addr.clone(),
            "/ws".into(),
            WsClientIntent::WatchAsSpectator {
                match_id: "ETR777".into(),
                reveal_hands_token: None,
            },
            ReconnectPolicy::default(),
        );
        let mut spec_got_view = false;
        let t3 = Instant::now();
        while t3.elapsed() < Duration::from_secs(2) && !spec_got_view {
            let _ = c0.poll_events();
            let _ = c1.poll_events();
            for ev in spec.poll_events() {
                if matches!(
                    ev,
                    ClientNetEvent::ServerMessage(ServerWireMessage::SpectatorSnapshot { .. })
                ) {
                    spec_got_view = true;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(spec_got_view, "Spectator should receive live SpectatorSnapshot");

        assert!(c0.send(ClientWireMessage::SendCommand(luro_rules::RuleCommandEnvelope {
            command_id: "c0_concede".into(),
            match_id: "live_duel_e2e".into(),
            expected_state_version: None,
            actor: 0,
            command: luro_rules::RuleCommand::Concede,
        })));

        let mut p1_replay = None;
        let t4 = Instant::now();
        while t4.elapsed() < Duration::from_secs(2) && p1_replay.is_none() {
            let _ = c0.poll_events();
            for ev in c1.poll_events() {
                if let ClientNetEvent::ServerMessage(ServerWireMessage::MatchReplayReady(rep)) = ev
                {
                    p1_replay = Some(rep);
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let replay = p1_replay.expect("Player 1 must receive authoritative MatchReplayReady");
        let replayed = luro_rules::RuleEngine::replay_from_scratch(&replay, &catalog)
            .expect("Deterministic replay must reconstruct cleanly");
        assert_eq!(replayed.replay.events.len(), replay.events.len());

        c0.disconnect();
        c1.disconnect();
        spec.disconnect();
        host.stop();
    }
}
