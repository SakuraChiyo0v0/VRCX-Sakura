//! Explicit NAS mode. The ordinary headless command keeps its existing data directory and login.
mod config;
mod health;
mod profile_upload;

use std::io::IsTerminal;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::time::Instant;
use vrcx_0_application_core::{
    BackendRuntimeAuthStatus, BackendRuntimeTelemetry, BackendRuntimeTelemetryKind,
    RuntimeEventPayload, RuntimeEventSink, RuntimeVrchatAuthFailurePayload,
};
use vrcx_0_collector_sync::{CollectorReport, CollectorSync};
use vrcx_0_composition::{Error, RuntimeHostOptions, RuntimeHostProfile, RuntimeHostState};

use super::{product_app_version, shutdown_runtime, StdinLoginPrompt, TokioRuntimeTaskExecutor};
use config::Settings;
use health::{Health, LoginState, SyncError};

const HEARTBEAT: Duration = Duration::from_secs(30);

pub(super) async fn run(args: &[String]) -> ExitCode {
    match run_inner(args).await {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run_inner(args: &[String]) -> Result<ExitCode, &'static str> {
    let login = args.iter().any(|s| s == "--login" || s == "-l");
    let check = args.iter().any(|s| s == "--health");
    let confirm = args.iter().any(|s| s == "--confirm-profile-history");
    if args.len() > 2
        || args.iter().any(|s| {
            !matches!(
                s.as_str(),
                "--collector" | "--login" | "-l" | "--health" | "--confirm-profile-history"
            )
        })
    {
        return Err(
            "Usage: vrcx-0-headless --collector [--login | --health | --confirm-profile-history]",
        );
    }
    let dir = config::directory()?;
    if check {
        return Ok(health::check(&dir));
    }
    if login && !std::io::stdin().is_terminal() {
        return Err("Collector login requires an interactive terminal.");
    }

    let settings = Settings::load(dir)?;
    let state = RuntimeHostState::new_collector(
        RuntimeHostOptions {
            realtime_origin: "http://localhost:9000".into(),
            launched_from_autostart: false,
            app_data_dir: settings.app_data(),
            app_version: product_app_version(),
            profile: RuntimeHostProfile::HeadlessData,
            database_maintenance_cache_dir: None,
            task_executor: Some(Arc::new(TokioRuntimeTaskExecutor)),
        },
        settings.owner.clone(),
        settings.key,
        settings.refresh_profiles,
    ).map_err(|_| {
        "Cannot open collector profile. Check directory permissions, instance lock, account and key."
    })?;
    let (mut sync, upload) = profile_upload::open(&state, &settings, confirm)?;
    if confirm {
        println!("Profile history upload confirmed. Start the collector.");
        return Ok(ExitCode::SUCCESS);
    }
    let mut health = Health::restore(&settings.dir);
    health.profile_upload = upload;
    health.progress(sync.report());
    health.local_writable = state.collector_storage_probe().is_ok();
    health.publish(&settings.dir);

    if login {
        // No background retries or long-running service in the interactive command.
        let result = state
            .start_headless_backend_runtime(Some(Arc::new(StdinLoginPrompt)))
            .await;
        shutdown_runtime(&state, "interactive-collector-login");
        health.login = if result.is_ok() {
            LoginState::Stopped
        } else {
            LoginState::LoginRequired
        };
        health.publish(&settings.dir);
        result.map_err(|_| {
            "Login failed. Check the expected account, credentials and verification code."
        })?;
        println!("Session saved. Start the collector without --login.");
        return Ok(ExitCode::SUCCESS);
    }

    let observer = ConnectionObserver::default();
    state.set_event_sink(observer.clone());
    tokio::select! {
        _ = stop_signal() => (),
        _ = serve(&state, &settings, &mut sync, &mut health, observer) => (),
    }
    shutdown_runtime(&state, "collector-stop");
    health.login = LoginState::Stopped;
    health.realtime_connected = false;
    health.update_gap();
    health.publish(&settings.dir);
    Ok(ExitCode::SUCCESS)
}

#[derive(Default, Clone)]
struct ConnectionObserver {
    interrupted: Arc<AtomicBool>,
    expired: Arc<AtomicBool>,
}

impl RuntimeEventSink for ConnectionObserver {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        // Do not echo the full event body. It can contain private account information.
        if event == RuntimeVrchatAuthFailurePayload::EVENT_NAME {
            if serde_json::from_value::<RuntimeVrchatAuthFailurePayload>(payload).is_ok_and(
                |failure| {
                    failure.status_code == 401
                        || (failure.status_code == 403
                            && failure.path == "runtime/realtime-auth-probe")
                },
            ) {
                self.expired.store(true, Ordering::Release);
            }
            return;
        }
        if event == BackendRuntimeTelemetry::EVENT_NAME
            && serde_json::from_value::<BackendRuntimeTelemetry>(payload).is_ok_and(|event| {
                event.kind == BackendRuntimeTelemetryKind::WsStatus
                    && event.snapshot.ws_status.as_str() != "connected"
            })
        {
            self.interrupted.store(true, Ordering::Release);
        }
    }
}

async fn wait_for_login(settings: &Settings, health: &mut Health) {
    health.login = LoginState::LoginRequired;
    health.realtime_connected = false;
    health.update_gap();
    eprintln!(
        "Collector requires interactive sign-in. Stop the service and run --collector --login."
    );
    loop {
        health.publish(&settings.dir);
        tokio::time::sleep(HEARTBEAT).await;
    }
}

impl Health {
    fn progress(&mut self, report: CollectorReport) {
        self.active = report.active;
        self.pending = report.pending;
        self.profile_pending = report.profile_pending;
        self.last_upload_at = report.last_upload_at.and_then(|time| time.parse().ok());
    }
}

fn retry_delay(previous: Duration) -> Duration {
    (previous * 2).min(Duration::from_secs(300))
}

async fn serve(
    state: &RuntimeHostState,
    settings: &Settings,
    sync: &mut CollectorSync,
    health: &mut Health,
    observer: ConnectionObserver,
) {
    if state.web_client().auth_cookie_value().is_none() {
        return wait_for_login(settings, health).await;
    }
    let mut retry = HEARTBEAT;
    loop {
        match state.start_headless_backend_runtime(None).await {
            Ok(snapshot) if snapshot.auth_user_id == settings.owner => break,
            Err(Error::Application(_)) => {
                // Transient transport failures do not warrant a password challenge.
                state.stop_backend_runtime("collector-auth-unavailable");
                health.update_gap();
                health.publish(&settings.dir);
                tokio::time::sleep(retry).await;
                retry = retry_delay(retry);
            }
            _ => return wait_for_login(settings, health).await,
        }
    }
    health.login = LoginState::Authenticated;
    let mut next_sync = Instant::now();
    let mut next_probe = Instant::now();
    retry = HEARTBEAT;
    let mut failures = 0;
    let mut was_connected = false;
    loop {
        let snapshot = state.snapshot_backend_runtime();
        if observer.expired.load(Ordering::Acquire)
            || snapshot.auth_status != BackendRuntimeAuthStatus::Authenticated
            || snapshot.auth_user_id != settings.owner
            || snapshot.ws_status.as_str() == "authFailure"
        {
            state.stop_backend_runtime("collector-login-required");
            return wait_for_login(settings, health).await;
        }
        health.realtime_connected = snapshot.ws_status.as_str() == "connected";
        if health.realtime_connected != was_connected {
            next_sync = Instant::now();
        }
        let dropped = observer.interrupted.swap(false, Ordering::AcqRel);
        if health.active && was_connected && dropped {
            health.begin_gap();
        }
        was_connected = health.realtime_connected;
        let writes = state
            .desktop_assembly()
            .sync()
            .snapshot()
            .domains
            .into_iter()
            .find(|domain| domain.domain == "realtimeFriends")
            .map_or(0, |domain| domain.failure_count);
        // Exercise the SQLite writer, including its WAL. A free disk-space check alone
        // misses read-only mounts and quota errors.
        let was_writable = health.local_writable;
        if writes != failures {
            health.local_writable = false;
        } else if !health.local_writable || Instant::now() >= next_probe {
            health.local_writable = state.collector_storage_probe().is_ok();
            next_probe = Instant::now() + HEARTBEAT;
        }
        if was_writable != health.local_writable {
            next_sync = Instant::now();
            if health.active && health.realtime_connected && health.local_writable {
                // Reconcile the current roster after a failed local write, just as after
                // a transport interruption. Intermediate unseen events remain a gap.
                let _ = tokio::time::timeout(HEARTBEAT, state.refresh_social_baseline_now()).await;
            }
        }
        failures = writes;
        health.update_gap();
        if Instant::now() >= next_sync {
            let ready = health.realtime_connected && health.local_writable;
            let was_active = health.active;
            let report = match sync.tick(ready, health.gap()).await {
                Ok(report) => {
                    health.database_connected = true;
                    health.sync_error = None;
                    health.last_sync_at = Some(Utc::now());
                    retry = HEARTBEAT;
                    report
                }
                Err(error) => {
                    let problem = SyncError::from(&error);
                    if health.sync_error != Some(problem) {
                        eprintln!(
                            "{} Local data retained. Retrying automatically.",
                            problem.hint()
                        );
                    }
                    health.record_sync_failure(problem);
                    retry = retry_delay(retry);
                    sync.report()
                }
            };
            next_sync = Instant::now() + retry;
            health.progress(report);
            health.update_gap();
            if health.active != was_active {
                println!("Collector active: {}", health.active);
            }
        } else if !health.database_connected {
            // A prolonged database outage should not hide growth in the local queue.
            health.progress(sync.report());
        }
        health.publish(&settings.dir);
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

#[cfg(unix)]
async fn stop_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut terminate = signal(SignalKind::terminate()).expect("install SIGTERM handler");
    tokio::select! {
        _ = terminate.recv() => (),
        _ = tokio::signal::ctrl_c() => (),
    }
}

#[cfg(not(unix))]
async fn stop_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authentication_rejection_is_latched_until_manual_login() {
        let signal = ConnectionObserver::default();
        let mut failure = serde_json::json!({
            "ownerUserId":"usr_test", "endpoint":"", "path":"runtime/realtime-auth-probe",
            "reason":"test failure","statusCode":429,"authScopeGeneration":1
        });
        signal.emit(RuntimeVrchatAuthFailurePayload::EVENT_NAME, failure.clone());
        assert!(!signal.expired.load(Ordering::Acquire));
        failure["statusCode"] = 403.into();
        failure["path"] = "runtime/social-baseline/favorites".into();
        signal.emit(RuntimeVrchatAuthFailurePayload::EVENT_NAME, failure.clone());
        assert!(!signal.expired.load(Ordering::Acquire));
        failure["path"] = "runtime/realtime-auth-probe".into();
        failure["statusCode"] = 401.into();
        signal.emit(RuntimeVrchatAuthFailurePayload::EVENT_NAME, failure);
        assert!(signal.expired.load(Ordering::Acquire));
    }

    #[test]
    fn retries_are_bounded() {
        assert_eq!(retry_delay(HEARTBEAT), Duration::from_secs(60));
        assert_eq!(
            retry_delay(Duration::from_secs(240)),
            Duration::from_secs(300)
        );
    }
}
