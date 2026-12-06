use xz_core::BluetoothBatteryInfo;

pub fn probe_bluetooth_batteries() -> Vec<BluetoothBatteryInfo> {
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

#[cfg(windows)]
mod native {
    use super::*;
    use crate::registry::ReadKey;
    use windows::{core::w, Win32::System::Registry::HKEY_LOCAL_MACHINE};

    pub(super) fn probe() -> Vec<BluetoothBatteryInfo> {
        let mut devices = Vec::new();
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
                        if !devices.contains(&device) {
                            devices.push(device);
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
}
