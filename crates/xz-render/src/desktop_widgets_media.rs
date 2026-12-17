// Apple HIG / macOS 27 Music & Now Playing Floating Widget (`builtin.mini_media`):
// - Three balanced adaptive morphologies: 2x2 Square (196x196), 4x2 Wide (372x116), 4x4 Large (356x336).
// - Concentric inner corner radii (card 24dp - pad 14dp = 10dp; 4x4 large art = 12dp).
// - Pure vector icons (>=26dp hit targets), unified pressed states, interactive scrub bar with
//   hover thumb & timestamp preview, inline 4x4 volume slider, glass volume HUD on wheel, and
//   graceful empty-media state. Double-clicking empty card space cycles the 3 morphologies.

const MEDIA_SLEEP_PRESETS: [u32; 3] = [15, 30, 60];
const MEDIA_CARD_OUTER_RADIUS: f32 = 24.0;

fn format_mm_ss(sec: f64) -> String {
    let total = sec.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

pub(crate) fn media_concentric_radius(outer_r: f32, pad: f32) -> f32 {
    (outer_r - pad).clamp(8.0, 14.0)
}

pub(crate) fn media_scrub_fraction(pointer_x: f32, bar: Rect) -> f32 {
    ((pointer_x - bar.left) / (bar.right - bar.left).max(1.0)).clamp(0.0, 1.0)
}

impl DesktopWidgetState {
    fn resolve_media_tier(&self, w: f32, h: f32) -> u8 {
        match self.config.media_layout_tier {
            1 => 1,
            2 => 2,
            3 => 3,
            _ => {
                if self.config.compact_style || (w <= 248.0 && h >= 142.0) {
                    1
                } else if h >= 210.0 && w >= 260.0 {
                    3
                } else {
                    2
                }
            }
        }
    }

    fn apply_media_tier_size(&mut self, tier: u8) -> Result<()> {
        self.config.media_layout_tier = tier.min(3);
        self.config.compact_style = tier == 1;
        if self.kind == BuiltinWidgetKind::MiniMedia {
            self.size_dp = match tier {
                1 => (196.0, 196.0),
                3 => (356.0, 336.0),
                _ => (372.0, 116.0),
            };
            self.size_spring_w.target = self.size_dp.0;
            self.size_spring_h.target = self.size_dp.1;
            self.sync_window_rect()?;
        }
        self.persist();
        Ok(())
    }

    fn refresh_media_outputs(&mut self) {
        if let Ok(list) = xz_bridges::audio_devices::enumerate_audio_outputs() {
            self.media_outputs = list;
        }
    }

    fn draw_media_artwork_slot(
        &mut self,
        art_r: Rect,
        radius: f32,
        has_media: bool,
        p: Palette,
        album_accent: D2D1_COLOR_F,
    ) {
        if has_media {
            self.graphics.album_clean(art_r, radius, p.well);
        } else {
            self.graphics.rounded(
                art_r,
                radius,
                D2D1_COLOR_F {
                    a: if p.light { 0.08 } else { 0.12 },
                    ..p.ink
                },
            );
            self.graphics.border_width(
                art_r,
                radius,
                0.9,
                D2D1_COLOR_F {
                    a: if p.light { 0.12 } else { 0.16 },
                    ..p.ink
                },
            );
            let cx = (art_r.left + art_r.right) * 0.5;
            let cy = (art_r.top + art_r.bottom) * 0.5;
            let sc = ((art_r.right - art_r.left) / 64.0).clamp(0.85, 1.35);
            self.graphics.symbol(
                Icon::MusicNote,
                cx,
                cy,
                sc * 1.15,
                D2D1_COLOR_F {
                    a: 0.78,
                    ..album_accent
                },
            );
        }
        self.hits.push(HitZone {
            rect: art_r,
            action: HitAction::MediaActivateSource,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_media_scrub_bar(
        &mut self,
        bar: Rect,
        hit_pad_y: f32,
        pos_frac: f32,
        dur_sec: f64,
        p: Palette,
        album_accent: D2D1_COLOR_F,
        show_preview_bubble: bool,
    ) -> Option<f64> {
        let hit_rect = Rect::xywh(
            bar.left,
            bar.top - hit_pad_y,
            bar.right - bar.left,
            (bar.bottom - bar.top) + hit_pad_y * 2.0,
        );
        self.media_scrub_rect = Some(bar);

        let hovered = self.pointer.is_some_and(|(px, py)| hit_rect.contains(px, py));
        let dragging = self.media_scrub_frac.is_some();
        let active = hovered || dragging;

        let hover_frac = self.media_scrub_frac.or_else(|| {
            if hovered {
                self.pointer.map(|(px, _)| media_scrub_fraction(px, bar))
            } else {
                None
            }
        });
        let display_frac = self.media_scrub_frac.unwrap_or(pos_frac).clamp(0.0, 1.0);

        let base_h = bar.bottom - bar.top;
        let track_h = if active { base_h + 1.8 } else { base_h };
        let cy = (bar.top + bar.bottom) * 0.5;
        let track = Rect::xywh(bar.left, cy - track_h * 0.5, bar.right - bar.left, track_h);

        self.graphics.rounded(
            track,
            track_h * 0.5,
            D2D1_COLOR_F {
                a: if p.light { 0.15 } else { 0.18 },
                ..p.ink
            },
        );
        let fill_w = ((track.right - track.left) * display_frac).max(0.0);
        if fill_w > 0.5 {
            self.graphics.rounded(
                Rect::xywh(track.left, track.top, fill_w, track_h),
                track_h * 0.5,
                album_accent,
            );
        }

        if active {
            let knob_frac = if dragging {
                display_frac
            } else {
                hover_frac.unwrap_or(display_frac)
            };
            let knob_x = track.left + (track.right - track.left) * knob_frac;
            let knob_r = if dragging { 5.4 } else { 4.5 };
            self.graphics
                .fill_circle(knob_x, cy, knob_r + 1.1, color(0x000000, 0.24));
            self.graphics
                .fill_circle(knob_x, cy, knob_r, color(0xFFFFFF, 0.98));

            if show_preview_bubble && dur_sec > 1.0 {
                let preview_sec = f64::from(knob_frac) * dur_sec;
                let lbl = format_mm_ss(preview_sec);
                let bw = 44.0;
                let bh = 18.0;
                let bx = (knob_x - bw * 0.5).clamp(bar.left, (bar.right - bw).max(bar.left));
                let by = track.top - bh - 6.0;
                let bubble = Rect::xywh(bx, by, bw, bh);
                self.graphics.rounded(
                    bubble,
                    9.0,
                    color(
                        if p.light { 0xF8FAFC } else { 0x0E1522 },
                        if p.light { 0.90 } else { 0.84 },
                    ),
                );
                self.graphics.border_width(
                    bubble,
                    9.0,
                    0.8,
                    D2D1_COLOR_F {
                        a: 0.20,
                        ..p.ink
                    },
                );
                self.graphics
                    .text_crisp(&lbl, bubble, Font::MicroMono, p.ink, true, p.light);
            }
        }

        let frac = self
            .pointer
            .map(|(px, _)| media_scrub_fraction(px, bar))
            .unwrap_or(display_frac);
        self.hits.push(HitZone {
            rect: hit_rect,
            action: HitAction::MediaSeek(frac),
        });

        if dur_sec > 1.0 {
            hover_frac.map(|f| f64::from(f) * dur_sec)
        } else {
            None
        }
    }

    fn draw_media_volume_hud(&self, w: f32, h: f32, p: Palette) {
        let Some((vol_pct, muted, until)) = self.media_vol_hud else {
            return;
        };
        let now = Instant::now();
        if now >= until {
            return;
        }
        let rem_ms = until.saturating_duration_since(now).as_millis() as f32;
        let alpha = (rem_ms / 350.0).clamp(0.0, 1.0);
        if alpha <= 0.02 {
            return;
        }
        let hud_w = (w - 28.0).clamp(124.0, 178.0);
        let hud_h = 30.0;
        let hud_y = if h < 132.0 {
            (h - hud_h) * 0.5
        } else {
            28.0
        };
        let hud = Rect::xywh((w - hud_w) * 0.5, hud_y, hud_w, hud_h);
        self.graphics.rounded(
            hud,
            hud_h * 0.5,
            color(
                if p.light { 0xF8FAFC } else { 0x0E1524 },
                (if p.light { 0.88 } else { 0.82 }) * alpha,
            ),
        );
        self.graphics.border_width(
            hud,
            hud_h * 0.5,
            0.9,
            D2D1_COLOR_F {
                a: 0.22 * alpha,
                ..p.ink
            },
        );
        let cy = (hud.top + hud.bottom) * 0.5;
        let icon = if muted || vol_pct == 0 {
            Icon::VolumeMuted
        } else {
            Icon::Volume
        };
        self.graphics.symbol(
            icon,
            hud.left + 16.0,
            cy,
            0.72,
            D2D1_COLOR_F {
                a: p.ink.a * alpha,
                ..p.ink
            },
        );
        let track_left = hud.left + 30.0;
        let track_right = hud.right - 38.0;
        let track_w = (track_right - track_left).max(24.0);
        let track = Rect::xywh(track_left, cy - 2.2, track_w, 4.4);
        self.graphics.rounded(
            track,
            2.2,
            D2D1_COLOR_F {
                a: 0.18 * alpha,
                ..p.ink
            },
        );
        let fill_frac = if muted {
            0.0
        } else {
            f32::from(vol_pct) / 100.0
        };
        if fill_frac > 0.005 {
            self.graphics.rounded(
                Rect::xywh(track.left, track.top, track_w * fill_frac, 4.4),
                2.2,
                D2D1_COLOR_F {
                    a: 0.95 * alpha,
                    ..p.accent
                },
            );
        }
        let label = if muted {
            "0%".to_owned()
        } else {
            format!("{vol_pct}%")
        };
        self.graphics.text_right(
            &label,
            Rect::xywh(track_right + 2.0, hud.top + 7.0, 30.0, 16.0),
            Font::MicroMono,
            D2D1_COLOR_F {
                a: p.ink.a * alpha,
                ..p.ink
            },
        );
    }

    fn draw_mini_media(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let now = Instant::now();
        let (
            has_media,
            title,
            artist,
            source_app,
            active_lyric,
            active_trans,
            lyrics_window,
            playing,
            pos_sec,
            dur_sec,
            sessions_len,
            session_idx,
            spectrum,
            spectrum_active,
            vol_pct,
            muted,
            sleep_rem,
        ) = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.lock().ok())
            .map(|s| {
                let (t, a) = xz_core::clean_media_metadata(
                    &s.media.title,
                    &s.media.artist,
                    &s.media.source_app,
                );
                let has_active = !t.trim().is_empty() || !a.trim().is_empty() || s.media.is_playing;
                let key = track_key(&t, &a);
                let mut cur_line: Option<String> = None;
                let mut cur_trans: Option<String> = None;
                let mut window_lines: Vec<(String, Option<String>, bool)> = Vec::new();
                if s.lyrics.status == LyricsStatus::Synced && s.lyrics.track_key == key {
                    let ms =
                        s.interpolated_position_ms(now, s.config.personalization.lyric_offset_ms);
                    if let Some(idx) = active_lyric_index(&s.lyrics.lines, ms) {
                        cur_line = Some(s.lyrics.lines[idx].text.clone());
                        if s.config.personalization.show_lyric_translation {
                            cur_trans = s.lyrics.lines[idx].translation.clone();
                        }
                        let start = idx.saturating_sub(1);
                        let end = (idx + 3).min(s.lyrics.lines.len());
                        for i in start..end {
                            let tr_txt = if s.config.personalization.show_lyric_translation {
                                s.lyrics.lines[i].translation.clone()
                            } else {
                                None
                            };
                            window_lines.push((s.lyrics.lines[i].text.clone(), tr_txt, i == idx));
                        }
                    }
                }
                let interp_pos = if s.media.is_playing {
                    (s.interpolated_position_ms(now, 0) as f64 / 1000.0)
                        .clamp(0.0, s.media.duration_sec.max(0.0))
                } else {
                    s.media.position_sec.max(0.0)
                };
                (
                    has_active,
                    if t.is_empty() {
                        xz_core::tr(lang, "等待媒体播放", "Ready to Play").to_owned()
                    } else {
                        t
                    },
                    if a.is_empty() {
                        xz_core::tr(lang, "播放音乐或视频即可联动", "Start playing audio").to_owned()
                    } else {
                        a
                    },
                    s.media.source_app.clone(),
                    cur_line,
                    cur_trans,
                    window_lines,
                    s.media.is_playing,
                    interp_pos,
                    s.media.duration_sec.max(0.0),
                    s.media_sessions.len(),
                    s.active_media_session,
                    s.audio_spectrum,
                    s.audio_spectrum_active,
                    s.system.volume_percent,
                    s.system.muted,
                    s.sleep_timer_remaining_sec,
                )
            })
            .unwrap_or_else(|| {
                (
                    false,
                    xz_core::tr(lang, "等待媒体播放", "Ready to Play").to_owned(),
                    xz_core::tr(lang, "播放音乐或视频即可联动", "Start playing audio").to_owned(),
                    String::new(),
                    None,
                    None,
                    Vec::new(),
                    false,
                    0.0,
                    0.0,
                    0,
                    0,
                    [0.0; 6],
                    false,
                    50,
                    false,
                    None,
                )
            });

        let pos_frac = if dur_sec > 0.5 {
            (pos_sec / dur_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let subtitle = active_lyric.clone().unwrap_or_else(|| artist.clone());
        let album_rgb = self.graphics.active_media_rgb();
        let album_accent = color(album_rgb, 0.96);
        if playing {
            self.media_phase = (self.media_phase + 0.08) % std::f32::consts::TAU;
        }

        let tier = self.resolve_media_tier(w, h);
        if self.media_audio_menu_open {
            self.draw_media_audio_output_drawer(w, h, p, lang, vol_pct, muted);
            self.draw_hover_corner_controls(w, p, hover_t);
            return;
        }

        match tier {
            1 => self.draw_media_square_2x2(
                w,
                h,
                p,
                hover_t,
                has_media,
                &title,
                &subtitle,
                playing,
                dur_sec,
                pos_frac,
                album_accent,
                spectrum,
                spectrum_active,
            ),
            3 => self.draw_media_large_4x4(
                w,
                h,
                p,
                hover_t,
                lang,
                has_media,
                &title,
                &artist,
                &source_app,
                active_trans.as_deref(),
                &lyrics_window,
                playing,
                pos_sec,
                dur_sec,
                pos_frac,
                sessions_len,
                session_idx,
                album_rgb,
                album_accent,
                spectrum,
                spectrum_active,
                vol_pct,
                muted,
                sleep_rem,
            ),
            _ => self.draw_media_wide_4x2(
                w,
                h,
                p,
                hover_t,
                has_media,
                &title,
                &subtitle,
                &source_app,
                playing,
                pos_sec,
                dur_sec,
                pos_frac,
                sessions_len,
                album_accent,
                spectrum,
                spectrum_active,
            ),
        }

        self.draw_media_volume_hud(w, h, p);
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_media_square_2x2(
        &mut self,
        w: f32,
        h: f32,
        p: Palette,
        _hover_t: f32,
        has_media: bool,
        title: &str,
        subtitle: &str,
        playing: bool,
        dur_sec: f64,
        pos_frac: f32,
        album_accent: D2D1_COLOR_F,
        spectrum: [f32; 6],
        spectrum_active: bool,
    ) {
        let pad = 14.0;
        let art_r_corner = media_concentric_radius(MEDIA_CARD_OUTER_RADIUS, pad);
        let art_s = (w * 0.34).clamp(56.0, 68.0);
        let art_r = Rect::xywh(pad, pad, art_s, art_s);
        self.draw_media_artwork_slot(art_r, art_r_corner, has_media, p, album_accent);

        // Single clean top-right 28x28 Audio Output route button (completely clear of top-center pill)
        let badge_r = Rect::xywh(w - pad - 28.0, pad, 28.0, 28.0);
        let badge_alpha = self.button_surface_alpha(
            badge_r,
            &HitAction::MediaToggleOutputs,
            if p.light { 0.11 } else { 0.14 },
            0.24,
            0.34,
        );
        self.graphics.rounded(
            badge_r,
            14.0,
            D2D1_COLOR_F {
                a: badge_alpha,
                ..p.ink
            },
        );
        self.graphics.symbol(
            Icon::AudioRoute,
            badge_r.left + 14.0,
            badge_r.top + 14.0,
            self.button_icon_scale(&HitAction::MediaToggleOutputs, 0.74),
            p.ink,
        );
        self.hits.push(HitZone {
            rect: badge_r,
            action: HitAction::MediaToggleOutputs,
        });

        // Subtle 3-bar live spectrum tucked neatly beneath the top-right badge (no crowding)
        if playing {
            let sx = badge_r.left + 6.0;
            let base_y = art_r.bottom - 2.0;
            for (i, &band) in spectrum.iter().enumerate().take(3) {
                let amp = if spectrum_active {
                    band.clamp(0.14, 1.0)
                } else {
                    (0.30 + 0.56 * (self.media_phase * 2.1 + i as f32 * 1.1).sin().abs())
                        .clamp(0.15, 1.0)
                };
                let bh = (3.5 + amp * 11.5).clamp(3.5, 15.0);
                self.graphics.rounded(
                    Rect::xywh(sx + i as f32 * 6.0, base_y - bh, 3.2, bh),
                    1.6,
                    album_accent,
                );
            }
        }

        let title_r = Rect::xywh(pad, pad + art_s + 10.0, w - pad * 2.0, 21.0);
        self.graphics
            .text_crisp(title, title_r, Font::Ui, p.ink, false, p.light);
        self.hits.push(HitZone {
            rect: title_r,
            action: HitAction::MediaActivateSource,
        });
        self.graphics.text_crisp(
            subtitle,
            Rect::xywh(pad, pad + art_s + 31.0, w - pad * 2.0, 17.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );

        // Interactive scrub bar with hover thumb & timestamp preview
        let bar = Rect::xywh(pad, h - 49.0, w - pad * 2.0, 3.4);
        let _ = self.draw_media_scrub_bar(bar, 6.0, pos_frac, dur_sec, p, album_accent, true);

        // Bottom 3 transport buttons (>=28dp targets, emphasized center Play/Pause capsule)
        let cy = h - 23.0;
        let span = (w - pad * 2.0).max(108.0);
        let step = span / 3.0;
        for (i, action) in [
            HitAction::MediaPrev,
            HitAction::MediaPlayPause,
            HitAction::MediaNext,
        ]
        .into_iter()
        .enumerate()
        {
            let cx = pad + step * (i as f32 + 0.5);
            let bw = if i == 1 { 38.0 } else { 30.0 };
            let bh = 30.0;
            let r = Rect::xywh(cx - bw * 0.5, cy - bh * 0.5, bw, bh);
            let alpha = self.button_surface_alpha(
                r,
                &action,
                if i == 1 { 0.14 } else { 0.0 },
                0.24,
                0.34,
            );
            if alpha > 0.005 {
                self.graphics.rounded(
                    r,
                    bh * 0.5,
                    D2D1_COLOR_F {
                        a: alpha,
                        ..p.ink
                    },
                );
            }
            let sc = self.button_icon_scale(&action, if i == 1 { 0.94 } else { 0.84 });
            self.graphics.playback_icon(i, playing, cx, cy, sc, p.ink);
            self.hits.push(HitZone { rect: r, action });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_media_wide_4x2(
        &mut self,
        w: f32,
        h: f32,
        p: Palette,
        hover_t: f32,
        has_media: bool,
        title: &str,
        subtitle: &str,
        source_app: &str,
        playing: bool,
        pos_sec: f64,
        dur_sec: f64,
        pos_frac: f32,
        sessions_len: usize,
        album_accent: D2D1_COLOR_F,
        spectrum: [f32; 6],
        spectrum_active: bool,
    ) {
        let pad = 14.0;
        let art_r_corner = media_concentric_radius(MEDIA_CARD_OUTER_RADIUS, pad);
        let art_size = (h - pad * 2.0).clamp(64.0, 88.0);
        let art_rect = Rect::xywh(pad, (h - art_size) * 0.5, art_size, art_size);
        self.draw_media_artwork_slot(art_rect, art_r_corner, has_media, p, album_accent);

        let text_x = pad + art_size + 13.0;
        // Streamlined top-right utility buttons (max 2 pure vector >=26dp pills: Audio Route + Swap Source)
        let mut top_right = w - pad;
        let out_r = Rect::xywh(top_right - 26.0, 11.0, 26.0, 26.0);
        let out_alpha = self.button_surface_alpha(
            out_r,
            &HitAction::MediaToggleOutputs,
            0.10 + 0.06 * hover_t,
            0.24,
            0.34,
        );
        self.graphics.rounded(
            out_r,
            13.0,
            D2D1_COLOR_F {
                a: out_alpha,
                ..p.ink
            },
        );
        self.graphics.symbol(
            Icon::AudioRoute,
            out_r.left + 13.0,
            out_r.top + 13.0,
            self.button_icon_scale(&HitAction::MediaToggleOutputs, 0.70),
            p.ink,
        );
        self.hits.push(HitZone {
            rect: out_r,
            action: HitAction::MediaToggleOutputs,
        });
        top_right -= 32.0;

        if sessions_len > 1 {
            let sess_r = Rect::xywh(top_right - 26.0, 11.0, 26.0, 26.0);
            let sess_alpha = self.button_surface_alpha(
                sess_r,
                &HitAction::MediaCycleSession,
                0.10 + 0.06 * hover_t,
                0.24,
                0.34,
            );
            self.graphics.rounded(
                sess_r,
                13.0,
                D2D1_COLOR_F {
                    a: sess_alpha,
                    ..p.ink
                },
            );
            self.graphics.symbol(
                Icon::SwapSource,
                sess_r.left + 13.0,
                sess_r.top + 13.0,
                self.button_icon_scale(&HitAction::MediaCycleSession, 0.66),
                p.ink,
            );
            self.hits.push(HitZone {
                rect: sess_r,
                action: HitAction::MediaCycleSession,
            });
            top_right -= 32.0;
        }

        let ctrl_w = 98.0;
        let title_w = (top_right - text_x - 8.0).max(60.0);
        let title_y = 14.0;
        let title_r = Rect::xywh(text_x, title_y, title_w, 22.0);
        self.graphics
            .text_crisp(title, title_r, Font::Ui, p.ink, false, p.light);
        self.hits.push(HitZone {
            rect: title_r,
            action: HitAction::MediaActivateSource,
        });

        let sub_w = (w - text_x - ctrl_w - pad - 8.0).max(60.0);
        self.graphics.text_crisp(
            subtitle,
            Rect::xywh(text_x, title_y + 22.0, sub_w, 18.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );

        // Clean 4-bar live spectrum + compact source tag on middle-left row
        if playing && sub_w >= 76.0 {
            let sx = text_x;
            let base_y = h - 32.0;
            for (i, &band) in spectrum.iter().enumerate().take(4) {
                let amp = if spectrum_active {
                    band.clamp(0.12, 1.0)
                } else {
                    (0.28 + 0.56 * (self.media_phase * 2.2 + i as f32 * 0.85).sin().abs())
                        .clamp(0.14, 1.0)
                };
                let bh = (3.0 + amp * 9.0).clamp(3.0, 12.0);
                self.graphics.rounded(
                    Rect::xywh(sx + i as f32 * 5.0, base_y - bh, 2.8, bh),
                    1.4,
                    album_accent,
                );
            }
            if !source_app.is_empty() && sub_w >= 112.0 {
                self.graphics.text(
                    &truncate_label(source_app, 12),
                    Rect::xywh(sx + 25.0, base_y - 13.0, sub_w - 26.0, 14.0),
                    Font::MicroMono,
                    p.muted,
                    false,
                );
            }
        }

        // Right-aligned transport cluster (28 / 34 / 28dp)
        let ctrl_x = w - ctrl_w - pad;
        let cy = h * 0.55;
        let specs = [
            (0.0_f32, 28.0_f32, 28.0_f32, HitAction::MediaPrev),
            (32.0, 34.0, 30.0, HitAction::MediaPlayPause),
            (70.0, 28.0, 28.0, HitAction::MediaNext),
        ];
        for (i, (dx, bw, bh, action)) in specs.into_iter().enumerate() {
            let r = Rect::xywh(ctrl_x + dx, cy - bh * 0.5, bw, bh);
            let alpha = self.button_surface_alpha(
                r,
                &action,
                if i == 1 {
                    (0.10 + 0.06 * hover_t).clamp(0.08, 0.18)
                } else {
                    0.0
                },
                0.24,
                0.34,
            );
            if alpha > 0.005 {
                self.graphics.rounded(
                    r,
                    bh * 0.5,
                    D2D1_COLOR_F {
                        a: alpha,
                        ..p.ink
                    },
                );
            }
            let sc = self.button_icon_scale(&action, if i == 1 { 0.88 } else { 0.80 });
            self.graphics
                .playback_icon(i, playing, r.left + bw * 0.5, cy, sc, p.ink);
            self.hits.push(HitZone { rect: r, action });
        }

        // Bottom scrub bar + tabular timestamps (left time updates live on hover/scrub)
        let has_time = dur_sec > 1.0 && w >= 310.0;
        let time_w = if has_time { 38.0 } else { 0.0 };
        let bar_left = text_x + if has_time { time_w + 5.0 } else { 0.0 };
        let bar_right = w - pad - if has_time { time_w + 5.0 } else { 0.0 };
        let bar_y = h - 17.5;
        let bar = Rect::xywh(bar_left, bar_y, (bar_right - bar_left).max(40.0), 3.4);
        let preview_sec =
            self.draw_media_scrub_bar(bar, 7.0, pos_frac, dur_sec, p, album_accent, false);
        if has_time {
            let shown_pos = preview_sec.unwrap_or(pos_sec);
            self.graphics.text(
                &format_mm_ss(shown_pos),
                Rect::xywh(text_x, bar_y - 6.0, time_w, 15.0),
                Font::MicroMono,
                if preview_sec.is_some() { p.ink } else { p.muted },
                false,
            );
            self.graphics.text_right(
                &format_mm_ss(dur_sec),
                Rect::xywh(bar_right + 5.0, bar_y - 6.0, time_w, 15.0),
                Font::MicroMono,
                p.muted,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_media_large_4x4(
        &mut self,
        w: f32,
        h: f32,
        p: Palette,
        _hover_t: f32,
        lang: xz_core::UiLang,
        has_media: bool,
        title: &str,
        artist: &str,
        source_app: &str,
        active_trans: Option<&str>,
        lyrics_window: &[(String, Option<String>, bool)],
        playing: bool,
        pos_sec: f64,
        dur_sec: f64,
        pos_frac: f32,
        sessions_len: usize,
        session_idx: usize,
        album_rgb: u32,
        album_accent: D2D1_COLOR_F,
        spectrum: [f32; 6],
        spectrum_active: bool,
        vol_pct: u8,
        muted: bool,
        sleep_rem: Option<u32>,
    ) {
        let pad = 16.0;
        let art_s = 80.0;
        let art_r = Rect::xywh(pad, pad, art_s, art_s);
        // Large 4x4 artwork uses 12dp concentric optical corner radius.
        self.draw_media_artwork_slot(art_r, 12.0, has_media, p, album_accent);

        // Top-right 2 pure vector >=28dp action buttons: Audio Output & Sleep Timer
        let mut rx = w - pad;
        let out_r = Rect::xywh(rx - 28.0, pad, 28.0, 28.0);
        let out_alpha = self.button_surface_alpha(
            out_r,
            &HitAction::MediaToggleOutputs,
            0.12,
            0.24,
            0.34,
        );
        self.graphics.rounded(
            out_r,
            14.0,
            D2D1_COLOR_F {
                a: out_alpha,
                ..p.ink
            },
        );
        self.graphics.symbol(
            Icon::AudioRoute,
            out_r.left + 14.0,
            out_r.top + 14.0,
            self.button_icon_scale(&HitAction::MediaToggleOutputs, 0.74),
            p.ink,
        );
        self.hits.push(HitZone {
            rect: out_r,
            action: HitAction::MediaToggleOutputs,
        });
        rx -= 34.0;

        let sleep_w = if sleep_rem.is_some() { 52.0 } else { 28.0 };
        let sleep_r = Rect::xywh(rx - sleep_w, pad, sleep_w, 28.0);
        let sleep_alpha = self.button_surface_alpha(
            sleep_r,
            &HitAction::MediaCycleSleepTimer,
            if sleep_rem.is_some() { 0.26 } else { 0.11 },
            if sleep_rem.is_some() { 0.34 } else { 0.22 },
            0.40,
        );
        self.graphics.rounded(
            sleep_r,
            14.0,
            if sleep_rem.is_some() {
                D2D1_COLOR_F {
                    a: sleep_alpha,
                    ..album_accent
                }
            } else {
                D2D1_COLOR_F {
                    a: sleep_alpha,
                    ..p.ink
                }
            },
        );
        let sleep_ink = if sleep_rem.is_some() {
            album_accent
        } else {
            p.ink
        };
        if let Some(rem) = sleep_rem {
            self.graphics.symbol(
                Icon::Moon,
                sleep_r.left + 13.0,
                sleep_r.top + 14.0,
                self.button_icon_scale(&HitAction::MediaCycleSleepTimer, 0.62),
                sleep_ink,
            );
            self.graphics.text(
                &format!("{}m", rem.div_ceil(60)),
                Rect::xywh(sleep_r.left + 20.0, sleep_r.top + 6.0, 28.0, 16.0),
                Font::MicroMono,
                sleep_ink,
                true,
            );
        } else {
            self.graphics.symbol(
                Icon::Moon,
                sleep_r.left + 14.0,
                sleep_r.top + 14.0,
                self.button_icon_scale(&HitAction::MediaCycleSleepTimer, 0.70),
                sleep_ink,
            );
        }
        self.hits.push(HitZone {
            rect: sleep_r,
            action: HitAction::MediaCycleSleepTimer,
        });
        rx -= sleep_w + 6.0;

        // Title + Artist + Source / Multi-session pill
        let tx = pad + art_s + 14.0;
        let tw = (rx - tx - 4.0).max(64.0);
        let title_r = Rect::xywh(tx, pad + 4.0, tw, 24.0);
        self.graphics
            .text_crisp(title, title_r, Font::Title, p.ink, false, p.light);
        self.hits.push(HitZone {
            rect: title_r,
            action: HitAction::MediaActivateSource,
        });
        self.graphics.text_crisp(
            artist,
            Rect::xywh(tx, pad + 31.0, (w - pad - tx).max(80.0), 20.0),
            Font::Ui,
            p.muted,
            false,
            p.light,
        );

        let src_tag = if sessions_len > 1 {
            format!(
                "{} · {}/{}",
                if source_app.is_empty() {
                    xz_core::tr(lang, "切换播放源", "Source")
                } else {
                    source_app
                },
                session_idx + 1,
                sessions_len
            )
        } else if !source_app.is_empty() {
            source_app.to_owned()
        } else {
            xz_core::tr(lang, "双击空白切换形态", "Double-click to resize").to_owned()
        };
        let src_r = Rect::xywh(tx, pad + 56.0, (w - pad - tx).clamp(84.0, 184.0), 22.0);
        let src_alpha = if sessions_len > 1 {
            self.button_surface_alpha(
                src_r,
                &HitAction::MediaCycleSession,
                if p.light { 0.09 } else { 0.12 },
                0.22,
                0.30,
            )
        } else if p.light {
            0.08
        } else {
            0.10
        };
        self.graphics.rounded(
            src_r,
            11.0,
            D2D1_COLOR_F {
                a: src_alpha,
                ..p.ink
            },
        );
        let label_left = if sessions_len > 1 {
            self.graphics.symbol(
                Icon::SwapSource,
                src_r.left + 12.0,
                src_r.top + 11.0,
                0.56,
                p.muted,
            );
            src_r.left + 21.0
        } else {
            src_r.left + 8.0
        };
        self.graphics.text(
            &truncate_label(&src_tag, 18),
            Rect::xywh(
                label_left,
                src_r.top + 3.0,
                (src_r.right - label_left - 6.0).max(32.0),
                16.0,
            ),
            Font::MicroMono,
            p.muted,
            sessions_len <= 1,
        );
        if sessions_len > 1 {
            self.hits.push(HitZone {
                rect: src_r,
                action: HitAction::MediaCycleSession,
            });
        }

        // Middle transparent stage (synced lyrics / spectrum / graceful empty state)
        let stage_top = pad + art_s + 12.0;
        let stage_bottom = h - 116.0;
        let stage_h = (stage_bottom - stage_top).max(52.0);
        let stage = Rect::xywh(pad, stage_top, w - pad * 2.0, stage_h);

        if !has_media {
            let cy = stage.top + stage_h * 0.42;
            self.graphics.symbol(
                Icon::MusicNote,
                w * 0.5,
                cy - 12.0,
                1.35,
                D2D1_COLOR_F {
                    a: 0.72,
                    ..p.muted
                },
            );
            let cta_r = Rect::xywh(w * 0.5 - 64.0, cy + 10.0, 128.0, 28.0);
            let cta_alpha = self.button_surface_alpha(
                cta_r,
                &HitAction::MediaActivateSource,
                0.14,
                0.24,
                0.34,
            );
            self.graphics.rounded(
                cta_r,
                14.0,
                D2D1_COLOR_F {
                    a: cta_alpha,
                    ..p.ink
                },
            );
            self.graphics.text_crisp(
                xz_core::tr(lang, "唤起媒体播放器", "Open Media Player"),
                cta_r,
                Font::Small,
                p.ink,
                true,
                p.light,
            );
            self.hits.push(HitZone {
                rect: cta_r,
                action: HitAction::MediaActivateSource,
            });
        } else if !lyrics_window.is_empty() {
            let line_count = lyrics_window.len().min(4);
            let row_h = (stage_h - 10.0) / line_count as f32;
            for (idx, (line, tr_opt, is_active)) in lyrics_window.iter().take(4).enumerate() {
                let ry = stage.top + 5.0 + idx as f32 * row_h;
                let ink = if *is_active { p.ink } else { p.muted };
                let font = if *is_active { Font::Ui } else { Font::Small };
                if *is_active && tr_opt.is_some() && row_h >= 34.0 {
                    self.graphics.text_crisp(
                        line,
                        Rect::xywh(
                            stage.left + 8.0,
                            ry,
                            stage.right - stage.left - 16.0,
                            row_h * 0.56,
                        ),
                        font,
                        ink,
                        true,
                        p.light,
                    );
                    if let Some(tr_text) = tr_opt.as_deref().or(active_trans) {
                        self.graphics.text_crisp(
                            tr_text,
                            Rect::xywh(
                                stage.left + 8.0,
                                ry + row_h * 0.52,
                                stage.right - stage.left - 16.0,
                                row_h * 0.44,
                            ),
                            Font::Small,
                            album_accent,
                            true,
                            p.light,
                        );
                    }
                } else {
                    self.graphics.text_crisp(
                        line,
                        Rect::xywh(
                            stage.left + 8.0,
                            ry,
                            stage.right - stage.left - 16.0,
                            row_h,
                        ),
                        font,
                        ink,
                        true,
                        p.light,
                    );
                }
            }
        } else {
            let peak = spectrum
                .iter()
                .copied()
                .fold(0.0_f32, f32::max)
                .max(if playing { 0.35 } else { 0.08 });
            self.graphics.media_spectrum_bars(
                stage,
                self.media_phase,
                if spectrum_active {
                    peak
                } else if playing {
                    0.42
                } else {
                    0.05
                },
                1.20,
                album_rgb,
                p.light,
            );
            self.graphics.text(
                if playing {
                    xz_core::tr(lang, "正在聆听 · 实时音频频谱", "Listening · Live Spectrum")
                } else {
                    xz_core::tr(
                        lang,
                        "拖动进度条预览 · 双击空白切形态",
                        "Drag to scrub · Double-click to resize",
                    )
                },
                Rect::xywh(
                    stage.left + 10.0,
                    stage.top + 8.0,
                    stage.right - stage.left - 20.0,
                    18.0,
                ),
                Font::Small,
                p.muted,
                true,
            );
        }

        // Scrub bar + tabular timestamps
        let bar_y = h - 102.0;
        let bar = Rect::xywh(pad, bar_y, w - pad * 2.0, 4.0);
        let preview_sec =
            self.draw_media_scrub_bar(bar, 7.0, pos_frac, dur_sec, p, album_accent, true);
        let shown_pos = preview_sec.unwrap_or(pos_sec);
        self.graphics.text(
            &format_mm_ss(shown_pos),
            Rect::xywh(pad, bar_y + 7.0, 56.0, 15.0),
            Font::MicroMono,
            if preview_sec.is_some() { p.ink } else { p.muted },
            false,
        );
        self.graphics.text_right(
            &format_mm_ss(dur_sec),
            Rect::xywh(w - pad - 56.0, bar_y + 7.0, 56.0, 15.0),
            Font::MicroMono,
            p.muted,
        );

        // Centered tactile transport controls (36 / 44 / 36dp)
        let cy = h - 56.0;
        let center_x = w * 0.5;
        let offsets = [-68.0_f32, 0.0, 68.0];
        for (i, action) in [
            HitAction::MediaPrev,
            HitAction::MediaPlayPause,
            HitAction::MediaNext,
        ]
        .into_iter()
        .enumerate()
        {
            let cx = center_x + offsets[i];
            let sz = if i == 1 { 44.0 } else { 36.0 };
            let r = Rect::xywh(cx - sz * 0.5, cy - sz * 0.5, sz, sz);
            let alpha = self.button_surface_alpha(
                r,
                &action,
                if i == 1 { 0.15 } else { 0.0 },
                0.26,
                0.36,
            );
            if alpha > 0.005 {
                self.graphics.rounded(
                    r,
                    sz * 0.5,
                    D2D1_COLOR_F {
                        a: alpha,
                        ..p.ink
                    },
                );
            }
            let sc = self.button_icon_scale(&action, if i == 1 { 1.08 } else { 0.90 });
            self.graphics.playback_icon(i, playing, cx, cy, sc, p.ink);
            self.hits.push(HitZone { rect: r, action });
        }

        // Inline slim volume bar at bottom of 4x4 card (Apple Music style)
        let vol_cy = h - 19.0;
        let mute_r = Rect::xywh(pad - 2.0, vol_cy - 12.0, 26.0, 24.0);
        let mute_alpha =
            self.button_surface_alpha(mute_r, &HitAction::MediaToggleMute, 0.0, 0.16, 0.28);
        if mute_alpha > 0.005 {
            self.graphics.rounded(
                mute_r,
                12.0,
                D2D1_COLOR_F {
                    a: mute_alpha,
                    ..p.ink
                },
            );
        }
        self.graphics.symbol(
            if muted || vol_pct == 0 {
                Icon::VolumeMuted
            } else {
                Icon::Volume
            },
            mute_r.left + 13.0,
            vol_cy,
            self.button_icon_scale(&HitAction::MediaToggleMute, 0.70),
            if muted { p.muted } else { p.ink },
        );
        self.hits.push(HitZone {
            rect: mute_r,
            action: HitAction::MediaToggleMute,
        });

        let vol_left = mute_r.right + 6.0;
        let vol_right = w - pad - 34.0;
        let vol_track = Rect::xywh(vol_left, vol_cy - 2.0, (vol_right - vol_left).max(40.0), 4.0);
        let vol_hit = Rect::xywh(vol_track.left, vol_cy - 11.0, vol_track.right - vol_track.left, 22.0);
        self.media_vol_rect = Some(vol_track);
        let vol_hov = self.pointer.is_some_and(|(px, py)| vol_hit.contains(px, py));
        let vol_active = vol_hov || self.media_vol_dragging;
        let vh = if vol_active { 5.4 } else { 3.8 };
        let vbar = Rect::xywh(vol_track.left, vol_cy - vh * 0.5, vol_track.right - vol_track.left, vh);
        self.graphics.rounded(
            vbar,
            vh * 0.5,
            D2D1_COLOR_F {
                a: if p.light { 0.15 } else { 0.17 },
                ..p.ink
            },
        );
        let vol_frac = if muted {
            0.0
        } else {
            f32::from(vol_pct) / 100.0
        };
        let vfill_w = (vbar.right - vbar.left) * vol_frac;
        if vfill_w > 0.5 {
            self.graphics.rounded(
                Rect::xywh(vbar.left, vbar.top, vfill_w, vh),
                vh * 0.5,
                D2D1_COLOR_F {
                    a: 0.88,
                    ..p.ink
                },
            );
        }
        if vol_active {
            let vx = vbar.left + vfill_w;
            let vr = if self.media_vol_dragging { 5.2 } else { 4.4 };
            self.graphics
                .fill_circle(vx, vol_cy, vr + 1.0, color(0x000000, 0.22));
            self.graphics
                .fill_circle(vx, vol_cy, vr, color(0xFFFFFF, 0.98));
        }
        let frac = self
            .pointer
            .map(|(px, _)| media_scrub_fraction(px, vol_track))
            .unwrap_or(vol_frac);
        self.hits.push(HitZone {
            rect: vol_hit,
            action: HitAction::MediaSetVolume(frac),
        });
        self.graphics.text_right(
            &if muted {
                "0%".to_owned()
            } else {
                format!("{vol_pct}%")
            },
            Rect::xywh(vol_right + 2.0, vol_cy - 7.5, 32.0, 15.0),
            Font::MicroMono,
            p.muted,
        );
    }

    fn draw_media_audio_output_drawer(
        &mut self,
        w: f32,
        h: f32,
        p: Palette,
        lang: xz_core::UiLang,
        vol_pct: u8,
        muted: bool,
    ) {
        let pad = 14.0;
        let top_y = if h < 148.0 { 10.0 } else { 26.0 };
        let back_r = Rect::xywh(pad, top_y, 62.0, 26.0);
        let back_alpha = self.button_surface_alpha(
            back_r,
            &HitAction::MediaToggleOutputs,
            if p.light { 0.10 } else { 0.14 },
            0.22,
            0.32,
        );
        self.graphics.rounded(
            back_r,
            13.0,
            D2D1_COLOR_F {
                a: back_alpha,
                ..p.ink
            },
        );
        self.graphics.symbol(
            Icon::ChevronLeft,
            back_r.left + 13.0,
            back_r.top + 13.0,
            self.button_icon_scale(&HitAction::MediaToggleOutputs, 0.72),
            p.ink,
        );
        self.graphics.text_crisp(
            xz_core::tr(lang, "返回", "Back"),
            Rect::xywh(back_r.left + 18.0, back_r.top + 4.0, 40.0, 18.0),
            Font::Small,
            p.ink,
            true,
            p.light,
        );
        self.hits.push(HitZone {
            rect: back_r,
            action: HitAction::MediaToggleOutputs,
        });

        let vol_txt = if muted {
            xz_core::tr(lang, "静音", "Muted").to_owned()
        } else {
            format!("{vol_pct}%")
        };
        self.graphics.text_right(
            &vol_txt,
            Rect::xywh(w - pad - 54.0, top_y + 4.0, 54.0, 18.0),
            Font::MicroMono,
            p.accent,
        );
        self.graphics.text_crisp(
            xz_core::tr(lang, "音频输出", "Audio Output"),
            Rect::xywh(pad + 66.0, top_y + 2.0, (w - pad * 2.0 - 122.0).max(56.0), 22.0),
            Font::Ui,
            p.ink,
            true,
            p.light,
        );

        let list_top = top_y + 32.0;
        let row_h = 29.0;
        let max_rows = (((h - list_top - 10.0) / row_h).floor() as usize).clamp(1, 8);
        if self.media_outputs.is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(lang, "未检测到可用输出设备", "No audio output devices"),
                Rect::xywh(pad, list_top, w - pad * 2.0, (h - list_top - 10.0).max(24.0)),
                Font::Small,
                p.muted,
                true,
                p.light,
            );
            return;
        }
        for (i, dev) in self.media_outputs.iter().take(max_rows).enumerate() {
            let y = list_top + i as f32 * row_h;
            let row = Rect::xywh(pad, y, w - pad * 2.0, row_h - 3.0);
            let action = HitAction::MediaSelectOutput(dev.id.clone());
            let row_alpha = self.button_surface_alpha(
                row,
                &action,
                if dev.is_default { 0.22 } else { 0.0 },
                if dev.is_default { 0.28 } else { 0.13 },
                0.34,
            );
            if row_alpha > 0.005 {
                self.graphics.rounded(
                    row,
                    10.0,
                    if dev.is_default {
                        D2D1_COLOR_F {
                            a: row_alpha,
                            ..p.accent
                        }
                    } else {
                        D2D1_COLOR_F {
                            a: row_alpha,
                            ..p.ink
                        }
                    },
                );
            }
            let rcy = (row.top + row.bottom) * 0.5;
            self.graphics.symbol(
                if dev.is_default {
                    Icon::Check
                } else {
                    Icon::Headphones
                },
                row.left + 14.0,
                rcy,
                0.68,
                if dev.is_default { p.accent } else { p.muted },
            );
            self.graphics.text_crisp(
                &truncate_label(&dev.name, 22),
                Rect::xywh(
                    row.left + 26.0,
                    row.top + 3.0,
                    row.right - row.left - 34.0,
                    row.bottom - row.top - 6.0,
                ),
                Font::Small,
                if dev.is_default { p.ink } else { p.muted },
                false,
                p.light,
            );
            self.hits.push(HitZone { rect: row, action });
        }
    }
}
