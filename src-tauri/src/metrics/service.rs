use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::commands::sessions as session_db;
use crate::metrics::gpu_telemetry::GpuSampler;
use crate::metrics::presentmon::{check_fps_permissions, PresentMonRunner};
use crate::metrics::system_telemetry::{collect_game_pids, snapshot_processes, SystemSampler};
use crate::metrics::types::{FpsCaptureStatus, Metrics, MetricsStatus};
use crate::state::{AppState, TrackedGame};

const DEFAULT_INTERVAL_MS: u64 = 1000;
const MIN_INTERVAL_MS: u64 = 250;
const MAX_INTERVAL_MS: u64 = 10_000;
const FPS_TICK_MS: u64 = 250;

pub const METRICS_EVENT: &str = "performance-metrics";

struct WorkerHandle {
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    join: JoinHandle<()>,
}

pub struct MetricsService {
    overlay_enabled: Arc<AtomicBool>,
    interval_ms: Arc<AtomicU64>,
    latest: Arc<Mutex<Option<Metrics>>>,
    status_snapshot: Arc<Mutex<(FpsCaptureStatus, Option<String>)>>,
    worker: Mutex<Option<WorkerHandle>>,
}

impl Default for MetricsService {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsService {
    pub fn new() -> Self {
        let perms = check_fps_permissions();
        let initial_status = if perms.can_capture() {
            (FpsCaptureStatus::Ok, None)
        } else {
            (
                FpsCaptureStatus::NeedsSetup,
                Some(
                    "FPS capture requires Performance Log Users group membership or administrator rights."
                        .into(),
                ),
            )
        };

        Self {
            overlay_enabled: Arc::new(AtomicBool::new(false)),
            interval_ms: Arc::new(AtomicU64::new(DEFAULT_INTERVAL_MS)),
            latest: Arc::new(Mutex::new(None)),
            status_snapshot: Arc::new(Mutex::new(initial_status)),
            worker: Mutex::new(None),
        }
    }

    pub fn set_overlay_enabled(&self, enabled: bool, app: &AppHandle) {
        self.overlay_enabled.store(enabled, Ordering::Relaxed);
        self.sync_lifecycle(app);
    }

    pub fn set_interval_ms(&self, interval_ms: u64) -> u64 {
        let clamped = interval_ms.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
        self.interval_ms.store(clamped, Ordering::Relaxed);
        clamped
    }

    pub fn latest_metrics(&self) -> Option<Metrics> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }

    pub fn status(&self) -> MetricsStatus {
        let sampling_active = self.worker.lock().map(|w| w.is_some()).unwrap_or(false);
        let overlay_enabled = self.overlay_enabled.load(Ordering::Relaxed);
        let interval_ms = self.interval_ms.load(Ordering::Relaxed);
        let perms = check_fps_permissions();

        let (fps_status, fps_status_message) = if sampling_active {
            self.status_snapshot
                .lock()
                .map(|g| g.clone())
                .unwrap_or((FpsCaptureStatus::Ok, None))
        } else if perms.can_capture() {
            (FpsCaptureStatus::Ok, None)
        } else {
            (
                FpsCaptureStatus::NeedsSetup,
                Some(
                    "FPS capture requires Performance Log Users group membership or administrator rights."
                        .into(),
                ),
            )
        };

        MetricsStatus {
            sampling_active,
            overlay_enabled,
            interval_ms,
            fps_status,
            fps_status_message,
            is_elevated: perms.is_elevated,
            in_perf_log_users: perms.in_perf_log_users,
        }
    }

    /// Starts the single sampling thread iff a game session is active AND
    /// the overlay is enabled; stops and joins it completely otherwise.
    pub fn sync_lifecycle(&self, app: &AppHandle) {
        let overlay_on = self.overlay_enabled.load(Ordering::Relaxed);
        let has_session = if overlay_on {
            app.state::<AppState>()
                .running
                .lock()
                .map(|m| !m.is_empty())
                .unwrap_or(false)
        } else {
            false
        };
        let should_run = overlay_on && has_session;

        let mut to_join: Option<WorkerHandle> = None;

        {
            let Ok(mut guard) = self.worker.lock() else {
                return;
            };

            // Reap finished thread if it exited on its own (e.g. last game ended).
            if let Some(existing) = guard.as_ref() {
                if existing.join.is_finished() {
                    to_join = guard.take();
                }
            }

            if should_run && guard.is_none() {
                let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));
                let stop_clone = Arc::clone(&stop_signal);
                let overlay_clone = Arc::clone(&self.overlay_enabled);
                let interval_clone = Arc::clone(&self.interval_ms);
                let latest_clone = Arc::clone(&self.latest);
                let status_clone = Arc::clone(&self.status_snapshot);
                let app_clone = app.clone();

                let join = std::thread::Builder::new()
                    .name("smoz-metrics-sampler".into())
                    .spawn(move || {
                        run_sampling_loop(
                            app_clone,
                            stop_clone,
                            overlay_clone,
                            interval_clone,
                            latest_clone,
                            status_clone,
                        );
                    })
                    .expect("failed to spawn metrics sampling thread");

                *guard = Some(WorkerHandle { stop_signal, join });
            } else if !should_run && guard.is_some() {
                to_join = guard.take();
            }
        }

        if let Some(handle) = to_join {
            stop_and_join(handle);
        }
    }

    pub fn shutdown(&self) {
        self.overlay_enabled.store(false, Ordering::Relaxed);
        let handle = self.worker.lock().ok().and_then(|mut g| g.take());
        if let Some(h) = handle {
            stop_and_join(h);
        }
        if let Ok(mut latest) = self.latest.lock() {
            *latest = None;
        }
    }
}

impl Drop for MetricsService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn stop_and_join(handle: WorkerHandle) {
    let (lock, cvar) = &*handle.stop_signal;
    if let Ok(mut stopped) = lock.lock() {
        *stopped = true;
        cvar.notify_all();
    }
    let _ = handle.join.join();
}

fn pick_active_session(
    app: &AppHandle,
    preferred_game_id: Option<&str>,
) -> Option<TrackedGame> {
    let state = app.state::<AppState>();
    let running = state.running.lock().ok()?;
    if running.is_empty() {
        return None;
    }
    if let Some(id) = preferred_game_id {
        if let Some(track) = running.get(id) {
            return Some(track.clone());
        }
    }
    running
        .values()
        .max_by(|a, b| a.started_at.cmp(&b.started_at))
        .cloned()
}

fn target_process_name(track: &TrackedGame) -> String {
    track
        .watch_process
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|w| w.rsplit('\\').next().unwrap_or(w))
        .unwrap_or(&track.exe_name)
        .to_string()
}

fn run_sampling_loop(
    app: AppHandle,
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    overlay_enabled: Arc<AtomicBool>,
    interval_ms: Arc<AtomicU64>,
    latest_slot: Arc<Mutex<Option<Metrics>>>,
    status_slot: Arc<Mutex<(FpsCaptureStatus, Option<String>)>>,
) {
    let mut sys_sampler = SystemSampler::new();
    let mut gpu_sampler = GpuSampler::new();
    let mut presentmon: Option<PresentMonRunner> = None;

    let mut active_game_id: Option<String> = None;
    let mut last_sys_sample_at: Option<Instant> = None;
    let mut cached_game_pids = std::collections::HashSet::new();
    let mut last_sys = crate::metrics::system_telemetry::SystemSample::default();
    let mut last_gpu = crate::metrics::gpu_telemetry::GpuSample::default();
    let mut last_emitted: Option<Metrics> = None;

    let (stop_lock, cvar) = &*stop_signal;

    loop {
        if !overlay_enabled.load(Ordering::Relaxed) {
            break;
        }
        if stop_lock.lock().map(|g| *g).unwrap_or(true) {
            break;
        }

        let Some(track) = pick_active_session(&app, active_game_id.as_deref()) else {
            break;
        };

        let switched_game = active_game_id.as_deref() != Some(track.game_id.as_str());
        let desired_proc = target_process_name(&track);
        let switched_proc = presentmon
            .as_ref()
            .map(|pm| !pm.target_process().eq_ignore_ascii_case(&desired_proc))
            .unwrap_or(true);

        if switched_game {
            active_game_id = Some(track.game_id.clone());
            gpu_sampler.reset_active();
            last_sys_sample_at = None;
            cached_game_pids.clear();
        }
        if switched_game || switched_proc {
            if let Some(mut old) = presentmon.take() {
                old.stop();
            }
            presentmon = Some(PresentMonRunner::start(&desired_proc));
        }

        let now = Instant::now();
        let sys_interval = Duration::from_millis(
            interval_ms
                .load(Ordering::Relaxed)
                .clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS),
        );
        let due_sys = last_sys_sample_at
            .map(|t| now.saturating_duration_since(t) >= sys_interval)
            .unwrap_or(true);

        if due_sys {
            let snap = snapshot_processes();
            cached_game_pids = collect_game_pids(&track, &snap);
            last_sys = sys_sampler.sample(&cached_game_pids);
            last_gpu = gpu_sampler.sample(&cached_game_pids);
            last_sys_sample_at = Some(now);
        }

        // Poll PresentMon (~4Hz)
        let allowed_pids = if cached_game_pids.is_empty() {
            None
        } else {
            Some(&cached_game_pids)
        };
        let (fps_snap, fps_status, fps_msg) = if let Some(pm) = presentmon.as_mut() {
            let f = pm.poll(allowed_pids, now);
            (f, pm.status, pm.status_message.clone())
        } else {
            (Default::default(), FpsCaptureStatus::Failed, None)
        };

        if let Ok(mut st) = status_slot.lock() {
            *st = (fps_status, fps_msg.clone());
        }

        let metrics = Metrics {
            game_id: Some(track.game_id.clone()),
            session_id: Some(track.session_id.clone()),
            fps_status,
            fps_status_message: fps_msg,
            fps_current: fps_snap.fps_current,
            fps_avg: fps_snap.fps_avg,
            fps_1_low: fps_snap.fps_1_low,
            fps_01_low: fps_snap.fps_01_low,
            frametimes_ms: fps_snap.frametimes_ms,
            cpu_total_percent: last_sys.cpu_total_percent,
            cpu_game_percent: last_sys.cpu_game_percent,
            cpu_clock_mhz: last_sys.cpu_clock_mhz,
            cpu_temp_c: None,
            ram_used_mb: last_sys.ram_used_mb,
            ram_total_mb: last_sys.ram_total_mb,
            gpu_util_percent: last_gpu.gpu_util_percent,
            gpu_game_util_percent: last_gpu.gpu_game_util_percent,
            vram_used_mb: last_gpu.vram_used_mb,
            vram_total_mb: last_gpu.vram_total_mb,
            gpu_temp_c: last_gpu.gpu_temp_c,
            gpu_power_w: last_gpu.gpu_power_w,
            gpu_core_clock_mhz: last_gpu.gpu_core_clock_mhz,
            gpu_mem_clock_mhz: last_gpu.gpu_mem_clock_mhz,
            active_gpu: last_gpu.active_gpu.clone(),
            igpu_warning: last_gpu.igpu_warning,
            battery_percent: last_sys.battery_percent,
            battery_charging: last_sys.battery_charging,
            session_elapsed_seconds: session_db::elapsed_seconds(&track.started_at).max(0) as u64,
            local_time: chrono::Local::now().format("%H:%M:%S").to_string(),
        };

        if let Ok(mut slot) = latest_slot.lock() {
            *slot = Some(metrics.clone());
        }

        if last_emitted.as_ref() != Some(&metrics) {
            let _ = app.emit_to("overlay", METRICS_EVENT, &metrics);
            let _ = app.emit_to("main", METRICS_EVENT, &metrics);
            last_emitted = Some(metrics);
        }

        let tick_ms = FPS_TICK_MS.min(sys_interval.as_millis() as u64);
        if let Ok(guard) = stop_lock.lock() {
            if *guard {
                break;
            }
            let (guard_after, _) = cvar
                .wait_timeout(guard, Duration::from_millis(tick_ms))
                .unwrap_or_else(|e| e.into_inner());
            if *guard_after {
                break;
            }
        }
    }

    if let Some(mut pm) = presentmon {
        pm.stop();
    }
    if let Ok(mut slot) = latest_slot.lock() {
        *slot = None;
    }
}
