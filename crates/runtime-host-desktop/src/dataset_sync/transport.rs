use std::collections::HashMap;
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use vrcx_0_sync_postgres::dataset::collection::{connection_pool, Control, Writer};
use vrcx_0_sync_postgres::dataset::{
    DatasetStore, DedupPair, DedupSnapshot, DATASET_BACKUP_CHUNK_BYTES,
};
use vrcx_0_sync_protocol::dataset::{
    collection::StandbyScope, event::RecoveryGap, DatasetBackupSummary, DatasetKey,
    DatasetMutation, DatasetPushResult, DatasetRecord,
};

use super::connection::{dataset_connection_options, DatabaseConnectionInput, DatabaseEngine};
use super::{
    CacheCleanupItem, CacheCleanupStatus, CacheSnapshot, DatasetError, Result, StoreList,
    WorldMapping,
};

#[async_trait::async_trait]
pub(super) trait DatasetBackend: Send + Sync {
    fn screenshot_store(&self) -> Option<DatasetStore> {
        None
    }
    async fn cache_stores(&self, workspace: &str, owner: &str) -> Result<StoreList>;
    async fn cache_snapshot(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
    ) -> Result<CacheSnapshot>;
    async fn remember_cache_worlds(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        values: &[WorldMapping],
    ) -> Result<()>;
    async fn request_cache_cleanup(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        token: &str,
        items: &[CacheCleanupItem],
    ) -> Result<String>;
    async fn cache_cleanup_receipt(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        ticket: &str,
    ) -> Result<Option<Vec<CacheCleanupStatus>>>;
    async fn controls(&self, workspace: &str) -> Result<Vec<Control>>;
    async fn recover_history(
        &self,
        scope: &StandbyScope,
        mutations: &[DatasetMutation],
        gap: Option<&RecoveryGap>,
    ) -> Result<Vec<DatasetPushResult>>;
    async fn request_collection(
        &self,
        workspace: &str,
        owner: &str,
        device: &str,
        generation: i64,
        enabled: bool,
    ) -> Result<()>;
    async fn probe(&self) -> Result<Option<String>>;
    async fn initialize(&self) -> Result<String>;
    async fn head(&self, workspace: &str) -> Result<i64>;
    async fn record(&self, workspace: &str, key: &DatasetKey) -> Result<Option<DatasetRecord>>;
    async fn dedup_snapshot(&self, workspace: &str) -> Result<DedupSnapshot>;
    async fn commit_dedup(&self, workspace: &str, head: i64, pairs: &[DedupPair]) -> Result<bool>;
    async fn dedup_retirements(
        &self,
        workspace: &str,
        revisions: &[i64],
    ) -> Result<HashMap<i64, Vec<u8>>>;
    async fn browse_baseline(
        &self,
        workspace: &str,
        key: &DatasetKey,
        after: i64,
        through: i64,
    ) -> Result<Option<DatasetRecord>>;
    async fn pull(&self, workspace: &str, after: i64, limit: u32) -> Result<Vec<DatasetRecord>>;
    async fn push(
        &self,
        workspace: &str,
        mutations: &[DatasetMutation],
        controls: &[Control],
    ) -> Result<Vec<DatasetPushResult>>;
    async fn upload(
        &self,
        workspace: &str,
        source: &mut (dyn tokio::io::AsyncRead + Send + Unpin),
    ) -> Result<DatasetBackupSummary>;
    async fn list_backups(&self, workspace: &str) -> Result<Vec<DatasetBackupSummary>>;
    async fn download(
        &self,
        workspace: &str,
        id: &str,
        target: &mut (dyn tokio::io::AsyncWrite + Send + Unpin),
    ) -> Result<()>;
}

#[derive(Clone)]
pub(super) struct Remote {
    pub backend: Arc<dyn DatasetBackend>,
    pub target: String,
}

impl Remote {
    pub fn new(input: &DatabaseConnectionInput) -> Result<Self> {
        match input.engine {
            DatabaseEngine::Postgresql => {
                let (options, target) = dataset_connection_options(input)?;
                let pool = connection_pool(options);
                Ok(Self {
                    backend: Arc::new(DatasetStore::new(pool)),
                    target,
                })
            }
        }
    }
}

#[async_trait::async_trait]
impl DatasetBackend for DatasetStore {
    fn screenshot_store(&self) -> Option<DatasetStore> {
        Some(self.clone())
    }
    async fn cache_stores(&self, workspace: &str, owner: &str) -> Result<StoreList> {
        Ok(self.cache_stores(workspace, owner).await?)
    }
    async fn cache_snapshot(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
    ) -> Result<CacheSnapshot> {
        Ok(self.cache_snapshot(workspace, owner, store).await?)
    }
    async fn remember_cache_worlds(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        values: &[WorldMapping],
    ) -> Result<()> {
        Ok(self
            .remember_cache_worlds(workspace, owner, store, values)
            .await?)
    }
    async fn request_cache_cleanup(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        token: &str,
        items: &[CacheCleanupItem],
    ) -> Result<String> {
        Ok(self
            .request_cache_cleanup(workspace, owner, store, token, items)
            .await?)
    }
    async fn cache_cleanup_receipt(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        ticket: &str,
    ) -> Result<Option<Vec<CacheCleanupStatus>>> {
        Ok(self
            .cache_cleanup_receipt(workspace, owner, store, ticket)
            .await?)
    }
    async fn controls(&self, workspace: &str) -> Result<Vec<Control>> {
        Ok(self.collection_controls(workspace).await?)
    }
    async fn recover_history(
        &self,
        scope: &StandbyScope,
        mutations: &[DatasetMutation],
        gap: Option<&RecoveryGap>,
    ) -> Result<Vec<DatasetPushResult>> {
        Ok(self
            .push_as(&scope.workspace, mutations, Writer::Recovery(scope, gap))
            .await?)
    }
    async fn request_collection(
        &self,
        workspace: &str,
        owner: &str,
        device: &str,
        generation: i64,
        enabled: bool,
    ) -> Result<()> {
        Ok(self
            .request_collection(workspace, owner, device, generation, enabled)
            .await?)
    }

    async fn probe(&self) -> Result<Option<String>> {
        Ok(self.probe().await?)
    }

    async fn initialize(&self) -> Result<String> {
        Ok(self.initialize().await?)
    }

    async fn head(&self, workspace: &str) -> Result<i64> {
        Ok(self.head(workspace).await?)
    }

    async fn dedup_snapshot(&self, workspace: &str) -> Result<DedupSnapshot> {
        Ok(self.dedup_snapshot(workspace).await?)
    }

    async fn commit_dedup(&self, workspace: &str, head: i64, pairs: &[DedupPair]) -> Result<bool> {
        Ok(self.commit_dedup(workspace, head, pairs).await?)
    }

    async fn dedup_retirements(
        &self,
        workspace: &str,
        revisions: &[i64],
    ) -> Result<HashMap<i64, Vec<u8>>> {
        Ok(self.dedup_retirements(workspace, revisions).await?)
    }

    async fn record(&self, workspace: &str, key: &DatasetKey) -> Result<Option<DatasetRecord>> {
        Ok(self.record(workspace, key).await?)
    }

    async fn browse_baseline(
        &self,
        workspace: &str,
        key: &DatasetKey,
        after: i64,
        through: i64,
    ) -> Result<Option<DatasetRecord>> {
        Ok(self.browse_baseline(workspace, key, after, through).await?)
    }

    async fn pull(&self, workspace: &str, after: i64, limit: u32) -> Result<Vec<DatasetRecord>> {
        Ok(self.pull(workspace, after, limit).await?)
    }

    async fn push(
        &self,
        workspace: &str,
        mutations: &[DatasetMutation],
        controls: &[Control],
    ) -> Result<Vec<DatasetPushResult>> {
        Ok(self
            .push_as(workspace, mutations, Writer::Desktop(controls))
            .await?)
    }

    async fn upload(
        &self,
        workspace: &str,
        source: &mut (dyn tokio::io::AsyncRead + Send + Unpin),
    ) -> Result<DatasetBackupSummary> {
        let mut upload = self.begin_backup(workspace).await?;
        let mut chunk = vec![0; DATASET_BACKUP_CHUNK_BYTES];
        loop {
            let count = source
                .read(&mut chunk)
                .await
                .map_err(|_| DatasetError::Local)?;
            if count == 0 {
                return Ok(upload.finish().await?);
            }
            upload.write_chunk(&chunk[..count]).await?;
        }
    }

    async fn list_backups(&self, workspace: &str) -> Result<Vec<DatasetBackupSummary>> {
        Ok(self.list_backups(workspace).await?)
    }

    async fn download(
        &self,
        workspace: &str,
        id: &str,
        target: &mut (dyn tokio::io::AsyncWrite + Send + Unpin),
    ) -> Result<()> {
        let mut download = self.open_backup(workspace, id).await?;
        while let Some(chunk) = download.next_chunk().await? {
            target
                .write_all(&chunk)
                .await
                .map_err(|_| DatasetError::Local)?;
        }
        Ok(())
    }
}
