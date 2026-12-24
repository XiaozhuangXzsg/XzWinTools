use crate::loader::{is_reparse_point, load_plugin_dir, load_plugin_id, scan_plugins_dir_unlocked};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use xz_core::{
    app_root_dir, validate_public_https_url, PluginCardSnapshot, PluginCategory, PluginKind,
    PluginPermission, PluginsConfig, GITHUB_MARKETPLACE_CDN_BASE, GITHUB_MARKETPLACE_CDN_URL,
    GITHUB_MARKETPLACE_RAW_BASE, GITHUB_MARKETPLACE_RAW_URL,
};

const MAX_INDEX_BYTES: usize = 2 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PACKAGE_BYTES: usize = 256 * 1024 * 1024;
const STAGE_PREFIX: &str = ".xz-marketplace-";
const BACKUP_PREFIX: &str = ".xz-marketplace-backup-";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct MarketplaceFile {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct MarketplacePlugin {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub kind: PluginKind,
    pub permissions: Vec<PluginPermission>,
    pub supports_floating_widget: bool,
    #[serde(default = "default_true")]
    pub supports_island: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<PluginCategory>,
    pub files: Vec<MarketplaceFile>,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn default_true() -> bool {
    true
}

impl MarketplacePlugin {
    pub fn resolved_category(&self) -> PluginCategory {
        self.category.unwrap_or(
            match (self.supports_floating_widget, self.supports_island) {
                (true, true) => PluginCategory::Hybrid,
                (true, false) => PluginCategory::DesktopWidget,
                (false, _) => PluginCategory::IslandModule,
            },
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct MarketplaceIndex {
    pub schema_version: u32,
    pub updated_at: String,
    pub plugins: Vec<MarketplacePlugin>,
}

pub fn fetch_marketplace_index(
    custom_url: Option<&str>,
    fallback_json: Option<&str>,
) -> Result<(MarketplaceIndex, String), String> {
    fetch_index(custom_url, fallback_json, fetch_bytes, || {
        read_bounded(
            &app_root_dir().join("ai/marketplace-registry.json"),
            MAX_INDEX_BYTES,
        )
    })
}

fn fetch_index(
    custom_url: Option<&str>,
    fallback_json: Option<&str>,
    fetch: impl Fn(&str, usize) -> Result<Vec<u8>, String>,
    read_builtin: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(MarketplaceIndex, String), String> {
    let custom = normalize_custom_url(custom_url)?;
    let public_sources = [
        (GITHUB_MARKETPLACE_RAW_URL, "GitHub Raw"),
        (GITHUB_MARKETPLACE_CDN_URL, "jsDelivr CDN"),
    ];
    let custom_sources = [(custom.as_deref().unwrap_or_default(), "自定义镜像")];
    let sources: &[_] = if custom.is_some() {
        &custom_sources
    } else {
        &public_sources
    };
    let mut errors = Vec::new();
    for &(url, name) in sources {
        let result = validate_public_https_url(url)
            .and_then(|url| fetch(&url, MAX_INDEX_BYTES))
            .and_then(|bytes| parse_index(&bytes));
        match result {
            Ok(index) => return Ok((index, name.into())),
            Err(err) => errors.push(format!("{name}：{err}")),
        }
    }
    if let Some(json) = fallback_json {
        match parse_index(json.as_bytes()) {
            Ok(index) => return Ok((index, "本地内置清单".into())),
            Err(err) => errors.push(format!("传入的内置清单：{err}")),
        }
    }
    match read_builtin().and_then(|bytes| parse_index(&bytes)) {
        Ok(index) => Ok((index, "本地内置清单".into())),
        Err(err) => {
            errors.push(format!("本地内置清单：{err}"));
            Err(errors.join("；"))
        }
    }
}

fn parse_index(bytes: &[u8]) -> Result<MarketplaceIndex, String> {
    if bytes.len() > MAX_INDEX_BYTES {
        return Err("市场清单大小超限".into());
    }
    let index: MarketplaceIndex = serde_json::from_slice(bytes).map_err(|err| err.to_string())?;
    if index.schema_version != 1 {
        return Err(format!("不支持的市场清单版本：{}", index.schema_version));
    }
    let mut ids = HashSet::new();
    let mut slugs = HashSet::new();
    for plugin in &index.plugins {
        validate_package(plugin)?;
        if !ids.insert(&plugin.id) || !slugs.insert(&plugin.slug) {
            return Err(format!("市场清单有重复的插件：{}", plugin.id));
        }
    }
    Ok(index)
}

fn normalize_custom_url(url: Option<&str>) -> Result<Option<String>, String> {
    url.map(str::trim)
        .filter(|url| !url.is_empty())
        .map(validate_public_https_url)
        .transpose()
}

fn valid_filename(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let device = stem.to_ascii_uppercase();
    let ports = |prefix| {
        device.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\<>:\"|?*".contains(c))
        && !matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !ports("COM")
        && !ports("LPT")
}

fn path_segments(path: &str) -> Result<Vec<&str>, String> {
    let segments: Vec<_> = path.split(['/', '\\']).collect();
    if segments.iter().all(|segment| valid_filename(segment)) {
        Ok(segments)
    } else {
        Err(format!("不安全的插件文件路径：{path}"))
    }
}

fn valid_slug(slug: &str) -> bool {
    valid_filename(slug)
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn validate_package(plugin: &MarketplacePlugin) -> Result<(), String> {
    if !valid_slug(&plugin.slug) {
        return Err(format!("不安全的插件目录名：{}", plugin.slug));
    }
    if plugin.files.is_empty() {
        return Err(format!("插件 {} 的文件清单为空", plugin.id));
    }
    let mut paths = HashSet::new();
    for file in &plugin.files {
        let segments = path_segments(&file.path)?;
        if !paths.insert(segments.join("/").to_lowercase()) {
            return Err(format!("重复的插件文件路径：{}", file.path));
        }
        if file.sha256.len() != 64 || !file.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("无效的 SHA-256：{}", file.path));
        }
    }
    Ok(())
}

fn fetch_bytes(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        xz_bridges::winhttp::get_public_https(url, limit)
    }
    #[cfg(not(windows))]
    {
        let _ = (url, limit);
        Err("在线插件市场需要 Windows".into())
    }
}

fn custom_base(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or(url);
    let authority_end = "https://".len();
    match url[authority_end..].rfind('/') {
        Some(last_slash) => url[..=authority_end + last_slash].to_owned(),
        None => format!("{url}/"),
    }
}

fn encode_file_url(segments: &[&str]) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::new();
    for (index, segment) in segments.iter().enumerate() {
        if index != 0 {
            encoded.push('/');
        }
        for b in segment.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                encoded.push(char::from(b));
            } else {
                let _ = write!(encoded, "%{b:02X}");
            }
        }
    }
    encoded
}

fn download_file(bases: &[&str], slug: &str, segments: &[&str]) -> Result<Vec<u8>, String> {
    let path = encode_file_url(segments);
    let mut errors = Vec::new();
    for base in bases {
        let prefixes: &[&str] = if base.ends_with("/plugins/") {
            &[""]
        } else {
            &["", "plugins/"]
        };
        for bundle_prefix in prefixes {
            let url = validate_public_https_url(&format!("{base}{bundle_prefix}{slug}/{path}"))?;
            match fetch_bytes(&url, MAX_FILE_BYTES) {
                Ok(bytes) => return Ok(bytes),
                Err(err) => errors.push(err),
            }
        }
    }
    Err(format!("{path}：{}", errors.join("；")))
}

pub fn install_marketplace_plugin(
    plugin: &MarketplacePlugin,
    custom_url: Option<&str>,
    target_plugins_dir: &Path,
    local_fallback_plugin_dir: Option<&Path>,
) -> Result<PluginCardSnapshot, String> {
    validate_package(plugin)?;
    let custom = normalize_custom_url(custom_url)?
        .as_deref()
        .map(custom_base);
    let defaults = [GITHUB_MARKETPLACE_RAW_BASE, GITHUB_MARKETPLACE_CDN_BASE];
    let custom_bases = [custom.as_deref().unwrap_or_default()];
    let bases: &[_] = if custom.is_some() {
        &custom_bases
    } else {
        &defaults
    };
    let local = local_fallback_plugin_dir.map(plain_directory).transpose()?;
    let root = prepare_root(target_plugins_dir)?;
    if local
        .as_ref()
        .is_some_and(|source| root.starts_with(source))
    {
        return Err("插件来源目录包含安装目录".into());
    }
    let _lock = lock_marketplace(&root)?;
    let stage = Stage::new(&root)?;
    let staged_plugin = stage.path.join(&plugin.slug);
    fs::create_dir(&staged_plugin).map_err(io_error)?;
    let mut total_bytes = 0;
    for file in &plugin.files {
        let segments = path_segments(&file.path)?;
        let bytes = match &local {
            Some(source) => {
                let mut path = source.clone();
                for segment in &segments[..segments.len() - 1] {
                    path.push(segment);
                    plain_directory(&path)?;
                }
                path.push(segments[segments.len() - 1]);
                read_bounded(&path, MAX_FILE_BYTES)?
            }
            None => download_file(bases, &plugin.slug, &segments)?,
        };
        total_bytes += bytes.len();
        if total_bytes > MAX_PACKAGE_BYTES {
            return Err("插件安装包大小超限".into());
        }
        if !sha256_hex(&bytes).eq_ignore_ascii_case(&file.sha256) {
            return Err(format!("SHA-256 校验失败：{}", file.path));
        }
        let destination = segments
            .iter()
            .fold(staged_plugin.clone(), |path, segment| path.join(segment));
        fs::create_dir_all(destination.parent().ok_or("插件文件缺少父目录")?).map_err(io_error)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(io_error)?;
        out.write_all(&bytes)
            .and_then(|()| out.sync_all())
            .map_err(io_error)?;
    }
    let card = validated_staging_card(&stage.path)?;
    if card.manifest.id != plugin.id
        || card.manifest.version != plugin.version
        || card.manifest.kind != plugin.kind
        || card.manifest.surfaces.floating_widget.enabled != plugin.supports_floating_widget
        || card
            .manifest
            .permissions
            .iter()
            .any(|permission| !plugin.permissions.contains(permission))
        || plugin
            .permissions
            .iter()
            .any(|permission| !card.manifest.permissions.contains(permission))
    {
        return Err("插件清单与市场元数据不一致".into());
    }
    recover_replacement(&root, &plugin.id)?;
    let destination = root.join(&plugin.slug);
    let existing = find_by_id(&root, &plugin.id)?;
    if existing.as_ref().is_some_and(|path| *path != destination) {
        return Err(format!("插件 {} 已安装在另一个目录", plugin.id));
    }
    match fs::symlink_metadata(&destination) {
        Ok(_) if existing.is_some() => {
            verify_child(&root, &destination)?;
            let backup = root.join(format!("{BACKUP_PREFIX}{}", plugin.slug));
            match fs::symlink_metadata(&backup) {
                Ok(_) => return Err(format!("插件备份目录已被占用：{}", backup.display())),
                Err(err) if err.kind() == io::ErrorKind::NotFound => (),
                Err(err) => return Err(io_error(err)),
            }
            fs::rename(&destination, &backup).map_err(io_error)?;
            if let Err(err) = fs::rename(&staged_plugin, &destination) {
                if let Err(restore) = fs::rename(&backup, &destination) {
                    return Err(format!(
                        "安装失败（{err}），恢复失败（{restore}）；旧版本保存在 {}",
                        backup.display()
                    ));
                }
                return Err(io_error(err));
            }
            // The new version is published. A locked backup can be cleaned on the next write.
            let _ = fs::rename(&backup, stage.path.join(".previous"));
        }
        Ok(_) => return Err(format!("安装目录已被占用：{}", plugin.slug)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            fs::rename(&staged_plugin, &destination).map_err(io_error)?;
        }
        Err(err) => return Err(io_error(err)),
    }
    Ok(card)
}

pub fn import_local_plugin_dir(
    source_dir: &Path,
    target_plugins_dir: &Path,
) -> Result<PluginCardSnapshot, String> {
    let source = plain_directory(source_dir)?;
    let dir_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| valid_filename(name) && !is_staging_name(name))
        .ok_or("本地插件目录名称不安全")?;
    if load_plugin_dir(&source, &PluginsConfig::default()).is_none() {
        return Err("本地插件目录缺少有效的 manifest.toml 或 manifest.json".into());
    }
    let root = prepare_root(target_plugins_dir)?;
    if root.starts_with(&source) {
        return Err("插件来源目录包含安装目录".into());
    }
    let _lock = lock_marketplace(&root)?;
    let stage = Stage::new(&root)?;
    let staged_plugin = stage.path.join(dir_name);
    copy_plain_tree(&source, &staged_plugin)?;
    let card = validated_staging_card(&stage.path)?;
    recover_replacement(&root, &card.manifest.id)?;
    if find_by_id(&root, &card.manifest.id)?.is_some() {
        return Err(format!("插件 {} 已安装", card.manifest.id));
    }
    for n in 1.. {
        let path = if n == 1 {
            root.join(dir_name)
        } else {
            root.join(format!("{dir_name}-{n}"))
        };
        match fs::symlink_metadata(&path) {
            Ok(_) => continue,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::rename(&staged_plugin, path).map_err(io_error)?;
                return Ok(card);
            }
            Err(err) => return Err(io_error(err)),
        }
    }
    unreachable!()
}

pub fn uninstall_plugin_by_id(plugin_id: &str, target_plugins_dir: &Path) -> Result<(), String> {
    let root = plain_directory(target_plugins_dir)?;
    let _lock = lock_marketplace(&root)?;
    recover_replacement(&root, plugin_id)?;
    let path =
        find_by_id(&root, plugin_id)?.ok_or_else(|| format!("找不到已安装的插件：{plugin_id}"))?;
    verify_child(&root, &path)?;
    let mut stage = Stage::new(&root)?;
    let removed = stage.path.join("removed");
    fs::rename(&path, &removed).map_err(io_error)?;
    if let Err(err) = remove_child(&stage.path, &removed) {
        stage.keep = true;
        return Err(format!(
            "插件已停用，清理 {} 失败：{err}",
            removed.display()
        ));
    }
    Ok(())
}

fn io_error(err: io::Error) -> String {
    err.to_string()
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if is_reparse_point(&meta) || !meta.is_file() || meta.len() > limit as u64 {
        return Err(format!("文件类型不安全或大小超限：{}", path.display()));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(io_error)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > limit {
        return Err(format!("文件大小超限：{}", path.display()));
    }
    Ok(bytes)
}

fn plain_directory(path: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_dir() || is_reparse_point(&meta) {
        return Err(format!("不是安全的普通目录：{}", path.display()));
    }
    fs::canonicalize(path).map_err(io_error)
}

fn prepare_root(path: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(path).map_err(io_error)?;
    plain_directory(path)
}

fn copy_plain_tree(source: &Path, target: &Path) -> Result<(), String> {
    const MAX_LOCAL_PLUGIN_FILES: usize = 512;
    let mut directories = vec![(source.to_owned(), target.to_owned())];
    let mut copied_files = 0usize;
    let mut copied_bytes = 0usize;
    while let Some((src, dst)) = directories.pop() {
        plain_directory(&src)?;
        fs::create_dir(&dst).map_err(io_error)?;
        for entry in fs::read_dir(&src).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let name = entry.file_name();
            if !name.to_str().is_some_and(valid_filename) {
                return Err(format!("不安全的插件文件名称：{}", entry.path().display()));
            }
            let meta = fs::symlink_metadata(entry.path()).map_err(io_error)?;
            if is_reparse_point(&meta) {
                return Err(format!("插件包含重解析点：{}", entry.path().display()));
            }
            let dest = dst.join(name);
            if meta.is_dir() {
                directories.push((entry.path(), dest));
            } else if meta.is_file() {
                copied_files += 1;
                if copied_files > MAX_LOCAL_PLUGIN_FILES {
                    return Err(format!(
                        "本地插件文件数超出上限（最多 {MAX_LOCAL_PLUGIN_FILES} 个）"
                    ));
                }
                let file_bytes = usize::try_from(meta.len()).unwrap_or(usize::MAX);
                copied_bytes = copied_bytes.saturating_add(file_bytes);
                if copied_bytes > MAX_PACKAGE_BYTES {
                    return Err("本地插件目录总大小超出上限".to_owned());
                }
                fs::copy(entry.path(), dest).map_err(io_error)?;
            } else {
                return Err(format!("插件包含非普通文件：{}", entry.path().display()));
            }
        }
    }
    Ok(())
}

fn validated_staging_card(dir: &Path) -> Result<PluginCardSnapshot, String> {
    scan_plugins_dir_unlocked(dir, &PluginsConfig::default())
        .into_iter()
        .next()
        .ok_or_else(|| "插件文件未通过清单和包含路径校验".to_owned())
}

pub(crate) fn is_staging_name(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with(STAGE_PREFIX)
}

pub(crate) fn backup_slug(name: &str) -> Option<&str> {
    name.strip_prefix(BACKUP_PREFIX)
        .filter(|slug| valid_slug(slug))
}

fn recover_replacement(root: &Path, id: &str) -> Result<(), String> {
    for entry in fs::read_dir(root).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        let name = entry.file_name();
        let Some(slug) = name.to_str().and_then(backup_slug) else {
            continue;
        };
        let backup = entry.path();
        if load_plugin_id(&backup).as_deref() != Some(id) {
            continue;
        }
        let path = root.join(slug);
        match fs::symlink_metadata(&path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                verify_child(root, &backup)?;
                fs::rename(&backup, &path).map_err(io_error)?;
            }
            Ok(_) if load_plugin_id(&path).as_deref() == Some(id) => {
                verify_child(root, &backup)?;
                let cleanup = Stage::new(root)?;
                fs::rename(&backup, cleanup.path.join(".previous")).map_err(io_error)?;
            }
            Ok(_) => return Err(format!("插件恢复目标已被占用：{}", path.display())),
            Err(err) => return Err(io_error(err)),
        }
    }
    Ok(())
}

fn find_by_id(root: &Path, id: &str) -> Result<Option<PathBuf>, String> {
    let mut found = None;
    for entry in fs::read_dir(root).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        if is_staging_name(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let path = entry.path();
        if load_plugin_id(&path).as_deref() == Some(id) {
            if found.is_some() {
                return Err(format!("多个插件目录使用同一 ID：{id}"));
            }
            found = Some(path);
        }
    }
    Ok(found)
}

fn open_marketplace_lock(root: &Path) -> Result<File, String> {
    let lock_path = root.join(".xz-marketplace.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(io_error)?;
    let meta = fs::symlink_metadata(lock_path).map_err(io_error)?;
    if !meta.is_file() || is_reparse_point(&meta) {
        return Err("插件市场锁文件类型不安全".into());
    }
    Ok(lock)
}

fn lock_marketplace(root: &Path) -> Result<File, String> {
    let lock = open_marketplace_lock(root)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut backoff_ms = 10u64;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock) => {
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Err("插件市场正忙，请稍后重试".into());
                }
                let rem = deadline.saturating_duration_since(now);
                std::thread::sleep(std::time::Duration::from_millis(backoff_ms).min(rem));
                backoff_ms = (backoff_ms * 2).min(120);
            }
            Err(fs::TryLockError::Error(err)) => return Err(io_error(err)),
        }
    }
}

pub(crate) fn lock_for_scan(root: &Path) -> Option<File> {
    let lock = open_marketplace_lock(root).ok()?;
    lock.lock_shared().ok()?;
    Some(lock)
}

fn verify_child(parent: &Path, path: &Path) -> Result<(), String> {
    if plain_directory(path)?.parent() != Some(parent) {
        return Err(format!("插件目录越界：{}", path.display()));
    }
    Ok(())
}

fn remove_child(parent: &Path, path: &Path) -> Result<(), String> {
    verify_child(parent, path)?;
    fs::remove_dir_all(path).map_err(io_error)
}

struct Stage {
    root: PathBuf,
    path: PathBuf,
    keep: bool,
}

impl Stage {
    fn new(root: &Path) -> Result<Self, String> {
        static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
        loop {
            let suffix = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("{STAGE_PREFIX}{}-{suffix}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        root: root.into(),
                        path,
                        keep: false,
                    })
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(io_error(err)),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.keep {
            let _ = remove_child(&self.root, &self.path);
        }
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;
    const INITIAL: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut state = INITIAL;
    let (blocks, tail) = data.as_chunks::<64>();
    for block in blocks {
        compress_sha256(&mut state, block);
    }
    let mut final_blocks = [0u8; 128];
    final_blocks[..tail.len()].copy_from_slice(tail);
    final_blocks[tail.len()] = 0x80;
    let padded_len = if tail.len() < 56 { 64 } else { 128 };
    let bit_length = (data.len() as u64).wrapping_mul(8);
    final_blocks[padded_len - 8..padded_len].copy_from_slice(&bit_length.to_be_bytes());
    for block in final_blocks[..padded_len].as_chunks::<64>().0 {
        compress_sha256(&mut state, block);
    }
    let mut hex = String::with_capacity(64);
    for word in state {
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

fn compress_sha256(state: &mut [u32; 8], block: &[u8; 64]) {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut schedule = [0u32; 64];
    for (word, bytes) in schedule.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for i in 16..64 {
        let x = schedule[i - 15];
        let sigma0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let y = schedule[i - 2];
        let sigma1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        schedule[i] = schedule[i - 16]
            .wrapping_add(sigma0)
            .wrapping_add(schedule[i - 7])
            .wrapping_add(sigma1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (&k, &word) in K.iter().zip(&schedule) {
        let sigma1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(sigma1)
            .wrapping_add(choose)
            .wrapping_add(k)
            .wrapping_add(word);
        let sigma0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let t2 = sigma0.wrapping_add(majority);
        (a, b, c, d, e, f, g, h) = (t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g);
    }
    for (word, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const MANIFEST: &str = r#"
id = "com.example.test"
name = "Marketplace Test"
version = "1.0.0"
api_version = "1"
kind = "toml-card"
entry = "manifest.toml"

[surfaces.floating_widget]
enabled = true
"#;

    const INDEX: &str = r#"{"schema_version":1,"updated_at":"2026-12-06","plugins":[]}"#;

    fn fixture() -> Stage {
        Stage::new(&plain_directory(&std::env::temp_dir()).unwrap()).unwrap()
    }

    fn package() -> MarketplacePlugin {
        MarketplacePlugin {
            id: "com.example.test".into(),
            slug: "test-plugin".into(),
            name: "Marketplace Test".into(),
            version: "1.0.0".into(),
            author: "Tests".into(),
            description: String::new(),
            kind: PluginKind::TomlCard,
            permissions: Vec::new(),
            supports_floating_widget: true,
            supports_island: false,
            category: None,
            files: vec![MarketplaceFile {
                path: "manifest.toml".into(),
                sha256: sha256_hex(MANIFEST.as_bytes()),
            }],
            tags: Vec::new(),
        }
    }

    #[test]
    fn legacy_xzclean_marketplace_category_matches_bundled_manifest() {
        let index: MarketplaceIndex = serde_json::from_str(include_str!(
            "../../../packaging/bundle/ai/marketplace-registry.json"
        ))
        .unwrap();
        let xzclean = index
            .plugins
            .iter()
            .find(|plugin| plugin.id == "com.xzisland.temp_dns_cleaner")
            .unwrap();
        let manifest: xz_core::PluginManifest = toml::from_str(include_str!(
            "../../../packaging/bundle/plugins/temp-dns-cleaner/manifest.toml"
        ))
        .unwrap();
        assert_eq!(xzclean.resolved_category(), PluginCategory::Hybrid);
        assert_eq!(xzclean.resolved_category(), manifest.resolved_category());

        let mut desktop = package();
        assert_eq!(desktop.resolved_category(), PluginCategory::DesktopWidget);
        desktop.category = Some(PluginCategory::IslandModule);
        assert_eq!(desktop.resolved_category(), PluginCategory::IslandModule);
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        for (input, expected) in [
            (
                "",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ] {
            assert_eq!(sha256_hex(input.as_bytes()), expected);
        }
        assert_eq!(
            sha256_hex(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn tries_sources_in_order_then_loads_fallback_json_or_file() {
        let attempts = RefCell::new(Vec::new());
        let unavailable = |url: &str, _| {
            attempts.borrow_mut().push(url.to_owned());
            Err("offline".into())
        };
        let (index, source) = fetch_index(None, Some(INDEX), unavailable, || {
            panic!("built-in file should not be read")
        })
        .unwrap();
        assert_eq!(
            *attempts.borrow(),
            [GITHUB_MARKETPLACE_RAW_URL, GITHUB_MARKETPLACE_CDN_URL]
        );
        assert_eq!(index.schema_version, 1);
        assert_eq!(source, "本地内置清单");

        attempts.borrow_mut().clear();
        let mirror = "https://mirror.example.org/registry.json";
        let (_, source) = fetch_index(Some(mirror), None, unavailable, || {
            Ok(INDEX.as_bytes().to_vec())
        })
        .unwrap();
        assert_eq!(*attempts.borrow(), [mirror]);
        assert_eq!(source, "本地内置清单");
        assert!(fetch_index(
            Some("https://127.0.0.1/registry.json"),
            None,
            unavailable,
            || { panic!("invalid custom URL should fail before fallback") }
        )
        .is_err());
    }

    #[test]
    fn online_source_names_follow_the_successful_fetch() {
        let (_, source) = fetch_index(
            None,
            None,
            |url, _| {
                if url == GITHUB_MARKETPLACE_CDN_URL {
                    Ok(INDEX.as_bytes().to_vec())
                } else {
                    Ok(b"invalid JSON".to_vec())
                }
            },
            || panic!("CDN is available in this fixture"),
        )
        .unwrap();
        assert_eq!(source, "jsDelivr CDN");
        assert_eq!(
            custom_base("https://mirror.example.org:444/market/registry.json?key=test"),
            "https://mirror.example.org:444/market/"
        );
        assert_eq!(
            encode_file_url(&["assets", "a# b.txt"]),
            "assets/a%23%20b.txt"
        );
    }

    #[test]
    fn rejects_unsafe_paths_and_windows_aliases_before_installation() {
        let fixtures = fixture();
        let target = fixtures.path.join("plugins");
        for path in [
            "../outside",
            "a/../outside",
            "..\\outside",
            "/absolute",
            "C:\\absolute",
            "a.txt:secret",
            "a//b",
            "assets/NUL.txt",
            "a. ",
            "a/./b",
        ] {
            let mut candidate = package();
            candidate.files[0].path = path.into();
            assert!(
                install_marketplace_plugin(&candidate, None, &target, None).is_err(),
                "{path}"
            );
        }
        for slug in ["", "..", "C:", "UPPER", "assets/gallery", "a\\b", "con"] {
            let mut candidate = package();
            candidate.slug = slug.into();
            assert!(
                install_marketplace_plugin(&candidate, None, &target, None).is_err(),
                "{slug}"
            );
        }
        assert!(!target.exists());
    }

    #[test]
    fn local_install_updates_only_after_hash_and_manifest_validation() {
        let fixtures = fixture();
        let source = fixtures.path.join("source");
        let target = fixtures.path.join("plugins");
        fs::create_dir(&source).unwrap();
        let manifest = source.join("manifest.toml");
        fs::write(&manifest, MANIFEST).unwrap();
        let mut candidate = package();
        let install =
            |p: &MarketplacePlugin| install_marketplace_plugin(p, None, &target, Some(&source));
        let card = install(&candidate).unwrap();
        assert_eq!(card.manifest.id, candidate.id);

        let updated = MANIFEST.replace("1.0.0", "2.0.0");
        fs::write(&manifest, &updated).unwrap();
        let err = install(&candidate).unwrap_err();
        assert!(err.contains("SHA-256"));
        let installed = target.join("test-plugin/manifest.toml");
        assert_eq!(fs::read_to_string(&installed).unwrap(), MANIFEST);

        candidate.files[0].sha256 = sha256_hex(updated.as_bytes()).to_ascii_uppercase();
        assert!(install(&candidate).unwrap_err().contains("市场元数据"));
        assert_eq!(fs::read_to_string(&installed).unwrap(), MANIFEST);
        candidate.version = "2.0.0".into();
        assert_eq!(install(&candidate).unwrap().manifest.version, "2.0.0");
        assert_eq!(fs::read_to_string(installed).unwrap(), updated);
    }

    #[test]
    fn imports_and_uninstalls_only_the_matching_direct_child() {
        let fixtures = fixture();
        let source = fixtures.path.join("source");
        let target = fixtures.path.join("plugins");
        let neighbor = target.join("source");
        fs::create_dir_all(&neighbor).unwrap();
        fs::write(neighbor.join("keep.txt"), "keep").unwrap();
        fs::create_dir_all(source.join("assets")).unwrap();
        fs::write(source.join("manifest.toml"), MANIFEST).unwrap();
        fs::write(source.join("assets/file.txt"), "contents").unwrap();
        let card = import_local_plugin_dir(&source, &target).unwrap();
        let imported = target.join("source-2");
        assert_eq!(
            fs::read_to_string(imported.join("assets/file.txt")).unwrap(),
            "contents"
        );
        assert!(import_local_plugin_dir(&source, &target).is_err());
        uninstall_plugin_by_id(&card.manifest.id, &target).unwrap();
        assert!(!imported.exists());
        assert!(source.exists());
        assert!(neighbor.join("keep.txt").exists());
        assert!(uninstall_plugin_by_id("../source", &target).is_err());
    }

    #[test]
    fn interrupted_replace_is_visible_and_recovered_before_uninstall() {
        let fixtures = fixture();
        let target = fixtures.path.join("plugins");
        let backup = target.join(format!("{BACKUP_PREFIX}test-plugin"));
        fs::create_dir_all(&backup).unwrap();
        let manifest = backup.join("manifest.toml");
        fs::write(&manifest, MANIFEST).unwrap();
        let cards = crate::scan_plugins_dir(&target, &PluginsConfig::default());
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].manifest.id, "com.example.test");

        // A missing entry disables its card but still leaves manifest ownership readable.
        fs::write(
            &manifest,
            MANIFEST.replace("entry = \"manifest.toml\"", "entry = \"missing.bin\""),
        )
        .unwrap();
        assert!(crate::scan_plugins_dir(&target, &PluginsConfig::default()).is_empty());
        uninstall_plugin_by_id("com.example.test", &target).unwrap();
        assert!(!backup.exists());
        assert!(!target.join("test-plugin").exists());
    }

    #[test]
    fn imports_json_plugin_with_a_declared_widget_card() {
        let fixtures = fixture();
        let source = fixtures.path.join("widget");
        let target = fixtures.path.join("plugins");
        fs::create_dir(&source).unwrap();
        fs::write(
            source.join("manifest.json"),
            r#"{
            "id": "com.example.json",
            "name": "JSON Widget",
            "version": "1.0.0",
            "api_version": "1",
            "kind": "toml-card",
            "entry": "manifest.json",
            "surfaces": { "floating_widget": { "enabled": true } },
            "card": {
                "badge_text": "JSON",
                "summary_text": "Widget",
                "nodes": [{ "type": "text", "text": "Hello" }]
            }
        }"#,
        )
        .unwrap();
        let card = import_local_plugin_dir(&source, &target).unwrap();
        assert_eq!(card.badge_text, "JSON");
        assert_eq!(card.summary_text, "Widget");
        assert_eq!(card.nodes.len(), 1);
        assert!(card.manifest.surfaces.floating_widget.enabled);
    }
}
