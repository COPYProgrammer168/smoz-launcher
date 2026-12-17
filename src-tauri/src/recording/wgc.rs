//! Capture source selection shared by the recorder and the clip buffer.
//!
//! The actual frame capture is performed by ffmpeg's `gfxcapture` filter
//! (Windows Graphics Capture), which delivers GPU textures directly to the
//! encoder without back-pressuring DWM. This module only describes *what* to
//! capture; `recording::pipeline` turns it into ffmpeg arguments.

/// The area to capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureSource {
    /// A specific window, matched by its title. `hwnd` is kept for logging and
    /// future exact-handle capture; `gfxcapture` matches on the title regex.
    Window { title: String, hwnd: usize },
    /// A whole monitor, by DXGI output index.
    Monitor { index: u32 },
}

impl CaptureSource {
    pub fn label(&self) -> String {
        match self {
            Self::Window { title, .. } => format!("window:{title}"),
            Self::Monitor { index } => format!("monitor:{index}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_identify_the_capture_source() {
        assert_eq!(
            CaptureSource::Monitor { index: 2 }.label(),
            "monitor:2"
        );
        assert_eq!(
            CaptureSource::Window {
                title: "Game".into(),
                hwnd: 1
            }
            .label(),
            "window:Game"
        );
    }
}
