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
