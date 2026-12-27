use super::{verify_workspace, DatasetStore, StoreError, WorkspaceLock};
use serde_json::Value;
use std::collections::HashMap;

impl DatasetStore {
    pub async fn nas_photo_count(&self, workspace: &str, source: &str) -> Result<i64, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT to_regclass('vrcx_sakura_dataset.nas_photo_metadata') IS NOT NULL",
        )
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok(0);
        }
        let n=sqlx::query_scalar("SELECT count(*) FROM vrcx_sakura_dataset.nas_photo_metadata WHERE workspace=$1 AND source_id=$2").bind(workspace).bind(source).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(n)
    }

    pub async fn nas_photo_versions(
        &self,
        workspace: &str,
        source: &str,
    ) -> Result<HashMap<String, (i64, String)>, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT to_regclass('vrcx_sakura_dataset.nas_photo_metadata') IS NOT NULL",
        )
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok(HashMap::new());
        }
        let rows=sqlx::query_as::<_,(String,i64,String)>("SELECT relative_path,modified_ms,fingerprint FROM vrcx_sakura_dataset.nas_photo_metadata WHERE workspace=$1 AND source_id=$2")
        .bind(workspace).bind(source).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(|(p, m, h)| (p, (m, h))).collect())
    }

    pub async fn write_nas_photos(
        &self,
        workspace: &str,
        source: &str,
        rows: &[Value],
        initialize: bool,
        active: impl Fn() -> bool,
    ) -> Result<u64, StoreError> {
        if rows.is_empty() {
            return Ok(0);
        }
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if initialize {
            sqlx::raw_sql(include_str!("nas_photos.sql"))
                .execute(&mut *tx)
                .await?;
        }
        let mut count = 0;
        for batch in rows.chunks(256) {
            if !active() {
                return Err(StoreError::EpochMismatch);
            }
            count+=sqlx::query("INSERT INTO vrcx_sakura_dataset.nas_photo_metadata AS old
            (workspace,source_id,relative_path,bytes,modified_ms,captured_ms,width,height,world_id,world_name,author_id,avatar_id,player_ids,inferred,metadata_status,fingerprint)
            SELECT $1,$2,relative_path,bytes,modified_ms,captured_ms,width,height,world_id,world_name,author_id,avatar_id,player_ids,inferred,metadata_status,fingerprint
            FROM jsonb_to_recordset($3) AS incoming(relative_path text,bytes bigint,modified_ms bigint,captured_ms bigint,width int,height int,world_id text,world_name text,author_id text,avatar_id text,player_ids text[],inferred boolean,metadata_status text,fingerprint text)
            ON CONFLICT(workspace,source_id,relative_path) DO UPDATE SET
            (bytes,modified_ms,captured_ms,width,height,world_id,world_name,author_id,avatar_id,player_ids,inferred,metadata_status,fingerprint,updated_at)=
            (excluded.bytes,excluded.modified_ms,excluded.captured_ms,excluded.width,excluded.height,excluded.world_id,excluded.world_name,excluded.author_id,excluded.avatar_id,excluded.player_ids,excluded.inferred,excluded.metadata_status,excluded.fingerprint,now())
            WHERE old.modified_ms < excluded.modified_ms OR (old.modified_ms=excluded.modified_ms AND old.bytes=excluded.bytes AND old.fingerprint<>excluded.fingerprint
            AND (old.metadata_status<>'parsed' OR excluded.metadata_status='parsed'))")
            .bind(workspace).bind(source).bind(sqlx::types::Json(batch)).execute(&mut *tx).await?.rows_affected();
        }
        if !active() {
            return Err(StoreError::EpochMismatch);
        }
        tx.commit().await?;
        Ok(count)
    }
}
