use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use vrcx_0_application_core::{
    DownloadSpeedEnd, DownloadSpeedPort, DownloadSpeedProbe, DownloadSpeedTracker,
    DownloadSpeedTransfer, DownloadSpeedTransferMetrics, Error, WebClient,
};

pub struct DownloadSpeedAdapter {
    web: Arc<WebClient>,
}

impl DownloadSpeedAdapter {
    pub fn new(web: Arc<WebClient>) -> Self {
        Self { web }
    }
}

fn transfer_end(
    metrics: &DownloadSpeedTransferMetrics,
    max_bytes: u64,
    cancelled: bool,
) -> DownloadSpeedEnd {
    if cancelled {
        return DownloadSpeedEnd::Cancelled;
    }
    if metrics.bytes >= max_bytes {
        return DownloadSpeedEnd::MaxBytes;
    }
    if metrics.exhausted {
        return DownloadSpeedEnd::Exhausted;
    }
    DownloadSpeedEnd::MaxDuration
}

#[async_trait]
impl DownloadSpeedPort for DownloadSpeedAdapter {
    async fn measure(
        &self,
        probe: DownloadSpeedProbe,
        tracker: Arc<DownloadSpeedTracker>,
    ) -> Result<DownloadSpeedTransfer, Error> {
        let metrics = self
            .web
            .measure_download_speed(
                &probe.url,
                probe.max_bytes,
                probe.max_duration,
                &|| tracker.is_cancelled(),
                &mut |elapsed: Duration, bytes: u64| tracker.record(elapsed, bytes, false),
            )
            .await?;
        tracker.record(metrics.total_elapsed, metrics.bytes, true);
        Ok(DownloadSpeedTransfer {
            status: metrics.status,
            time_to_first_byte: metrics.time_to_first_byte,
            bytes: metrics.bytes,
            end: transfer_end(&metrics, probe.max_bytes, tracker.is_cancelled()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{transfer_end, DownloadSpeedTransferMetrics};
    use vrcx_0_application_core::DownloadSpeedEnd;

    #[test]
    fn transfer_end_reports_why_the_download_stopped() {
        let mut metrics = DownloadSpeedTransferMetrics {
            status: 206,
            time_to_first_byte: None,
            total_elapsed: Default::default(),
            bytes: 10,
            exhausted: false,
        };
        assert_eq!(
            transfer_end(&metrics, 100, true),
            DownloadSpeedEnd::Cancelled
        );
        assert_eq!(
            transfer_end(&metrics, 100, false),
            DownloadSpeedEnd::MaxDuration
        );
        assert_eq!(
            transfer_end(&metrics, 10, false),
            DownloadSpeedEnd::MaxBytes
        );
        metrics.exhausted = true;
        assert_eq!(
            transfer_end(&metrics, 100, false),
            DownloadSpeedEnd::Exhausted
        );
    }
}
