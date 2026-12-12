use std::path::{Path, PathBuf};
use vrcx_0_application::auth::AuthenticatedRuntimeSession;
use vrcx_0_composition::{RuntimeHostOptions, RuntimeHostProfile, RuntimeHostState};
use vrcx_0_persistence::{config, cookies, secrets};
use vrcx_0_platform::app_paths::{AppDataDirResolution, AppDataDirSource};

fn options(path: &Path) -> RuntimeHostOptions {
    RuntimeHostOptions {
        realtime_origin: "http://localhost:9000".into(),
        launched_from_autostart: false,
        app_data_dir: AppDataDirResolution {
            current_dir: path.to_owned(),
            default_dir: path.to_owned(),
            persisted_dir: None,
            cli_dir: Some(path.to_owned()),
            source: AppDataDirSource::Cli,
        },
        app_version: "0.0.0-test".into(),
        profile: RuntimeHostProfile::HeadlessData,
        database_maintenance_cache_dir: None,
        task_executor: None,
    }
}

// Every launch gets the same single-process credential lifecycle as the binary.
#[test]
fn collector_profile_survives_restarts_and_rejects_different_keys_or_accounts() {
    if let Some(path) = std::env::var_os("VRCX_TEST_COLLECTOR_CHILD_DIR") {
        let path = PathBuf::from(path);
        let mode = std::env::var("VRCX_TEST_COLLECTOR_CASE").unwrap();
        let owner = if mode == "other" {
            "usr_other"
        } else {
            "usr_test"
        };
        let key = if mode == "wrong_key" {
            [41; 32]
        } else {
            [42; 32]
        };
        let result =
            RuntimeHostState::new_collector(options(&path), owner.into(), key, mode == "create");
        if matches!(mode.as_str(), "wrong_key" | "other") {
            assert!(result.is_err());
            return;
        }
        let state = result.unwrap();
        assert!(secrets::is_encrypting_writes());
        assert!(secrets::requires_encryption());
        state.collector_storage_probe().unwrap();
        let db = state.database();
        assert_eq!(
            config::get_bool(db, "profileBioScanEnabled", false).unwrap(),
            mode == "create"
        );
        let wrong = AuthenticatedRuntimeSession::from_user(
            serde_json::json!({"id":"usr_other"}),
            String::new(),
            String::new(),
        );
        assert!(state.start_authenticated_runtime_session(wrong).is_err());
        assert!(state.authenticated_session_projection().session.is_none());
        if mode == "create" {
            cookies::save_default_cookies(db, "test-only-collector-cookie").unwrap();
        }
        // An unverified login (including the first leg of 2FA) must not replace an
        // already verified cookie jar, even if the HTTP client tries to flush.
        state.web_client().clear_cookies();
        state.web_client().save_cookies();
        assert_eq!(
            cookies::get_default_cookies(db).unwrap().as_deref(),
            Some("test-only-collector-cookie")
        );
        drop(state);
        assert!(RuntimeHostState::new(options(&path)).is_err());
        return;
    }

    let path = std::env::temp_dir().join(format!(
        "vrcx-collector-test-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    for mode in ["create", "wrong_key", "other", "restore"] {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("VRCX_TEST_COLLECTOR_CHILD_DIR", &path)
            .env("VRCX_TEST_COLLECTOR_CASE", mode)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{mode}: {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for entry in std::fs::read_dir(&path).unwrap() {
        let file = entry.unwrap().path();
        if file.is_file() {
            let contents = std::fs::read(file).unwrap();
            let needle = b"test-only-collector-cookie";
            assert!(!contents
                .windows(needle.len())
                .any(|window| window == needle));
        }
    }
    std::fs::remove_dir_all(path).unwrap();
}
