#[cfg(all(windows, feature = "voice-chatbox"))]
mod audio;
#[cfg(all(windows, feature = "voice-chatbox"))]
mod kikitan;

use std::{
    io::Write,
    path::PathBuf,
    sync::{mpsc, Mutex, MutexGuard},
};

#[cfg(all(windows, feature = "voice-chatbox"))]
use std::{sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use specta::Type;
use vrcx_0_application_game::chatbox::{ChatboxPauseReason, ChatboxSendOutcome};
#[cfg(all(windows, feature = "voice-chatbox"))]
use vrcx_0_osc::fit_chatbox_text;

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

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceSettings {
    pub device_id: Option<String>,
    pub source_language: VoiceLanguage,
    pub target_language: String,
    pub auto_send: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            device_id: None,
            source_language: VoiceLanguage::system_default(),
            target_language: "en".into(),
            auto_send: false,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct StoredSettings {
    settings: VoiceSettings,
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

#[derive(Clone, Copy, Debug, Deserialize, Type)]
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
    pub phase: VoicePhase,
    pub settings: VoiceSettings,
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
    network_proxy: Box<dyn Fn() -> Option<String> + Send + Sync>,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    context: Box<dyn Fn() -> VoiceContext + Send + Sync>,
    send_to_chatbox: Box<SendToChatbox>,
    inner: Mutex<State>,
}

#[derive(Default)]
struct State {
    settings: VoiceSettings,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    closed: bool,
    issue: Option<VoiceIssue>,
    phase: VoicePhase,
    id: u32,
    listening: bool,
    #[cfg(all(windows, feature = "voice-chatbox"))]
    preview_id: u32,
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
        let _ = (context, network_proxy);
        let (settings, load_failed) = match std::fs::read(&path) {
            Ok(data) => match serde_json::from_slice::<StoredSettings>(&data) {
                Ok(stored) => (stored.settings, false),
                Err(_) => (VoiceSettings::default(), true),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (VoiceSettings::default(), false)
            }
            Err(_) => (VoiceSettings::default(), true),
        };
        let mut settings = settings;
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
            send_to_chatbox: Box::new(send_to_chatbox),
            inner: Mutex::new(State {
                settings,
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
            phase: state.phase,
            settings: state.settings.clone(),
            issue: state.issue,
            preview: state.preview.clone(),
            partial: state.partial.clone(),
        }
    }

    pub fn save(&self, settings: VoiceSettings) -> Result<(), VoiceIssue> {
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

        let mut state = self.lock();
        if state.listening {
            return Err(VoiceIssue::InvalidSettings);
        }
        let data = serde_json::to_vec(&StoredSettings {
            settings: settings.clone(),
        })
        .map_err(|_| VoiceIssue::Storage)?;
        let folder = self.path.parent().ok_or(VoiceIssue::Storage)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| VoiceIssue::Storage)?;
        temp.write_all(&data)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| VoiceIssue::Storage)?;
        temp.persist(&self.path).map_err(|_| VoiceIssue::Storage)?;
        state.settings = settings;
        state.issue = None;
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

    pub fn send_preview(&self, number: u32) -> Result<(), VoiceIssue> {
        let mut state = self.lock();
        let preview = state
            .preview
            .as_mut()
            .filter(|preview| preview.id == number)
            .ok_or(VoiceIssue::ContextChanged)?;
        self.send(preview)
    }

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
        if state.listening {
            return Ok(());
        }
        if self.load_failed {
            return Err(VoiceIssue::Storage);
        }

        let settings = state.settings.clone();
        state.cancel();
        state.preview = None;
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
        Ok(())
    }

    fn google_client(&self) -> Result<reqwest::Client, VoiceIssue> {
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

    fn finish_preview(
        &self,
        id: u32,
        mut preview: VoicePreview,
        translation: Result<Option<String>, VoiceIssue>,
        auto_send: bool,
        context: &VoiceContext,
    ) -> Option<usize> {
        let mut state = self.lock();
        if state.id != id {
            return None;
        }
        let issue = match translation {
            Ok(translation) => {
                preview.translation = translation;
                let text = fit_chatbox_text(
                    preview
                        .translation
                        .as_deref()
                        .unwrap_or(&preview.transcript),
                );
                preview.send_text = (!text.is_empty()).then_some(text);
                if auto_send && (self.context)() == *context {
                    self.send(&mut preview).err()
                } else {
                    None
                }
            }
            Err(issue) => {
                tracing::warn!(?issue, "voice translation failed");
                Some(VoiceIssue::TranslationFailed)
            }
        };
        let sent_chars = if preview.sent {
            preview
                .send_text
                .as_deref()
                .map(str::chars)
                .map(Iterator::count)
        } else {
            None
        };
        state.preview = Some(preview);
        state.issue = issue;
        if state.phase == VoicePhase::Translating {
            state.phase = VoicePhase::Listening;
        }
        sent_chars
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_confirmed_preview_can_be_sent_after_stopping_and_is_sent_only_once() {
        let sent = AtomicU32::new(0);
        let counter = std::sync::Arc::new(sent);
        let captured = counter.clone();
        let runtime = VoiceChatbox::new(
            tempfile::tempdir().unwrap().path().join("settings.json"),
            VoiceContext::default,
            move |text| {
                assert_eq!(text, "Take a look at this.");
                captured.fetch_add(1, Ordering::Relaxed);
                Ok(ChatboxSendOutcome::Sent { text: text.into() })
            },
            || None,
        );
        {
            let mut state = runtime.lock();
            state.listening = true;
            state.preview = Some(VoicePreview {
                id: 7,
                transcript: "来看看这个".into(),
                translation: Some("Take a look at this.".into()),
                send_text: Some("Take a look at this.".into()),
                sent: false,
            });
        }
        runtime.stop_listening();
        assert_eq!(runtime.send_preview(8), Err(VoiceIssue::ContextChanged));
        assert_eq!(runtime.send_preview(7), Ok(()));
        assert_eq!(runtime.send_preview(7), Ok(()));
        assert_eq!(counter.load(Ordering::Relaxed), 1);
    }
}
