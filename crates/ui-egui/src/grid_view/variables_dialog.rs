//! `MultipleVariables` role header strip & `Variables...` column-role, level-recoding, and
//! level-ordering editor model.

use curvebook_doc::{CategoricalLevelSummary, DataSheet, LevelOrderSpec, SheetId, TableArchetype, VariableRole, VariableSource};
use curvebook_palette::Rgba8;
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[cfg(any(test, feature = "test-support"))]
use super::GridViewState;

/// Role/type pill rendered in the `MultipleVariables` column header strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableRoleHeader {
    pub col_index: usize,
    pub title: String,
    pub role: VariableRole,
    pub role_inferred: bool,
    pub is_calculated: bool,
    pub formula: Option<String>,
    pub badge_text: String,
    pub badge_color: Rgba8,
}

/// State model for the `Variables...` column-role, level-recoding, and level-ordering editor
/// (`MultipleVariables` tables).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VariablesDialogState {
    pub open: bool,
    pub selected_column: Option<usize>,
    pub pending_role: Option<VariableRole>,
    pub recode_mappings: Vec<(String, String)>,
    pub level_order: LevelOrderSpec,
    pub ordered_levels: Vec<CategoricalLevelSummary>,
}

impl VariablesDialogState {
    /// Open and populate the inspector for `col_idx` on `sheet`.
    pub fn open_for_column(&mut self, sheet: &DataSheet, col_idx: usize) {
        self.open = true;
        self.selected_column = Some(col_idx);
        self.recode_mappings.clear();
        self.sync_from_sheet(sheet);
    }

    /// Refresh level counts and role metadata from `sheet`.
    pub fn sync_from_sheet(&mut self, sheet: &DataSheet) {
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
            self.ordered_levels.clear();
            return;
        };
        let Some(col_idx) = self.selected_column else {
            self.ordered_levels.clear();
            return;
        };
        let Some(col) = mv.variables.get(col_idx) else {
            self.ordered_levels.clear();
            return;
        };
        self.pending_role = Some(col.role);
        self.level_order = col.level_order.clone();
        self.ordered_levels = col.ordered_levels_with(&self.level_order);
    }

    /// Stage a bulk level recoding replacement (`from -> to`), deduplicating existing entries.
    pub fn add_recode_mapping(&mut self, from: impl Into<String>, to: impl Into<String>) {
        let from = from.into();
        let to = to.into();
        if let Some(existing) = self.recode_mappings.iter_mut().find(|(src, _)| src == &from) {
            existing.1 = to;
        } else {
            self.recode_mappings.push((from, to));
        }
    }

    /// Merge multiple typo/synonym levels into one canonical `target` label.
    #[cfg(any(test, feature = "test-support"))]
    pub fn merge_levels_into(&mut self, sources: &[&str], target: &str) {
        for &src in sources {
            if src != target {
                self.add_recode_mapping(src, target);
            }
        }
    }

    /// Update the pending [`LevelOrderSpec`] and refresh live preview ordering when `sheet` is given.
    pub fn set_level_order(&mut self, spec: LevelOrderSpec, sheet: Option<&DataSheet>) {
        self.level_order = spec;
        if let Some(s) = sheet
            && let TableArchetype::MultipleVariables(mv) = &s.archetype
            && let Some(col) = self.selected_column.and_then(|idx| mv.variables.get(idx))
        {
            self.ordered_levels = col.ordered_levels_with(&self.level_order);
        }
    }

    /// Preview recoding impact without mutating `sheet`, returning `(changed_cells, resulting_levels)`.
    #[must_use]
    pub fn preview_recode(&self, sheet: &DataSheet) -> Option<(usize, Vec<CategoricalLevelSummary>)> {
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
            return None;
        };
        let col_idx = self.selected_column?;
        let mut preview_col = mv.variables.get(col_idx)?.clone();
        let edited = preview_col.recode_levels(&self.recode_mappings);
        let levels = preview_col.ordered_levels_with(&self.level_order);
        Some((edited, levels))
    }

    /// Emit a `"table.setVariableRole"` command intent for the selected column.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn build_role_command(&self, sheet_id: &SheetId) -> Option<ToolCommandIntent> {
        let col = self.selected_column?;
        let role = self.pending_role?;
        Some(ToolCommandIntent {
            command_id: String::from("table.setVariableRole"),
            params: json!({ "sheet_id": sheet_id.as_str(), "col": col, "role": role }),
        })
    }

    /// Emit a `"table.recodeLevels"` command intent for the staged recode mappings.
    #[must_use]
    pub fn build_recode_command(&self, sheet_id: &SheetId) -> Option<ToolCommandIntent> {
        let col = self.selected_column?;
        if self.recode_mappings.is_empty() {
            return None;
        }
        let mappings: Vec<serde_json::Value> = self.recode_mappings.iter().map(|(from, to)| json!({ "from": from, "to": to })).collect();
        Some(ToolCommandIntent {
            command_id: String::from("table.recodeLevels"),
            params: json!({ "sheet_id": sheet_id.as_str(), "col": col, "mappings": mappings }),
        })
    }

    /// Emit a `"table.setCategoricalOrder"` command intent for `level_order`.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn build_order_command(&self, sheet_id: &SheetId) -> Option<ToolCommandIntent> {
        let col = self.selected_column?;
        Some(ToolCommandIntent {
            command_id: String::from("table.setCategoricalOrder"),
            params: json!({ "sheet_id": sheet_id.as_str(), "col": col, "order_spec": self.level_order }),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl GridViewState {
    /// Build the `MultipleVariables` role/type column header strip across all variables in `sheet`.
    #[must_use]
    pub fn variable_role_strip(&self, sheet: &DataSheet) -> Vec<VariableRoleHeader> {
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
            return Vec::new();
        };
        mv.variables.iter().enumerate().map(|(idx, var)| build_variable_role_header(idx, var)).collect()
    }
}

pub(super) fn role_short_label(role: VariableRole, inferred: bool) -> String {
    let base = match role {
        VariableRole::Continuous => "Continuous",
        VariableRole::Categorical => "Categorical",
        VariableRole::Label => "Label",
        VariableRole::Calculated => "Calculated",
    };
    if inferred && role != VariableRole::Calculated { format!("{base} (auto)") } else { String::from(base) }
}

pub(super) fn build_variable_role_header(col_index: usize, var: &curvebook_doc::VariableColumn) -> VariableRoleHeader {
    let is_calculated = matches!(var.source, VariableSource::Calculated { .. });
    let formula = match &var.source {
        VariableSource::Calculated { formula } => Some(formula.clone()),
        VariableSource::Entered => None,
    };
    let badge_color = match (var.role, var.role_inferred) {
        (VariableRole::Continuous, false) => Rgba8::rgb(29, 78, 216),
        (VariableRole::Continuous, true) => Rgba8::rgb(100, 116, 139),
        (VariableRole::Categorical, false) => Rgba8::rgb(124, 58, 237),
        (VariableRole::Categorical, true) => Rgba8::rgb(139, 92, 246),
        (VariableRole::Label, _) => Rgba8::rgb(71, 85, 105),
        (VariableRole::Calculated, _) => Rgba8::rgb(5, 150, 105),
    };
    VariableRoleHeader {
        col_index,
        title: var.title.clone(),
        role: var.role,
        role_inferred: var.role_inferred,
        is_calculated,
        formula,
        badge_text: role_short_label(var.role, var.role_inferred),
        badge_color,
    }
}
