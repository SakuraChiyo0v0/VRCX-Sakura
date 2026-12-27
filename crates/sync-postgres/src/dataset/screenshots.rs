//! Scoped screenshot index. File publication and verification precede registration.
use super::{verify_workspace, DatasetStore, StoreError, WorkspaceLock};
use sqlx::{PgConnection, Row};
use uuid::Uuid;
use vrcx_0_sync_protocol::dataset::collection::prefix;

#[derive(Debug, Clone)]
pub struct Library {
    pub workspace: String,
    pub owner: String,
    pub id: Uuid,
}

#[derive(Debug, Clone)]
pub struct Photo {
    pub sha256: String,
    pub size_bytes: i64,
    pub format: String,
    pub width: i32,
    pub height: i32,
    pub captured_ms: i64,
    pub time_source: String,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub author_id: Option<String>,
    pub avatar_id: Option<String>,
    pub instance_id: Option<String>,
    pub thumbnail_sha256: String,
    pub players: Vec<String>,
    pub inferred: bool,
}

#[derive(Default)]
pub struct Filter<'a> {
    pub world: Option<&'a str>,
    pub avatar: Option<&'a str>,
    pub player: Option<&'a str>,
    pub before: Option<(i64, &'a str)>,
}

const INVALID: StoreError =
    StoreError::InvalidDatasetRequest("invalid screenshot scope or metadata");

impl Library {
    pub fn validate(&self) -> Result<(), StoreError> {
        if prefix(&self.owner).is_none() || self.id.is_nil() || self.workspace.is_empty() {
            return Err(INVALID);
        }
        Ok(())
    }
}

async fn installed(conn: &mut PgConnection) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT to_regclass('vrcx_sakura_dataset.screenshot_libraries') IS NOT NULL",
    )
    .fetch_one(conn)
    .await?)
}

impl DatasetStore {
    /// Readers discover only libraries that already have registered objects.
    pub async fn screenshot_libraries(
        &self,
        workspace: &str,
        owner: &str,
    ) -> Result<Vec<(Uuid, i64)>, StoreError> {
        if prefix(owner).is_none() {
            return Err(INVALID);
        }
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(Vec::new());
        }
        let rows = sqlx::query_as::<_, (String, i64)>(
            "SELECT library_id,count(*) FROM vrcx_sakura_dataset.screenshot_objects
            WHERE workspace=$1 AND owner_id=$2 GROUP BY library_id ORDER BY library_id",
        )
        .bind(workspace)
        .bind(owner)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.into_iter()
            .map(|(id, count)| Ok((id.parse().map_err(|_| StoreError::DatasetIntegrity)?, count)))
            .collect()
    }

    /// Resolve all file attributes from the scoped index, never from webview paths.
    pub async fn screenshot_file(
        &self,
        lib: &Library,
        sha: &str,
    ) -> Result<(String, i64, String), StoreError> {
        lib.validate()?;
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(INVALID);
        }
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, &lib.workspace, WorkspaceLock::Read).await?;
        let result=sqlx::query_as("SELECT format,size_bytes,thumbnail_sha256 FROM vrcx_sakura_dataset.screenshot_objects
            WHERE workspace=$1 AND owner_id=$2 AND library_id=$3 AND sha256=$4 AND thumbnail_version=1")
            .bind(&lib.workspace).bind(&lib.owner).bind(lib.id.to_string()).bind(sha)
            .fetch_optional(&mut *tx).await?.ok_or(INVALID)?;
        tx.commit().await?;
        Ok(result)
    }

    /// Probe a bounded batch without creating tables or fetching player data.
    pub async fn screenshot_hashes(
        &self,
        lib: &Library,
        hashes: &[String],
    ) -> Result<std::collections::HashMap<String, String>, StoreError> {
        lib.validate()?;
        if hashes.len() > 256 {
            return Err(INVALID);
        }
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, &lib.workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(Default::default());
        }
        let rows = sqlx::query_as::<_, (String, String, i32)>(
            "SELECT sha256,thumbnail_sha256,thumbnail_version
            FROM vrcx_sakura_dataset.screenshot_objects
            WHERE workspace=$1 AND owner_id=$2 AND library_id=$3 AND sha256=ANY($4)",
        )
        .bind(&lib.workspace)
        .bind(&lib.owner)
        .bind(lib.id.to_string())
        .bind(hashes)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.into_iter()
            .map(|(sha, thumb, version)| {
                if version != 1 {
                    return Err(StoreError::DatasetIntegrity);
                }
                Ok((sha, thumb))
            })
            .collect()
    }

    /// Returns true only for the transaction that inserted the object.
    /// Replays never add private fields to a previously registered photo.
    pub async fn register_screenshot(&self, lib: &Library, p: &Photo) -> Result<bool, StoreError> {
        lib.validate()?;
        if p.players.len() > 1024
            || p.players.iter().any(|id| prefix(id).is_none())
            || p.instance_id.as_ref().is_some_and(|id| {
                id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_digit())
            })
            || p.world_name
                .as_ref()
                .is_some_and(|name| name.len() > 1024 || name.contains(char::is_control))
        {
            return Err(INVALID);
        }
        let mut tx = self.pool.begin().await?;
        verify_workspace(&mut tx, &lib.workspace, WorkspaceLock::Backup).await?;
        if !installed(&mut tx).await? {
            sqlx::query("SELECT pg_advisory_xact_lock(hashtext('vrcx_sakura_dataset.screenshot_libraries'))")
                .execute(&mut *tx).await?;
            if !installed(&mut tx).await? {
                sqlx::raw_sql(include_str!("screenshots.sql"))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        let id = lib.id.to_string();
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.screenshot_libraries(workspace,owner_id,library_id)
            VALUES ($1,$2,$3) ON CONFLICT (workspace,owner_id,library_id) DO NOTHING",
        )
        .bind(&lib.workspace)
        .bind(&lib.owner)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
        let inserted = sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.screenshot_objects
            (workspace,owner_id,library_id,sha256,size_bytes,format,width,height,captured_ms,
             time_source,world_id,world_name,author_id,avatar_id,instance_id,thumbnail_sha256)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
            ON CONFLICT DO NOTHING",
        )
        .bind(&lib.workspace)
        .bind(&lib.owner)
        .bind(&id)
        .bind(&p.sha256)
        .bind(p.size_bytes)
        .bind(&p.format)
        .bind(p.width)
        .bind(p.height)
        .bind(p.captured_ms)
        .bind(&p.time_source)
        .bind(&p.world_id)
        .bind(&p.world_name)
        .bind(&p.author_id)
        .bind(&p.avatar_id)
        .bind(&p.instance_id)
        .bind(&p.thumbnail_sha256)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if inserted && !p.players.is_empty() {
            sqlx::query(
                "INSERT INTO vrcx_sakura_dataset.screenshot_players
                (workspace,owner_id,library_id,sha256,player_id,inferred)
                SELECT DISTINCT $1::text,$2::text,$3::text,$4::text,unnest($5::text[]),$6::boolean",
            )
            .bind(&lib.workspace)
            .bind(&lib.owner)
            .bind(&id)
            .bind(&p.sha256)
            .bind(&p.players)
            .bind(p.inferred)
            .execute(&mut *tx)
            .await?;
        } else if !inserted {
            let matches: bool = sqlx::query_scalar(
                "SELECT size_bytes=$5 AND format=$6 AND thumbnail_sha256=$7
                AND width=$8 AND height=$9 AND thumbnail_version=1
                FROM vrcx_sakura_dataset.screenshot_objects
                WHERE workspace=$1 AND owner_id=$2 AND library_id=$3 AND sha256=$4",
            )
            .bind(&lib.workspace)
            .bind(&lib.owner)
            .bind(&id)
            .bind(&p.sha256)
            .bind(p.size_bytes)
            .bind(&p.format)
            .bind(&p.thumbnail_sha256)
            .bind(p.width)
            .bind(p.height)
            .fetch_one(&mut *tx)
            .await?;
            if !matches {
                return Err(StoreError::DatasetIntegrity);
            }
        }
        tx.commit().await?;
        Ok(inserted)
    }

    pub async fn screenshot_page(
        &self,
        lib: &Library,
        filter: Filter<'_>,
        limit: i64,
    ) -> Result<Vec<Photo>, StoreError> {
        lib.validate()?;
        self.screenshot_rows(lib, filter, limit, None).await
    }

    pub async fn screenshot_matches(
        &self,
        lib: &Library,
        hashes: &[String],
    ) -> Result<Vec<Photo>, StoreError> {
        lib.validate()?;
        self.screenshot_rows(lib, Filter::default(), hashes.len() as i64, Some(hashes))
            .await
    }

    async fn screenshot_rows(
        &self,
        lib: &Library,
        filter: Filter<'_>,
        limit: i64,
        hashes: Option<&[String]>,
    ) -> Result<Vec<Photo>, StoreError> {
        if !(1..=256).contains(&limit) {
            return Err(INVALID);
        }
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, &lib.workspace, WorkspaceLock::Read).await?;
        if !installed(&mut tx).await? {
            return Ok(Vec::new());
        }
        let rows=sqlx::query("SELECT o.*, ARRAY(SELECT player_id FROM vrcx_sakura_dataset.screenshot_players p
            WHERE (p.workspace,p.owner_id,p.library_id,p.sha256)=(o.workspace,o.owner_id,o.library_id,o.sha256)
            ORDER BY player_id) AS players,
            EXISTS (SELECT 1 FROM vrcx_sakura_dataset.screenshot_players p
            WHERE (p.workspace,p.owner_id,p.library_id,p.sha256)=(o.workspace,o.owner_id,o.library_id,o.sha256)
            AND p.inferred) AS inferred
            FROM vrcx_sakura_dataset.screenshot_objects o
            WHERE workspace=$1 AND owner_id=$2 AND library_id=$3
            AND ($4::text IS NULL OR world_id=$4) AND ($5::text IS NULL OR avatar_id=$5)
            AND ($6::text IS NULL OR EXISTS (SELECT 1 FROM vrcx_sakura_dataset.screenshot_players p
            WHERE (p.workspace,p.owner_id,p.library_id,p.sha256)=(o.workspace,o.owner_id,o.library_id,o.sha256)
            AND p.player_id=$6))
            AND ($7::bigint IS NULL OR (captured_ms,sha256)<($7,$8))
            AND ($10::text[] IS NULL OR sha256=ANY($10))
            ORDER BY captured_ms DESC,sha256 DESC LIMIT $9")
            .bind(&lib.workspace).bind(&lib.owner).bind(lib.id.to_string())
            .bind(filter.world).bind(filter.avatar).bind(filter.player)
            .bind(filter.before.map(|v|v.0)).bind(filter.before.map(|v|v.1)).bind(limit).bind(hashes)
            .fetch_all(&mut *tx).await?;
        tx.commit().await?;
        rows.iter()
            .map(|r| {
                if r.try_get::<i32, _>("thumbnail_version")? != 1 {
                    return Err(StoreError::DatasetIntegrity);
                }
                Ok(Photo {
                    sha256: r.try_get("sha256")?,
                    size_bytes: r.try_get("size_bytes")?,
                    format: r.try_get("format")?,
                    width: r.try_get("width")?,
                    height: r.try_get("height")?,
                    captured_ms: r.try_get("captured_ms")?,
                    time_source: r.try_get("time_source")?,
                    world_id: r.try_get("world_id")?,
                    world_name: r.try_get("world_name")?,
                    author_id: r.try_get("author_id")?,
                    avatar_id: r.try_get("avatar_id")?,
                    instance_id: r.try_get("instance_id")?,
                    thumbnail_sha256: r.try_get("thumbnail_sha256")?,
                    players: r.try_get("players")?,
                    inferred: r.try_get("inferred")?,
                })
            })
            .collect()
    }
}
