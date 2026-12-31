//! Thin layer over Windows UI Automation. Everything here is blocking COM work: callers run it
//! inside `spawn_blocking` (see `ui::on_com_thread`), which initializes COM as MTA per thread.

use tokio_util::sync::CancellationToken;
use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

use super::cache::{self, Meta, SendEl};
use super::tree::{self, Node};
use super::winapi::{entry_matches_exe, image_path, is_farrx_exe, own_exe};
use crate::tools::screen::image::Rect;

const MSG_COM: &str = "No se pudo iniciar la automatización de la interfaz de Windows.";

struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Runs `f` on a fresh blocking thread with COM initialized as MTA.
pub async fn on_com_thread<R: Send + 'static>(
    f: impl FnOnce() -> Result<R, String> + Send + 'static,
) -> Result<R, String> {
    tokio::task::spawn_blocking(move || {
        // Coordinates (UIA rects, window rects, SendInput) must all be physical pixels.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _guard = ComGuard(hr.is_ok());
        if hr.is_err() {
            return Err(MSG_COM.to_string());
        }
        f()
    })
    .await
    .map_err(|_| {
        "La automatización de la interfaz se interrumpió de forma inesperada.".to_string()
    })?
}

fn automation() -> Result<IUIAutomation, String> {
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(|_| MSG_COM.to_string())
}

fn bs(b: &BSTR) -> String {
    String::from_utf16_lossy(b)
}

fn s(r: windows::core::Result<BSTR>) -> String {
    r.map(|b| bs(&b)).unwrap_or_default()
}

fn flag(r: windows::core::Result<windows::core::BOOL>, default: bool) -> bool {
    r.map(|b| b.as_bool()).unwrap_or(default)
}

pub fn control_type_name(id: i32) -> &'static str {
    match id {
        50000 => "Button",
        50001 => "Calendar",
        50002 => "CheckBox",
        50003 => "ComboBox",
        50004 => "Edit",
        50005 => "Hyperlink",
        50006 => "Image",
        50007 => "ListItem",
        50008 => "List",
        50009 => "Menu",
        50010 => "MenuBar",
        50011 => "MenuItem",
        50012 => "ProgressBar",
        50013 => "RadioButton",
        50014 => "ScrollBar",
        50015 => "Slider",
        50016 => "Spinner",
        50017 => "StatusBar",
        50018 => "Tab",
        50019 => "TabItem",
        50020 => "Text",
        50021 => "ToolBar",
        50022 => "ToolTip",
        50023 => "Tree",
        50024 => "TreeItem",
        50025 => "Custom",
        50026 => "Group",
        50027 => "Thumb",
        50028 => "DataGrid",
        50029 => "DataItem",
        50030 => "Document",
        50031 => "SplitButton",
        50032 => "Window",
        50033 => "Pane",
        50034 => "Header",
        50035 => "HeaderItem",
        50036 => "Table",
        50037 => "TitleBar",
        50038 => "Separator",
        _ => "Control",
    }
}

fn ctype(el: &IUIAutomationElement) -> String {
    let id = unsafe { el.CurrentControlType() }.map(|c| c.0).unwrap_or(0);
    control_type_name(id).to_string()
}

fn rect_of(el: &IUIAutomationElement) -> RECT {
    unsafe { el.CurrentBoundingRectangle() }.unwrap_or_default()
}

fn value_of(el: &IUIAutomationElement) -> Option<String> {
    let p: IUIAutomationValuePattern =
        unsafe { el.GetCurrentPatternAs(UIA_ValuePatternId) }.ok()?;
    unsafe { p.CurrentValue() }.ok().map(|b| bs(&b))
}

fn children(
    walker: &IUIAutomationTreeWalker,
    el: &IUIAutomationElement,
) -> Vec<IUIAutomationElement> {
    let mut out = Vec::new();
    let mut cur = unsafe { walker.GetFirstChildElement(el) }.ok();
    while let Some(c) = cur {
        if out.len() >= tree::MAX_NODES {
            break;
        }
        cur = unsafe { walker.GetNextSiblingElement(&c) }.ok();
        out.push(c);
    }
    out
}

/// Inspects `hwnd`: walks its control tree (capped), registers a ref per control and returns
/// the nodes. Password values are never read.
pub fn inspect(
    hwnd: HWND,
    app: &str,
    title: &str,
    task_id: &str,
    cancel: &CancellationToken,
) -> Result<(Vec<Node>, bool), String> {
    let auto = automation()?;
    let root = unsafe { auto.ElementFromHandle(hwnd) }.map_err(|_| {
        "No se pudo leer la ventana (¿se cerró o necesita permisos de administrador?).".to_string()
    })?;
    let walker = unsafe { auto.ControlViewWalker() }.map_err(|_| MSG_COM.to_string())?;
    let walked = tree::walk(
        root,
        &mut |el| children(&walker, el),
        tree::MAX_DEPTH,
        tree::MAX_NODES,
        &|| cancel.is_cancelled(),
    );
    if cancel.is_cancelled() {
        return Err("Tarea detenida por el usuario.".into());
    }
    cache::clear_window(hwnd.0 as isize);
    let mut nodes = Vec::with_capacity(walked.items.len());
    for (depth, el) in walked.items {
        let password = flag(unsafe { el.CurrentIsPassword() }, false);
        let control_type = ctype(&el);
        let name = s(unsafe { el.CurrentName() });
        let automation_id = s(unsafe { el.CurrentAutomationId() });
        let value =
            if password || !matches!(control_type.as_str(), "Edit" | "ComboBox" | "Document") {
                None
            } else {
                value_of(&el)
            };
        let r = rect_of(&el);
        let ref_id = cache::insert(
            Meta {
                app: app.to_string(),
                hwnd: hwnd.0 as isize,
                window_title: title.to_string(),
                task_id: task_id.to_string(),
                name: name.clone(),
                control_type: control_type.clone(),
                automation_id: automation_id.clone(),
                password,
            },
            Some(SendEl(el.clone())),
        );
        nodes.push(Node {
            ref_id,
            depth,
            control_type,
            name,
            automation_id,
            enabled: flag(unsafe { el.CurrentIsEnabled() }, true),
            value,
            password,
            rect: [r.left, r.top, r.right, r.bottom],
        });
    }
    Ok((nodes, walked.truncated))
}

/// Re-reads the live control and refuses to act if it is no longer what was inspected and
/// confirmed, or no longer belongs to an allowlisted, non-Farrx process (S7, TOCTOU).
fn verify(meta: &Meta, el: &IUIAutomationElement) -> Result<(), String> {
    let gone = || {
        "El control ya no existe o cambió desde ui_inspect. Vuelve a inspeccionar la ventana."
            .to_string()
    };
    let name = bs(&unsafe { el.CurrentName() }.map_err(|_| gone())?);
    if name != meta.name || ctype(el) != meta.control_type {
        return Err(gone());
    }
    let pid = unsafe { el.CurrentProcessId() }.map_err(|_| gone())?;
    let exe = image_path(pid as u32);
    if !entry_matches_exe(&meta.app, &exe) || is_farrx_exe(&exe, &own_exe()) {
        return Err(format!(
            "El control ya no pertenece a «{}»; se cancela por seguridad.",
            meta.app
        ));
    }
    if flag(unsafe { el.CurrentIsPassword() }, false) != meta.password {
        return Err(gone());
    }
    if !flag(unsafe { el.CurrentIsEnabled() }, true) {
        return Err(format!("El control «{}» está deshabilitado.", meta.name));
    }
    Ok(())
}

fn live(r: &str, task_id: &str) -> Result<(Meta, IUIAutomationElement), String> {
    let (meta, el) = cache::element(r).ok_or_else(|| cache::UNKNOWN_REF.to_string())?;
    if meta.task_id != task_id {
        return Err(cache::UNKNOWN_REF.to_string());
    }
    verify(&meta, &el.0)?;
    Ok((meta, el.0))
}

/// Invokes / toggles / selects the control `r`; falls back to a real click at its clickable
/// point only when no pattern applies. Returns what was done.
pub fn click(r: &str, task_id: &str, cancel: &CancellationToken) -> Result<String, String> {
    let (meta, el) = live(r, task_id)?;
    if cancel.is_cancelled() {
        return Err("Tarea detenida por el usuario.".into());
    }
    unsafe {
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            p.Invoke().map_err(|_| fail(&meta))?;
            return Ok(format!("Se invocó «{}».", meta.name));
        }
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            p.Toggle().map_err(|_| fail(&meta))?;
            return Ok(format!("Se cambió el estado de «{}».", meta.name));
        }
        if let Ok(p) =
            el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        {
            p.Select().map_err(|_| fail(&meta))?;
            return Ok(format!("Se seleccionó «{}».", meta.name));
        }
        if let Ok(p) = el
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            p.Expand().map_err(|_| fail(&meta))?;
            return Ok(format!("Se expandió «{}».", meta.name));
        }
        let mut pt = POINT::default();
        let ok = el.GetClickablePoint(&mut pt);
        if ok.is_ok_and(|b| b.as_bool()) {
            crate::tools::screen::input::click_in_window(
                HWND(meta.hwnd as *mut std::ffi::c_void),
                pt.x,
                pt.y,
                false,
            )?;
            return Ok(format!("Se hizo clic en «{}».", meta.name));
        }
    }
    Err(format!(
        "«{}» no admite ninguna acción de UI Automation ni tiene un punto donde hacer clic.",
        meta.name
    ))
}

fn fail(meta: &Meta) -> String {
    format!("La aplicación rechazó la acción sobre «{}».", meta.name)
}

/// Sets the text of an edit control through its ValuePattern (never a password field).
pub fn set_text(r: &str, task_id: &str, text: &str) -> Result<String, String> {
    let (meta, el) = live(r, task_id)?;
    if meta.password || flag(unsafe { el.CurrentIsPassword() }, false) {
        return Err(super::PASSWORD_REFUSAL.into());
    }
    unsafe {
        let p: IUIAutomationValuePattern = el.GetCurrentPatternAs(UIA_ValuePatternId).map_err(|_| {
            format!(
                "«{}» no admite escribir texto con UI Automation. Si es un campo de texto, prueba con otro control de la lista.",
                meta.name
            )
        })?;
        if flag(p.CurrentIsReadOnly(), false) {
            return Err(format!("«{}» es de solo lectura.", meta.name));
        }
        p.SetValue(&BSTR::from(text)).map_err(|_| fail(&meta))?;
    }
    Ok(format!("Se escribió el texto en «{}».", meta.name))
}

/// Reads back the current value of a control (used to verify `ui_type`); never for passwords.
pub fn read_value(r: &str, task_id: &str) -> Result<Option<String>, String> {
    let (meta, el) = live(r, task_id)?;
    if meta.password {
        return Ok(None);
    }
    Ok(value_of(&el))
}

/// Selects the item called `item` inside the list/combo/tree/tab `r`.
pub fn select(
    r: &str,
    task_id: &str,
    item: &str,
    cancel: &CancellationToken,
) -> Result<String, String> {
    let (meta, el) = live(r, task_id)?;
    let auto = automation()?;
    let wanted = item.trim().to_lowercase();
    let combo = meta.control_type == "ComboBox";
    unsafe {
        if combo {
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            ) {
                let _ = p.Expand();
            }
        }
        let all = el
            .FindAll(
                TreeScope_Descendants,
                &auto
                    .CreateTrueCondition()
                    .map_err(|_| MSG_COM.to_string())?,
            )
            .map_err(|_| MSG_COM.to_string())?;
        let n = all.Length().unwrap_or(0).min(500);
        for i in 0..n {
            if cancel.is_cancelled() {
                return Err("Tarea detenida por el usuario.".into());
            }
            let Ok(cand) = all.GetElement(i) else {
                continue;
            };
            if s(cand.CurrentName()).trim().to_lowercase() != wanted {
                continue;
            }
            if let Ok(p) = cand.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            ) {
                p.Select().map_err(|_| fail(&meta))?;
                if combo {
                    if let Ok(c) = el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                        UIA_ExpandCollapsePatternId,
                    ) {
                        let _ = c.Collapse();
                    }
                }
                return Ok(format!(
                    "Se seleccionó «{}» en «{}».",
                    item.trim(),
                    meta.name
                ));
            }
        }
    }
    Err(format!(
        "No se encontró el elemento «{}» dentro de «{}». Inspecciona de nuevo y revisa el nombre exacto.",
        item.trim(),
        meta.name
    ))
}

/// Screen rectangles of every password field of `hwnd` (S9). An error means they could not be
/// determined, and callers must not capture the window then.
pub fn password_rects(hwnd: HWND) -> Result<Vec<Rect>, String> {
    let auto = automation()?;
    let root = unsafe { auto.ElementFromHandle(hwnd) }.map_err(|_| {
        "No se pudo analizar la ventana para ocultar contraseñas; no se captura.".to_string()
    })?;
    let cond =
        unsafe { auto.CreatePropertyCondition(UIA_IsPasswordPropertyId, &VARIANT::from(true)) }
            .map_err(|_| MSG_COM.to_string())?;
    let all = unsafe { root.FindAll(TreeScope_Descendants, &cond) }
        .map_err(|_| "No se pudo buscar campos de contraseña; no se captura.".to_string())?;
    let n = unsafe { all.Length() }.unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..n {
        if let Ok(el) = unsafe { all.GetElement(i) } {
            let r = rect_of(&el);
            out.push(Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
    }
    Ok(out)
}

/// Is the focused control inside `hwnd`'s process a password field? Unknown counts as yes.
pub fn focused_is_password() -> Result<bool, String> {
    let auto = automation()?;
    let el = unsafe { auto.GetFocusedElement() }
        .map_err(|_| "No se pudo saber qué control tiene el foco; no se escribe.".to_string())?;
    Ok(flag(unsafe { el.CurrentIsPassword() }, true))
}

/// Process id of the control that has the keyboard focus.
pub fn focused_pid() -> Result<u32, String> {
    let auto = automation()?;
    let el = unsafe { auto.GetFocusedElement() }
        .map_err(|_| "No se pudo saber qué control tiene el foco; no se escribe.".to_string())?;
    unsafe { el.CurrentProcessId() }
        .map(|p| p as u32)
        .map_err(|_| "No se pudo saber qué control tiene el foco; no se escribe.".to_string())
}
