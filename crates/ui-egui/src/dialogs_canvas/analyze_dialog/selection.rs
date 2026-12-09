//! Catalog filtering, variable selection, PCA/PCR/correlation toggles, and validation for [`AnalyzeDialogState`].

use curvebook_doc::{
    AnalysisKind, DataSheet, MultivariateSpec, ResultCell, ResultSheet, ResultTab, SheetId, TableArchetype, TableKind, VariableRole,
};
use curvebook_tools::ToolCommandIntent;

use super::super::analysis_catalog::{
    ANALYSIS_CATALOG, AnalysisCatalogItem, analyze_search_matches, catalog_item_by_id, curated_entry_ids_for_table_kind, default_analysis_kind_for_id,
};
use super::super::edit_params::{check_pcr_target_leakage, toggle_sorted_col};
use super::candidates::{collect_result_tab_candidates, collect_variable_candidates};
use super::{AnalyzeDialogState, AnalyzeDuplicateChoice, DoseResponseXScale, DuplicateChoice, VariableCandidate};

impl AnalyzeDialogState {
    /// Resolve the active `duplicate_choice` / `duplicate_target_id` into an engine [`ToolCommandIntent`].
    #[must_use]
    pub fn resolve_selected_duplicate_intent(&self, existing_result_ids: &[SheetId]) -> Option<ToolCommandIntent> {
        let choice = match self.duplicate_choice {
            DuplicateChoice::ModifyExisting => {
                let target = self
                    .duplicate_target_id
                    .as_deref()
                    .and_then(|tid| existing_result_ids.iter().find(|id| id.as_str() == tid))
                    .or_else(|| existing_result_ids.first())?;
                AnalyzeDuplicateChoice::ModifyExisting(target.clone())
            }
            DuplicateChoice::CreateNew => AnalyzeDuplicateChoice::CreateNew,
        };
        self.resolve_duplicate_choice(&choice)
    }

    fn reset_for_open(&mut self) {
        let equation_id =
            if self.equation_id.is_empty() { String::from("log_agonist_vs_response_4pl") } else { std::mem::take(&mut self.equation_id) };
        *self = Self { equation_id, ..Self::default() };
    }

    /// Seed Descriptive Statistics fields from a saved user default [`curvebook_doc::DescriptiveSpec`].
    pub fn apply_saved_descriptive_default(&mut self, default_spec: &curvebook_doc::DescriptiveSpec) {
        self.descriptive_aggregation = default_spec.aggregation;
        self.descriptive_custom_upper_percentile = default_spec.custom_upper_percentile;
        self.descriptive_run_normality_battery = default_spec.run_normality_battery;
        self.descriptive_visible_metrics = default_spec.visible_metrics;
        self.descriptive_significant_digits = default_spec.significant_digits;
        self.descriptive_save_as_default = false;
    }

    /// Populate defaults and variable candidates for `sheet`.
    pub fn open_for_data_sheet(&mut self, sheet: &DataSheet) {
        self.reset_for_open();
        self.source_sheet_id = Some(sheet.id.clone());
        self.source_table_kind = Some(sheet.kind());
        self.variable_candidates = collect_variable_candidates(sheet);
        match &sheet.archetype {
            TableArchetype::Xy(xy) => {
                let xs: Vec<f64> = (0..xy.row_count()).filter_map(|r| xy.x_summary_at(r).ok().flatten().filter(|x| x.is_finite())).collect();
                self.equation_id = String::from(curvebook_fit::suggested_default_dose_response_equation(&xs));
            }
            TableArchetype::MultipleVariables(mv) => {
                let xs: Vec<f64> = mv
                    .variables
                    .iter()
                    .find(|v| !matches!(v.role, VariableRole::Label | VariableRole::Categorical))
                    .map(|v| v.cells.iter().filter_map(|c| c.active_number()).collect())
                    .unwrap_or_default();
                self.equation_id = String::from(curvebook_fit::suggested_default_dose_response_equation(&xs));
            }
            _ => {
                self.equation_id = String::from("log_agonist_vs_response_4pl");
            }
        }
        self.dose_response_x_scale =
            if curvebook_fit::is_log_x_equation_id(&self.equation_id) { DoseResponseXScale::LogTransformed } else { DoseResponseXScale::Raw };
        self.dose_response_x_scale_explicit = false;
        self.selected_entry_id =
            self.curated_entries().first().copied().or_else(|| self.compatible_entries().first().copied()).map(|item| item.id.to_owned());
    }

    /// Populate defaults and column candidates from a non-analyzable [`ResultTab`] for chained GUI `Analyze` (`docs/gui-workflows.md` §3.3).
    pub fn open_for_result_tab(&mut self, result: &ResultSheet, tab: &ResultTab) {
        self.reset_for_open();
        self.source_sheet_id = Some(result.id.clone());
        self.extracted_result_tab_id = Some(tab.id.clone());
        let has_text = tab.rows.iter().flatten().any(|cell| matches!(cell, ResultCell::Text(_) | ResultCell::Boolean(_)));
        self.source_table_kind = Some(if has_text { TableKind::MultipleVariables } else { TableKind::Column });
        if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &result.analysis.kind {
            self.pca_predictors.clone_from(&result.analysis.selected_data_sets);
            self.pcr_outcome_column = *pcr_outcome_column;
        }
        self.variable_candidates = collect_result_tab_candidates(tab);
        self.selected_entry_id =
            self.curated_entries().first().copied().or_else(|| self.compatible_entries().first().copied()).map(|item| item.id.to_owned());
    }

    /// Switch the selected catalog entry (`analyze.entry.<id>`), resetting PCR selection cleanly when entering `stats.pcr`.
    pub fn select_catalog_entry(&mut self, entry_id: &str) {
        let entering_pcr = entry_id == "stats.pcr" && self.selected_entry_id.as_deref() != Some("stats.pcr");
        let leaving_pcr = self.selected_entry_id.as_deref() == Some("stats.pcr") && entry_id != "stats.pcr";
        self.selected_entry_id = Some(entry_id.to_owned());
        if self.search_query.trim().is_empty()
            && !self.curated_entries().iter().any(|item| item.id == entry_id)
            && self.compatible_entries().iter().any(|item| item.id == entry_id)
        {
            self.show_all_analyses = true;
        }
        if entering_pcr {
            self.selected_data_sets.clear();
            self.pca_predictors.clear();
            self.pcr_outcome_column = None;
            for cand in &mut self.variable_candidates {
                cand.selected = false;
            }
        } else if leaving_pcr && self.selected_data_sets.is_empty() {
            for cand in &mut self.variable_candidates {
                cand.selected = true;
            }
        }
    }

    /// Effective concentration scale implied by `equation_id` (falling back to `dose_response_x_scale`).
    #[must_use]
    pub fn effective_dose_response_x_scale(&self) -> DoseResponseXScale {
        if curvebook_fit::is_log_x_equation_id(&self.equation_id) {
            DoseResponseXScale::LogTransformed
        } else if curvebook_fit::log_x_counterpart_equation_id(&self.equation_id).is_some() {
            DoseResponseXScale::Raw
        } else {
            self.dose_response_x_scale
        }
    }

    /// Explicitly choose whether the concentration column holds raw or `log10`-transformed values,
    /// selecting the matching dose–response model form while keeping source cells untouched (`R10.39`).
    pub fn set_dose_response_x_scale(&mut self, scale: DoseResponseXScale) {
        self.dose_response_x_scale = scale;
        self.dose_response_x_scale_explicit = true;
        self.custom_dsl = None;
        match scale {
            DoseResponseXScale::Raw => {
                if let Some(non_log) = curvebook_fit::non_log_counterpart_equation_id(&self.equation_id) {
                    self.equation_id = non_log.to_owned();
                } else if self.equation_id.trim().is_empty()
                    || curvebook_fit::is_log_x_equation_id(&self.equation_id)
                    || curvebook_fit::log_x_counterpart_equation_id(&self.equation_id).is_none()
                {
                    self.equation_id = String::from("agonist_vs_response_4pl");
                }
            }
            DoseResponseXScale::LogTransformed => {
                if let Some(log_eq) = curvebook_fit::log_x_counterpart_equation_id(&self.equation_id) {
                    self.equation_id = log_eq.to_owned();
                } else if self.equation_id.trim().is_empty() || !curvebook_fit::is_log_x_equation_id(&self.equation_id) {
                    self.equation_id = String::from("log_agonist_vs_response_4pl");
                }
            }
        }
    }

    /// Set the selected built-in nonlinear equation ID and sync the dose–response X-scale state.
    pub fn set_equation_id(&mut self, equation_id: String) {
        self.equation_id = equation_id;
        self.custom_dsl = None;
        self.dose_response_x_scale_explicit = true;
        if curvebook_fit::is_log_x_equation_id(&self.equation_id) {
            self.dose_response_x_scale = DoseResponseXScale::LogTransformed;
        } else if curvebook_fit::log_x_counterpart_equation_id(&self.equation_id).is_some() {
            self.dose_response_x_scale = DoseResponseXScale::Raw;
        }
    }

    pub(in crate::dialogs_canvas) fn is_pca_or_pcr_entry(&self) -> bool {
        matches!(self.selected_entry_id.as_deref(), Some("stats.pca" | "stats.pcr" | "pca" | "pcr"))
    }

    pub(in crate::dialogs_canvas) fn clear_overlapping_pcr_outcome(&mut self) {
        if let Some(y) = self.pcr_outcome_column
            && (self.pca_predictors.contains(&y) || self.selected_data_sets.contains(&y))
        {
            self.pcr_outcome_column = None;
            if self.is_pca_or_pcr_entry() {
                for cand in &mut self.variable_candidates {
                    if cand.col_index == y {
                        cand.is_response = false;
                    }
                }
            }
        }
    }

    pub(in crate::dialogs_canvas) fn is_pca_predictor(&self, col: usize) -> bool {
        self.pca_predictors.contains(&col) || self.selected_data_sets.contains(&col)
    }

    /// Toggle a MV predictor column for PCA/PCR while preserving disjoint PCR outcome selection.
    pub fn toggle_pca_predictor(&mut self, col: usize) {
        toggle_sorted_col(&mut self.pca_predictors, col);
        toggle_sorted_col(&mut self.selected_data_sets, col);
        self.clear_overlapping_pcr_outcome();
        for cand in &mut self.variable_candidates {
            cand.selected = self.selected_data_sets.contains(&cand.col_index);
        }
    }

    /// Replace the selected PCA/PCR predictor columns while preserving disjoint PCR outcome selection.
    pub fn set_pca_predictors(&mut self, cols: Vec<usize>) {
        self.selected_data_sets.clone_from(&cols);
        self.pca_predictors = cols;
        self.clear_overlapping_pcr_outcome();
        for cand in &mut self.variable_candidates {
            cand.selected = self.selected_data_sets.contains(&cand.col_index);
        }
    }

    /// Toggle correlation all-pairs mode (turning it off clears heatmap generation).
    pub fn set_correlation_all_pairs(&mut self, all_pairs: bool) {
        self.correlation_all_pairs = all_pairs;
        if !all_pairs {
            self.correlation_heatmap = false;
        }
    }

    /// Toggle correlation heatmap generation (requires all-pairs mode).
    pub fn set_correlation_heatmap(&mut self, enabled: bool) -> Result<(), String> {
        if enabled && !self.correlation_all_pairs {
            return Err(String::from("Create correlation heatmap is disabled in X vs every Y mode."));
        }
        self.correlation_heatmap = enabled;
        Ok(())
    }

    /// Select (or toggle off) the disjoint PCR outcome column with R10 predictor leakage guard.
    pub fn select_pcr_outcome(&mut self, col: usize) -> Result<(), String> {
        check_pcr_target_leakage(col, self.is_pca_predictor(col))?;
        self.pcr_outcome_column = if self.pcr_outcome_column == Some(col) { None } else { Some(col) };
        if let Some(outcome) = self.pcr_outcome_column {
            self.set_response_column(outcome);
        } else {
            for cand in &mut self.variable_candidates {
                if cand.col_index == col {
                    cand.is_response = false;
                }
            }
        }
        Ok(())
    }

    /// Short curated list tailored to `source_table_kind` (ignoring search query; guaranteed compatible).
    #[must_use]
    pub fn curated_entries(&self) -> Vec<&'static AnalysisCatalogItem> {
        let Some(table_kind) = self.source_table_kind else {
            return ANALYSIS_CATALOG.iter().filter(|item| self.item_is_table_compatible(item)).take(4).collect();
        };
        curated_entry_ids_for_table_kind(table_kind)
            .iter()
            .filter_map(|id| catalog_item_by_id(id))
            .filter(|item| self.item_is_table_compatible(item))
            .collect()
    }

    /// Compatible entries not included in [`Self::curated_entries`] (ignoring search query).
    #[must_use]
    pub fn additional_compatible_entries(&self) -> Vec<&'static AnalysisCatalogItem> {
        let curated = self.curated_entries();
        ANALYSIS_CATALOG.iter().filter(|item| self.item_is_table_compatible(item) && !curated.iter().any(|c| c.id == item.id)).collect()
    }

    /// Filter [`ANALYSIS_CATALOG`] by source table compatibility, category chip, and search query.
    #[must_use]
    pub fn compatible_entries(&self) -> Vec<&'static AnalysisCatalogItem> {
        ANALYSIS_CATALOG.iter().filter(|item| self.item_matches(item, &self.search_query)).collect()
    }

    /// Compatible entries matching the active search query, ordered with curated entries first.
    #[must_use]
    pub fn ordered_matching_entries(&self) -> Vec<&'static AnalysisCatalogItem> {
        let mut ordered = Vec::new();
        for item in self.curated_entries() {
            if self.item_matches(item, &self.search_query) {
                ordered.push(item);
            }
        }
        for item in ANALYSIS_CATALOG {
            if self.item_matches(item, &self.search_query) && !ordered.iter().any(|seen| seen.id == item.id) {
                ordered.push(item);
            }
        }
        ordered
    }

    fn item_is_table_compatible(&self, item: &AnalysisCatalogItem) -> bool {
        self.source_table_kind.is_none_or(|table_kind| item.is_compatible_with(table_kind))
    }

    fn item_matches(&self, item: &AnalysisCatalogItem, query: &str) -> bool {
        if let Some(cat) = self.category_filter
            && item.category() != cat
        {
            return false;
        }
        if !self.item_is_table_compatible(item) {
            return false;
        }
        if query.trim().is_empty() {
            return true;
        }
        let desc = item.descriptor();
        let haystack = format!("{} {} {} {} {} {}", item.id, desc.slug, item.label, item.category().label(), desc.title, item.keywords);
        analyze_search_matches(&haystack, query)
    }

    /// Explicit human-readable diagnostic banner when no catalog items match the active filters.
    #[must_use]
    pub fn empty_feedback(&self) -> Option<String> {
        if !self.compatible_entries().is_empty() {
            return None;
        }
        let table_label = self.source_table_kind.map_or("active sheet", TableKind::label);
        let q = self.search_query.trim();
        if q.is_empty() {
            Some(format!("No analyses in the selected category are compatible with {table_label} tables."))
        } else {
            Some(format!("No analyses compatible with {table_label} match \"{q}\"."))
        }
    }

    /// Role-filtered variables for `MultipleVariablesTable` column pickers.
    #[must_use]
    pub fn filtered_variables(&self) -> Vec<&VariableCandidate> {
        self.variable_candidates.iter().filter(|v| self.role_filter.matches(v.role)).collect()
    }

    /// Toggle inclusion of column `col_index` in `variable_candidates` and `selected_data_sets`.
    ///
    /// For non-PCA/PCR analyses, enforces a minimum of one selected variable so unchecking the
    /// last remaining candidate cannot collapse `selected_data_sets` to `[]` (which the engine
    /// interprets as "All data sets").
    pub fn toggle_variable(&mut self, col_index: usize) {
        let is_pca_or_pcr = self.is_pca_or_pcr_entry();
        let selected_count = self.variable_candidates.iter().filter(|v| v.selected).count();
        if let Some(var) = self.variable_candidates.iter_mut().find(|v| v.col_index == col_index)
            && !(var.selected && !is_pca_or_pcr && selected_count <= 1)
        {
            var.selected = !var.selected;
        }
        self.selected_data_sets = self.variable_candidates.iter().filter(|v| v.selected).map(|v| v.col_index).collect();
        if is_pca_or_pcr {
            self.pca_predictors = self.selected_data_sets.clone();
            self.clear_overlapping_pcr_outcome();
        }
    }

    /// Assign a primary response column (for GLM / Cox / Factorial modeling on MV tables).
    pub fn set_response_column(&mut self, col_index: usize) {
        self.explicit_response_column = Some(col_index);
        for var in &mut self.variable_candidates {
            var.is_response = var.col_index == col_index;
        }
    }

    pub(super) fn is_candidate_ticked(&self, v: &VariableCandidate) -> bool {
        v.selected && (self.selected_data_sets.is_empty() || self.selected_data_sets.contains(&v.col_index))
    }

    pub(super) fn resolve_mv_ancova_columns(&self, response_col: Option<usize>) -> Result<(usize, usize, Vec<usize>), &'static str> {
        let cat_col =
            self.variable_candidates.iter().find(|v| self.is_candidate_ticked(v) && v.role == VariableRole::Categorical).map(|v| v.col_index);
        let selected_num_cols: Vec<usize> = self
            .variable_candidates
            .iter()
            .filter(|v| self.is_candidate_ticked(v) && !matches!(v.role, VariableRole::Categorical | VariableRole::Label))
            .map(|v| v.col_index)
            .collect();
        let chosen_group = self.mv_group_column.or(cat_col).ok_or("ANCOVA requires a ticked categorical grouping column.")?;
        let chosen_resp = response_col
            .filter(|&c| c != chosen_group)
            .or_else(|| selected_num_cols.iter().copied().find(|&c| c != chosen_group))
            .ok_or("ANCOVA requires a numeric response column distinct from the grouping column.")?;
        let covs: Vec<usize> = selected_num_cols.into_iter().filter(|&c| c != chosen_group && c != chosen_resp).collect();
        if covs.is_empty() {
            return Err("ANCOVA requires at least one ticked numeric covariate column distinct from the group and response columns.");
        }
        Ok((chosen_group, chosen_resp, covs))
    }

    /// Return a blocking validation reason when the current catalog or variable choices cannot run.
    #[must_use]
    pub fn validation_error(&self) -> Option<String> {
        let id = self.selected_entry_id.as_deref()?;
        if let Some(AnalysisKind::Ancova(_)) = default_analysis_kind_for_id(id)
            && self.source_table_kind == Some(TableKind::MultipleVariables)
        {
            let response_col = self.variable_candidates.iter().find(|v| v.is_response).map(|v| v.col_index);
            if let Err(msg) = self.resolve_mv_ancova_columns(response_col) {
                return Some(String::from(msg));
            }
        }
        None
    }
}
