use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{Foundation::ERROR_SUCCESS, System::Registry::*},
};

pub(crate) struct ReadKey(HKEY);

impl ReadKey {
    pub(crate) fn open(root: HKEY, path: PCWSTR) -> Option<Self> {
        let mut key = HKEY::default();
        (unsafe { RegOpenKeyExW(root, path, 0, KEY_READ, &mut key) } == ERROR_SUCCESS)
            .then_some(Self(key))
    }

    pub(crate) fn child(&self, name: &str) -> Option<Self> {
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        Self::open(self.0, PCWSTR(wide.as_ptr()))
    }

    pub(crate) fn children(&self) -> impl Iterator<Item = String> + '_ {
        (0..4096).map_while(move |index| {
            let mut name = [0; 256];
            let mut len = name.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    PWSTR(name.as_mut_ptr()),
                    &mut len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..len as usize]))
        })
    }

    fn read(&self, name: PCWSTR, flags: REG_ROUTINE_FLAGS, data: &mut [u8]) -> Option<usize> {
        let mut len = data.len() as u32;
        (unsafe {
            RegGetValueW(
                self.0,
                PCWSTR::null(),
                name,
                flags,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut len),
            )
        } == ERROR_SUCCESS)
            .then_some(len as usize)
    }

    pub(crate) fn qword(&self, name: PCWSTR) -> Option<u64> {
        let mut data = [0; 8];
        (self.read(name, RRF_RT_REG_QWORD, &mut data)? == data.len())
            .then(|| u64::from_le_bytes(data))
    }

    pub(crate) fn dword(&self, name: PCWSTR) -> Option<u32> {
        let mut data = [0; 4];
        (self.read(name, RRF_RT_REG_DWORD, &mut data)? == data.len())
            .then(|| u32::from_le_bytes(data))
    }

    pub(crate) fn string(&self, name: PCWSTR) -> Option<String> {
        let mut data = [0; 1024];
        let len = self.read(name, RRF_RT_REG_SZ, &mut data)?;
        let (pairs, remainder) = data.get(..len)?.as_chunks::<2>();
        if !remainder.is_empty() {
            return None;
        }
        let units: Vec<_> = pairs
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16(&units).ok().filter(|s| !s.is_empty())
    }
}

impl Drop for ReadKey {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}
