//! Pure-Rust native inline text editing buffer & Windows IMM32 IME composition controller.
//!
//! Shared across:
//! - Dynamic Island Gemini AI tab native inline composer (`window.rs` + `renderer.rs`)
//! - Desktop Gemini AI floating widget (`desktop_widgets_ai.rs`)
//! - Unified Liuli / Liquid Glass floating input dialogs (`liuli_dialog.rs`)

use std::time::Instant;

use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{Direct2D::Common::D2D1_COLOR_F, Gdi::ScreenToClient},
    System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Threading::{AttachThreadInput, GetCurrentThreadId},
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetFocus, GetKeyState, SetFocus, VK_A, VK_BACK, VK_C, VK_CONTROL, VK_DELETE, VK_END,
            VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_V, VK_X,
        },
        WindowsAndMessaging::{
            BringWindowToTop, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW,
            GetWindowThreadProcessId, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
            GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
            SWP_NOSIZE, SWP_NOZORDER, WS_EX_NOACTIVATE,
        },
    },
};

use crate::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
};

pub const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
pub const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
pub const WM_IME_COMPOSITION: u32 = 0x010F;

const GCS_COMPSTR: u32 = 0x0008;
const CFS_POINT: u32 = 0x0002;
const CFS_CANDIDATEPOS: u32 = 0x0040;
const CF_UNICODETEXT: u32 = 13;

#[repr(C)]
struct CompositionForm {
    style: u32,
    current_pos: POINT,
    area: RECT,
}

#[repr(C)]
struct CandidateForm {
    index: u32,
    style: u32,
    current_pos: POINT,
    area: RECT,
}

#[link(name = "imm32")]
extern "system" {
    fn ImmGetContext(hwnd: HWND) -> isize;
    fn ImmReleaseContext(hwnd: HWND, himc: isize) -> i32;
    fn ImmSetCompositionWindow(himc: isize, form: *const CompositionForm) -> i32;
    fn ImmSetCandidateWindow(himc: isize, form: *const CandidateForm) -> i32;
    fn ImmGetCompositionStringW(
        himc: isize,
        index: u32,
        buf: *mut core::ffi::c_void,
        len: u32,
    ) -> i32;
}

/// Reliably strips `WS_EX_NOACTIVATE` and claims real Win32 keyboard & IME focus for an
/// overlay window even when invoked outside a foreground thread (bypassing Foreground Lock).
pub fn force_focus_window_for_ime(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let noact = WS_EX_NOACTIVATE.0 as isize;
        if (style & noact) != 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !noact);
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | SWP_NOOWNERZORDER
                    | SWP_FRAMECHANGED,
            );
        }
        if GetFocus() == hwnd && GetForegroundWindow() == hwnd {
            return true;
        }
        let cur_tid = GetCurrentThreadId();
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
        GetFocus() == hwnd
    }
}

/// Restores `WS_EX_NOACTIVATE` so the overlay returns to non-intrusive zero-steal behavior.
pub fn restore_noactivate_style(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let noact = WS_EX_NOACTIVATE.0 as isize;
        if (style & noact) == 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | noact);
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | SWP_NOOWNERZORDER
                    | SWP_FRAMECHANGED,
            );
        }
    }
}

/// Returns `true` if the current cursor screen position lies inside `client_rect_px` `[l, t, r, b]`
/// of `hwnd` (used synchronously inside `WM_MOUSEACTIVATE` to grant legal OS activation).
pub fn cursor_in_client_rect_px(hwnd: HWND, client_rect_px: [i32; 4]) -> bool {
    if client_rect_px[2] <= client_rect_px[0] || client_rect_px[3] <= client_rect_px[1] {
        return false;
    }
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }
        if !ScreenToClient(hwnd, &mut pt).as_bool() {
            return false;
        }
    }
    pt.x >= client_rect_px[0]
        && pt.x <= client_rect_px[2]
        && pt.y >= client_rect_px[1]
        && pt.y <= client_rect_px[3]
}

/// Anchors the OS Chinese/Japanese/Korean IME candidate popup directly beneath the active caret.
pub fn position_ime_window(hwnd: HWND, x_px: i32, y_px: i32) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return;
        }
        let pt = POINT {
            x: x_px.max(0),
            y: y_px.max(0),
        };
        let comp = CompositionForm {
            style: CFS_POINT,
            current_pos: pt,
            area: RECT::default(),
        };
        let _ = ImmSetCompositionWindow(himc, &comp);
        let cand = CandidateForm {
            index: 0,
            style: CFS_CANDIDATEPOS,
            current_pos: pt,
            area: RECT::default(),
        };
        let _ = ImmSetCandidateWindow(himc, &cand);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}

/// Reads the live unconfirmed IME pre-edit string (`GCS_COMPSTR`) so we can draw an inline
/// underlined preview while the user types Chinese pinyin / Wubi / Kana.
pub fn read_ime_composition(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return String::new();
        }
        let bytes = ImmGetCompositionStringW(himc, GCS_COMPSTR, core::ptr::null_mut(), 0);
        let result = if bytes > 0 {
            let units = (bytes as usize) / 2;
            let mut buf = vec![0u16; units];
            let got = ImmGetCompositionStringW(
                himc,
                GCS_COMPSTR,
                buf.as_mut_ptr().cast(),
                (units * 2) as u32,
            );
            if got > 0 {
                let len = ((got as usize) / 2).min(buf.len());
                String::from_utf16_lossy(&buf[..len])
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        let _ = ImmReleaseContext(hwnd, himc);
        result
    }
}

fn read_clipboard_string() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| -> Option<String> {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
            let max_units = (GlobalSize(hglobal) / core::mem::size_of::<u16>()).min(32_768);
            if max_units == 0 {
                return None;
            }
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < max_units && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = core::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextKeyOutcome {
    None,
    Changed,
    Submit,
    Cancel,
}

#[derive(Clone, Debug)]
pub struct InlineTextBuffer {
    pub text: String,
    /// Caret byte offset (always on a UTF-8 char boundary).
    pub cursor: usize,
    /// Optional selection anchor byte offset (always on a UTF-8 char boundary).
    pub selection_anchor: Option<usize>,
    /// Live unconfirmed IME composition string.
    pub ime_comp: String,
    pub multiline: bool,
    pub masked: bool,
    pub max_chars: usize,
    pending_high_surrogate: Option<u16>,
    pub blink_since: Instant,
}

impl Default for InlineTextBuffer {
    fn default() -> Self {
        Self::new("", false, false)
    }
}

impl InlineTextBuffer {
    pub fn new(initial: &str, multiline: bool, masked: bool) -> Self {
        let cleaned = if multiline {
            initial.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            initial.replace(['\r', '\n'], " ")
        };
        let len = cleaned.len();
        Self {
            text: cleaned,
            cursor: len,
            selection_anchor: None,
            ime_comp: String::new(),
            multiline,
            masked,
            max_chars: 4000,
            pending_high_surrogate: None,
            blink_since: Instant::now(),
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.selection_anchor = None;
        self.ime_comp.clear();
        self.pending_high_surrogate = None;
        self.blink_since = Instant::now();
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.ime_comp.is_empty()
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let a = self.selection_anchor?;
        if a == self.cursor {
            None
        } else {
            Some((a.min(self.cursor), a.max(self.cursor)))
        }
    }

    pub fn select_all(&mut self) {
        self.selection_anchor = Some(0);
        self.cursor = self.text.len();
        self.blink_since = Instant::now();
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((lo, hi)) = self.selection_range() else {
            return false;
        };
        self.text.replace_range(lo..hi, "");
        self.cursor = lo;
        self.selection_anchor = None;
        self.blink_since = Instant::now();
        true
    }

    pub fn insert_str(&mut self, incoming: &str) -> bool {
        let filtered: String = if self.multiline {
            incoming
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .chars()
                .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
                .collect()
        } else {
            incoming
                .chars()
                .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
                .filter(|&c| !c.is_control())
                .collect()
        };
        if filtered.is_empty() {
            return false;
        }
        self.delete_selection();
        let existing_chars = self.text.chars().count();
        let room = self.max_chars.saturating_sub(existing_chars);
        if room == 0 {
            return false;
        }
        let clipped: String = filtered.chars().take(room).collect();
        self.text.insert_str(self.cursor, &clipped);
        self.cursor += clipped.len();
        self.ime_comp.clear();
        self.blink_since = Instant::now();
        true
    }

    /// Handles a raw Windows `WM_CHAR` UTF-16 code unit (including surrogate pairs).
    pub fn push_utf16_unit(&mut self, unit: u16) -> bool {
        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_high_surrogate = Some(unit);
            return false;
        }
        if (0xDC00..=0xDFFF).contains(&unit) {
            if let Some(hi) = self.pending_high_surrogate.take() {
                let pair = [hi, unit];
                if let Ok(s) = String::from_utf16(&pair) {
                    return self.insert_str(&s);
                }
            }
            return false;
        }
        self.pending_high_surrogate = None;
        let Some(ch) = char::from_u32(u32::from(unit)) else {
            return false;
        };
        if ch.is_control() {
            return false;
        }
        let mut buf = [0u8; 4];
        self.insert_str(ch.encode_utf8(&mut buf))
    }

    pub fn set_ime_comp(&mut self, comp: String) {
        self.ime_comp = comp;
        self.blink_since = Instant::now();
    }

    pub fn clear_ime_comp(&mut self) {
        self.ime_comp.clear();
    }

    pub fn handle_keydown(&mut self, vk: u16) -> TextKeyOutcome {
        let ctrl = unsafe { (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0 };
        let shift = unsafe { (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0 };
        self.handle_keydown_with_mods(vk, ctrl, shift)
    }

    pub fn handle_keydown_with_mods(&mut self, vk: u16, ctrl: bool, shift: bool) -> TextKeyOutcome {
        if vk == VK_ESCAPE.0 {
            self.ime_comp.clear();
            return TextKeyOutcome::Cancel;
        }
        if vk == VK_RETURN.0 {
            if !self.ime_comp.is_empty() {
                return TextKeyOutcome::None;
            }
            if self.multiline {
                if ctrl {
                    return TextKeyOutcome::Submit;
                }
                if self.insert_str("\n") {
                    return TextKeyOutcome::Changed;
                }
                return TextKeyOutcome::None;
            }
            if shift {
                // Allow inserting a space/newline hint only when multiline; otherwise submit
                return TextKeyOutcome::Submit;
            }
            return TextKeyOutcome::Submit;
        }
        if ctrl {
            if vk == VK_A.0 {
                self.select_all();
                return TextKeyOutcome::Changed;
            }
            if vk == VK_C.0 {
                if !self.masked {
                    let clip = self
                        .selection_range()
                        .map(|(lo, hi)| &self.text[lo..hi])
                        .unwrap_or(&self.text);
                    let _ = xz_bridges::clipboard::write_clipboard_text(clip);
                }
                return TextKeyOutcome::None;
            }
            if vk == VK_X.0 {
                if !self.masked {
                    let clip = self
                        .selection_range()
                        .map(|(lo, hi)| self.text[lo..hi].to_owned())
                        .unwrap_or_else(|| self.text.clone());
                    let _ = xz_bridges::clipboard::write_clipboard_text(&clip);
                    if self.delete_selection() {
                        return TextKeyOutcome::Changed;
                    }
                    if !self.text.is_empty() {
                        self.clear();
                        return TextKeyOutcome::Changed;
                    }
                }
                return TextKeyOutcome::None;
            }
            if vk == VK_V.0 {
                if let Some(clip) = read_clipboard_string() {
                    if self.insert_str(&clip) {
                        return TextKeyOutcome::Changed;
                    }
                }
                return TextKeyOutcome::None;
            }
        }
        if vk == VK_BACK.0 {
            if self.delete_selection() {
                return TextKeyOutcome::Changed;
            }
            if self.cursor > 0 {
                let prev = prev_char_boundary(&self.text, self.cursor);
                self.text.replace_range(prev..self.cursor, "");
                self.cursor = prev;
                self.blink_since = Instant::now();
                return TextKeyOutcome::Changed;
            }
            return TextKeyOutcome::None;
        }
        if vk == VK_DELETE.0 {
            if self.delete_selection() {
                return TextKeyOutcome::Changed;
            }
            if self.cursor < self.text.len() {
                let next = next_char_boundary(&self.text, self.cursor);
                self.text.replace_range(self.cursor..next, "");
                self.blink_since = Instant::now();
                return TextKeyOutcome::Changed;
            }
            return TextKeyOutcome::None;
        }
        if vk == VK_LEFT.0 {
            let next = if !shift {
                if let Some((lo, _)) = self.selection_range() {
                    lo
                } else {
                    prev_char_boundary(&self.text, self.cursor)
                }
            } else {
                prev_char_boundary(&self.text, self.cursor)
            };
            self.move_cursor(next, shift);
            return TextKeyOutcome::Changed;
        }
        if vk == VK_RIGHT.0 {
            let next = if !shift {
                if let Some((_, hi)) = self.selection_range() {
                    hi
                } else {
                    next_char_boundary(&self.text, self.cursor)
                }
            } else {
                next_char_boundary(&self.text, self.cursor)
            };
            self.move_cursor(next, shift);
            return TextKeyOutcome::Changed;
        }
        if vk == VK_HOME.0 {
            self.move_cursor(0, shift);
            return TextKeyOutcome::Changed;
        }
        if vk == VK_END.0 {
            self.move_cursor(self.text.len(), shift);
            return TextKeyOutcome::Changed;
        }
        TextKeyOutcome::None
    }

    fn move_cursor(&mut self, target: usize, extend_selection: bool) {
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
        } else {
            self.selection_anchor = None;
        }
        self.cursor = target.min(self.text.len());
        self.blink_since = Instant::now();
    }

    /// Returns `(display_prefix_before_caret, display_ime_comp, display_suffix_after_caret)`.
    pub fn display_parts(&self) -> (String, String, String) {
        let before = &self.text[..self.cursor];
        let after = &self.text[self.cursor..];
        if self.masked {
            let mask_str = |s: &str| "•".repeat(s.chars().count());
            (mask_str(before), self.ime_comp.clone(), mask_str(after))
        } else {
            (before.to_owned(), self.ime_comp.clone(), after.to_owned())
        }
    }

    pub fn caret_visible(&self) -> bool {
        (self.blink_since.elapsed().as_millis() / 530).is_multiple_of(2)
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    if idx == 0 {
        return 0;
    }
    let mut i = idx.min(s.len()) - 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    let mut i = idx + 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// Estimates horizontal advance in DIP for single-line D2D Small/Ui font mixed CJK+ASCII text.
pub fn estimate_text_advance_dp(text: &str, font: Font) -> f32 {
    let (ascii_w, cjk_w) = match font {
        Font::Small => (6.6, 12.0),
        Font::MicroMono | Font::Mono => (7.2, 12.2),
        _ => (7.4, 13.4),
    };
    text.chars()
        .map(|c| {
            if c == '•' {
                7.6
            } else if c.is_ascii() {
                ascii_w
            } else {
                cjk_w
            }
        })
        .sum()
}

/// Draws a refined native glass inline input field and returns the caret `(x_dp, y_dp)`
/// suitable for positioning the OS IME candidate popup via `position_ime_window`.
#[allow(clippy::too_many_arguments)]
pub fn draw_inline_input_box(
    g: &Graphics,
    rect: Rect,
    radius: f32,
    buf: &InlineTextBuffer,
    placeholder: &str,
    focused: bool,
    light: bool,
    accent: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    font: Font,
) -> (f32, f32) {
    let bg = if light {
        color(0xFFFFFF, if focused { 0.80 } else { 0.68 })
    } else {
        color(0x0D111B, if focused { 0.76 } else { 0.68 })
    };
    g.rounded(rect, radius, bg);
    let rim = if focused {
        D2D1_COLOR_F { a: 0.78, ..accent }
    } else if light {
        color(0x0F172A, 0.14)
    } else {
        color(0xFFFFFF, 0.16)
    };
    g.border_width(rect, radius, if focused { 1.35 } else { 0.9 }, rim);

    let pad_x = 11.0;
    let inner = Rect::xywh(
        rect.left + pad_x,
        rect.top + 2.0,
        (rect.right - rect.left - pad_x * 2.0).max(20.0),
        (rect.bottom - rect.top - 4.0).max(18.0),
    );
    let inner_w = inner.right - inner.left;

    if buf.is_empty() {
        g.text_crisp(
            placeholder,
            inner,
            font,
            D2D1_COLOR_F {
                a: muted.a * 0.85,
                ..muted
            },
            false,
            light,
        );
        let caret_x = inner.left + 1.0;
        let caret_y = (rect.top + rect.bottom) * 0.5;
        if focused && buf.caret_visible() {
            g.rounded(Rect::xywh(caret_x, caret_y - 7.5, 1.6, 15.0), 0.8, accent);
        }
        return (caret_x, rect.bottom + 2.0);
    }

    let (before, ime, after) = buf.display_parts();
    if buf.multiline {
        let prefix = format!("{before}{ime}");
        let caret_line_idx = prefix.bytes().filter(|&b| b == b'\n').count();
        let caret_col_str = prefix.rsplit('\n').next().unwrap_or("");
        let ime_start_str = before.rsplit('\n').next().unwrap_or("");
        let combined = format!("{before}{ime}{after}");
        let lines: Vec<&str> = combined.split('\n').collect();
        let line_h = 19.0;
        let max_vis = ((inner.bottom - inner.top) / line_h).floor().max(1.0) as usize;
        let start_line = if caret_line_idx + 1 > max_vis {
            (caret_line_idx + 1 - max_vis).min(lines.len().saturating_sub(max_vis))
        } else {
            0
        };
        let mut caret_pos = (inner.left + 2.0, rect.top + 24.0);
        g.with_clip(inner, || {
            for (idx, line) in lines.iter().skip(start_line).take(max_vis).enumerate() {
                let abs_line = start_line + idx;
                let ly = inner.top + 4.0 + idx as f32 * line_h;
                g.text_crisp(
                    line,
                    Rect::xywh(inner.left, ly, inner_w, line_h),
                    font,
                    ink,
                    false,
                    light,
                );
                if abs_line == caret_line_idx {
                    let adv = estimate_text_advance_dp(caret_col_str, font).min(inner_w - 2.0);
                    if !ime.is_empty() {
                        let ime_x0 = inner.left
                            + estimate_text_advance_dp(ime_start_str, font).min(inner_w - 4.0);
                        let ime_x1 = (inner.left + adv).max(ime_x0 + 6.0);
                        g.line(
                            (ime_x0, ly + line_h - 2.0),
                            (ime_x1, ly + line_h - 2.0),
                            1.4,
                            accent,
                        );
                    }
                    caret_pos = (inner.left + adv, ly + line_h);
                    if focused && buf.caret_visible() {
                        g.rounded(
                            Rect::xywh(inner.left + adv, ly + 2.0, 1.6, 15.0),
                            0.8,
                            accent,
                        );
                    }
                }
            }
        });
        return caret_pos;
    }

    // Single-line horizontal pan so the caret always stays inside `inner`.
    let before_w = estimate_text_advance_dp(&before, font);
    let ime_w = estimate_text_advance_dp(&ime, font);
    let caret_adv = before_w + ime_w;
    let pan_x = (caret_adv - (inner_w - 8.0)).max(0.0);
    let full = format!("{before}{ime}{after}");
    let caret_x = (inner.left + caret_adv - pan_x).clamp(inner.left, inner.right - 2.0);

    g.with_clip(inner, || {
        if let Some((lo, hi)) = buf.selection_range() {
            let sel_pre = if buf.masked {
                "•".repeat(buf.text[..lo].chars().count())
            } else {
                buf.text[..lo].to_owned()
            };
            let sel_mid = if buf.masked {
                "•".repeat(buf.text[lo..hi].chars().count())
            } else {
                buf.text[lo..hi].to_owned()
            };
            let sx0 = inner.left + estimate_text_advance_dp(&sel_pre, font) - pan_x;
            let sw = estimate_text_advance_dp(&sel_mid, font).max(4.0);
            g.rounded(
                Rect::xywh(sx0, inner.top + 3.0, sw, inner.bottom - inner.top - 6.0),
                4.0,
                D2D1_COLOR_F { a: 0.28, ..accent },
            );
        }
        g.text_crisp(
            &full,
            Rect::xywh(
                inner.left - pan_x,
                inner.top,
                inner_w + pan_x + 400.0,
                inner.bottom - inner.top,
            ),
            font,
            ink,
            false,
            light,
        );
        if !ime.is_empty() {
            let ix0 = inner.left + before_w - pan_x;
            g.rounded(
                Rect::xywh(ix0, inner.bottom - 4.0, ime_w.max(6.0), 1.6),
                0.8,
                accent,
            );
        }
        if focused && buf.caret_visible() {
            let cy = (inner.top + inner.bottom) * 0.5;
            g.rounded(Rect::xywh(caret_x, cy - 7.5, 1.6, 15.0), 0.8, accent);
        }
    });
    (caret_x, rect.bottom + 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_buffer_handles_cjk_utf8_cursor_and_selection() {
        let mut buf = InlineTextBuffer::new("", false, false);
        assert!(buf.insert_str("你好Gemini"));
        assert_eq!(buf.text, "你好Gemini");
        assert_eq!(buf.cursor, "你好Gemini".len());

        // Move left 6 chars ("Gemini") -> right after "你好"
        for _ in 0..6 {
            buf.handle_keydown_with_mods(VK_LEFT.0, false, false);
        }
        assert_eq!(&buf.text[..buf.cursor], "你好");
        assert!(buf.insert_str("，"));
        assert_eq!(buf.text, "你好，Gemini");

        // Backspace deletes the 3-byte CJK comma cleanly
        assert_eq!(
            buf.handle_keydown_with_mods(VK_BACK.0, false, false),
            TextKeyOutcome::Changed
        );
        assert_eq!(buf.text, "你好Gemini");

        // Select all & replace
        buf.handle_keydown_with_mods(VK_A.0, true, false);
        assert_eq!(buf.selection_range(), Some((0, buf.text.len())));
        assert!(buf.insert_str("世界"));
        assert_eq!(buf.text, "世界");
    }

    #[test]
    fn inline_buffer_handles_utf16_surrogate_and_masking() {
        let buf = InlineTextBuffer::new("secret", false, true);
        let (pre, ime, suf) = buf.display_parts();
        assert_eq!(pre, "••••••");
        assert!(ime.is_empty());
        assert!(suf.is_empty());

        let mut emoji_buf = InlineTextBuffer::new("", false, false);
        // U+1F680 (🚀) = 0xD83D, 0xDE80
        assert!(!emoji_buf.push_utf16_unit(0xD83D));
        assert!(emoji_buf.push_utf16_unit(0xDE80));
        assert_eq!(emoji_buf.text, "🚀");
    }
}
