//! Shell region classification, control budgets, panel header baseline, and split-workspace parity checks.

use crate::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta};
use crate::inspect::{ParityViolation, ZLayer};

use super::accessibility_and_controls::is_clickable_meta_role;

/// Logical workspace region used for per-region control budgets and primary-action hierarchy checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShellRegion {
    TopChrome,
    Navigator,
    CenterStage,
    Inspector,
    StatusFooter,
    DropdownMenu,
    ModalDialog,
}

/// Per-region visible clickable control ceilings (excluding virtualized spreadsheet `gridcell`s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionBudgets {
    pub top_chrome: usize,
    pub navigator: usize,
    pub center_stage: usize,
    pub inspector: usize,
    pub status_footer: usize,
    pub dropdown_menu: usize,
    pub modal_dialog: usize,
}

impl RegionBudgets {
    /// Canonical per-region control-count ceilings anchored to measured workspace and dialog views
    /// (`R15.10` F5 non-overlap gate, `R31.3` 10-menu + captioned-group toolbar band, `R31.7` 36 pt cells & 60×76 pt anchors).
    pub const CANONICAL: Self =
        Self { top_chrome: 64, navigator: 38, center_stage: 24, inspector: 38, status_footer: 18, dropdown_menu: 16, modal_dialog: 44 };

    /// Ceiling configured for `region`.
    #[must_use]
    pub const fn limit_for(self, region: ShellRegion) -> usize {
        match region {
            ShellRegion::TopChrome => self.top_chrome,
            ShellRegion::Navigator => self.navigator,
            ShellRegion::CenterStage => self.center_stage,
            ShellRegion::Inspector => self.inspector,
            ShellRegion::StatusFooter => self.status_footer,
            ShellRegion::DropdownMenu => self.dropdown_menu,
            ShellRegion::ModalDialog => self.modal_dialog,
        }
    }
}

impl Default for RegionBudgets {
    fn default() -> Self {
        Self::CANONICAL
    }
}

/// Measured enabled clickable control counts per [`ShellRegion`] on a settled frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegionControlCounts {
    pub top_chrome: usize,
    pub navigator: usize,
    pub center_stage: usize,
    pub inspector: usize,
    pub status_footer: usize,
    pub dropdown_menu: usize,
    pub modal_dialog: usize,
    pub grid_cells: usize,
}

impl RegionControlCounts {
    /// Count recorded for `region`.
    #[must_use]
    pub const fn count_for(self, region: ShellRegion) -> usize {
        match region {
            ShellRegion::TopChrome => self.top_chrome,
            ShellRegion::Navigator => self.navigator,
            ShellRegion::CenterStage => self.center_stage,
            ShellRegion::Inspector => self.inspector,
            ShellRegion::StatusFooter => self.status_footer,
            ShellRegion::DropdownMenu => self.dropdown_menu,
            ShellRegion::ModalDialog => self.modal_dialog,
        }
    }

    /// Total enabled clickable chrome/widget controls across all regions (excluding `grid_cells`).
    #[must_use]
    pub const fn total_chrome_controls(self) -> usize {
        self.top_chrome + self.navigator + self.center_stage + self.inspector + self.status_footer + self.dropdown_menu + self.modal_dialog
    }
}

/// Classify a recorded [`FrameInspectNodeMeta`] entry into its owning [`ShellRegion`].
#[must_use]
pub fn classify_entry_region(entry: &FrameInspectNodeMeta) -> ShellRegion {
    match entry.z_layer {
        ZLayer::ModalDialog | ZLayer::ModalDropdown | ZLayer::ModalBackdrop => return ShellRegion::ModalDialog,
        ZLayer::DropdownMenu | ZLayer::ContextMenu => return ShellRegion::DropdownMenu,
        ZLayer::Workspace | ZLayer::FloatingOverlay | ZLayer::SplitHandle | ZLayer::Tooltip => {}
    }
    let id = entry.widget_id.as_str();
    if id.starts_with("toolbar.") || id.starts_with("menu.") {
        ShellRegion::TopChrome
    } else if id.starts_with("navigator.") || id.starts_with("nav.") || id.starts_with("family.") {
        ShellRegion::Navigator
    } else if id.starts_with("status.") {
        ShellRegion::StatusFooter
    } else if id.starts_with("inspector.") || id.starts_with("studio.") {
        ShellRegion::Inspector
    } else {
        ShellRegion::CenterStage
    }
}

/// Count enabled clickable controls by [`ShellRegion`] on `meta` (`F5.3`).
#[must_use]
pub fn count_controls_by_region(meta: &FrameInspectMeta) -> RegionControlCounts {
    let modal_active = meta.entries.iter().any(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown));
    let mut counts = RegionControlCounts::default();
    for entry in &meta.entries {
        if !entry.enabled || !entry.clipped_rect.is_positive() || !is_clickable_meta_role(&entry.role) {
            continue;
        }
        if modal_active && !matches!(entry.z_layer, ZLayer::ModalDialog | ZLayer::ModalDropdown | ZLayer::ContextMenu) {
            continue;
        }
        if entry.role.eq_ignore_ascii_case("gridcell") {
            counts.grid_cells += 1;
            continue;
        }
        match classify_entry_region(entry) {
            ShellRegion::TopChrome => counts.top_chrome += 1,
            ShellRegion::Navigator => counts.navigator += 1,
            ShellRegion::CenterStage => counts.center_stage += 1,
            ShellRegion::Inspector => counts.inspector += 1,
            ShellRegion::StatusFooter => counts.status_footer += 1,
            ShellRegion::DropdownMenu => counts.dropdown_menu += 1,
            ShellRegion::ModalDialog => counts.modal_dialog += 1,
        }
    }
    counts
}

/// Verify per-region visible clickable control counts against `budgets` (`F5.3`).
#[must_use]
pub fn check_region_control_budgets(meta: &FrameInspectMeta, budgets: &RegionBudgets) -> Vec<ParityViolation> {
    let counts = count_controls_by_region(meta);
    let mut violations = Vec::new();
    for region in [
        ShellRegion::TopChrome,
        ShellRegion::Navigator,
        ShellRegion::CenterStage,
        ShellRegion::Inspector,
        ShellRegion::StatusFooter,
        ShellRegion::DropdownMenu,
        ShellRegion::ModalDialog,
    ] {
        let actual = counts.count_for(region);
        let limit = budgets.limit_for(region);
        if actual > limit {
            violations.push(ParityViolation {
                widget_id: format!("region:{region:?}"),
                check: String::from("region_control_budget"),
                detail: format!("region {region:?} exposes {actual} enabled clickable controls (budget <= {limit})"),
            });
        }
    }
    violations
}

/// Assert that visible top-level panel headers (`nav.panel_header`, `split.header.primary`,
/// `split.header.secondary`, `inspector.panel_header`) share one horizontal baseline and `32 pt` height (`R20.3`).
#[must_use]
pub fn panel_header_baseline_parity(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let ids = ["nav.panel_header", "split.header.primary", "split.header.secondary", "inspector.panel_header"];
    let found: Vec<&FrameInspectNodeMeta> = ids.iter().filter_map(|id| meta.find_by_widget_id(id)).collect();
    if found.len() < 2 {
        return Vec::new();
    }
    let ref_entry = found[0];
    let ref_top = ref_entry.clipped_rect.top();
    let ref_bot = ref_entry.clipped_rect.bottom();
    let mut violations = Vec::new();
    for entry in found.iter().skip(1) {
        let top_diff = (entry.clipped_rect.top() - ref_top).abs();
        let bot_diff = (entry.clipped_rect.bottom() - ref_bot).abs();
        if top_diff > 1.5 || bot_diff > 1.5 {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("panel_header_baseline_parity"),
                detail: format!(
                    "panel header `{}` y=[{:.1}, {:.1}] differs from `{}` y=[{:.1}, {:.1}]",
                    entry.widget_id,
                    entry.clipped_rect.top(),
                    entry.clipped_rect.bottom(),
                    ref_entry.widget_id,
                    ref_top,
                    ref_bot,
                ),
            });
        }
    }
    violations
}

/// Assert three-way split-view targeting invariants (`R20.3`, `gui-layout-spec.md` §2.4):
/// materialized split sheet IDs exist in `doc`, and any pinned Inspector target stays within the active split pair.
#[must_use]
pub fn split_targeting_parity(app: &crate::UiApp) -> Vec<ParityViolation> {
    let mut violations = Vec::new();
    let doc = app.document();
    if !app.split.enabled {
        if app.split.inspector_pinned {
            violations.push(ParityViolation {
                widget_id: String::from("inspector.pin_toggle"),
                check: String::from("split_targeting_parity"),
                detail: String::from("inspector_pinned must be false when Split Comparison is closed"),
            });
        }
        return violations;
    }
    if app.split.primary_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none()) {
        violations.push(ParityViolation {
            widget_id: String::from("split.primary_selector"),
            check: String::from("split_targeting_parity"),
            detail: String::from("primary_sheet_id must be materialized and present in document when split is active"),
        });
    }
    if app.split.secondary_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none()) {
        violations.push(ParityViolation {
            widget_id: String::from("split.secondary_selector"),
            check: String::from("split_targeting_parity"),
            detail: String::from("secondary_sheet_id must be materialized and present in document when split is active"),
        });
    }
    if app.split.inspector_pinned {
        let valid = app.split.inspector_target_sheet_id.as_ref().is_some_and(|id| doc.sheet_section(id).is_some() && app.split.contains_sheet(id));
        if !valid {
            violations.push(ParityViolation {
                widget_id: String::from("inspector.pin_toggle"),
                check: String::from("split_targeting_parity"),
                detail: String::from("pinned inspector_target_sheet_id must remain inside the active split pair"),
            });
        }
    }
    violations
}

/// Assert that Split Comparison never falls back to retired preview grids (`R20.3`):
/// zero `split.col_preview.*`, `split.focus_in_grid`, or `split.activate_data_sheet` entries may appear.
#[must_use]
pub fn split_unified_datagrid_parity(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let mut violations = Vec::new();
    for entry in &meta.entries {
        if entry.widget_id.starts_with("split.col_preview.")
            || entry.widget_id == "split.focus_in_grid"
            || entry.widget_id == "split.activate_data_sheet"
        {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("split_unified_datagrid_parity"),
                detail: format!("retired split preview widget `{}` must not appear; use unified parameterized DataGrid", entry.widget_id),
            });
        }
    }
    violations
}
