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
const PULSE: Duration = Duration::from_millis(1800);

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
    stats: Option<TempScanStats>,
    status: String,
    failed: bool,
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
            stats: None,
            status: if may_clean_temp {
                "DNS 尚未刷新"
            } else {
                "缺少 TEMP 清理权限"
            }
            .into(),
            failed: !may_clean_temp,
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
        self.pending == Some(Operation::Clean)
    }

    pub(super) fn scanning(&self) -> bool {
        self.pending == Some(Operation::Scan)
    }

    pub(super) fn start(&mut self, hwnd: HWND, operation: Operation) {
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
        if let Err(error) = thread::Builder::new()
            .name("widget-cleaner".into())
            .spawn(move || {
                if sender.send(perform(operation)).is_ok() {
                    let hwnd = HWND(std::ptr::with_exposed_provenance_mut(address));
                    let _ = unsafe { PostMessageW(hwnd, WORK_READY, WPARAM(0), LPARAM(0)) };
                }
            })
        {
            self.status = format!("无法启动清理任务 · {error}");
            self.failed = true;
            return;
        }
        self.pending = Some(operation);
        self.started = Instant::now();
        if operation == Operation::Clean {
            self.done = None;
            self.volume.target = 0.;
        }
    }

    pub(super) fn receive(&mut self) -> bool {
        let Ok(result) = self.results.try_recv() else {
            return false;
        };
        self.pending = None;
        match result {
            Ok(Outcome::Scanned(stats)) => self.set_stats(stats),
            Ok(Outcome::Cleaned(report, stats)) => {
                self.failed = !report.dns_flushed;
                self.status = format!(
                    "{} · 释放 {:.1} MB{}",
                    if report.dns_flushed {
                        "DNS 已刷新"
                    } else {
                        "DNS 刷新失败"
                    },
                    report.freed_bytes as f64 / f64::from(BYTES_IN_MB),
                    if report.skipped_locked > 0 {
                        format!(" · 跳过 {} 项", report.skipped_locked)
                    } else {
                        String::new()
                    }
                );
                self.done = Some(Instant::now());
                self.set_stats(stats);
            }
            Ok(Outcome::Elevated) => {
                self.failed = false;
                self.status = "已启动深度清理 · 可重新扫描查看结果".into();
            }
            Err(error) => {
                self.failed = true;
                self.status = error;
                let volume = self.stats.as_ref().map_or(0, |stats| stats.total_bytes);
                self.volume.target = volume as f32 / BYTES_IN_MB;
            }
        }
        true
    }

    fn set_stats(&mut self, stats: TempScanStats) {
        self.volume.target = stats.total_bytes as f32 / BYTES_IN_MB;
        self.stats = Some(stats);
    }

    pub(super) fn animated(&self) -> bool {
        self.cleaning() || self.done.is_some() || self.volume.is_moving()
    }

    pub(super) fn step(&mut self, dt: f32) -> bool {
        let moved = self.volume.is_moving();
        if moved {
            self.volume.step_tuned(dt, 185., 0.88);
        }
        let pulsing = self.done.is_some();
        if self.done.is_some_and(|when| when.elapsed() >= PULSE) {
            self.done = None;
        }
        moved || pulsing || self.cleaning()
    }

    pub(super) fn pulse(&self, now: Instant) -> f32 {
        self.done.map_or(0., |when| {
            (1. - now.saturating_duration_since(when).as_secs_f32() / PULSE.as_secs_f32())
                .clamp(0., 1.)
                .powf(1.7)
        })
    }

    pub(super) fn phase(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.started).as_secs_f32() / 1.08).fract()
    }

    pub(super) fn volume_text(&self) -> String {
        if self.stats.is_some() || self.cleaning() {
            format!("{:.1}", self.volume.value.max(0.))
        } else {
            "—".into()
        }
    }

    pub(super) fn count_text(&self) -> String {
        if self.scanning() && self.stats.is_none() {
            return "正在扫描".into();
        }
        self.stats.as_ref().map_or_else(
            || "文件数未知".into(),
            |stats| format!("{} 个文件", stats.file_count),
        )
    }

    pub(super) fn status(&self) -> &str {
        match self.pending {
            Some(Operation::Clean) => "正在清理 TEMP 并刷新 DNS",
            Some(Operation::Elevated) => "正在请求系统授权",
            _ => &self.status,
        }
    }

    pub(super) fn warning(&self) -> bool {
        self.failed || self.over_limit()
    }

    pub(super) fn over_limit(&self) -> bool {
        self.volume.target > 500. && !self.cleaning()
    }
}
