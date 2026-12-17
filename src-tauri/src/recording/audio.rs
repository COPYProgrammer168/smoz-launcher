//! WASAPI audio capture for recordings.
//!
//! Two capture paths are supported:
//!
//! * [`AudioTarget::Process`] – process loopback (`ActivateAudioInterfaceAsync` with
//!   `AUDIOCLIENT_ACTIVATION_PARAMS` / `VT_BLOB`). Captures every process in the target
//!   process tree, which is what a game needs (game + audio worker processes).
//! * [`AudioTarget::Device`] – classic endpoint loopback of the default render device,
//!   used for full-screen recordings.
//!
//! The device path requests a fixed 48 kHz / stereo / 32-bit IEEE-float stream and
//! relies on `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`. The process-loopback virtual device
//! rejects `WAVEFORMATEXTENSIBLE` and auto-conversion, so it gets an explicit plain
//! `WAVEFORMATEX` (44.1 kHz / stereo / 32-bit IEEE float) in event-driven mode.
//!
//! Samples are written to a WAV file by a dedicated thread. `start` blocks until the
//! stream is actually running (or fails), so the recorder can report `audio: true`
//! truthfully.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Target for audio capture.
#[derive(Clone, Debug)]
pub enum AudioTarget {
    /// Default render device loopback (everything the user hears).
    Device,
    /// Process-tree loopback: only the target game's audio.
    Process(u32),
    /// Default microphone (capture endpoint), for a separate voice track.
    Microphone,
}

/// Extracted wave format fields used by the WAV writer.
#[derive(Clone, Debug)]
pub struct WaveFormat {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub block_align: u16,
    pub cb_size: u16,
    pub format_tag: u16,
}

impl WaveFormat {
    fn capture() -> Self {
        Self {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            block_align: 8,
            cb_size: 22,
            format_tag: WAVE_FORMAT_EXTENSIBLE,
        }
    }

    /// Process-loopback virtual devices reject `WAVEFORMATEXTENSIBLE`; they
    /// expect a plain `WAVEFORMATEX` describing the stream explicitly.
    fn process_loopback() -> Self {
        Self {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 32,
            block_align: 8,
            cb_size: 0,
            format_tag: WAVE_FORMAT_IEEE_FLOAT,
        }
    }

    /// Mirrors a `WAVEFORMATEX` returned by `GetMixFormat` (microphones use
    /// whatever the endpoint reports; forcing a format is not reliable there).
    #[cfg(windows)]
    fn from_mix(format: &WAVEFORMATEX) -> Self {
        Self {
            channels: format.nChannels.max(1),
            sample_rate: format.nSamplesPerSec.max(8_000),
            bits_per_sample: format.wBitsPerSample.max(16),
            block_align: format.nBlockAlign.max(1),
            cb_size: format.cbSize,
            format_tag: format.wFormatTag,
        }
    }

    fn average_bytes_per_second(&self) -> u32 {
        self.sample_rate * u32::from(self.block_align)
    }
}

const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const WAV_RIFF_SIZE_OFFSET: u64 = 4;
const ACTIVATION_TIMEOUT_MS: u32 = 5_000;
const WAV_HEADER_UPDATE_INTERVAL: Duration = Duration::from_millis(250);

#[cfg(windows)]
struct OwnedEvent(HANDLE);

#[cfg(windows)]
impl Drop for OwnedEvent {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Handle to an active audio capture session.
pub struct AudioCapture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    path: PathBuf,
    format: WaveFormat,
}

impl AudioCapture {
    /// Path of the WAV file being written.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Format of the captured samples.
    pub fn format(&self) -> &WaveFormat {
        &self.format
    }
}

/// Start audio capture on a background thread.
///
/// Returns once the WASAPI stream is running. The returned handle must be passed to
/// [`stop`] so the WAV file is finalized.
pub fn start(target: AudioTarget, path: PathBuf) -> Result<AudioCapture, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let thread_path = path.clone();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<WaveFormat, String>>();

    let thread = thread::Builder::new()
        .name("smoz-audio-capture".to_string())
        .spawn(move || capture_thread(target, thread_path, thread_stop, ready_tx))
        .map_err(|error| format!("Could not start the audio capture thread: {error}"))?;

    match ready_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(format)) => Ok(AudioCapture {
            stop,
            thread: Some(thread),
            path,
            format,
        }),
        Ok(Err(error)) => {
            let _ = thread.join();
            Err(error)
        }
        Err(_) => {
            stop.store(true, Ordering::SeqCst);
            let _ = thread.join();
            Err("Audio capture did not start in time.".to_string())
        }
    }
}

/// Request the capture thread to stop and wait for it to finish.
///
/// Returns an error string when the capture thread failed while shutting down.
pub fn stop(capture: &mut AudioCapture) -> Option<String> {
    capture.stop.store(true, Ordering::SeqCst);
    let thread = capture.thread.take()?;
    match thread.join() {
        Ok(()) => None,
        Err(_) => Some("The audio capture thread stopped unexpectedly.".to_string()),
    }
}

// ---------------------------------------------------------------------------
// Capture thread
// ---------------------------------------------------------------------------

fn capture_thread(
    target: AudioTarget,
    path: PathBuf,
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<Result<WaveFormat, String>>,
) {
    if let Err(error) = run_capture(target, &path, &stop, &ready) {
        eprintln!("[recording] audio capture stopped: {error}");
        // If initialization already succeeded this send is a no-op (receiver is gone).
        let _ = ready.send(Err(error));
    }
}

fn run_capture(
    target: AudioTarget,
    path: &Path,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<WaveFormat, String>>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_capture(target, path, stop, ready)
    }
    #[cfg(not(windows))]
    {
        let _ = (target, path, stop, ready);
        Err("Audio capture is only supported on Windows.".to_string())
    }
}

#[cfg(windows)]
fn windows_capture(
    target: AudioTarget,
    path: &Path,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<WaveFormat, String>>,
) -> Result<(), String> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let com_ready = initialized.is_ok();
    let result = (|| {
        // Microphones expose their own mix format and are not loopback streams,
        // so they take a separate (simpler) path.
        if matches!(target, AudioTarget::Microphone) {
            return capture_microphone(path, stop, ready);
        }

        let process_loopback = matches!(target, AudioTarget::Process(_));
        let client = activate_client(target)?;
        let format = if process_loopback {
            WaveFormat::process_loopback()
        } else {
            WaveFormat::capture()
        };

        let extended = wave_format_ex(&format);
        // `WAVEFORMATEXTENSIBLE` is packed; copy the embedded `WAVEFORMATEX`
        // into a local before taking a reference to it.
        let wave_format = if process_loopback {
            WAVEFORMATEX {
                wFormatTag: format.format_tag,
                nChannels: format.channels,
                nSamplesPerSec: format.sample_rate,
                nAvgBytesPerSec: format.average_bytes_per_second(),
                nBlockAlign: format.block_align,
                wBitsPerSample: format.bits_per_sample,
                cbSize: format.cb_size,
            }
        } else {
            extended.Format
        };
        // The process-loopback virtual device does not support
        // `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`; it needs an explicit format and
        // event-driven mode. Device loopback can still autoconvert to 48 kHz.
        let flags = if process_loopback {
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        } else {
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
        };
        let buffer_duration = if process_loopback { 0 } else { 10_000_000 };

        unsafe {
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    buffer_duration,
                    0,
                    &wave_format,
                    None,
                )
                .map_err(|error| format!("Could not initialize the audio stream: {error}"))?;
        }

        let event = if process_loopback {
            Some(OwnedEvent(
                unsafe { CreateEventW(None, false, false, None) }
                    .map_err(|error| format!("Could not create the audio event: {error}"))?,
            ))
        } else {
            None
        };
        if let Some(event) = &event {
            unsafe { client.SetEventHandle(event.0) }
                .map_err(|error| format!("Could not set the audio event handle: {error}"))?;
        }

        let capture: IAudioCaptureClient = unsafe { client.GetService() }
            .map_err(|error| format!("Could not get the audio capture client: {error}"))?;

        let mut writer = WavWriter::create(path, &format)?;
        unsafe { client.Start() }
            .map_err(|error| format!("Could not start the audio stream: {error}"))?;

        ready.send(Ok(format.clone())).ok();

        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
            drain_packets(&capture, &mut writer, &format);
        }

        unsafe { client.Stop() }.ok();
        // Flush anything the engine queued between the last poll and Stop().
        drain_packets(&capture, &mut writer, &format);
        writer.finish()?;
        Ok(())
    })();

    if com_ready {
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(windows)]
fn drain_packets(capture: &IAudioCaptureClient, writer: &mut WavWriter, format: &WaveFormat) {
    loop {
        let next = match unsafe { capture.GetNextPacketSize() } {
            Ok(next) if next > 0 => next,
            _ => break,
        };
        let _ = next;

        let mut data: *mut u8 = std::ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        let read = unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) };
        if read.is_err() {
            break;
        }

        let bytes = frames as usize * usize::from(format.block_align);
        if bytes > 0 {
            let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
            let write_result = if silent || data.is_null() {
                writer.write_silence(bytes)
            } else {
                let samples = unsafe { std::slice::from_raw_parts(data, bytes) };
                writer.write_samples(samples)
            };
            if let Err(error) = write_result {
                eprintln!("[recording] could not write audio: {error}");
            }
        }

        let _ = unsafe { capture.ReleaseBuffer(frames) };
    }
}

#[cfg(windows)]
fn activate_client(target: AudioTarget) -> Result<IAudioClient, String> {
    match target {
        AudioTarget::Process(pid) => activate_process_client(pid),
        AudioTarget::Device | AudioTarget::Microphone => activate_device_client(),
    }
}

/// Captures the default microphone at its native mix format.
#[cfg(windows)]
fn capture_microphone(
    path: &Path,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<WaveFormat, String>>,
) -> Result<(), String> {
    use windows::Win32::Media::Audio::{eCapture, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(
            &MMDeviceEnumerator,
            None::<&windows::core::IUnknown>,
            CLSCTX_ALL,
        )
    }
    .map_err(|error| format!("Could not create the audio device enumerator: {error}"))?;

    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .map_err(|error| format!("No default microphone was found: {error}"))?;
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|error| format!("Could not activate the microphone: {error}"))?;

    let mix = unsafe { client.GetMixFormat() }
        .map_err(|error| format!("Could not read the microphone format: {error}"))?;
    if mix.is_null() {
        return Err("The microphone reported no audio format.".to_string());
    }
    let mix_ref = unsafe { &*mix };
    let format = WaveFormat::from_mix(mix_ref);
    let wave_format = *mix_ref;

    unsafe {
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                0,
                10_000_000,
                0,
                &wave_format,
                None,
            )
            .map_err(|error| format!("Could not initialize the microphone: {error}"))?;
    }
    unsafe { CoTaskMemFree(Some(mix as *const _)) };

    let capture: IAudioCaptureClient = unsafe { client.GetService() }
        .map_err(|error| format!("Could not get the microphone capture client: {error}"))?;

    let mut writer = WavWriter::create(path, &format)?;
    unsafe { client.Start() }
        .map_err(|error| format!("Could not start the microphone: {error}"))?;
    ready.send(Ok(format.clone())).ok();

    while !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(10));
        drain_packets(&capture, &mut writer, &format);
    }

    unsafe { client.Stop() }.ok();
    drain_packets(&capture, &mut writer, &format);
    writer.finish()
}

#[cfg(windows)]
fn activate_device_client() -> Result<IAudioClient, String> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(
            &MMDeviceEnumerator,
            None::<&windows::core::IUnknown>,
            CLSCTX_ALL,
        )
    }
    .map_err(|error| format!("Could not create the audio device enumerator: {error}"))?;

    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|error| format!("Could not open the default audio device: {error}"))?;

    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|error| format!("Could not activate the audio client: {error}"))?;

    Ok(client)
}

#[cfg(windows)]
fn activate_process_client(pid: u32) -> Result<IAudioClient, String> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let prop = process_loopback_activation_variant(params)?;

    let event = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|error| format!("Could not create the audio activation event: {error}"))?;

    let handler: IActivateAudioInterfaceCompletionHandler = ActivationHandler {
        event: event.0 as usize,
    }
    .into();

    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&prop as *const PROPVARIANT),
            &handler,
        )
    }
    .map_err(|error| {
        let _ = unsafe { CloseHandle(event) };
        format!("Could not start process audio capture: {error}")
    })?;

    let wait = unsafe { WaitForSingleObject(event, ACTIVATION_TIMEOUT_MS) };
    let timed_out = wait != WAIT_OBJECT_0;
    let _ = unsafe { CloseHandle(event) };

    if timed_out {
        return Err("Timed out waiting for process audio capture to activate.".to_string());
    }

    let mut result = windows::core::HRESULT(0);
    let mut interface: Option<windows::core::IUnknown> = None;
    unsafe { operation.GetActivateResult(&mut result, &mut interface) }
        .map_err(|error| format!("Could not read the audio activation result: {error}"))?;

    if result.is_err() {
        return Err(format!(
            "Process audio capture activation failed: {}",
            result.message()
        ));
    }

    let unknown =
        interface.ok_or_else(|| "Process audio capture returned no interface.".to_string())?;
    let client: IAudioClient = unknown
        .cast()
        .map_err(|error| format!("Could not open the process audio client: {error}"))?;

    Ok(client)
}

#[cfg(windows)]
fn process_loopback_activation_variant(
    params: AUDIOCLIENT_ACTIVATION_PARAMS,
) -> Result<windows::Win32::System::Com::StructuredStorage::PROPVARIANT, String> {
    use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0_0};
    use windows::Win32::System::Com::{CoTaskMemAlloc, BLOB};
    use windows::Win32::System::Variant::VT_BLOB;

    let blob_data = unsafe { CoTaskMemAlloc(std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>()) }
        .cast::<AUDIOCLIENT_ACTIVATION_PARAMS>();
    if blob_data.is_null() {
        return Err("Could not allocate process audio activation parameters.".to_string());
    }
    unsafe { blob_data.write(params) };

    let mut prop = PROPVARIANT::default();
    // PROPVARIANT::drop clears VT_BLOB with CoTaskMemFree, so its payload must
    // use the matching allocator rather than Rust's allocator.
    prop.Anonymous.Anonymous = std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
        vt: VT_BLOB,
        wReserved1: 0,
        wReserved2: 0,
        wReserved3: 0,
        Anonymous: PROPVARIANT_0_0_0 {
            blob: BLOB {
                cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                pBlobData: blob_data.cast(),
            },
        },
    });

    Ok(prop)
}

// ---------------------------------------------------------------------------
// Activation completion handler
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[windows::core::implement(IActivateAudioInterfaceCompletionHandler)]
struct ActivationHandler {
    /// Raw `HANDLE` as `usize`: COM may invoke the callback from another thread,
    /// so the struct must stay `Send + Sync`.
    event: usize,
}

#[cfg(windows)]
impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationHandler_Impl {
    fn ActivateCompleted(
        &self,
        _operation: windows::core::Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(HANDLE(
                self.event as *mut core::ffi::c_void,
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// WAV writing
// ---------------------------------------------------------------------------

fn wav_fmt_chunk_bytes(format: &WaveFormat) -> u32 {
    match format.format_tag {
        WAVE_FORMAT_EXTENSIBLE => 40,
        WAVE_FORMAT_PCM => 16,
        _ => 18,
    }
}

fn wav_header_bytes(format: &WaveFormat) -> u32 {
    28 + wav_fmt_chunk_bytes(format)
}

fn wav_data_offset(format: &WaveFormat) -> u64 {
    u64::from(wav_header_bytes(format)) - 4
}

struct WavWriter {
    file: File,
    data_bytes: u64,
    header_bytes: u32,
    data_offset: u64,
    last_header_update: Instant,
}

impl WavWriter {
    fn create(path: &Path, format: &WaveFormat) -> Result<Self, String> {
        let mut file = File::create(path)
            .map_err(|error| format!("Could not create the audio file: {error}"))?;
        write_wav_header(&mut file, format, 0)?;
        Ok(Self {
            file,
            data_bytes: 0,
            header_bytes: wav_header_bytes(format),
            data_offset: wav_data_offset(format),
            last_header_update: Instant::now(),
        })
    }

    fn write_samples(&mut self, samples: &[u8]) -> Result<(), String> {
        self.file
            .write_all(samples)
            .map_err(|error| format!("Could not write audio samples: {error}"))?;
        self.data_bytes = self.data_bytes.saturating_add(samples.len() as u64);
        if self.last_header_update.elapsed() >= WAV_HEADER_UPDATE_INTERVAL {
            self.update_header()?;
            self.last_header_update = Instant::now();
        }
        Ok(())
    }

    fn write_silence(&mut self, bytes: usize) -> Result<(), String> {
        const ZEROES: [u8; 4096] = [0; 4096];
        let mut remaining = bytes;
        while remaining > 0 {
            let chunk = remaining.min(ZEROES.len());
            self.write_samples(&ZEROES[..chunk])?;
            remaining -= chunk;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), String> {
        self.update_header()
    }

    fn update_header(&mut self) -> Result<(), String> {
        let data_size = self.data_bytes.min(u32::MAX as u64) as u32;
        let riff_size = self
            .header_bytes
            .saturating_sub(8)
            .saturating_add(data_size);

        self.file
            .seek(SeekFrom::Start(WAV_RIFF_SIZE_OFFSET))
            .and_then(|_| self.file.write_all(&riff_size.to_le_bytes()))
            .and_then(|_| self.file.seek(SeekFrom::Start(self.data_offset)))
            .and_then(|_| self.file.write_all(&data_size.to_le_bytes()))
            .and_then(|_| self.file.seek(SeekFrom::End(0)).map(|_| ()))
            .and_then(|_| self.file.flush())
            .map_err(|error| format!("Could not update the audio file header: {error}"))
    }
}

fn write_wav_header(file: &mut File, format: &WaveFormat, data_size: u32) -> Result<(), String> {
    let fmt_bytes = wav_fmt_chunk_bytes(format);
    let header_bytes = wav_header_bytes(format);
    let mut header = Vec::with_capacity(header_bytes as usize);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(header_bytes - 8 + data_size).to_le_bytes());
    header.extend_from_slice(b"WAVE");
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&fmt_bytes.to_le_bytes());
    header.extend_from_slice(&format.format_tag.to_le_bytes());
    header.extend_from_slice(&format.channels.to_le_bytes());
    header.extend_from_slice(&format.sample_rate.to_le_bytes());
    header.extend_from_slice(&format.average_bytes_per_second().to_le_bytes());
    header.extend_from_slice(&format.block_align.to_le_bytes());
    header.extend_from_slice(&format.bits_per_sample.to_le_bytes());
    if format.format_tag != WAVE_FORMAT_PCM {
        header.extend_from_slice(&format.cb_size.to_le_bytes());
    }
    if format.format_tag == WAVE_FORMAT_EXTENSIBLE {
        header.extend_from_slice(&format.bits_per_sample.to_le_bytes()); // wValidBitsPerSample
        header.extend_from_slice(&0x0000_0003u32.to_le_bytes()); // SPEAKER_FRONT_LEFT | RIGHT
        header.extend_from_slice(&FLOAT_SUBFORMAT_BYTES);
    }
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_size.to_le_bytes());

    file.write_all(&header)
        .map_err(|error| format!("Could not write the audio header: {error}"))
}

/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` as stored on disk (little-endian GUID).
const FLOAT_SUBFORMAT_BYTES: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

#[cfg(windows)]
fn wave_format_ex(format: &WaveFormat) -> WAVEFORMATEXTENSIBLE {
    let mut extended = WAVEFORMATEXTENSIBLE::default();
    extended.Format.wFormatTag = format.format_tag;
    extended.Format.nChannels = format.channels;
    extended.Format.nSamplesPerSec = format.sample_rate;
    extended.Format.nAvgBytesPerSec = format.average_bytes_per_second();
    extended.Format.nBlockAlign = format.block_align;
    extended.Format.wBitsPerSample = format.bits_per_sample;
    extended.Format.cbSize = format.cb_size;
    extended.Samples.wValidBitsPerSample = format.bits_per_sample;
    extended.dwChannelMask = 0x0000_0003;
    extended.SubFormat = windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    extended
}

#[cfg(windows)]
use windows::core::Interface;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows::Win32::Media::Audio::{
    eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
#[cfg(windows)]
use windows::Win32::System::Com::CoTaskMemFree;
#[cfg(windows)]
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT_0_0_0;
#[cfg(windows)]
use windows::Win32::System::Threading::CreateEventW;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn process_loopback_activation_variant_owns_its_blob_with_com_allocator() {
        let params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: 1,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };

        drop(process_loopback_activation_variant(params).unwrap());
    }

    #[test]
    fn writes_extensible_header_with_patch_offsets() {
        let dir = std::env::temp_dir().join("smoz-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("header.wav");
        let format = WaveFormat::capture();

        {
            let mut writer = WavWriter::create(&path, &format).unwrap();
            writer.write_samples(&[0u8; 32]).unwrap();
            writer.finish().unwrap();
        }

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 40);
        assert_eq!(
            u16::from_le_bytes(bytes[20..22].try_into().unwrap()),
            WAVE_FORMAT_EXTENSIBLE
        );
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            48_000
        );
        assert_eq!(
            u32::from_le_bytes(bytes[28..32].try_into().unwrap()),
            384_000
        );
        assert_eq!(u16::from_le_bytes(bytes[32..34].try_into().unwrap()), 8);
        assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), 32);
        assert_eq!(&bytes[60..64], b"data");
        assert_eq!(u32::from_le_bytes(bytes[64..68].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 60 + 32);
        assert_eq!(bytes.len(), 68 + 32);
    }

    #[test]
    fn writes_process_loopback_waveformatex_header() {
        let dir = std::env::temp_dir().join("smoz-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("process-header.wav");
        let format = WaveFormat::process_loopback();

        {
            let mut writer = WavWriter::create(&path, &format).unwrap();
            writer.write_samples(&[0u8; 32]).unwrap();
            writer.finish().unwrap();
        }

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 38 + 32);
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 18);
        assert_eq!(
            u16::from_le_bytes(bytes[20..22].try_into().unwrap()),
            WAVE_FORMAT_IEEE_FLOAT
        );
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            44_100
        );
        assert_eq!(
            u32::from_le_bytes(bytes[28..32].try_into().unwrap()),
            352_800
        );
        assert_eq!(u16::from_le_bytes(bytes[32..34].try_into().unwrap()), 8);
        assert_eq!(u16::from_le_bytes(bytes[34..36].try_into().unwrap()), 32);
        assert_eq!(u16::from_le_bytes(bytes[36..38].try_into().unwrap()), 0);
        assert_eq!(&bytes[38..42], b"data");
        assert_eq!(u32::from_le_bytes(bytes[42..46].try_into().unwrap()), 32);
        assert_eq!(bytes.len(), 46 + 32);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn updates_wav_header_while_capture_is_running() {
        let dir = std::env::temp_dir().join("smoz-audio-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("live-header.wav");
        let format = WaveFormat::capture();
        let mut writer = WavWriter::create(&path, &format).unwrap();
        writer.last_header_update =
            Instant::now() - WAV_HEADER_UPDATE_INTERVAL - Duration::from_millis(1);

        writer.write_samples(&[0u8; 32]).unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 60 + 32);
        assert_eq!(u32::from_le_bytes(bytes[64..68].try_into().unwrap()), 32);
        drop(writer);
        std::fs::remove_file(path).unwrap();
    }
}
