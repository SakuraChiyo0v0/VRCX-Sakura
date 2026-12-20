use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fast_image_resize::{
    FilterType as FirFilterType, IntoImageView, IntoImageViewMut, ResizeAlg, ResizeOptions, Resizer,
};
use image::{codecs::png::PngDecoder, DynamicImage, ImageDecoder, Limits, RgbImage, RgbaImage};
use sha2::{Digest, Sha256};

use crate::error::Error;

// Sized for a 2x grid on high-DPI displays. The grid is fluid, so 320x180 was
// upscaled visibly on a wide window. Raising it re-keys the cache, so existing
// thumbnails regenerate once.
const THUMBNAIL_WIDTH: u32 = 640;
const THUMBNAIL_HEIGHT: u32 = 360;
const THUMBNAIL_DIMENSION_KEY: &str = "cover_16x9";
const THUMBNAIL_RESIZE_FILTER_KEY: &str = "fir_hamming_native_color_v2";
const THUMBNAIL_SHARPEN_KEY: &str = "unsharpen_0_35_8";
const THUMBNAIL_SHARPEN_SIGMA: f32 = 0.35;
const THUMBNAIL_SHARPEN_THRESHOLD: i32 = 8;
const THUMBNAIL_WEBP_QUALITY: f32 = 90.0;
const THUMBNAIL_MAX_SOURCE_BYTES: i64 = 128 * 1024 * 1024;
const THUMBNAIL_MAX_SOURCE_PIXELS: u64 = 100_000_000;
const PREVIEW_DIMENSION_KEY: &str = "fit_inside";
static THUMBNAIL_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct PreviewSpec {
    max_width: u32,
    max_height: u32,
    quality: f32,
}

const RECAP_PREVIEW: PreviewSpec = PreviewSpec {
    max_width: 1280,
    max_height: 960,
    quality: 85.0,
};
const DETAIL_PREVIEW: PreviewSpec = PreviewSpec {
    max_width: 2048,
    max_height: 2048,
    quality: 88.0,
};

#[derive(Clone, Debug)]
pub struct ScreenshotThumbnailFile {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_at: i64,
}

pub fn unix_time_millis(time: std::time::SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn screenshot_thumbnail_cache_key(path: &str, size_bytes: i64, modified_at: i64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update(b"\0");
    hasher.update(size_bytes.to_le_bytes());
    hasher.update(modified_at.to_le_bytes());
    hasher.update(THUMBNAIL_DIMENSION_KEY.as_bytes());
    hasher.update(THUMBNAIL_WIDTH.to_le_bytes());
    hasher.update(THUMBNAIL_HEIGHT.to_le_bytes());
    hasher.update(THUMBNAIL_RESIZE_FILTER_KEY.as_bytes());
    hasher.update(THUMBNAIL_SHARPEN_KEY.as_bytes());
    hasher.update(THUMBNAIL_WEBP_QUALITY.to_le_bytes());
    hasher.update(b"webp");
    hex::encode(hasher.finalize())
}

pub fn screenshot_preview_cache_key(path: &str, size_bytes: i64, modified_at: i64) -> String {
    preview_cache_key(path, size_bytes, modified_at, RECAP_PREVIEW)
}

pub fn screenshot_detail_preview_cache_key(
    path: &str,
    size_bytes: i64,
    modified_at: i64,
) -> String {
    preview_cache_key(path, size_bytes, modified_at, DETAIL_PREVIEW)
}

fn preview_cache_key(path: &str, size_bytes: i64, modified_at: i64, spec: PreviewSpec) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.as_bytes());
    hasher.update(b"\0");
    hasher.update(size_bytes.to_le_bytes());
    hasher.update(modified_at.to_le_bytes());
    hasher.update(PREVIEW_DIMENSION_KEY.as_bytes());
    hasher.update(spec.max_width.to_le_bytes());
    hasher.update(spec.max_height.to_le_bytes());
    hasher.update(THUMBNAIL_RESIZE_FILTER_KEY.as_bytes());
    hasher.update(spec.quality.to_le_bytes());
    hasher.update(b"webp");
    hex::encode(hasher.finalize())
}

pub fn screenshot_thumbnail_source_state(path: &Path) -> Result<(i64, i64), Error> {
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(Error::Custom("Screenshot source is not a file.".into()));
    }
    validate_source_size(metadata.len() as i64)?;
    let modified_at = metadata
        .modified()
        .map(unix_time_millis)
        .unwrap_or_default();
    Ok((metadata.len() as i64, modified_at))
}

pub fn screenshot_thumbnail_files(cache_dir: &Path) -> Vec<ScreenshotThumbnailFile> {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return Vec::new();
    };

    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("webp"))
        })
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            let modified_at = metadata
                .modified()
                .map(unix_time_millis)
                .unwrap_or_default();
            Some(ScreenshotThumbnailFile {
                path: entry.path(),
                size_bytes: metadata.len(),
                modified_at,
            })
        })
        .collect()
}

pub fn screenshot_thumbnail_cache_size(cache_dir: &Path) -> u64 {
    screenshot_thumbnail_files(cache_dir)
        .into_iter()
        .map(|file| file.size_bytes)
        .sum()
}

pub fn validate_screenshot_thumbnail_source(
    path: &Path,
    size_bytes: i64,
) -> Result<(u32, u32), Error> {
    validate_source_size(size_bytes)?;
    let dimensions = image::image_dimensions(path)
        .map_err(|error| Error::Custom(format!("read screenshot dimensions: {error}")))?;
    validate_source_dimensions(dimensions)?;
    Ok(dimensions)
}

fn validate_source_size(size_bytes: i64) -> Result<(), Error> {
    if size_bytes > THUMBNAIL_MAX_SOURCE_BYTES {
        return Err(Error::Custom(
            "Screenshot image is too large for thumbnailing.".into(),
        ));
    }

    Ok(())
}

fn validate_source_dimensions((width, height): (u32, u32)) -> Result<(), Error> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels > THUMBNAIL_MAX_SOURCE_PIXELS {
        return Err(Error::Custom(
            "Screenshot image is too large for thumbnailing.".into(),
        ));
    }

    Ok(())
}

/// Keeps an IO failure distinguishable from a genuinely bad image, so callers
/// can retry a dropped network share without re-decoding a corrupt file.
fn map_decode_error(error: image::ImageError, context: &str) -> Error {
    match error {
        image::ImageError::IoError(error) => Error::Io(error),
        other => Error::Custom(format!("{context}: {other}")),
    }
}

fn decode_screenshot_image(source_path: &Path) -> Result<DynamicImage, Error> {
    if !source_path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        let (size, _) = screenshot_thumbnail_source_state(source_path)?;
        validate_screenshot_thumbnail_source(source_path, size)?;
        return image::open(source_path)
            .map_err(|error| map_decode_error(error, "decode screenshot image"));
    }
    // Reuse the same buffered file for PNG validation and decoding on network shares.
    let file = std::fs::File::open(source_path)?;
    validate_source_size(file.metadata()?.len() as i64)?;
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut limits = Limits::default();
    let decode_error = |error| map_decode_error(error, "decode screenshot PNG");
    let mut decoder = PngDecoder::with_limits(reader, limits.clone()).map_err(decode_error)?;
    validate_source_dimensions(decoder.dimensions())?;
    // Keep ImageReader::decode's allocation guard before allocating the pixel buffer.
    limits
        .reserve(decoder.total_bytes())
        .map_err(decode_error)?;
    decoder.set_limits(limits).map_err(decode_error)?;
    DynamicImage::from_decoder(decoder).map_err(decode_error)
}

pub fn encode_screenshot_thumbnail_webp(source_path: &Path) -> Result<Vec<u8>, Error> {
    let image = decode_screenshot_image(source_path)?;

    let thumbnail = resize_screenshot_thumbnail(image)?
        .unsharpen(THUMBNAIL_SHARPEN_SIGMA, THUMBNAIL_SHARPEN_THRESHOLD);

    let encoder = webp::Encoder::from_image(&thumbnail)
        .map_err(|error| Error::Custom(format!("prepare WebP thumbnail: {error}")))?;
    Ok(encoder.encode(THUMBNAIL_WEBP_QUALITY).as_ref().to_vec())
}

pub fn encode_screenshot_preview_webp(source_path: &Path) -> Result<Vec<u8>, Error> {
    encode_preview_webp(source_path, RECAP_PREVIEW)
}

pub fn encode_screenshot_detail_preview_webp(source_path: &Path) -> Result<Vec<u8>, Error> {
    encode_preview_webp(source_path, DETAIL_PREVIEW)
}

fn encode_preview_webp(source_path: &Path, spec: PreviewSpec) -> Result<Vec<u8>, Error> {
    let image = decode_screenshot_image(source_path)?;
    let (width, height) = preview_size(image.width(), image.height(), spec);
    let preview = match image {
        DynamicImage::ImageRgb8(source) => {
            let mut preview = RgbImage::new(width, height);
            resize_screenshot_pixels(&source, &mut preview, false)?;
            DynamicImage::ImageRgb8(preview)
        }
        source => {
            let source = source.into_rgba8();
            let use_alpha = rgba_has_transparency(&source);
            let mut preview = RgbaImage::new(width, height);
            resize_screenshot_pixels(&source, &mut preview, use_alpha)?;
            DynamicImage::ImageRgba8(preview)
        }
    };
    let encoder = webp::Encoder::from_image(&preview)
        .map_err(|error| Error::Custom(format!("prepare WebP preview: {error}")))?;
    Ok(encoder.encode(spec.quality).as_ref().to_vec())
}

fn preview_size(width: u32, height: u32, spec: PreviewSpec) -> (u32, u32) {
    let scale = (f64::from(spec.max_width) / f64::from(width.max(1)))
        .min(f64::from(spec.max_height) / f64::from(height.max(1)))
        .min(1.0);
    let fit = |value: u32| ((f64::from(value) * scale).round() as u32).max(1);
    (fit(width), fit(height))
}

fn resize_screenshot_thumbnail(image: DynamicImage) -> Result<DynamicImage, Error> {
    match image {
        DynamicImage::ImageRgb8(source) => {
            let mut thumbnail = RgbImage::new(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
            resize_screenshot_pixels(&source, &mut thumbnail, false)?;
            Ok(DynamicImage::ImageRgb8(thumbnail))
        }
        DynamicImage::ImageRgba8(source) => resize_rgba_thumbnail(source),
        source => resize_rgba_thumbnail(source.into_rgba8()),
    }
}

fn resize_rgba_thumbnail(source: RgbaImage) -> Result<DynamicImage, Error> {
    let use_alpha = rgba_has_transparency(&source);
    let mut thumbnail = RgbaImage::new(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
    resize_screenshot_pixels(&source, &mut thumbnail, use_alpha)?;
    Ok(DynamicImage::ImageRgba8(thumbnail))
}

fn resize_screenshot_pixels(
    source: &impl IntoImageView,
    thumbnail: &mut impl IntoImageViewMut,
    use_alpha: bool,
) -> Result<(), Error> {
    let mut resizer = Resizer::new();
    let resize_options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FirFilterType::Hamming))
        .fit_into_destination(Some((0.5, 0.5)))
        .use_alpha(use_alpha);
    resizer
        .resize(source, thumbnail, Some(&resize_options))
        .map_err(|error| Error::Custom(format!("resize screenshot thumbnail: {error}")))?;
    Ok(())
}

fn rgba_has_transparency(image: &RgbaImage) -> bool {
    image
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] != u8::MAX)
}

pub fn write_thumbnail_atomically(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::Custom("Invalid thumbnail cache path.".into()))?;
    let temp_path = path.with_file_name(format!(
        "{file_name}.{}.{}.{}.tmp",
        std::process::id(),
        unix_time_millis(std::time::SystemTime::now()),
        THUMBNAIL_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&temp_path, bytes)?;
    if path.is_file() {
        let _ = std::fs::remove_file(&temp_path);
        return Ok(());
    }
    match std::fs::rename(&temp_path, path) {
        Ok(()) => Ok(()),
        Err(_) if path.is_file() => {
            let _ = std::fs::remove_file(&temp_path);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::remove_file(&temp_path);
            Err(Error::Io(error))
        }
    }
}

#[cfg(test)]
mod tests;
