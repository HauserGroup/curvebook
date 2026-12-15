//! Commit intent synthesis and auxiliary diagnostic/ranked graph creation for edited analyses.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellValue, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, MultivariateSpec, ProjectDocument, SheetId,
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

fn push_ranked_column_graph(
    intents: &mut Vec<ToolCommandIntent>,
    doc: &ProjectDocument,
    source_ds: &DataSheet,
    col_table: &ColumnTable,
    spec: &AnalysisSpec,
    graph_base_id: &str,
    rank_title: String,
) {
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
    let mut entries: Vec<(usize, usize, f64)> = Vec::new();
    let mut max_rows = 0usize;
    let mut col_titles = Vec::with_capacity(analyzed_cols.len());
    for (out_col, &src_col) in analyzed_cols.iter().enumerate() {
        let Some(col) = col_table.data_sets.get(src_col) else {
            continue;
        };
        col_titles.push(col.title.clone());
        max_rows = max_rows.max(col.cells.len());
        for (row_idx, sub) in col.cells.iter().enumerate() {
            if let Some(cell) = sub.first()
                && !cell.excluded
                && let CellValue::Number(v) = cell.value
                && v.is_finite()
            {
                entries.push((out_col, row_idx, v));
            }
        }
    }
    entries.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut edits = Vec::with_capacity(entries.len());
    let mut i = 0usize;
    while i < entries.len() {
        let mut j = i + 1;
        while j < entries.len() && entries[j].2 == entries[i].2 {
            j += 1;
        }
        let midrank = ((i + 1) + j) as f64 / 2.0;
        for &(out_col, row_idx, _) in &entries[i..j] {
            edits.push(json!({ "row": row_idx, "col": out_col, "subcol": 0, "value": midrank }));
        }
        i = j;
    }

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

    /// Returns an explicit error when a `Contingency` draft selects a non-default CI method
    /// (`Woolf`, `Katz`, `Wald`, `Clopper-Pearson`) that `ContingencySpec` / `curvebook-stats`
    /// does not yet compute (`AUD-09-12`), preventing silent wrong-method commits.
    #[must_use]
    pub fn unsupported_contingency_ci_error(&self) -> Option<String> {
        let spec = self.draft.as_ref()?;
        if !matches!(spec.kind, AnalysisKind::Contingency(_)) {
            return None;
        }
        for (label, current, supported) in [
            ("OR", self.contingency_or_ci_method.as_str(), "Baptista-Pike"),
            ("RR", self.contingency_rr_ci_method.as_str(), "Koopman"),
            ("ARR", self.contingency_arr_ci_method.as_str(), "Newcombe-Wilson"),
            ("diagnostic", self.contingency_diag_ci_method.as_str(), "Wilson-Brown"),
        ] {
            if current != supported {
                return Some(format!("unsupported {label} CI method `{current}`; engine currently computes `{supported}` only"));
            }
        }
        None
    }

    /// Emit declarative `analysis.updateParams` (existing sheet) or `analysis.run` (pending first-run create).
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        if self.unsupported_contingency_ci_error().is_some() {
            return None;
        }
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
        if matches!(spec.kind, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. })) {
            map.insert(String::from("correlation_all_pairs"), json!(self.mv_corr.correlation_all_pairs));
            map.insert(String::from("correlation_heatmap"), json!(self.mv_corr.correlation_heatmap));
        }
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
                if !exists {
                    push_ranked_column_graph(&mut intents, d, source_ds, col_table, spec, &base_id, rank_title);
                }
            }
        }
        intents
    }
}
