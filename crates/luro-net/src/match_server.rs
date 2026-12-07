//! Authoritative Match Server hosting deterministic `luro-rules` rooms with session auth,
//! rate limiting, idempotent reconnection deltas, and delayed `SpectatorView` broadcast.

use crate::ws::{
    accept_ws_handshake, decode_ws_frame, encode_ws_frame, ClientWireMessage, ServerWireMessage,
    WsOpcode,
};
use crate::NetError;
use luro_rules::{
    CardCatalog, CardDefId, MatchReplay, MatchStatus, PlayerId, RuleEngine, RulesetConfig,
    SpectatorView,
};
use std::collections::{BTreeMap, VecDeque};
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
