use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    TomlCard,
    McpBridge,
    Wasm,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginCategory {
    DesktopWidget,
    IslandModule,
    Hybrid,
}

impl PluginCategory {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::DesktopWidget => "桌面悬浮窗",
            Self::IslandModule => "灵动岛模块",
            Self::Hybrid => "双栖插件",
        }
    }

    pub fn supports_desktop_widget(self) -> bool {
        matches!(self, Self::DesktopWidget | Self::Hybrid)
    }

    pub fn supports_island_module(self) -> bool {
        matches!(self, Self::IslandModule | Self::Hybrid)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum PluginPermission {
    #[serde(rename = "network.https")]
    NetworkHttps,
    #[serde(rename = "system.stats")]
    SystemStats,
    #[serde(rename = "system.clean_temp")]
    SystemCleanTemp,
    #[serde(rename = "system.flush_dns")]
    SystemFlushDns,
    #[serde(rename = "media.read")]
    MediaRead,
    #[serde(rename = "clipboard.read")]
    ClipboardRead,
    #[serde(rename = "mcp.invoke")]
    McpInvoke,
    #[serde(rename = "storage.local")]
    StorageLocal,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextRole {
    Title,
    Body,
    Muted,
    Mono,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiNode {
    Text {
        text: String,
        #[serde(default = "default_body_role")]
        role: TextRole,
    },
    Metric {
        label: String,
        value: String,
        #[serde(default)]
        unit: String,
    },
    Progress {
        label: String,
        percent: f32,
    },
    Action {
        label: String,
        command: String,
        payload: String,
    },
}

fn default_body_role() -> TextRole {
    TextRole::Body
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SurfaceToggle {
    pub enabled: bool,
    pub priority: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct FloatingWidgetSurface {
    pub enabled: bool,
    pub width: f32,
    pub height: f32,
    pub preset: Option<String>,
}

impl Default for FloatingWidgetSurface {
    fn default() -> Self {
        Self {
            enabled: false,
            width: 300.0,
            height: 176.0,
            preset: None,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PluginSurfaces {
    pub hover_peek: SurfaceToggle,
    pub expanded: SurfaceToggle,
    #[serde(default)]
    pub floating_widget: FloatingWidgetSurface,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: String,
    pub api_version: String,
    pub kind: PluginKind,
    pub entry: String,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub surfaces: PluginSurfaces,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<PluginCategory>,
}

impl PluginManifest {
    pub fn resolved_category(&self) -> PluginCategory {
        let has_widget =
            self.surfaces.floating_widget.enabled || self.surfaces.floating_widget.preset.is_some();
        let has_island = self.surfaces.hover_peek.enabled || self.surfaces.expanded.enabled;
        self.category.unwrap_or(match (has_widget, has_island) {
            (true, true) => PluginCategory::Hybrid,
            (true, false) => PluginCategory::DesktopWidget,
            (false, _) => PluginCategory::IslandModule,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PluginCardSnapshot {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub badge_text: String,
    pub summary_text: String,
    pub nodes: Vec<UiNode>,
}

impl PluginCardSnapshot {
    pub fn category(&self) -> PluginCategory {
        self.manifest.resolved_category()
    }
}

pub fn validate_public_https_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err("Only public https:// URLs are allowed.".to_string());
    };
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\')
    {
        return Err("URL contains unsupported characters.".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || authority.contains('@')
        || host.split('.').any(|label| {
            label.starts_with('-')
                || label.ends_with('-')
                || label.is_empty()
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        || port.is_some_and(|port| {
            !port.bytes().all(|byte| byte.is_ascii_digit())
                || !port.parse::<u16>().is_ok_and(|port| port != 0)
        })
        || !host.contains('.')
        || [".localhost", ".local", ".internal", ".home.arpa"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
        || is_private_ipv4(&host)
    {
        return Err(format!("Blocked local or private host: {host}"));
    }
    Ok(trimmed.to_string())
}

fn is_private_ipv4(host: &str) -> bool {
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else {
        // Reject legacy decimal, octal and hexadecimal address spellings.
        return host.split('.').all(|label| {
            label.bytes().all(|byte| byte.is_ascii_digit())
                || label.strip_prefix("0x").is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        });
    };
    !is_public_ip_address(ip.into())
}

pub fn is_public_ip_address(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(a, 0 | 10 | 127 | 224..=255)
                && !(a == 100 && (64..=127).contains(&b))
                && !(a == 169 && b == 254)
                && !(a == 172 && (16..=31).contains(&b))
                && !(a == 192
                    && (b == 168 || (b == 0 && matches!(c, 0 | 2)) || (b == 88 && c == 99)))
                && !(a == 198 && (matches!(b, 18 | 19) || (b == 51 && c == 100)))
                && !(a == 203 && b == 0 && c == 113)
        }
        std::net::IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Accept global unicast only, excluding special-use and documentation ranges.
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
                && !(a == 0x3fff && b < 0x1000)
        }
    }
}

pub fn validate_manifest(m: &PluginManifest) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let segments: Vec<&str> = m.id.split('.').collect();
    let valid_id = segments.len() >= 2
        && segments.iter().all(|seg| {
            !seg.is_empty()
                && seg.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_')
                })
        });
    if !valid_id {
        errors.push("Invalid plugin id: must follow lowercase reverse-DNS format.".to_string());
    }
    if m.name.trim().is_empty() {
        errors.push("Plugin name cannot be empty.".to_string());
    }
    if m.api_version != "1" {
        errors.push("Unsupported api_version: expected \"1\".".to_string());
    }
    let norm = m.entry.trim().replace('\\', "/");
    let has_drive = norm.as_bytes().get(1) == Some(&b':');
    if norm.is_empty()
        || norm.starts_with('/')
        || has_drive
        || norm.split('/').any(|seg| seg == "..")
    {
        errors.push("Unsafe entry path: traversal or absolute paths are forbidden.".to_string());
    }
    if !(m.surfaces.hover_peek.enabled
        || m.surfaces.expanded.enabled
        || m.surfaces.floating_widget.enabled)
    {
        errors.push("At least one plugin surface must be enabled.".to_string());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_validation_blocks_traversal_and_accepts_valid() {
        let mut m = PluginManifest {
            id: "com.custom.clock".into(),
            name: "极简时钟".into(),
            description: "Demo".into(),
            version: "0.1.0".into(),
            api_version: "1".into(),
            kind: PluginKind::TomlCard,
            entry: "manifest.toml".into(),
            permissions: vec![],
            category: None,
            surfaces: PluginSurfaces {
                hover_peek: SurfaceToggle {
                    enabled: true,
                    priority: 50,
                },
                expanded: SurfaceToggle {
                    enabled: true,
                    priority: 50,
                },
                ..PluginSurfaces::default()
            },
        };
        assert!(validate_manifest(&m).is_ok());
        m.surfaces = PluginSurfaces::default();
        assert!(validate_manifest(&m).is_err());
        m.surfaces.floating_widget.enabled = true;
        assert!(validate_manifest(&m).is_ok());

        m.entry = "../../evil.wasm".into();
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn floating_surface_and_system_permissions_deserialize_from_manifest_toml() {
        let legacy: PluginSurfaces = toml::from_str("[expanded]\nenabled = true").unwrap();
        assert_eq!(legacy.floating_widget, FloatingWidgetSurface::default());
        let manifest: PluginManifest = toml::from_str(
            r#"
id = "com.xzisland.temp_dns_cleaner"
name = "临时文件与 DNS"
version = "1.0.0"
api_version = "1"
kind = "toml-card"
entry = "manifest.toml"
permissions = ["system.clean_temp", "system.flush_dns"]

[surfaces.floating_widget]
enabled = true
preset = "temp-dns-cleaner"
"#,
        )
        .unwrap();
        assert!(validate_manifest(&manifest).is_ok());
        assert_eq!(
            manifest.surfaces.floating_widget,
            FloatingWidgetSurface {
                enabled: true,
                preset: Some("temp-dns-cleaner".into()),
                ..FloatingWidgetSurface::default()
            }
        );
        assert_eq!(
            manifest.permissions,
            [
                PluginPermission::SystemCleanTemp,
                PluginPermission::SystemFlushDns
            ]
        );
    }

    #[test]
    fn public_https_validator_blocks_http_and_lan() {
        assert!(validate_public_https_url("https://api.github.com/repos/rust-lang/rust").is_ok());
        assert!(validate_public_https_url("http://example.com").is_err());
        assert!(validate_public_https_url("https://127.0.0.1:8080").is_err());
        assert!(validate_public_https_url("https://192.168.1.5").is_err());
        for url in [
            "https://public.example@127.0.0.1",
            "https://127.1",
            "https://0x7f.0.0.1",
            "https://127.0.0.1.",
            "https://[::1]/",
            "https://public.example\\@127.0.0.1",
        ] {
            assert!(validate_public_https_url(url).is_err(), "{url}");
        }
        assert!(validate_public_https_url("https://mirror.example:8443/index.json").is_ok());
    }

    #[test]
    fn rejects_non_public_dns_answers() {
        for address in [
            "10.0.1.2",
            "100.64.0.0",
            "::1",
            "::ffff:127.0.0.1",
            "fd00::1",
            "fe80::1",
        ] {
            assert!(!is_public_ip_address(address.parse().unwrap()), "{address}");
        }
        for address in ["1.1.1.1", "2606:4700:4700::1111"] {
            assert!(is_public_ip_address(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn manifest_id_rejects_empty_or_dot_traversal_segments() {
        for bad in ["..", ".a.b", "a..b", "a.b.", "single"] {
            let mut m = PluginManifest {
                id: bad.to_owned(),
                name: "Test".to_owned(),
                version: "1.0.0".to_owned(),
                api_version: "1".to_owned(),
                description: String::new(),
                kind: PluginKind::TomlCard,
                entry: "manifest.toml".to_owned(),
                permissions: Vec::new(),
                surfaces: PluginSurfaces {
                    expanded: SurfaceToggle {
                        enabled: true,
                        priority: 10,
                    },
                    ..Default::default()
                },
                category: None,
            };
            assert!(validate_manifest(&m).is_err(), "should reject id={bad}");
            m.id = "com.example.good-1_2".to_owned();
            assert!(validate_manifest(&m).is_ok());
        }
    }
}
