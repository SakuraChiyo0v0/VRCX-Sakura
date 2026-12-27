//! Read-only inventory estimate. No image files, identifiers or paths in the report.
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use vrcx_0_core::screenshots::ScreenshotMetadata;

#[derive(Default, Serialize)]
struct Preview {
    roots: i64,
    indexed: i64,
    indexed_bytes: i64,
    index_errors: i64,
    missing_metadata: i64,
    invalid_metadata: i64,
    parsed: i64,
    with_world_id: i64,
    with_author_id: i64,
    with_author_avatar: i64,
    with_player_ids: i64,
    inferred_player_lists: i64,
}

fn preview(db: &Connection) -> rusqlite::Result<Preview> {
    let mut result = Preview {
        roots: db.query_row(
            "SELECT COUNT(DISTINCT scan_root) FROM screenshot_files",
            [],
            |row| row.get(0),
        )?,
        ..Default::default()
    };
    let mut query =
        db.prepare("SELECT size_bytes, error IS NOT NULL, metadata_json FROM screenshot_files")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        result.indexed += 1;
        result.indexed_bytes += row.get::<_, i64>(0)?;
        if row.get::<_, bool>(1)? {
            result.index_errors += 1;
            continue;
        }
        let Some(json) = row.get::<_, Option<String>>(2)? else {
            result.missing_metadata += 1;
            continue;
        };
        let Ok(meta) = serde_json::from_str::<ScreenshotMetadata>(&json) else {
            result.invalid_metadata += 1;
            continue;
        };
        if meta.error.is_some() {
            result.invalid_metadata += 1;
            continue;
        }
        result.parsed += 1;
        result.with_world_id += i64::from(!meta.world.id.trim().is_empty());
        result.with_author_id += i64::from(!meta.author.id.trim().is_empty());
        result.with_author_avatar += i64::from(
            meta.author
                .avatar_id
                .is_some_and(|id| !id.trim().is_empty()),
        );
        if meta
            .players
            .iter()
            .any(|player| !player.id.trim().is_empty())
        {
            result.with_player_ids += 1;
            result.inferred_player_lists += i64::from(meta.inferred_from_history == Some(true));
        }
    }
    Ok(result)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("expected path to metadataCache.db")?;
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let snapshot = db.transaction()?;
    println!("{}", serde_json::to_string_pretty(&preview(&snapshot)?)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_unreadable_rows_and_reports_only_counts() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE screenshot_files(scan_root TEXT,size_bytes INTEGER,error TEXT,metadata_json TEXT);
          INSERT INTO screenshot_files VALUES ('private',1,NULL,NULL),('private',2,'failure',NULL),('other',3,NULL,'{');").unwrap();
        let mut meta = ScreenshotMetadata::default();
        meta.world.id = "private".into();
        meta.players.push(vrcx_0_core::screenshots::PlayerDetail {
            id: "private".into(),
            avatar_id: Some("private".into()),
            ..Default::default()
        });
        meta.inferred_from_history = Some(true);
        db.execute(
            "INSERT INTO screenshot_files VALUES ('other',4,NULL,?1)",
            [serde_json::to_string(&meta).unwrap()],
        )
        .unwrap();
        db.execute_batch("PRAGMA query_only=ON").unwrap();
        let p = preview(&db).unwrap();
        assert_eq!((p.roots, p.indexed, p.indexed_bytes), (2, 4, 10));
        assert_eq!(
            (
                p.index_errors,
                p.missing_metadata,
                p.invalid_metadata,
                p.parsed
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            (p.with_world_id, p.with_player_ids, p.inferred_player_lists),
            (1, 1, 1)
        );
        assert_eq!(p.with_author_avatar, 0);
        assert!(!serde_json::to_string(&p).unwrap().contains("private"));
    }
}
