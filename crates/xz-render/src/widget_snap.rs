//! Invisible viscous-elastic magnetic snapping for dragging desktop widgets
//! (built-in and third-party plugin floating widgets).
//!
//! No blue alignment guide lines are drawn. Instead, approaching a sibling widget
//! or monitor work-area alignment line smoothly locks onto the invisible guide with
//! tactile rubber-band viscosity; pulling past the release threshold immediately
//! breaks away cleanly without snapping back on drop.

use windows::Win32::Foundation::RECT;

/// Distance (in DIPs) at which a dragged widget magnetically engages sibling
/// alignment lines or work-area centerlines.
pub(crate) const SNAP_ENTER_DP: f32 = 10.0;
/// Slightly wider engage distance (in DIPs) for monitor work-area outer edges.
pub(crate) const SNAP_EDGE_ENTER_DP: f32 = 12.0;
/// Core magnetic hold radius (in DIPs): inside this deadzone the widget locks
/// cleanly onto the exact alignment line so the magnetic "catch" is unmistakable.
pub(crate) const SNAP_HOLD_DP: f32 = 6.0;
/// Breakaway distance (in DIPs) beyond which a locked invisible alignment line
/// releases immediately so the user can place the widget freely.
pub(crate) const SNAP_RELEASE_DP: f32 = 18.0;
/// Viscous rubber-band compression factor in the pull-out zone (`HOLD..RELEASE`)
/// before breakaway, creating a tactile elastic stretch without sluggishness.
pub(crate) const SNAP_VISCOUS_FACTOR: f32 = 0.42;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MagneticSnapOutcome {
    /// Target physical origin `(x, y)` including subtle viscous tug while locked.
    pub x: i32,
    pub y: i32,
    /// Exact invisible alignment coordinate on X/Y while locked, or `None` when free.
    pub anchor_x: Option<i32>,
    pub anchor_y: Option<i32>,
    /// True on the exact update where X/Y transitioned from Free -> Locked.
    pub just_snapped_x: bool,
    pub just_snapped_y: bool,
    /// True on the exact update where X/Y broke away from Locked -> Free.
    pub just_released_x: bool,
    pub just_released_y: bool,
}

impl MagneticSnapOutcome {
    pub(crate) fn is_snapped_x(&self) -> bool {
        self.anchor_x.is_some()
    }

    pub(crate) fn is_snapped_y(&self) -> bool {
        self.anchor_y.is_some()
    }
}

/// Stateful per-drag hysteresis & viscous resistance solver for invisible snapping.
#[derive(Clone, Debug, Default)]
pub(crate) struct MagneticSnapState {
    locked_x: Option<i32>,
    locked_y: Option<i32>,
}

#[derive(Clone, Copy)]
struct AxisCandidate {
    dist: i32,
    snapped_origin: i32,
    is_gap: bool,
}

fn consider(best: &mut Option<AxisCandidate>, cand: AxisCandidate, threshold: i32) {
    if cand.dist > threshold {
        return;
    }
    let replace = match best {
        None => true,
        Some(prev) => {
            cand.dist < prev.dist || (cand.dist == prev.dist && !cand.is_gap && prev.is_gap)
        }
    };
    if replace {
        *best = Some(cand);
    }
}

fn viscous_position(anchor: i32, raw: i32, hold_px: i32, min_pos: i32, max_pos: i32) -> i32 {
    let delta = raw - anchor;
    let abs_d = delta.abs();
    if abs_d <= hold_px {
        // Core magnetic hold: stay locked dead-on the invisible guide for crisp tactile snap.
        return anchor.clamp(min_pos, max_pos);
    }
    let excess = abs_d - hold_px;
    let tug = (excess as f32 * SNAP_VISCOUS_FACTOR).round() as i32 * delta.signum();
    (anchor + tug).clamp(min_pos, max_pos)
}

impl MagneticSnapState {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Updates both X and Y invisible magnetic snap states for the current raw dragged
    /// position `raw = (raw_x, raw_y)`. Holding `Alt` or disabling snapping bypasses all locks.
    pub(crate) fn update(
        &mut self,
        raw: (i32, i32),
        size: (i32, i32),
        work: RECT,
        siblings: &[RECT],
        dpi: u32,
        bypass: bool,
    ) -> MagneticSnapOutcome {
        let (raw_x, raw_y) = raw;
        let w = size.0.max(1);
        let h = size.1.max(1);
        let min_x = work.left;
        let max_x = (work.right - w).max(work.left);
        let min_y = work.top;
        let max_y = (work.bottom - h).max(work.top);
        let clamped_x = raw_x.clamp(min_x, max_x);
        let clamped_y = raw_y.clamp(min_y, max_y);

        if bypass {
            let just_released_x = self.locked_x.take().is_some();
            let just_released_y = self.locked_y.take().is_some();
            return MagneticSnapOutcome {
                x: clamped_x,
                y: clamped_y,
                anchor_x: None,
                anchor_y: None,
                just_snapped_x: false,
                just_snapped_y: false,
                just_released_x,
                just_released_y,
            };
        }

        let scale = (dpi.max(96) as f32) / 96.0;
        let enter_threshold = (SNAP_ENTER_DP * scale).round() as i32;
        let edge_enter_threshold = (SNAP_EDGE_ENTER_DP * scale).round() as i32;
        let hold_threshold = (SNAP_HOLD_DP * scale).round() as i32;
        let release_threshold = (SNAP_RELEASE_DP * scale).round() as i32;
        let gap = (12.0 * scale).round() as i32;

        // X-axis hysteresis check
        let mut just_released_x = false;
        if let Some(anchor) = self.locked_x {
            if (clamped_x - anchor).abs() > release_threshold {
                self.locked_x = None;
                just_released_x = true;
            }
        }
        // Y-axis hysteresis check
        let mut just_released_y = false;
        if let Some(anchor) = self.locked_y {
            if (clamped_y - anchor).abs() > release_threshold {
                self.locked_y = None;
                just_released_y = true;
            }
        }

        // Only search new snap candidates on axes that are currently unlocked AND did not
        // just break away on this exact frame (prevents re-locking on an adjacent line).
        let need_x = self.locked_x.is_none() && !just_released_x;
        let need_y = self.locked_y.is_none() && !just_released_y;

        let mut best_x: Option<AxisCandidate> = None;
        let mut best_y: Option<AxisCandidate> = None;

        if need_x || need_y {
            let work_cx = (work.left + work.right) / 2;
            let work_cy = (work.top + work.bottom) / 2;

            if need_x {
                consider(
                    &mut best_x,
                    AxisCandidate {
                        dist: (clamped_x - work.left).abs(),
                        snapped_origin: work.left,
                        is_gap: false,
                    },
                    edge_enter_threshold,
                );
                consider(
                    &mut best_x,
                    AxisCandidate {
                        dist: (clamped_x + w - work.right).abs(),
                        snapped_origin: max_x,
                        is_gap: false,
                    },
                    edge_enter_threshold,
                );
                consider(
                    &mut best_x,
                    AxisCandidate {
                        dist: (clamped_x + w / 2 - work_cx).abs(),
                        snapped_origin: (work_cx - w / 2).clamp(min_x, max_x),
                        is_gap: false,
                    },
                    enter_threshold,
                );
            }

            if need_y {
                consider(
                    &mut best_y,
                    AxisCandidate {
                        dist: (clamped_y - work.top).abs(),
                        snapped_origin: work.top,
                        is_gap: false,
                    },
                    edge_enter_threshold,
                );
                consider(
                    &mut best_y,
                    AxisCandidate {
                        dist: (clamped_y + h - work.bottom).abs(),
                        snapped_origin: max_y,
                        is_gap: false,
                    },
                    edge_enter_threshold,
                );
                consider(
                    &mut best_y,
                    AxisCandidate {
                        dist: (clamped_y + h / 2 - work_cy).abs(),
                        snapped_origin: (work_cy - h / 2).clamp(min_y, max_y),
                        is_gap: false,
                    },
                    enter_threshold,
                );
            }

            let margin = (220.0 * scale).round() as i32;
            for sib in siblings {
                if sib.right <= sib.left || sib.bottom <= sib.top {
                    continue;
                }
                let sib_cx = (sib.left + sib.right) / 2;
                let sib_cy = (sib.top + sib.bottom) / 2;

                if need_x {
                    let y_nearby =
                        (clamped_y + h) >= sib.top - margin && clamped_y <= sib.bottom + margin;
                    for target_x in [
                        sib.left,
                        sib.right - w,
                        sib_cx - w / 2,
                        sib.right,
                        sib.left - w,
                    ] {
                        let clamped_target = target_x.clamp(min_x, max_x);
                        consider(
                            &mut best_x,
                            AxisCandidate {
                                dist: (clamped_x - clamped_target).abs(),
                                snapped_origin: clamped_target,
                                is_gap: false,
                            },
                            enter_threshold,
                        );
                    }
                    if y_nearby {
                        for target_x in [sib.right + gap, sib.left - w - gap] {
                            if target_x >= min_x && target_x <= max_x {
                                consider(
                                    &mut best_x,
                                    AxisCandidate {
                                        dist: (clamped_x - target_x).abs(),
                                        snapped_origin: target_x,
                                        is_gap: true,
                                    },
                                    enter_threshold,
                                );
                            }
                        }
                    }
                }

                if need_y {
                    let x_nearby =
                        (clamped_x + w) >= sib.left - margin && clamped_x <= sib.right + margin;
                    for target_y in [
                        sib.top,
                        sib.bottom - h,
                        sib_cy - h / 2,
                        sib.bottom,
                        sib.top - h,
                    ] {
                        let clamped_target = target_y.clamp(min_y, max_y);
                        consider(
                            &mut best_y,
                            AxisCandidate {
                                dist: (clamped_y - clamped_target).abs(),
                                snapped_origin: clamped_target,
                                is_gap: false,
                            },
                            enter_threshold,
                        );
                    }
                    if x_nearby {
                        for target_y in [sib.bottom + gap, sib.top - h - gap] {
                            if target_y >= min_y && target_y <= max_y {
                                consider(
                                    &mut best_y,
                                    AxisCandidate {
                                        dist: (clamped_y - target_y).abs(),
                                        snapped_origin: target_y,
                                        is_gap: true,
                                    },
                                    enter_threshold,
                                );
                            }
                        }
                    }
                }
            }
        }

        let mut just_snapped_x = false;
        if let Some(cand) = best_x {
            self.locked_x = Some(cand.snapped_origin);
            just_snapped_x = true;
        }
        let mut just_snapped_y = false;
        if let Some(cand) = best_y {
            self.locked_y = Some(cand.snapped_origin);
            just_snapped_y = true;
        }

        let x = self.locked_x.map_or(clamped_x, |a| {
            viscous_position(a, clamped_x, hold_threshold, min_x, max_x)
        });
        let y = self.locked_y.map_or(clamped_y, |a| {
            viscous_position(a, clamped_y, hold_threshold, min_y, max_y)
        });

        MagneticSnapOutcome {
            x,
            y,
            anchor_x: self.locked_x,
            anchor_y: self.locked_y,
            just_snapped_x,
            just_snapped_y,
            just_released_x,
            just_released_y,
        }
    }
}

#[cfg(windows)]
pub(crate) use native::collect_sibling_widget_rects;

fn is_snappable_widget_title(title: &str) -> bool {
    title.starts_with(crate::WIDGET_TITLE_PREFIX) && !title.contains("[builtin.mac_dock]")
}

#[cfg(windows)]
mod native {
    use super::is_snappable_widget_title;
    use windows::Win32::{
        Foundation::{BOOL, HWND, LPARAM, RECT},
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowRect, GetWindowTextW, IsIconic, IsWindowVisible,
        },
    };

    /// Collects physical rectangles of all other visible XzIsland desktop widgets once on drag start.
    pub(crate) fn collect_sibling_widget_rects(self_hwnd: HWND) -> Vec<RECT> {
        struct Ctx {
            self_hwnd: isize,
            rects: Vec<RECT>,
        }
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut Ctx);
            if hwnd.0 as isize == ctx.self_hwnd {
                return BOOL(1);
            }
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut title_buf = [0u16; 160];
            let len = GetWindowTextW(hwnd, &mut title_buf);
            if len <= 0 {
                return BOOL(1);
            }
            let title = String::from_utf16_lossy(&title_buf[..len as usize]);
            if is_snappable_widget_title(&title) {
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r).is_ok() && r.right > r.left && r.bottom > r.top {
                    ctx.rects.push(r);
                }
            }
            BOOL(1)
        }
        let mut ctx = Ctx {
            self_hwnd: self_hwnd.0 as isize,
            rects: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&raw mut ctx as isize));
        }
        ctx.rects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn viscous_magnetic_snap_locks_tugs_and_breaks_away_past_threshold() {
        let work = rect(0, 0, 1920, 1040);
        let sibling = rect(200, 100, 500, 300);
        let mut state = MagneticSnapState::new();

        // 1. Far from any alignment line (sibling left=200, right-w=260, cx-w/2=230) -> stays completely free (1:1).
        let free = state.update((310, 420), (240, 160), work, &[sibling], 96, false);
        assert_eq!((free.x, free.y), (310, 420));
        assert!(!free.is_snapped_x() && !free.is_snapped_y());

        // 2. Enter within 10dp of sibling left=200 & top=100 -> snaps dead-on inside 6dp core hold.
        let engaged = state.update((205, 104), (240, 160), work, &[sibling], 96, false);
        assert!(engaged.just_snapped_x && engaged.just_snapped_y);
        assert_eq!(engaged.anchor_x, Some(200));
        assert_eq!(engaged.anchor_y, Some(100));
        assert_eq!((engaged.x, engaged.y), (200, 100));

        // 3. Pull past 6dp hold into 6..18dp viscous stretch zone -> stays locked with tactile tug.
        let tugged = state.update((216, 114), (240, 160), work, &[sibling], 96, false);
        assert!(tugged.is_snapped_x() && tugged.is_snapped_y());
        assert!(!tugged.just_snapped_x && !tugged.just_released_x);
        assert_eq!(tugged.anchor_x, Some(200));
        // Excess = 16 - 6 = 10 -> 200 + round(10 * 0.42) = 204; Y excess = 14 - 6 = 8 -> 100 + round(3.36) = 103.
        assert_eq!(tugged.x, 204);
        assert_eq!(tugged.y, 103);

        // 4. Pull past 18dp to the left of sibling (200 - 180 = 20 > 18) -> X breaks away cleanly while Y stays locked!
        let broke = state.update((180, 105), (240, 160), work, &[sibling], 96, false);
        assert!(broke.just_released_x && !broke.is_snapped_x());
        assert_eq!(broke.x, 180);
        assert!(broke.is_snapped_y() && broke.anchor_y == Some(100));

        // 5. Continuing past threshold in open space never snaps back on X.
        let free_again = state.update((172, 105), (240, 160), work, &[sibling], 96, false);
        assert!(!free_again.is_snapped_x());
        assert_eq!(free_again.x, 172);
    }

    #[test]
    fn snaps_to_12dp_gap_and_work_area_centerline_and_alt_bypasses() {
        let work = rect(0, 0, 1920, 1040);
        let sibling = rect(200, 100, 500, 300);

        // 12dp horizontal gap to right of sibling (500 + 12 = 512)
        let mut s1 = MagneticSnapState::new();
        let gap = s1.update((518, 104), (240, 160), work, &[sibling], 96, false);
        assert_eq!(gap.anchor_x, Some(512));
        assert_eq!(gap.anchor_y, Some(100));

        // Alt immediately releases active locks and bypasses snapping
        let alt = s1.update((518, 104), (240, 160), work, &[sibling], 96, true);
        assert!(alt.just_released_x && alt.just_released_y);
        assert!(!alt.is_snapped_x() && !alt.is_snapped_y());
        assert_eq!((alt.x, alt.y), (518, 104));

        // Screen centerline (960 - 100 = 860) and top edge (0)
        let mut s2 = MagneticSnapState::new();
        let center = s2.update((866, 9), (200, 120), work, &[], 96, false);
        assert_eq!(center.anchor_x, Some(860));
        assert_eq!(center.anchor_y, Some(0));
    }

    #[test]
    fn sibling_snap_filter_excludes_mac_dock_window() {
        let media = format!(
            "{}媒体控制 [builtin.mini_media]",
            crate::WIDGET_TITLE_PREFIX
        );
        assert!(is_snappable_widget_title(&media));
        assert!(!is_snappable_widget_title(
            &crate::mac_dock::mac_dock_window_title()
        ));
        assert!(!is_snappable_widget_title("记事本"));
    }
}
