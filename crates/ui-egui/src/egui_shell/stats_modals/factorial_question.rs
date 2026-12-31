//! Opt-in comparison question and target-factor controls for Factorial ANOVA (`#1.3b`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode, MultiplicityMethod, ProjectDocument, TableArchetype,
};
use egui::Ui;

use crate::egui_shell::form_ctx::{FormCtx, RadioItem, edit_analysis_draft};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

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
                let levels: Vec<String> = spec
                    .level_numbering
                    .iter()
                    .find(|n| n.columns == [col_idx] && !n.levels.is_empty())
                    .map(curvebook_doc::LevelNumbering::labels)
                    .unwrap_or_else(|| v.ordered_levels_with(&v.level_order).into_iter().map(|s| s.level).collect());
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
                let row_trimmed = g.row_factor_title.trim();
                let row_label = if row_trimmed.is_empty() { String::from(tr(locale, "stat_params.fac.row_factor")) } else { row_trimmed.to_owned() };
                let col_trimmed = g.column_factor_title.trim();
                let col_label =
                    if col_trimmed.is_empty() { String::from(tr(locale, "stat_params.fac.column_factor")) } else { col_trimmed.to_owned() };
                vec![(0, row_label, row_levels), (1, col_label, col_levels)]
            }
        }
        _ => Vec::new(),
    }
}

fn valid_factor_indices(doc: &ProjectDocument, spec: &AnalysisSpec, f: &FactorialAnovaSpec, factor_idx: usize, n_levels: usize) -> Vec<usize> {
    let is_grouped_two_way_col_factor = factor_idx == 1
        && !f.three_way
        && f.multifactor_columns.is_empty()
        && spec
            .source_sheet_id
            .as_ref()
            .and_then(|src| resolve_source_data_sheet(doc, src))
            .is_some_and(|ds| matches!(ds.archetype, TableArchetype::Grouped(_)));
    if is_grouped_two_way_col_factor && !spec.selected_data_sets.is_empty() {
        let mut cols: Vec<usize> = spec.selected_data_sets.iter().copied().filter(|&c| c < n_levels).collect();
        cols.sort_unstable();
        cols.dedup();
        return cols;
    }
    (0..n_levels).collect()
}

fn sanitize_multiplicity_for_valid_indices(mult: &mut curvebook_doc::MultiplicitySpec, valid: &[usize]) {
    let Some(&first) = valid.first() else {
        return;
    };
    if let MultiplicityMethod::Dunnett { ref mut control_column } = mult.method
        && !valid.contains(control_column)
    {
        *control_column = first;
    }
    if let Some(ref mut ctrl) = mult.control_column
        && !valid.contains(ctrl)
    {
        *ctrl = first;
    }
    if let Some(ref mut pairs) = mult.selected_pairs
        && let (Some(&a0), Some(&b0)) = (valid.first(), valid.get(1))
    {
        pairs.retain(|&(a, b)| a != b && valid.contains(&a) && valid.contains(&b));
        if pairs.is_empty() {
            pairs.push((a0, b0));
        }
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
                            if let Some(tf) = fa.control_factor {
                                let n_levels = factors.iter().find(|(i, _, _)| *i == tf).map_or(0, |(_, _, lv)| lv.len());
                                let valid = valid_factor_indices(doc, spec, fa, tf, n_levels);
                                sanitize_multiplicity_for_valid_indices(&mut fa.multiplicity, &valid);
                            }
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
                        if let Some(tf) = fa.control_factor {
                            let n_levels = factors.iter().find(|(i, _, _)| *i == tf).map_or(0, |(_, _, lv)| lv.len());
                            let valid = valid_factor_indices(doc, spec, fa, tf, n_levels);
                            sanitize_multiplicity_for_valid_indices(&mut fa.multiplicity, &valid);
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
                            if let Some(tf) = fa.control_factor {
                                let n_levels = factors.iter().find(|(i, _, _)| *i == tf).map_or(0, |(_, _, lv)| lv.len());
                                let valid = valid_factor_indices(doc, spec, fa, tf, n_levels);
                                sanitize_multiplicity_for_valid_indices(&mut fa.multiplicity, &valid);
                            }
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
                        if let Some(tf) = fa.control_factor {
                            let n_levels = factors.iter().find(|(i, _, _)| *i == tf).map_or(0, |(_, _, lv)| lv.len());
                            let valid = valid_factor_indices(doc, spec, fa, tf, n_levels);
                            sanitize_multiplicity_for_valid_indices(&mut fa.multiplicity, &valid);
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
            let valid = valid_factor_indices(doc, spec, f, picked_f, n_levels);
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FactorialAnova(fa) = kind {
                    if cur_q == FactorialComparisonQuestion::AllPairs {
                        fa.all_pairs_factor = Some(picked_f);
                        fa.control_factor = None;
                    } else {
                        fa.control_factor = Some(picked_f);
                        fa.all_pairs_factor = None;
                    }
                    sanitize_multiplicity_for_valid_indices(&mut fa.multiplicity, &valid);
                }
            });
        }
    }

    if cur_q == FactorialComparisonQuestion::SelectedPairs && family_uses_target {
        let target_f = f.control_factor.or(def_factor);
        let level_info = target_f.and_then(|tf| factors.iter().find(|(i, _, _)| *i == tf).map(|(_, _, lv)| (tf, lv.as_slice())));
        if let Some((tf, level_labels)) = level_info {
            let valid = valid_factor_indices(doc, spec, f, tf, level_labels.len());
            let mut all_pairs: Vec<(usize, usize)> = Vec::new();
            for (pos_a, &idx_a) in valid.iter().enumerate() {
                for &idx_b in valid.iter().skip(pos_a + 1) {
                    all_pairs.push((idx_a, idx_b));
                }
            }
            form.ui.add_space(m.space_sm);
            form.section_title_with_tooltip("Selected Level Pairs", "Choose which pairs of levels of the target factor to compare.");
            if all_pairs.is_empty() {
                form.ui
                    .label(egui::RichText::new("Need at least 2 levels in the target factor to select pairs.").small().color(form.tokens.text_muted));
            } else {
                let chosen = f.multiplicity.selected_pairs.as_deref().unwrap_or(&[]);
                let mut toggled: Option<(usize, usize)> = None;
                form.horizontal_wrapped(|row| {
                    for &(a, b) in &all_pairs {
                        let is_chosen = chosen.iter().any(|&(x, y)| (x == a && y == b) || (x == b && y == a));
                        let lbl_a = level_labels.get(a).map(String::as_str).unwrap_or("Level");
                        let lbl_b = level_labels.get(b).map(String::as_str).unwrap_or("Level");
                        let chip_lbl = format!("{lbl_a} vs. {lbl_b}");
                        let wid = format!("edit.fac.selected_pair.{a}.{b}");
                        let en = if is_chosen && chosen.len() <= 1 {
                            ControlEnablement::disabled("At least one level pair must remain selected.")
                        } else {
                            ControlEnablement::enabled()
                        };
                        if row.modal_seg_btn(&wid, &chip_lbl, is_chosen, &en) {
                            toggled = Some((a, b));
                        }
                    }
                });
                if let Some((a, b)) = toggled {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::FactorialAnova(fa) = kind {
                            let pairs = fa.multiplicity.selected_pairs.get_or_insert_with(Vec::new);
                            if let Some(pos) = pairs.iter().position(|&(x, y)| (x == a && y == b) || (x == b && y == a)) {
                                if pairs.len() > 1 {
                                    let _ = pairs.try_remove(pos);
                                }
                            } else {
                                pairs.push((a, b));
                            }
                        }
                    });
                }
            }
        }
    }
    ui.add_space(m.space_sm);
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{Cell, DataSheet, LevelNumbering, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, VariableRole};

    #[test]
    fn factorial_factor_metadata_prefers_spec_level_numbering_over_reordered_table() {
        let mut doc = ProjectDocument::new("FacMeta").expect("doc");
        let mut mv = MultipleVariablesTable::new(2, 4).expect("mv");
        mv.variables[0].title = String::from("Drug");
        mv.variables[0].role = VariableRole::Categorical;
        mv.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::Explicit(vec![String::from("B"), String::from("A")]), reversed: false };
        mv.variables[1].title = String::from("Y");
        for (r, lvl) in ["A", "A", "B", "B"].into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::text(lvl);
            mv.variables[1].cells[r] = Cell::number((r + 1) as f64);
        }
        doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");

        let fac = FactorialAnovaSpec { response_column: Some(1), multifactor_columns: vec![0], ..FactorialAnovaSpec::default() };
        let mut spec = AnalysisSpec::new("res-f", "mv-1", AnalysisKind::FactorialAnova(fac.clone())).expect("spec");
        spec.level_numbering = vec![LevelNumbering::single(0, vec![String::from("A"), String::from("B")])];

        let meta = factorial_factor_metadata(&doc, &spec, &fac, "en");
        assert_eq!(meta, vec![(0, String::from("Drug"), vec![String::from("A"), String::from("B")])]);
    }

    #[test]
    fn two_way_grouped_metadata_preserves_custom_row_and_column_factor_names() {
        use curvebook_doc::{GroupedTable, SubcolumnMode};

        let mut doc = ProjectDocument::new("FacNames").expect("doc");
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).expect("grp");
        grp.row_factor_title = String::from("Dose");
        grp.column_factor_title = String::from("Genotype");
        grp.row_titles = vec![String::from("Low"), String::from("High")];
        grp.data_sets[0].title = String::from("WT");
        grp.data_sets[1].title = String::from("KO");
        doc.add_data_sheet(DataSheet::new("g-names", "GN", TableArchetype::Grouped(grp)).expect("ds")).expect("add");
        let fac = FactorialAnovaSpec::default();
        let spec = AnalysisSpec::new("res-fn", "g-names", AnalysisKind::FactorialAnova(fac.clone())).expect("spec");
        let meta = factorial_factor_metadata(&doc, &spec, &fac, "en");
        assert_eq!(
            meta,
            vec![
                (0, String::from("Dose"), vec![String::from("Low"), String::from("High")]),
                (1, String::from("Genotype"), vec![String::from("WT"), String::from("KO")]),
            ]
        );
    }

    #[test]
    fn switching_grouped_target_factor_to_columns_clamps_control_and_pairs_to_selected_datasets() {
        use crate::egui_shell::UiIntent;
        use curvebook_doc::{GroupedTable, MultiplicitySpec, SubcolumnMode};

        let mut doc = ProjectDocument::new("GrpSwitch").expect("doc");
        let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 2).expect("grp");
        doc.add_data_sheet(DataSheet::new("g-1", "G", TableArchetype::Grouped(grp)).expect("ds")).expect("add");

        let click_col_factor = |fac: FactorialAnovaSpec| {
            let mut spec = AnalysisSpec::new("res-g", "g-1", AnalysisKind::FactorialAnova(fac)).expect("spec");
            spec.selected_data_sets = vec![2, 3];
            let ctx = egui::Context::default();
            let tokens = Tokens::default();
            let mut state = super::super::StatsModalsEguiState::default();
            let raw =
                || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
            let mut meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(raw(), |ui| {
                render_factorial_posthoc_question_controls(ui, &doc, &spec, &mut state, &tokens, &mut meta, &mut PendingUiIntents::default());
            });
            out.textures_delta.clear();

            let pos = meta.find_by_widget_id("edit.fac.target_factor.1").expect("target_factor.1").clipped_rect.center();
            let mut intents = PendingUiIntents::default();
            for pressed in [true, false] {
                let mut input = raw();
                input.events.push(egui::Event::PointerMoved(pos));
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
                let mut out_c = ctx.run_ui(input, |ui| {
                    render_factorial_posthoc_question_controls(ui, &doc, &spec, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
                });
                out_c.textures_delta.clear();
            }
            intents
                .intents()
                .iter()
                .find_map(|i| match i {
                    UiIntent::SetEditParamsDraft { spec } => match &spec.kind {
                        AnalysisKind::FactorialAnova(fa) => Some(fa.clone()),
                        _ => None,
                    },
                    _ => None,
                })
                .expect("SetEditParamsDraft on target_factor click")
        };

        // VsControl switching row (0) -> col (1) with selected_data_sets = [2, 3]: control 0 clamps to 2.
        let vs_ctrl = click_col_factor(FactorialAnovaSpec {
            control_factor: Some(0),
            comparison_family_mode: FactorialComparisonFamilyMode::TwoFactorFamilies,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: Some(0),
                selected_pairs: None,
            },
            ..FactorialAnovaSpec::default()
        });
        assert_eq!(vs_ctrl.control_factor, Some(1));
        assert_eq!(vs_ctrl.multiplicity.effective_control_column(), Some(2));
        assert_eq!(vs_ctrl.multiplicity.control_column, Some(2));

        // SelectedPairs switching row (0) -> col (1) with selected_data_sets = [2, 3]: (0, 1) clamps to (2, 3).
        let sel_pairs = click_col_factor(FactorialAnovaSpec {
            control_factor: Some(0),
            comparison_family_mode: FactorialComparisonFamilyMode::TwoFactorFamilies,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::HolmBonferroni,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: Some(vec![(0, 1)]),
            },
            ..FactorialAnovaSpec::default()
        });
        assert_eq!(sel_pairs.control_factor, Some(1));
        assert_eq!(sel_pairs.multiplicity.selected_pairs, Some(vec![(2, 3)]));
    }

    #[test]
    fn selected_pairs_picker_renders_and_toggles_level_pairs() {
        use crate::egui_shell::UiIntent;
        use curvebook_doc::{GroupedTable, MultiplicitySpec, SubcolumnMode};

        let mut doc = ProjectDocument::new("FacPairs").expect("doc");
        let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 2).expect("grp");
        doc.add_data_sheet(DataSheet::new("g-1", "G", TableArchetype::Grouped(grp)).expect("ds")).expect("add");

        let spec = AnalysisSpec::new(
            "res-g",
            "g-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                control_factor: Some(1),
                comparison_family_mode: FactorialComparisonFamilyMode::TwoFactorFamilies,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::HolmBonferroni,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: Some(vec![(0, 1)]),
                },
                ..FactorialAnovaSpec::default()
            }),
        )
        .expect("spec");

        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = super::super::StatsModalsEguiState::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(raw(), |ui| {
            render_factorial_posthoc_question_controls(ui, &doc, &spec, &mut state, &tokens, &mut meta, &mut PendingUiIntents::default());
        });
        out.textures_delta.clear();

        // Only pair (0, 1) is selected so it cannot be deselected (at least one pair required);
        // pair (0, 2) and (1, 2) are enabled and clickable.
        let p01 = meta.find_by_widget_id("edit.fac.selected_pair.0.1").expect("pair 0.1");
        assert!(!p01.enabled, "last remaining selected pair must be disabled from deselection");
        let p02 = meta.find_by_widget_id("edit.fac.selected_pair.0.2").expect("pair 0.2");
        assert!(p02.enabled, "unselected pair 0.2 must be enabled");
        assert!(meta.find_by_widget_id("edit.fac.selected_pair.1.2").is_some(), "pair 1.2 must render");

        let pos = p02.clipped_rect.center();
        let mut intents = PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw();
            input.events.push(egui::Event::PointerMoved(pos));
            input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            let mut out_c = ctx.run_ui(input, |ui| {
                render_factorial_posthoc_question_controls(ui, &doc, &spec, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
            });
            out_c.textures_delta.clear();
        }
        let updated = intents
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::SetEditParamsDraft { spec } => match &spec.kind {
                    AnalysisKind::FactorialAnova(fa) => fa.multiplicity.selected_pairs.clone(),
                    _ => None,
                },
                _ => None,
            })
            .expect("SetEditParamsDraft on pair 0.2 click");
        assert_eq!(updated, vec![(0, 1), (0, 2)]);
    }

    #[test]
    fn ew_a08_factorial_factor_names_and_editable_two_way_inputs() {
        use curvebook_doc::{DataSheet, GroupedTable, SheetId, SubcolumnMode};

        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).expect("grouped");
        g.row_factor_title = String::from("Drug");
        g.column_factor_title = String::from("Time");
        let ds = DataSheet::new(SheetId::new("g-ew8"), "G", TableArchetype::Grouped(g)).expect("sheet");
        let mut doc = ProjectDocument::new("EW-A08").expect("doc");
        doc.data_sheets.push(ds);
        let fac = FactorialAnovaSpec::default();
        let spec = AnalysisSpec::new(SheetId::new("r-ew8"), SheetId::new("g-ew8"), AnalysisKind::FactorialAnova(fac.clone())).expect("spec");

        // 1. factorial_three_way::factorial_factor_names returns custom column_factor_title.
        let names = super::super::factorial_three_way::factorial_factor_names(&doc, &spec, &fac, "en");
        assert_eq!(names, vec![String::from("Drug"), String::from("Time")]);

        // Empty column_factor_title falls back to localized default.
        let mut doc_empty = doc.clone();
        if let TableArchetype::Grouped(ref mut grp) = doc_empty.data_sheets[0].archetype {
            grp.column_factor_title.clear();
        }
        let fallback_names = super::super::factorial_three_way::factorial_factor_names(&doc_empty, &spec, &fac, "en");
        assert_eq!(fallback_names, vec![String::from("Drug"), String::from(tr("en", "transform.extract.role.column_factor"))]);

        // 2. Editable Row/Column factor inputs expose AccessKit textbox metadata and stage renames until OK.
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        // Warm up Grid layout so frame-2 clipped_rect reflects settled column widths.
        let mut intents = PendingUiIntents::default();
        let mut state = super::super::StatsModalsEguiState { open_generation: 1, ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        for _ in 0..2 {
            meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(raw(), |ui| {
                let mut form = FormCtx::modal(ui, &tokens, &mut meta);
                let TableArchetype::Grouped(grp) = &doc.data_sheets[0].archetype else { return };
                super::super::factorial_mv::render_two_way_factor_name_inputs(&mut form, "g-ew8", grp, &mut state);
            });
            out.textures_delta.clear();
        }

        let row_box = meta.find_by_widget_id("edit.fac.row_factor_title").expect("row factor textbox");
        let col_box = meta.find_by_widget_id("edit.fac.col_factor_title").expect("col factor textbox");
        assert_eq!(row_box.role, "textbox");
        assert_eq!(col_box.role, "textbox");
        assert_eq!(row_box.label, tr("en", "stat_params.fac.row_factor"));
        assert_eq!(col_box.label, tr("en", "stat_params.fac.column_factor"));
        assert_eq!(row_box.value, Some(serde_json::json!("Drug")));
        assert_eq!(col_box.value, Some(serde_json::json!("Time")));

        // Focus col_box, replace text with "Dose", press Enter & blur -> NEVER emits table.setTitles directly.
        let pos = col_box.clipped_rect.center();
        let step = |events: Vec<egui::Event>, st: &mut super::super::StatsModalsEguiState, ints: &mut PendingUiIntents| -> FrameInspectMeta {
            let mut input = raw();
            input.events = events;
            let mut m = FrameInspectMeta::default();
            let mut out_step = ctx.run_ui(input, |ui| {
                let mut form = FormCtx::modal(ui, &tokens, &mut m);
                let TableArchetype::Grouped(grp) = &doc.data_sheets[0].archetype else { return };
                super::super::factorial_mv::render_two_way_factor_name_inputs(&mut form, "g-ew8", grp, st);
            });
            out_step.textures_delta.clear();
            let _ = ints;
            m
        };
        let _ = step(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            ],
            &mut state,
            &mut intents,
        );
        let _ = step(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
            &mut state,
            &mut intents,
        );
        let _ = step(
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers { ctrl: true, command: true, ..egui::Modifiers::NONE },
            }],
            &mut state,
            &mut intents,
        );
        let m_typed = step(vec![egui::Event::Text(String::from("Dose"))], &mut state, &mut intents);
        assert_eq!(
            m_typed.find_by_widget_id("edit.fac.col_factor_title").and_then(|n| n.value.clone()),
            Some(serde_json::json!("Dose")),
            "focused={:?}, intents={:?}",
            ctx.memory(|mem| mem.focused()),
            intents.intents()
        );
        let _ = step(
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            &mut state,
            &mut intents,
        );
        // Click outside to blur.
        let away = egui::pos2(750.0, 550.0);
        let _ = step(
            vec![
                egui::Event::PointerMoved(away),
                egui::Event::PointerButton { pos: away, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: away, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
            &mut state,
            &mut intents,
        );
        assert!(
            !intents
                .intents()
                .iter()
                .any(|i| matches!(i, crate::egui_shell::UiIntent::EngineCommand { command_id, .. } if command_id == "table.setTitles")),
            "blur/Enter must not emit table.setTitles before OK"
        );
        assert_eq!(state.fac_pending_col_title, Some((String::from("g-ew8"), String::from("Dose"))));

        // Cancel / Esc (reset_closed_session) drops the staged rename cleanly.
        state.reset_closed_session();
        assert_eq!(state.fac_pending_col_title, None);
        assert_eq!(state.fac_pending_row_title, None);
    }

    #[test]
    fn ew_a08_pending_factor_title_commits_only_on_ok_not_cancel() {
        use curvebook_doc::{DataSheet, GroupedTable, SheetId, SubcolumnMode};

        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).expect("grouped");
        g.row_factor_title = String::from("Drug");
        g.column_factor_title = String::from("Time");
        let ds = DataSheet::new(SheetId::new("g-ew8-ok"), "G", TableArchetype::Grouped(g)).expect("sheet");
        let mut doc = ProjectDocument::new("EW-A08-OK").expect("doc");
        doc.data_sheets.push(ds);
        let spec = AnalysisSpec::new(SheetId::new("r-ew8-ok"), SheetId::new("g-ew8-ok"), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))
            .expect("spec");
        let rs = curvebook_doc::ResultSheet::new(spec).expect("rs");
        doc.result_sheets.push(rs);
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let r_id = SheetId::new("r-ew8-ok");
        if let Some(rs_copy) = app.document().result_sheet(&r_id).cloned() {
            app.canvas_dialogs.edit_params.open_for_result(&rs_copy);
        }
        app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::EditAnalysisParameters { result_sheet_id: r_id };

        // Cancel discards staged title.
        app.egui_views.stats_modals.fac_pending_col_title = Some((String::from("g-ew8-ok"), String::from("CancelledName")));
        let _ = crate::egui_shell::dialog_actions::execute_dialog_button_action(&mut app, "cancel").expect("cancel");
        let col_after_cancel = match &app.document().data_sheets[0].archetype {
            TableArchetype::Grouped(grp) => grp.column_factor_title.clone(),
            _ => String::new(),
        };
        assert_eq!(col_after_cancel, "Time");
        assert_eq!(app.egui_views.stats_modals.fac_pending_col_title, None);

        // Re-open and OK applies staged title via table.setTitles even when analysis params are unchanged.
        let r_id = SheetId::new("r-ew8-ok");
        if let Some(rs_copy) = app.document().result_sheet(&r_id).cloned() {
            app.canvas_dialogs.edit_params.open_for_result(&rs_copy);
        }
        app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::EditAnalysisParameters { result_sheet_id: r_id };
        app.egui_views.stats_modals.fac_pending_col_title = Some((String::from("g-ew8-ok"), String::from("Dose")));
        let _ = crate::egui_shell::dialog_actions::execute_dialog_button_action(&mut app, "ok").expect("ok");
        let col_after_ok = match &app.document().data_sheets[0].archetype {
            TableArchetype::Grouped(grp) => grp.column_factor_title.clone(),
            _ => String::new(),
        };
        assert_eq!(col_after_ok, "Dose");
        assert_eq!(app.egui_views.stats_modals.fac_pending_col_title, None);
    }
}
