//! The app's icon, drawn in code so the window, the .exe and the installer
//! all show the same picture: four cloth-bound spines with gilt bands, on a
//! gilt shelf, on the app's navy.
//!
//! The window icon is drawn when the app starts. The .exe and the installer
//! use `assets/icon.ico`, made from the same drawing with
//! `cargo run --example make_icon`; a test checks the two still match.

use eframe::egui::IconData;

/// The drawing is laid out on a 64-unit square and scaled to each size.
const GRID: f32 = 64.0;
const WINDOW_SIZE: u32 = 64;
/// The sizes Windows asks an .ico for, from title bars to large tiles.
pub const ICO_SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

const BACKGROUND: [u8; 3] = [26, 34, 54];
const SHELF: [u8; 3] = [210, 176, 106];
/// Gilt bands across each spine.
const BAND: [u8; 3] = [222, 194, 127];
/// (left, top, right, colour) for each spine; they all stand on the shelf.
const SPINES: [(f32, f32, f32, [u8; 3]); 4] = [
    (13.0, 19.0, 21.0, [150, 64, 78]),
    (23.0, 12.0, 32.0, [62, 104, 168]),
    (34.0, 22.0, 41.0, [46, 124, 118]),
    (43.0, 16.0, 51.0, [186, 136, 62]),
];
const SHELF_TOP: f32 = 47.0;

pub fn app_icon() -> IconData {
    IconData {
        rgba: render(WINDOW_SIZE),
        width: WINDOW_SIZE,
        height: WINDOW_SIZE,
    }
}

/// The icon as `size` by `size` RGBA pixels, top row first.
pub fn render(size: u32) -> Vec<u8> {
    // Small sizes get more samples per pixel, so edges stay smooth.
    let samples_across: u32 = if size <= 48 { 8 } else { 4 };
    let samples = (samples_across * samples_across) as f32;
    let scale = GRID / size as f32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0f32; 3];
            let mut hits = 0.0f32;
            for sy in 0..samples_across {
                for sx in 0..samples_across {
                    let px = (x as f32 + (sx as f32 + 0.5) / samples_across as f32) * scale;
                    let py = (y as f32 + (sy as f32 + 0.5) / samples_across as f32) * scale;
                    if let Some(color) = sample(px, py) {
                        for (total, channel) in sum.iter_mut().zip(color) {
                            *total += channel as f32;
                        }
                        hits += 1.0;
                    }
                }
            }
            if hits == 0.0 {
                rgba.extend([0, 0, 0, 0]);
            } else {
                let [r, g, b] = sum.map(|total| (total / hits).round() as u8);
                rgba.extend([r, g, b, (hits / samples * 255.0).round() as u8]);
            }
        }
    }
    rgba
}

/// A Windows .ico holding the icon at every size in [`ICO_SIZES`]: plain
/// bitmaps up to 128 pixels (which every Windows tool reads) and a PNG at 256.
pub fn ico_file() -> Vec<u8> {
    let images: Vec<Vec<u8>> = ICO_SIZES
        .iter()
        .map(|&size| if size >= 256 { png(size) } else { bitmap(size) })
        .collect();
    let count = ICO_SIZES.len() as u16;
    let mut file = Vec::new();
    file.extend(0u16.to_le_bytes()); // reserved
    file.extend(1u16.to_le_bytes()); // 1 = icon
    file.extend(count.to_le_bytes());
    let mut offset = 6 + 16 * u32::from(count);
    for (&size, image) in ICO_SIZES.iter().zip(&images) {
        // Sizes are stored in one byte each, where 0 means 256.
        let side = if size >= 256 { 0 } else { size as u8 };
        file.extend([side, side, 0, 0]);
        file.extend(1u16.to_le_bytes()); // colour planes
        file.extend(32u16.to_le_bytes()); // bits per pixel
        file.extend((image.len() as u32).to_le_bytes());
        file.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    for image in images {
        file.extend(image);
    }
    file
}

/// An icon bitmap: a header, the pixels bottom row first as BGRA, then a
/// one-bit mask marking the see-through pixels.
fn bitmap(size: u32) -> Vec<u8> {
    let rgba = render(size);
    let mask_row = size.div_ceil(32) * 4;
    let pixels_len = size * size * 4;
    let mut out = Vec::new();
    out.extend(40u32.to_le_bytes()); // header size
    out.extend((size as i32).to_le_bytes());
    out.extend((size as i32 * 2).to_le_bytes()); // pixels and mask stacked
    out.extend(1u16.to_le_bytes()); // planes
    out.extend(32u16.to_le_bytes()); // bits per pixel
    out.extend(0u32.to_le_bytes()); // uncompressed
    out.extend((pixels_len + mask_row * size).to_le_bytes());
    out.extend([0u8; 16]); // resolution and palette: unused
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.extend([rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    for y in (0..size).rev() {
        let mut row = vec![0u8; mask_row as usize];
        for x in 0..size {
            if rgba[((y * size + x) * 4 + 3) as usize] == 0 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        out.extend(row);
    }
    out
}

fn png(size: u32) -> Vec<u8> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&render(size), size, size, ExtendedColorType::Rgba8)
        .expect("encoding a PNG in memory can't fail");
    out
}

/// Colour at a point on the 64-unit grid, or `None` outside the rounded background.
fn sample(x: f32, y: f32) -> Option<[u8; 3]> {
    if !inside_rounded_rect(x, y, [2.0, 2.0, 62.0, 62.0], 14.0) {
        return None;
    }
    if (10.0..54.0).contains(&x) && (SHELF_TOP..SHELF_TOP + 4.0).contains(&y) {
        return Some(SHELF);
    }
    for (left, top, right, color) in SPINES {
        if (left..right).contains(&x) && (top..SHELF_TOP).contains(&y) {
            let band = (top + 5.0..top + 7.0).contains(&y)
                || (SHELF_TOP - 8.0..SHELF_TOP - 6.0).contains(&y);
            return Some(if band { BAND } else { color });
        }
    }
    Some(BACKGROUND)
}

fn inside_rounded_rect(x: f32, y: f32, [left, top, right, bottom]: [f32; 4], radius: f32) -> bool {
    if x < left || x > right || y < top || y > bottom {
        return false;
    }
    let cx = x.clamp(left + radius, right - radius);
    let cy = y.clamp(top + radius, bottom - radius);
    (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    /// Reads each image in an .ico back to (size, RGBA pixels top row first).
    fn read_ico(file: &[u8]) -> Vec<(u32, Vec<u8>)> {
        assert_eq!(u16_at(file, 2), 1, "not an icon file");
        (0..usize::from(u16_at(file, 4)))
            .map(|n| {
                let entry = 6 + 16 * n;
                let size = if file[entry] == 0 {
                    256
                } else {
                    u32::from(file[entry])
                };
                let len = u32_at(file, entry + 8) as usize;
                let start = u32_at(file, entry + 12) as usize;
                let data = &file[start..start + len];
                if data.starts_with(b"\x89PNG") {
                    let image = image::load_from_memory(data).unwrap().to_rgba8();
                    assert_eq!(image.dimensions(), (size, size));
                    (size, image.into_raw())
                } else {
                    assert_eq!(u32_at(data, 4), size);
                    let mut rgba = vec![0u8; (size * size * 4) as usize];
                    for y in 0..size {
                        for x in 0..size {
                            let from = 40 + (((size - 1 - y) * size + x) * 4) as usize;
                            let to = ((y * size + x) * 4) as usize;
                            let [b, g, r, a] = data[from..from + 4].try_into().unwrap();
                            rgba[to..to + 4].copy_from_slice(&[r, g, b, a]);
                        }
                    }
                    (size, rgba)
                }
            })
            .collect()
    }

    #[test]
    fn window_icon_is_square_rgba_with_transparent_corners() {
        let icon = app_icon();
        let size = icon.width;
        assert_eq!(icon.height, size);
        assert_eq!(icon.rgba.len(), (size * size * 4) as usize);
        let alpha = |x: u32, y: u32| icon.rgba[((y * size + x) * 4 + 3) as usize];
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(size - 1, size - 1), 0);
        assert_eq!(alpha(size / 2, size / 2), 255);
    }

    #[test]
    fn ico_holds_every_size_and_reads_back_as_drawn() {
        let images = read_ico(&ico_file());
        let sizes: Vec<u32> = images.iter().map(|(size, _)| *size).collect();
        assert_eq!(sizes, ICO_SIZES);
        for (size, rgba) in images {
            assert_eq!(rgba, render(size), "{size}px image differs");
        }
    }

    #[test]
    fn icon_file_for_the_exe_matches_the_drawing() {
        let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.ico"))
            .expect("assets/icon.ico is missing: run `cargo run --example make_icon`");
        for (size, rgba) in read_ico(&file) {
            let drawn = render(size);
            let off_by_more_than_one = rgba.iter().zip(&drawn).any(|(a, b)| a.abs_diff(*b) > 1);
            assert!(
                rgba.len() == drawn.len() && !off_by_more_than_one,
                "assets/icon.ico ({size}px) no longer matches src/icon.rs: \
                 run `cargo run --example make_icon`"
            );
        }
    }
}
