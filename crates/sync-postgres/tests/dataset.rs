use std::{env, net::IpAddr, str::FromStr, time::Duration};

use sqlx::{postgres::PgConnectOptions, PgPool};
use uuid::Uuid;
use vrcx_0_sync_postgres::{
    dataset::{DATASET_BACKUP_CHUNK_BYTES, DATASET_PUSH_LIMIT},
    DatasetStore, StoreError,
};
use vrcx_0_sync_protocol::dataset::{DatasetKey, DatasetMutation, DatasetPushResult, DatasetRow};

#[tokio::test]
async fn typed_dataset_can_replay_multiple_tables_and_verify_streamed_backups() {
    let Ok(url) = env::var("VRCX_DATASET_TEST_DATABASE_URL") else {
        eprintln!("VRCX_DATASET_TEST_DATABASE_URL is unset; dataset integration test skipped");
        return;
    };
    let options = PgConnectOptions::from_str(&url).unwrap();
    assert!(options
        .get_host()
        .parse::<IpAddr>()
        .is_ok_and(|host| host.is_loopback()));
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("vrcx_dataset_test")));
    let pool = PgPool::connect_with(options).await.unwrap();
    let store = DatasetStore::new(pool.clone());

    let existing = store.probe().await.unwrap();
    let (left, right) = tokio::join!(store.initialize(), store.initialize());
    let workspace = left.unwrap();
    assert_eq!(right.unwrap(), workspace);
    assert!(existing.is_none_or(|id| id == workspace));
    assert_eq!(store.probe().await.unwrap(), Some(workspace.clone()));
    assert!(matches!(
        store.head("other-workspace").await,
        Err(StoreError::EpochMismatch)
    ));

    let user_key = format!("usr_{}", Uuid::new_v4());
    let baseline = store.head(&workspace).await.unwrap();
    let memo_a = change("memos", &user_key, Some(r#"{"memo":"甲"}"#), 0);
    let memo_b = change("memos", &user_key, Some(r#"{"memo":"乙"}"#), 0);
    let long_identity = user_key.clone() + &"字".repeat(9000);
    let other = change(
        "game_log",
        &long_identity,
        Some(r#"{"location":"wrld_a"}"#),
        0,
    );
    let batch_a = [memo_a.clone(), other.clone(), other.clone()];
    let batch_b = [memo_b.clone()];
    let (res_a, res_b) = tokio::join!(
        store.push(&workspace, &batch_a),
        store.push(&workspace, &batch_b)
    );
    let res_a = res_a.unwrap();
    let res_b = res_b.unwrap();
    assert_eq!(res_a.len(), 3);
    assert_eq!(res_a[1], res_a[2]);
    assert_eq!(res_b.len(), 1);
    let (accepted, losing) = match (&res_a[0], &res_b[0]) {
        (DatasetPushResult::Applied(record), DatasetPushResult::Conflict(Some(conflict))) => {
            assert_eq!(record, conflict);
            (record, &memo_b)
        }
        (DatasetPushResult::Conflict(Some(conflict)), DatasetPushResult::Applied(record)) => {
            assert_eq!(record, conflict);
            (record, &memo_a)
        }
        result => panic!("expected a single winning edit, got {result:?}"),
    };
    assert_eq!(store.head(&workspace).await.unwrap(), baseline + 2);
    assert_eq!(
        store
            .record(&workspace, &memo_a.row.key)
            .await
            .unwrap()
            .as_ref(),
        Some(accepted),
    );
    assert!(matches!(
        store.record("other-workspace", &memo_a.row.key).await,
        Err(StoreError::EpochMismatch)
    ));
    assert_eq!(
        store
            .record(&workspace, &other.row.key)
            .await
            .unwrap()
            .unwrap()
            .row,
        other.row
    );
    let rejected = store
        .push(&workspace, std::slice::from_ref(losing))
        .await
        .unwrap();
    assert_eq!(
        rejected,
        vec![DatasetPushResult::Conflict(Some(accepted.clone()))]
    );

    // Reusing the operation ID with changed contents rolls back the whole batch.
    let mut reused = losing.clone();
    reused.row.row = None;
    let rollback_candidate = change("memos", &(user_key.clone() + "_unused"), Some("{}"), 0);
    assert!(matches!(
        store.push(&workspace, &[rollback_candidate, reused]).await,
        Err(StoreError::OperationReuse)
    ));
    assert_eq!(store.head(&workspace).await.unwrap(), baseline + 2);

    let tombstone = change("memos", &user_key, None, accepted.revision);
    let result = store.push(&workspace, &[tombstone]).await.unwrap();
    let DatasetPushResult::Applied(deleted) = &result[0] else {
        panic!("expected deletion to apply");
    };
    assert!(deleted.row.row.is_none());
    assert_eq!(
        store
            .record(&workspace, &memo_a.row.key)
            .await
            .unwrap()
            .as_ref(),
        Some(deleted),
    );
    let stale_edit = change(
        "memos",
        &user_key,
        Some(r#"{"memo":"旧"}"#),
        accepted.revision,
    );
    assert_eq!(
        store.push(&workspace, &[stale_edit]).await.unwrap(),
        vec![DatasetPushResult::Conflict(Some(deleted.clone()))]
    );

    let mut cursor = baseline;
    let mut history = Vec::new();
    loop {
        let records = store.pull(&workspace, cursor, 1).await.unwrap();
        let Some(last) = records.last() else {
            break;
        };
        assert_eq!(last.revision, cursor + 1);
        cursor = last.revision;
        history.extend(records);
    }
    assert_eq!(history.len(), 3);
    assert!(history.iter().any(|record| record.row == other.row));
    assert_eq!(history.last(), Some(deleted));
    assert!(matches!(
        store.pull(&workspace, cursor + 1, 1).await,
        Err(StoreError::CursorAhead)
    ));
    assert!(matches!(
        store
            .push(&workspace, &vec![other; DATASET_PUSH_LIMIT + 1])
            .await,
        Err(StoreError::InvalidDatasetRequest(_))
    ));

    assert_backup_streams(&store, &pool, &workspace, &user_key).await;
    assert_event_observations(&store, &pool, &workspace).await;
    assert_relationship_observations(&store, &workspace).await;
}

async fn assert_relationship_observations(store: &DatasetStore, workspace: &str) {
    let make_table = || format!("usr_{}_friend_log_history", Uuid::new_v4().simple());
    let relation = |table: &str, source: &str, second: &str, action: &str| {
        let timestamp = format!("2026-12-09T03:00:{second}Z");
        let row = serde_json::json!({
            "created_at": timestamp,
            "user_id": "same_friend",
            "type": action,
            "display_name": source,
        });
        let mut mutation = change(
            table,
            &format!("{timestamp}/{action}"),
            Some(&row.to_string()),
            0,
        );
        mutation.source_id = Some(source.into());
        mutation
    };

    let table = make_table();
    let head = store.head(workspace).await.unwrap();
    let batch = [
        relation(&table, "first", "00.100", "Unfriend"),
        relation(&table, "second", "00.160", "Unfriend"),
        relation(&table, "third", "02.100", "Unfriend"),
        relation(&table, "fourth", "02.100000001", "Unfriend"),
    ];
    let outcomes = store.push(workspace, &batch).await.unwrap();
    assert!(matches!(
        outcomes.as_slice(),
        [
            DatasetPushResult::Applied(first),
            DatasetPushResult::Coalesced(second),
            DatasetPushResult::Coalesced(third),
            DatasetPushResult::Applied(_)
        ] if first == second && first == third
    ));
    assert_eq!(store.head(workspace).await.unwrap(), head + 2);

    for reverse_time in ["10.130", "10.160"] {
        let table = make_table();
        let batch = [
            relation(&table, "first", "10.100", "Unfriend"),
            relation(&table, "second", "10.160", "Unfriend"),
            relation(&table, "first", reverse_time, "Friend"),
        ];
        let outcomes = store.push(workspace, &batch).await.unwrap();
        assert!(outcomes
            .iter()
            .all(|result| matches!(result, DatasetPushResult::Applied(_))));
    }

    let table = make_table();
    let first = relation(&table, "first", "20.100", "Unfriend");
    let reverse = relation(&table, "first", "20.130", "Friend");
    store.push(workspace, &[first, reverse]).await.unwrap();
    let next = relation(&table, "second", "20.160", "Unfriend");
    assert!(matches!(
        store.push(workspace, &[next]).await.unwrap().as_slice(),
        [DatasetPushResult::Applied(_)]
    ));
}

async fn assert_event_observations(store: &DatasetStore, pool: &PgPool, workspace: &str) {
    let table = format!("usr_{}_feed_gps", Uuid::new_v4().simple());
    let first = location(&table, "first", "00", "a", "b");
    let second = location(&table, "second", "07", "a", "b");
    let a = [first.clone()];
    let b = [second.clone()];
    let head = store.head(workspace).await.unwrap();
    let (a_result, b_result) = tokio::join!(store.push(workspace, &a), store.push(workspace, &b));
    let a_result = a_result.unwrap();
    let b_result = b_result.unwrap();
    let (canonical, alias, original_receipt) = match (&a_result[0], &b_result[0]) {
        (DatasetPushResult::Applied(a), DatasetPushResult::Coalesced(b)) => {
            assert_eq!(a, b);
            (a, &second, &b_result)
        }
        (DatasetPushResult::Coalesced(a), DatasetPushResult::Applied(b)) => {
            assert_eq!(a, b);
            (b, &first, &a_result)
        }
        pair => panic!("expected one logical event: {pair:?}"),
    };
    assert_eq!(store.head(workspace).await.unwrap(), head + 1);
    assert_eq!(
        store
            .push(workspace, std::slice::from_ref(alias))
            .await
            .unwrap(),
        *original_receipt
    );

    let mut original = alias.clone();
    original.operation_id = Uuid::new_v4().to_string();
    let mut raw: serde_json::Value =
        serde_json::from_str(alias.row.row.as_deref().unwrap()).unwrap();
    raw["time"] = 8_000.into();
    let updated = raw.to_string();
    original.row.row = Some(updated.clone());
    let refreshed = store
        .push(workspace, std::slice::from_ref(&original))
        .await
        .unwrap();
    let [DatasetPushResult::Coalesced(improved)] = refreshed.as_slice() else {
        panic!("expected a duration update")
    };
    assert_eq!(improved.row.key, canonical.row.key);
    assert_eq!(improved.revision, canonical.revision + 1);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(improved.row.row.as_deref().unwrap()).unwrap()
            ["time"],
        8000
    );
    assert_eq!(store.push(workspace, &[original]).await.unwrap(), refreshed);
    let canonical = improved;
    let source_rows: Vec<String> = sqlx::query_scalar(
        "SELECT source_row FROM vrcx_sakura_dataset.event_observations
         WHERE source_id = $1 AND source_row = $2",
    )
    .bind(alias.source_id.as_deref().unwrap())
    .bind(&updated)
    .fetch_all(pool)
    .await
    .unwrap();
    assert!(!source_rows.is_empty());

    let last_inside = location(&table, "third", "08", "a", "b");
    let outside = location(&table, "fourth", "08.000000001", "a", "b");
    let outcomes = store
        .push(workspace, &[last_inside, outside])
        .await
        .unwrap();
    assert_eq!(outcomes[0], DatasetPushResult::Coalesced(canonical.clone()));
    assert!(matches!(outcomes[1], DatasetPushResult::Applied(_)));

    let removed = change(
        &table,
        &canonical.row.key.identity,
        None,
        canonical.revision,
    );
    let result = store.push(workspace, &[removed]).await.unwrap();
    let DatasetPushResult::Applied(removed) = &result[0] else {
        panic!("deletion did not apply");
    };
    let mut replayed_alias = alias.clone();
    replayed_alias.operation_id = Uuid::new_v4().to_string();
    assert_eq!(
        store.push(workspace, &[replayed_alias]).await.unwrap(),
        [DatasetPushResult::Coalesced(removed.clone())]
    );
    assert_eq!(
        store
            .push(workspace, std::slice::from_ref(alias))
            .await
            .unwrap(),
        *original_receipt
    );

    let subject = format!("usr_{}_feed_gps", Uuid::new_v4().simple());
    let batch = [
        location(&subject, "first", "00", "a", "b"),
        location(&subject, "second", "07", "a", "b"),
        location(&subject, "third", "14", "a", "b"),
    ];
    let outcomes = store.push(workspace, &batch).await.unwrap();
    assert!(matches!(
        outcomes.as_slice(),
        [
            DatasetPushResult::Applied(first),
            DatasetPushResult::Coalesced(second),
            DatasetPushResult::Applied(_)
        ] if first == second
    ));

    let continuous = format!("usr_{}_feed_gps", Uuid::new_v4().simple());
    let another_account = format!("usr_{}_feed_gps", Uuid::new_v4().simple());
    let batch = [
        location(&continuous, "first", "00", "a", "b"),
        location(&continuous, "first", "02", "a", "b"),
        location(&continuous, "second", "03", "a", "b"),
        location(&another_account, "second", "03", "a", "b"),
    ];
    let outcomes = store.push(workspace, &batch).await.unwrap();
    assert!(outcomes
        .iter()
        .all(|result| matches!(result, DatasetPushResult::Applied(_))));

    let reversed = format!("usr_{}_feed_gps", Uuid::new_v4().simple());
    let batch = [
        location(&reversed, "first", "00", "a", "b"),
        location(&reversed, "second", "03", "a", "b"),
        location(&reversed, "first", "02", "b", "a"),
    ];
    let outcomes = store.push(workspace, &batch).await.unwrap();
    assert!(outcomes
        .iter()
        .all(|result| matches!(result, DatasetPushResult::Applied(_))));

    let ambiguous_source = format!("usr_{}_feed_gps", Uuid::new_v4().simple());
    let batch = [
        location(&ambiguous_source, "first", "00", "a", "b"),
        location(&ambiguous_source, "second", "03", "a", "b"),
        location(&ambiguous_source, "second", "04", "a", "b"),
    ];
    let outcomes = store.push(workspace, &batch).await.unwrap();
    assert!(outcomes
        .iter()
        .all(|result| matches!(result, DatasetPushResult::Applied(_))));
}

fn location(table: &str, source: &str, second: &str, from: &str, to: &str) -> DatasetMutation {
    let timestamp = format!("2026-12-09T03:00:{second}Z");
    let row = serde_json::json!({
        "created_at": timestamp,
        "user_id": "same_friend",
        "previous_location": from,
        "location": to,
        "time": 0
    })
    .to_string();
    let mut mutation = change(table, &timestamp, Some(&row), 0);
    mutation.source_id = Some(source.into());
    mutation
}

async fn assert_backup_streams(store: &DatasetStore, pool: &PgPool, workspace: &str, key: &str) {
    let count = store.list_backups(workspace).await.unwrap().len();
    let mut abandoned = store.begin_backup(workspace).await.unwrap();
    abandoned.write_chunk(b"old data").await.unwrap();
    assert_eq!(store.list_backups(workspace).await.unwrap().len(), count);
    drop(abandoned);

    let mut upload = store.begin_backup(workspace).await.unwrap();
    let first = vec![42; DATASET_BACKUP_CHUNK_BYTES];
    let second = b"bytes";
    upload.write_chunk(&first).await.unwrap();
    // The long upload transaction must not stall routine replication.
    tokio::time::timeout(
        Duration::from_secs(5),
        store.push(workspace, &[change("worlds", key, Some("{}"), 0)]),
    )
    .await
    .unwrap()
    .unwrap();
    upload.write_chunk(second).await.unwrap();
    assert_eq!(store.list_backups(workspace).await.unwrap().len(), count);
    let manifest = upload.finish().await.unwrap();
    assert_eq!(manifest.byte_len, (first.len() + second.len()) as u64);
    assert_eq!(manifest.sha256.len(), 64);
    assert_eq!(
        store.list_backups(workspace).await.unwrap().len(),
        count + 1
    );
    let mut download = store.open_backup(workspace, &manifest.id).await.unwrap();
    assert_eq!(download.summary(), &manifest);
    assert_eq!(download.next_chunk().await.unwrap(), Some(first));
    assert_eq!(download.next_chunk().await.unwrap(), Some(second.to_vec()));
    assert_eq!(download.next_chunk().await.unwrap(), None);

    // Deliberately damage the test archive; a receiver must not accept its final chunk.
    sqlx::query("UPDATE vrcx_sakura_dataset.backup_chunks SET data = $1 WHERE backup_id = $2 AND chunk_index = 1")
        .bind(&b"wrong"[..])
        .bind(&manifest.id)
        .execute(pool)
        .await
        .unwrap();
    let mut damaged = store.open_backup(workspace, &manifest.id).await.unwrap();
    assert!(damaged.next_chunk().await.unwrap().is_some());
    assert!(matches!(
        damaged.next_chunk().await,
        Err(StoreError::BackupDamaged)
    ));
}

fn change(table: &str, identity: &str, row: Option<&str>, base_revision: i64) -> DatasetMutation {
    DatasetMutation {
        operation_id: Uuid::new_v4().to_string(),
        source_id: None,
        base_revision,
        row: DatasetRow {
            key: DatasetKey {
                table: table.into(),
                identity: identity.into(),
            },
            row: row.map(ToOwned::to_owned),
        },
    }
}
