use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{ErrorKind, SampleFormat, SizedSample, Stream, StreamConfig};
use df::tract::{DfTract, RuntimeParams};
use ndarray::Array2;
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::HeapRb;
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use super::{devices, trace};
use crate::vlog;

const MODEL_RATE: u32 = 48_000;
const MODEL_HOP: usize = 480;
const RING_BUFFER_SAMPLES: usize = 4096;
const LEVEL_INTERVAL_FRAMES: usize = 5;
const MIN_RESTART_UPTIME: Duration = Duration::from_secs(3);
const RESTART_LIMIT: usize = 5;
const RESTART_WINDOW: Duration = Duration::from_secs(10);
const RESTART_BACKOFF_START: Duration = Duration::from_millis(500);
const RESTART_BACKOFF_MAX: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioSettings {
    pub input_id: String,
    pub output_id: String,
    pub monitor_enabled: bool,
    pub monitor_output_id: String,
    pub auto_start: bool,
    pub denoise_enabled: bool,
    pub noise_gate_enabled: bool,
    pub atten_lim_db: f32,
    pub post_filter_beta: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            input_id: String::new(),
            output_id: String::new(),
            monitor_enabled: false,
            monitor_output_id: String::new(),
            auto_start: false,
            denoise_enabled: true,
            noise_gate_enabled: true,
            atten_lim_db: 30.0,
            post_filter_beta: 0.02,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioEngineState {
    pub settings: AudioSettings,
    pub running: bool,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceLevel {
    input_db: f32,
    output_db: f32,
    cpu_percent: f32,
    latency_ms: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EngineStatus {
    running: bool,
    message: String,
}

#[derive(Clone)]
pub struct AudioEngine {
    inner: Arc<AudioEngineInner>,
}

struct AudioEngineInner {
    app: AppHandle,
    settings_path: PathBuf,
    settings: Mutex<AudioSettings>,
    params: Arc<DspParams>,
    operation: Mutex<()>,
    session: Mutex<Option<SessionHandle>>,
}

struct DspParams {
    atten_lim_db: AtomicU32,
    post_filter_beta: AtomicU32,
    enabled: AtomicBool,
    gate_enabled: AtomicBool,
}

struct SessionHandle {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

struct Pipeline {
    input_stream: Option<Stream>,
    output_stream: Option<Stream>,
    monitor_stream: Option<Stream>,
    stop_dsp: Arc<AtomicBool>,
    dsp_worker: Option<JoinHandle<()>>,
    callback_error: Arc<AtomicBool>,
    error_detail: Arc<Mutex<Option<String>>>,
    input_id: String,
    output_id: String,
    monitor_id: Option<String>,
    input_rate: u32,
    output_rate: u32,
    monitor_rate: Option<u32>,
}

impl AudioEngine {
    pub fn new(app: AppHandle, settings_path: PathBuf) -> Result<Self, String> {
        let settings = load_settings(&settings_path)?;
        trace::init(&settings_path);
        vlog!(
            "settings loaded: path={} inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?} autoStart={} denoiseEnabled={} noiseGateEnabled={} attenLimDb={} postFilterBeta={}",
            settings_path.display(),
            settings.input_id,
            settings.output_id,
            settings.monitor_enabled,
            settings.monitor_output_id,
            settings.auto_start,
            settings.denoise_enabled,
            settings.noise_gate_enabled,
            settings.atten_lim_db,
            settings.post_filter_beta
        );
        let params = Arc::new(DspParams::new(&settings));
        Ok(Self {
            inner: Arc::new(AudioEngineInner {
                app,
                settings_path,
                settings: Mutex::new(settings),
                params,
                operation: Mutex::new(()),
                session: Mutex::new(None),
            }),
        })
    }

    pub fn state(&self) -> Result<AudioEngineState, String> {
        let settings = self
            .inner
            .settings
            .lock()
            .map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?
            .clone();
        let running = self.is_running()?;
        Ok(AudioEngineState {
            settings,
            running,
            status: if running {
                "Voice denoising is running.".to_owned()
            } else {
                "Voice denoising is stopped.".to_owned()
            },
        })
    }

    pub fn is_running(&self) -> Result<bool, String> {
        let session = self.inner.session.lock().map_err(|_| {
            "Voice engine state is unavailable because its lock was poisoned.".to_owned()
        })?;
        Ok(session
            .as_ref()
            .is_some_and(|session| session.alive.load(Ordering::Acquire)))
    }

    pub fn start(&self, input_id: String, output_id: String) -> Result<(), String> {
        let _operation = self.inner.operation.lock().map_err(|_| {
            "Voice engine control is unavailable because its lock was poisoned.".to_owned()
        })?;
        if self.is_running()? {
            let settings = self.inner.settings.lock().map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?;
            if settings.input_id == input_id && settings.output_id == output_id {
                return Ok(());
            }
        }
        self.start_locked(input_id, output_id)
    }

    fn start_locked(&self, input_id: String, output_id: String) -> Result<(), String> {
        vlog!(
            "start_locked: request inputId={:?} outputId={:?}",
            input_id,
            output_id
        );
        self.stop_locked()?;
        {
            let mut settings = self.inner.settings.lock().map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?;
            settings.input_id = input_id;
            settings.output_id = output_id;
            self.inner.params.apply(&settings);
            save_settings(&self.inner.settings_path, &settings)?;
        }

        let settings = self
            .inner
            .settings
            .lock()
            .map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?
            .clone();
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let worker = spawn_session(
            self.inner.app.clone(),
            settings,
            Arc::clone(&self.inner.params),
            Arc::clone(&stop),
            Arc::clone(&alive),
            ready_sender,
        )?;

        match ready_receiver.recv_timeout(Duration::from_secs(60)) {
            Ok(Ok(())) => {
                vlog!("start_locked: session ready");
                let mut session = self.inner.session.lock().map_err(|_| {
                    "Voice engine state is unavailable because its lock was poisoned.".to_owned()
                })?;
                *session = Some(SessionHandle {
                    stop,
                    alive,
                    worker,
                });
                Ok(())
            }
            Ok(Err(error)) => {
                vlog!("start_locked: session failed to start: {error}");
                stop.store(true, Ordering::Release);
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                vlog!("start_locked: timed out waiting for session ready: {error}");
                stop.store(true, Ordering::Release);
                let _ = worker.join();
                Err(format!("Voice engine did not start in time: {error}"))
            }
        }
    }

    pub fn stop(&self) -> Result<(), String> {
        let _operation = self.inner.operation.lock().map_err(|_| {
            "Voice engine control is unavailable because its lock was poisoned.".to_owned()
        })?;
        self.stop_locked()
    }

    fn stop_locked(&self) -> Result<(), String> {
        let session = self
            .inner
            .session
            .lock()
            .map_err(|_| {
                "Voice engine state is unavailable because its lock was poisoned.".to_owned()
            })?
            .take();
        if let Some(session) = session {
            session.stop.store(true, Ordering::Release);
            session
                .worker
                .join()
                .map_err(|_| "Voice engine worker stopped unexpectedly.".to_owned())?;
        }
        emit_status(&self.inner.app, false, "Voice denoising is stopped.");
        Ok(())
    }

    pub fn set_params(
        &self,
        atten_lim_db: f32,
        post_filter_beta: f32,
        enabled: bool,
    ) -> Result<(), String> {
        if !atten_lim_db.is_finite() || !(0.0..=100.0).contains(&atten_lim_db) {
            return Err("Attenuation limit must be between 0 and 100 dB.".to_owned());
        }
        if !post_filter_beta.is_finite() || !(0.0..=1.0).contains(&post_filter_beta) {
            return Err("Post-filter beta must be between 0 and 1.".to_owned());
        }

        let mut settings = self.inner.settings.lock().map_err(|_| {
            "Voice settings are unavailable because their lock was poisoned.".to_owned()
        })?;
        settings.atten_lim_db = atten_lim_db;
        settings.post_filter_beta = post_filter_beta;
        settings.denoise_enabled = enabled;
        self.inner.params.apply(&settings);
        save_settings(&self.inner.settings_path, &settings)
    }

    pub fn set_noise_gate(&self, enabled: bool) -> Result<(), String> {
        let mut settings = self.inner.settings.lock().map_err(|_| {
            "Voice settings are unavailable because their lock was poisoned.".to_owned()
        })?;
        settings.noise_gate_enabled = enabled;
        self.inner.params.apply(&settings);
        save_settings(&self.inner.settings_path, &settings)
    }

    pub fn set_preferences(
        &self,
        input_id: String,
        output_id: String,
        monitor_enabled: bool,
        monitor_output_id: String,
        auto_start: bool,
    ) -> Result<(), String> {
        let _operation = self.inner.operation.lock().map_err(|_| {
            "Voice engine control is unavailable because its lock was poisoned.".to_owned()
        })?;
        let was_running = self.is_running()?;
        let restart = {
            let settings = self.inner.settings.lock().map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?;
            was_running
                && (settings.input_id != input_id
                    || settings.output_id != output_id
                    || settings.monitor_enabled != monitor_enabled
                    || (monitor_enabled && settings.monitor_output_id != monitor_output_id))
        };
        vlog!(
            "set_preferences: wasRunning={was_running} restart={restart} inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?} autoStart={}",
            input_id,
            output_id,
            monitor_enabled,
            monitor_output_id,
            auto_start
        );
        if restart {
            self.stop_locked()?;
        }
        {
            let mut settings = self.inner.settings.lock().map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?;
            settings.input_id = input_id;
            settings.output_id = output_id;
            settings.monitor_enabled = monitor_enabled;
            settings.monitor_output_id = monitor_output_id;
            settings.auto_start = auto_start;
            save_settings(&self.inner.settings_path, &settings)?;
        }
        if restart {
            let settings = self
                .inner
                .settings
                .lock()
                .map_err(|_| {
                    "Voice settings are unavailable because their lock was poisoned.".to_owned()
                })?
                .clone();
            self.start_locked(settings.input_id, settings.output_id)?;
        }
        Ok(())
    }

    pub fn toggle(&self) -> Result<bool, String> {
        let _operation = self.inner.operation.lock().map_err(|_| {
            "Voice engine control is unavailable because its lock was poisoned.".to_owned()
        })?;
        if self.is_running()? {
            self.stop_locked()?;
            return Ok(false);
        }
        let settings = self
            .inner
            .settings
            .lock()
            .map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?
            .clone();
        self.start_locked(settings.input_id, settings.output_id)?;
        Ok(true)
    }

    pub fn start_automatically(&self) -> Result<(), String> {
        let _operation = self.inner.operation.lock().map_err(|_| {
            "Voice engine control is unavailable because its lock was poisoned.".to_owned()
        })?;
        let settings = self
            .inner
            .settings
            .lock()
            .map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?
            .clone();
        if settings.auto_start {
            vlog!(
                "start_automatically: autoStart=true -> starting session before any manual START inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?}",
                settings.input_id,
                settings.output_id,
                settings.monitor_enabled,
                settings.monitor_output_id
            );
            self.start_locked(settings.input_id, settings.output_id)?;
        } else {
            vlog!("start_automatically: autoStart=false, not starting");
        }
        Ok(())
    }

    pub fn start_saved(&self) -> Result<(), String> {
        let settings = self
            .inner
            .settings
            .lock()
            .map_err(|_| {
                "Voice settings are unavailable because their lock was poisoned.".to_owned()
            })?
            .clone();
        self.start(settings.input_id, settings.output_id)
    }
}

impl Drop for AudioEngineInner {
    fn drop(&mut self) {
        if let Ok(session) = self.session.get_mut() {
            if let Some(session) = session.take() {
                session.stop.store(true, Ordering::Release);
                let _ = session.worker.join();
            }
        }
    }
}

impl DspParams {
    fn new(settings: &AudioSettings) -> Self {
        Self {
            atten_lim_db: AtomicU32::new(settings.atten_lim_db.to_bits()),
            post_filter_beta: AtomicU32::new(settings.post_filter_beta.to_bits()),
            enabled: AtomicBool::new(settings.denoise_enabled),
            gate_enabled: AtomicBool::new(settings.noise_gate_enabled),
        }
    }

    fn apply(&self, settings: &AudioSettings) {
        self.atten_lim_db
            .store(settings.atten_lim_db.to_bits(), Ordering::Release);
        self.post_filter_beta
            .store(settings.post_filter_beta.to_bits(), Ordering::Release);
        self.enabled
            .store(settings.denoise_enabled, Ordering::Release);
        self.gate_enabled
            .store(settings.noise_gate_enabled, Ordering::Release);
    }
}

fn load_settings(path: &PathBuf) -> Result<AudioSettings, String> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut settings: AudioSettings = serde_json::from_slice(&bytes)
                .map_err(|error| format!("Could not parse voice settings: {error}"))?;
            sanitize_settings(&mut settings);
            Ok(settings)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AudioSettings::default()),
        Err(error) => Err(format!("Could not read voice settings: {error}")),
    }
}

fn save_settings(path: &PathBuf, settings: &AudioSettings) -> Result<(), String> {
    vlog!(
        "settings save: path={} inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?} autoStart={} denoiseEnabled={} noiseGateEnabled={} attenLimDb={} postFilterBeta={}",
        path.display(),
        settings.input_id,
        settings.output_id,
        settings.monitor_enabled,
        settings.monitor_output_id,
        settings.auto_start,
        settings.denoise_enabled,
        settings.noise_gate_enabled,
        settings.atten_lim_db,
        settings.post_filter_beta
    );
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|error| format!("Could not serialize voice settings: {error}"))?;
    std::fs::write(path, bytes).map_err(|error| format!("Could not save voice settings: {error}"))
}

fn sanitize_settings(settings: &mut AudioSettings) {
    if !settings.atten_lim_db.is_finite() {
        settings.atten_lim_db = AudioSettings::default().atten_lim_db;
    }
    settings.atten_lim_db = settings.atten_lim_db.clamp(0.0, 100.0);
    if !settings.post_filter_beta.is_finite() {
        settings.post_filter_beta = AudioSettings::default().post_filter_beta;
    }
    settings.post_filter_beta = settings.post_filter_beta.clamp(0.0, 1.0);
}

fn spawn_session(
    app: AppHandle,
    settings: AudioSettings,
    params: Arc<DspParams>,
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), String>>,
) -> Result<JoinHandle<()>, String> {
    thread::Builder::new()
        .name("smoz-voice-control".to_owned())
        .spawn(move || {
            run_session(app, settings, params, stop, alive, ready);
        })
        .map_err(|error| format!("Could not start voice engine worker: {error}"))
}

fn run_session(
    app: AppHandle,
    settings: AudioSettings,
    params: Arc<DspParams>,
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), String>>,
) {
    let mut is_initial_start = true;
    let mut attempt = 0_u32;
    let mut pipeline_starts: Vec<Instant> = Vec::new();
    let mut restart_times: Vec<Instant> = Vec::new();
    let mut restart_backoff = RESTART_BACKOFF_START;
    while !stop.load(Ordering::Acquire) {
        attempt += 1;
        vlog!(
            "pipeline attempt #{attempt}: inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?}",
            settings.input_id,
            settings.output_id,
            settings.monitor_enabled,
            settings.monitor_output_id
        );
        let pipeline = match create_pipeline(app.clone(), &settings, Arc::clone(&params)) {
            Ok(pipeline) => pipeline,
            Err(error) => {
                vlog!("pipeline attempt #{attempt} failed: {error}");
                if is_initial_start {
                    let _ = ready.send(Err(error));
                    alive.store(false, Ordering::Release);
                    return;
                }
                if !restart_allowed(&mut restart_times) {
                    emit_error(
                        &app,
                        &format!(
                            "Voice engine stopped after {RESTART_LIMIT} audio restarts within {} seconds. Last failure: {error}. Check the selected microphone and the Windows default recording device.",
                            RESTART_WINDOW.as_secs()
                        ),
                    );
                    break;
                }
                emit_status(&app, false, &format!("Audio device unavailable: {error}"));
                sleep_interruptible(&stop, restart_backoff);
                restart_backoff = (restart_backoff * 2).min(RESTART_BACKOFF_MAX);
                continue;
            }
        };

        if is_initial_start {
            if ready.send(Ok(())).is_err() {
                let mut pipeline = pipeline;
                pipeline.shutdown();
                alive.store(false, Ordering::Release);
                return;
            }
            is_initial_start = false;
        }
        let pipeline_started = Instant::now();
        emit_status(&app, true, "Voice denoising is running.");

        let mut pipeline = pipeline;
        let break_reason;
        loop {
            if stop.load(Ordering::Acquire) {
                break_reason = "stop requested";
                break;
            }
            if pipeline.callback_error.load(Ordering::Acquire) {
                break_reason = "stream error callback";
                break;
            }
            if pipeline_started.elapsed() >= MIN_RESTART_UPTIME
                && pipeline_needs_restart(&pipeline, &settings)
            {
                break_reason = "device change probe mismatch";
                break;
            }
            if pipeline
                .dsp_worker
                .as_ref()
                .is_some_and(JoinHandle::is_finished)
            {
                emit_error(&app, "The voice DSP worker exited unexpectedly.");
                break_reason = "DSP worker exited";
                break;
            }
            sleep_interruptible(&stop, Duration::from_secs(1));
        }

        let error_detail = pipeline
            .error_detail
            .lock()
            .ok()
            .and_then(|detail| detail.clone());
        pipeline_starts.push(pipeline_started);
        pipeline_starts.retain(|started| started.elapsed() <= Duration::from_secs(5));
        vlog!(
            "session loop break: reason={break_reason} pipelineUptime={:.3}s pipelinesStartedInLast5s={} streamError={error_detail:?}",
            pipeline_started.elapsed().as_secs_f64(),
            pipeline_starts.len()
        );

        let teardown_started = Instant::now();
        pipeline.shutdown();
        vlog!(
            "pipeline shutdown took {:.0} ms",
            teardown_started.elapsed().as_secs_f64() * 1000.0
        );
        if !stop.load(Ordering::Acquire) {
            if pipeline_started.elapsed() >= RESTART_WINDOW {
                restart_backoff = RESTART_BACKOFF_START;
            }
            if !restart_allowed(&mut restart_times) {
                let detail = error_detail.as_deref().unwrap_or(break_reason);
                emit_error(
                    &app,
                    &format!(
                        "Voice engine stopped after {RESTART_LIMIT} audio restarts within {} seconds. Last failure: {detail}. Check the selected microphone and the Windows default recording device.",
                        RESTART_WINDOW.as_secs()
                    ),
                );
                break;
            }
            emit_status(
                &app,
                false,
                "Audio device changed; reconnecting voice engine.",
            );
            sleep_interruptible(&stop, restart_backoff);
            restart_backoff = (restart_backoff * 2).min(RESTART_BACKOFF_MAX);
        }
    }
    alive.store(false, Ordering::Release);
    emit_status(&app, false, "Voice denoising is stopped.");
}

fn restart_allowed(restart_times: &mut Vec<Instant>) -> bool {
    let now = Instant::now();
    restart_times.push(now);
    restart_times.retain(|time| now.duration_since(*time) <= RESTART_WINDOW);
    restart_times.len() < RESTART_LIMIT
}

fn create_pipeline(
    app: AppHandle,
    settings: &AudioSettings,
    params: Arc<DspParams>,
) -> Result<Pipeline, String> {
    let input_device = devices::resolve_input_device(&settings.input_id)?;
    let output_device = devices::resolve_output_device(&settings.output_id)?;
    let input_id = devices::device_id(&input_device)?;
    let output_id = devices::device_id(&output_device)?;
    let input_name = input_device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_else(|error| format!("<name unavailable: {error}>"));
    let output_name = output_device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_else(|error| format!("<name unavailable: {error}>"));
    let input_is_cable_output = devices::is_cable_endpoint(&input_name, "cable output");
    let output_is_cable_input = devices::is_cable_endpoint(&output_name, "cable input");
    vlog!(
        "create_pipeline: input name={:?} id={:?} cableOutput={input_is_cable_output} | output name={:?} id={:?} cableInput={output_is_cable_input} | monitorEnabled={} monitorOutputId={:?}",
        input_name,
        input_id,
        output_name,
        output_id,
        settings.monitor_enabled,
        settings.monitor_output_id
    );
    if input_is_cable_output && output_is_cable_input {
        vlog!(
            "create_pipeline: WARNING VB-CABLE feedback loop: capturing CABLE Output while rendering to CABLE Input"
        );
    }
    let input_supported = input_device
        .default_input_config()
        .map_err(|error| format!("Could not configure microphone: {error}"))?;
    let output_supported = output_device
        .default_output_config()
        .map_err(|error| format!("Could not configure render device: {error}"))?;
    let input_rate = input_supported.sample_rate();
    let output_rate = output_supported.sample_rate();
    vlog!(
        "create_pipeline: inputConfig channels={} rate={} format={:?} bufferRange={:?} | outputConfig channels={} rate={} format={:?} bufferRange={:?}",
        input_supported.channels(),
        input_supported.sample_rate(),
        input_supported.sample_format(),
        input_supported.buffer_size(),
        output_supported.channels(),
        output_supported.sample_rate(),
        output_supported.sample_format(),
        output_supported.buffer_size()
    );
    let monitor = if settings.monitor_enabled {
        let device = devices::resolve_monitor_output_device(&settings.monitor_output_id)?;
        let id = devices::device_id(&device)?;
        let name = device
            .description()
            .map(|description| description.name().to_owned())
            .unwrap_or_else(|error| format!("<name unavailable: {error}>"));
        vlog!(
            "create_pipeline: monitor name={:?} id={:?} cableInput={}",
            name,
            id,
            devices::is_cable_endpoint(&name, "cable input")
        );
        if id == output_id {
            return Err(
                "Choose your headphones as the monitor output, not the same device used for VB-CABLE."
                    .to_owned(),
            );
        }
        let supported = device
            .default_output_config()
            .map_err(|error| format!("Could not configure headphone monitor: {error}"))?;
        Some((device, id, supported))
    } else {
        None
    };
    let input_config: StreamConfig = input_supported.clone().into();
    let output_config: StreamConfig = output_supported.clone().into();
    let callback_error = Arc::new(AtomicBool::new(false));
    let error_detail = Arc::new(Mutex::new(None));
    let input_ring = HeapRb::<f32>::new(RING_BUFFER_SAMPLES);
    let output_ring = HeapRb::<f32>::new(RING_BUFFER_SAMPLES);
    let (input_producer, input_consumer) = input_ring.split();
    let (output_producer, output_consumer) = output_ring.split();
    let mut output_routes = vec![(output_rate, output_producer)];

    let input_stream = build_input_stream(
        &input_device,
        &input_config,
        input_supported.sample_format(),
        input_producer,
        Arc::clone(&callback_error),
        Arc::clone(&error_detail),
        "microphone",
    )?;
    let output_stream = build_output_stream(
        &output_device,
        &output_config,
        output_supported.sample_format(),
        output_consumer,
        Arc::clone(&callback_error),
        Arc::clone(&error_detail),
        "render",
    )?;
    let (monitor_stream, monitor_id, monitor_rate) = if let Some((device, id, supported)) = monitor
    {
        let rate = supported.sample_rate();
        let config: StreamConfig = supported.clone().into();
        let ring = HeapRb::<f32>::new(RING_BUFFER_SAMPLES);
        let (producer, consumer) = ring.split();
        let stream = build_output_stream(
            &device,
            &config,
            supported.sample_format(),
            consumer,
            Arc::clone(&callback_error),
            Arc::clone(&error_detail),
            "monitor",
        )?;
        output_routes.push((rate, producer));
        (Some(stream), Some(id), Some(rate))
    } else {
        (None, None, None)
    };

    let stop_dsp = Arc::new(AtomicBool::new(false));
    let dsp_stop = Arc::clone(&stop_dsp);
    let dsp_error = Arc::clone(&callback_error);
    let (dsp_ready_tx, dsp_ready_rx) = mpsc::sync_channel(1);
    let dsp_worker = thread::Builder::new()
        .name("smoz-voice-dsp".to_owned())
        .spawn(move || {
            dsp_loop(
                app,
                params,
                input_consumer,
                output_routes,
                input_rate,
                dsp_stop,
                dsp_error,
                dsp_ready_tx,
            );
        })
        .map_err(|error| format!("Could not start voice DSP thread: {error}"))?;

    if let Err(error) = input_stream.play() {
        stop_dsp.store(true, Ordering::Release);
        drop(input_stream);
        drop(output_stream);
        let _ = dsp_worker.join();
        return Err(format!("Could not start microphone capture: {error}"));
    }
    if let Err(error) = output_stream.play() {
        stop_dsp.store(true, Ordering::Release);
        drop(input_stream);
        drop(output_stream);
        drop(monitor_stream);
        let _ = dsp_worker.join();
        return Err(format!("Could not start render stream: {error}"));
    }
    if let Some(stream) = monitor_stream.as_ref() {
        if let Err(error) = stream.play() {
            stop_dsp.store(true, Ordering::Release);
            drop(input_stream);
            drop(output_stream);
            drop(monitor_stream);
            let _ = dsp_worker.join();
            return Err(format!("Could not start headphone monitor: {error}"));
        }
    }

    let input_period = describe_stream_period(&input_stream, input_rate);
    let output_period = describe_stream_period(&output_stream, output_rate);
    let monitor_period = monitor_stream
        .as_ref()
        .map(|stream| describe_stream_period(stream, monitor_rate.unwrap_or(MODEL_RATE)));
    vlog!(
        "streams started: inputPeriod={input_period} outputPeriod={output_period} monitorPeriod={monitor_period:?} inputRate={input_rate} outputRate={output_rate} monitorRate={monitor_rate:?}"
    );

    match dsp_ready_rx.recv_timeout(Duration::from_secs(60)) {
        Ok(Ok(())) => Ok(Pipeline {
            input_stream: Some(input_stream),
            output_stream: Some(output_stream),
            monitor_stream,
            stop_dsp,
            dsp_worker: Some(dsp_worker),
            callback_error,
            error_detail,
            input_id,
            output_id,
            monitor_id,
            input_rate,
            output_rate,
            monitor_rate,
        }),
        Ok(Err(error)) => {
            stop_dsp.store(true, Ordering::Release);
            drop(input_stream);
            drop(output_stream);
            drop(monitor_stream);
            let _ = dsp_worker.join();
            Err(error)
        }
        Err(error) => {
            stop_dsp.store(true, Ordering::Release);
            drop(input_stream);
            drop(output_stream);
            drop(monitor_stream);
            let _ = dsp_worker.join();
            Err(format!("DeepFilterNet did not initialize in time: {error}"))
        }
    }
}

impl Pipeline {
    fn shutdown(&mut self) {
        self.input_stream.take();
        self.output_stream.take();
        self.monitor_stream.take();
        self.stop_dsp.store(true, Ordering::Release);
        if let Some(worker) = self.dsp_worker.take() {
            let _ = worker.join();
        }
    }
}

fn pipeline_needs_restart(pipeline: &Pipeline, settings: &AudioSettings) -> bool {
    let Ok(input_device) = devices::resolve_input_device(&settings.input_id) else {
        vlog!(
            "restart probe: input device could not be resolved (inputId={:?})",
            settings.input_id
        );
        return true;
    };
    let Ok(output_device) = devices::resolve_output_device(&settings.output_id) else {
        vlog!(
            "restart probe: output device could not be resolved (outputId={:?})",
            settings.output_id
        );
        return true;
    };
    let Ok(input_id) = devices::device_id(&input_device) else {
        vlog!("restart probe: input device id could not be read");
        return true;
    };
    let Ok(output_id) = devices::device_id(&output_device) else {
        vlog!("restart probe: output device id could not be read");
        return true;
    };
    let Ok(input_config) = input_device.default_input_config() else {
        vlog!(
            "restart probe: live input config unavailable (inputId={:?})",
            input_id
        );
        return true;
    };
    let Ok(output_config) = output_device.default_output_config() else {
        vlog!(
            "restart probe: live output config unavailable (outputId={:?})",
            output_id
        );
        return true;
    };
    let monitor = if settings.monitor_enabled {
        let Ok(device) = devices::resolve_monitor_output_device(&settings.monitor_output_id) else {
            vlog!(
                "restart probe: monitor device could not be resolved (monitorOutputId={:?})",
                settings.monitor_output_id
            );
            return true;
        };
        let Ok(id) = devices::device_id(&device) else {
            vlog!("restart probe: monitor device id could not be read");
            return true;
        };
        let Ok(config) = device.default_output_config() else {
            vlog!(
                "restart probe: live monitor config unavailable (monitorId={:?})",
                id
            );
            return true;
        };
        Some((id, config.sample_rate()))
    } else {
        None
    };
    let restart = input_id != pipeline.input_id
        || output_id != pipeline.output_id
        || input_config.sample_rate() != pipeline.input_rate
        || output_config.sample_rate() != pipeline.output_rate
        || monitor.as_ref().map(|(id, _)| id) != pipeline.monitor_id.as_ref()
        || monitor.as_ref().map(|(_, rate)| *rate) != pipeline.monitor_rate;
    if restart {
        vlog!(
            "restart probe: MISMATCH live(input={:?} rate={} output={:?} rate={} monitor={:?}) running(input={:?} rate={} output={:?} rate={} monitorId={:?} monitorRate={:?}) settings(inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?})",
            input_id,
            input_config.sample_rate(),
            output_id,
            output_config.sample_rate(),
            monitor,
            pipeline.input_id,
            pipeline.input_rate,
            pipeline.output_id,
            pipeline.output_rate,
            pipeline.monitor_id,
            pipeline.monitor_rate,
            settings.input_id,
            settings.output_id,
            settings.monitor_enabled,
            settings.monitor_output_id
        );
    }
    restart
}

fn build_input_stream<P>(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    producer: P,
    error_flag: Arc<AtomicBool>,
    error_detail: Arc<Mutex<Option<String>>>,
    label: &'static str,
) -> Result<Stream, String>
where
    P: Producer<Item = f32> + Send + 'static,
{
    match sample_format {
        SampleFormat::F32 => build_input_typed::<f32, P>(
            device,
            config,
            producer,
            error_flag,
            error_detail,
            label,
        ),
        SampleFormat::I16 => build_input_typed::<i16, P>(
            device,
            config,
            producer,
            error_flag,
            error_detail,
            label,
        ),
        SampleFormat::U16 => build_input_typed::<u16, P>(
            device,
            config,
            producer,
            error_flag,
            error_detail,
            label,
        ),
        other => Err(format!(
            "The microphone sample format {other:?} is not supported."
        )),
    }
}

fn build_input_typed<T, P>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut producer: P,
    error_flag: Arc<AtomicBool>,
    error_detail: Arc<Mutex<Option<String>>>,
    label: &'static str,
) -> Result<Stream, String>
where
    T: SizedSample + ToF32Sample + Send + 'static,
    P: Producer<Item = f32> + Send + 'static,
{
    let channels = usize::from(config.channels);
    device
        .build_input_stream(
            config.clone(),
            move |data: &[T], _| {
                if channels == 0 {
                    return;
                }
                for frame in data.chunks(channels) {
                    let mono = frame.iter().map(|sample| sample.to_f32()).sum::<f32>()
                        / frame.len() as f32;
                    let _ = producer.try_push(mono);
                }
            },
            move |error| {
                handle_stream_error(&error_detail, &error_flag, label, &error);
            },
            None,
        )
        .map_err(|error| format!("Could not create microphone stream: {error}"))
}

fn build_output_stream<C>(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    consumer: C,
    error_flag: Arc<AtomicBool>,
    error_detail: Arc<Mutex<Option<String>>>,
    label: &'static str,
) -> Result<Stream, String>
where
    C: Consumer<Item = f32> + Send + 'static,
{
    match sample_format {
        SampleFormat::F32 => build_output_typed::<f32, C>(
            device,
            config,
            consumer,
            error_flag,
            error_detail,
            label,
        ),
        SampleFormat::I16 => build_output_typed::<i16, C>(
            device,
            config,
            consumer,
            error_flag,
            error_detail,
            label,
        ),
        SampleFormat::U16 => build_output_typed::<u16, C>(
            device,
            config,
            consumer,
            error_flag,
            error_detail,
            label,
        ),
        other => Err(format!(
            "The render device sample format {other:?} is not supported."
        )),
    }
}

fn build_output_typed<T, C>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut consumer: C,
    error_flag: Arc<AtomicBool>,
    error_detail: Arc<Mutex<Option<String>>>,
    label: &'static str,
) -> Result<Stream, String>
where
    T: SizedSample + FromF32Sample + Send + 'static,
    C: Consumer<Item = f32> + Send + 'static,
{
    let channels = usize::from(config.channels);
    device
        .build_output_stream(
            config.clone(),
            move |data: &mut [T], _| {
                if channels == 0 {
                    data.fill(T::from_f32(0.0));
                    return;
                }
                for frame in data.chunks_mut(channels) {
                    let sample = consumer.try_pop().unwrap_or(0.0);
                    for channel in frame {
                        *channel = T::from_f32(sample);
                    }
                }
            },
            move |error| {
                handle_stream_error(&error_detail, &error_flag, label, &error);
            },
            None,
        )
        .map_err(|error| format!("Could not create render stream: {error}"))
}

fn handle_stream_error(
    error_detail: &Mutex<Option<String>>,
    error_flag: &AtomicBool,
    label: &'static str,
    error: &cpal::Error,
) {
    match error.kind() {
        ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {
            log_recoverable_stream_error(label, error);
        }
        _ => {
            if let Ok(mut detail) = error_detail.lock() {
                if detail.is_none() {
                    *detail = Some(format!("{label} stream error: {error}"));
                }
            }
            error_flag.store(true, Ordering::Release);
        }
    }
}

fn log_recoverable_stream_error(label: &'static str, error: &cpal::Error) {
    static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let last_ms = LAST_LOG_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last_ms) < 1_000 {
        return;
    }
    LAST_LOG_MS.store(now_ms, Ordering::Relaxed);
    vlog!("stream notice (recoverable, session kept): {label} kind={:?} error={error}", error.kind());
}

fn describe_stream_period(stream: &Stream, rate: u32) -> String {
    match stream.buffer_size() {
        Ok(frames) => format!(
            "{frames} frames ({:.2} ms)",
            frames as f64 / rate.max(1) as f64 * 1000.0
        ),
        Err(error) => format!("unavailable: {error}"),
    }
}

trait ToF32Sample: Copy {
    fn to_f32(self) -> f32;
}

impl ToF32Sample for f32 {
    fn to_f32(self) -> f32 {
        if self.is_finite() {
            self
        } else {
            0.0
        }
    }
}

impl ToF32Sample for i16 {
    fn to_f32(self) -> f32 {
        self as f32 / 32768.0
    }
}

impl ToF32Sample for u16 {
    fn to_f32(self) -> f32 {
        (self as f32 - 32768.0) / 32768.0
    }
}

trait FromF32Sample: Sized {
    fn from_f32(value: f32) -> Self;
}

impl FromF32Sample for f32 {
    fn from_f32(value: f32) -> Self {
        value.clamp(-1.0, 1.0)
    }
}

impl FromF32Sample for i16 {
    fn from_f32(value: f32) -> Self {
        (value.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
    }
}

impl FromF32Sample for u16 {
    fn from_f32(value: f32) -> Self {
        ((value.clamp(-1.0, 1.0) * 32768.0 + 32768.0).round() as u32).min(u16::MAX as u32) as u16
    }
}

struct DspOutput<P> {
    producer: P,
    resampler: Option<SincFixedIn<f32>>,
    resampled: Vec<f32>,
}

fn dsp_loop<I, P>(
    app: AppHandle,
    params: Arc<DspParams>,
    mut input: I,
    output_routes: Vec<(u32, P)>,
    input_rate: u32,
    stop: Arc<AtomicBool>,
    error_flag: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), String>>,
) where
    I: Consumer<Item = f32>,
    P: Producer<Item = f32>,
{
    let mut model = match DfTract::new(
        df::tract::DfParams::default(),
        &RuntimeParams::default_with_ch(1),
    ) {
        Ok(model) => model,
        Err(error) => {
            let message = format!("Could not initialize DeepFilterNet3: {error}");
            let _ = ready.send(Err(message.clone()));
            emit_error(&app, &message);
            return;
        }
    };
    if model.sr != MODEL_RATE as usize || model.hop_size != MODEL_HOP {
        let message = format!(
            "The bundled DeepFilterNet model uses {} Hz / {}-sample frames; expected 48000 Hz / 480 samples.",
            model.sr, model.hop_size
        );
        let _ = ready.send(Err(message.clone()));
        emit_error(&app, &message);
        return;
    }
    let input_resampler_delay = if input_rate == MODEL_RATE {
        0.0
    } else {
        32.0 / input_rate as f32
    };
    let output_resampler_delay = output_routes
        .iter()
        .map(|(rate, _)| {
            if *rate == MODEL_RATE {
                0.0
            } else {
                32.0 / *rate as f32
            }
        })
        .fold(0.0_f32, f32::max);
    let latency_ms = (((model.fft_size - model.hop_size + model.lookahead * model.hop_size)
        as f32
        / MODEL_RATE as f32)
        + (input_rate as f32 / 100.0).round() / input_rate as f32
        + MODEL_HOP as f32 / MODEL_RATE as f32
        + input_resampler_delay
        + output_resampler_delay)
        * 1000.0;
    let mut high_pass = HighPass80Hz::default();
    let mut gate = NoiseGate::default();
    let mut agc = AutomaticGain::default();
    let mut input_frame = Array2::<f32>::zeros((1, MODEL_HOP));
    let mut output_frame = Array2::<f32>::zeros((1, MODEL_HOP));

    let input_chunk_size = ((input_rate as f64 / 100.0).round() as usize).max(1);
    let output_rates: Vec<u32> = output_routes.iter().map(|(rate, _)| *rate).collect();
    vlog!(
        "dsp: modelRate={} modelHop={} inputRate={} inputChunk={} inputResampleRatio={:.6} outputRates={:?} outputResampleRatios={:?} ringCapacity={} mono=true driftCompensation=none",
        model.sr,
        model.hop_size,
        input_rate,
        input_chunk_size,
        MODEL_RATE as f64 / input_rate as f64,
        output_rates,
        output_rates
            .iter()
            .map(|rate| *rate as f64 / MODEL_RATE as f64)
            .collect::<Vec<_>>(),
        RING_BUFFER_SAMPLES
    );
    let mut input_chunk = vec![0.0_f32; input_chunk_size];
    let mut resampled_input = Vec::new();
    let mut input_resampler = if input_rate == MODEL_RATE {
        None
    } else {
        match new_resampler(MODEL_RATE as f64 / input_rate as f64, input_chunk_size) {
            Ok(resampler) => {
                resampled_input.resize(resampler.output_frames_max(), 0.0);
                Some(resampler)
            }
            Err(error) => {
                let message = format!("Could not resample microphone audio: {error}");
                let _ = ready.send(Err(message.clone()));
                emit_error(&app, &message);
                return;
            }
        }
    };
    let mut frame_queue = VecDeque::with_capacity(MODEL_HOP * 2);
    let mut outputs = Vec::with_capacity(output_routes.len());
    for (rate, producer) in output_routes {
        let resampler = if rate == MODEL_RATE {
            None
        } else {
            match new_resampler(rate as f64 / MODEL_RATE as f64, MODEL_HOP) {
                Ok(resampler) => Some(resampler),
                Err(error) => {
                    let message = format!("Could not resample render audio: {error}");
                    let _ = ready.send(Err(message.clone()));
                    emit_error(&app, &message);
                    return;
                }
            }
        };
        let resampled = resampler
            .as_ref()
            .map(|resampler| vec![0.0_f32; resampler.output_frames_max()])
            .unwrap_or_default();
        outputs.push(DspOutput {
            producer,
            resampler,
            resampled,
        });
    }
    let mut frames_read = 0;
    let mut level_frame_count = 0;
    let mut level_input_energy = 0.0_f64;
    let mut level_output_energy = 0.0_f64;
    let mut cpu_window = Instant::now();
    let mut cpu_busy = Duration::ZERO;
    let mut last_attenuation_bits = f32::NAN.to_bits();
    let mut last_post_filter_bits = f32::NAN.to_bits();

    vlog!(
        "dsp ready: latencyMs={latency_ms:.2} denoiseEnabled={}",
        params.enabled.load(Ordering::Acquire)
    );
    if ready.send(Ok(())).is_err() {
        return;
    }

    while !stop.load(Ordering::Acquire) {
        while frames_read < input_chunk_size {
            let Some(sample) = input.try_pop() else {
                break;
            };
            input_chunk[frames_read] = sample;
            frames_read += 1;
        }
        if frames_read < input_chunk_size {
            thread::sleep(Duration::from_millis(1));
            continue;
        }
        frames_read = 0;

        let resampling_started = Instant::now();
        if let Some(resampler) = input_resampler.as_mut() {
            let input_channels = [input_chunk.as_slice()];
            let mut output_channels = [resampled_input.as_mut_slice()];
            match resampler.process_into_buffer(&input_channels, &mut output_channels, None) {
                Ok((_, frames_written)) => frame_queue.extend(
                    resampled_input[..frames_written.min(resampled_input.len())]
                        .iter()
                        .copied(),
                ),
                Err(error) => {
                    let message = format!("Microphone resampling failed: {error}");
                    emit_error(&app, &message);
                    error_flag.store(true, Ordering::Release);
                    break;
                }
            }
        } else {
            frame_queue.extend(input_chunk.iter().copied());
        }
        cpu_busy += resampling_started.elapsed();

        while frame_queue.len() >= MODEL_HOP {
            let process_started = Instant::now();
            let mut input_energy = 0.0_f64;
            for index in 0..MODEL_HOP {
                let sample = frame_queue.pop_front().unwrap_or(0.0);
                let filtered = high_pass.process(sample);
                input_frame[(0, index)] = filtered;
                input_energy += f64::from(sample) * f64::from(sample);
            }
            let atten_lim_db =
                f32::from_bits(params.atten_lim_db.load(Ordering::Acquire)).clamp(0.0, 100.0);
            let post_filter_beta =
                f32::from_bits(params.post_filter_beta.load(Ordering::Acquire)).clamp(0.0, 1.0);
            if atten_lim_db.to_bits() != last_attenuation_bits {
                model.set_atten_lim(atten_lim_db);
                last_attenuation_bits = atten_lim_db.to_bits();
            }
            if post_filter_beta.to_bits() != last_post_filter_bits {
                model.set_pf_beta(post_filter_beta);
                last_post_filter_bits = post_filter_beta.to_bits();
            }
            let denoise_enabled = params.enabled.load(Ordering::Acquire);
            if denoise_enabled {
                if let Err(error) = model.process(input_frame.view(), output_frame.view_mut()) {
                    let message = format!("DeepFilterNet3 processing failed: {error}");
                    emit_error(&app, &message);
                    error_flag.store(true, Ordering::Release);
                    break;
                }
            } else {
                output_frame.assign(&input_frame);
            }

            let output_slice = output_frame
                .as_slice()
                .expect("contiguous single-channel output frame");
            let raw_output_energy = output_slice
                .iter()
                .map(|sample| f64::from(*sample) * f64::from(*sample))
                .sum::<f64>();
            let output_rms = (raw_output_energy / MODEL_HOP as f64).sqrt() as f32;
            let gate_enabled = params.gate_enabled.load(Ordering::Acquire);
            let gate_gain = gate.update(output_rms, gate_enabled);
            let agc_gain = agc.update(output_rms);
            let mut enhanced = [0.0_f32; MODEL_HOP];
            let mut output_energy = 0.0_f64;
            for (index, &sample) in output_slice.iter().enumerate() {
                let gained = sample * gate_gain * agc_gain;
                let limited = soft_limit(gained);
                enhanced[index] = limited;
                output_energy += f64::from(limited) * f64::from(limited);
            }

            for route in &mut outputs {
                if let Some(resampler) = route.resampler.as_mut() {
                    let input_channels = [&enhanced[..]];
                    let mut output_channels = [route.resampled.as_mut_slice()];
                    match resampler.process_into_buffer(&input_channels, &mut output_channels, None)
                    {
                        Ok((_, frames_written)) => {
                            for sample in route.resampled
                                [..frames_written.min(route.resampled.len())]
                                .iter()
                                .copied()
                            {
                                let _ = route.producer.try_push(sample);
                            }
                        }
                        Err(error) => {
                            let message = format!("Render resampling failed: {error}");
                            emit_error(&app, &message);
                            error_flag.store(true, Ordering::Release);
                            break;
                        }
                    }
                } else {
                    for &sample in &enhanced {
                        let _ = route.producer.try_push(sample);
                    }
                }
            }

            level_input_energy += input_energy;
            level_output_energy += output_energy;
            level_frame_count += 1;
            cpu_busy += process_started.elapsed();
            if level_frame_count >= LEVEL_INTERVAL_FRAMES {
                let input_rms =
                    (level_input_energy / (MODEL_HOP * level_frame_count) as f64).sqrt() as f32;
                let output_rms =
                    (level_output_energy / (MODEL_HOP * level_frame_count) as f64).sqrt() as f32;
                let elapsed = cpu_window.elapsed().as_secs_f32();
                let cpu_percent = if elapsed > 0.0 {
                    (cpu_busy.as_secs_f32() / elapsed * 100.0).clamp(0.0, 1000.0)
                } else {
                    0.0
                };
                emit_level(
                    &app,
                    VoiceLevel {
                        input_db: rms_to_db(input_rms),
                        output_db: rms_to_db(output_rms),
                        cpu_percent,
                        latency_ms,
                    },
                );
                level_input_energy = 0.0;
                level_output_energy = 0.0;
                level_frame_count = 0;
            }
            if cpu_window.elapsed() >= Duration::from_secs(1) {
                cpu_window = Instant::now();
                cpu_busy = Duration::ZERO;
            }
        }
        if error_flag.load(Ordering::Acquire) {
            break;
        }
    }
}

fn new_resampler(ratio: f64, chunk_size: usize) -> Result<SincFixedIn<f32>, String> {
    SincFixedIn::<f32>::new(
        ratio,
        1.0,
        SincInterpolationParameters {
            sinc_len: 64,
            f_cutoff: 0.95,
            interpolation: SincInterpolationType::Linear,
            oversampling_factor: 128,
            window: WindowFunction::BlackmanHarris2,
        },
        chunk_size,
        1,
    )
    .map_err(|error| error.to_string())
}

fn emit_level(app: &AppHandle, level: VoiceLevel) {
    if let Err(error) = app.emit("voice-level", level) {
        eprintln!("[voice] could not emit level update: {error}");
    }
}

fn emit_status(app: &AppHandle, running: bool, message: &str) {
    vlog!("status: running={running} message={message:?}");
    if let Err(error) = app.emit(
        "voice-engine-status",
        EngineStatus {
            running,
            message: message.to_owned(),
        },
    ) {
        eprintln!("[voice] could not emit engine status: {error}");
    }
}

fn emit_error(app: &AppHandle, message: &str) {
    vlog!("error: {message}");
    eprintln!("[voice] {message}");
    if let Err(error) = app.emit("voice-engine-error", message) {
        eprintln!("[voice] could not emit engine error: {error}");
    }
}

fn sleep_interruptible(stop: &AtomicBool, duration: Duration) {
    let interval = Duration::from_millis(50);
    let mut waited = Duration::ZERO;
    while waited < duration && !stop.load(Ordering::Acquire) {
        let delay = interval.min(duration - waited);
        thread::sleep(delay);
        waited += delay;
    }
}

fn rms_to_db(rms: f32) -> f32 {
    20.0 * rms.max(1.0e-5).log10()
}

fn soft_limit(sample: f32) -> f32 {
    let sample = if sample.is_finite() { sample } else { 0.0 };
    let magnitude = sample.abs();
    if magnitude <= 0.8 {
        return sample;
    }
    let limited = 0.8 + 0.2 * (1.0 - (-(magnitude - 0.8) / 0.2).exp());
    sample.signum() * limited.min(1.0)
}

#[derive(Default)]
struct HighPass80Hz {
    previous_input: f32,
    previous_output: f32,
}

impl HighPass80Hz {
    fn process(&mut self, input: f32) -> f32 {
        let alpha = 1.0 / (1.0 + 2.0 * std::f32::consts::PI * 80.0 / MODEL_RATE as f32);
        let output = alpha * (self.previous_output + input - self.previous_input);
        self.previous_input = input;
        self.previous_output = output;
        output
    }
}

#[derive(Default)]
struct NoiseGate {
    open: bool,
    gain: f32,
}

impl NoiseGate {
    fn update(&mut self, rms: f32, enabled: bool) -> f32 {
        let level_db = rms_to_db(rms);
        if !enabled {
            self.open = true;
        } else if self.open {
            self.open = level_db >= -58.0;
        } else {
            self.open = level_db >= -54.0;
        }
        let target = if self.open { 1.0 } else { 0.0 };
        let time_constant = if target > self.gain { 0.025 } else { 0.18 };
        let coefficient = 1.0 - (-0.01_f32 / time_constant).exp();
        self.gain += (target - self.gain) * coefficient;
        self.gain
    }
}

#[derive(Default)]
struct AutomaticGain {
    envelope: f32,
    gain: f32,
}

impl AutomaticGain {
    fn update(&mut self, rms: f32) -> f32 {
        let time_constant = if rms > self.envelope { 0.04 } else { 0.24 };
        let coefficient = 1.0 - (-0.01_f32 / time_constant).exp();
        self.envelope += (rms - self.envelope) * coefficient;
        let target_gain = (0.18 / self.envelope.max(0.005)).clamp(0.75, 8.0);
        let gain_time_constant = if target_gain < self.gain.max(0.75) {
            0.16
        } else {
            0.08
        };
        let gain_coefficient = 1.0 - (-0.01_f32 / gain_time_constant).exp();
        if self.gain == 0.0 {
            self.gain = target_gain;
        } else {
            self.gain += (target_gain - self.gain) * gain_coefficient;
        }
        self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::{soft_limit, AutomaticGain, HighPass80Hz, NoiseGate, MODEL_HOP};
    use df::tract::{DfParams, DfTract, RuntimeParams};
    use ndarray::Array2;

    #[test]
    fn high_pass_rejects_dc() {
        let mut filter = HighPass80Hz::default();
        let mut last = 0.0;
        for _ in 0..48_000 {
            last = filter.process(0.5);
        }
        assert!(last.abs() < 1.0e-5);
    }

    #[test]
    fn gate_has_smoothed_attack_and_release() {
        let mut gate = NoiseGate::default();
        let mut level = 0.0;
        for _ in 0..5 {
            level = gate.update(0.1, true);
        }
        assert!(level > 0.0 && level < 1.0);
        for _ in 0..40 {
            level = gate.update(0.1, true);
        }
        assert!(level > 0.9);
        level = gate.update(0.0, true);
        assert!(level > 0.0 && level < 1.0);
        for _ in 0..120 {
            level = gate.update(0.0, true);
        }
        assert!(level < 0.01);
    }

    #[test]
    fn automatic_gain_is_bounded_by_soft_limiter() {
        let mut agc = AutomaticGain::default();
        let gain = agc.update(0.01);
        assert!((0.75..=8.0).contains(&gain));
        for sample in [-20.0, -1.0, -0.8, 0.0, 0.8, 1.0, 20.0] {
            assert!(soft_limit(sample).abs() <= 1.0);
        }
    }

    #[test]
    fn bundled_deep_filter_model_processes_a_frame() {
        let mut model = DfTract::new(DfParams::default(), &RuntimeParams::default_with_ch(1))
            .expect("bundled DeepFilterNet3 model should load");
        let input = Array2::from_shape_fn((1, MODEL_HOP), |(_, index)| {
            0.03 * (index as f32 * 0.031).sin()
        });
        let mut output = Array2::<f32>::zeros((1, MODEL_HOP));
        model
            .process(input.view(), output.view_mut())
            .expect("DeepFilterNet3 should process a 480-sample frame");
        assert!(output.iter().all(|sample| sample.is_finite()));
    }
}
