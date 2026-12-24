#[cfg(not(windows))]
pub fn run_settings_window() -> Result<(), String> {
    Err("Settings window is only supported on Windows".into())
}

#[cfg(not(windows))]
pub fn run_settings_window_tab(_initial_tab: Option<&str>) -> Result<(), String> {
    Err("Settings window is only supported on Windows".into())
}

#[cfg(not(windows))]
pub fn focus_settings_window_tab(_tab: Option<&str>) -> bool {
    false
}

#[cfg(windows)]
pub use native::{focus_settings_window_tab, run_settings_window, run_settings_window_tab};

#[cfg(windows)]
mod native {
    use std::{
        cell::{Cell, RefCell},
        collections::{hash_map::DefaultHasher, HashMap, VecDeque},
        hash::{Hash, Hasher},
        mem::size_of,
        sync::mpsc,
        time::{Duration, Instant},
    };

    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
            Graphics::{
                Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE},
                Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
            },
            Media::{timeBeginPeriod, timeEndPeriod},
            System::{
                DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
                LibraryLoader::GetModuleHandleW,
                Memory::{GlobalLock, GlobalUnlock},
                Ole::CF_UNICODETEXT,
            },
            UI::{
                Controls::WM_MOUSELEAVE,
                HiDpi::{
                    GetDpiForWindow, SetThreadDpiAwarenessContext,
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                },
                Input::KeyboardAndMouse::{
                    GetCapture, GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent,
                    TME_LEAVE, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
                    VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_UP,
                },
                WindowsAndMessaging::*,
            },
        },
    };
    use xz_bridges::{
        clipboard::write_clipboard_text,
        dnd::{current_dnd_status, DndStatus},
        environment::{
            broadcast_reload_config, close_window_by_suffix, ensure_lan_sms_firewall_rule,
            enumerate_gpu_adapters, get_autostart, is_app_registered, list_open_widget_window_ids,
            register_windows_app, set_autostart, trim_working_set, unregister_windows_app,
            windows_prefers_light_theme, GpuAdapterInfo,
        },
        imap_mail::test_imap_connection,
        lan_sms::{build_lan_sms_pairing_payload, send_local_test_sms},
        relay_sms::test_relay_connection,
        secrets::{
            detect_local_lan_ipv4, detect_local_lan_ipv4_candidates, detect_tailscale_ipv4,
            has_gemini_api_key, load_imap_password, load_or_create_lan_sms_token,
            rotate_lan_sms_token, save_imap_password,
        },
        updater::{check_github_release, ReleaseInfo},
        wallpaper::sample_current_wallpaper,
        weather::{load_cached_weather, WeatherSnapshot},
    };
    use xz_core::{
        ai_dir, app_data_dir, app_root_dir, browser_companion_dir, cc_pair_window_remaining_secs,
        config_path, export_profile_bundle, import_profile_bundle, load_config, load_notes,
        load_shared_browser_cc, load_widget_config, load_widget_configs, plugins_dir,
        qr::{encode_qr, QrMatrix},
        save_config, save_notes, save_widget_config, unix_time_ms, update_config,
        validate_public_https_url, AppConfig, BrowserCcSnapshot, ClockTimezone, CoreThemeFamily,
        FontPreset, FpsMode, GpuPreference, GuardSensitivityPreset, IslandSizePreset,
        LiquidGlassEngine, MaterialClarityPreset, MediaVisualEffect, MonitorStrategy,
        PluginCardSnapshot, QuickNote, SettingsUiTheme, SpringChannel, WallpaperPalette,
        WidgetInstanceConfig, WidgetTheme, COLLAPSE_DELAY_MS_RANGE, EXPANDED_HEIGHT_RANGE,
        FLUID_GLOW_SCALE_RANGE, GITHUB_REPO, GLASS_REFRACTION_RANGE, HOVER_HEIGHT_RANGE,
        LIQUID_GLASS_OPACITY_RANGE, MANUAL_FPS_PRESETS, MAX_TRIGGER_SPEED_RANGE,
        MEDIA_BEAT_INTENSITY_RANGE, NOTES_LIMIT, TIMEZONE_PRESETS,
    };
    use xz_plugins::{
        fetch_marketplace_index, import_local_plugin_dir, install_marketplace_plugin,
        load_external_plugins, uninstall_plugin_by_id, MarketplaceIndex,
    };
    use xz_render::{
        dcomp::{is_device_lost_error, AdaptiveTextContext, Font, Graphics},
        exclude_from_capture,
        geometry::Rect,
        liquid_shader::LiquidGlassParams,
    };

    use crate::native_ui::{
        dialogs::{
            pick_folder_dialog, pick_open_toml_dialog, pick_save_toml_dialog, prompt_text_dialog,
        },
        pages::{
            draw_active_page, timezone_options_for_dropdown, MarketplaceFetchState, PageCtx,
            UpdateCheckState, IMAP_PRESETS,
        },
        theme::{NativeTheme, Rgba},
        widget_gallery::widget_display_title,
        widgets::{
            draw_caption_buttons, draw_dropdown_popup, draw_nav_icon, dropdown_max_scroll,
            dropdown_viewport_height, Action, DropdownId, DropdownOption, HitBox, InlineEditField,
            InlineEditorState, OpenDropdownState, SettingsTab, SliderId,
        },
    };

    const SETTINGS_TITLE: &str = "XzIsland 设置中心";
    const SETTINGS_ICO_BYTES: &[u8] = include_bytes!("../../../assets/icons/settings.ico");
    const BUNDLED_MARKETPLACE_JSON: &str = include_str!("../../../marketplace/registry.json");
    const SIDEBAR_W: f32 = 208.0;
    const HEADER_H: f32 = 74.0;
    const CONTENT_MAX_W: f32 = 700.0;
    const TIMER_LIVE_SIZEMOVE: usize = 9001;
    const WM_IME_STARTCOMPOSITION_MSG: u32 = 0x010D;

    #[repr(C)]
    struct CompositionForm {
        dw_style: u32,
        pt_current_pos: POINT,
        rc_area: RECT,
    }

    #[link(name = "imm32")]
    extern "system" {
        fn ImmGetContext(hwnd: HWND) -> isize;
        fn ImmSetCompositionWindow(himc: isize, lp_comp_form: *const CompositionForm) -> i32;
        fn ImmReleaseContext(hwnd: HWND, himc: isize) -> i32;
    }

    fn anchor_ime_candidate_window(hwnd: HWND, x_px: i32, y_px: i32) {
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc != 0 {
                let form = CompositionForm {
                    dw_style: 0x0002, // CFS_POINT
                    pt_current_pos: POINT { x: x_px, y: y_px },
                    rc_area: RECT::default(),
                };
                let _ = ImmSetCompositionWindow(himc, &form);
                let _ = ImmReleaseContext(hwnd, himc);
            }
        }
    }

    /// Apple HIG 右侧可读内容列布局：居中且限制最大宽度（<= 700dp），窄窗自动收窄不溢出。
    pub(super) fn compute_right_content_layout(win_w: f32) -> (f32, f32) {
        let right_w = (win_w - SIDEBAR_W).max(320.0);
        let min_margin = if right_w < 600.0 { 24.0 } else { 32.0 };
        let content_w = (right_w - min_margin * 2.0).clamp(260.0, CONTENT_MAX_W);
        let content_x = SIDEBAR_W + ((right_w - content_w) * 0.5).max(min_margin);
        (content_x, content_w)
    }

    /// 左侧栏实时桌面玻璃应依据设置窗自身的 `settings_ui_theme` 判定，绝不误读灵动岛 `theme_mode`。
    pub(super) fn settings_sidebar_uses_live_backdrop(
        can_capture: bool,
        ui_theme: SettingsUiTheme,
    ) -> bool {
        can_capture && ui_theme.core_family() != CoreThemeFamily::PureBlack
    }

    /// 仅恢复「外观与材质」推荐默认值，保留时钟/天气/微模块/歌词偏移等用户非外观配置，并维持主题同步不变量。
    pub(super) fn reset_appearance_personalization(p: &mut xz_core::PersonalizationConfig) {
        let def = xz_core::PersonalizationConfig::default();
        p.liuli_blur_strength = def.liuli_blur_strength;
        p.liuli_glass_opacity = def.liuli_glass_opacity;
        p.liuli_saturation = def.liuli_saturation;
        p.liuli_rim_glow = def.liuli_rim_glow;
        p.liuli_dynamic_color = def.liuli_dynamic_color;
        p.liquid_glass_engine = def.liquid_glass_engine;
        p.ultra_clear_lens_glass = def.ultra_clear_lens_glass;
        p.liquid_glass_opacity = def.liquid_glass_opacity;
        p.liquid_glass_clarity = def.liquid_glass_clarity;
        p.glass_opacity = def.glass_opacity;
        p.glass_refraction = def.glass_refraction;
        p.glass_specular_glint = def.glass_specular_glint;
        p.blur_downscale = def.blur_downscale;
        p.font_preset = def.font_preset;
        p.font_scale = def.font_scale;
        p.bold_text = def.bold_text;
        p.settings_glass_opacity = def.settings_glass_opacity;
        if p.sync_theme_with_island {
            let fam = p.settings_ui_theme.core_family();
            let tone = p.settings_liquid_tone;
            p.apply_island_theme(fam, tone);
        }
    }

    use xz_core::BUILTIN_WIDGET_IDS;

    fn reload_config_window_message() -> u32 {
        static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("XzIsland.ReloadConfig")) })
    }

    fn select_tab_window_message() -> u32 {
        static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("XzIsland.SettingsSelectTab")) })
    }

    fn parse_tab_arg(arg: Option<&str>) -> Option<SettingsTab> {
        let s = arg?.trim().to_ascii_lowercase();
        match s.as_str() {
            "appearance" | "material" | "theme" => Some(SettingsTab::Appearance),
            "island" | "notch" => Some(SettingsTab::Island),
            "widgets" | "widget" | "desktop" => Some(SettingsTab::Widgets),
            "notifications" | "notify" => Some(SettingsTab::Notifications),
            "plugins" | "plugin" => Some(SettingsTab::Plugins),
            "system" | "about" => Some(SettingsTab::System),
            _ => None,
        }
    }

    pub fn focus_settings_window_tab(tab: Option<&str>) -> bool {
        let hwnd = unsafe { FindWindowW(w!("XzIslandNativeSettingsClass"), None) }.ok();
        let Some(hwnd) = hwnd else {
            return false;
        };
        if hwnd.0.is_null() {
            return false;
        }
        if let Some(target_tab) = parse_tab_arg(tab) {
            let msg = select_tab_window_message();
            if msg != 0 {
                let idx = SettingsTab::ALL
                    .iter()
                    .position(|&t| t == target_tab)
                    .unwrap_or(0);
                unsafe {
                    let _ = PostMessageW(hwnd, msg, WPARAM(idx), LPARAM(0));
                }
            }
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    }

    enum WinEvent {
        Move(f32, f32),
        Leave,
        Down(f32, f32),
        DoubleClick(f32, f32),
        Up(f32, f32),
        CancelDrag,
        Wheel(i16, f32, f32),
        Resize(u32, u32, u32),
        DpiChanged(u32, u32, u32),
        Moved,
        KeyDown(u16),
        Char(char),
        SettingChange,
        ExternalConfigReload,
        WidgetsChanged,
        SelectTabIndex(usize),
        Close,
    }

    thread_local! {
        static EVENTS: RefCell<VecDeque<WinEvent>> = const { RefCell::new(VecDeque::new()) };
        static WIN_METRICS: RefCell<(f32, f32, f32)> = const { RefCell::new((1000.0, 680.0, 1.0)) };
        static TRACKING_LEAVE: RefCell<bool> = const { RefCell::new(false) };
        static LIVE_SIZEMOVE_IN_FLIGHT: Cell<bool> = const { Cell::new(false) };
        static POINTER_PRESSED: Cell<bool> = const { Cell::new(false) };
        static IN_DPI_RESIZE: Cell<bool> = const { Cell::new(false) };
        static DRAG_GRAB_ANCHOR: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
        static INLINE_IME_ANCHOR: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
        static LIVE_SIZEMOVE_CB: RefCell<Option<*mut dyn FnMut()>> = const { RefCell::new(None) };
    }

    fn read_clipboard_text_win() -> Option<String> {
        unsafe {
            if OpenClipboard(None).is_err() {
                return None;
            }
            let result = (|| {
                let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
                let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(handle.0)) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
                Some(text)
            })();
            let _ = CloseClipboard();
            result
        }
    }

    struct TimerPeriodGuard {
        active: bool,
    }

    impl TimerPeriodGuard {
        fn new() -> Self {
            Self { active: false }
        }

        fn set_high_res(&mut self, enable: bool) {
            if enable && !self.active {
                if unsafe { timeBeginPeriod(1) } == 0 {
                    self.active = true;
                }
            } else if !enable && self.active {
                unsafe {
                    let _ = timeEndPeriod(1);
                }
                self.active = false;
            }
        }
    }

    impl Drop for TimerPeriodGuard {
        fn drop(&mut self) {
            self.set_high_res(false);
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let scale = WIN_METRICS.with(|m| m.borrow().2).max(0.5);
        let to_dp = |lp: LPARAM| -> (f32, f32) {
            let x = (lp.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            (x, y)
        };
        let push = |ev: WinEvent| EVENTS.with(|q| q.borrow_mut().push_back(ev));

        match msg {
            WM_NCCALCSIZE => {
                if wp.0 != 0 {
                    // 保留最大化时不超过工作区边界
                    if IsZoomed(hwnd).as_bool() {
                        let params = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                        let mut mi = windows::Win32::Graphics::Gdi::MONITORINFO {
                            cbSize: size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                        if windows::Win32::Graphics::Gdi::GetMonitorInfoW(mon, &mut mi).as_bool() {
                            params.rgrc[0] = mi.rcWork;
                        }
                    }
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_NCHITTEST => {
                let mut rc = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rc);
                let sx = (lp.0 & 0xFFFF) as i16 as i32;
                let sy = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
                let lx = (sx - rc.left) as f32 / scale;
                let ly = (sy - rc.top) as f32 / scale;
                let (w, h, _) = WIN_METRICS.with(|m| *m.borrow());

                if !IsZoomed(hwnd).as_bool() {
                    let b = 6.0;
                    let left = lx < b;
                    let right = lx > w - b;
                    let top = ly < b;
                    let bottom = ly > h - b;
                    if top && left {
                        return LRESULT(HTTOPLEFT as isize);
                    }
                    if top && right {
                        return LRESULT(HTTOPRIGHT as isize);
                    }
                    if bottom && left {
                        return LRESULT(HTBOTTOMLEFT as isize);
                    }
                    if bottom && right {
                        return LRESULT(HTBOTTOMRIGHT as isize);
                    }
                    if left {
                        return LRESULT(HTLEFT as isize);
                    }
                    if right {
                        return LRESULT(HTRIGHT as isize);
                    }
                    if top {
                        return LRESULT(HTTOP as isize);
                    }
                    if bottom {
                        return LRESULT(HTBOTTOM as isize);
                    }
                }
                // 顶部标题拖拽区交由非阻塞自绘拖动处理（避免进入系统 HTCAPTION 模态循环冻结左栏实时背景）
                LRESULT(HTCLIENT as isize)
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lp.0 as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = (780.0 * scale).round() as i32;
                mmi.ptMinTrackSize.y = (540.0 * scale).round() as i32;
                LRESULT(0)
            }
            WM_SIZE => {
                let w_px = (lp.0 & 0xFFFF) as u32;
                let h_px = ((lp.0 >> 16) & 0xFFFF) as u32;
                if w_px > 0 && h_px > 0 {
                    if IN_DPI_RESIZE.get() {
                        let sc = WIN_METRICS.with(|m| m.borrow().2).max(0.5);
                        let dpi = (sc * 96.0).round().max(96.0) as u32;
                        push(WinEvent::Resize(w_px, h_px, dpi));
                    } else {
                        let dpi = GetDpiForWindow(hwnd).max(96);
                        let sc = dpi as f32 / 96.0;
                        WIN_METRICS
                            .with(|m| *m.borrow_mut() = (w_px as f32 / sc, h_px as f32 / sc, sc));
                        push(WinEvent::Resize(w_px, h_px, dpi));
                    }
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let new_dpi = ((wp.0 & 0xFFFF) as u32).max(96);
                let new_scale = new_dpi as f32 / 96.0;
                let suggested = *(lp.0 as *const RECT);
                let is_zoomed = IsZoomed(hwnd).as_bool();
                let (cur_logical_w, cur_logical_h, _) = WIN_METRICS.with(|m| *m.borrow());
                let drag_anchor = DRAG_GRAB_ANCHOR.get().and_then(|(rx, gy)| {
                    let mut cur = POINT::default();
                    GetCursorPos(&mut cur).ok().map(|()| (cur, rx, gy))
                });
                let (target_rect, next_lw, next_lh) = compute_dpi_change_rect(
                    (cur_logical_w, cur_logical_h),
                    new_dpi,
                    suggested,
                    is_zoomed,
                    drag_anchor,
                );
                // Update WIN_METRICS BEFORE SetWindowPos so WM_GETMINMAXINFO inside SetWindowPos
                // computes ptMinTrackSize using the TARGET monitor's DPI rather than the old DPI
                // (prevents high-DPI -> low-DPI drags from inflating the window permanently).
                WIN_METRICS.with(|m| *m.borrow_mut() = (next_lw, next_lh, new_scale));
                struct DpiResizeGuard;
                impl Drop for DpiResizeGuard {
                    fn drop(&mut self) {
                        IN_DPI_RESIZE.set(false);
                    }
                }
                IN_DPI_RESIZE.set(true);
                let _dpi_guard = DpiResizeGuard;
                let target_w = (target_rect.right - target_rect.left).max(1);
                let target_h = (target_rect.bottom - target_rect.top).max(1);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    target_rect.left,
                    target_rect.top,
                    target_w,
                    target_h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let mut client = RECT::default();
                let (w_px, h_px) = if GetClientRect(hwnd, &mut client).is_ok()
                    && client.right > client.left
                    && client.bottom > client.top
                {
                    (
                        (client.right - client.left) as u32,
                        (client.bottom - client.top) as u32,
                    )
                } else {
                    (target_w as u32, target_h as u32)
                };
                push(WinEvent::DpiChanged(w_px, h_px, new_dpi));
                LRESULT(0)
            }
            WM_MOVE => {
                push(WinEvent::Moved);
                LRESULT(0)
            }
            WM_ENTERSIZEMOVE => {
                let _ = SetTimer(hwnd, TIMER_LIVE_SIZEMOVE, 8, None);
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                let _ = KillTimer(hwnd, TIMER_LIVE_SIZEMOVE);
                LRESULT(0)
            }
            WM_TIMER => {
                if wp.0 == TIMER_LIVE_SIZEMOVE && !LIVE_SIZEMOVE_IN_FLIGHT.replace(true) {
                    struct RestoreCallback(Option<*mut dyn FnMut()>);
                    impl Drop for RestoreCallback {
                        fn drop(&mut self) {
                            LIVE_SIZEMOVE_CB.with(|slot| *slot.borrow_mut() = self.0);
                            LIVE_SIZEMOVE_IN_FLIGHT.set(false);
                        }
                    }
                    // Release the RefCell borrow before calling into re-entrant Win32 code.
                    let guard = RestoreCallback(LIVE_SIZEMOVE_CB.with(RefCell::take));
                    if let Some(cb) = guard.0 {
                        (*cb)();
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                TRACKING_LEAVE.with(|t| {
                    if !*t.borrow() {
                        let mut tme =
                            windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                                cbSize: size_of::<
                                    windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT,
                                >() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                        let _ = TrackMouseEvent(&mut tme);
                        *t.borrow_mut() = true;
                    }
                });
                let (x, y) = to_dp(lp);
                push(WinEvent::Move(x, y));
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                TRACKING_LEAVE.with(|t| *t.borrow_mut() = false);
                push(WinEvent::Leave);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let _ = SetCapture(hwnd);
                POINTER_PRESSED.set(true);
                let (x, y) = to_dp(lp);
                push(WinEvent::Down(x, y));
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = to_dp(lp);
                push(WinEvent::DoubleClick(x, y));
                LRESULT(0)
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if POINTER_PRESSED.replace(false) {
                    push(WinEvent::CancelDrag);
                }
                if msg == WM_CANCELMODE && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_LBUTTONUP => {
                // ReleaseCapture synchronously sends WM_CAPTURECHANGED.
                if !POINTER_PRESSED.replace(false) {
                    return LRESULT(0);
                }
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let (x, y) = to_dp(lp);
                push(WinEvent::Up(x, y));
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let mut pt = POINT {
                    x: (lp.0 & 0xFFFF) as i16 as i32,
                    y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16;
                push(WinEvent::Wheel(
                    delta,
                    pt.x as f32 / scale,
                    pt.y as f32 / scale,
                ));
                LRESULT(0)
            }
            WM_KEYDOWN => {
                push(WinEvent::KeyDown(wp.0 as u16));
                LRESULT(0)
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32(wp.0 as u32) {
                    if !ch.is_control() {
                        push(WinEvent::Char(ch));
                    }
                }
                LRESULT(0)
            }
            WM_IME_STARTCOMPOSITION_MSG => {
                let (ax, ay) = INLINE_IME_ANCHOR.get();
                if ax > 0 && ay > 0 {
                    anchor_ime_candidate_window(hwnd, ax, ay);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_SETTINGCHANGE => {
                push(WinEvent::SettingChange);
                LRESULT(0)
            }
            WM_CLOSE | WM_DESTROY => {
                push(WinEvent::Close);
                LRESULT(0)
            }
            _ => {
                let rel_msg = reload_config_window_message();
                let wid_msg = xz_render::widgets_changed_message();
                let tab_msg = select_tab_window_message();
                if rel_msg != 0 && msg == rel_msg {
                    push(WinEvent::ExternalConfigReload);
                    LRESULT(0)
                } else if wid_msg != 0 && msg == wid_msg {
                    push(WinEvent::WidgetsChanged);
                    LRESULT(0)
                } else if tab_msg != 0 && msg == tab_msg {
                    push(WinEvent::SelectTabIndex(wp.0));
                    LRESULT(0)
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
        }
    }

    enum BgOpOutcome {
        Banner(String, bool),
        ImportedPlugin(Result<Box<PluginCardSnapshot>, String>),
    }

    type FontSignature = (u32, bool, FontPreset, String);

    fn font_signature_of(cfg: &AppConfig) -> FontSignature {
        let p = &cfg.personalization;
        (
            p.font_scale.to_bits(),
            p.bold_text,
            p.font_preset,
            p.custom_font_family.clone(),
        )
    }

    /// 仅在窗口聚焦或主动交互/动画期间续期高频壁纸刷新；失焦静止时立即退避至低频节能巡检。
    fn should_extend_settings_backdrop(is_foreground: bool, motion_active: bool) -> bool {
        is_foreground || motion_active
    }

    /// 判断动作是否仅作用于左侧导航栏（其悬停/按压变化绝不应使右侧离屏内容缓存失效）。
    fn is_sidebar_only_action(act: &Action) -> bool {
        matches!(act, Action::SelectTab(_))
    }

    /// 仅当右侧内容脏或右侧存在活跃弹簧动画时才失效右栏离屏缓存（壁纸刷新、平移拖动、左栏悬停均保持缓存命中）。
    fn should_invalidate_right_cache(right_dirty: bool, right_animating: bool) -> bool {
        right_dirty || right_animating
    }

    fn sync_spring_channel(ch: &mut SpringChannel, target: f32, snap: bool) {
        if snap {
            ch.value = target;
            ch.target = target;
            ch.velocity = 0.0;
        } else {
            ch.target = target;
        }
    }

    fn snap_spring_to_target(ch: &mut SpringChannel) {
        ch.value = ch.target;
        ch.velocity = 0.0;
    }

    /// 合并持久化防并发覆写：对于灵动岛/托盘可能在后台并发修改的字段，若设置中心相对上次快照
    /// 未改动该字段，则保留磁盘最新值，杜绝设置窗把岛端刚编辑的布局/形态/宽窄静默回滚。
    fn merge_concurrent_island_fields(disk: &AppConfig, base: &AppConfig, next: &mut AppConfig) {
        let dp = &disk.personalization;
        let bp = &base.personalization;
        let np = &mut next.personalization;
        if np.island_style == bp.island_style {
            np.island_style = dp.island_style;
        }
        if np.peek_pinned == bp.peek_pinned {
            np.peek_pinned = dp.peek_pinned;
        }
        if (np.island_width - bp.island_width).abs() < 0.01 {
            np.island_width = dp.island_width;
        }
        if np.peek_bar == bp.peek_bar {
            np.peek_bar = dp.peek_bar.clone();
        }
        if np.home_layout == bp.home_layout {
            np.home_layout = dp.home_layout.clone();
        }
    }

    struct NativeSettingsApp {
        hwnd: HWND,
        config: AppConfig,
        last_saved_config: AppConfig,
        last_font_sig: FontSignature,
        slider_dirty_at: Option<Instant>,
        active_tab: SettingsTab,
        autostart: bool,
        app_registered: bool,
        system_light: bool,
        wallpaper_palette: WallpaperPalette,
        gpu_adapters: Vec<GpuAdapterInfo>,
        plugins: Vec<PluginCardSnapshot>,
        notes: Vec<QuickNote>,
        memory_mb: f32,
        adv_material_open: bool,
        adv_island_open: bool,
        plugins_subtab: usize,
        widget_filter: usize,
        expanded_widget_id: Option<String>,
        marketplace_query: String,
        marketplace_state: MarketplaceFetchState,
        marketplace_rx: Option<mpsc::Receiver<Result<(MarketplaceIndex, String), String>>>,
        marketplace_op_rx: Option<mpsc::Receiver<(String, Result<PluginCardSnapshot, String>)>>,
        bg_op_rx: Option<mpsc::Receiver<BgOpOutcome>>,
        installing_plugin_id: Option<String>,
        update_state: UpdateCheckState,
        update_rx: Option<mpsc::Receiver<Result<ReleaseInfo, String>>>,
        lan_sms_token: String,
        lan_sms_ip: String,
        lan_sms_candidates: Vec<String>,
        tailscale_ip: Option<String>,
        imap_has_password: bool,
        gemini_has_key: bool,
        cached_weather: WeatherSnapshot,
        browser_cc: BrowserCcSnapshot,
        cc_pair_remaining_secs: u64,
        lan_sms_qr_cache: Option<(String, QrMatrix)>,
        widget_configs: HashMap<String, WidgetInstanceConfig>,
        last_disk_cache_refresh: Instant,
        dnd_status: DndStatus,
        last_dnd_probe: Instant,
        companion_dir_text: String,
        data_dir_text: String,
        status_banner: Option<(String, bool)>,
        status_banner_at: Option<Instant>,
        banner_closing: bool,
        // UI 动效与交互状态
        nav_pill_y: SpringChannel,
        scroll: SpringChannel,
        adv_material_spring: SpringChannel,
        adv_island_spring: SpringChannel,
        inline_drawer_spring: SpringChannel,
        inline_drawer_open: bool,
        dropdown_spring: SpringChannel,
        tab_enter_spring: SpringChannel,
        tab_enter_dir: f32,
        widget_drawer_spring: SpringChannel,
        slider_drag_spring: SpringChannel,
        banner_spring: SpringChannel,
        max_scroll: f32,
        toggle_springs: HashMap<&'static str, SpringChannel>,
        segment_springs: HashMap<&'static str, SpringChannel>,
        hovered: Option<Action>,
        pressed: Option<Action>,
        dropdown_dismissed_on_down: bool,
        dragging_slider: Option<(SliderId, Rect)>,
        dragging_scrollbar: Option<(f32, f32)>,
        scrollbar_hovered: bool,
        scrollbar_rect: Rect,
        last_view_rect: Rect,
        last_total_h: f32,
        dragging_window: Option<(POINT, POINT)>,
        open_dropdown: Option<OpenDropdownState>,
        inline_editor: Option<InlineEditorState>,
        open_widget_ids: Vec<String>,
        pending_widget_ops: HashMap<String, (bool, Instant)>,
        last_widget_probe: Instant,
        sidebar_luma: f32,
        sidebar_luma_grid: [f32; 16],
        sidebar_rgb_grid: [[f32; 3]; 16],
        sidebar_luma_ready: bool,
        sidebar_dark_ink: bool,
        cached_is_liquid: bool,
        hits: Vec<HitBox>,
        cached_right_hits: Vec<HitBox>,
        right_cache_epoch: u64,
        pointer: (f32, f32),
        active_backdrop_until: Option<Instant>,
        last_live_poll: Instant,
        can_capture: bool,
        should_close: bool,
    }

    impl NativeSettingsApp {
        fn new(hwnd: HWND, config: AppConfig, can_capture: bool) -> Self {
            let plugins = load_external_plugins(&config.plugins);
            let notes = load_notes();
            let gpu_adapters = enumerate_gpu_adapters();
            let autostart = get_autostart();
            let app_registered = is_app_registered();
            let system_light = windows_prefers_light_theme();
            let wallpaper_palette = sample_current_wallpaper();
            let lan_sms_token = load_or_create_lan_sms_token();
            let lan_sms_ip = detect_local_lan_ipv4();
            let lan_sms_candidates = detect_local_lan_ipv4_candidates();
            let tailscale_ip = detect_tailscale_ipv4();
            let imap_has_password = load_imap_password().is_some();
            let gemini_has_key = has_gemini_api_key();
            let cached_weather = load_cached_weather().unwrap_or_default();
            let browser_cc = load_shared_browser_cc();
            let cc_pair_remaining_secs = cc_pair_window_remaining_secs();
            let dnd_status = current_dnd_status();
            let companion_dir_text = browser_companion_dir().to_string_lossy().into_owned();
            let data_dir_text = app_data_dir().to_string_lossy().into_owned();
            let widget_configs = load_widget_configs()
                .into_iter()
                .map(|wc| (wc.plugin_id.clone(), wc))
                .collect();
            let last_font_sig = font_signature_of(&config);
            let memory_mb = xz_bridges::system::current_process_memory_mb();
            let resolved_init = NativeTheme::resolve(
                config.personalization.settings_ui_theme,
                config.personalization.settings_liquid_tone,
                config.personalization.settings_glass_opacity,
                system_light,
                None,
            );
            let initial_dark_ink = resolved_init.is_light;
            let cached_is_liquid = resolved_init.is_liquid;
            let last_saved_config = config.clone();
            let mut app = Self {
                hwnd,
                config,
                last_saved_config,
                last_font_sig,
                slider_dirty_at: None,
                active_tab: SettingsTab::Appearance,
                autostart,
                app_registered,
                system_light,
                wallpaper_palette,
                gpu_adapters,
                plugins,
                notes,
                memory_mb,
                adv_material_open: false,
                adv_island_open: false,
                plugins_subtab: 0,
                widget_filter: 0,
                expanded_widget_id: None,
                marketplace_query: String::new(),
                marketplace_state: MarketplaceFetchState::Idle,
                marketplace_rx: None,
                marketplace_op_rx: None,
                bg_op_rx: None,
                installing_plugin_id: None,
                update_state: UpdateCheckState::Idle,
                update_rx: None,
                lan_sms_token,
                lan_sms_ip,
                lan_sms_candidates,
                tailscale_ip,
                imap_has_password,
                gemini_has_key,
                cached_weather,
                browser_cc,
                cc_pair_remaining_secs,
                lan_sms_qr_cache: None,
                widget_configs,
                last_disk_cache_refresh: Instant::now(),
                dnd_status,
                last_dnd_probe: Instant::now(),
                companion_dir_text,
                data_dir_text,
                status_banner: None,
                status_banner_at: None,
                banner_closing: false,
                nav_pill_y: SpringChannel::new(0.0),
                scroll: SpringChannel::new(0.0),
                adv_material_spring: SpringChannel::new(0.0),
                adv_island_spring: SpringChannel::new(0.0),
                inline_drawer_spring: SpringChannel::new(0.0),
                inline_drawer_open: false,
                dropdown_spring: SpringChannel::new(1.0),
                tab_enter_spring: SpringChannel::new(1.0),
                tab_enter_dir: 1.0,
                widget_drawer_spring: SpringChannel::new(0.0),
                slider_drag_spring: SpringChannel::new(0.0),
                banner_spring: SpringChannel::new(0.0),
                max_scroll: 0.0,
                toggle_springs: HashMap::new(),
                segment_springs: HashMap::new(),
                hovered: None,
                pressed: None,
                dropdown_dismissed_on_down: false,
                dragging_slider: None,
                dragging_scrollbar: None,
                scrollbar_hovered: false,
                scrollbar_rect: Rect::xywh(0.0, 0.0, 0.0, 0.0),
                last_view_rect: Rect::xywh(0.0, 0.0, 0.0, 0.0),
                last_total_h: 0.0,
                dragging_window: None,
                open_dropdown: None,
                inline_editor: None,
                open_widget_ids: Vec::new(),
                pending_widget_ops: HashMap::new(),
                last_widget_probe: Instant::now() - Duration::from_secs(2),
                sidebar_luma: if initial_dark_ink { 0.80 } else { 0.22 },
                sidebar_luma_grid: [if initial_dark_ink { 0.80 } else { 0.22 }; 16],
                sidebar_rgb_grid: [[if initial_dark_ink { 0.80 } else { 0.22 }; 3]; 16],
                sidebar_luma_ready: false,
                sidebar_dark_ink: initial_dark_ink,
                cached_is_liquid,
                hits: Vec::with_capacity(96),
                cached_right_hits: Vec::with_capacity(96),
                right_cache_epoch: 1,
                pointer: (-100.0, -100.0),
                active_backdrop_until: Some(Instant::now() + Duration::from_millis(600)),
                last_live_poll: Instant::now(),
                can_capture,
                should_close: false,
            };
            app.sync_toggles(true);
            app.sync_segments(true);
            app.ensure_lan_sms_qr();
            app.refresh_open_widgets();
            app
        }

        fn motion_enabled(&self) -> bool {
            self.config.personalization.enable_liquid_motion
        }

        fn set_banner(&mut self, msg: impl Into<String>, ok: bool) {
            let was_visible = self.status_banner.is_some() && !self.banner_closing;
            self.status_banner = Some((msg.into(), ok));
            self.status_banner_at = Some(Instant::now());
            self.banner_closing = false;
            if self.motion_enabled() {
                if !was_visible {
                    self.banner_spring.value = 0.0;
                    self.banner_spring.velocity = 0.0;
                }
                self.banner_spring.target = 1.0;
            } else {
                sync_spring_channel(&mut self.banner_spring, 1.0, true);
            }
        }

        fn clear_banner(&mut self) {
            if self.status_banner.is_none() {
                self.banner_closing = false;
                sync_spring_channel(&mut self.banner_spring, 0.0, true);
                return;
            }
            if self.motion_enabled() {
                self.banner_closing = true;
                self.banner_spring.target = 0.0;
                self.status_banner_at = None;
            } else {
                self.status_banner = None;
                self.status_banner_at = None;
                self.banner_closing = false;
                sync_spring_channel(&mut self.banner_spring, 0.0, true);
            }
        }

        fn expire_banner_if_due(&mut self, now: Instant) -> bool {
            if !self.banner_closing {
                if let (Some((_, true)), Some(at)) = (&self.status_banner, self.status_banner_at) {
                    if now.duration_since(at) >= Duration::from_secs(4) {
                        self.clear_banner();
                        return true;
                    }
                }
            }
            false
        }

        fn ensure_lan_sms_qr(&mut self) {
            let payload = build_lan_sms_pairing_payload(
                &self.lan_sms_ip,
                self.config.notifications.lan_sms_port,
                &self.lan_sms_token,
            );
            let unchanged = self
                .lan_sms_qr_cache
                .as_ref()
                .is_some_and(|(cached, _)| cached == &payload);
            if !unchanged {
                self.lan_sms_qr_cache = encode_qr(&payload).map(|qr| (payload, qr));
            }
        }

        fn refresh_disk_caches(&mut self, force_all: bool) -> bool {
            let mut changed = false;
            self.last_disk_cache_refresh = Instant::now();
            if force_all || self.active_tab == SettingsTab::Widgets {
                let next_widgets: HashMap<String, WidgetInstanceConfig> = load_widget_configs()
                    .into_iter()
                    .map(|wc| (wc.plugin_id.clone(), wc))
                    .collect();
                if next_widgets != self.widget_configs {
                    self.widget_configs = next_widgets;
                    changed = true;
                }
                let next_wx = load_cached_weather().unwrap_or_default();
                if next_wx.city != self.cached_weather.city
                    || (next_wx.temp_c - self.cached_weather.temp_c).abs() > 0.05
                    || next_wx.sunrise != self.cached_weather.sunrise
                {
                    self.cached_weather = next_wx;
                    changed = true;
                }
            }
            if force_all || self.active_tab == SettingsTab::Island {
                let next_cc = load_shared_browser_cc();
                if next_cc != self.browser_cc {
                    self.browser_cc = next_cc;
                    changed = true;
                }
                let next_rem = cc_pair_window_remaining_secs();
                if next_rem != self.cc_pair_remaining_secs {
                    self.cc_pair_remaining_secs = next_rem;
                    changed = true;
                }
            }
            if force_all {
                let has_key = has_gemini_api_key();
                if has_key != self.gemini_has_key {
                    self.gemini_has_key = has_key;
                    changed = true;
                }
                let has_imap = load_imap_password().is_some();
                if has_imap != self.imap_has_password {
                    self.imap_has_password = has_imap;
                    changed = true;
                }
                self.ensure_lan_sms_qr();
            }
            changed
        }

        fn spawn_bg_op<F>(&mut self, pending_msg: &str, work: F)
        where
            F: FnOnce() -> BgOpOutcome + Send + 'static,
        {
            if self.bg_op_rx.is_some() {
                self.status_banner = Some(("已有后台任务正在执行，请稍候…".into(), false));
                return;
            }
            self.status_banner = Some((pending_msg.to_owned(), true));
            let (tx, rx) = mpsc::channel();
            self.bg_op_rx = Some(rx);
            let wake_hwnd = self.hwnd.0 as isize;
            let _ = std::thread::Builder::new()
                .name("xz-settings-bg".into())
                .spawn(move || {
                    let outcome = work();
                    let _ = tx.send(outcome);
                    let _ = unsafe {
                        PostMessageW(HWND(wake_hwnd as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                    };
                });
        }

        fn refresh_open_widgets(&mut self) -> bool {
            let now = Instant::now();
            self.pending_widget_ops.retain(|_, (_, until)| *until > now);
            let host_open = xz_render::query_host_open_widgets();
            let window_ids = list_open_widget_window_ids();
            let probe = |id: &str| {
                if let Some((expected, _)) = self.pending_widget_ops.get(id) {
                    return *expected;
                }
                if let Some(list) = &host_open {
                    if list.iter().any(|item| item == id) {
                        return true;
                    }
                }
                window_ids.contains(id)
            };
            let mut next = Vec::new();
            for id in BUILTIN_WIDGET_IDS {
                if probe(id) {
                    next.push((*id).to_string());
                }
            }
            for pl in &self.plugins {
                if pl.enabled
                    && pl.manifest.surfaces.floating_widget.enabled
                    && probe(&pl.manifest.id)
                {
                    next.push(pl.manifest.id.clone());
                }
            }
            self.last_widget_probe = now;
            if next != self.open_widget_ids {
                self.open_widget_ids = next;
                true
            } else {
                false
            }
        }

        fn close_inline_editor(&mut self) {
            self.inline_drawer_open = false;
            self.inline_drawer_spring.target = 0.0;
        }

        fn open_inline_editor(&mut self, field: InlineEditField) {
            if self.inline_drawer_open
                && self
                    .inline_editor
                    .as_ref()
                    .is_some_and(|e| e.field == field)
            {
                self.close_inline_editor();
                return;
            }
            let n = &self.config.notifications;
            let (value, is_password, placeholder, hint) = match field {
                InlineEditField::LanSmsPort => (
                    n.lan_sms_port.to_string(),
                    false,
                    "例如 29384（1024–65535）",
                    "请输入 1024–65535 范围内的本地监听端口，按 Enter 保存、Esc 取消",
                ),
                InlineEditField::RelaySmsUrl => (
                    n.relay_sms_url.clone(),
                    false,
                    "例如 https://xz-relay.yourname.workers.dev",
                    "请输入公网 HTTPS 中继根地址（支持 Ctrl+V 粘贴，留空清除），按 Enter 保存",
                ),
                InlineEditField::ImapHost => (
                    n.imap_host.clone(),
                    false,
                    "例如 imap.qq.com / imap.gmail.com",
                    "输入邮箱 IMAP 服务器主机名（支持 Ctrl+V 粘贴），按 Enter 保存",
                ),
                InlineEditField::ImapPort => (
                    n.imap_port.to_string(),
                    false,
                    "默认 993（Proton Bridge 为 1143）",
                    "请输入 SSL/TLS 端口号（1–65535），按 Enter 保存",
                ),
                InlineEditField::ImapUser => (
                    n.imap_user.clone(),
                    false,
                    "例如 name@qq.com",
                    "请输入完整邮箱登录账号（支持 Ctrl+V 粘贴），按 Enter 保存",
                ),
                InlineEditField::ImapPass => (
                    String::new(),
                    true,
                    "粘贴或输入 IMAP 专用授权码（DPAPI 加密保存）",
                    "支持 Ctrl+V 直接粘贴授权码，点击右侧「显示」可核对明文，按 Enter 保存",
                ),
                InlineEditField::SoundCustomWav => (
                    n.sound_custom_wav_path.clone(),
                    false,
                    "例如 C:\\Sounds\\chime.wav（4MB 内 16-bit PCM WAV）",
                    "粘贴本地 .wav 绝对路径，留空则回退内置合成音，按 Enter 保存",
                ),
                InlineEditField::GeminiApiKey => (
                    String::new(),
                    true,
                    "粘贴 Gemini API Key（DPAPI 加密保存，留空清除）",
                    "支持 Ctrl+V 粘贴，将通过 Windows DPAPI 加密存入 secrets.toml，按 Enter 保存",
                ),
                InlineEditField::GeminiBaseUrl => (
                    self.config.ai.base_url.clone(),
                    false,
                    "默认 https://generativelanguage.googleapis.com",
                    "可填写自定义 HTTPS 反代根地址适配国内网络，留空恢复官方地址，按 Enter 保存",
                ),
                InlineEditField::GeminiModel => (
                    self.config.ai.model.clone(),
                    false,
                    "例如 gemini-2.5-flash",
                    "输入任意兼容的 Gemini 模型名称，按 Enter 保存",
                ),
                InlineEditField::GeminiSystemPrompt => (
                    self.config.ai.system_prompt.clone(),
                    false,
                    "定义 AI 助手的语气与职责",
                    "输入系统提示词，按 Enter 保存",
                ),
            };
            let cursor = value.chars().count();
            self.inline_editor = Some(InlineEditorState {
                field,
                value,
                cursor,
                is_password,
                reveal_password: false,
                placeholder,
                hint,
                text_left_dp: Cell::new(0.0),
                text_bottom_dp: Cell::new(0.0),
                visible_start: Cell::new(0),
            });
            self.inline_drawer_open = true;
            self.inline_drawer_spring.value = 0.0;
            self.inline_drawer_spring.velocity = 0.0;
            self.inline_drawer_spring.target = 1.0;
        }

        fn commit_inline_editor(&mut self, graphics: &mut Graphics) {
            let Some(ed) = self.inline_editor.clone() else {
                return;
            };
            let trimmed = ed.value.trim();
            match ed.field {
                InlineEditField::LanSmsPort => match trimmed.parse::<u16>() {
                    Ok(port) if port >= 1024 => {
                        self.config.notifications.lan_sms_port = port;
                        self.persist(graphics);
                        self.close_inline_editor();
                        self.status_banner =
                            Some((format!("局域网短信监听端口已更新为 {port}"), true));
                    }
                    _ => {
                        self.status_banner =
                            Some(("端口号无效，请输入 1024–65535 之间的整数".into(), false));
                    }
                },
                InlineEditField::RelaySmsUrl => {
                    if trimmed.is_empty() {
                        self.config.notifications.relay_sms_url.clear();
                        self.persist(graphics);
                        self.close_inline_editor();
                        self.status_banner = Some(("已清空自定义 HTTPS 中继地址".into(), true));
                    } else {
                        match validate_public_https_url(trimmed) {
                            Ok(safe) => {
                                self.config.notifications.relay_sms_url = safe;
                                self.persist(graphics);
                                self.close_inline_editor();
                                self.status_banner = Some(("HTTPS 中继地址已保存".into(), true));
                            }
                            Err(e) => {
                                self.status_banner =
                                    Some((format!("仅支持合法公网 HTTPS 地址：{e}"), false));
                            }
                        }
                    }
                }
                InlineEditField::ImapHost => {
                    self.config.notifications.imap_host = trimmed.to_string();
                    self.persist(graphics);
                    self.close_inline_editor();
                    self.status_banner = Some(("IMAP 服务器地址已保存".into(), true));
                }
                InlineEditField::ImapPort => match trimmed.parse::<u16>() {
                    Ok(port) if port > 0 => {
                        self.config.notifications.imap_port = port;
                        self.persist(graphics);
                        self.close_inline_editor();
                        self.status_banner = Some((format!("IMAP 端口已更新为 {port}"), true));
                    }
                    _ => {
                        self.status_banner =
                            Some(("端口号无效，请输入 1–65535 之间的整数".into(), false));
                    }
                },
                InlineEditField::ImapUser => {
                    self.config.notifications.imap_user = trimmed.to_string();
                    self.persist(graphics);
                    self.close_inline_editor();
                    self.status_banner = Some(("IMAP 邮箱账号已保存".into(), true));
                }
                InlineEditField::ImapPass => {
                    if trimmed.is_empty() {
                        self.close_inline_editor();
                        self.status_banner = Some(("授权码为空，未修改原保存凭据".into(), false));
                    } else {
                        match save_imap_password(trimmed) {
                            Ok(()) => {
                                self.imap_has_password = true;
                                self.close_inline_editor();
                                broadcast_reload_config();
                                self.status_banner =
                                    Some(("授权码已通过 Windows DPAPI 加密保存".into(), true));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("保存授权码失败：{e}"), false));
                            }
                        }
                    }
                }
                InlineEditField::SoundCustomWav => {
                    self.config.notifications.sound_custom_wav_path = trimmed.to_string();
                    self.persist(graphics);
                    self.close_inline_editor();
                    self.status_banner = Some(("自定义提示音 WAV 路径已保存".into(), true));
                }
                InlineEditField::GeminiApiKey => {
                    match xz_bridges::secrets::save_gemini_api_key(trimmed) {
                        Ok(()) => {
                            self.gemini_has_key = !trimmed.is_empty();
                            self.close_inline_editor();
                            broadcast_reload_config();
                            self.status_banner = Some((
                                if trimmed.is_empty() {
                                    "已清除保存的 Gemini API Key".into()
                                } else {
                                    "Gemini API Key 已通过 DPAPI 加密保存".into()
                                },
                                true,
                            ));
                        }
                        Err(e) => {
                            self.status_banner = Some((format!("保存密钥失败：{e}"), false));
                        }
                    }
                }
                InlineEditField::GeminiBaseUrl => {
                    if trimmed.is_empty() {
                        self.config.ai.base_url = xz_core::GeminiConfig::default().base_url;
                    } else {
                        self.config.ai.base_url = trimmed.trim_end_matches('/').to_owned();
                    }
                    self.persist(graphics);
                    self.close_inline_editor();
                    self.status_banner = Some(("Gemini Base URL 已保存".into(), true));
                }
                InlineEditField::GeminiModel => {
                    if !trimmed.is_empty() {
                        self.config.ai.model = trimmed.to_owned();
                        self.persist(graphics);
                    }
                    self.close_inline_editor();
                    self.status_banner = Some(("Gemini 模型已更新".into(), true));
                }
                InlineEditField::GeminiSystemPrompt => {
                    self.config.ai.system_prompt = trimmed.to_owned();
                    self.persist(graphics);
                    self.close_inline_editor();
                    self.status_banner = Some(("Gemini 系统提示词已保存".into(), true));
                }
            }
        }

        fn inline_insert_str(&mut self, text: &str) -> bool {
            let Some(ed) = self.inline_editor.as_mut() else {
                return false;
            };
            let clean: String = text
                .chars()
                .filter(|c| !c.is_control() && *c != '\r' && *c != '\n')
                .collect();
            if clean.is_empty() {
                return false;
            }
            let max_chars = match ed.field {
                InlineEditField::GeminiSystemPrompt => 1024,
                InlineEditField::GeminiBaseUrl
                | InlineEditField::RelaySmsUrl
                | InlineEditField::SoundCustomWav => 512,
                _ => 256,
            };
            let mut chars: Vec<char> = ed.value.chars().collect();
            let pos = ed.cursor.min(chars.len());
            let mut added = 0usize;
            for ch in clean.chars() {
                if chars.len() >= max_chars {
                    break;
                }
                chars.insert(pos + added, ch);
                added += 1;
            }
            ed.value = chars.into_iter().collect();
            ed.cursor = pos + added;
            added > 0
        }

        fn handle_inline_keydown(&mut self, vk: u16, graphics: &mut Graphics) -> bool {
            if !self.inline_drawer_open || self.inline_editor.is_none() {
                return false;
            }
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
            if ctrl {
                match vk {
                    x if x == b'V' as u16 => {
                        if let Some(clip) = read_clipboard_text_win() {
                            self.inline_insert_str(&clip);
                        }
                        return true;
                    }
                    x if x == b'C' as u16 => {
                        if let Some(ed) = &self.inline_editor {
                            if !ed.is_password || ed.reveal_password {
                                let _ = write_clipboard_text(&ed.value);
                            }
                        }
                        return true;
                    }
                    x if x == b'A' as u16 => {
                        // Move cursor to end instead of destructively wiping long keys/prompts.
                        if let Some(ed) = self.inline_editor.as_mut() {
                            ed.cursor = ed.value.chars().count();
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            if vk == VK_RETURN.0 {
                self.commit_inline_editor(graphics);
                return true;
            }
            if vk == VK_ESCAPE.0 {
                self.close_inline_editor();
                return true;
            }
            let Some(ed) = self.inline_editor.as_mut() else {
                return true;
            };
            let mut chars: Vec<char> = ed.value.chars().collect();
            let pos = ed.cursor.min(chars.len());
            if vk == VK_BACK.0 {
                if pos > 0 {
                    chars.remove(pos - 1);
                    ed.value = chars.into_iter().collect();
                    ed.cursor = pos - 1;
                }
            } else if vk == VK_DELETE.0 {
                if pos < chars.len() {
                    chars.remove(pos);
                    ed.value = chars.into_iter().collect();
                }
            } else if vk == VK_LEFT.0 {
                ed.cursor = pos.saturating_sub(1);
            } else if vk == VK_RIGHT.0 {
                ed.cursor = (pos + 1).min(chars.len());
            } else if vk == VK_HOME.0 {
                ed.cursor = 0;
            } else if vk == VK_END.0 {
                ed.cursor = chars.len();
            }
            true
        }

        fn theme(&self) -> NativeTheme {
            let p = &self.config.personalization;
            let mut t = NativeTheme::resolve(
                p.settings_ui_theme,
                p.settings_liquid_tone,
                p.settings_glass_opacity,
                self.system_light,
                p.liuli_dynamic_color
                    .then_some(self.wallpaper_palette.source_rgb),
            );
            t.sync_island_glass_surface(p, &self.wallpaper_palette);
            t.apply_adaptive_sidebar_legibility(self.sidebar_luma, self.sidebar_dark_ink);
            t
        }

        fn sync_toggles(&mut self, snap: bool) {
            let g = &self.config.general;
            let p = &self.config.personalization;
            let d = &self.config.display;
            let tb = &self.config.toolbox;
            let n = &self.config.notifications;
            let perf = &self.config.performance;
            let snap = snap || !self.motion_enabled();
            for (k, v) in [
                ("autostart", self.autostart),
                ("island_visible", g.island_visible),
                ("sync_theme_with_island", p.sync_theme_with_island),
                ("liuli_dynamic_color", p.liuli_dynamic_color),
                ("bold_text", p.bold_text),
                ("glass_glint", p.glass_specular_glint),
                ("ultra_clear_lens_glass", p.ultra_clear_lens_glass),
                ("browser_smart_guard", d.browser_smart_guard),
                ("hide_fullscreen", d.hide_in_fullscreen),
                ("click_through", d.click_through_when_dormant),
                ("peek_pinned", p.peek_pinned),
                ("wheel_resize_island", p.wheel_resize_island),
                ("liquid_motion", p.enable_liquid_motion),
                ("wheel_cycle", p.enable_wheel_cycle),
                ("peek_activity", p.peek_on_activity),
                ("smart_immersive_lyrics", p.smart_immersive_lyrics),
                ("enable_lyric_transition", p.enable_lyric_transition),
                ("enable_fluid_ambient_glow", p.enable_fluid_ambient_glow),
                ("online_lyrics", p.enable_online_lyrics),
                ("show_lyric_translation", p.show_lyric_translation),
                ("force_simplified_lyrics", p.force_simplified_chinese_lyrics),
                ("gemini_ai_enabled", self.config.ai.enabled),
                ("desktop_lyrics", p.enable_desktop_lyrics),
                ("desktop_lyrics_locked", p.desktop_lyrics_locked),
                ("desktop_lyrics_transparent", p.desktop_lyrics_transparent),
                ("desktop_lyrics_karaoke", p.desktop_lyrics_karaoke),
                ("browser_cc_enabled", self.config.browser_cc.enabled),
                (
                    "browser_cc_show_island",
                    self.config.browser_cc.show_on_island,
                ),
                (
                    "browser_cc_auto_pop",
                    self.config.browser_cc.auto_pop_dormant_notch,
                ),
                ("browser_cc_uia", self.config.browser_cc.enable_uia_fallback),
                (
                    "browser_cc_live_captions",
                    self.config.browser_cc.enable_live_captions_fallback,
                ),
                (
                    "browser_cc_hide_page",
                    self.config.browser_cc.hide_page_captions,
                ),
                ("suppress_system_toasts", n.suppress_system_toasts),
                ("intercept_toast_windows", n.intercept_toast_windows),
                ("suppress_chat_popups", n.suppress_chat_popups),
                ("notify_sound", n.sound_enabled),
                ("notify_sound_diff", n.sound_differentiate_kinds),
                ("shelf_auto_remove", tb.auto_remove_shelf_after_drag),
                ("clock_24h", p.clock.use_24h),
                ("clock_seconds", p.clock.show_seconds),
                ("file_shelf", tb.enable_file_shelf),
                ("bluetooth_battery", tb.enable_bluetooth_battery),
                ("privacy_dots", tb.enable_privacy_dots),
                ("notify_wpn_db", n.enable_wpn_db),
                ("notify_uia_chat", n.enable_uia_chat),
                ("notify_qq", n.enable_qq),
                ("notify_wechat", n.enable_wechat),
                ("notify_email_toast", n.enable_email_toast),
                ("notify_phone_link", n.enable_phone_link),
                ("notify_auto_copy_otp", n.auto_copy_otp),
                ("notify_lan_sms", n.lan_sms_enabled),
                ("notify_lan_udp", n.lan_sms_udp_discovery),
                ("notify_bt_sms", n.bt_sms_enabled),
                ("notify_relay_sms", n.relay_sms_enabled),
                ("notify_imap", n.imap_enabled),
                ("zero_fps_sleep", perf.dormant_zero_fps_sleep),
                ("battery_throttle", perf.battery_saver_throttle),
                ("fullscreen_pause", perf.fullscreen_pause),
                ("pause_occluded_widgets", perf.pause_occluded_widgets),
                ("perf_overlay", perf.show_perf_overlay),
            ] {
                let target = if v { 1.0 } else { 0.0 };
                let entry = self
                    .toggle_springs
                    .entry(k)
                    .or_insert_with(|| SpringChannel::new(target));
                if snap {
                    entry.value = target;
                    entry.target = target;
                    entry.velocity = 0.0;
                } else {
                    entry.target = target;
                }
            }
        }

        fn sync_segments(&mut self, snap: bool) {
            let p = &self.config.personalization;
            let d = &self.config.display;
            let snap = snap || !self.motion_enabled();
            let pure_black_idx = usize::from(p.theme_mode == xz_core::ThemeMode::PureBlackGlass);
            let unified_tone_idx = match p.settings_liquid_tone {
                xz_core::LiquidGlassTone::Light => 0,
                xz_core::LiquidGlassTone::Dark => 1,
                xz_core::LiquidGlassTone::Auto => 2,
            };
            let clarity_idx = match p.material_clarity_preset() {
                MaterialClarityPreset::Light => 0,
                MaterialClarityPreset::Balanced => 1,
                MaterialClarityPreset::Rich => 2,
            };
            let island_fam_idx = match p.island_core_family() {
                CoreThemeFamily::LiuliFrosted => 0,
                CoreThemeFamily::LiquidGlass => 1,
                CoreThemeFamily::PureBlack => 2,
            };
            let island_tone_idx = match p.island_tone() {
                xz_core::LiquidGlassTone::Light => 0,
                xz_core::LiquidGlassTone::Dark => 1,
                xz_core::LiquidGlassTone::Auto => 2,
            };
            let font_scale_idx = if p.font_scale >= 1.16 {
                2
            } else if p.font_scale >= 1.05 {
                1
            } else {
                0
            };
            let island_size_idx = match p.island_size_preset() {
                IslandSizePreset::Compact => 0,
                IslandSizePreset::Standard => 1,
                IslandSizePreset::Wide => 2,
            };
            let guard_idx = match d.guard_sensitivity_preset(p.hover_delay_ms) {
                GuardSensitivityPreset::Gentle => 0,
                GuardSensitivityPreset::Standard => 1,
                GuardSensitivityPreset::Snappy => 2,
            };
            let mon_idx = usize::from(d.monitor_strategy == MonitorStrategy::ActiveCursor);

            for (k, idx) in [
                ("pure_black_variant", pure_black_idx),
                ("unified_tone", unified_tone_idx),
                ("material_clarity", clarity_idx),
                ("island_core_family", island_fam_idx),
                ("island_tone", island_tone_idx),
                ("font_scale", font_scale_idx),
                ("island_size", island_size_idx),
                ("guard_sensitivity", guard_idx),
                ("widget_filter", self.widget_filter.min(3)),
                ("plugins_subtab", self.plugins_subtab.min(1)),
                ("monitor_strategy", mon_idx),
            ] {
                let target = idx as f32;
                let entry = self
                    .segment_springs
                    .entry(k)
                    .or_insert_with(|| SpringChannel::new(target));
                sync_spring_channel(entry, target, snap);
            }
        }

        fn maybe_rebuild_fonts(&mut self, graphics: &mut Graphics) {
            let sig = font_signature_of(&self.config);
            if sig != self.last_font_sig {
                self.last_font_sig = sig;
                let p = &self.config.personalization;
                let _ = graphics.rebuild_fonts(
                    p.font_scale,
                    p.bold_text,
                    p.font_preset,
                    &p.custom_font_family,
                );
            }
        }

        fn invalidate_right_cache(&mut self) {
            self.right_cache_epoch = self.right_cache_epoch.wrapping_add(1);
        }

        fn persist(&mut self, graphics: &mut Graphics) {
            self.slider_dirty_at = None;
            self.config.sanitize();
            self.sync_toggles(false);
            self.sync_segments(false);
            self.ensure_lan_sms_qr();
            self.maybe_rebuild_fonts(graphics);
            self.memory_mb = xz_bridges::system::current_process_memory_mb();
            let base = self.last_saved_config.clone();
            let mut desired = self.config.clone();
            let res = update_config(|disk| {
                merge_concurrent_island_fields(disk, &base, &mut desired);
                *disk = desired.clone();
            });
            match res {
                Ok(saved) => {
                    self.config = saved.clone();
                    self.last_saved_config = saved;
                    self.invalidate_right_cache();
                    broadcast_reload_config();
                }
                Err(err) => {
                    if let Err(err2) = save_config(&self.config) {
                        self.set_banner(format!("保存配置失败：{err} / {err2}"), false);
                        return;
                    }
                    self.last_saved_config = self.config.clone();
                    self.invalidate_right_cache();
                    broadcast_reload_config();
                }
            }
        }

        fn is_right_animating(&self) -> bool {
            self.scroll.is_moving()
                || self.adv_material_spring.is_moving()
                || self.adv_island_spring.is_moving()
                || self.inline_drawer_spring.is_moving()
                || self.dropdown_spring.is_moving()
                || self.tab_enter_spring.is_moving()
                || self.widget_drawer_spring.is_moving()
                || self.slider_drag_spring.is_moving()
                || self.banner_spring.is_moving()
                || self.toggle_springs.values().any(|s| s.is_moving())
                || self.segment_springs.values().any(|s| s.is_moving())
        }

        fn is_animating(&self) -> bool {
            self.nav_pill_y.is_moving() || self.is_right_animating()
        }

        /// 步进全部物理弹簧，返回 `(right_moved, sidebar_moved)` 以便左栏药丸滑行不误杀右栏缓存。
        fn step_springs(&mut self, dt: f32) -> (bool, bool) {
            let mut right_moved = false;
            let mut sidebar_moved = false;
            let snap = !self.motion_enabled();

            // 确保任意路径直接写入 status_banner 时也能自动同步展开弹簧
            if self.status_banner.is_some()
                && !self.banner_closing
                && self.banner_spring.target < 0.5
            {
                if snap {
                    sync_spring_channel(&mut self.banner_spring, 1.0, true);
                } else {
                    self.banner_spring.value = 0.0;
                    self.banner_spring.velocity = 0.0;
                    self.banner_spring.target = 1.0;
                }
            }

            if self.nav_pill_y.is_moving() {
                if snap {
                    snap_spring_to_target(&mut self.nav_pill_y);
                } else {
                    self.nav_pill_y.step_tuned(dt, 420.0, 0.80);
                }
                sidebar_moved = true;
            }
            if self.scroll.is_moving() {
                self.scroll.step_tuned(dt, 340.0, 0.88);
                right_moved = true;
            }
            for s in [
                &mut self.adv_material_spring,
                &mut self.adv_island_spring,
                &mut self.inline_drawer_spring,
                &mut self.widget_drawer_spring,
            ] {
                if s.is_moving() {
                    if snap {
                        snap_spring_to_target(s);
                    } else {
                        s.step_tuned(dt, 440.0, 0.84);
                    }
                    right_moved = true;
                }
            }
            if !self.inline_drawer_open && self.inline_drawer_spring.value <= 0.02 {
                self.inline_drawer_spring.value = 0.0;
                self.inline_drawer_spring.velocity = 0.0;
                if self.inline_editor.take().is_some() {
                    right_moved = true;
                }
            }
            if self.dropdown_spring.is_moving() {
                if snap {
                    snap_spring_to_target(&mut self.dropdown_spring);
                } else {
                    self.dropdown_spring.step_tuned(dt, 520.0, 0.78);
                }
                right_moved = true;
            }
            if self.tab_enter_spring.is_moving() {
                if snap {
                    snap_spring_to_target(&mut self.tab_enter_spring);
                } else {
                    self.tab_enter_spring.step_tuned(dt, 460.0, 0.84);
                }
                right_moved = true;
            }
            if self.slider_drag_spring.is_moving() {
                if snap {
                    snap_spring_to_target(&mut self.slider_drag_spring);
                } else {
                    self.slider_drag_spring.step_tuned(dt, 560.0, 0.82);
                }
                right_moved = true;
            }
            if self.banner_spring.is_moving() {
                if snap {
                    snap_spring_to_target(&mut self.banner_spring);
                } else {
                    self.banner_spring.step_tuned(dt, 480.0, 0.86);
                }
                right_moved = true;
            }
            if self.banner_closing && self.banner_spring.value <= 0.02 {
                self.banner_spring.value = 0.0;
                self.banner_spring.velocity = 0.0;
                self.banner_closing = false;
                if self.status_banner.take().is_some() {
                    right_moved = true;
                }
            }
            for s in self.toggle_springs.values_mut() {
                if s.is_moving() {
                    if snap {
                        snap_spring_to_target(s);
                    } else {
                        s.step_tuned(dt, 460.0, 0.74);
                    }
                    right_moved = true;
                }
            }
            for s in self.segment_springs.values_mut() {
                if s.is_moving() {
                    if snap {
                        snap_spring_to_target(s);
                    } else {
                        s.step_tuned(dt, 520.0, 0.82);
                    }
                    right_moved = true;
                }
            }
            (right_moved, sidebar_moved)
        }

        fn poll_async(&mut self, graphics: &mut Graphics) -> bool {
            let mut changed = false;
            if let Some(rx) = &self.update_rx {
                match rx.try_recv() {
                    Ok(res) => {
                        self.update_rx = None;
                        self.update_state = match res {
                            Ok(info) if info.has_update => UpdateCheckState::Available(info),
                            Ok(info) => UpdateCheckState::UpToDate(info),
                            Err(e) => UpdateCheckState::Error(e),
                        };
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.update_rx = None;
                        self.update_state = UpdateCheckState::Error("后台检查通道中断".into());
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(rx) = &self.marketplace_rx {
                match rx.try_recv() {
                    Ok(res) => {
                        self.marketplace_rx = None;
                        self.marketplace_state = match res {
                            Ok((index, source)) => MarketplaceFetchState::Loaded { index, source },
                            Err(e) => MarketplaceFetchState::Error(e),
                        };
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.marketplace_rx = None;
                        self.marketplace_state =
                            MarketplaceFetchState::Error("网络通道中断".into());
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(rx) = &self.marketplace_op_rx {
                match rx.try_recv() {
                    Ok((plugin_id, res)) => {
                        self.marketplace_op_rx = None;
                        self.installing_plugin_id = None;
                        match res {
                            Ok(card) => {
                                self.config
                                    .plugins
                                    .disabled_plugin_ids
                                    .retain(|id| id != &plugin_id);
                                self.plugins = load_external_plugins(&self.config.plugins);
                                self.persist(graphics);
                                self.status_banner = Some((
                                    format!("已安装插件「{}」并热重载生效", card.manifest.name),
                                    true,
                                ));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("安装失败：{e}"), false));
                            }
                        }
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.marketplace_op_rx = None;
                        self.installing_plugin_id = None;
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(rx) = &self.bg_op_rx {
                match rx.try_recv() {
                    Ok(outcome) => {
                        self.bg_op_rx = None;
                        match outcome {
                            BgOpOutcome::Banner(msg, ok) => {
                                self.status_banner = Some((msg, ok));
                            }
                            BgOpOutcome::ImportedPlugin(Ok(card)) => {
                                self.config
                                    .plugins
                                    .disabled_plugin_ids
                                    .retain(|id| id != &card.manifest.id);
                                self.plugins = load_external_plugins(&self.config.plugins);
                                self.persist(graphics);
                                self.status_banner =
                                    Some((format!("已导入插件「{}」", card.manifest.name), true));
                            }
                            BgOpOutcome::ImportedPlugin(Err(e)) => {
                                self.status_banner = Some((format!("导入失败：{e}"), false));
                            }
                        }
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.bg_op_rx = None;
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            changed
        }

        fn hit_at(&self, x: f32, y: f32) -> Option<(Action, Rect)> {
            // 顶层下拉菜单优先拦截
            if self.open_dropdown.is_some() {
                for h in self.hits.iter().rev() {
                    if h.overlay && h.rect.contains(x, y) {
                        return Some((h.action.clone(), h.rect));
                    }
                }
                return None;
            }
            for h in self.hits.iter().rev() {
                if !h.overlay && h.rect.contains(x, y) {
                    return Some((h.action.clone(), h.rect));
                }
            }
            None
        }

        fn build_dropdown_options(&self, id: DropdownId) -> Vec<DropdownOption> {
            let p = &self.config.personalization;
            let d = &self.config.display;
            let perf = &self.config.performance;
            match id {
                DropdownId::MaterialClarity => {
                    let cur = p.material_clarity_preset();
                    [
                        ("轻透", MaterialClarityPreset::Light),
                        ("均衡", MaterialClarityPreset::Balanced),
                        ("浓郁", MaterialClarityPreset::Rich),
                    ]
                    .into_iter()
                    .map(|(l, v)| DropdownOption {
                        label: l.into(),
                        selected: cur == v,
                    })
                    .collect()
                }
                DropdownId::LiquidGlassEngine => [
                    ("Crystal · 水晶透镜（高透折射）", LiquidGlassEngine::Crystal),
                    ("Liquid · 边缘膨胀高透", LiquidGlassEngine::Liquid),
                    ("Glisse · iOS 26 物理折射", LiquidGlassEngine::Glisse),
                    ("Lens · 光学透镜色散", LiquidGlassEngine::Lens),
                    ("Classic · 经典毛玻璃", LiquidGlassEngine::Classic),
                ]
                .into_iter()
                .map(|(l, v)| DropdownOption {
                    label: l.into(),
                    selected: p.liquid_glass_engine == v,
                })
                .collect(),
                DropdownId::WeatherProvider => {
                    let lang = xz_core::UiLang::from_code(&self.config.general.language);
                    xz_core::WeatherProvider::ALL
                        .into_iter()
                        .map(|v| DropdownOption {
                            label: v.label(lang).into(),
                            selected: p.weather_provider == v,
                        })
                        .collect()
                }
                DropdownId::FontPreset => [
                    ("现代混排", FontPreset::ModernMix),
                    ("思源黑体", FontPreset::NotoSans),
                    ("系统雅黑", FontPreset::SystemClassic),
                    ("自定义字体", FontPreset::Custom),
                ]
                .into_iter()
                .map(|(l, v)| DropdownOption {
                    label: l.into(),
                    selected: p.font_preset == v,
                })
                .collect(),
                DropdownId::FontScale => [
                    ("标准 (100%)", (p.font_scale - 1.0).abs() < 0.04),
                    ("舒适 (110%)", (p.font_scale - 1.1).abs() < 0.04),
                    ("宽松 (120%)", p.font_scale >= 1.16),
                ]
                .into_iter()
                .map(|(l, s)| DropdownOption {
                    label: l.into(),
                    selected: s,
                })
                .collect(),
                DropdownId::IslandSizePreset => {
                    let cur = p.island_size_preset();
                    [
                        ("紧凑", IslandSizePreset::Compact),
                        ("标准", IslandSizePreset::Standard),
                        ("宽屏", IslandSizePreset::Wide),
                    ]
                    .into_iter()
                    .map(|(l, v)| DropdownOption {
                        label: l.into(),
                        selected: cur == v,
                    })
                    .collect()
                }
                DropdownId::GuardSensitivity => {
                    let cur = d.guard_sensitivity_preset(p.hover_delay_ms);
                    [
                        ("温和（强防误触）", GuardSensitivityPreset::Gentle),
                        ("标准", GuardSensitivityPreset::Standard),
                        ("灵敏", GuardSensitivityPreset::Snappy),
                    ]
                    .into_iter()
                    .map(|(l, v)| DropdownOption {
                        label: l.into(),
                        selected: cur == v,
                    })
                    .collect()
                }
                DropdownId::MediaVisualEffect => [
                    ("专辑轮廓", MediaVisualEffect::AlbumContour),
                    ("极光波浪", MediaVisualEffect::AuroraWave),
                    ("频谱律动", MediaVisualEffect::SpectrumBars),
                    ("同心声波", MediaVisualEffect::PulseRings),
                    ("丝绸光带", MediaVisualEffect::SilkRibbon),
                    ("极简静默", MediaVisualEffect::Minimal),
                ]
                .into_iter()
                .map(|(l, v)| DropdownOption {
                    label: l.into(),
                    selected: p.media_visual_effect == v,
                })
                .collect(),
                DropdownId::LyricTransitionMode => LYRIC_TRANSITION_DROPDOWN
                    .iter()
                    .map(|&(l, v)| DropdownOption {
                        label: l.into(),
                        selected: p.lyric_transition_mode == v,
                    })
                    .collect(),
                DropdownId::ClockTimezone => timezone_options_for_dropdown(&p.clock.timezone)
                    .into_iter()
                    .map(|(label, selected)| DropdownOption { label, selected })
                    .collect(),
                DropdownId::GeminiModelPreset => xz_bridges::gemini::GEMINI_PRESET_MODELS
                    .iter()
                    .map(|(id, label)| DropdownOption {
                        label: (*label).into(),
                        selected: self.config.ai.model == *id,
                    })
                    .collect(),
                DropdownId::ImapPreset => {
                    let cur_host = self.config.notifications.imap_host.trim();
                    let cur_port = self.config.notifications.imap_port;
                    let matched_any = IMAP_PRESETS.iter().any(|(_, h, port, _)| {
                        !h.is_empty() && h.eq_ignore_ascii_case(cur_host) && cur_port == *port
                    });
                    IMAP_PRESETS
                        .iter()
                        .map(|&(name, host, port, _)| {
                            let selected = if host.is_empty() {
                                !cur_host.is_empty() && !matched_any
                            } else {
                                host.eq_ignore_ascii_case(cur_host) && cur_port == port
                            };
                            let label = if host.is_empty() {
                                name.to_string()
                            } else {
                                format!("{name}（{host}）")
                            };
                            DropdownOption { label, selected }
                        })
                        .collect()
                }
                DropdownId::PhoneMessageMode => {
                    let lang = xz_core::UiLang::from_code(&self.config.general.language);
                    xz_core::PhoneMessageMode::ALL
                        .into_iter()
                        .map(|m| DropdownOption {
                            label: m.label(lang).to_owned(),
                            selected: self.config.notifications.phone_message_mode == m,
                        })
                        .collect()
                }
                DropdownId::NotifySoundPreset => {
                    let lang = xz_core::UiLang::from_code(&self.config.general.language);
                    xz_core::NotificationSoundPreset::ALL
                        .into_iter()
                        .map(|p| DropdownOption {
                            label: p.label(lang).to_owned(),
                            selected: self.config.notifications.sound_preset == p,
                        })
                        .collect()
                }
                DropdownId::UiLanguage => {
                    let cur = xz_core::UiLang::from_code(&self.config.general.language);
                    [
                        ("简体中文 (zh-CN)", xz_core::UiLang::ZhCn),
                        ("English (en-US)", xz_core::UiLang::EnUs),
                    ]
                    .into_iter()
                    .map(|(l, v)| DropdownOption {
                        label: l.into(),
                        selected: cur == v,
                    })
                    .collect()
                }
                DropdownId::MonitorStrategy => [
                    ("仅主显示器", MonitorStrategy::Primary),
                    ("跟随当前光标屏幕", MonitorStrategy::ActiveCursor),
                ]
                .into_iter()
                .map(|(l, v)| DropdownOption {
                    label: l.into(),
                    selected: d.monitor_strategy == v,
                })
                .collect(),
                DropdownId::FpsMode => {
                    let mut opts = vec![DropdownOption {
                        label: "智能自适应高刷".into(),
                        selected: matches!(perf.fps_mode, FpsMode::Auto),
                    }];
                    for fps in MANUAL_FPS_PRESETS {
                        opts.push(DropdownOption {
                            label: format!("锁定 {fps} FPS"),
                            selected: perf.fps_mode == FpsMode::Manual(fps),
                        });
                    }
                    opts
                }
                DropdownId::BackdropMaxFps => {
                    let cur = perf.backdrop_max_fps;
                    vec![
                        DropdownOption {
                            label: "30 FPS（极致省电）".into(),
                            selected: cur <= 40,
                        },
                        DropdownOption {
                            label: "60 FPS（丝滑均衡 · 推荐）".into(),
                            selected: (41..=80).contains(&cur),
                        },
                        DropdownOption {
                            label: "120 FPS（高刷原生）".into(),
                            selected: cur > 80,
                        },
                    ]
                }
                DropdownId::GpuPreference => {
                    let mut opts = vec![
                        DropdownOption {
                            label: "系统自动".into(),
                            selected: perf.gpu_preference == GpuPreference::Auto,
                        },
                        DropdownOption {
                            label: "优先核显（省电）".into(),
                            selected: perf.gpu_preference == GpuPreference::LowPower,
                        },
                        DropdownOption {
                            label: "优先独显（高性能）".into(),
                            selected: perf.gpu_preference == GpuPreference::HighPerformance,
                        },
                    ];
                    for a in &self.gpu_adapters {
                        opts.push(DropdownOption {
                            label: a.name.clone(),
                            selected: perf.gpu_preference == GpuPreference::AdapterLuid(a.luid),
                        });
                    }
                    opts
                }
            }
        }

        fn apply_slider(&mut self, sid: SliderId, rect: Rect, x: f32) {
            let track_l = rect.left + 8.0;
            let track_w = (rect.right - rect.left - 16.0).max(1.0);
            let n = ((x - track_l) / track_w).clamp(0.0, 1.0);
            apply_slider_normalized(&mut self.config, sid, n);
            self.config.sanitize();
            self.slider_dirty_at = Some(Instant::now());
        }

        fn trigger_marketplace_refresh(&mut self) {
            if self.marketplace_rx.is_some() {
                return;
            }
            self.marketplace_state = MarketplaceFetchState::Loading;
            let url = self.config.plugins.marketplace_url.clone();
            let (tx, rx) = mpsc::channel();
            self.marketplace_rx = Some(rx);
            let wake_hwnd = self.hwnd.0 as usize;
            std::thread::spawn(move || {
                let custom = (!url.trim().is_empty()).then_some(url.as_str());
                let res = fetch_marketplace_index(custom, Some(BUNDLED_MARKETPLACE_JSON));
                let _ = tx.send(res);
                let _ = unsafe {
                    PostMessageW(HWND(wake_hwnd as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                };
            });
        }

        fn handle_action(&mut self, action: Action, graphics: &mut Graphics) {
            let dark_mode = !self.theme().is_light;
            match action {
                Action::Minimize => unsafe {
                    let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                },
                Action::ToggleMaximize => unsafe {
                    let cmd = if IsZoomed(self.hwnd).as_bool() {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    };
                    let _ = ShowWindow(self.hwnd, cmd);
                },
                Action::Close => {
                    self.should_close = true;
                }
                Action::DismissStatusBanner => {
                    self.clear_banner();
                }
                Action::SelectTab(tab) => {
                    if self.active_tab != tab {
                        let prev_idx = self.active_tab.index();
                        let next_idx = tab.index();
                        self.tab_enter_dir = if next_idx >= prev_idx { 1.0 } else { -1.0 };
                        self.active_tab = tab;
                        let snap_motion = !self.motion_enabled();
                        sync_spring_channel(&mut self.nav_pill_y, next_idx as f32, snap_motion);
                        self.scroll = SpringChannel::new(0.0);
                        self.open_dropdown = None;
                        self.inline_editor = None;
                        self.inline_drawer_open = false;
                        self.inline_drawer_spring = SpringChannel::new(0.0);
                        if self.motion_enabled() {
                            self.tab_enter_spring.value = 0.0;
                            self.tab_enter_spring.velocity = 0.0;
                            self.tab_enter_spring.target = 1.0;
                        } else {
                            sync_spring_channel(&mut self.tab_enter_spring, 1.0, true);
                        }
                        if matches!(self.status_banner, Some((_, false))) {
                            self.clear_banner();
                        }
                        if tab == SettingsTab::Widgets {
                            self.refresh_open_widgets();
                            self.refresh_disk_caches(false);
                        } else if tab == SettingsTab::Island {
                            self.refresh_disk_caches(false);
                        } else if tab == SettingsTab::Notifications {
                            self.dnd_status = current_dnd_status();
                            self.last_dnd_probe = Instant::now();
                            self.ensure_lan_sms_qr();
                        }
                        if tab == SettingsTab::Plugins
                            && matches!(self.marketplace_state, MarketplaceFetchState::Idle)
                            && self.plugins_subtab == 1
                        {
                            self.trigger_marketplace_refresh();
                        }
                    }
                    self.memory_mb = xz_bridges::system::current_process_memory_mb();
                }
                Action::SetCoreTheme(family) => {
                    self.system_light = windows_prefers_light_theme();
                    let tone = self.config.personalization.settings_liquid_tone;
                    self.config
                        .personalization
                        .apply_unified_theme(family, tone);
                    self.active_backdrop_until = Some(Instant::now() + Duration::from_millis(500));
                    self.persist(graphics);
                }
                Action::SetUnifiedTone(tone) => {
                    self.system_light = windows_prefers_light_theme();
                    let fam = self.config.personalization.settings_ui_theme.core_family();
                    self.config.personalization.apply_unified_theme(fam, tone);
                    self.active_backdrop_until = Some(Instant::now() + Duration::from_millis(500));
                    self.persist(graphics);
                }
                Action::SetPureBlackVariant(mode) => {
                    self.config.personalization.theme_mode = mode;
                    self.persist(graphics);
                }
                Action::ToggleSyncTheme => {
                    let v = !self.config.personalization.sync_theme_with_island;
                    self.config.personalization.sync_theme_with_island = v;
                    if v {
                        let fam = self.config.personalization.settings_ui_theme.core_family();
                        let tone = self.config.personalization.settings_liquid_tone;
                        self.config.personalization.apply_island_theme(fam, tone);
                    }
                    self.persist(graphics);
                }
                Action::SetIslandCoreTheme(fam) => {
                    let tone = self.config.personalization.island_tone();
                    self.config.personalization.apply_island_theme(fam, tone);
                    self.persist(graphics);
                }
                Action::SetIslandTone(tone) => {
                    let fam = self.config.personalization.island_core_family();
                    self.config.personalization.apply_island_theme(fam, tone);
                    self.persist(graphics);
                }
                Action::ToggleAdvMaterial => {
                    self.adv_material_open = !self.adv_material_open;
                    self.adv_material_spring.target = if self.adv_material_open { 1.0 } else { 0.0 };
                }
                Action::OpenDropdown(id, anchor) => {
                    if self.open_dropdown.as_ref().is_some_and(|d| d.id == id) {
                        self.open_dropdown = None;
                    } else {
                        let options = self.build_dropdown_options(id);
                        let active_idx = options.iter().position(|o| o.selected);
                        self.open_dropdown = Some(OpenDropdownState {
                            id,
                            anchor,
                            options,
                            scroll: 0.0,
                            active_idx,
                        });
                        self.dropdown_spring.value = 0.0;
                        self.dropdown_spring.velocity = 0.0;
                        self.dropdown_spring.target = 1.0;
                    }
                }
                Action::SelectDropdownOption(id, idx) => {
                    self.open_dropdown = None;
                    match id {
                        DropdownId::MaterialClarity => {
                            let preset = match idx {
                                0 => MaterialClarityPreset::Light,
                                2 => MaterialClarityPreset::Rich,
                                _ => MaterialClarityPreset::Balanced,
                            };
                            self.config
                                .personalization
                                .apply_material_clarity_preset(preset);
                        }
                        DropdownId::LiquidGlassEngine => {
                            self.config.personalization.liquid_glass_engine = match idx {
                                1 => LiquidGlassEngine::Liquid,
                                2 => LiquidGlassEngine::Glisse,
                                3 => LiquidGlassEngine::Lens,
                                4 => LiquidGlassEngine::Classic,
                                _ => LiquidGlassEngine::Crystal,
                            };
                        }
                        DropdownId::WeatherProvider => {
                            if let Some(&prov) = xz_core::WeatherProvider::ALL.get(idx) {
                                self.config.personalization.weather_provider = prov;
                            }
                        }
                        DropdownId::FontPreset => {
                            self.config.personalization.font_preset = match idx {
                                1 => FontPreset::NotoSans,
                                2 => FontPreset::SystemClassic,
                                3 => FontPreset::Custom,
                                _ => FontPreset::ModernMix,
                            };
                        }
                        DropdownId::FontScale => {
                            self.config.personalization.font_scale = match idx {
                                1 => 1.1,
                                2 => 1.2,
                                _ => 1.0,
                            };
                        }
                        DropdownId::IslandSizePreset => {
                            let preset = match idx {
                                0 => IslandSizePreset::Compact,
                                2 => IslandSizePreset::Wide,
                                _ => IslandSizePreset::Standard,
                            };
                            self.config.personalization.apply_island_size_preset(preset);
                        }
                        DropdownId::GuardSensitivity => {
                            let preset = match idx {
                                0 => GuardSensitivityPreset::Gentle,
                                2 => GuardSensitivityPreset::Snappy,
                                _ => GuardSensitivityPreset::Standard,
                            };
                            self.config.display.apply_guard_sensitivity_preset(
                                &mut self.config.personalization,
                                preset,
                            );
                        }
                        DropdownId::MediaVisualEffect => {
                            self.config.personalization.media_visual_effect = match idx {
                                1 => MediaVisualEffect::AuroraWave,
                                2 => MediaVisualEffect::SpectrumBars,
                                3 => MediaVisualEffect::PulseRings,
                                4 => MediaVisualEffect::SilkRibbon,
                                5 => MediaVisualEffect::Minimal,
                                _ => MediaVisualEffect::AlbumContour,
                            };
                        }
                        DropdownId::LyricTransitionMode => {
                            self.config.personalization.lyric_transition_mode =
                                lyric_transition_from_dropdown_idx(idx);
                        }
                        DropdownId::ClockTimezone => {
                            if let Some(&(label, mins)) = TIMEZONE_PRESETS.get(idx) {
                                self.config.personalization.clock.timezone = match mins {
                                    None => ClockTimezone::System,
                                    Some(minutes) => ClockTimezone::UtcOffset {
                                        minutes,
                                        label: label.to_string(),
                                    },
                                };
                            }
                        }
                        DropdownId::GeminiModelPreset => {
                            if let Some(&(model_id, _)) =
                                xz_bridges::gemini::GEMINI_PRESET_MODELS.get(idx)
                            {
                                self.config.ai.model = model_id.to_owned();
                                self.status_banner =
                                    Some((format!("已切换 Gemini 模型：{model_id}"), true));
                            }
                        }
                        DropdownId::ImapPreset => {
                            if let Some(&(name, host, port, hint)) = IMAP_PRESETS.get(idx) {
                                if host.is_empty() {
                                    self.open_inline_editor(InlineEditField::ImapHost);
                                } else {
                                    self.config.notifications.imap_host = host.to_string();
                                    self.config.notifications.imap_port = port;
                                    self.status_banner =
                                        Some((format!("已应用 {name}（{host}:{port}）· {hint}"), true));
                                }
                            }
                        }
                        DropdownId::PhoneMessageMode => {
                            if let Some(&mode) = xz_core::PhoneMessageMode::ALL.get(idx) {
                                self.config.notifications.phone_message_mode = mode;
                            }
                        }
                        DropdownId::NotifySoundPreset => {
                            if let Some(&preset) = xz_core::NotificationSoundPreset::ALL.get(idx) {
                                self.config.notifications.sound_preset = preset;
                            }
                        }
                        DropdownId::UiLanguage => {
                            self.config.general.language = if idx == 1 {
                                "en-US".to_owned()
                            } else {
                                "zh-CN".to_owned()
                            };
                        }
                        DropdownId::MonitorStrategy => {
                            self.config.display.monitor_strategy = if idx == 1 {
                                MonitorStrategy::ActiveCursor
                            } else {
                                MonitorStrategy::Primary
                            };
                        }
                        DropdownId::FpsMode => {
                            self.config.performance.fps_mode = if idx == 0 {
                                FpsMode::Auto
                            } else {
                                MANUAL_FPS_PRESETS
                                    .get(idx - 1)
                                    .copied()
                                    .map(FpsMode::Manual)
                                    .unwrap_or(FpsMode::Auto)
                            };
                        }
                        DropdownId::BackdropMaxFps => {
                            self.config.performance.backdrop_max_fps = match idx {
                                0 => 30,
                                2 => 120,
                                _ => 60,
                            };
                        }
                        DropdownId::GpuPreference => {
                            self.config.performance.gpu_preference = match idx {
                                0 => GpuPreference::Auto,
                                1 => GpuPreference::LowPower,
                                2 => GpuPreference::HighPerformance,
                                n => self
                                    .gpu_adapters
                                    .get(n - 3)
                                    .map(|a| GpuPreference::AdapterLuid(a.luid))
                                    .unwrap_or(GpuPreference::Auto),
                            };
                        }
                    }
                    self.persist(graphics);
                }
                Action::ToggleWallpaperDynamicColor => {
                    self.config.personalization.liuli_dynamic_color =
                        !self.config.personalization.liuli_dynamic_color;
                    self.persist(graphics);
                }
                Action::RefreshWallpaperPalette => {
                    self.wallpaper_palette = sample_current_wallpaper();
                    self.status_banner = Some((
                        format!("已刷新桌面壁纸主色 #{:06X}", self.wallpaper_palette.source_rgb),
                        true,
                    ));
                    self.persist(graphics);
                }
                Action::ToggleBoldText => {
                    self.config.personalization.bold_text = !self.config.personalization.bold_text;
                    self.persist(graphics);
                }
                Action::PromptCustomFont => {
                    if let Some(val) = prompt_text_dialog(
                        self.hwnd,
                        "自定义字体名称",
                        "请输入 Windows 已安装字体家族名称（如 MiSans / DengXian / Microsoft YaHei UI）：",
                        &self.config.personalization.custom_font_family,
                        false,
                        dark_mode,
                    ) {
                        self.config.personalization.custom_font_family = val.trim().to_string();
                        self.config.personalization.font_preset = FontPreset::Custom;
                        self.persist(graphics);
                        self.status_banner = Some(("已应用自定义字体配置".into(), true));
                    }
                }
                Action::ResetPersonalization => {
                    reset_appearance_personalization(&mut self.config.personalization);
                    self.persist(graphics);
                    self.set_banner("已恢复推荐材质与排版默认参数（保留时钟、歌词与微模块配置）", true);
                }
                Action::ToggleGlassGlint => {
                    self.config.personalization.glass_specular_glint =
                        !self.config.personalization.glass_specular_glint;
                    self.persist(graphics);
                }
                Action::ToggleUltraClearLensGlass => {
                    let next = !self.config.personalization.ultra_clear_lens_glass;
                    self.config.personalization.ultra_clear_lens_glass = next;
                    self.active_backdrop_until = Some(Instant::now() + Duration::from_millis(550));
                    self.persist(graphics);
                    if next {
                        self.set_banner(
                            "已开启「超透凸镜折射玻璃」实验模式（全局即时生效，关闭即恢复原引擎）",
                            true,
                        );
                    } else {
                        self.set_banner("已关闭「超透凸镜折射玻璃」，已恢复原液态玻璃光学引擎", true);
                    }
                }
                Action::SetIslandStyle(s) => {
                    self.config.personalization.island_style = s;
                    self.persist(graphics);
                }
                Action::ToggleBrowserGuard => {
                    self.config.display.browser_smart_guard =
                        !self.config.display.browser_smart_guard;
                    self.persist(graphics);
                }
                Action::ToggleHideFullscreen => {
                    self.config.display.hide_in_fullscreen =
                        !self.config.display.hide_in_fullscreen;
                    self.persist(graphics);
                }
                Action::ToggleClickThrough => {
                    self.config.display.click_through_when_dormant =
                        !self.config.display.click_through_when_dormant;
                    self.persist(graphics);
                }
                Action::TogglePeekPinned => {
                    self.config.personalization.peek_pinned =
                        !self.config.personalization.peek_pinned;
                    self.persist(graphics);
                }
                Action::ToggleWheelResize => {
                    self.config.personalization.wheel_resize_island =
                        !self.config.personalization.wheel_resize_island;
                    self.persist(graphics);
                }
                Action::ToggleLiquidMotion => {
                    self.config.personalization.enable_liquid_motion =
                        !self.config.personalization.enable_liquid_motion;
                    self.persist(graphics);
                }
                Action::ToggleWheelCycle => {
                    self.config.personalization.enable_wheel_cycle =
                        !self.config.personalization.enable_wheel_cycle;
                    self.persist(graphics);
                }
                Action::TogglePeekActivity => {
                    self.config.personalization.peek_on_activity =
                        !self.config.personalization.peek_on_activity;
                    self.persist(graphics);
                }
                Action::ToggleSmartLyrics => {
                    self.config.personalization.smart_immersive_lyrics =
                        !self.config.personalization.smart_immersive_lyrics;
                    self.persist(graphics);
                }
                Action::ToggleLyricTransition => {
                    self.config.personalization.enable_lyric_transition =
                        !self.config.personalization.enable_lyric_transition;
                    self.persist(graphics);
                }
                Action::ToggleFluidAmbientGlow => {
                    self.config.personalization.enable_fluid_ambient_glow =
                        !self.config.personalization.enable_fluid_ambient_glow;
                    self.persist(graphics);
                }
                Action::ToggleOnlineLyrics => {
                    self.config.personalization.enable_online_lyrics =
                        !self.config.personalization.enable_online_lyrics;
                    self.persist(graphics);
                }
                Action::ToggleLyricTranslation => {
                    self.config.personalization.show_lyric_translation =
                        !self.config.personalization.show_lyric_translation;
                    self.persist(graphics);
                }
                Action::ToggleSimplifiedLyrics => {
                    self.config.personalization.force_simplified_chinese_lyrics =
                        !self.config.personalization.force_simplified_chinese_lyrics;
                    self.persist(graphics);
                }
                Action::ToggleDesktopLyrics => {
                    let next = !self.config.personalization.enable_desktop_lyrics;
                    self.config.personalization.enable_desktop_lyrics = next;
                    self.persist(graphics);
                    let _ = xz_render::dispatch_builtin_widget_command(
                        if next { "SHOW" } else { "HIDE" },
                        "builtin.desktop_lyrics",
                    );
                    if next {
                        if !self
                            .open_widget_ids
                            .iter()
                            .any(|w| w == "builtin.desktop_lyrics")
                        {
                            self.open_widget_ids
                                .push("builtin.desktop_lyrics".to_owned());
                        }
                    } else {
                        self.open_widget_ids
                            .retain(|w| w != "builtin.desktop_lyrics");
                    }
                    self.pending_widget_ops.insert(
                        "builtin.desktop_lyrics".to_owned(),
                        (next, Instant::now() + Duration::from_millis(800)),
                    );
                }
                Action::ToggleDesktopLyricsLocked => {
                    self.config.personalization.desktop_lyrics_locked =
                        !self.config.personalization.desktop_lyrics_locked;
                    self.persist(graphics);
                }
                Action::StepLyricOffset(delta) => {
                    self.config.personalization.lyric_offset_ms =
                        (self.config.personalization.lyric_offset_ms + delta).clamp(-5000, 5000);
                    self.persist(graphics);
                }
                Action::ResetLyricOffset => {
                    self.config.personalization.lyric_offset_ms = 0;
                    self.persist(graphics);
                }
                Action::TogglePeekModule(kind) => {
                    // 先合并磁盘最新 peek_bar 与 island_style，防止覆盖岛内拖拽排序或把胶囊形态回滚成刘海
                    let disk = load_config();
                    self.config.personalization.island_style = disk.personalization.island_style;
                    self.config.personalization.peek_bar = disk.personalization.peek_bar;
                    let enabled_count = self
                        .config
                        .personalization
                        .peek_bar
                        .items
                        .iter()
                        .filter(|it| it.enabled && it.kind != xz_core::PeekModuleKind::Pomodoro)
                        .count();
                    let target_enabled = self
                        .config
                        .personalization
                        .peek_bar
                        .items
                        .iter()
                        .find(|it| it.kind == kind)
                        .is_some_and(|it| it.enabled);
                    if target_enabled && enabled_count <= 1 {
                        self.set_banner("至少保留 1 个胶囊微模块，避免灵动岛空白", false);
                        return;
                    }
                    if let Some(it) = self
                        .config
                        .personalization
                        .peek_bar
                        .items
                        .iter_mut()
                        .find(|it| it.kind == kind)
                    {
                        it.enabled = !it.enabled;
                    }
                    self.persist(graphics);
                }
                Action::ResetPeekBar => {
                    self.config.personalization.peek_bar = Default::default();
                    self.persist(graphics);
                    self.status_banner = Some(("已恢复默认微模块排布".into(), true));
                }
                Action::ResetModuleProportions => {
                    self.config.personalization.home_layout = Default::default();
                    self.persist(graphics);
                }
                Action::ToggleClock24h => {
                    self.config.personalization.clock.use_24h =
                        !self.config.personalization.clock.use_24h;
                    self.persist(graphics);
                }
                Action::ToggleClockSeconds => {
                    self.config.personalization.clock.show_seconds =
                        !self.config.personalization.clock.show_seconds;
                    self.persist(graphics);
                }
                Action::ToggleClockTzTag => {
                    self.config.personalization.clock.show_tz_tag =
                        !self.config.personalization.clock.show_tz_tag;
                    self.persist(graphics);
                }
                Action::ToggleWorkbenchTab => {
                    self.config.toolbox.enable_workbench_tab =
                        !self.config.toolbox.enable_workbench_tab;
                    self.persist(graphics);
                }
                Action::ToggleFileShelf => {
                    self.config.toolbox.enable_file_shelf = !self.config.toolbox.enable_file_shelf;
                    self.persist(graphics);
                }
                Action::ToggleShelfAutoRemove => {
                    self.config.toolbox.auto_remove_shelf_after_drag =
                        !self.config.toolbox.auto_remove_shelf_after_drag;
                    self.persist(graphics);
                }
                Action::ToggleDesktopLyricsTransparent => {
                    self.config.personalization.desktop_lyrics_transparent =
                        !self.config.personalization.desktop_lyrics_transparent;
                    self.persist(graphics);
                }
                Action::ToggleDesktopLyricsKaraoke => {
                    self.config.personalization.desktop_lyrics_karaoke =
                        !self.config.personalization.desktop_lyrics_karaoke;
                    self.persist(graphics);
                }
                Action::ToggleBrowserCc => {
                    self.config.browser_cc.enabled = !self.config.browser_cc.enabled;
                    self.persist(graphics);
                }
                Action::ToggleBrowserCcShowOnIsland => {
                    self.config.browser_cc.show_on_island = !self.config.browser_cc.show_on_island;
                    self.persist(graphics);
                }
                Action::ToggleBrowserCcAutoPop => {
                    self.config.browser_cc.auto_pop_dormant_notch =
                        !self.config.browser_cc.auto_pop_dormant_notch;
                    self.persist(graphics);
                }
                Action::ToggleBrowserCcUiaFallback => {
                    self.config.browser_cc.enable_uia_fallback =
                        !self.config.browser_cc.enable_uia_fallback;
                    self.persist(graphics);
                }
                Action::ToggleBrowserCcLiveCaptionsFallback => {
                    self.config.browser_cc.enable_live_captions_fallback =
                        !self.config.browser_cc.enable_live_captions_fallback;
                    self.persist(graphics);
                }
                Action::ToggleBrowserCcHidePageCaptions => {
                    self.config.browser_cc.hide_page_captions =
                        !self.config.browser_cc.hide_page_captions;
                    self.persist(graphics);
                }
                Action::StartBrowserCcPairing => match xz_core::open_cc_pair_window(60) {
                    Ok(secs) => {
                        let _ = xz_bridges::browser_cc::ensure_bridge_token();
                        self.cc_pair_remaining_secs = secs;
                        self.status_banner = Some((
                            format!(
                                "已开启 {secs} 秒扩展配对窗口：请在 Chrome / Edge 扩展弹窗点击「一键自动配对」"
                            ),
                            true,
                        ));
                    }
                    Err(e) => {
                        self.status_banner = Some((format!("开启配对窗口失败：{e}"), false));
                    }
                },
                Action::OpenBrowserCcFolder => {
                    let dir = xz_core::browser_companion_dir();
                    if dir.exists() {
                        let _ = xz_bridges::shell_launch::open_target_detached(
                            &dir.to_string_lossy(),
                        );
                        self.status_banner = Some((
                            "已打开浏览器伴侣扩展目录，请在扩展页开启开发者模式后加载".into(),
                            true,
                        ));
                    } else {
                        self.status_banner = Some((
                            format!("未找到扩展目录：{}", dir.display()),
                            false,
                        ));
                    }
                }
                Action::CopyBrowserCcToken => {
                    let token = xz_bridges::browser_cc::ensure_bridge_token();
                    let _ = write_clipboard_text(&token);
                    self.status_banner = Some((
                        "已复制 CC 字幕伴侣扩展本地认证令牌（127.0.0.1）".into(),
                        true,
                    ));
                }
                Action::ToggleGeminiEnabled => {
                    self.config.ai.enabled = !self.config.ai.enabled;
                    if !self.config.ai.enabled {
                        let _ = xz_render::dispatch_builtin_widget_command(
                            "CLOSE",
                            "builtin.gemini_chat",
                        );
                        self.open_widget_ids.retain(|w| w != "builtin.gemini_chat");
                    }
                    self.persist(graphics);
                    self.status_banner = Some((
                        if self.config.ai.enabled {
                            "已启用 Gemini AI 对话助手".into()
                        } else {
                            "已关闭 Gemini AI 对话助手（已隐藏 AI 页签与悬浮窗）".into()
                        },
                        true,
                    ));
                }
                Action::TestGeminiConnection => {
                    let ai_cfg = self.config.ai.clone();
                    self.spawn_bg_op("正在测试 Gemini 连接与密钥…", move || {
                        match xz_bridges::gemini::test_connection(&ai_cfg) {
                            Ok(msg) => BgOpOutcome::Banner(msg, true),
                            Err(err) => BgOpOutcome::Banner(format!("连接测试失败：{err}"), false),
                        }
                    });
                }
                Action::ToggleScratchpad => {
                    self.config.toolbox.enable_scratchpad = !self.config.toolbox.enable_scratchpad;
                    self.persist(graphics);
                }
                Action::ToggleTransientHud => {
                    self.config.toolbox.enable_transient_hud =
                        !self.config.toolbox.enable_transient_hud;
                    self.persist(graphics);
                }
                Action::TogglePrivacyDots => {
                    self.config.toolbox.enable_privacy_dots =
                        !self.config.toolbox.enable_privacy_dots;
                    self.persist(graphics);
                }
                Action::ToggleOtpDetect => {
                    self.config.toolbox.enable_otp_detect = !self.config.toolbox.enable_otp_detect;
                    self.persist(graphics);
                }
                Action::ToggleBluetoothBattery => {
                    self.config.toolbox.enable_bluetooth_battery =
                        !self.config.toolbox.enable_bluetooth_battery;
                    self.persist(graphics);
                }
                Action::PromptAddNote => {
                    if let Some(txt) = prompt_text_dialog(
                        self.hwnd,
                        "新增速记便签",
                        "请输入便签内容（同步显示于灵动岛与桌面便笺悬浮窗）：",
                        "",
                        false,
                        dark_mode,
                    ) {
                        let trimmed = txt.trim();
                        if !trimmed.is_empty() {
                            let now = unix_time_ms();
                            self.notes.insert(
                                0,
                                QuickNote {
                                    id: format!("n-{now}"),
                                    text: trimmed.to_string(),
                                    done: false,
                                    created_ms: now,
                                },
                            );
                            self.notes.truncate(NOTES_LIMIT);
                            let _ = save_notes(&self.notes);
                            broadcast_reload_config();
                            self.status_banner = Some(("已添加速记便签".into(), true));
                        }
                    }
                }
                Action::RemoveNote(idx) => {
                    if idx < self.notes.len() {
                        self.notes.remove(idx);
                        let _ = save_notes(&self.notes);
                        broadcast_reload_config();
                    }
                }
                Action::ToggleAdvIsland => {
                    self.adv_island_open = !self.adv_island_open;
                    self.adv_island_spring.target = if self.adv_island_open { 1.0 } else { 0.0 };
                }
                Action::ToggleWidgetWindow(id) => {
                    let is_builtin =
                        id.starts_with("builtin.") || id == "com.xzisland.mac_dock";
                    let mapped_id = if id == "com.xzisland.mac_dock" {
                        xz_render::MAC_DOCK_WIDGET_ID.to_owned()
                    } else {
                        id.clone()
                    };
                    let friendly = widget_display_title(&mapped_id)
                        .or_else(|| {
                            self.plugins
                                .iter()
                                .find(|p| p.manifest.id == mapped_id)
                                .map(|p| p.manifest.name.as_str())
                        })
                        .unwrap_or(mapped_id.as_str())
                        .to_owned();
                    let currently_open = self.open_widget_ids.iter().any(|w| w == &mapped_id);
                    if is_builtin {
                        let ok = xz_render::dispatch_builtin_widget_command("TOGGLE", &mapped_id);
                        if ok {
                            let next_open = !currently_open;
                            if mapped_id == "builtin.desktop_lyrics" {
                                self.config.personalization.enable_desktop_lyrics = next_open;
                                self.persist(graphics);
                            }
                            self.pending_widget_ops.insert(
                                mapped_id.clone(),
                                (next_open, Instant::now() + Duration::from_millis(800)),
                            );
                            if next_open {
                                if !self.open_widget_ids.iter().any(|w| w == &mapped_id) {
                                    self.open_widget_ids.push(mapped_id.clone());
                                }
                                self.set_banner(format!("已显示「{friendly}」"), true);
                            } else {
                                self.open_widget_ids.retain(|w| w != &mapped_id);
                                self.set_banner(format!("已隐藏「{friendly}」"), true);
                            }
                        } else {
                            self.set_banner(format!("调度「{friendly}」失败"), false);
                        }
                    } else {
                        let suffix = format!("[{id}]");
                        if currently_open {
                            let _ = close_window_by_suffix(&suffix);
                            self.pending_widget_ops.insert(
                                id.clone(),
                                (false, Instant::now() + Duration::from_millis(1250)),
                            );
                            self.open_widget_ids.retain(|w| w != &id);
                            self.set_banner(format!("已隐藏「{friendly}」"), true);
                        } else if let Ok(exe) = std::env::current_exe() {
                            match std::process::Command::new(exe)
                                .args(["--widget", id.as_str()])
                                .spawn()
                            {
                                Ok(_) => {
                                    self.pending_widget_ops.insert(
                                        id.clone(),
                                        (true, Instant::now() + Duration::from_millis(1250)),
                                    );
                                    if !self.open_widget_ids.iter().any(|w| w == &id) {
                                        self.open_widget_ids.push(id.clone());
                                    }
                                    self.set_banner(format!("已显示「{friendly}」"), true);
                                }
                                Err(e) => {
                                    self.set_banner(format!("启动「{friendly}」失败：{e}"), false);
                                }
                            }
                        }
                    }
                    self.last_widget_probe = Instant::now();
                }
                Action::WidgetCycleTheme(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.theme = match wc.theme {
                        WidgetTheme::LiquidGlassDark => WidgetTheme::LiquidGlassLight,
                        WidgetTheme::LiquidGlassLight => WidgetTheme::FrostedSplit,
                        WidgetTheme::FrostedSplit => WidgetTheme::ObsidianMinimal,
                        WidgetTheme::ObsidianMinimal => WidgetTheme::PureBlackGlass,
                        WidgetTheme::PureBlackGlass => WidgetTheme::LiquidGlassDark,
                    };
                    if let Err(e) = save_widget_config(&wc) {
                        self.set_banner(format!("保存小组件配置失败：{e}"), false);
                    } else {
                        self.widget_configs.insert(id, wc);
                        broadcast_reload_config();
                    }
                }
                Action::WidgetToggleTopmost(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.always_on_top = !wc.always_on_top;
                    if let Err(e) = save_widget_config(&wc) {
                        self.set_banner(format!("保存置顶状态失败：{e}"), false);
                    } else {
                        self.widget_configs.insert(id, wc);
                        broadcast_reload_config();
                    }
                }
                Action::WidgetToggleAutoStart(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.auto_start = !wc.auto_start;
                    if let Err(e) = save_widget_config(&wc) {
                        self.set_banner(format!("保存自启状态失败：{e}"), false);
                    } else {
                        self.widget_configs.insert(id, wc);
                        broadcast_reload_config();
                    }
                }
                Action::WidgetToggleGridSnap(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.grid_snap = !wc.grid_snap;
                    if let Err(e) = save_widget_config(&wc) {
                        self.set_banner(format!("保存对齐设置失败：{e}"), false);
                    } else {
                        self.widget_configs.insert(id, wc);
                        broadcast_reload_config();
                    }
                }
                Action::SetWidgetFilter(idx) => {
                    self.widget_filter = idx;
                    self.expanded_widget_id = None;
                    sync_spring_channel(&mut self.widget_drawer_spring, 0.0, true);
                    self.sync_segments(false);
                    self.scroll.target = 0.0;
                }
                Action::ToggleWidgetExpand(id) => {
                    if self.expanded_widget_id.as_deref() == Some(id.as_str()) {
                        self.expanded_widget_id = None;
                        sync_spring_channel(&mut self.widget_drawer_spring, 0.0, true);
                    } else {
                        self.expanded_widget_id = Some(id);
                        if self.motion_enabled() {
                            self.widget_drawer_spring.value = 0.0;
                            self.widget_drawer_spring.velocity = 0.0;
                            self.widget_drawer_spring.target = 1.0;
                        } else {
                            sync_spring_channel(&mut self.widget_drawer_spring, 1.0, true);
                        }
                    }
                }
                Action::WidgetToggleCompactStyle(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.compact_style = !wc.compact_style;
                    if let Err(e) = save_widget_config(&wc) {
                        self.set_banner(format!("保存样式失败：{e}"), false);
                    } else {
                        self.widget_configs.insert(id, wc);
                        broadcast_reload_config();
                    }
                }
                Action::WidgetEditCity(id) => {
                    let mut wc = load_widget_config(&id);
                    let cur = wc.city.clone().unwrap_or_default();
                    if let Some(txt) = prompt_text_dialog(
                        self.hwnd,
                        "设置天气与日照城市",
                        "请输入城市名（如 上海、北京、重庆、Tokyo；留空则恢复自动 IP 定位）：",
                        &cur,
                        false,
                        dark_mode,
                    ) {
                        let trimmed = txt.trim().to_owned();
                        wc.city = (!trimmed.is_empty()).then_some(trimmed);
                        if let Err(e) = save_widget_config(&wc) {
                            self.set_banner(format!("保存城市配置失败：{e}"), false);
                        } else {
                            let banner = match &wc.city {
                                Some(c) => format!("已更新城市为：{c}"),
                                None => "已恢复自动 IP 定位".into(),
                            };
                            self.widget_configs.insert(id, wc);
                            broadcast_reload_config();
                            self.set_banner(banner, true);
                        }
                    }
                }
                Action::WidgetResetLayout(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.x = None;
                    wc.y = None;
                    wc.width = None;
                    wc.height = None;
                    if let Err(e) = save_widget_config(&wc) {
                        self.set_banner(format!("重置位置失败：{e}"), false);
                    } else {
                        let friendly = widget_display_title(&id).unwrap_or(&id).to_owned();
                        self.widget_configs.insert(id, wc);
                        broadcast_reload_config();
                        self.set_banner(format!("已重置「{friendly}」默认位置与尺寸"), true);
                    }
                }
                Action::WidgetPickFolder(id) => {
                    if let Some(dir) = pick_folder_dialog(self.hwnd, "选择文件收纳盒映射目录") {
                        let mut wc = load_widget_config(&id);
                        wc.folder_path = Some(dir.clone());
                        if let Err(e) = save_widget_config(&wc) {
                            self.set_banner(format!("保存映射目录失败：{e}"), false);
                        } else {
                            self.widget_configs.insert(id, wc);
                            broadcast_reload_config();
                            self.set_banner(format!("已更新目录：{dir}"), true);
                        }
                    }
                }
                Action::ToggleNotifyWpnDb => {
                    self.config.notifications.enable_wpn_db =
                        !self.config.notifications.enable_wpn_db;
                    self.persist(graphics);
                }
                Action::ToggleNotifyUiaChat => {
                    self.config.notifications.enable_uia_chat =
                        !self.config.notifications.enable_uia_chat;
                    self.persist(graphics);
                }
                Action::ToggleNotifyQq => {
                    self.config.notifications.enable_qq = !self.config.notifications.enable_qq;
                    self.persist(graphics);
                }
                Action::ToggleNotifyWechat => {
                    self.config.notifications.enable_wechat =
                        !self.config.notifications.enable_wechat;
                    self.persist(graphics);
                }
                Action::ToggleNotifyEmailToast => {
                    self.config.notifications.enable_email_toast =
                        !self.config.notifications.enable_email_toast;
                    self.persist(graphics);
                }
                Action::ToggleNotifyPhoneLink => {
                    self.config.notifications.enable_phone_link =
                        !self.config.notifications.enable_phone_link;
                    self.persist(graphics);
                }
                Action::ToggleSuppressSystemToasts => {
                    let next = !self.config.notifications.suppress_system_toasts;
                    self.config.notifications.suppress_system_toasts = next;
                    let status = xz_bridges::dnd::set_managed_dnd(next);
                    self.persist(graphics);
                    self.status_banner = Some((
                        match status {
                            xz_bridges::dnd::DndStatus::ActiveManaged => {
                                "已开启系统勿扰接管（退出 XzIsland 时自动还原）".into()
                            }
                            xz_bridges::dnd::DndStatus::Inactive => {
                                "已关闭接管并还原系统通知设置".into()
                            }
                            xz_bridges::dnd::DndStatus::Unsupported => {
                                "当前 Windows 版本不支持自动勿扰 WNF 接口".into()
                            }
                        },
                        status != xz_bridges::dnd::DndStatus::Unsupported,
                    ));
                }
                Action::ToggleInterceptToastWindows => {
                    self.config.notifications.intercept_toast_windows =
                        !self.config.notifications.intercept_toast_windows;
                    self.persist(graphics);
                }
                Action::ToggleSuppressChatPopups => {
                    self.config.notifications.suppress_chat_popups =
                        !self.config.notifications.suppress_chat_popups;
                    self.persist(graphics);
                }
                Action::ToggleNotifySound => {
                    self.config.notifications.sound_enabled =
                        !self.config.notifications.sound_enabled;
                    self.persist(graphics);
                }
                Action::ToggleNotifySoundDiff => {
                    self.config.notifications.sound_differentiate_kinds =
                        !self.config.notifications.sound_differentiate_kinds;
                    self.persist(graphics);
                }
                Action::PreviewNotifySound => {
                    let n = &self.config.notifications;
                    xz_bridges::sound::play_preview_sound(
                        xz_bridges::notifications::map_sound_preset(n.sound_preset),
                        xz_bridges::sound::NoticeSoundKind::Chat,
                        n.sound_differentiate_kinds,
                        f32::from(n.sound_volume_percent) / 100.0,
                        &n.sound_custom_wav_path,
                    );
                }
                Action::StepHealthCheckSecs(delta) => {
                    let cur = self.config.notifications.health_check_interval_secs as i32;
                    let next = cur + i32::from(delta);
                    self.config.notifications.health_check_interval_secs =
                        if next > 120 { 10 } else { next.clamp(10, 120) as u16 };
                    self.persist(graphics);
                }
                Action::ToggleUiLanguage => {
                    let cur = xz_core::UiLang::from_code(&self.config.general.language);
                    self.config.general.language = cur.toggle().code().to_owned();
                    self.persist(graphics);
                }
                Action::ToggleNotifyAutoCopyOtp => {
                    self.config.notifications.auto_copy_otp =
                        !self.config.notifications.auto_copy_otp;
                    self.persist(graphics);
                }
                Action::ToggleLanSms => {
                    self.config.notifications.lan_sms_enabled =
                        !self.config.notifications.lan_sms_enabled;
                    self.persist(graphics);
                }
                Action::ToggleLanSmsUdpDiscovery => {
                    self.config.notifications.lan_sms_udp_discovery =
                        !self.config.notifications.lan_sms_udp_discovery;
                    self.persist(graphics);
                }
                Action::ToggleBtSms => {
                    self.config.notifications.bt_sms_enabled =
                        !self.config.notifications.bt_sms_enabled;
                    self.persist(graphics);
                }
                Action::ToggleRelaySms => {
                    self.config.notifications.relay_sms_enabled =
                        !self.config.notifications.relay_sms_enabled;
                    if !self.config.notifications.relay_sms_enabled
                        && self
                            .inline_editor
                            .as_ref()
                            .is_some_and(|e| e.field == InlineEditField::RelaySmsUrl)
                    {
                        self.close_inline_editor();
                    }
                    self.persist(graphics);
                }
                Action::TestRelaySms => {
                    let url = self.config.notifications.relay_sms_url.trim().to_string();
                    if url.is_empty() {
                        self.status_banner = Some(("请先填写自定义 HTTPS 中继地址".into(), false));
                    } else {
                        let token = self.lan_sms_token.clone();
                        self.spawn_bg_op("正在测试云端中继连通性…", move || {
                            match test_relay_connection(&url, &token) {
                                Ok(msg) => BgOpOutcome::Banner(format!("中继连接成功：{msg}"), true),
                                Err(e) => BgOpOutcome::Banner(format!("中继测试失败：{e}"), false),
                            }
                        });
                    }
                }
                Action::ToggleInlineEdit(field) => {
                    self.open_dropdown = None;
                    self.open_inline_editor(field);
                }
                Action::FocusInlineInput => {
                    if let Some(ed) = self.inline_editor.as_mut() {
                        let chars: Vec<char> = ed.value.chars().collect();
                        let display: Vec<char> = if ed.is_password && !ed.reveal_password {
                            vec!['•'; chars.len()]
                        } else {
                            chars
                        };
                        let text_font = if ed.is_password && !ed.reveal_password {
                            Font::Small
                        } else {
                            Font::Mono
                        };
                        let start = ed.visible_start.get().min(display.len());
                        let rel_x = (self.pointer.0 - ed.text_left_dp.get()).max(0.0);
                        let mut best_idx = start;
                        let mut best_dist = rel_x;
                        let mut prefix = String::new();
                        for (offset, ch) in display[start..].iter().enumerate() {
                            prefix.push(*ch);
                            let w = graphics.measure_text_width(&prefix, text_font);
                            let dist = (w - rel_x).abs();
                            if dist <= best_dist {
                                best_dist = dist;
                                best_idx = start + offset + 1;
                            }
                        }
                        ed.cursor = best_idx.min(display.len());
                    }
                }
                Action::CommitInlineEdit => {
                    self.commit_inline_editor(graphics);
                }
                Action::CancelInlineEdit => {
                    self.close_inline_editor();
                }
                Action::ToggleInlinePasswordReveal => {
                    if let Some(ed) = self.inline_editor.as_mut() {
                        ed.reveal_password = !ed.reveal_password;
                    }
                }
                Action::RotateLanSmsToken => match rotate_lan_sms_token() {
                    Ok(tok) => {
                        self.lan_sms_token = tok;
                        self.ensure_lan_sms_qr();
                        broadcast_reload_config();
                        self.status_banner = Some(("已轮换局域网短信安全令牌".into(), true));
                    }
                    Err(e) => self.status_banner = Some((format!("轮换失败：{e}"), false)),
                },
                Action::CopyLanSmsTemplate(_) => {
                    let tpl = format!(
                        "POST http://{}:{}/v1/sms\nHeader: X-XzIsland-Token: {}\nBody JSON: {{\"sender\":\"短信\",\"body\":\"你的验证码是 123456\"}}",
                        self.lan_sms_ip,
                        self.config.notifications.lan_sms_port,
                        self.lan_sms_token
                    );
                    let _ = write_clipboard_text(tpl);
                    self.status_banner = Some(("已复制快捷指令请求模板到剪贴板".into(), true));
                }
                Action::SendTestLanSms => {
                    let port = self.config.notifications.lan_sms_port;
                    let token = self.lan_sms_token.clone();
                    self.spawn_bg_op("正在发送本机测试短信…", move || {
                        match send_local_test_sms(port, &token) {
                            Ok(msg) => BgOpOutcome::Banner(format!("已发送测试短信：{msg}"), true),
                            Err(e) => BgOpOutcome::Banner(format!("发送失败：{e}"), false),
                        }
                    });
                }
                Action::AllowLanSmsFirewall => {
                    let port = self.config.notifications.lan_sms_port;
                    self.spawn_bg_op("正在放行 Windows 防火墙端口…", move || {
                        match ensure_lan_sms_firewall_rule(port) {
                            Ok(msg) => BgOpOutcome::Banner(msg, true),
                            Err(e) => BgOpOutcome::Banner(
                                format!("放行防火墙端口 {port} 失败：{e}"),
                                false,
                            ),
                        }
                    });
                }
                Action::ToggleImap => {
                    self.config.notifications.imap_enabled =
                        !self.config.notifications.imap_enabled;
                    if !self.config.notifications.imap_enabled {
                        self.close_inline_editor();
                    }
                    self.persist(graphics);
                }
                Action::ApplyImapPreset(host, port) => {
                    self.config.notifications.imap_host = host.to_string();
                    self.config.notifications.imap_port = port;
                    self.persist(graphics);
                }
                Action::TestImap => {
                    let host = self.config.notifications.imap_host.clone();
                    let port = self.config.notifications.imap_port;
                    let user = self.config.notifications.imap_user.clone();
                    match load_imap_password() {
                        Some(pass) => {
                            self.spawn_bg_op("正在测试 IMAP 邮箱连接…", move || {
                                match test_imap_connection(&host, port, &user, &pass) {
                                    Ok(info) => {
                                        BgOpOutcome::Banner(format!("IMAP 连接成功：{info}"), true)
                                    }
                                    Err(e) => {
                                        BgOpOutcome::Banner(format!("IMAP 连接失败：{e}"), false)
                                    }
                                }
                            });
                        }
                        None => self.status_banner = Some(("请先设置邮箱授权码".into(), false)),
                    }
                }
                Action::SetPluginsSubTab(tab) => {
                    self.plugins_subtab = tab;
                    self.sync_segments(false);
                    self.scroll = SpringChannel::new(0.0);
                    if tab == 1 && matches!(self.marketplace_state, MarketplaceFetchState::Idle) {
                        self.trigger_marketplace_refresh();
                    }
                }
                Action::ReloadPlugins => {
                    self.plugins = load_external_plugins(&self.config.plugins);
                    broadcast_reload_config();
                    self.status_banner = Some((format!("已热重载 {} 个外部插件", self.plugins.len()), true));
                }
                Action::ImportLocalPluginFolder => {
                    if let Some(dir) = pick_folder_dialog(self.hwnd, "选择本地插件目录（含 plugin.toml）") {
                        let dst = plugins_dir();
                        self.spawn_bg_op("正在校验并导入本地插件…", move || {
                            BgOpOutcome::ImportedPlugin(
                                import_local_plugin_dir(std::path::Path::new(&dir), &dst)
                                    .map(Box::new),
                            )
                        });
                    }
                }
                Action::OpenPluginsFolder => {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(plugins_dir())
                        .spawn();
                }
                Action::TogglePluginEnabled(id) => {
                    let list = &mut self.config.plugins.disabled_plugin_ids;
                    if let Some(pos) = list.iter().position(|x| x == &id) {
                        list.remove(pos);
                    } else {
                        list.push(id);
                    }
                    self.plugins = load_external_plugins(&self.config.plugins);
                    self.persist(graphics);
                }
                Action::UninstallPlugin(id) => match uninstall_plugin_by_id(&id, &plugins_dir()) {
                    Ok(()) => {
                        self.plugins = load_external_plugins(&self.config.plugins);
                        broadcast_reload_config();
                        self.status_banner = Some((format!("已卸载插件 {id}"), true));
                    }
                    Err(e) => self.status_banner = Some((format!("卸载失败：{e}"), false)),
                },
                Action::RefreshMarketplace => self.trigger_marketplace_refresh(),
                Action::PromptMarketplaceSearch => {
                    if let Some(q) = prompt_text_dialog(
                        self.hwnd,
                        "搜索插件市场",
                        "输入关键词筛选开源市场插件（留空显示全部）：",
                        &self.marketplace_query,
                        false,
                        dark_mode,
                    ) {
                        self.marketplace_query = q;
                        if matches!(self.marketplace_state, MarketplaceFetchState::Idle) {
                            self.trigger_marketplace_refresh();
                        }
                    }
                }
                Action::InstallMarketplacePlugin(id) => {
                    if self.marketplace_op_rx.is_some() {
                        return;
                    }
                    let plugin = match &self.marketplace_state {
                        MarketplaceFetchState::Loaded { index, .. } => {
                            index.plugins.iter().find(|p| p.id == id).cloned()
                        }
                        _ => None,
                    };
                    if let Some(pl) = plugin {
                        let (tx, rx) = mpsc::channel();
                        self.marketplace_op_rx = Some(rx);
                        self.installing_plugin_id = Some(id.clone());
                        let murl = self.config.plugins.marketplace_url.clone();
                        let pdir = plugins_dir();
                        let wake_hwnd = self.hwnd.0 as usize;
                        std::thread::spawn(move || {
                            let custom = (!murl.trim().is_empty()).then_some(murl.as_str());
                            let res = install_marketplace_plugin(&pl, custom, &pdir, None);
                            let _ = tx.send((id, res));
                            let _ = unsafe {
                                PostMessageW(
                                    HWND(wake_hwnd as *mut _),
                                    WM_NULL,
                                    WPARAM(0),
                                    LPARAM(0),
                                )
                            };
                        });
                    }
                }
                Action::ToggleAutostart => {
                    let next = !self.autostart;
                    match set_autostart(next) {
                        Ok(()) => {
                            self.autostart = next;
                            self.config.general.launch_on_startup = next;
                            self.persist(graphics);
                            self.status_banner = Some(("开机自启设置已更新".into(), true));
                        }
                        Err(e) => self.status_banner = Some((format!("写入自启失败：{e}"), false)),
                    }
                }
                Action::ToggleAppRegistration => {
                    if self.app_registered {
                        match unregister_windows_app() {
                            Ok(()) => {
                                self.app_registered = false;
                                self.status_banner = Some((
                                    "已取消 Windows 注册表登记与开始菜单快捷方式".into(),
                                    true,
                                ));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("取消登记失败：{e}"), false));
                            }
                        }
                    } else if let Ok(exe) = std::env::current_exe() {
                        match register_windows_app(&exe, env!("CARGO_PKG_VERSION")) {
                            Ok(()) => {
                                self.app_registered = true;
                                self.status_banner = Some((
                                    "已登记为 Windows 正式应用（控制面板与开始菜单立即可见）"
                                        .into(),
                                    true,
                                ));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("登记注册表失败：{e}"), false));
                            }
                        }
                    }
                }
                Action::ToggleIslandVisible => {
                    self.config.general.island_visible = !self.config.general.island_visible;
                    self.persist(graphics);
                }
                Action::ToggleZeroFpsSleep => {
                    self.config.performance.dormant_zero_fps_sleep =
                        !self.config.performance.dormant_zero_fps_sleep;
                    self.persist(graphics);
                }
                Action::ToggleBatteryThrottle => {
                    self.config.performance.battery_saver_throttle =
                        !self.config.performance.battery_saver_throttle;
                    self.persist(graphics);
                }
                Action::ToggleFullscreenPause => {
                    self.config.performance.fullscreen_pause =
                        !self.config.performance.fullscreen_pause;
                    self.persist(graphics);
                }
                Action::TogglePauseOccludedWidgets => {
                    self.config.performance.pause_occluded_widgets =
                        !self.config.performance.pause_occluded_widgets;
                    self.persist(graphics);
                }
                Action::TogglePerfOverlay => {
                    self.config.performance.show_perf_overlay =
                        !self.config.performance.show_perf_overlay;
                    self.persist(graphics);
                }
                Action::CheckUpdates => {
                    if self.update_rx.is_some() {
                        return;
                    }
                    self.update_state = UpdateCheckState::Checking;
                    let (tx, rx) = mpsc::channel();
                    self.update_rx = Some(rx);
                    let wake_hwnd = self.hwnd.0 as usize;
                    std::thread::spawn(move || {
                        let _ = tx.send(check_github_release(
                            env!("CARGO_PKG_VERSION"),
                            GITHUB_REPO,
                        ));
                        let _ = unsafe {
                            PostMessageW(HWND(wake_hwnd as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                        };
                    });
                }
                Action::OpenPublicUrl(raw) => match validate_public_https_url(&raw) {
                    Ok(safe) => {
                        let _ = std::process::Command::new("rundll32.exe")
                            .args(["url.dll,FileProtocolHandler", &safe])
                            .spawn();
                    }
                    Err(e) => self.status_banner = Some((format!("已拦截不安全链接：{e}"), false)),
                },
                Action::OpenDataFolder => {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(app_data_dir())
                        .spawn();
                }
                Action::ExportProfileBundle => {
                    if let Some(dest) = pick_save_toml_dialog(
                        self.hwnd,
                        "导出 XzIsland 整包配置备份",
                        "xzisland-profile-backup.toml",
                    ) {
                        match export_profile_bundle(std::path::Path::new(&dest)) {
                            Ok(count) => {
                                self.status_banner = Some((
                                    format!("已导出 {count} 份配置文件至 {dest}"),
                                    true,
                                ));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("导出配置失败：{e}"), false));
                            }
                        }
                    }
                }
                Action::ImportProfileBundle => {
                    if let Some(src) =
                        pick_open_toml_dialog(self.hwnd, "选择 XzIsland 配置备份文件")
                    {
                        match import_profile_bundle(std::path::Path::new(&src)) {
                            Ok(count) => {
                                self.config = load_config();
                                self.last_saved_config = self.config.clone();
                                self.notes = load_notes();
                                self.plugins = load_external_plugins(&self.config.plugins);
                                self.autostart = get_autostart();
                                self.maybe_rebuild_fonts(graphics);
                                self.sync_toggles(false);
                                self.refresh_disk_caches(true);
                                self.ensure_lan_sms_qr();
                                broadcast_reload_config();
                                self.set_banner(
                                    format!("已导入 {count} 份配置并热重载生效"),
                                    true,
                                );
                            }
                            Err(e) => {
                                self.set_banner(format!("导入配置失败：{e}"), false);
                            }
                        }
                    }
                }
                Action::CopyAiContext => {
                    let payload = serde_json::json!({
                        "app": "XzIsland Native",
                        "version": env!("CARGO_PKG_VERSION"),
                        "renderer": "Win32 + DirectComposition + Direct2D/DirectWrite + HLSL",
                        "paths": {
                            "app_root": app_root_dir(),
                            "plugins_dir": plugins_dir(),
                            "data_dir": app_data_dir(),
                            "ai_dir": ai_dir(),
                            "config_path": config_path(),
                        },
                    });
                    let out = serde_json::to_string_pretty(&payload).unwrap_or_default();
                    let _ = write_clipboard_text(out);
                    self.status_banner = Some(("已复制 AI 上手上下文 JSON 到剪贴板".into(), true));
                }
                Action::Slider(_) => {}
            }
        }

        fn render(
            &mut self,
            graphics: &mut Graphics,
            win_w: f32,
            win_h: f32,
            scale: f32,
            dt: f32,
        ) -> windows::core::Result<()> {
            let mut t = self.theme();
            self.cached_is_liquid = t.is_liquid;
            if self.status_banner.is_some() && self.status_banner_at.is_none() {
                self.status_banner_at = Some(Instant::now());
            }
            self.hits.clear();

            // 1. 左侧 208px 真实 120-240Hz GPU 实时桌面磨砂 / HLSL 液态玻璃折射
            let mut wr = RECT::default();
            unsafe {
                let _ = GetWindowRect(self.hwnd, &mut wr);
            }
            let phys_w = (win_w * scale).round() as i32;
            let phys_h = (win_h * scale).round() as i32;
            let sidebar_px = (SIDEBAR_W * scale).round();
            let maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
            let right_rect = Rect::xywh(SIDEBAR_W, 0.0, (win_w - SIDEBAR_W).max(1.0), win_h);
            let right_sig = {
                let mut h = DefaultHasher::new();
                (
                    phys_w,
                    phys_h,
                    scale.to_bits(),
                    maximized,
                    self.active_tab as u8,
                    self.right_cache_epoch,
                    self.scroll.value.to_bits(),
                    self.is_right_animating(),
                )
                    .hash(&mut h);
                let minute_bucket = if self.active_tab == SettingsTab::Widgets {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() / 60)
                        .unwrap_or(0)
                } else {
                    0
                };
                let cc_sig = if self.active_tab == SettingsTab::Island {
                    (
                        self.browser_cc.updated_ms,
                        self.cc_pair_remaining_secs,
                        self.browser_cc.active,
                    )
                } else {
                    (0, 0, false)
                };
                (
                    self.dragging_slider.is_some(),
                    self.dragging_scrollbar.is_some(),
                    self.scrollbar_hovered,
                    self.open_dropdown.as_ref().map(|d| d.id as u8),
                    self.inline_drawer_open,
                    self.config.personalization.settings_ui_theme as u8,
                    self.config.personalization.settings_liquid_tone as u8,
                    self.system_light,
                )
                    .hash(&mut h);
                (
                    self.hovered
                        .as_ref()
                        .filter(|a| !is_sidebar_only_action(a))
                        .map(std::mem::discriminant),
                    self.pressed
                        .as_ref()
                        .filter(|a| !is_sidebar_only_action(a))
                        .map(std::mem::discriminant),
                    self.status_banner.as_ref().map(|(m, ok)| (m.as_str(), *ok)),
                    self.banner_spring.value.to_bits(),
                    self.expanded_widget_id.as_deref(),
                    self.widget_drawer_spring.value.to_bits(),
                    self.slider_drag_spring.value.to_bits(),
                    minute_bucket,
                    cc_sig,
                )
                    .hash(&mut h);
                h.finish()
            };
            let mut right_cached_ready =
                graphics.has_cached_ui_layer(right_sig) && !self.cached_right_hits.is_empty();
            if !right_cached_ready {
                if let Ok(true) = graphics.begin_ui_cache_record() {
                    let mut right_hits = Vec::with_capacity(64);
                    self.paint_right_pane(
                        graphics,
                        &t,
                        win_w,
                        win_h,
                        scale,
                        maximized,
                        right_rect,
                        &mut right_hits,
                    );
                    graphics.end_ui_cache_record(right_sig)?;
                    self.cached_right_hits = right_hits;
                    right_cached_ready = true;
                }
            }
            // 精准采集左侧栏 208px 背后真实桌面亮度，避免被右侧实体工作区背景均值稀释
            let sidebar_phys = [
                wr.left,
                wr.top,
                wr.left + sidebar_px as i32,
                wr.top + phys_h,
            ];

            let bezel_dp = if t.is_liquid { 9.0 } else { 0.0 };
            // 将液态玻璃 SDF 右缘延伸至纯实体右栏下方遮挡，保持左/顶/底外缘柔和折射且右侧直切无亮条
            let right_bleed_px = if t.is_liquid {
                (bezel_dp * scale + 6.0).ceil()
            } else {
                0.0
            };
            let params = |t: &NativeTheme| LiquidGlassParams {
                bounds_px: [0.0, 0.0, sidebar_px + right_bleed_px, phys_h as f32],
                widget_screen_pos_px: [wr.left, wr.top],
                dpi_scale: scale,
                corner_radius_px: 0.0,
                ear_radius_px: 0.0,
                shape_mode: 0,
                top_offset_px: 0.0,
                blur_strength: t.sidebar_blur_sigma,
                saturation: t.sidebar_saturation,
                ior: t.sidebar_ior,
                dispersion: t.sidebar_dispersion,
                bezel_width_dp: bezel_dp,
                tint_rgba: t.sidebar_tint.arr(),
                rim_top_rgba: t.sidebar_rim_top.arr(),
                rim_bottom_rgba: t.sidebar_rim_bottom.arr(),
                shadow_alpha: 0.0,
                adaptive_light: 0.54,
                pointer_px: [self.pointer.0 * scale, self.pointer.1 * scale],
                glint_strength: if t.is_liquid && self.config.personalization.glass_specular_glint {
                    0.18
                } else {
                    0.0
                },
                live_blend: 1.0,
                engine: self.config.personalization.effective_liquid_glass_engine(),
                ..Default::default()
            };

            let gpu_fb =
                graphics.render_gpu_liquid_glass(sidebar_phys, self.can_capture, dt, params(&t));
            let sidebar_adaptive = if let Some(fb) = gpu_fb {
                // 实时追踪左侧栏背后真实桌面亮度 + 4×4 RGB 色度并当帧更新文字极性（零帧滞后）
                if !self.sidebar_luma_ready {
                    self.sidebar_luma = fb.luminance.clamp(0.0, 1.0);
                    self.sidebar_luma_grid = fb.luma_grid;
                    self.sidebar_rgb_grid = fb.rgb_grid;
                    self.sidebar_luma_ready = true;
                } else {
                    self.sidebar_luma += (fb.luminance.clamp(0.0, 1.0) - self.sidebar_luma) * 0.38;
                    for (dst, &src) in self.sidebar_luma_grid.iter_mut().zip(fb.luma_grid.iter()) {
                        *dst = (*dst + (src - *dst) * 0.38).clamp(0.0, 1.0);
                    }
                    for (dst, &src) in self.sidebar_rgb_grid.iter_mut().zip(fb.rgb_grid.iter()) {
                        for ch in 0..3 {
                            dst[ch] = (dst[ch] + (src[ch] - dst[ch]) * 0.38).clamp(0.0, 1.0);
                        }
                    }
                }
                let next_dark_ink =
                    NativeTheme::resolve_sidebar_dark_ink(self.sidebar_luma, self.sidebar_dark_ink);
                let changed = next_dark_ink != self.sidebar_dark_ink;
                self.sidebar_dark_ink = next_dark_ink;
                t = self.theme();
                if changed {
                    // The first pass sampled luminance with the old tint. Update only the
                    // glass before drawing text, without advancing the blend a second time.
                    let _ = graphics.render_gpu_liquid_glass(
                        sidebar_phys,
                        self.can_capture,
                        0.0,
                        params(&t),
                    );
                }
                graphics.begin_over_gpu();
                graphics.set_adaptive_text_context(Some(
                    AdaptiveTextContext::new(
                        Rect::xywh(0.0, 0.0, SIDEBAR_W, win_h),
                        self.sidebar_luma_grid,
                        self.sidebar_dark_ink,
                    )
                    .with_rgb_and_tint(self.sidebar_rgb_grid, t.sidebar_tint.arr()),
                ));
                true
            } else {
                graphics.begin();
                graphics.set_adaptive_text_context(None);
                graphics.fill_rect(
                    Rect::xywh(0.0, 0.0, SIDEBAR_W, win_h),
                    t.sidebar_tint.with_alpha(0.94).d2d(),
                );
                false
            };

            // 2. 左侧 208px 极简导航栏（对标 NTQQ 参考图：纯净间距、细线图标、柔和圆角选中胶囊）
            let nav_top = 34.0;
            let nav_row_h = 38.0;
            let nav_gap = 6.0;
            let nav_x = 12.0;
            let nav_w = SIDEBAR_W - 24.0;

            // 弹簧滑动高亮胶囊
            let pill_y = nav_top + self.nav_pill_y.value * (nav_row_h + nav_gap);
            let pill_rect = Rect::xywh(nav_x, pill_y, nav_w, nav_row_h);
            graphics.rounded(pill_rect, 8.0, t.nav_active_fill.d2d());
            if t.nav_active_border.a > 0.01 {
                graphics.border_width(pill_rect, 8.0, 1.0, t.nav_active_border.d2d());
            }

            for (i, tab) in SettingsTab::ALL.into_iter().enumerate() {
                let ry = nav_top + i as f32 * (nav_row_h + nav_gap);
                let r = Rect::xywh(nav_x, ry, nav_w, nav_row_h);
                let act = Action::SelectTab(tab);
                let active = self.active_tab == tab;
                if !active && self.hovered.as_ref() == Some(&act) {
                    graphics.rounded(r, 8.0, t.nav_hover_fill.d2d());
                }
                let ink = if active {
                    t.nav_text_active
                } else {
                    t.nav_text_inactive
                };
                let ui_lang = xz_core::UiLang::from_code(&self.config.general.language);
                let icon_cx = r.left + 20.0;
                let icon_cy = ry + nav_row_h * 0.5;
                if sidebar_adaptive {
                    let icon_rect = Rect::xywh(icon_cx - 9.0, icon_cy - 9.0, 18.0, 18.0);
                    if let Some((adapted_fill, halo_opt)) =
                        graphics.adaptive_ink_for_rect(icon_rect, ink.d2d())
                    {
                        if let Some(h) = halo_opt {
                            draw_nav_icon(
                                graphics,
                                tab,
                                icon_cx,
                                icon_cy + 0.9,
                                Rgba {
                                    r: h.r,
                                    g: h.g,
                                    b: h.b,
                                    a: h.a,
                                },
                            );
                        }
                        draw_nav_icon(
                            graphics,
                            tab,
                            icon_cx,
                            icon_cy,
                            Rgba {
                                r: adapted_fill.r,
                                g: adapted_fill.g,
                                b: adapted_fill.b,
                                a: adapted_fill.a,
                            },
                        );
                    } else {
                        draw_nav_icon(graphics, tab, icon_cx, icon_cy, ink);
                    }
                } else {
                    if t.nav_text_shadow.a > 0.01 {
                        draw_nav_icon(graphics, tab, icon_cx, icon_cy + 1.0, t.nav_text_shadow);
                        graphics.text(
                            tab.title_for(ui_lang),
                            Rect::xywh(r.left + 38.0, ry + 1.0, nav_w - 46.0, nav_row_h),
                            Font::Ui,
                            t.nav_text_shadow.d2d(),
                            false,
                        );
                    }
                    draw_nav_icon(graphics, tab, icon_cx, icon_cy, ink);
                }
                graphics.text(
                    tab.title_for(ui_lang),
                    Rect::xywh(r.left + 38.0, ry, nav_w - 46.0, nav_row_h),
                    Font::Ui,
                    ink.d2d(),
                    false,
                );
                self.hits.push(HitBox {
                    rect: r,
                    action: act,
                    overlay: false,
                });
            }

            // 左侧导航栏底部常驻极简版本号（自适应背景亮暗，点击直达「系统与关于」）
            let ver_rect = Rect::xywh(nav_x, (win_h - 38.0).max(nav_top + 280.0), nav_w, 26.0);
            let ver_act = Action::SelectTab(SettingsTab::System);
            let ver_hovered = self.hovered.as_ref() == Some(&ver_act)
                && ver_rect.contains(self.pointer.0, self.pointer.1);
            if ver_hovered {
                graphics.rounded(ver_rect, 7.0, t.nav_hover_fill.d2d());
            }
            let ver_ink = if ver_hovered {
                t.nav_text_active
            } else {
                t.nav_text_inactive
                    .with_alpha((t.nav_text_inactive.a * 0.86).clamp(0.70, 0.92))
            };
            let ver_label = format!("XzIsland  v{}", env!("CARGO_PKG_VERSION"));
            if !sidebar_adaptive && t.nav_text_shadow.a > 0.01 {
                graphics.text(
                    &ver_label,
                    Rect::xywh(
                        ver_rect.left + 12.0,
                        ver_rect.top + 1.0,
                        nav_w - 24.0,
                        ver_rect.bottom - ver_rect.top,
                    ),
                    Font::MicroMono,
                    t.nav_text_shadow.d2d(),
                    false,
                );
            }
            graphics.text(
                &ver_label,
                Rect::xywh(
                    ver_rect.left + 12.0,
                    ver_rect.top,
                    nav_w - 24.0,
                    ver_rect.bottom - ver_rect.top,
                ),
                Font::MicroMono,
                ver_ink.d2d(),
                false,
            );
            self.hits.push(HitBox {
                rect: ver_rect,
                action: ver_act,
                overlay: false,
            });
            graphics.set_adaptive_text_context(None);

            // 3. 右侧全高无缝直切纯实体工作区（动态壁纸仅刷左栏时直接 1 次 GPU DrawBitmap 命中缓存，零 DirectWrite 重排）
            if right_cached_ready && graphics.draw_cached_ui_subrect(right_rect) {
                self.hits.extend(self.cached_right_hits.iter().cloned());
            } else {
                let mut right_hits = Vec::with_capacity(64);
                self.paint_right_pane(
                    graphics,
                    &t,
                    win_w,
                    win_h,
                    scale,
                    maximized,
                    right_rect,
                    &mut right_hits,
                );
                self.hits.extend(right_hits);
            }

            // 5. 顶层浮动下拉菜单（不透明实体弹窗保持 ClearType 高锐度，之后再切回 Grayscale）
            if let Some(popup) = &self.open_dropdown {
                graphics.set_text_antialias_cleartype(true);
                let _ = draw_dropdown_popup(
                    graphics,
                    &t,
                    popup,
                    self.dropdown_spring.value,
                    win_h,
                    self.hovered.as_ref(),
                    &mut self.hits,
                );
                graphics.set_text_antialias_cleartype(false);
            }

            graphics.present()
        }

        #[allow(clippy::too_many_arguments)]
        fn paint_right_pane(
            &mut self,
            graphics: &Graphics,
            t: &NativeTheme,
            win_w: f32,
            win_h: f32,
            scale: f32,
            maximized: bool,
            right_rect: Rect,
            out_hits: &mut Vec<HitBox>,
        ) {
            graphics.fill_rect(right_rect, t.canvas_bg.d2d());
            graphics.line(
                (SIDEBAR_W, 0.0),
                (SIDEBAR_W, win_h),
                1.0,
                t.sidebar_divider.d2d(),
            );

            // 右上角极简三键（— □ ×）
            draw_caption_buttons(
                graphics,
                t,
                win_w,
                maximized,
                self.hovered.as_ref(),
                out_hits,
            );

            // 右侧为不透明纯实体区域：开启 ClearType 提升 100%-125% DPI 小字锐度，绘制后切回 Grayscale
            graphics.set_text_antialias_cleartype(true);
            let ui_lang = xz_core::UiLang::from_code(&self.config.general.language);
            let (content_x, content_w) = compute_right_content_layout(win_w);
            graphics.text(
                self.active_tab.title_for(ui_lang),
                Rect::xywh(content_x, 26.0, (content_w - 86.0).max(160.0), 34.0),
                Font::PageTitle,
                t.text_primary.d2d(),
                false,
            );
            let lang_w = 58.0;
            let lang_x = (win_w - 134.0 - lang_w).max(content_x + 150.0);
            let lang_pill = Rect::xywh(lang_x, 5.0, lang_w, 24.0);
            let lang_hov = self.hovered.as_ref() == Some(&Action::ToggleUiLanguage);
            let lang_pre = self.pressed.as_ref() == Some(&Action::ToggleUiLanguage);
            graphics.rounded(
                lang_pill,
                12.0,
                if lang_pre {
                    t.pressed_overlay.d2d()
                } else if lang_hov {
                    t.control_hover_bg.d2d()
                } else {
                    t.control_bg.d2d()
                },
            );
            graphics.border_width(lang_pill, 12.0, 1.0, t.control_border.d2d());
            graphics.text(
                if ui_lang.is_en() { "EN/中" } else { "中/EN" },
                lang_pill,
                Font::MicroMono,
                t.text_primary.d2d(),
                true,
            );
            out_hits.push(HitBox {
                rect: lang_pill,
                action: Action::ToggleUiLanguage,
                overlay: false,
            });
            let header_line_alpha = (self.scroll.value / 14.0).clamp(0.0, 1.0);
            if header_line_alpha > 0.01 {
                graphics.line(
                    (SIDEBAR_W, HEADER_H - 1.0),
                    (win_w, HEADER_H - 1.0),
                    1.0,
                    t.row_divider
                        .with_alpha(t.row_divider.a * header_line_alpha)
                        .d2d(),
                );
            }

            // 4. 正文滚动区（带垂直边缘渐变模糊 with_vertical_fade_clip）
            let view_rect = Rect::xywh(
                SIDEBAR_W,
                HEADER_H,
                win_w - SIDEBAR_W,
                (win_h - HEADER_H).max(40.0),
            );
            self.last_view_rect = view_rect;
            let top_fade = if self.scroll.value > 2.0 { 20.0 } else { 0.0 };
            let bot_fade = if self.max_scroll > 2.0 && self.scroll.value < self.max_scroll - 2.0 {
                26.0
            } else {
                0.0
            };

            let page_ctx = PageCtx {
                config: &self.config,
                autostart: self.autostart,
                app_registered: self.app_registered,
                system_light: self.system_light,
                wallpaper_palette: &self.wallpaper_palette,
                gpu_adapters: &self.gpu_adapters,
                plugins: &self.plugins,
                notes: &self.notes,
                memory_mb: self.memory_mb,
                adv_material_open: self.adv_material_open,
                adv_material_t: self.adv_material_spring.value,
                adv_island_open: self.adv_island_open,
                adv_island_t: self.adv_island_spring.value,
                inline_drawer_t: self.inline_drawer_spring.value,
                tab_enter_t: self.tab_enter_spring.value,
                tab_enter_dir: self.tab_enter_dir,
                widget_drawer_t: self.widget_drawer_spring.value,
                slider_drag_t: self.slider_drag_spring.value,
                banner_t: self.banner_spring.value,
                plugins_subtab: self.plugins_subtab,
                widget_filter: self.widget_filter,
                expanded_widget_id: self.expanded_widget_id.as_deref(),
                marketplace_query: &self.marketplace_query,
                marketplace_state: &self.marketplace_state,
                installing_plugin_id: self.installing_plugin_id.as_deref(),
                update_state: &self.update_state,
                lan_sms_token: &self.lan_sms_token,
                lan_sms_ip: &self.lan_sms_ip,
                lan_sms_candidates: &self.lan_sms_candidates,
                tailscale_ip: self.tailscale_ip.as_deref(),
                imap_has_password: self.imap_has_password,
                gemini_has_key: self.gemini_has_key,
                cached_weather: &self.cached_weather,
                browser_cc: &self.browser_cc,
                cc_pair_remaining_secs: self.cc_pair_remaining_secs,
                lan_sms_qr: self.lan_sms_qr_cache.as_ref().map(|(_, qr)| qr),
                widget_configs: &self.widget_configs,
                toggle_progress: &self.toggle_springs,
                segment_progress: &self.segment_springs,
                hovered: self.hovered.as_ref(),
                pressed: self.pressed.as_ref(),
                dragging_slider: self.dragging_slider.map(|(sid, _)| sid),
                view_rect,
                dnd_status: self.dnd_status,
                companion_dir_text: &self.companion_dir_text,
                data_dir_text: &self.data_dir_text,
                open_dropdown: self.open_dropdown.as_ref(),
                inline_editor: self.inline_editor.as_ref(),
                open_widget_ids: &self.open_widget_ids,
                status_banner: self.status_banner.as_ref(),
            };

            let mut total_h = 0.0;
            let mut page_hits = Vec::with_capacity(64);
            let enter_alpha = self.tab_enter_spring.value.clamp(0.0, 1.0);
            graphics.with_vertical_fade_clip(view_rect, top_fade, bot_fade, || {
                if enter_alpha < 0.99 {
                    graphics.fade_layer(view_rect, enter_alpha);
                }
                total_h = draw_active_page(
                    graphics,
                    t,
                    self.active_tab,
                    &page_ctx,
                    content_x,
                    HEADER_H + 14.0,
                    content_w,
                    self.scroll.value,
                    &mut page_hits,
                );
                if enter_alpha < 0.99 {
                    graphics.pop();
                }
            });
            for mut h in page_hits {
                h.rect.top = h.rect.top.max(view_rect.top);
                h.rect.bottom = h.rect.bottom.min(view_rect.bottom);
                if h.rect.bottom > h.rect.top {
                    out_hits.push(h);
                }
            }

            if let Some(ed) = self
                .inline_editor
                .as_ref()
                .filter(|_| self.inline_drawer_open)
            {
                let ax = (ed.text_left_dp.get() * scale).round() as i32;
                let ay = (ed.text_bottom_dp.get() * scale).round() as i32;
                INLINE_IME_ANCHOR.set((ax, ay));
            } else {
                INLINE_IME_ANCHOR.set((0, 0));
            }

            let view_h = (view_rect.bottom - view_rect.top).max(1.0);
            self.last_total_h = total_h;
            self.max_scroll = (total_h - view_h).max(0.0);
            self.scroll.target = self.scroll.target.clamp(0.0, self.max_scroll);
            self.scroll.value = self.scroll.value.clamp(0.0, self.max_scroll);

            if self.max_scroll > 1.0 {
                let ratio = (view_h / total_h.max(view_h)).clamp(0.08, 1.0);
                let thumb_h = (view_h * ratio).max(32.0);
                let track_span = (view_h - thumb_h - 12.0).max(0.0);
                let frac = self.scroll.value / self.max_scroll;
                let ty = view_rect.top + 6.0 + frac * track_span;
                let active_sb = self.scrollbar_hovered || self.dragging_scrollbar.is_some();
                let bar_w = if active_sb { 7.0 } else { 4.0 };
                let bar_x = win_w - bar_w - 4.0;
                let bar_alpha = if self.dragging_scrollbar.is_some() {
                    0.68
                } else if self.scrollbar_hovered {
                    0.52
                } else {
                    0.30
                };
                graphics.rounded(
                    Rect::xywh(bar_x, ty, bar_w, thumb_h),
                    bar_w * 0.5,
                    t.text_muted.with_alpha(bar_alpha).d2d(),
                );
                self.scrollbar_rect = Rect::xywh(win_w - 16.0, ty - 4.0, 16.0, thumb_h + 8.0);
            } else {
                self.scrollbar_rect = Rect::xywh(0.0, 0.0, 0.0, 0.0);
            }
            graphics.set_text_antialias_cleartype(false);
        }
    }

    fn monitor_refresh_hz(hwnd: HWND) -> u32 {
        unsafe {
            let mut dm = windows::Win32::Graphics::Gdi::DEVMODEW {
                dmSize: size_of::<windows::Win32::Graphics::Gdi::DEVMODEW>() as u16,
                ..Default::default()
            };
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = windows::Win32::Graphics::Gdi::MONITORINFOEXW::default();
            mi.monitorInfo.cbSize =
                size_of::<windows::Win32::Graphics::Gdi::MONITORINFOEXW>() as u32;
            if windows::Win32::Graphics::Gdi::GetMonitorInfoW(mon, (&raw mut mi.monitorInfo).cast())
                .as_bool()
                && windows::Win32::Graphics::Gdi::EnumDisplaySettingsW(
                    PCWSTR(mi.szDevice.as_ptr()),
                    windows::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS,
                    &mut dm,
                )
                .as_bool()
                && dm.dmDisplayFrequency >= 30
            {
                return dm.dmDisplayFrequency.clamp(60, 240);
            }
        }
        120
    }

    /// 从内嵌多分辨率 `.ico`（PNG 压缩项）解码指定尺寸的原生 Win32 `HICON`，用于任务栏与窗口图标。
    fn load_hicon_from_ico(ico: &[u8], desired_px: i32) -> Option<HICON> {
        if ico.len() < 6 {
            return None;
        }
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        if count == 0 || ico.len() < 6 + count * 16 {
            return None;
        }
        let mut best: Option<(i32, usize, usize)> = None;
        for i in 0..count {
            let base = 6 + i * 16;
            let raw_w = ico[base];
            let w = if raw_w == 0 { 256 } else { raw_w as i32 };
            let bytes_in_res =
                u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]])
                    as usize;
            let offset = u32::from_le_bytes([
                ico[base + 12],
                ico[base + 13],
                ico[base + 14],
                ico[base + 15],
            ]) as usize;
            if offset + bytes_in_res > ico.len() || bytes_in_res == 0 {
                continue;
            }
            let score = (w - desired_px).abs() * 2 + i32::from(w < desired_px);
            if best.is_none_or(|(best_score, _, _)| score < best_score) {
                best = Some((score, offset, bytes_in_res));
            }
        }
        let (_, offset, len) = best?;
        let slice = &ico[offset..offset + len];
        unsafe {
            CreateIconFromResourceEx(
                slice,
                true,
                0x0003_0000,
                desired_px,
                desired_px,
                LR_DEFAULTCOLOR,
            )
            .ok()
        }
    }

    pub fn run_settings_window() -> Result<(), String> {
        run_settings_window_tab(None)
    }

    pub fn run_settings_window_tab(initial_tab: Option<&str>) -> Result<(), String> {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hinst: HINSTANCE = GetModuleHandleW(None)
                .map_err(|e| format!("GetModuleHandleW failed: {e}"))?
                .into();
            let hicon_big = load_hicon_from_ico(SETTINGS_ICO_BYTES, 48).unwrap_or_default();
            let hicon_small = load_hicon_from_ico(SETTINGS_ICO_BYTES, 16).unwrap_or_default();
            let class_name = w!("XzIslandNativeSettingsClass");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst,
                hIcon: hicon_big,
                hIconSm: hicon_small,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            let title_w: Vec<u16> = SETTINGS_TITLE.encode_utf16().chain(Some(0)).collect();
            let init_w_dp = 1000.0_f32;
            let init_h_dp = 680.0_f32;
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            let x = ((screen_w - init_w_dp as i32) / 2).max(40);
            let y = ((screen_h - init_h_dp as i32) / 2).max(40);

            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
                class_name,
                PCWSTR(title_w.as_ptr()),
                WS_POPUP
                    | WS_THICKFRAME
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_SYSMENU
                    | WS_CLIPCHILDREN,
                x,
                y,
                init_w_dp as i32,
                init_h_dp as i32,
                None,
                None,
                hinst,
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

            // 显式绑定任务栏与标题栏图标（六边形光学旋钮环设置中心专属图标）
            if !hicon_big.is_invalid() {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(ICON_BIG as usize),
                    LPARAM(hicon_big.0 as isize),
                );
            }
            if !hicon_small.is_invalid() {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(ICON_SMALL as usize),
                    LPARAM(hicon_small.0 as isize),
                );
            }

            // Win11 原生圆角
            let corner_pref: i32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner_pref).cast(),
                size_of::<i32>() as u32,
            );

            let dpi = GetDpiForWindow(hwnd).max(96);
            let scale = dpi as f32 / 96.0;
            let phys_w = (init_w_dp * scale).round() as i32;
            let phys_h = (init_h_dp * scale).round() as i32;
            let cx = ((screen_w - phys_w) / 2).max(24);
            let cy = ((screen_h - phys_h) / 2).max(24);
            let _ = SetWindowPos(hwnd, None, cx, cy, phys_w, phys_h, SWP_NOZORDER);
            WIN_METRICS.with(|m| *m.borrow_mut() = (init_w_dp, init_h_dp, scale));

            struct SettingsWindowGuard {
                hwnd: HWND,
                hicon_big: HICON,
                hicon_small: HICON,
            }
            impl Drop for SettingsWindowGuard {
                fn drop(&mut self) {
                    unsafe {
                        let _ = DestroyWindow(self.hwnd);
                        if !self.hicon_big.is_invalid() {
                            let _ = DestroyIcon(self.hicon_big);
                        }
                        if !self.hicon_small.is_invalid() {
                            let _ = DestroyIcon(self.hicon_small);
                        }
                    }
                }
            }
            // Declared BEFORE `graphics` so Rust always drops `Graphics` (IDCompositionTarget)
            // before destroying the HWND — even on early `?`, TDR break, or panic unwind.
            let _window_guard = SettingsWindowGuard {
                hwnd,
                hicon_big,
                hicon_small,
            };

            let config = load_config();
            let create_graphics = |cfg: &AppConfig, width, height, dpi| {
                let p = &cfg.personalization;
                Graphics::new(
                    hwnd,
                    width,
                    height,
                    dpi,
                    cfg.performance.gpu_preference,
                    p.font_scale,
                    p.bold_text,
                    p.font_preset,
                    &p.custom_font_family,
                )
            };
            let mut graphics =
                create_graphics(&config, phys_w.max(1) as u32, phys_h.max(1) as u32, dpi)
                    .map_err(|e| format!("DirectComposition Graphics init failed: {e}"))?;

            let can_capture = exclude_from_capture(hwnd);
            let mut app = NativeSettingsApp::new(hwnd, config, can_capture);
            if let Some(target_tab) = parse_tab_arg(initial_tab) {
                app.handle_action(Action::SelectTab(target_tab), &mut graphics);
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            trim_working_set();

            let mut win_w = init_w_dp;
            let mut win_h = init_h_dp;
            let mut cur_scale = scale;
            let mut right_dirty = true;
            let mut backdrop_dirty = true;
            let mut last_frame = Instant::now();
            let mut last_present = last_frame - Duration::from_millis(20);
            let mut timer_guard = TimerPeriodGuard::new();

            let mut graphics_error = None;
            let mut recovery_attempts = 0;
            let mut minimized = false;
            let mut idle_since = Instant::now();
            let mut idle_trimmed = false;
            let mut last_sizemove_rect = RECT::default();
            let mut cached_hz = monitor_refresh_hz(hwnd);
            let mut last_hz_check = Instant::now();
            struct LiveSizeMoveGuard;
            impl Drop for LiveSizeMoveGuard {
                fn drop(&mut self) {
                    LIVE_SIZEMOVE_CB.with(|c| *c.borrow_mut() = None);
                }
            }

            let outcome = 'window: loop {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        app.should_close = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    // 在四边系统缩放模态循环期间（阻塞于 DispatchMessageW 内部），
                    // 仅当窗口矩形实际变动或背景产生新帧时才触发实时渲染，避免 125Hz 空刷。
                    let mut live_tick = || {
                        if graphics_error.is_some() || IsIconic(hwnd).as_bool() {
                            return;
                        }
                        let mut wr = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut wr);
                        let moved_or_resized = wr != last_sizemove_rect;
                        let size_changed = (wr.right - wr.left)
                            != (last_sizemove_rect.right - last_sizemove_rect.left)
                            || (wr.bottom - wr.top)
                                != (last_sizemove_rect.bottom - last_sizemove_rect.top);
                        last_sizemove_rect = wr;
                        let w_px = (wr.right - wr.left).max(1) as u32;
                        let h_px = (wr.bottom - wr.top).max(1) as u32;
                        let dpi_now = GetDpiForWindow(hwnd).max(96);
                        let sc_now = dpi_now as f32 / 96.0;
                        if size_changed || (sc_now - cur_scale).abs() > 0.001 {
                            cur_scale = sc_now;
                            win_w = w_px as f32 / sc_now;
                            win_h = h_px as f32 / sc_now;
                            if let Err(err) = graphics.resize(w_px, h_px, dpi_now) {
                                graphics_error = Some(err);
                                return;
                            }
                            app.invalidate_right_cache();
                        }
                        let sidebar_w_px = (SIDEBAR_W * sc_now).round() as i32;
                        let phys = [wr.left, wr.top, wr.left + sidebar_w_px, wr.bottom];
                        let bg_changed = app.can_capture && graphics.poll_gpu_backdrop(phys);
                        if moved_or_resized || bg_changed {
                            match app.render(&mut graphics, win_w, win_h, cur_scale, 1.0 / 120.0) {
                                Ok(()) => recovery_attempts = 0,
                                Err(err) => graphics_error = Some(err),
                            }
                        }
                    };
                    let cb_ptr: *mut dyn FnMut() = &mut live_tick;
                    // SAFETY: cb_ptr 仅在本次 DispatchMessageW 同步调用期间有效，由 RAII 守卫确保退出时必清零。
                    let cb_static: *mut (dyn FnMut() + 'static) = std::mem::transmute::<
                        *mut dyn FnMut(),
                        *mut (dyn FnMut() + 'static),
                    >(cb_ptr);
                    LIVE_SIZEMOVE_CB.with(|c| *c.borrow_mut() = Some(cb_static));
                    let _guard = LiveSizeMoveGuard;
                    DispatchMessageW(&msg);
                }

                let drained: Vec<WinEvent> = EVENTS.with(|q| q.borrow_mut().drain(..).collect());
                let mut pending_drag_pos: Option<(i32, i32)> = None;
                for ev in drained {
                    match ev {
                        WinEvent::Move(mx, my) => {
                            app.pointer = (mx, my);
                            if let Some((start_cursor, start_win)) = app.dragging_window {
                                let mut cur_pt = POINT::default();
                                if GetCursorPos(&mut cur_pt).is_ok() {
                                    let nx = start_win.x + (cur_pt.x - start_cursor.x);
                                    let ny = start_win.y + (cur_pt.y - start_cursor.y);
                                    pending_drag_pos = Some((nx, ny));
                                }
                            } else if let Some((grab_offset_y, track_span)) = app.dragging_scrollbar
                            {
                                if track_span > 1.0 && app.max_scroll > 1.0 {
                                    let thumb_top = my - grab_offset_y;
                                    let frac = ((thumb_top - (app.last_view_rect.top + 6.0))
                                        / track_span)
                                        .clamp(0.0, 1.0);
                                    let next_scroll = frac * app.max_scroll;
                                    app.scroll.value = next_scroll;
                                    app.scroll.target = next_scroll;
                                    app.scroll.velocity = 0.0;
                                    right_dirty = true;
                                }
                            } else if let Some((sid, rect)) = app.dragging_slider {
                                app.apply_slider(sid, rect, mx);
                                right_dirty = true;
                            } else {
                                let sb_hov = app.max_scroll > 1.0
                                    && app.open_dropdown.is_none()
                                    && mx >= win_w - 16.0
                                    && my >= app.last_view_rect.top
                                    && my <= app.last_view_rect.bottom;
                                if sb_hov != app.scrollbar_hovered {
                                    app.scrollbar_hovered = sb_hov;
                                    right_dirty = true;
                                }
                                let next_hov = app.hit_at(mx, my).map(|(a, _)| a);
                                if next_hov != app.hovered {
                                    let prev_side =
                                        app.hovered.as_ref().is_none_or(is_sidebar_only_action);
                                    let next_side =
                                        next_hov.as_ref().is_none_or(is_sidebar_only_action);
                                    app.hovered = next_hov;
                                    if prev_side && next_side {
                                        backdrop_dirty = true;
                                    } else {
                                        right_dirty = true;
                                    }
                                } else if app.cached_is_liquid
                                    && mx <= SIDEBAR_W
                                    && app.config.personalization.glass_specular_glint
                                {
                                    backdrop_dirty = true;
                                }
                            }
                        }
                        WinEvent::Leave => {
                            if let Some(prev) = app.hovered.take() {
                                if is_sidebar_only_action(&prev) {
                                    backdrop_dirty = true;
                                } else {
                                    right_dirty = true;
                                }
                            }
                            if app.scrollbar_hovered {
                                app.scrollbar_hovered = false;
                                right_dirty = true;
                            }
                        }
                        WinEvent::Down(mx, my) => {
                            app.pointer = (mx, my);
                            app.dropdown_dismissed_on_down = false;
                            app.pressed = None;

                            // 1) 右侧滚动条滑块拖动或点击轨道快速翻页
                            if app.open_dropdown.is_none()
                                && app.max_scroll > 1.0
                                && mx >= win_w - 16.0
                                && my >= app.last_view_rect.top
                                && my <= app.last_view_rect.bottom
                            {
                                let view_h =
                                    (app.last_view_rect.bottom - app.last_view_rect.top).max(1.0);
                                let ratio =
                                    (view_h / app.last_total_h.max(view_h)).clamp(0.08, 1.0);
                                let thumb_h = (view_h * ratio).max(32.0);
                                let track_span = (view_h - thumb_h - 12.0).max(0.0);
                                if app.scrollbar_rect.contains(mx, my) {
                                    let thumb_top = app.scrollbar_rect.top + 4.0;
                                    app.dragging_scrollbar = Some((my - thumb_top, track_span));
                                } else if track_span > 1.0 {
                                    let frac =
                                        ((my - (app.last_view_rect.top + 6.0) - thumb_h * 0.5)
                                            / track_span)
                                            .clamp(0.0, 1.0);
                                    app.scroll.target = frac * app.max_scroll;
                                    app.dragging_scrollbar = Some((thumb_h * 0.5, track_span));
                                }
                                right_dirty = true;
                                continue;
                            }

                            let hit = app.hit_at(mx, my);
                            if let Some((act, rect)) = hit {
                                if let Action::Slider(sid) = act {
                                    app.dragging_slider = Some((sid, rect));
                                    let snap_motion = !app.motion_enabled();
                                    sync_spring_channel(
                                        &mut app.slider_drag_spring,
                                        1.0,
                                        snap_motion,
                                    );
                                    app.apply_slider(sid, rect, mx);
                                    right_dirty = true;
                                } else {
                                    let side_only = is_sidebar_only_action(&act);
                                    app.pressed = Some(act);
                                    if side_only {
                                        backdrop_dirty = true;
                                    } else {
                                        right_dirty = true;
                                    }
                                }
                            } else if app.open_dropdown.is_some() {
                                // P0 修复：点下拉菜单外部立即关闭并设置消费标记，防止随后的 Up 穿透误触底层控件或重开原下拉框
                                app.open_dropdown = None;
                                app.dropdown_dismissed_on_down = true;
                                right_dirty = true;
                            } else if my < HEADER_H && mx < win_w - 128.0 {
                                // 全页头空白区域均可平滑非阻塞拖动（不再仅限顶部 36dp）
                                let mut cur_pt = POINT::default();
                                if GetCursorPos(&mut cur_pt).is_ok() {
                                    if IsZoomed(hwnd).as_bool() {
                                        let ratio = (mx / win_w.max(1.0)).clamp(0.15, 0.85);
                                        let _ = ShowWindow(hwnd, SW_RESTORE);
                                        let mut restored = RECT::default();
                                        if GetWindowRect(hwnd, &mut restored).is_ok() {
                                            let rw = restored.right - restored.left;
                                            let nx = cur_pt.x - (rw as f32 * ratio).round() as i32;
                                            let ny = cur_pt.y - (my * cur_scale).round() as i32;
                                            let _ = SetWindowPos(
                                                hwnd,
                                                None,
                                                nx,
                                                ny,
                                                0,
                                                0,
                                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                            );
                                        }
                                    }
                                    let mut wr = RECT::default();
                                    if GetWindowRect(hwnd, &mut wr).is_ok() {
                                        let grab_ratio_x = (mx / win_w.max(1.0)).clamp(0.05, 0.95);
                                        let grab_y_dp = my.clamp(0.0, HEADER_H);
                                        DRAG_GRAB_ANCHOR.set(Some((grab_ratio_x, grab_y_dp)));
                                        app.dragging_window = Some((
                                            cur_pt,
                                            POINT {
                                                x: wr.left,
                                                y: wr.top,
                                            },
                                        ));
                                        app.active_backdrop_until =
                                            Some(Instant::now() + Duration::from_millis(450));
                                    }
                                }
                            }
                        }
                        WinEvent::DoubleClick(mx, my) => {
                            if my < HEADER_H && mx < win_w - 128.0 && app.hit_at(mx, my).is_none() {
                                app.handle_action(Action::ToggleMaximize, &mut graphics);
                                right_dirty = true;
                            }
                        }
                        WinEvent::CancelDrag => {
                            pending_drag_pos = None;
                            app.dragging_window = None;
                            app.dragging_scrollbar = None;
                            app.pressed = None;
                            app.dropdown_dismissed_on_down = false;
                            DRAG_GRAB_ANCHOR.set(None);
                            if app.dragging_slider.take().is_some() {
                                let snap_motion = !app.motion_enabled();
                                sync_spring_channel(&mut app.slider_drag_spring, 0.0, snap_motion);
                                if app.slider_dirty_at.is_some() {
                                    app.persist(&mut graphics);
                                }
                            }
                            app.active_backdrop_until = None;
                            right_dirty = true;
                        }
                        WinEvent::Up(mx, my) => {
                            app.pointer = (mx, my);
                            let pressed_act = app.pressed.take();
                            if app.dropdown_dismissed_on_down {
                                app.dropdown_dismissed_on_down = false;
                                right_dirty = true;
                            } else if app.dragging_scrollbar.take().is_some() {
                                right_dirty = true;
                            } else if app.dragging_window.take().is_some() {
                                DRAG_GRAB_ANCHOR.set(None);
                                app.active_backdrop_until =
                                    Some(Instant::now() + Duration::from_millis(350));
                                backdrop_dirty = true;
                            } else if app.dragging_slider.take().is_some() {
                                let snap_motion = !app.motion_enabled();
                                sync_spring_channel(&mut app.slider_drag_spring, 0.0, snap_motion);
                                if app.slider_dirty_at.is_some() {
                                    app.persist(&mut graphics);
                                }
                                right_dirty = true;
                            } else if let Some(down_act) = pressed_act {
                                // P0 修复：仅当按下与抬起命中同一 Action 时才触发，移出控件松手即安全取消
                                if let Some((up_act, _)) = app.hit_at(mx, my) {
                                    if down_act == up_act && !matches!(up_act, Action::Slider(_)) {
                                        app.handle_action(up_act, &mut graphics);
                                    }
                                }
                                right_dirty = true;
                            }
                        }
                        WinEvent::Wheel(delta, mx, my) => {
                            let step = -(delta as f32 / 120.0) * 64.0;
                            if let Some(pop) = &mut app.open_dropdown {
                                let max_pop = dropdown_max_scroll(pop.options.len(), win_h);
                                pop.scroll = (pop.scroll + step * 0.6).clamp(0.0, max_pop);
                                right_dirty = true;
                            } else if mx >= SIDEBAR_W && my >= HEADER_H {
                                app.scroll.target =
                                    (app.scroll.target + step).clamp(0.0, app.max_scroll);
                                right_dirty = true;
                            }
                        }
                        WinEvent::Resize(w_px, h_px, new_dpi) => {
                            if graphics_error.is_none() && !IsIconic(hwnd).as_bool() {
                                graphics_error = graphics.resize(w_px, h_px, new_dpi).err();
                            }
                            cur_scale = new_dpi as f32 / 96.0;
                            let (lw, lh, _) = WIN_METRICS.with(|m| *m.borrow());
                            win_w = if lw > 0.0 {
                                lw
                            } else {
                                w_px as f32 / cur_scale
                            };
                            win_h = if lh > 0.0 {
                                lh
                            } else {
                                h_px as f32 / cur_scale
                            };
                            app.open_dropdown = None;
                            app.active_backdrop_until =
                                Some(Instant::now() + Duration::from_millis(450));
                            right_dirty = true;
                        }
                        WinEvent::DpiChanged(w_px, h_px, new_dpi) => {
                            if graphics_error.is_none() && !IsIconic(hwnd).as_bool() {
                                graphics_error = graphics.resize(w_px, h_px, new_dpi).err();
                            }
                            cur_scale = new_dpi as f32 / 96.0;
                            let (lw, lh, _) = WIN_METRICS.with(|m| *m.borrow());
                            win_w = if lw > 0.0 {
                                lw
                            } else {
                                w_px as f32 / cur_scale
                            };
                            win_h = if lh > 0.0 {
                                lh
                            } else {
                                h_px as f32 / cur_scale
                            };
                            if app.dragging_window.is_some() {
                                let mut cur_pt = POINT::default();
                                let mut wr = RECT::default();
                                if GetCursorPos(&mut cur_pt).is_ok()
                                    && GetWindowRect(hwnd, &mut wr).is_ok()
                                {
                                    app.dragging_window = Some((
                                        cur_pt,
                                        POINT {
                                            x: wr.left,
                                            y: wr.top,
                                        },
                                    ));
                                }
                                pending_drag_pos = None;
                            }
                            app.open_dropdown = None;
                            app.active_backdrop_until =
                                Some(Instant::now() + Duration::from_millis(450));
                            right_dirty = true;
                        }
                        WinEvent::Moved => {
                            app.active_backdrop_until =
                                Some(Instant::now() + Duration::from_millis(450));
                            backdrop_dirty = true;
                        }
                        WinEvent::KeyDown(vk) => {
                            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                            if app.handle_inline_keydown(vk, &mut graphics) {
                                right_dirty = true;
                            } else if app.open_dropdown.is_some() {
                                // 下拉菜单打开时，方向键与回车操控菜单项，不再误切设置页签
                                if vk == VK_ESCAPE.0 {
                                    app.open_dropdown = None;
                                    right_dirty = true;
                                } else if vk == VK_UP.0 || vk == VK_DOWN.0 {
                                    if let Some(pop) = &mut app.open_dropdown {
                                        let len = pop.options.len();
                                        if len > 0 {
                                            let cur = pop.active_idx.unwrap_or_else(|| {
                                                pop.options
                                                    .iter()
                                                    .position(|o| o.selected)
                                                    .unwrap_or(0)
                                            });
                                            let next = if vk == VK_UP.0 {
                                                (cur + len - 1) % len
                                            } else {
                                                (cur + 1) % len
                                            };
                                            pop.active_idx = Some(next);
                                            let item_top = next as f32 * 32.0;
                                            let max_pop = dropdown_max_scroll(len, win_h);
                                            let view_inner =
                                                (dropdown_viewport_height(win_h) - 12.0).max(32.0);
                                            if item_top < pop.scroll {
                                                pop.scroll = item_top.clamp(0.0, max_pop);
                                            } else if item_top + 32.0 > pop.scroll + view_inner {
                                                pop.scroll = (item_top + 32.0 - view_inner)
                                                    .clamp(0.0, max_pop);
                                            }
                                        }
                                    }
                                    right_dirty = true;
                                } else if vk == VK_RETURN.0 {
                                    if let Some(pop) = app.open_dropdown.clone() {
                                        if let Some(idx) = pop
                                            .active_idx
                                            .or_else(|| pop.options.iter().position(|o| o.selected))
                                        {
                                            app.handle_action(
                                                Action::SelectDropdownOption(pop.id, idx),
                                                &mut graphics,
                                            );
                                            right_dirty = true;
                                        }
                                    }
                                }
                            } else if vk == VK_ESCAPE.0 {
                                app.should_close = true;
                            } else if ctrl && (b'1' as u16..=b'6' as u16).contains(&vk) {
                                let idx = (vk - b'1' as u16) as usize;
                                if let Some(&tab) = SettingsTab::ALL.get(idx) {
                                    app.handle_action(Action::SelectTab(tab), &mut graphics);
                                    right_dirty = true;
                                }
                            } else if vk == VK_PRIOR.0 {
                                let page_h =
                                    (app.last_view_rect.bottom - app.last_view_rect.top) * 0.85;
                                app.scroll.target = (app.scroll.target - page_h.max(200.0))
                                    .clamp(0.0, app.max_scroll);
                                right_dirty = true;
                            } else if vk == VK_NEXT.0 {
                                let page_h =
                                    (app.last_view_rect.bottom - app.last_view_rect.top) * 0.85;
                                app.scroll.target = (app.scroll.target + page_h.max(200.0))
                                    .clamp(0.0, app.max_scroll);
                                right_dirty = true;
                            } else if vk == VK_HOME.0 {
                                app.scroll.target = 0.0;
                                right_dirty = true;
                            } else if vk == VK_END.0 {
                                app.scroll.target = app.max_scroll;
                                right_dirty = true;
                            } else if vk == VK_UP.0 {
                                let next = app.active_tab.step(-1);
                                app.handle_action(Action::SelectTab(next), &mut graphics);
                                right_dirty = true;
                            } else if vk == VK_DOWN.0 {
                                let next = app.active_tab.step(1);
                                app.handle_action(Action::SelectTab(next), &mut graphics);
                                right_dirty = true;
                            } else if ctrl && vk == b'W' as u16 {
                                app.should_close = true;
                            }
                        }
                        WinEvent::Char(ch) => {
                            let mut buf = [0u8; 4];
                            let s = ch.encode_utf8(&mut buf);
                            if app.inline_insert_str(s) {
                                right_dirty = true;
                            }
                        }
                        WinEvent::SettingChange => {
                            let light = windows_prefers_light_theme();
                            if light != app.system_light {
                                app.system_light = light;
                                right_dirty = true;
                            }
                        }
                        WinEvent::ExternalConfigReload => {
                            // Keep settings in sync with tray / island style switches so editing
                            // peek modules or notes never overwrites Capsule back to Notch!
                            let latest = load_config();
                            if latest != app.config {
                                app.config = latest.clone();
                                app.last_saved_config = latest;
                                app.sync_toggles(false);
                                app.sync_segments(false);
                                app.maybe_rebuild_fonts(&mut graphics);
                                right_dirty = true;
                            }
                            let latest_notes = load_notes();
                            if latest_notes != app.notes {
                                app.notes = latest_notes;
                                right_dirty = true;
                            }
                            if app.refresh_disk_caches(true) {
                                right_dirty = true;
                            }
                        }
                        WinEvent::WidgetsChanged => {
                            if app.refresh_open_widgets() {
                                right_dirty = true;
                            }
                            if app.refresh_disk_caches(false) {
                                right_dirty = true;
                            }
                        }
                        WinEvent::SelectTabIndex(idx) => {
                            if let Some(&tab) = SettingsTab::ALL.get(idx) {
                                app.handle_action(Action::SelectTab(tab), &mut graphics);
                                right_dirty = true;
                            }
                        }
                        WinEvent::Close => {
                            app.should_close = true;
                        }
                    }
                }

                if app.should_close {
                    if app.slider_dirty_at.is_some() {
                        app.persist(&mut graphics);
                    }
                    graphics.release_gpu_backdrop();
                    break Ok(());
                }

                if IsIconic(hwnd).as_bool() {
                    timer_guard.set_high_res(false);
                    if !minimized {
                        minimized = true;
                        graphics.trim_gpu_memory();
                        trim_working_set();
                    }
                    let _ = MsgWaitForMultipleObjectsEx(
                        None,
                        u32::MAX,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                    continue;
                }
                if std::mem::take(&mut minimized) {
                    right_dirty = true;
                }

                // Handle failures outside the modal callback, after draining size changes.
                if let Some(mut err) = graphics_error.take() {
                    if !is_device_lost_error(&err) {
                        break Err(format!("Settings graphics failed: {err}"));
                    }
                    timer_guard.set_high_res(false);
                    graphics.release_gpu_backdrop();
                    drop(graphics);
                    let width = (win_w * cur_scale).round().max(1.0) as u32;
                    let height = (win_h * cur_scale).round().max(1.0) as u32;
                    let dpi = GetDpiForWindow(hwnd).max(96);
                    graphics = loop {
                        if recovery_attempts >= 3 {
                            break 'window Err(format!("Settings GPU recovery failed: {err}"));
                        }
                        recovery_attempts += 1;
                        std::thread::sleep(Duration::from_millis(150));
                        match create_graphics(&app.config, width, height, dpi) {
                            Ok(rebuilt) => break rebuilt,
                            Err(failure) => err = failure,
                        }
                    };
                    right_dirty = true;
                }

                let now = Instant::now();
                let dt = now
                    .duration_since(last_frame)
                    .as_secs_f32()
                    .clamp(0.001, 0.05);
                last_frame = now;

                if app.poll_async(&mut graphics) {
                    right_dirty = true;
                }
                if app.expire_banner_if_due(now) {
                    right_dirty = true;
                }
                if app.active_tab == SettingsTab::Notifications
                    && now.duration_since(app.last_dnd_probe) >= Duration::from_secs(2)
                {
                    let next_dnd = current_dnd_status();
                    app.last_dnd_probe = now;
                    if next_dnd != app.dnd_status {
                        app.dnd_status = next_dnd;
                        right_dirty = true;
                    }
                }
                if app.dragging_slider.is_none()
                    && app
                        .slider_dirty_at
                        .is_some_and(|at| now.duration_since(at) >= Duration::from_millis(150))
                {
                    app.persist(&mut graphics);
                    right_dirty = true;
                }
                let (right_spring_moved, sidebar_spring_moved) = app.step_springs(dt);
                if right_spring_moved {
                    right_dirty = true;
                }
                if sidebar_spring_moved {
                    backdrop_dirty = true;
                }
                if app.active_tab == SettingsTab::Widgets
                    && now.duration_since(app.last_widget_probe) >= Duration::from_millis(650)
                    && app.refresh_open_widgets()
                {
                    right_dirty = true;
                }
                if matches!(app.active_tab, SettingsTab::Widgets | SettingsTab::Island)
                    && now.duration_since(app.last_disk_cache_refresh)
                        >= Duration::from_millis(1500)
                    && app.refresh_disk_caches(false)
                {
                    right_dirty = true;
                }

                let mut surface_resized_now = false;
                if let Some((nx, ny)) = pending_drag_pos {
                    let prev_dpi = GetDpiForWindow(hwnd).max(96);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    let after_dpi = GetDpiForWindow(hwnd).max(96);
                    if after_dpi != prev_dpi && app.dragging_window.is_some() {
                        // Re-anchor custom drag immediately after a synchronous WM_DPICHANGED
                        // resize inside SetWindowPos so the next Move never pulls the window back.
                        let mut cur_pt = POINT::default();
                        let mut wr = RECT::default();
                        if GetCursorPos(&mut cur_pt).is_ok() && GetWindowRect(hwnd, &mut wr).is_ok()
                        {
                            app.dragging_window = Some((
                                cur_pt,
                                POINT {
                                    x: wr.left,
                                    y: wr.top,
                                },
                            ));
                        }
                        right_dirty = true;
                    }
                    app.active_backdrop_until = Some(Instant::now() + Duration::from_millis(450));
                    backdrop_dirty = true;
                }

                // Always synchronize DirectComposition surface with the live HWND client rect & DPI
                // before rendering so synchronous WM_DPICHANGED / WM_SIZE inside SetWindowPos can
                // never leave an undersized backbuffer with transparent blank regions.
                if graphics_error.is_none() && !IsIconic(hwnd).as_bool() {
                    let mut client = RECT::default();
                    if GetClientRect(hwnd, &mut client).is_ok()
                        && client.right > client.left
                        && client.bottom > client.top
                    {
                        let cw = (client.right - client.left) as u32;
                        let ch = (client.bottom - client.top) as u32;
                        let live_dpi = GetDpiForWindow(hwnd).max(96);
                        let live_scale = live_dpi as f32 / 96.0;
                        let prev_w = (win_w * cur_scale).round() as u32;
                        let prev_h = (win_h * cur_scale).round() as u32;
                        if cw != prev_w || ch != prev_h || (live_scale - cur_scale).abs() > 0.001 {
                            if let Err(err) = graphics.resize(cw, ch, live_dpi) {
                                graphics_error = Some(err);
                                continue;
                            }
                            cur_scale = live_scale;
                            let (lw, lh, _) = WIN_METRICS.with(|m| *m.borrow());
                            win_w = if lw > 0.0 { lw } else { cw as f32 / live_scale };
                            win_h = if lh > 0.0 { lh } else { ch as f32 / live_scale };
                            surface_resized_now = true;
                            right_dirty = true;
                        }
                    }
                }

                // 仅当右栏内容确实脏或右栏存在动画时才失效右栏离屏缓存（壁纸节流/窗口平移/左栏导航均保持 100% 命中）
                if should_invalidate_right_cache(right_dirty, app.is_right_animating()) {
                    app.invalidate_right_cache();
                }

                // 左侧实时桌面磨砂/液态玻璃追踪（拖动/动效期满刷，静态聚焦封顶 30 FPS，失焦真正退避至 500ms）
                let motion_active = app.is_animating()
                    || app.dragging_slider.is_some()
                    || app.dragging_scrollbar.is_some()
                    || app.dragging_window.is_some();
                let is_foreground = GetForegroundWindow() == hwnd;
                let allow_backdrop_boost =
                    should_extend_settings_backdrop(is_foreground, motion_active);
                if !allow_backdrop_boost {
                    app.active_backdrop_until = None;
                }
                let backdrop_active =
                    allow_backdrop_boost && app.active_backdrop_until.is_some_and(|u| now < u);
                // P2 修复：仅每 2 秒（或 DPI/跨屏切换后）查询一次屏幕刷新率，彻底消除 240Hz 每帧 GDI 枚举
                if surface_resized_now
                    || now.duration_since(last_hz_check) >= Duration::from_secs(2)
                {
                    cached_hz = monitor_refresh_hz(hwnd);
                    last_hz_check = now;
                }
                let hz = cached_hz;
                let backdrop_cap = app.config.performance.backdrop_max_fps.clamp(20, 120);
                graphics.set_passive_backdrop_fps(backdrop_cap);
                // P0 修复：以设置窗自身主题判定左栏实时玻璃，绝不误读灵动岛独立主题
                let live_sidebar = settings_sidebar_uses_live_backdrop(
                    app.can_capture,
                    app.config.personalization.settings_ui_theme,
                );
                let idle_poll_ms = if is_foreground { 220 } else { 500 };
                let passive_cap = backdrop_cap.min(30);
                let poll_interval = if motion_active {
                    Duration::from_micros((1_000_000 / hz as u64).max(3_500))
                } else if backdrop_active {
                    Duration::from_micros(1_000_000 / u64::from(hz.clamp(20, passive_cap)))
                } else {
                    Duration::from_millis(idle_poll_ms)
                };
                if live_sidebar && now.duration_since(app.last_live_poll) >= poll_interval {
                    let mut wr = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut wr);
                    let phys_rect = [
                        wr.left,
                        wr.top,
                        wr.left + (SIDEBAR_W * cur_scale).round() as i32,
                        wr.top + (win_h * cur_scale).round() as i32,
                    ];
                    app.last_live_poll = now;
                    if graphics.poll_gpu_backdrop(phys_rect) {
                        backdrop_dirty = true;
                        if allow_backdrop_boost {
                            app.active_backdrop_until = Some(now + Duration::from_millis(450));
                        }
                    }
                } else if !live_sidebar {
                    graphics.release_gpu_backdrop();
                }

                let frame_interval = if motion_active {
                    Duration::from_micros((1_000_000 / hz as u64).max(3_500))
                } else if backdrop_active {
                    Duration::from_micros(1_000_000 / u64::from(hz.clamp(20, passive_cap)))
                } else {
                    Duration::from_millis(4)
                };
                let any_dirty = right_dirty || backdrop_dirty;
                if any_dirty
                    && (surface_resized_now || now.duration_since(last_present) >= frame_interval)
                {
                    if let Err(err) = app.render(&mut graphics, win_w, win_h, cur_scale, dt) {
                        graphics_error = Some(err);
                        continue;
                    }
                    recovery_attempts = 0;
                    right_dirty = false;
                    backdrop_dirty = false;
                    last_present = now;
                    idle_since = now;
                    idle_trimmed = false;
                }

                // If synchronous Win32 callbacks (e.g. WM_DPICHANGED inside SetWindowPos) pushed
                // events into thread-local `EVENTS`, process them immediately instead of sleeping
                // in MsgWaitForMultipleObjectsEx waiting for the next OS input message.
                if EVENTS.with(|q| !q.borrow().is_empty()) {
                    continue;
                }

                let motion_now = app.is_animating()
                    || app.dragging_slider.is_some()
                    || app.dragging_scrollbar.is_some()
                    || app.dragging_window.is_some();
                let backdrop_now = should_extend_settings_backdrop(is_foreground, motion_now)
                    && app
                        .active_backdrop_until
                        .is_some_and(|u| Instant::now() < u);
                let active_high_hz = motion_now || backdrop_now;
                let has_async = app.update_rx.is_some()
                    || app.marketplace_rx.is_some()
                    || app.marketplace_op_rx.is_some()
                    || app.bg_op_rx.is_some()
                    || app.slider_dirty_at.is_some();
                let banner_pending =
                    matches!(app.status_banner, Some((_, true))) && app.status_banner_at.is_some();

                timer_guard.set_high_res(active_high_hz);
                let idle_limit = Duration::from_secs(10);
                if active_high_hz || has_async {
                    idle_since = now;
                    idle_trimmed = false;
                } else if !idle_trimmed && idle_since.elapsed() >= idle_limit {
                    graphics.trim_idle_light();
                    trim_working_set();
                    idle_trimmed = true;
                }
                let wait_ms = if right_dirty || backdrop_dirty {
                    frame_interval
                        .saturating_sub(last_present.elapsed())
                        .as_millis()
                        .clamp(1, 16) as u32
                } else if motion_now {
                    (1000 / hz).max(4)
                } else if backdrop_now {
                    (1000 / hz.clamp(20, passive_cap)).max(16)
                } else if app.slider_dirty_at.is_some() {
                    32
                } else if live_sidebar {
                    idle_poll_ms as u32
                } else if banner_pending {
                    let rem = app
                        .status_banner_at
                        .map(|at| {
                            Duration::from_secs(4)
                                .saturating_sub(at.elapsed())
                                .as_millis()
                        })
                        .unwrap_or(1000);
                    (rem as u32).clamp(30, 1000)
                } else if app.active_tab == SettingsTab::Widgets {
                    650
                } else if !idle_trimmed {
                    idle_limit.saturating_sub(idle_since.elapsed()).as_millis() as u32 + 1
                } else {
                    u32::MAX
                };
                let _ =
                    MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            };

            outcome
        }
    }

    fn compute_dpi_change_rect(
        logical_size: (f32, f32),
        new_dpi: u32,
        suggested: RECT,
        is_zoomed: bool,
        drag_anchor: Option<(POINT, f32, f32)>,
    ) -> (RECT, f32, f32) {
        let new_scale = new_dpi.max(96) as f32 / 96.0;
        if is_zoomed {
            let w_px = (suggested.right - suggested.left).max(1) as f32;
            let h_px = (suggested.bottom - suggested.top).max(1) as f32;
            return (suggested, w_px / new_scale, h_px / new_scale);
        }
        let lw = logical_size.0.max(780.0);
        let lh = logical_size.1.max(540.0);
        let target_w = (lw * new_scale).round().max(1.0) as i32;
        let target_h = (lh * new_scale).round().max(1.0) as i32;
        let (left, top) = if let Some((cursor, ratio_x, grab_y_dp)) = drag_anchor {
            (
                cursor.x - (target_w as f32 * ratio_x.clamp(0.05, 0.95)).round() as i32,
                cursor.y - (grab_y_dp.clamp(0.0, HEADER_H) * new_scale).round() as i32,
            )
        } else {
            (suggested.left, suggested.top)
        };
        (
            RECT {
                left,
                top,
                right: left + target_w,
                bottom: top + target_h,
            },
            lw,
            lh,
        )
    }

    fn apply_slider_normalized(cfg: &mut AppConfig, sid: SliderId, n: f32) {
        let n = n.clamp(0.0, 1.0);
        let p = &mut cfg.personalization;
        let d = &mut cfg.display;
        let (hh_min, hh_max) = HOVER_HEIGHT_RANGE;
        let (eh_min, eh_max) = EXPANDED_HEIGHT_RANGE;
        let (cd_min, cd_max) = COLLAPSE_DELAY_MS_RANGE;
        let (sp_min, sp_max) = MAX_TRIGGER_SPEED_RANGE;
        let (mb_min, mb_max) = MEDIA_BEAT_INTENSITY_RANGE;
        let (fg_min, fg_max) = FLUID_GLOW_SCALE_RANGE;
        let (op_min, op_max) = LIQUID_GLASS_OPACITY_RANGE;
        let (rf_min, rf_max) = GLASS_REFRACTION_RANGE;
        match sid {
            SliderId::IslandWidth => p.island_width = ((360.0 + n * 600.0) / 4.0).round() * 4.0,
            SliderId::LiquidGlassClarity => p.apply_liquid_glass_clarity(n),
            SliderId::LiquidGlassOpacity => {
                p.liquid_glass_opacity = ((op_min + n * (op_max - op_min)) * 100.0).round() / 100.0;
            }
            SliderId::SettingsGlassOpacity => p.settings_glass_opacity = 0.45 + n * 0.47,
            SliderId::GlassRefraction => {
                p.glass_refraction = ((rf_min + n * (rf_max - rf_min)) * 100.0).round() / 100.0;
            }
            SliderId::LiuliBlurStrength => p.liuli_blur_strength = (4.0 + n * 32.0).round(),
            SliderId::LiuliGlassOpacity => p.liuli_glass_opacity = 0.18 + n * 0.70,
            SliderId::LiuliSaturation => p.liuli_saturation = 1.0 + n * 1.2,
            SliderId::LiuliRimGlow => p.liuli_rim_glow = n * 1.5,
            SliderId::GlassOpacity => p.glass_opacity = 0.35 + n * 0.63,
            SliderId::BlurDownscale => p.blur_downscale = (6.0 + n * 14.0).round() as u32,
            SliderId::DormantHeight => p.dormant_height = (4.0 + n * 10.0).round(),
            SliderId::HoverHeight => p.hover_height = (hh_min + n * (hh_max - hh_min)).round(),
            SliderId::ExpandedHeight => {
                p.expanded_height = ((eh_min + n * (eh_max - eh_min)) / 4.0).round() * 4.0
            }
            SliderId::EarRadius => p.ear_radius = (6.0 + n * 22.0).round(),
            SliderId::BottomRadius => p.bottom_radius = (12.0 + n * 20.0).round(),
            SliderId::HoverDelayMs => p.hover_delay_ms = ((n * 500.0) / 10.0).round() as u32 * 10,
            SliderId::CollapseDelayMs => {
                let span = (cd_max - cd_min) as f32;
                p.collapse_delay_ms = cd_min + ((n * span) / 20.0).round() as u32 * 20;
            }
            SliderId::MediaBeatIntensity => {
                let val = mb_min + n * (mb_max - mb_min);
                p.media_beat_intensity = (val * 20.0).round() / 20.0;
            }
            SliderId::FluidGlowScale => {
                let val = fg_min + n * (fg_max - fg_min);
                p.fluid_glow_scale = ((val * 20.0).round() / 20.0).clamp(fg_min, fg_max);
            }
            SliderId::HoverTriggerWidth => {
                d.hover_trigger_width_ratio = ((0.25 + n * 0.75) * 20.0).round() / 20.0
            }
            SliderId::MaxTriggerSpeed => {
                d.max_trigger_speed_px_s = sp_min + ((n * (sp_max - sp_min)) / 20.0).round() * 20.0
            }
            SliderId::NotifySoundVolume => {
                cfg.notifications.sound_volume_percent = (n * 100.0).round() as u8;
            }
        }
    }

    const LYRIC_TRANSITION_DROPDOWN: &[(&str, xz_core::LyricTransitionMode)] = &[
        ("随机（每首歌切换）", xz_core::LyricTransitionMode::Random),
        (
            "模糊淡变（唱词进度）",
            xz_core::LyricTransitionMode::BlurFade,
        ),
        ("滑动（唱词进度）", xz_core::LyricTransitionMode::Slide),
        ("渐隐渐现（唱词进度）", xz_core::LyricTransitionMode::Fade),
        ("翻牌（按字词播放）", xz_core::LyricTransitionMode::Flip),
        (
            "打字机（按字词播放）",
            xz_core::LyricTransitionMode::Typewriter,
        ),
        (
            "粒子（按字词播放）",
            xz_core::LyricTransitionMode::Particles,
        ),
        ("墨水（按字词播放）", xz_core::LyricTransitionMode::Ink),
        (
            "雪花（按字词播放）",
            xz_core::LyricTransitionMode::Snowflake,
        ),
        ("樱花瓣（按字词播放）", xz_core::LyricTransitionMode::Sakura),
    ];

    fn lyric_transition_from_dropdown_idx(idx: usize) -> xz_core::LyricTransitionMode {
        LYRIC_TRANSITION_DROPDOWN
            .get(idx)
            .map(|&(_, mode)| mode)
            .unwrap_or(xz_core::LyricTransitionMode::Random)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn sliders_match_core_sanitize_ranges_at_both_endpoints() {
            let mut lo = AppConfig::default();
            lo.sanitize();
            let mut hi = lo.clone();
            for sid in [
                SliderId::LiquidGlassOpacity,
                SliderId::GlassRefraction,
                SliderId::HoverHeight,
                SliderId::ExpandedHeight,
                SliderId::CollapseDelayMs,
                SliderId::MaxTriggerSpeed,
                SliderId::MediaBeatIntensity,
                SliderId::FluidGlowScale,
            ] {
                apply_slider_normalized(&mut lo, sid, 0.0);
                apply_slider_normalized(&mut hi, sid, 1.0);
            }
            let (lo_before, hi_before) = (lo.clone(), hi.clone());
            lo.sanitize();
            hi.sanitize();
            assert_eq!(
                lo.personalization.liquid_glass_opacity,
                LIQUID_GLASS_OPACITY_RANGE.0
            );
            assert_eq!(
                hi.personalization.liquid_glass_opacity,
                LIQUID_GLASS_OPACITY_RANGE.1
            );
            assert_eq!(
                lo.personalization.glass_refraction,
                GLASS_REFRACTION_RANGE.0
            );
            assert_eq!(
                hi.personalization.glass_refraction,
                GLASS_REFRACTION_RANGE.1
            );
            assert_eq!(lo.personalization.hover_height, HOVER_HEIGHT_RANGE.0);
            assert_eq!(hi.personalization.hover_height, HOVER_HEIGHT_RANGE.1);
            assert_eq!(lo.personalization.expanded_height, EXPANDED_HEIGHT_RANGE.0);
            assert_eq!(hi.personalization.expanded_height, EXPANDED_HEIGHT_RANGE.1);
            assert_eq!(
                lo.personalization.collapse_delay_ms,
                COLLAPSE_DELAY_MS_RANGE.0
            );
            assert_eq!(
                hi.personalization.collapse_delay_ms,
                COLLAPSE_DELAY_MS_RANGE.1
            );
            assert_eq!(lo.display.max_trigger_speed_px_s, MAX_TRIGGER_SPEED_RANGE.0);
            assert_eq!(hi.display.max_trigger_speed_px_s, MAX_TRIGGER_SPEED_RANGE.1);
            assert_eq!(
                lo.personalization.media_beat_intensity,
                MEDIA_BEAT_INTENSITY_RANGE.0
            );
            assert_eq!(
                hi.personalization.media_beat_intensity,
                MEDIA_BEAT_INTENSITY_RANGE.1
            );
            assert_eq!(
                lo.personalization.fluid_glow_scale,
                FLUID_GLOW_SCALE_RANGE.0
            );
            assert_eq!(
                hi.personalization.fluid_glow_scale,
                FLUID_GLOW_SCALE_RANGE.1
            );
            assert_eq!(lo, lo_before);
            assert_eq!(hi, hi_before);
        }

        #[test]
        fn dpi_round_trip_preserves_exact_logical_and_physical_window_size() {
            let initial_logical = (1000.0_f32, 680.0_f32);
            let dummy_suggested = RECT {
                left: 100,
                top: 80,
                right: 1320,
                bottom: 910,
            };
            let cursor = POINT { x: 2400, y: 200 };
            // 150% -> 100% -> 125% -> 150% round trip
            let (r_100, lw1, lh1) = compute_dpi_change_rect(
                initial_logical,
                96,
                dummy_suggested,
                false,
                Some((cursor, 0.35, 16.0)),
            );
            assert_eq!(
                (r_100.right - r_100.left, r_100.bottom - r_100.top),
                (1000, 680)
            );
            assert_eq!((lw1, lh1), initial_logical);

            let (r_125, lw2, lh2) = compute_dpi_change_rect(
                (lw1, lh1),
                120,
                dummy_suggested,
                false,
                Some((cursor, 0.35, 16.0)),
            );
            assert_eq!(
                (r_125.right - r_125.left, r_125.bottom - r_125.top),
                (1250, 850)
            );
            assert_eq!((lw2, lh2), initial_logical);

            let (r_150, lw3, lh3) = compute_dpi_change_rect(
                (lw2, lh2),
                144,
                dummy_suggested,
                false,
                Some((cursor, 0.35, 16.0)),
            );
            assert_eq!(
                (r_150.right - r_150.left, r_150.bottom - r_150.top),
                (1500, 1020)
            );
            assert_eq!((lw3, lh3), initial_logical);
        }

        #[test]
        fn lyric_transition_dropdown_covers_random_and_all_concrete_modes() {
            assert_eq!(
                LYRIC_TRANSITION_DROPDOWN.len(),
                1 + xz_core::LyricTransitionMode::ALL_CONCRETE.len()
            );
            assert_eq!(
                lyric_transition_from_dropdown_idx(0),
                xz_core::LyricTransitionMode::Random
            );
            for (idx, &(_, expected)) in LYRIC_TRANSITION_DROPDOWN.iter().enumerate() {
                assert_eq!(lyric_transition_from_dropdown_idx(idx), expected);
            }
            for mode in xz_core::LyricTransitionMode::ALL_CONCRETE {
                assert!(
                    LYRIC_TRANSITION_DROPDOWN.iter().any(|&(_, m)| m == mode),
                    "missing concrete lyric transition mode {mode:?} in settings dropdown"
                );
            }
            assert_eq!(
                lyric_transition_from_dropdown_idx(99),
                xz_core::LyricTransitionMode::Random
            );
        }

        #[test]
        fn right_content_layout_centers_and_clamps_for_narrow_regular_and_ultrawide() {
            // 最小窗宽 780dp：左栏 208，右区 572，左右边距各 24 -> 524dp 居中
            let (x780, w780) = compute_right_content_layout(780.0);
            assert!((w780 - 524.0).abs() < 0.5, "w780={w780}");
            assert!((x780 - (SIDEBAR_W + 24.0)).abs() < 0.5, "x780={x780}");

            // 常规 1020dp：右区 812，限幅 700dp，居中边距 56dp
            let (x1020, w1020) = compute_right_content_layout(1020.0);
            assert_eq!(w1020, CONTENT_MAX_W);
            assert!(((x1020 - SIDEBAR_W) - (1020.0 - (x1020 + w1020))).abs() < 0.5);

            // 宽屏最大化 1920dp：仍严格居中且上限 700dp，永不拉断
            let (x1920, w1920) = compute_right_content_layout(1920.0);
            assert_eq!(w1920, CONTENT_MAX_W);
            assert!(((x1920 - SIDEBAR_W) - (1920.0 - (x1920 + w1920))).abs() < 0.5);
        }

        #[test]
        fn reset_appearance_preserves_non_appearance_fields_and_sync_invariant() {
            let mut p = xz_core::PersonalizationConfig::default();
            p.apply_unified_theme(
                CoreThemeFamily::LiquidGlass,
                xz_core::LiquidGlassTone::Light,
            );
            p.sync_theme_with_island = true;
            p.liuli_blur_strength = 33.0;
            p.liquid_glass_opacity = 0.80;
            p.lyric_offset_ms = -150;
            p.enable_desktop_lyrics = true;
            p.clock.use_24h = false;
            p.weather_provider = xz_core::WeatherProvider::CmaChina;

            reset_appearance_personalization(&mut p);

            let def = xz_core::PersonalizationConfig::default();
            assert_eq!(p.liuli_blur_strength, def.liuli_blur_strength);
            assert_eq!(p.liquid_glass_opacity, def.liquid_glass_opacity);
            // 保留非外观配置
            assert_eq!(p.lyric_offset_ms, -150);
            assert!(p.enable_desktop_lyrics);
            assert!(!p.clock.use_24h);
            assert_eq!(p.weather_provider, xz_core::WeatherProvider::CmaChina);
            // 保持主题同步不变量
            assert_eq!(p.island_core_family(), CoreThemeFamily::LiquidGlass);
            assert_eq!(p.island_tone(), xz_core::LiquidGlassTone::Light);
        }

        #[test]
        fn live_sidebar_follows_settings_theme_not_island_theme() {
            assert!(settings_sidebar_uses_live_backdrop(
                true,
                SettingsUiTheme::LiquidGlass
            ));
            assert!(settings_sidebar_uses_live_backdrop(
                true,
                SettingsUiTheme::FrostedSplit
            ));
            assert!(!settings_sidebar_uses_live_backdrop(
                true,
                SettingsUiTheme::PureBlack
            ));
            assert!(!settings_sidebar_uses_live_backdrop(
                false,
                SettingsUiTheme::LiquidGlass
            ));
        }

        #[test]
        fn background_settings_window_does_not_extend_backdrop_loop() {
            assert!(!should_extend_settings_backdrop(false, false));
            assert!(should_extend_settings_backdrop(true, false));
            assert!(should_extend_settings_backdrop(false, true));
            assert!(should_extend_settings_backdrop(true, true));
        }

        #[test]
        fn dropdown_max_scroll_adapts_to_short_windows() {
            assert!((dropdown_max_scroll(10, 680.0) - 60.0).abs() < 0.01);
            assert!((dropdown_max_scroll(10, 220.0) - 172.0).abs() < 0.01);
            assert_eq!(dropdown_max_scroll(2, 680.0), 0.0);
        }

        #[test]
        fn concurrent_island_edits_preserved_when_settings_persists() {
            let base = AppConfig::default();
            let mut disk = base.clone();
            disk.personalization.island_style = xz_core::IslandStyle::Capsule;
            disk.personalization.island_width = 480.0;
            disk.personalization.peek_bar.items[0].enabled = false;

            let mut next = base.clone();
            next.notifications.sound_volume_percent = 50;
            merge_concurrent_island_fields(&disk, &base, &mut next);

            assert_eq!(next.notifications.sound_volume_percent, 50);
            assert_eq!(
                next.personalization.island_style,
                xz_core::IslandStyle::Capsule
            );
            assert_eq!(next.personalization.island_width, 480.0);
            assert!(!next.personalization.peek_bar.items[0].enabled);
        }

        #[test]
        fn right_cache_isolation_keeps_backdrop_and_sidebar_out_of_invalidation() {
            assert!(!should_invalidate_right_cache(false, false));
            assert!(should_invalidate_right_cache(true, false));
            assert!(should_invalidate_right_cache(false, true));
            assert!(is_sidebar_only_action(&Action::SelectTab(
                SettingsTab::Island
            )));
            assert!(!is_sidebar_only_action(&Action::ToggleBoldText));
        }

        #[test]
        fn segment_and_directional_springs_converge_and_respect_reduced_motion() {
            let mut ch = SpringChannel::new(0.0);
            sync_spring_channel(&mut ch, 2.0, false);
            assert_eq!(ch.target, 2.0);
            for _ in 0..120 {
                ch.step_tuned(1.0 / 120.0, 520.0, 0.82);
            }
            assert!((ch.value - 2.0).abs() < 0.02, "value={}", ch.value);

            let mut reduced = SpringChannel::new(0.0);
            sync_spring_channel(&mut reduced, 3.0, true);
            assert_eq!(reduced.value, 3.0);
            assert_eq!(reduced.velocity, 0.0);
            assert!(!reduced.is_moving());
        }
    }
}
