# SMOZ Launcher Performance Metrics Service

The performance metrics backend (`src-tauri/src/metrics/`) provides low-overhead, real-time telemetry for an in-game overlay without injecting DLLs or hooking into game processes.

## Architecture & Lifecycle

- **Session-gated sampling**: Sampling runs on a single dedicated worker thread (`smoz-metrics-sampler`) **only** when at least one tracked game session is active **and** `overlay_enabled` is `true`. Otherwise the thread is stopped and joined, PresentMon is terminated, and PDH/NVML handles are closed (zero idle cost).
- **Process tree attachment**: Attached to the active `TrackedGame` (`root_pid`, descendant PIDs, and `watch_process` / `tracked_pids`, excluding pre-launch baseline processes).
- **Sampling cadence & event delivery**:
  - FPS updates are evaluated at ~4 Hz (`250 ms` tick) from streamed PresentMon CSV output.
  - CPU, RAM, GPU, VRAM, and battery telemetry are sampled on a configurable interval (default `1000 ms`, clamped to `250..=10000 ms`).
  - Compact rounded `Metrics` payloads are emitted via Tauri event `"performance-metrics"` to both `"overlay"` and `"main"` windows only when values change.
  - Unavailable metrics return `null` (never fabricated values). CPU temperature is out of scope and always `null`.

## FPS Capture via PresentMon Sidecar

- **Anti-cheat safety**: Uses Intel [PresentMon](https://github.com/GameTechDev/PresentMon) (`v2.6.1`, MIT license) via ETW as an external Tauri sidecar (`src-tauri/binaries/PresentMon-x86_64-pc-windows-msvc.exe` + `src-tauri/binaries/PresentMon-LICENSE.txt`). No DLL injection or graphics API hooking is used.
- **Process cleanup**: Spawned with `CREATE_NO_WINDOW`, assigned to a Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, and explicitly terminated on game exit, overlay disable, or app exit so no orphan `PresentMon` processes remain even on crash.
- **Metrics computed**:
  - `fpsCurrent`: FPS over the trailing 1-second window (updated at ~4 Hz; drops to `0.0` if no frames arrive for >2 s).
  - `fpsAvg`: Mean FPS over the rolling window (up to 20 s / 4096 frames).
  - `fps1Low` / `fps01Low`: `1000 / mean(worst 1% or 0.1% frametimes)`.
  - `frametimesMs`: Last up to 120 frametimes (ms) for sparklines.

### Permissions & `Performance Log Users` Setup

On Windows, ETW trace capture in PresentMon requires either:
1. Running elevated (Administrator), **or**
2. Being a member of the built-in **"Performance Log Users"** group (`S-1-5-32-559`).

Status values exposed in `Metrics.fpsStatus` and `get_metrics_status`:
- `ok`: Permissions are active and PresentMon is running/ready.
- `needs_setup`: Current logon token lacks Administrator and Performance Log Users privileges.
- `failed`: PresentMon binary is missing, blocked by antivirus/security policy, or failed to start.

#### Enabling FPS Capture (`enable_fps_capture`)

Calling the `enable_fps_capture` Tauri command:
1. Triggers a **single UAC elevation prompt** to add the current Windows user to the `"Performance Log Users"` group (resolved via SID `S-1-5-32-559` so it works on all Windows display languages).
2. **Important**: Windows populates group SIDs in a user's security token at logon time. After `enable_fps_capture` succeeds, the user **must sign out of Windows and sign back in** (or reboot) before `Performance Log Users` membership takes effect in non-elevated apps.

## CPU, RAM, GPU, and Battery Sources

- **CPU & RAM (`sysinfo`)**: Total CPU %, game process tree CPU % (normalized to 0–100% like Task Manager), average CPU clock (MHz), and RAM used/total (MB).
- **GPU (DXGI + PDH + dynamic NVML)**:
  - **PDH (`\GPU Engine(*)\Utilization Percentage`, `\GPU Adapter Memory(*)\Dedicated Usage`)**: Measures per-PID, per-adapter utilization across all vendors (Intel, AMD, NVIDIA) and determines `activeGpu` (`name`, `vendor`) and `gpuGameUtilPercent`.
  - **iGPU warning**: `igpuWarning` is `true` when `activeGpu` is an integrated GPU while a discrete GPU is also present.
  - **NVML (`nvml-wrapper`, dynamically loaded)**: When `nvml.dll` is present and the active GPU is NVIDIA, reads GPU utilization, VRAM used/total, temperature, power draw (W), graphics clock, and memory clock. Gracefully omitted (`null`) when NVIDIA drivers are absent.
- **Battery & Session**: `GetSystemPowerStatus` provides `batteryPercent` and `batteryCharging` (`null` on desktops), alongside `sessionElapsedSeconds` and `localTime`.

## Tauri Commands & Events

- Commands:
  - `set_overlay_enabled(enabled: bool) -> MetricsStatus`
  - `set_metrics_interval(interval_ms: u64) -> u64`
  - `get_metrics_status() -> MetricsStatus`
  - `get_latest_metrics() -> Option<Metrics>`
  - `enable_fps_capture() -> EnableFpsCaptureResult`
- Event: `"performance-metrics"` emitted to `"overlay"` and `"main"` windows with the `Metrics` payload.
