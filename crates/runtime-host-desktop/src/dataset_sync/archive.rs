use super::{Binding, DatasetError, DatasetSyncRuntime, Journal, Result};
use crate::DesktopScreenshotRuntime;
use rusqlite::{params, OptionalExtension};
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};
use vrcx_0_media::screenshot_thumbnail::unix_time_millis;
use vrcx_0_screenshot_archive::{
    import::Item,
    storage::{directory, Mount},
};
use vrcx_0_sync_postgres::dataset::{screenshots::Library, DatasetStore};

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveStatus {
    pub workspace: String,
    pub root: Option<String>,
    pub players: bool,
    pub room: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_place: Option<bool>,
    pub verified: u32,
    pub failure: Option<String>,
}

struct Config {
    mount: Mount,
    source: String,
    since: i64,
    players: bool,
    room: bool,
    failure: Option<String>,
}

fn changed() -> DatasetError {
    DatasetError::Context("截图归档已暂停，或账号、同步空间已更改".into())
}
fn storage_error(e: impl std::fmt::Display) -> DatasetError {
    DatasetError::Context(format!("截图归档失败：{e}"))
}

fn config(j: &Journal, b: &Binding, owner: &str) -> Result<Option<Config>> {
    let row =
        j.0.query_row(
            "SELECT library,root,source,since,players,room,failure FROM screenshot_archive
        WHERE workspace=?1 AND profile_id=?2 AND owner=?3",
            params![b.workspace, b.profile_id, owner],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    let Some((id, root, source, since, players, room, failure)) = row else {
        return Ok(None);
    };
    let lib = Library {
        workspace: b.workspace.clone(),
        owner: owner.into(),
        id: id.parse().map_err(|_| DatasetError::Journal)?,
    };
    Ok(Some(Config {
        mount: Mount {
            lib,
            root: root.into(),
        },
        source,
        since,
        players,
        room,
        failure,
    }))
}

impl DatasetSyncRuntime {
    pub fn screenshot_archive_status(&self, owner: &str) -> Result<ArchiveStatus> {
        let (j, b, _) = self.active()?;
        let cfg = config(&j, &b, owner)?;
        let verified = if let Some(c) = &cfg {
            j.0.query_row(
                "SELECT COUNT(*) FROM screenshot_receipts WHERE library=?1",
                [c.mount.lib.id.to_string()],
                |row| row.get(0),
            )?
        } else {
            0
        };
        Ok(ArchiveStatus {
            workspace: b.workspace,
            root: cfg
                .as_ref()
                .map(|c| c.mount.root.to_string_lossy().into_owned()),
            players: cfg.as_ref().is_some_and(|c| c.players),
            room: cfg.as_ref().is_some_and(|c| c.room),
            in_place: None,
            verified,
            failure: cfg.and_then(|c| c.failure),
        })
    }

    pub async fn configure_archive(
        &self,
        screenshots: &DesktopScreenshotRuntime,
        owner: &str,
        workspace: &str,
        target: Option<(PathBuf, bool, bool)>,
        active: impl Fn() -> bool,
    ) -> Result<ArchiveStatus> {
        let (j, b, remote) = self.active()?;
        drop(j);
        if !active() || b.workspace != workspace {
            return Err(changed());
        }
        let source = screenshots.directories().primary().to_owned();
        if screenshots.is_network_photo_root() && target.is_some() {
            return Err(changed());
        }
        let prepared = if let Some((path, players, room)) = target {
            if b.paused {
                return Err(changed());
            }
            self.check_profile(&b).await?;
            let store = remote.backend.screenshot_store().ok_or_else(changed)?;
            store.head(workspace).await.map_err(storage_error)?;
            let (ws, user, src) = (workspace.to_owned(), owner.to_owned(), source.clone());
            if !active() {
                return Err(changed());
            }
            let mount = tokio::task::spawn_blocking(move || {
                let root = directory(&path).map_err(storage_error)?;
                let input = directory(Path::new(&src)).map_err(storage_error)?;
                if input.starts_with(&root) || root.starts_with(&input) {
                    return Err(DatasetError::Context("图库和截图目录不能重叠".into()));
                }
                Mount::bind(&root, ws, user).map_err(storage_error)
            })
            .await
            .map_err(|_| DatasetError::Local)??;
            Some((mount, players, room))
        } else {
            None
        };
        let _lock = self.operation.lock().await;
        let (j, now, _) = self.active()?;
        if !active() || now.workspace != workspace || now.profile_id != b.profile_id {
            return Err(changed());
        }
        if let Some((mount, players, room)) = prepared {
            if now.paused {
                return Err(changed());
            }
            j.0.execute("INSERT INTO screenshot_archive(workspace,profile_id,owner,library,root,source,since,players,room)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![workspace,b.profile_id,owner,mount.lib.id.to_string(),
                mount.root.to_str().ok_or(DatasetError::Local)?,source,unix_time_millis(SystemTime::now()),players,room])?;
        } else {
            j.0.execute(
                "DELETE FROM screenshot_archive WHERE workspace=?1 AND profile_id=?2 AND owner=?3",
                params![workspace, b.profile_id, owner],
            )?;
        }
        self.screenshot_archive_status(owner)
    }

    // Runs on the dedicated blocking worker, never on the normal sync loop.
    pub async fn archive_tick(
        &self,
        screenshots: &DesktopScreenshotRuntime,
        owner: &str,
        active: impl Fn() -> bool,
    ) -> Result<()> {
        if screenshots.is_network_photo_root() {
            return self.nas_photo_tick(screenshots, active).await.map(|_| ());
        }
        let (j, b, remote) = self.active()?;
        if b.paused || !active() {
            return Ok(());
        }
        let Some(c) = config(&j, &b, owner)? else {
            return Ok(());
        };
        let store = remote.backend.screenshot_store().ok_or_else(changed)?;
        let current = || {
            active()
                && match still_enabled(&j, &b, &c) {
                    Ok(value) => value,
                    Err(error) => {
                        tracing::warn!(%error,"Cannot confirm screenshot archive scope");
                        false
                    }
                }
        };
        let result = async {
            self.check_profile(&b).await?;
            if screenshots.directories().primary() != c.source {
                return Err(DatasetError::Context(
                    "截图目录已改变，请重新启用归档".into(),
                ));
            }
            let candidates = screenshots
                .archive_candidates(owner, c.since, unix_time_millis(SystemTime::now()) - 15000)
                .map_err(storage_error)?;
            publish_batch(&j, &store, &c, candidates, current).await
        }
        .await;
        j.0.execute(
            "UPDATE screenshot_archive SET failure=?1 WHERE library=?2 AND since=?3",
            params![
                result.as_ref().err().map(ToString::to_string),
                c.mount.lib.id.to_string(),
                c.since
            ],
        )?;
        result
    }
}

fn still_enabled(j: &Journal, b: &Binding, c: &Config) -> Result<bool> {
    Ok(j.0.query_row("SELECT EXISTS(SELECT 1 FROM binding b JOIN screenshot_archive a USING(workspace,profile_id)
            WHERE b.paused=0 AND b.connection=?1 AND a.owner=?2 AND a.library=?3 AND a.since=?4 AND a.workspace=?5 AND a.profile_id=?6)",
            params![b.connection,c.mount.lib.owner,c.mount.lib.id.to_string(),c.since,b.workspace,b.profile_id],|r|r.get(0))?)
}

async fn publish_batch(
    j: &Journal,
    db: &DatasetStore,
    c: &Config,
    files: Vec<(String, i64, i64)>,
    active: impl Fn() -> bool,
) -> Result<()> {
    let id = c.mount.lib.id.to_string();
    let mut remaining = 16;
    let mut error = None;
    for (path, modified, bytes) in files {
        let done:bool=j.0.query_row("SELECT EXISTS(SELECT 1 FROM screenshot_receipts WHERE library=?1 AND path=?2 AND modified=?3 AND bytes=?4)",
            params![id,path,modified,bytes],|r|r.get(0))?;
        if done {
            continue;
        }
        if !active() {
            return Err(changed());
        }
        let input = Path::new(&path);
        let item = Item::automatic(&c.mount, Path::new(&c.source), input, c.players, c.room);
        let mut item = match item {
            Ok(v) => v,
            Err(e) => {
                error = Some(storage_error(e));
                continue;
            }
        };
        let meta = input.symlink_metadata().map_err(storage_error)?;
        if meta.len() as i64 != bytes
            || unix_time_millis(meta.modified().map_err(storage_error)?) != modified
        {
            error = Some(DatasetError::Context("截图已变更，等待重新索引".into()));
            continue;
        }
        item.apply_checked(db, &c.mount, &active)
            .await
            .map_err(storage_error)?;
        j.0.execute(
            "INSERT OR REPLACE INTO screenshot_hashes(path,modified,bytes,sha) VALUES(?1,?2,?3,?4)",
            params![path, modified, bytes, item.sha256()],
        )?;
        j.0.execute("INSERT OR REPLACE INTO screenshot_receipts(library,path,modified,bytes) VALUES(?1,?2,?3,?4)",params![id,path,modified,bytes])?;
        remaining -= 1;
        if remaining == 0 {
            break;
        }
    }
    if let Some(e) = error {
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_sync_postgres::dataset::collection::{connection_pool, connection_url};

    #[tokio::test]
    #[ignore = "requires an existing synthetic PNG and a mounted sakura_lab_* library"]
    async fn archive_worker_resumes_from_device_receipts() {
        let env = |name| std::env::var(name).unwrap();
        let options = connection_url(&env("VRCX_ARCHIVE_LAB_URL")).unwrap();
        assert!(options
            .get_database()
            .is_some_and(|s| s.starts_with("sakura_lab_")));
        let db = DatasetStore::new(connection_pool(options));
        let workspace = db.probe().await.unwrap().unwrap();
        let owner = env("VRCX_ARCHIVE_LAB_OWNER");
        let root = directory(Path::new(&env("VRCX_ARCHIVE_LAB_ROOT"))).unwrap();
        let id = env("VRCX_ARCHIVE_LAB_ID");
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("journal.sqlite3");
        let j = Journal::open(&db_path).unwrap();
        j.0.execute(
            "INSERT INTO binding(id,workspace,profile_id,connection) VALUES(1,?1,'profile','test')",
            [&workspace],
        )
        .unwrap();
        j.0.execute("INSERT INTO screenshot_archive(workspace,profile_id,owner,library,root,source,since,players,room)
            VALUES(?1,'profile',?2,?3,?4,?5,0,0,0)",params![workspace,owner,id,root.to_str().unwrap(),tmp.path().to_str().unwrap()]).unwrap();
        let b = j.binding().unwrap().unwrap();
        let c = config(&j, &b, &owner).unwrap().unwrap();
        assert!(config(&j, &b, "other").unwrap().is_none());
        c.mount.check().unwrap();
        let photo = db
            .screenshot_page(&c.mount.lib, Default::default(), 1)
            .await
            .unwrap()
            .pop()
            .unwrap();
        let (original, _) = c.mount.paths(&photo.sha256, "png").unwrap();
        let local = tmp.path().join("copy.png");
        std::fs::copy(original, &local).unwrap();
        let meta = local.metadata().unwrap();
        let files = vec![(
            local.to_str().unwrap().to_string(),
            unix_time_millis(meta.modified().unwrap()),
            meta.len() as i64,
        )];
        let active = || still_enabled(&j, &b, &c).unwrap();
        j.pause(true).unwrap();
        assert!(publish_batch(&j, &db, &c, files.clone(), active)
            .await
            .is_err());
        j.pause(false).unwrap();
        let mut missing = config(&j, &b, &owner).unwrap().unwrap();
        missing.mount.root = tmp.path().join("offline");
        assert!(publish_batch(&j, &db, &missing, files.clone(), active)
            .await
            .is_err());
        publish_batch(&j, &db, &c, files.clone(), active)
            .await
            .unwrap();
        drop(j);
        let reopened = Journal::open(&db_path).unwrap();
        // The receipt must skip all source and network work after restart.
        publish_batch(&reopened, &db, &missing, files, || {
            panic!("unexpected replay")
        })
        .await
        .unwrap();
        reopened.disconnect().unwrap();
        assert!(!still_enabled(&reopened, &b, &c).unwrap());
    }
}
