use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use tauri_plugin_store::StoreExt;

use crate::metrics::system_telemetry::{collect_game_pids, snapshot_processes};
use crate::state::{AppState, TrackedGame};

const STORE_FILE: &str = "overlay-settings.json";
const STORE_KEY: &str = "overlay";
const WINDOW_LABEL: &str = "overlay";
pub const SETTINGS_WINDOW_LABEL: &str = "overlay-settings";
pub const FILTER_WINDOW_LABEL: &str = "filter";
const EVENT_TOAST: &str = "overlay-toast";
const EVENT_STATUS: &str = "overlay-status";
const EVENT_SETTINGS: &str = "overlay-settings";
const EVENT_PANEL: &str = "overlay-settings-panel";
const EVENT_FILTER_PANEL: &str = "filter-panel";
const PANEL_HOTKEY: &str = "Alt+Z";
const FILTER_PANEL_HOTKEY: &str = "Alt+F3";
const SETTINGS_PANEL_WIDTH: f64 = 380.0;
const SETTINGS_PANEL_HEIGHT: f64 = 720.0;
const FILTER_PANEL_WIDTH: f64 = 420.0;
const FILTER_PANEL_HEIGHT: f64 = 660.0;
const POLL_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayAnchor {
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

impl Default for OverlayAnchor {
    fn default() -> Self {
        Self::TopLeft
    }
}

impl OverlayAnchor {
    pub fn next(self) -> Self {
        match self {
            Self::TopLeft => Self::TopCenter,
            Self::TopCenter => Self::TopRight,
            Self::TopRight => Self::CenterRight,
            Self::CenterRight => Self::BottomRight,
            Self::BottomRight => Self::BottomCenter,
            Self::BottomCenter => Self::BottomLeft,
            Self::BottomLeft => Self::CenterLeft,
            Self::CenterLeft => Self::Center,
            Self::Center => Self::TopLeft,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::TopCenter => "Top center",
            Self::TopRight => "Top right",
            Self::CenterLeft => "Center left",
            Self::Center => "Center",
            Self::CenterRight => "Center right",
            Self::BottomLeft => "Bottom left",
            Self::BottomCenter => "Bottom center",
            Self::BottomRight => "Bottom right",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_hotkey() -> String {
    "Ctrl+Shift+O".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThunderStyle {
    /// Jagged lightning bolts around the frame (default).
    ThunderLoop,
    /// Pulsing neon glow around the frame.
    NeonPulse,
    /// Slow gradient sweep around the frame.
    GradientFlow,
    /// No frame animation.
    Off,
}

impl Default for ThunderStyle {
    fn default() -> Self {
        Self::ThunderLoop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThunderSpeed {
    Slow,
    Normal,
    Fast,
}

impl Default for ThunderSpeed {
    fn default() -> Self {
        Self::Normal
    }
}

impl ThunderSpeed {
    /// Seconds multiplier used by the spawn interval.
    pub fn seconds(self) -> f32 {
        match self {
            Self::Slow => 5.0,
            Self::Normal => 3.0,
            Self::Fast => 1.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverlaySettings {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_show: bool,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    pub layout_hotkey: String,
    pub anchor: OverlayAnchor,
    pub offset_x: i32,
    pub offset_y: i32,
    /// Frame animation style. Defaults to the looping thunder animation.
    pub thunder_style: ThunderStyle,
    pub thunder_speed: ThunderSpeed,
    /// Background alpha only (0 = fully transparent). Text and effects stay opaque.
    pub background_opacity: u8,
    /// Ignore Windows "reduced motion" and keep animating.
    pub always_animate: bool,
    /// Low impact mode disables all frame animation.
    pub low_impact: bool,
    /// Hide the launcher window to the tray when a game session starts.
    pub hide_launcher_on_game: bool,
    /// Overlay scale in percent (50..=250).
    pub scale: u16,
    /// Scale the whole HUD box with the text (uniform zoom). When false, only
    /// text sizes scale and the box auto-fits the content.
    pub scale_box: bool,
    /// Settings schema version, bumped when stored fields change meaning.
    pub settings_version: u32,
}

fn default_settings_version() -> u32 {
    2
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_show: true,
            hotkey: default_hotkey(),
            layout_hotkey: String::new(),
            anchor: OverlayAnchor::default(),
            offset_x: 0,
            offset_y: 0,
            thunder_style: ThunderStyle::default(),
            thunder_speed: ThunderSpeed::default(),
            background_opacity: 82,
            always_animate: false,
            low_impact: false,
            hide_launcher_on_game: true,
            scale: 100,
            scale_box: true,
            settings_version: default_settings_version(),
        }
    }
}

impl OverlaySettings {
    fn sanitized(mut self) -> Self {
        self.hotkey = self.hotkey.trim().to_string();
        self.layout_hotkey = self.layout_hotkey.trim().to_string();
        if self.hotkey.is_empty() {
            self.hotkey = default_hotkey();
        }
        self.offset_x = self.offset_x.clamp(-4000, 4000);
        self.offset_y = self.offset_y.clamp(-4000, 4000);
        self.background_opacity = self.background_opacity.min(100);
        self.scale = self.scale.clamp(50, 250);
        self.settings_version = default_settings_version();
        self
    }

    fn normalized(self) -> Result<Self, String> {
        let settings = self.sanitized();
        let main = parse_hotkey(&settings.hotkey, "Show/hide hotkey")?;
        if !settings.layout_hotkey.is_empty() {
            let layout = parse_hotkey(&settings.layout_hotkey, "Layout hotkey")?;
            if layout.matches(main.mods, main.key) {
                return Err(
                    "The layout hotkey must be different from the show/hide hotkey.".into(),
                );
            }
            let panel = parse_hotkey(PANEL_HOTKEY, "Settings panel hotkey")?;
            if layout.matches(panel.mods, panel.key) {
                return Err(format!(
                    "The layout hotkey cannot use {PANEL_HOTKEY}; it is reserved for in-game settings."
                ));
            }
        }
        let panel = parse_hotkey(PANEL_HOTKEY, "Settings panel hotkey")?;
        if main.matches(panel.mods, panel.key) {
            return Err(format!(
                "The show/hide hotkey cannot use {PANEL_HOTKEY}; it is reserved for in-game settings."
            ));
        }
        Ok(settings)
    }
}

fn parse_hotkey(value: &str, label: &str) -> Result<Shortcut, String> {
    let shortcut: Shortcut = value
        .parse()
        .map_err(|_| format!("{label} is not a valid key combination."))?;
    if shortcut.mods.is_empty() {
        return Err(format!("{label} must include Ctrl, Alt, Shift or Win."));
    }
    Ok(shortcut)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayStatus {
    pub settings: OverlaySettings,
    pub visible: bool,
    pub settings_panel_open: bool,
    pub filter_panel_open: bool,
    pub game_running: bool,
    pub game_window_found: bool,
    pub exclusive_fullscreen: bool,
    pub hotkey_error: Option<String>,
    pub layout_hotkey_error: Option<String>,
    pub content_width: f64,
    pub content_height: f64,
}

pub struct OverlayService {
    settings: Mutex<OverlaySettings>,
    desired_visible: AtomicBool,
    settings_panel_open: AtomicBool,
    settings_panel_toggle_pending: AtomicBool,
    filter_panel_open: AtomicBool,
    filter_panel_toggle_pending: AtomicBool,
    hide_at: Mutex<Option<Instant>>,
    content_size: Mutex<(f64, f64)>,
    hotkey_error: Mutex<Option<String>>,
    layout_hotkey_error: Mutex<Option<String>>,
    registered: Mutex<Vec<String>>,
    last_status: Mutex<Option<OverlayStatus>>,
    shutdown: Arc<AtomicBool>,
    /// Cached raw HWNDs for the launcher-owned windows. Reading these never
    /// calls back into the main thread, so background threads (clip buffer,
    /// recorder, monitor) can use them without risking a deadlock.
    overlay_hwnd: AtomicIsize,
    settings_hwnd: AtomicIsize,
    filter_hwnd: AtomicIsize,
    /// Capture exclusion requests owned by the clip buffer and the recorder.
    clips_capture_excluded: AtomicBool,
    recorder_capture_excluded: AtomicBool,
}

impl OverlayService {
    pub fn new(settings: OverlaySettings) -> Self {
        Self {
            settings: Mutex::new(settings),
            desired_visible: AtomicBool::new(false),
            settings_panel_open: AtomicBool::new(false),
            settings_panel_toggle_pending: AtomicBool::new(false),
            filter_panel_open: AtomicBool::new(false),
            filter_panel_toggle_pending: AtomicBool::new(false),
            hide_at: Mutex::new(None),
            content_size: Mutex::new((280.0, 96.0)),
            hotkey_error: Mutex::new(None),
            layout_hotkey_error: Mutex::new(None),
            registered: Mutex::new(Vec::new()),
            last_status: Mutex::new(None),
            shutdown: Arc::new(AtomicBool::new(false)),
            overlay_hwnd: AtomicIsize::new(0),
            settings_hwnd: AtomicIsize::new(0),
            filter_hwnd: AtomicIsize::new(0),
            clips_capture_excluded: AtomicBool::new(false),
            recorder_capture_excluded: AtomicBool::new(false),
        }
    }

    pub fn load_settings(app: &AppHandle) -> OverlaySettings {
        let loaded = app.store(STORE_FILE).ok().and_then(|store| {
            store
                .get(STORE_KEY)
                .and_then(|value| serde_json::from_value::<OverlaySettings>(value).ok())
        });
        loaded.unwrap_or_default().sanitized()
    }

    fn settings(&self) -> OverlaySettings {
        self.settings
            .lock()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    pub fn hide_launcher_on_game(&self) -> bool {
        self.settings().hide_launcher_on_game
    }

    /// Excludes (or re-includes) the overlay window from screen capture while
    /// a clip buffer is running.
    ///
    /// Uses `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` so DDAGrab /
    /// Windows Graphics Capture never records the overlay unless the user asked
    /// for it. Failures are non-fatal (older Windows builds, unusual drivers).
    ///
    /// Safe to call from any thread: it only touches cached atomics and the
    /// Win32 affinity API, never the Tauri event loop.
    pub fn set_capture_excluded(&self, app: &AppHandle, excluded: bool) {
        self.clips_capture_excluded
            .store(excluded, Ordering::Release);
        self.apply_capture_affinity(app);
    }

    /// Same as [`Self::set_capture_excluded`] for the recording feature. The
    /// overlay is only excluded while at least one owner asks for it.
    pub fn set_recorder_capture_excluded(&self, app: &AppHandle, excluded: bool) {
        self.recorder_capture_excluded
            .store(excluded, Ordering::Release);
        self.apply_capture_affinity(app);
    }

    fn apply_capture_affinity(&self, app: &AppHandle) {
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
            };

            let _ = app;
            let Some(handle) = raw_hwnd(cached_hwnd(&self.overlay_hwnd)) else {
                return;
            };
            let excluded = self.clips_capture_excluded.load(Ordering::Acquire)
                || self.recorder_capture_excluded.load(Ordering::Acquire);
            let affinity = if excluded {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            let result = unsafe { SetWindowDisplayAffinity(handle, affinity) };
            if let Err(error) = result {
                eprintln!("[overlay] could not set capture affinity: {error}");
            }
        }
        #[cfg(not(windows))]
        {
            let _ = app;
        }
    }

    /// Cached raw HWND for one of the launcher's panel windows.
    pub(crate) fn panel_hwnd(&self, label: &str) -> Option<isize> {
        let slot = match label {
            WINDOW_LABEL => &self.overlay_hwnd,
            SETTINGS_WINDOW_LABEL => &self.settings_hwnd,
            FILTER_WINDOW_LABEL => &self.filter_hwnd,
            _ => return None,
        };
        cached_hwnd(slot)
    }

    pub fn session_started(&self, app: &AppHandle) {
        let settings = self.settings();
        // The launcher window is hidden by the frontend after the launch
        // animation has played (commands::launch::hide_launcher_window), so
        // the launch sequence stays visible instead of being cut off here.
        if settings.enabled && settings.auto_show {
            self.desired_visible.store(true, Ordering::Relaxed);
            self.clear_hide_deadline();
            self.refresh(app);
        }
        self.publish_status(app);
    }

    pub fn session_finished(&self, app: &AppHandle) {
        if self.settings_panel_open.load(Ordering::Relaxed) {
            if let Err(error) = self.set_settings_panel_open(app, false) {
                eprintln!("[overlay] could not close settings panel: {error}");
            }
        }
        if self.filter_panel_open.load(Ordering::Relaxed) {
            if let Err(error) = self.set_filter_panel_open(app, false) {
                eprintln!("[overlay] could not close filter panel: {error}");
            }
        }
        self.desired_visible.store(false, Ordering::Relaxed);
        self.clear_hide_deadline();
        self.refresh(app);
        self.publish_status(app);
    }

    pub fn handle_shortcut(&self, app: &AppHandle, shortcut: &Shortcut) {
        if parse_hotkey(PANEL_HOTKEY, "Settings panel hotkey")
            .map(|panel| panel.matches(shortcut.mods, shortcut.key))
            .unwrap_or(false)
        {
            let open = !self.settings_panel_open.load(Ordering::Relaxed);
            self.toggle_settings_panel_async(app, open);
            return;
        }
        if parse_hotkey(FILTER_PANEL_HOTKEY, "Game filter hotkey")
            .map(|panel| panel.matches(shortcut.mods, shortcut.key))
            .unwrap_or(false)
        {
            let open = !self.filter_panel_open.load(Ordering::Relaxed);
            self.toggle_filter_panel_async(app, open);
            return;
        }

        let settings = self.settings();
        if let Ok(main) = parse_hotkey(&settings.hotkey, "Show/hide hotkey") {
            if main.matches(shortcut.mods, shortcut.key) {
                self.toggle(app);
                return;
            }
        }
        if !settings.layout_hotkey.is_empty() {
            if let Ok(layout) = parse_hotkey(&settings.layout_hotkey, "Layout hotkey") {
                if layout.matches(shortcut.mods, shortcut.key) {
                    self.cycle_layout(app);
                }
            }
        }
    }

    pub fn apply_settings(
        &self,
        app: &AppHandle,
        settings: OverlaySettings,
    ) -> Result<OverlayStatus, String> {
        let settings = settings.normalized()?;
        let old = self.settings();
        self.register_hotkeys_for(app, &settings)?;
        if let Ok(mut guard) = self.settings.lock() {
            *guard = settings.clone();
        }
        if let Err(error) = persist_settings(app, &settings) {
            return Err(error);
        }
        // Push the visual settings to the overlay page immediately so opacity
        // and the frame animation update without restarting the game session.
        let _ = app.emit_to(WINDOW_LABEL, EVENT_SETTINGS, settings.clone());
        let _ = app.emit_to(SETTINGS_WINDOW_LABEL, EVENT_SETTINGS, settings.clone());
        app.state::<crate::metrics::MetricsService>()
            .set_overlay_enabled(settings.enabled, app);
        if !settings.enabled {
            self.desired_visible.store(false, Ordering::Relaxed);
            self.clear_hide_deadline();
        } else if !old.enabled && settings.auto_show {
            let has_session = !active_tracks(app).is_empty();
            self.desired_visible.store(has_session, Ordering::Relaxed);
            self.clear_hide_deadline();
        }
        self.refresh(app);
        let status = self.get_status(app);
        self.publish_status_value(app, &status);
        Ok(status)
    }

    pub fn get_status(&self, app: &AppHandle) -> OverlayStatus {
        let tracks = active_tracks(app);
        let game = find_window_for_tracks(&tracks);
        self.build_status(app, !tracks.is_empty(), game.as_ref())
    }

    pub fn set_content_size(&self, app: &AppHandle, width: f64, height: f64) {
        let width = width.clamp(1.0, 4000.0);
        let height = height.clamp(1.0, 4000.0);
        if let Ok(mut guard) = self.content_size.lock() {
            *guard = (width, height);
        }
        self.refresh(app);
    }

    pub fn set_settings_panel_open(&self, app: &AppHandle, open: bool) -> Result<(), String> {
        let game = if open {
            let tracks = active_tracks(app);
            if tracks.is_empty() {
                return Err(
                    "The in-game settings panel is available while a tracked game is running."
                        .into(),
                );
            }
            Some(
                find_window_for_tracks(&tracks)
                    .ok_or_else(|| "Could not locate the running game window.".to_string())?,
            )
        } else {
            None
        };
        self.apply_settings_panel_open(app, open, game)
    }

    pub fn set_filter_panel_open(&self, app: &AppHandle, open: bool) -> Result<(), String> {
        let game = if open {
            let tracks = active_tracks(app);
            if tracks.is_empty() {
                return Err(
                    "The game filter is available while a tracked game is running.".into(),
                );
            }
            Some(
                find_window_for_tracks(&tracks)
                    .ok_or_else(|| "Could not locate the running game window.".to_string())?,
            )
        } else {
            None
        };
        self.apply_filter_panel_open(app, open, game)
    }

    fn toggle_filter_panel_async(&self, app: &AppHandle, open: bool) {
        if self
            .filter_panel_toggle_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let app_handle = app.clone();
        let spawn_result = std::thread::Builder::new()
            .name("overlay-filter-toggle".into())
            .spawn(move || {
                let game = if open {
                    let tracks = active_tracks(&app_handle);
                    if tracks.is_empty() {
                        Err(
                            "The game filter is available while a tracked game is running."
                                .to_string(),
                        )
                    } else {
                        find_window_for_tracks(&tracks)
                            .map(Some)
                            .ok_or_else(|| "Could not locate the running game window.".to_string())
                    }
                } else {
                    Ok(None)
                };
                let main_thread_app = app_handle.clone();
                if let Err(error) = app_handle.run_on_main_thread(move || {
                    if let Some(service) = main_thread_app.try_state::<OverlayService>() {
                        let result = game.and_then(|game| {
                            service.apply_filter_panel_open(&main_thread_app, open, game)
                        });
                        if let Err(error) = result {
                            eprintln!("[overlay] {error}");
                            service.emit_toast(&main_thread_app, &error);
                        }
                        service
                            .filter_panel_toggle_pending
                            .store(false, Ordering::Release);
                    }
                }) {
                    eprintln!("[overlay] could not schedule filter panel toggle: {error}");
                    if let Some(service) = app_handle.try_state::<OverlayService>() {
                        service
                            .filter_panel_toggle_pending
                            .store(false, Ordering::Release);
                    }
                }
            });
        if let Err(error) = spawn_result {
            self.filter_panel_toggle_pending
                .store(false, Ordering::Release);
            let message = format!("Could not start filter panel toggle: {error}");
            eprintln!("[overlay] {message}");
            self.emit_toast(app, &message);
        }
    }

    fn apply_filter_panel_open(
        &self,
        app: &AppHandle,
        open: bool,
        game: Option<GameWindow>,
    ) -> Result<(), String> {
        if self.filter_panel_open.load(Ordering::Relaxed) == open {
            return Ok(());
        }
        let panel = app
            .get_webview_window(FILTER_WINDOW_LABEL)
            .ok_or_else(|| "The game filter window is unavailable.".to_string())?;
        if open {
            let game =
                game.ok_or_else(|| "Could not locate the running game window.".to_string())?;
            panel
                .set_ignore_cursor_events(false)
                .map_err(|error| format!("Could not enable filter panel input: {error}"))?;
            panel
                .set_focusable(true)
                .map_err(|error| format!("Could not enable filter panel focus: {error}"))?;
            place_filter_window(cached_hwnd(&self.filter_hwnd), &game)?;
            panel
                .show()
                .map_err(|error| format!("Could not show the filter panel: {error}"))?;
            self.filter_panel_open.store(true, Ordering::Relaxed);
            let _ = app.emit_to(FILTER_WINDOW_LABEL, EVENT_FILTER_PANEL, true);
            panel
                .set_focus()
                .map_err(|error| format!("Could not focus the filter panel: {error}"))?;
        } else {
            panel
                .hide()
                .map_err(|error| format!("Could not hide the filter panel: {error}"))?;
            self.filter_panel_open.store(false, Ordering::Relaxed);
            let _ = app.emit_to(FILTER_WINDOW_LABEL, EVENT_FILTER_PANEL, false);
            panel
                .set_focusable(false)
                .map_err(|error| format!("Could not disable filter panel focus: {error}"))?;
            panel
                .set_ignore_cursor_events(true)
                .map_err(|error| format!("Could not disable filter panel input: {error}"))?;
        }
        self.publish_status(app);
        Ok(())
    }

    fn toggle_settings_panel_async(&self, app: &AppHandle, open: bool) {
        if self
            .settings_panel_toggle_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let app_handle = app.clone();
        let spawn_result = std::thread::Builder::new()
            .name("overlay-settings-toggle".into())
            .spawn(move || {
                let game = if open {
                    let tracks = active_tracks(&app_handle);
                    if tracks.is_empty() {
                        Err("The in-game settings panel is available while a tracked game is running."
                            .to_string())
                    } else {
                        find_window_for_tracks(&tracks)
                            .map(Some)
                            .ok_or_else(|| "Could not locate the running game window.".to_string())
                    }
                } else {
                    Ok(None)
                };
                let main_thread_app = app_handle.clone();
                if let Err(error) = app_handle.run_on_main_thread(move || {
                    if let Some(service) = main_thread_app.try_state::<OverlayService>() {
                        let result = game.and_then(|game| {
                            service.apply_settings_panel_open(&main_thread_app, open, game)
                        });
                        if let Err(error) = result {
                            eprintln!("[overlay] {error}");
                            service.emit_toast(&main_thread_app, &error);
                        }
                        service
                            .settings_panel_toggle_pending
                            .store(false, Ordering::Release);
                    }
                }) {
                    eprintln!("[overlay] could not schedule settings panel toggle: {error}");
                    if let Some(service) = app_handle.try_state::<OverlayService>() {
                        service
                            .settings_panel_toggle_pending
                            .store(false, Ordering::Release);
                    }
                }
            });
        if let Err(error) = spawn_result {
            self.settings_panel_toggle_pending
                .store(false, Ordering::Release);
            let message = format!("Could not start settings panel toggle: {error}");
            eprintln!("[overlay] {message}");
            self.emit_toast(app, &message);
        }
    }

    fn apply_settings_panel_open(
        &self,
        app: &AppHandle,
        open: bool,
        game: Option<GameWindow>,
    ) -> Result<(), String> {
        if self.settings_panel_open.load(Ordering::Relaxed) == open {
            return Ok(());
        }
        let panel = app
            .get_webview_window(SETTINGS_WINDOW_LABEL)
            .ok_or_else(|| "The in-game settings window is unavailable.".to_string())?;
        if open {
            let game =
                game.ok_or_else(|| "Could not locate the running game window.".to_string())?;
            panel
                .set_ignore_cursor_events(false)
                .map_err(|error| format!("Could not enable settings panel input: {error}"))?;
            panel
                .set_focusable(true)
                .map_err(|error| format!("Could not enable settings panel focus: {error}"))?;
            place_settings_window(cached_hwnd(&self.settings_hwnd), &game)?;
            panel
                .show()
                .map_err(|error| format!("Could not show the settings panel: {error}"))?;
            self.settings_panel_open.store(true, Ordering::Relaxed);
            let _ = app.emit_to(SETTINGS_WINDOW_LABEL, EVENT_PANEL, true);
            panel
                .set_focus()
                .map_err(|error| format!("Could not focus the settings panel: {error}"))?;
        } else {
            panel
                .hide()
                .map_err(|error| format!("Could not hide the settings panel: {error}"))?;
            self.settings_panel_open.store(false, Ordering::Relaxed);
            let _ = app.emit_to(SETTINGS_WINDOW_LABEL, EVENT_PANEL, false);
            panel
                .set_focusable(false)
                .map_err(|error| format!("Could not disable settings panel focus: {error}"))?;
            panel
                .set_ignore_cursor_events(true)
                .map_err(|error| format!("Could not disable settings panel input: {error}"))?;
        }
        Ok(())
    }

    pub fn shutdown(&self, app: &AppHandle) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.unregister_current(app);
        self.settings_panel_open.store(false, Ordering::Relaxed);
        self.filter_panel_open.store(false, Ordering::Relaxed);
        let overlay_hwnd = cached_hwnd(&self.overlay_hwnd);
        let settings_hwnd = cached_hwnd(&self.settings_hwnd);
        let filter_hwnd = cached_hwnd(&self.filter_hwnd);
        if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
            hide_window(&window, overlay_hwnd);
        }
        if let Some(window) = app.get_webview_window(SETTINGS_WINDOW_LABEL) {
            hide_window(&window, settings_hwnd);
        }
        if let Some(window) = app.get_webview_window(FILTER_WINDOW_LABEL) {
            hide_window(&window, filter_hwnd);
        }
    }

    pub fn initialize(app: &AppHandle) {
        let service = app.state::<OverlayService>();
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            eprintln!("[overlay] overlay window is missing from the configuration");
            return;
        };
        let overlay_hwnd = remember_hwnd(&service.overlay_hwnd, &window);
        configure_window(&window, overlay_hwnd);
        hide_window(&window, overlay_hwnd);
        if let Some(panel) = app.get_webview_window(SETTINGS_WINDOW_LABEL) {
            let panel_hwnd = remember_hwnd(&service.settings_hwnd, &panel);
            configure_settings_window(&panel);
            hide_window(&panel, panel_hwnd);
            let app_handle = app.clone();
            panel.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    if let Some(service) = app_handle.try_state::<OverlayService>() {
                        if let Err(error) = service.set_settings_panel_open(&app_handle, false) {
                            eprintln!("[overlay] could not close settings panel: {error}");
                        }
                    }
                }
            });
        } else {
            eprintln!("[overlay] settings panel window is missing from the configuration");
        }
        if let Some(filter) = app.get_webview_window(FILTER_WINDOW_LABEL) {
            let filter_hwnd = remember_hwnd(&service.filter_hwnd, &filter);
            configure_filter_window(&filter);
            hide_window(&filter, filter_hwnd);
            let app_handle = app.clone();
            filter.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    if let Some(service) = app_handle.try_state::<OverlayService>() {
                        if let Err(error) = service.set_filter_panel_open(&app_handle, false) {
                            eprintln!("[overlay] could not close filter panel: {error}");
                        }
                    }
                }
            });
        } else {
            eprintln!("[overlay] filter panel window is missing from the configuration");
        }
        service.apply_capture_affinity(app);
        if let Err(error) = service.register_hotkeys_for(app, &service.settings()) {
            eprintln!("[overlay] {error}");
        }
        let initial_settings = service.settings();
        let _ = app.emit_to(WINDOW_LABEL, EVENT_SETTINGS, initial_settings.clone());
        let _ = app.emit_to(
            SETTINGS_WINDOW_LABEL,
            EVENT_SETTINGS,
            initial_settings.clone(),
        );
        app.state::<crate::metrics::MetricsService>()
            .set_overlay_enabled(initial_settings.enabled, app);
        service.start_poller(app.clone());
        service.publish_status(app);
    }

    fn register_hotkeys_for(
        &self,
        app: &AppHandle,
        settings: &OverlaySettings,
    ) -> Result<(), String> {
        let main = parse_hotkey(&settings.hotkey, "Show/hide hotkey")?;
        let layout = if settings.layout_hotkey.is_empty() {
            None
        } else {
            let parsed = parse_hotkey(&settings.layout_hotkey, "Layout hotkey")?;
            if parsed.matches(main.mods, main.key) {
                return Err(
                    "The layout hotkey must be different from the show/hide hotkey.".into(),
                );
            }
            Some(parsed)
        };

        let old = self
            .registered
            .lock()
            .map(|registered| registered.clone())
            .unwrap_or_default();
        self.unregister_current(app);

        let mut registered = Vec::new();
        if let Err(error) = app.global_shortcut().register(settings.hotkey.as_str()) {
            if let Ok(mut guard) = self.hotkey_error.lock() {
                *guard = Some(hotkey_failure(&settings.hotkey, &error));
            }
            restore_hotkeys(app, &old, &self.registered);
            return Err(hotkey_failure(&settings.hotkey, &error));
        }
        registered.push(settings.hotkey.clone());
        if layout.is_some() {
            if let Err(error) = app
                .global_shortcut()
                .register(settings.layout_hotkey.as_str())
            {
                let _ = app.global_shortcut().unregister(settings.hotkey.as_str());
                if let Ok(mut guard) = self.layout_hotkey_error.lock() {
                    *guard = Some(hotkey_failure(&settings.layout_hotkey, &error));
                }
                restore_hotkeys(app, &old, &self.registered);
                return Err(hotkey_failure(&settings.layout_hotkey, &error));
            }
            registered.push(settings.layout_hotkey.clone());
        }

        let panel = parse_hotkey(PANEL_HOTKEY, "Settings panel hotkey")?;
        let filter_panel = parse_hotkey(FILTER_PANEL_HOTKEY, "Game filter hotkey")?;
        let collides_with_settings = panel.matches(main.mods, main.key)
            || layout
                .as_ref()
                .map(|layout| panel.matches(layout.mods, layout.key))
                .unwrap_or(false)
            || filter_panel.matches(main.mods, main.key)
            || layout
                .as_ref()
                .map(|layout| filter_panel.matches(layout.mods, layout.key))
                .unwrap_or(false)
            || panel.matches(filter_panel.mods, filter_panel.key);
        if collides_with_settings {
            eprintln!(
                "[overlay] {PANEL_HOTKEY} / {FILTER_PANEL_HOTKEY} are reserved for the in-game panels; choose a different HUD hotkey"
            );
        } else {
            match app.global_shortcut().register(PANEL_HOTKEY) {
                Ok(()) => registered.push(PANEL_HOTKEY.to_string()),
                Err(error) => {
                    eprintln!(
                        "[overlay] settings panel hotkey {PANEL_HOTKEY} could not be registered: {error}"
                    );
                }
            }
            match app.global_shortcut().register(FILTER_PANEL_HOTKEY) {
                Ok(()) => registered.push(FILTER_PANEL_HOTKEY.to_string()),
                Err(error) => {
                    eprintln!(
                        "[overlay] game filter hotkey {FILTER_PANEL_HOTKEY} could not be registered: {error}"
                    );
                }
            }
        }

        if let Ok(mut guard) = self.registered.lock() {
            *guard = registered;
        }
        if let Ok(mut guard) = self.hotkey_error.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.layout_hotkey_error.lock() {
            *guard = None;
        }
        Ok(())
    }

    fn unregister_current(&self, app: &AppHandle) {
        if let Ok(mut registered) = self.registered.lock() {
            for hotkey in registered.iter() {
                let _ = app.global_shortcut().unregister(hotkey.as_str());
            }
            registered.clear();
        }
    }

    fn clear_hide_deadline(&self) {
        if let Ok(mut guard) = self.hide_at.lock() {
            *guard = None;
        }
    }

    fn toggle(&self, app: &AppHandle) {
        let settings = self.settings();
        if !settings.enabled {
            return;
        }
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let Some(game) = find_active_window(app) else {
            return;
        };

        let pending_hide = self
            .hide_at
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        let visible = window_visible(&window, cached_hwnd(&self.overlay_hwnd));

        if visible && !pending_hide {
            self.desired_visible.store(false, Ordering::Relaxed);
            if let Ok(mut guard) = self.hide_at.lock() {
                *guard = Some(Instant::now() + Duration::from_millis(1000));
            }
            emit_toast(app, "Overlay hidden");
            return;
        }

        self.desired_visible.store(true, Ordering::Relaxed);
        self.clear_hide_deadline();
        if !visible {
            self.show_at(app, &window, &game, &settings, false);
        } else {
            self.emit_toast(app, "Overlay shown");
        }
        self.refresh(app);
    }

    fn cycle_layout(&self, app: &AppHandle) {
        let mut settings = self.settings();
        settings.anchor = settings.anchor.next();
        if let Ok(mut guard) = self.settings.lock() {
            let mut next = guard.clone();
            next.anchor = settings.anchor;
            *guard = next.clone();
            settings = next;
        }
        let _ = persist_settings(app, &settings);
        self.refresh(app);
        self.emit_toast(app, &format!("Position: {}", settings.anchor.label()));
        self.publish_status(app);
    }

    fn show_at(
        &self,
        app: &AppHandle,
        window: &WebviewWindow,
        game: &GameWindow,
        settings: &OverlaySettings,
        toast: bool,
    ) {
        self.place(window, game, settings);
        show_window(window, cached_hwnd(&self.overlay_hwnd));
        if toast {
            emit_toast(app, "Overlay shown");
        }
    }

    fn place(&self, window: &WebviewWindow, game: &GameWindow, settings: &OverlaySettings) {
        let (content_width, content_height) = self
            .content_size
            .lock()
            .map(|size| *size)
            .unwrap_or((280.0, 96.0));
        let placement = compute_placement(game, settings, content_width, content_height);
        place_window(window, cached_hwnd(&self.overlay_hwnd), placement);
    }

    fn refresh(&self, app: &AppHandle) {
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let settings = self.settings();
        let tracks = active_tracks(app);
        let game = if tracks.is_empty() {
            None
        } else {
            find_window_for_tracks(&tracks)
        };

        // Panels are positioned once when they open (and clamped client-side
        // afterwards), so the poller must not fight the user's drag.
        let _ = game;

        let overlay_hwnd = cached_hwnd(&self.overlay_hwnd);
        if !settings.enabled || tracks.is_empty() {
            self.desired_visible.store(false, Ordering::Relaxed);
            self.clear_hide_deadline();
            hide_window(&window, overlay_hwnd);
            return;
        }

        // Decide under the lock, hide after releasing it: hiding must never
        // call into the main thread while holding `hide_at`.
        let now = Instant::now();
        let mut hide_pending = false;
        let mut hide_now = false;
        if let Ok(mut guard) = self.hide_at.lock() {
            if let Some(deadline) = *guard {
                if now >= deadline {
                    *guard = None;
                    hide_now = true;
                } else {
                    hide_pending = true;
                }
            }
        }
        if hide_now {
            hide_window(&window, overlay_hwnd);
        }

        let desired = self.desired_visible.load(Ordering::Relaxed);
        match (desired, game) {
            (true, Some(game)) => {
                if !window_visible(&window, overlay_hwnd) {
                    self.show_at(app, &window, &game, &settings, false);
                } else {
                    self.place(&window, &game, &settings);
                }
            }
            (true, None) => {
                hide_window(&window, overlay_hwnd);
            }
            (false, _) if hide_pending => {}
            (false, _) => {
                hide_window(&window, overlay_hwnd);
            }
        }
    }

    fn start_poller(&self, app: AppHandle) {
        let shutdown = self.shutdown.clone();
        std::thread::spawn(move || {
            while !shutdown.load(Ordering::Relaxed) {
                std::thread::sleep(POLL_INTERVAL);
                if shutdown.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(service) = app.try_state::<OverlayService>() {
                    service.refresh(&app);
                    service.publish_status(&app);
                }
            }
        });
    }

    fn build_status(
        &self,
        app: &AppHandle,
        game_running: bool,
        game: Option<&GameWindow>,
    ) -> OverlayStatus {
        let settings = self.settings();
        let (content_width, content_height) = self
            .content_size
            .lock()
            .map(|size| *size)
            .unwrap_or((280.0, 96.0));
        let visible = app
            .get_webview_window(WINDOW_LABEL)
            .map(|window| window_visible(&window, cached_hwnd(&self.overlay_hwnd)))
            .unwrap_or(false);
        OverlayStatus {
            settings,
            visible,
            settings_panel_open: self.settings_panel_open.load(Ordering::Relaxed),
            filter_panel_open: self.filter_panel_open.load(Ordering::Relaxed),
            game_running,
            game_window_found: game.is_some(),
            exclusive_fullscreen: game.map(|game| game.fullscreen).unwrap_or(false),
            hotkey_error: self
                .hotkey_error
                .lock()
                .ok()
                .and_then(|error| error.clone()),
            layout_hotkey_error: self
                .layout_hotkey_error
                .lock()
                .ok()
                .and_then(|error| error.clone()),
            content_width,
            content_height,
        }
    }

    fn publish_status(&self, app: &AppHandle) {
        let status = self.get_status(app);
        self.publish_status_value(app, &status);
    }

    fn publish_status_value(&self, app: &AppHandle, status: &OverlayStatus) {
        let changed = self
            .last_status
            .lock()
            .map(|last| last.as_ref() != Some(status))
            .unwrap_or(true);
        if changed {
            if let Ok(mut last) = self.last_status.lock() {
                *last = Some(status.clone());
            }
            let _ = app.emit(EVENT_STATUS, status.clone());
        }
    }

    fn emit_toast(&self, app: &AppHandle, message: &str) {
        emit_toast(app, message);
    }
}

fn restore_hotkeys(app: &AppHandle, old: &[String], registered: &Mutex<Vec<String>>) {
    let mut restored = Vec::new();
    for hotkey in old {
        if app.global_shortcut().register(hotkey.as_str()).is_ok() {
            restored.push(hotkey.clone());
        }
    }
    if let Ok(mut guard) = registered.lock() {
        *guard = restored;
    }
}

fn hotkey_failure(combo: &str, error: impl std::fmt::Display) -> String {
    format!(
        "Hotkey {combo} could not be registered ({error}). It may already be in use by another app. Choose a different combination."
    )
}

fn persist_settings(app: &AppHandle, settings: &OverlaySettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|_| "Could not open overlay settings.".to_string())?;
    let value = serde_json::to_value(settings)
        .map_err(|_| "Could not serialize overlay settings.".to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|_| "Could not save overlay settings.".to_string())
}

fn emit_toast(app: &AppHandle, message: &str) {
    let _ = app.emit(
        EVENT_TOAST,
        ToastPayload {
            message: message.to_string(),
        },
    );
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToastPayload {
    message: String,
}

fn active_tracks(app: &AppHandle) -> Vec<TrackedGame> {
    app.try_state::<AppState>()
        .and_then(|state| {
            state
                .running
                .lock()
                .ok()
                .map(|running| running.values().cloned().collect())
        })
        .unwrap_or_default()
}

/// The display rect and DPI of the running game's monitor, if a tracked game
/// is currently running.
#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
pub struct GameDisplay {
    pub rect: windows::Win32::Foundation::RECT,
    pub monitor: isize,
    pub hwnd: windows::Win32::Foundation::HWND,
}

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy)]
pub struct GameDisplay {
    pub rect: windows::Win32::Foundation::RECT,
    pub monitor: isize,
    pub hwnd: isize,
}

/// True when at least one tracked game is running.
pub fn has_active_session(app: &AppHandle) -> bool {
    !active_tracks(app).is_empty()
}

/// The monitor rect of the running game, used by the color compositor.
#[cfg(windows)]
pub fn active_game_display(app: &AppHandle) -> Option<GameDisplay> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let tracks = active_tracks(app);
    let snapshot = snapshot_processes();
    let mut pids = HashSet::new();
    for track in &tracks {
        pids.extend(collect_game_pids(track, &snapshot));
        for &pid in &track.game_pids {
            if snapshot.contains_key(&pid) {
                pids.insert(pid);
            }
        }
    }
    let handle = find_game_hwnd(&pids)?;
    unsafe {
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(handle, &mut rect).is_err() {
            return None;
        }
        let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        Some(GameDisplay {
            rect: info.rcMonitor,
            monitor: monitor.0 as isize,
            hwnd: handle,
        })
    }
}

#[cfg(not(windows))]
pub fn active_game_display(_app: &AppHandle) -> Option<GameDisplay> {
    None
}

#[cfg(windows)]
fn find_game_hwnd(pids: &HashSet<u32>) -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    struct Search {
        pids: HashSet<u32>,
        best: Option<(HWND, i64)>,
    }

    unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = &mut *(lparam.0 as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !search.pids.contains(&pid) {
            return BOOL(1);
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return BOOL(1);
        }
        let area = (rect.right - rect.left) as i64 * (rect.bottom - rect.top) as i64;
        if area <= 0 {
            return BOOL(1);
        }
        if search.best.map(|(_, best)| area > best).unwrap_or(true) {
            search.best = Some((hwnd, area));
        }
        BOOL(1)
    }

    let mut search = Search {
        pids: pids.clone(),
        best: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_window), LPARAM(&mut search as *mut _ as isize));
    }
    search.best.map(|(handle, _)| handle)
}

fn find_active_window(app: &AppHandle) -> Option<GameWindow> {
    find_window_for_tracks(&active_tracks(app))
}

fn find_window_for_tracks(tracks: &[TrackedGame]) -> Option<GameWindow> {
    if tracks.is_empty() {
        return None;
    }
    let snapshot = snapshot_processes();
    for track in tracks {
        let mut pids = collect_game_pids(track, &snapshot);
        for &pid in &track.game_pids {
            if snapshot.contains_key(&pid) {
                pids.insert(pid);
            }
        }
        if let Some(window) = find_window(&pids) {
            return Some(window);
        }
    }
    None
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
struct GameWindow {
    work: windows::Win32::Foundation::RECT,
    dpi: u32,
    fullscreen: bool,
}

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy)]
struct GameWindow {
    dpi: u32,
    fullscreen: bool,
}

#[cfg(windows)]
fn find_window(pids: &HashSet<u32>) -> Option<GameWindow> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO,
        MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, GWL_EXSTYLE, GWL_STYLE, WS_CAPTION, WS_EX_TOPMOST, WS_POPUP,
        WS_THICKFRAME,
    };

    struct Search {
        pids: HashSet<u32>,
        best: Option<(HWND, i64)>,
    }

    unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = &mut *(lparam.0 as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !search.pids.contains(&pid) {
            return BOOL(1);
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return BOOL(1);
        }
        let area = (rect.right - rect.left) as i64 * (rect.bottom - rect.top) as i64;
        if area <= 0 {
            return BOOL(1);
        }
        if search.best.map(|(_, best)| area > best).unwrap_or(true) {
            search.best = Some((hwnd, area));
        }
        BOOL(1)
    }

    let mut search = Search {
        pids: pids.clone(),
        best: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_window), LPARAM(&mut search as *mut _ as isize));
    }
    let (handle, _) = search.best?;

    unsafe {
        let mut game_rect = RECT::default();
        if GetWindowRect(handle, &mut game_rect).is_err() {
            return None;
        }
        let monitor = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut primary_info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(primary, &mut primary_info).as_bool() {
                return None;
            }
            info = primary_info;
        }
        let monitor_width = info.rcMonitor.right - info.rcMonitor.left;
        let monitor_height = info.rcMonitor.bottom - info.rcMonitor.top;
        let game_width = game_rect.right - game_rect.left;
        let game_height = game_rect.bottom - game_rect.top;
        let covers_monitor = game_width >= monitor_width - 4 && game_height >= monitor_height - 4;
        let style = GetWindowLongPtrW(handle, GWL_STYLE) as u32;
        let ex_style = GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32;
        let popup = style & WS_POPUP.0 != 0;
        let has_frame = style & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0;
        let topmost = ex_style & WS_EX_TOPMOST.0 != 0;
        let dpi = match GetDpiForWindow(handle) {
            0 => 96,
            dpi => dpi,
        };
        Some(GameWindow {
            work: info.rcWork,
            dpi,
            fullscreen: covers_monitor && popup && !has_frame && topmost,
        })
    }
}

#[cfg(not(windows))]
fn find_window(_pids: &HashSet<u32>) -> Option<GameWindow> {
    None
}

#[derive(Debug, Clone, Copy)]
struct Placement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// Transparent margin reserved around the HUD for the frame effects canvas.
pub const FX_MARGIN: i32 = 36;

fn compute_placement(
    game: &GameWindow,
    settings: &OverlaySettings,
    content_width: f64,
    content_height: f64,
) -> Placement {
    let scale = game.dpi as f64 / 96.0;
    let margin = (16.0 * scale).round() as i32;
    // The HUD box scale (CSS variable scaling inside the webview) also scales
    // the transparent FX margin reserved around it.
    let box_scale = if settings.scale_box {
        f64::from(settings.scale) / 100.0
    } else {
        1.0
    };
    let fx = (FX_MARGIN as f64 * box_scale * scale).round() as i32;
    // User offsets are in unscaled logical pixels: never multiplied by the
    // overlay scale, only by Windows DPI.
    let offset_x = (settings.offset_x as f64 * scale).round() as i32;
    let offset_y = (settings.offset_y as f64 * scale).round() as i32;
    let work_width = game.work.right - game.work.left;
    let work_height = game.work.bottom - game.work.top;
    // The reported content size is the full stage (HUD + FX margin) measured
    // by the webview, so it already includes the overlay scale — only DPI
    // conversion is applied here.
    let width =
        ((content_width.clamp(80.0, 4000.0) * scale).round() as i32).clamp(1, work_width.max(1));
    let height =
        ((content_height.clamp(32.0, 4000.0) * scale).round() as i32).clamp(1, work_height.max(1));

    let x = match settings.anchor {
        OverlayAnchor::TopLeft | OverlayAnchor::CenterLeft | OverlayAnchor::BottomLeft => {
            game.work.left + margin - fx + offset_x
        }
        OverlayAnchor::TopCenter | OverlayAnchor::Center | OverlayAnchor::BottomCenter => {
            game.work.left + (work_width - width) / 2 + offset_x
        }
        OverlayAnchor::TopRight | OverlayAnchor::CenterRight | OverlayAnchor::BottomRight => {
            game.work.right - width - margin + fx + offset_x
        }
    };
    let y = match settings.anchor {
        OverlayAnchor::TopLeft | OverlayAnchor::TopCenter | OverlayAnchor::TopRight => {
            game.work.top + margin - fx + offset_y
        }
        OverlayAnchor::CenterLeft | OverlayAnchor::Center | OverlayAnchor::CenterRight => {
            game.work.top + (work_height - height) / 2 + offset_y
        }
        OverlayAnchor::BottomLeft | OverlayAnchor::BottomCenter | OverlayAnchor::BottomRight => {
            game.work.bottom - height - margin + fx + offset_y
        }
    };

    // Allow the transparent FX margin to extend past the work area while
    // keeping the visible HUD inside it.
    Placement {
        x: x.clamp(game.work.left - fx, game.work.right - width + fx),
        y: y.clamp(game.work.top - fx, game.work.bottom - height + fx),
        width,
        height,
    }
}

#[cfg(windows)]
fn raw_hwnd(hwnd: Option<isize>) -> Option<windows::Win32::Foundation::HWND> {
    hwnd.filter(|value| *value != 0)
        .map(|value| windows::Win32::Foundation::HWND(value as *mut core::ffi::c_void))
}

/// Caches the window's raw HWND so background threads never need to call the
/// (main-thread-blocking) Tauri `hwnd()` getter.
fn remember_hwnd(slot: &AtomicIsize, window: &WebviewWindow) -> Option<isize> {
    #[cfg(windows)]
    {
        if let Ok(handle) = window.hwnd() {
            let value = handle.0 as isize;
            slot.store(value, Ordering::Release);
            return (value != 0).then_some(value);
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = (slot, window);
        None
    }
}

fn cached_hwnd(slot: &AtomicIsize) -> Option<isize> {
    let value = slot.load(Ordering::Acquire);
    (value != 0).then_some(value)
}

#[cfg(windows)]
fn configure_window(window: &WebviewWindow, hwnd: Option<isize>) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    let _ = window.set_ignore_cursor_events(true);
    let _ = window.set_focusable(false);
    if let Some(handle) = raw_hwnd(hwnd) {
        unsafe {
            let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            let extra =
                WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
            let cleared = style & !(WS_EX_APPWINDOW.0 as isize);
            SetWindowLongPtrW(handle, GWL_EXSTYLE, cleared | extra as isize);
        }
    }
}

fn configure_settings_window(window: &WebviewWindow) {
    if let Err(error) = window.set_ignore_cursor_events(true) {
        eprintln!("[overlay] could not initialize settings panel input: {error}");
    }
    if let Err(error) = window.set_focusable(false) {
        eprintln!("[overlay] could not initialize settings panel focus: {error}");
    }
}

fn configure_filter_window(window: &WebviewWindow) {
    if let Err(error) = window.set_ignore_cursor_events(true) {
        eprintln!("[overlay] could not initialize filter panel input: {error}");
    }
    if let Err(error) = window.set_focusable(false) {
        eprintln!("[overlay] could not initialize filter panel focus: {error}");
    }
}

fn place_filter_window(hwnd: Option<isize>, game: &GameWindow) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
        };

        let handle = raw_hwnd(hwnd)
            .ok_or_else(|| "Could not access the filter panel window handle.".to_string())?;
        let scale = game.dpi as f64 / 96.0;
        let margin = (20.0 * scale).round() as i32;
        let work_width = game.work.right - game.work.left;
        let work_height = game.work.bottom - game.work.top;
        let width = ((FILTER_PANEL_WIDTH * scale).round() as i32).min(work_width - margin * 2);
        let height = ((FILTER_PANEL_HEIGHT * scale).round() as i32).min(work_height - margin * 2);
        if width <= 0 || height <= 0 {
            return Err("The game display is too small for the filter panel.".into());
        }
        // Bottom-left of the work area: clear of the top-left HUD and of the
        // Quick settings panel, which anchors to the top-right.
        let x = game.work.left + margin;
        let y = game.work.bottom - height - margin;
        unsafe {
            SetWindowPos(
                handle,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
        .map_err(|error| format!("Could not position filter panel: {error}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, game);
        Ok(())
    }
}

fn place_settings_window(hwnd: Option<isize>, game: &GameWindow) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
        };

        let handle = raw_hwnd(hwnd)
            .ok_or_else(|| "Could not access the settings panel window handle.".to_string())?;
        let scale = game.dpi as f64 / 96.0;
        let margin = (20.0 * scale).round() as i32;
        let work_width = game.work.right - game.work.left;
        let work_height = game.work.bottom - game.work.top;
        let width = ((SETTINGS_PANEL_WIDTH * scale).round() as i32).min(work_width - margin * 2);
        let height = ((SETTINGS_PANEL_HEIGHT * scale).round() as i32).min(work_height - margin * 2);
        if width <= 0 || height <= 0 {
            return Err("The game display is too small for the settings panel.".into());
        }
        let x = game.work.right - width - margin;
        let y = game.work.top + margin;
        unsafe {
            SetWindowPos(
                handle,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
        .map_err(|error| format!("Could not position settings panel: {error}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, game);
        Ok(())
    }
}

#[cfg(not(windows))]
fn configure_window(window: &WebviewWindow, _hwnd: Option<isize>) {
    let _ = window.set_ignore_cursor_events(true);
    let _ = window.set_focusable(false);
}

#[cfg(windows)]
fn show_window(window: &WebviewWindow, hwnd: Option<isize>) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
    if let Some(handle) = raw_hwnd(hwnd) {
        unsafe {
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
        }
    } else {
        let _ = window.show();
    }
}

#[cfg(not(windows))]
fn show_window(window: &WebviewWindow, _hwnd: Option<isize>) {
    let _ = window.show();
}

#[cfg(windows)]
fn hide_window(window: &WebviewWindow, hwnd: Option<isize>) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    if let Some(handle) = raw_hwnd(hwnd) {
        unsafe {
            let _ = ShowWindow(handle, SW_HIDE);
        }
    } else {
        let _ = window.hide();
    }
}

#[cfg(not(windows))]
fn hide_window(window: &WebviewWindow, _hwnd: Option<isize>) {
    let _ = window.hide();
}

#[cfg(windows)]
fn window_visible(window: &WebviewWindow, hwnd: Option<isize>) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    if let Some(handle) = raw_hwnd(hwnd) {
        unsafe { IsWindowVisible(handle).as_bool() }
    } else {
        window.is_visible().unwrap_or(false)
    }
}

#[cfg(not(windows))]
fn window_visible(window: &WebviewWindow, _hwnd: Option<isize>) -> bool {
    window.is_visible().unwrap_or(false)
}

#[cfg(windows)]
fn place_window(window: &WebviewWindow, hwnd: Option<isize>, placement: Placement) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    };
    let _ = window;
    let Some(handle) = raw_hwnd(hwnd) else {
        return;
    };
    unsafe {
        let mut current = RECT::default();
        if GetWindowRect(handle, &mut current).is_ok()
            && current.left == placement.x
            && current.top == placement.y
            && current.right - current.left == placement.width
            && current.bottom - current.top == placement.height
        {
            return;
        }
        let _ = SetWindowPos(
            handle,
            Some(HWND_TOPMOST),
            placement.x,
            placement.y,
            placement.width,
            placement.height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

#[cfg(not(windows))]
fn place_window(window: &WebviewWindow, _hwnd: Option<isize>, _placement: Placement) {
    let _ = window;
}

#[tauri::command]
pub fn get_overlay_status(app: AppHandle) -> Result<OverlayStatus, String> {
    if let Some(service) = app.try_state::<OverlayService>() {
        Ok(service.get_status(&app))
    } else {
        Err("Overlay service not initialized".to_string())
    }
}

#[tauri::command]
pub fn set_overlay_settings(
    app: AppHandle,
    settings: OverlaySettings,
) -> Result<OverlayStatus, String> {
    if let Some(service) = app.try_state::<OverlayService>() {
        service.apply_settings(&app, settings)
    } else {
        Err("Overlay service not initialized".to_string())
    }
}

#[tauri::command]
pub fn overlay_set_content_size(
    app: AppHandle,
    width: f64,
    height: f64,
) -> Result<(), String> {
    if let Some(service) = app.try_state::<OverlayService>() {
        service.set_content_size(&app, width, height);
        Ok(())
    } else {
        Err("Overlay service not initialized".to_string())
    }
}

#[tauri::command]
pub fn set_overlay_settings_panel_open(
    app: AppHandle,
    open: bool,
) -> Result<(), String> {
    if let Some(service) = app.try_state::<OverlayService>() {
        service.set_settings_panel_open(&app, open)
    } else {
        Err("Overlay service not initialized".to_string())
    }
}
