use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use vrcx_0_sync_postgres::dataset::screenshots::Library;

const MARKER: &str = ".sakura-screenshots-v1";

pub fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // Includes junctions.
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub fn directory(path: &Path) -> Result<PathBuf> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_dir() && !linked(&meta),
        "expected an existing directory without links"
    );
    Ok(path.canonicalize()?)
}

pub fn digest(mut reader: impl Read) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}

pub fn verify(path: &Path, expected: &str) -> Result<bool> {
    let meta = match path.symlink_metadata() {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_file() && !linked(&meta),
        "unexpected link or non-file in library"
    );
    ensure!(
        digest(File::open(path)?)? == expected,
        "archive checksum mismatch; existing file preserved"
    );
    Ok(true)
}

pub struct Mount {
    pub root: PathBuf,
    pub lib: Library,
}

impl Mount {
    /// Read-only open. Never initialize a missing marker or traverse a file link.
    pub fn read_verified(
        &self,
        sha: &str,
        format: &str,
        bytes: i64,
        thumbnail_sha: &str,
        thumbnail: bool,
    ) -> Result<Vec<u8>> {
        self.check()?;
        let (original, thumb) = self.paths(sha, format)?;
        let (path, expected, limit) = if thumbnail {
            (thumb, thumbnail_sha, 8 * 1024 * 1024u64)
        } else {
            (original, sha, 128 * 1024 * 1024)
        };
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file()
                && !linked(&meta)
                && meta.len() <= limit
                && (thumbnail || meta.len() as i64 == bytes),
            "unexpected archive file"
        );
        let mut data = Vec::with_capacity(meta.len() as usize);
        File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 == meta.len() && digest(data.as_slice())? == expected,
            "archive checksum mismatch"
        );
        self.check()?;
        Ok(data)
    }

    /// Only user-initiated setup may create a marker. A worker always uses check().
    pub fn bind(root: &Path, workspace: String, owner: String) -> Result<Self> {
        let root = directory(root)?;
        let marker = root.join(MARKER);
        let mut mount = Self {
            root,
            lib: Library {
                workspace,
                owner,
                id: uuid::Uuid::new_v4(),
            },
        };
        if marker.try_exists()? {
            let meta = marker.symlink_metadata()?;
            ensure!(
                meta.is_file() && !linked(&meta) && meta.len() < 512,
                "invalid library marker"
            );
            mount.lib.id = fs::read_to_string(marker)?
                .lines()
                .nth(2)
                .context("missing library id")?
                .parse()?;
            mount.check()?;
        } else {
            mount.initialize()?;
        }
        Ok(mount)
    }

    fn marker(&self) -> String {
        format!(
            "{}\n{}\n{}\n",
            self.lib.workspace, self.lib.owner, self.lib.id
        )
    }

    pub fn initialize(&self) -> Result<()> {
        self.lib.validate()?;
        ensure!(
            self.root.read_dir()?.next().is_none(),
            "initialization requires an empty directory"
        );
        let mut tmp = NamedTempFile::new_in(&self.root)?;
        tmp.write_all(self.marker().as_bytes())?;
        tmp.as_file().sync_all()?;
        // Some network mounts only publish the temporary name on handle close.
        tmp.into_temp_path()
            .persist_noclobber(self.root.join(MARKER))?;
        self.check()
    }

    pub fn check(&self) -> Result<()> {
        self.lib.validate()?;
        ensure!(directory(&self.root)? == self.root, "mount changed");
        let path = self.root.join(MARKER);
        let meta = path
            .symlink_metadata()
            .context("library marker missing; check mount")?;
        ensure!(
            meta.is_file()
                && !linked(&meta)
                && meta.len() < 512
                && fs::read_to_string(path)? == self.marker(),
            "wrong library, account or workspace"
        );
        Ok(())
    }

    // Flat, generated names only. No source path or remote path component is used.
    pub fn paths(&self, sha: &str, format: &str) -> Result<(PathBuf, PathBuf)> {
        ensure!(
            sha.len() == 64
                && sha.bytes().all(|b| b.is_ascii_hexdigit())
                && matches!(format, "png" | "jpg" | "webp"),
            "invalid object key"
        );
        Ok((
            self.root.join(format!("{sha}.{format}")),
            self.root.join(format!("{sha}.v1.webp")),
        ))
    }

    pub fn publish(&self, target: &Path, expected: &str, mut data: impl Read) -> Result<()> {
        self.check()?;
        ensure!(
            target.parent() == Some(self.root.as_path()),
            "object outside library"
        );
        if verify(target, expected)? {
            return Ok(());
        }
        let mut tmp = NamedTempFile::new_in(&self.root)?;
        io::copy(&mut data, &mut tmp)?;
        tmp.as_file().sync_all()?;
        let tmp = tmp.into_temp_path();
        ensure!(verify(&tmp, expected)?, "temporary object missing");
        self.check()?;
        match tmp.persist_noclobber(target) {
            Ok(_) => (),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(err) => bail!("cannot publish without overwrite: {}", err.error),
        }
        ensure!(verify(target, expected)?, "published object missing");
        Ok(())
    }
}
