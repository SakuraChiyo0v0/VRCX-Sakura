#![allow(non_snake_case)]

use serde::{Deserialize, Serialize};
use tauri::State;
use vrcx_0_application_core::{
    run_download_speed_test, DownloadSpeedEnd, DownloadSpeedProbe, DownloadSpeedReport,
};

use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTestRunInput {
    pub url: String,
}

/// 测速下载结束的原因。
#[derive(Clone, Copy, Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SpeedTestEnd {
    /// 已下载数据量上限。
    MaxBytes,
    /// 已达到最长时长。
    MaxDuration,
    /// 目标文件已全部下载完。
    Exhausted,
    /// 用户中止。
    Cancelled,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTestReport {
    pub bytes: u64,
    /// 从发起请求到收到响应体首字节的时间（毫秒）。
    pub time_to_first_byte_ms: u64,
    /// 收到首字节后到下载结束的时间（毫秒）。
    pub elapsed_ms: u64,
    pub average_bytes_per_second: f64,
    pub peak_bytes_per_second: f64,
    pub end: SpeedTestEnd,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTestProgress {
    pub bytes: u64,
    /// 自发起请求起经过的时间（毫秒）。
    pub elapsed_ms: u64,
}

impl From<DownloadSpeedReport> for SpeedTestReport {
    fn from(report: DownloadSpeedReport) -> Self {
        let end = match report.end {
            DownloadSpeedEnd::MaxBytes => SpeedTestEnd::MaxBytes,
            DownloadSpeedEnd::MaxDuration => SpeedTestEnd::MaxDuration,
            DownloadSpeedEnd::Exhausted => SpeedTestEnd::Exhausted,
            DownloadSpeedEnd::Cancelled => SpeedTestEnd::Cancelled,
        };
        Self {
            bytes: report.bytes,
            time_to_first_byte_ms: report.time_to_first_byte.as_millis() as u64,
            elapsed_ms: report.elapsed.as_millis() as u64,
            average_bytes_per_second: report.average_bps,
            peak_bytes_per_second: report.peak_bps,
            end,
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn app__speed_test_run(
    state: State<'_, AppState>,
    input: SpeedTestRunInput,
) -> Result<SpeedTestReport, AppError> {
    let tracker = state.speed_test().begin();
    let report = run_download_speed_test(
        state.runtime_host().download_speed(),
        DownloadSpeedProbe::new(input.url),
        tracker,
    )
    .await?;
    Ok(SpeedTestReport::from(report))
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__speed_test_progress(state: State<'_, AppState>) -> SpeedTestProgress {
    let Some(tracker) = state.speed_test().tracker() else {
        return SpeedTestProgress::default();
    };
    let sample = tracker.progress();
    SpeedTestProgress {
        bytes: sample.bytes,
        elapsed_ms: sample.elapsed.as_millis() as u64,
    }
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__speed_test_cancel(state: State<'_, AppState>) {
    state.speed_test().cancel();
}
