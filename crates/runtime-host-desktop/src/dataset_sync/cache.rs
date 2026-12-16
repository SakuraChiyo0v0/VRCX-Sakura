use super::{
    Binding, CacheCleanupItem, CacheCleanupStatus, CacheSnapshot, DatasetError, DatasetSyncRuntime,
    Remote, Result, StoreList, WorldMapping,
};

impl DatasetSyncRuntime {
    async fn cache_connection(&self, workspace: Option<&str>) -> Result<(Binding, Remote)> {
        let (_, binding, remote) = self.active()?;
        if binding.paused || workspace.is_some_and(|id| id != binding.workspace) {
            return Err(DatasetError::Context(
                "同步已暂停或已切换空间，请重新选择缓存库".into(),
            ));
        }
        self.check_profile(&binding).await?;
        Ok((binding, remote))
    }

    pub async fn cache_stores(&self, owner: &str) -> Result<StoreList> {
        let _guard = self.operation.lock().await;
        let (binding, remote) = self.cache_connection(None).await?;
        remote.backend.cache_stores(&binding.workspace, owner).await
    }

    pub async fn cache_snapshot(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
    ) -> Result<CacheSnapshot> {
        let _guard = self.operation.lock().await;
        let (_, remote) = self.cache_connection(Some(workspace)).await?;
        remote.backend.cache_snapshot(workspace, owner, store).await
    }

    pub async fn clean_cache_versions(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        token: &str,
        items: &[CacheCleanupItem],
        active: impl Fn() -> bool,
    ) -> Result<Vec<CacheCleanupStatus>> {
        let (remote, ticket) = {
            let _guard = self.operation.lock().await;
            let (_, remote) = self.cache_connection(Some(workspace)).await?;
            if !active() {
                return Err(DatasetError::Context("当前账号已经变化".into()));
            }
            let ticket = remote
                .backend
                .request_cache_cleanup(workspace, owner, store, token, items)
                .await?;
            (remote, ticket)
        };
        // A submitted command may already be executing. Do not block other
        // synchronization work while waiting, or resubmit on an ambiguous outcome.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(45);
        while active() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(750)).await;
            if let Some(reply) = remote
                .backend
                .cache_cleanup_receipt(workspace, owner, store, &ticket)
                .await?
            {
                if reply.len() == items.len() && active() {
                    return Ok(reply);
                }
                break;
            }
        }
        Err(DatasetError::Context("未确认清理结果，请刷新清单".into()))
    }

    pub async fn remember_cache_worlds(
        &self,
        workspace: &str,
        owner: &str,
        store: &str,
        values: &[WorldMapping],
        active: impl FnOnce() -> bool,
    ) -> Result<()> {
        let _guard = self.operation.lock().await;
        let (_, remote) = self.cache_connection(Some(workspace)).await?;
        if !active() {
            return Err(DatasetError::Context("当前账号已经变化".into()));
        }
        remote
            .backend
            .remember_cache_worlds(workspace, owner, store, values)
            .await
    }
}
