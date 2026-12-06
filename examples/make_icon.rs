//! One-off generator for the app icon (run with `cargo run --example make_icon`).
//! Draws an anti-aliased dark carbon rounded tile with a crisp white microphone
//! glyph and a subtle red recording dot, then writes `assets/icon.png` and a
//! multi-size `assets/icon.ico`.

use image::{imageops, Rgba, RgbaImage};

const S: u32 = 256;

fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hw + r;
    let qy = (py - cy).abs() - hh + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

fn cov(dist: f32) -> f32 {
    (0.5 - dist).clamp(0.0, 1.0)
}

fn blend(dst: Rgba<u8>, src: [f32; 3], alpha: f32) -> Rgba<u8> {
    if alpha <= 0.0 {
        return dst;
    }
    let a = alpha.clamp(0.0, 1.0);
    let r = dst[0] as f32 * (1.0 - a) + src[0] * a;
    let g = dst[1] as f32 * (1.0 - a) + src[1] * a;
    let b = dst[2] as f32 * (1.0 - a) + src[2] * a;
    Rgba([r.round() as u8, g.round() as u8, b.round() as u8, dst[3]])
}

fn draw() -> RgbaImage {
    let mut img = RgbaImage::new(S, S);
    let half = S as f32 / 2.0;

    for (x, y, px) in img.enumerate_pixels_mut() {
        let fx = x as f32 + 0.5;
        let fy = y as f32 + 0.5;

        // Smooth dark carbon tile (#18181B -> #27272A) with subtle inner rim.
        let tile_d = sd_rounded_box(fx, fy, half, half, 120.0, 120.0, 56.0);
        let tile_a = cov(tile_d);
        if tile_a <= 0.0 {
            *px = Rgba([0, 0, 0, 0]);
            continue;
        }

        let t = (fy / S as f32).clamp(0.0, 1.0);
        let base_r = 39.0 + (20.0 - 39.0) * t;
        let base_g = 39.0 + (20.0 - 39.0) * t;
        let base_b = 43.0 + (24.0 - 43.0) * t;
        let mut color = Rgba([
            base_r.round() as u8,
            base_g.round() as u8,
            base_b.round() as u8,
            (tile_a * 255.0).round() as u8,
        ]);

        // Subtle crisp top highlight rim.
        let rim = (1.0 - ((tile_d + 1.5).abs() / 1.5)).clamp(0.0, 1.0) * (1.0 - t) * 0.22;
        color = blend(color, [255.0, 255.0, 255.0], rim);

        // Microphone capsule (stadium).
        let cap_d = sd_rounded_box(fx, fy, half, 102.0, 24.0, 40.0, 24.0);

        // U-shaped cradle arc (bottom semicircle around y = 114, radius = 44).
        let dx = fx - half;
        let dy = fy - 114.0;
        let cradle_d = if dy >= 0.0 {
            ((dx * dx + dy * dy).sqrt() - 44.0).abs() - 6.5
        } else {
            let left_cap = ((fx - (half - 44.0)).powi(2) + (fy - 114.0).powi(2)).sqrt() - 6.5;
            let right_cap = ((fx - (half + 44.0)).powi(2) + (fy - 114.0).powi(2)).sqrt() - 6.5;
            left_cap.min(right_cap)
        };

        // Stem and rounded base bar.
        let stem_d = sd_segment(fx, fy, half, 158.0, half, 190.0) - 6.5;
        let base_d = sd_segment(fx, fy, half - 24.0, 190.0, half + 24.0, 190.0) - 6.5;

        let glyph_d = cap_d.min(cradle_d).min(stem_d).min(base_d);
        color = blend(color, [250.0, 250.0, 250.0], cov(glyph_d));

        // Subtle red status dot in upper-right corner.
        let dot_d = ((fx - 190.0).powi(2) + (fy - 68.0).powi(2)).sqrt() - 12.0;
        color = blend(color, [239.0, 68.0, 68.0], cov(dot_d));

        *px = color;
    }

    img
}

fn main() {
    let base = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let img = draw();
    img.save(format!("{base}/icon.png"))
        .expect("write icon.png");

    // Build a .ico containing 16/32/48/64/128/256 px frames. Each frame is a PNG
    // entry, which Windows supports for all sizes.
    let sizes = [16u32, 32, 48, 64, 128, 256];
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::new();
    for size in sizes {
        let resized = imageops::resize(&img, size, size, imageops::FilterType::Lanczos3);
        let mut png = std::io::Cursor::new(Vec::new());
        resized
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("encode png frame");
        frames.push((size, png.into_inner()));
    }

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    ico.extend_from_slice(&(frames.len() as u16).to_le_bytes());

    let mut offset = 6 + frames.len() * 16;
    for (size, data) in &frames {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        ico.push(dim); // width
        ico.push(dim); // height
        ico.push(0); // palette
        ico.push(0); // reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &frames {
        ico.extend_from_slice(data);
    }

    std::fs::write(format!("{base}/icon.ico"), &ico).expect("write icon.ico");
    println!(
        "wrote assets/icon.png and assets/icon.ico ({} frames)",
        frames.len()
    );
}
