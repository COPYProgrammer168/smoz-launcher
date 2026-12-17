use tauri::{AppHandle, Manager, State};

use crate::recording::{
    CaptureWindowInfo, RecorderService, RecordingHealth, RecordingStatus, StartRecordingInput,
};

#[tauri::command]
pub async fn start_recording(
    app: AppHandle,
    input: StartRecordingInput,
) -> Result<RecordingStatus, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.state::<RecorderService>().start(&handle, input)
    })
    .await
    .map_err(|error| format!("Recording start task failed: {error}"))?
}

#[tauri::command]
pub async fn stop_recording(app: AppHandle) -> Result<RecordingStatus, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || handle.state::<RecorderService>().stop(&handle))
        .await
        .map_err(|error| format!("Recording stop task failed: {error}"))?
}

#[tauri::command]
pub async fn get_recording_status(app: AppHandle) -> Result<RecordingStatus, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || handle.state::<RecorderService>().status(&handle))
        .await
        .map_err(|error| format!("Recording status task failed: {error}"))?
}

#[tauri::command]
pub async fn list_capture_windows() -> Result<Vec<CaptureWindowInfo>, String> {
    tauri::async_runtime::spawn_blocking(crate::recording::list_capture_windows)
        .await
        .map_err(|error| format!("Window listing task failed: {error}"))
}

#[tauri::command]
pub fn get_recording_health(
    state: State<'_, RecorderService>,
) -> Result<Option<RecordingHealth>, String> {
    Ok(state.health())
}
