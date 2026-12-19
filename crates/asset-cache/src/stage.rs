//! Copy one native world into a fresh, independent cache for client testing.
//! No game settings or source files are changed.
use crate::scan::{metadata, read_entry, valid_hex, verify_markers, Entry, PackageKind};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

fn invalid() -> io::Error {
    io::Error::other("Invalid or changed native world cache entry")
}

pub fn eligible(e: &Entry) -> bool {
    e.kind == PackageKind::World
        && e.complete
        && !e.locked
        && e.bytes >= 128
        && e.bytes <= 8 * 1024 * 1024 * 1024
        && valid_hex(&e.directory, 16)
        && valid_hex(&e.version, 32)
        && &e.version[8..24] == "0000000000000000"
        && &e.version[..8] != "00000000"
        && &e.version[24..] != "00000000"
}

fn digest(path: &Path, size: u64) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path)?.take(size + 1);
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if file.limit() != 1 {
        return Err(invalid());
    }
    Ok(hash.finalize().into())
}

fn copy(source: &Path, dest: &Path, max: u64) -> io::Result<()> {
    let size = metadata(source)?
        .filter(|m| m.is_file() && m.len() <= max)
        .ok_or_else(invalid)?
        .len();
    let mut input = fs::File::open(source)?.take(size + 1);
    let mut output = fs::File::create_new(dest)?;
    if io::copy(&mut input, &mut output)? != size {
        return Err(invalid());
    }
    output.sync_all()?;
    drop(output);
    if digest(source, size)? != digest(dest, size)? {
        return Err(invalid());
    }
    Ok(())
}

fn check(root: &Path, e: &Entry) -> io::Result<()> {
    verify_markers(root)?;
    let dir = root.join(&e.directory);
    let path = dir.join(&e.version);
    for p in [root, dir.as_path(), path.as_path()] {
        if !metadata(p)?.is_some_and(|m| m.is_dir()) {
            return Err(invalid());
        }
    }
    if read_entry(&path, &e.directory, &e.version)? != *e {
        return Err(invalid());
    }
    Ok(())
}

/// The caller may retain the new directory explicitly after checking the scan identity.
pub fn stage(root: &Path, e: &Entry) -> io::Result<tempfile::TempDir> {
    if !eligible(e) {
        return Err(invalid());
    }
    check(root, e)?;
    let temp = tempfile::Builder::new()
        .prefix("VRCX-world-test-")
        .tempdir()?;
    if temp
        .path()
        .canonicalize()?
        .starts_with(root.canonicalize()?)
    {
        return Err(invalid());
    }
    let cache = temp.path().join("Cache-WindowsPlayer");
    let relative = Path::new(&e.directory).join(&e.version);
    let source = root.join(&relative);
    let dest = cache.join(&relative);
    fs::create_dir_all(&dest)?;
    for name in ["vrc-version", "__info"] {
        copy(&root.join(name), &cache.join(name), 4096)?;
    }
    copy(&source.join("__data"), &dest.join("__data"), e.bytes as u64)?;
    copy(&source.join("__info"), &dest.join("__info"), 256)?;
    check(root, e)?;
    let mut staged = read_entry(&dest, &e.directory, &e.version)?;
    staged.modified = e.modified;
    if staged != *e {
        return Err(invalid());
    }
    Ok(temp)
}
