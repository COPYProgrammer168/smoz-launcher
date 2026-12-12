use tauri::{AppHandle, State};

use crate::metrics::presentmon::enable_fps_capture_uac;
use crate::metrics::types::{
    EnableFpsCaptureResult, Metrics, MetricsDiagnostics, MetricsStatus,
};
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
pub fn get_metrics_diagnostics(
    metrics: State<'_, MetricsService>,
) -> Result<Option<MetricsDiagnostics>, String> {
    Ok(metrics.diagnostics())
}

#[tauri::command]
pub fn enable_fps_capture(
    metrics: State<'_, MetricsService>,
) -> Result<EnableFpsCaptureResult, String> {
    let result = enable_fps_capture_uac()?;
    if result.ok && result.requires_sign_out {
        metrics.mark_setup_requested();
    }
    Ok(result)
}
