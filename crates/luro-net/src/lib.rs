//! Pure-Rust Non-Blocking UDP / LAN / Direct-IP Co-Op Multiplayer Engine (`luro-net`).
//!
//! Features:
//! - Zero external server or heavy async runtime dependencies (`std::net::UdpSocket`)
//! - Host / Client authoritative Co-Op session (`NetSession::host`, `NetSession::join`)
//! - 30 Hz world snapshots (player transforms, yaw, HP, score, boss HP) with smooth exponential interpolation
//! - Remote Co-Op combat damage replication (`CoopDamageEvent`) so players fight bosses together!

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};
use thiserror::Error;

const PROTOCOL_VERSION: u16 = 1;
const SNAPSHOT_INTERVAL_SECS: f32 = 1.0 / 30.0;
const PEER_TIMEOUT_SECS: u64 = 10;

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
    },
    CoopDamageEvent {
        peer_id: u32,
        world_pos: [f32; 3],
        damage: f32,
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
    local_peer_id: u32,
    local_name: String,
    scene_name: String,
    server_addr: Option<SocketAddr>,
    handshake_complete: bool,
    next_peer_id: u32,
    tick: u64,
    send_accum: f32,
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
        Ok(Self {
            role: NetworkRole::Host,
            socket,
            local_peer_id: 0,
            local_name: host_name.into(),
            scene_name: scene_name.into(),
            server_addr: None,
            handshake_complete: true,
            next_peer_id: 1,
            tick: 0,
            send_accum: 0.0,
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
            local_peer_id: 0,
            local_name: name.clone(),
            scene_name: String::new(),
            server_addr: Some(parsed),
            handshake_complete: false,
            next_peer_id: 1,
            tick: 0,
            send_accum: 0.0,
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
        mut local_state: NetPlayerState,
        shared_score: u32,
        enemies_defeated: u32,
        boss_hp: Option<f32>,
    ) -> NetSyncEvents {
        let mut events = NetSyncEvents::default();
        local_state.peer_id = self.local_peer_id;
        if local_state.name.is_empty() {
            local_state.name = self.local_name.clone();
        }
        local_state.color = coop_color_for_peer(self.local_peer_id);

        // 1. Drain all pending UDP datagrams without blocking
        let mut buf = [0u8; 4096];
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
                    ..
                },
            ) => {
                events.authoritative_score = Some(shared_score);
                events.authoritative_enemies_defeated = Some(enemies_defeated);
                events.authoritative_boss_hp = boss_hp;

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
}
