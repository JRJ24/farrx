//! Windows UI Automation tools (Phase 5, T16): operate allowlisted desktop apps by
//! control name and role, without screenshots.

use super::ToolRegistry;

/// Registers the UI Automation tools.
pub fn register(_registry: &mut ToolRegistry) -> Result<(), String> {
    Ok(())
}
