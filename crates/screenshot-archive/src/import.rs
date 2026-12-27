use crate::storage::{digest, directory, linked, verify, Mount};
use anyhow::{ensure, Context, Result};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};
use tempfile::{Builder, NamedTempFile};
use vrcx_0_core::{
    screenshots::screenshot_capture_time,
    vrchat_ids::{is_avatar_id, is_user_id, is_world_id},
};
use vrcx_0_media::{
    screenshot_metadata::{get_screenshot_metadata, native_author_conflicts},
    screenshot_thumbnail::{
        encode_screenshot_thumbnail_webp, unix_time_millis, validate_screenshot_thumbnail_source,
    },
};
use vrcx_0_sync_postgres::dataset::{screenshots::Photo, DatasetStore};
use walkdir::WalkDir;

#[derive(Default, Debug)]
pub struct Options {
    pub unknown: bool,
    pub other: bool,
    pub players: bool,
    pub room: bool,
}

#[derive(Default)]
pub struct Plan {
    pub items: Vec<Item>,
    pub duplicates: usize,
    pub unknown: usize,
    pub other: usize,
    pub errors: usize,
    pub links: usize,
    pub existing: usize,
    pub bytes: i64,
}

pub struct Item {
    source: PathBuf,
    photo: Photo,
    complete: bool,
}

fn format(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "webp" => Some("webp"),
        _ => None,
    }
}

fn source_state(path: &Path) -> Result<std::fs::Metadata> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && !linked(&meta) && meta.len() <= 128 * 1024 * 1024,
        "invalid or oversized source"
    );
    Ok(meta)
}

// Only stage selected images locally after confirmation. The archived bytes
// must match the preview digest before they reach the share.
fn snapshot(path: &Path, ext: &str, expected: &str) -> Result<NamedTempFile> {
    let meta = source_state(path)?;
    let mut file = Builder::new().suffix(&format!(".{ext}")).tempfile()?;
    let n = io::copy(&mut File::open(path)?.take(meta.len() + 1), &mut file)?;
    let after = path.symlink_metadata()?;
    ensure!(
        n == meta.len()
            && n == after.len()
            && meta.modified()? == after.modified()?
            && !linked(&after),
        "source changed during scan"
    );
    ensure!(
        digest(file.reopen()?)? == expected,
        "source changed after preview"
    );
    Ok(file)
}

fn room(value: &str) -> Option<String> {
    let number = value
        .rsplit_once(':')
        .map_or(value, |(_, v)| v)
        .split('~')
        .next()?;
    (!number.is_empty() && number.len() <= 32 && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.to_owned())
}

impl Plan {
    fn consider(
        &mut self,
        mount: &Mount,
        path: &Path,
        ext: &str,
        opts: &Options,
        seen: &mut HashSet<String>,
    ) -> Result<()> {
        let meta = source_state(path)?;
        let size_bytes = meta.len() as i64;
        let modified = unix_time_millis(meta.modified()?);
        let sha = digest(File::open(path)?.take(meta.len() + 1))?;
        if seen.contains(&sha) {
            self.duplicates += 1;
            return Ok(());
        }
        let name = path.to_str().context("source path is not Unicode")?;
        let (w, h) = validate_screenshot_thumbnail_source(path, size_bytes)?;
        let m = get_screenshot_metadata(name)
            .filter(|v| v.error.is_none())
            .unwrap_or_default();
        let author_id = Some(m.author.id).filter(|id| is_user_id(id));
        if (ext == "png" && native_author_conflicts(name, &mount.lib.owner))
            || author_id.as_ref().is_some_and(|id| id != &mount.lib.owner)
        {
            self.other += 1;
            if !opts.other {
                return Ok(());
            }
        } else if author_id.is_none() {
            self.unknown += 1;
            if !opts.unknown {
                return Ok(());
            }
        }
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let (captured_ms, source) =
            if let Some(t) = screenshot_capture_time(m.timestamp.as_deref(), "") {
                (t, "metadata")
            } else if let Some(t) = screenshot_capture_time(None, filename) {
                (t, "filename")
            } else {
                (modified, "modified")
            };
        let mut players = Vec::new();
        if opts.players {
            players.extend(
                m.players
                    .into_iter()
                    .map(|p| p.id)
                    .filter(|id| is_user_id(id)),
            );
            players.sort_unstable();
            players.dedup();
            ensure!(players.len() <= 1024, "too many players");
        }
        let photo = Photo {
            sha256: sha.clone(),
            size_bytes,
            format: ext.into(),
            width: w as i32,
            height: h as i32,
            captured_ms,
            time_source: source.into(),
            world_id: Some(m.world.id).filter(|s| is_world_id(s)),
            world_name: m
                .world
                .name
                .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.contains(char::is_control)),
            author_id,
            avatar_id: m.author.avatar_id.filter(|s| is_avatar_id(s)),
            instance_id: if opts.room {
                room(&m.world.instance_id)
            } else {
                None
            },
            inferred: !players.is_empty() && m.inferred_from_history == Some(true),
            players,
            thumbnail_sha256: String::new(),
        };
        let after = source_state(path)?;
        ensure!(
            meta.len() == after.len() && meta.modified()? == after.modified()?,
            "source changed during preview"
        );
        seen.insert(sha);
        self.items.push(Item {
            source: path.to_owned(),
            photo,
            complete: false,
        });
        Ok(())
    }

    pub async fn scan(
        db: &DatasetStore,
        mount: &Mount,
        source: &Path,
        opts: &Options,
    ) -> Result<Self> {
        mount.check()?;
        let source = directory(source)?;
        ensure!(
            !source.starts_with(&mount.root) && !mount.root.starts_with(&source),
            "source and archive overlap"
        );
        let mut result = Plan::default();
        let mut seen = HashSet::new();
        let mut scanned = 0usize;
        let mut walk = WalkDir::new(source)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter();
        while let Some(entry) = walk.next() {
            let entry = entry?;
            if linked(&entry.path().symlink_metadata()?) {
                if entry.file_type().is_dir() {
                    walk.skip_current_dir();
                }
                result.links += 1;
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let Some(ext) = format(entry.path()) else {
                continue;
            };
            scanned += 1;
            if let Err(e) = result.consider(mount, entry.path(), ext, opts, &mut seen) {
                result.errors += 1;
                eprintln!("Skipped {:?}: {e}", entry.path());
            }
            if scanned.is_multiple_of(250) {
                eprintln!(
                    "{scanned} scanned, {} unique photos selected",
                    result.items.len()
                );
            }
        }
        for batch in result.items.chunks_mut(256) {
            let hashes: Vec<_> = batch.iter().map(|item| item.photo.sha256.clone()).collect();
            let known = db.screenshot_hashes(&mount.lib, &hashes).await?;
            for item in batch {
                let p = &mut item.photo;
                let (original, thumb) = mount.paths(&p.sha256, &p.format)?;
                let present = verify(&original, &p.sha256)?;
                if !present {
                    result.bytes += p.size_bytes;
                }
                if let Some(expected) = known.get(&p.sha256) {
                    p.thumbnail_sha256 = expected.clone();
                    if verify(&thumb, expected)? && present {
                        item.complete = true;
                        result.existing += 1;
                    }
                }
            }
        }
        mount.check()?;
        Ok(result)
    }
}

impl Item {
    pub fn sha256(&self) -> &str {
        &self.photo.sha256
    }

    /// Desktop candidates come only from the indexed primary directory. Check
    /// ownership and links again against the file, independently of SQLite.
    pub fn automatic(
        mount: &Mount,
        source: &Path,
        path: &Path,
        players: bool,
        room: bool,
    ) -> Result<Self> {
        let root = directory(source)?;
        let relative = path.strip_prefix(source)?;
        let mut current = root.clone();
        for component in relative.components() {
            ensure!(
                matches!(component, std::path::Component::Normal(_)),
                "invalid source path"
            );
            current.push(component);
            ensure!(!linked(&current.symlink_metadata()?), "linked source");
        }
        ensure!(
            format(path) == Some("png") && current.canonicalize()?.starts_with(&root),
            "invalid screenshot"
        );
        let mut plan = Plan::default();
        plan.consider(
            mount,
            path,
            "png",
            &Options {
                players,
                room,
                ..Default::default()
            },
            &mut HashSet::new(),
        )?;
        plan.items.pop().context("cannot verify screenshot author")
    }

    pub async fn apply(mut self, db: &DatasetStore, mount: &Mount) -> Result<bool> {
        self.apply_checked(db, mount, || true).await
    }

    pub async fn apply_checked(
        &mut self,
        db: &DatasetStore,
        mount: &Mount,
        active: impl Fn() -> bool,
    ) -> Result<bool> {
        let p = &mut self.photo;
        mount.check()?;
        let (original, thumb) = mount.paths(&p.sha256, &p.format)?;
        if self.complete {
            return Ok(false);
        }
        let file = snapshot(&self.source, &p.format, &p.sha256)?;
        let webp = encode_screenshot_thumbnail_webp(file.path())?;
        let thumb_sha = digest(webp.as_slice())?;
        ensure!(
            p.thumbnail_sha256.is_empty() || p.thumbnail_sha256 == thumb_sha,
            "thumbnail does not match existing registration"
        );
        p.thumbnail_sha256 = thumb_sha;
        db.head(&mount.lib.workspace).await?;
        ensure!(active(), "archive paused or scope changed");
        mount.publish(&original, &p.sha256, file.reopen()?)?;
        ensure!(active(), "archive paused or scope changed");
        mount.publish(&thumb, &p.thumbnail_sha256, webp.as_slice())?;
        mount.check()?;
        ensure!(active(), "archive paused or scope changed");
        Ok(db.register_screenshot(&mount.lib, p).await?)
    }
}
