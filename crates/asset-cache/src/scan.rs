use serde::{Deserialize, Serialize};
use specta::Type;
use std::{
    collections::HashMap,
    fs::{self, File, Metadata},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_ENTRIES: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PackageKind {
    World,
    Other,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub directory: String,
    pub version: String,
    pub kind: PackageKind,
    pub bytes: i64,
    pub modified: i64,
    pub touched: Option<i64>,
    pub locked: bool,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub entries: Vec<Entry>,
    pub skipped: u32,
}

impl Inventory {
    pub fn valid(&self) -> bool {
        self.entries.len() <= MAX_ENTRIES
            && self.entries.iter().all(|entry| {
                directory_name(&entry.directory)
                    && valid_hex(&entry.version, 32)
                    && entry.bytes >= 0
                    && entry.modified >= 0
                    && (!entry.complete || entry.bytes >= 128 && entry.touched.is_some())
            })
    }
}

fn link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid cache metadata")
}

pub(crate) fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if link(&meta) => Err(invalid()),
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn u32_be(b: &[u8]) -> io::Result<u32> {
    Ok(u32::from_be_bytes(b.try_into().map_err(|_| invalid())?))
}

/// Inspect the clear directory table only. Do not decompress or load game resources.
/// CAB names are shared by avatars and other assets, so they do not identify an avatar.
fn package_kind(f: &mut File, len: u64) -> io::Result<PackageKind> {
    let mut header = [0u8; 128];
    f.read_exact(&mut header)?;
    if &header[..8] != b"UnityFS\0" {
        return Err(invalid());
    }
    let format = u32_be(&header[8..12])?;
    let mut start = 12;
    for _ in 0..2 {
        start += header
            .get(start..)
            .and_then(|s| s.iter().position(|&x| x == 0))
            .ok_or_else(invalid)?
            + 1;
    }
    let h = header.get(start..start + 20).ok_or_else(invalid)?;
    let declared = u64::from_be_bytes(h[..8].try_into().map_err(|_| invalid())?);
    let size = u64::from(u32_be(&h[8..12])?);
    let flags = u32_be(&h[16..20])?;
    if declared != len || size < 24 || size > len {
        return Err(invalid());
    }
    if flags & 63 != 0 || u64::from(u32_be(&h[12..16])?) != size {
        return Ok(PackageKind::Unknown);
    }
    let mut offset = (start + 20) as u64;
    if flags & 128 != 0 {
        offset = len - size;
    } else if format >= 7 {
        offset = offset.next_multiple_of(16);
    }
    if offset + size > len {
        return Err(invalid());
    }
    f.seek(SeekFrom::Start(offset + 16))?;
    let mut count = [0u8; 4];
    f.read_exact(&mut count)?;
    let names_offset = 24 + u64::from(u32_be(&count)?) * 10;
    if names_offset > size {
        return Err(invalid());
    }
    f.seek(SeekFrom::Start(offset + names_offset - 4))?;
    f.read_exact(&mut count)?;
    let mut buf = vec![0u8; (size - names_offset).min(4096) as usize];
    f.read_exact(&mut buf)?;
    let mut rest = &buf[..];
    let mut cab = false;
    for _ in 0..u32_be(&count)?.min(64) {
        let Some(tail) = rest.get(20..) else { break };
        let Some(end) = tail.iter().position(|&x| x == 0) else {
            break;
        };
        let name = &tail[..end];
        if name.starts_with(b"BuildPlayer-") {
            return Ok(PackageKind::World);
        }
        cab |= name.starts_with(b"CAB-");
        rest = &tail[end + 1..];
    }
    Ok(if cab {
        PackageKind::Other
    } else {
        PackageKind::Unknown
    })
}

fn last_touch(path: &Path, meta: Option<&Metadata>) -> io::Result<Option<i64>> {
    let Some(meta) = meta else {
        return Ok(None);
    };
    if !meta.is_file() || meta.len() > 256 {
        return Ok(None);
    }
    let mut buf = Vec::new();
    File::open(path)?.take(257).read_to_end(&mut buf)?;
    let Ok(s) = std::str::from_utf8(&buf) else {
        return Ok(None);
    };
    let mut lines = s.lines();
    if lines.next() != Some("-1") {
        return Ok(None);
    }
    let stamp = lines
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&n| (1..=4_102_444_800).contains(&n));
    Ok(stamp.filter(|_| {
        lines.next() == Some("1") && lines.next() == Some("__data") && lines.next().is_none()
    }))
}

#[derive(PartialEq, Eq)]
struct Fingerprint {
    data: (u64, SystemTime),
    info: (u64, SystemTime),
}

type Index = HashMap<PathBuf, (Fingerprint, Entry)>;

/// In watch mode the version files are immutable in normal use. Check the file
/// sizes, modification times and lock on each pass. Never reuse partial reads.
#[derive(Default)]
pub struct Scanner {
    previous: Index,
}

fn fingerprint(data: Option<&Metadata>, info: Option<&Metadata>) -> Option<Fingerprint> {
    let data = data.filter(|f| f.is_file())?;
    let info = info.filter(|f| f.is_file())?;
    Some(Fingerprint {
        data: (data.len(), data.modified().ok()?),
        info: (info.len(), info.modified().ok()?),
    })
}

fn entry(
    path: &Path,
    directory: &str,
    version: &str,
    previous: &Index,
    next: &mut Index,
) -> io::Result<Entry> {
    let data = path.join("__data");
    let locked = metadata(&path.join("__lock"))?.is_some();
    let info_path = path.join("__info");
    let info = metadata(&info_path)?;
    let meta = metadata(&data)?;
    let fingerprint = fingerprint(meta.as_ref(), info.as_ref());
    if let Some((key, item)) = previous.get(path) {
        if Some(key) == fingerprint.as_ref() && item.locked == locked {
            let item = item.clone();
            if let Some(fp) = fingerprint {
                next.insert(path.to_path_buf(), (fp, item.clone()));
            }
            return Ok(item);
        }
    }
    let touched = last_touch(&info_path, info.as_ref())?;
    let mut e = Entry {
        directory: directory.into(),
        version: version.into(),
        kind: PackageKind::Unknown,
        bytes: 0,
        modified: 0,
        touched,
        locked,
        complete: false,
    };
    if let Some(m) = meta.filter(|m| m.is_file()) {
        e.bytes = i64::try_from(m.len()).map_err(|_| invalid())?;
        e.modified = m
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        if m.len() >= 128 {
            match File::open(data).and_then(|mut f| package_kind(&mut f, m.len())) {
                Ok(kind) => {
                    e.kind = kind;
                    e.complete = touched.is_some();
                }
                Err(err)
                    if locked
                        || matches!(
                            err.kind(),
                            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                        ) => {}
                Err(err) => return Err(err),
            }
        }
    }
    if let Some(fp) = fingerprint.filter(|_| e.complete) {
        next.insert(path.to_path_buf(), (fp, e.clone()));
    }
    Ok(e)
}

pub fn directory_name(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit())
        || name.parse::<i32>().is_ok() && !name.starts_with('+')
}

pub fn valid_hex(name: &str, len: usize) -> bool {
    name.len() == len && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// An absent network share can leave an empty directory at the same path.
pub fn scan_mounted(root: &Path) -> io::Result<Inventory> {
    Scanner::default().scan(root)
}

pub(crate) fn read_entry(path: &Path, directory: &str, version: &str) -> io::Result<Entry> {
    entry(path, directory, version, &Index::new(), &mut Index::new())
}

pub(crate) fn verify_markers(root: &Path) -> io::Result<()> {
    if !root.is_absolute() {
        return Err(invalid());
    }
    for name in ["vrc-version", "__info"] {
        if !metadata(&root.join(name))?.is_some_and(|m| m.is_file()) {
            return Err(io::ErrorKind::NotFound.into());
        }
    }
    Ok(())
}

impl Scanner {
    pub fn scan(&mut self, root: &Path) -> io::Result<Inventory> {
        verify_markers(root)?;
        let mut next = Index::new();
        let inventory = scan(root, &self.previous, &mut next)?;
        verify_markers(root)?;
        self.previous = next;
        Ok(inventory)
    }
}

fn scan(root: &Path, previous: &Index, next: &mut Index) -> io::Result<Inventory> {
    let mut inv = Inventory {
        entries: Vec::new(),
        skipped: 0,
    };
    for dir in fs::read_dir(root)? {
        let dir = dir?;
        let name = dir.file_name().to_string_lossy().to_string();
        if !directory_name(&name) || !metadata(&dir.path())?.is_some_and(|m| m.is_dir()) {
            continue;
        }
        let before = inv.entries.len();
        for version in fs::read_dir(dir.path())? {
            let version = version?;
            let key = version.file_name().to_string_lossy().to_string();
            if !valid_hex(&key, 32) || !metadata(&version.path())?.is_some_and(|m| m.is_dir()) {
                continue;
            }
            if inv.entries.len() >= MAX_ENTRIES {
                return Err(invalid());
            }
            inv.entries.push(entry(
                &version.path(),
                &name.to_ascii_uppercase(),
                &key.to_ascii_lowercase(),
                previous,
                next,
            )?);
        }
        if inv.entries.len() == before {
            inv.skipped = inv.skipped.saturating_add(1);
        }
    }
    inv.entries
        .sort_by(|a, b| (&a.directory, &a.version).cmp(&(&b.directory, &b.version)));
    Ok(inv)
}
