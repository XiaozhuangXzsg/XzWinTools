use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use xz_core::{LyricLine, LyricTransitionMode};

use crate::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
};

const MAX_PARTICLES: usize = 56;
const MAX_INK_BLOTS: usize = 24;
const MAX_FLAKES: usize = 36;
const TRANSITION_DURATION_SECS: f32 = 0.56;
const MAX_CASCADE_TOKENS: usize = 32;

#[derive(Clone, Copy, Debug)]
struct FxParticle {
    /// Normalized anchor `[0.0, 1.0]` across the rendered lyric line width.
    u: f32,
    /// Offset in dp from the spawn point.
    dx: f32,
    dy: f32,
    vx: f32,
    vy: f32,
    radius: f32,
    age: f32,
    life: f32,
    use_secondary: bool,
}

#[derive(Clone, Copy, Debug)]
struct InkBlot {
    u: f32,
    dy: f32,
    max_radius: f32,
    age: f32,
    life: f32,
    use_secondary: bool,
}

#[derive(Clone, Copy, Debug)]
struct DriftFlake {
    u: f32,
    dx: f32,
    dy: f32,
    vx: f32,
    vy: f32,
    sway_amp: f32,
    sway_freq: f32,
    sway_phase: f32,
    angle: f32,
    spin: f32,
    size: f32,
    age: f32,
    life: f32,
    sakura: bool,
    tone: u8,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FxPalette {
    pub primary: D2D1_COLOR_F,
    pub secondary: D2D1_COLOR_F,
    pub glow: D2D1_COLOR_F,
    pub unlit: D2D1_COLOR_F,
    pub cursor: D2D1_COLOR_F,
}

/// Stateful per-window lyric transition, per-track randomizer, and fixed-cap particle engine.
#[derive(Clone, Debug)]
pub(crate) struct LyricFxState {
    track_key: String,
    configured_mode: LyricTransitionMode,
    resolved_mode: LyricTransitionMode,
    last_random_mode: Option<LyricTransitionMode>,
    rng: u64,
    active_line_idx: Option<usize>,
    active_line_text: String,
    prev_line_text: String,
    line_elapsed: f32,
    transition_elapsed: f32,
    last_pos_ms: u64,
    last_triggered_word: Option<usize>,
    pub phase: f32,
    particles: Vec<FxParticle>,
    ink_blots: Vec<InkBlot>,
    flakes: Vec<DriftFlake>,
}

impl Default for LyricFxState {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
            | 1;
        let mut s = Self {
            track_key: String::new(),
            configured_mode: LyricTransitionMode::Random,
            resolved_mode: LyricTransitionMode::BlurFade,
            last_random_mode: None,
            rng: seed,
            active_line_idx: None,
            active_line_text: String::new(),
            prev_line_text: String::new(),
            line_elapsed: 0.0,
            transition_elapsed: TRANSITION_DURATION_SECS,
            last_pos_ms: 0,
            last_triggered_word: None,
            phase: 0.0,
            particles: Vec::with_capacity(MAX_PARTICLES),
            ink_blots: Vec::with_capacity(MAX_INK_BLOTS),
            flakes: Vec::with_capacity(MAX_FLAKES),
        };
        let initial = s.pick_random_concrete();
        s.resolved_mode = initial;
        s.last_random_mode = Some(initial);
        s
    }
}

impl LyricFxState {
    pub(crate) fn resolved_mode(&self) -> LyricTransitionMode {
        self.resolved_mode
    }

    pub(crate) fn transition_progress(&self) -> f32 {
        (self.transition_elapsed / TRANSITION_DURATION_SECS).clamp(0.0, 1.0)
    }

    pub(crate) fn prev_line_text(&self) -> &str {
        &self.prev_line_text
    }

    fn next_u64(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn pick_random_concrete(&mut self) -> LyricTransitionMode {
        let all = LyricTransitionMode::ALL_CONCRETE;
        let idx = (self.next_u64() as usize) % all.len();
        let candidate = all[idx];
        if Some(candidate) == self.last_random_mode {
            all[(idx + 1 + ((self.next_u64() as usize) % (all.len() - 1))) % all.len()]
        } else {
            candidate
        }
    }

    pub(crate) fn clear_effects(&mut self) {
        self.particles.clear();
        self.ink_blots.clear();
        self.flakes.clear();
    }

    /// Advances lyric transition timers, per-track random selection, word-triggered bursts,
    /// and active particle/petal physics.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        dt: f32,
        track_key: &str,
        lines: &[LyricLine],
        active_idx: Option<usize>,
        pos_ms: u64,
        playing: bool,
        enable_transition: bool,
        configured_mode: LyricTransitionMode,
        fluid_glow: bool,
    ) {
        let dt = dt.clamp(0.0, 0.08);
        if playing && (enable_transition || fluid_glow) {
            self.phase = (self.phase + dt * 1.45) % std::f32::consts::TAU;
        }

        // 1. Track change: reset transient effects and roll a fresh concrete mode when Random.
        if self.track_key != track_key {
            self.track_key.clear();
            self.track_key.push_str(track_key);
            self.configured_mode = configured_mode;
            self.active_line_idx = None;
            self.active_line_text.clear();
            self.prev_line_text.clear();
            self.line_elapsed = 0.0;
            self.transition_elapsed = TRANSITION_DURATION_SECS;
            self.last_pos_ms = pos_ms;
            self.last_triggered_word = None;
            self.clear_effects();
            if configured_mode == LyricTransitionMode::Random {
                let picked = self.pick_random_concrete();
                self.resolved_mode = picked;
                self.last_random_mode = Some(picked);
            } else {
                self.resolved_mode = configured_mode;
            }
        } else if self.configured_mode != configured_mode {
            // User changed transition mode live in settings.
            self.configured_mode = configured_mode;
            self.clear_effects();
            if configured_mode == LyricTransitionMode::Random {
                let picked = self.pick_random_concrete();
                self.resolved_mode = picked;
                self.last_random_mode = Some(picked);
            } else {
                self.resolved_mode = configured_mode;
            }
            self.transition_elapsed = 0.0;
            self.line_elapsed = 0.0;
            self.last_triggered_word = None;
        }

        if !enable_transition {
            self.clear_effects();
            self.transition_elapsed = TRANSITION_DURATION_SECS;
            self.active_line_idx = active_idx;
            if let Some(text) = active_idx.and_then(|i| lines.get(i)).map(|l| &l.text) {
                if self.active_line_text != *text {
                    self.active_line_text.clone_from(text);
                }
            } else {
                self.active_line_text.clear();
            }
            self.prev_line_text.clear();
            self.last_pos_ms = pos_ms;
            return;
        }

        // 2. Detect seek / rewind within the same line.
        let rewound = pos_ms.saturating_add(450) < self.last_pos_ms;
        let jumped_forward = pos_ms > self.last_pos_ms.saturating_add(2500);
        if rewound || jumped_forward {
            self.clear_effects();
            self.last_triggered_word = None;
            if rewound {
                self.line_elapsed = 0.0;
                self.transition_elapsed = 0.0;
            }
        }
        self.last_pos_ms = pos_ms;

        // 3. Detect active lyric line change.
        let next_text = active_idx
            .and_then(|i| lines.get(i))
            .map(|l| l.text.as_str())
            .unwrap_or("");
        if active_idx != self.active_line_idx || next_text != self.active_line_text {
            if !self.active_line_text.is_empty() && !rewound && !jumped_forward {
                self.prev_line_text.clone_from(&self.active_line_text);
            } else {
                self.prev_line_text.clear();
            }
            self.active_line_idx = active_idx;
            self.active_line_text.clear();
            self.active_line_text.push_str(next_text);
            self.line_elapsed = 0.0;
            self.transition_elapsed = 0.0;
            self.last_triggered_word = None;

            if let Some(line) = active_idx.and_then(|i| lines.get(i)) {
                if !line.has_word_timings() && playing {
                    self.spawn_line_cascade_burst();
                }
            }
        } else if playing {
            self.line_elapsed = (self.line_elapsed + dt).min(30.0);
        }

        if self.transition_elapsed < TRANSITION_DURATION_SECS {
            self.transition_elapsed = (self.transition_elapsed + dt).min(TRANSITION_DURATION_SECS);
        }

        // 4. Word-timed effect spawns when the current line carries word timings.
        if playing && self.resolved_mode.plays_by_word_timing() {
            if let Some(line) = active_idx.and_then(|i| lines.get(i)) {
                if line.has_word_timings() {
                    let count = line.words.len().max(1);
                    let first_entry_on_line = self.last_triggered_word.is_none();
                    let start_from = self.last_triggered_word.map_or(0, |w| w + 1);
                    let mut last_passed: Option<usize> = None;
                    for (idx, word) in line.words.iter().enumerate().skip(start_from) {
                        if pos_ms < word.start_ms {
                            break;
                        }
                        self.last_triggered_word = Some(idx);
                        if !word.text.trim().is_empty() {
                            if first_entry_on_line {
                                // Entering a line mid-way (e.g. seek or expanding island):
                                // advance past already-sung words and only fire ONE burst on
                                // the currently active word so the particle pool never floods.
                                last_passed = Some(idx);
                            } else {
                                let u = (idx as f32 + 0.5) / count as f32;
                                self.spawn_word_burst(u);
                            }
                        }
                    }
                    if let Some(idx) = last_passed {
                        let u = (idx as f32 + 0.5) / count as f32;
                        self.spawn_word_burst(u);
                    }
                }
            }
        }

        // 5. Step active particle, ink, snowflake, and sakura pools (zero allocations).
        self.step_pools(dt);
    }

    fn spawn_line_cascade_burst(&mut self) {
        match self.resolved_mode {
            LyricTransitionMode::Particles => {
                for i in 0..8 {
                    let u = (i as f32 + 0.5) / 8.0;
                    self.spawn_particles_at(u, 2);
                }
            }
            LyricTransitionMode::Ink => {
                for i in 0..4 {
                    let u = 0.14 + (i as f32 / 3.0) * 0.72;
                    self.spawn_ink_at(u, 1);
                }
            }
            LyricTransitionMode::Snowflake => {
                for i in 0..7 {
                    let u = 0.08 + (i as f32 / 6.0) * 0.84;
                    self.spawn_flake_at(u, false);
                }
            }
            LyricTransitionMode::Sakura => {
                for i in 0..7 {
                    let u = 0.08 + (i as f32 / 6.0) * 0.84;
                    self.spawn_flake_at(u, true);
                }
            }
            _ => {}
        }
    }

    fn spawn_word_burst(&mut self, u: f32) {
        match self.resolved_mode {
            LyricTransitionMode::Particles => self.spawn_particles_at(u, 3),
            LyricTransitionMode::Ink => self.spawn_ink_at(u, 1),
            LyricTransitionMode::Snowflake => self.spawn_flake_at(u, false),
            LyricTransitionMode::Sakura => self.spawn_flake_at(u, true),
            _ => {}
        }
    }

    fn spawn_particles_at(&mut self, u: f32, count: usize) {
        for _ in 0..count {
            let angle = self.next_f32() * std::f32::consts::TAU;
            let speed = 12.0 + self.next_f32() * 26.0;
            let p = FxParticle {
                u: u.clamp(0.03, 0.97),
                dx: (self.next_f32() - 0.5) * 6.0,
                dy: (self.next_f32() - 0.5) * 6.0,
                vx: angle.cos() * speed,
                vy: angle.sin() * speed - 6.0,
                radius: 1.3 + self.next_f32() * 1.9,
                age: 0.0,
                life: 0.55 + self.next_f32() * 0.55,
                use_secondary: (self.next_u64() & 1) == 1,
            };
            if self.particles.len() >= MAX_PARTICLES {
                self.particles.remove(0);
            }
            self.particles.push(p);
        }
    }

    fn spawn_ink_at(&mut self, u: f32, count: usize) {
        for _ in 0..count {
            let blot = InkBlot {
                u: u.clamp(0.05, 0.95),
                dy: (self.next_f32() - 0.5) * 4.0,
                max_radius: 14.0 + self.next_f32() * 14.0,
                age: 0.0,
                life: 0.65 + self.next_f32() * 0.45,
                use_secondary: (self.next_u64() & 1) == 1,
            };
            if self.ink_blots.len() >= MAX_INK_BLOTS {
                self.ink_blots.remove(0);
            }
            self.ink_blots.push(blot);
        }
    }

    fn spawn_flake_at(&mut self, u: f32, sakura: bool) {
        let flake = DriftFlake {
            u: u.clamp(0.04, 0.96),
            dx: (self.next_f32() - 0.5) * 10.0,
            dy: -10.0 - self.next_f32() * 6.0,
            vx: if sakura {
                6.0 + self.next_f32() * 12.0
            } else {
                (self.next_f32() - 0.5) * 6.0
            },
            vy: if sakura {
                12.0 + self.next_f32() * 10.0
            } else {
                10.0 + self.next_f32() * 11.0
            },
            sway_amp: if sakura {
                5.0 + self.next_f32() * 5.0
            } else {
                3.0 + self.next_f32() * 4.0
            },
            sway_freq: 2.2 + self.next_f32() * 1.8,
            sway_phase: self.next_f32() * std::f32::consts::TAU,
            angle: self.next_f32() * std::f32::consts::TAU,
            spin: (self.next_f32() - 0.5) * if sakura { 3.2 } else { 1.6 },
            size: if sakura {
                3.6 + self.next_f32() * 2.4
            } else {
                2.8 + self.next_f32() * 2.2
            },
            age: 0.0,
            life: 1.25 + self.next_f32() * 0.55,
            sakura,
            tone: (self.next_u64() % 3) as u8,
        };
        if self.flakes.len() >= MAX_FLAKES {
            self.flakes.remove(0);
        }
        self.flakes.push(flake);
    }

    fn step_pools(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let drag = (-2.6 * dt).exp();
        self.particles.retain_mut(|p| {
            p.age += dt;
            p.dx += p.vx * dt;
            p.dy += p.vy * dt;
            p.vx *= drag;
            p.vy = p.vy * drag + 8.0 * dt;
            p.age < p.life
        });
        self.ink_blots.retain_mut(|b| {
            b.age += dt;
            b.age < b.life
        });
        self.flakes.retain_mut(|f| {
            f.age += dt;
            f.dx += f.vx * dt;
            f.dy += f.vy * dt;
            f.angle += f.spin * dt;
            f.age < f.life
        });
    }

    /// Returns `true` only while visual motion genuinely needs high-refresh frame pacing.
    /// Once paused and transient effects settle, returns `false` so the window sleeps at 0 FPS.
    pub(crate) fn is_animating(
        &self,
        enable_transition: bool,
        playing: bool,
        has_active_word_timings: bool,
        fluid_glow: bool,
    ) -> bool {
        let has_live_fx = !self.particles.is_empty()
            || !self.ink_blots.is_empty()
            || !self.flakes.is_empty()
            || (enable_transition && self.transition_elapsed < TRANSITION_DURATION_SECS);
        if has_live_fx {
            return true;
        }
        if !playing {
            return false;
        }
        if fluid_glow {
            return true;
        }
        if !enable_transition {
            return false;
        }
        has_active_word_timings
            || self.resolved_mode == LyricTransitionMode::Typewriter
            || self.line_elapsed < 0.85
    }
}

/// Calibrates a vivid cover RGB color for legible contrast on dark or light glass backgrounds.
fn calibrate_vivid_for_bg(rgb: u32, light_bg: bool, alpha: f32) -> D2D1_COLOR_F {
    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
    let b = (rgb & 0xFF) as f32 / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let (nr, ng, nb) = if light_bg {
        if luma > 0.46 {
            let scale = (0.42 / luma.max(0.01)).clamp(0.38, 0.90);
            (r * scale, g * scale, b * scale)
        } else {
            (r, g, b)
        }
    } else if luma < 0.62 {
        let lift = ((0.68 - luma) / (1.0 - luma).max(0.08)).clamp(0.18, 0.74);
        (
            r + (1.0 - r) * lift,
            g + (1.0 - g) * lift,
            b + (1.0 - b) * lift,
        )
    } else {
        (r, g, b)
    };
    D2D1_COLOR_F {
        r: nr.clamp(0.0, 1.0),
        g: ng.clamp(0.0, 1.0),
        b: nb.clamp(0.0, 1.0),
        a: alpha.clamp(0.0, 1.0),
    }
}

/// Resolves the color palette for a concrete transition mode.
///
/// - `Flip`, `Typewriter`, `Ink`, `Particles`: follow the Fluid Ambient Glow cover palette when
///   `fluid_glow_enabled` is `true`; strictly switch to high-contrast neutral grayscale when `false`.
/// - `Snowflake` / `Sakura`: use natural frost-white/ice-blue or sakura-pink palettes calibrated for
///   dark/light backgrounds.
/// - `BlurFade` / `Slide` / `Fade`: use crisp foreground ink with subtle glow tint when enabled.
pub(crate) fn resolve_fx_palette(
    mode: LyricTransitionMode,
    fluid_glow_enabled: bool,
    cover_primary_rgb: u32,
    cover_secondary_rgb: u32,
    light_bg: bool,
    base_ink: D2D1_COLOR_F,
) -> FxPalette {
    let unlit = D2D1_COLOR_F {
        a: (base_ink.a * 0.42).clamp(0.24, 0.52),
        ..base_ink
    };
    if mode.follows_fluid_glow() {
        if fluid_glow_enabled {
            let primary = calibrate_vivid_for_bg(cover_primary_rgb, light_bg, 1.0);
            let secondary = calibrate_vivid_for_bg(cover_secondary_rgb, light_bg, 0.94);
            let glow = D2D1_COLOR_F {
                a: if light_bg { 0.30 } else { 0.36 },
                ..primary
            };
            FxPalette {
                primary,
                secondary,
                glow,
                unlit,
                cursor: primary,
            }
        } else if light_bg {
            FxPalette {
                primary: color(0x181818, 0.96),
                secondary: color(0x525252, 0.88),
                glow: color(0x404040, 0.24),
                unlit: color(0x525252, 0.42),
                cursor: color(0x262626, 0.92),
            }
        } else {
            FxPalette {
                primary: color(0xF5F5F5, 0.98),
                secondary: color(0xBDBDBD, 0.90),
                glow: color(0xD4D4D4, 0.28),
                unlit: color(0xA3A3A3, 0.44),
                cursor: color(0xE5E5E5, 0.94),
            }
        }
    } else if mode == LyricTransitionMode::Snowflake {
        if light_bg {
            FxPalette {
                primary: color(0x1E3A5F, 0.96),
                secondary: color(0x64748B, 0.90),
                glow: color(0x94A3B8, 0.34),
                unlit,
                cursor: color(0x1E3A5F, 0.92),
            }
        } else {
            FxPalette {
                primary: color(0xF8FAFC, 0.98),
                secondary: color(0xBAE6FD, 0.92),
                glow: color(0xE0F2FE, 0.34),
                unlit,
                cursor: color(0xE0F2FE, 0.94),
            }
        }
    } else if mode == LyricTransitionMode::Sakura {
        if light_bg {
            FxPalette {
                primary: color(0xBE185D, 0.96),
                secondary: color(0xEC4899, 0.88),
                glow: color(0xF472B6, 0.32),
                unlit,
                cursor: color(0xBE185D, 0.92),
            }
        } else {
            FxPalette {
                primary: color(0xFCE7F3, 0.98),
                secondary: color(0xF472B6, 0.92),
                glow: color(0xFDA4AF, 0.34),
                unlit,
                cursor: color(0xFBCFE8, 0.94),
            }
        }
    } else {
        // BlurFade / Slide / Fade: crisp high-contrast ink for singing progress.
        let primary = if fluid_glow_enabled {
            let tint = calibrate_vivid_for_bg(cover_primary_rgb, light_bg, 1.0);
            D2D1_COLOR_F {
                r: base_ink.r * 0.72 + tint.r * 0.28,
                g: base_ink.g * 0.72 + tint.g * 0.28,
                b: base_ink.b * 0.72 + tint.b * 0.28,
                a: base_ink.a,
            }
        } else {
            base_ink
        };
        FxPalette {
            primary,
            secondary: base_ink,
            glow: D2D1_COLOR_F { a: 0.28, ..primary },
            unlit,
            cursor: primary,
        }
    }
}

struct RenderToken<'a> {
    text: &'a str,
    /// `< 0.0` = not yet reached, `0.0..1.0` = currently animating, `>= 1.0` = settled.
    progress: f32,
}

fn build_render_tokens<'a>(
    line: &'a LyricLine,
    pos_ms: u64,
    line_elapsed: f32,
) -> (Vec<RenderToken<'a>>, Vec<(u32, u32)>) {
    if line.has_word_timings() {
        let mut tokens = Vec::with_capacity(line.words.len());
        let mut ranges = Vec::with_capacity(line.words.len());
        let mut offset_u16 = 0u32;
        for w in &line.words {
            let len_u16 = w.text.encode_utf16().count() as u32;
            let progress = if pos_ms < w.start_ms {
                -1.0
            } else {
                let dur = w.duration_ms.max(120) as f32;
                ((pos_ms.saturating_sub(w.start_ms)) as f32 / dur).clamp(0.0, 1.0)
            };
            tokens.push(RenderToken {
                text: w.text.as_str(),
                progress,
            });
            ranges.push((offset_u16, len_u16));
            offset_u16 = offset_u16.saturating_add(len_u16);
        }
        return (tokens, ranges);
    }

    // No word timings: build short cascade tokens from characters/words (capped at MAX_CASCADE_TOKENS).
    let mut slices: Vec<(&'a str, u32, u32)> = Vec::new();
    let mut u16_pos = 0u32;
    let bytes = line.text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = line.text[i..].chars().next().unwrap();
        if ch.is_ascii_alphanumeric() {
            let start = i;
            let mut end = i + ch.len_utf8();
            while end < bytes.len() {
                let next_c = line.text[end..].chars().next().unwrap();
                if next_c.is_ascii_alphanumeric() || next_c == '\'' {
                    end += next_c.len_utf8();
                } else {
                    break;
                }
            }
            if end < bytes.len() && line.text.as_bytes()[end] == b' ' {
                end += 1;
            }
            let s = &line.text[start..end];
            let len_u16 = s.encode_utf16().count() as u32;
            slices.push((s, u16_pos, len_u16));
            u16_pos = u16_pos.saturating_add(len_u16);
            i = end;
        } else {
            let end = i + ch.len_utf8();
            let s = &line.text[i..end];
            let len_u16 = s.encode_utf16().count() as u32;
            slices.push((s, u16_pos, len_u16));
            u16_pos = u16_pos.saturating_add(len_u16);
            i = end;
        }
    }

    // Merge into <= MAX_CASCADE_TOKENS chunks so ultra-long lines stay ultra-fast.
    if slices.len() > MAX_CASCADE_TOKENS {
        let group = slices.len().div_ceil(MAX_CASCADE_TOKENS);
        let mut merged = Vec::with_capacity(MAX_CASCADE_TOKENS);
        for chunk in slices.chunks(group) {
            let first = chunk.first().unwrap();
            let last = chunk.last().unwrap();
            let byte_start = first.0.as_ptr() as usize - line.text.as_ptr() as usize;
            let byte_end = (last.0.as_ptr() as usize - line.text.as_ptr() as usize) + last.0.len();
            let total_u16: u32 = chunk.iter().map(|c| c.2).sum();
            merged.push((&line.text[byte_start..byte_end], first.1, total_u16));
        }
        slices = merged;
    }

    let n = slices.len().max(1);
    let total_cascade = 0.56_f32;
    let step = if n > 1 {
        (total_cascade * 0.72) / (n - 1) as f32
    } else {
        0.0
    };
    let token_dur = 0.24_f32;
    let mut tokens = Vec::with_capacity(n);
    let mut ranges = Vec::with_capacity(n);
    for (idx, (s, start_u16, len_u16)) in slices.into_iter().enumerate() {
        let trigger = idx as f32 * step;
        let progress = if line_elapsed < trigger {
            -1.0
        } else {
            ((line_elapsed - trigger) / token_dur).clamp(0.0, 1.0)
        };
        tokens.push(RenderToken { text: s, progress });
        ranges.push((start_u16, len_u16));
    }
    (tokens, ranges)
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    let c1 = 1.35;
    let c3 = c1 + 1.0;
    1.0 + c3 * t * t * t + c1 * t * t
}

#[inline]
fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Computes exact horizontal pixel sweep boundary `cut_x` for a word-timed lyric line.
/// Returns `None` when the line has no word timings.
pub(crate) fn compute_word_sweep_x(
    g: &Graphics,
    line: &LyricLine,
    pos_ms: u64,
    rect: Rect,
    font: Font,
    center: bool,
    scale: f32,
) -> Option<(f32, f32, f32)> {
    if !line.has_word_timings() {
        return None;
    }
    let mut ranges = Vec::with_capacity(line.words.len());
    let mut u16_pos = 0u32;
    for w in &line.words {
        let len = w.text.encode_utf16().count() as u32;
        ranges.push((u16_pos, len));
        u16_pos = u16_pos.saturating_add(len);
    }
    let metrics = g.measure_lyric_word_spans(&line.text, &ranges, rect, font, center, scale);
    if metrics.words.len() != line.words.len() || metrics.text_width <= 0.5 {
        return None;
    }
    let mut cut_x = metrics.text_left;
    for (word, wm) in line.words.iter().zip(metrics.words.iter()) {
        if pos_ms < word.start_ms {
            break;
        }
        let dur = word.duration_ms.max(1);
        let end_ms = word.start_ms.saturating_add(dur);
        if pos_ms >= end_ms {
            cut_x = cut_x.max(wm.left + wm.width);
        } else {
            let frac = (pos_ms.saturating_sub(word.start_ms) as f32 / dur as f32).clamp(0.0, 1.0);
            cut_x = cut_x.max(wm.left + wm.width * frac);
            break;
        }
    }
    Some((metrics.text_left, metrics.text_width, cut_x))
}

/// Renders the active Dynamic Island lyric line with all 9 concrete transition modes,
/// word-level singing progress (BlurFade/Slide/Fade), word-timed playback (Flip/Typewriter/
/// Particles/Ink/Snowflake/Sakura), and Fluid Ambient Glow vs Grayscale color linkage.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_active_lyric(
    g: &Graphics,
    rect: Rect,
    font: Font,
    scale: f32,
    center: bool,
    light: bool,
    base_ink: D2D1_COLOR_F,
    line: &LyricLine,
    pos_ms: u64,
    fx: &LyricFxState,
    enable_transition: bool,
    fluid_glow: bool,
    draw_prev_exit: bool,
) {
    if !enable_transition {
        g.text_scaled_crisp(&line.text, rect, font, base_ink, center, scale, light);
        return;
    }

    let mode = fx.resolved_mode();
    let (cover_p, cover_s) = g.active_media_palette();
    let pal = resolve_fx_palette(mode, fluid_glow, cover_p, cover_s, light, base_ink);
    let t = fx.transition_progress();
    let e = ease_out_cubic(t);

    if mode.uses_word_progress() {
        render_progress_group(
            g,
            rect,
            font,
            scale,
            center,
            light,
            base_ink,
            &pal,
            mode,
            line,
            pos_ms,
            fx,
            t,
            e,
            draw_prev_exit,
        );
        return;
    }

    // Word-playback group: draw fading previous line on single-line HoverPeek bar if transitioning.
    if draw_prev_exit && t < 0.45 && !fx.prev_line_text().is_empty() {
        let out_t = (t / 0.45).clamp(0.0, 1.0);
        let out_col = D2D1_COLOR_F {
            a: (base_ink.a * (1.0 - out_t) * 0.55).clamp(0.0, 1.0),
            ..base_ink
        };
        let shift_r = Rect {
            top: rect.top - out_t * 6.0,
            bottom: rect.bottom - out_t * 6.0,
            ..rect
        };
        g.text_scaled_crisp(
            fx.prev_line_text(),
            shift_r,
            font,
            out_col,
            center,
            scale,
            light,
        );
    }

    let (tokens, ranges) = build_render_tokens(line, pos_ms, fx.line_elapsed);
    let metrics = g.measure_lyric_word_spans(&line.text, &ranges, rect, font, center, scale);
    let span_left = metrics.text_left;
    let span_w = metrics.text_width.max(40.0);
    let cy = (rect.top + rect.bottom) * 0.5;

    // 1. Background effects layer (ink blots behind text).
    if mode == LyricTransitionMode::Ink {
        for blot in &fx.ink_blots {
            let p = (blot.age / blot.life).clamp(0.0, 1.0);
            let r = blot.max_radius * ease_out_cubic(p);
            let fade = (1.0 - p).powf(1.5) * if light { 0.24 } else { 0.30 };
            let c = if blot.use_secondary {
                pal.secondary
            } else {
                pal.primary
            };
            let bx = span_left + blot.u * span_w;
            let by = cy + blot.dy;
            g.fill_circle(bx, by, r, D2D1_COLOR_F { a: fade, ..c });
            if r > 4.0 {
                g.fill_circle(
                    bx,
                    by,
                    r * 0.52,
                    D2D1_COLOR_F {
                        a: fade * 0.65,
                        ..c
                    },
                );
            }
        }
    }

    // 2. Render each word/token with mode-specific motion.
    let mut last_visible_right: Option<(f32, f32, f32)> = None;
    for (tok, wm) in tokens.iter().zip(metrics.words.iter()) {
        if tok.text.is_empty() {
            continue;
        }
        let word_clip = Rect::xywh(
            wm.left - 2.0,
            rect.top - 10.0,
            wm.width + 4.0,
            (rect.bottom - rect.top) + 20.0,
        );
        let word_anchor = (wm.left + wm.width * 0.5, cy);

        match mode {
            LyricTransitionMode::Flip => {
                if tok.progress < 0.0 {
                    // Subtle resting ghost card before this word's timestamp arrives.
                    let ghost = D2D1_COLOR_F {
                        a: (base_ink.a * 0.16).clamp(0.06, 0.22),
                        ..base_ink
                    };
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, ghost, center, scale, light);
                    });
                } else {
                    let p = tok.progress;
                    let flip_e = ease_out_back(p.min(1.0));
                    let sy = (0.08 + 0.92 * flip_e).clamp(0.08, 1.08);
                    let dy = (1.0 - ease_out_cubic(p)) * 3.0;
                    // Brief specular flip-card plate peaking at the midpoint of the flip.
                    let plate_a = (1.0 - (p * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * pal.glow.a;
                    if plate_a > 0.01 && wm.width > 2.0 {
                        let card_h = (metrics.line_height * sy).max(4.0);
                        g.rounded(
                            Rect::xywh(wm.left - 1.5, cy - card_h * 0.5, wm.width + 3.0, card_h),
                            4.0,
                            D2D1_COLOR_F {
                                a: plate_a,
                                ..pal.glow
                            },
                        );
                    }
                    let word_col = lerp_color(pal.primary, base_ink, ease_out_cubic(p) * 0.62);
                    let prior = g.push_anchor_transform_xy(word_anchor, (0.0, dy), 1.0, sy);
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, word_col, center, scale, light);
                    });
                    g.restore_transform(&prior);
                }
            }
            LyricTransitionMode::Typewriter => {
                if tok.progress < 0.0 {
                    continue;
                }
                let p = tok.progress;
                let word_col = lerp_color(pal.primary, base_ink, ease_out_cubic(p) * 0.70);
                g.with_clip(word_clip, || {
                    g.text_scaled_crisp(&line.text, rect, font, word_col, center, scale, light);
                });
                last_visible_right = Some((wm.left + wm.width, wm.top, wm.height));
            }
            LyricTransitionMode::Particles => {
                if tok.progress < 0.0 {
                    let ghost = D2D1_COLOR_F {
                        a: (base_ink.a * 0.14).clamp(0.05, 0.20),
                        ..base_ink
                    };
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, ghost, center, scale, light);
                    });
                } else {
                    let p = tok.progress;
                    let ep = ease_out_cubic(p);
                    let sc = 0.78 + 0.22 * ep;
                    let word_col = lerp_color(pal.primary, base_ink, ep * 0.68);
                    let word_col = D2D1_COLOR_F {
                        a: (word_col.a * (0.35 + 0.65 * ep)).clamp(0.0, 1.0),
                        ..word_col
                    };
                    let prior = g.push_anchor_transform_xy(word_anchor, (0.0, 0.0), sc, sc);
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, word_col, center, scale, light);
                    });
                    g.restore_transform(&prior);
                }
            }
            LyricTransitionMode::Ink => {
                if tok.progress < 0.0 {
                    let ghost = D2D1_COLOR_F {
                        a: (base_ink.a * 0.14).clamp(0.05, 0.18),
                        ..base_ink
                    };
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, ghost, center, scale, light);
                    });
                } else {
                    let p = tok.progress;
                    let ep = ease_out_cubic(p);
                    let blur = (1.0 - ep) * 3.0;
                    let word_col = lerp_color(pal.primary, base_ink, ep * 0.65);
                    let word_col = D2D1_COLOR_F {
                        a: (word_col.a * (0.28 + 0.72 * ep)).clamp(0.0, 1.0),
                        ..word_col
                    };
                    g.with_clip(word_clip, || {
                        g.draw_soft_blur_text(
                            &line.text, rect, font, word_col, center, scale, blur, light,
                        );
                    });
                }
            }
            LyricTransitionMode::Snowflake | LyricTransitionMode::Sakura => {
                if tok.progress < 0.0 {
                    let ghost = D2D1_COLOR_F {
                        a: (base_ink.a * 0.18).clamp(0.08, 0.24),
                        ..base_ink
                    };
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, ghost, center, scale, light);
                    });
                } else {
                    let p = tok.progress;
                    let ep = ease_out_cubic(p);
                    let dy = (1.0 - ep)
                        * if mode == LyricTransitionMode::Sakura {
                            4.5
                        } else {
                            -3.5
                        };
                    let sc = 0.90 + 0.10 * ep;
                    let word_col = lerp_color(pal.secondary, base_ink, ep * 0.78);
                    let word_col = D2D1_COLOR_F {
                        a: (word_col.a * (0.30 + 0.70 * ep)).clamp(0.0, 1.0),
                        ..word_col
                    };
                    let prior = g.push_anchor_transform_xy(word_anchor, (0.0, dy), sc, sc);
                    g.with_clip(word_clip, || {
                        g.text_scaled_crisp(&line.text, rect, font, word_col, center, scale, light);
                    });
                    g.restore_transform(&prior);
                }
            }
            _ => {}
        }
    }

    // 3. Typewriter breathing caret positioned precisely after the latest revealed word.
    if mode == LyricTransitionMode::Typewriter {
        let (cx, caret_h) = if let Some((rx, _top, wh)) = last_visible_right {
            (rx + 2.0, (wh * 0.78).clamp(11.0, 22.0))
        } else {
            (
                span_left + 1.0,
                (metrics.line_height * 0.78).clamp(11.0, 22.0),
            )
        };
        let blink = 0.45 + 0.55 * (fx.phase * 3.4).sin().abs();
        let caret_col = D2D1_COLOR_F {
            a: (pal.cursor.a * blink).clamp(0.20, 0.98),
            ..pal.cursor
        };
        g.rounded(
            Rect::xywh(cx, cy - caret_h * 0.5, 2.0, caret_h),
            1.0,
            caret_col,
        );
    }

    // 4. Foreground effects layer (particles, snowflakes, sakura petals).
    if mode == LyricTransitionMode::Particles {
        for pt in &fx.particles {
            let p = (pt.age / pt.life).clamp(0.0, 1.0);
            let fade = (1.0 - p).powf(1.3);
            let c = if pt.use_secondary {
                pal.secondary
            } else {
                pal.primary
            };
            let px = span_left + pt.u * span_w + pt.dx;
            let py = cy + pt.dy;
            let rad = pt.radius * (1.0 - 0.35 * p);
            g.fill_circle(
                px,
                py,
                rad * 2.0,
                D2D1_COLOR_F {
                    a: fade * 0.24,
                    ..c
                },
            );
            g.fill_circle(
                px,
                py,
                rad,
                D2D1_COLOR_F {
                    a: fade * 0.92,
                    ..c
                },
            );
        }
    } else if matches!(
        mode,
        LyricTransitionMode::Snowflake | LyricTransitionMode::Sakura
    ) {
        let clip_fx = Rect::xywh(
            rect.left - 8.0,
            rect.top - 14.0,
            (rect.right - rect.left) + 16.0,
            (rect.bottom - rect.top) + 28.0,
        );
        g.with_clip(clip_fx, || {
            for fl in &fx.flakes {
                let p = (fl.age / fl.life).clamp(0.0, 1.0);
                let fade = (p / 0.18).min(1.0) * (1.0 - p).powf(1.15);
                let sway = (fl.age * fl.sway_freq + fl.sway_phase).sin() * fl.sway_amp;
                let px = span_left + fl.u * span_w + fl.dx + sway;
                let py = cy + fl.dy;
                if fl.sakura {
                    let petal_rgb = match fl.tone {
                        0 => {
                            if light {
                                0xEC4899
                            } else {
                                0xFBCFE8
                            }
                        }
                        1 => {
                            if light {
                                0xDB2777
                            } else {
                                0xF9A8D4
                            }
                        }
                        _ => {
                            if light {
                                0xE11D48
                            } else {
                                0xFDA4AF
                            }
                        }
                    };
                    let flip = 0.35 + 0.65 * (fl.angle * 1.35).cos().abs();
                    g.draw_sakura_petal(
                        px,
                        py,
                        fl.size,
                        fl.angle,
                        flip,
                        color(petal_rgb, fade * 0.88),
                    );
                } else {
                    let snow_rgb = match fl.tone {
                        0 => {
                            if light {
                                0x334155
                            } else {
                                0xFFFFFF
                            }
                        }
                        1 => {
                            if light {
                                0x0284C7
                            } else {
                                0xBAE6FD
                            }
                        }
                        _ => {
                            if light {
                                0x475569
                            } else {
                                0xE0F2FE
                            }
                        }
                    };
                    g.draw_snowflake(px, py, fl.size, fl.angle, color(snow_rgb, fade * 0.88));
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_progress_group(
    g: &Graphics,
    rect: Rect,
    font: Font,
    scale: f32,
    center: bool,
    light: bool,
    base_ink: D2D1_COLOR_F,
    pal: &FxPalette,
    mode: LyricTransitionMode,
    line: &LyricLine,
    pos_ms: u64,
    fx: &LyricFxState,
    t: f32,
    e: f32,
    draw_prev_exit: bool,
) {
    // 1. Outgoing line on single-line HoverPeek bar.
    if draw_prev_exit && t < 0.65 && !fx.prev_line_text().is_empty() {
        let out_t = (t / 0.65).clamp(0.0, 1.0);
        let out_a = (base_ink.a * (1.0 - ease_out_cubic(out_t))).clamp(0.0, 1.0);
        let out_col = D2D1_COLOR_F {
            a: out_a,
            ..base_ink
        };
        match mode {
            LyricTransitionMode::BlurFade => {
                let shifted = Rect {
                    top: rect.top - out_t * 5.0,
                    bottom: rect.bottom - out_t * 5.0,
                    ..rect
                };
                g.draw_soft_blur_text(
                    fx.prev_line_text(),
                    shifted,
                    font,
                    out_col,
                    center,
                    scale * (1.0 - 0.03 * out_t),
                    out_t * 4.2,
                    light,
                );
            }
            LyricTransitionMode::Slide => {
                let dy = -13.0 * ease_out_cubic(out_t);
                let shifted = Rect {
                    top: rect.top + dy,
                    bottom: rect.bottom + dy,
                    ..rect
                };
                g.text_scaled_crisp(
                    fx.prev_line_text(),
                    shifted,
                    font,
                    out_col,
                    center,
                    scale,
                    light,
                );
            }
            LyricTransitionMode::Fade => {
                g.text_scaled_crisp(
                    fx.prev_line_text(),
                    rect,
                    font,
                    out_col,
                    center,
                    scale,
                    light,
                );
            }
            _ => {}
        }
    }

    // 2. Incoming/active line geometry transform.
    let (draw_rect, draw_scale, in_alpha, blur_dp) = match mode {
        LyricTransitionMode::BlurFade => (
            Rect {
                top: rect.top + (1.0 - e) * 4.0,
                bottom: rect.bottom + (1.0 - e) * 4.0,
                ..rect
            },
            scale * (0.97 + 0.03 * e),
            (base_ink.a * (0.20 + 0.80 * e)).clamp(0.0, 1.0),
            (1.0 - e) * 3.8,
        ),
        LyricTransitionMode::Slide => {
            let slide_e = ease_out_back(t);
            let dy = (1.0 - slide_e) * 12.0;
            (
                Rect {
                    top: rect.top + dy,
                    bottom: rect.bottom + dy,
                    ..rect
                },
                scale,
                (base_ink.a * (0.25 + 0.75 * e)).clamp(0.0, 1.0),
                0.0,
            )
        }
        LyricTransitionMode::Fade => (
            rect,
            scale,
            (base_ink.a * (0.12 + 0.88 * e)).clamp(0.0, 1.0),
            0.0,
        ),
        _ => (rect, scale, base_ink.a, 0.0),
    };

    // 3. When word timings exist, display exact word-level singing progress!
    if let Some((text_left, _text_w, cut_x)) =
        compute_word_sweep_x(g, line, pos_ms, draw_rect, font, center, draw_scale)
    {
        let unlit_col = D2D1_COLOR_F {
            a: (pal.unlit.a * (in_alpha / base_ink.a.max(0.01))).clamp(0.16, 0.56),
            ..pal.unlit
        };
        let sung_col = D2D1_COLOR_F {
            a: in_alpha,
            ..pal.primary
        };
        if blur_dp > 0.35 {
            g.draw_soft_blur_text(
                &line.text, draw_rect, font, unlit_col, center, draw_scale, blur_dp, light,
            );
        } else {
            g.text_scaled_crisp(
                &line.text, draw_rect, font, unlit_col, center, draw_scale, light,
            );
        }
        let sweep_w = (cut_x - text_left).max(0.0);
        if sweep_w > 0.5 {
            let clip = Rect::xywh(
                text_left - 2.0,
                draw_rect.top - 6.0,
                sweep_w + 2.0,
                (draw_rect.bottom - draw_rect.top) + 12.0,
            );
            g.with_clip(clip, || {
                if blur_dp > 0.35 {
                    g.draw_soft_blur_text(
                        &line.text,
                        draw_rect,
                        font,
                        sung_col,
                        center,
                        draw_scale,
                        blur_dp * 0.7,
                        light,
                    );
                } else {
                    g.text_scaled_crisp(
                        &line.text, draw_rect, font, sung_col, center, draw_scale, light,
                    );
                }
            });
        }
    } else {
        // No word timings: clean whole-line transition (no fake progress sweep).
        let line_col = D2D1_COLOR_F {
            a: in_alpha,
            ..base_ink
        };
        if blur_dp > 0.35 {
            g.draw_soft_blur_text(
                &line.text, draw_rect, font, line_col, center, draw_scale, blur_dp, light,
            );
        } else {
            g.text_scaled_crisp(
                &line.text, draw_rect, font, line_col, center, draw_scale, light,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use xz_core::LyricWord;

    fn sample_word_line() -> LyricLine {
        LyricLine {
            time_ms: 1000,
            text: "你好World".into(),
            translation: None,
            words: vec![
                LyricWord {
                    start_ms: 1000,
                    duration_ms: 400,
                    text: "你".into(),
                },
                LyricWord {
                    start_ms: 1400,
                    duration_ms: 400,
                    text: "好".into(),
                },
                LyricWord {
                    start_ms: 1800,
                    duration_ms: 600,
                    text: "World".into(),
                },
            ],
        }
    }

    #[test]
    fn random_mode_covers_all_nine_transitions_and_switches_per_track_without_repeats() {
        let mut fx = LyricFxState::default();
        let line = sample_word_line();
        let lines = [line];
        let mut seen = HashSet::new();
        let mut prev = None;
        for i in 0..160 {
            let key = format!("Song {i} - Artist");
            fx.step(
                0.016,
                &key,
                &lines,
                Some(0),
                1000,
                true,
                true,
                LyricTransitionMode::Random,
                true,
            );
            let mode = fx.resolved_mode();
            assert_ne!(mode, LyricTransitionMode::Random);
            if let Some(p) = prev {
                assert_ne!(mode, p, "consecutive tracks must not repeat random mode");
            }
            prev = Some(mode);
            seen.insert(mode);

            // Stepping inside the same track must keep the resolved mode completely stable.
            fx.step(
                0.05,
                &key,
                &lines,
                Some(0),
                1500,
                true,
                true,
                LyricTransitionMode::Random,
                true,
            );
            assert_eq!(fx.resolved_mode(), mode);
        }
        assert_eq!(
            seen.len(),
            LyricTransitionMode::ALL_CONCRETE.len(),
            "Random mode must cover all 9 concrete transitions, saw {seen:?}"
        );
    }

    #[test]
    fn fluid_glow_toggle_switches_four_accent_modes_between_cover_color_and_strict_grayscale() {
        let ink = color(0xF8FAFC, 1.0);
        for mode in [
            LyricTransitionMode::Flip,
            LyricTransitionMode::Typewriter,
            LyricTransitionMode::Ink,
            LyricTransitionMode::Particles,
        ] {
            for light in [false, true] {
                let vivid = resolve_fx_palette(mode, true, 0xFF3366, 0x22D3EE, light, ink);
                let vivid_chroma = vivid.primary.r.max(vivid.primary.g).max(vivid.primary.b)
                    - vivid.primary.r.min(vivid.primary.g).min(vivid.primary.b);
                assert!(
                    vivid_chroma > 0.15,
                    "{mode:?} with fluid glow ON must reflect cover hue (chroma={vivid_chroma})"
                );

                let gray = resolve_fx_palette(mode, false, 0xFF3366, 0x22D3EE, light, ink);
                for c in [gray.primary, gray.secondary, gray.glow, gray.cursor] {
                    let chroma = c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b);
                    assert!(
                        chroma <= 0.02,
                        "{mode:?} with fluid glow OFF must be strict grayscale, got {c:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn word_timed_modes_trigger_per_word_cap_pools_and_settle_to_idle_when_paused() {
        let mut fx = LyricFxState::default();
        let lines = [sample_word_line()];
        // Trigger words progressively at 1050ms, 1450ms, 1850ms under Particles mode.
        fx.step(
            0.016,
            "TrackA",
            &lines,
            Some(0),
            1050,
            true,
            true,
            LyricTransitionMode::Particles,
            true,
        );
        let after_w0 = fx.particles.len();
        assert!(after_w0 > 0);
        fx.step(
            0.016,
            "TrackA",
            &lines,
            Some(0),
            1450,
            true,
            true,
            LyricTransitionMode::Particles,
            true,
        );
        assert!(fx.particles.len() > after_w0);
        assert!(fx.particles.len() <= MAX_PARTICLES);

        // Pausing lets remaining particles decay cleanly and then returns is_animating == false.
        for _ in 0..45 {
            fx.step(
                0.05,
                "TrackA",
                &lines,
                Some(0),
                1450,
                false,
                true,
                LyricTransitionMode::Particles,
                false,
            );
        }
        assert!(fx.particles.is_empty());
        assert!(!fx.is_animating(true, false, true, false));

        // Disabling lyric transitions immediately clears pools and reports idle.
        fx.step(
            0.016,
            "TrackA",
            &lines,
            Some(0),
            1850,
            true,
            false,
            LyricTransitionMode::Sakura,
            false,
        );
        assert!(fx.flakes.is_empty());
        assert!(!fx.is_animating(false, true, true, false));
    }

    #[test]
    fn word_tokens_respect_word_timings_and_cascade_fallback() {
        let timed = sample_word_line();
        let (toks, ranges) = build_render_tokens(&timed, 1200, 0.2);
        assert_eq!(toks.len(), 3);
        assert_eq!(ranges, vec![(0, 1), (1, 1), (2, 5)]);
        assert!((toks[0].progress - 0.5).abs() < 0.01);
        assert!(toks[1].progress < 0.0);
        assert!(toks[2].progress < 0.0);

        let plain = LyricLine {
            time_ms: 1000,
            text: "Hello world 你好".into(),
            translation: None,
            words: Vec::new(),
        };
        let (ptoks, _) = build_render_tokens(&plain, 1200, 0.9);
        assert!(ptoks.len() >= 4);
        assert!(ptoks.iter().all(|t| t.progress >= 0.99));
    }

    #[test]
    fn mid_line_entry_only_spawns_current_word_burst_once() {
        let mut fx = LyricFxState::default();
        let long_line = LyricLine {
            time_ms: 1000,
            text: "abcdefghij".into(),
            translation: None,
            words: (0..10u64)
                .map(|i| LyricWord {
                    start_ms: 1000 + i * 200,
                    duration_ms: 200,
                    text: ((b'a' + i as u8) as char).to_string(),
                })
                .collect(),
        };
        let lines = vec![long_line];
        // Jump straight into word #8 (2650ms) on first entry of the line.
        fx.step(
            0.016,
            "TrackMid",
            &lines,
            Some(0),
            2650,
            true,
            true,
            LyricTransitionMode::Particles,
            true,
        );
        // Must NOT spawn 9 words × burst (which would saturate MAX_PARTICLES=56).
        assert!(
            fx.particles.len() <= 16,
            "mid-line entry flooded particle pool: {}",
            fx.particles.len()
        );
        assert_eq!(fx.last_triggered_word, Some(8));
    }
}
