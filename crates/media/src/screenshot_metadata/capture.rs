use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::png::{generate_text_chunk, PngChunk};

const END: &[u8; 12] = b"\0\0\0\0IEND\xaeB\x60\x82";

// Do not create a staging file for a capture still being encoded.
pub fn capture_ready(path: &Path) -> bool {
    let mut tail = [0; 12];
    File::open(path)
        .and_then(|mut f| {
            f.seek(SeekFrom::End(-12))?;
            f.read_exact(&mut tail)
        })
        .is_ok()
        && &tail == END
}

pub fn write_capture(path: &Path, text: &str) -> io::Result<()> {
    // Immediately after IHDR, visible even to pre-IDAT metadata readers.
    splice(path, 33, None, text)
}

pub(super) fn replace_description(path: &str, old: &PngChunk, text: &str) -> io::Result<()> {
    splice(Path::new(path), old.index as u64, Some(old), text)
}

fn splice(path: &Path, offset: u64, old: Option<&PngChunk>, text: &str) -> io::Result<()> {
    let before = fs::symlink_metadata(path)?;
    if !before.is_file() || before.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Exclude writers while reading. Allow the final atomic rename.
        options.share_mode(1 | 4);
    }
    let mut source = options.open(path)?;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    if io::copy(&mut (&mut source).take(offset), &mut temp)? != offset {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if let Some(chunk) = old {
        let expected = chunk.to_bytes();
        let mut actual = vec![0; expected.len()];
        source.read_exact(&mut actual)?;
        if actual != expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    temp.write_all(&generate_text_chunk("Description", text).to_bytes())?;
    io::copy(
        &mut BufReader::with_capacity(256 * 1024, &mut source),
        &mut temp,
    )?;
    validate(temp.as_file())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTimesExt;
        temp.as_file()
            .set_times(fs::FileTimes::new().set_created(before.created()?))?;
    }
    #[cfg(unix)]
    temp.as_file().set_permissions(before.permissions())?;
    temp.as_file().sync_all()?;
    let now = fs::symlink_metadata(path)?;
    if !now.is_file() || before.len() != now.len() || before.modified()? != now.modified()? {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    drop(source);
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

// VRChat emits non-interlaced RGB(A). Validate the chunk CRCs, deflate
// stream, row lengths and filter bytes without reconstructing pixel values.
fn validate(mut file: &File) -> io::Result<()> {
    use png::{Decoded, StreamingDecoder, UnfilterRegion};
    use std::io::BufRead;
    file.rewind()?;
    let mut input = BufReader::with_capacity(256 * 1024, file);
    let mut decoder = StreamingDecoder::new();
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut region = UnfilterRegion::default();
    let mut buf = vec![0; 256 * 1024];
    let (mut stride, mut expected, mut total) = (0usize, 0usize, 0usize);
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    loop {
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            return Err(invalid());
        }
        // Keep the inflater's lookback window, discard already checked data.
        if region.available >= buf.len() / 2 {
            buf.copy_within(region.available..region.filled, 0);
            region.filled -= region.available;
            region.available = 0;
        }
        let begin = region.filled;
        let (used, event) = decoder
            .update(bytes, Some(&mut region.as_buf(&mut buf)))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        input.consume(used);
        if let Decoded::ChunkComplete(png::chunk::IHDR) = event {
            let info = decoder.info().ok_or_else(invalid)?;
            if info.interlaced
                || !matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba)
            {
                input.rewind()?;
                let map = |e| io::Error::new(io::ErrorKind::InvalidData, e);
                let mut reader = png::Decoder::new(input).read_info().map_err(map)?;
                while reader.next_row().map_err(map)?.is_some() {}
                return reader.finish().map_err(map);
            }
            stride = info.raw_row_length();
            expected = stride
                .checked_mul(info.height as usize)
                .ok_or_else(invalid)?;
        }
        if region.filled > begin {
            let new = &buf[begin..region.filled];
            if stride == 0
                || new
                    .iter()
                    .skip((stride - total % stride) % stride)
                    .step_by(stride)
                    .any(|&filter| filter > 4)
            {
                return Err(invalid());
            }
            total = total
                .checked_add(new.len())
                .filter(|&n| n <= expected)
                .ok_or_else(invalid)?;
        }
        if let Decoded::ChunkComplete(png::chunk::IEND) = event {
            return if total == expected && total > 0 && input.fill_buf()?.is_empty() {
                Ok(())
            } else {
                Err(invalid())
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_preserves_pixels_and_rejects_incomplete_and_corrupt_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        let pixels = image::RgbaImage::new(32, 32);
        pixels.save(&path).unwrap();
        let original = fs::read(&path).unwrap();
        let mut broken = original.clone();
        let pos = broken.windows(4).position(|s| s == b"IDAT").unwrap();
        broken[pos + 4] ^= 1;
        for invalid in [&original[..original.len() - 12], &broken[..]] {
            fs::write(&path, invalid).unwrap();
            assert!(write_capture(&path, "{}").is_err());
            assert_eq!(fs::read(&path).unwrap(), invalid);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        fs::write(&path, original).unwrap();
        #[cfg(windows)]
        let created = fs::metadata(&path).unwrap().created().unwrap();
        write_capture(&path, "{}").unwrap();
        #[cfg(windows)]
        assert_eq!(fs::metadata(&path).unwrap().created().unwrap(), created);
        assert_eq!(image::open(path).unwrap().to_rgba8(), pixels);
    }
}
