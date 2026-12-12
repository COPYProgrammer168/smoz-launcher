use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use smoz_launcher_lib::metrics::gpu_telemetry::GpuSampler;
use smoz_launcher_lib::metrics::presentmon::{check_fps_permissions, PresentMonRunner};
use smoz_launcher_lib::metrics::system_telemetry::{
    collect_game_pids, snapshot_processes, SystemSampler,
};
use smoz_launcher_lib::metrics::types::Metrics;
use smoz_launcher_lib::state::TrackedGame;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: metrics_probe <exe_path_or_pid> [duration_secs] [watch_process]");
        std::process::exit(2);
    }

    let target_arg = &args[1];
    let duration_secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60);
    let watch_process: Option<String> = args.get(3).cloned();

    let (mut child_opt, root_pid, exe_name) = if let Ok(pid) = target_arg.parse::<u32>() {
        let snap = snapshot_processes();
        let name = snap
            .get(&pid)
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| "game.exe".to_string());
        (None, Some(pid), name)
    } else {
        let path = Path::new(target_arg);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("game.exe")
            .to_string();
        let mut cmd = Command::new(path);
        if let Some(dir) = path.parent() {
            cmd.current_dir(dir);
        }
        let child = cmd.spawn().expect("failed to launch target executable");
        let pid = child.id();
        (Some(child), Some(pid), name)
    };

    let target_proc_name = watch_process.clone().unwrap_or_else(|| exe_name.clone());
    let mut tracked_pids = HashSet::new();
    if let Some(pid) = root_pid {
        tracked_pids.insert(pid);
    }

    let track = TrackedGame {
        game_id: "probe".into(),
        session_id: "probe-session".into(),
        game_name: "Probe".into(),
        root_pid,
        job_handle: None,
        exe_name: exe_name.clone(),
        watch_process,
        baseline: HashSet::new(),
        install_folder: String::new(),
        auto_record: false,
        auto_record_started: false,
        started_at: chrono::Utc::now().to_rfc3339(),
        last_heartbeat: Instant::now(),
        game_seen: true,
        last_game_seen: Instant::now(),
        watch_seen: false,
        tracked_pids,
        game_pids: HashSet::new(),
        game_primary_pid: None,
    };

    let perms = check_fps_permissions();
    println!(
        "[probe] target={} pid={:?} duration={}s elevated={} perf_log_users={}",
        target_proc_name, root_pid, duration_secs, perms.is_elevated, perms.in_perf_log_users
    );

    let mut sys_sampler = SystemSampler::new();
    let mut gpu_sampler = GpuSampler::new();
    let mut presentmon = PresentMonRunner::start();

    // Measure the probe's own CPU overhead via sysinfo (after refreshing CPU list)
    // and Win32 GetProcessTimes for exact Task-Manager-equivalent CPU%.
    let self_pid = Pid::from_u32(std::process::id());
    let mut self_sys = System::new().ok();
    if let Some(s) = self_sys.as_mut() {
        s.refresh_cpu_specifics(sysinfo::CpuRefreshKind::nothing().with_usage());
    }
    let mut self_cpu_samples: Vec<f32> = Vec::new();
    let cpu_count = self_sys
        .as_ref()
        .map(|s| s.cpus().len().max(1) as f32)
        .unwrap_or(1.0);
    let proc_cpu_start = current_process_cpu_time();

    let start = Instant::now();
    let mut last_sys_at: Option<Instant> = None;
    let mut game_pids = HashSet::new();
    let mut last_sys;
    let mut last_gpu;
    let mut sample_wall_ms: Vec<f64> = Vec::new();

    while start.elapsed() < Duration::from_secs(duration_secs) {
        let now = Instant::now();
        let due_sys = last_sys_at
            .map(|t| now.saturating_duration_since(t) >= Duration::from_secs(1))
            .unwrap_or(true);

        if due_sys {
            let t0 = Instant::now();
            let snap = snapshot_processes();
            game_pids = collect_game_pids(&track, &snap);

            if game_pids.is_empty() && start.elapsed() > Duration::from_secs(3) {
                println!("[probe] target process exited.");
                break;
            }

            last_sys = sys_sampler.sample(&game_pids);
            last_gpu = gpu_sampler.sample(&game_pids);
            sample_wall_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            last_sys_at = Some(now);

            let allowed = if game_pids.is_empty() {
                None
            } else {
                Some(&game_pids)
            };
            let _ = presentmon.poll(allowed, now);
            // Attribute FPS to the game process PresentMon shows the most
            // presents for inside the tracked tree.
            let chosen_pid = presentmon
                .present_counts
                .iter()
                .filter(|(pid, _)| game_pids.contains(*pid))
                .max_by_key(|(_, count)| **count)
                .map(|(pid, _)| *pid);
            let fps = presentmon.snapshot_for(chosen_pid, now);

            if let Some(s) = self_sys.as_mut() {
                s.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&[self_pid]),
                    false,
                    ProcessRefreshKind::nothing().with_cpu(),
                );
                if let Some(p) = s.process(self_pid) {
                    self_cpu_samples.push(p.cpu_usage() / cpu_count);
                }
            }

            let metrics = Metrics {
                game_id: Some(track.game_id.clone()),
                session_id: Some(track.session_id.clone()),
                fps_status: presentmon.status,
                fps_status_message: presentmon.status_message.clone(),
                fps_current: fps.fps_current,
                fps_avg: fps.fps_avg,
                fps_1_low: fps.fps_1_low,
                fps_01_low: fps.fps_01_low,
                frametimes_ms: fps.frametimes_ms,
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
                session_elapsed_seconds: start.elapsed().as_secs(),
                local_time: chrono::Local::now().format("%H:%M:%S").to_string(),
            };

            println!(
                "[{:>2}s] time={} pids={:?} fps={:?} avg={:?} 1%={:?} 0.1%={:?} ft_len={} status={:?} | cpu_tot={:?}% cpu_game={:?}% clk={:?}MHz ram={:?}/{:?}MB | gpu_util={:?}% gpu_game={:?}% vram={:?}/{:?}MB temp={:?}C pwr={:?}W clks={:?}/{:?}MHz active_gpu={:?} igpu_warn={} | bat={:?}% chg={:?}",
                metrics.session_elapsed_seconds,
                metrics.local_time,
                game_pids,
                metrics.fps_current,
                metrics.fps_avg,
                metrics.fps_1_low,
                metrics.fps_01_low,
                metrics.frametimes_ms.len(),
                metrics.fps_status,
                metrics.cpu_total_percent,
                metrics.cpu_game_percent,
                metrics.cpu_clock_mhz,
                metrics.ram_used_mb,
                metrics.ram_total_mb,
                metrics.gpu_util_percent,
                metrics.gpu_game_util_percent,
                metrics.vram_used_mb,
                metrics.vram_total_mb,
                metrics.gpu_temp_c,
                metrics.gpu_power_w,
                metrics.gpu_core_clock_mhz,
                metrics.gpu_mem_clock_mhz,
                metrics.active_gpu,
                metrics.igpu_warning,
                metrics.battery_percent,
                metrics.battery_charging,
            );
        } else {
            let allowed = if game_pids.is_empty() {
                None
            } else {
                Some(&game_pids)
            };
            let _ = presentmon.poll(allowed, now);
        }

        std::thread::sleep(Duration::from_millis(250));
    }

    presentmon.stop();
    if let Some(mut child) = child_opt.take() {
        let _ = child.kill();
        let _ = child.wait();
    }

    if !sample_wall_ms.is_empty() {
        let avg_ms = sample_wall_ms.iter().sum::<f64>() / sample_wall_ms.len() as f64;
        let max_ms = sample_wall_ms.iter().copied().fold(0.0_f64, f64::max);
        println!(
            "[probe] sample wall time: avg={:.2}ms max={:.2}ms",
            avg_ms, max_ms
        );
    }

    if let (Some(c0), Some(c1)) = (proc_cpu_start, current_process_cpu_time()) {
        let cpu_used_s = c1.saturating_sub(c0).as_secs_f64();
        let wall_s = start.elapsed().as_secs_f64().max(0.001);
        let pct_total = (cpu_used_s / (wall_s * cpu_count as f64)) * 100.0;
        let pct_one_core = (cpu_used_s / wall_s) * 100.0;
        println!(
            "[probe] GetProcessTimes CPU: total={:.3}% (across {} logical cores), single_core_equiv={:.3}% (cpu_time={:.3}s over {:.2}s)",
            pct_total, cpu_count as u32, pct_one_core, cpu_used_s, wall_s
        );
    }

    if !self_cpu_samples.is_empty() {
        // Skip first priming sample if >1 sample
        let slice = if self_cpu_samples.len() > 1 {
            &self_cpu_samples[1..]
        } else {
            &self_cpu_samples[..]
        };
        let avg_cpu = slice.iter().sum::<f32>() / slice.len() as f32;
        let max_cpu = slice.iter().copied().fold(0.0_f32, f32::max);
        println!(
            "[probe] sysinfo sampler CPU usage: avg={:.3}% max={:.3}% (cores={}, samples={})",
            avg_cpu,
            max_cpu,
            cpu_count as u32,
            slice.len()
        );
    }
}

fn current_process_cpu_time() -> Option<Duration> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
            .ok()?;
        }
        let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
        let ticks_100ns = to_u64(kernel) + to_u64(user);
        Some(Duration::from_nanos(ticks_100ns * 100))
    }
    #[cfg(not(windows))]
    {
        None
    }
}
