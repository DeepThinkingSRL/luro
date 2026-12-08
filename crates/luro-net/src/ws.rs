//! Pure-Rust RFC 6455 WebSocket handshake, framing, wire protocol, and automatic reconnection policy.
//!
//! Zero external async runtime or WebSocket crate dependencies — works identically on native
//! desktop/server sockets and matches browser `wss://` WebSocket clients bit-for-bit.

use crate::NetError;
use luro_rules::{
    CardDefId, MatchReplay, PlayerId, PlayerView, RuleCommandEnvelope, RuleEvent, SpectatorView,
};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// RFC 6455 WebSocket opcodes supported by Luro's authoritative match protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsOpcode {
    Text = 0x1,
    Binary = 0x2,
    Close = 0x8,
    Ping = 0x9,
    Pong = 0xA,
}

/// Decoded WebSocket frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsFrame {
    pub opcode: WsOpcode,
    pub payload: Vec<u8>,
}

/// Messages sent from a game client to `AuthoritativeMatchServer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientWireMessage {
    /// Authenticates this connection using a signed session token (identity is NEVER taken from command body).
    Authenticate {
        session_token: String,
        match_id: String,
    },
    /// Submits an idempotent gameplay intention (`commandId`, `matchId`, `expectedStateVersion`).
    SendCommand(RuleCommandEnvelope),
    /// Requests state resynchronization & delta events after a temporary disconnect.
    Reconnect {
        session_token: String,
        match_id: String,
        last_confirmed_event_seq: u64,
    },
    /// Joins a match as a spectator (subject to server-enforced broadcast delay).
    WatchAsSpectator {
        match_id: String,
        reveal_hands_token: Option<String>,
    },
    /// Joins an open private/LAN match lobby as Guest (Player 1) with their own Sovereign & Deck.
    JoinPrivateRoom {
        room_code: String,
        player_name: String,
        sovereign_id: String,
        deck_cards: Vec<CardDefId>,
        session_token: String,
    },
    /// Lightweight keepalive ping with client timestamp in ms for RTT/p95 tracking.
    Heartbeat { client_time_ms: u64 },
}

/// Authoritative responses pushed from `AuthoritativeMatchServer` to connected clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerWireMessage {
    /// Host or guest waiting inside an open private/LAN room before the match starts.
    LobbyWaiting {
        room_code: String,
        match_id: String,
        host_name: String,
        host_sovereign: String,
    },
    /// Live opponent connection status update (joined, dropped, reconnected).
    OpponentStatus {
        connected: bool,
        player_name: String,
        reconnecting: bool,
    },
    Authenticated {
        player: PlayerId,
        match_id: String,
        view: PlayerView,
        last_event_seq: u64,
    },
    EventsDelta {
        state_version: u64,
        events: Vec<RuleEvent>,
        view: PlayerView,
    },
    SpectatorSnapshot {
        view: SpectatorView,
        delayed_by_secs: u32,
    },
    CommandRejected {
        command_id: String,
        reason: String,
        current_state_version: u64,
    },
    MatchReplayReady(MatchReplay),
    HeartbeatAck {
        client_time_ms: u64,
        server_turn_clock_secs: u32,
    },
}

/// Exponential backoff & absence-tolerance policy for seamless match reconnection (GDD Cap. 18.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconnectPolicy {
    pub base_delay_secs: f32,
    pub max_delay_secs: f32,
    pub max_attempts: u32,
    pub total_absence_tolerance_secs: f32,
    pub attempts: u32,
    pub accumulated_absence_secs: f32,
    pub last_confirmed_event_seq: u64,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            base_delay_secs: 0.5,
            max_delay_secs: 10.0,
            max_attempts: 12,
            total_absence_tolerance_secs: 90.0,
            attempts: 0,
            accumulated_absence_secs: 0.0,
            last_confirmed_event_seq: 0,
        }
    }
}

impl ReconnectPolicy {
    pub fn next_backoff_secs(&mut self) -> Option<f32> {
        if self.attempts >= self.max_attempts
            || self.accumulated_absence_secs >= self.total_absence_tolerance_secs
        {
            return None;
        }
        let delay = (self.base_delay_secs * 2.0_f32.powi(self.attempts as i32))
            .min(self.max_delay_secs);
        self.attempts += 1;
        self.accumulated_absence_secs += delay;
        Some(delay)
    }

    pub fn record_connected(&mut self, confirmed_seq: u64) {
        self.attempts = 0;
        self.last_confirmed_event_seq = self.last_confirmed_event_seq.max(confirmed_seq);
    }

    pub fn build_reconnect_message(&self, session_token: &str, match_id: &str) -> ClientWireMessage {
        ClientWireMessage::Reconnect {
            session_token: session_token.to_string(),
            match_id: match_id.to_string(),
            last_confirmed_event_seq: self.last_confirmed_event_seq,
        }
    }
}

/// Computes the exact RFC 6455 `Sec-WebSocket-Accept` header from a client `Sec-WebSocket-Key`.
pub fn compute_websocket_accept(client_key: &str) -> String {
    let mut input = String::with_capacity(client_key.len() + WS_GUID.len());
    input.push_str(client_key.trim());
    input.push_str(WS_GUID);
    let digest = sha1_bytes(input.as_bytes());
    base64_std_encode(&digest)
}

/// Encodes a WebSocket frame (`masked = true` for client->server per RFC 6455 §5.3).
pub fn encode_ws_frame(opcode: WsOpcode, payload: &[u8], masked: bool, mask_key: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode as u8)); // FIN = 1
    let mask_bit = if masked { 0x80 } else { 0x00 };
    let len = payload.len();
    if len <= 125 {
        out.push(mask_bit | (len as u8));
    } else if len <= 65535 {
        out.push(mask_bit | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(mask_bit | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    if masked {
        out.extend_from_slice(&mask_key);
        for (i, &b) in payload.iter().enumerate() {
            out.push(b ^ mask_key[i & 3]);
        }
    } else {
        out.extend_from_slice(payload);
    }
    out
}

/// Decodes one RFC 6455 WebSocket frame from any `Read` stream.
pub fn decode_ws_frame<R: Read>(reader: &mut R) -> Result<WsFrame, NetError> {
    let mut hdr = [0u8; 2];
    reader.read_exact(&mut hdr)?;
    let opcode = match hdr[0] & 0x0F {
        0x1 => WsOpcode::Text,
        0x2 => WsOpcode::Binary,
        0x8 => WsOpcode::Close,
        0x9 => WsOpcode::Ping,
        0xA => WsOpcode::Pong,
        other => {
            return Err(NetError::InvalidAddress(format!(
                "unsupported ws opcode 0x{other:x}"
            )));
        }
    };
    let masked = (hdr[1] & 0x80) != 0;
    let len_code = hdr[1] & 0x7F;
    let payload_len: usize = match len_code {
        0..=125 => len_code as usize,
        126 => {
            let mut b = [0u8; 2];
            reader.read_exact(&mut b)?;
            u16::from_be_bytes(b) as usize
        }
        _ => {
            let mut b = [0u8; 8];
            reader.read_exact(&mut b)?;
            u64::from_be_bytes(b) as usize
        }
    };
    if payload_len > 4 * 1024 * 1024 {
        return Err(NetError::InvalidAddress("ws frame exceeds 4 MiB limit".into()));
    }
    let mask_key = if masked {
        let mut k = [0u8; 4];
        reader.read_exact(&mut k)?;
        k
    } else {
        [0u8; 4]
    };
    let mut payload = vec![0u8; payload_len];
    reader.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask_key[i & 3];
        }
    }
    Ok(WsFrame { opcode, payload })
}

/// Non-corrupting short-timeout WebSocket frame decoder for responsive full-duplex loops.
/// Returns `Ok(None)` if no frame starts within `poll_timeout`; once byte 0 is read, reads the
/// complete frame with a generous timeout so frames are never partially consumed.
pub fn decode_ws_frame_try(
    stream: &mut TcpStream,
    poll_timeout: Duration,
) -> Result<Option<WsFrame>, NetError> {
    let _ = stream.set_read_timeout(Some(poll_timeout));
    let mut first = [0u8; 1];
    match stream.read(&mut first) {
        Ok(0) => return Err(NetError::InvalidAddress("websocket closed by peer".into())),
        Ok(_) => {}
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            return Ok(None);
        }
        Err(e) => return Err(NetError::Io(e)),
    }

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut second = [0u8; 1];
    stream.read_exact(&mut second)?;
    let opcode = match first[0] & 0x0F {
        0x1 => WsOpcode::Text,
        0x2 => WsOpcode::Binary,
        0x8 => WsOpcode::Close,
        0x9 => WsOpcode::Ping,
        0xA => WsOpcode::Pong,
        other => {
            return Err(NetError::InvalidAddress(format!(
                "unsupported ws opcode 0x{other:x}"
            )));
        }
    };
    let masked = (second[0] & 0x80) != 0;
    let len_code = second[0] & 0x7F;
    let payload_len: usize = match len_code {
        0..=125 => len_code as usize,
        126 => {
            let mut b = [0u8; 2];
            stream.read_exact(&mut b)?;
            u16::from_be_bytes(b) as usize
        }
        _ => {
            let mut b = [0u8; 8];
            stream.read_exact(&mut b)?;
            u64::from_be_bytes(b) as usize
        }
    };
    if payload_len > 4 * 1024 * 1024 {
        return Err(NetError::InvalidAddress(
            "ws frame exceeds 4 MiB limit".into(),
        ));
    }
    let mask_key = if masked {
        let mut k = [0u8; 4];
        stream.read_exact(&mut k)?;
        k
    } else {
        [0u8; 4]
    };
    let mut payload = vec![0u8; payload_len];
    stream.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask_key[i & 3];
        }
    }
    Ok(Some(WsFrame { opcode, payload }))
}

/// Synchronous RFC 6455 WebSocket client for connecting to an `AuthoritativeMatchServer`.
pub struct MatchWsClient {
    stream: TcpStream,
    mask_counter: u32,
    pub reconnect: ReconnectPolicy,
}

impl MatchWsClient {
    pub fn connect(addr: &str, path: &str) -> Result<Self, NetError> {
        let mut stream = TcpStream::connect(addr)?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let client_key = "dGhlIHNhbXBsZSBub25jZQ==";
        let expected_accept = compute_websocket_accept(client_key);

        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {client_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes())?;
        stream.flush()?;

        let mut reader = BufReader::new(stream.try_clone()?);
        let mut status = String::new();
        reader.read_line(&mut status)?;
        if !status.contains("101") {
            return Err(NetError::InvalidAddress(format!(
                "ws handshake rejected: {}",
                status.trim()
            )));
        }
        let mut got_accept = false;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let tr = line.trim();
            if tr.is_empty() {
                break;
            }
            if let Some((k, v)) = tr.split_once(':') {
                if k.eq_ignore_ascii_case("sec-websocket-accept") && v.trim() == expected_accept {
                    got_accept = true;
                }
            }
        }
        if !got_accept {
            return Err(NetError::InvalidAddress(
                "missing or invalid Sec-WebSocket-Accept".into(),
            ));
        }

        Ok(Self {
            stream,
            mask_counter: 0x1357_9BDF,
            reconnect: ReconnectPolicy::default(),
        })
    }

    pub fn send_message(&mut self, msg: &ClientWireMessage) -> Result<(), NetError> {
        let json = serde_json::to_vec(msg)?;
        self.mask_counter = self.mask_counter.wrapping_mul(1664525).wrapping_add(1013904223);
        let frame = encode_ws_frame(WsOpcode::Text, &json, true, self.mask_counter.to_be_bytes());
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        Ok(())
    }

    pub fn recv_message(&mut self) -> Result<ServerWireMessage, NetError> {
        loop {
            let frame = decode_ws_frame(&mut self.stream)?;
            match frame.opcode {
                WsOpcode::Text => {
                    let msg: ServerWireMessage = serde_json::from_slice(&frame.payload)?;
                    if let ServerWireMessage::EventsDelta { ref events, .. } = msg {
                        if let Some(last) = events.last() {
                            self.reconnect.record_connected(last.seq);
                        }
                    } else if let ServerWireMessage::Authenticated { last_event_seq, .. } = msg {
                        self.reconnect.record_connected(last_event_seq);
                    }
                    return Ok(msg);
                }
                WsOpcode::Ping => {
                    let pong = encode_ws_frame(WsOpcode::Pong, &frame.payload, true, [1, 2, 3, 4]);
                    let _ = self.stream.write_all(&pong);
                }
                WsOpcode::Close => {
                    return Err(NetError::InvalidAddress("websocket closed by server".into()));
                }
                _ => {}
            }
        }
    }
}

/// Live connection status reported by `AsyncMatchWsClient`.
#[derive(Debug, Clone, PartialEq)]
pub enum WsConnState {
    Connecting,
    LobbyWaiting {
        room_code: String,
    },
    Connected {
        player: Option<PlayerId>,
        match_id: String,
    },
    Reconnecting {
        attempt: u32,
        max_attempts: u32,
        next_retry_secs: f32,
    },
    Disconnected(String),
}

/// Initial handshake intent for `AsyncMatchWsClient`.
#[derive(Debug, Clone)]
pub enum WsClientIntent {
    Authenticate {
        session_token: String,
        match_id: String,
    },
    JoinPrivateRoom {
        room_code: String,
        player_name: String,
        sovereign_id: String,
        deck_cards: Vec<CardDefId>,
        session_token: String,
    },
    WatchAsSpectator {
        match_id: String,
        reveal_hands_token: Option<String>,
    },
}

/// Non-blocking events drained by the UI/game loop each frame from `AsyncMatchWsClient`.
#[derive(Debug, Clone)]
pub enum ClientNetEvent {
    StateChanged(WsConnState),
    ServerMessage(ServerWireMessage),
    LatencyUpdated {
        rtt_ms: u32,
        server_turn_clock_secs: u32,
    },
    Error(String),
}

/// Background-threaded RFC 6455 WebSocket match client with zero UI blocking,
/// automatic `ReconnectPolicy` exponential backoff, and live Heartbeat RTT measurement.
pub struct AsyncMatchWsClient {
    tx_out: Sender<ClientWireMessage>,
    rx_in: Receiver<ClientNetEvent>,
    shutdown: Arc<AtomicBool>,
    pub state: WsConnState,
    pub rtt_ms: u32,
    pub server_turn_clock_secs: u32,
}

impl AsyncMatchWsClient {
    pub fn spawn(
        server_addr: String,
        path: String,
        intent: WsClientIntent,
        reconnect_policy: ReconnectPolicy,
    ) -> Self {
        let (tx_out, rx_out) = mpsc::channel::<ClientWireMessage>();
        let (tx_in, rx_in) = mpsc::channel::<ClientNetEvent>();
        let shutdown = Arc::new(AtomicBool::new(false));
        let run_flag = Arc::clone(&shutdown);

        std::thread::spawn(move || {
            run_async_ws_worker(
                server_addr,
                path,
                intent,
                reconnect_policy,
                rx_out,
                tx_in,
                run_flag,
            );
        });

        Self {
            tx_out,
            rx_in,
            shutdown,
            state: WsConnState::Connecting,
            rtt_ms: 0,
            server_turn_clock_secs: 0,
        }
    }

    /// Queues an authoritative gameplay command or wire message without blocking the render thread.
    pub fn send(&self, msg: ClientWireMessage) -> bool {
        self.tx_out.send(msg).is_ok()
    }

    /// Drains all incoming server messages & connection state updates ready on this frame.
    pub fn poll_events(&mut self) -> Vec<ClientNetEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx_in.try_recv() {
            match &ev {
                ClientNetEvent::StateChanged(st) => self.state = st.clone(),
                ClientNetEvent::LatencyUpdated {
                    rtt_ms,
                    server_turn_clock_secs,
                } => {
                    self.rtt_ms = *rtt_ms;
                    self.server_turn_clock_secs = *server_turn_clock_secs;
                }
                _ => {}
            }
            out.push(ev);
        }
        out
    }

    pub fn disconnect(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

impl Drop for AsyncMatchWsClient {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn run_async_ws_worker(
    server_addr: String,
    path: String,
    intent: WsClientIntent,
    mut policy: ReconnectPolicy,
    rx_out: Receiver<ClientWireMessage>,
    tx_in: Sender<ClientNetEvent>,
    shutdown: Arc<AtomicBool>,
) {
    let mut authed_session: Option<(String, String, Option<PlayerId>)> = None; // (token, match_id, player)
    let mut has_ever_authenticated = false;
    let mut mask_counter: u32 = 0x2468_ACE1;

    while !shutdown.load(Ordering::SeqCst) {
        if !has_ever_authenticated {
            let _ = tx_in.send(ClientNetEvent::StateChanged(WsConnState::Connecting));
        }

        let conn_res = MatchWsClient::connect(&server_addr, &path);
        let mut client = match conn_res {
            Ok(c) => c,
            Err(e) => {
                let _ = tx_in.send(ClientNetEvent::Error(format!("Connect error: {e}")));
                if let Some(delay) = policy.next_backoff_secs() {
                    let _ = tx_in.send(ClientNetEvent::StateChanged(WsConnState::Reconnecting {
                        attempt: policy.attempts,
                        max_attempts: policy.max_attempts,
                        next_retry_secs: delay,
                    }));
                    if !sleep_interruptible(Duration::from_secs_f32(delay), &shutdown) {
                        break;
                    }
                    continue;
                } else {
                    let _ = tx_in.send(ClientNetEvent::StateChanged(WsConnState::Disconnected(
                        format!("Could not reach {server_addr}: {e}"),
                    )));
                    break;
                }
            }
        };

        // Send initial handshake or seamless Reconnect delta request!
        let init_msg = if has_ever_authenticated {
            if let Some((ref tok, ref mid, Some(_))) = authed_session {
                policy.build_reconnect_message(tok, mid)
            } else {
                build_intent_message(&intent)
            }
        } else {
            build_intent_message(&intent)
        };

        if let Err(e) = client.send_message(&init_msg) {
            let _ = tx_in.send(ClientNetEvent::Error(format!("Handshake send failed: {e}")));
            continue;
        }

        let mut last_heartbeat = Instant::now();
        let mut disconnect_reason = String::new();

        while !shutdown.load(Ordering::SeqCst) {
            // 1. Drain outbound gameplay commands immediately
            let mut write_failed = false;
            while let Ok(out_msg) = rx_out.try_recv() {
                if let Err(e) = client.send_message(&out_msg) {
                    disconnect_reason = format!("Send failed: {e}");
                    write_failed = true;
                    break;
                }
            }
            if write_failed {
                break;
            }

            // 2. Periodic Heartbeat every 2.0s for live RTT ms & turn clock sync
            if last_heartbeat.elapsed() >= Duration::from_secs(2) {
                last_heartbeat = Instant::now();
                if let Err(e) = client.send_message(&ClientWireMessage::Heartbeat {
                    client_time_ms: now_epoch_ms(),
                }) {
                    disconnect_reason = format!("Heartbeat failed: {e}");
                    break;
                }
            }

            // 3. Poll incoming server frames (25ms slice, zero corruption)
            match decode_ws_frame_try(&mut client.stream, Duration::from_millis(25)) {
                Ok(None) => {}
                Ok(Some(frame)) => match frame.opcode {
                    WsOpcode::Text => match serde_json::from_slice::<ServerWireMessage>(&frame.payload) {
                        Ok(msg) => {
                            match &msg {
                                ServerWireMessage::LobbyWaiting { room_code, .. } => {
                                    policy.attempts = 0;
                                    let _ = tx_in.send(ClientNetEvent::StateChanged(
                                        WsConnState::LobbyWaiting {
                                            room_code: room_code.clone(),
                                        },
                                    ));
                                }
                                ServerWireMessage::Authenticated {
                                    player,
                                    match_id,
                                    last_event_seq,
                                    ..
                                } => {
                                    policy.record_connected(*last_event_seq);
                                    has_ever_authenticated = true;
                                    let tok = intent_token(&intent).unwrap_or_default();
                                    authed_session = Some((tok, match_id.clone(), Some(*player)));
                                    let _ = tx_in.send(ClientNetEvent::StateChanged(
                                        WsConnState::Connected {
                                            player: Some(*player),
                                            match_id: match_id.clone(),
                                        },
                                    ));
                                }
                                ServerWireMessage::EventsDelta { events, .. } => {
                                    if let Some(last) = events.last() {
                                        policy.record_connected(last.seq);
                                    }
                                }
                                ServerWireMessage::SpectatorSnapshot { view, .. } => {
                                    policy.attempts = 0;
                                    has_ever_authenticated = true;
                                    let _ = tx_in.send(ClientNetEvent::StateChanged(
                                        WsConnState::Connected {
                                            player: None,
                                            match_id: view.match_id.clone(),
                                        },
                                    ));
                                }
                                ServerWireMessage::HeartbeatAck {
                                    client_time_ms,
                                    server_turn_clock_secs,
                                } => {
                                    let rtt = now_epoch_ms().saturating_sub(*client_time_ms) as u32;
                                    let _ = tx_in.send(ClientNetEvent::LatencyUpdated {
                                        rtt_ms: rtt.min(9999),
                                        server_turn_clock_secs: *server_turn_clock_secs,
                                    });
                                    continue;
                                }
                                _ => {}
                            }
                            let _ = tx_in.send(ClientNetEvent::ServerMessage(msg));
                        }
                        Err(e) => {
                            let _ = tx_in.send(ClientNetEvent::Error(format!("JSON decode error: {e}")));
                        }
                    },
                    WsOpcode::Ping => {
                        mask_counter = mask_counter.wrapping_mul(1664525).wrapping_add(1013904223);
                        let pong = encode_ws_frame(
                            WsOpcode::Pong,
                            &frame.payload,
                            true,
                            mask_counter.to_be_bytes(),
                        );
                        let _ = client.stream.write_all(&pong);
                        let _ = client.stream.flush();
                    }
                    WsOpcode::Close => {
                        disconnect_reason = "Server closed connection".into();
                        break;
                    }
                    _ => {}
                },
                Err(e) => {
                    disconnect_reason = format!("{e}");
                    break;
                }
            }
        }

        if shutdown.load(Ordering::SeqCst) {
            let close = encode_ws_frame(WsOpcode::Close, &[], true, [7, 8, 9, 10]);
            let _ = client.stream.write_all(&close);
            let _ = tx_in.send(ClientNetEvent::StateChanged(WsConnState::Disconnected(
                "Disconnected".into(),
            )));
            break;
        }

        if let Some(delay) = policy.next_backoff_secs() {
            let _ = tx_in.send(ClientNetEvent::StateChanged(WsConnState::Reconnecting {
                attempt: policy.attempts,
                max_attempts: policy.max_attempts,
                next_retry_secs: delay,
            }));
            if !sleep_interruptible(Duration::from_secs_f32(delay), &shutdown) {
                break;
            }
        } else {
            let _ = tx_in.send(ClientNetEvent::StateChanged(WsConnState::Disconnected(
                if disconnect_reason.is_empty() {
                    "Reconnection attempts exhausted".into()
                } else {
                    disconnect_reason
                },
            )));
            break;
        }
    }
}

fn build_intent_message(intent: &WsClientIntent) -> ClientWireMessage {
    match intent {
        WsClientIntent::Authenticate {
            session_token,
            match_id,
        } => ClientWireMessage::Authenticate {
            session_token: session_token.clone(),
            match_id: match_id.clone(),
        },
        WsClientIntent::JoinPrivateRoom {
            room_code,
            player_name,
            sovereign_id,
            deck_cards,
            session_token,
        } => ClientWireMessage::JoinPrivateRoom {
            room_code: room_code.clone(),
            player_name: player_name.clone(),
            sovereign_id: sovereign_id.clone(),
            deck_cards: deck_cards.clone(),
            session_token: session_token.clone(),
        },
        WsClientIntent::WatchAsSpectator {
            match_id,
            reveal_hands_token,
        } => ClientWireMessage::WatchAsSpectator {
            match_id: match_id.clone(),
            reveal_hands_token: reveal_hands_token.clone(),
        },
    }
}

fn intent_token(intent: &WsClientIntent) -> Option<String> {
    match intent {
        WsClientIntent::Authenticate { session_token, .. }
        | WsClientIntent::JoinPrivateRoom { session_token, .. } => Some(session_token.clone()),
        WsClientIntent::WatchAsSpectator { .. } => None,
    }
}

fn sleep_interruptible(dur: Duration, shutdown: &AtomicBool) -> bool {
    let start = Instant::now();
    while start.elapsed() < dur {
        if shutdown.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    !shutdown.load(Ordering::SeqCst)
}

/// Performs server-side RFC 6455 HTTP Upgrade handshake on an accepted `TcpStream`.
pub fn accept_ws_handshake(stream: &mut TcpStream) -> Result<(), NetError> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut client_key = None;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let tr = line.trim();
        if tr.is_empty() {
            break;
        }
        if let Some((k, v)) = tr.split_once(':') {
            if k.eq_ignore_ascii_case("sec-websocket-key") {
                client_key = Some(v.trim().to_string());
            }
        }
    }
    let key = client_key
        .ok_or_else(|| NetError::InvalidAddress("missing Sec-WebSocket-Key".into()))?;
    let accept = compute_websocket_accept(&key);
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()?;
    Ok(())
}

// Pure-Rust RFC 3174 SHA-1 (used strictly for RFC 6455 WebSocket handshake accept header).
fn sha1_bytes(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, &word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn base64_std_encode(input: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let t = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((t >> 18) & 63) as usize] as char);
        out.push(TBL[((t >> 12) & 63) as usize] as char);
        out.push(if i + 1 < input.len() { TBL[((t >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < input.len() { TBL[(t & 63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}
