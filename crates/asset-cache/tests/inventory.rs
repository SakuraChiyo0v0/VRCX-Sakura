use std::{
    fs,
    path::{Path, PathBuf},
};
use vrcx_0_asset_cache::{
    asset_version,
    scan::{scan_mounted, PackageKind},
};

fn folder(root: &Path, name: &str, v: i32) -> PathBuf {
    let path = root.join(name).join(asset_version(32, v));
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("__info"), "-1\n1797255817\n1\n__data\n").unwrap();
    path
}

// Empty blocks, one directory entry. Only the directory is meaningful to the catalog.
fn package(name: &str, flags: u32) -> Vec<u8> {
    let mut data = vec![0; 192];
    data[..8].copy_from_slice(b"UnityFS\0");
    data[8..12].copy_from_slice(&8_u32.to_be_bytes());
    data[14..22].copy_from_slice(&192_u64.to_be_bytes());
    for off in [22, 26] {
        data[off..off + 4].copy_from_slice(&128_u32.to_be_bytes());
    }
    data[30..34].copy_from_slice(&flags.to_be_bytes());
    let table = if flags & 128 == 0 { 48 } else { 64 };
    data[table + 20..table + 24].copy_from_slice(&1_u32.to_be_bytes());
    data[table + 44..table + 44 + name.len()].copy_from_slice(name.as_bytes());
    data
}

fn root() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["vrc-version", "__info"] {
        fs::write(dir.path().join(name), "").unwrap();
    }
    dir
}

#[test]
fn stage_rechecks_the_source_and_copies_only_the_selected_world() {
    use vrcx_0_asset_cache::stage::stage;
    let dir = root();
    let base = dir.path();
    let path = folder(base, "ABCD0123456789AB", 1);
    let bytes = package("BuildPlayer-demo", 128);
    fs::write(path.join("__data"), &bytes).unwrap();
    fs::write(path.join("ignored"), "other").unwrap();
    let entry = scan_mounted(base).unwrap().entries.remove(0);
    let staged = stage(base, &entry).unwrap();
    let copy = staged
        .path()
        .join("Cache-WindowsPlayer")
        .join(&entry.directory)
        .join(&entry.version);
    assert_eq!(fs::read(copy.join("__data")).unwrap(), bytes);
    assert_eq!(fs::read_dir(&copy).unwrap().count(), 2);
    fs::write(copy.join("__data"), "changed").unwrap();
    assert_eq!(fs::read(path.join("__data")).unwrap(), bytes);
    staged.close().unwrap();
    assert!(!copy.exists());
    let mut changed = entry.clone();
    changed.directory = "../outside".into();
    assert!(stage(base, &changed).is_err());
    changed = entry.clone();
    changed.version = asset_version(32, 2);
    assert!(stage(base, &changed).is_err());
    fs::write(path.join("__lock"), "").unwrap();
    assert!(stage(base, &entry).is_err());
    fs::remove_file(path.join("__lock")).unwrap();
    fs::write(path.join("__info"), "partial").unwrap();
    assert!(stage(base, &entry).is_err());
}

#[test]
fn catalogs_scenes_without_assuming_every_bundle_is_an_avatar() {
    let dir = root();
    let base = dir.path();
    let first = folder(base, "abcd0123456789ab", 1);
    fs::write(first.join("__data"), package("BuildPlayer-demo", 0)).unwrap();
    fs::write(first.join("__lock"), "").unwrap();
    fs::write(
        folder(base, "abcd0123456789ab", 2).join("__data"),
        package("CAB-1234", 128),
    )
    .unwrap();
    fs::write(
        folder(base, "-124", 0).join("__data"),
        package("BuildPlayer-opaque", 3),
    )
    .unwrap();
    fs::create_dir(base.join("0123456789ABCDEF")).unwrap();
    fs::create_dir(base.join("unrelated")).unwrap();
    let inv = scan_mounted(base).unwrap();
    assert_eq!(inv.entries.len(), 3);
    assert_eq!(inv.skipped, 1);
    assert_eq!(inv.entries[0].kind, PackageKind::Unknown);
    assert_eq!(inv.entries[1].directory, "ABCD0123456789AB");
    assert_eq!(inv.entries[1].kind, PackageKind::World);
    assert_eq!(inv.entries[1].bytes, 192);
    assert_eq!(inv.entries[1].touched, Some(1797255817));
    assert!(inv.entries[1].locked && inv.entries[1].complete);
    assert_eq!(inv.entries[2].kind, PackageKind::Other);
    assert!(first.join("__lock").exists());
}

#[test]
fn incomplete_entries_do_not_look_ready_and_missing_mounts_do_not_look_empty() {
    let dir = root();
    let base = dir.path();
    let broken = folder(base, "1", 1);
    fs::write(broken.join("__data"), [1; 256]).unwrap();
    let incomplete = folder(base, "1", 2);
    fs::write(incomplete.join("__data"), package("BuildPlayer-test", 0)).unwrap();
    fs::write(incomplete.join("__info"), "bad\n123\n1\n__data\n").unwrap();
    folder(base, "1", 3);
    let inv = scan_mounted(base).unwrap();
    assert_eq!(inv.entries.len(), 3);
    assert!(inv.entries.iter().all(|e| !e.complete));
    fs::remove_file(base.join("vrc-version")).unwrap();
    assert!(scan_mounted(base).is_err());
}

#[test]
fn watch_rechecks_locks_modified_files_and_mount_failures() {
    let dir = root();
    let path = folder(dir.path(), "1234567890abcdef", 5);
    let data = path.join("__data");
    let mut scanner = vrcx_0_asset_cache::scan::Scanner::default();
    fs::write(&data, package("BuildPlayer-demo", 128)).unwrap();
    for _ in 0..2 {
        let snap = scanner.scan(dir.path()).unwrap();
        assert_eq!(snap.entries[0].kind, PackageKind::World);
        assert!(!snap.entries[0].locked);
    }
    fs::write(path.join("__lock"), "").unwrap();
    assert!(scanner.scan(dir.path()).unwrap().entries[0].locked);
    fs::write(&data, [0; 23]).unwrap();
    assert!(!scanner.scan(dir.path()).unwrap().entries[0].complete);
    fs::remove_file(dir.path().join("__info")).unwrap();
    assert!(scanner.scan(dir.path()).is_err());
    fs::write(dir.path().join("__info"), "").unwrap();
    fs::write(data, package("CAB-change", 0)).unwrap();
    assert_eq!(
        scanner.scan(dir.path()).unwrap().entries[0].kind,
        PackageKind::Other
    );
    fs::remove_file(path.join("__info")).unwrap();
    assert!(!scanner.scan(dir.path()).unwrap().entries[0].complete);
}

#[test]
#[cfg(unix)]
fn links_cannot_redirect_the_reader() {
    let dir = root();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("456")).unwrap();
    assert!(scan_mounted(dir.path()).is_err());
}

use vrcx_0_asset_cache::{
    catalog::WorldMapping,
    cleanup::{clean_versions, valid_request, CacheCleanupItem, CacheCleanupStatus},
};

const DIRECTORY: &str = "B0AB5102509D4590";
fn world(root: &Path, variant: i32) -> PathBuf {
    let path = folder(root, DIRECTORY, variant);
    fs::write(path.join("__data"), package("BuildPlayer-test", 0)).unwrap();
    path
}
fn candidate(root: &Path) -> CacheCleanupItem {
    CacheCleanupItem {
        entry: scan_mounted(root)
            .unwrap()
            .entries
            .into_iter()
            .find(|e| e.version == asset_version(32, 1))
            .unwrap(),
        current: WorldMapping {
            directory: DIRECTORY.into(),
            version: asset_version(32, 2),
            world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
            name: "Fixture".into(),
            checked_at: chrono::Utc::now().timestamp(),
        },
        allow_missing_current: false,
    }
}

#[test]
fn cleans_the_confirmed_variant_only_and_requires_explicit_sole_copy_consent() {
    let lab = root();
    let old = world(lab.path(), 1);
    let mut item = candidate(lab.path());
    let apply =
        |item: &CacheCleanupItem| clean_versions(lab.path(), std::slice::from_ref(item)).unwrap();
    assert_eq!(apply(&item), [CacheCleanupStatus::MissingCurrent]);
    assert!(old.join("__data").exists());
    let keep = world(lab.path(), 2);
    fs::write(keep.join("__lock"), "").unwrap();
    assert_eq!(apply(&item), [CacheCleanupStatus::MissingCurrent]);
    fs::remove_file(keep.join("__lock")).unwrap();
    let legacy = world(lab.path(), 0);
    assert!(item.in_inventory(&scan_mounted(lab.path()).unwrap()));
    assert_eq!(apply(&item), [CacheCleanupStatus::Removed]);
    assert!(!old.exists());
    assert!(keep.join("__data").is_file() && legacy.join("__info").is_file());
    assert_eq!(apply(&item), [CacheCleanupStatus::Changed]);
    world(lab.path(), 1);
    item = candidate(lab.path());
    item.current.version = asset_version(33, 1);
    item.allow_missing_current = true;
    assert_eq!(apply(&item), [CacheCleanupStatus::Removed]);
    assert!(keep.join("__data").is_file() && legacy.join("__info").is_file());
}

#[test]
fn a_new_download_after_sole_copy_consent_preserves_both_directories() {
    let lab = root();
    let old = world(lab.path(), 1);
    let mut item = candidate(lab.path());
    item.allow_missing_current = true;
    let apply = || clean_versions(lab.path(), std::slice::from_ref(&item)).unwrap();
    assert!(item.in_inventory(&scan_mounted(lab.path()).unwrap()));
    let current = world(lab.path(), 2);
    fs::write(current.join("__lock"), "").unwrap();
    assert!(!item.in_inventory(&scan_mounted(lab.path()).unwrap()));
    assert_eq!(apply(), [CacheCleanupStatus::Locked]);
    fs::remove_file(current.join("__lock")).unwrap();
    assert!(!item.in_inventory(&scan_mounted(lab.path()).unwrap()));
    assert_eq!(apply(), [CacheCleanupStatus::Changed]);
    fs::remove_file(current.join("__info")).unwrap();
    assert!(!item.in_inventory(&scan_mounted(lab.path()).unwrap()));
    assert_eq!(apply(), [CacheCleanupStatus::Changed]);
    assert!(current.join("__data").is_file() && old.join("__data").is_file());
}

#[test]
fn refuses_ambiguous_reversed_replayed_and_stale_selections() {
    let lab = root();
    let old = world(lab.path(), 1);
    let item = candidate(lab.path());
    let now = chrono::Utc::now().timestamp();
    let valid = |v: CacheCleanupItem| valid_request(&[v], now);
    assert!(valid(item.clone()));
    assert!(!valid_request(&[], now));
    assert!(!valid_request(&[item.clone(), item.clone()], now));
    for key in [
        asset_version(32, 1),
        asset_version(31, 100),
        asset_version(32, 0),
        "../unsafe".into(),
        "11223344555555550000000021000000".into(),
    ] {
        let mut invalid = item.clone();
        invalid.current.version = key;
        assert!(!valid(invalid));
    }
    for mutate in [
        |it: &mut CacheCleanupItem| it.entry.directory = "../".into(),
        |it: &mut CacheCleanupItem| it.entry.version = "../".into(),
        |it: &mut CacheCleanupItem| it.entry.kind = PackageKind::Other,
        |it: &mut CacheCleanupItem| it.entry.complete = false,
        |it: &mut CacheCleanupItem| it.entry.locked = true,
    ] {
        let mut bad = item.clone();
        mutate(&mut bad);
        assert!(clean_versions(lab.path(), &[bad]).is_err());
    }
    for age in [-3600, 3600] {
        let mut stale = item.clone();
        stale.current.checked_at = now + age;
        assert!(!valid(stale.clone()));
        assert_eq!(
            clean_versions(lab.path(), &[stale]).unwrap(),
            [CacheCleanupStatus::Expired]
        );
    }
    let mut other = item.clone();
    other.entry.version = asset_version(30, 1);
    other.current.version = asset_version(32, 1);
    assert!(!valid_request(&[item, other], now));
    assert!(old.join("__data").is_file());
}

#[test]
fn skips_locks_unexpected_files_changed_content_and_missing_mounts() {
    let lab = root();
    let old = world(lab.path(), 1);
    world(lab.path(), 2);
    let item = candidate(lab.path());
    let apply = || clean_versions(lab.path(), std::slice::from_ref(&item));
    fs::write(old.join("__lock"), "").unwrap();
    assert_eq!(apply().unwrap(), [CacheCleanupStatus::Locked]);
    fs::remove_file(old.join("__lock")).unwrap();
    fs::write(old.join("custom"), "must remain").unwrap();
    assert_eq!(apply().unwrap(), [CacheCleanupStatus::Unsafe]);
    assert_eq!(
        fs::read_to_string(old.join("custom")).unwrap(),
        "must remain"
    );
    fs::remove_file(old.join("custom")).unwrap();
    fs::write(old.join("__info"), "-1\n1797255818\n1\n__data\n").unwrap();
    assert_eq!(apply().unwrap(), [CacheCleanupStatus::Changed]);
    fs::write(old.join("__data"), package("CAB-test", 0)).unwrap();
    assert_eq!(apply().unwrap(), [CacheCleanupStatus::Changed]);
    fs::remove_file(lab.path().join("vrc-version")).unwrap();
    assert!(apply().is_err());
    assert!(old.join("__data").is_file());
}

#[cfg(unix)]
#[test]
fn cleanup_rejects_redirects_to_other_roots_or_files() {
    let lab = root();
    let outside = root();
    let old = world(lab.path(), 1);
    let other = world(outside.path(), 1);
    let mut item = candidate(lab.path());
    item.allow_missing_current = true;
    fs::remove_file(old.join("__data")).unwrap();
    std::os::unix::fs::symlink(other.join("__data"), old.join("__data")).unwrap();
    assert_eq!(
        clean_versions(lab.path(), &[item]).unwrap(),
        [CacheCleanupStatus::Unsafe]
    );
    assert!(other.join("__data").is_file());
}
