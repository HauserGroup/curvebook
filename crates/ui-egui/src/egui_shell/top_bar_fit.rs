// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Copyright (c) 2026 CurveBook contributors
// Adapted from upstream MIT OR Apache-2.0 pure-egui helpers; see ATTRIBUTION.md and NOTICE.

//! Deterministic top-bar right-group width fitting solver and rank-ordered toolbar overflow solver
//! (`docs/implementation/gui-layout-spec.md` §3.1, `docs/interface-design.md` I4.2).

use crate::menus::ActionRank;

/// Square icon button side length in the Tier 1 Application Bar (`28 pt`).
pub const BAR_ICON_PT: f32 = 28.0;

/// Narrowest width the workspace preset switcher shrinks to before secondary controls yield.
pub const MIN_SWITCHER_PT: f32 = 64.0;

/// How the `Cmd/Ctrl+K` command search control renders inside Tier 1 Application Bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchVisibility {
    /// Full search field pill (`Search commands, analyses & sheets (Cmd+K)`).
    Field,
    /// Magnifier icon button alone.
    Icon,
    /// Hidden from the bar (command palette remains reachable via `Cmd/Ctrl+K` and `Help`).
    Hidden,
}

/// Measured widths supplied to [`fit_right_group`], in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RightWidths {
    /// Available trailing bar width after the menu bar, less any fixed status pill width.
    pub room: f32,
    /// Whether a pinned left status badge took precedence over the right group.
    pub has_pinned_badge: bool,
    /// Full desired width of the Workspace Preset Switcher pill.
    pub switcher: f32,
    /// Desired width of the full command-search pill.
    pub field: f32,
    /// Side length of a square icon button (`BAR_ICON_PT`).
    pub icon: f32,
    /// Horizontal gap between adjacent controls (`item_spacing.x`).
    pub gap: f32,
    /// Optional trailing secondary pill width.
    pub trailing_extra: f32,
}

/// Visibility and width allocation computed by [`fit_right_group`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RightGroup {
    pub switcher: bool,
    pub switcher_w: f32,
    pub search: SearchVisibility,
    pub split_toggle: bool,
    pub trailing_extra: bool,
}

/// Deterministic Tier 1 right-group width solver (`gui-layout-spec.md` §3.1, §9.3).
///
/// As available width shrinks, controls degrade cleanly without jitter:
/// optional trailing pill -> split toggle -> search field collapses to
/// icon -> workspace preset switcher narrows to [`MIN_SWITCHER_PT`] -> search icon hides.
#[must_use]
pub fn fit_right_group(w: &RightWidths) -> RightGroup {
    let room = w.room;
    let has_switcher = w.switcher > 0.0;
    let min_sw = if has_switcher { MIN_SWITCHER_PT } else { 0.0 };
    let sw_pad = if has_switcher { 8.0 } else { 0.0 };
    let search_gap = if has_switcher { w.gap } else { 0.0 };
    let switcher = has_switcher && (!w.has_pinned_badge || room >= min_sw + sw_pad);
    let icon = (!has_switcher || switcher) && room >= min_sw + sw_pad + search_gap + w.icon;
    let field = icon && room >= w.switcher.max(0.0) + sw_pad + search_gap + w.field;
    let search = if field {
        SearchVisibility::Field
    } else if icon {
        SearchVisibility::Icon
    } else {
        SearchVisibility::Hidden
    };
    let search_w = match search {
        SearchVisibility::Field => search_gap + w.field,
        SearchVisibility::Icon => search_gap + w.icon,
        SearchVisibility::Hidden => 0.0,
    };
    let switcher_w = if has_switcher { w.switcher.min(room - 8.0 - search_w).max(MIN_SWITCHER_PT) } else { 0.0 };
    let split_end = switcher_w + sw_pad + search_w + w.gap + w.icon;
    let split_toggle = field && room >= split_end;
    let trailing_extra = split_toggle && room >= split_end + 10.0 + w.gap + w.trailing_extra;
    RightGroup { switcher, switcher_w, search, split_toggle, trailing_extra }
}

/// Measured control candidate supplied to [`fit_ranked_toolbar`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankedToolbarSlot {
    pub rank: ActionRank,
    pub desired_width_pt: f32,
}

/// Partition of toolbar item indices into visible controls and `"⋯"` overflow items.
#[derive(Clone, Debug, PartialEq)]
pub struct RankedToolbarFit {
    /// Surviving slot indices in original left-to-right order.
    pub visible_indices: Vec<usize>,
    /// Overflowed slot indices in original left-to-right order.
    pub overflow_indices: Vec<usize>,
    /// Total horizontal width consumed by visible controls plus `"⋯"` button (when non-empty).
    pub used_width_pt: f32,
}

/// Deterministic priority-based toolbar overflow solver (`docs/interface-design.md` I4.2).
///
/// Drops [`ActionRank::Overflow`] items into `"⋯"` first (from trailing to leading), then
/// [`ActionRank::Secondary`], keeping [`ActionRank::Primary`] visible until last while preserving
/// original left-to-right slot order and clamping widths at `min_target_w_pt`.
#[must_use]
pub fn fit_ranked_toolbar(
    room_pt: f32,
    gap_pt: f32,
    overflow_btn_w_pt: f32,
    min_target_w_pt: f32,
    max_visible: usize,
    items: &[RankedToolbarSlot],
) -> RankedToolbarFit {
    if items.is_empty() {
        return RankedToolbarFit { visible_indices: Vec::new(), overflow_indices: Vec::new(), used_width_pt: 0.0 };
    }
    let gap = if gap_pt.is_finite() && gap_pt >= 0.0 { gap_pt } else { 0.0 };
    let min_w = if min_target_w_pt.is_finite() && min_target_w_pt > 0.0 { min_target_w_pt } else { 24.0 };
    let ov_w = if overflow_btn_w_pt.is_finite() && overflow_btn_w_pt > 0.0 { overflow_btn_w_pt.max(min_w) } else { min_w };
    let cap = max_visible.max(1);
    let widths: Vec<f32> = items.iter().map(|it| if it.desired_width_pt.is_finite() { it.desired_width_pt.max(min_w) } else { min_w }).collect();

    let mut active: Vec<bool> = vec![true; items.len()];
    let compute_used = |mask: &[bool]| -> (usize, f32) {
        let vis_count = mask.iter().filter(|&&on| on).count();
        let has_ov = vis_count < mask.len();
        let sum_w: f32 = mask.iter().enumerate().filter(|&(_, &on)| on).map(|(i, _)| widths[i]).sum();
        let gaps = if vis_count > 1 { gap * (vis_count - 1) as f32 } else { 0.0 };
        let ov_cost = if has_ov { (if vis_count > 0 { gap } else { 0.0 }) + ov_w } else { 0.0 };
        (vis_count, sum_w + gaps + ov_cost)
    };

    loop {
        let (vis_count, used) = compute_used(&active);
        if vis_count <= 1 || (vis_count <= cap && used <= room_pt) {
            break;
        }
        let drop_idx = active
            .iter()
            .enumerate()
            .filter(|&(_, &on)| on)
            .min_by_key(|&(idx, _)| (items[idx].rank.retention_priority(), std::cmp::Reverse(idx)))
            .map(|(idx, _)| idx);
        let Some(idx) = drop_idx else {
            break;
        };
        active[idx] = false;
    }

    let (_, used_width_pt) = compute_used(&active);
    let mut visible_indices = Vec::new();
    let mut overflow_indices = Vec::new();
    for (i, &on) in active.iter().enumerate() {
        if on {
            visible_indices.push(i);
        } else {
            overflow_indices.push(i);
        }
    }
    RankedToolbarFit { visible_indices, overflow_indices, used_width_pt }
}

/// Measured action candidate supplied to [`fit_unified_toolbar`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActionStripSlot {
    pub rank: ActionRank,
    /// Width with `20 pt` icon above a wrapping 2-line **Small** label (`V5.7`).
    pub labelled_width_pt: f32,
    /// Width when action labels are dropped (icon-only fallback, `>= min_target_w_pt`).
    pub icon_only_width_pt: f32,
    /// Semantic group identifier; adjacent visible slots in distinct groups are separated by a divider (`V4.3`).
    pub group: u8,
}

/// Inputs for [`fit_unified_toolbar`], coordinating toolbar actions against the right-hand Search/Split cluster.
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedToolbarFitInput<'a> {
    /// Horizontal width available in the unified bar after the leading `[Logo/Home] |` anchor.
    pub total_room_pt: f32,
    /// Horizontal gap between adjacent buttons (`space_xs`).
    pub gap_pt: f32,
    /// Width of the `"⋯"` overflow button when any action spills.
    pub overflow_btn_w_pt: f32,
    /// Minimum interactive button width (`min_toolbar_target_pt = 28 pt`).
    pub min_target_w_pt: f32,
    /// Maximum visible action buttons before overflowing.
    pub max_visible: usize,
    /// Width of the right cluster when Search renders as the full `176 pt` capsule + `Split`.
    pub right_field_group_w_pt: f32,
    /// Width of the right cluster when Search collapses to the icon + `Split`.
    pub right_icon_group_w_pt: f32,
    /// Fallback right-cluster width with only the `Search` icon (`Split` hidden on degenerate `< 300 pt` viewports).
    pub right_icon_only_w_pt: f32,
    /// Minimum flexible gap separating the left action group from the right Search/Split group.
    pub flex_gap_pt: f32,
    /// Width allocated for a group `|` divider between distinct groups (`space_md`).
    pub group_divider_w_pt: f32,
    /// Ranked action strip candidates.
    pub slots: &'a [ActionStripSlot],
}

/// Degradation state of an inline action-strip gallery (`docs/design-language.md` §7 **Gallery**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineGalleryMode {
    /// No inline gallery in this toolbar context.
    None,
    /// Up to 6 thumbnail cards in a recessed well with trailing `More…`.
    SixCards,
    /// Up to 3 thumbnail cards in a recessed well with trailing `More…`.
    ThreeCards,
    /// Single compact picker button (`Graph Type`), before action labels drop or actions overflow.
    PickerButton,
}

/// Measured widths for an inline action-strip gallery slot (`R29.13`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineGalleryFitSpec {
    /// Index in `slots` owned by the inline gallery.
    pub slot_index: usize,
    /// Total valid items available (clamped up to 6).
    pub item_count: usize,
    /// Width of the recessed well when showing `min(item_count, 6)` cards + `More…`.
    pub six_cards_width_pt: f32,
    /// Width of the recessed well when showing `min(item_count, 3)` cards + `More…`.
    pub three_cards_width_pt: f32,
    /// Width when degraded to a single labelled picker button.
    pub picker_labelled_width_pt: f32,
    /// Width when degraded to an icon-only picker button.
    pub picker_icon_width_pt: f32,
}

/// Coordinated layout plan returned by [`fit_unified_toolbar`].
#[derive(Clone, Debug, PartialEq)]
pub struct UnifiedToolbarFit {
    pub ranked: RankedToolbarFit,
    pub show_labels: bool,
    pub search: SearchVisibility,
    pub split_toggle: bool,
    pub gallery_mode: InlineGalleryMode,
}

fn measure_action_strip_mask(slots: &[ActionStripSlot], widths: &[f32], mask: &[bool], gap: f32, div_w: f32, ov_w: f32) -> (usize, f32) {
    let vis_count = mask.iter().filter(|&&on| on).count();
    let has_ov = vis_count < mask.len();
    let mut sum_w = 0.0_f32;
    let mut group_transitions = 0usize;
    let mut prev_group: Option<u8> = None;
    for (idx, &on) in mask.iter().enumerate() {
        if !on {
            continue;
        }
        sum_w += widths[idx];
        let grp = slots[idx].group;
        if let Some(pg) = prev_group
            && pg != grp
        {
            group_transitions += 1;
        }
        prev_group = Some(grp);
    }
    let gaps = if vis_count > 1 { gap * (vis_count - 1) as f32 } else { 0.0 };
    let div_cost = (group_transitions as f32) * (div_w + gap);
    let ov_cost = if has_ov { (if vis_count > 0 { gap } else { 0.0 }) + ov_w } else { 0.0 };
    (vis_count, sum_w + gaps + div_cost + ov_cost)
}

fn solve_ranked_action_strip(input: &UnifiedToolbarFitInput<'_>, action_room_pt: f32, show_labels: bool) -> RankedToolbarFit {
    let slots = input.slots;
    if slots.is_empty() {
        return RankedToolbarFit { visible_indices: Vec::new(), overflow_indices: Vec::new(), used_width_pt: 0.0 };
    }
    let gap = if input.gap_pt.is_finite() && input.gap_pt >= 0.0 { input.gap_pt } else { 0.0 };
    let min_w = if input.min_target_w_pt.is_finite() && input.min_target_w_pt > 0.0 { input.min_target_w_pt } else { 24.0 };
    let ov_w = if input.overflow_btn_w_pt.is_finite() && input.overflow_btn_w_pt > 0.0 { input.overflow_btn_w_pt.max(min_w) } else { min_w };
    let div_w = if input.group_divider_w_pt.is_finite() && input.group_divider_w_pt >= 0.0 { input.group_divider_w_pt } else { 0.0 };
    let cap = input.max_visible.max(1);
    let widths: Vec<f32> = slots
        .iter()
        .map(|it| {
            let raw = if show_labels { it.labelled_width_pt } else { it.icon_only_width_pt };
            if raw.is_finite() { raw.max(min_w) } else { min_w }
        })
        .collect();

    let mut active = vec![true; slots.len()];
    loop {
        let (vis_count, used) = measure_action_strip_mask(slots, &widths, &active, gap, div_w, ov_w);
        if vis_count <= 1 || (vis_count <= cap && used <= action_room_pt) {
            break;
        }
        let drop_idx = active
            .iter()
            .enumerate()
            .filter(|&(_, &on)| on)
            .min_by_key(|&(idx, _)| (slots[idx].rank.retention_priority(), std::cmp::Reverse(idx)))
            .map(|(idx, _)| idx);
        let Some(idx) = drop_idx else {
            break;
        };
        active[idx] = false;
    }

    let (_, used_width_pt) = measure_action_strip_mask(slots, &widths, &active, gap, div_w, ov_w);
    let mut visible_indices = Vec::new();
    let mut overflow_indices = Vec::new();
    for (i, &on) in active.iter().enumerate() {
        if on {
            visible_indices.push(i);
        } else {
            overflow_indices.push(i);
        }
    }
    RankedToolbarFit { visible_indices, overflow_indices, used_width_pt }
}

/// Deterministic coordinated width solver for the fixed action strip (`design-language.md` §7, `I4.2`):
/// 1. Full `20 pt` icon + 2-line wrapped labels with the full Search capsule and Split.
/// 2. Collapse the `176 pt` Search capsule to an icon *before* dropping action labels.
/// 3. Drop action labels (icon-only, with tooltips) *before* moving any action into `"⋯"`.
/// 4. Spill [`ActionRank::Overflow`] then [`ActionRank::Secondary`] items into `"⋯"`, preserving
///    the single [`ActionRank::Primary`] CTA until last.
/// 5. Drop Split then Search icon only on degenerate `< 300 pt` viewports.
#[must_use]
pub fn fit_unified_toolbar(input: &UnifiedToolbarFitInput<'_>) -> UnifiedToolbarFit {
    fit_unified_toolbar_with_gallery(input, None)
}

/// Deterministic coordinated width solver for the fixed action strip (`design-language.md` §7, `I4.2`),
/// supporting an optional inline gallery slot that degrades `6 -> 3 -> 1 picker button` before
/// action labels drop or any action moves into `"⋯"`.
#[must_use]
pub fn fit_unified_toolbar_with_gallery(input: &UnifiedToolbarFitInput<'_>, gallery: Option<InlineGalleryFitSpec>) -> UnifiedToolbarFit {
    let total = if input.total_room_pt.is_finite() { input.total_room_pt.max(0.0) } else { 0.0 };
    let flex = if input.flex_gap_pt.is_finite() { input.flex_gap_pt.max(0.0) } else { 0.0 };
    let field_budget = (total - input.right_field_group_w_pt - flex).max(0.0);
    let icon_budget = (total - input.right_icon_group_w_pt - flex).max(0.0);
    let icon_only_budget = (total - input.right_icon_only_w_pt - flex).max(0.0);

    let Some(g) = gallery.filter(|g| g.slot_index < input.slots.len()) else {
        // Stage 1: Full labels + full Search field + Split, zero overflow.
        let fit_field_labelled = solve_ranked_action_strip(input, field_budget, true);
        if fit_field_labelled.overflow_indices.is_empty() && fit_field_labelled.used_width_pt <= field_budget + 0.5 {
            return UnifiedToolbarFit {
                ranked: fit_field_labelled,
                show_labels: true,
                search: SearchVisibility::Field,
                split_toggle: true,
                gallery_mode: InlineGalleryMode::None,
            };
        }

        // Stage 2: Full labels + Search icon + Split, zero overflow.
        let fit_icon_labelled = solve_ranked_action_strip(input, icon_budget, true);
        if fit_icon_labelled.overflow_indices.is_empty() && fit_icon_labelled.used_width_pt <= icon_budget + 0.5 {
            return UnifiedToolbarFit {
                ranked: fit_icon_labelled,
                show_labels: true,
                search: SearchVisibility::Icon,
                split_toggle: true,
                gallery_mode: InlineGalleryMode::None,
            };
        }

        // Stage 3 & 4: Drop labels (icon-only) before `fit_ranked_toolbar` spills actions into `⋯`.
        let fit_icon_unlabelled = solve_ranked_action_strip(input, icon_budget, false);
        if fit_icon_unlabelled.used_width_pt <= icon_budget + 0.5 {
            return UnifiedToolbarFit {
                ranked: fit_icon_unlabelled,
                show_labels: false,
                search: SearchVisibility::Icon,
                split_toggle: true,
                gallery_mode: InlineGalleryMode::None,
            };
        }

        // Degenerate `< 300 pt` fallback: drop Split first, then Search icon.
        let fit_no_split = solve_ranked_action_strip(input, icon_only_budget, false);
        if fit_no_split.used_width_pt <= icon_only_budget + 0.5 {
            return UnifiedToolbarFit {
                ranked: fit_no_split,
                show_labels: false,
                search: SearchVisibility::Icon,
                split_toggle: false,
                gallery_mode: InlineGalleryMode::None,
            };
        }

        let fit_hidden = solve_ranked_action_strip(input, total, false);
        return UnifiedToolbarFit {
            ranked: fit_hidden,
            show_labels: false,
            search: SearchVisibility::Hidden,
            split_toggle: false,
            gallery_mode: InlineGalleryMode::None,
        };
    };

    let mut scratch_slots: Vec<ActionStripSlot> = input.slots.to_vec();
    let solve_mode = |slots_buf: &mut Vec<ActionStripSlot>, mode: InlineGalleryMode, budget: f32, show_labels: bool| {
        if let Some(slot) = slots_buf.get_mut(g.slot_index) {
            let (lw, iw) = match mode {
                InlineGalleryMode::SixCards => (g.six_cards_width_pt, g.six_cards_width_pt),
                InlineGalleryMode::ThreeCards => (g.three_cards_width_pt, g.three_cards_width_pt),
                InlineGalleryMode::PickerButton | InlineGalleryMode::None => (g.picker_labelled_width_pt, g.picker_icon_width_pt),
            };
            slot.labelled_width_pt = lw;
            slot.icon_only_width_pt = iw;
        }
        let patched = UnifiedToolbarFitInput { slots: slots_buf, ..*input };
        solve_ranked_action_strip(&patched, budget, show_labels)
    };

    // Stage 1 (Gallery §7): Six thumbnails -> Three thumbnails -> Single picker button,
    // with full Search field and full action labels, zero overflow.
    let field_modes: &[InlineGalleryMode] = if g.item_count > 3 {
        &[InlineGalleryMode::SixCards, InlineGalleryMode::ThreeCards, InlineGalleryMode::PickerButton]
    } else {
        &[InlineGalleryMode::SixCards, InlineGalleryMode::PickerButton]
    };
    for &mode in field_modes {
        let fit = solve_mode(&mut scratch_slots, mode, field_budget, true);
        if fit.overflow_indices.is_empty() && fit.used_width_pt <= field_budget + 0.5 {
            return UnifiedToolbarFit { ranked: fit, show_labels: true, search: SearchVisibility::Field, split_toggle: true, gallery_mode: mode };
        }
    }

    // Stage 2: Search collapses to Icon while keeping single picker button and full action labels, zero overflow.
    let fit_icon_labelled = solve_mode(&mut scratch_slots, InlineGalleryMode::PickerButton, icon_budget, true);
    if fit_icon_labelled.overflow_indices.is_empty() && fit_icon_labelled.used_width_pt <= icon_budget + 0.5 {
        return UnifiedToolbarFit {
            ranked: fit_icon_labelled,
            show_labels: true,
            search: SearchVisibility::Icon,
            split_toggle: true,
            gallery_mode: InlineGalleryMode::PickerButton,
        };
    }

    // Stage 3 & 4: Drop action labels (icon-only) before `fit_ranked_toolbar` spills actions into `⋯`.
    let fit_icon_unlabelled = solve_mode(&mut scratch_slots, InlineGalleryMode::PickerButton, icon_budget, false);
    if fit_icon_unlabelled.used_width_pt <= icon_budget + 0.5 {
        return UnifiedToolbarFit {
            ranked: fit_icon_unlabelled,
            show_labels: false,
            search: SearchVisibility::Icon,
            split_toggle: true,
            gallery_mode: InlineGalleryMode::PickerButton,
        };
    }

    // Degenerate `< 300 pt` fallback: drop Split first, then Search icon.
    let fit_no_split = solve_mode(&mut scratch_slots, InlineGalleryMode::PickerButton, icon_only_budget, false);
    if fit_no_split.used_width_pt <= icon_only_budget + 0.5 {
        return UnifiedToolbarFit {
            ranked: fit_no_split,
            show_labels: false,
            search: SearchVisibility::Icon,
            split_toggle: false,
            gallery_mode: InlineGalleryMode::PickerButton,
        };
    }

    let fit_hidden = solve_mode(&mut scratch_slots, InlineGalleryMode::PickerButton, total, false);
    UnifiedToolbarFit {
        ranked: fit_hidden,
        show_labels: false,
        search: SearchVisibility::Hidden,
        split_toggle: false,
        gallery_mode: InlineGalleryMode::PickerButton,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BAR_ICON_PT, MIN_SWITCHER_PT, RightGroup, RightWidths, SearchVisibility, UnifiedToolbarFitInput, fit_right_group, fit_unified_toolbar,
    };

    fn right_widths(room: f32, has_pinned_badge: bool) -> RightWidths {
        RightWidths { room, has_pinned_badge, switcher: 150.0, field: 170.0, icon: BAR_ICON_PT, gap: 8.0, trailing_extra: 80.0 }
    }

    fn right_stage(g: &RightGroup) -> String {
        let switcher = match g.switcher_w {
            _ if !g.switcher => "no switcher",
            w if w >= 150.0 => "full switcher",
            w if w > MIN_SWITCHER_PT => "narrower switcher",
            _ => "minimal switcher",
        };
        format!("extra {}, split {}, {:?}, {switcher}", g.trailing_extra, g.split_toggle, g.search)
    }

    #[test]
    fn right_group_degrades_in_deterministic_order_without_jitter() {
        let mut stages: Vec<String> = Vec::new();
        for room in (0..=700).rev().map(|r| r as f32) {
            let w = right_widths(room, false);
            let g = fit_right_group(&w);
            let stage = right_stage(&g);
            if stages.last() != Some(&stage) {
                stages.push(stage);
            }
            let search = match g.search {
                SearchVisibility::Field => w.gap + w.field,
                SearchVisibility::Icon => w.gap + w.icon,
                SearchVisibility::Hidden => 0.0,
            };
            let split = if g.split_toggle { w.gap + w.icon } else { 0.0 };
            let extra = if g.trailing_extra { 10.0 + w.gap + w.trailing_extra } else { 0.0 };
            let used = g.switcher_w + 8.0 + search + split + extra;
            assert!(used <= room || g.switcher_w == MIN_SWITCHER_PT && g.search == SearchVisibility::Hidden, "{room}: {g:?} needs {used}");
        }
        assert_eq!(
            stages,
            [
                "extra true, split true, Field, full switcher",
                "extra false, split true, Field, full switcher",
                "extra false, split false, Field, full switcher",
                "extra false, split false, Icon, full switcher",
                "extra false, split false, Icon, narrower switcher",
                "extra false, split false, Icon, minimal switcher",
                "extra false, split false, Hidden, narrower switcher",
                "extra false, split false, Hidden, minimal switcher",
            ]
        );
        let pinned = |room| right_stage(&fit_right_group(&right_widths(room, true)));
        assert_eq!(pinned(700.0), "extra true, split true, Field, full switcher");
        assert_eq!(pinned(72.0), "extra false, split false, Hidden, minimal switcher");
        assert_eq!(pinned(71.0), "extra false, split false, Hidden, no switcher");
    }

    #[test]
    fn ranked_toolbar_drops_overflow_then_secondary_and_preserves_primary_order() {
        use super::{ActionRank, RankedToolbarSlot, fit_ranked_toolbar};

        let slots = [
            RankedToolbarSlot { rank: ActionRank::Secondary, desired_width_pt: 56.0 }, // 0: + New
            RankedToolbarSlot { rank: ActionRank::Overflow, desired_width_pt: 52.0 },  // 1: Undo
            RankedToolbarSlot { rank: ActionRank::Overflow, desired_width_pt: 52.0 },  // 2: Redo
            RankedToolbarSlot { rank: ActionRank::Primary, desired_width_pt: 74.0 },   // 3: Analyze
            RankedToolbarSlot { rank: ActionRank::Secondary, desired_width_pt: 82.0 }, // 4: New Graph
            RankedToolbarSlot { rank: ActionRank::Overflow, desired_width_pt: 96.0 },  // 5: Convert
        ];

        let wide = fit_ranked_toolbar(600.0, 6.0, 34.0, 28.0, 8, &slots);
        assert_eq!(wide.visible_indices, vec![0, 1, 2, 3, 4, 5]);
        assert!(wide.overflow_indices.is_empty());

        // Medium width: Overflow items (5, 2, 1) drop before Secondary (0, 4) or Primary (3)!
        let medium = fit_ranked_toolbar(265.0, 6.0, 34.0, 28.0, 8, &slots);
        assert_eq!(medium.visible_indices, vec![0, 3, 4], "expected [+ New, Analyze, New Graph] preserved in order");
        assert_eq!(medium.overflow_indices, vec![1, 2, 5]);
        assert!(medium.used_width_pt <= 265.0);

        // Tight width: only Primary (3: Analyze) survives alongside `⋯`!
        let tight = fit_ranked_toolbar(120.0, 6.0, 34.0, 28.0, 8, &slots);
        assert_eq!(tight.visible_indices, vec![3], "Primary action must survive last");
        assert_eq!(tight.overflow_indices, vec![0, 1, 2, 4, 5]);
    }

    #[test]
    fn unified_toolbar_collapses_search_then_drops_labels_before_spilling_to_overflow() {
        use super::{ActionRank, ActionStripSlot};

        // Matches action strip slots: [New(0), Undo(1), Redo(2) | Primary(3), Secondary(4), Overflow(5)]
        let slots = [
            ActionStripSlot { rank: ActionRank::Secondary, labelled_width_pt: 52.0, icon_only_width_pt: 36.0, group: 0 }, // 0: New…
            ActionStripSlot { rank: ActionRank::Overflow, labelled_width_pt: 28.0, icon_only_width_pt: 28.0, group: 0 },  // 1: Undo icon
            ActionStripSlot { rank: ActionRank::Overflow, labelled_width_pt: 28.0, icon_only_width_pt: 28.0, group: 0 },  // 2: Redo icon
            ActionStripSlot { rank: ActionRank::Primary, labelled_width_pt: 68.0, icon_only_width_pt: 36.0, group: 1 },   // 3: Analyze…
            ActionStripSlot { rank: ActionRank::Secondary, labelled_width_pt: 82.0, icon_only_width_pt: 36.0, group: 1 }, // 4: Formula Bar
            ActionStripSlot { rank: ActionRank::Overflow, labelled_width_pt: 78.0, icon_only_width_pt: 36.0, group: 2 },  // 5: Export…
        ];
        let run = |total_room_pt: f32| {
            fit_unified_toolbar(&UnifiedToolbarFitInput {
                total_room_pt,
                gap_pt: 4.0,
                overflow_btn_w_pt: 36.0,
                min_target_w_pt: 28.0,
                max_visible: 16,
                right_field_group_w_pt: 176.0 + 4.0 + 28.0, // 208 pt
                right_icon_group_w_pt: 28.0 + 4.0 + 28.0,   // 60 pt
                right_icon_only_w_pt: 28.0,
                flex_gap_pt: 12.0,
                group_divider_w_pt: 8.0,
                slots: &slots,
            })
        };

        // 1. Wide: labels + Search Field + Split, zero overflow.
        let wide = run(900.0);
        assert!(wide.show_labels);
        assert_eq!(wide.search, SearchVisibility::Field);
        assert!(wide.split_toggle);
        assert_eq!(wide.ranked.visible_indices, vec![0, 1, 2, 3, 4, 5]);
        assert!(wide.ranked.overflow_indices.is_empty());

        // 2. Medium: Search collapses to Icon BEFORE labels drop or anything enters `⋯`.
        let search_icon_labelled = run(500.0);
        assert!(search_icon_labelled.show_labels);
        assert_eq!(search_icon_search_vis(&search_icon_labelled), SearchVisibility::Icon);
        assert!(search_icon_labelled.split_toggle);
        assert_eq!(search_icon_labelled.ranked.visible_indices, vec![0, 1, 2, 3, 4, 5]);
        assert!(search_icon_labelled.ranked.overflow_indices.is_empty());

        // 3. Tighter: labels drop (icon-only) BEFORE `fit_ranked_toolbar` moves actions into `⋯`.
        let labels_dropped = run(340.0);
        assert!(!labels_dropped.show_labels);
        assert_eq!(labels_dropped.search, SearchVisibility::Icon);
        assert!(labels_dropped.split_toggle);
        assert_eq!(labels_dropped.ranked.visible_indices, vec![0, 1, 2, 3, 4, 5]);
        assert!(labels_dropped.ranked.overflow_indices.is_empty());

        // 4. Very tight: Overflow (5, 2, 1) spills into `⋯` while keeping Primary (3), Search icon, Split.
        let overflow_spilled = run(260.0);
        assert!(!overflow_spilled.show_labels);
        assert_eq!(overflow_spilled.search, SearchVisibility::Icon);
        assert!(overflow_spilled.split_toggle);
        assert!(overflow_spilled.ranked.visible_indices.contains(&3), "Primary CTA must remain visible: {overflow_spilled:?}");
        assert!(!overflow_spilled.ranked.overflow_indices.is_empty());
    }

    const fn search_icon_search_vis(fit: &super::UnifiedToolbarFit) -> SearchVisibility {
        fit.search
    }

    #[test]
    fn inline_gallery_degrades_six_to_three_to_picker_before_dropping_labels_or_overflow() {
        use super::{ActionRank, ActionStripSlot, InlineGalleryFitSpec, InlineGalleryMode, fit_unified_toolbar_with_gallery};

        let slots = [
            ActionStripSlot { rank: ActionRank::Secondary, labelled_width_pt: 52.0, icon_only_width_pt: 36.0, group: 0 }, // 0: New…
            ActionStripSlot { rank: ActionRank::Overflow, labelled_width_pt: 28.0, icon_only_width_pt: 28.0, group: 0 },  // 1: Undo
            ActionStripSlot { rank: ActionRank::Overflow, labelled_width_pt: 28.0, icon_only_width_pt: 28.0, group: 0 },  // 2: Redo
            ActionStripSlot { rank: ActionRank::Secondary, labelled_width_pt: 316.0, icon_only_width_pt: 316.0, group: 1 }, // 3: Gallery
            ActionStripSlot { rank: ActionRank::Secondary, labelled_width_pt: 58.0, icon_only_width_pt: 36.0, group: 1 }, // 4: Format
            ActionStripSlot { rank: ActionRank::Secondary, labelled_width_pt: 58.0, icon_only_width_pt: 36.0, group: 1 }, // 5: Palette
            ActionStripSlot { rank: ActionRank::Primary, labelled_width_pt: 92.0, icon_only_width_pt: 36.0, group: 2 },   // 6: Export…
        ];
        let gallery = InlineGalleryFitSpec {
            slot_index: 3,
            item_count: 6,
            six_cards_width_pt: 316.0,
            three_cards_width_pt: 190.0,
            picker_labelled_width_pt: 72.0,
            picker_icon_width_pt: 36.0,
        };
        let run = |total_room_pt: f32| {
            fit_unified_toolbar_with_gallery(
                &UnifiedToolbarFitInput {
                    total_room_pt,
                    gap_pt: 4.0,
                    overflow_btn_w_pt: 36.0,
                    min_target_w_pt: 28.0,
                    max_visible: 16,
                    right_field_group_w_pt: 208.0,
                    right_icon_group_w_pt: 60.0,
                    right_icon_only_w_pt: 28.0,
                    flex_gap_pt: 12.0,
                    group_divider_w_pt: 8.0,
                    slots: &slots,
                },
                Some(gallery),
            )
        };

        let wide = run(1100.0);
        assert_eq!(wide.gallery_mode, InlineGalleryMode::SixCards);
        assert!(wide.show_labels);
        assert!(wide.ranked.overflow_indices.is_empty());

        let medium = run(820.0);
        assert_eq!(medium.gallery_mode, InlineGalleryMode::ThreeCards);
        assert!(medium.show_labels);
        assert!(medium.ranked.overflow_indices.is_empty());

        let compact = run(660.0);
        assert_eq!(compact.gallery_mode, InlineGalleryMode::PickerButton);
        assert!(compact.show_labels);
        assert!(compact.ranked.overflow_indices.is_empty());

        let narrow_icon_only = run(460.0);
        assert_eq!(narrow_icon_only.gallery_mode, InlineGalleryMode::PickerButton);
        assert!(!narrow_icon_only.show_labels);
        assert!(narrow_icon_only.ranked.overflow_indices.is_empty());

        let very_narrow = run(260.0);
        assert_eq!(very_narrow.gallery_mode, InlineGalleryMode::PickerButton);
        assert!(!very_narrow.show_labels);
        assert!(!very_narrow.ranked.overflow_indices.is_empty());
    }
}
