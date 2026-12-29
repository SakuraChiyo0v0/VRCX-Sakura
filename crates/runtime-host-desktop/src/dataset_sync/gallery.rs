//! Read existing archive mounts for linked photos and favorites.
use super::{Binding, DatasetError, DatasetSyncRuntime, Journal, Result};
use rusqlite::{params, OptionalExtension};
use std::path::PathBuf;
use vrcx_0_screenshot_archive::storage::Mount;
use vrcx_0_sync_postgres::dataset::{
    screenshots::{Filter, Library},
    DatasetStore,
};

mod linked;

fn unavailable() -> DatasetError {
    DatasetError::Context("共享图库不可用，请检查同步连接和账号".into())
}
fn offline() -> DatasetError {
    DatasetError::Context("无法读取共享照片，请检查挂载目录与文件完整性".into())
}

fn read_root(j: &Journal, b: &Binding, owner: &str, id: &str) -> Result<Option<PathBuf>> {
    let path:Option<String>=j.0.query_row(
        "SELECT root FROM screenshot_read_mount WHERE workspace=?1 AND profile_id=?2 AND owner=?3 AND library=?4
         UNION ALL SELECT root FROM screenshot_archive WHERE workspace=?1 AND profile_id=?2 AND owner=?3 AND library=?4 LIMIT 1",
        params![b.workspace,b.profile_id,owner,id],|row|row.get(0)).optional()?;
    Ok(path.map(PathBuf::from))
}

impl DatasetSyncRuntime {
    fn gallery_context(&self, workspace: Option<&str>) -> Result<(Journal, Binding, DatasetStore)> {
        let (j, b, r) = self.active()?;
        if b.paused || workspace.is_some_and(|w| w != b.workspace) {
            return Err(unavailable());
        }
        Ok((j, b, r.backend.screenshot_store().ok_or_else(unavailable)?))
    }

    fn gallery_recheck(&self, previous: &Binding) -> Result<Journal> {
        let (j, b, _) = self.gallery_context(Some(&previous.workspace))?;
        if b.profile_id != previous.profile_id || b.connection != previous.connection {
            return Err(unavailable());
        }
        Ok(j)
    }

    pub async fn gallery_bytes(
        &self,
        owner: &str,
        workspace: &str,
        id: &str,
        sha: String,
        thumbnail: bool,
    ) -> Result<Vec<u8>> {
        // Bound large originals and network reads even if several views are open.
        static THUMBS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
        static ORIGINAL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let _permit = if thumbnail { &THUMBS } else { &ORIGINAL }
            .acquire()
            .await
            .map_err(|_| offline())?;
        let (j, b, store) = self.gallery_context(Some(workspace))?;
        let root = read_root(&j, &b, owner, id)?.ok_or_else(offline)?;
        drop(j);
        self.check_profile(&b).await?;
        let lib = Library {
            workspace: workspace.into(),
            owner: owner.into(),
            id: id.parse().map_err(|_| unavailable())?,
        };
        let (format, bytes, thumb) = store
            .screenshot_file(&lib, &sha)
            .await
            .map_err(|_| unavailable())?;
        let mount = Mount {
            lib,
            root: root.clone(),
        };
        let data = tokio::task::spawn_blocking(move || {
            mount.read_verified(&sha, &format, bytes, &thumb, thumbnail)
        })
        .await
        .map_err(|_| offline())?
        .map_err(|_| offline())?;
        let j = self.gallery_recheck(&b)?;
        if read_root(&j, &b, owner, id)?.as_ref() != Some(&root) {
            return Err(unavailable());
        }
        Ok(data)
    }
}
