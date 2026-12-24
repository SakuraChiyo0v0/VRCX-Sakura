use std::collections::HashMap;

use sqlx::{PgConnection, Row};
use vrcx_0_sync_protocol::dataset::{
    event::{valid_restart_recovery, RecoveryGap},
    DatasetRecord,
};

use super::{decode_hash, Hash, PreparedMutation};
use crate::StoreError;

const EVENT_SCHEMA: &str = include_str!("events.sql");

pub(super) async fn ensure_schema(conn: &mut PgConnection) -> Result<(), StoreError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT pg_catalog.to_regclass('vrcx_sakura_dataset.event_observations') IS NOT NULL",
    )
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        sqlx::raw_sql(EVENT_SCHEMA).execute(conn).await?;
    }
    Ok(())
}

/// The workspace write lock serializes this lookup with collector uploads.
/// A different action (including a tied one), tombstone, or another source
/// cannot establish that this collector already saw the current friendship.
pub(super) async fn recovered_roster_add(
    conn: &mut PgConnection,
    change: &PreparedMutation<'_>,
    batch: &[PreparedMutation<'_>],
    device: &str,
) -> Result<Option<DatasetRecord>, StoreError> {
    use vrcx_0_sync_protocol::dataset::event::{observation, roster_add, valid_roster_recovery};
    let Some(event) = change
        .event
        .as_ref()
        .filter(|_| roster_add(change.mutation))
    else {
        return Ok(None);
    };
    let row = sqlx::query(
        "SELECT o.source_id, h.revision, h.table_name, h.row_identity, h.row_json
         FROM vrcx_sakura_dataset.event_observations o
         JOIN vrcx_sakura_dataset.records r ON r.key_sha256=o.canonical_key
         JOIN vrcx_sakura_dataset.changes h ON h.revision=r.revision
         WHERE o.subject=$1 AND o.observed_at_ns <= $2
         ORDER BY o.observed_at_ns DESC, (o.signature=$3) ASC, (o.source_id=$4) DESC LIMIT 1",
    )
    .bind(event.subject.as_slice())
    .bind(event.observed_at_ns)
    .bind(event.signature.as_slice())
    .bind(device)
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    if row.try_get::<String, _>("source_id")? != device {
        return Ok(None);
    }
    let record = super::read_record(&row)?;
    if !valid_roster_recovery(change.mutation, &record) {
        return Ok(None);
    }
    let start = observation(&record.row)
        .ok_or(StoreError::DatasetIntegrity)?
        .observed_at_ns;
    if batch.iter().filter_map(|c| c.event.as_ref()).any(|other| {
        other.subject == event.subject
            && other.signature != event.signature
            && (start..=event.observed_at_ns).contains(&other.observed_at_ns)
    }) {
        return Ok(None);
    }
    Ok(Some(record))
}

#[derive(Clone)]
struct IndexedObservation {
    source_id: String,
    source_key: Hash,
    canonical_key: Hash,
    signature: Hash,
    time_ns: i64,
}

#[derive(Default)]
pub(super) struct Events<'a> {
    by_subject: HashMap<Hash, Vec<IndexedObservation>>,
    pending: Vec<(Hash, IndexedObservation, &'a str)>,
}

impl<'a> Events<'a> {
    pub(super) async fn load(
        conn: &mut PgConnection,
        changes: &[PreparedMutation<'a>],
        gap: Option<&RecoveryGap>,
    ) -> Result<Self, StoreError> {
        let mut events = Self::default();
        let mut subjects = Vec::new();
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        for change in changes {
            let Some(event) = &change.event else { continue };
            subjects.push(event.subject.as_slice());
            // A nearby member can belong to a group extending one full window
            // beyond the search range. Load those members too before matching.
            starts.push(event.observed_at_ns.saturating_sub(2 * event.window_ns));
            let end = event.observed_at_ns.saturating_add(2 * event.window_ns);
            ends.push(match gap {
                Some(window) if window.is_last(event, change.operation_id()) => end.max(window.end),
                _ => end,
            });
        }
        if subjects.is_empty() {
            return Ok(events);
        }

        let rows = sqlx::query(
            "SELECT DISTINCT e.subject, e.source_id, e.source_key, e.canonical_key,
                    e.signature, e.observed_at_ns
             FROM UNNEST($1::bytea[], $2::bigint[], $3::bigint[]) AS ranges(subject, start_ns, end_ns)
             JOIN vrcx_sakura_dataset.event_observations e
               ON e.subject = ranges.subject
              AND e.observed_at_ns BETWEEN ranges.start_ns AND ranges.end_ns",
        )
        .bind(&subjects)
        .bind(&starts)
        .bind(&ends)
        .fetch_all(conn)
        .await?;
        for row in rows {
            events
                .by_subject
                .entry(decode_hash(&row, "subject")?)
                .or_default()
                .push(IndexedObservation {
                    source_id: row.try_get("source_id")?,
                    source_key: decode_hash(&row, "source_key")?,
                    canonical_key: decode_hash(&row, "canonical_key")?,
                    signature: decode_hash(&row, "signature")?,
                    time_ns: row.try_get("observed_at_ns")?,
                });
        }
        Ok(events)
    }

    pub(super) fn known_keys(&self) -> impl Iterator<Item = Hash> + '_ {
        self.by_subject
            .values()
            .flatten()
            .map(|event| event.canonical_key)
    }

    pub(super) fn known_alias(&self, change: &PreparedMutation<'_>) -> Option<Hash> {
        let event = change.event.as_ref()?;
        let source = change.mutation.source_id.as_deref()?;
        self.by_subject.get(&event.subject)?.iter().find_map(|row| {
            // Include tombstones and prioritize previous assignments, even if
            // another source now owns an exact-key record.
            (row.source_id == source
                && row.source_key == change.key
                && row.canonical_key != change.key)
                .then_some(row.canonical_key)
        })
    }

    /// Only a single live, collector-owned snapshot may close a gap.
    /// Intervening events (including tombstones) make the match ambiguous.
    pub(super) fn restart_snapshot<'r>(
        &self,
        change: &PreparedMutation<'_>,
        latest: &'r HashMap<Hash, DatasetRecord>,
        gap: &RecoveryGap,
        device: &str,
    ) -> Option<&'r DatasetRecord> {
        let event = change.event.as_ref()?;
        if !gap.is_last(event, change.operation_id()) {
            return None;
        }
        let rows = self.by_subject.get(&event.subject)?;
        let mut candidates = rows.iter().filter(|r| {
            r.source_id == device && (event.observed_at_ns..=gap.end).contains(&r.time_ns)
        });
        let anchor = candidates.next()?;
        if candidates.next().is_some()
            || anchor.signature != event.signature
            || anchor.source_key != anchor.canonical_key
            || anchor.time_ns.abs_diff(event.observed_at_ns) <= event.window_ns as u64
            || rows.iter().any(|r| {
                (event.observed_at_ns..=anchor.time_ns).contains(&r.time_ns)
                    && (r.canonical_key != anchor.canonical_key || r.signature != event.signature)
            })
        {
            return None;
        }
        let record = latest.get(&anchor.canonical_key)?;
        valid_restart_recovery(change.mutation, record).then_some(record)
    }

    pub(super) fn candidate(
        &self,
        change: &PreparedMutation<'_>,
        latest: &HashMap<Hash, DatasetRecord>,
        batch: &[PreparedMutation<'_>],
        recovery: bool,
    ) -> Option<Hash> {
        let event = change.event.as_ref()?;
        let window = event.window_ns as u64;
        let source = change.mutation.source_id.as_deref()?;
        let nearby = self.by_subject.get(&event.subject)?;

        // A delayed desktop observation must not resurrect a retired event
        // merely because it saw the same transition a few milliseconds later.
        let eligible = |row: &&IndexedObservation| {
            latest
                .get(&row.canonical_key)
                .is_some_and(|record| recovery || record.row.row.is_some())
        };
        let near = |row: &&IndexedObservation| {
            row.signature == event.signature && row.time_ns.abs_diff(event.observed_at_ns) <= window
        };
        let mut candidates = nearby.iter().filter(eligible).filter(near);
        let anchor = candidates.next()?;
        let key = anchor.canonical_key;
        if candidates.any(|candidate| candidate.canonical_key != key) {
            return None;
        }

        let (mut start, mut end) = (anchor.time_ns, anchor.time_ns);
        for member in nearby.iter().filter(|member| member.canonical_key == key) {
            if member.source_id == source {
                return None;
            }
            start = start.min(member.time_ns);
            end = end.max(member.time_ns);
        }
        let group_start = start.min(event.observed_at_ns);
        let group_end = end.max(event.observed_at_ns);
        // Equal timestamps cannot prove which of two different transitions
        // came first, so preserve both observations at the boundary too.
        let between = |time| (group_start..=group_end).contains(&time);
        if group_end.abs_diff(group_start) > window
            || nearby
                .iter()
                .filter(eligible)
                .any(|other| other.signature != event.signature && between(other.time_ns))
            || batch.iter().any(|other| {
                let Some(pending) = other.event.as_ref() else {
                    return false;
                };
                if pending.subject != event.subject || other.key == change.key {
                    return false;
                }
                if pending.signature != event.signature {
                    return between(pending.observed_at_ns);
                }
                // Two independent rows from the submitting source can each
                // fit this group. Withhold the association for both rows.
                other.mutation.source_id.as_deref() == Some(source)
                    && end
                        .max(pending.observed_at_ns)
                        .abs_diff(start.min(pending.observed_at_ns))
                        <= window
            })
        {
            return None;
        }
        Some(key)
    }

    pub(super) fn remember(&mut self, change: &PreparedMutation<'a>, key: Hash) {
        let (Some(event), Some(source), Some(row)) = (
            &change.event,
            change.mutation.source_id.as_deref(),
            change.mutation.row.row.as_deref(),
        ) else {
            return;
        };
        let nearby = self.by_subject.entry(event.subject).or_default();
        if let Some(known) = nearby
            .iter()
            .find(|observation| observation.canonical_key == key && observation.source_id == source)
        {
            if known.source_key == change.key {
                // A later change to the same observation can fill in its raw
                // payload. Preserve the original time, source and assignment.
                self.pending.push((event.subject, known.clone(), row));
            }
            return;
        }
        let observation = IndexedObservation {
            source_id: source.to_owned(),
            source_key: change.key,
            canonical_key: key,
            signature: event.signature,
            time_ns: event.observed_at_ns,
        };
        nearby.push(observation.clone());
        self.pending.push((event.subject, observation, row));
    }

    pub(super) async fn save(&self, conn: &mut PgConnection) -> Result<(), StoreError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let mut source_ids = Vec::new();
        let mut source_keys = Vec::new();
        let mut canonical_keys = Vec::new();
        let mut subjects = Vec::new();
        let mut signatures = Vec::new();
        let mut times = Vec::new();
        let mut payloads = Vec::new();
        for (subject, event, payload) in &self.pending {
            source_ids.push(event.source_id.as_str());
            source_keys.push(event.source_key.as_slice());
            canonical_keys.push(event.canonical_key.as_slice());
            subjects.push(subject.as_slice());
            signatures.push(event.signature.as_slice());
            times.push(event.time_ns);
            payloads.push(*payload);
        }
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.event_observations
                 (source_id, source_key, canonical_key, subject, signature, observed_at_ns, source_row)
             SELECT DISTINCT ON (source_id, source_key)
                 source_id, source_key, canonical_key, subject, signature, observed_at_ns, source_row
             FROM UNNEST($1::text[], $2::bytea[], $3::bytea[], $4::bytea[],
                         $5::bytea[], $6::bigint[], $7::text[]) WITH ORDINALITY AS
                 batch(source_id, source_key, canonical_key, subject, signature, observed_at_ns,
                       source_row, position)
             ORDER BY source_id, source_key, position DESC
             ON CONFLICT (source_id, source_key) DO UPDATE SET source_row = EXCLUDED.source_row",
        )
        .bind(&source_ids)
        .bind(&source_keys)
        .bind(&canonical_keys)
        .bind(&subjects)
        .bind(&signatures)
        .bind(&times)
        .bind(&payloads)
        .execute(conn)
        .await?;
        Ok(())
    }
}
