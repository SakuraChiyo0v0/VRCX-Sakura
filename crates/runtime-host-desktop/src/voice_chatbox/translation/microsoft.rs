use serde::Deserialize;

use super::{request_json, translation_result, VoiceIssue, VoiceLanguage, VoiceTranslation};

// Edge's online text translator accepts a string array and repeated target codes.
// This is not the subscription-based Azure Translator endpoint.
const ENDPOINT: &str = "https://edge.microsoft.com/translate/translatetext";

fn code(target: &str) -> &str {
    match target {
        "zh-CN" => "zh-Hans",
        "zh-TW" => "zh-Hant",
        _ => target,
    }
}

fn url(source: VoiceLanguage, targets: &[String]) -> Result<reqwest::Url, VoiceIssue> {
    let mut url = reqwest::Url::parse(ENDPOINT).map_err(|_| VoiceIssue::InvalidSettings)?;
    let source = match source {
        VoiceLanguage::Chinese => "zh-Hans",
        VoiceLanguage::Japanese => "ja",
        VoiceLanguage::English => "en",
        VoiceLanguage::Auto => return Err(VoiceIssue::InvalidSettings),
    };
    url.query_pairs_mut()
        .append_pair("from", source)
        .extend_pairs(targets.iter().map(|target| ("to", code(target))));
    Ok(url)
}

#[derive(Deserialize)]
struct Response {
    translations: Vec<Translation>,
}

#[derive(Deserialize)]
struct Translation {
    to: String,
    #[serde(default)]
    text: Option<String>,
}

impl Response {
    fn ordered(self, targets: &[String]) -> Vec<VoiceTranslation> {
        targets
            .iter()
            .map(|target| {
                let result = self
                    .translations
                    .iter()
                    .find(|item| item.to.eq_ignore_ascii_case(code(target)))
                    .and_then(|item| item.text.clone())
                    .ok_or(VoiceIssue::InvalidResponse);
                translation_result(target.clone(), result)
            })
            .collect()
    }
}

pub(super) async fn translate(
    client: &reqwest::Client,
    text: &str,
    source: VoiceLanguage,
    targets: &[String],
) -> Result<Vec<VoiceTranslation>, VoiceIssue> {
    let request = client
        .post(url(source, targets)?)
        .header(reqwest::header::USER_AGENT, "VRCX-Sakura")
        .json(&[text]);
    let [response] = request_json::<[Response; 1]>(request).await?;
    Ok(response.ordered(targets))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_all_targets_together_and_matches_languages_even_when_reordered_or_missing() {
        let targets = ["ja", "zh-CN", "ko", "zh-TW"].map(String::from);
        assert_eq!(
            url(VoiceLanguage::English, &targets).unwrap().query(),
            Some("from=en&to=ja&to=zh-Hans&to=ko&to=zh-Hant")
        );
        let [response]: [Response; 1] = serde_json::from_value(serde_json::json!([{
            "translations": [
                {"to":"zh-Hant", "text":"歡迎"},
                {"to":"ko", "text":" "},
                {"to":"fr", "text":"Bienvenue"},
                {"to":"ZH-hans", "text":"欢迎"}
            ]
        }]))
        .unwrap();
        let items = response.ordered(&targets);
        assert!(matches!(&items[0], VoiceTranslation::Failed { language, .. } if language == "ja"));
        assert!(
            matches!(&items[1], VoiceTranslation::Translated { language, text } if language == "zh-CN" && text == "欢迎")
        );
        assert!(matches!(&items[2], VoiceTranslation::Failed { language, .. } if language == "ko"));
        assert!(
            matches!(&items[3], VoiceTranslation::Translated { language, text } if language == "zh-TW" && text == "歡迎")
        );
    }
}
