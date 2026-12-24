// iOS 27 Adaptive Smart Stack floating widget (`builtin.widget_stack`) + Weather City Search dialog.

const STACK_CANDIDATES: [(&str, &str, &str); 18] = [
    ("builtin.weather", "天气预报", "Weather"),
    ("builtin.clock_calendar", "时钟日历", "Clock & Cal"),
    ("builtin.notifications", "通知中心", "Notifications"),
    ("builtin.gemini_chat", "Gemini AI", "Gemini AI"),
    ("builtin.compact_stats", "紧凑性能", "Compact Stats"),
    ("builtin.mini_media", "音乐微件", "Mini Media"),
    ("builtin.focus_timer", "专注计时", "Focus Timer"),
    ("builtin.storage", "磁盘存储", "Storage"),
    ("builtin.countdown", "倒数日程", "Countdown"),
    ("builtin.clipboard", "剪贴板", "Clipboard"),
    ("builtin.sticky_note", "液态便签", "Sticky Note"),
    ("builtin.app_launcher", "快捷启动", "App Launcher"),
    ("builtin.batteries", "设备电量", "Batteries"),
    ("builtin.sun_arc", "日出日落", "Sun Arc"),
    ("builtin.world_clock", "世界时钟", "World Clock"),
    ("builtin.quick_controls", "快捷控制", "Quick Controls"),
    ("builtin.sys_monitor", "性能监控", "Sys Monitor"),
    ("builtin.photos", "照片精选", "Photos"),
];

pub(crate) fn default_stack_items() -> Vec<String> {
    vec![
        "builtin.weather".to_owned(),
        "builtin.clock_calendar".to_owned(),
        "builtin.compact_stats".to_owned(),
        "builtin.mini_media".to_owned(),
    ]
}

/// Returns `true` when the child widget owns vertical mouse-wheel scrolling internally
/// (Notifications list, Calendar month scroll, Todo list, FileBox scroll).
#[allow(dead_code)]
pub(crate) fn stack_child_consumes_wheel(child: BuiltinWidgetKind) -> bool {
    matches!(
        child,
        BuiltinWidgetKind::Notifications
            | BuiltinWidgetKind::ClockCalendar
            | BuiltinWidgetKind::NotesTodo
            | BuiltinWidgetKind::FileBox
            | BuiltinWidgetKind::Clipboard
            | BuiltinWidgetKind::StickyNote
            | BuiltinWidgetKind::Storage
            | BuiltinWidgetKind::Countdown
            | BuiltinWidgetKind::MiniMedia
    )
}

impl DesktopWidgetState {
    fn ensure_stack_items(&mut self) {
        if self.config.stack_items.is_empty() {
            self.config.stack_items = default_stack_items();
            self.config.stack_active_index = 0;
        }
        self.config.stack_items.retain(|id| {
            BuiltinWidgetKind::parse(id).is_some_and(|k| k != BuiltinWidgetKind::WidgetStack)
        });
        if self.config.stack_items.is_empty() {
            self.config.stack_items = default_stack_items();
        }
        self.config.stack_active_index %= self.config.stack_items.len();
    }

    fn active_stack_child(&self) -> BuiltinWidgetKind {
        self.config
            .stack_items
            .get(self.config.stack_active_index)
            .and_then(|id| BuiltinWidgetKind::parse(id))
            .unwrap_or(BuiltinWidgetKind::Weather)
    }

    fn effective_kind(&self) -> BuiltinWidgetKind {
        if self.kind == BuiltinWidgetKind::WidgetStack {
            self.active_stack_child()
        } else {
            self.kind
        }
    }

    fn switch_stack_page(&mut self, delta: isize) {
        self.ensure_stack_items();
        let len = self.config.stack_items.len();
        if len <= 1 {
            return;
        }
        let next =
            (self.config.stack_active_index as isize + delta).rem_euclid(len as isize) as usize;
        self.select_stack_index(next);
    }

    fn select_stack_index(&mut self, idx: usize) {
        self.ensure_stack_items();
        if self.config.stack_items.is_empty() {
            return;
        }
        let next = idx % self.config.stack_items.len();
        if next == self.config.stack_active_index {
            return;
        }
        let dir = if next > self.config.stack_active_index {
            1.0
        } else {
            -1.0
        };
        self.config.stack_active_index = next;
        self.scroll = 0.0;
        self.scroll_spring = SpringChannel::new(0.0);
        self.stack_slide_spring.value = dir * 24.0;
        self.stack_slide_spring.target = 0.0;
        self.stack_slide_spring.velocity = -dir * 120.0;

        // Page changes animate content only. Keep the user's existing frame and resize targets.
        let child = self.active_stack_child();
        if child != BuiltinWidgetKind::GeminiChat && self.ai_input_focused {
            self.set_ai_input_focus(false);
        }
        self.last_step = Instant::now();

        if matches!(
            child,
            BuiltinWidgetKind::Weather | BuiltinWidgetKind::SunArc
        ) {
            self.spawn_weather_fetch(false);
        } else if child == BuiltinWidgetKind::Notifications {
            self.reload_shared_notifications();
        } else if child == BuiltinWidgetKind::GeminiChat {
            self.reload_shared_ai_chat();
        } else if child == BuiltinWidgetKind::Photos {
            self.load_current_photo_bytes();
        }
        self.persist();
    }

    /// Returns the dedicated right-edge pagination dots wheel hit zone for Smart Stack.
    pub(crate) fn stack_dots_zone(&self, w: f32, h: f32) -> Rect {
        let count = self.config.stack_items.len().max(1);
        let dot_step = 11.5_f32;
        let rail_h = ((count as f32) * dot_step + 22.0).clamp(44.0, (h - 24.0).max(44.0));
        let top = ((h - rail_h) * 0.5).max(12.0);
        Rect::xywh((w - 26.0).max(0.0), top, 26.0, rail_h)
    }

    fn draw_widget_stack(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        self.ensure_stack_items();
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);

        if self.stack_editing {
            self.draw_stack_editor(w, h, p, lang);
            return;
        }

        let child = self.active_stack_child();
        // Render the active child inside the unified stack frame (leaving 22dp right gutter for dots rail)
        let content_w = (w - 22.0).max(160.0);
        match child {
            BuiltinWidgetKind::Weather => self.draw_weather(content_w, h, p, hover_t),
            BuiltinWidgetKind::ClockCalendar => self.draw_clock_calendar(content_w, h, p, hover_t),
            BuiltinWidgetKind::Notifications => {
                self.draw_notifications_widget(content_w, h, p, hover_t)
            }
            BuiltinWidgetKind::GeminiChat => self.draw_gemini_chat_widget(content_w, h, p, hover_t),
            BuiltinWidgetKind::CompactStats => self.draw_compact_stats(content_w, h, p),
            BuiltinWidgetKind::MiniMedia => self.draw_mini_media(content_w, h, p, hover_t),
            BuiltinWidgetKind::Batteries => self.draw_batteries(content_w, h, p, hover_t),
            BuiltinWidgetKind::SunArc => self.draw_sun_arc(content_w, h, p, hover_t),
            BuiltinWidgetKind::WorldClock => self.draw_world_clock(content_w, h, p, hover_t),
            BuiltinWidgetKind::QuickControls => self.draw_quick_controls(content_w, h, p, hover_t),
            BuiltinWidgetKind::Photos => self.draw_photos(content_w, h, p, hover_t),
            BuiltinWidgetKind::FocusTimer => self.draw_focus_timer(content_w, h, p, hover_t),
            BuiltinWidgetKind::Storage => self.draw_storage(content_w, h, p, hover_t),
            BuiltinWidgetKind::Countdown => self.draw_countdown(content_w, h, p, hover_t),
            BuiltinWidgetKind::Clipboard => self.draw_clipboard_widget(content_w, h, p, hover_t),
            BuiltinWidgetKind::StickyNote => self.draw_sticky_note(content_w, h, p, hover_t),
            BuiltinWidgetKind::AppLauncher => self.draw_app_launcher(content_w, h, p, hover_t),
            BuiltinWidgetKind::SysMonitor => {
                let body = Rect::xywh(14.0, 14.0, content_w - 24.0, (h - 24.0).max(40.0));
                self.draw_sys_monitor(body, p);
            }
            BuiltinWidgetKind::NotesTodo => {
                let body = Rect::xywh(14.0, 14.0, content_w - 24.0, (h - 24.0).max(40.0));
                self.draw_notes_todo(body, p);
            }
            BuiltinWidgetKind::FileBox => {
                let body = Rect::xywh(14.0, 14.0, content_w - 24.0, (h - 24.0).max(40.0));
                self.draw_file_box(body, p);
            }
            BuiltinWidgetKind::DesktopLyrics | BuiltinWidgetKind::WidgetStack => {}
        }

        // Right-edge iOS 27 Smart Stack vertical pagination dots + dedicated hover wheel rail
        let count = self.config.stack_items.len();
        if count > 1 {
            let rail = self.stack_dots_zone(w, h);
            let rail_hov = self.pointer.is_some_and(|(px, py)| rail.contains(px, py));
            if rail_hov || hover_t > 0.12 {
                let pill_r = Rect::xywh(
                    w - 19.0,
                    rail.top + 3.0,
                    14.0,
                    (rail.bottom - rail.top - 6.0).max(28.0),
                );
                self.graphics.rounded(
                    pill_r,
                    7.0,
                    D2D1_COLOR_F {
                        a: if rail_hov { 0.22 } else { 0.08 * hover_t },
                        ..p.ink
                    },
                );
            }
            let dot_step = 11.5_f32;
            let total_h = (count.saturating_sub(1)) as f32 * dot_step;
            let start_y = (h * 0.5 - total_h * 0.5).max(18.0);
            let dot_x = w - 12.0;
            for i in 0..count {
                let cy = start_y + i as f32 * dot_step;
                let active = i == self.config.stack_active_index;
                let r = if active {
                    3.5
                } else if rail_hov {
                    2.5
                } else {
                    2.2
                };
                self.graphics.fill_circle(
                    dot_x,
                    cy,
                    r,
                    if active {
                        p.accent
                    } else {
                        D2D1_COLOR_F {
                            a: if rail_hov {
                                0.56
                            } else if hover_t > 0.1 {
                                0.42
                            } else {
                                0.24
                            },
                            ..p.ink
                        }
                    },
                );
                self.hits.push(HitZone {
                    rect: Rect::xywh(dot_x - 8.0, cy - 5.5, 16.0, 11.0),
                    action: HitAction::StackSelect(i),
                });
            }
        }
        // Smart Stack edit action is integrated into the top-center micro-pill and right-click menu
        // so bottom child controls are never obscured.
        self.draw_hover_corner_controls(w, p, hover_t);
    }

    fn draw_stack_editor(&mut self, w: f32, h: f32, p: Palette, lang: xz_core::UiLang) {
        let pad = 14.0;
        self.graphics.text_crisp(
            xz_core::tr(lang, "编辑智能堆叠组件", "Edit Smart Stack"),
            Rect::xywh(pad, 12.0, w - 90.0, 22.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );
        let done_r = Rect::xywh(w - pad - 52.0, 11.0, 52.0, 22.0);
        self.graphics.rounded(done_r, 11.0, p.accent);
        self.graphics.text(
            xz_core::tr(lang, "完成", "Done"),
            done_r,
            Font::Small,
            color(0xFFFFFF, 1.0),
            true,
        );
        self.hits.push(HitZone {
            rect: done_r,
            action: HitAction::StackToggleEdit,
        });

        let viewport = Rect::xywh(pad, 40.0, w - pad * 2.0, (h - 52.0).max(80.0));
        let row_h = 28.0;
        let max_scroll = ((STACK_CANDIDATES.len() as f32) * (row_h + 4.0)
            - (viewport.bottom - viewport.top))
            .max(0.0);
        self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
        let scroll_y = self.scroll.clamp(0.0, max_scroll);
        let mut y = viewport.top - scroll_y;

        self.graphics.with_clip(viewport, || {
            for (id, zh, en) in STACK_CANDIDATES {
                let r = Rect::xywh(viewport.left, y, viewport.right - viewport.left, row_h);
                y += row_h + 4.0;
                if r.bottom < viewport.top || r.top > viewport.bottom {
                    continue;
                }
                let pos = self.config.stack_items.iter().position(|x| x == id);
                let included = pos.is_some();
                self.graphics.rounded(
                    r,
                    10.0,
                    D2D1_COLOR_F {
                        a: if included { 0.16 } else { 0.06 },
                        ..if included { p.accent } else { p.ink }
                    },
                );
                // Check indicator
                let chk = Rect::xywh(r.left + 8.0, r.top + 6.0, 16.0, 16.0);
                self.graphics.rounded(
                    chk,
                    8.0,
                    if included {
                        p.accent
                    } else {
                        D2D1_COLOR_F { a: 0.16, ..p.ink }
                    },
                );
                if included {
                    self.graphics
                        .text("✓", chk, Font::MicroMono, color(0xFFFFFF, 1.0), true);
                }
                let label = if let Some(idx) = pos {
                    format!("{}. {}", idx + 1, xz_core::tr(lang, zh, en))
                } else {
                    xz_core::tr(lang, zh, en).to_owned()
                };
                self.graphics.text_crisp(
                    &label,
                    Rect::xywh(chk.right + 8.0, r.top, r.right - chk.right - 64.0, row_h),
                    Font::Small,
                    p.ink,
                    false,
                    p.light,
                );
                if let Some(hit_r) = intersect_rect(r, viewport) {
                    self.hits.push(HitZone {
                        rect: hit_r,
                        action: HitAction::StackToggleMember(id.to_owned()),
                    });
                }
                if let Some(idx) = pos {
                    if idx > 0 {
                        let up_r = Rect::xywh(r.right - 46.0, r.top + 4.0, 20.0, 20.0);
                        self.graphics
                            .rounded(up_r, 6.0, D2D1_COLOR_F { a: 0.14, ..p.ink });
                        self.graphics.text("↑", up_r, Font::MicroMono, p.ink, true);
                        if let Some(hit_r) = intersect_rect(up_r, viewport) {
                            self.hits.push(HitZone {
                                rect: hit_r,
                                action: HitAction::StackMoveMember(idx, -1),
                            });
                        }
                    }
                    if idx + 1 < self.config.stack_items.len() {
                        let dn_r = Rect::xywh(r.right - 23.0, r.top + 4.0, 20.0, 20.0);
                        self.graphics
                            .rounded(dn_r, 6.0, D2D1_COLOR_F { a: 0.14, ..p.ink });
                        self.graphics.text("↓", dn_r, Font::MicroMono, p.ink, true);
                        if let Some(hit_r) = intersect_rect(dn_r, viewport) {
                            self.hits.push(HitZone {
                                rect: hit_r,
                                action: HitAction::StackMoveMember(idx, 1),
                            });
                        }
                    }
                }
            }
        });
    }

    /// Opens the iOS-style Weather Cities list, editor & instant search panel.
    fn open_weather_cities_manager(&mut self, focus_search: bool) {
        let lang_code = self.app_cfg.general.language.clone();
        let lang = xz_core::UiLang::from_code(&lang_code);
        let cfg = load_config();
        let dark_mode = !cfg
            .personalization
            .settings_liquid_tone
            .resolve_is_light(false);
        let provider = self.active_weather_provider();
        if let Some(res) = crate::liuli_dialog::show_liuli_weather_cities_dialog(
            self.hwnd,
            &lang_code,
            dark_mode,
            0x3B82F6,
            &self.config.saved_cities,
            self.config.active_city_index,
            &self.weather,
            provider,
            focus_search,
        ) {
            if res.changed {
                let prev_idx = self.config.active_city_index;
                let prev_weather = self.weather.clone();
                self.config.saved_cities = res.saved_cities;
                self.config.active_city_index =
                    res.active_city_index.min(self.config.saved_cities.len());
                let saved_opt = if self.config.active_city_index > 0 {
                    self.config
                        .saved_cities
                        .get(self.config.active_city_index - 1)
                        .cloned()
                } else {
                    None
                };
                self.config.city = saved_opt.as_ref().map(|c| c.name.clone());
                if let Some(cached) = xz_bridges::weather::load_cached_weather_for_city(
                    saved_opt.as_ref(),
                    None,
                    provider,
                ) {
                    self.weather = cached;
                } else if let Some(saved) = saved_opt.as_ref() {
                    let target_name = if !saved.display_name.trim().is_empty() {
                        saved.display_name.clone()
                    } else {
                        saved.name.clone()
                    };
                    self.weather.city = target_name.clone();
                    self.weather.location_detail = target_name;
                    self.weather.condition_text = "更新中...".to_owned();
                }
                if self.config.active_city_index != prev_idx {
                    let dir = if self.config.active_city_index > prev_idx {
                        1.0
                    } else {
                        -1.0
                    };
                    self.begin_weather_city_transition(
                        prev_weather,
                        prev_idx,
                        self.config.active_city_index,
                        dir,
                    );
                }
                self.persist();
                self.spawn_weather_fetch(false);
                let label = saved_opt
                    .map(|c| c.display_name)
                    .unwrap_or_else(|| xz_core::tr(lang, "我的位置", "My Location").to_owned());
                self.set_status(format!(
                    "{} {label}",
                    xz_core::tr(lang, "当前天气城市：", "Active city:")
                ));
            }
        }
    }

    /// Native Win32 live city search & add popup for the Weather widget.
    fn open_weather_city_search_dialog(&mut self) {
        self.open_weather_cities_manager(true);
    }
}
