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
    pub jiggle_phase: f32,
    pub selected: Option<EditTarget>,
    pub add_drawer_open: bool,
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
        let progress = (spare / deficits.max(105.)).min(1.);
        for (_, item, _, width) in candidates {
            let deficit = (peek_sizes(item.kind).2 - *width).max(0.);
            *width += deficit * progress;
        }
        let surplus = (spare - deficits * progress).max(0.);
        let weight_sum: f32 = slots.iter().map(|slot| slot.2).sum();
        for (_, _, weight, width) in &mut slots {
            *width += surplus * *weight / weight_sum;
        }
    }
    let scale = if spare < 0. { space / natural } else { 1. };
    let last = slots.len().saturating_sub(1);
    let mut x = 0.;
    slots
        .into_iter()
        .enumerate()
        .map(|(slot_index, (config_index, item, weight, want))| {
            let right = if slot_index == last {
                available_width.max(0.)
            } else {
                x + want * scale
            };
            let width = (right - x).max(0.);
            let (narrow, standard, wide) = peek_sizes(item.kind);
            let auto = if width + 0.001 >= wide {
                ResolvedTier::Wide
            } else if width < narrow.midpoint(standard) {
                ResolvedTier::Narrow
            } else {
                ResolvedTier::Standard
            };
            let tier = resolve_tier(item.size_tier, auto, width, narrow, wide);
            let mut rect = Rect::xywh(x, y, width, height.max(0.));
            rect.right = right;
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
            let center = slots[1].rect.left.midpoint(slots[1].rect.right);
            let gap_center = slots[0].rect.right.midpoint(slots[2].rect.left);
            assert!((center - gap_center).abs() < 0.001);
            assert_eq!(slots[4].kind, Network);
            assert_eq!(slots[4].rect.right, width);
        }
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
        assert_eq!(only_center[0].rect.left, 0.);
        assert_eq!(only_center[0].rect.right, 550.);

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
        assert_eq!(slots[0].rect.left, 0.);
        assert_eq!(slots.last().unwrap().rect.right, 350.);
    }
}
