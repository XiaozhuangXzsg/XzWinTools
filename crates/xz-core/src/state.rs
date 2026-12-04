use crate::config::{AppConfig, PersonalizationConfig};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotchState {
    Dormant,
    HoverPeek,
    ExpandedPanel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotchTab {
    Home,
    Notifications,
    System,
    Clipboard,
    Plugins,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HoverCycleView {
    Media,
    System,
    Clipboard,
    Notifications,
}

impl HoverCycleView {
    pub fn next(self) -> Self {
        match self {
            Self::Media => Self::System,
            Self::System => Self::Clipboard,
            Self::Clipboard => Self::Notifications,
            Self::Notifications => Self::Media,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Media => Self::Notifications,
            Self::System => Self::Media,
            Self::Clipboard => Self::System,
            Self::Notifications => Self::Clipboard,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct QuickToggles {
    pub hover_expand: bool,
    pub click_through: bool,
    pub muted: bool,
    pub focus_mode: bool,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaSnapshot {
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_app: String,
    pub duration_sec: f64,
    pub position_sec: f64,
    pub thumbnail_bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemSnapshot {
    pub cpu_percent: f32,
    pub memory_used_gb: f32,
    pub memory_total_gb: f32,
    pub download_mbps: f32,
    pub upload_mbps: f32,
    pub volume_percent: u8,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NotificationEntry {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub read: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardEntry {
    pub id: String,
    pub text: String,
    pub source_app: String,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct PerfTelemetry {
    pub current_fps: f32,
    pub frame_time_ms: f32,
    pub process_memory_mb: f32,
    pub sleeping: bool,
}

#[derive(Clone, Debug)]
pub struct SpringChannel {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl SpringChannel {
    pub fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
        }
    }

    pub fn step(&mut self, dt_sec: f32, stiffness: f32, damping: f32) -> bool {
        let dt = dt_sec.clamp(0.001, 0.05);
        let disp = self.value - self.target;
        let accel = -stiffness * disp - damping * self.velocity;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;

        if (self.value - self.target).abs() < 0.15 && self.velocity.abs() < 0.35 {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_moving(&self) -> bool {
        (self.value - self.target).abs() >= 0.15 || self.velocity.abs() >= 0.35
    }
}

#[derive(Clone, Debug)]
pub struct NotchGeometry {
    pub width: f32,
    pub height: f32,
    pub ear_radius: f32,
    pub bottom_radius: f32,
}

#[derive(Clone, Debug)]
pub struct NotchAnimator {
    pub width: SpringChannel,
    pub height: SpringChannel,
    pub ear_radius: SpringChannel,
    pub bottom_radius: SpringChannel,
    pub content_opacity: SpringChannel,
}

impl NotchAnimator {
    pub fn new(p: &PersonalizationConfig) -> Self {
        Self {
            width: SpringChannel::new(p.dormant_width),
            height: SpringChannel::new(p.dormant_height),
            ear_radius: SpringChannel::new(8.0),
            bottom_radius: SpringChannel::new(p.dormant_height),
            content_opacity: SpringChannel::new(0.0),
        }
    }

    pub fn set_target(&mut self, state: NotchState, p: &PersonalizationConfig) {
        match state {
            NotchState::Dormant => {
                self.width.target = p.dormant_width;
                self.height.target = p.dormant_height;
                self.ear_radius.target = (p.ear_radius * 0.5).clamp(5.0, 12.0);
                self.bottom_radius.target = p.dormant_height;
                self.content_opacity.target = 0.0;
            }
            NotchState::HoverPeek => {
                self.width.target = p.hover_width;
                self.height.target = p.hover_height;
                self.ear_radius.target = (p.ear_radius * 0.85).clamp(8.0, 18.0);
                self.bottom_radius.target = (p.hover_height * 0.48).clamp(14.0, 22.0);
                self.content_opacity.target = 1.0;
            }
            NotchState::ExpandedPanel => {
                self.width.target = p.expanded_width;
                self.height.target = p.expanded_height;
                self.ear_radius.target = p.ear_radius;
                self.bottom_radius.target = p.bottom_radius;
                self.content_opacity.target = 1.0;
            }
        }
    }

    pub fn step(&mut self, dt_sec: f32) -> bool {
        let a = self.width.step(dt_sec, 380.0, 30.0);
        let b = self.height.step(dt_sec, 380.0, 30.0);
        let c = self.ear_radius.step(dt_sec, 380.0, 30.0);
        let d = self.bottom_radius.step(dt_sec, 380.0, 30.0);
        let e = self.content_opacity.step(dt_sec, 420.0, 34.0);
        a || b || c || d || e
    }

    pub fn is_animating(&self) -> bool {
        self.width.is_moving()
            || self.height.is_moving()
            || self.ear_radius.is_moving()
            || self.bottom_radius.is_moving()
            || self.content_opacity.is_moving()
    }

    pub fn current(&self) -> NotchGeometry {
        NotchGeometry {
            width: self.width.value.max(40.0),
            height: self.height.value.max(4.0),
            ear_radius: self.ear_radius.value.max(4.0),
            bottom_radius: self.bottom_radius.value.max(4.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RuntimeSnapshot {
    pub config: AppConfig,
    pub state: NotchState,
    pub active_tab: NotchTab,
    pub hover_view: HoverCycleView,
    pub toggles: QuickToggles,
    pub fullscreen_active: bool,
    pub on_battery: bool,
    pub monitor_refresh_hz: u32,
    pub media: MediaSnapshot,
    pub system: SystemSnapshot,
    pub notifications: Vec<NotificationEntry>,
    pub clipboard: Vec<ClipboardEntry>,
    pub perf: PerfTelemetry,
}

impl RuntimeSnapshot {
    pub fn with_config(config: AppConfig) -> Self {
        Self {
            config,
            state: NotchState::Dormant,
            active_tab: NotchTab::Home,
            hover_view: HoverCycleView::Media,
            toggles: QuickToggles {
                hover_expand: true,
                click_through: true,
                muted: false,
                focus_mode: false,
                pinned: false,
            },
            fullscreen_active: false,
            on_battery: false,
            monitor_refresh_hz: 120,
            media: MediaSnapshot {
                is_playing: false,
                title: "等待播放媒体".to_string(),
                artist: "Windows SMTC".to_string(),
                album: "XzIsland".to_string(),
                source_app: "System".to_string(),
                duration_sec: 0.0,
                position_sec: 0.0,
                thumbnail_bytes: Vec::new(),
            },
            system: SystemSnapshot {
                cpu_percent: 0.0,
                memory_used_gb: 0.0,
                memory_total_gb: 16.0,
                download_mbps: 0.0,
                upload_mbps: 0.0,
                volume_percent: 50,
                muted: false,
            },
            notifications: Vec::new(),
            clipboard: Vec::new(),
            perf: PerfTelemetry::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_animator_converges_from_dormant_to_expanded() {
        let p = PersonalizationConfig::default();
        let mut anim = NotchAnimator::new(&p);
        anim.set_target(NotchState::ExpandedPanel, &p);
        assert!(anim.is_animating());

        for _ in 0..180 {
            anim.step(1.0 / 120.0);
        }
        assert!(!anim.is_animating());
        assert!((anim.current().width - p.expanded_width).abs() < 0.2);
        assert!((anim.current().height - p.expanded_height).abs() < 0.2);
    }
}
