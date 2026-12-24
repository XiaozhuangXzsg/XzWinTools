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
        validate_manifest, validate_public_https_url, PluginCardSnapshot, PluginCategory,
        PluginKind, PluginManifest, UiNode,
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
    #[serde(default)]
    category: Option<PluginCategory>,
    card: RawCardSection,
    mcp: Option<RawMcpSection>,
}

#[derive(Deserialize)]
struct RawJsonPluginFile {
    #[serde(flatten)]
    manifest: PluginManifest,
    #[serde(default)]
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
    let _marketplace = crate::marketplace::lock_for_scan(root);
    scan_plugins_dir_unlocked(root, cfg)
}

pub(crate) fn scan_plugins_dir_unlocked(
    root: &Path,
    cfg: &PluginsConfig,
) -> Vec<PluginCardSnapshot> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if let Some(slug) = crate::marketplace::backup_slug(&name) {
                fs::symlink_metadata(root.join(slug))
                    .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            } else {
                !crate::marketplace::is_staging_name(&name)
            }
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();

    let mut out: BTreeMap<String, PluginCardSnapshot> = BTreeMap::new();

    for plugin_dir in dirs {
        if let Some(card) = load_plugin_dir(&plugin_dir, cfg) {
            out.entry(card.manifest.id.clone()).or_insert(card);
        }
    }

    out.into_values().collect()
}

pub(crate) fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and mount points as well as symbolic links.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(crate) fn load_plugin_dir(
    plugin_dir: &Path,
    cfg: &PluginsConfig,
) -> Option<PluginCardSnapshot> {
    let (manifest, is_toml) = find_manifest(plugin_dir)?;
    if is_toml {
        parse_toml_plugin(plugin_dir, &manifest, cfg)
    } else {
        parse_json_plugin(plugin_dir, &manifest, cfg)
    }
}

pub(crate) fn load_plugin_id(plugin_dir: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct ManifestId {
        id: String,
    }

    let (manifest, is_toml) = find_manifest(plugin_dir)?;
    let text = read_bounded_string(&manifest)?;
    let parsed: ManifestId = if is_toml {
        toml::from_str(&text).ok()?
    } else {
        serde_json::from_str(&text).ok()?
    };
    (!parsed.id.is_empty()).then_some(parsed.id)
}

fn find_manifest(plugin_dir: &Path) -> Option<(PathBuf, bool)> {
    let dir = fs::symlink_metadata(plugin_dir).ok()?;
    if !dir.is_dir() || is_reparse_point(&dir) {
        return None;
    }
    let toml_path = plugin_dir.join("manifest.toml");
    if let Ok(meta) = fs::symlink_metadata(&toml_path) {
        return (meta.is_file() && !is_reparse_point(&meta)).then_some((toml_path, true));
    }
    let json_path = plugin_dir.join("manifest.json");
    let meta = fs::symlink_metadata(&json_path).ok()?;
    (meta.is_file() && !is_reparse_point(&meta)).then_some((json_path, false))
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
        category: parsed.category,
    };

    let badge = match manifest.kind {
        PluginKind::TomlCard => "TOML",
        PluginKind::McpBridge => "MCP",
        PluginKind::Wasm => "WASM",
    };
    plugin_snapshot(plugin_dir, manifest, parsed.card, parsed.mcp, badge, cfg)
}

fn parse_json_plugin(
    plugin_dir: &Path,
    manifest_path: &Path,
    cfg: &PluginsConfig,
) -> Option<PluginCardSnapshot> {
    let raw = read_bounded_string(manifest_path)?;
    let parsed: RawJsonPluginFile = serde_json::from_str(&raw).ok()?;
    plugin_snapshot(
        plugin_dir,
        parsed.manifest,
        parsed.card,
        parsed.mcp,
        "WASM",
        cfg,
    )
}

fn plugin_snapshot(
    plugin_dir: &Path,
    manifest: PluginManifest,
    card: RawCardSection,
    mcp: Option<RawMcpSection>,
    badge: &str,
    cfg: &PluginsConfig,
) -> Option<PluginCardSnapshot> {
    validate_manifest(&manifest).ok()?;
    if !verify_contained_entry(plugin_dir, &manifest.entry) {
        return None;
    }
    if let Some(http) = &card.http_source {
        validate_public_https_url(&http.url).ok()?;
    }
    for node in &card.nodes {
        if let UiNode::Action {
            command, payload, ..
        } = node
        {
            if matches!(
                command.trim().to_ascii_lowercase().as_str(),
                "open_url" | "open_link" | "url" | "https"
            ) && validate_public_https_url(payload).is_err()
            {
                return None;
            }
        }
    }
    if let Some(mcp) = mcp {
        match mcp.transport.trim() {
            "https" => {
                let url = mcp.url.as_deref().unwrap_or("");
                if validate_public_https_url(url).is_err() {
                    return None;
                }
            }
            "stdio" => {
                let cmd = mcp.command.as_deref().unwrap_or("").trim();
                let invalid = cmd.is_empty()
                    || cmd.contains("..")
                    || cmd.chars().any(|c| {
                        c.is_control()
                            || matches!(c, '&' | '|' | ';' | '<' | '>' | '`' | '$' | '"' | '\'')
                    });
                if invalid {
                    return None;
                }
            }
            _ => return None,
        }
    }

    let enabled = !cfg.disabled_plugin_ids.contains(&manifest.id);
    Some(PluginCardSnapshot {
        badge_text: if card.badge_text.is_empty() {
            badge.into()
        } else {
            card.badge_text
        },
        summary_text: if card.summary_text.is_empty() {
            manifest.description.clone()
        } else {
            card.summary_text
        },
        nodes: card.nodes,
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
    fn toml_plugin_categories_follow_surfaces_and_explicit_override() {
        let dir = unique_temp_dir("categories");
        let manifest = dir.join("manifest.toml");
        let header = "id = 'com.example.category'\nname = 'Category'\nversion = '1.0.0'\napi_version = '1'\nentry = 'manifest.toml'\n";
        let widget = "[surfaces.floating_widget]\nenabled = true\n";
        let island = "[surfaces.expanded]\nenabled = true\n";
        for (explicit, surfaces, expected) in [
            ("", widget.to_string(), PluginCategory::DesktopWidget),
            ("", island.to_string(), PluginCategory::IslandModule),
            ("", format!("{widget}{island}"), PluginCategory::Hybrid),
            (
                "category = 'desktop-widget'\n",
                island.to_string(),
                PluginCategory::DesktopWidget,
            ),
        ] {
            fs::write(&manifest, format!("{header}{explicit}{surfaces}")).unwrap();
            let card = load_plugin_dir(&dir, &PluginsConfig::default()).unwrap();
            assert_eq!(card.category(), expected);
        }
        fs::remove_file(manifest).unwrap();
        fs::remove_dir(dir).unwrap();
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

        // 4. Unknown MCP transport must be rejected by strict whitelist
        let bad_mcp = root.join("bad_mcp");
        fs::create_dir_all(&bad_mcp).unwrap();
        fs::write(
            bad_mcp.join("manifest.toml"),
            r#"
id = "com.custom.badmcp"
name = "Bad MCP"
version = "0.1.0"
api_version = "1"
kind = "mcp-bridge"
entry = "manifest.toml"

[surfaces.expanded]
enabled = true

[mcp]
transport = "ws"
url = "ws://127.0.0.1:9000"
"#,
        )
        .unwrap();
        let cards_after = scan_plugins_dir(&root, &PluginsConfig::default());
        assert_eq!(cards_after.len(), 1);

        let _ = fs::remove_dir_all(root);
    }
}
