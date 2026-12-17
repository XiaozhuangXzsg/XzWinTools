//! Save and restore the Windows shell's active quiet-hours profile.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DndStatus {
    Inactive,
    ActiveManaged,
    Unsupported,
}

pub fn query_system_dnd_profile() -> Option<u32> {
    #[cfg(windows)]
    {
        native::api()?.query()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn set_managed_dnd(enable: bool) -> DndStatus {
    #[cfg(windows)]
    {
        native::set_managed(enable)
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
        DndStatus::Unsupported
    }
}

pub fn restore_dnd_if_managed() {
    let _ = set_managed_dnd(false);
}

pub fn current_dnd_status() -> DndStatus {
    #[cfg(windows)]
    {
        native::current_status()
    }
    #[cfg(not(windows))]
    {
        DndStatus::Unsupported
    }
}

#[cfg(any(windows, test))]
mod restore {
    use super::DndStatus;
    use std::{fs, io, path::Path};

    pub(super) const DND_PROFILE: u32 = 2;

    fn encode(previous: u32) -> String {
        format!("managed = true\nprevious_profile = {previous}\n")
    }

    fn parse(record: &str) -> Option<u32> {
        let mut managed = false;
        let mut previous = None;
        for line in record
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            let (key, value) = line.split_once('=')?;
            match (key.trim(), value.trim()) {
                ("managed", "true") if !managed => managed = true,
                ("previous_profile", value) if previous.is_none() => {
                    let profile = value.parse::<u32>().ok()?;
                    if profile > DND_PROFILE {
                        return None;
                    }
                    previous = Some(profile);
                }
                _ => return None,
            }
        }
        if managed {
            previous
        } else {
            None
        }
    }

    fn read(path: &Path) -> io::Result<Option<u32>> {
        match fs::read_to_string(path) {
            Ok(record) => parse(&record).map(Some).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid DND restore record")
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn save(path: &Path, previous: u32) -> io::Result<()> {
        let _lock = xz_core::lock_store_file(path).map_err(io::Error::other)?;
        xz_core::atomic_write_bytes(path, encode(previous).as_bytes()).map_err(io::Error::other)
    }

    pub(super) fn set(
        path: &Path,
        enable: bool,
        query: impl FnOnce() -> Option<u32>,
        publish: impl FnOnce(u32) -> bool,
    ) -> DndStatus {
        let Ok(previous) = read(path) else {
            return DndStatus::Unsupported;
        };
        if enable {
            let active = query();
            if previous.is_none() && save(path, active.unwrap_or(0)).is_err() {
                return DndStatus::Unsupported;
            }
            if (previous.is_some() && active == Some(DND_PROFILE)) || publish(DND_PROFILE) {
                return DndStatus::ActiveManaged;
            }
            return DndStatus::Unsupported;
        }
        if let Some(previous) = previous {
            if !publish(previous) || fs::remove_file(path).is_err() {
                return DndStatus::Unsupported;
            }
        }
        DndStatus::Inactive
    }

    pub(super) fn status(path: &Path, profile: Option<u32>) -> DndStatus {
        match (read(path), profile) {
            (Ok(Some(_)), Some(DND_PROFILE)) => DndStatus::ActiveManaged,
            (Ok(_), Some(_)) => DndStatus::Inactive,
            _ => DndStatus::Unsupported,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{
            cell::Cell,
            env,
            path::PathBuf,
            sync::atomic::{AtomicU32, Ordering},
        };

        struct TestDir(PathBuf);

        impl TestDir {
            fn new() -> Self {
                static NEXT_ID: AtomicU32 = AtomicU32::new(0);
                let path = env::temp_dir().join(format!(
                    "xz-dnd-{}-{}",
                    std::process::id(),
                    NEXT_ID.fetch_add(1, Ordering::Relaxed)
                ));
                fs::create_dir(&path).unwrap();
                Self(path)
            }
        }

        impl Drop for TestDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        #[test]
        fn restore_record_round_trips_and_accepts_spacing() {
            for previous in 0..=2 {
                assert_eq!(parse(&encode(previous)), Some(previous));
            }
            assert_eq!(parse("previous_profile=1\r\nmanaged=true\r\n"), Some(1));
        }

        #[test]
        fn invalid_records_never_provide_a_restore_value() {
            for record in [
                "",
                "managed=true",
                "previous_profile=0",
                "managed=false\nprevious_profile=0",
                "managed=true\nprevious_profile=-1",
                "managed=true\nprevious_profile=3",
                "managed=true\nprevious_profile=0\nprevious_profile=1",
            ] {
                assert_eq!(parse(record), None, "{record}");
            }
        }

        #[test]
        fn persisted_profile_is_saved_before_publish_and_enable_is_idempotent() {
            let dir = TestDir::new();
            let path = dir.0.join("dnd_restore.toml");
            let profile = Cell::new(1);
            assert_eq!(status(&path, Some(2)), DndStatus::Inactive);
            assert_eq!(
                set(
                    &path,
                    true,
                    || Some(profile.get()),
                    |new| {
                        assert_eq!(read(&path).unwrap(), Some(1));
                        profile.set(new);
                        true
                    }
                ),
                DndStatus::ActiveManaged
            );
            assert_eq!(status(&path, Some(profile.get())), DndStatus::ActiveManaged);
            assert_eq!(status(&path, None), DndStatus::Unsupported);
            assert_eq!(
                set(
                    &path,
                    true,
                    || Some(2),
                    |_| panic!("second enable should not publish")
                ),
                DndStatus::ActiveManaged
            );
            assert_eq!(
                set(
                    &path,
                    false,
                    || None,
                    |previous| {
                        profile.set(previous);
                        true
                    }
                ),
                DndStatus::Inactive
            );
            assert_eq!(profile.get(), 1);
            assert!(!path.exists());
            assert_eq!(
                set(&path, false, || None, |_| panic!("no record to restore")),
                DndStatus::Inactive
            );
        }

        #[test]
        fn failed_publish_or_restore_preserves_the_record_for_retry() {
            let dir = TestDir::new();
            let path = dir.0.join("dnd_restore.toml");
            assert_eq!(set(&path, true, || None, |_| false), DndStatus::Unsupported);
            assert_eq!(read(&path).unwrap(), Some(0));
            assert_eq!(
                set(&path, false, || None, |_| false),
                DndStatus::Unsupported
            );
            assert_eq!(read(&path).unwrap(), Some(0));
            assert_eq!(
                set(&path, false, || None, |previous| previous == 0),
                DndStatus::Inactive
            );
        }

        #[test]
        fn corrupt_record_prevents_publishing() {
            let dir = TestDir::new();
            let path = dir.0.join("dnd_restore.toml");
            fs::write(&path, "managed=true\n").unwrap();
            for enable in [true, false] {
                assert_eq!(
                    set(
                        &path,
                        enable,
                        || None,
                        |_| panic!("cannot recover previous profile")
                    ),
                    DndStatus::Unsupported
                );
            }
            assert_eq!(status(&path, Some(2)), DndStatus::Unsupported);
        }
    }
}

#[cfg(windows)]
mod native {
    use super::{restore, DndStatus};
    use std::{
        ffi::c_void,
        mem,
        path::PathBuf,
        ptr,
        sync::{Mutex, OnceLock},
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct StateName([u32; 2]);

    const QUIET_HOURS: StateName = StateName([0xA3BF1C75, 0x0D83063E]);

    type Callback = unsafe extern "system" fn(
        StateName,
        u32,
        *const c_void,
        *mut c_void,
        *const c_void,
        u32,
    ) -> i32;
    type Query =
        unsafe extern "system" fn(*mut u32, StateName, Callback, *mut c_void, *const c_void) -> i32;
    type Publish = unsafe extern "system" fn(
        StateName,
        *const c_void,
        *const c_void,
        u32,
        *const c_void,
    ) -> i32;
    type Proc = unsafe extern "system" fn() -> isize;

    use windows::{
        core::{PCSTR, PCWSTR},
        Win32::Foundation::{FARPROC, HMODULE},
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: PCWSTR) -> HMODULE;
        fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
    }

    pub(super) struct Api {
        query: Query,
        publish: Publish,
    }

    pub(super) fn api() -> Option<&'static Api> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let ntdll: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
            let module = GetModuleHandleW(PCWSTR(ntdll.as_ptr()));
            if module.is_invalid() {
                return None;
            }
            let query = GetProcAddress(module, PCSTR(c"RtlQueryWnfStateData".as_ptr().cast()))?;
            let publish = GetProcAddress(module, PCSTR(c"RtlPublishWnfStateData".as_ptr().cast()))?;
            Some(Api {
                query: mem::transmute::<Proc, Query>(query),
                publish: mem::transmute::<Proc, Publish>(publish),
            })
        })
        .as_ref()
    }

    impl Api {
        pub(super) fn query(&self) -> Option<u32> {
            let mut change_stamp = 0u32;
            let mut profile = None::<u32>;
            let status = unsafe {
                (self.query)(
                    &mut change_stamp,
                    QUIET_HOURS,
                    read_profile,
                    (&raw mut profile).cast(),
                    ptr::null(),
                )
            };
            if status == 0 {
                profile
            } else {
                None
            }
        }

        fn publish(&self, profile: u32) -> bool {
            let bytes = profile.to_le_bytes();
            unsafe {
                (self.publish)(
                    QUIET_HOURS,
                    ptr::null(),
                    bytes.as_ptr().cast(),
                    4,
                    ptr::null(),
                ) == 0
            }
        }
    }

    unsafe extern "system" fn read_profile(
        _name: StateName,
        _stamp: u32,
        _type_id: *const c_void,
        context: *mut c_void,
        buffer: *const c_void,
        size: u32,
    ) -> i32 {
        if size == 4 && !buffer.is_null() {
            let profile = u32::from_le_bytes(buffer.cast::<[u8; 4]>().read());
            *context.cast::<Option<u32>>() = (profile <= restore::DND_PROFILE).then_some(profile);
        }
        0
    }

    static MANAGED: Mutex<()> = Mutex::new(());

    fn record_path() -> PathBuf {
        xz_core::app_data_dir().join("dnd_restore.toml")
    }

    pub(super) fn set_managed(enable: bool) -> DndStatus {
        let (Ok(_guard), Some(api)) = (MANAGED.lock(), api()) else {
            return DndStatus::Unsupported;
        };
        restore::set(
            &record_path(),
            enable,
            || api.query(),
            |profile| api.publish(profile),
        )
    }

    pub(super) fn current_status() -> DndStatus {
        let Ok(_guard) = MANAGED.lock() else {
            return DndStatus::Unsupported;
        };
        restore::status(&record_path(), super::query_system_dnd_profile())
    }
}
