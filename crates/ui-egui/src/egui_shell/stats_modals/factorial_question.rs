//! Opt-in comparison question and target-factor controls for Factorial ANOVA (`#1.3b`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode, MultiplicityMethod, ProjectDocument, TableArchetype,
};
use egui::Ui;

use crate::egui_shell::form_ctx::{FormCtx, RadioItem, edit_analysis_draft};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use crate::i18n::tr;

use super::helpers::resolve_source_data_sheet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FactorialComparisonQuestion {
    None,
    AllPairs,
    VsControl,
    SelectedPairs,
}

fn current_factorial_question(f: &FactorialAnovaSpec) -> FactorialComparisonQuestion {
    if f.multiplicity.method == MultiplicityMethod::None {
        FactorialComparisonQuestion::None
    } else if f.multiplicity.effective_control_column().is_some() {
        FactorialComparisonQuestion::VsControl
    } else if f.multiplicity.selected_pairs.is_some() {
        FactorialComparisonQuestion::SelectedPairs
    } else {
        FactorialComparisonQuestion::AllPairs
    }
}

/// Resolve `(factor_index, factor_label, level_labels)` for the factors of a factorial ANOVA.
pub(super) fn factorial_factor_metadata(
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    f: &FactorialAnovaSpec,
    locale: &str,
) -> Vec<(usize, String, Vec<String>)> {
    let source_ds = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src));
    match source_ds.map(|ds| &ds.archetype) {
        Some(TableArchetype::MultipleVariables(mv)) if !f.multifactor_columns.is_empty() => f
            .multifactor_columns
            .iter()
            .enumerate()
            .filter_map(|(f_idx, &col_idx)| {
                let v = mv.variables.get(col_idx)?;
                let levels: Vec<String> = v.ordered_levels_with(&v.level_order).into_iter().map(|s| s.level).collect();
                Some((f_idx, v.title.clone(), levels))
            })
            .collect(),
        Some(TableArchetype::Grouped(g)) => {
            let row_levels: Vec<String> = (0..g.row_count())
                .map(|r| {
                    g.row_titles
                        .get(r)
                        .map(String::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map_or_else(|| format!("Row {}", r + 1), str::to_owned)
                })
                .collect();
            if f.three_way {
                // Three-way GroupedTable factor ordering matches `crates/stats-anova/src/sheet/factorial/grouped.rs`:
                // 0 = column factor 1 (`factor_1_name`), 1 = column factor 2 (`factor_2_name`), 2 = row factor.
                let grouping = g.three_way_grouping.as_ref();
                let f1_label =
                    grouping.map(|t| t.factor_1_name.trim()).filter(|s| !s.is_empty()).map_or_else(|| String::from("Factor A"), str::to_owned);
                let f2_label =
                    grouping.map(|t| t.factor_2_name.trim()).filter(|s| !s.is_empty()).map_or_else(|| String::from("Factor B"), str::to_owned);
                let f1_levels = grouping.map_or_else(|| vec![String::from("A1"), String::from("A2")], |t| t.factor_1_levels.to_vec());
                let f2_levels = grouping.map_or_else(|| vec![String::from("B1"), String::from("B2")], |t| t.factor_2_levels.to_vec());
                let row_trimmed = g.row_factor_title.trim();
                let row_label = if row_trimmed.is_empty() { String::from(tr(locale, "stat_params.fac.row_factor")) } else { row_trimmed.to_owned() };
                vec![(0, f1_label, f1_levels), (1, f2_label, f2_levels), (2, row_label, row_levels)]
            } else {
                let col_levels: Vec<String> = g
                    .data_sets
                    .iter()
                    .enumerate()
                    .map(|(i, ds)| {
                        let t = ds.title.trim();
                        if t.is_empty() { format!("Column {}", i + 1) } else { t.to_owned() }
                    })
                    .collect();
                vec![
                    (0, String::from(tr(locale, "stat_params.fac.row_factor")), row_levels),
                    (1, String::from(tr(locale, "stat_params.fac.column_factor")), col_levels),
                ]
            }
        }
        _ => Vec::new(),
    }
}

fn default_target_factor(f: &FactorialAnovaSpec, factors: &[(usize, String, Vec<String>)]) -> Option<usize> {
    if factors.is_empty() {
        return None;
    }
    if let Some(existing) = f.all_pairs_factor.or(f.control_factor)
        && factors.iter().any(|(idx, _, _)| *idx == existing)
    {
        return Some(existing);
    }
    if f.multifactor_columns.is_empty() && !f.three_way && factors.iter().any(|(idx, _, lv)| *idx == 1 && lv.len() >= 2) {
        return Some(1);
    }
    factors.iter().find(|(_, _, lv)| lv.len() >= 2).or_else(|| factors.first()).map(|(idx, _, _)| *idx)
}

/// Render the opt-in comparison question and target-factor picker at the top of the Factorial
/// ANOVA Comparisons tab (`#1.3b`, `SP8.4`).
pub(super) fn render_factorial_posthoc_question_controls(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    state: &mut super::StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let AnalysisKind::FactorialAnova(f) = &spec.kind else {
        return;
    };
    let locale = tokens.locale;
    let m = tokens.metrics;
    let factors = factorial_factor_metadata(doc, spec, f, locale);
    let cur_q = current_factorial_question(f);
    let def_factor = default_target_factor(f, &factors);
    let conf_alpha = spec.confidence_level.alpha();

    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(tr(locale, "stat_params.fac.question_title"), tr(locale, "stat_params.fac.question_tooltip"));

    if let Some(next_q) = form.radio_two_col(
        [
            RadioItem::new("edit.fac.question.none", tr(locale, "stat_params.fac.question.none"), FactorialComparisonQuestion::None),
            RadioItem::new("edit.fac.question.all_pairs", tr(locale, "stat_params.fac.question.all_pairs"), FactorialComparisonQuestion::AllPairs),
            RadioItem::new("edit.fac.question.vs_control", tr(locale, "stat_params.fac.question.vs_control"), FactorialComparisonQuestion::VsControl),
            RadioItem::new(
                "edit.fac.question.selected_pairs",
                tr(locale, "stat_params.fac.question.selected_pairs"),
                FactorialComparisonQuestion::SelectedPairs,
            ),
        ],
        |&q| cur_q == q,
    ) && next_q != cur_q
    {
        if cur_q != FactorialComparisonQuestion::None {
            state.toggle_memory.fac_question_prev = Some(super::SavedFactorialQuestion {
                method: f.multiplicity.method,
                control_column: f.multiplicity.control_column,
                selected_pairs: f.multiplicity.selected_pairs.clone(),
                family_mode: f.comparison_family_mode,
                control_factor: f.control_factor,
                all_pairs_factor: f.all_pairs_factor,
            });
        }
        let saved_prev = if cur_q == FactorialComparisonQuestion::None { state.toggle_memory.fac_question_prev.clone() } else { None };
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                let was_none = fa.multiplicity.method == MultiplicityMethod::None;
                match next_q {
                    FactorialComparisonQuestion::None => {
                        fa.multiplicity.method = MultiplicityMethod::None;
                        fa.multiplicity.control_column = None;
                        fa.multiplicity.selected_pairs = None;
                    }
                    FactorialComparisonQuestion::AllPairs => {
                        if let Some(prev) = saved_prev.as_ref()
                            && prev.control_column.is_none()
                            && prev.selected_pairs.is_none()
                            && prev.method != MultiplicityMethod::None
                            && !matches!(prev.method, MultiplicityMethod::Dunnett { .. })
                        {
                            fa.multiplicity.method = prev.method;
                            fa.multiplicity.control_column = None;
                            fa.multiplicity.selected_pairs = None;
                            fa.comparison_family_mode = prev.family_mode;
                            fa.all_pairs_factor = prev.all_pairs_factor.or(fa.all_pairs_factor).or(fa.control_factor).or(def_factor);
                            fa.control_factor = None;
                            return;
                        }
                        let target_f = fa.all_pairs_factor.or(fa.control_factor).or(def_factor);
                        if was_none || matches!(fa.multiplicity.method, MultiplicityMethod::Dunnett { .. }) {
                            if let Some(tf) = target_f {
                                fa.enable_simple_effects_holm(tf);
                            } else {
                                fa.all_pairs_factor = None;
                                fa.control_factor = None;
                                fa.comparison_family_mode = FactorialComparisonFamilyMode::TwoFactorFamilies;
                                fa.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                                fa.multiplicity.control_column = None;
                                fa.multiplicity.selected_pairs = None;
                            }
                            fa.multiplicity.threshold = conf_alpha;
                        } else {
                            fa.multiplicity.control_column = None;
                            fa.multiplicity.selected_pairs = None;
                            fa.all_pairs_factor = target_f;
                            fa.control_factor = None;
                        }
                    }
                    FactorialComparisonQuestion::VsControl => {
                        if let Some(prev) = saved_prev.as_ref()
                            && prev.selected_pairs.is_none()
                            && (matches!(prev.method, MultiplicityMethod::Dunnett { .. }) || prev.control_column.is_some())
                        {
                            fa.multiplicity.method = prev.method;
                            fa.multiplicity.control_column =
                                if matches!(prev.method, MultiplicityMethod::Dunnett { .. }) { None } else { prev.control_column };
                            fa.multiplicity.selected_pairs = None;
                            fa.comparison_family_mode = prev.family_mode;
                            fa.control_factor = prev.control_factor.or(fa.control_factor).or(fa.all_pairs_factor).or(def_factor);
                            fa.all_pairs_factor = None;
                            return;
                        }
                        fa.control_factor = fa.control_factor.or(fa.all_pairs_factor).or(def_factor);
                        fa.all_pairs_factor = None;
                        if was_none || !curvebook_doc::MultiplicitySpec::supports_control_column(fa.multiplicity.method) {
                            fa.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                            fa.multiplicity.threshold = conf_alpha;
                        }
                        if matches!(fa.multiplicity.method, MultiplicityMethod::Dunnett { .. }) {
                            fa.multiplicity.control_column = None;
                        } else if fa.multiplicity.control_column.is_none() {
                            fa.multiplicity.control_column = Some(0);
                        }
                        fa.multiplicity.selected_pairs = None;
                        if was_none
                            || !matches!(
                                fa.comparison_family_mode,
                                FactorialComparisonFamilyMode::Standard
                                    | FactorialComparisonFamilyMode::TwoFactorFamilies
                                    | FactorialComparisonFamilyMode::PerSliceFamilies
                            )
                        {
                            fa.comparison_family_mode = FactorialComparisonFamilyMode::TwoFactorFamilies;
                        }
                    }
                    FactorialComparisonQuestion::SelectedPairs => {
                        if let Some(prev) = saved_prev.as_ref()
                            && prev.control_column.is_none()
                            && let Some(prev_pairs) = prev.selected_pairs.as_ref()
                            && !prev_pairs.is_empty()
                        {
                            fa.multiplicity.method = prev.method;
                            fa.multiplicity.control_column = None;
                            fa.multiplicity.selected_pairs = Some(prev_pairs.clone());
                            fa.comparison_family_mode = prev.family_mode;
                            fa.control_factor = prev.control_factor.or(fa.control_factor).or(fa.all_pairs_factor).or(def_factor);
                            fa.all_pairs_factor = None;
                            return;
                        }
                        fa.control_factor = fa.control_factor.or(fa.all_pairs_factor).or(def_factor);
                        fa.all_pairs_factor = None;
                        if was_none || !curvebook_doc::MultiplicitySpec::supports_selected_pairs(fa.multiplicity.method) {
                            fa.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                            fa.multiplicity.threshold = conf_alpha;
                        }
                        fa.multiplicity.control_column = None;
                        if fa.multiplicity.selected_pairs.as_ref().is_none_or(Vec::is_empty) {
                            fa.multiplicity.selected_pairs = Some(vec![(0, 1)]);
                        }
                        if was_none
                            || !matches!(
                                fa.comparison_family_mode,
                                FactorialComparisonFamilyMode::Standard
                                    | FactorialComparisonFamilyMode::TwoFactorFamilies
                                    | FactorialComparisonFamilyMode::PerSliceFamilies
                            )
                        {
                            fa.comparison_family_mode = FactorialComparisonFamilyMode::TwoFactorFamilies;
                        }
                    }
                }
            }
        });
    }

    let family_uses_target = matches!(
        f.comparison_family_mode,
        FactorialComparisonFamilyMode::Standard | FactorialComparisonFamilyMode::TwoFactorFamilies | FactorialComparisonFamilyMode::PerSliceFamilies
    );
    if cur_q != FactorialComparisonQuestion::None && family_uses_target && factors.len() >= 2 {
        form.ui.add_space(m.space_sm);
        form.section_title_with_tooltip(tr(locale, "stat_params.fac.target_factor_title"), tr(locale, "stat_params.fac.target_factor_tooltip"));
        let active_f = match cur_q {
            FactorialComparisonQuestion::AllPairs => f.all_pairs_factor,
            FactorialComparisonQuestion::VsControl | FactorialComparisonQuestion::SelectedPairs => f.control_factor,
            FactorialComparisonQuestion::None => None,
        };
        if let Some(picked_f) = form.radio_grid(
            factors.iter().map(|(f_idx, lbl, _)| RadioItem::new(format!("edit.fac.target_factor.{f_idx}"), lbl.as_str(), *f_idx)),
            |&cand| active_f == Some(cand),
        ) {
            let n_levels = factors.iter().find(|(i, _, _)| *i == picked_f).map_or(0, |(_, _, lv)| lv.len());
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FactorialAnova(fa) = kind {
                    if cur_q == FactorialComparisonQuestion::AllPairs {
                        fa.all_pairs_factor = Some(picked_f);
                        fa.control_factor = None;
                    } else {
                        fa.control_factor = Some(picked_f);
                        fa.all_pairs_factor = None;
                    }
                    if let MultiplicityMethod::Dunnett { ref mut control_column } = fa.multiplicity.method
                        && n_levels > 0
                        && *control_column >= n_levels
                    {
                        *control_column = 0;
                    }
                    if let Some(ref mut ctrl) = fa.multiplicity.control_column
                        && n_levels > 0
                        && *ctrl >= n_levels
                    {
                        *ctrl = 0;
                    }
                    if let Some(ref mut pairs) = fa.multiplicity.selected_pairs
                        && n_levels >= 2
                    {
                        pairs.retain(|&(a, b)| a != b && a < n_levels && b < n_levels);
                        if pairs.is_empty() {
                            pairs.push((0, 1));
                        }
                    }
                }
            });
        }
    }
    ui.add_space(m.space_sm);
}
