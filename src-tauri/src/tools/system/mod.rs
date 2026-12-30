//! Apps, commands, clipboard and notifications (Phase 2, T7).

use std::sync::Arc;

use super::{Notifier, ToolRegistry};

/// Registers all system tools.
pub fn register(_registry: &mut ToolRegistry, _notifier: Arc<dyn Notifier>) -> Result<(), String> {
    Ok(())
}
