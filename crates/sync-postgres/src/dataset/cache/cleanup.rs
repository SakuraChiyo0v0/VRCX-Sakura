//! The database is a trusted channel, not a source of filesystem paths.
//! Only --watch-cleanup announces a worker. Read-only deployments need no migration.
use super::{
    validate, verify_workspace, CacheCleanupItem, CacheCleanupStatus, CacheSnapshot, DatasetStore,
    PgConnection, Row, StoreError, WorkspaceLock, INVALID,
};
use uuid::Uuid;
use vrcx_0_asset_cache::cleanup::valid_request;

pub(super) async fn live_worker(
    conn: &mut PgConnection,
    workspace: &str,
    owner: &str,
    store: &str,
) -> Result<Option<String>, StoreError> {
    let enabled: bool = sqlx::query_scalar(
        "SELECT coalesce(has_table_privilege(t,'SELECT')
            AND has_column_privilege(t,'ticket','UPDATE')
            AND has_column_privilege(t,'issued_at','UPDATE')
            AND has_column_privilege(t,'payload','UPDATE')
            AND has_column_privilege(t,'reply','UPDATE'),false)
         FROM (SELECT pg_catalog.to_regclass('vrcx_sakura_dataset.cache_cleanup') AS t) optional",
    )
    .fetch_one(&mut *conn)
    .await?;
    if !enabled {
        return Ok(None);
    }
    let worker: Option<String> = sqlx::query_scalar(
        "SELECT worker FROM vrcx_sakura_dataset.cache_cleanup
         WHERE workspace=$1 AND owner_id=$2 AND store_id=$3
         AND seen_at>clock_timestamp()-interval '30 seconds'",
    )
    .bind(workspace)
    .bind(owner)
    .bind(store)
    .fetch_optional(conn)
    .await?;
    Ok(worker.filter(|id| Uuid::parse_str(id).is_ok()))
}

fn authorized(view: &CacheSnapshot, token: &str, items: &[CacheCleanupItem]) -> bool {
    view.store.online
        && view.cleanup_token.as_deref() == Some(token)
        && valid_request(items, chrono::Utc::now().timestamp())
        && items.iter().all(|item| {
            item.in_inventory(&view.inventory)
                && view.mappings.iter().any(|link| {
                    link.directory == item.current.directory
                        && link.world_id == item.current.world_id
                        && link.version == item.current.version
                        && link.checked_at <= item.current.checked_at
                })
        })
}

impl DatasetStore {
    pub async fn request_cache_cleanup(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        token: &str,
        items: &[CacheCleanupItem],
    ) -> Result<String, StoreError> {
        let view = self.cache_snapshot(workspace, owner, store).await?;
        if !authorized(&view, token, items) {
            return Err(INVALID);
        }
        let id = Uuid::new_v4().to_string();
        let payload = serde_json::to_string(items)?;
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Backup).await?;
        let result = sqlx::query(
            "UPDATE vrcx_sakura_dataset.cache_cleanup
             SET ticket=$5, issued_at=clock_timestamp(), payload=$6, reply=NULL
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND worker=$4
               AND seen_at>clock_timestamp()-interval '30 seconds'
               AND (ticket IS NULL OR issued_at<clock_timestamp()-interval '90 seconds')",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(token)
        .bind(&id)
        .bind(payload)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(INVALID);
        }
        tx.commit().await?;
        Ok(id)
    }

    /// The submitting desktop takes its own receipt. A disconnected desktop
    /// cannot keep the slot occupied forever, or read a replacement request.
    pub async fn cache_cleanup_receipt(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        ticket: &str,
    ) -> Result<Option<Vec<CacheCleanupStatus>>, StoreError> {
        validate(owner, store)?;
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Backup).await?;
        let data: Option<String> = sqlx::query_scalar(
            "SELECT reply FROM vrcx_sakura_dataset.cache_cleanup
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND ticket=$4
             AND (payload IS NULL OR issued_at>clock_timestamp()-interval '20 seconds')
             FOR UPDATE",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(ticket)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(INVALID)?;
        let Some(data) = data else {
            tx.commit().await?;
            return Ok(None);
        };
        let reply = serde_json::from_str(&data)?;
        sqlx::query(
            "UPDATE vrcx_sakura_dataset.cache_cleanup SET ticket=NULL, issued_at=NULL, reply=NULL
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND ticket=$4",
        )
        .bind(workspace)
        .bind(owner)
        .bind(store)
        .bind(ticket)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(reply))
    }
}

pub struct CacheCleaner {
    workspace: String,
    owner: String,
    store: String,
    token: String,
}

pub struct CleanupTicket {
    id: String,
    pub items: Vec<CacheCleanupItem>,
}

impl CacheCleaner {
    pub fn new(workspace: &str, owner: &str, store: &str) -> Result<Self, StoreError> {
        validate(owner, store)?;
        Ok(Self {
            workspace: workspace.into(),
            owner: owner.into(),
            store: store.into(),
            token: Uuid::new_v4().to_string(),
        })
    }

    /// Claim and commit before any filesystem change. A crash cannot replay
    /// a request. Renewing an expired lease always discards its command slot.
    pub async fn poll(&self, db: &DatasetStore) -> Result<Option<CleanupTicket>, StoreError> {
        // Most polls are idle. Avoid acquiring write locks on either table
        // until a request arrives or a heartbeat is due.
        let idle:bool=sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1 FROM vrcx_sakura_dataset.cache_cleanup
                WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND worker=$4
                AND payload IS NULL AND seen_at>clock_timestamp()-interval '10 seconds'
                AND workspace=(SELECT workspace_id FROM vrcx_sakura_dataset.workspace WHERE singleton)
            )"
        ).bind(&self.workspace).bind(&self.owner).bind(&self.store).bind(&self.token)
        .fetch_one(&db.pool).await?;
        if idle {
            return Ok(None);
        }
        let mut tx = db.pool.begin().await?;
        verify_workspace(&mut tx, &self.workspace, WorkspaceLock::Backup).await?;
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.cache_cleanup AS c
                 (workspace,owner_id,store_id,worker)
             VALUES ($1,$2,$3,$4)
             ON CONFLICT(workspace,owner_id,store_id) DO UPDATE SET
                 worker=EXCLUDED.worker, seen_at=clock_timestamp(), ticket=NULL, payload=NULL,
                 issued_at=NULL, reply=NULL
             WHERE c.seen_at<=clock_timestamp()-interval '30 seconds'",
        )
        .bind(&self.workspace)
        .bind(&self.owner)
        .bind(&self.store)
        .bind(&self.token)
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query(
            "SELECT ticket, payload, issued_at>clock_timestamp()-interval '20 seconds' AS fresh
             FROM vrcx_sakura_dataset.cache_cleanup
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND worker=$4 FOR UPDATE",
        )
        .bind(&self.workspace)
        .bind(&self.owner)
        .bind(&self.store)
        .bind(&self.token)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(INVALID)?;
        sqlx::query(
            "UPDATE vrcx_sakura_dataset.cache_cleanup SET seen_at=clock_timestamp(), payload=NULL
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND worker=$4
               AND (payload IS NOT NULL OR seen_at<clock_timestamp()-interval '10 seconds')",
        )
        .bind(&self.workspace)
        .bind(&self.owner)
        .bind(&self.store)
        .bind(&self.token)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let Some(payload) = row.try_get::<Option<String>, _>("payload")? else {
            return Ok(None);
        };
        let id = row.try_get::<Option<String>, _>("ticket")?.ok_or(INVALID)?;
        let items: Vec<CacheCleanupItem> = serde_json::from_str(&payload)?;
        let task = CleanupTicket { id, items };
        if row.try_get::<Option<bool>, _>("fresh")? != Some(true) {
            self.finish(
                db,
                &task,
                &vec![CacheCleanupStatus::Expired; task.items.len()],
            )
            .await?;
            return Ok(None);
        }
        if !authorized(
            &db.cache_snapshot(&self.workspace, &self.owner, &self.store)
                .await?,
            &self.token,
            &task.items,
        ) {
            self.finish(
                db,
                &task,
                &vec![CacheCleanupStatus::Changed; task.items.len()],
            )
            .await?;
            return Ok(None);
        }
        Ok(Some(task))
    }

    pub async fn finish(
        &self,
        db: &DatasetStore,
        ticket: &CleanupTicket,
        results: &[CacheCleanupStatus],
    ) -> Result<(), StoreError> {
        if ticket.items.len() != results.len() {
            return Err(INVALID);
        }
        let mut tx = db.pool.begin().await?;
        verify_workspace(&mut tx, &self.workspace, WorkspaceLock::Backup).await?;
        let outcome = sqlx::query(
            "UPDATE vrcx_sakura_dataset.cache_cleanup SET reply=$6, seen_at=clock_timestamp()
             WHERE workspace=$1 AND owner_id=$2 AND store_id=$3 AND worker=$4
               AND ticket=$5 AND payload IS NULL AND reply IS NULL",
        )
        .bind(&self.workspace)
        .bind(&self.owner)
        .bind(&self.store)
        .bind(&self.token)
        .bind(&ticket.id)
        .bind(serde_json::to_string(results)?)
        .execute(&mut *tx)
        .await?;
        if outcome.rows_affected() != 1 {
            return Err(INVALID);
        }
        tx.commit().await?;
        Ok(())
    }
}
