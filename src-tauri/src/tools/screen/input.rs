//! Mouse and keyboard through `SendInput`, always targeted at one allowlisted window (S26, S12).

use std::mem::size_of;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEINPUT, VIRTUAL_KEY, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowRect, IsIconic, IsWindow,
    SetForegroundWindow, ShowWindow, WindowFromPoint, GA_ROOT, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE,
};

use super::image::Rect;

pub fn window_rect(hwnd: HWND) -> Result<Rect, String> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }
        .map_err(|_| "No se pudo leer el tamaño de la ventana (¿se cerró?).".to_string())?;
    Ok(Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    })
}

pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd).as_bool() }
}

/// Brings `hwnd` to the front and checks it really is the foreground window.
pub fn focus_window(hwnd: HWND) -> Result<(), String> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err("La ventana ya no existe.".into());
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    for _ in 0..10 {
        if foreground() == hwnd {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    Err("No se pudo poner la ventana al frente; no se envió ninguna entrada.".into())
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

fn mouse(
    flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
    dx: i32,
    dy: i32,
) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(
            "Windows rechazó la entrada (¿otra app con más privilegios está en primer plano?)."
                .into(),
        )
    }
}

/// Clicks the screen point `(x, y)` only if it lies inside `hwnd` and that window is the one
/// under the point (nothing covers it). The window is brought to the front first.
pub fn click_in_window(hwnd: HWND, x: i32, y: i32, right: bool) -> Result<(), String> {
    focus_window(hwnd)?;
    let rect = window_rect(hwnd)?;
    if x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom {
        return Err("El punto queda fuera de la ventana; no se hizo clic.".into());
    }
    let top = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    if top != hwnd {
        return Err("Otra ventana cubre ese punto; no se hizo clic.".into());
    }
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if vw <= 0 || vh <= 0 {
        return Err("No se pudo leer el tamaño de la pantalla.".into());
    }
    let nx = ((x - vx) as i64 * 65535 / (vw as i64 - 1).max(1)) as i32;
    let ny = ((y - vy) as i64 * 65535 / (vh as i64 - 1).max(1)) as i32;
    let abs = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    let (down, up) = if right {
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
    } else {
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
    };
    send(&[mouse(abs, nx, ny)])?;
    std::thread::sleep(Duration::from_millis(30));
    send(&[mouse(down, 0, 0)])?;
    std::thread::sleep(Duration::from_millis(20));
    send(&[mouse(up, 0, 0)])
}

fn key(
    vk: VIRTUAL_KEY,
    scan: u16,
    flags: windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS,
) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Units to send for `text`: Unicode code units, with `\n` as Enter and `\t` as Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Char(u16),
    Enter,
    Tab,
}

pub fn units(text: &str) -> Vec<Unit> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(Unit::Enter);
            }
            '\n' => out.push(Unit::Enter),
            '\t' => out.push(Unit::Tab),
            c if c.is_control() => {}
            c => {
                let mut b = [0u16; 2];
                out.extend(c.encode_utf16(&mut b).iter().map(|u| Unit::Char(*u)));
            }
        }
    }
    out
}

/// Types `text` into the focused control of the foreground window, which must be `hwnd`.
/// Each key goes down and up before the next, so a stop never leaves a key pressed (S12).
/// Returns how many units were typed.
pub fn type_text(hwnd: HWND, text: &str, cancel: &CancellationToken) -> Result<usize, String> {
    let all = units(text);
    let mut typed = 0;
    for u in &all {
        if cancel.is_cancelled() {
            return Ok(typed);
        }
        if foreground() != hwnd {
            return Err(format!(
                "La ventana dejó de estar en primer plano tras escribir {typed} caracteres; se detuvo para no escribir en otra app."
            ));
        }
        let pair = match u {
            Unit::Char(c) => [
                key(VIRTUAL_KEY(0), *c, KEYEVENTF_UNICODE),
                key(VIRTUAL_KEY(0), *c, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ],
            Unit::Enter => [
                key(VK_RETURN, 0, Default::default()),
                key(VK_RETURN, 0, KEYEVENTF_KEYUP),
            ],
            Unit::Tab => [
                key(VK_TAB, 0, Default::default()),
                key(VK_TAB, 0, KEYEVENTF_KEYUP),
            ],
        };
        send(&pair)?;
        typed += 1;
        std::thread::sleep(Duration::from_millis(4));
    }
    Ok(typed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_unicode_units_with_enter_and_tab() {
        assert_eq!(
            units("añ\n\tb\r\nc"),
            [
                Unit::Char('a' as u16),
                Unit::Char('ñ' as u16),
                Unit::Enter,
                Unit::Tab,
                Unit::Char('b' as u16),
                Unit::Enter,
                Unit::Char('c' as u16),
            ]
        );
        // Astral characters are two UTF-16 units; other control characters are dropped.
        assert_eq!(units("😀").len(), 2);
        assert_eq!(units("\u{1b}x"), [Unit::Char('x' as u16)]);
    }
}
