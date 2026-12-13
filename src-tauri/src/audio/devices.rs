use cpal::traits::{DeviceTrait, HostTrait};
use serde::Serialize;

use crate::vlog;
#[cfg(windows)]
use std::{ffi::OsString, os::windows::ffi::OsStringExt, slice};
#[cfg(windows)]
use windows::{
    core::GUID,
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{
            eCapture, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE,
            DEVICE_STATE_ACTIVE, DEVICE_STATEMASK_ALL,
        },
        System::{
            Com,
            Com::{StructuredStorage, STGM_READ},
            Variant::VT_LPWSTR,
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceList {
    pub inputs: Vec<AudioDeviceInfo>,
    pub outputs: Vec<AudioDeviceInfo>,
    pub vb_cable_installed: bool,
}

pub fn list_audio_devices() -> Result<AudioDeviceList, String> {
    let host = cpal::default_host();
    let default_input_id = host
        .default_input_device()
        .map(|device| device_id(&device))
        .transpose()?;
    let default_output_id = host
        .default_output_device()
        .map(|device| device_id(&device))
        .transpose()?;

    let mut inputs = host
        .input_devices()
        .map_err(|error| format!("Could not enumerate microphone devices: {error}"))?
        .map(|device| device_info(device, default_input_id.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    #[cfg(windows)]
    merge_inactive_capture_endpoints(&mut inputs);
    let outputs = host
        .output_devices()
        .map_err(|error| format!("Could not enumerate render devices: {error}"))?
        .map(|device| device_info(device, default_output_id.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;

    let cable_input = outputs
        .iter()
        .any(|device| is_cable_endpoint(&device.name, "cable input"));
    let cable_output = inputs
        .iter()
        .any(|device| is_cable_endpoint(&device.name, "cable output"));

    Ok(AudioDeviceList {
        inputs,
        outputs,
        vb_cable_installed: cable_input && cable_output,
    })
}

pub fn resolve_input_device(id: &str) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if id.is_empty() {
        return default_real_input_device(&host);
    }

    let devices = host
        .input_devices()
        .map_err(|error| format!("Could not enumerate microphone devices: {error}"))?;
    for device in devices {
        if device_id(&device)? == id {
            return Ok(device);
        }
    }
    #[cfg(windows)]
    if let Some(endpoint) = find_capture_endpoint(id) {
        if !endpoint.active {
            return Err(format!(
                "{} is not plugged in. Enable it in Windows Sound settings or start the app that provides it, then refresh devices.",
                endpoint.name
            ));
        }
    }
    Err("The selected microphone is no longer available.".to_owned())
}

fn default_real_input_device(host: &cpal::Host) -> Result<cpal::Device, String> {
    let default = host
        .default_input_device()
        .ok_or_else(|| "Windows has no default microphone device.".to_owned())?;
    if !is_cable_capture_device(&default) {
        return Ok(default);
    }
    let default_name = device_name(&default).unwrap_or_else(|| "<unknown>".to_owned());
    let devices = host
        .input_devices()
        .map_err(|error| format!("Could not enumerate microphone devices: {error}"))?;
    for device in devices {
        if is_cable_capture_device(&device) {
            continue;
        }
        let name = device_name(&device).unwrap_or_else(|| "<unknown>".to_owned());
        let id = device_id(&device).unwrap_or_else(|_| "<unknown>".to_owned());
        log_cable_fallback(&default_name, &name, &id);
        return Ok(device);
    }
    Err(format!(
        "Windows default microphone {default_name:?} is VB-Audio CABLE Output and no other microphone is available. Select a real microphone in SMOZ."
    ))
}

fn device_name(device: &cpal::Device) -> Option<String> {
    device
        .description()
        .ok()
        .map(|description| description.name().to_owned())
}

fn is_cable_capture_device(device: &cpal::Device) -> bool {
    device_name(device).is_some_and(|name| is_cable_endpoint(&name, "cable output"))
}

fn log_cable_fallback(default_name: &str, name: &str, id: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let last_ms = LAST_LOG_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last_ms) < 10_000 {
        return;
    }
    LAST_LOG_MS.store(now_ms, Ordering::Relaxed);
    vlog!(
        "resolve_input_device: Windows default microphone {default_name:?} is a VB-Audio CABLE endpoint; using fallback name={name:?} id={id:?}"
    );
}

pub fn resolve_output_device(id: &str) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if !id.is_empty() {
        let devices = host
            .output_devices()
            .map_err(|error| format!("Could not enumerate render devices: {error}"))?;
        for device in devices {
            if device_id(&device)? == id {
                return Ok(device);
            }
        }
        return Err("The selected render device is no longer available.".to_owned());
    }

    let devices = host
        .output_devices()
        .map_err(|error| format!("Could not enumerate render devices: {error}"))?;
    for device in devices {
        let name = device
            .description()
            .map_err(|error| format!("Could not read a render device name: {error}"))?
            .name()
            .to_owned();
        if is_cable_endpoint(&name, "cable input") {
            return Ok(device);
        }
    }
    Err(
        "VB-Audio Virtual Cable was not found. Install it from the official VB-Audio website, then restart SMOZ."
            .to_owned(),
    )
}

pub fn resolve_monitor_output_device(id: &str) -> Result<cpal::Device, String> {
    if !id.is_empty() {
        return resolve_output_device(id);
    }

    cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "Windows has no default headphone/playback device.".to_owned())
}

pub fn device_id(device: &cpal::Device) -> Result<String, String> {
    device
        .id()
        .map(|id| id.to_string())
        .map_err(|error| format!("Could not identify an audio device: {error}"))
}

pub fn is_cable_endpoint(name: &str, endpoint: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains(endpoint) && name.contains("vb-audio")
}

fn device_info(device: cpal::Device, default_id: Option<&str>) -> Result<AudioDeviceInfo, String> {
    let id = device_id(&device)?;
    let name = device
        .description()
        .map_err(|error| format!("Could not read audio device name: {error}"))?
        .name()
        .to_owned();
    Ok(AudioDeviceInfo {
        is_default: default_id == Some(id.as_str()),
        id,
        name,
        active: true,
    })
}

#[cfg(windows)]
struct CaptureEndpoint {
    id: String,
    name: String,
    active: bool,
}

#[cfg(windows)]
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

#[cfg(windows)]
const PKEY_DEVICE_DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 2,
};

#[cfg(windows)]
const PKEY_DEVICE_INTERFACE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 6,
};

#[cfg(windows)]
fn merge_inactive_capture_endpoints(inputs: &mut Vec<AudioDeviceInfo>) {
    for endpoint in enumerate_capture_endpoints() {
        if endpoint.active || inputs.iter().any(|device| device.id == endpoint.id) {
            continue;
        }
        inputs.push(AudioDeviceInfo {
            id: endpoint.id,
            name: endpoint.name,
            is_default: false,
            active: false,
        });
    }
}

#[cfg(windows)]
fn find_capture_endpoint(id: &str) -> Option<CaptureEndpoint> {
    enumerate_capture_endpoints()
        .into_iter()
        .find(|endpoint| endpoint.id == id)
}

#[cfg(windows)]
fn enumerate_capture_endpoints() -> Vec<CaptureEndpoint> {
    unsafe {
        let initialized = Com::CoInitializeEx(None, Com::COINIT_MULTITHREADED).is_ok();
        let endpoints = match capture_endpoints() {
            Ok(endpoints) => endpoints,
            Err(error) => {
                vlog!("capture endpoint enumeration failed: {error}");
                Vec::new()
            }
        };
        if initialized {
            Com::CoUninitialize();
        }
        endpoints
    }
}

#[cfg(windows)]
unsafe fn capture_endpoints() -> windows::core::Result<Vec<CaptureEndpoint>> {
    let enumerator: IMMDeviceEnumerator =
        Com::CoCreateInstance(&MMDeviceEnumerator, None, Com::CLSCTX_ALL)?;
    let collection =
        enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
    let count = collection.GetCount()?;
    let mut endpoints = Vec::with_capacity(count as usize);
    for index in 0..count {
        let device = collection.Item(index)?;
        if let Some(endpoint) = capture_endpoint(&device) {
            endpoints.push(endpoint);
        }
    }
    Ok(endpoints)
}

#[cfg(windows)]
unsafe fn capture_endpoint(device: &IMMDevice) -> Option<CaptureEndpoint> {
    let raw_id = device.GetId().ok()?;
    let id = raw_id.to_string().ok();
    Com::CoTaskMemFree(Some(raw_id.0 as *const core::ffi::c_void));
    let id = id?;
    let name = friendly_name(device).unwrap_or_else(|| "Unknown microphone".to_owned());
    let active = device
        .GetState()
        .map(|state| state.0 & DEVICE_STATE_ACTIVE.0 != 0)
        .unwrap_or(false);
    Some(CaptureEndpoint {
        id: format!("wasapi:{id}"),
        name,
        active,
    })
}

#[cfg(windows)]
unsafe fn friendly_name(device: &IMMDevice) -> Option<String> {
    let store = device.OpenPropertyStore(STGM_READ).ok()?;
    if let Some(name) = property_string(&store, &PKEY_DEVICE_FRIENDLY_NAME)
        .filter(|name| !name.trim().is_empty())
    {
        return Some(name);
    }
    let description = property_string(&store, &PKEY_DEVICE_DEVICE_DESC)
        .filter(|name| !name.trim().is_empty());
    let interface = property_string(&store, &PKEY_DEVICE_INTERFACE_FRIENDLY_NAME)
        .filter(|name| !name.trim().is_empty());
    match (description, interface) {
        (Some(description), Some(interface)) => Some(format!("{description} ({interface})")),
        (Some(description), None) => Some(description),
        (None, Some(interface)) => Some(interface),
        (None, None) => None,
    }
}

#[cfg(windows)]
unsafe fn property_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let mut value = store.GetValue(key).ok()?;
    let variant = &value.Anonymous.Anonymous;
    let result = if variant.vt == VT_LPWSTR {
        let ptr = *(&variant.Anonymous as *const _ as *const *const u16);
        if ptr.is_null() {
            None
        } else {
            const MAX_STRING_LEN: usize = 32768;
            let mut len = 0usize;
            while len < MAX_STRING_LEN && *ptr.add(len) != 0 {
                len += 1;
            }
            if len >= MAX_STRING_LEN {
                None
            } else {
                let wide = slice::from_raw_parts(ptr, len);
                Some(OsString::from_wide(wide).to_string_lossy().into_owned())
            }
        }
    } else {
        None
    };
    let _ = StructuredStorage::PropVariantClear(&mut value);
    result
}
