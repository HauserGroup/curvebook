//! Live editable figure caption inspector section (`R38.9`, spec `03a` §5).
//!
//! Displays each caption span's ownership (`Linked`, `Author prose`, `Overridden`,
//! `Removed placeholder`) and review status (`Needs review`, `Dismissed`, `Source missing`) with
//! explicit AccessKit labels so screen readers announce provenance on focus.

use curvebook_chart::{CaptionClause, FigureCaptionFacts, compile_graph, render_clause_english};
use curvebook_doc::{CaptionBindingTarget, CaptionSpan, CaptionSpanKind, CaptionSpanReviewState, GraphSheet, ProjectDocument};
use serde_json::json;
use std::collections::BTreeMap;

use crate::egui_shell::trailing_studio::TrailingStudioContext;
use crate::egui_shell::trailing_studio::helpers::{StudioButtonSpec, studio_full_button, studio_subheader_with_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, ui_kit, widgets};
use crate::i18n::{tr, tr_template};
use crate::inspect::ZLayer;

/// Convert internal caption clause keys (`group_count:0`, `unit_unknown:Y`, etc.) to plain English
/// so raw identifiers never appear in the Graph Inspector.
fn humanize_clause_key(clause_key: &str, binding: Option<&CaptionBindingTarget>) -> String {
    if clause_key == "figure_title" {
        return String::from("Figure title");
    }
    if let Some(axis) = clause_key.strip_prefix("axis_scale:") {
        return format!("{axis}-axis scale");
    }
    if let Some(axis) = clause_key.strip_prefix("unit_unknown:") {
        return format!("{axis}-axis units");
    }
    if let Some(rest) = clause_key.strip_prefix("group_count:") {
        if let Some(CaptionBindingTarget::Group { expected_label: Some(label), .. }) = binding
            && !label.trim().is_empty()
        {
            return format!("Sample count for {label}");
        }
        if let Ok(idx) = rest.parse::<usize>() {
            return format!("Sample count for group {}", idx.saturating_add(1));
        }
        return String::from("Group sample count");
    }
    if clause_key.starts_with("selection_rule:") {
        return String::from("Data selection rule");
    }
    if clause_key.starts_with("adjustment:") {
        return String::from("Multiple-comparison adjustment");
    }
    if clause_key.starts_with("normalization:") {
        return String::from("Data normalization");
    }
    if clause_key.starts_with("fit_membership:") {
        return String::from("Analyzed observation count");
    }
    if clause_key.starts_with("stale_notice:") {
        return String::from("Linked result status");
    }
    if let Some(rest) = clause_key.strip_prefix("display_accounting:") {
        if let Some(label) = rest.strip_suffix(":active") {
            return format!("Visible points for {label}");
        }
        if let Some(label) = rest.strip_suffix(":excluded") {
            return format!("Excluded marks for {label}");
        }
        return format!("Visible points for {rest}");
    }
    if clause_key.starts_with("reconciliation:") {
        return String::from("Observation count summary");
    }
    if let Some(CaptionBindingTarget::Group { expected_label: Some(label), .. }) = binding
        && !label.trim().is_empty()
    {
        return format!("Sample count for {label}");
    }
    String::from("Caption fact")
}

/// Build a live lookup map from caption clause key to current English rendered text for `gs`.
fn live_linked_clause_values(doc: &ProjectDocument, gs: &GraphSheet) -> Option<BTreeMap<String, String>> {
    let scene = compile_graph(gs, doc).ok()?;
    let facts = FigureCaptionFacts::resolve(gs, &scene, doc);
    let primary_id = gs.spec.primary_source_sheet_id.as_str();
    let mut map = BTreeMap::new();
    for clause in &facts.clauses {
        match clause {
            CaptionClause::FigureTitle { .. } => {
                map.insert(String::from("figure_title"), render_clause_english(clause));
            }
            CaptionClause::AxisScaleNotice { axis, .. } => {
                map.insert(format!("axis_scale:{axis}"), render_clause_english(clause));
            }
            CaptionClause::UnitUnknown { axis } => {
                map.insert(format!("unit_unknown:{axis}"), render_clause_english(clause));
            }
            CaptionClause::GroupCounts { groups, .. } => {
                for (idx, g) in groups.iter().enumerate() {
                    map.insert(format!("group_count:{idx}"), format!("{} (n = {})", g.label, g.count));
                }
            }
            CaptionClause::SelectionRule { .. } => {
                map.insert(format!("selection_rule:{primary_id}"), render_clause_english(clause));
            }
            CaptionClause::ExecutedAdjustment { .. } => {
                map.insert(format!("adjustment:{primary_id}"), render_clause_english(clause));
            }
            CaptionClause::Normalization(prov) => {
                if !matches!(prov, curvebook_chart::NormalizationProvenance::None) {
                    map.insert(format!("normalization:{primary_id}"), render_clause_english(clause));
                }
            }
            CaptionClause::FitMembership { result_sheet_id, .. } => {
                map.insert(format!("fit_membership:{result_sheet_id}"), render_clause_english(clause));
            }
            CaptionClause::StaleResultNotice { result_sheet_id, .. } => {
                map.insert(format!("stale_notice:{result_sheet_id}"), render_clause_english(clause));
            }
            CaptionClause::DisplayAccounting { series_label, layer, .. } => {
                let lk = match layer {
                    curvebook_chart::DisplayLayerKind::ActivePoints => "active",
                    curvebook_chart::DisplayLayerKind::ExcludedPoints => "excluded",
                };
                map.insert(format!("display_accounting:{series_label}:{lk}"), render_clause_english(clause));
            }
            CaptionClause::OmissionReconciliation { .. } => {
                map.insert(format!("reconciliation:{primary_id}"), render_clause_english(clause));
            }
            CaptionClause::DispersionRule { .. } => {
                map.insert(format!("dispersion_rule:{primary_id}"), render_clause_english(clause));
            }
            CaptionClause::NestedSummary { .. } => {
                map.insert(format!("nested_summary:{primary_id}"), render_clause_english(clause));
            }
        }
    }
    Some(map)
}

/// Localize a generated `LinkedClause` via the `caption.*` catalog templates without ever
/// translating `AuthorProse` or `OverriddenFact::literal_text`.
fn render_localized_linked_clause(locale: &str, clause_key: &str, fallback: Option<&str>) -> String {
    if let Some(axis) = clause_key.strip_prefix("unit_unknown:")
        && let Some(loc) = tr_template(locale, "caption.unit_unknown", &[("axis", axis)])
    {
        return loc;
    }
    if let Some(axis) = clause_key.strip_prefix("axis_scale:")
        && let Some(raw) = fallback
        && let Some(scale) = raw.split(" display scale").next().and_then(|s| s.split(" uses a ").nth(1))
    {
        let key = if raw.contains("not data normalisation") { "caption.axis_log_scale" } else { "caption.axis_scale" };
        if let Some(loc) = tr_template(locale, key, &[("axis", axis), ("scale", scale)]) {
            return loc;
        }
    }
    if clause_key == "figure_title"
        && let Some(raw) = fallback
        && let Some(title) = raw.strip_prefix("Figure: ").map(|s| s.trim_end_matches('.'))
        && let Some(loc) = tr_template(locale, "caption.figure_title", &[("title", title)])
    {
        return loc;
    }
    if clause_key.starts_with("selection_rule:")
        && let Some(raw) = fallback
        && let Some(label) = raw.strip_prefix("Selection rule: ").map(|s| s.trim_end_matches('.'))
        && let Some(loc) = tr_template(locale, "caption.selection_rule", &[("label", label)])
    {
        return loc;
    }
    fallback.map_or_else(|| humanize_clause_key(clause_key, None), str::to_owned)
}

fn ownership_badge(locale: &str, span: &CaptionSpan, linked_is_stale: bool) -> (&'static str, String) {
    match &span.kind {
        CaptionSpanKind::LinkedClause { binding, required_qualification, .. } => {
            if matches!(binding, CaptionBindingTarget::Broken { .. }) {
                ("source_missing", tr(locale, "caption_editor.badge.source_missing").to_owned())
            } else if linked_is_stale {
                ("needs_update", tr(locale, "caption_editor.badge.needs_update").to_owned())
            } else if *required_qualification {
                ("linked_required", tr(locale, "caption_editor.badge.linked_required").to_owned())
            } else {
                ("linked", tr(locale, "caption_editor.badge.linked").to_owned())
            }
        }
        CaptionSpanKind::AuthorProse { .. } => ("author_prose", tr(locale, "caption_editor.badge.author_prose").to_owned()),
        CaptionSpanKind::OverriddenFact { review_state, .. } => match review_state {
            CaptionSpanReviewState::Current => ("overridden", tr(locale, "caption_editor.badge.overridden").to_owned()),
            CaptionSpanReviewState::PendingReview { .. } => ("pending_review", tr(locale, "caption_editor.badge.needs_review").to_owned()),
            CaptionSpanReviewState::Dismissed { .. } => ("dismissed", tr(locale, "caption_editor.badge.dismissed").to_owned()),
            CaptionSpanReviewState::SourceMissing { .. } => ("source_missing", tr(locale, "caption_editor.badge.source_missing").to_owned()),
        },
        CaptionSpanKind::RemovedOptionalPlaceholder { .. } => ("removed_optional", tr(locale, "caption_editor.badge.removed_optional").to_owned()),
    }
}

/// Render the Live Caption section inside the Graph Inspector `Annotations` tab.
pub(super) fn render_live_caption_section(
    ui: &mut egui::Ui,
    doc: &ProjectDocument,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;

    ui.add_space(tokens.metrics.space_sm);
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "caption_editor.heading"), tr(locale, "caption_editor.tooltip"));

    let Some(caption) = &gs.spec.caption else {
        widgets::dim_name(ui, tr(locale, "caption_editor.automatic_hint"));
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.caption.init",
                tr(locale, "caption_editor.action.customize"),
                tr(locale, "caption_editor.tooltip.customize"),
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.editCaption")),
        ) {
            intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "init_auto" }));
        }
        return;
    };

    if caption.spans.is_empty() {
        widgets::dim_name(ui, tr(locale, "caption_editor.automatic_hint"));
    }

    let live_values = live_linked_clause_values(doc, gs);

    for (idx, span) in caption.spans.iter().enumerate() {
        let linked_is_stale = match &span.kind {
            CaptionSpanKind::LinkedClause { clause_key, last_value, binding, .. } => {
                if matches!(binding, CaptionBindingTarget::Broken { .. }) {
                    false
                } else if last_value.is_none() {
                    true
                } else if let Some(live_map) = &live_values {
                    match live_map.get(clause_key.as_str()) {
                        Some(live_text) => last_value.as_deref() != Some(live_text.as_str()),
                        None => true,
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        let (ownership_code, badge) = ownership_badge(locale, span, linked_is_stale);
        let summary = match &span.kind {
            CaptionSpanKind::LinkedClause { clause_key, last_value, binding, .. } => {
                let plain_name = humanize_clause_key(clause_key, Some(binding));
                if matches!(binding, CaptionBindingTarget::Broken { .. }) {
                    format!("[{badge}] {plain_name}: {}", tr(locale, "caption_editor.badge.source_missing"))
                } else if last_value.is_none() {
                    format!("[{badge}] {plain_name} ({})", tr(locale, "caption_editor.label.withheld"))
                } else if let Some(live_text) = live_values.as_ref().and_then(|m| m.get(clause_key.as_str()))
                    && linked_is_stale
                {
                    let localized = render_localized_linked_clause(locale, clause_key, Some(live_text.as_str()));
                    format!("[{badge}] {localized}")
                } else {
                    let localized = render_localized_linked_clause(locale, clause_key, last_value.as_deref());
                    format!("[{badge}] {localized}")
                }
            }
            CaptionSpanKind::AuthorProse { text } => format!("[{badge}] {text}"),
            CaptionSpanKind::OverriddenFact { literal_text, review_state, last_reviewed_value, unit, .. } => {
                let prev = CaptionSpan::format_typed_value(last_reviewed_value, unit.as_deref());
                match review_state {
                    CaptionSpanReviewState::PendingReview { previous_value, current_value, .. } => {
                        format!("[{badge}] {literal_text} ({previous_value} \u{2192} {current_value})")
                    }
                    CaptionSpanReviewState::Dismissed { at_value, .. } => {
                        format!("[{badge}] {literal_text} ({prev}; {at_value})")
                    }
                    CaptionSpanReviewState::SourceMissing { reason } => {
                        format!("[{badge}] {literal_text} ({reason})")
                    }
                    CaptionSpanReviewState::Current => format!("[{badge}] {literal_text} ({prev})"),
                }
            }
            CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, binding, last_known_value } => {
                let plain_name = humanize_clause_key(clause_key, Some(binding));
                format!("[{badge}] {plain_name} ({})", last_known_value.as_deref().unwrap_or("unknown"))
            }
        };

        let row_wid = format!("inspector.graph.caption.span.{idx}");
        let resp = ui.add(egui::Label::new(egui::RichText::new(&summary).small().color(tokens.text_muted)).wrap());
        ui_kit::show_tooltip(&resp, tokens, ui_kit::TooltipSpec::new(&badge));
        let a11y_label = summary.clone();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, ctx_in.enabled, a11y_label.clone()));
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &row_wid,
                role: "label",
                label: &summary,
                command_id: None,
                value: Some(json!({ "span_id": span.id, "ownership": ownership_code })),
                enabled: ctx_in.enabled,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );

        match &span.kind {
            CaptionSpanKind::AuthorProse { text } => {
                let draft_key = ui.scope_id().with(("caption_prose_draft", gs.id.as_str(), span.id.as_str()));
                let seen_key = ui.scope_id().with(("caption_prose_seen", gs.id.as_str(), span.id.as_str()));
                let last_seen: Option<String> = ui.data(|d| d.get_temp(seen_key));
                let mut draft: String = if last_seen.as_deref() == Some(text.as_str()) {
                    ui.data(|d| d.get_temp(draft_key)).unwrap_or_else(|| text.clone())
                } else {
                    text.clone()
                };
                let edit_wid = format!("inspector.graph.caption.edit_prose.{idx}");
                let edit_resp = ui_kit::input_border_scope(ui, tokens, |ui| {
                    ui.add_enabled(
                        ctx_in.enabled,
                        ui_kit::singleline_text_edit(&mut draft).desired_width(ui.available_width()).id(egui::Id::unique(&edit_wid)),
                    )
                });
                let a11y_edit = format!("{badge}: {text}");
                edit_resp.widget_info(move || egui::WidgetInfo::text_edit(ctx_in.enabled, &a11y_edit, &a11y_edit, ""));
                let edit_disabled_reason = (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active"));
                if let Some(reason) = edit_disabled_reason {
                    let _ = ui_kit::show_tooltip(&edit_resp, tokens, ui_kit::TooltipSpec::new(&badge).with_disabled_reason(reason));
                }
                meta.record_response(
                    ui,
                    &edit_resp,
                    FrameInspectEntryInput {
                        widget_id: &edit_wid,
                        role: "textbox",
                        label: &badge,
                        command_id: Some("graph.editCaption"),
                        value: Some(json!(draft)),
                        enabled: ctx_in.enabled,
                        disabled_reason: edit_disabled_reason,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                let enter = edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (enter || edit_resp.lost_focus()) && draft != *text && !draft.trim().is_empty() {
                    intents.push_engine(
                        "graph.editCaption",
                        json!({ "sheet_id": gs.id.as_str(), "action": "set_prose", "span_id": span.id, "text": draft }),
                    );
                }
                ui.data_mut(|d| {
                    d.insert_temp(draft_key, draft);
                    d.insert_temp(seen_key, text.clone());
                });
            }
            CaptionSpanKind::OverriddenFact {
                review_state: CaptionSpanReviewState::PendingReview { .. } | CaptionSpanReviewState::Dismissed { .. },
                ..
            } => {
                let rev_wid = format!("inspector.graph.caption.review.{idx}");
                if studio_full_button(
                    ui,
                    tokens,
                    meta,
                    &StudioButtonSpec::new(
                        &rev_wid,
                        tr(locale, "caption_editor.action.mark_reviewed"),
                        tr(locale, "caption_editor.tooltip.mark_reviewed"),
                        ctx_in.enabled,
                    )
                    .with_command_id(Some("graph.editCaption")),
                ) {
                    intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "mark_reviewed", "span_id": span.id }));
                }
                let dis_wid = format!("inspector.graph.caption.dismiss.{idx}");
                if studio_full_button(
                    ui,
                    tokens,
                    meta,
                    &StudioButtonSpec::new(
                        &dis_wid,
                        tr(locale, "caption_editor.action.dismiss"),
                        tr(locale, "caption_editor.tooltip.dismiss"),
                        ctx_in.enabled,
                    )
                    .with_command_id(Some("graph.editCaption")),
                ) {
                    intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "dismiss_review", "span_id": span.id }));
                }
            }
            CaptionSpanKind::RemovedOptionalPlaceholder { .. } => {
                let res_wid = format!("inspector.graph.caption.restore.{idx}");
                if studio_full_button(
                    ui,
                    tokens,
                    meta,
                    &StudioButtonSpec::new(
                        &res_wid,
                        tr(locale, "caption_editor.action.restore"),
                        tr(locale, "caption_editor.tooltip.restore"),
                        ctx_in.enabled,
                    )
                    .with_command_id(Some("graph.editCaption")),
                ) {
                    intents
                        .push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "restore_placeholder", "span_id": span.id }));
                }
            }
            _ => {}
        }
        ui.add_space(gap);
    }

    // Inline author-note composer for appending verbatim prose spans without editing code/JSON.
    let new_note_key = ui.scope_id().with(("caption_new_note_draft", gs.id.as_str()));
    let mut new_note: String = ui.data(|d| d.get_temp(new_note_key)).unwrap_or_default();
    let add_lbl = tr(locale, "caption_editor.label.add_note");
    let note_resp = ui_kit::input_border_scope(ui, tokens, |ui| {
        ui.add_enabled(
            ctx_in.enabled,
            ui_kit::singleline_text_edit(&mut new_note)
                .hint_text(add_lbl)
                .desired_width(ui.available_width())
                .id(egui::Id::unique("inspector.graph.caption.new_prose")),
        )
    });
    let note_resp_label = add_lbl.to_owned();
    note_resp.widget_info(move || egui::WidgetInfo::text_edit(ctx_in.enabled, &note_resp_label, &note_resp_label, ""));
    let note_disabled_reason = (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active"));
    if let Some(reason) = note_disabled_reason {
        let _ = ui_kit::show_tooltip(&note_resp, tokens, ui_kit::TooltipSpec::new(add_lbl).with_disabled_reason(reason));
    }
    meta.record_response(
        ui,
        &note_resp,
        FrameInspectEntryInput {
            widget_id: "inspector.graph.caption.new_prose",
            role: "textbox",
            label: add_lbl,
            command_id: Some("graph.editCaption"),
            value: Some(json!(new_note)),
            enabled: ctx_in.enabled,
            disabled_reason: note_disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    let note_ready = ctx_in.enabled && !new_note.trim().is_empty();
    let add_disabled_reason = (!note_ready && ctx_in.enabled).then_some(tr(locale, "caption_editor.disabled.blank_note"));
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.caption.add_prose",
            tr(locale, "caption_editor.action.add_note"),
            tr(locale, "caption_editor.tooltip.add_prose"),
            note_ready,
        )
        .with_command_id(Some("graph.editCaption"))
        .with_disabled_reason(add_disabled_reason),
    ) {
        intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "insert_prose", "text": new_note.trim() }));
        new_note.clear();
    }
    ui.data_mut(|d| d.insert_temp(new_note_key, new_note));
    ui.add_space(gap);

    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.caption.sync",
            tr(locale, "caption_editor.action.sync"),
            tr(locale, "caption_editor.tooltip.sync"),
            ctx_in.enabled,
        )
        .with_command_id(Some("graph.editCaption")),
    ) {
        intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "sync" }));
    }
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.caption.reset",
            tr(locale, "caption_editor.action.reset"),
            tr(locale, "caption_editor.tooltip.reset"),
            ctx_in.enabled,
        )
        .with_command_id(Some("graph.editCaption")),
    ) {
        intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "reset" }));
    }
}
