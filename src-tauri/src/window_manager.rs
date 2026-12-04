use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL},
    UI::{
        Shell::{
            DefSubclassProc, SHQueryUserNotificationState, SetWindowSubclass, QUNS_BUSY,
            QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
        },
        WindowsAndMessaging::*,
    },
};

use crate::{
    contract::{
        IslandDisplayMode, IslandHitRect, MonitorStrategy, WidgetInstanceState, WidgetLayerMode,
    },
    state::AppState,
};

const ISLAND: &str = "island-main";
const HIT_INTERVAL: Duration = Duration::from_millis(45);
const FULLSCREEN_INTERVAL: Duration = Duration::from_millis(500);
const HIDE_DELAY: Duration = Duration::from_millis(280);
const COLLAPSED_WIDGET_HEIGHT: f64 = 64.0;

fn hwnd(window: &WebviewWindow) -> tauri::Result<HWND> {
    window.hwnd().map(|handle| HWND(handle.0))
}

fn set_extended_styles(handle: HWND, add: WINDOW_EX_STYLE, remove: WINDOW_EX_STYLE) {
    unsafe {
        let before = GetWindowLongW(handle, GWL_EXSTYLE) as u32;
        let after = (before | add.0) & !remove.0;
        if before != after {
            #[cfg(not(target_pointer_width = "32"))]
            SetWindowLongPtrW(handle, GWL_EXSTYLE, after as isize);
            #[cfg(target_pointer_width = "32")]
            SetWindowLongW(handle, GWL_EXSTYLE, after as i32);
        }
    }
}

pub(crate) fn configure_island_window(window: &WebviewWindow) -> tauri::Result<()> {
    let handle = hwnd(window)?;
    set_extended_styles(handle, WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_EX_APPWINDOW);
    unsafe { SetWindowSubclass(handle, Some(passive_window_proc), 0, 0) }
        .ok()
        .map_err(std::io::Error::other)?;
    set_click_through(handle, true);
    Ok(())
}

fn set_click_through(handle: HWND, ignore: bool) {
    // Match the layered styles Tao uses for cross-process click-through without changing visibility.
    let mask = WS_EX_TRANSPARENT | WS_EX_LAYERED;
    let passive = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    if ignore {
        set_extended_styles(handle, passive | mask, WS_EX_APPWINDOW);
    } else {
        set_extended_styles(handle, passive, WS_EX_APPWINDOW | mask);
    }
}

unsafe extern "system" fn passive_window_proc(
    handle: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    desktop_widget: usize,
) -> LRESULT {
    if unsafe { GetWindowLongW(handle, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 != 0 {
        if message == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        if desktop_widget != 0
            && message == WM_SYSCOMMAND
            && wparam.0 as u32 & 0xfff0 == SC_MINIMIZE
        {
            return LRESULT(0);
        }
    }

    unsafe { DefSubclassProc(handle, message, wparam, lparam) }
}

pub(crate) fn sync_island_window_geometry(app: &AppHandle, state: &AppState) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(ISLAND) else {
        return Ok(());
    };
    let (strategy, mode) = {
        let state = state.lock();
        (
            state.snapshot.settings.monitor_strategy,
            state.snapshot.settings.display_mode,
        )
    };
    let active_monitor = if strategy == MonitorStrategy::Active {
        cursor_position().and_then(|point| {
            window
                .monitor_from_point(f64::from(point.x), f64::from(point.y))
                .ok()
                .flatten()
        })
    } else {
        None
    };
    let monitor = match active_monitor {
        Some(monitor) => Some(monitor),
        None => window.primary_monitor()?,
    };
    let Some(monitor) = monitor else {
        return Ok(());
    };

    let handle = hwnd(&window)?;
    let Some(bounds) = window_rect(handle) else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let width = f64::from(bounds.right - bounds.left) * scale / window.scale_factor()?;
    let origin = monitor.position();
    let x = (f64::from(origin.x) + (f64::from(monitor.size().width) - width) / 2.0).round() as i32;
    let top_inset = match mode {
        IslandDisplayMode::FloatingPill => 4.0,
        IslandDisplayMode::DockedNotch => 0.0,
    };
    let y = origin.y + (top_inset * scale).round() as i32;

    if (bounds.left, bounds.top) != (x, y) {
        unsafe {
            SetWindowPos(
                handle,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
        .map_err(std::io::Error::other)?;
    }
    Ok(())
}

pub(crate) fn start(app: AppHandle, state: AppState) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(ISLAND) else {
        return Ok(());
    };
    configure_island_window(&window)?;
    sync_island_window_geometry(&app, &state)?;
    let handle = hwnd(&window)?;
    if fullscreen_active(unsafe { GetForegroundWindow() }) {
        state.update(&app, |inner| inner.snapshot.fullscreen_active = true);
    } else {
        let _ = unsafe { ShowWindow(handle, SW_SHOWNOACTIVATE) };
    }

    thread::spawn(move || {
        let mut next_fullscreen_check = Instant::now();
        let mut hide_after = None;
        loop {
            let now = Instant::now();
            let fullscreen = if now >= next_fullscreen_check {
                next_fullscreen_check = now + FULLSCREEN_INTERVAL;
                Some(fullscreen_active(unsafe { GetForegroundWindow() }))
            } else {
                None
            };
            let (done, ready) = mpsc::sync_channel(1);
            let ui_app = app.clone();
            let ui_state = state.clone();
            let scheduled = app.run_on_main_thread(move || {
                if let Some(window) = ui_app.get_webview_window(ISLAND) {
                    if let Ok(handle) = hwnd(&window) {
                        hide_after =
                            poll_island(&ui_app, &ui_state, handle, fullscreen, hide_after);
                    }
                    let _ = done.send(hide_after);
                }
            });
            if scheduled.is_err() {
                break;
            }
            let Ok(updated) = ready.recv() else {
                break;
            };
            hide_after = updated;
            thread::sleep(HIT_INTERVAL);
        }
    });

    Ok(())
}

fn poll_island(
    app: &AppHandle,
    state: &AppState,
    handle: HWND,
    fullscreen: Option<bool>,
    mut hide_after: Option<Instant>,
) -> Option<Instant> {
    if let Some(fullscreen) = fullscreen {
        let _ = sync_island_window_geometry(app, state);
        restore_desktop_widgets(app, state);

        if state.lock().snapshot.fullscreen_active != fullscreen {
            if fullscreen {
                set_click_through(handle, true);
                hide_after = Some(Instant::now() + HIDE_DELAY);
            } else {
                hide_after = None;
                let _ = unsafe { ShowWindow(handle, SW_SHOWNOACTIVATE) };
            }
            state.update(app, |inner| inner.snapshot.fullscreen_active = fullscreen);
        }
    }
    if hide_after.is_some_and(|deadline| Instant::now() >= deadline) {
        let _ = unsafe { ShowWindow(handle, SW_HIDE) };
        hide_after = None;
    }

    let (fullscreen, rect) = {
        let state = state.lock();
        (state.snapshot.fullscreen_active, state.hit_rect.clone())
    };
    let ignore = fullscreen
        || !rect.is_some_and(|rect| {
            cursor_position()
                .zip(window_rect(handle))
                .is_some_and(|(point, bounds)| inside_hit_rect(&rect, point, bounds))
        });
    set_click_through(handle, ignore);
    hide_after
}

fn inside_hit_rect(rect: &IslandHitRect, point: POINT, bounds: RECT) -> bool {
    let x = (f64::from(point.x) - f64::from(bounds.left)) / rect.dpr - rect.x;
    let y = (f64::from(point.y) - f64::from(bounds.top)) / rect.dpr - rect.y;
    x >= 0.0 && y >= 0.0 && x < rect.width && y < rect.height
}

fn cursor_position() -> Option<POINT> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(point)
}

fn window_rect(handle: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(handle, &mut rect) }.ok()?;
    Some(rect)
}

fn shell_window(handle: HWND) -> bool {
    let mut name = [0; 64];
    let len = unsafe { GetClassNameW(handle, &mut name) } as usize;
    matches!(
        String::from_utf16_lossy(&name[..len]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) || handle == unsafe { GetDesktopWindow() }
}

fn fullscreen_active(foreground: HWND) -> bool {
    let shell_state = unsafe { SHQueryUserNotificationState() };
    if matches!(shell_state, Ok(QUNS_PRESENTATION_MODE)) {
        return true;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(foreground, Some(&mut pid)) };
    if pid == 0 || pid == std::process::id() || shell_window(foreground) {
        return false;
    }
    if matches!(shell_state, Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN)) {
        return true;
    }

    let Some(bounds) = window_rect(foreground) else {
        return false;
    };
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor_handle = unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONULL) };
    if !unsafe { GetMonitorInfoW(monitor_handle, &mut monitor) }.as_bool() {
        return false;
    }

    let screen = monitor.rcMonitor;
    // Maximized decorated windows can extend beyond the monitor by their invisible borders.
    let decorated =
        unsafe { GetWindowLongW(foreground, GWL_STYLE) } as u32 & WS_CAPTION.0 == WS_CAPTION.0;
    if decorated && unsafe { IsZoomed(foreground) }.as_bool() {
        return false;
    }
    bounds.left <= screen.left
        && bounds.top <= screen.top
        && bounds.right >= screen.right
        && bounds.bottom >= screen.bottom
}

pub(crate) fn sync_widget_windows(app: &AppHandle, state: &AppState) {
    let widgets = state.lock().snapshot.widgets.clone();
    for widget in widgets {
        if app.get_webview_window(&widget.instance_id).is_none() {
            if let Err(error) = spawn_widget_window(app, &widget) {
                eprintln!("Failed to create widget {}: {error}", widget.instance_id);
            }
        }
    }
}

pub(crate) fn spawn_widget_window(
    app: &AppHandle,
    widget: &WidgetInstanceState,
) -> tauri::Result<()> {
    let label = &widget.instance_id;
    let url = WebviewUrl::App(format!("index.html?surface=widget&instanceId={label}").into());
    let window = WebviewWindowBuilder::new(app, label, url)
        .title(&widget.title)
        .decorations(false)
        .transparent(true)
        .skip_taskbar(true)
        .shadow(false)
        .focused(false)
        .visible(false)
        .position(widget.x, widget.y)
        .inner_size(widget.width, widget_height(widget))
        .build()?;

    let setup = (|| {
        let handle = hwnd(&window)?;
        unsafe { SetWindowSubclass(handle, Some(passive_window_proc), 0, 1) }
            .ok()
            .map_err(std::io::Error::other)?;
        apply_widget_layer(&window, widget.layer_mode)?;
        let _ = unsafe { ShowWindow(handle, SW_SHOWNOACTIVATE) };
        apply_widget_layer(&window, widget.layer_mode)?;
        Ok(())
    })();
    if setup.is_err() {
        let _ = window.destroy();
        return setup;
    }

    let id = label.clone();
    let app = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            app.state::<AppState>().update_if_changed(&app, |inner| {
                let widgets = &mut inner.snapshot.widgets;
                let before = widgets.len();
                widgets.retain(|widget| widget.instance_id != id);
                before != widgets.len()
            });
        }
    });
    Ok(())
}

pub(crate) fn close_widget_window(app: &AppHandle, id: &str) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(id) {
        window.destroy()?;
    }
    Ok(())
}

pub(crate) fn apply_widget_layer(
    window: &WebviewWindow,
    layer: WidgetLayerMode,
) -> tauri::Result<()> {
    let handle = hwnd(window)?;
    let (add, remove, z_order) = match layer {
        WidgetLayerMode::AlwaysOnTop => (
            WS_EX_TOOLWINDOW,
            WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
            HWND_TOPMOST,
        ),
        WidgetLayerMode::Desktop => (
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            WS_EX_APPWINDOW,
            HWND_BOTTOM,
        ),
    };
    set_extended_styles(handle, add, remove);
    unsafe {
        SetWindowPos(
            handle,
            z_order,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(std::io::Error::other)?;
    Ok(())
}

pub(crate) fn update_widget_window_bounds(
    window: &WebviewWindow,
    widget: &WidgetInstanceState,
) -> tauri::Result<()> {
    let scale = window.scale_factor()?;
    let px = |value: f64| (value * scale).round() as i32;
    unsafe {
        SetWindowPos(
            hwnd(window)?,
            None,
            px(widget.x),
            px(widget.y),
            px(widget.width).max(1),
            px(widget_height(widget)).max(1),
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
    .map_err(std::io::Error::other)?;
    Ok(())
}

fn widget_height(widget: &WidgetInstanceState) -> f64 {
    if widget.collapsed {
        widget.height.min(COLLAPSED_WIDGET_HEIGHT)
    } else {
        widget.height
    }
}

fn restore_desktop_widgets(app: &AppHandle, state: &AppState) {
    let labels: Vec<_> = state
        .lock()
        .snapshot
        .widgets
        .iter()
        .filter(|widget| widget.layer_mode == WidgetLayerMode::Desktop)
        .map(|widget| widget.instance_id.clone())
        .collect();

    for label in labels {
        let Some(window) = app.get_webview_window(&label) else {
            continue;
        };
        if let Ok(handle) = hwnd(&window) {
            // Keep the windows top-level and recover from shell minimize without reparenting Explorer.
            unsafe {
                if IsIconic(handle).as_bool()
                    || (!IsWindowVisible(handle).as_bool() && shell_window(GetForegroundWindow()))
                {
                    let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
                    let _ = apply_widget_layer(&window, WidgetLayerMode::Desktop);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_testing_uses_physical_origin_and_excludes_the_far_edge() {
        let bounds = RECT {
            left: -1500,
            top: 40,
            ..Default::default()
        };
        let rect = IslandHitRect {
            x: 20.0,
            y: 10.0,
            width: 100.0,
            height: 20.0,
            dpr: 1.5,
            geometry_version: 1.0,
        };
        assert!(inside_hit_rect(&rect, POINT { x: -1470, y: 55 }, bounds));
        assert!(!inside_hit_rect(&rect, POINT { x: -1471, y: 55 }, bounds));
        assert!(!inside_hit_rect(&rect, POINT { x: -1320, y: 55 }, bounds));
        assert!(!inside_hit_rect(&rect, POINT { x: -1470, y: 85 }, bounds));
    }
}
