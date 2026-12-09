use std::fmt::Write;

use sha2::{Digest, Sha256};
use sqlx::{postgres::PgRow, Postgres, Row, Transaction};
use uuid::Uuid;
use vrcx_0_sync_protocol::dataset::DatasetBackupSummary;

use crate::StoreError;

use super::{decode_hash, verify_workspace, DatasetStore, Hash, WorkspaceLock};

pub const DATASET_BACKUP_CHUNK_BYTES: usize = 1024 * 1024;

pub struct DatasetBackupUpload {
    tx: Transaction<'static, Postgres>,
    id: String,
    byte_len: i64,
    chunk_count: i64,
    hash: Sha256,
}

impl DatasetBackupUpload {
    pub async fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), StoreError> {
        if !(1..=DATASET_BACKUP_CHUNK_BYTES).contains(&bytes.len()) {
            return Err(StoreError::InvalidDatasetRequest(
                "invalid backup chunk size",
            ));
        }
        let byte_len = self.byte_len.checked_add(bytes.len() as i64).ok_or(
            StoreError::InvalidDatasetRequest("backup file is too large"),
        )?;
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.backup_chunks(backup_id, chunk_index, data)
             VALUES ($1, $2, $3)",
        )
        .bind(&self.id)
        .bind(self.chunk_count)
        .bind(bytes)
        .execute(&mut *self.tx)
        .await?;
        self.byte_len = byte_len;
        self.chunk_count += 1;
        self.hash.update(bytes);
        Ok(())
    }

    /// The manifest and all chunks become visible together when this transaction commits.
    pub async fn finish(mut self) -> Result<DatasetBackupSummary, StoreError> {
        if self.chunk_count == 0 {
            return Err(StoreError::InvalidDatasetRequest(
                "an empty backup cannot be published",
            ));
        }
        let hash: Hash = self.hash.finalize().into();
        let row = sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.backups(id, created_at, total_bytes, chunk_count, sha256)
             VALUES ($1, clock_timestamp(), $2, $3, $4)
             RETURNING id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')
                AS created_at, total_bytes, sha256",
        )
        .bind(&self.id)
        .bind(self.byte_len)
        .bind(self.chunk_count)
        .bind(&hash[..])
        .fetch_one(&mut *self.tx)
        .await?;
        let summary = read_summary(&row)?;
        self.tx.commit().await?;
        Ok(summary)
    }
}

pub struct DatasetBackupDownload {
    tx: Option<Transaction<'static, Postgres>>,
    summary: DatasetBackupSummary,
    chunk_count: i64,
    next_index: i64,
    byte_len: u64,
    expected_hash: Hash,
    hash: Sha256,
}

impl DatasetBackupDownload {
    pub fn summary(&self) -> &DatasetBackupSummary {
        &self.summary
    }

    /// The last chunk is returned only after validating the complete stream.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(tx) = &mut self.tx else {
            return Ok(None);
        };
        let chunk: Vec<u8> = sqlx::query_scalar(
            "SELECT data FROM vrcx_sakura_dataset.backup_chunks WHERE backup_id = $1 AND chunk_index = $2",
        )
        .bind(&self.summary.id)
        .bind(self.next_index)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(StoreError::BackupDamaged)?;
        let byte_len = self
            .byte_len
            .checked_add(chunk.len() as u64)
            .filter(|total| *total <= self.summary.byte_len)
            .ok_or(StoreError::BackupDamaged)?;
        self.hash.update(&chunk);
        self.byte_len = byte_len;
        self.next_index += 1;
        if self.next_index == self.chunk_count {
            let tx = self.tx.take().ok_or(StoreError::BackupDamaged)?;
            let actual_hash: Hash = std::mem::take(&mut self.hash).finalize().into();
            if byte_len != self.summary.byte_len || actual_hash != self.expected_hash {
                return Err(StoreError::BackupDamaged);
            }
            tx.commit().await?;
        }
        Ok(Some(chunk))
    }
}

impl DatasetStore {
    pub async fn begin_backup(&self, workspace: &str) -> Result<DatasetBackupUpload, StoreError> {
        let mut tx = self.pool.begin().await?;
        // The shared key lock permits regular synchronization while this file streams.
        verify_workspace(&mut tx, workspace, WorkspaceLock::Backup).await?;
        Ok(DatasetBackupUpload {
            tx,
            id: Uuid::new_v4().to_string(),
            byte_len: 0,
            chunk_count: 0,
            hash: Sha256::new(),
        })
    }

    pub async fn list_backups(
        &self,
        workspace: &str,
    ) -> Result<Vec<DatasetBackupSummary>, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let rows = sqlx::query(
            "SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')
                AS created_at, total_bytes, sha256
             FROM vrcx_sakura_dataset.backups ORDER BY created_at DESC, id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let results = rows.iter().map(read_summary).collect::<Result<_, _>>()?;
        tx.commit().await?;
        Ok(results)
    }

    pub async fn open_backup(
        &self,
        workspace: &str,
        id: &str,
    ) -> Result<DatasetBackupDownload, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let row = sqlx::query(
            "SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')
                AS created_at, total_bytes, chunk_count, sha256
             FROM vrcx_sakura_dataset.backups WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::BackupMissing)?;
        let summary = read_summary(&row)?;
        Ok(DatasetBackupDownload {
            tx: Some(tx),
            summary,
            chunk_count: row.try_get("chunk_count")?,
            next_index: 0,
            byte_len: 0,
            expected_hash: decode_hash(&row, "sha256")?,
            hash: Sha256::new(),
        })
    }
}

fn read_summary(row: &PgRow) -> Result<DatasetBackupSummary, StoreError> {
    let byte_len: i64 = row.try_get("total_bytes")?;
    let mut checksum = String::with_capacity(64);
    for byte in decode_hash(row, "sha256")? {
        write!(&mut checksum, "{byte:02x}").expect("writing to a String cannot fail");
    }
    Ok(DatasetBackupSummary {
        id: row.try_get("id")?,
        created_at: row.try_get("created_at")?,
        byte_len: u64::try_from(byte_len).map_err(|_| StoreError::BackupDamaged)?,
        sha256: checksum,
    })
}
