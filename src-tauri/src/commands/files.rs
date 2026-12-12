use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedExe {
    pub path: String,
    pub name: String,
}

pub fn asset_dir(app: &AppHandle, kind: &str) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Could not find the app data folder: {e}"))?;
    let folder = if kind == "banner" {
        "banners"
    } else {
        "covers"
    };
    let dir = base.join(folder);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {folder}: {e}"))?;
    Ok(dir)
}

pub fn extension_for(path: &str) -> Option<&'static str> {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => "jpg",
            "png" => "png",
            "webp" => "webp",
            "mp4" => "mp4",
            "webm" => "webm",
            "m4v" => "m4v",
            _ => "invalid",
        })
        .filter(|ext| *ext != "invalid")
}

pub fn save_image_bytes(
    app: &AppHandle,
    kind: &str,
    bytes: &[u8],
    extension: &str,
) -> Result<String, String> {
    let dir = asset_dir(app, kind)?;
    let extension = if ["png", "jpg", "webp", "mp4", "webm", "m4v"].contains(&extension) {
        extension
    } else {
        "png"
    };
    let path = dir.join(format!("{}.{}", uuid::Uuid::new_v4(), extension));
    std::fs::write(&path, bytes).map_err(|e| format!("Could not save the file: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn import_image(app: AppHandle, source: String, kind: String) -> Result<String, String> {
    let extension = extension_for(&source)
        .ok_or_else(|| "Choose a PNG, JPG or WebP image, or an MP4/WebM video.".to_string())?;
    let dir = asset_dir(&app, &kind)?;
    let path = dir.join(format!("{}.{}", uuid::Uuid::new_v4(), extension));
    std::fs::copy(&source, &path).map_err(|e| format!("Could not copy that file: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn delete_image(path: String) -> Result<(), String> {
    if !(path.contains("covers") || path.contains("banners")) {
        return Err("That file is not managed by SMOZ Launcher.".into());
    }
    if Path::new(&path).exists() {
        std::fs::remove_file(&path).map_err(|e| format!("Could not delete the file: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn scan_folder(
    folder: String,
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<Vec<ScannedExe>, String> {
    let root = PathBuf::from(&folder);
    if !root.is_dir() {
        return Err("That folder does not exist anymore.".into());
    }

    let conn = crate::db::lock_mutex(&state.db)?;
    let known: std::collections::HashSet<String> = conn
        .prepare("SELECT exe_path FROM games")
        .map_err(|e| e.to_string())?
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    let mut found = Vec::new();
    let mut stack = vec![(root, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 || found.len() >= 300 {
            break;
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let skip = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| {
                        matches!(
                            n.to_ascii_lowercase().as_str(),
                            "node_modules" | "__pycache__" | ".git"
                        )
                    })
                    .unwrap_or(false);
                if !skip {
                    stack.push((path, depth + 1));
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("exe"))
                == Some(true)
            {
                let path_string = path.to_string_lossy().into_owned();
                if known.contains(&path_string) {
                    continue;
                }
                let name = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Unknown")
                    .to_string();
                found.push(ScannedExe {
                    path: path_string,
                    name,
                });
            }
        }
    }

    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::extension_for;

    #[test]
    fn accepts_image_and_video_covers() {
        assert_eq!(extension_for("C:\\art\\cover.PNG"), Some("png"));
        assert_eq!(extension_for("cover.jpeg"), Some("jpg"));
        assert_eq!(extension_for("clip.mp4"), Some("mp4"));
        assert_eq!(extension_for("clip.webm"), Some("webm"));
        assert_eq!(extension_for("clip.M4V"), Some("m4v"));
        assert_eq!(extension_for("clip.avi"), None);
    }
}
