//! Match independently observed changes without changing their exact sync keys.
use chrono::DateTime;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{DatasetMutation, DatasetRecord, DatasetRow};

pub const WINDOW_NS: i64 = 8_000_000_000;
pub const PROFILE_HISTORY_SUFFIX: &str = "_profile_field_history";
const RELATIONSHIP_WINDOW_NS: i64 = 2_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventObservation {
    pub subject: [u8; 32],
    pub signature: [u8; 32],
    pub observed_at_ns: i64,
    pub window_ns: i64,
}

enum EventKind {
    FriendLog,
    SelfProfile,
    ProfileHistory,
    AppNotification,
    Feed(&'static [&'static str]),
}

/// Check the returned canonical observation before retiring a local operation.
pub fn valid_coalescence(mutation: &DatasetMutation, record: &DatasetRecord) -> bool {
    if mutation.base_revision != 0
        || mutation.source_id.is_none()
        || record.revision <= 0
        || mutation.row.key.table != record.row.key.table
    {
        return false;
    }
    let Some(source) = observation(&mutation.row) else {
        return false;
    };
    // An established alias can return the canonical deletion on a later upload.
    record.row.row.is_none()
        || observation(&record.row).is_some_and(|canonical| {
            canonical.signature == source.signature
                && canonical.subject == source.subject
                && canonical.observed_at_ns.abs_diff(source.observed_at_ns)
                    <= source.window_ns as u64
        })
}

/// A completed outage, as reported by the assigned collector. Only the last
/// desktop observation per subject can be the collector's restart snapshot.
#[derive(Default)]
pub struct RecoveryGap {
    pub start: i64,
    pub end: i64,
    last: std::collections::HashMap<[u8; 32], (i64, Option<String>)>,
}

impl RecoveryGap {
    pub fn parse(value: &str) -> Option<Self> {
        let (start, end) = value.split_once(" / ")?;
        let nanos = |s: &str| DateTime::parse_from_rfc3339(s).ok()?.timestamp_nanos_opt();
        let (start, end) = (nanos(start)?, nanos(end)?);
        (start < end).then(|| Self {
            start,
            end,
            ..Self::default()
        })
    }

    pub fn include(&mut self, mutation: &DatasetMutation) {
        let Some(event) = observation(&mutation.row) else {
            return;
        };
        let time = event.observed_at_ns;
        if !(self.start..=self.end).contains(&time) {
            return;
        }
        self.last
            .entry(event.subject)
            .and_modify(|(prior, op)| {
                if time > *prior {
                    *prior = time;
                    *op = Some(mutation.operation_id.clone());
                } else if time == *prior {
                    *op = None;
                }
            })
            .or_insert_with(|| (time, Some(mutation.operation_id.clone())));
    }

    pub fn is_last(&self, event: &EventObservation, op: &str) -> bool {
        self.last
            .get(&event.subject)
            .is_some_and(|(time, id)| *time == event.observed_at_ns && id.as_deref() == Some(op))
    }
}

/// A committed receipt can be retried after a subsequent outage has replaced
/// the heartbeat gap. The store checks the actual gap under the workspace lock.
pub fn valid_restart_recovery(mutation: &DatasetMutation, record: &DatasetRecord) -> bool {
    mutation.base_revision == 0
        && mutation.source_id.is_some()
        && record.revision > 0
        && mutation.row.key.table == record.row.key.table
        && observation(&mutation.row)
            .zip(observation(&record.row))
            .is_some_and(|(a, b)| {
                a.subject == b.subject
                    && a.signature == b.signature
                    && a.observed_at_ns < b.observed_at_ns
            })
}

/// Persist provenance across offline restarts without changing history identities
/// or inferring it from timestamps. Older unmarked operations remain ordinary.
pub const ROSTER_ADD_PREFIX: &str = "roster-add:";

pub fn roster_add(mutation: &DatasetMutation) -> bool {
    mutation.operation_id.starts_with(ROSTER_ADD_PREFIX)
        && mutation.base_revision == 0
        && mutation.source_id.is_some()
        && mutation.row.key.table.ends_with("_friend_log_history")
        && mutation
            .row
            .row
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .is_some_and(|v| v["type"] == "Friend")
}

/// Only accepted for managed recovery, never for normal desktop pushes.
pub fn valid_roster_recovery(mutation: &DatasetMutation, record: &DatasetRecord) -> bool {
    if !roster_add(mutation)
        || record.revision <= 0
        || mutation.row.key.table != record.row.key.table
    {
        return false;
    }
    observation(&mutation.row)
        .zip(observation(&record.row))
        .is_some_and(|(source, canonical)| {
            source.subject == canonical.subject
                && source.signature == canonical.signature
                && canonical.observed_at_ns < source.observed_at_ns
        })
}

pub fn observation(row: &DatasetRow) -> Option<EventObservation> {
    let table = row.key.table.as_str();
    let kind = if let Some(account) = table.strip_suffix("_friend_log_history") {
        valid_account(account)?;
        EventKind::FriendLog
    } else if let Some(account) = table.strip_suffix("_self_profile_log") {
        valid_account(account)?;
        EventKind::SelfProfile
    } else if let Some(account) = table.strip_suffix(PROFILE_HISTORY_SUFFIX) {
        valid_account(account)?;
        EventKind::ProfileHistory
    } else if let Some(account) = table.strip_suffix("_app_notification_log") {
        valid_account(account)?;
        EventKind::AppNotification
    } else {
        let (account, kind) = table.rsplit_once("_feed_")?;
        valid_account(account)?;
        EventKind::Feed(feed_fields(kind)?)
    };
    let payload: Value = serde_json::from_str(row.row.as_deref()?).ok()?;
    let time = DateTime::parse_from_rfc3339(text(&payload, "created_at")?).ok()?;
    let (subject, signature, window_ns) = match kind {
        EventKind::FriendLog => friend_log(table, &payload)?,
        EventKind::AppNotification => group_notification(table, &payload)?,
        EventKind::SelfProfile => (
            digest(&[table, text(&payload, "field")?])?,
            signature(&payload, &["previous_value", "value"])?,
            WINDOW_NS,
        ),
        EventKind::ProfileHistory => (
            digest(&[table, text(&payload, "user_id")?, text(&payload, "field")?])?,
            signature(&payload, &["previous_value", "value"])?,
            WINDOW_NS,
        ),
        EventKind::Feed(fields) => (
            digest(&[table, text(&payload, "user_id")?])?,
            signature(&payload, fields)?,
            WINDOW_NS,
        ),
    };
    Some(EventObservation {
        subject,
        signature,
        observed_at_ns: time.timestamp_nanos_opt()?,
        window_ns,
    })
}

fn valid_account(account: &str) -> Option<&str> {
    (!account.is_empty()
        && account
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    .then_some(account)
}

fn feed_fields(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "gps" => &["previous_location", "location"],
        "online_offline" => &["type", "location"],
        "status" => &[
            "previous_status",
            "previous_status_description",
            "status",
            "status_description",
        ],
        "bio" => &["previous_bio", "previous_bio_links", "bio", "bio_links"],
        "avatar" => &[
            "previous_current_avatar_image_url",
            "current_avatar_image_url",
            "owner_id",
            "avatar_name",
        ],
        _ => return None,
    })
}

fn friend_log(table: &str, payload: &Value) -> Option<([u8; 32], [u8; 32], i64)> {
    let user = text(payload, "user_id")?;
    let kind = text(payload, "type")?;
    let (field, values, window) = match kind {
        // Relationship actions share a subject, so a removal, re-add or
        // cancelled request between two observations prevents coalescence.
        "Friend" | "Unfriend" | "FriendRequest" | "CancelFriendRequest" => {
            ("relationship", &["type"][..], RELATIONSHIP_WINDOW_NS)
        }
        "DisplayName" => (
            kind,
            &["previous_display_name", "display_name"][..],
            WINDOW_NS,
        ),
        "TrustLevel" => (
            kind,
            &["previous_trust_level", "trust_level"][..],
            WINDOW_NS,
        ),
        _ => return None,
    };
    Some((
        digest(&[table, user, field])?,
        signature(payload, values)?,
        window,
    ))
}

fn group_notification(table: &str, payload: &Value) -> Option<([u8; 32], [u8; 32], i64)> {
    if text(payload, "type")? != "groupChange" {
        return None;
    }
    let group = text(payload, "subject_id")?.strip_prefix("grp_")?;
    if group.is_empty() {
        return None;
    }
    let params: Value = serde_json::from_str(text(payload, "message_params")?).ok()?;
    let source = text(&params, "sourceEventHash")?;
    if source.len() != 64 || !source.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some((
        digest(&[table, group])?,
        digest(&source)?,
        RELATIONSHIP_WINDOW_NS,
    ))
}

fn text<'a>(payload: &'a Value, field: &str) -> Option<&'a str> {
    payload
        .get(field)?
        .as_str()
        .filter(|value| !value.trim().is_empty())
}

fn signature(payload: &Value, fields: &[&str]) -> Option<[u8; 32]> {
    let values = fields
        .iter()
        .map(|field| {
            payload
                .get(*field)
                .filter(|value| value.is_string() || value.is_null())
        })
        .collect::<Option<Vec<_>>>()?;
    if values
        .iter()
        .all(|value| value.as_str().is_none_or(str::is_empty))
    {
        return None;
    }
    digest(&values)
}

fn digest<T: serde::Serialize>(value: &T) -> Option<[u8; 32]> {
    Some(Sha256::digest(serde_json::to_vec(value).ok()?).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::DatasetKey;
    use serde_json::json;

    fn event(table: &str, fields: Value) -> DatasetRow {
        DatasetRow {
            key: DatasetKey {
                table: table.into(),
                identity: "event".into(),
            },
            row: Some(fields.to_string()),
        }
    }

    #[test]
    fn restart_gap_requires_a_closed_interval_and_unique_latest_transition() {
        let start = "2026-12-24T02:11:36Z";
        let end = "2026-12-24T05:55:20Z";
        for bad in [
            "bad",
            &format!("{start} / open"),
            &format!("{end} / {start}"),
        ] {
            assert!(RecoveryGap::parse(bad).is_none());
        }
        let mut gap = RecoveryGap::parse(&format!("{start} / {end}")).unwrap();
        let make = |time: &str, op: &str| DatasetMutation {
            operation_id: op.into(),
            source_id: Some("desktop".into()),
            base_revision: 0,
            row: gps("usr_test_feed_gps", time, "A", "B", 0),
        };
        let early = make(start, "early");
        let late = make("2026-12-24T03:43:51Z", "late");
        let selected = |gap: &RecoveryGap, m: &DatasetMutation| {
            gap.is_last(&observation(&m.row).unwrap(), &m.operation_id)
        };
        gap.include(&late);
        gap.include(&early);
        gap.include(&make("2026-12-24T06:00:00Z", "outside"));
        assert!(!selected(&gap, &early));
        assert!(selected(&gap, &late));
        gap.include(&make("2026-12-24T03:43:51Z", "tie"));
        assert!(!selected(&gap, &late));
        let mut receipt = DatasetRecord {
            revision: 7,
            row: make(end, "nas").row,
        };
        assert!(valid_restart_recovery(&late, &receipt));
        receipt.row = gps("usr_test_feed_gps", end, "B", "A", 0);
        assert!(!valid_restart_recovery(&late, &receipt));
        receipt.row.row = None;
        assert!(!valid_restart_recovery(&late, &receipt));
    }

    fn gps(
        table: &str,
        timestamp: &str,
        previous: &str,
        location: &str,
        duration: i64,
    ) -> DatasetRow {
        DatasetRow {
            key: DatasetKey {
                table: table.into(),
                identity: timestamp.into(),
            },
            row: Some(
                json!({
                    "user_id": "usr_friend",
                    "created_at": timestamp,
                    "previous_location": previous,
                    "location": location,
                    "time": duration,
                })
                .to_string(),
            ),
        }
    }

    #[test]
    fn same_transition_has_same_signature_independent_of_time_and_duration() {
        let left = observation(&gps(
            "usr_one_feed_gps",
            "2026-12-09T10:00:00.000000001Z",
            "a",
            "b",
            2,
        ))
        .unwrap();
        let right = observation(&gps(
            "usr_one_feed_gps",
            "2026-12-09T18:00:08.000000001+08:00",
            "a",
            "b",
            5,
        ))
        .unwrap();
        assert_eq!(left.subject, right.subject);
        assert_eq!(left.signature, right.signature);
        assert_eq!(right.observed_at_ns - left.observed_at_ns, WINDOW_NS);
        let reversal = observation(&gps(
            "usr_one_feed_gps",
            "2026-12-09T10:00:04Z",
            "b",
            "a",
            0,
        ))
        .unwrap();
        assert_eq!(left.subject, reversal.subject);
        assert_ne!(left.signature, reversal.signature);
        let other_account = observation(&gps(
            "usr_two_feed_gps",
            "2026-12-09T10:00:04Z",
            "a",
            "b",
            0,
        ))
        .unwrap();
        assert_ne!(left.subject, other_account.subject);
        assert!(observation(&gps(
            "gamelog_location",
            "2026-12-09T10:00:00Z",
            "a",
            "b",
            0
        ))
        .is_none());
    }

    #[test]
    fn relationship_actions_use_a_short_window_and_ignore_profile_snapshots() {
        let table = "usr_one_friend_log_history";
        let mut fields = json!({
            "created_at": "2026-12-09T10:00:00.100000000Z",
            "user_id": "usr_friend",
            "type": "Unfriend",
            "display_name": "Known name",
            "trust_level": "Trusted User",
            "friend_number": 3,
        });
        let first = observation(&event(table, fields.clone())).unwrap();
        fields["created_at"] = json!("2026-12-09T10:00:00.160000000Z");
        fields["display_name"] = json!("Old name");
        fields["trust_level"] = Value::Null;
        fields["friend_number"] = json!(4);
        let second = observation(&event(table, fields.clone())).unwrap();
        assert_eq!(first.subject, second.subject);
        assert_eq!(first.signature, second.signature);
        assert_eq!(second.observed_at_ns - first.observed_at_ns, 60_000_000);
        assert_eq!(second.window_ns, 2_000_000_000);
        let mut signatures = std::collections::HashSet::new();
        for action in ["Friend", "Unfriend", "FriendRequest", "CancelFriendRequest"] {
            fields["type"] = json!(action);
            let action = observation(&event(table, fields.clone())).unwrap();
            assert_eq!(first.subject, action.subject);
            assert!(signatures.insert(action.signature));
        }
        assert_ne!(
            first.subject,
            observation(&event("usr_two_friend_log_history", fields))
                .unwrap()
                .subject,
        );
    }

    #[test]
    fn profile_changes_match_only_the_same_field_and_ordered_transition() {
        let mut fields = json!({
            "created_at": "2026-12-09T10:00:00Z",
            "user_id": "usr_friend",
            "type": "DisplayName",
            "display_name": "after",
            "previous_display_name": "before",
            "trust_level": "Trusted User",
            "previous_trust_level": "User",
            "previous_bio": "before",
            "bio": "after",
            "previous_bio_links": "[]",
            "bio_links": "[\"https://example.com\"]",
            "field": "bio",
            "previous_value": "before",
            "value": "after",
        });
        let log = "usr_one_friend_log_history";
        let bio = "usr_one_feed_bio";
        let profile = "usr_one_self_profile_log";
        let renamed = observation(&event(log, fields.clone())).unwrap();
        let bio_changed = observation(&event(bio, fields.clone())).unwrap();
        let profile_changed = observation(&event(profile, fields.clone())).unwrap();
        fields["type"] = json!("TrustLevel");
        let trust = observation(&event(log, fields.clone())).unwrap();
        assert_ne!(renamed.subject, trust.subject);
        fields["trust_level"] = json!("Known User");
        assert_ne!(
            trust.signature,
            observation(&event(log, fields.clone())).unwrap().signature
        );
        fields["bio_links"] = json!("[]");
        assert_ne!(
            bio_changed.signature,
            observation(&event(bio, fields.clone())).unwrap().signature
        );
        fields["field"] = json!("statusDescription");
        assert_ne!(
            profile_changed.subject,
            observation(&event(profile, fields.clone()))
                .unwrap()
                .subject
        );
        fields["field"] = json!("bio");
        fields["value"] = json!("before");
        fields["previous_value"] = json!("after");
        assert_ne!(
            profile_changed.signature,
            observation(&event(profile, fields.clone()))
                .unwrap()
                .signature
        );
        fields["type"] = json!("UnknownFutureType");
        assert!(observation(&event(log, fields)).is_none());
    }

    #[test]
    fn session_and_state_tables_do_not_use_timestamp_windows() {
        for table in [
            "gamelog_event",
            "gamelog_external",
            "gamelog_join_leave",
            "gamelog_location",
            "gamelog_portal_spawn",
            "gamelog_resource_load",
            "gamelog_video_play",
            "usr_one_avatar_wear_log",
            "usr_one_friend_log_current",
            "usr_one_notifications_v2",
            "usr_one_app_notification_log",
        ] {
            assert!(
                observation(&event(
                    table,
                    json!({
                        "created_at": "2026-12-09T10:00:00Z",
                        "user_id": "usr_friend",
                        "location": "wrld_a:1",
                        "type": "Friend",
                    })
                ))
                .is_none(),
                "{table}"
            );
        }
    }

    #[test]
    fn group_notifications_require_the_fingerprint_of_the_original_event() {
        let table = "usr_one_app_notification_log";
        let mut fields = json!({
            "created_at": "2026-12-09T10:00:00Z",
            "type": "groupChange",
            "subject_id": "grp_test",
            "subject_name": "Group",
            "message_key": "notifications.group_role_updated",
            "message_params": json!({"sourceEventHash": "a".repeat(64)}).to_string(),
        });
        let first = observation(&event(table, fields.clone())).unwrap();
        fields["subject_name"] = json!("Old group name");
        fields["created_at"] = json!("2026-12-09T10:00:00.050Z");
        let second = observation(&event(table, fields.clone())).unwrap();
        assert_eq!(first.subject, second.subject);
        assert_eq!(first.signature, second.signature);
        assert_eq!(second.window_ns, RELATIONSHIP_WINDOW_NS);
        fields["message_params"] = json!(json!({"sourceEventHash": "b".repeat(64)}).to_string());
        assert_ne!(
            first.signature,
            observation(&event(table, fields.clone()))
                .unwrap()
                .signature
        );
        fields["message_params"] = json!("{}");
        assert!(observation(&event(table, fields)).is_none());
    }
}
