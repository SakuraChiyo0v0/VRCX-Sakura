//! Local write policy, excluded from dataset export and cloud backups by the
//! dataset_sync_ namespace. Remote imports use the dataset codec directly.
use crate::common::ParamsBuilder;
use crate::database::DatabaseWriteTransaction;
use crate::realtime::normalize_user_table_prefix;
use crate::{DatabaseService, Result};

const SELECT: &str = "SELECT 1 FROM dataset_sync_collection_mode
                       WHERE account_prefix = @prefix AND resumed_at IS NULL";
// Keep stale profile data available for display. The first fresh observation
// after handoff becomes the baseline instead of replaying the NAS interval.
const INVALID_BASELINE: &str = "SELECT 1 FROM dataset_sync_collection_mode
    WHERE account_prefix = @prefix AND (resumed_at IS NULL OR
           julianday(@previous) IS NULL OR julianday(@previous) < julianday(resumed_at))";

pub(crate) fn ensure_table(db: &DatabaseService) -> Result<()> {
    db.ensure_schema_once("dataset_sync_collection_mode", || {
        db.execute_non_query(
            "CREATE TABLE IF NOT EXISTS dataset_sync_collection_mode (
                account_prefix TEXT PRIMARY KEY COLLATE NOCASE,
                resumed_at TEXT
             ) WITHOUT ROWID",
            &Default::default(),
        )?;
        Ok(())
    })
}

/// Disable local automatic friend history without changing feed preferences.
/// The collector also uses this while it is waiting for authorization.
pub fn set_managed(db: &DatabaseService, owner: &str, managed: bool) -> Result<()> {
    let prefix = normalize_user_table_prefix(owner)?;
    ensure_table(db)?;
    let statement = if managed {
        "INSERT INTO dataset_sync_collection_mode(account_prefix) VALUES (@prefix)
         ON CONFLICT(account_prefix) DO UPDATE SET resumed_at = NULL WHERE resumed_at IS NOT NULL"
    } else {
        "UPDATE dataset_sync_collection_mode SET resumed_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
           WHERE account_prefix = @prefix AND resumed_at IS NULL"
    };
    db.execute_non_query(
        statement,
        &ParamsBuilder::new().set("prefix", prefix).build(),
    )?;
    Ok(())
}

pub fn is_managed(db: &DatabaseService, owner: &str) -> Result<bool> {
    let prefix = normalize_user_table_prefix(owner)?;
    ensure_table(db)?;
    Ok(!db
        .execute(SELECT, &ParamsBuilder::new().set("prefix", prefix).build())?
        .is_empty())
}

/// Serialize the decision with the write, including a batch queued before handoff.
pub(crate) fn managed_in(tx: &mut DatabaseWriteTransaction<'_>, prefix: &str) -> Result<bool> {
    Ok(!tx
        .execute(SELECT, &ParamsBuilder::new().set("prefix", prefix).build())?
        .is_empty())
}

pub(crate) fn can_compare_profile(
    db: &DatabaseService,
    prefix: &str,
    previous: &str,
) -> Result<bool> {
    ensure_table(db)?;
    Ok(db
        .execute(
            INVALID_BASELINE,
            &ParamsBuilder::new()
                .set("prefix", prefix)
                .set("previous", previous)
                .build(),
        )?
        .is_empty())
}

pub(crate) fn can_compare_profile_in(
    tx: &mut DatabaseWriteTransaction<'_>,
    prefix: &str,
    previous: &str,
) -> Result<bool> {
    Ok(tx
        .execute(
            INVALID_BASELINE,
            &ParamsBuilder::new()
                .set("prefix", prefix)
                .set("previous", previous)
                .build(),
        )?
        .is_empty())
}
