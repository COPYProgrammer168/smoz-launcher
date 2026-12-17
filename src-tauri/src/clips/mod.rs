//! Instant-replay clip buffer.
//!
//! A rolling set of short, keyframe-aligned MP4 segments is written to a temp
//! folder while a SMOZ game session is running. `clip_save` stitches the last
//! N seconds together **without re-encoding** (`-c copy`), so saving a clip is
//! near-instant and costs no GPU time.
//!
//! Disk is the ring buffer: nothing is ever held in RAM. Segments older than
//! the configured buffer length (or the storage cap) are deleted as they age.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_store::StoreExt;

pub mod buffer;
pub mod commands;
pub mod edit;

const STORE_FILE: &str = "clip-settings.json";
const STORE_KEY: &str = "clips";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipEncoder {
    Auto,
    Nvenc,
    QuickSync,
    Amf,
    Cpu,
}

impl Default for ClipEncoder {
    fn default() -> Self {
        Self::Auto
    }
}

impl ClipEncoder {
    /// Maps to the ffmpeg encoder name, or `None` for `Auto`.
    pub fn ffmpeg_name(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Nvenc => Some("h264_nvenc"),
            Self::QuickSync => Some("h264_qsv"),
            Self::Amf => Some("h264_amf"),
            Self::Cpu => Some("libx264"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Nvenc => "NVENC",
            Self::QuickSync => "Quick Sync",
            Self::Amf => "AMF",
            Self::Cpu => "CPU",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipCaptureMode {
    GameWindow,
    Monitor,
}

impl Default for ClipCaptureMode {
    fn default() -> Self {
        Self::GameWindow
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipFrameMode {
    Fit,
    Crop,
    Stretch,
}

impl Default for ClipFrameMode {
    fn default() -> Self {
        Self::Fit
    }
}

impl ClipFrameMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Crop => "crop",
            Self::Stretch => "stretch",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "fit" => Some(Self::Fit),
            "crop" => Some(Self::Crop),
            "stretch" => Some(Self::Stretch),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitBackground {
    Blur,
    Black,
}

impl Default for FitBackground {
    fn default() -> Self {
        Self::Blur
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Recording,
    Clip,
}

impl ClipKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Clip => "clip",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "recording" => Some(Self::Recording),
            "clip" => Some(Self::Clip),
            _ => None,
        }
    }
}

/// Which audio the clip buffer records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipAudioMode {
    Off,
    /// Everything playing on the default output device.
    System,
    /// Only the game process tree (Windows 10 2004+); excludes Discord/music.
    GameOnly,
}

impl Default for ClipAudioMode {
    fn default() -> Self {
        Self::GameOnly
    }
}

/// Persisted clip settings. Every field is range-checked by [`Self::sanitized`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSettings {
    /// Bumped when the stored shape changes so old values are discarded safely.
    #[serde(default = "settings_version")]
    pub version: u32,
    pub enabled: bool,
    /// Retained for compatibility with older settings; replay output is fixed at 1080p.
    pub height: u32,
    /// Retained for compatibility with older settings; replay output is fixed at 60 fps.
    pub fps: u32,
    pub bitrate_mbps: u32,
    pub encoder: ClipEncoder,
    /// Number of minutes retained and saved by the primary hotkey.
    #[serde(default = "default_save_length_minutes")]
    pub save_length_minutes: u32,
    /// Extra seconds captured after the save request (0..=10).
    pub post_roll_seconds: u32,
    /// Empty means "use the default Videos\\SMOZ Launcher\\Clips".
    pub clips_folder: String,
    /// Storage cap for the rolling buffer in GB.
    pub max_storage_gb: u32,
    pub capture_mode: ClipCaptureMode,
    /// Bake the SMOZ overlay into clips. Off by default: capturing the overlay
    /// costs extra compositing work and is rarely wanted in a saved clip.
    #[serde(default)]
    pub include_overlay: bool,
    /// Global hotkey that saves a clip. Empty disables the hotkey.
    pub hotkey: String,
    /// Optional shortcut that always saves five minutes.
    #[serde(default)]
    pub save_5_min_hotkey: String,
    /// Shortcut that bookmarks the current point in the rolling buffer.
    #[serde(default = "default_bookmark_hotkey")]
    pub bookmark_hotkey: String,
    /// Play a short synthesized chime when a clip is saved.
    pub save_sound: bool,
    /// System / game-only / off.
    pub audio_mode: ClipAudioMode,
    /// Record the default microphone on a second audio track.
    pub microphone: bool,
    /// Microphone track volume, 0.0..=2.0 (1.0 = unity).
    pub microphone_level: f32,
    #[serde(default)]
    pub frame_mode: ClipFrameMode,
    #[serde(default)]
    pub fit_background: FitBackground,
}

fn settings_version() -> u32 {
    3
}

fn default_save_length_minutes() -> u32 {
    2
}

fn default_bookmark_hotkey() -> String {
    "Shift+F8".to_string()
}

fn migrate_settings(mut settings: ClipSettings) -> ClipSettings {
    // v1 predates `include_overlay`; v2 defaulted it to ON, which bakes the HUD
    // into every clip. Both now migrate to OFF (the new default).
    if settings.version <= 2 {
        settings.include_overlay = false;
    }
    settings.version = settings_version();
    settings.sanitized()
}

impl Default for ClipSettings {
    fn default() -> Self {
        Self {
            version: settings_version(),
            enabled: false,
            height: 1080,
            fps: 60,
            bitrate_mbps: 12,
            encoder: ClipEncoder::Auto,
            save_length_minutes: default_save_length_minutes(),
            post_roll_seconds: 0,
            clips_folder: String::new(),
            max_storage_gb: 10,
            capture_mode: ClipCaptureMode::GameWindow,
            include_overlay: false,
            hotkey: "F8".to_string(),
            save_5_min_hotkey: String::new(),
            bookmark_hotkey: default_bookmark_hotkey(),
            save_sound: false,
            audio_mode: ClipAudioMode::GameOnly,
            microphone: false,
            microphone_level: 1.0,
            frame_mode: ClipFrameMode::Fit,
            fit_background: FitBackground::Blur,
        }
    }
}

impl ClipSettings {
    pub fn sanitized(mut self) -> Self {
        self.version = settings_version();
        self.hotkey = self.hotkey.trim().to_string();
        self.save_5_min_hotkey = self.save_5_min_hotkey.trim().to_string();
        self.bookmark_hotkey = self.bookmark_hotkey.trim().to_string();
        self.height = 1080;
        self.fps = 60;
        self.bitrate_mbps = self.bitrate_mbps.clamp(8, 20);
        if !matches!(self.save_length_minutes, 1 | 2 | 3 | 5) {
            self.save_length_minutes = default_save_length_minutes();
        }
        self.post_roll_seconds = self.post_roll_seconds.min(10);
        self.max_storage_gb = self.max_storage_gb.clamp(1, 100);
        self.microphone_level = self.microphone_level.clamp(0.0, 2.0);
        if self.encoder == ClipEncoder::Cpu {
            self.encoder = ClipEncoder::Auto;
        }
        self
    }

    pub fn retention_seconds(&self) -> u32 {
        let minutes = self
            .save_length_minutes
            .max(if self.save_5_min_hotkey.is_empty() {
                0
            } else {
                5
            })
            .saturating_mul(60);
        minutes.saturating_add(self.post_roll_seconds)
    }

    pub fn estimated_buffer_bytes(&self) -> u64 {
        u64::from(self.bitrate_bps())
            .saturating_mul(u64::from(self.retention_seconds()))
            .saturating_mul(120)
            / 800
    }

    pub fn load(app: &AppHandle) -> Self {
        let loaded = app.store(STORE_FILE).ok().and_then(|store| {
            store
                .get(STORE_KEY)
                .and_then(|value| serde_json::from_value::<ClipSettings>(value).ok())
        });
        match loaded {
            Some(settings) if settings.version < settings_version() => migrate_settings(settings),
            Some(settings) if settings.version == settings_version() => settings.sanitized(),
            // Unknown/newer versions fall back to defaults rather than guessing.
            _ => Self::default(),
        }
    }

    pub fn persist(&self, app: &AppHandle) -> Result<(), String> {
        let store = app
            .store(STORE_FILE)
            .map_err(|error| format!("Could not open the clip settings: {error}"))?;
        let value = serde_json::to_value(self)
            .map_err(|error| format!("Could not encode the clip settings: {error}"))?;
        store.set(STORE_KEY, value);
        store
            .save()
            .map_err(|error| format!("Could not save the clip settings: {error}"))
    }

    /// Segment length. Short segments keep the ring buffer precise.
    pub fn segment_seconds(&self) -> u32 {
        1
    }

    /// Video bitrate in bits per second.
    pub fn bitrate_bps(&self) -> u32 {
        self.bitrate_mbps.saturating_mul(1_000_000)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BufferState {
    /// No game session, or clips are disabled.
    Idle,
    /// ffmpeg is starting / probing the window.
    Starting,
    /// Segments are being written.
    Running,
    /// Buffer stopped because of an error; see `message`.
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipBufferStatus {
    pub state: BufferState,
    pub running: bool,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub session_id: Option<String>,
    pub segments: usize,
    pub buffered_seconds: f64,
    pub buffered_bytes: u64,
    pub encoder: Option<String>,
    pub message: Option<String>,
    /// Why the global hotkey could not be registered, if that happened.
    pub hotkey_error: Option<String>,
    /// Total size of the clips folder on disk, in bytes.
    pub storage_bytes: u64,
    /// Configured storage limit, in bytes.
    pub max_storage_bytes: u64,
    pub save_length_minutes: u32,
    pub frame_mode: ClipFrameMode,
    pub fit_background: FitBackground,
}

impl ClipBufferStatus {
    pub fn idle() -> Self {
        Self {
            state: BufferState::Idle,
            running: false,
            game_id: None,
            game_name: None,
            session_id: None,
            segments: 0,
            buffered_seconds: 0.0,
            buffered_bytes: 0,
            encoder: None,
            message: None,
            hotkey_error: None,
            storage_bytes: 0,
            max_storage_bytes: 0,
            save_length_minutes: default_save_length_minutes(),
            frame_mode: ClipFrameMode::Fit,
            fit_background: FitBackground::Blur,
        }
    }

    pub fn from_snapshot(snapshot: &ClipBufferStatus) -> Self {
        snapshot.clone()
    }
}

/// Owns the ffmpeg sidecar and the rolling segment list.
pub struct ClipBufferService {
    inner: Mutex<buffer::BufferInner>,
    /// Serializes full clip saves (post-roll + encoding) without blocking the
    /// buffer lock.
    save_lock: Mutex<()>,
    /// Last accepted hotkey press, used for the 1.5 s cooldown.
    last_hotkey: Mutex<Option<std::time::Instant>>,
    /// Registration error to surface in the UI.
    hotkey_error: Mutex<Option<String>>,
    registered_hotkeys: Mutex<Vec<String>>,
}

impl Default for ClipBufferService {
    fn default() -> Self {
        Self {
            inner: Mutex::new(buffer::BufferInner::default()),
            save_lock: Mutex::new(()),
            last_hotkey: Mutex::new(None),
            hotkey_error: Mutex::new(None),
            registered_hotkeys: Mutex::new(Vec::new()),
        }
    }
}

/// Minimum spacing between hotkey-triggered saves.
const HOTKEY_COOLDOWN: std::time::Duration = std::time::Duration::from_millis(1500);

impl ClipBufferService {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the configured save hotkey. Safe to call repeatedly.
    ///
    /// Returns the registration error (e.g. the key is already taken by another
    /// app) so the UI can show it.
    pub fn register_hotkey(&self, app: &AppHandle, settings: &ClipSettings) -> Option<String> {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;

        let desired = [
            settings.hotkey.trim(),
            settings.save_5_min_hotkey.trim(),
            settings.bookmark_hotkey.trim(),
        ]
        .into_iter()
        .filter(|hotkey| !hotkey.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
        let current = self
            .registered_hotkeys
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default();
        if current == desired {
            return self
                .hotkey_error
                .lock()
                .ok()
                .and_then(|value| value.clone());
        }

        for previous in current {
            let _ = app.global_shortcut().unregister(previous.as_str());
        }

        let mut registered = Vec::new();
        let mut errors = Vec::new();
        for hotkey in desired {
            if registered.iter().any(|value: &String| value == &hotkey) {
                errors.push(format!(
                    "{hotkey} is assigned to more than one clip action."
                ));
                continue;
            }
            match app.global_shortcut().register(hotkey.as_str()) {
                Ok(()) => registered.push(hotkey),
                Err(error) => errors.push(format!(
                    "Could not register {hotkey}: {error}. Another app may already use this key."
                )),
            }
        }
        if let Ok(mut guard) = self.registered_hotkeys.lock() {
            *guard = registered;
        }
        let error = (!errors.is_empty()).then(|| errors.join(" "));
        if let Ok(mut guard) = self.hotkey_error.lock() {
            *guard = error.clone();
        }
        error
    }

    /// Handles a global shortcut press. Returns `true` when the key belongs to
    /// the clip save action.
    pub fn handle_shortcut(
        &self,
        app: &AppHandle,
        shortcut: &tauri_plugin_global_shortcut::Shortcut,
    ) -> bool {
        let settings = ClipSettings::load(app);
        if !settings.enabled {
            return false;
        }
        let matches = |value: &str| {
            !value.trim().is_empty()
                && value
                    .parse::<tauri_plugin_global_shortcut::Shortcut>()
                    .is_ok_and(|parsed| parsed.mods == shortcut.mods && parsed.key == shortcut.key)
        };
        let save_length = if matches(&settings.hotkey) {
            Some(settings.save_length_minutes.saturating_mul(60))
        } else if matches(&settings.save_5_min_hotkey) {
            Some(5 * 60)
        } else {
            None
        };
        let bookmark = save_length.is_none() && matches(&settings.bookmark_hotkey);
        if save_length.is_none() && !bookmark {
            return false;
        }

        // Ignore when no game session is active.
        if !self.is_running() {
            let _ = app.emit(
                "clip-error",
                "No game session is active, so there is nothing to save.",
            );
            return true;
        }

        if bookmark {
            let result = match self.inner.lock() {
                Ok(mut inner) => {
                    inner.bookmarks.push(std::time::SystemTime::now());
                    Ok(())
                }
                Err(error) => Err(format!("Could not bookmark this replay: {error}")),
            };
            match result {
                Ok(()) => {
                    let _ = app.emit("clip-bookmarked", ());
                }
                Err(message) => {
                    let _ = app.emit("clip-error", &message);
                }
            }
            return true;
        }

        // 1.5 s cooldown so mashing the key cannot queue up saves.
        if let Ok(mut last) = self.last_hotkey.lock() {
            if let Some(previous) = *last {
                if previous.elapsed() < HOTKEY_COOLDOWN {
                    return true;
                }
            }
            *last = Some(std::time::Instant::now());
        }

        let _ = app.emit("clip-saving", ());
        let pre = save_length.unwrap_or(2 * 60);
        let post = settings.post_roll_seconds;
        let app = app.clone();
        // Saving does disk work (post-roll wait + concat); never block the
        // shortcut callback thread.
        std::thread::spawn(move || {
            let Some(service) = app.try_state::<ClipBufferService>() else {
                return;
            };
            match service.save(&app, pre, post) {
                Ok(clip) => {
                    if settings.save_sound {
                        let _ = app.emit("clip-save-sound", ());
                    }
                    let _ = app.emit("clip-saved-ui", &clip);
                }
                Err(error) => {
                    let _ = app.emit("clip-error", &error);
                }
            }
        });
        true
    }

    /// Applies side effects recorded under the buffer lock. Overlay calls and
    /// events never run while the lock is held.
    fn apply_effects(
        &self,
        app: &AppHandle,
        effects: buffer::BufferEffects,
        started_status: Option<ClipBufferStatus>,
    ) {
        if let Some(excluded) = effects.overlay_excluded {
            if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
                overlay.set_capture_excluded(app, excluded);
            }
        }
        if effects.stopped {
            let _ = app.emit("clip-buffer-stopped", ());
        }
        if effects.started {
            let status = started_status
                .or_else(|| self.inner.lock().ok().map(|inner| buffer::status(&inner)));
            if let Some(status) = status {
                let _ = app.emit("clip-buffer-started", status);
            }
        }
    }

    /// Starts a buffer for a game session if clips are enabled. Idempotent.
    pub fn start_for_session(
        &self,
        app: &AppHandle,
        game_id: &str,
        game_name: &str,
        session_id: &str,
    ) {
        let settings = ClipSettings::load(app);
        let mut effects = buffer::BufferEffects::default();
        let started_status = match self.inner.lock() {
            Ok(mut inner) => {
                buffer::start_for_session(
                    app, &mut inner, &settings, game_id, game_name, session_id, &mut effects,
                );
                effects.started.then(|| buffer::status(&inner))
            }
            Err(_) => None,
        };
        if effects.overlay_excluded.is_some() || effects.stopped || effects.started {
            self.apply_effects(app, effects, started_status);
        }
    }

    /// Stops the buffer, if any. Kills the sidecar and removes temp segments.
    pub fn stop(&self, app: &AppHandle) {
        let mut effects = buffer::BufferEffects::default();
        if let Ok(mut inner) = self.inner.lock() {
            buffer::stop(app, &mut inner, &mut effects);
        }
        self.apply_effects(app, effects, None);
    }

    /// Stops only when the buffer belongs to `game_id`.
    pub fn stop_for_game(&self, app: &AppHandle, game_id: &str) {
        let mut effects = buffer::BufferEffects::default();
        if let Ok(mut inner) = self.inner.lock() {
            if inner.game_id.as_deref() == Some(game_id) {
                buffer::stop(app, &mut inner, &mut effects);
            }
        }
        if effects.overlay_excluded.is_some() || effects.stopped {
            self.apply_effects(app, effects, None);
        }
    }

    /// Periodic maintenance: refresh segments, detect a dead encoder.
    ///
    /// Uses `try_lock` so a long-running `clip_save` (post-roll + concat) never
    /// stalls the session monitor that calls this every 2 seconds.
    pub fn tick(&self, app: &AppHandle) {
        let settings = ClipSettings::load(app);
        let mut effects = buffer::BufferEffects::default();
        let started_status = if let Ok(mut inner) = self.inner.try_lock() {
            buffer::tick(app, &mut inner, &settings, &mut effects);
            effects.started.then(|| buffer::status(&inner))
        } else {
            None
        };
        if effects.overlay_excluded.is_some() || effects.stopped || effects.started {
            self.apply_effects(app, effects, started_status);
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.child.is_some())
            .unwrap_or(false)
    }

    pub fn active_game_id(&self) -> Option<String> {
        self.inner.lock().ok()?.game_id.clone()
    }

    /// Snapshot used by `clip_buffer_status`.
    ///
    /// Deliberately does NOT walk the clips folder: the overlay polls this every
    /// few seconds and a recursive scan would be wasteful. Use
    /// `clip_storage_usage` for the disk number.
    pub fn status(&self, app: &AppHandle) -> ClipBufferStatus {
        let settings = ClipSettings::load(app);
        let mut status = match self.inner.lock() {
            Ok(inner) => buffer::status(&inner),
            Err(_) => ClipBufferStatus {
                state: BufferState::Error,
                running: false,
                game_id: None,
                game_name: None,
                session_id: None,
                segments: 0,
                buffered_seconds: 0.0,
                buffered_bytes: 0,
                encoder: None,
                message: Some("The clip buffer is unavailable.".to_string()),
                hotkey_error: None,
                storage_bytes: 0,
                max_storage_bytes: 0,
                save_length_minutes: settings.save_length_minutes,
                frame_mode: settings.frame_mode,
                fit_background: settings.fit_background,
            },
        };
        status.hotkey_error = self.hotkey_error();
        status.max_storage_bytes = u64::from(settings.max_storage_gb) * 1024 * 1024 * 1024;
        status.save_length_minutes = settings.save_length_minutes;
        status.frame_mode = settings.frame_mode;
        status.fit_background = settings.fit_background;
        status
    }

    /// Bytes used by the clips folder and the configured limit.
    pub fn storage_usage(&self, app: &AppHandle) -> (u64, u64) {
        let settings = ClipSettings::load(app);
        let used = clips_dir(app, &settings)
            .map(|dir| dir_size(&dir))
            .unwrap_or(0);
        (
            used,
            u64::from(settings.max_storage_gb) * 1024 * 1024 * 1024,
        )
    }

    /// Saves the last `pre_seconds` (+ `post_seconds` post-roll) to disk.
    ///
    /// Only short snapshots touch `inner`; the post-roll wait and all ffmpeg
    /// work run without the buffer lock held.
    pub fn save(
        &self,
        app: &AppHandle,
        pre_seconds: u32,
        post_seconds: u32,
    ) -> Result<Clip, String> {
        let _save_guard = self
            .save_lock
            .try_lock()
            .map_err(|_| "A clip is already being saved.".to_string())?;
        let settings = ClipSettings::load(app);
        let requested_at = std::time::SystemTime::now();
        let post = post_seconds.min(10);
        if post > 0 {
            let deadline = std::time::Instant::now()
                + std::time::Duration::from_secs(u64::from(post) + u64::from(buffer::SEGMENT_SECONDS));
            while std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let Ok(mut inner) = self.inner.lock() else {
                    break;
                };
                if inner.child.is_none() {
                    break;
                }
                buffer::refresh_segments(&mut inner, &settings);
            }
        }

        let mut effects = buffer::BufferEffects::default();
        let preparation = match self.inner.lock() {
            Ok(mut inner) => {
                buffer::prepare_save(app, &mut inner, &settings, pre_seconds, requested_at, &mut effects)
            }
            Err(_) => Err("The clip buffer is unavailable.".to_string()),
        };
        match preparation {
            Ok(buffer::SaveStart::Ready(plan)) => {
                self.apply_effects(app, effects, None);
                let (clip, clip_end) = buffer::finish_save(app, *plan)?;
                if let Some(end) = clip_end {
                    if let Ok(mut inner) = self.inner.lock() {
                        inner.bookmarks.retain(|marker| *marker > end);
                    }
                }
                let _ = app.emit(buffer::EVENT_SAVED, &clip);
                Ok(clip)
            }
            Ok(buffer::SaveStart::Stopped(message)) => {
                self.apply_effects(app, effects, None);
                Err(message)
            }
            Err(error) => {
                self.apply_effects(app, effects, None);
                Err(error)
            }
        }
    }

    /// Re-applies settings; restarts the buffer if it was running.
    pub fn apply_settings(
        &self,
        app: &AppHandle,
        settings: ClipSettings,
    ) -> Result<ClipBufferStatus, String> {
        settings.persist(app)?;
        let _ = self.register_hotkey(app, &settings);
        let mut effects = buffer::BufferEffects::default();
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "The clip buffer is unavailable.".to_string())?;
        buffer::apply_settings(app, &mut inner, &settings, &mut effects);
        let mut status = buffer::status(&inner);
        let started_status = effects.started.then(|| status.clone());
        drop(inner);
        self.apply_effects(app, effects, started_status);
        status.hotkey_error = self.hotkey_error();
        status.max_storage_bytes = u64::from(settings.max_storage_gb) * 1024 * 1024 * 1024;
        status.save_length_minutes = settings.save_length_minutes;
        status.frame_mode = settings.frame_mode;
        status.fit_background = settings.fit_background;
        Ok(status)
    }

    pub fn hotkey_error(&self) -> Option<String> {
        self.hotkey_error
            .lock()
            .ok()
            .and_then(|value| value.clone())
    }
}

/// Default clips folder: `<Videos>\SMOZ Launcher\Clips`.
pub fn default_clips_dir(app: &AppHandle) -> PathBuf {
    use tauri::Manager;
    app.path()
        .video_dir()
        .or_else(|_| app.path().app_data_dir())
        .map(|base| base.join("SMOZ Launcher").join("Clips"))
        .unwrap_or_else(|_| PathBuf::from("Clips"))
}

/// Resolved clips folder for `settings` (creating it).
pub fn clips_dir(app: &AppHandle, settings: &ClipSettings) -> Result<PathBuf, String> {
    let dir = if settings.clips_folder.trim().is_empty() {
        default_clips_dir(app)
    } else {
        PathBuf::from(settings.clips_folder.trim())
    };
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Could not create the clips folder: {error}"))?;
    Ok(dir)
}

/// Temp folder used for rolling segments.
pub fn buffer_dir(app: &AppHandle) -> PathBuf {
    use tauri::Manager;
    app.path()
        .app_cache_dir()
        .map(|base| base.join("clip-buffer"))
        .unwrap_or_else(|_| std::env::temp_dir().join("smoz-clip-buffer"))
}

/// Sanitizes a game name for use as a folder name.
pub(crate) fn sanitize_component(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '(' | ')') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|ch: char| ch.is_whitespace() || ch == '.' || ch == '_');
    if trimmed.is_empty() {
        "Game".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

/// Recursively sums the size of `dir` in bytes.
pub fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => dir_size(&path),
                Ok(meta) => meta.len(),
                Err(_) => 0,
            }
        })
        .sum()
}

/// Removes every file in `dir` (used for startup/exit cleanup).
pub(crate) fn clean_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// `clips` table row (also serialized to the frontend).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub game_id: Option<String>,
    #[serde(default)]
    pub game_name: Option<String>,
    pub session_id: Option<String>,
    pub path: String,
    pub thumb_path: Option<String>,
    pub duration_s: f64,
    pub size_bytes: i64,
    pub offset_in_session_s: i64,
    pub favorite: bool,
    pub created_at: String,
    pub kind: ClipKind,
    pub parent_id: Option<String>,
    pub source_width: Option<u32>,
    pub source_height: Option<u32>,
    pub frame_mode: ClipFrameMode,
    pub markers: Vec<f64>,
    pub edit: Option<ClipEditDecision>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClipEditDecision {
    #[serde(default)]
    pub segments: Vec<ClipEditSegment>,
    #[serde(default)]
    pub fade_in_seconds: f64,
    #[serde(default)]
    pub fade_out_seconds: f64,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClipEditSegment {
    pub clip_id: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
}
