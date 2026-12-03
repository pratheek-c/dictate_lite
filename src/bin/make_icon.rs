//! One-off generator for the app icon (run with `cargo run --bin make_icon`).
//! Draws a rounded gradient tile with a white microphone glyph, then writes
//! `assets/icon.png` and a multi-size `assets/icon.ico`.

use image::{imageops, Rgba, RgbaImage};

const S: u32 = 256;

fn rounded_rect_alpha(x: f32, y: f32, pad: f32, radius: f32) -> f32 {
    let lo = pad;
    let hi = S as f32 - pad;
    let cx = x.clamp(lo + radius, hi - radius);
    let cy = y.clamp(lo + radius, hi - radius);
    let (dx, dy) = (x - cx, y - cy);
    if dx * dx + dy * dy <= radius * radius {
        return 1.0;
    }
    0.0
}

fn draw() -> RgbaImage {
    let mut img = RgbaImage::new(S, S);

    // Accent gradient background (violet -> fuchsia), matching the UI.
    for (x, y, px) in img.enumerate_pixels_mut() {
        if rounded_rect_alpha(x as f32, y as f32, 6.0, 52.0) == 0.0 {
            *px = Rgba([0, 0, 0, 0]);
            continue;
        }
        let t = (x as f32 / S as f32 + y as f32 / S as f32) / 2.0;
        let r = (124.0 + (240.0 - 124.0) * t) as u8;
        let g = (108.0 + (80.0 - 108.0) * t) as u8;
        let b = (255.0 + (200.0 - 255.0) * t) as u8;
        *px = Rgba([r, g, b, 255]);
    }

    let white = Rgba([255, 255, 255, 255]);

    // Microphone capsule.
    let (cx, cy) = (S as f32 / 2.0, 112.0);
    let (rx, ry) = (30.0, 46.0);
    for y in 0..S {
        for x in 0..S {
            let dx = (x as f32 - cx) / rx;
            let dy = (y as f32 - cy) / ry;
            if dx * dx + dy * dy <= 1.0 {
                img.put_pixel(x, y, white);
            }
        }
    }

    // U-shaped cradle under the capsule.
    let arc_cy = 108.0;
    let (outer, inner) = (44.0, 34.0);
    for y in 0..S {
        for x in 0..S {
            let dx = x as f32 - cx;
            let dy = y as f32 - 108.0;
            if dy < 0.0 {
                continue;
            }
            let d = (dx * dx + dy * dy).sqrt();
            if d <= outer && d >= inner {
                img.put_pixel(x, y, white);
            }
        }
    }
    let _ = arc_cy;

    // Stem and base.
    for y in 150..186 {
        for x in (S / 2 - 4)..(S / 2 + 4) {
            img.put_pixel(x, y, white);
        }
    }
    for y in 182..190 {
        for x in (S / 2 - 26)..(S / 2 + 26) {
            img.put_pixel(x, y, white);
        }
    }

    img
}

fn main() {
    let base = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let img = draw();
    img.save(format!("{base}/icon.png")).expect("write icon.png");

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
    println!("wrote assets/icon.png and assets/icon.ico ({} frames)", frames.len());
}
