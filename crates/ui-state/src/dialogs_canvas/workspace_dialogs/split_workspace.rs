//! Side-by-side split-workspace pane state and secondary sheet fallback resolution.

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use serde::{Deserialize, Serialize};

/// Simultaneous side-by-side Data/Result + live Graph split-pane workspace configuration (`QOL-4`, `R20.3`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitWorkspaceState {
    pub enabled: bool,
    /// Fraction of center canvas width allocated to the primary pane in `[0.15, 0.85]`.
    pub ratio: f64,
    pub primary_sheet_id: Option<SheetId>,
    pub secondary_sheet_id: Option<SheetId>,
    #[serde(default)]
    pub dragging_divider: bool,
    /// Ephemeral Inspector target sheet ID (`gui-layout-spec.md` §2.4; never persisted).
    #[serde(skip)]
    pub inspector_target_sheet_id: Option<SheetId>,
    /// Whether the Trailing Studio Inspector stays pinned to [`Self::inspector_target_sheet_id`]
    /// while Split Comparison is active (`gui-layout-spec.md` §2.4; never persisted).
    #[serde(skip)]
    pub inspector_pinned: bool,
}

impl Default for SplitWorkspaceState {
    fn default() -> Self {
        Self {
            enabled: false,
            ratio: 0.5,
            primary_sheet_id: None,
            secondary_sheet_id: None,
            dragging_divider: false,
            inspector_target_sheet_id: None,
            inspector_pinned: false,
        }
    }
}

impl SplitWorkspaceState {
    /// Default primary/secondary split ratio for `Data + Graph` (`40/60`, `gui-layout-spec.md` §2.3).
    pub const DATA_GRAPH_DEFAULT_RATIO: f64 = 0.40;

    /// Clamp split divider fraction into `[0.15, 0.85]`.
    pub fn set_ratio(&mut self, ratio: f64) {
        if ratio.is_finite() {
            self.ratio = ratio.clamp_or_lo(0.15, 0.85);
        }
    }

    /// Resolve concrete `(primary_sheet_id, secondary_sheet_id)` pair against `doc`.
    #[must_use]
    pub fn resolve_sheets(&self, doc: &ProjectDocument) -> (Option<SheetId>, Option<SheetId>) {
        let active = doc.active_sheet_id.clone();
        let primary = self
            .primary_sheet_id
            .clone()
            .filter(|id| doc.sheet_section(id).is_some())
            .or_else(|| {
                active.as_ref().and_then(|id| {
                    if doc.graph_sheet(id).is_some() {
                        doc.graph_sheet(id)
                            .map(|gs| gs.spec.primary_source_sheet_id.clone())
                            .filter(|src| doc.data_sheet(src).is_some())
                            .or_else(|| doc.data_sheets.first().map(|d| d.id.clone()))
                    } else {
                        Some(id.clone())
                    }
                })
            })
            .or_else(|| doc.data_sheets.first().map(|d| d.id.clone()));

        let secondary = self.secondary_sheet_id.clone().filter(|id| doc.sheet_section(id).is_some()).or_else(|| {
            if let Some(act) = &active
                && (doc.graph_sheet(act).is_some() || doc.layout_sheet(act).is_some())
            {
                return Some(act.clone());
            }
            if let Some(prim) = &primary {
                if let Some(gs) = doc.graph_sheets.iter().find(|g| &g.spec.primary_source_sheet_id == prim) {
                    return Some(gs.id.clone());
                }
                if let Some(rs) = doc.result_sheet(prim)
                    && let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
                    && let Some(gs) = doc.graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == *src_id)
                {
                    return Some(gs.id.clone());
                }
            }
            doc.graph_sheets.first().map(|g| g.id.clone()).or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
        });

        (primary, secondary)
    }

    /// Resolve `(primary_sheet_id, secondary_sheet_id)` matching `CenterStage` pane fallback rules (`R29.3`).
    #[must_use]
    pub fn resolve_pane_sheets(&self, doc: &ProjectDocument) -> (Option<SheetId>, Option<SheetId>) {
        let (primary, secondary_resolved) = self.resolve_sheets(doc);
        let secondary = secondary_resolved.or_else(|| pick_fallback_secondary_sheet(doc, primary.as_ref())).or_else(|| primary.clone());
        (primary, secondary)
    }

    /// Resolve the single sheet currently displayed in the focused pane (`R29.3`, `I3.6`).
    #[must_use]
    pub fn focused_pane_sheet(&self, doc: &ProjectDocument, focused_secondary: bool) -> Option<SheetId> {
        if self.enabled {
            let (primary, secondary) = self.resolve_pane_sheets(doc);
            if focused_secondary { secondary.or(primary) } else { primary }
        } else {
            doc.active_sheet_id.clone()
        }
    }

    /// Materialize concrete [`Self::primary_sheet_id`] and [`Self::secondary_sheet_id`] against `doc`
    /// so split pane assignments never drift with `doc.active_sheet_id` (`gui-layout-spec.md` §2.4).
    pub fn materialize_sheets(&mut self, doc: &ProjectDocument) -> (Option<SheetId>, Option<SheetId>) {
        let (primary, secondary) = self.resolve_sheets(doc);
        self.primary_sheet_id = primary.clone();
        self.secondary_sheet_id = secondary.clone();
        (primary, secondary)
    }

    /// Return `true` when `sheet_id` is currently displayed in either materialized split pane.
    #[must_use]
    pub fn contains_sheet(&self, sheet_id: &SheetId) -> bool {
        self.primary_sheet_id.as_ref() == Some(sheet_id) || self.secondary_sheet_id.as_ref() == Some(sheet_id)
    }

    /// Resolve the explicit sheet ID targeted by Trailing Studio Inspector controls (`gui-layout-spec.md` §2.4).
    #[must_use]
    pub fn effective_inspector_target<'a>(&'a self, doc: &'a ProjectDocument) -> Option<&'a SheetId> {
        if self.enabled
            && self.inspector_pinned
            && let Some(target) = self.inspector_target_sheet_id.as_ref()
            && doc.sheet_section(target).is_some()
            && self.contains_sheet(target)
        {
            return Some(target);
        }
        doc.active_sheet_id.as_ref()
    }

    /// Return `true` when Trailing Studio Inspector targets a sheet hosted in the secondary split pane (`GAP-07-01`).
    ///
    /// When the target sheet is displayed only in the secondary pane this returns `true`; when
    /// displayed only in the primary pane this returns `false`; when both panes display the same
    /// sheet (or neither matches), `focused_secondary` breaks the tie.
    #[must_use]
    pub fn inspector_targets_secondary_pane(&self, doc: &ProjectDocument, focused_secondary: bool) -> bool {
        if !self.enabled {
            return false;
        }
        let (primary, secondary) = self.resolve_sheets(doc);
        if let Some(target) = self.effective_inspector_target(doc) {
            let in_primary = primary.as_ref() == Some(target);
            let in_secondary = secondary.as_ref() == Some(target);
            if in_secondary && !in_primary {
                return true;
            }
            if in_primary && !in_secondary {
                return false;
            }
        }
        focused_secondary
    }

    /// Enforce three-way split pin lifecycle invariants (`gui-layout-spec.md` §2.4):
    /// auto-unpin whenever Split closes, the pinned sheet is deleted, or it leaves the split pair.
    pub fn sync_pin_invariants(&mut self, doc: &ProjectDocument) {
        if !self.enabled {
            self.inspector_pinned = false;
            self.inspector_target_sheet_id = doc.active_sheet_id.clone();
            return;
        }
        if self.primary_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none())
            || self.secondary_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none())
        {
            let _ = self.materialize_sheets(doc);
        }
        if self.inspector_pinned {
            let valid = self.inspector_target_sheet_id.as_ref().is_some_and(|id| doc.sheet_section(id).is_some() && self.contains_sheet(id));
            if !valid {
                self.inspector_pinned = false;
                self.inspector_target_sheet_id = doc.active_sheet_id.clone();
            }
        } else {
            self.inspector_target_sheet_id = doc.active_sheet_id.clone();
        }
    }

    /// Apply §2.4 / `I3.6` selection rules while Split Comparison is active:
    /// selecting a sheet in neither split pane assigns it to the focused pane; selecting a sheet
    /// hosted exclusively in one pane returns the pane slot that should hold focus.
    pub fn on_navigator_select(
        &mut self,
        doc: &ProjectDocument,
        _prev_active: Option<&SheetId>,
        new_active: &SheetId,
        focused_secondary: bool,
    ) -> Option<bool> {
        if !self.enabled {
            self.sync_pin_invariants(doc);
            return None;
        }
        let (primary, secondary) = self.resolve_pane_sheets(doc);
        if self.primary_sheet_id.is_none() {
            self.primary_sheet_id = primary;
        }
        if self.secondary_sheet_id.is_none() {
            self.secondary_sheet_id = secondary;
        }
        let in_primary = self.primary_sheet_id.as_ref() == Some(new_active);
        let in_secondary = self.secondary_sheet_id.as_ref() == Some(new_active);
        let next_focused_secondary = if !in_primary && !in_secondary {
            if focused_secondary {
                self.secondary_sheet_id = Some(new_active.clone());
            } else {
                self.primary_sheet_id = Some(new_active.clone());
            }
            None
        } else if in_secondary && !in_primary {
            Some(true)
        } else if in_primary && !in_secondary {
            Some(false)
        } else {
            None
        };
        self.sync_pin_invariants(doc);
        next_focused_secondary
    }
}

fn pick_fallback_secondary_sheet(doc: &ProjectDocument, primary_id: Option<&SheetId>) -> Option<SheetId> {
    doc.data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
        .find(|id| Some(*id) != primary_id)
        .cloned()
}
