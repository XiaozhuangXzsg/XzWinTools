use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

use windows::{
    core::{w, Result, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{Direct2D::Common::D2D1_COLOR_F, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            },
            Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    },
};
use xz_bridges::{
    dock::{
        activate_or_toggle_app, close_app_windows, default_pinned_apps, display_name_from_path,
        empty_recycle_bin, enumerate_running_apps, is_foreground_fullscreen, launch_dock_app,
        normalize_exe_key, open_recycle_bin, query_recycle_bin, RecycleBinInfo, RunningDockApp,
        TaskbarVisibilityGuard,
    },
    shell_icons::{extract_shell_icon, IconPixels},
    wallpaper::sample_current_wallpaper,
};
use xz_core::{
    load_config, load_mac_dock_config, save_mac_dock_config, AppConfig, CoreThemeFamily,
    DockPinnedApp, MacDockConfig, SpringChannel, ThemeMode, WallpaperPalette,
};

use crate::{
    backdrop::exclude_from_capture,
    context_menu::{show_liuli_context_menu, MenuItem, MenuOutcome},
    dcomp::{color, is_device_lost_error, Font, Graphics, SharedGpuCore},
    desktop_widgets::{backdrop_frame_interval_hz, monitor_refresh_hz, widget_frame_interval_hz},
    floating_widget::WIDGET_TITLE_PREFIX,
    geometry::Rect,
    liquid_shader::LiquidGlassParams,
    liuli::resolve_liuli_surface,
    window::{ThreadContext, Timer, TimerResolution},
};

const CLASS: PCWSTR = w!("XzIsland.Native.MacDock");
const WM_MOUSELEAVE: u32 = 0x02A3;
const TOOLTIP_BAND_DP: f32 = 34.0;
const SHELF_PAD_X: f32 = 12.0;
const SHELF_PAD_TOP: f32 = 8.0;
const SHELF_PAD_BOTTOM: f32 = 11.0;
const ICON_GAP_DP: f32 = 7.0;
const SEP_WIDTH_DP: f32 = 14.0;
const MAG_RADIUS_SLOTS: f32 = 2.4;

pub const MAC_DOCK_WIDGET_ID: &str = "builtin.mac_dock";

pub fn mac_dock_window_title() -> String {
    format!("{WIDGET_TITLE_PREFIX}Mac 程序坞 [{MAC_DOCK_WIDGET_ID}]")
}

pub fn run_mac_dock() -> std::result::Result<(), String> {
    run_native(None, None).map_err(|e| e.to_string())
}

pub(crate) fn run_mac_dock_with_gpu(
    shared_gpu: Option<crate::widget_host::SharedGpuSlot>,
    on_hwnd: Option<Box<dyn FnOnce(HWND) + Send>>,
) -> std::result::Result<(), String> {
    run_native(shared_gpu, on_hwnd).map_err(|e| e.to_string())
}

#[derive(Clone, Debug)]
enum DockEntryKind {
    Pinned {
        pin_index: usize,
        app: DockPinnedApp,
        running: Option<RunningDockApp>,
    },
    Running(RunningDockApp),
    Separator,
    RecycleBin,
}

#[derive(Clone, Debug)]
struct DockSlot {
    key: String,
    label: String,
    kind: DockEntryKind,
    scale: f32,
    center_x: f32,
    size: f32,
    rect: Rect,
}

enum Event {
    Paint,
    Move(POINT),
    Leave,
    LeftDown(POINT),
    LeftUp(POINT),
    RightUp(POINT),
    DropFiles(Vec<PathBuf>),
    DpiChanged(u32),
    ReloadConfig,
    Close,
}

thread_local! {
    static DOCK_PRESSED: Cell<bool> = const { Cell::new(false) };
    static DOCK_EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn primary_monitor_geometry() -> (RECT, RECT, u32) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut work, mut monitor) = (
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
        );
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            work = info.rcWork;
            monitor = info.rcMonitor;
        }
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        (work, monitor, dpi_x.max(96))
    }
}

unsafe extern "system" fn dock_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let _ = ValidateRect(hwnd, None);
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::Paint));
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::Move(pt)));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::Leave));
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            SetCapture(hwnd);
            DOCK_PRESSED.set(true);
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::LeftDown(pt)));
            return LRESULT(0);
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if DOCK_PRESSED.replace(false) {
                DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::Leave));
            }
            if msg == WM_CANCELMODE && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
        WM_LBUTTONUP => {
            if !DOCK_PRESSED.replace(false) {
                return LRESULT(0);
            }
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            let pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::LeftUp(pt)));
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let mut pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ClientToScreen(hwnd, &mut pt);
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::RightUp(pt)));
            return LRESULT(0);
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wp.0 as *mut _);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len > 0 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    DragQueryFileW(hdrop, i, Some(&mut buf));
                    if let Some(end) = buf.iter().position(|&c| c == 0) {
                        paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..end])));
                    }
                }
            }
            DragFinish(hdrop);
            if !paths.is_empty() {
                DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::DropFiles(paths)));
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let new_dpi = (wp.0 & 0xFFFF) as u32;
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::DpiChanged(new_dpi)));
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::ReloadConfig));
            return LRESULT(0);
        }
        WM_CLOSE => {
            DOCK_EVENTS.with_borrow_mut(|q| q.push(Event::Close));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Pure mathematical parabolic cosine magnification factor for a dock icon at horizontal
/// distance `dx_slots` (in base icon slot units) from the pointer.
pub fn dock_magnification_factor(dx_slots: f32, max_mag: f32) -> f32 {
    if max_mag <= 1.01 || dx_slots.abs() >= MAG_RADIUS_SLOTS {
        return 1.0;
    }
    let norm = (dx_slots.abs() / MAG_RADIUS_SLOTS).clamp(0.0, 1.0);
    let wave = (norm * std::f32::consts::FRAC_PI_2).cos();
    1.0 + (max_mag - 1.0) * wave * wave
}

struct DragReorder {
    pin_index: usize,
    origin_x: f32,
    moved: bool,
}

struct MacDockState {
    hwnd: HWND,
    graphics: Graphics,
    system_light: bool,
    can_capture: bool,
    dpi: u32,
    app_cfg: AppConfig,
    dock_cfg: MacDockConfig,
    wallpaper_palette: WallpaperPalette,
    running_apps: Vec<RunningDockApp>,
    recycle_bin: RecycleBinInfo,
    slots: Vec<DockSlot>,
    slot_scales: HashMap<String, f32>,
    bounce_until: HashMap<String, Instant>,
    icon_req_tx: mpsc::Sender<(String, PathBuf, bool)>,
    icon_res_rx: mpsc::Receiver<(String, Option<IconPixels>)>,
    icon_inflight: HashSet<String>,
    failed_icons: HashSet<String>,
    trash_req_tx: mpsc::Sender<()>,
    trash_res_rx: mpsc::Receiver<RecycleBinInfo>,
    trash_inflight: bool,
    pointer: Option<(f32, f32)>,
    hovered_slot: Option<usize>,
    tracking: bool,
    drag_reorder: Option<DragReorder>,
    hide_spring: SpringChannel,
    lifecycle_spring: SpringChannel,
    closing: bool,
    hidden_by_fullscreen: bool,
    auto_hidden: bool,
    host_size_dp: (f32, f32),
    win_pos: POINT,
    win_phys: (i32, i32),
    taskbar_guard: TaskbarVisibilityGuard,
    last_step: Instant,
    last_gpu_draw: Instant,
    last_live_poll: Instant,
    last_system_poll: Instant,
    active_backdrop_until: Option<Instant>,
    smoothed_luma: f32,
    adaptive_luma_light: bool,
    gpu_crossfading: bool,
}

impl MacDockState {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn sync_dpi_from_hwnd(&mut self) {
        let win_dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if win_dpi >= 96 && win_dpi != self.dpi {
            self.dpi = win_dpi;
        }
    }

    fn actual_physical_rect(&self) -> [i32; 4] {
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_ok()
            && wr.right > wr.left
            && wr.bottom > wr.top
        {
            [wr.left, wr.top, wr.right, wr.bottom]
        } else {
            [
                self.win_pos.x,
                self.win_pos.y,
                self.win_pos.x + self.win_phys.0.max(1),
                self.win_pos.y + self.win_phys.1.max(1),
            ]
        }
    }

    fn make_slots(
        dock_cfg: &MacDockConfig,
        running_apps: &[RunningDockApp],
        recycle_bin: &RecycleBinInfo,
        slot_scales: &HashMap<String, f32>,
    ) -> Vec<DockSlot> {
        let mut running_by_key: HashMap<String, RunningDockApp> = running_apps
            .iter()
            .cloned()
            .map(|a| (a.exe_key.clone(), a))
            .collect();

        let mut entries: Vec<(String, String, DockEntryKind)> = Vec::new();
        for (pin_index, app) in dock_cfg.pinned_apps.iter().enumerate() {
            let key = normalize_exe_key(&app.path);
            let running = running_by_key.remove(&key);
            let label = if app.name.is_empty() {
                display_name_from_path(&app.path)
            } else {
                app.name.clone()
            };
            entries.push((
                key,
                label,
                DockEntryKind::Pinned {
                    pin_index,
                    app: app.clone(),
                    running,
                },
            ));
        }

        if dock_cfg.show_running_apps {
            let mut unpinned: Vec<RunningDockApp> = running_apps
                .iter()
                .filter(|a| running_by_key.contains_key(&a.exe_key))
                .cloned()
                .collect();
            unpinned.truncate(10);
            if !unpinned.is_empty() {
                if !entries.is_empty() {
                    entries.push((
                        "__sep_running".into(),
                        String::new(),
                        DockEntryKind::Separator,
                    ));
                }
                for app in unpinned {
                    entries.push((
                        app.exe_key.clone(),
                        app.display_name.clone(),
                        DockEntryKind::Running(app),
                    ));
                }
            }
        }

        if dock_cfg.show_recycle_bin {
            if !entries.is_empty() {
                entries.push((
                    "__sep_trash".into(),
                    String::new(),
                    DockEntryKind::Separator,
                ));
            }
            let trash_label = if recycle_bin.item_count == 0 {
                "废纸篓（空）".to_owned()
            } else {
                format!("废纸篓（{} 项）", recycle_bin.item_count)
            };
            entries.push((
                "__recycle_bin".into(),
                trash_label,
                DockEntryKind::RecycleBin,
            ));
        }

        entries
            .into_iter()
            .map(|(key, label, kind)| {
                let scale = slot_scales.get(&key).copied().unwrap_or(1.0);
                DockSlot {
                    key,
                    label,
                    kind,
                    scale,
                    center_x: 0.0,
                    size: dock_cfg.icon_size,
                    rect: Rect::xywh(0.0, 0.0, 0.0, 0.0),
                }
            })
            .collect()
    }

    fn rebuild_slots(&mut self) {
        self.slots = Self::make_slots(
            &self.dock_cfg,
            &self.running_apps,
            &self.recycle_bin,
            &self.slot_scales,
        );
        // Negative cache & animated scale map are bounded by the current slot set.
        self.failed_icons
            .retain(|key| self.slots.iter().any(|slot| &slot.key == key));
        self.slot_scales
            .retain(|key, _| self.slots.iter().any(|slot| &slot.key == key));
        self.enqueue_missing_icons();
    }

    fn enqueue_missing_icons(&mut self) {
        for slot in &self.slots {
            let path_opt = match &slot.kind {
                DockEntryKind::Pinned { app, .. } => Some(PathBuf::from(&app.path)),
                DockEntryKind::Running(app) => Some(app.exe_path.clone()),
                DockEntryKind::Separator | DockEntryKind::RecycleBin => None,
            };
            let Some(path) = path_opt else {
                continue;
            };
            if self.graphics.has_cached_icon(&slot.key)
                || self.icon_inflight.contains(&slot.key)
                || self.failed_icons.contains(&slot.key)
                || !path.exists()
            {
                continue;
            }
            let is_dir = path.is_dir();
            if self
                .icon_req_tx
                .send((slot.key.clone(), path, is_dir))
                .is_err()
            {
                break;
            }
            self.icon_inflight.insert(slot.key.clone());
        }
    }

    fn drain_icons(&mut self) -> bool {
        let mut uploaded = false;
        for _ in 0..16 {
            let Ok((key, pixels)) = self.icon_res_rx.try_recv() else {
                break;
            };
            self.icon_inflight.remove(&key);
            let Some(pixels) = pixels else {
                if self.slots.iter().any(|slot| slot.key == key) {
                    self.failed_icons.insert(key);
                }
                continue;
            };
            if self
                .graphics
                .cache_icon_bgra(key, pixels.width, pixels.height, &pixels.bgra)
            {
                uploaded = true;
            }
        }
        uploaded
    }

    fn compute_layout(&mut self) -> (f32, f32, Rect) {
        let (_, mon, dpi) = primary_monitor_geometry();
        let max_host_w =
            (((mon.right - mon.left) as f32 / (dpi as f32 / 96.0).max(0.5)) - 24.0).max(320.0);
        let mut base = self.dock_cfg.icon_size;
        let max_mag = self.dock_cfg.magnification;

        let measure_total = |b: f32, slots: &[DockSlot]| -> f32 {
            let mut w = SHELF_PAD_X * 2.0;
            let mut first = true;
            for slot in slots {
                if !first {
                    w += ICON_GAP_DP;
                }
                first = false;
                match slot.kind {
                    DockEntryKind::Separator => w += SEP_WIDTH_DP,
                    _ => w += b * slot.scale,
                }
            }
            w
        };
        let raw_total = measure_total(base, &self.slots);
        if raw_total + 24.0 > max_host_w && raw_total > 1.0 {
            let shrink = ((max_host_w - 24.0) / raw_total).clamp(0.45, 1.0);
            base = (base * shrink).max(24.0);
        }
        let mut total_w = measure_total(base, &self.slots);
        let max_shelf_w = (max_host_w - 24.0).max(96.0);
        if total_w > max_shelf_w && total_w > 1.0 {
            // Proportionally shrink icon base size so rightmost icons and Trash never clip.
            let ratio = (max_shelf_w / total_w).clamp(0.45, 1.0);
            base = (base * ratio).max(20.0);
            total_w = measure_total(base, &self.slots);
        }
        let max_icon = base * max_mag;
        let shelf_h = base + SHELF_PAD_TOP + SHELF_PAD_BOTTOM;
        let host_h = (max_icon + TOOLTIP_BAND_DP + SHELF_PAD_BOTTOM + 18.0).ceil();

        let shelf_w = total_w.max(96.0).min(max_shelf_w);
        let host_w = (shelf_w + 24.0).ceil();
        let shelf_left = (host_w - shelf_w) * 0.5;
        let shelf_top = host_h - shelf_h;
        let shelf_rect = Rect::xywh(shelf_left, shelf_top, shelf_w, shelf_h);

        let baseline_bottom = host_h - SHELF_PAD_BOTTOM;
        let now = Instant::now();
        let mut x = shelf_left + SHELF_PAD_X;
        let mut first = true;
        for slot in &mut self.slots {
            if !first {
                x += ICON_GAP_DP;
            }
            first = false;
            match slot.kind {
                DockEntryKind::Separator => {
                    slot.size = SEP_WIDTH_DP;
                    slot.center_x = x + SEP_WIDTH_DP * 0.5;
                    slot.rect = Rect::xywh(x, shelf_top + 10.0, SEP_WIDTH_DP, shelf_h - 20.0);
                    x += SEP_WIDTH_DP;
                }
                _ => {
                    let s = base * slot.scale;
                    let bounce_lift = self
                        .bounce_until
                        .get(&slot.key)
                        .and_then(|until| until.checked_duration_since(now))
                        .map(|rem| {
                            let prog = 1.0 - (rem.as_secs_f32() / 0.72).clamp(0.0, 1.0);
                            ((prog * std::f32::consts::TAU * 1.5).sin().abs()) * (1.0 - prog) * 18.0
                        })
                        .unwrap_or(0.0);
                    slot.size = s;
                    slot.center_x = x + s * 0.5;
                    let top = baseline_bottom - s - bounce_lift;
                    slot.rect = Rect::xywh(x, top, s, s);
                    x += s;
                }
            }
        }
        self.host_size_dp = (host_w, host_h);
        (host_w, host_h, shelf_rect)
    }

    fn sync_window_placement(&mut self) -> Result<()> {
        let (work, monitor, mon_dpi) = primary_monitor_geometry();
        if mon_dpi >= 96 && mon_dpi != self.dpi {
            self.dpi = mon_dpi;
        }
        let sc = self.scale();
        let (host_w_dp, host_h_dp) = self.host_size_dp;
        let phys_w = (host_w_dp * sc).ceil() as i32;
        let phys_h = (host_h_dp * sc).ceil() as i32;

        let base_rect = if self.dock_cfg.hide_windows_taskbar {
            monitor
        } else {
            work
        };
        let mon_w = (base_rect.right - base_rect.left).max(320);
        let x = base_rect.left + (mon_w - phys_w) / 2;
        let margin_px = (self.dock_cfg.bottom_margin_dp * sc).round() as i32;
        let hidden_offset = (self.hide_spring.value.clamp(0.0, 1.0)
            * (phys_h as f32 + margin_px as f32 + 12.0))
            .round() as i32;
        let y = base_rect.bottom - phys_h - margin_px + hidden_offset;

        if self.win_pos.x != x
            || self.win_pos.y != y
            || self.win_phys.0 != phys_w
            || self.win_phys.1 != phys_h
        {
            self.win_pos = POINT { x, y };
            self.win_phys = (phys_w, phys_h);
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    phys_w,
                    phys_h,
                    SWP_NOACTIVATE,
                )?;
            }
        }
        Ok(())
    }

    fn is_animating(&self) -> bool {
        if self.closing
            || self.lifecycle_spring.is_moving()
            || self.hide_spring.is_moving()
            || !self.bounce_until.is_empty()
        {
            return true;
        }
        let base = self.dock_cfg.icon_size.max(1.0);
        let step_w = base + ICON_GAP_DP;
        let pointer_x = self.pointer.map(|(px, _)| px);
        for slot in &self.slots {
            if matches!(slot.kind, DockEntryKind::Separator) {
                continue;
            }
            let target = pointer_x
                .map(|px| {
                    dock_magnification_factor(
                        (px - slot.center_x) / step_w,
                        self.dock_cfg.magnification,
                    )
                })
                .unwrap_or(1.0);
            if (slot.scale - target).abs() > 0.004 {
                return true;
            }
        }
        false
    }

    fn step_motion(&mut self, now: Instant) {
        let dt = now
            .saturating_duration_since(self.last_step)
            .as_secs_f32()
            .clamp(0.001, 0.04);
        self.last_step = now;

        self.bounce_until.retain(|_, until| *until > now);

        let enable_motion = self.app_cfg.personalization.enable_liquid_motion;
        if enable_motion {
            let (l_stiff, l_damp) = if self.closing {
                (560.0, 1.0)
            } else {
                (440.0, 0.96)
            };
            self.lifecycle_spring.step_tuned(dt, l_stiff, l_damp);
            self.hide_spring.step_tuned(dt, 420.0, 0.94);
        } else {
            self.lifecycle_spring = SpringChannel::new(self.lifecycle_spring.target);
            self.hide_spring = SpringChannel::new(self.hide_spring.target);
        }

        let base = self.dock_cfg.icon_size.max(1.0);
        let step_w = base + ICON_GAP_DP;
        let pointer_x = self.pointer.map(|(px, _)| px);
        let lerp_alpha = if enable_motion {
            1.0 - (-22.0 * dt).exp()
        } else {
            1.0
        };
        for slot in &mut self.slots {
            if matches!(slot.kind, DockEntryKind::Separator) {
                slot.scale = 1.0;
                continue;
            }
            let target = pointer_x
                .map(|px| {
                    dock_magnification_factor(
                        (px - slot.center_x) / step_w,
                        self.dock_cfg.magnification,
                    )
                })
                .unwrap_or(1.0);
            let next = slot.scale + (target - slot.scale) * lerp_alpha;
            slot.scale = if (next - target).abs() < 0.003 {
                target
            } else {
                next
            };
            self.slot_scales.insert(slot.key.clone(), slot.scale);
        }
    }

    fn slot_at(&self, local: (f32, f32)) -> Option<usize> {
        self.slots.iter().enumerate().find_map(|(i, s)| {
            if matches!(s.kind, DockEntryKind::Separator) {
                return None;
            }
            let hit = Rect::xywh(
                s.rect.left - ICON_GAP_DP * 0.5,
                s.rect.top - 6.0,
                (s.rect.right - s.rect.left) + ICON_GAP_DP,
                (s.rect.bottom - s.rect.top) + 18.0,
            );
            hit.contains(local.0, local.1).then_some(i)
        })
    }

    fn poll_system(&mut self) -> bool {
        self.last_system_poll = Instant::now();
        let next_running = enumerate_running_apps();
        let fs = self.dock_cfg.hide_in_fullscreen && is_foreground_fullscreen();
        let mut changed = false;

        if self.dock_cfg.show_recycle_bin
            && !self.trash_inflight
            && self.trash_req_tx.send(()).is_ok()
        {
            self.trash_inflight = true;
        }
        if next_running != self.running_apps {
            self.running_apps = next_running;
            changed = true;
        }
        if fs != self.hidden_by_fullscreen {
            self.hidden_by_fullscreen = fs;
            changed = true;
        }
        if changed {
            self.rebuild_slots();
        }
        self.update_hide_target();
        changed
    }

    fn drain_trash(&mut self) -> bool {
        let mut latest = None;
        while let Ok(info) = self.trash_res_rx.try_recv() {
            self.trash_inflight = false;
            latest = Some(info);
        }
        if let Some(next_trash) = latest {
            if next_trash != self.recycle_bin {
                self.recycle_bin = next_trash;
                self.rebuild_slots();
                return true;
            }
        }
        false
    }

    fn update_hide_target(&mut self) {
        let mut cursor = POINT::default();
        let near_bottom = if unsafe { GetCursorPos(&mut cursor) }.is_ok() {
            let (_, monitor, _) = primary_monitor_geometry();
            cursor.y >= monitor.bottom - 4 && cursor.x >= monitor.left && cursor.x <= monitor.right
        } else {
            false
        };
        if self.pointer.is_some() || near_bottom {
            self.auto_hidden = false;
        } else {
            self.auto_hidden = self.dock_cfg.auto_hide;
        }
        let should_hide = self.hidden_by_fullscreen || self.auto_hidden;
        self.hide_spring.target = if should_hide { 1.0 } else { 0.0 };
    }

    fn handle_event(&mut self, ev: Event) -> Result<bool> {
        match ev {
            Event::Close => {
                if !self.app_cfg.personalization.enable_liquid_motion || self.closing {
                    return Ok(false);
                }
                self.closing = true;
                self.lifecycle_spring.target = 0.0;
                self.last_step = Instant::now();
                self.graphics.release_gpu_backdrop();
                return Ok(true);
            }
            Event::Paint => {}
            Event::DpiChanged(new_dpi) => {
                if new_dpi >= 96 {
                    self.dpi = new_dpi;
                }
            }
            Event::ReloadConfig => {
                self.system_light = xz_bridges::environment::windows_prefers_light_theme();
                self.app_cfg = load_config();
                self.dock_cfg = load_mac_dock_config();
                if self.dock_cfg.pinned_apps.is_empty() {
                    self.dock_cfg.pinned_apps = default_pinned_apps();
                }
                self.taskbar_guard
                    .set_hidden(self.dock_cfg.hide_windows_taskbar);
                self.wallpaper_palette = sample_current_wallpaper();
                self.rebuild_slots();
            }
            Event::Move(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                self.pointer = Some(local);
                self.auto_hidden = false;
                self.hide_spring.target = if self.hidden_by_fullscreen { 1.0 } else { 0.0 };
                if !self.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                        self.tracking = true;
                    }
                }
                self.hovered_slot = self.slot_at(local);

                // Drag-to-reorder pinned apps when dragged past neighbor midpoint
                if let Some(drag) = &mut self.drag_reorder {
                    if (local.0 - drag.origin_x).abs() > 14.0 {
                        drag.moved = true;
                    }
                    if drag.moved {
                        let cur_idx = drag.pin_index;
                        if let Some(target_slot) = self.hovered_slot {
                            if let Some(DockEntryKind::Pinned { pin_index, .. }) =
                                self.slots.get(target_slot).map(|s| &s.kind)
                            {
                                let dst = *pin_index;
                                if dst != cur_idx
                                    && cur_idx < self.dock_cfg.pinned_apps.len()
                                    && dst < self.dock_cfg.pinned_apps.len()
                                {
                                    let item = self.dock_cfg.pinned_apps.remove(cur_idx);
                                    self.dock_cfg.pinned_apps.insert(dst, item);
                                    drag.pin_index = dst;
                                    let _ = save_mac_dock_config(&self.dock_cfg);
                                    self.rebuild_slots();
                                }
                            }
                        }
                    }
                }
            }
            Event::Leave => {
                self.tracking = false;
                self.pointer = None;
                self.hovered_slot = None;
                self.drag_reorder = None;
                self.update_hide_target();
            }
            Event::LeftDown(pt) => {
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                if let Some(idx) = self.slot_at(local) {
                    if let DockEntryKind::Pinned { pin_index, .. } = &self.slots[idx].kind {
                        self.drag_reorder = Some(DragReorder {
                            pin_index: *pin_index,
                            origin_x: local.0,
                            moved: false,
                        });
                    }
                }
            }
            Event::LeftUp(pt) => {
                let was_reordering = self.drag_reorder.take().is_some_and(|d| d.moved);
                if was_reordering {
                    return Ok(true);
                }
                let sc = self.scale();
                let local = (pt.x as f32 / sc, pt.y as f32 / sc);
                if let Some(idx) = self.slot_at(local) {
                    let slot = self.slots[idx].clone();
                    match slot.kind {
                        DockEntryKind::Pinned { app, running, .. } => {
                            if let Some(run) = running {
                                activate_or_toggle_app(&run.hwnds, run.is_foreground);
                            } else if launch_dock_app(&app.path, &app.args).is_ok() {
                                self.bounce_until
                                    .insert(slot.key, Instant::now() + Duration::from_millis(720));
                            }
                        }
                        DockEntryKind::Running(run) => {
                            activate_or_toggle_app(&run.hwnds, run.is_foreground);
                        }
                        DockEntryKind::RecycleBin => {
                            open_recycle_bin();
                        }
                        DockEntryKind::Separator => {}
                    }
                }
            }
            Event::DropFiles(paths) => {
                let mut added = false;
                for path in paths {
                    let path_str = path.to_string_lossy().into_owned();
                    let key = normalize_exe_key(&path_str);
                    if self
                        .dock_cfg
                        .pinned_apps
                        .iter()
                        .any(|p| normalize_exe_key(&p.path) == key)
                    {
                        continue;
                    }
                    self.dock_cfg.pinned_apps.push(DockPinnedApp {
                        name: display_name_from_path(&path_str),
                        path: path_str,
                        args: String::new(),
                    });
                    added = true;
                }
                if added {
                    let _ = save_mac_dock_config(&self.dock_cfg);
                    self.rebuild_slots();
                }
            }
            Event::RightUp(screen_pt) => {
                if !self.show_context_menu_at(screen_pt)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn show_context_menu_at(&mut self, initial_screen_pt: POINT) -> Result<bool> {
        let mut screen_pt = initial_screen_pt;
        loop {
            let mut client_pt = screen_pt;
            let slot_idx = if unsafe { ScreenToClient(self.hwnd, &mut client_pt) }.as_bool() {
                let sc = self.scale();
                self.slot_at((client_pt.x as f32 / sc, client_pt.y as f32 / sc))
            } else {
                None
            };
            let clicked_slot = slot_idx.and_then(|i| self.slots.get(i).cloned());

            let mut items = Vec::new();
            if let Some(slot) = &clicked_slot {
                match &slot.kind {
                    DockEntryKind::Pinned { running, .. } => {
                        items.push(MenuItem::section(slot.label.clone()));
                        items.push(MenuItem::action(
                            101,
                            if running.is_some() {
                                "显示 / 最小化窗口"
                            } else {
                                "启动应用"
                            },
                            false,
                        ));
                        if running.is_some() {
                            items.push(MenuItem::action(104, "关闭应用窗口", false));
                        }
                        items.push(MenuItem::action(102, "从程序坞取消固定", false));
                        items.push(MenuItem::Separator);
                    }
                    DockEntryKind::Running(_) => {
                        items.push(MenuItem::section(slot.label.clone()));
                        items.push(MenuItem::action(101, "显示 / 最小化窗口", false));
                        items.push(MenuItem::action(103, "固定到程序坞", false));
                        items.push(MenuItem::action(104, "关闭应用窗口", false));
                        items.push(MenuItem::Separator);
                    }
                    DockEntryKind::RecycleBin => {
                        items.push(MenuItem::section("废纸篓"));
                        items.push(MenuItem::action(201, "打开回收站", false));
                        items.push(MenuItem::danger(202, "清倒废纸篓…"));
                        items.push(MenuItem::Separator);
                    }
                    DockEntryKind::Separator => {}
                }
            }

            items.push(MenuItem::section("Mac 程序坞设置"));
            items.push(MenuItem::action(
                301,
                "开启抛物线悬停放大",
                self.dock_cfg.magnification > 1.05,
            ));
            items.push(MenuItem::action(
                302,
                "自动隐藏程序坞（贴底唤出）",
                self.dock_cfg.auto_hide,
            ));
            items.push(MenuItem::action(
                303,
                "全屏应用时自动隐藏",
                self.dock_cfg.hide_in_fullscreen,
            ));
            items.push(MenuItem::action(
                304,
                "隐藏 Windows 原生任务栏（退出自动恢复）",
                self.dock_cfg.hide_windows_taskbar,
            ));
            items.push(MenuItem::action(
                305,
                format!("图标尺寸 · {:.0}dp（点击切换）", self.dock_cfg.icon_size),
                false,
            ));
            items.push(MenuItem::Separator);
            items.push(MenuItem::danger(399, "关闭 Mac 程序坞"));

            let light = self.is_light_theme();
            let pure_black =
                self.app_cfg.personalization.island_core_family() == CoreThemeFamily::PureBlack;
            let outcome = show_liuli_context_menu(
                self.hwnd,
                screen_pt,
                &items,
                light,
                pure_black,
                &self.app_cfg,
                &self.wallpaper_palette,
            )?;
            DOCK_EVENTS.with_borrow_mut(Vec::clear);

            let cmd = match outcome {
                MenuOutcome::ReopenAt(pt) => {
                    screen_pt = pt;
                    continue;
                }
                MenuOutcome::Dismissed => return Ok(true),
                MenuOutcome::Selected(c) => c,
            };

            match cmd {
                101 => {
                    if let Some(slot) = &clicked_slot {
                        match &slot.kind {
                            DockEntryKind::Pinned { app, running, .. } => {
                                if let Some(run) = running {
                                    activate_or_toggle_app(&run.hwnds, run.is_foreground);
                                } else {
                                    let _ = launch_dock_app(&app.path, &app.args);
                                }
                            }
                            DockEntryKind::Running(run) => {
                                activate_or_toggle_app(&run.hwnds, run.is_foreground);
                            }
                            _ => {}
                        }
                    }
                }
                102 => {
                    if let Some(DockEntryKind::Pinned { pin_index, .. }) =
                        clicked_slot.as_ref().map(|s| &s.kind)
                    {
                        if *pin_index < self.dock_cfg.pinned_apps.len() {
                            self.dock_cfg.pinned_apps.remove(*pin_index);
                            let _ = save_mac_dock_config(&self.dock_cfg);
                            self.rebuild_slots();
                        }
                    }
                }
                103 => {
                    if let Some(DockEntryKind::Running(run)) =
                        clicked_slot.as_ref().map(|s| &s.kind)
                    {
                        self.dock_cfg.pinned_apps.push(DockPinnedApp {
                            name: run.display_name.clone(),
                            path: run.exe_path.to_string_lossy().into_owned(),
                            args: String::new(),
                        });
                        let _ = save_mac_dock_config(&self.dock_cfg);
                        self.rebuild_slots();
                    }
                }
                104 => {
                    if let Some(slot) = &clicked_slot {
                        match &slot.kind {
                            DockEntryKind::Pinned {
                                running: Some(run), ..
                            }
                            | DockEntryKind::Running(run) => close_app_windows(&run.hwnds),
                            _ => {}
                        }
                    }
                }
                201 => open_recycle_bin(),
                202 => {
                    empty_recycle_bin(self.hwnd.0 as isize);
                    self.recycle_bin = query_recycle_bin();
                    self.rebuild_slots();
                }
                301 => {
                    self.dock_cfg.magnification = if self.dock_cfg.magnification > 1.05 {
                        1.0
                    } else {
                        1.56
                    };
                    let _ = save_mac_dock_config(&self.dock_cfg);
                }
                302 => {
                    self.dock_cfg.auto_hide = !self.dock_cfg.auto_hide;
                    let _ = save_mac_dock_config(&self.dock_cfg);
                    self.update_hide_target();
                }
                303 => {
                    self.dock_cfg.hide_in_fullscreen = !self.dock_cfg.hide_in_fullscreen;
                    let _ = save_mac_dock_config(&self.dock_cfg);
                }
                304 => {
                    self.dock_cfg.hide_windows_taskbar = !self.dock_cfg.hide_windows_taskbar;
                    self.taskbar_guard
                        .set_hidden(self.dock_cfg.hide_windows_taskbar);
                    let _ = save_mac_dock_config(&self.dock_cfg);
                }
                305 => {
                    self.dock_cfg.icon_size = if self.dock_cfg.icon_size < 45.0 {
                        48.0
                    } else if self.dock_cfg.icon_size < 54.0 {
                        56.0
                    } else {
                        42.0
                    };
                    let _ = save_mac_dock_config(&self.dock_cfg);
                }
                399 => return Ok(false),
                _ => {}
            }
            return Ok(true);
        }
    }

    fn is_light_theme(&self) -> bool {
        match self.app_cfg.personalization.theme_mode {
            ThemeMode::Light => true,
            ThemeMode::Dark => false,
            _ => self.system_light,
        }
    }

    fn draw(&mut self) -> Result<()> {
        self.sync_dpi_from_hwnd();
        let (host_w, host_h, shelf_rect) = self.compute_layout();
        self.sync_window_placement()?;
        let sc = self.scale();

        let phys_w = (host_w * sc).ceil() as u32;
        let phys_h = (host_h * sc).ceil() as u32;
        let widget_rect = self.actual_physical_rect();
        if self.app_cfg.personalization.island_core_family() != CoreThemeFamily::PureBlack {
            self.graphics.prepare_gpu_wallpaper(widget_rect);
        }
        let _gpu_frame = self.graphics.lock_gpu_frame();
        self.graphics
            .resize_at_least(phys_w.max(64), phys_h.max(64), self.dpi)?;

        let gp = &self.app_cfg.personalization;
        let light = self.is_light_theme();
        let family = gp.island_core_family();
        let is_pure_black = family == CoreThemeFamily::PureBlack;
        let is_liquid = family == CoreThemeFamily::LiquidGlass;
        let liuli = resolve_liuli_surface(
            light,
            is_pure_black,
            gp.liuli_glass_opacity.clamp(0.32, 0.82),
            gp.liuli_rim_glow,
            gp.liuli_dynamic_color,
            &self.wallpaper_palette,
        );

        let now_draw = Instant::now();
        let gpu_dt = now_draw
            .saturating_duration_since(self.last_gpu_draw)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_gpu_draw = now_draw;

        let want_live = self.can_capture && !is_pure_black && self.hide_spring.value < 0.85;
        if !want_live {
            self.graphics.release_gpu_backdrop();
        }

        let shelf_radius = ((shelf_rect.bottom - shelf_rect.top) * 0.34).clamp(18.0, 24.0);
        let gpu_drawn = if !is_pure_black {
            let eff_engine = gp.effective_liquid_glass_engine();
            let optics = crate::liquid_shader::resolve_liquid_optics(
                eff_engine,
                gp.liuli_blur_strength,
                gp.glass_refraction,
            );
            let blur_sigma = optics.blur_sigma;
            let (tint_r, tint_g, tint_b, tint_a) = if is_liquid && light {
                if self.smoothed_luma < 0.44 {
                    (
                        0.055_f32,
                        0.075_f32,
                        0.114_f32,
                        crate::liquid_shader::liquid_glass_tint_alpha(
                            gp.liquid_glass_opacity,
                            false,
                        ),
                    )
                } else {
                    (
                        liuli.acrylic_tint.r,
                        liuli.acrylic_tint.g,
                        liuli.acrylic_tint.b,
                        crate::liquid_shader::liquid_glass_tint_alpha(
                            gp.liquid_glass_opacity,
                            true,
                        ),
                    )
                }
            } else if is_liquid {
                (
                    liuli.acrylic_tint.r,
                    liuli.acrylic_tint.g,
                    liuli.acrylic_tint.b,
                    crate::liquid_shader::liquid_glass_tint_alpha(gp.liquid_glass_opacity, false),
                )
            } else {
                (
                    liuli.acrylic_tint.r,
                    liuli.acrylic_tint.g,
                    liuli.acrylic_tint.b,
                    (liuli.acrylic_tint.a * 0.48).clamp(0.16, 0.38),
                )
            };
            let params = LiquidGlassParams {
                bounds_px: [
                    shelf_rect.left * sc,
                    shelf_rect.top * sc,
                    shelf_rect.right * sc,
                    shelf_rect.bottom * sc,
                ],
                widget_screen_pos_px: [widget_rect[0], widget_rect[1]],
                dpi_scale: sc,
                corner_radius_px: shelf_radius * sc,
                ear_radius_px: 0.0,
                shape_mode: 0,
                top_offset_px: 0.0,
                blur_strength: blur_sigma,
                saturation: gp.liuli_saturation.clamp(1.18, 2.05),
                ior: optics.ior,
                dispersion: optics.dispersion,
                bezel_width_dp: optics.bezel_width_dp,
                tint_rgba: [tint_r, tint_g, tint_b, tint_a],
                rim_top_rgba: [
                    liuli.rim_top.r,
                    liuli.rim_top.g,
                    liuli.rim_top.b,
                    (liuli.rim_top.a * 0.72).clamp(0.10, 0.52),
                ],
                rim_bottom_rgba: [
                    liuli.rim_bottom.r,
                    liuli.rim_bottom.g,
                    liuli.rim_bottom.b,
                    (liuli.rim_bottom.a * 0.62).clamp(0.06, 0.36),
                ],
                shadow_alpha: if light { 0.16 } else { 0.28 },
                adaptive_light: 0.54,
                pointer_px: self
                    .pointer
                    .map(|(px, py)| [px * sc, py * sc])
                    .unwrap_or([0.0, 0.0]),
                glint_strength: if self.pointer.is_some() && gp.glass_specular_glint {
                    0.22
                } else {
                    0.0
                },
                live_blend: 1.0,
                engine: eff_engine,
                ..LiquidGlassParams::default()
            };
            if let Some(fb) =
                self.graphics
                    .render_gpu_liquid_glass(widget_rect, want_live, gpu_dt, params)
            {
                self.last_live_poll = now_draw;
                self.gpu_crossfading = fb.live_blend > 0.01 && fb.live_blend < 0.99;
                self.smoothed_luma += (fb.luminance - self.smoothed_luma) * 0.28;
                if fb.luminance > 0.58 {
                    self.adaptive_luma_light = true;
                } else if fb.luminance < 0.42 {
                    self.adaptive_luma_light = false;
                }
                true
            } else {
                self.gpu_crossfading = false;
                false
            }
        } else {
            self.gpu_crossfading = false;
            false
        };

        if gpu_drawn {
            self.graphics.begin_over_gpu();
        } else {
            self.graphics.begin();
            let fill = if is_pure_black {
                color(0x000000, 0.88)
            } else if light {
                color(0xF8FAFC, 0.72)
            } else {
                color(0x111827, 0.72)
            };
            self.graphics.rounded(shelf_rect, shelf_radius, fill);
            self.graphics.border_width(
                shelf_rect,
                shelf_radius,
                1.0,
                D2D1_COLOR_F {
                    a: if light { 0.24 } else { 0.18 },
                    ..liuli.rim_top
                },
            );
        }

        let effective_light = if is_liquid {
            self.adaptive_luma_light
        } else {
            light
        };
        let ink = if effective_light {
            color(0x0F172A, 0.96)
        } else {
            color(0xF8FAFC, 0.96)
        };
        let dot_idle = D2D1_COLOR_F { a: 0.72, ..ink };
        let dot_active = liuli.brand;

        for (idx, slot) in self.slots.iter().enumerate() {
            match &slot.kind {
                DockEntryKind::Separator => {
                    let sx = slot.center_x;
                    self.graphics.line(
                        (sx, shelf_rect.top + 12.0),
                        (sx, shelf_rect.bottom - 12.0),
                        1.0,
                        D2D1_COLOR_F {
                            a: if effective_light { 0.22 } else { 0.20 },
                            ..ink
                        },
                    );
                }
                DockEntryKind::RecycleBin => {
                    self.draw_recycle_bin_icon(slot.rect, effective_light, ink, liuli.brand);
                }
                DockEntryKind::Pinned { .. } | DockEntryKind::Running(_) => {
                    let icon_radius = (slot.size * 0.22).clamp(8.0, 16.0);
                    if !self
                        .graphics
                        .draw_cached_icon(&slot.key, slot.rect, icon_radius)
                    {
                        self.graphics.rounded(
                            slot.rect,
                            icon_radius,
                            D2D1_COLOR_F {
                                a: if effective_light { 0.14 } else { 0.18 },
                                ..ink
                            },
                        );
                        let initial: String = slot.label.chars().take(2).collect();
                        self.graphics.text_crisp(
                            &initial,
                            slot.rect,
                            Font::Ui,
                            ink,
                            true,
                            effective_light,
                        );
                    }

                    // Running app indicator dot centered cleanly beneath icon on shelf bottom
                    let run_opt = match &slot.kind {
                        DockEntryKind::Pinned { running, .. } => running.as_ref(),
                        DockEntryKind::Running(r) => Some(r),
                        _ => None,
                    };
                    if let Some(run) = run_opt {
                        let dot_r = if run.is_foreground { 2.5 } else { 2.0 };
                        let dot_y = shelf_rect.bottom - 5.5;
                        self.graphics.rounded(
                            Rect::xywh(
                                slot.center_x - dot_r,
                                dot_y - dot_r,
                                dot_r * 2.0,
                                dot_r * 2.0,
                            ),
                            dot_r,
                            if run.is_foreground {
                                dot_active
                            } else {
                                dot_idle
                            },
                        );
                    }
                    let _ = idx;
                }
            }
        }

        // Hover Tooltip Pill directly centered above hovered icon (Emil Kowalski: instant switch)
        if let Some(hov_idx) = self.hovered_slot {
            if let Some(slot) = self.slots.get(hov_idx) {
                if !slot.label.is_empty() {
                    let text_w: f32 = slot
                        .label
                        .chars()
                        .map(|c| if c.is_ascii() { 7.6 } else { 13.5 })
                        .sum();
                    let pill_w = (text_w + 24.0).clamp(62.0, 260.0);
                    let pill_h = 24.0;
                    let pill_x =
                        (slot.center_x - pill_w * 0.5).clamp(4.0, (host_w - pill_w - 4.0).max(4.0));
                    let pill_y = (slot.rect.top - pill_h - 8.0).max(2.0);
                    let pill_r = Rect::xywh(pill_x, pill_y, pill_w, pill_h);
                    let tip_bg = if effective_light {
                        color(0xF8FAFC, 0.92)
                    } else {
                        color(0x0F172A, 0.88)
                    };
                    let tip_border = D2D1_COLOR_F {
                        a: if effective_light { 0.16 } else { 0.22 },
                        ..ink
                    };
                    self.graphics.rounded(pill_r, 12.0, tip_bg);
                    self.graphics.border_width(pill_r, 12.0, 1.0, tip_border);
                    self.graphics.text_crisp(
                        &slot.label,
                        pill_r,
                        Font::Small,
                        ink,
                        true,
                        effective_light,
                    );
                }
            }
        }

        let life = self.lifecycle_spring.value.clamp(0.0, 1.04);
        let vis_alpha = life.clamp(0.0, 1.0);
        let vis_scale = 0.90 + 0.10 * life;
        let vis_slide_y = (1.0 - vis_alpha) * 22.0 * self.scale();
        self.graphics.set_visual_presence_offset(
            vis_alpha,
            vis_scale,
            vis_slide_y,
            (phys_w as f32 * 0.5, phys_h as f32),
        );
        self.graphics.present()
    }

    fn draw_recycle_bin_icon(&self, r: Rect, light: bool, ink: D2D1_COLOR_F, accent: D2D1_COLOR_F) {
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        let full = self.recycle_bin.item_count > 0;
        let bg = if light {
            color(0xE2E8F0, 0.76)
        } else {
            color(0x1E293B, 0.72)
        };
        let rad = (w * 0.22).clamp(8.0, 16.0);
        self.graphics.rounded(r, rad, bg);
        self.graphics.border_width(
            r,
            rad,
            1.0,
            D2D1_COLOR_F {
                a: if light { 0.22 } else { 0.20 },
                ..ink
            },
        );

        // Minimalist macOS-inspired translucent trash basket vector
        let bx = r.left + w * 0.27;
        let bw = w * 0.46;
        let by = r.top + h * 0.30;
        let bh = h * 0.46;
        // Lid bar
        self.graphics.rounded(
            Rect::xywh(bx - 2.0, by - 4.5, bw + 4.0, 2.5),
            1.2,
            D2D1_COLOR_F { a: 0.78, ..ink },
        );
        // Basket body
        self.graphics.border_width(
            Rect::xywh(bx, by, bw, bh),
            4.0,
            1.4,
            D2D1_COLOR_F { a: 0.78, ..ink },
        );
        if full {
            // Subtle paper fill tint indicating non-empty trash
            self.graphics.rounded(
                Rect::xywh(bx + 3.0, by + bh * 0.36, bw - 6.0, bh * 0.54),
                2.5,
                D2D1_COLOR_F { a: 0.55, ..accent },
            );
        } else {
            // Clean vertical ribs for empty bin
            for i in [0.33f32, 0.67] {
                let rx = bx + bw * i;
                self.graphics.line(
                    (rx, by + 4.0),
                    (rx, by + bh - 4.0),
                    1.1,
                    D2D1_COLOR_F { a: 0.38, ..ink },
                );
            }
        }
    }
}

fn run_native(
    shared_gpu: Option<crate::widget_host::SharedGpuSlot>,
    on_hwnd: Option<Box<dyn FnOnce(HWND) + Send>>,
) -> Result<()> {
    let _thread = ThreadContext::enter()?;
    let hinstance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(dock_wndproc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: CLASS,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassExW(&wc);
    }

    let app_cfg = load_config();
    let mut dock_cfg = load_mac_dock_config();
    if dock_cfg.pinned_apps.is_empty() {
        dock_cfg.pinned_apps = default_pinned_apps();
        let _ = save_mac_dock_config(&dock_cfg);
    }

    let (work, _mon, dpi) = primary_monitor_geometry();
    let sc = dpi as f32 / 96.0;
    let init_w = (420.0 * sc).ceil() as i32;
    let init_h = (128.0 * sc).ceil() as i32;
    let init_x = work.left + ((work.right - work.left) - init_w) / 2;
    let init_y = work.bottom - init_h - (dock_cfg.bottom_margin_dp * sc).round() as i32;

    let title_w = wide(&mac_dock_window_title());
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            CLASS,
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_VISIBLE,
            init_x,
            init_y,
            init_w,
            init_h,
            None,
            None,
            hinstance,
            None,
        )?
    };
    struct DockWindowGuard(HWND);
    impl Drop for DockWindowGuard {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
    // Declared BEFORE `state` / `graphics` so Rust drops `Graphics` (IDCompositionTarget) first,
    // and only then destroys the HWND.
    let _window_guard = DockWindowGuard(hwnd);
    if let Some(cb) = on_hwnd {
        cb(hwnd);
    }
    let can_capture = exclude_from_capture(hwnd);
    unsafe {
        DragAcceptFiles(hwnd, true);
    }

    let running_apps = enumerate_running_apps();
    let recycle_bin = query_recycle_bin();
    let slot_scales = HashMap::new();
    let slots = MacDockState::make_slots(&dock_cfg, &running_apps, &recycle_bin, &slot_scales);
    let capacity_width = |count: usize, scale: f32| {
        let width = (count.max(4) as f32 * 72.0 + 180.0).clamp(480.0, 1440.0);
        (width * scale).ceil() as u32
    };
    let cap_w = capacity_width(slots.len(), sc);
    let cap_h = ((220.0 * sc).ceil() as u32).clamp(180, 480);
    let mut active_shared_core = shared_gpu
        .as_ref()
        .map(crate::widget_host::SharedGpuSlot::current);
    let create_dock_graphics =
        |gpu: Option<&std::sync::Arc<SharedGpuCore>>, cfg: &AppConfig, w: u32, h: u32, d: u32| {
            if let Some(core) = gpu {
                Graphics::new_shared(
                    core,
                    hwnd,
                    w,
                    h,
                    d,
                    1.0,
                    false,
                    cfg.personalization.font_preset,
                    &cfg.personalization.custom_font_family,
                )
            } else {
                Graphics::new(
                    hwnd,
                    w,
                    h,
                    d,
                    cfg.performance.gpu_preference,
                    1.0,
                    false,
                    cfg.personalization.font_preset,
                    &cfg.personalization.custom_font_family,
                )
            }
        };
    let graphics = create_dock_graphics(active_shared_core.as_ref(), &app_cfg, cap_w, cap_h, dpi)?;

    let (icon_req_tx, icon_req_rx) = mpsc::channel::<(String, PathBuf, bool)>();
    let (icon_res_tx, icon_res_rx) = mpsc::channel::<(String, Option<IconPixels>)>();
    let _ = std::thread::Builder::new()
        .name("xz-dock-icons".into())
        .spawn(move || {
            while let Ok((key, path, is_dir)) = icon_req_rx.recv() {
                let pixels = extract_shell_icon(&path, is_dir);
                if icon_res_tx.send((key, pixels)).is_err() {
                    break;
                }
            }
        });

    let (trash_req_tx, trash_req_rx) = mpsc::channel::<()>();
    let (trash_res_tx, trash_res_rx) = mpsc::channel::<RecycleBinInfo>();
    let _ = std::thread::Builder::new()
        .name("xz-dock-trash".into())
        .spawn(move || {
            while trash_req_rx.recv().is_ok() {
                // 合并积压请求，仅执行一次 Shell 回收站查询
                while trash_req_rx.try_recv().is_ok() {}
                let info = query_recycle_bin();
                if trash_res_tx.send(info).is_err() {
                    break;
                }
            }
        });

    let mut taskbar_guard = TaskbarVisibilityGuard::new();
    taskbar_guard.set_hidden(dock_cfg.hide_windows_taskbar);

    let wallpaper_palette = sample_current_wallpaper();
    let mut state = MacDockState {
        hwnd,
        graphics,
        can_capture,
        dpi,
        app_cfg,
        dock_cfg,
        wallpaper_palette,
        system_light: xz_bridges::environment::windows_prefers_light_theme(),
        running_apps,
        recycle_bin,
        slots,
        slot_scales,
        bounce_until: HashMap::new(),
        icon_req_tx,
        icon_res_rx,
        icon_inflight: HashSet::new(),
        failed_icons: HashSet::new(),
        trash_req_tx,
        trash_res_rx,
        trash_inflight: false,
        pointer: None,
        hovered_slot: None,
        tracking: false,
        drag_reorder: None,
        hide_spring: SpringChannel::new(0.0),
        lifecycle_spring: SpringChannel {
            value: 0.0,
            velocity: 0.0,
            target: 1.0,
        },
        closing: false,
        hidden_by_fullscreen: false,
        auto_hidden: false,
        host_size_dp: (420.0, 128.0),
        win_pos: POINT {
            x: init_x,
            y: init_y,
        },
        win_phys: (init_w, init_h),
        taskbar_guard,
        last_step: Instant::now(),
        last_gpu_draw: Instant::now(),
        last_live_poll: Instant::now(),
        last_system_poll: Instant::now(),
        active_backdrop_until: None,
        smoothed_luma: 0.30,
        adaptive_luma_light: false,
        gpu_crossfading: false,
    };
    state.enqueue_missing_icons();

    let timer = Timer::new();
    let mut timer_resolution = TimerResolution::default();
    let mut last_frame = Instant::now();
    let mut cached_hz = monitor_refresh_hz(state.win_pos);
    let mut last_hz_check = last_frame;
    let mut last_hz_pos = state.win_pos;
    let mut dirty = true;
    let mut recovery_attempts = 0;
    let mut idle_since = last_frame;
    let mut idle_trimmed = false;

    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let events: Vec<Event> = DOCK_EVENTS.with_borrow_mut(std::mem::take);
        for ev in events {
            if !state.handle_event(ev)? {
                return Ok(());
            }
            dirty = true;
        }

        if state.drain_icons() {
            dirty = true;
        }
        if state.drain_trash() {
            dirty = true;
        }

        let now = Instant::now();
        if state.last_system_poll.elapsed() >= Duration::from_millis(650) {
            if state.poll_system() {
                dirty = true;
            }
        } else if state.dock_cfg.auto_hide {
            state.update_hide_target();
        }

        let live_backdrop_eligible = state.can_capture
            && state.app_cfg.personalization.island_core_family() != CoreThemeFamily::PureBlack
            && state.hide_spring.value < 0.85;
        let backdrop_active =
            live_backdrop_eligible && state.active_backdrop_until.is_some_and(|u| now < u);
        if state.win_pos != last_hz_pos
            || now.saturating_duration_since(last_hz_check) >= Duration::from_secs(2)
        {
            cached_hz = monitor_refresh_hz(state.win_pos);
            last_hz_check = now;
            last_hz_pos = state.win_pos;
        }
        let backdrop_max_fps = state.app_cfg.performance.backdrop_max_fps;
        state.graphics.set_passive_backdrop_fps(backdrop_max_fps);
        let motion_active = state.is_animating() || state.gpu_crossfading;
        let frame_interval = if motion_active {
            widget_frame_interval_hz(cached_hz)
        } else if backdrop_active {
            backdrop_frame_interval_hz(cached_hz, backdrop_max_fps)
        } else {
            Duration::ZERO
        };

        let poll_due =
            backdrop_active || state.last_live_poll.elapsed() >= Duration::from_millis(65);
        if !live_backdrop_eligible {
            // 自动隐藏/全屏隐藏/纯黑主题下主动释放 WGC 背景采集，避免后台持续占用 GPU
            state.graphics.release_gpu_backdrop();
            state.active_backdrop_until = None;
        } else if !dirty && poll_due && now - last_frame >= frame_interval {
            state.last_live_poll = now;
            let rect = state.actual_physical_rect();
            if state.graphics.poll_gpu_backdrop(rect) {
                dirty = true;
                state.active_backdrop_until = Some(now + Duration::from_millis(450));
            }
        }

        if now - last_frame >= frame_interval {
            if state.is_animating() {
                state.step_motion(now);
                dirty = true;
            } else {
                state.last_step = now;
            }
            if dirty || state.gpu_crossfading {
                if let Err(err) = state.draw() {
                    if !is_device_lost_error(&err) {
                        return Err(err);
                    }
                    timer_resolution.set_active(false);
                    let rw = capacity_width(state.slots.len(), state.scale());
                    let rh = ((220.0 * state.scale()).ceil() as u32).clamp(180, 480);
                    // Detach the old composition target before binding the same HWND.
                    state.graphics.detach_composition_target();
                    let mut failure = err;
                    let rebuilt = loop {
                        if recovery_attempts >= 3 {
                            return Err(failure);
                        }
                        recovery_attempts += 1;
                        std::thread::sleep(Duration::from_millis(150));
                        if let (Some(slot), Some(failed_core)) =
                            (&shared_gpu, active_shared_core.as_ref())
                        {
                            match slot.recreate_if_same(
                                failed_core,
                                state.app_cfg.performance.gpu_preference,
                            ) {
                                Ok(new_core) => active_shared_core = Some(new_core),
                                Err(e) => {
                                    failure = e;
                                    continue;
                                }
                            }
                        }
                        match create_dock_graphics(
                            active_shared_core.as_ref(),
                            &state.app_cfg,
                            rw,
                            rh,
                            state.dpi,
                        ) {
                            Ok(graphics) => break graphics,
                            Err(e) => failure = e,
                        }
                    };
                    state.graphics = rebuilt;
                    state.enqueue_missing_icons();
                    dirty = true;
                    continue;
                }
                recovery_attempts = 0;
                dirty = false;
                last_frame = now;
                idle_since = now;
                idle_trimmed = false;
            }
            if state.closing && state.lifecycle_spring.value <= 0.04 {
                return Ok(());
            }
        }

        let motion_now = state.is_animating() || state.gpu_crossfading;
        if !motion_now && !idle_trimmed && idle_since.elapsed() >= Duration::from_secs(4) {
            state.graphics.trim_idle_light();
            idle_trimmed = true;
        }
        let backdrop_now = live_backdrop_eligible
            && state
                .active_backdrop_until
                .is_some_and(|u| Instant::now() < u);
        let high_rate = motion_now || backdrop_now;
        let wait = if motion_now {
            widget_frame_interval_hz(cached_hz).saturating_sub(last_frame.elapsed())
        } else if backdrop_now {
            backdrop_frame_interval_hz(cached_hz, backdrop_max_fps)
                .saturating_sub(last_frame.elapsed())
        } else if state.dock_cfg.auto_hide && state.auto_hidden {
            Duration::from_millis(60)
        } else if live_backdrop_eligible {
            Duration::from_millis(180)
        } else {
            Duration::from_millis(650)
        };
        timer_resolution.set_active(!timer.is_high_res() && high_rate);
        timer.wait(wait, high_rate)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parabolic_magnification_peaks_at_center_and_decays_to_unity() {
        let peak = dock_magnification_factor(0.0, 1.56);
        let neighbor = dock_magnification_factor(1.0, 1.56);
        let far = dock_magnification_factor(3.0, 1.56);
        assert!((peak - 1.56).abs() < 1e-4);
        assert!(neighbor > 1.15 && neighbor < peak);
        assert_eq!(far, 1.0);
        assert_eq!(dock_magnification_factor(0.0, 1.0), 1.0);
    }
}
