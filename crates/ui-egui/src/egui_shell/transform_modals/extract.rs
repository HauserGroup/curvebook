//! Extract & Rearrange modal body, dynamic MV role pickers, live preview, and validation.

use crate::modal_predicates::ControlEnablement;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, DataSheet, DerivedColumnFormula, ExtractColumnRef, MultipleVariablesTable, ProjectDocument, TableArchetype,
    TableKind, TransformAnalysisSpec, VariableRole, VariableSource,
};
use curvebook_math::SafeClamp;
use curvebook_transform::{
    MvPivotShapePreview, SelectRearrangeOptions, SelectRule, TransformContext, mv_pivot_plan_bound_cols, preview_select_and_rearrange,
    resolve_mv_pivot_plan,
};
use egui::{CornerRadius, FontId, Pos2, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::elided_galley;
use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};
use super::helpers::{
    TargetArchetypePickerCtx, TitleAtExt, TransformModalCtx, modal_checkbox, modal_pill_with_val, modal_radio_pill, render_target_archetype_selector,
    toggle_col_nonempty,
};
use super::state::{GroupedSubcolRoleMode, TransformModalsEguiState};

#[derive(Debug, Clone)]
struct MvVarOption {
    index: usize,
    title: String,
    badge: Option<&'static str>,
    col_ref: ExtractColumnRef,
}

pub(super) fn supports_mv_role_pivot(ds: Option<&DataSheet>, target_kind: TableKind) -> bool {
    ds.is_some_and(|s| matches!(s.archetype, TableArchetype::MultipleVariables(_)))
        && matches!(target_kind, TableKind::Xy | TableKind::Column | TableKind::Grouped | TableKind::Contingency)
}

pub(super) fn render_extract_and_rearrange_body(form: &mut FormCtx<'_>, cx: &mut TransformModalCtx<'_>) {
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let locale = tokens.locale;
    let mut draft_spec = cx.app.canvas_dialogs.edit_params.draft.clone();
    let target_kind = cx.state.extract.target_kind.unwrap_or_else(|| match draft_spec.as_ref().map(|d| &d.kind) {
        Some(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, .. })) => *target_archetype,
        _ => TableKind::Xy,
    });

    form.horizontal(|tabs| {
        for (idx, wid, lbl) in [
            (0usize, "edit.tab.target_format", tr(locale, "transform.extract.tab.target_format")),
            (1, "edit.tab.data_arrangement", tr(locale, "transform.extract.tab.data_arrangement")),
        ] {
            if modal_pill_with_val(tabs, wid, "tab", lbl, (cx.state.active_tab == idx, true)) {
                cx.state.active_tab = idx;
            }
        }
    });
    widgets::divider(form.ui);

    if cx.state.active_tab == 0 {
        render_target_archetype_selector(
            form,
            TargetArchetypePickerCtx { state: cx.state, from_edit, draft_spec: &mut draft_spec, intents: cx.intents },
            target_kind,
        );
        form.ui.add_space(6.0);
        let prefix_lbl = tr(locale, "transform.extract.include_prefixes");
        let prefix_changed = modal_checkbox(
            form,
            "edit.transform.extract.include_prefixes",
            prefix_lbl,
            &mut cx.state.extract.include_prefixes,
            &ControlEnablement::enabled(),
        )
        .changed();
        let complete_lbl = tr(locale, "transform.extract.complete_rows_only");
        let complete_changed = modal_checkbox(
            form,
            "edit.transform.extract.complete_rows_only",
            complete_lbl,
            &mut cx.state.extract.complete_rows_only,
            &ControlEnablement::enabled(),
        )
        .changed();
        if (prefix_changed || complete_changed) && from_edit {
            push_extract_edit_draft(ds, cx.state, target_kind, &mut draft_spec, cx.intents);
        }
    } else if let Some(sheet) = ds
        && let TableArchetype::MultipleVariables(mv) = &sheet.archetype
        && supports_mv_role_pivot(Some(sheet), target_kind)
    {
        render_mv_role_arrangement(form, cx, mv, target_kind, &mut draft_spec);
    } else {
        render_fallback_column_checklist(form, cx, target_kind, &mut draft_spec);
    }

    form.ui.add_space(6.0);
    let preview_res =
        evaluate_extract_preview_and_validation_cached(ds, cx.app.document(), cx.app.mutation_seq(), draft_spec.as_ref(), cx.state, target_kind);
    match &preview_res {
        Ok(Some(preview)) => {
            cx.state.validation_error = None;
            render_mv_shape_preview_card(form.ui, tokens, form.meta, preview);
        }
        Ok(None) => {
            cx.state.validation_error = None;
            render_fallback_preview_card(form.ui, ds, cx.state, tokens, form.meta, target_kind);
        }
        Err(err) => {
            cx.state.validation_error = Some(err.clone());
            render_unavailable_preview_card(form.ui, tokens, form.meta);
        }
    }
}

struct RoleDropdownSpec<'a> {
    slot: &'a str,
    label: &'a str,
    required: bool,
    note: Option<&'a str>,
}

struct DropdownOptionRowSpec<'a> {
    row_w: f32,
    row_h: f32,
    row_font: &'a FontId,
    badge: Option<&'a str>,
    title: &'a str,
    opt_wid: &'a str,
    is_selected: bool,
}

fn render_mv_role_arrangement(
    form: &mut FormCtx<'_>,
    cx: &mut TransformModalCtx<'_>,
    mv: &MultipleVariablesTable,
    target_kind: TableKind,
    draft_spec: &mut Option<AnalysisSpec>,
) {
    let ui = &mut *form.ui;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let meta = &mut *form.meta;
    let intents = &mut *cx.intents;
    let locale = tokens.locale;
    ui.label(RichText::new(tr(locale, "transform.extract.arrangement_hint")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
    ui.add_space(4.0);

    let vars = build_mv_var_options(mv, &state.mv_filter.derived_cols);
    let mut changed = false;

    match target_kind {
        TableKind::Xy => {
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "x", label: tr(locale, "transform.extract.role.x"), required: true, note: None },
                &mut state.extract.roles.x,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "response", label: tr(locale, "transform.extract.role.response"), required: true, note: None },
                &mut state.extract.roles.response,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "group", label: tr(locale, "transform.extract.role.group"), required: false, note: None },
                &mut state.extract.roles.group,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "replicate", label: tr(locale, "transform.extract.role.replicate"), required: false, note: None },
                &mut state.extract.roles.replicate,
            );
        }
        TableKind::Column => {
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "group", label: tr(locale, "transform.extract.role.group_factor"), required: true, note: None },
                &mut state.extract.roles.group,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "response", label: tr(locale, "transform.extract.role.response"), required: true, note: None },
                &mut state.extract.roles.response,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "subject", label: tr(locale, "transform.extract.role.subject"), required: false, note: None },
                &mut state.extract.roles.subject,
            );
        }
        TableKind::Grouped => {
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "row_factor", label: tr(locale, "transform.extract.role.row_factor"), required: true, note: None },
                &mut state.extract.roles.row_factor,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "column_factor", label: tr(locale, "transform.extract.role.column_factor"), required: true, note: None },
                &mut state.extract.roles.column_factor,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "response", label: tr(locale, "transform.extract.role.response"), required: true, note: None },
                &mut state.extract.roles.response,
            );
            ui.add_space(2.0);
            ui.horizontal_wrapped(|row| {
                row.allocate_ui(Vec2::new(155.0, tokens.metrics.min_hit_target_pt), |lbl_ui| {
                    lbl_ui.label(RichText::new(tr(locale, "transform.extract.role.subcol_mode")).color(tokens.text_primary));
                });
                for (mode, slug, key) in [
                    (GroupedSubcolRoleMode::None, "none", "transform.extract.subcol.none"),
                    (GroupedSubcolRoleMode::Replicate, "replicate", "transform.extract.subcol.replicate"),
                    (GroupedSubcolRoleMode::Subject, "subject", "transform.extract.subcol.subject"),
                ] {
                    let wid = format!("edit.transform.extract.grouped_subcol.{slug}");
                    let mut row_form = FormCtx::modal(row, tokens, meta);
                    if modal_radio_pill(&mut row_form, &wid, tr(locale, key), state.extract.grouped_subcol_mode == mode) {
                        state.extract.grouped_subcol_mode = mode;
                        match mode {
                            GroupedSubcolRoleMode::None => {
                                state.extract.roles.replicate = None;
                                state.extract.roles.subject = None;
                            }
                            GroupedSubcolRoleMode::Replicate => {
                                if state.extract.roles.replicate.is_none() {
                                    state.extract.roles.replicate = state.extract.roles.subject.take();
                                } else {
                                    state.extract.roles.subject = None;
                                }
                            }
                            GroupedSubcolRoleMode::Subject => {
                                if state.extract.roles.subject.is_none() {
                                    state.extract.roles.subject = state.extract.roles.replicate.take();
                                } else {
                                    state.extract.roles.replicate = None;
                                }
                            }
                        }
                        changed = true;
                    }
                }
            });
            match state.extract.grouped_subcol_mode {
                GroupedSubcolRoleMode::None => {}
                GroupedSubcolRoleMode::Replicate => {
                    changed |= render_role_dropdown(
                        ui,
                        tokens,
                        meta,
                        &vars,
                        RoleDropdownSpec { slot: "subcol", label: tr(locale, "transform.extract.role.subcol"), required: false, note: None },
                        &mut state.extract.roles.replicate,
                    );
                }
                GroupedSubcolRoleMode::Subject => {
                    changed |= render_role_dropdown(
                        ui,
                        tokens,
                        meta,
                        &vars,
                        RoleDropdownSpec { slot: "subcol", label: tr(locale, "transform.extract.role.subcol"), required: false, note: None },
                        &mut state.extract.roles.subject,
                    );
                }
            }
        }
        TableKind::Contingency => {
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "row_factor", label: tr(locale, "transform.extract.role.row_factor"), required: true, note: None },
                &mut state.extract.roles.row_factor,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "column_factor", label: tr(locale, "transform.extract.role.column_factor"), required: true, note: None },
                &mut state.extract.roles.column_factor,
            );
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec {
                    slot: "response",
                    label: tr(locale, "transform.extract.role.count"),
                    required: false,
                    note: Some(tr(locale, "transform.extract.role.count_note")),
                },
                &mut state.extract.roles.response,
            );
        }
        _ => {}
    }

    if changed && from_edit {
        push_extract_edit_draft(ds, state, target_kind, draft_spec, intents);
    }
}

fn render_role_dropdown(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    vars: &[MvVarOption],
    spec: RoleDropdownSpec<'_>,
    current: &mut Option<ExtractColumnRef>,
) -> bool {
    let RoleDropdownSpec { slot, label, required, note } = spec;
    let locale = tokens.locale;
    let cur_idx = resolve_ref_to_idx(vars, current.as_ref());
    let display_text = if let Some(v) = cur_idx.and_then(|idx| vars.iter().find(|var| var.index == idx)) {
        v.badge.map_or_else(|| v.title.clone(), |badge| format!("[{badge}] {}", v.title))
    } else {
        match current.as_ref() {
            Some(ExtractColumnRef::Name(name)) => format!("{name} (?)"),
            Some(ExtractColumnRef::Index(idx)) => format!("Var {} (?)", idx + 1),
            None => {
                if required {
                    tr(locale, "transform.extract.option.select_required").to_owned()
                } else {
                    tr(locale, "transform.extract.option.none").to_owned()
                }
            }
        }
    };
    let label_text = if required { format!("{label} *") } else { label.to_owned() };
    let trigger_wid = format!("edit.transform.extract.role.{slot}");
    let mut changed = false;

    ui.horizontal(|row| {
        let label_w = 155.0_f32;
        row.allocate_ui(Vec2::new(label_w, tokens.metrics.min_hit_target_pt), |lbl_ui| {
            lbl_ui.label(RichText::new(&label_text).color(tokens.text_primary));
        });
        let dd_w = (row.available_width() - 8.0).clamp_or_lo(160.0, 280.0);
        let a11y = format!("{label}: {display_text}");
        let dd = widgets::dropdown(trigger_wid.as_str(), RichText::new(&display_text).size(tokens.metrics.font_ui_small_pt))
            .width(dd_w)
            .height(tokens.metrics.min_hit_target_pt)
            .emphasized_border(true)
            .accessible_name(a11y)
            .show_ui(row, |popup_ui| {
                let row_h = tokens.metrics.min_hit_target_pt;
                let row_w = popup_ui.available_width().max(dd_w - 8.0);
                let row_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
                if !required {
                    let none_lbl = tr(locale, "transform.extract.option.none");
                    let is_sel = current.is_none();
                    let opt_wid = format!("edit.transform.extract.role.{slot}.opt.none");
                    if render_dropdown_option_row(
                        popup_ui,
                        tokens,
                        meta,
                        DropdownOptionRowSpec {
                            row_w,
                            row_h,
                            row_font: &row_font,
                            badge: None,
                            title: none_lbl,
                            opt_wid: &opt_wid,
                            is_selected: is_sel,
                        },
                    ) {
                        *current = None;
                        changed = true;
                    }
                }
                for var in vars {
                    let is_sel = cur_idx == Some(var.index);
                    let opt_wid = format!("edit.transform.extract.role.{slot}.opt.{}", var.index);
                    if render_dropdown_option_row(
                        popup_ui,
                        tokens,
                        meta,
                        DropdownOptionRowSpec {
                            row_w,
                            row_h,
                            row_font: &row_font,
                            badge: var.badge,
                            title: &var.title,
                            opt_wid: &opt_wid,
                            is_selected: is_sel,
                        },
                    ) {
                        *current = Some(var.col_ref.clone());
                        changed = true;
                    }
                }
            });
        FormCtx::modal(row, tokens, meta).record_modal(&dd.response, &trigger_wid, "combobox", label, Some(display_text), true);
    });
    if let Some(hint) = note {
        ui.horizontal(|sub| {
            sub.add_space(160.0);
            sub.label(RichText::new(hint).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        });
    }
    changed
}

fn render_dropdown_option_row(popup_ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: DropdownOptionRowSpec<'_>) -> bool {
    let DropdownOptionRowSpec { row_w, row_h, row_font, badge, title, opt_wid, is_selected } = spec;
    let (row_rect, row_resp) = popup_ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
    widgets::paint_hover_row(popup_ui, row_rect, CornerRadius::same(tokens.metrics.radius_md), row_resp.hovered(), is_selected, tokens);

    let fg = if is_selected { tokens.selected_accent_text() } else { tokens.text_primary };
    let pad_x = tokens.metrics.space_md;
    let mut text_x = row_rect.left() + pad_x;

    if let Some(b) = badge {
        let badge_w = 34.0_f32;
        let badge_h = 16.0_f32;
        let badge_rect = rect_center_y_min_x(text_x, row_rect.center().y, badge_w, badge_h);
        popup_ui.painter().rect_filled(badge_rect, CornerRadius::same(tokens.metrics.radius_sm), tokens.surface_recessed);
        popup_ui.painter().rect_stroke(
            badge_rect,
            CornerRadius::same(tokens.metrics.radius_sm),
            Stroke::new(1.0, tokens.divider),
            StrokeKind::Inside,
        );
        let badge_font = FontId::monospace((tokens.metrics.font_ui_small_pt - 1.5).max(9.0));
        let badge_color = match b {
            "CAT" => tokens.role_cat,
            "LBL" => tokens.role_lbl,
            "FX=" => tokens.role_fx,
            _ => tokens.role_num,
        };
        let b_galley = popup_ui.painter().layout_no_wrap(b.to_owned(), badge_font, badge_color);
        popup_ui.painter().galley(
            Pos2::new(badge_rect.center().x - b_galley.size().x * 0.5, badge_rect.center().y - b_galley.size().y * 0.5),
            b_galley,
            badge_color,
        );
        text_x += badge_w + tokens.metrics.space_sm;
    }

    let lbl_max_w = (row_rect.right() - pad_x - text_x).max(20.0);
    let (lbl_galley, elided) = elided_galley(popup_ui.painter(), title, row_font.clone(), fg, lbl_max_w, false);
    popup_ui.painter().with_clip_rect(row_rect.shrink(tokens.metrics.space_xxs)).galley(
        Pos2::new(text_x, row_rect.center().y - lbl_galley.size().y * 0.5),
        lbl_galley,
        fg,
    );

    let full_lbl = badge.map_or_else(|| title.to_owned(), |b| format!("[{b}] {title}"));
    let a11y = full_lbl.clone();
    row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, true, is_selected, a11y.clone()));
    meta.record_response(
        popup_ui,
        &row_resp,
        FrameInspectEntryInput {
            widget_id: opt_wid,
            role: "menuitem",
            label: &full_lbl,
            command_id: None,
            value: Some(json!(is_selected)),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDropdown,
            ellipsized: elided,
            full_label: elided.then_some(full_lbl.as_str()),
        },
    );
    row_resp.clicked()
}

fn rect_center_y_min_x(min_x: f32, center_y: f32, w: f32, h: f32) -> egui::Rect {
    egui::Rect::from_min_size(Pos2::new(min_x, center_y - h * 0.5), Vec2::new(w, h))
}

fn render_fallback_column_checklist(
    form: &mut FormCtx<'_>,
    cx: &mut TransformModalCtx<'_>,
    target_kind: TableKind,
    draft_spec: &mut Option<AnalysisSpec>,
) {
    let ui = &mut *form.ui;
    let ds = cx.ds;
    let from_edit = cx.from_edit;
    let tokens = form.tokens;
    let state = &mut *cx.state;
    let meta = &mut *form.meta;
    let intents = &mut *cx.intents;
    let locale = tokens.locale;
    ui.label(RichText::new(tr(locale, "transform.extract.checklist_hint")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
    ui.add_space(4.0);
    if let Some(sheet) = ds {
        let col_count = sheet.archetype.column_count();
        let all_cols: Vec<usize> = (0..col_count).collect();
        let mut selected = if from_edit {
            let raw = draft_spec.as_ref().map(|d| d.selected_data_sets.clone()).unwrap_or_default();
            if raw.is_empty() { all_cols } else { raw }
        } else if state.standalone_selected_cols.is_empty() {
            all_cols
        } else {
            state.standalone_selected_cols.clone()
        };
        let previous = selected.clone();
        let mut changed = false;
        ui.horizontal_wrapped(|row| {
            let mut row_form = FormCtx::modal(row, tokens, meta);
            for c in 0..col_count {
                let active = selected.contains(&c);
                let cname = sheet.title_at(c);
                if modal_pill_with_val(&mut row_form, &format!("edit.transform.extract.col.{c}"), "checkbox", &cname, (active, true)) {
                    toggle_col_nonempty(&mut selected, c);
                    changed |= selected != previous;
                }
            }
        });
        if fallback_uses_axis(sheet, target_kind) && selected.len() >= 2 {
            let vars: Vec<_> = selected
                .iter()
                .map(|&index| MvVarOption { index, title: sheet.title_at(index), badge: None, col_ref: ExtractColumnRef::Index(index) })
                .collect();
            let axis = state.extract.fallback_axis.get_or_insert_with(|| ExtractColumnRef::Index(selected[0]));
            if !vars.iter().any(|var| &var.col_ref == axis) {
                *axis = ExtractColumnRef::Index(selected[0]);
            }
            changed |= render_role_dropdown(
                ui,
                tokens,
                meta,
                &vars,
                RoleDropdownSpec { slot: "x", label: tr(locale, "transform.extract.role.x"), required: true, note: None },
                &mut state.extract.fallback_axis,
            );
        }
        if changed {
            state.standalone_selected_cols = selected;
            if from_edit
                && let Some(spec) = draft_spec.as_mut()
                && let Ok(Some(cols)) = resolve_extract_selected_cols(sheet, state, target_kind)
            {
                spec.selected_data_sets = cols;
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
            }
        }
    }
}

fn fallback_uses_axis(sheet: &DataSheet, target_kind: TableKind) -> bool {
    matches!(target_kind, TableKind::Xy | TableKind::Survival) && !matches!(sheet.kind(), TableKind::Xy | TableKind::Survival)
}

fn push_extract_edit_draft(
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
    target_kind: TableKind,
    draft_spec: &mut Option<AnalysisSpec>,
    intents: &mut PendingUiIntents,
) {
    let Some(spec) = draft_spec.as_mut() else {
        return;
    };
    if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
        target_archetype,
        complete_rows_only,
        include_variable_name_prefixes,
        roles,
        ..
    }) = &mut spec.kind
    {
        *target_archetype = target_kind;
        *complete_rows_only = state.extract.complete_rows_only;
        *include_variable_name_prefixes = state.extract.include_prefixes;
        if supports_mv_role_pivot(ds, target_kind) && (state.extract.edit_sticky || !state.extract.roles.is_empty()) {
            *roles = (!state.extract.roles.is_empty()).then(|| state.extract.roles.clone());
        } else if !supports_mv_role_pivot(ds, target_kind) {
            *roles = None;
        }
    }
    if let Some(sheet) = ds
        && let Ok(Some(cols)) = resolve_extract_selected_cols(sheet, state, target_kind)
    {
        spec.selected_data_sets = cols;
    }
    intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
}

fn build_mv_var_options(mv: &MultipleVariablesTable, derived_cols: &[(String, String)]) -> Vec<MvVarOption> {
    let mut vars: Vec<_> = mv
        .variables
        .iter()
        .enumerate()
        .map(|(idx, v)| {
            let trimmed = v.title.trim();
            let title = if trimmed.is_empty() { format!("Var {}", idx + 1) } else { trimmed.to_owned() };
            let badge = if matches!(v.source, VariableSource::Calculated { .. }) || v.role == VariableRole::Calculated {
                "FX="
            } else {
                match v.role {
                    VariableRole::Continuous => "NUM",
                    VariableRole::Categorical => "CAT",
                    VariableRole::Label => "LBL",
                    VariableRole::Calculated => "FX=",
                }
            };
            let is_unique = !trimmed.is_empty() && mv.variables.iter().filter(|other| other.title.trim().eq_ignore_ascii_case(trimmed)).count() == 1;
            let col_ref = if is_unique { ExtractColumnRef::Name(trimmed.to_owned()) } else { ExtractColumnRef::Index(idx) };
            MvVarOption { index: idx, title, badge: Some(badge), col_ref }
        })
        .collect();
    for (title, _) in derived_cols {
        let title = title.trim();
        if !title.is_empty() && !vars.iter().any(|var| var.title.eq_ignore_ascii_case(title)) {
            vars.push(MvVarOption {
                index: vars.len(),
                title: title.to_owned(),
                badge: Some("FX="),
                col_ref: ExtractColumnRef::Name(title.to_owned()),
            });
        }
    }
    vars
}

fn resolve_ref_to_idx(vars: &[MvVarOption], col_ref: Option<&ExtractColumnRef>) -> Option<usize> {
    match col_ref? {
        ExtractColumnRef::Index(idx) => vars.iter().any(|var| var.index == *idx).then_some(*idx),
        ExtractColumnRef::Name(name) => {
            let mut exact = vars.iter().filter(|var| var.title.trim() == name.trim());
            if let Some(var) = exact.next() {
                return exact.next().is_none().then_some(var.index);
            }
            let mut folded = vars.iter().filter(|var| var.title.trim().eq_ignore_ascii_case(name.trim()));
            let var = folded.next()?;
            folded.next().is_none().then_some(var.index)
        }
    }
}

fn extract_preview_cache_key(
    ds: Option<&DataSheet>,
    doc: &ProjectDocument,
    mutation_seq: u64,
    draft_spec: Option<&AnalysisSpec>,
    state: &TransformModalsEguiState,
    target_kind: TableKind,
) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut h = DefaultHasher::new();
    mutation_seq.hash(&mut h);
    ds.map(|s| s.id.as_str()).hash(&mut h);
    let info_id = ds.and_then(|sheet| {
        draft_spec.and_then(|spec| curvebook_engine::dag::resolve_origin_info_sheet_id(doc, sheet, spec)).or(sheet.info_sheet_id.as_ref())
    });
    info_id.map(curvebook_doc::SheetId::as_str).hash(&mut h);
    (target_kind as u8).hash(&mut h);
    state.mv_filter.filter_formula_draft.trim().hash(&mut h);
    state.mv_filter.derived_cols.hash(&mut h);
    state.extract.roles.hash(&mut h);
    state.extract.grouped_subcol_mode.hash(&mut h);
    state.extract.complete_rows_only.hash(&mut h);
    state.extract.row_title_column.hash(&mut h);
    state.extract.include_prefixes.hash(&mut h);
    h.finish()
}

fn evaluate_extract_preview_and_validation_cached(
    ds: Option<&DataSheet>,
    doc: &ProjectDocument,
    mutation_seq: u64,
    draft_spec: Option<&AnalysisSpec>,
    state: &mut TransformModalsEguiState,
    target_kind: TableKind,
) -> Result<Option<MvPivotShapePreview>, String> {
    let key = extract_preview_cache_key(ds, doc, mutation_seq, draft_spec, state, target_kind);
    if let Some((cached_key, cached_res)) = state.extract.preview_cache.as_ref()
        && *cached_key == key
    {
        return cached_res.clone();
    }
    let res = evaluate_extract_preview_and_validation(ds, doc, draft_spec, state, target_kind);
    state.extract.preview_cache = Some((key, res.clone()));
    res
}

pub(super) fn evaluate_extract_preview_and_validation(
    ds: Option<&DataSheet>,
    doc: &ProjectDocument,
    draft_spec: Option<&AnalysisSpec>,
    state: &TransformModalsEguiState,
    target_kind: TableKind,
) -> Result<Option<MvPivotShapePreview>, String> {
    let Some(sheet) = ds else {
        return Ok(None);
    };
    if supports_mv_role_pivot(Some(sheet), target_kind) {
        if target_kind == TableKind::Grouped
            && state.extract.grouped_subcol_mode != GroupedSubcolRoleMode::None
            && state.extract.roles.replicate.is_none()
            && state.extract.roles.subject.is_none()
        {
            return Err(String::from("Select a variable for the Subcolumn Role, or choose None."));
        }
        let filter = state.mv_filter.filter_formula_draft.trim();
        let rules: Vec<_> = (!filter.is_empty()).then(|| SelectRule::Predicate(filter.to_owned())).into_iter().collect();
        let derived = state.mv_filter.derived_cols.iter().map(|(title, formula)| DerivedColumnFormula::new(title, formula)).collect::<Vec<_>>();
        let options = SelectRearrangeOptions {
            roles: Some(state.extract.roles.clone()),
            complete_rows_only: state.extract.complete_rows_only,
            row_title_column: state.extract.row_title_column,
            include_variable_name_prefixes: state.extract.include_prefixes,
            ..Default::default()
        };
        let info_id =
            draft_spec.and_then(|spec| curvebook_engine::dag::resolve_origin_info_sheet_id(doc, sheet, spec)).or(sheet.info_sheet_id.as_ref());
        let ctx = TransformContext {
            info_sheet: info_id.and_then(|id| doc.info_sheet(id)),
            info_sheets: if info_id.is_some() { &doc.info_sheets } else { &[] },
            data_sheets: &doc.data_sheets,
            result_sheets: &doc.result_sheets,
            ..Default::default()
        };
        let preview = preview_select_and_rearrange(sheet, &rules, &derived, target_kind, &options, &ctx).map_err(|e| e.to_string())?;
        Ok(Some(preview))
    } else {
        if sheet.archetype.column_count() == 0 {
            return Err(format!("Source sheet `{}` has no data columns.", sheet.title));
        }
        Ok(None)
    }
}

fn render_mv_shape_preview_card(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, preview: &MvPivotShapePreview) {
    let locale = tokens.locale;
    let dims = if preview.subcolumn_count > 1 {
        format!(
            "{}: {} × {} ({} rows × {} datasets × {} subcolumns)",
            tr(locale, "transform.extract.preview.heading"),
            preview.target_kind.label(),
            preview.dataset_count,
            preview.row_count,
            preview.dataset_count,
            preview.subcolumn_count
        )
    } else {
        format!(
            "{}: {} ({} rows × {} datasets)",
            tr(locale, "transform.extract.preview.heading"),
            preview.target_kind.label(),
            preview.row_count,
            preview.dataset_count
        )
    };
    let mut full_summary = dims.clone();
    if !preview.dataset_names_sample.is_empty() {
        full_summary.push_str(" | ");
        full_summary.push_str(tr(locale, "transform.extract.preview.datasets"));
        full_summary.push(' ');
        full_summary.push_str(&preview.dataset_names_sample.join(", "));
    }
    render_preview_frame(ui, tokens, meta, &full_summary, |inner| {
        inner.label(RichText::new(&dims).strong().size(tokens.metrics.font_ui_small_pt).color(tokens.text_primary));
        if !preview.dataset_names_sample.is_empty() {
            let sample = format!("{} {}", tr(locale, "transform.extract.preview.datasets"), preview.dataset_names_sample.join(", "));
            inner.label(RichText::new(sample).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        }
        for warn in &preview.warnings {
            inner.label(RichText::new(format!("Warning: {warn}")).size(tokens.metrics.font_ui_small_pt).color(tokens.warning));
        }
    });
}

fn render_fallback_preview_card(
    ui: &mut Ui,
    ds: Option<&DataSheet>,
    state: &TransformModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    target_kind: TableKind,
) {
    let locale = tokens.locale;
    let rows = ds.map_or(0, |s| s.archetype.row_count());
    let total_cols = ds.map_or(0, |s| s.archetype.column_count());
    let cols = if state.standalone_selected_cols.is_empty() { total_cols } else { state.standalone_selected_cols.len() };
    let text = format!("{}: {} ({rows} rows × {cols} columns)", tr(locale, "transform.extract.preview.heading"), target_kind.label());
    render_preview_frame(ui, tokens, meta, &text, |inner| {
        inner.label(RichText::new(&text).size(tokens.metrics.font_ui_small_pt).color(tokens.text_primary));
    });
}

fn render_unavailable_preview_card(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta) {
    let text = tr(tokens.locale, "transform.extract.preview.unavailable");
    render_preview_frame(ui, tokens, meta, text, |inner| {
        inner.label(RichText::new(text).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
    });
}

fn render_preview_frame(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, inspect_text: &str, add_contents: impl FnOnce(&mut Ui)) {
    let frame_resp = egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, add_contents)
        .response;
    let a11y = inspect_text.to_owned();
    frame_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y.clone()));
    FormCtx::modal(ui, tokens, meta).record_modal(
        &frame_resp,
        "edit.transform.extract.preview",
        "label",
        inspect_text,
        Some(inspect_text.to_owned()),
        true,
    );
}

pub(super) fn resolve_extract_selected_cols(
    ds: &DataSheet,
    state: &TransformModalsEguiState,
    target_kind: TableKind,
) -> Result<Option<Vec<usize>>, String> {
    if let TableArchetype::MultipleVariables(mv) = &ds.archetype
        && supports_mv_role_pivot(Some(ds), target_kind)
    {
        if target_kind == TableKind::Grouped
            && state.extract.grouped_subcol_mode != GroupedSubcolRoleMode::None
            && state.extract.roles.replicate.is_none()
            && state.extract.roles.subject.is_none()
        {
            return Err(String::from("Select a variable for the Subcolumn Role, or choose None."));
        }
        if state.mv_filter.derived_cols.is_empty() {
            let plan = resolve_mv_pivot_plan(mv, target_kind, &state.extract.roles, state.extract.row_title_column).map_err(|e| e.to_string())?;
            return Ok(Some(mv_pivot_plan_bound_cols(&plan)));
        }
        // The preview has validated the roles against the computed columns. The legacy
        // dataset selection only accepts source indices, and explicit roles supersede it.
        return Ok(Some(Vec::new()));
    }
    let mut selected = state.standalone_selected_cols.clone();
    if fallback_uses_axis(ds, target_kind)
        && let Some(ExtractColumnRef::Index(axis)) = state.extract.fallback_axis
    {
        if selected.is_empty() {
            selected.extend(0..ds.archetype.column_count());
        }
        if let Some(pos) = selected.iter().position(|&col| col == axis) {
            selected[..=pos].rotate_right(1);
        }
    }
    Ok((!selected.is_empty()).then_some(selected))
}
