pub mod config;

use std::{collections::HashSet, sync::Arc};

use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use vrcx_0_sync_protocol::{
    valid_key, valid_memo, Backup, BackupSummary, ChangeRequest, ChangeResponse,
    CreateBackupRequest, PullResponse, Snapshot, SyncApiError, SyncInfo, EPOCH_HEADER,
    MAX_SNAPSHOT_RECORDS,
};

use vrcx_0_sync_postgres::MAX_BACKUP_BODY_BYTES;
pub use vrcx_0_sync_postgres::{Store, StoreError};

#[derive(Clone)]
struct ServiceState {
    store: Store,
    token_digests: Arc<Vec<[u8; 32]>>,
}

pub fn router(store: Store, tokens: Vec<String>) -> Router {
    let state = ServiceState {
        store,
        token_digests: Arc::new(
            tokens
                .iter()
                .map(|token| Sha256::digest(token).into())
                .collect(),
        ),
    };
    let endpoints = Router::new()
        .route("/info", get(info))
        .route("/push", post(push).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/pull", get(pull))
        .route("/snapshot", get(snapshot))
        .route(
            "/backups",
            get(list_backups)
                .post(create_backup)
                .layer(DefaultBodyLimit::max(MAX_BACKUP_BODY_BYTES)),
        )
        .route("/backups/{id}", get(get_backup))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate));

    Router::new().nest("/v1/sync", endpoints).with_state(state)
}

async fn authenticate(
    State(state): State<ServiceState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("bearer") && (32..=256).contains(&token.len())
        })
        .map(|(_, token)| <[u8; 32]>::from(Sha256::digest(token)));
    let authorized = token.is_some_and(|digest| {
        state.token_digests.iter().fold(false, |matched, known| {
            matched | constant_time_eq::constant_time_eq_32(known, &digest)
        })
    });
    if authorized {
        let mut response = next.run(request).await;
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        );
        return response;
    }
    (
        [(header::WWW_AUTHENTICATE, "Bearer")],
        ApiError(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Device credential was not accepted",
        ),
    )
        .into_response()
}

async fn info(State(state): State<ServiceState>) -> Result<Json<SyncInfo>, ApiError> {
    Ok(Json(state.store.info().await?))
}

async fn push(
    State(state): State<ServiceState>,
    headers: HeaderMap,
    request: Result<Json<ChangeRequest>, JsonRejection>,
) -> Result<Json<ChangeResponse>, ApiError> {
    let epoch = read_epoch(&headers)?;
    let Json(request) = request.map_err(ApiError::from_json)?;
    if !canonical_uuid(&request.operation_id)
        || !valid_key(&request.key)
        || request
            .memo
            .as_deref()
            .is_some_and(|memo| !valid_memo(memo))
        || request.base_revision < 0
    {
        return Err(ApiError::invalid(
            "The operation ID, key, memo, or base revision is invalid",
        ));
    }
    Ok(Json(state.store.push(epoch, request).await?))
}

#[derive(Deserialize)]
struct PullQuery {
    after: i64,
    #[serde(default = "default_pull_limit")]
    limit: u32,
}

fn default_pull_limit() -> u32 {
    100
}

async fn pull(
    State(state): State<ServiceState>,
    headers: HeaderMap,
    query: Result<Query<PullQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<PullResponse>, ApiError> {
    let epoch = read_epoch(&headers)?;
    let Query(query) =
        query.map_err(|_| ApiError::invalid("The pull cursor or limit is invalid"))?;
    if query.after < 0 || !(1..=200).contains(&query.limit) {
        return Err(ApiError::invalid(
            "The pull cursor or limit is out of range",
        ));
    }
    Ok(Json(
        state.store.pull(epoch, query.after, query.limit).await?,
    ))
}

async fn snapshot(
    State(state): State<ServiceState>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, ApiError> {
    Ok(Json(state.store.snapshot(read_epoch(&headers)?).await?))
}

async fn create_backup(
    State(state): State<ServiceState>,
    headers: HeaderMap,
    request: Result<Json<CreateBackupRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<BackupSummary>), ApiError> {
    let epoch = read_epoch(&headers)?;
    let Json(request) = request.map_err(ApiError::from_json)?;
    if request.records.len() > MAX_SNAPSHOT_RECORDS {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "snapshot_too_large",
            "Too many backup records",
        ));
    }
    let mut keys = HashSet::with_capacity(request.records.len());
    for record in &request.records {
        if !valid_key(&record.key) || !valid_memo(&record.memo) || !keys.insert(&record.key) {
            return Err(ApiError::invalid(
                "The backup contains malformed or duplicate records",
            ));
        }
    }
    let summary = state.store.create_backup(epoch, request.records).await?;
    Ok((StatusCode::CREATED, Json(summary)))
}

async fn list_backups(
    State(state): State<ServiceState>,
    headers: HeaderMap,
) -> Result<Json<Vec<BackupSummary>>, ApiError> {
    Ok(Json(state.store.list_backups(read_epoch(&headers)?).await?))
}

async fn get_backup(
    State(state): State<ServiceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Backup>, ApiError> {
    let epoch = read_epoch(&headers)?;
    if !canonical_uuid(&id) {
        return Err(ApiError::invalid("The backup ID is invalid"));
    }
    Ok(Json(state.store.backup(epoch, &id).await?))
}

fn canonical_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|parsed| parsed.hyphenated().to_string() == value)
}

fn read_epoch(headers: &HeaderMap) -> Result<&str, ApiError> {
    headers
        .get(EPOCH_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| canonical_uuid(value))
        .ok_or_else(|| StoreError::EpochMismatch.into())
}

struct ApiError(StatusCode, &'static str, &'static str);

impl ApiError {
    fn invalid(message: &'static str) -> Self {
        Self(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    fn from_json(error: JsonRejection) -> Self {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return Self(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "The request exceeds the maximum size",
            );
        }
        Self::invalid("The request body is not valid synchronization JSON")
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::EpochMismatch => Self(StatusCode::CONFLICT, "epoch_mismatch", "The remote workspace changed. Pair with the current workspace before synchronizing"),
            StoreError::CursorAhead => Self(StatusCode::CONFLICT, "cursor_ahead", "The remote workspace is behind the saved cursor. Reinitialize from the current workspace"),
            StoreError::OperationReuse => Self(StatusCode::CONFLICT, "operation_reuse", "The operation ID was used with different contents"),
            StoreError::BackupMissing => Self(StatusCode::NOT_FOUND, "backup_missing", "The backup no longer exists"),
            StoreError::BackupDamaged => Self(StatusCode::INTERNAL_SERVER_ERROR, "backup_damaged", "The backup failed its integrity check"),
            StoreError::SnapshotTooLarge => Self(StatusCode::PAYLOAD_TOO_LARGE, "snapshot_too_large", "The workspace snapshot exceeds the maximum size"),
            error => Self(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable", error.public_message("Synchronization storage is temporarily unavailable")),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(SyncApiError {
                code: self.1.into(),
                message: self.2.into(),
            }),
        )
            .into_response()
    }
}
