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

pub(super) struct Query {
    _library: Library,
    handle: Handle,
    close: QueryOperation,
    collect: QueryOperation,
    get_value: GetValue,
    get_array: GetArray,
    gpu: Handle,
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
            Some(Self {
                _library: library,
                handle,
                close,
                collect,
                get_value,
                get_array,
                gpu: add_counter(w!(r"\GPU Engine(*)\Utilization Percentage")),
                disk_read: add_counter(w!(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec")),
                disk_write: add_counter(w!(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec")),
            })
        }
    }

    pub(super) fn sample(&mut self) -> (Option<f32>, f32, f32) {
        // Rate counters need two collections. Until a second sample is ready,
        // the PDH status checks below treat the readings as unavailable.
        if unsafe { (self.collect)(self.handle) } != 0 {
            return (None, 0.0, 0.0);
        }
        (
            self.gpu_percent(),
            self.rate(self.disk_read),
            self.rate(self.disk_write),
        )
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

    fn gpu_percent(&self) -> Option<f32> {
        if self.gpu.is_null() {
            return None;
        }
        let (mut bytes, mut count) = (0, 0);
        if unsafe {
            (self.get_array)(
                self.gpu,
                FORMAT_DOUBLE,
                &mut bytes,
                &mut count,
                ptr::null_mut(),
            )
        } != MORE_DATA
        {
            return None;
        }
        // PDH stores the instance names after the items in the same aligned buffer.
        let slots = (bytes as usize).div_ceil(size_of::<CounterItem>());
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(slots).ok()?;
        buffer.resize(slots, CounterItem::default());
        if unsafe {
            (self.get_array)(
                self.gpu,
                FORMAT_DOUBLE,
                &mut bytes,
                &mut count,
                buffer.as_mut_ptr(),
            )
        } != 0
        {
            return None;
        }
        let mut values = buffer
            .get(..count as usize)?
            .iter()
            .filter_map(|item| item.value.read())
            .filter(|value| *value >= 0.0);
        let total = values.next()? + values.sum::<f64>();
        Some(total.clamp(0.0, 100.0) as f32)
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { (self.close)(self.handle) };
    }
}
