//! Read-only snapshot access for indexing an existing photo directory.
use rusqlite::{Connection, OpenFlags, Result};
use std::path::Path;
pub use vrcx_0_persistence::screenshot_cache::ScreenshotLibraryEntry;

fn readonly(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(c)
}

pub fn entries(base: &Path, root: &str) -> Result<Vec<ScreenshotLibraryEntry>> {
    let db = readonly(&base.join("metadataCache.db"))?;
    let mut q=db.prepare("SELECT path,size_bytes,modified_at,width,height,world_id,world_name,captured_at_ms,metadata_json,error FROM screenshot_files WHERE scan_root=?1 AND index_version<>?2")?;
    let rows = q.query_map(
        rusqlite::params![
            root,
            vrcx_0_persistence::screenshot_cache::NAS_INDEX_VERSION
        ],
        |r| {
            Ok(ScreenshotLibraryEntry {
                path: r.get(0)?,
                size_bytes: r.get(1)?,
                modified_at: r.get(2)?,
                width: r.get(3)?,
                height: r.get(4)?,
                world_id: r.get(5)?,
                world_name: r.get(6)?,
                captured_at_ms: r.get(7)?,
                metadata_json: r.get(8)?,
                error: r.get(9)?,
                scan_root: root.into(),
                file_name: String::new(),
                folder_path: String::new(),
                created_at: None,
                captured_at: None,
            })
        },
    )?;
    rows.collect()
}
