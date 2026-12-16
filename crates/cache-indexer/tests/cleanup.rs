use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{sleep, timeout};
use vrcx_0_asset_cache::{
    asset_version,
    catalog::WorldMapping,
    cleanup::{CacheCleanupItem, CacheCleanupStatus},
};
use vrcx_0_sync_postgres::{
    dataset::collection::{connection_pool, connection_url},
    DatasetStore,
};

const DIR: &str = "B0AB5102509D4590";
const SOLE_DIR: &str = "F0AB5102509D4590";
const OWNER: &str = "usr_test";
const STORE: &str = "home";
const WAIT: Duration = Duration::from_secs(15);

fn scene(root: &Path, directory: &str, variant: i32) -> PathBuf {
    let folder = root.join(directory).join(asset_version(19, variant));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("__info"), "-1\n1797255817\n1\n__data\n").unwrap();
    let mut data = [0; 192];
    data[..8].copy_from_slice(b"UnityFS\0");
    data[8..12].copy_from_slice(&8_u32.to_be_bytes());
    data[14..22].copy_from_slice(&192_u64.to_be_bytes());
    for off in [22, 26] {
        data[off..off + 4].copy_from_slice(&128_u32.to_be_bytes());
    }
    data[68..72].copy_from_slice(&1_u32.to_be_bytes());
    data[92..108].copy_from_slice(b"BuildPlayer-test");
    fs::write(folder.join("__data"), data).unwrap();
    folder
}

struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
#[ignore = "needs a fresh local vrcx_dataset_test_cache database, never a real cache"]
async fn only_the_opt_in_process_removes_confirmed_unlocked_versions_and_republishes() {
    let url = env::var("VRCX_CACHE_TEST_URL").unwrap();
    let options = connection_url(&url).unwrap();
    assert_eq!(options.get_host(), "127.0.0.1");
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("vrcx_dataset_test_cache")));
    let pool = connection_pool(options.clone());
    let left = DatasetStore::new(pool.clone());
    let right = DatasetStore::new(connection_pool(options));
    assert!(left.probe().await.unwrap().is_none());
    let ws = left.initialize().await.unwrap();
    let rev = left.head(&ws).await.unwrap();
    let lab = tempfile::tempdir().unwrap();
    let root = lab.path().join("Cache-WindowsPlayer");
    let old = scene(&root, DIR, 1);
    let busy = scene(&root, DIR, 2);
    let keep = scene(&root, DIR, 3);
    let sole = scene(&root, SOLE_DIR, 1);
    for marker in ["vrc-version", "__info"] {
        fs::write(root.join(marker), "").unwrap();
    }
    let connection = lab.path().join("connection");
    fs::write(&connection, url).unwrap();
    let start = |mode: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vrcx-0-cache-indexer"));
        command.env_clear();
        // Winsock reads its service providers from the Windows installation.
        #[cfg(windows)]
        command.env("SystemRoot", env::var_os("SystemRoot").unwrap());
        Worker(
            command
                .arg(mode)
                .env("VRCX_CACHE_ROOT", &root)
                .env("VRCX_CACHE_DATABASE_FILE", &connection)
                .env("VRCX_CACHE_OWNER", OWNER)
                .env("VRCX_CACHE_STORE", STORE)
                .spawn()
                .unwrap(),
        )
    };
    let read_only = start("--watch");
    timeout(WAIT, async {
        while left
            .cache_stores(&ws, OWNER)
            .await
            .unwrap()
            .stores
            .is_empty()
        {
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    let first = left.cache_snapshot(&ws, OWNER, STORE).await.unwrap();
    assert!(first.cleanup_token.is_none());
    assert_eq!(first.inventory.entries.len(), 4);
    sqlx::raw_sql(include_str!(
        "../../sync-postgres/src/dataset/cache_cleanup.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let current = WorldMapping {
        name: "Test scene".into(),
        world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
        directory: DIR.into(),
        version: asset_version(19, 3),
        checked_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    };
    let updated = WorldMapping {
        world_id: "wrld_00000000-0000-4000-8000-000000000002".into(),
        directory: SOLE_DIR.into(),
        version: asset_version(20, 1),
        name: "Only old version".into(),
        checked_at: current.checked_at,
    };
    left.remember_cache_worlds(&ws, OWNER, STORE, &[current.clone(), updated.clone()])
        .await
        .unwrap();
    assert!(right
        .cache_snapshot(&ws, OWNER, STORE)
        .await
        .unwrap()
        .cleanup_token
        .is_none());
    assert!(old.join("__data").exists());
    drop(read_only);
    let _worker = start("--watch-cleanup");
    let token = timeout(WAIT, async {
        loop {
            if let Some(id) = right
                .cache_snapshot(&ws, OWNER, STORE)
                .await
                .unwrap()
                .cleanup_token
            {
                break id;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    let mut single = [CacheCleanupItem {
        entry: first
            .inventory
            .entries
            .iter()
            .find(|e| e.directory == SOLE_DIR)
            .unwrap()
            .clone(),
        current: updated,
        allow_missing_current: false,
    }];
    let items: Vec<_> = first
        .inventory
        .entries
        .into_iter()
        .filter(|e| e.directory == DIR && e.version != current.version)
        .map(|entry| CacheCleanupItem {
            entry,
            current: current.clone(),
            allow_missing_current: false,
        })
        .collect();
    fs::write(busy.join("__lock"), "").unwrap();
    let submit = async |items: &[CacheCleanupItem]| {
        let ticket = right
            .request_cache_cleanup(&ws, OWNER, STORE, &token, items)
            .await
            .unwrap();
        timeout(WAIT, async {
            loop {
                if let Some(reply) = right
                    .cache_cleanup_receipt(&ws, OWNER, STORE, &ticket)
                    .await
                    .unwrap()
                {
                    break reply;
                }
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap()
    };
    assert_eq!(
        submit(&items).await,
        [CacheCleanupStatus::Removed, CacheCleanupStatus::Locked]
    );
    assert!(!old.exists());
    assert!(busy.join("__lock").exists() && busy.join("__data").exists());
    assert!(keep.join("__data").exists());
    assert!(right
        .request_cache_cleanup(&ws, OWNER, STORE, &token, &single)
        .await
        .is_err());
    assert!(sole.join("__data").is_file());
    single[0].allow_missing_current = true;
    assert_eq!(submit(&single).await, [CacheCleanupStatus::Removed]);
    assert!(!sole.exists() && keep.join("__data").is_file());
    for client in [&left, &right] {
        let view = client.cache_snapshot(&ws, OWNER, STORE).await.unwrap();
        assert_eq!(view.inventory.entries.len(), 2);
        assert_eq!(view.mappings.len(), 1);
        assert_eq!(view.mappings[0].directory, DIR);
        assert!(view.inventory.entries[0].locked);
        assert_eq!(view.inventory.entries[1].version, current.version);
        assert_eq!(client.head(&ws).await.unwrap(), rev);
    }
}
