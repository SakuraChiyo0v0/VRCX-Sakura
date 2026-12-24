//! One control row per account. The workspace row serializes handoff and business writes.
//! Heartbeats deliberately do not advance the change stream.
use super::{verify_workspace, DatasetStore, WorkspaceLock};
use crate::StoreError;
use chrono::{DateTime, Utc};
use sqlx::{
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
    ConnectOptions, PgConnection, PgPool, Row,
};
use std::time::Duration;
use vrcx_0_sync_protocol::dataset::{
    collection::{history, permits_upload, prefix, StandbyScope},
    DatasetMutation,
};

type Result<T> = std::result::Result<T, StoreError>;
pub const CHANGED: &str = "collector assignment changed";
const STALE: StoreError = StoreError::InvalidDatasetRequest(CHANGED);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub owner: String,
    pub device: String,
    pub generation: i64,
    pub cutoff: i64,
    pub managed: bool,
    pub releasing: bool,
    pub ready: bool,
    pub online: bool,
    pub profiles: bool,
    pub pending: u32,
    pub heartbeat: String,
    /// PostgreSQL clock, valid only for an uninterrupted run of this collector.
    pub continuous_since: Option<i64>,
    pub last_upload: Option<String>,
    pub gap: Option<String>,
}

impl Control {
    pub fn collecting(&self) -> bool {
        self.online
            && self.ready
            && !self
                .gap
                .as_deref()
                .is_some_and(|s| s.trim_end().ends_with("/ open"))
    }
}

pub struct Heartbeat<'a> {
    pub owner: &'a str,
    pub device: &'a str,
    pub continuing: bool,
    pub ready: bool,
    pub profiles: bool,
    pub pending: u32,
    pub last_upload: Option<&'a str>,
    pub gap: Option<&'a str>,
}

pub enum Writer<'a> {
    Desktop(&'a [Control]),
    /// Insert-only observations from the desktop's private standby queue.
    Recovery(
        &'a StandbyScope,
        Option<&'a vrcx_0_sync_protocol::dataset::event::RecoveryGap>,
    ),
    Collector {
        owner: &'a str,
        device: &'a str,
        generation: i64,
    },
}

pub fn connection_pool(options: PgConnectOptions) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .idle_timeout(Duration::from_secs(60))
        .acquire_timeout(Duration::from_secs(8))
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query(
                    "SELECT pg_catalog.set_config('statement_timeout', '30s', false),
                        pg_catalog.set_config('lock_timeout', '10s', false)",
                )
                .execute(connection)
                .await?;
                Ok(())
            })
        })
        .connect_lazy_with(options.disable_statement_logging())
}

pub fn connection_url(value: &str) -> Result<PgConnectOptions> {
    let invalid = || StoreError::InvalidDatasetRequest("invalid PostgreSQL URL");
    let url = url::Url::parse(value.trim()).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "postgresql" | "postgres") {
        return Err(invalid());
    }
    let mut options: PgConnectOptions = value.trim().parse().map_err(|_| invalid())?;
    let host = options.get_host();
    if !url
        .query_pairs()
        .any(|(k, _)| matches!(k.as_ref(), "sslmode" | "ssl-mode"))
        && options.get_socket().is_none()
        && !host.eq_ignore_ascii_case("localhost")
        && !host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    {
        options = options.ssl_mode(PgSslMode::VerifyFull);
    }
    Ok(options.disable_statement_logging())
}

pub(super) async fn controls(conn: &mut PgConnection) -> Result<Vec<Control>> {
    let exists: bool = sqlx::query_scalar(
        "SELECT to_regclass('vrcx_sakura_dataset.collection_control') IS NOT NULL",
    )
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        return Ok(Vec::new());
    }
    sqlx::query(
        "SELECT c.*, EXTRACT(EPOCH FROM seen_at)::bigint AS heartbeat,
        CASE WHEN (to_jsonb(c)->>'coverage_at')::timestamptz = seen_at
             THEN (to_jsonb(c)->>'coverage_start')::bigint END AS continuous_since,
        seen_at > clock_timestamp() - interval '90 seconds' AS online
        FROM vrcx_sakura_dataset.collection_control c",
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| {
        let owner: String = r.try_get("owner")?;
        if prefix(&owner).as_deref() != Some(r.try_get::<&str, _>("owner_key")?) {
            return Err(StoreError::DatasetIntegrity);
        }
        Ok(Control {
            owner,
            device: r.try_get("device")?,
            generation: r.try_get("generation")?,
            cutoff: r.try_get("cutoff")?,
            managed: r.try_get("managed")?,
            releasing: r.try_get("releasing")?,
            ready: r.try_get("ready")?,
            online: r.try_get("online")?,
            profiles: r.try_get("profiles")?,
            pending: r
                .try_get::<i64, _>("pending")?
                .try_into()
                .map_err(|_| StoreError::DatasetIntegrity)?,
            heartbeat: DateTime::<Utc>::from_timestamp(r.try_get("heartbeat")?, 0)
                .ok_or(StoreError::DatasetIntegrity)?
                .to_rfc3339(),
            continuous_since: r.try_get("continuous_since")?,
            last_upload: r.try_get("last_upload")?,
            gap: r.try_get("gap")?,
        })
    })
    .collect()
}

pub(super) async fn authorize(
    conn: &mut PgConnection,
    workspace: &str,
    writer: &Writer<'_>,
    batch: &[DatasetMutation],
) -> Result<()> {
    let current = controls(conn).await?;
    match writer {
        Writer::Recovery(scope, gap) => {
            // Recheck under the same workspace lock as the actual writes. A
            // handoff or heartbeat can race the desktop's preceding read.
            let valid = current.iter().any(|c| {
                c.owner == scope.owner
                    && c.device == scope.device
                    && !c.releasing
                    && c.pending == 0
                    && gap.is_none_or(|expected| {
                        c.gap
                            .as_deref()
                            .and_then(vrcx_0_sync_protocol::dataset::event::RecoveryGap::parse)
                            .is_some_and(|current| {
                                current.start == expected.start && current.end == expected.end
                            })
                    })
                    && if c.managed {
                        c.generation == scope.generation && c.collecting()
                    } else {
                        scope.generation.checked_add(1) == Some(c.generation)
                    }
            });
            if !valid
                || scope.workspace != workspace
                || scope.generation < 1
                || scope.profile_id.is_empty()
                || scope.profile_id == scope.device
                || batch.iter().any(|m| {
                    m.base_revision != 0
                        || m.source_id.as_deref() != Some(scope.profile_id.as_str())
                        || !permits_upload(&scope.owner, &m.row, false)
                })
            {
                return Err(STALE);
            }
        }
        Writer::Desktop(known) => {
            for c in &current {
                let expected = known
                    .iter()
                    .find(|v| v.owner == c.owner)
                    .map_or(0, |v| v.generation);
                if (c.managed || expected != c.generation)
                    && batch.iter().any(|m| {
                        history(&c.owner, &m.row.key.table, m.row.row.as_deref()).is_some()
                    })
                {
                    return Err(STALE);
                }
            }
            if known
                .iter()
                .any(|k| k.managed && !current.iter().any(|c| c.owner == k.owner))
            {
                return Err(STALE);
            }
        }
        Writer::Collector {
            owner,
            device,
            generation,
        } => {
            let control = current
                .iter()
                .find(|c| {
                    c.owner == *owner
                        && c.device == *device
                        && c.generation == *generation
                        && c.managed
                })
                .ok_or(STALE)?;
            if batch.iter().any(|m| {
                m.source_id.as_deref() != Some(*device)
                    || !permits_upload(owner, &m.row, control.profiles)
            }) {
                return Err(STALE);
            }
        }
    }
    Ok(())
}

impl DatasetStore {
    /// Read only the assigned account's current id/number pairs. Never
    /// import a desktop's profile fields, membership or historical numbers.
    pub async fn collector_friend_numbers(
        &self,
        workspace: &str,
        owner: &str,
        device: &str,
        generation: i64,
        after: Option<i64>,
    ) -> Result<(i64, Option<Vec<(String, i64)>>)> {
        let table = format!("{}_friend_log_current", prefix(owner).ok_or(STALE)?);
        let mut tx = self.read_transaction().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        authorize(
            &mut tx,
            workspace,
            &Writer::Collector {
                owner,
                device,
                generation,
            },
            &[],
        )
        .await?;
        if let Some(cursor) = after {
            let changed: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM vrcx_sakura_dataset.changes
                 WHERE revision > $1 AND table_name=$2)",
            )
            .bind(cursor)
            .bind(&table)
            .fetch_one(&mut *tx)
            .await?;
            if !changed {
                tx.commit().await?;
                return Ok((head, None));
            }
        }
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT coalesce(row_json::jsonb->>'user_id',''), coalesce(row_json::jsonb->>'friend_number','')
             FROM vrcx_sakura_dataset.changes c
             JOIN vrcx_sakura_dataset.records r ON r.revision=c.revision AND r.key_sha256=c.key_sha256
             WHERE c.table_name=$1 AND c.row_json IS NOT NULL",
        ).bind(table).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        // Legacy null or invalid numbers invalidate the whole list in the
        // collector. Do not block history upload on a bad number.
        let numbers = rows
            .into_iter()
            .map(|(id, number)| (id, number.parse().unwrap_or_default()))
            .collect();
        Ok((head, Some(numbers)))
    }

    /// Only tombstone keys are needed by the collector. Advance over unrelated
    /// revisions without transferring a user's other datasets into the container.
    pub async fn collector_deletions(
        &self,
        workspace: &str,
        owner: &str,
        after: i64,
        through: i64,
    ) -> Result<Vec<(i64, String, String)>> {
        let tables =
            vrcx_0_sync_protocol::dataset::collection::history_tables(owner).ok_or(STALE)?;
        let mut tx = self.read_transaction().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if through > head || after > through {
            return Err(StoreError::CursorAhead);
        }
        let rows = sqlx::query_as(
            "SELECT revision,table_name,row_identity
                FROM vrcx_sakura_dataset.changes WHERE revision>$1 AND revision<=$2
                AND row_json IS NULL AND table_name=ANY($3::text[]) ORDER BY revision LIMIT 256",
        )
        .bind(after)
        .bind(through)
        .bind(tables)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows)
    }

    /// A revoked upload can only read its prior acknowledgement, never resubmit its payload.
    pub async fn acknowledged(&self, workspace: &str, op: &str) -> Result<Option<i64>> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let revision = sqlx::query_scalar(
            "SELECT result_revision FROM vrcx_sakura_dataset.receipts
                WHERE operation_id=$1 AND applied AND result_revision IS NOT NULL",
        )
        .bind(op)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(revision)
    }

    pub async fn collection_controls(&self, workspace: &str) -> Result<Vec<Control>> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let result = controls(&mut tx).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub async fn heartbeat(&self, workspace: &str, h: Heartbeat<'_>) -> Result<Control> {
        let key = prefix(h.owner).ok_or(STALE)?;
        if h.device.is_empty() || h.device.len() > 128 || h.gap.is_some_and(|s| s.len() > 256) {
            return Err(STALE);
        }
        let mut tx = self.pool.begin().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Write).await?;
        // A pre-provisioned collector may only have permission to update
        // heartbeat columns. Continue sending legacy pulses until upgraded.
        let schema: Option<(bool, i64, bool)> = sqlx::query_as(
            "SELECT pg_has_role(c.relowner, 'USAGE'), count(a.attnum),
                    coalesce(bool_and(has_column_privilege(c.oid, a.attnum, 'INSERT')
                        AND has_column_privilege(c.oid, a.attnum, 'UPDATE')), false)
             FROM pg_class c LEFT JOIN pg_attribute a ON a.attrelid=c.oid
                AND a.attname IN ('coverage_start','coverage_at') AND NOT a.attisdropped
             WHERE c.oid=to_regclass('vrcx_sakura_dataset.collection_control')
             GROUP BY c.oid, c.relowner",
        )
        .fetch_optional(&mut *tx)
        .await?;
        if schema.is_none() {
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.collection_control(
                owner_key text PRIMARY KEY, owner text NOT NULL UNIQUE, device text NOT NULL,
                generation bigint NOT NULL DEFAULT 0, cutoff bigint NOT NULL DEFAULT 0,
                managed boolean NOT NULL DEFAULT false, releasing boolean NOT NULL DEFAULT false,
                seen_at timestamptz NOT NULL, ready boolean NOT NULL, profiles boolean NOT NULL,
                pending bigint NOT NULL, last_upload text, gap text,
                coverage_start bigint, coverage_at timestamptz
            )",
            )
            .execute(&mut *tx)
            .await?;
        } else if matches!(schema, Some((true, 0 | 1, _))) {
            sqlx::query(
                "ALTER TABLE vrcx_sakura_dataset.collection_control
                ADD COLUMN IF NOT EXISTS coverage_start bigint,
                ADD COLUMN IF NOT EXISTS coverage_at timestamptz",
            )
            .execute(&mut *tx)
            .await?;
        }
        // Older collectors only update seen_at. Match coverage_at to that
        // exact heartbeat so a downgrade cannot advertise stale continuity.
        // An inactive candidate may be replaced after it stops checking in. A live
        // assignment never expires, even when there has been no network for months.
        let coverage = matches!(schema, None | Some((true, _, _)) | Some((_, 2, true)));
        let statement = if coverage {
            "INSERT INTO vrcx_sakura_dataset.collection_control AS c
            (owner_key,owner,device,seen_at,ready,profiles,pending,last_upload,gap,coverage_at,coverage_start)
            VALUES($1,$2,$3,statement_timestamp(),$4,$5,$6,$7,$8,statement_timestamp(),
                    ceil(extract(epoch FROM statement_timestamp()))::bigint)
            ON CONFLICT(owner_key) DO UPDATE SET
                device=excluded.device,seen_at=excluded.seen_at,ready=excluded.ready,
                coverage_at=excluded.seen_at,
                coverage_start=CASE WHEN $9 AND c.device=excluded.device AND c.ready AND excluded.ready
                    AND c.gap IS NOT DISTINCT FROM excluded.gap AND c.coverage_at=c.seen_at
                    AND excluded.seen_at BETWEEN c.seen_at AND c.seen_at + interval '90 seconds'
                    THEN c.coverage_start ELSE excluded.coverage_start END,
                profiles=excluded.profiles,pending=excluded.pending,last_upload=excluded.last_upload,gap=excluded.gap
            WHERE c.owner=excluded.owner AND (c.device=excluded.device OR
                (NOT c.managed AND c.seen_at <= clock_timestamp() - interval '90 seconds'))"
        } else {
            "INSERT INTO vrcx_sakura_dataset.collection_control AS c
            (owner_key,owner,device,seen_at,ready,profiles,pending,last_upload,gap)
            VALUES($1,$2,$3,clock_timestamp(),$4,$5,$6,$7,$8)
            ON CONFLICT(owner_key) DO UPDATE SET
                device=excluded.device,seen_at=excluded.seen_at,ready=excluded.ready,
                profiles=excluded.profiles,pending=excluded.pending,last_upload=excluded.last_upload,gap=excluded.gap
            WHERE c.owner=excluded.owner AND (c.device=excluded.device OR
                (NOT c.managed AND c.seen_at <= clock_timestamp() - interval '90 seconds'))"
        };
        let mut query = sqlx::query(statement)
            .bind(key)
            .bind(h.owner)
            .bind(h.device)
            .bind(h.ready)
            .bind(h.profiles)
            .bind(i64::from(h.pending))
            .bind(h.last_upload)
            .bind(h.gap);
        if coverage {
            query = query.bind(h.continuing);
        }
        let updated = query.execute(&mut *tx).await?;
        if updated.rows_affected() != 1 {
            return Err(STALE);
        }
        let status = controls(&mut tx)
            .await?
            .into_iter()
            .find(|c| c.owner == h.owner)
            .ok_or(STALE)?;
        if status.cutoff > head {
            return Err(StoreError::CursorAhead);
        }
        tx.commit().await?;
        Ok(status)
    }

    /// Desktop requests a normal switch. The collector itself must drain and
    /// acknowledge before desktop writes become valid again.
    pub async fn request_collection(
        &self,
        workspace: &str,
        owner: &str,
        device: &str,
        generation: i64,
        enable: bool,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Write).await?;
        let c = controls(&mut tx)
            .await?
            .into_iter()
            .find(|c| {
                c.owner == owner
                    && c.device == device
                    && c.generation == generation
                    && c.managed != enable
                    && !c.releasing
                    && c.online
            })
            .ok_or(STALE)?;
        if c.cutoff > head || (enable && (!c.collecting() || c.pending != 0)) {
            return Err(STALE);
        }
        sqlx::query(
            "UPDATE vrcx_sakura_dataset.collection_control SET managed=true, releasing=NOT $2,
            generation=generation+CASE WHEN $2 THEN 1 ELSE 0 END,
            cutoff=CASE WHEN $2 THEN $3 ELSE cutoff END WHERE owner=$1",
        )
        .bind(owner)
        .bind(enable)
        .bind(head)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn finish_release(
        &self,
        workspace: &str,
        owner: &str,
        device: &str,
        generation: i64,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Write).await?;
        let updated=sqlx::query("UPDATE vrcx_sakura_dataset.collection_control
            SET managed=false,releasing=false,generation=generation+1,cutoff=$4
            WHERE owner=$1 AND device=$2 AND generation=$3 AND managed AND releasing AND pending=0 AND cutoff<=$4")
            .bind(owner).bind(device).bind(generation).bind(head).execute(&mut *tx).await?;
        if updated.rows_affected() != 1 {
            return Err(STALE);
        }
        tx.commit().await?;
        Ok(())
    }
}
