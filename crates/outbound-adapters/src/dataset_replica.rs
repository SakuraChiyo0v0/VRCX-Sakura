use std::path::Path;
use std::sync::Arc;

use vrcx_0_contracts::memos::MemoSaveResult;
pub use vrcx_0_persistence::dataset::standby::StandbyReport;
use vrcx_0_persistence::profile_backup::{
    create_backup_archive, read_profile_database_version, ProfileBackupKind,
    ProfileBackupManifestMetadata,
};
use vrcx_0_persistence::DatabaseService;
use vrcx_0_persistence::{dataset, memos, secrets};
use vrcx_0_sync_protocol::dataset::{collection::StandbyScope, DatasetMutation, DatasetRow};

pub use vrcx_0_persistence::dataset::{
    dependency_rank, portable_config_key, ApplyReport, DatasetAccountPreview, DatasetSnapshot,
    DatasetUploads,
};
pub use vrcx_0_persistence::profile_backup::DATABASE_FILE_NAME;
pub use vrcx_0_persistence::{Error as DatasetReplicaError, Result as DatasetReplicaResult};

#[derive(Clone)]
pub struct LocalDatasetReplica(Arc<DatabaseService>);

impl LocalDatasetReplica {
    pub fn new(db: Arc<DatabaseService>) -> Self {
        Self(db)
    }

    pub fn set_managed(&self, owner: &str, managed: bool) -> DatasetReplicaResult<()> {
        vrcx_0_persistence::collection_mode::set_managed(&self.0, owner, managed)
    }

    pub fn is_managed(&self, owner: &str) -> DatasetReplicaResult<bool> {
        vrcx_0_persistence::collection_mode::is_managed(&self.0, owner)
    }

    pub fn activate_standby(
        &self,
        scope: &StandbyScope,
        heartbeat: i64,
        gap: Option<&str>,
    ) -> DatasetReplicaResult<()> {
        dataset::standby::activate(&self.0, scope, heartbeat, gap)
    }

    pub fn interrupt_standby(
        &self,
        workspace: &str,
        profile: &str,
        owner: Option<&str>,
    ) -> DatasetReplicaResult<()> {
        dataset::standby::interrupt(&self.0, workspace, profile, owner)
    }

    pub fn checkpoint_standby(
        &self,
        scope: &StandbyScope,
        heartbeat: i64,
        gap: Option<&str>,
        released: bool,
        continuous_since: Option<i64>,
    ) -> DatasetReplicaResult<bool> {
        dataset::standby::checkpoint(&self.0, scope, heartbeat, gap, released, continuous_since)
    }

    pub fn standby_batch(
        &self,
        scope: &StandbyScope,
    ) -> DatasetReplicaResult<Vec<DatasetMutation>> {
        dataset::standby::batch(&self.0, scope)
    }

    pub fn standby_batch_after(
        &self,
        scope: &StandbyScope,
        after: Option<&str>,
    ) -> DatasetReplicaResult<Vec<DatasetMutation>> {
        dataset::standby::batch_after(&self.0, scope, after)
    }

    pub fn acknowledge_standby(
        &self,
        scope: &StandbyScope,
        receipts: &[(String, bool)],
    ) -> DatasetReplicaResult<()> {
        dataset::standby::acknowledge(&self.0, scope, receipts)
    }

    pub fn standby_report(&self, scope: &StandbyScope) -> DatasetReplicaResult<StandbyReport> {
        dataset::standby::report(&self.0, scope)
    }

    pub fn scan(&self) -> DatasetReplicaResult<DatasetSnapshot> {
        dataset::scan(&self.0)
    }

    pub fn lookup_conflicts(
        &self,
        remote: &[DatasetRow],
    ) -> DatasetReplicaResult<
        std::collections::BTreeMap<vrcx_0_sync_protocol::dataset::DatasetKey, String>,
    > {
        dataset::lookup_conflicts(&self.0, remote)
    }

    pub fn profile_id(&self) -> DatasetReplicaResult<Option<String>> {
        dataset::profile_id(&self.0)
    }

    pub fn ensure_profile_id(&self) -> DatasetReplicaResult<String> {
        dataset::ensure_profile_id(&self.0)
    }

    pub fn apply(
        &self,
        expected: &[DatasetRow],
        desired: &[DatasetRow],
    ) -> DatasetReplicaResult<ApplyReport> {
        dataset::apply(&self.0, expected, desired)
    }

    pub fn apply_merge(
        &self,
        operation: &str,
        expected: &[DatasetRow],
        desired: &[DatasetRow],
    ) -> DatasetReplicaResult<ApplyReport> {
        dataset::apply_merge(&self.0, operation, expected, desired)
    }

    pub fn save_user_memo_checked(
        &self,
        key: String,
        memo: String,
        expected_time: Option<&str>,
        expected_memo: Option<&str>,
    ) -> DatasetReplicaResult<MemoSaveResult> {
        memos::memo_save_user_checked(&self.0, key, memo, expected_time, expected_memo)
    }

    pub fn save_avatar_memo_checked(
        &self,
        key: String,
        memo: String,
        expected_memo: &str,
    ) -> DatasetReplicaResult<MemoSaveResult> {
        memos::memo_save_avatar_checked(&self.0, key, memo, expected_memo)
    }

    pub fn save_world_memo_checked(
        &self,
        key: String,
        memo: String,
        expected_memo: &str,
    ) -> DatasetReplicaResult<MemoSaveResult> {
        memos::memo_save_world_checked(&self.0, key, memo, expected_memo)
    }

    pub fn create_portable_backup(
        &self,
        sqlite: &Path,
        archive: &Path,
        app_version: String,
        created_at: String,
        uploads: DatasetUploads,
    ) -> DatasetReplicaResult<()> {
        self.0.vacuum_into(sqlite)?;
        dataset::sanitize_backup_snapshot(sqlite, uploads)?;
        let db_version = read_profile_database_version(sqlite)?;
        create_backup_archive(
            sqlite,
            archive,
            ProfileBackupManifestMetadata {
                app_version,
                db_version,
                created_at,
                platform: std::env::consts::OS.into(),
                kind: ProfileBackupKind::Manual,
            },
        )?;
        Ok(())
    }
}

pub fn seal_connection_parameters(parameters: &str) -> Option<String> {
    secrets::seal_machine_secret(parameters)
}

pub fn open_connection_parameters(sealed: &str) -> Option<String> {
    secrets::is_sealed_secret(sealed)
        .then(|| secrets::open_secret(sealed))
        .flatten()
}
