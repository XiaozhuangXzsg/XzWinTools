use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub installer_url: Option<String>,
    pub portable_url: Option<String>,
    pub body_excerpt: String,
    pub has_update: bool,
}

fn version_number(tag: &str) -> &str {
    let tag = tag.trim().trim_start_matches(['v', 'V']);
    tag.split_once('+').map_or(tag, |(version, _)| version)
}

fn version_key(tag: &str) -> Option<([u64; 3], bool)> {
    let version = version_number(tag);
    let (number, prerelease) = version
        .split_once('-')
        .map_or((version, false), |(number, _)| (number, true));
    let mut components = number.split('.');
    let mut numbers = [0; 3];
    for value in &mut numbers {
        let component = components.next()?;
        if !component.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *value = component.parse().ok()?;
    }
    components
        .next()
        .is_none()
        .then_some((numbers, !prerelease))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (version_key(current), version_key(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

const NO_RELEASE: &str = "仓库暂无已发布的 Release";
const RATE_LIMITED: &str = "GitHub API 请求受到限流或访问限制，请直接访问 Releases 页面。";

pub fn parse_release_json(current: &str, raw_json: &str) -> Result<ReleaseInfo, String> {
    let release: Value = serde_json::from_str(raw_json)
        .map_err(|error| format!("无法解析 GitHub Release：{error}"))?;
    if let Some(message) = release["message"].as_str() {
        let normalized = message.to_ascii_lowercase();
        return Err(match normalized.as_str() {
            "not found" => NO_RELEASE.into(),
            _ if normalized.contains("rate limit") => RATE_LIMITED.into(),
            _ => format!("GitHub Release 请求失败：{message}"),
        });
    }
    let tag = release["tag_name"]
        .as_str()
        .filter(|tag| !tag.trim().is_empty())
        .ok_or("GitHub Release 缺少版本标签（tag_name）。")?;
    let html_url = release["html_url"]
        .as_str()
        .and_then(|url| xz_core::validate_public_https_url(url).ok())
        .ok_or("GitHub Release 缺少有效的 HTTPS 页面地址（html_url）。")?;
    let body_excerpt = release["body"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|character| *character != '\r')
        .take(420)
        .collect();

    let asset_url = |extension: &str| {
        release["assets"].as_array()?.iter().find_map(|asset| {
            let name = asset["name"].as_str()?;
            let (_, suffix) = name.rsplit_once('.')?;
            if !suffix.eq_ignore_ascii_case(extension) {
                return None;
            }
            xz_core::validate_public_https_url(asset["browser_download_url"].as_str()?).ok()
        })
    };
    Ok(ReleaseInfo {
        tag_name: tag.to_owned(),
        version: version_number(tag).to_owned(),
        html_url,
        installer_url: asset_url("exe"),
        portable_url: asset_url("zip"),
        body_excerpt,
        has_update: is_newer_version(current, tag),
    })
}

#[cfg(windows)]
pub fn check_github_release(current_version: &str, repo: &str) -> Result<ReleaseInfo, String> {
    use std::{sync::mpsc, thread, time::Duration};
    use windows::core::w;

    fn valid_segment(segment: &str) -> bool {
        !matches!(segment, "" | "." | "..")
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    }

    let (owner, project) = repo
        .split_once('/')
        .ok_or("GitHub 仓库应使用 owner/repo 格式。")?;
    if !valid_segment(owner) || !valid_segment(project) {
        return Err("GitHub 仓库应使用 owner/repo 格式。".into());
    }

    const TIMEOUT_MS: i32 = 6000;
    const DEADLINE: Duration = Duration::from_millis(TIMEOUT_MS as u64);
    let path = format!("/repos/{repo}/releases/latest");
    let (sender, receiver) = mpsc::channel();
    // WinHTTP applies these timeouts per operation. The channel bounds the caller's total wait.
    thread::Builder::new()
        .name("xz-github-release".into())
        .spawn(move || {
            let response = crate::winhttp::get(
                w!("api.github.com"),
                &path,
                w!("XzIsland-Updater"),
                "Accept: application/vnd.github+json\r\n",
                TIMEOUT_MS,
                DEADLINE,
                1024 * 1024,
            );
            let _ = sender.send(response);
        })
        .map_err(|error| format!("无法启动 GitHub Release 检查：{error}"))?;
    let (status, body) = receiver
        .recv_timeout(DEADLINE)
        .map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => {
                "GitHub Release 请求超时，请直接访问 Releases 页面。"
            }
            mpsc::RecvTimeoutError::Disconnected => "GitHub Release 检查意外中断。",
        })?
        .ok_or("GitHub Release 请求失败，请检查网络连接或直接访问 Releases 页面。")?;
    match status {
        200 => {
            let json = std::str::from_utf8(&body).map_err(|_| "GitHub Release 响应编码无效。")?;
            parse_release_json(current_version, json)
        }
        404 => Err(NO_RELEASE.into()),
        403 | 429 => Err(RATE_LIMITED.into()),
        _ => Err(format!("GitHub Release 请求失败（HTTP {status}）。")),
    }
}

#[cfg(not(windows))]
pub fn check_github_release(_current_version: &str, _repo: &str) -> Result<ReleaseInfo, String> {
    Err("GitHub Release 更新检查仅支持 Windows。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numeric_versions_and_prefers_stable_on_a_tie() {
        for (current, latest, expected) in [
            ("2.9.0", "v2.9.1", true),
            ("2.9.0", "2.10.0", true),
            ("2.9.0", "V2.9.0", false),
            ("2.9.0", "2.8.99", false),
            ("2.9.0-rc.1", "2.9.0", true),
            ("2.9.0", "2.9.0-rc.1", false),
            ("2.9.0-rc.1", "2.9.0-rc.2", false),
            ("2.9.0", "2.10", false),
            ("invalid", "2.9.0", false),
        ] {
            assert_eq!(
                is_newer_version(current, latest),
                expected,
                "{current} → {latest}"
            );
        }
    }

    #[test]
    fn parses_assets_and_truncates_notes_by_character() {
        let body = format!("标题\r\n{}", "字".repeat(430));
        let release = serde_json::json!({
            "tag_name": "v2.10.0",
            "html_url": "https://github.com/owner/repo/releases/tag/v2.10.0",
            "body": body,
            "assets": [
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/owner/repo/releases/download/v2.10.0/SHA256SUMS.txt"},
                {"name": "Setup.EXE", "browser_download_url": "https://github.com/owner/repo/releases/download/v2.10.0/Setup.EXE"},
                {"name": "Portable.zip", "browser_download_url": "https://github.com/owner/repo/releases/download/v2.10.0/Portable.zip"}
            ],
        });
        let info = parse_release_json("2.9.0", &release.to_string()).unwrap();
        assert_eq!(info.tag_name, "v2.10.0");
        assert_eq!(info.version, "2.10.0");
        assert_eq!(info.html_url, release["html_url"].as_str().unwrap());
        assert!(info.has_update);
        assert!(info.installer_url.unwrap().ends_with("/Setup.EXE"));
        assert!(info.portable_url.unwrap().ends_with("/Portable.zip"));
        assert!(info.body_excerpt.starts_with("标题\n"));
        assert!(!info.body_excerpt.contains('\r'));
        assert_eq!(info.body_excerpt.chars().count(), 420);
    }

    #[test]
    fn handles_missing_optional_fields_and_api_errors() {
        let info = parse_release_json(
            "2.9.0",
            r#"{"tag_name":"v2.9.0","html_url":"https://github.com/owner/repo/releases/tag/v2.9.0","body":null}"#,
        )
        .unwrap();
        assert_eq!(info.installer_url, None);
        assert_eq!(info.portable_url, None);
        assert!(info.body_excerpt.is_empty());
        assert!(!info.has_update);
        assert!(parse_release_json("2.9.0", r#"{"message":"Not Found"}"#)
            .unwrap_err()
            .contains("仓库暂无已发布的 Release"));
        assert!(
            parse_release_json("2.9.0", r#"{"message":"API rate limit exceeded"}"#)
                .unwrap_err()
                .contains("限流")
        );
        assert!(parse_release_json("2.9.0", "{").is_err());
        assert!(parse_release_json("2.9.0", r#"{"tag_name":"v2.9.0"}"#).is_err());
    }
}
