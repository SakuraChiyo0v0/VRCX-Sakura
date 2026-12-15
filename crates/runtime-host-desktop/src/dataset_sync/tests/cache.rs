use super::*;
use vrcx_0_sync_postgres::{
    dataset::{
        cache::Inventory,
        collection::{connection_pool, connection_url},
    },
    DatasetStore,
};

#[tokio::test]
#[ignore = "requires a fresh local vrcx_dataset_desktop_test_cache database"]
async fn two_desktops_share_versions_with_a_nas_and_reject_stale_scope() {
    let url = std::env::var("VRCX_CACHE_TEST_URL").unwrap();
    let options = connection_url(&url).unwrap();
    assert_eq!(options.get_host(), "127.0.0.1");
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("vrcx_dataset_desktop_test_cache")));
    let nas = DatasetStore::new(connection_pool(options));
    assert!(nas.probe().await.unwrap().is_none());
    secrets::init_secrets(Some([82; 32]), false);
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (_, left) = new_profile(a.path());
    let (_, right) = new_profile(b.path());
    let owner = "usr_test";
    assert!(left.cache_stores(owner).await.is_err());
    enroll(&left, &url).await;
    enroll(&right, &url).await;
    settle(&left).await;
    settle(&right).await;
    let listing = left.cache_stores(owner).await.unwrap();
    let workspace = listing.workspace;
    assert!(listing.stores.is_empty());
    let rev = nas.head(&workspace).await.unwrap();
    let inventory: Inventory = serde_json::from_value(serde_json::json!({
        "entries": [{
            "directory": "B0AB5102509D4590",
            "version": "a355046b000000000000000013000000",
            "modified": 1795446179,
            "bytes": 2400,
            "kind": "world",
            "locked": false,
            "complete": true,
            "touched": 1795446180
        }],
        "skipped": 0
    }))
    .unwrap();
    nas.publish_cache(&workspace, owner, "home", "Home", &inventory)
        .await
        .unwrap();
    let stores = right.cache_stores(owner).await.unwrap();
    assert_eq!(stores.stores[0].id, "home");
    assert_eq!(stores.workspace, workspace);
    let links = [WorldMapping {
        directory: "B0AB5102509D4590".into(),
        version: "502a206b000000000000000013000000".into(),
        name: "Moonlit Bay".into(),
        world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
        checked_at: chrono::Utc::now().timestamp(),
    }];
    assert!(left
        .remember_cache_worlds(&workspace, owner, "home", &links, || false)
        .await
        .is_err());
    assert!(right
        .cache_snapshot(&workspace, owner, "home")
        .await
        .unwrap()
        .mappings
        .is_empty());
    left.remember_cache_worlds(&workspace, owner, "home", &links, || true)
        .await
        .unwrap();
    let view = right
        .cache_snapshot(&workspace, owner, "home")
        .await
        .unwrap();
    assert_eq!(view.mappings[0].name, "Moonlit Bay");
    assert_ne!(view.mappings[0].version, view.inventory.entries[0].version);
    assert!(right.cache_snapshot("other", owner, "home").await.is_err());
    assert!(right
        .cache_snapshot(&workspace, "usr_other", "home")
        .await
        .is_err());
    right.pause(true).await.unwrap();
    assert!(right.cache_stores(owner).await.is_err());
    assert!(right
        .remember_cache_worlds(&workspace, owner, "home", &links, || true)
        .await
        .is_err());
    right.pause(false).await.unwrap();
    assert_eq!(right.cache_stores(owner).await.unwrap().stores.len(), 1);
    assert_eq!(nas.head(&workspace).await.unwrap(), rev);
}
