use tauri::{AppHandle, State};

use crate::recording::{RecorderService, RecordingStatus, StartRecordingInput};

#[tauri::command]
pub fn start_recording(
    app: AppHandle,
    state: State<'_, RecorderService>,
    input: StartRecordingInput,
) -> Result<RecordingStatus, String> {
    state.start(&app, input)
}

#[tauri::command]
pub fn stop_recording(
    app: AppHandle,
    state: State<'_, RecorderService>,
) -> Result<RecordingStatus, String> {
    state.stop(&app)
}

#[tauri::command]
pub fn get_recording_status(
    app: AppHandle,
    state: State<'_, RecorderService>,
) -> Result<RecordingStatus, String> {
    state.status(&app)
}
