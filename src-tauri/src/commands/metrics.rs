use tauri::{AppHandle, State};

use crate::metrics::presentmon::enable_fps_capture_uac;
use crate::metrics::types::{EnableFpsCaptureResult, Metrics, MetricsStatus};
use crate::metrics::MetricsService;

#[tauri::command]
pub fn set_overlay_enabled(
    enabled: bool,
    app: AppHandle,
    metrics: State<'_, MetricsService>,
) -> Result<MetricsStatus, String> {
    metrics.set_overlay_enabled(enabled, &app);
    Ok(metrics.status())
}

#[tauri::command]
pub fn set_metrics_interval(
    interval_ms: u64,
    metrics: State<'_, MetricsService>,
) -> Result<u64, String> {
    Ok(metrics.set_interval_ms(interval_ms))
}

#[tauri::command]
pub fn get_metrics_status(metrics: State<'_, MetricsService>) -> Result<MetricsStatus, String> {
    Ok(metrics.status())
}

#[tauri::command]
pub fn get_latest_metrics(metrics: State<'_, MetricsService>) -> Result<Option<Metrics>, String> {
    Ok(metrics.latest_metrics())
}

#[tauri::command]
pub fn enable_fps_capture() -> Result<EnableFpsCaptureResult, String> {
    enable_fps_capture_uac()
}
