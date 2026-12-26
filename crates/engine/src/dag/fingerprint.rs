//! Deterministic 128-bit input fingerprinting for early-cutoff DAG recalculation (`R37.3`).
//!
//! Before re-running an eligible `UpToDate` [`ResultSheet`], `recalc.rs` computes an
//! [`InputFingerprint`] covering every computational input that can affect its output
//! (`AnalysisSpec`, scoped upstream table data, resolved `HookSource` values, bound `InfoSheet`
//! constants, and control-normalisation provenance) while excluding purely non-computational
//! metadata (`floating_notes`, `color_tag`, display-only grid flags, and unanalyzed columns when
//! `selected_data_sets` restricts the analysis scope).

use std::collections::HashMap;

use curvebook_doc::analysis::AnalysisRecomputeStrategy;
use curvebook_doc::{
    AnalysisKind, Cell, CellValue, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, GroupedTable, HookSource, MultipleVariablesTable,
    NestedGroupColumn, NestedTable, PartsOfWholeTable, ProjectDocument, ResultSheet, SheetId, SurvivalTable, TableArchetype, VariableColumn, XyTable,
    analyzed_column_indices,
};

use super::recalc::resolve_origin_info_sheet_id;

/// 128-bit deterministic fingerprint of a [`ResultSheet`]'s computational inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct InputFingerprint([u64; 2]);

/// Non-persisted per-session cache mapping [`SheetId`] to the last [`InputFingerprint`] that
/// produced an [`curvebook_doc::ResultStatus::UpToDate`] [`ResultSheet`].
#[derive(Debug, Clone, Default)]
pub(crate) struct RecalcFingerprintCache {
    entries: HashMap<SheetId, InputFingerprint>,
}

impl RecalcFingerprintCache {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self { entries: HashMap::new() }
    }

    #[must_use]
    pub(crate) fn get(&self, id: &SheetId) -> Option<InputFingerprint> {
        self.entries.get(id).copied()
    }

    pub(crate) fn insert(&mut self, id: SheetId, fp: InputFingerprint) {
        self.entries.insert(id, fp);
    }

    pub(crate) fn remove(&mut self, id: &SheetId) {
        self.entries.remove(id);
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Pure-Rust, zero-dependency 128-bit domain-separated FNV-1a + SplitMix64 hasher.
struct FingerprintHasher {
    lo: u64,
    hi: u64,
}

impl FingerprintHasher {
    const FNV_OFFSET_LO: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_OFFSET_HI: u64 = 0x8422_2325_cbf2_9ce4;
    const FNV_PRIME_LO: u64 = 0x0000_0100_0000_01b3;
    const FNV_PRIME_HI: u64 = 0x0000_0100_0000_01b3;

    const fn new() -> Self {
        Self { lo: Self::FNV_OFFSET_LO, hi: Self::FNV_OFFSET_HI }
    }

    fn write_raw_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.lo ^= u64::from(b);
            self.lo = self.lo.wrapping_mul(Self::FNV_PRIME_LO);
            self.hi ^= u64::from(b.wrapping_add(0x9e));
            self.hi = self.hi.wrapping_mul(Self::FNV_PRIME_HI);
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_u64(bytes.len() as u64);
        self.write_raw_bytes(bytes);
    }

    fn write_tag(&mut self, tag: u8) {
        self.lo ^= u64::from(tag);
        self.lo = self.lo.wrapping_mul(Self::FNV_PRIME_LO);
        self.hi ^= u64::from(tag ^ 0xa5);
        self.hi = self.hi.wrapping_mul(Self::FNV_PRIME_HI);
    }

    fn write_bool(&mut self, value: bool) {
        self.write_tag(u8::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        for b in value.to_le_bytes() {
            self.lo ^= u64::from(b);
            self.lo = self.lo.wrapping_mul(Self::FNV_PRIME_LO);
            self.hi ^= u64::from(b.rotate_left(3));
            self.hi = self.hi.wrapping_mul(Self::FNV_PRIME_HI);
        }
    }

    fn write_i64(&mut self, value: i64) {
        self.write_u64(value.cast_unsigned());
    }

    fn write_opt_u8(&mut self, value: Option<u8>) {
        match value {
            Some(v) => {
                self.write_tag(1);
                self.write_tag(v);
            }
            None => self.write_tag(0),
        }
    }

    fn write_str(&mut self, s: &str) {
        self.write_bytes(s.as_bytes());
    }

    fn write_str_slice(&mut self, items: &[String]) {
        self.write_u64(items.len() as u64);
        for s in items {
            self.write_str(s);
        }
    }

    fn write_cell(&mut self, cell: &Cell) -> Option<()> {
        match &cell.value {
            CellValue::Empty => self.write_tag(0),
            CellValue::Number(v) => {
                if !v.is_finite() {
                    return None;
                }
                self.write_tag(1);
                self.write_u64(v.to_bits());
            }
            CellValue::Text(s) => {
                self.write_tag(2);
                self.write_str(s);
            }
        }
        self.write_bool(cell.excluded);
        Some(())
    }

    fn write_cell_slice(&mut self, cells: &[Cell]) -> Option<()> {
        self.write_u64(cells.len() as u64);
        for cell in cells {
            self.write_cell(cell)?;
        }
        Some(())
    }

    fn write_cell_grid(&mut self, rows: &[Vec<Cell>]) -> Option<()> {
        self.write_u64(rows.len() as u64);
        for row in rows {
            self.write_cell_slice(row)?;
        }
        Some(())
    }

    fn write_dataset_column(&mut self, col: &DataSetColumn) -> Option<()> {
        let DataSetColumn { title, subcolumn_titles, display_decimals, cells } = col;
        self.write_str(title);
        self.write_str_slice(subcolumn_titles);
        self.write_opt_u8(*display_decimals);
        self.write_cell_grid(cells)?;
        Some(())
    }

    fn write_dataset_columns(&mut self, cols: &[DataSetColumn]) -> Option<()> {
        self.write_u64(cols.len() as u64);
        for col in cols {
            self.write_dataset_column(col)?;
        }
        Some(())
    }

    fn write_json<T: serde::Serialize>(&mut self, value: &T) -> Option<()> {
        self.write_tag(0x4a);
        serde_json::to_writer(&mut *self, value).ok()?;
        self.write_tag(0x4b);
        Some(())
    }

    const fn splitmix64(mut x: u64) -> u64 {
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }

    const fn finish(self) -> InputFingerprint {
        let a = Self::splitmix64(self.lo ^ self.hi.rotate_left(17));
        let b = Self::splitmix64(self.hi ^ self.lo.rotate_right(23) ^ 0x9e37_79b9_7f4a_7c15);
        InputFingerprint([a, b])
    }
}

impl std::io::Write for FingerprintHasher {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.write_raw_bytes(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Return `true` when `strategy` is eligible for early-cutoff fingerprint caching.
#[must_use]
pub(crate) const fn strategy_supports_early_cutoff(strategy: AnalysisRecomputeStrategy) -> bool {
    matches!(
        strategy,
        AnalysisRecomputeStrategy::Stats
            | AnalysisRecomputeStrategy::Fit
            | AnalysisRecomputeStrategy::Transform
            | AnalysisRecomputeStrategy::PowerWithInfoHooks
    )
}

fn hash_selected_columns(hasher: &mut FingerprintHasher, data_sets: &[DataSetColumn], indices: &[usize]) -> Option<()> {
    hasher.write_u64(data_sets.len() as u64);
    hasher.write_u64(indices.len() as u64);
    for &idx in indices {
        hasher.write_u64(idx as u64);
        if let Some(col) = data_sets.get(idx) {
            hasher.write_tag(1);
            hasher.write_dataset_column(col)?;
        } else {
            hasher.write_tag(0);
        }
    }
    Some(())
}

fn hash_source_table(
    hasher: &mut FingerprintHasher,
    source_ds: &DataSheet,
    existing: &ResultSheet,
    strategy: AnalysisRecomputeStrategy,
) -> Option<()> {
    hasher.write_str(&source_ds.title);
    let include_transform_display_meta = matches!(strategy, AnalysisRecomputeStrategy::Transform);
    let can_scope_columns =
        matches!(strategy, AnalysisRecomputeStrategy::Stats | AnalysisRecomputeStrategy::Fit) && !existing.analysis.selected_data_sets.is_empty();

    match &source_ds.archetype {
        TableArchetype::Xy(xy) => {
            hasher.write_tag(1);
            let XyTable {
                x_title,
                x_subcolumn_titles,
                x_display_decimals,
                x_mode,
                x_cells,
                row_titles,
                row_titles_expanded,
                y_subcolumn_mode,
                data_sets,
            } = xy;
            hasher.write_str(x_title);
            hasher.write_str_slice(x_subcolumn_titles);
            if include_transform_display_meta {
                hasher.write_opt_u8(*x_display_decimals);
                hasher.write_bool(*row_titles_expanded);
            }
            hasher.write_json(x_mode)?;
            hasher.write_cell_grid(x_cells)?;
            hasher.write_str_slice(row_titles);
            hasher.write_json(y_subcolumn_mode)?;
            if can_scope_columns {
                let cols = analyzed_column_indices(source_ds, &existing.analysis);
                hash_selected_columns(hasher, data_sets, &cols)?;
            } else {
                hasher.write_dataset_columns(data_sets)?;
            }
        }
        TableArchetype::Column(col_table) => {
            hasher.write_tag(2);
            let ColumnTable { design_hint, subcolumn_mode, row_titles, row_titles_expanded, data_sets } = col_table;
            hasher.write_json(design_hint)?;
            hasher.write_json(subcolumn_mode)?;
            hasher.write_str_slice(row_titles);
            if include_transform_display_meta {
                hasher.write_bool(*row_titles_expanded);
            }
            if can_scope_columns {
                let cols = analyzed_column_indices(source_ds, &existing.analysis);
                hash_selected_columns(hasher, data_sets, &cols)?;
            } else {
                hasher.write_dataset_columns(data_sets)?;
            }
        }
        TableArchetype::Grouped(grouped) => {
            hasher.write_tag(3);
            let GroupedTable {
                row_factor_title,
                column_factor_title,
                row_titles,
                row_numeric_spacing,
                subcolumn_mode,
                replicate_stacking,
                three_way_grouping,
                data_sets,
            } = grouped;
            hasher.write_str(row_factor_title);
            hasher.write_str(column_factor_title);
            hasher.write_str_slice(row_titles);
            hasher.write_json(row_numeric_spacing)?;
            hasher.write_json(subcolumn_mode)?;
            if include_transform_display_meta {
                hasher.write_json(replicate_stacking)?;
            }
            hasher.write_json(three_way_grouping)?;
            if can_scope_columns {
                let cols = analyzed_column_indices(source_ds, &existing.analysis);
                hash_selected_columns(hasher, data_sets, &cols)?;
            } else {
                hasher.write_dataset_columns(data_sets)?;
            }
        }
        TableArchetype::Contingency(cont) => {
            hasher.write_tag(4);
            let ContingencyTable { row_factor_title, column_factor_title, row_titles, data_sets } = cont;
            hasher.write_str(row_factor_title);
            hasher.write_str(column_factor_title);
            hasher.write_str_slice(row_titles);
            hasher.write_dataset_columns(data_sets)?;
        }
        TableArchetype::Survival(surv) => {
            hasher.write_tag(5);
            let SurvivalTable { time_title, times, event_code, censored_code, row_titles, row_titles_expanded, cohorts } = surv;
            hasher.write_str(time_title);
            hasher.write_cell_slice(times)?;
            hasher.write_i64(*event_code);
            hasher.write_i64(*censored_code);
            hasher.write_str_slice(row_titles);
            if include_transform_display_meta {
                hasher.write_bool(*row_titles_expanded);
            }
            hasher.write_dataset_columns(cohorts)?;
        }
        TableArchetype::PartsOfWhole(pow) => {
            hasher.write_tag(6);
            let PartsOfWholeTable { slice_labels, data_sets } = pow;
            hasher.write_str_slice(slice_labels);
            hasher.write_dataset_columns(data_sets)?;
        }
        TableArchetype::MultipleVariables(mv) => {
            hasher.write_tag(7);
            let MultipleVariablesTable { row_titles, row_titles_expanded, variables } = mv;
            hasher.write_str_slice(row_titles);
            if include_transform_display_meta {
                hasher.write_bool(*row_titles_expanded);
            }
            hasher.write_u64(variables.len() as u64);
            for var in variables {
                let VariableColumn { title, role, role_inferred, source, level_order, display_decimals, cells } = var;
                hasher.write_str(title);
                hasher.write_json(role)?;
                hasher.write_bool(*role_inferred);
                hasher.write_json(source)?;
                hasher.write_json(level_order)?;
                hasher.write_opt_u8(*display_decimals);
                hasher.write_cell_slice(cells)?;
            }
        }
        TableArchetype::Nested(nested) => {
            hasher.write_tag(8);
            let NestedTable { row_titles, row_titles_expanded, groups } = nested;
            hasher.write_str_slice(row_titles);
            if include_transform_display_meta {
                hasher.write_bool(*row_titles_expanded);
            }
            hasher.write_u64(groups.len() as u64);
            for group in groups {
                let NestedGroupColumn { title, subcolumn_titles, cells } = group;
                hasher.write_str(title);
                hasher.write_str_slice(subcolumn_titles);
                hasher.write_cell_grid(cells)?;
            }
        }
    }
    Some(())
}

/// Compute a complete deterministic [`InputFingerprint`] for `existing` against `doc` and `source_ds`.
///
/// Returns `None` (fail-closed, forcing normal recomputation) if any input fails canonical
/// serialization (for example, non-finite float payloads).
pub(crate) fn compute_result_input_fingerprint(
    doc: &ProjectDocument,
    source_id: &SheetId,
    source_ds: &DataSheet,
    existing: &ResultSheet,
    strategy: AnalysisRecomputeStrategy,
) -> Option<InputFingerprint> {
    if !strategy_supports_early_cutoff(strategy) {
        return None;
    }

    let mut hasher = FingerprintHasher::new();
    hasher.write_str("curvebook.dag.recalc.v1");
    hasher.write_str(existing.id.as_str());
    hasher.write_str(existing.title());
    hasher.write_json(&existing.analysis)?;

    hash_source_table(&mut hasher, source_ds, existing, strategy)?;

    let primary_info_id = resolve_origin_info_sheet_id(doc, source_ds, &existing.analysis);
    let strategy_info_id = if strategy == AnalysisRecomputeStrategy::PowerWithInfoHooks
        && let AnalysisKind::PowerAnalysis(p_spec) = &existing.analysis.kind
    {
        p_spec.info_sheet_id.as_ref()
    } else {
        primary_info_id
    };
    if matches!(strategy, AnalysisRecomputeStrategy::Transform | AnalysisRecomputeStrategy::Fit | AnalysisRecomputeStrategy::PowerWithInfoHooks) {
        match strategy_info_id.and_then(|id| doc.info_sheet(id)) {
            Some(info) => {
                hasher.write_tag(1);
                hasher.write_str(info.id.as_str());
                hasher.write_json(&info.constants)?;
            }
            None => hasher.write_tag(0),
        }
    }

    for hook in existing.analysis.kind.hooked_sources() {
        match hook {
            HookSource::InfoConstant { info_sheet_id, constant_name } => {
                hasher.write_tag(10);
                hasher.write_str(&constant_name);
                let target_id = info_sheet_id.as_ref().or(primary_info_id);
                match target_id.and_then(|id| doc.info_sheet(id)) {
                    Some(info) => {
                        hasher.write_tag(1);
                        hasher.write_str(info.id.as_str());
                        hasher.write_json(&info.constants)?;
                    }
                    None => hasher.write_tag(0),
                }
            }
            HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } => {
                hasher.write_tag(11);
                hasher.write_str(result_sheet_id.as_str());
                hasher.write_str(&parameter_key);
                hasher.write_json(&data_set_index)?;
                match doc.result_sheet(&result_sheet_id) {
                    Some(rs) => {
                        hasher.write_tag(1);
                        hasher.write_json(&rs.status)?;
                        match rs.lookup_scalar(&parameter_key, data_set_index) {
                            Some(val) => {
                                hasher.write_tag(1);
                                hasher.write_u64(val.to_bits());
                            }
                            None => hasher.write_tag(0),
                        }
                    }
                    None => hasher.write_tag(0),
                }
            }
            HookSource::ColumnTitleValue { data_sheet_id, data_set_index } => {
                hasher.write_tag(12);
                hasher.write_str(data_sheet_id.as_str());
                hasher.write_u64(data_set_index as u64);
                let title = doc.data_sheet(&data_sheet_id).and_then(|ds| ds.archetype.column_title(data_set_index));
                match title {
                    Some(title) => {
                        hasher.write_tag(1);
                        hasher.write_str(title);
                    }
                    None => hasher.write_tag(0),
                }
            }
            HookSource::FileConstant(kind) => {
                hasher.write_tag(13);
                hasher.write_str(kind.token_key());
                hasher.write_u64(doc.data_sheets.len() as u64);
                hasher.write_u64(doc.graph_sheets.len() as u64);
            }
        }
    }

    let lineage = trace_control_normalisation_origin(doc, source_id);
    hasher.write_bool(lineage.any_control_baseline);
    hasher.write_bool(lineage.removes_control_variation);
    match lineage.origin_data {
        Some((raw_id, raw_title)) => {
            hasher.write_tag(1);
            hasher.write_str(raw_id.as_str());
            hasher.write_str(&raw_title);
        }
        None => hasher.write_tag(0),
    }

    Some(hasher.finish())
}

/// Summary of upstream control-baseline transforms reachable from an analysis source sheet.
pub(super) struct ControlNormLineage {
    /// Any upstream control-column baseline/normalization (including row-wise or paired ratios),
    /// used for the quiet one-sample `ControlNormalisedOneSample` note.
    pub(super) any_control_baseline: bool,
    /// Upstream grand-mean / single-summary control baseline (`NormalizeAnchor::ControlColumnMean`
    /// or `BaselineKind::ColumnsMean`) that collapses the control into a single scalar summary and
    /// removes control variation from downstream group comparisons (`#2.1`).
    pub(super) removes_control_variation: bool,
    /// Originating unnormalized raw [`DataSheet`] `(id, title)` if reachable.
    pub(super) origin_data: Option<(SheetId, String)>,
}

/// Trace whether `source_id` passes through an upstream control-normalisation transform and, when
/// so, return whether it removes control variation and the originating raw [`DataSheet`] `(id, title)`.
pub(super) fn trace_control_normalisation_origin(doc: &ProjectDocument, source_id: &SheetId) -> ControlNormLineage {
    use curvebook_doc::{AnalysisKind, BaselineKind, BaselineOperation, NormalizeAnchor, TransformAnalysisSpec};

    let mut visited: std::collections::HashSet<&SheetId> = std::collections::HashSet::new();
    let mut cursor = Some(source_id);
    let mut any_control_baseline = false;
    let mut removes_control_variation = false;
    let mut origin_data: Option<(SheetId, String)> = None;
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        if let Some(ds) = doc.data_sheet(sid) {
            origin_data = Some((ds.id.clone(), ds.title.clone()));
            break;
        }
        let Some(up) = doc.result_sheet(sid) else {
            break;
        };
        match &up.analysis.kind {
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. })
                if matches!(zero_anchor, NormalizeAnchor::ControlColumnMean { .. })
                    || matches!(hundred_anchor, NormalizeAnchor::ControlColumnMean { .. }) =>
            {
                any_control_baseline = true;
                removes_control_variation = true;
            }
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_columns,
                operation: BaselineOperation::Ratio | BaselineOperation::PercentChange | BaselineOperation::FractionalChange,
                baseline_kind,
                ..
            }) => match baseline_kind {
                // Grand-mean baseline collapses the control column to a single summary scalar.
                Some(BaselineKind::ColumnsMean(cols)) if !cols.is_empty() => {
                    any_control_baseline = true;
                    removes_control_variation = true;
                }
                // Row-wise and paired baselines divide each row by its own row's control, so
                // control variation remains in the resulting ratios/differences.
                None if !baseline_columns.is_empty() => {
                    any_control_baseline = true;
                }
                Some(BaselineKind::ColumnsRowWise(cols)) if !cols.is_empty() => {
                    any_control_baseline = true;
                }
                Some(BaselineKind::PairedEveryOtherColumn) => {
                    any_control_baseline = true;
                }
                None
                | Some(
                    BaselineKind::ColumnsMean(_)
                    | BaselineKind::ColumnsRowWise(_)
                    | BaselineKind::Constant(_)
                    | BaselineKind::RowRangeMean { .. }
                    | BaselineKind::FirstAndLastLinear { .. }
                    | BaselineKind::OlsLinearWithX { .. },
                ) => {}
            },
            _ => {}
        }
        cursor = up.analysis.source_sheet_id.as_ref();
    }
    ControlNormLineage { any_control_baseline, removes_control_variation, origin_data: if any_control_baseline { origin_data } else { None } }
}

/// Append or enrich non-blocking control-normalisation lineage checklist notes on downstream
/// one-sample tests (`ControlNormalisedOneSample`), two-group tests, one-way ANOVAs, and factorial
/// ANOVAs (`#2.1`, `SPA18`, `SP10.3`).
pub(super) fn maybe_append_control_normalisation_notes(
    doc: &ProjectDocument,
    source_id: &SheetId,
    spec: &curvebook_doc::AnalysisSpec,
    rs: &mut curvebook_doc::ResultSheet,
) {
    use curvebook_doc::{AnalysisKind, ChecklistItem, ChecklistStatus, TwoGroupMethod};

    let lineage = trace_control_normalisation_origin(doc, source_id);
    if !lineage.any_control_baseline {
        return;
    }

    let is_one_sample = matches!(
        &spec.kind,
        AnalysisKind::TwoGroupComparison(s)
            if matches!(s.method, TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. })
    );
    if is_one_sample {
        if rs.checklist.iter().any(|c| c.diagnostic_metric.as_deref() == Some("ControlNormalisedOneSample")) {
            return;
        }
        rs.checklist.push(ChecklistItem {
            assumption: String::from("Control-normalised one-sample test"),
            status: ChecklistStatus::Info,
            explanation: String::from("The control's own variation isn't in this test. Comparing with the control directly would include it."),
            diagnostic_metric: Some(String::from("ControlNormalisedOneSample")),
            remediation: None,
        });
        return;
    }

    if !lineage.removes_control_variation {
        return;
    }

    let is_group_comparison =
        matches!(&spec.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_) | AnalysisKind::FactorialAnova(_));
    if !is_group_comparison {
        return;
    }

    let raw_ref = match lineage.origin_data {
        Some((_, raw_title)) if !raw_title.trim().is_empty() => format!("the unnormalized raw source sheet \"{raw_title}\""),
        _ => String::from("the unnormalized raw source sheet"),
    };
    let lineage_sentence = format!(
        "Control variation was removed by upstream control normalization. Analyzing {raw_ref} directly with a paired, blocked, or ratio analysis preserves the control group's variation."
    );
    if let Some(zv_item) = rs.checklist.iter_mut().find(|c| c.assumption == curvebook_stats::common::ZERO_VARIANCE_GROUP_TITLE) {
        if !zv_item.explanation.contains("Control variation was removed by upstream control normalization") {
            zv_item.explanation.push(' ');
            zv_item.explanation.push_str(&lineage_sentence);
        }
        return;
    }
    if rs.checklist.iter().any(|c| c.assumption == "Control-normalized source data") {
        return;
    }
    rs.checklist.push(ChecklistItem {
        assumption: String::from("Control-normalized source data"),
        status: ChecklistStatus::Warn,
        explanation: lineage_sentence,
        diagnostic_metric: Some(String::from("Upstream control normalization")),
        remediation: None,
    });
}
