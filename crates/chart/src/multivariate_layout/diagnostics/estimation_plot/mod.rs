//! Gardner–Altman (1986) and Cumming (2012) / Ho et al. (2019) bootstrap estimation plot builder.
//!
//! Renders two-group Gardner–Altman dual-axis figures (raw data + mean/CI alongside a scale-matched
//! floating difference axis with shaded BCa bootstrap half-violin) as well as stacked two-panel
//! Cumming estimation graphics for multi-group shared-control, paired/repeated-measures, adjacent-pairs,
//! standardized effect sizes (Hedges' *g* / `g_z`, Cliff's *delta*), and horizontal orientations.
//!
//! # References
//!
//! - Gardner, M. J., & Altman, D. G. (1986). Confidence intervals rather than *P* values:
//!   estimation rather than hypothesis testing. *BMJ* 292(6522):746–750.
//!   `doi:10.1136/bmj.292.6522.746`
//! - Cumming, G. (2012). *Understanding the New Statistics: Effect Sizes, Confidence Intervals, and
//!   Meta-Analysis*. Routledge. `doi:10.4324/9780203807002`
//! - Ho, J., Tumkaya, T., Aryal, S., Choi, H., & Claridge-Chang, A. (2019). Moving beyond
//!   *P* values: data analysis with estimation graphics. *Nature Methods* 16(7):565–566.
//!   `doi:10.1038/s41592-019-0470-3`

mod cumming_data;
mod multi_group;
mod paired;
mod shared;
mod two_group;

use self::multi_group::compile_cumming_estimation;
use self::two_group::compile_gardner_altman;
use super::super::multivariate::column_categorical_levels;
use super::{find_matching_result_where, resolve_analysis_source_data_sheet, resolve_source_data_sheet_checked};
use crate::scene::{ChartError, ChartScene};
use curvebook_doc::{AnalysisKind, CartesianOrientation, DataSheet, EstimationEffectSize, GraphSheet, ProjectDocument, TableArchetype, VariableRole};

/// Compile a Gardner–Altman or Cumming bootstrap estimation plot into `scene`.
pub(in crate::multivariate_layout) fn compile_estimation_plot(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    if should_use_cumming_layout(graph, doc) {
        return compile_cumming_estimation(graph, doc, scene, typography);
    }
    compile_gardner_altman(graph, doc, scene, typography)
}

fn should_use_cumming_layout(graph: &GraphSheet, doc: &ProjectDocument) -> bool {
    if graph.spec.orientation == CartesianOrientation::Horizontal {
        return true;
    }
    if matches!(graph.spec.estimation.effect_size, EstimationEffectSize::HedgesG | EstimationEffectSize::CliffsDelta) {
        return true;
    }
    let group_count = count_candidate_groups(graph, doc);
    if group_count >= 3 {
        return true;
    }
    false
}

fn count_candidate_groups(graph: &GraphSheet, doc: &ProjectDocument) -> usize {
    let mut dummy = Vec::new();
    if let Some(res) =
        find_matching_result_where(graph, doc, |r| matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_)))
    {
        if matches!(res.analysis.kind, AnalysisKind::TwoGroupComparison(_)) {
            return 2;
        }
        if !res.analysis.selected_data_sets.is_empty() {
            return res.analysis.selected_data_sets.len();
        }
        if let Some(ds) = resolve_analysis_source_data_sheet(res, graph, doc) {
            let use_series = matches!(&res.analysis.kind, AnalysisKind::OneWayAnova(a) if a.multiplicity.effective_control_column().is_none());
            return count_ds_groups(ds, graph, use_series, true);
        }
    }
    if let Some(ds) = resolve_source_data_sheet_checked(graph, doc, &mut dummy) {
        return count_ds_groups(ds, graph, true, false);
    }
    2
}

fn series_distinct_col_count(graph: &GraphSheet, ds: &DataSheet, limit: usize) -> Option<usize> {
    let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == ds.id);
    let mut seen = Vec::new();
    for s in &graph.spec.series {
        if (!has_own || s.source_sheet_id == ds.id) && s.data_set_index < limit && !seen.contains(&s.data_set_index) {
            seen.push(s.data_set_index);
        }
    }
    (seen.len() >= 2).then_some(seen.len())
}

fn count_ds_groups(ds: &DataSheet, graph: &GraphSheet, use_series: bool, is_one_way_anova: bool) -> usize {
    match &ds.archetype {
        TableArchetype::Column(col) => {
            if use_series {
                series_distinct_col_count(graph, ds, col.data_sets.len()).unwrap_or(col.data_sets.len())
            } else {
                col.data_sets.len()
            }
        }
        TableArchetype::Grouped(g) => {
            if use_series {
                series_distinct_col_count(graph, ds, g.data_sets.len()).unwrap_or(g.data_sets.len())
            } else {
                g.data_sets.len()
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if !is_one_way_anova {
                let cat_idx = graph
                    .spec
                    .multivariate
                    .as_ref()
                    .map(|m| m.x_column)
                    .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                    .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
                if let Some(var) = cat_idx.and_then(|ci| mv.variables.get(ci)) {
                    return column_categorical_levels(var, None).len();
                }
            }
            let numeric_fallback = || {
                if is_one_way_anova {
                    mv.variables.iter().filter(|v| !matches!(v.role, VariableRole::Categorical | VariableRole::Label)).count()
                } else {
                    mv.variables.len()
                }
            };
            if use_series {
                if is_one_way_anova {
                    let has_own = graph.spec.series.iter().any(|s| s.source_sheet_id == ds.id);
                    let mut seen = Vec::new();
                    for s in &graph.spec.series {
                        if (!has_own || s.source_sheet_id == ds.id)
                            && mv.variables.get(s.data_set_index).is_some_and(|v| !matches!(v.role, VariableRole::Categorical | VariableRole::Label))
                            && !seen.contains(&s.data_set_index)
                        {
                            seen.push(s.data_set_index);
                        }
                    }
                    if seen.len() >= 2 { seen.len() } else { numeric_fallback() }
                } else {
                    series_distinct_col_count(graph, ds, mv.variables.len()).unwrap_or_else(numeric_fallback)
                }
            } else {
                numeric_fallback()
            }
        }
        _ => 2,
    }
}
