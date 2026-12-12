use std::io;
use std::path::Path;
use std::process::ExitCode;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use vrcx_0_collector_sync::CollectorError;

const STATUS: &str = "collector-health.json";

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum LoginState {
    #[default]
    Starting,
    Authenticated,
    LoginRequired,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SyncError {
    IdentityMismatch,
    AssignmentConflict,
    LocalStorage,
    Database,
}

impl From<&CollectorError> for SyncError {
    fn from(error: &CollectorError) -> Self {
        match error {
            CollectorError::Identity => Self::IdentityMismatch,
            CollectorError::Conflict => Self::AssignmentConflict,
            CollectorError::Journal(_) | CollectorError::Local(_) => Self::LocalStorage,
            CollectorError::Database(_) => Self::Database,
        }
    }
}

impl SyncError {
    pub fn hint(self) -> &'static str {
        match self {
            Self::IdentityMismatch => {
                "Collector identity mismatch. Verify account, profile, workspace and database revision."
            }
            Self::AssignmentConflict => {
                "Collector conflict. Check for a competing instance, incomplete handoff or pending records."
            }
            Self::LocalStorage => {
                "Cannot read or write local history. Check storage and permissions."
            }
            Self::Database => {
                "PostgreSQL unavailable. Check connection settings, TLS and permissions."
            }
        }
    }
}

// Fields are deliberately allowlisted. No raw event, exception text, account or URL is logged.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Health {
    pub login: LoginState,
    pub realtime_connected: bool,
    pub local_writable: bool,
    pub database_connected: bool,
    pub sync_error: Option<SyncError>,
    pub active: bool,
    pub pending: u32,
    #[serde(default)]
    pub profile_upload: bool,
    pub profile_pending: u32,
    pub last_upload_at: Option<DateTime<Utc>>,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub checked_at: Option<DateTime<Utc>>,
    pub gap_start: Option<DateTime<Utc>>,
    pub gap_end: Option<DateTime<Utc>>,
}

impl Health {
    pub fn restore(dir: &Path) -> Self {
        let mut health = read(dir).unwrap_or_default();
        if health.active {
            // Include abrupt container exits in the possible gap.
            health.begin_gap();
        }
        health.login = LoginState::Starting;
        health.realtime_connected = false;
        health.database_connected = false;
        health.sync_error = None;
        health
    }

    pub fn begin_gap(&mut self) {
        if self.gap_start.is_none() || self.gap_end.is_some() {
            self.gap_start = Some(self.checked_at.unwrap_or_else(Utc::now));
            self.gap_end = None;
        }
    }

    pub fn record_sync_failure(&mut self, problem: SyncError) {
        if self.active
            && matches!(
                problem,
                SyncError::IdentityMismatch | SyncError::AssignmentConflict
            )
        {
            // A verified mismatch suspends writes. Remember the interval before the
            // returned queue report changes active to false.
            self.begin_gap();
        }
        self.sync_error = Some(problem);
        self.database_connected = false;
    }

    pub fn update_gap(&mut self) {
        if self.active && (!self.realtime_connected || !self.local_writable) {
            self.begin_gap();
        } else if self.gap_start.is_some()
            && self.gap_end.is_none()
            && (self.active || self.database_connected)
            && !matches!(
                self.sync_error,
                Some(SyncError::IdentityMismatch | SyncError::AssignmentConflict)
            )
            && self.realtime_connected
            && self.local_writable
        {
            self.gap_end = Some(Utc::now());
        }
    }

    pub fn gap(&self) -> Option<String> {
        let start = self.gap_start?;
        let end = self
            .gap_end
            .map(|time| time.to_rfc3339())
            .unwrap_or_else(|| "open".into());
        Some(format!("{} / {end}", start.to_rfc3339()))
    }

    pub fn publish(&mut self, dir: &Path) {
        self.checked_at = Some(Utc::now());
        if self.write(dir).is_err() {
            if self.local_writable {
                eprintln!("Collector health file cannot be updated. Check the persistent volume.");
            }
            self.local_writable = false;
            if self.active {
                self.begin_gap();
            }
        }
    }

    fn write(&self, dir: &Path) -> io::Result<()> {
        let tmp = dir.join("collector-health.tmp");
        let mut file = std::fs::File::create(&tmp)?;
        serde_json::to_writer(&mut file, self)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(tmp, dir.join(STATUS))
    }

    fn fresh(&self, now: DateTime<Utc>) -> bool {
        self.checked_at
            .is_some_and(|checked| (0..=90).contains(&(now - checked).num_seconds()))
    }

    fn healthy(&self, now: DateTime<Utc>) -> bool {
        self.login == LoginState::Authenticated
            && self.local_writable
            && self.realtime_connected
            && self.database_connected
            && self.sync_error.is_none()
            && self.fresh(now)
    }
}

fn read(dir: &Path) -> Option<Health> {
    let data = std::fs::read(dir.join(STATUS)).ok()?;
    serde_json::from_slice(&data).ok()
}

pub(super) fn check(dir: &Path) -> ExitCode {
    let Some(health) = read(dir) else {
        eprintln!("Collector health unavailable.");
        return ExitCode::FAILURE;
    };
    let now = Utc::now();
    let ok = health.healthy(now);
    println!(
        "{}",
        serde_json::json!({"healthy":ok,"stale":!health.fresh(now),"status":health})
    );
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_assignment_failures_have_distinct_static_diagnostics() {
        let mut health = Health::default();
        for (error, code) in [
            (CollectorError::Identity, "identity_mismatch"),
            (CollectorError::Conflict, "assignment_conflict"),
            (
                CollectorError::Journal(rusqlite::Error::InvalidParameterName(
                    "secret-value".into(),
                )),
                "local_storage",
            ),
        ] {
            let kind = SyncError::from(&error);
            health.sync_error = Some(kind);
            let data = serde_json::to_value(&health).unwrap();
            assert_eq!(data["syncError"], code);
            assert!(!data.to_string().contains("secret-value"));
            assert!(!kind.hint().contains("secret-value"));
        }
    }

    #[test]
    fn quiet_connection_is_healthy_and_stale_heartbeat_is_not() {
        let now = Utc::now();
        let health = Health {
            login: LoginState::Authenticated,
            realtime_connected: true,
            local_writable: true,
            database_connected: true,
            checked_at: Some(now),
            ..Health::default()
        };
        assert!(health.healthy(now));
        assert!(!health.healthy(now + chrono::Duration::seconds(91)));
    }

    #[test]
    fn a_suspended_assignment_leaves_a_gap_until_revalidated() {
        let mut status = Health {
            active: true,
            realtime_connected: true,
            local_writable: true,
            ..Health::default()
        };
        status.record_sync_failure(SyncError::IdentityMismatch);
        status.active = false;
        status.update_gap();
        assert!(status.gap().unwrap().contains("open"));
        status.record_sync_failure(SyncError::Database);
        status.update_gap();
        assert!(status.gap_end.is_none());
        status.active = true;
        status.sync_error = None;
        status.database_connected = true;
        status.update_gap();
        assert!(status.gap_end.is_some());
    }

    #[test]
    fn database_only_outage_does_not_create_a_collection_gap() {
        let mut status = Health {
            active: true,
            realtime_connected: true,
            local_writable: true,
            database_connected: false,
            ..Health::default()
        };
        status.update_gap();
        assert!(status.gap().is_none());
        status.realtime_connected = false;
        status.update_gap();
        let start = status.gap_start;
        assert!(status.gap().unwrap().contains("open"));
        status.update_gap();
        assert_eq!(status.gap_start, start);
        status.realtime_connected = true;
        status.update_gap();
        assert!(status.gap_end.is_some());
    }
}
