//! Non-destructive table archetype conversion and subcolumn-mode modal dialog state.

use curvebook_doc::{DataSheet, MAX_SUBCOLUMNS, SheetId, SubcolumnMode, TableArchetype, TableKind};
use curvebook_math::SafeClamp;
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::i18n::tr;

const fn default_replicate_count() -> usize {
    2
}

/// All eight pre-summarized [`SubcolumnMode`] variants in canonical UI order.
pub const SUMMARY_SUBCOLUMN_MODES: &[SubcolumnMode] = &[
    SubcolumnMode::MeanSd,
    SubcolumnMode::MeanSem,
    SubcolumnMode::MeanSdN,
    SubcolumnMode::MeanSemN,
    SubcolumnMode::MeanCvN,
    SubcolumnMode::MeanLowHigh,
    SubcolumnMode::UpperLowerLimits,
    SubcolumnMode::MedianIqr,
];

/// Return the primary [`SubcolumnMode`] for data sheets that support `table.setSubcolumnMode`
/// (`Xy`, `Column`, `Grouped`), or `None` for other archetypes.
#[must_use]
pub const fn sheet_subcolumn_mode(sheet: &DataSheet) -> Option<SubcolumnMode> {
    match &sheet.archetype {
        TableArchetype::Xy(t) => Some(t.y_subcolumn_mode),
        TableArchetype::Column(t) => Some(t.subcolumn_mode),
        TableArchetype::Grouped(t) => Some(t.subcolumn_mode),
        _ => None,
    }
}

/// Stable widget/wire slug for a [`SubcolumnMode`].
#[must_use]
pub const fn subcolumn_mode_slug(mode: SubcolumnMode) -> &'static str {
    match mode {
        SubcolumnMode::Single => "single",
        SubcolumnMode::RawReplicates(_) => "raw_replicates",
        SubcolumnMode::MeanSd => "mean_sd",
        SubcolumnMode::MeanSem => "mean_sem",
        SubcolumnMode::MeanSdN => "mean_sd_n",
        SubcolumnMode::MeanSemN => "mean_sem_n",
        SubcolumnMode::MeanCvN => "mean_cv_n",
        SubcolumnMode::MeanLowHigh => "mean_low_high",
        SubcolumnMode::UpperLowerLimits => "upper_lower_limits",
        SubcolumnMode::MedianIqr => "median_iqr",
    }
}

/// Localized display label for a [`SubcolumnMode`].
#[must_use]
pub fn subcolumn_mode_label(locale: &str, mode: SubcolumnMode) -> &'static str {
    match mode {
        SubcolumnMode::Single => tr(locale, "subcol.mode.single"),
        SubcolumnMode::RawReplicates(_) => tr(locale, "subcol.mode.raw_replicates"),
        SubcolumnMode::MeanSd => tr(locale, "subcol.mode.mean_sd"),
        SubcolumnMode::MeanSem => tr(locale, "subcol.mode.mean_sem"),
        SubcolumnMode::MeanSdN => tr(locale, "subcol.mode.mean_sd_n"),
        SubcolumnMode::MeanSemN => tr(locale, "subcol.mode.mean_sem_n"),
        SubcolumnMode::MeanCvN => tr(locale, "subcol.mode.mean_cv_n"),
        SubcolumnMode::MeanLowHigh => tr(locale, "subcol.mode.mean_low_high"),
        SubcolumnMode::UpperLowerLimits => tr(locale, "subcol.mode.upper_lower_limits"),
        SubcolumnMode::MedianIqr => tr(locale, "subcol.mode.median_iqr"),
    }
}

/// Build JSON parameters for `table.setSubcolumnMode`.
#[must_use]
pub fn subcolumn_mode_wire_params(sheet_id: &SheetId, mode: SubcolumnMode, allow_lossy: bool, preview_only: bool) -> Value {
    match mode {
        SubcolumnMode::RawReplicates(n) => json!({
            "sheet_id": sheet_id.as_str(),
            "subcolumn_mode": "raw_replicates",
            "replicates": n.clamp_or_lo(1, MAX_SUBCOLUMNS),
            "allow_lossy": allow_lossy,
            "preview_only": preview_only,
        }),
        other => json!({
            "sheet_id": sheet_id.as_str(),
            "subcolumn_mode": subcolumn_mode_slug(other),
            "allow_lossy": allow_lossy,
            "preview_only": preview_only,
        }),
    }
}

/// Non-destructive table archetype conversion and subcolumn mode modal state (`QOL-1`, `R10.53`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertArchetypeDialogState {
    pub sheet_id: Option<SheetId>,
    pub source_kind: Option<TableKind>,
    pub target_kind: TableKind,
    #[serde(default)]
    pub source_subcolumn_mode: Option<SubcolumnMode>,
    #[serde(default)]
    pub target_subcolumn_mode: Option<SubcolumnMode>,
    #[serde(default = "default_replicate_count")]
    pub replicate_count: usize,
    #[serde(default)]
    pub frozen: bool,
    pub allow_lossy: bool,
    #[serde(default)]
    pub preview_only: bool,
    pub preview_ready: bool,
    pub preview_lossy: bool,
    pub preserved_cells: usize,
    pub dropped_cells: usize,
    pub preserved_exclusions: usize,
    #[serde(default)]
    pub dropped_exclusions: usize,
    #[serde(default)]
    pub truncated_subcolumn_titles: usize,
    #[serde(default)]
    pub semantic_reinterpretation: bool,
    #[serde(default)]
    pub has_linked_regions: bool,
    #[serde(default)]
    pub affected_point_overrides: usize,
    pub preview_warnings: Vec<String>,
}

impl Default for ConvertArchetypeDialogState {
    fn default() -> Self {
        Self {
            sheet_id: None,
            source_kind: None,
            target_kind: TableKind::Column,
            source_subcolumn_mode: None,
            target_subcolumn_mode: None,
            replicate_count: default_replicate_count(),
            frozen: false,
            allow_lossy: false,
            preview_only: false,
            preview_ready: false,
            preview_lossy: false,
            preserved_cells: 0,
            dropped_cells: 0,
            preserved_exclusions: 0,
            dropped_exclusions: 0,
            truncated_subcolumn_titles: 0,
            semantic_reinterpretation: false,
            has_linked_regions: false,
            affected_point_overrides: 0,
            preview_warnings: Vec::new(),
        }
    }
}

impl ConvertArchetypeDialogState {
    /// Supported conversion destination archetypes for `table.convertArchetype`.
    #[must_use]
    pub const fn supported_targets() -> &'static [TableKind] {
        &[TableKind::Column, TableKind::Grouped, TableKind::Xy, TableKind::MultipleVariables, TableKind::Contingency]
    }

    /// Initialize conversion dialog state for `sheet`.
    pub fn open_for_sheet(&mut self, sheet: &DataSheet) {
        let current = sheet.kind();
        let sub_mode = sheet_subcolumn_mode(sheet);
        let replicate_count = match sub_mode {
            Some(SubcolumnMode::RawReplicates(n)) => n.clamp_or_lo(1, MAX_SUBCOLUMNS),
            _ => default_replicate_count(),
        };
        *self = Self {
            sheet_id: Some(sheet.id.clone()),
            source_kind: Some(current),
            target_kind: match current {
                TableKind::Column => TableKind::Grouped,
                TableKind::Grouped => TableKind::Column,
                TableKind::Xy => TableKind::MultipleVariables,
                _ => TableKind::Column,
            },
            source_subcolumn_mode: sub_mode,
            target_subcolumn_mode: sub_mode,
            replicate_count,
            frozen: sheet.frozen,
            ..Self::default()
        };
    }

    /// True when the dialog is editing subcolumns in place (`target_kind == source_kind`) on a supported archetype.
    #[must_use]
    pub fn is_subcolumn_edit_active(&self) -> bool {
        self.source_kind.is_some_and(|src| src == self.target_kind) && self.source_subcolumn_mode.is_some()
    }

    fn clear_preview_state(&mut self) {
        self.allow_lossy = false;
        self.preview_ready = false;
        self.preview_lossy = false;
        self.preserved_cells = 0;
        self.dropped_cells = 0;
        self.preserved_exclusions = 0;
        self.dropped_exclusions = 0;
        self.truncated_subcolumn_titles = 0;
        self.semantic_reinterpretation = false;
        self.has_linked_regions = false;
        self.affected_point_overrides = 0;
        self.preview_warnings.clear();
    }

    /// Set a new target archetype, resetting stale preview state.
    pub fn set_target_kind(&mut self, target: TableKind) {
        if self.target_kind != target {
            self.target_kind = target;
            self.clear_preview_state();
        }
    }

    /// Set a new target subcolumn mode, resetting stale preview state.
    pub fn set_target_subcolumn_mode(&mut self, target: SubcolumnMode) {
        if let SubcolumnMode::RawReplicates(n) = target {
            self.replicate_count = n.clamp_or_lo(1, MAX_SUBCOLUMNS);
        }
        if self.target_subcolumn_mode != Some(target) {
            self.target_subcolumn_mode = Some(target);
            self.clear_preview_state();
        }
    }

    /// Build a read-only preview intent (`table.setSubcolumnMode` when editing subcolumns in place,
    /// otherwise `table.convertArchetype`).
    #[must_use]
    pub fn preview_intent(&self) -> Option<ToolCommandIntent> {
        let sheet_id = self.sheet_id.as_ref()?;
        if self.is_subcolumn_edit_active() {
            let target_mode = self.target_subcolumn_mode.or(self.source_subcolumn_mode)?;
            return Some(ToolCommandIntent::new("table.setSubcolumnMode", subcolumn_mode_wire_params(sheet_id, target_mode, false, true)));
        }
        Some(ToolCommandIntent::new(
            "table.convertArchetype",
            json!({
                "sheet_id": sheet_id.as_str(),
                "target_kind": convert_target_wire_name(self.target_kind),
                "preview_only": true,
            }),
        ))
    }

    /// Populate preview impact fields from engine `table.convertArchetype` or `table.setSubcolumnMode` preview JSON output.
    pub fn apply_preview_payload(&mut self, payload: &Value) {
        let p = payload.get("preview").unwrap_or(payload);
        let usize_field = |k: &str| p.get(k).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
        let bool_field = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
        self.preview_lossy = bool_field("lossy");
        self.preserved_cells = usize_field("preserved_cells");
        self.dropped_cells = usize_field("dropped_cells");
        self.preserved_exclusions = usize_field("preserved_exclusions");
        self.dropped_exclusions = usize_field("dropped_exclusions");
        self.truncated_subcolumn_titles = usize_field("truncated_subcolumn_titles");
        self.semantic_reinterpretation = bool_field("semantic_reinterpretation");
        self.has_linked_regions = bool_field("has_linked_regions");
        self.affected_point_overrides = usize_field("affected_point_overrides");
        self.preview_warnings = p
            .get("warnings")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        self.preview_ready = true;
    }

    /// Build the mutating command intent (`table.setSubcolumnMode` when editing subcolumns in place,
    /// otherwise `table.convertArchetype`), enforcing explicit `allow_lossy` when required.
    ///
    /// # Errors
    /// Returns an error when no sheet is bound or when a guarded/lossy change awaits explicit confirmation.
    pub fn commit_intent(&self) -> Result<ToolCommandIntent, String> {
        let sheet_id = self.sheet_id.as_ref().ok_or_else(|| String::from("no data sheet selected for archetype conversion"))?;
        if self.is_subcolumn_edit_active() {
            let target_mode =
                self.target_subcolumn_mode.or(self.source_subcolumn_mode).ok_or_else(|| String::from("no target subcolumn mode selected"))?;
            if self.preview_lossy && !self.allow_lossy {
                return Err(String::from("guarded subcolumn mode change requires allow_lossy to proceed"));
            }
            return Ok(ToolCommandIntent::new("table.setSubcolumnMode", subcolumn_mode_wire_params(sheet_id, target_mode, self.allow_lossy, false)));
        }
        if self.preview_lossy && !self.allow_lossy {
            return Err(format!(
                "lossy conversion to {} drops {} cell(s); enable allow_lossy to proceed",
                self.target_kind.label(),
                self.dropped_cells
            ));
        }
        Ok(ToolCommandIntent::new(
            "table.convertArchetype",
            json!({
                "sheet_id": sheet_id.as_str(),
                "target_kind": convert_target_wire_name(self.target_kind),
                "allow_lossy": self.allow_lossy,
                "preview_only": false,
            }),
        ))
    }
}

pub(crate) const fn convert_target_wire_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Column | TableKind::Grouped | TableKind::Xy | TableKind::MultipleVariables | TableKind::Contingency => kind.as_wire_name(),
        _ => TableKind::Column.as_wire_name(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, SheetId, TableArchetype};

    #[test]
    fn switching_target_resets_stale_lossy_and_dropped_cells() {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
        let ds = DataSheet::new(SheetId::new("col-1"), "Col", TableArchetype::Column(col)).expect("ds");
        let mut st = ConvertArchetypeDialogState::default();
        st.open_for_sheet(&ds);
        st.apply_preview_payload(&json!({ "lossy": true, "dropped_cells": 7, "warnings": ["loss"] }));
        st.allow_lossy = true;
        assert!(st.preview_ready && st.preview_lossy && st.allow_lossy && st.dropped_cells == 7);

        st.set_target_kind(TableKind::Xy);
        assert!(!st.preview_ready);
        assert!(!st.preview_lossy);
        assert!(!st.allow_lossy);
        assert_eq!(st.dropped_cells, 0);
        assert!(st.preview_warnings.is_empty());

        st.set_target_kind(TableKind::Column);
        st.apply_preview_payload(&json!({ "lossy": true, "dropped_cells": 3 }));
        st.allow_lossy = true;
        st.set_target_subcolumn_mode(SubcolumnMode::MeanSd);
        assert!(!st.preview_ready);
        assert!(!st.preview_lossy);
        assert!(!st.allow_lossy);
        assert_eq!(st.dropped_cells, 0);
    }
}
