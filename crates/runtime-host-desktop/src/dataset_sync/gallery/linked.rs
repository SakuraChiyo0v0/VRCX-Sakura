use super::*;
use crate::DesktopScreenshotRuntime;
use std::{collections::HashSet, fs::File, path::Path};
use vrcx_0_core::screenshots::{
    PlayerDetail, ScreenshotFilter, ScreenshotLibraryImage as Image, ScreenshotMetadata,
    ScreenshotTimeWindow,
};
use vrcx_0_media::screenshot_thumbnail::unix_time_millis;
use vrcx_0_screenshot_archive::storage::{digest, linked};
use vrcx_0_sync_postgres::dataset::screenshots::Photo;

fn image(lib: &Library, p: Photo) -> Image {
    let mut meta = ScreenshotMetadata::default();
    meta.author.id = p.author_id.unwrap_or_default();
    meta.author.avatar_id = p.avatar_id;
    meta.world.id = p.world_id.clone().unwrap_or_default();
    meta.world.name = p.world_name.clone();
    meta.world.instance_id = p.instance_id.unwrap_or_default();
    meta.inferred_from_history = Some(p.inferred);
    meta.players = p
        .players
        .into_iter()
        .map(|id| PlayerDetail {
            id,
            ..Default::default()
        })
        .collect();
    // This opaque reference is never passed to a filesystem command.
    Image {
        path: format!(
            "sakura-gallery:{}",
            serde_json::json!([lib.owner, lib.workspace, lib.id.to_string(), p.sha256])
        ),
        file_name: format!("{}.{}", p.sha256, p.format),
        size_bytes: p.size_bytes,
        modified_at: p.captured_ms,
        captured_at_ms: p.captured_ms,
        width: Some(p.width),
        height: Some(p.height),
        world_name: p.world_name,
        world_id: p.world_id,
        metadata: Some(meta),
        ..Default::default()
    }
}

fn local_hash(j: &Journal, row: &Image) -> Result<Option<String>> {
    let path = Path::new(&row.path);
    let unchanged = || {
        path.symlink_metadata().is_ok_and(|m| {
            m.is_file()
                && !linked(&m)
                && m.len() as i64 == row.size_bytes
                && m.modified()
                    .is_ok_and(|t| unix_time_millis(t) == row.modified_at)
        })
    };
    if !unchanged() {
        return Ok(None);
    }
    let saved =
        j.0.query_row(
            "SELECT sha FROM screenshot_hashes WHERE path=?1 AND modified=?2 AND bytes=?3",
            params![row.path, row.modified_at, row.size_bytes],
            |r| r.get(0),
        )
        .optional()?;
    if saved.is_some() {
        return Ok(saved);
    }
    let Some(hash) = File::open(path).ok().and_then(|f| digest(f).ok()) else {
        return Ok(None);
    };
    if !unchanged() {
        return Ok(None);
    }
    j.0.execute(
        "INSERT OR REPLACE INTO screenshot_hashes(path,modified,bytes,sha) VALUES(?1,?2,?3,?4)",
        params![row.path, row.modified_at, row.size_bytes, hash],
    )?;
    Ok(Some(hash))
}

fn merge(
    local: Vec<Image>,
    shared: Vec<(String, Image)>,
    mut hash: impl FnMut(&Image) -> Result<Option<String>>,
) -> Result<Vec<Image>> {
    let sizes: HashSet<_> = shared.iter().map(|(_, i)| i.size_bytes).collect();
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for row in local {
        if sizes.contains(&row.size_bytes) && hash(&row)?.is_some_and(|h| !seen.insert(h)) {
            continue;
        }
        rows.push(row);
    }
    for (sha, row) in shared {
        if seen.insert(sha) {
            rows.push(row)
        }
    }
    rows.sort_by(|a, b| {
        b.captured_at_ms
            .cmp(&a.captured_at_ms)
            .then(a.path.cmp(&b.path))
    });
    Ok(rows)
}

fn mounted_ids(j: &Journal, b: &Binding, owner: &str) -> Result<Vec<String>> {
    let ids=j.0.prepare("SELECT library FROM screenshot_read_mount WHERE workspace=?1 AND profile_id=?2 AND owner=?3 UNION SELECT library FROM screenshot_archive WHERE workspace=?1 AND profile_id=?2 AND owner=?3 ORDER BY library")?
            .query_map(params![b.workspace,b.profile_id,owner],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

impl DatasetSyncRuntime {
    /// Only resolve imported fingerprints. No local path remapping, directory
    /// indexing or downloading originals on mount. Bytes are verified on open.
    pub async fn gallery_favorites(
        &self,
        owner: &str,
        service: vrcx_0_application::media::ScreenshotFavorites,
    ) -> Result<Vec<(String, Image)>> {
        if !self.has_connection() {
            return Ok(vec![]);
        }
        let (j, b, _) = self.active()?;
        if b.paused {
            return Ok(vec![]);
        }
        let ids = mounted_ids(&j, &b, owner)?;
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let pending = tokio::task::spawn_blocking(move || service.pending_synced())
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| DatasetError::Local)?;
        let mut remaining: std::collections::BTreeMap<_, _> = pending
            .into_iter()
            .map(|f| (f.fingerprint.sha256, (f.fingerprint.size_bytes, f.path)))
            .collect();
        if remaining.is_empty() {
            return Ok(vec![]);
        }
        self.check_profile(&b).await?;
        let (_, _, store) = self.gallery_context(Some(&b.workspace))?;
        let mut images = vec![];
        for id in ids {
            if remaining.is_empty() {
                break;
            }
            let root = read_root(&j, &b, owner, &id)?.ok_or_else(offline)?;
            let mount = Mount {
                root,
                lib: Library {
                    workspace: b.workspace.clone(),
                    owner: owner.into(),
                    id: id.parse().map_err(|_| unavailable())?,
                },
            };
            let Ok(mount) = tokio::task::spawn_blocking(move || mount.check().map(|_| mount))
                .await
                .map_err(|_| offline())?
            else {
                tracing::warn!("Favorite gallery offline");
                continue;
            };
            let hashes: Vec<_> = remaining.keys().cloned().collect();
            for batch in hashes.chunks(256) {
                let rows = store.screenshot_matches(&mount.lib, batch).await?;
                let current = self.gallery_recheck(&b)?;
                if read_root(&current, &b, owner, &id)?.as_ref() != Some(&mount.root) {
                    return Err(unavailable());
                }
                for p in rows {
                    if let Some((_, placeholder)) = remaining
                        .remove(&p.sha256)
                        .filter(|(bytes, _)| *bytes == p.size_bytes)
                    {
                        images.push((placeholder, image(&mount.lib, p)));
                    }
                }
            }
        }
        self.check_profile(&b).await?;
        self.gallery_recheck(&b)?;
        Ok(images)
    }

    // Resolve the local placeholder, never treat a gallery reference as a path.
    // No PG round trip is needed to unstar a previously loaded photo offline.
    pub fn remove_gallery_favorite(
        &self,
        owner: &str,
        path: &str,
        service: &vrcx_0_application::media::ScreenshotFavorites,
    ) -> Result<()> {
        let [user, workspace, id, sha]: [String; 4] = serde_json::from_str(
            path.strip_prefix("sakura-gallery:")
                .ok_or_else(unavailable)?,
        )
        .map_err(|_| unavailable())?;
        let (j, b, _) = self.gallery_context(Some(&workspace))?;
        if user != owner || read_root(&j, &b, owner, &id)?.is_none() {
            return Err(unavailable());
        }
        let pending = service.pending_synced().map_err(|_| DatasetError::Local)?;
        let row = pending
            .iter()
            .find(|f| f.fingerprint.sha256 == sha)
            .ok_or_else(unavailable)?;
        service
            .set_favorite(&row.path, false)
            .map_err(|_| DatasetError::Local)
    }

    pub async fn recap_gallery(
        &self,
        screenshots: &DesktopScreenshotRuntime,
        input: &vrcx_0_contracts::annual_recap::AnnualRecapInput,
    ) -> Option<Vec<Image>> {
        let year = vrcx_0_application_activity::annual_recap::annual_recap_year(input)?;
        let start = |y| {
            chrono::NaiveDate::from_ymd_opt(y, 1, 1)?
                .and_hms_opt(0, 0, 0)?
                .and_utc()
                .timestamp_millis()
                .checked_sub(input.utc_offset_minutes.checked_mul(60_000)?)
        };
        let bounds = (start(year)?, start(year + 1)?);
        match self
            .linked_screenshots(
                screenshots,
                input.owner_user_id.as_str(),
                "year",
                "",
                Some(bounds),
            )
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error,"Shared recap unavailable, using local screenshots");
                None
            }
        }
    }

    pub async fn linked_screenshots(
        &self,
        screenshots: &DesktopScreenshotRuntime,
        owner: &str,
        kind: &str,
        id: &str,
        bounds: Option<(i64, i64)>,
    ) -> Result<Option<Vec<Image>>> {
        if !self.has_connection() {
            return Ok(None);
        }
        let (j, b, _) = self.active()?;
        if b.paused {
            return Ok(None);
        }
        let ids = mounted_ids(&j, &b, owner)?;
        if ids.is_empty() {
            return Ok(None);
        }
        let (_, _, store) = self.gallery_context(Some(&b.workspace))?;
        self.check_profile(&b).await?;
        let mut filter = ScreenshotFilter::default();
        match kind {
            "world" if !id.is_empty() => filter.world_ids.push(id.into()),
            "avatar" if !id.is_empty() => filter.text = id.into(),
            "player" if !id.is_empty() => filter.people.push(id.into()),
            "year" | "journey" if bounds.is_some() => (),
            _ => return Err(unavailable()),
        }
        let mut shared = Vec::new();
        for key in ids {
            let lib = Library {
                workspace: b.workspace.clone(),
                owner: owner.to_owned(),
                id: key.parse().map_err(|_| unavailable())?,
            };
            let root = read_root(&j, &b, owner, &key)?.ok_or_else(offline)?;
            let mount = Mount { lib, root };
            let mount = tokio::task::spawn_blocking(move || mount.check().map(|_| mount))
                .await
                .map_err(|_| offline())?;
            let Ok(mount) = mount else {
                tracing::warn!("Skipping offline screenshot library");
                continue;
            };
            let mut cursor = bounds.map(|(_, end)| (end, String::new()));
            loop {
                let page = store
                    .screenshot_page(
                        &mount.lib,
                        Filter {
                            world: (kind == "world").then_some(id),
                            avatar: (kind == "avatar").then_some(id),
                            player: (kind == "player").then_some(id),
                            before: cursor.as_ref().map(|(t, s)| (*t, s.as_str())),
                        },
                        256,
                    )
                    .await
                    .map_err(|_| unavailable())?;
                let full = page.len() == 256;
                cursor = page.last().map(|p| (p.captured_ms, p.sha256.clone()));
                for p in page {
                    if bounds.is_some_and(|(start, end)| {
                        p.captured_ms < start
                            || p.captured_ms >= end
                            || kind == "year"
                                && p.author_id
                                    .as_deref()
                                    .is_some_and(|a| !a.is_empty() && a != owner)
                    }) {
                        continue;
                    }
                    shared.push((p.sha256.clone(), image(&mount.lib, p)));
                }
                if !full
                    || bounds
                        .is_some_and(|(start, _)| cursor.as_ref().is_some_and(|(t, _)| *t < start))
                {
                    break;
                }
            }
        }
        if shared.is_empty() {
            return Ok(None);
        }
        self.gallery_recheck(&b)?;
        let runtime = screenshots.clone();
        let owner = owner.to_owned();
        let journey = kind == "journey";
        let rows = tokio::task::spawn_blocking(move || {
            let local = if let Some((start, end)) = bounds.filter(|_| journey) {
                runtime
                    .screenshots_in_windows(
                        &[ScreenshotTimeWindow {
                            from_ms: start,
                            to_ms: end - 1,
                        }],
                        -1,
                        false,
                        "",
                    )
                    .map_err(|_| unavailable())?
                    .into_iter()
                    .next()
                    .map(|w| w.images)
                    .unwrap_or_default()
            } else if let Some((start, end)) = bounds {
                let dirs = runtime.directories();
                let roots: Vec<_> = std::iter::once(dirs.primary().to_owned())
                    .chain(
                        dirs.external()
                            .into_iter()
                            .filter(|d| d.online && !d.overlaps_primary)
                            .map(|d| d.path),
                    )
                    .collect();
                runtime
                    .recap_screenshots_in_windows(
                        &roots,
                        &[ScreenshotTimeWindow {
                            from_ms: start,
                            to_ms: end - 1,
                        }],
                        -1,
                        &owner,
                    )
                    .map_err(|_| unavailable())?
                    .into_iter()
                    .next()
                    .map(|w| w.images)
                    .unwrap_or_default()
            } else if let Some(world) = filter.world_ids.first() {
                runtime
                    .world_screenshots(world)
                    .map_err(|_| unavailable())?
            } else {
                runtime
                    .query(&filter, None)
                    .map_err(|_| unavailable())?
                    .images
            };
            merge(local, shared, |row| {
                if runtime.ensure_read_allowed(&row.path).is_ok() {
                    local_hash(&j, row)
                } else {
                    Ok(None)
                }
            })
        })
        .await
        .map_err(|_| unavailable())??;
        self.gallery_recheck(&b)?;
        Ok(Some(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(path: &str, size: i64, time: i64) -> Image {
        Image {
            path: path.into(),
            size_bytes: size,
            captured_at_ms: time,
            ..Default::default()
        }
    }
    #[test]
    fn prefers_local_and_does_not_treat_equal_length_as_equal_content() {
        let local = vec![
            row("local", 3, 10),
            row("collision", 3, 12),
            row("unrelated", 4, 14),
            row("unknown", 3, 8),
        ];
        let shared = vec![
            ("a".into(), row("duplicate", 3, 100)),
            ("b".into(), row("second", 3, 11)),
            ("b".into(), row("alias", 3, 11)),
        ];
        let rows = merge(local, shared, |r| {
            Ok(match r.path.as_str() {
                "local" => Some("a".into()),
                "collision" => Some("c".into()),
                "unknown" => None,
                _ => panic!("unrelated file was read"),
            })
        })
        .unwrap();
        assert_eq!(
            rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            ["unrelated", "collision", "second", "local", "unknown"]
        );
    }
    #[test]
    fn invalidates_hash_if_source_changes_or_disappears() {
        let temp = tempfile::tempdir().unwrap();
        let j = Journal::open(&temp.path().join("index.db")).unwrap();
        let file = temp.path().join("sample.png");
        std::fs::write(&file, b"abc").unwrap();
        let mut item = row(file.to_str().unwrap(), 3, 1);
        item.modified_at = unix_time_millis(file.metadata().unwrap().modified().unwrap());
        let sha = digest(&b"abc"[..]).unwrap();
        assert_eq!(local_hash(&j, &item).unwrap().as_ref(), Some(&sha));
        assert_eq!(local_hash(&j, &item).unwrap().as_ref(), Some(&sha));
        std::fs::write(&file, b"more").unwrap();
        assert_eq!(local_hash(&j, &item).unwrap(), None);
        std::fs::remove_file(file).unwrap();
        assert_eq!(local_hash(&j, &item).unwrap(), None);
    }
}
