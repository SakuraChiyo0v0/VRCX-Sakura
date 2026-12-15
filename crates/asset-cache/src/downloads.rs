//! Local diagnostic only. A start or an unpack message is not evidence of a transfer.
use chrono::NaiveDateTime;
use regex::Regex;
use serde::Serialize;
use specta::Type;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::LazyLock,
};

const FILES: usize = 6;
const TAIL: u64 = 8 * 1024 * 1024;
const RECORDS: usize = 500;

#[derive(Serialize, Type, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum DownloadKind {
    World,
    Avatar,
}

#[derive(Serialize, Type, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GameDownload {
    pub local_time: String,
    pub kind: DownloadKind,
    pub megabytes: f64,
    pub queued_seconds: u32,
    pub transfer_seconds: u32,
}

fn parse(line: &str) -> Option<GameDownload> {
    static EVENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(\d{4}\.\d\d\.\d\d \d\d:\d\d:\d\d)\s+(?:Debug|Info|Log)\s+-\s+",
            r"\[AssetBundleDownloadManager\] Download for (world|avatar)(?: \([^)]{1,128}\))? ",
            r"\(([0-9]+(?:\.[0-9]+)?) MB\) started ([0-9]+) seconds? ",
            r"and completed ([0-9]+) seconds? after queueing\.?$"
        ))
        .expect("static download pattern")
    });
    if line.len() > 512 || !line.contains("Download for ") {
        return None;
    }
    let captures = EVENT.captures(line.trim())?;
    let time = NaiveDateTime::parse_from_str(&captures[1], "%Y.%m.%d %H:%M:%S").ok()?;
    let queued_seconds = captures[4].parse().ok()?;
    let elapsed: u32 = captures[5].parse().ok()?;
    let megabytes: f64 = captures[3].parse().ok()?;
    if !megabytes.is_finite() {
        return None;
    }
    Some(GameDownload {
        local_time: time.format("%Y-%m-%d %H:%M:%S").to_string(),
        kind: if &captures[2] == "world" {
            DownloadKind::World
        } else {
            DownloadKind::Avatar
        },
        megabytes,
        queued_seconds,
        transfer_seconds: elapsed.checked_sub(queued_seconds)?,
    })
}

pub fn recent(root: &Path) -> io::Result<Vec<GameDownload>> {
    if !root.is_absolute() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let mut files = Vec::new();
    for file in fs::read_dir(root)? {
        let file = file?;
        let name = file.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("output_log_") && name.ends_with(".txt") && file.file_type()?.is_file()
        {
            files.push(file.path());
        }
    }
    files.sort_unstable();
    let mut records = Vec::new();
    for path in files.into_iter().rev().take(FILES) {
        let mut f = File::open(path)?;
        let offset = f.metadata()?.len().saturating_sub(TAIL);
        f.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        f.take(TAIL).read_to_end(&mut bytes)?;
        for line in bytes.rsplit(|b| *b == b'\n').filter(|b| b.len() <= 512) {
            if let Ok(s) = std::str::from_utf8(line) {
                if let Some(item) = parse(s) {
                    records.push(item);
                    if records.len() == RECORDS {
                        return Ok(records);
                    }
                }
            }
        }
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    const WORLD: &str = concat!(
        "2026.05.04 12:04:44 Debug      -  [AssetBundleDownloadManager] Download for world ",
        "(61.1 MB) started 0 seconds and completed 7 seconds after queueing."
    );
    const AVATAR: &str = concat!(
        "2026.05.04 12:04:45 Debug      -  [AssetBundleDownloadManager] Download for avatar ",
        "(Worn:1 Dist:11.40) (4.7 MB) started 428 seconds and completed 430 seconds after queueing."
    );

    #[test]
    fn counts_only_completed_events_and_excludes_queue_time() {
        let item = parse(AVATAR).unwrap();
        assert_eq!(item.queued_seconds, 428);
        assert_eq!(item.transfer_seconds, 2);
        assert_eq!(item.megabytes, 4.7);
        assert_eq!(item.kind, DownloadKind::Avatar);
        assert_eq!(parse(WORLD).unwrap().transfer_seconds, 7);
        assert_eq!(
            parse(&WORLD.replace("7 seconds", "0 seconds"))
                .unwrap()
                .transfer_seconds,
            0
        );
        assert!(parse(&AVATAR.replace("430 seconds", "1 second")).is_none());
        for noise in ["Starting download", "Unpacking", "Failed download"] {
            assert!(parse(&WORLD.replace("Download for", noise)).is_none());
        }
        assert!(parse(&WORLD.replace("AssetBundleDownloadManager", "Udon")).is_none());
        for other in ["prop", "sticker", "avatar effect", "avatar accessory"] {
            assert!(parse(&AVATAR.replace("for avatar ", &format!("for {other} "))).is_none());
        }
    }

    #[test]
    fn newest_first_with_bounded_history_and_no_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("other.txt"), AVATAR).unwrap();
        for n in 0..9 {
            fs::write(dir.path().join(format!("output_log_{n}.txt")), WORLD).unwrap();
        }
        fs::write(
            dir.path().join("output_log_9.txt"),
            format!("junk\n{AVATAR}\r\n"),
        )
        .unwrap();
        let result = recent(dir.path()).unwrap();
        assert_eq!(result.len(), 6);
        assert_eq!(result[0].kind, DownloadKind::Avatar);
        assert_eq!(result[1].kind, DownloadKind::World);
    }
}
