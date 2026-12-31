//! Window capture with GDI `PrintWindow` (works for covered windows, per-monitor DPI aware).

use std::ffi::c_void;
use std::mem::size_of;

use windows::core::BOOL;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};

use super::image::Rgba;
use super::input::window_rect;

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> BOOL;
}

/// PW_RENDERFULLCONTENT: also captures DirectComposition / Chromium content.
const PW_RENDERFULLCONTENT: u32 = 2;
/// Refuse absurd sizes (memory): 16k x 16k px.
const MAX_PIXELS: i64 = 16384 * 16384 / 2;

/// Pixels of `hwnd` at its full physical size, plus the window's screen origin.
pub fn capture_window(hwnd: HWND) -> Result<(Rgba, (i32, i32)), String> {
    let rect = window_rect(hwnd)?;
    let (w, h) = (rect.width(), rect.height());
    if w <= 0 || h <= 0 || (w as i64) * (h as i64) > MAX_PIXELS {
        return Err("La ventana no tiene un tamaño capturable.".into());
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err("No se pudo acceder a la pantalla para capturar.".into());
        }
        let mem = CreateCompatibleDC(Some(screen));
        let bmp: HBITMAP = CreateCompatibleBitmap(screen, w, h);
        let cleanup = |mem: HDC, bmp: HBITMAP| {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
        };
        if mem.is_invalid() || bmp.is_invalid() {
            cleanup(mem, bmp);
            return Err("No se pudo reservar memoria gráfica para la captura.".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let ok = PrintWindow(hwnd, mem, PW_RENDERFULLCONTENT).as_bool();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = if ok {
            GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                Some(data.as_mut_ptr() as *mut c_void),
                &mut info,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(mem, old);
        cleanup(mem, bmp);
        if !ok || lines == 0 {
            return Err(
                "Windows no pudo capturar esa ventana (¿está minimizada o protegida?).".into(),
            );
        }
        // BGRA -> RGBA, opaque.
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        Ok((
            Rgba {
                w: w as u32,
                h: h as u32,
                data,
            },
            (rect.left, rect.top),
        ))
    }
}
