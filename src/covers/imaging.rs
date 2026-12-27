//! Decoding downloaded images safely, fitting them to the cover shape,
//! and the on-disk cache of 300 x 450 JPEGs.

use std::{
    fs::{self, File},
    io::{BufWriter, Cursor, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use eframe::egui::{Color32, ColorImage};
use image::{
    DynamicImage, ImageReader, Limits, RgbImage, codecs::jpeg::JpegEncoder, imageops::FilterType,
};

pub const COVER_WIDTH: u32 = 300;
pub const COVER_HEIGHT: u32 = 450;
pub const PREVIEW_WIDTH: u32 = 120;
pub const PREVIEW_HEIGHT: u32 = 180;

/// Decodes image bytes, which can come from anywhere. A file that trips a bug
/// in a decoder only counts as a bad picture: it doesn't end the thread that
/// loads all the others.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    std::panic::catch_unwind(|| decode_within_limits(bytes))
        .unwrap_or_else(|_| Err("the image is damaged".to_owned()))
}

/// Limits mean a malformed or hostile file can't exhaust memory. Tiny images,
/// which are usually "no cover" placeholders, are rejected.
fn decode_within_limits(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8_000);
    limits.max_image_height = Some(8_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| error.to_string())?;
    if image.width() < 40 || image.height() < 40 {
        return Err("image is too small to be a cover".to_owned());
    }
    Ok(image)
}

/// Fits an image to `width` x `height` (2:3). Images close to that shape are
/// cropped to fill; others, like wide game banners, sit centred on a dimmed,
/// blurred copy of themselves instead of being cropped to a sliver.
pub fn fit_cover(image: &DynamicImage, width: u32, height: u32) -> RgbImage {
    let wanted = width as f32 / height as f32;
    let actual = image.width() as f32 / image.height() as f32;
    if (actual / wanted - 1.0).abs() < 0.2 {
        return image
            .resize_to_fill(width, height, FilterType::Lanczos3)
            .to_rgb8();
    }
    let mut canvas = image
        .resize_to_fill(
            (width / 6).max(1),
            (height / 6).max(1),
            FilterType::Triangle,
        )
        .blur(2.0)
        .resize_exact(width, height, FilterType::Triangle)
        .to_rgb8();
    for pixel in canvas.pixels_mut() {
        pixel.0 = pixel.0.map(|channel| (channel as f32 * 0.55) as u8);
    }
    let fitted = image.resize(width, height, FilterType::Lanczos3).to_rgb8();
    let x = (width - fitted.width()) / 2;
    let y = (height - fitted.height()) / 2;
    image::imageops::overlay(&mut canvas, &fitted, i64::from(x), i64::from(y));
    canvas
}

/// A cache file name like "12-1a2b3c4d.jpg": the item id plus a hash of where
/// the image came from, so a new cover never shows a stale texture.
pub fn file_name(id: i64, origin: &str) -> String {
    let hash = origin.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    format!("{id}-{hash:08x}.jpg")
}

/// Only names this app creates are accepted, so a hand-edited library file
/// can't make the app read or delete files outside the covers folder.
pub fn is_cover_file_name(name: &str) -> bool {
    let Some((id, rest)) = name.split_once('-') else {
        return false;
    };
    let Some(hash) = rest.strip_suffix(".jpg") else {
        return false;
    };
    !id.is_empty()
        && id.chars().all(|c| c.is_ascii_digit())
        && hash.len() == 8
        && hash.chars().all(|c| c.is_ascii_hexdigit())
}

/// Renames, retrying briefly if the first tries fail. On Windows a virus
/// scanner or the search indexer can hold a freshly written file open for a
/// moment, which makes the rename fail with "access denied".
fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            result => return result,
        }
    }
}

/// Writes the cover as a JPEG, via a temporary file renamed into place, so a
/// crash or a second copy of the app can never leave or read half an image.
pub fn save(dir: &Path, file: &str, image: &RgbImage) -> Result<(), String> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    if !is_cover_file_name(file) {
        return Err(format!("unexpected cover file name {file:?}"));
    }
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let path = dir.join(file);
    // Unique per process and per write, so concurrent writers never share a temporary file.
    let unique = WRITES.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}-{unique}.part", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut out = BufWriter::new(File::create(&temporary).map_err(|e| e.to_string())?);
        JpegEncoder::new_with_quality(&mut out, 88)
            .encode_image(image)
            .map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        rename_patiently(&temporary, &path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn load(dir: &Path, file: &str) -> Result<ColorImage, String> {
    if !is_cover_file_name(file) {
        return Err(format!("unexpected cover file name {file:?}"));
    }
    let bytes = fs::read(dir.join(file)).map_err(|error| error.to_string())?;
    Ok(to_color_image(&decode(&bytes)?.to_rgb8()))
}

/// The colour a cover is known by: the average of its most colourful pixels,
/// so a dark cover with an orange title reads as orange rather than muddy
/// brown. Falls back to the plain average for black-and-white art.
pub fn signature_color(image: &ColorImage) -> Color32 {
    let mut vivid = [0.0f32; 3];
    let mut vivid_weight = 0.0f32;
    let mut plain = [0.0f32; 3];
    let mut samples = 0.0f32;
    // Every seventh pixel is plenty, and quick enough to do as a cover loads.
    for pixel in image.pixels().iter().step_by(7) {
        let rgb = [pixel.r(), pixel.g(), pixel.b()].map(|c| c as f32 / 255.0);
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        let dimmest = rgb[0].min(rgb[1]).min(rgb[2]);
        let saturation = if brightest > 0.0 {
            (brightest - dimmest) / brightest
        } else {
            0.0
        };
        let weight = saturation * saturation * brightest;
        for channel in 0..3 {
            vivid[channel] += rgb[channel] * weight;
            plain[channel] += rgb[channel];
        }
        vivid_weight += weight;
        samples += 1.0;
    }
    if samples == 0.0 {
        return Color32::GRAY;
    }
    let average = if vivid_weight > samples * 0.02 {
        vivid.map(|total| total / vivid_weight)
    } else {
        plain.map(|total| total / samples)
    };
    let [r, g, b] = average.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

pub fn remove(dir: &Path, file: &str) {
    if is_cover_file_name(file) {
        let _ = fs::remove_file(dir.join(file));
    }
}

pub fn to_color_image(image: &RgbImage) -> ColorImage {
    ColorImage::from_rgb(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{ImageFormat, Rgb};

    /// A JPEG of the given size with a bright square in the middle.
    pub fn sample_jpeg(width: u32, height: u32) -> Vec<u8> {
        let image = RgbImage::from_fn(width, height, |x, y| {
            let centre = x > width / 3 && x < 2 * width / 3 && y > height / 3 && y < 2 * height / 3;
            if centre {
                Rgb([250, 200, 40])
            } else {
                Rgb([30, 60, 120])
            }
        });
        let mut bytes = Vec::new();
        DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .unwrap();
        bytes
    }

    #[test]
    fn decodes_and_rejects_junk() {
        assert!(decode(&sample_jpeg(200, 300)).is_ok());
        assert!(decode(b"<html>not an image</html>").is_err());
        assert!(decode(&sample_jpeg(1, 1)).is_err());
    }

    #[test]
    fn near_portrait_images_fill_and_wide_ones_are_letterboxed() {
        let portrait = decode(&sample_jpeg(600, 880)).unwrap();
        let cover = fit_cover(&portrait, COVER_WIDTH, COVER_HEIGHT);
        assert_eq!((cover.width(), cover.height()), (COVER_WIDTH, COVER_HEIGHT));

        let banner = decode(&sample_jpeg(460, 215)).unwrap();
        let cover = fit_cover(&banner, COVER_WIDTH, COVER_HEIGHT);
        assert_eq!((cover.width(), cover.height()), (COVER_WIDTH, COVER_HEIGHT));
        // Above and below the banner is the dimmed backdrop, darker than the banner itself.
        let top = cover.get_pixel(COVER_WIDTH / 2, 10).0;
        let middle = cover.get_pixel(COVER_WIDTH / 2, COVER_HEIGHT / 2).0;
        assert!(
            top.iter().map(|&c| u32::from(c)).sum::<u32>()
                < middle.iter().map(|&c| u32::from(c)).sum::<u32>()
        );
    }

    #[test]
    fn a_cover_is_known_by_its_most_colourful_part() {
        // Mostly near-black, with an orange title band: reads as orange.
        let mut image = ColorImage::filled([60, 90], Color32::from_rgb(12, 12, 14));
        for pixel in image.pixels_mut().iter_mut().skip(60 * 30).take(60 * 15) {
            *pixel = Color32::from_rgb(230, 120, 40);
        }
        let color = signature_color(&image);
        assert!(
            color.r() > 200 && color.g() > 100 && color.b() < 70,
            "{color:?}"
        );
        // Black and white art falls back to its plain average.
        let grey = signature_color(&ColorImage::filled([10, 10], Color32::from_gray(90)));
        assert_eq!((grey.r(), grey.g(), grey.b()), (90, 90, 90));
    }

    #[test]
    fn concurrent_saves_never_leave_a_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let name = file_name(5, "same");
        let image = fit_cover(
            &decode(&sample_jpeg(300, 450)).unwrap(),
            COVER_WIDTH,
            COVER_HEIGHT,
        );
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..5 {
                        save(dir.path(), &name, &image).unwrap();
                        assert!(load(dir.path(), &name).is_ok());
                    }
                });
            }
        });
        let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 1, "no temporary files left behind");
    }

    #[test]
    fn saves_loads_and_removes_with_safe_names() {
        let dir = tempfile::tempdir().unwrap();
        let name = file_name(12, "https://example.org/a.jpg");
        assert!(is_cover_file_name(&name));
        assert_ne!(name, file_name(12, "https://example.org/b.jpg"));

        let cover = fit_cover(
            &decode(&sample_jpeg(300, 450)).unwrap(),
            COVER_WIDTH,
            COVER_HEIGHT,
        );
        save(dir.path(), &name, &cover).unwrap();
        let loaded = load(dir.path(), &name).unwrap();
        assert_eq!(
            loaded.resolution(),
            [COVER_WIDTH as usize, COVER_HEIGHT as usize]
        );
        remove(dir.path(), &name);
        assert!(!dir.path().join(&name).exists());

        for bad in [
            "../library.db",
            "12-zzzzzzzz.jpg",
            "x-1a2b3c4d.jpg",
            "12-1a2b3c4d.png",
        ] {
            assert!(!is_cover_file_name(bad), "{bad}");
            assert!(load(dir.path(), bad).is_err());
        }
    }
}
