use tauri::State;

use crate::audio::devices::{self, AudioDeviceList};
use crate::audio::engine::{AudioEngine, AudioEngineState};
use crate::vlog;

#[tauri::command]
pub fn list_audio_devices() -> Result<AudioDeviceList, String> {
    let list = devices::list_audio_devices()?;
    vlog!(
        "list_audio_devices: inputs={} outputs={} vbCableInstalled={}",
        list.inputs.len(),
        list.outputs.len(),
        list.vb_cable_installed
    );
    Ok(list)
}

#[tauri::command]
pub fn open_vb_audio_download() -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg("https://vb-audio.com/Cable/")
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open the VB-Audio download page: {error}"))
    }

    #[cfg(not(windows))]
    {
        Err("Opening the VB-Audio download page is only supported on Windows.".to_owned())
    }
}

#[tauri::command]
pub fn get_audio_engine_state(engine: State<'_, AudioEngine>) -> Result<AudioEngineState, String> {
    engine.state()
}

#[tauri::command]
pub async fn start_denoise(
    input_id: String,
    output_id: String,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    vlog!(
        "command start_denoise: inputId={:?} outputId={:?}",
        input_id,
        output_id
    );
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.start(input_id, output_id))
        .await
        .map_err(|error| format!("Voice engine start task failed: {error}"))?
}

#[tauri::command]
pub async fn stop_denoise(engine: State<'_, AudioEngine>) -> Result<(), String> {
    vlog!("command stop_denoise");
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.stop())
        .await
        .map_err(|error| format!("Voice engine stop task failed: {error}"))?
}

#[tauri::command]
pub async fn set_params(
    atten_lim_db: f32,
    post_filter_beta: f32,
    enabled: bool,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    vlog!(
        "command set_params: attenLimDb={atten_lim_db} postFilterBeta={post_filter_beta} enabled={enabled}"
    );
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.set_params(atten_lim_db, post_filter_beta, enabled)
    })
    .await
    .map_err(|error| format!("Voice parameter update task failed: {error}"))?
}

#[tauri::command]
pub async fn set_noise_gate(enabled: bool, engine: State<'_, AudioEngine>) -> Result<(), String> {
    vlog!("command set_noise_gate: enabled={enabled}");
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.set_noise_gate(enabled))
        .await
        .map_err(|error| format!("Noise gate update task failed: {error}"))?
}

#[tauri::command]
pub async fn set_audio_preferences(
    input_id: String,
    output_id: String,
    monitor_enabled: bool,
    monitor_output_id: String,
    auto_start: bool,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    vlog!(
        "command set_audio_preferences: inputId={:?} outputId={:?} monitorEnabled={} monitorOutputId={:?} autoStart={}",
        input_id,
        output_id,
        monitor_enabled,
        monitor_output_id,
        auto_start
    );
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.set_preferences(
            input_id,
            output_id,
            monitor_enabled,
            monitor_output_id,
            auto_start,
        )
    })
    .await
    .map_err(|error| format!("Voice settings update task failed: {error}"))?
}
