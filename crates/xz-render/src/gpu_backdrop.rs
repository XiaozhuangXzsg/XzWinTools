//! D3D11 desktop capture and a GPU-resident wallpaper for one widget surface.
#![allow(dead_code, reason = "render entry points are wired by the UI branch")]

use std::{
    collections::{HashMap, VecDeque},
    env,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use windows::{
    core::{factory, w, Interface, Result, PCWSTR, PWSTR},
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{
            CloseHandle, BOOL, E_FAIL, GENERIC_READ, HWND, LPARAM, RECT, RPC_E_CHANGED_MODE,
        },
        Graphics::{
            Direct3D11::{
                ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
                D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ,
                D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_IDENTITY,
                    DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
                    DXGI_MODE_ROTATION_ROTATE90, DXGI_SAMPLE_DESC,
                },
                IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
                DXGI_ERROR_WAIT_TIMEOUT, DXGI_ERROR_WAS_STILL_DRAWING, DXGI_OUTDUPL_FRAME_INFO,
                DXGI_OUTDUPL_MOVE_RECT,
            },
            Gdi::{
                BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC,
                GetMonitorInfoW, GetSysColor, MonitorFromRect, ReleaseDC, SelectObject, BITMAPINFO,
                BITMAPINFOHEADER, BI_RGB, COLOR_BACKGROUND, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
                HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
            },
            Imaging::{
                CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
                WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
            },
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
            },
        },
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE},
            WindowsAndMessaging::{
                EnumChildWindows, FindWindowExW, FindWindowW, GetClassNameW, GetWindowRect,
                GetWindowThreadProcessId, IsWindow, IsWindowVisible, SystemParametersInfoW,
                SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
            },
        },
    },
};

const FADE_SECONDS: f32 = 0.22;
const THUMB_WIDTH: usize = 64;
const THUMB_HEIGHT: usize = 36;
const RETRY_START: Duration = Duration::from_millis(250);
const RETRY_LIMIT: Duration = Duration::from_secs(4);
const WALLPAPER_CACHE_SIZE: usize = 2;
const REGIONAL_PAD_PX: i32 = 24;
const LIVE_LUMA_SAMPLE_INTERVAL: Duration = Duration::from_millis(140);
const LIVE_LUMA_DRAG_INTERVAL: Duration = Duration::from_millis(85);
const REGIONAL_POLL_INTERVAL: Duration = Duration::from_millis(50);
const REGIONAL_ACQUIRE_INTERVAL: Duration = Duration::from_millis(32);
// 拖动期间全屏壁纸/桌面纹理已在 GPU 显存中，液态玻璃折射以原生 120-240Hz 切 UV 重绘；
// 仅每 33ms(30Hz) 同步一次底层桌面变更，避免每 8ms 拷整张 4K 纹理造成带宽与锁卡顿。
const SHARED_POLL_DRAG_INTERVAL: Duration = Duration::from_millis(33);
const SHARED_POLL_DEFAULT_PASSIVE_INTERVAL: Duration = Duration::from_millis(16);
const WGC_IDLE_STOP_DELAY: Duration = Duration::from_millis(1200);
const ROI_COPY_PAD_PX: i32 = 160;
const SHARED_DIRTY_HISTORY_CAP: usize = 16;
const SHARED_MONITOR_IDLE_TTL: Duration = Duration::from_secs(15);
const WGC_HOST_RECHECK_INTERVAL: Duration = Duration::from_millis(2000);
const LUMA_GRID_SAMPLES: u32 = 16;

/// Backdrop source selection for a window's GPU glass pipeline.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BackdropSourceMode {
    /// Normal or topmost floating windows (Main Island, Settings, Mac Dock, topmost DesktopLyrics):
    /// captures the live DWM composited screen via DXGI Desktop Duplication / Regional BitBlt.
    #[default]
    CompositedScreen,
    /// Desktop-locked widgets anchored directly above `Progman`:
    /// captures the pure desktop wallpaper layer directly via borderless Windows Graphics Capture
    /// (`Progman` / `WorkerW`) so upper application windows can never bleed into the glass backdrop.
    /// Automatically falls back to occlusion-guarded DXGI + static wallpaper only on legacy OS
    /// builds where borderless WGC (`IsBorderRequired = false`) is unsupported.
    DesktopWallpaperOnly,
}

/// Process-wide shared DXGI Desktop Duplication & borderless WGC wallpaper hub for `--widgets-host`.
/// Guarantees at most ONE `IDXGIOutputDuplication` session per monitor and ONE borderless WGC
/// desktop-wallpaper session across all hosted floating widgets, eliminating session exhaustion,
/// lockups, and duplicated VRAM.
#[derive(Clone, Default)]
pub struct SharedDesktopCapture {
    inner: Arc<Mutex<SharedCaptureHub>>,
    wallpaper_seq: Arc<std::sync::atomic::AtomicU64>,
    wallpaper_last_poll_ms: Arc<std::sync::atomic::AtomicU64>,
}

// Safety: `SharedCaptureHub` is only accessed while holding `SharedDesktopCapture::inner`
// AND `SharedGpuCore::gpu_lock`, serializing all D3D11/DXGI/WGC calls across threads.
unsafe impl Send for SharedDesktopCapture {}
unsafe impl Sync for SharedDesktopCapture {}

#[derive(Default)]
struct SharedCaptureHub {
    device: Option<ID3D11Device>,
    monitors: HashMap<isize, SharedMonitorCapture>,
    wallpaper: SharedWallpaperCapture,
}

struct SendDevice(ID3D11Device);
unsafe impl Send for SendDevice {}

struct SendTexture(ID3D11Texture2D);
unsafe impl Send for SendTexture {}

enum WgcActorCmd {
    Poll {
        device: SendDevice,
        reply: mpsc::SyncSender<WgcActorReply>,
    },
    Reset,
}

enum WgcActorReply {
    Frame {
        source: SendTexture,
        target_size: [u32; 2],
        desc_size: [u32; 2],
        desktop_rect: [i32; 4],
        done: mpsc::SyncSender<()>,
    },
    NoNewFrame {
        ready: bool,
        desktop_rect: [i32; 4],
    },
    BorderlessUnsupported,
    TransientError,
}

/// Dedicated single-threaded MTA actor owning all shared WinRT WGC wallpaper capture objects so
/// STA threads (e.g. `FileBox`) and MTA threads never touch WinRT capture COM interfaces across
/// apartments, while D3D11 immediate-context copies remain strictly under caller's `gpu_lock`.
struct WgcWallpaperActor {
    tx: mpsc::SyncSender<WgcActorCmd>,
    reset_pending: Arc<std::sync::atomic::AtomicBool>,
}

impl WgcWallpaperActor {
    fn spawn() -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel::<WgcActorCmd>(4);
        let reset_pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reset_flag = Arc::clone(&reset_pending);
        std::thread::Builder::new()
            .name("xz-wgc-wallpaper-mta".into())
            .spawn(move || {
                let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let own_com = hr.is_ok();
                if hr.is_err() && hr != RPC_E_CHANGED_MODE {
                    return;
                }
                struct ComGuard(bool);
                impl Drop for ComGuard {
                    fn drop(&mut self) {
                        if self.0 {
                            unsafe { CoUninitialize() };
                        }
                    }
                }
                let _com = ComGuard(own_com);
                let mut session: Option<WgcWallpaperSession> = None;
                let mut session_dev: Option<ID3D11Device> = None;
                while let Ok(cmd) = rx.recv() {
                    if reset_flag.swap(false, std::sync::atomic::Ordering::AcqRel) {
                        session = None;
                        session_dev = None;
                    }
                    match cmd {
                        WgcActorCmd::Reset => {
                            session = None;
                            session_dev = None;
                        }
                        WgcActorCmd::Poll { device, reply } => {
                            let dev = device.0;
                            if session_dev.as_ref() != Some(&dev) {
                                session = None;
                                session_dev = Some(dev.clone());
                            }
                            if session.is_none() {
                                match WgcWallpaperSession::open(&dev) {
                                    Ok(s) => session = Some(s),
                                    Err(WgcOpenError::BorderlessUnsupported) => {
                                        let _ = reply.send(WgcActorReply::BorderlessUnsupported);
                                        continue;
                                    }
                                    Err(WgcOpenError::Transient) => {
                                        let _ = reply.send(WgcActorReply::TransientError);
                                        continue;
                                    }
                                }
                            }
                            let now = Instant::now();
                            let Some(s) = session.as_mut() else {
                                let _ = reply.send(WgcActorReply::TransientError);
                                continue;
                            };
                            match s.poll_frame_for_copy(now) {
                                Ok(Some((frame, source, target_size, desc_size, desktop_rect))) => {
                                    let (done_tx, done_rx) = mpsc::sync_channel(1);
                                    if reply
                                        .send(WgcActorReply::Frame {
                                            source: SendTexture(source),
                                            target_size,
                                            desc_size,
                                            desktop_rect,
                                            done: done_tx,
                                        })
                                        .is_ok()
                                    {
                                        // Hold frame alive briefly until caller finishes GPU CopyResource.
                                        let _ = done_rx.recv_timeout(Duration::from_millis(80));
                                    }
                                    let _ = frame.Close();
                                    s.ready = true;
                                }
                                Ok(None) => {
                                    let _ = reply.send(WgcActorReply::NoNewFrame {
                                        ready: s.ready,
                                        desktop_rect: s.desktop_rect,
                                    });
                                }
                                Err(()) => {
                                    session = None;
                                    let _ = reply.send(WgcActorReply::TransientError);
                                }
                            }
                        }
                    }
                }
                drop(session);
            })
            .ok()?;
        Some(Self { tx, reset_pending })
    }

    fn reset(&self) {
        self.reset_pending
            .store(true, std::sync::atomic::Ordering::Release);
        let _ = self.tx.try_send(WgcActorCmd::Reset);
    }

    fn poll(&self, device: &ID3D11Device, wait_timeout: Duration) -> WgcActorReply {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .try_send(WgcActorCmd::Poll {
                device: SendDevice(device.clone()),
                reply: reply_tx,
            })
            .is_err()
        {
            return WgcActorReply::NoNewFrame {
                ready: false,
                desktop_rect: [0; 4],
            };
        }
        reply_rx
            .recv_timeout(wait_timeout)
            .unwrap_or(WgcActorReply::NoNewFrame {
                ready: false,
                desktop_rect: [0; 4],
            })
    }
}

#[derive(Default)]
struct SharedWallpaperCapture {
    actor: Option<WgcWallpaperActor>,
    ready: bool,
    live: Option<LiveTexture>,
    desktop_rect: [i32; 4],
    retry_at: Option<Instant>,
    retry_delay: Option<Duration>,
    last_poll: Option<Instant>,
    subscribers: usize,
    active_consumers: usize,
    idle_since: Option<Instant>,
    session_paused: bool,
    seq: u64,
    borderless_unsupported: bool,
}

impl SharedWallpaperCapture {
    fn back_off(&mut self, now: Instant) {
        if let Some(actor) = &self.actor {
            actor.reset();
        }
        self.ready = false;
        self.session_paused = false;
        let delay = self
            .retry_delay
            .map_or(RETRY_START, |d| (d * 2).min(RETRY_LIMIT));
        self.retry_at = Some(now + delay);
        self.retry_delay = Some(delay);
    }

    /// Stops the DWM `GraphicsCaptureSession` ONCE so zero GPU/Copy work occurs while all
    /// desktop widgets are occluded, while retaining the last `live` texture in VRAM so
    /// uncovering the desktop shows an instant, flicker-free glass surface.
    fn pause_capture_keep_live(&mut self) {
        if self.session_paused {
            return;
        }
        self.session_paused = true;
        if let Some(actor) = &self.actor {
            actor.reset();
        }
        self.last_poll = None;
    }

    fn reset(&mut self) {
        if let Some(actor) = &self.actor {
            actor.reset();
        }
        self.ready = false;
        self.live = None;
        self.desktop_rect = [0; 4];
        self.retry_at = None;
        self.retry_delay = None;
        self.last_poll = None;
        self.idle_since = None;
        self.session_paused = false;
        self.seq = 0;
    }
}

struct SharedWallpaperPollOutcome {
    live_ready: bool,
    live_texture: Option<LiveTexture>,
    desktop_rect: [i32; 4],
    seq: u64,
    has_new_frame: bool,
    borderless_unsupported: bool,
}

struct SharedDirtyEntry {
    seq: u64,
    dirty_full: bool,
    rects: Vec<[i32; 4]>,
}

struct SharedMonitorCapture {
    capture: Option<LiveCapture>,
    live: Option<LiveTexture>,
    retry_at: Option<Instant>,
    retry_delay: Option<Duration>,
    last_poll: Option<Instant>,
    last_used_at: Instant,
    subscribers: usize,
    seq: u64,
    dirty_history: VecDeque<SharedDirtyEntry>,
    desktop_rect: [i32; 4],
}

impl SharedMonitorCapture {
    fn new(desktop_rect: [i32; 4]) -> Self {
        Self {
            capture: None,
            live: None,
            retry_at: None,
            retry_delay: None,
            last_poll: None,
            last_used_at: Instant::now(),
            subscribers: 0,
            seq: 0,
            dirty_history: VecDeque::with_capacity(SHARED_DIRTY_HISTORY_CAP),
            desktop_rect,
        }
    }

    fn record_frame(&mut self, dirty_full: bool, rects: Vec<[i32; 4]>) {
        self.seq = self.seq.wrapping_add(1).max(1);
        if self.dirty_history.len() >= SHARED_DIRTY_HISTORY_CAP {
            self.dirty_history.pop_front();
        }
        self.dirty_history.push_back(SharedDirtyEntry {
            seq: self.seq,
            dirty_full,
            rects,
        });
    }

    fn back_off(&mut self, now: Instant) {
        self.capture = None;
        let delay = self
            .retry_delay
            .map_or(RETRY_START, |d| (d * 2).min(RETRY_LIMIT));
        self.retry_at = Some(now + delay);
        self.retry_delay = Some(delay);
    }
}

pub(crate) fn dirty_history_overlaps(
    history: &VecDeque<(u64, bool, Vec<[i32; 4]>)>,
    current_seq: u64,
    last_seen_seq: u64,
    padded_rect: [i32; 4],
) -> bool {
    if current_seq == 0 || current_seq == last_seen_seq {
        return false;
    }
    if last_seen_seq == 0 {
        return true;
    }
    let Some(oldest) = history.front() else {
        return true;
    };
    // If the consumer fell behind the ring buffer window, stay conservative and mark dirty.
    if last_seen_seq.saturating_add(1) < oldest.0 || last_seen_seq > current_seq {
        return true;
    }
    for (seq, dirty_full, rects) in history {
        if *seq <= last_seen_seq {
            continue;
        }
        if *dirty_full || rects.is_empty() {
            return true;
        }
        if rects.iter().any(|&r| rects_intersect(r, padded_rect)) {
            return true;
        }
    }
    false
}

struct SharedPollOutcome {
    live_ready: bool,
    live_texture: Option<LiveTexture>,
    desktop_rect: [i32; 4],
    seq: u64,
    has_new_frame_for_widget: bool,
}

impl SharedDesktopCapture {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn subscribe(&self, monitor_key: isize, desktop_rect: [i32; 4]) {
        let Ok(mut hub) = self.inner.lock() else {
            return;
        };
        let entry = hub
            .monitors
            .entry(monitor_key)
            .or_insert_with(|| SharedMonitorCapture::new(desktop_rect));
        entry.subscribers = entry.subscribers.saturating_add(1);
        entry.last_used_at = Instant::now();
    }

    pub(crate) fn unsubscribe(&self, monitor_key: isize) {
        let Ok(mut hub) = self.inner.lock() else {
            return;
        };
        let remove = if let Some(entry) = hub.monitors.get_mut(&monitor_key) {
            entry.subscribers = entry.subscribers.saturating_sub(1);
            entry.subscribers == 0
        } else {
            false
        };
        if remove {
            hub.monitors.remove(&monitor_key);
        }
    }

    pub(crate) fn clear_all(&self) {
        if let Ok(mut hub) = self.inner.lock() {
            hub.device = None;
            hub.monitors.clear();
            hub.wallpaper.reset();
        }
    }

    pub(crate) fn subscribe_wallpaper(&self, active: bool) {
        if let Ok(mut hub) = self.inner.lock() {
            hub.wallpaper.subscribers = hub.wallpaper.subscribers.saturating_add(1);
            if active {
                hub.wallpaper.active_consumers = hub.wallpaper.active_consumers.saturating_add(1);
                hub.wallpaper.idle_since = None;
            }
        }
    }

    pub(crate) fn unsubscribe_wallpaper(&self, was_active: bool) {
        if let Ok(mut hub) = self.inner.lock() {
            hub.wallpaper.subscribers = hub.wallpaper.subscribers.saturating_sub(1);
            if was_active {
                hub.wallpaper.active_consumers = hub.wallpaper.active_consumers.saturating_sub(1);
            }
            if hub.wallpaper.subscribers == 0 {
                hub.wallpaper.active_consumers = 0;
                hub.wallpaper.reset();
            } else if hub.wallpaper.active_consumers == 0 {
                hub.wallpaper.idle_since.get_or_insert_with(Instant::now);
            }
        }
    }

    pub(crate) fn set_wallpaper_consumer_active(&self, active: bool) {
        if let Ok(mut hub) = self.inner.lock() {
            if active {
                hub.wallpaper.active_consumers = hub
                    .wallpaper
                    .active_consumers
                    .saturating_add(1)
                    .min(hub.wallpaper.subscribers.max(1));
                hub.wallpaper.idle_since = None;
            } else {
                hub.wallpaper.active_consumers = hub.wallpaper.active_consumers.saturating_sub(1);
                if hub.wallpaper.active_consumers == 0 {
                    let now = Instant::now();
                    let since = *hub.wallpaper.idle_since.get_or_insert(now);
                    if now.saturating_duration_since(since) >= WGC_IDLE_STOP_DELAY {
                        hub.wallpaper.pause_capture_keep_live();
                    }
                }
            }
        }
    }

    /// Invoked periodically by occluded widgets so once all wallpaper consumers have been
    /// hidden for `WGC_IDLE_STOP_DELAY`, the underlying DWM WGC session is cleanly closed.
    pub(crate) fn tick_wallpaper_idle(&self) {
        if let Ok(mut hub) = self.inner.lock() {
            if hub.wallpaper.active_consumers == 0 {
                let now = Instant::now();
                let since = *hub.wallpaper.idle_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= WGC_IDLE_STOP_DELAY {
                    hub.wallpaper.pause_capture_keep_live();
                }
            }
        }
    }

    pub(crate) fn is_wallpaper_borderless_unsupported(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|hub| hub.wallpaper.borderless_unsupported)
    }

    fn poll_wallpaper(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        last_seen_seq: u64,
        allow_blocking_poll: bool,
        min_interval: Duration,
    ) -> SharedWallpaperPollOutcome {
        let Ok(mut hub) = self.inner.lock() else {
            return SharedWallpaperPollOutcome {
                live_ready: false,
                live_texture: None,
                desktop_rect: [0; 4],
                seq: last_seen_seq,
                has_new_frame: false,
                borderless_unsupported: false,
            };
        };
        let now = Instant::now();
        if hub.device.as_ref() != Some(device) {
            hub.device = Some(device.clone());
            hub.monitors.clear();
            hub.wallpaper.reset();
        }
        let wp = &mut hub.wallpaper;
        if wp.borderless_unsupported {
            return SharedWallpaperPollOutcome {
                live_ready: false,
                live_texture: None,
                desktop_rect: [0; 4],
                seq: 0,
                has_new_frame: false,
                borderless_unsupported: true,
            };
        }
        // Fast drag path: when a live wallpaper texture is already cached on GPU, reuse it with
        // 0ms wait so high-refresh dragging stays strictly locked to the cursor while HLSL still
        // refracts the exact new window coordinates in real time.
        if (!allow_blocking_poll) && wp.ready && wp.live.is_some() {
            let live_texture = wp.live.as_ref().map(|l| LiveTexture {
                texture: l.texture.clone(),
                srv: l.srv.clone(),
                size: l.size,
                rotation: l.rotation,
            });
            return SharedWallpaperPollOutcome {
                live_ready: true,
                live_texture,
                desktop_rect: wp.desktop_rect,
                seq: wp.seq,
                has_new_frame: wp.seq != 0 && wp.seq != last_seen_seq,
                borderless_unsupported: false,
            };
        }
        if wp.retry_at.is_none_or(|at| now >= at) {
            let should_poll = wp.live.is_none()
                || wp
                    .last_poll
                    .is_none_or(|t| now.saturating_duration_since(t) >= min_interval);
            if should_poll {
                wp.last_poll = Some(now);
                self.wallpaper_last_poll_ms.store(
                    xz_core::unix_time_ms(),
                    std::sync::atomic::Ordering::Release,
                );
                if wp.actor.is_none() {
                    wp.actor = WgcWallpaperActor::spawn();
                }
                if let Some(actor) = &wp.actor {
                    // When resuming from a paused session, allow enough time (120ms) for WGC
                    // session reopen without dropping the first frame; otherwise keep warm polls
                    // to a brief 10ms budget so sibling widgets never stall on `gpu_lock`.
                    let resuming = wp.session_paused;
                    wp.session_paused = false;
                    let timeout = if resuming {
                        Duration::from_millis(120)
                    } else if wp.ready && wp.live.is_some() {
                        Duration::from_millis(10)
                    } else {
                        Duration::from_millis(180)
                    };
                    match actor.poll(device, timeout) {
                        WgcActorReply::Frame {
                            source,
                            target_size,
                            desc_size,
                            desktop_rect,
                            done,
                        } => {
                            let copy_ok = copy_wgc_source_into_live(
                                device,
                                ctx,
                                &source.0,
                                target_size,
                                desc_size,
                                &mut wp.live,
                            )
                            .is_ok();
                            let _ = done.try_send(());
                            drop(done);
                            if copy_ok {
                                wp.ready = true;
                                wp.desktop_rect = desktop_rect;
                                wp.seq = wp.seq.wrapping_add(1).max(1);
                                self.wallpaper_seq
                                    .store(wp.seq, std::sync::atomic::Ordering::Release);
                                wp.retry_at = None;
                                wp.retry_delay = None;
                            } else {
                                wp.back_off(now);
                            }
                        }
                        WgcActorReply::NoNewFrame {
                            ready,
                            desktop_rect,
                        } => {
                            // Never overwrite an already-valid VRAM texture (`wp.ready = true`)
                            // back to `false` while WGC is reopening after occlusion sleep —
                            // doing so caused an immediate flash to static wallpaper / black.
                            if wp.live.is_some() {
                                wp.ready = wp.ready || ready;
                            } else {
                                wp.ready = ready;
                            }
                            if desktop_rect[2] > desktop_rect[0]
                                && desktop_rect[3] > desktop_rect[1]
                            {
                                wp.desktop_rect = desktop_rect;
                            }
                        }
                        WgcActorReply::BorderlessUnsupported => {
                            wp.borderless_unsupported = true;
                            wp.reset();
                            return SharedWallpaperPollOutcome {
                                live_ready: false,
                                live_texture: None,
                                desktop_rect: [0; 4],
                                seq: 0,
                                has_new_frame: false,
                                borderless_unsupported: true,
                            };
                        }
                        WgcActorReply::TransientError => wp.back_off(now),
                    }
                }
            }
        }
        let live_ready = wp.ready && wp.live.is_some();
        let has_new_frame = live_ready && wp.seq != 0 && wp.seq != last_seen_seq;
        let live_texture = wp.live.as_ref().map(|l| LiveTexture {
            texture: l.texture.clone(),
            srv: l.srv.clone(),
            size: l.size,
            rotation: l.rotation,
        });
        SharedWallpaperPollOutcome {
            live_ready,
            live_texture,
            desktop_rect: wp.desktop_rect,
            seq: wp.seq,
            has_new_frame,
            borderless_unsupported: false,
        }
    }

    fn poll_monitor(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        monitor: Monitor,
        widget_phys_rect: [i32; 4],
        last_seen_seq: u64,
        min_interval: Duration,
    ) -> SharedPollOutcome {
        let Ok(mut hub) = self.inner.lock() else {
            return SharedPollOutcome {
                live_ready: false,
                live_texture: None,
                desktop_rect: monitor.rect,
                seq: last_seen_seq,
                has_new_frame_for_widget: false,
            };
        };
        let now = Instant::now();
        if hub.device.as_ref() != Some(device) {
            hub.device = Some(device.clone());
            hub.monitors.clear();
            hub.wallpaper.reset();
        }
        let key = monitor.handle.0 as isize;
        hub.monitors.retain(|&k, v| {
            k == key
                || v.subscribers > 0
                || now.saturating_duration_since(v.last_used_at) < SHARED_MONITOR_IDLE_TTL
        });
        let entry = hub
            .monitors
            .entry(key)
            .or_insert_with(|| SharedMonitorCapture::new(monitor.rect));
        entry.last_used_at = now;
        if entry.capture.is_none() && entry.retry_at.is_none_or(|at| now >= at) {
            match LiveCapture::new(device, monitor.handle) {
                Ok(cap) => {
                    entry.desktop_rect = cap.desktop_rect;
                    entry.capture = Some(cap);
                }
                Err(_) => entry.back_off(now),
            }
        }
        let should_poll = entry.capture.is_some()
            && entry
                .last_poll
                .is_none_or(|t| now.saturating_duration_since(t) >= min_interval);
        if should_poll {
            entry.last_poll = Some(now);
            let poll_res = entry.capture.as_mut().map(|cap| {
                let res = cap.poll_collect_dirty(device, ctx, &mut entry.live);
                (res, cap.desktop_rect)
            });
            if let Some((res, cap_rect)) = poll_res {
                match res {
                    Ok(Some((dirty_full, rects))) => {
                        entry.retry_at = None;
                        entry.retry_delay = None;
                        entry.record_frame(dirty_full, rects);
                        entry.desktop_rect = cap_rect;
                    }
                    Ok(None) => {}
                    Err(_) => entry.back_off(now),
                }
            }
        }
        let live_ready = entry.capture.as_ref().is_some_and(|c| c.ready);
        let padded = expand_rect(widget_phys_rect, REGIONAL_PAD_PX + 8);
        let has_new_frame_for_widget = if entry.seq != 0 && entry.seq != last_seen_seq {
            if last_seen_seq == 0 {
                true
            } else if let Some(oldest) = entry.dirty_history.front() {
                if last_seen_seq.saturating_add(1) < oldest.seq || last_seen_seq > entry.seq {
                    true
                } else {
                    entry.dirty_history.iter().any(|item| {
                        item.seq > last_seen_seq
                            && (item.dirty_full
                                || item.rects.is_empty()
                                || item.rects.iter().any(|&r| rects_intersect(r, padded)))
                    })
                }
            } else {
                true
            }
        } else {
            false
        };
        let live_texture = entry.live.as_ref().map(|l| LiveTexture {
            texture: l.texture.clone(),
            srv: l.srv.clone(),
            size: l.size,
            rotation: l.rotation,
        });
        SharedPollOutcome {
            live_ready,
            live_texture,
            desktop_rect: entry.desktop_rect,
            seq: entry.seq,
            has_new_frame_for_widget,
        }
    }
}

/// Returns `true` when two physical screen rectangles `[l, t, r, b]` overlap.
pub(crate) fn rects_intersect(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

fn expand_rect(r: [i32; 4], pad: i32) -> [i32; 4] {
    [
        r[0].saturating_sub(pad),
        r[1].saturating_sub(pad),
        r[2].saturating_add(pad),
        r[3].saturating_add(pad),
    ]
}

pub(crate) struct BackdropSample {
    pub live_srv: Option<ID3D11ShaderResourceView>,
    pub wallpaper_srv: Option<ID3D11ShaderResourceView>,
    pub live_blend: f32,
    pub monitor_rect: [i32; 4],
    pub has_new_frame: bool,
    pub live_generation: u64,
    pub luminance: f32,
    /// Row-major 4x4 spatial sRGB luminance map of the live backdrop behind the widget/island.
    pub luma_grid: [f32; LUMA_GRID_SAMPLES as usize],
    /// Row-major 4x4 spatial sRGB color map (`[r, g, b]` in `0..=1`) of the live backdrop.
    pub rgb_grid: [[f32; 3]; LUMA_GRID_SAMPLES as usize],
    // Duplication stores rotated outputs in unrotated textures. Wallpaper is upright.
    pub(crate) live_rotation: DXGI_MODE_ROTATION,
}

#[derive(Default)]
pub(crate) struct GpuBackdrop {
    device: Option<ID3D11Device>,
    monitor: Option<Monitor>,
    shared_capture: Option<SharedDesktopCapture>,
    subscribed_monitor: Option<isize>,
    subscribed_wallpaper: bool,
    wallpaper_suspended: bool,
    passive_poll_interval: Duration,
    last_shared_seq: u64,
    last_wallpaper_seq: u64,
    live_generation: u64,
    pending_live_frame: bool,
    capture: Option<LiveCapture>,
    wgc_session: Option<WgcWallpaperSession>,
    wgc_borderless_unsupported: bool,
    wallpaper_desktop_rect: Option<[i32; 4]>,
    live: Option<LiveTexture>,
    regional: Option<RegionalCapture>,
    luma_staging: Option<ID3D11Texture2D>,
    luma_copy_pending: bool,
    luma_pending_since: Option<Instant>,
    luma_pending_rect: [i32; 4],
    last_luma_sample: Option<Instant>,
    last_luma_rect: [i32; 4],
    live_luminance: Option<f32>,
    live_luma_grid: Option<[f32; LUMA_GRID_SAMPLES as usize]>,
    live_rgb_grid: Option<[[f32; 3]; LUMA_GRID_SAMPLES as usize]>,
    wallpapers: Vec<(Monitor, Wallpaper)>,
    retry_at: Option<Instant>,
    retry_delay: Option<Duration>,
    fade: f32,
    luminance: Option<f32>,
    luma_grid: Option<[f32; LUMA_GRID_SAMPLES as usize]>,
    rgb_grid: Option<[[f32; 3]; LUMA_GRID_SAMPLES as usize]>,
    /// Backdrop source selection (`CompositedScreen` vs pure `DesktopWallpaperOnly`).
    source_mode: BackdropSourceMode,
    /// When `false` (topmost / normal floating windows such as Settings, Mac Dock, Desktop
    /// Lyrics, Main Island), never silently fall back to the static desktop wallpaper over
    /// open app windows; fall back to `RegionalCapture` (WDA_EXCLUDEFROMCAPTURE BitBlt) instead.
    allow_wallpaper_fallback: bool,
    /// Active while a widget is being dragged across the desktop: skips blocking WGC waits and
    /// reuses the latest cached wallpaper texture for 0ms drag-to-cursor responsiveness.
    drag_fast_path: bool,
}

impl GpuBackdrop {
    pub(crate) fn new() -> Self {
        let mut this = Self::default();
        this.passive_poll_interval = SHARED_POLL_DEFAULT_PASSIVE_INTERVAL;
        this
    }

    pub(crate) fn new_shared(shared: SharedDesktopCapture) -> Self {
        let mut this = Self::new();
        this.shared_capture = Some(shared);
        this
    }

    pub(crate) fn set_passive_backdrop_fps(&mut self, fps: u32) {
        let clamped = fps.clamp(20, 120);
        self.passive_poll_interval = Duration::from_nanos(1_000_000_000 / u64::from(clamped));
    }

    fn effective_shared_poll_interval(&self) -> Duration {
        if self.drag_fast_path {
            SHARED_POLL_DRAG_INTERVAL
        } else if self.passive_poll_interval.is_zero() {
            SHARED_POLL_DEFAULT_PASSIVE_INTERVAL
        } else {
            self.passive_poll_interval
        }
    }

    /// Suspends or resumes background WGC wallpaper capture for this consumer when a
    /// desktop-locked widget is 100% occluded by upper application windows.
    pub(crate) fn set_wallpaper_suspended(&mut self, suspended: bool) {
        if self.wallpaper_suspended == suspended {
            if suspended {
                if let Some(shared) = &self.shared_capture {
                    shared.tick_wallpaper_idle();
                }
            }
            return;
        }
        self.wallpaper_suspended = suspended;
        if self.subscribed_wallpaper {
            if let Some(shared) = &self.shared_capture {
                shared.set_wallpaper_consumer_active(!suspended);
            }
        } else if suspended {
            // Standalone (non-shared) widget: drop WGC session immediately, retaining `self.live`.
            self.wgc_session = None;
        }
    }

    pub(crate) fn set_allow_wallpaper_fallback(&mut self, allow: bool) {
        self.allow_wallpaper_fallback = allow;
        if !allow {
            self.wallpapers.clear();
        }
    }

    pub(crate) fn set_drag_fast_path(&mut self, active: bool) {
        self.drag_fast_path = active;
    }

    pub(crate) fn source_mode(&self) -> BackdropSourceMode {
        self.source_mode
    }

    pub(crate) fn set_source_mode(&mut self, mode: BackdropSourceMode) {
        if self.source_mode != mode {
            self.release_live();
            self.source_mode = mode;
        }
        self.set_allow_wallpaper_fallback(mode == BackdropSourceMode::DesktopWallpaperOnly);
    }

    fn is_wgc_borderless_unsupported(&self) -> bool {
        self.wgc_borderless_unsupported
            || self
                .shared_capture
                .as_ref()
                .is_some_and(SharedDesktopCapture::is_wallpaper_borderless_unsupported)
    }

    /// Returns `true` when this backdrop is using the pure desktop-wallpaper WGC channel
    /// (which physically excludes all upper application windows and therefore never needs
    /// occlusion-based freezing). Returns `false` for topmost windows or legacy Windows builds
    /// that do not support borderless WGC.
    pub(crate) fn is_pure_wallpaper_active(&self) -> bool {
        self.source_mode == BackdropSourceMode::DesktopWallpaperOnly
            && !self.is_wgc_borderless_unsupported()
    }

    fn ensure_wallpaper_subscription(&mut self) {
        if self.subscribed_wallpaper {
            return;
        }
        if let Some(shared) = &self.shared_capture {
            shared.subscribe_wallpaper(!self.wallpaper_suspended);
            self.subscribed_wallpaper = true;
        }
    }

    pub(crate) fn last_luminance(&self) -> Option<f32> {
        self.luminance
    }

    pub(crate) fn last_luma_grid(&self) -> Option<[f32; LUMA_GRID_SAMPLES as usize]> {
        self.luma_grid
    }

    pub(crate) fn last_rgb_grid(&self) -> Option<[[f32; 3]; LUMA_GRID_SAMPLES as usize]> {
        self.rgb_grid
    }

    pub(crate) fn live_generation(&self) -> u64 {
        self.live_generation
    }

    fn bump_live_generation(&mut self) {
        self.live_generation = self.live_generation.wrapping_add(1).max(1);
        self.pending_live_frame = true;
    }

    /// Preloads monitor wallpaper via WIC outside `SharedGpuCore::gpu_lock` so disk I/O
    /// never blocks other hosted widget threads from presenting.
    pub(crate) fn prepare_wallpaper(&mut self, device: &ID3D11Device, widget_phys_rect: [i32; 4]) {
        if !self.allow_wallpaper_fallback {
            return;
        }
        let Some(monitor) = Monitor::nearest(widget_phys_rect) else {
            return;
        };
        if self.device.as_ref() == Some(device)
            && self.wallpapers.iter().any(|(cached, _)| *cached == monitor)
        {
            return;
        }
        if self.device.as_ref() != Some(device) {
            self.wallpapers.clear();
            self.device = Some(device.clone());
        }
        self.wallpapers
            .retain(|(cached, _)| cached.handle != monitor.handle);
        if self.wallpapers.len() == WALLPAPER_CACHE_SIZE {
            self.wallpapers.remove(0);
        }
        let wallpaper = Wallpaper::load(device, monitor.size());
        self.wallpapers.push((monitor, wallpaper));
    }

    fn ensure_shared_subscription(&mut self, monitor: Monitor) {
        let key = monitor.handle.0 as isize;
        if self.subscribed_monitor == Some(key) {
            return;
        }
        if let Some(prev) = self.subscribed_monitor.take() {
            if let Some(shared) = &self.shared_capture {
                shared.unsubscribe(prev);
            }
        }
        if let Some(shared) = &self.shared_capture {
            shared.subscribe(key, monitor.rect);
            self.subscribed_monitor = Some(key);
        }
    }

    /// Use the immediate context of `device` on the render thread. Coordinates are
    /// desktop physical pixels, and `dt` is elapsed seconds since the previous sample.
    pub(crate) fn acquire(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        widget_phys_rect: [i32; 4],
        want_live: bool,
        dt: f32,
    ) -> BackdropSample {
        if self.device.as_ref() != Some(device) {
            self.release_live();
            let allow_wp = self.allow_wallpaper_fallback;
            let source_mode = self.source_mode;
            let wgc_unsupported = self.wgc_borderless_unsupported;
            let passive_iv = self.passive_poll_interval;
            let shared = self.shared_capture.clone();
            let mut fresh = Self::new();
            fresh.device = Some(device.clone());
            fresh.shared_capture = shared;
            fresh.allow_wallpaper_fallback = allow_wp;
            fresh.source_mode = source_mode;
            fresh.wgc_borderless_unsupported = wgc_unsupported;
            fresh.passive_poll_interval = passive_iv;
            *self = fresh;
        }
        let monitor = Monitor::nearest(widget_phys_rect);
        if monitor != self.monitor {
            let switching_monitors = self.monitor.is_some();
            if !self.is_pure_wallpaper_active() {
                self.release_live();
                if switching_monitors {
                    self.retry_at = Some(Instant::now() + RETRY_START);
                }
            }
            self.monitor = monitor;
            if self.allow_wallpaper_fallback {
                if let Some(monitor) = monitor {
                    let wallpaper = if let Some(index) = self
                        .wallpapers
                        .iter()
                        .position(|(cached, _)| *cached == monitor)
                    {
                        self.wallpapers.remove(index).1
                    } else {
                        // Bound retained GPU memory and reuse both sides of a monitor seam.
                        self.wallpapers
                            .retain(|(cached, _)| cached.handle != monitor.handle);
                        if self.wallpapers.len() == WALLPAPER_CACHE_SIZE {
                            self.wallpapers.remove(0);
                        }
                        Wallpaper::load(device, monitor.size())
                    };
                    self.wallpapers.push((monitor, wallpaper));
                }
            } else {
                self.wallpapers.clear();
            }
        }

        let mut has_new_frame = false;
        let mut live_ready = false;
        let mut shared_desktop_rect: Option<[i32; 4]> = None;
        let mut instant_fade = false;
        let now = Instant::now();
        let use_pure_wallpaper = self.is_pure_wallpaper_active();
        if want_live && use_pure_wallpaper {
            if self.shared_capture.is_some() {
                self.ensure_wallpaper_subscription();
                let min_iv = self.effective_shared_poll_interval();
                let shared = self.shared_capture.as_ref().unwrap();
                let outcome = shared.poll_wallpaper(
                    device,
                    ctx,
                    self.last_wallpaper_seq,
                    !self.drag_fast_path,
                    min_iv,
                );
                if outcome.borderless_unsupported {
                    self.wgc_borderless_unsupported = true;
                } else {
                    live_ready = outcome.live_ready;
                    has_new_frame = outcome.has_new_frame;
                    if outcome.has_new_frame {
                        self.bump_live_generation();
                    }
                    if outcome.seq != 0 {
                        self.last_wallpaper_seq = outcome.seq;
                    }
                    if let Some(tex) = outcome.live_texture {
                        self.live = Some(tex);
                    }
                    if live_ready
                        && outcome.desktop_rect[2] > outcome.desktop_rect[0]
                        && outcome.desktop_rect[3] > outcome.desktop_rect[1]
                    {
                        self.wallpaper_desktop_rect = Some(outcome.desktop_rect);
                        shared_desktop_rect = Some(outcome.desktop_rect);
                        instant_fade = true;
                    }
                }
            } else {
                if self.wgc_session.is_none() && self.retry_at.is_none_or(|at| now >= at) {
                    match WgcWallpaperSession::open(device) {
                        Ok(session) => {
                            self.wallpaper_desktop_rect = Some(session.desktop_rect);
                            self.wgc_session = Some(session);
                            self.retry_at = None;
                            self.retry_delay = None;
                        }
                        Err(WgcOpenError::BorderlessUnsupported) => {
                            self.wgc_borderless_unsupported = true;
                            self.wgc_session = None;
                        }
                        Err(WgcOpenError::Transient) => self.back_off(now),
                    }
                }
                if !self.wgc_borderless_unsupported {
                    if let Some(session) = &mut self.wgc_session {
                        match session.poll(device, ctx, &mut self.live, now) {
                            Ok(copied) => {
                                self.wallpaper_desktop_rect = Some(session.desktop_rect);
                                if copied {
                                    has_new_frame = true;
                                    self.bump_live_generation();
                                    self.retry_at = None;
                                    self.retry_delay = None;
                                }
                            }
                            Err(()) => {
                                self.wgc_session = None;
                                self.back_off(now);
                            }
                        }
                    }
                    live_ready =
                        self.wgc_session.as_ref().is_some_and(|s| s.ready) && self.live.is_some();
                    if live_ready {
                        if let Some(rect) = self.wallpaper_desktop_rect {
                            if rect[2] > rect[0] && rect[3] > rect[1] {
                                shared_desktop_rect = Some(rect);
                                instant_fade = true;
                            }
                        }
                    }
                }
            }
        } else if want_live {
            if let Some(monitor) = self.monitor {
                if self.shared_capture.is_some() {
                    self.ensure_shared_subscription(monitor);
                    let min_iv = self.effective_shared_poll_interval();
                    let shared = self.shared_capture.as_ref().unwrap();
                    let outcome = shared.poll_monitor(
                        device,
                        ctx,
                        monitor,
                        widget_phys_rect,
                        self.last_shared_seq,
                        min_iv,
                    );
                    live_ready = outcome.live_ready;
                    has_new_frame = outcome.has_new_frame_for_widget;
                    if outcome.has_new_frame_for_widget {
                        self.bump_live_generation();
                    }
                    if outcome.seq != 0 {
                        self.last_shared_seq = outcome.seq;
                    }
                    if let Some(tex) = outcome.live_texture {
                        self.live = Some(tex);
                    }
                    if live_ready
                        && outcome.desktop_rect[2] > outcome.desktop_rect[0]
                        && outcome.desktop_rect[3] > outcome.desktop_rect[1]
                    {
                        shared_desktop_rect = Some(outcome.desktop_rect);
                    }
                } else {
                    if self.capture.is_none()
                        && self.fade == 0.0
                        && self.retry_at.is_none_or(|at| now >= at)
                    {
                        match LiveCapture::new(device, monitor.handle) {
                            Ok(capture) => self.capture = Some(capture),
                            Err(_) => self.back_off(now),
                        }
                    }
                    if let Some(capture) = &mut self.capture {
                        match capture.poll(device, ctx, &mut self.live, Some(widget_phys_rect)) {
                            Ok(new_frame) => {
                                has_new_frame = new_frame;
                                if new_frame {
                                    self.bump_live_generation();
                                    self.retry_at = None;
                                    self.retry_delay = None;
                                }
                            }
                            // ACCESS_LOST and other failures drop the duplication. Its last
                            // independent GPU copy remains available for the outgoing fade.
                            Err(_) => self.back_off(now),
                        }
                    }
                    live_ready = self.capture.as_ref().is_some_and(|capture| capture.ready);
                }
            }
        } else {
            self.capture = None;
            if self.allow_wallpaper_fallback {
                // Desktop-locked widgets cut live capture immediately when occluded so we NEVER
                // fade out over a shared DXGI texture that already contains upper app windows.
                self.fade = 0.0;
                self.pending_live_frame = false;
            }
        }
        if instant_fade || (!self.allow_wallpaper_fallback && live_ready && self.live.is_some()) {
            self.fade = 1.0;
        } else {
            self.fade = advance_fade(self.fade, live_ready, dt);
        }
        if !want_live && self.fade == 0.0 {
            self.live = None;
            self.regional = None;
            self.live_luminance = None;
            self.live_luma_grid = None;
            self.live_rgb_grid = None;
            self.last_shared_seq = 0;
            self.pending_live_frame = false;
        }

        let base_monitor_rect = shared_desktop_rect
            .or_else(|| {
                self.capture
                    .as_ref()
                    .filter(|c| {
                        c.ready
                            && c.desktop_rect[2] > c.desktop_rect[0]
                            && c.desktop_rect[3] > c.desktop_rect[1]
                    })
                    .map(|c| c.desktop_rect)
            })
            .or_else(|| monitor.map(|m| m.rect))
            .unwrap_or(widget_phys_rect);

        // When DXGI Desktop Duplication is unavailable (session cap across multiple widgets,
        // hybrid iGPU/dGPU mismatch, or backoff), capture ONLY the widget's real screen
        // region via BitBlt (all XzIsland HWNDs already carry WDA_EXCLUDEFROMCAPTURE) so
        // topmost windows ALWAYS refract the real open windows underneath instead of X-raying
        // the desktop wallpaper.
        if want_live && !live_ready && !self.allow_wallpaper_fallback {
            let cap_rect = padded_capture_rect(widget_phys_rect, base_monitor_rect);
            let regional = self.regional.get_or_insert_with(RegionalCapture::new);
            let need_capture = regional.srv.is_none()
                || regional.rect != cap_rect
                || regional
                    .last_poll
                    .is_none_or(|t| now.saturating_duration_since(t) >= REGIONAL_ACQUIRE_INTERVAL);
            let capture_res = if need_capture {
                regional.last_poll = Some(now);
                regional.capture(device, ctx, cap_rect, widget_phys_rect)
            } else {
                Ok(false)
            };
            if let Ok(changed) = capture_res {
                let target_luma = regional.luminance;
                let target_grid = regional.luma_grid;
                let target_rgb = regional.rgb_grid;
                let regional_srv = regional.srv.clone();
                let regional_rect = regional.rect;
                if changed {
                    self.bump_live_generation();
                }
                let frame_dirty = changed || std::mem::take(&mut self.pending_live_frame);
                let alpha = 1.0 - (-sane_dt(dt) / FADE_SECONDS).exp();
                let previous = self.luminance.unwrap_or(target_luma);
                let luma = previous + (target_luma - previous) * alpha;
                let prev_grid = self.luma_grid.unwrap_or(target_grid);
                let luma_grid = std::array::from_fn(|i| {
                    (prev_grid[i] + (target_grid[i] - prev_grid[i]) * alpha).clamp(0.0, 1.0)
                });
                let prev_rgb = self.rgb_grid.unwrap_or(target_rgb);
                let rgb_grid = std::array::from_fn(|i| {
                    [
                        (prev_rgb[i][0] + (target_rgb[i][0] - prev_rgb[i][0]) * alpha)
                            .clamp(0.0, 1.0),
                        (prev_rgb[i][1] + (target_rgb[i][1] - prev_rgb[i][1]) * alpha)
                            .clamp(0.0, 1.0),
                        (prev_rgb[i][2] + (target_rgb[i][2] - prev_rgb[i][2]) * alpha)
                            .clamp(0.0, 1.0),
                    ]
                });
                self.luminance = Some(luma);
                self.luma_grid = Some(luma_grid);
                self.rgb_grid = Some(rgb_grid);
                self.live_luminance = Some(target_luma);
                self.live_luma_grid = Some(target_grid);
                self.live_rgb_grid = Some(target_rgb);
                return BackdropSample {
                    live_srv: regional_srv,
                    wallpaper_srv: None,
                    live_blend: 1.0,
                    monitor_rect: regional_rect,
                    has_new_frame: frame_dirty,
                    live_generation: self.live_generation,
                    luminance: luma,
                    luma_grid,
                    rgb_grid,
                    live_rotation: DXGI_MODE_ROTATION_IDENTITY,
                };
            }
        }

        let wallpaper = self
            .wallpapers
            .last()
            .filter(|(cached, _)| Some(*cached) == monitor)
            .map(|(_, wallpaper)| wallpaper);

        let frame_dirty = has_new_frame || std::mem::take(&mut self.pending_live_frame);

        // Sample REAL-TIME luminance directly from the live GPU desktop texture whenever DXGI
        // live capture is active — using a 1-frame deferred DO_NOT_WAIT staging readback so we
        // never spam 16 CopySubresourceRegion calls per frame while the GPU is still copying.
        if live_ready {
            if self.luma_copy_pending {
                match try_read_luminance_staging(ctx, &self.luma_staging) {
                    LumaReadStatus::Ready(out) => {
                        let LumaReadout {
                            measured,
                            grid,
                            rgb,
                        } = *out;
                        self.live_luminance = Some(measured);
                        self.live_luma_grid = Some(grid);
                        self.live_rgb_grid = Some(rgb);
                        self.last_luma_sample = Some(now);
                        self.last_luma_rect = self.luma_pending_rect;
                        self.luma_copy_pending = false;
                        self.luma_pending_since = None;
                    }
                    LumaReadStatus::StillDrawing => {
                        if self.luma_pending_since.is_some_and(|t| {
                            now.saturating_duration_since(t) >= Duration::from_millis(250)
                        }) {
                            self.luma_copy_pending = false;
                            self.luma_pending_since = None;
                        }
                    }
                    LumaReadStatus::Failed => {
                        self.luma_copy_pending = false;
                        self.luma_pending_since = None;
                        self.luma_staging = None;
                    }
                }
            }
            if !self.luma_copy_pending {
                let moved = self.last_luma_rect != widget_phys_rect;
                let min_interval = if moved {
                    LIVE_LUMA_DRAG_INTERVAL
                } else {
                    LIVE_LUMA_SAMPLE_INTERVAL
                };
                let interval_elapsed = self
                    .last_luma_sample
                    .is_none_or(|t| now.saturating_duration_since(t) >= min_interval);
                let should_sample =
                    self.live_luminance.is_none() || (interval_elapsed && (moved || frame_dirty));
                if should_sample {
                    if let Some(live) = &self.live {
                        if submit_live_luminance_copy(
                            device,
                            ctx,
                            &mut self.luma_staging,
                            live,
                            widget_phys_rect,
                            base_monitor_rect,
                        ) {
                            self.luma_copy_pending = true;
                            self.luma_pending_since = Some(now);
                            self.luma_pending_rect = widget_phys_rect;
                            if self.live_luminance.is_none() {
                                if let LumaReadStatus::Ready(out) =
                                    try_read_luminance_staging(ctx, &self.luma_staging)
                                {
                                    let LumaReadout {
                                        measured,
                                        grid,
                                        rgb,
                                    } = *out;
                                    self.live_luminance = Some(measured);
                                    self.live_luma_grid = Some(grid);
                                    self.live_rgb_grid = Some(rgb);
                                    self.last_luma_sample = Some(now);
                                    self.last_luma_rect = widget_phys_rect;
                                    self.luma_copy_pending = false;
                                    self.luma_pending_since = None;
                                }
                            }
                        }
                    }
                }
            }
        }

        let wallpaper_luma = wallpaper.map_or(0.5, |wallpaper| {
            wallpaper.luminance(widget_phys_rect, base_monitor_rect)
        });
        let wallpaper_grid = wallpaper
            .map(|wallpaper| wallpaper.luminance_grid(widget_phys_rect, base_monitor_rect));
        let wallpaper_rgb =
            wallpaper.map(|wallpaper| wallpaper.rgb_grid(widget_phys_rect, base_monitor_rect));
        let target_luminance = if live_ready {
            self.live_luminance.unwrap_or_else(|| {
                if wallpaper.is_some() {
                    wallpaper_luma
                } else {
                    self.luminance.unwrap_or(0.24)
                }
            })
        } else if self.allow_wallpaper_fallback {
            wallpaper_luma
        } else {
            self.live_luminance.unwrap_or(0.24)
        };
        let target_grid = if live_ready {
            self.live_luma_grid
                .or(wallpaper_grid)
                .or(self.luma_grid)
                .unwrap_or([target_luminance; LUMA_GRID_SAMPLES as usize])
        } else if self.allow_wallpaper_fallback {
            wallpaper_grid.unwrap_or([target_luminance; LUMA_GRID_SAMPLES as usize])
        } else {
            self.live_luma_grid
                .unwrap_or([target_luminance; LUMA_GRID_SAMPLES as usize])
        };
        let fallback_rgb = std::array::from_fn(|i| [target_grid[i]; 3]);
        let target_rgb = if live_ready {
            self.live_rgb_grid
                .or(wallpaper_rgb)
                .or(self.rgb_grid)
                .unwrap_or(fallback_rgb)
        } else if self.allow_wallpaper_fallback {
            wallpaper_rgb.unwrap_or(fallback_rgb)
        } else {
            self.live_rgb_grid.unwrap_or(fallback_rgb)
        };
        let alpha = 1.0 - (-sane_dt(dt) / FADE_SECONDS).exp();
        let previous = self.luminance.unwrap_or(target_luminance);
        let luminance = previous + (target_luminance - previous) * alpha;
        let prev_grid = self.luma_grid.unwrap_or(target_grid);
        let luma_grid = std::array::from_fn(|i| {
            (prev_grid[i] + (target_grid[i] - prev_grid[i]) * alpha).clamp(0.0, 1.0)
        });
        let prev_rgb = self.rgb_grid.unwrap_or(target_rgb);
        let rgb_grid = std::array::from_fn(|i| {
            [
                (prev_rgb[i][0] + (target_rgb[i][0] - prev_rgb[i][0]) * alpha).clamp(0.0, 1.0),
                (prev_rgb[i][1] + (target_rgb[i][1] - prev_rgb[i][1]) * alpha).clamp(0.0, 1.0),
                (prev_rgb[i][2] + (target_rgb[i][2] - prev_rgb[i][2]) * alpha).clamp(0.0, 1.0),
            ]
        });
        self.luminance = Some(luminance);
        self.luma_grid = Some(luma_grid);
        self.rgb_grid = Some(rgb_grid);

        let expose_wallpaper = resolve_wallpaper_srv(
            self.allow_wallpaper_fallback,
            live_ready,
            wallpaper.and_then(|w| w.srv.clone()),
        );

        let expose_live = if !want_live && self.allow_wallpaper_fallback {
            None
        } else {
            self.live.as_ref().map(|live| live.srv.clone())
        };
        let live_blend = if expose_live.is_some() {
            smoothstep(self.fade)
        } else {
            0.0
        };

        let wallpaper_gen = wallpaper.map_or(0, |w| w.generation);
        BackdropSample {
            live_srv: expose_live,
            wallpaper_srv: expose_wallpaper,
            live_blend,
            monitor_rect: base_monitor_rect,
            has_new_frame: frame_dirty,
            live_generation: self.live_generation ^ wallpaper_gen.rotate_left(32),
            luminance,
            luma_grid,
            rgb_grid,
            live_rotation: self
                .live
                .as_ref()
                .map_or(DXGI_MODE_ROTATION_IDENTITY, |live| live.rotation),
        }
    }

    /// 无锁快速短路：当同进程兄弟桌面组件刚在轮询周期内完成一次纯壁纸捕获且无新帧时，
    /// 避免重复争抢 `gpu_lock` 与执行 `Monitor::nearest`。
    pub(crate) fn can_skip_locked_poll(&self) -> bool {
        if !self.is_pure_wallpaper_active()
            || self.live.is_none()
            || self.pending_live_frame
            || (self.fade > 0.0 && self.fade < 1.0)
            || self.last_wallpaper_seq == 0
        {
            return false;
        }
        let Some(shared) = self.shared_capture.as_ref() else {
            return false;
        };
        let cur_seq = shared
            .wallpaper_seq
            .load(std::sync::atomic::Ordering::Acquire);
        if cur_seq == 0 || cur_seq != self.last_wallpaper_seq {
            return false;
        }
        let last_ms = shared
            .wallpaper_last_poll_ms
            .load(std::sync::atomic::Ordering::Acquire);
        let min_ms = self.effective_shared_poll_interval().as_millis() as u64;
        last_ms != 0 && xz_core::unix_time_ms().saturating_sub(last_ms) < min_ms
    }

    /// Lightweight zero-copy check for unfocused/idle visible surfaces.
    /// Returns `true` only when the desktop behind the widget actually produced a new frame,
    /// switched monitors, or is mid-crossfade — letting static desktops skip full rendering.
    pub(crate) fn poll_live_update(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        widget_phys_rect: [i32; 4],
    ) -> bool {
        if self.device.as_ref() != Some(device) {
            return true;
        }
        let monitor = Monitor::nearest(widget_phys_rect);
        if monitor != self.monitor {
            return true;
        }
        if self.pending_live_frame {
            return true;
        }
        if self.fade > 0.0 && self.fade < 1.0 {
            return true;
        }
        let Some(monitor) = self.monitor else {
            return false;
        };
        let now = Instant::now();
        if self.is_pure_wallpaper_active() {
            if self.shared_capture.is_some() {
                self.ensure_wallpaper_subscription();
                let min_iv = self.effective_shared_poll_interval();
                let shared = self.shared_capture.as_ref().unwrap();
                let outcome = shared.poll_wallpaper(
                    device,
                    ctx,
                    self.last_wallpaper_seq,
                    !self.drag_fast_path,
                    min_iv,
                );
                if outcome.borderless_unsupported {
                    self.wgc_borderless_unsupported = true;
                    return true;
                }
                let became_ready = outcome.live_ready && self.live.is_none();
                if let Some(tex) = outcome.live_texture {
                    self.live = Some(tex);
                }
                if outcome.desktop_rect[2] > outcome.desktop_rect[0]
                    && outcome.desktop_rect[3] > outcome.desktop_rect[1]
                {
                    self.wallpaper_desktop_rect = Some(outcome.desktop_rect);
                }
                if outcome.has_new_frame || became_ready {
                    if outcome.seq != 0 {
                        self.last_wallpaper_seq = outcome.seq;
                    }
                    self.bump_live_generation();
                    return true;
                }
                if outcome.seq != 0 {
                    self.last_wallpaper_seq = outcome.seq;
                }
                return false;
            }
            if self.wgc_session.is_none() && self.retry_at.is_none_or(|at| now >= at) {
                match WgcWallpaperSession::open(device) {
                    Ok(session) => {
                        self.wallpaper_desktop_rect = Some(session.desktop_rect);
                        self.wgc_session = Some(session);
                        self.retry_at = None;
                        self.retry_delay = None;
                    }
                    Err(WgcOpenError::BorderlessUnsupported) => {
                        self.wgc_borderless_unsupported = true;
                        self.wgc_session = None;
                        return true;
                    }
                    Err(WgcOpenError::Transient) => {
                        self.back_off(now);
                        return false;
                    }
                }
            }
            if let Some(session) = &mut self.wgc_session {
                let had_live = self.live.is_some();
                match session.poll(device, ctx, &mut self.live, now) {
                    Ok(copied) => {
                        self.wallpaper_desktop_rect = Some(session.desktop_rect);
                        if copied || (!had_live && self.live.is_some()) {
                            self.bump_live_generation();
                            self.retry_at = None;
                            self.retry_delay = None;
                            return true;
                        }
                        return false;
                    }
                    Err(()) => {
                        self.wgc_session = None;
                        self.back_off(now);
                        return true;
                    }
                }
            }
            return false;
        }
        if self.shared_capture.is_some() {
            self.ensure_shared_subscription(monitor);
        }
        let min_iv = self.effective_shared_poll_interval();
        if let Some(shared) = &self.shared_capture {
            let outcome = shared.poll_monitor(
                device,
                ctx,
                monitor,
                widget_phys_rect,
                self.last_shared_seq,
                min_iv,
            );
            if outcome.live_ready {
                if let Some(tex) = outcome.live_texture {
                    self.live = Some(tex);
                }
                if outcome.has_new_frame_for_widget {
                    self.last_shared_seq = outcome.seq;
                    self.bump_live_generation();
                    return true;
                }
                if outcome.seq != 0 {
                    self.last_shared_seq = outcome.seq;
                }
                return false;
            }
            if !self.allow_wallpaper_fallback {
                let cap_rect = padded_capture_rect(widget_phys_rect, monitor.rect);
                let regional = self.regional.get_or_insert_with(RegionalCapture::new);
                if regional.rect != cap_rect
                    || regional
                        .last_poll
                        .is_none_or(|t| now.saturating_duration_since(t) >= REGIONAL_POLL_INTERVAL)
                {
                    regional.last_poll = Some(now);
                    let changed = regional
                        .capture(device, ctx, cap_rect, widget_phys_rect)
                        .unwrap_or(false);
                    if changed {
                        self.bump_live_generation();
                    }
                    return changed;
                }
            }
            return false;
        }
        if self.capture.is_none() {
            if self.retry_at.is_none_or(|at| now >= at) {
                match LiveCapture::new(device, monitor.handle) {
                    Ok(mut capture) => {
                        let copied =
                            match capture.poll(device, ctx, &mut self.live, Some(widget_phys_rect))
                            {
                                Ok(new_frame) => new_frame,
                                Err(_) => {
                                    self.back_off(now);
                                    return false;
                                }
                            };
                        self.capture = Some(capture);
                        if copied {
                            self.bump_live_generation();
                            self.retry_at = None;
                            self.retry_delay = None;
                            return true;
                        }
                        return false;
                    }
                    Err(_) => {
                        self.back_off(now);
                    }
                }
            }
            if !self.allow_wallpaper_fallback {
                let cap_rect = padded_capture_rect(widget_phys_rect, monitor.rect);
                let regional = self.regional.get_or_insert_with(RegionalCapture::new);
                if regional.rect != cap_rect
                    || regional
                        .last_poll
                        .is_none_or(|t| now.saturating_duration_since(t) >= REGIONAL_POLL_INTERVAL)
                {
                    regional.last_poll = Some(now);
                    let changed = regional
                        .capture(device, ctx, cap_rect, widget_phys_rect)
                        .unwrap_or(false);
                    if changed {
                        self.bump_live_generation();
                    }
                    return changed;
                }
            }
            return false;
        }
        if let Some(capture) = &mut self.capture {
            match capture.poll(device, ctx, &mut self.live, Some(widget_phys_rect)) {
                Ok(true) => {
                    self.bump_live_generation();
                    self.retry_at = None;
                    self.retry_delay = None;
                    return true;
                }
                Ok(false) => return false,
                Err(_) => {
                    self.back_off(now);
                    return true;
                }
            }
        }
        false
    }

    /// Dormant callers can release capture immediately. Visible callers can pass
    /// `want_live = false` and continue sampling through the fade instead.
    pub(crate) fn release_live(&mut self) {
        if let Some(prev) = self.subscribed_monitor.take() {
            if let Some(shared) = &self.shared_capture {
                shared.unsubscribe(prev);
            }
        }
        if self.subscribed_wallpaper {
            self.subscribed_wallpaper = false;
            let was_active = !self.wallpaper_suspended;
            self.wallpaper_suspended = false;
            if let Some(shared) = &self.shared_capture {
                shared.unsubscribe_wallpaper(was_active);
            }
        } else {
            self.wallpaper_suspended = false;
        }
        self.capture = None;
        self.wgc_session = None;
        self.wallpaper_desktop_rect = None;
        self.live = None;
        self.regional = None;
        self.luma_copy_pending = false;
        self.luma_pending_since = None;
        self.live_luminance = None;
        self.live_luma_grid = None;
        self.live_rgb_grid = None;
        self.last_shared_seq = 0;
        self.last_wallpaper_seq = 0;
        self.pending_live_frame = false;
        self.retry_at = None;
        self.retry_delay = None;
        self.fade = 0.0;
        self.luminance = None;
        self.luma_grid = None;
        self.rgb_grid = None;
    }

    /// Releases live capture AND idle GPU staging/wallpaper textures when entering deep sleep.
    pub(crate) fn release_idle_resources(&mut self) {
        self.release_live();
        self.luma_staging = None;
        self.wallpapers.clear();
        self.monitor = None;
    }

    fn back_off(&mut self, now: Instant) {
        self.capture = None;
        let delay = self
            .retry_delay
            .map_or(RETRY_START, |delay| (delay * 2).min(RETRY_LIMIT));
        self.retry_at = Some(now + delay);
        self.retry_delay = Some(delay);
    }
}

impl Drop for GpuBackdrop {
    fn drop(&mut self) {
        self.release_live();
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Monitor {
    handle: HMONITOR,
    rect: [i32; 4],
}

impl Monitor {
    fn nearest([left, top, right, bottom]: [i32; 4]) -> Option<Self> {
        let widget = RECT {
            left,
            top,
            right,
            bottom,
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (handle, found) = unsafe {
            let old_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
            let handle = MonitorFromRect(&widget, MONITOR_DEFAULTTONEAREST);
            let found = !handle.0.is_null() && GetMonitorInfoW(handle, &mut info).as_bool();
            if !old_dpi.0.is_null() {
                SetThreadDpiAwarenessContext(old_dpi);
            }
            (handle, found)
        };
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcMonitor;
        (found && right > left && bottom > top).then_some(Self {
            handle,
            rect: [left, top, right, bottom],
        })
    }

    fn size(self) -> [u32; 2] {
        [
            self.rect[2].abs_diff(self.rect[0]),
            self.rect[3].abs_diff(self.rect[1]),
        ]
    }
}

struct LiveCapture {
    duplication: IDXGIOutputDuplication,
    rotation: DXGI_MODE_ROTATION,
    desktop_rect: [i32; 4],
    ready: bool,
    /// Bounding rectangle (in desktop pixels) currently guaranteed up-to-date inside `live.texture`.
    /// Whenever a window expands or moves outside `valid_rect`, the next copy automatically promotes
    /// to a full `CopyResource` so no stale pixels can ever bleed into glass refraction.
    valid_rect: Option<[i32; 4]>,
}

struct LiveTexture {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    size: [u32; 2],
    rotation: DXGI_MODE_ROTATION,
}

enum WgcOpenError {
    BorderlessUnsupported,
    Transient,
}

struct WgcWallpaperSession {
    host_hwnd: HWND,
    desktop_rect: [i32; 4],
    winrt_device: IDirect3DDevice,
    _item: GraphicsCaptureItem,
    frame_pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pool_size: SizeInt32,
    last_host_check: Instant,
    ready: bool,
}

type WgcExtractedFrame = (
    windows::Graphics::Capture::Direct3D11CaptureFrame,
    ID3D11Texture2D,
    [u32; 2],
    [u32; 2],
    [i32; 4],
);

impl WgcWallpaperSession {
    fn open(device: &ID3D11Device) -> std::result::Result<Self, WgcOpenError> {
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err(WgcOpenError::BorderlessUnsupported);
        }
        let (host_hwnd, desktop_rect) =
            resolve_desktop_wallpaper_host().ok_or(WgcOpenError::Transient)?;
        let dxgi_device: IDXGIDevice = device.cast().map_err(|_| WgcOpenError::Transient)?;
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
            .map_err(|_| WgcOpenError::Transient)?;
        let winrt_device: IDirect3DDevice =
            inspectable.cast().map_err(|_| WgcOpenError::Transient)?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|_| WgcOpenError::BorderlessUnsupported)?;
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(host_hwnd) }.map_err(|_| WgcOpenError::Transient)?;
        let size = item.Size().map_err(|_| WgcOpenError::Transient)?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(WgcOpenError::Transient);
        }
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(|_| WgcOpenError::Transient)?;
        let session = match frame_pool.CreateCaptureSession(&item) {
            Ok(s) => s,
            Err(_) => {
                let _ = frame_pool.Close();
                return Err(WgcOpenError::Transient);
            }
        };
        let _ = session.SetIsCursorCaptureEnabled(false);
        // Never allow a visible yellow capture border around the desktop. If this Windows build
        // cannot disable the WGC capture border, abort immediately and fall back cleanly.
        let borderless_ok = session.SetIsBorderRequired(false).is_ok()
            && session.IsBorderRequired().is_ok_and(|required| !required);
        if !borderless_ok {
            let _ = session.Close();
            let _ = frame_pool.Close();
            return Err(WgcOpenError::BorderlessUnsupported);
        }
        if session.StartCapture().is_err() {
            let _ = session.Close();
            let _ = frame_pool.Close();
            return Err(WgcOpenError::Transient);
        }
        Ok(Self {
            host_hwnd,
            desktop_rect,
            winrt_device,
            _item: item,
            frame_pool,
            session,
            pool_size: size,
            last_host_check: Instant::now(),
            ready: false,
        })
    }

    fn poll_frame_for_copy(
        &mut self,
        now: Instant,
    ) -> std::result::Result<Option<WgcExtractedFrame>, ()> {
        if now.saturating_duration_since(self.last_host_check) >= WGC_HOST_RECHECK_INTERVAL {
            self.last_host_check = now;
            if !unsafe { IsWindow(self.host_hwnd) }.as_bool() {
                return Err(());
            }
            if let Some((best_hwnd, best_rect)) = resolve_desktop_wallpaper_host() {
                if best_hwnd != self.host_hwnd {
                    return Err(());
                }
                self.desktop_rect = best_rect;
            }
        }
        let mut latest_frame = None;
        while let Ok(frame) = self.frame_pool.TryGetNextFrame() {
            if let Some(prev) = latest_frame.replace(frame) {
                let _ = prev.Close();
            }
        }
        let Some(frame) = latest_frame else {
            return Ok(None);
        };
        let extracted = (|| -> Result<(ID3D11Texture2D, [u32; 2], [u32; 2])> {
            let content_size = frame.ContentSize()?;
            if content_size.Width <= 0 || content_size.Height <= 0 {
                return Err(E_FAIL.into());
            }
            let surface = frame.Surface()?;
            let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
            let source: ID3D11Texture2D = unsafe { access.GetInterface()? };
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { source.GetDesc(&mut desc) };
            let copy_w = (content_size.Width as u32).min(desc.Width).max(1);
            let copy_h = (content_size.Height as u32).min(desc.Height).max(1);
            if content_size != self.pool_size {
                let _ = self.frame_pool.Recreate(
                    &self.winrt_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    content_size,
                );
                self.pool_size = content_size;
            }
            if let Some(wr) = hwnd_rect(self.host_hwnd) {
                self.desktop_rect = wr;
            }
            Ok((source, [copy_w, copy_h], [desc.Width, desc.Height]))
        })();
        match extracted {
            Ok((source, target_size, desc_size)) => Ok(Some((
                frame,
                source,
                target_size,
                desc_size,
                self.desktop_rect,
            ))),
            Err(_) => {
                let _ = frame.Close();
                Err(())
            }
        }
    }

    fn poll(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        live: &mut Option<LiveTexture>,
        now: Instant,
    ) -> std::result::Result<bool, ()> {
        let Some((frame, source, target_size, desc_size, _rect)) = self.poll_frame_for_copy(now)?
        else {
            return Ok(false);
        };
        let copy_result =
            copy_wgc_source_into_live(device, ctx, &source, target_size, desc_size, live);
        let _ = frame.Close();
        match copy_result {
            Ok(()) => {
                self.ready = true;
                Ok(true)
            }
            Err(_) => Err(()),
        }
    }
}

fn copy_wgc_source_into_live(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    target_size: [u32; 2],
    desc_size: [u32; 2],
    live: &mut Option<LiveTexture>,
) -> Result<()> {
    if live
        .as_ref()
        .is_none_or(|l| l.size != target_size || l.rotation != DXGI_MODE_ROTATION_IDENTITY)
    {
        let (texture, srv) = backdrop_texture(device, target_size, None)?;
        *live = Some(LiveTexture {
            texture,
            srv,
            size: target_size,
            rotation: DXGI_MODE_ROTATION_IDENTITY,
        });
    }
    if let Some(dst) = live.as_ref() {
        unsafe {
            if target_size == desc_size {
                ctx.CopyResource(&dst.texture, source);
            } else {
                let region = D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: target_size[0],
                    bottom: target_size[1],
                    back: 1,
                };
                ctx.CopySubresourceRegion(&dst.texture, 0, 0, 0, 0, source, 0, Some(&region));
            }
        }
    }
    Ok(())
}

impl Drop for WgcWallpaperSession {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.frame_pool.Close();
    }
}

fn hwnd_rect(hwnd: HWND) -> Option<[i32; 4]> {
    let prev_dpi = unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
    };
    let mut r = RECT::default();
    let ok = unsafe { GetWindowRect(hwnd, &mut r) }.is_ok();
    if !prev_dpi.0.is_null() {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(prev_dpi);
        }
    }
    if ok && r.right > r.left && r.bottom > r.top {
        Some([r.left, r.top, r.right, r.bottom])
    } else {
        None
    }
}

fn is_dynamic_wallpaper_child(hwnd: HWND) -> bool {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let mut cls = [0u16; 96];
    let len = unsafe { GetClassNameW(hwnd, &mut cls) } as usize;
    if len > 0 {
        let name = String::from_utf16_lossy(&cls[..len]);
        if name == "WPEDesktopDX11Window" {
            return true;
        }
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return false;
    }
    let Ok(proc) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 512];
    let mut cap = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut cap)
    }
    .is_ok();
    let _ = unsafe { CloseHandle(proc) };
    if !ok || cap == 0 {
        return false;
    }
    let exe = String::from_utf16_lossy(&buf[..cap as usize]).to_ascii_lowercase();
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("");
    matches!(
        file,
        "wallpaper32.exe"
            | "wallpaper64.exe"
            | "webwallpaper32.exe"
            | "lively.exe"
            | "livelywpf.exe"
            | "lively.player.mpv.exe"
            | "lively.player.cefsharp.exe"
    )
}

fn window_hosts_dynamic_wallpaper(parent: HWND) -> bool {
    unsafe extern "system" fn enum_proc(child: HWND, lparam: LPARAM) -> BOOL {
        if is_dynamic_wallpaper_child(child) {
            *(lparam.0 as *mut bool) = true;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut found = false;
    unsafe {
        let _ = EnumChildWindows(parent, Some(enum_proc), LPARAM(&raw mut found as isize));
    }
    found
}

/// Resolves the top-level desktop window hosting the wallpaper layer:
/// - Win11 24H2+ / Build 26300+: `Progman` hosts `WPEDesktopDX11Window` & `SHELLDLL_DefView`.
/// - Win10 / Win11 23H2: Wallpaper Engine / Lively attaches to a top-level `WorkerW`.
/// - Static wallpaper: `Progman` directly renders the desktop wallpaper & icon layer.
fn resolve_desktop_wallpaper_host() -> Option<(HWND, [i32; 4])> {
    let progman = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.ok();
    if let Some(pm) = progman {
        if let Some(rect) = hwnd_rect(pm) {
            if window_hosts_dynamic_wallpaper(pm) {
                return Some((pm, rect));
            }
            // Check top-level WorkerW windows (Win10 / Win11 23H2 Wallpaper Engine path).
            let mut cur = HWND::default();
            for _ in 0..64 {
                let Ok(next) =
                    (unsafe { FindWindowExW(HWND::default(), cur, w!("WorkerW"), PCWSTR::null()) })
                else {
                    break;
                };
                if next == HWND::default() {
                    break;
                }
                cur = next;
                if unsafe { IsWindowVisible(cur) }.as_bool() && window_hosts_dynamic_wallpaper(cur)
                {
                    if let Some(wrect) = hwnd_rect(cur) {
                        return Some((cur, wrect));
                    }
                }
            }
            return Some((pm, rect));
        }
    }
    None
}

impl LiveCapture {
    fn new(device: &ID3D11Device, monitor: HMONITOR) -> Result<Self> {
        unsafe {
            // DuplicateOutput requires the adapter that owns this D3D11 device.
            // If the requested monitor is wired to another adapter, use wallpaper.
            let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            for index in 0.. {
                let output = adapter.EnumOutputs(index)?;
                if let Ok(desc) = output.GetDesc() {
                    if desc.Monitor == monitor && desc.AttachedToDesktop.as_bool() {
                        let duplication = output.cast::<IDXGIOutput1>()?.DuplicateOutput(device)?;
                        let rotation = duplication.GetDesc().Rotation;
                        let r = desc.DesktopCoordinates;
                        return Ok(Self {
                            duplication,
                            rotation,
                            desktop_rect: [r.left, r.top, r.right, r.bottom],
                            ready: false,
                            valid_rect: None,
                        });
                    }
                }
            }
            Err(E_FAIL.into())
        }
    }

    fn poll(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        live: &mut Option<LiveTexture>,
        watch_rect: Option<[i32; 4]>,
    ) -> Result<bool> {
        let mut latest_copied = false;
        let padded_watch = watch_rect.map(|r| expand_rect(r, ROI_COPY_PAD_PX));
        let needs_full_refresh = match (self.valid_rect, padded_watch) {
            (Some(valid), Some(req)) => {
                let req_clamped = [
                    req[0].max(self.desktop_rect[0]),
                    req[1].max(self.desktop_rect[1]),
                    req[2].min(self.desktop_rect[2]),
                    req[3].min(self.desktop_rect[3]),
                ];
                !(valid[0] <= req_clamped[0]
                    && valid[1] <= req_clamped[1]
                    && valid[2] >= req_clamped[2]
                    && valid[3] >= req_clamped[3])
            }
            (None, _) => true,
            (Some(_), None) => self.valid_rect != Some(self.desktop_rect),
        };
        // Drain up to 3 queued DXGI desktop frames so fast window drags or high-Hz videos
        // always refract the newest compositor frame without 1-2 frame lag.
        for _ in 0..3 {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut desktop_resource = None;
            match unsafe {
                self.duplication
                    .AcquireNextFrame(0, &mut info, &mut desktop_resource)
            } {
                Ok(()) => {}
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => break,
                Err(error) => return Err(error),
            }

            let overlaps_widget = match padded_watch {
                _ if !self.ready || needs_full_refresh => true,
                None => true,
                Some(_) if info.LastPresentTime == 0 => false,
                Some(watch) if info.TotalMetadataBufferSize > 0 => {
                    self.frame_dirty_overlaps(watch, info.TotalMetadataBufferSize)
                }
                Some(_) => true,
            };

            let copied = if self.ready
                && !needs_full_refresh
                && (info.LastPresentTime == 0 || !overlaps_widget)
            {
                // Screen changed outside our watch region; shrink `valid_rect` so any later
                // expansion/drag immediately promotes to a full copy with zero stale ghosting.
                if info.LastPresentTime != 0 {
                    self.valid_rect = padded_watch;
                }
                Ok(false)
            } else {
                // Promote to full `CopyResource` whenever the requested area exceeds `valid_rect`
                // (e.g. island expanding from HoverPeek to ExpandedPanel or widget dragged).
                let roi_rect = if self.ready && !needs_full_refresh {
                    watch_rect
                } else {
                    None
                };
                let res = self.copy(device, ctx, desktop_resource.as_ref(), live, roi_rect);
                if res.is_ok() {
                    self.valid_rect = match roi_rect {
                        Some(r) if self.rotation == DXGI_MODE_ROTATION_IDENTITY => {
                            Some(expand_rect(r, ROI_COPY_PAD_PX))
                        }
                        _ => Some(self.desktop_rect),
                    };
                }
                res
            };
            // Release on both successful and failed copies, before reporting an error.
            let released = unsafe { self.duplication.ReleaseFrame() };
            let copied = copied?;
            released?;
            self.ready |= copied;
            latest_copied |= copied;
            if info.AccumulatedFrames <= 1 {
                break;
            }
        }
        Ok(latest_copied)
    }

    /// Acquires newest DXGI desktop frame into the shared monitor texture and returns
    /// `Ok(Some((dirty_full, abs_dirty_rects)))` when a new compositor frame arrived.
    fn poll_collect_dirty(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        live: &mut Option<LiveTexture>,
    ) -> Result<Option<(bool, Vec<[i32; 4]>)>> {
        let mut any_copied = false;
        let mut dirty_full = false;
        let mut dirty_rects: Vec<[i32; 4]> = Vec::new();
        for _ in 0..3 {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut desktop_resource = None;
            match unsafe {
                self.duplication
                    .AcquireNextFrame(0, &mut info, &mut desktop_resource)
            } {
                Ok(()) => {}
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => break,
                Err(error) => return Err(error),
            }

            let mut frame_copied = false;
            let copy_res = if self.ready && info.LastPresentTime == 0 {
                Ok(false)
            } else {
                if !self.ready || info.TotalMetadataBufferSize == 0 {
                    dirty_full = true;
                } else if !dirty_full {
                    match self.collect_dirty_rects(info.TotalMetadataBufferSize) {
                        Some(mut rects) if !rects.is_empty() => {
                            if dirty_rects.len() + rects.len() > 128 {
                                dirty_full = true;
                                dirty_rects.clear();
                            } else {
                                dirty_rects.append(&mut rects);
                            }
                        }
                        _ => dirty_full = true,
                    }
                }
                self.copy(device, ctx, desktop_resource.as_ref(), live, None)
            };
            let released = unsafe { self.duplication.ReleaseFrame() };
            if let Ok(c) = copy_res {
                frame_copied = c;
            }
            copy_res?;
            released?;
            self.ready |= frame_copied;
            any_copied |= frame_copied;
            if info.AccumulatedFrames <= 1 {
                break;
            }
        }
        if any_copied {
            Ok(Some((dirty_full, dirty_rects)))
        } else {
            Ok(None)
        }
    }

    fn collect_dirty_rects(&self, metadata_bytes: u32) -> Option<Vec<[i32; 4]>> {
        // On rotated displays (90/180/270 deg), DXGI dirty/move rects are in unrotated output
        // coordinates rather than upright desktop coordinates; fall back conservatively to full
        // dirty updates so portrait monitors never suffer frozen glass regions.
        if self.rotation != DXGI_MODE_ROTATION_IDENTITY {
            return None;
        }
        let [ox, oy, _, _] = self.desktop_rect;
        let mut combined: Vec<[i32; 4]> = Vec::new();
        let max_rects = (metadata_bytes as usize / size_of::<RECT>()).clamp(1, 128);
        let mut stack_rects = [RECT::default(); 64];
        let mut heap_rects: Vec<RECT> = Vec::new();
        let rects_slice: &mut [RECT] = if max_rects <= stack_rects.len() {
            &mut stack_rects[..max_rects]
        } else {
            heap_rects.resize(max_rects, RECT::default());
            &mut heap_rects
        };
        let mut required = 0u32;
        let dirty_res = unsafe {
            self.duplication.GetFrameDirtyRects(
                std::mem::size_of_val(rects_slice) as u32,
                rects_slice.as_mut_ptr(),
                &mut required,
            )
        };
        if dirty_res.is_err() {
            return None;
        }
        if required > 0 {
            let count = (required as usize / size_of::<RECT>()).min(rects_slice.len());
            combined.reserve(count);
            combined.extend(
                rects_slice[..count]
                    .iter()
                    .map(|r| [ox + r.left, oy + r.top, ox + r.right, oy + r.bottom]),
            );
        }
        let max_moves =
            (metadata_bytes as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>()).clamp(1, 32);
        let mut moves = [DXGI_OUTDUPL_MOVE_RECT::default(); 32];
        let moves_slice = &mut moves[..max_moves];
        let mut move_required = 0u32;
        let move_res = unsafe {
            self.duplication.GetFrameMoveRects(
                std::mem::size_of_val(moves_slice) as u32,
                moves_slice.as_mut_ptr(),
                &mut move_required,
            )
        };
        if move_res.is_ok() && move_required > 0 {
            let count = (move_required as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>())
                .min(moves_slice.len());
            combined.extend(moves_slice[..count].iter().map(|m| {
                let d = m.DestinationRect;
                [ox + d.left, oy + d.top, ox + d.right, oy + d.bottom]
            }));
        }
        if combined.is_empty() {
            None
        } else {
            Some(combined)
        }
    }

    fn frame_dirty_overlaps(&self, watch_phys: [i32; 4], metadata_bytes: u32) -> bool {
        let Some(rects) = self.collect_dirty_rects(metadata_bytes) else {
            return true;
        };
        rects.iter().any(|&r| rects_intersect(r, watch_phys))
    }

    fn copy(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        resource: Option<&IDXGIResource>,
        live: &mut Option<LiveTexture>,
        roi_watch_rect: Option<[i32; 4]>,
    ) -> Result<bool> {
        let source = resource.ok_or(E_FAIL)?.cast::<ID3D11Texture2D>()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { source.GetDesc(&mut desc) };
        // Reject HDR / non-BGRA8 formats explicitly so we degrade cleanly instead of silently
        // dropping CopyResource into an all-black texture.
        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
            return Err(E_FAIL.into());
        }
        let size = [desc.Width, desc.Height];
        let mut created_fresh = false;
        if live
            .as_ref()
            .is_none_or(|live| live.size != size || live.rotation != self.rotation)
        {
            let (texture, srv) = backdrop_texture(device, size, None)?;
            *live = Some(LiveTexture {
                texture,
                srv,
                size,
                rotation: self.rotation,
            });
            created_fresh = true;
        }
        let live = live.as_ref().ok_or(E_FAIL)?;
        if !created_fresh && self.rotation == DXGI_MODE_ROTATION_IDENTITY {
            if let Some(roi) = roi_watch_rect {
                let [ox, oy, _, _] = self.desktop_rect;
                let left = (roi[0] - ox - ROI_COPY_PAD_PX).clamp(0, size[0] as i32) as u32;
                let top = (roi[1] - oy - ROI_COPY_PAD_PX).clamp(0, size[1] as i32) as u32;
                let right = (roi[2] - ox + ROI_COPY_PAD_PX).clamp(0, size[0] as i32) as u32;
                let bottom = (roi[3] - oy + ROI_COPY_PAD_PX).clamp(0, size[1] as i32) as u32;
                if right > left && bottom > top {
                    let roi_area = u64::from(right - left) * u64::from(bottom - top);
                    let full_area = u64::from(size[0]) * u64::from(size[1]);
                    if roi_area * 4 < full_area * 3 {
                        let region = D3D11_BOX {
                            left,
                            top,
                            front: 0,
                            right,
                            bottom,
                            back: 1,
                        };
                        unsafe {
                            ctx.CopySubresourceRegion(
                                &live.texture,
                                0,
                                left,
                                top,
                                0,
                                &source,
                                0,
                                Some(&region),
                            );
                        }
                        return Ok(true);
                    }
                }
            }
        }
        unsafe { ctx.CopyResource(&live.texture, &source) };
        Ok(true)
    }
}

fn resolve_wallpaper_srv<T>(
    allow_wallpaper_fallback: bool,
    live_ready: bool,
    wallpaper: Option<T>,
) -> Option<T> {
    if allow_wallpaper_fallback || live_ready {
        wallpaper
    } else {
        None
    }
}

fn padded_capture_rect(widget: [i32; 4], monitor: [i32; 4]) -> [i32; 4] {
    let left = (widget[0] - REGIONAL_PAD_PX).max(monitor[0]);
    let top = (widget[1] - REGIONAL_PAD_PX).max(monitor[1]);
    let right = (widget[2] + REGIONAL_PAD_PX).min(monitor[2]).max(left + 1);
    let bottom = (widget[3] + REGIONAL_PAD_PX).min(monitor[3]).max(top + 1);
    [left, top, right, bottom]
}

fn rotated_texel(uv: [f64; 2], rotation: DXGI_MODE_ROTATION, size: [u32; 2]) -> [u32; 2] {
    let [u, v] = match rotation {
        DXGI_MODE_ROTATION_ROTATE90 => [uv[1], 1.0 - uv[0]],
        DXGI_MODE_ROTATION_ROTATE180 => [1.0 - uv[0], 1.0 - uv[1]],
        DXGI_MODE_ROTATION_ROTATE270 => [1.0 - uv[1], uv[0]],
        _ => uv,
    };
    let max_x = size[0].saturating_sub(1);
    let max_y = size[1].saturating_sub(1);
    [
        (u.clamp(0.0, 1.0) * f64::from(max_x)).round() as u32,
        (v.clamp(0.0, 1.0) * f64::from(max_y)).round() as u32,
    ]
}

fn submit_live_luminance_copy(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    staging_slot: &mut Option<ID3D11Texture2D>,
    live: &LiveTexture,
    widget: [i32; 4],
    monitor: [i32; 4],
) -> bool {
    if live.size[0] == 0 || live.size[1] == 0 {
        return false;
    }
    if staging_slot.is_none() {
        let desc = D3D11_TEXTURE2D_DESC {
            // 16 spatial cells x 2x2 pixel box each = 32x2 BGRA8 staging texture (256 bytes)
            // eliminates 1px fine-line/text aliasing noise when sampling live desktop colors.
            Width: LUMA_GRID_SAMPLES * 2,
            Height: 2,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut tex = None;
        if unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }.is_err() {
            return false;
        }
        *staging_slot = tex;
    }
    let Some(staging) = staging_slot.as_ref() else {
        return false;
    };
    let w = (widget[2] - widget[0]).max(1) as f64;
    let h = (widget[3] - widget[1]).max(1) as f64;
    let max_x = live.size[0].saturating_sub(1);
    let max_y = live.size[1].saturating_sub(1);
    let mut cell = 0u32;
    for gy in 0..4 {
        let fy = (f64::from(gy) + 0.5) / 4.0;
        let py = f64::from(widget[1]) + h * fy;
        for gx in 0..4 {
            let fx = (f64::from(gx) + 0.5) / 4.0;
            let px = f64::from(widget[0]) + w * fx;
            let uv = monitor_uv([px, py], monitor);
            let [tx, ty] = rotated_texel(uv, live.rotation, live.size);
            let left = tx.min(max_x.saturating_sub(1));
            let top = ty.min(max_y.saturating_sub(1));
            let right = (left + 2).min(live.size[0]);
            let bottom = (top + 2).min(live.size[1]);
            let src_box = D3D11_BOX {
                left,
                top,
                front: 0,
                right,
                bottom,
                back: 1,
            };
            unsafe {
                ctx.CopySubresourceRegion(
                    staging,
                    0,
                    cell * 2,
                    0,
                    0,
                    &live.texture,
                    0,
                    Some(&src_box),
                );
            }
            cell += 1;
        }
    }
    true
}

/// Computes a contrast-aware backdrop luminance from a 4x4 (16-sample) grid.
/// Blends the arithmetic mean with the lower-tertile (`sorted[5]`, ~p35) so uniformly bright
/// surfaces (white webpages, light Explorer, bright wallpapers) switch immediately to dark ink,
/// while mixed high-contrast desktop wallpapers (pitch-black/dark corners + bright center subject)
/// do not falsely flip to dark ink over dark tab/tool regions.
fn effective_grid_luma(mut samples: [f32; LUMA_GRID_SAMPLES as usize]) -> f32 {
    let mean = samples.iter().copied().sum::<f32>() / samples.len() as f32;
    samples.sort_by(f32::total_cmp);
    let p35 = samples[5];
    (mean * 0.50 + p35 * 0.50).clamp(0.0, 1.0)
}

struct LumaReadout {
    measured: f32,
    grid: [f32; LUMA_GRID_SAMPLES as usize],
    rgb: [[f32; 3]; LUMA_GRID_SAMPLES as usize],
}

enum LumaReadStatus {
    Ready(Box<LumaReadout>),
    StillDrawing,
    Failed,
}

fn try_read_luminance_staging(
    ctx: &ID3D11DeviceContext,
    staging_slot: &Option<ID3D11Texture2D>,
) -> LumaReadStatus {
    let Some(staging) = staging_slot.as_ref() else {
        return LumaReadStatus::Failed;
    };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if let Err(err) = unsafe {
        ctx.Map(
            staging,
            0,
            D3D11_MAP_READ,
            D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
            Some(&mut mapped),
        )
    } {
        return if err.code() == DXGI_ERROR_WAS_STILL_DRAWING {
            LumaReadStatus::StillDrawing
        } else {
            LumaReadStatus::Failed
        };
    }
    let pitch = mapped.RowPitch as usize;
    let row0 = unsafe {
        std::slice::from_raw_parts(
            mapped.pData.cast::<u8>(),
            (LUMA_GRID_SAMPLES * 2 * 4) as usize,
        )
    };
    let row1 = unsafe {
        std::slice::from_raw_parts(
            mapped.pData.cast::<u8>().add(pitch),
            (LUMA_GRID_SAMPLES * 2 * 4) as usize,
        )
    };
    let mut samples = [0.0f32; LUMA_GRID_SAMPLES as usize];
    let mut rgbs = [[0.24f32; 3]; LUMA_GRID_SAMPLES as usize];
    for i in 0..LUMA_GRID_SAMPLES as usize {
        let base = i * 8;
        let taps = [
            &row0[base..base + 4],
            &row0[base + 4..base + 8],
            &row1[base..base + 4],
            &row1[base + 4..base + 8],
        ];
        let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
        for px in taps {
            b += f32::from(px[0]);
            g += f32::from(px[1]);
            r += f32::from(px[2]);
        }
        let inv = 1.0 / (4.0 * 255.0);
        let rgb = [
            (r * inv).clamp(0.0, 1.0),
            (g * inv).clamp(0.0, 1.0),
            (b * inv).clamp(0.0, 1.0),
        ];
        rgbs[i] = rgb;
        samples[i] = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).clamp(0.0, 1.0);
    }
    unsafe { ctx.Unmap(staging, 0) };
    LumaReadStatus::Ready(Box::new(LumaReadout {
        measured: effective_grid_luma(samples),
        grid: samples,
        rgb: rgbs,
    }))
}

type RegionStats = (
    f32,
    [f32; LUMA_GRID_SAMPLES as usize],
    [[f32; 3]; LUMA_GRID_SAMPLES as usize],
    u64,
);

fn bgra_region_stats(
    pixels: &[u8],
    buf_w: u32,
    buf_h: u32,
    cap_rect: [i32; 4],
    widget_rect: [i32; 4],
) -> RegionStats {
    if buf_w == 0 || buf_h == 0 || pixels.len() < (buf_w * buf_h * 4) as usize {
        return (
            0.24,
            [0.24; LUMA_GRID_SAMPLES as usize],
            [[0.24; 3]; LUMA_GRID_SAMPLES as usize],
            0,
        );
    }
    let rel_l = (widget_rect[0] - cap_rect[0]).clamp(0, buf_w as i32 - 1) as f32;
    let rel_t = (widget_rect[1] - cap_rect[1]).clamp(0, buf_h as i32 - 1) as f32;
    let rel_r = (widget_rect[2] - cap_rect[0]).clamp(rel_l as i32 + 1, buf_w as i32) as f32;
    let rel_b = (widget_rect[3] - cap_rect[1]).clamp(rel_t as i32 + 1, buf_h as i32) as f32;
    let mut samples = [0.0f32; LUMA_GRID_SAMPLES as usize];
    let mut rgbs = [[0.24f32; 3]; LUMA_GRID_SAMPLES as usize];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut count = 0usize;
    for gy in 0..4 {
        let y0 = (rel_t + (rel_b - rel_t) * ((gy as f32 + 0.5) / 4.0))
            .clamp(0.0, (buf_h - 1) as f32) as u32;
        let y1 = (y0 + 1).min(buf_h - 1);
        for gx in 0..4 {
            let x0 = (rel_l + (rel_r - rel_l) * ((gx as f32 + 0.5) / 4.0))
                .clamp(0.0, (buf_w - 1) as f32) as u32;
            let x1 = (x0 + 1).min(buf_w - 1);
            let coords = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
            let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for (cx, cy) in coords {
                let idx = ((cy * buf_w + cx) * 4) as usize;
                b += f32::from(pixels[idx]);
                g += f32::from(pixels[idx + 1]);
                r += f32::from(pixels[idx + 2]);
            }
            let inv = 1.0 / (4.0 * 255.0);
            let rgb = [
                (r * inv).clamp(0.0, 1.0),
                (g * inv).clamp(0.0, 1.0),
                (b * inv).clamp(0.0, 1.0),
            ];
            rgbs[count] = rgb;
            samples[count] = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]).clamp(0.0, 1.0);
            let idx0 = ((y0 * buf_w + x0) * 4) as usize;
            for &byte in &pixels[idx0..idx0 + 3] {
                hash ^= u64::from(byte >> 2);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            count += 1;
        }
    }
    let effective = if count == samples.len() {
        effective_grid_luma(samples)
    } else {
        0.24
    };
    (effective, samples, rgbs, hash)
}

struct RegionalCapture {
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u8,
    dib_size: [u32; 2],
    texture: Option<ID3D11Texture2D>,
    srv: Option<ID3D11ShaderResourceView>,
    tex_size: [u32; 2],
    rect: [i32; 4],
    luminance: f32,
    luma_grid: [f32; LUMA_GRID_SAMPLES as usize],
    rgb_grid: [[f32; 3]; LUMA_GRID_SAMPLES as usize],
    fingerprint: u64,
    last_poll: Option<Instant>,
}

impl RegionalCapture {
    fn new() -> Self {
        Self {
            mem_dc: HDC::default(),
            bitmap: HBITMAP::default(),
            old_bitmap: HGDIOBJ::default(),
            bits: ptr::null_mut(),
            dib_size: [0, 0],
            texture: None,
            srv: None,
            tex_size: [0, 0],
            rect: [0; 4],
            luminance: 0.24,
            luma_grid: [0.24; LUMA_GRID_SAMPLES as usize],
            rgb_grid: [[0.24; 3]; LUMA_GRID_SAMPLES as usize],
            fingerprint: 0,
            last_poll: None,
        }
    }

    fn ensure_dib(&mut self, width: u32, height: u32) -> Result<()> {
        if !self.mem_dc.0.is_null()
            && !self.bitmap.0.is_null()
            && !self.bits.is_null()
            && self.dib_size == [width, height]
        {
            return Ok(());
        }
        self.release_gdi();
        unsafe {
            let screen_dc = GetDC(HWND::default());
            if screen_dc.0.is_null() {
                return Err(E_FAIL.into());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            if mem_dc.0.is_null() {
                return Err(E_FAIL.into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = ptr::null_mut();
            let bitmap = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bm) => bm,
                Err(err) => {
                    let _ = DeleteDC(mem_dc);
                    return Err(err);
                }
            };
            if bitmap.0.is_null() || bits.is_null() {
                if !bitmap.0.is_null() {
                    let _ = DeleteObject(bitmap);
                }
                let _ = DeleteDC(mem_dc);
                return Err(E_FAIL.into());
            }
            let old_bitmap = SelectObject(mem_dc, bitmap);
            if old_bitmap.0.is_null() || old_bitmap.0 == (-1isize as *mut _) {
                let _ = DeleteObject(bitmap);
                let _ = DeleteDC(mem_dc);
                return Err(E_FAIL.into());
            }
            self.mem_dc = mem_dc;
            self.bitmap = bitmap;
            self.old_bitmap = old_bitmap;
            self.bits = bits.cast::<u8>();
            self.dib_size = [width, height];
        }
        Ok(())
    }

    fn release_gdi(&mut self) {
        unsafe {
            if !self.mem_dc.0.is_null() && !self.old_bitmap.0.is_null() {
                let _ = SelectObject(self.mem_dc, self.old_bitmap);
                self.old_bitmap = HGDIOBJ::default();
            }
            if !self.bitmap.0.is_null() {
                let _ = DeleteObject(self.bitmap);
                self.bitmap = HBITMAP::default();
            }
            if !self.mem_dc.0.is_null() {
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }
        }
        self.bits = ptr::null_mut();
        self.dib_size = [0, 0];
    }

    fn capture(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        cap_rect: [i32; 4],
        widget_rect: [i32; 4],
    ) -> Result<bool> {
        let width = cap_rect[2]
            .abs_diff(cap_rect[0])
            .clamp(1, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION);
        let height = cap_rect[3]
            .abs_diff(cap_rect[1])
            .clamp(1, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION);
        self.ensure_dib(width, height)?;
        unsafe {
            let screen_dc = GetDC(HWND::default());
            if screen_dc.0.is_null() {
                return Err(E_FAIL.into());
            }
            let ok = BitBlt(
                self.mem_dc,
                0,
                0,
                width as i32,
                height as i32,
                screen_dc,
                cap_rect[0],
                cap_rect[1],
                SRCCOPY,
            );
            let _ = ReleaseDC(HWND::default(), screen_dc);
            ok?;
        }
        let byte_len = (width * height * 4) as usize;
        let pixels = unsafe { std::slice::from_raw_parts(self.bits, byte_len) };
        let (luma, grid, rgb, fp) = bgra_region_stats(pixels, width, height, cap_rect, widget_rect);
        let changed = self.rect != cap_rect || self.fingerprint != fp || self.srv.is_none();
        self.luminance = luma;
        self.luma_grid = grid;
        self.rgb_grid = rgb;
        self.fingerprint = fp;
        self.rect = cap_rect;

        if self.tex_size != [width, height] || self.texture.is_none() {
            let (tex, srv) = backdrop_texture(device, [width, height], None)?;
            self.texture = Some(tex);
            self.srv = Some(srv);
            self.tex_size = [width, height];
        }
        if changed {
            if let Some(tex) = &self.texture {
                unsafe {
                    ctx.UpdateSubresource(tex, 0, None, self.bits.cast(), width * 4, 0);
                }
            }
        }
        Ok(changed)
    }
}

impl Drop for RegionalCapture {
    fn drop(&mut self) {
        self.release_gdi();
    }
}

fn backdrop_texture(
    device: &ID3D11Device,
    [width, height]: [u32; 2],
    pixels: Option<&[u8]>,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let initial = pixels.map(|pixels| D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    });
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if initial.is_some() {
            D3D11_USAGE_IMMUTABLE
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    unsafe {
        let mut texture = None;
        device.CreateTexture2D(
            &desc,
            initial.as_ref().map(ptr::from_ref),
            Some(&mut texture),
        )?;
        let texture = texture.ok_or(E_FAIL)?;
        let mut srv = None;
        device.CreateShaderResourceView(&texture, None, Some(&mut srv))?;
        Ok((texture, srv.ok_or(E_FAIL)?))
    }
}

static WALLPAPER_GEN_SEQ: AtomicU64 = AtomicU64::new(1);

struct Wallpaper {
    srv: Option<ID3D11ShaderResourceView>,
    thumbnail: Vec<f32>,
    thumbnail_rgb: Vec<[f32; 3]>,
    generation: u64,
}

impl Wallpaper {
    fn load(device: &ID3D11Device, size: [u32; 2]) -> Self {
        let generation = WALLPAPER_GEN_SEQ.fetch_add(1, Ordering::Relaxed);
        if let Ok((pixels, thumbnail, thumbnail_rgb)) = decode_wallpaper(size) {
            if let Ok((_, srv)) = backdrop_texture(device, size, Some(&pixels)) {
                return Self {
                    srv: Some(srv),
                    thumbnail,
                    thumbnail_rgb,
                    generation,
                };
            }
        }
        let [r, g, b, _] = unsafe { GetSysColor(COLOR_BACKGROUND) }.to_le_bytes();
        let bgra = [b, g, r, 255];
        let rgb = [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        ];
        Self {
            srv: backdrop_texture(device, [1, 1], Some(&bgra))
                .ok()
                .map(|(_, srv)| srv),
            thumbnail: vec![bgra_luma(&bgra); THUMB_WIDTH * THUMB_HEIGHT],
            thumbnail_rgb: vec![rgb; THUMB_WIDTH * THUMB_HEIGHT],
            generation,
        }
    }

    fn luminance(&self, widget: [i32; 4], monitor: [i32; 4]) -> f32 {
        let uv0 = monitor_uv([f64::from(widget[0]), f64::from(widget[1])], monitor);
        let uv1 = monitor_uv([f64::from(widget[2]), f64::from(widget[3])], monitor);
        let interval = |axis: usize, size: usize| {
            let start = uv0[axis].clamp(0.0, (size - 1) as f64 / size as f64) * size as f64;
            let end = uv1[axis].clamp(0.0, 1.0) * size as f64;
            (start as f32, end.max(start + 0.001) as f32)
        };
        let (left, right) = interval(0, THUMB_WIDTH);
        let (top, bottom) = interval(1, THUMB_HEIGHT);
        let mut total = 0.0;
        for y in top.floor() as usize..bottom.ceil() as usize {
            let row_weight = bottom.min(y as f32 + 1.0) - top.max(y as f32);
            for x in left.floor() as usize..right.ceil() as usize {
                let col_weight = right.min(x as f32 + 1.0) - left.max(x as f32);
                total += self.thumbnail[y * THUMB_WIDTH + x] * row_weight * col_weight;
            }
        }
        (total / ((right - left) * (bottom - top))).clamp(0.0, 1.0)
    }

    fn luminance_grid(
        &self,
        widget: [i32; 4],
        monitor: [i32; 4],
    ) -> [f32; LUMA_GRID_SAMPLES as usize] {
        let w = (widget[2] - widget[0]).max(1) as f64;
        let h = (widget[3] - widget[1]).max(1) as f64;
        let mut grid = [0.24f32; LUMA_GRID_SAMPLES as usize];
        for gy in 0..4 {
            let fy = (f64::from(gy) + 0.5) / 4.0;
            let py = f64::from(widget[1]) + h * fy;
            for gx in 0..4 {
                let fx = (f64::from(gx) + 0.5) / 4.0;
                let px = f64::from(widget[0]) + w * fx;
                let uv = monitor_uv([px, py], monitor);
                let tx = (uv[0].clamp(0.0, 1.0) * (THUMB_WIDTH - 1) as f64).round() as usize;
                let ty = (uv[1].clamp(0.0, 1.0) * (THUMB_HEIGHT - 1) as f64).round() as usize;
                grid[(gy * 4 + gx) as usize] =
                    self.thumbnail[ty * THUMB_WIDTH + tx].clamp(0.0, 1.0);
            }
        }
        grid
    }

    fn rgb_grid(
        &self,
        widget: [i32; 4],
        monitor: [i32; 4],
    ) -> [[f32; 3]; LUMA_GRID_SAMPLES as usize] {
        let w = (widget[2] - widget[0]).max(1) as f64;
        let h = (widget[3] - widget[1]).max(1) as f64;
        let mut grid = [[0.24f32; 3]; LUMA_GRID_SAMPLES as usize];
        for gy in 0..4 {
            let fy = (f64::from(gy) + 0.5) / 4.0;
            let py = f64::from(widget[1]) + h * fy;
            for gx in 0..4 {
                let fx = (f64::from(gx) + 0.5) / 4.0;
                let px = f64::from(widget[0]) + w * fx;
                let uv = monitor_uv([px, py], monitor);
                let tx = (uv[0].clamp(0.0, 1.0) * (THUMB_WIDTH - 1) as f64).round() as usize;
                let ty = (uv[1].clamp(0.0, 1.0) * (THUMB_HEIGHT - 1) as f64).round() as usize;
                grid[(gy * 4 + gx) as usize] = self.thumbnail_rgb[ty * THUMB_WIDTH + tx];
            }
        }
        grid
    }
}

struct ComInitialization(bool);

impl ComInitialization {
    fn enter() -> Result<Self> {
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        status.ok()?;
        Ok(Self(true))
    }
}

impl Drop for ComInitialization {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

type DecodedWallpaper = (Vec<u8>, Vec<f32>, Vec<[f32; 3]>);

fn decode_wallpaper([width, height]: [u32; 2]) -> Result<DecodedWallpaper> {
    if width.max(height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION {
        return Err(E_FAIL.into());
    }
    let _com = ComInitialization::enter()?;
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let mut path = [0u16; 260]; // SPI_GETDESKWALLPAPER is limited to MAX_PATH.
        let queried = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        let open = |path: &[u16]| {
            wic.CreateDecoderFromFilename(
                PCWSTR(path.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
        };
        let decoder = match (queried && path[0] != 0 && path.contains(&0)).then(|| open(&path)) {
            Some(Ok(decoder)) => decoder,
            _ => {
                let path = PathBuf::from(env::var_os("APPDATA").ok_or(E_FAIL)?)
                    .join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
                open(&path)?
            }
        };
        let frame = decoder.GetFrame(0)?;
        let (mut source_width, mut source_height) = (0, 0);
        frame.GetSize(&mut source_width, &mut source_height)?;
        if source_width.min(source_height) == 0 || source_width.max(source_height) > i32::MAX as u32
        {
            return Err(E_FAIL.into());
        }
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let [x, y, w, h] = cover_crop([source_width, source_height], [width, height]);
        let clip = wic.CreateBitmapClipper()?;
        clip.Initialize(
            &converter,
            &WICRect {
                X: x as i32,
                Y: y as i32,
                Width: w as i32,
                Height: h as i32,
            },
        )?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&clip, width, height, WICBitmapInterpolationModeFant)?;
        let mut pixels = vec![0; width as usize * height as usize * 4];
        scaler.CopyPixels(ptr::null(), width * 4, &mut pixels)?;

        let thumb_scaler = wic.CreateBitmapScaler()?;
        thumb_scaler.Initialize(
            &clip,
            THUMB_WIDTH as u32,
            THUMB_HEIGHT as u32,
            WICBitmapInterpolationModeFant,
        )?;
        let mut thumb = [0; THUMB_WIDTH * THUMB_HEIGHT * 4];
        thumb_scaler.CopyPixels(ptr::null(), (THUMB_WIDTH * 4) as u32, &mut thumb)?;
        let chunks = thumb.as_chunks::<4>().0;
        let lumas = chunks.iter().map(bgra_luma).collect();
        let rgbs = chunks
            .iter()
            .map(|px| {
                [
                    f32::from(px[2]) / 255.0,
                    f32::from(px[1]) / 255.0,
                    f32::from(px[0]) / 255.0,
                ]
            })
            .collect();
        Ok((pixels, lumas, rgbs))
    }
}

fn bgra_luma(bgra: &[u8; 4]) -> f32 {
    (0.2126 * f32::from(bgra[2]) + 0.7152 * f32::from(bgra[1]) + 0.0722 * f32::from(bgra[0]))
        / 255.0
}

fn cover_crop([sw, sh]: [u32; 2], [tw, th]: [u32; 2]) -> [u32; 4] {
    let (sw, sh, tw, th) = (u64::from(sw), u64::from(sh), u64::from(tw), u64::from(th));
    let width = sw.min((sh * tw / th).max(1));
    let height = sh.min((sw * th / tw).max(1));
    [
        ((sw - width) / 2) as u32,
        ((sh - height) / 2) as u32,
        width as u32,
        height as u32,
    ]
}

fn monitor_uv([x, y]: [f64; 2], [left, top, right, bottom]: [i32; 4]) -> [f64; 2] {
    [
        (x - f64::from(left)) / f64::from(right.abs_diff(left).max(1)),
        (y - f64::from(top)) / f64::from(bottom.abs_diff(top).max(1)),
    ]
}

fn sane_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.max(0.0)
    } else {
        0.0
    }
}

fn advance_fade(progress: f32, live: bool, dt: f32) -> f32 {
    let direction = if live { 1.0 } else { -1.0 };
    (progress + direction * (sane_dt(dt) / FADE_SECONDS)).clamp(0.0, 1.0)
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_uv_preserves_pixel_centers_at_each_dpi() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let origin = [120.0 * scale, 80.0 * scale];
            let uv = monitor_uv([origin[0] + 0.5, origin[1] + 0.5], [0, 0, 1920, 1080]);
            assert_eq!(uv, [(origin[0] + 0.5) / 1920.0, (origin[1] + 0.5) / 1080.0]);
        }
        assert_eq!(
            monitor_uv([-1279.5, -239.5], [-1280, -240, 0, 784]),
            [0.5 / 1280.0, 0.5 / 1024.0]
        );
    }

    #[test]
    fn fade_clamps_and_reverses_without_a_jump() {
        let progress = advance_fade(0.0, true, FADE_SECONDS * 0.5);
        assert_eq!(smoothstep(progress), 0.5);
        assert_eq!(advance_fade(progress, false, 0.0), progress);
        assert_eq!(advance_fade(progress, true, 1.0), 1.0);
        assert_eq!(advance_fade(progress, false, 1.0), 0.0);
        assert_eq!(advance_fade(progress, false, f32::NAN), progress);
    }

    #[test]
    fn cover_fit_crops_the_long_axis_around_the_center() {
        assert_eq!(cover_crop([4000, 3000], [1920, 1080]), [0, 375, 4000, 2250]);
        assert_eq!(
            cover_crop([4000, 2000], [1080, 1920]),
            [1437, 0, 1125, 2000]
        );
        assert_eq!(cover_crop([1920, 1080], [3840, 2160]), [0, 0, 1920, 1080]);
        assert_eq!(cover_crop([1, 16], [100, 1]), [0, 7, 1, 1]);
    }

    #[test]
    fn regional_luminance_reflects_dark_live_pixels_and_detects_change() {
        let dark_buf = vec![18u8; 32 * 32 * 4];
        let bright_buf = vec![240u8; 32 * 32 * 4];
        let (dark_luma, dark_grid, dark_rgb, dark_fp) =
            bgra_region_stats(&dark_buf, 32, 32, [0, 0, 32, 32], [4, 4, 28, 28]);
        let (bright_luma, bright_grid, bright_rgb, bright_fp) =
            bgra_region_stats(&bright_buf, 32, 32, [0, 0, 32, 32], [4, 4, 28, 28]);
        assert!(
            dark_luma < 0.15
                && dark_grid.iter().all(|&v| v < 0.15)
                && dark_rgb.iter().all(|c| c[0] < 0.15),
            "dark screen must report low luminance: {dark_luma}"
        );
        assert!(
            bright_luma > 0.85
                && bright_grid.iter().all(|&v| v > 0.85)
                && bright_rgb.iter().all(|c| c[0] > 0.85),
            "bright screen must report high luminance: {bright_luma}"
        );
        assert_ne!(dark_fp, bright_fp);

        // Spatial 4x4 test: left half black (0), right half white (255).
        let mut split_buf = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..32 {
                let off = (y * 32 + x) * 4;
                let v = if x < 16 { 10u8 } else { 245u8 };
                split_buf[off..off + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let (_, split_grid, _, _) =
            bgra_region_stats(&split_buf, 32, 32, [0, 0, 32, 32], [0, 0, 32, 32]);
        for row in 0..4 {
            assert!(split_grid[row * 4] < 0.10);
            assert!(split_grid[row * 4 + 1] < 0.10);
            assert!(split_grid[row * 4 + 2] > 0.90);
            assert!(split_grid[row * 4 + 3] > 0.90);
        }
    }

    #[test]
    fn topmost_policy_never_exposes_wallpaper_fallback_when_capture_unavailable() {
        assert_eq!(resolve_wallpaper_srv(false, false, Some(42)), None);
        assert_eq!(resolve_wallpaper_srv(false, true, Some(42)), Some(42));
        assert_eq!(resolve_wallpaper_srv(true, false, Some(42)), Some(42));
    }

    #[test]
    fn dirty_rect_intersection_filters_unrelated_screen_regions() {
        let widget = [1400, 80, 1740, 380];
        let padded = expand_rect(widget, REGIONAL_PAD_PX + 8);
        assert!(rects_intersect([1500, 120, 1600, 220], padded));
        assert!(rects_intersect([1370, 50, 1410, 100], padded));
        assert!(!rects_intersect([0, 0, 600, 400], padded));
        assert!(!rects_intersect([1400, 500, 1740, 900], padded));
    }

    #[test]
    fn disabling_wallpaper_fallback_and_idle_release_resets_backdrop_state() {
        let mut backdrop = GpuBackdrop::new();
        backdrop.luma_copy_pending = true;
        backdrop.luminance = Some(0.18);
        backdrop.set_allow_wallpaper_fallback(false);
        assert!(backdrop.wallpapers.is_empty());
        backdrop.release_idle_resources();
        assert!(!backdrop.luma_copy_pending);
        assert!(backdrop.luma_staging.is_none());
        assert!(backdrop.luminance.is_none());
        assert!(backdrop.monitor.is_none());
    }

    #[test]
    fn effective_grid_luma_guards_mixed_high_contrast_desktop_while_keeping_bright_surfaces_light()
    {
        // Mixed high-contrast desktop wallpaper: ~40% pitch-black/dark-magenta left+right edges
        // + ~60% bright white anime hair center. Arithmetic mean (~0.56) would falsely flip to
        // dark ink, whereas lower-tertile-blended effective luma stays firmly dark-glass (< 0.45).
        let mixed_desktop = [
            0.03, 0.04, 0.04, 0.05, 0.14, 0.18, 0.20, 0.78, 0.82, 0.84, 0.85, 0.86, 0.88, 0.90,
            0.91, 0.92,
        ];
        let mixed = effective_grid_luma(mixed_desktop);
        assert!(
            mixed < 0.45,
            "mixed dark+bright desktop wallpaper must not trigger light-mode flip: {mixed}"
        );

        // Uniformly bright anime wallpaper with minor dark details (2/16 dark samples).
        let bright_wallpaper = [
            0.22, 0.28, 0.64, 0.66, 0.68, 0.70, 0.72, 0.74, 0.76, 0.78, 0.80, 0.82, 0.84, 0.85,
            0.86, 0.88,
        ];
        let bright = effective_grid_luma(bright_wallpaper);
        assert!(
            bright > 0.65,
            "bright wallpaper must immediately trigger dark-ink legibility: {bright}"
        );

        // White webpage with dark top icons/text (3/16 dark samples).
        let white_webpage = [
            0.12, 0.15, 0.18, 0.94, 0.95, 0.95, 0.96, 0.96, 0.97, 0.97, 0.98, 0.98, 0.98, 0.99,
            0.99, 1.00,
        ];
        let webpage = effective_grid_luma(white_webpage);
        assert!(
            webpage > 0.80,
            "white webpage must score high effective luma: {webpage}"
        );
    }

    #[test]
    fn poll_bumped_live_generation_survives_release_and_marks_pending_frame() {
        let mut backdrop = GpuBackdrop::new();
        assert_eq!(backdrop.live_generation(), 0);
        assert!(!backdrop.pending_live_frame);
        backdrop.bump_live_generation();
        assert_eq!(backdrop.live_generation(), 1);
        assert!(backdrop.pending_live_frame);
        backdrop.release_live();
        assert!(!backdrop.pending_live_frame);
        assert_eq!(backdrop.live_generation(), 1);
        backdrop.bump_live_generation();
        assert_eq!(backdrop.live_generation(), 2);
        assert!(backdrop.pending_live_frame);
    }

    #[test]
    fn backdrop_source_mode_switches_pure_wallpaper_and_respects_borderless_guard() {
        let mut backdrop = GpuBackdrop::new();
        assert!(!backdrop.is_pure_wallpaper_active());
        backdrop.set_source_mode(BackdropSourceMode::DesktopWallpaperOnly);
        assert!(backdrop.is_pure_wallpaper_active());
        assert!(backdrop.allow_wallpaper_fallback);

        // If borderless WGC is unsupported on a legacy OS build, fall back out of pure mode.
        backdrop.wgc_borderless_unsupported = true;
        assert!(!backdrop.is_pure_wallpaper_active());

        backdrop.wgc_borderless_unsupported = false;
        backdrop.set_source_mode(BackdropSourceMode::CompositedScreen);
        assert!(!backdrop.is_pure_wallpaper_active());
        assert!(!backdrop.allow_wallpaper_fallback);
    }

    #[test]
    fn virtual_desktop_progman_uv_maps_both_negative_and_positive_monitors() {
        let virtual_desktop = [-2560, 0, 1920, 1600];
        let sec_uv = monitor_uv([-1000.0, 200.0], virtual_desktop);
        assert!((sec_uv[0] - (1560.0 / 4480.0)).abs() < 1e-9);
        assert!((sec_uv[1] - (200.0 / 1600.0)).abs() < 1e-9);

        let pri_uv = monitor_uv([1520.0, 32.0], virtual_desktop);
        assert!((pri_uv[0] - (4080.0 / 4480.0)).abs() < 1e-9);
        assert!((pri_uv[1] - (32.0 / 1600.0)).abs() < 1e-9);
    }
}

#[cfg(test)]
#[test]
fn dirty_history_preserves_earlier_damage_and_detects_missing_frames() {
    let a = [0, 0, 40, 40];
    let b = [100, 100, 140, 140];
    // Use a nonzero baseline to exercise the overlap scan, bypassing first-use invalidation.
    let prev = 7;
    let mut history = VecDeque::from([(prev + 1, false, vec![b]), (prev + 2, false, vec![a])]);
    assert!(dirty_history_overlaps(&history, prev + 2, prev, b));
    assert!(!dirty_history_overlaps(&history, prev + 2, prev + 1, b));
    assert!(dirty_history_overlaps(&history, prev + 2, prev + 1, a));
    history.pop_front();
    assert!(dirty_history_overlaps(&history, prev + 2, prev, b));
}
