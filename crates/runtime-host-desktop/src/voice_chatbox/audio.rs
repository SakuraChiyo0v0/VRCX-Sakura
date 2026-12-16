use super::VoiceIssue;

const OUTPUT_HZ: u32 = 16_000;
const FRAME_MS: usize = 20;

// RMS in dBFS, measured on the same 16-bit frame the recognizer would receive.
// Round down so that the meter and the integer threshold agree at the boundary.
pub(super) fn input_level_db(pcm: &[u8]) -> i8 {
    let (samples, _) = pcm.as_chunks::<2>();
    let power = samples
        .iter()
        .map(|&bytes| {
            let sample = i64::from(i16::from_le_bytes(bytes));
            sample * sample
        })
        .sum::<i64>();
    if power == 0 {
        return -96;
    }
    let fraction = power as f64 / samples.len() as f64 / 32768.0_f64.powi(2);
    (10.0 * fraction.log10()).floor().max(-96.0) as i8
}

fn append_pcm(output: &mut Vec<u8>, samples: &[f32], rate: u32, output_len: usize) {
    let ratio = f64::from(rate) / f64::from(OUTPUT_HZ);
    for index in 0..output_len {
        let sample = if rate == OUTPUT_HZ {
            samples[index]
        } else {
            resample(samples, index as f64 * ratio, (0.92 / ratio).min(1.0))
        };
        output.extend(((sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16).to_le_bytes());
    }
}

fn resample(samples: &[f32], position: f64, cutoff: f64) -> f32 {
    // A windowed low-pass filter suppresses frequencies that would alias when downsampling.
    const RADIUS: i64 = 16;
    let center = position.floor() as i64;
    let mut weighted_sample = 0.0;
    let mut total_weight = 0.0;
    for index in (center - RADIUS + 1).max(0)..=(center + RADIUS).min(samples.len() as i64 - 1) {
        let distance = position - index as f64;
        if distance.abs() >= RADIUS as f64 {
            continue;
        }
        let phase = std::f64::consts::PI * distance * cutoff;
        let sinc = if phase.abs() < f64::EPSILON {
            1.0
        } else {
            phase.sin() / phase
        };
        let window = 0.5 + 0.5 * (std::f64::consts::PI * distance / RADIUS as f64).cos();
        let weight = sinc * window;
        total_weight += weight;
        weighted_sample += f64::from(samples[index as usize]) * weight;
    }
    (weighted_sample / total_weight) as f32
}

pub(super) mod native {
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{DeviceId, ErrorKind, FromSample, SampleFormat, SizedSample, SupportedStreamConfig};
    use tokio::sync::mpsc::{error::TrySendError, Sender};

    use super::{append_pcm, VoiceIssue, FRAME_MS, OUTPUT_HZ};
    use crate::voice_chatbox::VoiceDevice;

    pub(crate) fn devices() -> Result<Vec<VoiceDevice>, VoiceIssue> {
        let host = cpal::default_host();
        let mut devices: Vec<_> = host
            .input_devices()
            .map_err(|_| VoiceIssue::DeviceUnavailable)?
            .filter_map(|device| {
                let id = device.id().ok()?.to_string();
                let name = device
                    .description()
                    .map(|desc| desc.name().to_owned())
                    .unwrap_or_default();
                Some(VoiceDevice { id, name })
            })
            .collect();
        devices.sort_by_cached_key(|device| device.name.to_lowercase());
        Ok(devices)
    }

    pub(in crate::voice_chatbox) fn record_stream(
        device: Option<String>,
        end: mpsc::Receiver<()>,
        output: Sender<Result<Vec<u8>, VoiceIssue>>,
    ) {
        let result = capture_frames(device, end, |frame, rate| {
            let output_samples = OUTPUT_HZ as usize * FRAME_MS / 1000;
            let mut pcm = Vec::with_capacity(output_samples * 2);
            append_pcm(&mut pcm, frame, rate, output_samples);
            send_frame(&output, pcm)
        });
        if let Err(issue) = result {
            let _ = output.blocking_send(Err(issue));
        }
    }

    fn send_frame<T>(output: &Sender<Result<T, VoiceIssue>>, frame: T) -> Result<bool, VoiceIssue> {
        match output.try_send(Ok(frame)) {
            Ok(()) => Ok(true),
            Err(TrySendError::Closed(_)) => Ok(false),
            Err(TrySendError::Full(_)) => Err(VoiceIssue::ProcessingOverload),
        }
    }

    fn capture_frames(
        device: Option<String>,
        end: mpsc::Receiver<()>,
        mut on_frame: impl FnMut(&[f32], u32) -> Result<bool, VoiceIssue>,
    ) -> Result<(), VoiceIssue> {
        if !matches!(end.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return Ok(());
        }
        let host = cpal::default_host();
        let device = match device {
            Some(id) => host.device_by_id(
                &id.parse::<DeviceId>()
                    .map_err(|_| VoiceIssue::DeviceUnavailable)?,
            ),
            None => host.default_input_device(),
        }
        .ok_or(VoiceIssue::DeviceUnavailable)?;
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let stream_issue = Arc::new(Mutex::new(None));
        let (stream, rate) = open_input(&device, &buffer, &stream_issue)?;
        let limit = rate as usize / 2;
        buffer
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .reserve(limit);
        if !matches!(end.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return Ok(());
        }
        stream.play().map_err(|error| input_issue(error.kind()))?;
        let frame_size = rate as usize * FRAME_MS / 1000;
        let mut pending = Vec::with_capacity(limit + frame_size);
        while matches!(
            end.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            if let Some(issue) = stream_issue
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take()
            {
                return Err(issue);
            }
            pending.append(&mut *buffer.lock().unwrap_or_else(|error| error.into_inner()));
            let complete_length = pending.len() / frame_size * frame_size;
            for frame in pending[..complete_length].chunks_exact(frame_size) {
                if !on_frame(frame, rate)? {
                    return Ok(());
                }
            }
            pending.drain(..complete_length);
        }
        Ok(())
    }

    fn input_issue(kind: ErrorKind) -> VoiceIssue {
        match kind {
            ErrorKind::PermissionDenied => VoiceIssue::MicPermission,
            ErrorKind::DeviceBusy => VoiceIssue::MicBusy,
            ErrorKind::UnsupportedConfig => VoiceIssue::MicFormat,
            ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
                VoiceIssue::DeviceUnavailable
            }
            _ => VoiceIssue::MicOpenFailed,
        }
    }

    fn open_input(
        device: &cpal::Device,
        buffer: &Arc<Mutex<Vec<f32>>>,
        stream_issue: &Arc<Mutex<Option<VoiceIssue>>>,
    ) -> Result<(cpal::Stream, u32), VoiceIssue> {
        let default = device
            .default_input_config()
            .map_err(|error| input_issue(error.kind()));
        let result = default
            .as_ref()
            .map_err(|issue| *issue)
            .and_then(|format| build_input(device, format, buffer, stream_issue));
        match result {
            Err(VoiceIssue::MicFormat) => {}
            other => return other,
        }

        let ranges = device
            .supported_input_configs()
            .map_err(|error| input_issue(error.kind()))?;
        for range in ranges.take(16) {
            let rate = 48_000.clamp(range.min_sample_rate(), range.max_sample_rate());
            let format = range.with_sample_rate(rate);
            if default.as_ref().is_ok_and(|value| {
                value.config() == format.config() && value.sample_format() == format.sample_format()
            }) {
                continue;
            }
            match build_input(device, &format, buffer, stream_issue) {
                Err(VoiceIssue::MicFormat) => continue,
                other => return other,
            }
        }
        Err(VoiceIssue::MicFormat)
    }

    fn build_input(
        device: &cpal::Device,
        format: &SupportedStreamConfig,
        buffer: &Arc<Mutex<Vec<f32>>>,
        stream_issue: &Arc<Mutex<Option<VoiceIssue>>>,
    ) -> Result<(cpal::Stream, u32), VoiceIssue> {
        let config = format.config();
        let rate = config.sample_rate;
        if !(8_000..=384_000).contains(&rate) || config.channels == 0 {
            return Err(VoiceIssue::MicFormat);
        }
        let limit = rate as usize / 2;
        let stream = match format.sample_format() {
            SampleFormat::F32 => input::<f32>(device, &config, buffer, limit, stream_issue),
            SampleFormat::F64 => input::<f64>(device, &config, buffer, limit, stream_issue),
            SampleFormat::I16 => input::<i16>(device, &config, buffer, limit, stream_issue),
            SampleFormat::I32 => input::<i32>(device, &config, buffer, limit, stream_issue),
            SampleFormat::I24 => input::<cpal::I24>(device, &config, buffer, limit, stream_issue),
            SampleFormat::U16 => input::<u16>(device, &config, buffer, limit, stream_issue),
            SampleFormat::U8 => input::<u8>(device, &config, buffer, limit, stream_issue),
            _ => return Err(VoiceIssue::MicFormat),
        }?;
        Ok((stream, rate))
    }

    fn input<T: SizedSample>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        buffer: &Arc<Mutex<Vec<f32>>>,
        limit: usize,
        stream_issue: &Arc<Mutex<Option<VoiceIssue>>>,
    ) -> Result<cpal::Stream, VoiceIssue>
    where
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels);
        let buffer = buffer.clone();
        let stream_issue = stream_issue.clone();
        device
            .build_input_stream(
                *config,
                move |data: &[T], _| {
                    let Ok(mut buffer) = buffer.try_lock() else {
                        return;
                    };
                    let available = limit.saturating_sub(buffer.len());
                    buffer.extend(data.chunks_exact(channels).take(available).map(|frame| {
                        frame
                            .iter()
                            .map(|sample| sample.to_sample::<f32>())
                            .sum::<f32>()
                            / channels as f32
                    }));
                },
                move |error| {
                    if !matches!(error.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun) {
                        *stream_issue
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) =
                            Some(input_issue(error.kind()));
                    }
                },
                None,
            )
            .map_err(|error| input_issue(error.kind()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_frame_rms_in_dbfs_instead_of_its_loudest_sample() {
        assert_eq!(input_level_db(&[]), -96);
        assert_eq!(input_level_db(&[0xff]), -96);
        assert_eq!(input_level_db(&[0; 640]), -96);
        assert_eq!(input_level_db(&i16::MIN.to_le_bytes().repeat(320)), 0);
        let mut pulse = [0; 640];
        pulse[..2].copy_from_slice(&i16::MIN.to_le_bytes());
        assert_eq!(input_level_db(&pulse), -26);
        assert_eq!(input_level_db(&327_i16.to_le_bytes().repeat(320)), -41);
        assert_eq!(input_level_db(&(-328_i16).to_le_bytes().repeat(320)), -40);
    }

    #[test]
    fn converts_microphone_frames_to_16_khz_little_endian_pcm() {
        let mut pcm = Vec::new();
        append_pcm(&mut pcm, &[0.5; 960], 48_000, 320);
        assert_eq!(pcm.len(), 640);
        let (samples, remainder) = pcm.as_chunks::<2>();
        assert!(remainder.is_empty());
        assert!(samples
            .iter()
            .all(|&bytes| i16::from_le_bytes(bytes) == 16384));
    }
}
