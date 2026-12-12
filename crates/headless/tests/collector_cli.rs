use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const OWNER: &str = "usr_collector-cli-test";
const TOKEN: &str = "collector-dummy-credential";

fn command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vrcx-0-headless"));
    cmd.arg("--collector")
        .env("VRCX_COLLECTOR_DATA_DIR", root.join("data"))
        .env("VRCX_COLLECTOR_OWNER", OWNER)
        .env(
            "VRCX_COLLECTOR_DATABASE_URL_FILE",
            root.join("postgres-url"),
        )
        .env("VRCX_COLLECTOR_KEY_FILE", root.join("key"))
        .env_remove("VRCX_COLLECTOR_REFRESH_PROFILES")
        .env_remove("VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn check_redacted(output: &Output) {
    for bytes in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(bytes);
        for forbidden in [OWNER, TOKEN, "postgresql://", &"af".repeat(32)] {
            assert!(!text.contains(forbidden));
        }
    }
}

// The absent session must never reach a network request, a credential prompt or a restart loop.
#[test]
fn no_session_waits_and_bad_configs_fail_closed() {
    let path = std::env::temp_dir().join(format!(
        "collector-cli-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&path).unwrap();
    fs::write(
        path.join("postgres-url"),
        format!("postgresql://127.0.0.1:1/collector_test?password={TOKEN}"),
    )
    .unwrap();
    assert!(!command(&path).arg("--health").status().unwrap().success());
    let missing = command(&path).output().unwrap();
    check_redacted(&missing);
    assert!(!missing.status.success());
    assert!(!path.join("data/collector.identity").exists());
    fs::write(path.join("key"), "af".repeat(32)).unwrap();
    let noninteractive = command(&path).arg("--login").output().unwrap();
    check_redacted(&noninteractive);
    assert!(!noninteractive.status.success());
    assert!(String::from_utf8_lossy(&noninteractive.stderr).contains("interactive terminal"));
    let mut child = command(&path).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
            break None;
        }
        if let Ok(text) = fs::read_to_string(path.join("data/collector-health.json")) {
            if text.contains("login_required") {
                break Some(command(&path).arg("--health").output().unwrap());
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = child.kill();
    let service = child.wait_with_output().unwrap();
    check_redacted(&service);
    let status = status.unwrap_or_else(|| {
        panic!(
            "no login_required state: {}",
            String::from_utf8_lossy(&service.stderr)
        )
    });
    check_redacted(&status);
    assert!(!status.status.success());
    let json: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(json["healthy"], false);
    assert_eq!(json["stale"], false);
    assert_eq!(json["status"]["login"], "login_required");
    assert_eq!(json["status"]["active"], false);
    assert_eq!(json["status"]["profilePending"], 0);
    assert_eq!(json["status"]["profileUpload"], false);
    assert!(!service.status.success());

    for mut invocation in [
        {
            let mut cmd = command(&path);
            cmd.env("VRCX_COLLECTOR_OWNER", "usr_other");
            cmd
        },
        {
            let mut cmd = command(&path);
            cmd.env("VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY", "yes");
            cmd
        },
    ] {
        let failure = invocation.output().unwrap();
        check_redacted(&failure);
        assert!(!failure.status.success());
    }
    fs::remove_dir_all(path).unwrap();
}
