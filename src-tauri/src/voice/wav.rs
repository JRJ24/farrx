//! WAV (16-bit PCM, mono/stereo, any rate) -> 16 kHz mono f32 for Whisper.

pub const TARGET_RATE: u32 = 16_000;

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Parses a 16-bit PCM WAV (mono or stereo, any sample rate) and returns 16 kHz mono f32
/// samples in [-1, 1]. Stereo is averaged; other rates are resampled (area-weighted).
pub fn wav_to_pcm16k(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("El audio no es un archivo WAV válido.".into());
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32le(bytes, pos + 4) as usize;
        let start = pos + 8;
        // Streamed WAVs may declare a size larger than what is present: clamp.
        let end = start.saturating_add(size).min(bytes.len());
        if id == b"fmt " {
            if end - start < 16 {
                return Err("El audio no es un archivo WAV válido.".into());
            }
            fmt = Some((
                u16le(bytes, start),
                u16le(bytes, start + 2),
                u32le(bytes, start + 4),
                u16le(bytes, start + 14),
            ));
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
            break;
        }
        pos = start.saturating_add(size).saturating_add(size & 1);
    }
    let (format, channels, rate, bits) =
        fmt.ok_or_else(|| "El audio no es un archivo WAV válido.".to_string())?;
    let data = data.ok_or_else(|| "El audio WAV no contiene datos.".to_string())?;
    if !(format == 1 || format == 0xFFFE) || bits != 16 {
        return Err("Solo se admite WAV PCM de 16 bits.".into());
    }
    if channels != 1 && channels != 2 {
        return Err("Solo se admite audio mono o estéreo.".into());
    }
    if rate == 0 {
        return Err("El audio WAV tiene una frecuencia de muestreo inválida.".into());
    }
    let ch = channels as usize;
    let frame = 2 * ch;
    let mono: Vec<f32> = data
        .chunks_exact(frame)
        .map(|f| {
            let sum: f32 = (0..ch)
                .map(|c| i16::from_le_bytes([f[2 * c], f[2 * c + 1]]) as f32 / 32768.0)
                .sum();
            sum / ch as f32
        })
        .collect();
    Ok(resample(&mono, rate, TARGET_RATE))
}

/// Area-weighted resampling (box filter when downsampling, linear when upsampling).
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        if ratio > 1.0 {
            let a = i as f64 * ratio;
            let b = ((i + 1) as f64 * ratio).min(input.len() as f64);
            let (mut sum, mut w) = (0.0f64, 0.0f64);
            let mut k = a.floor() as usize;
            while (k as f64) < b {
                let lo = (k as f64).max(a);
                let hi = ((k + 1) as f64).min(b);
                let weight = hi - lo;
                sum += input[k] as f64 * weight;
                w += weight;
                k += 1;
            }
            out.push(if w > 0.0 { (sum / w) as f32 } else { 0.0 });
        } else {
            let x = i as f64 * ratio;
            let k = x.floor() as usize;
            let frac = (x - k as f64) as f32;
            let a = input[k];
            let b = *input.get(k + 1).unwrap_or(&a);
            out.push(a + (b - a) * frac);
        }
    }
    out
}
