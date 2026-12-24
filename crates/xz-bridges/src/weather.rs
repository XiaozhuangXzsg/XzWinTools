//! Zero-key pure-Rust HTTPS multi-platform weather & astronomical sunrise/sunset provider.
//! Supports China CMA GRAPES, Open-Meteo Global, MET Norway (Yr.no), and Wttr.in with
//! automatic failover, plus dual-engine Nominatim + Open-Meteo city/county/district geocoding.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use xz_core::{app_data_dir, WeatherProvider};

const CACHE_TTL_SECS: u64 = 30 * 60;
const WEATHER_BODY_LIMIT: usize = 384 * 1024;
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const SEARCH_CACHE_MAX: usize = 64;
const CITY_CACHE_MAX: usize = 24;
#[cfg(windows)]
const SEARCH_TIMEOUT_MS: i32 = 2200;
#[cfg(windows)]
const SEARCH_DEADLINE: Duration = Duration::from_millis(3500);
#[cfg(windows)]
const WEATHER_USER_AGENT: &str =
    "XzIsland-Native/6.6 (+https://github.com/XiaozhuangXzsg/XzWinTools)";
#[cfg(windows)]
const WEATHER_JSON_HEADERS: &str = "Accept: application/json\r\n";

struct BuiltinCityEntry {
    name: &'static str,
    admin1: &'static str,
    country: &'static str,
    aliases: &'static str,
    latitude: f64,
    longitude: f64,
}

/// Curated zero-latency local index of Chinese provincial capitals, major prefectures/counties,
/// and global hubs so interactive city search shows instant candidates in <1ms while live APIs race.
const BUILTIN_CITIES: &[BuiltinCityEntry] = &[
    BuiltinCityEntry {
        name: "北京",
        admin1: "北京市",
        country: "中国",
        aliases: "beijing bj 朝阳 海淀",
        latitude: 39.9042,
        longitude: 116.4074,
    },
    BuiltinCityEntry {
        name: "上海",
        admin1: "上海市",
        country: "中国",
        aliases: "shanghai sh 浦东 徐汇",
        latitude: 31.2304,
        longitude: 121.4737,
    },
    BuiltinCityEntry {
        name: "广州",
        admin1: "广东省",
        country: "中国",
        aliases: "guangzhou gz 天河 越秀",
        latitude: 23.1291,
        longitude: 113.2644,
    },
    BuiltinCityEntry {
        name: "深圳",
        admin1: "广东省",
        country: "中国",
        aliases: "shenzhen sz 南山 福田",
        latitude: 22.5431,
        longitude: 114.0579,
    },
    BuiltinCityEntry {
        name: "杭州",
        admin1: "浙江省",
        country: "中国",
        aliases: "hangzhou hz 西湖 余杭",
        latitude: 30.2741,
        longitude: 120.1551,
    },
    BuiltinCityEntry {
        name: "成都",
        admin1: "四川省",
        country: "中国",
        aliases: "chengdu cd 锦江 武侯",
        latitude: 30.5728,
        longitude: 104.0668,
    },
    BuiltinCityEntry {
        name: "重庆",
        admin1: "重庆市",
        country: "中国",
        aliases: "chongqing cq 渝中 南岸",
        latitude: 29.5630,
        longitude: 106.5516,
    },
    BuiltinCityEntry {
        name: "南京",
        admin1: "江苏省",
        country: "中国",
        aliases: "nanjing nj 鼓楼 玄武",
        latitude: 32.0603,
        longitude: 118.7969,
    },
    BuiltinCityEntry {
        name: "苏州",
        admin1: "江苏省",
        country: "中国",
        aliases: "suzhou 昆山 姑苏",
        latitude: 31.2989,
        longitude: 120.5853,
    },
    BuiltinCityEntry {
        name: "武汉",
        admin1: "湖北省",
        country: "中国",
        aliases: "wuhan wh 武昌 汉口",
        latitude: 30.5928,
        longitude: 114.3055,
    },
    BuiltinCityEntry {
        name: "西安",
        admin1: "陕西省",
        country: "中国",
        aliases: "xian xi'an 雁塔 碑林",
        latitude: 34.3416,
        longitude: 108.9398,
    },
    BuiltinCityEntry {
        name: "天津",
        admin1: "天津市",
        country: "中国",
        aliases: "tianjin tj 和平 滨海",
        latitude: 39.0842,
        longitude: 117.2009,
    },
    BuiltinCityEntry {
        name: "郑州",
        admin1: "河南省",
        country: "中国",
        aliases: "zhengzhou zz 金水",
        latitude: 34.7466,
        longitude: 113.6253,
    },
    BuiltinCityEntry {
        name: "长沙",
        admin1: "湖南省",
        country: "中国",
        aliases: "changsha cs 岳麓 芙蓉",
        latitude: 28.2282,
        longitude: 112.9388,
    },
    BuiltinCityEntry {
        name: "青岛",
        admin1: "山东省",
        country: "中国",
        aliases: "qingdao qd 市南 崂山",
        latitude: 36.0671,
        longitude: 120.3826,
    },
    BuiltinCityEntry {
        name: "济南",
        admin1: "山东省",
        country: "中国",
        aliases: "jinan jn 历下",
        latitude: 36.6512,
        longitude: 117.1201,
    },
    BuiltinCityEntry {
        name: "沈阳",
        admin1: "辽宁省",
        country: "中国",
        aliases: "shenyang sy 沈河",
        latitude: 41.8057,
        longitude: 123.4315,
    },
    BuiltinCityEntry {
        name: "大连",
        admin1: "辽宁省",
        country: "中国",
        aliases: "dalian dl 中山",
        latitude: 38.9140,
        longitude: 121.6147,
    },
    BuiltinCityEntry {
        name: "哈尔滨",
        admin1: "黑龙江省",
        country: "中国",
        aliases: "harbin haerbin hrb 南岗",
        latitude: 45.8038,
        longitude: 126.5349,
    },
    BuiltinCityEntry {
        name: "长春",
        admin1: "吉林省",
        country: "中国",
        aliases: "changchun cc 朝阳",
        latitude: 43.8171,
        longitude: 125.3235,
    },
    BuiltinCityEntry {
        name: "福州",
        admin1: "福建省",
        country: "中国",
        aliases: "fuzhou fz 鼓楼",
        latitude: 26.0745,
        longitude: 119.2965,
    },
    BuiltinCityEntry {
        name: "厦门",
        admin1: "福建省",
        country: "中国",
        aliases: "xiamen xm 思明 湖里",
        latitude: 24.4798,
        longitude: 118.0894,
    },
    BuiltinCityEntry {
        name: "合肥",
        admin1: "安徽省",
        country: "中国",
        aliases: "hefei hf 庐阳 蜀山",
        latitude: 31.8206,
        longitude: 117.2272,
    },
    BuiltinCityEntry {
        name: "南昌",
        admin1: "江西省",
        country: "中国",
        aliases: "nanchang nc 东湖",
        latitude: 28.6820,
        longitude: 115.8579,
    },
    BuiltinCityEntry {
        name: "昆明",
        admin1: "云南省",
        country: "中国",
        aliases: "kunming km 五华",
        latitude: 25.0389,
        longitude: 102.7183,
    },
    BuiltinCityEntry {
        name: "贵阳",
        admin1: "贵州省",
        country: "中国",
        aliases: "guiyang gy 南明",
        latitude: 26.6470,
        longitude: 106.6302,
    },
    BuiltinCityEntry {
        name: "南宁",
        admin1: "广西壮族自治区",
        country: "中国",
        aliases: "nanning nn 青秀",
        latitude: 22.8170,
        longitude: 108.3665,
    },
    BuiltinCityEntry {
        name: "海口",
        admin1: "海南省",
        country: "中国",
        aliases: "haikou hk 美兰",
        latitude: 20.0440,
        longitude: 110.1999,
    },
    BuiltinCityEntry {
        name: "三亚",
        admin1: "海南省",
        country: "中国",
        aliases: "sanya 吉阳 天涯",
        latitude: 18.2528,
        longitude: 109.5119,
    },
    BuiltinCityEntry {
        name: "石家庄",
        admin1: "河北省",
        country: "中国",
        aliases: "shijiazhuang sjz 长安",
        latitude: 38.0428,
        longitude: 114.5149,
    },
    BuiltinCityEntry {
        name: "太原",
        admin1: "山西省",
        country: "中国",
        aliases: "taiyuan ty 小店",
        latitude: 37.8706,
        longitude: 112.5489,
    },
    BuiltinCityEntry {
        name: "呼和浩特",
        admin1: "内蒙古自治区",
        country: "中国",
        aliases: "hohhot huhehaote 新城",
        latitude: 40.8426,
        longitude: 111.7492,
    },
    BuiltinCityEntry {
        name: "兰州",
        admin1: "甘肃省",
        country: "中国",
        aliases: "lanzhou lz 城关 七里河 安宁",
        latitude: 36.0611,
        longitude: 103.8343,
    },
    BuiltinCityEntry {
        name: "榆中县",
        admin1: "兰州市 · 甘肃省",
        country: "中国",
        aliases: "yuzhong 甘肃省兰州市榆中县 榆中",
        latitude: 35.8442,
        longitude: 104.1145,
    },
    BuiltinCityEntry {
        name: "天水",
        admin1: "甘肃省",
        country: "中国",
        aliases: "tianshui 秦州 麦积",
        latitude: 34.5809,
        longitude: 105.7249,
    },
    BuiltinCityEntry {
        name: "西宁",
        admin1: "青海省",
        country: "中国",
        aliases: "xining xn 城中",
        latitude: 36.6171,
        longitude: 101.7782,
    },
    BuiltinCityEntry {
        name: "银川",
        admin1: "宁夏回族自治区",
        country: "中国",
        aliases: "yinchuan yc 兴庆",
        latitude: 38.4872,
        longitude: 106.2309,
    },
    BuiltinCityEntry {
        name: "乌鲁木齐",
        admin1: "新疆维吾尔自治区",
        country: "中国",
        aliases: "urumqi wulumuqi 天山",
        latitude: 43.8256,
        longitude: 87.6168,
    },
    BuiltinCityEntry {
        name: "拉萨",
        admin1: "西藏自治区",
        country: "中国",
        aliases: "lhasa lasa 城关",
        latitude: 29.6500,
        longitude: 91.1000,
    },
    BuiltinCityEntry {
        name: "宁波",
        admin1: "浙江省",
        country: "中国",
        aliases: "ningbo nb 海曙 鄞州",
        latitude: 29.8683,
        longitude: 121.5440,
    },
    BuiltinCityEntry {
        name: "温州",
        admin1: "浙江省",
        country: "中国",
        aliases: "wenzhou wz 鹿城",
        latitude: 28.0006,
        longitude: 120.6721,
    },
    BuiltinCityEntry {
        name: "无锡",
        admin1: "江苏省",
        country: "中国",
        aliases: "wuxi wx 梁溪",
        latitude: 31.4912,
        longitude: 120.3119,
    },
    BuiltinCityEntry {
        name: "佛山",
        admin1: "广东省",
        country: "中国",
        aliases: "foshan fs 禅城 顺德",
        latitude: 23.0215,
        longitude: 113.1214,
    },
    BuiltinCityEntry {
        name: "东莞",
        admin1: "广东省",
        country: "中国",
        aliases: "dongguan dg 南城",
        latitude: 23.0207,
        longitude: 113.7518,
    },
    BuiltinCityEntry {
        name: "珠海",
        admin1: "广东省",
        country: "中国",
        aliases: "zhuhai zh 香洲",
        latitude: 22.2707,
        longitude: 113.5767,
    },
    BuiltinCityEntry {
        name: "香港",
        admin1: "香港特别行政区",
        country: "中国",
        aliases: "hong kong hongkong hk",
        latitude: 22.3193,
        longitude: 114.1694,
    },
    BuiltinCityEntry {
        name: "澳门",
        admin1: "澳门特别行政区",
        country: "中国",
        aliases: "macau macao mo",
        latitude: 22.1987,
        longitude: 113.5439,
    },
    BuiltinCityEntry {
        name: "台北",
        admin1: "台湾省",
        country: "中国",
        aliases: "taipei taibei",
        latitude: 25.0330,
        longitude: 121.5654,
    },
    BuiltinCityEntry {
        name: "东京",
        admin1: "东京都",
        country: "日本",
        aliases: "tokyo dongjing jp",
        latitude: 35.6762,
        longitude: 139.6503,
    },
    BuiltinCityEntry {
        name: "大阪",
        admin1: "大阪府",
        country: "日本",
        aliases: "osaka daban",
        latitude: 34.6937,
        longitude: 135.5023,
    },
    BuiltinCityEntry {
        name: "京都",
        admin1: "京都府",
        country: "日本",
        aliases: "kyoto jingdu",
        latitude: 35.0116,
        longitude: 135.7681,
    },
    BuiltinCityEntry {
        name: "首尔",
        admin1: "首尔特别市",
        country: "韩国",
        aliases: "seoul shouer kr",
        latitude: 37.5665,
        longitude: 126.9780,
    },
    BuiltinCityEntry {
        name: "新加坡",
        admin1: "新加坡",
        country: "新加坡",
        aliases: "singapore xinjiapo sg",
        latitude: 1.3521,
        longitude: 103.8198,
    },
    BuiltinCityEntry {
        name: "曼谷",
        admin1: "曼谷",
        country: "泰国",
        aliases: "bangkok mangu",
        latitude: 13.7563,
        longitude: 100.5018,
    },
    BuiltinCityEntry {
        name: "悉尼",
        admin1: "新南威尔士州",
        country: "澳大利亚",
        aliases: "sydney xini au",
        latitude: -33.8688,
        longitude: 151.2093,
    },
    BuiltinCityEntry {
        name: "墨尔本",
        admin1: "维多利亚州",
        country: "澳大利亚",
        aliases: "melbourne moerben",
        latitude: -37.8136,
        longitude: 144.9631,
    },
    BuiltinCityEntry {
        name: "伦敦",
        admin1: "英格兰",
        country: "英国",
        aliases: "london lundun uk",
        latitude: 51.5072,
        longitude: -0.1276,
    },
    BuiltinCityEntry {
        name: "巴黎",
        admin1: "法兰西岛",
        country: "法国",
        aliases: "paris bali fr",
        latitude: 48.8566,
        longitude: 2.3522,
    },
    BuiltinCityEntry {
        name: "柏林",
        admin1: "柏林",
        country: "德国",
        aliases: "berlin bolin de",
        latitude: 52.5200,
        longitude: 13.4050,
    },
    BuiltinCityEntry {
        name: "纽约",
        admin1: "纽约州",
        country: "美国",
        aliases: "new york newyork nyc niuyue",
        latitude: 40.7128,
        longitude: -74.0060,
    },
    BuiltinCityEntry {
        name: "洛杉矶",
        admin1: "加利福尼亚州",
        country: "美国",
        aliases: "los angeles la luoshanji",
        latitude: 34.0522,
        longitude: -118.2437,
    },
    BuiltinCityEntry {
        name: "旧金山",
        admin1: "加利福尼亚州",
        country: "美国",
        aliases: "san francisco sf jiujinshan",
        latitude: 37.7749,
        longitude: -122.4194,
    },
    BuiltinCityEntry {
        name: "西雅图",
        admin1: "华盛顿州",
        country: "美国",
        aliases: "seattle xiyatu",
        latitude: 47.6062,
        longitude: -122.3321,
    },
    BuiltinCityEntry {
        name: "多伦多",
        admin1: "安大略省",
        country: "加拿大",
        aliases: "toronto duolunduo ca",
        latitude: 43.6532,
        longitude: -79.3832,
    },
    BuiltinCityEntry {
        name: "温哥华",
        admin1: "不列颠哥伦比亚省",
        country: "加拿大",
        aliases: "vancouver wengehua",
        latitude: 49.2827,
        longitude: -123.1207,
    },
];

type SearchCacheMap = HashMap<String, (Instant, Vec<WeatherLocationOption>)>;
static SEARCH_CACHE: OnceLock<Mutex<SearchCacheMap>> = OnceLock::new();
static CITY_SNAP_CACHE: OnceLock<Mutex<HashMap<String, WeatherSnapshot>>> = OnceLock::new();

fn search_cache() -> &'static Mutex<SearchCacheMap> {
    SEARCH_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn city_snap_cache() -> &'static Mutex<HashMap<String, WeatherSnapshot>> {
    CITY_SNAP_CACHE.get_or_init(|| {
        let map = fs::read(cities_cache_path())
            .ok()
            .and_then(|bytes| {
                serde_json::from_slice::<HashMap<String, WeatherSnapshot>>(&bytes).ok()
            })
            .unwrap_or_default();
        Mutex::new(map)
    })
}

/// Instant (<1ms) offline search over curated Chinese cities/counties & global hubs.
pub fn search_local_weather_locations(query: &str) -> Vec<WeatherLocationOption> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let fallbacks: Vec<String> = fallback_cjk_queries(query)
        .into_iter()
        .map(|s| s.to_lowercase())
        .collect();
    let mut scored: Vec<(u8, WeatherLocationOption)> = Vec::new();
    for entry in BUILTIN_CITIES {
        let name_l = entry.name.to_lowercase();
        let admin_l = entry.admin1.to_lowercase();
        let country_l = entry.country.to_lowercase();
        let aliases_l = entry.aliases.to_lowercase();
        let score = if name_l == q {
            0
        } else if name_l.starts_with(&q) {
            1
        } else if fallbacks
            .iter()
            .any(|f| name_l == *f || name_l.starts_with(f))
        {
            2
        } else if aliases_l
            .split_whitespace()
            .any(|tok| tok == q || tok.starts_with(&q))
        {
            3
        } else if name_l.contains(&q)
            || admin_l.contains(&q)
            || aliases_l.contains(&q)
            || country_l == q
        {
            4
        } else if fallbacks
            .iter()
            .any(|f| name_l.contains(f) || aliases_l.contains(f))
        {
            5
        } else {
            continue;
        };
        let display_name = if entry.admin1.is_empty() || entry.admin1 == entry.name {
            format!("{} · {}", entry.name, entry.country)
        } else {
            format!("{} · {}", entry.name, entry.admin1)
        };
        scored.push((
            score,
            WeatherLocationOption {
                name: entry.name.to_owned(),
                display_name,
                admin1: entry.admin1.to_owned(),
                country: entry.country.to_owned(),
                latitude: entry.latitude,
                longitude: entry.longitude,
            },
        ));
    }
    scored.sort_by_key(|(s, _)| *s);
    scored.into_iter().take(8).map(|(_, o)| o).collect()
}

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

fn cities_cache_path() -> PathBuf {
    app_data_dir().join("weather_cities_cache.json")
}

pub fn weather_cache_key(
    saved: Option<&xz_core::SavedWeatherCity>,
    city_override: Option<&str>,
    provider: WeatherProvider,
) -> String {
    if let Some(loc) = saved {
        format!(
            "coord:{:.3},{:.3}|p:{}",
            loc.latitude,
            loc.longitude,
            provider.slug()
        )
    } else {
        format!(
            "{}|p:{}",
            city_override.unwrap_or("").trim(),
            provider.slug()
        )
    }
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

/// Looks up the latest cached `WeatherSnapshot` for a specific saved city (or auto location),
/// matching either exact provider key or any cached provider for the same coordinates.
pub fn load_cached_weather_for_city(
    saved: Option<&xz_core::SavedWeatherCity>,
    city_override: Option<&str>,
    provider: WeatherProvider,
) -> Option<WeatherSnapshot> {
    let exact_key = weather_cache_key(saved, city_override, provider);
    let prefix = saved.map(|loc| format!("coord:{:.3},{:.3}|", loc.latitude, loc.longitude));
    if let Ok(map) = city_snap_cache().lock() {
        if let Some(snap) = map.get(&exact_key) {
            return Some(snap.clone());
        }
        if let Some(ref pfx) = prefix {
            if let Some((_, snap)) = map.iter().find(|(k, _)| k.starts_with(pfx)) {
                return Some(snap.clone());
            }
        } else if city_override.unwrap_or("").trim().is_empty() {
            if let Some((_, snap)) = map.iter().find(|(k, _)| k.starts_with("|p:")) {
                return Some(snap.clone());
            }
        }
    }
    load_cached_weather().filter(|c| {
        c.query_city_override == exact_key
            || prefix
                .as_ref()
                .is_some_and(|pfx| c.query_city_override.starts_with(pfx))
            || (saved.is_none()
                && city_override.unwrap_or("").trim().is_empty()
                && c.query_city_override.starts_with("|p:"))
    })
}

fn save_cached_weather(snap: &WeatherSnapshot) {
    if let Ok(bytes) = serde_json::to_vec_pretty(snap) {
        let _ = xz_core::atomic_write_bytes(&cache_path(), &bytes);
    }
    if !snap.query_city_override.is_empty() {
        if let Ok(mut map) = city_snap_cache().lock() {
            map.insert(snap.query_city_override.clone(), snap.clone());
            if map.len() > CITY_CACHE_MAX {
                let oldest = map
                    .iter()
                    .min_by_key(|(_, v)| v.fetched_unix_sec)
                    .map(|(k, _)| k.clone());
                if let Some(k) = oldest {
                    map.remove(&k);
                }
            }
            if let Ok(bytes) = serde_json::to_vec(&*map) {
                let _ = xz_core::atomic_write_bytes(&cities_cache_path(), &bytes);
            }
        }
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

fn normalize_weather_api_lang(lang: &str) -> &'static str {
    if lang.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("en")) {
        "en"
    } else {
        "zh"
    }
}

/// Searches cities, counties, and districts worldwide with:
/// 1. 0ms session memory cache & <1ms built-in Chinese/global city index;
/// 2. Parallel racing across Open-Meteo + OpenStreetMap Nominatim with tight interactive timeouts;
/// 3. Progressive `on_batch(results, is_final)` updates so UI displays hits as soon as the fastest source responds.
pub fn search_weather_locations_progressive<F>(query: &str, lang: &str, mut on_batch: F)
where
    F: FnMut(Vec<WeatherLocationOption>, bool),
{
    let trimmed = query.trim();
    if trimmed.is_empty() {
        on_batch(Vec::new(), true);
        return;
    }
    let api_lang = normalize_weather_api_lang(lang);
    let cache_key = format!("{}|{}", trimmed.to_lowercase(), api_lang);
    if let Ok(cache) = search_cache().lock() {
        if let Some((ts, cached)) = cache.get(&cache_key) {
            if ts.elapsed() < SEARCH_CACHE_TTL {
                on_batch(cached.clone(), true);
                return;
            }
        }
    }

    let local = search_local_weather_locations(trimmed);
    if !local.is_empty() {
        on_batch(local.clone(), false);
    }

    #[cfg(windows)]
    {
        use std::sync::mpsc;

        static SEARCH_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let my_gen = SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        // 180ms 键入防抖：若用户在窗口期内继续输入，直接放弃旧代次远程检索，杜绝线程风暴与 429 限流
        std::thread::sleep(Duration::from_millis(180));
        if SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen {
            return;
        }
        let has_non_ascii = !trimmed.is_ascii();
        let q_nom = trimmed.to_owned();
        let q_om = trimmed.to_owned();
        let lang_nom = api_lang.to_owned();
        let lang_om = api_lang.to_owned();
        let (tx, rx) = mpsc::channel::<(bool, Vec<WeatherLocationOption>)>();

        let tx_om = tx.clone();
        let _ = std::thread::Builder::new()
            .name("xz-geo-om".into())
            .spawn(move || {
                if SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen {
                    return;
                }
                let query_om = |q: &str| -> Vec<WeatherLocationOption> {
                    let encoded = url_encode_query(q);
                    let url = format!(
                        "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=6&language={lang_om}&format=json"
                    );
                    crate::winhttp::get_public_https_with_headers_and_timeout(
                        &url,
                        WEATHER_USER_AGENT,
                        WEATHER_JSON_HEADERS,
                        64 * 1024,
                        SEARCH_TIMEOUT_MS,
                        SEARCH_DEADLINE,
                    )
                    .map(|bytes| parse_geocoding_results(&bytes))
                    .unwrap_or_default()
                };
                let mut hits = query_om(&q_om);
                if hits.is_empty()
                    && has_non_ascii
                    && SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) == my_gen
                {
                    if let Some(alt) = fallback_cjk_queries(&q_om).into_iter().next() {
                        hits = query_om(&alt);
                    }
                }
                if SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) == my_gen {
                    let _ = tx_om.send((false, hits));
                }
            });

        let _ = std::thread::Builder::new()
            .name("xz-geo-nom".into())
            .spawn(move || {
                if SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) != my_gen {
                    return;
                }
                let query_nom = |q: &str| -> Vec<WeatherLocationOption> {
                    let encoded = url_encode_query(q);
                    let accept_lang = if lang_nom == "en" {
                        "en"
                    } else {
                        "zh-CN,zh;q=0.9,en;q=0.5"
                    };
                    let url = format!(
                        "https://nominatim.openstreetmap.org/search?q={encoded}&format=jsonv2&addressdetails=1&accept-language={accept_lang}&limit=8"
                    );
                    crate::winhttp::get_public_https_with_headers_and_timeout(
                        &url,
                        WEATHER_USER_AGENT,
                        WEATHER_JSON_HEADERS,
                        128 * 1024,
                        SEARCH_TIMEOUT_MS,
                        SEARCH_DEADLINE,
                    )
                    .map(|bytes| parse_nominatim_results(&bytes))
                    .unwrap_or_default()
                };
                let mut hits = query_nom(&q_nom);
                if hits.is_empty()
                    && has_non_ascii
                    && SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) == my_gen
                {
                    if let Some(alt) = fallback_cjk_queries(&q_nom).into_iter().next() {
                        hits = query_nom(&alt);
                    }
                }
                if SEARCH_GEN.load(std::sync::atomic::Ordering::Acquire) == my_gen {
                    let _ = tx.send((true, hits));
                }
            });

        let mut om_hits: Vec<WeatherLocationOption> = Vec::new();
        let mut nom_hits: Vec<WeatherLocationOption> = Vec::new();
        let mut received = 0u8;
        let overall_deadline = Instant::now() + Duration::from_millis(4200);
        while received < 2 {
            let rem = overall_deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            match rx.recv_timeout(rem) {
                Ok((is_nom, hits)) => {
                    received += 1;
                    if is_nom {
                        nom_hits = hits;
                    } else {
                        om_hits = hits;
                    }
                    let primary = if has_non_ascii {
                        merge_location_candidates(local.clone(), nom_hits.clone(), 8)
                    } else {
                        merge_location_candidates(local.clone(), om_hits.clone(), 8)
                    };
                    let combined = if has_non_ascii {
                        merge_location_candidates(primary, om_hits.clone(), 8)
                    } else {
                        merge_location_candidates(primary, nom_hits.clone(), 8)
                    };
                    if received < 2 && !combined.is_empty() {
                        on_batch(combined, false);
                    }
                }
                Err(_) => break,
            }
        }

        let final_list = if has_non_ascii {
            let primary = merge_location_candidates(local, nom_hits, 8);
            merge_location_candidates(primary, om_hits, 8)
        } else {
            let primary = merge_location_candidates(local, om_hits, 8);
            merge_location_candidates(primary, nom_hits, 8)
        };
        if !final_list.is_empty() {
            if let Ok(mut cache) = search_cache().lock() {
                if cache.len() >= SEARCH_CACHE_MAX {
                    if let Some(old_k) = cache
                        .iter()
                        .min_by_key(|(_, (t, _))| *t)
                        .map(|(k, _)| k.clone())
                    {
                        cache.remove(&old_k);
                    }
                }
                cache.insert(cache_key, (Instant::now(), final_list.clone()));
            }
        }
        on_batch(final_list, true);
    }
    #[cfg(not(windows))]
    {
        on_batch(local, true);
    }
}

/// Searches cities, counties, and districts worldwide using local instant index +
/// parallel racing (Open-Meteo + OpenStreetMap Nominatim), merged & deduplicated up to 8 candidates.
pub fn search_weather_locations(query: &str, lang: &str) -> Vec<WeatherLocationOption> {
    let mut out = Vec::new();
    search_weather_locations_progressive(query, lang, |batch, _| {
        out = batch;
    });
    out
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
        let key = weather_cache_key(Some(loc), None, provider);
        let now = now_unix_sec();
        let cached = load_cached_weather_for_city(Some(loc), None, provider);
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
    let cache_key = weather_cache_key(None, Some(&override_norm), provider);
    let now = now_unix_sec();
    let cached = load_cached_weather_for_city(None, Some(&override_norm), provider);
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
    fn local_city_index_returns_instant_cjk_and_global_hits() {
        let yz = search_local_weather_locations("榆中县");
        assert!(!yz.is_empty());
        assert_eq!(yz[0].name, "榆中县");

        let yz_full = search_local_weather_locations("甘肃省兰州市榆中县");
        assert!(yz_full.iter().any(|c| c.name == "榆中县"));

        let tk = search_local_weather_locations("tokyo");
        assert!(!tk.is_empty());
        assert_eq!(tk[0].name, "东京");
    }

    #[test]
    fn weather_api_lang_handles_non_ascii_without_panicking() {
        assert_eq!(normalize_weather_api_lang("en-US"), "en");
        assert_eq!(normalize_weather_api_lang("EN"), "en");
        assert_eq!(normalize_weather_api_lang("中文"), "zh");
        assert_eq!(normalize_weather_api_lang("日"), "zh");
        assert_eq!(normalize_weather_api_lang(""), "zh");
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
