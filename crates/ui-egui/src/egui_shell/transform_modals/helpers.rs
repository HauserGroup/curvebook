//! Shared widget helpers, inspection wrappers, and column-title utilities for transform modals.

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ExtractRoleBindings, TableArchetype, TableKind, TransformAnalysisSpec};
use egui::{RichText, Ui};

use crate::UiApp;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::FormCtx;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::state::{GroupedSubcolRoleMode, TransformModalsEguiState};

pub(super) struct TransformModalCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) ds: Option<&'a DataSheet>,
    pub(super) state: &'a mut TransformModalsEguiState,
    pub(super) from_edit: bool,
    pub(super) tokens: &'a Tokens,
    pub(super) meta: &'a mut FrameInspectMeta,
    pub(super) intents: &'a mut PendingUiIntents,
}

pub(super) fn modal_pill_with_val(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    wid: &str,
    role: &str,
    lbl: &str,
    (active, record_val): (bool, bool),
) -> bool {
    let r = choice_pill(ui, tokens, lbl, active, true);
    let val = record_val.then(|| active.to_string());
    FormCtx::modal(ui, tokens, meta).record_modal(&r, wid, role, lbl, val, true);
    r.clicked()
}

pub(super) fn modal_radio_pill(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, wid: &str, lbl: &str, active: bool) -> bool {
    modal_pill_with_val(ui, tokens, meta, wid, "radio", lbl, (active, true))
}

pub(super) fn modal_text_field(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    wid: &str,
    lbl: &str,
    text: &mut String,
    hint: Option<&str>,
    width: f32,
) -> egui::Response {
    let tokens = Tokens::get(ui.ctx());
    let mut te = crate::egui_shell::ui_kit::singleline_text_edit(text).desired_width(width);
    if let Some(h) = hint {
        te = te.hint_text(h);
    }
    let r = crate::egui_shell::ui_kit::input_border_scope(ui, &tokens, |ui| ui.add(te));
    FormCtx::modal(ui, &tokens, meta).record_modal(&r, wid, "textbox", lbl, Some(text.clone()), true);
    r
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CheckboxResponse(bool);

impl CheckboxResponse {
    pub(super) const fn changed(self) -> bool {
        self.0
    }
}

pub(super) fn modal_checkbox(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    wid: &str,
    _inspect_lbl: &str,
    box_lbl: &str,
    checked: &mut bool,
    enabled: bool,
) -> CheckboxResponse {
    let tokens = Tokens::get(ui.ctx());
    let enablement = if enabled { ControlEnablement::enabled() } else { ControlEnablement::disabled("Unavailable for current selection.") };
    let changed = FormCtx::modal(ui, &tokens, meta).modal_checkbox(wid, box_lbl, *checked, &enablement);
    if changed {
        *checked = !*checked;
    }
    CheckboxResponse(changed)
}

pub(super) fn modal_secondary_btn(ui: &mut Ui, meta: &mut FrameInspectMeta, wid: &str, btn_lbl: &str, inspect_lbl: &str) -> bool {
    let tokens = Tokens::get(ui.ctx());
    let (resp, clicked) = super::super::ui_kit::secondary_button(ui, &tokens, None, super::super::ui_kit::ButtonSpec::new(btn_lbl));
    if let Some(r) = resp.as_ref() {
        FormCtx::modal(ui, &tokens, meta).record_modal(r, wid, "button", inspect_lbl, None, true);
    }
    clicked
}

pub(super) use super::super::ui_kit::choice_pill;

pub(super) fn toggle_col_nonempty(cols: &mut Vec<usize>, col: usize) {
    if let Some(pos) = cols.iter().position(|&x| x == col) {
        if cols.len() > 1 {
            cols.remove(pos);
        }
    } else {
        cols.push(col);
        cols.sort_unstable();
    }
}

pub(super) fn format_draft_f64(value: f64, preset: &crate::i18n::LocalePreset) -> String {
    let norm = if value == 0.0 { 0.0 } else { value };
    let text = format!("{norm}");
    if preset.decimal_separator != '.' { text.replace('.', &preset.decimal_separator.to_string()) } else { text }
}

pub(super) trait TitleAtExt {
    fn title_at(&self, col: usize) -> String;
}

impl TitleAtExt for DataSheet {
    fn title_at(&self, col: usize) -> String {
        match &self.archetype {
            TableArchetype::MultipleVariables(mv) => mv.variables.get(col).map_or_else(|| format!("Var {}", col + 1), |v| v.title.clone()),
            TableArchetype::Column(t) => t.data_sets.get(col).map_or_else(|| format!("Col {}", col + 1), |d| d.title.clone()),
            TableArchetype::Xy(t) => t.data_sets.get(col).map_or_else(|| format!("Y{}", col + 1), |d| d.title.clone()),
            TableArchetype::Grouped(t) => t.data_sets.get(col).map_or_else(|| format!("Grp {}", col + 1), |d| d.title.clone()),
            TableArchetype::Contingency(t) => t.data_sets.get(col).map_or_else(|| format!("Col {}", col + 1), |d| d.title.clone()),
            TableArchetype::Survival(t) => t.cohorts.get(col).map_or_else(|| format!("Cohort {}", col + 1), |d| d.title.clone()),
            TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).map_or_else(|| String::from("Values"), |d| d.title.clone()),
            TableArchetype::Nested(t) => t.groups.get(col).map_or_else(|| format!("Group {}", col + 1), |d| d.title.clone()),
        }
    }
}

pub(super) struct TargetArchetypePickerCtx<'a> {
    pub(super) tokens: &'a Tokens,
    pub(super) meta: &'a mut FrameInspectMeta,
    pub(super) state: &'a mut TransformModalsEguiState,
    pub(super) from_edit: bool,
    pub(super) draft_spec: &'a mut Option<AnalysisSpec>,
    pub(super) intents: &'a mut PendingUiIntents,
}

/// Preserve shared Extract & Rearrange roles (`response`, `subject`, `replicate`, plus
/// compatible factor/group roles) when switching target table format and clear inapplicable ones.
pub(super) fn prune_roles_for_target(roles: &mut ExtractRoleBindings, subcol_mode: &mut GroupedSubcolRoleMode, target: TableKind) {
    match target {
        TableKind::Xy => {
            roles.row_factor = None;
            roles.column_factor = None;
            roles.subject = None;
            *subcol_mode = GroupedSubcolRoleMode::None;
        }
        TableKind::Column => {
            roles.x = None;
            roles.row_factor = None;
            roles.column_factor = None;
            roles.replicate = None;
            *subcol_mode = GroupedSubcolRoleMode::None;
        }
        TableKind::Grouped => {
            roles.x = None;
            roles.group = None;
            if roles.subject.is_some() {
                roles.replicate = None;
                *subcol_mode = GroupedSubcolRoleMode::Subject;
            } else if roles.replicate.is_some() {
                *subcol_mode = GroupedSubcolRoleMode::Replicate;
            } else {
                *subcol_mode = GroupedSubcolRoleMode::None;
            }
        }
        TableKind::Contingency => {
            roles.x = None;
            roles.group = None;
            roles.replicate = None;
            roles.subject = None;
            *subcol_mode = GroupedSubcolRoleMode::None;
        }
        _ => {
            *roles = ExtractRoleBindings::default();
            *subcol_mode = GroupedSubcolRoleMode::None;
        }
    }
}

pub(super) fn render_target_archetype_selector(ui: &mut Ui, pcx: TargetArchetypePickerCtx<'_>, target_kind: TableKind) {
    let TargetArchetypePickerCtx { tokens, meta, state, from_edit, draft_spec, intents } = pcx;
    let apply_target =
        |tk: TableKind, state: &mut TransformModalsEguiState, draft_spec: &mut Option<AnalysisSpec>, intents: &mut PendingUiIntents| {
            if state.extract_target_kind != Some(tk) {
                prune_roles_for_target(&mut state.extract_roles, &mut state.extract_grouped_subcol_mode, tk);
            }
            state.extract_target_kind = Some(tk);
            if from_edit
                && let Some(spec) = draft_spec.as_mut()
                && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, roles, .. }) = &mut spec.kind
            {
                *target_archetype = tk;
                if state.edit_extract_sticky || roles.is_some() {
                    *roles = (!state.extract_roles.is_empty()).then(|| state.extract_roles.clone());
                }
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
            }
        };
    ui.label(RichText::new("Target Table Format:").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (tk, slug, lbl) in [
            (TableKind::Xy, "xy", "Coordinate (XY)"),
            (TableKind::Column, "column", "Column"),
            (TableKind::Grouped, "grouped", "Grouped"),
            (TableKind::Contingency, "contingency", "Contingency"),
            (TableKind::Survival, "survival", "Survival"),
            (TableKind::PartsOfWhole, "parts_of_whole", "Parts of Whole"),
            (TableKind::MultipleVariables, "multiple_variables", "Multiple Variables"),
            (TableKind::Nested, "nested", "Nested"),
        ] {
            if modal_radio_pill(row, tokens, meta, &format!("edit.transform.target_archetype.{slug}"), lbl, target_kind == tk) {
                apply_target(tk, state, draft_spec, intents);
            }
        }
    });
    if modal_secondary_btn(ui, meta, "edit.transform.target_archetype", "Cycle Target Format", "Target Table Format") {
        let next_tk = if target_kind == TableKind::Xy { TableKind::Column } else { TableKind::Xy };
        apply_target(next_tk, state, draft_spec, intents);
    }
}
