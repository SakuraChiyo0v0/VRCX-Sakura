#[cfg(all(windows, feature = "voice-chatbox"))]
mod audio;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod kikitan;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod translation;

use std::{
    io::Write,
    path::PathBuf,
    sync::{mpsc, Mutex, MutexGuard},
};

#[cfg(all(windows, feature = "voice-chatbox"))]
use std::{sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use specta::Type;
#[cfg(all(windows, feature = "voice-chatbox"))]
use vrcx_0_application_game::chatbox::ChatboxPauseReason;
use vrcx_0_application_game::chatbox::ChatboxSendOutcome;
#[cfg(all(windows, feature = "voice-chatbox"))]
use vrcx_0_osc::fit_chatbox_text;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceTranslationProvider {
    #[default]
    Google,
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
    pub source_language: VoiceLanguage,
    pub target_language: String,
    pub translation_provider: VoiceTranslationProvider,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            device_id: None,
            source_language: VoiceLanguage::system_default(),
            target_language: "en".into(),
            translation_provider: VoiceTranslationProvider::Google,
        }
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
#[serde(rename_all = "camelCase")]
pub struct VoicePreview {
    pub id: u32,
    pub transcript: String,
    pub translation: Option<String>,
    pub send_text: Option<String>,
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
    pub baidu_configured: bool,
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

#[cfg(all(windows, feature = "voice-chatbox"))]
type SendToChatbox =
    dyn Fn(&str) -> vrcx_0_application_core::Result<ChatboxSendOutcome> + Send + Sync;

pub struct VoiceChatbox {
    path: PathBuf,
    load_failed: bool,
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
    baidu_credentials: Option<String>,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    closed: bool,
    issue: Option<VoiceIssue>,
    phase: VoicePhase,
    id: u32,
    listening: bool,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    preview_id: u32,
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
        if !TARGET_LANGUAGES.contains(&settings.target_language.as_str()) {
            settings.target_language = "en".into();
        }
        Self {
            path,
            load_failed,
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

    pub fn snapshot(&self) -> VoiceSnapshot {
        let state = self.lock();
        VoiceSnapshot {
            supported: Self::supported(),
            listening: state.listening,
            mode: state.mode,
            phase: state.phase,
            settings: state.settings.clone(),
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
            || settings.source_language == VoiceLanguage::Auto
            || !TARGET_LANGUAGES.contains(&settings.target_language.as_str())
        {
            return Err(VoiceIssue::InvalidSettings);
        }

        let updated_credentials = baidu_credentials
            .map(VoiceBaiduCredentials::seal)
            .transpose()?;
        let mut state = self.lock();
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
                || settings.source_language != state.settings.source_language);
        state.settings = settings;
        state.baidu_credentials = baidu_credentials;
        state.issue = None;
        #[cfg(all(windows, feature = "voice-chatbox"))]
        if restart {
            if let Some(mode) = state.mode {
                self.run_session(&mut state, mode, false);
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

    pub(crate) fn shutdown(&self) {
        let mut state = self.lock();
        #[cfg(all(windows, feature = "voice-chatbox"))]
        {
            state.closed = true;
        }
        state.cancel();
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
        if state.listening && state.mode == Some(mode) {
            return Ok(());
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }

        self.run_session(&mut state, mode, true);
        Ok(())
    }

    fn run_session(
        self: &Arc<Self>,
        state: &mut State,
        mode: VoiceListeningMode,
        clear_preview: bool,
    ) {
        let settings = state.settings.clone();
        state.cancel();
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
        state.phase = VoicePhase::Connecting;
        let id = state.id;
        let (stop, end) = mpsc::channel();
        state.stop_recording = Some(stop);
        let runtime = self.clone();
        state.job = Some(
            tokio::spawn(async move {
                if let Err(issue) = kikitan::listen(&runtime, id, settings, mode, end).await {
                    tracing::error!(?issue, "Kikitan streaming session stopped");
                    let mut state = runtime.lock();
                    if state.id == id {
                        state.cancel();
                        state.issue = Some(issue);
                    }
                }
            })
            .abort_handle(),
        );
    }

    fn translation_client(&self) -> Result<reqwest::Client, VoiceIssue> {
        let mut client = reqwest::Client::builder()
            .https_only(true)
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
        state.phase = phase;
        true
    }

    fn set_partial(&self, id: u32, partial: Option<String>) {
        let mut state = self.lock();
        if state.id == id {
            state.partial = partial;
        }
    }

    fn begin_preview(&self, id: u32, transcript: String) -> Option<VoicePreview> {
        let mut state = self.lock();
        if state.id != id {
            return None;
        }
        let preview = VoicePreview {
            id: state.preview_id,
            transcript,
            translation: None,
            send_text: None,
            sent: false,
        };
        state.preview_id = state.preview_id.wrapping_add(1);
        state.preview = Some(preview.clone());
        state.issue = None;
        Some(preview)
    }

    fn target_language(&self, id: u32) -> Option<String> {
        let state = self.lock();
        (state.id == id).then(|| state.settings.target_language.clone())
    }

    fn translation_provider(&self, id: u32) -> Option<(VoiceTranslationProvider, Option<String>)> {
        let state = self.lock();
        (state.id == id).then(|| {
            (
                state.settings.translation_provider,
                state.baidu_credentials.clone(),
            )
        })
    }

    fn finish_preview(
        &self,
        id: u32,
        mut preview: VoicePreview,
        translation: Result<Option<String>, VoiceIssue>,
    ) -> Option<VoicePreview> {
        let mut state = self.lock();
        if state.id != id {
            return None;
        }
        state.issue = match translation {
            Ok(translation) => {
                preview.translation = translation;
                let text = fit_chatbox_text(
                    preview
                        .translation
                        .as_deref()
                        .unwrap_or(&preview.transcript),
                );
                preview.send_text = (!text.is_empty()).then_some(text);
                None
            }
            Err(issue) => {
                tracing::warn!(?issue, "voice translation failed");
                Some(match issue {
                    VoiceIssue::BaiduCredentialsRequired | VoiceIssue::InvalidBaiduCredentials => {
                        issue
                    }
                    _ => VoiceIssue::TranslationFailed,
                })
            }
        };
        if state.phase == VoicePhase::Translating {
            state.phase = VoicePhase::Listening;
        }
        state.preview = Some(preview.clone());
        Some(preview)
    }

    fn note_caption_skipped(&self, id: u32, preview_id: u32) {
        let mut state = self.lock();
        if state.id == id
            && state
                .preview
                .as_ref()
                .is_some_and(|preview| preview.id == preview_id)
        {
            state.issue = Some(VoiceIssue::ProcessingOverload);
        }
    }

    fn send_queued(&self, id: u32, mut preview: VoicePreview, context: &VoiceContext) -> usize {
        let mut state = self.lock();
        if state.id != id {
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

#[cfg(all(test, windows, feature = "voice-chatbox"))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn stores_baidu_credentials_encrypted_without_exposing_them_in_the_snapshot() {
        use vrcx_0_persistence::secrets;

        if !secrets::is_initialized() {
            secrets::init_secrets(Some([31; 32]), false);
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("voice.json");
        let new_runtime = || {
            Arc::new(VoiceChatbox::new(
                path.clone(),
                VoiceContext::default,
                |_| unreachable!(),
                || None,
            ))
        };
        let runtime = new_runtime();
        let mut settings = runtime.snapshot().settings;
        assert_eq!(
            settings.translation_provider,
            VoiceTranslationProvider::Google
        );
        settings.translation_provider = VoiceTranslationProvider::Baidu;
        let credentials = VoiceBaiduCredentials {
            app_id: "100200300".into(),
            secret: "synthetic-test-secret".into(),
        };
        runtime.save(settings, Some(credentials)).unwrap();
        let persisted = std::fs::read_to_string(&path).unwrap();
        assert!(persisted.contains("enc1:"));
        assert!(!persisted.contains("synthetic-test-secret"));
        assert!(!persisted.contains("100200300"));

        let reopened = new_runtime();
        let snapshot = reopened.snapshot();
        assert!(snapshot.baidu_configured);
        assert_eq!(
            snapshot.settings.translation_provider,
            VoiceTranslationProvider::Baidu
        );
        assert!(!serde_json::to_string(&snapshot)
            .unwrap()
            .contains("100200300"));
        let mut settings = snapshot.settings;
        settings.translation_provider = VoiceTranslationProvider::Google;
        reopened.save(settings, None).unwrap();
        assert!(new_runtime().snapshot().baidu_configured);
    }

    #[test]
    fn confirmed_phrases_send_automatically_and_pause_cancels_waiting_messages() {
        // Enter without polling so no real audio or network tasks start.
        let executor = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _guard = executor.enter();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("voice.json");
        std::fs::write(&path, r#"{"settings":{"autoSend":false}}"#).unwrap();
        let sent = Arc::new(AtomicU32::new(0));
        let counter = sent.clone();
        let runtime = Arc::new(VoiceChatbox::new(
            path,
            VoiceContext::default,
            move |text| {
                assert_eq!(text, "こんにちは");
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(ChatboxSendOutcome::Sent { text: text.into() })
            },
            || None,
        ));
        runtime
            .start_listening(VoiceListeningMode::Translation)
            .unwrap();
        let session = runtime.lock().id;
        let mut settings = runtime.snapshot().settings;
        settings.target_language = "ja".into();
        runtime.save(settings.clone(), None).unwrap();
        assert_eq!(runtime.target_language(session).as_deref(), Some("ja"));
        runtime.set_partial(session, Some("Hel".into()));
        assert!(runtime.snapshot().preview.is_none());
        let preview = runtime.begin_preview(session, "Hello".into()).unwrap();
        let preview = runtime
            .finish_preview(session, preview, Ok(Some("こんにちは".into())))
            .unwrap();
        assert_eq!(sent.load(Ordering::Relaxed), 0);
        assert_eq!(
            runtime.send_queued(session, preview, &VoiceContext::default()),
            5
        );
        assert!(runtime.snapshot().preview.unwrap().sent);

        settings.device_id = Some("mock-device".into());
        runtime.save(settings, None).unwrap();
        assert!(runtime.snapshot().listening);
        assert_ne!(runtime.lock().id, session);
        assert_eq!(runtime.lock().mode, Some(VoiceListeningMode::Translation));
        let restarted = runtime.lock().id;
        runtime
            .start_listening(VoiceListeningMode::Transcription)
            .unwrap();
        assert_ne!(runtime.lock().id, restarted);
        assert!(runtime.snapshot().preview.is_none());
        let current = runtime.lock().id;
        let waiting = runtime
            .begin_preview(current, "Another phrase".into())
            .unwrap();
        let waiting = runtime.finish_preview(current, waiting, Ok(None)).unwrap();
        runtime.stop_listening();
        assert!(!runtime.snapshot().listening);
        assert_eq!(
            runtime.send_queued(current, waiting, &VoiceContext::default()),
            0
        );
        assert_eq!(sent.load(Ordering::Relaxed), 1);
    }
}
