use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub enum ClockTimezone {
    #[default]
    System,
    UtcOffset {
        minutes: i16,
        label: String,
    },
}

pub const TIMEZONE_PRESETS: &[(&str, Option<i16>)] = &[
    ("跟随系统", None),
    ("上海", Some(480)),
    ("东京", Some(540)),
    ("首尔", Some(540)),
    ("新加坡", Some(480)),
    ("伦敦", Some(0)),
    ("巴黎", Some(60)),
    ("迪拜", Some(240)),
    ("纽约", Some(-300)),
    ("洛杉矶", Some(-480)),
    ("悉尼", Some(600)),
];

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ClockModuleConfig {
    pub timezone: ClockTimezone,
    pub use_24h: bool,
    pub show_seconds: bool,
    pub show_tz_tag: bool,
}

impl Default for ClockModuleConfig {
    fn default() -> Self {
        Self {
            timezone: ClockTimezone::System,
            use_24h: true,
            show_seconds: true,
            show_tz_tag: true,
        }
    }
}

impl ClockModuleConfig {
    pub fn sanitize(&mut self) {
        if let ClockTimezone::UtcOffset { minutes, label } = &mut self.timezone {
            *minutes = (*minutes).clamp(-720, 840);
            *label = label.trim().chars().take(64).collect();
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CivilDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub weekday_sun0: u8,
    pub hour24: u8,
    pub minute: u8,
    pub second: u8,
    pub is_pm: bool,
    pub tz_short: String,
    offset_minutes: i16,
}

impl CivilDateTime {
    pub fn format_time(&self, cfg: &ClockModuleConfig, include_seconds: bool) -> String {
        let mut time = if cfg.use_24h {
            format!("{:02}:{:02}", self.hour24, self.minute)
        } else {
            let hour = (self.hour24 + 11) % 12 + 1;
            format!("{hour}:{:02}", self.minute)
        };
        if include_seconds && cfg.show_seconds {
            use std::fmt::Write;
            let _ = write!(time, ":{:02}", self.second);
        }
        if !cfg.use_24h {
            time.push_str(if self.is_pm { " PM" } else { " AM" });
        }
        time
    }

    pub fn format_tz_tag(&self) -> String {
        offset_tag(self.offset_minutes)
    }

    pub fn offset_minutes(&self) -> i16 {
        self.offset_minutes
    }
}

fn offset_tag(offset: i16) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.unsigned_abs();
    let (hours, remainder) = (minutes / 60, minutes % 60);
    if remainder == 0 {
        format!("UTC{sign}{hours}")
    } else {
        format!("UTC{sign}{hours}:{remainder:02}")
    }
}

pub fn resolve_civil_datetime(
    utc_unix_secs: i64,
    offset_minutes: i16,
    label: &str,
) -> CivilDateTime {
    let offset_minutes = offset_minutes.clamp(-720, 840);
    let seconds = utc_unix_secs.rem_euclid(86_400) + i64::from(offset_minutes) * 60;
    let days = utc_unix_secs.div_euclid(86_400) + seconds.div_euclid(86_400);
    let seconds = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days, with Euclidean division for negative eras.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    CivilDateTime {
        year: year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        month: month as u8,
        day: (doy - (153 * mp + 2) / 5 + 1) as u8,
        weekday_sun0: (days + 4).rem_euclid(7) as u8,
        hour24: (seconds / 3600) as u8,
        minute: (seconds / 60 % 60) as u8,
        second: (seconds % 60) as u8,
        is_pm: seconds >= 43_200,
        tz_short: if label.is_empty() {
            offset_tag(offset_minutes)
        } else {
            label.to_owned()
        },
        offset_minutes,
    }
}

pub fn current_clock_datetime(cfg: &ClockModuleConfig) -> CivilDateTime {
    let seconds = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs().min(i64::MAX as u64) as i64,
        Err(error) => {
            let elapsed = error.duration();
            (-(elapsed.as_secs().min(i64::MAX as u64) as i64))
                .saturating_sub(i64::from(elapsed.subsec_nanos() != 0))
        }
    };
    match &cfg.timezone {
        ClockTimezone::System => resolve_civil_datetime(seconds, system_offset(seconds), ""),
        ClockTimezone::UtcOffset { minutes, label } => {
            resolve_civil_datetime(seconds, *minutes, label)
        }
    }
}

#[cfg(windows)]
fn system_offset(seconds: i64) -> i16 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeFields {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn SystemTimeToTzSpecificLocalTimeEx(
            timezone: *const std::ffi::c_void,
            utc: *const SystemTimeFields,
            local: *mut SystemTimeFields,
        ) -> i32;
    }

    let utc = resolve_civil_datetime(seconds, 0, "");
    let fields = SystemTimeFields {
        year: utc.year as u16,
        month: u16::from(utc.month),
        day: u16::from(utc.day),
        hour: u16::from(utc.hour24),
        minute: u16::from(utc.minute),
        second: u16::from(utc.second),
        ..Default::default()
    };
    let mut local = SystemTimeFields::default();
    // A null timezone selects the current Windows zone, including its DST rules.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &fields, &mut local) } == 0 {
        return 0;
    }
    let day_delta =
        if (local.year, local.month, local.day) > (fields.year, fields.month, fields.day) {
            1
        } else if (local.year, local.month, local.day) < (fields.year, fields.month, fields.day) {
            -1
        } else {
            0
        };
    day_delta * 1440 + (local.hour as i16 - fields.hour as i16) * 60 + local.minute as i16
        - fields.minute as i16
}

#[cfg(not(windows))]
fn system_offset(_: i64) -> i16 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_cross_midnight_and_cover_leap_day() {
        let leap = resolve_civil_datetime(1_709_164_800, 0, "");
        assert_eq!(
            (leap.year, leap.month, leap.day, leap.weekday_sun0),
            (2024, 2, 29, 4)
        );
        let west = resolve_civil_datetime(0, -300, "纽约");
        assert_eq!(
            (west.year, west.month, west.day, west.hour24),
            (1969, 12, 31, 19)
        );
        assert_eq!(west.format_tz_tag(), "UTC-5");
        let previous_second = resolve_civil_datetime(-1, 0, "");
        assert_eq!((previous_second.day, previous_second.second), (31, 59));
    }

    #[test]
    fn clock_formats_half_hour_offsets_and_both_hour_cycles() {
        let clock = resolve_civil_datetime(0, 330, "India");
        assert_eq!(clock.format_tz_tag(), "UTC+5:30");
        assert_eq!(
            clock.format_time(&ClockModuleConfig::default(), true),
            "05:30:00"
        );
        let cfg = ClockModuleConfig {
            use_24h: false,
            ..Default::default()
        };
        assert_eq!(clock.format_time(&cfg, false), "5:30 AM");
        assert_eq!(
            resolve_civil_datetime(0, 0, "").format_time(&cfg, false),
            "12:00 AM"
        );
        assert_eq!(
            resolve_civil_datetime(43_200, 0, "").format_time(&cfg, false),
            "12:00 PM"
        );
    }

    #[test]
    fn fixed_offsets_clamp_in_config_and_in_direct_resolution() {
        for (minutes, clamped, tag) in [(i16::MIN, -720, "UTC-12"), (i16::MAX, 840, "UTC+14")] {
            let mut cfg = ClockModuleConfig {
                timezone: ClockTimezone::UtcOffset {
                    minutes,
                    label: "  Custom  ".into(),
                },
                ..Default::default()
            };
            cfg.sanitize();
            assert_eq!(
                cfg.timezone,
                ClockTimezone::UtcOffset {
                    minutes: clamped,
                    label: "Custom".into()
                }
            );
            assert_eq!(resolve_civil_datetime(0, minutes, "").format_tz_tag(), tag);
            let raw = toml::to_string(&cfg).unwrap();
            assert_eq!(toml::from_str::<ClockModuleConfig>(&raw).unwrap(), cfg);
        }
    }
}
