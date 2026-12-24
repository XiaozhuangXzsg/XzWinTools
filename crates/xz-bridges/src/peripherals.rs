//! Pure-Rust native Win32 HID & Bluetooth unified peripheral battery engine.
//!
//! Clean-room Rust implementation inspired by the MIT-licensed `evren-oct/vigil-watt`
//! protocol taxonomy. Covers 2.4GHz USB dongles (Inphic ZHEN / IN9, Royal Kludge / Evision
//! 0x1A, Logitech HID++ 2.0, Razer 90-byte Feature Report, HyperX passive, Compx/VGN/ATK/
//! MCHOSE/Rapoo/ROG/AULA/AJAZZ/DualSense) plus user-extensible JSON specs under
//! `<data_dir>/peripheral_protocols.json`, merged seamlessly with Windows PnP/BLE Bluetooth
//! batteries (OnePlus Buds, AirPods, Sony, etc.).

use serde::Deserialize;
use std::{
    collections::HashMap,
    fs,
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex, OnceLock,
    },
};
use xz_core::{ChargingState, PeripheralBatteryInfo, PeripheralKind, PeripheralTransport};

/// User-extensible protocol rule stored in `<data_dir>/peripheral_protocols.json`.
#[derive(Clone, Debug, Deserialize)]
pub struct CustomProtocolRule {
    pub name: String,
    pub brand: String,
    pub vid: u16,
    #[serde(default)]
    pub pid: Option<u16>,
    #[serde(default)]
    pub usage_page: Option<u16>,
    #[serde(default)]
    pub usage: Option<u16>,
    #[serde(default)]
    pub kind: PeripheralKind,
    /// `"feature"` or `"output_input"` or `"passive_input"`.
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub report_id: u8,
    #[serde(default)]
    pub query_bytes: Vec<u8>,
    #[serde(default)]
    pub match_offset: Option<usize>,
    #[serde(default)]
    pub match_byte: Option<u8>,
    pub percent_offset: usize,
    #[serde(default)]
    pub scale_255: bool,
    #[serde(default)]
    pub charging_offset: Option<usize>,
    #[serde(default)]
    pub charging_value: Option<u8>,
}

fn default_mode() -> String {
    "feature".into()
}

/// Probes all connected 2.4GHz HID and Bluetooth wireless peripherals and returns a
/// deduplicated, stably sorted list of battery readings.
pub fn probe_all_peripherals() -> Vec<PeripheralBatteryInfo> {
    let mut all = crate::bluetooth::probe_bluetooth_peripherals();
    #[cfg(windows)]
    {
        let hid_devices = native::probe_hid_peripherals();
        merge_peripherals(&mut all, hid_devices);
    }
    all.sort_by(|a, b| {
        let rank = |t: PeripheralTransport| match t {
            PeripheralTransport::Wireless24G => 0,
            PeripheralTransport::Bluetooth => 1,
            PeripheralTransport::Wired => 2,
        };
        rank(a.transport)
            .cmp(&rank(b.transport))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    all
}

pub(crate) fn merge_peripherals(
    target: &mut Vec<PeripheralBatteryInfo>,
    incoming: Vec<PeripheralBatteryInfo>,
) {
    for item in incoming {
        if let Some(existing) = target
            .iter_mut()
            .find(|e| e.id == item.id || e.name.eq_ignore_ascii_case(&item.name))
        {
            // Prefer 2.4G reading over generic Bluetooth when same model is dual-reported.
            if item.transport == PeripheralTransport::Wireless24G
                || existing.charging == ChargingState::Unknown
            {
                *existing = item;
            }
        } else {
            target.push(item);
        }
    }
}

pub(crate) fn infer_peripheral_kind(name: &str, category_hint: &str) -> PeripheralKind {
    let combined = format!("{name} {category_hint}").to_ascii_lowercase();
    if [
        "buds",
        "airpods",
        "headset",
        "headphone",
        "earbud",
        "earphone",
        "oneplus",
        "inzone",
        "kraken",
        "blackshark",
        "cloud",
        "barracuda",
        "freebuds",
        "wh-",
        "wf-",
        "耳机",
        "audio",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        PeripheralKind::Headset
    } else if [
        "keyboard",
        "keychron",
        "rk",
        "royal kludge",
        "v98",
        "f99",
        "f108",
        "ak870",
        "k98",
        "t98",
        "b98",
        "pixiu",
        "scope",
        "mx keys",
        "g913",
        "g915",
        "键盘",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        PeripheralKind::Keyboard
    } else if [
        "mouse",
        "viper",
        "deathadder",
        "basilisk",
        "gpw",
        "gpx",
        "superlight",
        "g304",
        "g502",
        "mx master",
        "inphic",
        "in9",
        "kp 8k",
        "dragonfly",
        "pulsar",
        "x2",
        "mchose",
        "rapoo",
        "atk",
        "vxe",
        "vgn",
        "ml903",
        "鼠标",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        PeripheralKind::Mouse
    } else if [
        "controller",
        "gamepad",
        "dualsense",
        "xbox",
        "flydigi",
        "apex",
        "gamesir",
        "betop",
        "mojhon",
        "手柄",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
    {
        PeripheralKind::Controller
    } else {
        PeripheralKind::Other
    }
}

pub(crate) fn infer_brand(name: &str, vid: Option<u16>) -> String {
    if let Some(vid) = vid {
        match vid {
            0x249A => return "Inphic".into(),
            0x1D57 | 0x248A => {
                if name.to_ascii_lowercase().contains("inphic") || name.contains("英菲克") {
                    return "Inphic".into();
                }
            }
            0x046D => return "Logitech".into(),
            0x1532 => return "Razer".into(),
            0x0B05 => return "ASUS ROG".into(),
            0x03F0 => return "HyperX".into(),
            0x373B => return "ATK".into(),
            0x391D => return "VGN".into(),
            0x3554 => return "Compx".into(),
            0x046A => return "Cherry".into(),
            0x38A6 => return "AULA".into(),
            0x3151 => return "AJAZZ".into(),
            0x37D7 => return "Flydigi".into(),
            0x3537 => return "GameSir".into(),
            0x054C => return "Sony".into(),
            0x258A | 0x320F => {
                let lower = name.to_ascii_lowercase();
                if lower.contains("vgn") {
                    return "VGN".into();
                }
                return "RK".into();
            }
            _ => {}
        }
    }
    let lower = name.to_ascii_lowercase();
    for (kw, brand) in [
        ("oneplus", "OnePlus"),
        ("一加", "OnePlus"),
        ("inphic", "Inphic"),
        ("英菲克", "Inphic"),
        ("royal kludge", "RK"),
        ("rk ", "RK"),
        ("rk-", "RK"),
        ("logitech", "Logitech"),
        ("razer", "Razer"),
        ("apple", "Apple"),
        ("airpods", "Apple"),
        ("sony", "Sony"),
        ("hyperx", "HyperX"),
        ("rog", "ASUS ROG"),
        ("rapoo", "Rapoo"),
        ("mchose", "MCHOSE"),
        ("vgn", "VGN"),
        ("atk", "ATK"),
        ("pulsar", "Pulsar"),
        ("aula", "AULA"),
    ] {
        if lower.contains(kw) {
            return brand.into();
        }
    }
    "Wireless".into()
}

// ============================================================================
// Pure-logic protocol codecs (100% unit-testable without physical hardware)
// ============================================================================

/// Inphic ZHEN / KP 8K (`1D57:FA65`, usage `0xFF00/0x0001`): passive report `0x03`.
/// Frame payload: `76 41 <charge_flag> <percent>`.
pub fn parse_inphic_zhen_report(input: &[u8]) -> Option<(u8, ChargingState)> {
    let offset = usize::from(input.first() == Some(&0x03));
    if input.len() < offset + 4 || input[offset] != 0x76 || input[offset + 1] != 0x41 {
        return None;
    }
    let flag = input[offset + 2];
    let pct = input[offset + 3];
    if pct > 100 {
        return None;
    }
    let charging = match flag {
        0x01 => ChargingState::Discharging,
        0x03 => {
            if pct >= 100 {
                ChargingState::Full
            } else {
                ChargingState::Charging
            }
        }
        _ => ChargingState::Unknown,
    };
    Some((pct, charging))
}

/// Inphic IN9 (`248A:5B2F`, usage `0xFF00/0x0001`, 33-byte Feature report `0x0C`).
/// Refresh command byte at offset `[4]` MUST increment on every request (1..=255, skipping 0).
pub fn build_inphic_in9_refresh_report(counter: u32) -> [u8; 33] {
    let seq = ((counter.saturating_sub(1) % 255) + 1) as u8;
    let mut buf = [0u8; 33];
    buf[0] = 0x0C;
    buf[1] = 0x01;
    buf[2] = 0x20;
    buf[3] = 0x00;
    buf[4] = seq;
    buf
}

#[cfg(any(windows, test))]
fn in9_transport(vid: u16, pid: u16) -> Option<PeripheralTransport> {
    match (vid, pid) {
        (0x249A | 0x248A, 0x5C2F) | (0x248A, 0x5B2F) => Some(PeripheralTransport::Wireless24G),
        (0x248A, 0x5C2E | 0x5D2E | 0x5E2E) => Some(PeripheralTransport::Wired),
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn in9_name(product: &str) -> &str {
    if product.is_empty() || product.eq_ignore_ascii_case("Wireless-Receiver") {
        "Inphic IN9"
    } else {
        product
    }
}

#[cfg(any(windows, test))]
fn in9_checksum(report: &[u8; 33]) -> u8 {
    report[5..32].iter().copied().fold(0, u8::wrapping_add)
}

#[cfg(any(windows, test))]
fn in9_query() -> [u8; 33] {
    // DriverComm::GetDeviceInfo in the official driver uses report ID 0 and command 0x10.
    let mut report = [0; 33];
    report[1] = 0x10;
    report[32] = in9_checksum(&report);
    report
}

#[cfg(any(windows, test))]
enum In9Snapshot {
    Online(u8, ChargingState),
    Offline,
}

#[cfg(any(windows, test))]
fn parse_in9_snapshot(report: &[u8; 33]) -> Option<In9Snapshot> {
    if report[..3] != [0, 0x10, 0] || report[32] != in9_checksum(report) {
        return None;
    }
    // The Windows buffer includes the zero report ID stripped by the driver's HID library.
    let (charging, percent, online) = (report[13], report[14], report[15]);
    if percent > 100 {
        return None;
    }
    // 2.4G receivers keep the last valid battery reading (1..=100) while the mouse is idle/asleep
    // (or some revisions report `report[15] == 0` when connected normally). Only treat a frame as
    // offline when both `online == 0` and `percent == 0`.
    if online == 0 && percent == 0 {
        return Some(In9Snapshot::Offline);
    }
    let state = match (charging, percent) {
        (0, _) => ChargingState::Discharging,
        (1, 100) => ChargingState::Full,
        (1, _) => ChargingState::Charging,
        _ => ChargingState::Unknown,
    };
    Some(In9Snapshot::Online(percent, state))
}

pub fn parse_inphic_in9_feature(frame: &[u8]) -> Option<(u8, ChargingState)> {
    if frame.len() < 22 || frame[0] != 0x0C {
        return None;
    }
    let pct = frame[18];
    let plugged = frame[19] == 0x01;
    let link_flag = frame[21];
    // All-zero or unpopulated register returns 0; reject placeholder 0%.
    if pct == 0 || pct > 100 {
        return None;
    }
    let charging = if plugged || link_flag == 0x03 {
        if pct >= 100 {
            ChargingState::Full
        } else {
            ChargingState::Charging
        }
    } else if link_flag == 0x01 {
        ChargingState::Discharging
    } else {
        ChargingState::Unknown
    };
    Some((pct, charging))
}

/// Royal Kludge (RK) / Evision & VGN `0x1A` battery query protocol (`258A` / `320F` family).
/// Report ID `0x04`, payload `[00 00 1A 06 00 00 00 ...]`, response has `[0]==0x04`, `[3]==0x1A`,
/// `[8]==percent`, `[9]==charging_flag`.
pub fn build_evision_0x1a_query(report_len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; report_len.max(8)];
    buf[0] = 0x04;
    buf[3] = 0x1A;
    buf[4] = 0x06;
    buf
}

pub fn parse_evision_0x1a_response(input: &[u8]) -> Option<(u8, ChargingState)> {
    if input.len() <= 9 || input[0] != 0x04 || input[3] != 0x1A {
        return None;
    }
    let pct = input[8];
    if pct > 100 {
        return None;
    }
    let charging = if input[9] != 0 {
        if pct >= 100 {
            ChargingState::Full
        } else {
            ChargingState::Charging
        }
    } else {
        ChargingState::Discharging
    };
    Some((pct, charging))
}

/// Razer 90-byte vendor Feature Report (91 bytes with leading Report ID `0x00`).
/// Checksum at payload byte 88 = XOR of payload bytes `2..=87`.
pub fn build_razer_feature_report(transaction_id: u8, command_id: u8) -> [u8; 91] {
    let mut buf = [0u8; 91];
    buf[0] = 0x00; // Report ID
    buf[1] = 0x00; // Status: new command
    buf[2] = transaction_id;
    buf[6] = 0x02; // Data size
    buf[7] = 0x07; // Command class: power/battery
    buf[8] = command_id; // 0x80 = get battery, 0x84 = get charging
    let mut xor = 0u8;
    for &b in &buf[3..=88] {
        xor ^= b;
    }
    buf[89] = xor;
    buf
}

pub fn parse_razer_battery_response(frame: &[u8], scaled_255: bool) -> Option<u8> {
    // Buffer includes leading Report ID 0x00; payload starts at index 1.
    if frame.len() < 91 {
        return None;
    }
    let status = frame[1];
    if status != 0x02 {
        return None;
    }
    // args[1] sits at payload offset 9 -> buffer offset 10.
    let raw = frame[10];
    let pct = if scaled_255 {
        ((u16::from(raw) * 100 + 127) / 255).min(100) as u8
    } else {
        raw.min(100)
    };
    Some(pct)
}

/// Logitech HID++ 2.0 request framing and response decoding.
pub fn build_hidpp_request(
    long_report: bool,
    device_idx: u8,
    feature_idx: u8,
    func: u8,
    sw_id: u8,
    params: &[u8],
) -> Vec<u8> {
    let len = if long_report { 20 } else { 7 };
    let mut buf = vec![0u8; len];
    buf[0] = if long_report { 0x11 } else { 0x10 };
    buf[1] = device_idx;
    buf[2] = feature_idx;
    buf[3] = ((func & 0x0F) << 4) | (sw_id & 0x0F);
    for (i, &b) in params.iter().take(len - 4).enumerate() {
        buf[4 + i] = b;
    }
    buf
}

/// Parses HID++ 2.0 Root (`0x0000`) `GetFeature` response -> feature index (`resp[4]`).
pub fn parse_hidpp_feature_index(resp: &[u8], expected_dev: u8) -> Option<u8> {
    if resp.len() < 5 || resp[1] != expected_dev || resp[2] != 0x00 {
        return None;
    }
    let idx = resp[4];
    (idx != 0).then_some(idx)
}

/// Parses HID++ 2.0 `0x1004` Unified Battery `get_status` (func 1) response.
pub fn parse_hidpp_unified_battery(
    resp: &[u8],
    expected_dev: u8,
    feature_idx: u8,
) -> Option<(u8, ChargingState)> {
    if resp.len() < 7 || resp[1] != expected_dev || resp[2] != feature_idx {
        return None;
    }
    let pct = resp[4];
    if pct > 100 {
        return None;
    }
    let status = resp[6];
    let charging = match status {
        0 => ChargingState::Discharging,
        1 | 2 => ChargingState::Charging,
        3 => ChargingState::Full,
        _ => ChargingState::Unknown,
    };
    Some((pct, charging))
}

/// Parses HID++ 2.0 `0x1000` Battery Status `GetBatteryLevelStatus` (func 0) response.
pub fn parse_hidpp_battery_status(
    resp: &[u8],
    expected_dev: u8,
    feature_idx: u8,
) -> Option<(u8, ChargingState)> {
    if resp.len() < 7 || resp[1] != expected_dev || resp[2] != feature_idx {
        return None;
    }
    let pct = resp[4];
    if pct > 100 {
        return None;
    }
    let charging = match resp[6] {
        0 => ChargingState::Discharging,
        1 | 2 => ChargingState::Charging,
        3 => ChargingState::Full,
        _ => ChargingState::Unknown,
    };
    Some((pct, charging))
}

/// Parses a frame using a user-supplied `CustomProtocolRule`.
pub fn parse_custom_rule_frame(
    rule: &CustomProtocolRule,
    frame: &[u8],
) -> Option<(u8, ChargingState)> {
    if let (Some(off), Some(expected)) = (rule.match_offset, rule.match_byte) {
        if frame.get(off).copied() != Some(expected) {
            return None;
        }
    }
    let raw = *frame.get(rule.percent_offset)?;
    let pct = if rule.scale_255 {
        ((u16::from(raw) * 100 + 127) / 255).min(100) as u8
    } else {
        if raw > 100 {
            return None;
        }
        raw
    };
    let charging = match (rule.charging_offset, rule.charging_value) {
        (Some(off), Some(val)) => {
            if frame.get(off).copied() == Some(val) {
                if pct >= 100 {
                    ChargingState::Full
                } else {
                    ChargingState::Charging
                }
            } else {
                ChargingState::Discharging
            }
        }
        _ => ChargingState::Unknown,
    };
    Some((pct, charging))
}

pub fn load_custom_rules() -> Vec<CustomProtocolRule> {
    let path = xz_core::app_data_dir().join("peripheral_protocols.json");
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CustomProtocolRule>>(&text).unwrap_or_default()
}

// ============================================================================
// Native Win32 HID enumeration & safe query backend (zero external crates)
// ============================================================================

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        ffi::c_void,
        mem::size_of,
        ptr,
        time::{Duration, Instant},
    };
    use windows::{
        core::{GUID, PCWSTR},
        Win32::{
            Foundation::{
                CloseHandle, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
            },
            Storage::FileSystem::{
                CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
                FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
                FILE_SHARE_WRITE, OPEN_EXISTING,
            },
            System::{
                Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
                IO::{CancelIo, GetOverlappedResult, OVERLAPPED},
            },
        },
    };

    const DIGCF_PRESENT: u32 = 0x0000_0002;
    const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;
    const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SpDeviceInterfaceData {
        cb_size: u32,
        interface_class_guid: GUID,
        flags: u32,
        reserved: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct HiddAttributes {
        size: u32,
        vendor_id: u16,
        product_id: u16,
        version_number: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct HidpCaps {
        usage: u16,
        usage_page: u16,
        input_report_byte_length: u16,
        output_report_byte_length: u16,
        feature_report_byte_length: u16,
        reserved: [u16; 17],
        number_link_collection_nodes: u16,
        number_input_button_caps: u16,
        number_input_value_caps: u16,
        number_input_data_indices: u16,
        number_output_button_caps: u16,
        number_output_value_caps: u16,
        number_output_data_indices: u16,
        number_feature_button_caps: u16,
        number_feature_value_caps: u16,
        number_feature_data_indices: u16,
    }

    #[link(name = "hid", kind = "raw-dylib")]
    extern "system" {
        fn HidD_GetHidGuid(hid_guid: *mut GUID);
        fn HidD_GetAttributes(hid_device: HANDLE, attributes: *mut HiddAttributes) -> i32;
        fn HidD_GetProductString(
            hid_device: HANDLE,
            buffer: *mut c_void,
            buffer_length: u32,
        ) -> i32;
        fn HidD_GetPreparsedData(hid_device: HANDLE, preparsed_data: *mut *mut c_void) -> i32;
        fn HidD_FreePreparsedData(preparsed_data: *mut c_void) -> i32;
        fn HidP_GetCaps(preparsed_data: *mut c_void, capabilities: *mut HidpCaps) -> i32;
        fn HidD_GetFeature(hid_device: HANDLE, report_buffer: *mut c_void, len: u32) -> i32;
        fn HidD_SetFeature(hid_device: HANDLE, report_buffer: *const c_void, len: u32) -> i32;
        fn HidD_GetInputReport(hid_device: HANDLE, report_buffer: *mut c_void, len: u32) -> i32;
    }

    #[link(name = "setupapi", kind = "raw-dylib")]
    extern "system" {
        fn SetupDiGetClassDevsW(
            class_guid: *const GUID,
            enumerator: *const u16,
            hwnd_parent: *mut c_void,
            flags: u32,
        ) -> isize;
        fn SetupDiEnumDeviceInterfaces(
            dev_info_set: isize,
            dev_info_data: *mut c_void,
            interface_class_guid: *const GUID,
            member_index: u32,
            device_interface_data: *mut SpDeviceInterfaceData,
        ) -> i32;
        fn SetupDiGetDeviceInterfaceDetailW(
            dev_info_set: isize,
            device_interface_data: *const SpDeviceInterfaceData,
            detail_data: *mut c_void,
            detail_data_size: u32,
            required_size: *mut u32,
            dev_info_data: *mut c_void,
        ) -> i32;
        fn SetupDiDestroyDeviceInfoList(dev_info_set: isize) -> i32;
    }

    struct HidEndpoint {
        path: Vec<u16>,
        vid: u16,
        pid: u16,
        product: String,
        caps: HidpCaps,
    }

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    static IN9_SEQ: AtomicU32 = AtomicU32::new(1);
    static LAST_GOOD_CACHE: OnceLock<Mutex<HashMap<String, PeripheralBatteryInfo>>> =
        OnceLock::new();

    fn cache_reading(reading: &PeripheralBatteryInfo) {
        if let Ok(mut map) = LAST_GOOD_CACHE.get_or_init(Default::default).lock() {
            map.insert(reading.id.clone(), reading.clone());
        }
    }

    fn cached_reading(id: &str) -> Option<PeripheralBatteryInfo> {
        LAST_GOOD_CACHE
            .get_or_init(Default::default)
            .lock()
            .ok()
            .and_then(|map| map.get(id).cloned())
    }

    fn open_hid(path: &[u16], access: u32) -> Option<OwnedHandle> {
        open_shared_hid(path, access, FILE_ATTRIBUTE_NORMAL)
    }

    fn open_shared_hid(
        path: &[u16],
        access: u32,
        flags: FILE_FLAGS_AND_ATTRIBUTES,
    ) -> Option<OwnedHandle> {
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                flags,
                None,
            )
            .ok()?
        };
        if handle == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(OwnedHandle(handle))
        }
    }

    fn enumerate_hid_endpoints() -> Vec<HidEndpoint> {
        let mut results = Vec::new();
        let mut hid_guid = GUID::zeroed();
        unsafe { HidD_GetHidGuid(&mut hid_guid) };
        let dev_info = unsafe {
            SetupDiGetClassDevsW(
                &hid_guid,
                ptr::null(),
                ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if dev_info == -1 || dev_info == 0 {
            return results;
        }
        let mut index = 0u32;
        loop {
            let mut iface = SpDeviceInterfaceData {
                cb_size: size_of::<SpDeviceInterfaceData>() as u32,
                ..Default::default()
            };
            let ok = unsafe {
                SetupDiEnumDeviceInterfaces(dev_info, ptr::null_mut(), &hid_guid, index, &mut iface)
            };
            if ok == 0 {
                break;
            }
            index += 1;
            let mut req_bytes = 0u32;
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &iface,
                    ptr::null_mut(),
                    0,
                    &mut req_bytes,
                    ptr::null_mut(),
                );
            }
            if req_bytes <= 8 || req_bytes > 4096 {
                continue;
            }
            let mut detail_buf = vec![0u8; req_bytes as usize];
            // On 64-bit Windows, SP_DEVICE_INTERFACE_DETAIL_DATA_W.cbSize == 8 (4 on 32-bit).
            let cb_size: u32 = if size_of::<usize>() == 8 { 8 } else { 6 };
            detail_buf[..4].copy_from_slice(&cb_size.to_le_bytes());
            let ok = unsafe {
                SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &iface,
                    detail_buf.as_mut_ptr().cast(),
                    req_bytes,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                continue;
            }
            let wide_slice: Vec<u16> = detail_buf[4..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .chain(std::iter::once(0))
                .collect();
            if wide_slice.len() <= 1 {
                continue;
            }
            // Query metadata with zero access so mouse/keyboard exclusive locks never fail.
            let Some(handle) = open_hid(&wide_slice, 0) else {
                continue;
            };
            let mut attrs = HiddAttributes {
                size: size_of::<HiddAttributes>() as u32,
                ..Default::default()
            };
            if unsafe { HidD_GetAttributes(handle.0, &mut attrs) } == 0 {
                continue;
            }
            let mut preparsed = ptr::null_mut();
            let mut caps = HidpCaps::default();
            if unsafe { HidD_GetPreparsedData(handle.0, &mut preparsed) } != 0
                && !preparsed.is_null()
            {
                let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
                unsafe { HidD_FreePreparsedData(preparsed) };
                if status != HIDP_STATUS_SUCCESS {
                    continue;
                }
            } else {
                continue;
            }
            let mut name_buf = [0u16; 128];
            let product = if unsafe {
                HidD_GetProductString(
                    handle.0,
                    name_buf.as_mut_ptr().cast(),
                    (name_buf.len() * 2) as u32,
                )
            } != 0
            {
                let end = name_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(name_buf.len());
                String::from_utf16_lossy(&name_buf[..end]).trim().to_owned()
            } else {
                String::new()
            };
            results.push(HidEndpoint {
                path: wide_slice,
                vid: attrs.vendor_id,
                pid: attrs.product_id,
                product,
                caps,
            });
        }
        unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
        results
    }

    pub(super) fn probe_hid_peripherals() -> Vec<PeripheralBatteryInfo> {
        let endpoints = enumerate_hid_endpoints();
        let custom_rules = load_custom_rules();
        let mut found = Vec::new();
        let mut claimed_keys = std::collections::HashSet::<String>::new();

        for ep in &endpoints {
            // 1. User-defined JSON protocol rules (takes priority for custom RK / niche models).
            for rule in &custom_rules {
                if ep.vid != rule.vid || rule.pid.is_some_and(|p| p != ep.pid) {
                    continue;
                }
                if rule.usage_page.is_some_and(|up| up != ep.caps.usage_page)
                    || rule.usage.is_some_and(|u| u != ep.caps.usage)
                {
                    continue;
                }
                let id = format!("hid:{:04x}:{:04x}:custom", ep.vid, ep.pid);
                if claimed_keys.contains(&id) {
                    continue;
                }
                if let Some((pct, charging)) = probe_custom_rule(ep, rule) {
                    let info = PeripheralBatteryInfo {
                        id: id.clone(),
                        name: if ep.product.is_empty() {
                            rule.name.clone()
                        } else {
                            ep.product.clone()
                        },
                        brand: rule.brand.clone(),
                        transport: PeripheralTransport::Wireless24G,
                        kind: rule.kind,
                        battery_percent: pct,
                        charging,
                    };
                    cache_reading(&info);
                    claimed_keys.insert(id);
                    found.push(info);
                }
            }

            // 2. Inphic ZHEN / KP 8K (1D57:FA65, usage 0xFF00/0x0001, passive report 0x03).
            if ep.vid == 0x1D57
                && ep.pid == 0xFA65
                && ep.caps.usage_page == 0xFF00
                && ep.caps.usage == 0x0001
                && ep.caps.input_report_byte_length >= 5
            {
                let id = "hid:1d57:fa65".to_owned();
                if claimed_keys.insert(id.clone()) {
                    if let Some(info) = probe_inphic_zhen(ep, &id) {
                        found.push(info);
                    }
                }
                continue;
            }

            // 3. New IN9 / A9 revisions use MI_02's 33-byte input/output collection.
            if let Some(transport) = in9_transport(ep.vid, ep.pid).filter(|_| ep.pid != 0x5B2F) {
                if ep.caps.input_report_byte_length == 33
                    && ep.caps.output_report_byte_length == 33
                    && String::from_utf16_lossy(&ep.path)
                        .to_ascii_lowercase()
                        .contains("&mi_02")
                {
                    let id = format!("hid:{:04x}:{:04x}", ep.vid, ep.pid);
                    if !claimed_keys.contains(&id) {
                        if let Some(info) = probe_in9_input_output(ep, &id, transport) {
                            claimed_keys.insert(id);
                            found.push(info);
                        }
                    }
                }
                continue;
            }

            // Legacy IN9 (248A:5B2F, usage 0xFF00/0x0001, 33-byte feature 0x0C).
            if ep.vid == 0x248A
                && ep.pid == 0x5B2F
                && ep.caps.usage_page == 0xFF00
                && ep.caps.usage == 0x0001
                && ep.caps.feature_report_byte_length == 33
            {
                let id = "hid:248a:5b2f".to_owned();
                if claimed_keys.insert(id.clone()) {
                    if let Some(info) = probe_inphic_in9(ep, &id) {
                        found.push(info);
                    }
                }
                continue;
            }

            // 4. Royal Kludge (RK) & VGN V98 Pro (320F / 258A Evision/Telink 0x1A protocol).
            if matches!(ep.vid, 0x320F | 0x258A)
                && ep.caps.usage_page >= 0xFF00
                && ep.caps.output_report_byte_length >= 8
                && ep.caps.input_report_byte_length >= 10
            {
                let id = format!("hid:{:04x}:{:04x}", ep.vid, ep.pid);
                if claimed_keys.insert(id.clone()) {
                    if let Some(info) = probe_evision_0x1a(ep, &id) {
                        found.push(info);
                    }
                }
                continue;
            }

            // 5. Logitech HID++ 2.0 (046D, usage page 0xFF00, short 7B or long 20B).
            if ep.vid == 0x046D
                && ep.caps.usage_page == 0xFF00
                && (ep.caps.output_report_byte_length == 20
                    || ep.caps.output_report_byte_length == 7)
            {
                let id = format!(
                    "hid:046d:{:04x}:{}",
                    ep.pid, ep.caps.output_report_byte_length
                );
                if claimed_keys.insert(id.clone()) {
                    for info in probe_logitech_hidpp(ep) {
                        found.push(info);
                    }
                }
                continue;
            }

            // 6. Razer 90-byte Feature Report (1532, feature_report_byte_length == 91).
            if ep.vid == 0x1532 && ep.caps.feature_report_byte_length == 91 {
                let id = format!("hid:1532:{:04x}", ep.pid);
                if claimed_keys.insert(id.clone()) {
                    if let Some(info) = probe_razer(ep, &id) {
                        found.push(info);
                    }
                }
                continue;
            }
        }

        found
    }

    fn probe_custom_rule(
        ep: &HidEndpoint,
        rule: &CustomProtocolRule,
    ) -> Option<(u8, ChargingState)> {
        match rule.mode.as_str() {
            "feature" => {
                let len =
                    usize::from(ep.caps.feature_report_byte_length).max(rule.percent_offset + 1);
                let access = if rule.query_bytes.is_empty() {
                    FILE_GENERIC_READ.0
                } else {
                    (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0
                };
                let handle = open_hid(&ep.path, access)?;
                if !rule.query_bytes.is_empty() {
                    let mut req = vec![0u8; len];
                    req[0] = rule.report_id;
                    for (i, &b) in rule.query_bytes.iter().take(len).enumerate() {
                        req[i] = b;
                    }
                    unsafe { HidD_SetFeature(handle.0, req.as_ptr().cast(), len as u32) };
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                let mut resp = vec![0u8; len];
                resp[0] = rule.report_id;
                if unsafe { HidD_GetFeature(handle.0, resp.as_mut_ptr().cast(), len as u32) } == 0 {
                    return None;
                }
                parse_custom_rule_frame(rule, &resp)
            }
            "passive_input" => {
                let len =
                    usize::from(ep.caps.input_report_byte_length).max(rule.percent_offset + 1);
                let handle = open_hid(&ep.path, FILE_GENERIC_READ.0)?;
                let mut resp = vec![0u8; len];
                resp[0] = rule.report_id;
                if unsafe { HidD_GetInputReport(handle.0, resp.as_mut_ptr().cast(), len as u32) }
                    == 0
                {
                    return None;
                }
                parse_custom_rule_frame(rule, &resp)
            }
            _ => None,
        }
    }

    fn probe_inphic_zhen(ep: &HidEndpoint, id: &str) -> Option<PeripheralBatteryInfo> {
        let len = usize::from(ep.caps.input_report_byte_length).max(5);
        let handle = open_hid(&ep.path, FILE_GENERIC_READ.0)?;
        let mut buf = vec![0u8; len];
        buf[0] = 0x03;
        if unsafe { HidD_GetInputReport(handle.0, buf.as_mut_ptr().cast(), len as u32) } != 0 {
            if let Some((pct, charging)) = parse_inphic_zhen_report(&buf) {
                let info = PeripheralBatteryInfo {
                    id: id.to_owned(),
                    name: if ep.product.is_empty() {
                        "Inphic KP 8K".into()
                    } else {
                        ep.product.clone()
                    },
                    brand: "Inphic".into(),
                    transport: PeripheralTransport::Wireless24G,
                    kind: PeripheralKind::Mouse,
                    battery_percent: pct,
                    charging,
                };
                cache_reading(&info);
                return Some(info);
            }
        }
        cached_reading(id)
    }

    struct In9Io {
        device: OwnedHandle,
        event: OwnedHandle,
        request: std::cell::UnsafeCell<OVERLAPPED>,
        report: std::cell::UnsafeCell<[u8; 33]>,
        pending: bool,
    }

    // The native handles are process-wide. The mutex serializes callers, and pending buffers
    // stay in the same heap allocation until the kernel has signaled completion.
    unsafe impl Send for In9Io {}
    static IN9_IO: Mutex<Option<Box<In9Io>>> = Mutex::new(None);

    impl In9Io {
        fn open(ep: &HidEndpoint) -> Option<Box<Self>> {
            let device = open_shared_hid(
                &ep.path,
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_FLAG_OVERLAPPED,
            )?;
            let event =
                OwnedHandle(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?);
            Some(Box::new(Self {
                device,
                request: OVERLAPPED {
                    hEvent: event.0,
                    ..Default::default()
                }
                .into(),
                event,
                report: in9_query().into(),
                pending: false,
            }))
        }

        fn transfer(&mut self, write: bool, deadline: Instant) -> Option<()> {
            if Instant::now() >= deadline {
                return None;
            }
            unsafe {
                ResetEvent(self.event.0).ok()?;
                *self.request.get() = OVERLAPPED {
                    hEvent: self.event.0,
                    ..Default::default()
                };
                let result = if write {
                    WriteFile(
                        self.device.0,
                        Some(&*self.report.get()),
                        None,
                        Some(self.request.get()),
                    )
                } else {
                    ReadFile(
                        self.device.0,
                        Some(&mut *self.report.get()),
                        None,
                        Some(self.request.get()),
                    )
                };
                if let Err(error) = result {
                    if error.code() != ERROR_IO_PENDING.to_hresult() {
                        return None;
                    }
                    let timeout = deadline.saturating_duration_since(Instant::now());
                    if WaitForSingleObject(self.event.0, timeout.as_millis() as u32)
                        != WAIT_OBJECT_0
                    {
                        let _ = CancelIo(self.device.0);
                        self.pending = true;
                        return None;
                    }
                }
                let mut count = 0;
                GetOverlappedResult(self.device.0, self.request.get(), &mut count, false).ok()?;
                (count == 33).then_some(())
            }
        }
    }

    fn query_in9(ep: &HidEndpoint) -> Option<In9Snapshot> {
        let mut pending = IN9_IO.try_lock().ok()?;
        if let Some(previous) = &*pending {
            if unsafe { WaitForSingleObject(previous.event.0, 0) } != WAIT_OBJECT_0 {
                return None;
            }
            *pending = None;
        }
        let mut io = In9Io::open(ep)?;
        let deadline = Instant::now() + Duration::from_millis(250);
        let result = (|| {
            io.transfer(true, deadline)?;
            loop {
                io.transfer(false, deadline)?;
                // Transfer completed before inspecting the kernel's buffer.
                if let Some(snapshot) = parse_in9_snapshot(io.report.get_mut()) {
                    return Some(snapshot);
                }
            }
        })();
        if io.pending {
            *pending = Some(io);
        }
        result
    }

    fn probe_in9_input_output(
        ep: &HidEndpoint,
        id: &str,
        transport: PeripheralTransport,
    ) -> Option<PeripheralBatteryInfo> {
        match query_in9(ep) {
            Some(In9Snapshot::Online(battery_percent, charging)) => {
                let info = PeripheralBatteryInfo {
                    id: id.into(),
                    name: in9_name(&ep.product).into(),
                    brand: "Inphic".into(),
                    transport,
                    kind: PeripheralKind::Mouse,
                    battery_percent,
                    charging,
                };
                cache_reading(&info);
                Some(info)
            }
            Some(In9Snapshot::Offline) => {
                if let Ok(mut map) = LAST_GOOD_CACHE.get_or_init(Default::default).lock() {
                    map.remove(id);
                }
                None
            }
            None => cached_reading(id),
        }
    }

    fn probe_inphic_in9(ep: &HidEndpoint, id: &str) -> Option<PeripheralBatteryInfo> {
        let Some(handle) = open_hid(&ep.path, (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0) else {
            return cached_reading(id);
        };
        let seq = IN9_SEQ.fetch_add(1, Ordering::Relaxed);
        let req = build_inphic_in9_refresh_report(seq);
        if unsafe { HidD_SetFeature(handle.0, req.as_ptr().cast(), req.len() as u32) } != 0 {
            std::thread::sleep(std::time::Duration::from_millis(35));
        }
        let mut resp = [0u8; 33];
        resp[0] = 0x0C;
        if unsafe { HidD_GetFeature(handle.0, resp.as_mut_ptr().cast(), resp.len() as u32) } != 0 {
            if let Some((pct, charging)) = parse_inphic_in9_feature(&resp) {
                let info = PeripheralBatteryInfo {
                    id: id.to_owned(),
                    name: in9_name(&ep.product).into(),
                    brand: "Inphic".into(),
                    transport: PeripheralTransport::Wireless24G,
                    kind: PeripheralKind::Mouse,
                    battery_percent: pct,
                    charging,
                };
                cache_reading(&info);
                return Some(info);
            }
        }
        cached_reading(id)
    }

    fn probe_evision_0x1a(ep: &HidEndpoint, id: &str) -> Option<PeripheralBatteryInfo> {
        let handle = open_hid(&ep.path, (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0)?;
        let out_len = usize::from(ep.caps.output_report_byte_length).max(8);
        let in_len = usize::from(ep.caps.input_report_byte_length).max(16);
        let query = build_evision_0x1a_query(out_len);
        let mut written = 0u32;
        if unsafe { WriteFile(handle.0, Some(&query), Some(&mut written), None) }.is_err() {
            return cached_reading(id);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        let mut resp = vec![0u8; in_len];
        resp[0] = 0x04;
        if unsafe { HidD_GetInputReport(handle.0, resp.as_mut_ptr().cast(), in_len as u32) } != 0 {
            if let Some((pct, charging)) = parse_evision_0x1a_response(&resp) {
                let name = if ep.product.is_empty() {
                    if ep.vid == 0x320F && ep.pid == 0x5088 {
                        "VGN V98 Pro".into()
                    } else {
                        "RK 2.4G Keyboard".into()
                    }
                } else {
                    ep.product.clone()
                };
                let info = PeripheralBatteryInfo {
                    id: id.to_owned(),
                    brand: infer_brand(&name, Some(ep.vid)),
                    kind: infer_peripheral_kind(&name, "keyboard"),
                    name,
                    transport: PeripheralTransport::Wireless24G,
                    battery_percent: pct,
                    charging,
                };
                cache_reading(&info);
                return Some(info);
            }
        }
        cached_reading(id)
    }

    fn probe_razer(ep: &HidEndpoint, id: &str) -> Option<PeripheralBatteryInfo> {
        let handle = open_hid(&ep.path, (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0)?;
        let req = build_razer_feature_report(0x1F, 0x80);
        if unsafe { HidD_SetFeature(handle.0, req.as_ptr().cast(), req.len() as u32) } == 0 {
            return cached_reading(id);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut resp = [0u8; 91];
        if unsafe { HidD_GetFeature(handle.0, resp.as_mut_ptr().cast(), resp.len() as u32) } == 0 {
            return cached_reading(id);
        }
        let pct = parse_razer_battery_response(&resp, true)?;
        let mut charging = ChargingState::Unknown;
        let charge_req = build_razer_feature_report(0x1F, 0x84);
        if unsafe {
            HidD_SetFeature(
                handle.0,
                charge_req.as_ptr().cast(),
                charge_req.len() as u32,
            )
        } != 0
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let mut charge_resp = [0u8; 91];
            if unsafe {
                HidD_GetFeature(
                    handle.0,
                    charge_resp.as_mut_ptr().cast(),
                    charge_resp.len() as u32,
                )
            } != 0
                && charge_resp[1] == 0x02
            {
                charging = if charge_resp[10] != 0 {
                    if pct >= 100 {
                        ChargingState::Full
                    } else {
                        ChargingState::Charging
                    }
                } else {
                    ChargingState::Discharging
                };
            }
        }
        let name = if ep.product.is_empty() {
            "Razer Wireless".into()
        } else {
            ep.product.clone()
        };
        let info = PeripheralBatteryInfo {
            id: id.to_owned(),
            brand: "Razer".into(),
            kind: infer_peripheral_kind(&name, "mouse"),
            name,
            transport: PeripheralTransport::Wireless24G,
            battery_percent: pct,
            charging,
        };
        cache_reading(&info);
        Some(info)
    }

    fn overlapped_hid_write(handle: HANDLE, event: HANDLE, buf: &[u8], timeout_ms: u32) -> bool {
        unsafe {
            if ResetEvent(event).is_err() {
                return false;
            }
            // Heap-allocate OVERLAPPED + buffer copy so if a buggy HID driver ignores CancelIo,
            // we can bound the wait without risking stack UAF or deadlocking PROBE_INFLIGHT.
            let mut ov = Box::new(OVERLAPPED {
                hEvent: event,
                ..Default::default()
            });
            let data = buf.to_vec().into_boxed_slice();
            if let Err(error) = WriteFile(handle, Some(&data), None, Some(&mut *ov)) {
                if error.code() != ERROR_IO_PENDING.to_hresult() {
                    return false;
                }
                if WaitForSingleObject(event, timeout_ms) != WAIT_OBJECT_0 {
                    let _ = CancelIo(handle);
                    if WaitForSingleObject(event, 350) != WAIT_OBJECT_0 {
                        std::mem::forget(ov);
                        std::mem::forget(data);
                        return false;
                    }
                    let mut ignored = 0u32;
                    let _ = GetOverlappedResult(handle, &*ov, &mut ignored, false);
                    return false;
                }
            }
            let mut written = 0u32;
            GetOverlappedResult(handle, &*ov, &mut written, false).is_ok() && written > 0
        }
    }

    fn overlapped_hid_read(handle: HANDLE, event: HANDLE, buf: &mut [u8], timeout_ms: u32) -> u32 {
        unsafe {
            if ResetEvent(event).is_err() {
                return 0;
            }
            let mut ov = Box::new(OVERLAPPED {
                hEvent: event,
                ..Default::default()
            });
            let mut staging = vec![0u8; buf.len()].into_boxed_slice();
            if let Err(error) = ReadFile(handle, Some(&mut staging), None, Some(&mut *ov)) {
                if error.code() != ERROR_IO_PENDING.to_hresult() {
                    return 0;
                }
                if WaitForSingleObject(event, timeout_ms) != WAIT_OBJECT_0 {
                    let _ = CancelIo(handle);
                    if WaitForSingleObject(event, 350) != WAIT_OBJECT_0 {
                        std::mem::forget(ov);
                        std::mem::forget(staging);
                        return 0;
                    }
                    let mut ignored = 0u32;
                    let _ = GetOverlappedResult(handle, &*ov, &mut ignored, false);
                    return 0;
                }
            }
            let mut read = 0u32;
            if GetOverlappedResult(handle, &*ov, &mut read, false).is_ok() {
                let n = (read as usize).min(buf.len());
                buf[..n].copy_from_slice(&staging[..n]);
                n as u32
            } else {
                0
            }
        }
    }

    fn probe_logitech_hidpp(ep: &HidEndpoint) -> Vec<PeripheralBatteryInfo> {
        let mut out = Vec::new();
        let Some(handle) = open_shared_hid(
            &ep.path,
            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
            FILE_FLAG_OVERLAPPED,
        ) else {
            return out;
        };
        let Ok(event_raw) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
            return out;
        };
        let event = OwnedHandle(event_raw);
        let long = ep.caps.output_report_byte_length >= 20;
        let in_len = usize::from(ep.caps.input_report_byte_length).max(if long { 20 } else { 7 });
        let sw_id = 0x0A;
        const HIDPP_TIMEOUT_MS: u32 = 220;
        // Probe direct device (0xFF) plus receiver slots 1..=2 with bounded overlapped I/O so
        // sleeping or absent slots never hang the telemetry worker.
        for dev_idx in [0xFFu8, 0x01, 0x02] {
            for (feat_hi, feat_lo, func, unified) in [
                (0x10u8, 0x04u8, 1u8, true),  // Unified Battery (0x1004)
                (0x10u8, 0x00u8, 0u8, false), // Battery Status (0x1000)
            ] {
                let root_req =
                    build_hidpp_request(long, dev_idx, 0x00, 0x00, sw_id, &[feat_hi, feat_lo]);
                if !overlapped_hid_write(handle.0, event.0, &root_req, HIDPP_TIMEOUT_MS) {
                    break;
                }
                let mut root_resp = vec![0u8; in_len];
                let read = overlapped_hid_read(handle.0, event.0, &mut root_resp, HIDPP_TIMEOUT_MS);
                if read < 5 {
                    continue;
                }
                let Some(feat_idx) = parse_hidpp_feature_index(&root_resp, dev_idx) else {
                    continue;
                };
                let bat_req = build_hidpp_request(long, dev_idx, feat_idx, func, sw_id, &[]);
                if !overlapped_hid_write(handle.0, event.0, &bat_req, HIDPP_TIMEOUT_MS) {
                    continue;
                }
                let mut bat_resp = vec![0u8; in_len];
                let read = overlapped_hid_read(handle.0, event.0, &mut bat_resp, HIDPP_TIMEOUT_MS);
                if read < 7 {
                    continue;
                }
                let parsed = if unified {
                    parse_hidpp_unified_battery(&bat_resp, dev_idx, feat_idx)
                } else {
                    parse_hidpp_battery_status(&bat_resp, dev_idx, feat_idx)
                };
                if let Some((pct, charging)) = parsed {
                    let name = if ep.product.is_empty() {
                        format!("Logitech 2.4G #{dev_idx:02X}")
                    } else {
                        ep.product.clone()
                    };
                    let info = PeripheralBatteryInfo {
                        id: format!("hid:046d:{:04x}:{dev_idx:02x}", ep.pid),
                        brand: "Logitech".into(),
                        kind: infer_peripheral_kind(&name, "mouse"),
                        name,
                        transport: PeripheralTransport::Wireless24G,
                        battery_percent: pct,
                        charging,
                    };
                    cache_reading(&info);
                    out.push(info);
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inphic_zhen_passive_frames_and_rejects_invalid() {
        assert_eq!(
            parse_inphic_zhen_report(&[0x03, 0x76, 0x41, 0x01, 0x55]),
            Some((85, ChargingState::Discharging))
        );
        assert_eq!(
            parse_inphic_zhen_report(&[0x03, 0x76, 0x41, 0x03, 0x54]),
            Some((84, ChargingState::Charging))
        );
        assert_eq!(
            parse_inphic_zhen_report(&[0x76, 0x41, 0x03, 100]),
            Some((100, ChargingState::Full))
        );
        assert_eq!(
            parse_inphic_zhen_report(&[0x03, 0x76, 0x41, 0x01, 105]),
            None
        );
        assert_eq!(
            parse_inphic_zhen_report(&[0x03, 0x00, 0x00, 0x01, 50]),
            None
        );
    }

    #[test]
    fn builds_inphic_in9_incrementing_refresh_and_parses_snapshot() {
        let r1 = build_inphic_in9_refresh_report(1);
        let r2 = build_inphic_in9_refresh_report(2);
        let r256 = build_inphic_in9_refresh_report(256);
        assert_eq!(&r1[..5], &[0x0C, 0x01, 0x20, 0x00, 0x01]);
        assert_eq!(r2[4], 0x02);
        assert_eq!(r256[4], 0x01); // skips 0 cleanly

        // Real-hardware verified sample from vigil-watt inphic.md (0x51 = 81%, discharging)
        let sample = [
            0x0C, 0x01, 0x20, 0x00, 0x01, 0x01, 0x10, 0x00, 0x4D, 0x39, 0x30, 0x39, 0x34, 0x01,
            0x00, 0x25, 0x14, 0xFF, 0x51, 0x00, 0xFF, 0x01, 0x00, 0x00, 0xB7, 0xB7, 0x62, 0x38,
            0xFF, 0xC7, 0x67, 0x09, 0x6D,
        ];
        assert_eq!(
            parse_inphic_in9_feature(&sample),
            Some((81, ChargingState::Discharging))
        );
        let mut charging_sample = sample;
        charging_sample[19] = 0x01;
        assert_eq!(
            parse_inphic_in9_feature(&charging_sample),
            Some((81, ChargingState::Charging))
        );
        // Zero placeholder must be rejected
        let mut zero_sample = sample;
        zero_sample[18] = 0x00;
        assert_eq!(parse_inphic_in9_feature(&zero_sample), None);
    }

    #[test]
    fn builds_in9_report_and_classifies_receiver_and_wired_ids() {
        let mut expected = [0; 33];
        expected[1] = 0x10;
        assert_eq!(in9_query(), expected);
        assert_eq!(infer_brand("Wireless-Receiver", Some(0x249A)), "Inphic");
        assert_eq!(in9_name("Wireless-Receiver"), "Inphic IN9");
        assert_eq!(in9_name(""), "Inphic IN9");
        assert_eq!(in9_name("IN9 Gaming Mouse"), "IN9 Gaming Mouse");
        assert_eq!(
            in9_transport(0x249A, 0x5C2F),
            Some(PeripheralTransport::Wireless24G)
        );
        assert_eq!(
            in9_transport(0x248A, 0x5C2F),
            Some(PeripheralTransport::Wireless24G)
        );
        assert_eq!(
            in9_transport(0x248A, 0x5B2F),
            Some(PeripheralTransport::Wireless24G)
        );
        for pid in [0x5C2E, 0x5D2E, 0x5E2E] {
            assert_eq!(in9_transport(0x248A, pid), Some(PeripheralTransport::Wired));
        }
        assert_eq!(in9_transport(0x249A, 0x5C2E), None);
    }

    #[test]
    fn parses_in9_snapshots_and_rejects_stale_or_unrelated_reports() {
        // Captured from the local 249A:5C2F MI_02 receiver (M910, 0x55 = 85% battery, idle/normal).
        let mut frame = [
            0x00, 0x10, 0x00, 0x01, 0x0b, 0x4d, 0x39, 0x31, 0x30, 0x84, 0x01, 0x31, 0x01, 0x00,
            0x55, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0xf3,
        ];
        assert!(matches!(
            parse_in9_snapshot(&frame),
            Some(In9Snapshot::Online(85, ChargingState::Discharging))
        ));
        // Unpopulated / truly offline dongle reports both percent == 0 and online == 0.
        frame[14] = 0;
        frame[15] = 0;
        frame[32] = in9_checksum(&frame);
        assert!(matches!(
            parse_in9_snapshot(&frame),
            Some(In9Snapshot::Offline)
        ));
        for (percent, flag, state) in [
            (85, 0, ChargingState::Discharging),
            (75, 1, ChargingState::Charging),
            (100, 1, ChargingState::Full),
            (0, 0, ChargingState::Discharging),
        ] {
            frame[13..16].copy_from_slice(&[flag, percent, 1]);
            frame[32] = in9_checksum(&frame);
            assert!(
                matches!(parse_in9_snapshot(&frame), Some(In9Snapshot::Online(value, charging)) if value == percent && charging == state)
            );
        }
        frame[14] = 101;
        frame[32] = in9_checksum(&frame);
        assert!(parse_in9_snapshot(&frame).is_none());
        frame[14] = 100;
        assert!(parse_in9_snapshot(&frame).is_none()); // Bad checksum
        frame[1] = 0xc0;
        frame[32] = in9_checksum(&frame);
        assert!(parse_in9_snapshot(&frame).is_none()); // Unsolicited notification
    }

    #[test]
    fn parses_rk_and_vgn_evision_0x1a_frames() {
        let q = build_evision_0x1a_query(16);
        assert_eq!(&q[..5], &[0x04, 0x00, 0x00, 0x1A, 0x06]);
        let resp = [0x04, 0x00, 0x00, 0x1A, 0x06, 0x00, 0x00, 0x00, 74, 1, 0];
        assert_eq!(
            parse_evision_0x1a_response(&resp),
            Some((74, ChargingState::Charging))
        );
        let discharging = [0x04, 0x00, 0x00, 0x1A, 0x06, 0x00, 0x00, 0x00, 62, 0, 0];
        assert_eq!(
            parse_evision_0x1a_response(&discharging),
            Some((62, ChargingState::Discharging))
        );
    }

    #[test]
    fn builds_razer_xor_checksum_and_decodes_scaled_battery() {
        let req = build_razer_feature_report(0x1F, 0x80);
        // XOR of payload bytes [2..=87] (buffer [3..=88]): 0x02 ^ 0x07 ^ 0x80 = 0x85
        assert_eq!(req[89], 0x85);
        let mut resp = [0u8; 91];
        resp[1] = 0x02;
        resp[10] = 0xFF;
        assert_eq!(parse_razer_battery_response(&resp, true), Some(100));
        resp[10] = 161;
        assert_eq!(parse_razer_battery_response(&resp, true), Some(63));
    }

    #[test]
    fn parses_logitech_hidpp_unified_battery_and_kind_classification() {
        let req = build_hidpp_request(true, 0x01, 0x05, 0x01, 0x0A, &[]);
        assert_eq!(req.len(), 20);
        assert_eq!(&req[..4], &[0x11, 0x01, 0x05, 0x1A]);
        let root_resp = [0x11, 0x01, 0x00, 0x0A, 0x05, 0x00, 0x00];
        assert_eq!(parse_hidpp_feature_index(&root_resp, 0x01), Some(5));
        let bat_resp = [0x11, 0x01, 0x05, 0x1A, 90, 85, 0x01];
        assert_eq!(
            parse_hidpp_unified_battery(&bat_resp, 0x01, 0x05),
            Some((90, ChargingState::Charging))
        );

        assert_eq!(
            infer_peripheral_kind("OnePlus Buds Pro 3", ""),
            PeripheralKind::Headset
        );
        assert_eq!(
            infer_peripheral_kind("RK R75 Pro 2.4G", ""),
            PeripheralKind::Keyboard
        );
        assert_eq!(
            infer_peripheral_kind("Inphic IN9", ""),
            PeripheralKind::Mouse
        );
        assert_eq!(infer_brand("OnePlus Buds 3", None), "OnePlus");
    }

    #[test]
    fn custom_protocol_rule_parses_arbitrary_vendor_frames() {
        let rule = CustomProtocolRule {
            name: "RK M75".into(),
            brand: "RK".into(),
            vid: 0x258A,
            pid: Some(0x320F),
            usage_page: Some(0xFF00),
            usage: None,
            kind: PeripheralKind::Keyboard,
            mode: "feature".into(),
            report_id: 0x05,
            query_bytes: vec![0x05, 0x1A],
            match_offset: Some(1),
            match_byte: Some(0x1A),
            percent_offset: 4,
            scale_255: false,
            charging_offset: Some(5),
            charging_value: Some(1),
        };
        assert_eq!(
            parse_custom_rule_frame(&rule, &[0x05, 0x1A, 0x00, 0x00, 78, 1]),
            Some((78, ChargingState::Charging))
        );
    }
}
