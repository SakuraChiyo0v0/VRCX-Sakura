//! PostgreSQL replication for the headless Sakura collector.
mod queue;
#[cfg(test)]
mod tests;

use queue::Queue;
use std::{path::Path, sync::Arc};
use vrcx_0_persistence::{collection_mode, dataset, DatabaseService};
use vrcx_0_sync_postgres::{
    dataset::collection::{self, Control, Heartbeat, Writer},
    DatasetStore, StoreError,
};

type Result<T> = std::result::Result<T, CollectorError>;

#[derive(Debug, thiserror::Error)]
pub enum CollectorError {
    #[error("Collector account, workspace or local profile changed")]
    Identity,
    #[error("Collector assignment or pending history requires review")]
    Conflict,
    #[error("Cannot access collector journal")]
    Journal(#[from] rusqlite::Error),
    #[error("Cannot access local collector history")]
    Local(#[from] vrcx_0_persistence::Error),
    #[error("Cannot synchronize collector history")]
    Database(#[source] StoreError),
}

impl From<StoreError> for CollectorError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::InvalidDatasetRequest(collection::CHANGED) => Self::Conflict,
            StoreError::EpochMismatch | StoreError::CursorAhead => Self::Identity,
            error => Self::Database(error),
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct CollectorReport {
    pub active: bool,
    pub pending: u32,
    pub last_upload_at: Option<String>,
    pub profile_pending: u32,
}

pub struct CollectorSync {
    db: Arc<DatabaseService>,
    queue: Queue,
    store: DatasetStore,
    last: CollectorReport,
    continuing: bool,
    roster_head: Option<i64>,
    pending_numbers: Option<Vec<(String, i64)>>,
}

impl CollectorSync {
    pub fn new(
        db: Arc<DatabaseService>,
        data_dir: &Path,
        owner: &str,
        pg_url: &str,
        upload_profile_history: bool,
    ) -> Result<Self> {
        if db.db_path().parent() != Some(data_dir) || !db.is_main_mode() {
            return Err(CollectorError::Identity);
        }
        let options = collection::connection_url(pg_url)?;
        let device = dataset::ensure_profile_id(&db)?;
        if vrcx_0_sync_protocol::dataset::collection::prefix(owner).is_none() {
            return Err(CollectorError::Identity);
        }
        dataset::collector::ensure_journal(&db)?;
        let queue = Queue::open(&db, owner, device, upload_profile_history)?;
        dataset::collector::install(&db, owner)?;
        collection_mode::set_managed(&db, owner, !queue.active)?;
        let last = queue.report()?;
        Ok(Self {
            db,
            queue,
            store: DatasetStore::new(collection::connection_pool(options)),
            last,
            continuing: false,
            roster_head: None,
            pending_numbers: None,
        })
    }

    pub fn active(&self) -> bool {
        self.queue.active
    }

    pub fn report(&self) -> CollectorReport {
        self.queue.report().unwrap_or_else(|_| self.last.clone())
    }

    async fn heartbeat(
        &mut self,
        workspace: &str,
        ready: bool,
        gap: Option<&str>,
    ) -> Result<Control> {
        let report = self.queue.report()?;
        let control = self
            .store
            .heartbeat(
                workspace,
                Heartbeat {
                    owner: &self.queue.owner,
                    device: &self.queue.device,
                    continuing: self.continuing,
                    ready,
                    profiles: self.queue.profiles,
                    pending: report.pending,
                    last_upload: report.last_upload_at.as_deref(),
                    gap,
                },
            )
            .await?;
        self.continuing = control.collecting();
        Ok(control)
    }

    fn set_role(&mut self, active: bool, generation: i64) -> Result<()> {
        if !active {
            collection_mode::set_managed(&self.db, &self.queue.owner, true)?;
        }
        self.queue.set_role(active, generation)?;
        if active {
            collection_mode::set_managed(&self.db, &self.queue.owner, false)?;
        }
        Ok(())
    }

    pub async fn tick(&mut self, ready: bool, gap: Option<String>) -> Result<CollectorReport> {
        if !ready {
            self.continuing = false;
        }
        let result = self.synchronize(ready, gap).await;
        if matches!(
            result,
            Err(CollectorError::Identity | CollectorError::Conflict)
        ) {
            // An unreachable database is recoverable offline. A positively
            // identified mismatch suspends observations until revalidated.
            self.continuing = false;
            self.set_role(false, self.queue.generation)?;
        }
        result
    }

    async fn synchronize(&mut self, ready: bool, gap: Option<String>) -> Result<CollectorReport> {
        self.last = self.queue.report()?;
        if dataset::profile_id(&self.db)?.as_deref() != Some(&self.queue.device) {
            return Err(CollectorError::Identity);
        }
        let workspace = self.store.probe().await?.ok_or(CollectorError::Identity)?;
        self.queue.bind(&workspace)?;
        let head = self.store.head(&workspace).await?;
        if head < self.queue.confirmed_revision()? {
            return Err(CollectorError::Identity);
        }
        let status = self.heartbeat(&workspace, ready, gap.as_deref()).await?;
        if status.generation < self.queue.generation {
            return Err(CollectorError::Identity);
        }
        if !self.queue.profiles {
            self.check_suspended(&workspace).await?;
        }
        if !status.managed || status.releasing || status.generation != self.queue.generation {
            self.roster_head = None;
            self.pending_numbers = None;
        }
        self.set_role(status.managed && !status.releasing, status.generation)?;
        if status.managed {
            let head = head.max(status.cutoff);
            if status.collecting() && !status.releasing && self.roster_head != Some(head) {
                let (revision, numbers) = self
                    .store
                    .collector_friend_numbers(
                        &workspace,
                        &self.queue.owner,
                        &self.queue.device,
                        status.generation,
                        self.roster_head,
                    )
                    .await?;
                if let Some(numbers) = numbers {
                    self.pending_numbers = Some(numbers);
                }
                self.roster_head = Some(revision);
            }
            // Login can finish after the desktop has already published its
            // roster. Retry locally until the same friends are available.
            if status.collecting() && !status.releasing {
                if let Some(numbers) = &self.pending_numbers {
                    if self.queue.align_friend_numbers(numbers)? {
                        self.pending_numbers = None;
                    }
                }
            }
            while self.queue.cursor < head {
                let rows = self
                    .store
                    .collector_deletions(&workspace, &self.queue.owner, self.queue.cursor, head)
                    .await?;
                self.queue.retired(head, rows)?;
            }
            // Bound work per tick. Unfinished batches survive restarts, even between
            // the PostgreSQL commit and the local acknowledgement transaction.
            for _ in 0..32 {
                let batch = self.queue.batch()?;
                if batch.is_empty() {
                    break;
                }
                let receipts = self
                    .store
                    .push_as(
                        &workspace,
                        &batch,
                        Writer::Collector {
                            owner: &self.queue.owner,
                            device: &self.queue.device,
                            generation: status.generation,
                        },
                    )
                    .await?;
                self.queue.acknowledge(&batch, receipts)?;
            }
            if status.releasing || self.last.pending != 0 {
                let refreshed = self.heartbeat(&workspace, ready, gap.as_deref()).await?;
                if status.releasing && refreshed.pending == 0 {
                    self.store
                        .finish_release(
                            &workspace,
                            &self.queue.owner,
                            &self.queue.device,
                            status.generation,
                        )
                        .await?;
                }
            }
        }
        self.last = self.queue.report()?;
        Ok(self.last.clone())
    }

    async fn check_suspended(&mut self, workspace: &str) -> Result<()> {
        for (op, table, payload) in self.queue.suspended()? {
            if let Some(revision) = self.store.acknowledged(workspace, &op).await? {
                let row = dataset::collector::decode(&table, &payload)?;
                let tx = self.queue.conn.transaction()?;
                tx.execute(
                    "INSERT INTO dataset_sync_collect_seen VALUES(?1,?2,?3,0)
                     ON CONFLICT(table_name,identity) DO UPDATE SET revision=excluded.revision
                     WHERE revision<excluded.revision",
                    rusqlite::params![table, row.key.identity, revision],
                )?;
                tx.execute("DELETE FROM dataset_sync_collect_queue WHERE op=?1", [op])?;
                tx.commit()?;
            } else {
                self.queue.conn.execute("UPDATE dataset_sync_collect_queue SET base=NULL,op=lower(hex(randomblob(16))) WHERE op=?1",[op])?;
            }
        }
        Ok(())
    }
}
