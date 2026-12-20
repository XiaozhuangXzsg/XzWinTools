//! Unified pure-Rust DirectComposition + Direct2D Liuli / Liquid Glass floating input dialogs.
//!
//! Replaces ALL legacy Windows GDI gray-frame `WS_CAPTION + EDIT + LISTBOX` dialogs across
//! the entire workspace (Dynamic Island, Desktop Floating Widgets, Weather City Search, and
//! Settings Center) with one cohesive borderless glass surface supporting full CJK IME input.

use std::{
    cell::RefCell,
    collections::HashMap,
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
                TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
            },
            WindowsAndMessaging::*,
        },
    },
};
use xz_bridges::weather::{
    fetch_weather_for_saved_city_with_provider, load_cached_weather_for_city,
    search_local_weather_locations, search_weather_locations_progressive, WeatherLocationOption,
    WeatherSnapshot,
};
use xz_core::{load_config, SavedWeatherCity, SpringChannel, UiLang, WeatherProvider};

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
    let mut search_gen: u64 = 0;
    let mut pending_search_at: Option<Instant> = None;
    let (search_tx, search_rx) = mpsc::channel::<(u64, Vec<WeatherLocationOption>, bool)>();
    let wake_hwnd_raw = hwnd.0 as isize;

    let trigger_search = |query: &str,
                          lang_code: &str,
                          searching: &mut bool,
                          searched_once: &mut bool,
                          search_gen: &mut u64,
                          results: &mut Vec<WeatherLocationOption>,
                          selected: &mut usize,
                          scroll_y: &mut f32| {
        let q = query.trim().to_owned();
        if q.is_empty() {
            *searching = false;
            return;
        }
        *search_gen = search_gen.wrapping_add(1);
        let gen = *search_gen;
        let local = search_local_weather_locations(&q);
        if !local.is_empty() {
            *results = local;
            *selected = 0;
            *scroll_y = 0.0;
        }
        let lc = lang_code.to_owned();
        let tx = search_tx.clone();
        *searching = true;
        *searched_once = true;
        let _ = std::thread::Builder::new()
            .name("xz-city-search".into())
            .spawn(move || {
                search_weather_locations_progressive(&q, &lc, |batch, is_final| {
                    let _ = tx.send((gen, batch, is_final));
                    let _ = unsafe {
                        PostMessageW(HWND(wake_hwnd_raw as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                    };
                });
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
        while let Ok((gen, list, is_final)) = search_rx.try_recv() {
            if gen != search_gen {
                continue;
            }
            if !list.is_empty() || is_final {
                results = list;
                selected = selected.min(results.len().saturating_sub(1));
                scroll_y = 0.0;
            }
            if is_final {
                searching = false;
            }
            dirty = true;
        }
        if pending_search_at.is_some_and(|at| Instant::now() >= at) && buf.ime_comp.is_empty() {
            pending_search_at = None;
            if !buf.text.trim().is_empty() {
                trigger_search(
                    &buf.text,
                    lang_code,
                    &mut searching,
                    &mut searched_once,
                    &mut search_gen,
                    &mut results,
                    &mut selected,
                    &mut scroll_y,
                );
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
                            pending_search_at = None;
                            trigger_search(
                                &buf.text,
                                lang_code,
                                &mut searching,
                                &mut searched_once,
                                &mut search_gen,
                                &mut results,
                                &mut selected,
                                &mut scroll_y,
                            );
                        } else if ok_r.contains(lx, ly) {
                            if let Some(item) = results.get(selected).cloned() {
                                chosen = Some(item);
                                closing = true;
                                open_spring.target = 0.0;
                            } else if !buf.text.trim().is_empty() {
                                pending_search_at = None;
                                trigger_search(
                                    &buf.text,
                                    lang_code,
                                    &mut searching,
                                    &mut searched_once,
                                    &mut search_gen,
                                    &mut results,
                                    &mut selected,
                                    &mut scroll_y,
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
                        if !results.is_empty() && pending_search_at.is_none() {
                            chosen = results.get(selected).cloned();
                            closing = true;
                            open_spring.target = 0.0;
                        } else {
                            pending_search_at = None;
                            trigger_search(
                                &buf.text,
                                lang_code,
                                &mut searching,
                                &mut searched_once,
                                &mut search_gen,
                                &mut results,
                                &mut selected,
                                &mut scroll_y,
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
                                    let q = buf.text.trim().to_owned();
                                    if q.is_empty() {
                                        results.clear();
                                        searching = false;
                                        pending_search_at = None;
                                        search_gen = search_gen.wrapping_add(1);
                                    } else {
                                        results = search_local_weather_locations(&q);
                                        selected = 0;
                                        scroll_y = 0.0;
                                        pending_search_at =
                                            Some(Instant::now() + Duration::from_millis(240));
                                    }
                                }
                                dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                DlgEvent::Char(unit) => {
                    if buf.push_utf16_unit(unit) {
                        let q = buf.text.trim().to_owned();
                        if q.is_empty() {
                            results.clear();
                            searching = false;
                            pending_search_at = None;
                            search_gen = search_gen.wrapping_add(1);
                        } else {
                            results = search_local_weather_locations(&q);
                            selected = 0;
                            scroll_y = 0.0;
                            pending_search_at = Some(Instant::now() + Duration::from_millis(240));
                        }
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
        } else if let Some(at) = pending_search_at {
            at.saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(8), Duration::from_millis(240))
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

/// Result returned by the iOS-style Weather Cities List & Editor panel.
#[derive(Clone, Debug)]
pub struct WeatherCitiesDialogResult {
    pub saved_cities: Vec<SavedWeatherCity>,
    pub active_city_index: usize,
    pub changed: bool,
}

/// Pure helper: removes `saved_cities[remove_idx]` and preserves `active_city_index` pointing
/// to the same logical city (or falls back gracefully if the active city itself was removed).
pub(crate) fn remove_saved_weather_city(
    cities: &mut Vec<SavedWeatherCity>,
    active_index: &mut usize,
    remove_idx: usize,
) -> bool {
    if remove_idx >= cities.len() {
        return false;
    }
    cities.remove(remove_idx);
    let removed_slot = remove_idx + 1;
    if *active_index == removed_slot {
        *active_index = if cities.is_empty() {
            0
        } else {
            removed_slot.min(cities.len())
        };
    } else if *active_index > removed_slot {
        *active_index -= 1;
    }
    true
}

/// Pure helper: reorders `saved_cities` from `from_idx` to `to_idx` while keeping
/// `active_city_index` pinned to the exact same city.
pub(crate) fn reorder_saved_weather_city(
    cities: &mut Vec<SavedWeatherCity>,
    active_index: &mut usize,
    from_idx: usize,
    to_idx: usize,
) -> bool {
    if from_idx >= cities.len() || to_idx >= cities.len() || from_idx == to_idx {
        return false;
    }
    let item = cities.remove(from_idx);
    cities.insert(to_idx, item);
    if *active_index > 0 {
        let cur_saved = *active_index - 1;
        let next_saved = if cur_saved == from_idx {
            to_idx
        } else if from_idx < cur_saved && cur_saved <= to_idx {
            cur_saved - 1
        } else if to_idx <= cur_saved && cur_saved < from_idx {
            cur_saved + 1
        } else {
            cur_saved
        };
        *active_index = next_saved + 1;
    }
    true
}

fn weather_card_tint(code: u16, is_day: bool, light: bool) -> D2D1_COLOR_F {
    let hex = if !is_day {
        0x16243D
    } else {
        match code {
            0 | 1 => 0x1D4E89,
            2 | 3 => 0x334E68,
            45 | 48 => 0x475569,
            51..=67 | 80..=82 => 0x1E3A5F,
            71..=77 | 85..=86 => 0x3B5978,
            95..=99 => 0x1E293B,
            _ => 0x24476E,
        }
    };
    color(hex, if light { 0.86 } else { 0.62 })
}

fn weather_city_summary_key(saved: Option<&SavedWeatherCity>) -> String {
    match saved {
        Some(c) => format!("{:.3},{:.3}", c.latitude, c.longitude),
        None => "auto".to_owned(),
    }
}

/// Displays an iOS Weather-inspired borderless Liquid Glass city list, editor & instant search panel:
/// - Top bar with title + iOS "Edit / Done" toggle
/// - Live debounced search bar (local <1ms hits + parallel Open-Meteo/Nominatim racing)
/// - Scrollable weather city cards ("My Location" pinned + saved cities with live temps)
/// - Edit mode: iOS red circular minus delete buttons + drag-to-reorder handles (with up/down taps)
#[allow(clippy::too_many_arguments)]
pub fn show_liuli_weather_cities_dialog(
    owner: HWND,
    lang_code: &str,
    dark_mode: bool,
    accent_rgb: u32,
    initial_cities: &[SavedWeatherCity],
    initial_active_index: usize,
    current_weather: &WeatherSnapshot,
    provider: WeatherProvider,
    focus_search: bool,
) -> Option<WeatherCitiesDialogResult> {
    let inst = ensure_dialog_class()?;
    let lang = UiLang::from_code(lang_code);
    let (work, mut dpi) = monitor_work_and_dpi(owner);
    let mut sc = dpi as f32 / 96.0;
    let w_dp: f32 = 436.0;
    let h_dp: f32 = 516.0;
    let mut w_px = (w_dp * sc).ceil() as i32;
    let mut h_px = (h_dp * sc).ceil() as i32;
    let (mut win_x, mut win_y) = centered_origin(owner, work, w_px, h_px);

    let title_w: Vec<u16> = xz_core::tr(lang, "天气城市列表", "Weather Cities")
        .encode_utf16()
        .chain([0])
        .collect();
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
    let mut cities: Vec<SavedWeatherCity> = initial_cities.to_vec();
    let mut active_idx = initial_active_index.min(cities.len());
    let mut changed = false;
    let mut edit_mode = false;
    let mut edit_spring = SpringChannel::new(0.0);

    // Seed per-city weather summaries immediately from disk/memory cache + current snapshot.
    let mut summaries: HashMap<String, WeatherSnapshot> = HashMap::new();
    let active_key = if active_idx == 0 {
        weather_city_summary_key(None)
    } else {
        weather_city_summary_key(cities.get(active_idx - 1))
    };
    if !current_weather.city.is_empty() {
        summaries.insert(active_key, current_weather.clone());
    }
    if let Some(snap) = load_cached_weather_for_city(None, None, provider) {
        summaries
            .entry(weather_city_summary_key(None))
            .or_insert(snap);
    }
    for c in &cities {
        if let Some(snap) = load_cached_weather_for_city(Some(c), None, provider) {
            summaries
                .entry(weather_city_summary_key(Some(c)))
                .or_insert(snap);
        }
    }

    let wake_hwnd_raw = hwnd.0 as isize;
    let (wx_tx, wx_rx) = mpsc::channel::<(String, WeatherSnapshot)>();
    let spawn_city_summary_fetch =
        |target: Option<SavedWeatherCity>, tx: mpsc::Sender<(String, WeatherSnapshot)>| {
            let key = weather_city_summary_key(target.as_ref());
            let _ = std::thread::Builder::new()
                .name("xz-city-wx".into())
                .spawn(move || {
                    let snap = fetch_weather_for_saved_city_with_provider(
                        target.as_ref(),
                        None,
                        provider,
                        false,
                    );
                    let _ = tx.send((key, snap));
                    let _ = unsafe {
                        PostMessageW(HWND(wake_hwnd_raw as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                    };
                });
        };

    // Refresh missing or stale summaries in background (capped at 6 parallel requests).
    let mut queued_fetches = 0usize;
    if !summaries.contains_key(&weather_city_summary_key(None)) {
        spawn_city_summary_fetch(None, wx_tx.clone());
        queued_fetches += 1;
    }
    for c in &cities {
        if queued_fetches >= 6 {
            break;
        }
        let k = weather_city_summary_key(Some(c));
        if !summaries.contains_key(&k) {
            spawn_city_summary_fetch(Some(c.clone()), wx_tx.clone());
            queued_fetches += 1;
        }
    }

    let mut buf = InlineTextBuffer::new("", false, false);
    let mut search_focused = focus_search;
    let mut open_spring = SpringChannel::new(0.0);
    open_spring.target = 1.0;

    let close_r = Rect::xywh(w_dp - 38.0, 13.0, 26.0, 26.0);
    let edit_btn_r = Rect::xywh(w_dp - 102.0, 13.0, 56.0, 26.0);
    let drag_bar = Rect::xywh(0.0, 0.0, edit_btn_r.left - 8.0, 46.0);
    let search_r = Rect::xywh(18.0, 50.0, w_dp - 36.0, 34.0);
    let search_clear_r = Rect::xywh(search_r.right - 28.0, search_r.top + 6.0, 22.0, 22.0);
    let list_r = Rect::xywh(18.0, 94.0, w_dp - 36.0, h_dp - 112.0);

    let mut search_results: Vec<WeatherLocationOption> = Vec::new();
    let mut search_selected: usize = 0;
    let mut searching = false;
    let mut searched_once = false;
    let mut search_gen: u64 = 0;
    let mut pending_search_at: Option<Instant> = None;
    let (search_tx, search_rx) = mpsc::channel::<(u64, Vec<WeatherLocationOption>, bool)>();

    let trigger_search = |query: &str,
                          searching: &mut bool,
                          searched_once: &mut bool,
                          search_gen: &mut u64,
                          search_results: &mut Vec<WeatherLocationOption>,
                          search_selected: &mut usize| {
        let q = query.trim().to_owned();
        if q.is_empty() {
            *searching = false;
            return;
        }
        *search_gen = search_gen.wrapping_add(1);
        let gen = *search_gen;
        let local = search_local_weather_locations(&q);
        if !local.is_empty() {
            *search_results = local;
            *search_selected = 0;
        }
        let lc = lang_code.to_owned();
        let tx = search_tx.clone();
        *searching = true;
        *searched_once = true;
        let _ = std::thread::Builder::new()
            .name("xz-city-search".into())
            .spawn(move || {
                search_weather_locations_progressive(&q, &lc, |batch, is_final| {
                    let _ = tx.send((gen, batch, is_final));
                    let _ = unsafe {
                        PostMessageW(HWND(wake_hwnd_raw as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                    };
                });
            });
    };

    let mut scroll_spring = SpringChannel::new(0.0);
    let mut search_scroll: f32 = 0.0;
    let mut pointer: Option<(f32, f32)> = None;
    let mut tracking = false;
    let mut win_dragging: Option<(POINT, i32, i32)> = None;
    // Active row drag in edit mode: `(saved_city_idx, cursor_offset_y_in_card, current_cursor_y_dp)`
    let mut reorder_drag: Option<(usize, f32, f32)> = None;
    let mut caret_dp = (search_r.left + 12.0, search_r.bottom + 2.0);
    let mut last_step = Instant::now();
    let mut last_blink = Instant::now();
    let mut closing = false;
    let mut dirty = true;

    let card_h = 74.0_f32;
    let card_gap = 10.0_f32;
    let card_step = card_h + card_gap;
    let srow_h = 46.0_f32;
    let srow_gap = 6.0_f32;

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
    let mut deferred_quit: Option<i32> = None;

    let add_or_select_option =
        |picked: &WeatherLocationOption,
         cities: &mut Vec<SavedWeatherCity>,
         active_idx: &mut usize,
         changed: &mut bool,
         summaries: &HashMap<String, WeatherSnapshot>,
         wx_tx: &mpsc::Sender<(String, WeatherSnapshot)>| {
            let existing = cities.iter().position(|c| {
                (c.latitude - picked.latitude).abs() < 0.02
                    && (c.longitude - picked.longitude).abs() < 0.02
            });
            let idx = if let Some(i) = existing {
                i
            } else {
                let saved = SavedWeatherCity {
                    name: picked.name.clone(),
                    display_name: picked.display_name.clone(),
                    admin1: picked.admin1.clone(),
                    country: picked.country.clone(),
                    latitude: picked.latitude,
                    longitude: picked.longitude,
                };
                let k = weather_city_summary_key(Some(&saved));
                if !summaries.contains_key(&k) {
                    spawn_city_summary_fetch(Some(saved.clone()), wx_tx.clone());
                }
                cities.push(saved);
                cities.len() - 1
            };
            *active_idx = idx + 1;
            *changed = true;
        };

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

        while let Ok((key, snap)) = wx_rx.try_recv() {
            summaries.insert(key, snap);
            dirty = true;
        }
        while let Ok((gen, list, is_final)) = search_rx.try_recv() {
            if gen != search_gen {
                continue;
            }
            if !list.is_empty() || is_final {
                search_results = list;
                search_selected = search_selected.min(search_results.len().saturating_sub(1));
                search_scroll = 0.0;
            }
            if is_final {
                searching = false;
            }
            dirty = true;
        }
        if pending_search_at.is_some_and(|at| Instant::now() >= at) && buf.ime_comp.is_empty() {
            pending_search_at = None;
            if !buf.text.trim().is_empty() {
                trigger_search(
                    &buf.text,
                    &mut searching,
                    &mut searched_once,
                    &mut search_gen,
                    &mut search_results,
                    &mut search_selected,
                );
                dirty = true;
            }
        }

        let in_search_view = !buf.text.trim().is_empty() || !buf.ime_comp.is_empty();
        let list_h = (list_r.bottom - list_r.top).max(40.0);
        let max_list_scroll =
            (((1 + cities.len()) as f32 * card_step - card_gap) - list_h).max(0.0);
        if scroll_spring.target > max_list_scroll {
            scroll_spring.target = max_list_scroll;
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
                    if let Some((start_scr, ox, oy)) = win_dragging {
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
                                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW,
                            );
                        }
                    }
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    pointer = Some((lx, ly));
                    if let Some((ref mut drag_idx, offset_y, ref mut cur_y)) = reorder_drag {
                        *cur_y = ly;
                        if !cities.is_empty() {
                            let center_y =
                                (ly - offset_y + card_h * 0.5) - list_r.top + scroll_spring.value;
                            // Slot 0 is "My Location"; saved cities occupy slots 1..=cities.len()
                            let raw_slot = (center_y / card_step).floor() as isize;
                            let target_saved = (raw_slot - 1)
                                .clamp(0, cities.len().saturating_sub(1) as isize)
                                as usize;
                            if target_saved != *drag_idx
                                && reorder_saved_weather_city(
                                    &mut cities,
                                    &mut active_idx,
                                    *drag_idx,
                                    target_saved,
                                )
                            {
                                *drag_idx = target_saved;
                                changed = true;
                            }
                        }
                    }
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
                        win_dragging = Some((scr, win_x, win_y));
                    } else if search_r.contains(lx, ly) && !search_clear_r.contains(lx, ly) {
                        search_focused = true;
                        force_focus_window_for_ime(hwnd);
                        buf.blink_since = Instant::now();
                        dirty = true;
                    } else if edit_mode
                        && !in_search_view
                        && list_r.contains(lx, ly)
                        && !cities.is_empty()
                    {
                        let rel_y = ly - list_r.top + scroll_spring.value;
                        let slot = (rel_y / card_step).floor() as isize;
                        let in_card_y = rel_y - (slot as f32) * card_step;
                        if slot >= 1 && (slot as usize) <= cities.len() && in_card_y <= card_h {
                            let saved_i = (slot as usize) - 1;
                            let handle_r = Rect::xywh(
                                list_r.right - 38.0,
                                list_r.top + (slot as f32) * card_step - scroll_spring.value,
                                38.0,
                                card_h,
                            );
                            if handle_r.contains(lx, ly) {
                                reorder_drag = Some((saved_i, in_card_y, ly));
                                dirty = true;
                            }
                        }
                    }
                }
                DlgEvent::Up(p) => {
                    let was_win_drag = win_dragging.take().is_some();
                    let was_reorder = reorder_drag.take().is_some();
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    if !was_win_drag && !was_reorder {
                        if close_r.contains(lx, ly) {
                            closing = true;
                            open_spring.target = 0.0;
                        } else if !in_search_view
                            && !cities.is_empty()
                            && edit_btn_r.contains(lx, ly)
                        {
                            edit_mode = !edit_mode;
                            edit_spring.target = if edit_mode { 1.0 } else { 0.0 };
                        } else if in_search_view && search_clear_r.contains(lx, ly) {
                            buf.text.clear();
                            buf.clear_ime_comp();
                            search_results.clear();
                            searching = false;
                            pending_search_at = None;
                            search_gen = search_gen.wrapping_add(1);
                        } else if in_search_view && list_r.contains(lx, ly) {
                            let rel_y = ly - list_r.top + search_scroll;
                            let idx = (rel_y / (srow_h + srow_gap)).floor() as usize;
                            if let Some(picked) = search_results.get(idx).cloned() {
                                add_or_select_option(
                                    &picked,
                                    &mut cities,
                                    &mut active_idx,
                                    &mut changed,
                                    &summaries,
                                    &wx_tx,
                                );
                                buf.text.clear();
                                buf.clear_ime_comp();
                                search_results.clear();
                                searching = false;
                                pending_search_at = None;
                                search_gen = search_gen.wrapping_add(1);
                                edit_mode = false;
                                edit_spring.target = 0.0;
                            }
                        } else if !in_search_view && list_r.contains(lx, ly) {
                            let rel_y = ly - list_r.top + scroll_spring.value;
                            let slot = (rel_y / card_step).floor() as isize;
                            let in_card_y = rel_y - (slot as f32) * card_step;
                            if slot >= 0 && (slot as usize) <= cities.len() && in_card_y <= card_h {
                                let slot_u = slot as usize;
                                if edit_mode && slot_u >= 1 {
                                    let saved_i = slot_u - 1;
                                    let card_top = list_r.top + slot_u as f32 * card_step
                                        - scroll_spring.value;
                                    let del_r = Rect::xywh(list_r.left, card_top, 34.0, card_h);
                                    let up_r =
                                        Rect::xywh(list_r.right - 68.0, card_top + 6.0, 26.0, 28.0);
                                    let dn_r = Rect::xywh(
                                        list_r.right - 68.0,
                                        card_top + card_h - 34.0,
                                        26.0,
                                        28.0,
                                    );
                                    if del_r.contains(lx, ly) {
                                        if remove_saved_weather_city(
                                            &mut cities,
                                            &mut active_idx,
                                            saved_i,
                                        ) {
                                            changed = true;
                                            if cities.is_empty() {
                                                edit_mode = false;
                                                edit_spring.target = 0.0;
                                            }
                                        }
                                    } else {
                                        let target_i = if up_r.contains(lx, ly) && saved_i > 0 {
                                            Some(saved_i - 1)
                                        } else if dn_r.contains(lx, ly)
                                            && saved_i + 1 < cities.len()
                                        {
                                            Some(saved_i + 1)
                                        } else {
                                            None
                                        };
                                        if let Some(to_i) = target_i {
                                            if reorder_saved_weather_city(
                                                &mut cities,
                                                &mut active_idx,
                                                saved_i,
                                                to_i,
                                            ) {
                                                changed = true;
                                            }
                                        }
                                    }
                                } else if !edit_mode {
                                    if active_idx != slot_u {
                                        active_idx = slot_u;
                                        changed = true;
                                    }
                                    closing = true;
                                    open_spring.target = 0.0;
                                }
                            }
                        }
                    }
                    dirty = true;
                }
                DlgEvent::DblClick(p) => {
                    let (lx, ly) = (p.x as f32 / sc, p.y as f32 / sc);
                    if in_search_view && list_r.contains(lx, ly) {
                        let rel_y = ly - list_r.top + search_scroll;
                        let idx = (rel_y / (srow_h + srow_gap)).floor() as usize;
                        if let Some(picked) = search_results.get(idx).cloned() {
                            add_or_select_option(
                                &picked,
                                &mut cities,
                                &mut active_idx,
                                &mut changed,
                                &summaries,
                                &wx_tx,
                            );
                            closing = true;
                            open_spring.target = 0.0;
                            dirty = true;
                        }
                    }
                }
                DlgEvent::Wheel(delta) => {
                    let step = -f32::from(delta) / 120.0 * 52.0;
                    if in_search_view {
                        let total_h = search_results.len() as f32 * (srow_h + srow_gap);
                        let max_s = (total_h - list_h).max(0.0);
                        search_scroll = (search_scroll + step).clamp(0.0, max_s);
                    } else {
                        scroll_spring.target =
                            (scroll_spring.target + step).clamp(0.0, max_list_scroll);
                    }
                    dirty = true;
                }
                DlgEvent::KeyDown(vk) => {
                    if vk == VK_ESCAPE.0 {
                        if in_search_view {
                            buf.text.clear();
                            buf.clear_ime_comp();
                            search_results.clear();
                            searching = false;
                            pending_search_at = None;
                            search_gen = search_gen.wrapping_add(1);
                        } else if edit_mode {
                            edit_mode = false;
                            edit_spring.target = 0.0;
                        } else {
                            closing = true;
                            open_spring.target = 0.0;
                        }
                        dirty = true;
                    } else if in_search_view && vk == VK_UP.0 && !search_results.is_empty() {
                        search_selected = search_selected.saturating_sub(1);
                        dirty = true;
                    } else if in_search_view && vk == VK_DOWN.0 && !search_results.is_empty() {
                        search_selected = (search_selected + 1).min(search_results.len() - 1);
                        dirty = true;
                    } else if vk == VK_RETURN.0 && buf.ime_comp.is_empty() {
                        if in_search_view {
                            if let Some(picked) = search_results.get(search_selected).cloned() {
                                if pending_search_at.is_none() {
                                    add_or_select_option(
                                        &picked,
                                        &mut cities,
                                        &mut active_idx,
                                        &mut changed,
                                        &summaries,
                                        &wx_tx,
                                    );
                                    buf.text.clear();
                                    search_results.clear();
                                    searching = false;
                                } else {
                                    pending_search_at = None;
                                    trigger_search(
                                        &buf.text,
                                        &mut searching,
                                        &mut searched_once,
                                        &mut search_gen,
                                        &mut search_results,
                                        &mut search_selected,
                                    );
                                }
                            } else {
                                pending_search_at = None;
                                trigger_search(
                                    &buf.text,
                                    &mut searching,
                                    &mut searched_once,
                                    &mut search_gen,
                                    &mut search_results,
                                    &mut search_selected,
                                );
                            }
                            dirty = true;
                        }
                    } else {
                        let text_before = buf.text.clone();
                        if let TextKeyOutcome::Changed = buf.handle_keydown(vk) {
                            if buf.text != text_before {
                                search_focused = true;
                                let q = buf.text.trim().to_owned();
                                if q.is_empty() {
                                    search_results.clear();
                                    searching = false;
                                    pending_search_at = None;
                                    search_gen = search_gen.wrapping_add(1);
                                } else {
                                    search_results = search_local_weather_locations(&q);
                                    search_selected = 0;
                                    search_scroll = 0.0;
                                    pending_search_at =
                                        Some(Instant::now() + Duration::from_millis(240));
                                }
                            }
                            dirty = true;
                        }
                    }
                }
                DlgEvent::Char(unit) => {
                    if buf.push_utf16_unit(unit) {
                        search_focused = true;
                        let q = buf.text.trim().to_owned();
                        if q.is_empty() {
                            search_results.clear();
                            searching = false;
                            pending_search_at = None;
                            search_gen = search_gen.wrapping_add(1);
                        } else {
                            search_results = search_local_weather_locations(&q);
                            search_selected = 0;
                            search_scroll = 0.0;
                            pending_search_at = Some(Instant::now() + Duration::from_millis(240));
                        }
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
                    w_px = (w_dp * sc).ceil() as i32;
                    h_px = (h_dp * sc).ceil() as i32;
                    if suggested.right > suggested.left {
                        win_x = suggested.left;
                        win_y = suggested.top;
                    }
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            win_x,
                            win_y,
                            w_px,
                            h_px,
                            SWP_NOACTIVATE,
                        );
                    }
                    let _ = graphics.resize(w_px.max(1) as u32, h_px.max(1) as u32, dpi);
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
        if edit_spring.is_moving() {
            edit_spring.step_tuned(dt, 380.0, 0.88);
            dirty = true;
        }
        if scroll_spring.is_moving() {
            scroll_spring.step_tuned(dt, 340.0, 0.90);
            dirty = true;
        }
        if search_focused && last_blink.elapsed() >= Duration::from_millis(260) {
            last_blink = now;
            dirty = true;
        }

        if dirty {
            let t = open_spring.value.clamp(0.0, 1.0);
            let edit_t = edit_spring.value.clamp(0.0, 1.0);
            graphics.set_visual_presence_offset(
                t,
                0.94 + 0.06 * t,
                (1.0 - t) * 8.0 * sc,
                (w_px as f32 * 0.5, h_px as f32 * 0.5),
            );
            graphics.begin();
            draw_glass_shell(&graphics, w_dp, h_dp, &pal);

            // Top iOS Navigation Bar
            let heading = if edit_mode {
                xz_core::tr(lang, "编辑城市", "Edit Cities")
            } else {
                xz_core::tr(lang, "天气", "Weather")
            };
            graphics.text_crisp(
                heading,
                Rect::xywh(20.0, 13.0, edit_btn_r.left - 24.0, 26.0),
                Font::Title,
                pal.ink,
                false,
                pal.light,
            );
            if !in_search_view && !cities.is_empty() {
                let edit_hov = pointer.is_some_and(|(x, y)| edit_btn_r.contains(x, y));
                let edit_bg = if edit_mode {
                    D2D1_COLOR_F {
                        a: if edit_hov { 0.96 } else { 0.86 },
                        ..pal.accent
                    }
                } else if edit_hov {
                    pal.btn_secondary_hov
                } else {
                    pal.btn_secondary
                };
                graphics.rounded(edit_btn_r, 13.0, edit_bg);
                let edit_ink = if edit_mode {
                    color(0xFFFFFF, 0.98)
                } else {
                    pal.ink
                };
                graphics.text_crisp(
                    if edit_mode {
                        xz_core::tr(lang, "完成", "Done")
                    } else {
                        xz_core::tr(lang, "编辑", "Edit")
                    },
                    edit_btn_r,
                    Font::Small,
                    edit_ink,
                    true,
                    !edit_mode && pal.light,
                );
            }
            let close_hov = pointer.is_some_and(|(x, y)| close_r.contains(x, y));
            if close_hov {
                graphics.rounded(close_r, 13.0, pal.btn_secondary_hov);
            }
            graphics.text_crisp("×", close_r, Font::Ui, pal.muted, true, pal.light);

            // iOS Search Bar
            let placeholder = xz_core::tr(
                lang,
                "搜索城市或区县（如 榆中县 / 北京 / Tokyo）",
                "Search city or county (e.g. Yuzhong / Tokyo)",
            );
            caret_dp = draw_inline_input_box(
                &graphics,
                search_r,
                11.0,
                &buf,
                placeholder,
                search_focused,
                pal.light,
                pal.accent,
                pal.ink,
                pal.muted,
                Font::Ui,
            );
            if in_search_view {
                let clr_hov = pointer.is_some_and(|(x, y)| search_clear_r.contains(x, y));
                graphics.rounded(
                    search_clear_r,
                    11.0,
                    if clr_hov {
                        pal.btn_secondary_hov
                    } else {
                        pal.btn_secondary
                    },
                );
                graphics.text_crisp("×", search_clear_r, Font::Small, pal.muted, true, pal.light);
            }

            if in_search_view {
                // Live Search Results Overlay
                graphics.rounded(
                    list_r,
                    14.0,
                    if pal.light {
                        color(0x0F172A, 0.04)
                    } else {
                        color(0x000000, 0.20)
                    },
                );
                graphics.border_width(list_r, 14.0, 0.8, pal.rim);

                let inner = Rect::xywh(
                    list_r.left + 8.0,
                    list_r.top + 8.0,
                    list_r.right - list_r.left - 16.0,
                    list_r.bottom - list_r.top - 16.0,
                );
                if search_results.is_empty() {
                    let msg_txt = if searching || pending_search_at.is_some() {
                        xz_core::tr(lang, "正在极速检索城市…", "Searching locations...")
                    } else if searched_once {
                        xz_core::tr(
                            lang,
                            "未找到匹配地点，试试输入区县或上级市名",
                            "No matching cities found",
                        )
                    } else {
                        xz_core::tr(lang, "输入城市名即可自动搜索", "Type a city name to search")
                    };
                    graphics.text_crisp(msg_txt, inner, Font::Small, pal.muted, true, pal.light);
                } else {
                    let total_h = search_results.len() as f32 * (srow_h + srow_gap);
                    let max_s = (total_h - (inner.bottom - inner.top)).max(0.0);
                    let fade_top = if search_scroll > 2.0 { 12.0 } else { 0.0 };
                    let fade_bot = if max_s - search_scroll > 2.0 {
                        14.0
                    } else {
                        0.0
                    };
                    graphics.with_vertical_fade_clip(inner, fade_top, fade_bot, || {
                        for (i, item) in search_results.iter().enumerate() {
                            let ry = inner.top + i as f32 * (srow_h + srow_gap) - search_scroll;
                            let r = Rect::xywh(inner.left, ry, inner.right - inner.left, srow_h);
                            if r.bottom < inner.top - 2.0 || r.top > inner.bottom + 2.0 {
                                continue;
                            }
                            let is_sel = i == search_selected;
                            let is_hov = pointer.is_some_and(|(x, y)| r.contains(x, y));
                            let already = cities.iter().any(|c| {
                                (c.latitude - item.latitude).abs() < 0.02
                                    && (c.longitude - item.longitude).abs() < 0.02
                            });
                            graphics.rounded(
                                r,
                                11.0,
                                if is_sel {
                                    pal.row_sel
                                } else if is_hov {
                                    pal.btn_secondary_hov
                                } else {
                                    pal.row_bg
                                },
                            );
                            if is_sel {
                                graphics.border_width(
                                    r,
                                    11.0,
                                    1.0,
                                    D2D1_COLOR_F {
                                        a: 0.65,
                                        ..pal.accent
                                    },
                                );
                            }
                            let badge_w = if already { 64.0 } else { 54.0 };
                            let text_w = (r.right - r.left - badge_w - 26.0).max(80.0);
                            graphics.text_crisp(
                                &item.display_name,
                                Rect::xywh(r.left + 12.0, r.top + 6.0, text_w, 19.0),
                                Font::Ui,
                                pal.ink,
                                false,
                                pal.light,
                            );
                            let sub = format!(
                                "{} · {:.2}°, {:.2}°",
                                if item.country.is_empty() {
                                    "全球"
                                } else {
                                    &item.country
                                },
                                item.latitude,
                                item.longitude
                            );
                            graphics.text_crisp(
                                &sub,
                                Rect::xywh(r.left + 12.0, r.top + 25.0, text_w, 15.0),
                                Font::MicroMono,
                                pal.muted,
                                false,
                                pal.light,
                            );
                            let pill =
                                Rect::xywh(r.right - badge_w - 10.0, r.top + 11.0, badge_w, 24.0);
                            graphics.rounded(
                                pill,
                                12.0,
                                if already {
                                    pal.btn_secondary
                                } else {
                                    D2D1_COLOR_F {
                                        a: 0.90,
                                        ..pal.accent
                                    }
                                },
                            );
                            graphics.text_crisp(
                                if already {
                                    xz_core::tr(lang, "已添加", "Added")
                                } else {
                                    xz_core::tr(lang, "+ 添加", "+ Add")
                                },
                                pill,
                                Font::MicroMono,
                                if already {
                                    pal.muted
                                } else {
                                    color(0xFFFFFF, 0.98)
                                },
                                true,
                                already && pal.light,
                            );
                        }
                    });
                    if searching {
                        graphics.text_right(
                            xz_core::tr(lang, "云端补全中…", "Refreshing..."),
                            Rect::xywh(list_r.right - 130.0, list_r.bottom - 18.0, 120.0, 14.0),
                            Font::MicroMono,
                            pal.muted,
                        );
                    }
                }
            } else {
                // iOS Weather City Cards List
                let fade_top = if scroll_spring.value > 2.0 { 12.0 } else { 0.0 };
                let fade_bot = if max_list_scroll - scroll_spring.value > 2.0 {
                    16.0
                } else {
                    0.0
                };
                let white_ink = color(0xF8FAFC, 0.98);
                let white_sub = color(0xE2E8F0, 0.82);
                graphics.with_vertical_fade_clip(list_r, fade_top, fade_bot, || {
                    let total_slots = 1 + cities.len();
                    for slot in 0..total_slots {
                        let is_auto = slot == 0;
                        let saved_opt = if is_auto { None } else { cities.get(slot - 1) };
                        let is_dragging_this =
                            reorder_drag.is_some_and(|(di, _, _)| !is_auto && di == slot - 1);
                        let base_y = list_r.top + slot as f32 * card_step - scroll_spring.value;
                        let cy = if let Some((_, off_y, cur_y)) =
                            reorder_drag.filter(|_| is_dragging_this)
                        {
                            (cur_y - off_y)
                                .clamp(list_r.top + card_step * 0.4, list_r.bottom - card_h)
                        } else {
                            base_y
                        };
                        if cy + card_h < list_r.top - 4.0 || cy > list_r.bottom + 4.0 {
                            continue;
                        }

                        let del_shift = if is_auto { 0.0 } else { 32.0 * edit_t };
                        let right_pad = if is_auto { 0.0 } else { 68.0 * edit_t };
                        let card_r = Rect::xywh(
                            list_r.left + del_shift,
                            cy,
                            (list_r.right - list_r.left - del_shift - right_pad).max(160.0),
                            card_h,
                        );
                        let is_active = slot == active_idx;
                        let is_hov = pointer.is_some_and(|(x, y)| card_r.contains(x, y));

                        let key = weather_city_summary_key(saved_opt);
                        let snap = summaries.get(&key);
                        let card_bg = if let Some(s) = snap {
                            weather_card_tint(s.weather_code, s.is_day, pal.light)
                        } else {
                            color(0x1E334D, if pal.light { 0.84 } else { 0.58 })
                        };
                        graphics.rounded(card_r, 15.0, card_bg);
                        if is_hov && !edit_mode {
                            graphics.rounded(card_r, 15.0, color(0xFFFFFF, 0.07));
                        }
                        if is_dragging_this {
                            graphics.border_width(
                                card_r,
                                15.0,
                                1.6,
                                D2D1_COLOR_F {
                                    a: 0.92,
                                    ..pal.accent
                                },
                            );
                        } else if is_active {
                            graphics.border_width(card_r, 15.0, 1.4, color(0xFFFFFF, 0.55));
                            graphics.rounded(
                                Rect::xywh(
                                    card_r.left + 4.0,
                                    card_r.top + 16.0,
                                    3.0,
                                    card_h - 32.0,
                                ),
                                1.5,
                                color(0xFFFFFF, 0.92),
                            );
                        } else {
                            graphics.border_width(card_r, 15.0, 0.8, color(0xFFFFFF, 0.16));
                        }

                        // Left column: city title, subtitle, weather condition
                        let left_x = card_r.left + 14.0;
                        let left_w = (card_r.right - card_r.left - 118.0).max(90.0);
                        let title = if is_auto {
                            xz_core::tr(lang, "我的位置", "My Location").to_owned()
                        } else {
                            saved_opt.map(|c| c.name.clone()).unwrap_or_default()
                        };
                        let sub = if is_auto {
                            snap.map(|s| {
                                if !s.location_detail.trim().is_empty() {
                                    s.location_detail.clone()
                                } else {
                                    s.city.clone()
                                }
                            })
                            .unwrap_or_else(|| {
                                xz_core::tr(lang, "自动 IP 定位", "Auto Location").to_owned()
                            })
                        } else {
                            saved_opt
                                .map(|c| {
                                    if !c.admin1.is_empty() {
                                        c.admin1.clone()
                                    } else {
                                        c.country.clone()
                                    }
                                })
                                .unwrap_or_default()
                        };
                        let cond = snap.map(|s| s.condition_text.clone()).unwrap_or_else(|| {
                            xz_core::tr(lang, "获取中…", "Loading...").to_owned()
                        });

                        graphics.text_crisp(
                            &title,
                            Rect::xywh(left_x, card_r.top + 9.0, left_w, 20.0),
                            Font::Title,
                            white_ink,
                            false,
                            false,
                        );
                        graphics.text_crisp(
                            &sub,
                            Rect::xywh(left_x, card_r.top + 30.0, left_w, 15.0),
                            Font::MicroMono,
                            white_sub,
                            false,
                            false,
                        );
                        graphics.text_crisp(
                            &cond,
                            Rect::xywh(left_x, card_r.bottom - 22.0, left_w, 16.0),
                            Font::Small,
                            white_sub,
                            false,
                            false,
                        );

                        // Right column: temperature & H/L
                        let right_r =
                            Rect::xywh(card_r.right - 104.0, card_r.top + 6.0, 92.0, 36.0);
                        let temp_str = snap
                            .map(|s| format!("{:.0}°", s.temp_c))
                            .unwrap_or_else(|| "--°".to_owned());
                        graphics.text_right(&temp_str, right_r, Font::Clock, white_ink);
                        let hl_str = snap
                            .map(|s| format!("高{:.0}°  低{:.0}°", s.high_c, s.low_c))
                            .unwrap_or_default();
                        graphics.text_right(
                            &hl_str,
                            Rect::xywh(card_r.right - 114.0, card_r.bottom - 22.0, 102.0, 16.0),
                            Font::MicroMono,
                            white_sub,
                        );

                        // Edit mode controls for saved cities (iOS red circular minus + reorder handle)
                        if !is_auto && edit_t > 0.05 {
                            let del_cx = list_r.left + 12.0;
                            let del_cy = cy + card_h * 0.5;
                            graphics.fill_circle(
                                del_cx,
                                del_cy,
                                10.0 * edit_t,
                                color(0xEF4444, 0.94 * edit_t),
                            );
                            graphics.line(
                                (del_cx - 4.8 * edit_t, del_cy),
                                (del_cx + 4.8 * edit_t, del_cy),
                                2.0,
                                color(0xFFFFFF, 0.98 * edit_t),
                            );

                            // Compact up/down nudge buttons
                            let saved_i = slot - 1;
                            let up_r = Rect::xywh(list_r.right - 66.0, cy + 8.0, 24.0, 26.0);
                            let dn_r =
                                Rect::xywh(list_r.right - 66.0, cy + card_h - 34.0, 24.0, 26.0);
                            let up_en = saved_i > 0;
                            let dn_en = saved_i + 1 < cities.len();
                            if up_en {
                                graphics.rounded(up_r, 8.0, pal.btn_secondary);
                                graphics.text_crisp(
                                    "↑",
                                    up_r,
                                    Font::MicroMono,
                                    D2D1_COLOR_F {
                                        a: pal.ink.a * edit_t,
                                        ..pal.ink
                                    },
                                    true,
                                    pal.light,
                                );
                            }
                            if dn_en {
                                graphics.rounded(dn_r, 8.0, pal.btn_secondary);
                                graphics.text_crisp(
                                    "↓",
                                    dn_r,
                                    Font::MicroMono,
                                    D2D1_COLOR_F {
                                        a: pal.ink.a * edit_t,
                                        ..pal.ink
                                    },
                                    true,
                                    pal.light,
                                );
                            }

                            // iOS 3-bar drag reorder handle
                            let hx0 = list_r.right - 28.0;
                            let hx1 = list_r.right - 10.0;
                            let hcol = D2D1_COLOR_F {
                                a: pal.muted.a * 0.9 * edit_t,
                                ..pal.muted
                            };
                            for dy in [-5.0_f32, 0.0, 5.0] {
                                graphics.line((hx0, del_cy + dy), (hx1, del_cy + dy), 1.6, hcol);
                            }
                        }
                    }
                });
            }

            let _ = graphics.present();
            dirty = false;
        }

        if closing && open_spring.value <= 0.05 {
            break;
        }
        let anim = open_spring.is_moving() || edit_spring.is_moving() || scroll_spring.is_moving();
        let wait = if anim || reorder_drag.is_some() {
            Duration::from_millis(8)
        } else if let Some(at) = pending_search_at {
            at.saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(8), Duration::from_millis(240))
        } else {
            Duration::from_millis(240)
        };
        let _ = timer.wait(wait, anim || reorder_drag.is_some());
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
    Some(WeatherCitiesDialogResult {
        saved_cities: cities,
        active_city_index: active_idx,
        changed,
    })
}

#[cfg(test)]
mod weather_cities_tests {
    use super::*;

    fn city(name: &str) -> SavedWeatherCity {
        SavedWeatherCity {
            name: name.into(),
            display_name: name.into(),
            admin1: String::new(),
            country: "中国".into(),
            latitude: 0.0,
            longitude: 0.0,
        }
    }

    #[test]
    fn remove_and_reorder_saved_cities_keep_active_index_consistent() {
        let mut list = vec![city("北京"), city("上海"), city("榆中县")];
        let mut active = 3; // 榆中县 (index 2 + 1)

        // Move 榆中县 (2) to top (0) -> active must follow it to slot 1
        assert!(reorder_saved_weather_city(&mut list, &mut active, 2, 0));
        assert_eq!(list[0].name, "榆中县");
        assert_eq!(active, 1);

        // Move 北京 (1) to bottom (2) -> active (slot 1 / idx 0) unaffected
        assert!(reorder_saved_weather_city(&mut list, &mut active, 1, 2));
        assert_eq!(active, 1);
        assert_eq!(list[2].name, "北京");

        // Remove 上海 (idx 1, slot 2) -> active (slot 1) unaffected
        assert!(remove_saved_weather_city(&mut list, &mut active, 1));
        assert_eq!(list.len(), 2);
        assert_eq!(active, 1);

        // Remove active 榆中县 (idx 0, slot 1) -> stays at slot 1 (北京)
        assert!(remove_saved_weather_city(&mut list, &mut active, 0));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "北京");
        assert_eq!(active, 1);

        // Remove last city -> falls back to slot 0 (Auto Location)
        assert!(remove_saved_weather_city(&mut list, &mut active, 0));
        assert!(list.is_empty());
        assert_eq!(active, 0);
    }
}
