use crate::{
    dcomp::{color, Font, Graphics, Icon},
    geometry::Rect,
};
use std::{cell::Cell, sync::OnceLock, time::Instant};
use windows::{
    core::{w, Error, Result, HRESULT},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
                VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
            },
            WindowsAndMessaging::*,
        },
    },
};
use xz_core::{AppConfig, FpsMode, IslandStyle, SpringChannel, ThemeMode};

pub(crate) const CLASS: windows::core::PCWSTR = w!("XzIsland.Native.TrayPopup");
// The windows projection gates this ABI on Win32_UI_Controls.
#[repr(C)]
struct Margins {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmExtendFrameIntoClientArea(hwnd: HWND, margins: *const Margins) -> HRESULT;
}

const WM_MOUSELEAVE: u32 = 0x02A3;
const WIDTH: f32 = 252.;
const HEIGHT: f32 = 344.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Style(IslandStyle),
    Theme(ThemeMode),
    Fps(FpsMode),
    UnlockLyrics,
    Visibility,
    ReloadPlugins,
    Settings,
    Exit,
}

const FORMS: [(IslandStyle, &str); 2] = [
    (IslandStyle::Notch, "贴顶刘海"),
    (IslandStyle::Capsule, "悬浮胶囊"),
];
const THEMES: [(ThemeMode, &str, u32); 6] = [
    (ThemeMode::Auto, "琉璃·自动", 0x8092AC),
    (ThemeMode::LiquidGlass, "液态玻璃", 0x9ECADF),
    (ThemeMode::PureBlack, "极夜纯黑", 0x000000),
    (ThemeMode::PureBlackGlass, "纯黑毛玻璃", 0x0C0D10),
    (ThemeMode::Dark, "琉璃·深色", 0x303441),
    (ThemeMode::Light, "琉璃·浅色", 0xEEF0F5),
];
const FPS: [(FpsMode, &str); 4] = [
    (FpsMode::Auto, "智能"),
    (FpsMode::Manual(60), "60"),
    (FpsMode::Manual(120), "120"),
    (FpsMode::Manual(240), "240"),
];
const ROWS: [(Command, &str, Icon); 4] = [
    (Command::Visibility, "显示 / 隐藏灵动岛", Icon::System),
    (Command::ReloadPlugins, "热重载外部插件", Icon::Loop),
    (Command::Settings, "打开设置中心", Icon::Settings),
    (Command::Exit, "退出 XzIsland", Icon::LogOut),
];

fn form_rect(i: usize) -> Rect {
    Rect::xywh(21. + 106. * i as f32, 57., 104., 30.)
}

fn swatch_rect(i: usize) -> Rect {
    Rect::xywh(19. + 36. * i as f32, 105., 34., 32.)
}

fn fps_rect(i: usize) -> Rect {
    Rect::xywh(21. + 53. * i as f32, 163., 51., 27.)
}

fn row_rect(i: usize) -> Rect {
    Rect::xywh(17., 201. + 33. * i as f32, 218., 32.)
}

fn unlock_lyrics_rect() -> Rect {
    Rect::xywh(154., 17., 82., 24.)
}

fn command_at_with_lock((x, y): (f32, f32), lyrics_locked: bool) -> Option<Command> {
    if lyrics_locked && unlock_lyrics_rect().contains(x, y) {
        return Some(Command::UnlockLyrics);
    }
    command_at((x, y))
}

fn command_at((x, y): (f32, f32)) -> Option<Command> {
    FORMS
        .iter()
        .enumerate()
        .map(|(i, &(style, _))| (form_rect(i), Command::Style(style)))
        .chain(
            THEMES
                .iter()
                .enumerate()
                .map(|(i, &(theme, _, _))| (swatch_rect(i), Command::Theme(theme))),
        )
        .chain(
            FPS.iter()
                .enumerate()
                .map(|(i, &(fps, _))| (fps_rect(i), Command::Fps(fps))),
        )
        .chain(
            ROWS.iter()
                .enumerate()
                .map(|(i, &(cmd, _, _))| (row_rect(i), cmd)),
        )
        .find_map(|(rect, cmd)| rect.contains(x, y).then_some(cmd))
}

#[derive(Default)]
struct Input {
    pointer: Option<Option<(i32, i32)>>,
    click: Option<(i32, i32)>,
    close: bool,
}

thread_local! {
    static INPUT: Cell<Input> = const { Cell::new(Input { pointer: None, click: None, close: false }) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let point = || ((lp.0 as i16) as i32, ((lp.0 >> 16) as i16) as i32);
    let close = match msg {
        WM_ACTIVATE => wp.0 as u16 == WA_INACTIVE as u16,
        WM_KEYDOWN => wp.0 == usize::from(VK_ESCAPE.0),
        WM_KILLFOCUS | WM_CLOSE | WM_CANCELMODE | WM_DPICHANGED | WM_DISPLAYCHANGE => true,
        _ => false,
    };
    if close {
        INPUT.with(|input| {
            let mut value = input.take();
            value.close = true;
            input.set(value);
        });
        return LRESULT(0);
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONUP => {
            INPUT.with(|input| {
                let mut value = input.take();
                if msg == WM_LBUTTONUP {
                    value.click = Some(point());
                }
                value.pointer = Some((msg != WM_MOUSELEAVE).then(point));
                input.set(value);
            });
            if msg == WM_MOUSEMOVE {
                let _ = unsafe {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    })
                };
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn fit(work: RECT, cursor: POINT, width: i32, height: i32, gap: i32) -> (i32, i32) {
    let above = cursor.y.saturating_sub(gap).saturating_sub(height);
    let y = if above >= work.top {
        above
    } else {
        cursor.y.saturating_add(gap)
    };
    let max_x = (work.right - width).max(work.left);
    let max_y = (work.bottom - height).max(work.top);
    (
        cursor.x.saturating_sub(width / 2).clamp(work.left, max_x),
        y.clamp(work.top, max_y),
    )
}

struct PopupWindow(HWND);

impl Drop for PopupWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
        INPUT.with(Cell::take);
    }
}

pub(crate) struct Popup {
    graphics: Graphics,
    _window: PopupWindow,
    hwnd: HWND,
    acrylic: bool,
    scale: f32,
    size: (f32, f32),
    hovered: Option<Command>,
    style: IslandStyle,
    theme: ThemeMode,
    fps: FpsMode,
    visible: bool,
    lyrics_locked: bool,
    lang: xz_core::UiLang,
    open_spring: SpringChannel,
    last_step: Instant,
    opened_at: Instant,
    prev_mouse: (bool, bool, bool),
}

impl Popup {
    pub(crate) fn show(x: i32, y: i32, config: &AppConfig) -> Result<Self> {
        unsafe {
            let cursor = POINT { x, y };
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return Err(Error::from_win32());
            }
            let (mut dpi, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            let work = info.rcWork;
            let dpi = dpi
                .min(((work.right - work.left) as f32 * 96. / WIDTH) as u32)
                .min(((work.bottom - work.top) as f32 * 96. / HEIGHT) as u32)
                .max(1);
            let scale = dpi as f32 / 96.;
            let (width, height) = (
                (WIDTH * scale).ceil() as i32,
                (HEIGHT * scale).ceil() as i32,
            );
            let (x, y) = fit(work, cursor, width, height, (8. * scale).round() as i32);

            static REGISTERED: OnceLock<()> = OnceLock::new();
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            if REGISTERED.get().is_none() {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(wndproc),
                    hInstance: instance,
                    lpszClassName: CLASS,
                    hCursor: LoadCursorW(None, IDC_ARROW)?,
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    return Err(Error::from_win32());
                }
                let _ = REGISTERED.set(());
            }

            INPUT.with(Cell::take);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                CLASS,
                w!("XzIsland Native"),
                WS_POPUP,
                x,
                y,
                width,
                height,
                None,
                None,
                instance,
                None,
            )?;
            let window = PopupWindow(hwnd);
            let _ = crate::backdrop::exclude_from_capture(hwnd);
            let set = |attribute, value: i32| {
                DwmSetWindowAttribute(
                    hwnd,
                    attribute,
                    (&value as *const i32).cast(),
                    size_of::<i32>() as u32,
                )
            };
            let _ = set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
            let _ = set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
            let _ = set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE as i32);
            let acrylic = set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0).is_ok()
                && DwmExtendFrameIntoClientArea(
                    hwnd,
                    &Margins {
                        left: -1,
                        right: -1,
                        top: -1,
                        bottom: -1,
                    },
                )
                .is_ok();
            if !acrylic {
                let radius = (18. * scale).round() as i32;
                let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, radius, radius);
                if !region.is_invalid() && SetWindowRgn(hwnd, region, false) == 0 {
                    let _ = DeleteObject(region);
                }
            }
            let mut open_spring = SpringChannel::new(0.0);
            open_spring.target = 100.0;
            open_spring.velocity = 240.0;
            let mut popup = Self {
                graphics: Graphics::new(
                    hwnd,
                    width as u32,
                    height as u32,
                    dpi,
                    config.performance.gpu_preference,
                    config.personalization.font_scale.clamp(0.85, 1.20),
                    config.personalization.bold_text,
                    config.personalization.font_preset,
                    &config.personalization.custom_font_family,
                )?,
                _window: window,
                hwnd,
                acrylic,
                scale,
                size: (width as f32 / scale, height as f32 / scale),
                hovered: None,
                style: config.personalization.island_style,
                theme: config.personalization.theme_mode,
                fps: config.performance.fps_mode,
                visible: config.general.island_visible,
                lyrics_locked: config.personalization.desktop_lyrics_locked,
                lang: xz_core::UiLang::from_code(&config.general.language),
                open_spring,
                last_step: Instant::now(),
                opened_at: Instant::now(),
                prev_mouse: (
                    GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0,
                    GetAsyncKeyState(i32::from(VK_RBUTTON.0)) < 0,
                    GetAsyncKeyState(i32::from(VK_MBUTTON.0)) < 0,
                ),
            };
            popup.draw()?;
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
            Ok(popup)
        }
    }

    pub(crate) fn is_animating(&self) -> bool {
        self.open_spring.is_moving()
    }

    pub(crate) fn update(&mut self) -> Result<(bool, Option<Command>)> {
        let input = INPUT.with(Cell::take);
        let locked = self.lyrics_locked;
        let at = |(x, y): (i32, i32)| {
            command_at_with_lock((x as f32 / self.scale, y as f32 / self.scale), locked)
        };
        let command = input.click.and_then(at);
        if input.close || command.is_some() {
            return Ok((true, command));
        }
        // Global outside-click dismiss guard so tray popup closes crisply even if focus wasn't granted.
        let l = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 };
        let r = unsafe { GetAsyncKeyState(i32::from(VK_RBUTTON.0)) < 0 };
        let m = unsafe { GetAsyncKeyState(i32::from(VK_MBUTTON.0)) < 0 };
        let edge =
            (l && !self.prev_mouse.0) || (r && !self.prev_mouse.1) || (m && !self.prev_mouse.2);
        self.prev_mouse = (l, r, m);
        if edge && self.opened_at.elapsed() >= std::time::Duration::from_millis(40) {
            let mut cur = POINT::default();
            let mut rect = RECT::default();
            if unsafe {
                GetCursorPos(&mut cur).is_ok() && GetWindowRect(self.hwnd, &mut rect).is_ok()
            } && (cur.x < rect.left
                || cur.x >= rect.right
                || cur.y < rect.top
                || cur.y >= rect.bottom)
            {
                return Ok((true, None));
            }
        }
        let mut redraw = false;
        if self.open_spring.is_moving() {
            let now = Instant::now();
            let dt = now
                .saturating_duration_since(self.last_step)
                .as_secs_f32()
                .clamp(0.001, 0.04);
            self.last_step = now;
            self.open_spring.step_tuned(dt, 440.0, 0.74);
            redraw = true;
        }
        let hovered = input
            .pointer
            .map_or(self.hovered, |pointer| pointer.and_then(at));
        // Pointer events invalidate only on a change. Keep the highlight across unrelated wakes.
        if hovered != self.hovered {
            self.hovered = hovered;
            redraw = true;
        }
        if redraw {
            self.draw()?;
        }
        Ok((false, None))
    }

    fn draw(&mut self) -> Result<()> {
        let open_t = (self.open_spring.value / 100.0).clamp(0.0, 1.06);
        let anim_scale = (0.92 + 0.08 * open_t).clamp(0.90, 1.02);
        let anim_dy = (1.0 - open_t) * 10.0;
        let anim_alpha = open_t.clamp(0.0, 1.0);
        let animated = self.open_spring.is_moving()
            && (anim_alpha < 0.995 || (anim_scale - 1.0).abs() > 0.002 || anim_dy.abs() > 0.1);
        let ink = color(0xF4F6FA, 1.);
        let secondary = color(0xA1A9B8, 1.);
        let accent = color(0x8CBAFF, 1.);
        let track = color(0xF4F6FA, 0.065);
        let highlight = color(0xF4F6FA, 0.10);
        let selected = color(0x3B82F6, 0.25);
        let shell = Rect::xywh(0., 0., self.size.0, self.size.1);
        self.graphics.begin();
        // 卡片背景与边框始终铺满 DWM 圆角窗口，仅内部内容做淡入与轻位移，彻底消除进场缩小时四周露底缝
        self.graphics.rounded(
            shell,
            0.,
            color(0x1C1C22, if self.acrylic { 0.72 } else { 1. }),
        );
        self.graphics.border(
            Rect::xywh(0.5, 0.5, WIDTH - 1., HEIGHT - 1.),
            9.,
            color(0xF4F6FA, 0.14),
            false,
        );
        let use_layer = animated && self.graphics.begin_content_layer()?;
        let g = &self.graphics;
        g.text(
            "XzIsland Native",
            Rect::xywh(19., 12., 164., 33.),
            Font::Title,
            ink,
            false,
        );
        if self.lyrics_locked {
            let badge = unlock_lyrics_rect();
            let hov = self.hovered == Some(Command::UnlockLyrics);
            g.rounded(badge, 12., color(0x3B82F6, if hov { 0.44 } else { 0.30 }));
            g.border(badge, 12., color(0x93C5FD, 0.55), false);
            g.text(
                xz_core::tr(self.lang, "解锁歌词", "Unlock"),
                badge,
                Font::Small,
                color(0xFFFFFF, 1.0),
                true,
            );
        } else {
            let badge = Rect::xywh(184., 18., 50., 22.);
            g.rounded(badge, 11., track);
            g.text(
                concat!("v", env!("CARGO_PKG_VERSION")),
                badge,
                Font::MicroMono,
                secondary,
                true,
            );
        }

        g.rounded(Rect::xywh(17., 53., 218., 38.), 19., track);
        for (i, &(style, label_zh)) in FORMS.iter().enumerate() {
            let label = match style {
                IslandStyle::Notch => xz_core::tr(self.lang, label_zh, "Top Notch"),
                IslandStyle::Capsule => xz_core::tr(self.lang, label_zh, "Floating Pill"),
            };
            let rect = form_rect(i);
            let active = style == self.style;
            if active || self.hovered == Some(Command::Style(style)) {
                g.rounded(rect, 15., if active { selected } else { highlight });
            }
            g.text(
                label,
                rect,
                Font::Ui,
                if active { ink } else { secondary },
                true,
            );
        }

        let preview_theme = match self.hovered {
            Some(Command::Theme(theme)) => theme,
            _ => self.theme,
        };
        for (i, &(theme, label, rgb)) in THEMES.iter().enumerate() {
            let rect = swatch_rect(i);
            let cx = (rect.left + rect.right) / 2.;
            let ring = Rect::xywh(cx - 13., 108., 26., 26.);
            let dot = Rect::xywh(cx - 10., 111., 20., 20.);
            g.rounded(dot, 10., color(rgb, 1.));
            g.border(dot, 10., color(0xF4F6FA, 0.22), false);
            if self.theme == theme || preview_theme == theme {
                g.border(
                    ring,
                    13.,
                    if self.theme == theme {
                        accent
                    } else {
                        secondary
                    },
                    false,
                );
            }
            if preview_theme == theme {
                let localized = match theme {
                    ThemeMode::Auto => xz_core::tr(self.lang, label, "Auto"),
                    ThemeMode::PureBlack => xz_core::tr(self.lang, label, "Pure Black"),
                    ThemeMode::PureBlackGlass => xz_core::tr(self.lang, label, "Obsidian Glass"),
                    ThemeMode::Dark => xz_core::tr(self.lang, label, "Dark Frosted"),
                    ThemeMode::Light => xz_core::tr(self.lang, label, "Light Frosted"),
                    ThemeMode::LiquidGlass => xz_core::tr(self.lang, label, "Liquid Glass"),
                };
                g.text(
                    localized,
                    Rect::xywh(17., 135., 218., 18.),
                    Font::Small,
                    secondary,
                    true,
                );
            }
        }

        g.rounded(Rect::xywh(17., 159., 218., 35.), 17., track);
        for (i, &(fps, label_zh)) in FPS.iter().enumerate() {
            let label = if fps == FpsMode::Auto {
                xz_core::tr(self.lang, label_zh, "Auto")
            } else {
                label_zh
            };
            let rect = fps_rect(i);
            let active = self.fps == fps;
            if active || self.hovered == Some(Command::Fps(fps)) {
                g.rounded(rect, 13., if active { selected } else { highlight });
            }
            let font = if fps == FpsMode::Auto {
                Font::Small
            } else {
                Font::Mono
            };
            g.text(
                label,
                rect,
                font,
                if active { ink } else { secondary },
                true,
            );
        }

        for (i, &(command, label_zh, icon)) in ROWS.iter().enumerate() {
            let label = match command {
                Command::Visibility => xz_core::tr(self.lang, label_zh, "Show / Hide Island"),
                Command::ReloadPlugins => xz_core::tr(self.lang, label_zh, "Reload Plugins"),
                Command::Settings => xz_core::tr(self.lang, label_zh, "Open Settings"),
                Command::Exit => xz_core::tr(self.lang, label_zh, "Quit XzIsland"),
                _ => label_zh,
            };
            let rect = row_rect(i);
            if self.hovered == Some(command) {
                g.rounded(rect, 8., highlight);
            }
            let cy = (rect.top + rect.bottom) / 2.;
            g.symbol(icon, 32., cy, 0.85, secondary);
            g.text(
                label,
                Rect::xywh(49., rect.top, 160., 32.),
                Font::Ui,
                ink,
                false,
            );
            if command == Command::Visibility {
                let status = if self.visible { 0x22C55E } else { 0x727B8E };
                g.rounded(Rect::xywh(215., cy - 3., 6., 6.), 3., color(status, 1.));
            }
        }
        if use_layer {
            self.graphics.composite_content_layer_offset(
                None,
                (self.size.0 * 0.5, self.size.1 * 0.5),
                (0., anim_dy),
                anim_scale,
                anim_alpha,
            )?;
        }
        self.graphics.present()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_fits_negative_origins_and_a_taskbar_on_either_edge() {
        let work = RECT {
            left: -1910,
            top: -1060,
            right: 0,
            bottom: -40,
        };
        assert_eq!(
            fit(work, POINT { x: -10, y: -15 }, 378, 516, 12),
            (-378, -556)
        );
        assert_eq!(
            fit(work, POINT { x: -1900, y: -1070 }, 378, 516, 12),
            (-1910, -1058)
        );
    }

    #[test]
    fn popup_hit_targets_follow_the_drawn_controls() {
        assert_eq!(
            command_at((180., 70.)),
            Some(Command::Style(IslandStyle::Capsule))
        );
        assert_eq!(
            command_at((215., 120.)),
            Some(Command::Theme(ThemeMode::Light))
        );
        assert_eq!(
            command_at((156., 176.)),
            Some(Command::Fps(FpsMode::Manual(120)))
        );
        assert_eq!(command_at((40., 315.)), Some(Command::Exit));
        assert_eq!(command_at((120., 146.)), None);
    }

    #[test]
    fn fit_never_panics_when_work_area_is_smaller_than_popup() {
        let tiny = RECT {
            left: 100,
            top: 50,
            right: 200,
            bottom: 120,
        };
        assert_eq!(fit(tiny, POINT { x: 150, y: 80 }, 400, 500, 8), (100, 50));
    }
}
