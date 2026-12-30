//! Commit intent synthesis and auxiliary diagnostic/ranked graph creation for edited analyses.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellValue, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, MultivariateSpec, ProjectDocument, SheetId,
    TwoGroupMethod,
};
use curvebook_tools::ToolCommandIntent;
use serde_json::json;

use super::EditAnalysisParametersState;

fn unique_sheet_id(doc: &ProjectDocument, base_id: &str) -> Option<String> {
    let mut cand = base_id.to_owned();
    let mut suffix = 2_usize;
    while let Ok(sid) = SheetId::try_new(cand.as_str())
        && doc.sheet_section(&sid).is_some()
    {
        cand = format!("{base_id}_{suffix}");
        suffix += 1;
    }
    SheetId::try_new(cand.as_str()).is_ok().then_some(cand)
}

fn push_linked_graph_if_missing(intents: &mut Vec<ToolCommandIntent>, doc: Option<&ProjectDocument>, source_id: &SheetId, kind: GraphKind) {
    let exists = doc.is_some_and(|d| d.graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == *source_id && g.spec.kind == kind));
    if !exists {
        intents.push(ToolCommandIntent::new("graph.create", json!({ "data_sheet_id": source_id.as_str(), "kind": kind, "initialized": true })));
    }
}

fn assign_midranks(entries: &mut [(usize, usize, f64)]) -> Vec<serde_json::Value> {
    entries.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut edits = Vec::with_capacity(entries.len());
    let mut i = 0usize;
    while let Some(&(_, _, val_i)) = entries.get(i) {
        let mut j = i + 1;
        while entries.get(j).is_some_and(|e| e.2 == val_i) {
            j += 1;
        }
        let midrank = ((i + 1) + j) as f64 / 2.0;
        if let Some(group) = entries.get(i..j) {
            for &(out_col, row_idx, _) in group {
                edits.push(json!({ "row": row_idx, "col": out_col, "subcol": 0, "value": midrank }));
            }
        }
        i = j;
    }
    edits
}

fn active_col_value(col_table: &ColumnTable, col_idx: usize, row_idx: usize) -> Option<f64> {
    let cell = col_table.data_sets.get(col_idx)?.cells.get(row_idx)?.first()?;
    if cell.excluded {
        return None;
    }
    match cell.value {
        CellValue::Number(v) if v.is_finite() => Some(v),
        _ => None,
    }
}

fn push_ranked_column_graph(
    intents: &mut Vec<ToolCommandIntent>,
    doc: &ProjectDocument,
    source_ds: &DataSheet,
    col_table: &ColumnTable,
    spec: &AnalysisSpec,
    graph_base_id: &str,
    rank_title: String,
) {
    let two_method = match &spec.kind {
        AnalysisKind::TwoGroupComparison(two) => two.method,
        _ => TwoGroupMethod::MannWhitneyU,
    };
    let Some(rank_graph_id) = unique_sheet_id(doc, graph_base_id) else {
        return;
    };
    let rank_data_base = format!("{}_ranks_data", source_ds.id.as_str());
    let Some(rank_data_id) = unique_sheet_id(doc, &rank_data_base) else {
        return;
    };
    let analyzed_cols: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..col_table.data_sets.len()).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&c| c < col_table.data_sets.len()).collect()
    };

    let (col_titles, max_rows, edits): (Vec<String>, usize, Vec<serde_json::Value>) = match two_method {
        TwoGroupMethod::WilcoxonSignedRank => {
            // Rank all paired absolute differences |A - B| including exact zeros (Pratt 1959),
            // then discard zero-difference ranks and separate positive (W+) vs negative (W-) ranks
            // so the graphed columns sum to the reported W+ and W- (CB-1938).
            let mut entries: Vec<(Option<(usize, usize)>, f64)> = Vec::new();
            let mut pos_row = 0usize;
            let mut neg_row = 0usize;
            if let (Some(&col_a), Some(&col_b)) = (analyzed_cols.first(), analyzed_cols.get(1)) {
                let rows =
                    col_table.data_sets.get(col_a).map_or(0, |c| c.cells.len()).max(col_table.data_sets.get(col_b).map_or(0, |c| c.cells.len()));
                for r in 0..rows {
                    if let (Some(a), Some(b)) = (active_col_value(col_table, col_a, r), active_col_value(col_table, col_b, r)) {
                        // Same sign convention as the test itself, so the columns sum to the reported W+ and W-.
                        let diff = a - b;
                        if diff > 0.0 {
                            entries.push((Some((0, pos_row)), diff.abs()));
                            pos_row += 1;
                        } else if diff < 0.0 {
                            entries.push((Some((1, neg_row)), diff.abs()));
                            neg_row += 1;
                        } else {
                            // Pratt (1959): include zero differences in the ranking pool, then discard their ranks.
                            entries.push((None, 0.0));
                        }
                    }
                }
            }
            entries.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut edits = Vec::with_capacity(pos_row + neg_row);
            let mut i = 0usize;
            while let Some(&(_, val_i)) = entries.get(i) {
                let mut j = i + 1;
                while entries.get(j).is_some_and(|e| e.1 == val_i) {
                    j += 1;
                }
                let midrank = ((i + 1) + j) as f64 / 2.0;
                if let Some(group) = entries.get(i..j) {
                    for &(target, _) in group {
                        if let Some((out_col, row_idx)) = target {
                            edits.push(json!({ "row": row_idx, "col": out_col, "subcol": 0, "value": midrank }));
                        }
                    }
                }
                i = j;
            }
            (vec![String::from("Positive |Diff| Ranks (W+)"), String::from("Negative |Diff| Ranks (W-)")], pos_row.max(neg_row), edits)
        }
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => {
            // Rank non-zero |x - hypothetical| within each analyzed column, signed by direction relative to hypothetical (CB-1938).
            let mut col_titles = Vec::with_capacity(analyzed_cols.len());
            let mut edits = Vec::new();
            let mut max_rows = 0usize;
            for (out_col, &src_col) in analyzed_cols.iter().enumerate() {
                let Some(col) = col_table.data_sets.get(src_col) else {
                    continue;
                };
                col_titles.push(format!("{} (Signed |Diff| Ranks)", col.title));
                let mut col_entries: Vec<(usize, usize, f64, f64)> = Vec::new();
                let mut out_row = 0usize;
                for row_idx in 0..col.cells.len() {
                    if let Some(v) = active_col_value(col_table, src_col, row_idx) {
                        let diff = v - hypothetical;
                        if diff != 0.0 {
                            col_entries.push((out_col, out_row, diff.abs(), diff.signum()));
                            out_row += 1;
                        }
                    }
                }
                max_rows = max_rows.max(out_row);
                col_entries.sort_by(|a, b| a.2.total_cmp(&b.2));
                let mut i = 0usize;
                while let Some(&(_, _, val_i, _)) = col_entries.get(i) {
                    let mut j = i + 1;
                    while col_entries.get(j).is_some_and(|e| e.2 == val_i) {
                        j += 1;
                    }
                    let midrank = ((i + 1) + j) as f64 / 2.0;
                    if let Some(group) = col_entries.get(i..j) {
                        for &(c, r, _, sign) in group {
                            edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": sign * midrank }));
                        }
                    }
                    i = j;
                }
            }
            (col_titles, max_rows, edits)
        }
        _ => {
            let mut entries: Vec<(usize, usize, f64)> = Vec::new();
            let mut max_rows = 0usize;
            let mut col_titles = Vec::with_capacity(analyzed_cols.len());
            for (out_col, &src_col) in analyzed_cols.iter().enumerate() {
                let Some(col) = col_table.data_sets.get(src_col) else {
                    continue;
                };
                col_titles.push(col.title.clone());
                max_rows = max_rows.max(col.cells.len());
                for row_idx in 0..col.cells.len() {
                    if let Some(v) = active_col_value(col_table, src_col, row_idx) {
                        entries.push((out_col, row_idx, v));
                    }
                }
            }
            let edits = assign_midranks(&mut entries);
            (col_titles, max_rows, edits)
        }
    };

    intents.push(ToolCommandIntent::new(
        "sheet.createData",
        json!({
            "sheet_id": rank_data_id,
            "kind": "column",
            "title": format!("{} (Ranks Data)", source_ds.title),
            "cols": col_titles.len().max(1),
            "rows": max_rows.max(1),
            "auto_graph": false,
        }),
    ));
    if !col_titles.is_empty() {
        intents.push(ToolCommandIntent::new("table.setTitles", json!({ "sheet_id": rank_data_id, "titles": col_titles })));
    }
    if !edits.is_empty() {
        intents.push(ToolCommandIntent::new("table.setCells", json!({ "sheet_id": rank_data_id, "edits": edits })));
    }
    intents.push(ToolCommandIntent::new(
        "graph.create",
        json!({
            "sheet_id": rank_graph_id,
            "data_sheet_id": rank_data_id,
            "kind": GraphKind::Column,
            "title": rank_title,
            "initialized": true,
        }),
    ));
    intents.push(ToolCommandIntent::new(
        "graph.setKind",
        json!({
            "sheet_id": rank_graph_id,
            "option_id": "col.aligned_dot",
            "kind": GraphKind::Column,
            "reset_series_style": true,
        }),
    ));
}

fn push_column_aux_graph(
    intents: &mut Vec<ToolCommandIntent>,
    doc: &ProjectDocument,
    src_id: &SheetId,
    base_id: &str,
    title: String,
    option_id: &str,
) {
    if let Some(cand) = unique_sheet_id(doc, base_id) {
        intents.push(ToolCommandIntent::new(
            "graph.create",
            json!({
                "sheet_id": cand,
                "data_sheet_id": src_id.as_str(),
                "kind": GraphKind::Column,
                "title": title,
                "initialized": true,
            }),
        ));
        intents.push(ToolCommandIntent::new(
            "graph.setKind",
            json!({
                "sheet_id": cand,
                "option_id": option_id,
                "kind": GraphKind::Column,
                "reset_series_style": true,
            }),
        ));
    }
}

impl EditAnalysisParametersState {
    /// Effective displayed title reflecting auto-title vs custom title rules.
    #[must_use]
    pub fn preview_title(&self) -> Option<&str> {
        self.draft.as_ref().map(AnalysisSpec::effective_title)
    }

    /// Emit declarative `analysis.updateParams` (existing sheet) or `analysis.run` (pending first-run create).
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let spec = self.draft.as_ref()?;
        let mut kind = spec.kind.clone();
        match &mut kind {
            AnalysisKind::NonlinearRegression(nl) => {
                if self.synced_diag_qq.is_some_and(|s| s != self.diag_qq_plot) {
                    nl.normality_of_residuals = self.diag_qq_plot;
                }
                if self.synced_diag_residuals.is_some_and(|s| s != self.diag_residuals_plot) {
                    nl.emit_residuals_tab = self.diag_residuals_plot;
                }
                if self.synced_diag_homoscedasticity.is_some_and(|s| s != self.diag_homoscedasticity) {
                    nl.homoscedasticity_test = self.diag_homoscedasticity;
                }
            }
            AnalysisKind::GeneralizedLinearModel(glm) if self.synced_diag_influence.is_some_and(|s| s != self.diag_influence_leverage) => {
                glm.compute_vif = self.diag_influence_leverage;
            }
            AnalysisKind::TwoGroupComparison(two) => {
                if let Some(eq) = &mut two.equivalence
                    && self.synced_equivalence_reason.as_ref() != Some(&eq.reason)
                {
                    eq.reason = eq.reason.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
                }
            }
            _ => {}
        }
        let mut payload = json!({
            "kind": kind,
            "confidence_percent": spec.confidence_level.percent(),
            "selected_data_sets": spec.selected_data_sets,
            "p_value_format": spec.p_value_format,
            "show_significance_stars": spec.show_significance_stars,
        });
        let map = payload.as_object_mut()?;
        if self.pending_create {
            map.insert(String::from("source_sheet_id"), json!(spec.source_sheet_id.as_ref()?.as_str()));
            if let Some(title) = &spec.custom_title {
                map.insert(String::from("title"), json!(title));
            }
            if let Some(unit) = &spec.experimental_unit {
                map.insert(String::from("experimental_unit"), json!(unit));
            }
            if let Some(est) = &spec.target_estimand {
                map.insert(String::from("target_estimand"), json!(est));
            }
            if let Some(intent) = spec.study_intent {
                map.insert(String::from("study_intent"), json!(intent));
            }
            if matches!(spec.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { .. })) {
                map.insert(String::from("pcr_outcome_column"), json!(self.mv_corr.pcr_outcome_column));
            }
            return Some(ToolCommandIntent::new("analysis.run", payload));
        }
        map.insert(String::from("sheet_id"), json!(self.result_sheet_id.as_ref()?.as_str()));
        map.insert(String::from("title"), json!(spec.custom_title));
        map.insert(String::from("experimental_unit"), json!(spec.experimental_unit));
        map.insert(String::from("target_estimand"), json!(spec.target_estimand));
        map.insert(String::from("study_intent"), json!(spec.study_intent));
        if matches!(spec.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { .. })) {
            map.insert(String::from("pcr_outcome_column"), json!(self.mv_corr.pcr_outcome_column));
        }
        Some(ToolCommandIntent::new("analysis.updateParams", payload))
    }

    /// Emit `analysis.updateParams` (or `analysis.run` in pending create mode) and, when
    /// `correlation_heatmap` is toggled on for a correlation matrix, spawn a linked
    /// `DiagnosticPlotKind::Heatmap` `GraphSheet` if none already points to `result_sheet_id`.
    #[must_use]
    pub fn commit_intents(&self, doc: Option<&ProjectDocument>) -> Vec<ToolCommandIntent> {
        let Some(primary) = self.commit_intent() else {
            return Vec::new();
        };
        let mut intents = vec![primary];
        if !self.pending_create
            && let (Some(id), Some(spec)) = (&self.result_sheet_id, &self.draft)
        {
            let linked_kind = match &spec.kind {
                AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. })
                    if self.mv_corr.correlation_heatmap && self.mv_corr.correlation_all_pairs =>
                {
                    Some(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap))
                }
                AnalysisKind::Multivariate(MultivariateSpec::Pca { .. }) if self.mv_corr.pca_biplot => {
                    Some(GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot))
                }
                AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. }) if self.mv_corr.clustering_dendrogram => {
                    Some(GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram))
                }
                AnalysisKind::CurveCalculus(_) if self.mv_corr.curve_calculus_create_graph => Some(GraphKind::Xy),
                _ => None,
            };
            if let Some(kind) = linked_kind {
                push_linked_graph_if_missing(&mut intents, doc, id, kind);
            }
        }
        if let (Some(spec), Some(d)) = (&self.draft, doc)
            && let AnalysisKind::TwoGroupComparison(two) = &spec.kind
            && let Some(src_id) = spec.source_sheet_id.as_ref()
            && let Some(source_ds) = d.data_sheet(src_id)
            && matches!(source_ds.archetype, curvebook_doc::TableArchetype::Column(_))
        {
            if self.graph_differences
                && crate::modal_predicates::r4_two_group_graph_differences(two.method).enabled
                && !d.graph_sheets.iter().any(|g| {
                    g.spec.primary_source_sheet_id == *src_id
                        && g.spec.series.iter().any(|s| matches!(s.gdo, curvebook_doc::GraphicalDataObject::BeforeAfterLines { .. }))
                })
            {
                push_column_aux_graph(
                    &mut intents,
                    d,
                    src_id,
                    &format!("{}_diff", src_id.as_str()),
                    format!("{} (Before-After)", source_ds.title),
                    "col.before_after",
                );
            }
            if self.graph_ranks
                && crate::modal_predicates::r4_two_group_nonparametric_options(two.method).enabled
                && let curvebook_doc::TableArchetype::Column(col_table) = &source_ds.archetype
            {
                let rank_title = format!("{} (Ranks)", source_ds.title);
                let base_id = format!("{}_ranks", src_id.as_str());
                let rank_data_id = format!("{}_ranks_data", src_id.as_str());
                let exists = d.graph_sheets.iter().any(|g| {
                    g.id.as_str() == base_id
                        || ((g.spec.primary_source_sheet_id == *src_id || g.spec.primary_source_sheet_id.as_str() == rank_data_id)
                            && (g.title == rank_title || g.spec.title == rank_title))
                });
                if !exists && !matches!(two.method, TwoGroupMethod::PairedSignTest) {
                    push_ranked_column_graph(&mut intents, d, source_ds, col_table, spec, &base_id, rank_title);
                }
            }
        }
        intents
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ColumnDesignHint, ResultSheet, TableArchetype, TwoGroupSpec};

    #[test]
    fn cb_1938_wilcoxon_graph_ranks_ranks_paired_absolute_differences_not_pooled_values() {
        let mut doc = ProjectDocument::new("Wilcoxon Ranks").expect("doc");
        let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 4).expect("col");
        // Differences (A - B, as the test computes them): -10, +2, -5, 0.
        // Pratt (1959) ranks all 4 |diffs| [0, 2, 5, 10] -> [1, 2, 3, 4], then discards zero's rank 1,
        // leaving W+ = [2] (sum 2) and W- = [3, 4] (sum 7).
        let pairs = [(100.0, 110.0), (50.0, 48.0), (10.0, 15.0), (20.0, 20.0)];
        let a_vals: Vec<f64> = pairs.iter().map(|&(a, _)| a).collect();
        let b_vals: Vec<f64> = pairs.iter().map(|&(_, b)| b).collect();
        for (r, (a, b)) in pairs.into_iter().enumerate() {
            col.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(a);
            col.data_sets[1].cells[r][0] = curvebook_doc::Cell::number(b);
        }
        doc.add_data_sheet(DataSheet::new("d-pair", "Paired", TableArchetype::Column(col)).expect("ds")).expect("add ds");

        let test_out = curvebook_stats::two_group::wilcoxon_matched_pairs(&a_vals, &b_vals, true, curvebook_math::ConfidenceLevel::default(), true)
            .expect("wilcoxon");

        let spec = AnalysisSpec::new(
            "res-w",
            "d-pair",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WilcoxonSignedRank, ..TwoGroupSpec::default() }),
        )
        .expect("spec");
        let rs = ResultSheet::new(spec).expect("rs");

        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&rs);
        ep.graph_ranks = true;
        let intents = ep.commit_intents(Some(&doc));
        let titles_intent = intents.iter().find(|i| i.command_id == "table.setTitles").expect("titles intent");
        assert_eq!(titles_intent.params["titles"], json!(["Positive |Diff| Ranks (W+)", "Negative |Diff| Ranks (W-)"]));
        let cells_intent = intents.iter().find(|i| i.command_id == "table.setCells").expect("cells intent");
        let edits = cells_intent.params["edits"].as_array().expect("edits array");
        // Pratt (1959): zero difference ranked at 1 and discarded -> |diff|=2 (col 0, rank 2), |diff|=5 (col 1, rank 3), |diff|=10 (col 1, rank 4).
        assert_eq!(edits.len(), 3);
        assert!(edits.iter().any(|e| e["col"] == 0 && e["value"] == 2.0));
        assert!(edits.iter().any(|e| e["col"] == 1 && e["value"] == 3.0));
        assert!(edits.iter().any(|e| e["col"] == 1 && e["value"] == 4.0));
        let w_plus_sum: f64 = edits.iter().filter(|e| e["col"] == 0).filter_map(|e| e["value"].as_f64()).sum();
        let w_minus_sum: f64 = edits.iter().filter(|e| e["col"] == 1).filter_map(|e| e["value"].as_f64()).sum();
        assert!((w_plus_sum - test_out.w_plus).abs() < 1e-12, "graphed W+ {w_plus_sum} != test W+ {}", test_out.w_plus);
        assert!((w_minus_sum - test_out.w_minus).abs() < 1e-12, "graphed W- {w_minus_sum} != test W- {}", test_out.w_minus);
    }

    #[test]
    fn wilcoxon_graph_ranks_one_sample_matches_test_with_zero_difference() {
        let mut doc = ProjectDocument::new("One-Sample Wilcoxon Ranks").expect("doc");
        let mut col = ColumnTable::new(ColumnDesignHint::default(), 1, 5).expect("col");
        // Hypothetical = 10.0 -> diffs: 0, +2, -5, +2, -10.
        // One-sample Wilcoxon uses classic zero-exclusion: non-zero |diffs| [2, 2, 5, 10] -> midranks [1.5, 1.5, 3.0, 4.0].
        let vals = [10.0, 12.0, 5.0, 12.0, 0.0];
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(v);
        }
        doc.add_data_sheet(DataSheet::new("d-one", "OneSample", TableArchetype::Column(col)).expect("ds")).expect("add ds");

        let test_out =
            curvebook_stats::column::one_sample_wilcoxon(&vals, 10.0, true, curvebook_math::ConfidenceLevel::default()).expect("one-sample wilcoxon");

        let spec = AnalysisSpec::new(
            "res-w1",
            "d-one",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 10.0 },
                ..TwoGroupSpec::default()
            }),
        )
        .expect("spec");
        let rs = ResultSheet::new(spec).expect("rs");

        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&rs);
        ep.graph_ranks = true;
        let intents = ep.commit_intents(Some(&doc));
        let cells_intent = intents.iter().find(|i| i.command_id == "table.setCells").expect("cells intent");
        let edits = cells_intent.params["edits"].as_array().expect("edits array");
        assert_eq!(edits.len(), 4);
        let w_plus_sum: f64 = edits.iter().filter_map(|e| e["value"].as_f64()).filter(|&v| v > 0.0).sum();
        let w_minus_sum: f64 = edits.iter().filter_map(|e| e["value"].as_f64()).filter(|&v| v < 0.0).map(f64::abs).sum();
        assert!((w_plus_sum - test_out.w_plus).abs() < 1e-12, "graphed W+ {w_plus_sum} != test W+ {}", test_out.w_plus);
        assert!((w_minus_sum - test_out.w_minus).abs() < 1e-12, "graphed W- {w_minus_sum} != test W- {}", test_out.w_minus);
    }
}
