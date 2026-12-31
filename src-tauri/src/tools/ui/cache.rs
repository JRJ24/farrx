//! Refs handed out by `ui_inspect`. A ref names one control of one window and stays valid
//! until that window is inspected again; it also belongs to the task that inspected it.
//! Before acting, the tools re-read the live control and compare it with this record (TOCTOU).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::UI::Accessibility::IUIAutomationElement;

const MAX_ENTRIES: usize = 3000;

/// A UIA element proxy. The client runs in the MTA, where proxies are free-threaded.
#[derive(Clone)]
pub struct SendEl(pub IUIAutomationElement);
// SAFETY: UI Automation elements created from an MTA-initialized client are agile proxies.
unsafe impl Send for SendEl {}
unsafe impl Sync for SendEl {}

/// What was true about the control when it was inspected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    /// The allowlist entry the model named (what the policy checked).
    pub app: String,
    pub hwnd: isize,
    pub window_title: String,
    pub task_id: String,
    pub name: String,
    pub control_type: String,
    pub automation_id: String,
    pub password: bool,
}

struct Entry {
    meta: Meta,
    el: Option<SendEl>,
}

#[derive(Default)]
struct Cache {
    entries: BTreeMap<u64, Entry>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn parse_ref(r: &str) -> Option<u64> {
    r.trim().strip_prefix('e')?.parse().ok()
}

/// Forgets the refs of earlier inspections of `hwnd` (a new inspection replaces them).
pub fn clear_window(hwnd: isize) {
    cache().entries.retain(|_, e| e.meta.hwnd != hwnd);
}

pub fn insert(meta: Meta, el: Option<SendEl>) -> String {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let mut c = cache();
    c.entries.insert(id, Entry { meta, el });
    while c.entries.len() > MAX_ENTRIES {
        let Some(oldest) = c.entries.keys().next().copied() else {
            break;
        };
        c.entries.remove(&oldest);
    }
    format!("e{id}")
}

pub fn meta(r: &str) -> Option<Meta> {
    cache().entries.get(&parse_ref(r)?).map(|e| e.meta.clone())
}

pub fn element(r: &str) -> Option<(Meta, SendEl)> {
    let c = cache();
    let e = c.entries.get(&parse_ref(r)?)?;
    Some((e.meta.clone(), e.el.clone()?))
}

pub const UNKNOWN_REF: &str =
    "La referencia no existe o ya no es válida. Llama a ui_inspect de nuevo y usa las referencias nuevas.";
