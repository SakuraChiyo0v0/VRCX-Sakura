pub mod dataset;
pub use dataset::DatasetStore;

use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;
use vrcx_0_sync_protocol::{
    backup_checksum, Backup, BackupRecord, BackupSummary, ChangeRequest, ChangeResponse,
    PullResponse, Snapshot, SyncInfo, SyncRecord, MAX_SNAPSHOT_RECORDS, PROTOCOL_VERSION,
};

pub const MAX_BACKUP_BODY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
pub struct Store {
    pool: PgPool,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("Invalid dataset synchronization request: {0}")]
    InvalidDatasetRequest(&'static str),
    #[error("The dataset synchronization records failed their integrity check")]
    DatasetIntegrity,
    #[error("Synchronization epoch has changed")]
    EpochMismatch,
    #[error("The supplied cursor is newer than the current workspace")]
    CursorAhead,
    #[error("The operation ID was already used with different contents")]
    OperationReuse,
    #[error("The requested backup does not exist")]
    BackupMissing,
    #[error("The stored backup failed its integrity check")]
    BackupDamaged,
    #[error("The workspace snapshot exceeds the supported size")]
    SnapshotTooLarge,
    #[error("Synchronization data could not be serialized")]
    Codec(#[from] serde_json::Error),
    #[error("PostgreSQL synchronization operation failed")]
    Database(#[from] sqlx::Error),
}

impl StoreError {
    pub fn public_message(&self, message: &'static str) -> &'static str {
        match self {
            Self::Database(error) => {
                let sqlstate = error.as_database_error().and_then(|error| error.code());
                tracing::error!(
                    sqlstate = sqlstate.as_deref().unwrap_or("none"),
                    "{message}"
                );
            }
            _ => tracing::error!("{message}"),
        }
        message
    }
}

struct Workspace {
    identity: SyncInfo,
    current_revision: i64,
    snapshot_size: SnapshotSize,
}

#[derive(Clone, Copy)]
struct SnapshotSize {
    record_count: i32,
    bytes: i64,
}

impl SnapshotSize {
    fn verify(self) -> Result<Self, StoreError> {
        if self.record_count > MAX_SNAPSHOT_RECORDS as i32
            || self.bytes > MAX_BACKUP_BODY_BYTES as i64
        {
            return Err(StoreError::SnapshotTooLarge);
        }
        Ok(self)
    }

    fn after_change(
        self,
        key: &str,
        previous: Option<&SyncRecord>,
        memo: Option<&str>,
    ) -> Result<Self, StoreError> {
        let current_bytes = match previous {
            Some(record) => snapshot_record_bytes(key, record.memo.as_deref())?,
            None => 0,
        };
        Self {
            record_count: self.record_count + previous.is_none() as i32,
            bytes: self.bytes - current_bytes + snapshot_record_bytes(key, memo)?,
        }
        .verify()
    }
}

fn snapshot_record_bytes(key: &str, memo: Option<&str>) -> Result<i64, StoreError> {
    // Reserve up to 80 bytes for field names, separators and the revision's decimal digits.
    Ok((serde_json::to_vec(key)?.len() + serde_json::to_vec(&memo)?.len() + 80) as i64)
}

impl Store {
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn probe(&self) -> Result<Option<SyncInfo>, StoreError> {
        let exists: bool = sqlx::query_scalar(
            "SELECT pg_catalog.to_regclass('vrcx_sakura_sync.workspace') IS NOT NULL",
        )
        .fetch_one(&self.pool)
        .await?;
        if exists {
            self.info().await.map(Some)
        } else {
            Ok(None)
        }
    }

    pub async fn new(pool: PgPool) -> Result<Self, StoreError> {
        let store = Self::from_pool(pool);
        store.initialize().await?;
        Ok(store)
    }

    pub async fn initialize(&self) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;
        // Concurrent service starts must not race PostgreSQL catalog writes or workspace creation.
        sqlx::query("SELECT pg_advisory_xact_lock(214373026410102::bigint)")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO vrcx_sakura_sync.workspace(singleton, workspace_id, epoch)
             VALUES (true, $1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(uuid())
        .bind(uuid())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn rotate_epoch(&self) -> Result<(), StoreError> {
        sqlx::query("UPDATE vrcx_sakura_sync.workspace SET epoch = $1 WHERE singleton")
            .bind(uuid())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn info(&self) -> Result<SyncInfo, StoreError> {
        let mut conn = self.pool.acquire().await?;
        Ok(read_workspace(&mut conn, None).await?.identity)
    }

    pub async fn push(
        &self,
        epoch: &str,
        request: ChangeRequest,
    ) -> Result<ChangeResponse, StoreError> {
        let request_hash: [u8; 32] = Sha256::digest(serde_json::to_vec(&request)?).into();
        let mut tx = self.pool.begin().await?;
        // This row lock remains held until commit and serializes allocation in the workspace.
        let workspace = read_workspace(&mut tx, Some(WorkspaceLock::Writer)).await?;
        workspace.verify_epoch(epoch)?;
        let prior = sqlx::query(
            "SELECT request_sha256, outcome FROM vrcx_sakura_sync.receipts WHERE operation_id = $1",
        )
        .bind(&request.operation_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(prior) = prior {
            if prior.try_get::<Vec<u8>, _>("request_sha256")? != request_hash {
                return Err(StoreError::OperationReuse);
            }
            let outcome = prior.try_get::<sqlx::types::Json<ChangeResponse>, _>("outcome")?;
            tx.commit().await?;
            return Ok(outcome.0);
        }

        let current = sqlx::query(
            "SELECT entity_key, memo, revision FROM vrcx_sakura_sync.records WHERE entity_key = $1",
        )
        .bind(&request.key)
        .fetch_optional(&mut *tx)
        .await?
        .map(|row| read_record(&row))
        .transpose()?;
        let outcome =
            if current.as_ref().map_or(0, |record| record.revision) != request.base_revision {
                ChangeResponse::Conflict { record: current }
            } else {
                let size = workspace.snapshot_size.after_change(
                    &request.key,
                    current.as_ref(),
                    request.memo.as_deref(),
                )?;
                ChangeResponse::Applied {
                    record: apply_change(&mut tx, request.key, request.memo, size).await?,
                }
            };
        sqlx::query(
            "INSERT INTO vrcx_sakura_sync.receipts(operation_id, request_sha256, outcome)
             VALUES ($1, $2, $3)",
        )
        .bind(request.operation_id)
        .bind(&request_hash[..])
        .bind(sqlx::types::Json(&outcome))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(outcome)
    }

    pub async fn pull(
        &self,
        epoch: &str,
        after: i64,
        limit: u32,
    ) -> Result<PullResponse, StoreError> {
        let mut tx = self.read_transaction().await?;
        let workspace = read_workspace(&mut tx, None).await?;
        workspace.verify_epoch(epoch)?;
        if after > workspace.current_revision {
            return Err(StoreError::CursorAhead);
        }
        let rows = sqlx::query(
            "SELECT entity_key, memo, revision FROM vrcx_sakura_sync.changes
             WHERE revision > $1 AND revision <= $2 ORDER BY revision LIMIT $3",
        )
        .bind(after)
        .bind(workspace.current_revision)
        .bind(i64::from(limit))
        .fetch_all(&mut *tx)
        .await?;
        let changes = rows
            .iter()
            .map(read_record)
            .collect::<Result<Vec<_>, _>>()?;
        let next_cursor = changes.last().map_or(after, |record| record.revision);
        tx.commit().await?;
        Ok(PullResponse {
            changes,
            next_cursor,
        })
    }

    pub async fn snapshot(&self, epoch: &str) -> Result<Snapshot, StoreError> {
        let mut tx = self.read_transaction().await?;
        let workspace = read_workspace(&mut tx, None).await?;
        workspace.verify_epoch(epoch)?;
        workspace.snapshot_size.verify()?;
        let rows = sqlx::query(
            "SELECT entity_key, memo, revision FROM vrcx_sakura_sync.records ORDER BY entity_key",
        )
        .fetch_all(&mut *tx)
        .await?;
        let records = rows
            .iter()
            .map(read_record)
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit().await?;
        Ok(Snapshot {
            cursor: workspace.current_revision,
            records,
        })
    }

    pub async fn create_backup(
        &self,
        epoch: &str,
        mut records: Vec<BackupRecord>,
    ) -> Result<BackupSummary, StoreError> {
        use chrono::SecondsFormat;
        if records.len() > MAX_SNAPSHOT_RECORDS
            || serde_json::to_vec(&records)?.len() > MAX_BACKUP_BODY_BYTES
        {
            return Err(StoreError::SnapshotTooLarge);
        }
        let mut tx = self.pool.begin().await?;
        read_workspace(&mut tx, Some(WorkspaceLock::EpochGuard))
            .await?
            .verify_epoch(epoch)?;
        records.sort_by(|left, right| left.key.cmp(&right.key));
        let sha256 = backup_checksum(&records)?;
        let id = uuid();
        let created_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let count = records.len() as i32;
        sqlx::query(
            "INSERT INTO vrcx_sakura_sync.backups(id, created_at, record_count, sha256, records)
             VALUES ($1, $2::text::timestamptz, $3, $4, $5)",
        )
        .bind(&id)
        .bind(&created_at)
        .bind(count)
        .bind(&sha256)
        .bind(sqlx::types::Json(&records))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(BackupSummary {
            id,
            created_at,
            record_count: count as u32,
            sha256,
        })
    }

    pub async fn list_backups(&self, epoch: &str) -> Result<Vec<BackupSummary>, StoreError> {
        let mut tx = self.read_transaction().await?;
        read_workspace(&mut tx, None).await?.verify_epoch(epoch)?;
        let rows = sqlx::query(
            "SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')
                 AS created_at, record_count, sha256
             FROM vrcx_sakura_sync.backups ORDER BY created_at DESC, id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let results = rows
            .iter()
            .map(read_backup_summary)
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit().await?;
        Ok(results)
    }

    pub async fn backup(&self, epoch: &str, id: &str) -> Result<Backup, StoreError> {
        let mut tx = self.read_transaction().await?;
        read_workspace(&mut tx, None).await?.verify_epoch(epoch)?;
        let row = sqlx::query(
            "SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')
                 AS created_at, record_count, sha256, records
             FROM vrcx_sakura_sync.backups WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::BackupMissing)?;
        let summary = read_backup_summary(&row)?;
        let records = row
            .try_get::<sqlx::types::Json<Vec<BackupRecord>>, _>("records")?
            .0;
        if records.len() != summary.record_count as usize
            || backup_checksum(&records)? != summary.sha256
        {
            return Err(StoreError::BackupDamaged);
        }
        tx.commit().await?;
        Ok(Backup { summary, records })
    }

    async fn read_transaction(&self) -> Result<Transaction<'_, Postgres>, StoreError> {
        let mut tx = self.pool.begin().await?;
        // Snapshot and cursor are observed in the same PostgreSQL snapshot, as is the epoch.
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }
}

async fn apply_change(
    conn: &mut PgConnection,
    key: String,
    memo: Option<String>,
    snapshot_size: SnapshotSize,
) -> Result<SyncRecord, StoreError> {
    let revision: i64 = sqlx::query_scalar(
        "UPDATE vrcx_sakura_sync.workspace
         SET current_revision = current_revision + 1, snapshot_record_count = $1, snapshot_bytes = $2
         WHERE singleton RETURNING current_revision",
    )
    .bind(snapshot_size.record_count)
    .bind(snapshot_size.bytes)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO vrcx_sakura_sync.records(entity_key, memo, revision) VALUES ($1, $2, $3)
         ON CONFLICT (entity_key) DO UPDATE SET memo = EXCLUDED.memo, revision = EXCLUDED.revision",
    )
    .bind(&key)
    .bind(&memo)
    .bind(revision)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO vrcx_sakura_sync.changes(revision, entity_key, memo) VALUES ($1, $2, $3)",
    )
    .bind(revision)
    .bind(&key)
    .bind(&memo)
    .execute(&mut *conn)
    .await?;
    Ok(SyncRecord {
        key,
        memo,
        revision,
    })
}

enum WorkspaceLock {
    Writer,
    EpochGuard,
}

async fn read_workspace(
    conn: &mut PgConnection,
    lock: Option<WorkspaceLock>,
) -> Result<Workspace, StoreError> {
    let statement = match lock {
        Some(WorkspaceLock::Writer) =>
            "SELECT workspace_id, epoch, current_revision, snapshot_record_count, snapshot_bytes FROM vrcx_sakura_sync.workspace WHERE singleton FOR UPDATE",
        Some(WorkspaceLock::EpochGuard) =>
            "SELECT workspace_id, epoch, current_revision, snapshot_record_count, snapshot_bytes FROM vrcx_sakura_sync.workspace WHERE singleton FOR SHARE",
        None =>
            "SELECT workspace_id, epoch, current_revision, snapshot_record_count, snapshot_bytes FROM vrcx_sakura_sync.workspace WHERE singleton",
    };
    let row = sqlx::query(statement).fetch_one(conn).await?;
    Ok(Workspace {
        identity: SyncInfo {
            protocol_version: PROTOCOL_VERSION,
            workspace_id: row.try_get("workspace_id")?,
            epoch: row.try_get("epoch")?,
        },
        current_revision: row.try_get("current_revision")?,
        snapshot_size: SnapshotSize {
            record_count: row.try_get("snapshot_record_count")?,
            bytes: row.try_get("snapshot_bytes")?,
        },
    })
}

impl Workspace {
    fn verify_epoch(&self, epoch: &str) -> Result<(), StoreError> {
        if self.identity.epoch != epoch {
            return Err(StoreError::EpochMismatch);
        }
        Ok(())
    }
}

fn read_record(row: &sqlx::postgres::PgRow) -> Result<SyncRecord, sqlx::Error> {
    Ok(SyncRecord {
        key: row.try_get("entity_key")?,
        memo: row.try_get("memo")?,
        revision: row.try_get("revision")?,
    })
}

fn read_backup_summary(row: &sqlx::postgres::PgRow) -> Result<BackupSummary, sqlx::Error> {
    let record_count: i32 = row.try_get("record_count")?;
    Ok(BackupSummary {
        id: row.try_get("id")?,
        created_at: row.try_get("created_at")?,
        record_count: record_count as u32,
        sha256: row.try_get("sha256")?,
    })
}

fn uuid() -> String {
    Uuid::new_v4().to_string()
}
