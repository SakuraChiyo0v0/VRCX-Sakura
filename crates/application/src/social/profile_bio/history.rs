use serde_json::{json, Value};
use vrcx_0_contracts::profile_history::{ProfileFieldObservation, ProfileHistoryField as Field};

pub(super) fn profile_fields(
    profile: &Value,
    user_id: &str,
    observed_at: &str,
    is_self: bool,
) -> ProfileFieldObservation {
    let mut fields = Vec::new();
    for (key, field) in [
        ("pronouns", Field::Pronouns),
        ("userIcon", Field::ProfilePicture),
    ] {
        if let Some(value) = profile.get(key).and_then(Value::as_str) {
            fields.push((field, json!(value)));
        }
    }
    if let Some(background) = background_value(profile) {
        fields.push((Field::Background, background));
    }
    if is_self {
        if let Some(name) = profile.get("displayName").and_then(Value::as_str) {
            fields.push((Field::DisplayName, json!(name)));
        }
        if let Some(url) = profile.get("currentAvatarImageUrl").and_then(Value::as_str) {
            fields.push((Field::Avatar, json!(url)));
        }
    }
    if let Some(links) = profile.get("bioLinks").and_then(string_list) {
        fields.push((Field::BioLinks, json!(links)));
    }
    if let Some(tags) = profile.get("tags").and_then(string_list) {
        let languages: Vec<_> = tags
            .into_iter()
            .filter_map(|tag| tag.strip_prefix("language_").filter(|tag| !tag.is_empty()))
            .collect();
        fields.push((Field::Languages, json!(languages)));
    }
    if let Some(value) = profile.get("allowAvatarCopying").and_then(Value::as_bool) {
        fields.push((Field::AllowAvatarCopying, json!(value)));
    }
    ProfileFieldObservation {
        user_id: user_id.into(),
        observed_at: observed_at.into(),
        fields,
    }
}

fn background_value(profile: &Value) -> Option<Value> {
    let get_text = |key| profile.get(key).and_then(Value::as_str);
    if get_text("backgroundType") == Some("gradient") {
        let top = get_text("backgroundGradientTop")?;
        let bottom = get_text("backgroundGradientBottom")?;
        return Some(json!({
            "top": top.trim_start_matches('#').to_ascii_lowercase(),
            "bottom": bottom.trim_start_matches('#').to_ascii_lowercase(),
        }));
    }
    get_text("backgroundTextureId").map(|texture| json!(texture))
}

fn string_list(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

pub fn represented_group_field(
    value: &Value,
    user_id: &str,
    observed_at: &str,
) -> Option<ProfileFieldObservation> {
    let group_id =
        if value.is_null() || value.get("isRepresenting").and_then(Value::as_bool) == Some(false) {
            ""
        } else {
            value
                .get("groupId")
                .and_then(Value::as_str)
                .filter(|group_id| group_id.starts_with("grp_"))?
        };
    Some(ProfileFieldObservation {
        user_id: user_id.into(),
        observed_at: observed_at.into(),
        fields: vec![(Field::RepresentedGroup, json!(group_id))],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_explicit_empty_fields_are_distinct() {
        let missing = profile_fields(
            &json!({"tags": ["system_trust_basic"], "bioLinks": [null]}),
            "usr_friend",
            "now",
            false,
        );
        assert_eq!(missing.fields, vec![(Field::Languages, json!([]))]);
        let empty = profile_fields(
            &json!({"bioLinks": [], "pronouns": "", "allowAvatarCopying": false}),
            "usr_friend",
            "now",
            false,
        );
        assert!(empty.fields.contains(&(Field::BioLinks, json!([]))));
        assert!(empty.fields.contains(&(Field::Pronouns, json!(""))));
        assert!(empty
            .fields
            .contains(&(Field::AllowAvatarCopying, json!(false))));
    }
}
