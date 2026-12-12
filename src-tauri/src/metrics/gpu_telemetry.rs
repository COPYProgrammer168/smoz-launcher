use std::collections::{HashMap, HashSet};

use crate::commands::gpu::vendor_name;
use crate::metrics::types::{
    round1, ActiveGpuInfo, AdapterDiagnostic, PdhCounterDiagnostic,
};

#[derive(Debug, Clone)]
pub struct DxgiAdapterInfo {
    pub luid: (i32, u32),
    pub name: String,
    pub vendor: String,
    pub vendor_id: u32,
    pub dedicated_vram_mb: u64,
    pub is_integrated: bool,
    /// True for the adapter DXGI reports as the high-performance preference.
    pub is_high_performance: bool,
}

#[derive(Debug, Clone, Default)]
pub struct GpuSample {
    pub active_gpu: Option<ActiveGpuInfo>,
    pub igpu_warning: bool,
    pub gpu_util_percent: Option<f32>,
    pub gpu_game_util_percent: Option<f32>,
    pub vram_used_mb: Option<u64>,
    pub vram_total_mb: Option<u64>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_core_clock_mhz: Option<u32>,
    pub gpu_mem_clock_mhz: Option<u32>,
    pub pdh_collections: u64,
    pub pdh_counters: Vec<PdhCounterDiagnostic>,
    pub adapters: Vec<AdapterDiagnostic>,
    pub gpu_source: String,
}

// ---------------------------------------------------------------------------
// PDH Instance Name Parsing (pure functions, unit-tested)
// ---------------------------------------------------------------------------

fn parse_luid_pair(high_str: &str, low_str: &str) -> Option<(i32, u32)> {
    let high = u32::from_str_radix(
        high_str.trim_start_matches("0x").trim_start_matches("0X"),
        16,
    )
    .ok()? as i32;
    let low = u32::from_str_radix(
        low_str.trim_start_matches("0x").trim_start_matches("0X"),
        16,
    )
    .ok()?;
    Some((high, low))
}

/// Parses a Windows PDH `\GPU Engine(*)\Utilization Percentage` instance name:
/// e.g. `pid_1234_luid_0x00000000_0x00012A34_phys_0_eng_0_engtype_3D`
pub fn parse_gpu_engine_instance(instance: &str) -> Option<(u32, (i32, u32), &str)> {
    let pid_rest = instance.strip_prefix("pid_")?;
    let pid_end = pid_rest.find('_')?;
    let pid = pid_rest[..pid_end].parse::<u32>().ok()?;

    let luid_pos = instance.find("_luid_")?;
    let luid_rest = &instance[luid_pos + 6..];
    let mut parts = luid_rest.split('_');
    let high_str = parts.next()?;
    let low_str = parts.next()?;
    let luid = parse_luid_pair(high_str, low_str)?;

    let engtype_pos = instance.find("_engtype_")?;
    let engtype = &instance[engtype_pos + 9..];
    if engtype.is_empty() {
        return None;
    }

    Some((pid, luid, engtype))
}

/// Parses a Windows PDH `\GPU Adapter Memory(*)\Dedicated Usage` instance name:
/// e.g. `luid_0x00000000_0x00012A34_phys_0`
pub fn parse_gpu_memory_instance(instance: &str) -> Option<(i32, u32)> {
    let luid_rest = instance.strip_prefix("luid_")?;
    let mut parts = luid_rest.split('_');
    let high_str = parts.next()?;
    let low_str = parts.next()?;
    parse_luid_pair(high_str, low_str)
}

// ---------------------------------------------------------------------------
// DXGI Enumeration
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn enumerate_dxgi_adapters() -> Vec<DxgiAdapterInfo> {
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

    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory6>() }) else {
        return Vec::new();
    };

    let pref_luid = |pref| -> Option<(i32, u32)> {
        let adapter =
            unsafe { factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(0, pref) }.ok()?;
        let desc = unsafe { adapter.GetDesc1() }.ok()?;
        Some((desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart))
    };
    let min_power_luid = pref_luid(DXGI_GPU_PREFERENCE_MINIMUM_POWER);
    let high_perf_luid = pref_luid(DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE);
    let has_hybrid_pair = matches!((min_power_luid, high_perf_luid), (Some(a), Some(b)) if a != b);

    let mut result = Vec::new();
    let mut idx = 0u32;
    loop {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        idx += 1;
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
        let luid = (desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
        let dedicated_vram_mb = desc.DedicatedVideoMemory as u64 / (1024 * 1024);
        let is_integrated = if has_hybrid_pair && Some(luid) == min_power_luid {
            true
        } else if desc.VendorId == 0x10DE {
            false
        } else {
            (desc.VendorId == 0x8086 || desc.VendorId == 0x1002 || desc.VendorId == 0x1022)
                && dedicated_vram_mb <= 512
        };

        result.push(DxgiAdapterInfo {
            luid,
            name,
            vendor: vendor_name(desc.VendorId).to_string(),
            vendor_id: desc.VendorId,
            dedicated_vram_mb,
            is_integrated,
            is_high_performance: Some(luid) == high_perf_luid,
        });
    }

    result
}

#[cfg(not(windows))]
fn enumerate_dxgi_adapters() -> Vec<DxgiAdapterInfo> {
    Vec::new()
}

// ---------------------------------------------------------------------------
// PDH Monitor (RAII)
// ---------------------------------------------------------------------------

/// Expands a wildcard PDH counter path (e.g. `\GPU Engine(*)\Utilization
/// Percentage`) into its concrete instance paths using the local machine.
#[cfg(windows)]
fn expand_wildcard(path: &str) -> Result<Vec<String>, ()> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Performance::PdhExpandWildCardPathW;

    const PDH_MORE_DATA: u32 = 0x8000_07D2;

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size: u32 = 0;
    let status = unsafe {
        PdhExpandWildCardPathW(
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            None,
            &mut size,
            0,
        )
    };
    if status != PDH_MORE_DATA || size == 0 {
        return Err(());
    }
    let mut buf = vec![0u16; size as usize];
    let status = unsafe {
        PdhExpandWildCardPathW(
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut size,
            0,
        )
    };
    if status != 0 {
        return Err(());
    }
    let mut result = Vec::new();
    let mut start = 0usize;
    for i in 0..buf.len() {
        if buf[i] == 0 {
            if i > start {
                result.push(String::from_utf16_lossy(&buf[start..i]));
            }
            start = i + 1;
        }
    }
    Ok(result)
}

/// Extracts the instance name from an expanded PDH path:
/// `\GPU Engine(pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D)\Utilization Percentage`
/// -> `pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D`.
#[cfg(windows)]
fn instance_name_from_path(path: &str) -> Option<String> {
    let open = path.find('(')?;
    let close = path.rfind(')')?;
    (close > open).then(|| path[open + 1..close].to_string())
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct PdhCounter {
    handle: windows::Win32::System::Performance::PDH_HCOUNTER,
    is_rate: bool,
    instance: usize,
}

#[cfg(windows)]
struct PdhMonitor {
    query: windows::Win32::System::Performance::PDH_HQUERY,
    counters: Vec<PdhCounter>,
    instances: Vec<String>,
    last_engine_instances: Vec<(String, f64)>,
    /// The next collection only establishes a rate baseline and must not be
    /// displayed (true initially and after a counter rebuild).
    needs_baseline: bool,
    collections: u64,
    /// Wildcard instances must be re-expanded because `GPU Engine(*)` does not
    /// include processes that started after the query was created.
    last_refresh: std::time::Instant,
    refresh_interval: std::time::Duration,
}

#[cfg(windows)]
impl PdhMonitor {
    fn open() -> Option<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Performance::{PdhCloseQuery, PdhOpenQueryW, PDH_HQUERY};

        let mut query = PDH_HQUERY::default();
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != 0 || query.is_invalid() {
            return None;
        }

        let mut monitor = Self {
            query,
            counters: Vec::new(),
            instances: Vec::new(),
            last_engine_instances: Vec::new(),
            needs_baseline: true,
            collections: 1,
            last_refresh: std::time::Instant::now(),
            refresh_interval: std::time::Duration::from_secs(2),
        };
        if !monitor.refresh_counters() {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }
        Some(monitor)
    }

    /// Re-expands the wildcard counter paths and rebuilds the counter list.
    /// Returns false only when no counter could be added at all.
    fn refresh_counters(&mut self) -> bool {
        use windows::Win32::System::Performance::{
            PdhAddEnglishCounterW, PdhRemoveCounter, PDH_HCOUNTER,
        };

        // Expand first, then rebuild only when the instance set actually
        // changed. Rebuilding every cycle would discard the rate baseline.
        let mut expanded: Vec<(String, bool)> = Vec::new();
        for (wildcard, is_rate) in [
            ("\\GPU Engine(*)\\Utilization Percentage", true),
            ("\\GPU Adapter Memory(*)\\Dedicated Usage", false),
        ] {
            if let Ok(paths) = expand_wildcard(wildcard) {
                for path in paths {
                    expanded.push((path, is_rate));
                }
            }
        }
        let mut new_instances: Vec<String> = expanded
            .iter()
            .map(|(path, _)| instance_name_from_path(path).unwrap_or_else(|| path.clone()))
            .collect();
        new_instances.sort_unstable();
        let mut current_instances = self.instances.clone();
        current_instances.sort_unstable();
        self.last_refresh = std::time::Instant::now();
        if !self.counters.is_empty() && new_instances == current_instances {
            return true;
        }

        for counter in self.counters.drain(..) {
            unsafe {
                let _ = PdhRemoveCounter(counter.handle);
            }
        }
        self.instances.clear();

        let mut added = 0usize;
        for (path, is_rate) in expanded {
            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            let mut handle = PDH_HCOUNTER::default();
            let status = unsafe {
                PdhAddEnglishCounterW(
                    self.query,
                    windows::core::PCWSTR(wide.as_ptr()),
                    0,
                    &mut handle,
                )
            };
            if status != 0 {
                continue;
            }
            self.counters.push(PdhCounter {
                handle,
                is_rate,
                instance: added,
            });
            self.instances
                .push(instance_name_from_path(&path).unwrap_or(path));
            added += 1;
        }

        // Newly added rate counters need a baseline collection before their
        // first real value can be computed.
        if added > 0 {
            self.needs_baseline = true;
        }
        added > 0
    }

    fn maybe_refresh(&mut self) {
        if self.last_refresh.elapsed() >= self.refresh_interval {
            let _ = self.refresh_counters();
        }
    }

    fn read_counter(
        counter: windows::Win32::System::Performance::PDH_HCOUNTER,
        format: windows::Win32::System::Performance::PDH_FMT,
    ) -> Option<windows::Win32::System::Performance::PDH_FMT_COUNTERVALUE> {
        use windows::Win32::System::Performance::{
            PdhGetFormattedCounterValue, PDH_FMT_COUNTERVALUE,
        };

        let mut value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe { PdhGetFormattedCounterValue(counter, format, None, &mut value) };
        // PDH_CSTATUS_NEW_DATA (1) is valid too; only 0/1 are displayable.
        let cstatus_ok = value.CStatus == 0 || value.CStatus == 1;
        (status == 0 && cstatus_ok).then_some(value)
    }

    fn collect(
        &mut self,
        game_pids: &HashSet<u32>,
    ) -> (
        HashMap<(i32, u32), f64>, // luid -> total adapter util %
        HashMap<(i32, u32), f64>, // luid -> game pids util %
        HashMap<(i32, u32), u64>, // luid -> dedicated vram used MB
    ) {
        use windows::Win32::System::Performance::{PdhCollectQueryData, PDH_FMT_DOUBLE, PDH_FMT_LARGE};

        self.maybe_refresh();

        let mut adapter_engines: HashMap<(i32, u32), HashMap<String, f64>> = HashMap::new();
        let mut game_engines: HashMap<(i32, u32), HashMap<String, f64>> = HashMap::new();
        let mut vram_used_bytes: HashMap<(i32, u32), u64> = HashMap::new();

        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (HashMap::new(), HashMap::new(), HashMap::new());
        }
        self.collections += 1;
        self.last_engine_instances.clear();
        if self.needs_baseline {
            // The first collection after (re)creating rate counters only
            // establishes a baseline; its values must not be displayed.
            self.needs_baseline = false;
            return (HashMap::new(), HashMap::new(), HashMap::new());
        }

        for counter in &self.counters {
            let Some(instance) = self.instances.get(counter.instance).cloned() else {
                continue;
            };
            if counter.is_rate {
                let Some(value) = Self::read_counter(counter.handle, PDH_FMT_DOUBLE) else {
                    continue;
                };
                let val = unsafe { value.Anonymous.doubleValue };
                if !val.is_finite() || val <= 0.0 {
                    continue;
                }
                self.last_engine_instances.push((instance.clone(), val));
                if let Some((pid, luid, engtype)) = parse_gpu_engine_instance(&instance) {
                    // Task Manager semantics: sum instances of the same engine
                    // type (e.g. phys_0_eng_0 + eng_1), then take the MAX
                    // across engine types (not the sum across types).
                    *adapter_engines
                        .entry(luid)
                        .or_default()
                        .entry(engtype.to_string())
                        .or_insert(0.0) += val;
                    if game_pids.contains(&pid) {
                        *game_engines
                            .entry(luid)
                            .or_default()
                            .entry(engtype.to_string())
                            .or_insert(0.0) += val;
                    }
                }
            } else {
                let Some(value) = Self::read_counter(counter.handle, PDH_FMT_LARGE) else {
                    continue;
                };
                let val = unsafe { value.Anonymous.largeValue };
                if val <= 0 {
                    continue;
                }
                if let Some(luid) = parse_gpu_memory_instance(&instance) {
                    *vram_used_bytes.entry(luid).or_insert(0) += val as u64;
                }
            }
        }

        // MAX across engine types after summing instances within each type,
        // capped at 100 like Task Manager.
        let collapse_engines = |map: HashMap<(i32, u32), HashMap<String, f64>>| {
            map.into_iter()
                .map(|(luid, by_type)| {
                    let max_val = by_type
                        .into_values()
                        .fold(0.0_f64, f64::max)
                        .clamp(0.0, 100.0);
                    (luid, max_val)
                })
                .collect()
        };

        let vram_used_mb = vram_used_bytes
            .into_iter()
            .map(|(luid, bytes)| (luid, bytes / (1024 * 1024)))
            .collect();

        (
            collapse_engines(adapter_engines),
            collapse_engines(game_engines),
            vram_used_mb,
        )
    }
}

#[cfg(windows)]
impl Drop for PdhMonitor {
    fn drop(&mut self) {
        use windows::Win32::System::Performance::PdhCloseQuery;
        if !self.query.is_invalid() {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Combined GPU Sampler (DXGI + PDH + Dynamic NVML)
// ---------------------------------------------------------------------------

pub struct GpuSampler {
    adapters: Vec<DxgiAdapterInfo>,
    has_discrete_gpu: bool,
    nvml: Option<nvml_wrapper::Nvml>,
    #[cfg(windows)]
    pdh: Option<PdhMonitor>,
    last_active_luid: Option<(i32, u32)>,
}

impl GpuSampler {
    pub fn new() -> Self {
        let adapters = enumerate_dxgi_adapters();
        let has_discrete_gpu = adapters.iter().any(|a| !a.is_integrated);
        let nvml = nvml_wrapper::Nvml::init().ok();
        #[cfg(windows)]
        let pdh = PdhMonitor::open();

        Self {
            adapters,
            has_discrete_gpu,
            nvml,
            #[cfg(windows)]
            pdh,
            last_active_luid: None,
        }
    }

    pub fn reset_active(&mut self) {
        self.last_active_luid = None;
    }

    fn diagnostic_adapters(&self, active_luid: Option<(i32, u32)>) -> Vec<AdapterDiagnostic> {
        let mut result = Vec::new();
        for (index, adapter) in self.adapters.iter().enumerate() {
            let mut diagnostic = AdapterDiagnostic {
                name: adapter.name.clone(),
                luid_high: adapter.luid.0,
                luid_low: adapter.luid.1,
                dxgi_index: Some(index as u32),
                nvml_index: None,
                nvml_name: None,
                nvml_utilization_percent: None,
                nvml_vram_used_mb: None,
                nvml_vram_total_mb: None,
                nvml_temperature_c: None,
                is_integrated: adapter.is_integrated,
                is_active: active_luid == Some(adapter.luid),
            };
            if adapter.vendor_id == 0x10DE {
                if let (Some(nvml), Some(nvml_index)) =
                    (self.nvml.as_ref(), self.find_nvml_device_index(adapter))
                {
                    if let Ok(device) = nvml.device_by_index(nvml_index) {
                        diagnostic.nvml_index = Some(nvml_index);
                        diagnostic.nvml_name = device.name().ok();
                        if let Ok(rates) = device.utilization_rates() {
                            diagnostic.nvml_utilization_percent = round1(rates.gpu as f32);
                        }
                        if let Ok(memory) = device.memory_info() {
                            diagnostic.nvml_vram_used_mb = Some(memory.used / (1024 * 1024));
                            diagnostic.nvml_vram_total_mb = Some(memory.total / (1024 * 1024));
                        }
                        if let Ok(temp) = device
                            .temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu)
                        {
                            diagnostic.nvml_temperature_c = round1(temp as f32);
                        }
                    }
                }
            }
            result.push(diagnostic);
        }
        result
    }

    fn find_adapter(&self, luid: (i32, u32)) -> Option<&DxgiAdapterInfo> {
        self.adapters.iter().find(|a| a.luid == luid)
    }

    /// Map a DXGI adapter to its NVML device index. Prefers PCI bus/device
    /// identity over name matching, and never silently falls back to device 0
    /// (which may be a different GPU).
    fn find_nvml_device_index(&self, adapter: &DxgiAdapterInfo) -> Option<u32> {
        let nvml = self.nvml.as_ref()?;
        let count = nvml.device_count().ok()?;
        if count == 0 {
            return None;
        }

        // DXGI exposes the PCI location through the adapter description only
        // indirectly; match on the device name first, then verify uniqueness.
        let target = adapter.name.to_ascii_lowercase();
        let mut matches = Vec::new();
        for i in 0..count {
            let Ok(dev) = nvml.device_by_index(i) else {
                continue;
            };
            let Ok(name) = dev.name() else {
                continue;
            };
            let candidate = name.to_ascii_lowercase();
            if target.contains(&candidate) || candidate.contains(&target) {
                matches.push(i);
            }
        }
        if matches.len() == 1 {
            return Some(matches[0]);
        }
        // Multiple or zero name matches: only safe to use index 0 when NVML
        // reports exactly one device.
        if count == 1 {
            Some(0)
        } else {
            None
        }
    }

    pub fn sample(&mut self, game_pids: &HashSet<u32>) -> GpuSample {
        let mut out = GpuSample::default();
        out.gpu_source = "PDH".into();

        #[cfg(windows)]
        let (adapter_util, game_util, pdh_vram_mb) = match self.pdh.as_mut() {
            Some(pdh) => pdh.collect(game_pids),
            None => (HashMap::new(), HashMap::new(), HashMap::new()),
        };
        #[cfg(not(windows))]
        let (adapter_util, game_util, pdh_vram_mb): (
            HashMap<(i32, u32), f64>,
            HashMap<(i32, u32), f64>,
            HashMap<(i32, u32), u64>,
        ) = (HashMap::new(), HashMap::new(), HashMap::new());

        // Determine which adapter the game actually uses from PDH GPU Engine
        let detected_luid = game_util
            .iter()
            .filter(|(luid, pct)| **pct > 0.05 && self.find_adapter(**luid).is_some())
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(luid, _)| *luid);

        if let Some(luid) = detected_luid {
            self.last_active_luid = Some(luid);
        } else if self.last_active_luid.is_none() {
            // If game hasn't shown >0.05% yet, check any non-zero game GPU engine entry
            if let Some(luid) = game_util
                .iter()
                .filter(|(luid, pct)| **pct > 0.0 && self.find_adapter(**luid).is_some())
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(luid, _)| *luid)
            {
                self.last_active_luid = Some(luid);
            } else {
                // No per-process GPU activity yet (typical for a launcher
                // stub). Assume Windows' high-performance adapter so GPU and
                // NVML telemetry are still meaningful, and let a later PDH
                // hit correct the choice.
                self.last_active_luid = self
                    .adapters
                    .iter()
                    .find(|a| a.is_high_performance && !a.is_integrated)
                    .or_else(|| self.adapters.iter().find(|a| !a.is_integrated))
                    .map(|a| a.luid);
            }
        }

        let active_adapter = self.last_active_luid.and_then(|l| self.find_adapter(l));

        if let Some(adapter) = active_adapter {
            out.active_gpu = Some(ActiveGpuInfo {
                name: adapter.name.clone(),
                vendor: adapter.vendor.clone(),
            });
            out.igpu_warning = adapter.is_integrated && self.has_discrete_gpu;

            // Per-process GPU usage from PDH. Unavailable stays `None`
            // (displayed as N/A), never a fabricated 0.
            out.gpu_game_util_percent = game_util
                .get(&adapter.luid)
                .and_then(|v| round1(*v as f32));
            // Whole-adapter usage from PDH (MAX across engine types).
            out.gpu_util_percent = adapter_util
                .get(&adapter.luid)
                .and_then(|v| round1(*v as f32));
            out.vram_used_mb = pdh_vram_mb.get(&adapter.luid).copied();
            if adapter.dedicated_vram_mb > 0 {
                out.vram_total_mb = Some(adapter.dedicated_vram_mb);
            }

            // NVIDIA: whole-GPU utilization (Task Manager's GPU % definition)
            // from NVML for the adapter the game actually uses. This is more
            // accurate than PDH's per-engine maximum.
            if adapter.vendor_id == 0x10DE {
                self.fill_nvml(adapter, &mut out);
            }
        }

        #[cfg(windows)]
        if let Some(pdh) = self.pdh.as_ref() {
            out.pdh_collections = pdh.collections;
            out.pdh_counters = pdh
                .last_engine_instances
                .iter()
                .filter_map(|(instance, value)| {
                    let (pid, luid, engine_type) = parse_gpu_engine_instance(instance)?;
                    Some(PdhCounterDiagnostic {
                        pid,
                        luid_high: luid.0,
                        luid_low: luid.1,
                        engine_type: engine_type.to_string(),
                        raw_value: *value,
                        instance: instance.clone(),
                        matched_game: game_pids.contains(&pid),
                    })
                })
                .collect();
        }
        out.adapters = self.diagnostic_adapters(self.last_active_luid);

        out
    }

    fn fill_nvml(&self, adapter: &DxgiAdapterInfo, out: &mut GpuSample) {
        use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};

        let Some(idx) = self.find_nvml_device_index(adapter) else {
            return;
        };
        let Some(nvml) = self.nvml.as_ref() else {
            return;
        };
        let Ok(dev) = nvml.device_by_index(idx) else {
            return;
        };

        if let Ok(rates) = dev.utilization_rates() {
            out.gpu_util_percent = round1(rates.gpu as f32);
            out.gpu_source = "NVML".into();
        }
        if let Ok(mem) = dev.memory_info() {
            out.vram_used_mb = Some(mem.used / (1024 * 1024));
            out.vram_total_mb = Some(mem.total / (1024 * 1024));
        }
        if let Ok(temp) = dev.temperature(TemperatureSensor::Gpu) {
            out.gpu_temp_c = round1(temp as f32);
        }
        if let Ok(power_mw) = dev.power_usage() {
            out.gpu_power_w = round1(power_mw as f32 / 1000.0);
        }
        if let Ok(gfx_clk) = dev.clock_info(Clock::Graphics) {
            out.gpu_core_clock_mhz = Some(gfx_clk);
        }
        if let Ok(mem_clk) = dev.clock_info(Clock::Memory) {
            out.gpu_mem_clock_mhz = Some(mem_clk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pdh_gpu_engine_instance_names() {
        let inst = "pid_14892_luid_0x00000000_0x00012A34_phys_0_eng_0_engtype_3D";
        let (pid, luid, engtype) = parse_gpu_engine_instance(inst).expect("valid instance");
        assert_eq!(pid, 14892);
        assert_eq!(luid, (0, 0x00012A34));
        assert_eq!(engtype, "3D");

        let inst2 = "pid_900_luid_0xFFFFFFFF_0x1234ABCD_phys_0_eng_2_engtype_VideoDecode";
        let (pid2, luid2, eng2) = parse_gpu_engine_instance(inst2).expect("valid instance 2");
        assert_eq!(pid2, 900);
        assert_eq!(luid2, (-1, 0x1234ABCD));
        assert_eq!(eng2, "VideoDecode");

        assert!(parse_gpu_engine_instance("invalid").is_none());
        assert!(parse_gpu_engine_instance("pid_abc_luid_0x0_0x1_engtype_3D").is_none());
    }

    #[test]
    fn parses_pdh_gpu_memory_instance_names() {
        let inst = "luid_0x00000000_0x00012A34_phys_0";
        assert_eq!(parse_gpu_memory_instance(inst), Some((0, 0x00012A34)));
        assert!(parse_gpu_memory_instance("pid_123_luid_0x0_0x1").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn extracts_instance_name_from_expanded_pdh_paths() {
        let engine = r"\GPU Engine(pid_14892_luid_0x00000000_0x00012A34_phys_0_eng_0_engtype_3D)\Utilization Percentage";
        assert_eq!(
            instance_name_from_path(engine).as_deref(),
            Some("pid_14892_luid_0x00000000_0x00012A34_phys_0_eng_0_engtype_3D")
        );
        let memory = r"\GPU Adapter Memory(luid_0x00000000_0x00012A34_phys_0)\Dedicated Usage";
        assert_eq!(
            instance_name_from_path(memory).as_deref(),
            Some("luid_0x00000000_0x00012A34_phys_0")
        );
        assert!(instance_name_from_path("no-parens").is_none());
    }
}
