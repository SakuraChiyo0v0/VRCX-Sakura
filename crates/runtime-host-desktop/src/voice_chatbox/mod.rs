#[cfg(all(windows, feature = "voice-chatbox"))]
mod audio;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod captions;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod kikitan;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod translation;

use std::{
    io::Write,
    path::PathBuf,
    sync::{mpsc, Mutex, MutexGuard, OnceLock},
};

#[cfg(all(windows, feature = "voice-chatbox"))]
use std::{sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use specta::Type;
use vrcx_0_application_core::{RuntimeAuthScopeObserver, RuntimeAuthScopeSnapshot};
#[cfg(all(windows, feature = "voice-chatbox"))]
use vrcx_0_application_game::chatbox::ChatboxPauseReason;
use vrcx_0_application_game::chatbox::ChatboxSendOutcome;
use vrcx_0_host_desktop::tts::{SystemTtsEngine, TtsEngine};
use vrcx_0_outbound_adapters::{open_device_secret, seal_device_secret};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceLanguage {
    Auto,
    Chinese,
    Japanese,
    English,
}

impl VoiceLanguage {
    fn system_default() -> Self {
        let locale = sys_locale::get_locale().unwrap_or_default();
        if locale.starts_with("zh") {
            Self::Chinese
        } else if locale.starts_with("ja") {
            Self::Japanese
        } else {
            Self::English
        }
    }
}

const TARGET_LANGUAGES: &[&str] = &[
    "cs", "de", "en", "es", "fr", "ja", "ko", "pt", "ru", "zh-CN", "zh-TW",
];
const MAX_TARGETS: usize = 4;
const INPUT_THRESHOLD_DB: std::ops::RangeInclusive<i8> = -70..=-10;
// Cover the 250 ms UI poll interval so a short sound is visible between snapshots.
const INPUT_METER_FRAMES: usize = 13;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceTranslationProvider {
    #[default]
    Google,
    Microsoft,
    Baidu,
}

#[derive(Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoiceBaiduCredentials {
    app_id: String,
    secret: String,
}

impl VoiceBaiduCredentials {
    fn seal(mut self) -> Result<String, VoiceIssue> {
        self.app_id = self.app_id.trim().to_owned();
        self.secret = self.secret.trim().to_owned();
        if self.app_id.is_empty()
            || self.app_id.len() > 64
            || !self.app_id.bytes().all(|byte| byte.is_ascii_digit())
            || self.secret.is_empty()
            || self.secret.len() > 256
            || self.secret.chars().any(char::is_whitespace)
        {
            return Err(VoiceIssue::InvalidBaiduCredentials);
        }
        let json = serde_json::to_string(&self).map_err(|_| VoiceIssue::Storage)?;
        seal_device_secret(&json).ok_or(VoiceIssue::Storage)
    }
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceSettings {
    pub device_id: Option<String>,
    pub input_threshold_enabled: bool,
    pub input_threshold_db: i8,
    pub source_language: VoiceLanguage,
    pub target_language: String,
    pub additional_target_languages: Vec<String>,
    pub include_original: bool,
    pub translation_provider: VoiceTranslationProvider,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            device_id: None,
            input_threshold_enabled: false,
            input_threshold_db: -40,
            source_language: VoiceLanguage::system_default(),
            target_language: "en".into(),
            additional_target_languages: Vec::new(),
            include_original: false,
            translation_provider: VoiceTranslationProvider::Google,
        }
    }
}

impl VoiceSettings {
    fn normalized_targets(&self) -> Vec<String> {
        let mut targets = Vec::with_capacity(MAX_TARGETS);
        for target in
            std::iter::once(&self.target_language).chain(&self.additional_target_languages)
        {
            if TARGET_LANGUAGES.contains(&target.as_str()) && !targets.contains(target) {
                targets.push(target.clone());
                if targets.len() == MAX_TARGETS {
                    break;
                }
            }
        }
        targets
    }
}

#[derive(Default, Deserialize, Serialize)]
struct StoredSettings {
    settings: VoiceSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    baidu_credentials: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type, thiserror::Error)]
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
    #[error("voice settings could not be stored")]
    Storage,
    #[error("invalid voice settings")]
    InvalidSettings,
    #[error("the selected voice result has changed")]
    ContextChanged,
    #[error("VRChat Chatbox is unavailable while game isolation is on")]
    ChatboxIsolated,
    #[error("could not send the message to the configured VRChat OSC address")]
    ChatboxUnavailable,
    #[error("translation failed")]
    TranslationFailed,
    #[error("Baidu Translate credentials are missing or inaccessible on this device")]
    BaiduCredentialsRequired,
    #[error("Baidu Translate credentials are invalid or the account cannot use the API")]
    InvalidBaiduCredentials,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoicePhase {
    #[default]
    Idle,
    Connecting,
    Reconnecting,
    Listening,
    Translating,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceListeningMode {
    Transcription,
    Translation,
}

#[derive(Serialize, Type)]
pub struct VoiceDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VoiceTranslation {
    Translated { language: String, text: String },
    Failed { language: String, issue: VoiceIssue },
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoicePreview {
    pub id: u32,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    #[serde(skip)]
    revision: u32,
    pub transcript: String,
    pub translations: Vec<VoiceTranslation>,
    pub send_text: Option<String>,
    pub truncated: bool,
    pub sent: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSnapshot {
    pub supported: bool,
    pub listening: bool,
    pub mode: Option<VoiceListeningMode>,
    pub phase: VoicePhase,
    pub settings: VoiceSettings,
    pub input_level_db: Option<i8>,
    pub skipped_captions: u32,
    pub dropped_audio_frames: u32,
    pub baidu_configured: bool,
    pub issue: Option<VoiceIssue>,
    pub preview: Option<VoicePreview>,
    pub partial: Option<String>,
}

// Background windows need to know if the listener stopped, never what was said.
#[derive(Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VoiceListenerStatus {
    Idle,
    Listening,
    Reconnecting,
    Stopped { issue: VoiceIssue },
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct VoiceContext {
    pub running: bool,
    pub game_started: Option<String>,
    pub login_generation: u64,
    pub location: Option<(String, String)>,
}

#[cfg(all(windows, feature = "voice-chatbox"))]
type SendToChatbox =
    dyn Fn(&str) -> vrcx_0_application_core::Result<ChatboxSendOutcome> + Send + Sync;

pub struct VoiceChatbox {
    path: PathBuf,
    load_failed: bool,
    // Tool playback must not purge notifications (or be purged by them).
    tts: OnceLock<SystemTtsEngine>,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    network_proxy: Box<dyn Fn() -> Option<String> + Send + Sync>,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    context: Box<dyn Fn() -> VoiceContext + Send + Sync>,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    send_to_chatbox: Box<SendToChatbox>,
    inner: Mutex<State>,
}

#[derive(Default)]
struct State {
    settings: VoiceSettings,
    input_levels: [Option<i8>; INPUT_METER_FRAMES],
    baidu_credentials: Option<String>,
    account_generation: Option<u64>,
    closed: bool,
    issue: Option<VoiceIssue>,
    phase: VoicePhase,
    skipped_captions: u32,
    dropped_audio_frames: u32,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    retry_count: u32,
    id: u32,
    listening: bool,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    preview_id: u32,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    caption_revision: u32,
    mode: Option<VoiceListeningMode>,
    stop_recording: Option<mpsc::Sender<()>>,
    job: Option<tokio::task::AbortHandle>,
    preview: Option<VoicePreview>,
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
        self.input_levels.fill(None);
        self.partial = None;
        self.issue = None;
    }
}

impl RuntimeAuthScopeObserver for VoiceChatbox {
    fn runtime_auth_scope_changed(&self, snapshot: &RuntimeAuthScopeSnapshot) {
        let mut state = self.lock();
        let generation = snapshot.active.then_some(snapshot.generation);
        if state.account_generation != generation {
            self.clear_session(&mut state);
            state.account_generation = generation;
        }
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
        network_proxy: impl Fn() -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        #[cfg(not(all(windows, feature = "voice-chatbox")))]
        let _ = (context, network_proxy, send_to_chatbox);
        let (stored, load_failed) = match std::fs::read(&path) {
            Ok(data) => match serde_json::from_slice::<StoredSettings>(&data) {
                Ok(stored) => (stored, false),
                Err(_) => (StoredSettings::default(), true),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (StoredSettings::default(), false)
            }
            Err(_) => (StoredSettings::default(), true),
        };
        let StoredSettings {
            mut settings,
            baidu_credentials,
        } = stored;
        if settings.source_language == VoiceLanguage::Auto {
            settings.source_language = VoiceLanguage::system_default();
        }
        let mut targets = settings.normalized_targets().into_iter();
        settings.target_language = targets.next().unwrap_or_else(|| "en".into());
        settings.additional_target_languages = targets.collect();
        settings.input_threshold_db = settings
            .input_threshold_db
            .clamp(*INPUT_THRESHOLD_DB.start(), *INPUT_THRESHOLD_DB.end());
        Self {
            path,
            load_failed,
            tts: OnceLock::new(),
            #[cfg(all(windows, feature = "voice-chatbox"))]
            network_proxy: Box::new(network_proxy),
            #[cfg(all(windows, feature = "voice-chatbox"))]
            context: Box::new(context),
            #[cfg(all(windows, feature = "voice-chatbox"))]
            send_to_chatbox: Box::new(send_to_chatbox),
            inner: Mutex::new(State {
                settings,
                baidu_credentials,
                issue: load_failed.then_some(VoiceIssue::Storage),
                ..State::default()
            }),
        }
    }

    pub const fn supported() -> bool {
        cfg!(all(windows, feature = "voice-chatbox"))
    }

    pub fn listener_status(&self) -> VoiceListenerStatus {
        let state = self.lock();
        if state.listening {
            if state.phase == VoicePhase::Reconnecting {
                return VoiceListenerStatus::Reconnecting;
            }
            return VoiceListenerStatus::Listening;
        }
        if let (Some(_), Some(issue)) = (state.mode, state.issue) {
            return VoiceListenerStatus::Stopped { issue };
        }
        VoiceListenerStatus::Idle
    }

    pub fn snapshot(&self) -> VoiceSnapshot {
        let state = self.lock();
        VoiceSnapshot {
            supported: Self::supported(),
            listening: state.listening,
            mode: state.mode,
            phase: state.phase,
            settings: state.settings.clone(),
            input_level_db: state.input_levels.iter().flatten().copied().max(),
            skipped_captions: state.skipped_captions,
            dropped_audio_frames: state.dropped_audio_frames,
            baidu_configured: state
                .baidu_credentials
                .as_deref()
                .and_then(open_device_secret)
                .is_some(),
            issue: state.issue,
            preview: state.preview.clone(),
            partial: state.partial.clone(),
        }
    }

    pub fn save(
        self: &std::sync::Arc<Self>,
        settings: VoiceSettings,
        baidu_credentials: Option<VoiceBaiduCredentials>,
    ) -> Result<(), VoiceIssue> {
        if !Self::supported() {
            return Err(VoiceIssue::Unsupported);
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }
        if settings
            .device_id
            .as_ref()
            .is_some_and(|id| id.is_empty() || id.len() > 2048 || id.contains('\0'))
            || !INPUT_THRESHOLD_DB.contains(&settings.input_threshold_db)
            || settings.source_language == VoiceLanguage::Auto
            || settings.additional_target_languages.len() >= MAX_TARGETS
            || settings.normalized_targets().len() != 1 + settings.additional_target_languages.len()
        {
            return Err(VoiceIssue::InvalidSettings);
        }

        let updated_credentials = baidu_credentials
            .map(VoiceBaiduCredentials::seal)
            .transpose()?;
        let mut state = self.lock();
        #[cfg(all(windows, feature = "voice-chatbox"))]
        let changed_provider = settings.translation_provider != state.settings.translation_provider
            || updated_credentials.is_some();
        let baidu_credentials = updated_credentials.or_else(|| state.baidu_credentials.clone());
        let data = serde_json::to_vec(&StoredSettings {
            settings: settings.clone(),
            baidu_credentials: baidu_credentials.clone(),
        })
        .map_err(|_| VoiceIssue::Storage)?;
        let folder = self.path.parent().ok_or(VoiceIssue::Storage)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| VoiceIssue::Storage)?;
        temp.write_all(&data)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| VoiceIssue::Storage)?;
        temp.persist(&self.path).map_err(|_| VoiceIssue::Storage)?;
        #[cfg(all(windows, feature = "voice-chatbox"))]
        let restart = state.listening
            && (settings.device_id != state.settings.device_id
                || settings.source_language != state.settings.source_language
                || (state.mode == Some(VoiceListeningMode::Translation) && changed_provider));
        #[cfg(all(windows, feature = "voice-chatbox"))]
        if state.mode == Some(VoiceListeningMode::Translation)
            && (settings.target_language != state.settings.target_language
                || settings.additional_target_languages
                    != state.settings.additional_target_languages
                || settings.include_original != state.settings.include_original)
        {
            // Invalidate even if the user toggles back before a queued message is sent.
            state.caption_revision = state.caption_revision.wrapping_add(1);
            state.preview = None;
            if state.phase == VoicePhase::Translating {
                state.phase = VoicePhase::Listening;
            }
        }
        state.settings = settings;
        state.baidu_credentials = baidu_credentials;
        state.issue = None;
        #[cfg(all(windows, feature = "voice-chatbox"))]
        if restart {
            if let Some(mode) = state.mode {
                self.run_session(&mut state, mode, changed_provider, None);
            }
        }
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
            state.cancel();
        }
    }

    pub fn speak(&self, text: &str, voice_id: Option<&str>, volume: u8) -> Result<(), VoiceIssue> {
        let state = self.lock();
        if state.closed || state.account_generation.is_none() {
            return Err(VoiceIssue::ContextChanged);
        }
        self.tts
            .get_or_init(SystemTtsEngine::new)
            .speak(text, voice_id, volume)
            .map_err(|_| VoiceIssue::ServiceUnavailable)
    }

    pub fn tts_playing(&self) -> bool {
        self.tts.get().is_some_and(SystemTtsEngine::is_playing)
    }

    pub(crate) fn clear_account_session(&self) {
        self.clear_session(&mut self.lock());
    }

    fn clear_session(&self, state: &mut State) {
        state.cancel();
        state.preview = None;
        state.mode = None;
        state.skipped_captions = 0;
        state.dropped_audio_frames = 0;
        state.issue = self.load_failed.then_some(VoiceIssue::Storage);
        if let Some(tts) = self.tts.get() {
            let _ = tts.speak("", None, 0);
        }
    }

    pub(crate) fn shutdown(&self) {
        let mut state = self.lock();
        state.closed = true;
        self.clear_session(&mut state);
    }

    #[cfg(all(windows, feature = "voice-chatbox"))]
    fn send(&self, preview: &mut VoicePreview) -> Result<(), VoiceIssue> {
        if preview.sent {
            return Ok(());
        }
        let text = preview
            .send_text
            .as_deref()
            .ok_or(VoiceIssue::InvalidSettings)?;
        match (self.send_to_chatbox)(text) {
            Ok(ChatboxSendOutcome::Sent { .. }) => {
                preview.sent = true;
                Ok(())
            }
            Ok(ChatboxSendOutcome::Paused {
                reason: ChatboxPauseReason::Isolated,
            }) => Err(VoiceIssue::ChatboxIsolated),
            Ok(_) => Err(VoiceIssue::ChatboxUnavailable),
            Err(error) => {
                tracing::error!(reason = %error, "voice Chatbox OSC send failed");
                Err(VoiceIssue::ChatboxUnavailable)
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(all(windows, feature = "voice-chatbox"))]
impl VoiceChatbox {
    pub fn start_listening(self: &Arc<Self>, mode: VoiceListeningMode) -> Result<(), VoiceIssue> {
        let mut state = self.lock();
        if state.closed {
            return Err(VoiceIssue::Unsupported);
        }
        if state.account_generation.is_none() {
            return Err(VoiceIssue::ContextChanged);
        }
        if state.listening && state.mode == Some(mode) {
            return Ok(());
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }

        state.skipped_captions = 0;
        state.dropped_audio_frames = 0;
        self.run_session(&mut state, mode, true, None);
        Ok(())
    }

    fn run_session(
        self: &Arc<Self>,
        state: &mut State,
        mode: VoiceListeningMode,
        clear_preview: bool,
        retry_after: Option<Duration>,
    ) {
        let settings = state.settings.clone();
        let context = (self.context)();
        state.cancel();
        if state.account_generation != Some(context.login_generation) {
            state.issue = Some(VoiceIssue::ContextChanged);
            state.preview = None;
            return;
        }
        state.mode = Some(mode);
        if clear_preview
            || state
                .preview
                .as_ref()
                .is_some_and(|preview| preview.send_text.is_none())
        {
            state.preview = None;
        }
        state.listening = true;
        state.phase = if retry_after.is_some() {
            VoicePhase::Reconnecting
        } else {
            state.retry_count = 0;
            VoicePhase::Connecting
        };
        let id = state.id;
        let (stop, end) = mpsc::channel();
        state.stop_recording = Some(stop);
        let runtime = self.clone();
        state.job = Some(
            tokio::spawn(async move {
                if let Some(delay) = retry_after {
                    tokio::time::sleep(delay).await;
                }
                let result = kikitan::listen(&runtime, id, settings, mode, end, context).await;
                runtime.session_ended(
                    id,
                    mode,
                    result.err().unwrap_or(VoiceIssue::ServiceUnavailable),
                );
            })
            .abort_handle(),
        );
    }

    fn session_ended(self: &Arc<Self>, id: u32, mode: VoiceListeningMode, issue: VoiceIssue) {
        let mut state = self.lock();
        if state.id != id || !state.listening || state.closed {
            return;
        }
        if let Some(delay) = retry_delay(issue, state.retry_count) {
            state.retry_count = state.retry_count.saturating_add(1);
            // Drop old audio, translations and queued OSC messages together. The sleep
            // belongs to the new session, so pause, logout and device changes cancel it.
            self.run_session(&mut state, mode, true, Some(delay));
        } else {
            tracing::error!(?issue, "Kikitan streaming session stopped");
            state.cancel();
        }
        state.issue = Some(issue);
    }

    fn translation_client(&self) -> Result<reqwest::Client, VoiceIssue> {
        let mut client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10));
        if let Some(proxy) = (self.network_proxy)() {
            client = client.proxy(
                reqwest::Proxy::all(vrcx_0_core::proxy::with_remote_dns(&proxy).as_ref())
                    .map_err(|_| VoiceIssue::NetworkUnavailable)?,
            );
        }
        client.build().map_err(|_| VoiceIssue::NetworkUnavailable)
    }

    fn set_phase(&self, id: u32, phase: VoicePhase) -> bool {
        let mut state = self.lock();
        if state.id != id {
            return false;
        }
        // A queued translation can continue while the recognizer reconnects.
        if phase == VoicePhase::Translating
            && matches!(
                state.phase,
                VoicePhase::Connecting | VoicePhase::Reconnecting
            )
        {
            return true;
        }
        if phase == VoicePhase::Reconnecting {
            state.input_levels.fill(None);
        }
        if phase == VoicePhase::Listening && state.retry_count != 0 {
            state.retry_count = 0;
            state.issue = None;
        }
        state.phase = phase;
        true
    }

    fn set_partial(&self, id: u32, partial: Option<String>) {
        let mut state = self.lock();
        if state.id == id {
            state.partial = partial;
        }
    }

    fn filter_input(&self, id: u32, pcm: &mut [u8]) -> bool {
        let level = audio::input_level_db(pcm);
        let mut state = self.lock();
        if state.id != id || !state.listening {
            return false;
        }
        state.input_levels.rotate_right(1);
        state.input_levels[0] = Some(level);
        if state.settings.input_threshold_enabled && level < state.settings.input_threshold_db {
            // Preserve the stream clock and pauses used to detect the end of a phrase.
            pcm.fill(0);
        }
        true
    }

    fn begin_preview(&self, id: u32, revision: u32, transcript: String) -> Option<VoicePreview> {
        let mut state = self.lock();
        if state.id != id || state.caption_revision != revision {
            return None;
        }
        let preview = VoicePreview {
            id: state.preview_id,
            revision,
            transcript,
            translations: Vec::new(),
            send_text: None,
            truncated: false,
            sent: false,
        };
        state.preview_id = state.preview_id.wrapping_add(1);
        state.preview = Some(preview.clone());
        if state.mode == Some(VoiceListeningMode::Translation)
            && state.phase == VoicePhase::Listening
        {
            state.phase = VoicePhase::Translating;
        }
        state.issue = None;
        Some(preview)
    }

    fn caption_targets(&self, id: u32) -> Option<(u32, Vec<String>)> {
        let state = self.lock();
        (state.id == id).then(|| (state.caption_revision, state.settings.normalized_targets()))
    }

    fn finish_preview(
        &self,
        id: u32,
        mut preview: VoicePreview,
        translations: Vec<VoiceTranslation>,
    ) -> Option<VoicePreview> {
        let mut state = self.lock();
        if state.id != id || state.caption_revision != preview.revision {
            return None;
        }
        preview.translations = translations;
        state.issue =
            captions::prepare(&mut preview, state.mode?, state.settings.include_original).err();
        if state.phase == VoicePhase::Translating {
            state.phase = VoicePhase::Listening;
        }
        state.preview = Some(preview.clone());
        Some(preview)
    }

    fn note_skipped(&self, id: u32, captions: u64, audio_frames: u64) {
        let mut state = self.lock();
        if state.id == id && state.listening {
            state.skipped_captions = state
                .skipped_captions
                .saturating_add(captions.try_into().unwrap_or(u32::MAX));
            state.dropped_audio_frames = state
                .dropped_audio_frames
                .saturating_add(audio_frames.try_into().unwrap_or(u32::MAX));
        }
    }

    fn send_queued(&self, id: u32, mut preview: VoicePreview, context: &VoiceContext) -> usize {
        let mut state = self.lock();
        if state.id != id || state.caption_revision != preview.revision {
            return 0;
        }
        let issue = if (self.context)() == *context {
            self.send(&mut preview).err()
        } else {
            Some(VoiceIssue::ContextChanged)
        };
        if let Some(current) = state
            .preview
            .as_mut()
            .filter(|current| current.id == preview.id)
        {
            current.sent = preview.sent;
        }
        if let Some(issue) = issue {
            state.issue = Some(issue);
        }
        if preview.sent {
            preview
                .send_text
                .as_deref()
                .map_or(0, |text| text.chars().count())
        } else {
            0
        }
    }
}

#[cfg(all(windows, feature = "voice-chatbox"))]
fn retry_delay(issue: VoiceIssue, failures: u32) -> Option<Duration> {
    let seconds = match issue {
        VoiceIssue::ContextChanged => 0,
        VoiceIssue::RateLimited => 30 << failures.min(2),
        VoiceIssue::NetworkUnavailable
        | VoiceIssue::Timeout
        | VoiceIssue::InvalidResponse
        | VoiceIssue::ServiceUnavailable
        | VoiceIssue::DeviceUnavailable
        | VoiceIssue::MicBusy
        | VoiceIssue::MicOpenFailed
        | VoiceIssue::ProcessingOverload => (1 << failures.min(5)).min(30),
        _ => return None,
    };
    Some(Duration::from_secs(seconds))
}

#[cfg(all(test, windows, feature = "voice-chatbox"))]
mod tests;
