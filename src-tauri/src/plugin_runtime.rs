use crate::contract::{self, PluginManifest};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

pub fn plugins_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("XzIsland").join("plugins"))
}

pub fn scan_plugins_dir(root: &Path) -> Vec<PluginManifest> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut plugin_dirs: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    plugin_dirs.sort();

    let mut manifests = BTreeMap::new();
    for plugin_dir in plugin_dirs {
        let Some(manifest) = read_manifest(&plugin_dir.join("manifest.json")) else {
            continue;
        };
        if contract::validate_plugin_manifest(&manifest).is_err() {
            continue;
        }

        let Ok(entry_path) = plugin_dir.join(&manifest.entry).canonicalize() else {
            continue;
        };
        let Ok(plugin_dir) = plugin_dir.canonicalize() else {
            continue;
        };
        if entry_path.starts_with(&plugin_dir) && entry_path.is_file() {
            manifests.entry(manifest.id.clone()).or_insert(manifest);
        }
    }
    manifests.into_values().collect()
}

pub fn list_external_plugins() -> Vec<PluginManifest> {
    let Some(dir) = plugins_dir() else {
        return Vec::new();
    };
    if !dir.is_dir() && fs::create_dir_all(&dir).is_err() {
        return Vec::new();
    }
    scan_plugins_dir(&dir)
}

fn read_manifest(path: &Path) -> Option<PluginManifest> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return None;
    }
    match serde_json::from_slice(&bytes) {
        Ok(manifest) => Some(manifest),
        Err(error) => {
            eprintln!("Skipping invalid plugin manifest {path:?}: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{
        env, fs, process,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let root = env::temp_dir().join(format!(
                "xz-island-plugins-{}-{timestamp}-{sequence}",
                process::id()
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn write_plugin(&self, directory: &str, manifest: &Value) -> PathBuf {
            let plugin = self.0.join(directory);
            fs::create_dir_all(plugin.join("dist")).unwrap();
            fs::write(
                plugin.join("manifest.json"),
                serde_json::to_vec(manifest).unwrap(),
            )
            .unwrap();
            plugin
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn manifest(id: &str, entry: &str, permission: &str) -> Value {
        json!({
            "id": id,
            "name": "Test plugin",
            "version": "1.0.0",
            "apiVersion": "1",
            "entry": entry,
            "surfaces": { "islandCompact": { "enabled": true, "priority": 1.0 } },
            "permissions": [permission]
        })
    }

    #[test]
    fn accepts_valid_plugins_in_id_order() {
        let root = TestDir::new();
        let first = manifest("com.example.alpha", "./dist/index.js", "media.read");
        let second = manifest("com.example.beta", "./dist/index.js", "media.read");
        for (directory, manifest) in [("a", &second), ("z", &first)] {
            let plugin = root.write_plugin(directory, manifest);
            fs::write(plugin.join("dist/index.js"), "export {};").unwrap();
        }

        assert_eq!(
            scan_plugins_dir(&root.0),
            [
                serde_json::from_value::<PluginManifest>(first).unwrap(),
                serde_json::from_value::<PluginManifest>(second).unwrap()
            ]
        );
    }

    #[test]
    fn rejects_traversal_and_absolute_entry_paths() {
        let temp = TestDir::new();
        let outside = temp.0.join("evil.js");
        fs::write(&outside, "").unwrap();
        for (directory, entry) in [
            ("plugins/traversal", "../../evil.js"),
            ("plugins/windows-absolute", r"C:\evil.js"),
            ("plugins/absolute", outside.to_str().unwrap()),
        ] {
            temp.write_plugin(
                directory,
                &manifest("com.example.unsafe", entry, "media.read"),
            );
        }

        assert!(scan_plugins_dir(&temp.0.join("plugins")).is_empty());
    }

    #[test]
    fn skips_unknown_permissions_and_invalid_json() {
        let root = TestDir::new();
        let restricted = root.write_plugin(
            "restricted",
            &manifest("com.example.restricted", "./dist/index.js", "shell.exec"),
        );
        fs::write(restricted.join("dist/index.js"), "").unwrap();
        let malformed = root.write_plugin(
            "malformed",
            &manifest("com.example.malformed", "./dist/index.js", "media.read"),
        );
        fs::write(malformed.join("dist/index.js"), "").unwrap();
        fs::write(malformed.join("manifest.json"), "{").unwrap();

        assert!(scan_plugins_dir(&root.0).is_empty());
    }

    #[test]
    fn rejects_missing_entry_files_and_directories_as_entries() {
        let root = TestDir::new();
        root.write_plugin(
            "missing",
            &manifest("com.example.missing", "./dist/index.js", "media.read"),
        );
        root.write_plugin(
            "directory",
            &manifest("com.example.directory", "./dist", "media.read"),
        );

        assert!(scan_plugins_dir(&root.0).is_empty());
    }
}
