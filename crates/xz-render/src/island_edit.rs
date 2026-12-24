use crate::geometry::Rect;
use xz_core::{
    clamp_module_weight, HomeModuleItem, HomeModuleKind, ModuleSizeTier, PeekModuleItem,
    PeekModuleKind, PeekZone, ToolboxConfig,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditLayer {
    Peek,
    Home,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditTarget {
    Peek(usize),
    Home(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedTier {
    Narrow,
    Standard,
    Wide,
}

#[derive(Clone, Copy, Debug)]
pub struct AdaptiveSlot<T> {
    pub config_index: usize,
    pub kind: T,
    pub rect: Rect,
    pub tier: ResolvedTier,
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub struct DividerDrag {
    pub layer: EditLayer,
    pub left_slot: usize,
    pub start_x: f32,
    pub initial_weights: Vec<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct ResizeDrag {
    pub target: EditTarget,
    pub start_x: f32,
    pub initial_width: f32,
}

#[derive(Clone, Debug, Default)]
pub struct EditState {
    pub active: bool,
    pub layer: Option<EditLayer>,
    pub entered_at: Option<std::time::Instant>,
    pub jiggle_phase: f32,
    pub selected: Option<EditTarget>,
    pub add_drawer_open: bool,
    pub add_scroll: f32,
    pub add_max_scroll: f32,
    pub settings_open: bool,
    pub divider_drag: Option<DividerDrag>,
    pub resize_drag: Option<ResizeDrag>,
}

fn peek_sizes(kind: PeekModuleKind) -> (f32, f32, f32) {
    use PeekModuleKind::*;
    match kind {
        Clock => (34., 62., 115.),
        MiniMedia => (48., 96., 138.),
        Cpu | Gpu | Memory => (42., 68., 94.),
        Network => (54., 76., 94.),
        DiskIo => (50., 86., 108.),
        Waveform => (24., 33., 48.),
        Microphone => (18., 22., 34.),
        Battery => (24., 38., 56.),
        PluginRings => (30., 45., 68.),
        Pomodoro => (42., 64., 92.),
        BluetoothBattery => (40., 68., 100.),
        Privacy => (20., 26., 40.),
    }
}

fn peek_promotes(kind: PeekModuleKind) -> bool {
    use PeekModuleKind::*;
    matches!(kind, Clock | MiniMedia | Cpu | Gpu | Memory | Network)
}

#[allow(clippy::too_many_arguments)]
pub fn solve_peek_slots(
    items: &[PeekModuleItem],
    available_width: f32,
    y: f32,
    height: f32,
    gap: f32,
    toolbox: &ToolboxConfig,
    battery_present: bool,
    has_bluetooth: bool,
    has_privacy: bool,
    in_edit_mode: bool,
) -> Vec<AdaptiveSlot<PeekModuleKind>> {
    use PeekModuleKind::*;
    let mut slots: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            item.enabled
                && (in_edit_mode
                    || match item.kind {
                        Battery => battery_present,
                        Pomodoro => toolbox.enable_pomodoro,
                        BluetoothBattery => toolbox.enable_bluetooth_battery && has_bluetooth,
                        Privacy => toolbox.enable_privacy_dots && has_privacy,
                        _ => true,
                    })
        })
        .map(|(index, item)| {
            let (narrow, standard, wide) = peek_sizes(item.kind);
            let weight = clamp_module_weight(item.width_weight);
            let width = match item.size_tier {
                ModuleSizeTier::Compact => narrow * weight,
                ModuleSizeTier::Auto | ModuleSizeTier::Standard => standard * weight,
                ModuleSizeTier::Wide => wide * weight.max(1.),
            };
            (index, item, weight, width)
        })
        .collect();
    slots.sort_by_key(|(_, item, _, _)| item.zone);
    let (space, gap) = slot_space(available_width, gap, slots.len());
    let natural: f32 = slots.iter().map(|slot| slot.3).sum();
    let spare = space - natural;
    if spare > 0. {
        // Gently promote `Auto` promotable modules up to their natural `wide` ceiling,
        // NEVER forcibly stretching remaining modules across the whole bar when few modules remain.
        let candidates = slots
            .iter_mut()
            .filter(|(_, item, _, _)| {
                item.size_tier == ModuleSizeTier::Auto && peek_promotes(item.kind)
            })
            .collect::<Vec<_>>();
        let deficits: f32 = candidates
            .iter()
            .map(|(_, item, _, width)| (peek_sizes(item.kind).2 - width).max(0.))
            .sum();
        if deficits > 0. {
            let progress = (spare / deficits.max(105.)).min(1.);
            for (_, item, _, width) in candidates {
                let deficit = (peek_sizes(item.kind).2 - *width).max(0.);
                *width += deficit * progress;
            }
        }
    }
    let scale = if spare < 0. && natural > 0. {
        space / natural
    } else {
        1.
    };

    let mut left_group = Vec::new();
    let mut center_group = Vec::new();
    let mut right_group = Vec::new();
    for (config_index, item, weight, want) in slots {
        let w = (want * scale).max(0.);
        match item.zone {
            PeekZone::Left => left_group.push((config_index, item, weight, w)),
            PeekZone::Center => center_group.push((config_index, item, weight, w)),
            PeekZone::Right => right_group.push((config_index, item, weight, w)),
        }
    }

    let group_span = |g: &[(usize, &PeekModuleItem, f32, f32)]| -> f32 {
        if g.is_empty() {
            0.
        } else {
            g.iter().map(|s| s.3).sum::<f32>() + gap * (g.len().saturating_sub(1)) as f32
        }
    };

    let avail = available_width.max(0.);
    let mut left_span = group_span(&left_group);
    let mut center_span = group_span(&center_group);
    let mut right_span = group_span(&right_group);

    let non_empty_groups = usize::from(!left_group.is_empty())
        + usize::from(!center_group.is_empty())
        + usize::from(!right_group.is_empty());
    let inter_gaps = gap * non_empty_groups.saturating_sub(1) as f32;
    let total_groups = left_span + center_span + right_span + inter_gaps;
    if total_groups > avail && (left_span + center_span + right_span) > 0. {
        let usable = (avail - inter_gaps).max(0.);
        let shrink = usable / (left_span + center_span + right_span);
        for g in [&mut left_group, &mut center_group, &mut right_group] {
            for slot in g.iter_mut() {
                slot.3 *= shrink;
            }
        }
        left_span = group_span(&left_group);
        center_span = group_span(&center_group);
        right_span = group_span(&right_group);
    }

    let left_start = 0.0_f32;
    let min_center = if left_group.is_empty() {
        0.0
    } else {
        (left_start + left_span + gap).min(avail)
    };
    let min_right = if !center_group.is_empty() {
        (min_center + center_span + gap).min(avail)
    } else {
        min_center
    };
    let right_start = (avail - right_span).max(min_right);
    let max_center_right = if right_group.is_empty() {
        avail
    } else {
        (right_start - gap).max(min_center)
    };
    let ideal_center_start = ((avail - center_span) * 0.5).max(0.0);
    let center_start = if center_span <= (max_center_right - min_center) {
        ideal_center_start.clamp(min_center, (max_center_right - center_span).max(min_center))
    } else {
        min_center
    };

    let mut out = Vec::with_capacity(left_group.len() + center_group.len() + right_group.len());
    let mut push_group =
        |group: Vec<(usize, &PeekModuleItem, f32, f32)>, mut x: f32, limit_r: f32| {
            let bound = limit_r.min(avail);
            for (config_index, item, weight, width) in group {
                let right = (x + width).min(bound);
                let actual_w = (right - x).max(0.);
                let (narrow, standard, wide) = peek_sizes(item.kind);
                let auto = if actual_w + 0.001 >= wide {
                    ResolvedTier::Wide
                } else if actual_w < narrow.midpoint(standard) {
                    ResolvedTier::Narrow
                } else {
                    ResolvedTier::Standard
                };
                let tier = resolve_tier(item.size_tier, auto, actual_w, narrow, wide);
                let mut rect = Rect::xywh(x, y, actual_w, height.max(0.));
                rect.right = right;
                x = rect.right + gap;
                out.push(AdaptiveSlot {
                    config_index,
                    kind: item.kind,
                    rect,
                    tier,
                    weight,
                });
            }
        };
    let left_limit = if !center_group.is_empty() {
        (center_start - gap).max(left_start)
    } else if !right_group.is_empty() {
        (right_start - gap).max(left_start)
    } else {
        avail
    };
    push_group(left_group, left_start, left_limit);
    push_group(center_group, center_start, max_center_right);
    push_group(right_group, right_start, avail);
    out
}

/// Infers target `PeekZone` from drop position AND drag displacement trend so users can
/// effortlessly snap remaining 1-2 modules to Left, Center, or Right without forced stretching.
pub fn resolve_drag_peek_zone(
    drop_x: f32,
    origin_x: f32,
    bar_left: f32,
    bar_width: f32,
) -> PeekZone {
    let w = bar_width.max(1.0);
    let rel = ((drop_x - bar_left) / w).clamp(0.0, 1.0);
    let dx = drop_x - origin_x;
    // 仅在明显跨区拖动（>48dp）时施加轻微方向偏置，防止微晃把左侧 MiniMedia 误吸离左区
    let trend_bias = if dx > 48.0 {
        0.06
    } else if dx < -48.0 {
        -0.06
    } else {
        0.0
    };
    let biased = (rel + trend_bias).clamp(0.0, 1.0);
    if biased < 0.34 {
        PeekZone::Left
    } else if biased > 0.66 {
        PeekZone::Right
    } else {
        PeekZone::Center
    }
}

/// `insert_in_zone` indexes configured items in the zone after removing the moved item.
pub fn move_peek_item_to_zone(
    items: &mut Vec<PeekModuleItem>,
    config_index: usize,
    target_zone: PeekZone,
    insert_in_zone: usize,
) {
    if config_index >= items.len() {
        return;
    }
    let mut item = items.remove(config_index);
    item.zone = target_zone;
    let mut insert_at = items.len();
    for (zone_index, (index, _)) in items
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.zone == target_zone)
        .enumerate()
    {
        if zone_index == insert_in_zone {
            insert_at = index;
            break;
        }
        insert_at = index + 1;
    }
    items.insert(insert_at, item);
}

pub fn solve_home_slots(
    items: &[HomeModuleItem],
    body: Rect,
    gap: f32,
    _in_edit_mode: bool,
) -> Vec<AdaptiveSlot<HomeModuleKind>> {
    let active: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.enabled)
        .map(|(index, item)| {
            let weight = clamp_module_weight(item.width_weight);
            let base = match item.kind {
                HomeModuleKind::Media => 1.16,
                HomeModuleKind::ClockTelemetry => 0.84,
                _ => 1.,
            };
            (index, item, weight, weight * base)
        })
        .collect();
    let count = active.len();
    let (space, gap) = slot_space(body.right - body.left, gap, count);
    let shares: f32 = active.iter().map(|slot| slot.3).sum();
    let mut x = body.left;
    active
        .into_iter()
        .map(|(config_index, item, weight, base)| {
            let share = base / shares;
            let width = space * share;
            let auto = match count {
                1 => ResolvedTier::Wide,
                2 if width >= 235. || share >= 0.48 => ResolvedTier::Wide,
                3.. if width < 130. => ResolvedTier::Narrow,
                _ => ResolvedTier::Standard,
            };
            let tier = resolve_tier(item.size_tier, auto, width, 130., 235.);
            let rect = Rect::xywh(x, body.top, width, (body.bottom - body.top).max(0.));
            x = rect.right + gap;
            AdaptiveSlot {
                config_index,
                kind: item.kind,
                rect,
                tier,
                weight,
            }
        })
        .collect()
}

fn slot_space(available_width: f32, gap: f32, count: usize) -> (f32, f32) {
    let width = available_width.max(0.);
    let gap = gap.max(0.).min(width / count.max(1) as f32);
    (width - gap * count.saturating_sub(1) as f32, gap)
}

fn resolve_tier(
    preference: ModuleSizeTier,
    auto: ResolvedTier,
    width: f32,
    narrow: f32,
    wide: f32,
) -> ResolvedTier {
    match preference {
        ModuleSizeTier::Auto => auto,
        ModuleSizeTier::Compact => ResolvedTier::Narrow,
        ModuleSizeTier::Wide if width + 0.001 >= wide => ResolvedTier::Wide,
        _ if width < narrow => ResolvedTier::Narrow,
        _ => ResolvedTier::Standard,
    }
}

pub fn adjust_divider_weights(weights: &mut [f32], left_idx: usize, delta_px: f32, total_px: f32) {
    if left_idx >= weights.len().saturating_sub(1)
        || !delta_px.is_finite()
        || !total_px.is_finite()
        || total_px <= 0.
    {
        return;
    }
    let total_weight: f32 = weights.iter().copied().map(clamp_module_weight).sum();
    let left = clamp_module_weight(weights[left_idx]);
    let right = clamp_module_weight(weights[left_idx + 1]);
    let delta = (delta_px / total_px * total_weight)
        .clamp((0.6 - left).max(right - 2.8), (2.8 - left).min(right - 0.6));
    weights[left_idx] = (left + delta).clamp(0.6, 2.8);
    weights[left_idx + 1] = (right - delta).clamp(0.6, 2.8);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peek(kind: PeekModuleKind, size_tier: ModuleSizeTier, width_weight: f32) -> PeekModuleItem {
        PeekModuleItem {
            kind,
            enabled: true,
            size_tier,
            width_weight,
            zone: kind.default_zone(),
        }
    }

    #[test]
    fn peek_promotes_auto_modules_with_spare_space_and_preserves_explicit_tiers() {
        use ModuleSizeTier::*;
        use PeekModuleKind::*;
        let items = [
            peek(Clock, Auto, 1.),
            peek(MiniMedia, Auto, 1.),
            peek(Cpu, Auto, 1.),
            peek(Gpu, Compact, 1.),
        ];
        let toolbox = ToolboxConfig::default();
        let tight = solve_peek_slots(
            &items, 300., 4., 34., 6., &toolbox, false, false, false, false,
        );
        assert_eq!(tight[0].tier, ResolvedTier::Standard);
        let wide = solve_peek_slots(
            &items, 520., 4., 34., 6., &toolbox, false, false, false, false,
        );
        for (slot, threshold) in wide.iter().zip([115., 138., 94.]) {
            assert_eq!(slot.tier, ResolvedTier::Wide);
            assert!(slot.rect.right - slot.rect.left >= threshold);
        }
        assert_eq!(wide[3].tier, ResolvedTier::Narrow);
        assert!(wide[3].rect.right <= 520.01);
    }

    #[test]
    fn home_resolves_tiers_and_recovers_when_modules_are_removed_and_readded() {
        use HomeModuleKind::*;
        use ModuleSizeTier::*;
        let mut items = [Media, ClockTelemetry, Notes].map(|kind| HomeModuleItem {
            kind,
            enabled: true,
            size_tier: Auto,
            width_weight: 1.,
        });
        items[2].enabled = false;
        let body = Rect::xywh(10., 20., 500., 100.);
        let dual = solve_home_slots(&items, body, 8., false);
        assert_eq!(dual[0].tier, ResolvedTier::Wide);
        assert_eq!(dual[1].tier, ResolvedTier::Standard);
        items[0].enabled = false;
        let single = solve_home_slots(&items, body, 8., false);
        assert_eq!(single[0].config_index, 1);
        assert_eq!(single[0].tier, ResolvedTier::Wide);
        assert_eq!(single[0].rect.right, body.right);
        items[0].enabled = true;
        items[2].enabled = true;
        items[2].size_tier = Compact;
        let triple = solve_home_slots(&items, body, 8., true);
        assert_eq!(triple[0].tier, ResolvedTier::Standard);
        assert_eq!(triple[2].tier, ResolvedTier::Narrow);
    }

    #[test]
    fn divider_conserves_weight_with_both_clamps_and_handles_invalid_drags() {
        let mut weights = [1.0, 1.0, 2.8];
        adjust_divider_weights(&mut weights, 0, 10., 480.);
        assert!((weights[0] - 1.1).abs() < 1e-6);
        assert!((weights.iter().sum::<f32>() - 4.8).abs() < 1e-6);
        adjust_divider_weights(&mut weights, 1, 999., 480.);
        assert_eq!(weights[1], 2.8);
        adjust_divider_weights(&mut weights, 0, -999., 480.);
        assert!((weights[0] - 1.1).abs() < 1e-6);
        assert!((weights.iter().sum::<f32>() - 4.8).abs() < 1e-6);
        let mut pair = [1., 1.];
        adjust_divider_weights(&mut pair, 0, -999., 100.);
        assert_eq!(pair[0], 0.6);
        let previous = pair;
        adjust_divider_weights(&mut pair, usize::MAX, 5., 100.);
        adjust_divider_weights(&mut pair, 0, f32::NAN, 100.);
        assert_eq!(pair, previous);
    }

    #[test]
    fn peek_edit_mode_keeps_unavailable_modules_editable_and_ignores_disabled_entries() {
        use ModuleSizeTier::Auto;
        use PeekModuleKind::*;
        let mut items = [
            peek(Battery, Auto, 1.),
            peek(Privacy, Auto, 1.),
            peek(Clock, Auto, 1.),
        ];
        items[1].zone = PeekZone::Right;
        items[2].enabled = false;
        let toolbox = ToolboxConfig::default();
        assert!(
            solve_peek_slots(&items, 200., 0., 30., 6., &toolbox, false, false, false, false)
                .is_empty()
        );
        let edit = solve_peek_slots(
            &items, 200., 0., 30., 6., &toolbox, false, false, false, true,
        );
        assert_eq!(
            edit.iter()
                .map(|slot| slot.config_index)
                .collect::<Vec<_>>(),
            [0, 1]
        );
    }

    #[test]
    fn peek_zones_are_anchored_and_network_can_move_to_the_far_right() {
        use ModuleSizeTier::Standard;
        use PeekModuleKind::*;
        let mut items = vec![
            peek(Cpu, Standard, 1.),
            peek(Waveform, Standard, 1.),
            peek(Clock, Standard, 1.),
            peek(Network, Standard, 1.),
            peek(Memory, Standard, 1.),
        ];
        items[3].zone = PeekZone::Left;
        move_peek_item_to_zone(&mut items, 3, PeekZone::Right, usize::MAX);
        let toolbox = ToolboxConfig::default();
        for width in [100., 740.] {
            let slots = solve_peek_slots(
                &items, width, 0., 30., 5., &toolbox, false, false, false, false,
            );
            assert_eq!(slots[0].kind, Clock);
            assert_eq!(slots[0].rect.left, 0.);
            assert_eq!(slots[1].kind, Waveform);
            assert_eq!(slots[4].kind, Network);
            assert!((slots[4].rect.right - width).abs() < 0.01);
        }
        // Single center module keeps its natural width and centers itself instead of stretching to 550dp.
        let only_center = solve_peek_slots(
            &items[1..2],
            550.,
            0.,
            30.,
            5.,
            &toolbox,
            false,
            false,
            false,
            false,
        );
        let cw = only_center[0].rect.right - only_center[0].rect.left;
        assert!(cw < 120.0, "center module should not over-stretch: {cw}");
        let mid = only_center[0].rect.left.midpoint(only_center[0].rect.right);
        assert!((mid - 275.0).abs() < 0.5);

        move_peek_item_to_zone(&mut items, 1, PeekZone::Right, 1);
        let right: Vec<_> = items
            .iter()
            .filter(|item| item.zone == PeekZone::Right)
            .map(|item| item.kind)
            .collect();
        assert_eq!(right, [Cpu, Waveform, Memory, Network]);
        let right_only: Vec<_> = items
            .into_iter()
            .filter(|item| item.zone == PeekZone::Right)
            .collect();
        let slots = solve_peek_slots(
            &right_only,
            350.,
            0.,
            30.,
            5.,
            &toolbox,
            false,
            false,
            false,
            false,
        );
        // Right-anchored modules stay right-aligned instead of snapping to x=0.
        assert!(slots[0].rect.left > 0.0);
        assert!((slots.last().unwrap().rect.right - 350.).abs() < 0.01);

        // Directional drag trend inference: dragging right across center snaps to Right/Center.
        assert_eq!(resolve_drag_peek_zone(120., 300., 0., 500.), PeekZone::Left);
        assert_eq!(
            resolve_drag_peek_zone(250., 250., 0., 500.),
            PeekZone::Center
        );
        assert_eq!(
            resolve_drag_peek_zone(310., 120., 0., 500.),
            PeekZone::Right
        );
    }

    #[test]
    fn solve_peek_slots_never_overlaps_in_narrow_or_edit_mode() {
        let cfg = xz_core::PeekBarConfig::default();
        let toolbox = ToolboxConfig::default();
        for (width, edit) in [(220.0, true), (280.0, true), (320.0, false), (420.0, false)] {
            let mut slots = solve_peek_slots(
                &cfg.items, width, 4., 34., 6., &toolbox, true, true, true, edit,
            );
            slots.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
            for pair in slots.windows(2) {
                assert!(
                    pair[0].rect.right <= pair[1].rect.left + 0.01,
                    "overlap at width={width} edit={edit}: {:?} vs {:?}",
                    pair[0].rect,
                    pair[1].rect
                );
            }
            if let Some(last) = slots.last() {
                assert!(
                    last.rect.right <= width + 0.01,
                    "overflow at width={width}: {}",
                    last.rect.right
                );
            }
        }
    }
}
