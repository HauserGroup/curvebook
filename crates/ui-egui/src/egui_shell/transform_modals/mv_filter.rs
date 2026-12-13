//! Multiple-Variables Filter & Transform modal body and formula validation.

use curvebook_doc::{AnalysisKind, AnalysisSpec, DerivedColumnFormula, TableKind, TransformAnalysisSpec};
use curvebook_math::SafeClamp;
use curvebook_transform::formula::parser::parse_formula;
use egui::{RichText, Ui};

use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::FormCtx;
use super::super::{PendingUiIntents, UiIntent, widgets};
use super::helpers::{
    TargetArchetypePickerCtx, TitleAtExt, TransformModalCtx, choice_pill, modal_pill_with_val, modal_text_field, render_target_archetype_selector,
    toggle_col_nonempty,
};
use super::state::MvFilterPredicateRow;

fn push_select_transform_draft(
    draft_spec: &mut Option<AnalysisSpec>,
    filter_formula: &str,
    target_arch: TableKind,
    derived: Vec<DerivedColumnFormula>,
    intents: &mut PendingUiIntents,
) {
    if let Some(spec) = draft_spec.as_mut()
        && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: ff, target_archetype: ta, derived_columns, ..
        }) = &mut spec.kind
    {
        *ff = (!filter_formula.trim().is_empty()).then(|| filter_formula.to_owned());
        *ta = target_arch;
        *derived_columns = derived;
        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
    }
}

pub(super) fn render_mv_filter_transform_body(ui: &mut Ui, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut draft_spec = app.canvas_dialogs.edit_params.draft.clone();
    let (mut filter_formula, target_arch, derived) = match draft_spec.as_ref().map(|s| &s.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, target_archetype, derived_columns, .. })) => {
            (filter_formula.clone().unwrap_or_default(), *target_archetype, derived_columns.clone())
        }
        _ => (
            state.mv_filter.filter_formula_draft.clone(),
            state.extract.target_kind.unwrap_or(TableKind::MultipleVariables),
            state.mv_filter.derived_cols.iter().map(|(t, f)| DerivedColumnFormula::new(t.clone(), f.clone())).collect(),
        ),
    };

    ui.horizontal_wrapped(|tabs| {
        for (idx, wid, lbl) in [
            (0usize, "edit.tab.transform", "1. Transform"),
            (1, "edit.tab.select_rows", "2. Select Rows"),
            (2, "edit.tab.select_cols", "3. Select Columns"),
            (3, "edit.tab.target_format", "4. Target Format"),
        ] {
            if modal_pill_with_val(tabs, tokens, meta, wid, "tab", lbl, (state.active_tab == idx, true)) {
                state.active_tab = idx;
            }
        }
    });
    widgets::divider(ui);

    match state.active_tab {
        0 => {
            ui.label(RichText::new("Derived Variable Formula:").strong().color(tokens.text_primary));
            ui.horizontal(|row| {
                row.label("Name:");
                let _ = modal_text_field(
                    row,
                    meta,
                    "edit.transform.derived_title",
                    "Derived Name",
                    &mut state.mv_filter.derived_title_draft,
                    Some("Derived1"),
                    110.0,
                );
                row.label("Expr:");
                let _ = modal_text_field(
                    row,
                    meta,
                    "edit.transform.formula",
                    "Derived Formula",
                    &mut state.mv_filter.formula_draft,
                    Some("= log10([Dose])"),
                    210.0,
                );
                let can_add = !state.mv_filter.derived_title_draft.trim().is_empty() && !state.mv_filter.formula_draft.trim().is_empty();
                let add_resp = row.add_enabled(
                    can_add,
                    crate::egui_shell::ui_kit::egui_button(row, "Add Derived", crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
                );
                FormCtx::modal(row, tokens, meta).record_modal(&add_resp, "edit.transform.add_derived", "button", "Add Derived", None, can_add);
                if add_resp.clicked() {
                    let t = state.mv_filter.derived_title_draft.trim().to_owned();
                    let f = state.mv_filter.formula_draft.trim().to_owned();
                    match parse_formula(&f) {
                        Ok(_) => {
                            if from_edit {
                                let mut next_d = derived.clone();
                                next_d.push(DerivedColumnFormula::new(t, f));
                                push_select_transform_draft(&mut draft_spec, &filter_formula, target_arch, next_d, intents);
                            } else {
                                state.mv_filter.derived_cols.push((t, f));
                            }
                            state.mv_filter.derived_title_draft.clear();
                            state.mv_filter.formula_draft.clear();
                            state.validation_error = None;
                        }
                        Err(err) => {
                            state.validation_error = Some(format!("Formula error: {err}"));
                        }
                    }
                }
            });
            if !derived.is_empty() {
                ui.add_space(4.0);
                for (idx, dcol) in derived.iter().enumerate() {
                    ui.horizontal(|drow| {
                        drow.label(
                            RichText::new(format!("{} = {}", dcol.title, dcol.formula))
                                .size(tokens.metrics.font_ui_small_pt)
                                .color(tokens.text_muted),
                        );
                        let (rem, rem_clicked) =
                            crate::egui_shell::ui_kit::secondary_button(drow, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new("Remove"));
                        if let Some(r) = rem.as_ref() {
                            FormCtx::modal(drow, tokens, meta).record_modal(
                                r,
                                &format!("edit.transform.derived.remove.{idx}"),
                                "button",
                                "Remove",
                                Some(dcol.title.clone()),
                                true,
                            );
                        }
                        if rem_clicked {
                            if from_edit {
                                let mut next_d = derived.clone();
                                if idx < next_d.len() {
                                    next_d.remove(idx);
                                }
                                push_select_transform_draft(&mut draft_spec, &filter_formula, target_arch, next_d, intents);
                            } else if idx < state.mv_filter.derived_cols.len() {
                                state.mv_filter.derived_cols.remove(idx);
                            }
                        }
                    });
                }
            }
        }
        1 => {
            ui.label(RichText::new("Conjunctive Row Filter Formula:").strong().color(tokens.text_primary));
            let fw = (ui.available_width() - 16.0).clamp_or_lo(180.0, 420.0);
            let fr = modal_text_field(
                ui,
                meta,
                "edit.transform.filter_formula",
                "Filter Formula",
                &mut filter_formula,
                Some("[Dose] > 0 && [Arm] == \"Drug\""),
                fw,
            );
            if fr.changed() {
                state.mv_filter.filter_formula_draft = filter_formula.clone();
                if from_edit {
                    push_select_transform_draft(&mut draft_spec, &filter_formula, target_arch, derived.clone(), intents);
                }
            }
            ui.horizontal(|row| {
                if crate::egui_shell::ui_kit::secondary_button(row, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new("+ Add Predicate Rule"))
                    .1
                {
                    state.mv_filter.filter_rows.push(MvFilterPredicateRow {
                        left_col: 0,
                        op: String::from(">"),
                        right_value_or_col: String::from("0"),
                        compare_variable: false,
                    });
                }
            });
            let mut rebuild_synth = false;
            for (idx, pred) in state.mv_filter.filter_rows.iter_mut().enumerate() {
                ui.horizontal(|prow| {
                    let col_lbl = ds.map_or_else(|| format!("Col{}", pred.left_col + 1), |s| s.title_at(pred.left_col));
                    if choice_pill(prow, tokens, &col_lbl, false, true).clicked()
                        && let Some(s) = ds
                    {
                        pred.left_col = (pred.left_col + 1) % s.archetype.column_count().max(1);
                    }
                    for op in [">", ">=", "<", "<=", "=="] {
                        if choice_pill(prow, tokens, op, pred.op == op, true).clicked() {
                            pred.op = op.to_owned();
                        }
                    }
                    if FormCtx::modal(prow, tokens, meta).modal_checkbox(
                        &format!("edit.transform.mv_filter.row.{idx}.vs_var"),
                        "vs Var",
                        pred.compare_variable,
                        &ControlEnablement::enabled(),
                    ) {
                        pred.compare_variable = !pred.compare_variable;
                    }
                    let _ = crate::egui_shell::ui_kit::input_border_scope(prow, tokens, |ui| {
                        ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut pred.right_value_or_col).hint_text("Value").desired_width(90.0))
                    });
                    if choice_pill(prow, tokens, "Build", false, true).clicked() {
                        rebuild_synth = true;
                    }
                });
            }
            if rebuild_synth {
                let synth = state
                    .mv_filter
                    .filter_rows
                    .iter()
                    .map(|row_p| {
                        let lname = ds.map_or_else(|| format!("V{}", row_p.left_col + 1), |s| s.title_at(row_p.left_col));
                        let rpart =
                            if row_p.compare_variable { format!("[{}]", row_p.right_value_or_col.trim()) } else { row_p.right_value_or_col.clone() };
                        format!("[{lname}] {} {rpart}", row_p.op)
                    })
                    .collect::<Vec<_>>()
                    .join(" && ");
                state.mv_filter.filter_formula_draft = synth.clone();
                filter_formula = synth.clone();
                if from_edit {
                    push_select_transform_draft(&mut draft_spec, &synth, target_arch, derived.clone(), intents);
                }
            }
        }
        2 => {
            ui.label(RichText::new("Selected Data Columns:").strong().color(tokens.text_primary));
            if let Some(s) = ds {
                let all_cols: Vec<usize> = (0..s.archetype.column_count()).collect();
                let mut selected = if from_edit {
                    let raw = draft_spec.as_ref().map(|d| d.selected_data_sets.clone()).unwrap_or_default();
                    if raw.is_empty() { all_cols } else { raw }
                } else if state.standalone_selected_cols.is_empty() {
                    all_cols
                } else {
                    state.standalone_selected_cols.clone()
                };
                ui.horizontal_wrapped(|row| {
                    for c in 0..s.archetype.column_count() {
                        let active = selected.contains(&c);
                        let cname = s.title_at(c);
                        if modal_pill_with_val(row, tokens, meta, &format!("edit.transform.col.{c}"), "checkbox", &cname, (active, true)) {
                            toggle_col_nonempty(&mut selected, c);
                            state.standalone_selected_cols = selected.clone();
                            if from_edit && let Some(spec) = draft_spec.as_mut() {
                                spec.selected_data_sets = selected.clone();
                                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
                            }
                        }
                    }
                });
            }
        }
        _ => {
            render_target_archetype_selector(
                ui,
                TargetArchetypePickerCtx { tokens, meta, state, from_edit, draft_spec: &mut draft_spec, intents },
                target_arch,
            );
        }
    }
    state.validation_error = validate_mv_formulas(&state.mv_filter.formula_draft, &filter_formula);
}

fn validate_mv_formulas(derived_expr: &str, filter_formula: &str) -> Option<String> {
    if !derived_expr.trim().is_empty()
        && let Err(err) = parse_formula(derived_expr.trim())
    {
        return Some(format!("Formula error: {err}"));
    }
    if !filter_formula.trim().is_empty()
        && let Err(err) = parse_formula(filter_formula.trim())
    {
        return Some(format!("Filter syntax: {err}"));
    }
    None
}
