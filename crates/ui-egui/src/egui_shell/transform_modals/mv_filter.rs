//! Multiple-Variables Filter & Transform modal body and formula validation.

use curvebook_doc::{AnalysisKind, AnalysisSpec, DerivedColumnFormula, TableKind, TransformAnalysisSpec};
use curvebook_math::SafeClamp;
use curvebook_transform::formula::parser::parse_formula;
use egui::RichText;

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{CheckItem, FormCtx};
use super::super::ui_kit::{ButtonRole, ButtonSpec, ModalUnderlineTabSpec, ghost_button, modal_underline_tab_bar};
use super::super::{PendingUiIntents, UiIntent};
use super::helpers::{
    TargetArchetypePickerCtx, TitleAtExt, TransformModalCtx, modal_text_field, render_target_archetype_selector, toggle_col_nonempty,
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

/// The row-filter formula that the listed rules stand for; empty when there are none.
fn formula_from_rules(rules: &[MvFilterPredicateRow], ds: Option<&curvebook_doc::DataSheet>) -> String {
    rules
        .iter()
        .map(|rule| {
            let name = ds.map_or_else(|| format!("V{}", rule.left_col + 1), |s| s.title_at(rule.left_col));
            let right = if rule.compare_variable { format!("[{}]", rule.right_value_or_col.trim()) } else { rule.right_value_or_col.clone() };
            format!("[{name}] {} {right}", rule.op)
        })
        .collect::<Vec<_>>()
        .join(" && ")
}

pub(super) fn render_mv_filter_transform_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let app = cx.app;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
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

    let mv_tabs = [
        ModalUnderlineTabSpec::new("edit.tab.transform", "1. Transform"),
        ModalUnderlineTabSpec::new("edit.tab.select_rows", "2. Select Rows"),
        ModalUnderlineTabSpec::new("edit.tab.select_cols", "3. Select Columns"),
        ModalUnderlineTabSpec::new("edit.tab.target_format", "4. Target Format"),
    ];
    if let Some(idx) = modal_underline_tab_bar(form.ui, tokens, form.meta, &mv_tabs, state.active_tab, form.z_layer) {
        state.active_tab = idx;
    }
    form.ui.add_space(tokens.metrics.space_xs);

    match state.active_tab {
        0 => {
            form.section_title("Derived Variable Formula");
            form.horizontal(|row| {
                row.ui.label("Name:");
                let _ = modal_text_field(
                    row,
                    "edit.transform.derived_title",
                    "Derived Name",
                    &mut state.mv_filter.derived_title_draft,
                    Some("Derived1"),
                    110.0,
                );
                row.ui.label("Expr:");
                let _ = modal_text_field(
                    row,
                    "edit.transform.formula",
                    "Derived Formula",
                    &mut state.mv_filter.formula_draft,
                    Some("= log10([Dose])"),
                    210.0,
                );
                let can_add = !state.mv_filter.derived_title_draft.trim().is_empty() && !state.mv_filter.formula_draft.trim().is_empty();
                let (add_opt, add_clicked) = ghost_button(
                    row.ui,
                    tokens,
                    None,
                    ButtonSpec {
                        enabled: can_add,
                        disabled_reason: (!can_add).then_some("Enter both a variable name and formula"),
                        height: tokens.metrics.min_hit_target_pt,
                        z_layer: row.z_layer,
                        tooltip_mode: row.tooltip_mode(),
                        ..ButtonSpec::new("Add Derived")
                    },
                );
                if let Some(add_resp) = add_opt.as_ref() {
                    row.record_modal(add_resp, "edit.transform.add_derived", "button", "Add Derived", None, can_add);
                }
                if add_clicked {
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
                form.ui.add_space(4.0);
                for (idx, dcol) in derived.iter().enumerate() {
                    form.horizontal(|drow| {
                        drow.ui.label(
                            RichText::new(format!("{} = {}", dcol.title, dcol.formula))
                                .size(tokens.metrics.font_ui_small_pt)
                                .color(tokens.text_muted),
                        );
                        let (rem, rem_clicked) =
                            ghost_button(drow.ui, tokens, None, ButtonSpec { height: tokens.metrics.min_hit_target_pt, ..ButtonSpec::new("Remove") });
                        if let Some(r) = rem.as_ref() {
                            drow.record_modal(r, &format!("edit.transform.derived.remove.{idx}"), "button", "Remove", Some(dcol.title.clone()), true);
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
            form.section_title("Conjunctive Row Filter Formula");
            let fw = (form.ui.available_width() - 16.0).clamp_or_lo(180.0, 420.0);
            let fr = modal_text_field(
                form,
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
            form.horizontal(|row| {
                let add_spec = crate::egui_shell::ui_kit::ButtonSpec {
                    widget_id: "edit.transform.mv_filter.add_rule",
                    height: tokens.metrics.min_hit_target_pt,
                    z_layer: crate::inspect::ZLayer::ModalDialog,
                    ..crate::egui_shell::ui_kit::ButtonSpec::new("+ Add Filter Rule")
                };
                if ghost_button(row.ui, tokens, Some(row.meta), add_spec).1 {
                    state.mv_filter.filter_rows.push(MvFilterPredicateRow {
                        left_col: 0,
                        op: String::from(">"),
                        right_value_or_col: String::from("0"),
                        compare_variable: false,
                    });
                }
            });
            let mut rebuild_synth = false;
            let mut remove_idx: Option<usize> = None;
            let min_h = tokens.metrics.min_hit_target_pt;
            for (idx, pred) in state.mv_filter.filter_rows.iter_mut().enumerate() {
                form.horizontal_wrapped(|prow| {
                    let col_lbl = ds.map_or_else(|| format!("Col{}", pred.left_col + 1), |s| s.title_at(pred.left_col));
                    let col_wid = format!("edit.transform.mv_filter.row.{idx}.col");
                    let col_acc = format!("Rule {} column: {col_lbl}", idx + 1);
                    if ghost_button(
                        prow.ui,
                        tokens,
                        Some(prow.meta),
                        ButtonSpec {
                            widget_id: &col_wid,
                            a11y_label_override: Some(&col_acc),
                            height: min_h,
                            z_layer: crate::inspect::ZLayer::ModalDialog,
                            ..ButtonSpec::new(&col_lbl)
                        },
                    )
                    .1 && let Some(s) = ds
                    {
                        pred.left_col = (pred.left_col + 1) % s.archetype.column_count().max(1);
                    }
                    for (op_idx, op) in [">", ">=", "<", "<=", "==", "!="].iter().enumerate() {
                        let active = pred.op == *op;
                        let role = if active { ButtonRole::Toggle } else { ButtonRole::Ghost };
                        let (op_resp, op_clicked) = crate::egui_shell::ui_kit::button(
                            prow.ui,
                            tokens,
                            None,
                            role,
                            ButtonSpec { height: min_h, selected: active, ..ButtonSpec::new(op) },
                        );
                        let op_acc = format!("Rule {} operator {op}", idx + 1);
                        if let Some(r) = op_resp.as_ref() {
                            r.widget_info({
                                let acc = op_acc.clone();
                                move || egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, acc.clone())
                            });
                            prow.record_response(
                                r,
                                crate::egui_shell::FrameInspectEntryInput::new(
                                    &format!("edit.transform.mv_filter.row.{idx}.op.{op_idx}"),
                                    "radio",
                                    &op_acc,
                                )
                                .value(Some(serde_json::json!(active))),
                            );
                        }
                        if op_clicked {
                            pred.op = (*op).to_owned();
                        }
                    }
                    if prow.modal_checkbox(
                        &format!("edit.transform.mv_filter.row.{idx}.vs_var"),
                        "Compare to variable",
                        pred.compare_variable,
                        &ControlEnablement::enabled(),
                    ) {
                        pred.compare_variable = !pred.compare_variable;
                    }
                    let val_resp = crate::egui_shell::ui_kit::input_border_scope(prow.ui, tokens, |ui| {
                        ui.add_sized(
                            egui::vec2(96.0, min_h),
                            crate::egui_shell::ui_kit::singleline_text_edit(&mut pred.right_value_or_col)
                                .id(egui::Id::unique(("edit.transform.mv_filter.row.value", idx)))
                                .hint_text("Value"),
                        )
                    });
                    let val_acc = format!("Rule {} comparison value", idx + 1);
                    val_resp.widget_info({
                        let acc = val_acc.clone();
                        move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, acc.clone())
                    });
                    prow.record_response(
                        &val_resp,
                        crate::egui_shell::FrameInspectEntryInput::new(&format!("edit.transform.mv_filter.row.{idx}.value"), "textbox", &val_acc)
                            .value(Some(serde_json::json!(pred.right_value_or_col))),
                    );
                    let build_wid = format!("edit.transform.mv_filter.row.{idx}.build");
                    let build_acc = format!("Apply rule {} to filter formula", idx + 1);
                    if ghost_button(
                        prow.ui,
                        tokens,
                        Some(prow.meta),
                        ButtonSpec {
                            widget_id: &build_wid,
                            a11y_label_override: Some(&build_acc),
                            height: min_h,
                            z_layer: crate::inspect::ZLayer::ModalDialog,
                            ..ButtonSpec::new("Apply Rule")
                        },
                    )
                    .1
                    {
                        rebuild_synth = true;
                    }
                    let remove_wid = format!("edit.transform.mv_filter.row.{idx}.remove");
                    let remove_tip = format!("Remove filter rule {}", idx + 1);
                    let remove_spec = crate::egui_shell::ui_kit::ButtonSpec {
                        widget_id: &remove_wid,
                        tooltip: Some(&remove_tip),
                        z_layer: crate::inspect::ZLayer::ModalDialog,
                        ..crate::egui_shell::ui_kit::ButtonSpec::new("Remove")
                    };
                    if crate::egui_shell::ui_kit::secondary_button(prow.ui, tokens, Some(prow.meta), remove_spec).1 {
                        remove_idx = Some(idx);
                    }
                });
            }
            if let Some(rm) = remove_idx
                && rm < state.mv_filter.filter_rows.len()
            {
                // The formula is what filters the rows. Keep it in step unless the user has edited it.
                rebuild_synth |= filter_formula.trim() == formula_from_rules(&state.mv_filter.filter_rows, ds).trim();
                state.mv_filter.filter_rows.remove(rm);
            }
            if rebuild_synth {
                let synth = formula_from_rules(&state.mv_filter.filter_rows, ds);
                state.mv_filter.filter_formula_draft = synth.clone();
                filter_formula = synth.clone();
                if from_edit {
                    push_select_transform_draft(&mut draft_spec, &synth, target_arch, derived.clone(), intents);
                }
            }
            if (!state.mv_filter.filter_rows.is_empty() || !filter_formula.trim().is_empty())
                && filter_formula.trim() != formula_from_rules(&state.mv_filter.filter_rows, ds).trim()
            {
                let note = tr(tokens.locale, "transform.filter.formula_differs");
                let resp = form.ui.add(egui::Label::new(RichText::new(note).small().color(tokens.text_muted)).wrap());
                form.record_visible(
                    &resp,
                    crate::egui_shell::FrameInspectEntryInput::new("edit.transform.mv_filter.formula_differs", "status", note),
                );
            }
        }
        2 => {
            form.section_title("Selected Data Columns");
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
                let col_items: Vec<CheckItem<'_, usize>> = (0..s.archetype.column_count())
                    .map(|c| CheckItem::new(format!("edit.transform.col.{c}"), s.title_at(c), selected.contains(&c), c))
                    .collect();
                let mut toggled = None;
                form.check_list(col_items, |c| toggled = Some(c));
                if let Some(c) = toggled {
                    toggle_col_nonempty(&mut selected, c);
                    state.standalone_selected_cols = selected.clone();
                    if from_edit && let Some(spec) = draft_spec.as_mut() {
                        spec.selected_data_sets = selected.clone();
                        intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
                    }
                }
            }
        }
        _ => {
            render_target_archetype_selector(form, TargetArchetypePickerCtx { state, from_edit, draft_spec: &mut draft_spec, intents }, target_arch);
        }
    }
    state.validation_error = match state.mv_filter.validation_cache.as_ref() {
        Some((cached_derived, cached_filter, cached_err)) if cached_derived == &state.mv_filter.formula_draft && cached_filter == &filter_formula => {
            cached_err.clone()
        }
        _ => {
            let err = validate_mv_formulas(&state.mv_filter.formula_draft, &filter_formula);
            state.mv_filter.validation_cache = Some((state.mv_filter.formula_draft.clone(), filter_formula, err.clone()));
            err
        }
    };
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
