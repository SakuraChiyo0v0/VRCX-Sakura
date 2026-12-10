use std::process::Stdio;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc as async_mpsc;

use super::{audio, VoiceChatbox, VoiceIssue, VoiceLanguage, VoicePhase, VoiceSettings};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(12);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Deserialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
enum BridgeEvent {
    Connecting,
    Disconnected,
    Capture,
    Ready,
    Partial(String),
    Final(String),
    Error,
}

pub(super) async fn listen(
    runtime: &Arc<VoiceChatbox>,
    id: u32,
    settings: VoiceSettings,
    end: mpsc::Receiver<()>,
) -> Result<(), VoiceIssue> {
    let language = match settings.source_language {
        VoiceLanguage::Chinese => "zh-CN",
        VoiceLanguage::Japanese => "ja-JP",
        VoiceLanguage::English => "en-US",
        VoiceLanguage::Auto => return Err(VoiceIssue::InvalidSettings),
    };
    let path = std::env::current_exe()
        .map_err(|_| VoiceIssue::ServiceUnavailable)?
        .with_file_name("voice")
        .join("kikitan-voice.exe");
    let mut child = Command::new(path)
        .arg(language)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| VoiceIssue::ServiceUnavailable)?;
    let mut stdin = child.stdin.take().ok_or(VoiceIssue::ServiceUnavailable)?;
    let stdout = child.stdout.take().ok_or(VoiceIssue::ServiceUnavailable)?;
    let mut messages = BufReader::new(stdout).lines();
    let (audio_out, mut audio_in) = async_mpsc::channel(64);
    let mut capture = Some((settings.device_id, end, audio_out));
    let deadline = tokio::time::sleep(CONNECTION_TIMEOUT);
    tokio::pin!(deadline);
    let mut connected = false;
    let context = (runtime.context)();
    let mut utterance_started = None;

    loop {
        tokio::select! {
            _ = &mut deadline, if !connected => return Err(VoiceIssue::Timeout),
            audio = audio_in.recv() => {
                let data: Vec<u8> = audio.ok_or(VoiceIssue::DeviceUnavailable)??;
                if (runtime.context)() != context {
                    return Err(VoiceIssue::ContextChanged);
                }
                tokio::time::timeout(WRITE_TIMEOUT, stdin.write_all(&data))
                    .await
                    .map_err(|_| VoiceIssue::Timeout)?
                    .map_err(|_| VoiceIssue::ServiceUnavailable)?;
            }
            message = messages.next_line() => {
                let line = message.map_err(|_| VoiceIssue::ServiceUnavailable)?
                    .ok_or(VoiceIssue::ServiceUnavailable)?;
                let event: BridgeEvent = serde_json::from_str(&line).map_err(|_| VoiceIssue::InvalidResponse)?;
                match event {
                    BridgeEvent::Capture => {
                        if let Some((device, end, output)) = capture.take() {
                            std::thread::Builder::new()
                                .name("sakura-kikitan-input".into())
                                .spawn(move || audio::native::record_stream(device, end, output))
                                .map_err(|_| VoiceIssue::DeviceUnavailable)?;
                        }
                    }
                    BridgeEvent::Ready => {
                        connected = true;
                        if !runtime.set_phase(id, VoicePhase::Listening) {
                            return Ok(());
                        }
                    }
                    BridgeEvent::Disconnected | BridgeEvent::Connecting => {
                        if connected {
                            deadline.as_mut().reset(tokio::time::Instant::now() + CONNECTION_TIMEOUT);
                            connected = false;
                        }
                        runtime.set_partial(id, None);
                        utterance_started = None;
                        if !runtime.set_phase(id, VoicePhase::Connecting) {
                            return Ok(());
                        }
                    }
                    BridgeEvent::Error => return Err(VoiceIssue::ServiceUnavailable),
                    BridgeEvent::Partial(text) => {
                        utterance_started.get_or_insert_with(Instant::now);
                        runtime.set_partial(id, Some(text));
                    }
                    BridgeEvent::Final(transcript) => {
                        runtime.finish(
                            id, context.clone(), transcript, Ok(None), settings.auto_send,
                            utterance_started.take().unwrap_or_else(Instant::now),
                        );
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct GoogleResponse {
    sentences: Vec<GoogleSentence>,
}

#[derive(Deserialize)]
struct GoogleSentence {
    trans: String,
}

pub(super) async fn google_translate(
    client: &reqwest::Client,
    text: &str,
    target: &str,
) -> Result<String, VoiceIssue> {
    let text = text.trim();
    if text.is_empty()
        || text.chars().count() > 4000
        || !matches!(
            target,
            "cs" | "de" | "en" | "es" | "fr" | "ja" | "ko" | "pt" | "ru" | "zh-CN" | "zh-TW"
        )
    {
        return Err(VoiceIssue::InvalidSettings);
    }
    let mut url = reqwest::Url::parse("https://translate.googleapis.com/translate_a/single")
        .map_err(|_| VoiceIssue::InvalidSettings)?;
    url.query_pairs_mut().extend_pairs([
        ("client", "gtx"),
        ("sl", "auto"),
        ("tl", target),
        ("dt", "t"),
        ("dj", "1"),
        ("q", text),
    ]);
    let response = client.get(url).send().await.map_err(|error| {
        if error.is_timeout() {
            VoiceIssue::Timeout
        } else {
            VoiceIssue::NetworkUnavailable
        }
    })?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(VoiceIssue::RateLimited);
    }
    let result: GoogleResponse = response
        .error_for_status()
        .map_err(|_| VoiceIssue::ServiceRejected)?
        .json()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                VoiceIssue::Timeout
            } else {
                VoiceIssue::InvalidResponse
            }
        })?;
    let translated = result
        .sentences
        .into_iter()
        .map(|sentence| sentence.trans)
        .collect::<String>();
    if translated.trim().is_empty() {
        return Err(VoiceIssue::InvalidResponse);
    }
    Ok(translated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_partial_and_final_events_from_the_same_bridge_format() {
        assert!(matches!(
            serde_json::from_str::<BridgeEvent>(r#"{"kind":"partial","text":"hello"}"#).unwrap(),
            BridgeEvent::Partial(text) if text == "hello"
        ));
        assert!(matches!(
            serde_json::from_str::<BridgeEvent>(r#"{"kind":"final","text":"hello!"}"#).unwrap(),
            BridgeEvent::Final(text) if text == "hello!"
        ));
        assert!(matches!(
            serde_json::from_str::<BridgeEvent>(r#"{"kind":"ready","text":null}"#).unwrap(),
            BridgeEvent::Ready
        ));
    }
}
