#[cfg(any(test, all(windows, feature = "voice-chatbox")))]
mod audio;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod kikitan;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod local;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod provider;

#[cfg(all(windows, feature = "voice-chatbox"))]
use std::sync::Arc;
#[cfg(any(test, all(windows, feature = "voice-chatbox")))]
use std::time::{Duration, Instant};
use std::{
    io::Write,
    path::PathBuf,
    sync::{mpsc, Mutex, MutexGuard},
};

use serde::{Deserialize, Serialize};
use specta::Type;
use vrcx_0_application_game::chatbox::ChatboxSendOutcome;
use vrcx_0_osc::fit_chatbox_text;
#[cfg(all(windows, feature = "voice-chatbox"))]
use vrcx_0_outbound_adapters::open_device_secret;
use vrcx_0_outbound_adapters::seal_device_secret;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceLanguage {
    #[default]
    Auto,
    Chinese,
    Japanese,
    English,
}

#[cfg(all(windows, feature = "voice-chatbox"))]
impl VoiceLanguage {
    fn code(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Chinese => Some("zh"),
            Self::Japanese => Some("ja"),
            Self::English => Some("en"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Auto => "the source language",
            Self::Chinese => "Chinese",
            Self::Japanese => "Japanese",
            Self::English => "English",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceProvider {
    #[default]
    Local,
    Groq,
    Kikitan,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceSettings {
    pub provider: VoiceProvider,
    pub auto_send: bool,
    pub translate: bool,
    pub device_id: Option<String>,
    pub source_language: VoiceLanguage,
    pub target_language: VoiceLanguage,
    pub speech_model: String,
    pub translation_model: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            provider: VoiceProvider::Local,
            auto_send: false,
            translate: false,
            device_id: None,
            source_language: VoiceLanguage::Auto,
            target_language: VoiceLanguage::English,
            speech_model: "whisper-large-v3-turbo".into(),
            translation_model: "llama-3.3-70b-versatile".into(),
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
pub enum VoiceKeyUpdate {
    Keep,
    Replace(String),
    Remove,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct StoredSettings {
    settings: VoiceSettings,
    api_key: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, Type, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum VoiceIssue {
    #[error("voice is unavailable on this platform")]
    Unsupported,
    #[error("microphone is unavailable")]
    DeviceUnavailable,
    #[error("microphone access was denied")]
    MicPermission,
    #[error("microphone is busy")]
    MicBusy,
    #[error("microphone format is unsupported")]
    MicFormat,
    #[error("microphone stream could not be opened")]
    MicOpenFailed,
    #[error("voice processing cannot keep up with the input")]
    ProcessingOverload,
    #[error("no speech to transcribe")]
    NoSpeech,
    #[error("Groq API key required")]
    MissingKey,
    #[error("invalid Groq API key")]
    InvalidKey,
    #[error("voice service limited the request rate")]
    RateLimited,
    #[error("voice service timed out")]
    Timeout,
    #[error("could not connect to the voice service")]
    NetworkUnavailable,
    #[error("voice service did not accept the request")]
    ServiceRejected,
    #[error("voice service returned an invalid response")]
    InvalidResponse,
    #[error("voice service is unavailable")]
    ServiceUnavailable,
    #[error("could not download or verify the local speech model")]
    ModelDownloadFailed,
    #[error("the local speech model could not run")]
    ModelUnavailable,
    #[error("voice settings could not be stored securely")]
    Storage,
    #[error("invalid voice settings")]
    InvalidSettings,
    #[error("VRChat session changed")]
    ContextChanged,
    #[error("Chatbox did not send the message")]
    ChatboxUnavailable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoicePhase {
    #[default]
    Idle,
    Preparing,
    Connecting,
    Listening,
    Transcribing,
    Translating,
    Preview,
}

#[derive(Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceListeningMode {
    Transcription,
    Translation,
    OfflineEnglish,
}

#[derive(Serialize, Type)]
pub struct VoiceDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoicePreview {
    pub id: u32,
    pub transcript: String,
    pub translation: Option<String>,
    pub send_text: String,
    pub sent: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSnapshot {
    pub supported: bool,
    pub listening: bool,
    pub phase: VoicePhase,
    pub settings: VoiceSettings,
    pub has_api_key: bool,
    pub model_download_progress: Option<u8>,
    pub issue: Option<VoiceIssue>,
    pub preview: Option<VoicePreview>,
    pub partial: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct VoiceContext {
    pub running: bool,
    pub game_started: Option<String>,
    pub login_generation: u64,
    pub location: Option<(String, String)>,
}

type SendToChatbox =
    dyn Fn(&str) -> vrcx_0_application_core::Result<ChatboxSendOutcome> + Send + Sync;

pub struct VoiceChatbox {
    path: PathBuf,
    load_failed: bool,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    groq: tokio::sync::OnceCell<provider::Groq>,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    local: local::LocalWhisper,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    model_proxy: Box<dyn Fn() -> Option<String> + Send + Sync>,
    context: Box<dyn Fn() -> VoiceContext + Send + Sync>,
    send_to_chatbox: Box<SendToChatbox>,
    inner: Mutex<State>,
}

#[derive(Default)]
struct State {
    stored: StoredSettings,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    closed: bool,
    issue: Option<VoiceIssue>,
    phase: VoicePhase,
    id: u32,
    listening: bool,
    #[cfg(any(test, all(windows, feature = "voice-chatbox")))]
    preview_id: u32,
    stop_recording: Option<mpsc::Sender<()>>,
    job: Option<tokio::task::AbortHandle>,
    preview: Option<(VoicePreview, VoiceContext)>,
    partial: Option<String>,
}

impl State {
    fn cancel(&mut self) {
        self.id = self.id.wrapping_add(1);
        self.listening = false;
        if let Some(stop) = self.stop_recording.take() {
            let _ = stop.send(());
        }
        if let Some(job) = self.job.take() {
            job.abort();
        }
        self.phase = VoicePhase::Idle;
        self.preview = None;
        self.partial = None;
        self.issue = None;
    }
}

impl VoiceChatbox {
    pub(crate) fn new(
        path: PathBuf,
        context: impl Fn() -> VoiceContext + Send + Sync + 'static,
        send_to_chatbox: impl Fn(&str) -> vrcx_0_application_core::Result<ChatboxSendOutcome>
            + Send
            + Sync
            + 'static,
        model_proxy: impl Fn() -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        #[cfg(not(all(windows, feature = "voice-chatbox")))]
        let _ = model_proxy;
        let (mut stored, load_failed) = match std::fs::read(&path) {
            Ok(data) => match serde_json::from_slice(&data) {
                Ok(stored) => (stored, false),
                Err(_) => (StoredSettings::default(), true),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (StoredSettings::default(), false)
            }
            Err(_) => (StoredSettings::default(), true),
        };
        normalize_local_settings(&mut stored.settings);
        Self {
            path,
            load_failed,
            #[cfg(all(windows, feature = "voice-chatbox"))]
            groq: tokio::sync::OnceCell::new(),
            #[cfg(all(windows, feature = "voice-chatbox"))]
            local: local::LocalWhisper::default(),
            #[cfg(all(windows, feature = "voice-chatbox"))]
            model_proxy: Box::new(model_proxy),
            context: Box::new(context),
            send_to_chatbox: Box::new(send_to_chatbox),
            inner: Mutex::new(State {
                stored,
                issue: load_failed.then_some(VoiceIssue::Storage),
                ..State::default()
            }),
        }
    }

    pub const fn supported() -> bool {
        cfg!(all(windows, feature = "voice-chatbox"))
    }

    pub fn snapshot(&self) -> VoiceSnapshot {
        let state = self.lock();
        #[cfg(all(windows, feature = "voice-chatbox"))]
        let model_download_progress =
            (state.phase == VoicePhase::Preparing).then(|| self.local.download_progress());
        #[cfg(not(all(windows, feature = "voice-chatbox")))]
        let model_download_progress = None;
        VoiceSnapshot {
            supported: Self::supported(),
            listening: state.listening,
            phase: state.phase,
            settings: state.stored.settings.clone(),
            has_api_key: state.stored.api_key.is_some(),
            model_download_progress,
            issue: state.issue,
            preview: state.preview.as_ref().map(|(preview, _)| preview.clone()),
            partial: state.partial.clone(),
        }
    }

    pub fn save(&self, mut settings: VoiceSettings, key: VoiceKeyUpdate) -> Result<(), VoiceIssue> {
        if !Self::supported() {
            return Err(VoiceIssue::Unsupported);
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }
        normalize_local_settings(&mut settings);
        settings.speech_model = settings.speech_model.trim().to_owned();
        settings.translation_model = settings.translation_model.trim().to_owned();
        if settings
            .device_id
            .as_ref()
            .is_some_and(|id| id.is_empty() || id.len() > 2048 || id.contains('\0'))
            || (settings.provider == VoiceProvider::Groq
                && (!valid_model(&settings.speech_model)
                    || !valid_model(&settings.translation_model)))
            || (settings.translate && settings.target_language == VoiceLanguage::Auto)
        {
            return Err(VoiceIssue::InvalidSettings);
        }
        let mut state = self.lock();
        if state.listening {
            return Err(VoiceIssue::InvalidSettings);
        }
        let api_key = match key {
            VoiceKeyUpdate::Keep => state.stored.api_key.clone(),
            VoiceKeyUpdate::Replace(key) => {
                let key = key.trim();
                if key.is_empty()
                    || key.len() > 512
                    || key.bytes().any(|b| !(33..=126).contains(&b))
                {
                    return Err(VoiceIssue::InvalidKey);
                }
                Some(seal_device_secret(key).ok_or(VoiceIssue::Storage)?)
            }
            VoiceKeyUpdate::Remove => None,
        };
        let next = StoredSettings { settings, api_key };
        let data = serde_json::to_vec(&next).map_err(|_| VoiceIssue::Storage)?;
        let folder = self.path.parent().ok_or(VoiceIssue::Storage)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| VoiceIssue::Storage)?;
        temp.write_all(&data)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| VoiceIssue::Storage)?;
        temp.persist(&self.path).map_err(|_| VoiceIssue::Storage)?;
        state.issue = None;
        state.stored = next;
        Ok(())
    }

    pub fn devices(&self) -> Result<Vec<VoiceDevice>, VoiceIssue> {
        #[cfg(all(windows, feature = "voice-chatbox"))]
        return audio::native::devices();
        #[cfg(not(all(windows, feature = "voice-chatbox")))]
        Err(VoiceIssue::Unsupported)
    }

    pub fn stop_listening(&self) {
        let mut state = self.lock();
        if state.listening {
            let preview = state.preview.take();
            state.cancel();
            state.preview = preview;
        }
    }

    pub(crate) fn shutdown(&self) {
        let mut state = self.lock();
        #[cfg(all(windows, feature = "voice-chatbox"))]
        {
            state.closed = true;
        }
        state.cancel();
    }

    pub fn send_preview(&self, id: u32, translation: Option<&str>) -> Result<(), VoiceIssue> {
        let mut state = self.lock();
        let (preview, context) = state
            .preview
            .as_mut()
            .filter(|(preview, _)| preview.id == id)
            .ok_or(VoiceIssue::ContextChanged)?;
        if preview.sent {
            return Ok(());
        }
        if !context.running {
            return Err(VoiceIssue::ChatboxUnavailable);
        }
        if (self.context)() != *context {
            return Err(VoiceIssue::ContextChanged);
        }
        let send_text = translation.map(fit_chatbox_text);
        let send_text = send_text.as_deref().unwrap_or(&preview.send_text);
        if send_text.is_empty() {
            return Err(VoiceIssue::NoSpeech);
        }
        match (self.send_to_chatbox)(send_text) {
            Ok(ChatboxSendOutcome::Sent { .. }) => {
                preview.sent = true;
                Ok(())
            }
            _ => Err(VoiceIssue::ChatboxUnavailable),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

fn normalize_local_settings(settings: &mut VoiceSettings) {
    if settings.provider == VoiceProvider::Local {
        settings.target_language = VoiceLanguage::English;
    }
}

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_/.".contains(&byte))
}

#[cfg(all(windows, feature = "voice-chatbox"))]
impl VoiceChatbox {
    pub fn start_listening(self: &Arc<Self>, mode: VoiceListeningMode) -> Result<(), VoiceIssue> {
        let mut state = self.lock();
        if state.closed {
            return Err(VoiceIssue::Unsupported);
        }
        if state.listening {
            return Ok(());
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }

        let mut settings = state.stored.settings.clone();
        settings.translate = matches!(mode, VoiceListeningMode::OfflineEnglish);
        if (settings.translate && settings.provider != VoiceProvider::Local)
            || (settings.provider == VoiceProvider::Kikitan
                && settings.source_language == VoiceLanguage::Auto)
        {
            return Err(VoiceIssue::InvalidSettings);
        }
        settings.auto_send &= matches!(mode, VoiceListeningMode::Transcription);
        let key = if settings.provider == VoiceProvider::Groq {
            Some(
                state
                    .stored
                    .api_key
                    .as_deref()
                    .and_then(open_device_secret)
                    .ok_or(VoiceIssue::MissingKey)?,
            )
        } else {
            None
        };
        state.cancel();
        state.listening = true;
        state.phase = if settings.provider == VoiceProvider::Kikitan {
            VoicePhase::Connecting
        } else if settings.provider == VoiceProvider::Local && !self.local.is_ready() {
            VoicePhase::Preparing
        } else {
            VoicePhase::Listening
        };
        let id = state.id;
        let (stop, end) = mpsc::channel();
        state.stop_recording = Some(stop);
        let runtime = self.clone();
        state.job = Some(
            tokio::spawn(async move {
                if settings.provider == VoiceProvider::Kikitan {
                    if let Err(issue) = kikitan::listen(&runtime, id, settings, end).await {
                        if issue != VoiceIssue::ContextChanged {
                            tracing::error!(?issue, "Kikitan streaming session stopped");
                        }
                        runtime.fail(id, issue);
                    }
                    return;
                }
                if settings.provider == VoiceProvider::Local && !runtime.local.is_ready() {
                    let result = match runtime.path.parent() {
                        Some(parent) => {
                            runtime.local.prepare(parent, (runtime.model_proxy)()).await
                        }
                        None => Err(VoiceIssue::Storage),
                    };
                    if let Err(issue) = result {
                        return runtime.fail(id, issue);
                    }
                }
                if !runtime.set_phase(id, VoicePhase::Listening) {
                    return;
                }
                let (output, mut utterances) = tokio::sync::mpsc::channel(3);
                let device = settings.device_id.clone();
                let audio_runtime = runtime.clone();
                if std::thread::Builder::new()
                    .name("sakura-voice-input".into())
                    .spawn(move || {
                        audio::native::record(device, end, output, || (audio_runtime.context)())
                    })
                    .is_err()
                {
                    return runtime.fail(id, VoiceIssue::DeviceUnavailable);
                }
                while let Some(utterance) = utterances.recv().await {
                    let (wav, context, started) = match utterance {
                        Ok(utterance) => utterance,
                        Err(issue) => return runtime.fail(id, issue),
                    };
                    if !runtime.set_phase(id, VoicePhase::Transcribing) {
                        return;
                    }
                    match runtime.recognize(id, &settings, key.as_deref(), wav).await {
                        Ok((transcript, translation)) => runtime.finish(
                            id,
                            context,
                            transcript,
                            translation,
                            settings.auto_send,
                            started,
                        ),
                        Err(VoiceIssue::NoSpeech) => {
                            if !runtime.set_phase(id, VoicePhase::Listening) {
                                return;
                            }
                        }
                        Err(issue) => return runtime.fail(id, issue),
                    }
                }
                runtime.fail(id, VoiceIssue::DeviceUnavailable);
            })
            .abort_handle(),
        );
        Ok(())
    }

    async fn recognize(
        &self,
        id: u32,
        settings: &VoiceSettings,
        key: Option<&str>,
        wav: Vec<u8>,
    ) -> Result<(String, Result<Option<String>, VoiceIssue>), VoiceIssue> {
        if let Some(key) = key {
            let groq = self
                .groq
                .get_or_try_init(|| async { provider::Groq::new() })
                .await?;
            let transcript = groq
                .transcribe(key, &settings.speech_model, settings.source_language, wav)
                .await?;
            let translation = if settings.translate {
                if !self.set_phase(id, VoicePhase::Translating) {
                    return Err(VoiceIssue::ContextChanged);
                }
                groq.translate(
                    key,
                    &settings.translation_model,
                    settings.target_language,
                    &transcript,
                )
                .await
                .map(Some)
            } else {
                Ok(None)
            };
            return Ok((transcript, translation));
        }

        let transcript = self
            .local
            .transcribe(&wav, settings.source_language, false)
            .await?;
        let translation =
            if settings.translate && settings.source_language != VoiceLanguage::English {
                if !self.set_phase(id, VoicePhase::Translating) {
                    return Err(VoiceIssue::ContextChanged);
                }
                self.local
                    .transcribe(&wav, settings.source_language, true)
                    .await
                    .map(Some)
            } else {
                Ok(None)
            };
        Ok((transcript, translation))
    }

    fn fail(&self, id: u32, issue: VoiceIssue) {
        let mut state = self.lock();
        if state.id == id {
            state.job = None;
            if let Some(stop) = state.stop_recording.take() {
                let _ = stop.send(());
            }
            state.listening = false;
            state.phase = VoicePhase::Idle;
            state.partial = None;
            state.issue = Some(issue);
        }
    }

    pub async fn translate_kikitan_text(
        &self,
        text: &str,
        target: &str,
    ) -> Result<String, VoiceIssue> {
        if self.lock().stored.settings.provider != VoiceProvider::Kikitan {
            return Err(VoiceIssue::InvalidSettings);
        }
        let mut client = reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10));
        if let Some(proxy) = (self.model_proxy)() {
            client = client.proxy(
                reqwest::Proxy::all(vrcx_0_core::proxy::with_remote_dns(&proxy).as_ref())
                    .map_err(|_| VoiceIssue::NetworkUnavailable)?,
            );
        }
        let client = client.build().map_err(|_| VoiceIssue::NetworkUnavailable)?;
        kikitan::google_translate(&client, text, target).await
    }

    fn set_partial(&self, id: u32, partial: Option<String>) {
        let mut state = self.lock();
        if state.id == id {
            state.partial = partial;
        }
    }

    fn set_phase(&self, id: u32, phase: VoicePhase) -> bool {
        let mut state = self.lock();
        if state.id != id {
            return false;
        }
        state.phase = phase;
        true
    }
}

#[cfg(any(test, all(windows, feature = "voice-chatbox")))]
impl VoiceChatbox {
    fn finish(
        &self,
        id: u32,
        context: VoiceContext,
        transcript: String,
        translation: Result<Option<String>, VoiceIssue>,
        auto_send: bool,
        started: Instant,
    ) {
        let mut state = self.lock();
        if state.id != id {
            return;
        }
        state.partial = None;
        let resting_phase = if state.listening {
            VoicePhase::Listening
        } else {
            VoicePhase::Idle
        };
        if (self.context)() != context {
            state.phase = resting_phase;
            state.preview = None;
            state.issue = Some(VoiceIssue::ContextChanged);
            return;
        }
        let (translation, issue) = match translation {
            Ok(translation) => (translation, None),
            Err(issue) => (None, Some(issue)),
        };
        let send_text = fit_chatbox_text(translation.as_deref().unwrap_or(&transcript));
        if send_text.is_empty() {
            state.phase = resting_phase;
            state.issue = issue.or(Some(VoiceIssue::NoSpeech));
            return;
        }
        let mut sent = false;
        let mut issue = issue;
        if auto_send && issue.is_none() {
            if !context.running
                || context.location.is_none()
                || started.elapsed() > Duration::from_secs(8)
            {
                issue = Some(VoiceIssue::ChatboxUnavailable);
            } else {
                sent = matches!(
                    (self.send_to_chatbox)(&send_text),
                    Ok(ChatboxSendOutcome::Sent { .. })
                );
                if !sent {
                    issue = Some(VoiceIssue::ChatboxUnavailable);
                }
            }
        }
        let preview_id = state.preview_id;
        state.preview_id = preview_id.wrapping_add(1);
        state.preview = Some((
            VoicePreview {
                id: preview_id,
                transcript,
                translation,
                send_text,
                sent,
            },
            context,
        ));
        state.issue = issue;
        state.phase = if state.listening {
            VoicePhase::Listening
        } else {
            VoicePhase::Preview
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    };

    fn mocked_runtime() -> (VoiceChatbox, Arc<AtomicU32>, Arc<Mutex<VoiceContext>>) {
        let count = Arc::new(AtomicU32::new(0));
        let ctx = Arc::new(Mutex::new(VoiceContext {
            running: true,
            location: Some(("example-room".into(), "first-entry".into())),
            ..VoiceContext::default()
        }));
        let runtime = VoiceChatbox::new(
            tempfile::tempdir().unwrap().path().join("settings.json"),
            {
                let ctx = ctx.clone();
                move || ctx.lock().unwrap().clone()
            },
            {
                let count = count.clone();
                move |text| {
                    count.fetch_add(1, Ordering::Relaxed);
                    Ok(ChatboxSendOutcome::Sent { text: text.into() })
                }
            },
            || None,
        );
        (runtime, count, ctx)
    }

    #[tokio::test]
    async fn explicit_stop_cancels_work_and_discards_late_results() {
        let (runtime, _, ctx) = mocked_runtime();
        let pending = tokio::spawn(std::future::pending::<()>());
        let (stop, stopped) = mpsc::channel();
        {
            let mut state = runtime.lock();
            state.listening = true;
            state.phase = VoicePhase::Preparing;
            state.job = Some(pending.abort_handle());
            state.stop_recording = Some(stop);
        }
        runtime.stop_listening();
        assert_eq!(stopped.try_recv(), Ok(()));
        assert!(!runtime.snapshot().listening);
        assert!(pending.await.unwrap_err().is_cancelled());
        let context = ctx.lock().unwrap().clone();
        runtime.finish(0, context, "late".into(), Ok(None), true, Instant::now());
        assert!(runtime.snapshot().preview.is_none());
    }

    #[test]
    fn sends_preview_only_once_and_fits_chatbox_limit() {
        let (runtime, count, ctx) = mocked_runtime();
        let context = ctx.lock().unwrap().clone();
        runtime.finish(
            0,
            context,
            "あ".repeat(150),
            Ok(None),
            false,
            Instant::now(),
        );
        assert_eq!(
            runtime
                .snapshot()
                .preview
                .unwrap()
                .send_text
                .chars()
                .count(),
            144
        );
        runtime.send_preview(0, None).unwrap();
        runtime.send_preview(0, None).unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn fresh_auto_send_runs_once_and_expired_preview_requires_confirmation() {
        let (runtime, count, ctx) = mocked_runtime();
        let context = ctx.lock().unwrap().clone();
        runtime.finish(
            0,
            context.clone(),
            "sample".into(),
            Ok(Some("translation".into())),
            true,
            Instant::now(),
        );
        runtime.send_preview(0, None).unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        runtime.finish(
            0,
            context,
            "late".into(),
            Ok(None),
            true,
            Instant::now() - Duration::from_secs(10),
        );
        assert!(!runtime.snapshot().preview.unwrap().sent);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn stale_result_and_translation_error_never_auto_send() {
        let (runtime, count, ctx) = mocked_runtime();
        let first = ctx.lock().unwrap().clone();
        ctx.lock().unwrap().location.as_mut().unwrap().1 = "second-entry".into();
        runtime.finish(
            0,
            first,
            "previous room".into(),
            Ok(None),
            true,
            Instant::now(),
        );
        assert!(runtime.snapshot().preview.is_none());
        let second = ctx.lock().unwrap().clone();
        runtime.finish(
            0,
            second.clone(),
            "original".into(),
            Err(VoiceIssue::RateLimited),
            true,
            Instant::now(),
        );
        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.issue, Some(VoiceIssue::RateLimited));
        assert_eq!(snapshot.preview.unwrap().send_text, "original");
        runtime.shutdown();
        runtime.finish(0, second, "late".into(), Ok(None), true, Instant::now());
        assert!(runtime.snapshot().preview.is_none());
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }
}
