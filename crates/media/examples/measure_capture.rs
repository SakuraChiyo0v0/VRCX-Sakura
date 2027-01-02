//! Compare the original and streaming screenshot paths on disposable copies.
use std::{fs, io, time::Instant};
use vrcx_0_media::screenshot_metadata::{can_decode_image, write_capture, write_vrcx_metadata};

fn main() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("copy.png");
    let name = path.to_str().unwrap();
    for source in std::env::args_os().skip(1) {
        let bytes = fs::read(source)?;
        let mut times = [Vec::new(), Vec::new()];
        for i in 0..10 {
            fs::write(&path, &bytes)?;
            let start = Instant::now();
            if i % 2 == 0 {
                assert!(can_decode_image(&path) && write_vrcx_metadata("{}", name));
            } else {
                write_capture(&path, "{}")?;
            }
            times[i % 2].push(start.elapsed().as_millis());
        }
        for samples in &mut times {
            samples.sort_unstable();
        }
        println!(
            "bytes={} median_ms legacy={} streaming={}",
            bytes.len(),
            times[0][2],
            times[1][2]
        );
    }
    Ok(())
}
