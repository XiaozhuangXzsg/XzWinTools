use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TempScanStats {
    pub target_dir: PathBuf,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TempCleanReport {
    pub target_dir: PathBuf,
    pub freed_bytes: u64,
    pub deleted_files: usize,
    pub deleted_dirs: usize,
    pub skipped_locked: usize,
    pub dns_flushed: bool,
    pub dns_message: String,
}

fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn is_protected_root(path: &Path) -> bool {
    if path.parent().is_none() || path.file_name().is_none() {
        return true;
    }
    #[cfg(windows)]
    {
        if path
            .parent()
            .is_some_and(|parent| parent.parent().is_none())
            && path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("windows"))
        {
            return true;
        }
        let windows_dir = native::windows_dir().and_then(|dir| fs::canonicalize(dir).ok());
        // Refuse even a nonstandard Windows root, including a DOS alias of that root.
        if windows_dir.is_some_and(|dir| {
            dir.to_string_lossy()
                .eq_ignore_ascii_case(&path.to_string_lossy())
        }) {
            return true;
        }
    }
    false
}

pub fn resolve_safe_temp_dir(override_dir: Option<&Path>) -> Result<PathBuf, String> {
    let target = override_dir.map(Path::to_owned).unwrap_or_else(|| {
        std::env::var_os("TEMP")
            .or_else(|| std::env::var_os("TMP"))
            .map_or_else(std::env::temp_dir, PathBuf::from)
    });
    if target.as_os_str().is_empty() || target.to_string_lossy().trim().is_empty() {
        return Err("TEMP 目录为空".into());
    }
    if override_dir.is_none() && !target.is_absolute() {
        return Err("TEMP 环境变量必须指向绝对路径".into());
    }
    // Never follow a user-controlled junction or symlink in a cleanup target's path.
    let target = std::path::absolute(target).map_err(|err| err.to_string())?;
    if target
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Err("TEMP 目录路径不能包含上级目录".into());
    }
    for directory in target.ancestors() {
        let metadata = fs::symlink_metadata(directory)
            .map_err(|err| format!("无法访问 TEMP 目录 {}：{err}", directory.display()))?;
        if is_reparse_point(&metadata) || !metadata.is_dir() {
            return Err(format!("TEMP 路径必须是普通目录：{}", directory.display()));
        }
    }
    let target = fs::canonicalize(&target).map_err(|err| err.to_string())?;
    if is_protected_root(&target) {
        return Err(format!(
            "禁止清理磁盘根目录或 Windows 系统根目录：{}",
            target.display()
        ));
    }
    Ok(target)
}

#[cfg(windows)]
fn pin_directory(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;

    // Prevent renaming or converting a directory (omit FILE_SHARE_DELETE) while allowing
    // concurrent reads/writes on ancestor directories like AppData\Local.
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    if is_reparse_point(&metadata) || !metadata.is_dir() {
        return Err(io::Error::other("不是普通目录"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TestDir(PathBuf);

    impl TestDir {
        fn create() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            // The Windows workspace sandbox may prohibit a directory handle to an
            // ancestor of TEMP while allowing read/write access inside TEMP itself.
            let dir = std::env::current_dir().unwrap().join(format!(
                "xz_cleaner_{}_{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn refuses_blank_and_root_targets() {
        assert!(resolve_safe_temp_dir(Some(Path::new(""))).is_err());
        #[cfg(windows)]
        for path in [r"C:\", r"D:\", r"X:\", r"C:\Windows"] {
            assert!(
                resolve_safe_temp_dir(Some(Path::new(path))).is_err(),
                "{path}"
            );
            assert!(clean_temp_dir(Path::new(path)).is_err(), "{path}");
        }
        #[cfg(not(windows))]
        assert!(resolve_safe_temp_dir(Some(Path::new("/"))).is_err());
    }

    #[test]
    fn scans_and_cleans_nested_contents_but_retains_target() {
        let target = TestDir::create();
        fs::create_dir_all(target.0.join("nested/empty")).unwrap();
        fs::write(target.0.join("root.dat"), b"abc").unwrap();
        fs::write(target.0.join("nested/child.dat"), b"12345").unwrap();

        let target_dir = fs::canonicalize(&target.0).unwrap();
        assert_eq!(
            scan_temp_dir(&target.0),
            TempScanStats {
                target_dir: target_dir.clone(),
                total_bytes: 8,
                file_count: 2,
                dir_count: 2,
            }
        );
        assert_eq!(
            clean_temp_dir(&target.0).unwrap(),
            TempCleanReport {
                target_dir,
                freed_bytes: 8,
                deleted_files: 2,
                deleted_dirs: 2,
                ..TempCleanReport::default()
            }
        );
        assert!(fs::read_dir(&target.0).unwrap().next().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn skips_a_file_that_does_not_share_deletion() {
        use std::os::windows::fs::OpenOptionsExt;

        let target = TestDir::create();
        fs::create_dir(target.0.join("nested")).unwrap();
        let locked = target.0.join("nested/locked.dat");
        fs::write(&locked, b"leave me").unwrap();
        fs::write(target.0.join("remove.dat"), b"gone").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&locked)
            .unwrap();
        let report = clean_temp_dir(&target.0).unwrap();
        assert_eq!(report.skipped_locked, 1);
        assert_eq!(report.freed_bytes, 4);
        assert_eq!(report.deleted_files, 1);
        assert_eq!(report.deleted_dirs, 0);
        assert!(locked.is_file());
        drop(held);
    }

    #[cfg(not(windows))]
    #[test]
    fn directory_symlinks_are_outside_the_scan_and_cleanup() {
        let target = TestDir::create();
        let other = TestDir::create();
        fs::write(other.0.join("keep.dat"), b"leave me").unwrap();
        std::os::unix::fs::symlink(&other.0, target.0.join("linked")).unwrap();
        let scan = scan_temp_dir(&target.0);
        assert_eq!((scan.file_count, scan.dir_count), (0, 0));
        let report = clean_temp_dir(&target.0).unwrap();
        assert_eq!((report.deleted_files, report.deleted_dirs), (0, 0));
        assert!(other.0.join("keep.dat").is_file());
    }
}

struct Directory {
    entries: fs::ReadDir,
    path: PathBuf,
    had_skip: bool,
    #[cfg(windows)]
    _pin: fs::File,
}

impl Directory {
    fn open(path: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        let pin = pin_directory(path)?;
        Ok(Self {
            entries: fs::read_dir(path)?,
            path: path.to_owned(),
            had_skip: false,
            #[cfg(windows)]
            _pin: pin,
        })
    }
}

#[derive(Default)]
struct Traversal {
    scan: TempScanStats,
    clean: TempCleanReport,
}

fn walk(target: &Path, clean: bool) -> io::Result<Traversal> {
    #[cfg(windows)]
    let _ancestors = {
        let ancestors: Vec<_> = target.ancestors().skip(1).collect();
        ancestors
            .into_iter()
            .rev()
            .map(pin_directory)
            .collect::<io::Result<Vec<_>>>()?
    };
    let mut stack = vec![Directory::open(target)?];
    let mut result = Traversal::default();
    while let Some(directory) = stack.last_mut() {
        let Some(entry) = directory.entries.next() else {
            let path = directory.path.clone();
            let had_skip = directory.had_skip;
            // Drop the directory's deny-delete handle before trying to remove it.
            stack.pop();
            if clean {
                if let Some(parent) = stack.last_mut() {
                    // A locked child already accounted for its own skip.
                    if had_skip {
                        parent.had_skip = true;
                    } else if fs::remove_dir(&path).is_ok() {
                        result.clean.deleted_dirs += 1;
                    } else {
                        result.clean.skipped_locked += 1;
                        parent.had_skip = true;
                    }
                }
            }
            continue;
        };
        let entry =
            entry.and_then(|entry| fs::symlink_metadata(entry.path()).map(|md| (entry.path(), md)));
        let Ok((path, metadata)) = entry else {
            result.clean.skipped_locked += 1;
            directory.had_skip = true;
            continue;
        };
        if is_reparse_point(&metadata) {
            directory.had_skip = true;
            continue;
        }
        if metadata.is_dir() {
            result.scan.dir_count += 1;
            match Directory::open(&path) {
                Ok(child) => stack.push(child),
                Err(_) => {
                    result.clean.skipped_locked += 1;
                    directory.had_skip = true;
                }
            }
        } else if metadata.is_file() {
            let bytes = metadata.len();
            result.scan.total_bytes = result.scan.total_bytes.saturating_add(bytes);
            result.scan.file_count += 1;
            if clean {
                match fs::remove_file(&path) {
                    Ok(()) => {
                        result.clean.deleted_files += 1;
                        result.clean.freed_bytes = result.clean.freed_bytes.saturating_add(bytes);
                    }
                    Err(_) => {
                        result.clean.skipped_locked += 1;
                        directory.had_skip = true;
                    }
                }
            }
        } else {
            directory.had_skip = true;
        }
    }
    Ok(result)
}

pub fn scan_temp_dir(target: &Path) -> TempScanStats {
    let resolved = resolve_safe_temp_dir(Some(target));
    let mut stats = resolved
        .as_ref()
        .ok()
        .and_then(|path| walk(path, false).ok())
        .map_or_else(TempScanStats::default, |result| result.scan);
    stats.target_dir = resolved.unwrap_or_else(|_| target.to_owned());
    stats
}

pub fn clean_temp_dir(target: &Path) -> Result<TempCleanReport, String> {
    let target = resolve_safe_temp_dir(Some(target))?;
    let mut report = walk(&target, true)
        .map_err(|err| format!("无法读取 TEMP 目录 {}：{err}", target.display()))?
        .clean;
    report.target_dir = target;
    Ok(report)
}

#[cfg(not(windows))]
pub fn flush_dns_cache() -> Result<String, String> {
    Err("刷新系统 DNS 缓存需要 Windows".into())
}

#[cfg(windows)]
pub use native::{flush_dns_cache, launch_elevated_deep_clean};

pub fn clean_temp_and_flush_dns() -> Result<TempCleanReport, String> {
    let mut report = clean_temp_dir(&resolve_safe_temp_dir(None)?)?;
    report.dns_message = match flush_dns_cache() {
        Ok(message) => {
            report.dns_flushed = true;
            message
        }
        Err(message) => message,
    };
    Ok(report)
}

#[cfg(not(windows))]
pub fn launch_elevated_deep_clean(_: &Path) -> Result<(), String> {
    Err("深度提权清理需要 Windows".into())
}

#[cfg(windows)]
mod native {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::{
        ffi::OsString,
        os::windows::{
            ffi::{OsStrExt, OsStringExt},
            process::CommandExt,
        },
        process::{Command, Stdio},
    };
    use windows::{
        core::{s, w, PCSTR, PCWSTR},
        Win32::{
            Foundation::{FreeLibrary, BOOL, FARPROC, HMODULE},
            UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_HIDE},
        },
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
        fn GetSystemWindowsDirectoryW(buffer: *mut u16, length: u32) -> u32;
        fn LoadLibraryW(path: PCWSTR) -> HMODULE;
        fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
    }

    fn trusted_directory(
        query: unsafe extern "system" fn(*mut u16, u32) -> u32,
    ) -> Option<PathBuf> {
        let mut units = [0; 260];
        let len = unsafe { query(units.as_mut_ptr(), units.len() as u32) } as usize;
        (len > 0 && len < units.len()).then(|| PathBuf::from(OsString::from_wide(&units[..len])))
    }

    pub(super) fn windows_dir() -> Option<PathBuf> {
        trusted_directory(GetSystemWindowsDirectoryW)
    }

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().chain([0]).collect()
    }

    fn try_native_flush(system: &Path) -> bool {
        let dll = wide(system.join("dnsapi.dll").as_os_str());
        unsafe {
            let library = LoadLibraryW(PCWSTR(dll.as_ptr()));
            if library.is_invalid() {
                return false;
            }
            let flushed =
                GetProcAddress(library, s!("DnsFlushResolverCache")).is_some_and(|symbol| {
                    let flush = std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn() -> BOOL,
                    >(symbol);
                    flush().as_bool()
                });
            let _ = FreeLibrary(library);
            flushed
        }
    }

    pub fn flush_dns_cache() -> Result<String, String> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let system = trusted_directory(GetSystemDirectoryW).ok_or("无法定位 Windows 系统目录")?;
        if try_native_flush(&system) {
            return Ok("DNS 缓存已刷新".into());
        }
        let status = Command::new(system.join("ipconfig.exe"))
            .arg("/flushdns")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|err| format!("无法刷新 DNS 缓存：{err}"))?;
        if status.success() {
            Ok("DNS 缓存已刷新".into())
        } else {
            Err(format!("DNS 刷新未成功（{status}）"))
        }
    }

    // Windows PowerShell also recognizes curly single quotes as delimiters. Split at
    // those characters so the original OS path can be reconstructed byte for byte.
    fn append_path_literal(script: &mut Vec<u16>, path: &Path) {
        script.push(b'\'' as u16);
        for unit in path.as_os_str().encode_wide() {
            match unit {
                0x27 => script.extend([unit, unit]),
                0x2018 => script.extend("'+[char]0x2018+'".encode_utf16()),
                0x2019 => script.extend("'+[char]0x2019+'".encode_utf16()),
                _ => script.push(unit),
            }
        }
        script.extend("'\n".encode_utf16());
    }

    fn deep_clean_script(original: &Path, windows: &Path, ipconfig: &Path) -> Vec<u16> {
        let mut script = Vec::new();
        for (variable, path) in [
            ("$original = ", original),
            ("$windows = ", windows),
            ("$ipconfig = ", ipconfig),
        ] {
            script.extend(variable.encode_utf16());
            append_path_literal(&mut script, path);
        }
        script.extend(DEEP_CLEAN_SCRIPT.encode_utf16());
        script
    }

    // Keep every ancestor pinned until its traversal finishes. Directory handles deny
    // write/delete sharing and are opened with OPEN_REPARSE_POINT, so the elevated
    // deletion cannot follow a directory that gets replaced by a junction mid-walk.
    const DEEP_CLEAN_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$native = [Diagnostics.Process].Assembly.GetType('Microsoft.Win32.UnsafeNativeMethods', $true)
$create = $native.GetMethod('CreateFile', [Reflection.BindingFlags]'Static,NonPublic')
if ($null -eq $create) { exit 1 }

function Open-SafeDirectory([string]$path) {
    # FILE_READ_ATTRIBUTES, FILE_SHARE_READ, OPEN_EXISTING, BACKUP_SEMANTICS | OPEN_REPARSE_POINT.
    $handle = $create.Invoke($null, @($path.psobject.BaseObject, [int]0x80, [int]1, [IntPtr]::Zero, [int]3, [int]0x02200000, [IntPtr]::Zero))
    try {
        if ($handle.IsInvalid) { throw 'Directory unavailable' }
        $attributes = [IO.File]::GetAttributes($path)
        if (($attributes -band [IO.FileAttributes]::ReparsePoint) -or
            -not ($attributes -band [IO.FileAttributes]::Directory)) { throw 'Unsafe directory' }
        return $handle
    } catch {
        $handle.Dispose()
        throw
    }
}

function Clear-Directory([string]$path) {
    foreach ($entry in [IO.Directory]::EnumerateFileSystemEntries($path)) {
        try {
            $attributes = [IO.File]::GetAttributes($entry)
            if ($attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
            if ($attributes -band [IO.FileAttributes]::Directory) {
                $child = Open-SafeDirectory $entry
                try { Clear-Directory $entry } finally { $child.Dispose() }
                [IO.Directory]::Delete($entry, $false)
            } else {
                [IO.File]::Delete($entry)
            }
        } catch { }
    }
}

function Clear-Target([string]$target) {
    if ($target -notmatch '^[A-Za-z]:\\') { throw 'Expected a local absolute path' }
    $path = [IO.Path]::GetFullPath($target)
    $root = [IO.Path]::GetPathRoot($path)
    $path = $path.TrimEnd('\')
    if ($path -ieq $root.TrimEnd('\') -or $path -ieq $windows -or
        $path -ieq (Join-Path $root 'Windows')) { throw 'Protected directory' }
    $parents = [Collections.Generic.Stack[string]]::new()
    for ($p = $path; $p; $p = [IO.Path]::GetDirectoryName($p)) { $parents.Push($p) }
    $handles = [Collections.Generic.Stack[Microsoft.Win32.SafeHandles.SafeFileHandle]]::new()
    try {
        while ($parents.Count -gt 0) { $handles.Push((Open-SafeDirectory ($parents.Pop()))) }
        Clear-Directory $path
    } finally {
        while ($handles.Count -gt 0) { $handles.Pop().Dispose() }
    }
}

$failed = $false
try { Clear-Target $original } catch { $failed = $true }
$systemTemp = Join-Path $windows 'Temp'
if ($original -ine $systemTemp) {
    try { Clear-Target $systemTemp } catch { $failed = $true }
}
& $ipconfig '/flushdns' | Out-Null
if ($failed -or $LASTEXITCODE -ne 0) { exit 1 }
"#;

    pub fn launch_elevated_deep_clean(original_temp: &Path) -> Result<(), String> {
        use std::path::{Component, Prefix};
        let original = resolve_safe_temp_dir(Some(original_temp))?;
        let mut components = original.components();
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Err("深度清理要求使用本地磁盘路径".into());
        };
        let drive = match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err("深度清理要求使用本地磁盘路径".into()),
        };
        components.next(); // The canonical path starts with a drive prefix and its root.
        let mut original = PathBuf::from(format!("{}:\\", char::from(drive)));
        original.extend(components);
        let system = trusted_directory(GetSystemDirectoryW).ok_or("无法定位 Windows 系统目录")?;
        let windows = windows_dir().ok_or("无法定位 Windows 根目录")?;
        let script = deep_clean_script(&original, &windows, &system.join("ipconfig.exe"));
        let encoded = STANDARD.encode(
            script
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let arguments: Vec<u16> =
            format!("-NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}")
                .encode_utf16()
                .chain([0])
                .collect();
        let executable = wide(
            system
                .join(r"WindowsPowerShell\v1.0\powershell.exe")
                .as_os_str(),
        );
        let working_dir = wide(system.as_os_str());
        let launched = unsafe {
            ShellExecuteW(
                None,
                w!("runas"),
                PCWSTR(executable.as_ptr()),
                PCWSTR(arguments.as_ptr()),
                PCWSTR(working_dir.as_ptr()),
                SW_HIDE,
            )
        };
        if launched.0 as isize > 32 {
            Ok(())
        } else {
            Err("深度清理启动失败或已取消授权".into())
        }
    }
}
