//! `luro-mcp` — Model Context Protocol (MCP) stdio server for Luro Engine.
//!
//! Connect Antigravity, Claude Desktop, Claude Code, Cursor, or ChatGPT MCP clients
//! directly to Luro Engine to design, sculpt, script, visually verify (GPU screenshots),
//! QA-test, and export playable 2D/3D games without reinventing the engine.

use luro_mcp::McpServer;
use std::io::{self, BufRead, Write};

fn main() {
    let mut server = McpServer::new();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = server.handle_json_line(trimmed) {
            let _ = writeln!(out, "{resp}");
            let _ = out.flush();
        }
    }
}
