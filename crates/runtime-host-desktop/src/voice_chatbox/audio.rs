use super::VoiceIssue;

pub(super) const MAX_SECONDS: u64 = 20;
const OUTPUT_HZ: u32 = 16_000;

pub(super) fn encode_wav(samples: &[f32], rate: u32) -> Result<Vec<u8>, VoiceIssue> {
    if rate == 0 || samples.len() < rate as usize / 5 {
        return Err(VoiceIssue::NoSpeech);
    }
    let energy = samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
    if !energy.is_finite() || energy.sqrt() < 0.0005 {
        return Err(VoiceIssue::NoSpeech);
    }
    let output_len = samples.len() * OUTPUT_HZ as usize / rate as usize;
    let data_len = (output_len * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + data_len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(OUTPUT_HZ.to_le_bytes());
    wav.extend((OUTPUT_HZ * 2).to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data_len.to_le_bytes());

    let ratio = f64::from(rate) / f64::from(OUTPUT_HZ);
    for index in 0..output_len {
        let sample = if rate == OUTPUT_HZ {
            samples[index]
        } else {
            resample(samples, index as f64 * ratio, (0.92 / ratio).min(1.0))
        };
        wav.extend(((sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16).to_le_bytes());
    }
    Ok(wav)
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

#[cfg(all(windows, feature = "voice-chatbox"))]
pub(super) mod native {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    };
    use std::time::{Duration, Instant};

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{DeviceId, FromSample, SampleFormat, SizedSample};
    use tokio::sync::oneshot;

    use super::{encode_wav, VoiceIssue, MAX_SECONDS};
    use crate::voice_chatbox::VoiceDevice;

    pub(crate) fn devices() -> Result<Vec<VoiceDevice>, VoiceIssue> {
        cpal::default_host()
            .input_devices()
            .map_err(|_| VoiceIssue::DeviceUnavailable)?
            .map(|device| {
                Ok(VoiceDevice {
                    id: device
                        .id()
                        .map_err(|_| VoiceIssue::DeviceUnavailable)?
                        .to_string(),
                    name: device
                        .description()
                        .map_err(|_| VoiceIssue::DeviceUnavailable)?
                        .name()
                        .to_owned(),
                })
            })
            .collect()
    }

    pub(crate) fn record(
        device: Option<String>,
        end: mpsc::Receiver<bool>,
        ready: oneshot::Sender<Result<Vec<u8>, VoiceIssue>>,
    ) {
        let _ = ready.send(capture(device, end));
    }

    fn capture(device: Option<String>, end: mpsc::Receiver<bool>) -> Result<Vec<u8>, VoiceIssue> {
        if !matches!(end.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return Err(VoiceIssue::NoSpeech);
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
        let format = device
            .default_input_config()
            .map_err(|_| VoiceIssue::DeviceUnavailable)?;
        let config = format.config();
        if !(8_000..=384_000).contains(&config.sample_rate) {
            return Err(VoiceIssue::DeviceUnavailable);
        }
        let limit = config.sample_rate as usize * MAX_SECONDS as usize;
        let buffer = Arc::new(Mutex::new(Vec::with_capacity(limit)));
        let disconnected = Arc::new(AtomicBool::new(false));
        let stream = match format.sample_format() {
            SampleFormat::F32 => input::<f32>(&device, &config, &buffer, limit, &disconnected),
            SampleFormat::I16 => input::<i16>(&device, &config, &buffer, limit, &disconnected),
            SampleFormat::I32 => input::<i32>(&device, &config, &buffer, limit, &disconnected),
            SampleFormat::I24 => {
                input::<cpal::I24>(&device, &config, &buffer, limit, &disconnected)
            }
            SampleFormat::U16 => input::<u16>(&device, &config, &buffer, limit, &disconnected),
            _ => return Err(VoiceIssue::DeviceUnavailable),
        }?;
        if !matches!(end.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return Err(VoiceIssue::NoSpeech);
        }
        stream.play().map_err(|_| VoiceIssue::DeviceUnavailable)?;
        let deadline = Instant::now() + Duration::from_secs(MAX_SECONDS);
        loop {
            if disconnected.load(Ordering::Acquire) {
                return Err(VoiceIssue::DeviceUnavailable);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(VoiceIssue::RecordingLimit);
            }
            match end.recv_timeout(remaining.min(Duration::from_millis(40))) {
                Ok(true) if Instant::now() < deadline => break,
                Ok(true) => return Err(VoiceIssue::RecordingLimit),
                Ok(false) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(VoiceIssue::NoSpeech)
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        drop(stream);
        let samples = std::mem::take(&mut *buffer.lock().unwrap_or_else(|err| err.into_inner()));
        encode_wav(&samples, config.sample_rate)
    }

    fn input<T: SizedSample>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        buffer: &Arc<Mutex<Vec<f32>>>,
        limit: usize,
        disconnected: &Arc<AtomicBool>,
    ) -> Result<cpal::Stream, VoiceIssue>
    where
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels);
        if channels == 0 {
            return Err(VoiceIssue::DeviceUnavailable);
        }
        let buffer = buffer.clone();
        let disconnected = disconnected.clone();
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
                move |_| disconnected.store(true, Ordering::Release),
                None,
            )
            .map_err(|_| VoiceIssue::DeviceUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_synthetic_audio_to_mono_pcm() {
        let samples = (0..48_000)
            .map(|i| (i as f32 / 11.0).sin() * 0.2)
            .collect::<Vec<_>>();
        let wav = encode_wav(&samples, 48_000).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[22..24], &1_u16.to_le_bytes());
        assert_eq!(&wav[24..28], &16_000_u32.to_le_bytes());
        assert_eq!(wav.len(), 44 + 16_000 * 2);
        assert!(wav[44..].iter().any(|byte| *byte != 0));
    }

    #[test]
    fn refuses_silent_or_short_input() {
        assert_eq!(
            encode_wav(&[0.0; 16_000], 16_000),
            Err(VoiceIssue::NoSpeech)
        );
        assert_eq!(encode_wav(&[0.5; 500], 16_000), Err(VoiceIssue::NoSpeech));
    }
}
