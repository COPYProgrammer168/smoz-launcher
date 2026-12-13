use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

static LOG: OnceLock<Mutex<File>> = OnceLock::new();

pub fn init(settings_path: &Path) {
    let path = settings_path.with_file_name("voice-debug.log");
    match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
    {
        Ok(file) => {
            let _ = LOG.set(Mutex::new(file));
            log(format_args!(
                "==== voice trace started pid={} log={} ====",
                std::process::id(),
                path.display()
            ));
        }
        Err(error) => {
            eprintln!("[voice-trace] could not open {}: {error}", path.display());
        }
    }
}

pub fn log(args: std::fmt::Arguments<'_>) {
    let thread = std::thread::current();
    let line = format!(
        "[{} pid={} {}] {}",
        chrono::Local::now().format("%H:%M:%S%.3f"),
        std::process::id(),
        thread.name().unwrap_or("unnamed"),
        args
    );
    eprintln!("{line}");
    if let Some(file) = LOG.get() {
        if let Ok(mut file) = file.lock() {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }
}

#[macro_export]
macro_rules! vlog {
    ($($arg:tt)*) => {
        $crate::audio::trace::log(format_args!($($arg)*))
    };
}
