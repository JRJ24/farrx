//! Where agent events go. The app implementation emits to the UI window;
//! tests collect them.

use std::sync::Mutex;

use crate::types::AgentEvent;

pub trait Emitter: Send + Sync {
    fn emit(&self, event: AgentEvent);
}

/// Collects events in memory (used by tests).
#[derive(Default)]
pub struct CollectingEmitter {
    events: Mutex<Vec<AgentEvent>>,
}

impl CollectingEmitter {
    pub fn events(&self) -> Vec<AgentEvent> {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Emitter for CollectingEmitter {
    fn emit(&self, event: AgentEvent) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event);
    }
}
