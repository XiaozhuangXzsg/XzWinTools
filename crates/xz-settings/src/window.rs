#[cfg(not(windows))]
pub fn run_settings_window() -> Result<(), String> {
    Err("Settings window is only supported on Windows".into())
}

#[cfg(windows)]
pub use native::run_settings_window;

#[cfg(windows)]
mod native {
    use std::{
        cell::RefCell,
        collections::{HashMap, VecDeque},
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
                    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, VK_BACK,
                    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN,
                    VK_RIGHT, VK_UP,
                },
                WindowsAndMessaging::*,
            },
        },
    };
    use xz_bridges::{
        clipboard::write_clipboard_text,
        environment::{
            broadcast_reload_config, close_window_by_suffix, ensure_lan_sms_firewall_rule,
            enumerate_gpu_adapters, get_autostart, is_app_registered, is_widget_instance_active,
            is_window_open_by_suffix, register_windows_app, set_autostart, trim_working_set,
            unregister_windows_app, windows_prefers_light_theme, GpuAdapterInfo,
        },
        imap_mail::test_imap_connection,
        lan_sms::send_local_test_sms,
        relay_sms::test_relay_connection,
        secrets::{
            detect_local_lan_ipv4, detect_local_lan_ipv4_candidates, detect_tailscale_ipv4,
            load_imap_password, load_or_create_lan_sms_token, rotate_lan_sms_token,
            save_imap_password,
        },
        updater::{check_github_release, ReleaseInfo},
        wallpaper::sample_current_wallpaper,
    };
    use xz_core::{
        ai_dir, app_data_dir, app_root_dir, config_path, export_profile_bundle,
        import_profile_bundle, load_config, load_notes, load_widget_config, plugins_dir,
        save_config, save_notes, save_widget_config, unix_time_ms, validate_public_https_url,
        AppConfig, ClockTimezone, FontPreset, FpsMode, GpuPreference, GuardSensitivityPreset,
        IslandSizePreset, MaterialClarityPreset, MediaVisualEffect, MonitorStrategy,
        PluginCardSnapshot, QuickNote, SpringChannel, WallpaperPalette, WidgetTheme, GITHUB_REPO,
        MANUAL_FPS_PRESETS, NOTES_LIMIT, TIMEZONE_PRESETS,
    };
    use xz_plugins::{
        fetch_marketplace_index, import_local_plugin_dir, install_marketplace_plugin,
        load_external_plugins, uninstall_plugin_by_id, MarketplaceIndex,
    };
    use xz_render::{
        dcomp::{Font, Graphics},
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
        theme::NativeTheme,
        widgets::{
            draw_caption_buttons, draw_dropdown_popup, draw_nav_icon, Action, DropdownId,
            DropdownOption, HitBox, InlineEditField, InlineEditorState, OpenDropdownState,
            SettingsTab, SliderId,
        },
    };

    const SETTINGS_TITLE: &str = "XzIsland 设置中心";
    const SETTINGS_ICO_BYTES: &[u8] = include_bytes!("../../../assets/icons/settings.ico");
    const BUNDLED_MARKETPLACE_JSON: &str = include_str!("../../../marketplace/registry.json");
    const SIDEBAR_W: f32 = 208.0;
    const TOPBAR_H: f32 = 36.0;
    const HEADER_H: f32 = 76.0;
    const TIMER_LIVE_SIZEMOVE: usize = 9001;

    const BUILTIN_WIDGET_IDS: [&str; 6] = [
        "builtin.file_box",
        "builtin.file_box:work",
        "builtin.sys_monitor",
        "builtin.notes_todo",
        "builtin.mini_media",
        "builtin.desktop_lyrics",
    ];

    enum WinEvent {
        Move(f32, f32),
        Leave,
        Down(f32, f32),
        DoubleClick(f32, f32),
        Up(f32, f32),
        Wheel(i16, f32, f32),
        Resize(u32, u32, u32),
        Moved,
        KeyDown(u16),
        Char(char),
        SettingChange,
        Close,
    }

    thread_local! {
        static EVENTS: RefCell<VecDeque<WinEvent>> = const { RefCell::new(VecDeque::new()) };
        static WIN_METRICS: RefCell<(f32, f32, f32)> = const { RefCell::new((1000.0, 680.0, 1.0)) };
        static TRACKING_LEAVE: RefCell<bool> = const { RefCell::new(false) };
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
                unsafe {
                    let _ = timeBeginPeriod(1);
                }
                self.active = true;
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
                    let dpi = GetDpiForWindow(hwnd).max(96);
                    let sc = dpi as f32 / 96.0;
                    WIN_METRICS
                        .with(|m| *m.borrow_mut() = (w_px as f32 / sc, h_px as f32 / sc, sc));
                    push(WinEvent::Resize(w_px, h_px, dpi));
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xFFFF) as u32;
                let suggested = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let w_px = (suggested.right - suggested.left).max(1) as u32;
                let h_px = (suggested.bottom - suggested.top).max(1) as u32;
                let sc = dpi.max(96) as f32 / 96.0;
                WIN_METRICS.with(|m| *m.borrow_mut() = (w_px as f32 / sc, h_px as f32 / sc, sc));
                push(WinEvent::Resize(w_px, h_px, dpi.max(96)));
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
                if wp.0 == TIMER_LIVE_SIZEMOVE {
                    LIVE_SIZEMOVE_CB.with(|cell| {
                        if let Some(cb) = *cell.borrow() {
                            (*cb)();
                        }
                    });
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
                let (x, y) = to_dp(lp);
                push(WinEvent::Down(x, y));
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = to_dp(lp);
                push(WinEvent::DoubleClick(x, y));
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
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
            WM_SETTINGCHANGE => {
                push(WinEvent::SettingChange);
                LRESULT(0)
            }
            WM_CLOSE | WM_DESTROY => {
                push(WinEvent::Close);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    struct NativeSettingsApp {
        hwnd: HWND,
        config: AppConfig,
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
        marketplace_query: String,
        marketplace_state: MarketplaceFetchState,
        marketplace_rx: Option<mpsc::Receiver<Result<(MarketplaceIndex, String), String>>>,
        marketplace_op_rx: Option<mpsc::Receiver<(String, Result<PluginCardSnapshot, String>)>>,
        installing_plugin_id: Option<String>,
        update_state: UpdateCheckState,
        update_rx: Option<mpsc::Receiver<Result<ReleaseInfo, String>>>,
        lan_sms_token: String,
        lan_sms_ip: String,
        lan_sms_candidates: Vec<String>,
        tailscale_ip: Option<String>,
        imap_has_password: bool,
        status_banner: Option<(String, bool)>,
        // UI 动效与交互状态
        nav_pill_y: SpringChannel,
        scroll: SpringChannel,
        adv_material_spring: SpringChannel,
        adv_island_spring: SpringChannel,
        inline_drawer_spring: SpringChannel,
        inline_drawer_open: bool,
        dropdown_spring: SpringChannel,
        tab_enter_spring: SpringChannel,
        max_scroll: f32,
        toggle_springs: HashMap<&'static str, SpringChannel>,
        hovered: Option<Action>,
        dragging_slider: Option<(SliderId, Rect)>,
        dragging_window: Option<(POINT, POINT)>,
        open_dropdown: Option<OpenDropdownState>,
        inline_editor: Option<InlineEditorState>,
        open_widget_ids: Vec<String>,
        pending_widget_ops: HashMap<String, (bool, Instant)>,
        last_widget_probe: Instant,
        sidebar_luma: f32,
        sidebar_luma_ready: bool,
        sidebar_dark_ink: bool,
        hits: Vec<HitBox>,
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
            let memory_mb = xz_bridges::system::current_process_memory_mb();
            let initial_dark_ink = NativeTheme::resolve(
                config.personalization.settings_ui_theme,
                config.personalization.settings_liquid_tone,
                config.personalization.settings_glass_opacity,
                system_light,
                None,
            )
            .is_light;
            let mut app = Self {
                hwnd,
                config,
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
                marketplace_query: String::new(),
                marketplace_state: MarketplaceFetchState::Idle,
                marketplace_rx: None,
                marketplace_op_rx: None,
                installing_plugin_id: None,
                update_state: UpdateCheckState::Idle,
                update_rx: None,
                lan_sms_token,
                lan_sms_ip,
                lan_sms_candidates,
                tailscale_ip,
                imap_has_password,
                status_banner: None,
                nav_pill_y: SpringChannel::new(0.0),
                scroll: SpringChannel::new(0.0),
                adv_material_spring: SpringChannel::new(0.0),
                adv_island_spring: SpringChannel::new(0.0),
                inline_drawer_spring: SpringChannel::new(0.0),
                inline_drawer_open: false,
                dropdown_spring: SpringChannel::new(1.0),
                tab_enter_spring: SpringChannel::new(1.0),
                max_scroll: 0.0,
                toggle_springs: HashMap::new(),
                hovered: None,
                dragging_slider: None,
                dragging_window: None,
                open_dropdown: None,
                inline_editor: None,
                open_widget_ids: Vec::new(),
                pending_widget_ops: HashMap::new(),
                last_widget_probe: Instant::now() - Duration::from_secs(2),
                sidebar_luma: if initial_dark_ink { 0.80 } else { 0.22 },
                sidebar_luma_ready: false,
                sidebar_dark_ink: initial_dark_ink,
                hits: Vec::with_capacity(96),
                pointer: (-100.0, -100.0),
                active_backdrop_until: Some(Instant::now() + Duration::from_millis(600)),
                last_live_poll: Instant::now(),
                can_capture,
                should_close: false,
            };
            app.sync_toggles(true);
            app.refresh_open_widgets();
            app
        }

        fn refresh_open_widgets(&mut self) -> bool {
            let now = Instant::now();
            self.pending_widget_ops.retain(|_, (_, until)| *until > now);
            let probe = |id: &str| {
                if let Some((expected, _)) = self.pending_widget_ops.get(id) {
                    return *expected;
                }
                is_widget_instance_active(id) || is_window_open_by_suffix(&format!("[{id}]"))
            };
            let mut next = Vec::new();
            for id in BUILTIN_WIDGET_IDS {
                if probe(id) {
                    next.push(id.to_string());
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
            let mut chars: Vec<char> = ed.value.chars().collect();
            let pos = ed.cursor.min(chars.len());
            let mut added = 0usize;
            for ch in clean.chars() {
                if chars.len() >= 256 {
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
            if self.inline_editor.is_none() {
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
                        if let Some(ed) = self.inline_editor.as_mut() {
                            ed.value.clear();
                            ed.cursor = 0;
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
                self.inline_editor = None;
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
            for (k, v) in [
                ("autostart", self.autostart),
                ("island_visible", g.island_visible),
                ("sync_theme_with_island", p.sync_theme_with_island),
                ("liuli_dynamic_color", p.liuli_dynamic_color),
                ("bold_text", p.bold_text),
                ("glass_glint", p.glass_specular_glint),
                ("browser_smart_guard", d.browser_smart_guard),
                ("hide_fullscreen", d.hide_in_fullscreen),
                ("click_through", d.click_through_when_dormant),
                ("peek_pinned", p.peek_pinned),
                ("wheel_resize_island", p.wheel_resize_island),
                ("liquid_motion", p.enable_liquid_motion),
                ("wheel_cycle", p.enable_wheel_cycle),
                ("peek_activity", p.peek_on_activity),
                ("smart_immersive_lyrics", p.smart_immersive_lyrics),
                ("online_lyrics", p.enable_online_lyrics),
                ("force_simplified_lyrics", p.force_simplified_chinese_lyrics),
                ("desktop_lyrics", p.enable_desktop_lyrics),
                ("desktop_lyrics_locked", p.desktop_lyrics_locked),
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

        fn persist(&mut self, graphics: &mut Graphics) {
            self.config.sanitize();
            self.sync_toggles(false);
            let p = &self.config.personalization;
            let _ = graphics.rebuild_fonts(
                p.font_scale,
                p.bold_text,
                p.font_preset,
                &p.custom_font_family,
            );
            self.memory_mb = xz_bridges::system::current_process_memory_mb();
            if let Err(err) = save_config(&self.config) {
                self.status_banner = Some((format!("保存配置失败：{err}"), false));
                return;
            }
            broadcast_reload_config();
        }

        fn is_animating(&self) -> bool {
            self.nav_pill_y.is_moving()
                || self.scroll.is_moving()
                || self.adv_material_spring.is_moving()
                || self.adv_island_spring.is_moving()
                || self.inline_drawer_spring.is_moving()
                || self.dropdown_spring.is_moving()
                || self.tab_enter_spring.is_moving()
                || self.toggle_springs.values().any(|s| s.is_moving())
        }

        fn step_springs(&mut self, dt: f32) -> bool {
            let mut moved = false;
            if self.nav_pill_y.is_moving() {
                self.nav_pill_y.step_tuned(dt, 420.0, 0.80);
                moved = true;
            }
            if self.scroll.is_moving() {
                self.scroll.step_tuned(dt, 340.0, 0.88);
                moved = true;
            }
            for s in [
                &mut self.adv_material_spring,
                &mut self.adv_island_spring,
                &mut self.inline_drawer_spring,
            ] {
                if s.is_moving() {
                    s.step_tuned(dt, 440.0, 0.82);
                    moved = true;
                }
            }
            if !self.inline_drawer_open && self.inline_drawer_spring.value <= 0.02 {
                self.inline_drawer_spring.value = 0.0;
                self.inline_drawer_spring.velocity = 0.0;
                if self.inline_editor.take().is_some() {
                    moved = true;
                }
            }
            if self.dropdown_spring.is_moving() {
                self.dropdown_spring.step_tuned(dt, 520.0, 0.78);
                moved = true;
            }
            if self.tab_enter_spring.is_moving() {
                self.tab_enter_spring.step_tuned(dt, 460.0, 0.84);
                moved = true;
            }
            for s in self.toggle_springs.values_mut() {
                if s.is_moving() {
                    s.step_tuned(dt, 460.0, 0.72);
                    moved = true;
                }
            }
            moved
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
                DropdownId::ClockTimezone => timezone_options_for_dropdown(&p.clock.timezone)
                    .into_iter()
                    .map(|(label, selected)| DropdownOption { label, selected })
                    .collect(),
                DropdownId::ImapPreset => {
                    let cur_host = self.config.notifications.imap_host.trim();
                    let cur_port = self.config.notifications.imap_port;
                    let matched_any = IMAP_PRESETS
                        .iter()
                        .any(|(_, h, _, _)| !h.is_empty() && h.eq_ignore_ascii_case(cur_host));
                    IMAP_PRESETS
                        .iter()
                        .map(|&(name, host, port, _)| {
                            let selected = if host.is_empty() {
                                !cur_host.is_empty() && !matched_any
                            } else {
                                host.eq_ignore_ascii_case(cur_host)
                                    && (cur_port == port || cur_port == 993)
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

        fn apply_slider(&mut self, sid: SliderId, rect: Rect, x: f32, graphics: &mut Graphics) {
            let track_l = rect.left + 8.0;
            let track_w = (rect.right - rect.left - 16.0).max(1.0);
            let n = ((x - track_l) / track_w).clamp(0.0, 1.0);
            let p = &mut self.config.personalization;
            let d = &mut self.config.display;
            match sid {
                SliderId::IslandWidth => p.island_width = ((360.0 + n * 600.0) / 4.0).round() * 4.0,
                SliderId::SettingsGlassOpacity => p.settings_glass_opacity = 0.45 + n * 0.47,
                SliderId::GlassRefraction => p.glass_refraction = n,
                SliderId::LiuliBlurStrength => p.liuli_blur_strength = (4.0 + n * 32.0).round(),
                SliderId::LiuliGlassOpacity => p.liuli_glass_opacity = 0.18 + n * 0.70,
                SliderId::LiuliSaturation => p.liuli_saturation = 1.0 + n * 1.2,
                SliderId::LiuliRimGlow => p.liuli_rim_glow = n * 1.5,
                SliderId::GlassOpacity => p.glass_opacity = 0.35 + n * 0.63,
                SliderId::BlurDownscale => p.blur_downscale = (6.0 + n * 14.0).round() as u32,
                SliderId::DormantHeight => p.dormant_height = (4.0 + n * 10.0).round(),
                SliderId::HoverHeight => p.hover_height = (32.0 + n * 32.0).round(),
                SliderId::ExpandedHeight => {
                    p.expanded_height = ((200.0 + n * 160.0) / 4.0).round() * 4.0
                }
                SliderId::EarRadius => p.ear_radius = (6.0 + n * 22.0).round(),
                SliderId::BottomRadius => p.bottom_radius = (12.0 + n * 20.0).round(),
                SliderId::HoverDelayMs => {
                    p.hover_delay_ms = ((n * 500.0) / 10.0).round() as u32 * 10
                }
                SliderId::CollapseDelayMs => {
                    p.collapse_delay_ms = 120 + ((n * 1080.0) / 20.0).round() as u32 * 20
                }
                SliderId::MediaBeatIntensity => {
                    p.media_beat_intensity = (n * 2.0 * 20.0).round() / 20.0
                }
                SliderId::HoverTriggerWidth => {
                    d.hover_trigger_width_ratio = ((0.25 + n * 0.75) * 20.0).round() / 20.0
                }
                SliderId::MaxTriggerSpeed => {
                    d.max_trigger_speed_px_s = 100.0 + ((n * 1100.0) / 20.0).round() * 20.0
                }
            }
            self.persist(graphics);
        }

        fn trigger_marketplace_refresh(&mut self) {
            if self.marketplace_rx.is_some() {
                return;
            }
            self.marketplace_state = MarketplaceFetchState::Loading;
            let url = self.config.plugins.marketplace_url.clone();
            let (tx, rx) = mpsc::channel();
            self.marketplace_rx = Some(rx);
            std::thread::spawn(move || {
                let custom = (!url.trim().is_empty()).then_some(url.as_str());
                let res = fetch_marketplace_index(custom, Some(BUNDLED_MARKETPLACE_JSON));
                let _ = tx.send(res);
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
                Action::SelectTab(tab) => {
                    if self.active_tab != tab {
                        self.active_tab = tab;
                        self.nav_pill_y.target = tab.index() as f32;
                        self.scroll = SpringChannel::new(0.0);
                        self.open_dropdown = None;
                        self.inline_editor = None;
                        self.inline_drawer_open = false;
                        self.inline_drawer_spring = SpringChannel::new(0.0);
                        self.tab_enter_spring.value = 0.0;
                        self.tab_enter_spring.velocity = 0.0;
                        self.tab_enter_spring.target = 1.0;
                        if tab == SettingsTab::Widgets {
                            self.refresh_open_widgets();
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
                        self.open_dropdown = Some(OpenDropdownState {
                            id,
                            anchor,
                            options,
                            scroll: 0.0,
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
                    let p = &self.config.personalization;
                    self.config.personalization = xz_core::PersonalizationConfig {
                        settings_ui_theme: p.settings_ui_theme,
                        settings_liquid_tone: p.settings_liquid_tone,
                        settings_glass_opacity: p.settings_glass_opacity,
                        sync_theme_with_island: p.sync_theme_with_island,
                        enable_online_lyrics: p.enable_online_lyrics,
                        ..Default::default()
                    };
                    self.persist(graphics);
                    self.status_banner = Some(("已恢复推荐外观与 560 px 尺寸参数".into(), true));
                }
                Action::ToggleGlassGlint => {
                    self.config.personalization.glass_specular_glint =
                        !self.config.personalization.glass_specular_glint;
                    self.persist(graphics);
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
                Action::ToggleOnlineLyrics => {
                    self.config.personalization.enable_online_lyrics =
                        !self.config.personalization.enable_online_lyrics;
                    self.persist(graphics);
                }
                Action::ToggleSimplifiedLyrics => {
                    self.config.personalization.force_simplified_chinese_lyrics =
                        !self.config.personalization.force_simplified_chinese_lyrics;
                    self.persist(graphics);
                }
                Action::ToggleDesktopLyrics => {
                    self.config.personalization.enable_desktop_lyrics =
                        !self.config.personalization.enable_desktop_lyrics;
                    self.persist(graphics);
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
                    let suffix = format!("[{id}]");
                    let currently_open = self
                        .pending_widget_ops
                        .get(&id)
                        .filter(|(_, until)| *until > Instant::now())
                        .map(|(v, _)| *v)
                        .unwrap_or_else(|| {
                            is_widget_instance_active(&id) || is_window_open_by_suffix(&suffix)
                        });
                    if currently_open {
                        let _ = close_window_by_suffix(&suffix);
                        self.pending_widget_ops.insert(
                            id.clone(),
                            (false, Instant::now() + Duration::from_millis(1250)),
                        );
                        self.open_widget_ids.retain(|w| w != &id);
                        self.status_banner = Some((format!("已隐藏悬浮窗：{id}"), true));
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
                                self.status_banner = Some((format!("已显示悬浮窗：{id}"), true));
                            }
                            Err(e) => {
                                self.status_banner =
                                    Some((format!("启动悬浮窗失败：{e}"), false));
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
                    let _ = save_widget_config(&wc);
                    broadcast_reload_config();
                }
                Action::WidgetToggleTopmost(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.always_on_top = !wc.always_on_top;
                    let _ = save_widget_config(&wc);
                    broadcast_reload_config();
                }
                Action::WidgetToggleAutoStart(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.auto_start = !wc.auto_start;
                    let _ = save_widget_config(&wc);
                    broadcast_reload_config();
                }
                Action::WidgetToggleGridSnap(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.grid_snap = !wc.grid_snap;
                    let _ = save_widget_config(&wc);
                    broadcast_reload_config();
                }
                Action::WidgetResetLayout(id) => {
                    let mut wc = load_widget_config(&id);
                    wc.x = None;
                    wc.y = None;
                    wc.width = None;
                    wc.height = None;
                    let _ = save_widget_config(&wc);
                    broadcast_reload_config();
                    self.status_banner = Some((format!("已重置悬浮窗 {id} 默认位置"), true));
                }
                Action::WidgetPickFolder(id) => {
                    if let Some(dir) = pick_folder_dialog(self.hwnd, "选择文件收纳盒映射目录") {
                        let mut wc = load_widget_config(&id);
                        wc.folder_path = Some(dir.clone());
                        let _ = save_widget_config(&wc);
                        broadcast_reload_config();
                        self.status_banner = Some((format!("已更新目录：{dir}"), true));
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
                        match test_relay_connection(&url, &self.lan_sms_token) {
                            Ok(msg) => {
                                self.status_banner = Some((format!("中继连接成功：{msg}"), true));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("中继测试失败：{e}"), false));
                            }
                        }
                    }
                }
                Action::ToggleInlineEdit(field) => {
                    self.open_dropdown = None;
                    self.open_inline_editor(field);
                }
                Action::FocusInlineInput => {}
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
                    match send_local_test_sms(
                        self.config.notifications.lan_sms_port,
                        &self.lan_sms_token,
                    ) {
                        Ok(msg) => {
                            self.status_banner = Some((format!("已发送测试短信：{msg}"), true))
                        }
                        Err(e) => self.status_banner = Some((format!("发送失败：{e}"), false)),
                    }
                }
                Action::AllowLanSmsFirewall => {
                    let port = self.config.notifications.lan_sms_port;
                    match ensure_lan_sms_firewall_rule(port) {
                        Ok(msg) => {
                            self.status_banner = Some((msg, true));
                        }
                        Err(e) => {
                            self.status_banner =
                                Some((format!("放行防火墙端口 {port} 失败：{e}"), false));
                        }
                    }
                }
                Action::ToggleImap => {
                    self.config.notifications.imap_enabled =
                        !self.config.notifications.imap_enabled;
                    if !self.config.notifications.imap_enabled {
                        self.inline_editor = None;
                    }
                    self.persist(graphics);
                }
                Action::ApplyImapPreset(host, port) => {
                    self.config.notifications.imap_host = host.to_string();
                    self.config.notifications.imap_port = port;
                    self.persist(graphics);
                }
                Action::TestImap => {
                    let n = &self.config.notifications;
                    match load_imap_password() {
                        Some(pass) => match test_imap_connection(&n.imap_host, n.imap_port, &n.imap_user, &pass) {
                            Ok(info) => self.status_banner = Some((format!("IMAP 连接成功：{info}"), true)),
                            Err(e) => self.status_banner = Some((format!("IMAP 连接失败：{e}"), false)),
                        },
                        None => self.status_banner = Some(("请先设置邮箱授权码".into(), false)),
                    }
                }
                Action::SetPluginsSubTab(tab) => {
                    self.plugins_subtab = tab;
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
                        match import_local_plugin_dir(std::path::Path::new(&dir), &plugins_dir()) {
                            Ok(card) => {
                                self.config
                                    .plugins
                                    .disabled_plugin_ids
                                    .retain(|id| id != &card.manifest.id);
                                self.plugins = load_external_plugins(&self.config.plugins);
                                self.persist(graphics);
                                self.status_banner = Some((
                                    format!("已导入插件「{}」", card.manifest.name),
                                    true,
                                ));
                            }
                            Err(e) => self.status_banner = Some((format!("导入失败：{e}"), false)),
                        }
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
                        std::thread::spawn(move || {
                            let custom = (!murl.trim().is_empty()).then_some(murl.as_str());
                            let res = install_marketplace_plugin(&pl, custom, &pdir, None);
                            let _ = tx.send((id, res));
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
                    std::thread::spawn(move || {
                        let _ = tx.send(check_github_release(
                            env!("CARGO_PKG_VERSION"),
                            GITHUB_REPO,
                        ));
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
                                self.notes = load_notes();
                                self.plugins = load_external_plugins(&self.config.plugins);
                                self.sync_toggles(false);
                                broadcast_reload_config();
                                self.status_banner = Some((
                                    format!("已导入 {count} 份配置并热重载生效"),
                                    true,
                                ));
                            }
                            Err(e) => {
                                self.status_banner = Some((format!("导入配置失败：{e}"), false));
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

        fn render(&mut self, graphics: &mut Graphics, win_w: f32, win_h: f32, scale: f32, dt: f32) {
            let mut t = self.theme();
            self.hits.clear();

            // 1. 左侧 208px 真实 120-240Hz GPU 实时桌面磨砂 / HLSL 液态玻璃折射
            let mut wr = RECT::default();
            unsafe {
                let _ = GetWindowRect(self.hwnd, &mut wr);
            }
            let phys_h = (win_h * scale).round() as i32;
            let sidebar_px = (SIDEBAR_W * scale).round();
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
            let params = LiquidGlassParams {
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
                ..Default::default()
            };

            let gpu_fb =
                graphics.render_gpu_liquid_glass(sidebar_phys, self.can_capture, dt, params);
            if let Some(fb) = gpu_fb {
                // 实时追踪左侧栏背后真实桌面亮度并当帧更新文字极性（零帧滞后）
                if !self.sidebar_luma_ready {
                    self.sidebar_luma = fb.luminance.clamp(0.0, 1.0);
                    self.sidebar_luma_ready = true;
                } else {
                    self.sidebar_luma += (fb.luminance.clamp(0.0, 1.0) - self.sidebar_luma) * 0.38;
                }
                let next_dark_ink =
                    NativeTheme::resolve_sidebar_dark_ink(self.sidebar_luma, self.sidebar_dark_ink);
                if next_dark_ink != self.sidebar_dark_ink {
                    self.sidebar_dark_ink = next_dark_ink;
                    self.active_backdrop_until = Some(Instant::now() + Duration::from_millis(160));
                }
                t = self.theme();
                graphics.begin_over_gpu();
            } else {
                graphics.begin();
                graphics.fill_rect(
                    Rect::xywh(0.0, 0.0, SIDEBAR_W, win_h),
                    t.sidebar_tint.with_alpha(0.94).d2d(),
                );
            }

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
                if t.nav_text_shadow.a > 0.01 {
                    draw_nav_icon(
                        graphics,
                        tab,
                        r.left + 20.0,
                        ry + nav_row_h * 0.5 + 1.0,
                        t.nav_text_shadow,
                    );
                    graphics.text(
                        tab.title(),
                        Rect::xywh(r.left + 38.0, ry + 1.0, nav_w - 46.0, nav_row_h),
                        Font::Ui,
                        t.nav_text_shadow.d2d(),
                        false,
                    );
                }
                draw_nav_icon(graphics, tab, r.left + 20.0, ry + nav_row_h * 0.5, ink);
                graphics.text(
                    tab.title(),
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
            if t.nav_text_shadow.a > 0.01 {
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

            // 3. 右侧全高无缝直切纯实体工作区
            let right_rect = Rect::xywh(SIDEBAR_W, 0.0, (win_w - SIDEBAR_W).max(1.0), win_h);
            graphics.fill_rect(right_rect, t.canvas_bg.d2d());
            graphics.line(
                (SIDEBAR_W, 0.0),
                (SIDEBAR_W, win_h),
                1.0,
                t.sidebar_divider.d2d(),
            );

            // 右上角极简三键（— □ ×）
            let maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
            draw_caption_buttons(
                graphics,
                &t,
                win_w,
                maximized,
                self.hovered.as_ref(),
                &mut self.hits,
            );

            // 页面主标题 + 极淡顶部分隔线
            let content_pad = 32.0;
            let content_x = SIDEBAR_W + content_pad;
            let content_w = (win_w - SIDEBAR_W - content_pad * 2.0).max(240.0);
            graphics.text(
                self.active_tab.title(),
                Rect::xywh(content_x, 30.0, content_w, 32.0),
                Font::Title,
                t.text_primary.d2d(),
                false,
            );
            graphics.line(
                (SIDEBAR_W, HEADER_H - 4.0),
                (win_w, HEADER_H - 4.0),
                1.0,
                t.row_divider.d2d(),
            );

            // 4. 正文滚动区（带垂直边缘渐变模糊 with_vertical_fade_clip）
            let view_rect = Rect::xywh(
                SIDEBAR_W,
                HEADER_H,
                win_w - SIDEBAR_W,
                (win_h - HEADER_H).max(40.0),
            );
            let top_fade = if self.scroll.value > 2.0 { 20.0 } else { 0.0 };
            let bot_fade = if self.max_scroll > 2.0 && self.scroll.value < self.max_scroll - 2.0 {
                26.0
            } else {
                0.0
            };

            let toggle_progress: HashMap<&'static str, f32> = self
                .toggle_springs
                .iter()
                .map(|(&k, s)| (k, s.value))
                .collect();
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
                plugins_subtab: self.plugins_subtab,
                marketplace_query: &self.marketplace_query,
                marketplace_state: &self.marketplace_state,
                installing_plugin_id: self.installing_plugin_id.as_deref(),
                update_state: &self.update_state,
                lan_sms_token: &self.lan_sms_token,
                lan_sms_ip: &self.lan_sms_ip,
                lan_sms_candidates: &self.lan_sms_candidates,
                tailscale_ip: self.tailscale_ip.as_deref(),
                imap_has_password: self.imap_has_password,
                toggle_progress: &toggle_progress,
                hovered: self.hovered.as_ref(),
                open_dropdown: self.open_dropdown.as_ref(),
                inline_editor: self.inline_editor.as_ref(),
                open_widget_ids: &self.open_widget_ids,
                status_banner: self.status_banner.as_ref(),
            };

            let mut total_h = 0.0;
            let mut page_hits = Vec::with_capacity(64);
            graphics.with_vertical_fade_clip(view_rect, top_fade, bot_fade, || {
                total_h = draw_active_page(
                    graphics,
                    &t,
                    self.active_tab,
                    &page_ctx,
                    content_x,
                    HEADER_H + 14.0,
                    content_w,
                    self.scroll.value,
                    &mut page_hits,
                );
            });
            // 只保留视口内可点击命中区，避免滚出顶栏的控件被误点
            for mut h in page_hits {
                h.rect.top = h.rect.top.max(view_rect.top);
                h.rect.bottom = h.rect.bottom.min(view_rect.bottom);
                if h.rect.bottom > h.rect.top {
                    self.hits.push(h);
                }
            }

            let view_h = (view_rect.bottom - view_rect.top).max(1.0);
            self.max_scroll = (total_h - view_h).max(0.0);
            self.scroll.target = self.scroll.target.clamp(0.0, self.max_scroll);
            self.scroll.value = self.scroll.value.clamp(0.0, self.max_scroll);

            // 精致细滚动条
            if self.max_scroll > 1.0 {
                let ratio = (view_h / total_h.max(view_h)).clamp(0.08, 1.0);
                let thumb_h = (view_h * ratio).max(28.0);
                let frac = self.scroll.value / self.max_scroll;
                let ty = view_rect.top + 6.0 + frac * (view_h - thumb_h - 12.0).max(0.0);
                graphics.rounded(
                    Rect::xywh(win_w - 8.0, ty, 4.0, thumb_h),
                    2.0,
                    t.text_muted.with_alpha(0.35).d2d(),
                );
            }

            // 5. 顶层浮动下拉菜单
            if let Some(popup) = &self.open_dropdown {
                let _ = draw_dropdown_popup(
                    graphics,
                    &t,
                    popup,
                    self.dropdown_spring.value,
                    win_h,
                    self.hovered.as_ref(),
                    &mut self.hits,
                );
            }

            let _ = graphics.present();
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

            let config = load_config();
            let p = &config.personalization;
            let mut graphics = Graphics::new(
                hwnd,
                phys_w.max(1) as u32,
                phys_h.max(1) as u32,
                dpi,
                config.performance.gpu_preference,
                p.font_scale,
                p.bold_text,
                p.font_preset,
                &p.custom_font_family,
            )
            .map_err(|e| format!("DirectComposition Graphics init failed: {e}"))?;

            let can_capture = exclude_from_capture(hwnd);
            let mut app = NativeSettingsApp::new(hwnd, config, can_capture);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            trim_working_set();

            let mut win_w = init_w_dp;
            let mut win_h = init_h_dp;
            let mut cur_scale = scale;
            let mut dirty = true;
            let mut last_frame = Instant::now();
            let mut timer_guard = TimerPeriodGuard::new();

            loop {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        app.should_close = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    // 在四边系统缩放模态循环期间（阻塞于 DispatchMessageW 内部），
                    // 由 8ms WM_TIMER 回调即时同步尺寸并实时刷新左侧半透明背景，彻底告别卡死冻结。
                    let mut live_tick = || {
                        let mut wr = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut wr);
                        let w_px = (wr.right - wr.left).max(1) as u32;
                        let h_px = (wr.bottom - wr.top).max(1) as u32;
                        let dpi_now = GetDpiForWindow(hwnd).max(96);
                        let sc_now = dpi_now as f32 / 96.0;
                        let _ = graphics.resize(w_px, h_px, dpi_now);
                        cur_scale = sc_now;
                        win_w = w_px as f32 / sc_now;
                        win_h = h_px as f32 / sc_now;
                        let sidebar_w_px = (SIDEBAR_W * sc_now).round() as i32;
                        let phys = [wr.left, wr.top, wr.left + sidebar_w_px, wr.bottom];
                        if app.can_capture {
                            let _ = graphics.poll_gpu_backdrop(phys);
                        }
                        app.render(&mut graphics, win_w, win_h, cur_scale, 1.0 / 120.0);
                    };
                    let cb_ptr: *mut dyn FnMut() = &mut live_tick;
                    // SAFETY: cb_ptr 仅在本次 DispatchMessageW 同步调用期间有效，返回前立刻清零。
                    let cb_static: *mut (dyn FnMut() + 'static) = std::mem::transmute::<
                        *mut dyn FnMut(),
                        *mut (dyn FnMut() + 'static),
                    >(cb_ptr);
                    LIVE_SIZEMOVE_CB.with(|c| *c.borrow_mut() = Some(cb_static));
                    DispatchMessageW(&msg);
                    LIVE_SIZEMOVE_CB.with(|c| *c.borrow_mut() = None);
                }

                let drained: Vec<WinEvent> = EVENTS.with(|q| q.borrow_mut().drain(..).collect());
                for ev in drained {
                    match ev {
                        WinEvent::Move(mx, my) => {
                            app.pointer = (mx, my);
                            if let Some((start_cursor, start_win)) = app.dragging_window {
                                let mut cur_pt = POINT::default();
                                if GetCursorPos(&mut cur_pt).is_ok() {
                                    let nx = start_win.x + (cur_pt.x - start_cursor.x);
                                    let ny = start_win.y + (cur_pt.y - start_cursor.y);
                                    let _ = SetWindowPos(
                                        hwnd,
                                        None,
                                        nx,
                                        ny,
                                        0,
                                        0,
                                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                    );
                                    app.active_backdrop_until =
                                        Some(Instant::now() + Duration::from_millis(450));
                                    dirty = true;
                                }
                            } else if let Some((sid, rect)) = app.dragging_slider {
                                app.apply_slider(sid, rect, mx, &mut graphics);
                                dirty = true;
                            } else {
                                let next_hov = app.hit_at(mx, my).map(|(a, _)| a);
                                if next_hov != app.hovered {
                                    app.hovered = next_hov;
                                    dirty = true;
                                } else if app.theme().is_liquid
                                    && mx <= SIDEBAR_W
                                    && app.config.personalization.glass_specular_glint
                                {
                                    dirty = true;
                                }
                            }
                        }
                        WinEvent::Leave => {
                            if app.hovered.take().is_some() {
                                dirty = true;
                            }
                        }
                        WinEvent::Down(mx, my) => {
                            app.pointer = (mx, my);
                            let hit = app.hit_at(mx, my);
                            if let Some((act, rect)) = hit {
                                if let Action::Slider(sid) = act {
                                    app.dragging_slider = Some((sid, rect));
                                    app.apply_slider(sid, rect, mx, &mut graphics);
                                    dirty = true;
                                }
                            } else if app.open_dropdown.is_some() {
                                app.open_dropdown = None;
                                dirty = true;
                            } else if my < TOPBAR_H && mx < win_w - 128.0 {
                                // 非阻塞自绘顶栏拖动：全程不阻塞主循环，拖动时 120–240Hz 实时刷新左栏背景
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
                            if my < TOPBAR_H && mx < win_w - 128.0 && app.hit_at(mx, my).is_none() {
                                app.handle_action(Action::ToggleMaximize, &mut graphics);
                                dirty = true;
                            }
                        }
                        WinEvent::Up(mx, my) => {
                            app.pointer = (mx, my);
                            if app.dragging_window.take().is_some() {
                                app.active_backdrop_until =
                                    Some(Instant::now() + Duration::from_millis(350));
                                dirty = true;
                            } else if app.dragging_slider.take().is_some() {
                                dirty = true;
                            } else if let Some((act, _)) = app.hit_at(mx, my) {
                                if !matches!(act, Action::Slider(_)) {
                                    app.handle_action(act, &mut graphics);
                                    dirty = true;
                                }
                            }
                        }
                        WinEvent::Wheel(delta, mx, my) => {
                            let step = -(delta as f32 / 120.0) * 64.0;
                            if let Some(pop) = &mut app.open_dropdown {
                                let max_pop =
                                    ((pop.options.len() as f32 * 32.0 + 10.0) - 264.0).max(0.0);
                                pop.scroll = (pop.scroll + step * 0.6).clamp(0.0, max_pop);
                                dirty = true;
                            } else if mx >= SIDEBAR_W && my >= HEADER_H {
                                app.scroll.target =
                                    (app.scroll.target + step).clamp(0.0, app.max_scroll);
                                dirty = true;
                            }
                        }
                        WinEvent::Resize(w_px, h_px, new_dpi) => {
                            let _ = graphics.resize(w_px, h_px, new_dpi);
                            cur_scale = new_dpi as f32 / 96.0;
                            win_w = w_px as f32 / cur_scale;
                            win_h = h_px as f32 / cur_scale;
                            app.open_dropdown = None;
                            app.active_backdrop_until =
                                Some(Instant::now() + Duration::from_millis(450));
                            dirty = true;
                        }
                        WinEvent::Moved => {
                            app.active_backdrop_until =
                                Some(Instant::now() + Duration::from_millis(450));
                            dirty = true;
                        }
                        WinEvent::KeyDown(vk) => {
                            if app.handle_inline_keydown(vk, &mut graphics) {
                                dirty = true;
                            } else if vk == VK_ESCAPE.0 {
                                if app.open_dropdown.take().is_some() {
                                    dirty = true;
                                } else {
                                    app.should_close = true;
                                }
                            } else if vk == VK_UP.0 {
                                let next = app.active_tab.step(-1);
                                app.handle_action(Action::SelectTab(next), &mut graphics);
                                dirty = true;
                            } else if vk == VK_DOWN.0 {
                                let next = app.active_tab.step(1);
                                app.handle_action(Action::SelectTab(next), &mut graphics);
                                dirty = true;
                            } else if vk == b'W' as u16 && GetKeyState(VK_CONTROL.0 as i32) < 0 {
                                app.should_close = true;
                            }
                        }
                        WinEvent::Char(ch) => {
                            let mut buf = [0u8; 4];
                            let s = ch.encode_utf8(&mut buf);
                            if app.inline_insert_str(s) {
                                dirty = true;
                            }
                        }
                        WinEvent::SettingChange => {
                            let light = windows_prefers_light_theme();
                            if light != app.system_light {
                                app.system_light = light;
                                dirty = true;
                            }
                        }
                        WinEvent::Close => {
                            app.should_close = true;
                        }
                    }
                }

                if app.should_close {
                    break;
                }

                let now = Instant::now();
                let dt = now
                    .duration_since(last_frame)
                    .as_secs_f32()
                    .clamp(0.001, 0.05);
                last_frame = now;

                if app.poll_async(&mut graphics) {
                    dirty = true;
                }
                if app.step_springs(dt) {
                    dirty = true;
                }
                if app.active_tab == SettingsTab::Widgets
                    && now.duration_since(app.last_widget_probe) >= Duration::from_millis(650)
                    && app.refresh_open_widgets()
                {
                    dirty = true;
                }

                // 左侧实时桌面磨砂/液态玻璃高刷追踪（拖动/动效期满刷，静则 65ms 低开销检查）
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let phys_rect = [
                    wr.left,
                    wr.top,
                    wr.left + (SIDEBAR_W * cur_scale).round() as i32,
                    wr.top + (win_h * cur_scale).round() as i32,
                ];
                let backdrop_active = app.dragging_window.is_some()
                    || app.active_backdrop_until.is_some_and(|u| now < u);
                let hz = monitor_refresh_hz(hwnd);
                let poll_interval = if backdrop_active {
                    Duration::from_micros((1_000_000 / hz as u64).max(3_500))
                } else {
                    Duration::from_millis(65)
                };
                if app.can_capture && now.duration_since(app.last_live_poll) >= poll_interval {
                    app.last_live_poll = now;
                    if graphics.poll_gpu_backdrop(phys_rect) {
                        dirty = true;
                        app.active_backdrop_until = Some(now + Duration::from_millis(450));
                    }
                }

                if dirty {
                    app.render(&mut graphics, win_w, win_h, cur_scale, dt);
                    dirty = false;
                }

                let active_high_hz = app.is_animating()
                    || app.dragging_slider.is_some()
                    || app.dragging_window.is_some()
                    || app
                        .active_backdrop_until
                        .is_some_and(|u| Instant::now() < u);
                let has_async = app.update_rx.is_some()
                    || app.marketplace_rx.is_some()
                    || app.marketplace_op_rx.is_some();

                timer_guard.set_high_res(active_high_hz);
                let wait_ms = if active_high_hz {
                    (1000 / hz).max(4)
                } else if has_async {
                    32
                } else {
                    65
                };
                let _ =
                    MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }

            graphics.release_gpu_backdrop();
            let _ = DestroyWindow(hwnd);
            if !hicon_big.is_invalid() {
                let _ = DestroyIcon(hicon_big);
            }
            if !hicon_small.is_invalid() {
                let _ = DestroyIcon(hicon_small);
            }
            Ok(())
        }
    }
}
