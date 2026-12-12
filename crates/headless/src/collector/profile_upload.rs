use std::io::{self, IsTerminal, Write};
use std::sync::Arc;
use vrcx_0_collector_sync::CollectorSync;
use vrcx_0_composition::RuntimeHostState;

use super::{health::SyncError, Settings};

const CONSENT: &str = "collectorProfileUploadApproved";
const STORAGE_ERROR: &str = "Cannot verify local profile upload consent.";

fn prompt(pending: u32) -> Result<(), &'static str> {
    const CANCEL: &str = "Profile history upload was not confirmed.";
    if !io::stdin().is_terminal() {
        return Err("Use an interactive terminal to review the pending profile history.");
    }
    println!("Pending profile changes for friends of this account: {pending}.");
    println!(
        "Scope: pronouns, profile picture, background, bio links, languages and avatar copying."
    );
    print!("To allow existing and future changes to be uploaded, type the count: ");
    io::stdout().flush().map_err(|_| CANCEL)?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|_| CANCEL)?;
    if line.trim() != pending.to_string() {
        return Err(CANCEL);
    }
    Ok(())
}

/// Opening a queue performs no network operations. Under the exclusive profile lock no
/// changes can arrive between reviewing the pending count and saving the permission.
pub(super) fn open(
    state: &RuntimeHostState,
    settings: &Settings,
    confirm: bool,
) -> Result<(CollectorSync, bool), &'static str> {
    open_with_confirmation(state, settings, confirm.then_some(prompt))
}

fn open_with_confirmation(
    state: &RuntimeHostState,
    settings: &Settings,
    confirmation: Option<impl FnOnce(u32) -> Result<(), &'static str>>,
) -> Result<(CollectorSync, bool), &'static str> {
    let config = state.desktop_assembly().config_store();
    let approved = config.get_bool(CONSENT, false).map_err(|_| STORAGE_ERROR)?;
    let open_queue = |enabled| {
        CollectorSync::new(
            Arc::clone(state.database()),
            &settings.dir,
            &settings.owner,
            &settings.database_url,
            enabled,
        )
        .map_err(|error| SyncError::from(&error).hint())
    };
    if !settings.upload_profiles {
        if approved {
            config.set_bool(CONSENT, false).map_err(|_| STORAGE_ERROR)?;
        }
        if confirmation.is_some() {
            return Err("Enable VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY before confirming.");
        }
        return Ok((open_queue(false)?, false));
    }
    if approved && confirmation.is_none() {
        return Ok((open_queue(true)?, true));
    }
    let queue = open_queue(false)?;
    let count = queue.report().profile_pending;
    if let Some(confirm) = confirmation {
        confirm(count)?;
    } else if count > 0 {
        eprintln!("Profile upload is disabled. Stop the service and run --collector --confirm-profile-history to review pending changes.");
        return Ok((queue, false));
    }
    drop(queue);
    config.set_bool(CONSENT, true).map_err(|_| STORAGE_ERROR)?;
    Ok((open_queue(true)?, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_composition::{RuntimeHostOptions, RuntimeHostProfile};

    #[tokio::test]
    async fn resuming_upload_requires_review_of_suspended_history() {
        crate::init_tls_crypto_provider();
        let dir = std::env::temp_dir().join(format!(
            "collector-consent-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        std::fs::create_dir(&dir).unwrap();
        let mut settings = Settings {
            dir: dir.canonicalize().unwrap(),
            owner: "usr_test".into(),
            key: [48; 32],
            database_url: "postgresql://127.0.0.1:1/test".into(),
            refresh_profiles: false,
            upload_profiles: false,
        };
        let state = RuntimeHostState::new_collector(
            RuntimeHostOptions {
                realtime_origin: "http://localhost:9000".into(),
                launched_from_autostart: false,
                app_data_dir: settings.app_data(),
                app_version: "0.0.0-test".into(),
                profile: RuntimeHostProfile::HeadlessData,
                database_maintenance_cache_dir: None,
                task_executor: None,
            },
            settings.owner.clone(),
            settings.key,
            false,
        )
        .unwrap();
        assert!(!open(&state, &settings, false).unwrap().1);
        rusqlite::Connection::open(state.database().db_path()).unwrap().execute(
            "INSERT INTO dataset_sync_collect_queue(generation,op,table_name,payload,profile) VALUES (0,'test','test','{}',1)",
            []
        ).unwrap();
        settings.upload_profiles = true;
        assert!(!open(&state, &settings, false).unwrap().1);
        assert!(open_with_confirmation(&state, &settings, Some(|_| Err("cancelled"))).is_err());
        assert!(!open(&state, &settings, false).unwrap().1);
        assert!(
            open_with_confirmation(
                &state,
                &settings,
                Some(|count| {
                    assert_eq!(count, 1);
                    Ok(())
                })
            )
            .unwrap()
            .1
        );
        assert!(open(&state, &settings, false).unwrap().1);
        settings.upload_profiles = false;
        assert!(!open(&state, &settings, false).unwrap().1);
        settings.upload_profiles = true;
        assert!(!open(&state, &settings, false).unwrap().1);
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
