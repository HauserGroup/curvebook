//! Cross-archetype analysis-spec column remapping helpers (`F24`).
//!
//! Extracted from `remap_analysis.rs` so each module stays cohesive and well within the LOC ceiling.

use curvebook_doc::{AnalysisKind, AnalysisSpec, CurveContrastFamily, GlmWeightSpec, ParameterScope, TableKind, TransformAnalysisSpec};

use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_analysis::SourceRemapMeta;

fn remap_cross_archetype_linear(
    spec: &mut AnalysisSpec,
    from_kind: TableKind,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    title: &str,
    conv_label: &str,
) -> Option<Result<(), String>> {
    match (from_kind, plan.target_table_kind) {
        (TableKind::Xy, TableKind::MultipleVariables) => {
            if !plan.x_injected_at_col0 || plan.all_unmappable() {
                return Some(Err(format!(
                    "Linear regression `{title}` cannot be preserved after {conv_label} conversion because X and Y series were restructured"
                )));
            }
            let old_y_cols: Vec<usize> =
                if spec.selected_data_sets.is_empty() { (0..plan.cols.len()).collect() } else { spec.selected_data_sets.clone() };
            if old_y_cols.len() != 1 {
                return Some(Err(format!(
                    "Linear regression `{title}` fits {} Y series against X, which cannot be preserved after {conv_label} conversion (MultipleVariables linear regression supports a single Y response column)",
                    old_y_cols.len()
                )));
            }
            let Some(&old_y) = old_y_cols.first() else {
                return Some(Err(format!("Linear regression `{title}` has no Y series to remap after {conv_label} conversion")));
            };
            match plan.cols.get(old_y) {
                Some(ColMapTarget::Exact(new_y)) => {
                    spec.selected_data_sets = vec![0, *new_y];
                    Some(Ok(()))
                }
                _ => Some(Err(format!("Linear regression `{title}` Y column {old_y} cannot be mapped after {conv_label} conversion"))),
            }
        }
        (TableKind::MultipleVariables, TableKind::Xy) => {
            if plan.all_unmappable() {
                return Some(Err(format!(
                    "Linear regression `{title}` cannot be preserved after {conv_label} conversion because columns were restructured"
                )));
            }
            let has_cat_in_sel = spec.selected_data_sets.iter().any(|c| !source_meta.mv_numeric_cols.contains(c));
            let mv_has_cat = source_meta.mv_numeric_cols.len() < plan.cols.len();
            if has_cat_in_sel || (spec.selected_data_sets.len() < 2 && mv_has_cat) {
                return Some(Err(format!("Linear regression `{title}` with categorical grouping cannot be preserved after {conv_label} conversion")));
            }
            let numeric_sel: Vec<usize> = if spec.selected_data_sets.is_empty() {
                source_meta.mv_numeric_cols.clone()
            } else {
                spec.selected_data_sets.iter().copied().filter(|c| source_meta.mv_numeric_cols.contains(c)).collect()
            };
            if let [x_col, y_col] = numeric_sel.as_slice()
                && matches!(plan.cols.get(*x_col), Some(ColMapTarget::MovedToX))
                && let Some(ColMapTarget::Exact(new_y)) = plan.cols.get(*y_col)
            {
                spec.selected_data_sets = vec![*new_y];
                Some(Ok(()))
            } else {
                Some(Err(format!(
                    "Linear regression `{title}` cannot be preserved after {conv_label} conversion because its X predictor column role changed"
                )))
            }
        }
        (TableKind::MultipleVariables, TableKind::Grouped) => Some(Err(format!(
            "Linear regression `{title}` cannot be preserved after {conv_label} conversion because Grouped tables regress Y columns on row spacing instead of a predictor column"
        ))),
        _ => None,
    }
}

fn remap_nl_curve_refs(
    nl: &mut curvebook_doc::NonlinearFitSpec,
    map_idx: impl Fn(usize) -> Option<usize>,
    title: &str,
    conv_label: &str,
) -> Result<(), String> {
    for rule in &mut nl.parameter_rules {
        if let ParameterScope::PerDatasetConstant(pairs) = &mut rule.scope {
            for (col, _) in pairs.iter_mut() {
                *col = map_idx(*col).ok_or_else(|| {
                    format!("Nonlinear regression `{title}` PerDatasetConstant curve {col} cannot be mapped after {conv_label} conversion")
                })?;
            }
        }
    }
    if let Some(contrasts) = &mut nl.parameter_contrasts
        && let CurveContrastFamily::VsControl { control_dataset_index } = &mut contrasts.family
    {
        *control_dataset_index = map_idx(*control_dataset_index).ok_or_else(|| {
            format!("Nonlinear regression `{title}` control curve {control_dataset_index} cannot be mapped after {conv_label} conversion")
        })?;
    }
    Ok(())
}

fn remap_cross_archetype_nonlinear(
    nl: &mut curvebook_doc::NonlinearFitSpec,
    selected_data_sets: &mut Vec<usize>,
    from_kind: TableKind,
    plan: &ConversionColPlan,
    title: &str,
    conv_label: &str,
) -> Option<Result<(), String>> {
    if nl.plot_distribution.is_some() {
        return None;
    }
    match (from_kind, plan.target_table_kind) {
        (TableKind::Xy, TableKind::MultipleVariables) => {
            if !plan.x_injected_at_col0 || plan.all_unmappable() {
                return Some(Err(format!(
                    "Nonlinear regression `{title}` cannot be preserved after {conv_label} conversion because X and Y series were restructured"
                )));
            }
            let old_y_cols: Vec<usize> = if selected_data_sets.is_empty() { (0..plan.cols.len()).collect() } else { selected_data_sets.clone() };
            let mut mapped_y = Vec::with_capacity(old_y_cols.len());
            for &old_y in &old_y_cols {
                match plan.cols.get(old_y) {
                    Some(ColMapTarget::Exact(new_y)) => mapped_y.push(*new_y),
                    _ => {
                        return Some(Err(format!(
                            "Nonlinear regression `{title}` Y column {old_y} cannot be mapped 1:1 after {conv_label} conversion"
                        )));
                    }
                }
            }
            if mapped_y.is_empty() {
                return Some(Err(format!("Nonlinear regression `{title}` has no Y series after {conv_label} conversion")));
            }
            if let Err(reason) = remap_nl_curve_refs(nl, |c| old_y_cols.iter().position(|&old| old == c), title, conv_label) {
                return Some(Err(reason));
            }
            nl.mv_x_columns = vec![0];
            nl.mv_group_columns.clear();
            if let [only_y] = mapped_y.as_slice() {
                nl.mv_y_column = Some(*only_y);
                nl.mv_y_columns.clear();
            } else {
                nl.mv_y_column = None;
                nl.mv_y_columns = mapped_y;
            }
            selected_data_sets.clear();
            Some(Ok(()))
        }
        (TableKind::MultipleVariables, TableKind::Xy) => {
            if !nl.mv_group_columns.is_empty() || plan.all_unmappable() {
                return Some(Err(format!(
                    "Nonlinear regression `{title}` grouped by categorical column(s) cannot be preserved after {conv_label} conversion"
                )));
            }
            let old_y_cols = nl.effective_mv_y_columns();
            let [x_col] = nl.mv_x_columns.as_slice() else {
                return Some(Err(format!(
                    "Nonlinear regression `{title}` cannot be preserved after {conv_label} conversion because its X predictor or Y response column roles changed"
                )));
            };
            if !matches!(plan.cols.get(*x_col), Some(ColMapTarget::MovedToX)) || old_y_cols.is_empty() {
                return Some(Err(format!(
                    "Nonlinear regression `{title}` cannot be preserved after {conv_label} conversion because its X predictor or Y response column roles changed"
                )));
            }
            let mut mapped_y = Vec::with_capacity(old_y_cols.len());
            for &old_y in &old_y_cols {
                match plan.cols.get(old_y) {
                    Some(ColMapTarget::Exact(new_y)) => mapped_y.push(*new_y),
                    _ => {
                        return Some(Err(format!("Nonlinear regression `{title}` Y column {old_y} cannot be mapped after {conv_label} conversion")));
                    }
                }
            }
            if let Err(reason) = remap_nl_curve_refs(nl, |c| mapped_y.get(c).copied(), title, conv_label) {
                return Some(Err(reason));
            }
            let next_selected = if !selected_data_sets.is_empty() && curvebook_doc::nl_selected_data_sets_are_curves(nl) {
                let mut subset = Vec::with_capacity(selected_data_sets.len());
                for &curve_idx in selected_data_sets.iter() {
                    let Some(&new_y) = mapped_y.get(curve_idx) else {
                        return Some(Err(format!(
                            "Nonlinear regression `{title}` selected curve {curve_idx} cannot be mapped after {conv_label} conversion"
                        )));
                    };
                    subset.push(new_y);
                }
                subset
            } else {
                mapped_y
            };
            nl.mv_x_columns.clear();
            nl.mv_y_column = None;
            nl.mv_y_columns.clear();
            *selected_data_sets = next_selected;
            Some(Ok(()))
        }
        (TableKind::MultipleVariables, TableKind::Grouped) => Some(Err(format!(
            "Nonlinear regression `{title}` cannot be preserved after {conv_label} conversion because Grouped tables fit Y columns against row spacing instead of a predictor column"
        ))),
        _ => None,
    }
}

fn remap_cross_archetype_glm(
    glm: &mut curvebook_doc::GlmSpec,
    selected_data_sets: &mut Vec<usize>,
    from_kind: TableKind,
    plan: &ConversionColPlan,
    title: &str,
    conv_label: &str,
) -> Option<Result<(), String>> {
    let simple_structure =
        matches!(glm.weights, GlmWeightSpec::None) && glm.formula.is_none() && glm.nested_comparison.is_none() && glm.reference_levels.is_empty();
    match (from_kind, plan.target_table_kind) {
        (TableKind::Xy, TableKind::MultipleVariables) => {
            if plan.x_injected_at_col0
                && simple_structure
                && glm.predictor_columns.len() == 1
                && let Some(ColMapTarget::Exact(new_y)) = plan.cols.get(glm.response_column)
            {
                glm.response_column = *new_y;
                glm.predictor_columns = vec![0];
                selected_data_sets.clear();
                Some(Ok(()))
            } else {
                Some(Err(format!("GLM `{title}` cannot be preserved after {conv_label} conversion")))
            }
        }
        (TableKind::MultipleVariables, TableKind::Xy) => {
            if simple_structure
                && let [x_col] = glm.predictor_columns.as_slice()
                && matches!(plan.cols.get(*x_col), Some(ColMapTarget::MovedToX))
                && let Some(ColMapTarget::Exact(new_y)) = plan.cols.get(glm.response_column)
            {
                glm.response_column = *new_y;
                glm.predictor_columns = vec![0];
                *selected_data_sets = vec![*new_y];
                Some(Ok(()))
            } else {
                Some(Err(format!(
                    "GLM `{title}` cannot be preserved after {conv_label} conversion because XY GLM supports only a single X predictor column"
                )))
            }
        }
        _ => None,
    }
}

fn remap_cross_archetype_bland_altman(
    ba: &mut curvebook_doc::BlandAltmanSpec,
    selected_data_sets: &mut Vec<usize>,
    from_kind: TableKind,
    plan: &ConversionColPlan,
    title: &str,
    conv_label: &str,
) -> Result<(), String> {
    if from_kind == TableKind::Xy {
        let is_x_vs_y = ba.xy_compare_x_vs_y.unwrap_or(plan.cols.len() == 1);
        if is_x_vs_y {
            if !plan.x_injected_at_col0 {
                return Err(format!(
                    "Bland-Altman `{title}` X-vs-Y comparison cannot be preserved after {conv_label} conversion because X is no longer a data column"
                ));
            }
            let y_old = ba.effective_xy_y_column();
            let Some(ColMapTarget::Exact(new_y)) = plan.cols.get(y_old) else {
                return Err(format!("Bland-Altman `{title}` Y column {y_old} cannot be mapped 1:1 after {conv_label} conversion"));
            };
            ba.column_a = 0;
            ba.column_b = *new_y;
            ba.xy_compare_x_vs_y = None;
            ba.xy_y_column = None;
            if !selected_data_sets.is_empty() {
                *selected_data_sets = vec![0, *new_y];
            }
            return Ok(());
        }
        let (Some(ColMapTarget::Exact(na)), Some(ColMapTarget::Exact(nb))) = (plan.cols.get(ba.column_a), plan.cols.get(ba.column_b)) else {
            return Err(format!("Bland-Altman `{title}` columns cannot be mapped 1:1 after {conv_label} conversion"));
        };
        ba.column_a = *na;
        ba.column_b = *nb;
        ba.xy_compare_x_vs_y = None;
        ba.xy_y_column = None;
        if !selected_data_sets.is_empty() {
            *selected_data_sets = vec![*na, *nb];
        }
        return Ok(());
    }
    if matches!(plan.cols.get(ba.column_a), Some(ColMapTarget::MovedToX)) {
        let Some(ColMapTarget::Exact(new_y)) = plan.cols.get(ba.column_b) else {
            return Err(format!("Bland-Altman `{title}` column_b ({}) cannot be mapped after {conv_label} conversion", ba.column_b));
        };
        ba.column_a = 0;
        ba.column_b = 1;
        ba.xy_compare_x_vs_y = Some(true);
        ba.xy_y_column = (*new_y != 0).then_some(*new_y);
        if !selected_data_sets.is_empty() {
            *selected_data_sets = vec![*new_y];
        }
        return Ok(());
    }
    if matches!(plan.cols.get(ba.column_b), Some(ColMapTarget::MovedToX)) {
        return Err(format!(
            "Bland-Altman `{title}` reference column (column_b = {}) moved to X on {conv_label} conversion (X-vs-Y mode cannot represent Y - X without negating bias)",
            ba.column_b
        ));
    }
    let (Some(ColMapTarget::Exact(na)), Some(ColMapTarget::Exact(nb))) = (plan.cols.get(ba.column_a), plan.cols.get(ba.column_b)) else {
        return Err(format!("Bland-Altman `{title}` columns cannot be mapped 1:1 after {conv_label} conversion"));
    };
    ba.column_a = *na;
    ba.column_b = *nb;
    ba.xy_compare_x_vs_y = Some(false);
    ba.xy_y_column = None;
    if !selected_data_sets.is_empty() {
        *selected_data_sets = vec![*na, *nb];
    }
    Ok(())
}

/// Handle analyses whose column/role semantics change across a table archetype conversion (`F24`).
///
/// Returns `Some(Ok(()))` when this function fully remapped `spec.selected_data_sets` and `spec.kind`,
/// `Some(Err(reason))` when the archetype change cannot preserve the compared columns/groups, or
/// `None` to fall through to standard positional remapping.
pub(super) fn try_remap_cross_archetype_analysis(
    spec: &mut AnalysisSpec,
    from_kind: TableKind,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
) -> Option<Result<(), String>> {
    let to_kind = plan.target_table_kind;
    let title = spec.effective_title().to_owned();
    let conv_label = format!("{} -> {}", from_kind.label(), to_kind.label());

    match &mut spec.kind {
        AnalysisKind::LinearRegression(_) => remap_cross_archetype_linear(spec, from_kind, plan, source_meta, &title, &conv_label),
        AnalysisKind::NonlinearRegression(nl) => {
            remap_cross_archetype_nonlinear(nl, &mut spec.selected_data_sets, from_kind, plan, &title, &conv_label)
        }
        AnalysisKind::Ancova(_)
            if matches!((from_kind, to_kind), (TableKind::Xy, TableKind::MultipleVariables) | (TableKind::MultipleVariables, TableKind::Xy)) =>
        {
            Some(Err(format!(
                "ANCOVA `{title}` cannot be preserved after {conv_label} conversion because wide XY series and tidy MultipleVariables (response, group, covariate) roles are incompatible"
            )))
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            remap_cross_archetype_glm(glm, &mut spec.selected_data_sets, from_kind, plan, &title, &conv_label)
        }
        AnalysisKind::BlandAltman(ba) if from_kind == TableKind::Xy || to_kind == TableKind::Xy => {
            Some(remap_cross_archetype_bland_altman(ba, &mut spec.selected_data_sets, from_kind, plan, &title, &conv_label))
        }
        AnalysisKind::TwoGroupComparison(tg)
            if from_kind == TableKind::MultipleVariables
                && to_kind != TableKind::MultipleVariables
                && (tg.mv_group_column.is_some() || tg.mv_response_column.is_some()) =>
        {
            Some(Err(format!(
                "Two-group comparison `{title}` using MultipleVariables group/response columns cannot be preserved after {conv_label} conversion"
            )))
        }
        AnalysisKind::FactorialAnova(fac)
            if from_kind == TableKind::MultipleVariables
                && to_kind == TableKind::Grouped
                && (!fac.multifactor_columns.is_empty() || fac.response_column.is_some()) =>
        {
            Some(Err(format!(
                "Factorial ANOVA `{title}` using MultipleVariables factor/response columns cannot be preserved after {conv_label} conversion"
            )))
        }
        AnalysisKind::CochranMantelHaenszel(_) if from_kind == TableKind::MultipleVariables && to_kind == TableKind::Contingency => {
            Some(Err(format!(
                "Cochran-Mantel-Haenszel `{title}` cannot be preserved after {conv_label} conversion because tidy factor columns and K x 4 stratum rows are incompatible"
            )))
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform: Some(_), .. })
            if from_kind == TableKind::Xy && to_kind != TableKind::Xy =>
        {
            Some(Err(format!("Math transform `{title}` with an X-axis transform cannot be preserved after {conv_label} conversion")))
        }
        AnalysisKind::MultipleRowTTests(_)
            if from_kind == TableKind::Column
                && matches!(to_kind, TableKind::Xy | TableKind::Grouped)
                && (spec.selected_data_sets.is_empty() && (plan.cols.len() > 2 || plan.cols.iter().any(|c| matches!(c, ColMapTarget::MovedToX)))) =>
        {
            Some(Err(format!(
                "Multiple row t tests `{title}` cannot be preserved after {conv_label} conversion because half-table column splitting differs from replicate-column comparison"
            )))
        }
        AnalysisKind::OneWayAnova(_) | AnalysisKind::LeveneTest(_)
            if spec.selected_data_sets.is_empty() && plan.cols.iter().any(|c| matches!(c, ColMapTarget::MovedToX | ColMapTarget::Unmappable)) =>
        {
            Some(Err(format!("`{title}` included column(s) that moved to X or cannot be mapped after {conv_label} conversion")))
        }
        _ => None,
    }
}
