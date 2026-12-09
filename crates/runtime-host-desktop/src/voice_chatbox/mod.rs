#[cfg(any(test, all(windows, feature = "voice-chatbox")))]
mod audio;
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
#[cfg(any(test, all(windows, feature = "voice-chatbox")))]
use vrcx_0_osc::fit_chatbox_text;
use vrcx_0_outbound_adapters::{open_device_secret, seal_device_secret};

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

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceSettings {
    pub enabled: bool,
    pub auto_send: bool,
    pub translate: bool,
    pub shortcut: String,
    pub device_id: Option<String>,
    pub source_language: VoiceLanguage,
    pub target_language: VoiceLanguage,
    pub speech_model: String,
    pub translation_model: String,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_send: false,
            translate: false,
            shortcut: "Ctrl+Shift+F9".into(),
            device_id: None,
            source_language: VoiceLanguage::Auto,
            target_language: VoiceLanguage::Japanese,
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
    #[error("recording limit reached")]
    RecordingLimit,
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
    #[error("voice settings could not be stored securely")]
    Storage,
    #[error("invalid voice settings")]
    InvalidSettings,
    #[error("voice shortcut is already used or unavailable")]
    ShortcutUnavailable,
    #[error("VRChat session changed")]
    ContextChanged,
    #[error("Chatbox did not send the message")]
    ChatboxUnavailable,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoicePhase {
    #[default]
    Idle,
    Recording,
    Transcribing,
    Translating,
    Preview,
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
    pub phase: VoicePhase,
    pub settings: VoiceSettings,
    pub has_api_key: bool,
    pub issue: Option<VoiceIssue>,
    pub preview: Option<VoicePreview>,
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
    provider: tokio::sync::OnceCell<provider::Groq>,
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
    #[cfg(all(windows, feature = "voice-chatbox"))]
    pressed: bool,
    stop_recording: Option<mpsc::Sender<bool>>,
    job: Option<tokio::task::AbortHandle>,
    preview: Option<(VoicePreview, VoiceContext)>,
}

impl State {
    fn cancel(&mut self) {
        self.id = self.id.wrapping_add(1);
        if let Some(stop) = self.stop_recording.take() {
            let _ = stop.send(false);
        }
        if let Some(job) = self.job.take() {
            job.abort();
        }
        self.phase = VoicePhase::Idle;
        self.preview = None;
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
    ) -> Self {
        let (stored, load_failed) = match std::fs::read(&path) {
            Ok(data) => match serde_json::from_slice(&data) {
                Ok(stored) => (stored, false),
                Err(_) => (StoredSettings::default(), true),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (StoredSettings::default(), false)
            }
            Err(_) => (StoredSettings::default(), true),
        };
        Self {
            path,
            load_failed,
            #[cfg(all(windows, feature = "voice-chatbox"))]
            provider: tokio::sync::OnceCell::new(),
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
        VoiceSnapshot {
            supported: Self::supported(),
            phase: state.phase,
            settings: state.stored.settings.clone(),
            has_api_key: state.stored.api_key.is_some(),
            issue: state.issue,
            preview: state.preview.as_ref().map(|(preview, _)| preview.clone()),
        }
    }

    pub fn save(&self, mut settings: VoiceSettings, key: VoiceKeyUpdate) -> Result<(), VoiceIssue> {
        if !Self::supported() {
            return Err(VoiceIssue::Unsupported);
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }
        settings.shortcut = settings.shortcut.trim().to_owned();
        settings.speech_model = settings.speech_model.trim().to_owned();
        settings.translation_model = settings.translation_model.trim().to_owned();
        if settings.shortcut.is_empty()
            || settings.shortcut.len() > 64
            || settings
                .device_id
                .as_ref()
                .is_some_and(|id| id.is_empty() || id.len() > 2048 || id.contains('\0'))
            || !valid_model(&settings.speech_model)
            || !valid_model(&settings.translation_model)
            || (settings.translate && settings.target_language == VoiceLanguage::Auto)
        {
            return Err(VoiceIssue::InvalidSettings);
        }
        let mut state = self.lock();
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
        if settings.enabled && api_key.as_deref().and_then(open_device_secret).is_none() {
            return Err(VoiceIssue::MissingKey);
        }
        let next = StoredSettings { settings, api_key };
        let data = serde_json::to_vec(&next).map_err(|_| VoiceIssue::Storage)?;
        let folder = self.path.parent().ok_or(VoiceIssue::Storage)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| VoiceIssue::Storage)?;
        temp.write_all(&data)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| VoiceIssue::Storage)?;
        temp.persist(&self.path).map_err(|_| VoiceIssue::Storage)?;
        #[cfg(all(windows, feature = "voice-chatbox"))]
        if state.stored.settings.shortcut != next.settings.shortcut || !next.settings.enabled {
            state.pressed = false;
        }
        state.cancel();
        state.stored = next;
        Ok(())
    }

    pub fn devices(&self) -> Result<Vec<VoiceDevice>, VoiceIssue> {
        #[cfg(all(windows, feature = "voice-chatbox"))]
        return audio::native::devices();
        #[cfg(not(all(windows, feature = "voice-chatbox")))]
        Err(VoiceIssue::Unsupported)
    }

    pub fn shortcut_failed(&self) {
        let mut state = self.lock();
        state.cancel();
        state.issue = Some(VoiceIssue::ShortcutUnavailable);
    }

    pub(crate) fn shutdown(&self) {
        let mut state = self.lock();
        #[cfg(all(windows, feature = "voice-chatbox"))]
        {
            state.closed = true;
        }
        state.cancel();
    }

    pub fn send_preview(&self, id: u32) -> Result<(), VoiceIssue> {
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
        match (self.send_to_chatbox)(&preview.send_text) {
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

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_/.".contains(&byte))
}

#[cfg(all(windows, feature = "voice-chatbox"))]
impl VoiceChatbox {
    pub fn shortcut(self: &Arc<Self>, pressed: bool) {
        let mut state = self.lock();
        if !pressed {
            state.pressed = false;
            if let Some(stop) = state.stop_recording.take() {
                if stop.send(true).is_ok() {
                    state.phase = VoicePhase::Transcribing;
                }
            }
            return;
        }
        if state.closed || !state.stored.settings.enabled || state.pressed {
            return;
        }
        state.pressed = true;
        state.cancel();
        let Some(key) = state.stored.api_key.as_deref().and_then(open_device_secret) else {
            state.issue = Some(VoiceIssue::MissingKey);
            return;
        };
        let settings = state.stored.settings.clone();
        let context = (self.context)();
        let id = state.id;
        let (stop, end) = mpsc::channel();
        let (ready, audio) = tokio::sync::oneshot::channel();
        let device = settings.device_id.clone();
        if std::thread::Builder::new()
            .name("sakura-voice-input".into())
            .spawn(move || audio::native::record(device, end, ready))
            .is_err()
        {
            state.issue = Some(VoiceIssue::DeviceUnavailable);
            return;
        }
        state.phase = VoicePhase::Recording;
        state.stop_recording = Some(stop);
        let runtime = self.clone();
        state.job = Some(
            tokio::spawn(async move {
                let submitted = match audio.await {
                    Ok(Ok(wav)) => wav,
                    Ok(Err(issue)) => return runtime.fail(id, issue),
                    Err(_) => return runtime.fail(id, VoiceIssue::DeviceUnavailable),
                };
                let started = Instant::now();
                if !runtime.set_phase(id, VoicePhase::Transcribing) {
                    return;
                }
                let groq = match runtime
                    .provider
                    .get_or_try_init(|| async { provider::Groq::new() })
                    .await
                {
                    Ok(groq) => groq,
                    Err(issue) => return runtime.fail(id, issue),
                };
                let transcript = match groq
                    .transcribe(
                        &key,
                        &settings.speech_model,
                        settings.source_language,
                        submitted,
                    )
                    .await
                {
                    Ok(text) => text,
                    Err(issue) => return runtime.fail(id, issue),
                };
                let translation = if settings.translate {
                    if !runtime.set_phase(id, VoicePhase::Translating) {
                        return;
                    }
                    groq.translate(
                        &key,
                        &settings.translation_model,
                        settings.target_language,
                        &transcript,
                    )
                    .await
                    .map(Some)
                } else {
                    Ok(None)
                };
                runtime.finish(
                    id,
                    context,
                    transcript,
                    translation,
                    settings.auto_send,
                    started,
                );
            })
            .abort_handle(),
        );
    }

    fn fail(&self, id: u32, issue: VoiceIssue) {
        let mut state = self.lock();
        if state.id == id {
            state.job = None;
            state.stop_recording = None;
            state.phase = VoicePhase::Idle;
            state.issue = Some(issue);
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
        state.job = None;
        state.stop_recording = None;
        if (self.context)() != context {
            state.phase = VoicePhase::Idle;
            state.issue = Some(VoiceIssue::ContextChanged);
            return;
        }
        let (translation, issue) = match translation {
            Ok(translation) => (translation, None),
            Err(issue) => (None, Some(issue)),
        };
        let send_text = fit_chatbox_text(translation.as_deref().unwrap_or(&transcript));
        if send_text.is_empty() {
            state.phase = VoicePhase::Idle;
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
        state.preview = Some((
            VoicePreview {
                id,
                transcript,
                translation,
                send_text,
                sent,
            },
            context,
        ));
        state.issue = issue;
        state.phase = VoicePhase::Preview;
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
        );
        (runtime, count, ctx)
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
        runtime.send_preview(0).unwrap();
        runtime.send_preview(0).unwrap();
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
        runtime.send_preview(0).unwrap();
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
