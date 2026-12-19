//! Offline experiment only. A successful round trip does not establish a VRChat cache hit.

use std::{env, io, path::Path};
use vrcx_0_asset_cache::{
    asset_id, asset_version,
    scan::{scan_mounted, Entry, PackageKind},
    stage::{eligible, stage},
};

fn select(entries: &[Entry], args: &[String]) -> io::Result<Entry> {
    let missing = || io::Error::other("No complete unlocked Windows world for this key");
    match args {
        [flag] if flag == "--sample" => entries
            .iter()
            .filter(|e| eligible(e))
            .min_by_key(|e| e.bytes)
            .cloned()
            .ok_or_else(missing),
        [id, file, variant] if id.starts_with("file_") => {
            let positive = |s: &str| {
                s.parse::<i32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| io::Error::other("Expected positive version"))
            };
            let directory = asset_id(id, "security");
            let version = asset_version(positive(file)?, positive(variant)?);
            entries
                .iter()
                .find(|e| eligible(e) && e.directory == directory && e.version == version)
                .cloned()
                .ok_or_else(missing)
        }
        _ => Err(io::Error::other(
            "Use --sample or file_ID FILE_VERSION SECURITY_VERSION",
        )),
    }
}

fn probe(root: &Path, args: &[String]) -> io::Result<()> {
    let inventory = scan_mounted(root)?;
    let worlds = inventory
        .entries
        .iter()
        .filter(|e| e.kind == PackageKind::World)
        .count();
    println!(
        "World entries: {worlds}, eligible: {}, skipped directories: {}",
        inventory.entries.iter().filter(|e| eligible(e)).count(),
        inventory.skipped
    );
    let entry = select(&inventory.entries, args)?;
    let temp = stage(root, &entry)?;
    let snapshot = scan_mounted(&temp.path().join("Cache-WindowsPlayer"))?;
    if snapshot.entries.len() != 1 {
        return Err(io::Error::other("Unexpected snapshot"));
    }
    temp.close()?;
    println!(
        "Verified {} bytes plus metadata in temporary storage. Game reuse untested.",
        entry.bytes
    );
    Ok(())
}

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let root = args
        .next()
        .ok_or_else(|| io::Error::other("Expected absolute Cache-WindowsPlayer path"))?;
    probe(Path::new(&root), &args.collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_exact_security_version_and_complete_unlocked_world() {
        let args = ["file_sample-0".into(), "19".into(), "1797270096".into()];
        let entry = Entry {
            directory: "B0AB5102509D4590".into(),
            version: "502a206b000000000000000013000000".into(),
            kind: PackageKind::World,
            complete: true,
            locked: false,
            bytes: 512,
            modified: 1,
            touched: Some(1),
        };
        assert_eq!(select(std::slice::from_ref(&entry), &args).unwrap(), entry);
        for bad in [
            Entry {
                locked: true,
                ..entry.clone()
            },
            Entry {
                complete: false,
                ..entry.clone()
            },
            Entry {
                kind: PackageKind::Other,
                ..entry.clone()
            },
            Entry {
                version: asset_version(19, 1797270095),
                ..entry.clone()
            },
            Entry {
                version: asset_version(18, 1797270096),
                ..entry.clone()
            },
            Entry {
                directory: asset_id("file_sample-0", ""),
                ..entry.clone()
            },
        ] {
            assert!(select(&[bad], &args).is_err());
        }
    }
}
