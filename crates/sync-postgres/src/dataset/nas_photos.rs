use super::{verify_workspace, DatasetStore, StoreError, WorkspaceLock};
use serde_json::Value;
use sqlx::{Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type Versions = HashMap<String, (i64, i64, String)>;
pub type Months = BTreeMap<String, i64>;
#[derive(Clone, PartialEq)]
pub struct Revision {
    months: BTreeMap<String, (i64, i64)>,
    missing_changed: i64,
}

pub struct Snapshot {
    pub revision: Revision,
    pub rows: Vec<Value>,
    pub missing: BTreeSet<String>,
}

// A transaction-scoped lock also releases on cancellation or connection loss.
pub struct DirectoryCheck {
    tx: Transaction<'static, Postgres>,
    workspace: String,
    source: String,
    pub previous: Months,
    pub missing: BTreeSet<String>,
    pub full: bool,
}

async fn installed(tx: &mut Transaction<'_, Postgres>) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT to_regclass('vrcx_sakura_dataset.nas_photo_metadata') IS NOT NULL",
    )
    .fetch_one(&mut **tx)
    .await?)
}

async fn checkpoints(tx: &mut Transaction<'_, Postgres>) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(has_table_privilege(to_regclass('vrcx_sakura_dataset.nas_photo_scan'),'SELECT'),false)",
    ).fetch_one(&mut **tx).await?)
}

impl DirectoryCheck {
    pub async fn finish(mut self, months: &Months) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO vrcx_sakura_dataset.nas_photo_scan AS s
            (workspace,source_id,months,missing,full_at,changed_at,checked_at)
            VALUES($1,$2,$3,$4,now(),now(),now())
            ON CONFLICT(workspace, source_id) DO UPDATE SET
            months=excluded.months, missing=excluded.missing, checked_at=now(),
            full_at=CASE WHEN $5 THEN now() ELSE s.full_at END,
            changed_at=CASE WHEN s.missing IS DISTINCT FROM excluded.missing THEN now() ELSE s.changed_at END")
            .bind(&self.workspace).bind(&self.source).bind(sqlx::types::Json(months))
            .bind(sqlx::types::Json(&self.missing)).bind(self.full)
            .execute(&mut *self.tx).await?;
        self.tx.commit().await?;
        Ok(())
    }
}

impl DatasetStore {
    pub async fn nas_photo_count(&self, workspace: &str, source: &str) -> Result<i64, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(0);
        }
        let n=sqlx::query_scalar("SELECT count(*) FROM vrcx_sakura_dataset.nas_photo_metadata WHERE workspace=$1 AND source_id=$2").bind(workspace).bind(source).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(n)
    }

    // Count and rows belong to one repeatable-read snapshot. No schema
    // changes or filesystem access are required for readers of older indexes.
    pub async fn nas_photo_snapshot(
        &self,
        workspace: &str,
        source: &str,
        previous: Option<Revision>,
    ) -> Result<Option<Snapshot>, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(None);
        }
        // A new photo should not cause every desktop to download the entire
        // history. Group by directory, independent of the capture timestamp.
        let versions = sqlx::query_as::<_, (String, i64, i64)>(
            "SELECT split_part(relative_path,'/',1),count(*),
                    (extract(epoch FROM max(updated_at))*1000000)::bigint
             FROM vrcx_sakura_dataset.nas_photo_metadata
             WHERE workspace=$1 AND source_id=$2 GROUP BY 1",
        )
        .bind(workspace)
        .bind(source)
        .fetch_all(&mut *tx)
        .await?;
        if versions.is_empty() {
            return Ok(None);
        }
        let months = versions
            .into_iter()
            .map(|(dir, count, stamp)| (dir, (count, stamp)))
            .collect();
        let (changed, missing) = if checkpoints(&mut tx).await? {
            sqlx::query_as::<_, (i64, sqlx::types::Json<BTreeSet<String>>)>(
                "SELECT (extract(epoch FROM changed_at)*1000000)::bigint, missing
                 FROM vrcx_sakura_dataset.nas_photo_scan WHERE workspace=$1 AND source_id=$2",
            )
            .bind(workspace)
            .bind(source)
            .fetch_optional(&mut *tx)
            .await?
            .map(|(stamp, paths)| (stamp, paths.0))
            .unwrap_or_default()
        } else {
            Default::default()
        };
        let revision = Revision {
            months,
            missing_changed: changed,
        };
        if previous.as_ref() == Some(&revision) {
            return Ok(None);
        }
        // A previously missing file can return without changing its metadata.
        let changed_months = previous.filter(|p| p.missing_changed == changed).map(|p| {
            revision
                .months
                .iter()
                .filter(|(name, v)| p.months.get(*name) != Some(*v))
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        });
        let rows = sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(photo) FROM (
              SELECT relative_path,bytes,modified_ms,captured_ms,width,height,world_id,world_name,
                     author_id,avatar_id,player_ids,inferred,metadata_status
              FROM vrcx_sakura_dataset.nas_photo_metadata WHERE workspace=$1 AND source_id=$2
               AND ($3::text[] IS NULL OR split_part(relative_path,'/',1)=ANY($3))
             ) photo",
        )
        .bind(workspace)
        .bind(source)
        .bind(changed_months)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(Snapshot {
            revision,
            rows,
            missing,
        }))
    }

    pub async fn begin_nas_check(
        &self,
        workspace: &str,
        source: &str,
    ) -> Result<Option<DirectoryCheck>, StoreError> {
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(None);
        }
        let eligible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM vrcx_sakura_dataset.nas_photo_metadata WHERE workspace=$1 AND source_id=$2)
             AND has_table_privilege('vrcx_sakura_dataset.nas_photo_metadata','INSERT')
             AND has_table_privilege('vrcx_sakura_dataset.nas_photo_metadata','UPDATE')")
            .bind(workspace).bind(source).fetch_one(&mut *tx).await?;
        if !eligible {
            return Ok(None);
        }
        let acquired: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtext($1),hashtext($2))")
                .bind(workspace)
                .bind(source)
                .fetch_one(&mut *tx)
                .await?;
        if !acquired {
            return Ok(None);
        }
        if !checkpoints(&mut tx).await? {
            sqlx::query("CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.nas_photo_scan (
                workspace text NOT NULL, source_id text NOT NULL, months jsonb NOT NULL,
                missing jsonb NOT NULL, full_at timestamptz NOT NULL, changed_at timestamptz NOT NULL, checked_at timestamptz NOT NULL,
                PRIMARY KEY(workspace,source_id))").execute(&mut *tx).await?;
        }
        let row = sqlx::query(
            "SELECT months,missing,full_at < now()-interval '15 minutes' AS due,
            checked_at > now()-interval '20 seconds' AS recent
            FROM vrcx_sakura_dataset.nas_photo_scan WHERE workspace=$1 AND source_id=$2",
        )
        .bind(workspace)
        .bind(source)
        .fetch_optional(&mut *tx)
        .await?;
        let (previous, missing, full) = match row {
            Some(r) if r.try_get::<bool, _>("recent")? => return Ok(None),
            Some(r) => (
                r.try_get::<sqlx::types::Json<Months>, _>("months")?.0,
                r.try_get::<sqlx::types::Json<BTreeSet<String>>, _>("missing")?
                    .0,
                r.try_get::<bool, _>("due")?,
            ),
            None => (Months::new(), BTreeSet::new(), true),
        };
        Ok(Some(DirectoryCheck {
            tx,
            workspace: workspace.into(),
            source: source.into(),
            previous,
            missing,
            full,
        }))
    }

    pub async fn nas_photo_versions(
        &self,
        workspace: &str,
        source: &str,
    ) -> Result<Versions, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(HashMap::new());
        }
        let rows=sqlx::query_as::<_,(String,i64,i64,String)>("SELECT relative_path,modified_ms,bytes,fingerprint FROM vrcx_sakura_dataset.nas_photo_metadata WHERE workspace=$1 AND source_id=$2")
        .bind(workspace).bind(source).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|(p, m, n, h)| (p, (m, n, h)))
            .collect())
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
            WHERE old.modified_ms < excluded.modified_ms OR (old.modified_ms=excluded.modified_ms AND old.fingerprint<>excluded.fingerprint
            AND (old.bytes<>excluded.bytes OR old.metadata_status<>'parsed' OR excluded.metadata_status='parsed'))")
            .bind(workspace).bind(source).bind(sqlx::types::Json(batch)).execute(&mut *tx).await?.rows_affected();
        }
        if !active() {
            return Err(StoreError::EpochMismatch);
        }
        tx.commit().await?;
        Ok(count)
    }
}
