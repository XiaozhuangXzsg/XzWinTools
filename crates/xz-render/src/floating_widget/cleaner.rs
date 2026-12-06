use super::WORK_READY;
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::PostMessageW,
};
use xz_bridges::cleaner::{
    clean_temp_and_flush_dns, launch_elevated_deep_clean, resolve_safe_temp_dir, scan_temp_dir,
    TempCleanReport, TempScanStats,
};
use xz_core::{PluginCardSnapshot, PluginPermission, SpringChannel};

const BYTES_IN_MB: f32 = 1_048_576.;
const HOLD: Duration = Duration::from_millis(3200);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    Scan,
    Clean,
    Elevated,
}

enum Outcome {
    Scanned(TempScanStats),
    Cleaned(TempCleanReport, TempScanStats),
    Elevated,
}

fn perform(operation: Operation) -> Result<Outcome, String> {
    match operation {
        Operation::Scan => Ok(Outcome::Scanned(scan_temp_dir(&resolve_safe_temp_dir(
            None,
        )?))),
        Operation::Clean => {
            let report = clean_temp_and_flush_dns()?;
            let stats = scan_temp_dir(&report.target_dir);
            Ok(Outcome::Cleaned(report, stats))
        }
        Operation::Elevated => {
            launch_elevated_deep_clean(&resolve_safe_temp_dir(None)?)?;
            Ok(Outcome::Elevated)
        }
    }
}

pub(super) struct Cleaner {
    may_clean_temp: bool,
    may_flush_dns: bool,
    sender: Sender<Result<Outcome, String>>,
    results: Receiver<Result<Outcome, String>>,
    pending: Option<Operation>,
    started: Instant,
    done: Option<Instant>,
    volume: SpringChannel,
    freed: SpringChannel,
    dns_flushed: bool,
    clean_failed: bool,
    failed: bool,
    queued_clean: bool,
}

impl Cleaner {
    pub(super) fn new(plugin: &PluginCardSnapshot) -> Option<Self> {
        if plugin.manifest.surfaces.floating_widget.preset.as_deref() != Some("temp-dns-cleaner") {
            return None;
        }
        let may_clean_temp = plugin
            .manifest
            .permissions
            .contains(&PluginPermission::SystemCleanTemp);
        let may_flush_dns = plugin
            .manifest
            .permissions
            .contains(&PluginPermission::SystemFlushDns);
        let (sender, results) = mpsc::channel();
        Some(Self {
            may_clean_temp,
            may_flush_dns,
            sender,
            results,
            pending: None,
            started: Instant::now(),
            done: None,
            volume: SpringChannel::new(0.),
            freed: SpringChannel::new(0.),
            dns_flushed: false,
            clean_failed: false,
            failed: !may_clean_temp,
            queued_clean: false,
        })
    }

    pub(super) fn can_scan(&self) -> bool {
        self.may_clean_temp
    }

    pub(super) fn can_clean(&self) -> bool {
        self.may_clean_temp && self.may_flush_dns
    }

    pub(super) fn can_deep_clean(&self) -> bool {
        self.can_clean()
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn cleaning(&self) -> bool {
        self.pending == Some(Operation::Clean) || self.queued_clean
    }

    pub(super) fn scanning(&self) -> bool {
        self.pending == Some(Operation::Scan)
    }

    pub(super) fn start(&mut self, hwnd: HWND, operation: Operation) {
        if operation == Operation::Clean && self.scanning() && self.can_clean() {
            self.queued_clean = true;
            return;
        }
        if operation == Operation::Clean && !self.can_clean() {
            self.clean_failed = true;
            self.done = Some(Instant::now());
            return;
        }
        if self.busy()
            || !match operation {
                Operation::Scan => self.can_scan(),
                Operation::Clean => self.can_clean(),
                Operation::Elevated => self.can_deep_clean(),
            }
        {
            return;
        }
        let sender = self.sender.clone();
        // Raw HWND values can be posted to from a worker. The worker never owns the window.
        let address = hwnd.0.addr();
        if thread::Builder::new()
            .name("widget-cleaner".into())
            .spawn(move || {
                if sender.send(perform(operation)).is_ok() {
                    let hwnd = HWND(std::ptr::with_exposed_provenance_mut(address));
                    let _ = unsafe { PostMessageW(hwnd, WORK_READY, WPARAM(0), LPARAM(0)) };
                }
            })
            .is_err()
        {
            self.failed = true;
            if operation == Operation::Clean {
                self.clean_failed = true;
                self.done = Some(Instant::now());
            }
            return;
        }
        self.pending = Some(operation);
        self.started = Instant::now();
        if operation == Operation::Clean {
            self.done = None;
            self.freed = SpringChannel::new(0.);
            self.clean_failed = false;
        }
    }

    pub(super) fn receive(&mut self, hwnd: HWND) -> bool {
        let Ok(result) = self.results.try_recv() else {
            return false;
        };
        let operation = self.pending.take();
        match result {
            Ok(Outcome::Scanned(stats)) => {
                self.volume.target = stats.total_bytes as f32 / BYTES_IN_MB
            }
            Ok(Outcome::Cleaned(report, stats)) => {
                self.failed = !report.dns_flushed;
                self.dns_flushed = report.dns_flushed;
                self.freed.target = report.freed_bytes as f32 / BYTES_IN_MB;
                self.volume.target = stats.total_bytes as f32 / BYTES_IN_MB;
                self.done = Some(Instant::now());
            }
            Ok(Outcome::Elevated) => self.failed = false,
            Err(_) => {
                self.failed = true;
                if operation == Some(Operation::Clean) {
                    self.clean_failed = true;
                    self.done = Some(Instant::now());
                }
            }
        }
        if std::mem::take(&mut self.queued_clean) {
            self.start(hwnd, Operation::Clean);
        }
        true
    }

    pub(super) fn showing_readout(&self) -> bool {
        self.cleaning() || self.done.is_some()
    }

    pub(super) fn animated(&self) -> bool {
        self.showing_readout() || self.scanning() || self.volume.is_moving()
    }

    pub(super) fn step(&mut self, dt: f32, now: Instant) -> bool {
        let redraw = self.animated();
        if self.volume.is_moving() {
            self.volume.step_tuned(dt, 185., 0.88);
        }
        if self.freed.is_moving() {
            self.freed.step_tuned(dt, 140., 0.93);
        }
        if self
            .done
            .is_some_and(|when| now.duration_since(when) >= HOLD)
        {
            self.done = None;
        }
        redraw
    }

    pub(super) fn phase(&self, now: Instant) -> f32 {
        let elapsed = now
            .saturating_duration_since(self.done.unwrap_or(self.started))
            .as_secs_f32();
        if self.done.is_some() {
            elapsed / 1.05
        } else {
            (elapsed / 1.08).fract()
        }
    }

    pub(super) fn readout(&self) -> String {
        if self.cleaning() {
            "正在清理".into()
        } else if self.clean_failed {
            "清理失败".into()
        } else if !self.dns_flushed {
            format!("-{:.1} MB · DNS 失败", self.freed.value.max(0.))
        } else if self.freed.target < 0.05 {
            "已清爽 · DNS".into()
        } else {
            format!("-{:.1} MB · DNS", self.freed.value.max(0.))
        }
    }

    pub(super) fn success(&self) -> bool {
        self.dns_flushed && !self.clean_failed && !self.cleaning()
    }

    pub(super) fn warning(&self) -> bool {
        self.failed || self.volume.target > 500.
    }

    pub(super) fn storage_fraction(&self) -> f32 {
        (self.volume.value / 500.).clamp(0., 1.)
    }
}
