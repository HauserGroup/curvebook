//! `MultipleVariables` role header strip & `Variables...` column-role, level-recoding, and
//! level-ordering editor model.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use curvebook_doc::{CategoricalLevelSummary, DataSheet, LevelOrderKind, LevelOrderSpec, SheetId, TableArchetype, VariableRole, VariableSource};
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
    #[serde(default)]
    pub open_sheet_id: Option<SheetId>,
    pub selected_column: Option<usize>,
    pub pending_role: Option<VariableRole>,
    pub recode_mappings: Vec<(String, String)>,
    #[serde(default)]
    pub staged_recodes_by_col: BTreeMap<usize, Vec<(String, String)>>,
    pub level_order: LevelOrderSpec,
    pub ordered_levels: Vec<CategoricalLevelSummary>,
}

impl VariablesDialogState {
    /// Open and populate the inspector for `col_idx` on `sheet`.
    ///
    /// Preserves staged `recode_mappings` per variable while switching columns within the same
    /// open `Manage Variables...` session (`CB-1838`), and clears stale mappings on fresh open or
    /// sheet switch.
    pub fn open_for_column(&mut self, sheet: &DataSheet, col_idx: usize) {
        let same_open_session = self.open && self.open_sheet_id.as_ref() == Some(&sheet.id);
        if same_open_session {
            if let Some(prev_col) = self.selected_column
                && prev_col != col_idx
            {
                if self.recode_mappings.is_empty() {
                    self.staged_recodes_by_col.remove(&prev_col);
                } else {
                    let prev_mappings = std::mem::take(&mut self.recode_mappings);
                    self.staged_recodes_by_col.insert(prev_col, prev_mappings);
                }
                self.recode_mappings = self.staged_recodes_by_col.remove(&col_idx).unwrap_or_default();
            }
        } else {
            self.recode_mappings.clear();
            self.staged_recodes_by_col.clear();
            self.open_sheet_id = Some(sheet.id.clone());
        }
        self.open = true;
        self.selected_column = Some(col_idx);
        self.sync_from_sheet(sheet);
    }

    /// Return all staged recode mappings across every variable column in this session (`CB-1838`).
    #[must_use]
    pub fn all_staged_recodes_by_col(&self) -> BTreeMap<usize, Vec<(String, String)>> {
        let mut out = self.staged_recodes_by_col.clone();
        if let Some(col) = self.selected_column
            && !self.recode_mappings.is_empty()
        {
            out.insert(col, self.recode_mappings.clone());
        }
        out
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

    /// Preview recoding impact without mutating `sheet` or cloning `VariableColumn`, returning
    /// `(changed_cells, resulting_levels)`.
    #[must_use]
    pub fn preview_recode(&self, sheet: &DataSheet) -> Option<(usize, Vec<CategoricalLevelSummary>)> {
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
            return None;
        };
        let col_idx = self.selected_column?;
        let col = mv.variables.get(col_idx)?;

        let mut map: HashMap<&str, &str> = HashMap::with_capacity(self.recode_mappings.len());
        for (from, to) in &self.recode_mappings {
            let from_trimmed = from.trim();
            let to_trimmed = to.trim();
            if from_trimmed != to_trimmed {
                map.entry(from_trimmed).or_insert(to_trimmed);
            }
        }
        let mut effective_order = self.level_order.clone();
        if !self.recode_mappings.is_empty() {
            effective_order.recode_levels(&self.recode_mappings);
        }

        let mut edited = 0usize;
        let mut entries: Vec<(usize, CategoricalLevelSummary)> = Vec::new();
        let mut index_by_level: HashMap<String, usize> = HashMap::new();
        for cell in &col.cells {
            let Some(raw_tok) = cell.value.categorical_token() else {
                continue;
            };
            let effective_tok: Cow<'_, str> = if let Some(&replacement) = map.get(raw_tok.as_ref()) {
                edited += 1;
                if replacement.is_empty() {
                    continue;
                }
                Cow::Borrowed(replacement)
            } else {
                raw_tok
            };
            if let Some(&idx) = index_by_level.get(effective_tok.as_ref())
                && let Some((_, existing)) = entries.get_mut(idx)
            {
                if cell.excluded {
                    existing.excluded_count += 1;
                } else {
                    existing.included_count += 1;
                }
            } else {
                let rank = entries.len();
                let owned = effective_tok.into_owned();
                index_by_level.insert(owned.clone(), rank);
                entries.push((
                    rank,
                    CategoricalLevelSummary { level: owned, included_count: usize::from(!cell.excluded), excluded_count: usize::from(cell.excluded) },
                ));
            }
        }

        match &effective_order.order {
            LevelOrderKind::EntryOrder => {}
            LevelOrderKind::Alphabetical => {
                entries.sort_by(|(ra, a), (rb, b)| preview_natural_case_insensitive_cmp(&a.level, &b.level).then_with(|| ra.cmp(rb)));
            }
            LevelOrderKind::FrequencyDescending => {
                entries.sort_by(|(ra, a), (rb, b)| b.included_count.cmp(&a.included_count).then_with(|| ra.cmp(rb)));
            }
            LevelOrderKind::FrequencyAscending => {
                entries.sort_by(|(ra, a), (rb, b)| a.included_count.cmp(&b.included_count).then_with(|| ra.cmp(rb)));
            }
            LevelOrderKind::Explicit(order_list) => {
                let mut rank_by_level: HashMap<&str, usize> = HashMap::with_capacity(order_list.len());
                for (pos, level) in order_list.iter().enumerate() {
                    rank_by_level.entry(level.trim()).or_insert(pos);
                }
                entries.sort_by(|(ra, a), (rb, b)| {
                    let pa = rank_by_level.get(a.level.as_str()).copied();
                    let pb = rank_by_level.get(b.level.as_str()).copied();
                    match (pa, pb) {
                        (Some(ia), Some(ib)) => ia.cmp(&ib),
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => ra.cmp(rb),
                    }
                });
            }
        }

        let mut levels: Vec<CategoricalLevelSummary> = entries.into_iter().map(|(_, s)| s).collect();
        if effective_order.reversed {
            levels.reverse();
        }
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

fn preview_take_digit_prefix<'a>(rest: &mut &'a str) -> &'a str {
    let end = rest.bytes().take_while(u8::is_ascii_digit).count();
    let digits = rest.get(..end).unwrap_or("");
    *rest = rest.get(end..).unwrap_or("");
    digits
}

fn preview_natural_case_insensitive_cmp(a: &str, b: &str) -> Ordering {
    let mut ra = a;
    let mut rb = b;
    loop {
        match (ra.chars().next(), rb.chars().next()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let na = preview_take_digit_prefix(&mut ra);
                let nb = preview_take_digit_prefix(&mut rb);
                let sa = na.trim_start_matches('0');
                let sb = nb.trim_start_matches('0');
                let ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                ra = ra.get(ca.len_utf8()..).unwrap_or("");
                rb = rb.get(cb.len_utf8()..).unwrap_or("");
                let ord = ca.to_lowercase().cmp(cb.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, TableArchetype, VariableRole};

    use super::*;

    #[test]
    fn switching_variable_preserves_staged_recodes_until_closed_cb1838() {
        let mut mv = MultipleVariablesTable::new(2, 2).expect("mv");
        mv.variables[0].title = String::from("Treatment");
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[0].cells = vec![Cell::text("Ctrl"), Cell::text("Drug")].into();
        mv.variables[1].title = String::from("Sex");
        mv.variables[1].lock_role(VariableRole::Categorical);
        mv.variables[1].cells = vec![Cell::text("F"), Cell::text("M")].into();
        let ds = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds");

        let mut vd = VariablesDialogState::default();
        vd.open_for_column(&ds, 0);
        vd.add_recode_mapping("Ctrl", "Control");
        assert_eq!(vd.recode_mappings, vec![(String::from("Ctrl"), String::from("Control"))]);

        // Switch to variable 1, stage a recode, switch back to 0: both columns' staged recodes survive.
        vd.open_for_column(&ds, 1);
        assert!(vd.recode_mappings.is_empty());
        vd.add_recode_mapping("F", "Female");
        let all = vd.all_staged_recodes_by_col();
        assert_eq!(all.get(&0), Some(&vec![(String::from("Ctrl"), String::from("Control"))]));
        assert_eq!(all.get(&1), Some(&vec![(String::from("F"), String::from("Female"))]));

        vd.open_for_column(&ds, 0);
        assert_eq!(vd.recode_mappings, vec![(String::from("Ctrl"), String::from("Control"))]);

        // Closing and reopening clears staged recodes.
        vd.open = false;
        vd.open_for_column(&ds, 0);
        assert!(vd.all_staged_recodes_by_col().is_empty());
    }
}
