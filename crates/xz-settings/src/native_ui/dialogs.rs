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
    use std::{cell::Cell, mem::size_of, ptr::from_ref};

    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{BOOL, HANDLE, HWND, LPARAM, RECT, RPC_E_CHANGED_MODE, WPARAM},
            Graphics::{
                Dwm::{
                    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
                    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
                },
                Gdi::{
                    CreateFontW, DeleteObject, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
                    DEFAULT_CHARSET, DEFAULT_PITCH, FW_NORMAL, HFONT, OUT_DEFAULT_PRECIS,
                },
            },
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
            },
            UI::{
                HiDpi::GetDpiForWindow,
                Input::KeyboardAndMouse::IsWindowEnabled,
                Shell::{
                    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
                    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
                    FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
                },
                WindowsAndMessaging::{
                    CreateWindowExW, DialogBoxIndirectParamW, EndDialog, GetDlgItem, GetPropW,
                    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, RemovePropW, SendMessageW,
                    SetForegroundWindow, SetPropW, SetWindowPos, SetWindowTextW, BS_DEFPUSHBUTTON,
                    DLGTEMPLATE, DM_SETDEFID, DS_CENTER, DS_MODALFRAME, DS_NOIDLEMSG,
                    ES_AUTOHSCROLL, ES_PASSWORD, HMENU, IDCANCEL, IDOK, SWP_NOACTIVATE,
                    SWP_NOZORDER, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
                    WM_INITDIALOG, WM_NCDESTROY, WM_NEXTDLGCTL, WM_SETFONT, WS_CAPTION, WS_CHILD,
                    WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
                    WS_VISIBLE,
                },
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

    const EDIT_ID: i32 = 100;
    const STATE_PROPERTY: PCWSTR = w!("XzIsland.TextPrompt");
    const SS_NOPREFIX: WINDOW_STYLE = WINDOW_STYLE(0x80);

    fn wide_text(text: &str) -> Option<Vec<u16>> {
        let mut wide = Vec::new();
        wide.try_reserve_exact(text.len().checked_add(1)?).ok()?;
        wide.extend(text.encode_utf16());
        wide.push(0);
        Some(wide)
    }

    #[repr(C, align(4))]
    struct PromptTemplate {
        header: DLGTEMPLATE,
        // Empty menu, standard dialog class, and empty initial caption.
        fields: [u16; 3],
    }

    struct Prompt<'a> {
        owner: HWND,
        title: &'a str,
        hint: &'a str,
        initial: &'a str,
        masked: bool,
        dark_mode: bool,
        font: Cell<HFONT>,
        result: Cell<Option<String>>,
    }

    pub fn prompt_text_dialog(
        owner: HWND,
        title: &str,
        hint: &str,
        initial: &str,
        masked: bool,
        dark_mode: bool,
    ) -> Option<String> {
        let template = PromptTemplate {
            header: DLGTEMPLATE {
                style: (WS_POPUP | WS_CAPTION | WS_SYSMENU).0
                    | (DS_MODALFRAME | DS_CENTER | DS_NOIDLEMSG) as u32,
                dwExtendedStyle: WS_EX_DLGMODALFRAME.0,
                cdit: 0,
                x: 0,
                y: 0,
                cx: 220,
                cy: 90,
            },
            fields: [0; 3],
        };
        let state = Prompt {
            owner,
            title,
            hint,
            initial,
            masked,
            dark_mode,
            font: Cell::new(HFONT::default()),
            result: Cell::new(None),
        };

        // SAFETY: The aligned template and callback state both outlive the synchronous modal loop.
        let result = unsafe {
            // The dialog manager handles keyboard navigation and temporarily disables the owner.
            let result = DialogBoxIndirectParamW(
                None,
                from_ref(&template).cast(),
                owner,
                Some(prompt_proc),
                LPARAM(from_ref(&state) as isize),
            );
            if result > 0 && IsWindowEnabled(owner).as_bool() {
                let _ = SetForegroundWindow(owner);
            }
            result
        };

        if result == IDOK.0 as isize {
            state.result.into_inner()
        } else {
            None
        }
    }

    unsafe extern "system" fn prompt_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> isize {
        // SAFETY: Only this dialog sets STATE_PROPERTY, using the state passed by its caller.
        unsafe {
            match message {
                WM_INITDIALOG => {
                    let initialized = (lparam.0 as *const Prompt<'_>).as_ref().and_then(|state| {
                        SetPropW(
                            hwnd,
                            STATE_PROPERTY,
                            HANDLE(from_ref(state).cast_mut().cast()),
                        )
                        .ok()?;
                        init_prompt(hwnd, state)
                    });
                    if initialized.is_none() {
                        let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
                    }
                    // init_prompt sets focus to the edit control explicitly.
                    0
                }
                WM_COMMAND if wparam.0 as u16 == IDOK.0 as u16 => {
                    let property = GetPropW(hwnd, STATE_PROPERTY);
                    if let Some(state) = property.0.cast::<Prompt<'_>>().as_ref() {
                        state.result.set(read_prompt(hwnd));
                    }
                    let _ = EndDialog(hwnd, IDOK.0 as isize);
                    1
                }
                WM_CLOSE | WM_COMMAND
                    if message == WM_CLOSE || wparam.0 as u16 == IDCANCEL.0 as u16 =>
                {
                    let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
                    1
                }
                WM_NCDESTROY => {
                    if let Ok(property) = RemovePropW(hwnd, STATE_PROPERTY) {
                        if let Some(state) = property.0.cast::<Prompt<'_>>().as_ref() {
                            let font = state.font.take();
                            if !font.is_invalid() {
                                let _ = DeleteObject(font);
                            }
                        }
                    }
                    0
                }
                _ => 0,
            }
        }
    }

    unsafe fn init_prompt(hwnd: HWND, state: &Prompt<'_>) -> Option<()> {
        // SAFETY: hwnd is the live dialog from WM_INITDIALOG and the state belongs to its caller.
        unsafe {
            let dpi = GetDpiForWindow(state.owner);
            let dpi = if dpi == 0 {
                GetDpiForWindow(hwnd).max(96)
            } else {
                dpi
            };
            let px = |dp: i32| (dp * dpi as i32 + 48) / 96;
            let mut bounds = RECT::default();
            if GetWindowRect(state.owner, &mut bounds).is_err() {
                GetWindowRect(hwnd, &mut bounds).ok()?;
            }
            let (width, height) = (px(440), px(176));
            SetWindowPos(
                hwnd,
                None,
                bounds.left + (bounds.right - bounds.left - width) / 2,
                bounds.top + (bounds.bottom - bounds.top - height) / 2,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
            .ok()?;
            let title = wide_text(state.title)?;
            SetWindowTextW(hwnd, PCWSTR(title.as_ptr())).ok()?;

            let corners = DWMWCP_ROUND;
            let dark = BOOL::from(state.dark_mode);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                from_ref(&corners).cast(),
                size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                from_ref(&dark).cast(),
                size_of::<BOOL>() as u32,
            );

            let font = CreateFontW(
                -px(16),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0.into(),
                OUT_DEFAULT_PRECIS.0.into(),
                CLIP_DEFAULT_PRECIS.0.into(),
                CLEARTYPE_QUALITY.0.into(),
                DEFAULT_PITCH.0.into(),
                w!("Microsoft YaHei UI"),
            );
            state.font.set(font);

            let create_control = |class, text, style, ex_style, id, [x, y, w, h]: [i32; 4]| {
                let control = CreateWindowExW(
                    ex_style,
                    class,
                    text,
                    WS_CHILD | WS_VISIBLE | style,
                    px(x),
                    px(y),
                    px(w),
                    px(h),
                    hwnd,
                    HMENU(id as isize as *mut _),
                    None,
                    None,
                )
                .ok()?;
                if !font.is_invalid() {
                    SendMessageW(control, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                }
                Some(control)
            };

            let hint = wide_text(state.hint)?;
            let initial = wide_text(state.initial)?;
            create_control(
                w!("STATIC"),
                PCWSTR(hint.as_ptr()),
                SS_NOPREFIX,
                WINDOW_EX_STYLE::default(),
                0,
                [20, 16, 388, 22],
            )?;
            let edit_style = ES_AUTOHSCROLL | if state.masked { ES_PASSWORD } else { 0 };
            let edit = create_control(
                w!("EDIT"),
                PCWSTR(initial.as_ptr()),
                WS_TABSTOP | WINDOW_STYLE(edit_style as u32),
                WS_EX_CLIENTEDGE,
                EDIT_ID,
                [20, 44, 388, 28],
            )?;
            create_control(
                w!("BUTTON"),
                w!("确定"),
                WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                WINDOW_EX_STYLE::default(),
                IDOK.0,
                [228, 92, 84, 32],
            )?;
            create_control(
                w!("BUTTON"),
                w!("取消"),
                WS_TABSTOP,
                WINDOW_EX_STYLE::default(),
                IDCANCEL.0,
                [324, 92, 84, 32],
            )?;
            SendMessageW(hwnd, DM_SETDEFID, WPARAM(IDOK.0 as usize), LPARAM(0));
            SendMessageW(hwnd, WM_NEXTDLGCTL, WPARAM(edit.0 as usize), LPARAM(1));
            Some(())
        }
    }

    unsafe fn read_prompt(hwnd: HWND) -> Option<String> {
        // SAFETY: The edit control belongs to this dialog and the call writes only into the slice.
        unsafe {
            let edit = GetDlgItem(hwnd, EDIT_ID).ok()?;
            let capacity = usize::try_from(GetWindowTextLengthW(edit)).ok()? + 1;
            let mut text = Vec::new();
            text.try_reserve_exact(capacity).ok()?;
            text.resize(capacity, 0);
            let length = usize::try_from(GetWindowTextW(edit, &mut text)).ok()?;
            String::from_utf16(text.get(..length)?).ok()
        }
    }
}
