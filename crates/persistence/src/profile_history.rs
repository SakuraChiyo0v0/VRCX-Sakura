use serde_json::Value;
use vrcx_0_contracts::profile_history::{
    ProfileFieldObservation, ProfileHistoryCursor, ProfileHistoryEntry, ProfileHistoryPage,
    ProfileHistoryQuery,
};

use crate::common::{row_i64, row_string, ParamsBuilder};
use crate::realtime::{ensure_realtime_tables, normalize_user_table_prefix};
use crate::{DatabaseService, Error, Result};
use vrcx_0_core::OwnerId;
use vrcx_0_sync_protocol::dataset::collection::automatic_profile_field;

#[cfg(test)]
mod tests;

const PAGE_SIZE: usize = 40;
pub use vrcx_0_sync_protocol::dataset::event::PROFILE_HISTORY_SUFFIX as HISTORY_SUFFIX;

// Older clients already exclude this namespace from local export. The sync
// adapter recognizes the history table explicitly once uploads are authorized.
pub(crate) const TABLE_PREFIX: &str = "dataset_sync_";
pub const STATE_SUFFIX: &str = "_profile_field_state";

pub(crate) fn ensure_history_table(db: &DatabaseService, prefix: &str) -> Result<()> {
    db.ensure_schema_once(&format!("profile-field-history:{prefix}"), || {
        let table = format!("{TABLE_PREFIX}{prefix}{HISTORY_SUFFIX}");
        db.execute_non_query(
            &format!(
                "CREATE TABLE IF NOT EXISTS {table} (
                id INTEGER PRIMARY KEY, user_id TEXT NOT NULL,
                field TEXT NOT NULL, created_at TEXT NOT NULL,
                previous_value TEXT NOT NULL, value TEXT NOT NULL,
                prior_observed_at TEXT NOT NULL
            )"
            ),
            &Default::default(),
        )?;
        db.execute_non_query(
            &format!(
                "CREATE INDEX IF NOT EXISTS {table}_user_time_idx
                ON {table} (user_id, created_at DESC, id DESC)"
            ),
            &Default::default(),
        )?;
        Ok(())
    })
}

pub fn observe_profile_fields(
    db: &DatabaseService,
    owner: &OwnerId,
    observation: &ProfileFieldObservation,
) -> Result<()> {
    if owner.is_empty() || observation.fields.is_empty() {
        return Ok(());
    }
    let prefix = normalize_user_table_prefix(owner.as_str())?;
    crate::collection_mode::ensure_table(db)?;
    ensure_history_table(db, &prefix)?;
    let table = format!("{TABLE_PREFIX}{prefix}{STATE_SUFFIX}");
    db.ensure_schema_once(&format!("profile-field-state:{prefix}"), || {
        db.execute_non_query(
            &format!(
                "CREATE TABLE IF NOT EXISTS {table} (
                user_id TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL,
                observed_at TEXT NOT NULL, PRIMARY KEY (user_id, field)
            ) WITHOUT ROWID"
            ),
            &Default::default(),
        )?;
        Ok(())
    })?;
    db.write_transaction(|tx| {
        for (field, value) in &observation.fields {
            let value = serde_json::to_string(value)?;
            let params = ParamsBuilder::new()
                .set("user", observation.user_id.as_str())
                .set("field", field.as_str())
                .set("now", observation.observed_at.as_str())
                .set("value", value.as_str())
                .build();
            let rows = tx.execute(
                &format!("SELECT value, observed_at FROM {table} WHERE user_id = @user AND field = @field"),
                &ParamsBuilder::new().set("user", observation.user_id.as_str()).set("field", field.as_str()).build(),
            )?;
            if let Some(previous) = rows.first() {
                let last_seen = row_string(previous, 1);
                if last_seen >= observation.observed_at {
                    continue;
                }
                let old = row_string(previous, 0);
                // Keep the comparison point fresh even when NAS owns the history.
                if old != value
                    && (observation.user_id == owner.as_str()
                        || !automatic_profile_field(field.as_str())
                        || crate::collection_mode::can_compare_profile_in(tx, &prefix, &last_seen)?)
                {
                    let mut change = params.clone();
                    change.insert("@old".into(), old.into());
                    change.insert("@prior".into(), last_seen.into());
                    tx.execute_non_query(
                        &format!("INSERT INTO {TABLE_PREFIX}{prefix}{HISTORY_SUFFIX} (user_id, field, created_at, previous_value, value, prior_observed_at)
                            VALUES (@user, @field, @now, @old, @value, @prior)"),
                        &change,
                    )?;
                }
            }
            tx.execute_non_query(
                &format!("INSERT INTO {table} (user_id, field, value, observed_at)
                    VALUES (@user, @field, @value, @now)
                    ON CONFLICT (user_id, field) DO UPDATE SET value = excluded.value, observed_at = excluded.observed_at"),
                &params,
            )?;
        }
        Ok(())
    })
}

pub fn query_profile_history(
    db: &DatabaseService,
    owner: &OwnerId,
    query: ProfileHistoryQuery,
) -> Result<ProfileHistoryPage> {
    if owner.is_empty() || owner.as_str() != query.expected_owner_user_id {
        return Err(Error::InvalidData("The active account changed.".into()));
    }
    if query.fields.is_empty() {
        return Ok(ProfileHistoryPage {
            entries: Vec::new(),
            next_cursor: None,
        });
    }
    let prefix = normalize_user_table_prefix(owner.as_str())?;
    ensure_realtime_tables(db, &prefix)?;
    ensure_history_table(db, &prefix)?;

    // Older sources only know when they first observed the new value.
    let mut sources = vec![format!(
        "SELECT id, created_at, 6 AS source, field, previous_value, value, prior_observed_at
         FROM {TABLE_PREFIX}{prefix}{HISTORY_SUFFIX} WHERE user_id = @user"
    )];
    if query.target_user_id == owner.as_str() {
        sources.push(format!(
            "SELECT id, created_at, 5, field,
                CASE WHEN previous_value <> '' OR EXISTS (
                    SELECT 1 FROM {prefix}_self_profile_log older
                    WHERE older.field = log.field AND (older.created_at,older.id) < (log.created_at,log.id)
                ) THEN json_quote(previous_value) END, json_quote(value), NULL
             FROM {prefix}_self_profile_log log"
        ));
    } else {
        // Upstream v18 also stored links on bio rows. Do not reference
        // absent columns or let invalid legacy JSON break the entire page.
        if query.fields.contains(&vrcx_0_contracts::profile_history::ProfileHistoryField::BioLinks)
            && !db.execute(
                "SELECT 1 FROM pragma_table_info(@table) WHERE name IN ('bio_links','previous_bio_links') GROUP BY 1 HAVING COUNT(*)=2",
                &ParamsBuilder::new().set("table",format!("{prefix}_feed_bio")).build(),
            )?.is_empty()
        {
            sources.push(format!(
                "SELECT id, created_at, 7, 'bioLinks', old_links, links, NULL FROM (
                    SELECT id,created_at,
                        CASE WHEN json_valid(previous_bio_links) THEN json(previous_bio_links) END AS old_links,
                        CASE WHEN json_valid(bio_links) THEN json(bio_links) END AS links
                    FROM {prefix}_feed_bio WHERE user_id = @user
                ) legacy
                WHERE json_type(links)='array' AND json_type(old_links)='array'
                  AND old_links <> links AND NOT EXISTS (
                    SELECT 1 FROM {TABLE_PREFIX}{prefix}{HISTORY_SUFFIX} recent
                    WHERE recent.user_id=@user AND recent.field='bioLinks'
                      AND julianday(recent.created_at)=julianday(legacy.created_at)
                      AND recent.value=legacy.links AND recent.previous_value=legacy.old_links
                )"
            ));
        }
        sources.extend([
            format!("SELECT id, created_at, 4, 'bio', json_quote(previous_bio), json_quote(bio), NULL
                FROM {prefix}_feed_bio WHERE user_id = @user AND bio IS NOT NULL AND previous_bio IS NOT bio"),
            format!("SELECT id, created_at, 3, 'displayName', json_quote(previous_display_name), json_quote(display_name), NULL
                FROM {prefix}_friend_log_history WHERE user_id = @user AND type = 'DisplayName'
                AND display_name IS NOT previous_display_name"),
            format!("SELECT id, created_at, 2, 'status', json_quote(previous_status), json_quote(status), NULL
                FROM {prefix}_feed_status WHERE user_id = @user AND status IS NOT previous_status"),
            format!("SELECT id, created_at, 1, 'statusDescription', json_quote(previous_status_description), json_quote(status_description), NULL
                FROM {prefix}_feed_status WHERE user_id = @user AND status_description IS NOT previous_status_description"),
            format!("SELECT id, created_at, 0, 'avatar', json_quote(previous_current_avatar_image_url), json_quote(current_avatar_image_url), NULL
                FROM {prefix}_feed_avatar WHERE user_id = @user AND current_avatar_image_url IS NOT previous_current_avatar_image_url"),
        ]);
    }
    let mut params = ParamsBuilder::new()
        .set("user", query.target_user_id)
        .set("limit", (PAGE_SIZE + 1) as i64)
        .set("fields", serde_json::to_string(&query.fields)?);
    let mut page_filter = "";
    if let Some(cursor) = query.cursor {
        let row_id = cursor
            .row_id
            .parse::<i64>()
            .map_err(|_| Error::InvalidData("Invalid history cursor.".into()))?;
        params = params
            .set("date", cursor.observed_at)
            .set("source", i64::from(cursor.source))
            .set("id", row_id);
        page_filter = "AND (julianday(created_at), source, id) < (julianday(@date), @source, @id)";
    }
    let sql = format!(
        "WITH history(id, created_at, source, field, previous_value, value, prior_observed_at) AS ({})
         SELECT id, created_at, source, field, previous_value, value, prior_observed_at FROM history
         WHERE field IN (SELECT value FROM json_each(@fields))
           AND julianday(created_at) IS NOT NULL {page_filter}
         ORDER BY julianday(created_at) DESC, source DESC, id DESC LIMIT @limit",
        sources.join(" UNION ALL ")
    );
    let rows = db.execute(&sql, &params.build())?;
    let next_cursor = (rows.len() > PAGE_SIZE).then(|| cursor_from_row(&rows[PAGE_SIZE - 1]));
    let entries: Vec<_> = rows
        .into_iter()
        .take(PAGE_SIZE)
        .filter_map(|row| {
            let field = serde_json::from_value(Value::String(row_string(&row, 3))).ok()?;
            let before = row
                .get(4)
                .and_then(Value::as_str)
                .filter(|value| *value != "null")
                .map(str::to_owned);
            let after = row.get(5).and_then(Value::as_str)?.to_owned();
            Some(ProfileHistoryEntry {
                cursor: cursor_from_row(&row),
                field,
                before,
                after,
                prior_observed_at: row.get(6).and_then(Value::as_str).map(str::to_owned),
            })
        })
        .collect();
    Ok(ProfileHistoryPage {
        entries,
        next_cursor,
    })
}

fn cursor_from_row(row: &[Value]) -> ProfileHistoryCursor {
    ProfileHistoryCursor {
        row_id: row_i64(row, 0).to_string(),
        observed_at: row_string(row, 1),
        source: row_i64(row, 2) as u8,
    }
}
