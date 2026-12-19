use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use vrcx_0_contracts::external_api::{
    ExternalApiExecuteResponse, ExternalApiScope, ExternalHttpRequestInput,
    ExternalWebExecuteRequest,
};
use vrcx_0_contracts::{
    RealtimeAuthTokenFetch, RealtimeConnectionOptions, UgcThumbnailResponse, VrchatRequest,
    VrchatResponse, VrchatScope, WebExecuteRequest,
};

use crate::{Error, Result};

/// 一次测速下载的汇总结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DownloadSpeedTransferMetrics {
    pub status: u16,
    pub time_to_first_byte: Option<Duration>,
    /// 自发起请求到下载结束的总耗时。
    pub total_elapsed: Duration,
    pub bytes: u64,
    /// 目标文件是否已全部下载完。
    pub exhausted: bool,
}

#[async_trait]
pub trait WebClientPort: Send + Sync {
    fn save_cookies(&self);
    fn proxy_url(&self) -> Option<String>;
    async fn fetch_image(&self, url: &str) -> Result<Vec<u8>>;
    async fn fetch_ugc_thumbnail(
        &self,
        _url: &str,
        _etag: Option<&str>,
        _last_modified: Option<&str>,
    ) -> Result<UgcThumbnailResponse> {
        Err(Error::Custom("UGC thumbnail fetch unavailable.".into()))
    }
    fn realtime_connection_options(&self) -> RealtimeConnectionOptions;
    fn clear_cookies(&self);
    fn clear_cookies_everywhere(&self);
    fn clear_auth_cookies(&self);
    fn cookie_diagnostics(&self) -> Value;
    fn auth_cookie_value(&self) -> Option<String>;
    fn get_cookies(&self) -> String;
    fn set_cookies(&self, b64: &str) -> Result<()>;
    async fn execute(&self, request: WebExecuteRequest) -> Result<(i32, String)>;
    async fn execute_external(&self, request: ExternalWebExecuteRequest) -> Result<(i32, String)>;
    async fn execute_api(&self, input: VrchatRequest, scope: VrchatScope)
        -> Result<VrchatResponse>;
    fn vrchat_config_snapshot(&self, endpoint: &str) -> Option<VrchatResponse>;
    fn clear_vrchat_config_snapshot(&self);
    async fn fetch_realtime_auth_token(&self, endpoint: &str) -> Result<RealtimeAuthTokenFetch>;
    async fn execute_external_api(
        &self,
        input: ExternalHttpRequestInput,
        scope: ExternalApiScope,
    ) -> Result<ExternalApiExecuteResponse>;
    async fn execute_external_api_limited(
        &self,
        input: ExternalHttpRequestInput,
        scope: ExternalApiScope,
        max_response_bytes: usize,
    ) -> Result<ExternalApiExecuteResponse>;
    async fn download_world_package(
        &self,
        _url: &str,
        _output: std::fs::File,
        _progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<()> {
        Err(Error::Custom("World transfer unavailable".into()))
    }
    /// 流式下载并统计字节，供下载测速使用；不实现测速的替身沿用默认返回。
    async fn measure_download_speed(
        &self,
        url: &str,
        max_bytes: u64,
        max_duration: Duration,
        is_cancelled: &(dyn Fn() -> bool + Send + Sync),
        on_sample: &mut (dyn FnMut(Duration, u64) + Send),
    ) -> Result<DownloadSpeedTransferMetrics> {
        let _ = (url, max_bytes, max_duration, is_cancelled, on_sample);
        Err(Error::Custom(
            "Download speed measurement is not supported by this web client.".into(),
        ))
    }
}

pub struct WebClient {
    inner: Arc<dyn WebClientPort>,
    proxy_url: Option<String>,
}

impl WebClient {
    pub fn new(inner: impl WebClientPort + 'static) -> Self {
        let proxy_url = inner.proxy_url();
        Self {
            inner: Arc::new(inner),
            proxy_url,
        }
    }

    pub fn save_cookies(&self) {
        self.inner.save_cookies();
    }

    pub fn proxy_url(&self) -> Option<&str> {
        self.proxy_url.as_deref()
    }

    pub async fn fetch_image(&self, url: &str) -> Result<Vec<u8>> {
        self.inner.fetch_image(url).await
    }

    pub async fn fetch_ugc_thumbnail(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<UgcThumbnailResponse> {
        self.inner
            .fetch_ugc_thumbnail(url, etag, last_modified)
            .await
    }

    pub fn realtime_connection_options(&self) -> RealtimeConnectionOptions {
        self.inner.realtime_connection_options()
    }

    pub fn clear_cookies(&self) {
        self.inner.clear_cookies();
    }

    pub fn clear_cookies_everywhere(&self) {
        self.inner.clear_cookies_everywhere();
    }

    pub fn clear_auth_cookies(&self) {
        self.inner.clear_auth_cookies();
    }

    pub fn cookie_diagnostics(&self) -> Value {
        self.inner.cookie_diagnostics()
    }

    pub fn auth_cookie_value(&self) -> Option<String> {
        self.inner.auth_cookie_value()
    }

    pub fn get_cookies(&self) -> String {
        self.inner.get_cookies()
    }

    pub fn set_cookies(&self, b64: &str) -> Result<()> {
        self.inner.set_cookies(b64)
    }

    pub async fn execute(&self, request: WebExecuteRequest) -> Result<(i32, String)> {
        self.inner.execute(request).await
    }

    pub async fn download_world_package(
        &self,
        url: &str,
        output: std::fs::File,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<()> {
        self.inner
            .download_world_package(url, output, progress)
            .await
    }

    pub async fn measure_download_speed(
        &self,
        url: &str,
        max_bytes: u64,
        max_duration: Duration,
        is_cancelled: &(dyn Fn() -> bool + Send + Sync),
        on_sample: &mut (dyn FnMut(Duration, u64) + Send),
    ) -> Result<DownloadSpeedTransferMetrics> {
        self.inner
            .measure_download_speed(url, max_bytes, max_duration, is_cancelled, on_sample)
            .await
    }

    pub async fn execute_external(
        &self,
        request: ExternalWebExecuteRequest,
    ) -> Result<(i32, String)> {
        self.inner.execute_external(request).await
    }

    pub async fn execute_api(
        &self,
        input: VrchatRequest,
        scope: VrchatScope,
    ) -> Result<VrchatResponse> {
        self.inner.execute_api(input, scope).await
    }

    pub fn vrchat_config_snapshot(&self, endpoint: &str) -> Option<VrchatResponse> {
        self.inner.vrchat_config_snapshot(endpoint)
    }

    pub fn clear_vrchat_config_snapshot(&self) {
        self.inner.clear_vrchat_config_snapshot();
    }

    pub async fn fetch_realtime_auth_token(
        &self,
        endpoint: &str,
    ) -> Result<RealtimeAuthTokenFetch> {
        self.inner.fetch_realtime_auth_token(endpoint).await
    }

    pub async fn execute_external_api(
        &self,
        input: ExternalHttpRequestInput,
        scope: ExternalApiScope,
    ) -> Result<ExternalApiExecuteResponse> {
        self.inner.execute_external_api(input, scope).await
    }

    pub async fn execute_external_api_limited(
        &self,
        input: ExternalHttpRequestInput,
        scope: ExternalApiScope,
        max_response_bytes: usize,
    ) -> Result<ExternalApiExecuteResponse> {
        self.inner
            .execute_external_api_limited(input, scope, max_response_bytes)
            .await
    }
}
