#[cfg(any(windows, test))]
use xz_core::otp_filter::ExtractedNotice;

pub const BT_SMS_SERVICE_UUID: &str = "8A4F7C10-5B3E-4E2A-9D61-787A69736C61";

#[cfg(any(windows, test))]
const MAX_FRAME: usize = 16 * 1024;

#[cfg(any(windows, test))]
fn parse_frame(frame: &[u8], expected: &str) -> Result<ExtractedNotice, &'static str> {
    #[derive(serde::Deserialize)]
    struct Message {
        #[serde(default)]
        token: String,
        #[serde(default, alias = "from")]
        sender: String,
        #[serde(alias = "content")]
        body: String,
    }

    if frame.len() > MAX_FRAME {
        return Err("frame_too_large");
    }
    let message: Message = serde_json::from_slice(frame).map_err(|_| "invalid_sms")?;
    if !crate::lan_sms::token_matches(expected, &message.token) {
        return Err("invalid_token");
    }
    if message.body.trim().is_empty() {
        return Err("invalid_sms");
    }
    Ok(crate::lan_sms::sms_notice(&message.sender, &message.body))
}

#[cfg(windows)]
pub(crate) use native::start;

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        ffi::c_void,
        os::windows::io::{AsRawSocket, FromRawSocket, OwnedSocket, RawSocket},
        ptr,
        sync::{Arc, Mutex, Weak},
        thread,
        time::{Duration, Instant},
    };
    use windows::core::{w, GUID, PCWSTR};
    use xz_core::{NotificationChannel, RuntimeSnapshot};

    const UUID: GUID = GUID::from_u128(0x8a4f7c10_5b3e_4e2a_9d61_787a69736c61);
    const AF_BTH: i32 = 32;
    const SOCK_STREAM: i32 = 1;
    const BTHPROTO_RFCOMM: i32 = 3;
    const NS_BTH: u32 = 16;
    const LUP_RETURN_ADDR: u32 = 0x0100;
    const RNRSERVICE_REGISTER: i32 = 0;
    const RNRSERVICE_DELETE: i32 = 2;
    const FIONBIO: i32 = 0x8004_667e_u32 as i32;
    const WSAEWOULDBLOCK: i32 = 10035;
    const RETRY_DELAY: Duration = Duration::from_secs(15);
    const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);

    #[repr(C, packed)]
    struct BluetoothAddress {
        family: u16,
        address: u64,
        service: GUID,
        port: u32,
    }

    #[repr(C)]
    struct SocketAddress {
        address: *const BluetoothAddress,
        len: i32,
    }

    #[repr(C)]
    struct CsAddressInfo {
        local: SocketAddress,
        remote: SocketAddress,
        socket_type: i32,
        protocol: i32,
    }

    #[repr(C)]
    struct QuerySet {
        size: u32,
        service_name: PCWSTR,
        service_class_id: *const GUID,
        version: *const c_void,
        comment: PCWSTR,
        namespace: u32,
        provider_id: *const GUID,
        context: PCWSTR,
        protocol_count: u32,
        protocols: *const c_void,
        query: PCWSTR,
        address_count: u32,
        addresses: *const CsAddressInfo,
        output_flags: u32,
        blob: *const c_void,
    }

    // WSADATA's native size and field order differ between Win32 and Win64.
    #[repr(C, align(8))]
    struct StartupBuffer([u8; 512]);

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAStartup(version: u16, data: *mut StartupBuffer) -> i32;
        fn WSACleanup() -> i32;
        fn WSAGetLastError() -> i32;
        fn WSASetServiceW(query: *const QuerySet, operation: i32, flags: u32) -> i32;
        fn socket(family: i32, socket_type: i32, protocol: i32) -> RawSocket;
        fn bind(sock: RawSocket, addr: *const BluetoothAddress, len: i32) -> i32;
        fn getsockname(sock: RawSocket, addr: *mut BluetoothAddress, len: *mut i32) -> i32;
        fn listen(sock: RawSocket, backlog: i32) -> i32;
        fn ioctlsocket(sock: RawSocket, command: i32, value: *mut u32) -> i32;
        fn accept(sock: RawSocket, addr: *mut c_void, len: *mut i32) -> RawSocket;
        fn recv(sock: RawSocket, buf: *mut u8, len: i32, flags: i32) -> i32;
        fn send(sock: RawSocket, buf: *const u8, len: i32, flags: i32) -> i32;
        fn shutdown(sock: RawSocket, how: i32) -> i32;
    }

    struct Winsock;

    impl Winsock {
        fn initialize() -> Result<Self, String> {
            let mut data = StartupBuffer([0; 512]);
            let code = unsafe { WSAStartup(0x0202, &mut data) };
            if code != 0 {
                return Err(format!("无法初始化 Windows 蓝牙网络（{code}）"));
            }
            Ok(Self)
        }
    }

    impl Drop for Winsock {
        fn drop(&mut self) {
            unsafe { WSACleanup() };
        }
    }

    struct Server {
        socket: OwnedSocket,
        address: BluetoothAddress,
        _winsock: Winsock,
    }

    fn set_service(address: &BluetoothAddress, operation: i32) -> i32 {
        let endpoints = CsAddressInfo {
            local: SocketAddress {
                address,
                len: size_of::<BluetoothAddress>() as i32,
            },
            remote: SocketAddress {
                address: ptr::null(),
                len: 0,
            },
            socket_type: SOCK_STREAM,
            protocol: BTHPROTO_RFCOMM,
        };
        let query = QuerySet {
            size: size_of::<QuerySet>() as u32,
            service_name: w!("XzIsland SMS Relay"),
            service_class_id: &UUID,
            version: ptr::null(),
            comment: PCWSTR::null(),
            namespace: NS_BTH,
            provider_id: ptr::null(),
            context: PCWSTR::null(),
            protocol_count: 0,
            protocols: ptr::null(),
            query: PCWSTR::null(),
            address_count: 1,
            addresses: &endpoints,
            output_flags: 0,
            blob: ptr::null(),
        };
        unsafe { WSASetServiceW(&query, operation, LUP_RETURN_ADDR) }
    }

    fn last_error(operation: &str) -> String {
        let code = unsafe { WSAGetLastError() };
        format!("{operation}（Winsock {code}）。请检查 Windows 蓝牙是否已开启。")
    }

    impl Server {
        fn open() -> Result<Self, String> {
            let winsock = Winsock::initialize()?;
            let raw = unsafe { socket(AF_BTH, SOCK_STREAM, BTHPROTO_RFCOMM) };
            if raw == RawSocket::MAX {
                return Err(last_error("无法创建蓝牙 RFCOMM 套接字"));
            }
            let socket = unsafe { OwnedSocket::from_raw_socket(raw) };
            let mut address = BluetoothAddress {
                family: AF_BTH as u16,
                address: 0,
                service: GUID::zeroed(),
                port: u32::MAX,
            };
            let mut len = size_of::<BluetoothAddress>() as i32;
            if unsafe { bind(raw, &address, len) } != 0 {
                return Err(last_error("无法绑定蓝牙 RFCOMM 通道"));
            }
            if unsafe { getsockname(raw, &mut address, &mut len) } != 0 {
                return Err(last_error("无法读取蓝牙 RFCOMM 通道"));
            }
            if unsafe { ioctlsocket(raw, FIONBIO, &mut 1) } != 0 || unsafe { listen(raw, 4) } != 0 {
                return Err(last_error("无法监听蓝牙 RFCOMM 通道"));
            }
            if set_service(&address, RNRSERVICE_REGISTER) != 0 {
                return Err(last_error("无法公布蓝牙短信服务"));
            }
            Ok(Self {
                socket,
                address,
                _winsock: winsock,
            })
        }

        fn accept(&self) -> Result<Option<OwnedSocket>, String> {
            let client = unsafe {
                accept(
                    self.socket.as_raw_socket(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if client != RawSocket::MAX {
                return Ok(Some(unsafe { OwnedSocket::from_raw_socket(client) }));
            }
            if unsafe { WSAGetLastError() } == WSAEWOULDBLOCK {
                Ok(None)
            } else {
                Err(last_error("蓝牙短信监听中断"))
            }
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = set_service(&self.address, RNRSERVICE_DELETE);
        }
    }

    fn serve(
        client: OwnedSocket,
        token: impl FnOnce() -> String,
        ingest: impl FnOnce(ExtractedNotice),
    ) {
        let raw = client.as_raw_socket();
        if unsafe { ioctlsocket(raw, FIONBIO, &mut 1) } != 0 {
            return;
        }
        let deadline = Instant::now() + CLIENT_TIMEOUT;
        let mut buffer = [0; 1024];
        let mut frame = Vec::new();
        let response = loop {
            if Instant::now() >= deadline {
                return;
            }
            let count = unsafe { recv(raw, buffer.as_mut_ptr(), buffer.len() as i32, 0) };
            if count == 0 {
                return;
            }
            if count < 0 {
                if unsafe { WSAGetLastError() } != WSAEWOULDBLOCK {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            let chunk = &buffer[..count as usize];
            let newline = chunk.iter().position(|&byte| byte == b'\n');
            let frame_end = newline.unwrap_or(chunk.len());
            if frame.len() + frame_end > MAX_FRAME {
                break "{\"error\":\"frame_too_large\"}\n".to_owned();
            }
            frame.extend_from_slice(&chunk[..frame_end]);
            if newline.is_some() {
                break match parse_frame(&frame, &token()) {
                    Ok(notice) => {
                        ingest(notice);
                        "{\"ok\":true}\n".to_owned()
                    }
                    Err(error) => format!("{{\"error\":\"{error}\"}}\n"),
                };
            }
        };
        let mut remaining = response.as_bytes();
        let deadline = Instant::now() + Duration::from_millis(250);
        while !remaining.is_empty() && Instant::now() < deadline {
            let written = unsafe { send(raw, remaining.as_ptr(), remaining.len() as i32, 0) };
            if written > 0 {
                remaining = &remaining[written as usize..];
            } else if written < 0 && unsafe { WSAGetLastError() } == WSAEWOULDBLOCK {
                thread::sleep(Duration::from_millis(20));
            } else {
                break;
            }
        }
        // Finish sending the reply before the owned socket closes.
        let _ = unsafe { shutdown(raw, 1) };
    }

    pub(crate) fn start(runtime: Weak<Mutex<RuntimeSnapshot>>, wake: Arc<dyn Fn() + Send + Sync>) {
        thread::spawn(move || {
            let mut server = None;
            let mut retry_at = Instant::now();
            let mut cfg_seq = crate::config_change_seq();
            let mut prev_enabled: Option<bool> = None;
            while let Some(shared) = runtime.upgrade() {
                let Ok(state) = shared.lock() else { break };
                let enabled = state.config.notifications.bt_sms_enabled;
                drop(state);
                let mut update = None;
                if !enabled {
                    server = None;
                    retry_at = Instant::now();
                    if prev_enabled != Some(false) {
                        update = Some((false, None));
                    }
                } else if server.is_none() && Instant::now() >= retry_at {
                    match Server::open() {
                        Ok(listener) => {
                            server = Some(listener);
                            update = Some((true, None));
                        }
                        Err(error) => {
                            retry_at = Instant::now() + RETRY_DELAY;
                            update = Some((false, Some(error)));
                        }
                    }
                }
                prev_enabled = Some(enabled);
                let mut accepted_any = false;
                if let Some(listener) = &server {
                    match listener.accept() {
                        Ok(Some(client)) => {
                            accepted_any = true;
                            serve(
                                client,
                                crate::secrets::load_or_create_lan_sms_token,
                                |notice| {
                                    crate::lan_sms::receive_notice(
                                        &shared,
                                        &*wake,
                                        NotificationChannel::BtSms,
                                        notice,
                                    )
                                },
                            );
                        }
                        Ok(None) => {}
                        Err(error) => {
                            server = None;
                            retry_at = Instant::now() + RETRY_DELAY;
                            update = Some((false, Some(error)));
                        }
                    }
                }
                if let Some((running, error)) = update {
                    let changed = shared.lock().is_ok_and(|mut state| {
                        let status = &mut state.system.lan_sms_status;
                        let changed = status.bt_running != running || status.bt_error != error;
                        status.bt_running = running;
                        status.bt_error = error;
                        changed
                    });
                    if changed {
                        wake();
                    }
                }
                drop(shared);
                if !enabled {
                    cfg_seq = crate::wait_config_change(cfg_seq, Duration::from_secs(30));
                } else if server.is_none() {
                    let wait = retry_at
                        .saturating_duration_since(Instant::now())
                        .clamp(Duration::from_millis(250), Duration::from_secs(5));
                    cfg_seq = crate::wait_config_change(cfg_seq, wait);
                } else if !accepted_any {
                    cfg_seq = crate::wait_config_change(cfg_seq, Duration::from_millis(250));
                }
            }
        });
    }

    #[cfg(test)]
    #[test]
    fn bluetooth_address_matches_winsock_layout() {
        assert_eq!(size_of::<BluetoothAddress>(), 30);
        assert_eq!(std::mem::offset_of!(BluetoothAddress, address), 2);
        assert_eq!(std::mem::offset_of!(BluetoothAddress, port), 26);
        assert_eq!(UUID, windows::core::GUID::from(BT_SMS_SERVICE_UUID));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xz_core::otp_filter::NoticeKind;

    const TOKEN: &str = "0123456789abcdefghijklmnopqrstuv";

    #[test]
    fn authenticates_sms_and_preserves_plain_messages_and_otp() {
        let frame = format!(r#"{{"token":"{TOKEN}","sender":"Pei","body":"On my way"}}"#);
        let notice = parse_frame(frame.as_bytes(), TOKEN).unwrap();
        assert_eq!(notice.sender, "Pei");
        assert_eq!(notice.body, "On my way");
        assert_eq!(notice.kind, NoticeKind::ChatMessage);
        let frame =
            format!(r#"{{"token":"{TOKEN}","from":"Bank","content":"Verification code: 426815"}}"#);
        assert_eq!(
            parse_frame(frame.as_bytes(), TOKEN)
                .unwrap()
                .otp_code
                .as_deref(),
            Some("426815")
        );
    }

    #[test]
    fn rejects_invalid_tokens_invalid_utf8_and_oversized_frames() {
        let frame = br#"{"token":"bad","sender":"Bank","body":"OTP 426815"}"#;
        assert_eq!(parse_frame(frame, TOKEN).unwrap_err(), "invalid_token");
        assert_eq!(
            parse_frame(br#"{"body":"text"}"#, TOKEN).unwrap_err(),
            "invalid_token"
        );
        assert_eq!(parse_frame(&[0xff], TOKEN).unwrap_err(), "invalid_sms");
        assert_eq!(
            parse_frame(&vec![b' '; MAX_FRAME + 1], TOKEN).unwrap_err(),
            "frame_too_large"
        );
    }
}
