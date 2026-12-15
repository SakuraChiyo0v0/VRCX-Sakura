use sqlx::{postgres::PgConnectOptions, PgPool};
use std::{env, net::IpAddr, str::FromStr};
use uuid::Uuid;
use vrcx_0_asset_cache::{
    asset_version,
    catalog::WorldMapping,
    scan::{Entry, Inventory, PackageKind},
};
use vrcx_0_sync_postgres::{DatasetStore, StoreError};

#[tokio::test]
#[ignore = "needs VRCX_CACHE_TEST_URL for a dedicated local PostgreSQL test database"]
async fn two_clients_share_only_a_live_store_in_their_workspace_and_account() {
    let options = PgConnectOptions::from_str(&env::var("VRCX_CACHE_TEST_URL").unwrap()).unwrap();
    assert!(options
        .get_host()
        .parse::<IpAddr>()
        .is_ok_and(|h| h.is_loopback()));
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("vrcx_dataset_test_cache")));
    let pool = PgPool::connect_with(options.clone()).await.unwrap();
    let writer = DatasetStore::new(pool.clone());
    let reader = DatasetStore::new(PgPool::connect_with(options).await.unwrap());
    let ws = writer.initialize().await.unwrap();
    let owner = format!("usr_{}", Uuid::new_v4());
    let other = format!("usr_{}", Uuid::new_v4());
    let rev = writer.head(&ws).await.unwrap();
    assert!(reader
        .cache_stores(&ws, &owner)
        .await
        .unwrap()
        .stores
        .is_empty());
    let dir = "ABCDEF0123456789";
    let entry = Entry {
        directory: dir.to_string(),
        version: asset_version(22, 1),
        bytes: 1024,
        modified: 1795446179,
        touched: Some(1795446180),
        locked: false,
        complete: true,
        kind: PackageKind::World,
    };
    let inv = Inventory {
        entries: vec![entry],
        skipped: 0,
    };
    let link = WorldMapping {
        directory: dir.to_string(),
        version: asset_version(22, 2),
        name: "雪の町".into(),
        world_id: format!("wrld_{}", Uuid::new_v4()),
        checked_at: chrono::Utc::now().timestamp(),
    };
    assert!(writer
        .publish_cache(&ws, &owner, "../a", "Unsafe", &inv)
        .await
        .is_err());
    assert!(matches!(
        writer
            .publish_cache("changed", &owner, "a", "A", &inv)
            .await,
        Err(StoreError::EpochMismatch)
    ));
    let (a, b) = tokio::join!(
        writer.publish_cache(&ws, &owner, "a", "A", &inv),
        reader.publish_cache(&ws, &owner, "b", "B", &inv)
    );
    a.unwrap();
    b.unwrap();
    let stores = reader.cache_stores(&ws, &owner).await.unwrap();
    assert_eq!(stores.workspace, ws);
    assert_eq!(stores.stores.len(), 2);
    assert!(stores.stores.iter().all(|v| v.online));
    assert!(reader
        .cache_stores(&ws, &other)
        .await
        .unwrap()
        .stores
        .is_empty());
    assert!(reader.cache_snapshot(&ws, &other, "a").await.is_err());
    assert!(reader
        .cache_snapshot("elsewhere", &owner, "a")
        .await
        .is_err());
    let batch = std::slice::from_ref(&link);
    assert!(writer
        .remember_cache_worlds(&ws, &other, "a", batch)
        .await
        .is_err());
    reader
        .remember_cache_worlds(&ws, &owner, "a", batch)
        .await
        .unwrap();
    assert!(reader
        .cache_snapshot(&ws, &owner, "b")
        .await
        .unwrap()
        .mappings
        .is_empty());
    let snap = writer.cache_snapshot(&ws, &owner, "a").await.unwrap();
    assert_eq!(snap.mappings[0].name, "雪の町");
    assert_ne!(snap.mappings[0].version, snap.inventory.entries[0].version);
    let empty = Inventory {
        entries: vec![],
        skipped: 0,
    };
    writer
        .publish_cache(&ws, &owner, "a", "A", &empty)
        .await
        .unwrap();
    assert!(reader
        .cache_snapshot(&ws, &owner, "a")
        .await
        .unwrap()
        .mappings
        .is_empty());
    assert!(reader
        .remember_cache_worlds(&ws, &owner, "a", batch)
        .await
        .is_err());
    writer
        .publish_cache(&ws, &owner, "a", "A", &inv)
        .await
        .unwrap();
    let restored = reader.cache_snapshot(&ws, &owner, "a").await.unwrap();
    assert_eq!(restored.mappings[0].world_id, link.world_id);
    let mut invalid_inv = inv.clone();
    invalid_inv.entries[0].directory = "bad/path".into();
    assert!(writer
        .publish_cache(&ws, &owner, "a", "A", &invalid_inv)
        .await
        .is_err());
    for invalid in [
        WorldMapping {
            version: asset_version(22, 0),
            ..link.clone()
        },
        WorldMapping {
            world_id: "wrld_foo".into(),
            ..link.clone()
        },
        WorldMapping {
            checked_at: link.checked_at - 1,
            ..link.clone()
        },
        WorldMapping {
            world_id: format!("wrld_{}", Uuid::new_v4()),
            ..link.clone()
        },
        WorldMapping {
            directory: "ABCDEF0123456780".into(),
            ..link.clone()
        },
        WorldMapping {
            checked_at: link.checked_at + 1200,
            ..link.clone()
        },
    ] {
        assert!(writer
            .remember_cache_worlds(&ws, &owner, "a", &[invalid])
            .await
            .is_err());
    }
    sqlx::query("UPDATE vrcx_sakura_dataset.cache_stores SET observed_at=now()-interval '6 minutes' WHERE owner_id=$1 AND store_id='a'")
        .bind(&owner).execute(&pool).await.unwrap();
    let stale = reader.cache_snapshot(&ws, &owner, "a").await.unwrap();
    assert!(!stale.store.online);
    assert_eq!(stale.inventory.entries.len(), 1);
    assert!(reader
        .remember_cache_worlds(&ws, &owner, "a", batch)
        .await
        .is_err());
    writer
        .publish_cache(&ws, &owner, "a", "A", &inv)
        .await
        .unwrap();
    assert!(
        reader
            .cache_snapshot(&ws, &owner, "a")
            .await
            .unwrap()
            .store
            .online
    );
    assert_eq!(writer.head(&ws).await.unwrap(), rev);
    assert!(reader.pull(&ws, rev, 32).await.unwrap().is_empty());
}
