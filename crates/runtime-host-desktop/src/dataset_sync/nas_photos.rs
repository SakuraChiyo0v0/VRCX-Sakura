//! Existing NAS library. No filesystem writes, marker files or original hashes.
use super::{
    open_connection_parameters, Binding, DatasetError, DatasetSyncRuntime, Journal, Remote, Result,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use vrcx_0_media::screenshot_thumbnail::unix_time_millis;
use vrcx_0_outbound_adapters::screenshots::{
    screenshot_image_content_type, screenshot_library_entry_from_path,
};
use vrcx_0_persistence::screenshot_cache::ScreenshotLibraryEntry;
use vrcx_0_sync_postgres::dataset::DatasetStore;

fn invalid() -> DatasetError {
    DatasetError::Context("NAS 照片索引不可用，检查主目录、同步空间及本机索引".into())
}
fn readonly(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(c)
}
fn binding(base: &Path) -> Result<Binding> {
    Journal(readonly(&base.join("dataset-sync-state.sqlite3"))?)
        .binding()?
        .filter(|b| !b.paused && !b.connection.is_empty())
        .ok_or_else(invalid)
}
fn month(s: &str) -> bool {
    s.len() == 7
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[..4].iter().all(u8::is_ascii_digit)
        && matches!(s[5..].parse::<u8>(), Ok(1..=12))
}
fn fingerprint(s: String) -> String {
    use std::fmt::Write;
    Sha256::digest(s)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            write!(out, "{b:02x}").unwrap();
            out
        })
}
fn source(root: &str) -> Result<String> {
    if !root.starts_with(r"\\")
        || root.starts_with(r"\\?\")
        || root.starts_with(r"\\.\")
        || root[2..]
            .split('\\')
            .any(|s| s.is_empty() || s == ".." || s == ".")
    {
        return Err(invalid());
    }
    Ok(fingerprint(root.to_lowercase()))
}
fn id(v: &Value, prefix: &str) -> Option<String> {
    let s = v.as_str()?;
    let tail = s.strip_prefix(prefix)?;
    (tail.len() == 36
        && tail.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }))
    .then(|| s.to_owned())
}
fn record(rel: &str, e: &ScreenshotLibraryEntry) -> Value {
    let meta = e
        .metadata_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_default();
    let mut players: Vec<_> = meta["players"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| id(&p["id"], "usr_"))
        .collect();
    players.sort();
    players.dedup();
    let status = if meta.is_object() {
        "parsed"
    } else if e.error.is_some() || e.metadata_json.is_some() {
        "error"
    } else {
        "absent"
    };
    let mut row = json!({"relative_path":rel,"bytes":e.size_bytes,"modified_ms":e.modified_at,"captured_ms":e.captured_at_ms,
        "width":e.width,"height":e.height,"world_id":id(&json!(e.world_id),"wrld_"),"world_name":e.world_name.as_deref().map(|s|s.replace('\0',"")),
        "author_id":id(&meta["author"]["id"],"usr_"),"avatar_id":id(&meta["author"]["avatarId"],"avtr_"),
        "player_ids":players,"inferred":meta["inferredFromHistory"].as_bool().unwrap_or(false),"metadata_status":status});
    row["fingerprint"] = json!(fingerprint(row.to_string()));
    row
}
fn cached(base: &Path, root: &str) -> Result<BTreeMap<String, ScreenshotLibraryEntry>> {
    let db = readonly(&base.join("metadataCache.db"))?;
    let mut q=db.prepare("SELECT path,size_bytes,modified_at,width,height,world_id,world_name,captured_at_ms,metadata_json,error FROM screenshot_files WHERE scan_root=?1")?;
    let mut out = BTreeMap::new();
    let rows = q.query_map([root], |r| {
        Ok(ScreenshotLibraryEntry {
            path: r.get(0)?,
            size_bytes: r.get(1)?,
            modified_at: r.get(2)?,
            width: r.get(3)?,
            height: r.get(4)?,
            world_id: r.get(5)?,
            world_name: r.get(6)?,
            captured_at_ms: r.get(7)?,
            metadata_json: r.get(8)?,
            error: r.get(9)?,
            scan_root: root.into(),
            file_name: String::new(),
            folder_path: String::new(),
            created_at: None,
            captured_at: None,
        })
    })?;
    for row in rows {
        let row = row?;
        let Some(rel) = row
            .path
            .strip_prefix(root)
            .and_then(|p| p.strip_prefix('\\'))
        else {
            continue;
        };
        let Some((dir, name)) = rel.split_once('\\') else {
            continue;
        };
        if month(dir)
            && !name.contains(['\\', '/', ':'])
            && screenshot_image_content_type(Path::new(name)).is_some()
        {
            out.insert(format!("{dir}/{name}"), row);
        }
    }
    Ok(out)
}

#[derive(Default, Debug)]
pub struct Report {
    pub cached: usize,
    pub inspected: usize,
    pub photos: usize,
    pub parsed: usize,
    pub errors: usize,
    pub players: usize,
    pub pending: usize,
    pub written: u64,
    pub matched: usize,
}

type Months = BTreeMap<String, std::time::SystemTime>;

fn months(root: &str) -> Result<Months> {
    let mut result = Months::new();
    for entry in fs::read_dir(root).map_err(|_| invalid())? {
        let entry = entry.map_err(|_| invalid())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !month(&name) {
            continue;
        }
        let m = entry.metadata().map_err(|_| invalid())?;
        if m.is_dir() && !vrcx_0_screenshot_archive::storage::linked(&m) {
            result.insert(name, m.modified().map_err(|_| invalid())?);
        }
    }
    Ok(result)
}

fn collect(
    base: &Path,
    root: &str,
    known: Option<&std::collections::HashMap<String, (i64, String)>>,
) -> Result<(Report, Vec<Value>)> {
    let mut cache = cached(base, root)?;
    let mut report = Report {
        cached: cache.len(),
        ..Default::default()
    };
    let mut rows = vec![];
    for name in months(root)?.into_keys() {
        for file in fs::read_dir(Path::new(root).join(&name)).map_err(|_| invalid())? {
            let file = file.map_err(|_| invalid())?;
            let path = file.path();
            if screenshot_image_content_type(&path).is_none() {
                continue;
            }
            let m = file.metadata().map_err(|_| invalid())?;
            if !m.is_file() || vrcx_0_screenshot_archive::storage::linked(&m) || m.len() == 0 {
                continue;
            }
            let rel = format!("{name}/{}", file.file_name().to_str().ok_or_else(invalid)?);
            let modified = unix_time_millis(m.modified().map_err(|_| invalid())?);
            let entry = match cache
                .remove(&rel)
                .filter(|e| e.modified_at == modified && e.size_bytes == m.len() as i64)
            {
                Some(e) => e,
                None if known
                    .and_then(|v| v.get(&rel))
                    .is_some_and(|(ms, _)| *ms == modified) =>
                {
                    continue
                }
                None => {
                    report.inspected += 1;
                    let e =
                        screenshot_library_entry_from_path(root, &path, &m).ok_or_else(invalid)?;
                    let after = path.symlink_metadata().map_err(|_| invalid())?;
                    if after.len() != m.len()
                        || after.modified().ok() != m.modified().ok()
                        || vrcx_0_screenshot_archive::storage::linked(&after)
                    {
                        return Err(invalid());
                    }
                    e
                }
            };
            rows.push(record(&rel, &entry));
        }
    }
    report.photos = rows.len();
    for row in &rows {
        report.parsed += usize::from(row["metadata_status"] == "parsed");
        report.errors += usize::from(row["metadata_status"] == "error");
        report.players += row["player_ids"].as_array().map_or(0, Vec::len);
    }
    Ok((report, rows))
}
async fn publish(
    base: &Path,
    root: &str,
    b: &Binding,
    store: &DatasetStore,
    inventory: bool,
    apply: bool,
    active: impl Fn() -> bool,
) -> Result<Report> {
    let key = source(root)?;
    let versions = store.nas_photo_versions(&b.workspace, &key).await?;
    // Only an explicit initial import enables unattended updates for this root.
    if !inventory && versions.is_empty() {
        return Ok(Report::default());
    }
    let (mut report, rows) = collect(base, root, (!inventory).then_some(&versions))?;
    let mut pending = Vec::new();
    for row in &rows {
        let rel = row["relative_path"].as_str().ok_or_else(invalid)?;
        match versions.get(rel) {
            Some((_, hash)) if row["fingerprint"] == *hash => report.matched += 1,
            Some((modified, _))
                if *modified > row["modified_ms"].as_i64().ok_or_else(invalid)? =>
            {
                ()
            }
            _ => pending.push(row.clone()),
        }
    }
    report.pending = pending.len();
    if apply && !pending.is_empty() {
        report.written = store
            .write_nas_photos(&b.workspace, &key, &pending, inventory, || {
                active()
                    && binding(base).is_ok_and(|now| {
                        now.workspace == b.workspace
                            && now.profile_id == b.profile_id
                            && now.connection == b.connection
                    })
            })
            .await?;
        let after = store.nas_photo_versions(&b.workspace, &key).await?;
        report.matched = rows
            .iter()
            .filter(|r| {
                after
                    .get(r["relative_path"].as_str().unwrap_or_default())
                    .is_some_and(|(_, h)| r["fingerprint"] == *h)
            })
            .count();
    }
    Ok(report)
}

pub async fn index_existing(
    base: &Path,
    root: &str,
    workspace: &str,
    apply: bool,
) -> Result<Report> {
    let b = binding(base)?;
    if b.workspace != workspace {
        return Err(invalid());
    }
    vrcx_0_persistence::secrets::init_secrets(
        vrcx_0_platform::machine_key::derive_secrets_key(),
        false,
    );
    let params = open_connection_parameters(&b.connection).ok_or_else(invalid)?;
    let input = serde_json::from_str(&params).map_err(|_| invalid())?;
    let remote = Remote::new(&input)?;
    let store = remote.backend.screenshot_store().ok_or_else(invalid)?;
    publish(base, root, &b, &store, true, apply, || true).await
}

pub(super) struct Checkpoint {
    workspace: String,
    profile: String,
    source: String,
    months: Months,
    stamp: (i64, i64, i64, i64),
    at: std::time::Instant,
}

impl DatasetSyncRuntime {
    pub async fn nas_photo_status(
        &self,
        screenshots: &crate::DesktopScreenshotRuntime,
    ) -> Result<super::ArchiveStatus> {
        let root = screenshots.directories().primary();
        let key = source(root)?;
        let (_, b, r) = self.active()?;
        let count = if b.paused {
            0
        } else {
            self.check_profile(&b).await?;
            r.backend
                .screenshot_store()
                .ok_or_else(invalid)?
                .nas_photo_count(&b.workspace, &key)
                .await?
        };
        Ok(super::ArchiveStatus {
            workspace: b.workspace,
            root: Some(root.into()),
            in_place: Some(true),
            verified: count.try_into().map_err(|_| invalid())?,
            players: true,
            room: false,
            failure: None,
        })
    }

    pub async fn nas_photo_tick(
        &self,
        screenshots: &crate::DesktopScreenshotRuntime,
        active: impl Fn() -> bool,
    ) -> Result<Report> {
        self.tick_existing_root(screenshots.directories().primary(), active)
            .await
    }

    pub(super) async fn tick_existing_root(
        &self,
        root: &str,
        active: impl Fn() -> bool,
    ) -> Result<Report> {
        if source(root).is_err() || !self.has_connection() {
            return Ok(Report::default());
        }
        let (_, b, r) = self.active()?;
        if b.paused || !active() {
            return Ok(Report::default());
        }
        self.check_profile(&b).await?;
        let store = r.backend.screenshot_store().ok_or_else(invalid)?;
        let key = source(root)?;
        let folders = months(root)?;
        let stamp=readonly(&self.app_data.join("metadataCache.db"))?.query_row(
            "SELECT count(*),coalesce(max(modified_at),0),coalesce(max(indexed_at),0),coalesce(sum(indexed_at),0) FROM screenshot_files WHERE scan_root=?1",
            [root],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        if self
            .photo_checkpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| {
                c.workspace == b.workspace
                    && c.profile == b.profile_id
                    && c.source == key
                    && c.months == folders
                    && c.stamp == stamp
                    && c.at.elapsed().as_secs() < 900
            })
        {
            return Ok(Report::default());
        }
        let report = publish(&self.app_data, root, &b, &store, false, true, active).await?;
        *self
            .photo_checkpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Checkpoint {
            workspace: b.workspace,
            profile: b.profile_id,
            source: key,
            stamp,
            months: folders,
            at: std::time::Instant::now(),
        });
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_binding_cannot_publish() {
        let temp = tempfile::tempdir().unwrap();
        let mut j = Journal::open(&temp.path().join("dataset-sync-state.sqlite3")).unwrap();
        j.bind(
            "space",
            "profile",
            "opaque",
            super::super::DatasetUploads::default(),
            &Default::default(),
        )
        .unwrap();
        assert!(binding(temp.path()).is_ok());
        j.pause(true).unwrap();
        assert!(binding(temp.path()).is_err());
    }
    #[test]
    fn index_only_direct_month_children_and_allowlisted_fields() {
        let temp = tempfile::tempdir().unwrap();
        let db = Connection::open(temp.path().join("metadataCache.db")).unwrap();
        db.execute_batch("CREATE TABLE screenshot_files(path,scan_root,size_bytes,modified_at,width,height,world_id,world_name,captured_at_ms,metadata_json,error)").unwrap();
        let root = r"\\nas\photos";
        let user = "usr_00000000-0000-0000-0000-000000000001";
        let meta=json!({"room":"private","players":[{"id":user,"name":"private"},{"id":user},{"id":"private"}]}).to_string();
        for name in [
            r"2026-03\a.png",
            r"2026-13\b.png",
            r"2026-03\Stickers\c.png",
        ] {
            db.execute(
                "INSERT INTO screenshot_files VALUES(?1,?2,12,100,20,30,NULL,NULL,100,?3,NULL)",
                [&format!(r"{root}\{name}"), root, &meta],
            )
            .unwrap();
        }
        let cache = cached(temp.path(), root).unwrap();
        assert_eq!(cache.len(), 1);
        let path = "2026-03/a.png";
        let row = record(path, &cache[path]);
        assert_eq!(row["player_ids"], json!([user]));
        assert!(!row.to_string().contains("private"));
        assert!(!row.to_string().contains("nas"));
        assert!(source(r"\\nas\photos\..").is_err());
    }

    #[tokio::test]
    #[ignore = "requires a new sakura_lab_nas_* DB and synthetic NAS archive"]
    async fn nas_arrival_without_game_log() {
        use super::super::{
            connection::dataset_connection_options, tests::new_profile, DatasetUploads,
        };
        use vrcx_0_persistence::screenshot_cache::MetadataCacheDb;
        use vrcx_0_sync_postgres::dataset::collection::connection_pool;
        let lab = std::env::var("VRCX_NAS_TEST_DB").unwrap();
        assert!(
            lab.starts_with("sakura_lab_nas_")
                && lab.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        );
        let base = std::path::PathBuf::from(std::env::var_os("VRCX_NAS_TEST_PROFILE").unwrap());
        let folder = std::env::var("VRCX_NAS_TEST_ROOT").unwrap();
        assert!(folder.starts_with(r"\\") && folder.contains(r"\Sakura-Test-"));
        let fixtures: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|e| e == "png") && p.file_stem().unwrap().len() == 64
            })
            .take(2)
            .collect();
        assert_eq!(fixtures.len(), 2);
        let dir = tempfile::Builder::new()
            .prefix("nas-increment-")
            .tempdir_in(&folder)
            .unwrap();
        let root = dir.path().to_str().unwrap();
        let month = dir.path().join("2026-12");
        fs::create_dir(&month).unwrap();
        fs::copy(&fixtures[0], month.join("initial.png")).unwrap();
        vrcx_0_persistence::secrets::init_secrets(
            vrcx_0_platform::machine_key::derive_secrets_key(),
            false,
        );
        let params = open_connection_parameters(&binding(&base).unwrap().connection).unwrap();
        let (opts, _) =
            dataset_connection_options(&serde_json::from_str(&params).unwrap()).unwrap();
        let pool = connection_pool(opts.database(&lab));
        let actual: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(actual, lab);
        let store = DatasetStore::new(pool.clone());
        assert!(store.probe().await.unwrap().is_none());
        let workspace = store.initialize().await.unwrap();
        let temp = tempfile::tempdir().unwrap();
        let (_, runtime) = new_profile(temp.path());
        let _cache = MetadataCacheDb::new(&temp.path().join("metadataCache.db")).unwrap();
        let profile = runtime.db.ensure_profile_id().unwrap();
        let mut journal = Journal::open(&runtime.journal_path).unwrap();
        journal
            .bind(
                &workspace,
                &profile,
                "lab",
                DatasetUploads::default(),
                &Default::default(),
            )
            .unwrap();
        *runtime.remote.write().unwrap() = Some(Remote {
            backend: std::sync::Arc::new(store.clone()),
            target: "lab".into(),
        });
        let initial = publish(
            temp.path(),
            root,
            &binding(temp.path()).unwrap(),
            &store,
            true,
            true,
            || true,
        )
        .await
        .unwrap();
        assert_eq!(initial.written, 1);
        let tick = || runtime.tick_existing_root(root, || true);
        assert_eq!(tick().await.unwrap().written, 0);
        println!("baseline=1; local cache empty; starting 30s polling");
        let ((), report) = tokio::join!(
            async {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                fs::copy(&fixtures[1], month.join("arrival.png")).unwrap();
            },
            async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                tick().await.unwrap()
            }
        );
        println!("arrival {report:?}");
        assert_eq!(report.written, 1);
        let rows:Vec<(String,i64,String)>=sqlx::query_as("SELECT relative_path,bytes,metadata_status FROM vrcx_sakura_dataset.nas_photo_metadata ORDER BY relative_path").fetch_all(&pool).await.unwrap();
        println!("readback {rows:?}");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, "2026-12/arrival.png");
        assert_eq!(rows[0].1 as u64, fs::metadata(&fixtures[1]).unwrap().len());
        assert_eq!(tick().await.unwrap().written, 0);
        for (fixture, name) in fixtures.iter().zip(["initial.png", "arrival.png"]) {
            assert_eq!(
                fs::read(fixture).unwrap(),
                fs::read(month.join(name)).unwrap()
            );
        }
        assert_eq!(fs::read_dir(&month).unwrap().count(), 2);
        println!("repeat=0; both test images byte-identical");
        pool.close().await;
        dir.close().unwrap();
    }
}
