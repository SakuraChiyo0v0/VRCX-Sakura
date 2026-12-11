mod cloud_backup;
mod connection;
mod dedup;
mod exchange;
mod journal;
mod merge;
#[cfg(test)]
mod tests;
mod transport;

pub use cloud_backup::DatasetBackup;
pub use connection::{
    DatabaseConnectionInput, DatabaseEngine, DatabaseParameters, DatabaseTlsMode, SyncError,
};
pub use dedup::{DatasetDedupPreview, DatasetDedupResult};

use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use serde::{Deserialize, Serialize};
use specta::Type;
use vrcx_0_contracts::memos::MemoSaveResult;
use vrcx_0_outbound_adapters::dataset_replica::{
    open_connection_parameters, seal_connection_parameters, ApplyReport, DatasetReplicaError,
    DatasetReplicaResult, DatasetSnapshot, LocalDatasetReplica,
};
use vrcx_0_sync_protocol::dataset::{DatasetKey, DatasetRow};

use vrcx_0_application::profile::ProfileBackupRuntime;

use journal::{Binding, Journal, LocalRows};
use transport::Remote;

type Result<T> = std::result::Result<T, DatasetError>;

#[derive(Debug, thiserror::Error)]
pub enum DatasetError {
    #[error("无法处理本机同步记录，请检查磁盘和数据库状态")]
    Journal,
    #[error("无法处理本机数据库记录，请检查数据目录或备份文件")]
    Local,
    #[error("{0}")]
    Context(String),
    #[error("备注在打开编辑器后已变更，请查看最新版本，当前草稿已保留")]
    MemoEditConflict,
    #[error(transparent)]
    Remote(#[from] SyncError),
}

impl From<rusqlite::Error> for DatasetError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Journal
    }
}

impl From<DatasetReplicaError> for DatasetError {
    fn from(error: DatasetReplicaError) -> Self {
        if matches!(error, DatasetReplicaError::MemoEditConflict) {
            Self::MemoEditConflict
        } else {
            Self::Local
        }
    }
}

impl From<vrcx_0_sync_postgres::StoreError> for DatasetError {
    fn from(value: vrcx_0_sync_postgres::StoreError) -> Self {
        Self::Remote(value.into())
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DatasetPhase {
    Unconfigured,
    Ready,
    Paused,
    Error,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetStatus {
    pub target: Option<String>,
    pub phase: DatasetPhase,
    pub pending: u32,
    pub conflicts: u32,
    pub synced_records: u32,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
    pub applied_local: u32,
    pub profile_history_upload_enabled: bool,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetPreview {
    pub target: String,
    pub preview_token: String,
    pub local_records: u32,
    pub configured_remote: bool,
}

#[derive(Clone, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetConflict {
    pub dataset: String,
    pub key: String,
    pub local_preview: Option<String>,
    pub remote_preview: Option<String>,
    pub revision: String,
}

#[derive(Clone, Copy, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DatasetResolution {
    Local,
    Remote,
}

#[derive(Clone)]
struct Preview {
    token: String,
    remote: Remote,
    workspace: Option<String>,
    encrypted: String,
    confirmed: bool,
}

pub struct DatasetSyncRuntime {
    db: LocalDatasetReplica,
    profile_backup: ProfileBackupRuntime,
    app_version: String,
    app_data: PathBuf,
    journal_path: PathBuf,
    operation: tokio::sync::Mutex<()>,
    remote: RwLock<Option<Remote>>,
    preview: Mutex<Option<Preview>>,
    dedup_preview: Mutex<Option<dedup::DedupPreviewState>>,
    last_error: Mutex<Option<String>>,
}

impl DatasetSyncRuntime {
    pub(crate) fn new(
        db: LocalDatasetReplica,
        profile_backup: ProfileBackupRuntime,
        app_data: &Path,
        app_version: String,
    ) -> Self {
        let journal_path = app_data.join("dataset-sync-state.sqlite3");
        Self {
            db,
            profile_backup,
            app_version,
            app_data: app_data.to_owned(),
            journal_path,
            operation: tokio::sync::Mutex::new(()),
            remote: RwLock::new(None),
            preview: Mutex::new(None),
            dedup_preview: Mutex::new(None),
            last_error: Mutex::new(None),
        }
    }

    pub fn save_user_memo_checked(
        &self,
        key: String,
        memo: String,
        expected_time: Option<&str>,
        expected_memo: Option<&str>,
    ) -> Result<MemoSaveResult> {
        Ok(self
            .db
            .save_user_memo_checked(key, memo, expected_time, expected_memo)?)
    }

    pub fn save_avatar_memo_checked(
        &self,
        key: String,
        memo: String,
        expected_memo: &str,
    ) -> Result<MemoSaveResult> {
        Ok(self.db.save_avatar_memo_checked(key, memo, expected_memo)?)
    }

    pub fn save_world_memo_checked(
        &self,
        key: String,
        memo: String,
        expected_memo: &str,
    ) -> Result<MemoSaveResult> {
        Ok(self.db.save_world_memo_checked(key, memo, expected_memo)?)
    }

    pub fn has_connection(&self) -> bool {
        if self
            .remote
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            return true;
        }
        self.journal_path.is_file()
            && self
                .binding()
                .is_ok_and(|binding| binding.is_some_and(|value| !value.connection.is_empty()))
    }

    fn binding(&self) -> Result<Option<Binding>> {
        if !self.journal_path.exists() {
            return Ok(None);
        }
        Journal::open(&self.journal_path)?.binding()
    }

    fn status_view(&self, applied_local: u32) -> Result<DatasetStatus> {
        let Some(binding) = self.binding()? else {
            return Ok(DatasetStatus {
                target: None,
                phase: DatasetPhase::Unconfigured,
                pending: 0,
                conflicts: 0,
                synced_records: 0,
                last_success_at: None,
                last_error: None,
                applied_local,
                profile_history_upload_enabled: false,
            });
        };
        let journal = Journal::open(&self.journal_path)?;
        let (pending, conflicts) = journal.counts()?;
        let (synced_records, last_success_at) = journal.completed_status()?;
        let connected = !binding.connection.is_empty();
        let mut last_error = self
            .last_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let target = if connected {
            match self.remote(&binding) {
                Ok(remote) => Some(remote.target),
                Err(error) => {
                    last_error = Some(error.to_string());
                    None
                }
            }
        } else {
            None
        };
        let phase = if !connected {
            DatasetPhase::Unconfigured
        } else if last_error.is_some() {
            DatasetPhase::Error
        } else if binding.paused {
            DatasetPhase::Paused
        } else {
            DatasetPhase::Ready
        };
        Ok(DatasetStatus {
            target,
            phase,
            pending,
            conflicts,
            synced_records,
            last_success_at,
            last_error,
            applied_local,
            profile_history_upload_enabled: connected
                && journal.profile_history_upload_enabled(&binding.workspace)?,
        })
    }

    pub async fn status(&self) -> Result<DatasetStatus> {
        self.status_view(0)
    }

    pub async fn connect(&self, input: DatabaseConnectionInput) -> Result<DatasetPreview> {
        let _operation = self.operation.lock().await;
        *self.preview.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let remote = Remote::new(&input)?;
        let workspace = remote.backend.probe().await?;
        let snapshot = self.scan().await?;
        let sealed = serde_json::to_string(&input).map_err(|_| DatasetError::Journal)?;
        let encrypted = seal_connection_parameters(&sealed)
            .ok_or_else(|| DatasetError::Context("当前设备无法加密保存数据库连接参数".into()))?;
        let token = uuid::Uuid::new_v4().to_string();
        let preview = DatasetPreview {
            target: remote.target.clone(),
            preview_token: token.clone(),
            local_records: snapshot
                .rows
                .len()
                .try_into()
                .map_err(|_| DatasetError::Local)?,
            configured_remote: workspace.is_some(),
        };
        *self.preview.lock().unwrap_or_else(|e| e.into_inner()) = Some(Preview {
            token,
            remote,
            workspace,
            encrypted,
            confirmed: false,
        });
        Ok(preview)
    }

    pub async fn confirm_connect(&self, preview_token: String) -> Result<DatasetStatus> {
        let _operation = self.operation.lock().await;
        let preview = self
            .preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|preview| preview.token == preview_token)
            .cloned()
            .ok_or_else(|| DatasetError::Context("连接预览已经失效，请重新测试连接".into()))?;
        if preview.confirmed {
            return self.status_view(0);
        }
        let Preview {
            remote,
            workspace,
            encrypted,
            ..
        } = preview;
        let latest = remote.backend.probe().await?;
        if workspace != latest {
            return Err(DatasetError::Context(
                "预览后数据库已变更，请重新测试连接".into(),
            ));
        }
        let mut journal = Journal::open(&self.journal_path)?;
        if let Some(current) = journal.binding()? {
            if workspace.as_deref() != Some(current.workspace.as_str()) && journal.counts()?.1 > 0 {
                return Err(DatasetError::Context(
                    "请先处理旧同步空间中保留的冲突".into(),
                ));
            }
        }
        let profile_id = self.local(LocalDatasetReplica::ensure_profile_id).await?;
        let workspace = match workspace {
            Some(workspace) => workspace,
            None => {
                let workspace = remote.backend.initialize().await?;
                if let Some(preview) = self
                    .preview
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                {
                    preview.workspace = Some(workspace.clone());
                }
                workspace
            }
        };
        journal.bind(&workspace, &profile_id, &encrypted)?;
        *self.remote.write().unwrap_or_else(|e| e.into_inner()) = Some(remote);
        if let Some(preview) = self
            .preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            preview.confirmed = true;
        }
        self.clear_error();
        self.status_view(0)
    }

    pub async fn pause(&self, paused: bool) -> Result<DatasetStatus> {
        let _operation = self.operation.lock().await;
        if self.binding()?.is_some() {
            Journal::open(&self.journal_path)?.pause(paused)?;
        }
        self.clear_error();
        self.status_view(0)
    }

    pub async fn enable_profile_history_upload(&self) -> Result<DatasetStatus> {
        let _operation = self.operation.lock().await;
        let (journal, binding, _) = self.active()?;
        self.check_profile(&binding).await?;
        journal.enable_profile_history_upload(&binding.workspace)?;
        self.status_view(0)
    }

    pub async fn disconnect(&self) -> Result<DatasetStatus> {
        let _operation = self.operation.lock().await;
        if self.binding()?.is_some() {
            Journal::open(&self.journal_path)?.disconnect()?;
        }
        *self.remote.write().unwrap_or_else(|e| e.into_inner()) = None;
        *self.preview.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.clear_error();
        self.status_view(0)
    }

    fn clear_error(&self) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn remote(&self, binding: &Binding) -> Result<Remote> {
        if let Some(remote) = self
            .remote
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(remote);
        }
        let parameters = open_connection_parameters(&binding.connection)
            .ok_or_else(|| DatasetError::Context("无法读取本机数据库连接，请重新配置".into()))?;
        let input = serde_json::from_str(&parameters).map_err(|_| DatasetError::Journal)?;
        let remote = Remote::new(&input)?;
        *self.remote.write().unwrap_or_else(|e| e.into_inner()) = Some(remote.clone());
        Ok(remote)
    }

    async fn local<T: Send + 'static>(
        &self,
        action: impl FnOnce(&LocalDatasetReplica) -> DatasetReplicaResult<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.db.clone();
        Ok(tokio::task::spawn_blocking(move || action(&db))
            .await
            .map_err(|_| DatasetError::Local)??)
    }

    async fn scan(&self) -> Result<DatasetSnapshot> {
        let snapshot = self.local(LocalDatasetReplica::scan).await?;
        if !snapshot.unrecognized_tables.is_empty() {
            return Err(DatasetError::Context(format!(
                "当前版本无法同步以下数据表，请升级后重试：{}",
                snapshot.unrecognized_tables.join("、"),
            )));
        }
        Ok(snapshot)
    }

    async fn collect_rows(&self) -> Result<LocalRows> {
        Ok(self
            .scan()
            .await?
            .rows
            .into_iter()
            .filter_map(|row| row.row.map(|data| (row.key, data)))
            .collect())
    }

    async fn apply(&self, before: Vec<DatasetRow>, after: Vec<DatasetRow>) -> Result<ApplyReport> {
        self.local(move |db| db.apply(&before, &after)).await
    }

    fn active(&self) -> Result<(Journal, Binding, Remote)> {
        if !self.journal_path.exists() {
            return Err(DatasetError::Context("请先连接 PostgreSQL".into()));
        }
        let journal = Journal::open(&self.journal_path)?;
        let binding = journal
            .binding()?
            .filter(|binding| !binding.connection.is_empty())
            .ok_or_else(|| DatasetError::Context("请先连接 PostgreSQL".into()))?;
        let remote = self.remote(&binding)?;
        Ok((journal, binding, remote))
    }
}

fn local_row(local: &LocalRows, key: &DatasetKey) -> DatasetRow {
    DatasetRow {
        key: key.clone(),
        row: local.get(key).cloned(),
    }
}
