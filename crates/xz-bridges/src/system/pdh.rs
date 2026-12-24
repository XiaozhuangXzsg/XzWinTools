use std::{ffi::c_void, mem::size_of, ptr};
use windows::{
    core::{s, w, PCSTR, PCWSTR},
    Win32::Foundation::{FreeLibrary, FARPROC, HMODULE},
};

// LibraryLoader and Performance are outside the workspace's enabled windows features.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
    fn LoadLibraryW(path: PCWSTR) -> HMODULE;
    fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
}

type Handle = *mut c_void;
type OpenQuery = unsafe extern "system" fn(PCWSTR, usize, *mut Handle) -> u32;
type AddCounter = unsafe extern "system" fn(Handle, PCWSTR, usize, *mut Handle) -> u32;
type QueryOperation = unsafe extern "system" fn(Handle) -> u32;
type GetValue = unsafe extern "system" fn(Handle, u32, *mut u32, *mut CounterValue) -> u32;
type GetArray = unsafe extern "system" fn(Handle, u32, *mut u32, *mut u32, *mut CounterItem) -> u32;

// The requested PDH format selects doubleValue from the native value union.
const FORMAT_DOUBLE: u32 = 0x0200;
const FORMAT_NOCAP100: u32 = 0x8000;
const MORE_DATA: u32 = 0x8000_07d2;
const VALID_DATA: u32 = 0;
const NEW_DATA: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CounterValue {
    status: u32,
    value: f64,
}

impl CounterValue {
    fn read(self) -> Option<f64> {
        (matches!(self.status, VALID_DATA | NEW_DATA) && self.value.is_finite())
            .then_some(self.value)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CounterItem {
    name: *mut u16,
    value: CounterValue,
}

struct Library(HMODULE);

impl Library {
    fn load() -> Option<Self> {
        let mut path = vec![0; 260];
        // Use the system directory explicitly so the DLL search cannot pick a local copy.
        let length = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if length == 0 || length >= path.len() {
            return None;
        }
        path.truncate(length);
        path.extend("\\pdh.dll".encode_utf16().chain([0]));
        let module = unsafe { LoadLibraryW(PCWSTR(path.as_ptr())) };
        (!module.is_invalid()).then(|| Self(module))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

pub(super) struct PdhSample {
    pub gpu_percent: Option<f32>,
    /// 按显卡 LUID (high, low) 映射的真实整机 Dedicated VRAM 占用字节数
    pub gpu_vram_by_luid: std::collections::HashMap<(u32, u32), f64>,
    pub disk_read_bps: f32,
    pub disk_write_bps: f32,
    /// `\Processor Information(_Total)\% Processor Performance`（100% = 基频，>100% = 睿频）
    pub cpu_perf_percent: Option<f32>,
}

pub(super) struct Query {
    _library: Library,
    handle: Handle,
    close: QueryOperation,
    collect: QueryOperation,
    get_value: GetValue,
    get_array: GetArray,
    gpu: Handle,
    gpu_vram: Handle,
    cpu_perf: Handle,
    disk_read: Handle,
    disk_write: Handle,
}

impl Query {
    pub(super) fn open() -> Option<Self> {
        let library = Library::load()?;
        // SAFETY: Each export is paired with its exact PDH signature. The library
        // stays loaded until after the query and its counters are closed.
        unsafe {
            macro_rules! symbol {
                ($name:literal, $signature:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(
                        GetProcAddress(library.0, s!($name))?,
                    )
                };
            }
            let open = symbol!("PdhOpenQueryW", OpenQuery);
            let add = symbol!("PdhAddEnglishCounterW", AddCounter);
            let close = symbol!("PdhCloseQuery", QueryOperation);
            let collect = symbol!("PdhCollectQueryData", QueryOperation);
            let get_value = symbol!("PdhGetFormattedCounterValue", GetValue);
            let get_array = symbol!("PdhGetFormattedCounterArrayW", GetArray);

            let mut handle = ptr::null_mut();
            if open(PCWSTR::null(), 0, &mut handle) != 0 {
                return None;
            }
            let add_counter = |path| {
                let mut counter = ptr::null_mut();
                if add(handle, path, 0, &mut counter) != 0 {
                    return ptr::null_mut();
                }
                counter
            };
            let query = Self {
                _library: library,
                handle,
                close,
                collect,
                get_value,
                get_array,
                gpu: add_counter(w!(r"\GPU Engine(*)\Utilization Percentage")),
                gpu_vram: add_counter(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
                cpu_perf: add_counter(w!(
                    r"\Processor Information(_Total)\% Processor Performance"
                )),
                disk_read: add_counter(w!(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec")),
                disk_write: add_counter(w!(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec")),
            };
            // 打开时立即收集一次基线，避免首次展开系统监控出现 1~4 秒空白盲区
            let _ = (query.collect)(query.handle);
            Some(query)
        }
    }

    pub(super) fn sample(&mut self) -> PdhSample {
        if unsafe { (self.collect)(self.handle) } != 0 {
            return PdhSample {
                gpu_percent: None,
                gpu_vram_by_luid: std::collections::HashMap::new(),
                disk_read_bps: 0.0,
                disk_write_bps: 0.0,
                cpu_perf_percent: None,
            };
        }
        PdhSample {
            gpu_percent: self.gpu_percent(),
            gpu_vram_by_luid: self.gpu_vram_by_luid(),
            disk_read_bps: self.rate(self.disk_read),
            disk_write_bps: self.rate(self.disk_write),
            cpu_perf_percent: self.optional_percent(self.cpu_perf),
        }
    }

    fn optional_percent(&self, counter: Handle) -> Option<f32> {
        let mut value = CounterValue::default();
        if counter.is_null()
            || unsafe {
                (self.get_value)(
                    counter,
                    FORMAT_DOUBLE | FORMAT_NOCAP100,
                    ptr::null_mut(),
                    &mut value,
                )
            } != 0
        {
            return None;
        }
        let v = value.read()?;
        (v > 1.0 && v < 400.0).then_some(v as f32)
    }

    fn rate(&self, counter: Handle) -> f32 {
        let mut value = CounterValue::default();
        if counter.is_null()
            || unsafe {
                (self.get_value)(
                    counter,
                    FORMAT_DOUBLE | FORMAT_NOCAP100,
                    ptr::null_mut(),
                    &mut value,
                )
            } != 0
        {
            return 0.0;
        }
        value
            .read()
            .unwrap_or_default()
            .clamp(0.0, f64::from(f32::MAX)) as f32
    }

    fn read_array(&self, counter: Handle, format: u32) -> Option<Vec<(String, f64)>> {
        if counter.is_null() {
            return None;
        }
        // 新进程启停可能造成两次调用间缓冲不足（MORE_DATA），自动扩容重试最多 3 次防偶发闪烁 `--`
        for _ in 0..3 {
            let (mut bytes, mut count) = (0u32, 0u32);
            let status = unsafe {
                (self.get_array)(counter, format, &mut bytes, &mut count, ptr::null_mut())
            };
            if status != MORE_DATA || bytes == 0 {
                return None;
            }
            let slots = (bytes as usize).div_ceil(size_of::<CounterItem>()) + 8;
            let mut buffer = Vec::new();
            buffer.try_reserve_exact(slots).ok()?;
            buffer.resize(slots, CounterItem::default());
            let mut cap_bytes = (slots * size_of::<CounterItem>()) as u32;
            let status2 = unsafe {
                (self.get_array)(
                    counter,
                    format,
                    &mut cap_bytes,
                    &mut count,
                    buffer.as_mut_ptr(),
                )
            };
            if status2 == MORE_DATA {
                continue;
            }
            if status2 != 0 {
                return None;
            }
            let items = buffer.get(..count as usize)?;
            let out = items
                .iter()
                .filter_map(|item| {
                    let value = item.value.read().filter(|v| *v >= 0.0)?;
                    let name = read_wide_name(item.name);
                    Some((name, value))
                })
                .collect();
            return Some(out);
        }
        None
    }

    fn gpu_percent(&self) -> Option<f32> {
        let samples = self.read_array(self.gpu, FORMAT_DOUBLE)?;
        aggregate_gpu_engine_samples(samples)
    }

    fn gpu_vram_by_luid(&self) -> std::collections::HashMap<(u32, u32), f64> {
        let Some(samples) = self.read_array(self.gpu_vram, FORMAT_DOUBLE | FORMAT_NOCAP100) else {
            return std::collections::HashMap::new();
        };
        aggregate_gpu_vram_samples(samples)
    }
}

pub(super) fn parse_luid_pair(name: &str) -> Option<(u32, u32)> {
    let lower = name.to_ascii_lowercase();
    let idx = lower.find("luid_0x")?;
    let rest = &lower[idx + 7..];
    let mut parts = rest.split('_');
    let hi_str = parts.next()?;
    let lo_raw = parts.next()?;
    let lo_str = lo_raw.strip_prefix("0x")?;
    let hi = u32::from_str_radix(hi_str, 16).ok()?;
    let lo = u32::from_str_radix(lo_str, 16).ok()?;
    Some((hi, lo))
}

fn aggregate_gpu_vram_samples(
    samples: impl IntoIterator<Item = (String, f64)>,
) -> std::collections::HashMap<(u32, u32), f64> {
    let mut by_luid = std::collections::HashMap::new();
    for (name, bytes) in samples {
        if let Some(luid) = parse_luid_pair(&name) {
            let entry = by_luid.entry(luid).or_insert(0.0_f64);
            if bytes > *entry {
                *entry = bytes;
            }
        }
    }
    by_luid
}

fn read_wide_name(ptr: *mut u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while len < 256 && *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

/// Groups PDH `\GPU Engine(*)\Utilization Percentage` instance names by physical engine bucket
/// (`luid_..._phys_..._eng_..._engtype_...`, stripping the leading `pid_<N>_` prefix) and returns
/// the peak engine utilization (matching Windows Task Manager semantics rather than summing
/// 3D + VideoDecode + Copy into a false 100%).
fn aggregate_gpu_engine_samples(samples: impl IntoIterator<Item = (String, f64)>) -> Option<f32> {
    use std::collections::HashMap;
    let mut buckets: HashMap<String, f64> = HashMap::new();
    let mut any = false;
    for (name, val) in samples {
        any = true;
        let bucket = match name.find("luid_") {
            Some(idx) => name[idx..].to_ascii_lowercase(),
            None => name.to_ascii_lowercase(),
        };
        *buckets.entry(bucket).or_insert(0.0) += val;
    }
    if !any {
        return None;
    }
    let peak = buckets
        .values()
        .copied()
        .fold(0.0_f64, f64::max)
        .clamp(0.0, 100.0);
    Some(peak as f32)
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { (self.close)(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::{aggregate_gpu_engine_samples, aggregate_gpu_vram_samples, parse_luid_pair};

    #[test]
    fn gpu_engine_aggregation_sums_per_engine_and_takes_peak_bucket() {
        let samples = vec![
            (
                "pid_100_luid_0x0_0xd90f_phys_0_eng_0_engtype_3D".into(),
                22.0,
            ),
            (
                "pid_200_luid_0x0_0xd90f_phys_0_eng_0_engtype_3D".into(),
                14.5,
            ),
            (
                "pid_200_luid_0x0_0xd90f_phys_0_eng_1_engtype_VideoDecode".into(),
                41.0,
            ),
            (
                "pid_300_luid_0x0_0xd90f_phys_0_eng_2_engtype_Copy".into(),
                8.0,
            ),
        ];
        // Peak across engines is VideoDecode (41.0%), NOT 22 + 14.5 + 41 + 8 = 85.5%.
        let pct = aggregate_gpu_engine_samples(samples).unwrap();
        assert!((pct - 41.0).abs() < 0.01, "got {pct}");
    }

    #[test]
    fn gpu_vram_aggregation_parses_luid_and_keeps_system_dedicated_bytes() {
        assert_eq!(
            parse_luid_pair("luid_0x00000000_0x0000D90F_phys_0"),
            Some((0, 0xD90F))
        );
        let map = aggregate_gpu_vram_samples(vec![
            (
                "luid_0x00000000_0x0000D90F_phys_0".into(),
                5.4 * 1024.0 * 1024.0 * 1024.0,
            ),
            (
                "luid_0x00000000_0x00001234_phys_0".into(),
                0.2 * 1024.0 * 1024.0 * 1024.0,
            ),
        ]);
        assert_eq!(map.len(), 2);
        assert!(map[&(0, 0xD90F)] > 5.0 * 1024.0 * 1024.0 * 1024.0);
    }
}
