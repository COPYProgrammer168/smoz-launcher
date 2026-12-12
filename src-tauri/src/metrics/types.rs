use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FpsCaptureStatus {
    Ok,
    NeedsSetup,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveGpuInfo {
    pub name: String,
    pub vendor: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub game_id: Option<String>,
    pub session_id: Option<String>,

    pub fps_status: FpsCaptureStatus,
    pub fps_status_message: Option<String>,
    pub fps_current: Option<f32>,
    pub fps_avg: Option<f32>,
    pub fps_1_low: Option<f32>,
    pub fps_01_low: Option<f32>,
    pub frametimes_ms: Vec<f32>,

    pub cpu_total_percent: Option<f32>,
    pub cpu_game_percent: Option<f32>,
    pub cpu_clock_mhz: Option<u64>,
    pub cpu_temp_c: Option<f32>,

    pub ram_used_mb: Option<u64>,
    pub ram_total_mb: Option<u64>,

    pub gpu_util_percent: Option<f32>,
    pub gpu_game_util_percent: Option<f32>,
    pub vram_used_mb: Option<u64>,
    pub vram_total_mb: Option<u64>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_core_clock_mhz: Option<u32>,
    pub gpu_mem_clock_mhz: Option<u32>,
    pub active_gpu: Option<ActiveGpuInfo>,
    pub igpu_warning: bool,

    pub battery_percent: Option<u8>,
    pub battery_charging: Option<bool>,
    pub session_elapsed_seconds: u64,
    pub local_time: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsStatus {
    pub sampling_active: bool,
    pub overlay_enabled: bool,
    pub interval_ms: u64,
    pub fps_status: FpsCaptureStatus,
    pub fps_status_message: Option<String>,
    pub is_elevated: bool,
    pub in_perf_log_users: bool,
    pub requires_sign_out: bool,
    pub sampler_cpu_percent: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnableFpsCaptureResult {
    pub ok: bool,
    pub requires_sign_out: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessDiagnostic {
    pub pid: u32,
    pub name: String,
    pub parent_pid: Option<u32>,
    pub is_root: bool,
    pub is_child: bool,
    pub is_presenting: bool,
    pub is_chosen: bool,
    pub present_count: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresentMonDiagnostic {
    pub bundled: bool,
    pub path: Option<String>,
    pub running: bool,
    pub command: Option<String>,
    pub last_output_line: Option<String>,
    pub stderr: Option<String>,
    pub exit_code: Option<i32>,
    pub status: FpsCaptureStatus,
    pub status_message: Option<String>,
    pub etw_permission_ok: bool,
    pub in_perf_log_users: bool,
    pub is_elevated: bool,
    pub requires_sign_out: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdhCounterDiagnostic {
    pub pid: u32,
    pub luid_high: i32,
    pub luid_low: u32,
    pub engine_type: String,
    pub raw_value: f64,
    pub instance: String,
    pub matched_game: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterDiagnostic {
    pub name: String,
    pub luid_high: i32,
    pub luid_low: u32,
    pub dxgi_index: Option<u32>,
    pub nvml_index: Option<u32>,
    pub nvml_name: Option<String>,
    pub nvml_utilization_percent: Option<f32>,
    pub nvml_vram_used_mb: Option<u64>,
    pub nvml_vram_total_mb: Option<u64>,
    pub nvml_temperature_c: Option<f32>,
    pub is_integrated: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricValueDiagnostic {
    pub raw: Option<String>,
    pub displayed: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsDiagnostics {
    pub updated_at: String,
    pub root_pid: Option<u32>,
    pub root_name: Option<String>,
    pub target_process: Option<String>,
    pub chosen_pid: Option<u32>,
    pub chosen_name: Option<String>,
    pub tracked_processes: Vec<ProcessDiagnostic>,
    pub present_mon: PresentMonDiagnostic,
    pub pdh_collections: u64,
    pub pdh_counters: Vec<PdhCounterDiagnostic>,
    pub adapters: Vec<AdapterDiagnostic>,
    pub fps: MetricValueDiagnostic,
    pub cpu: MetricValueDiagnostic,
    pub cpu_game: MetricValueDiagnostic,
    pub gpu: MetricValueDiagnostic,
    pub gpu_game: MetricValueDiagnostic,
    pub gpu_source: String,
}

pub fn round1(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some((value * 10.0).round() / 10.0)
    } else {
        None
    }
}

pub fn round2(value: f32) -> Option<f32> {
    if value.is_finite() {
        Some((value * 100.0).round() / 100.0)
    } else {
        None
    }
}
