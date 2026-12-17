//! Detached Windows application/file/URL launcher.
//!
//! Launches external apps (e.g. WeChat, QQ, browsers, Dock apps, files) parented to `explorer.exe`
//! so Windows Task Manager never groups external process trees under `XzIsland Native`.

use std::path::Path;

/// Opens an external executable, shortcut, file, folder, URL, or URI scheme detached from
/// `XzIsland Native`'s process tree.
pub fn open_detached(target: &str, args: &str) -> Result<(), String> {
    if target.contains(['\0', '\r', '\n']) {
        return Err("无效的启动目标。".into());
    }
    let target = target.trim();
    if target.is_empty() {
        return Err("无效的启动目标。".into());
    }
    if args.contains(['\0', '\r', '\n']) {
        return Err("无效的启动参数。".into());
    }
    #[cfg(windows)]
    {
        native::open_detached(target, args)
    }
    #[cfg(not(windows))]
    {
        let _ = (target, args);
        Err("当前平台不支持外部脱离启动。".into())
    }
}

/// Convenience helper for opening a target with no extra arguments.
pub fn open_target_detached(target: &str) -> Result<(), String> {
    open_detached(target, "")
}

/// Entry point invoked by the short-lived `xz-island --detached-open <target> [args]` trampoline.
pub fn run_detached_open_helper(target: &str, args: &str) -> Result<(), String> {
    if target.contains(['\0', '\r', '\n']) || args.contains(['\0', '\r', '\n']) {
        return Err("无效的启动目标。".into());
    }
    let target = target.trim();
    if target.is_empty() {
        return Err("无效的启动目标。".into());
    }
    #[cfg(windows)]
    {
        native::shell_execute_open(target, args)
    }
    #[cfg(not(windows))]
    {
        let _ = (target, args);
        Err("当前平台不支持外部脱离启动。".into())
    }
}

/// Returns `true` when `target` is an existing local `.exe` file that can be created directly
/// via `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS`.
pub(crate) fn is_direct_local_exe(target: &str) -> bool {
    let path = Path::new(target);
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && path.is_file()
}

/// Quotes a single argument following Windows `CommandLineToArgvW` escaping rules.
pub(crate) fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '"')) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds a Windows command line for spawning an executable with optional raw argument string.
pub(crate) fn build_exe_cmdline(exe: &str, raw_args: &str) -> String {
    let quoted = quote_windows_arg(exe);
    let trimmed = raw_args.trim();
    if trimmed.is_empty() {
        quoted
    } else {
        format!("{quoted} {trimmed}")
    }
}

/// Builds a Windows command line for the short-lived `--detached-open` helper trampoline.
pub(crate) fn build_helper_cmdline(helper_exe: &str, target: &str, args: &str) -> String {
    let mut cmd = format!(
        "{} --detached-open {}",
        quote_windows_arg(helper_exe),
        quote_windows_arg(target)
    );
    if !args.is_empty() {
        cmd.push(' ');
        cmd.push_str(&quote_windows_arg(args));
    }
    cmd
}

#[cfg(windows)]
mod native {
    use std::{
        mem::size_of,
        os::windows::process::CommandExt,
        path::{Path, PathBuf},
        ptr,
    };
    use windows::{
        core::{w, PCWSTR, PWSTR},
        Win32::{
            Foundation::{CloseHandle, HANDLE, HWND},
            System::Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
                OpenProcess, UpdateProcThreadAttribute, CREATE_BREAKAWAY_FROM_JOB,
                CREATE_DEFAULT_ERROR_MODE, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
                EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_CREATE_PROCESS,
                PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, STARTF_USESHOWWINDOW,
                STARTUPINFOEXW,
            },
            UI::{
                Shell::ShellExecuteW,
                WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId, SW_SHOWNORMAL},
            },
        },
    };

    use super::{build_exe_cmdline, build_helper_cmdline, is_direct_local_exe};

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    fn resolve_system_exe(target: &str) -> Option<PathBuf> {
        if target.contains(['\\', '/', ':']) {
            return None;
        }
        let lower = target.to_ascii_lowercase();
        if !lower.ends_with(".exe") {
            return None;
        }
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
        let base = PathBuf::from(windir);
        [base.join("System32").join(target), base.join(target)]
            .into_iter()
            .find(|candidate| candidate.is_file())
    }

    fn open_explorer_parent() -> Option<HANDLE> {
        unsafe {
            let shell_hwnd = GetShellWindow();
            if shell_hwnd.0.is_null() {
                return None;
            }
            let mut explorer_pid = 0u32;
            GetWindowThreadProcessId(shell_hwnd, Some(&mut explorer_pid));
            if explorer_pid == 0 {
                return None;
            }
            OpenProcess(PROCESS_CREATE_PROCESS, false, explorer_pid).ok()
        }
    }

    fn spawn_parented_to_explorer(
        app_path: &Path,
        cmdline: &str,
        working_dir: Option<&Path>,
        no_window: bool,
    ) -> Result<(), String> {
        struct OwnedHandle(HANDLE);
        impl Drop for OwnedHandle {
            fn drop(&mut self) {
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
        let Some(raw_parent) = open_explorer_parent() else {
            return Err("explorer_parent_unavailable".into());
        };
        let parent_guard = OwnedHandle(raw_parent);
        let parent_handle = parent_guard.0;

        let result = unsafe {
            let mut attr_size = 0usize;
            let _ = InitializeProcThreadAttributeList(
                LPPROC_THREAD_ATTRIBUTE_LIST(ptr::null_mut()),
                1,
                0,
                &mut attr_size,
            );
            if attr_size == 0 {
                return Err("attr_list_size_zero".into());
            }
            let mut attr_buf = vec![0u64; attr_size.div_ceil(size_of::<u64>())];
            let attr_list = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr().cast());
            if InitializeProcThreadAttributeList(attr_list, 1, 0, &mut attr_size).is_err() {
                return Err("attr_list_init_failed".into());
            }

            let mut parent_copy = parent_handle;
            let update_res = UpdateProcThreadAttribute(
                attr_list,
                0,
                PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
                Some((&mut parent_copy as *mut HANDLE).cast()),
                size_of::<HANDLE>(),
                None,
                None,
            );

            let create_res = if update_res.is_ok() {
                let app_w = wide(&app_path.to_string_lossy());
                let mut cmd_w = wide(cmdline);
                let dir_w = working_dir.map(|d| wide(&d.to_string_lossy()));
                let dir_ptr = dir_w
                    .as_ref()
                    .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
                let mut si = STARTUPINFOEXW::default();
                si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                si.lpAttributeList = attr_list;
                let mut pi = PROCESS_INFORMATION::default();
                let mut flags = EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_NEW_PROCESS_GROUP
                    | CREATE_DEFAULT_ERROR_MODE;
                if no_window {
                    flags |= CREATE_NO_WINDOW;
                } else {
                    si.StartupInfo.dwFlags = STARTF_USESHOWWINDOW;
                    si.StartupInfo.wShowWindow = SW_SHOWNORMAL.0 as u16;
                }
                let created = CreateProcessW(
                    PCWSTR(app_w.as_ptr()),
                    PWSTR(cmd_w.as_mut_ptr()),
                    None,
                    None,
                    false,
                    flags,
                    None,
                    dir_ptr,
                    &si.StartupInfo,
                    &mut pi,
                );
                if created.is_ok() {
                    let _ = CloseHandle(pi.hThread);
                    let _ = CloseHandle(pi.hProcess);
                    Ok(())
                } else {
                    Err("create_process_parented_failed".into())
                }
            } else {
                Err("attr_list_update_failed".into())
            };

            DeleteProcThreadAttributeList(attr_list);
            create_res
        };

        result
    }

    fn spawn_short_lived_trampoline(target: &str, args: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let cmdline = build_helper_cmdline(&exe.to_string_lossy(), target, args);
        if spawn_parented_to_explorer(&exe, &cmdline, None, true).is_ok() {
            return Ok(());
        }
        // Fallback: spawn a short-lived self helper that calls ShellExecuteW and exits immediately.
        // Once the trampoline exits, Task Manager promotes the launched app to its own top-level group.
        let spawn_with_flags = |flags: u32| {
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("--detached-open").arg(target);
            if !args.is_empty() {
                cmd.arg(args);
            }
            cmd.creation_flags(flags).spawn()
        };
        let preferred_flags =
            (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB).0;
        let basic_flags = (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP).0;
        spawn_with_flags(preferred_flags)
            .or_else(|_| spawn_with_flags(basic_flags))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub(super) fn shell_execute_open(target: &str, args: &str) -> Result<(), String> {
        let _apartment = crate::Apartment::enter();
        let file = wide(target);
        let args_w = wide(args.trim());
        let params = if args.trim().is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(args_w.as_ptr())
        };
        let result = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(file.as_ptr()),
                params,
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        }
        .0 as isize;
        if result > 32 {
            Ok(())
        } else {
            Err(format!("Windows 无法打开目标（ShellExecuteW {result}）。"))
        }
    }

    pub(super) fn open_detached(target: &str, args: &str) -> Result<(), String> {
        // 1. Direct local .exe or well-known system .exe (e.g. WeChat.exe, QQ.exe, taskmgr.exe)
        //    -> spawn directly parented to explorer.exe with zero intermediate process.
        let direct_exe = if is_direct_local_exe(target) {
            Some(PathBuf::from(target))
        } else {
            resolve_system_exe(target)
        };
        if let Some(exe_path) = direct_exe {
            let cmdline = build_exe_cmdline(&exe_path.to_string_lossy(), args);
            let work_dir = exe_path.parent().filter(|p| p.is_dir());
            if spawn_parented_to_explorer(&exe_path, &cmdline, work_dir, false).is_ok() {
                return Ok(());
            }
        }

        // 2. Shortcuts (.lnk), URLs (https://), URI schemes (ms-phone:/mailto:/shell:),
        //    documents, folders, or fallback -> run ShellExecuteW inside an explorer-parented
        //    immediate-exit trampoline so the target is never attached to XzIsland Native.
        if spawn_short_lived_trampoline(target, args).is_ok() {
            return Ok(());
        }

        // 3. Last-resort fallback so opening never silently fails.
        shell_execute_open(target, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_windows_arguments_safely() {
        assert_eq!(quote_windows_arg("notepad.exe"), "notepad.exe");
        assert_eq!(
            quote_windows_arg(r"C:\Program Files\Tencent\WeChat\WeChat.exe"),
            r#""C:\Program Files\Tencent\WeChat\WeChat.exe""#
        );
        assert_eq!(
            quote_windows_arg(r#"/select,"C:\My Dir\file.txt""#),
            r#""/select,\"C:\My Dir\file.txt\"""#
        );
        assert_eq!(
            quote_windows_arg(r#"C:\dir with space\"#),
            r#""C:\dir with space\\""#
        );
    }

    #[test]
    fn builds_detached_helper_cmdline_with_and_without_args() {
        assert_eq!(
            build_helper_cmdline(r"D:\App\xz-island.exe", "https://example.com/a?x=1", ""),
            r"D:\App\xz-island.exe --detached-open https://example.com/a?x=1"
        );
        assert_eq!(
            build_helper_cmdline(
                r"D:\My Tools\xz-island.exe",
                "explorer.exe",
                r#"/select,"C:\Users\Test\a b.txt""#
            ),
            r#""D:\My Tools\xz-island.exe" --detached-open explorer.exe "/select,\"C:\Users\Test\a b.txt\"""#
        );
    }

    #[test]
    fn rejects_empty_or_control_char_targets() {
        assert!(open_detached("   ", "").is_err());
        assert!(open_detached("notepad.exe\n", "").is_err());
        assert!(open_detached("notepad.exe", "a\0b").is_err());
        assert!(!is_direct_local_exe("https://example.com"));
        assert!(!is_direct_local_exe("ms-phone:"));
    }
}
