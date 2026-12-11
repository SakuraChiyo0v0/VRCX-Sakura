use serde::{Deserialize, Serialize};
use specta::Type;
use vrcx_0_application::profile::ProfileRestoreValidationOutcome;
use vrcx_0_outbound_adapters::dataset_replica::DATABASE_FILE_NAME;
use vrcx_0_sync_protocol::dataset::DatasetBackupSummary;

use super::{DatasetError, DatasetSyncRuntime, Result};

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetBackup {
    pub id: String,
    pub created_at: String,
    pub byte_len: String,
}

impl From<DatasetBackupSummary> for DatasetBackup {
    fn from(value: DatasetBackupSummary) -> Self {
        Self {
            id: value.id,
            created_at: value.created_at,
            byte_len: value.byte_len.to_string(),
        }
    }
}

impl DatasetSyncRuntime {
    pub async fn create_backup(&self) -> Result<DatasetBackup> {
        let _operation = self.operation.lock().await;
        let (journal, binding, remote) = self.active()?;
        self.check_profile(&binding).await?;
        let allow_profile_history = journal.profile_history_upload_enabled(&binding.workspace)?;
        // Build a real SQLite snapshot in an isolated directory, which is
        // removed on success, on network failure, or on cancellation.
        let staging = self.stage_directory()?;
        let sqlite = staging.path().join(DATABASE_FILE_NAME);
        let archive = staging.path().join("cloud.vrcx0backup");
        let app_version = self.app_version.clone();
        let archive_path = archive.clone();
        let staging = self
            .local(move |db| {
                db.create_portable_backup(
                    &sqlite,
                    &archive_path,
                    app_version,
                    chrono::Utc::now().to_rfc3339(),
                    allow_profile_history,
                )?;
                Ok(staging)
            })
            .await?;

        let mut file = tokio::fs::File::open(archive)
            .await
            .map_err(|_| DatasetError::Local)?;
        let summary = remote.backend.upload(&binding.workspace, &mut file).await?;
        drop(file);
        drop(staging);
        Ok(summary.into())
    }

    pub async fn backups(&self) -> Result<Vec<DatasetBackup>> {
        let _operation = self.operation.lock().await;
        let (_, binding, remote) = self.active()?;
        Ok(remote
            .backend
            .list_backups(&binding.workspace)
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub async fn stage_backup(&self, id: String) -> Result<ProfileRestoreValidationOutcome> {
        let _operation = self.operation.lock().await;
        let (_, binding, remote) = self.active()?;
        let staging = self.stage_directory()?;
        let archive = staging.path().join("cloud.vrcx0backup");
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&archive)
            .await
            .map_err(|_| DatasetError::Local)?;
        remote
            .backend
            .download(&binding.workspace, &id, &mut file)
            .await?;
        file.sync_all().await.map_err(|_| DatasetError::Local)?;
        drop(file);
        let backup = self.profile_backup.clone();
        tokio::task::spawn_blocking(move || {
            let _staging = staging;
            Ok(backup.validate_restore(&archive))
        })
        .await
        .map_err(|_| DatasetError::Local)?
    }

    fn stage_directory(&self) -> Result<tempfile::TempDir> {
        tempfile::Builder::new()
            .prefix(".dataset-backup-")
            .tempdir_in(&self.app_data)
            .map_err(|_| DatasetError::Local)
    }
}
