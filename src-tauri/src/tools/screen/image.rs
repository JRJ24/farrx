//! Pure image logic for screenshots (S9, S26): masking, downscaling, PNG and coordinates.
//! Nothing here touches Windows, so it is fully unit-tested.

/// A rectangle in screen (or image) pixels; `right`/`bottom` are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// 8-bit RGBA, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

impl Rgba {
    #[cfg(test)]
    pub fn filled(w: u32, h: u32, px: [u8; 4]) -> Self {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            data.extend_from_slice(&px);
        }
        Self { w, h, data }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }
}

/// Longest side allowed for an image sent to the model.
pub const MAX_SIDE: u32 = 1568;

/// Fills with opaque black every `rects` area (screen coordinates; `origin` is the screen
/// position of the image's top-left pixel). Rects are clamped to the image; used on the
/// bounding boxes of password fields before anything is encoded or sent (S9).
pub fn mask_rects(img: &mut Rgba, rects: &[Rect], origin: (i32, i32)) {
    for r in rects {
        let x0 = (r.left - origin.0).clamp(0, img.w as i32) as u32;
        let x1 = (r.right - origin.0).clamp(0, img.w as i32) as u32;
        let y0 = (r.top - origin.1).clamp(0, img.h as i32) as u32;
        let y1 = (r.bottom - origin.1).clamp(0, img.h as i32) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * img.w + x) * 4) as usize;
                img.data[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
}

/// Size after shrinking so the longest side is at most `max` (never enlarges).
pub fn scaled_size(w: u32, h: u32, max: u32) -> (u32, u32) {
    let longest = w.max(h);
    if longest <= max || longest == 0 {
        return (w, h);
    }
    let f = |v: u32| ((v as u64 * max as u64 + longest as u64 / 2) / longest as u64).max(1) as u32;
    (f(w), f(h))
}

/// Area-average downscale to at most `max` px on the longest side.
pub fn downscale(img: &Rgba, max: u32) -> Rgba {
    let (nw, nh) = scaled_size(img.w, img.h, max);
    if (nw, nh) == (img.w, img.h) {
        return img.clone();
    }
    let mut data = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let sy0 = (y as u64 * img.h as u64 / nh as u64) as u32;
        let sy1 =
            (((y as u64 + 1) * img.h as u64).div_ceil(nh as u64) as u32).clamp(sy0 + 1, img.h);
        for x in 0..nw {
            let sx0 = (x as u64 * img.w as u64 / nw as u64) as u32;
            let sx1 =
                (((x as u64 + 1) * img.w as u64).div_ceil(nw as u64) as u32).clamp(sx0 + 1, img.w);
            let mut acc = [0u64; 4];
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let p = img.pixel(sx, sy);
                    for (a, v) in acc.iter_mut().zip(p) {
                        *a += v as u64;
                    }
                }
            }
            let n = ((sy1 - sy0) * (sx1 - sx0)) as u64;
            data.extend(acc.iter().map(|a| (a / n) as u8));
        }
    }
    Rgba { w: nw, h: nh, data }
}

pub fn encode_png(img: &Rgba) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w, img.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc
            .write_header()
            .map_err(|e| format!("No se pudo codificar la captura: {e}"))?;
        w.write_image_data(&img.data)
            .map_err(|e| format!("No se pudo codificar la captura: {e}"))?;
    }
    Ok(out)
}

/// Converts a point of the screenshot the model saw (`img` = its size) to screen coordinates of
/// the window at `win`. Points outside the screenshot are refused (S26: never click outside the
/// allowlisted window).
pub fn window_to_screen(x: i64, y: i64, img: (u32, u32), win: Rect) -> Result<(i32, i32), String> {
    if img.0 == 0 || img.1 == 0 || win.width() <= 0 || win.height() <= 0 {
        return Err("La ventana no tiene un tamaño válido.".into());
    }
    if x < 0 || y < 0 || x >= img.0 as i64 || y >= img.1 as i64 {
        return Err(format!(
            "El punto ({x}, {y}) queda fuera de la ventana ({}x{} en la última captura). Solo se puede hacer clic dentro de la ventana de la app permitida.",
            img.0, img.1
        ));
    }
    let sx = win.left as i64 + (2 * x + 1) * win.width() as i64 / (2 * img.0 as i64);
    let sy = win.top as i64 + (2 * y + 1) * win.height() as i64 / (2 * img.1 as i64);
    Ok((sx as i32, sy as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    #[test]
    fn password_rects_are_filled_black_in_window_coordinates() {
        let mut img = Rgba::filled(20, 10, WHITE);
        // Window at screen (100, 50); the field spans screen x 105..110, y 52..54.
        mask_rects(
            &mut img,
            &[Rect {
                left: 105,
                top: 52,
                right: 110,
                bottom: 54,
            }],
            (100, 50),
        );
        for y in 0..10 {
            for x in 0..20 {
                let inside = (5..10).contains(&x) && (2..4).contains(&y);
                assert_eq!(
                    img.pixel(x, y),
                    if inside { BLACK } else { WHITE },
                    "{x},{y}"
                );
            }
        }
    }

    #[test]
    fn masking_clamps_rects_that_stick_out_and_ignores_far_ones() {
        let mut img = Rgba::filled(4, 4, WHITE);
        mask_rects(
            &mut img,
            &[
                Rect {
                    left: -50,
                    top: -50,
                    right: 2,
                    bottom: 1,
                },
                Rect {
                    left: 900,
                    top: 900,
                    right: 950,
                    bottom: 950,
                },
            ],
            (0, 0),
        );
        assert_eq!(img.pixel(1, 0), BLACK);
        assert_eq!(img.pixel(2, 0), WHITE);
        assert_eq!(img.pixel(0, 1), WHITE);
        assert_eq!(img.data.len(), 64);
    }

    #[test]
    fn scaled_size_caps_the_longest_side_and_never_enlarges() {
        assert_eq!(scaled_size(3136, 1568, 1568), (1568, 784));
        assert_eq!(scaled_size(1000, 4000, 1568), (392, 1568));
        assert_eq!(scaled_size(800, 600, 1568), (800, 600));
        assert_eq!(scaled_size(1568, 1568, 1568), (1568, 1568));
        assert_eq!(scaled_size(10000, 1, 1568), (1568, 1));
    }

    #[test]
    fn downscale_averages_and_keeps_masked_areas_black() {
        let mut img = Rgba::filled(8, 4, WHITE);
        mask_rects(
            &mut img,
            &[Rect {
                left: 0,
                top: 0,
                right: 4,
                bottom: 4,
            }],
            (0, 0),
        );
        let small = downscale(&img, 4);
        assert_eq!((small.w, small.h), (4, 2));
        assert_eq!(small.pixel(0, 0), BLACK);
        assert_eq!(small.pixel(1, 1), BLACK);
        assert_eq!(small.pixel(3, 0), WHITE);
        // A mixed block averages.
        let mut mix = Rgba::filled(2, 1, WHITE);
        mask_rects(
            &mut mix,
            &[Rect {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            }],
            (0, 0),
        );
        assert_eq!(downscale(&mix, 1).pixel(0, 0), [127, 127, 127, 255]);
    }

    #[test]
    fn png_encoding_round_trips() {
        let img = Rgba::filled(3, 2, [10, 20, 30, 255]);
        let bytes = encode_png(&img).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut buf = vec![0; dec.output_buffer_size().unwrap()];
        let info = dec.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (3, 2));
        assert_eq!(&buf[..4], &[10, 20, 30, 255]);
    }

    fn win() -> Rect {
        Rect {
            left: 100,
            top: 200,
            right: 1100,
            bottom: 800,
        }
    }

    #[test]
    fn window_coordinates_convert_through_the_screenshot_scale() {
        // Same size: 1:1 (pixel centre).
        assert_eq!(window_to_screen(0, 0, (1000, 600), win()), Ok((100, 200)));
        assert_eq!(window_to_screen(10, 20, (1000, 600), win()), Ok((110, 220)));
        // Screenshot at half size: coordinates double.
        assert_eq!(
            window_to_screen(250, 150, (500, 300), win()),
            Ok((601, 501))
        );
        assert_eq!(
            window_to_screen(499, 299, (500, 300), win()),
            Ok((1099, 799))
        );
    }

    #[test]
    fn points_outside_the_window_are_refused() {
        for (x, y) in [(-1, 0), (0, -1), (1000, 0), (0, 600), (5000, 5000)] {
            let e = window_to_screen(x, y, (1000, 600), win()).unwrap_err();
            assert!(e.contains("fuera de la ventana"), "{e}");
        }
        assert!(window_to_screen(0, 0, (0, 0), win()).is_err());
    }
}
