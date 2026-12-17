//! Hardware-accelerated game capture pipeline.
//!
//! ## Why this exists
//!
//! The original recorder used `ddagrab` (Desktop Duplication) and immediately
//! ran `hwdownload,format=bgra` on every frame. Desktop Duplication makes DWM
//! back-pressure the compositor: while a capture session is active the game's
//! present rate is throttled (a 144 Hz game dropped to ~56 fps, GPU usage fell
//! from 99% to 40%). Pulling every frame back to system memory added a second,
//! independent cost.
//!
//! This module replaces that with:
//!
//! * `gfxcapture` (a lavfi source filter, Windows Graphics Capture based). It
//!   targets the game window or monitor directly, delivers GPU textures, never
//!   back-pressures DWM, and can do the 1080p framing itself on the GPU via
//!   `width`/`height`/`resize_mode`.
//! * A hardware H.264 encoder (`h264_nvenc`, `h264_qsv`, `h264_amf`). `libx264`
//!   is never selected: CPU encoding is what caused the CPU spike.
//! * GPU-side BGRA → NV12 conversion. Verified live on a hybrid laptop
//!   (Intel UHD display + RTX 3060): the QSV-derive graph works, CUDA-derive
//!   from the Intel display adapter does not, and `scale_d3d11` texture
//!   creation can fail on some drivers — so the pipeline is *probed*, not
//!   assumed (see [`probe_conversion`]).
//! * `-loglevel error -nostats`, stderr drained on a background thread.
//! * Matroska during capture (crash-safe), remuxed to MP4 with `-c copy`.
//!
//! ## Pipeline probing
//!
//! GPU filter graphs depend on the driver stack. Rather than guess,
//! [`probe_conversion`] runs each candidate against a real 0.4 s capture of the
//! primary monitor and keeps the first one that produces frames. Candidates are
//! ordered from the fully-on-GPU graph to a software-conversion fallback, and
//! the chosen tier is recorded in the diagnostics log.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::recording::wgc::CaptureSource;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROBE_SECONDS: &str = "0.4";

/// GPU vendor, detected from the DXGI adapter that owns the given output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Nvidia,
    Intel,
    Amd,
    Unknown,
}

impl GpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nvidia => "NVIDIA",
            Self::Intel => "Intel",
            Self::Amd => "AMD",
            Self::Unknown => "Unknown",
        }
    }
}

/// The hardware encoder selected for this capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwEncoder {
    Nvenc,
    Qsv,
    Amf,
}

impl HwEncoder {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
        }
    }

    /// The GPU scaler that converts BGRA → NV12 without a CPU round-trip.
    pub fn scaler(self) -> &'static str {
        match self {
            Self::Nvenc => "scale_cuda",
            Self::Qsv => "scale_qsv",
            Self::Amf => "scale_d3d11",
        }
    }

    /// The hardware overlay filter that composites two frames of this encoder's
    /// device type, used by the blurred-background clip framing. `None` where
    /// no such filter exists.
    pub fn overlay(self) -> Option<&'static str> {
        match self {
            Self::Nvenc => Some("overlay_cuda"),
            Self::Qsv => Some("overlay_qsv"),
            Self::Amf => None,
        }
    }
}

/// How frames reach the encoder. Ordered from cheapest to most expensive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversion {
    /// Pure D3D11 graph: `scale_d3d11` converts BGRA → NV12 on the GPU.
    D3d11,
    /// D3D11 → QSV surface derivation, then `scale_qsv`. Verified working on a
    /// hybrid laptop whose display runs on the Intel iGPU.
    QsvDerive,
    /// D3D11 → CUDA derivation, then `scale_cuda` (NVENC). Works when the
    /// captured frames live on the NVIDIA adapter.
    CudaDerive,
    /// Last resort: download to system memory and convert on the CPU. Still a
    /// hardware encoder and still no Desktop Duplication, so strictly cheaper
    /// than the old pipeline — but logged as a degraded path.
    SoftwareConvert,
}

impl Conversion {
    pub fn label(self) -> &'static str {
        match self {
            Self::D3d11 => "d3d11-gpu",
            Self::QsvDerive => "qsv-derive",
            Self::CudaDerive => "cuda-derive",
            Self::SoftwareConvert => "software-convert",
        }
    }

    fn init_hw_device(self) -> Option<&'static str> {
        match self {
            // The QSV derive needs the D3D11 device created up front; the CUDA
            // derive creates its own context from the frame's device.
            Self::QsvDerive => Some("d3d11va=d3d"),
            _ => None,
        }
    }

    fn filter(self, color_filter: Option<&str>) -> String {
        let base = match self {
            Self::D3d11 => "scale_d3d11=format=nv12".to_string(),
            Self::QsvDerive => "hwmap=derive_device=qsv,scale_qsv=format=nv12".to_string(),
            Self::CudaDerive => "hwmap=derive_device=cuda,scale_cuda=format=nv12".to_string(),
            Self::SoftwareConvert => "hwdownload,format=bgra,format=nv12".to_string(),
        };
        match color_filter.filter(|chain| !chain.trim().is_empty()) {
            Some(chain) if self == Self::SoftwareConvert => {
                format!("hwdownload,format=bgra,{chain},format=nv12")
            }
            Some(chain) => format!("{base},hwdownload,format=bgra,{chain},format=nv12"),
            None => base,
        }
    }
}

/// Encoder candidates for a vendor, most-preferred first.
///
/// Hybrid laptops are the reason this is a list: the display may be wired to
/// the iGPU while a discrete GPU does the encoding (or the reverse). Trying the
/// other vendors' encoders keeps recording working instead of failing.
pub fn encoder_candidates(vendor: GpuVendor) -> &'static [HwEncoder] {
    match vendor {
        GpuVendor::Nvidia => &[HwEncoder::Nvenc, HwEncoder::Qsv, HwEncoder::Amf],
        GpuVendor::Intel => &[HwEncoder::Qsv, HwEncoder::Nvenc, HwEncoder::Amf],
        GpuVendor::Amd => &[HwEncoder::Amf, HwEncoder::Nvenc, HwEncoder::Qsv],
        GpuVendor::Unknown => &[HwEncoder::Nvenc, HwEncoder::Qsv, HwEncoder::Amf],
    }
}

/// Conversion candidates for an encoder, most-preferred first.
fn conversion_candidates(encoder: HwEncoder) -> &'static [Conversion] {
    match encoder {
        HwEncoder::Amf => &[Conversion::D3d11, Conversion::SoftwareConvert],
        HwEncoder::Qsv => &[
            Conversion::QsvDerive,
            Conversion::D3d11,
            Conversion::SoftwareConvert,
        ],
        HwEncoder::Nvenc => &[
            Conversion::D3d11,
            Conversion::CudaDerive,
            Conversion::SoftwareConvert,
        ],
    }
}

/// Detects the GPU vendor for the adapter driving the given DXGI output index.
#[cfg(windows)]
pub fn detect_vendor(output_index: u32) -> GpuVendor {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    let result = (|| {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
        let mut adapter_index = 0u32;
        let mut seen = 0u32;
        loop {
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(adapter_index) }) else {
                break;
            };
            adapter_index += 1;
            let mut output = 0u32;
            loop {
                let Ok(_output) = (unsafe { adapter.EnumOutputs(output) }) else {
                    break;
                };
                output += 1;
                if seen == output_index {
                    let desc = unsafe { adapter.GetDesc1() }.ok()?;
                    return Some(vendor_from_id(desc.VendorId));
                }
                seen += 1;
            }
        }
        None
    })();
    result.unwrap_or(GpuVendor::Unknown)
}

#[cfg(not(windows))]
pub fn detect_vendor(_output_index: u32) -> GpuVendor {
    GpuVendor::Unknown
}

fn vendor_from_id(vendor_id: u32) -> GpuVendor {
    match vendor_id {
        0x10DE => GpuVendor::Nvidia,
        0x8086 => GpuVendor::Intel,
        0x1002 | 0x1022 => GpuVendor::Amd,
        _ => GpuVendor::Unknown,
    }
}

/// The `gfxcapture` input string for a source, with GPU-side framing.
///
/// Framing (1080p canvas, aspect handling) is done by the capture filter itself
/// via `width`/`height`/`resize_mode` — zero extra filters:
///
/// * `Stretch` → `resize_mode=scale`
/// * `Crop` → `resize_mode=crop` (keeps the center, crops overflow)
/// * `Fit` → `resize_mode=scale_aspect` (letterbox: preserves aspect, black bars)
/// * `Fit` + blurred background → native size; the blur composite is a filter
///   graph concern (see [`blur_filter`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Native,
    Stretch,
    Crop,
    FitLetterbox,
}

pub fn capture_input(source: &CaptureSource, framing: Framing, fps: u32) -> String {
    let fps = fps.clamp(15, 240);
    let mut input = String::from("gfxcapture=");
    match source {
        CaptureSource::Window { title, hwnd } => {
            if *hwnd != 0 {
                input.push_str(&format!("hwnd={hwnd}"));
            } else {
                // The title is a regular expression; anchor it so a substring match
                // cannot pick a different window.
                input.push_str(&format!("window_title=^{}$", escape_regex(title)));
            }
        }
        CaptureSource::Monitor { index } => {
            input.push_str(&format!("monitor_idx={index}"));
        }
    }
    input.push_str(&format!(":max_framerate={fps}"));
    match framing {
        Framing::Native => {}
        Framing::Stretch => input.push_str(":width=1920:height=1080:resize_mode=scale"),
        Framing::Crop => input.push_str(":width=1920:height=1080:resize_mode=crop"),
        Framing::FitLetterbox => {
            input.push_str(":width=1920:height=1080:resize_mode=scale_aspect")
        }
    }
    input
}

/// The GPU blur-composite graph for `Fit` + blurred background, ending in
/// `[vout]` as NV12. Returns `None` when the encoder has no hardware overlay
/// filter (AMF), in which case the caller falls back to software.
pub fn blur_filter(encoder: HwEncoder, color_filter: Option<&str>) -> Option<String> {
    let overlay = encoder.overlay()?;
    let scaler = encoder.scaler();
    let derive = match encoder {
        HwEncoder::Qsv => "hwmap=derive_device=qsv,",
        HwEncoder::Nvenc => "hwmap=derive_device=cuda,",
        HwEncoder::Amf => "",
    };
    let color = color_filter
        .filter(|chain| !chain.trim().is_empty())
        .map(|chain| format!(",{chain}"))
        .unwrap_or_default();
    Some(format!(
        "[0:v]hwdownload,format=bgra{color},split=2[bgsrc][fgsrc];\
         [bgsrc]scale=1920:1080:force_original_aspect_ratio=increase:flags=bilinear,\
         crop=1920:1080,boxblur=20:2[bgcpu];\
         [fgsrc]scale=1920:1080:force_original_aspect_ratio=decrease:flags=bilinear[fgcpu];\
         [bgcpu]format=nv12,hwupload[bggpu];\
         [fgcpu]format=nv12{derive}{scaler}=format=nv12[fggpu];\
         [bggpu][fggpu]{overlay}:shortest=1,format=nv12[vout]"
    ))
}

/// Builds the ffmpeg argument list for one (encoder, conversion) candidate.
///
/// `framing` selects what `gfxcapture` itself does to the frames; `filter`
/// overrides the conversion graph when a caller needs a custom one (blur).
pub fn build_capture_args(
    source: &CaptureSource,
    encoder: HwEncoder,
    conversion: Conversion,
    framing: Framing,
    fps: u32,
    output: &Path,
    filter_override: Option<&str>,
    color_filter: Option<&str>,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    let mut push = |value: &str| args.push(OsString::from(value));

    // Quiet, stats-free logging; diagnostics come from our own stderr sampler.
    for value in ["-hide_banner", "-loglevel", "error", "-nostats", "-y"] {
        push(value);
    }
    if let Some(device) = conversion.init_hw_device() {
        push("-init_hw_device");
        push(device);
    }

    // --- Capture input (lavfi source filter) ------------------------------
    push("-f");
    push("lavfi");
    push("-i");
    push(&capture_input(source, framing, fps));

    // --- Filter graph -----------------------------------------------------
    // `gfxcapture` emits BGRA hardware frames; every graph ends in NV12, which
    // all three encoders accept. NOTE: no `-pix_fmt` here — it would force a
    // software auto-scale that cannot accept d3d11 frames.
    push("-vf");
    push(
        &filter_override
            .map(str::to_string)
            .unwrap_or_else(|| conversion.filter(color_filter)),
    );

    // --- Encoder ---------------------------------------------------------
    push("-c:v");
    push(encoder.name());
    for value in encoder_args(encoder) {
        push(value);
    }
    push("-g");
    push(&(fps.clamp(15, 240) * 2).to_string());

    // --- Container -------------------------------------------------------
    // Matroska is crash-safe: a killed encoder still leaves a playable file.
    // The stop path remuxes to MP4 with `-c copy`.
    push("-an");
    push("-f");
    push("matroska");
    args.push(output.as_os_str().to_os_string());
    args
}

fn encoder_args(encoder: HwEncoder) -> Vec<&'static str> {
    match encoder {
        HwEncoder::Nvenc => vec![
            "-preset", "p4", "-tune", "hq", "-rc", "vbr", "-cq", "23", "-b:v", "0",
        ],
        HwEncoder::Qsv => vec!["-preset", "veryfast", "-global_quality", "23"],
        HwEncoder::Amf => vec!["-quality", "speed", "-rc", "cqp", "-qp_i", "22", "-qp_p", "24"],
    }
}

fn escape_regex(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(
            ch,
            '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|' | '\\'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Probes the conversion candidates for one encoder against a real 0.4 s
/// capture and returns the first that produces output, plus probe notes.
///
/// A short live capture exercises the exact filter graph and encoder the
/// recording will use, which is far more reliable than `-encoders` (which only
/// proves the encoder exists — on a hybrid laptop NVENC "exists" but cannot
/// derive frames from the Intel display adapter).
pub fn probe_conversion(
    ffmpeg: &Path,
    encoder: HwEncoder,
    fps: u32,
    color_filter: Option<&str>,
) -> Option<(Conversion, Vec<String>)> {
    let mut notes = Vec::new();
    let probe_source = CaptureSource::Monitor { index: 0 };
    for &conversion in conversion_candidates(encoder) {
        let output = probe_output_path();
        let args = build_capture_args(
            &probe_source,
            encoder,
            conversion,
            Framing::Native,
            fps,
            &output,
            None,
            color_filter,
        );
        match run_probe(ffmpeg, &args) {
            Ok(()) => {
                let _ = std::fs::remove_file(&output);
                notes.push(format!(
                    "selected {} + {} (probe succeeded)",
                    encoder.name(),
                    conversion.label()
                ));
                return Some((conversion, notes));
            }
            Err(error) => {
                let _ = std::fs::remove_file(&output);
                notes.push(format!(
                    "{} + {} failed: {}",
                    encoder.name(),
                    conversion.label(),
                    first_line(&error)
                ));
            }
        }
    }
    None
}

/// Probes every encoder for the vendor (most-preferred first) and returns the
/// first (encoder, conversion) pair with a working graph.
pub fn probe_pipeline(
    ffmpeg: &Path,
    vendor: GpuVendor,
    fps: u32,
    color_filter: Option<&str>,
) -> Option<(HwEncoder, Conversion, Vec<String>)> {
    let mut notes = Vec::new();
    for encoder in encoder_candidates(vendor) {
        if let Some((conversion, mut encoder_notes)) =
            probe_conversion(ffmpeg, *encoder, fps, color_filter)
        {
            notes.append(&mut encoder_notes);
            return Some((*encoder, conversion, notes));
        }
    }
    None
}

fn probe_output_path() -> PathBuf {
    std::env::temp_dir().join(format!("smoz-capture-probe-{}.mkv", std::process::id()))
}

fn run_probe(ffmpeg: &Path, args: &[OsString]) -> Result<(), String> {
    // Insert the duration limit right before the output path (it is an output
    // option; a global placement would be invalid).
    let mut full: Vec<OsString> = args.to_vec();
    let last = full.len().saturating_sub(1);
    full.insert(last, OsString::from("-t"));
    full.insert(last + 1, OsString::from(PROBE_SECONDS));

    let mut command = Command::new(ffmpeg);
    command
        .args(&full)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .map_err(|error| format!("could not launch ffmpeg: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(stderr.trim().to_string())
}

fn first_line(value: &str) -> &str {
    value.lines().next().unwrap_or("unknown error").trim()
}

/// Renders an ffmpeg argument list as a quoted command line for the log.
pub fn display_args(ffmpeg: &Path, args: &[OsString]) -> String {
    let quote = |value: &str| -> String {
        if value.is_empty() || value.contains(' ') || value.contains('"') {
            format!("\"{}\"", value.replace('"', "\\\""))
        } else {
            value.to_string()
        }
    };
    let mut line = format!("\"{}\"", ffmpeg.display());
    for arg in args {
        line.push(' ');
        line.push_str(&quote(&arg.to_string_lossy()));
    }
    line
}

/// Parses ffmpeg's `speed=` and `drop=` progress fields from a stderr line.
pub fn parse_progress(line: &str) -> Option<(f64, u64)> {
    let speed = line
        .split("speed=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.trim_end_matches('x').parse::<f64>().ok());
    let drop = line
        .split("drop=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse::<u64>().ok());
    match (speed, drop) {
        (Some(speed), Some(drop)) => Some((speed, drop)),
        (Some(speed), None) => Some((speed, 0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(args: &[OsString]) -> String {
        args.iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn nvenc_gpu_pipeline_has_no_download_and_no_x264() {
        let args = build_capture_args(
            &CaptureSource::Monitor { index: 0 },
            HwEncoder::Nvenc,
            Conversion::D3d11,
            Framing::Native,
            60,
            Path::new("out.mkv"),
            None,
            None,
        );
        let text = joined(&args);
        assert!(text.contains("-f lavfi -i gfxcapture="));
        assert!(text.contains("monitor_idx=0"));
        assert!(text.contains("scale_d3d11=format=nv12"));
        assert!(!text.contains("hwdownload"));
        assert!(!text.contains("libx264"));
        assert!(text.contains("h264_nvenc"));
        assert!(text.contains("matroska"));
        assert!(text.contains("-nostats"));
        // `-pix_fmt` must never appear: it forces a software auto-scale that
        // cannot accept hardware frames.
        assert!(!text.contains("-pix_fmt"));
    }

    #[test]
    fn window_capture_escapes_the_title_regex() {
        let args = build_capture_args(
            &CaptureSource::Window {
                title: "Naraka: Bladepoint (DX12)".to_string(),
                hwnd: 0,
            },
            HwEncoder::Amf,
            Conversion::D3d11,
            Framing::Native,
            60,
            Path::new("out.mkv"),
            None,
            None,
        );
        let text = joined(&args);
        assert!(text.contains("window_title=^Naraka: Bladepoint \\(DX12\\)$"));
        assert!(text.contains("scale_d3d11"));
    }

    #[test]
    fn qsv_derive_initialises_the_d3d11_device() {
        let args = build_capture_args(
            &CaptureSource::Monitor { index: 1 },
            HwEncoder::Qsv,
            Conversion::QsvDerive,
            Framing::Native,
            60,
            Path::new("out.mkv"),
            None,
            None,
        );
        let text = joined(&args);
        assert!(text.contains("-init_hw_device d3d11va=d3d"));
        assert!(text.contains("hwmap=derive_device=qsv"));
        assert!(text.contains("scale_qsv=format=nv12"));
        assert!(text.contains("monitor_idx=1"));
    }

    #[test]
    fn framing_maps_to_gfxcapture_resize_modes() {
        assert!(capture_input(&CaptureSource::Monitor { index: 0 }, Framing::Stretch, 60)
            .contains("resize_mode=scale"));
        assert!(capture_input(&CaptureSource::Monitor { index: 0 }, Framing::Crop, 60)
            .contains("resize_mode=crop"));
        assert!(
            capture_input(&CaptureSource::Monitor { index: 0 }, Framing::FitLetterbox, 60)
                .contains("resize_mode=scale_aspect")
        );
        assert!(
            !capture_input(&CaptureSource::Monitor { index: 0 }, Framing::Native, 60)
                .contains("resize_mode")
        );
    }

    #[test]
    fn blur_graph_uses_the_hardware_overlay_when_available() {
        let qsv = blur_filter(HwEncoder::Qsv, None).expect("qsv has overlay_qsv");
        assert!(qsv.contains("overlay_qsv"));
        assert!(qsv.contains("[vout]"));
        let nvenc = blur_filter(HwEncoder::Nvenc, None).expect("nvenc has overlay_cuda");
        assert!(nvenc.contains("overlay_cuda"));
        // AMF has no hardware overlay: the caller must fall back to software.
        assert!(blur_filter(HwEncoder::Amf, None).is_none());
    }

    #[test]
    fn color_filter_is_inserted_into_recording_and_blur_graphs() {
        let chain = "eq=brightness=0.050:contrast=1.100";
        let args = build_capture_args(
            &CaptureSource::Monitor { index: 0 },
            HwEncoder::Nvenc,
            Conversion::D3d11,
            Framing::Native,
            60,
            Path::new("out.mkv"),
            None,
            Some(chain),
        );
        let text = joined(&args);
        assert!(text.contains(
            "scale_d3d11=format=nv12,hwdownload,format=bgra,eq=brightness=0.050:contrast=1.100,format=nv12"
        ));
        let software = Conversion::SoftwareConvert.filter(Some(chain));
        assert_eq!(
            software,
            "hwdownload,format=bgra,eq=brightness=0.050:contrast=1.100,format=nv12"
        );
        let blur = blur_filter(HwEncoder::Qsv, Some(chain)).expect("qsv blur");
        assert!(blur.contains(&format!("hwdownload,format=bgra,{chain},split=2")));
    }

    #[test]
    fn hwnd_capture_input_prefers_the_exact_window_handle() {
        let input = capture_input(
            &CaptureSource::Window {
                title: "Naraka: Bladepoint (DX12)".to_string(),
                hwnd: 123456,
            },
            Framing::Native,
            60,
        );
        assert_eq!(input, "gfxcapture=hwnd=123456:max_framerate=60");
    }

    #[test]
    fn parses_ffmpeg_progress_lines() {
        let line = "frame=  120 fps= 60 q=23.0 size=    512kB time=00:00:02.00 bitrate=2097.2kbits/s speed=1.01x drop=3";
        assert_eq!(parse_progress(line), Some((1.01, 3)));
    }

    #[test]
    fn vendor_ids_map_to_vendors() {
        assert_eq!(vendor_from_id(0x10DE), GpuVendor::Nvidia);
        assert_eq!(vendor_from_id(0x8086), GpuVendor::Intel);
        assert_eq!(vendor_from_id(0x1002), GpuVendor::Amd);
        assert_eq!(vendor_from_id(0xFFFF), GpuVendor::Unknown);
    }

    #[test]
    fn hybrid_laptop_prefers_the_display_gpu_then_falls_back() {
        assert_eq!(encoder_candidates(GpuVendor::Intel)[0], HwEncoder::Qsv);
        assert_eq!(encoder_candidates(GpuVendor::Nvidia)[0], HwEncoder::Nvenc);
    }
}
