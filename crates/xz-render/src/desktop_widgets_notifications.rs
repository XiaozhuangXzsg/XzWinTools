// iOS 26/27 Liquid Glass Notification Center floating widget (`builtin.notifications`).
// Two-way synchronized with the Dynamic Island via `data/notifications.toml` + Win32 broadcast.
// Interaction: Single-click smoothly expands/collapses card; Double-click activates the target
// Windows app (waking already-logged-in tray instances) and plays a slide-out collapse removal animation.

type NotificationLaunch = (String, xz_bridges::app_launcher::LaunchOutcome);

thread_local! {
    // Each widget has its own message loop. Only that thread may update its UI state.
    static PRUNED_NOTIFICATION_STORE: Cell<Option<(u64, usize)>> = const { Cell::new(None) };
    static NOTIFICATION_LAUNCHES: (mpsc::Sender<NotificationLaunch>, mpsc::Receiver<NotificationLaunch>) =
        mpsc::channel();
}

impl DesktopWidgetState {
    fn reload_shared_notifications(&mut self) {
        let store = xz_core::load_shared_notifications();
        if store.revision == self.notif_revision && store.items.len() == self.notif_items.len() {
            return;
        }
        self.apply_notification_store(store);
    }

    fn apply_notification_store(&mut self, store: xz_core::SharedNotificationStore) {
        self.notif_items = store.items;
        self.notif_revision = store.revision;
        self.prune_notification_state();
        self.enqueue_notif_icons();
    }

    fn prune_notification_state(&mut self) {
        let key = (self.notif_revision, self.notif_items.len());
        PRUNED_NOTIFICATION_STORE.set(Some(key));
        let ids: HashSet<_> = self.notif_items.iter().map(|rec| rec.id.as_str()).collect();
        self.notif_expanded.retain(|id| ids.contains(id.as_str()));
        self.notif_expand_progress
            .retain(|id, _| ids.contains(id.as_str()));
        self.notif_dismiss_progress
            .retain(|id, _| ids.contains(id.as_str()));
    }

    fn enqueue_notif_icons(&mut self) {
        let Some(tx) = &self.icon_req_tx else {
            return;
        };
        for rec in &self.notif_items {
            let key = notif_icon_cache_key(&rec.app_name, &rec.raw_source);
            if self.graphics.has_cached_icon(&key)
                || self.icon_inflight.contains(&key)
                || self.notif_icon_resolved.contains(&key)
            {
                continue;
            }
            self.icon_inflight.insert(key.clone());
            let _ = tx.send(IconReq::NotifApp {
                key,
                app_name: rec.app_name.clone(),
                raw_source: rec.raw_source.clone(),
            });
        }
    }

    fn toggle_notification_expand(&mut self, id: &str) {
        if self.notif_expanded.contains(id) {
            self.notif_expanded.remove(id);
        } else {
            self.notif_expanded.insert(id.to_owned());
        }
        self.notif_expand_progress.entry(id.to_owned()).or_insert(
            if self.notif_expanded.contains(id) {
                0.0
            } else {
                1.0
            },
        );
        self.last_step = Instant::now();
    }

    fn begin_dismiss_notification(&mut self, id: &str) {
        self.notif_dismiss_progress
            .entry(id.to_owned())
            .or_insert(0.001);
        self.last_step = Instant::now();
    }

    fn step_notification_animations(&mut self, dt: f32) -> bool {
        let mut moving = false;
        let speed = 1.0 - (-dt * 14.0).exp();
        for rec in &self.notif_items {
            let target = if self.notif_expanded.contains(&rec.id) {
                1.0_f32
            } else {
                0.0_f32
            };
            let cur = *self.notif_expand_progress.get(&rec.id).unwrap_or(&target);
            if (cur - target).abs() > 0.006 {
                let next = cur + (target - cur) * speed;
                self.notif_expand_progress.insert(rec.id.clone(), next);
                moving = true;
            } else if cur != target {
                self.notif_expand_progress.insert(rec.id.clone(), target);
            }
        }

        let mut completed = Vec::new();
        for (id, prog) in &mut self.notif_dismiss_progress {
            *prog = (*prog + dt * 4.4).min(1.0);
            moving = true;
            if *prog >= 0.995 {
                completed.push(id.clone());
            }
        }
        for id in completed {
            self.notif_dismiss_progress.remove(&id);
            self.remove_shared_notification_by_id(&id);
        }
        moving
    }

    fn notif_animations_active(&self) -> bool {
        if !self.notif_dismiss_progress.is_empty() {
            return true;
        }
        self.notif_items.iter().any(|rec| {
            let target = if self.notif_expanded.contains(&rec.id) {
                1.0_f32
            } else {
                0.0_f32
            };
            self.notif_expand_progress
                .get(&rec.id)
                .is_some_and(|&v| (v - target).abs() > 0.006)
        })
    }

    fn open_shared_notification(&mut self, id: &str) {
        let Some(rec) = self.notif_items.iter().find(|r| r.id == id).cloned() else {
            return;
        };
        let tx = NOTIFICATION_LAUNCHES.with(|(tx, _)| tx.clone());
        let hwnd = self.hwnd.0 as isize;
        let worker = std::thread::Builder::new()
            .name("xz-notification-launch".into())
            .spawn(move || {
                let outcome = xz_bridges::app_launcher::open_notification_target(
                    &rec.app_name,
                    &rec.raw_source,
                    &rec.title,
                    &rec.body,
                    rec.verify_url.as_deref(),
                    rec.from_phone_link,
                );
                if tx.send((rec.id, outcome)).is_ok() {
                    unsafe {
                        let _ = PostMessageW(HWND(hwnd as _), WM_NULL, WPARAM(0), LPARAM(0));
                    }
                }
            });
        if worker.is_err() {
            let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
            self.set_status(xz_core::tr(
                lang,
                "无法启动后台任务",
                "Could not start launch task",
            ));
        }
    }

    fn drain_notification_launches(&mut self) -> bool {
        NOTIFICATION_LAUNCHES.with(|(_, rx)| {
            let mut changed = false;
            for (id, outcome) in rx.try_iter() {
                if self.notif_items.iter().any(|rec| rec.id == id) {
                    self.finish_notification_launch(&id, outcome);
                    changed = true;
                }
            }
            changed
        })
    }

    fn finish_notification_launch(
        &mut self,
        id: &str,
        outcome: xz_bridges::app_launcher::LaunchOutcome,
    ) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let should_dismiss = match outcome {
            xz_bridges::app_launcher::LaunchOutcome::Activated(name) => {
                self.set_status(format!(
                    "{} {name}",
                    xz_core::tr(lang, "已唤醒", "Switched to")
                ));
                true
            }
            xz_bridges::app_launcher::LaunchOutcome::Launched(name) => {
                self.set_status(format!(
                    "{} {name}",
                    xz_core::tr(lang, "正在启动", "Launching")
                ));
                true
            }
            xz_bridges::app_launcher::LaunchOutcome::OpenedUrl(_) => {
                self.set_status(xz_core::tr(
                    lang,
                    "已用默认浏览器打开链接",
                    "Opened link in browser",
                ));
                true
            }
            xz_bridges::app_launcher::LaunchOutcome::UnsupportedOnWindows(name) => {
                self.set_status(format!(
                    "{name} {}",
                    xz_core::tr(
                        lang,
                        "暂无匹配 Windows 客户端",
                        "is not available on Windows"
                    )
                ));
                false
            }
            xz_bridges::app_launcher::LaunchOutcome::Failed(name) => {
                self.set_status(format!(
                    "{} {name}",
                    xz_core::tr(lang, "打开失败：", "Failed to open:")
                ));
                false
            }
        };
        if should_dismiss {
            self.begin_dismiss_notification(id);
        } else if let Ok(store) = xz_core::mark_shared_notification_read(id) {
            self.apply_notification_store(store);
            xz_bridges::notifications::broadcast_notifications_changed();
        }
    }

    fn remove_shared_notification_by_id(&mut self, id: &str) {
        if let Ok(store) = xz_core::remove_shared_notification(id) {
            self.apply_notification_store(store);
            xz_bridges::notifications::broadcast_notifications_changed();
        }
    }

    fn clear_all_shared_notifications(&mut self) {
        if let Ok(store) = xz_core::clear_shared_notifications() {
            self.apply_notification_store(store);
            self.scroll = 0.0;
            self.scroll_spring = SpringChannel::new(0.0);
            xz_bridges::notifications::broadcast_notifications_changed();
        }
    }

    /// Renders iOS 26/27 stacked Liquid Glass notification cards with smooth alpha-faded scroll edges.
    fn draw_notifications_widget(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        // Periodic refresh can replace the store directly. Avoid rebuilding the ID set per frame.
        if PRUNED_NOTIFICATION_STORE.get() != Some((self.notif_revision, self.notif_items.len())) {
            self.prune_notification_state();
        }
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 14.0;
        let top_bar_h = 34.0;

        let unread = self.notif_items.iter().filter(|r| !r.read).count();
        let header_title = if unread > 0 {
            format!(
                "{} ({unread})",
                xz_core::tr(lang, "通知中心", "Notifications")
            )
        } else {
            xz_core::tr(lang, "通知中心", "Notifications").to_owned()
        };
        self.graphics.text_crisp(
            &header_title,
            Rect::xywh(pad + 2.0, 10.0, w - 120.0, 20.0),
            Font::Small,
            p.ink,
            false,
            p.light,
        );

        if !self.notif_items.is_empty() {
            // Fixed top-right Clear button (>=24dp height, zero hover layout jump since top pill is centered).
            let clr_w = if lang.is_en() { 50.0 } else { 44.0 };
            let clr_r = Rect::xywh(w - pad - clr_w, 7.0, clr_w, 24.0);
            let clr_alpha = self.button_surface_alpha(
                clr_r,
                &HitAction::NotifClearAll,
                0.11,
                0.22,
                0.32,
            );
            self.graphics.rounded(
                clr_r,
                12.0,
                D2D1_COLOR_F {
                    a: clr_alpha,
                    ..p.ink
                },
            );
            self.graphics.text_crisp(
                xz_core::tr(lang, "清空", "Clear"),
                clr_r,
                Font::MicroMono,
                p.ink,
                true,
                p.light,
            );
            self.hits.push(HitZone {
                rect: clr_r,
                action: HitAction::NotifClearAll,
            });
        }

        let viewport = Rect::xywh(
            pad,
            top_bar_h + 4.0,
            w - pad * 2.0,
            (h - top_bar_h - 14.0).max(40.0),
        );
        let now_ms = unix_time_ms();

        if self.notif_items.is_empty() {
            let empty_cy = viewport.top + (viewport.bottom - viewport.top) * 0.36;
            self.graphics.symbol(
                Icon::Notifications,
                w * 0.5,
                empty_cy - 18.0,
                1.25,
                D2D1_COLOR_F {
                    a: 0.55,
                    ..p.muted
                },
            );
            self.graphics.text_crisp(
                xz_core::tr(lang, "暂无通知", "No Notifications"),
                Rect::xywh(
                    viewport.left,
                    empty_cy + 4.0,
                    viewport.right - viewport.left,
                    22.0,
                ),
                Font::Ui,
                p.muted,
                true,
                p.light,
            );
            self.graphics.text_crisp(
                xz_core::tr(
                    lang,
                    "单击通知展开详情 · 双击打开对应软件并移除",
                    "Click to expand · Double-click to open app & dismiss",
                ),
                Rect::xywh(
                    viewport.left + 12.0,
                    empty_cy + 28.0,
                    viewport.right - viewport.left - 24.0,
                    32.0,
                ),
                Font::Small,
                D2D1_COLOR_F { a: 0.62, ..p.muted },
                true,
                p.light,
            );
            self.draw_hover_corner_controls(w, p, hover_t);
            return;
        }

        let items = self.notif_items.clone();
        let card_w = viewport.right - viewport.left;
        let card_gap = 9.0;
        let mut total_h = 0.0_f32;
        let layout_meta: Vec<(f32, f32, f32)> = items
            .iter()
            .map(|rec| {
                let exp_t = *self.notif_expand_progress.get(&rec.id).unwrap_or(
                    if self.notif_expanded.contains(&rec.id) {
                        &1.0
                    } else {
                        &0.0
                    },
                );
                let dismiss_t = *self.notif_dismiss_progress.get(&rec.id).unwrap_or(&0.0);
                let has_action = rec.otp_code.is_some() || rec.verify_url.is_some();
                let full_h = 70.0 + 44.0 * exp_t + if has_action { 30.0 } else { 0.0 };
                let collapse = 1.0 - dismiss_t * dismiss_t;
                (full_h * collapse.max(0.0), exp_t, dismiss_t)
            })
            .collect();
        for &(ch, _, dt) in &layout_meta {
            total_h += ch + card_gap * (1.0 - dt);
        }
        let view_h = viewport.bottom - viewport.top;
        let max_scroll = (total_h - view_h).max(0.0);
        if self.scroll_spring.target > max_scroll {
            self.scroll_spring.target = max_scroll;
        }
        let scroll_y = self.scroll.clamp(0.0, max_scroll);
        let fade_top = if scroll_y > 2.0 { 18.0 } else { 0.0 };
        let fade_bot = if max_scroll - scroll_y > 2.0 {
            20.0
        } else {
            0.0
        };

        let mut cur_y = viewport.top - scroll_y;
        self.graphics
            .with_vertical_fade_clip(viewport, fade_top, fade_bot, || {
                for (rec, (ch, exp_t, dismiss_t)) in items.iter().zip(layout_meta.iter().copied()) {
                    let slide_x = dismiss_t * dismiss_t * (card_w * 0.65);
                    let card = Rect::xywh(viewport.left + slide_x, cur_y, card_w, ch);
                    cur_y += ch + card_gap * (1.0 - dismiss_t);
                    if ch < 4.0
                        || card.bottom < viewport.top - 4.0
                        || card.top > viewport.bottom + 4.0
                    {
                        continue;
                    }
                    let alpha = (1.0 - dismiss_t * 1.15).clamp(0.0, 1.0);
                    let card_hov = dismiss_t <= 0.01
                        && self.pointer.is_some_and(|(px, py)| {
                            intersect_rect(card, viewport).is_some_and(|r| r.contains(px, py))
                        });
                    let card_bg = if p.light {
                        color(0xFFFFFF, (if card_hov { 0.56 } else { 0.44 }) * alpha)
                    } else {
                        color(0x161A24, (if card_hov { 0.62 } else { 0.48 }) * alpha)
                    };
                    let card_rim = D2D1_COLOR_F {
                        a: (if p.light { 0.34 } else { 0.16 }) * alpha,
                        ..color(0xFFFFFF, 1.0)
                    };
                    self.graphics.rounded(card, 20.0, card_bg);
                    self.graphics.border_width(card, 20.0, 0.9, card_rim);

                    // Left 38x38 icon: O(1) memory-only cached exe icon (resolved asynchronously off
                    // the render thread) -> crisp brand vector fallback. Zero sync OS I/O per frame!
                    let icon_r = Rect::xywh(card.left + 12.0, card.top + 15.0, 38.0, 38.0);
                    let icon_key = notif_icon_cache_key(&rec.app_name, &rec.raw_source);
                    let drew_native_icon = self.graphics.draw_cached_icon(&icon_key, icon_r, 10.0);
                    if !drew_native_icon
                        && !self.icon_inflight.contains(&icon_key)
                        && !self.notif_icon_resolved.contains(&icon_key)
                    {
                        if let Some(tx) = &self.icon_req_tx {
                            self.icon_inflight.insert(icon_key.clone());
                            let _ = tx.send(IconReq::NotifApp {
                                key: icon_key,
                                app_name: rec.app_name.clone(),
                                raw_source: rec.raw_source.clone(),
                            });
                        }
                    }
                    if !drew_native_icon {
                        self.graphics.draw_notif_brand_icon(
                            &rec.app_name,
                            &rec.raw_source,
                            rec.from_phone_link,
                            icon_r,
                        );
                    } else if rec.from_phone_link {
                        let sub_r =
                            Rect::xywh(icon_r.right - 13.0, icon_r.bottom - 13.0, 15.0, 15.0);
                        self.graphics.rounded(sub_r, 5.0, color(0x0F172A, 0.94));
                        self.graphics
                            .border_width(sub_r, 5.0, 0.8, color(0xFFFFFF, 0.45));
                        self.graphics.rounded(
                            Rect::xywh(sub_r.left + 4.5, sub_r.top + 2.5, 6.0, 10.0),
                            1.5,
                            color(0x60A5FA, 1.0),
                        );
                    }
                    if !rec.read {
                        self.graphics.fill_circle(
                            card.left + 8.0,
                            card.top + 14.0,
                            3.0,
                            D2D1_COLOR_F {
                                a: alpha,
                                ..p.accent
                            },
                        );
                    }

                    // Right top: relative time + expand chevron
                    let rel_time = xz_core::format_relative_time(lang, now_ms, rec.timestamp_ms);
                    let time_w = (rel_time.chars().count() as f32 * 8.5 + 8.0).clamp(40.0, 74.0);
                    let exp_r = Rect::xywh(card.right - 26.0, card.top + 11.0, 18.0, 18.0);
                    let time_r =
                        Rect::xywh(exp_r.left - time_w - 2.0, card.top + 11.0, time_w, 18.0);
                    self.graphics.text_crisp(
                        &rel_time,
                        time_r,
                        Font::MicroMono,
                        D2D1_COLOR_F {
                            a: p.muted.a * alpha,
                            ..p.muted
                        },
                        false,
                        p.light,
                    );
                    let expanded = self.notif_expanded.contains(&rec.id);
                    self.graphics.text_crisp(
                        if expanded { "⌃" } else { "⌄" },
                        exp_r,
                        Font::Small,
                        D2D1_COLOR_F {
                            a: p.muted.a * alpha,
                            ..p.muted
                        },
                        true,
                        p.light,
                    );

                    // Middle: title + smooth animated expandable body
                    let text_x = icon_r.right + 11.0;
                    let title_w = (time_r.left - text_x - 6.0).max(60.0);
                    let display_title = if rec.title.trim().is_empty() {
                        rec.app_name.clone()
                    } else if !rec.app_name.trim().is_empty()
                        && !rec
                            .title
                            .to_ascii_lowercase()
                            .contains(&rec.app_name.to_ascii_lowercase())
                    {
                        format!("{} · {}", rec.app_name.trim(), rec.title.trim())
                    } else {
                        rec.title.trim().to_owned()
                    };
                    let title_col = if rec.read { p.muted } else { p.ink };
                    self.graphics.text_crisp(
                        &display_title,
                        Rect::xywh(text_x, card.top + 11.0, title_w, 20.0),
                        Font::Ui,
                        D2D1_COLOR_F {
                            a: title_col.a * alpha,
                            ..title_col
                        },
                        false,
                        p.light,
                    );

                    let body_clean: String = rec
                        .body
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let body_w = (card.right - text_x - 14.0).max(80.0);
                    if exp_t > 0.08 {
                        let mid = body_clean.char_indices().nth(24).map(|(i, _)| i);
                        let (l1, rest) = match mid {
                            Some(idx) => (&body_clean[..idx], &body_clean[idx..]),
                            None => (body_clean.as_str(), ""),
                        };
                        let mid2 = rest.char_indices().nth(24).map(|(i, _)| i);
                        let (l2, l3) = match mid2 {
                            Some(idx) => (&rest[..idx], &rest[idx..]),
                            None => (rest, ""),
                        };
                        self.graphics.text_crisp(
                            l1,
                            Rect::xywh(text_x, card.top + 34.0, body_w, 19.0),
                            Font::Small,
                            D2D1_COLOR_F {
                                a: p.muted.a * alpha,
                                ..p.muted
                            },
                            false,
                            p.light,
                        );
                        if !l2.is_empty() {
                            self.graphics.text_crisp(
                                l2,
                                Rect::xywh(text_x, card.top + 53.0, body_w, 19.0),
                                Font::Small,
                                D2D1_COLOR_F {
                                    a: p.muted.a * alpha * exp_t,
                                    ..p.muted
                                },
                                false,
                                p.light,
                            );
                        }
                        if !l3.is_empty() && exp_t > 0.45 {
                            self.graphics.text_crisp(
                                l3,
                                Rect::xywh(text_x, card.top + 72.0, body_w, 19.0),
                                Font::Small,
                                D2D1_COLOR_F {
                                    a: p.muted.a * alpha * ((exp_t - 0.45) / 0.55).clamp(0.0, 1.0),
                                    ..p.muted
                                },
                                false,
                                p.light,
                            );
                        }
                        if exp_t > 0.6 {
                            let tip_y = if !l3.is_empty() {
                                card.top + 91.0
                            } else {
                                card.top + 74.0
                            };
                            self.graphics.text_crisp(
                                xz_core::tr(lang, "双击打开应用", "Double-click to open"),
                                Rect::xywh(text_x, tip_y, 130.0, 16.0),
                                Font::MicroMono,
                                D2D1_COLOR_F {
                                    a: 0.72 * alpha * exp_t,
                                    ..p.accent
                                },
                                false,
                                p.light,
                            );
                        }
                    } else {
                        self.graphics.text_crisp(
                            &body_clean,
                            Rect::xywh(text_x, card.top + 35.0, body_w, 20.0),
                            Font::Small,
                            D2D1_COLOR_F {
                                a: p.muted.a * alpha,
                                ..p.muted
                            },
                            false,
                            p.light,
                        );
                    }

                    // hit_at searches backwards, so register the card before all child controls.
                    if dismiss_t <= 0.01 {
                        if let Some(hit_r) = intersect_rect(card, viewport) {
                            self.hits.push(HitZone {
                                rect: hit_r,
                                action: HitAction::NotifToggleExpand(rec.id.clone()),
                            });
                        }
                    }

                    // Bottom action pills inside card (reserve right clearance for hover dismiss `×`)
                    let mut act_x = text_x;
                    let act_y = card.bottom - 30.0;
                    let act_right_limit = (card.right - 32.0).max(text_x + 48.0);
                    if let Some(code) = &rec.otp_code {
                        let lbl = format!("{} {code}", xz_core::tr(lang, "复制", "Copy"));
                        let max_otp_w = if rec.verify_url.is_some() {
                            (act_right_limit - act_x - 66.0).clamp(58.0, 148.0)
                        } else {
                            (act_right_limit - act_x).clamp(64.0, 148.0)
                        };
                        let pw = (lbl.chars().count() as f32 * 8.5 + 18.0)
                            .min(max_otp_w)
                            .max(56.0);
                        let pr = Rect::xywh(act_x, act_y, pw, 22.0);
                        self.graphics.rounded(
                            pr,
                            11.0,
                            D2D1_COLOR_F {
                                a: (if p.light { 0.14 } else { 0.18 }) * alpha,
                                ..p.ink
                            },
                        );
                        self.graphics.text_crisp(
                            &lbl,
                            pr,
                            Font::MicroMono,
                            D2D1_COLOR_F {
                                a: p.ink.a * alpha,
                                ..p.ink
                            },
                            true,
                            p.light,
                        );
                        if dismiss_t <= 0.01 {
                            if let Some(hit_r) = intersect_rect(pr, viewport) {
                                self.hits.push(HitZone {
                                    rect: hit_r,
                                    action: HitAction::NotifCopyOtp(code.clone()),
                                });
                            }
                        }
                        act_x = pr.right + 6.0;
                    }
                    if let Some(url) = &rec.verify_url {
                        let avail_w = act_right_limit - act_x;
                        if avail_w >= 44.0 {
                            let lbl = if avail_w < 68.0 {
                                xz_core::tr(lang, "链接", "Link")
                            } else {
                                xz_core::tr(lang, "打开链接", "Open Link")
                            };
                            let pw = avail_w.min(74.0);
                            let pr = Rect::xywh(act_x, act_y, pw, 22.0);
                            self.graphics.rounded(
                                pr,
                                11.0,
                                D2D1_COLOR_F {
                                    a: 0.22 * alpha,
                                    ..p.accent
                                },
                            );
                            self.graphics.text_crisp(
                                lbl,
                                pr,
                                Font::MicroMono,
                                D2D1_COLOR_F {
                                    a: p.ink.a * alpha,
                                    ..p.ink
                                },
                                true,
                                p.light,
                            );
                            if dismiss_t <= 0.01 {
                                if let Some(hit_r) = intersect_rect(pr, viewport) {
                                    self.hits.push(HitZone {
                                        rect: hit_r,
                                        action: HitAction::NotifOpenUrl(url.clone()),
                                    });
                                }
                            }
                        }
                    }

                    if dismiss_t <= 0.01 && card_hov {
                        let del_r = Rect::xywh(card.right - 26.0, card.bottom - 26.0, 18.0, 18.0);
                        self.graphics
                            .rounded(del_r, 9.0, D2D1_COLOR_F { a: 0.14, ..p.ink });
                        self.graphics.text("×", del_r, Font::Small, p.muted, true);
                        if let Some(hit_r) = intersect_rect(del_r, viewport) {
                            self.hits.push(HitZone {
                                rect: hit_r,
                                action: HitAction::NotifRemove(rec.id.clone()),
                            });
                        }
                    }
                }
            });

        self.draw_hover_corner_controls(w, p, hover_t);
    }
}

fn notif_icon_cache_key(app_name: &str, raw_source: &str) -> String {
    format!(
        "notif-app:{}|{}",
        app_name.trim().to_ascii_lowercase(),
        raw_source.trim().to_ascii_lowercase()
    )
}

#[cfg(test)]
#[test]
fn notification_children_win_reverse_hit_lookup() {
    let hits = [
        HitZone {
            rect: Rect::xywh(0.0, 0.0, 200.0, 80.0),
            action: HitAction::NotifToggleExpand("id".into()),
        },
        HitZone {
            rect: Rect::xywh(10.0, 50.0, 70.0, 20.0),
            action: HitAction::NotifCopyOtp("1234".into()),
        },
        HitZone {
            rect: Rect::xywh(90.0, 50.0, 70.0, 20.0),
            action: HitAction::NotifOpenUrl("https://example.org".into()),
        },
        HitZone {
            rect: Rect::xywh(170.0, 50.0, 20.0, 20.0),
            action: HitAction::NotifRemove("id".into()),
        },
    ];
    let hit = |x| {
        hits.iter()
            .rev()
            .find(|h| h.rect.contains(x, 60.0))
            .map(|h| &h.action)
    };
    assert!(matches!(hit(20.0), Some(HitAction::NotifCopyOtp(_))));
    assert!(matches!(hit(100.0), Some(HitAction::NotifOpenUrl(_))));
    assert!(matches!(hit(180.0), Some(HitAction::NotifRemove(_))));
    assert!(matches!(hit(85.0), Some(HitAction::NotifToggleExpand(_))));
}
