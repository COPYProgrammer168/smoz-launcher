use std::collections::HashSet;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::metrics::system_telemetry::{collect_game_pids, snapshot_processes};
use crate::metrics::MetricsService;
use crate::state::AppState;

pub const OVERLAY_WINDOW_LABEL: &str = "overlay";
pub const OVERLAY_STATUS_EVENT: &str = "overlay-status";
pub const OVERLAY_TOAST_EVENT: &str = "overlay-toast";
pub const OVERLAY_CONFIG_EVENT: &str = "overlay-config";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayAnchor {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayPreset {
    #[default]
    Compact,
    Standard,
    Minimal,
}

impl OverlayPreset {
    pub fn next(self) -> Self {
        match self {
            Self::Compact => Self::Standard,
            Self::Standard => Self::Minimal,
            Self::Minimal => Self::Compact,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Minimal => "Minimal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayConfig {
    #[serde(default)]
    pub anchor: OverlayAnchor,
    #[serde(default = "default_offset")]
    pub offset_x: i32,
    #[serde(default = "default_offset")]
    pub offset_y: i32,
    #[serde(default = "default_true")]
    pub auto_show: bool,
    #[serde(default = "default_toggle_hotkey")]
    pub toggle_hotkey: String,
    #[serde(default)]
    pub preset_hotkey: Option<String>,
    #[serde(default)]
    pub preset: OverlayPreset,
}

fn default_offset() -> i32 {
    16
}
fn default_true() -> bool {
    true
}
fn default_toggle_hotkey() -> String {
    "Ctrl+Shift+O".to_string()
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            anchor: OverlayAnchor::TopLeft,
            offset_x: 16,
            offset_y: 16,
            auto_show: true,
            toggle_hotkey: default_toggle_hotkey(),
            preset_hotkey: None,
            preset: OverlayPreset::Compact,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayToast {
    pub message: String,
    pub hiding: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayStatus {
    pub visible: bool,
    pub toggled_on: bool,
    pub game_running: bool,
    pub exclusive_fullscreen_warning: bool,
    pub exclusive_fullscreen_message: Option<String>,
    pub toggle_hotkey_error: Option<String>,
    pub preset_hotkey_error: Option<String>,
    pub config: OverlayConfig,
}

struct InnerState {
    config: OverlayConfig,
    toggled_on: bool,
    window_visible: bool,
    pending_hide_gen: u64,
    content_size: (f64, f64),
    last_rect: Option<(i32, i32, i32, i32)>,
    cached_game_hwnd: Option<isize>,
    exclusive_fullscreen: bool,
    toggle_hotkey_id: Option<u32>,
    preset_hotkey_id: Option<u32>,
    toggle_hotkey_error: Option<String>,
    preset_hotkey_error: Option<String>,
}

pub struct OverlayService {
    inner: Mutex<InnerState>,
    settings_path: Mutex<Option<PathBuf>>,
}

impl Default for OverlayService {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayService {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(InnerState {
                config: OverlayConfig::default(),
                toggled_on: false,
                window_visible: false,
                pending_hide_gen: 0,
                content_size: (260.0, 84.0),
                last_rect: None,
                cached_game_hwnd: None,
                exclusive_fullscreen: false,
                toggle_hotkey_id: None,
                preset_hotkey_id: None,
                toggle_hotkey_error: None,
                preset_hotkey_error: None,
            }),
            settings_path: Mutex::new(None),
        }
    }

    pub fn init(&self, app: &AppHandle) {
        if let Ok(dir) = app.path().app_data_dir() {
            let path = dir.join("settings.json");
            if let Ok(mut guard) = self.settings_path.lock() {
                *guard = Some(path.clone());
            }
            if let Some(loaded) = load_overlay_config(&path) {
                if let Ok(mut inner) = self.inner.lock() {
                    inner.config = loaded;
                }
            }
        }

        if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
            configure_overlay_window(&win);
            let win_for_close = win.clone();
            win.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    // Never destroy the overlay window; hide it so it is mounted once.
                    api.prevent_close();
                    hide_window_native(&win_for_close);
                }
            });
        }

        let _ = self.register_hotkeys(app);
    }

    pub fn status(&self, app: &AppHandle) -> OverlayStatus {
        let game_running = has_active_game(app);
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        OverlayStatus {
            visible: inner.window_visible && game_running,
            toggled_on: inner.toggled_on,
            game_running,
            exclusive_fullscreen_warning: inner.exclusive_fullscreen && game_running,
            exclusive_fullscreen_message: if inner.exclusive_fullscreen && game_running {
                Some("Use Borderless/Windowed mode for the overlay.".into())
            } else {
                None
            },
            toggle_hotkey_error: inner.toggle_hotkey_error.clone(),
            preset_hotkey_error: inner.preset_hotkey_error.clone(),
            config: inner.config.clone(),
        }
    }

    pub fn update_config(&self, app: &AppHandle, mut next: OverlayConfig) -> Result<OverlayStatus, String> {
        next.toggle_hotkey = next.toggle_hotkey.trim().to_string();
        if next.toggle_hotkey.is_empty() {
            return Err("Toggle hotkey cannot be empty.".into());
        }
        next.preset_hotkey = next
            .preset_hotkey
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (prev_config, hotkeys_changed) = {
            let mut inner = self.inner.lock().map_err(|_| "Overlay lock poisoned".to_string())?;
            let prev = inner.config.clone();
            let hk_changed = prev.toggle_hotkey != next.toggle_hotkey
                || prev.preset_hotkey != next.preset_hotkey;
            inner.config = next.clone();
            inner.last_rect = None;
            (prev, hk_changed)
        };

        if hotkeys_changed {
            if let Err(err) = self.register_hotkeys(app) {
                // Roll back invalid hotkey config and restore previous working hotkeys.
                if let Ok(mut inner) = self.inner.lock() {
                    inner.config.toggle_hotkey = prev_config.toggle_hotkey;
                    inner.config.preset_hotkey = prev_config.preset_hotkey;
                }
                let _ = self.register_hotkeys(app);
                return Err(err);
            }
        }

        self.save_config();
        let _ = app.emit_to(OVERLAY_WINDOW_LABEL, OVERLAY_CONFIG_EVENT, &next);
        self.reposition_if_visible(app);
        let st = self.status(app);
        emit_status(app, &st);
        Ok(st)
    }

    pub fn set_content_size(&self, app: &AppHandle, width: f64, height: f64) {
        let w = width.clamp(80.0, 1200.0);
        let h = height.clamp(24.0, 900.0);
        let changed = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            let prev = inner.content_size;
            if (prev.0 - w).abs() < 0.5 && (prev.1 - h).abs() < 0.5 {
                false
            } else {
                inner.content_size = (w, h);
                inner.last_rect = None;
                true
            }
        };
        if changed {
            self.reposition_if_visible(app);
        }
    }

    pub fn on_game_started(&self, app: &AppHandle) {
        let should_show = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            inner.cached_game_hwnd = None;
            inner.last_rect = None;
            inner.exclusive_fullscreen = false;
            if inner.config.auto_show {
                inner.toggled_on = true;
            }
            inner.toggled_on
        };

        if should_show {
            self.show_overlay_with_toast(app, "Overlay shown");
        } else {
            app.state::<MetricsService>().set_overlay_enabled(false, app);
            emit_status(app, &self.status(app));
        }
    }

    pub fn on_games_updated(&self, app: &AppHandle) {
        if has_active_game(app) {
            return;
        }
        // Last game exited -> hide immediately and stop sampling.
        {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            inner.pending_hide_gen = inner.pending_hide_gen.wrapping_add(1);
            inner.window_visible = false;
            inner.cached_game_hwnd = None;
            inner.last_rect = None;
            inner.exclusive_fullscreen = false;
        }
        if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
            hide_window_native(&win);
        }
        app.state::<MetricsService>().set_overlay_enabled(false, app);
        emit_status(app, &self.status(app));
    }

    pub fn toggle_overlay(&self, app: &AppHandle) -> OverlayStatus {
        let game_running = has_active_game(app);
        let (toggled_on, gen) = {
            let Ok(mut inner) = self.inner.lock() else {
                return self.status(app);
            };
            inner.toggled_on = !inner.toggled_on;
            inner.pending_hide_gen = inner.pending_hide_gen.wrapping_add(1);
            (inner.toggled_on, inner.pending_hide_gen)
        };

        if !game_running {
            app.state::<MetricsService>().set_overlay_enabled(false, app);
            let st = self.status(app);
            emit_status(app, &st);
            return st;
        }

        if toggled_on {
            self.show_overlay_with_toast(app, "Overlay shown");
        } else {
            // Keep overlay window visible for 1s to show the "Overlay hidden" toast,
            // while stopping metrics sampling immediately.
            app.state::<MetricsService>().set_overlay_enabled(false, app);
            let _ = app.emit_to(
                OVERLAY_WINDOW_LABEL,
                OVERLAY_TOAST_EVENT,
                OverlayToast {
                    message: "Overlay hidden".into(),
                    hiding: true,
                },
            );

            let app_clone = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1050));
                let svc = app_clone.state::<OverlayService>();
                let should_hide = {
                    let Ok(mut inner) = svc.inner.lock() else {
                        return;
                    };
                    if inner.pending_hide_gen == gen && !inner.toggled_on {
                        inner.window_visible = false;
                        true
                    } else {
                        false
                    }
                };
                if should_hide {
                    if let Some(win) = app_clone.get_webview_window(OVERLAY_WINDOW_LABEL) {
                        hide_window_native(&win);
                    }
                    emit_status(&app_clone, &svc.status(&app_clone));
                }
            });
        }

        let st = self.status(app);
        emit_status(app, &st);
        st
    }

    pub fn cycle_preset(&self, app: &AppHandle) -> OverlayStatus {
        let next_preset = {
            let Ok(mut inner) = self.inner.lock() else {
                return self.status(app);
            };
            inner.config.preset = inner.config.preset.next();
            inner.config.preset
        };
        self.save_config();
        if let Ok(cfg) = self.inner.lock().map(|i| i.config.clone()) {
            let _ = app.emit_to(OVERLAY_WINDOW_LABEL, OVERLAY_CONFIG_EVENT, &cfg);
        }
        let _ = app.emit_to(
            OVERLAY_WINDOW_LABEL,
            OVERLAY_TOAST_EVENT,
            OverlayToast {
                message: format!("Preset: {}", next_preset.label()),
                hiding: false,
            },
        );
        let st = self.status(app);
        emit_status(app, &st);
        st
    }

    /// Called periodically while a game is active to follow window monitor / DPI
    /// changes and detect exclusive fullscreen.
    pub fn sync_game_window_state(&self, app: &AppHandle, game_pids: &HashSet<u32>) {
        if game_pids.is_empty() {
            return;
        }
        let (window_visible, prev_hwnd, prev_fs, content_size, config, prev_rect) = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            (
                inner.window_visible,
                inner.cached_game_hwnd,
                inner.exclusive_fullscreen,
                inner.content_size,
                inner.config.clone(),
                inner.last_rect,
            )
        };

        let game_hwnd = resolve_game_hwnd(prev_hwnd, game_pids);
        let is_fs = detect_exclusive_fullscreen(game_hwnd, game_pids);
        let rect = position_for_game(game_hwnd, content_size, &config);

        let fs_changed = is_fs != prev_fs;
        let rect_changed = Some(rect) != prev_rect;

        if let Ok(mut inner) = self.inner.lock() {
            inner.cached_game_hwnd = game_hwnd;
            inner.exclusive_fullscreen = is_fs;
            if window_visible && rect_changed {
                inner.last_rect = Some(rect);
            }
        }

        if window_visible && rect_changed {
            if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
                apply_overlay_rect(&win, rect, false);
            }
        }
        if fs_changed {
            emit_status(app, &self.status(app));
        }
    }

    pub fn handle_shortcut_event(&self, app: &AppHandle, shortcut: &Shortcut) {
        let id = shortcut.id();
        let (is_toggle, is_preset) = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            (
                inner.toggle_hotkey_id == Some(id),
                inner.preset_hotkey_id == Some(id),
            )
        };
        if is_toggle {
            self.toggle_overlay(app);
        } else if is_preset {
            self.cycle_preset(app);
        }
    }

    pub fn unregister_hotkeys(&self, app: &AppHandle) {
        let _ = app.global_shortcut().unregister_all();
    }

    pub fn register_hotkeys(&self, app: &AppHandle) -> Result<(), String> {
        let (toggle_str, preset_str) = {
            let inner = self.inner.lock().map_err(|_| "Overlay lock poisoned".to_string())?;
            (
                inner.config.toggle_hotkey.clone(),
                inner.config.preset_hotkey.clone(),
            )
        };

        let toggle_sc = parse_shortcut(&toggle_str)?;
        let preset_sc = match preset_str.as_deref() {
            Some(s) if !s.trim().is_empty() => Some((s.to_string(), parse_shortcut(s)?)),
            _ => None,
        };

        if let Some((_, ref p_sc)) = preset_sc {
            if p_sc.id() == toggle_sc.id() {
                return Err("Preset hotkey must be different from the toggle hotkey.".into());
            }
        }

        let gs = app.global_shortcut();
        let _ = gs.unregister_all();

        let mut toggle_err: Option<String> = None;
        let mut toggle_id: Option<u32> = None;
        match gs.register(toggle_sc) {
            Ok(()) => {
                toggle_id = Some(toggle_sc.id());
            }
            Err(err) => {
                toggle_err = Some(friendly_hotkey_error(&toggle_str, &err.to_string()));
            }
        }

        let mut preset_err: Option<String> = None;
        let mut preset_id: Option<u32> = None;
        if let Some((ref p_str, p_sc)) = preset_sc {
            match gs.register(p_sc) {
                Ok(()) => {
                    preset_id = Some(p_sc.id());
                }
                Err(err) => {
                    preset_err = Some(friendly_hotkey_error(p_str, &err.to_string()));
                }
            }
        }

        if let Ok(mut inner) = self.inner.lock() {
            inner.toggle_hotkey_id = toggle_id;
            inner.preset_hotkey_id = preset_id;
            inner.toggle_hotkey_error = toggle_err.clone();
            inner.preset_hotkey_error = preset_err.clone();
        }

        if let Some(err) = toggle_err.or(preset_err) {
            return Err(err);
        }
        Ok(())
    }

    fn show_overlay_with_toast(&self, app: &AppHandle, message: &str) {
        let game_pids = active_game_pids(app);
        let (content_size, config, prev_hwnd) = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            (
                inner.content_size,
                inner.config.clone(),
                inner.cached_game_hwnd,
            )
        };

        let game_hwnd = resolve_game_hwnd(prev_hwnd, &game_pids);
        let rect = position_for_game(game_hwnd, content_size, &config);
        let is_fs = detect_exclusive_fullscreen(game_hwnd, &game_pids);

        if let Ok(mut inner) = self.inner.lock() {
            inner.cached_game_hwnd = game_hwnd;
            inner.window_visible = true;
            inner.last_rect = Some(rect);
            inner.exclusive_fullscreen = is_fs;
        }

        if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
            configure_overlay_window(&win);
            apply_overlay_rect(&win, rect, true);
        }

        app.state::<MetricsService>().set_overlay_enabled(true, app);
        let _ = app.emit_to(OVERLAY_WINDOW_LABEL, OVERLAY_CONFIG_EVENT, &config);
        let _ = app.emit_to(
            OVERLAY_WINDOW_LABEL,
            OVERLAY_TOAST_EVENT,
            OverlayToast {
                message: message.into(),
                hiding: false,
            },
        );
        emit_status(app, &self.status(app));
    }

    fn reposition_if_visible(&self, app: &AppHandle) {
        let (visible, content_size, config, prev_hwnd) = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            (
                inner.window_visible,
                inner.content_size,
                inner.config.clone(),
                inner.cached_game_hwnd,
            )
        };
        if !visible {
            return;
        }
        let game_pids = active_game_pids(app);
        let game_hwnd = resolve_game_hwnd(prev_hwnd, &game_pids);
        let rect = position_for_game(game_hwnd, content_size, &config);
        if let Ok(mut inner) = self.inner.lock() {
            inner.cached_game_hwnd = game_hwnd;
            inner.last_rect = Some(rect);
        }
        if let Some(win) = app.get_webview_window(OVERLAY_WINDOW_LABEL) {
            apply_overlay_rect(&win, rect, false);
        }
    }

    fn save_config(&self) {
        let path = self
            .settings_path
            .lock()
            .ok()
            .and_then(|g| g.clone());
        let Some(path) = path else {
            return;
        };
        let cfg = match self.inner.lock() {
            Ok(inner) => inner.config.clone(),
            Err(_) => return,
        };
        save_overlay_config(&path, &cfg);
    }
}

fn has_active_game(app: &AppHandle) -> bool {
    app.state::<AppState>()
        .running
        .lock()
        .map(|m| !m.is_empty())
        .unwrap_or(false)
}

fn active_game_pids(app: &AppHandle) -> HashSet<u32> {
    let tracks: Vec<_> = app
        .state::<AppState>()
        .running
        .lock()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    if tracks.is_empty() {
        return HashSet::new();
    }
    let snap = snapshot_processes();
    let mut pids = HashSet::new();
    for track in &tracks {
        pids.extend(collect_game_pids(track, &snap));
    }
    pids
}

fn emit_status(app: &AppHandle, status: &OverlayStatus) {
    let _ = app.emit_to("main", OVERLAY_STATUS_EVENT, status);
}

// ---------------------------------------------------------------------------
// Shortcut Parsing & Errors
// ---------------------------------------------------------------------------

pub fn normalize_shortcut_str(input: &str) -> String {
    input
        .split('+')
        .map(|part| {
            let trimmed = part.trim();
            if trimmed.eq_ignore_ascii_case("ctrl") {
                "Control"
            } else if trimmed.eq_ignore_ascii_case("win") || trimmed.eq_ignore_ascii_case("meta") {
                "Super"
            } else {
                trimmed
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub fn parse_shortcut(input: &str) -> Result<Shortcut, String> {
    let norm = normalize_shortcut_str(input);
    Shortcut::from_str(&norm).map_err(|_| {
        format!("Invalid shortcut \"{input}\". Use modifiers like Ctrl, Shift, or Alt plus a key.")
    })
}

fn friendly_hotkey_error(combo: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("already") || lower.contains("register") || lower.contains("used") {
        format!("Could not register {combo} — it may already be used by another app.")
    } else {
        format!("Could not register shortcut {combo}: {raw}")
    }
}

// ---------------------------------------------------------------------------
// Settings Persistence (settings.json)
// ---------------------------------------------------------------------------

fn load_overlay_config(path: &PathBuf) -> Option<OverlayConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let val = json.get("overlayConfig")?;
    serde_json::from_value::<OverlayConfig>(val.clone()).ok()
}

fn save_overlay_config(path: &PathBuf, cfg: &OverlayConfig) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut root = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));

    if let Some(obj) = root.as_object_mut() {
        if let Ok(val) = serde_json::to_value(cfg) {
            obj.insert("overlayConfig".to_string(), val);
        }
    }
    if let Ok(pretty) = serde_json::to_string_pretty(&root) {
        let _ = std::fs::write(path, pretty);
    }
}

// ---------------------------------------------------------------------------
// Anchor Geometry (pure math, unit-tested)
// ---------------------------------------------------------------------------

pub fn compute_overlay_rect(
    mon_left: i32,
    mon_top: i32,
    mon_right: i32,
    mon_bottom: i32,
    scale: f64,
    logical_w: f64,
    logical_h: f64,
    anchor: OverlayAnchor,
    offset_x: i32,
    offset_y: i32,
) -> (i32, i32, i32, i32) {
    let s = scale.max(1.0);
    let mon_w = (mon_right - mon_left).max(1);
    let mon_h = (mon_bottom - mon_top).max(1);
    let w = ((logical_w * s).round() as i32).clamp(1, mon_w);
    let h = ((logical_h * s).round() as i32).clamp(1, mon_h);
    let ox = (offset_x as f64 * s).round() as i32;
    let oy = (offset_y as f64 * s).round() as i32;

    let base_x = match anchor {
        OverlayAnchor::TopLeft | OverlayAnchor::CenterLeft | OverlayAnchor::BottomLeft => mon_left,
        OverlayAnchor::TopCenter | OverlayAnchor::Center | OverlayAnchor::BottomCenter => {
            mon_left + (mon_w - w) / 2
        }
        OverlayAnchor::TopRight | OverlayAnchor::CenterRight | OverlayAnchor::BottomRight => {
            mon_right - w
        }
    };

    let base_y = match anchor {
        OverlayAnchor::TopLeft | OverlayAnchor::TopCenter | OverlayAnchor::TopRight => mon_top,
        OverlayAnchor::CenterLeft | OverlayAnchor::Center | OverlayAnchor::CenterRight => {
            mon_top + (mon_h - h) / 2
        }
        OverlayAnchor::BottomLeft | OverlayAnchor::BottomCenter | OverlayAnchor::BottomRight => {
            mon_bottom - h
        }
    };

    let x = (base_x + ox).clamp(mon_left, mon_right - w);
    let y = (base_y + oy).clamp(mon_top, mon_bottom - h);
    (x, y, w, h)
}

// ---------------------------------------------------------------------------
// Win32 Overlay Styles, Monitor Discovery & Fullscreen Detection
// ---------------------------------------------------------------------------

fn configure_overlay_window(win: &WebviewWindow) {
    let _ = win.set_ignore_cursor_events(true);
    let _ = win.set_focusable(false);
    let _ = win.set_skip_taskbar(true);
    let _ = win.set_always_on_top(true);
    let _ = win.set_shadow(false);

    #[cfg(windows)]
    if let Ok(raw_hwnd) = win.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
            WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        };

        let hwnd = HWND(raw_hwnd.0);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = (ex
                | WS_EX_TOOLWINDOW.0 as isize
                | WS_EX_NOACTIVATE.0 as isize
                | WS_EX_TRANSPARENT.0 as isize
                | WS_EX_LAYERED.0 as isize)
                & !(WS_EX_APPWINDOW.0 as isize);
            if next != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            }
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
    }
}

fn hide_window_native(win: &WebviewWindow) {
    #[cfg(windows)]
    if let Ok(raw_hwnd) = win.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        unsafe {
            let _ = ShowWindow(HWND(raw_hwnd.0), SW_HIDE);
        }
        return;
    }
    let _ = win.hide();
}

fn apply_overlay_rect(win: &WebviewWindow, rect: (i32, i32, i32, i32), show: bool) {
    let (x, y, w, h) = rect;
    #[cfg(windows)]
    if let Ok(raw_hwnd) = win.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
        };
        let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        if show {
            flags |= SWP_SHOWWINDOW;
        }
        unsafe {
            let _ = SetWindowPos(hwnd_from_raw(raw_hwnd.0), Some(HWND_TOPMOST), x, y, w, h, flags);
        }
        return;
    }

    let _ = win.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
    if show {
        let _ = win.show();
    }
}

#[cfg(windows)]
fn hwnd_from_raw(raw: *mut core::ffi::c_void) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(raw)
}

#[cfg(windows)]
fn resolve_game_hwnd(prev: Option<isize>, game_pids: &HashSet<u32>) -> Option<isize> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    };

    if let Some(raw) = prev {
        let hwnd = HWND(raw as *mut core::ffi::c_void);
        if unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() } {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if game_pids.contains(&pid) {
                let mut r = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut r).is_ok() }
                    && (r.right - r.left) > 100
                    && (r.bottom - r.top) > 100
                {
                    return Some(raw);
                }
            }
        }
    }

    struct SearchCtx<'a> {
        pids: &'a HashSet<u32>,
        best_hwnd: isize,
        best_area: i64,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx<'_>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.pids.contains(&pid) {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return BOOL(1);
        }
        let w = (r.right - r.left) as i64;
        let h = (r.bottom - r.top) as i64;
        if w > 100 && h > 100 {
            let area = w * h;
            if area > ctx.best_area {
                ctx.best_area = area;
                ctx.best_hwnd = hwnd.0 as isize;
            }
        }
        BOOL(1)
    }

    let mut ctx = SearchCtx {
        pids: game_pids,
        best_hwnd: 0,
        best_area: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    if ctx.best_hwnd != 0 {
        Some(ctx.best_hwnd)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn resolve_game_hwnd(_prev: Option<isize>, _game_pids: &HashSet<u32>) -> Option<isize> {
    None
}

fn position_for_game(
    game_hwnd: Option<isize>,
    content_size: (f64, f64),
    config: &OverlayConfig,
) -> (i32, i32, i32, i32) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, POINT};
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO,
            MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
        };
        use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

        let hmon = match game_hwnd {
            Some(raw) => unsafe {
                MonitorFromWindow(
                    HWND(raw as *mut core::ffi::c_void),
                    MONITOR_DEFAULTTONEAREST,
                )
            },
            None => unsafe {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            },
        };

        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (left, top, right, bottom) = if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
            (
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mi.rcMonitor.right,
                mi.rcMonitor.bottom,
            )
        } else {
            (0, 0, 1920, 1080)
        };

        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let scale = if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
            .is_ok()
            && dpi_x >= 96
        {
            dpi_x as f64 / 96.0
        } else {
            1.0
        };

        compute_overlay_rect(
            left,
            top,
            right,
            bottom,
            scale,
            content_size.0,
            content_size.1,
            config.anchor,
            config.offset_x,
            config.offset_y,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = game_hwnd;
        compute_overlay_rect(
            0,
            0,
            1920,
            1080,
            1.0,
            content_size.0,
            content_size.1,
            config.anchor,
            config.offset_x,
            config.offset_y,
        )
    }
}

#[cfg(windows)]
fn detect_exclusive_fullscreen(game_hwnd: Option<isize>, game_pids: &HashSet<u32>) -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    let Ok(state) = (unsafe { SHQueryUserNotificationState() }) else {
        return false;
    };
    if state != QUNS_RUNNING_D3D_FULL_SCREEN {
        return false;
    }

    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() {
        return false;
    }
    if let Some(raw) = game_hwnd {
        if fg.0 as isize == raw {
            return true;
        }
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
    game_pids.contains(&pid)
}

#[cfg(not(windows))]
fn detect_exclusive_fullscreen(_game_hwnd: Option<isize>, _game_pids: &HashSet<u32>) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shortcut_combos_including_ctrl_alias() {
        assert!(parse_shortcut("Ctrl+Shift+O").is_ok());
        assert!(parse_shortcut("Alt+F9").is_ok());
        assert!(parse_shortcut("Ctrl+Alt+P").is_ok());
        assert!(parse_shortcut("NotARealKeyCombo$$$").is_err());
    }

    #[test]
    fn computes_anchor_positions_with_dpi_and_multi_monitor_coords() {
        // Secondary monitor at x=[1920..4480], y=[0..1440], 125% DPI (scale 1.25)
        // Logical overlay size: 200x80 -> physical 250x100
        let (x, y, w, h) = compute_overlay_rect(
            1920,
            0,
            4480,
            1440,
            1.25,
            200.0,
            80.0,
            OverlayAnchor::TopRight,
            -16,
            16,
        );
        assert_eq!((w, h), (250, 100));
        // Right edge: 4480 - 250 - 20 = 4210; Top: 0 + 20 = 20
        assert_eq!((x, y), (4210, 20));

        // Center anchor with zero offset
        let (cx, cy, cw, ch) = compute_overlay_rect(
            0,
            0,
            1920,
            1080,
            1.0,
            200.0,
            80.0,
            OverlayAnchor::Center,
            0,
            0,
        );
        assert_eq!((cx, cy, cw, ch), (860, 500, 200, 80));

        // Clamps within monitor bounds
        let (bx, by, _, _) = compute_overlay_rect(
            0,
            0,
            1920,
            1080,
            1.0,
            200.0,
            80.0,
            OverlayAnchor::BottomLeft,
            -500,
            500,
        );
        assert_eq!((bx, by), (0, 1000));
    }

    #[test]
    fn preset_cycles_round_trip() {
        assert_eq!(OverlayPreset::Compact.next(), OverlayPreset::Standard);
        assert_eq!(OverlayPreset::Standard.next(), OverlayPreset::Minimal);
        assert_eq!(OverlayPreset::Minimal.next(), OverlayPreset::Compact);
    }
}
