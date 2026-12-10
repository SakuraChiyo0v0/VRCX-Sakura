use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::cookies::CookieJar;
use crate::web_client::build_vrcx_user_agent;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bytes::Bytes;
use reqwest::header::{CACHE_CONTROL, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use reqwest::{Client, Url};
use tokio::sync::Semaphore;
use vrcx_0_contracts::UgcThumbnailResponse;
use vrcx_0_core::image_sniff::sniff_image_mime;
use vrcx_0_core::proxy::with_remote_dns;
use vrcx_0_core::vrchat_endpoints::{
    VRCHAT_API_HOST, VRCHAT_ASSETS_HOST, VRCHAT_FILES_HOST, VRCHAT_FILES_S3_HOST,
    VRCHAT_LEGACY_CLOUDFRONT_HOST, VRCHAT_WIKI_FILES_HOST,
};

pub type Result<T> = std::result::Result<T, ImageFetchError>;
const MAX_THUMBNAIL_BYTES: usize = 2 * 1024 * 1024;
const MAX_THUMBNAIL_REQUESTS: usize = 6;

#[derive(Debug, thiserror::Error)]
pub enum ImageFetchError {
    #[error("{0}")]
    Custom(String),
}

impl vrcx_0_contracts::ApplicationErrorSource for ImageFetchError {
    fn into_application_error(self) -> vrcx_0_contracts::ApplicationErrorPayload {
        match self {
            Self::Custom(message) => vrcx_0_contracts::ApplicationErrorPayload::Custom(message),
        }
    }
}

pub struct ImageFetcher {
    client: Client,
    thumbnail_client: Client,
    thumbnail_requests: Semaphore,
    allowed_hosts: Mutex<HashSet<String>>,
}

impl ImageFetcher {
    pub fn new(
        cookie_jar: Arc<CookieJar>,
        proxy_url: Option<&str>,
        app_version: &str,
    ) -> Result<Self> {
        let builder = || {
            let mut builder = Client::builder()
                .cookie_provider(Arc::clone(&cookie_jar))
                .user_agent(build_vrcx_user_agent(app_version))
                .pool_max_idle_per_host(10)
                .tcp_keepalive(std::time::Duration::from_secs(60))
                .connect_timeout(std::time::Duration::from_secs(10))
                .read_timeout(std::time::Duration::from_secs(30));
            if let Some(proxy) = proxy_url {
                builder = builder.proxy(
                    reqwest::Proxy::all(with_remote_dns(proxy).as_ref())
                        .map_err(|e| ImageFetchError::Custom(format!("image cache proxy: {e}")))?,
                );
            }
            Ok(builder)
        };
        let client = builder()?
            .build()
            .map_err(|e| ImageFetchError::Custom(format!("image cache http client: {e}")))?;
        let thumbnail_client = builder()?
            .timeout(std::time::Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 || !thumbnail_origin(attempt.url()) {
                    return attempt.error("Invalid thumbnail redirect");
                }
                if attempt.url().host_str() == Some(VRCHAT_API_HOST)
                    && !thumbnail_path(attempt.url())
                {
                    return attempt.error("Invalid VRChat thumbnail redirect");
                }
                attempt.follow()
            }))
            .build()
            .map_err(|e| ImageFetchError::Custom(format!("thumbnail http client: {e}")))?;

        let mut hosts = HashSet::new();
        hosts.insert(VRCHAT_API_HOST.into());
        hosts.insert(VRCHAT_FILES_HOST.into());
        hosts.insert(VRCHAT_LEGACY_CLOUDFRONT_HOST.into());
        hosts.insert(VRCHAT_ASSETS_HOST.into());
        hosts.insert(VRCHAT_WIKI_FILES_HOST.into());

        Ok(Self {
            client,
            thumbnail_client,
            thumbnail_requests: Semaphore::new(MAX_THUMBNAIL_REQUESTS),
            allowed_hosts: Mutex::new(hosts),
        })
    }

    pub async fn fetch_image(&self, url: &str) -> Result<Bytes> {
        let parsed = validate_image_url(url, &self.allowed_hosts.lock().unwrap())?;

        let response = self
            .client
            .get(parsed)
            .send()
            .await
            .map_err(|e| ImageFetchError::Custom(format!("image fetch: {e}")))?;

        if !response.status().is_success() {
            return Err(ImageFetchError::Custom(format!(
                "image fetch status: {}",
                response.status()
            )));
        }

        let bytes = response
            .bytes()
            .await
            .map_err(|e| ImageFetchError::Custom(format!("image read: {e}")))?;

        Ok(bytes)
    }

    pub async fn fetch_ugc_thumbnail(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<UgcThumbnailResponse> {
        let parsed = Url::parse(url)
            .ok()
            .filter(|url| thumbnail_origin(url) && thumbnail_path(url) && url.query().is_none())
            .ok_or_else(|| ImageFetchError::Custom("Invalid thumbnail URL.".into()))?;
        let _permit = self
            .thumbnail_requests
            .acquire()
            .await
            .expect("thumbnail semaphore is never closed");
        let mut request = self.thumbnail_client.get(parsed);
        if let Some(etag) = etag.filter(|value| value.len() <= 512) {
            request = request.header(IF_NONE_MATCH, etag);
        }
        if let Some(last_modified) = last_modified.filter(|value| value.len() <= 128) {
            request = request.header(IF_MODIFIED_SINCE, last_modified);
        }
        let response = request
            .send()
            .await
            .map_err(|_| ImageFetchError::Custom("Thumbnail request failed.".into()))?;
        read_ugc_thumbnail_response(response).await
    }
}

fn thumbnail_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.host_str().is_some_and(|host| {
            matches!(
                host,
                VRCHAT_API_HOST
                    | VRCHAT_FILES_HOST
                    | VRCHAT_ASSETS_HOST
                    | VRCHAT_LEGACY_CLOUDFRONT_HOST
                    | VRCHAT_FILES_S3_HOST
            ) || host
                .strip_prefix("files.vrchat.cloud.s3.")
                .and_then(|host| host.strip_suffix(".amazonaws.com"))
                .is_some_and(|region| {
                    !region.is_empty()
                        && region
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                })
        })
}

fn thumbnail_path(url: &Url) -> bool {
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    let file_id = |value: &str| {
        value.strip_prefix("file_").is_some_and(|id| {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        })
    };
    let number = |value: &str| value.parse::<u32>().is_ok();
    match parts.as_slice() {
        ["api", "1", "image", id, version, size] => {
            file_id(id)
                && number(version)
                && size.parse::<u32>().is_ok_and(|n| (1..=512).contains(&n))
        }
        ["api", "1", "file", id, version, "file"] => file_id(id) && number(version),
        _ => {
            url.host_str() != Some(VRCHAT_API_HOST)
                && (parts.iter().any(|value| file_id(value))
                    || [".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif"]
                        .iter()
                        .any(|ext| url.path().to_ascii_lowercase().ends_with(ext)))
        }
    }
}

async fn read_ugc_thumbnail_response(
    mut response: reqwest::Response,
) -> Result<UgcThumbnailResponse> {
    let headers = response.headers();
    let cache_directives: Vec<_> = headers
        .get_all(CACHE_CONTROL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|value| value.split('=').next().unwrap_or("").trim())
        .collect();
    let header = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let mut result = UgcThumbnailResponse {
        status: response.status().as_u16(),
        mime_type: None,
        base64: None,
        etag: header(ETAG),
        last_modified: header(LAST_MODIFIED),
        no_store: cache_directives
            .iter()
            .any(|value| value.eq_ignore_ascii_case("no-store")),
        no_cache: cache_directives
            .iter()
            .any(|value| value.eq_ignore_ascii_case("no-cache")),
    };
    if result.status != 200 {
        return Ok(result);
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX_THUMBNAIL_BYTES as u64)
    {
        result.status = 413;
        return Ok(result);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ImageFetchError::Custom("Thumbnail response interrupted.".into()))?
    {
        if bytes.len() + chunk.len() > MAX_THUMBNAIL_BYTES {
            result.status = 413;
            return Ok(result);
        }
        bytes.extend_from_slice(&chunk);
    }
    let Some(mime_type) = sniff_image_mime(&bytes) else {
        result.status = 415;
        return Ok(result);
    };
    result.mime_type = Some(mime_type.into());
    result.base64 = Some(STANDARD.encode(bytes));
    Ok(result)
}

fn validate_image_url(url: &str, allowed_hosts: &HashSet<String>) -> Result<reqwest::Url> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|e| ImageFetchError::Custom(format!("invalid image url: {e}")))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| ImageFetchError::Custom("image url has no host".into()))?;
    if !allowed_hosts.contains(host) {
        return Err(ImageFetchError::Custom(format!(
            "invalid image host: {host}"
        )));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn vrchat_image_hosts() -> HashSet<String> {
        [
            VRCHAT_API_HOST,
            VRCHAT_FILES_HOST,
            VRCHAT_LEGACY_CLOUDFRONT_HOST,
            VRCHAT_ASSETS_HOST,
            VRCHAT_WIKI_FILES_HOST,
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    fn local_fetcher(client: Client) -> ImageFetcher {
        ImageFetcher {
            thumbnail_client: client.clone(),
            thumbnail_requests: Semaphore::new(MAX_THUMBNAIL_REQUESTS),
            client,
            allowed_hosts: Mutex::new(HashSet::from(["127.0.0.1".into()])),
        }
    }

    async fn serve_once(
        status: &str,
        body: &str,
        delay: Duration,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = socket.read(&mut request).await;
            tokio::time::sleep(delay).await;
            let _ = socket.write_all(response.as_bytes()).await;
        });
        (format!("http://{address}/image.png"), task)
    }

    #[test]
    fn thumbnail_policy_accepts_only_vrchat_thumbnail_sources() {
        let allowed = [
            "https://api.vrchat.cloud/api/1/image/file_abcd/2/128",
            "https://api.vrchat.cloud/api/1/file/file_abcd/2/file",
            "https://files.vrchat.cloud/file_abcd/2",
            "https://assets.vrchat.com/image.webp",
            "https://files.vrchat.cloud.s3.us-east-1.amazonaws.com/file_abcd/2",
        ];
        for value in allowed {
            let url = Url::parse(value).unwrap();
            assert!(thumbnail_origin(&url) && thumbnail_path(&url), "{value}");
        }
        let denied = [
            "http://api.vrchat.cloud/api/1/image/file_abcd/2/128",
            "https://api.vrchat.cloud/api/1/image/file_abcd/2/1024",
            "https://api.vrchat.cloud/api/1/auth/user",
            "https://assets.vrchat.com.example.org/image.webp",
        ];
        for value in denied {
            let url = Url::parse(value).unwrap();
            assert!(!thumbnail_origin(&url) || !thumbnail_path(&url), "{value}");
        }
    }

    #[tokio::test]
    async fn thumbnail_response_preserves_not_modified_without_a_body() {
        let (url, server) = serve_once("304 Not Modified", "", Duration::ZERO).await;
        let response = Client::new().get(url).send().await.unwrap();
        let result = read_ugc_thumbnail_response(response).await.unwrap();
        assert_eq!(result.status, 304);
        assert!(result.base64.is_none());
        server.await.unwrap();
    }

    #[test]
    fn image_url_policy_accepts_the_exact_host_allowlist() {
        let hosts = vrchat_image_hosts();

        for host in &hosts {
            let url = format!("https://{host}/image/file_1/1/256");
            assert_eq!(
                validate_image_url(&url, &hosts).unwrap().host_str(),
                Some(host.as_str())
            );
        }
    }

    #[test]
    fn image_url_policy_rejects_deceptive_or_unknown_hosts() {
        let hosts = vrchat_image_hosts();

        for url in [
            "https://api.vrchat.cloud.evil.example/image.png",
            "https://api.vrchat.cloud@evil.example/image.png",
            "https://vrchat.cloud/image.png",
            "https://127.0.0.1/image.png",
        ] {
            assert!(validate_image_url(url, &hosts).is_err(), "{url}");
        }
    }

    #[test]
    fn image_url_policy_rejects_invalid_and_hostless_urls() {
        let hosts = vrchat_image_hosts();

        assert!(validate_image_url("not a url", &hosts).is_err());
        assert!(validate_image_url("file:///tmp/image.png", &hosts).is_err());
    }

    #[tokio::test]
    async fn image_fetcher_returns_success_bodies_and_rejects_error_statuses() {
        let fetcher = local_fetcher(Client::new());
        let (ok_url, ok_server) = serve_once("200 OK", "image-bytes", Duration::ZERO).await;
        assert_eq!(
            fetcher.fetch_image(&ok_url).await.unwrap().as_ref(),
            b"image-bytes"
        );
        ok_server.await.unwrap();

        let (error_url, error_server) =
            serve_once("503 Service Unavailable", "unavailable", Duration::ZERO).await;
        let error = fetcher.fetch_image(&error_url).await.unwrap_err();
        assert!(error.to_string().contains("image fetch status: 503"));
        error_server.await.unwrap();
    }

    #[tokio::test]
    async fn image_fetcher_honors_the_configured_read_timeout() {
        let client = Client::builder()
            .read_timeout(Duration::from_millis(20))
            .build()
            .unwrap();
        let fetcher = local_fetcher(client);
        let (url, server) = serve_once("200 OK", "late", Duration::from_millis(200)).await;

        let error = fetcher.fetch_image(&url).await.unwrap_err();

        assert!(error.to_string().contains("image fetch:"));
        server.await.unwrap();
    }
}
