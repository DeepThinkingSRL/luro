use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Gameplay or engine event emitted by Rust systems or Luau scripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameEvent {
    pub name: String,
    pub payload: String,
    pub source_entity: Option<String>,
}

/// Frame-buffered event bus shared across engine subsystems and scripting.
#[derive(Debug, Default)]
pub struct EventBus {
    queue: VecDeque<GameEvent>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emit(&mut self, name: impl Into<String>, payload: impl Into<String>) {
        self.queue.push_back(GameEvent {
            name: name.into(),
            payload: payload.into(),
            source_entity: None,
        });
    }

    pub fn emit_from(
        &mut self,
        source_entity: impl Into<String>,
        name: impl Into<String>,
        payload: impl Into<String>,
    ) {
        self.queue.push_back(GameEvent {
            name: name.into(),
            payload: payload.into(),
            source_entity: Some(source_entity.into()),
        });
    }

    pub fn drain(&mut self) -> Vec<GameEvent> {
        self.queue.drain(..).collect()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}
