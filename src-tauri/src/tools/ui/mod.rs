//! Windows UI Automation tools (Phase 5, T16, S26): operate allowlisted desktop apps by
//! control name and role, without screenshots. Preferred over pixel control.
//!
//! Every tool names the allowlisted app it acts on as `Target::App`, so the PolicyEngine
//! enforces the allowlist (S7) and the risk level (S4); `execute()` re-resolves the window from
//! its real process and refuses Farrx itself.

pub(crate) mod cache;
pub(crate) mod classify;
mod tools;
pub(crate) mod tree;
pub(crate) mod uia;
pub(crate) mod winapi;

#[cfg(test)]
mod tests;

use super::ToolRegistry;

/// Shown when a tool is asked to read or type into a password control (S9).
pub const PASSWORD_REFUSAL: &str =
    "Ese control es un campo de contraseña: Farrx nunca lee ni escribe contraseñas. Pide al usuario que la escriba él mismo.";

/// Registers the UI Automation tools.
pub fn register(registry: &mut ToolRegistry) -> Result<(), String> {
    for t in tools::all() {
        registry.register(t)?;
    }
    Ok(())
}
