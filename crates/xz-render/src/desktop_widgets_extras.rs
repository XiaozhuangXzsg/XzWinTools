// Six new macOS 27 Liquid Glass Floating Widgets:
// 1. FocusTimer (`builtin.focus_timer`)
// 2. Storage (`builtin.storage`)
// 3. Countdown (`builtin.countdown`)
// 4. Clipboard (`builtin.clipboard`)
// 5. StickyNote (`builtin.sticky_note`)
// 6. AppLauncher (`builtin.app_launcher`)
// Plus native Win32 IME-friendly text dialogs (Todo add, Countdown add, Sticky Note edit).

const STICKY_NOTE_TINTS: [(u32, &str, &str); 5] = [
    (0xFDE68A, "奶油黄", "Cream"),
    (0x93C5FD, "天青蓝", "Sky"),
    (0x86EFAC, "薄荷绿", "Mint"),
    (0xF9A8D4, "樱花粉", "Blossom"),
    (0xCBD5E1, "纯透玻璃", "Clear Glass"),
];

const COUNTDOWN_ACCENTS: [u32; 4] = [0xEF4444, 0x1677FF, 0xF59E0B, 0x10B981];

pub(crate) fn default_launcher_shortcuts() -> Vec<xz_core::LauncherShortcut> {
    vec![
        xz_core::LauncherShortcut {
            name: "资源管理器".into(),
            target: "explorer.exe".into(),
        },
        xz_core::LauncherShortcut {
            name: "Edge".into(),
            target: "msedge.exe".into(),
        },
        xz_core::LauncherShortcut {
            name: "终端".into(),
            target: "wt.exe".into(),
        },
        xz_core::LauncherShortcut {
            name: "记事本".into(),
            target: "notepad.exe".into(),
        },
        xz_core::LauncherShortcut {
            name: "计算器".into(),
            target: "calc.exe".into(),
        },
        xz_core::LauncherShortcut {
            name: "任务管理器".into(),
            target: "taskmgr.exe".into(),
        },
        xz_core::LauncherShortcut {
            name: "系统设置".into(),
            target: "ms-settings:".into(),
        },
        xz_core::LauncherShortcut {
            name: "截图工具".into(),
            target: "ms-screenclip:".into(),
        },
    ]
}

impl DesktopWidgetState {
    fn step_focus_timer(&mut self) {
        if !self.focus_running {
            self.focus_last_tick = Instant::now();
            return;
        }
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.focus_last_tick)
            .as_secs_f32()
            .clamp(0.0, 2.0);
        self.focus_last_tick = now;
        if self.focus_remaining_secs > 0.0 {
            self.focus_remaining_secs = (self.focus_remaining_secs - dt).max(0.0);
            if self.focus_remaining_secs <= 0.0 {
                self.focus_running = false;
                let cfg = &self.app_cfg.notifications;
                let preset = match cfg.sound_preset {
                    xz_core::NotificationSoundPreset::AppleTritone => {
                        xz_bridges::sound::SoundPreset::AppleTritone
                    }
                    xz_core::NotificationSoundPreset::LiquidDroplet => {
                        xz_bridges::sound::SoundPreset::LiquidDroplet
                    }
                    xz_core::NotificationSoundPreset::SoftTap => {
                        xz_bridges::sound::SoundPreset::SoftTap
                    }
                    xz_core::NotificationSoundPreset::CustomWav => {
                        xz_bridges::sound::SoundPreset::CustomWav
                    }
                    xz_core::NotificationSoundPreset::Silent => {
                        xz_bridges::sound::SoundPreset::Silent
                    }
                };
                if cfg.sound_enabled {
                    xz_bridges::sound::play_notice_sound(
                        preset,
                        xz_bridges::sound::NoticeSoundKind::TimerDone,
                        true,
                        f32::from(cfg.sound_volume_percent) / 100.0,
                        &cfg.sound_custom_wav_path,
                    );
                }
                let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
                self.set_status(xz_core::tr(lang, "专注计时完成", "Focus session complete"));
            }
        }
    }

    /// 1. macOS 27 Focus Timer / Pomodoro Liquid Ring Widget (`builtin.focus_timer`)
    fn draw_focus_timer(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 16.0;
        let total = self.focus_total_secs.max(60.0);
        let rem = self.focus_remaining_secs.clamp(0.0, total);
        let frac = (rem / total).clamp(0.0, 1.0);
        let mins = (rem.ceil() as u32) / 60;
        let secs = (rem.ceil() as u32) % 60;

        // Top header row
        self.graphics.text_crisp(
            xz_core::tr(lang, "专注计时", "Focus Timer"),
            Rect::xywh(pad, 12.0, w - pad * 2.0 - 52.0, 18.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );

        let ring_r = ((w.min(h - 74.0)) * 0.36).clamp(32.0, 54.0);
        let cx = w * 0.5;
        let cy = 36.0 + ring_r + 6.0;
        let ring_col = if self.focus_running {
            color(0x22C55E, 0.96)
        } else if rem < total {
            color(0xF59E0B, 0.94)
        } else {
            p.accent
        };
        self.graphics.ring(
            (cx, cy),
            ring_r,
            frac,
            D2D1_COLOR_F {
                a: if p.light { 0.12 } else { 0.14 },
                ..p.ink
            },
            ring_col,
        );
        self.graphics.text_crisp(
            &format!("{mins:02}:{secs:02}"),
            Rect::xywh(cx - ring_r, cy - 16.0, ring_r * 2.0, 32.0),
            Font::BoldMono,
            p.ink,
            true,
            p.light,
        );
        self.graphics.text(
            if self.focus_running {
                xz_core::tr(lang, "点击暂停", "Tap to pause")
            } else {
                xz_core::tr(lang, "点击开始", "Tap to start")
            },
            Rect::xywh(cx - ring_r, cy + 12.0, ring_r * 2.0, 14.0),
            Font::MicroMono,
            p.muted,
            true,
        );
        self.hits.push(HitZone {
            rect: Rect::xywh(cx - ring_r, cy - ring_r, ring_r * 2.0, ring_r * 2.0),
            action: HitAction::FocusToggleRun,
        });

        // Bottom preset pills (5 / 15 / 25 / 45m) + pure-vector Reset (>=26dp HIG height)
        let presets: [u16; 4] = [5, 15, 25, 45];
        let btn_h = 26.0;
        let btn_y = h - 38.0;
        let reset_w = 34.0;
        let avail_w = (w - pad * 2.0 - reset_w - 6.0).max(112.0);
        let gap = 5.0;
        let pw = (avail_w - gap * 3.0) / 4.0;
        for (i, m) in presets.into_iter().enumerate() {
            let r = Rect::xywh(pad + i as f32 * (pw + gap), btn_y, pw, btn_h);
            let active = self.config.focus_minutes == m;
            let action = HitAction::FocusPreset(m);
            let alpha = self.button_surface_alpha(
                r,
                &action,
                if active { 0.24 } else { 0.10 },
                if active { 0.30 } else { 0.20 },
                0.36,
            );
            self.graphics.rounded(
                r,
                btn_h * 0.5,
                if active {
                    D2D1_COLOR_F { a: alpha, ..p.accent }
                } else {
                    D2D1_COLOR_F { a: alpha, ..p.ink }
                },
            );
            self.graphics.text(
                &format!("{m}m"),
                r,
                Font::MicroMono,
                if active { p.accent } else { p.ink },
                true,
            );
            self.hits.push(HitZone { rect: r, action });
        }
        let reset_r = Rect::xywh(w - pad - reset_w, btn_y, reset_w, btn_h);
        let reset_alpha =
            self.button_surface_alpha(reset_r, &HitAction::FocusReset, 0.11, 0.22, 0.32);
        self.graphics.rounded(
            reset_r,
            btn_h * 0.5,
            D2D1_COLOR_F {
                a: reset_alpha,
                ..p.ink
            },
        );
        self.graphics.symbol(
            Icon::Reset,
            reset_r.left + reset_w * 0.5,
            reset_r.top + btn_h * 0.5,
            self.button_icon_scale(&HitAction::FocusReset, 0.72),
            p.ink,
        );
        self.hits.push(HitZone {
            rect: reset_r,
            action: HitAction::FocusReset,
        });

        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// 2. macOS 27 Storage / Disk Volumes Widget (`builtin.storage`)
    fn draw_storage(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 16.0;
        let total_gb: f32 = self.disk_volumes.iter().map(|d| d.total_gb).sum();
        let free_gb: f32 = self.disk_volumes.iter().map(|d| d.free_gb).sum();
        self.graphics.text_crisp(
            xz_core::tr(lang, "磁盘存储", "Storage"),
            Rect::xywh(pad, 12.0, 110.0, 20.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
        self.graphics.text_right(
            &format!(
                "{} {:.0} GB",
                xz_core::tr(lang, "可用", "Free"),
                free_gb
            ),
            Rect::xywh(w - pad - 130.0, 14.0, 130.0, 16.0),
            Font::MicroMono,
            p.muted,
        );

        let list_top = 40.0;
        let body = Rect::xywh(pad, list_top, w - pad * 2.0, (h - list_top - 12.0).max(40.0));
        if self.disk_volumes.is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(lang, "正在读取磁盘分区…", "Reading disk volumes..."),
                body,
                Font::Small,
                p.muted,
                true,
                p.light,
            );
            self.draw_hover_corner_controls(w, p, hover_t);
            return;
        }
        let row_h = 40.0;
        let max_scroll =
            ((self.disk_volumes.len() as f32 * row_h) - (body.bottom - body.top)).max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let track_bg = D2D1_COLOR_F {
            a: if p.light { 0.13 } else { 0.12 },
            ..p.ink
        };
        let volumes = self.disk_volumes.clone();
        self.graphics.with_clip(body, || {
            for (idx, vol) in volumes.iter().enumerate() {
                let y = body.top + idx as f32 * row_h - self.scroll;
                if y + row_h < body.top || y > body.bottom {
                    continue;
                }
                let row = Rect::xywh(body.left, y, body.right - body.left, row_h - 4.0);
                let hov = self
                    .pointer
                    .is_some_and(|(px, py)| body.contains(px, py) && row.contains(px, py));
                if hov {
                    self.graphics.rounded(
                        row,
                        10.0,
                        D2D1_COLOR_F {
                            a: if p.light { 0.08 } else { 0.09 },
                            ..p.ink
                        },
                    );
                }
                let bar_col = if vol.used_percent >= 90.0 {
                    color(0xEF4444, 0.96)
                } else if vol.used_percent >= 75.0 {
                    color(0xF59E0B, 0.94)
                } else {
                    color(0x3B82F6, 0.94)
                };
                let title = if vol.label.eq_ignore_ascii_case(vol.mount_point.trim_end_matches('\\')) {
                    format!(
                        "{} ({})",
                        vol.mount_point.trim_end_matches('\\'),
                        if vol.is_removable { "USB" } else { "SSD" }
                    )
                } else {
                    format!("{}  {}", vol.mount_point.trim_end_matches('\\'), vol.label)
                };
                self.graphics.text_crisp(
                    &truncate_label(&title, 18),
                    Rect::xywh(row.left + 6.0, y + 3.0, (row.right - row.left) * 0.56, 17.0),
                    Font::Small,
                    p.ink,
                    false,
                    p.light,
                );
                self.graphics.text_right(
                    &format!("{:.0}/{:.0}G · {:.0}%", vol.used_gb, vol.total_gb, vol.used_percent),
                    Rect::xywh(row.right - 134.0, y + 4.0, 128.0, 15.0),
                    Font::MicroMono,
                    if vol.used_percent >= 85.0 { bar_col } else { p.muted },
                );
                let bar_x = row.left + 6.0;
                let bar_w = (row.right - row.left - 12.0).max(40.0);
                let bar_y = y + 25.0;
                self.graphics
                    .rounded(Rect::xywh(bar_x, bar_y, bar_w, 5.0), 2.5, track_bg);
                let fill_w = (bar_w * (vol.used_percent / 100.0)).clamp(4.0, bar_w);
                self.graphics
                    .rounded(Rect::xywh(bar_x, bar_y, fill_w, 5.0), 2.5, bar_col);
                if let Some(hit_r) = intersect_rect(row, body) {
                    self.hits.push(HitZone {
                        rect: hit_r,
                        action: HitAction::StorageOpenDrive(vol.mount_point.clone()),
                    });
                }
            }
        });
        let _ = total_gb;
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// 3. macOS 27 Countdown / Upcoming Events Widget (`builtin.countdown`)
    fn draw_countdown(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 15.0;
        let now = current_clock_datetime(&self.app_cfg.personalization.clock);

        self.graphics.text_crisp(
            xz_core::tr(lang, "倒数日 · 日程", "Countdown"),
            Rect::xywh(pad, 12.0, w - pad * 2.0 - 66.0, 20.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
        let add_r = Rect::xywh(w - pad - 56.0, 11.0, 56.0, 21.0);
        let add_hov = self.pointer.is_some_and(|(px, py)| add_r.contains(px, py));
        self.graphics.rounded(
            add_r,
            10.5,
            D2D1_COLOR_F {
                a: if add_hov { 0.28 } else { 0.16 },
                ..p.accent
            },
        );
        self.graphics.text(
            xz_core::tr(lang, "+ 添加", "+ Add"),
            add_r,
            Font::Small,
            p.ink,
            true,
        );
        self.hits.push(HitZone {
            rect: add_r,
            action: HitAction::CountdownAdd,
        });

        let body = Rect::xywh(pad, 40.0, w - pad * 2.0, (h - 52.0).max(40.0));
        if self.countdowns.is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(
                    lang,
                    "暂无倒数日 · 点击「+ 添加」记录重要日期\n将自动同步至时钟日历红球标注",
                    "No countdowns · Click + Add\nSyncs with Calendar red-ball dates",
                ),
                body,
                Font::Small,
                p.muted,
                true,
                p.light,
            );
            return;
        }

        let row_h = 46.0;
        let max_scroll =
            ((self.countdowns.len() as f32 * row_h) - (body.bottom - body.top)).max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let items = self.countdowns.clone();
        self.graphics.with_clip(body, || {
            for (idx, ev) in items.iter().enumerate() {
                let y = body.top + idx as f32 * row_h - self.scroll;
                if y + row_h < body.top || y > body.bottom {
                    continue;
                }
                let row = Rect::xywh(body.left, y, body.right - body.left, row_h - 5.0);
                let hov = self
                    .pointer
                    .is_some_and(|(px, py)| body.contains(px, py) && row.contains(px, py));
                self.graphics.rounded(
                    row,
                    12.0,
                    D2D1_COLOR_F {
                        a: if hov { 0.14 } else if p.light { 0.06 } else { 0.08 },
                        ..p.ink
                    },
                );
                let bar_col = color(ev.accent_hex, 0.94);
                self.graphics
                    .rounded(Rect::xywh(row.left + 8.0, row.top + 8.0, 3.5, row.bottom - row.top - 16.0), 1.8, bar_col);

                let days = xz_core::days_until_ymd(now.year, now.month, now.day, &ev.target_date);
                let (day_num, day_sub) = match days {
                    Some(0) => ("0".to_owned(), xz_core::tr(lang, "就是今天", "Today").to_owned()),
                    Some(d) if d > 0 => (
                        format!("{d}"),
                        xz_core::tr(lang, "天后", "days left").to_owned(),
                    ),
                    Some(d) => (
                        format!("{}", d.abs()),
                        xz_core::tr(lang, "天前", "days ago").to_owned(),
                    ),
                    None => ("--".to_owned(), String::new()),
                };

                let del_w = if hov { 22.0 } else { 0.0 };
                let right_w = 68.0;
                self.graphics.text_crisp(
                    &truncate_label(&ev.title, 15),
                    Rect::xywh(
                        row.left + 18.0,
                        row.top + 4.0,
                        (row.right - row.left - 24.0 - right_w - del_w).max(50.0),
                        19.0,
                    ),
                    Font::Ui,
                    p.ink,
                    false,
                    p.light,
                );
                self.graphics.text(
                    &ev.target_date,
                    Rect::xywh(row.left + 18.0, row.top + 23.0, 108.0, 14.0),
                    Font::MicroMono,
                    p.muted,
                    false,
                );
                self.graphics.text_right(
                    &day_num,
                    Rect::xywh(row.right - right_w - del_w - 6.0, row.top + 3.0, right_w, 20.0),
                    Font::BoldMono,
                    bar_col,
                );
                self.graphics.text_right(
                    &day_sub,
                    Rect::xywh(row.right - right_w - del_w - 6.0, row.top + 23.0, right_w, 14.0),
                    Font::MicroMono,
                    p.muted,
                );
                if hov {
                    let del_r = Rect::xywh(row.right - 22.0, row.top + 10.0, 18.0, 20.0);
                    self.graphics.text("×", del_r, Font::Small, p.muted, true);
                    if let Some(hit_del) = intersect_rect(del_r, body) {
                        self.hits.push(HitZone {
                            rect: hit_del,
                            action: HitAction::CountdownDelete(ev.id.clone()),
                        });
                    }
                }
            }
        });
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// 4. macOS 27 Clipboard Capsule Widget (`builtin.clipboard`)
    fn draw_clipboard_widget(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 15.0;
        let total_cnt = self.shared_clipboard.pinned.len() + self.shared_clipboard.entries.len();
        self.graphics.text_crisp(
            &format!("{}  ·  {total_cnt}", xz_core::tr(lang, "剪贴板", "Clipboard")),
            Rect::xywh(pad, 12.0, w - pad * 2.0 - 58.0, 20.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
        if !self.shared_clipboard.entries.is_empty() {
            let clr_r = Rect::xywh(w - pad - 48.0, 11.0, 48.0, 20.0);
            let clr_hov = self.pointer.is_some_and(|(px, py)| clr_r.contains(px, py));
            self.graphics.rounded(
                clr_r,
                10.0,
                D2D1_COLOR_F {
                    a: if clr_hov { 0.20 } else { 0.10 },
                    ..p.ink
                },
            );
            self.graphics.text(
                xz_core::tr(lang, "清空", "Clear"),
                clr_r,
                Font::MicroMono,
                p.muted,
                true,
            );
            self.hits.push(HitZone {
                rect: clr_r,
                action: HitAction::ClipboardClear,
            });
        }

        let body = Rect::xywh(pad, 38.0, w - pad * 2.0, (h - 50.0).max(40.0));
        let mut combined: Vec<(xz_core::ClipboardEntry, bool)> = Vec::new();
        for item in &self.shared_clipboard.pinned {
            combined.push((item.clone(), true));
        }
        for item in &self.shared_clipboard.entries {
            if !self.shared_clipboard.pinned.iter().any(|p_item| p_item.id == item.id) {
                combined.push((item.clone(), false));
            }
        }
        if combined.is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(lang, "复制任意文本即自动归档至剪贴板胶囊", "Copy any text to archive here"),
                body,
                Font::Small,
                p.muted,
                true,
                p.light,
            );
            return;
        }

        let row_h = 40.0;
        let max_scroll = ((combined.len() as f32 * row_h) - (body.bottom - body.top)).max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        let fade_top = if self.scroll > 2.0 { 16.0 } else { 0.0 };
        let fade_bot = if max_scroll - self.scroll > 2.0 { 18.0 } else { 0.0 };
        self.graphics.with_vertical_fade_clip(body, fade_top, fade_bot, || {
            for (idx, (entry, is_pinned)) in combined.iter().enumerate() {
                let y = body.top + idx as f32 * row_h - self.scroll;
                if y + row_h < body.top || y > body.bottom {
                    continue;
                }
                let row = Rect::xywh(body.left, y, body.right - body.left, row_h - 4.0);
                let hov = self
                    .pointer
                    .is_some_and(|(px, py)| body.contains(px, py) && row.contains(px, py));
                self.graphics.rounded(
                    row,
                    10.0,
                    if *is_pinned {
                        D2D1_COLOR_F { a: 0.14, ..p.accent }
                    } else {
                        D2D1_COLOR_F {
                            a: if hov { 0.14 } else if p.light { 0.06 } else { 0.08 },
                            ..p.ink
                        }
                    },
                );
                let one_line = entry
                    .text
                    .replace(['\r', '\n', '\t'], " ")
                    .trim()
                    .to_owned();
                let pin_r = Rect::xywh(row.right - 26.0, row.top + 8.0, 20.0, 20.0);
                let copy_r = Rect::xywh(row.left, row.top, (row.right - row.left - 28.0).max(40.0), row.bottom - row.top);
                self.graphics.text_crisp(
                    &truncate_label(&one_line, 26),
                    Rect::xywh(row.left + 9.0, row.top + 4.0, (copy_r.right - copy_r.left - 12.0).max(40.0), 18.0),
                    Font::Small,
                    p.ink,
                    false,
                    p.light,
                );
                let meta = if xz_core::detect_otp_code(&entry.text).is_some() {
                    format!("OTP · {}", truncate_label(&entry.source_app, 14))
                } else {
                    truncate_label(&entry.source_app, 18)
                };
                self.graphics.text(
                    &meta,
                    Rect::xywh(row.left + 9.0, row.top + 21.0, (copy_r.right - copy_r.left - 12.0).max(40.0), 13.0),
                    Font::MicroMono,
                    p.muted,
                    false,
                );
                self.graphics.symbol(
                    Icon::Pin,
                    (pin_r.left + pin_r.right) * 0.5,
                    (pin_r.top + pin_r.bottom) * 0.5,
                    0.66,
                    if *is_pinned { p.accent } else { p.muted },
                );
                if let Some(hit_copy) = intersect_rect(copy_r, body) {
                    self.hits.push(HitZone {
                        rect: hit_copy,
                        action: HitAction::ClipboardCopy(entry.text.clone()),
                    });
                }
                if let Some(hit_pin) = intersect_rect(pin_r, body) {
                    self.hits.push(HitZone {
                        rect: hit_pin,
                        action: HitAction::ClipboardTogglePin(entry.id.clone()),
                    });
                }
            }
        });
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// 5. macOS 27 Liquid Glass Sticky Note Widget (`builtin.sticky_note`)
    fn draw_sticky_note(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 15.0;
        let color_idx = usize::from(self.config.note_color_index) % STICKY_NOTE_TINTS.len();
        let (tint_rgb, _, _) = STICKY_NOTE_TINTS[color_idx];
        if color_idx != 4 {
            self.graphics.rounded(
                Rect::xywh(4.0, 4.0, w - 8.0, h - 8.0),
                20.0,
                color(tint_rgb, if p.light { 0.24 } else { 0.16 }),
            );
        }

        let title = if self.sticky_note.title.trim().is_empty() {
            xz_core::tr(lang, "液态便签", "Sticky Note")
        } else {
            self.sticky_note.title.as_str()
        };
        self.graphics.text_crisp(
            title,
            Rect::xywh(pad, 12.0, w - pad * 2.0 - 78.0, 20.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );

        let col_r = Rect::xywh(w - pad - 72.0, 11.0, 22.0, 20.0);
        self.graphics.rounded(col_r, 10.0, p.well);
        self.graphics.fill_circle(
            (col_r.left + col_r.right) * 0.5,
            (col_r.top + col_r.bottom) * 0.5,
            4.8,
            color(tint_rgb, 0.96),
        );
        self.hits.push(HitZone {
            rect: col_r,
            action: HitAction::StickyNoteCycleColor,
        });

        let edit_r = Rect::xywh(w - pad - 46.0, 11.0, 46.0, 20.0);
        let edit_hov = self.pointer.is_some_and(|(px, py)| edit_r.contains(px, py));
        self.graphics.rounded(
            edit_r,
            10.0,
            D2D1_COLOR_F {
                a: if edit_hov { 0.24 } else { 0.14 },
                ..p.ink
            },
        );
        self.graphics.text(
            xz_core::tr(lang, "编辑", "Edit"),
            edit_r,
            Font::MicroMono,
            p.ink,
            true,
        );
        self.hits.push(HitZone {
            rect: edit_r,
            action: HitAction::StickyNoteEdit,
        });

        let body = Rect::xywh(pad, 38.0, w - pad * 2.0, (h - 52.0).max(40.0));
        if self.sticky_note.content.trim().is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(lang, "点击右上「编辑」或双击输入便签内容…", "Click Edit or double-click to write..."),
                body,
                Font::Small,
                p.muted,
                true,
                p.light,
            );
            self.draw_hover_corner_controls(w, p, hover_t);
            return;
        }
        let lines: Vec<&str> = self.sticky_note.content.lines().collect();
        let line_h = 21.0;
        let max_scroll = ((lines.len() as f32 * line_h) - (body.bottom - body.top)).max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        self.scroll = self.scroll_spring.value.clamp(0.0, max_scroll);
        self.graphics.with_clip(body, || {
            for (idx, line) in lines.iter().enumerate() {
                let y = body.top + idx as f32 * line_h - self.scroll;
                if y + line_h < body.top || y > body.bottom {
                    continue;
                }
                self.graphics.text_crisp(
                    line,
                    Rect::xywh(body.left, y, body.right - body.left, line_h),
                    Font::Small,
                    p.ink,
                    false,
                    p.light,
                );
            }
        });
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// 6. macOS 27 Quick App Launcher Deck (`builtin.app_launcher`)
    fn draw_app_launcher(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        if self.config.launcher_items.is_empty() {
            self.config.launcher_items = default_launcher_shortcuts();
        }
        let pad = 14.0;
        self.graphics.text_crisp(
            xz_core::tr(lang, "快捷启动台", "App Launcher"),
            Rect::xywh(pad, 10.0, w - pad * 2.0 - 60.0, 18.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );

        let body = Rect::xywh(pad, 34.0, w - pad * 2.0, (h - 46.0).max(48.0));
        let cols = if w >= 310.0 { 4 } else { 2 };
        let gap = 8.0;
        let cell_w = ((body.right - body.left) - gap * (cols - 1) as f32) / cols as f32;
        let cell_h = 68.0;
        let items = self.config.launcher_items.clone();
        for (idx, item) in items.iter().enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let x = body.left + col as f32 * (cell_w + gap);
            let y = body.top + row as f32 * (cell_h + gap);
            if y + cell_h > body.bottom + 8.0 {
                break;
            }
            let cell = Rect::xywh(x, y, cell_w, cell_h);
            let hov = self.pointer.is_some_and(|(px, py)| cell.contains(px, py));
            self.graphics.rounded(
                cell,
                14.0,
                D2D1_COLOR_F {
                    a: if hov { 0.20 } else if p.light { 0.07 } else { 0.09 },
                    ..p.ink
                },
            );
            if hov {
                self.graphics.border_width(
                    cell,
                    14.0,
                    0.8,
                    D2D1_COLOR_F {
                        a: if p.light { 0.30 } else { 0.18 },
                        ..color(0xFFFFFF, 1.0)
                    },
                );
            }
            let icon_s = 34.0;
            let lift = if hov { -1.5 } else { 0.0 };
            let icon_r = Rect::xywh(x + (cell_w - icon_s) * 0.5, y + 7.0 + lift, icon_s, icon_s);
            let drawn = self.graphics.draw_cached_icon(&item.target, icon_r, 9.0)
                || self.graphics.draw_launcher_vector_icon(&item.target, icon_r, p.light);
            if !drawn {
                let accent_hex = COUNTDOWN_ACCENTS[idx % COUNTDOWN_ACCENTS.len()];
                self.graphics
                    .rounded(icon_r, 9.5, color(accent_hex, 0.28));
                self.graphics
                    .border_width(icon_r, 9.5, 0.8, color(accent_hex, 0.45));
                let badge: String = item.name.chars().take(2).collect();
                self.graphics.text(
                    &badge,
                    icon_r,
                    Font::Small,
                    color(accent_hex, 1.0),
                    true,
                );
            }
            self.graphics.text_crisp(
                &truncate_label(&item.name, 7),
                Rect::xywh(x + 2.0, y + 45.0, cell_w - 4.0, 18.0),
                Font::MicroMono,
                p.ink,
                true,
                p.light,
            );
            self.hits.push(HitZone {
                rect: cell,
                action: HitAction::LauncherOpen(item.target.clone()),
            });
        }
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    fn open_native_text_input_dialog(
        &self,
        title_str: &str,
        hint_str: &str,
        initial: &str,
        multiline: bool,
    ) -> Option<String> {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let dark_mode = self.config.theme != WidgetTheme::LiquidGlassLight;
        let pal_rgb = if dark_mode {
            self.wallpaper_palette.brand_dark_rgb
        } else {
            self.wallpaper_palette.brand_light_rgb
        };
        let accent_rgb = if pal_rgb != 0 { pal_rgb } else { 0x3B82F6 };
        crate::liuli_dialog::show_liuli_text_dialog(
            self.hwnd,
            crate::liuli_dialog::TextDialogSpec {
                title: title_str,
                hint: hint_str,
                initial,
                placeholder: hint_str,
                confirm_label: xz_core::tr(lang, "确定", "OK"),
                cancel_label: xz_core::tr(lang, "取消", "Cancel"),
                multiline,
                masked: false,
                dark_mode,
                accent_rgb,
            },
        )
    }
}
