use vrcx_0_osc::{fit_chatbox_text, CHATBOX_MAX_CHARS};

use super::{VoiceIssue, VoiceListeningMode, VoicePreview, VoiceTranslation};

pub(super) fn prepare(
    preview: &mut VoicePreview,
    mode: VoiceListeningMode,
    include_original: bool,
) -> Result<(), VoiceIssue> {
    let mut parts = Vec::new();
    if mode == VoiceListeningMode::Transcription || include_original {
        parts.push(preview.transcript.as_str());
    }
    if mode == VoiceListeningMode::Translation {
        let mut error = VoiceIssue::TranslationFailed;
        let original_count = parts.len();
        for result in &preview.translations {
            match result {
                VoiceTranslation::Translated { text, .. } if !text.trim().is_empty() => {
                    parts.push(text.as_str());
                }
                VoiceTranslation::Failed { issue, .. }
                    if matches!(
                        issue,
                        VoiceIssue::BaiduCredentialsRequired | VoiceIssue::InvalidBaiduCredentials
                    ) =>
                {
                    error = *issue
                }
                _ => {}
            }
        }
        // Never fall back to publishing just the transcript on a failed translation.
        if parts.len() == original_count {
            return Err(error);
        }
    }
    let (text, truncated) = compose(&parts);
    preview.truncated = truncated;
    preview.send_text = (!text.is_empty()).then_some(text);
    Ok(())
}

fn compose(parts: &[&str]) -> (String, bool) {
    if let [only] = parts {
        let text = fit_chatbox_text(only);
        let truncated = text != only.trim();
        return (text, truncated);
    }

    // One explicit line per language. Keep the full, unmodified results in the preview.
    let mut lines = Vec::new();
    for part in parts {
        let line = part
            .replace('\0', "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !line.is_empty() && !lines.contains(&line) {
            lines.push(line);
        }
    }
    let mut remaining = CHATBOX_MAX_CHARS.saturating_sub(lines.len().saturating_sub(1));
    let mut order = (0..lines.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| lines[index].chars().count());
    let mut truncated = false;
    // Pay for short lines first, then split the remaining space among the longer ones.
    for (position, index) in order.into_iter().enumerate() {
        let share = remaining.div_ceil(lines.len() - position);
        let line = &mut lines[index];
        if let Some((cut, _)) = line.char_indices().nth(share) {
            line.truncate(cut);
            line.pop();
            line.push('…');
            truncated = true;
        }
        remaining -= line.chars().count();
    }
    (lines.join("\n"), truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_short_lines_and_all_four_translations_within_one_caption() {
        let long = "あ".repeat(200);
        let (text, truncated) = compose(&[
            &long,
            "Hello",
            "안녕하세요",
            "Un\ninstant",
            &"语".repeat(100),
        ]);
        assert!(truncated);
        assert_eq!(text.chars().count(), CHATBOX_MAX_CHARS);
        assert_eq!(fit_chatbox_text(&text), text);
        let lines = text.lines().collect::<Vec<_>>();
        assert_eq!(&lines[1..4], &["Hello", "안녕하세요", "Un instant"]);
        assert!(lines[0].starts_with('あ') && lines[0].ends_with('…'));
        assert!(lines[4].starts_with('语') && lines[4].ends_with('…'));
        assert!(lines[0].chars().count().abs_diff(lines[4].chars().count()) <= 1);
    }

    #[test]
    fn shares_identical_lines_and_keeps_the_single_caption_limits() {
        assert_eq!(
            compose(&["OK", "OK", "はい", "OK"]),
            ("OK\nはい".into(), false)
        );
        assert_eq!(compose(&["原文", "Yes"]), ("原文\nYes".into(), false));
        assert_eq!(
            compose(&["a\nb\nc\nd\ne\nf\ng\nh\ni\nj"]),
            ("a\nb\nc\nd\ne\nf\ng\nh\ni".into(), true)
        );
        assert_eq!(compose(&[&"中".repeat(145)]), ("中".repeat(144), true));
    }
}
