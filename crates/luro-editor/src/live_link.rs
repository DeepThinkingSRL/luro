//! Local TCP Live-Link Bridge (`127.0.0.1:7799`) connecting external MCP clients
//! (`luro-mcp` / Antigravity / Claude / ChatGPT / Cursor) to a live `luro-editor` window.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

pub const LIVE_LINK_BIND_ADDR: &str = "127.0.0.1:7799";

#[derive(Debug, Clone)]
pub enum LiveLinkCommand {
    ReloadScene { path: String, label: String },
}

#[derive(Debug, Clone, Default)]
pub struct EditorLiveStatus {
    pub scene_name: String,
    pub scene_path: String,
    pub entity_count: usize,
    pub play_mode: bool,
}

/// Non-blocking background TCP server polled by `LuroEditorApp::update`.
pub struct EditorLiveLink {
    pub active: bool,
    queue: Arc<Mutex<Vec<LiveLinkCommand>>>,
    status: Arc<Mutex<EditorLiveStatus>>,
}

impl EditorLiveLink {
    pub fn start() -> Self {
        let queue = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(Mutex::new(EditorLiveStatus::default()));
        let listener = match TcpListener::bind(LIVE_LINK_BIND_ADDR) {
            Ok(l) => l,
            Err(_) => {
                return Self {
                    active: false,
                    queue,
                    status,
                };
            }
        };

        let q_bg = Arc::clone(&queue);
        let s_bg = Arc::clone(&status);
        std::thread::spawn(move || {
            for stream_res in listener.incoming() {
                let Ok(mut stream) = stream_res else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(250)));
                let mut line = String::new();
                let ok_read = {
                    let mut reader = BufReader::new(&stream);
                    reader.read_line(&mut line).is_ok()
                };
                if !ok_read || line.trim().is_empty() {
                    continue;
                }
                let reply = match serde_json::from_str::<Value>(line.trim()) {
                    Ok(msg) => match msg.get("op").and_then(Value::as_str).unwrap_or("") {
                        "ping" => json!({ "ok": true, "pong": true }),
                        "get_status" => {
                            let st = s_bg.lock().map(|g| g.clone()).unwrap_or_default();
                            json!({
                                "ok": true,
                                "scene_name": st.scene_name,
                                "scene_path": st.scene_path,
                                "entity_count": st.entity_count,
                                "play_mode": st.play_mode,
                            })
                        }
                        "reload_scene" => {
                            let path = msg
                                .get("path")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let label = msg
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or("MCP Live-Link")
                                .to_string();
                            if s_bg.lock().is_ok_and(|s| s.play_mode) {
                                json!({ "ok": false, "error": "Stop Play before reloading" })
                            } else if !path.is_empty() {
                                if let Ok(mut q) = q_bg.lock() {
                                    q.push(LiveLinkCommand::ReloadScene { path, label });
                                    json!({ "ok": true, "queued": true })
                                } else {
                                    json!({ "ok": false, "error": "Reload queue unavailable" })
                                }
                            } else {
                                json!({ "ok": false, "error": "missing path" })
                            }
                        }
                        other => json!({ "ok": false, "error": format!("unknown op '{other}'") }),
                    },
                    Err(e) => json!({ "ok": false, "error": format!("invalid json: {e}") }),
                };
                let _ = writeln!(stream, "{}", reply);
                let _ = stream.flush();
            }
        });

        Self {
            active: true,
            queue,
            status,
        }
    }

    pub fn update_status(&self, st: EditorLiveStatus) {
        if let Ok(mut guard) = self.status.lock() {
            *guard = st;
        }
    }

    pub fn drain_commands(&self) -> Vec<LiveLinkCommand> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}
