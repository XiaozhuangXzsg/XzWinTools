use std::time::Duration;

use crate::{
    config::{FpsMode, PerformanceConfig},
    state::NotchState,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameBudget {
    /// 0 FPS dormant sleep: block in MsgWaitForMultipleObjectsEx until mouse/bridge/config wakeup.
    SleepUntilEvent,
    /// Fixed interval target (derived from target FPS).
    Interval(Duration),
}

impl FrameBudget {
    pub fn target_fps(self) -> u32 {
        match self {
            Self::SleepUntilEvent => 0,
            Self::Interval(d) => {
                let secs = d.as_secs_f64();
                if secs > 0.0 {
                    (1.0 / secs).round() as u32
                } else {
                    240
                }
            }
        }
    }
}

pub struct FramePacer;

impl FramePacer {
    #[allow(clippy::too_many_arguments)]
    pub fn compute_budget_for_surface(
        perf: &PerformanceConfig,
        state: NotchState,
        is_animating: bool,
        has_live_activity: bool,
        monitor_hz: u32,
        fullscreen: bool,
        on_battery: bool,
        visible_bar: bool,
    ) -> FrameBudget {
        if fullscreen && perf.fullscreen_pause {
            return FrameBudget::SleepUntilEvent;
        }
        if state == NotchState::Dormant && !is_animating {
            if visible_bar {
                if !has_live_activity {
                    return FrameBudget::Interval(Duration::from_secs(1));
                }
                let fps = match perf.fps_mode {
                    FpsMode::Auto => 30,
                    FpsMode::Manual(fps) => fps.clamp(15, 30),
                };
                let fps = if on_battery && perf.battery_saver_throttle {
                    fps.min(24)
                } else {
                    fps
                };
                return FrameBudget::Interval(Duration::from_nanos(1_000_000_000 / u64::from(fps)));
            }
            if perf.dormant_zero_fps_sleep {
                return FrameBudget::SleepUntilEvent;
            }
            if perf.fps_mode == FpsMode::Auto {
                return FrameBudget::Interval(Duration::from_secs(1));
            }
        }
        Self::compute_budget(
            perf,
            state,
            is_animating,
            has_live_activity,
            monitor_hz,
            fullscreen,
            on_battery,
        )
    }

    pub fn compute_budget(
        perf: &PerformanceConfig,
        state: NotchState,
        is_animating: bool,
        has_live_activity: bool,
        monitor_hz: u32,
        fullscreen: bool,
        on_battery: bool,
    ) -> FrameBudget {
        let clamped_hz = monitor_hz.clamp(30, 240);

        if fullscreen && perf.fullscreen_pause {
            return FrameBudget::SleepUntilEvent;
        }

        if state == NotchState::Dormant && !is_animating && perf.dormant_zero_fps_sleep {
            return FrameBudget::SleepUntilEvent;
        }

        let target_fps = match perf.fps_mode {
            FpsMode::Manual(fps) => {
                if state == NotchState::Dormant && !is_animating && perf.dormant_zero_fps_sleep {
                    0
                } else {
                    fps.clamp(24, 240)
                }
            }
            FpsMode::Auto => {
                let base = if is_animating {
                    clamped_hz
                } else if state == NotchState::HoverPeek {
                    if has_live_activity {
                        30
                    } else {
                        15
                    }
                } else if state == NotchState::ExpandedPanel {
                    if has_live_activity {
                        30
                    } else {
                        20
                    }
                } else {
                    0
                };

                if base > 0 && on_battery && perf.battery_saver_throttle && !is_animating {
                    base.min(24)
                } else if base > 0 && on_battery && perf.battery_saver_throttle && is_animating {
                    base.min(90)
                } else {
                    base
                }
            }
        };

        if target_fps == 0 {
            FrameBudget::SleepUntilEvent
        } else {
            FrameBudget::Interval(Duration::from_nanos(1_000_000_000 / u64::from(target_fps)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_and_unexpired_hud_tick_only_on_visible_static_surfaces() {
        use crate::{AppConfig, HudKind, RuntimeSnapshot, TransientHud};

        let mut snapshot = RuntimeSnapshot::with_config(AppConfig::default());
        let budget = |s: &RuntimeSnapshot, now, visible| {
            FramePacer::compute_budget_for_surface(
                &s.config.performance,
                NotchState::Dormant,
                false,
                s.has_live_activity(now),
                60,
                false,
                false,
                visible,
            )
            .target_fps()
        };
        assert_eq!(budget(&snapshot, 0, false), 0);
        snapshot.media.is_playing = true;
        assert_eq!(budget(&snapshot, 0, true), 30);
        assert_eq!(budget(&snapshot, 0, false), 0);
        snapshot.media.is_playing = false;
        snapshot.hud = Some(TransientHud {
            kind: HudKind::Volume,
            value: 0.5,
            label: String::new(),
            detail: String::new(),
            expires_at_ms: 10,
            ..Default::default()
        });
        assert_eq!(budget(&snapshot, 9, true), 30);
        assert_eq!(budget(&snapshot, 10, true), 1);
    }

    #[test]
    fn dormant_surface_budgets_distinguish_hidden_idle_and_playing() {
        let mut perf = PerformanceConfig::default();
        let budget = |perf: &PerformanceConfig, live, battery, visible| {
            FramePacer::compute_budget_for_surface(
                perf,
                NotchState::Dormant,
                false,
                live,
                165,
                false,
                battery,
                visible,
            )
        };
        assert_eq!(
            budget(&perf, true, false, false),
            FrameBudget::SleepUntilEvent
        );
        assert_eq!(
            budget(&perf, false, false, true),
            FrameBudget::Interval(Duration::from_secs(1))
        );
        assert_eq!(budget(&perf, true, false, true).target_fps(), 30);
        assert_eq!(budget(&perf, true, true, true).target_fps(), 24);
        perf.fps_mode = FpsMode::Manual(15);
        assert_eq!(budget(&perf, true, false, true).target_fps(), 15);
        perf.dormant_zero_fps_sleep = false;
        perf.fps_mode = FpsMode::Auto;
        assert!(budget(&perf, false, false, false).target_fps() > 0);
    }

    #[test]
    fn auto_mode_sleeps_at_zero_fps_when_dormant_and_static() {
        let perf = PerformanceConfig::default();
        let b =
            FramePacer::compute_budget(&perf, NotchState::Dormant, false, true, 165, false, false);
        assert_eq!(b, FrameBudget::SleepUntilEvent);
        assert_eq!(b.target_fps(), 0);
    }

    #[test]
    fn auto_mode_runs_full_monitor_refresh_during_animation() {
        let perf = PerformanceConfig::default();
        let b = FramePacer::compute_budget(
            &perf,
            NotchState::ExpandedPanel,
            true,
            false,
            240,
            false,
            false,
        );
        assert_eq!(b.target_fps(), 240);
    }

    #[test]
    fn manual_mode_locks_to_user_fps() {
        let perf = PerformanceConfig {
            fps_mode: FpsMode::Manual(144),
            ..Default::default()
        };
        let b = FramePacer::compute_budget(
            &perf,
            NotchState::ExpandedPanel,
            false,
            false,
            240,
            false,
            false,
        );
        assert_eq!(b.target_fps(), 144);
    }

    #[test]
    fn battery_and_fullscreen_throttle_correctly() {
        let perf = PerformanceConfig::default();
        let b_bat = FramePacer::compute_budget(
            &perf,
            NotchState::ExpandedPanel,
            true,
            true,
            240,
            false,
            true,
        );
        assert_eq!(b_bat.target_fps(), 90);

        let b_fs = FramePacer::compute_budget(
            &perf,
            NotchState::ExpandedPanel,
            true,
            true,
            240,
            true,
            false,
        );
        assert_eq!(b_fs, FrameBudget::SleepUntilEvent);
    }
}
