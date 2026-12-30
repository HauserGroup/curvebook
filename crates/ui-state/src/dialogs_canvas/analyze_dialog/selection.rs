//! Catalog filtering, variable selection, PCA/PCR/correlation toggles, and validation for [`AnalyzeDialogState`].

use curvebook_doc::{
    AnalysisKind, DataSheet, MultivariateSpec, ResultCell, ResultSheet, ResultTab, SheetId, TableArchetype, TableKind, VariableRole,
};
use curvebook_tools::ToolCommandIntent;

use super::super::analysis_catalog::{
    ANALYSIS_CATALOG, AnalysisCatalogItem, catalog_item_by_id, curated_entry_ids_for_table_kind, default_analysis_kind_for_id,
    default_km_multiplicity_for_sheet,
};
use super::super::edit_params::toggle_sorted_col;
use super::candidates::{collect_result_tab_candidates, collect_variable_candidates};
use super::{AnalyzeDialogState, AnalyzeDuplicateChoice, DoseResponseXScale, DuplicateChoice, ResponseChoice, VariableCandidate};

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
        let open_generation = self.open_generation.wrapping_add(1);
        *self = Self { equation_id, open_generation, ..Self::default() };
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
            TableArchetype::Grouped(grp) => {
                self.equation_id = String::from("log_agonist_vs_response_4pl");
                self.factorial_three_way = grp.three_way_grouping.is_some() && grp.data_sets.len() == 4;
            }
            TableArchetype::Column(col) => {
                self.equation_id = String::from("log_agonist_vs_response_4pl");
                self.source_is_matched = col.is_matched();
            }
            _ => {
                self.equation_id = String::from("log_agonist_vs_response_4pl");
            }
        }
        self.dose_response_x_scale =
            if curvebook_fit::is_log_x_equation_id(&self.equation_id) { DoseResponseXScale::LogTransformed } else { DoseResponseXScale::Raw };
        self.dose_response_x_scale_explicit = false;
        self.sync_km_default_multiplicity(sheet);
        self.selected_entry_id =
            self.curated_entries().first().copied().or_else(|| self.compatible_entries().first().copied()).map(|item| item.id.to_owned());
    }

    /// Recompute the default Kaplan–Meier pairwise multiplicity method (`HolmBonferroni` for
    /// `>= 3` cohorts, `None` for 1–2 cohorts; `SP8.4`) from `sheet` and the current selection.
    pub fn sync_km_default_multiplicity(&mut self, sheet: &DataSheet) {
        self.km_multiplicity_method =
            default_km_multiplicity_for_sheet(sheet, &self.selected_data_sets, self.mv_group_column, &self.mv_group_columns);
    }

    /// Populate defaults and column candidates from a non-analyzable [`ResultTab`] for chained GUI `Analyze` (`docs/gui-workflows.md` §3.3).
    pub fn open_for_result_tab(&mut self, result: &ResultSheet, tab: &ResultTab) {
        self.reset_for_open();
        self.source_sheet_id = Some(result.id.clone());
        self.extracted_result_tab_id = Some(tab.id.clone());
        let has_text = tab.rows.iter().flatten().any(|cell| matches!(cell, ResultCell::Text(_) | ResultCell::Boolean(_)));
        self.source_table_kind = Some(if has_text { TableKind::MultipleVariables } else { TableKind::Column });
        if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &result.analysis.kind {
            self.mv_corr.sync_from_pca(&result.analysis.selected_data_sets, *pcr_outcome_column);
        }
        self.variable_candidates = collect_result_tab_candidates(tab);
        self.selected_entry_id =
            self.curated_entries().first().copied().or_else(|| self.compatible_entries().first().copied()).map(|item| item.id.to_owned());
    }

    /// Whether the currently selected catalog entry indexes `XyTable` columns starting at `X = 0`
    /// (`0 = X`, `1 = Y0`, ...) rather than `0 = Y0` (Multivariate analyses).
    #[must_use]
    pub fn selected_entry_uses_xy_x_zero(&self) -> bool {
        self.source_table_kind == Some(TableKind::Xy)
            && matches!(
                self.selected_entry_id.as_deref(),
                Some(
                    "stats.pca"
                        | "stats.pcr"
                        | "stats.corr_matrix"
                        | "stats.clustering"
                        | "stats.multiple_imputation"
                        | "pca"
                        | "pcr"
                        | "correlation_matrix"
                        | "clustering"
                        | "multiple_imputation"
                )
            )
    }

    /// Switch the selected catalog entry (`analyze.entry.<id>`), resetting PCR selection cleanly when entering `stats.pcr`.
    pub fn select_catalog_entry(&mut self, entry_id: &str) {
        let was_xy_x_zero = self.selected_entry_uses_xy_x_zero();
        let entering_pcr = entry_id == "stats.pcr" && self.selected_entry_id.as_deref() != Some("stats.pcr");
        let leaving_pcr = self.selected_entry_id.as_deref() == Some("stats.pcr") && entry_id != "stats.pcr";
        self.selected_entry_id = Some(entry_id.to_owned());
        let is_xy_x_zero = self.selected_entry_uses_xy_x_zero();
        if was_xy_x_zero != is_xy_x_zero && !self.selected_data_sets.is_empty() {
            if is_xy_x_zero {
                for idx in &mut self.selected_data_sets {
                    *idx = idx.saturating_add(1);
                }
            } else {
                self.selected_data_sets = self.selected_data_sets.iter().filter_map(|&idx| idx.checked_sub(1)).collect();
            }
            self.selected_data_sets.sort_unstable();
            self.selected_data_sets.dedup();
        }
        if self.search_query.trim().is_empty()
            && !self.curated_entries().iter().any(|item| item.id == entry_id)
            && self.compatible_entries().iter().any(|item| item.id == entry_id)
        {
            self.show_all_analyses = true;
        }
        if entering_pcr {
            self.response_before_pcr = Some(ResponseChoice {
                explicit: self.explicit_response_column,
                flagged: self.variable_candidates.iter().find(|c| c.is_response).map(|c| c.col_index),
            });
            self.selected_data_sets.clear();
            self.mv_corr.clear_pca_selection();
            for cand in &mut self.variable_candidates {
                cand.selected = false;
            }
        } else if leaving_pcr {
            self.mv_corr.pcr_outcome_column = None;
            // The PCR outcome must not carry over, but the response chosen before PCR must survive.
            if let Some(before) = self.response_before_pcr.take() {
                self.explicit_response_column = before.explicit;
                for cand in &mut self.variable_candidates {
                    cand.is_response = Some(cand.col_index) == before.flagged;
                }
            }
            if self.selected_data_sets.is_empty() {
                for cand in &mut self.variable_candidates {
                    cand.selected = true;
                }
            }
        } else if entry_id == "stats.pca" {
            self.mv_corr.pcr_outcome_column = None;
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
        if let Some(y) = self.mv_corr.clear_overlapping_pcr_outcome(&self.selected_data_sets)
            && self.is_pca_or_pcr_entry()
        {
            for cand in &mut self.variable_candidates {
                if cand.col_index == y {
                    cand.is_response = false;
                }
            }
        }
    }

    /// Toggle a MV predictor column for PCA/PCR while preserving disjoint PCR outcome selection.
    pub fn toggle_pca_predictor(&mut self, col: usize) {
        self.mv_corr.toggle_pca_predictor(col);
        toggle_sorted_col(&mut self.selected_data_sets, col);
        self.clear_overlapping_pcr_outcome();
        for cand in &mut self.variable_candidates {
            cand.selected = self.selected_data_sets.contains(&cand.col_index);
        }
    }

    /// Replace the selected PCA/PCR predictor columns while preserving disjoint PCR outcome selection.
    pub fn set_pca_predictors(&mut self, cols: Vec<usize>) {
        self.selected_data_sets.clone_from(&cols);
        self.mv_corr.pca_predictors = cols;
        self.clear_overlapping_pcr_outcome();
        for cand in &mut self.variable_candidates {
            cand.selected = self.selected_data_sets.contains(&cand.col_index);
        }
    }

    /// Toggle correlation all-pairs mode (turning it off clears heatmap generation).
    pub fn set_correlation_all_pairs(&mut self, all_pairs: bool) {
        self.mv_corr.set_correlation_all_pairs(all_pairs);
    }

    /// Toggle correlation heatmap generation (requires all-pairs mode).
    pub fn set_correlation_heatmap(&mut self, enabled: bool) -> Result<(), String> {
        self.mv_corr.set_correlation_heatmap(enabled).map_err(String::from)
    }

    /// Select (or toggle off) the disjoint PCR outcome column with R10 predictor leakage guard.
    pub fn select_pcr_outcome(&mut self, col: usize) -> Result<(), String> {
        let next = self.mv_corr.select_pcr_outcome(col, self.selected_data_sets.contains(&col))?;
        if let Some(outcome) = next {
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

    /// Total number of analyses compatible with the active source table (ignoring search query).
    #[must_use]
    pub fn compatible_entry_count(&self) -> usize {
        self.curated_entries().len() + self.additional_compatible_entries().len()
    }

    /// Filter [`ANALYSIS_CATALOG`] by source table compatibility, category chip, and search query.
    #[must_use]
    pub fn compatible_entries(&self) -> Vec<&'static AnalysisCatalogItem> {
        ANALYSIS_CATALOG.iter().filter(|item| self.item_matches(item, &self.search_query)).collect()
    }

    /// Update `search_query` and, whenever a non-empty query filters out `selected_entry_id`,
    /// auto-select the first visible compatible match so `Enter` / `OK` launches the matched
    /// analysis instead of a hidden prior selection (`F2`, `I9.1`).
    pub fn set_search_query_with_aliases(&mut self, query: String, alias_ids: &[&str]) {
        self.search_query = query;
        if self.search_query.trim().is_empty() {
            return;
        }
        let matches = self.visible_search_matches_with_aliases(alias_ids);
        if matches.is_empty() {
            return;
        }
        let current_visible = self.selected_entry_id.as_deref().is_some_and(|sel| matches.iter().any(|item| item.id == sel));
        if !current_visible
            && let Some(first) = matches.iter().copied().find(|item| self.item_is_table_compatible(item)).or_else(|| matches.first().copied())
        {
            self.select_catalog_entry(first.id);
        }
    }

    /// Ordered matching entries for a non-empty `search_query`, prepending any explicit UI alias
    /// matches not already present.
    #[must_use]
    pub fn visible_search_matches_with_aliases(&self, alias_ids: &[&str]) -> Vec<&'static AnalysisCatalogItem> {
        let mut matches = self.ordered_matching_entries();
        for &alias_id in alias_ids {
            if !matches.iter().any(|m| m.id == alias_id)
                && let Some(item) = catalog_item_by_id(alias_id)
            {
                matches.insert(0, item);
            }
        }
        matches
    }

    /// Compatible entries matching the active search query.
    ///
    /// Preserves curated-first catalog order when `search_query` is empty; when a query is typed,
    /// orders matches by relevance score (with a small curated tie-break boost, then catalog order).
    #[must_use]
    pub fn ordered_matching_entries(&self) -> Vec<&'static AnalysisCatalogItem> {
        let query = self.search_query.trim();
        let curated = self.curated_entries();
        if query.is_empty() {
            let mut ordered = Vec::new();
            for item in curated {
                if self.item_matches(item, query) {
                    ordered.push(item);
                }
            }
            for item in ANALYSIS_CATALOG {
                if self.item_matches(item, query) && !ordered.iter().any(|seen| seen.id == item.id) {
                    ordered.push(item);
                }
            }
            return ordered;
        }

        let mut scored: Vec<(i32, usize, &'static AnalysisCatalogItem)> = ANALYSIS_CATALOG
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let base = self.item_match_score(item, query)?;
                let curated_boost = if curated.iter().any(|c| c.id == item.id) { 40 } else { 0 };
                Some((base.saturating_add(curated_boost), idx, item))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, item)| item).collect()
    }

    fn item_is_table_compatible(&self, item: &AnalysisCatalogItem) -> bool {
        self.source_table_kind.is_none_or(|table_kind| item.is_compatible_with(table_kind))
    }

    fn item_match_score(&self, item: &AnalysisCatalogItem, query: &str) -> Option<i32> {
        use crate::search_match::{WeightedField, match_multi_field};

        if let Some(cat) = self.category_filter
            && item.category() != cat
        {
            return None;
        }
        if !self.item_is_table_compatible(item) {
            return None;
        }
        if query.trim().is_empty() {
            return Some(0);
        }
        let desc = item.descriptor();
        let fields = [
            WeightedField::primary(item.label, 30),
            WeightedField::secondary(desc.title, 20),
            WeightedField::secondary(item.id, 10),
            WeightedField::secondary(desc.slug, 10),
            WeightedField::secondary(item.keywords, 0),
            WeightedField::secondary(item.category().label(), -50),
        ];
        match_multi_field(query, &fields).map(|(score, _)| score)
    }

    fn item_matches(&self, item: &AnalysisCatalogItem, query: &str) -> bool {
        self.item_match_score(item, query).is_some()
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
            self.mv_corr.pca_predictors = self.selected_data_sets.clone();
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
