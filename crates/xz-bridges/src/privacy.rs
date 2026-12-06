use xz_core::PrivacyStatus;

pub fn probe_privacy() -> PrivacyStatus {
    #[cfg(windows)]
    return native::probe();
    #[cfg(not(windows))]
    PrivacyStatus::default()
}

#[cfg(any(windows, test))]
fn active_app(key: &str, start: Option<u64>, stop: Option<u64>) -> Option<(u64, &str)> {
    let start = start.filter(|&time| time != 0)?;
    if stop != Some(0) {
        return None;
    }
    let name = key.rsplit(['#', '\\', '/']).next()?.trim();
    (!name.is_empty()).then_some((start, name))
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::registry::ReadKey;
    use windows::{
        core::{w, PCWSTR},
        Win32::System::Registry::HKEY_CURRENT_USER,
    };

    pub(super) fn probe() -> PrivacyStatus {
        let camera = read_app(w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam"));
        let mic = read_app(w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone"));
        PrivacyStatus {
            camera_active: camera.is_some(),
            mic_active: mic.is_some(),
            camera_app: camera.unwrap_or_default(),
            mic_app: mic.unwrap_or_default(),
        }
    }

    fn read_app(path: PCWSTR) -> Option<String> {
        let root = ReadKey::open(HKEY_CURRENT_USER, path)?;
        let unpackaged = root.child("NonPackaged");
        std::iter::once(&root)
            .chain(unpackaged.as_ref())
            .flat_map(|key| {
                key.children().filter_map(move |name| {
                    if name == "NonPackaged" {
                        return None;
                    }
                    let app = key.child(&name)?;
                    let (start, display) = active_app(
                        &name,
                        app.qword(w!("LastUsedTimeStart")),
                        app.qword(w!("LastUsedTimeStop")),
                    )?;
                    Some((start, display.to_owned()))
                })
            })
            .max_by_key(|(start, _)| *start)
            .map(|(_, name)| name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_entries_require_an_open_usage_interval() {
        assert_eq!(
            active_app("C:#Program Files#video.exe", Some(42), Some(0)),
            Some((42, "video.exe"))
        );
        assert_eq!(
            active_app("Package_123", Some(5), Some(0)),
            Some((5, "Package_123"))
        );
        assert_eq!(active_app("app", Some(0), Some(0)), None);
        assert_eq!(active_app("app", Some(5), None), None);
        assert_eq!(active_app("app", Some(5), Some(6)), None);
    }
}
