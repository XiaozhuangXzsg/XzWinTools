use xz_core::AudioDeviceKind;

pub fn classify_device_kind(name: &str) -> AudioDeviceKind {
    let name = name.to_ascii_lowercase();
    let contains = |keywords: &[&str]| keywords.iter().any(|keyword| name.contains(keyword));
    let tokens = || name.split(|c: char| !c.is_alphanumeric());
    if contains(&[
        "bluetooth",
        "hands-free",
        "hands free",
        "airpods",
        "sony",
        "bose",
    ]) || tokens().any(|token| matches!(token, "bth" | "tws"))
    {
        AudioDeviceKind::Bluetooth
    } else if contains(&["headphone", "headset", "耳机", "earphone"]) {
        AudioDeviceKind::Headphones
    } else if contains(&[
        "hdmi",
        "displayport",
        "display port",
        "monitor",
        "nvidia",
        "amd high definition",
    ]) || tokens().any(|token| token == "dp")
    {
        AudioDeviceKind::Display
    } else {
        AudioDeviceKind::Speaker
    }
}

#[cfg(windows)]
pub(crate) use native::RenderMeter;
#[cfg(windows)]
pub use native::{enumerate_audio_outputs, sample_render_audio_peak, set_default_audio_device};

#[cfg(windows)]
mod native {
    use super::classify_device_kind;
    use std::ffi::c_void;
    use windows::{
        core::{IUnknown, IUnknown_Vtbl, Interface, Result, GUID, HRESULT, PCWSTR},
        Win32::{
            Media::Audio::{
                eConsole, eRender, Endpoints::IAudioMeterInformation, IMMDevice,
                IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
            },
            System::{
                Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER},
                Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
            },
        },
    };
    use xz_core::AudioOutputDevice;

    fn enumerator() -> Result<IMMDeviceEnumerator> {
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
    }

    pub fn enumerate_audio_outputs() -> Result<Vec<AudioOutputDevice>> {
        let _apartment = crate::Apartment::enter()?;
        let devices = enumerator()?;
        let (default_id, endpoints, count) = unsafe {
            let default_id = devices
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .and_then(|device| endpoint_id(&device))
                .ok();
            let endpoints = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let count = endpoints.GetCount()?;
            (default_id, endpoints, count)
        };
        Ok((0..count)
            .filter_map(|index| unsafe { endpoints.Item(index) }.ok())
            .filter_map(|device| endpoint_id(&device).ok())
            .map(|id| {
                let name = friendly_name(&id).unwrap_or_else(|| "输出设备".into());
                AudioOutputDevice {
                    is_default: default_id.as_deref() == Some(id.as_str()),
                    kind: classify_device_kind(&name),
                    id,
                    name,
                }
            })
            .collect())
    }

    fn endpoint_id(device: &IMMDevice) -> Result<String> {
        unsafe {
            let id = device.GetId()?;
            let text = id.to_string();
            CoTaskMemFree(Some(id.0.cast()));
            text.map_err(Into::into)
        }
    }

    fn friendly_name(id: &str) -> Option<String> {
        let (_, tail) = id.rsplit_once('.')?;
        let path: Vec<u16> = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{tail}\Properties"
        )
        .encode_utf16()
        .chain(Some(0))
        .collect();
        for field in [
            "{a45c254e-df1c-4efd-8020-67d146a850e0},14",
            "{a45c254e-df1c-4efd-8020-67d146a850e0},2",
        ] {
            let field: Vec<u16> = field.encode_utf16().chain(Some(0)).collect();
            let mut buffer = [0u16; 1024];
            let mut bytes = size_of_val(&buffer) as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    PCWSTR(path.as_ptr()),
                    PCWSTR(field.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
            };
            if status.is_ok() {
                let end = buffer.iter().position(|&unit| unit == 0)?;
                if end != 0 {
                    return Some(String::from_utf16_lossy(&buffer[..end]));
                }
            }
        }
        None
    }

    const POLICY_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const VISTA_CLIENT: GUID = GUID::from_u128(0x294935ce_f637_4e7c_a41b_ab255460b862);

    #[repr(transparent)]
    #[derive(Clone)]
    struct PolicyConfig(IUnknown);

    unsafe impl Interface for PolicyConfig {
        type Vtable = PolicyVtable;
        const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    }

    #[repr(transparent)]
    #[derive(Clone)]
    struct VistaPolicyConfig(IUnknown);

    unsafe impl Interface for VistaPolicyConfig {
        type Vtable = VistaPolicyVtable;
        const IID: GUID = GUID::from_u128(0x568b9108_44bf_40b4_9006_86afe5b5a620);
    }

    type SetDefaultEndpoint = unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT;

    #[repr(C)]
    struct PolicyVtable {
        base: IUnknown_Vtbl,
        preceding_methods: [usize; 10],
        set_default_endpoint: Option<SetDefaultEndpoint>,
    }

    #[repr(C)]
    struct VistaPolicyVtable {
        base: IUnknown_Vtbl,
        // Vista lacks ResetDeviceFormat, so SetDefaultEndpoint is one slot earlier.
        preceding_methods: [usize; 9],
        set_default_endpoint: Option<SetDefaultEndpoint>,
    }

    pub fn set_default_audio_device(device_id: &str) -> bool {
        if device_id.is_empty() || device_id.contains('\0') {
            return false;
        }
        let Ok(_apartment) = crate::Apartment::enter() else {
            return false;
        };
        let id: Vec<u16> = device_id.encode_utf16().chain(Some(0)).collect();
        let id = PCWSTR(id.as_ptr());
        // Each vtable is tied to the IID requested by CoCreateInstance. The owned
        // interface keeps both the object and its vtable alive during the calls.
        unsafe {
            if let Ok(policy) =
                CoCreateInstance::<_, PolicyConfig>(&POLICY_CLIENT, None, CLSCTX_ALL)
            {
                if let Some(set) = policy.vtable().set_default_endpoint {
                    return set_roles(policy.as_raw(), id, set);
                }
            }
            let Ok(policy) =
                CoCreateInstance::<_, VistaPolicyConfig>(&VISTA_CLIENT, None, CLSCTX_ALL)
            else {
                return false;
            };
            policy
                .vtable()
                .set_default_endpoint
                .is_some_and(|set| set_roles(policy.as_raw(), id, set))
        }
    }

    unsafe fn set_roles(object: *mut c_void, id: PCWSTR, set: SetDefaultEndpoint) -> bool {
        let mut success = true;
        for role in 0..=2 {
            success &= set(object, id, role).is_ok();
        }
        success
    }

    pub(crate) struct RenderMeter {
        meter: IAudioMeterInformation,
        _apartment: Option<crate::Apartment>,
    }

    impl RenderMeter {
        pub(crate) fn open() -> Result<Self> {
            let _apartment = crate::Apartment::enter()?;
            let meter = unsafe {
                enumerator()?
                    .GetDefaultAudioEndpoint(eRender, eConsole)?
                    .Activate(CLSCTX_ALL, None)?
            };
            Ok(Self { meter, _apartment })
        }

        pub(crate) fn sample(&self) -> Result<f32> {
            let peak = unsafe { self.meter.GetPeakValue()? };
            Ok(if peak.is_finite() {
                peak.clamp(0.0, 1.0)
            } else {
                0.0
            })
        }
    }

    pub fn sample_render_audio_peak() -> f32 {
        RenderMeter::open()
            .and_then(|meter| meter.sample())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_output_names_without_matching_dp_inside_words() {
        for (name, expected) in [
            ("Bluetooth Headphones", AudioDeviceKind::Bluetooth),
            ("BTH Headset", AudioDeviceKind::Bluetooth),
            ("Hands-Free AG Audio", AudioDeviceKind::Bluetooth),
            ("AirPods Pro", AudioDeviceKind::Bluetooth),
            ("Sony WH-1000XM5", AudioDeviceKind::Bluetooth),
            ("Bose QuietComfort", AudioDeviceKind::Bluetooth),
            ("TWS Buds", AudioDeviceKind::Bluetooth),
            ("USB Headphones", AudioDeviceKind::Headphones),
            ("Gaming Headset", AudioDeviceKind::Headphones),
            ("耳机 (USB Audio)", AudioDeviceKind::Headphones),
            ("Wired Earphones", AudioDeviceKind::Headphones),
            ("HDMI", AudioDeviceKind::Display),
            ("DisplayPort", AudioDeviceKind::Display),
            ("DELL (DP-1)", AudioDeviceKind::Display),
            ("USB Monitor", AudioDeviceKind::Display),
            ("NVIDIA High Definition Audio", AudioDeviceKind::Display),
            ("AMD High Definition Audio", AudioDeviceKind::Display),
            ("SoundPort Speakers", AudioDeviceKind::Speaker),
            ("输出设备", AudioDeviceKind::Speaker),
        ] {
            assert_eq!(classify_device_kind(name), expected, "{name}");
        }
    }
}
