//! Windows app discovery and notification click-through.

use std::path::{Path, PathBuf};
use xz_core::{
    otp_filter::{classify_source, NoticeSource},
    validate_public_https_url,
};

const ROUTER_ID: &str = "com.xzisland.phone_link_smart_router";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LaunchTarget {
    Qq,
    WeChat,
    WeCom,
    DingTalk,
    Feishu,
    Telegram,
    Discord,
    Mail,
    NeteaseMusic,
    QQMusic,
    Edge,
    Chrome,
    Bilibili,
    YouTube,
    CustomExe(String),
    Url(String),
    PhoneLink,
    Unsupported(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LaunchOutcome {
    Activated(String),
    Launched(String),
    OpenedUrl(String),
    UnsupportedOnWindows(String),
    Failed(String),
}

struct App {
    target: LaunchTarget,
    names: &'static [&'static str],
    #[cfg_attr(not(windows), allow(dead_code))]
    exes: &'static [&'static str],
    #[cfg_attr(not(windows), allow(dead_code))]
    locations: &'static [&'static str],
}

use LaunchTarget::*;
const APPS: &[App] = &[
    App {
        target: QQMusic,
        names: &["QQMusic", "QQ Music", "QQ音乐", "com.tencent.qqmusic"],
        exes: &["QQMusic.exe"],
        locations: &[r"Tencent\QQMusic", "QQMusic"],
    },
    App {
        target: WeCom,
        names: &[
            "WeCom",
            "WXWork",
            "企业微信",
            "WeWork",
            "com.tencent.wework",
        ],
        exes: &["WXWork.exe"],
        locations: &[r"Tencent\WXWork", "WXWork"],
    },
    App {
        target: NeteaseMusic,
        names: &[
            "NetEase Music",
            "NetEase",
            "CloudMusic",
            "网易云音乐",
            "com.netease.cloudmusic",
        ],
        exes: &["cloudmusic.exe"],
        locations: &[r"NetEase\CloudMusic", "CloudMusic"],
    },
    App {
        target: WeChat,
        names: &["WeChat", "Weixin", "微信", "com.tencent.mm"],
        exes: &["Weixin.exe", "WeChat.exe"],
        locations: &[r"Tencent\Weixin", r"Tencent\WeChat"],
    },
    App {
        target: Qq,
        names: &["QQ", "NTQQ", "QQNT", "com.tencent.mobileqq"],
        exes: &["QQ.exe", "QQNT.exe", "NTQQ.exe", "QQScLauncher.exe"],
        locations: &[r"Tencent\QQNT", r"Tencent\QQ", r"Tencent\QQ\Bin"],
    },
    App {
        target: DingTalk,
        names: &["DingTalk", "钉钉", "com.alibaba.android.rimet"],
        exes: &["DingTalk.exe"],
        locations: &[r"Alibaba\DingTalk", "DingTalk", r"DingDing\main\current"],
    },
    App {
        target: Feishu,
        names: &["Feishu", "飞书", "Lark", "com.ss.android.lark"],
        exes: &["Feishu.exe", "Lark.exe"],
        locations: &["Feishu", "Lark", r"Feishu\app", r"Lark\app"],
    },
    App {
        target: Telegram,
        names: &["Telegram", "org.telegram.messenger"],
        exes: &["Telegram.exe"],
        locations: &["Telegram Desktop", "Telegram"],
    },
    App {
        target: Discord,
        names: &["Discord", "com.discord"],
        exes: &["Discord.exe"],
        locations: &["Discord"],
    },
    App {
        target: Mail,
        names: &[
            "Mail",
            "Outlook",
            "IMAP",
            "邮箱",
            "邮件",
            "Foxmail",
            "Thunderbird",
            "olk.exe",
        ],
        exes: &["olk.exe", "OUTLOOK.EXE", "thunderbird.exe", "Foxmail.exe"],
        locations: &[
            r"Microsoft Office\root\Office16",
            r"Microsoft Office\Office16",
            "Mozilla Thunderbird",
            "Foxmail",
        ],
    },
    App {
        target: Edge,
        names: &["Edge", "MicrosoftEdge", "msedge", "com.microsoft.emmx"],
        exes: &["msedge.exe"],
        locations: &[r"Microsoft\Edge\Application"],
    },
    App {
        target: Chrome,
        names: &["Chrome", "GoogleChrome", "com.android.chrome"],
        exes: &["chrome.exe"],
        locations: &[r"Google\Chrome\Application"],
    },
    App {
        target: Bilibili,
        names: &["Bilibili", "哔哩哔哩", "B站"],
        exes: &[],
        locations: &[],
    },
    App {
        target: YouTube,
        names: &["YouTube", "com.google.android.youtube"],
        exes: &[],
        locations: &[],
    },
    App {
        target: PhoneLink,
        names: &[
            "Phone Link",
            "YourPhone",
            "PhoneExperienceHost",
            "手机连接",
            "手机链接",
        ],
        exes: &["PhoneExperienceHost.exe", "YourPhone.exe"],
        locations: &[],
    },
];

fn matches_name(text: &str, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if !name.is_ascii() {
        return text.contains(&name);
    }
    text.match_indices(&name).any(|(index, _)| {
        !text[..index].ends_with(|c: char| c.is_ascii_alphanumeric())
            && !text[index + name.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
    })
}

fn match_app(text: &str) -> Option<&'static App> {
    let text = text.to_ascii_lowercase();
    APPS.iter()
        .find(|app| app.names.iter().any(|name| matches_name(&text, name)))
}

type Rule = (String, LaunchTarget);

fn local_path(target: &str) -> bool {
    !target.starts_with(['\\', '/'])
        && match target.split_once(':') {
            Some((drive, rest)) => {
                drive.len() == 1
                    && drive.as_bytes()[0].is_ascii_alphabetic()
                    && rest.starts_with(['\\', '/'])
                    && !rest.contains(':')
            }
            None => true,
        }
}

fn valid_shortcut(target: &str) -> bool {
    if target.chars().any(char::is_control) {
        return false;
    }
    let target = target.trim();
    if target.is_empty() || target.contains('"') {
        return false;
    }
    if let Some((scheme, rest)) = target.split_once(':') {
        match scheme.to_ascii_lowercase().as_str() {
            "https" | "http" => return rest.starts_with("//") && !rest[2..].is_empty(),
            "ms-settings" | "ms-screenclip" | "ms-phone" | "mailto" | "microsoft-edge"
            | "ms-windows-store" | "ms-calculator" => return true,
            _ => {}
        }
    }
    local_path(target)
}

pub fn launch_shortcut(target: &str) -> Result<(), String> {
    if !valid_shortcut(target) {
        return Err("快捷方式为空、包含控制字符或使用了不支持的协议。".into());
    }
    #[cfg(windows)]
    {
        native::shell_open(target.trim())
    }
    #[cfg(not(windows))]
    Err("快捷方式启动需要 Windows。".into())
}

/// Launches a user-configured shortcut, preferring to wake an already-running desktop
/// chat/music application window (e.g. WeChat, QQ) instead of spawning a second login window.
pub fn launch_or_activate_shortcut(target: &str) -> Result<(), String> {
    if !valid_shortcut(target) {
        return Err("快捷方式为空、包含控制字符或使用了不支持的协议。".into());
    }
    #[cfg(windows)]
    {
        let trimmed = target.trim();
        if native::try_activate_running_shortcut_exe(trimmed) {
            return Ok(());
        }
        native::shell_open(trimmed)
    }
    #[cfg(not(windows))]
    Err("快捷方式启动需要 Windows。".into())
}

pub fn resolve_app_exe_for_icon(app_name: &str, raw_source: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        native::resolve_icon(app_name, raw_source)
    }
    #[cfg(not(windows))]
    {
        let _ = (app_name, raw_source);
        None
    }
}

// The bundled router uses single-line TOML strings with bare keys.
fn string_field(line: &str) -> Option<(&str, String)> {
    let (key, value) = line.split_once('=')?;
    let value = value.trim_start();
    let quote = *value.as_bytes().first()?;
    if !matches!(quote, b'"' | b'\'') {
        return None;
    }
    let mut escaped = false;
    for (index, &byte) in value.as_bytes().iter().enumerate().skip(1) {
        if escaped {
            escaped = false;
        } else if byte == quote {
            let suffix = value[index + 1..].trim_start();
            if !suffix.is_empty() && !suffix.starts_with('#') {
                return None;
            }
            let text = if quote == b'"' {
                serde_json::from_str(&value[..=index]).ok()?
            } else {
                value[1..index].to_owned()
            };
            return Some((key.trim(), text));
        } else {
            escaped = quote == b'"' && byte == b'\\';
        }
    }
    None
}

fn rule_target(value: &str) -> Option<LaunchTarget> {
    if let Ok(url) = validate_public_https_url(value) {
        return Some(Url(url));
    }
    if valid_shortcut(value)
        && local_path(value)
        && Path::new(value).is_absolute()
        && Path::new(value)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Some(CustomExe(value.into()));
    }
    if value.contains([':', '/', '\\']) {
        return None;
    }
    APPS.iter()
        .find(|app| {
            app.target != PhoneLink
                && app
                    .names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(value))
        })
        .map(|app| app.target.clone())
}

fn parse_rules(text: &str) -> Vec<Rule> {
    let mut rules = Vec::new();
    let (mut in_rule, mut keyword, mut target) = (false, None, None);
    for line in text.lines().chain(["[]"]).map(str::trim) {
        if line.starts_with('[') {
            if let (Some(keyword), Some(target)) = (keyword.take(), target.take()) {
                rules.push((keyword, target));
            }
            in_rule = line
                .split('#')
                .next()
                .is_some_and(|header| header.trim() == "[[rule]]");
        } else if in_rule {
            match string_field(line) {
                Some(("keyword", value)) if !value.trim().is_empty() => {
                    keyword = Some(value.trim().to_ascii_lowercase());
                }
                Some(("target", value)) => target = rule_target(value.trim()),
                _ => {}
            }
        }
    }
    rules
}

fn router_rules() -> Option<Vec<Rule>> {
    let dir = xz_core::plugins_dir().join("phone-link-smart-router");
    let manifest = std::fs::read_to_string(dir.join("manifest.toml")).ok()?;
    let installed = manifest
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .filter_map(string_field)
        .any(|(name, value)| name == "id" && value == ROUTER_ID);
    if !installed
        || xz_core::load_config()
            .plugins
            .disabled_plugin_ids
            .iter()
            .any(|id| id == ROUTER_ID)
    {
        return None;
    }
    Some(
        std::fs::read_to_string(dir.join("rules.toml"))
            .map_or_else(|_| Vec::new(), |text| parse_rules(&text)),
    )
}

/// Resolves which Windows app or URL should handle a clicked notification.
pub fn resolve_launch_target(
    app_name: &str,
    raw_source: &str,
    title: &str,
    body: &str,
    verify_url: Option<&str>,
    from_phone_link: bool,
) -> LaunchTarget {
    let rules = if from_phone_link {
        router_rules()
    } else {
        None
    };
    resolve_with_rules(
        [app_name, raw_source, title, body],
        verify_url,
        from_phone_link,
        rules.as_deref(),
    )
}

fn resolve_with_rules(
    [app_name, raw_source, title, body]: [&str; 4],
    verify_url: Option<&str>,
    from_phone_link: bool,
    rules: Option<&[Rule]>,
) -> LaunchTarget {
    let display = app_name.trim();
    let display = if display.is_empty() {
        "Unknown App"
    } else {
        display
    };
    if let Some(rules) = rules {
        let text = format!("{app_name}\n{raw_source}\n{title}\n{body}").to_ascii_lowercase();
        if let Some((_, target)) = rules.iter().find(|(keyword, _)| text.contains(keyword)) {
            return target.clone();
        }
    }
    let matched = [app_name, raw_source, title].into_iter().find_map(|text| {
        match_app(text)
            .map(|app| app.target.clone())
            .filter(|target| *target != PhoneLink)
    });
    if let Some(target) = matched {
        if target == Mail && rules.is_none() {
            if let Some(url) = verify_url.and_then(|url| validate_public_https_url(url).ok()) {
                return Url(url);
            }
        }
        return target;
    }
    if rules.is_some() {
        return Unsupported(display.into());
    }
    let source = [app_name, raw_source].map(classify_source);
    if source.contains(&NoticeSource::Email) {
        if let Some(url) = verify_url.and_then(|url| validate_public_https_url(url).ok()) {
            return Url(url);
        }
        return Mail;
    }
    if from_phone_link
        || source.contains(&NoticeSource::PhoneLink)
        || [app_name, raw_source]
            .into_iter()
            .filter_map(match_app)
            .any(|app| app.target == PhoneLink)
    {
        return PhoneLink;
    }
    Unsupported(display.into())
}

pub fn open_notification_target(
    app_name: &str,
    raw_source: &str,
    title: &str,
    body: &str,
    verify_url: Option<&str>,
    from_phone_link: bool,
) -> LaunchOutcome {
    let target = resolve_launch_target(
        app_name,
        raw_source,
        title,
        body,
        verify_url,
        from_phone_link,
    );
    if let Unsupported(name) = target {
        return LaunchOutcome::UnsupportedOnWindows(format!("{name}：没有匹配的 Windows 应用。"));
    }
    #[cfg(windows)]
    {
        native::execute_target(target)
    }
    #[cfg(not(windows))]
    match target {
        Url(url) => LaunchOutcome::OpenedUrl(url),
        other => LaunchOutcome::Failed(format!("Unsupported platform for {other:?}")),
    }
}

#[cfg(windows)]
pub(crate) mod native;
#[cfg(windows)]
mod tray_activate;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_router_rejects_phone_fallback_and_applies_first_custom_rule() {
        let rules = parse_rules(
            r#"
            [[rule]]
            keyword = 'Work # group'
            target = "https://example.com/work" # comment
            [[rule]]
            keyword = "telegram"
            target = "ms-phone:"
            [[rule]]
            target = "chrome"
            [[rule]]
            keyword = "Missing target"
        "#,
        );
        assert_eq!(rules.len(), 1);
        let source = "Microsoft.YourPhone_8wekyb3d8bbwe!App";
        assert_eq!(
            resolve_with_rules(
                ["Phone Link", source, "Work # group", ""],
                None,
                true,
                Some(&rules)
            ),
            Url("https://example.com/work".into())
        );
        assert_eq!(
            resolve_with_rules(["Unknown App", source, "", ""], None, true, Some(&[])),
            Unsupported("Unknown App".into())
        );
        assert_eq!(
            resolve_with_rules(["Phone Link", source, "", ""], None, true, None),
            PhoneLink
        );
    }

    #[test]
    fn distinct_app_names_take_precedence_over_generic_matches() {
        for (app, target) in [
            ("企业微信", WeCom),
            ("QQ音乐", QQMusic),
            ("QQ (手机)", Qq),
            ("Microsoft Outlook", Mail),
            ("com.netease.cloudmusic", NeteaseMusic),
            ("Google Chrome", Chrome),
            ("YouTube", YouTube),
            ("微信", WeChat),
        ] {
            assert_eq!(
                resolve_with_rules([app, "", "", ""], None, false, None),
                target
            );
        }
        assert_eq!(
            resolve_with_rules(
                ["Mail", "IMAP", "", ""],
                Some("https://example.com/verify"),
                false,
                None
            ),
            Url("https://example.com/verify".into())
        );
    }

    #[test]
    fn shortcut_accepts_local_targets_and_rejects_unsafe_input() {
        for target in [
            "ms-settings:",
            "https://example.com",
            "explorer.exe",
            r"C:\Program Files\App\App.exe",
        ] {
            assert!(valid_shortcut(target));
        }
        for target in [
            "  ",
            "notepad.exe\n",
            "javascript:alert(1)",
            r"\\server\share\x.exe",
        ] {
            assert!(!valid_shortcut(target));
        }
    }
}
