use std::{
    cmp::Reverse,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use xz_core::FileSortMode;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_unix: u64,
    pub extension: Option<String>,
}

pub fn list_folder_entries(path: &Path) -> Result<Vec<FolderEntry>, String> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let path = entry.path();
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        entries.push(FolderEntry {
            name,
            is_dir: meta.is_dir(),
            size_bytes: if meta.is_dir() { 0 } else { meta.len() },
            modified_unix: meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_secs()),
            extension: (!meta.is_dir())
                .then(|| {
                    path.extension()
                        .map(|extension| extension.to_string_lossy().into_owned())
                })
                .flatten(),
            path,
        });
    }
    sort_folder_entries(&mut entries, FileSortMode::Name);
    Ok(entries)
}

pub fn sort_folder_entries(entries: &mut [FolderEntry], mode: FileSortMode) {
    entries.sort_by_cached_key(|entry| {
        let modified = match mode {
            FileSortMode::Modified => Reverse(entry.modified_unix),
            _ => Reverse(0),
        };
        let extension = match mode {
            FileSortMode::Kind => entry
                .extension
                .as_deref()
                .filter(|extension| !extension.is_empty())
                .map(str::to_lowercase),
            _ => None,
        };
        (
            !entry.is_dir,
            modified,
            extension.is_none(),
            extension,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
}

pub fn open_path_in_shell(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    return native::open(path);
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Opening paths in the Windows shell requires Windows".into())
    }
}

pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    return native::reveal(path);
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Explorer requires Windows".into())
    }
}

pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    return native::recycle(path);
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("The Windows Recycle Bin requires Windows".into())
    }
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

fn create_copy(
    src: &Path,
    dest: &Path,
    meta: &fs::Metadata,
    created: &mut Vec<(PathBuf, bool)>,
) -> io::Result<()> {
    if linked(meta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Dropped links are unsupported",
        ));
    }
    if meta.is_dir() {
        fs::create_dir(dest)?;
        created.push((dest.to_owned(), true));
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            create_copy(
                &entry.path(),
                &dest.join(entry.file_name()),
                &entry.metadata()?,
                created,
            )?;
        }
    } else if meta.is_file() {
        let mut from = File::open(src)?;
        let mut to = OpenOptions::new().write(true).create_new(true).open(dest)?;
        created.push((dest.to_owned(), false));
        io::copy(&mut from, &mut to)?;
        to.sync_all()?;
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported dropped entry",
        ));
    }
    Ok(())
}

fn copy_name(original: &OsStr, is_dir: bool, attempt: usize) -> OsString {
    if attempt == 1 {
        return original.to_owned();
    }
    let path = Path::new(original);
    let mut name = if is_dir {
        original
    } else {
        path.file_stem().unwrap_or(original)
    }
    .to_owned();
    name.push(format!(" ({attempt})"));
    if let Some(extension) = path.extension().filter(|_| !is_dir) {
        name.push(".");
        name.push(extension);
    }
    name
}

pub fn copy_dropped_files_into_folder(
    files: &[PathBuf],
    target_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    let target = fs::canonicalize(target_dir).map_err(|e| e.to_string())?;
    if !target.is_dir() {
        return Err("The File Box destination is not a directory".into());
    }
    let mut copied = Vec::with_capacity(files.len());
    for file in files {
        let meta = fs::symlink_metadata(file).map_err(|e| e.to_string())?;
        if meta.is_dir() && target.starts_with(fs::canonicalize(file).map_err(|e| e.to_string())?) {
            return Err("A folder cannot be copied into itself".into());
        }
        let name = file.file_name().ok_or("Dropped entry has no file name")?;
        let mut copied_path = None;
        for attempt in 1..=1000 {
            let dest = target.join(copy_name(name, meta.is_dir(), attempt));
            let mut created = Vec::new();
            match create_copy(file, &dest, &meta, &mut created) {
                Ok(()) => {
                    copied_path =
                        Some(target_dir.join(dest.file_name().ok_or("Copy has no file name")?));
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && created.is_empty() => {}
                Err(e) => {
                    for (path, dir) in created.into_iter().rev() {
                        if dir {
                            let _ = fs::remove_dir(path);
                        } else {
                            let _ = fs::remove_file(path);
                        }
                    }
                    return Err(format!("{}: {e}", file.display()));
                }
            }
        }
        copied.push(copied_path.ok_or("Too many duplicate File Box names")?);
    }
    Ok(copied)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::{
                Shell::{
                    FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
                    ShellExecuteW, FOFX_RECYCLEONDELETE, FOF_WANTNUKEWARNING,
                },
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
    };

    fn wide(value: &OsStr) -> Result<Vec<u16>, String> {
        let mut units: Vec<_> = value.encode_wide().collect();
        if units.contains(&0) {
            return Err("Path contains a NUL character".into());
        }
        units.push(0);
        Ok(units)
    }

    fn execute(file: PCWSTR, parameters: PCWSTR) -> Result<(), String> {
        let _apartment = crate::Apartment::enter().map_err(|e| e.to_string())?;
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                file,
                parameters,
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize > 32 {
            Ok(())
        } else {
            Err(format!(
                "Windows shell operation failed ({})",
                result.0 as isize
            ))
        }
    }

    pub(super) fn open(path: &Path) -> Result<(), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let name = wide(path.as_os_str())?;
        execute(PCWSTR(name.as_ptr()), PCWSTR::null())
    }

    pub(super) fn reveal(path: &Path) -> Result<(), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let mut parameters = OsString::from("/select,\"");
        parameters.push(path.as_os_str());
        parameters.push("\"");
        let parameters = wide(&parameters)?;
        execute(w!("explorer.exe"), PCWSTR(parameters.as_ptr()))
    }

    pub(super) fn recycle(path: &Path) -> Result<(), String> {
        let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
        if absolute.file_name().is_none() {
            return Err("Cannot recycle a volume root".into());
        }
        let _apartment = crate::Apartment::enter().map_err(|e| e.to_string())?;
        let path = wide(absolute.as_os_str())?;
        let result: windows::core::Result<bool> = (|| unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None)?;
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            operation.SetOperationFlags(FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING)?;
            operation.DeleteItem(&item, None)?;
            operation.PerformOperations()?;
            Ok(operation.GetAnyOperationsAborted()?.as_bool())
        })();
        if result.map_err(|e| e.to_string())? {
            Err("Recycle operation was canceled".into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_box_sort_modes_keep_directories_first() {
        let entries = [
            ("alpha.TXT", false, 1, Some("TXT")),
            ("beta.png", false, 3, Some("png")),
            ("Zoo", true, 0, None),
            ("Gamma", false, 3, None),
            ("delta.txt", false, 1, Some("txt")),
        ]
        .map(|(name, is_dir, modified_unix, extension)| FolderEntry {
            name: name.into(),
            path: name.into(),
            is_dir,
            size_bytes: 0,
            modified_unix,
            extension: extension.map(String::from),
        });
        for (mode, expected) in [
            (
                FileSortMode::Name,
                ["Zoo", "alpha.TXT", "beta.png", "delta.txt", "Gamma"],
            ),
            (
                FileSortMode::Modified,
                ["Zoo", "beta.png", "Gamma", "alpha.TXT", "delta.txt"],
            ),
            (
                FileSortMode::Kind,
                ["Zoo", "beta.png", "alpha.TXT", "delta.txt", "Gamma"],
            ),
        ] {
            let mut entries = entries.clone();
            sort_folder_entries(&mut entries, mode);
            assert_eq!(entries.map(|entry| entry.name), expected);
        }
    }

    #[test]
    fn file_box_copies_and_preserves_colliding_files() {
        use std::time::SystemTime;
        let root = std::env::temp_dir().join(format!(
            "xzisland-file-box-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let source = root.join("source");
        let target = root.join("target");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(target.join("folder")).unwrap();
        fs::write(source.join("a.txt"), "new").unwrap();
        fs::write(target.join("a.txt"), "old").unwrap();
        fs::write(target.join("Desktop.INI"), "").unwrap();

        let copied = copy_dropped_files_into_folder(&[source.join("a.txt")], &target).unwrap();
        assert_eq!(copied, [target.join("a (2).txt")]);
        assert_eq!(fs::read_to_string(&copied[0]).unwrap(), "new");
        assert_eq!(fs::read_to_string(target.join("a.txt")).unwrap(), "old");
        assert!(source.join("a.txt").exists());
        let names: Vec<_> = list_folder_entries(&target)
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, ["folder", "a (2).txt", "a.txt"]);
        for path in [
            source.join("a.txt"),
            target.join("a.txt"),
            target.join("Desktop.INI"),
            copied[0].clone(),
        ] {
            fs::remove_file(path).unwrap();
        }
        for path in [source, target.join("folder"), target, root] {
            fs::remove_dir(path).unwrap();
        }
    }
}
