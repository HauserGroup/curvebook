//! Column mapping plans for table archetype conversions and column insertions.

use std::collections::{HashMap, HashSet};

use curvebook_doc::{
    CellCoord, DataSetColumn, DataSheet, MAX_DATA_SETS, MultipleVariablesTable, SheetCellRange, SubcolumnMode, TableArchetype, TableKind,
    VariableRole, XColumnMode,
};
use curvebook_transform::TargetArchetypeKind;

/// Typed warning emitted when matching columns between two same-kind tables
/// (`sheet.applyPipeline` or `table.importCsv` with `replace: true`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SameKindColumnMatchWarning {
    PositionalFallback {
        table_kind: TableKind,
        target_sheet_id: String,
        pairs: Vec<(usize, String, String)>,
    },
    ColumnCountChanged {
        table_kind: TableKind,
        target_sheet_id: String,
        source_cols: usize,
        target_cols: usize,
        added_target_titles: Vec<String>,
        unmatched_source_titles: Vec<String>,
    },
}

impl SameKindColumnMatchWarning {
    pub(crate) fn into_message(self) -> String {
        match self {
            Self::PositionalFallback { table_kind, target_sheet_id, pairs } => {
                let mapped: Vec<String> = pairs.into_iter().map(|(idx, src, dst)| format!("`{src}` -> `{dst}` (col {idx})")).collect();
                format!(
                    "{} table `{target_sheet_id}`: fell back to positional column matching because source title(s) had no unique match in target: {}",
                    table_kind.label(),
                    mapped.join(", ")
                )
            }
            Self::ColumnCountChanged { table_kind, target_sheet_id, source_cols, target_cols, added_target_titles, unmatched_source_titles } => {
                let mut details = Vec::new();
                if !added_target_titles.is_empty() {
                    let listed: Vec<String> = added_target_titles.into_iter().map(|t| format!("`{t}`")).collect();
                    details.push(format!("added: {}", listed.join(", ")));
                }
                if !unmatched_source_titles.is_empty() {
                    let listed: Vec<String> = unmatched_source_titles.into_iter().map(|t| format!("`{t}`")).collect();
                    details.push(format!("unmatched: {}", listed.join(", ")));
                }
                let detail_suffix = if details.is_empty() { String::new() } else { format!(" ({})", details.join("; ")) };
                if source_cols != target_cols {
                    format!(
                        "{} table `{target_sheet_id}`: column count changed from {source_cols} to {target_cols}{detail_suffix}",
                        table_kind.label()
                    )
                } else {
                    format!(
                        "{} table `{target_sheet_id}`: source column title(s) changed without matching all columns{detail_suffix}",
                        table_kind.label()
                    )
                }
            }
        }
    }
}

fn archetype_column_titles(arch: &TableArchetype) -> Vec<&str> {
    match arch {
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::Xy(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.title.as_str()).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|c| c.title.as_str()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::MultipleVariables(mv) => mv.variables.iter().map(|v| v.title.as_str()).collect(),
    }
}

fn display_col_label(raw: &str, index: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() { format!("col {index}") } else { trimmed.to_owned() }
}

#[derive(Debug, Clone)]
pub(crate) enum ColMapTarget {
    Exact(usize),
    Expanded(Vec<usize>),
    MovedToX,
    Unmappable,
}

#[derive(Debug, Clone)]
pub(crate) struct ConversionColPlan {
    pub(crate) cols: Vec<ColMapTarget>,
    pub(super) x_injected_at_col0: bool,
    pub(super) preserves_cell_shape: bool,
    pub(super) transposes_row_subcol: bool,
    pub(super) drop_stale_annotations_on_unmappable: bool,
    pub(crate) target_table_kind: TableKind,
    pub(crate) converted_col_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MvColClass {
    Categorical,
    Label,
    Numeric,
}

fn classify_mv_cols_for_plan(mv: &MultipleVariablesTable) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    let mut cat = Vec::new();
    let mut label = Vec::new();
    let mut num = Vec::new();
    for (i, var) in mv.variables.iter().enumerate() {
        let cls = if var.role == VariableRole::Categorical {
            MvColClass::Categorical
        } else if var.role == VariableRole::Label {
            MvColClass::Label
        } else if var.role_inferred && var.cells.iter().any(|c| !c.is_empty() && matches!(c.value, curvebook_doc::CellValue::Text(_))) {
            MvColClass::Categorical
        } else {
            MvColClass::Numeric
        };
        match cls {
            MvColClass::Categorical => cat.push(i),
            MvColClass::Label => label.push(i),
            MvColClass::Numeric => num.push(i),
        }
    }
    (cat, label, num)
}

const fn target_table_kind_from(target: TargetArchetypeKind) -> TableKind {
    match target {
        TargetArchetypeKind::Column => TableKind::Column,
        TargetArchetypeKind::Grouped => TableKind::Grouped,
        TargetArchetypeKind::Xy => TableKind::Xy,
        TargetArchetypeKind::MultipleVariables => TableKind::MultipleVariables,
        TargetArchetypeKind::Contingency => TableKind::Contingency,
    }
}

impl ConversionColPlan {
    /// New position of a column that the study design refers to, or `None` when it is gone.
    pub(crate) fn study_design_column(&self, col: usize) -> Option<usize> {
        match self.cols.get(col)? {
            ColMapTarget::Exact(new_col) => Some(*new_col),
            ColMapTarget::Expanded(new_cols) => new_cols.first().copied(),
            ColMapTarget::MovedToX | ColMapTarget::Unmappable => None,
        }
    }

    /// Build a column-index mapping from `donor` to an already-populated `target` of the same [`TableKind`].
    ///
    /// Matches columns by unique trimmed case-insensitive header title first across all table kinds
    /// (ignoring blank headers and generic `"Var N"` placeholders on [`TableArchetype::MultipleVariables`]).
    /// Falls back to positional matching only for unmatched donor columns whose positional slot is
    /// still free, emitting explicit typed warnings (`SameKindColumnMatchWarning`) whenever positional
    /// fallback occurs or the column count / matched membership changes (`F25`).
    pub(crate) fn between_same_kind_sheets(donor: &DataSheet, target: &DataSheet) -> (Self, Vec<String>) {
        let donor_titles = archetype_column_titles(&donor.archetype);
        let target_titles = archetype_column_titles(&target.archetype);
        let donor_cols = donor_titles.len();
        let target_cols = target_titles.len();
        let target_table_kind = target.kind();
        let is_mv = matches!(target.archetype, TableArchetype::MultipleVariables(_));
        let mut cols = vec![ColMapTarget::Unmappable; donor_cols];
        let mut used_target: HashSet<usize> = HashSet::new();

        let norm_title = |raw: &str| -> Option<String> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            let lower = trimmed.to_lowercase();
            if is_mv
                && let Some(rest) = lower.strip_prefix("var ")
                && !rest.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            Some(lower)
        };

        let mut target_counts: HashMap<String, usize> = HashMap::new();
        for &raw in &target_titles {
            if let Some(key) = norm_title(raw) {
                *target_counts.entry(key).or_insert(0) += 1;
            }
        }
        let mut donor_counts: HashMap<String, usize> = HashMap::new();
        for &raw in &donor_titles {
            if let Some(key) = norm_title(raw) {
                *donor_counts.entry(key).or_insert(0) += 1;
            }
        }

        // Pass 1: unique trimmed case-insensitive title match.
        for (di, &d_raw) in donor_titles.iter().enumerate() {
            let Some(key) = norm_title(d_raw) else {
                continue;
            };
            if donor_counts.get(&key).copied().unwrap_or(0) == 1
                && target_counts.get(&key).copied().unwrap_or(0) == 1
                && let Some(ti) = target_titles
                    .iter()
                    .enumerate()
                    .position(|(idx, &t_raw)| !used_target.contains(&idx) && norm_title(t_raw).as_deref() == Some(key.as_str()))
                && let Some(slot) = cols.get_mut(di)
            {
                *slot = ColMapTarget::Exact(ti);
                used_target.insert(ti);
            }
        }

        // Pass 2: positional fallback for unmatched donor columns whose target index is still free.
        let mut fallback_pairs: Vec<(usize, String, String)> = Vec::new();
        for (di, &d_raw) in donor_titles.iter().enumerate() {
            if !matches!(cols.get(di), Some(ColMapTarget::Unmappable)) {
                continue;
            }
            if di < target_cols
                && !used_target.contains(&di)
                && let Some(slot) = cols.get_mut(di)
            {
                *slot = ColMapTarget::Exact(di);
                used_target.insert(di);
                let t_raw = target_titles.get(di).copied().unwrap_or("");
                if norm_title(d_raw).is_some() || (!is_mv && !t_raw.trim().is_empty()) {
                    fallback_pairs.push((di, display_col_label(d_raw, di), display_col_label(t_raw, di)));
                }
            }
        }

        let mut typed_warnings: Vec<SameKindColumnMatchWarning> = Vec::new();
        if !fallback_pairs.is_empty() {
            typed_warnings.push(SameKindColumnMatchWarning::PositionalFallback {
                table_kind: target_table_kind,
                target_sheet_id: target.id.as_str().to_owned(),
                pairs: fallback_pairs,
            });
        }

        let unmatched_source_titles: Vec<String> = donor_titles
            .iter()
            .enumerate()
            .filter(|&(di, _)| matches!(cols.get(di), Some(ColMapTarget::Unmappable)))
            .map(|(di, &raw)| display_col_label(raw, di))
            .collect();
        let added_target_titles: Vec<String> =
            target_titles.iter().enumerate().filter(|&(ti, _)| !used_target.contains(&ti)).map(|(ti, &raw)| display_col_label(raw, ti)).collect();
        if donor_cols != target_cols || !unmatched_source_titles.is_empty() {
            typed_warnings.push(SameKindColumnMatchWarning::ColumnCountChanged {
                table_kind: target_table_kind,
                target_sheet_id: target.id.as_str().to_owned(),
                source_cols: donor_cols,
                target_cols,
                added_target_titles,
                unmatched_source_titles,
            });
        }

        let warnings = typed_warnings.into_iter().map(SameKindColumnMatchWarning::into_message).collect();
        (
            Self {
                cols,
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: target_cols,
            },
            warnings,
        )
    }

    pub(super) fn build(old_ds: &DataSheet, target: TargetArchetypeKind) -> Self {
        let old_cols = old_ds.archetype.column_count();
        let target_table_kind = target_table_kind_from(target);
        if old_ds.kind() == target_table_kind {
            return Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            };
        }
        match (&old_ds.archetype, target) {
            (TableArchetype::Column(_), TargetArchetypeKind::Grouped) => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            (TableArchetype::Grouped(grp), TargetArchetypeKind::Column) => Self::from_grouped_to_column(grp, target_table_kind),
            (TableArchetype::Column(_), TargetArchetypeKind::Xy) => {
                let cols = if old_cols == 1 {
                    vec![ColMapTarget::Exact(0)]
                } else {
                    std::iter::once(ColMapTarget::MovedToX).chain((0..old_cols.saturating_sub(1)).map(ColMapTarget::Exact)).collect()
                };
                Self {
                    cols,
                    x_injected_at_col0: false,
                    preserves_cell_shape: true,
                    transposes_row_subcol: false,
                    drop_stale_annotations_on_unmappable: false,
                    target_table_kind,
                    converted_col_count: if old_cols == 1 { 1 } else { old_cols.saturating_sub(1) },
                }
            }
            (TableArchetype::Xy(xy), TargetArchetypeKind::Column) => Self::from_xy_to_column(xy, target_table_kind),
            (TableArchetype::Grouped(_), TargetArchetypeKind::MultipleVariables) => Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 3,
            },
            (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Grouped) => Self::from_mv_to_grouped(mv, target_table_kind),
            (TableArchetype::Xy(xy), TargetArchetypeKind::MultipleVariables) => Self::from_xy_to_mv(xy, target_table_kind),
            (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Xy) => Self::from_mv_to_xy(mv, target_table_kind),
            (TableArchetype::Column(col), TargetArchetypeKind::MultipleVariables) => {
                let subs = col.subcolumn_mode.subcolumn_count();
                let cols = if subs <= 1 {
                    (0..old_cols).map(ColMapTarget::Exact).collect()
                } else {
                    (0..old_cols).map(|c| ColMapTarget::Expanded((c * subs..(c + 1) * subs).collect())).collect()
                };
                Self {
                    cols,
                    x_injected_at_col0: false,
                    preserves_cell_shape: subs <= 1,
                    transposes_row_subcol: false,
                    drop_stale_annotations_on_unmappable: false,
                    target_table_kind,
                    converted_col_count: old_cols.saturating_mul(subs),
                }
            }
            (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Column) => Self::from_mv_to_column(mv, target_table_kind),
            (TableArchetype::Grouped(_), TargetArchetypeKind::Xy) | (TableArchetype::Xy(_), TargetArchetypeKind::Grouped) => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            (TableArchetype::Column(_), TargetArchetypeKind::Contingency) => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            (TableArchetype::Grouped(grp), TargetArchetypeKind::Contingency) => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: grp.subcolumn_mode.subcolumn_count() <= 1,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            (TableArchetype::Xy(xy), TargetArchetypeKind::Contingency) => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: xy.y_subcolumn_mode.subcolumn_count() <= 1,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            (TableArchetype::MultipleVariables(mv), TargetArchetypeKind::Contingency) => Self::from_mv_to_contingency(mv, target_table_kind),
            _ => Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
        }
    }

    fn from_grouped_to_column(grp: &curvebook_doc::GroupedTable, target_table_kind: TableKind) -> Self {
        let old_cols = grp.data_sets.len();
        let rows = grp.data_sets.iter().map(DataSetColumn::row_count).max().unwrap_or(grp.row_titles.len()).max(grp.row_titles.len());
        match grp.subcolumn_mode {
            SubcolumnMode::Single
            | SubcolumnMode::RawReplicates(1)
            | SubcolumnMode::MeanSd
            | SubcolumnMode::MeanSem
            | SubcolumnMode::MeanSdN
            | SubcolumnMode::MeanSemN
            | SubcolumnMode::MeanCvN
            | SubcolumnMode::MeanLowHigh
            | SubcolumnMode::UpperLowerLimits
            | SubcolumnMode::MedianIqr => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            SubcolumnMode::RawReplicates(n) if n >= 2 && rows <= 1 => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: true,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
            SubcolumnMode::RawReplicates(n) if n >= 2 => {
                if let Some(total_cols) = old_cols.checked_mul(rows)
                    && total_cols <= MAX_DATA_SETS
                {
                    Self {
                        cols: (0..old_cols).map(|c| ColMapTarget::Expanded((c * rows..(c + 1) * rows).collect())).collect(),
                        x_injected_at_col0: false,
                        preserves_cell_shape: false,
                        transposes_row_subcol: true,
                        drop_stale_annotations_on_unmappable: false,
                        target_table_kind,
                        converted_col_count: total_cols,
                    }
                } else {
                    Self {
                        cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                        x_injected_at_col0: false,
                        preserves_cell_shape: false,
                        transposes_row_subcol: false,
                        drop_stale_annotations_on_unmappable: false,
                        target_table_kind,
                        converted_col_count: old_cols,
                    }
                }
            }
            _ => Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            },
        }
    }

    fn from_xy_to_column(xy: &curvebook_doc::XyTable, target_table_kind: TableKind) -> Self {
        let old_cols = xy.data_sets.len();
        if let SubcolumnMode::RawReplicates(n) = xy.y_subcolumn_mode
            && n >= 2
        {
            let needed = old_cols.checked_mul(n).and_then(|v| v.checked_add(1));
            if needed.is_some_and(|tot| tot <= MAX_DATA_SETS) {
                return Self {
                    cols: (0..old_cols).map(|c| ColMapTarget::Expanded((1 + c * n..1 + (c + 1) * n).collect())).collect(),
                    x_injected_at_col0: true,
                    preserves_cell_shape: false,
                    transposes_row_subcol: false,
                    drop_stale_annotations_on_unmappable: false,
                    target_table_kind,
                    converted_col_count: 1 + old_cols * n,
                };
            }
            return Self {
                cols: (0..old_cols).map(|c| ColMapTarget::Exact(1 + c)).collect(),
                x_injected_at_col0: true,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 1 + old_cols,
            };
        }
        if xy.y_subcolumn_mode.is_pre_summarized() {
            let matching_parametric = matches!(&xy.x_mode, XColumnMode::Numbers { subcolumn_mode } if *subcolumn_mode == xy.y_subcolumn_mode);
            if matching_parametric {
                return Self {
                    cols: (0..old_cols).map(|c| ColMapTarget::Exact(1 + c)).collect(),
                    x_injected_at_col0: true,
                    preserves_cell_shape: true,
                    transposes_row_subcol: false,
                    drop_stale_annotations_on_unmappable: false,
                    target_table_kind,
                    converted_col_count: 1 + old_cols,
                };
            }
            return Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            };
        }
        Self {
            cols: (0..old_cols).map(|c| ColMapTarget::Exact(1 + c)).collect(),
            x_injected_at_col0: true,
            preserves_cell_shape: true,
            transposes_row_subcol: false,
            drop_stale_annotations_on_unmappable: false,
            target_table_kind,
            converted_col_count: 1 + old_cols,
        }
    }

    fn from_mv_to_grouped(mv: &MultipleVariablesTable, target_table_kind: TableKind) -> Self {
        let old_cols = mv.variables.len();
        let (cat_cols, _, _) = classify_mv_cols_for_plan(mv);
        if cat_cols.is_empty() {
            Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            }
        } else {
            Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 1,
            }
        }
    }

    fn from_xy_to_mv(xy: &curvebook_doc::XyTable, target_table_kind: TableKind) -> Self {
        let old_cols = xy.data_sets.len();
        let x_subs = xy.x_mode.subcolumn_count();
        let y_subs = xy.y_subcolumn_mode.subcolumn_count();
        if xy.y_subcolumn_mode == SubcolumnMode::Single && x_subs <= 1 {
            return Self {
                cols: (0..old_cols).map(|c| ColMapTarget::Exact(1 + c)).collect(),
                x_injected_at_col0: true,
                preserves_cell_shape: true,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 1 + old_cols,
            };
        }
        if matches!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(n) if n >= 2) && x_subs <= 1 {
            return Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 4,
            };
        }
        let x_vars = if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) { 1 } else { x_subs };
        let cols = (0..old_cols)
            .map(|c| {
                let start = x_vars + c * y_subs;
                if y_subs <= 1 { ColMapTarget::Exact(start) } else { ColMapTarget::Expanded((start..start + y_subs).collect()) }
            })
            .collect();
        Self {
            cols,
            x_injected_at_col0: x_vars > 0,
            preserves_cell_shape: false,
            transposes_row_subcol: false,
            drop_stale_annotations_on_unmappable: false,
            target_table_kind,
            converted_col_count: x_vars + old_cols * y_subs,
        }
    }

    fn from_mv_to_xy(mv: &MultipleVariablesTable, target_table_kind: TableKind) -> Self {
        let old_cols = mv.variables.len();
        let (cat_cols, label_cols, num_cols) = classify_mv_cols_for_plan(mv);
        if cat_cols.len() == 1 && num_cols.len() >= 2 {
            return Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 1,
            };
        }
        let mut cols = vec![ColMapTarget::Unmappable; old_cols];
        if let [only_num] = num_cols.as_slice() {
            if let Some(slot) = cols.get_mut(*only_num) {
                *slot = ColMapTarget::Exact(0);
            }
            return Self {
                cols,
                x_injected_at_col0: false,
                preserves_cell_shape: cat_cols.is_empty() && label_cols.is_empty(),
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 1,
            };
        }
        if let Some((&first_num, rest_nums)) = num_cols.split_first()
            && !rest_nums.is_empty()
        {
            if let Some(slot) = cols.get_mut(first_num) {
                *slot = ColMapTarget::MovedToX;
            }
            for (yi, &nc) in rest_nums.iter().enumerate() {
                if let Some(slot) = cols.get_mut(nc) {
                    *slot = ColMapTarget::Exact(yi);
                }
            }
            return Self {
                cols,
                x_injected_at_col0: false,
                preserves_cell_shape: cat_cols.is_empty() && label_cols.is_empty(),
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: rest_nums.len(),
            };
        }
        Self {
            cols,
            x_injected_at_col0: false,
            preserves_cell_shape: false,
            transposes_row_subcol: false,
            drop_stale_annotations_on_unmappable: false,
            target_table_kind,
            converted_col_count: 1,
        }
    }

    fn from_mv_to_column(mv: &MultipleVariablesTable, target_table_kind: TableKind) -> Self {
        let old_cols = mv.variables.len();
        let (cat_cols, label_cols, num_cols) = classify_mv_cols_for_plan(mv);
        if cat_cols.len() == 1 && num_cols.len() == 1 && old_cols == 2 {
            Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 1,
            }
        } else {
            Self {
                cols: (0..old_cols).map(ColMapTarget::Exact).collect(),
                x_injected_at_col0: false,
                preserves_cell_shape: cat_cols.is_empty() && label_cols.is_empty(),
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: old_cols,
            }
        }
    }

    fn from_mv_to_contingency(mv: &MultipleVariablesTable, target_table_kind: TableKind) -> Self {
        let old_cols = mv.variables.len();
        let (cat_cols, label_cols, num_cols) = classify_mv_cols_for_plan(mv);
        let is_cross_tab = matches!(
            cat_cols.as_slice(),
            &[c0, c1]
                if mv.variables.get(c0).is_some_and(|v| v.role == VariableRole::Categorical)
                    && mv.variables.get(c1).is_some_and(|v| v.role == VariableRole::Categorical)
        ) && (num_cols.is_empty() || (num_cols.len() == 1 && old_cols == 3 + label_cols.len()));
        if is_cross_tab {
            return Self {
                cols: vec![ColMapTarget::Unmappable; old_cols],
                x_injected_at_col0: false,
                preserves_cell_shape: false,
                transposes_row_subcol: false,
                drop_stale_annotations_on_unmappable: false,
                target_table_kind,
                converted_col_count: 2,
            };
        }
        let mv_has_empty_row_titles = mv.row_titles.iter().all(|s| s.trim().is_empty());
        let label_col = label_cols.first().copied().filter(|_| label_cols.len() == 1 && !num_cols.is_empty() && mv_has_empty_row_titles);
        let data_indices: Vec<usize> = (0..old_cols).filter(|&i| Some(i) != label_col).collect();
        let mut cols = vec![ColMapTarget::Unmappable; old_cols];
        for (dst_c, &src_c) in data_indices.iter().enumerate() {
            if let Some(slot) = cols.get_mut(src_c) {
                *slot = ColMapTarget::Exact(dst_c);
            }
        }
        Self {
            cols,
            x_injected_at_col0: false,
            preserves_cell_shape: false,
            transposes_row_subcol: false,
            drop_stale_annotations_on_unmappable: false,
            target_table_kind,
            converted_col_count: data_indices.len().max(1),
        }
    }

    /// Whether comparison brackets keep their meaning: no column became X or was split up.
    pub(super) fn keeps_comparison_brackets(&self) -> bool {
        self.preserves_cell_shape && !self.x_injected_at_col0 && !self.cols.iter().any(|c| matches!(c, ColMapTarget::MovedToX))
    }

    pub(super) const fn oob_index(&self) -> usize {
        self.converted_col_count.saturating_add(1)
    }

    pub(super) fn all_unmappable(&self) -> bool {
        !self.cols.is_empty() && self.cols.iter().all(|c| matches!(c, ColMapTarget::Unmappable))
    }

    pub(super) fn map_one(&self, old_col: usize, role_desc: &str) -> Result<usize, String> {
        match self.cols.get(old_col) {
            Some(ColMapTarget::Exact(new_c)) => Ok(*new_c),
            Some(ColMapTarget::Expanded(vec)) => vec.first().copied().ok_or_else(|| format!("{role_desc} (col {old_col}) mapped to empty expansion")),
            Some(ColMapTarget::MovedToX) => Err(format!("{role_desc} (col {old_col}) moved into X/row-factor column")),
            Some(ColMapTarget::Unmappable) | None => Err(format!("{role_desc} (col {old_col}) cannot be mapped after conversion")),
        }
    }

    pub(super) fn map_one_or_oob(&self, col: &mut usize, role_desc: &str, err: &mut Option<String>) {
        match self.map_one(*col, role_desc) {
            Ok(nc) => *col = nc,
            Err(reason) => {
                *col = self.oob_index();
                if err.is_none() {
                    *err = Some(reason);
                }
            }
        }
    }

    pub(super) fn map_opt_or_oob(&self, opt: &mut Option<usize>, role_desc: &str, err: &mut Option<String>) {
        if let Some(col) = opt.as_mut() {
            self.map_one_or_oob(col, role_desc, err);
        }
    }

    pub(super) fn map_one_exact(&self, old_col: usize, role_desc: &str) -> Result<usize, String> {
        match self.cols.get(old_col) {
            Some(ColMapTarget::Exact(new_c)) => Ok(*new_c),
            Some(ColMapTarget::Expanded(_)) => Err(format!("{role_desc} (col {old_col}) was split into multiple columns by conversion")),
            Some(ColMapTarget::MovedToX) => Err(format!("{role_desc} (col {old_col}) moved into X/row-factor column")),
            Some(ColMapTarget::Unmappable) | None => Err(format!("{role_desc} (col {old_col}) cannot be mapped after conversion")),
        }
    }

    pub(super) fn map_one_exact_or_oob(&self, col: &mut usize, role_desc: &str, err: &mut Option<String>) {
        match self.map_one_exact(*col, role_desc) {
            Ok(nc) => *col = nc,
            Err(reason) => {
                *col = self.oob_index();
                if err.is_none() {
                    *err = Some(reason);
                }
            }
        }
    }

    pub(super) fn map_opt_exact_or_oob(&self, opt: &mut Option<usize>, role_desc: &str, err: &mut Option<String>) {
        if let Some(col) = opt.as_mut() {
            self.map_one_exact_or_oob(col, role_desc, err);
        }
    }

    fn map_col_list_inner(&self, cols: &[usize], role_desc: &str, mut oob_err: Option<&mut Option<String>>) -> Result<Vec<usize>, String> {
        let mut out = Vec::with_capacity(cols.len());
        let mut seen = HashSet::new();
        for &c in cols {
            match self.cols.get(c) {
                Some(ColMapTarget::Exact(new_c)) => {
                    if seen.insert(*new_c) {
                        out.push(*new_c);
                    }
                }
                Some(ColMapTarget::Expanded(vec)) => {
                    for &nc in vec {
                        if seen.insert(nc) {
                            out.push(nc);
                        }
                    }
                }
                Some(ColMapTarget::MovedToX) => {
                    let msg = format!("{role_desc} (col {c}) moved into X/row-factor column");
                    if let Some(err_slot) = oob_err.as_deref_mut() {
                        if err_slot.is_none() {
                            *err_slot = Some(msg);
                        }
                        out.push(self.oob_index());
                    } else {
                        return Err(msg);
                    }
                }
                Some(ColMapTarget::Unmappable) | None => {
                    let msg = format!("{role_desc} (col {c}) cannot be mapped after conversion");
                    if let Some(err_slot) = oob_err.as_deref_mut() {
                        if err_slot.is_none() {
                            *err_slot = Some(msg);
                        }
                        out.push(self.oob_index());
                    } else {
                        return Err(msg);
                    }
                }
            }
        }
        Ok(out)
    }

    pub(super) fn map_col_list(&self, cols: &[usize], role_desc: &str) -> Result<Vec<usize>, String> {
        self.map_col_list_inner(cols, role_desc, None)
    }

    pub(super) fn map_col_list_or_oob(&self, cols: &[usize], role_desc: &str, err: &mut Option<String>) -> Vec<usize> {
        self.map_col_list_inner(cols, role_desc, Some(err)).unwrap_or_default()
    }

    pub(super) fn map_selected_data_sets(&self, selected: &[usize]) -> Result<(Vec<usize>, Option<String>), String> {
        if self.all_unmappable() {
            return Err(String::from("all source columns were pivoted/restructured by conversion"));
        }
        if selected.is_empty() {
            if self.x_injected_at_col0 {
                let expanded = self.map_col_list(&(0..self.cols.len()).collect::<Vec<_>>(), "selected_data_sets")?;
                return Ok((expanded, None));
            }
            let moved_x: Vec<usize> = self.cols.iter().enumerate().filter_map(|(i, m)| matches!(m, ColMapTarget::MovedToX).then_some(i)).collect();
            let note = if moved_x.is_empty() {
                None
            } else {
                Some(format!("column(s) {moved_x:?} moved to X and are excluded from downstream `selected_data_sets: []`"))
            };
            return Ok((Vec::new(), note));
        }
        Ok((self.map_col_list(selected, "selected_data_sets")?, None))
    }

    pub(super) fn map_source_range(&self, range: SheetCellRange) -> Result<SheetCellRange, String> {
        let old_cols = self.cols.len();
        if range.start.col >= old_cols {
            return Err(format!("linked source start column {} is out of bounds", range.start.col));
        }
        if self.transposes_row_subcol {
            return Err(String::from("conversion transposed replicate subcolumns and rows; linked source range cannot preserve 2D layout"));
        }
        if range.start.col == 0 && range.end.col >= old_cols.saturating_sub(1) && range.end.col >= 1_000_000 {
            if self.all_unmappable() {
                return Err(String::from("open column range cannot survive pivoted table conversion"));
            }
            if self.cols.iter().any(|c| matches!(c, ColMapTarget::MovedToX | ColMapTarget::Unmappable)) {
                return Err(String::from("open column range included column dropped or moved to X"));
            }
            let start_col = usize::from(self.x_injected_at_col0);
            let any_expanded = self.cols.iter().any(|c| matches!(c, ColMapTarget::Expanded(_)));
            if any_expanded {
                if range.start.subcol > 0 {
                    return Err(String::from("open column range with non-zero start subcolumn cannot be mapped after column expansion"));
                }
                return Ok(SheetCellRange::new(CellCoord::new(range.start.row, start_col, 0), CellCoord::new(range.end.row, range.end.col, 0)));
            }
            return Ok(SheetCellRange::new(
                CellCoord::new(range.start.row, start_col, range.start.subcol),
                CellCoord::new(range.end.row, range.end.col, range.end.subcol),
            ));
        }

        let end_c = range.end.col.min(old_cols.saturating_sub(1));
        if range.start.col == end_c
            && let Some(ColMapTarget::Expanded(vec)) = self.cols.get(range.start.col)
        {
            if vec.is_empty() {
                return Err(format!("linked source column {} mapped to empty expansion", range.start.col));
            }
            let end_sub = range.end.subcol.min(vec.len().saturating_sub(1));
            if range.start.subcol > end_sub || range.start.subcol >= vec.len() {
                return Err(format!(
                    "linked source subcolumn range {}..={} on column {} is out of bounds after expansion",
                    range.start.subcol, range.end.subcol, range.start.col
                ));
            }
            let Some(span) = vec.get(range.start.subcol..=end_sub) else {
                return Err(format!(
                    "linked source subcolumn range {}..={} on column {} is out of bounds after expansion",
                    range.start.subcol, range.end.subcol, range.start.col
                ));
            };
            let min_c = *span.iter().min().ok_or_else(|| String::from("linked source range mapped to zero columns"))?;
            let max_c = *span.iter().max().ok_or_else(|| String::from("linked source range mapped to zero columns"))?;
            let unique_count: HashSet<usize> = span.iter().copied().collect();
            if unique_count.len() != max_c - min_c + 1 {
                return Err(String::from("linked source column range became non-contiguous after conversion"));
            }
            return Ok(SheetCellRange::new(CellCoord::new(range.start.row, min_c, 0), CellCoord::new(range.end.row, max_c, 0)));
        }

        let mut mapped = Vec::new();
        let mut seen = HashSet::new();
        let mut new_start_subcol = range.start.subcol;
        let mut new_end_subcol = range.end.subcol;
        for c in range.start.col..=end_c {
            match self.cols.get(c) {
                Some(ColMapTarget::Exact(new_c)) => {
                    if seen.insert(*new_c) {
                        mapped.push(*new_c);
                    }
                }
                Some(ColMapTarget::Expanded(vec)) => {
                    if vec.is_empty() {
                        return Err(format!("linked source range (col {c}) mapped to empty expansion"));
                    }
                    let slice = if c == range.start.col {
                        let Some(tail) = vec.get(range.start.subcol..) else {
                            return Err(format!("linked source start subcolumn {} on col {c} is out of bounds after expansion", range.start.subcol));
                        };
                        new_start_subcol = 0;
                        tail
                    } else if c == end_c {
                        let end_sub = range.end.subcol.min(vec.len().saturating_sub(1));
                        new_end_subcol = 0;
                        vec.get(..=end_sub).unwrap_or(vec.as_slice())
                    } else {
                        vec.as_slice()
                    };
                    for &nc in slice {
                        if seen.insert(nc) {
                            mapped.push(nc);
                        }
                    }
                }
                Some(ColMapTarget::MovedToX) => {
                    return Err(format!("linked source range (col {c}) moved into X/row-factor column"));
                }
                Some(ColMapTarget::Unmappable) | None => {
                    return Err(format!("linked source range (col {c}) cannot be mapped after conversion"));
                }
            }
        }
        let min_c = *mapped.iter().min().ok_or_else(|| String::from("linked source range mapped to zero columns"))?;
        let max_c = *mapped.iter().max().ok_or_else(|| String::from("linked source range mapped to zero columns"))?;
        let contiguous = mapped.len() == max_c - min_c + 1;
        if !contiguous {
            return Err(String::from("linked source column range became non-contiguous after conversion"));
        }
        Ok(SheetCellRange::new(CellCoord::new(range.start.row, min_c, new_start_subcol), CellCoord::new(range.end.row, max_c, new_end_subcol)))
    }

    pub(super) fn map_incoming_region_range(&self, range: SheetCellRange, old_cols: usize) -> Option<SheetCellRange> {
        if !self.preserves_cell_shape || range.start.col > range.end.col || range.start.col >= old_cols {
            return None;
        }
        let end_bound = range.end.col.min(old_cols.saturating_sub(1));
        let mut mapped = Vec::with_capacity(end_bound - range.start.col + 1);
        for c in range.start.col..=end_bound {
            match self.cols.get(c) {
                Some(ColMapTarget::Exact(new_c)) => mapped.push(*new_c),
                _ => return None,
            }
        }
        let first = *mapped.first()?;
        for (offset, &nc) in mapped.iter().enumerate() {
            if nc != first + offset {
                return None;
            }
        }
        let new_end_col = if range.end.col >= old_cols && range.end.col >= 1_000_000 {
            range.end.col
        } else if range.end.col >= old_cols {
            return None;
        } else {
            *mapped.last()?
        };
        Some(SheetCellRange::new(
            CellCoord::new(range.start.row, first, range.start.subcol),
            CellCoord::new(range.end.row, new_end_col, range.end.subcol),
        ))
    }
}
