//! Cross-device matching is deliberately limited to friend feed observations.
use chrono::DateTime;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::DatasetRow;

pub const WINDOW_NS: i64 = 8_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventObservation {
    pub subject: [u8; 32],
    pub signature: [u8; 32],
    pub observed_at_ns: i64,
}

pub fn observation(row: &DatasetRow) -> Option<EventObservation> {
    let (account, kind) = row.key.table.rsplit_once("_feed_")?;
    if account.is_empty()
        || !account
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return None;
    }
    let fields: &[&str] = match kind {
        "gps" => &["previous_location", "location"],
        "online_offline" => &["type", "location"],
        "status" => &[
            "previous_status",
            "previous_status_description",
            "status",
            "status_description",
        ],
        "avatar" => &[
            "previous_current_avatar_image_url",
            "current_avatar_image_url",
            "owner_id",
            "avatar_name",
        ],
        _ => return None,
    };

    let payload: Value = serde_json::from_str(row.row.as_deref()?).ok()?;
    let user = payload
        .get("user_id")?
        .as_str()
        .filter(|id| !id.trim().is_empty())?;
    let time = DateTime::parse_from_rfc3339(payload.get("created_at")?.as_str()?).ok()?;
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
    Some(EventObservation {
        subject: digest(&[row.key.table.as_str(), user])?,
        signature: digest(&values)?,
        observed_at_ns: time.timestamp_nanos_opt()?,
    })
}

fn digest<T: serde::Serialize>(value: &T) -> Option<[u8; 32]> {
    Some(Sha256::digest(serde_json::to_vec(value).ok()?).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::DatasetKey;
    use serde_json::json;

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
}
