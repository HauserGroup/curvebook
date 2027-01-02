//! Optional, non-interrupting Study Design editor inside Trailing Studio (`R38.8`).
//!
//! Collapsed by default so ordinary graphing requires zero setup prompt or extra click.
//! Heading-based suggestions are shown as proposals requiring explicit acceptance and
//! never auto-persist independence or roles.

use curvebook_doc::{DataSheet, SheetId, StudyDeclaration, StudyRoleSlot, StudySourceRef};
use curvebook_ui_nav::study_suggestions::{diff_study_designs, format_study_column_option, format_study_source_label, suggest_study_roles};
use egui::{Stroke, Vec2};
use serde_json::json;

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, ui_kit, widgets};
use crate::i18n::{tr, tr_template};
use crate::inspect::ZLayer;

use super::TrailingStudioContext;
use super::helpers::{StudioButtonSpec, effective_disabled_reason, studio_disclosure_button_with_tooltip, studio_full_button, studio_two_col_row};

/// Persistent UI state for the optional Study Design section (transient draft only, never persisted).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StudyDesignStudioState {
    /// Collapsed by default so ordinary graphing stays unobstructed.
    pub expanded: bool,
    pub synced_sheet: Option<SheetId>,
    pub synced_mutation_seq: u64,
    /// Column titles the draft roles refer to, since roles are stored by column position.
    pub synced_columns: Vec<String>,
    pub draft: StudyDeclaration,
    pub quantity_draft: String,
    pub units_draft: String,
    pub dirty: bool,
}

impl StudyDesignStudioState {
    pub(super) fn sync_from_sheet(&mut self, ds: &DataSheet, mutation_seq: u64) {
        let other_sheet = self.synced_sheet.as_ref() != Some(&ds.id);
        if !other_sheet && self.synced_mutation_seq == mutation_seq {
            return;
        }
        let columns: Vec<String> = (0..ds.archetype.column_count()).map(|col| format_study_column_option(ds, col)).collect();
        let columns_moved = self.synced_columns != columns;
        if !other_sheet && self.dirty && !columns_moved {
            return;
        }
        // Roles picked before columns moved would land on other columns, so start again from the
        // table. Typed text does not depend on columns and stays.
        let typed = (!other_sheet && self.dirty).then(|| (self.quantity_draft.clone(), self.units_draft.clone()));
        self.synced_columns = columns;
        self.synced_sheet = Some(ds.id.clone());
        self.synced_mutation_seq = mutation_seq;
        self.draft = ds.study_design.clone().unwrap_or_default();
        self.quantity_draft = self.draft.quantity_label.clone().unwrap_or_default();
        self.units_draft = self.draft.units.clone().unwrap_or_default();
        self.dirty = false;
        if let Some((quantity, units)) = typed {
            self.dirty = quantity != self.quantity_draft || units != self.units_draft;
            (self.quantity_draft, self.units_draft) = (quantity, units);
        }
    }

    /// Forget pending edits so the next table shown starts from its saved design.
    pub(crate) fn discard_draft(&mut self) {
        *self = Self { expanded: self.expanded, ..Self::default() };
    }

    fn effective_draft(&self) -> StudyDeclaration {
        let mut out = self.draft.clone();
        let q = self.quantity_draft.trim();
        let u = self.units_draft.trim();
        out.quantity_label = (!q.is_empty()).then(|| q.to_owned());
        out.units = (!u.is_empty()).then(|| u.to_owned());
        out
    }
}

fn slot_slug(slot: StudyRoleSlot) -> &'static str {
    match slot {
        StudyRoleSlot::Allocation => "allocation",
        StudyRoleSlot::Block => "block",
        StudyRoleSlot::Parent => "parent",
        StudyRoleSlot::IndependentUnit => "independent_unit",
        StudyRoleSlot::ReferenceGroup => "reference_group",
        StudyRoleSlot::NormalizationBasis => "normalization_basis",
    }
}

fn slot_label(slot: StudyRoleSlot) -> &'static str {
    match slot {
        StudyRoleSlot::Allocation => "Allocation",
        StudyRoleSlot::Block => "Block",
        StudyRoleSlot::Parent => "Parent",
        StudyRoleSlot::IndependentUnit => "Independent unit",
        StudyRoleSlot::ReferenceGroup => "Reference group",
        StudyRoleSlot::NormalizationBasis => "Normalization",
    }
}

fn slot_row_label(slot: StudyRoleSlot) -> &'static str {
    match slot {
        StudyRoleSlot::Block => "Block (recorded only)",
        StudyRoleSlot::Parent => "Parent (recorded only)",
        StudyRoleSlot::IndependentUnit => "Independent unit (recorded only)",
        other => slot_label(other),
    }
}

struct RoleDropdownCtx<'a> {
    ds: &'a DataSheet,
    ctx_in: &'a TrailingStudioContext<'a>,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn render_role_dropdown(
    ui: &mut egui::Ui,
    rctx: &RoleDropdownCtx<'_>,
    meta: &mut FrameInspectMeta,
    slot: StudyRoleSlot,
    current: &mut Option<StudySourceRef>,
    dirty: &mut bool,
) {
    let ds = rctx.ds;
    let ctx_in = rctx.ctx_in;
    let enabled = rctx.enabled;
    let disabled_reason = rctx.disabled_reason;
    let tokens = ctx_in.tokens;
    let slug = slot_slug(slot);
    let label = slot_row_label(slot);
    let selected_lbl = format_study_source_label(ds, current.as_ref());
    let col_count = ds.archetype.column_count();
    let mut next_selection: Option<Option<StudySourceRef>> = None;

    studio_two_col_row(ui, tokens, label, enabled, |right_ui, right_w| {
        let wid = format!("inspector.study_design.{slug}");
        let dd = widgets::dropdown((wid.as_str(), ds.id.as_str()), &selected_lbl)
            .width(right_w)
            .enabled(enabled)
            .disabled_reason(disabled_reason.map(str::to_owned))
            .accessible_name(format!("{label}: {selected_lbl}"))
            .show_ui(right_ui, |popup_ui| {
                let is_none = current.is_none();
                let none_resp = popup_ui.add(ui_kit::egui_button(popup_ui, "Unspecified", ui_kit::ButtonRole::Toggle, is_none));
                FormCtx::new(popup_ui, tokens, meta, ZLayer::DropdownMenu).record_visible(
                    &none_resp,
                    FrameInspectEntryInput::new(&format!("{wid}.none"), "menuitemradio", "Unspecified")
                        .command_id(Some("table.setStudyDesign"))
                        .value(Some(json!({ "selected": is_none })))
                        .enabled(enabled),
                );
                if none_resp.clicked() {
                    next_selection = Some(None);
                    popup_ui.close();
                }
                for col in 0..col_count {
                    let opt_lbl = format_study_column_option(ds, col);
                    let is_sel = current.as_ref().and_then(StudySourceRef::local_column) == Some(col);
                    let item_resp = popup_ui.add(ui_kit::egui_button(popup_ui, &opt_lbl, ui_kit::ButtonRole::Toggle, is_sel));
                    FormCtx::new(popup_ui, tokens, meta, ZLayer::DropdownMenu).record_visible(
                        &item_resp,
                        FrameInspectEntryInput::new(&format!("{wid}.col.{col}"), "menuitemradio", &opt_lbl)
                            .command_id(Some("table.setStudyDesign"))
                            .value(Some(json!({ "selected": is_sel, "col": col })))
                            .enabled(enabled),
                    );
                    if item_resp.clicked() {
                        next_selection = Some(Some(StudySourceRef::Column { col }));
                        popup_ui.close();
                    }
                }
            });
        FormCtx::workspace(right_ui, tokens, meta).record_visible(
            &dd.response,
            FrameInspectEntryInput::new(&wid, "combobox", label)
                .command_id(Some("table.setStudyDesign"))
                .value(Some(json!(selected_lbl)))
                .enabled(enabled)
                .disabled_reason(disabled_reason),
        );
    });

    if let Some(updated) = next_selection
        && *current != updated
    {
        *current = updated;
        *dirty = true;
    }
}

/// Render the collapsible, optional `"Study Design (Optional)"` studio section (`R38.8`).
pub(super) fn render_study_design_section(
    ui: &mut egui::Ui,
    ds: &DataSheet,
    mutation_seq: u64,
    sd_state: &mut StudyDesignStudioState,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let editable = ctx_in.enabled && !ds.frozen;
    let frozen_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen"));
    let disabled_reason = effective_disabled_reason(ctx_in.enabled, frozen_reason, locale);
    sd_state.sync_from_sheet(ds, mutation_seq);

    let saved = ds.study_design.as_ref();
    let conflicts = saved.map_or_else(Vec::new, |s| s.conflicts(ds.archetype.column_count()));
    let toggle_label = if !conflicts.is_empty() {
        let count_str = conflicts.len().to_string();
        tr_template(locale, "inspector.study_design.toggle.conflicts", &[("count", count_str.as_str())])
            .unwrap_or_else(|| format!("Study Design ({count_str} conflict)"))
    } else if saved.is_some() {
        String::from(tr(locale, "inspector.study_design.toggle.declared"))
    } else {
        String::from(tr(locale, "inspector.study_design.toggle.optional"))
    };

    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(tokens.metrics.space_xxs);
    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        ("inspector.study_design.toggle", &toggle_label, Some(tr(locale, "inspector.study_design.toggle.tooltip"))),
        sd_state.expanded,
        ctx_in.enabled,
    ) {
        sd_state.expanded = !sd_state.expanded;
    }
    if !sd_state.expanded {
        return;
    }

    ui.add_space(tokens.metrics.space_xs);
    egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider))
        .corner_radius(tokens.metrics.radius_md)
        .inner_margin(egui::Margin::same(tokens.metrics.space_xs.round() as i8))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);

            if !conflicts.is_empty() {
                for conflict in &conflicts {
                    ui.colored_label(tokens.link_red, format!("{}: {}", slot_label(conflict.slot), conflict.message));
                }
            }

            let effective = sd_state.effective_draft();
            let suggestions = suggest_study_roles(ds, (!effective.is_empty()).then_some(&effective));
            if !suggestions.is_empty() {
                widgets::dim_name(ui, "Suggestions (not applied):");
                for s in &suggestions {
                    let slug = slot_slug(s.slot);
                    let lbl = format!("Accept {}: {}", slot_label(s.slot), s.heading);
                    if studio_full_button(
                        ui,
                        tokens,
                        meta,
                        &StudioButtonSpec::new(&format!("inspector.study_design.accept.{slug}"), &lbl, &s.reason, editable)
                            .with_disabled_reason(disabled_reason),
                    ) {
                        match s.slot {
                            StudyRoleSlot::Allocation => sd_state.draft.allocation = Some(s.source.clone()),
                            StudyRoleSlot::Block => sd_state.draft.block = Some(s.source.clone()),
                            StudyRoleSlot::Parent => sd_state.draft.parent = Some(s.source.clone()),
                            _ => {}
                        }
                        sd_state.dirty = true;
                    }
                }
            }

            let rctx = RoleDropdownCtx { ds, ctx_in, enabled: editable, disabled_reason };
            render_role_dropdown(ui, &rctx, meta, StudyRoleSlot::Allocation, &mut sd_state.draft.allocation, &mut sd_state.dirty);
            render_role_dropdown(ui, &rctx, meta, StudyRoleSlot::Block, &mut sd_state.draft.block, &mut sd_state.dirty);
            render_role_dropdown(ui, &rctx, meta, StudyRoleSlot::Parent, &mut sd_state.draft.parent, &mut sd_state.dirty);
            render_role_dropdown(ui, &rctx, meta, StudyRoleSlot::IndependentUnit, &mut sd_state.draft.independent_unit, &mut sd_state.dirty);
            render_role_dropdown(ui, &rctx, meta, StudyRoleSlot::ReferenceGroup, &mut sd_state.draft.reference_group, &mut sd_state.dirty);

            let q_resp = ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    ui_kit::singleline_text_edit(&mut sd_state.quantity_draft)
                        .id(ui.make_persistent_id("inspector.study_design.quantity_label"))
                        .desired_width(ui.available_width())
                        .hint_text("Quantity label (unspecified)")
                        .interactive(editable),
                )
            });
            if let Some(reason) = disabled_reason {
                let _ = ui_kit::show_tooltip(&q_resp, tokens, ui_kit::TooltipSpec::new("Quantity label").with_disabled_reason(reason));
            }
            FormCtx::workspace(ui, tokens, meta).record_visible(
                &q_resp,
                FrameInspectEntryInput::new("inspector.study_design.quantity_label", "textbox", "Quantity label")
                    .value(Some(json!(sd_state.quantity_draft)))
                    .enabled(editable)
                    .disabled_reason(disabled_reason),
            );
            if q_resp.changed() {
                sd_state.dirty = true;
            }

            let u_resp = ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    ui_kit::singleline_text_edit(&mut sd_state.units_draft)
                        .id(ui.make_persistent_id("inspector.study_design.units"))
                        .desired_width(ui.available_width())
                        .hint_text("Units (unspecified)")
                        .interactive(editable),
                )
            });
            if let Some(reason) = disabled_reason {
                let _ = ui_kit::show_tooltip(&u_resp, tokens, ui_kit::TooltipSpec::new("Units").with_disabled_reason(reason));
            }
            FormCtx::workspace(ui, tokens, meta).record_visible(
                &u_resp,
                FrameInspectEntryInput::new("inspector.study_design.units", "textbox", "Units")
                    .value(Some(json!(sd_state.units_draft)))
                    .enabled(editable)
                    .disabled_reason(disabled_reason),
            );
            if u_resp.changed() {
                sd_state.dirty = true;
            }

            let next_effective = sd_state.effective_draft();
            let draft_opt = (!next_effective.is_empty()).then_some(&next_effective);
            let diffs = diff_study_designs(ds, saved, draft_opt);
            if !diffs.is_empty() {
                widgets::dim_name(ui, "Pending changes (new analyses only):");
                for d in &diffs {
                    ui.label(egui::RichText::new(format!("{}: {} \u{2192} {}", d.field, d.before, d.after)).small().color(tokens.text_muted));
                }
            }

            let can_apply = editable && !diffs.is_empty();
            let apply_disabled_reason = if !editable {
                disabled_reason
            } else if diffs.is_empty() {
                Some("No changes to apply.")
            } else {
                None
            };
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(
                    "inspector.study_design.apply",
                    "Apply Study Design",
                    "Saves study facts for new analyses only without rewriting existing analyses.",
                    can_apply,
                )
                .with_command_id(Some("table.setStudyDesign"))
                .with_disabled_reason(apply_disabled_reason),
            ) {
                sd_state.dirty = false;
                intents.push_engine(
                    "table.setStudyDesign",
                    json!({
                        "sheet_id": ds.id.as_str(),
                        "study_design": draft_opt,
                    }),
                );
            }
            if !diffs.is_empty()
                && studio_full_button(
                    ui,
                    tokens,
                    meta,
                    &StudioButtonSpec::new(
                        "inspector.study_design.reset",
                        "Reset Draft",
                        "Discard pending study design edits without modifying the table.",
                        ctx_in.enabled,
                    ),
                )
            {
                sd_state.draft = saved.cloned().unwrap_or_default();
                sd_state.quantity_draft = sd_state.draft.quantity_label.clone().unwrap_or_default();
                sd_state.units_draft = sd_state.draft.units.clone().unwrap_or_default();
                sd_state.dirty = false;
            }
            if saved.is_some()
                && studio_full_button(
                    ui,
                    tokens,
                    meta,
                    &StudioButtonSpec::new(
                        "inspector.study_design.clear",
                        "Clear Declaration",
                        "Remove the saved study design declaration from this table (undoable).",
                        editable,
                    )
                    .with_command_id(Some("table.setStudyDesign"))
                    .with_disabled_reason(disabled_reason),
                )
            {
                sd_state.dirty = false;
                sd_state.draft = StudyDeclaration::default();
                sd_state.quantity_draft.clear();
                sd_state.units_draft.clear();
                intents.push_engine("table.setStudyDesign", json!({ "sheet_id": ds.id.as_str(), "study_design": null }));
            }
        });
}
