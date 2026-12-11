use std::fmt::Write as _;

use md5::{Digest, Md5};
use serde::Deserialize;
use vrcx_0_outbound_adapters::open_device_secret;

use super::{VoiceBaiduCredentials, VoiceIssue};

const BAIDU_ENDPOINT: &str = "https://fanyi-api.baidu.com/api/trans/vip/translate";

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

pub(super) async fn baidu_translate(
    client: &reqwest::Client,
    text: &str,
    target: &str,
    stored_credentials: Option<&str>,
) -> Result<String, VoiceIssue> {
    let text = text.trim();
    if text.is_empty() || text.len() > 6000 {
        return Err(VoiceIssue::InvalidSettings);
    }
    let credentials = stored_credentials
        .and_then(open_device_secret)
        .and_then(|secret| serde_json::from_str(&secret).ok())
        .ok_or(VoiceIssue::BaiduCredentialsRequired)?;
    let salt = uuid::Uuid::new_v4().as_fields().0.to_string();
    let response = client
        .post(BAIDU_ENDPOINT)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(baidu_form(text, target, &salt, &credentials))
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                VoiceIssue::Timeout
            } else {
                VoiceIssue::NetworkUnavailable
            }
        })?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(VoiceIssue::RateLimited);
    }
    response
        .error_for_status()
        .map_err(|_| VoiceIssue::ServiceRejected)?
        .json::<BaiduResponse>()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                VoiceIssue::Timeout
            } else {
                VoiceIssue::InvalidResponse
            }
        })?
        .translated_text()
}

#[cfg(test)]
mod tests {
    use super::*;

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
