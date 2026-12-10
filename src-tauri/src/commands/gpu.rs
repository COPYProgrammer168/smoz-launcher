use std::path::PathBuf;

use tauri::{AppHandle, Manager};

pub const REG_PATH: &str = "Software\\Microsoft\\DirectX\\UserGpuPreferences";

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuAdapter {
    pub name: String,
    pub vendor: String,
    pub vendor_id: u32,
    pub dedicated_vram_mb: u64,
    pub high_performance: bool,
    pub power_saving: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuPreferenceEntry {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn vendor_name(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10DE => "NVIDIA",
        0x8086 => "Intel",
        0x1002 | 0x1022 => "AMD",
        0x13B5 => "ARM",
        0x1414 => "Microsoft",
        _ => "Unknown",
    }
}

pub fn gpu_pref_from_mode(mode: &str) -> Result<u8, String> {
    match mode {
        "windows_default" => Ok(0),
        "power_saving" => Ok(1),
        "high_performance" => Ok(2),
        _ => Err("Choose a valid GPU preference.".into()),
    }
}

pub fn mode_from_gpu_pref(value: u8) -> &'static str {
    match value {
        0 => "windows_default",
        1 => "power_saving",
        _ => "high_performance",
    }
}

pub fn parse_gpu_preference(data: &str) -> Option<u8> {
    for segment in data.split(';') {
        let segment = segment.trim();
        if let Some(rest) = segment.strip_prefix("GpuPreference=") {
            let value = rest.trim().parse::<u8>().ok()?;
            return if value <= 2 { Some(value) } else { None };
        }
    }
    None
}

pub fn merge_gpu_preference(data: &str, preference: u8) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut replaced = false;
    for segment in data.split(';') {
        if segment.trim().is_empty() {
            continue;
        }
        if segment.trim().starts_with("GpuPreference=") {
            if !replaced {
                parts.push(format!("GpuPreference={preference}"));
                replaced = true;
            }
        } else {
            parts.push(segment.trim().to_string());
        }
    }
    if !replaced {
        parts.push(format!("GpuPreference={preference}"));
    }
    let mut merged = parts.join(";");
    merged.push(';');
    merged
}

fn expand_env(input: &str) -> Result<String, String> {
    let mut output = String::new();
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        output.push_str(&rest[..start]);
        let Some(end) = rest[start + 1..].find('%') else {
            output.push_str(&rest[start..]);
            return Ok(output);
        };
        let name = &rest[start + 1..start + 1 + end];
        match std::env::var(name) {
            Ok(value) => output.push_str(&value),
            Err(_) => return Err(format!("The environment variable %{name}% is not set.")),
        }
        rest = &rest[start + 1 + end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

fn strip_verbatim(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = path.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

/// Normalize a game executable path to the exact absolute form used as the
/// Windows GPU preference value name.
pub fn normalize_exe_path(input: &str) -> Result<String, String> {
    let cleaned = input.trim().trim_matches('"').trim();
    if cleaned.is_empty() {
        return Err("Choose a game executable first.".into());
    }
    let expanded = expand_env(cleaned)?;
    let expanded = expanded.trim().trim_matches('"').trim();
    let path = PathBuf::from(expanded.replace('/', "\\"));

    if !path.is_absolute() {
        return Err("Use the full path to the game executable.".into());
    }
    let is_exe = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("exe"))
        == Some(true);
    if !is_exe {
        return Err("GPU preferences can only be set for .exe files.".into());
    }
    if !path.is_file() {
        return Err("The executable could not be found. Check the game path.".into());
    }

    match std::fs::canonicalize(&path) {
        Ok(canonical) => Ok(strip_verbatim(&canonical.to_string_lossy())),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err("Windows denied access to that executable path.".into())
        }
        Err(_) => {
            // The file exists but canonicalization failed; fall back to a clean
            // absolute string so the preference can still be applied.
            Ok(path.to_string_lossy().replace('/', "\\"))
        }
    }
}

fn friendly_io_error(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "Windows denied access to the GPU preference registry. Check security software or user permissions.".into()
        }
        std::io::ErrorKind::NotFound => {
            "That GPU preference could not be found in the Windows registry.".into()
        }
        _ => format!("Windows registry error: {error}"),
    }
}

#[cfg(windows)]
fn registry_key(create: bool) -> std::io::Result<winreg::RegKey> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if create {
        hkcu.create_subkey(REG_PATH).map(|(key, _)| key)
    } else {
        hkcu.open_subkey_with_flags(REG_PATH, KEY_READ | KEY_WRITE)
    }
}

#[cfg(windows)]
fn read_preference_raw(path: &str) -> Result<Option<String>, String> {
    let key = match registry_key(false) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(friendly_io_error(&error)),
    };
    match key.get_value::<String, _>(path) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(friendly_io_error(&error)),
    }
}

#[cfg(windows)]
fn write_preference_raw(path: &str, preference: u8) -> Result<(), String> {
    let key = registry_key(true).map_err(|error| friendly_io_error(&error))?;
    let existing = match key.get_value::<String, _>(path) {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(friendly_io_error(&error)),
    };
    let merged = merge_gpu_preference(&existing, preference);
    key.set_value(path, &merged)
        .map_err(|error| friendly_io_error(&error))
}

#[cfg(windows)]
fn delete_preference_raw(path: &str) -> Result<(), String> {
    let key = match registry_key(true) {
        Ok(key) => key,
        Err(error) => return Err(friendly_io_error(&error)),
    };
    match key.delete_value(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(friendly_io_error(&error)),
    }
}

#[cfg(windows)]
fn preference_for_normalized(path: &str) -> Result<String, String> {
    let raw = read_preference_raw(path)?;
    Ok(match raw.as_deref().and_then(parse_gpu_preference) {
        Some(value) => mode_from_gpu_pref(value).to_string(),
        None => "not_set".to_string(),
    })
}

fn normalize_or_error(path: &str) -> Result<String, String> {
    normalize_exe_path(path)
}

// ---------------------------------------------------------------------------
// GPU detection
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn enumerate_gpus() -> Result<Vec<GpuAdapter>, String> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory6, DXGI_ADAPTER_FLAG_SOFTWARE,
        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let _guard = ComGuard(initialized);

    let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory1() }
        .map_err(|error| format!("Could not query DirectX adapters: {error}"))?;

    let mapped_luid = |preference| -> Option<windows::Win32::Foundation::LUID> {
        let adapter =
            unsafe { factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, preference) }.ok()?;
        let desc = unsafe { adapter.GetDesc1() }.ok()?;
        Some(desc.AdapterLuid)
    };
    let high_luid = mapped_luid(DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE);
    let power_luid = mapped_luid(DXGI_GPU_PREFERENCE_MINIMUM_POWER);
    let same_luid = |a: &windows::Win32::Foundation::LUID,
                     b: &Option<windows::Win32::Foundation::LUID>| {
        b.map(|other| a.LowPart == other.LowPart && a.HighPart == other.HighPart)
            .unwrap_or(false)
    };

    let mut adapters = Vec::new();
    let mut index = 0u32;
    loop {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        index += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let name = String::from_utf16_lossy(&desc.Description)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if name.is_empty() || name.to_ascii_lowercase().contains("microsoft basic render") {
            continue;
        }
        adapters.push(GpuAdapter {
            name,
            vendor: vendor_name(desc.VendorId).to_string(),
            vendor_id: desc.VendorId,
            dedicated_vram_mb: desc.DedicatedVideoMemory as u64 / (1024 * 1024),
            high_performance: same_luid(&desc.AdapterLuid, &high_luid),
            power_saving: same_luid(&desc.AdapterLuid, &power_luid),
        });
    }

    if adapters.is_empty() {
        return Err("No hardware GPUs were detected.".into());
    }
    Ok(adapters)
}

#[tauri::command]
pub fn list_gpus() -> Result<Vec<GpuAdapter>, String> {
    #[cfg(windows)]
    {
        enumerate_gpus()
    }
    #[cfg(not(windows))]
    {
        Err("GPU preferences are only supported on Windows.".into())
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_gpu_preference(exe_path: String) -> Result<String, String> {
    #[cfg(windows)]
    {
        let path = normalize_or_error(&exe_path)?;
        preference_for_normalized(&path)
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        Err("GPU preferences are only supported on Windows.".into())
    }
}

#[tauri::command]
pub fn set_gpu_preference(exe_path: String, mode: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let preference = gpu_pref_from_mode(&mode)?;
        let path = normalize_or_error(&exe_path)?;
        write_preference_raw(&path, preference)
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, mode);
        Err("GPU preferences are only supported on Windows.".into())
    }
}

#[tauri::command]
pub fn clear_gpu_preference(exe_path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let path = normalize_or_error(&exe_path)?;
        delete_preference_raw(&path)
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        Err("GPU preferences are only supported on Windows.".into())
    }
}

#[tauri::command]
pub fn get_gpu_preferences_bulk(paths: Vec<String>) -> Vec<GpuPreferenceEntry> {
    paths
        .into_iter()
        .map(|path| match normalize_or_error(&path) {
            #[cfg(windows)]
            Ok(normalized) => match preference_for_normalized(&normalized) {
                Ok(mode) => GpuPreferenceEntry {
                    path,
                    mode: Some(mode),
                    applied: None,
                    error: None,
                },
                Err(error) => GpuPreferenceEntry {
                    path,
                    mode: None,
                    applied: None,
                    error: Some(error),
                },
            },
            #[cfg(not(windows))]
            Ok(_) => GpuPreferenceEntry {
                path,
                mode: None,
                applied: None,
                error: Some("GPU preferences are only supported on Windows.".into()),
            },
            Err(error) => GpuPreferenceEntry {
                path,
                mode: None,
                applied: None,
                error: Some(error),
            },
        })
        .collect()
}

#[tauri::command]
pub fn set_gpu_preferences_bulk(
    paths: Vec<String>,
    mode: String,
    only_if_not_set: bool,
) -> Vec<GpuPreferenceEntry> {
    let target = gpu_pref_from_mode(&mode).ok();
    paths
        .into_iter()
        .map(|path| {
            let Some(target) = target else {
                return GpuPreferenceEntry {
                    path,
                    mode: None,
                    applied: Some(false),
                    error: Some("Choose a valid GPU preference.".into()),
                };
            };
            match normalize_or_error(&path) {
                #[cfg(windows)]
                Ok(normalized) => {
                    let existing = match read_preference_raw(&normalized) {
                        Ok(value) => value.and_then(|raw| parse_gpu_preference(&raw)),
                        Err(error) => {
                            return GpuPreferenceEntry {
                                path,
                                mode: None,
                                applied: Some(false),
                                error: Some(error),
                            };
                        }
                    };
                    if only_if_not_set && existing.is_some() {
                        return GpuPreferenceEntry {
                            path,
                            mode: Some(mode_from_gpu_pref(existing.unwrap()).to_string()),
                            applied: Some(false),
                            error: None,
                        };
                    }
                    match write_preference_raw(&normalized, target) {
                        Ok(()) => GpuPreferenceEntry {
                            path,
                            mode: Some(mode_from_gpu_pref(target).to_string()),
                            applied: Some(true),
                            error: None,
                        },
                        Err(error) => GpuPreferenceEntry {
                            path,
                            mode: None,
                            applied: Some(false),
                            error: Some(error),
                        },
                    }
                }
                #[cfg(not(windows))]
                Ok(_) => GpuPreferenceEntry {
                    path,
                    mode: None,
                    applied: Some(false),
                    error: Some("GPU preferences are only supported on Windows.".into()),
                },
                Err(error) => GpuPreferenceEntry {
                    path,
                    mode: None,
                    applied: Some(false),
                    error: Some(error),
                },
            }
        })
        .collect()
}

#[tauri::command]
pub fn open_windows_graphics_settings() -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:display-advancedgraphics"])
            .creation_flags(0x08000000)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open Windows Graphics settings: {error}"))
    }
    #[cfg(not(windows))]
    {
        Err("Windows Graphics settings are only available on Windows.".into())
    }
}

// ---------------------------------------------------------------------------
// Auto-apply policy
// ---------------------------------------------------------------------------

struct GpuSettings {
    default_mode: String,
    auto_apply: bool,
}

fn read_gpu_settings(app: &AppHandle) -> GpuSettings {
    let fallback = GpuSettings {
        default_mode: "high_performance".into(),
        auto_apply: true,
    };
    let Ok(dir) = app.path().app_data_dir() else {
        return fallback;
    };
    let file = dir.join("settings.json");
    let Ok(text) = std::fs::read_to_string(file) else {
        return fallback;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return fallback;
    };
    let configured = value
        .get("defaultGpuMode")
        .or_else(|| value.get("default_gpu_mode"))
        .and_then(|entry| entry.as_str())
        .unwrap_or("high_performance");
    let mode = if gpu_pref_from_mode(configured).is_ok() {
        configured.to_string()
    } else {
        "high_performance".into()
    };
    let auto_apply = value
        .get("autoApplyDefaultGpu")
        .or_else(|| value.get("auto_apply_default_gpu"))
        .and_then(|entry| entry.as_bool())
        .unwrap_or(true);
    GpuSettings {
        default_mode: mode,
        auto_apply,
    }
}

/// Apply the configured default GPU preference to a game only when Windows has
/// no preference for that exact executable. Never blocks the caller and never
/// overwrites an existing value (an explicit Windows default counts as set).
pub fn apply_default_if_unset(app: &AppHandle, exe_path: &str) {
    let settings = read_gpu_settings(app);
    if !settings.auto_apply {
        return;
    }
    let Ok(target) = gpu_pref_from_mode(&settings.default_mode) else {
        return;
    };
    #[cfg(windows)]
    {
        let normalized = match normalize_exe_path(exe_path) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("[gpu] skipped auto-apply for {exe_path}: {error}");
                return;
            }
        };
        match read_preference_raw(&normalized) {
            Ok(Some(_)) => {}
            Ok(None) => {
                if let Err(error) = write_preference_raw(&normalized, target) {
                    eprintln!("[gpu] auto-apply failed for {normalized}: {error}");
                } else {
                    eprintln!(
                        "[gpu] auto-applied {} to {normalized}",
                        mode_from_gpu_pref(target)
                    );
                }
            }
            Err(error) => eprintln!("[gpu] auto-apply read failed for {normalized}: {error}"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (app, exe_path, target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gpu_preference_values() {
        assert_eq!(parse_gpu_preference("GpuPreference=0;"), Some(0));
        assert_eq!(parse_gpu_preference("GpuPreference=1;"), Some(1));
        assert_eq!(
            parse_gpu_preference("GpuPreference=2;SwapEffectUpgradeEnable=1;"),
            Some(2)
        );
        assert_eq!(
            parse_gpu_preference("SwapEffectUpgradeEnable=1;GpuPreference=2;"),
            Some(2)
        );
        assert_eq!(parse_gpu_preference("GpuPreference=9;"), None);
        assert_eq!(parse_gpu_preference("GpuPreference=x;"), None);
        assert_eq!(parse_gpu_preference("SwapEffectUpgradeEnable=1;"), None);
        assert_eq!(parse_gpu_preference(""), None);
    }

    #[test]
    fn merges_gpu_preference_without_dropping_flags() {
        assert_eq!(
            merge_gpu_preference("GpuPreference=1;SwapEffectUpgradeEnable=1;", 2),
            "GpuPreference=2;SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(
            merge_gpu_preference("SwapEffectUpgradeEnable=1;", 1),
            "SwapEffectUpgradeEnable=1;GpuPreference=1;"
        );
        assert_eq!(
            merge_gpu_preference("GpuPreference=2;", 0),
            "GpuPreference=0;"
        );
        assert_eq!(merge_gpu_preference("", 2), "GpuPreference=2;");
        assert_eq!(
            merge_gpu_preference(
                "GpuPreference=0;GpuPreference=1;SwapEffectUpgradeEnable=1;",
                2
            ),
            "GpuPreference=2;SwapEffectUpgradeEnable=1;"
        );
    }

    #[test]
    fn mode_mapping_round_trips() {
        for mode in ["windows_default", "power_saving", "high_performance"] {
            let value = gpu_pref_from_mode(mode).unwrap();
            assert_eq!(mode_from_gpu_pref(value), mode);
        }
        assert!(gpu_pref_from_mode("not_set").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn normalizes_paths_and_expands_environment() {
        let dir = std::env::temp_dir().join(format!("smoz-gpu-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Game.exe");
        std::fs::write(&exe, b"stub").unwrap();
        let plain = exe.to_string_lossy().to_string();

        let quoted = format!("  \"{}\"  ", plain);
        let normalized = normalize_exe_path(&quoted).unwrap();
        assert_eq!(normalized, plain);
        assert!(!normalized.contains('/'));

        let forward = plain.replace('\\', "/");
        assert_eq!(normalize_exe_path(&forward).unwrap(), plain);

        std::env::set_var("SMOZ_GPU_TEST_DIR", dir.to_string_lossy().to_string());
        let with_var = "%SMOZ_GPU_TEST_DIR%\\Game.exe";
        assert_eq!(normalize_exe_path(with_var).unwrap(), plain);
        std::env::remove_var("SMOZ_GPU_TEST_DIR");

        let txt = dir.join("notes.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(normalize_exe_path(&txt.to_string_lossy())
            .unwrap_err()
            .contains(".exe"));

        let missing = dir.join("Missing.exe");
        assert!(normalize_exe_path(&missing.to_string_lossy())
            .unwrap_err()
            .contains("could not be found"));

        assert!(normalize_exe_path("Game.exe")
            .unwrap_err()
            .contains("full path"));

        std::fs::remove_dir_all(&dir).ok();
    }
}
