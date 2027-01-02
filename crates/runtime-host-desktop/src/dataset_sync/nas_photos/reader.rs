use super::*;
use vrcx_0_core::screenshots::{PlayerDetail, ScreenshotMetadata};

fn prefer_local(
    root: &str,
    local: &str,
    cache: &MetadataCacheDb,
    entries: &mut Vec<ScreenshotLibraryEntry>,
    missing: &mut HashSet<String>,
) {
    let states = cache.library_file_states(local);
    entries.retain(|e| {
        let path = format!("{local}{}", &e.path[root.len()..]);
        let mirrored = states
            .get(&path)
            .is_some_and(|s| s.size_bytes == e.size_bytes && s.modified_at == e.modified_at);
        if mirrored {
            missing.insert(e.path.clone());
        }
        !mirrored
    });
}

fn photo_path(root: &str, relative: &str) -> Option<(String, String, String)> {
    let (dir, name) = relative.split_once('/')?;
    if !month(dir)
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
        || name.ends_with([' ', '.'])
        || screenshot_image_content_type(Path::new(name)).is_none()
    {
        return None;
    }
    let stem = name.split('.').next()?.trim_end().to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
    {
        return None;
    }
    let folder = format!(r"{root}\{dir}");
    Some((format!(r"{folder}\{name}"), folder, name.into()))
}

fn entry(root: &str, row: &Value) -> Option<ScreenshotLibraryEntry> {
    let (path, folder_path, file_name) = photo_path(root, row["relative_path"].as_str()?)?;
    let size_bytes = row["bytes"].as_i64().filter(|n| *n > 0)?;
    let captured_at_ms = row["captured_ms"].as_i64()?;
    let world_id = id(&row["world_id"], "wrld_");
    let world_name = row["world_name"].as_str().map(str::to_owned);
    let captured_at =
        chrono::DateTime::from_timestamp_millis(captured_at_ms).map(|t| t.to_rfc3339());
    let metadata_json = if row["metadata_status"] == "parsed" {
        let mut meta = ScreenshotMetadata::default();
        meta.author.id = id(&row["author_id"], "usr_").unwrap_or_default();
        meta.author.avatar_id = id(&row["avatar_id"], "avtr_");
        meta.world.id = world_id.clone().unwrap_or_default();
        meta.world.name = world_name.clone();
        meta.timestamp = captured_at.clone();
        meta.inferred_from_history = row["inferred"].as_bool();
        meta.players = row["player_ids"]
            .as_array()?
            .iter()
            .filter_map(|v| id(v, "usr_"))
            .map(|id| PlayerDetail {
                id,
                ..Default::default()
            })
            .collect();
        Some(serde_json::to_string(&meta).ok()?)
    } else {
        None
    };
    let dimension = |k: &str| {
        row[k]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|n| *n > 0)
    };
    Some(ScreenshotLibraryEntry {
        scan_root: root.into(),
        path,
        folder_path,
        file_name,
        size_bytes,
        modified_at: row["modified_ms"].as_i64()?,
        created_at: None,
        width: dimension("width"),
        height: dimension("height"),
        world_id,
        world_name,
        captured_at,
        captured_at_ms,
        metadata_json,
        error: None,
    })
}

impl DatasetSyncRuntime {
    pub(crate) async fn read_nas_index(
        &self,
        root: &str,
        cache: &MetadataCacheDb,
        background: bool,
        active: impl Fn() -> bool,
    ) -> Result<Option<ScreenshotLibraryScanStatus>> {
        self.merge_photo_snapshot(root, None, cache, background, active)
            .await
    }

    pub(super) async fn merge_photo_snapshot(
        &self,
        root: &str,
        local: Option<&str>,
        cache: &MetadataCacheDb,
        background: bool,
        active: impl Fn() -> bool,
    ) -> Result<Option<ScreenshotLibraryScanStatus>> {
        let Ok(key) = source(root) else {
            return Ok(None);
        };
        if !self.has_connection() || !active() {
            return Ok(None);
        }
        let (_, b, r) = self.active()?;
        if b.paused {
            return Ok(None);
        }
        self.check_profile(&b).await?;
        let store = r.backend.screenshot_store().ok_or_else(invalid)?;
        let previous = self
            .photo_checkpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|c| {
                background
                    && c.workspace == b.workspace
                    && c.profile == b.profile_id
                    && c.source == key
            })
            .map(|c| c.revision.clone());
        let Some(snapshot) = store
            .nas_photo_snapshot(&b.workspace, &key, previous)
            .await?
        else {
            return Ok(None);
        };
        let mut entries = Vec::with_capacity(snapshot.rows.len());
        for row in snapshot.rows {
            if !active() {
                return Err(invalid());
            }
            if !snapshot
                .missing
                .contains(row["relative_path"].as_str().ok_or_else(invalid)?)
            {
                entries.push(entry(root, &row).ok_or_else(invalid)?);
            }
        }
        let mut missing: HashSet<String> = snapshot
            .missing
            .iter()
            .filter_map(|p| photo_path(root, p).map(|(path, _, _)| path))
            .collect();
        if let Some(local) = local.filter(|_| !entries.is_empty()) {
            prefer_local(root, local, cache, &mut entries, &mut missing);
        }
        self.check_profile(&b).await?;
        if !active() || !binding(&self.app_data).is_ok_and(|now| same_binding(&now, &b)) {
            return Err(invalid());
        }
        let (count, removed) = cache
            .merge_nas_entries(root, &entries, &missing)
            .map_err(|_| DatasetError::Local)?;
        *self
            .photo_checkpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Checkpoint {
            workspace: b.workspace,
            profile: b.profile_id,
            source: key,
            revision: snapshot.revision,
        });
        let changed = count.try_into().unwrap_or(u32::MAX);
        Ok(Some(ScreenshotLibraryScanStatus {
            indexed: changed,
            changed,
            skipped: (entries.len() - count).try_into().unwrap_or(u32::MAX),
            deleted: removed.try_into().unwrap_or(u32::MAX),
            last_scan_at: Some(chrono::Utc::now().to_rfc3339()),
            ..Default::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_core::screenshots::ScreenshotFilter;

    const ROOT: &str = r"\\server\photos";
    const USER: &str = "usr_00000000-0000-0000-0000-000000000001";
    const WORLD: &str = "wrld_00000000-0000-0000-0000-000000000002";
    const AVATAR: &str = "avtr_00000000-0000-0000-0000-000000000003";

    fn sample() -> ScreenshotLibraryEntry {
        entry(
            ROOT,
            &json!({"relative_path":"2026-09/一.png","bytes":72,"modified_ms":1000,
            "captured_ms":500,"world_id":WORLD,"world_name":"Test","author_id":USER,
            "player_ids":[USER,"invalid"],"avatar_id":AVATAR,"inferred":true,
            "metadata_status":"parsed","width":10,"height":12,"note":"private"}),
        )
        .unwrap()
    }

    #[test]
    fn mirror_yields_to_local_until_version_changes_or_local_is_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MetadataCacheDb::new(&dir.path().join("metadataCache.db")).unwrap();
        let mut row = sample();
        let local = r"D:\Photos";
        let mut copy = row.clone();
        copy.path = copy.path.replacen(ROOT, local, 1);
        copy.scan_root = local.into();
        copy.folder_path = copy.folder_path.replacen(ROOT, local, 1);
        cache
            .replace_library_entries(local, &HashSet::new(), &[copy], false)
            .unwrap();
        let visible = |item: &ScreenshotLibraryEntry| {
            let mut entries = vec![item.clone()];
            let mut missing = HashSet::new();
            prefer_local(ROOT, local, &cache, &mut entries, &mut missing);
            assert_eq!(entries.is_empty(), missing.contains(&item.path));
            !entries.is_empty()
        };
        assert!(!visible(&row));
        row.modified_at += 1;
        assert!(visible(&row));
        row.modified_at -= 1;
        cache
            .replace_library_entries(local, &HashSet::new(), &[], true)
            .unwrap();
        assert!(visible(&row));
    }

    #[test]
    fn rejects_non_photo_paths() {
        for rel in [
            "../a.png",
            "2026-00/a.png",
            "2026-+2/a.png",
            "2026-12/a/b.png",
            "2026-12/..\\other.png",
            "2026-12/C:bad.png",
            "2026-12/aux.png",
            "2026-12/a.exe",
            "2026-12/\\\\nas\\other.png",
            "2026-12/one.png:two.jpg",
        ] {
            assert!(photo_path(ROOT, rel).is_none(), "{rel}");
        }
    }

    #[test]
    fn searchable_projection_cannot_overwrite_local_details_or_be_republished() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MetadataCacheDb::new(&dir.path().join("metadataCache.db")).unwrap();
        let mut row = sample();
        let empty = HashSet::new();
        let import = |row: &ScreenshotLibraryEntry| {
            cache
                .merge_nas_entries(ROOT, std::slice::from_ref(row), &empty)
                .unwrap()
        };
        assert_eq!(import(&row), (1, 0));
        assert_eq!(import(&row), (0, 0));
        assert!(cached(dir.path(), ROOT).unwrap().is_empty());
        let filter = ScreenshotFilter {
            people: vec![USER.into()],
            world_ids: vec![WORLD.into()],
            ..Default::default()
        };
        let query = || {
            cache
                .query_screenshots_for_roots(&[ROOT.into()], &filter, None)
                .unwrap()
        };
        let result = query();
        assert_eq!(result.total, 1);
        assert_eq!(result.images[0].path, r"\\server\photos\2026-09\一.png");
        let meta = result.images[0].metadata.as_ref().unwrap();
        assert_eq!(meta.author.avatar_id.as_deref(), Some(AVATAR));
        assert_eq!(meta.inferred_from_history, Some(true));
        assert_eq!(meta.players.len(), 1);
        assert!(meta.note.is_none());
        let full = json!({"author":{"id":USER},"world":{"id":WORLD},"players":[{"id":USER,"displayName":"Local"}],"note":"local only"});
        let mut local = row.clone();
        local.metadata_json = Some(full.to_string());
        cache
            .replace_library_entries(ROOT, &empty, &[local], false)
            .unwrap();
        assert_eq!(import(&row), (0, 0));
        assert_eq!(
            query().images[0].metadata.as_ref().unwrap().note.as_deref(),
            Some("local only")
        );
        row.modified_at -= 1;
        assert_eq!(import(&row), (0, 0));
        row.modified_at += 2;
        assert_eq!(import(&row), (1, 0));
        assert_eq!(
            cache
                .merge_nas_entries(ROOT, &[], &HashSet::from([row.path]))
                .unwrap(),
            (0, 1)
        );
        assert_eq!(query().total, 0);
    }
}
