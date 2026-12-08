//! Authoritative Match Server hosting deterministic `luro-rules` rooms with session auth,
//! rate limiting, idempotent reconnection deltas, and delayed `SpectatorView` broadcast.

use crate::ws::{
    accept_ws_handshake, decode_ws_frame, decode_ws_frame_try, encode_ws_frame, ClientWireMessage,
    ServerWireMessage, WsOpcode,
};
use crate::NetError;
use luro_rules::{
    CardCatalog, CardDefId, MatchReplay, MatchStatus, PlayerId, RuleEngine, RulesetConfig,
    SpectatorView,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::io::{ErrorKind, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CCG_LAN_DISCOVERY_PORT: u16 = 7779;

/// Configuration for an authoritative match room hosted on `AuthoritativeMatchServer`.
#[derive(Debug, Clone)]
pub struct MatchRoomConfig {
    pub match_id: String,
    pub player_tokens: [String; 2],
    pub spectator_delay_secs: u32,
    pub reveal_hands_secret: Option<String>,
    pub max_commands_per_second: u32,
}

/// A single live authoritative match room.
pub struct LiveMatchRoom {
    pub config: MatchRoomConfig,
    pub engine: RuleEngine,
    pub turn_clock_remaining_secs: u32,
    /// Historical `(elapsed_secs, SpectatorView)` ring buffer enabling delayed anti-sniping broadcast!
    spectator_history: VecDeque<(u32, SpectatorView)>,
    elapsed_secs: u32,
    /// Per-player command counters for simple sliding-second rate limiting.
    commands_in_current_sec: [u32; 2],
}

impl LiveMatchRoom {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: MatchRoomConfig,
        ruleset: RulesetConfig,
        catalog: CardCatalog,
        seed: u64,
        p0_sovereign: String,
        p0_deck: Vec<CardDefId>,
        p1_sovereign: String,
        p1_deck: Vec<CardDefId>,
    ) -> Result<Self, String> {
        let turn_secs = ruleset.turn_clock_seconds;
        let engine = RuleEngine::new_match(
            config.match_id.clone(),
            ruleset,
            catalog,
            seed,
            p0_sovereign,
            p0_deck,
            p1_sovereign,
            p1_deck,
        )
        .map_err(|e| e.to_string())?;

        let init_spec = engine.state.project_for_spectator(false);
        let mut hist = VecDeque::new();
        hist.push_back((0, init_spec));

        Ok(Self {
            config,
            engine,
            turn_clock_remaining_secs: turn_secs,
            spectator_history: hist,
            elapsed_secs: 0,
            commands_in_current_sec: [0, 0],
        })
    }

    pub fn authenticate_token(&self, token: &str) -> Option<PlayerId> {
        if token == self.config.player_tokens[0] {
            Some(0)
        } else if token == self.config.player_tokens[1] {
            Some(1)
        } else {
            None
        }
    }

    /// Advances room time by `delta_secs`, resetting rate-limit buckets and recording spectator snapshots.
    pub fn tick_seconds(&mut self, delta_secs: u32) {
        if delta_secs == 0 {
            return;
        }
        self.elapsed_secs = self.elapsed_secs.saturating_add(delta_secs);
        self.commands_in_current_sec = [0, 0];
        self.turn_clock_remaining_secs = self.turn_clock_remaining_secs.saturating_sub(delta_secs);
        self.record_spectator_snapshot();
    }

    fn record_spectator_snapshot(&mut self) {
        let snap = self.engine.state.project_for_spectator(false);
        self.spectator_history.push_back((self.elapsed_secs, snap));
        // Keep bounded memory (~5 minutes of snapshots)
        while self.spectator_history.len() > 360 {
            self.spectator_history.pop_front();
        }
    }

    /// Returns a spectator view delayed by `spectator_delay_secs` (or live if authorized reveal token).
    pub fn spectator_view(&self, reveal_token: Option<&str>) -> (SpectatorView, u32) {
        let authorized_reveal = reveal_token.is_some()
            && self.config.reveal_hands_secret.as_deref() == reveal_token;
        if authorized_reveal {
            return (self.engine.state.project_for_spectator(true), 0);
        }
        let delay = self.config.spectator_delay_secs;
        let chosen = if self.elapsed_secs < delay {
            self.spectator_history.front().map(|(_, v)| v.clone())
        } else {
            let target_time = self.elapsed_secs - delay;
            self.spectator_history
                .iter()
                .rev()
                .find(|(t, _)| *t <= target_time)
                .or_else(|| self.spectator_history.front())
                .map(|(_, v)| v.clone())
        }
        .unwrap_or_else(|| self.engine.state.project_for_spectator(false));
        (chosen, delay)
    }

    pub fn export_replay(&self) -> MatchReplay {
        self.engine.replay.clone()
    }
}

/// Multi-room Authoritative Match Server hosting deterministic `luro-rules` matches over RFC 6455 WebSocket.
#[derive(Default)]
pub struct AuthoritativeMatchServer {
    pub rooms: BTreeMap<String, LiveMatchRoom>,
}

impl AuthoritativeMatchServer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_room(&mut self, room: LiveMatchRoom) {
        self.rooms.insert(room.config.match_id.clone(), room);
    }

    /// Handles one `ClientWireMessage` deterministically (used both by live WebSocket threads and unit tests).
    /// `bound_session` carries `(authenticated_match_id, authenticated_player_id)` derived strictly from token!
    pub fn handle_wire_message(
        &mut self,
        bound_session: &mut Option<(String, PlayerId)>,
        msg: ClientWireMessage,
    ) -> Vec<ServerWireMessage> {
        match msg {
            ClientWireMessage::Authenticate {
                session_token,
                match_id,
            } => {
                let Some(room) = self.rooms.get(&match_id) else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: "auth".into(),
                        reason: format!("unknown match '{match_id}'"),
                        current_state_version: 0,
                    }];
                };
                let Some(player) = room.authenticate_token(&session_token) else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: "auth".into(),
                        reason: "invalid session token".into(),
                        current_state_version: room.engine.state.state_version,
                    }];
                };
                *bound_session = Some((match_id.clone(), player));
                vec![ServerWireMessage::Authenticated {
                    player,
                    match_id,
                    view: room.engine.state.project_for_player(player),
                    last_event_seq: room.engine.state.event_seq,
                }]
            }
            ClientWireMessage::Reconnect {
                session_token,
                match_id,
                last_confirmed_event_seq,
            } => {
                let Some(room) = self.rooms.get(&match_id) else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: "reconnect".into(),
                        reason: format!("unknown match '{match_id}'"),
                        current_state_version: 0,
                    }];
                };
                let Some(player) = room.authenticate_token(&session_token) else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: "reconnect".into(),
                        reason: "invalid session token".into(),
                        current_state_version: room.engine.state.state_version,
                    }];
                };
                *bound_session = Some((match_id.clone(), player));
                let missed_events = room
                    .engine
                    .replay
                    .events
                    .iter()
                    .filter(|e| e.seq > last_confirmed_event_seq)
                    .cloned()
                    .collect();
                vec![
                    ServerWireMessage::Authenticated {
                        player,
                        match_id,
                        view: room.engine.state.project_for_player(player),
                        last_event_seq: room.engine.state.event_seq,
                    },
                    ServerWireMessage::EventsDelta {
                        state_version: room.engine.state.state_version,
                        events: missed_events,
                        view: room.engine.state.project_for_player(player),
                    },
                ]
            }
            ClientWireMessage::SendCommand(mut env) => {
                let Some((ref bound_match, authed_player)) = *bound_session else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: env.command_id,
                        reason: "unauthenticated connection".into(),
                        current_state_version: 0,
                    }];
                };
                if &env.match_id != bound_match {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: env.command_id,
                        reason: "match_id does not match authenticated session".into(),
                        current_state_version: 0,
                    }];
                }
                // CRITICAL ANTI-CHEAT (GDD Cap. 18.1): overwrite actor strictly from authenticated session!
                env.actor = authed_player;

                let Some(room) = self.rooms.get_mut(bound_match) else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: env.command_id,
                        reason: "match room closed".into(),
                        current_state_version: 0,
                    }];
                };

                // Rate limit check
                if room.commands_in_current_sec[authed_player as usize]
                    >= room.config.max_commands_per_second
                {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: env.command_id,
                        reason: "rate limit exceeded".into(),
                        current_state_version: room.engine.state.state_version,
                    }];
                }
                room.commands_in_current_sec[authed_player as usize] += 1;

                let cmd_id = env.command_id.clone();
                match room.engine.apply_command(env) {
                    Ok(events) => {
                        room.record_spectator_snapshot();
                        let mut out = vec![ServerWireMessage::EventsDelta {
                            state_version: room.engine.state.state_version,
                            events,
                            view: room.engine.state.project_for_player(authed_player),
                        }];
                        if matches!(room.engine.state.status, MatchStatus::Finished(_)) {
                            out.push(ServerWireMessage::MatchReplayReady(room.export_replay()));
                        }
                        out
                    }
                    Err(e) => vec![ServerWireMessage::CommandRejected {
                        command_id: cmd_id,
                        reason: e.to_string(),
                        current_state_version: room.engine.state.state_version,
                    }],
                }
            }
            ClientWireMessage::WatchAsSpectator {
                match_id,
                reveal_hands_token,
            } => {
                let Some(room) = self.rooms.get(&match_id) else {
                    return vec![ServerWireMessage::CommandRejected {
                        command_id: "spectate".into(),
                        reason: format!("unknown match '{match_id}'"),
                        current_state_version: 0,
                    }];
                };
                let (view, delayed_by_secs) = room.spectator_view(reveal_hands_token.as_deref());
                vec![ServerWireMessage::SpectatorSnapshot {
                    view,
                    delayed_by_secs,
                }]
            }
            ClientWireMessage::JoinPrivateRoom { .. } => {
                vec![ServerWireMessage::CommandRejected {
                    command_id: "join_room".into(),
                    reason: "private room lobby requires LiveMatchHost".into(),
                    current_state_version: 0,
                }]
            }
            ClientWireMessage::Heartbeat { client_time_ms } => {
                let clock = bound_session
                    .as_ref()
                    .and_then(|(mid, _)| self.rooms.get(mid))
                    .map(|r| r.turn_clock_remaining_secs)
                    .unwrap_or(0);
                vec![ServerWireMessage::HeartbeatAck {
                    client_time_ms,
                    server_turn_clock_secs: clock,
                }]
            }
        }
    }

    /// Binds a live RFC 6455 WebSocket `TcpListener` on `bind_addr` serving `server` in background threads.
    pub fn bind_ws_listener(
        bind_addr: &str,
        server: Arc<Mutex<Self>>,
    ) -> Result<(SocketAddr, std::thread::JoinHandle<()>), NetError> {
        let listener = TcpListener::bind(bind_addr)?;
        let local_addr = listener.local_addr()?;
        let handle = std::thread::spawn(move || {
            for incoming in listener.incoming().flatten() {
                let srv = Arc::clone(&server);
                std::thread::spawn(move || {
                    let _ = serve_ws_connection(incoming, srv);
                });
            }
        });
        Ok((local_addr, handle))
    }
}

fn serve_ws_connection(
    mut stream: TcpStream,
    server: Arc<Mutex<AuthoritativeMatchServer>>,
) -> Result<(), NetError> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    accept_ws_handshake(&mut stream)?;
    let mut session: Option<(String, PlayerId)> = None;

    loop {
        let frame = decode_ws_frame(&mut stream)?;
        match frame.opcode {
            WsOpcode::Text => {
                let msg: ClientWireMessage = serde_json::from_slice(&frame.payload)?;
                let replies = {
                    let mut guard = server
                        .lock()
                        .map_err(|_| NetError::InvalidAddress("server lock poisoned".into()))?;
                    guard.handle_wire_message(&mut session, msg)
                };
                for r in replies {
                    let payload = serde_json::to_vec(&r)?;
                    let out = encode_ws_frame(WsOpcode::Text, &payload, false, [0; 4]);
                    stream.write_all(&out)?;
                }
                stream.flush()?;
            }
            WsOpcode::Ping => {
                let pong = encode_ws_frame(WsOpcode::Pong, &frame.payload, false, [0; 4]);
                stream.write_all(&pong)?;
                stream.flush()?;
            }
            WsOpcode::Close => break,
            _ => {}
        }
    }
    Ok(())
}

/// Configuration for hosting a Private / LAN 1v1 CCG room over RFC 6455 WebSocket.
#[derive(Debug, Clone)]
pub struct HostPrivateRoomConfig {
    pub bind_addr: String,
    pub room_code: String,
    pub match_id: String,
    pub host_name: String,
    pub host_token: String,
    pub host_sovereign: String,
    pub host_deck: Vec<CardDefId>,
    pub ruleset: RulesetConfig,
    pub catalog: CardCatalog,
    pub seed: u64,
    pub spectator_delay_secs: u32,
    pub reveal_hands_secret: Option<String>,
    pub enable_lan_beacon: bool,
    pub lan_discovery_port: u16,
}

/// Publicly discoverable LAN CCG room metadata returned by `CcgLanBrowser`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcgLanRoomInfo {
    pub room_code: String,
    pub match_id: String,
    pub host_name: String,
    pub host_sovereign: String,
    pub connect_addr: String,
    pub in_progress: bool,
    pub spectator_delay_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum CcgLanPacket {
    Discover,
    RoomBeacon {
        room_code: String,
        match_id: String,
        host_name: String,
        host_sovereign: String,
        ws_port: u16,
        in_progress: bool,
        spectator_delay_secs: u32,
    },
}

struct PendingPrivateLobby {
    room_code: String,
    match_id: String,
    host_name: String,
    guest_name: Option<String>,
    host_token: String,
    guest_token: Option<String>,
    host_sovereign: String,
    host_deck: Vec<CardDefId>,
    ruleset: RulesetConfig,
    catalog: CardCatalog,
    seed: u64,
    spectator_delay_secs: u32,
    reveal_hands_secret: Option<String>,
    started: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SubscriberRole {
    Unbound,
    Player {
        match_id: String,
        player: PlayerId,
    },
    Spectator {
        match_id: String,
        reveal_hands_token: Option<String>,
    },
}

struct SubscriberHandle {
    id: u64,
    role: SubscriberRole,
    tx: Sender<ServerWireMessage>,
}

struct LiveHubState {
    server: AuthoritativeMatchServer,
    lobby: PendingPrivateLobby,
    subscribers: Vec<SubscriberHandle>,
}

/// Full-duplex 2-Player Authoritative Match Host (`LiveMatchHost`) reusable across any Luro Engine
/// CCG or turn-based game. Pushes real-time `EventsDelta` (with per-player anti-cheat `PlayerView`)
/// to BOTH connected players simultaneously, supports session reconnection deltas, delayed
/// spectators, and optional LAN UDP room discovery.
pub struct LiveMatchHost {
    state: Arc<Mutex<LiveHubState>>,
    running: Arc<AtomicBool>,
    pub listen_addr: SocketAddr,
    pub room_code: String,
    pub match_id: String,
    pub host_token: String,
}

impl LiveMatchHost {
    pub fn start_private_room(cfg: HostPrivateRoomConfig) -> Result<Self, NetError> {
        let listener = TcpListener::bind(&cfg.bind_addr)?;
        listener.set_nonblocking(true)?;
        let listen_addr = listener.local_addr()?;

        let room_code = cfg.room_code.trim().to_uppercase();
        let match_id = cfg.match_id.clone();
        let host_token = cfg.host_token.clone();

        let state = Arc::new(Mutex::new(LiveHubState {
            server: AuthoritativeMatchServer::new(),
            lobby: PendingPrivateLobby {
                room_code: room_code.clone(),
                match_id: match_id.clone(),
                host_name: cfg.host_name.clone(),
                guest_name: None,
                host_token: host_token.clone(),
                guest_token: None,
                host_sovereign: cfg.host_sovereign.clone(),
                host_deck: cfg.host_deck.clone(),
                ruleset: cfg.ruleset.clone(),
                catalog: cfg.catalog.clone(),
                seed: cfg.seed,
                spectator_delay_secs: cfg.spectator_delay_secs,
                reveal_hands_secret: cfg.reveal_hands_secret.clone(),
                started: false,
            },
            subscribers: Vec::new(),
        }));
        let running = Arc::new(AtomicBool::new(true));
        let next_sub_id = Arc::new(AtomicU64::new(1));

        // 1. Accept loop thread (non-blocking poll so stop()/Drop shuts down immediately)
        {
            let st = Arc::clone(&state);
            let run = Arc::clone(&running);
            let sub_ids = Arc::clone(&next_sub_id);
            std::thread::spawn(move || {
                while run.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let st_c = Arc::clone(&st);
                            let run_c = Arc::clone(&run);
                            let sid = sub_ids.fetch_add(1, Ordering::Relaxed);
                            std::thread::spawn(move || {
                                let _ = serve_live_ws_connection(stream, st_c, run_c, sid);
                            });
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            });
        }

        // 2. 1-second authoritative room ticker (turn clock, rate limit buckets, spectator history & stream)
        {
            let st = Arc::clone(&state);
            let run = Arc::clone(&running);
            std::thread::spawn(move || {
                let mut last_tick = Instant::now();
                while run.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(100));
                    if last_tick.elapsed() >= Duration::from_secs(1) {
                        last_tick = Instant::now();
                        if let Ok(mut hub) = st.lock() {
                            for room in hub.server.rooms.values_mut() {
                                room.tick_seconds(1);
                            }
                            // Push delayed spectator snapshots periodically to active spectators
                            let mut spec_pushes: Vec<(usize, ServerWireMessage)> = Vec::new();
                            for (idx, sub) in hub.subscribers.iter().enumerate() {
                                if let SubscriberRole::Spectator {
                                    ref match_id,
                                    ref reveal_hands_token,
                                } = sub.role
                                {
                                    if let Some(room) = hub.server.rooms.get(match_id) {
                                        let (view, delayed_by_secs) =
                                            room.spectator_view(reveal_hands_token.as_deref());
                                        spec_pushes.push((
                                            idx,
                                            ServerWireMessage::SpectatorSnapshot {
                                                view,
                                                delayed_by_secs,
                                            },
                                        ));
                                    }
                                }
                            }
                            for (idx, msg) in spec_pushes {
                                if let Some(sub) = hub.subscribers.get(idx) {
                                    let _ = sub.tx.send(msg);
                                }
                            }
                        }
                    }
                }
            });
        }

        // 3. Optional UDP LAN Room Discovery responder
        if cfg.enable_lan_beacon {
            let lan_port = cfg.lan_discovery_port;
            let udp_opt = UdpSocket::bind(("0.0.0.0", lan_port))
                .or_else(|_| UdpSocket::bind(("127.0.0.1", lan_port)));
            if let Ok(udp) = udp_opt {
                let _ = udp.set_nonblocking(true);
                let _ = udp.set_broadcast(true);
                let st = Arc::clone(&state);
                let run = Arc::clone(&running);
                let ws_port = listen_addr.port();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 2048];
                    while run.load(Ordering::SeqCst) {
                        match udp.recv_from(&mut buf) {
                            Ok((n, src)) => {
                                if let Ok(CcgLanPacket::Discover) =
                                    serde_json::from_slice::<CcgLanPacket>(&buf[..n])
                                {
                                    if let Ok(hub) = st.lock() {
                                        let reply = CcgLanPacket::RoomBeacon {
                                            room_code: hub.lobby.room_code.clone(),
                                            match_id: hub.lobby.match_id.clone(),
                                            host_name: hub.lobby.host_name.clone(),
                                            host_sovereign: hub.lobby.host_sovereign.clone(),
                                            ws_port,
                                            in_progress: hub.lobby.started,
                                            spectator_delay_secs: hub.lobby.spectator_delay_secs,
                                        };
                                        if let Ok(bytes) = serde_json::to_vec(&reply) {
                                            let _ = udp.send_to(&bytes, src);
                                        }
                                    }
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(40));
                            }
                            Err(_) => {
                                std::thread::sleep(Duration::from_millis(80));
                            }
                        }
                    }
                });
            }
        }

        Ok(Self {
            state,
            running,
            listen_addr,
            room_code,
            match_id,
            host_token,
        })
    }

    pub fn is_match_started(&self) -> bool {
        self.state.lock().map(|h| h.lobby.started).unwrap_or(false)
    }

    /// Exports the authoritative deterministic `MatchReplay` directly from the hosted room if started.
    pub fn export_replay(&self) -> Option<MatchReplay> {
        let hub = self.state.lock().ok()?;
        hub.server
            .rooms
            .get(&self.match_id)
            .map(|r| r.export_replay())
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

impl Drop for LiveMatchHost {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }
}

fn send_ws_server_msg(stream: &mut TcpStream, msg: &ServerWireMessage) -> Result<(), NetError> {
    let payload = serde_json::to_vec(msg)?;
    let frame = encode_ws_frame(WsOpcode::Text, &payload, false, [0; 4]);
    stream.write_all(&frame)?;
    stream.flush()?;
    Ok(())
}

fn serve_live_ws_connection(
    mut stream: TcpStream,
    hub_arc: Arc<Mutex<LiveHubState>>,
    running: Arc<AtomicBool>,
    sub_id: u64,
) -> Result<(), NetError> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    accept_ws_handshake(&mut stream)?;

    let (tx, rx) = mpsc::channel::<ServerWireMessage>();
    {
        if let Ok(mut hub) = hub_arc.lock() {
            hub.subscribers.push(SubscriberHandle {
                id: sub_id,
                role: SubscriberRole::Unbound,
                tx,
            });
        }
    }

    let mut bound_session: Option<(String, PlayerId)> = None;

    while running.load(Ordering::SeqCst) {
        // 1. Flush any pushed messages (opponent moves, match start, spectator ticks)
        let mut flush_failed = false;
        while let Ok(msg) = rx.try_recv() {
            if send_ws_server_msg(&mut stream, &msg).is_err() {
                flush_failed = true;
                break;
            }
        }
        if flush_failed {
            break;
        }

        // 2. Poll incoming client WebSocket frames (25ms slice)
        match decode_ws_frame_try(&mut stream, Duration::from_millis(25)) {
            Ok(None) => continue,
            Ok(Some(frame)) => match frame.opcode {
                WsOpcode::Text => {
                    let msg: ClientWireMessage = match serde_json::from_slice(&frame.payload) {
                        Ok(m) => m,
                        Err(e) => {
                            let _ = send_ws_server_msg(
                                &mut stream,
                                &ServerWireMessage::CommandRejected {
                                    command_id: "decode".into(),
                                    reason: format!("invalid wire JSON: {e}"),
                                    current_state_version: 0,
                                },
                            );
                            continue;
                        }
                    };
                    handle_live_hub_message(&hub_arc, sub_id, &mut bound_session, msg);
                }
                WsOpcode::Ping => {
                    let pong = encode_ws_frame(WsOpcode::Pong, &frame.payload, false, [0; 4]);
                    if stream.write_all(&pong).is_err() || stream.flush().is_err() {
                        break;
                    }
                }
                WsOpcode::Close => break,
                _ => {}
            },
            Err(_) => break,
        }
    }

    // Cleanly unregister subscriber and notify opponent if a live player dropped
    if let Ok(mut hub) = hub_arc.lock() {
        let mut dropped_player: Option<(String, PlayerId)> = None;
        if let Some(pos) = hub.subscribers.iter().position(|s| s.id == sub_id) {
            if let SubscriberRole::Player { match_id, player } = &hub.subscribers[pos].role {
                dropped_player = Some((match_id.clone(), *player));
            }
            hub.subscribers.remove(pos);
        }
        if let Some((mid, pid)) = dropped_player {
            let other = if pid == 0 { 1 } else { 0 };
            let dropped_name = if pid == 0 {
                hub.lobby.host_name.clone()
            } else {
                hub.lobby
                    .guest_name
                    .clone()
                    .unwrap_or_else(|| "Guest".into())
            };
            for sub in &hub.subscribers {
                if matches!(&sub.role, SubscriberRole::Player { match_id, player } if match_id == &mid && *player == other)
                {
                    let _ = sub.tx.send(ServerWireMessage::OpponentStatus {
                        connected: false,
                        player_name: dropped_name.clone(),
                        reconnecting: true,
                    });
                }
            }
        }
    }

    Ok(())
}

fn push_to_sub(hub: &LiveHubState, sub_id: u64, msg: ServerWireMessage) {
    if let Some(sub) = hub.subscribers.iter().find(|s| s.id == sub_id) {
        let _ = sub.tx.send(msg);
    }
}

fn set_sub_role(hub: &mut LiveHubState, sub_id: u64, role: SubscriberRole) {
    if let Some(sub) = hub.subscribers.iter_mut().find(|s| s.id == sub_id) {
        sub.role = role;
    }
}

fn handle_live_hub_message(
    hub_arc: &Arc<Mutex<LiveHubState>>,
    sub_id: u64,
    bound_session: &mut Option<(String, PlayerId)>,
    msg: ClientWireMessage,
) {
    let Ok(mut hub) = hub_arc.lock() else {
        return;
    };

    match msg {
        ClientWireMessage::Authenticate {
            session_token,
            match_id,
        } => {
            // Host authenticating into a pending private lobby before Guest arrives
            if !hub.lobby.started
                && match_id == hub.lobby.match_id
                && session_token == hub.lobby.host_token
            {
                *bound_session = Some((match_id.clone(), 0));
                set_sub_role(
                    &mut hub,
                    sub_id,
                    SubscriberRole::Player {
                        match_id: match_id.clone(),
                        player: 0,
                    },
                );
                let wait_msg = ServerWireMessage::LobbyWaiting {
                    room_code: hub.lobby.room_code.clone(),
                    match_id,
                    host_name: hub.lobby.host_name.clone(),
                    host_sovereign: hub.lobby.host_sovereign.clone(),
                };
                push_to_sub(&hub, sub_id, wait_msg);
                return;
            }

            let replies = hub.server.handle_wire_message(
                bound_session,
                ClientWireMessage::Authenticate {
                    session_token,
                    match_id,
                },
            );
            if let Some((ref mid, pid)) = *bound_session {
                set_sub_role(
                    &mut hub,
                    sub_id,
                    SubscriberRole::Player {
                        match_id: mid.clone(),
                        player: pid,
                    },
                );
            }
            for r in replies {
                push_to_sub(&hub, sub_id, r);
            }
        }

        ClientWireMessage::JoinPrivateRoom {
            room_code,
            player_name,
            sovereign_id,
            deck_cards,
            session_token,
        } => {
            if room_code.trim().to_uppercase() != hub.lobby.room_code {
                push_to_sub(
                    &hub,
                    sub_id,
                    ServerWireMessage::CommandRejected {
                        command_id: "join_room".into(),
                        reason: format!("Invalid room code '{}'", room_code.trim()),
                        current_state_version: 0,
                    },
                );
                return;
            }
            if hub.lobby.started {
                // Allow same guest token to seamlessly reconnect if match already started
                if hub.lobby.guest_token.as_deref() == Some(session_token.as_str()) {
                    let mid = hub.lobby.match_id.clone();
                    let replies = hub.server.handle_wire_message(
                        bound_session,
                        ClientWireMessage::Reconnect {
                            session_token,
                            match_id: mid.clone(),
                            last_confirmed_event_seq: 0,
                        },
                    );
                    set_sub_role(
                        &mut hub,
                        sub_id,
                        SubscriberRole::Player {
                            match_id: mid,
                            player: 1,
                        },
                    );
                    for r in replies {
                        push_to_sub(&hub, sub_id, r);
                    }
                    return;
                }
                push_to_sub(
                    &hub,
                    sub_id,
                    ServerWireMessage::CommandRejected {
                        command_id: "join_room".into(),
                        reason: "Room already has 2 players (join as Spectator instead)".into(),
                        current_state_version: 0,
                    },
                );
                return;
            }

            let cfg = MatchRoomConfig {
                match_id: hub.lobby.match_id.clone(),
                player_tokens: [hub.lobby.host_token.clone(), session_token.clone()],
                spectator_delay_secs: hub.lobby.spectator_delay_secs,
                reveal_hands_secret: hub.lobby.reveal_hands_secret.clone(),
                max_commands_per_second: 12,
            };
            match LiveMatchRoom::new(
                cfg,
                hub.lobby.ruleset.clone(),
                hub.lobby.catalog.clone(),
                hub.lobby.seed,
                hub.lobby.host_sovereign.clone(),
                hub.lobby.host_deck.clone(),
                sovereign_id,
                deck_cards,
            ) {
                Ok(room) => {
                    let mid = hub.lobby.match_id.clone();
                    let view_p0 = room.engine.state.project_for_player(0);
                    let view_p1 = room.engine.state.project_for_player(1);
                    let last_seq = room.engine.state.event_seq;
                    hub.server.register_room(room);
                    hub.lobby.started = true;
                    hub.lobby.guest_token = Some(session_token);
                    let clean_guest = if player_name.trim().is_empty() {
                        "Retador".to_string()
                    } else {
                        player_name.trim().to_string()
                    };
                    hub.lobby.guest_name = Some(clean_guest.clone());
                    let host_name = hub.lobby.host_name.clone();

                    *bound_session = Some((mid.clone(), 1));
                    set_sub_role(
                        &mut hub,
                        sub_id,
                        SubscriberRole::Player {
                            match_id: mid.clone(),
                            player: 1,
                        },
                    );

                    // Push Authenticated + OpponentStatus to BOTH Host (P0) and Guest (P1)!
                    for sub in &hub.subscribers {
                        match &sub.role {
                            SubscriberRole::Player { match_id, player } if match_id == &mid => {
                                if *player == 0 {
                                    let _ = sub.tx.send(ServerWireMessage::Authenticated {
                                        player: 0,
                                        match_id: mid.clone(),
                                        view: view_p0.clone(),
                                        last_event_seq: last_seq,
                                    });
                                    let _ = sub.tx.send(ServerWireMessage::OpponentStatus {
                                        connected: true,
                                        player_name: clean_guest.clone(),
                                        reconnecting: false,
                                    });
                                } else {
                                    let _ = sub.tx.send(ServerWireMessage::Authenticated {
                                        player: 1,
                                        match_id: mid.clone(),
                                        view: view_p1.clone(),
                                        last_event_seq: last_seq,
                                    });
                                    let _ = sub.tx.send(ServerWireMessage::OpponentStatus {
                                        connected: true,
                                        player_name: host_name.clone(),
                                        reconnecting: false,
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    push_to_sub(
                        &hub,
                        sub_id,
                        ServerWireMessage::CommandRejected {
                            command_id: "join_room".into(),
                            reason: format!("Failed to initialize match: {e}"),
                            current_state_version: 0,
                        },
                    );
                }
            }
        }

        ClientWireMessage::Reconnect {
            session_token,
            match_id,
            last_confirmed_event_seq,
        } => {
            if !hub.lobby.started
                && match_id == hub.lobby.match_id
                && session_token == hub.lobby.host_token
            {
                *bound_session = Some((match_id.clone(), 0));
                set_sub_role(
                    &mut hub,
                    sub_id,
                    SubscriberRole::Player {
                        match_id: match_id.clone(),
                        player: 0,
                    },
                );
                let wait_msg = ServerWireMessage::LobbyWaiting {
                    room_code: hub.lobby.room_code.clone(),
                    match_id,
                    host_name: hub.lobby.host_name.clone(),
                    host_sovereign: hub.lobby.host_sovereign.clone(),
                };
                push_to_sub(&hub, sub_id, wait_msg);
                return;
            }

            let replies = hub.server.handle_wire_message(
                bound_session,
                ClientWireMessage::Reconnect {
                    session_token,
                    match_id: match_id.clone(),
                    last_confirmed_event_seq,
                },
            );
            if let Some((ref mid, pid)) = *bound_session {
                set_sub_role(
                    &mut hub,
                    sub_id,
                    SubscriberRole::Player {
                        match_id: mid.clone(),
                        player: pid,
                    },
                );
                // Notify opponent that this player is back online!
                let other = if pid == 0 { 1 } else { 0 };
                let my_name = if pid == 0 {
                    hub.lobby.host_name.clone()
                } else {
                    hub.lobby
                        .guest_name
                        .clone()
                        .unwrap_or_else(|| "Guest".into())
                };
                for sub in &hub.subscribers {
                    if matches!(&sub.role, SubscriberRole::Player { match_id: m, player } if m == mid && *player == other)
                    {
                        let _ = sub.tx.send(ServerWireMessage::OpponentStatus {
                            connected: true,
                            player_name: my_name.clone(),
                            reconnecting: false,
                        });
                    }
                }
            }
            for r in replies {
                push_to_sub(&hub, sub_id, r);
            }
        }

        ClientWireMessage::SendCommand(env) => {
            let replies = hub
                .server
                .handle_wire_message(bound_session, ClientWireMessage::SendCommand(env));
            let mut broadcast_delta: Option<(String, u64, Vec<luro_rules::RuleEvent>)> = None;
            let mut broadcast_replay: Option<(String, MatchReplay)> = None;

            for r in &replies {
                match r {
                    ServerWireMessage::EventsDelta {
                        state_version,
                        events,
                        ..
                    } => {
                        if let Some((ref mid, _)) = *bound_session {
                            broadcast_delta = Some((mid.clone(), *state_version, events.clone()));
                        }
                    }
                    ServerWireMessage::MatchReplayReady(rep) => {
                        if let Some((ref mid, _)) = *bound_session {
                            broadcast_replay = Some((mid.clone(), rep.clone()));
                        }
                    }
                    _ => {}
                }
            }

            if let Some((mid, state_version, events)) = broadcast_delta {
                // Push per-player anti-cheat projected PlayerView to BOTH P0 and P1!
                let views = hub.server.rooms.get(&mid).map(|room| {
                    [
                        room.engine.state.project_for_player(0),
                        room.engine.state.project_for_player(1),
                    ]
                });
                if let Some([v0, v1]) = views {
                    for sub in &hub.subscribers {
                        if let SubscriberRole::Player { match_id, player } = &sub.role {
                            if match_id == &mid {
                                let v = if *player == 0 { v0.clone() } else { v1.clone() };
                                let _ = sub.tx.send(ServerWireMessage::EventsDelta {
                                    state_version,
                                    events: events.clone(),
                                    view: v,
                                });
                            }
                        }
                    }
                }
                if let Some((rmid, rep)) = broadcast_replay {
                    for sub in &hub.subscribers {
                        if matches!(&sub.role, SubscriberRole::Player { match_id, .. } if match_id == &rmid)
                        {
                            let _ = sub.tx.send(ServerWireMessage::MatchReplayReady(rep.clone()));
                        }
                    }
                }
            } else {
                // CommandRejected -> send only back to the sender
                for r in replies {
                    push_to_sub(&hub, sub_id, r);
                }
            }
        }

        ClientWireMessage::WatchAsSpectator {
            match_id,
            reveal_hands_token,
        } => {
            let resolved_match_id = if match_id.is_empty()
                || match_id.eq_ignore_ascii_case(&hub.lobby.room_code)
            {
                hub.lobby.match_id.clone()
            } else {
                match_id
            };
            set_sub_role(
                &mut hub,
                sub_id,
                SubscriberRole::Spectator {
                    match_id: resolved_match_id.clone(),
                    reveal_hands_token: reveal_hands_token.clone(),
                },
            );
            if !hub.lobby.started {
                let wait_msg = ServerWireMessage::LobbyWaiting {
                    room_code: hub.lobby.room_code.clone(),
                    match_id: resolved_match_id,
                    host_name: hub.lobby.host_name.clone(),
                    host_sovereign: hub.lobby.host_sovereign.clone(),
                };
                push_to_sub(&hub, sub_id, wait_msg);
                return;
            }
            let replies = hub.server.handle_wire_message(
                bound_session,
                ClientWireMessage::WatchAsSpectator {
                    match_id: resolved_match_id,
                    reveal_hands_token,
                },
            );
            for r in replies {
                push_to_sub(&hub, sub_id, r);
            }
        }

        ClientWireMessage::Heartbeat { client_time_ms } => {
            let replies = hub
                .server
                .handle_wire_message(bound_session, ClientWireMessage::Heartbeat { client_time_ms });
            for r in replies {
                push_to_sub(&hub, sub_id, r);
            }
        }
    }
}

/// Discovers open CCG Private/LAN 1v1 rooms on the local network via UDP broadcast.
pub struct CcgLanBrowser;

impl CcgLanBrowser {
    pub fn discover_once(timeout: Duration) -> Vec<CcgLanRoomInfo> {
        Self::discover_on_port(CCG_LAN_DISCOVERY_PORT, timeout)
    }

    pub fn discover_on_port(port: u16, timeout: Duration) -> Vec<CcgLanRoomInfo> {
        let Ok(sock) = UdpSocket::bind("0.0.0.0:0").or_else(|_| UdpSocket::bind("127.0.0.1:0")) else {
            return Vec::new();
        };
        let _ = sock.set_broadcast(true);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(50)));

        let payload = serde_json::to_vec(&CcgLanPacket::Discover).ok();
        let send_probe = |s: &UdpSocket| {
            if let Some(ref bytes) = payload {
                let _ = s.send_to(bytes, ("255.255.255.255", port));
                let _ = s.send_to(bytes, ("127.0.0.1", port));
            }
        };
        send_probe(&sock);

        let start = Instant::now();
        let mut last_probe = Instant::now();
        let mut found: Vec<CcgLanRoomInfo> = Vec::new();
        let mut buf = [0u8; 2048];

        while start.elapsed() < timeout {
            if last_probe.elapsed() >= Duration::from_millis(90) {
                send_probe(&sock);
                last_probe = Instant::now();
            }
            if let Ok((n, src)) = sock.recv_from(&mut buf) {
                if let Ok(CcgLanPacket::RoomBeacon {
                    room_code,
                    match_id,
                    host_name,
                    host_sovereign,
                    ws_port,
                    in_progress,
                    spectator_delay_secs,
                }) = serde_json::from_slice::<CcgLanPacket>(&buf[..n])
                {
                    let connect_addr = format!("{}:{ws_port}", src.ip());
                    if !found.iter().any(|r| r.room_code == room_code && r.connect_addr == connect_addr)
                    {
                        found.push(CcgLanRoomInfo {
                            room_code,
                            match_id,
                            host_name,
                            host_sovereign,
                            connect_addr,
                            in_progress,
                            spectator_delay_secs,
                        });
                    }
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod hub_tests {
    use super::*;
    use luro_rules::{CardDefinition, Rarity, RuleCommand, RuleCommandEnvelope, RuleOp, SovereignDefinition, TargetFilter};

    #[test]
    fn live_hub_pushes_per_player_views_handles_reconnect_and_broadcasts_replay() {
        let mut cat = CardCatalog::new(1);
        cat.register_sovereign(SovereignDefinition {
            id: "sov_aurelia".into(),
            name_key: "sov.aurelia".into(),
            faction: "Celestial".into(),
            power_cost: 2,
            power_target: TargetFilter::OwnSovereign,
            power_op: RuleOp::Heal { amount: 2 },
        });
        cat.register_sovereign(SovereignDefinition {
            id: "sov_malachar".into(),
            name_key: "sov.malachar".into(),
            faction: "Legion".into(),
            power_cost: 2,
            power_target: TargetFilter::EnemySovereign,
            power_op: RuleOp::DealDamage { amount: 2, pierce_armor: false },
        });
        cat.register_card(CardDefinition::creature("cel_sentinel", "Celestial", Rarity::Common, 1, 2, 2));
        cat.register_card(CardDefinition::creature("leg_reaper", "Legion", Rarity::Common, 1, 2, 1));

        let hub = Arc::new(Mutex::new(LiveHubState {
            server: AuthoritativeMatchServer::new(),
            lobby: PendingPrivateLobby {
                room_code: "HUB999".into(),
                match_id: "hub_m1".into(),
                host_name: "HostA".into(),
                guest_name: None,
                host_token: "tok_h".into(),
                guest_token: None,
                host_sovereign: "sov_aurelia".into(),
                host_deck: vec!["cel_sentinel".into(); 12],
                ruleset: RulesetConfig::default(),
                catalog: cat.clone(),
                seed: 99,
                spectator_delay_secs: 0,
                reveal_hands_secret: None,
                started: false,
            },
            subscribers: Vec::new(),
        }));

        let (tx0, rx0) = mpsc::channel();
        let (tx1, rx1) = mpsc::channel();
        {
            let mut g = hub.lock().unwrap();
            g.subscribers.push(SubscriberHandle { id: 1, role: SubscriberRole::Unbound, tx: tx0 });
            g.subscribers.push(SubscriberHandle { id: 2, role: SubscriberRole::Unbound, tx: tx1 });
        }

        let mut sess0 = None;
        let mut sess1 = None;

        // 1. Host enters waiting lobby
        handle_live_hub_message(&hub, 1, &mut sess0, ClientWireMessage::Authenticate {
            session_token: "tok_h".into(),
            match_id: "hub_m1".into(),
        });
        assert!(matches!(rx0.try_recv().unwrap(), ServerWireMessage::LobbyWaiting { .. }));

        // 2. Guest joins with own deck -> BOTH receive Authenticated + OpponentStatus
        handle_live_hub_message(&hub, 2, &mut sess1, ClientWireMessage::JoinPrivateRoom {
            room_code: "hub999".into(),
            player_name: "GuestB".into(),
            sovereign_id: "sov_malachar".into(),
            deck_cards: vec!["leg_reaper".into(); 12],
            session_token: "tok_g".into(),
        });
        assert!(matches!(rx0.try_recv().unwrap(), ServerWireMessage::Authenticated { player: 0, .. }));
        assert!(matches!(rx0.try_recv().unwrap(), ServerWireMessage::OpponentStatus { connected: true, .. }));
        assert!(matches!(rx1.try_recv().unwrap(), ServerWireMessage::Authenticated { player: 1, .. }));
        assert!(matches!(rx1.try_recv().unwrap(), ServerWireMessage::OpponentStatus { connected: true, .. }));

        // 3. P0 submits Mulligan -> BOTH receive EventsDelta with their OWN viewer ID!
        handle_live_hub_message(&hub, 1, &mut sess0, ClientWireMessage::SendCommand(RuleCommandEnvelope {
            command_id: "c1".into(),
            match_id: "hub_m1".into(),
            expected_state_version: None,
            actor: 0,
            command: RuleCommand::SubmitMulligan { replace_instance_ids: vec![] },
        }));
        match rx0.try_recv().unwrap() {
            ServerWireMessage::EventsDelta { view, .. } => assert_eq!(view.viewer, 0),
            other => panic!("expected P0 EventsDelta, got {other:?}"),
        }
        match rx1.try_recv().unwrap() {
            ServerWireMessage::EventsDelta { view, .. } => {
                assert_eq!(view.viewer, 1);
                assert!(view.players[0].mulligan_done);
                assert!(!view.players[1].mulligan_done);
            }
            other => panic!("expected P1 EventsDelta, got {other:?}"),
        }

        // 4. P1 reconnects on a new subscriber channel -> gets Authenticated + missed delta, P0 gets OpponentStatus
        let (tx1b, rx1b) = mpsc::channel();
        hub.lock().unwrap().subscribers.push(SubscriberHandle { id: 3, role: SubscriberRole::Unbound, tx: tx1b });
        let mut sess1b = None;
        handle_live_hub_message(&hub, 3, &mut sess1b, ClientWireMessage::Reconnect {
            session_token: "tok_g".into(),
            match_id: "hub_m1".into(),
            last_confirmed_event_seq: 0,
        });
        assert!(matches!(rx1b.try_recv().unwrap(), ServerWireMessage::Authenticated { player: 1, .. }));
        assert!(matches!(rx1b.try_recv().unwrap(), ServerWireMessage::EventsDelta { .. }));
        assert!(matches!(rx0.try_recv().unwrap(), ServerWireMessage::OpponentStatus { connected: true, .. }));

        // 5. P0 concedes -> BOTH receive EventsDelta + MatchReplayReady
        handle_live_hub_message(&hub, 1, &mut sess0, ClientWireMessage::SendCommand(RuleCommandEnvelope {
            command_id: "c2".into(),
            match_id: "hub_m1".into(),
            expected_state_version: None,
            actor: 0,
            command: RuleCommand::Concede,
        }));
        assert!(matches!(rx0.try_recv().unwrap(), ServerWireMessage::EventsDelta { .. }));
        let rep0 = match rx0.try_recv().unwrap() {
            ServerWireMessage::MatchReplayReady(r) => r,
            other => panic!("expected MatchReplayReady, got {other:?}"),
        };
        let replayed = RuleEngine::replay_from_scratch(&rep0, &cat).expect("replay deterministic");
        assert_eq!(replayed.replay.events.len(), rep0.events.len());
    }
}
