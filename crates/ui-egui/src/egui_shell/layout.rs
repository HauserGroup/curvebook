//! Responsive `egui_shell` layout solver, viewport tiers, and canonical `1.0x` geometry metrics
//! (`docs/planning/gui-layout-spec.md` §2.3, §9.1, & §10).

use curvebook_math::SafeClamp;
use serde::{Deserialize, Serialize};

/// Canonical identifier for a dockable workspace side pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidePaneId {
    Navigator,
    Family,
    Inspector,
}

/// Logical edge where a workspace side pane docks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneEdge {
    Leading,
    LeadingNested,
    Trailing,
}

/// Declarative geometry, collapse, and persistence specification for one workspace side pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidePaneSpec {
    pub id: SidePaneId,
    pub edge: PaneEdge,
    pub default_w_pt: f32,
    pub min_w_pt: f32,
    pub max_w_pt: f32,
    pub collapse_breakpoint_w_pt: Option<f32>,
    pub closable: bool,
    pub collapsible_to_rail: bool,
    pub default_open: bool,
    pub default_collapsed_rail: bool,
}

/// Single source of truth for workspace side-pane geometry, collapse breakpoints, and defaults.
pub const SIDE_PANES: &[SidePaneSpec] = &[
    SidePaneSpec {
        id: SidePaneId::Navigator,
        edge: PaneEdge::Leading,
        default_w_pt: 256.0,
        min_w_pt: 180.0,
        max_w_pt: 380.0,
        collapse_breakpoint_w_pt: Some(760.0),
        closable: true,
        collapsible_to_rail: true,
        default_open: true,
        default_collapsed_rail: false,
    },
    SidePaneSpec {
        id: SidePaneId::Family,
        edge: PaneEdge::LeadingNested,
        default_w_pt: 0.0,
        min_w_pt: 0.0,
        max_w_pt: 0.0,
        collapse_breakpoint_w_pt: None,
        closable: true,
        collapsible_to_rail: false,
        default_open: true,
        default_collapsed_rail: false,
    },
    SidePaneSpec {
        id: SidePaneId::Inspector,
        edge: PaneEdge::Trailing,
        default_w_pt: 280.0,
        min_w_pt: 220.0,
        max_w_pt: 420.0,
        collapse_breakpoint_w_pt: Some(960.0),
        closable: true,
        collapsible_to_rail: true,
        default_open: true,
        default_collapsed_rail: true,
    },
];

/// Look up the canonical [`SidePaneSpec`] for `id`.
#[must_use]
pub const fn pane_spec(id: SidePaneId) -> &'static SidePaneSpec {
    match id {
        SidePaneId::Navigator => &SIDE_PANES[0],
        SidePaneId::Family => &SIDE_PANES[1],
        SidePaneId::Inspector => &SIDE_PANES[2],
    }
}

impl SidePaneSpec {
    /// Clamp `width_pt` to this pane's `[min_w_pt, max_w_pt]` bounds.
    #[must_use]
    pub fn clamp_width(self, width_pt: f32) -> f32 {
        width_pt.clamp_or_lo(self.min_w_pt, self.max_w_pt)
    }

    /// Clamp `width_pt` to `[min_w_pt, max_w_pt.min(max_cap_pt.max(min_w_pt))]`.
    #[must_use]
    pub fn clamp_width_with_cap(self, width_pt: f32, max_cap_pt: f32) -> f32 {
        let hi = self.max_w_pt.min(max_cap_pt.max(self.min_w_pt));
        width_pt.clamp_or_lo(self.min_w_pt, hi)
    }

    /// Clamp a persisted width to canonical bounds, quantize to `0.1 pt`, and clear near-default values.
    #[must_use]
    pub fn normalize_width_opt(self, width_opt: Option<f32>) -> Option<f32> {
        let raw = width_opt?;
        if !raw.is_finite() || raw <= 0.0 {
            return None;
        }
        let clamped = (self.clamp_width(raw) * 10.0).round() / 10.0;
        if (clamped - self.default_w_pt).abs() < 0.05 { None } else { Some(clamped) }
    }
}

/// Canonical `1.0x` logical-point geometry, spacing, typography, radius, and motion tokens
/// (`docs/planning/gui-layout-spec.md` §9.1 & §10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutMetrics {
    pub app_bar_h: f32,
    pub top_strip_h: f32,
    pub macos_traffic_lights_inset_w: f32,
    pub card_margin: f32,
    pub action_strip_h: f32,
    pub compact_action_strip_h: f32,
    pub compact_toolbar_max_h_pt: f32,
    pub action_strip_label_line_h: f32,
    pub panel_header_h: f32,
    pub status_bar_h: f32,
    pub navigator_default_w: f32,
    pub navigator_min_w: f32,
    pub navigator_max_w: f32,
    pub navigator_collapse_breakpoint_w: f32,
    pub inspector_default_w: f32,
    pub inspector_min_w: f32,
    pub inspector_max_w: f32,
    pub inspector_collapse_breakpoint_w: f32,
    pub dock_collapsed_rail_w: f32,
    pub splitter_visual_w: f32,
    pub splitter_hit_slop_w: f32,
    pub center_stage_min_w: f32,
    pub split_center_preferred_w: f32,
    pub split_vertical_breakpoint_w: f32,
    pub split_vertical_min_h: f32,
    pub grid_row_h: f32,
    pub grid_header_tier_heights: [f32; 2],
    pub min_hit_target_pt: f32,
    pub min_toolbar_target_pt: f32,
    pub scroll_bar_thickness: f32,
    pub scroll_bar_hover_thickness: f32,
    pub font_ui_body_pt: f32,
    pub font_ui_small_pt: f32,
    pub font_grid_numeral_pt: f32,
    pub font_ui_section_pt: f32,
    pub font_ui_title_pt: f32,
    pub font_ui_display_pt: f32,
    pub line_height_ui_small_pt: f32,
    pub line_height_ui_body_pt: f32,
    pub line_height_ui_section_pt: f32,
    pub line_height_ui_title_pt: f32,
    pub line_height_ui_display_pt: f32,
    pub space_xxs: f32,
    pub space_xs: f32,
    pub space_sm: f32,
    pub space_md: f32,
    pub space_lg: f32,
    pub space_xl: f32,
    pub space_xxl: f32,
    pub radius_sm: u8,
    pub radius_md: u8,
    pub radius_lg: u8,
    pub stroke_thin_pt: f32,
    pub stroke_focus_pt: f32,
    pub max_motion_sec: f32,
    pub min_window_w_pt: f32,
    pub min_window_h_pt: f32,
    pub default_window_w_pt: f32,
    pub default_window_h_pt: f32,
    pub wide_desktop_breakpoint_w: f32,
}

impl LayoutMetrics {
    /// Canonical `1.0x` logical-point metrics from `docs/planning/gui-layout-spec.md` §9.1 & §10.
    pub const CANONICAL: Self = Self {
        app_bar_h: 28.0,
        top_strip_h: 38.0,
        macos_traffic_lights_inset_w: 78.0,
        card_margin: 4.0,
        action_strip_h: 106.0,
        compact_action_strip_h: 44.0,
        compact_toolbar_max_h_pt: 560.0,
        action_strip_label_line_h: 16.0,
        panel_header_h: 32.0,
        status_bar_h: 26.0,
        navigator_default_w: pane_spec(SidePaneId::Navigator).default_w_pt,
        navigator_min_w: pane_spec(SidePaneId::Navigator).min_w_pt,
        navigator_max_w: pane_spec(SidePaneId::Navigator).max_w_pt,
        navigator_collapse_breakpoint_w: match pane_spec(SidePaneId::Navigator).collapse_breakpoint_w_pt {
            Some(bp) => bp,
            None => 760.0,
        },
        inspector_default_w: pane_spec(SidePaneId::Inspector).default_w_pt,
        inspector_min_w: pane_spec(SidePaneId::Inspector).min_w_pt,
        inspector_max_w: pane_spec(SidePaneId::Inspector).max_w_pt,
        inspector_collapse_breakpoint_w: match pane_spec(SidePaneId::Inspector).collapse_breakpoint_w_pt {
            Some(bp) => bp,
            None => 960.0,
        },
        dock_collapsed_rail_w: 36.0,
        splitter_visual_w: 4.0,
        splitter_hit_slop_w: 8.0,
        center_stage_min_w: 360.0,
        split_center_preferred_w: 760.0,
        split_vertical_breakpoint_w: 720.0,
        split_vertical_min_h: 520.0,
        grid_row_h: 24.0,
        grid_header_tier_heights: [24.0, 24.0],
        min_hit_target_pt: 24.0,
        min_toolbar_target_pt: 28.0,
        scroll_bar_thickness: 6.0,
        scroll_bar_hover_thickness: 9.0,
        font_ui_body_pt: 13.0,
        font_ui_small_pt: 11.5,
        font_grid_numeral_pt: 13.0,
        font_ui_section_pt: 13.0,
        font_ui_title_pt: 15.0,
        font_ui_display_pt: 18.0,
        line_height_ui_small_pt: 16.0,
        line_height_ui_body_pt: 18.0,
        line_height_ui_section_pt: 18.0,
        line_height_ui_title_pt: 20.0,
        line_height_ui_display_pt: 24.0,
        space_xxs: 2.0,
        space_xs: 4.0,
        space_sm: 6.0,
        space_md: 8.0,
        space_lg: 12.0,
        space_xl: 16.0,
        space_xxl: 24.0,
        radius_sm: 3,
        radius_md: 6,
        radius_lg: 8,
        stroke_thin_pt: 1.0,
        stroke_focus_pt: 2.0,
        max_motion_sec: 0.15,
        min_window_w_pt: 640.0,
        min_window_h_pt: 420.0,
        default_window_w_pt: 1280.0,
        default_window_h_pt: 800.0,
        wide_desktop_breakpoint_w: 1440.0,
    };

    /// Return the canonical `1.0x` layout metrics.
    #[must_use]
    pub const fn canonical() -> Self {
        Self::CANONICAL
    }

    /// Square cell used by the toolbar grid (`36 pt`: `28 pt` min target + `8 pt` `space_md`; `R31.7`).
    #[must_use]
    pub const fn toolbar_cell_pt(self) -> f32 {
        self.min_toolbar_target_pt + self.space_md
    }

    /// Minimum width of a labelled two-row toolbar anchor button (`60 pt`; `R31.7`, `D17`).
    #[must_use]
    pub const fn toolbar_anchor_w_pt(self) -> f32 {
        self.toolbar_cell_pt() + self.space_xxl
    }

    /// Height of a labelled two-row toolbar anchor button (`76 pt`: two `36 pt` rows + `4 pt` gap; `R31.7`, `D17`).
    #[must_use]
    pub const fn toolbar_anchor_h_pt(self) -> f32 {
        self.toolbar_cell_pt() * 2.0 + self.space_xs
    }

    /// Upper icon-segment height inside a two-row toolbar anchor button (`48 pt`, leaving a `28 pt` label/dropdown half; `R31.7`, `V7.6`).
    #[must_use]
    pub const fn toolbar_anchor_icon_h_pt(self) -> f32 {
        self.toolbar_anchor_h_pt() - self.min_toolbar_target_pt
    }

    /// Shared caption lane above both rows of toolbar controls.
    #[must_use]
    pub const fn toolbar_caption_pt(self) -> f32 {
        self.action_strip_label_line_h + self.space_xxs
    }

    /// Snap a logical `pt` value to rounded device pixels under `scale_factor`.
    #[must_use]
    pub fn scaled_px(pt: f32, scale_factor: f32) -> f32 {
        let safe_pt = if pt.is_finite() && pt > 0.0 { pt } else { 0.0 };
        let safe_scale = if scale_factor.is_finite() { scale_factor.clamp_or_lo(0.5, 8.0) } else { 1.0 };
        (safe_pt * safe_scale).round()
    }

    /// Total top chrome height with in-window menu bar (`142 pt`: `28 pt` menu bar + `4 pt` margin + `106 pt` two-row band + `4 pt` margin).
    #[must_use]
    pub const fn top_chrome_height(self) -> f32 {
        self.app_bar_h + self.action_strip_h + self.card_margin * 2.0
    }

    /// Whether the toolbar band uses compact one-row mode for `viewport_h_pt` and `compact_pref` (`V4.8`).
    #[must_use]
    pub fn is_compact_toolbar(self, viewport_h_pt: f32, compact_pref: bool) -> bool {
        compact_pref || (viewport_h_pt.is_finite() && viewport_h_pt > 0.0 && viewport_h_pt < self.compact_toolbar_max_h_pt)
    }

    /// Total top chrome height conditioned on whether the host OS renders the menu bar (`R20.9`, `V3.7`, `V4.8`, `R29.12`, `R31.7`).
    ///
    /// - `host_draws_menu_bar == true` (macOS): `38 pt` merged top strip + `4 pt` margin + `106 pt` two-row band + `4 pt` margin = `152 pt`.
    /// - `host_draws_menu_bar == false` (Windows / Linux / `--in-window-menus`): `28 pt` in-window menu bar + `114 pt` toolbar band = `142 pt`.
    #[must_use]
    pub const fn top_chrome_height_for_host(self, host_draws_menu_bar: bool) -> f32 {
        self.top_chrome_height_for_mode(host_draws_menu_bar, false)
    }

    /// Total top chrome height conditioned on host menu bar ownership and toolbar density mode (`V3.7`, `V4.8`, `R31.7`).
    ///
    /// - Standard two-row mode: `152 pt` (macOS) / `142 pt` (Windows/Linux).
    /// - Compact one-row mode (`viewport_h_pt < 560 pt` or user preference): `90 pt` (macOS) / `80 pt` (Windows/Linux).
    #[must_use]
    pub const fn top_chrome_height_for_mode(self, host_draws_menu_bar: bool, compact_toolbar: bool) -> f32 {
        let card_h = if compact_toolbar { self.compact_action_strip_h } else { self.action_strip_h };
        let strip_outer = card_h + self.card_margin * 2.0;
        if host_draws_menu_bar { self.top_strip_h + strip_outer } else { self.app_bar_h + strip_outer }
    }

    /// Bottom status footer height (`26 pt`).
    #[must_use]
    pub const fn status_bar_height(self) -> f32 {
        self.status_bar_h
    }

    /// Combined 2-tier frozen column-grid header height (`48 pt` when subcolumns/roles exist; `24 pt` otherwise).
    #[must_use]
    pub const fn grid_header_total_height(self) -> f32 {
        self.grid_header_tier_heights[0] + self.grid_header_tier_heights[1]
    }

    /// Solve responsive dock collapse, splitter widths, and Center Stage budget (`gui-layout-spec.md` §2.3).
    #[must_use]
    pub fn solve_shell_layout(self, input: ShellLayoutInput) -> ResponsiveShellLayout {
        self.solve_split_shell_layout(input, false)
    }

    /// Solve responsive dock collapse and Split Comparison usable-width degradation (`760 pt` preferred /
    /// `720 pt` hard horizontal floor / `< 720 × 520 pt` compact single-pane flip; `gui-layout-spec.md` §2.3).
    #[must_use]
    pub fn solve_split_shell_layout(self, input: ShellLayoutInput, split_active: bool) -> ResponsiveShellLayout {
        self.solve_split_shell_layout_with_compact(input, split_active, false)
    }

    /// Solve responsive dock collapse, Split Comparison degradation, and toolbar density mode (`V4.8`).
    #[must_use]
    pub fn solve_split_shell_layout_with_compact(self, input: ShellLayoutInput, split_active: bool, compact_pref: bool) -> ResponsiveShellLayout {
        let w = sanitize_nonneg(input.viewport_w_pt);
        let h = sanitize_nonneg(input.viewport_h_pt);
        let compact_toolbar = self.is_compact_toolbar(h, compact_pref);
        let tier = if w >= self.wide_desktop_breakpoint_w {
            ViewportTier::WideDesktop
        } else if w >= self.inspector_collapse_breakpoint_w {
            ViewportTier::StandardLaptop
        } else if w >= self.min_window_w_pt {
            ViewportTier::CompactTablet
        } else {
            ViewportTier::NarrowHeadless
        };

        let tier1_target_h = if input.host_draws_menu_bar { self.top_strip_h } else { self.app_bar_h };
        let tier1_app_bar_h_pt = tier1_target_h.min(h * 0.45).max(0.0);
        let strip_card_h = if compact_toolbar { self.compact_action_strip_h } else { self.action_strip_h };
        let tier2_outer_h = strip_card_h + self.card_margin * 2.0;
        let tier2_action_strip_h_pt = tier2_outer_h.min((h - tier1_app_bar_h_pt).max(0.0) * 0.65).max(0.0);
        let top_chrome_h_pt = tier1_app_bar_h_pt + tier2_action_strip_h_pt;
        let status_bar_h_pt = self.status_bar_h.min((h - top_chrome_h_pt).max(0.0)).max(0.0);
        let center_stage_h_pt = (h - top_chrome_h_pt - status_bar_h_pt).max(0.0);

        let resolve_split_orientation = |center_w: f32, center_h: f32| -> SplitOrientation {
            if !split_active {
                if w >= self.split_vertical_breakpoint_w { SplitOrientation::Horizontal } else { SplitOrientation::Vertical }
            } else if center_w >= self.split_vertical_breakpoint_w {
                SplitOrientation::Horizontal
            } else if center_h >= self.split_vertical_min_h {
                SplitOrientation::Vertical
            } else {
                SplitOrientation::CompactSinglePane
            }
        };

        if w < 420.0 {
            return ResponsiveShellLayout {
                tier,
                compact_toolbar,
                top_chrome_h_pt,
                tier1_app_bar_h_pt,
                tier2_action_strip_h_pt,
                status_bar_h_pt,
                leading_dock_w_pt: 0.0,
                leading_collapsed_to_rail: false,
                leading_visible: false,
                leading_splitter_w_pt: 0.0,
                family_visible: false,
                trailing_dock_w_pt: 0.0,
                trailing_collapsed_to_rail: false,
                trailing_visible: false,
                trailing_splitter_w_pt: 0.0,
                center_stage_w_pt: w,
                center_stage_h_pt,
                split_orientation: resolve_split_orientation(w, center_stage_h_pt),
                rtl_mirrored: input.is_rtl,
            };
        }

        if input.empty_workspace {
            let show_rails = w >= self.min_window_w_pt;
            let lead_w = if show_rails && input.navigator_open { self.dock_collapsed_rail_w } else { 0.0 };
            let trail_w = if show_rails && input.inspector_open { self.dock_collapsed_rail_w } else { 0.0 };
            let center_w = (w - lead_w - trail_w).max(0.0);
            return ResponsiveShellLayout {
                tier,
                compact_toolbar,
                top_chrome_h_pt,
                tier1_app_bar_h_pt,
                tier2_action_strip_h_pt,
                status_bar_h_pt,
                leading_dock_w_pt: lead_w,
                leading_collapsed_to_rail: lead_w > 0.0,
                leading_visible: lead_w > 0.0,
                leading_splitter_w_pt: 0.0,
                family_visible: false,
                trailing_dock_w_pt: trail_w,
                trailing_collapsed_to_rail: trail_w > 0.0,
                trailing_visible: trail_w > 0.0,
                trailing_splitter_w_pt: 0.0,
                center_stage_w_pt: center_w,
                center_stage_h_pt,
                split_orientation: resolve_split_orientation(center_w, center_stage_h_pt),
                rtl_mirrored: input.is_rtl,
            };
        }

        let rail = self.dock_collapsed_rail_w;
        let split = self.splitter_visual_w;
        let mut lead_collapsed = !input.navigator_open || input.leading_user_collapsed || w < self.navigator_collapse_breakpoint_w;
        let mut trail_collapsed = !input.inspector_open || input.trailing_user_collapsed || w < self.inspector_collapse_breakpoint_w;

        let mut lead_w = if lead_collapsed {
            rail
        } else {
            input.leading_width_override_pt.unwrap_or(self.navigator_default_w).clamp_or_lo(self.navigator_min_w, self.navigator_max_w)
        };
        let mut trail_w = if trail_collapsed {
            rail
        } else {
            input.trailing_width_override_pt.unwrap_or(self.inspector_default_w).clamp_or_lo(self.inspector_min_w, self.inspector_max_w)
        };
        let mut lead_split = if lead_collapsed { 0.0 } else { split };
        let mut trail_split = if trail_collapsed { 0.0 } else { split };

        let target_center_min = if split_active {
            self.split_center_preferred_w
        } else if !lead_collapsed && !trail_collapsed && w >= self.inspector_collapse_breakpoint_w {
            480.0
        } else {
            self.center_stage_min_w
        };

        let mut center_w = w - lead_w - lead_split - trail_w - trail_split;
        if center_w < target_center_min {
            let deficit = target_center_min - center_w;
            if !trail_collapsed && !lead_collapsed {
                let lead_slack = (lead_w - self.navigator_min_w).max(0.0);
                let trail_slack = (trail_w - self.inspector_min_w).max(0.0);
                let total_slack = lead_slack + trail_slack;
                if total_slack > 0.0 {
                    let take = deficit.min(total_slack);
                    lead_w -= take * (lead_slack / total_slack);
                    trail_w -= take * (trail_slack / total_slack);
                }
            } else if !lead_collapsed {
                let lead_slack = (lead_w - self.navigator_min_w).max(0.0);
                lead_w -= deficit.min(lead_slack);
            } else if !trail_collapsed {
                let trail_slack = (trail_w - self.inspector_min_w).max(0.0);
                trail_w -= deficit.min(trail_slack);
            }
            center_w = w - lead_w - lead_split - trail_w - trail_split;
        }

        let collapse_floor = if split_active { self.split_center_preferred_w } else { self.center_stage_min_w };
        if center_w < collapse_floor && !trail_collapsed {
            trail_collapsed = true;
            trail_w = rail;
            trail_split = 0.0;
            center_w = w - lead_w - lead_split - trail_w - trail_split;
        }
        if center_w < collapse_floor && !lead_collapsed {
            lead_collapsed = true;
            lead_w = rail;
            lead_split = 0.0;
            center_w = w - lead_w - lead_split - trail_w - trail_split;
        }

        let final_center_w = center_w.max(0.0);
        ResponsiveShellLayout {
            tier,
            compact_toolbar,
            top_chrome_h_pt,
            tier1_app_bar_h_pt,
            tier2_action_strip_h_pt,
            status_bar_h_pt,
            leading_dock_w_pt: lead_w,
            leading_collapsed_to_rail: lead_collapsed,
            leading_visible: lead_w > 0.0,
            leading_splitter_w_pt: lead_split,
            family_visible: !lead_collapsed && input.family_open && h >= self.min_window_h_pt,
            trailing_dock_w_pt: trail_w,
            trailing_collapsed_to_rail: trail_collapsed,
            trailing_visible: trail_w > 0.0,
            trailing_splitter_w_pt: trail_split,
            center_stage_w_pt: final_center_w,
            center_stage_h_pt,
            split_orientation: resolve_split_orientation(final_center_w, center_stage_h_pt),
            rtl_mirrored: input.is_rtl,
        }
    }
}

const fn sanitize_nonneg(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 { value } else { 0.0 }
}

/// Responsive viewport width tier (`gui-layout-spec.md` §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ViewportTier {
    WideDesktop,
    #[default]
    StandardLaptop,
    CompactTablet,
    NarrowHeadless,
}

/// Center split orientation derived from settled logical center area (`gui-layout-spec.md` §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SplitOrientation {
    #[default]
    Horizontal,
    Vertical,
    /// `< 720 × 520 pt` single-pane header flip fallback preserving both materialized split IDs.
    CompactSinglePane,
}

/// Pure input parameters evaluated by [`LayoutMetrics::solve_shell_layout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShellLayoutInput {
    pub viewport_w_pt: f32,
    pub viewport_h_pt: f32,
    pub empty_workspace: bool,
    pub navigator_open: bool,
    pub inspector_open: bool,
    pub family_open: bool,
    pub leading_user_collapsed: bool,
    pub trailing_user_collapsed: bool,
    pub leading_width_override_pt: Option<f32>,
    pub trailing_width_override_pt: Option<f32>,
    pub host_draws_menu_bar: bool,
    pub is_rtl: bool,
}

/// Deterministic panel dimensions and collapse state computed once per frame for `egui_shell`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResponsiveShellLayout {
    pub tier: ViewportTier,
    pub compact_toolbar: bool,
    pub top_chrome_h_pt: f32,
    pub tier1_app_bar_h_pt: f32,
    pub tier2_action_strip_h_pt: f32,
    pub status_bar_h_pt: f32,
    pub leading_dock_w_pt: f32,
    pub leading_collapsed_to_rail: bool,
    pub leading_visible: bool,
    pub leading_splitter_w_pt: f32,
    pub family_visible: bool,
    pub trailing_dock_w_pt: f32,
    pub trailing_collapsed_to_rail: bool,
    pub trailing_visible: bool,
    pub trailing_splitter_w_pt: f32,
    pub center_stage_w_pt: f32,
    pub center_stage_h_pt: f32,
    pub split_orientation: SplitOrientation,
    pub rtl_mirrored: bool,
}

impl Default for LayoutMetrics {
    fn default() -> Self {
        Self::CANONICAL
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{LayoutMetrics, SIDE_PANES, ShellLayoutInput, SidePaneId, SplitOrientation, ViewportTier, pane_spec};

    #[test]
    fn side_pane_specs_are_consistent_with_canonical_metrics() {
        let mut seen = HashSet::new();
        for spec in SIDE_PANES {
            assert!(seen.insert(spec.id), "duplicate SidePaneId {:?}", spec.id);
            assert!(spec.min_w_pt <= spec.default_w_pt && spec.default_w_pt <= spec.max_w_pt);
            if let Some(bp) = spec.collapse_breakpoint_w_pt {
                assert!(bp.is_finite() && bp > 0.0);
            }
            assert_eq!(pane_spec(spec.id).id, spec.id);
        }

        let nav = pane_spec(SidePaneId::Navigator);
        let insp = pane_spec(SidePaneId::Inspector);
        let m = LayoutMetrics::CANONICAL;
        assert_eq!((m.navigator_min_w, m.navigator_default_w, m.navigator_max_w), (nav.min_w_pt, nav.default_w_pt, nav.max_w_pt));
        assert_eq!((m.inspector_min_w, m.inspector_default_w, m.inspector_max_w), (insp.min_w_pt, insp.default_w_pt, insp.max_w_pt));
        assert_eq!(nav.normalize_width_opt(Some(nav.default_w_pt)), None);
        assert_eq!(nav.normalize_width_opt(Some(-10.0)), None);
        assert_eq!(nav.normalize_width_opt(Some(10.0)), Some(nav.min_w_pt));
        assert_eq!(nav.clamp_width_with_cap(500.0, 260.0), 260.0);
    }

    #[test]
    fn responsive_shell_layout_enforces_spec_breakpoints() {
        let metrics = LayoutMetrics::CANONICAL;
        let base_in = ShellLayoutInput {
            viewport_w_pt: 1440.0,
            viewport_h_pt: 900.0,
            empty_workspace: false,
            navigator_open: true,
            inspector_open: true,
            family_open: pane_spec(SidePaneId::Family).default_open,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        };

        assert!(pane_spec(SidePaneId::Family).default_open);
        let rtl_wide = metrics.solve_shell_layout(ShellLayoutInput { is_rtl: true, ..base_in });
        assert!(rtl_wide.rtl_mirrored);
        let wide = metrics.solve_shell_layout(base_in);
        assert!(!wide.rtl_mirrored);
        assert_eq!(wide.tier, ViewportTier::WideDesktop);
        assert!(!wide.leading_collapsed_to_rail);
        assert!(!wide.trailing_collapsed_to_rail);
        assert!(wide.family_visible);
        assert!(wide.center_stage_w_pt >= 900.0);
        assert_eq!(wide.split_orientation, SplitOrientation::Horizontal);

        let wide_family_closed = metrics.solve_shell_layout(ShellLayoutInput { family_open: false, ..base_in });
        assert!(!wide_family_closed.family_visible);
        let narrow_h = metrics.solve_shell_layout(ShellLayoutInput { viewport_h_pt: 419.0, ..base_in });
        assert!(!narrow_h.family_visible);
        let floor_h = metrics.solve_shell_layout(ShellLayoutInput { viewport_h_pt: 420.0, ..base_in });
        assert!(floor_h.family_visible);

        let laptop = metrics.solve_shell_layout(ShellLayoutInput { viewport_w_pt: 960.0, ..base_in });
        assert_eq!(laptop.tier, ViewportTier::StandardLaptop);
        assert!(!laptop.leading_collapsed_to_rail);
        assert!(!laptop.trailing_collapsed_to_rail);
        assert!(laptop.center_stage_w_pt >= 480.0);

        let tablet_900 = metrics.solve_shell_layout(ShellLayoutInput { viewport_w_pt: 900.0, ..base_in });
        assert_eq!(tablet_900.tier, ViewportTier::CompactTablet);
        assert!(!tablet_900.leading_collapsed_to_rail);
        assert!(tablet_900.trailing_collapsed_to_rail);
        assert_eq!(tablet_900.trailing_dock_w_pt, 36.0);
        assert!(tablet_900.center_stage_w_pt >= 360.0);

        let tablet_640 = metrics.solve_shell_layout(ShellLayoutInput { viewport_w_pt: 640.0, ..base_in });
        assert!(tablet_640.leading_collapsed_to_rail);
        assert!(tablet_640.trailing_collapsed_to_rail);
        assert_eq!(tablet_640.split_orientation, SplitOrientation::Vertical);
        assert!(tablet_640.center_stage_w_pt >= 360.0);
    }

    #[test]
    fn compact_toolbar_and_host_chrome_height_match_spec() {
        let metrics = LayoutMetrics::CANONICAL;
        let base_in = ShellLayoutInput {
            viewport_w_pt: 1440.0,
            viewport_h_pt: 900.0,
            empty_workspace: false,
            navigator_open: true,
            inspector_open: true,
            family_open: true,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        };
        assert_eq!(metrics.toolbar_cell_pt(), 36.0);
        assert_eq!((metrics.toolbar_anchor_w_pt(), metrics.toolbar_anchor_h_pt(), metrics.toolbar_anchor_icon_h_pt()), (60.0, 76.0, 48.0));
        assert_eq!(metrics.top_chrome_height_for_host(false), 142.0);
        assert_eq!(metrics.top_chrome_height_for_host(true), 152.0);
        assert_eq!(metrics.top_chrome_height_for_mode(false, true), 80.0);
        assert_eq!(metrics.top_chrome_height_for_mode(true, true), 90.0);
        let wide = metrics.solve_shell_layout(base_in);
        assert!(!wide.compact_toolbar);
        assert_eq!((wide.tier1_app_bar_h_pt, wide.tier2_action_strip_h_pt, wide.top_chrome_h_pt), (28.0, 114.0, 142.0));
        let host_menu_wide = metrics.solve_shell_layout(ShellLayoutInput { host_draws_menu_bar: true, ..base_in });
        assert_eq!((host_menu_wide.tier1_app_bar_h_pt, host_menu_wide.tier2_action_strip_h_pt, host_menu_wide.top_chrome_h_pt), (38.0, 114.0, 152.0));
        assert_eq!(wide.center_stage_h_pt - host_menu_wide.center_stage_h_pt, 10.0);

        let compact_auto = metrics.solve_shell_layout(ShellLayoutInput { viewport_h_pt: 559.0, ..base_in });
        assert!(compact_auto.compact_toolbar);
        assert_eq!((compact_auto.tier1_app_bar_h_pt, compact_auto.tier2_action_strip_h_pt, compact_auto.top_chrome_h_pt), (28.0, 52.0, 80.0));
        let standard_at_560 = metrics.solve_shell_layout(ShellLayoutInput { viewport_h_pt: 560.0, ..base_in });
        assert!(!standard_at_560.compact_toolbar);
        assert_eq!(standard_at_560.tier2_action_strip_h_pt, 114.0);
        let compact_pref_layout = metrics.solve_split_shell_layout_with_compact(base_in, false, true);
        assert!(compact_pref_layout.compact_toolbar);
        assert_eq!(compact_pref_layout.tier2_action_strip_h_pt, 52.0);
    }
}
