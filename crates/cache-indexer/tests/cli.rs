use std::{fs, process::Command};

#[test]
fn check_is_offline_read_only_and_publish_errors_do_not_expose_credentials() {
    let lab = tempfile::tempdir().unwrap();
    let root = lab.path().join("Cache-WindowsPlayer");
    fs::create_dir(&root).unwrap();
    let mut check = Command::new(env!("CARGO_BIN_EXE_vrcx-0-cache-indexer"));
    check
        .env_clear()
        .env("VRCX_CACHE_ROOT", &root)
        .arg("--check");
    assert!(!check.output().unwrap().status.success());
    for file in ["vrc-version", "__info"] {
        fs::write(root.join(file), "fixture").unwrap();
    }
    let result = check.output().unwrap();
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("0 entries"));
    let connection = lab.path().join("connection");
    fs::write(&connection, "invalid://test:do-not-print@127.0.0.1/db").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vrcx-0-cache-indexer"))
        .env_clear()
        .arg("--once")
        .env("VRCX_CACHE_ROOT", &root)
        .env("VRCX_CACHE_DATABASE_FILE", connection)
        .env("VRCX_CACHE_OWNER", "usr_test")
        .env("VRCX_CACHE_STORE", "studio")
        .output()
        .unwrap();
    assert!(!output.status.success());
    for text in [&output.stdout, &output.stderr] {
        let message = String::from_utf8_lossy(text);
        for secret in ["do-not-print", "usr_test", root.to_str().unwrap()] {
            assert!(!message.contains(secret));
        }
    }
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    for file in ["vrc-version", "__info"] {
        assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "fixture");
    }
}
