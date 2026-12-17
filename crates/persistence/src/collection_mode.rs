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
        crate::dataset::standby::ensure_schema(db)?;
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
    db.write_transaction(|tx| {
        let args = ParamsBuilder::new().set("prefix", prefix).build();
        tx.execute_non_query(statement, &args)?;
        if !managed {
            tx.execute_non_query(
                "UPDATE dataset_sync_standby_source SET active=0 WHERE account_prefix=@prefix AND active=1",
                &args,
            )?;
        }
        Ok(())
    })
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
    // A desktop can compare bios it has actually seen during this assignment.
    // Keep the older cached value display-only, including after handoff.
    Ok(db
        .execute(
            &format!("{INVALID_BASELINE} AND NOT EXISTS (
                SELECT 1 FROM dataset_sync_standby_source
                WHERE account_prefix=@prefix AND active=1 AND julianday(@previous)>=julianday(started_at))"),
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
