//! Read-only gallery. Only the native directory picker supplies a filesystem root.
use super::{Binding, DatasetError, DatasetSyncRuntime, Journal, Result};
use rusqlite::{params, OptionalExtension};
use std::path::PathBuf;
use vrcx_0_screenshot_archive::storage::{directory, Mount};
use vrcx_0_sync_postgres::dataset::{
    screenshots::{Filter, Library},
    DatasetStore,
};

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GalleryLibrary {
    pub workspace: String,
    pub id: String,
    pub count: u32,
    pub mounted: bool,
}

#[derive(serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GalleryRequest {
    pub workspace: String,
    pub library: String,
    pub before: Option<(String, String)>,
    pub world: Option<String>,
    pub avatar: Option<String>,
    pub player: Option<String>,
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPhoto {
    pub sha: String,
    pub captured_ms: String,
    pub width: i32,
    pub height: i32,
    pub format: String,
    pub world_name: Option<String>,
    pub world_id: Option<String>,
    pub avatar_id: Option<String>,
    pub instance_id: Option<String>,
    pub players: Vec<String>,
    pub inferred: bool,
}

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

    pub async fn gallery_libraries(&self, owner: &str) -> Result<Vec<GalleryLibrary>> {
        let (_, b, store) = self.gallery_context(None)?;
        self.check_profile(&b).await?;
        let rows = store
            .screenshot_libraries(&b.workspace, owner)
            .await
            .map_err(|_| unavailable())?;
        let j = self.gallery_recheck(&b)?;
        rows.into_iter()
            .map(|(id, count)| {
                let id = id.to_string();
                Ok(GalleryLibrary {
                    workspace: b.workspace.clone(),
                    mounted: read_root(&j, &b, owner, &id)?.is_some(),
                    id,
                    count: count.try_into().map_err(|_| unavailable())?,
                })
            })
            .collect()
    }

    pub async fn gallery_page(&self, owner: &str, q: GalleryRequest) -> Result<Vec<GalleryPhoto>> {
        let (_, b, store) = self.gallery_context(Some(&q.workspace))?;
        self.check_profile(&b).await?;
        let lib = Library {
            workspace: q.workspace,
            owner: owner.into(),
            id: q.library.parse().map_err(|_| unavailable())?,
        };
        let before = match q.before.as_ref() {
            Some((time, sha)) => Some((time.parse().map_err(|_| unavailable())?, sha.as_str())),
            None => None,
        };
        let rows = store
            .screenshot_page(
                &lib,
                Filter {
                    world: q.world.as_deref(),
                    avatar: q.avatar.as_deref(),
                    player: q.player.as_deref(),
                    before,
                },
                // One lookahead row avoids a blank final page on exact multiples of 24.
                25,
            )
            .await
            .map_err(|_| unavailable())?;
        self.gallery_recheck(&b)?;
        Ok(rows
            .into_iter()
            .map(|p| GalleryPhoto {
                sha: p.sha256,
                captured_ms: p.captured_ms.to_string(),
                width: p.width,
                height: p.height,
                format: p.format,
                world_name: p.world_name,
                world_id: p.world_id,
                avatar_id: p.avatar_id,
                instance_id: p.instance_id,
                players: p.players,
                inferred: p.inferred,
            })
            .collect())
    }

    pub async fn set_gallery_mount(
        &self,
        owner: &str,
        workspace: &str,
        id: &str,
        path: PathBuf,
        active: impl Fn() -> bool,
    ) -> Result<()> {
        let (_, b, store) = self.gallery_context(Some(workspace))?;
        self.check_profile(&b).await?;
        let lib = Library {
            workspace: workspace.into(),
            owner: owner.into(),
            id: id.parse().map_err(|_| unavailable())?,
        };
        if !store
            .screenshot_libraries(workspace, owner)
            .await
            .map_err(|_| unavailable())?
            .iter()
            .any(|(key, _)| *key == lib.id)
        {
            return Err(unavailable());
        }
        let root = tokio::task::spawn_blocking(move || {
            let mount = Mount {
                lib,
                root: directory(&path).map_err(|_| offline())?,
            };
            mount.check().map_err(|_| offline())?;
            Ok::<_, DatasetError>(mount.root)
        })
        .await
        .map_err(|_| offline())??;
        let _guard = self.operation.lock().await;
        let j = self.gallery_recheck(&b)?;
        if !active() {
            return Err(unavailable());
        }
        j.0.execute("INSERT OR REPLACE INTO screenshot_read_mount(workspace,profile_id,owner,library,root) VALUES(?1,?2,?3,?4,?5)",
            params![workspace,b.profile_id,owner,id,root.to_str().ok_or_else(offline)?])?;
        Ok(())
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
