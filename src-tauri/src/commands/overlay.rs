use tauri::{AppHandle, State};

use crate::overlay::{OverlayConfig, OverlayService, OverlayStatus};

#[tauri::command]
pub fn get_overlay_status(
    app: AppHandle,
    overlay: State<'_, OverlayService>,
) -> Result<OverlayStatus, String> {
    Ok(overlay.status(&app))
}

#[tauri::command]
pub fn toggle_overlay(
    app: AppHandle,
    overlay: State<'_, OverlayService>,
) -> Result<OverlayStatus, String> {
    Ok(overlay.toggle_overlay(&app))
}

#[tauri::command]
pub fn set_overlay_config(
    config: OverlayConfig,
    app: AppHandle,
    overlay: State<'_, OverlayService>,
) -> Result<OverlayStatus, String> {
    overlay.update_config(&app, config)
}

#[tauri::command]
pub fn cycle_overlay_preset(
    app: AppHandle,
    overlay: State<'_, OverlayService>,
) -> Result<OverlayStatus, String> {
    Ok(overlay.cycle_overlay_preset(&app))
}

#[tauri::command]
pub fn set_overlay_content_size(
    width: f64,
    height: f64,
    app: AppHandle,
    overlay: State<'_, OverlayService>,
) -> Result<(), String> {
    overlay.set_content_size(&app, width, height);
    Ok(())
}
