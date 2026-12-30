//! File tools (Phase 2, T6). Every path goes through `policy::realpath` in `prepare()`.

use super::ToolRegistry;

/// Registers all file tools.
pub fn register(_registry: &mut ToolRegistry) -> Result<(), String> {
    Ok(())
}
