//! Zero-key pure-Rust HTTPS multi-platform weather & astronomical sunrise/sunset provider.
//! Supports China CMA GRAPES, Open-Meteo Global, MET Norway (Yr.no), and Wttr.in with
//! automatic failover, plus dual-engine Nominatim + Open-Meteo city/county/district geocoding.

use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use xz_core::{app_data_dir, WeatherProvider};

const CACHE_TTL_SECS: u64 = 30 * 60;
const WEATHER_BODY_LIMIT: usize = 384 * 1024;
#[cfg(windows)]
const WEATHER_USER_AGENT: &str =
    "XzIsland-Native/6.5 (+https://github.com/XiaozhuangXzsg/XzWinTools)";
#[cfg(windows)]
const WEATHER_JSON_HEADERS: &str = "Accept: application/json\r\n";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum WeatherIconKind {
    ClearDay,
    ClearNight,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Thunder,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct HourlyForecastPoint {
    pub hour_label: String,
    pub temp_c: f32,
    pub weather_code: u16,
    pub is_day: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct DailyForecastPoint {
    pub day_label: String,
    pub min_c: f32,
    pub max_c: f32,
    pub weather_code: u16,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct WeatherLocationOption {
    pub name: String,
    pub display_name: String,
    pub admin1: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WeatherSnapshot {
    pub city: String,
    #[serde(default)]
    pub location_detail: String,
    pub latitude: f64,
    pub longitude: f64,
    pub temp_c: f32,
    pub apparent_c: f32,
    pub high_c: f32,
    pub low_c: f32,
    pub weather_code: u16,
    pub condition_text: String,
    pub is_day: bool,
    pub precip_prob: u8,
    pub uv_index: f32,
    pub wind_kmh: f32,
    pub sunrise: String,
    pub sunset: String,
    pub hourly: Vec<HourlyForecastPoint>,
    pub daily: Vec<DailyForecastPoint>,
    pub fetched_unix_sec: u64,
    pub query_city_override: String,
    #[serde(default)]
    pub provider_label: String,
    pub live: bool,
}

impl Default for WeatherSnapshot {
    fn default() -> Self {
        Self {
            city: "本地天气".to_owned(),
            location_detail: String::new(),
            latitude: 31.2304,
            longitude: 121.4737,
            temp_c: 18.0,
            apparent_c: 17.0,
            high_c: 22.0,
            low_c: 12.0,
            weather_code: 1,
            condition_text: "多云转晴".to_owned(),
            is_day: true,
            precip_prob: 10,
            uv_index: 3.0,
            wind_kmh: 11.0,
            sunrise: "06:42".to_owned(),
            sunset: "17:58".to_owned(),
            hourly: vec![
                HourlyForecastPoint {
                    hour_label: "现在".into(),
                    temp_c: 18.0,
                    weather_code: 1,
                    is_day: true,
                },
                HourlyForecastPoint {
                    hour_label: "+1时".into(),
                    temp_c: 19.0,
                    weather_code: 1,
                    is_day: true,
                },
                HourlyForecastPoint {
                    hour_label: "+2时".into(),
                    temp_c: 20.0,
                    weather_code: 2,
                    is_day: true,
                },
                HourlyForecastPoint {
                    hour_label: "+3时".into(),
                    temp_c: 19.0,
                    weather_code: 2,
                    is_day: true,
                },
                HourlyForecastPoint {
                    hour_label: "+4时".into(),
                    temp_c: 17.0,
                    weather_code: 3,
                    is_day: false,
                },
                HourlyForecastPoint {
                    hour_label: "+5时".into(),
                    temp_c: 15.0,
                    weather_code: 1,
                    is_day: false,
                },
            ],
            daily: vec![
                DailyForecastPoint {
                    day_label: "今天".into(),
                    min_c: 12.0,
                    max_c: 22.0,
                    weather_code: 1,
                },
                DailyForecastPoint {
                    day_label: "明天".into(),
                    min_c: 11.0,
                    max_c: 21.0,
                    weather_code: 2,
                },
                DailyForecastPoint {
                    day_label: "后天".into(),
                    min_c: 10.0,
                    max_c: 20.0,
                    weather_code: 61,
                },
                DailyForecastPoint {
                    day_label: "+3天".into(),
                    min_c: 9.0,
                    max_c: 19.0,
                    weather_code: 0,
                },
                DailyForecastPoint {
                    day_label: "+4天".into(),
                    min_c: 11.0,
                    max_c: 22.0,
                    weather_code: 1,
                },
            ],
            fetched_unix_sec: 0,
            query_city_override: String::new(),
            provider_label: String::new(),
            live: false,
        }
    }
}

pub fn weather_code_label(code: u16) -> (&'static str, WeatherIconKind) {
    match code {
        0 => ("晴", WeatherIconKind::ClearDay),
        1 | 2 => ("多云", WeatherIconKind::PartlyCloudy),
        3 => ("阴", WeatherIconKind::Cloudy),
        45 | 48 => ("雾", WeatherIconKind::Fog),
        51 | 53 | 55 | 56 | 57 => ("毛毛雨", WeatherIconKind::Rain),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => ("雨", WeatherIconKind::Rain),
        71 | 73 | 75 | 77 | 85 | 86 => ("雪", WeatherIconKind::Snow),
        95 | 96 | 99 => ("雷阵雨", WeatherIconKind::Thunder),
        _ => ("多云", WeatherIconKind::PartlyCloudy),
    }
}

pub fn uv_index_label(uv: f32) -> &'static str {
    if uv < 3.0 {
        "低"
    } else if uv < 6.0 {
        "中等"
    } else if uv < 8.0 {
        "高"
    } else if uv < 11.0 {
        "很高"
    } else {
        "极高"
    }
}

/// Parses `"HH:MM"` into minutes since midnight (`0..1440`).
pub fn parse_hhmm_minutes(s: &str) -> Option<f32> {
    let part = s.rsplit('T').next().unwrap_or(s).trim();
    let (h, m) = part.split_once(':')?;
    let hh: u32 = h.parse().ok()?;
    let mm: u32 = m.get(..2).unwrap_or(m).parse().ok()?;
    if hh > 23 || mm > 59 {
        return None;
    }
    Some((hh * 60 + mm) as f32)
}

/// Returns `(progress_0_to_1, is_daylight)` along the daily solar cycle.
/// During daylight, progress spans `0.15..=0.85` across the visible arc above the horizon;
/// before sunrise or after sunset it rests cleanly along the lower horizon curve.
pub fn solar_arc_progress(now_hour: u8, now_min: u8, sunrise: &str, sunset: &str) -> (f32, bool) {
    let now_m = f32::from(now_hour) * 60.0 + f32::from(now_min);
    let rise_m = parse_hhmm_minutes(sunrise).unwrap_or(6.5 * 60.0);
    let set_m = parse_hhmm_minutes(sunset).unwrap_or(18.0 * 60.0);
    let span = (set_m - rise_m).max(60.0);
    if now_m < rise_m {
        let frac = (now_m / rise_m.max(1.0)).clamp(0.0, 1.0);
        (0.02 + frac * 0.13, false)
    } else if now_m > set_m {
        let night = (1440.0 - set_m).max(60.0);
        let frac = ((now_m - set_m) / night).clamp(0.0, 1.0);
        (0.85 + frac * 0.13, false)
    } else {
        let frac = ((now_m - rise_m) / span).clamp(0.0, 1.0);
        (0.15 + frac * 0.70, true)
    }
}

fn cache_path() -> PathBuf {
    app_data_dir().join("weather_cache.json")
}

fn now_unix_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn load_cached_weather() -> Option<WeatherSnapshot> {
    let bytes = fs::read(cache_path()).ok()?;
    serde_json::from_slice::<WeatherSnapshot>(&bytes).ok()
}

fn save_cached_weather(snap: &WeatherSnapshot) {
    if let Ok(bytes) = serde_json::to_vec_pretty(snap) {
        let _ = xz_core::atomic_write_bytes(&cache_path(), &bytes);
    }
}

fn url_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn extract_hhmm(iso: &str) -> String {
    let part = iso.rsplit('T').next().unwrap_or(iso);
    part.get(..5).unwrap_or(part).to_owned()
}

fn weekday_cn_from_iso(iso_date: &str, idx: usize) -> String {
    if idx == 0 {
        return "今天".to_owned();
    }
    let parts: Vec<i32> = iso_date.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return format!("+{idx}天");
    }
    let (mut y, mut m, d) = (parts[0], parts[1], parts[2]);
    // Sakamoto's algorithm (0 = Sunday .. 6 = Saturday)
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    if m < 3 {
        y -= 1;
    }
    m = m.clamp(1, 12);
    let w = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d).rem_euclid(7) as usize;
    format!("周{}", ["日", "一", "二", "三", "四", "五", "六"][w])
}

fn parse_open_meteo_response(
    json_bytes: &[u8],
    city: String,
    lat: f64,
    lon: f64,
    query_city_override: String,
    provider_label: &str,
    now_sec: u64,
) -> Option<WeatherSnapshot> {
    let v: serde_json::Value = serde_json::from_slice(json_bytes).ok()?;
    let cur = v.get("current")?;
    let temp_c = cur.get("temperature_2m")?.as_f64()? as f32;
    let apparent_c = cur
        .get("apparent_temperature")
        .and_then(|x| x.as_f64())
        .map_or(temp_c, |x| x as f32);
    let weather_code = cur
        .get("weather_code")
        .and_then(|x| x.as_u64())
        .unwrap_or(0) as u16;
    let is_day = cur.get("is_day").and_then(|x| x.as_u64()).unwrap_or(1) != 0;
    let wind_kmh = cur
        .get("wind_speed_10m")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0) as f32;
    let cur_time = cur.get("time").and_then(|x| x.as_str()).unwrap_or("");
    let cur_hour_prefix = cur_time.get(..13).unwrap_or("");

    let mut hourly = Vec::new();
    let mut precip_prob = 0u8;
    if let Some(h) = v.get("hourly") {
        let times = h.get("time").and_then(|x| x.as_array());
        let temps = h.get("temperature_2m").and_then(|x| x.as_array());
        let codes = h.get("weather_code").and_then(|x| x.as_array());
        let probs = h
            .get("precipitation_probability")
            .and_then(|x| x.as_array());
        let days = h.get("is_day").and_then(|x| x.as_array());
        if let (Some(times), Some(temps)) = (times, temps) {
            let start_idx = times
                .iter()
                .position(|t| t.as_str().is_some_and(|s| s.starts_with(cur_hour_prefix)))
                .unwrap_or(0);
            if let Some(p) = probs
                .and_then(|a| a.get(start_idx))
                .and_then(|x| x.as_u64())
            {
                precip_prob = p.min(100) as u8;
            }
            for offset in 0..6 {
                let idx = start_idx + offset;
                let Some(t_val) = temps.get(idx).and_then(|x| x.as_f64()) else {
                    break;
                };
                let time_str = times.get(idx).and_then(|x| x.as_str()).unwrap_or("");
                let label = if offset == 0 {
                    "现在".to_owned()
                } else {
                    let hh = time_str
                        .rsplit('T')
                        .next()
                        .and_then(|p| p.get(..2))
                        .unwrap_or("00");
                    format!("{hh}时")
                };
                let code = codes
                    .and_then(|a| a.get(idx))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(u64::from(weather_code)) as u16;
                let h_day = days
                    .and_then(|a| a.get(idx))
                    .and_then(|x| x.as_u64())
                    .map_or(is_day, |d| d != 0);
                hourly.push(HourlyForecastPoint {
                    hour_label: label,
                    temp_c: t_val as f32,
                    weather_code: code,
                    is_day: h_day,
                });
            }
        }
    }

    let mut daily = Vec::new();
    let mut high_c = temp_c + 3.0;
    let mut low_c = temp_c - 3.0;
    let mut sunrise = "06:30".to_owned();
    let mut sunset = "18:00".to_owned();
    let mut uv_index = 2.0f32;
    if let Some(d) = v.get("daily") {
        let times = d.get("time").and_then(|x| x.as_array());
        let maxs = d.get("temperature_2m_max").and_then(|x| x.as_array());
        let mins = d.get("temperature_2m_min").and_then(|x| x.as_array());
        let codes = d.get("weather_code").and_then(|x| x.as_array());
        if let Some(sr) = d
            .get("sunrise")
            .and_then(|x| x.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.as_str())
        {
            sunrise = extract_hhmm(sr);
        }
        if let Some(ss) = d
            .get("sunset")
            .and_then(|x| x.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.as_str())
        {
            sunset = extract_hhmm(ss);
        }
        if let Some(uv) = d
            .get("uv_index_max")
            .and_then(|x| x.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.as_f64())
        {
            uv_index = uv as f32;
        }
        if let (Some(times), Some(maxs), Some(mins)) = (times, maxs, mins) {
            for idx in 0..5.min(times.len()) {
                let Some(max_v) = maxs.get(idx).and_then(|x| x.as_f64()) else {
                    break;
                };
                let Some(min_v) = mins.get(idx).and_then(|x| x.as_f64()) else {
                    break;
                };
                if idx == 0 {
                    high_c = max_v as f32;
                    low_c = min_v as f32;
                }
                let code = codes
                    .and_then(|a| a.get(idx))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(u64::from(weather_code)) as u16;
                let date_str = times.get(idx).and_then(|x| x.as_str()).unwrap_or("");
                daily.push(DailyForecastPoint {
                    day_label: weekday_cn_from_iso(date_str, idx),
                    min_c: min_v as f32,
                    max_c: max_v as f32,
                    weather_code: code,
                });
            }
        }
    }

    let (condition_text, _) = weather_code_label(weather_code);
    Some(WeatherSnapshot {
        city,
        location_detail: String::new(),
        latitude: lat,
        longitude: lon,
        temp_c,
        apparent_c,
        high_c,
        low_c,
        weather_code,
        condition_text: condition_text.to_owned(),
        is_day,
        precip_prob,
        uv_index,
        wind_kmh,
        sunrise,
        sunset,
        hourly,
        daily,
        fetched_unix_sec: now_sec,
        query_city_override,
        provider_label: provider_label.to_owned(),
        live: true,
    })
}

fn wmo_from_met_symbol(symbol: &str) -> (u16, bool) {
    let lower = symbol.to_ascii_lowercase();
    let is_day = !lower.contains("_night");
    let code = if lower.contains("thunder") {
        95
    } else if lower.contains("snow") || lower.contains("sleet") {
        71
    } else if lower.contains("rain") || lower.contains("drizzle") {
        61
    } else if lower.contains("fog") {
        45
    } else if lower.starts_with("cloudy") {
        3
    } else if lower.starts_with("partlycloudy") || lower.starts_with("fair") {
        2
    } else if lower.starts_with("clearsky") {
        0
    } else {
        1
    };
    (code, is_day)
}

fn parse_met_norway_response(
    json_bytes: &[u8],
    city: String,
    lat: f64,
    lon: f64,
    query_city_override: String,
    now_sec: u64,
) -> Option<WeatherSnapshot> {
    let v: serde_json::Value = serde_json::from_slice(json_bytes).ok()?;
    let series = v.get("properties")?.get("timeseries")?.as_array()?;
    let first = series.first()?;
    let details = first.get("data")?.get("instant")?.get("details")?;
    let temp_c = details.get("air_temperature")?.as_f64()? as f32;
    let wind_ms = details
        .get("wind_speed")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0) as f32;
    let wind_kmh = (wind_ms * 3.6).max(0.0);
    // Simple wind-chill / apparent approximation when MET.no compact omits feels-like
    let apparent_c = if temp_c <= 10.0 && wind_kmh > 4.8 {
        13.12 + 0.6215 * temp_c - 11.37 * wind_kmh.powf(0.16)
            + 0.3965 * temp_c * wind_kmh.powf(0.16)
    } else {
        temp_c
    };
    fn pick_symbol(entry: &serde_json::Value) -> &str {
        entry
            .get("data")
            .and_then(|d| {
                d.get("next_1_hours")
                    .or_else(|| d.get("next_6_hours"))
                    .or_else(|| d.get("next_12_hours"))
            })
            .and_then(|n| n.get("summary"))
            .and_then(|s| s.get("symbol_code"))
            .and_then(|c| c.as_str())
            .unwrap_or("partlycloudy_day")
    }
    let (weather_code, is_day) = wmo_from_met_symbol(pick_symbol(first));
    let precip_mm = first
        .get("data")
        .and_then(|d| d.get("next_1_hours").or_else(|| d.get("next_6_hours")))
        .and_then(|n| n.get("details"))
        .and_then(|d| d.get("precipitation_amount"))
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0);
    let precip_prob = if precip_mm <= 0.01 {
        0
    } else {
        (precip_mm * 35.0).clamp(15.0, 95.0) as u8
    };
    let uv_index = details
        .get("ultraviolet_index_clear_sky")
        .and_then(|x| x.as_f64())
        .unwrap_or(if is_day { 3.0 } else { 0.0 }) as f32;

    // Offset UTC hour roughly by longitude so displayed local hour labels match the city's zone.
    let tz_offset_hours = (lon / 15.0).round() as i32;
    let mut hourly = Vec::new();
    for (idx, item) in series.iter().take(6).enumerate() {
        let Some(t_val) = item
            .get("data")
            .and_then(|d| d.get("instant"))
            .and_then(|i| i.get("details"))
            .and_then(|d| d.get("air_temperature"))
            .and_then(|x| x.as_f64())
        else {
            break;
        };
        let (code, h_day) = wmo_from_met_symbol(pick_symbol(item));
        let label = if idx == 0 {
            "现在".to_owned()
        } else {
            let utc_hh = item
                .get("time")
                .and_then(|x| x.as_str())
                .and_then(|s| s.rsplit('T').next())
                .and_then(|p| p.get(..2))
                .and_then(|h| h.parse::<i32>().ok())
                .unwrap_or(0);
            let local_hh = (utc_hh + tz_offset_hours).rem_euclid(24);
            format!("{local_hh:02}时")
        };
        hourly.push(HourlyForecastPoint {
            hour_label: label,
            temp_c: t_val as f32,
            weather_code: code,
            is_day: h_day,
        });
    }

    // Aggregate daily min/max/code up to 5 distinct UTC-shifted dates.
    let mut day_buckets: Vec<(String, f32, f32, u16)> = Vec::new();
    for item in series {
        let Some(time_str) = item.get("time").and_then(|x| x.as_str()) else {
            continue;
        };
        let Some(date_key) = time_str.get(..10) else {
            continue;
        };
        let Some(t_val) = item
            .get("data")
            .and_then(|d| d.get("instant"))
            .and_then(|i| i.get("details"))
            .and_then(|d| d.get("air_temperature"))
            .and_then(|x| x.as_f64())
        else {
            continue;
        };
        let t_f = t_val as f32;
        let (code, _) = wmo_from_met_symbol(pick_symbol(item));
        if let Some(bucket) = day_buckets.iter_mut().find(|b| b.0 == date_key) {
            bucket.1 = bucket.1.min(t_f);
            bucket.2 = bucket.2.max(t_f);
            if code > bucket.3 {
                bucket.3 = code;
            }
        } else if day_buckets.len() < 5 {
            day_buckets.push((date_key.to_owned(), t_f, t_f, code));
        }
    }
    let mut daily = Vec::new();
    let mut high_c = temp_c + 3.0;
    let mut low_c = temp_c - 3.0;
    for (idx, (date_str, min_c, max_c, code)) in day_buckets.into_iter().enumerate() {
        if idx == 0 {
            high_c = max_c;
            low_c = min_c;
        }
        daily.push(DailyForecastPoint {
            day_label: weekday_cn_from_iso(&date_str, idx),
            min_c,
            max_c,
            weather_code: code,
        });
    }
    let (condition_text, _) = weather_code_label(weather_code);
    Some(WeatherSnapshot {
        city,
        location_detail: String::new(),
        latitude: lat,
        longitude: lon,
        temp_c,
        apparent_c,
        high_c,
        low_c,
        weather_code,
        condition_text: condition_text.to_owned(),
        is_day,
        precip_prob,
        uv_index,
        wind_kmh,
        sunrise: "06:45".to_owned(),
        sunset: "18:10".to_owned(),
        hourly,
        daily,
        fetched_unix_sec: now_sec,
        query_city_override,
        provider_label: WeatherProvider::MetNorway.short_label().to_owned(),
        live: true,
    })
}

fn wmo_from_wttr_code(code: u16) -> u16 {
    match code {
        113 => 0,
        116 => 2,
        119 | 122 => 3,
        143 | 248 | 260 => 45,
        176 | 263 | 266 | 293 | 296 => 51,
        299 | 302 | 305 | 308 | 353 | 356 | 359 => 61,
        179 | 182 | 185 | 227 | 230 | 320 | 323 | 326 | 329 | 332 | 335 | 338 | 368 | 371 => 71,
        200 | 386 | 389 | 392 | 395 => 95,
        _ => 1,
    }
}

fn parse_12h_to_24h(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let (hm, ampm) = trimmed.split_once(' ')?;
    let (h_str, m_str) = hm.split_once(':')?;
    let mut h: u32 = h_str.parse().ok()?;
    let m: u32 = m_str.parse().ok()?;
    let upper = ampm.trim().to_ascii_uppercase();
    if upper == "PM" && h < 12 {
        h += 12;
    } else if upper == "AM" && h == 12 {
        h = 0;
    }
    if h > 23 || m > 59 {
        return None;
    }
    Some(format!("{h:02}:{m:02}"))
}

fn parse_wttr_response(
    json_bytes: &[u8],
    city: String,
    lat: f64,
    lon: f64,
    query_city_override: String,
    now_sec: u64,
) -> Option<WeatherSnapshot> {
    let v: serde_json::Value = serde_json::from_slice(json_bytes).ok()?;
    let cur = v.get("current_condition")?.as_array()?.first()?;
    let parse_f32 = |obj: &serde_json::Value, key: &str| -> Option<f32> {
        obj.get(key).and_then(|x| {
            x.as_str()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .or_else(|| x.as_f64().map(|f| f as f32))
        })
    };
    let temp_c = parse_f32(cur, "temp_C")?;
    let apparent_c = parse_f32(cur, "FeelsLikeC").unwrap_or(temp_c);
    let wind_kmh = parse_f32(cur, "windspeedKmph").unwrap_or(0.0);
    let uv_index = parse_f32(cur, "uvIndex").unwrap_or(2.0);
    let raw_code = cur
        .get("weatherCode")
        .and_then(|x| {
            x.as_str()
                .and_then(|s| s.parse::<u16>().ok())
                .or_else(|| x.as_u64().map(|n| n as u16))
        })
        .unwrap_or(116);
    let weather_code = wmo_from_wttr_code(raw_code);
    let cond_zh = cur
        .get("lang_zh")
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.is_ascii())
        .map(str::to_owned)
        .unwrap_or_else(|| weather_code_label(weather_code).0.to_owned());

    let mut high_c = temp_c + 3.0;
    let mut low_c = temp_c - 3.0;
    let mut sunrise = "06:30".to_owned();
    let mut sunset = "18:00".to_owned();
    let mut precip_prob = 0u8;
    let mut hourly = Vec::new();
    let mut daily = Vec::new();

    if let Some(days) = v.get("weather").and_then(|x| x.as_array()) {
        for (idx, day) in days.iter().take(5).enumerate() {
            let max_c = parse_f32(day, "maxtempC").unwrap_or(temp_c + 2.0);
            let min_c = parse_f32(day, "mintempC").unwrap_or(temp_c - 2.0);
            if idx == 0 {
                high_c = max_c;
                low_c = min_c;
                if let Some(astro) = day
                    .get("astronomy")
                    .and_then(|a| a.as_array())
                    .and_then(|a| a.first())
                {
                    if let Some(sr) = astro
                        .get("sunrise")
                        .and_then(|x| x.as_str())
                        .and_then(parse_12h_to_24h)
                    {
                        sunrise = sr;
                    }
                    if let Some(ss) = astro
                        .get("sunset")
                        .and_then(|x| x.as_str())
                        .and_then(parse_12h_to_24h)
                    {
                        sunset = ss;
                    }
                }
                if let Some(hrs) = day.get("hourly").and_then(|h| h.as_array()) {
                    for (h_idx, h_item) in hrs.iter().take(6).enumerate() {
                        let ht = parse_f32(h_item, "tempC").unwrap_or(temp_c);
                        let hc = h_item
                            .get("weatherCode")
                            .and_then(|x| x.as_str().and_then(|s| s.parse::<u16>().ok()))
                            .map_or(weather_code, wmo_from_wttr_code);
                        if h_idx == 0 {
                            precip_prob = h_item
                                .get("chanceofrain")
                                .and_then(|x| x.as_str().and_then(|s| s.parse::<u8>().ok()))
                                .unwrap_or(0)
                                .min(100);
                        }
                        let hh = h_item
                            .get("time")
                            .and_then(|x| x.as_str())
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(h_idx as u32 * 300)
                            / 100;
                        let label = if h_idx == 0 {
                            "现在".to_owned()
                        } else {
                            format!("{hh:02}时")
                        };
                        hourly.push(HourlyForecastPoint {
                            hour_label: label,
                            temp_c: ht,
                            weather_code: hc,
                            is_day: (6..19).contains(&hh),
                        });
                    }
                }
            }
            let day_code = day
                .get("hourly")
                .and_then(|h| h.as_array())
                .and_then(|a| a.get(4).or_else(|| a.first()))
                .and_then(|o| o.get("weatherCode"))
                .and_then(|x| x.as_str().and_then(|s| s.parse::<u16>().ok()))
                .map_or(weather_code, wmo_from_wttr_code);
            let date_str = day.get("date").and_then(|x| x.as_str()).unwrap_or("");
            daily.push(DailyForecastPoint {
                day_label: weekday_cn_from_iso(date_str, idx),
                min_c,
                max_c,
                weather_code: day_code,
            });
        }
    }

    Some(WeatherSnapshot {
        city,
        location_detail: String::new(),
        latitude: lat,
        longitude: lon,
        temp_c,
        apparent_c,
        high_c,
        low_c,
        weather_code,
        condition_text: cond_zh,
        is_day: true,
        precip_prob,
        uv_index,
        wind_kmh,
        sunrise,
        sunset,
        hourly,
        daily,
        fetched_unix_sec: now_sec,
        query_city_override,
        provider_label: WeatherProvider::WttrIn.short_label().to_owned(),
        live: true,
    })
}

/// Parses OpenStreetMap Nominatim JSON (`format=jsonv2&addressdetails=1`) into clean city/county candidates.
/// Properly covers Chinese provinces, prefectures, counties, districts, and towns (e.g. 榆中县 · 兰州市 · 甘肃省).
pub fn parse_nominatim_results(bytes: &[u8]) -> Vec<WeatherLocationOption> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let latitude = item.get("lat").and_then(|x| {
                x.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| x.as_f64())
            })?;
            let longitude = item.get("lon").and_then(|x| {
                x.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| x.as_f64())
            })?;
            let addr = item.get("address");
            let addr_str = |key: &str| -> String {
                addr.and_then(|a| a.get(key))
                    .and_then(|x| x.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("")
                    .to_owned()
            };
            let raw_name = item
                .get("name")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    item.get("display_name")
                        .and_then(|x| x.as_str())
                        .and_then(|s| s.split([',', '，']).next())
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                })?;
            let city_part = [
                "city",
                "state_district",
                "county",
                "district",
                "town",
                "municipality",
            ]
            .into_iter()
            .map(&addr_str)
            .find(|s| !s.is_empty() && *s != raw_name)
            .unwrap_or_default();
            let state_part = ["state", "province", "region"]
                .into_iter()
                .map(&addr_str)
                .find(|s| !s.is_empty() && *s != raw_name && *s != city_part)
                .unwrap_or_default();
            let country = addr_str("country");
            let mut admin_parts = Vec::new();
            if !city_part.is_empty() {
                admin_parts.push(city_part);
            }
            if !state_part.is_empty() {
                admin_parts.push(state_part);
            }
            let admin1 = admin_parts.join(" · ");
            let mut display_parts = vec![raw_name.clone()];
            if !admin1.is_empty() {
                display_parts.push(admin1.clone());
            } else if !country.is_empty() && country != raw_name {
                display_parts.push(country.clone());
            }
            Some(WeatherLocationOption {
                name: raw_name,
                display_name: display_parts.join(" · "),
                admin1,
                country,
                latitude,
                longitude,
            })
        })
        .collect()
}

fn merge_location_candidates(
    primary: Vec<WeatherLocationOption>,
    secondary: Vec<WeatherLocationOption>,
    limit: usize,
) -> Vec<WeatherLocationOption> {
    let mut out = Vec::with_capacity(limit);
    for candidate in primary.into_iter().chain(secondary) {
        let dup = out.iter().any(|existing: &WeatherLocationOption| {
            (existing.latitude - candidate.latitude).abs() < 0.03
                && (existing.longitude - candidate.longitude).abs() < 0.03
        });
        if !dup {
            out.push(candidate);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// Strips Chinese administrative suffixes or extracts the tail county/city token as a fallback
/// query when Open-Meteo's GeoNames database misses full hierarchical Chinese names.
pub fn fallback_cjk_queries(query: &str) -> Vec<String> {
    let trimmed = query.trim();
    let mut out = Vec::new();
    // If full hierarchical address like "甘肃省兰州市榆中县", also try the last segment ("榆中县", "榆中").
    let mut last_seg = trimmed;
    for sep in ["省", "市", "自治区", "特别行政区", " ", "·", ","] {
        if let Some((_, tail)) = last_seg.rsplit_once(sep) {
            let t = tail.trim();
            if !t.is_empty() {
                last_seg = t;
            }
        }
    }
    if last_seg != trimmed && !last_seg.is_empty() {
        out.push(last_seg.to_owned());
    }
    for base in [trimmed, last_seg] {
        for suffix in ["县", "区", "市", "镇", "乡", "旗", "盟"] {
            if let Some(stem) = base.strip_suffix(suffix) {
                let stem = stem.trim();
                if stem.chars().count() >= 2 && !out.iter().any(|s| s == stem) {
                    out.push(stem.to_owned());
                }
            }
        }
    }
    out
}

pub fn is_in_china(lat: f64, lon: f64) -> bool {
    (18.0..=54.0).contains(&lat) && (73.0..=135.5).contains(&lon)
}

pub fn provider_failover_chain(
    provider: WeatherProvider,
    lat: f64,
    lon: f64,
) -> [WeatherProvider; 4] {
    match provider {
        WeatherProvider::Auto => {
            if is_in_china(lat, lon) {
                [
                    WeatherProvider::CmaChina,
                    WeatherProvider::OpenMeteo,
                    WeatherProvider::MetNorway,
                    WeatherProvider::WttrIn,
                ]
            } else {
                [
                    WeatherProvider::OpenMeteo,
                    WeatherProvider::MetNorway,
                    WeatherProvider::WttrIn,
                    WeatherProvider::CmaChina,
                ]
            }
        }
        WeatherProvider::CmaChina => [
            WeatherProvider::CmaChina,
            WeatherProvider::OpenMeteo,
            WeatherProvider::MetNorway,
            WeatherProvider::WttrIn,
        ],
        WeatherProvider::OpenMeteo => [
            WeatherProvider::OpenMeteo,
            WeatherProvider::CmaChina,
            WeatherProvider::MetNorway,
            WeatherProvider::WttrIn,
        ],
        WeatherProvider::MetNorway => [
            WeatherProvider::MetNorway,
            WeatherProvider::OpenMeteo,
            WeatherProvider::CmaChina,
            WeatherProvider::WttrIn,
        ],
        WeatherProvider::WttrIn => [
            WeatherProvider::WttrIn,
            WeatherProvider::OpenMeteo,
            WeatherProvider::CmaChina,
            WeatherProvider::MetNorway,
        ],
    }
}

/// Parses Open-Meteo geocoding search JSON into user-selectable city candidates.
pub fn parse_geocoding_results(bytes: &[u8]) -> Vec<WeatherLocationOption> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let Some(arr) = v.get("results").and_then(|r| r.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.trim().to_owned();
            let latitude = item.get("latitude")?.as_f64()?;
            let longitude = item.get("longitude")?.as_f64()?;
            let admin1 = item
                .get("admin1")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_owned();
            let country = item
                .get("country")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_owned();
            let mut parts = vec![name.clone()];
            if !admin1.is_empty() && admin1 != name {
                parts.push(admin1.clone());
            } else if !country.is_empty() && country != name {
                parts.push(country.clone());
            }
            let display_name = parts.join(" · ");
            Some(WeatherLocationOption {
                name,
                display_name,
                admin1,
                country,
                latitude,
                longitude,
            })
        })
        .collect()
}

/// Searches cities, counties, and districts worldwide using a dual-engine zero-key pipeline
/// (OpenStreetMap Nominatim + Open-Meteo Geocoding, merged & deduplicated up to 8 candidates).
pub fn search_weather_locations(query: &str, lang: &str) -> Vec<WeatherLocationOption> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    #[cfg(windows)]
    {
        let api_lang = if lang.len() >= 2 && lang[..2].eq_ignore_ascii_case("en") {
            "en"
        } else {
            "zh"
        };
        let has_non_ascii = !trimmed.is_ascii();
        let query_nominatim = |q: &str| -> Vec<WeatherLocationOption> {
            let encoded = url_encode_query(q);
            let accept_lang = if api_lang == "en" {
                "en"
            } else {
                "zh-CN,zh;q=0.9,en;q=0.5"
            };
            let url = format!(
                "https://nominatim.openstreetmap.org/search?q={encoded}&format=jsonv2&addressdetails=1&accept-language={accept_lang}&limit=8"
            );
            crate::winhttp::get_public_https_with_headers(
                &url,
                WEATHER_USER_AGENT,
                WEATHER_JSON_HEADERS,
                128 * 1024,
            )
            .map(|bytes| parse_nominatim_results(&bytes))
            .unwrap_or_default()
        };
        let query_open_meteo = |q: &str| -> Vec<WeatherLocationOption> {
            let encoded = url_encode_query(q);
            let url = format!(
                "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=6&language={api_lang}&format=json"
            );
            crate::winhttp::get_public_https_with_headers(
                &url,
                WEATHER_USER_AGENT,
                WEATHER_JSON_HEADERS,
                64 * 1024,
            )
            .map(|bytes| parse_geocoding_results(&bytes))
            .unwrap_or_default()
        };

        if has_non_ascii {
            // Chinese provinces/prefectures/counties/districts (e.g. 榆中县, 甘肃省兰州市榆中县):
            // Nominatim covers every Chinese county accurately; merge Open-Meteo when helpful.
            let mut nom = query_nominatim(trimmed);
            if nom.is_empty() {
                for alt in fallback_cjk_queries(trimmed) {
                    let hits = query_nominatim(&alt);
                    if !hits.is_empty() {
                        nom = hits;
                        break;
                    }
                }
            }
            let om = if nom.len() < 4 {
                let mut hits = query_open_meteo(trimmed);
                if hits.is_empty() {
                    for alt in fallback_cjk_queries(trimmed) {
                        let sub = query_open_meteo(&alt);
                        if !sub.is_empty() {
                            hits = sub;
                            break;
                        }
                    }
                }
                hits
            } else {
                Vec::new()
            };
            merge_location_candidates(nom, om, 8)
        } else {
            let om = query_open_meteo(trimmed);
            let nom = if om.len() < 3 {
                query_nominatim(trimmed)
            } else {
                Vec::new()
            };
            merge_location_candidates(om, nom, 8)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = lang;
        Vec::new()
    }
}

#[cfg(windows)]
fn fetch_from_single_provider(
    provider: WeatherProvider,
    city: &str,
    lat: f64,
    lon: f64,
    cache_key: &str,
    now: u64,
) -> Option<WeatherSnapshot> {
    match provider {
        WeatherProvider::CmaChina => {
            let url = format!(
                "https://api.open-meteo.com/v1/cma?latitude={lat:.4}&longitude={lon:.4}\
                &current=temperature_2m,apparent_temperature,is_day,weather_code,wind_speed_10m\
                &hourly=temperature_2m,precipitation_probability,weather_code,is_day\
                &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max\
                &forecast_days=5&timezone=auto"
            );
            let bytes = crate::winhttp::get_public_https_with_headers(
                &url,
                WEATHER_USER_AGENT,
                WEATHER_JSON_HEADERS,
                WEATHER_BODY_LIMIT,
            )
            .ok()?;
            parse_open_meteo_response(
                &bytes,
                city.to_owned(),
                lat,
                lon,
                cache_key.to_owned(),
                WeatherProvider::CmaChina.short_label(),
                now,
            )
        }
        WeatherProvider::OpenMeteo | WeatherProvider::Auto => {
            let url = format!(
                "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}\
                &current=temperature_2m,apparent_temperature,is_day,weather_code,wind_speed_10m\
                &hourly=temperature_2m,precipitation_probability,weather_code,is_day\
                &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max\
                &forecast_days=5&timezone=auto"
            );
            let bytes = crate::winhttp::get_public_https_with_headers(
                &url,
                WEATHER_USER_AGENT,
                WEATHER_JSON_HEADERS,
                WEATHER_BODY_LIMIT,
            )
            .ok()?;
            parse_open_meteo_response(
                &bytes,
                city.to_owned(),
                lat,
                lon,
                cache_key.to_owned(),
                WeatherProvider::OpenMeteo.short_label(),
                now,
            )
        }
        WeatherProvider::MetNorway => {
            let url = format!(
                "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat={lat:.4}&lon={lon:.4}"
            );
            let bytes = crate::winhttp::get_public_https_with_headers(
                &url,
                WEATHER_USER_AGENT,
                WEATHER_JSON_HEADERS,
                WEATHER_BODY_LIMIT,
            )
            .ok()?;
            parse_met_norway_response(&bytes, city.to_owned(), lat, lon, cache_key.to_owned(), now)
        }
        WeatherProvider::WttrIn => {
            let url = format!("https://wttr.in/{lat:.4},{lon:.4}?format=j1&lang=zh");
            let bytes = crate::winhttp::get_public_https_with_headers(
                &url,
                WEATHER_USER_AGENT,
                WEATHER_JSON_HEADERS,
                WEATHER_BODY_LIMIT,
            )
            .ok()?;
            parse_wttr_response(&bytes, city.to_owned(), lat, lon, cache_key.to_owned(), now)
        }
    }
}

#[cfg(windows)]
fn fetch_with_provider_failover(
    provider: WeatherProvider,
    city: &str,
    lat: f64,
    lon: f64,
    cache_key: &str,
    now: u64,
) -> Option<WeatherSnapshot> {
    for candidate in provider_failover_chain(provider, lat, lon) {
        if let Some(snap) = fetch_from_single_provider(candidate, city, lat, lon, cache_key, now) {
            return Some(snap);
        }
    }
    None
}

#[cfg(windows)]
fn resolve_location(city_override: &str) -> Option<(String, String, f64, f64)> {
    let trimmed = city_override.trim();
    if !trimmed.is_empty() {
        if let Some(first) = search_weather_locations(trimmed, "zh").into_iter().next() {
            let detail = if !first.display_name.is_empty() {
                first.display_name.clone()
            } else if !first.admin1.is_empty() && first.admin1 != first.name {
                format!("{} · {}", first.admin1, first.name)
            } else if !first.country.is_empty() {
                format!("{} · {}", first.country, first.name)
            } else {
                first.name.clone()
            };
            return Some((first.name, detail, first.latitude, first.longitude));
        }
        return None;
    }

    // Automatic IP geolocation (zero API key, HTTPS only) with precise region/city detail
    if let Ok(bytes) =
        crate::winhttp::get_public_https("https://get.geojs.io/v1/ip/geo.json", 32 * 1024)
    {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            let city = v
                .get("city")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("")
                .to_owned();
            let region = v
                .get("region")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("")
                .to_owned();
            let country = v
                .get("country")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("")
                .to_owned();
            let primary = if !city.is_empty() {
                city.clone()
            } else if !region.is_empty() {
                region.clone()
            } else {
                "当前位置".to_owned()
            };
            let detail = match (region.is_empty(), city.is_empty()) {
                (false, false) if region != city => format!("{region} · {city}"),
                (_, false) if !country.is_empty() => format!("{country} · {city}"),
                (false, true) => region,
                _ => primary.clone(),
            };
            let lat = v.get("latitude").and_then(|x| {
                x.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| x.as_f64())
            });
            let lon = v.get("longitude").and_then(|x| {
                x.as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| x.as_f64())
            });
            if let (Some(lat), Some(lon)) = (lat, lon) {
                return Some((primary, detail, lat, lon));
            }
        }
    }
    None
}

/// Fetches weather for a specifically saved coordinate city (or falls back to city override / auto IP).
pub fn fetch_weather_for_saved_city(
    saved: Option<&xz_core::SavedWeatherCity>,
    city_override: Option<&str>,
    force_refresh: bool,
) -> WeatherSnapshot {
    fetch_weather_for_saved_city_with_provider(
        saved,
        city_override,
        WeatherProvider::Auto,
        force_refresh,
    )
}

/// Fetches weather from the requested forecast platform (with automatic failover on outage).
pub fn fetch_weather_for_saved_city_with_provider(
    saved: Option<&xz_core::SavedWeatherCity>,
    city_override: Option<&str>,
    provider: WeatherProvider,
    force_refresh: bool,
) -> WeatherSnapshot {
    if let Some(loc) = saved {
        let key = format!(
            "coord:{:.3},{:.3}|p:{}",
            loc.latitude,
            loc.longitude,
            provider.slug()
        );
        let now = now_unix_sec();
        let cached = load_cached_weather();
        if !force_refresh {
            if let Some(c) = &cached {
                if c.query_city_override == key
                    && now.saturating_sub(c.fetched_unix_sec) < CACHE_TTL_SECS
                {
                    return c.clone();
                }
            }
        }
        #[cfg(windows)]
        {
            if let Some(mut snap) = fetch_with_provider_failover(
                provider,
                &loc.name,
                loc.latitude,
                loc.longitude,
                &key,
                now,
            ) {
                snap.location_detail = if !loc.display_name.is_empty() {
                    loc.display_name.clone()
                } else if !loc.admin1.is_empty() {
                    format!("{} · {}", loc.admin1, loc.name)
                } else {
                    loc.name.clone()
                };
                save_cached_weather(&snap);
                return snap;
            }
        }
        return cached.unwrap_or_default();
    }
    fetch_weather_snapshot_with_provider(city_override, provider, force_refresh)
}

/// Fetches fresh weather or returns valid 30-minute disk cache; gracefully falls back offline.
pub fn fetch_weather_snapshot(city_override: Option<&str>, force_refresh: bool) -> WeatherSnapshot {
    fetch_weather_snapshot_with_provider(city_override, WeatherProvider::Auto, force_refresh)
}

pub fn fetch_weather_snapshot_with_provider(
    city_override: Option<&str>,
    provider: WeatherProvider,
    force_refresh: bool,
) -> WeatherSnapshot {
    let override_norm = city_override.unwrap_or("").trim().to_owned();
    let cache_key = format!("{}|p:{}", override_norm, provider.slug());
    let now = now_unix_sec();
    let cached = load_cached_weather();
    if !force_refresh {
        if let Some(c) = &cached {
            if c.query_city_override == cache_key
                && now.saturating_sub(c.fetched_unix_sec) < CACHE_TTL_SECS
            {
                return c.clone();
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some((city, detail, lat, lon)) = resolve_location(&override_norm) {
            if let Some(mut snap) =
                fetch_with_provider_failover(provider, &city, lat, lon, &cache_key, now)
            {
                snap.location_detail = detail;
                save_cached_weather(&snap);
                return snap;
            }
        }
    }

    cached.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmo_codes_and_solar_arc_bounds_behave_cleanly() {
        assert_eq!(weather_code_label(0), ("晴", WeatherIconKind::ClearDay));
        assert_eq!(weather_code_label(63), ("雨", WeatherIconKind::Rain));
        assert_eq!(weather_code_label(95), ("雷阵雨", WeatherIconKind::Thunder));
        assert_eq!(uv_index_label(4.2), "中等");

        let (pre, day_pre) = solar_arc_progress(5, 0, "07:00", "18:00");
        assert!(!day_pre && pre < 0.16);
        let (noon, day_noon) = solar_arc_progress(12, 30, "07:00", "18:00");
        assert!(day_noon && (noon - 0.50).abs() < 0.03);
        let (post, day_post) = solar_arc_progress(21, 0, "07:00", "18:00");
        assert!(!day_post && post > 0.85);
    }

    #[test]
    fn parses_open_meteo_forecast_payload() {
        let sample = br#"{
            "current": {
                "time": "2026-12-10T10:00",
                "temperature_2m": 15.2,
                "apparent_temperature": 13.4,
                "is_day": 1,
                "weather_code": 2,
                "wind_speed_10m": 13.0
            },
            "hourly": {
                "time": ["2026-12-10T10:00", "2026-12-10T11:00", "2026-12-10T12:00"],
                "temperature_2m": [15.2, 16.0, 17.4],
                "precipitation_probability": [5, 10, 20],
                "weather_code": [2, 1, 0],
                "is_day": [1, 1, 1]
            },
            "daily": {
                "time": ["2026-12-10", "2026-12-11"],
                "weather_code": [2, 61],
                "temperature_2m_max": [19.0, 17.5],
                "temperature_2m_min": [8.0, 9.0],
                "sunrise": ["2026-12-10T07:28", "2026-12-11T07:29"],
                "sunset": ["2026-12-10T17:55", "2026-12-11T17:55"],
                "uv_index_max": [4.1, 2.8]
            }
        }"#;
        let parsed = parse_open_meteo_response(
            sample,
            "北碚区".into(),
            29.8,
            106.4,
            String::new(),
            "中国气象局 CMA",
            1700000000,
        )
        .expect("must parse Open-Meteo JSON");
        assert_eq!(parsed.city, "北碚区");
        assert_eq!(parsed.provider_label, "中国气象局 CMA");
        assert_eq!(parsed.sunrise, "07:28");
        assert_eq!(parsed.sunset, "17:55");
        assert_eq!(parsed.hourly.len(), 3);
        assert_eq!(parsed.daily.len(), 2);
        assert_eq!(parsed.daily[0].day_label, "今天");
        assert_eq!(parsed.precip_prob, 5);
    }

    #[test]
    fn parses_open_meteo_geocoding_city_search_candidates() {
        let json = r#"{"results":[
            {"name":"北碚区","admin1":"重庆市","country":"中国","latitude":29.825,"longitude":106.437},
            {"name":"Tokyo","admin1":"Tokyo","country":"Japan","latitude":35.6895,"longitude":139.6917}
        ]}"#.as_bytes();
        let opts = parse_geocoding_results(json);
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].display_name, "北碚区 · 重庆市");
        assert_eq!(opts[1].display_name, "Tokyo · Japan");
    }

    #[test]
    fn parses_nominatim_chinese_county_yuzhong_and_deduplicates_candidates() {
        let json = r#"[
            {
                "lat": "36.0079020",
                "lon": "104.1988820",
                "name": "榆中县",
                "display_name": "榆中县, 兰州市, 甘肃省, 中国",
                "address": {
                    "county": "榆中县",
                    "city": "兰州市",
                    "state": "甘肃省",
                    "country": "中国"
                }
            }
        ]"#
        .as_bytes();
        let opts = parse_nominatim_results(json);
        assert_eq!(opts.len(), 1);
        assert_eq!(opts[0].name, "榆中县");
        assert_eq!(opts[0].display_name, "榆中县 · 兰州市 · 甘肃省");
        assert!((opts[0].latitude - 36.0079).abs() < 0.001);

        let alts = fallback_cjk_queries("甘肃省兰州市榆中县");
        assert!(alts.iter().any(|s| s == "榆中县"));
        assert!(alts.iter().any(|s| s == "榆中"));

        // Nearby duplicate is collapsed cleanly.
        let dup = vec![WeatherLocationOption {
            name: "Yuzhong".into(),
            display_name: "Yuzhong · Gansu".into(),
            admin1: "Gansu".into(),
            country: "China".into(),
            latitude: 36.01,
            longitude: 104.20,
        }];
        let merged = merge_location_candidates(opts, dup, 6);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].name, "榆中县");
    }

    #[test]
    fn parses_met_norway_and_wttr_and_routes_china_auto_to_cma() {
        assert_eq!(
            provider_failover_chain(WeatherProvider::Auto, 36.0079, 104.1988)[0],
            WeatherProvider::CmaChina
        );
        assert_eq!(
            provider_failover_chain(WeatherProvider::Auto, 51.5074, -0.1278)[0],
            WeatherProvider::OpenMeteo
        );

        let met_json = br#"{
            "properties": {
                "timeseries": [
                    {
                        "time": "2026-12-15T06:00:00Z",
                        "data": {
                            "instant": { "details": { "air_temperature": -2.4, "wind_speed": 3.0 } },
                            "next_1_hours": {
                                "summary": { "symbol_code": "partlycloudy_day" },
                                "details": { "precipitation_amount": 0.0 }
                            }
                        }
                    },
                    {
                        "time": "2026-12-15T07:00:00Z",
                        "data": {
                            "instant": { "details": { "air_temperature": -1.1, "wind_speed": 2.5 } },
                            "next_1_hours": {
                                "summary": { "symbol_code": "clearsky_day" },
                                "details": { "precipitation_amount": 0.0 }
                            }
                        }
                    }
                ]
            }
        }"#;
        let met = parse_met_norway_response(
            met_json,
            "榆中县".into(),
            36.0079,
            104.1988,
            "coord:36.008,104.199|p:met-no".into(),
            1700000000,
        )
        .expect("must parse MET Norway JSON");
        assert_eq!(met.provider_label, "MET Norway");
        assert_eq!(met.hourly.len(), 2);
        assert_eq!(met.daily.len(), 1);
        assert!((met.temp_c - (-2.4)).abs() < 0.01);

        let wttr_json = r#"{
            "current_condition": [{
                "temp_C": "-1",
                "FeelsLikeC": "-5",
                "windspeedKmph": "14",
                "uvIndex": "3",
                "weatherCode": "116",
                "lang_zh": [{"value": "局部多云"}]
            }],
            "weather": [{
                "date": "2026-12-15",
                "maxtempC": "4",
                "mintempC": "-8",
                "astronomy": [{"sunrise": "08:06 AM", "sunset": "05:52 PM"}],
                "hourly": [
                    {"time": "0", "tempC": "-6", "weatherCode": "113", "chanceofrain": "5"},
                    {"time": "1200", "tempC": "2", "weatherCode": "116", "chanceofrain": "10"}
                ]
            }]
        }"#
        .as_bytes();
        let wttr = parse_wttr_response(
            wttr_json,
            "榆中县".into(),
            36.0079,
            104.1988,
            "coord:36.008,104.199|p:wttr".into(),
            1700000000,
        )
        .expect("must parse Wttr.in JSON");
        assert_eq!(wttr.provider_label, "Wttr.in");
        assert_eq!(wttr.condition_text, "局部多云");
        assert_eq!(wttr.sunrise, "08:06");
        assert_eq!(wttr.sunset, "17:52");
        assert_eq!(wttr.daily.len(), 1);
        assert_eq!(wttr.hourly.len(), 2);
    }

    #[test]
    #[ignore = "live network check for Chinese county geocoding and all 4 weather platforms"]
    fn live_yuzhong_search_and_all_four_providers() {
        let hits1 = search_weather_locations("榆中县", "zh");
        assert!(!hits1.is_empty(), "榆中县 must return at least 1 hit");
        println!("SEARCH [榆中县]: {:?}", hits1[0]);

        let hits2 = search_weather_locations("甘肃省兰州市榆中县", "zh");
        assert!(
            !hits2.is_empty(),
            "甘肃省兰州市榆中县 must return at least 1 hit"
        );
        println!("SEARCH [甘肃省兰州市榆中县]: {:?}", hits2[0]);

        let saved = xz_core::SavedWeatherCity {
            name: hits1[0].name.clone(),
            display_name: hits1[0].display_name.clone(),
            admin1: hits1[0].admin1.clone(),
            country: hits1[0].country.clone(),
            latitude: hits1[0].latitude,
            longitude: hits1[0].longitude,
        };
        for prov in [
            WeatherProvider::CmaChina,
            WeatherProvider::OpenMeteo,
            WeatherProvider::MetNorway,
            WeatherProvider::WttrIn,
        ] {
            let snap = fetch_weather_for_saved_city_with_provider(Some(&saved), None, prov, true);
            assert!(snap.live, "provider {prov:?} must return live weather");
            println!(
                "LIVE [{prov:?}] -> provider_label={} city={} temp={:.1}C cond={} daily={} hourly={}",
                snap.provider_label,
                snap.location_detail,
                snap.temp_c,
                snap.condition_text,
                snap.daily.len(),
                snap.hourly.len()
            );
        }
    }
}
