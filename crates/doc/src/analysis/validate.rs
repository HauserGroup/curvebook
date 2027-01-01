//! Structural bounds validation for [`AnalysisKind`] payloads.

use super::{
    AnalysisKind, BaselineKind, ModelComparisonQuestion, ModelFormulaSpec, MonteCarloSpec, NonlinearFitSpec, ParameterScope, SimulationMode,
    SurvivalAnalysisSpec, TransformAnalysisSpec,
};
use crate::archetypes::MAX_CALCULATED_FORMULA_BYTES;
use crate::error::{DocError, MAX_DATA_SETS, validate_data_sets, validate_title};

/// Hard ceiling on UTF-8 byte length of custom nonlinear equation DSL source (`64 KiB`).
pub const MAX_CUSTOM_DSL_BYTES: usize = 65_536;

fn validate_model_formula(formula: &ModelFormulaSpec) -> Result<(), DocError> {
    validate_data_sets(formula.terms.len())
}

fn validate_survival_status_codes(status_codes: Option<&crate::SurvivalStatusCodes>) -> Result<(), DocError> {
    let Some(sc) = status_codes else { return Ok(()) };
    for code in [sc.event.as_ref(), sc.censored.as_ref()].into_iter().flatten() {
        if let crate::SurvivalStatusCode::Text(s) = code {
            validate_title(s)?;
        }
        if !code.is_valid() {
            return Err(DocError::EmptyIdentifier);
        }
    }
    Ok(())
}

fn validate_nonlinear_spec(nl: &NonlinearFitSpec) -> Result<(), DocError> {
    validate_title(&nl.equation_id)?;
    if let Some(dsl) = &nl.custom_dsl
        && dsl.len() > MAX_CUSTOM_DSL_BYTES
    {
        return Err(DocError::TitleTooLong { byte_len: dsl.len(), max: MAX_CUSTOM_DSL_BYTES });
    }
    validate_data_sets(nl.parameter_rules.len())?;
    for rule in &nl.parameter_rules {
        validate_title(&rule.name)?;
        if let ParameterScope::PerDatasetConstant(pairs) = &rule.scope {
            validate_data_sets(pairs.len())?;
        }
    }
    if let Some(cmp) = &nl.comparison {
        validate_title(cmp.alternative_equation_id())?;
    }
    if let Some(question) = &nl.comparison_question {
        match question {
            ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
                validate_title(alternative_equation_id)?;
            }
            ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
                validate_data_sets(shared_params.len())?;
                for param in shared_params {
                    validate_title(param)?;
                }
            }
            ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {}
            ModelComparisonQuestion::ParameterEqualsTheoretical { param, .. } => {
                validate_title(param)?;
            }
        }
    }
    if let Some(summary_param) = &nl.summary_parameter {
        validate_title(summary_param)?;
    }
    validate_data_sets(nl.relational_constraints.len())?;
    for rc in &nl.relational_constraints {
        validate_title(&rc.lhs_param)?;
        validate_title(&rc.rhs_param)?;
    }
    validate_data_sets(nl.mv_group_columns.len())?;
    validate_data_sets(nl.mv_x_columns.len())?;
    validate_data_sets(nl.mv_y_columns.len())?;
    if let Some(dist) = &nl.plot_distribution {
        validate_data_sets(dist.parameters.len())?;
        validate_data_sets(dist.parameter_hooks.len())?;
    }
    Ok(())
}

impl AnalysisKind {
    /// Validate nested string byte lengths and collection size caps across all [`AnalysisKind`]
    /// variants.
    pub fn validate_structural(&self) -> Result<(), DocError> {
        match self {
            Self::NonlinearRegression(nl) => validate_nonlinear_spec(nl)?,
            Self::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                predictor_columns,
                reference_levels,
                formula,
                covariate_profiles,
                nested_comparison,
                status_codes,
                ..
            }) => {
                validate_data_sets(predictor_columns.len())?;
                validate_data_sets(reference_levels.len())?;
                for (_, level) in reference_levels {
                    validate_title(level)?;
                }
                if let Some(f) = formula {
                    validate_model_formula(f)?;
                }
                if let Some(f) = nested_comparison {
                    validate_model_formula(f)?;
                }
                validate_data_sets(covariate_profiles.len())?;
                validate_survival_status_codes(status_codes.as_ref())?;
                for profile in covariate_profiles {
                    validate_title(&profile.label)?;
                    validate_data_sets(profile.numeric_values.len())?;
                    validate_data_sets(profile.categorical_values.len())?;
                    for (_, level) in &profile.categorical_values {
                        validate_title(level)?;
                    }
                }
            }
            Self::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_status_columns, mv_group_columns, status_codes, .. }) => {
                validate_data_sets(mv_status_columns.len())?;
                validate_data_sets(mv_group_columns.len())?;
                validate_survival_status_codes(status_codes.as_ref())?;
            }
            Self::GeneralizedLinearModel(glm) => {
                validate_data_sets(glm.predictor_columns.len())?;
                validate_data_sets(glm.reference_levels.len())?;
                for (_, level) in &glm.reference_levels {
                    validate_title(level)?;
                }
                if let Some(f) = &glm.formula {
                    validate_model_formula(f)?;
                }
                if let Some(f) = &glm.nested_comparison {
                    validate_model_formula(f)?;
                }
            }
            Self::MonteCarloSimulation(mc) => {
                if mc.tracked_scalars.len() > MonteCarloSpec::MAX_TRACKED_SCALARS {
                    return Err(DocError::TooManyDataSets { count: mc.tracked_scalars.len(), max: MonteCarloSpec::MAX_TRACKED_SCALARS });
                }
                if mc.hit_rules.len() > MonteCarloSpec::MAX_HIT_RULES {
                    return Err(DocError::TooManyDataSets { count: mc.hit_rules.len(), max: MonteCarloSpec::MAX_HIT_RULES });
                }
                if let Some(ds_id) = &mc.downstream_result_sheet_id {
                    ds_id.validate_non_empty_bounded()?;
                }
                for scalar in &mc.tracked_scalars {
                    validate_title(&scalar.label)?;
                    validate_title(&scalar.parameter_key)?;
                    if let Some(rid) = &scalar.result_sheet_id {
                        rid.validate_non_empty_bounded()?;
                    }
                }
            }
            Self::Transform(tx) => match tx {
                TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, .. } => {
                    validate_data_sets(baseline_columns.len())?;
                    if let Some(BaselineKind::ColumnsRowWise(cols) | BaselineKind::ColumnsMean(cols)) = baseline_kind {
                        validate_data_sets(cols.len())?;
                    }
                }
                TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, roles, .. } => {
                    if let Some(f) = filter_formula
                        && f.len() > MAX_CALCULATED_FORMULA_BYTES
                    {
                        return Err(DocError::TitleTooLong { byte_len: f.len(), max: MAX_CALCULATED_FORMULA_BYTES });
                    }
                    validate_data_sets(derived_columns.len())?;
                    for dc in derived_columns {
                        validate_title(&dc.title)?;
                        if dc.formula.len() > MAX_CALCULATED_FORMULA_BYTES {
                            return Err(DocError::TitleTooLong { byte_len: dc.formula.len(), max: MAX_CALCULATED_FORMULA_BYTES });
                        }
                    }
                    if let Some(r) = roles {
                        r.validate()?;
                    }
                }
                TransformAnalysisSpec::Simulate { equation_id, parameters, simulation_mode, .. } => {
                    validate_title(equation_id)?;
                    validate_data_sets(parameters.len())?;
                    for (name, _) in parameters {
                        validate_title(name)?;
                    }
                    if let Some(SimulationMode::Column(col_sim)) = simulation_mode {
                        validate_data_sets(col_sim.column_means.len())?;
                        validate_data_sets(col_sim.hooked_means.len())?;
                    } else if let Some(SimulationMode::Contingency2x2(cs)) = simulation_mode {
                        validate_data_sets(cs.fixed_totals.len())?;
                    }
                }
                _ => {}
            },
            Self::FactorialAnova(f) => {
                validate_data_sets(f.multifactor_columns.len())?;
                if let Some(form) = &f.formula {
                    validate_model_formula(form)?;
                }
            }
            Self::Ancova(a) => {
                validate_data_sets(a.covariate_columns.len())?;
            }
            Self::Manova(m) => {
                validate_data_sets(m.response_columns.len())?;
            }
            Self::TwoGroupComparison(tg) => {
                if let Some(eq) = &tg.equivalence
                    && let Some(reason) = &eq.reason
                {
                    validate_title(reason)?;
                }
            }
            Self::ImportedSnapshot(snapshot) => {
                validate_title(&snapshot.original_kind_label)?;
            }
            Self::OneWayAnova(ow) => {
                if let Some(pairs) = &ow.multiplicity.selected_pairs
                    && pairs.len() > MAX_DATA_SETS.saturating_mul(MAX_DATA_SETS)
                {
                    return Err(DocError::TooManyDataSets { count: pairs.len(), max: MAX_DATA_SETS.saturating_mul(MAX_DATA_SETS) });
                }
            }
            _ => {}
        }
        Ok(())
    }
}
