use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_store::StoreExt;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::PCWSTR;

use crate::overlay::{self, GameDisplay};

const STORE_FILE: &str = "filter-settings.json";
const STORE_KEY: &str = "filter";
const EVENT_STATE: &str = "filter-state";
const POLL_INTERVAL: Duration = Duration::from_millis(700);
const VALID_PRESETS: [&str; 7] = [
    "default",
    "vivid",
    "fps",
    "night",
    "warm",
    "cinematic",
    "custom",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterSettings {
    pub enabled: bool,
    pub preset: String,
    /// -100..=100
    pub brightness: i32,
    /// 50..=150 (percent, 100 = neutral)
    pub contrast: i32,
    /// 0..=200 (percent, 100 = neutral)
    pub saturation: i32,
    /// 50..=200 (percent, 100 = neutral)
    pub gamma: i32,
    /// -100..=100
    pub temperature: i32,
    /// -100..=100
    pub tint: i32,
}

impl Default for FilterSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: "default".to_string(),
            brightness: 0,
            contrast: 100,
            saturation: 100,
            gamma: 100,
            temperature: 0,
            tint: 0,
        }
    }
}

impl FilterSettings {
    pub fn sanitized(mut self) -> Self {
        self.brightness = self.brightness.clamp(-100, 100);
        self.contrast = self.contrast.clamp(50, 150);
        self.saturation = self.saturation.clamp(0, 200);
        self.gamma = self.gamma.clamp(50, 200);
        self.temperature = self.temperature.clamp(-100, 100);
        self.tint = self.tint.clamp(-100, 100);
        if !VALID_PRESETS.contains(&self.preset.as_str()) {
            self.preset = "custom".to_string();
        }
        self
    }

    pub fn is_neutral(&self) -> bool {
        self.brightness == 0
            && self.contrast == 100
            && self.saturation == 100
            && self.gamma == 100
            && self.temperature == 0
            && self.tint == 0
    }

    /// Builds the ffmpeg `eq`/`colorbalance` chain for game capture.
    ///
    /// Wired into game capture (recordings and clips) when the filter is active.
    fn ffmpeg_chain(&self) -> Option<String> {
        if !self.enabled || self.is_neutral() {
            return None;
        }
        let brightness = (f64::from(self.brightness) * 0.002).clamp(-1.0, 1.0);
        let contrast = f64::from(self.contrast) / 100.0;
        let saturation = f64::from(self.saturation) / 100.0;
        let gamma = (f64::from(self.gamma) / 100.0).clamp(0.1, 10.0);
        let temperature = f64::from(self.temperature) / 100.0;
        let tint = f64::from(self.tint) / 100.0;
        let red = (0.12 * temperature + 0.05 * tint).clamp(-1.0, 1.0);
        let green = (-0.10 * tint).clamp(-1.0, 1.0);
        let blue = (-0.12 * temperature + 0.05 * tint).clamp(-1.0, 1.0);
        Some(format!(
            "eq=brightness={brightness:.3}:contrast={contrast:.3}:saturation={saturation:.3}:gamma={gamma:.3},\
             colorbalance=rm={red:.3}:gm={green:.3}:bm={blue:.3}"
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterEngine {
    Off,
    DisplayLut,
}

#[derive(Debug, Clone, PartialEq)]
struct FilterRuntime {
    engine: FilterEngine,
    message: Option<String>,
}

impl Default for FilterRuntime {
    fn default() -> Self {
        Self {
            engine: FilterEngine::Off,
            message: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FilterState {
    pub settings: FilterSettings,
    pub active: bool,
    pub engine: FilterEngine,
    pub message: Option<String>,
}

struct RampBackup {
    device: String,
    ramp: Vec<u16>,
}

pub struct GameFilterService {
    settings: Arc<Mutex<FilterSettings>>,
    runtime: Arc<Mutex<FilterRuntime>>,
    active: AtomicBool,
    ramp_backup: Mutex<Option<RampBackup>>,
    last_state: Mutex<Option<String>>,
    shutdown: Arc<AtomicBool>,
}

impl GameFilterService {
    pub fn new(settings: FilterSettings) -> Self {
        Self {
            settings: Arc::new(Mutex::new(settings)),
            runtime: Arc::new(Mutex::new(FilterRuntime::default())),
            active: AtomicBool::new(false),
            ramp_backup: Mutex::new(None),
            last_state: Mutex::new(None),
            shutdown: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn load_settings(app: &AppHandle) -> FilterSettings {
        let loaded = app.store(STORE_FILE).ok().and_then(|store| {
            store
                .get(STORE_KEY)
                .and_then(|value| serde_json::from_value::<FilterSettings>(value).ok())
        });
        loaded.unwrap_or_default().sanitized()
    }

    fn current_settings(&self) -> FilterSettings {
        self.settings
            .lock()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    pub fn state(&self) -> FilterState {
        let runtime = self
            .runtime
            .lock()
            .map(|runtime| runtime.clone())
            .unwrap_or_default();
        FilterState {
            settings: self.current_settings(),
            active: self.active.load(Ordering::Relaxed),
            engine: runtime.engine,
            message: runtime.message,
        }
    }

    pub fn apply_settings(
        &self,
        app: &AppHandle,
        settings: FilterSettings,
    ) -> Result<FilterState, String> {
        let settings = settings.sanitized();
        let previous_chain = self
            .settings
            .lock()
            .ok()
            .and_then(|guard| guard.ffmpeg_chain());
        if let Ok(mut guard) = self.settings.lock() {
            *guard = settings.clone();
        } else {
            return Err("The filter settings are unavailable.".to_string());
        }
        let persist_result = persist_settings(app, &settings);
        self.sync(app);
        self.publish(app);
        let new_chain = self
            .settings
            .lock()
            .ok()
            .and_then(|guard| guard.ffmpeg_chain());
        if previous_chain != new_chain {
            if let Some(clips) = app.try_state::<crate::clips::ClipBufferService>() {
                if clips.is_running() {
                    clips.stop(app);
                }
            }
        }
        persist_result?;
        Ok(self.state())
    }

    pub(crate) fn capture_filter_chain(&self, app: &AppHandle) -> Option<String> {
        if !overlay::has_active_session(app) {
            return None;
        }
        let settings = self.settings.lock().ok()?.clone();
        settings.ffmpeg_chain()
    }

    pub fn initialize(app: &AppHandle) {
        let Some(service) = app.try_state::<GameFilterService>() else {
            return;
        };
        service.sync(app);
        service.publish(app);
        service.spawn_poller(app.clone());
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.restore_display_ramp();
    }

    fn spawn_poller(&self, app: AppHandle) {
        let shutdown = self.shutdown.clone();
        let spawn = std::thread::Builder::new()
            .name("smoz-filter-poller".to_string())
            .spawn(move || {
                while !shutdown.load(Ordering::Relaxed) {
                    std::thread::sleep(POLL_INTERVAL);
                    if shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(service) = app.try_state::<GameFilterService>() {
                        service.sync(&app);
                    }
                }
            });
        if let Err(error) = spawn {
            eprintln!("[filter] could not start the filter poller: {error}");
        }
    }

    fn sync(&self, app: &AppHandle) {
        let display = overlay::active_game_display(app);
        let settings = self.current_settings();
        let active = display.is_some();
        self.active.store(active, Ordering::Relaxed);

        let focused = display
            .as_ref()
            .map(|display| game_holds_screen(app, *display))
            .unwrap_or(false);
        let filtering = active && focused && settings.enabled && !settings.is_neutral();

        let mut engine = FilterEngine::Off;
        let mut message = None;

        if let (true, Some(display)) = (filtering, display) {
            // The display ramp runs after composition, so it also works for
            // games that present through the fullscreen flip queue (where
            // the legacy Magnification API captured nothing but black).
            engine = FilterEngine::DisplayLut;
            if let Err(error) = self.apply_display_ramp(display, &settings) {
                engine = FilterEngine::Off;
                message = Some(error);
            }
        } else {
            self.restore_display_ramp();
            if active && settings.enabled && !settings.is_neutral() && !focused {
                message = Some("Filter paused while the game is not in focus.".to_string());
            }
        }

        let runtime = FilterRuntime { engine, message };
        if let Ok(mut guard) = self.runtime.lock() {
            *guard = runtime;
        }
    }

    fn publish(&self, app: &AppHandle) {
        let state = self.state();
        let serialized = serde_json::to_string(&state).unwrap_or_default();
        let changed = self
            .last_state
            .lock()
            .map(|last| last.as_deref() != Some(serialized.as_str()))
            .unwrap_or(true);
        if changed {
            if let Ok(mut last) = self.last_state.lock() {
                *last = Some(serialized);
            }
            let _ = app.emit_to(overlay::FILTER_WINDOW_LABEL, EVENT_STATE, state);
        }
    }

    fn apply_display_ramp(
        &self,
        display: GameDisplay,
        settings: &FilterSettings,
    ) -> Result<(), String> {
        if settings.is_neutral() {
            self.restore_display_ramp();
            return Ok(());
        }

        let Some(device) = monitor_device(display.monitor) else {
            return Err("Could not resolve the game display device.".to_string());
        };

        {
            let mut backup = self
                .ramp_backup
                .lock()
                .map_err(|_| "The display state is unavailable.".to_string())?;
            if let Some(existing) = backup.as_ref() {
                if existing.device != device {
                    write_ramp(&existing.device, &existing.ramp);
                    *backup = None;
                }
            }
            if backup.is_none() {
                let Some(hdc) = open_display_dc(&device) else {
                    return Err("Could not open the game display for gamma control.".to_string());
                };
                let mut original = vec![0u16; 768];
                let ok = unsafe {
                    GetDeviceGammaRamp(hdc, original.as_mut_ptr().cast::<core::ffi::c_void>())
                }
                .as_bool();
                let _ = unsafe { DeleteDC(hdc) };
                if !ok {
                    return Err(
                        "This display does not allow gamma adjustments (HDR mode?).".to_string(),
                    );
                }
                *backup = Some(RampBackup {
                    device: device.clone(),
                    ramp: original,
                });
            }
        }

        let ramp = build_display_ramp(settings);
        let Some(hdc) = open_display_dc(&device) else {
            return Err("Could not open the game display for gamma control.".to_string());
        };
        let ok = unsafe {
            SetDeviceGammaRamp(hdc, ramp.as_ptr().cast::<core::ffi::c_void>())
        }
        .as_bool();
        let _ = unsafe { DeleteDC(hdc) };
        if !ok {
            return Err("Could not apply the display LUT (HDR mode?).".to_string());
        }
        Ok(())
    }

    fn restore_display_ramp(&self) {
        if let Ok(mut guard) = self.ramp_backup.lock() {
            if let Some(backup) = guard.take() {
                write_ramp(&backup.device, &backup.ramp);
            }
        }
    }
}

fn persist_settings(app: &AppHandle, settings: &FilterSettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|_| "Could not open the filter settings.".to_string())?;
    let value = serde_json::to_value(settings)
        .map_err(|_| "Could not serialize the filter settings.".to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|_| "Could not save the filter settings.".to_string())
}

/// True when the tracked game (or one of the launcher's own filter panels)
/// owns the foreground. The filter only ever paints over the game, so the
/// launcher, desktop, or another app are never mirrored or blacked out.
fn game_holds_screen(app: &AppHandle, display: GameDisplay) -> bool {
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_invalid() {
        return false;
    }
    if foreground == display.hwnd {
        return true;
    }
    let Some(service) = app.try_state::<overlay::OverlayService>() else {
        return false;
    };
    [overlay::FILTER_WINDOW_LABEL, overlay::SETTINGS_WINDOW_LABEL]
        .iter()
        .filter_map(|label| service.panel_hwnd(label))
        .any(|raw| HWND(raw as *mut core::ffi::c_void) == foreground)
}

fn build_display_ramp(settings: &FilterSettings) -> Vec<u16> {
    let gamma = (settings.gamma.clamp(50, 200) as f32) / 100.0;
    let temperature = settings.temperature as f32 / 100.0;
    let tint = settings.tint as f32 / 100.0;
    // A per-channel LUT cannot mix channels, so saturation is approximated by
    // pushing every channel away from the midpoint.
    let saturation = settings.saturation as f32 / 100.0;
    let contrast =
        ((settings.contrast as f32 / 100.0) * (1.0 + (saturation - 1.0) * 0.6)).clamp(0.3, 2.2);
    let brightness = settings.brightness as f32 * 0.0015;
    let gains = [
        1.0 + 0.10 * temperature + 0.04 * tint,
        1.0 - 0.08 * tint,
        1.0 - 0.10 * temperature + 0.04 * tint,
    ];
    let mut ramp = vec![0u16; 768];
    for index in 0..256 {
        let value = index as f32 / 255.0;
        let curved = value.powf(1.0 / gamma);
        let adjusted = (curved - 0.5) * contrast + 0.5 + brightness;
        for (channel, gain) in gains.iter().enumerate() {
            let final_value = (adjusted * gain).clamp(0.0, 1.0);
            ramp[channel * 256 + index] = (final_value * 65535.0).round() as u16;
        }
    }
    ramp
}

fn monitor_device(monitor: isize) -> Option<String> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            HMONITOR(monitor as *mut core::ffi::c_void),
            &mut info.monitorInfo,
        )
    }
    .as_bool();
    if !ok {
        return None;
    }
    let length = info
        .szDevice
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(info.szDevice.len());
    Some(String::from_utf16_lossy(&info.szDevice[..length]))
}

fn open_display_dc(device: &str) -> Option<HDC> {
    let wide: Vec<u16> = device.encode_utf16().chain(std::iter::once(0)).collect();
    let hdc = unsafe {
        CreateDCW(
            windows::core::w!("DISPLAY"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            None,
        )
    };
    if hdc.0.is_null() {
        None
    } else {
        Some(hdc)
    }
}

fn write_ramp(device: &str, ramp: &[u16]) -> bool {
    let Some(hdc) = open_display_dc(device) else {
        return false;
    };
    let ok = unsafe {
        SetDeviceGammaRamp(hdc, ramp.as_ptr().cast::<core::ffi::c_void>())
    }
    .as_bool();
    let _ = unsafe { DeleteDC(hdc) };
    ok
}

#[tauri::command]
pub fn get_filter_state(service: State<'_, GameFilterService>) -> FilterState {
    service.state()
}

#[tauri::command]
pub async fn set_filter_settings(
    app: AppHandle,
    settings: FilterSettings,
) -> Result<FilterState, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<GameFilterService>()
            .apply_settings(&handle, settings)
    })
    .await
    .map_err(|error| format!("Filter settings task failed: {error}"))?
}

#[tauri::command]
pub async fn reset_filter_settings(app: AppHandle) -> Result<FilterState, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let settings = FilterSettings {
            enabled: true,
            ..FilterSettings::default()
        };
        handle
            .state::<GameFilterService>()
            .apply_settings(&handle, settings)
    })
    .await
    .map_err(|error| format!("Filter reset task failed: {error}"))?
}

#[tauri::command]
pub fn set_filter_panel_open(app: AppHandle, open: bool) -> Result<(), String> {
    if let Some(overlay) = app.try_state::<overlay::OverlayService>() {
        overlay.set_filter_panel_open(&app, open)
    } else {
        Err("Overlay service not initialized".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_out_of_range_values() {
        let settings = FilterSettings {
            brightness: 500,
            contrast: 1,
            saturation: -4,
            gamma: 999,
            temperature: -900,
            tint: 300,
            preset: "nope".to_string(),
            ..FilterSettings::default()
        }
        .sanitized();
        assert_eq!(settings.brightness, 100);
        assert_eq!(settings.contrast, 50);
        assert_eq!(settings.saturation, 0);
        assert_eq!(settings.gamma, 200);
        assert_eq!(settings.temperature, -100);
        assert_eq!(settings.tint, 100);
        assert_eq!(settings.preset, "custom");
    }

    #[test]
    fn neutral_settings_skip_the_ffmpeg_chain() {
        let mut settings = FilterSettings::default();
        settings.enabled = true;
        assert!(settings.ffmpeg_chain().is_none());
        assert!(FilterSettings::default().ffmpeg_chain().is_none());
    }

    #[test]
    fn builds_an_ffmpeg_chain_for_active_filters() {
        let settings = FilterSettings {
            enabled: true,
            saturation: 140,
            contrast: 108,
            ..FilterSettings::default()
        };
        let chain = settings.ffmpeg_chain().expect("chain");
        assert!(chain.contains("eq=brightness=0.000:contrast=1.080:saturation=1.400"));
        assert!(chain.contains("colorbalance="));
    }

    #[test]
    fn neutral_ramp_is_identity() {
        let ramp = build_display_ramp(&FilterSettings::default());
        for index in 0..256u16 {
            let expected = (index * 257) as u16;
            assert_eq!(ramp[index as usize], expected);
            assert_eq!(ramp[256 + index as usize], expected);
            assert_eq!(ramp[512 + index as usize], expected);
        }
    }

    #[test]
    fn higher_gamma_brightens_midtones() {
        let settings = FilterSettings {
            gamma: 180,
            ..FilterSettings::default()
        };
        let ramp = build_display_ramp(&settings);
        assert!(ramp[128] > 128 * 257);
    }

    #[test]
    fn saturation_pushes_channels_away_from_midpoint() {
        let settings = FilterSettings {
            saturation: 160,
            ..FilterSettings::default()
        };
        let ramp = build_display_ramp(&settings);
        assert!(ramp[200] > 200 * 257);
        assert!(ramp[55] < 55 * 257);
    }
}
