use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};

use crate::commands::sessions as session_db;
use crate::metrics::gpu_telemetry::GpuSampler;
use crate::metrics::presentmon::{
    check_fps_permissions, resolve_presentmon_path, PresentMonRunner,
};
use crate::metrics::system_telemetry::{
    collect_game_pids_with_extra, foreground_window_pid, path_is_in_install_folder,
    process_image_path, process_tree_pids, snapshot_processes, visible_window_pids, SystemSampler,
};
use crate::metrics::types::{
    round2, FpsCaptureStatus, MetricValueDiagnostic, Metrics, MetricsDiagnostics, MetricsStatus,
    PresentMonDiagnostic, ProcessDiagnostic,
};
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
    sampler_cpu: Arc<Mutex<Option<f32>>>,
    diagnostics: Arc<Mutex<Option<MetricsDiagnostics>>>,
    setup_requested: AtomicBool,
    worker: Mutex<Option<WorkerHandle>>,
}

impl Default for MetricsService {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricsService {
    pub fn new() -> Self {
        Self {
            overlay_enabled: Arc::new(AtomicBool::new(false)),
            interval_ms: Arc::new(AtomicU64::new(DEFAULT_INTERVAL_MS)),
            latest: Arc::new(Mutex::new(None)),
            status_snapshot: Arc::new(Mutex::new(base_fps_status(false))),
            sampler_cpu: Arc::new(Mutex::new(None)),
            diagnostics: Arc::new(Mutex::new(None)),
            setup_requested: AtomicBool::new(false),
            worker: Mutex::new(None),
        }
    }

    pub fn mark_setup_requested(&self) {
        self.setup_requested.store(true, Ordering::Relaxed);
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

    pub fn diagnostics(&self) -> Option<MetricsDiagnostics> {
        self.diagnostics.lock().ok().and_then(|g| g.clone())
    }

    pub fn status(&self) -> MetricsStatus {
        let sampling_active = self.worker.lock().map(|w| w.is_some()).unwrap_or(false);
        let overlay_enabled = self.overlay_enabled.load(Ordering::Relaxed);
        let interval_ms = self.interval_ms.load(Ordering::Relaxed);
        let perms = check_fps_permissions();
        let setup_requested = self.setup_requested.load(Ordering::Relaxed);

        let (fps_status, fps_status_message) = if sampling_active {
            self.status_snapshot
                .lock()
                .map(|g| g.clone())
                .unwrap_or((FpsCaptureStatus::Ok, None))
        } else {
            base_fps_status(setup_requested)
        };

        MetricsStatus {
            sampling_active,
            overlay_enabled,
            interval_ms,
            fps_status,
            fps_status_message,
            is_elevated: perms.is_elevated,
            in_perf_log_users: perms.in_perf_log_users,
            requires_sign_out: setup_requested && !perms.can_capture(),
            sampler_cpu_percent: if sampling_active {
                self.sampler_cpu.lock().ok().and_then(|g| *g)
            } else {
                None
            },
        }
    }

    /// Starts the single sampling thread while a game session is active and
    /// the overlay is enabled. Session liveness belongs to the monitor, which
    /// lets the sampler survive launcher -> game handoffs and stop promptly
    /// when the real game exits.
    pub fn sync_lifecycle(&self, app: &AppHandle) {
        let overlay_on = self.overlay_enabled.load(Ordering::Relaxed);
        let should_run = overlay_on && pick_active_session(app, None).is_some();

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
                let sampler_cpu_clone = Arc::clone(&self.sampler_cpu);
                let diagnostics_clone = Arc::clone(&self.diagnostics);
                let setup_requested_clone = self.setup_requested.load(Ordering::Relaxed);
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
                            sampler_cpu_clone,
                            diagnostics_clone,
                            setup_requested_clone,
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
        if let Ok(mut diag) = self.diagnostics.lock() {
            *diag = None;
        }
    }
}

impl Drop for MetricsService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn base_fps_status(setup_requested: bool) -> (FpsCaptureStatus, Option<String>) {
    let perms = check_fps_permissions();
    if !perms.can_capture() {
        let message = if setup_requested {
            "Performance Log Users membership was granted. Sign out of Windows and sign back in to activate FPS capture."
        } else {
            "FPS capture requires Performance Log Users group membership or administrator rights."
        };
        return (FpsCaptureStatus::NeedsSetup, Some(message.into()));
    }
    if resolve_presentmon_path().is_none() {
        return (
            FpsCaptureStatus::Failed,
            Some("PresentMon sidecar binary is missing from this installation.".into()),
        );
    }
    (FpsCaptureStatus::Ok, None)
}

fn stop_and_join(handle: WorkerHandle) {
    let (lock, cvar) = &*handle.stop_signal;
    if let Ok(mut stopped) = lock.lock() {
        *stopped = true;
        cvar.notify_all();
    }
    let _ = handle.join.join();
}

fn pick_active_session(app: &AppHandle, preferred_game_id: Option<&str>) -> Option<TrackedGame> {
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
    sampler_cpu_slot: Arc<Mutex<Option<f32>>>,
    diagnostics_slot: Arc<Mutex<Option<MetricsDiagnostics>>>,
    setup_requested: bool,
) {
    let mut sys_sampler = SystemSampler::new();
    let mut gpu_sampler = GpuSampler::new();
    let mut presentmon: Option<PresentMonRunner> = None;

    let mut active_game_id: Option<String> = None;
    let mut last_sys_sample_at: Option<Instant> = None;
    let mut cached_game_pids = std::collections::HashSet::new();
    let mut last_sys = crate::metrics::system_telemetry::SystemSample::default();
    let mut last_gpu = crate::metrics::gpu_telemetry::GpuSample::default();
    let mut last_snap = std::collections::HashMap::new();
    let mut last_emitted: Option<Metrics> = None;
    let mut last_thread_cpu = thread_cpu_seconds();
    let mut last_thread_at = Instant::now();
    // Re-evaluate which process is the real game every few seconds.
    let mut last_tree_at: Option<Instant> = None;
    // PIDs discovered from PresentMon output that belong to the game but are
    // not (yet) part of the launcher's process tree.
    let mut extra_pids: Vec<u32> = Vec::new();
    // PID chosen as the presenting game process.
    let mut chosen_pid: Option<u32> = None;
    // Backoff for restarting a PresentMon sidecar that keeps dying.
    let mut pm_restart_at: Option<Instant> = None;
    let mut pm_restart_attempts: u32 = 0;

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

        if switched_game {
            active_game_id = Some(track.game_id.clone());
            gpu_sampler.reset_active();
            last_sys_sample_at = None;
            cached_game_pids.clear();
            last_tree_at = None;
            extra_pids.clear();
            chosen_pid = None;
            pm_restart_at = None;
            pm_restart_attempts = 0;
        }

        let now = Instant::now();

        // Start (or restart) the PresentMon sidecar. It is intentionally run
        // without a process-name filter, so it can see the real game process
        // even when a launcher/stub started it as a child.
        let restart_due = pm_restart_at.map(|at| now >= at).unwrap_or(true);
        let should_start_pm = match presentmon.as_ref() {
            None => true,
            Some(pm) => pm.needs_restart() && restart_due,
        };
        if should_start_pm {
            if let Some(mut old) = presentmon.take() {
                old.stop();
            }
            let pm = PresentMonRunner::start();
            // If the sidecar dies on its own (another ETW session stopped it,
            // AV interference), retry with an exponential backoff instead of
            // leaving FPS silently unavailable forever.
            if pm.needs_restart() {
                pm_restart_attempts = pm_restart_attempts.saturating_add(1);
                let delay = Duration::from_secs(2u64.pow(pm_restart_attempts.min(4)));
                pm_restart_at = Some(now + delay);
            } else {
                pm_restart_at = None;
            }
            presentmon = Some(pm);
        }
        let sys_interval = Duration::from_millis(
            interval_ms
                .load(Ordering::Relaxed)
                .clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS),
        );
        let due_sys = last_sys_sample_at
            .map(|t| now.saturating_duration_since(t) >= sys_interval)
            .unwrap_or(true);

        // Re-evaluate the process tree every 2 s even when the system sampling
        // interval is longer, so launcher -> real-game handoffs are picked up.
        let tree_due = last_tree_at
            .map(|t| now.saturating_duration_since(t) >= Duration::from_secs(2))
            .unwrap_or(true);

        if due_sys || tree_due {
            let snap = snapshot_processes();

            // Adopt presenting PIDs that PresentMon reports inside the game's
            // install folder (or its immediate non-shared parent), even if the
            // launcher's process tree never saw them. This covers launchers
            // such as Naraka's `tool\LootHoarder.exe` -> `program\...`.
            if let Some(pm) = presentmon.as_ref() {
                for (&pid, name) in &pm.application_names {
                    if pid == std::process::id()
                        || track.baseline.contains(&pid)
                        || !snap.contains_key(&pid)
                    {
                        continue;
                    }
                    let in_folder = process_image_path(pid)
                        .map(|path| path_is_in_install_folder(&path, &track.install_folder))
                        .unwrap_or(false);
                    let name_matches = name.eq_ignore_ascii_case(&track.exe_name)
                        || track
                            .watch_process
                            .as_deref()
                            .map(|w| {
                                let w = w.rsplit('\\').next().unwrap_or(w);
                                name.eq_ignore_ascii_case(w)
                            })
                            .unwrap_or(false);
                    if (in_folder || name_matches) && !extra_pids.contains(&pid) {
                        extra_pids.push(pid);
                    }
                }
            }

            // A game window can exist before the game presents a single frame
            // (loading screens), after the launcher root has exited, and while
            // another app such as a terminal is focused. Scan every visible
            // top-level window and adopt the one whose image lives in the
            // game's install folder or whose name matches the configured game.
            let mut window_game_pid = None;
            for pid in visible_window_pids() {
                if pid == std::process::id()
                    || track.baseline.contains(&pid)
                    || !snap.contains_key(&pid)
                {
                    continue;
                }
                let in_folder = process_image_path(pid)
                    .map(|path| path_is_in_install_folder(&path, &track.install_folder))
                    .unwrap_or(false);
                let name = snap
                    .get(&pid)
                    .map(|(_, name)| name.as_str())
                    .unwrap_or_default();
                let name_matches = name.eq_ignore_ascii_case(&track.exe_name)
                    || track
                        .watch_process
                        .as_deref()
                        .map(|w| {
                            let w = w.rsplit('\\').next().unwrap_or(w);
                            name.eq_ignore_ascii_case(w)
                        })
                        .unwrap_or(false);
                if in_folder || name_matches {
                    window_game_pid = Some(pid);
                    if !extra_pids.contains(&pid) {
                        extra_pids.push(pid);
                    }
                    break;
                }
            }

            let mut tree_pids = collect_game_pids_with_extra(&track, &snap, &extra_pids);
            if track
                .watch_process
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            {
                // A watched game is tracked by its real process tree only; the
                // launcher root and its helpers must not be chosen as the game.
                tree_pids = crate::commands::launch::watch_alive(&track, &snap)
                    .map(|pid| process_tree_pids(pid, &snap))
                    .unwrap_or_default();
            }
            // Keep extras only while alive; their presence in the tree is the
            // authority once the game process is found.
            extra_pids.retain(|pid| tree_pids.contains(pid));
            let window_game_pid = window_game_pid.filter(|pid| tree_pids.contains(pid));

            // Prefer the focused game process so a launcher/stub is replaced
            // as soon as the real game window appears. Once a non-root game
            // PID is chosen, keep it while it is alive so alt-tabbing does not
            // switch FPS to a browser or terminal.
            let foreground_pid = foreground_window_pid().filter(|pid| tree_pids.contains(pid));
            let presenting = presentmon.as_ref().map(|pm| &pm.present_counts);
            let tree_presenter = presenting.and_then(|counts| {
                counts
                    .iter()
                    .filter(|(pid, _)| tree_pids.contains(*pid))
                    .max_by_key(|(_, count)| **count)
                    .map(|(pid, _)| *pid)
            });
            // Frames in the last couple of seconds are a much better signal
            // than a window: anti-cheat helpers and launchers often own the
            // foreground window without presenting anything.
            let recent_counts = presentmon
                .as_ref()
                .map(|pm| pm.recent_frame_counts(now, Duration::from_secs(2)))
                .unwrap_or_default();
            let chosen_count = chosen_pid
                .and_then(|pid| recent_counts.get(&pid).copied())
                .unwrap_or(0);
            let best_recent = recent_counts
                .iter()
                .filter(|(pid, _)| tree_pids.contains(pid))
                .max_by_key(|(pid, count)| (**count, foreground_pid == Some(**pid)))
                .map(|(pid, count)| (*pid, *count));
            let chosen_alive = chosen_pid
                .map(|pid| snap.contains_key(&pid))
                .unwrap_or(false);
            let chosen_is_root = chosen_pid.is_some() && chosen_pid == track.root_pid;

            if let Some(pid) = chosen_pid {
                if !chosen_alive {
                    // The chosen process exited. A launcher root commonly exits
                    // right after starting the real game, so hand over to a
                    // verified game window or a new process that is already
                    // presenting frames. If neither exists, keep the dead PID
                    // so the monitor ends the session instead of falling back
                    // to a launcher that is still open.
                    let successor = best_recent
                        .map(|(best, _)| best)
                        .filter(|best| *best != pid && snap.contains_key(best))
                        .or_else(|| window_game_pid.filter(|game| *game != pid));
                    if let Some(successor) = successor {
                        chosen_pid = Some(successor);
                    }
                } else if let Some((best, _)) =
                    best_recent.filter(|(best, count)| *best != pid && *count > chosen_count)
                {
                    // A higher-presenting game process took over (for example
                    // Naraka's anti-cheat window appeared before the game).
                    chosen_pid = Some(best);
                } else if chosen_is_root {
                    // A launcher root may keep the session alive, but a new
                    // game window should take over FPS.
                    if let Some(game) = window_game_pid
                        .or(foreground_pid)
                        .filter(|pid| Some(*pid) != chosen_pid)
                    {
                        chosen_pid = Some(game);
                    }
                } else if chosen_count == 0 {
                    if let Some(game) = window_game_pid
                        .or(foreground_pid)
                        .filter(|pid| Some(*pid) != chosen_pid)
                    {
                        chosen_pid = Some(game);
                    }
                }
            } else {
                chosen_pid = best_recent
                    .map(|(pid, _)| pid)
                    .or(window_game_pid)
                    .or(foreground_pid)
                    .or(tree_presenter)
                    .or_else(|| track.root_pid.filter(|pid| tree_pids.contains(pid)))
                    .or_else(|| tree_pids.iter().copied().min());
            }

            // Publish the real game's process tree for the session monitor and
            // overlay window tracking. Dead chosen PIDs stay in the set until
            // the monitor's grace period ends the session.
            if let Some(pid) = chosen_pid {
                let liveness_pids = process_tree_pids(pid, &snap);
                if !liveness_pids.is_empty() {
                    if let Ok(mut running) = app.state::<AppState>().running.lock() {
                        if let Some(tracked) = running.get_mut(&track.game_id) {
                            tracked.game_pids = liveness_pids;
                            tracked.game_primary_pid = Some(pid);
                            if snap.contains_key(&pid) {
                                tracked.game_seen = true;
                                tracked.last_game_seen = now;
                            }
                        }
                    }
                }
            }

            cached_game_pids = tree_pids;
            last_snap = snap;
            if due_sys {
                last_sys = sys_sampler.sample(&cached_game_pids);
                last_gpu = gpu_sampler.sample(&cached_game_pids);
                last_sys_sample_at = Some(now);
            }
            last_tree_at = Some(now);
        }

        // Poll PresentMon (~4Hz). Frames are attributed to the chosen PID.
        let allowed_pids = if cached_game_pids.is_empty() {
            None
        } else {
            Some(&cached_game_pids)
        };
        let (fps_snap, fps_status, fps_msg) = if let Some(pm) = presentmon.as_mut() {
            let _ = pm.poll(allowed_pids, now);
            let snap = pm.snapshot_for(chosen_pid, now);
            // A sidecar that is alive and producing frames is healthy; forget
            // any earlier crash backoff.
            if pm.is_running() && !pm.present_counts.is_empty() {
                pm_restart_attempts = 0;
                pm_restart_at = None;
            }
            (snap, pm.status, pm.status_message.clone())
        } else {
            (Default::default(), FpsCaptureStatus::Failed, None)
        };

        // Surface a clear reason instead of a silent "N/A".
        let fps_msg = if fps_snap.fps_current.is_none() && fps_status == FpsCaptureStatus::Ok {
            Some(match chosen_pid {
                Some(_) => "Waiting for the game to present frames...".to_string(),
                None => "No presenting game process detected yet.".to_string(),
            })
        } else {
            fps_msg
        };

        if let Ok(mut st) = status_slot.lock() {
            *st = (fps_status, fps_msg.clone());
        }

        let metrics = Metrics {
            game_id: Some(track.game_id.clone()),
            session_id: Some(track.session_id.clone()),
            fps_status,
            fps_status_message: fps_msg.clone(),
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

        let perms = check_fps_permissions();
        let present_counts = presentmon.as_ref().map(|pm| &pm.present_counts);

        let mut diagnostic_pids: Vec<u32> = cached_game_pids.iter().copied().collect();
        // Also surface high-volume presenters that are NOT in the game tree,
        // so diagnostics reveal a missed process (e.g. a re-parented game).
        if let Some(counts) = present_counts {
            let mut others: Vec<(u32, u64)> = counts
                .iter()
                .filter(|(pid, _)| **pid != std::process::id() && !cached_game_pids.contains(*pid))
                .map(|(pid, count)| (*pid, *count))
                .collect();
            others.sort_unstable_by(|a, b| b.1.cmp(&a.1));
            diagnostic_pids.extend(others.into_iter().take(5).map(|(pid, _)| pid));
        }
        if let Some(root) = track.root_pid {
            if !diagnostic_pids.contains(&root) {
                diagnostic_pids.push(root);
            }
        }
        diagnostic_pids.sort_unstable();
        diagnostic_pids.dedup();

        let tracked_processes: Vec<ProcessDiagnostic> = diagnostic_pids
            .into_iter()
            .map(|pid| {
                let (parent_pid, name) = last_snap
                    .get(&pid)
                    .cloned()
                    .unwrap_or((0, "unknown".to_string()));
                ProcessDiagnostic {
                    pid,
                    name,
                    parent_pid: (parent_pid != 0).then_some(parent_pid),
                    is_root: Some(pid) == track.root_pid,
                    is_child: cached_game_pids.contains(&pid) && Some(pid) != track.root_pid,
                    is_presenting: present_counts
                        .map(|counts| counts.get(&pid).copied().unwrap_or(0) > 0)
                        .unwrap_or(false),
                    is_chosen: Some(pid) == chosen_pid,
                    present_count: present_counts
                        .and_then(|counts| counts.get(&pid).copied())
                        .unwrap_or(0),
                }
            })
            .collect();

        let present_mon_diagnostic = if let Some(pm) = presentmon.as_ref() {
            pm.diagnostics(perms, setup_requested)
        } else {
            let path = resolve_presentmon_path().map(|p| p.to_string_lossy().to_string());
            PresentMonDiagnostic {
                bundled: path.is_some(),
                path,
                running: false,
                command: None,
                last_output_line: None,
                stderr: None,
                exit_code: None,
                status: fps_status,
                status_message: fps_msg.clone(),
                etw_permission_ok: perms.can_capture(),
                in_perf_log_users: perms.in_perf_log_users,
                is_elevated: perms.is_elevated,
                requires_sign_out: setup_requested,
            }
        };

        let fmt_opt = |value: Option<f32>| value.map(|v| format!("{v:.1}"));
        let diagnostics = MetricsDiagnostics {
            updated_at: chrono::Local::now().format("%H:%M:%S").to_string(),
            root_pid: track.root_pid,
            root_name: track
                .root_pid
                .and_then(|pid| last_snap.get(&pid))
                .map(|(_, name)| name.clone()),
            target_process: Some(desired_proc.clone()),
            chosen_pid,
            chosen_name: chosen_pid
                .and_then(|pid| last_snap.get(&pid))
                .map(|(_, name)| name.clone()),
            tracked_processes,
            present_mon: present_mon_diagnostic,
            pdh_collections: last_gpu.pdh_collections,
            pdh_counters: last_gpu.pdh_counters.clone(),
            adapters: last_gpu.adapters.clone(),
            fps: MetricValueDiagnostic {
                raw: fmt_opt(fps_snap.fps_current),
                displayed: fmt_opt(metrics.fps_current),
                source: format!(
                    "PresentMon; status={fps_status:?}; {}",
                    fps_msg.clone().unwrap_or_else(|| "no message".into())
                ),
            },
            cpu: MetricValueDiagnostic {
                raw: fmt_opt(last_sys.cpu_total_percent),
                displayed: fmt_opt(metrics.cpu_total_percent),
                source: "GetSystemTimes delta (system-wide, Task Manager definition)".into(),
            },
            cpu_game: MetricValueDiagnostic {
                raw: fmt_opt(last_sys.cpu_game_percent),
                displayed: fmt_opt(metrics.cpu_game_percent),
                source: "game process tree CPU / logical cores".into(),
            },
            gpu: MetricValueDiagnostic {
                raw: fmt_opt(last_gpu.gpu_util_percent),
                displayed: fmt_opt(metrics.gpu_util_percent.or(metrics.gpu_game_util_percent)),
                source: format!(
                    "{}; game={:?}; adapter={:?}",
                    last_gpu.gpu_source,
                    fmt_opt(last_gpu.gpu_game_util_percent),
                    fmt_opt(last_gpu.gpu_util_percent)
                ),
            },
            gpu_game: MetricValueDiagnostic {
                raw: fmt_opt(last_gpu.gpu_game_util_percent),
                displayed: fmt_opt(metrics.gpu_game_util_percent),
                source: "PDH GPU Engine counters for tracked PIDs".into(),
            },
            gpu_source: last_gpu.gpu_source.clone(),
        };

        if let Ok(mut slot) = diagnostics_slot.lock() {
            *slot = Some(diagnostics);
        }

        if let Ok(mut slot) = latest_slot.lock() {
            *slot = Some(metrics.clone());
        }

        if last_emitted.as_ref() != Some(&metrics) {
            let _ = app.emit_to("overlay", METRICS_EVENT, &metrics);
            let _ = app.emit_to("main", METRICS_EVENT, &metrics);
            last_emitted = Some(metrics);
        }

        let now_cpu = thread_cpu_seconds();
        if let (Some(prev), Some(cur)) = (last_thread_cpu, now_cpu) {
            let elapsed = now.saturating_duration_since(last_thread_at).as_secs_f64();
            if elapsed >= 0.2 {
                let cores = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1) as f64;
                let pct = ((cur - prev).max(0.0) / elapsed / cores * 100.0) as f32;
                if let Ok(mut slot) = sampler_cpu_slot.lock() {
                    *slot = round2(pct.clamp(0.0, 100.0));
                }
            }
        }
        last_thread_cpu = now_cpu;
        last_thread_at = Instant::now();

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
    if let Ok(mut slot) = sampler_cpu_slot.lock() {
        *slot = None;
    }
    if let Ok(mut slot) = diagnostics_slot.lock() {
        *slot = None;
    }
}

#[cfg(windows)]
fn thread_cpu_seconds() -> Option<f64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
        .ok()?;
    }
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64;
    Some((ticks(kernel) + ticks(user)) / 10_000_000.0)
}

#[cfg(not(windows))]
fn thread_cpu_seconds() -> Option<f64> {
    None
}
