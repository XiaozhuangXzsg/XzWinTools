use std::{
    ffi::c_void,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    core::{s, w, PCSTR, PCWSTR},
    Win32::Foundation::{FreeLibrary, BOOL, FARPROC, HMODULE},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
    fn LoadLibraryW(path: PCWSTR) -> HMODULE;
    fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
}

type Raw = *mut c_void;
type Close = unsafe extern "system" fn(Raw) -> BOOL;
const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const FLAG_SECURE: u32 = 0x0080_0000;
const QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000;

struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

struct Handle(Raw, Close);

impl Handle {
    fn new(raw: Raw, close: Close) -> Option<Self> {
        (!raw.is_null()).then(|| Self(raw, close))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { (self.1)(self.0) };
    }
}

pub(crate) fn get(
    host: PCWSTR,
    path: &str,
    user_agent: PCWSTR,
    accept_header: &str,
    timeout_ms: i32,
    deadline: Duration,
    body_limit: usize,
) -> Option<(u32, Vec<u8>)> {
    let mut dll_path = [0_u16; 260];
    let len = unsafe { GetSystemDirectoryW(dll_path.as_mut_ptr(), dll_path.len() as u32) } as usize;
    if len == 0 || len >= dll_path.len() {
        return None;
    }
    let mut dll_path = dll_path[..len].to_vec();
    dll_path.extend("\\winhttp.dll".encode_utf16().chain([0]));
    let module = unsafe { LoadLibraryW(PCWSTR(dll_path.as_ptr())) };
    if module.is_invalid() {
        return None;
    }
    let library = Library(module);
    let null_wide = PCWSTR::null();
    let object: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let accept_header: Vec<u16> = accept_header.encode_utf16().chain([0]).collect();
    let request_headers = if accept_header.len() == 1 {
        null_wide
    } else {
        PCWSTR(accept_header.as_ptr())
    };
    // The exports use WinHTTP's system ABI and the handles drop before the DLL.
    unsafe {
        macro_rules! symbol {
            ($name:literal, $sig:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $sig>(GetProcAddress(
                    library.0,
                    s!($name),
                )?)
            };
        }
        let open = symbol!(
            "WinHttpOpen",
            unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Raw
        );
        let timeouts = symbol!(
            "WinHttpSetTimeouts",
            unsafe extern "system" fn(Raw, i32, i32, i32, i32) -> BOOL
        );
        let connect = symbol!(
            "WinHttpConnect",
            unsafe extern "system" fn(Raw, PCWSTR, u16, u32) -> Raw
        );
        let request = symbol!(
            "WinHttpOpenRequest",
            unsafe extern "system" fn(
                Raw,
                PCWSTR,
                PCWSTR,
                PCWSTR,
                PCWSTR,
                *const PCWSTR,
                u32,
            ) -> Raw
        );
        let send = symbol!(
            "WinHttpSendRequest",
            unsafe extern "system" fn(Raw, PCWSTR, u32, Raw, u32, u32, usize) -> BOOL
        );
        let receive = symbol!(
            "WinHttpReceiveResponse",
            unsafe extern "system" fn(Raw, Raw) -> BOOL
        );
        let headers = symbol!(
            "WinHttpQueryHeaders",
            unsafe extern "system" fn(Raw, u32, PCWSTR, Raw, *mut u32, *mut u32) -> BOOL
        );
        let available = symbol!(
            "WinHttpQueryDataAvailable",
            unsafe extern "system" fn(Raw, *mut u32) -> BOOL
        );
        let read = symbol!(
            "WinHttpReadData",
            unsafe extern "system" fn(Raw, Raw, u32, *mut u32) -> BOOL
        );
        let close = symbol!("WinHttpCloseHandle", Close);
        let session = Handle::new(
            open(
                user_agent,
                ACCESS_TYPE_AUTOMATIC_PROXY,
                null_wide,
                null_wide,
                0,
            ),
            close,
        )?;
        if !timeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms).as_bool() {
            return None;
        }
        let connection = Handle::new(connect(session.0, host, 443, 0), close)?;
        let request = Handle::new(
            request(
                connection.0,
                w!("GET"),
                PCWSTR(object.as_ptr()),
                null_wide,
                null_wide,
                ptr::null(),
                FLAG_SECURE,
            ),
            close,
        )?;
        let start = Instant::now();
        if !send(
            request.0,
            request_headers,
            (accept_header.len() - 1) as u32,
            ptr::null_mut(),
            0,
            0,
            0,
        )
        .as_bool()
            || !receive(request.0, ptr::null_mut()).as_bool()
        {
            return None;
        }
        let mut status = 0_u32;
        let mut size = std::mem::size_of_val(&status) as u32;
        if !headers(
            request.0,
            QUERY_STATUS_CODE_NUMBER,
            null_wide,
            (&mut status as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
        )
        .as_bool()
        {
            return None;
        }
        if status != 200 {
            return Some((status, Vec::new()));
        }
        let mut body = Vec::new();
        let mut buffer = [0_u8; 8192];
        loop {
            let mut count = 0;
            if start.elapsed() >= deadline || !available(request.0, &mut count).as_bool() {
                return None;
            }
            if count == 0 {
                return Some((status, body));
            }
            let mut received = 0;
            if !read(
                request.0,
                buffer.as_mut_ptr().cast(),
                count.min(buffer.len() as u32),
                &mut received,
            )
            .as_bool()
            {
                return None;
            }
            if received == 0 {
                return Some((status, body));
            }
            if body.len() + received as usize > body_limit {
                return None;
            }
            body.extend_from_slice(&buffer[..received as usize]);
        }
    }
}
