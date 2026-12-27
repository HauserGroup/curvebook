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

/// Spatial landmark zone of a captioned toolbar group (`DP2.2`, `V4.8`, `V7.7`, `R36.2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolbarZone {
    /// Pinned leading global landmarks (`Home`, `File`, `Undo`, `Clipboard`).
    LeftGlobal,
    /// Single bounded per-sheet contextual middle zone (`Sheet`, `Analysis`, `Interpret`,
    /// `Change`, `Data`, `Arrange`, `Draw`, `Write`, `Text`, `Import`).
    MiddleContextual,
    /// Pinned trailing global landmarks (`Export`, `Pane`, `Help`/`Search`).
    RightGlobal,
}

/// Stable identity of a captioned group in the Tier-2 toolbar band (`R31.3`, `R36.2`).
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
    /// Spatial landmark zone that owns this toolbar group (`V4.8`, `V7.7`, `R36.2`).
    #[must_use]
    pub const fn zone(self) -> ToolbarZone {
        match self {
            Self::File | Self::Undo | Self::Clipboard => ToolbarZone::LeftGlobal,
            Self::Sheet
            | Self::Analysis
            | Self::Interpret
            | Self::Change
            | Self::Data
            | Self::Arrange
            | Self::Draw
            | Self::Write
            | Self::Text
            | Self::Import => ToolbarZone::MiddleContextual,
            Self::Export | Self::Print | Self::Pane | Self::Help => ToolbarZone::RightGlobal,
        }
    }

    /// Flexoki landmark ink for a collapsed group picker (`docs/design-language.md` V2.2, §8):
    /// 4 workflow landmark tones (`Cyan` create/import, `Purple` analysis/interpret, `Orange` change,
    /// `Blue` export), everything else `Neutral`.
    #[must_use]
    pub const fn ink(self) -> super::icons::ToolbarIconInk {
        use super::icons::ToolbarIconInk as Ink;
        match self {
            Self::File | Self::Sheet | Self::Import => Ink::Cyan,
            Self::Analysis | Self::Interpret => Ink::Purple,
            Self::Change => Ink::Orange,
            Self::Export => Ink::Blue,
            Self::Print
            | Self::Clipboard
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

    /// Whole-group collapse priority (`DP2.2`, `V4.8`, `V7.7`, `R36.2`):
    ///
    /// Middle contextual groups collapse and spill into `More ▾` FIRST so pinned outer landmarks
    /// (`LeftGlobal`: `File`/`Undo`/`Clipboard`; `RightGlobal`: `Export`/`Pane`/`Help`) preserve
    /// their 2D coordinates across sheet switches and narrow resizes:
    /// - `MiddleContextual`: `Text -> Write -> Arrange -> Draw -> Import -> Sheet -> Data / Interpret`
    /// - `RightGlobal`: `Help -> Pane -> Print -> Export`
    /// - `LeftGlobal`: `Clipboard -> File`
    ///
    /// Returns `None` for groups that NEVER collapse into `More ▾` (`Undo`, `Analysis`, `Change`).
    #[must_use]
    pub const fn collapse_priority(self) -> Option<u8> {
        match self {
            // MiddleContextual first (preserves pinned outer landmark coordinates)
            Self::Text => Some(0),
            Self::Write => Some(1),
            Self::Arrange => Some(2),
            Self::Draw => Some(3),
            Self::Import => Some(4),
            Self::Sheet => Some(5),
            Self::Data | Self::Interpret => Some(6),
            // RightGlobal only after MiddleContextual is exhausted
            Self::Help => Some(10),
            Self::Pane => Some(11),
            Self::Print => Some(12),
            Self::Export => Some(13),
            // LeftGlobal last
            Self::Clipboard => Some(20),
            Self::File => Some(21),
            // Uncollapsible anchors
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
    /// True when this group carries at least one `PrimaryLabelled` item or primary anchor so
    /// `PrimaryLabelOnly` should be preserved even when the caption already covers the button width.
    pub has_primary_labels: bool,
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

/// Inputs to [`fit_captioned_toolbar_groups`] (`R31.3`, `R36.2`).
#[derive(Clone, Copy, Debug)]
pub struct CaptionedToolbarFitInput<'a> {
    pub avail_width_pt: f32,
    pub compact_mode: bool,
    /// When `true` (viewport narrower than the full-anchor desktop tier), outer collapsible
    /// landmarks (`File`, `Clipboard`, `Export`) start in `IconOnly` uniformly across every sheet
    /// kind so switching sheets never shifts outer landmark coordinates at laptop widths (`1024 pt`).
    pub compact_outer_anchors: bool,
    /// When `true` (viewport narrower than `wide_desktop_breakpoint_w`, e.g. `1280 pt` laptop),
    /// right-pinned global labels (`Export`) start in `IconOnly` uniformly across every sheet kind
    /// so `MiddleContextual` keeps full laptop room without shifting `RightGlobal` landmarks.
    pub compact_right_labels: bool,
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
    for target_mode in [GroupDisplayMode::IconOnly, GroupDisplayMode::PrimaryLabelOnly, GroupDisplayMode::FullLabelled] {
        for &keep_idx in collapse_seq.iter().rev() {
            let prev = modes[keep_idx];
            if prev == GroupDisplayMode::InMoreMenu || prev == target_mode {
                continue;
            }
            if target_mode == GroupDisplayMode::PrimaryLabelOnly && !input.groups[keep_idx].has_primary_labels {
                continue;
            }
            modes[keep_idx] = target_mode;
            if measure_captioned_band(input, modes, true, search, true) > avail + 0.5 {
                modes[keep_idx] = prev;
            }
        }
    }
}

fn sorted_collapsible_indices(groups: &[CaptionedGroupSpec], middle_only: Option<bool>) -> Vec<usize> {
    let mut indices: Vec<(u8, usize)> = groups
        .iter()
        .enumerate()
        .filter_map(|(idx, spec)| {
            let is_mid = spec.id.zone() == ToolbarZone::MiddleContextual;
            if middle_only.is_some_and(|want| want != is_mid) {
                return None;
            }
            spec.id.collapse_priority().map(|prio| (prio, idx))
        })
        .collect();
    indices.sort_by_key(|&(prio, idx)| (prio, idx));
    indices.into_iter().map(|(_, idx)| idx).collect()
}

fn try_reexpand_analysis_anchor(
    input: &CaptionedToolbarFitInput<'_>,
    modes: &mut [GroupDisplayMode],
    show_more: bool,
    search: SearchVisibility,
    avail: f32,
) {
    for (idx, spec) in input.groups.iter().enumerate() {
        if spec.id == CaptionedGroupId::Analysis && modes[idx] != GroupDisplayMode::FullLabelled {
            let prev = modes[idx];
            modes[idx] = GroupDisplayMode::FullLabelled;
            if measure_captioned_band(input, modes, show_more, search, true) > avail + 0.5 {
                modes[idx] = prev;
            }
        }
    }
}

fn fit_compact_toolbar_groups(input: &CaptionedToolbarFitInput<'_>, collapse_seq: &[usize], avail: f32) -> CaptionedToolbarFit {
    let mut modes = vec![GroupDisplayMode::CompactDropdown; input.groups.len()];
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
    for &idx in collapse_seq {
        modes[idx] = GroupDisplayMode::InMoreMenu;
        show_more = true;
        let w = measure_captioned_band(input, &modes, show_more, search, true);
        if w <= avail + 0.5 {
            return CaptionedToolbarFit { modes, compact_mode: true, show_more_button: show_more, search, split_toggle: true, used_width_pt: w };
        }
    }
    for (idx, spec) in input.groups.iter().enumerate() {
        if !spec.id.is_collapsible() {
            modes[idx] = GroupDisplayMode::CompactIconDropdown;
        }
    }
    finalize_captioned_narrow_fit(input, modes, true, show_more, search, avail)
}

struct ZoneCollapseState<'a> {
    modes: &'a mut [GroupDisplayMode],
    show_more: &'a mut bool,
    search: SearchVisibility,
    avail: f32,
    reexpand_analysis: bool,
}

fn try_collapse_and_spill_zone(input: &CaptionedToolbarFitInput<'_>, zone_seq: &[usize], st: &mut ZoneCollapseState<'_>) -> Option<f32> {
    if zone_seq.is_empty() {
        return None;
    }
    for &idx in zone_seq {
        if input.groups[idx].collapsed_dropdown_w_pt < input.groups[idx].icon_only_w_pt || zone_seq.len() <= 1 {
            st.modes[idx] = GroupDisplayMode::CollapsedDropdown;
            let w = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
            if w <= st.avail + 0.5 {
                return Some(w);
            }
        }
    }
    for &idx in zone_seq {
        st.modes[idx] = GroupDisplayMode::InMoreMenu;
        *st.show_more = true;
        let w = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
        if w <= st.avail + 0.5 {
            reexpand_visible_collapsible_groups(input, zone_seq, st.modes, st.search, st.avail);
            if st.reexpand_analysis {
                try_reexpand_analysis_anchor(input, st.modes, *st.show_more, st.search, st.avail);
            }
            return Some(measure_captioned_band(input, st.modes, *st.show_more, st.search, true));
        }
    }
    None
}

fn try_fit_collapsible_zone(input: &CaptionedToolbarFitInput<'_>, zone_seq: &[usize], st: &mut ZoneCollapseState<'_>) -> Option<f32> {
    if zone_seq.is_empty() {
        return None;
    }
    for &idx in zone_seq {
        st.modes[idx] = GroupDisplayMode::IconOnly;
    }
    let w_icon = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
    if w_icon <= st.avail + 0.5 {
        if st.reexpand_analysis {
            try_reexpand_analysis_anchor(input, st.modes, *st.show_more, st.search, st.avail);
            return Some(measure_captioned_band(input, st.modes, *st.show_more, st.search, true));
        }
        return Some(w_icon);
    }
    try_collapse_and_spill_zone(input, zone_seq, st)
}

fn try_fit_middle_uncollapsible(input: &CaptionedToolbarFitInput<'_>, st: &mut ZoneCollapseState<'_>) -> Option<f32> {
    let steps: [fn(CaptionedGroupId) -> Option<GroupDisplayMode>; 3] = [
        |id| (id.zone() == ToolbarZone::MiddleContextual && !id.is_collapsible()).then_some(GroupDisplayMode::PrimaryLabelOnly),
        |id| {
            (id.zone() == ToolbarZone::MiddleContextual && !id.is_collapsible() && id != CaptionedGroupId::Analysis)
                .then_some(GroupDisplayMode::IconOnly)
        },
        |id| (id == CaptionedGroupId::Analysis).then_some(GroupDisplayMode::IconOnly),
    ];
    for step in steps {
        for (idx, spec) in input.groups.iter().enumerate() {
            if let Some(next_mode) = step(spec.id) {
                st.modes[idx] = next_mode;
            }
        }
        let w = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
        if w <= st.avail + 0.5 {
            return Some(w);
        }
    }
    None
}

fn try_fit_middle_zone(input: &CaptionedToolbarFitInput<'_>, middle_seq: &[usize], st: &mut ZoneCollapseState<'_>) -> Option<f32> {
    // Stage 1a (`V7.7`, `V8.6`, `R36.3`): shed secondary labels first across MiddleContextual
    // (preserving primary domain labels such as `Analyze`, `Parameters`, `Interpret`, `Graph Type`,
    // `Format Axes`, `Palette`, `Pairwise`, `Transform`, `Convert`, `Exclude`, `Import`).
    let mut any_primary_labelled = false;
    for &idx in middle_seq {
        let spec = &input.groups[idx];
        if spec.has_primary_labels {
            st.modes[idx] = GroupDisplayMode::PrimaryLabelOnly;
            any_primary_labelled = true;
        } else {
            st.modes[idx] = GroupDisplayMode::IconOnly;
        }
        let w = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
        if w <= st.avail + 0.5 {
            return Some(w);
        }
    }
    for (idx, spec) in input.groups.iter().enumerate() {
        if spec.id.zone() == ToolbarZone::MiddleContextual && !spec.id.is_collapsible() {
            if spec.has_primary_labels {
                st.modes[idx] = GroupDisplayMode::PrimaryLabelOnly;
                any_primary_labelled = true;
            } else if spec.primary_only_w_pt < spec.full_labelled_w_pt - 0.5 {
                st.modes[idx] = GroupDisplayMode::PrimaryLabelOnly;
            }
        }
    }
    if any_primary_labelled {
        let w_primary = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
        if w_primary <= st.avail + 0.5 {
            return Some(w_primary);
        }
        // Collapse low-priority utility middle groups (`Text`, `Sheet`, plus `Write` only on wide
        // `>= 1440 pt` viewports such as German `2×` label expansion) to `CollapsedDropdown` before
        // stripping primary domain labels (`Analyze`, `Parameters`, `Interpret`, `Graph Type`,
        // `Format Axes`, `Palette`, `Pairwise`, `Convert`, `Exclude`), keeping `Write` expanded at `1280 pt`.
        let mut collapsed_try = Vec::new();
        let candidates: &[CaptionedGroupId] = if st.avail >= 1320.0 {
            &[CaptionedGroupId::Text, CaptionedGroupId::Sheet, CaptionedGroupId::Write]
        } else {
            &[CaptionedGroupId::Text, CaptionedGroupId::Sheet]
        };
        for &target_id in candidates {
            if let Some(&g_idx) = middle_seq.iter().find(|&&idx| input.groups[idx].id == target_id)
                && input.groups[g_idx].collapsed_dropdown_w_pt < input.groups[g_idx].width_for(st.modes[g_idx])
            {
                collapsed_try.push((g_idx, st.modes[g_idx]));
                st.modes[g_idx] = GroupDisplayMode::CollapsedDropdown;
                let w_collapsed = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
                if w_collapsed <= st.avail + 0.5 {
                    return Some(w_collapsed);
                }
            }
        }
        for (g_idx, prev) in collapsed_try {
            st.modes[g_idx] = prev;
        }
    }

    // Stage 1b: drop collapsible middle groups to IconOnly (only when IconOnly actually saves width).
    for &idx in middle_seq {
        let spec = &input.groups[idx];
        if st.modes[idx] != GroupDisplayMode::IconOnly && spec.icon_only_w_pt + 0.5 < spec.width_for(st.modes[idx]) {
            st.modes[idx] = GroupDisplayMode::IconOnly;
            let w = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
            if w <= st.avail + 0.5 {
                try_reexpand_analysis_anchor(input, st.modes, *st.show_more, st.search, st.avail);
                return Some(measure_captioned_band(input, st.modes, *st.show_more, st.search, true));
            }
        }
    }
    if !middle_seq.is_empty() {
        let w_icon = measure_captioned_band(input, st.modes, *st.show_more, st.search, true);
        if w_icon <= st.avail + 0.5 {
            try_reexpand_analysis_anchor(input, st.modes, *st.show_more, st.search, st.avail);
            return Some(measure_captioned_band(input, st.modes, *st.show_more, st.search, true));
        }
    }
    if let Some(w) = try_fit_middle_uncollapsible(input, st) {
        return Some(w);
    }
    let (secondary, core): (Vec<usize>, Vec<usize>) =
        middle_seq.iter().copied().partition(|&idx| !matches!(input.groups[idx].id, CaptionedGroupId::Data | CaptionedGroupId::Interpret));
    try_collapse_and_spill_zone(input, &secondary, st).or_else(|| try_collapse_and_spill_zone(input, &core, st))
}

/// Deterministic three-zone overflow solver for the captioned-group toolbar band
/// (`R31.3`, `R36.2`, `V4.8`, `V7.7`, `V8.6`):
///
/// 1. Compact mode (`viewport_h < 560 pt` or `compact_toolbar` pref): single-row chevron-marked
///    group dropdowns; shrinks `Search` field to icon, then merges `MiddleContextual` groups into
///    `More ▾` first before touching outer landmarks (`RightGlobal` / `LeftGlobal`).
/// 2. Standard mode:
///    - Stage 0: full two-row groups across all three zones (`Search` capsule first, then icon).
///    - Stage 1 (`MiddleContextual` absorbs width first so `LeftGlobal` and `RightGlobal` landmarks
///      stay spatially invariant): all middle groups degrade to `IconOnly` first (preserving primary
///      domain buttons like `Analysis` and `Data`), then secondary middle groups (`Text -> Write ->
///      Arrange -> Draw -> Import -> Sheet`) degrade `CollapsedDropdown -> InMoreMenu`, followed by
///      core domain collapsible groups (`Data`, `Interpret`).
///    - Stage 2 (outer zones degrade only after `MiddleContextual` is minimized): outer collapsible
///      groups (`Help -> Pane -> Print -> Export -> Clipboard -> File`) degrade `IconOnly ->
///      CollapsedDropdown -> InMoreMenu`, with a sub-640pt safeguard so the band never wraps (`D18`).
#[must_use]
pub fn fit_captioned_toolbar_groups(input: &CaptionedToolbarFitInput<'_>) -> CaptionedToolbarFit {
    let avail = if input.avail_width_pt.is_finite() { input.avail_width_pt.max(0.0) } else { 0.0 };
    let n = input.groups.len();
    let initial_search = if input.include_trailing_utility { SearchVisibility::Field } else { SearchVisibility::Hidden };

    let middle_seq = sorted_collapsible_indices(input.groups, Some(true));
    let outer_seq = sorted_collapsible_indices(input.groups, Some(false));
    let collapse_seq = sorted_collapsible_indices(input.groups, None);

    if input.compact_mode {
        return fit_compact_toolbar_groups(input, &collapse_seq, avail);
    }

    let mut modes = vec![GroupDisplayMode::FullLabelled; n];
    if input.compact_outer_anchors {
        for &idx in &outer_seq {
            modes[idx] = GroupDisplayMode::IconOnly;
        }
    } else if input.compact_right_labels {
        for &idx in &outer_seq {
            if input.groups[idx].id.zone() == ToolbarZone::RightGlobal {
                modes[idx] = GroupDisplayMode::IconOnly;
            }
        }
    }
    let w_full = measure_captioned_band(input, &modes, false, initial_search, true);
    if w_full <= avail + 0.5 {
        return CaptionedToolbarFit {
            modes,
            compact_mode: false,
            show_more_button: false,
            search: initial_search,
            split_toggle: true,
            used_width_pt: w_full,
        };
    }

    let search = if input.include_trailing_utility { SearchVisibility::Icon } else { SearchVisibility::Hidden };
    if input.include_trailing_utility {
        let w_search_icon = measure_captioned_band(input, &modes, false, search, true);
        if w_search_icon <= avail + 0.5 {
            return CaptionedToolbarFit {
                modes,
                compact_mode: false,
                show_more_button: false,
                search,
                split_toggle: true,
                used_width_pt: w_search_icon,
            };
        }
    }

    let mut show_more = false;
    {
        let mut st = ZoneCollapseState { modes: &mut modes, show_more: &mut show_more, search, avail, reexpand_analysis: true };
        if let Some(used_width_pt) = try_fit_middle_zone(input, &middle_seq, &mut st).or_else(|| try_fit_collapsible_zone(input, &outer_seq, &mut st))
        {
            return CaptionedToolbarFit { modes, compact_mode: false, show_more_button: show_more, search, split_toggle: true, used_width_pt };
        }
    }

    for (idx, spec) in input.groups.iter().enumerate() {
        if !spec.id.is_collapsible() {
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
            has_primary_labels: false,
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
                has_primary_labels: false,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Change,
                full_labelled_w_pt: 280.0,
                icon_only_w_pt: 140.0,
                primary_only_w_pt: 140.0,
                collapsed_dropdown_w_pt: 74.0,
                compact_dropdown_w_pt: 74.0,
                compact_icon_dropdown_w_pt: 36.0,
                has_primary_labels: false,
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
            compact_outer_anchors: false,
            compact_right_labels: false,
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
    fn captioned_toolbar_fit_collapses_middle_zone_before_outer_landmarks() {
        use super::{GroupDisplayMode, SearchVisibility};

        let groups = sample_captioned_groups();

        let wide = run_sample_captioned_fit(&groups, 1800.0, false);
        assert!(!wide.show_more_button);
        assert_eq!(wide.search, SearchVisibility::Field);
        assert!(wide.modes.iter().all(|&m| m == GroupDisplayMode::FullLabelled));

        // Moderate width: MiddleContextual collapsible groups (Sheet=1, Draw=6, Write=7) drop to
        // IconOnly / CollapsedDropdown first while LeftGlobal (File=0, Undo=2, Clipboard=3) and
        // RightGlobal (Export=8, Print=9, Help=10) remain FullLabelled so outer landmarks never shift.
        let middle_icon = run_sample_captioned_fit(&groups, 1460.0, false);
        assert!(!middle_icon.show_more_button);
        assert_eq!(
            (middle_icon.modes[0], middle_icon.modes[2], middle_icon.modes[3]),
            (GroupDisplayMode::FullLabelled, GroupDisplayMode::FullLabelled, GroupDisplayMode::FullLabelled)
        );
        assert_eq!(
            (middle_icon.modes[8], middle_icon.modes[9], middle_icon.modes[10]),
            (GroupDisplayMode::FullLabelled, GroupDisplayMode::FullLabelled, GroupDisplayMode::FullLabelled)
        );
        assert_eq!(
            (middle_icon.modes[1], middle_icon.modes[6], middle_icon.modes[7]),
            (GroupDisplayMode::IconOnly, GroupDisplayMode::IconOnly, GroupDisplayMode::IconOnly)
        );

        // Tighter width: after MiddleContextual drops to IconOnly, Write (7) -> Draw (6) -> Sheet (1)
        // collapse into CollapsedDropdown while outer landmarks stay FullLabelled and uncollapsible anchors stay expanded.
        let collapsed_mid = run_sample_captioned_fit(&groups, 1210.0, false);
        assert!(!collapsed_mid.show_more_button);
        assert_eq!(collapsed_mid.modes[7], GroupDisplayMode::CollapsedDropdown);
        assert_eq!(collapsed_mid.modes[0], GroupDisplayMode::FullLabelled);
        assert_eq!(collapsed_mid.modes[8], GroupDisplayMode::FullLabelled);
        assert_eq!(collapsed_mid.modes[10], GroupDisplayMode::FullLabelled);
        assert_ne!(collapsed_mid.modes[2], GroupDisplayMode::CollapsedDropdown);
        assert_ne!(collapsed_mid.modes[4], GroupDisplayMode::CollapsedDropdown);
        assert_ne!(collapsed_mid.modes[5], GroupDisplayMode::CollapsedDropdown);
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
                has_primary_labels: false,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Undo,
                full_labelled_w_pt: 40.0,
                icon_only_w_pt: 40.0,
                primary_only_w_pt: 40.0,
                collapsed_dropdown_w_pt: 40.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
                has_primary_labels: false,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Clipboard,
                full_labelled_w_pt: 100.0,
                icon_only_w_pt: 76.0,
                primary_only_w_pt: 76.0,
                collapsed_dropdown_w_pt: 60.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
                has_primary_labels: false,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Analysis,
                full_labelled_w_pt: 180.0,
                icon_only_w_pt: 116.0,
                primary_only_w_pt: 180.0,
                collapsed_dropdown_w_pt: 56.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
                has_primary_labels: true,
            },
            CaptionedGroupSpec {
                id: CaptionedGroupId::Change,
                full_labelled_w_pt: 156.0,
                icon_only_w_pt: 156.0,
                primary_only_w_pt: 156.0,
                collapsed_dropdown_w_pt: 54.0,
                compact_dropdown_w_pt: 36.0,
                compact_icon_dropdown_w_pt: 36.0,
                has_primary_labels: false,
            },
        ];
        let fit_at = |avail: f32| {
            super::fit_captioned_toolbar_groups(&super::CaptionedToolbarFitInput {
                avail_width_pt: avail,
                compact_mode: false,
                compact_outer_anchors: false,
                compact_right_labels: false,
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

        // Medium: MiddleContextual (`Analysis`) shrinks to IconOnly first (saving 64 pt -> 688 pt)
        // so LeftGlobal landmarks (`File`, `Undo`, `Clipboard`) keep fixed FullLabelled coordinates.
        let mid_shrunk = fit_at(700.0);
        assert_eq!(mid_shrunk.modes[0], GroupDisplayMode::FullLabelled);
        assert_eq!(mid_shrunk.modes[2], GroupDisplayMode::FullLabelled);
        assert_eq!(mid_shrunk.modes[3], GroupDisplayMode::IconOnly);
        assert!(!mid_shrunk.show_more_button);

        // Narrower: once MiddleContextual is minimized, LeftGlobal anchors (`File`, `Clipboard`)
        // drop to IconOnly (and `Analysis` re-expands if spare room remains).
        let outer_icon = fit_at(630.0);
        assert_eq!(outer_icon.modes[0], GroupDisplayMode::IconOnly);
        assert_eq!(outer_icon.modes[2], GroupDisplayMode::IconOnly);
        assert!(!outer_icon.show_more_button);
        assert!(outer_icon.used_width_pt <= 630.5);

        // Narrow: outer landmarks spill into More while keeping uncollapsible anchors visible.
        let narrow = fit_at(540.0);
        assert!(narrow.show_more_button);
        assert!(narrow.used_width_pt <= 540.5);

        // Ultra-narrow: Analysis stays IconOnly so the band never overflows (`D18`).
        let ultra = fit_at(480.0);
        assert!(ultra.show_more_button);
        assert_eq!(ultra.modes[3], GroupDisplayMode::IconOnly);
        assert!(ultra.used_width_pt <= 480.5);
    }

    #[test]
    fn captioned_toolbar_fit_spills_middle_zone_before_outer_landmarks_at_900pt() {
        use super::{CaptionedGroupId, CaptionedGroupSpec, GroupDisplayMode};

        // Mirrors a narrow graph ribbon where MiddleContextual groups (`Text`, `Write`, `Draw`,
        // `Sheet`) must collapse and spill into `More ▾` FIRST while pinned LeftGlobal (`File`,
        // `Undo`, `Clipboard`) and RightGlobal (`Export`, `Pane`) stay visible and unshifted.
        let grp = |id: CaptionedGroupId, full: f32, icon: f32, collapsed: f32| CaptionedGroupSpec {
            id,
            full_labelled_w_pt: full,
            icon_only_w_pt: icon,
            primary_only_w_pt: if id == CaptionedGroupId::Analysis { full } else { icon },
            collapsed_dropdown_w_pt: collapsed,
            compact_dropdown_w_pt: 36.0,
            compact_icon_dropdown_w_pt: 36.0,
            has_primary_labels: id == CaptionedGroupId::Analysis,
        };
        let groups = [
            grp(CaptionedGroupId::File, 140.0, 100.0, 56.0),
            grp(CaptionedGroupId::Undo, 40.0, 40.0, 40.0),
            grp(CaptionedGroupId::Clipboard, 100.0, 76.0, 68.0),
            grp(CaptionedGroupId::Sheet, 116.0, 116.0, 48.0),
            grp(CaptionedGroupId::Analysis, 100.0, 76.0, 60.0),
            grp(CaptionedGroupId::Change, 116.0, 116.0, 60.0),
            grp(CaptionedGroupId::Draw, 44.0, 44.0, 44.0),
            grp(CaptionedGroupId::Write, 76.0, 76.0, 56.0),
            grp(CaptionedGroupId::Text, 116.0, 116.0, 48.0),
            grp(CaptionedGroupId::Export, 76.0, 76.0, 60.0),
            grp(CaptionedGroupId::Pane, 76.0, 76.0, 60.0),
        ];

        let fit = super::fit_captioned_toolbar_groups(&super::CaptionedToolbarFitInput {
            avail_width_pt: 956.0,
            compact_mode: false,
            compact_outer_anchors: false,
            compact_right_labels: false,
            include_trailing_utility: true,
            group_sep_w_pt: 12.0,
            more_btn_w_pt: 44.0,
            search_field_w_pt: f32::INFINITY,
            search_icon_w_pt: 116.0,
            split_w_pt: 0.0,
            utility_gap_pt: 4.0,
            groups: &groups,
        });

        assert!(fit.show_more_button);
        assert!(fit.used_width_pt <= 956.5, "used width {} exceeded 956 pt", fit.used_width_pt);
        // Pinned LeftGlobal and RightGlobal landmarks stay FullLabelled while MiddleContextual spills.
        assert_eq!(fit.modes[0], GroupDisplayMode::FullLabelled, "LeftGlobal File must stay FullLabelled");
        assert_eq!(fit.modes[1], GroupDisplayMode::FullLabelled, "LeftGlobal Undo must stay FullLabelled");
        assert_eq!(fit.modes[2], GroupDisplayMode::FullLabelled, "LeftGlobal Clipboard must stay FullLabelled");
        assert_eq!(fit.modes[9], GroupDisplayMode::FullLabelled, "RightGlobal Export must stay FullLabelled");
        assert_eq!(fit.modes[10], GroupDisplayMode::FullLabelled, "RightGlobal Pane must stay FullLabelled");
        // Lowest-priority MiddleContextual groups spill into More first while Sheet stays CollapsedDropdown.
        assert_eq!(fit.modes[8], GroupDisplayMode::InMoreMenu, "Text should overflow first");
        assert_eq!(fit.modes[7], GroupDisplayMode::InMoreMenu, "Write should overflow second");
        assert_eq!(fit.modes[3], GroupDisplayMode::CollapsedDropdown, "Sheet should stay visible as a collapsed picker");
        assert!(fit.used_width_pt >= 860.0, "ribbon left too much empty space: used {} / 956 pt", fit.used_width_pt);
    }
}
