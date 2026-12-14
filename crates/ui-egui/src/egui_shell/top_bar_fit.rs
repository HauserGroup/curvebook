// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Copyright (c) 2026 CurveBook contributors
// Adapted from upstream MIT OR Apache-2.0 pure-egui helpers; see ATTRIBUTION.md and NOTICE.

//! Deterministic rank-ordered toolbar overflow solver and captioned-group toolbar band solver
//! (`docs/implementation/gui-layout-spec.md` §3.1, `docs/interface-design.md` I4.2).

use crate::menus::ActionRank;

/// How the `Cmd/Ctrl+K` command search control renders inside the top bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchVisibility {
    /// Full search field pill (`Search commands, analyses & sheets (Cmd+K)`).
    Field,
    /// Magnifier icon button alone.
    Icon,
    /// Hidden from the bar (command palette remains reachable via `Cmd/Ctrl+K` and `Help`).
    Hidden,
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

// ---------------------------------------------------------------------------
// R31.3 Captioned-group toolbar band solver
// ---------------------------------------------------------------------------

/// Stable identity of a captioned group in the Tier-2 toolbar band (`R31.3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CaptionedGroupId {
    File,
    Sheet,
    Undo,
    Clipboard,
    Analysis,
    Interpret,
    Change,
    Data,
    Arrange,
    Draw,
    Write,
    Text,
    Import,
    Export,
    Print,
    Pane,
    Help,
}

impl CaptionedGroupId {
    /// Flexoki landmark ink for a collapsed group picker (`docs/design-language.md` §2, §8):
    /// 3 landmark tones (`Cyan` creation, `Purple` analysis, `Blue` export), everything else `Neutral`.
    #[must_use]
    pub const fn ink(self) -> super::icons::ToolbarIconInk {
        use super::icons::ToolbarIconInk as Ink;
        match self {
            Self::File | Self::Sheet => Ink::Cyan,
            Self::Analysis | Self::Interpret => Ink::Purple,
            Self::Export => Ink::Blue,
            Self::Import
            | Self::Print
            | Self::Clipboard
            | Self::Change
            | Self::Data
            | Self::Arrange
            | Self::Draw
            | Self::Write
            | Self::Undo
            | Self::Text
            | Self::Pane
            | Self::Help => Ink::Neutral,
        }
    }

    /// Whole-group collapse priority (`Help -> Pane -> Print -> Text -> Write -> Arrange -> Draw ->
    /// Import -> Sheet -> File -> Export -> Data / Interpret -> Clipboard`).
    ///
    /// Returns `None` for groups that NEVER collapse (`Undo`, `Analysis`, `Change`).
    #[must_use]
    pub const fn collapse_priority(self) -> Option<u8> {
        match self {
            Self::Help => Some(0),
            Self::Pane => Some(1),
            Self::Print => Some(2),
            Self::Text => Some(3),
            Self::Write => Some(4),
            Self::Arrange => Some(5),
            Self::Draw => Some(6),
            Self::Import => Some(7),
            Self::Sheet => Some(8),
            Self::File => Some(9),
            Self::Export => Some(10),
            Self::Data | Self::Interpret => Some(11),
            Self::Clipboard => Some(12),
            Self::Undo | Self::Analysis | Self::Change => None,
        }
    }

    #[must_use]
    pub const fn is_collapsible(self) -> bool {
        self.collapse_priority().is_some()
    }
}

/// Resolved presentation mode for one toolbar group (`R31.3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupDisplayMode {
    /// Two-row group with `14 pt` bottom caption and full icon + label controls (`>= 28 pt`).
    FullLabelled,
    /// Two-row group with `14 pt` bottom caption and icon-only controls (`V8.6`).
    IconOnly,
    /// Two-row uncollapsible group keeping primary CTA labels while dropping secondary labels (`V8.6`).
    PrimaryLabelOnly,
    /// Single captioned dropdown trigger button representing the collapsed group.
    CollapsedDropdown,
    /// Compact one-row dropdown button (`viewport_h < 560 pt` or `compact_toolbar` pref).
    CompactDropdown,
    /// Ultra-narrow compact one-row icon + chevron dropdown button when labelled compact dropdowns overflow.
    CompactIconDropdown,
    /// Merged into the single trailing `More ▾` overflow button at the narrowest breakpoint.
    InMoreMenu,
}

/// Measured widths for one captioned group across presentation modes (`R31.3`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionedGroupSpec {
    pub id: CaptionedGroupId,
    pub full_labelled_w_pt: f32,
    pub icon_only_w_pt: f32,
    pub primary_only_w_pt: f32,
    pub collapsed_dropdown_w_pt: f32,
    pub compact_dropdown_w_pt: f32,
    pub compact_icon_dropdown_w_pt: f32,
}

impl CaptionedGroupSpec {
    #[must_use]
    pub(crate) fn width_for(&self, mode: GroupDisplayMode) -> f32 {
        let raw = match mode {
            GroupDisplayMode::FullLabelled => self.full_labelled_w_pt,
            GroupDisplayMode::IconOnly => self.icon_only_w_pt,
            GroupDisplayMode::PrimaryLabelOnly => self.primary_only_w_pt,
            GroupDisplayMode::CollapsedDropdown => self.collapsed_dropdown_w_pt,
            GroupDisplayMode::CompactDropdown => self.compact_dropdown_w_pt,
            GroupDisplayMode::CompactIconDropdown => self.compact_icon_dropdown_w_pt,
            GroupDisplayMode::InMoreMenu => 0.0,
        };
        if raw.is_finite() { raw.max(0.0) } else { 0.0 }
    }
}

/// Inputs to [`fit_captioned_toolbar_groups`] (`R31.3`).
#[derive(Clone, Copy, Debug)]
pub struct CaptionedToolbarFitInput<'a> {
    pub avail_width_pt: f32,
    pub compact_mode: bool,
    pub include_trailing_utility: bool,
    pub group_sep_w_pt: f32,
    pub more_btn_w_pt: f32,
    pub search_field_w_pt: f32,
    pub search_icon_w_pt: f32,
    pub split_w_pt: f32,
    pub utility_gap_pt: f32,
    pub groups: &'a [CaptionedGroupSpec],
}

/// Output plan from [`fit_captioned_toolbar_groups`] (`R31.3`).
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionedToolbarFit {
    pub modes: Vec<GroupDisplayMode>,
    pub compact_mode: bool,
    pub show_more_button: bool,
    pub search: SearchVisibility,
    pub split_toggle: bool,
    pub used_width_pt: f32,
}

fn measure_captioned_band(
    input: &CaptionedToolbarFitInput<'_>,
    modes: &[GroupDisplayMode],
    show_more: bool,
    search: SearchVisibility,
    split_toggle: bool,
) -> f32 {
    let sep = if input.group_sep_w_pt.is_finite() && input.group_sep_w_pt >= 0.0 { input.group_sep_w_pt } else { 0.0 };
    let gap = if input.utility_gap_pt.is_finite() && input.utility_gap_pt >= 0.0 { input.utility_gap_pt } else { 0.0 };
    let more_w = if input.more_btn_w_pt.is_finite() && input.more_btn_w_pt >= 0.0 { input.more_btn_w_pt } else { 44.0 };
    let mut visible_groups = 0usize;
    let mut groups_w = 0.0_f32;
    for (spec, &mode) in input.groups.iter().zip(modes.iter()) {
        if mode == GroupDisplayMode::InMoreMenu {
            continue;
        }
        groups_w += spec.width_for(mode);
        visible_groups += 1;
    }
    let sep_cost = if visible_groups > 1 { (visible_groups - 1) as f32 * sep } else { 0.0 };
    let more_cost = if show_more { (if visible_groups > 0 { gap } else { 0.0 }) + more_w } else { 0.0 };
    let utility_cost = if input.include_trailing_utility {
        let search_w = match search {
            SearchVisibility::Field => input.search_field_w_pt.max(0.0),
            SearchVisibility::Icon => input.search_icon_w_pt.max(0.0),
            SearchVisibility::Hidden => 0.0,
        };
        let split_w = if split_toggle { input.split_w_pt.max(0.0) } else { 0.0 };
        let right_w = match (search_w > 0.0, split_w > 0.0) {
            (true, true) => search_w + gap + split_w,
            (true, false) => search_w,
            (false, true) => split_w,
            (false, false) => 0.0,
        };
        if right_w > 0.0 { sep + right_w } else { 0.0 }
    } else {
        0.0
    };
    groups_w + sep_cost + more_cost + utility_cost
}

fn finalize_captioned_narrow_fit(
    input: &CaptionedToolbarFitInput<'_>,
    modes: Vec<GroupDisplayMode>,
    compact_mode: bool,
    show_more: bool,
    search: SearchVisibility,
    avail: f32,
) -> CaptionedToolbarFit {
    let used_width_pt = measure_captioned_band(input, &modes, show_more, search, true);
    if used_width_pt <= avail + 0.5 || !input.include_trailing_utility {
        return CaptionedToolbarFit { modes, compact_mode, show_more_button: show_more, search, split_toggle: true, used_width_pt };
    }
    let w_no_split = measure_captioned_band(input, &modes, true, search, false);
    if w_no_split <= avail + 0.5 {
        return CaptionedToolbarFit { modes, compact_mode, show_more_button: true, search, split_toggle: false, used_width_pt: w_no_split };
    }
    let w_no_util = measure_captioned_band(input, &modes, true, SearchVisibility::Hidden, false);
    CaptionedToolbarFit {
        modes,
        compact_mode,
        show_more_button: true,
        search: SearchVisibility::Hidden,
        split_toggle: false,
        used_width_pt: w_no_util,
    }
}

fn reexpand_visible_collapsible_groups(
    input: &CaptionedToolbarFitInput<'_>,
    collapse_seq: &[usize],
    modes: &mut [GroupDisplayMode],
    search: SearchVisibility,
    avail: f32,
) {
    for target_mode in [GroupDisplayMode::IconOnly, GroupDisplayMode::FullLabelled] {
        for &keep_idx in collapse_seq.iter().rev() {
            let prev = modes[keep_idx];
            if prev == GroupDisplayMode::InMoreMenu || prev == target_mode {
                continue;
            }
            modes[keep_idx] = target_mode;
            if measure_captioned_band(input, modes, true, search, true) > avail + 0.5 {
                modes[keep_idx] = prev;
            }
        }
    }
}

/// Deterministic overflow solver for the captioned-group toolbar band (`R31.3`, `V4.8`, `V8.6`):
///
/// 1. Compact mode (`viewport_h < 560 pt` or `compact_toolbar` pref): single-row group dropdowns
///    with captions hidden; shrinks `Search` field to icon, then merges collapsible groups into
///    `More ▾` in collapse priority order if width is still tight.
/// 2. Standard mode:
///    - Stage (a): Full two-row groups with icon + label (`Search` capsule first, then `Search` icon if needed);
///    - Stage (b): Drop labels to icon-only inside collapsible groups (`V8.6`) before collapsing any group;
///    - Stage (c): Collapse groups to captioned dropdown triggers in exact priority (`Help -> Print -> Write(Text) -> Arrange -> Draw -> Import -> Sheet -> File -> Export -> Data/Interpret -> Clipboard`), while NEVER collapsing `Undo`, `Analysis`, `Change`, `Search`, `Split`;
///    - Stage (d): Merge collapsed groups into one trailing `More ▾` button and move remaining collapsible groups into `More ▾` if needed;
///    - Stage (e): At ultra-narrow widths, drop secondary labels on `Undo`/`Change`/`Analysis`, keeping primary CTA labels and captions visible so targets stay `>= 28 pt`.
#[must_use]
pub fn fit_captioned_toolbar_groups(input: &CaptionedToolbarFitInput<'_>) -> CaptionedToolbarFit {
    let avail = if input.avail_width_pt.is_finite() { input.avail_width_pt.max(0.0) } else { 0.0 };
    let n = input.groups.len();
    let initial_search = if input.include_trailing_utility { SearchVisibility::Field } else { SearchVisibility::Hidden };

    let collapsible_order = |groups: &[CaptionedGroupSpec]| -> Vec<usize> {
        let mut indices: Vec<(u8, usize)> =
            groups.iter().enumerate().filter_map(|(idx, spec)| spec.id.collapse_priority().map(|prio| (prio, idx))).collect();
        indices.sort_by_key(|&(prio, idx)| (prio, idx));
        indices.into_iter().map(|(_, idx)| idx).collect()
    };
    let collapse_seq = collapsible_order(input.groups);

    if input.compact_mode {
        let mut modes = vec![GroupDisplayMode::CompactDropdown; n];
        if input.include_trailing_utility {
            let w_field = measure_captioned_band(input, &modes, false, SearchVisibility::Field, true);
            if w_field <= avail + 0.5 {
                return CaptionedToolbarFit {
                    modes,
                    compact_mode: true,
                    show_more_button: false,
                    search: SearchVisibility::Field,
                    split_toggle: true,
                    used_width_pt: w_field,
                };
            }
        }
        let search = if input.include_trailing_utility { SearchVisibility::Icon } else { SearchVisibility::Hidden };
        let w_icon = measure_captioned_band(input, &modes, false, search, true);
        if w_icon <= avail + 0.5 {
            return CaptionedToolbarFit { modes, compact_mode: true, show_more_button: false, search, split_toggle: true, used_width_pt: w_icon };
        }
        let mut show_more = false;
        for &idx in &collapse_seq {
            modes[idx] = GroupDisplayMode::InMoreMenu;
            show_more = true;
            let w = measure_captioned_band(input, &modes, show_more, search, true);
            if w <= avail + 0.5 {
                return CaptionedToolbarFit { modes, compact_mode: true, show_more_button: show_more, search, split_toggle: true, used_width_pt: w };
            }
        }
        // Extreme narrow compact fallback: keep uncollapsible groups visible as icon + chevron triggers.
        for (idx, spec) in input.groups.iter().enumerate() {
            if !spec.id.is_collapsible() {
                modes[idx] = GroupDisplayMode::CompactIconDropdown;
            }
        }
        return finalize_captioned_narrow_fit(input, modes, true, show_more, search, avail);
    }

    // Stage (a): Full two-row groups with labels + Search capsule (then Search icon).
    let full_modes = vec![GroupDisplayMode::FullLabelled; n];
    let w_full = measure_captioned_band(input, &full_modes, false, initial_search, true);
    if w_full <= avail + 0.5 {
        return CaptionedToolbarFit {
            modes: full_modes,
            compact_mode: false,
            show_more_button: false,
            search: initial_search,
            split_toggle: true,
            used_width_pt: w_full,
        };
    }

    let search = if input.include_trailing_utility { SearchVisibility::Icon } else { SearchVisibility::Hidden };
    if input.include_trailing_utility {
        let w_search_icon = measure_captioned_band(input, &full_modes, false, search, true);
        if w_search_icon <= avail + 0.5 {
            return CaptionedToolbarFit {
                modes: full_modes,
                compact_mode: false,
                show_more_button: false,
                search,
                split_toggle: true,
                used_width_pt: w_search_icon,
            };
        }
    }

    // Stage (b): Drop labels to icon-only inside collapsible groups BEFORE collapsing any group.
    let mut modes = vec![GroupDisplayMode::FullLabelled; n];
    for &idx in &collapse_seq {
        modes[idx] = GroupDisplayMode::IconOnly;
    }
    let w_icon_only = measure_captioned_band(input, &modes, false, search, true);
    if w_icon_only <= avail + 0.5 {
        return CaptionedToolbarFit { modes, compact_mode: false, show_more_button: false, search, split_toggle: true, used_width_pt: w_icon_only };
    }

    // Stage (c): Collapse whole groups in exact priority order into captioned dropdown triggers.
    for &idx in &collapse_seq {
        if input.groups[idx].collapsed_dropdown_w_pt < input.groups[idx].icon_only_w_pt || collapse_seq.len() <= 1 {
            modes[idx] = GroupDisplayMode::CollapsedDropdown;
            let w = measure_captioned_band(input, &modes, false, search, true);
            if w <= avail + 0.5 {
                return CaptionedToolbarFit { modes, compact_mode: false, show_more_button: false, search, split_toggle: true, used_width_pt: w };
            }
        } else {
            modes[idx] = GroupDisplayMode::CollapsedDropdown;
        }
    }

    // Stage (d): Move collapsible groups into the trailing `More ▾` overflow button one-by-one
    // in collapse priority order (lowest priority first) so higher-priority groups like File,
    // Sheet, Clipboard, and Export stay visible whenever horizontal room remains.
    let mut show_more = false;
    for &idx in &collapse_seq {
        modes[idx] = GroupDisplayMode::InMoreMenu;
        show_more = true;
        let w = measure_captioned_band(input, &modes, show_more, search, true);
        if w <= avail + 0.5 {
            // Re-expand surviving visible collapsible groups (highest priority first) from
            // `CollapsedDropdown` back to `IconOnly` (and `FullLabelled` if room remains) so
            // high-frequency groups do not stay over-collapsed once lower-priority groups move
            // into `More ▾`.
            reexpand_visible_collapsible_groups(input, &collapse_seq, &mut modes, search, avail);
            let final_w = measure_captioned_band(input, &modes, show_more, search, true);
            return CaptionedToolbarFit { modes, compact_mode: false, show_more_button: true, search, split_toggle: true, used_width_pt: final_w };
        }
    }

    // Final ultra-narrow safeguard: keep Undo / Analysis / Change, Search, and Split visible
    // (never in `More ▾`), dropping secondary button labels inside those uncollapsible groups
    // while keeping primary CTA (`Analyze`) and group captions visible (`V8.6`).
    for (idx, spec) in input.groups.iter().enumerate() {
        if !spec.id.is_collapsible() {
            modes[idx] = GroupDisplayMode::PrimaryLabelOnly;
        }
    }
    let w_primary_only = measure_captioned_band(input, &modes, show_more, search, true);
    if w_primary_only <= avail + 0.5 {
        return CaptionedToolbarFit {
            modes,
            compact_mode: false,
            show_more_button: show_more,
            search,
            split_toggle: true,
            used_width_pt: w_primary_only,
        };
    }

    // Extreme sub-640pt fallback: uncollapsible non-Analysis groups degrade to IconOnly first
    // (preserving the `Analyze` 60x76 anchor via `PrimaryLabelOnly`), and only degrade `Analysis`
    // to IconOnly if width is still exceeded so the toolbar band never overflows (`D18`, `R31.7`).
    for (idx, spec) in input.groups.iter().enumerate() {
        if !spec.id.is_collapsible() && spec.id != CaptionedGroupId::Analysis {
            modes[idx] = GroupDisplayMode::IconOnly;
        }
    }
    let w_keep_analysis_anchor = measure_captioned_band(input, &modes, show_more, search, true);
    if w_keep_analysis_anchor <= avail + 0.5 {
        return CaptionedToolbarFit {
            modes,
            compact_mode: false,
            show_more_button: show_more,
            search,
            split_toggle: true,
            used_width_pt: w_keep_analysis_anchor,
        };
    }
    for (idx, spec) in input.groups.iter().enumerate() {
        if spec.id == CaptionedGroupId::Analysis {
            modes[idx] = GroupDisplayMode::IconOnly;
        }
    }
    finalize_captioned_narrow_fit(input, modes, false, show_more, search, avail)
}

#[cfg(test)]
mod tests {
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

    fn sample_captioned_groups() -> [super::CaptionedGroupSpec; 11] {
        use super::{CaptionedGroupId, CaptionedGroupSpec};
        let grp = |id: CaptionedGroupId, full: f32, icon: f32, collapsed: f32| CaptionedGroupSpec {
            id,
            full_labelled_w_pt: full,
            icon_only_w_pt: icon,
            primary_only_w_pt: icon,
            collapsed_dropdown_w_pt: collapsed,
            compact_dropdown_w_pt: collapsed,
            compact_icon_dropdown_w_pt: 36.0,
        };
        [
            grp(CaptionedGroupId::File, 130.0, 68.0, 56.0),
            grp(CaptionedGroupId::Sheet, 130.0, 68.0, 60.0),
            grp(CaptionedGroupId::Undo, 72.0, 36.0, 60.0),
            grp(CaptionedGroupId::Clipboard, 130.0, 68.0, 72.0),
            CaptionedGroupSpec {
                id: CaptionedGroupId::Analysis,
                full_labelled_w_pt: 150.0,
                icon_only_w_pt: 110.0,
                primary_only_w_pt: 110.0,
                collapsed_dropdown_w_pt: 74.0,
                compact_dropdown_w_pt: 74.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Change,
                full_labelled_w_pt: 280.0,
                icon_only_w_pt: 140.0,
                primary_only_w_pt: 140.0,
                collapsed_dropdown_w_pt: 74.0,
                compact_dropdown_w_pt: 74.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
            grp(CaptionedGroupId::Draw, 110.0, 64.0, 56.0),
            grp(CaptionedGroupId::Write, 140.0, 92.0, 56.0),
            grp(CaptionedGroupId::Export, 110.0, 64.0, 60.0),
            grp(CaptionedGroupId::Print, 80.0, 44.0, 56.0),
            grp(CaptionedGroupId::Help, 80.0, 44.0, 56.0),
        ]
    }

    fn run_sample_captioned_fit(groups: &[super::CaptionedGroupSpec], avail_width_pt: f32, compact_mode: bool) -> super::CaptionedToolbarFit {
        super::fit_captioned_toolbar_groups(&super::CaptionedToolbarFitInput {
            avail_width_pt,
            compact_mode,
            include_trailing_utility: true,
            group_sep_w_pt: 9.0,
            more_btn_w_pt: 52.0,
            search_field_w_pt: 176.0,
            search_icon_w_pt: 28.0,
            split_w_pt: 28.0,
            utility_gap_pt: 4.0,
            groups,
        })
    }

    #[test]
    fn captioned_toolbar_fit_drops_labels_then_collapses_in_exact_order() {
        use super::{GroupDisplayMode, SearchVisibility};

        let groups = sample_captioned_groups();

        let wide = run_sample_captioned_fit(&groups, 1800.0, false);
        assert!(!wide.show_more_button);
        assert_eq!(wide.search, SearchVisibility::Field);
        assert!(wide.modes.iter().all(|&m| m == GroupDisplayMode::FullLabelled));

        let icon_dropped = run_sample_captioned_fit(&groups, 1240.0, false);
        assert!(!icon_dropped.show_more_button);
        assert_eq!(
            (icon_dropped.modes[2], icon_dropped.modes[4], icon_dropped.modes[5]),
            (GroupDisplayMode::FullLabelled, GroupDisplayMode::FullLabelled, GroupDisplayMode::FullLabelled)
        );
        assert_eq!((icon_dropped.modes[7], icon_dropped.modes[0]), (GroupDisplayMode::IconOnly, GroupDisplayMode::IconOnly));

        let collapsed_some = run_sample_captioned_fit(&groups, 1160.0, false);
        assert_eq!(
            (collapsed_some.modes[7], collapsed_some.modes[9], collapsed_some.modes[10]),
            (GroupDisplayMode::CollapsedDropdown, GroupDisplayMode::CollapsedDropdown, GroupDisplayMode::CollapsedDropdown)
        );
        assert_eq!(collapsed_some.modes[0], GroupDisplayMode::IconOnly);
        assert_ne!(collapsed_some.modes[2], GroupDisplayMode::CollapsedDropdown);
        assert_ne!(collapsed_some.modes[4], GroupDisplayMode::CollapsedDropdown);
        assert_ne!(collapsed_some.modes[5], GroupDisplayMode::CollapsedDropdown);
    }

    #[test]
    fn captioned_toolbar_fit_more_and_compact_modes() {
        use super::{GroupDisplayMode, SearchVisibility};

        let groups = sample_captioned_groups();

        let narrow = run_sample_captioned_fit(&groups, 620.0, false);
        assert!(narrow.show_more_button);
        assert_eq!(narrow.search, SearchVisibility::Icon);
        assert!(narrow.split_toggle);
        assert!(!matches!(narrow.modes[2], GroupDisplayMode::CollapsedDropdown | GroupDisplayMode::InMoreMenu));
        assert!(!matches!(narrow.modes[4], GroupDisplayMode::CollapsedDropdown | GroupDisplayMode::InMoreMenu));
        assert!(!matches!(narrow.modes[5], GroupDisplayMode::CollapsedDropdown | GroupDisplayMode::InMoreMenu));

        let compact_wide = run_sample_captioned_fit(&groups, 1280.0, true);
        assert!(compact_wide.compact_mode);
        assert!(!compact_wide.show_more_button);
        assert!(compact_wide.modes.iter().all(|&m| m == GroupDisplayMode::CompactDropdown));

        let compact_narrow = run_sample_captioned_fit(&groups, 500.0, true);
        assert!(compact_narrow.compact_mode);
        assert!(compact_narrow.show_more_button);
        assert_eq!(
            (compact_narrow.modes[2], compact_narrow.modes[4], compact_narrow.modes[5]),
            (GroupDisplayMode::CompactDropdown, GroupDisplayMode::CompactDropdown, GroupDisplayMode::CompactDropdown)
        );

        let compact_ultra_narrow = run_sample_captioned_fit(&groups, 320.0, true);
        assert!(compact_ultra_narrow.compact_mode);
        assert!(compact_ultra_narrow.show_more_button);
        assert_eq!(
            (compact_ultra_narrow.modes[2], compact_ultra_narrow.modes[4], compact_ultra_narrow.modes[5]),
            (GroupDisplayMode::CompactIconDropdown, GroupDisplayMode::CompactIconDropdown, GroupDisplayMode::CompactIconDropdown)
        );
    }

    #[test]
    fn captioned_toolbar_fit_drops_collapsible_anchors_before_collapsing_and_keeps_analysis_anchor_until_ultra_narrow() {
        use super::{CaptionedGroupId, CaptionedGroupSpec, GroupDisplayMode};

        // Mirrors R31.7 36pt cells + 60x76 anchors for File (Save), Clipboard (Paste), and Analysis (Analyze).
        let groups = [
            CaptionedGroupSpec {
                id: CaptionedGroupId::File,
                full_labelled_w_pt: 140.0,
                icon_only_w_pt: 100.0,
                primary_only_w_pt: 100.0,
                collapsed_dropdown_w_pt: 36.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Undo,
                full_labelled_w_pt: 40.0,
                icon_only_w_pt: 40.0,
                primary_only_w_pt: 40.0,
                collapsed_dropdown_w_pt: 40.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Clipboard,
                full_labelled_w_pt: 100.0,
                icon_only_w_pt: 76.0,
                primary_only_w_pt: 76.0,
                collapsed_dropdown_w_pt: 60.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Analysis,
                full_labelled_w_pt: 180.0,
                icon_only_w_pt: 116.0,
                primary_only_w_pt: 180.0,
                collapsed_dropdown_w_pt: 56.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Change,
                full_labelled_w_pt: 156.0,
                icon_only_w_pt: 156.0,
                primary_only_w_pt: 156.0,
                collapsed_dropdown_w_pt: 54.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
            },
        ];
        let fit_at = |avail: f32| {
            super::fit_captioned_toolbar_groups(&super::CaptionedToolbarFitInput {
                avail_width_pt: avail,
                compact_mode: false,
                include_trailing_utility: true,
                group_sep_w_pt: 12.0,
                more_btn_w_pt: 36.0,
                search_field_w_pt: f32::INFINITY,
                search_icon_w_pt: 76.0,
                split_w_pt: 0.0,
                utility_gap_pt: 4.0,
                groups: &groups,
            })
        };

        // Wide: all anchors expanded (140 + 40 + 100 + 180 + 156 + 76 + 5*12 = 752 pt).
        let wide = fit_at(800.0);
        assert!(wide.modes.iter().all(|&m| m == GroupDisplayMode::FullLabelled));

        // Medium: File and Clipboard drop anchors to IconOnly (saves 64 pt -> 688 pt) while Analysis keeps its anchor.
        let icon_only_anchors = fit_at(700.0);
        assert_eq!(icon_only_anchors.modes[0], GroupDisplayMode::IconOnly);
        assert_eq!(icon_only_anchors.modes[2], GroupDisplayMode::IconOnly);
        assert_eq!(icon_only_anchors.modes[3], GroupDisplayMode::FullLabelled);
        assert!(!icon_only_anchors.show_more_button);

        // Narrow: collapsible groups move into More while Analysis keeps its 60x76 anchor.
        let narrow = fit_at(540.0);
        assert!(narrow.show_more_button);
        assert_eq!(narrow.modes[3], GroupDisplayMode::FullLabelled);
        assert!(narrow.used_width_pt <= 540.5);

        // Ultra-narrow: Analysis finally drops its anchor to IconOnly so the band never overflows.
        let ultra = fit_at(480.0);
        assert!(ultra.show_more_button);
        assert_eq!(ultra.modes[3], GroupDisplayMode::IconOnly);
        assert!(ultra.used_width_pt <= 480.5);
    }

    #[test]
    fn captioned_toolbar_fit_moves_groups_into_more_incrementally_at_960px() {
        use super::{CaptionedGroupId, CaptionedGroupSpec, GroupDisplayMode};

        // Mirrors a 960 px German-locale graph ribbon where all 11 groups as CollapsedDropdown
        // slightly exceed available width (~900 pt), so only lowest-priority groups should move
        // into `More ▾` while high-frequency groups (File, Sheet, Clipboard, Export) stay visible.
        let grp = |id: CaptionedGroupId, full: f32, icon: f32, collapsed: f32| CaptionedGroupSpec {
            id,
            full_labelled_w_pt: full,
            icon_only_w_pt: icon,
            primary_only_w_pt: if id == CaptionedGroupId::Analysis { full } else { icon },
            collapsed_dropdown_w_pt: collapsed,
            compact_dropdown_w_pt: 36.0,
            compact_icon_dropdown_w_pt: 36.0,
        };
        let groups = [
            grp(CaptionedGroupId::File, 140.0, 76.0, 56.0),
            grp(CaptionedGroupId::Sheet, 116.0, 116.0, 56.0),
            grp(CaptionedGroupId::Undo, 76.0, 76.0, 76.0),
            grp(CaptionedGroupId::Clipboard, 136.0, 96.0, 96.0),
            grp(CaptionedGroupId::Analysis, 128.0, 76.0, 60.0),
            grp(CaptionedGroupId::Change, 128.0, 128.0, 60.0),
            grp(CaptionedGroupId::Draw, 76.0, 76.0, 68.0),
            grp(CaptionedGroupId::Write, 76.0, 76.0, 72.0),
            grp(CaptionedGroupId::Text, 116.0, 116.0, 48.0),
            grp(CaptionedGroupId::Export, 76.0, 76.0, 60.0),
            grp(CaptionedGroupId::Pane, 76.0, 76.0, 60.0),
        ];

        let fit = super::fit_captioned_toolbar_groups(&super::CaptionedToolbarFitInput {
            avail_width_pt: 900.0,
            compact_mode: false,
            include_trailing_utility: true,
            group_sep_w_pt: 12.0,
            more_btn_w_pt: 36.0,
            search_field_w_pt: f32::INFINITY,
            search_icon_w_pt: 116.0,
            split_w_pt: 0.0,
            utility_gap_pt: 4.0,
            groups: &groups,
        });

        assert!(fit.show_more_button);
        assert!(fit.used_width_pt <= 900.5, "used width {} exceeded 900 pt", fit.used_width_pt);
        // High-frequency groups must stay visible rather than being dumped into More together.
        assert_ne!(fit.modes[0], GroupDisplayMode::InMoreMenu, "File should remain visible at 900 pt");
        assert_ne!(fit.modes[1], GroupDisplayMode::InMoreMenu, "Sheet should remain visible at 900 pt");
        assert_ne!(fit.modes[3], GroupDisplayMode::InMoreMenu, "Clipboard should remain visible at 900 pt");
        assert_ne!(fit.modes[9], GroupDisplayMode::InMoreMenu, "Export should remain visible at 900 pt");
        // Lowest-priority Pane should be moved into More before high-frequency groups.
        assert_eq!(fit.modes[10], GroupDisplayMode::InMoreMenu, "Pane should overflow first");
        // Should utilize most of the available ribbon width instead of leaving a ~40% void.
        assert!(fit.used_width_pt >= 760.0, "ribbon left too much empty space: used {} / 900 pt", fit.used_width_pt);
    }
}
