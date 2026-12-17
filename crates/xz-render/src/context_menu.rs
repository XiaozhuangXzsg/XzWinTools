use std::{
    cell::RefCell,
    sync::OnceLock,
    time::{Duration, Instant},
};

use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Direct2D::Common::D2D1_COLOR_F, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent,
                TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
            },
            WindowsAndMessaging::*,
        },
    },
};
use xz_core::{AppConfig, SpringChannel, WallpaperPalette};

use crate::{
    backdrop::{exclude_from_capture, BackdropWorker, ScreenRect},
    dcomp::{color, Font, Graphics},
    geometry::Rect,
    liuli::resolve_liuli_surface,
    window::Timer,
};

const MENU_CLASS: PCWSTR = w!("XzIsland.Native.LiuliContextMenu");
const WM_MOUSELEAVE: u32 = 0x02A3;
const PAD_X: f32 = 8.0;
const PAD_Y: f32 = 8.0;
const ROW_H: f32 = 30.0;
const SEP_H: f32 = 9.0;
const HEADER_H: f32 = 22.0;

#[derive(Clone, Debug)]
pub(crate) enum MenuItem {
    Action {
        id: usize,
        label: String,
        checked: bool,
        danger: bool,
        enabled: bool,
    },
    Section(String),
    Separator,
}

impl MenuItem {
    pub(crate) fn action(id: usize, label: impl Into<String>, checked: bool) -> Self {
        Self::Action {
            id,
            label: label.into(),
            checked,
            danger: false,
            enabled: true,
        }
    }

    pub(crate) fn danger(id: usize, label: impl Into<String>) -> Self {
        Self::Action {
            id,
            label: label.into(),
            checked: false,
            danger: true,
            enabled: true,
        }
    }

    pub(crate) fn action_enabled(
        id: usize,
        label: impl Into<String>,
        checked: bool,
        enabled: bool,
    ) -> Self {
        Self::Action {
            id,
            label: label.into(),
            checked,
            danger: false,
            enabled,
        }
    }

    pub(crate) fn section(label: impl Into<String>) -> Self {
        Self::Section(label.into())
    }
}

#[derive(Clone, Debug)]
struct LayoutRow {
    index: usize,
    rect: Rect,
    action_id: Option<usize>,
    enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MenuOutcome {
    Selected(usize),
    Dismissed,
    ReopenAt(POINT),
}

#[derive(Clone, Copy, Debug)]
enum MenuEvent {
    Move(POINT),
    Leave,
    Down {
        pt: POINT,
        right: bool,
        middle: bool,
    },
    Up {
        pt: POINT,
        right: bool,
    },
    Close,
}

thread_local! {
    static MENU_EVENTS: RefCell<Vec<MenuEvent>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn menu_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || POINT {
        x: (lp.0 as i16) as i32,
        y: ((lp.0 >> 16) as i16) as i32,
    };
    let close = match msg {
        WM_ACTIVATE => wp.0 as u16 == WA_INACTIVE as u16,
        WM_KEYDOWN => wp.0 == usize::from(VK_ESCAPE.0),
        WM_KILLFOCUS | WM_CLOSE | WM_CANCELMODE | WM_DPICHANGED | WM_DISPLAYCHANGE => true,
        _ => false,
    };
    if close {
        MENU_EVENTS.with_borrow_mut(|q| q.push(MenuEvent::Close));
        return LRESULT(0);
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            MENU_EVENTS.with_borrow_mut(|q| q.push(MenuEvent::Move(pt())));
            let _ = unsafe {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                })
            };
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            MENU_EVENTS.with_borrow_mut(|q| q.push(MenuEvent::Leave));
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            MENU_EVENTS.with_borrow_mut(|q| {
                q.push(MenuEvent::Down {
                    pt: pt(),
                    right: false,
                    middle: false,
                })
            });
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            MENU_EVENTS.with_borrow_mut(|q| {
                q.push(MenuEvent::Down {
                    pt: pt(),
                    right: true,
                    middle: false,
                })
            });
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            MENU_EVENTS.with_borrow_mut(|q| {
                q.push(MenuEvent::Down {
                    pt: pt(),
                    right: false,
                    middle: true,
                })
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            MENU_EVENTS.with_borrow_mut(|q| {
                q.push(MenuEvent::Up {
                    pt: pt(),
                    right: false,
                })
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            MENU_EVENTS.with_borrow_mut(|q| {
                q.push(MenuEvent::Up {
                    pt: pt(),
                    right: true,
                })
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn rect_contains(rect: RECT, pt: POINT) -> bool {
    pt.x >= rect.left && pt.x < rect.right && pt.y >= rect.top && pt.y < rect.bottom
}

fn classify_outside_press(
    pt: POINT,
    menu_rect: RECT,
    owner_rect: Option<RECT>,
    right_button: bool,
    owner_hit: bool,
) -> Option<MenuOutcome> {
    if rect_contains(menu_rect, pt) {
        return None;
    }
    if right_button && owner_hit && owner_rect.is_some_and(|r| rect_contains(r, pt)) {
        Some(MenuOutcome::ReopenAt(pt))
    } else {
        Some(MenuOutcome::Dismissed)
    }
}

fn key_pressed(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

fn point_hits_owner(owner: HWND, screen_pt: POINT) -> (Option<RECT>, bool) {
    let mut owner_rect = RECT::default();
    let has_rect = unsafe { GetWindowRect(owner, &mut owner_rect) }.is_ok();
    if !has_rect {
        return (None, false);
    }
    let under = unsafe { WindowFromPoint(screen_pt) };
    let owner_hit = under == owner || unsafe { GetAncestor(under, GA_ROOT) } == owner;
    (Some(owner_rect), owner_hit)
}

fn measure_menu(items: &[MenuItem]) -> (f32, f32, Vec<LayoutRow>) {
    let max_chars = items
        .iter()
        .map(|item| match item {
            MenuItem::Action { label, .. } | MenuItem::Section(label) => label
                .chars()
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum::<usize>(),
            MenuItem::Separator => 0,
        })
        .max()
        .unwrap_or(10);
    let width = ((max_chars as f32) * 7.6 + 58.0).clamp(196.0, 268.0);
    let mut y = PAD_Y;
    let mut rows = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let h = match item {
            MenuItem::Action { .. } => ROW_H,
            MenuItem::Section(_) => HEADER_H,
            MenuItem::Separator => SEP_H,
        };
        let rect = Rect::xywh(PAD_X, y, width - PAD_X * 2.0, h);
        let (action_id, enabled) = match item {
            MenuItem::Action { id, enabled, .. } => (Some(*id), *enabled),
            _ => (None, false),
        };
        rows.push(LayoutRow {
            index,
            rect,
            action_id,
            enabled,
        });
        y += h;
    }
    let height = y + PAD_Y;
    (width, height, rows)
}

fn place_menu(work: RECT, cursor: POINT, width: i32, height: i32) -> (POINT, bool) {
    let opens_up = cursor.y + height > work.bottom && cursor.y - height >= work.top;
    let y = if opens_up {
        cursor.y - height
    } else {
        cursor.y
    };
    let x = if cursor.x + width > work.right && cursor.x - width >= work.left {
        cursor.x - width
    } else {
        cursor.x
    };
    let clamped_x = x.clamp(work.left + 6, (work.right - width - 6).max(work.left + 6));
    let clamped_y = y.clamp(work.top + 6, (work.bottom - height - 6).max(work.top + 6));
    (
        POINT {
            x: clamped_x,
            y: clamped_y,
        },
        opens_up,
    )
}

fn work_area_for(pt: POINT) -> (RECT, u32) {
    unsafe {
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let rect = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (rect, dx.max(96))
    }
}

/// Displays a silky Liuli frosted-glass popup menu with Q-bounce open scaling, smooth mercury
/// hover highlight tracking, and real-time cubic-blurred backdrop (zero Win32 HMENU).
/// Clicking anywhere outside dismisses immediately without firing underlying owner buttons;
/// right-clicking another spot on `owner` returns `MenuOutcome::ReopenAt(pt)` so callers can
/// seamlessly open a fresh menu for the newly targeted item.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_liuli_context_menu(
    owner: HWND,
    cursor: POINT,
    items: &[MenuItem],
    light: bool,
    pure_black: bool,
    app_cfg: &AppConfig,
    palette: &WallpaperPalette,
) -> Result<MenuOutcome> {
    if items.is_empty() {
        return Ok(MenuOutcome::Dismissed);
    }
    static READY: OnceLock<Result<()>> = OnceLock::new();
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }?.0);
    READY
        .get_or_init(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(menu_wndproc),
                hInstance: instance,
                lpszClassName: MENU_CLASS,
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
                ..Default::default()
            };
            if unsafe { RegisterClassW(&class) } == 0 {
                return Err(Error::from_win32());
            }
            Ok(())
        })
        .clone()?;

    let (w_dp, h_dp, rows) = measure_menu(items);
    let (work, dpi) = work_area_for(cursor);
    let sc = dpi as f32 / 96.0;
    let phys_w = ((w_dp + 12.0) * sc).ceil() as i32;
    let phys_h = ((h_dp + 12.0) * sc).ceil() as i32;
    let (pos, opens_up) = place_menu(work, cursor, phys_w, phys_h);

    MENU_EVENTS.with_borrow_mut(Vec::clear);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            MENU_CLASS,
            w!("XzIsland Menu"),
            WS_POPUP,
            pos.x,
            pos.y,
            phys_w,
            phys_h,
            owner,
            None,
            instance,
            None,
        )?
    };

    struct MenuGuard(HWND);
    impl Drop for MenuGuard {
        fn drop(&mut self) {
            unsafe {
                if GetCapture() == self.0 {
                    let _ = ReleaseCapture();
                }
                let _ = DestroyWindow(self.0);
            }
            MENU_EVENTS.with_borrow_mut(Vec::clear);
        }
    }
    let _guard = MenuGuard(hwnd);
    let can_capture = exclude_from_capture(hwnd);

    let mut graphics = Graphics::new(
        hwnd,
        phys_w as u32,
        phys_h as u32,
        dpi,
        app_cfg.performance.gpu_preference,
        1.0,
        false,
        app_cfg.personalization.font_preset,
        &app_cfg.personalization.custom_font_family,
    )?;

    let backdrop = BackdropWorker::new();
    let region = ScreenRect {
        x: pos.x,
        y: pos.y,
        width: phys_w,
        height: phys_h,
    };
    let gp = &app_cfg.personalization;
    backdrop.configure_liuli(
        can_capture.then_some(region),
        gp.liuli_blur_strength,
        gp.liuli_saturation,
        true,
        true,
    );
    let mut last_seq = 0u64;

    let mut open_spring = SpringChannel::new(0.0);
    open_spring.target = 100.0;
    open_spring.velocity = 280.0;
    let mut hover_y = SpringChannel::new(PAD_Y);
    let mut hover_alpha = SpringChannel::new(0.0);
    let mut hovered_row: Option<usize> = None;
    let mut last_step = Instant::now();
    let motion = gp.enable_liquid_motion;
    if !motion {
        open_spring = SpringChannel::new(100.0);
    }

    let liuli = resolve_liuli_surface(
        light,
        pure_black,
        (gp.liuli_glass_opacity + 0.14).clamp(0.46, 0.88),
        gp.liuli_rim_glow,
        gp.liuli_dynamic_color,
        palette,
    );

    let card_origin = (6.0_f32, 6.0_f32);
    let draw_frame = |graphics: &mut Graphics,
                      backdrop_sample: Option<(u64, ScreenRect)>,
                      open_val: f32,
                      hover_y_val: f32,
                      hover_a_val: f32,
                      hovered_idx: Option<usize>|
     -> Result<()> {
        let open_t = (open_val / 100.0).clamp(0.0, 1.06);
        let scale = (0.90 + 0.10 * open_t).clamp(0.88, 1.02);
        let dir = if opens_up { 1.0 } else { -1.0 };
        let offset_y = (1.0 - open_t) * 9.0 * dir;
        let alpha = open_t.clamp(0.0, 1.0);

        graphics.begin();
        let use_layer = ((scale - 1.0).abs() > 0.0015 || offset_y.abs() > 0.1 || alpha < 0.995)
            && graphics.begin_content_layer()?;

        let card = Rect::xywh(card_origin.0, card_origin.1, w_dp, h_dp);
        graphics.draw_liuli_rounded_card(
            card,
            14.0,
            backdrop_sample,
            sc,
            liuli.acrylic_tint,
            liuli.rim_top,
            liuli.rim_bottom,
            liuli.glow_color,
            (liuli.shadow_alpha + 0.12).min(0.42),
        );

        // Smooth sliding mercury hover highlight capsule
        if hover_a_val > 0.01 {
            let pill = Rect::xywh(
                card.left + PAD_X,
                card.top + hover_y_val,
                w_dp - PAD_X * 2.0,
                ROW_H,
            );
            let is_danger = hovered_idx.is_some_and(|idx| {
                matches!(items.get(idx), Some(MenuItem::Action { danger: true, .. }))
            });
            let highlight = if is_danger {
                color(0xF87171, 0.18 * hover_a_val)
            } else {
                D2D1_COLOR_F {
                    a: (if light { 0.14 } else { 0.18 }) * hover_a_val,
                    ..liuli.brand
                }
            };
            graphics.rounded(pill, 8.0, highlight);
            graphics.border(
                pill,
                8.0,
                D2D1_COLOR_F {
                    a: (if light { 0.24 } else { 0.20 }) * hover_a_val,
                    ..liuli.rim_top
                },
                false,
            );
        }

        for row in &rows {
            let r = Rect::xywh(
                card.left + row.rect.left,
                card.top + row.rect.top,
                row.rect.right - row.rect.left,
                row.rect.bottom - row.rect.top,
            );
            match &items[row.index] {
                MenuItem::Separator => {
                    let cy = (r.top + r.bottom) * 0.5;
                    graphics.line(
                        (r.left + 8.0, cy),
                        (r.right - 8.0, cy),
                        1.0,
                        D2D1_COLOR_F {
                            a: if light { 0.12 } else { 0.14 },
                            ..liuli.ink
                        },
                    );
                }
                MenuItem::Section(title) => {
                    graphics.text_crisp(
                        title,
                        Rect::xywh(r.left + 10.0, r.top + 3.0, r.right - r.left - 16.0, 16.0),
                        Font::Small,
                        D2D1_COLOR_F {
                            a: 0.72,
                            ..liuli.secondary
                        },
                        false,
                        light,
                    );
                }
                MenuItem::Action {
                    label,
                    checked,
                    danger,
                    enabled,
                    ..
                } => {
                    let text_color = if !enabled {
                        D2D1_COLOR_F {
                            a: 0.42,
                            ..liuli.secondary
                        }
                    } else if *danger {
                        color(0xF87171, 1.0)
                    } else {
                        liuli.ink
                    };
                    if *checked {
                        let cy = (r.top + r.bottom) * 0.5;
                        graphics.rounded(
                            Rect::xywh(r.left + 10.0, cy - 3.5, 7.0, 7.0),
                            3.5,
                            liuli.brand,
                        );
                    }
                    graphics.text_crisp(
                        label,
                        Rect::xywh(r.left + 25.0, r.top + 5.0, r.right - r.left - 34.0, 20.0),
                        Font::Ui,
                        text_color,
                        false,
                        light,
                    );
                }
            }
        }

        if use_layer {
            let anchor = (
                card.left + w_dp * 0.5,
                if opens_up { card.bottom } else { card.top },
            );
            graphics.composite_content_layer_offset(None, anchor, (0.0, offset_y), scale, alpha)?;
        }

        graphics.present()
    };

    draw_frame(
        &mut graphics,
        None,
        open_spring.value,
        hover_y.value,
        0.0,
        None,
    )?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetCapture(hwnd);
    }

    let menu_screen_rect = RECT {
        left: pos.x,
        top: pos.y,
        right: pos.x + phys_w,
        bottom: pos.y + phys_h,
    };
    let mut prev_l = key_pressed(VK_LBUTTON.0);
    let mut prev_r = key_pressed(VK_RBUTTON.0);
    let mut prev_m = key_pressed(VK_MBUTTON.0);
    let mut pressed_in_menu = false;

    let timer = Timer::new();
    let mut dirty = true;
    let opened_at = Instant::now();
    loop {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return Ok(MenuOutcome::Dismissed);
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let events = MENU_EVENTS.with_borrow_mut(std::mem::take);
        for ev in events {
            match ev {
                MenuEvent::Close => {
                    // Ignore spurious focus loss within the first 60ms of spawning.
                    if opened_at.elapsed() >= Duration::from_millis(60) {
                        return Ok(MenuOutcome::Dismissed);
                    }
                }
                MenuEvent::Leave => {
                    hovered_row = None;
                    hover_alpha.target = 0.0;
                    dirty = true;
                }
                MenuEvent::Move(pt) => {
                    let lx = pt.x as f32 / sc - card_origin.0;
                    let ly = pt.y as f32 / sc - card_origin.1;
                    let inside_card = lx >= 0.0 && lx <= w_dp && ly >= 0.0 && ly <= h_dp;
                    let hit = inside_card.then(|| {
                        rows.iter()
                            .find(|r| r.action_id.is_some() && r.enabled && r.rect.contains(lx, ly))
                    });
                    if let Some(Some(row)) = hit {
                        if hovered_row.is_none() {
                            hover_y.value = row.rect.top;
                            hover_y.velocity = 0.0;
                        }
                        hovered_row = Some(row.index);
                        hover_y.target = row.rect.top;
                        hover_alpha.target = 1.0;
                    } else {
                        hovered_row = None;
                        hover_alpha.target = 0.0;
                    }
                    dirty = true;
                }
                MenuEvent::Down { pt, right, middle } => {
                    let mut screen_pt = pt;
                    let _ = unsafe { ClientToScreen(hwnd, &mut screen_pt) };
                    let (owner_rect, owner_hit) = point_hits_owner(owner, screen_pt);
                    if let Some(outcome) = classify_outside_press(
                        screen_pt,
                        menu_screen_rect,
                        owner_rect,
                        right && !middle,
                        owner_hit,
                    ) {
                        return Ok(outcome);
                    }
                    pressed_in_menu = true;
                }
                MenuEvent::Up { pt, right } => {
                    let lx = pt.x as f32 / sc - card_origin.0;
                    let ly = pt.y as f32 / sc - card_origin.1;
                    let inside_card = lx >= 0.0 && lx <= w_dp && ly >= 0.0 && ly <= h_dp;
                    if inside_card {
                        if let Some(row) = rows
                            .iter()
                            .find(|r| r.action_id.is_some() && r.enabled && r.rect.contains(lx, ly))
                        {
                            if let Some(id) = row.action_id {
                                return Ok(MenuOutcome::Selected(id));
                            }
                        }
                    } else if pressed_in_menu && !right {
                        return Ok(MenuOutcome::Dismissed);
                    }
                    pressed_in_menu = false;
                }
            }
        }

        // Cross-process global mouse edge guard: guarantees clicking the desktop, taskbar, or any
        // other app dismisses the menu immediately even when Windows denies SetForegroundWindow
        // to our background desktop-layer widget process.
        let l_now = key_pressed(VK_LBUTTON.0);
        let r_now = key_pressed(VK_RBUTTON.0);
        let m_now = key_pressed(VK_MBUTTON.0);
        let l_edge = l_now && !prev_l;
        let r_edge = r_now && !prev_r;
        let m_edge = m_now && !prev_m;
        prev_l = l_now;
        prev_r = r_now;
        prev_m = m_now;
        if (l_edge || r_edge || m_edge) && opened_at.elapsed() >= Duration::from_millis(25) {
            let mut screen_pt = POINT::default();
            if unsafe { GetCursorPos(&mut screen_pt) }.is_ok() {
                let (owner_rect, owner_hit) = point_hits_owner(owner, screen_pt);
                if let Some(outcome) = classify_outside_press(
                    screen_pt,
                    menu_screen_rect,
                    owner_rect,
                    r_edge && !l_edge && !m_edge,
                    owner_hit,
                ) {
                    return Ok(outcome);
                }
            }
        }

        let animating = open_spring.is_moving() || hover_y.is_moving() || hover_alpha.is_moving();
        if animating {
            let now = Instant::now();
            let dt = now
                .saturating_duration_since(last_step)
                .as_secs_f32()
                .clamp(0.001, 0.04);
            last_step = now;
            if motion {
                open_spring.step_tuned(dt, 440.0, 0.72);
                hover_y.step_tuned(dt, 520.0, 0.80);
                hover_alpha.step_tuned(dt, 420.0, 0.84);
            } else {
                open_spring = SpringChannel::new(100.0);
                hover_y = SpringChannel::new(hover_y.target);
                hover_alpha = SpringChannel::new(hover_alpha.target);
            }
            dirty = true;
        } else {
            last_step = Instant::now();
        }

        let backdrop_sample = {
            let guard = backdrop.frame.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sample) = guard.as_ref().filter(|f| f.region() == region) {
                if sample.seq != last_seq {
                    graphics.update_backdrop(sample)?;
                    last_seq = sample.seq;
                    dirty = true;
                }
                Some((
                    sample.seq,
                    ScreenRect {
                        x: 0,
                        y: 0,
                        width: region.width,
                        height: region.height,
                    },
                ))
            } else {
                None
            }
        };

        if dirty {
            draw_frame(
                &mut graphics,
                backdrop_sample,
                open_spring.value,
                hover_y.value,
                hover_alpha.value.clamp(0.0, 1.0),
                hovered_row,
            )?;
            dirty = false;
        }

        let wait_ms = if open_spring.is_moving() || hover_y.is_moving() || hover_alpha.is_moving() {
            8
        } else {
            16
        };
        timer.wait(Duration::from_millis(wait_ms), false)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_menu_placement_stays_inside_negative_work_area() {
        let work = RECT {
            left: -1920,
            top: -1080,
            right: 0,
            bottom: -40,
        };
        let (pt, opens_up) = place_menu(work, POINT { x: -20, y: -50 }, 220, 240);
        assert!(opens_up);
        assert!(pt.x >= work.left && pt.x + 220 <= work.right);
        assert!(pt.y >= work.top && pt.y + 240 <= work.bottom);
    }

    #[test]
    fn context_menu_measure_and_springs_settle_cleanly() {
        let items = vec![
            MenuItem::section("排序"),
            MenuItem::action(1, "按名称", true),
            MenuItem::Separator,
            MenuItem::danger(2, "关闭悬浮窗"),
        ];
        let (w, h, rows) = measure_menu(&items);
        assert!(w >= 196.0);
        assert!(h > 90.0);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1].action_id, Some(1));
        assert_eq!(rows[3].action_id, Some(2));

        let mut open = SpringChannel::new(0.0);
        open.target = 100.0;
        open.velocity = 280.0;
        for _ in 0..90 {
            open.step_tuned(0.008, 440.0, 0.72);
        }
        assert!(!open.is_moving());
    }

    #[test]
    fn outside_press_dismisses_on_left_and_reopens_only_on_owner_right_click() {
        let menu = RECT {
            left: 200,
            top: 200,
            right: 420,
            bottom: 460,
        };
        let owner = RECT {
            left: 100,
            top: 100,
            right: 520,
            bottom: 520,
        };
        assert_eq!(
            classify_outside_press(POINT { x: 260, y: 260 }, menu, Some(owner), false, true),
            None
        );
        assert_eq!(
            classify_outside_press(POINT { x: 140, y: 140 }, menu, Some(owner), false, true),
            Some(MenuOutcome::Dismissed)
        );
        assert_eq!(
            classify_outside_press(POINT { x: 140, y: 140 }, menu, Some(owner), true, true),
            Some(MenuOutcome::ReopenAt(POINT { x: 140, y: 140 }))
        );
        assert_eq!(
            classify_outside_press(POINT { x: 140, y: 140 }, menu, Some(owner), true, false),
            Some(MenuOutcome::Dismissed)
        );
        assert_eq!(
            classify_outside_press(POINT { x: 20, y: 20 }, menu, Some(owner), true, false),
            Some(MenuOutcome::Dismissed)
        );
    }
}
