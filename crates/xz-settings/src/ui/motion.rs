use std::collections::HashMap;
use std::f32::consts::TAU;
use std::time::Instant;

/// SwiftUI-aligned spring parameters (`damping` ratio, `response` in seconds).
/// Fine-tune feel centrally right here.
#[derive(Clone, Copy, Debug)]
pub struct SpringPreset {
    pub damping: f32,
    pub response: f32,
}

/// 1. Tactile button / theme card press recoil (1.0 -> 0.965 -> 1.0)
pub const PRESS_TACTILE: SpringPreset = SpringPreset {
    damping: 0.78,
    response: 0.22,
};

/// 2. Sidebar active pill & segmented control glide (gentle underdamped overshoot)
pub const LIQUID_PILL: SpringPreset = SpringPreset {
    damping: 0.72,
    response: 0.28,
};

/// 3. Jelly toggle switch travel & horizontal squash-stretch
pub const TOGGLE_JELLY: SpringPreset = SpringPreset {
    damping: 0.65,
    response: 0.26,
};

/// 4. Page cross-fade settle & dual-theme palette transition (near-critical damping)
pub const PAGE_SETTLE: SpringPreset = SpringPreset {
    damping: 0.92,
    response: 0.24,
};

#[derive(Clone, Debug)]
pub struct SpringValue {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl SpringValue {
    pub fn settled(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn is_moving(&self) -> bool {
        (self.value - self.target).abs() > 0.002 || self.velocity.abs() > 0.01
    }

    /// 240 Hz sub-stepped semi-implicit Euler spring integration so animations stay identical at 60–240Hz.
    pub fn step(&mut self, dt_sec: f32, preset: SpringPreset) -> bool {
        if !self.is_moving() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt_sec.clamp(0.001, 0.05);
        let omega = TAU / preset.response.max(0.08);
        let stiffness = omega * omega;
        let damping = 2.0 * preset.damping * omega;

        let substeps = ((dt * 240.0).ceil() as u32).clamp(1, 16);
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            let accel = -stiffness * (self.value - self.target) - damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }

        if (self.value - self.target).abs() <= 0.002 && self.velocity.abs() <= 0.01 {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

pub struct MotionController {
    pub last_tick: Option<Instant>,
    pub nav_index: SpringValue,
    pub theme_blend: SpringValue,
    pub page_enter: SpringValue,
    pub preview_height: SpringValue,
    pub preview_ear: SpringValue,
    pub preview_bottom: SpringValue,
    pub style_seg: SpringValue,
    pub toggles: HashMap<&'static str, SpringValue>,
    pub toggle_press: HashMap<&'static str, SpringValue>,
    pub card_press: HashMap<&'static str, SpringValue>,
}

impl MotionController {
    pub fn new(initial_theme_blend: f32, preview_dims: (f32, f32, f32)) -> Self {
        Self {
            last_tick: None,
            nav_index: SpringValue::settled(1.0), // Personalization is tab 1
            theme_blend: SpringValue::settled(initial_theme_blend),
            page_enter: SpringValue::settled(1.0),
            preview_height: SpringValue::settled(preview_dims.0),
            preview_ear: SpringValue::settled(preview_dims.1),
            preview_bottom: SpringValue::settled(preview_dims.2),
            style_seg: SpringValue::settled(initial_theme_blend),
            toggles: HashMap::new(),
            toggle_press: HashMap::new(),
            card_press: HashMap::new(),
        }
    }

    pub fn sync_toggle(&mut self, key: &'static str, on: bool) -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        let entry = self
            .toggles
            .entry(key)
            .or_insert_with(|| SpringValue::settled(target));
        entry.target = target;
        entry.value
    }

    pub fn toggle_stretch(&mut self, key: &'static str, pressed: bool) -> f32 {
        let target = if pressed { 1.0 } else { 0.0 };
        let entry = self
            .toggle_press
            .entry(key)
            .or_insert_with(|| SpringValue::settled(0.0));
        entry.target = target;
        entry.value
    }

    pub fn card_scale(&mut self, key: &'static str, pressed: bool) -> f32 {
        let target = if pressed { 0.965 } else { 1.0 };
        let entry = self
            .card_press
            .entry(key)
            .or_insert_with(|| SpringValue::settled(1.0));
        entry.target = target;
        entry.value
    }

    pub fn trigger_page_enter(&mut self) {
        self.page_enter.value = 0.0;
        self.page_enter.velocity = 1.6;
        self.page_enter.target = 1.0;
    }

    pub fn is_animating(&self) -> bool {
        self.nav_index.is_moving()
            || self.theme_blend.is_moving()
            || self.page_enter.is_moving()
            || self.preview_height.is_moving()
            || self.preview_ear.is_moving()
            || self.preview_bottom.is_moving()
            || self.style_seg.is_moving()
            || self.toggles.values().any(SpringValue::is_moving)
            || self.toggle_press.values().any(SpringValue::is_moving)
            || self.card_press.values().any(SpringValue::is_moving)
    }

    /// Returns true if any spring actually advanced this frame.
    pub fn step(&mut self, now: Instant) -> bool {
        let dt = self
            .last_tick
            .map_or(1.0 / 120.0, |prev| now.duration_since(prev).as_secs_f32());
        self.last_tick = Some(now);

        let mut moved = false;
        moved |= self.nav_index.step(dt, LIQUID_PILL);
        moved |= self.theme_blend.step(dt, PAGE_SETTLE);
        moved |= self.page_enter.step(dt, PAGE_SETTLE);
        moved |= self.preview_height.step(dt, TOGGLE_JELLY);
        moved |= self.preview_ear.step(dt, LIQUID_PILL);
        moved |= self.preview_bottom.step(dt, LIQUID_PILL);
        moved |= self.style_seg.step(dt, LIQUID_PILL);
        for s in self.toggles.values_mut() {
            moved |= s.step(dt, TOGGLE_JELLY);
        }
        for s in self.toggle_press.values_mut() {
            moved |= s.step(dt, PRESS_TACTILE);
        }
        for s in self.card_press.values_mut() {
            moved |= s.step(dt, PRESS_TACTILE);
        }

        if !moved {
            self.last_tick = None;
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_springs_converge_to_zero_fps_idle() {
        let mut motion = MotionController::new(0.0, (42.0, 14.0, 20.0));
        motion.nav_index.set_target(3.0);
        motion.theme_blend.set_target(1.0);
        motion.trigger_page_enter();
        motion.sync_toggle("autostart", true);
        motion.toggle_stretch("autostart", true);
        assert!(motion.is_animating());

        let start = Instant::now();
        for step in 1..=180 {
            motion.step(start + std::time::Duration::from_secs_f32(step as f32 / 120.0));
        }
        assert!(!motion.is_animating());
        assert!((motion.nav_index.value - 3.0).abs() < 0.01);
        assert!((motion.theme_blend.value - 1.0).abs() < 0.01);
    }
}
