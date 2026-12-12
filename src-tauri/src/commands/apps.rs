use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension, Row};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::db;
use crate::db::models::{WorkApp, WorkAppInput};
use crate::state::AppState;

const COLUMNS: &str =
    "id, name, exe_path, args, icon_path, added_at, last_launched, launch_effect, total_seconds";

fn map_app(row: &Row<'_>) -> rusqlite::Result<WorkApp> {
    Ok(WorkApp {
        id: row.get("id")?,
        name: row.get("name")?,
        exe_path: row.get("exe_path")?,
        args: row.get("args")?,
        icon_path: row.get("icon_path")?,
        added_at: row.get("added_at")?,
        last_launched: row.get("last_launched")?,
        launch_effect: row.get::<_, Option<String>>("launch_effect")?,
        total_seconds: row.get::<_, i64>("total_seconds")?,
    })
}

fn icon_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Could not find the app data folder: {e}"))?;
    let dir = base.join("app_icons");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create app_icons: {e}"))?;
    Ok(dir)
}

fn is_managed_icon(app: &AppHandle, path: &str) -> bool {
    icon_dir(app)
        .map(|dir| Path::new(path).parent() == Some(dir.as_path()))
        .unwrap_or(false)
}

fn save_icon(app: &AppHandle, bytes: &[u8]) -> Result<String, String> {
    let path = icon_dir(app)?.join(format!("{}.png", uuid::Uuid::new_v4()));
    std::fs::write(&path, bytes).map_err(|e| format!("Could not save the app icon: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

fn remove_icon(app: &AppHandle, path: Option<&str>) {
    if let Some(path) = path.filter(|value| is_managed_icon(app, value)) {
        let _ = std::fs::remove_file(path);
    }
}

fn accept_input_icon(app: &AppHandle, input: &WorkAppInput) -> Option<String> {
    input
        .icon_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && Path::new(value).is_file())
        .filter(|value| is_managed_icon(app, value))
        .map(str::to_string)
}

fn extract_icon_to_file(app: &AppHandle, exe_path: &str) -> Result<String, String> {
    let bytes = extract_icon_png_bytes(Path::new(exe_path))?;
    save_icon(app, &bytes)
}

#[tauri::command]
pub fn list_apps(state: State<'_, AppState>) -> Result<Vec<WorkApp>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM apps
             ORDER BY COALESCE(last_launched, added_at) DESC, name COLLATE NOCASE ASC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], map_app).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_app(
    input: WorkAppInput,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkApp, String> {
    let name = input.name.trim().to_string();
    let exe_path = input.exe_path.trim().to_string();
    if name.is_empty() {
        return Err("Enter an app name.".into());
    }
    if exe_path.is_empty() {
        return Err("Choose an executable file.".into());
    }

    let icon_path = accept_input_icon(&app, &input)
        .or_else(|| extract_icon_to_file(&app, &exe_path).ok());

    let launch_effect = input.launch_effect.unwrap_or_else(|| "full".into());

    let app_entry = WorkApp {
        id: db::new_id(),
        name,
        exe_path,
        args: input.args.unwrap_or_default(),
        icon_path,
        launch_effect: Some(launch_effect),
        total_seconds: 0,
        added_at: db::now(),
        last_launched: None,
    };

    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "INSERT INTO apps (id, name, exe_path, args, icon_path, launch_effect, added_at, last_launched)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            app_entry.id,
            app_entry.name,
            app_entry.exe_path,
            app_entry.args,
            app_entry.icon_path,
            app_entry.launch_effect,
            app_entry.added_at,
            app_entry.last_launched,
        ],
    )
    .map_err(|e| format!("Could not save the app: {e}"))?;

    Ok(app_entry)
}

#[tauri::command]
pub fn update_app(
    id: String,
    input: WorkAppInput,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<WorkApp, String> {
    let name = input.name.trim().to_string();
    let exe_path = input.exe_path.trim().to_string();
    if name.is_empty() {
        return Err("Enter an app name.".into());
    }
    if exe_path.is_empty() {
        return Err("Choose an executable file.".into());
    }

    let conn = db::lock_mutex(&state.db)?;
    let existing: Option<WorkApp> = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM apps WHERE id = ?1"),
            params![id],
            map_app,
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let existing = existing.ok_or_else(|| "That app no longer exists.".to_string())?;

    let icon_path = accept_input_icon(&app, &input).or_else(|| {
        if exe_path != existing.exe_path {
            extract_icon_to_file(&app, &exe_path).ok()
        } else {
            existing.icon_path.clone()
        }
    });

    let app_entry = WorkApp {
        id: id.clone(),
        name,
        exe_path,
        args: input.args.unwrap_or_default(),
        icon_path,
        launch_effect: Some("full".into()),
        total_seconds: existing.total_seconds,
        added_at: existing.added_at,
        last_launched: existing.last_launched,
    };

    conn.execute(
        "UPDATE apps SET name = ?2, exe_path = ?3, args = ?4, icon_path = ?5, launch_effect = ?6 WHERE id = ?1",
        params![
            id,
            app_entry.name,
            app_entry.exe_path,
            app_entry.args,
            app_entry.icon_path,
            "full",
        ],
    )
    .map_err(|e| format!("Could not update the app: {e}"))?;
    drop(conn);

    if existing.icon_path != app_entry.icon_path {
        remove_icon(&app, existing.icon_path.as_deref());
    }

    Ok(app_entry)
}

#[tauri::command]
pub fn delete_app(id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    let icon_path: Option<String> = conn
        .query_row(
            "SELECT icon_path FROM apps WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That app no longer exists.".to_string())?;

    conn.execute("DELETE FROM apps WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not remove the app: {e}"))?;
    drop(conn);

    remove_icon(&app, icon_path.as_deref());
    Ok(())
}

#[tauri::command]
pub fn launch_app(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    let entry: Option<(String, String, String)> = conn
        .query_row(
            "SELECT name, exe_path, args FROM apps WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    drop(conn);

    let (name, exe_path, args) =
        entry.ok_or_else(|| "That app no longer exists.".to_string())?;
    if !Path::new(&exe_path).is_file() {
        return Err(format!(
            "{name} could not be found at {exe_path}. Edit the app and choose the executable again."
        ));
    }

    let dir = Path::new(&exe_path)
        .parent()
        .unwrap_or_else(|| Path::new("C:\\"));
    let child = match std::process::Command::new(&exe_path)
        .args(crate::commands::launch::parse_args(&args))
        .current_dir(dir)
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.raw_os_error() == Some(740) => {
            return Err(format!(
                "{name} requires administrator permission. Start SMOZ Launcher as administrator to open it."
            ));
        }
        Err(error) => return Err(format!("Could not start {name}: {error}")),
    };

    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "UPDATE apps SET last_launched = ?2 WHERE id = ?1",
        params![id, db::now()],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);

    track_work_time(app, id, exe_path, child);
    Ok(())
}

const WORK_TIME_EVENT: &str = "work-app-time";

/// Tracks how long a launched app stays open and records it as a work session.
fn track_work_time(
    app: AppHandle,
    app_id: String,
    exe_path: String,
    mut child: std::process::Child,
) {
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let started = chrono::Utc::now();
        let session_id = crate::db::new_id();
        if let Ok(conn) = db::lock_mutex(&state.db) {
            let _ = conn.execute(
                "INSERT INTO app_sessions (id, app_id, started_at, heartbeat_at)
                 VALUES (?1, ?2, ?3, ?3)",
                params![session_id, app_id, started.to_rfc3339()],
            );
        }

        // Wait for the app to appear (spawners can hand off to another
        // process), then count until it has been gone for two polls.
        let mut seen = false;
        let mut misses: u32 = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));

            let child_alive = matches!(child.try_wait(), Ok(None));
            let alive = child_alive || app_process_alive(&exe_path);

            if alive {
                seen = true;
                misses = 0;
                if let Ok(conn) = db::lock_mutex(&state.db) {
                    let now = chrono::Utc::now().to_rfc3339();
                    let _ = conn.execute(
                        "UPDATE app_sessions SET heartbeat_at = ?2 WHERE id = ?1",
                        params![session_id, now],
                    );
                }
            } else {
                misses += 1;
                let limit = if seen { 2 } else { 5 };
                if misses >= limit {
                    break;
                }
            }
        }

        let ended = chrono::Utc::now();
        let duration = if seen {
            (ended - started).num_seconds().max(0)
        } else {
            0
        };
        if let Ok(conn) = db::lock_mutex(&state.db) {
            let _ = conn.execute(
                "UPDATE app_sessions SET ended_at = ?2, duration_seconds = ?3 WHERE id = ?1",
                params![session_id, ended.to_rfc3339(), duration],
            );
            let _ = conn.execute(
                "UPDATE apps SET total_seconds = total_seconds + ?2 WHERE id = ?1",
                params![app_id, duration],
            );
        }
        let _ = app.emit_to("main", WORK_TIME_EVENT, app_id);
    });
}

fn app_process_alive(exe_path: &str) -> bool {
    let target_name = Path::new(exe_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if target_name.is_empty() {
        return false;
    }

    let self_pid = std::process::id();
    let snapshot = crate::metrics::system_telemetry::snapshot_processes();
    for pid in snapshot.keys().copied() {
        if pid == self_pid {
            continue;
        }
        if let Some(image) = crate::metrics::system_telemetry::process_image_path(pid) {
            if image
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(exe_path)
            {
                return true;
            }
        } else if let Some((_, name)) = snapshot.get(&pid) {
            if name.eq_ignore_ascii_case(target_name) {
                return true;
            }
        }
    }
    false
}

/// Closes app sessions left open by a previous launcher run, using the last
/// heartbeat so time is not counted while the launcher was not watching.
pub fn recover_stale_app_sessions(conn: &rusqlite::Connection) {
    let rows = conn
        .prepare(
            "SELECT id, app_id, started_at, heartbeat_at
             FROM app_sessions WHERE ended_at IS NULL",
        )
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap_or_default();

    for (id, app_id, started_at, heartbeat_at) in rows {
        let duration = rfc3339_diff_seconds(&started_at, &heartbeat_at);
        let _ = conn.execute(
            "UPDATE app_sessions SET ended_at = ?2, duration_seconds = ?3 WHERE id = ?1",
            params![id, heartbeat_at, duration],
        );
        let _ = conn.execute(
            "UPDATE apps SET total_seconds = total_seconds + ?2 WHERE id = ?1",
            params![app_id, duration],
        );
    }
}

fn rfc3339_diff_seconds(start: &str, end: &str) -> i64 {
    match (
        chrono::DateTime::parse_from_rfc3339(start),
        chrono::DateTime::parse_from_rfc3339(end),
    ) {
        (Ok(start), Ok(end)) => (end - start).num_seconds().max(0),
        _ => 0,
    }
}

#[tauri::command]
pub fn extract_app_icon(exe_path: String, app: AppHandle) -> Result<String, String> {
    let exe_path = exe_path.trim();
    if exe_path.is_empty() || !Path::new(exe_path).is_file() {
        return Err("Choose an executable file first.".into());
    }
    extract_icon_to_file(&app, exe_path)
}

#[cfg(windows)]
fn extract_icon_png_bytes(exe: &Path) -> Result<Vec<u8>, String> {
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
    };

    struct Cleanup {
        icon: HICON,
        color: HBITMAP,
        mask: HBITMAP,
    }

    impl Drop for Cleanup {
        fn drop(&mut self) {
            unsafe {
                if !self.color.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.color.0));
                }
                if !self.mask.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.mask.0));
                }
                let _ = DestroyIcon(self.icon);
            }
        }
    }

    let path = exe.to_string_lossy();
    if path.trim().is_empty() {
        return Err("Choose an executable file first.".into());
    }

    let mut file = [0u16; 260];
    let encoded: Vec<u16> = path.encode_utf16().take(259).collect();
    file[..encoded.len()].copy_from_slice(&encoded);

    let mut icons = [HICON::default()];
    let count = unsafe { PrivateExtractIconsW(&file, 0, 256, 256, Some(&mut icons), None, 0) };
    if count == 0 || icons[0].is_invalid() {
        return Err("No icon found in that executable.".into());
    }

    let result = (|| -> Result<Vec<u8>, String> {
        let mut _cleanup = Cleanup {
            icon: icons[0],
            color: HBITMAP::default(),
            mask: HBITMAP::default(),
        };

        let mut info = ICONINFO::default();
        unsafe { GetIconInfo(icons[0], &mut info) }
            .map_err(|e| format!("Could not read the icon: {e}"))?;
        _cleanup.color = info.hbmColor;
        _cleanup.mask = info.hbmMask;
        let color = info.hbmColor;
        let mask = info.hbmMask;

        (|| -> Result<Vec<u8>, String> {
            if color.is_invalid() {
                return Err("The icon has no color bitmap.".into());
            }

            let mut bitmap = BITMAP::default();
            let got = unsafe {
                GetObjectW(
                    HGDIOBJ(color.0),
                    size_of::<BITMAP>() as i32,
                    Some(&mut bitmap as *mut _ as *mut c_void),
                )
            };
            if got == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight <= 0 {
                return Err("Could not measure the icon.".into());
            }
            let width = bitmap.bmWidth as u32;
            let height = bitmap.bmHeight as u32;

            let hdc = unsafe { CreateCompatibleDC(None) };
            if hdc.is_invalid() {
                return Err("Could not prepare the icon for saving.".into());
            }

            let pixels_result = (|| -> Result<Vec<u8>, String> {
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = width as i32;
                bmi.bmiHeader.biHeight = -(height as i32);
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = BI_RGB.0;

                let mut pixels = vec![0u8; (width * height * 4) as usize];
                let lines = unsafe {
                    GetDIBits(
                        hdc,
                        color,
                        0,
                        height,
                        Some(pixels.as_mut_ptr() as *mut c_void),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    )
                };
                if lines == 0 {
                    return Err("Could not read the icon pixels.".into());
                }

                if pixels.chunks_exact(4).all(|pixel| pixel[3] == 0) {
                    if mask.is_invalid() {
                        for pixel in pixels.chunks_exact_mut(4) {
                            pixel[3] = 255;
                        }
                    } else {
                        let mut mask_bmi = bmi;
                        mask_bmi.bmiHeader.biBitCount = 32;
                        mask_bmi.bmiHeader.biHeight = -(height as i32);
                        let mut mask_pixels = vec![0u8; (width * height * 4) as usize];
                        let mask_lines = unsafe {
                            GetDIBits(
                                hdc,
                                mask,
                                0,
                                height,
                                Some(mask_pixels.as_mut_ptr() as *mut c_void),
                                &mut mask_bmi,
                                DIB_RGB_COLORS,
                            )
                        };
                        if mask_lines == 0 {
                            for pixel in pixels.chunks_exact_mut(4) {
                                pixel[3] = 255;
                            }
                        } else {
                            for (pixel, mask_pixel) in pixels
                                .chunks_exact_mut(4)
                                .zip(mask_pixels.chunks_exact(4))
                            {
                                pixel[3] = if mask_pixel[0] == 0 { 255 } else { 0 };
                            }
                        }
                    }
                }

                for pixel in pixels.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }

                let mut png = Vec::new();
                {
                    let mut encoder = png::Encoder::new(&mut png, width, height);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    let mut writer = encoder
                        .write_header()
                        .map_err(|e| format!("Could not encode the icon: {e}"))?;
                    writer
                        .write_image_data(&pixels)
                        .map_err(|e| format!("Could not encode the icon: {e}"))?;
                    writer
                        .finish()
                        .map_err(|e| format!("Could not encode the icon: {e}"))?;
                }
                Ok(png)
            })();

            unsafe {
                let _ = DeleteDC(hdc);
            }
            pixels_result
        })()
    })();

    result
}

#[cfg(not(windows))]
fn extract_icon_png_bytes(_exe: &Path) -> Result<Vec<u8>, String> {
    Err("App icon extraction is only supported on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn select_columns_cover_every_mapped_field() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO apps (id, name, exe_path, args, icon_path, added_at, last_launched, launch_effect)
             VALUES ('a1', 'App', 'C:/app.exe', '', NULL, '2026-01-01T00:00:00Z', NULL, 'full')",
            [],
        )
        .unwrap();

        let app = conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM apps WHERE id = 'a1'"),
                [],
                map_app,
            )
            .unwrap();
        assert_eq!(app.id, "a1");
        assert_eq!(app.launch_effect.as_deref(), Some("full"));
        assert_eq!(app.total_seconds, 0);
    }
}
