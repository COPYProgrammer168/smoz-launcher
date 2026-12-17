//! Recording diagnostics: a durable log of the exact capture configuration and
//! periodic encoder health samples.
//!
//! The file lives next to the recordings (`SMOZ Launcher\\recording-diagnostics.log`)
//! so a user reporting "recording is slow" can hand over one file that contains
//! the full ffmpeg command line, the detected GPU/encoder, and `speed=` /
//! `drop=` samples taken while recording.

use std::fs::{OpenOptions, create_dir_all};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime};

/// Shared handle stored in the recorder service.
#[derive(Default)]
pub struct DiagnosticsLog {
    path: Mutex<Option<PathBuf>>,
}

impl DiagnosticsLog {
    /// Opens (or creates) the log at `path` and writes a session header.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            create_dir_all(parent)?;
        }
        OpenOptions::new().create(true).append(true).open(path)?;
        let log = Self {
            path: Mutex::new(Some(path.to_path_buf())),
        };
        log.write(&format!(
            "\n=== SMOZ recording session {} ===\n",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default()
        ));
        Ok(log)
    }

    pub fn write(&self, line: &str) {
        let Ok(guard) = self.path.lock() else {
            return;
        };
        let Some(path) = guard.as_ref() else {
            return;
        };
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }

    /// Records the exact command and the environment it runs in.
    pub fn write_startup(
        &self,
        command_line: &str,
        vendor: &str,
        encoder: &str,
        conversion: &str,
        notes: &[String],
    ) {
        self.write(&format!(
            "[{}] start vendor={vendor} encoder={encoder} conversion={conversion}",
            timestamp()
        ));
        self.write(&format!("command: {command_line}"));
        for note in notes {
            self.write(&format!("probe: {note}"));
        }
    }

    /// Records a progress sample. Called roughly every two seconds.
    pub fn write_sample(&self, speed: f64, drop: u64, frames: Option<u64>) {
        let warning = if speed < 1.0 {
            " SLOW: encoder cannot keep up"
        } else if drop > 0 {
            " DROPPED FRAMES"
        } else {
            ""
        };
        self.write(&format!(
            "[{}] speed={speed:.2}x drop={drop} frames={}{warning}",
            timestamp(),
            frames.map(|value| value.to_string()).unwrap_or_else(|| "-".into())
        ));
    }

    pub fn write_stop(&self, elapsed_seconds: f64, bytes: u64) {
        self.write(&format!(
            "[{}] stop elapsed={elapsed_seconds:.1}s bytes={bytes}",
            timestamp()
        ));
    }
}

fn timestamp() -> String {
    chrono::Local::now().format("%H:%M:%S%.3f").to_string()
}

/// Tracks progress between samples so the recorder only logs at a fixed rate.
pub struct SampleClock {
    started: Instant,
    last: Instant,
}

impl SampleClock {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last: now,
        }
    }

    pub fn elapsed(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// True (and resets the timer) when at least `period` has passed.
    pub fn due(&mut self, period: std::time::Duration) -> bool {
        if self.last.elapsed() >= period {
            self.last = Instant::now();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_clock_respects_the_period() {
        let mut clock = SampleClock::new();
        assert!(!clock.due(std::time::Duration::from_secs(2)));
        clock.last = Instant::now() - std::time::Duration::from_secs(3);
        assert!(clock.due(std::time::Duration::from_secs(2)));
    }
}
