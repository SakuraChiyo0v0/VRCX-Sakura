use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;

use crate::Error;

/// 单次测速最多下载的数据量。
pub const DOWNLOAD_SPEED_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// 单次测速最长持续的时间。
pub const DOWNLOAD_SPEED_MAX_DURATION: Duration = Duration::from_secs(10);
/// 进度采样的最小间隔。
const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);
/// 峰值速度的统计窗口。
const PEAK_WINDOW: Duration = Duration::from_secs(1);
/// 在最长时长之外额外留给连接、首字节和收尾的时间。
const GRACE_PERIOD: Duration = Duration::from_secs(15);

#[derive(Clone, Debug)]
pub struct DownloadSpeedProbe {
    pub url: String,
    pub max_bytes: u64,
    pub max_duration: Duration,
}

impl DownloadSpeedProbe {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            max_bytes: DOWNLOAD_SPEED_MAX_BYTES,
            max_duration: DOWNLOAD_SPEED_MAX_DURATION,
        }
    }
}

/// 测速传输结束的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadSpeedEnd {
    /// 已下载数据量上限。
    MaxBytes,
    /// 已达到最长时长。
    MaxDuration,
    /// 目标文件已全部下载完。
    Exhausted,
    /// 用户中止。
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadSpeedTransfer {
    pub status: u16,
    pub time_to_first_byte: Option<Duration>,
    pub bytes: u64,
    pub end: DownloadSpeedEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DownloadSpeedSample {
    /// 自发起请求起经过的时间。
    pub elapsed: Duration,
    /// 累计已下载的字节数。
    pub bytes: u64,
}

/// 一次测速的进度与中止开关；运行中的下载、轮询进度的命令和中止命令共享同一个实例。
#[derive(Debug, Default)]
pub struct DownloadSpeedTracker {
    cancelled: AtomicBool,
    cancel_signal: tokio::sync::Notify,
    samples: Mutex<Vec<DownloadSpeedSample>>,
}

impl DownloadSpeedTracker {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.cancel_signal.notify_one();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn lock_samples(&self) -> std::sync::MutexGuard<'_, Vec<DownloadSpeedSample>> {
        self.samples.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 记录一次进度；`force` 为 true 时忽略采样间隔，用于写入最终样本。
    pub fn record(&self, elapsed: Duration, bytes: u64, force: bool) {
        let mut samples = self.lock_samples();
        if !force {
            let due = samples
                .last()
                .is_none_or(|last| elapsed.saturating_sub(last.elapsed) >= SAMPLE_INTERVAL);
            if !due {
                return;
            }
        }
        samples.push(DownloadSpeedSample { elapsed, bytes });
    }

    pub fn samples(&self) -> Vec<DownloadSpeedSample> {
        self.lock_samples().clone()
    }

    pub fn progress(&self) -> DownloadSpeedSample {
        self.lock_samples()
            .last()
            .copied()
            .unwrap_or(DownloadSpeedSample {
                elapsed: Duration::ZERO,
                bytes: 0,
            })
    }
}

/// 同一时间只保留一个测速：开始新的测速会中止尚未结束的旧测速。
#[derive(Debug, Default)]
pub struct DownloadSpeedSession {
    current: Mutex<Option<Arc<DownloadSpeedTracker>>>,
}

impl DownloadSpeedSession {
    fn lock_current(&self) -> std::sync::MutexGuard<'_, Option<Arc<DownloadSpeedTracker>>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin(&self) -> Arc<DownloadSpeedTracker> {
        let mut current = self.lock_current();
        if let Some(previous) = current.as_ref() {
            previous.cancel();
        }
        let tracker = Arc::new(DownloadSpeedTracker::default());
        *current = Some(Arc::clone(&tracker));
        tracker
    }

    pub fn cancel(&self) {
        if let Some(tracker) = self.lock_current().as_ref() {
            tracker.cancel();
        }
    }

    pub fn tracker(&self) -> Option<Arc<DownloadSpeedTracker>> {
        self.lock_current().as_ref().map(Arc::clone)
    }
}

#[async_trait]
pub trait DownloadSpeedPort: Send + Sync {
    async fn measure(
        &self,
        probe: DownloadSpeedProbe,
        tracker: Arc<DownloadSpeedTracker>,
    ) -> Result<DownloadSpeedTransfer, Error>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownloadSpeedReport {
    pub bytes: u64,
    /// 从发起请求到收到响应头的时间。
    pub time_to_first_byte: Duration,
    /// 收到首字节后到下载结束的时间。
    pub elapsed: Duration,
    pub average_bps: f64,
    pub peak_bps: f64,
    pub end: DownloadSpeedEnd,
}

fn bits_per_second(bytes: u64, span: Duration) -> f64 {
    if span.is_zero() {
        return 0.0;
    }
    bytes as f64 / span.as_secs_f64()
}

fn peak_bps(samples: &[DownloadSpeedSample]) -> f64 {
    let mut peak = 0.0f64;
    let mut start = 0usize;
    for end in 1..samples.len() {
        while samples[end].elapsed.saturating_sub(samples[start].elapsed) > PEAK_WINDOW {
            start += 1;
        }
        let base = if start == 0 { 0 } else { start - 1 };
        let bytes = samples[end].bytes.saturating_sub(samples[base].bytes);
        let span = samples[end].elapsed.saturating_sub(samples[base].elapsed);
        peak = peak.max(bits_per_second(bytes, span));
    }
    peak
}

pub fn summarize_download_speed(
    tracker: &DownloadSpeedTracker,
    transfer: DownloadSpeedTransfer,
) -> DownloadSpeedReport {
    let time_to_first_byte = transfer.time_to_first_byte.unwrap_or_default();
    let samples: Vec<DownloadSpeedSample> = tracker
        .samples()
        .into_iter()
        .filter(|sample| sample.bytes > 0)
        .collect();
    let elapsed = samples
        .last()
        .map(|last| last.elapsed.saturating_sub(time_to_first_byte))
        .unwrap_or_default();
    let average_bps = bits_per_second(transfer.bytes, elapsed);
    DownloadSpeedReport {
        bytes: transfer.bytes,
        time_to_first_byte,
        elapsed,
        average_bps,
        peak_bps: peak_bps(&samples).max(average_bps),
        end: transfer.end,
    }
}

pub async fn run_download_speed_test(
    port: &dyn DownloadSpeedPort,
    probe: DownloadSpeedProbe,
    tracker: Arc<DownloadSpeedTracker>,
) -> Result<DownloadSpeedReport, Error> {
    let timeout = probe.max_duration + GRACE_PERIOD;
    // Drop the entire HTTP future, including any pending connect, redirect or body read.
    let transfer = tokio::select! {
        biased;
        _ = tracker.cancel_signal.notified() => {
            return Ok(DownloadSpeedReport {
                bytes: tracker.progress().bytes,
                time_to_first_byte: Duration::ZERO,
                elapsed: Duration::ZERO,
                average_bps: 0.0,
                peak_bps: 0.0,
                end: DownloadSpeedEnd::Cancelled,
            });
        }
        result = tokio::time::timeout(timeout, port.measure(probe, Arc::clone(&tracker))) => {
            result.map_err(|_| Error::Custom("Speed test timed out.".into()))??
        }
    };
    if !(200..300).contains(&transfer.status) && transfer.end != DownloadSpeedEnd::Cancelled {
        return Err(Error::VrchatApi {
            status_code: transfer.status.into(),
            message: format!("Speed test target returned HTTP {}.", transfer.status),
        });
    }
    if transfer.bytes == 0 && transfer.end != DownloadSpeedEnd::Cancelled {
        return Err(Error::Custom("speed_test_invalid_response".into()));
    }
    Ok(summarize_download_speed(&tracker, transfer))
}

#[cfg(test)]
mod tests {
    use super::{
        bits_per_second, peak_bps, run_download_speed_test, summarize_download_speed,
        DownloadSpeedEnd, DownloadSpeedPort, DownloadSpeedProbe, DownloadSpeedSample,
        DownloadSpeedTracker, DownloadSpeedTransfer, PEAK_WINDOW,
    };
    use async_trait::async_trait;
    use std::sync::Arc;
    use std::time::Duration;

    fn sample(seconds: u64, bytes: u64) -> DownloadSpeedSample {
        DownloadSpeedSample {
            elapsed: Duration::from_secs(seconds),
            bytes,
        }
    }

    #[test]
    fn peak_speed_uses_one_second_windows() {
        // 第 0-2 秒每秒 10 字节，第 2-4 秒每秒 100 字节。
        let samples = [sample(0, 0), sample(2, 20), sample(4, 220)];
        assert_eq!(peak_bps(&samples), 100.0);
        assert_eq!(bits_per_second(10, Duration::ZERO), 0.0);
    }

    #[test]
    fn peak_speed_window_matches_configured_duration() {
        assert_eq!(PEAK_WINDOW, Duration::from_secs(1));
    }

    #[test]
    fn tracker_throttles_samples_but_always_keeps_the_forced_final_sample() {
        let tracker = DownloadSpeedTracker::default();
        tracker.record(Duration::from_millis(10), 100, false);
        tracker.record(Duration::from_millis(50), 200, false);
        tracker.record(Duration::from_millis(120), 300, false);
        tracker.record(Duration::from_millis(130), 400, true);
        let samples = tracker.samples();
        assert_eq!(samples.len(), 3);
        assert_eq!(
            tracker.progress(),
            DownloadSpeedSample {
                elapsed: Duration::from_millis(130),
                bytes: 400
            }
        );
    }

    #[test]
    fn summary_excludes_time_to_first_byte_and_reports_transfer_end() {
        let tracker = Arc::new(DownloadSpeedTracker::default());
        tracker.record(Duration::from_millis(500), 1000, true);
        tracker.record(Duration::from_millis(2500), 5000, true);
        let report = summarize_download_speed(
            &tracker,
            DownloadSpeedTransfer {
                status: 206,
                time_to_first_byte: Some(Duration::from_millis(500)),
                bytes: 5000,
                end: DownloadSpeedEnd::Cancelled,
            },
        );
        assert_eq!(report.elapsed, Duration::from_millis(2000));
        assert_eq!(report.average_bps, 2500.0);
        assert_eq!(report.peak_bps, 2500.0);
        assert_eq!(report.end, DownloadSpeedEnd::Cancelled);
    }

    #[tokio::test]
    async fn cancellation_interrupts_connection_and_mid_stream_waits() {
        struct StalledPort(bool);
        #[async_trait]
        impl DownloadSpeedPort for StalledPort {
            async fn measure(
                &self,
                _probe: DownloadSpeedProbe,
                tracker: Arc<DownloadSpeedTracker>,
            ) -> Result<DownloadSpeedTransfer, crate::Error> {
                if self.0 {
                    tracker.record(Duration::from_millis(300), 512, true);
                }
                std::future::pending().await
            }
        }
        for after_first_byte in [false, true] {
            let tracker = Arc::new(DownloadSpeedTracker::default());
            let port = StalledPort(after_first_byte);
            let request = run_download_speed_test(
                &port,
                DownloadSpeedProbe::new("https://files.vrchat.cloud/probe"),
                tracker.clone(),
            );
            tokio::pin!(request);
            tokio::select! {
                biased;
                _ = &mut request => panic!("stalled transfer should still be pending"),
                _ = tokio::task::yield_now() => tracker.cancel(),
            }
            let report = tokio::time::timeout(Duration::from_millis(100), request)
                .await
                .expect("cancel did not wake a blocked request")
                .unwrap();
            assert_eq!(report.end, DownloadSpeedEnd::Cancelled);
            assert_eq!(report.bytes, if after_first_byte { 512 } else { 0 });
        }
    }

    #[tokio::test]
    async fn cancelled_report_is_returned_without_error() {
        struct Port;
        #[async_trait]
        impl DownloadSpeedPort for Port {
            async fn measure(
                &self,
                _probe: DownloadSpeedProbe,
                tracker: Arc<DownloadSpeedTracker>,
            ) -> Result<DownloadSpeedTransfer, crate::Error> {
                tracker.cancel();
                Ok(DownloadSpeedTransfer {
                    status: 206,
                    time_to_first_byte: None,
                    bytes: 0,
                    end: DownloadSpeedEnd::Cancelled,
                })
            }
        }
        let report = run_download_speed_test(
            &Port,
            DownloadSpeedProbe::new("https://files.vrchat.cloud/probe"),
            Arc::new(DownloadSpeedTracker::default()),
        )
        .await
        .expect("cancelled report");
        assert_eq!(report.end, DownloadSpeedEnd::Cancelled);
        assert_eq!(report.average_bps, 0.0);
    }
}
