// The wire format follows Kikitan Translator 2.0.2 (MIT).
use std::fmt::Write as _;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, http, Message};
use tokio_tungstenite::{client_async_tls, MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

use super::{
    audio, translation, VoiceChatbox, VoiceContext, VoiceIssue, VoiceLanguage, VoiceListeningMode,
    VoicePhase, VoicePreview, VoiceSettings,
};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(12);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const UTTERANCE_QUEUE_CAPACITY: usize = 8;
const CAPTION_QUEUE_CAPACITY: usize = 4;
const CAPTION_MAX_AGE: Duration = Duration::from_secs(12);
const CAPTION_MIN_INTERVAL: Duration = Duration::from_secs(3);
const STREAMS_PER_CONNECTION: u8 = 19;
const SAMPLE_RATE: u32 = 16_000;
const BYTES_PER_SECOND: u32 = SAMPLE_RATE * 2;
const WINDOWS_UNIX_EPOCH_DIFF: i64 = 11_644_473_600;
const FILETIME_TICKS_PER_SECOND: i64 = 10_000_000;
const STREAM_ENDPOINT: &str =
    "wss://speech.platform.bing.com/speech/recognition/edge/interactive/v1";

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type AudioReceiver = broadcast::Receiver<Result<Vec<u8>, VoiceIssue>>;

// Use bounded rings with one receiver. If it falls behind, resume at the oldest
// retained entry instead of terminating capture or letting stale speech pile up.
async fn next_caption<T: Clone>(
    receiver: &mut broadcast::Receiver<T>,
    runtime: &VoiceChatbox,
    id: u32,
) -> Option<T> {
    loop {
        match receiver.recv().await {
            Ok(item) => return Some(item),
            Err(RecvError::Lagged(count)) => runtime.note_skipped(id, count, 0),
            Err(RecvError::Closed) => return None,
        }
    }
}

async fn next_audio(
    audio: &mut AudioReceiver,
    runtime: &VoiceChatbox,
    id: u32,
) -> Result<Vec<u8>, VoiceIssue> {
    loop {
        match audio.recv().await {
            Ok(frame) => return frame,
            Err(RecvError::Lagged(count)) => runtime.note_skipped(id, 0, count),
            Err(RecvError::Closed) => return Err(VoiceIssue::DeviceUnavailable),
        }
    }
}

struct Turn {
    id: String,
    number: u8,
    service_tag: Option<String>,
}

impl Turn {
    fn new(number: u8) -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            number,
            service_tag: None,
        }
    }

    fn frame(&self, pcm: &[u8], header: bool) -> Message {
        let content = if header {
            "\r\nContent-Type:audio/x-wav"
        } else {
            ""
        };
        let headers = format!(
            "X-Timestamp:{}\r\nPath:audio\r\nX-RequestId:{}{content}\r\nX-StreamId:{}",
            timestamp(),
            self.id,
            self.number
        );
        let header_length = (headers.len() as u16).to_be_bytes();
        let mut frame = Vec::with_capacity(2 + headers.len() + pcm.len());
        frame.extend_from_slice(&header_length);
        frame.extend_from_slice(headers.as_bytes());
        frame.extend_from_slice(pcm);
        Message::Binary(frame.into())
    }
}

fn timestamp() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn client_signature(client: &str, unix_seconds: i64) -> String {
    let seconds = (unix_seconds + WINDOWS_UNIX_EPOCH_DIFF).div_euclid(30) * 30;
    let mut digest = Sha256::new();
    digest.update((seconds * FILETIME_TICKS_PER_SECOND).to_string().as_bytes());
    digest.update(client.as_bytes());
    let mut signature = String::with_capacity(64);
    for byte in digest.finalize() {
        let _ = write!(signature, "{byte:02X}");
    }
    signature
}

fn request(language: &str, client: &str, version: &str) -> Result<http::Request<()>, VoiceIssue> {
    let mut url = url::Url::parse(STREAM_ENDPOINT).map_err(|_| VoiceIssue::InvalidSettings)?;
    let signature = client_signature(client, Utc::now().timestamp());
    url.query_pairs_mut().extend_pairs([
        ("TrustedClientToken", client),
        ("Sec-MS-GEC", &signature),
        ("Sec-MS-GEC-Version", version),
        ("language", language),
        ("profanity", "raw"),
    ]);

    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| VoiceIssue::InvalidSettings)?;
    let connection_id = Uuid::new_v4().simple().to_string();
    let id =
        http::HeaderValue::from_str(&connection_id).map_err(|_| VoiceIssue::InvalidSettings)?;
    request.headers_mut().insert("x-connectionid", id);
    Ok(request)
}

fn wav_header() -> Vec<u8> {
    let mut wav = Vec::with_capacity(44);
    wav.extend(b"RIFF");
    wav.extend(0_u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(SAMPLE_RATE.to_le_bytes());
    wav.extend(BYTES_PER_SECOND.to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(0_u32.to_le_bytes());
    wav
}

fn text_message(
    path: &str,
    payload: serde_json::Value,
    request_id: Option<&str>,
    content_type: bool,
) -> Message {
    let mut headers = format!("X-Timestamp:{}\r\nPath:{path}", timestamp());
    if let Some(request_id) = request_id {
        let _ = write!(headers, "\r\nX-RequestId:{request_id}");
    }
    if content_type {
        headers.push_str("\r\nContent-Type:application/json");
    }
    Message::Text(format!("{headers}\r\n\r\n{payload}").into())
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    TurnStart(Option<String>),
    TurnEnd,
    Partial(String),
    Final(String),
    Other,
}

#[derive(Deserialize)]
struct ServerEvent {
    #[serde(rename = "Text")]
    text: Option<String>,
    #[serde(rename = "DisplayText")]
    display_text: Option<String>,
    #[serde(default)]
    context: ServerContext,
}

#[derive(Default, Deserialize)]
struct ServerContext {
    #[serde(rename = "serviceTag")]
    service_tag: Option<String>,
}

fn parse_event(message: &str) -> Result<Event, VoiceIssue> {
    let (headers, body) = message
        .split_once("\r\n\r\n")
        .or_else(|| message.split_once("\n\n"))
        .unwrap_or((message, ""));
    let path = headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("path").then_some(value.trim())
    });
    match path {
        Some("turn.end") => Ok(Event::TurnEnd),
        Some("turn.start") if body.trim().is_empty() => Ok(Event::TurnStart(None)),
        Some(path @ ("turn.start" | "speech.hypothesis" | "speech.phrase")) => {
            let event: ServerEvent =
                serde_json::from_str(body).map_err(|_| VoiceIssue::InvalidResponse)?;
            let event = match path {
                "turn.start" => Event::TurnStart(event.context.service_tag),
                "speech.hypothesis" => event.text.map(Event::Partial).unwrap_or(Event::Other),
                _ => event.display_text.map(Event::Final).unwrap_or(Event::Other),
            };
            Ok(event)
        }
        _ => Ok(Event::Other),
    }
}

async fn send<S>(socket: &mut WebSocketStream<S>, message: Message) -> Result<(), VoiceIssue>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    tokio::time::timeout(WRITE_TIMEOUT, socket.send(message))
        .await
        .map_err(|_| VoiceIssue::Timeout)?
        .map_err(|_| VoiceIssue::NetworkUnavailable)
}

async fn start_turn<S>(
    socket: &mut WebSocketStream<S>,
    turn: &Turn,
    continuation: Option<(&str, u64)>,
) -> Result<(), VoiceIssue>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut context = json!({"audio": {"streams": {"1": null}}});
    if let Some((tag, bytes_sent)) = continuation {
        let offset = (bytes_sent / u64::from(BYTES_PER_SECOND))
            .saturating_mul(FILETIME_TICKS_PER_SECOND as u64);
        context["continuation"] = json!({
            "audio": {"streams": {"1": {"offset": offset.to_string()}}},
            "previousServiceTag": tag,
        });
    }
    send(
        socket,
        text_message(
            "speech.context",
            context,
            Some(&turn.id),
            continuation.is_some(),
        ),
    )
    .await?;
    send(socket, turn.frame(&wav_header(), true)).await
}

async fn connect(language: &str, proxy: Option<&str>) -> Result<(Socket, Turn), VoiceIssue> {
    let client = option_env!("SAKURA_KIKITAN_CLIENT").ok_or(VoiceIssue::Unsupported)?;
    let version = option_env!("SAKURA_KIKITAN_CLIENT_VERSION").ok_or(VoiceIssue::Unsupported)?;
    let handshake = request(language, client, version)?;
    let mut socket = tokio::time::timeout(CONNECTION_TIMEOUT, async {
        let stream =
            vrcx_0_outbound_adapters::ProxyConnectivityAdapter::connect_speech_stream(proxy)
                .await
                .map_err(|_| VoiceIssue::NetworkUnavailable)?;
        client_async_tls(handshake, stream)
            .await
            .map(|(socket, _)| socket)
            .map_err(|error| match error {
                tungstenite::Error::Http(response) if response.status() == 429 => {
                    VoiceIssue::RateLimited
                }
                tungstenite::Error::Http(response) if response.status().is_server_error() => {
                    VoiceIssue::ServiceUnavailable
                }
                tungstenite::Error::Http(_) => VoiceIssue::ServiceRejected,
                _ => VoiceIssue::NetworkUnavailable,
            })
    })
    .await
    .map_err(|_| VoiceIssue::Timeout)??;
    let config = json!({"context": {
        "audio": {"source": {"bitspersample":"16", "channelcount":"1", "model":"",
            "samplerate": SAMPLE_RATE.to_string(), "type":"Stream"}},
        "os": {"name":"Client", "platform":"Windows", "version":"10"},
        "system": {"build":"Windows-x64", "name":"SpeechSDK", "version":"1.15.0"}
    }});
    send(
        &mut socket,
        text_message("speech.config", config, None, true),
    )
    .await?;
    let turn = Turn::new(1);
    start_turn(&mut socket, &turn, None).await?;
    Ok((socket, turn))
}

async fn reconnect(
    language: &str,
    proxy: Option<&str>,
    audio: &mut AudioReceiver,
) -> Result<(Socket, Turn), VoiceIssue> {
    let connection = connect(language, proxy);
    tokio::pin!(connection);
    loop {
        tokio::select! {
            result = &mut connection => return result,
            frame = audio.recv() => match frame {
                Ok(result) => { result?; }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return Err(VoiceIssue::DeviceUnavailable),
            }
        }
    }
}

#[derive(Clone)]
struct FinalSpeech {
    text: String,
    revision: u32,
    targets: Vec<String>,
    recognized_at: Instant,
}

pub(super) async fn listen(
    runtime: &Arc<VoiceChatbox>,
    id: u32,
    settings: VoiceSettings,
    mode: VoiceListeningMode,
    end: mpsc::Receiver<()>,
    context: VoiceContext,
) -> Result<(), VoiceIssue> {
    let (finished, utterances) = broadcast::channel(UTTERANCE_QUEUE_CAPACITY);
    let credentials = {
        let state = runtime.lock();
        if state.id != id {
            return Ok(());
        }
        state.baidu_credentials.clone()
    };
    let translator = match mode {
        VoiceListeningMode::Translation => Some(translation::Translator::new(
            runtime.translation_client()?,
            &settings,
            credentials,
        )),
        VoiceListeningMode::Transcription => None,
    };
    tokio::select! {
        result = stream(runtime, id, &settings, end, finished, &context) => result,
        result = relay(runtime, id, &context, utterances, translator) => result,
    }
}

async fn relay(
    runtime: &VoiceChatbox,
    id: u32,
    context: &VoiceContext,
    mut utterances: broadcast::Receiver<FinalSpeech>,
    mut translator: Option<translation::Translator>,
) -> Result<(), VoiceIssue> {
    let (output, mut outgoing) =
        broadcast::channel::<(VoicePreview, Instant)>(CAPTION_QUEUE_CAPACITY);
    let process = async {
        while let Some(utterance) = next_caption(&mut utterances, runtime, id).await {
            ensure_context(runtime, context)?;
            if utterance.recognized_at.elapsed() >= CAPTION_MAX_AGE {
                runtime.note_skipped(id, 1, 0);
                continue;
            }
            let Some(preview) = runtime.begin_preview(id, utterance.revision, utterance.text)
            else {
                continue;
            };
            let translations = if let Some(translator) = translator.as_mut() {
                translator
                    .translate(
                        &preview.transcript,
                        utterance.targets,
                        utterance.recognized_at + CAPTION_MAX_AGE,
                    )
                    .await
            } else {
                Vec::new()
            };
            ensure_context(runtime, context)?;
            let Some(preview) = runtime.finish_preview(id, preview, translations) else {
                continue;
            };
            if preview.send_text.is_some()
                && output.send((preview, utterance.recognized_at)).is_err()
            {
                return Ok(());
            }
        }
        Ok(())
    };
    let send_to_game = async {
        while let Some((preview, recognized_at)) = next_caption(&mut outgoing, runtime, id).await {
            ensure_context(runtime, context)?;
            if recognized_at.elapsed() >= CAPTION_MAX_AGE {
                runtime.note_skipped(id, 1, 0);
                continue;
            }
            let chars = runtime.send_queued(id, preview, context);
            if chars > 0 {
                tokio::time::sleep(caption_interval(chars)).await;
            }
        }
        Ok(())
    };
    tokio::select! {
        result = process => result,
        result = send_to_game => result,
    }
}

fn caption_interval(chars: usize) -> Duration {
    Duration::from_millis(chars as u64 * 30).max(CAPTION_MIN_INTERVAL)
}

fn ensure_context(runtime: &VoiceChatbox, expected: &VoiceContext) -> Result<(), VoiceIssue> {
    if (runtime.context)() != *expected {
        return Err(VoiceIssue::ContextChanged);
    }
    Ok(())
}

async fn stream(
    runtime: &Arc<VoiceChatbox>,
    id: u32,
    settings: &VoiceSettings,
    end: mpsc::Receiver<()>,
    finished: broadcast::Sender<FinalSpeech>,
    context: &VoiceContext,
) -> Result<(), VoiceIssue> {
    let language = match settings.source_language {
        VoiceLanguage::Chinese => "zh-CN",
        VoiceLanguage::Japanese => "ja-JP",
        VoiceLanguage::English => "en-US",
        VoiceLanguage::Auto => return Err(VoiceIssue::InvalidSettings),
    };
    let proxy = (runtime.network_proxy)();
    let (mut socket, mut turn) = connect(language, proxy.as_deref()).await?;
    ensure_context(runtime, context)?;
    let (audio_out, mut audio_in) = broadcast::channel(64);
    let device = settings.device_id.clone();
    std::thread::Builder::new()
        .name("sakura-kikitan-input".into())
        .spawn(move || audio::native::record_stream(device, end, audio_out))
        .map_err(|_| VoiceIssue::DeviceUnavailable)?;

    loop {
        let mut bytes_sent = 0_u64;
        let deadline = tokio::time::sleep(CONNECTION_TIMEOUT);
        tokio::pin!(deadline);
        let mut ready = false;
        let mut connected = false;
        loop {
            tokio::select! {
                _ = &mut deadline, if !ready => return Err(VoiceIssue::Timeout),
                audio = next_audio(&mut audio_in, runtime, id) => {
                    ensure_context(runtime, context)?;
                    let mut pcm = audio?;
                    if !runtime.filter_input(id, &mut pcm) {
                        return Ok(());
                    }
                    if send(&mut socket, turn.frame(&pcm, false)).await.is_err() {
                        break;
                    }
                    bytes_sent = bytes_sent.saturating_add(pcm.len() as u64);
                }
                incoming = socket.next() => {
                    ensure_context(runtime, context)?;
                    let event = match incoming {
                        Some(Ok(Message::Text(text))) => parse_event(&text)?,
                        None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                        _ => continue,
                    };
                    match event {
                        Event::TurnStart(tag) => {
                            turn.service_tag = tag;
                            ready = true;
                            connected = true;
                            if !runtime.set_phase(id, VoicePhase::Listening) {
                                return Ok(());
                            }
                        }
                        Event::TurnEnd => {
                            runtime.set_partial(id, None);
                            if turn.number >= STREAMS_PER_CONNECTION {
                                break;
                            }
                            let next = Turn::new(turn.number + 1);
                            let continuation = turn.service_tag.as_deref().map(|tag| (tag, bytes_sent));
                            if start_turn(&mut socket, &next, continuation).await.is_err() {
                                break;
                            }
                            turn = next;
                            ready = false;
                            deadline.as_mut().reset(tokio::time::Instant::now() + CONNECTION_TIMEOUT);
                        }
                        Event::Partial(text) => {
                            runtime.set_partial(id, Some(text.chars().take(4000).collect()));
                        }
                        Event::Final(text) => {
                            runtime.set_partial(id, None);
                            let text: String = text.trim().chars().take(4000).collect();
                            if !text.is_empty() {
                                let Some((revision, targets)) = runtime.caption_targets(id) else {
                                    return Ok(());
                                };
                                if finished.send(FinalSpeech { text, revision, targets, recognized_at: Instant::now() }).is_err() {
                                    return Ok(());
                                }
                            }
                        }
                        Event::Other => {}
                    }
                }
            }
        }

        runtime.set_partial(id, None);
        if !runtime.set_phase(id, VoicePhase::Reconnecting) {
            return Ok(());
        }
        // A server that closes immediately should report a fault instead of reconnecting forever.
        if !connected {
            return Err(VoiceIssue::ServiceUnavailable);
        }
        (socket, turn) = reconnect(language, proxy.as_deref(), &mut audio_in).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn relay_keeps_sending_after_both_queues_overflow_and_drops_expired_speech() {
        let (sent, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let runtime = VoiceChatbox::new(
            tempfile::tempdir().unwrap().path().join("voice.json"),
            VoiceContext::default,
            move |text| {
                sent.send(text.to_owned()).unwrap();
                Ok(super::super::ChatboxSendOutcome::Sent { text: text.into() })
            },
            || None,
        );
        {
            let mut state = runtime.lock();
            state.mode = Some(VoiceListeningMode::Transcription);
            state.phase = VoicePhase::Listening;
            state.listening = true;
        }
        let (finished, utterances) = broadcast::channel(UTTERANCE_QUEUE_CAPACITY);
        let speak = |index: usize, recognized_at| {
            assert!(finished
                .send(FinalSpeech {
                    text: index.to_string(),
                    revision: 0,
                    targets: Vec::new(),
                    recognized_at,
                })
                .is_ok());
        };
        // Force a backlog in the recognizer, then overflow the slower OSC sender.
        for n in 0..100 {
            speak(n, Instant::now());
        }
        let context = VoiceContext::default();
        let check = async {
            assert_eq!(messages.recv().await.as_deref(), Some("96"));
            speak(100, Instant::now() - CAPTION_MAX_AGE);
            for n in 101..=104 {
                speak(n, Instant::now());
            }
            assert_eq!(messages.recv().await.as_deref(), Some("101"));
            let snapshot = runtime.snapshot();
            assert!(snapshot.listening);
            assert_eq!(snapshot.phase, VoicePhase::Listening);
            assert_eq!(snapshot.skipped_captions, 92 + 4 + 1 + 3);
            assert_eq!(snapshot.preview.unwrap().transcript, "104");
            assert!(snapshot.issue.is_none());
        };
        tokio::select! {
            result = relay(&runtime, 0, &context, utterances, None) => panic!("relay ended: {result:?}"),
            result = tokio::time::timeout(Duration::from_secs(10), check) => result.unwrap(),
        }
    }

    #[tokio::test]
    async fn full_audio_and_caption_queues_keep_recent_entries_and_capture_running() {
        let runtime = VoiceChatbox::new(
            tempfile::tempdir().unwrap().path().join("voice.json"),
            VoiceContext::default,
            |_| unreachable!(),
            || None,
        );
        runtime.lock().listening = true;
        let (frames, mut audio) = broadcast::channel(64);
        let (raw, mut phrases) = broadcast::channel(8);
        let (ready, mut captions) = broadcast::channel(CAPTION_QUEUE_CAPACITY);
        for n in 0..100 {
            frames.send(Ok(vec![n])).unwrap();
            raw.send(n).unwrap();
            ready.send(n).unwrap();
        }
        assert_eq!(next_audio(&mut audio, &runtime, 0).await.unwrap(), [36]);
        assert_eq!(next_caption(&mut phrases, &runtime, 0).await, Some(92));
        assert_eq!(next_caption(&mut captions, &runtime, 0).await, Some(96));
        for n in 97..100 {
            assert_eq!(next_caption(&mut captions, &runtime, 0).await, Some(n));
        }
        ready.send(100).unwrap();
        assert_eq!(next_caption(&mut captions, &runtime, 0).await, Some(100));
        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.dropped_audio_frames, 36);
        assert_eq!(snapshot.skipped_captions, 92 + 96);
        assert!(snapshot.listening);
        assert!(snapshot.issue.is_none());
        frames.send(Err(VoiceIssue::MicPermission)).unwrap();
        drop(frames);
        for n in 37..100 {
            assert_eq!(next_audio(&mut audio, &runtime, 0).await.unwrap(), [n]);
        }
        assert_eq!(
            next_audio(&mut audio, &runtime, 0).await,
            Err(VoiceIssue::MicPermission)
        );
        assert_eq!(
            next_audio(&mut audio, &runtime, 0).await,
            Err(VoiceIssue::DeviceUnavailable)
        );
    }

    #[test]
    fn room_change_invalidates_the_stream_before_any_hypothesis_or_final() {
        let room = Arc::new(std::sync::Mutex::new(VoiceContext {
            running: true,
            location: Some(("room-a".into(), "1".into())),
            ..Default::default()
        }));
        let captured = room.lock().unwrap().clone();
        let current = room.clone();
        let runtime = VoiceChatbox::new(
            tempfile::tempdir().unwrap().path().join("voice.json"),
            move || current.lock().unwrap().clone(),
            |_| unreachable!(),
            || None,
        );
        assert_eq!(ensure_context(&runtime, &captured), Ok(()));
        room.lock().unwrap().location = Some(("room-b".into(), "2".into()));
        assert_eq!(
            ensure_context(&runtime, &captured),
            Err(VoiceIssue::ContextChanged)
        );
    }

    #[test]
    fn short_captions_keep_the_minimum_interval_and_long_ones_get_more_time() {
        assert_eq!(caption_interval(2), Duration::from_secs(3));
        assert_eq!(caption_interval(144), Duration::from_millis(4320));
    }

    #[test]
    fn speech_messages_keep_partial_and_final_results_distinct() {
        assert_eq!(
            parse_event("X-RequestId:123\r\nPath:speech.hypothesis\r\n\r\n{\"Text\":\"hello\"}")
                .unwrap(),
            Event::Partial("hello".into())
        );
        assert_eq!(
            parse_event("Path:speech.phrase\n\n{\"DisplayText\":\"hello!\"}").unwrap(),
            Event::Final("hello!".into())
        );
        assert_eq!(
            parse_event("Path:turn.start\r\n\r\n{\"context\":{\"serviceTag\":\"stream\"}}")
                .unwrap(),
            Event::TurnStart(Some("stream".into()))
        );
        assert_eq!(
            parse_event("Path:turn.end\r\n\r\n").unwrap(),
            Event::TurnEnd
        );
    }

    #[test]
    fn audio_frame_contains_the_stream_headers_and_unmodified_pcm() {
        let turn = Turn::new(3);
        let Message::Binary(frame) = turn.frame(&[1, 2, 3, 4], false) else {
            panic!("expected binary frame");
        };
        let header_end = 2 + usize::from(u16::from_be_bytes([frame[0], frame[1]]));
        let headers = std::str::from_utf8(&frame[2..header_end]).unwrap();
        assert!(headers.contains("Path:audio\r\n"));
        assert!(headers.ends_with("X-StreamId:3"));
        assert_eq!(&frame[header_end..], &[1, 2, 3, 4]);
        let wav = wav_header();
        assert_eq!(wav.len(), 44);
        assert_eq!(&wav[24..28], &16_000_u32.to_le_bytes());
        assert_eq!(&wav[40..44], &[0; 4]);
    }

    #[tokio::test]
    async fn sends_continuation_and_header_in_order_over_a_mock_socket() {
        use tokio_tungstenite::tungstenite::protocol::Role;
        let (left, right) = tokio::io::duplex(4096);
        let mut client = WebSocketStream::from_raw_socket(left, Role::Client, None).await;
        let mut server = WebSocketStream::from_raw_socket(right, Role::Server, None).await;
        let turn = Turn::new(2);
        start_turn(&mut client, &turn, Some(("mock-tag", 64_000)))
            .await
            .unwrap();
        let Message::Text(context) = server.next().await.unwrap().unwrap() else {
            panic!("expected the speech context before the audio header");
        };
        assert!(context.contains("Path:speech.context"));
        assert!(context.contains("Content-Type:application/json"));
        let (_, body) = context.split_once("\r\n\r\n").unwrap();
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["continuation"]["previousServiceTag"], "mock-tag");
        assert_eq!(
            body["continuation"]["audio"]["streams"]["1"]["offset"],
            "20000000"
        );
        assert!(body["audio"].get("continuation").is_none());
        let Message::Binary(header) = server.next().await.unwrap().unwrap() else {
            panic!("expected audio header");
        };
        assert!(header.ends_with(&wav_header()));
    }

    #[test]
    fn signature_uses_the_same_filetime_window_without_real_client_values() {
        assert_eq!(
            client_signature("fixture", 0),
            client_signature("fixture", 29)
        );
        assert_ne!(
            client_signature("fixture", 29),
            client_signature("fixture", 30)
        );
        let handshake = request("zh-CN", "fixture", "1-fixture").unwrap();
        assert_eq!(handshake.uri().host(), Some("speech.platform.bing.com"));
        assert!(handshake.uri().query().unwrap().contains("language=zh-CN"));
        assert!(handshake.headers().contains_key("x-connectionid"));
    }
}
