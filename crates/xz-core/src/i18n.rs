//! Lightweight zero-dependency bilingual (`zh-CN` / `en-US`) UI localization helper.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UiLang {
    #[default]
    ZhCn,
    EnUs,
}

impl UiLang {
    pub fn from_code(code: &str) -> Self {
        let trimmed = code.trim();
        if trimmed
            .as_bytes()
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"en"))
        {
            Self::EnUs
        } else {
            Self::ZhCn
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::EnUs => "English",
        }
    }

    pub fn is_en(self) -> bool {
        matches!(self, Self::EnUs)
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }
}

/// Returns `en` when `lang == UiLang::EnUs`, otherwise `zh`.
#[inline]
pub fn tr<'a>(lang: UiLang, zh: &'a str, en: &'a str) -> &'a str {
    if lang.is_en() {
        en
    } else {
        zh
    }
}

/// Formats relative elapsed time in the active UI language (`刚刚` / `Just now`, `6分钟前` / `6m ago`).
pub fn format_relative_time(lang: UiLang, now_ms: u64, ts_ms: u64) -> String {
    let diff_secs = now_ms.saturating_sub(ts_ms) / 1000;
    if diff_secs < 45 {
        return tr(lang, "刚刚", "Just now").to_owned();
    }
    let mins = diff_secs / 60;
    if mins < 60 {
        return if lang.is_en() {
            format!("{mins}m ago")
        } else {
            format!("{mins}分钟前")
        };
    }
    let hours = mins / 60;
    if hours < 24 {
        return if lang.is_en() {
            format!("{hours}h ago")
        } else {
            format!("{hours}小时前")
        };
    }
    let days = hours / 24;
    if lang.is_en() {
        format!("{days}d ago")
    } else {
        format!("{days}天前")
    }
}

/// Bilingual weekday headers starting from Sunday (`0 = Sun .. 6 = Sat`).
pub fn weekday_short_sun0(lang: UiLang, idx: usize) -> &'static str {
    const ZH: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];
    const EN: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
    if lang.is_en() {
        EN[idx % 7]
    } else {
        ZH[idx % 7]
    }
}

/// Bilingual month title (`2026年12月` / `Dec 2026`).
pub fn format_year_month(lang: UiLang, year: i32, month: u32) -> String {
    const EN_MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let idx = month.saturating_sub(1).min(11) as usize;
    if lang.is_en() {
        format!("{} {year}", EN_MONTHS[idx])
    } else {
        format!("{year}年{month}月")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_language_codes_and_formats_relative_time() {
        assert_eq!(UiLang::from_code("zh-CN"), UiLang::ZhCn);
        assert_eq!(UiLang::from_code("en-US"), UiLang::EnUs);
        assert_eq!(UiLang::from_code("EN"), UiLang::EnUs);
        assert_eq!(UiLang::from_code(""), UiLang::ZhCn);
        assert_eq!(tr(UiLang::ZhCn, "外观", "Appearance"), "外观");
        assert_eq!(tr(UiLang::EnUs, "外观", "Appearance"), "Appearance");

        let now = 1_700_000_000_000u64;
        assert_eq!(
            format_relative_time(UiLang::ZhCn, now, now - 10_000),
            "刚刚"
        );
        assert_eq!(
            format_relative_time(UiLang::EnUs, now, now - 10_000),
            "Just now"
        );
        assert_eq!(
            format_relative_time(UiLang::ZhCn, now, now - 6 * 60_000),
            "6分钟前"
        );
        assert_eq!(
            format_relative_time(UiLang::EnUs, now, now - 6 * 60_000),
            "6m ago"
        );
        assert_eq!(format_year_month(UiLang::ZhCn, 2026, 12), "2026年12月");
        assert_eq!(format_year_month(UiLang::EnUs, 2026, 12), "Dec 2026");
    }
}

#[cfg(test)]
#[test]
fn language_codes_accept_localized_names_and_mixed_case() {
    for code in ["中文", "简体中文", "zh-CN", ""] {
        assert_eq!(UiLang::from_code(code), UiLang::ZhCn, "{code:?}");
    }
    for code in ["en", "EN-US"] {
        assert_eq!(UiLang::from_code(code), UiLang::EnUs, "{code:?}");
    }
}
