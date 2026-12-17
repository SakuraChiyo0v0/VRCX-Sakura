mod microsoft;

use std::{fmt::Write as _, time::Duration};

use futures_util::future::join_all;
use md5::{Digest, Md5};
use serde::{de::DeserializeOwned, Deserialize};
use tokio::time::{sleep_until, timeout_at, Instant};
use vrcx_0_outbound_adapters::open_device_secret;

use super::{
    VoiceBaiduCredentials, VoiceIssue, VoiceLanguage, VoiceSettings, VoiceTranslation,
    VoiceTranslationProvider, MAX_TARGETS, TARGET_LANGUAGES,
};

const BAIDU_ENDPOINT: &str = "https://fanyi-api.baidu.com/api/trans/vip/translate";

pub(super) struct Translator {
    client: reqwest::Client,
    provider: VoiceTranslationProvider,
    source: VoiceLanguage,
    baidu_credentials: Option<String>,
    next_baidu_start: Instant,
}

impl Translator {
    pub(super) fn new(
        client: reqwest::Client,
        settings: &VoiceSettings,
        baidu_credentials: Option<String>,
    ) -> Self {
        Self {
            client,
            provider: settings.translation_provider,
            source: settings.source_language,
            baidu_credentials,
            next_baidu_start: Instant::now(),
        }
    }

    pub(super) async fn translate(
        &mut self,
        text: &str,
        targets: Vec<String>,
        expires: Instant,
    ) -> Vec<VoiceTranslation> {
        // Leave time to queue and dispatch the successful languages even if another times out.
        let deadline = expires - Duration::from_millis(250);
        let text = text.trim();
        if text.is_empty()
            || text.chars().count() > 4000
            || targets.is_empty()
            || targets.len() > MAX_TARGETS
            || targets
                .iter()
                .any(|target| !TARGET_LANGUAGES.contains(&target.as_str()))
        {
            return failures(targets, VoiceIssue::InvalidSettings);
        }
        if deadline <= Instant::now() {
            return failures(targets, VoiceIssue::Timeout);
        }
        match self.provider {
            VoiceTranslationProvider::Microsoft => {
                let request = microsoft::translate(&self.client, text, self.source, &targets);
                match timeout_at(deadline, request).await {
                    Ok(Ok(results)) => results,
                    Ok(Err(issue)) => failures(targets, issue),
                    Err(_) => failures(targets, VoiceIssue::Timeout),
                }
            }
            VoiceTranslationProvider::Google => {
                join_all(targets.into_iter().map(|target| async {
                    let result =
                        timeout_at(deadline, google_translate(&self.client, text, &target))
                            .await
                            .unwrap_or(Err(VoiceIssue::Timeout));
                    translation_result(target, result)
                }))
                .await
            }
            VoiceTranslationProvider::Baidu => {
                if text.len() > 6000 {
                    return failures(targets, VoiceIssue::InvalidSettings);
                }
                let Some(credentials) = self
                    .baidu_credentials
                    .as_deref()
                    .and_then(open_device_secret)
                    .and_then(|secret| serde_json::from_str(&secret).ok())
                else {
                    return failures(targets, VoiceIssue::BaiduCredentialsRequired);
                };
                let mut results = Vec::with_capacity(targets.len());
                let mut rejected = None;
                for target in targets {
                    // The standard Baidu plan permits one request per second, across phrases.
                    let result = if let Some(issue) = rejected {
                        Err(issue)
                    } else if self.next_baidu_start.max(Instant::now()) >= deadline {
                        Err(VoiceIssue::Timeout)
                    } else {
                        sleep_until(self.next_baidu_start).await;
                        self.next_baidu_start = Instant::now() + Duration::from_secs(1);
                        timeout_at(
                            deadline,
                            baidu_translate(&self.client, text, &target, &credentials),
                        )
                        .await
                        .unwrap_or(Err(VoiceIssue::Timeout))
                    };
                    if let Err(
                        issue @ (VoiceIssue::InvalidBaiduCredentials | VoiceIssue::RateLimited),
                    ) = &result
                    {
                        rejected = Some(*issue);
                    }
                    results.push(translation_result(target, result));
                }
                results
            }
        }
    }
}

fn failures(targets: Vec<String>, issue: VoiceIssue) -> Vec<VoiceTranslation> {
    targets
        .into_iter()
        .map(|language| VoiceTranslation::Failed { language, issue })
        .collect()
}

fn translation_result(language: String, result: Result<String, VoiceIssue>) -> VoiceTranslation {
    match result {
        Ok(text) if !text.trim().is_empty() => VoiceTranslation::Translated { language, text },
        Ok(_) => VoiceTranslation::Failed {
            language,
            issue: VoiceIssue::InvalidResponse,
        },
        Err(issue) => VoiceTranslation::Failed { language, issue },
    }
}

async fn request_json<T: DeserializeOwned>(
    request: reqwest::RequestBuilder,
) -> Result<T, VoiceIssue> {
    let response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            VoiceIssue::Timeout
        } else {
            VoiceIssue::NetworkUnavailable
        }
    })?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(VoiceIssue::RateLimited);
    }
    if !response.status().is_success() {
        tracing::warn!(status = %response.status(), "voice translation request was rejected");
        return Err(VoiceIssue::ServiceRejected);
    }
    response.json().await.map_err(|error| {
        if error.is_timeout() {
            VoiceIssue::Timeout
        } else {
            VoiceIssue::InvalidResponse
        }
    })
}

#[derive(Deserialize)]
struct GoogleResponse {
    sentences: Vec<GoogleSentence>,
}

#[derive(Deserialize)]
struct GoogleSentence {
    trans: String,
}

async fn google_translate(
    client: &reqwest::Client,
    text: &str,
    target: &str,
) -> Result<String, VoiceIssue> {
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
    let result: GoogleResponse = request_json(client.get(url)).await?;
    Ok(result
        .sentences
        .into_iter()
        .map(|sentence| sentence.trans)
        .collect())
}

fn baidu_language(language: &str) -> &str {
    match language {
        "es" => "spa",
        "fr" => "fra",
        "ja" => "jp",
        "ko" => "kor",
        "zh-CN" => "zh",
        "zh-TW" => "cht",
        _ => language,
    }
}

fn baidu_form(text: &str, target: &str, salt: &str, credentials: &VoiceBaiduCredentials) -> String {
    let mut digest = Md5::new();
    for component in [&credentials.app_id, text, salt, &credentials.secret] {
        digest.update(component.as_bytes());
    }
    let mut signature = String::with_capacity(32);
    for byte in digest.finalize() {
        let _ = write!(signature, "{byte:02x}");
    }
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("q", text),
            ("from", "auto"),
            ("to", baidu_language(target)),
            ("appid", &credentials.app_id),
            ("salt", salt),
            ("sign", &signature),
        ])
        .finish()
}

#[derive(Deserialize)]
struct BaiduResponse {
    error_code: Option<String>,
    #[serde(default)]
    trans_result: Vec<BaiduSegment>,
}

#[derive(Deserialize)]
struct BaiduSegment {
    dst: String,
}

impl BaiduResponse {
    fn translated_text(self) -> Result<String, VoiceIssue> {
        if let Some(code) = self.error_code.as_deref() {
            return Err(match code {
                "52001" => VoiceIssue::Timeout,
                "52003" | "54001" | "58000" | "58002" | "90107" => {
                    VoiceIssue::InvalidBaiduCredentials
                }
                "54003" | "54005" => VoiceIssue::RateLimited,
                _ => VoiceIssue::ServiceRejected,
            });
        }
        let translated = self
            .trans_result
            .into_iter()
            .map(|segment| segment.dst)
            .collect::<Vec<_>>()
            .join("\n");
        if translated.trim().is_empty() {
            return Err(VoiceIssue::InvalidResponse);
        }
        Ok(translated)
    }
}

async fn baidu_translate(
    client: &reqwest::Client,
    text: &str,
    target: &str,
    credentials: &VoiceBaiduCredentials,
) -> Result<String, VoiceIssue> {
    let salt = uuid::Uuid::new_v4().as_fields().0.to_string();
    let request = client
        .post(BAIDU_ENDPOINT)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(baidu_form(text, target, &salt, credentials));
    request_json::<BaiduResponse>(request)
        .await?
        .translated_text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn missing_baidu_keys_and_expired_phrases_do_not_wait_or_start_requests() {
        let settings = VoiceSettings {
            translation_provider: VoiceTranslationProvider::Baidu,
            additional_target_languages: vec!["ko".into(), "ja".into(), "fr".into()],
            ..Default::default()
        };
        let mut translator = Translator::new(reqwest::Client::new(), &settings, None);
        let start = translator.next_baidu_start;
        let items = translator
            .translate(
                "example",
                settings.normalized_targets(),
                start + Duration::from_secs(12),
            )
            .await;
        assert_eq!(items.len(), 4);
        assert!(items.iter().all(|item| matches!(
            item,
            VoiceTranslation::Failed {
                issue: VoiceIssue::BaiduCredentialsRequired,
                ..
            }
        )));
        assert_eq!(translator.next_baidu_start, start);
        let items = translator
            .translate("example", settings.normalized_targets(), start)
            .await;
        assert!(items.iter().all(|item| matches!(
            item,
            VoiceTranslation::Failed {
                issue: VoiceIssue::Timeout,
                ..
            }
        )));
        assert_eq!(translator.next_baidu_start, start);
    }

    #[test]
    fn baidu_form_matches_the_documented_signature_and_language_codes() {
        let credentials = VoiceBaiduCredentials {
            app_id: "2015063000000001".into(),
            secret: "12345678".into(),
        };
        let form = baidu_form("apple", "zh-CN", "1435660288", &credentials);
        assert_eq!(
            form,
            "q=apple&from=auto&to=zh&appid=2015063000000001&salt=1435660288&sign=f89f9594663708c1605f3d736d01d2d4"
        );
        let form = baidu_form("こんにちは你好+ Bye", "zh-TW", "1234", &credentials);
        let decoded: std::collections::HashMap<_, _> =
            url::form_urlencoded::parse(form.as_bytes()).collect();
        assert_eq!(decoded["q"], "こんにちは你好+ Bye");
        assert_eq!(decoded["to"], "cht");
    }

    #[test]
    fn baidu_responses_keep_multiline_text_and_report_credentials_errors() {
        let response: BaiduResponse =
            serde_json::from_str(r#"{"trans_result":[{"dst":"Hello"},{"dst":"World"}]}"#).unwrap();
        assert_eq!(response.translated_text().unwrap(), "Hello\nWorld");
        let response: BaiduResponse =
            serde_json::from_str(r#"{"error_code":"52003","error_msg":"UNAUTHORIZED USER"}"#)
                .unwrap();
        assert_eq!(
            response.translated_text(),
            Err(VoiceIssue::InvalidBaiduCredentials)
        );
    }
}
