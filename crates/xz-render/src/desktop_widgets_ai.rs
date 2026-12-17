// Native Liquid Glass Gemini AI Chat Floating Widget (`builtin.gemini_chat`).
// Shares conversation history with the Dynamic Island's AI Chat Tab via `data/ai_chat.toml`.

impl DesktopWidgetState {
    fn set_ai_input_focus(&mut self, focused: bool) {
        self.ai_input_focused = focused;
        DW_IME_ACTIVE.set(focused);
        if focused {
            self.ai_input.blink_since = Instant::now();
            crate::ime_input::force_focus_window_for_ime(self.hwnd);
        } else {
            self.ai_input.clear_ime_comp();
            crate::ime_input::restore_noactivate_style(self.hwnd);
        }
    }

    fn reload_shared_ai_chat(&mut self) -> bool {
        let store = xz_core::load_shared_ai_chat();
        if store.revision != self.ai_revision
            || (self.ai_messages.is_empty() && !store.messages.is_empty())
        {
            self.ai_messages = store.messages;
            self.ai_revision = store.revision;
            true
        } else {
            false
        }
    }

    fn drain_ai_stream(&mut self) -> bool {
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.ai_stream_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let mut changed = !events.is_empty();
        let mut finished = false;
        for ev in events {
            match ev {
                AiStreamEvent::Delta(chunk) => {
                    if let Some(last) = self.ai_messages.last_mut().filter(|m| m.role == "model") {
                        last.content.push_str(&chunk);
                        last.streaming = true;
                    }
                }
                AiStreamEvent::Done(full) => {
                    if let Some(last) = self.ai_messages.last_mut().filter(|m| m.role == "model") {
                        if !full.is_empty() {
                            last.content = full;
                        }
                        last.streaming = false;
                    }
                    finished = true;
                }
                AiStreamEvent::Error(err) => {
                    if let Some(last) = self.ai_messages.last_mut().filter(|m| m.role == "model") {
                        last.streaming = false;
                        last.error = Some(err.clone());
                        if last.content.is_empty() {
                            last.content = format!("请求失败：{err}");
                        }
                    }
                    self.set_status(err);
                    finished = true;
                }
            }
        }
        if disconnected && !finished {
            if let Some(last) = self.ai_messages.last_mut().filter(|m| m.role == "model") {
                last.streaming = false;
                if last.content.is_empty() {
                    last.content = "连接意外中断".to_owned();
                }
            }
            finished = true;
            changed = true;
        }
        if finished {
            self.ai_stream_rx = None;
            self.ai_generating = false;
            self.ai_cancel = None;
            self.ai_revision = self.ai_revision.wrapping_add(1);
            let _ = xz_core::save_shared_ai_chat(&xz_core::SharedAiChatStore {
                revision: self.ai_revision,
                messages: self.ai_messages.clone(),
            });
            let _ = crate::RenderWakeup::ReloadConfig.post();
        }
        changed
    }

    fn send_ai_prompt(&mut self, prompt: String) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() || self.ai_generating {
            return;
        }
        let now = unix_time_ms();
        self.ai_messages.push(xz_core::AiChatMessage {
            id: format!("u-{now}"),
            role: "user".to_owned(),
            content: trimmed.to_owned(),
            timestamp_ms: now,
            streaming: false,
            error: None,
        });
        let history = self.ai_messages.clone();
        self.ai_messages.push(xz_core::AiChatMessage {
            id: format!("m-{}", now + 1),
            role: "model".to_owned(),
            content: String::new(),
            timestamp_ms: now + 1,
            streaming: true,
            error: None,
        });
        self.ai_revision = self.ai_revision.wrapping_add(1);
        let _ = xz_core::save_shared_ai_chat(&xz_core::SharedAiChatStore {
            revision: self.ai_revision,
            messages: self.ai_messages.clone(),
        });

        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<AiStreamEvent>();
        self.ai_cancel = Some(cancel.clone());
        self.ai_stream_rx = Some(rx);
        self.ai_generating = true;
        let cfg = self.app_cfg.ai.clone();
        let wake_hwnd = self.hwnd.0 as isize;
        let _ = std::thread::Builder::new()
            .name("xz-widget-gemini".into())
            .spawn(move || {
                let tx_delta = tx.clone();
                let wake_delta = wake_hwnd;
                match xz_bridges::gemini::stream_chat(&cfg, &history, cancel, move |delta| {
                    let _ = tx_delta.send(AiStreamEvent::Delta(delta));
                    let _ = unsafe {
                        PostMessageW(HWND(wake_delta as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                    };
                }) {
                    Ok(full) => {
                        let _ = tx.send(AiStreamEvent::Done(full));
                    }
                    Err(err) => {
                        let _ = tx.send(AiStreamEvent::Error(err));
                    }
                }
                let _ = unsafe {
                    PostMessageW(HWND(wake_hwnd as *mut _), WM_NULL, WPARAM(0), LPARAM(0))
                };
            });
    }

    fn draw_gemini_chat_widget(&mut self, w: f32, h: f32, p: Palette, hover_t: f32) {
        let lang = xz_core::UiLang::from_code(&self.app_cfg.general.language);
        let pad = 14.0;
        let has_key = xz_bridges::secrets::has_gemini_api_key();

        // Header: Gemini sparkle dot + model pill + clear button
        self.graphics.fill_circle(pad + 6.0, 18.0, 4.5, p.accent);
        self.graphics.text_crisp(
            "Gemini AI",
            Rect::xywh(pad + 16.0, 9.0, 96.0, 20.0),
            Font::Ui,
            p.ink,
            false,
            p.light,
        );

        let model_short = self
            .app_cfg
            .ai
            .model
            .trim_start_matches("gemini-")
            .chars()
            .take(14)
            .collect::<String>();
        let model_w = (model_short.chars().count() as f32 * 7.2 + 16.0).clamp(54.0, 118.0);
        let model_r = Rect::xywh(pad + 98.0, 9.0, model_w, 19.0);
        self.graphics.rounded(
            model_r,
            9.5,
            D2D1_COLOR_F {
                a: 0.14,
                ..p.accent
            },
        );
        self.graphics
            .text_crisp(&model_short, model_r, Font::MicroMono, p.accent, true, p.light);
        self.hits.push(HitZone {
            rect: model_r,
            action: HitAction::AiCycleModel,
        });

        let clr_x = w - pad - 42.0;
        let clr_r = Rect::xywh(clr_x, 9.0, 40.0, 19.0);
        self.graphics
            .rounded(clr_r, 9.5, D2D1_COLOR_F { a: 0.11, ..p.ink });
        self.graphics.text_crisp(
            xz_core::tr(lang, "清空", "Clear"),
            clr_r,
            Font::MicroMono,
            p.muted,
            true,
            p.light,
        );
        self.hits.push(HitZone {
            rect: clr_r,
            action: HitAction::AiClear,
        });

        // Bottom input bar
        let input_h = 34.0;
        let input_r = Rect::xywh(pad, h - pad - input_h, w - pad * 2.0, input_h);
        let viewport = Rect::xywh(pad, 36.0, w - pad * 2.0, (input_r.top - 44.0).max(52.0));

        if !has_key && self.ai_messages.is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(lang, "尚未配置 Gemini API Key", "Gemini API Key Required"),
                Rect::xywh(viewport.left, viewport.top + 36.0, viewport.right - viewport.left, 22.0),
                Font::Ui,
                p.ink,
                true,
                p.light,
            );
            self.graphics.text_crisp(
                xz_core::tr(
                    lang,
                    "请在设置中心 → 灵动岛与交互 → Gemini AI 中填入密钥",
                    "Configure your key in Settings -> Island -> Gemini AI",
                ),
                Rect::xywh(viewport.left + 8.0, viewport.top + 62.0, viewport.right - viewport.left - 16.0, 34.0),
                Font::Small,
                p.muted,
                true,
                p.light,
            );
        } else if self.ai_messages.is_empty() {
            self.graphics.text_crisp(
                xz_core::tr(lang, "点击下方输入问题，开始与 Gemini 对话", "Click below to ask Gemini anything"),
                Rect::xywh(viewport.left, viewport.top + (viewport.bottom - viewport.top) * 0.40, viewport.right - viewport.left, 22.0),
                Font::Small,
                p.muted,
                true,
                p.light,
            );
        } else {
            let msgs = self.ai_messages.clone();
            let card_w = viewport.right - viewport.left;
            let chars_per_line = ((card_w - 28.0) / 11.5).max(16.0) as usize;
            let mut heights = Vec::with_capacity(msgs.len());
            let mut total_h = 0.0_f32;
            for m in &msgs {
                let text = if m.content.is_empty() && m.streaming {
                    "思考中…"
                } else {
                    m.content.as_str()
                };
                let lines = wrap_display_lines(text, chars_per_line, 64);
                let bh = 22.0 + lines.len() as f32 * 17.5;
                heights.push((bh, lines));
                total_h += bh + 8.0;
            }
            let view_h = viewport.bottom - viewport.top;
            let max_scroll = (total_h - view_h).max(0.0);
            if self.ai_generating {
                self.scroll_spring.target = max_scroll;
            } else {
                self.scroll_spring.target = self.scroll_spring.target.clamp(0.0, max_scroll);
            }
            let scroll_y = self.scroll.clamp(0.0, max_scroll);
            let fade_top = if scroll_y > 2.0 { 16.0 } else { 0.0 };
            let fade_bot = if max_scroll - scroll_y > 2.0 { 16.0 } else { 0.0 };
            let mut cur_y = viewport.top - scroll_y;
            self.graphics
                .with_vertical_fade_clip(viewport, fade_top, fade_bot, || {
                    for (m, (bh, lines)) in msgs.iter().zip(heights.iter()) {
                        let is_user = m.role == "user";
                        let bw = (card_w * if is_user { 0.84 } else { 0.94 }).max(120.0);
                        let bx = if is_user {
                            viewport.right - bw
                        } else {
                            viewport.left
                        };
                        let bubble = Rect::xywh(bx, cur_y, bw, *bh);
                        cur_y += *bh + 8.0;
                        if bubble.bottom < viewport.top - 4.0 || bubble.top > viewport.bottom + 4.0 {
                            continue;
                        }
                        let bg = if is_user {
                            D2D1_COLOR_F {
                                a: if p.light { 0.20 } else { 0.26 },
                                ..p.accent
                            }
                        } else if p.light {
                            color(0xFFFFFF, 0.52)
                        } else {
                            color(0x161B26, 0.56)
                        };
                        self.graphics.rounded(bubble, 13.0, bg);
                        self.graphics.border_width(
                            bubble,
                            13.0,
                            0.8,
                            D2D1_COLOR_F {
                                a: if p.light { 0.28 } else { 0.14 },
                                ..color(0xFFFFFF, 1.0)
                            },
                        );
                        let mut ly = bubble.top + 9.0;
                        for line in lines {
                            self.graphics.text_crisp(
                                line,
                                Rect::xywh(bubble.left + 10.0, ly, bw - 20.0, 18.0),
                                Font::Small,
                                p.ink,
                                false,
                                p.light,
                            );
                            ly += 17.5;
                        }
                        if !m.content.is_empty() {
                            if let Some(hit_r) = intersect_rect(bubble, viewport) {
                                self.hits.push(HitZone {
                                    rect: hit_r,
                                    action: HitAction::AiCopyMessage(m.content.clone()),
                                });
                            }
                        }
                    }
                });
        }

        // Bottom native inline composer + Send / Stop capsule button (zero popup dialog)
        let send_w = 54.0;
        let send_r = Rect::xywh(
            input_r.right - send_w,
            input_r.top,
            send_w,
            input_r.bottom - input_r.top,
        );
        let field_r = Rect::xywh(
            input_r.left,
            input_r.top,
            (send_r.left - input_r.left - 8.0).max(72.0),
            input_r.bottom - input_r.top,
        );
        let placeholder = if self.ai_generating {
            xz_core::tr(lang, "正在生成回复…", "Streaming...")
        } else if self.ai_input_focused {
            xz_core::tr(lang, "输入后按 Enter 发送…", "Type & Enter to send...")
        } else {
            xz_core::tr(lang, "点击直接向 Gemini 提问…", "Click to ask Gemini...")
        };
        self.ai_caret_dp = crate::ime_input::draw_inline_input_box(
            &self.graphics,
            field_r,
            11.0,
            &self.ai_input,
            placeholder,
            self.ai_input_focused && !self.ai_generating,
            p.light,
            p.accent,
            p.ink,
            p.muted,
            Font::Small,
        );
        let sc = self.scale();
        DW_AI_INPUT_RECT_PX.set([
            (field_r.left * sc).floor() as i32,
            (field_r.top * sc).floor() as i32,
            (field_r.right * sc).ceil() as i32,
            (field_r.bottom * sc).ceil() as i32,
        ]);
        self.hits.push(HitZone {
            rect: field_r,
            action: HitAction::AiCompose,
        });

        let send_hov = self.pointer.is_some_and(|(px, py)| send_r.contains(px, py));
        let send_bg = if self.ai_generating {
            color(0xEF4444, if send_hov { 0.88 } else { 0.78 })
        } else if !self.ai_input.text.trim().is_empty() {
            D2D1_COLOR_F {
                a: if send_hov { 1.0 } else { 0.90 },
                ..p.accent
            }
        } else if p.light {
            color(0x0F172A, if send_hov { 0.14 } else { 0.08 })
        } else {
            color(0xFFFFFF, if send_hov { 0.18 } else { 0.11 })
        };
        self.graphics.rounded(send_r, 11.0, send_bg);
        let send_ink = if self.ai_generating || !self.ai_input.text.trim().is_empty() {
            color(0xFFFFFF, 0.98)
        } else {
            p.muted
        };
        self.graphics.text_crisp(
            if self.ai_generating {
                xz_core::tr(lang, "停止", "Stop")
            } else {
                xz_core::tr(lang, "发送", "Send")
            },
            send_r,
            Font::Small,
            send_ink,
            true,
            p.light,
        );
        self.hits.push(HitZone {
            rect: send_r,
            action: if self.ai_generating {
                HitAction::AiStop
            } else {
                HitAction::AiSend
            },
        });

        self.draw_hover_corner_controls(w, p, hover_t);
    }
}

fn wrap_display_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim_end();
        if trimmed.is_empty() {
            if !out.is_empty() && out.len() < max_lines {
                out.push(String::new());
            }
            continue;
        }
        let mut cur = String::new();
        let mut count = 0usize;
        for ch in trimmed.chars() {
            let w = if ch.is_ascii() { 1 } else { 2 };
            if count + w > max_chars.max(8) * 2 && !cur.is_empty() {
                out.push(cur);
                cur = String::new();
                count = 0;
                if out.len() >= max_lines {
                    break;
                }
            }
            cur.push(ch);
            count += w;
        }
        if !cur.is_empty() && out.len() < max_lines {
            out.push(cur);
        }
        if out.len() >= max_lines {
            break;
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}
