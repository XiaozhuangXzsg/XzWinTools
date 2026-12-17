//! Unified pure-Rust DirectComposition + Direct2D Liuli / Liquid Glass floating input dialogs.
//!
//! Replaces ALL legacy Windows GDI gray-frame `WS_CAPTION + EDIT + LISTBOX` dialogs across
//! the entire workspace (Dynamic Island, Desktop Floating Widgets, Weather City Search, and
//! Settings Center) with one cohesive borderless glass surface supporting full CJK IME input.

use std::{
    cell::RefCell,
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Direct2D::Common::D2D1_COLOR_F, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                EnableWindow, IsWindowEnabled, ReleaseCapture, SetCapture, TrackMouseEvent,
                TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_RETURN, VK_UP,
            },
            WindowsAndMessaging::*,
        },
    },
};
use xz_bridges::weather::{search_weather_locations, WeatherLocationOption};
use xz_core::{load_config, SpringChannel, UiLang};

use crate::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
    ime_input::{
        draw_inline_input_box, force_focus_window_for_ime, position_ime_window,
        read_ime_composition, InlineTextBuffer, TextKeyOutcome, WM_IME_COMPOSITION,
        WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION,
    },
    window::Timer,
};

const DIALOG_CLASS: PCWSTR = w!("XzIsland.Native.LiuliDialog");
const WM_MOUSELEAVE: u32 = 0x02A3;

pub struct TextDialogSpec<'a> {
    pub title: &'a str,
    pub hint: &'a str,
    pub initial: &'a str,
    pub placeholder: &'a str,
    pub confirm_label: &'a str,
    pub cancel_label: &'a str,
    pub multiline: bool,
    pub masked: bool,
    pub dark_mode: bool,
    pub accent_rgb: u32,
}

#[derive(Clone, Debug)]
enum DlgEvent {
    Move(POINT),
    Leave,
    Down(POINT),
    Up(POINT),
    DblClick(POINT),
    Wheel(i16),
    KeyDown(u16),
    Char(u16),
    ImeStart,
    ImeComp(String),
    ImeEnd,
    Deactivate,
    DpiChanged(u32, RECT),
    Close,
    Paint,
}

thread_local! {
    static DLG_EVENTS: RefCell<Vec<DlgEvent>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn liuli_dlg_wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let pt = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let push = |ev: DlgEvent| DLG_EVENTS.with_borrow_mut(|q| q.push(ev));
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            push(DlgEvent::Paint);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            push(DlgEvent::Move(pt()));
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            push(DlgEvent::Leave);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            push(DlgEvent::Down(pt()));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            push(DlgEvent::Up(pt()));
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            push(DlgEvent::DblClick(pt()));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            push(DlgEvent::Wheel(((wp.0 >> 16) & 0xFFFF) as i16));
            LRESULT(0)
        }
        WM_KEYDOWN => {
            push(DlgEvent::KeyDown(wp.0 as u16));
            LRESULT(0)
        }
        WM_CHAR => {
            push(DlgEvent::Char(wp.0 as u16));
            LRESULT(0)
        }
        WM_IME_STARTCOMPOSITION => {
            push(DlgEvent::ImeStart);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_IME_COMPOSITION => {
            let comp = read_ime_composition(hwnd);
            push(DlgEvent::ImeComp(comp));
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_IME_ENDCOMPOSITION => {
            push(DlgEvent::ImeEnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 => {
            push(DlgEvent::Deactivate);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DPICHANGED => {
            let new_dpi = (wp.0 & 0xFFFF) as u32;
            let rect = if lp.0 != 0 {
                unsafe { *(lp.0 as *const RECT) }
            } else {
                RECT::default()
            };
            push(DlgEvent::DpiChanged(new_dpi.max(96), rect));
            LRESULT(0)
        }
        WM_CLOSE => {
            push(DlgEvent::Close);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn ensure_dialog_class() -> Option<HINSTANCE> {
    static REG: OnceLock<()> = OnceLock::new();
    let inst = HINSTANCE(unsafe { GetModuleHandleW(None) }.ok()?.0);
    REG.get_or_init(|| {
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(liuli_dlg_wndproc),
            hInstance: inst,
            lpszClassName: DIALOG_CLASS,
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }
    });
    Some(inst)
}

fn monitor_work_and_dpi(owner: HWND) -> (RECT, u32) {
    let mut pt = POINT::default();
    if !owner.0.is_null() {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(owner, &mut rc) }.is_ok() {
            pt = POINT {
                x: (rc.left + rc.right) / 2,
                y: (rc.top + rc.bottom) / 2,
            };
        }
    } else {
        let _ = unsafe { GetCursorPos(&mut pt) };
    }
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    };
    let mut dx = 96u32;
    let mut dy = 96u32;
    let dpi = if !owner.0.is_null() {
        let d = unsafe { GetDpiForWindow(owner) };
        if d >= 96 {
            d
        } else if unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) }.is_ok() {
            dx.max(96)
        } else {
            96
        }
    } else if unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) }.is_ok() {
        dx.max(96)
    } else {
        96
    };
    (work, dpi)
}

fn centered_origin(owner: HWND, work: RECT, w_px: i32, h_px: i32) -> (i32, i32) {
    let (cx, cy) = if !owner.0.is_null() {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(owner, &mut rc) }.is_ok() && rc.right > rc.left {
            ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2)
        } else {
            ((work.left + work.right) / 2, (work.top + work.bottom) / 2)
        }
    } else {
        ((work.left + work.right) / 2, (work.top + work.bottom) / 2)
    };
    let x = (cx - w_px / 2).clamp(work.left + 16, (work.right - w_px - 16).max(work.left + 16));
    let y = (cy - h_px / 2).clamp(work.top + 16, (work.bottom - h_px - 16).max(work.top + 16));
    (x, y)
}

struct DialogPalette {
    light: bool,
    surface: D2D1_COLOR_F,
    surface_top_glow: D2D1_COLOR_F,
    rim: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    btn_secondary: D2D1_COLOR_F,
    btn_secondary_hov: D2D1_COLOR_F,
    row_bg: D2D1_COLOR_F,
    row_sel: D2D1_COLOR_F,
}

impl DialogPalette {
    fn new(dark_mode: bool, accent_rgb: u32) -> Self {
        let light = !dark_mode;
        let accent = color(accent_rgb, 1.0);
        if light {
            Self {
                light: true,
                surface: color(0xF5F7FC, 0.94),
                surface_top_glow: color(0xFFFFFF, 0.72),
                rim: color(0x0F172A, 0.14),
                ink: color(0x0F172A, 0.96),
                muted: color(0x475569, 0.86),
                accent,
                btn_secondary: color(0x0F172A, 0.07),
                btn_secondary_hov: color(0x0F172A, 0.13),
                row_bg: color(0xFFFFFF, 0.62),
                row_sel: D2D1_COLOR_F { a: 0.16, ..accent },
            }
        } else {
            Self {
                light: false,
                surface: color(0x141923, 0.94),
                surface_top_glow: color(0xFFFFFF, 0.075),
                rim: color(0xFFFFFF, 0.18),
                ink: color(0xF3F6FB, 0.96),
                muted: color(0x94A3B8, 0.88),
                accent,
                btn_secondary: color(0xFFFFFF, 0.09),
                btn_secondary_hov: color(0xFFFFFF, 0.16),
                row_bg: color(0x1E2534, 0.66),
                row_sel: D2D1_COLOR_F { a: 0.24, ..accent },
            }
        }
    }
}

fn draw_glass_shell(g: &Graphics, w: f32, h: f32, p: &DialogPalette) {
    let card = Rect::xywh(1.0, 1.0, w - 2.0, h - 2.0);
    g.rounded(card, 18.0, p.surface);
    // Subtle top specular glass band
    g.rounded(
        Rect::xywh(2.0, 2.0, w - 4.0, 44.0),
        17.0,
        p.surface_top_glow,
    );
    g.border_width(card, 18.0, 1.0, p.rim);
}

fn draw_pill_button(
    g: &Graphics,
    rect: Rect,
    label: &str,
    primary: bool,
    hovered: bool,
    p: &DialogPalette,
) {
    let bg = if primary {
        D2D1_COLOR_F {
            r: (p.accent.r + if hovered { 0.06 } else { 0.0 }).min(1.0),
            g: (p.accent.g + if hovered { 0.06 } else { 0.0 }).min(1.0),
            b: (p.accent.b + if hovered { 0.06 } else { 0.0 }).min(1.0),
            a: 0.96,
        }
    } else if hovered {
        p.btn_secondary_hov
    } else {
        p.btn_secondary
    };
    g.rounded(rect, 10.0, bg);
    if !primary {
        g.border_width(rect, 10.0, 0.8, p.rim);
    }
    let ink = if primary {
        color(0xFFFFFF, 0.98)
    } else {
        p.ink
    };
    g.text_crisp(label, rect, Font::Small, ink, true, p.light);
}

/// Displays a sleek borderless DirectComposition Liuli/Liquid Glass text input dialog.
pub fn show_liuli_text_dialog(owner: HWND, spec: TextDialogSpec<'_>) -> Option<String> {
    let inst = ensure_dialog_class()?;
    let (work, mut dpi) = monitor_work_and_dpi(owner);
    let mut sc = dpi as f32 / 96.0;
    let w_dp: f32 = 432.0;
    let h_dp: f32 = if spec.multiline { 286.0 } else { 184.0 };
    let mut w_px = (w_dp * sc).ceil() as i32;
    let mut h_px = (h_dp * sc).ceil() as i32;
    let (mut win_x, mut win_y) = centered_origin(owner, work, w_px, h_px);

    let title_w: Vec<u16> = spec.title.encode_utf16().chain([0]).collect();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            DIALOG_CLASS,
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            win_x,
            win_y,
            w_px,
            h_px,
            owner,
            None,
            inst,
            None,
        )
    }
    .ok()?;

    let app_cfg = load_config();
    let mut graphics = match Graphics::new(
        hwnd,
        w_px.max(1) as u32,
        h_px.max(1) as u32,
        dpi,
        app_cfg.performance.gpu_preference,
        1.0,
        false,
        app_cfg.personalization.font_preset,
        &app_cfg.personalization.custom_font_family,
    ) {
        Ok(g) => g,
        Err(_) => {
            let _ = unsafe { DestroyWindow(hwnd) };
            return None;
        }
    };

    let pal = DialogPalette::new(spec.dark_mode, spec.accent_rgb);
    let mut buf = InlineTextBuffer::new(spec.initial, spec.multiline, spec.masked);
    if !spec.initial.is_empty() && !spec.multiline {
        buf.select_all();
    }
    let mut open_spring = SpringChannel::new(0.0);
    open_spring.target = 1.0;

    let close_r = Rect::xywh(w_dp - 36.0, 12.0, 24.0, 24.0);
    let input_h = if spec.multiline { 132.0 } else { 36.0 };
    let input_r = Rect::xywh(20.0, 74.0, w_dp - 40.0, input_h);
    let btn_y = h_dp - 48.0;
    let ok_r = Rect::xywh(w_dp - 20.0 - 84.0, btn_y, 84.0, 32.0);
    let cancel_r = Rect::xywh(ok_r.left - 10.0 - 78.0, btn_y, 78.0, 32.0);
    let drag_bar = Rect::xywh(0.0, 0.0, w_dp - 44.0, 44.0);

    let mut pointer: Option<(f32, f32)> = None;
    let mut tracking = false;
    let mut dragging: Option<(POINT, i32, i32)> = None;
    let mut caret_dp = (input_r.left + 12.0, input_r.bottom + 2.0);
    let mut last_step = Instant::now();
    let mut result: Option<String> = None;
    let mut accepted = false;
    let mut closing = false;
    let mut dirty = true;

    let owner_was_enabled = !owner.0.is_null() && unsafe { IsWindowEnabled(owner) }.as_bool();
    if owner_was_enabled {
        unsafe {
            let _ = EnableWindow(owner, false);
        }
    }
    DLG_EVENTS.with_borrow_mut(Vec::clear);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    force_focus_window_for_ime(hwnd);

    let timer = Timer::new();
    let mut msg = MSG::default();
    let mut last_blink = Instant::now();
    let mut deferred_quit: Option<i32> = None;

    loop {
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                deferred_quit = Some(msg.wParam.0 as i32);
                closing = true;
                open_spring.value = 0.0;
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let events = DLG_EVENTS.with_borrow_mut(std::mem::take);
        for ev in events {
            match ev {
                DlgEvent::Move(p) => {
                    if !tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = unsafe { TrackMouseEvent(&mut tme) };
                        tracking = true;
                    }
                    if let Some((start_scr, ox, oy)) = dragging {
                        let mut cur = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        win_x = ox + (cur.x - start_scr.x);
                        win_y = oy + (cur.y - start_scr.y);
                        unsafe {
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                win_x,
                                win_y,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                    }
                    pointer = Some((p.x as f32 / sc, p.y as f32 / sc));
                    dirty = true;
                }
                DlgEvent::Leave => {
                    tracking = false;
                    pointer = None;
                    dirty = true;
                }
                DlgEvent::Down(p) => {
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    pointer = Some((lx, ly));
                    if drag_bar.contains(lx, ly) {
                        let mut scr = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut scr) };
                        dragging = Some((scr, win_x, win_y));
                    } else if input_r.contains(lx, ly) {
                        force_focus_window_for_ime(hwnd);
                        buf.selection_anchor = None;
                        buf.cursor = buf.text.len();
                        buf.blink_since = Instant::now();
                        dirty = true;
                    }
                }
                DlgEvent::Up(p) => {
                    let was_dragging = dragging.take().is_some();
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    if !was_dragging {
                        if ok_r.contains(lx, ly) {
                            accepted = true;
                            result = Some(buf.text.clone());
                            closing = true;
                            open_spring.target = 0.0;
                        } else if cancel_r.contains(lx, ly) || close_r.contains(lx, ly) {
                            closing = true;
                            open_spring.target = 0.0;
                        }
                    }
                    dirty = true;
                }
                DlgEvent::DblClick(p) => {
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    if input_r.contains(lx, ly) {
                        buf.select_all();
                        dirty = true;
                    }
                }
                DlgEvent::KeyDown(vk) => match buf.handle_keydown(vk) {
                    TextKeyOutcome::Submit => {
                        accepted = true;
                        result = Some(buf.text.clone());
                        closing = true;
                        open_spring.target = 0.0;
                        dirty = true;
                    }
                    TextKeyOutcome::Cancel => {
                        closing = true;
                        open_spring.target = 0.0;
                        dirty = true;
                    }
                    TextKeyOutcome::Changed => dirty = true,
                    TextKeyOutcome::None => {}
                },
                DlgEvent::Char(unit) => {
                    if buf.push_utf16_unit(unit) {
                        dirty = true;
                    }
                }
                DlgEvent::ImeStart => {
                    position_ime_window(hwnd, (caret_dp.0 * sc) as i32, (caret_dp.1 * sc) as i32);
                }
                DlgEvent::ImeComp(comp) => {
                    position_ime_window(hwnd, (caret_dp.0 * sc) as i32, (caret_dp.1 * sc) as i32);
                    buf.set_ime_comp(comp);
                    dirty = true;
                }
                DlgEvent::ImeEnd => {
                    buf.clear_ime_comp();
                    dirty = true;
                }
                DlgEvent::DpiChanged(new_dpi, suggested) => {
                    dpi = new_dpi.max(96);
                    sc = dpi as f32 / 96.0;
                    let nw = (w_dp * sc).ceil() as i32;
                    let nh = (h_dp * sc).ceil() as i32;
                    w_px = nw;
                    h_px = nh;
                    if suggested.right > suggested.left {
                        win_x = suggested.left;
                        win_y = suggested.top;
                    }
                    unsafe {
                        let _ =
                            SetWindowPos(hwnd, HWND_TOPMOST, win_x, win_y, nw, nh, SWP_NOACTIVATE);
                    }
                    let _ = graphics.resize(nw.max(1) as u32, nh.max(1) as u32, dpi);
                    dirty = true;
                }
                DlgEvent::Deactivate if !closing && open_spring.value > 0.85 => {
                    // Dismiss smoothly when clicking outside (standard floating panel behavior)
                    closing = true;
                    open_spring.target = 0.0;
                    dirty = true;
                }
                DlgEvent::Close => {
                    closing = true;
                    open_spring.target = 0.0;
                    dirty = true;
                }
                DlgEvent::Paint | DlgEvent::Wheel(_) | DlgEvent::Deactivate => {
                    dirty = true;
                }
            }
        }

        let now = Instant::now();
        let dt = (now - last_step).as_secs_f32().clamp(0.001, 0.05);
        last_step = now;
        if open_spring.is_moving() {
            open_spring.step_tuned(dt, 420.0, 0.86);
            dirty = true;
        }
        if last_blink.elapsed() >= Duration::from_millis(260) {
            last_blink = now;
            dirty = true;
        }

        if dirty {
            let t = open_spring.value.clamp(0.0, 1.0);
            graphics.set_visual_presence_offset(
                t,
                0.93 + 0.07 * t,
                (1.0 - t) * 8.0 * sc,
                (w_px as f32 * 0.5, h_px as f32 * 0.5),
            );
            graphics.begin();
            draw_glass_shell(&graphics, w_dp, h_dp, &pal);

            // Header title + close button
            graphics.text_crisp(
                spec.title,
                Rect::xywh(20.0, 14.0, w_dp - 64.0, 24.0),
                Font::Title,
                pal.ink,
                false,
                pal.light,
            );
            let close_hov = pointer.is_some_and(|(x, y)| close_r.contains(x, y));
            if close_hov {
                graphics.rounded(close_r, 12.0, pal.btn_secondary_hov);
            }
            graphics.text_crisp("×", close_r, Font::Ui, pal.muted, true, pal.light);

            // Hint subtitle
            graphics.text_crisp(
                spec.hint,
                Rect::xywh(20.0, 44.0, w_dp - 40.0, 24.0),
                Font::Small,
                pal.muted,
                false,
                pal.light,
            );

            // Native glass input field with CJK IME caret
            caret_dp = draw_inline_input_box(
                &graphics,
                input_r,
                11.0,
                &buf,
                spec.placeholder,
                true,
                pal.light,
                pal.accent,
                pal.ink,
                pal.muted,
                Font::Ui,
            );

            if spec.multiline {
                graphics.text_crisp(
                    "Enter 换行 · Ctrl+Enter 确认 · Esc 取消",
                    Rect::xywh(20.0, btn_y + 7.0, cancel_r.left - 28.0, 18.0),
                    Font::MicroMono,
                    D2D1_COLOR_F {
                        a: pal.muted.a * 0.78,
                        ..pal.muted
                    },
                    false,
                    pal.light,
                );
            }

            let ok_hov = pointer.is_some_and(|(x, y)| ok_r.contains(x, y));
            let cancel_hov = pointer.is_some_and(|(x, y)| cancel_r.contains(x, y));
            draw_pill_button(
                &graphics,
                cancel_r,
                spec.cancel_label,
                false,
                cancel_hov,
                &pal,
            );
            draw_pill_button(&graphics, ok_r, spec.confirm_label, true, ok_hov, &pal);

            let _ = graphics.present();
            dirty = false;
        }

        if closing && open_spring.value <= 0.05 {
            break;
        }
        let anim = open_spring.is_moving();
        let wait = if anim {
            Duration::from_millis(8)
        } else {
            Duration::from_millis(240)
        };
        let _ = timer.wait(wait, anim);
    }

    if owner_was_enabled {
        unsafe {
            let _ = EnableWindow(owner, true);
            let _ = SetForegroundWindow(owner);
        }
    }
    let _ = unsafe { DestroyWindow(hwnd) };
    if let Some(code) = deferred_quit {
        unsafe { PostQuitMessage(code) };
    }
    accepted.then_some(result).flatten()
}

/// Displays a sleek borderless Liuli/Liquid Glass city search panel with live async geocoding.
pub fn show_liuli_city_search_dialog(
    owner: HWND,
    lang_code: &str,
    dark_mode: bool,
    accent_rgb: u32,
) -> Option<WeatherLocationOption> {
    let inst = ensure_dialog_class()?;
    let lang = UiLang::from_code(lang_code);
    let (work, mut dpi) = monitor_work_and_dpi(owner);
    let mut sc = dpi as f32 / 96.0;
    let w_dp: f32 = 420.0;
    let h_dp: f32 = 344.0;
    let mut w_px = (w_dp * sc).ceil() as i32;
    let mut h_px = (h_dp * sc).ceil() as i32;
    let (mut win_x, mut win_y) = centered_origin(owner, work, w_px, h_px);

    let title_str = xz_core::tr(lang, "搜索并添加城市", "Search & Add City");
    let title_w: Vec<u16> = title_str.encode_utf16().chain([0]).collect();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            DIALOG_CLASS,
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            win_x,
            win_y,
            w_px,
            h_px,
            owner,
            None,
            inst,
            None,
        )
    }
    .ok()?;

    let app_cfg = load_config();
    let mut graphics = match Graphics::new(
        hwnd,
        w_px.max(1) as u32,
        h_px.max(1) as u32,
        dpi,
        app_cfg.performance.gpu_preference,
        1.0,
        false,
        app_cfg.personalization.font_preset,
        &app_cfg.personalization.custom_font_family,
    ) {
        Ok(g) => g,
        Err(_) => {
            let _ = unsafe { DestroyWindow(hwnd) };
            return None;
        }
    };

    let pal = DialogPalette::new(dark_mode, accent_rgb);
    let mut buf = InlineTextBuffer::new("", false, false);
    let mut open_spring = SpringChannel::new(0.0);
    open_spring.target = 1.0;

    let close_r = Rect::xywh(w_dp - 36.0, 12.0, 24.0, 24.0);
    let drag_bar = Rect::xywh(0.0, 0.0, w_dp - 44.0, 44.0);
    let search_btn_r = Rect::xywh(w_dp - 20.0 - 72.0, 52.0, 72.0, 34.0);
    let input_r = Rect::xywh(20.0, 52.0, search_btn_r.left - 28.0, 34.0);
    let list_r = Rect::xywh(20.0, 98.0, w_dp - 40.0, h_dp - 158.0);
    let inner_list = Rect::xywh(
        list_r.left + 6.0,
        list_r.top + 6.0,
        list_r.right - list_r.left - 12.0,
        list_r.bottom - list_r.top - 12.0,
    );
    let btn_y = h_dp - 46.0;
    let ok_r = Rect::xywh(w_dp - 20.0 - 98.0, btn_y, 98.0, 32.0);
    let cancel_r = Rect::xywh(ok_r.left - 10.0 - 74.0, btn_y, 74.0, 32.0);

    let mut results: Vec<WeatherLocationOption> = Vec::new();
    let mut selected: usize = 0;
    let mut scroll_y: f32 = 0.0;
    let mut searching = false;
    let mut searched_once = false;
    let mut search_rx: Option<mpsc::Receiver<Vec<WeatherLocationOption>>> = None;

    let trigger_search =
        |query: &str,
         lang_code: &str,
         searching: &mut bool,
         searched_once: &mut bool,
         search_rx: &mut Option<mpsc::Receiver<Vec<WeatherLocationOption>>>| {
            let q = query.trim().to_owned();
            if q.is_empty() {
                return;
            }
            let lc = lang_code.to_owned();
            let (tx, rx) = mpsc::channel();
            *searching = true;
            *searched_once = true;
            *search_rx = Some(rx);
            let _ = std::thread::Builder::new()
                .name("xz-city-search".into())
                .spawn(move || {
                    let list = search_weather_locations(&q, &lc);
                    let _ = tx.send(list);
                });
        };

    let mut pointer: Option<(f32, f32)> = None;
    let mut tracking = false;
    let mut dragging: Option<(POINT, i32, i32)> = None;
    let mut caret_dp = (input_r.left + 12.0, input_r.bottom + 2.0);
    let mut last_step = Instant::now();
    let mut last_blink = Instant::now();
    let mut chosen: Option<WeatherLocationOption> = None;
    let mut closing = false;
    let mut dirty = true;

    let owner_was_enabled = !owner.0.is_null() && unsafe { IsWindowEnabled(owner) }.as_bool();
    if owner_was_enabled {
        unsafe {
            let _ = EnableWindow(owner, false);
        }
    }
    DLG_EVENTS.with_borrow_mut(Vec::clear);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    force_focus_window_for_ime(hwnd);

    let timer = Timer::new();
    let mut msg = MSG::default();
    let row_h = 40.0_f32;
    let row_gap = 6.0_f32;
    let mut deferred_quit: Option<i32> = None;

    loop {
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                deferred_quit = Some(msg.wParam.0 as i32);
                closing = true;
                open_spring.value = 0.0;
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(rx) = &search_rx {
            if let Ok(list) = rx.try_recv() {
                results = list;
                selected = 0;
                scroll_y = 0.0;
                searching = false;
                search_rx = None;
                dirty = true;
            }
        }

        let events = DLG_EVENTS.with_borrow_mut(std::mem::take);
        for ev in events {
            match ev {
                DlgEvent::Move(p) => {
                    if !tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = unsafe { TrackMouseEvent(&mut tme) };
                        tracking = true;
                    }
                    if let Some((start_scr, ox, oy)) = dragging {
                        let mut cur = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut cur) };
                        win_x = ox + (cur.x - start_scr.x);
                        win_y = oy + (cur.y - start_scr.y);
                        unsafe {
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                win_x,
                                win_y,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                    }
                    pointer = Some((p.x as f32 / sc, p.y as f32 / sc));
                    dirty = true;
                }
                DlgEvent::Leave => {
                    tracking = false;
                    pointer = None;
                    dirty = true;
                }
                DlgEvent::Down(p) => {
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    pointer = Some((lx, ly));
                    if drag_bar.contains(lx, ly) {
                        let mut scr = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut scr) };
                        dragging = Some((scr, win_x, win_y));
                    } else if input_r.contains(lx, ly) {
                        force_focus_window_for_ime(hwnd);
                        buf.blink_since = Instant::now();
                        dirty = true;
                    }
                }
                DlgEvent::Up(p) => {
                    let was_dragging = dragging.take().is_some();
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    if !was_dragging {
                        if close_r.contains(lx, ly) || cancel_r.contains(lx, ly) {
                            closing = true;
                            open_spring.target = 0.0;
                        } else if search_btn_r.contains(lx, ly) {
                            trigger_search(
                                &buf.text,
                                lang_code,
                                &mut searching,
                                &mut searched_once,
                                &mut search_rx,
                            );
                        } else if ok_r.contains(lx, ly) {
                            if let Some(item) = results.get(selected).cloned() {
                                chosen = Some(item);
                                closing = true;
                                open_spring.target = 0.0;
                            } else if !buf.text.trim().is_empty() {
                                trigger_search(
                                    &buf.text,
                                    lang_code,
                                    &mut searching,
                                    &mut searched_once,
                                    &mut search_rx,
                                );
                            }
                        } else if inner_list.contains(lx, ly) && !results.is_empty() {
                            let rel_y = ly - inner_list.top + scroll_y;
                            let idx = (rel_y / (row_h + row_gap)).floor() as usize;
                            if idx < results.len() {
                                selected = idx;
                            }
                        }
                    }
                    dirty = true;
                }
                DlgEvent::DblClick(p) => {
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    if inner_list.contains(lx, ly) && !results.is_empty() {
                        let rel_y = ly - inner_list.top + scroll_y;
                        let idx = (rel_y / (row_h + row_gap)).floor() as usize;
                        if let Some(item) = results.get(idx).cloned() {
                            chosen = Some(item);
                            closing = true;
                            open_spring.target = 0.0;
                            dirty = true;
                        }
                    }
                }
                DlgEvent::Wheel(delta) => {
                    let total_h = results.len() as f32 * (row_h + row_gap);
                    let max_s = (total_h - (inner_list.bottom - inner_list.top)).max(0.0);
                    scroll_y = (scroll_y - f32::from(delta) / 120.0 * 44.0).clamp(0.0, max_s);
                    dirty = true;
                }
                DlgEvent::KeyDown(vk) => {
                    if vk == VK_UP.0 && !results.is_empty() {
                        selected = selected.saturating_sub(1);
                        dirty = true;
                    } else if vk == VK_DOWN.0 && !results.is_empty() {
                        selected = (selected + 1).min(results.len() - 1);
                        dirty = true;
                    } else if vk == VK_RETURN.0 && buf.ime_comp.is_empty() {
                        if !results.is_empty() && !searching {
                            chosen = results.get(selected).cloned();
                            closing = true;
                            open_spring.target = 0.0;
                        } else {
                            trigger_search(
                                &buf.text,
                                lang_code,
                                &mut searching,
                                &mut searched_once,
                                &mut search_rx,
                            );
                        }
                        dirty = true;
                    } else {
                        let text_before = buf.text.clone();
                        match buf.handle_keydown(vk) {
                            TextKeyOutcome::Cancel => {
                                closing = true;
                                open_spring.target = 0.0;
                                dirty = true;
                            }
                            TextKeyOutcome::Changed => {
                                if buf.text != text_before {
                                    results.clear();
                                }
                                dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                DlgEvent::Char(unit) => {
                    if buf.push_utf16_unit(unit) {
                        results.clear();
                        dirty = true;
                    }
                }
                DlgEvent::ImeStart => {
                    position_ime_window(hwnd, (caret_dp.0 * sc) as i32, (caret_dp.1 * sc) as i32);
                }
                DlgEvent::ImeComp(comp) => {
                    position_ime_window(hwnd, (caret_dp.0 * sc) as i32, (caret_dp.1 * sc) as i32);
                    buf.set_ime_comp(comp);
                    dirty = true;
                }
                DlgEvent::ImeEnd => {
                    buf.clear_ime_comp();
                    dirty = true;
                }
                DlgEvent::DpiChanged(new_dpi, suggested) => {
                    dpi = new_dpi.max(96);
                    sc = dpi as f32 / 96.0;
                    let nw = (w_dp * sc).ceil() as i32;
                    let nh = (h_dp * sc).ceil() as i32;
                    w_px = nw;
                    h_px = nh;
                    if suggested.right > suggested.left {
                        win_x = suggested.left;
                        win_y = suggested.top;
                    }
                    unsafe {
                        let _ =
                            SetWindowPos(hwnd, HWND_TOPMOST, win_x, win_y, nw, nh, SWP_NOACTIVATE);
                    }
                    let _ = graphics.resize(nw.max(1) as u32, nh.max(1) as u32, dpi);
                    dirty = true;
                }
                DlgEvent::Deactivate if !closing && open_spring.value > 0.85 => {
                    closing = true;
                    open_spring.target = 0.0;
                    dirty = true;
                }
                DlgEvent::Close => {
                    closing = true;
                    open_spring.target = 0.0;
                    dirty = true;
                }
                DlgEvent::Paint | DlgEvent::Deactivate => dirty = true,
            }
        }

        let now = Instant::now();
        let dt = (now - last_step).as_secs_f32().clamp(0.001, 0.05);
        last_step = now;
        if open_spring.is_moving() {
            open_spring.step_tuned(dt, 420.0, 0.86);
            dirty = true;
        }
        if last_blink.elapsed() >= Duration::from_millis(260) {
            last_blink = now;
            dirty = true;
        }

        if dirty {
            let t = open_spring.value.clamp(0.0, 1.0);
            graphics.set_visual_presence_offset(
                t,
                0.93 + 0.07 * t,
                (1.0 - t) * 8.0 * sc,
                (w_px as f32 * 0.5, h_px as f32 * 0.5),
            );
            graphics.begin();
            draw_glass_shell(&graphics, w_dp, h_dp, &pal);

            graphics.text_crisp(
                title_str,
                Rect::xywh(20.0, 14.0, w_dp - 64.0, 24.0),
                Font::Title,
                pal.ink,
                false,
                pal.light,
            );
            let close_hov = pointer.is_some_and(|(x, y)| close_r.contains(x, y));
            if close_hov {
                graphics.rounded(close_r, 12.0, pal.btn_secondary_hov);
            }
            graphics.text_crisp("×", close_r, Font::Ui, pal.muted, true, pal.light);

            let placeholder = xz_core::tr(
                lang,
                "输入城市或区县（如 榆中县 / 甘肃省兰州市榆中县 / Tokyo）",
                "City or county (e.g. Yuzhong / Shanghai / Tokyo)",
            );
            caret_dp = draw_inline_input_box(
                &graphics,
                input_r,
                10.0,
                &buf,
                placeholder,
                true,
                pal.light,
                pal.accent,
                pal.ink,
                pal.muted,
                Font::Ui,
            );
            let srch_hov = pointer.is_some_and(|(x, y)| search_btn_r.contains(x, y));
            draw_pill_button(
                &graphics,
                search_btn_r,
                xz_core::tr(lang, "搜索", "Search"),
                true,
                srch_hov,
                &pal,
            );

            // Results container
            graphics.rounded(
                list_r,
                12.0,
                if pal.light {
                    color(0x0F172A, 0.04)
                } else {
                    color(0x000000, 0.22)
                },
            );
            graphics.border_width(list_r, 12.0, 0.8, pal.rim);

            if searching {
                graphics.text_crisp(
                    xz_core::tr(lang, "正在查询地理编码…", "Searching locations..."),
                    list_r,
                    Font::Small,
                    pal.muted,
                    true,
                    pal.light,
                );
            } else if results.is_empty() {
                let tip = if searched_once {
                    xz_core::tr(
                        lang,
                        "未找到匹配地点，请检查网络或尝试输入上级市/区县名",
                        "No matching locations found — check network or try another name",
                    )
                } else {
                    xz_core::tr(
                        lang,
                        "支持全国省/市/区/县及海外城市，输入后按回车或点「搜索」",
                        "Supports cities, counties & districts worldwide — press Enter or Search",
                    )
                };
                graphics.text_crisp(tip, list_r, Font::Small, pal.muted, true, pal.light);
            } else {
                let total_h = results.len() as f32 * (row_h + row_gap);
                let max_s = (total_h - (inner_list.bottom - inner_list.top)).max(0.0);
                let fade_top = if scroll_y > 2.0 { 12.0 } else { 0.0 };
                let fade_bot = if max_s - scroll_y > 2.0 { 14.0 } else { 0.0 };
                graphics.with_vertical_fade_clip(inner_list, fade_top, fade_bot, || {
                    for (i, item) in results.iter().enumerate() {
                        let ry = inner_list.top + i as f32 * (row_h + row_gap) - scroll_y;
                        let r = Rect::xywh(
                            inner_list.left,
                            ry,
                            inner_list.right - inner_list.left,
                            row_h,
                        );
                        if r.bottom < inner_list.top - 2.0 || r.top > inner_list.bottom + 2.0 {
                            continue;
                        }
                        let is_sel = i == selected;
                        let is_hov = pointer.is_some_and(|(x, y)| r.contains(x, y));
                        let bg = if is_sel {
                            pal.row_sel
                        } else if is_hov {
                            pal.btn_secondary_hov
                        } else {
                            pal.row_bg
                        };
                        graphics.rounded(r, 10.0, bg);
                        if is_sel {
                            graphics.border_width(
                                r,
                                10.0,
                                1.0,
                                D2D1_COLOR_F {
                                    a: 0.65,
                                    ..pal.accent
                                },
                            );
                        }
                        graphics.text_crisp(
                            &item.display_name,
                            Rect::xywh(r.left + 12.0, r.top + 5.0, r.right - r.left - 24.0, 18.0),
                            Font::Ui,
                            pal.ink,
                            false,
                            pal.light,
                        );
                        let coord = format!("{:.2}°, {:.2}°", item.latitude, item.longitude);
                        graphics.text_crisp(
                            &coord,
                            Rect::xywh(r.left + 12.0, r.top + 22.0, r.right - r.left - 24.0, 14.0),
                            Font::MicroMono,
                            pal.muted,
                            false,
                            pal.light,
                        );
                    }
                });
            }

            let ok_hov = pointer.is_some_and(|(x, y)| ok_r.contains(x, y));
            let cancel_hov = pointer.is_some_and(|(x, y)| cancel_r.contains(x, y));
            draw_pill_button(
                &graphics,
                cancel_r,
                xz_core::tr(lang, "取消", "Cancel"),
                false,
                cancel_hov,
                &pal,
            );
            draw_pill_button(
                &graphics,
                ok_r,
                xz_core::tr(lang, "添加选中城市", "Add City"),
                true,
                ok_hov,
                &pal,
            );

            let _ = graphics.present();
            dirty = false;
        }

        if closing && open_spring.value <= 0.05 {
            break;
        }
        let anim = open_spring.is_moving();
        let wait = if anim {
            Duration::from_millis(12)
        } else if searching {
            Duration::from_millis(60)
        } else {
            Duration::from_millis(240)
        };
        let _ = timer.wait(wait, anim);
    }

    if owner_was_enabled {
        unsafe {
            let _ = EnableWindow(owner, true);
            let _ = SetForegroundWindow(owner);
        }
    }
    let _ = unsafe { DestroyWindow(hwnd) };
    if let Some(code) = deferred_quit {
        unsafe { PostQuitMessage(code) };
    }
    chosen
}
