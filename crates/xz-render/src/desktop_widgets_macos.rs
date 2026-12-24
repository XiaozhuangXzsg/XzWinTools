// macOS 26/27 Liquid Glass flagship desktop widgets (Weather, SunArc, Batteries,
// WorldClock, CompactStats, QuickControls, Photos) + bespoke Direct2D weather glyphs.

struct PhotoRead {
    paths: Vec<PathBuf>,
    index: usize,
    bytes: Option<Vec<u8>>,
}

thread_local! {
    static PHOTO_READ: RefCell<Option<mpsc::Receiver<PhotoRead>>> = const { RefCell::new(None) };
}

fn scan_photo_files(folder: Option<&str>) -> Vec<PathBuf> {
    let mut dirs_to_check = Vec::new();
    if let Some(custom) = folder {
        let p = PathBuf::from(custom);
        if p.is_dir() {
            dirs_to_check.push(p);
        }
    }
    if dirs_to_check.is_empty() {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let home = PathBuf::from(profile);
            for sub in ["Pictures", "Desktop"] {
                let p = home.join(sub);
                if p.is_dir() {
                    dirs_to_check.push(p);
                }
            }
        }
    }
    let mut found = Vec::new();
    for dir in dirs_to_check {
        if let Ok(read) = std::fs::read_dir(&dir) {
            for entry in read.flatten() {
                let path = entry.path();
                if path.is_file() && is_image_ext(path.extension().and_then(|e| e.to_str())) {
                    found.push(path);
                    if found.len() >= 48 {
                        break;
                    }
                }
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    found.sort();
    found
}

fn default_world_clock_cities(config: &WidgetInstanceConfig) -> Vec<(&'static str, i16)> {
    let wanted: Vec<&str> = if config.world_cities.is_empty() {
        vec!["上海", "东京", "伦敦", "纽约"]
    } else {
        config.world_cities.iter().map(String::as_str).collect()
    };
    let mut out = Vec::new();
    for name in wanted {
        if let Some((label, Some(offset))) = xz_core::TIMEZONE_PRESETS
            .iter()
            .find(|(preset, _)| *preset == name)
        {
            out.push((*label, *offset));
        }
    }
    if out.is_empty() {
        out.extend_from_slice(&[("上海", 480), ("东京", 540), ("伦敦", 0), ("纽约", -300)]);
    }
    out
}

impl DesktopWidgetState {
    pub(super) fn active_weather_provider(&self) -> xz_core::WeatherProvider {
        self.config
            .weather_provider
            .unwrap_or(self.app_cfg.personalization.weather_provider)
    }

    pub(super) fn resolve_weather_mode(&self, w: f32, h: f32) -> u8 {
        match self.config.weather_layout_mode {
            1..=3 => self.config.weather_layout_mode,
            _ => {
                if self.config.compact_style || w < 210.0 {
                    3
                } else if h < 190.0 {
                    2
                } else {
                    1
                }
            }
        }
    }

    pub(super) fn apply_weather_mode(&mut self, mode: u8) -> Result<()> {
        let mode = mode.clamp(1, 3);
        let span = match mode {
            3 => WidgetGridSpan::new(2, 2),
            2 => WidgetGridSpan::new(4, 2),
            _ => WidgetGridSpan::new(4, 4),
        };
        if self.kind == BuiltinWidgetKind::Weather {
            self.apply_grid_span(span)?;
        } else {
            self.config.weather_layout_mode = mode;
            self.config.compact_style = mode == 3;
            self.persist();
        }
        let label = match mode {
            3 => "方形天气详情卡 (2×2)",
            2 => "横向逐小时预报卡 (4×2)",
            _ => "5 日天气预报大卡 (4×4)",
        };
        self.set_status(format!("已切换：{label}"));
        Ok(())
    }

    pub(super) fn cycle_weather_mode(&mut self) -> Result<()> {
        let cur = self.resolve_weather_mode(self.size_dp.0, self.size_dp.1);
        let next = match cur {
            1 => 2,
            2 => 3,
            _ => 1,
        };
        self.apply_weather_mode(next)
    }

    fn spawn_weather_fetch(&mut self, force: bool) {
        let saved = if self.config.active_city_index > 0 {
            self.config
                .saved_cities
                .get(self.config.active_city_index - 1)
                .cloned()
        } else {
            None
        };
        let city = if saved.is_some() {
            None
        } else {
            self.config.city.clone()
        };
        let provider = self.active_weather_provider();
        let (tx, rx) = mpsc::channel();
        self.weather_rx = Some(rx);
        self.last_weather_fetch = Instant::now();
        let wake_hwnd = self.hwnd.0 as isize;
        let _ = std::thread::Builder::new()
            .name("xz-weather-fetch".into())
            .spawn(move || {
                let snap = xz_bridges::weather::fetch_weather_for_saved_city_with_provider(
                    saved.as_ref(),
                    city.as_deref(),
                    provider,
                    force,
                );
                let _ = tx.send(snap);
                let _ = unsafe {
                    PostMessageW(HWND(wake_hwnd as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                };
            });
    }

    fn drain_weather(&mut self) -> bool {
        // Existing per-widget message-loop drain point, including when weather is idle.
        let mut changed = self.drain_notification_launches();
        changed |= self.drain_photo_read();
        changed |= self.drain_media_outputs();
        if let Some(snap) = self.weather_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.weather = snap;
            self.weather_rx = None;
            changed = true;
        }
        changed
    }

    fn load_current_photo_bytes(&mut self) {
        // Coalesce fast navigation into the latest index after the one outstanding read.
        if PHOTO_READ.with_borrow(Option::is_some) {
            return;
        }
        let mut paths = self.photo_paths.clone();
        let folder = self.config.folder_path.clone();
        let index = self.photo_index;
        let hwnd = self.hwnd.0 as isize;
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("xz-photo-read".into())
            .spawn(move || {
                if paths.is_empty() {
                    paths = scan_photo_files(folder.as_deref());
                }
                const MAX_PHOTO_BYTES: u64 = 24 * 1024 * 1024;
                let bytes = paths
                    .get(index % paths.len().max(1))
                    .filter(|path| {
                        std::fs::metadata(path)
                            .map(|m| m.len() <= MAX_PHOTO_BYTES)
                            .unwrap_or(false)
                    })
                    .and_then(|path| std::fs::read(path).ok());
                if tx
                    .send(PhotoRead {
                        paths,
                        index,
                        bytes,
                    })
                    .is_ok()
                {
                    unsafe {
                        let _ = PostMessageW(HWND(hwnd as _), WM_NULL, WPARAM(0), LPARAM(0));
                    }
                }
            });
        if worker.is_ok() {
            PHOTO_READ.set(Some(rx));
        }
    }

    fn drain_photo_read(&mut self) -> bool {
        let result = PHOTO_READ.with_borrow_mut(|pending| {
            let result = pending.as_ref()?.try_recv();
            if matches!(result, Err(mpsc::TryRecvError::Empty)) {
                return None;
            }
            *pending = None;
            result.ok()
        });
        let Some(photo) = result else {
            return false;
        };
        self.photo_paths = photo.paths;
        if self.effective_kind() != BuiltinWidgetKind::Photos {
            return false;
        }
        if photo.index != self.photo_index {
            self.load_current_photo_bytes();
            return false;
        }
        if let Some(bytes) = photo.bytes {
            if self.graphics.artwork_changed(&bytes) {
                self.graphics.update_artwork(&bytes);
            }
        } else {
            // 智能堆叠从媒体卡切到空相框时必须清空共享 artwork，防止误显上一次的音乐封面
            self.graphics.update_artwork(&[]);
        }
        true
    }

    fn draw_weather_glyph(&self, cx: f32, cy: f32, r: f32, code: u16, is_day: bool, p: Palette) {
        use xz_bridges::weather::{weather_code_label, WeatherIconKind};
        let (_, kind) = weather_code_label(code);
        let sun = color(0xFBBF24, 0.96);
        let moon = color(0xE2E8F0, 0.92);
        let cloud = D2D1_COLOR_F {
            a: if p.light { 0.86 } else { 0.92 },
            ..p.ink
        };
        let rain = color(0x38BDF8, 0.95);
        match kind {
            WeatherIconKind::ClearDay => {
                if is_day {
                    self.graphics.fill_circle(cx, cy, r * 0.48, sun);
                    for i in 0..8 {
                        let a = i as f32 * std::f32::consts::FRAC_PI_4;
                        let (s, c) = a.sin_cos();
                        self.graphics.line(
                            (cx + c * r * 0.66, cy + s * r * 0.66),
                            (cx + c * r * 0.96, cy + s * r * 0.96),
                            1.3,
                            sun,
                        );
                    }
                } else {
                    self.graphics.fill_circle(cx, cy, r * 0.56, moon);
                    self.graphics.fill_circle(
                        cx + r * 0.24,
                        cy - r * 0.16,
                        r * 0.44,
                        D2D1_COLOR_F { a: 0.72, ..p.well },
                    );
                }
            }
            WeatherIconKind::ClearNight => {
                self.graphics.fill_circle(cx, cy, r * 0.55, moon);
            }
            WeatherIconKind::PartlyCloudy => {
                if is_day {
                    self.graphics
                        .fill_circle(cx - r * 0.24, cy - r * 0.22, r * 0.36, sun);
                } else {
                    self.graphics
                        .fill_circle(cx - r * 0.24, cy - r * 0.22, r * 0.32, moon);
                }
                self.graphics.rounded(
                    Rect::xywh(cx - r * 0.48, cy - r * 0.04, r * 1.08, r * 0.54),
                    r * 0.27,
                    cloud,
                );
                self.graphics
                    .fill_circle(cx - r * 0.12, cy - r * 0.04, r * 0.30, cloud);
            }
            WeatherIconKind::Cloudy | WeatherIconKind::Fog => {
                self.graphics.rounded(
                    Rect::xywh(cx - r * 0.56, cy - r * 0.08, r * 1.12, r * 0.54),
                    r * 0.27,
                    cloud,
                );
                self.graphics
                    .fill_circle(cx - r * 0.16, cy - r * 0.12, r * 0.32, cloud);
                self.graphics
                    .fill_circle(cx + r * 0.18, cy - r * 0.04, r * 0.26, cloud);
            }
            WeatherIconKind::Rain | WeatherIconKind::Thunder => {
                self.graphics.rounded(
                    Rect::xywh(cx - r * 0.52, cy - r * 0.28, r * 1.04, r * 0.46),
                    r * 0.23,
                    cloud,
                );
                self.graphics
                    .fill_circle(cx - r * 0.12, cy - r * 0.28, r * 0.28, cloud);
                for dx in [-0.28f32, 0.0, 0.28] {
                    self.graphics.line(
                        (cx + r * dx, cy + r * 0.28),
                        (cx + r * (dx - 0.10), cy + r * 0.62),
                        1.4,
                        if kind == WeatherIconKind::Thunder && dx == 0.0 {
                            sun
                        } else {
                            rain
                        },
                    );
                }
            }
            WeatherIconKind::Snow => {
                self.graphics.rounded(
                    Rect::xywh(cx - r * 0.50, cy - r * 0.28, r * 1.00, r * 0.44),
                    r * 0.22,
                    cloud,
                );
                for dx in [-0.26f32, 0.0, 0.26] {
                    self.graphics.fill_circle(
                        cx + r * dx,
                        cy + r * 0.42,
                        1.8,
                        color(0xE0F2FE, 0.95),
                    );
                }
            }
        }
    }

    fn draw_hover_corner_controls(&mut self, w: f32, p: Palette, hover_t: f32) {
        if self.fold_spring.value <= 0.85 || hover_t <= 0.04 {
            return;
        }
        // When hosted inside a Smart Stack, child draw functions pass `content_w` (< full `w`);
        // skip child-level micro-pill so the stack draws one centered 3-button micro-pill once.
        let is_stack = self.kind == BuiltinWidgetKind::WidgetStack;
        if is_stack && (w - self.visible_dp().0).abs() > 1.0 {
            return;
        }
        let (pill, fold_hit, theme_hit, stack_edit_hit) = hover_top_pill_rects_for(w, is_stack);
        // Only reveal the top-center micro-pill when the pointer enters the top 28dp band
        // horizontally near the pill, preventing overlap with upper card content during normal hover.
        if !pointer_in_top_pill_zone(self.pointer, pill) {
            return;
        }
        let pill_bg = color(
            if p.light { 0xF8FAFC } else { 0x101622 },
            ((if p.light { 0.72 } else { 0.62 }) * hover_t).clamp(0.0, 0.76),
        );
        self.graphics.rounded(pill, pill.bottom - pill.top, pill_bg);
        self.graphics.border_width(
            pill,
            pill.bottom - pill.top,
            0.8,
            D2D1_COLOR_F {
                a: (0.20 * hover_t).clamp(0.0, 0.24),
                ..p.ink
            },
        );

        let slot_w = if is_stack {
            (pill.right - pill.left) / 3.0
        } else {
            (pill.right - pill.left) * 0.5
        };
        let cy = (pill.top + pill.bottom) * 0.5;

        let fold_alpha = self.button_surface_alpha(
            fold_hit,
            &HitAction::ToggleFold,
            0.0,
            0.16 * hover_t,
            0.28 * hover_t,
        );
        if fold_alpha > 0.01 {
            self.graphics.rounded(
                Rect::xywh(pill.left + 2.0, pill.top + 2.0, slot_w - 3.0, 16.0),
                8.0,
                D2D1_COLOR_F {
                    a: fold_alpha,
                    ..p.ink
                },
            );
        }
        let fold_cx = pill.left + slot_w * 0.5;
        self.graphics.symbol(
            Icon::CollapsePill,
            fold_cx,
            cy,
            self.button_icon_scale(&HitAction::ToggleFold, 0.66),
            D2D1_COLOR_F {
                a: p.ink.a * hover_t,
                ..p.ink
            },
        );
        self.hits.push(HitZone {
            rect: fold_hit,
            action: HitAction::ToggleFold,
        });

        let div1_x = pill.left + slot_w;
        self.graphics.line(
            (div1_x, pill.top + 5.0),
            (div1_x, pill.bottom - 5.0),
            0.8,
            D2D1_COLOR_F {
                a: 0.20 * hover_t,
                ..p.ink
            },
        );

        let theme_alpha = self.button_surface_alpha(
            theme_hit,
            &HitAction::CycleTheme,
            0.0,
            0.16 * hover_t,
            0.28 * hover_t,
        );
        if theme_alpha > 0.01 {
            self.graphics.rounded(
                Rect::xywh(div1_x + 1.5, pill.top + 2.0, slot_w - 3.0, 16.0),
                8.0,
                D2D1_COLOR_F {
                    a: theme_alpha,
                    ..p.ink
                },
            );
        }
        let theme_cx = div1_x + slot_w * 0.5;
        let dot_r = 4.2 * self.button_icon_scale(&HitAction::CycleTheme, 1.0);
        self.graphics.fill_circle(
            theme_cx,
            cy,
            dot_r,
            D2D1_COLOR_F {
                a: p.accent.a * hover_t,
                ..p.accent
            },
        );
        self.graphics.stroke_circle(
            theme_cx,
            cy,
            dot_r + 1.4,
            0.9,
            D2D1_COLOR_F {
                a: 0.42 * hover_t,
                ..p.ink
            },
        );
        self.hits.push(HitZone {
            rect: theme_hit,
            action: HitAction::CycleTheme,
        });

        if let Some(edit_hit) = stack_edit_hit {
            let div2_x = pill.left + slot_w * 2.0;
            self.graphics.line(
                (div2_x, pill.top + 5.0),
                (div2_x, pill.bottom - 5.0),
                0.8,
                D2D1_COLOR_F {
                    a: 0.20 * hover_t,
                    ..p.ink
                },
            );
            let edit_alpha = self.button_surface_alpha(
                edit_hit,
                &HitAction::StackToggleEdit,
                0.0,
                0.16 * hover_t,
                0.28 * hover_t,
            );
            if edit_alpha > 0.01 {
                self.graphics.rounded(
                    Rect::xywh(div2_x + 1.5, pill.top + 2.0, slot_w - 3.5, 16.0),
                    8.0,
                    D2D1_COLOR_F {
                        a: edit_alpha,
                        ..p.ink
                    },
                );
            }
            let edit_cx = div2_x + slot_w * 0.5;
            self.graphics.symbol(
                Icon::Widgets,
                edit_cx,
                cy,
                self.button_icon_scale(&HitAction::StackToggleEdit, 0.62),
                D2D1_COLOR_F {
                    a: p.ink.a * hover_t,
                    ..p.ink
                },
            );
            self.hits.push(HitZone {
                rect: edit_hit,
                action: HitAction::StackToggleEdit,
            });
        }
    }

    /// Starts an interruptible, critically-damped iOS-style cross-slide + cross-fade
    /// transition between the previous and newly selected weather cities.
    pub(crate) fn begin_weather_city_transition(
        &mut self,
        prev_weather: WeatherSnapshot,
        prev_idx: usize,
        new_idx: usize,
        dir_hint: f32,
    ) {
        let dir = if dir_hint.abs() > 0.01 {
            dir_hint.signum()
        } else if new_idx >= prev_idx {
            1.0
        } else {
            -1.0
        };
        if self.app_cfg.personalization.enable_liquid_motion {
            self.weather_prev = Some(prev_weather);
            self.weather_prev_city_idx = prev_idx;
            self.weather_transition_dir = dir;
            self.weather_transition_spring.value = 0.0;
            self.weather_transition_spring.target = 1.0;
            self.weather_transition_spring.velocity = 1.6;
            self.weather_dot_spring.target = new_idx as f32;
        } else {
            self.weather_prev = None;
            self.weather_prev_city_idx = new_idx;
            self.weather_transition_spring = SpringChannel::new(1.0);
            self.weather_dot_spring = SpringChannel::new(new_idx as f32);
        }
    }

    /// macOS 26/27 Weather Forecast Widget:
    /// Mode 1 = 4x4 Large 5-Day Card, Mode 2 = 4x2 Horizontal Hourly Strip, Mode 3 = 2x2 Square Details Card.
    fn draw_weather(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let total_cities = 1 + self.config.saved_cities.len();
        let cur_idx = self.config.active_city_index;
        let cur_wx = self.weather.clone();
        let t = self.weather_transition_spring.value.clamp(0.0, 1.0);

        if let Some(prev_wx) = self.weather_prev.clone().filter(|_| t < 0.995) {
            let prev_idx = self.weather_prev_city_idx;
            let dir = self.weather_transition_dir;
            let slide_dist = (w * 0.24).clamp(32.0, 74.0);
            let bottom_keep = if total_cities > 1 { 16.0 } else { 2.0 };
            let clip = Rect::xywh(
                2.0,
                2.0,
                (w - 4.0).max(16.0),
                (h - bottom_keep - 2.0).max(16.0),
            );

            let dx_out = -dir * slide_dist * t;
            let scale_out = 1.0 - 0.032 * t;
            let alpha_out = (1.0 - t * 1.18).clamp(0.0, 1.0);
            if let Some(prior) =
                self.graphics
                    .begin_slide_fade_layer(clip, dx_out, 0.0, scale_out, alpha_out)
            {
                self.draw_weather_card_body(
                    &prev_wx,
                    prev_idx,
                    total_cities,
                    w,
                    h,
                    p,
                    hover_t,
                    false,
                );
                self.graphics.end_slide_fade_layer(prior);
            }

            let dx_in = dir * slide_dist * (1.0 - t);
            let scale_in = 0.968 + 0.032 * t;
            let alpha_in = t.powf(0.72).clamp(0.0, 1.0);
            if let Some(prior) =
                self.graphics
                    .begin_slide_fade_layer(clip, dx_in, 0.0, scale_in, alpha_in)
            {
                self.draw_weather_card_body(
                    &cur_wx,
                    cur_idx,
                    total_cities,
                    w,
                    h,
                    p,
                    hover_t,
                    true,
                );
                self.graphics.end_slide_fade_layer(prior);
            }
        } else {
            self.draw_weather_card_body(
                &cur_wx,
                cur_idx,
                total_cities,
                w,
                h,
                p,
                hover_t,
                true,
            );
        }

        self.draw_weather_city_dots(w, h, p, total_cities);
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_weather_card_body(
        &mut self,
        wx: &WeatherSnapshot,
        city_idx: usize,
        total_cities: usize,
        w: f32,
        h: f32,
        p: Palette,
        hover_t: f32,
        push_hits: bool,
    ) {
        let pad = 16.0;
        let mode = self.resolve_weather_mode(w, h);
        let loc_label = if !wx.location_detail.trim().is_empty() {
            wx.location_detail.clone()
        } else {
            wx.city.clone()
        };
        let source_tag = if !wx.provider_label.trim().is_empty() {
            wx.provider_label.clone()
        } else {
            self.active_weather_provider().short_label().to_owned()
        };

        if mode == 3 || w < 228.0 {
            // Mode 3: Square Weather Details Card (2x2)
            let city_rect = Rect::xywh(pad, pad - 2.0, w - pad * 2.0 - 46.0, 18.0);
            self.graphics
                .text_crisp(&loc_label, city_rect, Font::Small, p.ink, false, p.light);
            if push_hits {
                self.hits.push(HitZone {
                    rect: city_rect,
                    action: if total_cities > 1 {
                        HitAction::WeatherCycleCity(1)
                    } else {
                        HitAction::WeatherOpenCities
                    },
                });
            }
            let list_r = Rect::xywh(w - pad - 44.0, pad - 2.0, 20.0, 18.0);
            if hover_t > 0.05 {
                self.graphics.rounded(
                    list_r,
                    9.0,
                    D2D1_COLOR_F {
                        a: 0.16 * hover_t,
                        ..p.ink
                    },
                );
                for dy in [-3.2_f32, 0.0, 3.2] {
                    self.graphics.line(
                        (list_r.left + 5.0, (list_r.top + list_r.bottom) * 0.5 + dy),
                        (list_r.right - 5.0, (list_r.top + list_r.bottom) * 0.5 + dy),
                        1.2,
                        D2D1_COLOR_F {
                            a: p.ink.a * hover_t,
                            ..p.ink
                        },
                    );
                }
                if push_hits {
                    self.hits.push(HitZone {
                        rect: list_r,
                        action: HitAction::WeatherOpenCities,
                    });
                }
            }
            self.draw_weather_glyph(
                w - pad - 12.0,
                pad + 8.0,
                9.5,
                wx.weather_code,
                wx.is_day,
                p,
            );

            self.graphics.text_crisp(
                &format!("{:.0}°", wx.temp_c),
                Rect::xywh(pad, pad + 18.0, w * 0.56, 36.0),
                Font::Clock,
                p.ink,
                false,
                p.light,
            );
            self.graphics.text_crisp(
                &format!("高{:.0}°", wx.high_c),
                Rect::xywh(w - pad - 48.0, pad + 21.0, 48.0, 15.0),
                Font::MicroMono,
                p.ink,
                false,
                p.light,
            );
            self.graphics.text_crisp(
                &format!("低{:.0}°", wx.low_c),
                Rect::xywh(w - pad - 48.0, pad + 37.0, 48.0, 15.0),
                Font::MicroMono,
                p.muted,
                false,
                p.light,
            );

            let rows = [
                (
                    "体感",
                    format!("{:.0}°", wx.apparent_c),
                    color(0x38BDF8, 0.95),
                ),
                (
                    "降水",
                    format!("{}%", wx.precip_prob),
                    color(0x38BDF8, 0.95),
                ),
                (
                    "紫外线",
                    format!(
                        "{:.0} {}",
                        wx.uv_index,
                        xz_bridges::weather::uv_index_label(wx.uv_index)
                    ),
                    color(0xFBBF24, 0.95),
                ),
                ("风速", format!("{:.0} km/h", wx.wind_kmh), p.ink),
            ];
            let start_y = pad + 62.0;
            let row_h = ((h - pad - start_y) / 4.0).clamp(18.0, 26.0);
            for (i, (label, val, val_col)) in rows.iter().enumerate() {
                let y = start_y + i as f32 * row_h;
                self.graphics.text_crisp(
                    label,
                    Rect::xywh(pad, y, 52.0, row_h),
                    Font::Small,
                    p.muted,
                    false,
                    p.light,
                );
                self.graphics.text_right(
                    val,
                    Rect::xywh(pad + 50.0, y, w - pad * 2.0 - 50.0, row_h),
                    Font::MicroMono,
                    *val_col,
                );
            }
            return;
        }

        // Mode 1 (Large 4x4) & Mode 2 (Medium 4x2 Horizontal Hourly Strip) share the sleek top header.
        let header_loc_w = (w * 0.54).max(112.0);
        let loc_rect = Rect::xywh(pad, pad - 2.0, header_loc_w, 18.0);
        let suffix = if total_cities > 1 {
            format!(" ({}/{total_cities})", city_idx + 1)
        } else {
            String::new()
        };
        self.graphics.text_crisp(
            &format!("{loc_label}{suffix}  ▸"),
            loc_rect,
            Font::Small,
            p.ink,
            false,
            p.light,
        );
        if push_hits {
            self.hits.push(HitZone {
                rect: loc_rect,
                action: if total_cities > 1 {
                    HitAction::WeatherCycleCity(1)
                } else {
                    HitAction::WeatherOpenCities
                },
            });
        }
        // iOS-style city list manager button (3 crisp horizontal vector bars)
        let list_btn = Rect::xywh(loc_rect.right + 4.0, pad - 2.0, 22.0, 18.0);
        self.graphics.rounded(
            list_btn,
            9.0,
            D2D1_COLOR_F {
                a: if hover_t > 0.05 { 0.18 } else { 0.09 },
                ..p.ink
            },
        );
        let list_cy = (list_btn.top + list_btn.bottom) * 0.5;
        for dy in [-3.2_f32, 0.0, 3.2] {
            self.graphics.line(
                (list_btn.left + 6.0, list_cy + dy),
                (list_btn.right - 6.0, list_cy + dy),
                1.2,
                p.ink,
            );
        }
        if push_hits {
            self.hits.push(HitZone {
                rect: list_btn,
                action: HitAction::WeatherOpenCities,
            });
        }
        let add_btn = Rect::xywh(list_btn.right + 4.0, pad - 2.0, 20.0, 18.0);
        self.graphics.rounded(
            add_btn,
            9.0,
            D2D1_COLOR_F {
                a: if hover_t > 0.05 { 0.18 } else { 0.09 },
                ..p.ink
            },
        );
        self.graphics
            .text_crisp("+", add_btn, Font::Small, p.ink, true, p.light);
        if push_hits {
            self.hits.push(HitZone {
                rect: add_btn,
                action: HitAction::WeatherSearchCity,
            });
        }
        self.graphics.text_crisp(
            &format!("{:.0}°", wx.temp_c),
            Rect::xywh(pad - 2.0, pad + 18.0, 118.0, 46.0),
            Font::Clock,
            p.ink,
            false,
            p.light,
        );
        self.draw_weather_glyph(
            w - pad - 16.0,
            pad + 16.0,
            11.5,
            wx.weather_code,
            wx.is_day,
            p,
        );
        self.graphics.text_right(
            &wx.condition_text,
            Rect::xywh(w * 0.48, pad + 30.0, w * 0.52 - pad, 16.0),
            Font::Small,
            p.ink,
        );
        self.graphics.text_right(
            &format!("最高{:.0}°  最低{:.0}° · {source_tag}", wx.high_c, wx.low_c),
            Rect::xywh(w * 0.34, pad + 47.0, w * 0.66 - pad, 16.0),
            Font::MicroMono,
            p.muted,
        );

        let hr_top = pad + 68.0;
        self.graphics.line(
            (pad, hr_top),
            (w - pad, hr_top),
            0.85,
            D2D1_COLOR_F {
                a: if p.light { 0.12 } else { 0.13 },
                ..p.ink
            },
        );

        // 6-hour horizontal forecast strip
        let hourly_count = wx.hourly.len().clamp(1, 6);
        let col_w = (w - pad * 2.0) / hourly_count as f32;
        for (i, pt) in wx.hourly.iter().take(6).enumerate() {
            let cx = pad + i as f32 * col_w + col_w * 0.5;
            self.graphics.text_crisp(
                &pt.hour_label,
                Rect::xywh(pad + i as f32 * col_w, hr_top + 6.0, col_w, 14.0),
                Font::MicroMono,
                p.muted,
                true,
                p.light,
            );
            self.draw_weather_glyph(cx, hr_top + 30.0, 7.2, pt.weather_code, pt.is_day, p);
            self.graphics.text_crisp(
                &format!("{:.0}°", pt.temp_c),
                Rect::xywh(pad + i as f32 * col_w, hr_top + 43.0, col_w, 16.0),
                Font::MicroMono,
                p.ink,
                true,
                p.light,
            );
        }

        if mode == 2 || h < 216.0 {
            return;
        }

        let day_div = hr_top + 65.0;
        self.graphics.line(
            (pad, day_div),
            (w - pad, day_div),
            0.85,
            D2D1_COLOR_F {
                a: if p.light { 0.12 } else { 0.13 },
                ..p.ink
            },
        );

        // 5-day forecast rows with temperature range bar
        let global_min = wx
            .daily
            .iter()
            .map(|d| d.min_c)
            .fold(f32::INFINITY, f32::min);
        let global_max = wx
            .daily
            .iter()
            .map(|d| d.max_c)
            .fold(f32::NEG_INFINITY, f32::max);
        let span = (global_max - global_min).max(1.0);
        let avail_daily_h = (h - pad - day_div - 4.0).max(18.0);
        let max_fit_days = ((avail_daily_h / 20.0).floor() as usize).clamp(1, 5);
        let day_count = wx.daily.len().min(max_fit_days).max(1);
        let day_row_h = (avail_daily_h / day_count as f32).clamp(18.0, 30.0);

        for (i, d) in wx.daily.iter().take(day_count).enumerate() {
            let y = day_div + 4.0 + i as f32 * day_row_h;
            let cy = y + day_row_h * 0.5;
            self.graphics.text_crisp(
                &d.day_label,
                Rect::xywh(pad, y, 40.0, day_row_h),
                Font::Small,
                p.ink,
                false,
                p.light,
            );
            self.draw_weather_glyph(pad + 54.0, cy, 7.0, d.weather_code, true, p);
            self.graphics.text_right(
                &format!("{:.0}°", d.min_c),
                Rect::xywh(pad + 72.0, y, 28.0, day_row_h),
                Font::MicroMono,
                p.muted,
            );
            let bar_x = pad + 108.0;
            let bar_w = (w - pad - 34.0 - bar_x).max(48.0);
            self.graphics.rounded(
                Rect::xywh(bar_x, cy - 2.2, bar_w, 4.4),
                2.2,
                D2D1_COLOR_F {
                    a: if p.light { 0.14 } else { 0.16 },
                    ..p.ink
                },
            );
            let f0 = ((d.min_c - global_min) / span).clamp(0.0, 1.0);
            let f1 = ((d.max_c - global_min) / span).clamp(f0 + 0.08, 1.0);
            let seg_x = bar_x + bar_w * f0;
            let seg_w = (bar_w * (f1 - f0)).max(8.0);
            // Smooth cool-to-warm two-tone thermal bar matching macOS Weather
            self.graphics.rounded(
                Rect::xywh(seg_x, cy - 2.2, seg_w, 4.4),
                2.2,
                color(0x38BDF8, 0.88),
            );
            self.graphics.rounded(
                Rect::xywh(seg_x + seg_w * 0.45, cy - 2.2, seg_w * 0.55, 4.4),
                2.2,
                color(0xFBBF24, 0.90),
            );
            self.graphics.text_right(
                &format!("{:.0}°", d.max_c),
                Rect::xywh(w - pad - 30.0, y, 30.0, day_row_h),
                Font::MicroMono,
                p.ink,
            );
        }
    }

    /// Subtle iOS Weather pagination dots at the bottom center with a smoothly gliding
    /// active capsule synced to `weather_dot_spring`.
    fn draw_weather_city_dots(&mut self, w: f32, h: f32, p: Palette, total_cities: usize) {
        if total_cities <= 1 {
            return;
        }
        let shown = total_cities.min(8);
        let max_idx = (shown - 1) as f32;
        let dot_pos = self.weather_dot_spring.value.clamp(0.0, max_idx);
        let stretch = (self.weather_dot_spring.velocity.abs() * 0.28).clamp(0.0, 4.5);
        let spacing = 9.0_f32;
        let total_w = max_idx * spacing + 10.0;
        let start_x = (w - total_w) * 0.5 + 5.0;
        let cy = h - 7.5;
        let base_col = D2D1_COLOR_F { a: 0.30, ..p.ink };
        for i in 0..shown {
            let cx = start_x + i as f32 * spacing;
            self.graphics.fill_circle(cx, cy, 2.0, base_col);
        }
        let pill_w = 8.0 + stretch;
        let active_cx = start_x + dot_pos * spacing;
        self.graphics.rounded(
            Rect::xywh(active_cx - pill_w * 0.5, cy - 2.0, pill_w, 4.0),
            2.0,
            D2D1_COLOR_F { a: 0.92, ..p.ink },
        );
        self.hits.push(HitZone {
            rect: Rect::xywh((start_x - 10.0).max(8.0), h - 16.0, total_w + 20.0, 16.0),
            action: HitAction::WeatherOpenCities,
        });
    }

    /// macOS 26/27 Sunrise & Sunset Solar Arc Square Widget (matches Reference Image 1).
    fn draw_sun_arc(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let pad = 16.0;
        let wx = self.weather.clone();
        let now = current_clock_datetime(&self.app_cfg.personalization.clock);
        let (prog, is_day) = xz_bridges::weather::solar_arc_progress(
            now.hour24,
            now.minute,
            &wx.sunrise,
            &wx.sunset,
        );

        let gold = color(0xFBBF24, 0.96);
        // Top icon + "日出"
        self.graphics.fill_circle(pad + 6.0, pad + 8.0, 4.5, gold);
        self.graphics.text_crisp(
            "日出",
            Rect::xywh(pad + 16.0, pad - 1.0, w - pad * 2.0 - 46.0, 18.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );
        // Large tabular sunrise time
        self.graphics.text_crisp(
            &wx.sunrise,
            Rect::xywh(pad, pad + 19.0, w - pad * 2.0, 36.0),
            Font::Clock,
            p.ink,
            false,
            p.light,
        );

        // Smooth solar arc curve across horizon
        let arc_l = pad + 2.0;
        let arc_r = w - pad - 2.0;
        let arc_w = (arc_r - arc_l).max(40.0);
        let horizon_y = h * 0.66;
        let amp = (h * 0.16).clamp(16.0, 32.0);
        self.graphics.line(
            (arc_l, horizon_y),
            (arc_r, horizon_y),
            1.0,
            D2D1_COLOR_F {
                a: if p.light { 0.22 } else { 0.24 },
                ..p.ink
            },
        );

        let steps = 28usize;
        let arc_y = |t: f32| -> f32 {
            // Cosine wave crossing horizon cleanly at t=0.15 and t=0.85
            let phase = (t - 0.5) * std::f32::consts::TAU * 0.72;
            horizon_y - amp * phase.cos()
        };
        let mut prev = (arc_l, arc_y(0.0));
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let cur = (arc_l + arc_w * t, arc_y(t));
            let above = prev.1 <= horizon_y && cur.1 <= horizon_y;
            self.graphics.line(
                prev,
                cur,
                if above { 2.2 } else { 1.4 },
                if above {
                    gold
                } else {
                    D2D1_COLOR_F { a: 0.34, ..p.muted }
                },
            );
            prev = cur;
        }
        // Glowing sun marker dot along the arc
        let sun_x = arc_l + arc_w * prog;
        let sun_y = arc_y(prog);
        if is_day {
            self.graphics
                .fill_circle(sun_x, sun_y, 7.5, color(0xFBBF24, 0.28));
            self.graphics
                .fill_circle(sun_x, sun_y, 4.2, color(0xFFFBEB, 1.0));
        } else {
            self.graphics
                .fill_circle(sun_x, sun_y, 3.6, color(0xCBD5E1, 0.90));
        }

        // Bottom sunset readout
        self.graphics.text_crisp(
            &format!("日落：{}", wx.sunset),
            Rect::xywh(pad, h - pad - 18.0, w - pad * 2.0, 18.0),
            Font::Small,
            p.muted,
            false,
            p.light,
        );
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// macOS 26/27 Batteries Widget (This PC + connected 2.4G/Bluetooth wireless peripherals).
    fn draw_batteries(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let pad = 16.0;
        let (pc_bat, pc_charging, peripherals) =
            if let FrameRuntimeSnapshot::Batteries(snap) = std::mem::take(&mut self.frame_rt) {
                (snap.pc_bat, snap.pc_charging, snap.peripherals)
            } else {
                (None, false, Vec::new())
            };

        let row_h = 34.0;
        let mut y = pad;

        // Row 0: This PC
        let pc_status = match (pc_bat, pc_charging) {
            (Some(pct), true) => format!("充电中 {pct}%"),
            (Some(pct), false) => format!("{pct}%"),
            (None, _) => "电源已接通".to_owned(),
        };
        self.graphics
            .border_width(Rect::xywh(pad, y + 8.0, 18.0, 13.0), 2.5, 1.4, p.ink);
        self.graphics
            .line((pad + 5.0, y + 23.0), (pad + 13.0, y + 23.0), 1.4, p.ink);
        self.graphics.text_crisp(
            "此电脑",
            Rect::xywh(pad + 26.0, y + 5.0, w * 0.45, 22.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
        self.graphics.text_right(
            &pc_status,
            Rect::xywh(w * 0.48, y + 6.0, w * 0.52 - pad, 20.0),
            Font::Small,
            if pc_charging {
                color(0x34D399, 0.96)
            } else {
                p.muted
            },
        );
        y += row_h;
        self.graphics.line(
            (pad, y),
            (w - pad, y),
            0.85,
            D2D1_COLOR_F {
                a: if p.light { 0.11 } else { 0.12 },
                ..p.ink
            },
        );
        y += 6.0;

        if peripherals.is_empty() {
            self.graphics.text_crisp(
                "暂未检测到无线外设（蓝牙 / 2.4G）",
                Rect::xywh(pad, y + 12.0, w - pad * 2.0, 24.0),
                Font::Small,
                p.muted,
                true,
                p.light,
            );
        } else {
            let max_rows = (((h - pad - y) / row_h).floor() as usize).clamp(1, 5);
            for (idx, dev) in peripherals.iter().take(max_rows).enumerate() {
                let ry = y + idx as f32 * row_h;
                let cy = ry + row_h * 0.5;
                self.graphics
                    .peripheral_icon(dev.kind, pad + 9.0, cy, 0.92, p.ink);
                let pct_w = 42.0;
                let glyph_w = 24.0;
                let name_w = (w - pad * 2.0 - 26.0 - pct_w - glyph_w - 14.0).max(60.0);
                self.graphics.text_crisp(
                    &dev.name,
                    Rect::xywh(pad + 26.0, ry + 5.0, name_w, 22.0),
                    Font::Ui,
                    p.ink,
                    false,
                    p.light,
                );
                let fill_col = if dev.battery_percent <= 20 {
                    color(0xF87171, 0.95)
                } else if dev.battery_percent <= 40 {
                    color(0xFBBF24, 0.95)
                } else {
                    color(0x34D399, 0.95)
                };
                self.graphics.text_right(
                    &format!("{}%", dev.battery_percent),
                    Rect::xywh(w - pad - glyph_w - pct_w - 6.0, ry + 6.0, pct_w, 20.0),
                    Font::MicroMono,
                    p.ink,
                );
                // Crisp horizontal battery icon
                let bx = w - pad - glyph_w;
                let by = cy - 5.5;
                self.graphics.border_width(
                    Rect::xywh(bx, by, 21.0, 11.0),
                    3.0,
                    1.2,
                    D2D1_COLOR_F { a: 0.65, ..p.ink },
                );
                self.graphics.rounded(
                    Rect::xywh(bx + 21.5, cy - 2.2, 2.0, 4.4),
                    1.0,
                    D2D1_COLOR_F { a: 0.65, ..p.ink },
                );
                let inner_w = (17.0 * (f32::from(dev.battery_percent) / 100.0)).clamp(2.0, 17.0);
                self.graphics
                    .rounded(Rect::xywh(bx + 2.0, by + 2.0, inner_w, 7.0), 1.8, fill_col);

                if idx + 1 < max_rows.min(peripherals.len()) {
                    self.graphics.line(
                        (pad + 26.0, ry + row_h - 0.5),
                        (w - pad, ry + row_h - 0.5),
                        0.75,
                        D2D1_COLOR_F { a: 0.08, ..p.ink },
                    );
                }
            }
        }
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// macOS 26/27 World Clock Widget (multi-city tabular times or mini analog watch dials).
    fn draw_world_clock(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 16.0;
        let local_now = current_clock_datetime(&xz_core::ClockModuleConfig::default());
        let cities = default_world_clock_cities(&self.config);
        self.graphics.text_crisp(
            xz_core::tr(lang, "世界时钟", "World Clock"),
            Rect::xywh(pad, pad - 2.0, w - pad * 2.0 - 52.0, 18.0),
            Font::Small,
            p.accent,
            false,
            p.light,
        );
        let mode_r = Rect::xywh(w - pad - 44.0, pad - 3.0, 44.0, 18.0);
        if hover_t > 0.05 || self.world_clock_analog {
            self.graphics.rounded(
                mode_r,
                9.0,
                D2D1_COLOR_F {
                    a: if p.light { 0.09 } else { 0.12 },
                    ..p.ink
                },
            );
            self.graphics.text(
                if self.world_clock_analog {
                    xz_core::tr(lang, "数字", "List")
                } else {
                    xz_core::tr(lang, "表盘", "Dials")
                },
                mode_r,
                Font::MicroMono,
                p.ink,
                true,
            );
        }
        self.hits.push(HitZone {
            rect: mode_r,
            action: HitAction::WorldClockToggleMode,
        });

        let list_top = pad + 24.0;
        if self.world_clock_analog {
            let count = cities.len().clamp(1, 4);
            let cols = count.min(4);
            let gap = 8.0;
            let cell_w = ((w - pad * 2.0) - gap * (cols - 1) as f32) / cols as f32;
            let dial_r = (cell_w * 0.42)
                .min((h - list_top - 42.0) * 0.46)
                .clamp(18.0, 32.0);
            for (i, (label, offset_min)) in cities.iter().take(4).enumerate() {
                let x = pad + i as f32 * (cell_w + gap);
                let cx = x + cell_w * 0.5;
                let cy = list_top + dial_r + 6.0;
                let cfg = xz_core::ClockModuleConfig {
                    timezone: xz_core::ClockTimezone::UtcOffset {
                        minutes: *offset_min,
                        label: (*label).to_owned(),
                    },
                    use_24h: true,
                    show_seconds: false,
                    show_tz_tag: false,
                };
                let dt = current_clock_datetime(&cfg);
                let is_day = (6..19).contains(&dt.hour24);
                self.graphics.fill_circle(
                    cx,
                    cy,
                    dial_r,
                    if is_day {
                        color(0xF8FAFC, if p.light { 0.72 } else { 0.18 })
                    } else {
                        color(0x0B101A, if p.light { 0.16 } else { 0.36 })
                    },
                );
                self.graphics
                    .stroke_circle(cx, cy, dial_r, 1.0, D2D1_COLOR_F { a: 0.22, ..p.ink });
                let min_f = f32::from(dt.minute);
                let hr_f = f32::from(dt.hour24 % 12) + min_f / 60.0;
                let hr_ang = hr_f * std::f32::consts::TAU / 12.0 - std::f32::consts::FRAC_PI_2;
                let min_ang = min_f * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;
                self.graphics.line(
                    (cx, cy),
                    (
                        cx + hr_ang.cos() * dial_r * 0.52,
                        cy + hr_ang.sin() * dial_r * 0.52,
                    ),
                    2.0,
                    p.ink,
                );
                self.graphics.line(
                    (cx, cy),
                    (
                        cx + min_ang.cos() * dial_r * 0.74,
                        cy + min_ang.sin() * dial_r * 0.74,
                    ),
                    1.4,
                    p.accent,
                );
                self.graphics.text_crisp(
                    label,
                    Rect::xywh(x, cy + dial_r + 5.0, cell_w, 16.0),
                    Font::Small,
                    p.ink,
                    true,
                    p.light,
                );
                self.graphics.text(
                    &format!("{:02}:{:02}", dt.hour24, dt.minute),
                    Rect::xywh(x, cy + dial_r + 21.0, cell_w, 14.0),
                    Font::MicroMono,
                    p.muted,
                    true,
                );
            }
            self.draw_hover_corner_controls(w, p, hover_t);
            return;
        }
        let count = cities.len().clamp(1, 4);
        let row_h = ((h - pad - list_top) / count as f32).clamp(28.0, 44.0);
        for (i, (label, offset_min)) in cities.iter().take(4).enumerate() {
            let y = list_top + i as f32 * row_h;
            let cy = y + row_h * 0.5;
            let cfg = xz_core::ClockModuleConfig {
                timezone: xz_core::ClockTimezone::UtcOffset {
                    minutes: *offset_min,
                    label: (*label).to_owned(),
                },
                use_24h: self.app_cfg.personalization.clock.use_24h,
                show_seconds: false,
                show_tz_tag: false,
            };
            let dt = current_clock_datetime(&cfg);
            let is_day = (6..19).contains(&dt.hour24);
            self.graphics.fill_circle(
                pad + 5.0,
                cy,
                3.5,
                if is_day {
                    color(0xFBBF24, 0.92)
                } else {
                    color(0x94A3B8, 0.78)
                },
            );
            self.graphics.text_crisp(
                label,
                Rect::xywh(pad + 16.0, y + 3.0, 96.0, row_h - 6.0),
                Font::Ui,
                p.ink,
                false,
                p.light,
            );
            // Exact UTC offset difference against local system timezone (handles cross-day offsets)
            let rel = format_world_clock_relative_offset(*offset_min, local_now.offset_minutes());
            self.graphics.text_crisp(
                &rel,
                Rect::xywh(pad + 108.0, y + 4.0, 56.0, row_h - 8.0),
                Font::MicroMono,
                p.muted,
                false,
                p.light,
            );
            self.graphics.text_right(
                &format!("{:02}:{:02}", dt.hour24, dt.minute),
                Rect::xywh(w - pad - 88.0, y + 2.0, 88.0, row_h - 4.0),
                Font::BoldMono,
                p.ink,
            );
            if i + 1 < count {
                self.graphics.line(
                    (pad + 16.0, y + row_h - 0.5),
                    (w - pad, y + row_h - 0.5),
                    0.75,
                    D2D1_COLOR_F {
                        a: if p.light { 0.08 } else { 0.09 },
                        ..p.ink
                    },
                );
            }
        }
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// Reference Image 1 top 4-metric ultra-compact Liquid Glass capsule bar.
    fn draw_compact_stats(&mut self, w: f32, h: f32, p: Palette) {
        let (cpu, gpu, ram, disk) = match &self.frame_rt {
            FrameRuntimeSnapshot::CompactStats {
                cpu,
                gpu,
                ram,
                disk,
            } => (*cpu, *gpu, *ram, *disk),
            _ => (18.0, 12.0, 42.0, 8.0),
        };

        let metrics = [
            ("CPU", cpu, color(0x3B82F6, 0.96)),
            ("GPU", gpu, color(0x22C55E, 0.96)),
            ("RAM", ram, color(0x818CF8, 0.96)),
            ("I/O", disk, color(0xF59E0B, 0.96)),
        ];
        let pad_x = if w < 290.0 { 12.0 } else { 16.0 };
        let gap = if w < 290.0 { 8.0 } else { 12.0 };
        let slot_w = ((w - pad_x * 2.0 - gap * 3.0) / 4.0).max(28.0);
        let top_y = (h * 0.5 - 16.0).max(6.0);

        for (i, (tag, pct, col)) in metrics.iter().enumerate() {
            let x = pad_x + i as f32 * (slot_w + gap);
            self.graphics.rounded(
                Rect::xywh(x, top_y + 4.0, 9.0, 9.0),
                3.0,
                D2D1_COLOR_F { a: 0.88, ..*col },
            );
            self.graphics.text_crisp(
                &format!("{pct:.0}%"),
                Rect::xywh(x + 13.0, top_y, slot_w - 13.0, 18.0),
                Font::BoldMono,
                p.ink,
                false,
                p.light,
            );
            let bar_y = top_y + 22.0;
            self.graphics.rounded(
                Rect::xywh(x, bar_y, slot_w, 3.6),
                1.8,
                D2D1_COLOR_F {
                    a: if p.light { 0.16 } else { 0.18 },
                    ..p.ink
                },
            );
            self.graphics.rounded(
                Rect::xywh(x, bar_y, (slot_w * (*pct / 100.0)).max(5.0), 3.6),
                1.8,
                *col,
            );
            let _ = tag;
        }
        self.hits.push(HitZone {
            rect: Rect::xywh(0.0, 0.0, w, h),
            action: HitAction::OpenTaskManager,
        });
    }

    /// macOS 27 Quick Controls Center Tile Widget (6 circular glass toggles + brightness/volume pills).
    fn draw_quick_controls(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 14.0;
        let (muted, vol_pct) = match &self.frame_rt {
            FrameRuntimeSnapshot::QuickControls { muted, vol_pct } => (*muted, *vol_pct),
            _ => (false, 50),
        };
        let dnd_active = self.app_cfg.notifications.suppress_system_toasts;
        let bright_sub = self
            .quick_brightness_pct
            .map(|pct| format!("{pct}%"))
            .unwrap_or_else(|| xz_core::tr(lang, "点击/滚轮", "Tap/Scroll").to_owned());
        let tiles = [
            (
                xz_core::tr(lang, "静音", "Mute"),
                if muted {
                    xz_core::tr(lang, "已静音", "Muted").to_owned()
                } else {
                    format!("{vol_pct}%")
                },
                muted,
                HitAction::QuickToggleMute,
            ),
            (
                xz_core::tr(lang, "勿扰", "DND"),
                if dnd_active {
                    xz_core::tr(lang, "已接管", "Active").to_owned()
                } else {
                    xz_core::tr(lang, "关闭", "Off").to_owned()
                },
                dnd_active,
                HitAction::QuickToggleDnd,
            ),
            (
                xz_core::tr(lang, "锁屏", "Lock"),
                xz_core::tr(lang, "安全锁定", "Lock PC").to_owned(),
                false,
                HitAction::QuickLockScreen,
            ),
            (
                xz_core::tr(lang, "置顶", "Pin"),
                if self.config.always_on_top {
                    xz_core::tr(lang, "已置顶", "Top").to_owned()
                } else {
                    xz_core::tr(lang, "桌面层", "Desk").to_owned()
                },
                self.config.always_on_top,
                HitAction::QuickToggleTopmost,
            ),
            (
                xz_core::tr(lang, "亮度", "Bright"),
                bright_sub,
                false,
                HitAction::QuickBrightnessStep(15),
            ),
            (
                xz_core::tr(lang, "设置", "Settings"),
                xz_core::tr(lang, "打开中心", "Open").to_owned(),
                false,
                HitAction::QuickOpenSettings,
            ),
        ];

        let cols: usize = if w >= 260.0 { 3 } else { 2 };
        let show_count: usize = if h >= 176.0 || w >= 260.0 { 6 } else { 4 };
        let rows = show_count.div_ceil(cols);
        let gap = 8.0;
        let cell_w = (w - pad * 2.0 - gap * (cols - 1) as f32) / cols as f32;
        let cell_h = (h - pad * 2.0 - gap * (rows - 1) as f32) / rows as f32;

        for (idx, (title, sub, active, action)) in tiles.into_iter().take(show_count).enumerate() {
            let col = idx % cols;
            let row = idx / cols;
            let cell = Rect::xywh(
                pad + col as f32 * (cell_w + gap),
                pad + row as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            );
            if idx == 4 {
                self.quick_brightness_rect = Some(cell);
            }
            let bg_alpha = self.button_surface_alpha(
                cell,
                &action,
                0.0,
                if p.light { 0.08 } else { 0.11 },
                if p.light { 0.16 } else { 0.20 },
            );
            if bg_alpha > 0.005 {
                // Concentric inner corner radius: 24dp card - 14dp pad = 10dp.
                self.graphics.rounded(
                    cell,
                    10.0,
                    D2D1_COLOR_F {
                        a: bg_alpha,
                        ..p.ink
                    },
                );
            }
            let pressed = self.is_action_pressed(&action);
            let circle_d = (cell_w.min(cell_h) * 0.44).clamp(26.0, 36.0)
                * if pressed { 0.94 } else { 1.0 };
            let cx = cell.left + cell_w * 0.5;
            let cy = cell.top + circle_d * 0.5 + 3.0;
            let badge_fill = if active {
                color(0x1677FF, if pressed { 0.80 } else { 0.94 })
            } else {
                D2D1_COLOR_F {
                    a: if pressed {
                        0.24
                    } else if p.light {
                        0.12
                    } else {
                        0.15
                    },
                    ..p.ink
                }
            };
            self.graphics
                .fill_circle(cx, cy, circle_d * 0.5, badge_fill);
            let icon_col = if active { color(0xFFFFFF, 1.0) } else { p.ink };
            let isc = self.button_icon_scale(&action, 0.82);
            let icon = match idx {
                0 => {
                    if muted {
                        Icon::VolumeMuted
                    } else {
                        Icon::Volume
                    }
                }
                1 => Icon::Moon,
                2 => Icon::Lock,
                3 => Icon::Pin,
                4 => Icon::Sun,
                _ => Icon::Settings,
            };
            self.graphics.symbol(icon, cx, cy, isc, icon_col);
            self.graphics.text_crisp(
                title,
                Rect::xywh(cell.left, cy + circle_d * 0.5 + 2.0, cell_w, 15.0),
                Font::Small,
                p.ink,
                true,
                p.light,
            );
            if cell_h >= 64.0 {
                self.graphics.text_crisp(
                    &sub,
                    Rect::xywh(cell.left, cy + circle_d * 0.5 + 16.0, cell_w, 13.0),
                    Font::MicroMono,
                    p.muted,
                    true,
                    p.light,
                );
            }
            self.hits.push(HitZone { rect: cell, action });
        }
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    /// macOS 26/27 Photos Memories Glass Frame Widget (full-bleed rounded photo + hover nav & pause).
    fn draw_photos(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let inset = 6.0;
        let frame = Rect::xywh(inset, inset, w - inset * 2.0, h - inset * 2.0);
        self.graphics.album(frame, 18.0, p.well);
        self.hits.push(HitZone {
            rect: frame,
            action: HitAction::PhotoNext,
        });

        let caption = if let Some(path) = self
            .photo_paths
            .get(self.photo_index % self.photo_paths.len().max(1))
        {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("精选回忆");
            format!(
                "{}  ·  {}/{}{}",
                truncate_label(name, 12),
                (self.photo_index % self.photo_paths.len().max(1)) + 1,
                self.photo_paths.len().max(1),
                if self.photos_paused { " · 停" } else { "" }
            )
        } else {
            "照片精选 · 右键选择照片文件夹".to_owned()
        };

        if hover_t > 0.08 && self.photo_paths.len() > 1 {
            let prev_r = Rect::xywh(12.0, h * 0.5 - 14.0, 26.0, 28.0);
            let next_r = Rect::xywh(w - 38.0, h * 0.5 - 14.0, 26.0, 28.0);
            let pause_r = Rect::xywh(14.0, 12.0, 28.0, 22.0);
            let bg = color(0x0B101A, (0.58 * hover_t).clamp(0.0, 0.62));
            let fg = color(0xF8FAFC, (0.95 * hover_t).clamp(0.0, 0.96));
            self.graphics.rounded(prev_r, 13.0, bg);
            self.graphics.text("‹", prev_r, Font::Title, fg, true);
            self.graphics.rounded(next_r, 13.0, bg);
            self.graphics.text("›", next_r, Font::Title, fg, true);
            self.graphics.rounded(pause_r, 11.0, bg);
            self.graphics.text(
                if self.photos_paused { "▶" } else { "||" },
                pause_r,
                Font::MicroMono,
                fg,
                true,
            );
            self.hits.push(HitZone {
                rect: prev_r,
                action: HitAction::PhotoPrev,
            });
            self.hits.push(HitZone {
                rect: next_r,
                action: HitAction::PhotoNext,
            });
            self.hits.push(HitZone {
                rect: pause_r,
                action: HitAction::PhotoTogglePause,
            });
        }

        let cap_r = Rect::xywh(14.0, h - 34.0, (w - 28.0).max(80.0), 22.0);
        self.graphics.rounded(cap_r, 11.0, color(0x0B101A, 0.52));
        self.graphics.text_crisp(
            &caption,
            Rect::xywh(
                cap_r.left + 10.0,
                cap_r.top,
                cap_r.right - cap_r.left - 20.0,
                22.0,
            ),
            Font::Small,
            color(0xF8FAFC, 0.96),
            false,
            false,
        );
        self.draw_hover_corner_controls(w, p, hover_t);
    }
}
