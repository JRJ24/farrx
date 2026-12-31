//! `screen_capture`, `mouse_click`, `keyboard_type`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine;
use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Value};

use super::image;
use super::{capture, input, stash_image, ScreenImage};
use crate::policy::{Target, ToolCategory};
use crate::tools::ui::uia;
use crate::tools::ui::winapi::{self, entry_is_farrx, entry_matches_exe, hwnd_of, FARRX_REFUSAL};
use crate::tools::{Prepared, Tool, ToolCtx, ToolResult};
use crate::types::RiskLevel;

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![Arc::new(Capture), Arc::new(Click), Arc::new(Keys)]
}

const MAX_TEXT: usize = 2000;
/// A PNG above this is shrunk further (the API accepts up to 5 MB per image).
const MAX_PNG_BYTES: usize = 3_500_000;

fn parse<T: for<'de> Deserialize<'de>>(input: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(input.clone())
        .map_err(|_| format!("Parámetros no válidos para «{what}»: revisa los campos y sus tipos."))
}

fn clean_app(v: &str) -> Result<String, String> {
    let app = v.trim();
    let n = app.chars().count();
    if n == 0 || n > 200 || app.chars().any(|c| c.is_control()) {
        return Err("«app» debe tener entre 1 y 200 caracteres.".into());
    }
    if entry_is_farrx(app, &winapi::own_exe()) {
        return Err(FARRX_REFUSAL.into());
    }
    Ok(app.to_string())
}

fn clean_title(t: Option<String>) -> Result<Option<String>, String> {
    match t.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
        Some(t) if t.chars().count() > 200 => Err("«window_title» es demasiado largo.".into()),
        other => Ok(other),
    }
}

fn target_prepared(input: Value, app: &str, action: String) -> Prepared {
    Prepared {
        input,
        action,
        target: app.to_string(),
        targets: vec![Target::App(app.to_string())],
        action_text: None,
    }
}

fn app_schema(extra: Value, required: &[&str]) -> Value {
    let mut props = json!({
        "app": {"type": "string", "description": "App de la lista permitida (p. ej. notepad.exe)."},
        "window_title": {"type": "string", "description": "Opcional: parte del título si hay varias ventanas."}
    });
    if let (Some(p), Some(e)) = (props.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// Size of the last screenshot per window: (image w, image h, window w, window h).
type ShotSizes = HashMap<isize, (u32, u32, i32, i32)>;

fn last_shots() -> std::sync::MutexGuard<'static, ShotSizes> {
    static S: OnceLock<Mutex<ShotSizes>> = OnceLock::new();
    S.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------------------ screen_capture

struct Capture;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureIn {
    app: String,
    #[serde(default)]
    window_title: Option<String>,
}

impl Tool for Capture {
    fn name(&self) -> &str {
        "screen_capture"
    }
    fn description(&self) -> &str {
        "ÚLTIMO RECURSO: captura la ventana de una app de la lista permitida y la ENVÍA A LA API (la imagen sale del PC). Los campos de contraseña se tapan. Úsala solo si no hay herramienta directa, conector, navegador ni ui_inspect que sirva. SIEMPRE pide confirmación. La imagen reduce su tamaño a un máximo de 1568 px: las coordenadas de mouse_click son las de esta imagen."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Dangerous
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Screen
    }
    fn untrusted_output(&self) -> bool {
        // The screenshot is external content the model reads (S8).
        true
    }
    fn json_schema(&self) -> Value {
        app_schema(json!({}), &["app"])
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let i: CaptureIn = parse(input, self.name())?;
        let app = clean_app(&i.app)?;
        let title = clean_title(i.window_title)?;
        Ok(target_prepared(
            json!({"app": app, "window_title": title}),
            &app,
            format!(
                "Enviar una captura de la ventana de {app} a Claude (la imagen sale hacia la API)"
            ),
        ))
    }
    fn execute<'a>(&'a self, p: &'a Prepared, ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let app = p.input["app"].as_str().unwrap_or_default().to_string();
            let title = p.input["window_title"].as_str().map(str::to_string);
            let cancel = ctx.cancel.clone();
            let app2 = app.clone();
            let res = uia::on_com_thread(move || {
                let win = winapi::find_window(&app2, title.as_deref())?;
                let hwnd = hwnd_of(&win);
                if input::is_minimized(hwnd) {
                    return Err("La ventana está minimizada; pide al usuario que la restaure o ábrela con apps_open.".to_string());
                }
                // S9: the password rectangles must be known BEFORE any pixel is read.
                let masks = uia::password_rects(hwnd)?;
                if cancel.is_cancelled() {
                    return Err("Tarea detenida por el usuario.".into());
                }
                let (mut full, origin) = capture::capture_window(hwnd)?;
                image::mask_rects(&mut full, &masks, origin);
                let (win_w, win_h) = (full.w as i32, full.h as i32);
                let mut side = image::MAX_SIDE;
                let (small, png) = loop {
                    let small = image::downscale(&full, side);
                    let png = image::encode_png(&small)?;
                    if png.len() <= MAX_PNG_BYTES || side <= 400 {
                        break (small, png);
                    }
                    side = side * 4 / 5;
                };
                if cancel.is_cancelled() {
                    return Err("Tarea detenida por el usuario.".into());
                }
                last_shots().insert(win.hwnd, (small.w, small.h, win_w, win_h));
                Ok((small.w, small.h, masks.len(), png))
            })
            .await;
            match res {
                Ok((w, h, masked, png)) => {
                    let caption = format!("Captura de {app} ({w}x{h})");
                    stash_image(
                        &ctx.task_id,
                        ScreenImage {
                            media_type: "image/png".into(),
                            data_base64: base64::engine::general_purpose::STANDARD.encode(&png),
                            caption: caption.clone(),
                        },
                    );
                    let masked = if masked > 0 {
                        format!(" Se taparon {masked} campos de contraseña.")
                    } else {
                        String::new()
                    };
                    ToolResult::ok(format!(
                        "{caption} adjunta, enviada a la API. Las coordenadas de mouse_click son las de esta imagen (0,0 = esquina superior izquierda).{masked}"
                    ))
                }
                Err(e) => ToolResult::err(e),
            }
        })
    }
}

// ------------------------------------------------------------------ mouse_click

struct Click;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClickIn {
    app: String,
    #[serde(default)]
    window_title: Option<String>,
    x: i64,
    y: i64,
    #[serde(default)]
    button: Option<String>,
}

impl Tool for Click {
    fn name(&self) -> &str {
        "mouse_click"
    }
    fn description(&self) -> &str {
        "ÚLTIMO RECURSO: hace clic con el ratón en (x, y), coordenadas de la última screen_capture de esa ventana (0,0 = esquina superior izquierda de la imagen). Pone la ventana al frente. Se rechazan los puntos fuera de la ventana. SIEMPRE pide confirmación. Prefiere ui_click."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Dangerous
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Screen
    }
    fn untrusted_output(&self) -> bool {
        false
    }
    fn json_schema(&self) -> Value {
        app_schema(
            json!({
                "x": {"type": "integer", "description": "Columna en la imagen de la última captura."},
                "y": {"type": "integer", "description": "Fila en la imagen de la última captura."},
                "button": {"type": "string", "enum": ["left", "right"], "description": "Por defecto left."}
            }),
            &["app", "x", "y"],
        )
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let i: ClickIn = parse(input, self.name())?;
        let app = clean_app(&i.app)?;
        let title = clean_title(i.window_title)?;
        if !(0..=100_000).contains(&i.x) || !(0..=100_000).contains(&i.y) {
            return Err("Las coordenadas deben ser números positivos dentro de la ventana.".into());
        }
        let button = match i.button.as_deref() {
            None | Some("left") => "left",
            Some("right") => "right",
            Some(_) => return Err("«button» debe ser «left» o «right».".into()),
        };
        let name = if button == "left" {
            "clic"
        } else {
            "clic derecho"
        };
        Ok(target_prepared(
            json!({"app": app, "window_title": title, "x": i.x, "y": i.y, "button": button}),
            &app,
            format!(
                "Hacer {name} con el ratón en ({}, {}) de la ventana de {app}",
                i.x, i.y
            ),
        ))
    }
    fn execute<'a>(&'a self, p: &'a Prepared, ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let app = p.input["app"].as_str().unwrap_or_default().to_string();
            let title = p.input["window_title"].as_str().map(str::to_string);
            let (x, y) = (
                p.input["x"].as_i64().unwrap_or(-1),
                p.input["y"].as_i64().unwrap_or(-1),
            );
            let right = p.input["button"].as_str() == Some("right");
            let cancel = ctx.cancel.clone();
            let res = uia::on_com_thread(move || {
                if cancel.is_cancelled() {
                    return Err("Tarea detenida por el usuario.".to_string());
                }
                let win = winapi::find_window(&app, title.as_deref())?;
                let hwnd = hwnd_of(&win);
                let rect = input::window_rect(hwnd)?;
                let img = match last_shots().get(&win.hwnd).copied() {
                    Some((iw, ih, ww, wh)) => {
                        if (ww, wh) != (rect.width(), rect.height()) {
                            return Err("La ventana cambió de tamaño desde la última captura; haz screen_capture otra vez antes de hacer clic.".to_string());
                        }
                        (iw, ih)
                    }
                    None => (rect.width() as u32, rect.height() as u32),
                };
                let (sx, sy) = image::window_to_screen(x, y, img, rect)?;
                input::click_in_window(hwnd, sx, sy, right)?;
                Ok(format!(
                    "Clic hecho en ({x}, {y}) de la ventana de {app}. Comprueba el resultado con otra captura o con ui_inspect."
                ))
            })
            .await;
            match res {
                Ok(t) => ToolResult::ok(t),
                Err(e) => ToolResult::err(e),
            }
        })
    }
}

// ------------------------------------------------------------------ keyboard_type

struct Keys;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysIn {
    app: String,
    #[serde(default)]
    window_title: Option<String>,
    text: String,
}

impl Tool for Keys {
    fn name(&self) -> &str {
        "keyboard_type"
    }
    fn description(&self) -> &str {
        "ÚLTIMO RECURSO: escribe texto con el teclado en el control que tiene el foco de la ventana de una app permitida (la pone al frente). Se rechaza si el foco está en un campo de contraseña o en otra app. SIEMPRE pide confirmación y muestra el texto exacto. Prefiere ui_type."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Dangerous
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Screen
    }
    fn untrusted_output(&self) -> bool {
        false
    }
    fn json_schema(&self) -> Value {
        app_schema(
            json!({"text": {"type": "string", "description": "Texto exacto (máx. 2000 caracteres)."}}),
            &["app", "text"],
        )
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let i: KeysIn = parse(input, self.name())?;
        let app = clean_app(&i.app)?;
        let title = clean_title(i.window_title)?;
        let n = i.text.chars().count();
        if n == 0 || n > MAX_TEXT {
            return Err(format!(
                "«text» debe tener entre 1 y {MAX_TEXT} caracteres."
            ));
        }
        Ok(target_prepared(
            json!({"app": app, "window_title": title, "text": i.text}),
            &app,
            format!(
                "Escribir con el teclado «{}» en la ventana de {app}",
                i.text
            ),
        ))
    }
    fn execute<'a>(&'a self, p: &'a Prepared, ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let app = p.input["app"].as_str().unwrap_or_default().to_string();
            let title = p.input["window_title"].as_str().map(str::to_string);
            let text = p.input["text"].as_str().unwrap_or_default().to_string();
            let cancel = ctx.cancel.clone();
            let res = uia::on_com_thread(move || {
                if cancel.is_cancelled() {
                    return Err("Tarea detenida por el usuario.".to_string());
                }
                let win = winapi::find_window(&app, title.as_deref())?;
                let hwnd = hwnd_of(&win);
                input::focus_window(hwnd)?;
                // S9: never type into a password field, nor into a control of another process.
                // Re-checked before EVERY character: focus can move mid-typing.
                let normalized = text.replace("\r\n", "\n");
                let total = input::units(&normalized).len();
                let mut typed = 0usize;
                for ch in normalized.chars() {
                    if cancel.is_cancelled() {
                        break;
                    }
                    let pid = uia::focused_pid()?;
                    if !entry_matches_exe(&app, &winapi::image_path(pid)) {
                        return Err(format!("El foco salió de la app permitida; se detuvo tras escribir {typed} de {total} caracteres."));
                    }
                    if uia::focused_is_password()? {
                        return Err(format!("{} Se detuvo tras escribir {typed} de {total} caracteres.", crate::tools::ui::PASSWORD_REFUSAL));
                    }
                    typed += input::type_text(hwnd, &ch.to_string(), &cancel)?;
                }
                if typed < total {
                    Err(format!("Detenido por el usuario tras escribir {typed} de {total} caracteres."))
                } else {
                    Ok(format!("Se escribieron {typed} caracteres en la ventana de {app}. Verifica el resultado."))
                }
            })
            .await;
            match res {
                Ok(t) => ToolResult::ok(t),
                Err(e) => ToolResult::err(e),
            }
        })
    }
}
