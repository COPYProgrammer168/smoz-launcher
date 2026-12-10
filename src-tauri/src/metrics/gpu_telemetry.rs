use std::collections::{HashMap, HashSet};

use crate::commands::gpu::vendor_name;
use crate::metrics::types::{round1, ActiveGpuInfo};

#[derive(Debug, Clone)]
pub struct DxgiAdapterInfo {
    pub luid: (i32, u32),
    pub name: String,
    pub vendor: String,
    pub vendor_id: u32,
    pub dedicated_vram_mb: u64,
    pub is_integrated: bool,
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

#[cfg(windows)]
struct PdhMonitor {
    query: windows::Win32::System::Performance::PDH_HQUERY,
    engine_counter: Option<windows::Win32::System::Performance::PDH_HCOUNTER>,
    memory_counter: Option<windows::Win32::System::Performance::PDH_HCOUNTER>,
    primed: bool,
}

#[cfg(windows)]
impl PdhMonitor {
    fn open() -> Option<Self> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Performance::{
            PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhOpenQueryW, PDH_HCOUNTER,
            PDH_HQUERY,
        };

        let mut query = PDH_HQUERY::default();
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != 0 || query.is_invalid() {
            return None;
        }

        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let engine_path = wide("\\GPU Engine(*)\\Utilization Percentage");
        let memory_path = wide("\\GPU Adapter Memory(*)\\Dedicated Usage");

        let mut engine_counter = PDH_HCOUNTER::default();
        let mut memory_counter = PDH_HCOUNTER::default();

        let s1 = unsafe {
            PdhAddEnglishCounterW(query, PCWSTR(engine_path.as_ptr()), 0, &mut engine_counter)
        };
        let s2 = unsafe {
            PdhAddEnglishCounterW(query, PCWSTR(memory_path.as_ptr()), 0, &mut memory_counter)
        };

        if s1 != 0 && s2 != 0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return None;
        }

        // Prime initial rate sample.
        let _ = unsafe { PdhCollectQueryData(query) };

        Some(Self {
            query,
            engine_counter: (s1 == 0).then_some(engine_counter),
            memory_counter: (s2 == 0).then_some(memory_counter),
            primed: true,
        })
    }

    fn read_counter_array(
        counter: windows::Win32::System::Performance::PDH_HCOUNTER,
        format: windows::Win32::System::Performance::PDH_FMT,
    ) -> Vec<windows::Win32::System::Performance::PDH_FMT_COUNTERVALUE_ITEM_W> {
        use windows::Win32::System::Performance::{
            PdhGetFormattedCounterArrayW, PDH_FMT_COUNTERVALUE_ITEM_W,
        };
        const PDH_MORE_DATA: u32 = 0x8000_07D2;

        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let st = unsafe {
            PdhGetFormattedCounterArrayW(counter, format, &mut buf_size, &mut item_count, None)
        };
        if st != PDH_MORE_DATA || buf_size == 0 {
            return Vec::new();
        }
        let cap = (buf_size as usize).div_ceil(std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
        let mut buf = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); cap.max(1)];
        let st2 = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                format,
                &mut buf_size,
                &mut item_count,
                Some(buf.as_mut_ptr()),
            )
        };
        if st2 != 0 {
            return Vec::new();
        }
        buf.truncate(item_count as usize);
        buf
    }

    fn collect(
        &mut self,
        game_pids: &HashSet<u32>,
    ) -> (
        HashMap<(i32, u32), f64>, // luid -> total adapter util %
        HashMap<(i32, u32), f64>, // luid -> game pids util %
        HashMap<(i32, u32), u64>, // luid -> dedicated vram used MB
    ) {
        use windows::Win32::System::Performance::{
            PdhCollectQueryData, PDH_FMT_DOUBLE, PDH_FMT_LARGE,
        };

        let mut adapter_engines: HashMap<(i32, u32), HashMap<String, f64>> = HashMap::new();
        let mut game_engines: HashMap<(i32, u32), HashMap<String, f64>> = HashMap::new();
        let mut vram_used_bytes: HashMap<(i32, u32), u64> = HashMap::new();

        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (HashMap::new(), HashMap::new(), HashMap::new());
        }
        if !self.primed {
            self.primed = true;
            return (HashMap::new(), HashMap::new(), HashMap::new());
        }

        if let Some(counter) = self.engine_counter {
            for item in Self::read_counter_array(counter, PDH_FMT_DOUBLE) {
                if item.FmtValue.CStatus != 0 || item.szName.is_null() {
                    continue;
                }
                let name = unsafe { item.szName.to_string() }.unwrap_or_default();
                let val = unsafe { item.FmtValue.Anonymous.doubleValue };
                if !val.is_finite() || val <= 0.0 {
                    continue;
                }
                if let Some((pid, luid, engtype)) = parse_gpu_engine_instance(&name) {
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
            }
        }

        if let Some(counter) = self.memory_counter {
            for item in Self::read_counter_array(counter, PDH_FMT_LARGE) {
                if item.FmtValue.CStatus != 0 || item.szName.is_null() {
                    continue;
                }
                let name = unsafe { item.szName.to_string() }.unwrap_or_default();
                let val = unsafe { item.FmtValue.Anonymous.largeValue };
                if val <= 0 {
                    continue;
                }
                if let Some(luid) = parse_gpu_memory_instance(&name) {
                    *vram_used_bytes.entry(luid).or_insert(0) += val as u64;
                }
            }
        }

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

    fn find_adapter(&self, luid: (i32, u32)) -> Option<&DxgiAdapterInfo> {
        self.adapters.iter().find(|a| a.luid == luid)
    }

    fn find_nvml_device_index(&self, adapter_name: Option<&str>) -> Option<u32> {
        let nvml = self.nvml.as_ref()?;
        let count = nvml.device_count().ok()?;
        if count == 0 {
            return None;
        }
        if let Some(target) = adapter_name {
            let norm_target = target.to_ascii_lowercase();
            for i in 0..count {
                if let Ok(dev) = nvml.device_by_index(i) {
                    if let Ok(name) = dev.name() {
                        let norm_dev = name.to_ascii_lowercase();
                        if norm_target.contains(&norm_dev) || norm_dev.contains(&norm_target) {
                            return Some(i);
                        }
                    }
                }
            }
        }
        Some(0)
    }

    pub fn sample(&mut self, game_pids: &HashSet<u32>) -> GpuSample {
        let mut out = GpuSample::default();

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
            }
        }

        let active_adapter = self.last_active_luid.and_then(|l| self.find_adapter(l));

        if let Some(adapter) = active_adapter {
            out.active_gpu = Some(ActiveGpuInfo {
                name: adapter.name.clone(),
                vendor: adapter.vendor.clone(),
            });
            out.igpu_warning = adapter.is_integrated && self.has_discrete_gpu;
            #[cfg(windows)]
            let pdh_available = self.pdh.is_some();
            #[cfg(not(windows))]
            let pdh_available = false;

            out.gpu_game_util_percent = game_util
                .get(&adapter.luid)
                .and_then(|v| round1(*v as f32))
                .or(if pdh_available { Some(0.0) } else { None });
            out.gpu_util_percent = adapter_util
                .get(&adapter.luid)
                .and_then(|v| round1(*v as f32))
                .or(if pdh_available { Some(0.0) } else { None });
            out.vram_used_mb = pdh_vram_mb.get(&adapter.luid).copied();
            if adapter.dedicated_vram_mb > 0 {
                out.vram_total_mb = Some(adapter.dedicated_vram_mb);
            }

            if adapter.vendor_id == 0x10DE {
                self.fill_nvml(Some(&adapter.name), &mut out);
            }
        } else {
            // Active GPU not yet observed in PDH; if there is an NVIDIA GPU and PDH
            // is unavailable or idle, report NVIDIA telemetry if available without
            // guessing active_gpu.
            if self.nvml.is_some() {
                let nvidia_adapter = self.adapters.iter().find(|a| a.vendor_id == 0x10DE);
                if let Some(nv) = nvidia_adapter {
                    self.fill_nvml(Some(&nv.name), &mut out);
                }
            }
        }

        out
    }

    fn fill_nvml(&self, adapter_name: Option<&str>, out: &mut GpuSample) {
        use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};

        let Some(idx) = self.find_nvml_device_index(adapter_name) else {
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
}
