use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::ConnectOptions;
use vrcx_0_sync_postgres::StoreError;

#[derive(Clone, Copy, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseEngine {
    Postgresql,
}

#[derive(Clone, Copy, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseTlsMode {
    Automatic,
    Disabled,
    Required,
    VerifyFull,
}

#[derive(Deserialize, Serialize, specta::Type)]
#[serde(
    tag = "mode",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum DatabaseParameters {
    Fields {
        host: String,
        port: Option<u16>,
        database: String,
        username: String,
        password: String,
        tls_mode: DatabaseTlsMode,
    },
    ConnectionString {
        value: String,
    },
}

#[derive(Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseConnectionInput {
    pub engine: DatabaseEngine,
    pub parameters: DatabaseParameters,
}

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("数据库暂时不可用，改动保存在本机")]
    Offline,
    #[error("云端版本或同步历史已变更，请重新连接并确认合并")]
    HistoryChanged,
    #[error("云端同步容量已满，待同步的改动保存在本机")]
    Capacity,
    #[error("{0}")]
    Message(String),
}

impl SyncError {
    fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}

pub(crate) fn dataset_connection_options(
    input: &DatabaseConnectionInput,
) -> Result<(PgConnectOptions, String), SyncError> {
    match input.engine {
        DatabaseEngine::Postgresql => {
            let options = postgres_options(&input.parameters)?;
            let target = target_label(&options);
            Ok((options, target))
        }
    }
}

fn postgres_options(input: &DatabaseParameters) -> Result<PgConnectOptions, SyncError> {
    let (mut options, explicit_tls) = match input {
        DatabaseParameters::Fields {
            host,
            port,
            database,
            username,
            password,
            tls_mode,
        } => {
            let host = host.trim();
            let host = host
                .strip_prefix('[')
                .and_then(|host| host.strip_suffix(']'))
                .unwrap_or(host);
            if host.is_empty()
                || host.chars().any(char::is_whitespace)
                || host.contains('/')
                || host.contains('@')
                || port == &Some(0)
                || database.trim().is_empty()
                || username.trim().is_empty()
            {
                return Err(SyncError::message(
                    "请填写有效的主机、端口、数据库名和用户名",
                ));
            }
            let mut options = PgConnectOptions::new_without_pgpass()
                .host(host)
                .port(port.unwrap_or(5432))
                .database(database.trim())
                .username(username.trim());
            if !password.is_empty() {
                options = options.password(password);
            }
            let mode = match tls_mode {
                DatabaseTlsMode::Automatic => None,
                DatabaseTlsMode::Disabled => Some(PgSslMode::Disable),
                DatabaseTlsMode::Required => Some(PgSslMode::Require),
                DatabaseTlsMode::VerifyFull => Some(PgSslMode::VerifyFull),
            };
            if let Some(mode) = mode {
                options = options.ssl_mode(mode);
            }
            (options, mode.is_some())
        }
        DatabaseParameters::ConnectionString { value } => {
            let value = value.trim();
            let url = url::Url::parse(value)
                .map_err(|_| SyncError::message("请输入有效的 PostgreSQL 连接串"))?;
            if !matches!(url.scheme(), "postgresql" | "postgres") {
                return Err(SyncError::message(
                    "PostgreSQL 连接串须以 postgresql:// 或 postgres:// 开头",
                ));
            }
            let explicit = url
                .query_pairs()
                .any(|(key, _)| matches!(key.as_ref(), "sslmode" | "ssl-mode"));
            let options = value
                .parse()
                .map_err(|_| SyncError::message("PostgreSQL 连接串格式或参数无效"))?;
            (options, explicit)
        }
    };
    let host = options.get_host();
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
        || options.get_socket().is_some();
    if !explicit_tls && !loopback {
        options = options.ssl_mode(PgSslMode::VerifyFull);
    }
    Ok(options.disable_statement_logging())
}

fn target_label(options: &PgConnectOptions) -> String {
    let host = options.get_host();
    let host = if host.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let database = options.get_database().unwrap_or(options.get_username());
    format!("{}:{}/{}", host, options.get_port(), database)
}

impl From<StoreError> for SyncError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::EpochMismatch | StoreError::CursorAhead => Self::HistoryChanged,
            StoreError::SnapshotTooLarge => Self::Capacity,
            StoreError::BackupMissing => Self::message("云端备份不存在"),
            StoreError::BackupDamaged => Self::message("云端备份完整性校验失败"),
            StoreError::OperationReuse => Self::message("同步操作编号已被另一条改动使用"),
            StoreError::Codec(_) => Self::message("数据库同步记录格式无效"),
            StoreError::InvalidDatasetRequest(_) => Self::message("全量同步记录或备份超出支持范围"),
            StoreError::DatasetIntegrity => Self::message("全量同步数据完整性检查失败"),
            StoreError::Database(error) => map_database_error(error),
        }
    }
}

fn map_database_error(error: sqlx::Error) -> SyncError {
    match error {
        sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => {
            SyncError::Offline
        }
        sqlx::Error::Tls(_) => SyncError::message("TLS 连接失败，请检查数据库证书和 SSL 设置"),
        sqlx::Error::Database(database) => match database.code().as_deref() {
            Some("28P01" | "28000") => {
                SyncError::message("PostgreSQL 登录失败，请检查用户名和密码")
            }
            Some("3D000") => SyncError::message("找不到指定的 PostgreSQL 数据库"),
            Some("42501") => SyncError::message("当前数据库账号缺少同步表或架构的访问权限"),
            Some("42P01" | "3F000") => {
                SyncError::message("当前数据库尚未初始化同步架构，请重新测试连接")
            }
            Some("57014" | "55P03") => SyncError::Offline,
            _ => SyncError::message("PostgreSQL 同步操作失败，请检查数据库配置和权限"),
        },
        _ => SyncError::message("PostgreSQL 连接或同步操作失败"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_status_masks_credentials_and_keeps_url_ssl() {
        let input = DatabaseParameters::ConnectionString {
            value: "postgresql://alice:s%40cret@db.example.test:6432/vrcx?sslmode=require".into(),
        };
        let options = postgres_options(&input).unwrap();
        assert!(matches!(options.get_ssl_mode(), PgSslMode::Require));
        assert_eq!(target_label(&options), "db.example.test:6432/vrcx");
    }

    #[test]
    fn split_fields_default_port_and_verify_remote_tls() {
        let options = postgres_options(&DatabaseParameters::Fields {
            host: "db.example.test".into(),
            port: None,
            database: "vrcx".into(),
            username: "alice".into(),
            password: "a@b?#c".into(),
            tls_mode: DatabaseTlsMode::Automatic,
        })
        .unwrap();
        assert_eq!(options.get_port(), 5432);
        assert!(matches!(options.get_ssl_mode(), PgSslMode::VerifyFull));
    }
}
