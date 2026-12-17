//! A read-only overlay. Match before filtering or paging: a canonical row with
//! an enriched name must not let the older observation reappear on another page.
use crate::{common::ParamsBuilder, DatabaseService, Result};
use vrcx_0_sync_protocol::dataset::event::WINDOW_NS;

pub(super) fn has_source(db: &DatabaseService, prefix: &str, owner: &str) -> Result<bool> {
    Ok(!db
        .execute(
            "SELECT 1 FROM dataset_sync_standby_source
         WHERE active=1 AND account_prefix=@prefix AND owner=@owner",
            &ParamsBuilder::new()
                .set("prefix", prefix)
                .set("owner", owner)
                .build(),
        )?
        .is_empty())
}

// Only normalized account table names and static feed suffixes reach this function.
pub(super) fn rows(table: &str, suffix: &str) -> String {
    let (fields, transition) = match suffix {
        "feed_gps" => ("location world_name previous_location time group_name", "previous_location location"),
        "feed_online_offline" => ("type location world_name time group_name", "type location"),
        "feed_status" => ("status status_description previous_status previous_status_description",
            "previous_status previous_status_description status status_description"),
        "feed_avatar" => ("owner_id avatar_name current_avatar_image_url current_avatar_thumbnail_image_url previous_current_avatar_image_url previous_current_avatar_thumbnail_image_url",
            "previous_current_avatar_image_url current_avatar_image_url owner_id avatar_name"),
        "feed_bio" => ("bio previous_bio", "previous_bio bio"),
        _ => unreachable!("unsupported feed table"),
    };
    let columns = ["created_at", "user_id", "display_name"]
        .into_iter()
        .chain(fields.split_whitespace())
        .map(|field| format!("json_extract(q.payload,'$.{field}') AS {field}"))
        .collect::<Vec<_>>()
        .join(", ");
    let same = transition
        .split_whitespace()
        .map(|field| format!("h.{field} IS l.{field}"))
        .collect::<Vec<_>>()
        .join(" AND ");
    // Bound candidate lookups using each history table's created_at index.
    // Rank in both directions so one history row never masks repeated visits.
    let seconds = WINDOW_NS / 1_000_000_000;
    format!(
        "(WITH local_feed AS MATERIALIZED (
        SELECT q.seq AS id, {columns}
        FROM dataset_sync_standby_source s JOIN dataset_sync_standby_queue q ON q.source=s.id
        WHERE s.active=1 AND s.owner=@standby_owner AND q.table_name='{table}'
    ), nearby AS (
        SELECT l.id AS local_id, h.id AS history_id,
               abs(round((julianday(h.created_at)-julianday(l.created_at))*86400000)) AS distance
        FROM local_feed l CROSS JOIN {table} h
        WHERE h.created_at >= strftime('%Y-%m-%dT%H:%M:%S',l.created_at,'-{seconds} seconds')
          AND h.created_at < strftime('%Y-%m-%dT%H:%M:%S',l.created_at,'+{upper} seconds')
          AND h.user_id=l.user_id AND {same}
    ), matches AS (
        SELECT local_id,
            row_number() OVER (PARTITION BY history_id ORDER BY distance, local_id) AS local_rank,
            row_number() OVER (PARTITION BY local_id ORDER BY distance, history_id) AS history_rank
        FROM nearby WHERE distance <= {seconds} * 1000
    )
    SELECT * FROM local_feed WHERE id NOT IN
        (SELECT local_id FROM matches WHERE local_rank=1 AND history_rank=1))",
        upper = seconds + 1
    )
}
