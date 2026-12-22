use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use image::{AnimationDecoder, ImageFormat};

use crate::error::Error;
use crate::png::{self as png_mod, ChunkType};

const MAX_IMAGE_WIDTH: u32 = 2000;
const MAX_IMAGE_HEIGHT: u32 = 2000;
const MAX_IMAGE_SIZE: usize = 10_000_000;
const PRINT_CONTENT_WIDTH: u32 = 1920;
const PRINT_CONTENT_HEIGHT: u32 = 1080;
const PRINT_CANVAS_WIDTH: u32 = 2048;
const PRINT_CANVAS_HEIGHT: u32 = 1440;
const PRINT_OFFSET_X: u32 = 64;
const PRINT_OFFSET_Y: u32 = 69;
const EMOJI_SPRITESHEET_SIZE: u32 = 1024;

fn decode_base64_image(base64data: &str) -> Result<Vec<u8>, Error> {
    B64.decode(base64data)
        .map_err(|e| Error::Custom(format!("base64 decode: {e}")))
}

fn ensure_gif(raw: &[u8]) -> Result<(), Error> {
    if !matches!(image::guess_format(raw), Ok(ImageFormat::Gif)) {
        return Err(Error::Custom("Input is not a GIF image.".into()));
    }
    Ok(())
}

fn decode_gif_frames(raw: Vec<u8>) -> Result<Vec<image::Frame>, Error> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(raw))
        .map_err(|e| Error::Custom(format!("decode GIF: {e}")))?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames() {
        let frame = frame.map_err(|e| Error::Custom(format!("decode GIF frame: {e}")))?;
        if frames.len() >= 2048 {
            return Err(Error::Custom("GIF contains too many frames.".into()));
        }
        frames.push(frame);
    }
    if frames.is_empty() {
        return Err(Error::Custom("GIF contains no frames.".into()));
    }
    Ok(frames)
}

/// Converts the first frame of a GIF into a PNG suitable for the existing crop flow.
pub fn gif_to_png_base64(base64data: &str) -> Result<String, Error> {
    let raw = decode_base64_image(base64data)?;
    ensure_gif(&raw)?;
    let first_frame = decode_gif_frames(raw)?.remove(0);
    let img = image::DynamicImage::ImageRgba8(first_frame.into_buffer());
    Ok(B64.encode(encode_png(&img)?))
}

fn emoji_grid(frames: u32) -> u32 {
    match frames {
        0..=4 => 2,
        5..=16 => 4,
        _ => 8,
    }
}

/// Only encode occupied cells. Round cumulative delays so non-integral frame
/// intervals do not accumulate drift in GIF's centisecond clock.
pub fn emoji_spritesheet_to_gif_base64(
    data: &str,
    frames: u32,
    fps: u32,
    ping_pong: bool,
) -> Result<String, Error> {
    use image::codecs::gif::{GifEncoder, Repeat};
    if !(2..=64).contains(&frames) || !(1..=64).contains(&fps) || data.len() > 16_000_000 {
        return Err(Error::Custom("Invalid emoji animation parameters".into()));
    }
    let bytes = decode_base64_image(data)?;
    let reader = image::ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| Error::Custom(e.to_string()))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| Error::Custom(e.to_string()))?;
    let grid = emoji_grid(frames);
    if w != h || w > EMOJI_SPRITESHEET_SIZE || w < grid || w % grid != 0 {
        return Err(Error::Custom(
            "Invalid emoji sprite sheet dimensions".into(),
        ));
    }
    let sheet = image::load_from_memory(&bytes)
        .map_err(|e| Error::Custom(e.to_string()))?
        .into_rgba8();
    let side = w / grid;
    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut out, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| Error::Custom(e.to_string()))?;
        let count = if ping_pong { frames * 2 - 2 } else { frames };
        let tick = |i: u32| (i * 100 + fps / 2) / fps;
        for i in 0..count {
            let cell = if i < frames { i } else { count - i };
            let pixels = image::imageops::crop_imm(
                &sheet,
                cell % grid * side,
                cell / grid * side,
                side,
                side,
            )
            .to_image();
            let delay = image::Delay::from_numer_denom_ms(10 * (tick(i + 1) - tick(i)), 1);
            encoder
                .encode_frame(image::Frame::from_parts(pixels, 0, 0, delay))
                .map_err(|e| Error::Custom(e.to_string()))?;
        }
    }
    Ok(B64.encode(out))
}

/// Samples a GIF onto a 1024x1024 RGBA sprite sheet in 2x2, 4x4, or 8x8 cells.
pub fn gif_to_emoji_spritesheet_base64(
    base64data: &str,
    frames: u32,
    fps: u32,
) -> Result<String, Error> {
    if !(2..=64).contains(&frames) {
        return Err(Error::Custom(
            "Animated emoji frame count must be between 2 and 64.".into(),
        ));
    }
    if !(1..=64).contains(&fps) {
        return Err(Error::Custom(
            "Animated emoji frame rate must be between 1 and 64 FPS.".into(),
        ));
    }
    let raw = decode_base64_image(base64data)?;
    ensure_gif(&raw)?;
    let decoded_frames = decode_gif_frames(raw)?;
    let mut decoded = Vec::new();
    let mut timeline = Vec::new();
    let mut elapsed_ms: f64 = 0.0;
    for frame in decoded_frames {
        let (numer, denom) = frame.delay().numer_denom_ms();
        let delay_ms = if denom == 0 {
            0.0
        } else {
            f64::from(numer) / f64::from(denom)
        };
        timeline.push((elapsed_ms, decoded.len()));
        decoded.push(frame.into_buffer());
        elapsed_ms += delay_ms.max(1.0);
    }
    let grid_size = emoji_grid(frames);
    let cell_size = EMOJI_SPRITESHEET_SIZE / grid_size;
    let mut sheet = image::RgbaImage::new(EMOJI_SPRITESHEET_SIZE, EMOJI_SPRITESHEET_SIZE);
    for output_index in 0..frames {
        let sample_ms = elapsed_ms * f64::from(output_index) / f64::from(frames);
        let source_index = timeline
            .iter()
            .rev()
            .find(|(start, _)| *start <= sample_ms)
            .map(|(_, index)| *index)
            .unwrap_or(0);
        let source = &decoded[source_index];
        let side = source.width().min(source.height());
        let x = (source.width() - side) / 2;
        let y = (source.height() - side) / 2;
        let square = image::imageops::crop_imm(source, x, y, side, side).to_image();
        let cell = image::imageops::resize(
            &square,
            cell_size,
            cell_size,
            image::imageops::FilterType::Lanczos3,
        );
        image::imageops::overlay(
            &mut sheet,
            &cell,
            i64::from((output_index % grid_size) * cell_size),
            i64::from((output_index / grid_size) * cell_size),
        );
    }
    let png = encode_png(&image::DynamicImage::ImageRgba8(sheet))?;
    if png.len() >= MAX_IMAGE_SIZE {
        return Err(Error::Custom(
            "Animated emoji sprite sheet exceeds 10 MB.".into(),
        ));
    }
    Ok(B64.encode(png))
}

pub fn resize_image_to_fit_limits_base64(base64data: &str) -> Result<String, Error> {
    let raw = B64
        .decode(base64data)
        .map_err(|e| Error::Custom(format!("base64 decode: {e}")))?;
    let mut img =
        image::load_from_memory(&raw).map_err(|e| Error::Custom(format!("load image: {e}")))?;

    if img.width() > MAX_IMAGE_WIDTH {
        let factor = img.width() as f64 / MAX_IMAGE_WIDTH as f64;
        let new_h = (img.height() as f64 / factor).round() as u32;
        img = img.resize_exact(
            MAX_IMAGE_WIDTH,
            new_h,
            image::imageops::FilterType::Lanczos3,
        );
    }
    if img.height() > MAX_IMAGE_HEIGHT {
        let factor = img.height() as f64 / MAX_IMAGE_HEIGHT as f64;
        let new_w = (img.width() as f64 / factor).round() as u32;
        img = img.resize_exact(
            new_w,
            MAX_IMAGE_HEIGHT,
            image::imageops::FilterType::Lanczos3,
        );
    }

    let mut buf = encode_png(&img)?;

    for _ in 0..250 {
        if buf.len() < MAX_IMAGE_SIZE {
            break;
        }
        let (w, h) = (img.width(), img.height());
        let (new_w, new_h) = if w > h {
            let nw = w - 25;
            let nh = (h as f64 / (w as f64 / nw as f64)).round() as u32;
            (nw, nh)
        } else {
            let nh = h - 25;
            let nw = (w as f64 / (h as f64 / nh as f64)).round() as u32;
            (nw, nh)
        };
        img = img.resize_exact(new_w, new_h, image::imageops::FilterType::Lanczos3);
        buf = encode_png(&img)?;
        if buf.len() < MAX_IMAGE_SIZE {
            break;
        }
    }

    if buf.len() >= MAX_IMAGE_SIZE {
        return Err(Error::Custom(
            "Failed to get image into target filesize.".into(),
        ));
    }

    Ok(B64.encode(&buf))
}

pub fn resize_upload_image_bytes(
    base64data: &str,
    matching_dimensions: bool,
) -> Result<Vec<u8>, Error> {
    resize_image_to_limits(
        base64data,
        matching_dimensions,
        MAX_IMAGE_WIDTH,
        MAX_IMAGE_HEIGHT,
        MAX_IMAGE_SIZE,
    )
}

pub fn resize_upload_image_base64(
    base64data: &str,
    matching_dimensions: bool,
) -> Result<String, Error> {
    Ok(B64.encode(resize_upload_image_bytes(base64data, matching_dimensions)?))
}

pub fn resize_print_image_bytes(base64data: &str) -> Result<Vec<u8>, Error> {
    let input = resize_image_to_limits(
        base64data,
        false,
        PRINT_CONTENT_WIDTH,
        PRINT_CONTENT_HEIGHT,
        MAX_IMAGE_SIZE,
    )?;
    let mut img = image::load_from_memory(&input)
        .map_err(|e| Error::Custom(format!("load print image: {e}")))?;

    if img.width() < PRINT_CONTENT_WIDTH || img.height() < PRINT_CONTENT_HEIGHT {
        let mut new_width = img.width();
        let mut new_height = img.height();
        if img.width() < PRINT_CONTENT_WIDTH {
            new_width = PRINT_CONTENT_WIDTH;
            new_height =
                (img.height() as f64 / (img.width() as f64 / new_width as f64)).round() as u32;
        }
        if img.height() < PRINT_CONTENT_HEIGHT {
            new_height = PRINT_CONTENT_HEIGHT;
            new_width =
                (img.width() as f64 / (img.height() as f64 / new_height as f64)).round() as u32;
        }

        let resized =
            img.resize_exact(new_width, new_height, image::imageops::FilterType::Lanczos3);
        let mut canvas = image::RgbaImage::from_pixel(
            PRINT_CONTENT_WIDTH,
            PRINT_CONTENT_HEIGHT,
            image::Rgba([255, 255, 255, 255]),
        );
        let x = (i64::from(PRINT_CONTENT_WIDTH) - i64::from(new_width)) / 2;
        let y = (i64::from(PRINT_CONTENT_HEIGHT) - i64::from(new_height)) / 2;
        image::imageops::overlay(&mut canvas, &resized.to_rgba8(), x, y);
        img = image::DynamicImage::ImageRgba8(canvas);
    }

    let mut bordered = image::RgbaImage::from_pixel(
        PRINT_CANVAS_WIDTH,
        PRINT_CANVAS_HEIGHT,
        image::Rgba([255, 255, 255, 255]),
    );
    image::imageops::overlay(
        &mut bordered,
        &img.to_rgba8(),
        i64::from(PRINT_OFFSET_X),
        i64::from(PRINT_OFFSET_Y),
    );
    encode_png(&image::DynamicImage::ImageRgba8(bordered))
}

pub fn resize_print_image_base64(base64data: &str) -> Result<String, Error> {
    Ok(B64.encode(resize_print_image_bytes(base64data)?))
}

pub fn crop_print_base64(base64data: &str) -> Result<String, Error> {
    let raw = B64
        .decode(base64data)
        .map_err(|e| Error::Custom(format!("base64 decode: {e}")))?;
    let img =
        image::load_from_memory(&raw).map_err(|e| Error::Custom(format!("load image: {e}")))?;
    if img.width() != PRINT_CANVAS_WIDTH || img.height() != PRINT_CANVAS_HEIGHT {
        return Ok(base64data.to_string());
    }
    let cropped = img.crop_imm(
        PRINT_OFFSET_X,
        PRINT_OFFSET_Y,
        PRINT_CONTENT_WIDTH,
        PRINT_CONTENT_HEIGHT,
    );
    Ok(B64.encode(encode_png(&cropped)?))
}

pub fn crop_all_prints(ugc_folder_path: &str) -> Result<(), Error> {
    let folder = PathBuf::from(ugc_folder_path)
        .join(crate::ugc_image_files::UgcCategory::Prints.folder_name());
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(&folder) {
        let entry = entry.map_err(|e| Error::Custom(format!("walk dir: {e}")))?;
        let p = entry.path();
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            crop_print_file(p).map_err(|e| Error::Custom(format!("{}: {e}", p.display())))?;
        }
    }
    Ok(())
}

pub fn crop_print_file(path: &Path) -> Result<bool, Error> {
    let img = image::open(path).map_err(|e| Error::Custom(e.to_string()))?;
    if img.width() != PRINT_CANVAS_WIDTH || img.height() != PRINT_CANVAS_HEIGHT {
        return Ok(false);
    }
    let cropped = img.crop_imm(
        PRINT_OFFSET_X,
        PRINT_OFFSET_Y,
        PRINT_CONTENT_WIDTH,
        PRINT_CONTENT_HEIGHT,
    );

    let temp_path = {
        let mut t = path.as_os_str().to_owned();
        t.push(".temp");
        PathBuf::from(t)
    };
    cropped
        .save_with_format(&temp_path, image::ImageFormat::Png)
        .map_err(|e| Error::Custom(e.to_string()))?;

    {
        let old_path_str = path.to_string_lossy();
        let mut old_png = png_mod::PngFile::open_read(&old_path_str).map_err(Error::Custom)?;
        let text_chunks = old_png.get_chunks_of_type(&ChunkType::ITXT);
        if !text_chunks.is_empty() {
            let temp_str = temp_path.to_string_lossy();
            let mut new_png = png_mod::PngFile::open_rw(&temp_str).map_err(Error::Custom)?;
            for chunk in &text_chunks {
                if let Err(error) = new_png.write_chunk(chunk) {
                    drop(new_png);
                    let _ = std::fs::remove_file(&temp_path);
                    return Err(error.into());
                }
            }
        }
    }

    for _ in 0..10 {
        match std::fs::copy(&temp_path, path) {
            Ok(_) => {
                let _ = std::fs::remove_file(&temp_path);
                return Ok(true);
            }
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    }
    let _ = std::fs::remove_file(&temp_path);
    Ok(false)
}

fn resize_image_to_limits(
    base64data: &str,
    matching_dimensions: bool,
    max_width: u32,
    max_height: u32,
    max_size: usize,
) -> Result<Vec<u8>, Error> {
    let raw = B64
        .decode(base64data)
        .map_err(|e| Error::Custom(format!("base64 decode: {e}")))?;
    let format = image::guess_format(&raw).ok();
    let mut img =
        image::load_from_memory(&raw).map_err(|e| Error::Custom(format!("load image: {e}")))?;

    if (!matching_dimensions || img.width() == img.height())
        && matches!(format, Some(image::ImageFormat::Png))
        && raw.len() < max_size
        && img.width() <= max_width
        && img.height() <= max_height
    {
        return Ok(raw);
    }

    if img.width() > max_width {
        let factor = img.width() as f64 / max_width as f64;
        let new_height = (img.height() as f64 / factor).round() as u32;
        img = img.resize_exact(max_width, new_height, image::imageops::FilterType::Lanczos3);
    }
    if img.height() > max_height {
        let factor = img.height() as f64 / max_height as f64;
        let new_width = (img.width() as f64 / factor).round() as u32;
        img = img.resize_exact(new_width, max_height, image::imageops::FilterType::Lanczos3);
    }
    if matching_dimensions && img.width() != img.height() {
        let new_size = img.width().max(img.height());
        let x = (new_size - img.width()) / 2;
        let y = (new_size - img.height()) / 2;
        let rgba = img.to_rgba8();
        let mut padded = image::RgbaImage::new(new_size, new_size);
        image::imageops::overlay(&mut padded, &rgba, i64::from(x), i64::from(y));
        img = image::DynamicImage::ImageRgba8(padded);
    }

    let mut output = encode_png(&img)?;
    for _ in 0..250 {
        if output.len() < max_size {
            break;
        }
        let (w, h) = (img.width(), img.height());
        let (new_w, new_h) = if w > h {
            let new_w = w.saturating_sub(25);
            let new_h = (h as f64 / (w as f64 / new_w as f64)).round() as u32;
            (new_w, new_h)
        } else {
            let new_h = h.saturating_sub(25);
            let new_w = (w as f64 / (h as f64 / new_h as f64)).round() as u32;
            (new_w, new_h)
        };
        img = img.resize_exact(
            new_w.max(1),
            new_h.max(1),
            image::imageops::FilterType::Lanczos3,
        );
        output = encode_png(&img)?;
    }

    if output.len() >= max_size {
        return Err(Error::Custom(
            "Failed to get image into target filesize.".into(),
        ));
    }

    Ok(output)
}

fn encode_png(img: &image::DynamicImage) -> Result<Vec<u8>, Error> {
    let mut buf = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut buf);
    img.write_with_encoder(encoder)
        .map_err(|e| Error::Custom(format!("png encode: {e}")))?;
    Ok(buf)
}

#[cfg(test)]
mod tests;
