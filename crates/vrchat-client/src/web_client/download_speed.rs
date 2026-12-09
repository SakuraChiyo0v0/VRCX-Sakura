//! 下载测速：流式读取目标并按字节计数，不把内容保留在内存里。

use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT_ENCODING, RANGE};
use reqwest::Url;
use vrcx_0_core::vrchat_endpoints::{
    VRCHAT_ASSETS_HOST, VRCHAT_CLOUD_ROOT_HOST, VRCHAT_LEGACY_CLOUDFRONT_HOST, VRCHAT_SITE_HOST,
};

use super::{WebClient, WebClientError as Error};

/// 进度采样的最小间隔。
const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);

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

/// 只允许探测 VRChat 自己的资源分发域名。
pub fn is_vrchat_asset_download_url(url: &Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    is_vrchat_domain(&host)
}

fn is_vrchat_domain(host: &str) -> bool {
    for root in [VRCHAT_CLOUD_ROOT_HOST, VRCHAT_SITE_HOST] {
        let is_subdomain = host
            .strip_suffix(root)
            .is_some_and(|prefix| prefix.ends_with('.'));
        if is_subdomain {
            return true;
        }
    }
    [VRCHAT_ASSETS_HOST, VRCHAT_LEGACY_CLOUDFRONT_HOST].contains(&host)
}

impl WebClient {
    /// 下载 `url` 的开头部分并统计字节，达到数据量上限、时长上限、文件读完或被中止时停止。
    pub async fn measure_download_speed(
        &self,
        url: &str,
        max_bytes: u64,
        max_duration: Duration,
        is_cancelled: impl Fn() -> bool,
        mut on_sample: impl FnMut(Duration, u64),
    ) -> Result<DownloadSpeedTransferMetrics, Error> {
        let started = Instant::now();
        let parsed: Url = url
            .parse()
            .map_err(|_| Error::Custom("Speed test target is not a valid URL.".into()))?;
        if !is_vrchat_asset_download_url(&parsed) {
            return Err(Error::Custom(
                "Speed test target is not a VRChat asset URL.".into(),
            ));
        }
        let request = self
            .client
            .get(url)
            .header(RANGE, format!("bytes=0-{}", max_bytes.saturating_sub(1)))
            .header(ACCEPT_ENCODING, "identity")
            .build()
            .map_err(|e| Error::Custom(format!("build speed test request: {e}")))?;
        let mut response = tokio::time::timeout(max_duration, self.client.execute(request))
            .await
            .map_err(|_| Error::Custom("speed test request timed out".into()))?
            .map_err(|e| Error::Custom(e.to_string()))?;
        let status = response.status().as_u16();
        let time_to_first_byte = started.elapsed();
        if !(200..300).contains(&status) {
            return Ok(DownloadSpeedTransferMetrics {
                status,
                time_to_first_byte: None,
                total_elapsed: time_to_first_byte,
                bytes: 0,
                exhausted: false,
            });
        }

        let mut bytes: u64 = 0;
        let mut exhausted = false;
        let mut last_sample = Duration::ZERO;
        while !is_cancelled() && bytes < max_bytes && started.elapsed() < max_duration {
            let remaining = max_duration.saturating_sub(started.elapsed());
            let chunk = match tokio::time::timeout(remaining, response.chunk()).await {
                Ok(Ok(chunk)) => chunk,
                Ok(Err(error)) => return Err(Error::Custom(error.to_string())),
                Err(_) => break,
            };
            let Some(chunk) = chunk else {
                exhausted = true;
                break;
            };
            bytes += chunk.len() as u64;
            let elapsed = started.elapsed();
            if elapsed.saturating_sub(last_sample) >= SAMPLE_INTERVAL {
                last_sample = elapsed;
                on_sample(elapsed, bytes);
            }
        }
        let total_elapsed = started.elapsed();
        on_sample(total_elapsed, bytes);
        Ok(DownloadSpeedTransferMetrics {
            status,
            time_to_first_byte: Some(time_to_first_byte),
            total_elapsed,
            bytes,
            exhausted,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::is_vrchat_asset_download_url;

    fn allowed(url: &str) -> bool {
        is_vrchat_asset_download_url(&url.parse().expect("valid url"))
    }

    #[test]
    fn only_vrchat_asset_hosts_are_accepted() {
        for url in [
            "https://files.vrchat.cloud/vrchat-assets/a",
            "https://file-variants.vrchat.cloud/a/b",
            "https://assetbundle.vrchat.com/vrchat-assets/a",
            "https://d348imysud55la.cloudfront.net/a",
        ] {
            assert!(allowed(url), "{url} should be allowed");
        }
        for url in [
            "http://files.vrchat.cloud/a",
            "https://files.vrchat.cloud.evil.example/a",
            "https://example.com/files.vrchat.cloud",
            "https://api.vrchat.cloud.example/a",
        ] {
            assert!(!allowed(url), "{url} should be rejected");
        }
    }
}
