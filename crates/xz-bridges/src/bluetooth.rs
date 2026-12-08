use xz_core::{BluetoothBatteryInfo, ChargingState, PeripheralBatteryInfo, PeripheralTransport};

pub fn probe_bluetooth_batteries() -> Vec<BluetoothBatteryInfo> {
    probe_bluetooth_peripherals()
        .into_iter()
        .map(|p| BluetoothBatteryInfo {
            name: p.name,
            battery_percent: p.battery_percent,
        })
        .collect()
}

/// Probes connected Bluetooth Classic (HFP `DEVPKEY_Device_BatteryLevel`) and BLE devices
/// (e.g. OnePlus Buds, AirPods, Sony, mice/keyboards) and returns unified peripheral entries.
pub fn probe_bluetooth_peripherals() -> Vec<PeripheralBatteryInfo> {
    #[cfg(windows)]
    return native::probe();
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(any(windows, test))]
fn battery_info(
    name: &str,
    connected: Option<u32>,
    battery: Option<u32>,
) -> Option<BluetoothBatteryInfo> {
    let name = name.trim();
    let battery_percent = battery.filter(|&level| level <= 100)? as u8;
    (connected == Some(1) && !name.is_empty()).then(|| BluetoothBatteryInfo {
        name: name.to_owned(),
        battery_percent,
    })
}

/// Extracts the 12-hex Bluetooth MAC address from a Windows PnP `BTHENUM\` or `BTHLE\`
/// instance ID (avoiding matching the 12-hex Bluetooth SIG base UUID `00805F9B34FB`).
#[cfg(any(windows, test))]
fn extract_bt_mac(instance_id: &str) -> Option<String> {
    let upper = instance_id.to_ascii_uppercase();
    for marker in ["&BLUETOOTHDEVICE_", "&DEV_", "&"] {
        let mut rest = upper.as_str();
        while let Some(pos) = rest.find(marker) {
            let after = &rest[pos + marker.len()..];
            let candidate: String = after
                .chars()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            if candidate.len() >= 12 {
                let mac = &candidate[..12];
                if mac != "00805F9B34FB" {
                    return Some(mac.to_owned());
                }
            }
            rest = after;
        }
    }
    None
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        peripherals::{infer_brand, infer_peripheral_kind},
        registry::ReadKey,
    };
    use std::{collections::HashMap, ffi::c_void, mem::size_of, ptr};
    use windows::{
        core::{w, GUID},
        Win32::System::Registry::HKEY_LOCAL_MACHINE,
    };

    const DIGCF_PRESENT: u32 = 0x0000_0002;
    const DIGCF_ALLCLASSES: u32 = 0x0000_0004;
    const DEVPROP_TYPE_BYTE: u32 = 0x0000_0003;
    const DEVPROP_TYPE_UINT16: u32 = 0x0000_0005;
    const DEVPROP_TYPE_UINT32: u32 = 0x0000_0007;
    const DEVPROP_TYPE_STRING: u32 = 0x0000_0012;
    const DEVPROP_TYPE_STRING_LIST: u32 = 0x0000_2012;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DevPropKey {
        fmtid: GUID,
        pid: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SpDevinfoData {
        cb_size: u32,
        class_guid: GUID,
        dev_inst: u32,
        reserved: usize,
    }

    // DEVPKEY_Device_BatteryLevel = {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2
    const DEVPKEY_BATTERY_LEVEL: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
        pid: 2,
    };
    // DEVPKEY_Device_FriendlyName = {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 14
    const DEVPKEY_FRIENDLY_NAME: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 14,
    };
    // DEVPKEY_Device_BusReportedDeviceDesc = {540B947E-8B40-45BC-A8A2-6A0B894CBDA2}, 4
    const DEVPKEY_BUS_DESC: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x540B947E_8B40_45BC_A8A2_6A0B894CBDA2),
        pid: 4,
    };
    // DEVPKEY_DeviceDisplay_Category = {78C34FC8-104A-4ACA-9EA4-524D52996E57}, 90
    const DEVPKEY_CATEGORY: DevPropKey = DevPropKey {
        fmtid: GUID::from_u128(0x78C34FC8_104A_4ACA_9EA4_524D52996E57),
        pid: 90,
    };

    #[link(name = "setupapi", kind = "raw-dylib")]
    extern "system" {
        fn SetupDiGetClassDevsW(
            class_guid: *const GUID,
            enumerator: *const u16,
            hwnd_parent: *mut c_void,
            flags: u32,
        ) -> isize;
        fn SetupDiEnumDeviceInfo(
            dev_info_set: isize,
            member_index: u32,
            dev_info_data: *mut SpDevinfoData,
        ) -> i32;
        fn SetupDiGetDeviceInstanceIdW(
            dev_info_set: isize,
            dev_info_data: *const SpDevinfoData,
            device_instance_id: *mut u16,
            device_instance_id_size: u32,
            required_size: *mut u32,
        ) -> i32;
        fn SetupDiGetDevicePropertyW(
            dev_info_set: isize,
            dev_info_data: *const SpDevinfoData,
            property_key: *const DevPropKey,
            property_type: *mut u32,
            property_buffer: *mut u8,
            property_buffer_size: u32,
            required_size: *mut u32,
            flags: u32,
        ) -> i32;
        fn SetupDiDestroyDeviceInfoList(dev_info_set: isize) -> i32;
    }

    fn read_prop_string(dev_info: isize, data: &SpDevinfoData, key: &DevPropKey) -> Option<String> {
        let mut prop_type = 0u32;
        let mut buf = [0u8; 512];
        let mut required = 0u32;
        let ok = unsafe {
            SetupDiGetDevicePropertyW(
                dev_info,
                data,
                key,
                &mut prop_type,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut required,
                0,
            )
        };
        if ok == 0
            || required < 2
            || !matches!(prop_type, DEVPROP_TYPE_STRING | DEVPROP_TYPE_STRING_LIST)
        {
            return None;
        }
        let len = (required as usize).min(buf.len()) / 2;
        let wide: Vec<u16> = buf[..len * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16_lossy(&wide);
        let cleaned = text.replace('\0', " ").trim().to_owned();
        (!cleaned.is_empty()).then_some(cleaned)
    }

    fn read_prop_battery(dev_info: isize, data: &SpDevinfoData) -> Option<u8> {
        let mut prop_type = 0u32;
        let mut buf = [0u8; 8];
        let mut required = 0u32;
        let ok = unsafe {
            SetupDiGetDevicePropertyW(
                dev_info,
                data,
                &DEVPKEY_BATTERY_LEVEL,
                &mut prop_type,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut required,
                0,
            )
        };
        if ok == 0 || required == 0 {
            return None;
        }
        let raw = match prop_type {
            DEVPROP_TYPE_BYTE => u32::from(buf[0]),
            DEVPROP_TYPE_UINT16 if required >= 2 => u32::from(u16::from_le_bytes([buf[0], buf[1]])),
            DEVPROP_TYPE_UINT32 if required >= 4 => {
                u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])
            }
            _ => return None,
        };
        (raw <= 100).then_some(raw as u8)
    }

    /// Reads HFP / Classic & BLE battery directly from Windows PnP `DEVPKEY_Device_BatteryLevel`
    /// (supports OnePlus Buds, AirPods, Sony, Bose, and Windows 11 Bluetooth peripherals).
    fn probe_pnp_devnodes() -> Vec<PeripheralBatteryInfo> {
        #[derive(Default)]
        struct Entry {
            name: String,
            category: String,
            battery: Option<u8>,
        }
        let mut by_mac: HashMap<String, Entry> = HashMap::new();
        for enumerator in [w!("BTHENUM"), w!("BTHLE")] {
            let dev_info = unsafe {
                SetupDiGetClassDevsW(
                    ptr::null(),
                    enumerator.as_ptr(),
                    ptr::null_mut(),
                    DIGCF_PRESENT | DIGCF_ALLCLASSES,
                )
            };
            if dev_info == -1 || dev_info == 0 {
                continue;
            }
            let mut idx = 0u32;
            loop {
                let mut data = SpDevinfoData {
                    cb_size: size_of::<SpDevinfoData>() as u32,
                    ..Default::default()
                };
                if unsafe { SetupDiEnumDeviceInfo(dev_info, idx, &mut data) } == 0 {
                    break;
                }
                idx += 1;
                let mut id_buf = [0u16; 260];
                if unsafe {
                    SetupDiGetDeviceInstanceIdW(
                        dev_info,
                        &data,
                        id_buf.as_mut_ptr(),
                        id_buf.len() as u32,
                        ptr::null_mut(),
                    )
                } == 0
                {
                    continue;
                }
                let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
                let inst_id = String::from_utf16_lossy(&id_buf[..end]);
                let Some(mac) = extract_bt_mac(&inst_id) else {
                    continue;
                };
                let entry = by_mac.entry(mac).or_default();
                if let Some(pct) = read_prop_battery(dev_info, &data) {
                    entry.battery = Some(pct);
                }
                if let Some(cat) = read_prop_string(dev_info, &data, &DEVPKEY_CATEGORY) {
                    if !entry.category.contains(&cat) {
                        entry.category.push(' ');
                        entry.category.push_str(&cat);
                    }
                }
                if let Some(name) = read_prop_string(dev_info, &data, &DEVPKEY_FRIENDLY_NAME)
                    .or_else(|| read_prop_string(dev_info, &data, &DEVPKEY_BUS_DESC))
                {
                    let generic = name.contains("Hands-Free")
                        || name.contains("Avrcp")
                        || name.contains("Bluetooth Device");
                    if entry.name.is_empty() || (!generic && name.len() < entry.name.len() + 12) {
                        let cleaned = name
                            .replace(" Hands-Free AG Audio", "")
                            .replace(" Hands-Free", "")
                            .replace(" Stereo", "")
                            .trim()
                            .to_owned();
                        if !cleaned.is_empty() {
                            entry.name = cleaned;
                        }
                    }
                }
            }
            unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
        }

        by_mac
            .into_iter()
            .filter_map(|(mac, entry)| {
                let pct = entry.battery?;
                let name = if entry.name.is_empty() {
                    format!("Bluetooth {mac}")
                } else {
                    entry.name
                };
                Some(PeripheralBatteryInfo {
                    id: format!("bt:{mac}"),
                    brand: infer_brand(&name, None),
                    kind: infer_peripheral_kind(&name, &entry.category),
                    name,
                    transport: PeripheralTransport::Bluetooth,
                    battery_percent: pct,
                    charging: ChargingState::Unknown,
                })
            })
            .collect()
    }

    pub(super) fn probe() -> Vec<PeripheralBatteryInfo> {
        let mut devices = probe_pnp_devnodes();
        for path in [
            w!("SYSTEM\\CurrentControlSet\\Enum\\BTHLE"),
            w!("SYSTEM\\CurrentControlSet\\Enum\\BTHENUM"),
        ] {
            let Some(bus) = ReadKey::open(HKEY_LOCAL_MACHINE, path) else {
                continue;
            };
            for model in bus
                .children()
                .filter(|name| name.to_ascii_uppercase().starts_with("DEV_"))
            {
                let Some(model) = bus.child(&model) else {
                    continue;
                };
                for instance in model.children().filter_map(|name| model.child(&name)) {
                    let params = instance.child("Device Parameters");
                    let dword = |value| {
                        params
                            .as_ref()
                            .and_then(|p| p.dword(value))
                            .or_else(|| instance.dword(value))
                    };
                    let connected = dword(w!("IsConnected")).or_else(|| dword(w!("Connected")));
                    let battery =
                        dword(w!("BatteryLevel")).or_else(|| dword(w!("BatteryPercentage")));
                    let name = params
                        .as_ref()
                        .and_then(|p| p.string(w!("FriendlyName")))
                        .or_else(|| instance.string(w!("FriendlyName")));
                    if let Some(device) =
                        name.and_then(|name| battery_info(&name, connected, battery))
                    {
                        if !devices
                            .iter()
                            .any(|d| d.name.eq_ignore_ascii_case(&device.name))
                        {
                            let brand = infer_brand(&device.name, None);
                            let kind = infer_peripheral_kind(&device.name, "");
                            devices.push(PeripheralBatteryInfo {
                                id: format!("bt-reg:{}", device.name.to_ascii_lowercase()),
                                name: device.name,
                                brand,
                                transport: PeripheralTransport::Bluetooth,
                                kind,
                                battery_percent: device.battery_percent,
                                charging: ChargingState::Unknown,
                            });
                        }
                    }
                }
            }
        }
        devices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_connected_devices_with_valid_battery() {
        assert_eq!(
            battery_info(" Mouse ", Some(1), Some(0)),
            Some(BluetoothBatteryInfo {
                name: "Mouse".into(),
                battery_percent: 0
            })
        );
        assert_eq!(battery_info("Mouse", Some(0), Some(50)), None);
        assert_eq!(battery_info("Mouse", None, Some(50)), None);
        assert_eq!(battery_info("Mouse", Some(1), Some(255)), None);
        assert_eq!(battery_info("", Some(1), Some(50)), None);
    }

    #[test]
    fn extracts_bluetooth_mac_without_matching_sig_base_uuid() {
        assert_eq!(
            extract_bt_mac(
                r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_LOCALMFG&0002\7&1234&0&A4C1385B9E01_C00000000"
            ),
            Some("A4C1385B9E01".into())
        );
        assert_eq!(
            extract_bt_mac(r"BTHLE\DEV_88C9E8214A1F\8&12345&0&88C9E8214A1F"),
            Some("88C9E8214A1F".into())
        );
    }
}
