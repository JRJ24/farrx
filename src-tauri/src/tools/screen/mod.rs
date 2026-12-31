//! Last-resort visual control (Phase 5, T17, S26): a screenshot of one allowlisted window,
//! mouse click and keyboard typing. Use only when no API, command, connector, browser or
//! UI Automation route exists.
//!
//! Design decision (S6, S11): `Tool::level()` is static, so a tool cannot be "Read unless
//! Settings.confirmScreenshots". All three tools are `Dangerous`, which the code (not the
//! prompt) always confirms, regardless of `modifyMode`. That is stricter than the setting when
//! `confirmScreenshots` is off, and it guarantees confirmation when it is on.

pub(crate) mod capture;
pub(crate) mod image;
pub(crate) mod input;
mod tools;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::ToolRegistry;

/// A screenshot on its way to the model inside a tool_result (S11). It is never logged.
#[derive(Clone)]
pub struct ScreenImage {
    pub media_type: String,
    pub data_base64: String,
    /// "Captura de <app> (WxH)": what the egress log and the UI show.
    pub caption: String,
}

impl std::fmt::Debug for ScreenImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenImage")
            .field("caption", &self.caption)
            .field("bytes", &self.data_base64.len())
            .finish()
    }
}

fn pending() -> std::sync::MutexGuard<'static, HashMap<String, Vec<ScreenImage>>> {
    static P: OnceLock<Mutex<HashMap<String, Vec<ScreenImage>>>> = OnceLock::new();
    P.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Called by the built-in screen tool; the runner collects it right after the tool returns.
/// (A side channel instead of a `ToolResult` field: only code in this crate can fill it, so a
/// connector can never smuggle an image into the model's context.)
pub(crate) fn stash_image(task_id: &str, image: ScreenImage) {
    pending()
        .entry(task_id.to_string())
        .or_default()
        .push(image);
}

/// Takes (and clears) the images stashed for `task_id`.
pub(crate) fn take_images(task_id: &str) -> Vec<ScreenImage> {
    pending().remove(task_id).unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn all() -> Vec<std::sync::Arc<dyn super::Tool>> {
    tools::all()
}

/// Registers the screen, mouse and keyboard tools.
pub fn register(registry: &mut ToolRegistry) -> Result<(), String> {
    for t in tools::all() {
        registry.register(t)?;
    }
    Ok(())
}
