use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginKind {
    TomlCard,
    McpBridge,
    Wasm,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum PluginPermission {
    #[serde(rename = "network.https")]
    NetworkHttps,
    #[serde(rename = "system.stats")]
    SystemStats,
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

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PluginSurfaces {
    pub hover_peek: SurfaceToggle,
    pub expanded: SurfaceToggle,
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
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PluginCardSnapshot {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub badge_text: String,
    pub summary_text: String,
    pub nodes: Vec<UiNode>,
}

pub fn validate_public_https_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err("Only public https:// URLs are allowed.".to_string());
    };
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host == "::1"
        || host == "[::1]"
        || host.ends_with(".local")
        || is_private_ipv4(&host)
    {
        return Err(format!("Blocked local or private host: {host}"));
    }
    Ok(trimmed.to_string())
}

fn is_private_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    let Ok(a) = parts[0].parse::<u8>() else {
        return false;
    };
    let Ok(b) = parts[1].parse::<u8>() else {
        return false;
    };
    a == 10
        || a == 127
        || a == 0
        || (a == 192 && b == 168)
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
}

pub fn validate_manifest(m: &PluginManifest) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let valid_id = m.id.contains('.')
        && m.id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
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
    if !m.surfaces.hover_peek.enabled && !m.surfaces.expanded.enabled {
        errors.push("At least one surface (hover_peek or expanded) must be enabled.".to_string());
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
            surfaces: PluginSurfaces {
                hover_peek: SurfaceToggle {
                    enabled: true,
                    priority: 50,
                },
                expanded: SurfaceToggle {
                    enabled: true,
                    priority: 50,
                },
            },
        };
        assert!(validate_manifest(&m).is_ok());

        m.entry = "../../evil.wasm".into();
        assert!(validate_manifest(&m).is_err());
    }

    #[test]
    fn public_https_validator_blocks_http_and_lan() {
        assert!(validate_public_https_url("https://api.github.com/repos/rust-lang/rust").is_ok());
        assert!(validate_public_https_url("http://example.com").is_err());
        assert!(validate_public_https_url("https://127.0.0.1:8080").is_err());
        assert!(validate_public_https_url("https://192.168.1.5").is_err());
    }
}
