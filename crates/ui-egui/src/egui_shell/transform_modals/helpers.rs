//! Shared widget helpers, inspection wrappers, and column-title utilities for transform modals.

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ExtractRoleBindings, TableArchetype, TableKind, TransformAnalysisSpec};
use egui::{CornerRadius, FontId, Pos2, RichText, Sense, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::ui_kit::elided_galley;
use super::super::{FrameInspectEntryInput, PendingUiIntents, UiIntent, widgets};
use super::state::{GroupedSubcolRoleMode, TransformModalsEguiState};

pub(super) struct TransformModalCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) ds: Option<&'a DataSheet>,
    pub(super) state: &'a mut TransformModalsEguiState,
    pub(super) from_edit: bool,
    pub(super) intents: &'a mut PendingUiIntents,
}

/// Re-localize a single floating-point draft string in place when `decimal_separator` changes
/// mid-session, preserving unsaved valid edits and leaving blank or non-numeric drafts untouched.
pub(super) fn relocalize_numeric_draft(draft: &mut String, old_preset: &crate::i18n::LocalePreset, new_preset: &crate::i18n::LocalePreset) {
    let trimmed = draft.trim();
    if !trimmed.is_empty()
        && let Some(val) = crate::grid_view::parse_localized_number_input(trimmed, old_preset).filter(|v| v.is_finite())
    {
        *draft = crate::grid_view::format_localized_draft_f64(val, new_preset);
    }
}

/// Render a `24 pt`-minimum single-line text input with AccessKit labeling (`V4.6`, `I9.2`).
pub(super) fn modal_text_field(form: &mut FormCtx<'_>, wid: &str, lbl: &str, text: &mut String, hint: Option<&str>, width: f32) -> egui::Response {
    modal_text_field_with_enablement(form, wid, lbl, text, hint, width, &ControlEnablement::enabled())
}

/// Render a `24 pt`-minimum single-line text input honoring [`ControlEnablement`] with disabled tooltip
/// and `FrameInspectMeta` reason (`V4.6`, `I9.2`).
pub(super) fn modal_text_field_with_enablement(
    form: &mut FormCtx<'_>,
    wid: &str,
    lbl: &str,
    text: &mut String,
    hint: Option<&str>,
    width: f32,
    enablement: &ControlEnablement,
) -> egui::Response {
    let min_h = form.tokens.metrics.min_hit_target_pt;
    let mut te = crate::egui_shell::ui_kit::singleline_text_edit(text).desired_width(width).min_size(egui::Vec2::new(width, min_h));
    if let Some(h) = hint {
        te = te.hint_text(h);
    }
    let raw_resp = crate::egui_shell::ui_kit::input_border_scope(form.ui, form.tokens, |ui| {
        ui.add_enabled_ui(enablement.enabled, |ui| ui.add_sized(egui::Vec2::new(width, min_h), te)).inner
    });
    let r = if let Some(reason) = (!enablement.enabled).then_some(enablement.disabled_reason.as_deref()).flatten() {
        super::super::ui_kit::show_tooltip(&raw_resp, form.tokens, super::super::ui_kit::TooltipSpec::new(lbl).with_disabled_reason(reason))
    } else {
        raw_resp
    };
    let ak_lbl = lbl.trim().trim_end_matches([':', '：', ' ']);
    if !ak_lbl.is_empty() {
        let owned = ak_lbl.to_owned();
        form.ui.ctx().accesskit_node_builder(r.id, |node| node.set_label(owned));
    }
    form.record_response(
        &r,
        FrameInspectEntryInput::new(wid, "textbox", lbl)
            .value(Some(json!(text.clone())))
            .enabled(enablement.enabled)
            .disabled_reason(enablement.disabled_reason.as_deref()),
    );
    r
}

/// Render a self-recording modal combobox dropdown with AccessKit labels and `ModalDropdown` menu items.
pub(super) fn render_modal_dropdown<T: Copy + PartialEq>(
    form: &mut FormCtx<'_>,
    trigger_wid: &str,
    label: &str,
    display_text: &str,
    width: f32,
    options: &[(String, String, T)],
    current: Option<T>,
) -> Option<T> {
    let tokens = form.tokens;
    let min_h = tokens.metrics.min_hit_target_pt;
    let mut picked = None;
    let a11y = format!("{label}: {display_text}");
    let dd = widgets::dropdown(trigger_wid, RichText::new(display_text).size(tokens.metrics.font_ui_small_pt))
        .width(width)
        .height(min_h)
        .emphasized_border(true)
        .accessible_name(a11y)
        .show_ui(form.ui, |popup_ui| {
            let row_w = popup_ui.available_width().max(width - 8.0);
            let row_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
            for (opt_wid, title, value) in options {
                let is_selected = current == Some(*value);
                let (row_rect, row_resp) = popup_ui.allocate_exact_size(Vec2::new(row_w, min_h), Sense::click());
                widgets::paint_hover_row(popup_ui, row_rect, CornerRadius::same(tokens.metrics.radius_md), row_resp.hovered(), is_selected, tokens);
                let fg = if is_selected { tokens.selected_accent_text() } else { tokens.text_primary };
                let pad_x = tokens.metrics.space_md;
                let text_x = row_rect.left() + pad_x;
                let lbl_max_w = (row_rect.right() - pad_x - text_x).max(20.0);
                let (lbl_galley, elided) = elided_galley(popup_ui.painter(), title, row_font.clone(), fg, lbl_max_w, false);
                popup_ui.painter().with_clip_rect(row_rect.shrink(tokens.metrics.space_xxs)).galley(
                    Pos2::new(text_x, row_rect.center().y - lbl_galley.size().y * 0.5),
                    lbl_galley,
                    fg,
                );
                let a11y_item = title.clone();
                row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, true, is_selected, a11y_item.clone()));
                form.meta.record_response(
                    popup_ui,
                    &row_resp,
                    FrameInspectEntryInput {
                        widget_id: opt_wid,
                        role: "menuitem",
                        label: title,
                        command_id: None,
                        value: Some(json!(is_selected)),
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::ModalDropdown,
                        ellipsized: elided,
                        full_label: elided.then_some(title.as_str()),
                    },
                );
                if row_resp.clicked() {
                    picked = Some(*value);
                }
            }
        });
    form.record_modal(&dd.response, trigger_wid, "combobox", label, Some(display_text.to_owned()), true);
    picked
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CheckboxResponse(bool);

impl CheckboxResponse {
    pub(super) const fn changed(self) -> bool {
        self.0
    }
}

pub(super) fn modal_checkbox(
    form: &mut FormCtx<'_>,
    wid: &str,
    box_lbl: &str,
    checked: &mut bool,
    enablement: &ControlEnablement,
) -> CheckboxResponse {
    let changed = form.modal_checkbox(wid, box_lbl, *checked, enablement);
    if changed {
        *checked = !*checked;
    }
    CheckboxResponse(changed)
}

/// Render a non-footer modal body action button with `ButtonRole::Ghost` (zero resting fill, `V3.6`).
pub(super) fn modal_secondary_btn(form: &mut FormCtx<'_>, wid: &str, btn_lbl: &str, inspect_lbl: &str) -> bool {
    let min_h = form.tokens.metrics.min_hit_target_pt;
    let vis_clip = if form.meta.viewport_rect.is_positive() { form.ui.clip_rect().intersect(form.meta.viewport_rect) } else { form.ui.clip_rect() };
    let row_top = form.ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + min_h <= vis_clip.top() {
        let est_w = (btn_lbl.len() as f32 * 7.5 + 24.0).max(min_h);
        form.ui.allocate_space(egui::Vec2::new(est_w, min_h));
        return false;
    }
    let (resp, clicked) = super::super::ui_kit::ghost_button(
        form.ui,
        form.tokens,
        None,
        super::super::ui_kit::ButtonSpec {
            height: min_h,
            z_layer: form.z_layer,
            skip_offscreen: true,
            tooltip_mode: form.tooltip_mode(),
            ..super::super::ui_kit::ButtonSpec::new(btn_lbl)
        },
    );
    if let Some(r) = resp.as_ref() {
        form.record_modal(r, wid, "button", inspect_lbl, None, true);
    }
    clicked
}

pub(super) fn toggle_col_nonempty(cols: &mut Vec<usize>, col: usize) {
    if let Some(pos) = cols.iter().position(|&x| x == col) {
        if cols.len() > 1 {
            let _ = cols.try_remove(pos);
        }
    } else {
        cols.push(col);
        cols.sort_unstable();
    }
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

pub(super) fn render_target_archetype_selector(form: &mut FormCtx<'_>, pcx: TargetArchetypePickerCtx<'_>, target_kind: TableKind) {
    let TargetArchetypePickerCtx { state, from_edit, draft_spec, intents } = pcx;
    let apply_target =
        |tk: TableKind, state: &mut TransformModalsEguiState, draft_spec: &mut Option<AnalysisSpec>, intents: &mut PendingUiIntents| {
            if state.extract.target_kind != Some(tk) {
                prune_roles_for_target(&mut state.extract.roles, &mut state.extract.grouped_subcol_mode, tk);
            }
            state.extract.target_kind = Some(tk);
            if from_edit
                && let Some(spec) = draft_spec.as_mut()
                && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, roles, .. }) = &mut spec.kind
            {
                *target_archetype = tk;
                if state.extract.edit_sticky || roles.is_some() {
                    *roles = (!state.extract.roles.is_empty()).then(|| state.extract.roles.clone());
                }
                intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec.clone()) });
            }
        };
    form.section_title("Target Table Format");
    let items = [
        RadioItem::new("edit.transform.target_archetype.xy", "Coordinate (XY)", TableKind::Xy),
        RadioItem::new("edit.transform.target_archetype.column", "Column", TableKind::Column),
        RadioItem::new("edit.transform.target_archetype.grouped", "Grouped", TableKind::Grouped),
        RadioItem::new("edit.transform.target_archetype.contingency", "Contingency", TableKind::Contingency),
        RadioItem::new("edit.transform.target_archetype.survival", "Survival", TableKind::Survival),
        RadioItem::new("edit.transform.target_archetype.parts_of_whole", "Parts of Whole", TableKind::PartsOfWhole),
        RadioItem::new("edit.transform.target_archetype.multiple_variables", "Multiple Variables", TableKind::MultipleVariables),
        RadioItem::new("edit.transform.target_archetype.nested", "Nested", TableKind::Nested),
    ];
    if let Some(tk) = form.radio_grid(items, |&k| target_kind == k) {
        apply_target(tk, state, draft_spec, intents);
    }
}
