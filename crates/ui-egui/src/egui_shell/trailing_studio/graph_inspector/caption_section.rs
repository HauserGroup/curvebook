//! Live editable figure caption inspector section (`R38.9`, spec `03a` §5).
//!
//! Displays each caption span's ownership (`Linked`, `Author prose`, `Overridden`,
//! `Removed placeholder`) and review status (`Needs review`, `Dismissed`, `Source missing`) with
//! explicit AccessKit labels so screen readers announce provenance on focus.

use curvebook_doc::{CaptionBindingTarget, CaptionSpan, CaptionSpanKind, CaptionSpanReviewState, GraphSheet};
use serde_json::json;

use crate::egui_shell::trailing_studio::TrailingStudioContext;
use crate::egui_shell::trailing_studio::helpers::{StudioButtonSpec, studio_full_button, studio_subheader_with_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, widgets};
use crate::i18n::{tr, tr_template};
use crate::inspect::ZLayer;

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
    fallback.unwrap_or(clause_key).to_owned()
}

fn ownership_badge(locale: &str, span: &CaptionSpan) -> (&'static str, String) {
    match &span.kind {
        CaptionSpanKind::LinkedClause { required_qualification, .. } => {
            if *required_qualification {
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
                tr(locale, "caption_editor.tooltip"),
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

    for (idx, span) in caption.spans.iter().enumerate() {
        let (ownership_code, badge) = ownership_badge(locale, span);
        let summary = match &span.kind {
            CaptionSpanKind::LinkedClause { clause_key, last_value, binding, .. } => {
                if matches!(binding, CaptionBindingTarget::Broken { .. }) {
                    format!("[{badge}] {}: {}", span.id, tr(locale, "caption_editor.badge.source_missing"))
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
            CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, last_known_value, .. } => {
                format!("[{badge}] {clause_key} ({})", last_known_value.as_deref().unwrap_or("unknown"))
            }
        };

        let row_wid = format!("inspector.graph.caption.span.{idx}");
        let resp = ui.add(egui::Label::new(egui::RichText::new(&summary).small().color(tokens.text_muted)).wrap()).on_hover_text(&badge);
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
                        tr(locale, "caption_editor.tooltip"),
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
                        tr(locale, "caption_editor.tooltip"),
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
                        tr(locale, "caption_editor.tooltip"),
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

    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.caption.sync",
            tr(locale, "caption_editor.action.sync"),
            tr(locale, "caption_editor.tooltip"),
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
            tr(locale, "caption_editor.tooltip"),
            ctx_in.enabled,
        )
        .with_command_id(Some("graph.editCaption")),
    ) {
        intents.push_engine("graph.editCaption", json!({ "sheet_id": gs.id.as_str(), "action": "reset" }));
    }
}
