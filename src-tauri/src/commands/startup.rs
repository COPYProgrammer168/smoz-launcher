#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "SMOZ Launcher";

#[tauri::command]
pub fn get_startup_enabled() -> Result<bool, String> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(RUN_KEY)
            .map_err(|e| format!("Could not read the Windows startup settings: {e}"))?;
        match key.get_value::<String, _>(VALUE_NAME) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!(
                "Could not read the Windows startup setting: {error}"
            )),
        }
    }

    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

#[tauri::command]
pub fn set_startup_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(RUN_KEY)
            .map_err(|e| format!("Could not open the Windows startup settings: {e}"))?;
        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Could not locate SMOZ Launcher: {e}"))?;
            let command = format!("\"{}\"", exe.display());
            key.set_value(VALUE_NAME, &command)
                .map_err(|e| format!("Could not enable startup at login: {e}"))?;
        } else {
            match key.delete_value(VALUE_NAME) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!("Could not disable startup at login: {error}"));
                }
            }
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Startup at login is only supported on Windows.".into())
    }
}
