use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, OnceCell};
use vrcx_0_core::proxy::with_remote_dns;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use super::{VoiceIssue, VoiceLanguage};

// Multilingual quantized Whisper Base from the whisper.cpp model repository.
// Both endpoints serve the same immutable LFS object. Neither receives audio.
const MODEL_NAME: &str = "ggml-base-q5_1.bin";
const MODEL_REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";
const MODEL_SIZE: usize = 59_707_625;
const MODEL_SHA256: [u8; 32] = [
    0x42, 0x2f, 0x1a, 0xe4, 0x52, 0xad, 0xe6, 0xf3, 0x0a, 0x00, 0x4d, 0x7e, 0x5c, 0x6a, 0x43, 0x19,
    0x5e, 0x44, 0x33, 0xbc, 0x37, 0x0b, 0xf2, 0x3f, 0xac, 0x9c, 0xc5, 0x91, 0xf0, 0x1a, 0x88, 0x98,
];
const INFERENCE_TIMEOUT: Duration = Duration::from_secs(15);
const MODEL_HOSTS: [&str; 2] = ["https://huggingface.co", "https://hf-mirror.com"];

#[derive(Default)]
pub(super) struct LocalWhisper {
    context: OnceCell<Arc<WhisperContext>>,
    bytes: AtomicU64,
    inference: Arc<Mutex<()>>,
}

impl LocalWhisper {
    pub(super) fn is_ready(&self) -> bool {
        self.context.initialized()
    }

    pub(super) fn download_progress(&self) -> u8 {
        (self.bytes.load(Ordering::Relaxed) * 100 / MODEL_SIZE as u64) as u8
    }

    pub(super) async fn prepare(
        &self,
        parent: &Path,
        proxy: Option<String>,
    ) -> Result<(), VoiceIssue> {
        self.context
            .get_or_try_init(|| async {
                self.bytes.store(0, Ordering::Relaxed);
                let file = parent.join("voice-models").join(MODEL_NAME);
                let cache_path = file.clone();
                let cached = tokio::task::spawn_blocking(move || read_cached(&cache_path))
                    .await
                    .map_err(|_| VoiceIssue::ModelUnavailable)?;

                let (data, cache) = match cached {
                    Some(data) => (data, None),
                    None => (self.download(proxy).await?, Some(file)),
                };
                tokio::task::spawn_blocking(move || {
                    if let Some(file) = cache {
                        write_cached(&file, &data)?;
                    }
                    whisper_rs::install_logging_hooks();
                    let mut params = WhisperContextParameters::default();
                    params.use_gpu(false);
                    WhisperContext::new_from_buffer_with_params(&data, params)
                        .map(Arc::new)
                        .map_err(|_| VoiceIssue::ModelUnavailable)
                })
                .await
                .map_err(|_| VoiceIssue::ModelUnavailable)?
            })
            .await?;
        Ok(())
    }

    async fn download(&self, proxy: Option<String>) -> Result<Vec<u8>, VoiceIssue> {
        let mut client = Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(180));
        if let Some(proxy) = proxy {
            let proxy = reqwest::Proxy::all(with_remote_dns(&proxy).as_ref())
                .map_err(|_| VoiceIssue::ModelDownloadFailed)?;
            client = client.proxy(proxy);
        }
        let client = client
            .build()
            .map_err(|_| VoiceIssue::ModelDownloadFailed)?;
        for host in MODEL_HOSTS {
            self.bytes.store(0, Ordering::Relaxed);
            let url = format!("{host}/ggerganov/whisper.cpp/resolve/{MODEL_REVISION}/{MODEL_NAME}");
            if let Ok(model) = self.download_once(&client, &url).await {
                return Ok(model);
            }
        }
        Err(VoiceIssue::ModelDownloadFailed)
    }

    async fn download_once(&self, client: &Client, url: &str) -> Result<Vec<u8>, VoiceIssue> {
        let mut response = client
            .get(url)
            .send()
            .await
            .map_err(|_| VoiceIssue::ModelDownloadFailed)?;
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|bytes| bytes != MODEL_SIZE as u64)
        {
            return Err(VoiceIssue::ModelDownloadFailed);
        }

        let mut model = Vec::with_capacity(MODEL_SIZE);
        let mut digest = Sha256::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| VoiceIssue::ModelDownloadFailed)?
        {
            if model.len() + chunk.len() > MODEL_SIZE {
                return Err(VoiceIssue::ModelDownloadFailed);
            }
            digest.update(&chunk);
            model.extend_from_slice(&chunk);
            self.bytes.store(model.len() as u64, Ordering::Relaxed);
        }
        if model.len() != MODEL_SIZE || digest.finalize().as_slice() != MODEL_SHA256 {
            return Err(VoiceIssue::ModelDownloadFailed);
        }
        Ok(model)
    }

    pub(super) async fn transcribe(
        &self,
        wav: &[u8],
        language: VoiceLanguage,
        translate: bool,
    ) -> Result<String, VoiceIssue> {
        let samples = decode_recording(wav)?;
        let context = self
            .context
            .get()
            .cloned()
            .ok_or(VoiceIssue::ModelUnavailable)?;
        let started = Instant::now();
        let audio_ms = samples.len() / 16;
        let result = run_inference(
            self.inference.clone(),
            INFERENCE_TIMEOUT,
            move |cancelled| infer(&context, &samples, language, translate, cancelled),
        )
        .await;
        if matches!(result, Err(VoiceIssue::Timeout)) {
            tracing::error!(
                model = MODEL_NAME,
                audio_ms,
                elapsed_ms = started.elapsed().as_millis() as u64,
                translate,
                "local voice processing timed out"
            );
        }
        result
    }
}

async fn run_inference<T: Send + 'static>(
    inference: Arc<Mutex<()>>,
    limit: Duration,
    work: impl FnOnce(&AtomicBool) -> Result<T, VoiceIssue> + Send + 'static,
) -> Result<T, VoiceIssue> {
    let cancellation = CancelOnDrop(Arc::new(AtomicBool::new(false)));
    let cancelled = cancellation.0.clone();
    tokio::time::timeout(limit, async move {
        let exclusive = inference.lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let _exclusive = exclusive;
            if cancelled.load(Ordering::Relaxed) {
                return Err(VoiceIssue::Timeout);
            }
            work(&cancelled)
        })
        .await
        .map_err(|_| VoiceIssue::ModelUnavailable)?
    })
    .await
    .map_err(|_| VoiceIssue::Timeout)?
}

fn read_cached(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() != MODEL_SIZE as u64 {
        return None;
    }
    let mut data = Vec::with_capacity(MODEL_SIZE);
    file.take((MODEL_SIZE + 1) as u64)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() == MODEL_SIZE && Sha256::digest(&data).as_slice() == MODEL_SHA256).then_some(data)
}

fn write_cached(path: &Path, data: &[u8]) -> Result<(), VoiceIssue> {
    let dir = path.parent().ok_or(VoiceIssue::Storage)?;
    std::fs::create_dir_all(dir).map_err(|_| VoiceIssue::Storage)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| VoiceIssue::Storage)?;
    temp.write_all(data)
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|_| VoiceIssue::Storage)?;
    temp.persist(path).map_err(|_| VoiceIssue::Storage)?;
    Ok(())
}

// Voice capture emits a canonical 44-byte header, then 16-bit 16 kHz mono PCM.
fn decode_recording(wav: &[u8]) -> Result<Vec<f32>, VoiceIssue> {
    let pcm = wav
        .get(44..)
        .filter(|pcm| !pcm.is_empty() && pcm.len() % 2 == 0)
        .ok_or(VoiceIssue::NoSpeech)?;
    Ok(pcm
        .chunks_exact(2)
        .map(|bytes| f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0)
        .collect())
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

unsafe extern "C" fn abort_inference(data: *mut c_void) -> bool {
    // SAFETY: infer passes a live shared AtomicBool and retains it until full returns.
    unsafe { &*data.cast::<AtomicBool>() }.load(Ordering::Relaxed)
}

fn audio_context(samples: usize, model_limit: i32) -> i32 {
    // Whisper's encoder uses one frame per 20 ms at 16 kHz. Leave room
    // after the speech for timestamp decoding and retain at least 10 s.
    let frames = samples.div_ceil(320);
    (frames + 64)
        .next_multiple_of(32)
        .max(512)
        .min(model_limit as usize) as i32
}

fn infer(
    context: &WhisperContext,
    samples: &[f32],
    language: VoiceLanguage,
    translate: bool,
    cancelled: &AtomicBool,
) -> Result<String, VoiceIssue> {
    let mut state = context
        .create_state()
        .map_err(|_| VoiceIssue::ModelUnavailable)?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism().map_or(2, |cpus| cpus.get().min(4));
    params.set_n_threads(threads as i32);
    params.set_audio_ctx(audio_context(samples.len(), context.n_audio_ctx()));
    params.set_language(language.code());
    params.set_translate(translate);
    params.set_no_context(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    // SAFETY: The callback only reads an AtomicBool. Its storage stays alive for
    // this synchronous full call, and neither pointer is retained afterward.
    unsafe {
        params.set_abort_callback(Some(abort_inference));
        params.set_abort_callback_user_data((cancelled as *const AtomicBool).cast_mut().cast());
    }
    state
        .full(params, samples)
        .map_err(|_| VoiceIssue::ModelUnavailable)?;
    let mut text = String::new();
    for segment in state.as_iter() {
        let segment = segment
            .to_str_lossy()
            .map_err(|_| VoiceIssue::InvalidResponse)?;
        text.push_str(&segment);
    }
    let text = text.trim();
    if text.is_empty() {
        Err(VoiceIssue::NoSpeech)
    } else {
        Ok(text.chars().take(4_000).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn inference_timeout_cancels_a_running_worker() {
        let gate = Arc::new(Mutex::new(()));
        let (started, worker_started) = tokio::sync::oneshot::channel();
        let (finished, worker_finished) = tokio::sync::oneshot::channel();
        let inference = tokio::spawn(run_inference(
            gate.clone(),
            Duration::from_millis(250),
            move |cancelled| {
                let _ = started.send(());
                while !cancelled.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let _ = finished.send(());
                Ok(())
            },
        ));
        worker_started.await.unwrap();
        assert!(matches!(inference.await.unwrap(), Err(VoiceIssue::Timeout)));
        tokio::time::timeout(Duration::from_secs(2), worker_finished)
            .await
            .unwrap()
            .unwrap();
        let next = run_inference(gate, Duration::from_secs(2), |_| Ok("ready")).await;
        assert_eq!(next.unwrap(), "ready");
    }

    #[tokio::test]
    async fn inference_timeout_also_bounds_waiting_for_the_worker() {
        let gate = Arc::new(Mutex::new(()));
        let _exclusive = gate.lock().await;
        let result = run_inference(gate.clone(), Duration::from_millis(10), |_| {
            panic!("the previous worker still holds the lock");
        })
        .await;
        assert!(matches!(result, Err::<(), _>(VoiceIssue::Timeout)));
    }

    #[test]
    fn short_recordings_use_a_smaller_context_without_truncating_the_clip() {
        assert_eq!(audio_context(3 * 16_000, 1_500), 512);
        assert_eq!(audio_context(20 * 16_000, 1_500), 1_088);
        assert_eq!(audio_context(30 * 16_000, 1_500), 1_500);
    }

    #[test]
    fn decodes_the_recorders_signed_mono_pcm() {
        let wav = super::super::audio::encode_wav(&[0.5; 3200], 16_000).unwrap();
        let samples = decode_recording(&wav).unwrap();
        assert_eq!(samples, vec![0.5; 3200]);
        assert!(matches!(decode_recording(&[]), Err(VoiceIssue::NoSpeech)));
    }

    #[test]
    fn invalid_model_file_cannot_be_loaded_from_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice-models").join(MODEL_NAME);
        write_cached(&path, b"invalid").unwrap();
        assert!(read_cached(&path).is_none());
        assert_eq!(std::fs::read(path).unwrap(), b"invalid");
    }
}
