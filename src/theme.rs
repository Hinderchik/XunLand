//! Palette extraction, colour helpers and artwork decoding.

use std::sync::Arc;

use crate::model::Artwork;

pub type Rgb = [f32; 3];

pub const OLED_BASE: Rgb = [0.039, 0.039, 0.047]; // #0A0A0C
pub const FALLBACK_ACCENT: Rgb = [0.298, 0.553, 1.0]; // #4C8DFF
pub const GOOD: Rgb = [0.47, 0.86, 0.60];
pub const WARN: Rgb = [0.95, 0.76, 0.38];
pub const BAD: Rgb = [0.95, 0.45, 0.45];
pub const TEXT: Rgb = [0.95, 0.95, 0.97];
pub const TEXT_DIM: Rgb = [0.66, 0.68, 0.72];
pub const TEXT_FAINT: Rgb = [0.44, 0.46, 0.50];

pub fn parse_hex(hex: &str) -> Option<Rgb> {
    let h = hex.trim().trim_start_matches('#');
    let parse = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        6 => Some([
            parse(&h[0..2])? as f32 / 255.0,
            parse(&h[2..4])? as f32 / 255.0,
            parse(&h[4..6])? as f32 / 255.0,
        ]),
        3 => {
            let r = parse(&h[0..1])? as f32 / 15.0;
            let g = parse(&h[1..2])? as f32 / 15.0;
            let b = parse(&h[2..3])? as f32 / 15.0;
            Some([r, g, b])
        }
        _ => None,
    }
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub fn scale(c: Rgb, k: f32) -> Rgb {
    [(c[0] * k).clamp(0.0, 1.0), (c[1] * k).clamp(0.0, 1.0), (c[2] * k).clamp(0.0, 1.0)]
}

pub fn luminance(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

pub fn set_color(cr: &gtk::cairo::Context, c: Rgb, alpha: f32) {
    cr.set_source_rgba(c[0] as f64, c[1] as f64, c[2] as f64, alpha.clamp(0.0, 1.0) as f64);
}

pub fn distance(a: Rgb, b: Rgb) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Extract four accent colours from an image using saturation-weighted colour buckets.
pub fn palette_from_rgba(rgba: &image::RgbaImage, fallback: Rgb) -> [Rgb; 4] {
    use std::collections::HashMap;
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return [fallback, scale(fallback, 0.72), mix(fallback, [1.0, 1.0, 1.0], 0.35), scale(fallback, 0.5)];
    }
    let step = ((w.max(h) / 40).max(1)) as usize;
    // bucket -> (weighted rgb, weight)
    let mut buckets: HashMap<(u8, u8, u8), (f64, f64, f64, f64)> = HashMap::new();
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let p = rgba.get_pixel(x, y).0;
            if p[3] < 100 {
                continue;
            }
            let r = p[0] as f32 / 255.0;
            let g = p[1] as f32 / 255.0;
            let b = p[2] as f32 / 255.0;
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let lum = luminance([r, g, b]);
            let sat = if mx > 0.001 { (mx - mn) / mx } else { 0.0 };
            // Favour colourful mid-tones, lightly penalise near-black and near-white.
            let mid = 1.0 - (lum - 0.48).abs() * 1.5;
            let weight = ((sat * 0.85 + 0.15) * mid.clamp(0.08, 1.0)).powf(1.4) as f64 + 0.001;
            let key = ((p[0] / 24) as u8, (p[1] / 24) as u8, (p[2] / 24) as u8);
            let e = buckets.entry(key).or_insert((0.0, 0.0, 0.0, 0.0));
            e.0 += r as f64 * weight;
            e.1 += g as f64 * weight;
            e.2 += b as f64 * weight;
            e.3 += weight;
        }
    }
    let mut scored: Vec<(f64, Rgb)> = buckets
        .into_values()
        .filter(|(_, _, _, wgt)| *wgt > 0.0)
        .map(|(r, g, b, w)| {
            let c = [(r / w) as f32, (g / w) as f32, (b / w) as f32];
            (w.sqrt(), c)
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut palette: Vec<Rgb> = Vec::new();
    for (_, c) in &scored {
        // Normalise very dark / desaturated picks so they stay readable as an accent.
        let c = if luminance(*c) < 0.16 { mix(*c, [1.0, 1.0, 1.0], 0.25) } else { *c };
        if palette.iter().all(|p| distance(*p, c) > 0.20) {
            palette.push(c);
        }
        if palette.len() >= 3 {
            break;
        }
    }
    let p0 = palette.first().copied().unwrap_or(fallback);
    let p1 = palette.get(1).copied().unwrap_or_else(|| mix(p0, scale(p0, 0.55), 0.5));
    let p2 = palette.get(2).copied().unwrap_or_else(|| mix(p1, [1.0, 1.0, 1.0], 0.35));
    let p3 = mix(p0, p2, 0.35);
    [p0, p1, p2, p3]
}

/// Decode arbitrary image bytes into a resized premultiplied-BGRA artwork.
pub fn decode_artwork(bytes: &[u8], max_size: u32, id: u64, fallback: Rgb) -> anyhow::Result<Artwork> {
    let img = image::load_from_memory(bytes)?;
    let thumb = img.thumbnail(max_size.max(16), max_size.max(16));
    let rgba = thumb.to_rgba8();
    let (w, h) = rgba.dimensions();
    let palette = palette_from_rgba(&rgba, fallback);
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for p in rgba.pixels() {
        let a = p[3] as u32;
        // Premultiplied BGRA for Cairo ImageSurface (ARGB32, native endian).
        pixels.push(((p[2] as u32 * a + 127) / 255) as u8);
        pixels.push(((p[1] as u32 * a + 127) / 255) as u8);
        pixels.push(((p[0] as u32 * a + 127) / 255) as u8);
        pixels.push(a as u8);
    }
    Ok(Artwork {
        id,
        width: w,
        height: h,
        pixels: Arc::new(pixels),
        palette,
    })
}

/// Stable hash for string keys (artwork URLs, app names).
pub fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colours() {
        assert_eq!(parse_hex("#ff0000"), Some([1.0, 0.0, 0.0]));
        assert!((parse_hex("#4C8DFF").unwrap()[2] - 1.0).abs() < 0.01);
        assert!(parse_hex("nope").is_none());
    }

    #[test]
    fn palette_prefers_saturated_pixels() {
        let mut img = image::RgbaImage::new(8, 8);
        for (x, _y, p) in img.enumerate_pixels_mut() {
            *p = if x < 4 {
                image::Rgba([200, 40, 40, 255])
            } else {
                image::Rgba([30, 30, 30, 255])
            };
        }
        let pal = palette_from_rgba(&img, FALLBACK_ACCENT);
        assert!(pal[0][0] > pal[0][1] * 1.5);
    }
}
