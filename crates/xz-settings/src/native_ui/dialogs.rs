#[cfg(windows)]
pub use win32::{
    pick_folder_dialog, pick_open_toml_dialog, pick_save_toml_dialog, prompt_text_dialog,
};

#[cfg(not(windows))]
pub fn pick_folder_dialog(_owner: *mut std::ffi::c_void, _title: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn pick_save_toml_dialog(
    _owner: *mut std::ffi::c_void,
    _title: &str,
    _default_name: &str,
) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn pick_open_toml_dialog(_owner: *mut std::ffi::c_void, _title: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn prompt_text_dialog(
    _owner: *mut std::ffi::c_void,
    _title: &str,
    _hint: &str,
    _initial: &str,
    _masked: bool,
    _dark_mode: bool,
) -> Option<String> {
    None
}

#[cfg(windows)]
mod win32 {
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{HWND, RPC_E_CHANGED_MODE},
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{
                FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
                FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
                FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
            },
        },
    };

    struct ComApartment(bool);

    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: This thread successfully acquired a COM initialization reference.
                unsafe { CoUninitialize() };
            }
        }
    }

    pub fn pick_folder_dialog(owner: HWND, title: &str) -> Option<String> {
        // SAFETY: The COM guard outlives the interfaces and the shell path is freed after conversion.
        unsafe {
            let status = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if status.is_err() && status != RPC_E_CHANGED_MODE {
                return None;
            }
            let _apartment = ComApartment(status.is_ok());
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog
                .SetOptions(
                    dialog.GetOptions().ok()?
                        | FOS_PICKFOLDERS
                        | FOS_FORCEFILESYSTEM
                        | FOS_PATHMUSTEXIST,
                )
                .ok()?;
            let title = wide_text(title)?;
            dialog.SetTitle(PCWSTR(title.as_ptr())).ok()?;
            dialog.Show(owner).ok()?;

            let path = dialog
                .GetResult()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            if path.is_null() {
                return None;
            }
            let result = path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast()));
            result
        }
    }

    pub fn pick_save_toml_dialog(owner: HWND, title: &str, default_name: &str) -> Option<String> {
        // SAFETY: The COM guard outlives the dialog interface and the returned shell path is freed.
        unsafe {
            let status = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if status.is_err() && status != RPC_E_CHANGED_MODE {
                return None;
            }
            let _apartment = ComApartment(status.is_ok());
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog
                .SetOptions(
                    dialog.GetOptions().ok()?
                        | FOS_FORCEFILESYSTEM
                        | FOS_OVERWRITEPROMPT
                        | FOS_PATHMUSTEXIST,
                )
                .ok()?;
            let title = wide_text(title)?;
            dialog.SetTitle(PCWSTR(title.as_ptr())).ok()?;
            let def_name = wide_text(default_name)?;
            let _ = dialog.SetFileName(PCWSTR(def_name.as_ptr()));
            let _ = dialog.SetDefaultExtension(w!("toml"));
            dialog.Show(owner).ok()?;

            let path = dialog
                .GetResult()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            if path.is_null() {
                return None;
            }
            let result = path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast()));
            result
        }
    }

    pub fn pick_open_toml_dialog(owner: HWND, title: &str) -> Option<String> {
        // SAFETY: The COM guard outlives the dialog interface and the returned shell path is freed.
        unsafe {
            let status = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if status.is_err() && status != RPC_E_CHANGED_MODE {
                return None;
            }
            let _apartment = ComApartment(status.is_ok());
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog
                .SetOptions(
                    dialog.GetOptions().ok()?
                        | FOS_FORCEFILESYSTEM
                        | FOS_FILEMUSTEXIST
                        | FOS_PATHMUSTEXIST,
                )
                .ok()?;
            let title = wide_text(title)?;
            dialog.SetTitle(PCWSTR(title.as_ptr())).ok()?;
            let _ = dialog.SetDefaultExtension(w!("toml"));
            dialog.Show(owner).ok()?;

            let path = dialog
                .GetResult()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?;
            if path.is_null() {
                return None;
            }
            let result = path.to_string().ok();
            CoTaskMemFree(Some(path.0.cast()));
            result
        }
    }

    fn wide_text(text: &str) -> Option<Vec<u16>> {
        let mut wide = Vec::new();
        wide.try_reserve_exact(text.len().checked_add(1)?).ok()?;
        wide.extend(text.encode_utf16());
        wide.push(0);
        Some(wide)
    }

    pub fn prompt_text_dialog(
        owner: HWND,
        title: &str,
        hint: &str,
        initial: &str,
        masked: bool,
        dark_mode: bool,
    ) -> Option<String> {
        xz_render::show_liuli_text_dialog(
            owner,
            xz_render::TextDialogSpec {
                title,
                hint,
                initial,
                placeholder: hint,
                confirm_label: "确定",
                cancel_label: "取消",
                multiline: false,
                masked,
                dark_mode,
                accent_rgb: if dark_mode { 0x0A84FF } else { 0x0071EC },
            },
        )
    }
}
