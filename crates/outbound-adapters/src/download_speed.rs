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

fn transfer_end(metrics: &DownloadSpeedTransferMetrics, cancelled: bool) -> DownloadSpeedEnd {
    if cancelled {
        return DownloadSpeedEnd::Cancelled;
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
        if !(200..300).contains(&metrics.status) {
            return Err(Error::Custom(format!(
                "VRChat file request failed with HTTP {}",
                metrics.status
            )));
        }
        tracker.record(metrics.total_elapsed, metrics.bytes, true);
        Ok(DownloadSpeedTransfer {
            status: metrics.status,
            time_to_first_byte: metrics.time_to_first_byte,
            bytes: metrics.bytes,
            end: transfer_end(&metrics, tracker.is_cancelled()),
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
        assert_eq!(transfer_end(&metrics, true), DownloadSpeedEnd::Cancelled);
        assert_eq!(transfer_end(&metrics, false), DownloadSpeedEnd::MaxDuration);
        metrics.exhausted = true;
        assert_eq!(transfer_end(&metrics, false), DownloadSpeedEnd::Exhausted);
    }
}
