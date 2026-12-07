//! Lightweight Client Telemetry & Observability Hook (FPS, frame p95, server latency p95,
//! disconnects, reconnects, and structured errors — Eternum GDD Chapter 24).

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Structured telemetry snapshot ready to send to an observability / OpenTelemetry backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryReport {
    pub engine_version: String,
    pub scene_name: String,
    pub avg_fps: f32,
    pub frame_ms_p95: f32,
    pub server_latency_p95_ms: f32,
    pub disconnects: u32,
    pub reconnects: u32,
    pub recent_errors: Vec<String>,
}

/// Rolling-window runtime telemetry collector with zero allocation per frame once warm.
#[derive(Debug, Clone)]
pub struct ClientTelemetryTracker {
    frame_times_ms: VecDeque<f32>,
    server_latencies_ms: VecDeque<f32>,
    pub disconnects: u32,
    pub reconnects: u32,
    pub recent_errors: Vec<String>,
    window_size: usize,
}

impl Default for ClientTelemetryTracker {
    fn default() -> Self {
        Self::new(180)
    }
}

impl ClientTelemetryTracker {
    pub fn new(window_size: usize) -> Self {
        let cap = window_size.max(16);
        Self {
            frame_times_ms: VecDeque::with_capacity(cap),
            server_latencies_ms: VecDeque::with_capacity(cap),
            disconnects: 0,
            reconnects: 0,
            recent_errors: Vec::new(),
            window_size: cap,
        }
    }

    pub fn record_frame_dt(&mut self, dt_secs: f32) {
        if self.frame_times_ms.len() >= self.window_size {
            self.frame_times_ms.pop_front();
        }
        self.frame_times_ms.push_back((dt_secs.max(0.0001)) * 1000.0);
    }

    pub fn record_server_rtt_ms(&mut self, rtt_ms: f32) {
        if self.server_latencies_ms.len() >= self.window_size {
            self.server_latencies_ms.pop_front();
        }
        self.server_latencies_ms.push_back(rtt_ms.max(0.0));
    }

    pub fn record_disconnect(&mut self) {
        self.disconnects += 1;
    }

    pub fn record_reconnect(&mut self) {
        self.reconnects += 1;
    }

    pub fn record_error(&mut self, err: impl Into<String>) {
        if self.recent_errors.len() >= 32 {
            self.recent_errors.remove(0);
        }
        self.recent_errors.push(err.into());
    }

    pub fn snapshot(&self, scene_name: &str) -> TelemetryReport {
        let avg_ms = if self.frame_times_ms.is_empty() {
            16.67
        } else {
            self.frame_times_ms.iter().sum::<f32>() / self.frame_times_ms.len() as f32
        };
        TelemetryReport {
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            scene_name: scene_name.to_string(),
            avg_fps: (1000.0 / avg_ms.max(0.1)).min(1000.0),
            frame_ms_p95: percentile_95(&self.frame_times_ms),
            server_latency_p95_ms: percentile_95(&self.server_latencies_ms),
            disconnects: self.disconnects,
            reconnects: self.reconnects,
            recent_errors: self.recent_errors.clone(),
        }
    }
}

fn percentile_95(samples: &VecDeque<f32>) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f32> = samples.iter().copied().collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = (((sorted.len() as f32) * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[idx]
}
