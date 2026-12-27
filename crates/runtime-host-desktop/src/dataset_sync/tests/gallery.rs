use super::*;
use vrcx_0_screenshot_archive::storage::digest;
use vrcx_0_sync_postgres::dataset::{
    collection::{connection_pool, connection_url},
    DatasetStore,
};

#[tokio::test]
#[ignore = "requires a mounted synthetic sakura_lab_* gallery and a SELECT-only reader"]
async fn independent_gallery_reader() {
    let options = connection_url(&std::env::var("VRCX_ARCHIVE_LAB_URL").unwrap()).unwrap();
    assert!(options
        .get_database()
        .is_some_and(|name| name.starts_with("sakura_lab_")));
    let pool = connection_pool(options);
    let writable:bool=sqlx::query_scalar("SELECT has_table_privilege(current_user,'vrcx_sakura_dataset.screenshot_objects','INSERT,UPDATE,DELETE')").fetch_one(&pool).await.unwrap();
    assert!(!writable);
    let store = DatasetStore::new(pool);
    let workspace = store.probe().await.unwrap().unwrap();
    let mount = PathBuf::from(std::env::var_os("VRCX_ARCHIVE_LAB_ROOT").unwrap());
    let marker = std::fs::read_to_string(mount.join(".sakura-screenshots-v1")).unwrap();
    let owner = marker.lines().nth(1).unwrap();
    let id = marker.lines().nth(2).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let (_, runtime) = new_profile(temp.path());
    let profile = runtime.db.ensure_profile_id().unwrap();
    let mut journal = Journal::open(&runtime.journal_path).unwrap();
    journal
        .bind(
            &workspace,
            &profile,
            "reader",
            DatasetUploads::default(),
            &Default::default(),
        )
        .unwrap();
    *runtime.remote.write().unwrap() = Some(Remote {
        backend: Arc::new(store),
        target: "reader".into(),
    });
    assert!(runtime
        .gallery_libraries("usr_other")
        .await
        .unwrap()
        .is_empty());
    let libs = runtime.gallery_libraries(owner).await.unwrap();
    assert_eq!(libs.len(), 1);
    assert!(!libs[0].mounted);
    let query = || GalleryRequest {
        workspace: workspace.clone(),
        library: id.to_owned(),
        world: None,
        avatar: None,
        player: None,
        before: None,
    };
    let list = runtime.gallery_page(owner, query()).await.unwrap();
    assert!(!list.is_empty());
    let first = &list[0];
    let image = || runtime.gallery_bytes(owner, &workspace, id, first.sha.clone(), false);
    assert!(image().await.is_err());
    assert!(runtime
        .set_gallery_mount(owner, &workspace, id, temp.path().into(), || true)
        .await
        .is_err());
    assert!(!temp.path().join(".sakura-screenshots-v1").exists());
    assert!(runtime
        .set_gallery_mount(owner, &workspace, id, mount.clone(), || false)
        .await
        .is_err());
    runtime
        .set_gallery_mount(owner, &workspace, id, mount.clone(), || true)
        .await
        .unwrap();
    assert!(runtime
        .screenshot_archive_status(owner)
        .unwrap()
        .root
        .is_none());
    for photo in &list {
        let thumb = runtime
            .gallery_bytes(owner, &workspace, id, photo.sha.clone(), true)
            .await
            .unwrap();
        assert_eq!(&thumb[8..12], b"WEBP");
        let bytes = runtime
            .gallery_bytes(owner, &workspace, id, photo.sha.clone(), false)
            .await
            .unwrap();
        assert_eq!(digest(bytes.as_slice()).unwrap(), photo.sha);
    }
    let mut page = query();
    page.before = Some((first.captured_ms.clone(), first.sha.clone()));
    assert!(runtime
        .gallery_page(owner, page)
        .await
        .unwrap()
        .iter()
        .all(|r| r.sha != first.sha));
    assert!(runtime
        .gallery_bytes(owner, &workspace, id, "../escape".into(), false)
        .await
        .is_err());
    assert!(runtime
        .gallery_bytes("usr_other", &workspace, id, first.sha.clone(), false)
        .await
        .is_err());
    journal.pause(true).unwrap();
    assert!(image().await.is_err());
    assert!(runtime.gallery_page(owner, query()).await.is_err());
    journal.pause(false).unwrap();
    journal
        .0
        .execute(
            "UPDATE screenshot_read_mount SET root=?1",
            [temp.path().to_str().unwrap()],
        )
        .unwrap();
    assert!(image().await.is_err());
    assert_eq!(
        runtime.gallery_page(owner, query()).await.unwrap().len(),
        list.len()
    );
    runtime
        .set_gallery_mount(owner, &workspace, id, mount, || true)
        .await
        .unwrap();
    assert!(image().await.is_ok());
}

// One loopback relay per test. Dropping its JoinSet closes every in-flight PG
// connection, including pooled ones, without changing the system network.
async fn relay(listener: tokio::net::TcpListener, target: std::net::SocketAddr) {
    let mut sessions = tokio::task::JoinSet::new();
    while let Ok((mut client, _)) = listener.accept().await {
        sessions.spawn(async move {
            if let Ok(mut server) = tokio::net::TcpStream::connect(target).await {
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            }
        });
    }
}

#[tokio::test]
#[ignore = "requires fresh sakura_lab_pair_* database and mounted synthetic gallery"]
async fn paired_gallery_recovery() {
    use tokio::net::TcpListener;
    use vrcx_0_application::media::ScreenshotFavorites;
    use vrcx_0_outbound_adapters::screenshots::{
        LocalScreenshotFavoriteStore, LocalScreenshotLibraryAdapter,
    };
    use vrcx_0_persistence::{
        screenshot_cache::MetadataCacheDb, screenshot_favorites::list_screenshot_favorites,
    };
    let mut url = url::Url::parse(&std::env::var("VRCX_ARCHIVE_PAIR_URL").unwrap()).unwrap();
    assert!(url.path().starts_with("/sakura_lab_pair_"));
    let ip: std::net::Ipv4Addr = url.host_str().unwrap().parse().unwrap();
    assert!(ip.is_private() || ip.is_loopback());
    let target = std::net::SocketAddr::from((ip, url.port().unwrap_or(5432)));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    url.set_host(Some("127.0.0.1")).unwrap();
    url.set_port(Some(addr.port())).unwrap();
    let relay_task = tokio::spawn(relay(listener, target));
    let root = PathBuf::from(std::env::var_os("VRCX_ARCHIVE_LAB_ROOT").unwrap());
    assert!(root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("Sakura-Test-"));
    let marker = std::fs::read_to_string(root.join(".sakura-screenshots-v1")).unwrap();
    let read_url = std::env::var("VRCX_ARCHIVE_LAB_URL").unwrap();
    let options = connection_url(&read_url).unwrap();
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("sakura_lab_")));
    assert_eq!(options.get_host(), ip.to_string());
    assert_eq!(options.get_port(), target.port());
    let store = DatasetStore::new(connection_pool(options.host("127.0.0.1").port(addr.port())));
    let lib = vrcx_0_sync_postgres::dataset::screenshots::Library {
        workspace: marker.lines().next().unwrap().into(),
        owner: marker.lines().nth(1).unwrap().into(),
        id: marker.lines().nth(2).unwrap().parse().unwrap(),
    };
    let photos = store
        .screenshot_page(&lib, Default::default(), 256)
        .await
        .unwrap();
    let photo = photos
        .iter()
        .find(|p| {
            p.format == "png"
                && photos
                    .iter()
                    .any(|q| q.size_bytes == p.size_bytes && q.sha256 != p.sha256)
        })
        .unwrap();
    let mount = vrcx_0_screenshot_archive::storage::Mount {
        root: vrcx_0_screenshot_archive::storage::directory(&root).unwrap(),
        lib,
    };
    let source = mount
        .read_verified(
            &photo.sha256,
            &photo.format,
            photo.size_bytes,
            &photo.thumbnail_sha256,
            false,
        )
        .unwrap();
    let expected = mount.paths(&photo.sha256, &photo.format).unwrap().0;
    secrets::init_secrets(Some([82; 32]), false);
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (db_a, first) = new_profile(a.path());
    let (db_b, second) = new_profile(b.path());
    assert!(list_screenshot_favorites(&db_a).unwrap().is_empty());
    assert!(list_screenshot_favorites(&db_b).unwrap().is_empty());
    assert!(
        DatasetStore::new(connection_pool(connection_url(url.as_str()).unwrap()))
            .probe()
            .await
            .unwrap()
            .is_none()
    );
    // Mirror just the synthetic catalog into the disposable empty sync database.
    let pair_pool = connection_pool(connection_url(url.as_str()).unwrap());
    let pair = DatasetStore::new(pair_pool.clone());
    let fresh = pair.initialize().await.unwrap();
    assert_eq!(sqlx::query("UPDATE vrcx_sakura_dataset.workspace SET workspace_id=$1 WHERE workspace_id=$2 AND current_revision=0").bind(&mount.lib.workspace).bind(fresh).execute(&pair_pool).await.unwrap().rows_affected(),1);
    for p in &photos {
        pair.register_screenshot(&mount.lib, p).await.unwrap();
    }
    pair_pool.close().await;
    enroll(&first, url.as_str()).await;
    settle(&first).await;
    enroll(&second, url.as_str()).await;
    settle(&second).await;
    let make = |db, dir: &Path, cache| {
        ScreenshotFavorites::new(
            Arc::new(LocalScreenshotFavoriteStore::new(db)),
            Arc::new(LocalScreenshotLibraryAdapter::new(
                cache,
                dir.join("thumbs"),
            )),
        )
    };
    let fav_a = make(
        db_a.clone(),
        a.path(),
        MetadataCacheDb::new(&a.path().join("cache.db")).unwrap(),
    );
    let cache = MetadataCacheDb::new(&b.path().join("cache.db")).unwrap();
    let fav_b = make(db_b.clone(), b.path(), cache.clone());
    let file = a.path().join("VRChat_device_A.png");
    std::fs::write(&file, source).unwrap();
    relay_task.abort();
    assert!(relay_task.await.unwrap_err().is_cancelled());
    // Keep the same port occupied but reject new connections immediately.
    let down = TcpListener::bind(addr).await.unwrap();
    let reject = tokio::spawn(async move {
        while let Ok((stream, _)) = down.accept().await {
            drop(stream)
        }
    });
    assert!(store
        .screenshot_page(&mount.lib, Default::default(), 256)
        .await
        .is_err());
    fav_a.set_favorite(file.to_str().unwrap(), true).unwrap();
    assert!(first.sync_now().await.unwrap().last_error.is_some());
    assert_eq!(list_screenshot_favorites(&db_a).unwrap().len(), 1);
    assert!(list_screenshot_favorites(&db_b).unwrap().is_empty());
    eprintln!("offline: sync failed, A retained one favorite, B empty");
    reject.abort();
    assert!(reject.await.unwrap_err().is_cancelled());
    let restored = tokio::spawn(relay(TcpListener::bind(addr).await.unwrap(), target));
    settle(&first).await;
    settle(&second).await;
    let refreshed = store
        .screenshot_page(&mount.lib, Default::default(), 256)
        .await
        .unwrap();
    assert!(photos
        .iter()
        .map(|p| &p.sha256)
        .eq(refreshed.iter().map(|p| &p.sha256)));
    eprintln!("gallery: interrupted pool recovered the same objects in order");
    let received = list_screenshot_favorites(&db_b).unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].sha256, photo.sha256);
    assert!(received[0].path.starts_with("vrcx-sync-missing:"));
    let owner = &mount.lib.owner;
    let workspace = &mount.lib.workspace;
    let id = mount.lib.id.to_string();
    let linked = || second.gallery_favorites(owner, fav_b.clone());
    assert!(linked().await.unwrap().is_empty());
    assert_eq!(fav_b.forget_missing(&[]).unwrap(), 0);
    second
        .set_gallery_mount(owner, workspace, &id, root.clone(), || true)
        .await
        .unwrap();
    assert!(second
        .gallery_favorites("usr_other", fav_b.clone())
        .await
        .unwrap()
        .is_empty());
    let resolved = linked().await.unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].0, received[0].path);
    let reference = &resolved[0].1.path;
    assert!(reference.starts_with("sakura-gallery:") && reference.contains(&photo.sha256));
    assert!(cache.library_file_states(root.to_str().unwrap()).is_empty());
    assert!(second
        .remove_gallery_favorite("usr_other", reference, &fav_b)
        .is_err());
    let journal = Journal::open(&second.journal_path).unwrap();
    journal.pause(true).unwrap();
    assert!(linked().await.unwrap().is_empty());
    assert!(second
        .remove_gallery_favorite(owner, reference, &fav_b)
        .is_err());
    journal.pause(false).unwrap();
    assert_eq!(linked().await.unwrap()[0].1.path, *reference);
    let original = second
        .gallery_bytes(owner, workspace, &id, photo.sha256.clone(), false)
        .await
        .unwrap();
    assert_eq!(digest(original.as_slice()).unwrap(), photo.sha256);
    eprintln!("automatic favorites: matched without external paths or file indexing, pause and owner isolation OK");
    settle(&second).await;
    settle(&first).await;
    settle(&second).await;
    assert_eq!(
        list_screenshot_favorites(&db_a).unwrap()[0].path,
        file.to_str().unwrap()
    );
    assert_eq!(list_screenshot_favorites(&db_b).unwrap().len(), 1);
    assert_eq!(
        list_screenshot_favorites(&db_b).unwrap()[0].path,
        received[0].path
    );
    eprintln!(
        "restored: B matched the NAS original by digest, repeat sync preserved independent paths"
    );
    restored.abort();
    assert!(restored.await.unwrap_err().is_cancelled());
    second
        .remove_gallery_favorite(owner, reference, &fav_b)
        .unwrap();
    assert!(second.sync_now().await.unwrap().last_error.is_some());
    assert!(list_screenshot_favorites(&db_b).unwrap().is_empty());
    assert_eq!(list_screenshot_favorites(&db_a).unwrap().len(), 1);
    drop(fav_b);
    drop(second);
    drop(db_b);
    let recovered = tokio::spawn(relay(TcpListener::bind(addr).await.unwrap(), target));
    let (reopened, second) = new_profile(b.path());
    assert!(second.has_connection());
    settle(&second).await;
    settle(&first).await;
    assert!(list_screenshot_favorites(&db_a).unwrap().is_empty());
    assert!(list_screenshot_favorites(&reopened).unwrap().is_empty());
    assert!(file.is_file() && expected.is_file());
    eprintln!("reverse: offline removal survived profile restart, both originals retained");
    recovered.abort();
}
