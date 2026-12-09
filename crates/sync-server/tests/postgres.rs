use std::{env, net::IpAddr, str::FromStr};

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
    response::Response,
    Router,
};
use serde::de::DeserializeOwned;
use sqlx::{postgres::PgConnectOptions, PgPool};
use tower::ServiceExt;
use uuid::Uuid;
use vrcx_0_sync_protocol::{
    backup_checksum, Backup, BackupRecord, BackupSummary, ChangeRequest, ChangeResponse,
    CreateBackupRequest, PullResponse, Snapshot, SyncApiError, SyncInfo, EPOCH_HEADER,
    MAX_SNAPSHOT_RECORDS,
};
use vrcx_0_sync_server::{router, Store};

const TOKEN_A: &str = "devia____________________________________";
const TOKEN_B: &str = "devib____________________________________";

#[tokio::test]
async fn two_devices_can_retry_conflict_restore_and_pull_without_gaps() {
    let Some(pool) = dedicated_test_pool().await else {
        return;
    };
    let store = Store::new(pool.clone()).await.unwrap();
    let app = router(store.clone(), vec![TOKEN_A.into(), TOKEN_B.into()]);
    let info = authenticated_workspace(&app).await;
    let prefix = Uuid::new_v4().to_string();
    let first_key = format!("usr_{prefix}_first");
    let record_a = change(&first_key, Some("A"), 0);
    let record_b = change(&first_key, Some("B"), 0);
    let baseline = snapshot(&app, &info.epoch).await.cursor;

    let (response_a, response_b) = tokio::join!(
        push(&app, TOKEN_A, &info.epoch, &record_a),
        push(&app, TOKEN_B, &info.epoch, &record_b),
    );
    let response_a = json::<ChangeResponse>(response_a, StatusCode::OK).await;
    let response_b = json::<ChangeResponse>(response_b, StatusCode::OK).await;
    let (won, accepted, denied, denied_response) = match (response_a, response_b) {
        (ChangeResponse::Applied { record }, conflict @ ChangeResponse::Conflict { .. }) => {
            (record_a, record, record_b, conflict)
        }
        (conflict @ ChangeResponse::Conflict { .. }, ChangeResponse::Applied { record }) => {
            (record_b, record, record_a, conflict)
        }
        other => panic!("expected exactly one applied record and one conflict, got {other:?}"),
    };
    assert_eq!(accepted.revision, baseline + 1);
    assert_eq!(accepted.memo, won.memo);
    assert_eq!(
        denied_response,
        ChangeResponse::Conflict {
            record: Some(accepted.clone())
        }
    );

    let retried = push(&app, TOKEN_A, &info.epoch, &won).await;
    assert_eq!(
        json::<ChangeResponse>(retried, StatusCode::OK).await,
        ChangeResponse::Applied {
            record: accepted.clone()
        }
    );
    let illegal_reuse = ChangeRequest {
        memo: Some("stale content".into()),
        ..won
    };
    let error = push(&app, TOKEN_A, &info.epoch, &illegal_reuse).await;
    assert_eq!(
        json::<SyncApiError>(error, StatusCode::CONFLICT).await.code,
        "operation_reuse"
    );

    let delete = change(&first_key, None, accepted.revision);
    let deleted = push(&app, TOKEN_A, &info.epoch, &delete).await;
    let ChangeResponse::Applied { record: tombstone } = json(deleted, StatusCode::OK).await else {
        panic!("expected a tombstone");
    };
    assert!(tombstone.memo.is_none());
    let stale = change(&first_key, Some("stale edit"), accepted.revision);
    let response = push(&app, TOKEN_B, &info.epoch, &stale).await;
    assert_eq!(
        json::<ChangeResponse>(response, StatusCode::OK).await,
        ChangeResponse::Conflict {
            record: Some(tombstone.clone())
        }
    );
    let retried_conflict = push(&app, TOKEN_B, &info.epoch, &denied).await;
    assert_eq!(
        json::<ChangeResponse>(retried_conflict, StatusCode::OK).await,
        denied_response
    );

    assert_snapshots(&app, &info.epoch, &prefix).await;
    assert_no_gap(&app, &pool, &info.epoch, &prefix, tombstone.revision).await;

    assert_snapshot_quota(&app, &pool, &info.epoch, &prefix).await;

    let old_epoch = info.epoch;
    store.rotate_epoch().await.unwrap();
    let current = store.info().await.unwrap();
    assert_ne!(current.epoch, old_epoch);
    assert_eq!(current.workspace_id, info.workspace_id);
    let error = push(
        &app,
        TOKEN_A,
        &old_epoch,
        &change(&first_key, Some("old epoch"), 0),
    )
    .await;
    assert_eq!(
        json::<SyncApiError>(error, StatusCode::CONFLICT).await.code,
        "epoch_mismatch"
    );
    let error = get(
        &app,
        TOKEN_A,
        Some(&current.epoch),
        "/pull?after=9223372036854775807",
    )
    .await;
    assert_eq!(
        json::<SyncApiError>(error, StatusCode::CONFLICT).await.code,
        "cursor_ahead"
    );
}

async fn authenticated_workspace(app: &Router) -> SyncInfo {
    let unauthorized = get(app, "bad-but-long-enough-test-credential", None, "/info").await;
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let unauthorized = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/sync/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let no_epoch = get(app, TOKEN_A, None, "/pull?after=0").await;
    assert_eq!(
        json::<SyncApiError>(no_epoch, StatusCode::CONFLICT)
            .await
            .code,
        "epoch_mismatch"
    );
    json(get(app, TOKEN_A, None, "/info").await, StatusCode::OK).await
}

async fn assert_snapshots(app: &Router, epoch: &str, prefix: &str) {
    let records = vec![
        BackupRecord {
            key: format!("usr_{prefix}_z"),
            memo: "晚上好".into(),
        },
        BackupRecord {
            key: format!("usr_{prefix}_a"),
            memo: "hello\nworld".into(),
        },
    ];
    let request = CreateBackupRequest {
        records: records.clone(),
    };
    let saved = post_json(app, TOKEN_A, epoch, "/backups", &request).await;
    let summary: BackupSummary = json(saved, StatusCode::CREATED).await;
    assert_eq!(summary.record_count, 2);
    assert_eq!(summary.sha256, backup_checksum(&records).unwrap());
    let loaded: Backup = json(
        get(
            app,
            TOKEN_B,
            Some(epoch),
            &format!("/backups/{}", summary.id),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(loaded.summary, summary);
    assert_eq!(loaded.records, vec![records[1].clone(), records[0].clone()]);
    let backups: Vec<BackupSummary> = json(
        get(app, TOKEN_B, Some(epoch), "/backups").await,
        StatusCode::OK,
    )
    .await;
    assert!(backups.contains(&summary));

    let request = CreateBackupRequest {
        records: vec![records[0].clone(), records[0].clone()],
    };
    let rejected = post_json(app, TOKEN_B, epoch, "/backups", &request).await;
    assert_eq!(
        json::<SyncApiError>(rejected, StatusCode::BAD_REQUEST)
            .await
            .code,
        "invalid_request"
    );
}

async fn assert_no_gap(app: &Router, pool: &PgPool, epoch: &str, prefix: &str, baseline: i64) {
    let mut tx = pool.begin().await.unwrap();
    let withheld_key = format!("usr_{prefix}_withheld");
    let estimate = serde_json::to_vec(&withheld_key).unwrap().len()
        + serde_json::to_vec("one").unwrap().len()
        + 80;
    let withheld_revision: i64 = sqlx::query_scalar(
        "UPDATE vrcx_sakura_sync.workspace
         SET current_revision = current_revision + 1, snapshot_record_count = snapshot_record_count + 1,
             snapshot_bytes = snapshot_bytes + $1
         WHERE singleton RETURNING current_revision",
    )
    .bind(estimate as i64)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO vrcx_sakura_sync.changes(revision,entity_key,memo) VALUES ($1,$2,'one')",
    )
    .bind(withheld_revision)
    .bind(&withheld_key)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO vrcx_sakura_sync.records(entity_key,memo,revision) VALUES ($1,'one',$2)",
    )
    .bind(&withheld_key)
    .bind(withheld_revision)
    .execute(&mut *tx)
    .await
    .unwrap();
    let request = change(&format!("usr_{prefix}_later"), Some("two"), 0);
    let second_request = request.clone();
    let second_app = app.clone();
    let second_epoch = epoch.to_owned();
    let worker =
        tokio::spawn(
            async move { push(&second_app, TOKEN_B, &second_epoch, &second_request).await },
        );
    assert_eq!(pull(app, epoch, baseline, 1).await.next_cursor, baseline);
    assert_eq!(snapshot(app, epoch).await.cursor, baseline);
    tx.commit().await.unwrap();

    let later: ChangeResponse = json(worker.await.unwrap(), StatusCode::OK).await;
    assert!(
        matches!(later, ChangeResponse::Applied { ref record } if record.revision == withheld_revision + 1)
    );
    let first = pull(app, epoch, baseline, 1).await;
    assert_eq!(first.next_cursor, withheld_revision);
    assert_eq!(first.changes[0].key, withheld_key);
    let second = pull(app, epoch, first.next_cursor, 1).await;
    assert_eq!(second.next_cursor, withheld_revision + 1);
    assert_eq!(second.changes[0].key, request.key);
}

async fn assert_snapshot_quota(app: &Router, pool: &PgPool, epoch: &str, prefix: &str) {
    let (old_count, old_bytes): (i32, i64) = sqlx::query_as(
        "SELECT snapshot_record_count, snapshot_bytes FROM vrcx_sakura_sync.workspace WHERE singleton",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("UPDATE vrcx_sakura_sync.workspace SET snapshot_record_count = $1 WHERE singleton")
        .bind(MAX_SNAPSHOT_RECORDS as i32)
        .execute(pool)
        .await
        .unwrap();
    let before = snapshot(app, epoch).await.cursor;
    let response = push(
        app,
        TOKEN_A,
        epoch,
        &change(&format!("usr_{prefix}_overflow"), Some("new memo"), 0),
    )
    .await;
    assert_eq!(
        json::<SyncApiError>(response, StatusCode::PAYLOAD_TOO_LARGE)
            .await
            .code,
        "snapshot_too_large"
    );
    assert_eq!(snapshot(app, epoch).await.cursor, before);
    sqlx::query(
        "UPDATE vrcx_sakura_sync.workspace SET snapshot_record_count = $1, snapshot_bytes = $2 WHERE singleton",
    )
    .bind(old_count)
    .bind(16_i64 * 1024 * 1024)
    .execute(pool)
    .await
    .unwrap();
    let response = push(
        app,
        TOKEN_A,
        epoch,
        &change(&format!("usr_{prefix}_overflow"), Some("new memo"), 0),
    )
    .await;
    assert_eq!(
        json::<SyncApiError>(response, StatusCode::PAYLOAD_TOO_LARGE)
            .await
            .code,
        "snapshot_too_large"
    );
    assert_eq!(snapshot(app, epoch).await.cursor, before);
    sqlx::query("UPDATE vrcx_sakura_sync.workspace SET snapshot_bytes = $1 WHERE singleton")
        .bind(old_bytes)
        .execute(pool)
        .await
        .unwrap();
}

async fn dedicated_test_pool() -> Option<PgPool> {
    let Ok(url) = env::var("VRCX_SYNC_TEST_DATABASE_URL") else {
        eprintln!("VRCX_SYNC_TEST_DATABASE_URL not set; PostgreSQL integration test skipped");
        return None;
    };
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(options
        .get_host()
        .parse::<IpAddr>()
        .is_ok_and(|host| host.is_loopback()));
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("vrcx_sync_test")));
    Some(PgPool::connect_with(options).await.unwrap())
}

fn change(key: &str, memo: Option<&str>, base_revision: i64) -> ChangeRequest {
    ChangeRequest {
        operation_id: Uuid::new_v4().to_string(),
        key: key.into(),
        memo: memo.map(str::to_owned),
        base_revision,
    }
}

async fn snapshot(app: &Router, epoch: &str) -> Snapshot {
    json(
        get(app, TOKEN_A, Some(epoch), "/snapshot").await,
        StatusCode::OK,
    )
    .await
}

async fn pull(app: &Router, epoch: &str, after: i64, limit: u32) -> PullResponse {
    json(
        get(
            app,
            TOKEN_A,
            Some(epoch),
            &format!("/pull?after={after}&limit={limit}"),
        )
        .await,
        StatusCode::OK,
    )
    .await
}

async fn push(app: &Router, token: &str, epoch: &str, request: &ChangeRequest) -> Response {
    post_json(app, token, epoch, "/push", request).await
}

async fn get(app: &Router, token: &str, epoch: Option<&str>, route: &str) -> Response {
    let mut request = Request::builder()
        .uri(format!("/v1/sync{route}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(epoch) = epoch {
        request = request.header(EPOCH_HEADER, epoch);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn post_json(
    app: &Router,
    token: &str,
    epoch: &str,
    route: &str,
    request: &impl serde::Serialize,
) -> Response {
    app.clone()
        .oneshot(
            Request::post(format!("/v1/sync{route}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(EPOCH_HEADER, epoch)
                .body(Body::from(serde_json::to_vec(request).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn json<T: DeserializeOwned>(response: Response, status: StatusCode) -> T {
    let actual = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(actual, status, "{}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes).unwrap()
}
