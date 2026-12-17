// QQ Music-aligned Desktop Lyrics Floating Widget (`builtin.desktop_lyrics`):
// - Full transparent borderless mode (Alpha = 0) or toggleable Liquid Glass pill
// - 8-direction high-contrast dark stroke + drop shadow for crisp visibility over any video/game
// - Smooth Karaoke progressive left-to-right sweep fill via Direct2D clip rect
// - 5 QQ/Apple color presets, single/dual line + translation, font size 18-44dp, offset +/-500ms
// - Hover-revealed floating mini toolbar (auto-hides on leave & completely hidden when locked)
// - Mouse click-through lock (`WS_EX_TRANSPARENT`) + Global Hotkey `Ctrl+Alt+L` unlock!

const HOTKEY_LYRICS_LOCK: i32 = 0x585A; // 'XZ'
const MOD_ALT_FLAG: u32 = 0x0001;
const MOD_CONTROL_FLAG: u32 = 0x0002;
const VK_L_CODE: u32 = 0x4C;
const WM_HOTKEY_MSG: u32 = 0x0312;
const WM_LYRICS_MIDDLE_UNLOCK: u32 = WM_APP + 61;

static LYRICS_LOCKED_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static LYRICS_HOOK_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LYRICS_HOOK: Mutex<Option<(u32, std::thread::JoinHandle<()>)>> = Mutex::new(None);

unsafe extern "system" fn lyrics_mbutton_hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && wp.0 as u32 == WM_MBUTTONDOWN {
        let raw_hwnd = LYRICS_LOCKED_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw_hwnd != 0 && !lp.0.eq(&0) {
            let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let target = HWND(raw_hwnd as *mut std::ffi::c_void);
            let mut wr = RECT::default();
            if GetWindowRect(target, &mut wr).is_ok()
                && info.pt.x >= wr.left
                && info.pt.x <= wr.right
                && info.pt.y >= wr.top
                && info.pt.y <= wr.bottom
            {
                let _ = PostMessageW(target, WM_LYRICS_MIDDLE_UNLOCK, WPARAM(0), LPARAM(0));
                // Swallow only this middle-click so underlying apps don't trigger auto-scroll.
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wp, lp)
}

fn ensure_lyrics_middle_unlock_hook(hwnd: HWND, enable: bool) {
    use std::sync::atomic::Ordering::SeqCst;

    // Serialize stop/join and restart so a new generation cannot clear an old stop request.
    let mut slot = LYRICS_HOOK.lock().unwrap_or_else(|err| err.into_inner());
    let owner = hwnd.0 as isize;
    if !enable {
        if LYRICS_LOCKED_HWND.load(SeqCst) != owner {
            return;
        }
        LYRICS_LOCKED_HWND.store(0, SeqCst);
        LYRICS_HOOK_STOP.store(true, SeqCst);
        if let Some((tid, worker)) = slot.take() {
            if !worker.is_finished() {
                let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
            }
            let _ = worker.join();
        }
        return;
    }

    LYRICS_LOCKED_HWND.store(owner, SeqCst);
    if slot
        .as_ref()
        .is_some_and(|(_, worker)| !worker.is_finished())
    {
        return;
    }
    LYRICS_HOOK_STOP.store(false, SeqCst);
    let (ready, started) = mpsc::sync_channel(1);
    let worker = std::thread::Builder::new()
        .name("xz-lyrics-mbutton-hook".into())
        .spawn(move || unsafe {
            let mut msg = MSG::default();
            // Peek creates the queue before the thread ID becomes visible to the owner.
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let Ok(hook) = SetWindowsHookExW(
                WH_MOUSE_LL,
                Some(lyrics_mbutton_hook_proc),
                HINSTANCE::default(),
                0,
            ) else {
                return;
            };
            let tid = windows::Win32::System::Threading::GetCurrentThreadId();
            if ready.send(tid).is_ok() {
                while !LYRICS_HOOK_STOP.load(SeqCst) {
                    if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                        break;
                    }
                }
            }
            let _ = UnhookWindowsHookEx(hook);
        });
    if let Ok(worker) = worker {
        if let Ok(tid) = started.recv() {
            *slot = Some((tid, worker));
            return;
        }
        let _ = worker.join();
    }
    *slot = None;
    LYRICS_LOCKED_HWND.store(0, SeqCst);
}

/// (Active karaoke fill RGB, upcoming base RGB, preset label CN, preset label EN)
const LYRIC_COLOR_PRESETS: [(u32, u32, &str, &str); 5] = [
    (0x22C55E, 0xF8FAFC, "翡翠绿", "Emerald"),
    (0x38BDF8, 0xF8FAFC, "晴空蓝", "Sky Blue"),
    (0xFBBF24, 0xFFFBEB, "暖阳金", "Warm Gold"),
    (0xF472B6, 0xFDF2F8, "樱花粉", "Sakura"),
    (0xFFFFFF, 0xCBD5E1, "极简纯白", "Pure White"),
];

pub(crate) fn compute_karaoke_progress(
    lines: &[xz_core::LyricLine],
    active_idx: usize,
    pos_ms: u64,
) -> f32 {
    let Some(cur) = lines.get(active_idx) else {
        return 1.0;
    };
    let start = cur.time_ms;
    let end = lines
        .get(active_idx + 1)
        .map(|n| n.time_ms)
        .unwrap_or_else(|| start.saturating_add(4500));
    let span = end.saturating_sub(start).clamp(600, 12_000);
    let elapsed = pos_ms.saturating_sub(start);
    (elapsed as f32 / span as f32).clamp(0.0, 1.0)
}

impl DesktopWidgetState {
    fn sync_lyrics_click_through(&mut self) {
        if self.kind != BuiltinWidgetKind::DesktopLyrics {
            return;
        }
        let locked = self.app_cfg.personalization.desktop_lyrics_locked;
        if locked != self.lyrics_locked_applied {
            unsafe {
                let mut ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                if locked {
                    ex |= WS_EX_TRANSPARENT.0;
                } else {
                    ex &= !WS_EX_TRANSPARENT.0;
                }
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex as i32);
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND::default(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
                );
            }
            self.lyrics_locked_applied = locked;
            ensure_lyrics_middle_unlock_hook(self.hwnd, locked);
            if locked {
                self.pointer = None;
                self.hover_spring.target = 0.0;
            }
        }
    }

    fn toggle_lyrics_middle_lock(&mut self) {
        if self.kind != BuiltinWidgetKind::DesktopLyrics {
            return;
        }
        let next = !self.app_cfg.personalization.desktop_lyrics_locked;
        self.mutate_lyrics_pref(|p| p.desktop_lyrics_locked = next);
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        self.set_status(if next {
            xz_core::tr(
                lang,
                "已中键锁定穿透 · 再次中键还原",
                "Locked click-through · Middle-click here to unlock",
            )
        } else {
            xz_core::tr(lang, "已还原桌面歌词交互", "Desktop lyrics unlocked")
        });
    }

    fn register_lyrics_hotkey(&mut self) {
        if self.kind != BuiltinWidgetKind::DesktopLyrics || self.lyrics_hotkey_registered {
            return;
        }
        #[link(name = "user32")]
        extern "system" {
            fn RegisterHotKey(hwnd: HWND, id: i32, fsmodifiers: u32, vk: u32) -> i32;
        }
        let ok = unsafe {
            RegisterHotKey(
                self.hwnd,
                HOTKEY_LYRICS_LOCK,
                MOD_CONTROL_FLAG | MOD_ALT_FLAG,
                VK_L_CODE,
            ) != 0
        };
        self.lyrics_hotkey_registered = ok;
    }

    fn unregister_lyrics_hotkey(&mut self) {
        ensure_lyrics_middle_unlock_hook(self.hwnd, false);
        if !self.lyrics_hotkey_registered {
            return;
        }
        #[link(name = "user32")]
        extern "system" {
            fn UnregisterHotKey(hwnd: HWND, id: i32) -> i32;
        }
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_LYRICS_LOCK);
        }
        self.lyrics_hotkey_registered = false;
    }

    fn mutate_lyrics_pref(&mut self, mutate: impl FnOnce(&mut xz_core::PersonalizationConfig)) {
        if let Ok(latest) = xz_core::update_config(|cfg| {
            mutate(&mut cfg.personalization);
        }) {
            self.app_cfg = latest;
        }
        let _ = crate::RenderWakeup::ReloadConfig.post();
        self.sync_lyrics_click_through();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_stroked_lyric_text(
        &self,
        text: &str,
        rect: Rect,
        font: Font,
        scale: f32,
        fill: D2D1_COLOR_F,
        transparent_bg: bool,
        light_glass: bool,
    ) {
        if transparent_bg {
            // Crisp 8-direction outline + deep grounding drop shadow (QQ Music legibility over video/white)
            let outline = color(0x05080F, (fill.a * 0.88).clamp(0.0, 0.92));
            let drop_shadow = color(0x000000, (fill.a * 0.62).clamp(0.0, 0.70));
            for (dx, dy) in [
                (-1.2_f32, 0.0_f32),
                (1.2, 0.0),
                (0.0, -1.2),
                (0.0, 1.2),
                (-0.9, -0.9),
                (0.9, -0.9),
                (-0.9, 0.9),
                (0.9, 0.9),
            ] {
                let r = Rect {
                    left: rect.left + dx,
                    top: rect.top + dy,
                    right: rect.right + dx,
                    bottom: rect.bottom + dy,
                };
                self.graphics
                    .text_scaled(text, r, font, outline, true, scale);
            }
            let sh = Rect {
                left: rect.left,
                top: rect.top + 2.2,
                right: rect.right,
                bottom: rect.bottom + 2.2,
            };
            self.graphics
                .text_scaled(text, sh, font, drop_shadow, true, scale);
            self.graphics
                .text_scaled(text, rect, font, fill, true, scale);
        } else {
            self.graphics
                .text_scaled_crisp(text, rect, font, fill, true, scale, light_glass);
        }
    }

    fn draw_desktop_lyrics(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let gp = &self.app_cfg.personalization;
        let transparent_bg = gp.desktop_lyrics_transparent;
        let locked = gp.desktop_lyrics_locked;
        let karaoke = gp.desktop_lyrics_karaoke;
        let dual_line = gp.desktop_lyrics_dual_line;
        let show_trans = gp.show_lyric_translation;
        let font_scale = (gp.desktop_lyrics_font_size / 22.0).clamp(0.80, 2.0);
        let preset_idx = usize::from(gp.desktop_lyrics_color_preset) % LYRIC_COLOR_PRESETS.len();
        let (active_rgb, base_rgb, _, _) = LYRIC_COLOR_PRESETS[preset_idx];

        // Check live Bilibili / YouTube CC subtitles first (expires after 8.5s of inactivity).
        let now_ms = unix_time_ms();
        let cc_active = self.app_cfg.browser_cc.enabled
            && self.browser_cc.active
            && !self.browser_cc.text.trim().is_empty()
            && now_ms.saturating_sub(self.browser_cc.updated_ms) <= 8_500;

        let (main_line, next_line, playing, line_progress, has_synced, cc_badge) = if cc_active {
            let badge = if self.browser_cc.source.is_empty() {
                "CC".to_owned()
            } else {
                format!("CC · {}", self.browser_cc.source)
            };
            (
                self.browser_cc.text.clone(),
                if dual_line {
                    self.browser_cc.secondary.clone()
                } else {
                    String::new()
                },
                true,
                1.0_f32,
                false,
                Some(badge),
            )
        } else {
            let (m, n, pl, pr, sy) = self
                .runtime
                .as_ref()
                .and_then(|rt| rt.lock().ok())
                .map(|s| {
                    let (t, a) = xz_core::clean_media_metadata(
                        &s.media.title,
                        &s.media.artist,
                        &s.media.source_app,
                    );
                    let key = track_key(&t, &a);
                    if s.lyrics.status == LyricsStatus::Synced && s.lyrics.track_key == key {
                        let ms = s.interpolated_position_ms(
                            Instant::now(),
                            s.config.personalization.lyric_offset_ms,
                        );
                        if let Some(idx) = active_lyric_index(&s.lyrics.lines, ms) {
                            let cur = s.lyrics.lines[idx].text.clone();
                            let sub = if dual_line {
                                if show_trans {
                                    s.lyrics.lines[idx].translation.clone()
                                } else {
                                    None
                                }
                                .or_else(|| s.lyrics.lines.get(idx + 1).map(|l| l.text.clone()))
                                .unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let prog = compute_karaoke_progress(&s.lyrics.lines, idx, ms);
                            return (cur, sub, s.media.is_playing, prog, true);
                        }
                    }
                    let fallback = if t.is_empty() {
                        xz_core::tr(
                            lang,
                            "XzIsland 桌面歌词 · 等待播放音乐或 B站/YouTube CC 字幕",
                            "XzIsland Lyrics · Waiting for Music or CC",
                        )
                        .to_owned()
                    } else if a.is_empty() {
                        t
                    } else {
                        format!("{t} - {a}")
                    };
                    (fallback, String::new(), s.media.is_playing, 1.0, false)
                })
                .unwrap_or_else(|| {
                    (
                        xz_core::tr(lang, "XzIsland 桌面歌词", "XzIsland Lyrics").to_owned(),
                        String::new(),
                        false,
                        1.0,
                        false,
                    )
                });
            (m, n, pl, pr, sy, None)
        };

        // Subtle translucent hover frame ONLY when unlocked + hovered in transparent mode so user can drag/resize cleanly
        let show_toolbar = !locked && hover_t > 0.05;
        let toolbar_h = if show_toolbar { 30.0 } else { 0.0 };
        if transparent_bg && show_toolbar {
            self.graphics.rounded(
                Rect::xywh(2.0, 2.0, w - 4.0, h - 4.0),
                16.0,
                color(0x0B101A, (0.34 * hover_t).clamp(0.0, 0.36)),
            );
            self.graphics.border(
                Rect::xywh(2.0, 2.0, w - 4.0, h - 4.0),
                16.0,
                color(0xFFFFFF, (0.18 * hover_t).clamp(0.0, 0.20)),
                false,
            );
        }

        // Hover-revealed QQ Music floating mini control bar + optional CC source badge
        if show_toolbar {
            self.draw_lyrics_hover_toolbar(
                w,
                hover_t,
                playing,
                dual_line,
                show_trans,
                transparent_bg,
                active_rgb,
                cc_badge.as_deref(),
            );
        }

        let content_top = if show_toolbar { toolbar_h + 2.0 } else { 4.0 };
        let content_h = (h - content_top - 4.0).max(32.0);
        let main_rect = if next_line.is_empty() {
            Rect::xywh(16.0, content_top, w - 32.0, content_h)
        } else {
            Rect::xywh(16.0, content_top, w - 32.0, content_h * 0.58)
        };

        let base_col = if transparent_bg {
            color(base_rgb, 0.94)
        } else {
            p.ink
        };
        let active_col = color(active_rgb, 1.0);

        if karaoke && has_synced {
            // 1. Draw full base line with crisp dark stroke
            self.draw_stroked_lyric_text(
                &main_line,
                main_rect,
                Font::LyricHero,
                font_scale,
                base_col,
                transparent_bg,
                p.light,
            );
            // 2. Sweep active karaoke highlight across estimated text width centered inside main_rect
            let chars_est = main_line.chars().count().max(1) as f32;
            let char_px = 18.0 * font_scale;
            let est_w = (chars_est * char_px).min(main_rect.right - main_rect.left);
            let text_left = (main_rect.left + main_rect.right - est_w) * 0.5;
            let sweep_w = (est_w * line_progress).clamp(0.0, est_w);
            if sweep_w > 1.0 {
                let clip_r = Rect::xywh(
                    text_left,
                    main_rect.top - 4.0,
                    sweep_w,
                    (main_rect.bottom - main_rect.top) + 8.0,
                );
                self.graphics.with_clip(clip_r, || {
                    self.graphics.text_scaled(
                        &main_line,
                        main_rect,
                        Font::LyricHero,
                        active_col,
                        true,
                        font_scale,
                    );
                });
            }
        } else {
            self.draw_stroked_lyric_text(
                &main_line,
                main_rect,
                Font::LyricHero,
                font_scale,
                if has_synced { active_col } else { base_col },
                transparent_bg,
                p.light,
            );
        }

        if !next_line.is_empty() {
            let sub_rect = Rect::xywh(
                18.0,
                content_top + content_h * 0.56,
                w - 36.0,
                content_h * 0.42,
            );
            let sub_col = if transparent_bg {
                color(0xE2E8F0, 0.90)
            } else {
                p.muted
            };
            self.draw_stroked_lyric_text(
                &next_line,
                sub_rect,
                Font::Ui,
                (font_scale * 0.78).clamp(0.85, 1.35),
                sub_col,
                transparent_bg,
                p.light,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_lyrics_hover_toolbar(
        &mut self,
        w: f32,
        hover_t: f32,
        playing: bool,
        dual_line: bool,
        show_trans: bool,
        transparent_bg: bool,
        active_rgb: u32,
        cc_badge: Option<&str>,
    ) {
        if let Some(badge) = cc_badge {
            let bw = (badge.chars().count() as f32 * 7.2 + 14.0).clamp(42.0, 108.0);
            let br = Rect::xywh(8.0, 6.0, bw, 20.0);
            self.graphics
                .rounded(br, 10.0, color(0x2563EB, (0.78 * hover_t).clamp(0.0, 0.85)));
            self.graphics.text(
                badge,
                br,
                Font::MicroMono,
                color(0xFFFFFF, hover_t.clamp(0.0, 1.0)),
                true,
            );
        }
        let buttons: Vec<(&str, f32, HitAction, bool)> = vec![
            ("⏮", 24.0, HitAction::MediaPrev, false),
            (
                if playing { "⏸" } else { "▶" },
                26.0,
                HitAction::MediaPlayPause,
                false,
            ),
            ("⏭", 24.0, HitAction::MediaNext, false),
            ("A-", 26.0, HitAction::LyricsFontStep(-2.0), false),
            ("A+", 26.0, HitAction::LyricsFontStep(2.0), false),
            ("-0.5s", 38.0, HitAction::LyricsOffsetStep(-500), false),
            ("+0.5s", 38.0, HitAction::LyricsOffsetStep(500), false),
            (
                if dual_line { "双" } else { "单" },
                24.0,
                HitAction::LyricsToggleDual,
                dual_line,
            ),
            ("译", 24.0, HitAction::LyricsToggleTrans, show_trans),
            (
                if transparent_bg { "透" } else { "玻" },
                24.0,
                HitAction::LyricsToggleTransparent,
                transparent_bg,
            ),
            ("色", 24.0, HitAction::LyricsCycleColor, true),
            ("锁", 24.0, HitAction::LyricsToggleLock, false),
            ("×", 24.0, HitAction::LyricsClose, false),
        ];
        let gap = 4.0;
        let total_w: f32 = buttons.iter().map(|b| b.1).sum::<f32>()
            + gap * (buttons.len().saturating_sub(1)) as f32;
        let pill_w = (total_w + 14.0).min(w - 12.0);
        let pill_x = ((w - pill_w) * 0.5).max(6.0);
        let pill_r = Rect::xywh(pill_x, 5.0, pill_w, 24.0);
        self.graphics.rounded(
            pill_r,
            12.0,
            color(0x0B101A, (0.76 * hover_t).clamp(0.0, 0.80)),
        );
        self.graphics.border(
            pill_r,
            12.0,
            color(0xFFFFFF, (0.16 * hover_t).clamp(0.0, 0.18)),
            false,
        );

        let mut x = pill_x + 7.0;
        for (idx, (label, bw, action, active)) in buttons.into_iter().enumerate() {
            if x + bw > pill_r.right - 4.0 {
                break;
            }
            let r = Rect::xywh(x, 7.0, bw, 20.0);
            let hov = self.pointer.is_some_and(|(px, py)| r.contains(px, py));
            if hov || active {
                let bg = if matches!(action, HitAction::LyricsCycleColor) {
                    color(active_rgb, (0.36 * hover_t).clamp(0.0, 0.42))
                } else if active {
                    color(0x3B82F6, (0.34 * hover_t).clamp(0.0, 0.38))
                } else {
                    color(0xFFFFFF, (0.18 * hover_t).clamp(0.0, 0.22))
                };
                self.graphics.rounded(r, 7.0, bg);
            }
            let ink = if matches!(action, HitAction::LyricsCycleColor) {
                color(active_rgb, hover_t.clamp(0.0, 1.0))
            } else {
                color(0xF8FAFC, (0.94 * hover_t).clamp(0.0, 0.96))
            };
            if idx < 3 {
                self.graphics.playback_icon(
                    idx,
                    playing,
                    (r.left + r.right) * 0.5,
                    (r.top + r.bottom) * 0.5,
                    0.66,
                    ink,
                );
            } else {
                self.graphics.text(label, r, Font::MicroMono, ink, true);
            }
            self.hits.push(HitZone { rect: r, action });
            x += bw + gap;
        }
    }
}
