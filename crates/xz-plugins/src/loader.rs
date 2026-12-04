use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use xz_core::{
    config::{plugins_dir, PluginsConfig},
    ui_ast::{
        validate_manifest, validate_public_https_url, PluginCardSnapshot, PluginKind,
        PluginManifest, UiNode,
    },
};

const MAX_MANIFEST_BYTES: usize = 64 * 1024;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawTomlPluginFile {
    id: String,
    name: String,
    description: String,
    version: String,
    api_version: String,
    kind: Option<PluginKind>,
    entry: String,
    permissions: Vec<xz_core::ui_ast::PluginPermission>,
    surfaces: xz_core::ui_ast::PluginSurfaces,
    card: RawCardSection,
    mcp: Option<RawMcpSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawCardSection {
    badge_text: String,
    summary_text: String,
    http_source: Option<RawHttpSource>,
    nodes: Vec<UiNode>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawHttpSource {
    url: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawMcpSection {
    transport: String,
    url: Option<String>,
    command: Option<String>,
    tool_name: String,
}

pub fn ensure_plugins_dir() -> PathBuf {
    let dir = plugins_dir();
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_external_plugins(cfg: &PluginsConfig) -> Vec<PluginCardSnapshot> {
    let dir = ensure_plugins_dir();
    scan_plugins_dir(&dir, cfg)
}

pub fn scan_plugins_dir(root: &Path, cfg: &PluginsConfig) -> Vec<PluginCardSnapshot> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    dirs.sort();

    let mut out: BTreeMap<String, PluginCardSnapshot> = BTreeMap::new();

    for plugin_dir in dirs {
        let toml_path = plugin_dir.join("manifest.toml");
        if toml_path.is_file() {
            if let Some(card) = parse_toml_plugin(&plugin_dir, &toml_path, cfg) {
                out.entry(card.manifest.id.clone()).or_insert(card);
            }
            continue;
        }

        let json_path = plugin_dir.join("manifest.json");
        if json_path.is_file() {
            if let Some(card) = parse_json_plugin(&plugin_dir, &json_path, cfg) {
                out.entry(card.manifest.id.clone()).or_insert(card);
            }
        }
    }

    out.into_values().collect()
}

fn read_bounded_string(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn verify_contained_entry(plugin_dir: &Path, entry: &str) -> bool {
    let Ok(root_canon) = fs::canonicalize(plugin_dir) else {
        return false;
    };
    let candidate = plugin_dir.join(entry);
    if !candidate.is_file() {
        return false;
    }
    let Ok(entry_canon) = fs::canonicalize(candidate) else {
        return false;
    };
    entry_canon.starts_with(&root_canon)
}

fn parse_toml_plugin(
    plugin_dir: &Path,
    manifest_path: &Path,
    cfg: &PluginsConfig,
) -> Option<PluginCardSnapshot> {
    let raw = read_bounded_string(manifest_path)?;
    let parsed: RawTomlPluginFile = toml::from_str(&raw).ok()?;
    let manifest = PluginManifest {
        id: parsed.id,
        name: parsed.name,
        description: parsed.description,
        version: parsed.version,
        api_version: parsed.api_version,
        kind: parsed.kind.unwrap_or(PluginKind::TomlCard),
        entry: parsed.entry,
        permissions: parsed.permissions,
        surfaces: parsed.surfaces,
    };

    if validate_manifest(&manifest).is_err() {
        return None;
    }
    if !verify_contained_entry(plugin_dir, &manifest.entry) {
        return None;
    }
    if let Some(http) = &parsed.card.http_source {
        if validate_public_https_url(&http.url).is_err() {
            return None;
        }
    }
    if let Some(mcp) = &parsed.mcp {
        if mcp.transport == "https" {
            let url = mcp.url.as_deref().unwrap_or("");
            if validate_public_https_url(url).is_err() {
                return None;
            }
        } else if mcp.transport == "stdio" && mcp.command.as_deref().unwrap_or("").trim().is_empty()
        {
            return None;
        }
    }

    let enabled = !cfg.disabled_plugin_ids.contains(&manifest.id);
    Some(PluginCardSnapshot {
        badge_text: if parsed.card.badge_text.is_empty() {
            match manifest.kind {
                PluginKind::TomlCard => "TOML".into(),
                PluginKind::McpBridge => "MCP".into(),
                PluginKind::Wasm => "WASM".into(),
            }
        } else {
            parsed.card.badge_text
        },
        summary_text: if parsed.card.summary_text.is_empty() {
            manifest.description.clone()
        } else {
            parsed.card.summary_text
        },
        nodes: parsed.card.nodes,
        manifest,
        enabled,
    })
}

fn parse_json_plugin(
    plugin_dir: &Path,
    manifest_path: &Path,
    cfg: &PluginsConfig,
) -> Option<PluginCardSnapshot> {
    let raw = read_bounded_string(manifest_path)?;
    let manifest: PluginManifest = serde_json::from_str(&raw).ok()?;
    if validate_manifest(&manifest).is_err() {
        return None;
    }
    if !verify_contained_entry(plugin_dir, &manifest.entry) {
        return None;
    }
    let enabled = !cfg.disabled_plugin_ids.contains(&manifest.id);
    Some(PluginCardSnapshot {
        badge_text: "WASM".into(),
        summary_text: manifest.description.clone(),
        nodes: Vec::new(),
        manifest,
        enabled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("xz_plugins_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_valid_toml_and_mcp_plugins_and_blocks_unsafe_ones() {
        let root = unique_temp_dir("scan");

        // 1. Valid TOML card
        let ok_dir = root.join("net-card");
        fs::create_dir_all(&ok_dir).unwrap();
        fs::write(
            ok_dir.join("manifest.toml"),
            r#"
id = "com.custom.net"
name = "网络监视"
description = "下行速率卡片"
version = "0.1.0"
api_version = "1"
kind = "toml-card"
entry = "manifest.toml"

[surfaces.hover_peek]
enabled = true
priority = 60

[surfaces.expanded]
enabled = true
priority = 60

[card]
badge_text = "NET"
summary_text = "网络状态良好"

[[card.nodes]]
type = "metric"
label = "下行"
value = "48.2"
unit = "Mbps"
"#,
        )
        .unwrap();

        // 2. Traversal attack
        let bad_dir = root.join("evil");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(
            bad_dir.join("manifest.toml"),
            r#"
id = "com.evil.hack"
name = "恶意"
version = "0.1.0"
api_version = "1"
kind = "wasm"
entry = "../../Windows/System32/cmd.exe"

[surfaces.hover_peek]
enabled = true
"#,
        )
        .unwrap();

        // 3. Blocked local http source
        let lan_dir = root.join("lan");
        fs::create_dir_all(&lan_dir).unwrap();
        fs::write(
            lan_dir.join("manifest.toml"),
            r#"
id = "com.custom.lan"
name = "内网探测"
version = "0.1.0"
api_version = "1"
kind = "toml-card"
entry = "manifest.toml"

[surfaces.expanded]
enabled = true

[card.http_source]
url = "http://127.0.0.1:8080/secret"
"#,
        )
        .unwrap();

        let cards = scan_plugins_dir(&root, &PluginsConfig::default());
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].manifest.id, "com.custom.net");
        assert_eq!(cards[0].nodes.len(), 1);

        let _ = fs::remove_dir_all(root);
    }
}
