//! Independent snapshots: large inventories never enter the user data change log.
use super::{verify_workspace, DatasetStore, StoreError, WorkspaceLock};
use sqlx::{PgConnection, Row};
mod cleanup;
pub use cleanup::{CacheCleaner, CleanupTicket};
pub use vrcx_0_asset_cache::{
    catalog::{valid_store_id, CacheSnapshot, CacheStore, StoreList, WorldMapping},
    cleanup::{CacheCleanupItem, CacheCleanupStatus},
    scan::{Inventory, PackageKind},
};
use vrcx_0_sync_protocol::dataset::collection::prefix;

const INVALID: StoreError = StoreError::InvalidDatasetRequest("invalid cache index scope");
const LIMIT: usize = 16 * 1024 * 1024;

fn validate(owner: &str, store: &str) -> Result<(), StoreError> {
    if prefix(owner).is_none() || !valid_store_id(store) {
        return Err(INVALID);
    }
    Ok(())
}

async fn installed(conn: &mut PgConnection) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT pg_catalog.to_regclass('vrcx_sakura_dataset.cache_stores') IS NOT NULL",
    )
    .fetch_one(conn)
    .await?)
}

fn summary(row: &sqlx::postgres::PgRow) -> CacheStore {
    CacheStore {
        id: row.get("store_id"),
        label: row.get("label"),
        scanned_at: row.get("scanned"),
        online: row.get("online"),
    }
}

fn parse_inventory(data: &str) -> Result<Inventory, StoreError> {
    let inventory: Inventory = serde_json::from_str(data)?;
    if !inventory.valid() {
        return Err(StoreError::DatasetIntegrity);
    }
    Ok(inventory)
}

impl DatasetStore {
    pub async fn publish_cache(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        label: &str,
        snapshot: &Inventory,
    ) -> Result<(), StoreError> {
        validate(owner, store)?;
        if label.trim().is_empty()
            || label.len() > 128
            || label.contains(['/', '\\'])
            || label.contains(char::is_control)
            || !snapshot.valid()
        {
            return Err(INVALID);
        }
        let json = serde_json::to_string(snapshot)?;
        if json.len() > LIMIT {
            return Err(StoreError::SnapshotTooLarge);
        }
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Backup).await?;
        if !installed(&mut tx).await? {
            // Several NAS workers may publish different stores for the first time together.
            sqlx::query(
                "SELECT pg_advisory_xact_lock(hashtext('vrcx_sakura_dataset.cache_stores'))",
            )
            .execute(&mut *tx)
            .await?;
            if !installed(&mut tx).await? {
                sqlx::raw_sql(include_str!("cache.sql"))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.cache_stores AS s
                (workspace,owner_id,store_id,label,inventory)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT(workspace,owner_id,store_id) DO UPDATE SET
                observed_at=clock_timestamp(), label=EXCLUDED.label,
                inventory=CASE WHEN s.inventory=EXCLUDED.inventory
                               THEN s.inventory ELSE EXCLUDED.inventory END",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(label)
        .bind(json)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn cache_stores(
        &self,
        workspace: &str,
        owner: &str,
    ) -> Result<StoreList, StoreError> {
        if prefix(owner).is_none() {
            return Err(INVALID);
        }
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let mut stores = Vec::new();
        if installed(&mut tx).await? {
            let rows = sqlx::query(
                "SELECT store_id,label,extract(epoch from observed_at)::bigint AS scanned,
             observed_at>now()-interval '5 minutes' AS online FROM vrcx_sakura_dataset.cache_stores
             WHERE workspace=$1 AND owner_id=$2 ORDER BY store_id LIMIT 100",
            )
            .bind(workspace)
            .bind(owner)
            .fetch_all(&mut *tx)
            .await?;
            stores = rows.iter().map(summary).collect();
        }
        tx.commit().await?;
        Ok(StoreList {
            workspace: workspace.to_owned(),
            stores,
        })
    }

    pub async fn cache_snapshot(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
    ) -> Result<CacheSnapshot, StoreError> {
        validate(owner, store)?;
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let row = sqlx::query(
            "SELECT store_id,label,inventory,extract(epoch from observed_at)::bigint AS scanned,
             observed_at>now()-interval '5 minutes' AS online FROM vrcx_sakura_dataset.cache_stores
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND octet_length(inventory)<=$4",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(LIMIT as i32)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(INVALID)?;
        let inventory = parse_inventory(row.try_get("inventory")?)?;
        // A long-lived installation can accumulate more historical mappings
        // than current entries. Only expose mappings for the present inventory.
        let directories: Vec<&str> = inventory
            .entries
            .iter()
            .filter(|entry| entry.kind == PackageKind::World)
            .map(|entry| entry.directory.as_str())
            .collect();
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT mapping FROM vrcx_sakura_dataset.cache_worlds
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3
               AND directory=ANY($4) AND octet_length(mapping)<=4096
             ORDER BY checked_at DESC",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(directories)
        .fetch_all(&mut *tx)
        .await?;
        let mut mappings = Vec::with_capacity(rows.len());
        for r in rows {
            let v: WorldMapping = serde_json::from_str(&r)?;
            if !v.valid() {
                return Err(StoreError::DatasetIntegrity);
            }
            mappings.push(v);
        }
        let cleanup_token = cleanup::live_worker(&mut tx, workspace, owner, store).await?;
        tx.commit().await?;
        Ok(CacheSnapshot {
            store: summary(&row),
            inventory,
            mappings,
            local_root: None,
            cleanup_token,
        })
    }

    pub async fn remember_cache_worlds(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        values: &[WorldMapping],
    ) -> Result<(), StoreError> {
        validate(owner, store)?;
        if values.is_empty() || values.len() > 128 || values.iter().any(|v| !v.valid()) {
            return Err(INVALID);
        }
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Backup).await?;
        let data: String = sqlx::query_scalar(
            "SELECT inventory FROM vrcx_sakura_dataset.cache_stores
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3
               AND observed_at>now()-interval '5 minutes' AND octet_length(inventory)<=$4 FOR SHARE",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(LIMIT as i32)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(INVALID)?;
        let inventory = parse_inventory(&data)?;
        let now = chrono::Utc::now().timestamp();
        for link in values {
            if link.checked_at > now + 300
                || !inventory
                    .entries
                    .iter()
                    .any(|e| e.directory == link.directory && e.kind == PackageKind::World)
            {
                return Err(INVALID);
            }
            let update = sqlx::query(
                "INSERT INTO vrcx_sakura_dataset.cache_worlds AS w
                    (workspace,owner_id,store_id,directory,world_id,checked_at,mapping)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)
                 ON CONFLICT(workspace,owner_id,store_id,directory) DO UPDATE SET
                    checked_at=EXCLUDED.checked_at, mapping=EXCLUDED.mapping
                 WHERE w.world_id=EXCLUDED.world_id AND w.checked_at<=EXCLUDED.checked_at",
            )
            .bind(workspace)
            .bind(owner)
            .bind(store)
            .bind(&link.directory)
            .bind(&link.world_id)
            .bind(link.checked_at)
            .bind(serde_json::to_string(link)?)
            .execute(&mut *tx)
            .await?;
            if update.rows_affected() != 1 {
                return Err(StoreError::DatasetIntegrity);
            }
        }
        tx.commit().await?;
        Ok(())
    }
}
