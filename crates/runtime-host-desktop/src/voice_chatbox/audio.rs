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

const FRAME_MS: usize = 20;
const START_FRAMES: usize = 3;
const MIN_SPEECH_FRAMES: usize = 6;
const QUIET_FRAMES: usize = 30;
const CONTEXT_FRAMES: usize = 10;

struct SpeechSegmenter {
    frame_size: usize,
    noise_floor: f32,
    leading: std::collections::VecDeque<Vec<f32>>,
    voiced: usize,
    quiet: usize,
    active: Option<Vec<f32>>,
}

impl SpeechSegmenter {
    fn new(frame_size: usize) -> Self {
        Self {
            frame_size,
            noise_floor: 0.002,
            leading: std::collections::VecDeque::with_capacity(CONTEXT_FRAMES),
            voiced: 0,
            quiet: 0,
            active: None,
        }
    }

    fn is_active(&self) -> bool {
        self.active.is_some()
    }

    fn push(&mut self, frame: &[f32]) -> Option<Vec<f32>> {
        let level =
            (frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32).sqrt();
        let speech = level.is_finite() && level > (self.noise_floor * 3.0).clamp(0.008, 0.035);
        if let Some(active) = self.active.as_mut() {
            active.extend_from_slice(frame);
            if speech {
                self.voiced += 1;
                self.quiet = 0;
            } else {
                self.quiet += 1;
            }
            let max_frames = MAX_SECONDS as usize * 1000 / FRAME_MS;
            if self.quiet < QUIET_FRAMES && active.len() < max_frames * self.frame_size {
                return None;
            }
            let mut clip = self.active.take().expect("active speech");
            clip.truncate(clip.len() - self.quiet.saturating_sub(6) * self.frame_size);
            let worth_transcribing = self.voiced >= MIN_SPEECH_FRAMES;
            self.voiced = 0;
            self.quiet = 0;
            return worth_transcribing.then_some(clip);
        }

        if speech {
            self.voiced += 1;
        } else {
            self.voiced = 0;
            if level.is_finite() {
                self.noise_floor = self.noise_floor * 0.96 + level.min(0.012) * 0.04;
            }
        }
        if self.leading.len() == CONTEXT_FRAMES {
            self.leading.pop_front();
        }
        self.leading.push_back(frame.to_vec());
        if self.voiced == START_FRAMES {
            self.active = Some(self.leading.drain(..).flatten().collect());
        }
        None
    }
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
    use tokio::sync::mpsc::{error::TrySendError, Sender};

    use super::{encode_wav, SpeechSegmenter, VoiceIssue, FRAME_MS};
    use crate::voice_chatbox::{VoiceContext, VoiceDevice};

    pub(in crate::voice_chatbox) type Utterance = (Vec<u8>, VoiceContext, Instant);

    pub(crate) fn devices() -> Result<Vec<VoiceDevice>, VoiceIssue> {
        let host = cpal::default_host();
        let mut devices: Vec<_> = host
            .input_devices()
            .map_err(|_| VoiceIssue::DeviceUnavailable)?
            .filter_map(|device| {
                let id = device.id().ok()?.to_string();
                let name = device.description().ok()?.name().to_owned();
                Some(VoiceDevice { id, name })
            })
            .collect();
        devices.sort_by_cached_key(|device| device.name.to_lowercase());
        Ok(devices)
    }

    pub(in crate::voice_chatbox) fn record(
        device: Option<String>,
        end: mpsc::Receiver<()>,
        output: Sender<Result<Utterance, VoiceIssue>>,
        context: impl Fn() -> VoiceContext,
    ) {
        if let Err(issue) = capture(device, end, &output, context) {
            let _ = output.blocking_send(Err(issue));
        }
    }

    fn capture(
        device: Option<String>,
        end: mpsc::Receiver<()>,
        output: &Sender<Result<Utterance, VoiceIssue>>,
        context: impl Fn() -> VoiceContext,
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
        let format = device
            .default_input_config()
            .map_err(|_| VoiceIssue::DeviceUnavailable)?;
        let config = format.config();
        if !(8_000..=384_000).contains(&config.sample_rate) {
            return Err(VoiceIssue::DeviceUnavailable);
        }
        let rate = config.sample_rate;
        let limit = rate as usize / 2;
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
            return Ok(());
        }
        stream.play().map_err(|_| VoiceIssue::DeviceUnavailable)?;
        let frame_size = rate as usize * FRAME_MS / 1000;
        let mut speech = SpeechSegmenter::new(frame_size);
        let mut pending = Vec::with_capacity(limit + frame_size);
        let mut clip_context = None;
        while matches!(
            end.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            if disconnected.load(Ordering::Acquire) {
                return Err(VoiceIssue::DeviceUnavailable);
            }
            pending.append(&mut *buffer.lock().unwrap_or_else(|error| error.into_inner()));
            let complete_length = pending.len() / frame_size * frame_size;
            for frame in pending[..complete_length].chunks_exact(frame_size) {
                let was_active = speech.is_active();
                let clip = speech.push(frame);
                if !was_active && speech.is_active() {
                    clip_context = Some(context());
                }
                if let Some(clip) = clip {
                    if let (Some(ctx), Ok(wav)) = (clip_context.take(), encode_wav(&clip, rate)) {
                        match output.try_send(Ok((wav, ctx, Instant::now()))) {
                            Ok(()) => {}
                            Err(TrySendError::Closed(_)) => return Ok(()),
                            Err(TrySendError::Full(_)) => {
                                return Err(VoiceIssue::ProcessingOverload)
                            }
                        }
                    }
                }
            }
            pending.drain(..complete_length);
        }
        Ok(())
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
    fn detects_two_utterances_and_ignores_silence_and_clicks() {
        let mut speech = SpeechSegmenter::new(320);
        let quiet = [0.0; 320];
        let voiced = [0.1; 320];
        let mut clips = Vec::new();
        assert!(speech.push(&voiced).is_none());
        for _ in 0..50 {
            assert!(speech.push(&quiet).is_none());
        }
        for _ in 0..2 {
            for _ in 0..12 {
                assert!(speech.push(&voiced).is_none());
            }
            for _ in 0..QUIET_FRAMES {
                if let Some(clip) = speech.push(&quiet) {
                    clips.push(clip);
                }
            }
        }
        assert_eq!(clips.len(), 2);
        assert!(clips.iter().all(|clip| clip.contains(&0.1)));
    }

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
