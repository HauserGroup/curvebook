//! Interactive parameter mutations, multiplicity selection, and ANOVA/REML/GLM option setters.

use curvebook_doc::{
    AnalysisKind, MixedModelDfMethod, MultiplicityMethod, MultivariateSpec, OneWayMethod, PValueFormat, ProjectDocument, RepeatedMeasuresDesign,
    ResidualCovariance, StudyIntent, SurvivalAnalysisSpec, TwoGroupMethod,
};
use curvebook_math::SafeClamp;

use crate::error::UiError;

use super::EditAnalysisParametersState;
use super::submethod_memory::draft_forces_reml_mode;

fn multiplicity_mut(kind: &mut AnalysisKind) -> Option<&mut curvebook_doc::MultiplicitySpec> {
    match kind {
        AnalysisKind::TwoGroupComparison(t) if t.method.is_one_sample() => Some(&mut t.multiplicity),
        AnalysisKind::OneWayAnova(a) => Some(&mut a.multiplicity),
        AnalysisKind::Ancova(a) => Some(&mut a.multiplicity),
        AnalysisKind::FactorialAnova(f) => Some(&mut f.multiplicity),
        AnalysisKind::NestedComparison(n) => Some(&mut n.multiplicity),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
        _ => None,
    }
}

impl EditAnalysisParametersState {
    /// Mutate [`AnalysisKind`] in-place, updating `auto_title` while preserving any user-pinned
    /// `custom_title`.
    pub fn set_kind(&mut self, new_kind: AnalysisKind) -> bool {
        let Some(spec) = &mut self.draft else {
            return false;
        };
        spec.update_kind(new_kind);
        self.sync_rule_flags_from_kind();
        true
    }

    /// Update confidence percentage (`0.01..=99.99`) and synchronize non-FDR multiplicity familywise alpha (`CB-1897`).
    pub fn set_confidence_percent(&mut self, percent: f64) -> Result<(), UiError> {
        let Some(spec) = &mut self.draft else {
            return Err(UiError::NotFound(String::from("no active analysis draft")));
        };
        spec.set_confidence_percent(percent).map_err(|e| UiError::InvalidParam(e.to_string()))?;
        let alpha = (1.0 - spec.confidence_level.percent() / 100.0).clamp_or_lo(0.0001, 0.9999);
        if let Some(mult) = multiplicity_mut(&mut spec.kind)
            && !mult.method.is_fdr()
        {
            mult.threshold = alpha;
        }
        Ok(())
    }

    /// Set display P-value reporting format.
    pub fn set_p_value_format(&mut self, format: PValueFormat) {
        if let Some(spec) = &mut self.draft {
            spec.p_value_format = format;
        }
    }

    /// Toggle whether P-value cells display trailing significance stars (`*` / `ns`).
    pub fn set_show_significance_stars(&mut self, show: bool) {
        if let Some(spec) = &mut self.draft {
            spec.show_significance_stars = show;
        }
    }

    /// Set or clear the optional experimental unit label (`SP8.1`, `SPD11`).
    pub fn set_experimental_unit(&mut self, unit: Option<String>) -> Result<(), UiError> {
        if let Some(spec) = &mut self.draft {
            spec.set_experimental_unit(unit).map_err(|e| UiError::InvalidParam(e.to_string()))?;
        }
        Ok(())
    }

    /// Set or clear the optional target estimand label (`SP8.1`, `SPD11`).
    pub fn set_target_estimand(&mut self, estimand: Option<String>) -> Result<(), UiError> {
        if let Some(spec) = &mut self.draft {
            spec.set_target_estimand(estimand).map_err(|e| UiError::InvalidParam(e.to_string()))?;
        }
        Ok(())
    }

    /// Set or clear the optional scientist-declared study intent (`SP8.5`, `SPD11`).
    pub fn set_study_intent(&mut self, intent: Option<StudyIntent>) {
        if let Some(spec) = &mut self.draft {
            spec.set_study_intent(intent);
        }
    }

    /// Update custom decimal precision when `PValueFormat::Custom` is active.
    pub fn set_p_value_decimals(&mut self, decimals: u8) -> Result<(), UiError> {
        if let Some(spec) = &mut self.draft {
            let PValueFormat::Custom { scientific_below, .. } = spec.p_value_format else {
                return Err(UiError::InvalidParam(String::from(
                    "Custom decimal precision spinner is disabled unless Custom P-value format is selected.",
                )));
            };
            spec.p_value_format = PValueFormat::new_custom(decimals, scientific_below);
        }
        Ok(())
    }

    /// Toggle Gaussian / parametric assumption with sub-method quadrant memory.
    pub fn set_assume_gaussian(&mut self, assume_gaussian: bool) {
        self.assume_gaussian = assume_gaussian;
        self.mutate_kind_remembering_submethods(|this, kind| {
            let matched = this.paired_or_matched;
            crate::modal_predicates::apply_r2_gaussian_toggle(kind, assume_gaussian, matched);
            match kind {
                AnalysisKind::OneWayAnova(a) if assume_gaussian => {
                    a.method = if matched {
                        if this.saved_one_way_rm_lognormal {
                            OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        } else {
                            OneWayMethod::RepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        }
                    } else {
                        this.saved_one_way_param_unpaired
                    };
                    if a.multiplicity.selected_pairs.is_none() {
                        restore_one_way_parametric_posthoc(a, this.saved_one_way_param_posthoc, this.saved_one_way_param_control_column);
                    }
                }
                AnalysisKind::TwoGroupComparison(t) => {
                    t.method = this.two_group_memory.resolve(assume_gaussian, matched, Some(t.method));
                    crate::modal_predicates::sanitize_two_group_method_options(t);
                }
                _ => {}
            }
        });
    }

    /// Toggle paired / repeated-measures design with sub-method quadrant memory.
    pub fn set_paired_or_matched(&mut self, matched: bool) {
        self.paired_or_matched = matched;
        self.mutate_kind_remembering_submethods(|this, updated| match updated {
            AnalysisKind::OneWayAnova(a) => {
                let was_lognormal = matches!(
                    a.method,
                    OneWayMethod::LognormalOrdinary
                        | OneWayMethod::LognormalWelch
                        | OneWayMethod::LognormalWelchBf
                        | OneWayMethod::LognormalRepeatedMeasures { .. }
                );
                let was_linear_rm = matches!(a.method, OneWayMethod::RepeatedMeasures { .. });
                let prev_method = a.method;
                a.method = match (this.assume_gaussian, matched) {
                    (true, true) => {
                        if was_lognormal {
                            OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        } else {
                            OneWayMethod::RepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        }
                    }
                    (true, false) => match (this.saved_one_way_param_unpaired, was_lognormal, was_linear_rm) {
                        (OneWayMethod::OrdinaryAnova, true, _) => OneWayMethod::LognormalOrdinary,
                        (OneWayMethod::WelchAnova, true, _) => OneWayMethod::LognormalWelch,
                        (OneWayMethod::BrownForsytheAndWelch, true, _) => OneWayMethod::LognormalWelchBf,
                        (OneWayMethod::LognormalOrdinary, false, true) => OneWayMethod::OrdinaryAnova,
                        (OneWayMethod::LognormalWelch, false, true) => OneWayMethod::WelchAnova,
                        (OneWayMethod::LognormalWelchBf, false, true) => OneWayMethod::BrownForsytheAndWelch,
                        (saved, _, _) => saved,
                    },
                    (false, true) => OneWayMethod::Friedman,
                    (false, false) => OneWayMethod::KruskalWallis,
                };
                if prev_method.uses_welch_unequal_variances() != a.method.uses_welch_unequal_variances() {
                    sync_one_way_welch_multiplicity(a, prev_method);
                }
            }
            AnalysisKind::TwoGroupComparison(t) => {
                t.method = this.two_group_memory.resolve(this.assume_gaussian, matched, Some(t.method));
                crate::modal_predicates::sanitize_two_group_method_options(t);
            }
            // Already as asked: keep the matched axes of the analysis.
            AnalysisKind::FactorialAnova(f) if matched != f.has_repeated_measures() => {
                if !matched {
                    if f.repeated_measures != RepeatedMeasuresDesign::None {
                        this.saved_factorial_rm_design = Some(f.repeated_measures);
                    }
                    if f.three_way
                        && let Some(flags) = f.three_way_rm_factors
                        && flags.iter().any(|&v| v)
                    {
                        this.saved_factorial_three_way_rm_factors = Some(flags);
                    }
                    this.saved_factorial_sphericity = Some(f.sphericity_correction);
                    f.set_repeated_measures_design(RepeatedMeasuresDesign::None, this.pending_create);
                } else if f.three_way
                    && let Some(flags) = this.saved_factorial_three_way_rm_factors.filter(|fl| fl.iter().any(|&v| v))
                {
                    f.set_three_way_rm_factors(flags, this.pending_create);
                    if let Some(sph) = this.saved_factorial_sphericity {
                        f.sphericity_correction = sph;
                    }
                } else if !f.three_way
                    && let Some(design) = this.saved_factorial_rm_design.filter(|&d| d != RepeatedMeasuresDesign::None)
                {
                    f.set_repeated_measures_design(design, this.pending_create);
                    if let Some(sph) = this.saved_factorial_sphericity {
                        f.sphericity_correction = sph;
                    }
                } else {
                    f.set_repeated_measures_design(RepeatedMeasuresDesign::RowFactorMatched, this.pending_create);
                }
            }
            _ => {}
        });
    }

    /// Enable or disable compare-against-control mode (`SP8.4`: Holm-adjusted Welch under Welch
    /// methods, Dunnett under equal variances, Dunn under nonparametric).
    pub fn set_compare_against_control(&mut self, enabled: bool) {
        self.compare_against_control = enabled;
        let ctrl = self.control_column;
        let mut handled = false;
        self.update_draft_kind(|updated| match updated {
            AnalysisKind::OneWayAnova(a) => {
                let prev_threshold = a.multiplicity.threshold;
                let prev_ci = a.multiplicity.report_confidence_intervals;
                if enabled {
                    let reml_active = a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry;
                    a.multiplicity = a.method.default_vs_control_multiplicity(ctrl);
                    if reml_active && !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(a.multiplicity.method) {
                        a.multiplicity.method = MultiplicityMethod::Bonferroni;
                        a.multiplicity.control_column = Some(ctrl);
                    }
                    a.multiplicity.threshold = prev_threshold;
                    a.multiplicity.report_confidence_intervals = prev_ci;
                } else {
                    a.multiplicity.control_column = None;
                    a.multiplicity.selected_pairs = None;
                    let reml_active = a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry;
                    let next_method = a.method.default_all_pairs_multiplicity();
                    a.multiplicity.method = if reml_active && !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(next_method) {
                        MultiplicityMethod::Bonferroni
                    } else {
                        next_method
                    };
                }
                handled = true;
                true
            }
            AnalysisKind::FactorialAnova(f) => {
                if enabled {
                    let was_none = f.multiplicity.method == MultiplicityMethod::None;
                    if was_none || !curvebook_doc::MultiplicitySpec::supports_control_column(f.multiplicity.method) {
                        f.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                    }
                    if matches!(f.multiplicity.method, MultiplicityMethod::Dunnett { .. }) {
                        f.multiplicity.method = MultiplicityMethod::Dunnett { control_column: ctrl };
                        f.multiplicity.control_column = None;
                    } else {
                        f.multiplicity.control_column = Some(ctrl);
                    }
                    f.multiplicity.selected_pairs = None;
                    if was_none
                        || !matches!(
                            f.comparison_family_mode,
                            curvebook_doc::FactorialComparisonFamilyMode::Standard
                                | curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies
                                | curvebook_doc::FactorialComparisonFamilyMode::PerSliceFamilies
                        )
                    {
                        f.comparison_family_mode = curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies;
                        f.preselected_pairs.clear();
                    }
                    if f.control_factor.is_none() {
                        f.control_factor = f.all_pairs_factor.or(Some(if f.multifactor_columns.is_empty() && !f.three_way { 1 } else { 0 }));
                    }
                    f.all_pairs_factor = None;
                } else {
                    f.multiplicity.control_column = None;
                    if matches!(f.multiplicity.method, MultiplicityMethod::Dunnett { .. }) {
                        f.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                    }
                }
                handled = true;
                true
            }
            _ => false,
        });
        if handled {
            self.sync_rule_flags_from_kind();
            return;
        }
        if enabled {
            self.set_anova_multiplicity(MultiplicityMethod::Dunnett { control_column: ctrl });
        } else {
            self.update_draft_kind(|updated| {
                let Some(mult) = multiplicity_mut(updated) else {
                    return false;
                };
                mult.control_column = None;
                if matches!(mult.method, MultiplicityMethod::Dunnett { .. }) {
                    mult.method = MultiplicityMethod::TukeyHsd;
                }
                true
            });
            self.sync_rule_flags_from_kind();
        }
    }

    /// Set the control column index for control-vs-all comparisons (updating Dunnett or `control_column`).
    pub fn set_control_column(&mut self, col: usize) {
        self.control_column = col;
        if self.compare_against_control {
            self.update_draft_kind(|updated| {
                let Some(mult) = multiplicity_mut(updated) else {
                    return false;
                };
                match &mut mult.method {
                    MultiplicityMethod::Dunnett { control_column } => {
                        *control_column = col;
                        mult.control_column = None;
                    }
                    m if curvebook_doc::MultiplicitySpec::supports_control_column(*m) => {
                        mult.control_column = Some(col);
                    }
                    _ => {
                        mult.method = MultiplicityMethod::Dunnett { control_column: col };
                        mult.control_column = None;
                    }
                }
                true
            });
            self.sync_rule_flags_from_kind();
        }
    }

    /// Enable or disable planned selected-pairs comparisons on the active multiplicity-bearing draft.
    pub fn set_compare_selected_pairs(&mut self, enabled: bool, available_cols: &[usize]) {
        if enabled {
            self.compare_against_control = false;
        }
        let assume_gaussian = self.assume_gaussian;
        let default_pair = match available_cols {
            [a, b, ..] => (*a, *b),
            _ => (0, 1),
        };
        let mut prev_method_to_save = None;
        let restored_method = if enabled { None } else { self.saved_non_selected_pairs_posthoc.take() };
        self.update_draft_kind(|updated| {
            let is_factorial = matches!(updated, AnalysisKind::FactorialAnova(_));
            if let AnalysisKind::FactorialAnova(f) = updated
                && enabled
            {
                let was_none = f.multiplicity.method == MultiplicityMethod::None;
                if was_none
                    || !matches!(
                        f.comparison_family_mode,
                        curvebook_doc::FactorialComparisonFamilyMode::Standard
                            | curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies
                            | curvebook_doc::FactorialComparisonFamilyMode::PerSliceFamilies
                    )
                {
                    f.comparison_family_mode = curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies;
                    f.preselected_pairs.clear();
                }
                if f.control_factor.is_none() {
                    f.control_factor = f.all_pairs_factor.or(Some(if f.multifactor_columns.is_empty() && !f.three_way { 1 } else { 0 }));
                }
                f.all_pairs_factor = None;
            }
            let Some(mult) = multiplicity_mut(updated) else {
                return false;
            };
            if enabled {
                if mult.selected_pairs.is_none() {
                    prev_method_to_save = Some(mult.method);
                }
                mult.control_column = None;
                if !curvebook_doc::MultiplicitySpec::supports_selected_pairs(mult.method) {
                    mult.method = if is_factorial {
                        MultiplicityMethod::HolmBonferroni
                    } else if assume_gaussian {
                        MultiplicityMethod::Sidak
                    } else {
                        MultiplicityMethod::DunnRankSum
                    };
                }
                if mult.selected_pairs.as_ref().is_none_or(Vec::is_empty) {
                    mult.selected_pairs = Some(vec![default_pair]);
                }
            } else {
                mult.selected_pairs = None;
                if let Some(prev) = restored_method {
                    if assume_gaussian && prev != MultiplicityMethod::DunnRankSum {
                        mult.method = prev;
                        if matches!(prev, MultiplicityMethod::Dunnett { .. }) {
                            mult.control_column = None;
                        }
                    } else if !assume_gaussian {
                        mult.method = MultiplicityMethod::DunnRankSum;
                    }
                }
            }
            true
        });
        if let Some(prev) = prev_method_to_save {
            self.saved_non_selected_pairs_posthoc = Some(prev);
        }
        if self.draft.is_some() {
            self.sync_rule_flags_from_kind();
        }
    }

    /// Toggle a planned pair `(a, b)` in `multiplicity.selected_pairs` (preserving at least one
    /// pair while selected-pairs mode is active).
    pub fn toggle_selected_pair(&mut self, a: usize, b: usize) {
        if a == b {
            return;
        }
        let assume_gaussian = self.assume_gaussian;
        self.compare_against_control = false;
        self.update_draft_kind(|updated| {
            let Some(mult) = multiplicity_mut(updated) else {
                return false;
            };
            mult.control_column = None;
            if !curvebook_doc::MultiplicitySpec::supports_selected_pairs(mult.method) {
                mult.method = if assume_gaussian { MultiplicityMethod::Sidak } else { MultiplicityMethod::DunnRankSum };
            }
            let pairs = mult.selected_pairs.get_or_insert_with(Vec::new);
            if let Some(pos) = pairs.iter().position(|&(x, y)| (x == a && y == b) || (x == b && y == a)) {
                if pairs.len() > 1 {
                    let _ = pairs.try_remove(pos);
                }
            } else {
                pairs.push((a, b));
            }
            true
        });
        if self.draft.is_some() {
            self.sync_rule_flags_from_kind();
        }
    }

    /// Toggle correlation all-pairs mode (turning it off clears heatmap generation).
    pub fn set_correlation_all_pairs(&mut self, all_pairs: bool) {
        self.mv_corr.set_correlation_all_pairs(all_pairs);
    }

    /// Toggle correlation heatmap generation (requires all-pairs mode).
    pub fn set_correlation_heatmap(&mut self, enabled: bool) -> Result<(), UiError> {
        self.mv_corr.set_correlation_heatmap(enabled)
    }

    fn apply_multiplicity_method(&mut self, reml_active: bool, method: MultiplicityMethod) -> Result<(), UiError> {
        if matches!(self.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::MultipleRowTTests(_))) {
            if !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(method) {
                return Err(UiError::InvalidParam(format!("Multiple-row t-tests only support raw-p multiplicity adjustments (not `{method:?}`).")));
            }
            self.update_draft_kind(|updated| match updated {
                AnalysisKind::MultipleRowTTests(mr) => {
                    mr.multiplicity.method = method;
                    true
                }
                _ => false,
            });
            return Ok(());
        }
        let gate = crate::modal_predicates::r1b_post_hoc_option_enabled(self.assume_gaussian, reml_active, method);
        if !gate.enabled {
            return Err(UiError::InvalidParam(gate.disabled_reason.unwrap_or_else(|| String::from("Post-hoc method is disabled."))));
        }
        self.set_anova_multiplicity(method);
        Ok(())
    }

    /// Set multiplicity method on ANOVA / Nested / Kaplan-Meier / Multiple-row t-test drafts with R1b/R2 gating.
    pub fn set_multiplicity_method(&mut self, method: MultiplicityMethod) -> Result<(), UiError> {
        let draft_reml = self.draft.as_ref().is_some_and(draft_forces_reml_mode);
        self.apply_multiplicity_method(draft_reml, method)
    }

    /// Set multiplicity method using document-aware REML detection (`is_reml_mixed_effects_active`).
    pub fn set_multiplicity_method_for_doc(&mut self, doc: &ProjectDocument, method: MultiplicityMethod) -> Result<(), UiError> {
        let reml_active = crate::modal_predicates::is_reml_mixed_effects_active(self, doc);
        self.apply_multiplicity_method(reml_active, method)
    }

    /// Recompute the default Kaplan–Meier pairwise multiplicity method (`HolmBonferroni` for
    /// `>= 3` cohorts, `None` for `<= 2` cohorts; `SP8.4`) on an uncommitted (`pending_create`)
    /// KM draft when the user has not explicitly edited multiplicity.
    pub fn sync_pending_km_default_multiplicity(&mut self, doc: &ProjectDocument) {
        if !self.pending_create || self.km_multiplicity_explicit {
            return;
        }
        let Some(spec) = &mut self.draft else {
            return;
        };
        let Some(src_id) = spec.source_sheet_id.as_ref() else {
            return;
        };
        let Some(ds) = doc.resolve_source_data_sheet(src_id) else {
            return;
        };
        if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            multiplicity,
            mv_time_column,
            mv_status_column,
            mv_group_column,
            mv_group_columns,
            ..
        }) = &mut spec.kind
        {
            multiplicity.method = if mv_time_column.is_some()
                && mv_status_column.is_some()
                && mv_group_column.is_none()
                && mv_group_columns.is_empty()
            {
                SurvivalAnalysisSpec::default_km_multiplicity_method(ds, &spec.selected_data_sets, *mv_group_column, mv_group_columns, false)
            } else {
                super::super::analysis_catalog::default_km_multiplicity_for_sheet(ds, &spec.selected_data_sets, *mv_group_column, mv_group_columns)
            };
        }
    }

    fn set_anova_multiplicity(&mut self, method: MultiplicityMethod) {
        if matches!(self.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }))) {
            self.km_multiplicity_explicit = true;
        }
        self.update_draft_kind(|updated| {
            let Some(mult) = multiplicity_mut(updated) else {
                return false;
            };
            mult.method = method;
            if matches!(method, MultiplicityMethod::Dunnett { .. }) || !curvebook_doc::MultiplicitySpec::supports_control_column(method) {
                mult.control_column = None;
            }
            if !curvebook_doc::MultiplicitySpec::supports_selected_pairs(method) {
                mult.selected_pairs = None;
            }
            if let AnalysisKind::FactorialAnova(fac) = updated {
                if method == MultiplicityMethod::None {
                    fac.all_pairs_factor = None;
                    fac.control_factor = None;
                    fac.preselected_pairs.clear();
                } else if matches!(method, MultiplicityMethod::Dunnett { .. }) {
                    fac.all_pairs_factor = None;
                    if fac.comparison_family_mode == curvebook_doc::FactorialComparisonFamilyMode::PreselectedPairs {
                        fac.comparison_family_mode = curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies;
                        fac.preselected_pairs.clear();
                    }
                } else if fac.comparison_family_mode != curvebook_doc::FactorialComparisonFamilyMode::PreselectedPairs {
                    fac.preselected_pairs.clear();
                }
            }
            true
        });
        if self.draft.is_some() {
            self.sync_rule_flags_from_kind();
        }
    }

    /// Update one-way ANOVA method while preserving sub-method memory, syncing compatible post-hoc
    /// multiplicity (`DunnRankSum` <-> parametric post-hoc), and refreshing rule flags.
    pub fn set_one_way_method(&mut self, method: OneWayMethod) {
        let wants_nonparam = matches!(method, OneWayMethod::KruskalWallis | OneWayMethod::Friedman);
        self.mutate_kind_remembering_submethods(|this, kind| {
            if let AnalysisKind::OneWayAnova(a) = kind {
                let prev_method = a.method;
                a.method = method;
                if wants_nonparam && !matches!(a.multiplicity.method, MultiplicityMethod::None | MultiplicityMethod::DunnRankSum) {
                    this.saved_one_way_param_posthoc = a.multiplicity.method;
                    this.saved_one_way_param_control_column = a.multiplicity.effective_control_column();
                    a.multiplicity.method = MultiplicityMethod::DunnRankSum;
                } else if !wants_nonparam && a.multiplicity.method == MultiplicityMethod::DunnRankSum {
                    if method == OneWayMethod::TrimmedMeansAnova || a.multiplicity.selected_pairs.is_some() {
                        a.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                    } else {
                        restore_one_way_parametric_posthoc(a, this.saved_one_way_param_posthoc, this.saved_one_way_param_control_column);
                    }
                } else if !wants_nonparam && method == OneWayMethod::TrimmedMeansAnova && prev_method != OneWayMethod::TrimmedMeansAnova {
                    if a.multiplicity.method == prev_method.default_all_pairs_multiplicity() {
                        a.multiplicity.method = OneWayMethod::TrimmedMeansAnova.default_all_pairs_multiplicity();
                    }
                } else if !wants_nonparam && prev_method.uses_welch_unequal_variances() != method.uses_welch_unequal_variances() {
                    sync_one_way_welch_multiplicity(a, prev_method);
                }
            }
        });
    }

    /// Validate source-table constraints and switch the one-way ANOVA draft by canonical method slug.
    pub fn set_one_way_method_named(&mut self, doc: &ProjectDocument, method_name: &str) -> Result<(), UiError> {
        let src = self.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
        let norm = method_name.trim().to_ascii_lowercase();
        let wants_nonparam = matches!(norm.as_str(), "kruskal" | "kruskal_wallis" | "friedman");
        let wants_trimmed = matches!(norm.as_str(), "trimmed" | "trimmed_means" | "trimmed_means_anova" | "t1way");
        let wants_paired = matches!(norm.as_str(), "rm" | "repeated_measures" | "lognormal_rm" | "lognormal_repeated_measures" | "friedman");
        let wants_lognormal =
            matches!(norm.as_str(), "lognormal_ordinary" | "lognormal_welch" | "lognormal_welch_bf" | "lognormal_rm" | "lognormal_repeated_measures");
        if wants_nonparam {
            let g = crate::modal_predicates::r2_assume_gaussian_allowed(doc, src);
            if !g.enabled {
                return Err(UiError::InvalidParam(g.disabled_reason.unwrap_or_else(|| String::from("Nonparametric tests unavailable"))));
            }
        }
        if wants_trimmed {
            let tg = crate::modal_predicates::r2_trimmed_or_robust_raw_allowed(doc, src);
            if !tg.enabled {
                return Err(UiError::InvalidParam(tg.disabled_reason.unwrap_or_else(|| String::from("Trimmed-means ANOVA unavailable"))));
            }
        }
        if wants_lognormal {
            let lg = crate::modal_predicates::r2_one_way_lognormal_allowed(true, doc, src);
            if !lg.enabled {
                return Err(UiError::InvalidParam(lg.disabled_reason.unwrap_or_else(|| String::from("Lognormal ANOVA unavailable"))));
            }
        }
        if wants_paired {
            let selected = self.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
            let p = crate::modal_predicates::r1_paired_or_matched_allowed_for_selection(doc, src, selected);
            if !p.enabled {
                return Err(UiError::InvalidParam(p.disabled_reason.unwrap_or_else(|| String::from("Repeated measures unavailable"))));
            }
        }
        let saved_gg = self.saved_rm_geisser_greenhouse;
        let next_method = match norm.as_str() {
            "ordinary" | "ordinary_anova" | "anova" => OneWayMethod::OrdinaryAnova,
            "welch" | "welch_anova" => OneWayMethod::WelchAnova,
            "brown_forsythe" | "brown_forsythe_welch" | "brown_forsythe_and_welch" => OneWayMethod::BrownForsytheAndWelch,
            "kruskal" | "kruskal_wallis" => OneWayMethod::KruskalWallis,
            "friedman" => OneWayMethod::Friedman,
            "rm" | "repeated_measures" => OneWayMethod::RepeatedMeasures { geisser_greenhouse: saved_gg },
            "lognormal_ordinary" => OneWayMethod::LognormalOrdinary,
            "lognormal_welch" | "lognormal_welch_anova" => OneWayMethod::LognormalWelch,
            "lognormal_welch_bf" => OneWayMethod::LognormalWelchBf,
            "lognormal_rm" | "lognormal_repeated_measures" => OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: saved_gg },
            "trimmed" | "trimmed_means" | "trimmed_means_anova" | "t1way" => OneWayMethod::TrimmedMeansAnova,
            other => return Err(UiError::InvalidParam(format!("unknown one-way ANOVA method `{other}`"))),
        };
        self.set_one_way_method(next_method);
        Ok(())
    }

    /// Toggle the lognormal scale counterpart for the active one-way ANOVA method.
    pub fn toggle_one_way_lognormal(&mut self) {
        if let Some(AnalysisKind::OneWayAnova(a)) = self.draft.as_ref().map(|d| &d.kind) {
            let next_method = match a.method {
                OneWayMethod::OrdinaryAnova => OneWayMethod::LognormalOrdinary,
                OneWayMethod::LognormalOrdinary => OneWayMethod::OrdinaryAnova,
                OneWayMethod::WelchAnova => OneWayMethod::LognormalWelch,
                OneWayMethod::LognormalWelch => OneWayMethod::WelchAnova,
                OneWayMethod::BrownForsytheAndWelch => OneWayMethod::LognormalWelchBf,
                OneWayMethod::LognormalWelchBf => OneWayMethod::BrownForsytheAndWelch,
                OneWayMethod::RepeatedMeasures { geisser_greenhouse } => OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse },
                OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse } => OneWayMethod::RepeatedMeasures { geisser_greenhouse },
                OneWayMethod::KruskalWallis | OneWayMethod::Friedman | OneWayMethod::TrimmedMeansAnova => a.method,
            };
            self.set_one_way_method(next_method);
        }
    }

    /// Toggle Geisser-Greenhouse sphericity correction with document-aware REML gating.
    pub fn toggle_geisser_greenhouse_for_doc(&mut self, doc: &ProjectDocument) -> Result<(), UiError> {
        let reml_active = crate::modal_predicates::is_reml_mixed_effects_active(self, doc);
        let gate = crate::modal_predicates::r1b_sphericity_correction(self.paired_or_matched, reml_active);
        if !gate.enabled {
            return Err(UiError::InvalidParam(gate.disabled_reason.unwrap_or_else(|| String::from("Sphericity control is disabled."))));
        }
        let cur = self.draft.as_ref().is_some_and(|d| {
            matches!(
                d.kind,
                AnalysisKind::OneWayAnova(ref a)
                    if a.effective_sphericity_correction() == curvebook_doc::RmSphericityCorrection::GreenhouseGeisser
            )
        });
        self.set_geisser_greenhouse(!cur)
    }

    /// Set Geisser-Greenhouse sphericity correction on repeated-measures one-way ANOVA.
    pub fn set_geisser_greenhouse(&mut self, gg: bool) -> Result<(), UiError> {
        if !self.paired_or_matched {
            return Err(UiError::InvalidParam(String::from("Geisser-Greenhouse sphericity control is disabled when No matching is selected.")));
        }
        self.try_update_draft_kind(|k| match k {
            AnalysisKind::OneWayAnova(a) => {
                if a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry {
                    return Err(UiError::InvalidParam(String::from("Sphericity corrections are disabled when Mixed-Effects REML is active.")));
                }
                a.method = if matches!(a.method, OneWayMethod::LognormalRepeatedMeasures { .. }) {
                    OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: gg }
                } else {
                    OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg }
                };
                a.sphericity_correction =
                    Some(if gg { curvebook_doc::RmSphericityCorrection::GreenhouseGeisser } else { curvebook_doc::RmSphericityCorrection::None });
                Ok(true)
            }
            _ => Ok(false),
        })?;
        self.sync_rule_flags_from_kind();
        Ok(())
    }

    /// Enable or disable mixed-effects REML on One-Way or Factorial ANOVA drafts.
    pub fn set_mixed_effects_reml(&mut self, enabled: bool) {
        self.update_draft_kind(|k| {
            let (reml, mult) = match k {
                AnalysisKind::OneWayAnova(a) => (&mut a.mixed_effects_reml, &mut a.multiplicity),
                AnalysisKind::FactorialAnova(f) => (&mut f.mixed_effects_reml, &mut f.multiplicity),
                _ => return false,
            };
            *reml = enabled;
            if enabled && !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(mult.method) {
                let preserved_ctrl = mult.effective_control_column();
                mult.method = MultiplicityMethod::Bonferroni;
                mult.control_column = preserved_ctrl;
            }
            true
        });
        self.sync_rule_flags_from_kind();
    }

    /// Set denominator degrees-of-freedom approximation for REML / nested models.
    pub fn set_df_method(&mut self, method: MixedModelDfMethod) {
        self.update_draft_kind(|k| {
            let slot = match k {
                AnalysisKind::OneWayAnova(a) => &mut a.df_method,
                AnalysisKind::FactorialAnova(f) => &mut f.df_method,
                AnalysisKind::NestedComparison(n) => &mut n.df_method,
                _ => return false,
            };
            *slot = method;
            true
        });
        self.sync_rule_flags_from_kind();
    }

    /// Set residual covariance structure on One-Way or Factorial ANOVA drafts.
    pub fn set_residual_covariance(&mut self, cov: ResidualCovariance) {
        self.update_draft_kind(|k| {
            let slot = match k {
                AnalysisKind::OneWayAnova(a) => &mut a.residual_covariance,
                AnalysisKind::FactorialAnova(f) => &mut f.residual_covariance,
                _ => return false,
            };
            *slot = cov;
            true
        });
        self.sync_rule_flags_from_kind();
    }

    /// Toggle Welch's unequal-variance correction on two-group parametric drafts.
    pub fn set_welch_correction(&mut self, enabled: bool) -> Result<(), UiError> {
        let two_method = self.draft.as_ref().and_then(|s| match &s.kind {
            AnalysisKind::TwoGroupComparison(two) => Some(two.method),
            _ => None,
        });
        if let Some(method) = two_method {
            if !crate::modal_predicates::r4_two_group_welch_correction(method).enabled {
                if enabled {
                    return Err(UiError::InvalidParam(String::from("Welch's correction is disabled for paired or nonparametric tests.")));
                }
                self.welch_correction = false;
                return Ok(());
            }
            self.welch_correction = enabled;
            self.update_draft_kind(|k| match k {
                AnalysisKind::TwoGroupComparison(two) => {
                    two.method = match (two.method, enabled) {
                        (TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT, true) => TwoGroupMethod::LognormalWelchT,
                        (TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT, false) => TwoGroupMethod::LognormalUnpairedT,
                        (_, true) => TwoGroupMethod::WelchT,
                        (TwoGroupMethod::WelchT | TwoGroupMethod::UnpairedT, false) => TwoGroupMethod::UnpairedT,
                        (other, false) => other,
                    };
                    crate::modal_predicates::sanitize_two_group_method_options(two);
                    true
                }
                _ => false,
            });
            self.sync_rule_flags_from_kind();
        }
        Ok(())
    }

    /// Toggle automatic k-means cluster selection (`None` <-> `Some(3)`).
    pub fn toggle_k_means_auto(&mut self) {
        self.update_draft_kind(|k| match k {
            AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_means_k, .. }) => {
                *k_means_k = if k_means_k.is_none() { Some(3) } else { None };
                true
            }
            _ => false,
        });
        self.sync_rule_flags_from_kind();
    }

    /// Update GLM VIF computation flag on the active draft.
    pub fn set_glm_compute_vif(&mut self, enabled: bool) {
        self.update_draft_kind(|k| match k {
            AnalysisKind::GeneralizedLinearModel(glm) => {
                glm.compute_vif = enabled;
                true
            }
            _ => false,
        });
    }

    /// Pin or clear custom title on the draft [`curvebook_doc::AnalysisSpec`].
    pub fn set_custom_title(&mut self, custom: Option<String>) -> Result<(), UiError> {
        let Some(spec) = &mut self.draft else {
            return Err(UiError::NotFound(String::from("no active analysis draft")));
        };
        spec.set_custom_title(custom).map_err(|e| UiError::InvalidParam(e.to_string()))?;
        self.title_was_custom = spec.custom_title.is_some();
        Ok(())
    }

    pub(in crate::dialogs_canvas) fn set_draft_pcr_outcome(&mut self, outcome: Option<usize>) {
        self.mv_corr.pcr_outcome_column = outcome;
        if let Some(spec) = &mut self.draft {
            if let Some(col) = outcome {
                spec.selected_data_sets.retain(|&c| c != col);
            }
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &mut spec.kind {
                *pcr_outcome_column = outcome;
            }
        }
    }
}

fn restore_one_way_parametric_posthoc(a: &mut curvebook_doc::OneWayAnovaSpec, saved_method: MultiplicityMethod, saved_ctrl: Option<usize>) {
    let reml_active = a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry;
    let ctrl = saved_ctrl.or(match saved_method {
        MultiplicityMethod::Dunnett { control_column } => Some(control_column),
        _ => None,
    });
    let mut restored = saved_method;
    let welch_only = matches!(restored, MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3);
    if welch_only && !a.method.uses_welch_unequal_variances() {
        restored = if let Some(c) = ctrl { a.method.default_vs_control_multiplicity(c).method } else { a.method.default_all_pairs_multiplicity() };
    }
    if reml_active && !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(restored) {
        restored = MultiplicityMethod::Bonferroni;
    }
    a.multiplicity.method = restored;
    a.multiplicity.control_column = match restored {
        MultiplicityMethod::Dunnett { .. } => None,
        m if curvebook_doc::MultiplicitySpec::supports_control_column(m) => ctrl,
        _ => None,
    };
}

fn sync_one_way_welch_multiplicity(a: &mut curvebook_doc::OneWayAnovaSpec, prev_method: OneWayMethod) {
    if let Some(ctrl) = a.multiplicity.effective_control_column() {
        if a.multiplicity.method == prev_method.default_vs_control_multiplicity(ctrl).method {
            let prev_threshold = a.multiplicity.threshold;
            let prev_ci = a.multiplicity.report_confidence_intervals;
            a.multiplicity = a.method.default_vs_control_multiplicity(ctrl);
            a.multiplicity.threshold = prev_threshold;
            a.multiplicity.report_confidence_intervals = prev_ci;
        }
    } else if (matches!(a.multiplicity.method, MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3)
        && !a.method.uses_welch_unequal_variances())
        || (a.multiplicity.selected_pairs.is_none() && a.multiplicity.method == prev_method.default_all_pairs_multiplicity())
    {
        a.multiplicity.method = a.method.default_all_pairs_multiplicity();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisSpec, OneWayAnovaSpec, ResultSheet};

    #[test]
    fn set_one_way_method_resets_welch_only_posthoc_on_equal_variance_switch() {
        for welch_posthoc in [MultiplicityMethod::TamhaneT2, MultiplicityMethod::DunnettT3, MultiplicityMethod::GamesHowell] {
            let mut spec = OneWayAnovaSpec { method: OneWayMethod::WelchAnova, ..OneWayAnovaSpec::default() };
            spec.multiplicity.method = welch_posthoc;
            let rs = ResultSheet::new(AnalysisSpec::new("r-1", "d-1", AnalysisKind::OneWayAnova(spec)).expect("spec")).expect("rs");
            let mut ep = EditAnalysisParametersState::default();
            ep.open_for_result(&rs);
            ep.set_one_way_method(OneWayMethod::OrdinaryAnova);
            let Some(AnalysisKind::OneWayAnova(updated)) = ep.draft.as_ref().map(|d| &d.kind) else {
                panic!("expected OneWayAnova draft");
            };
            assert_eq!(updated.method, OneWayMethod::OrdinaryAnova);
            assert_eq!(updated.multiplicity.method, MultiplicityMethod::TukeyHsd);
        }
    }

    #[test]
    fn cb_1532_sphericity_control_updates_explicit_sphericity_correction() {
        let doc = ProjectDocument::new("Sphericity").expect("doc");
        let spec = OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
            sphericity_correction: Some(curvebook_doc::RmSphericityCorrection::HuynhFeldt),
            ..OneWayAnovaSpec::default()
        };
        let rs = ResultSheet::new(AnalysisSpec::new("r-rm", "d-1", AnalysisKind::OneWayAnova(spec)).expect("spec")).expect("rs");
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&rs);

        // Effective sphericity is HuynhFeldt (not GG), so toggling GG switches to GreenhouseGeisser.
        ep.toggle_geisser_greenhouse_for_doc(&doc).expect("toggle to GG");
        let Some(AnalysisKind::OneWayAnova(a1)) = ep.draft.as_ref().map(|d| &d.kind) else {
            panic!("expected OneWayAnova");
        };
        assert_eq!(a1.effective_sphericity_correction(), curvebook_doc::RmSphericityCorrection::GreenhouseGeisser);
        assert_eq!(a1.sphericity_correction, Some(curvebook_doc::RmSphericityCorrection::GreenhouseGeisser));

        // Disabling GG clears sphericity_correction to None (assuming sphericity).
        ep.set_geisser_greenhouse(false).expect("clear sphericity");
        let Some(AnalysisKind::OneWayAnova(a2)) = ep.draft.as_ref().map(|d| &d.kind) else {
            panic!("expected OneWayAnova");
        };
        assert_eq!(a2.effective_sphericity_correction(), curvebook_doc::RmSphericityCorrection::None);
        assert_eq!(a2.sphericity_correction, Some(curvebook_doc::RmSphericityCorrection::None));
    }

    #[test]
    fn cb_1898_cb_1904_cb_1936_control_column_and_welch_posthoc_restoration_and_reml() {
        // CB-1898: Welch vs-control (HolmBonferroni + control_column = Some(2)) survives Gaussian -> Nonparam -> Gaussian.
        let mut spec = OneWayAnovaSpec { method: OneWayMethod::WelchAnova, ..OneWayAnovaSpec::default() };
        spec.multiplicity.method = MultiplicityMethod::HolmBonferroni;
        spec.multiplicity.control_column = Some(2);
        let rs = ResultSheet::new(AnalysisSpec::new("r-w", "d-1", AnalysisKind::OneWayAnova(spec)).expect("spec")).expect("rs");
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&rs);
        ep.set_assume_gaussian(false);
        ep.set_assume_gaussian(true);
        let Some(AnalysisKind::OneWayAnova(restored)) = ep.draft.as_ref().map(|d| &d.kind) else {
            panic!("expected OneWayAnova");
        };
        assert_eq!(restored.multiplicity.method, MultiplicityMethod::HolmBonferroni);
        assert_eq!(restored.multiplicity.effective_control_column(), Some(2));

        // CB-1904: Welch + GamesHowell -> Nonparam -> RepeatedMeasures (equal-variance / RM) must NOT restore GamesHowell.
        let mut spec2 = OneWayAnovaSpec { method: OneWayMethod::WelchAnova, ..OneWayAnovaSpec::default() };
        spec2.multiplicity.method = MultiplicityMethod::GamesHowell;
        let rs2 = ResultSheet::new(AnalysisSpec::new("r-gh", "d-1", AnalysisKind::OneWayAnova(spec2)).expect("spec")).expect("rs");
        let mut ep2 = EditAnalysisParametersState::default();
        ep2.open_for_result(&rs2);
        ep2.set_assume_gaussian(false);
        ep2.set_paired_or_matched(true);
        ep2.set_assume_gaussian(true);
        let Some(AnalysisKind::OneWayAnova(restored2)) = ep2.draft.as_ref().map(|d| &d.kind) else {
            panic!("expected OneWayAnova");
        };
        assert!(!matches!(
            restored2.multiplicity.method,
            MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3
        ));

        // CB-1936: Dunnett(control=1) -> REML preserves control_column = Some(1) with REML-allowed Bonferroni.
        let mut spec3 = OneWayAnovaSpec { method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }, ..OneWayAnovaSpec::default() };
        spec3.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 1 };
        let rs3 = ResultSheet::new(AnalysisSpec::new("r-reml", "d-1", AnalysisKind::OneWayAnova(spec3)).expect("spec")).expect("rs");
        let mut ep3 = EditAnalysisParametersState::default();
        ep3.open_for_result(&rs3);
        ep3.set_mixed_effects_reml(true);
        let Some(AnalysisKind::OneWayAnova(reml_spec)) = ep3.draft.as_ref().map(|d| &d.kind) else {
            panic!("expected OneWayAnova");
        };
        assert_eq!(reml_spec.multiplicity.method, MultiplicityMethod::Bonferroni);
        assert_eq!(reml_spec.multiplicity.effective_control_column(), Some(1));
        assert!(ep3.compare_against_control);

        // CB-1897: set_confidence_percent synchronizes non-FDR multiplicity threshold.
        ep3.set_confidence_percent(99.0).expect("99%");
        let Some(AnalysisKind::OneWayAnova(conf_spec)) = ep3.draft.as_ref().map(|d| &d.kind) else {
            panic!("expected OneWayAnova");
        };
        assert!((conf_spec.multiplicity.threshold - 0.01).abs() < 1e-9);
    }

    #[test]
    fn matched_toggle_sets_and_clears_the_whole_three_way_design() {
        use curvebook_doc::{FactorialAnovaSpec, RmSphericityCorrection as Sph};

        let open = |spec: FactorialAnovaSpec, new: bool| {
            let rs = ResultSheet::new(AnalysisSpec::new("r", "d-1", AnalysisKind::FactorialAnova(spec)).expect("spec")).expect("rs");
            let mut ep = EditAnalysisParametersState::default();
            ep.open_for_result(&rs);
            ep.pending_create = new;
            ep
        };
        let factorial = |ep: &EditAnalysisParametersState| match ep.draft.as_ref().map(|d| &d.kind) {
            Some(AnalysisKind::FactorialAnova(f)) => f.clone(),
            other => panic!("expected FactorialAnova, got {other:?}"),
        };
        for columns in [vec![], vec![0, 1, 2]] {
            let unmatched =
                FactorialAnovaSpec { three_way: true, max_interaction_order: 3, multifactor_columns: columns, ..FactorialAnovaSpec::default() };
            for (new, correction) in [(true, Sph::GreenhouseGeisser), (false, Sph::None)] {
                let mut ep = open(unmatched.clone(), new);
                ep.set_paired_or_matched(true);
                let on = factorial(&ep);
                assert_eq!((on.three_way_rm_factors, on.sphericity_correction), (Some([false, false, true]), correction), "{on:?}");
                ep.set_paired_or_matched(false);
                assert_eq!(factorial(&ep), unmatched);
            }

            // A saved design is untouched when it is opened, or asked to be what it already is.
            let mut saved = unmatched.clone();
            saved.set_three_way_rm_factors([true, false, true], false);
            saved.sphericity_correction = Sph::HuynhFeldt;
            let mut ep = open(saved.clone(), false);
            assert!(ep.paired_or_matched);
            assert_eq!(factorial(&ep), saved);
            ep.set_paired_or_matched(true);
            assert_eq!(factorial(&ep), saved);
            // Saved by an earlier version without flags: also untouched.
            let legacy =
                FactorialAnovaSpec { repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched, multifactor_columns: vec![], ..unmatched };
            let mut ep = open(legacy.clone(), false);
            ep.set_paired_or_matched(true);
            assert_eq!(factorial(&ep), legacy);
        }
    }
}
