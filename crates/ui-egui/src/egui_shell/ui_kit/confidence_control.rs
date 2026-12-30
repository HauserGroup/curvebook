//! Shared validated decimal `ConfidenceLevelControl` widget (`EW-A14`, `R39.6`).
//!
//! Combines the three familiar preset radio chips (`90%`, `95%`, `99%`, preserving existing
//! `widget_id`s and `radio` AccessKit role) with an arbitrary decimal percentage textbox accepting
//! `[0.01, 99.99]` in the active locale. Invalid entries display an inline error and never mutate
//! or clamp the saved [`ConfidenceLevel`].

use curvebook_doc::ConfidenceLevel;
use egui::Id;
use serde_json::json;

use crate::egui_shell::FrameInspectEntryInput;
use crate::egui_shell::form_ctx::{FormCtx, RadioItem};

/// Configuration for [`render_confidence_level_control`].
pub(in crate::egui_shell) struct ConfidenceLevelControlSpec<'a> {
    pub prefix: &'a str,
    pub current: ConfidenceLevel,
    pub decimal_separator: char,
    pub preset_labels: [&'a str; 3],
    pub preset_tooltips: [Option<&'a str>; 3],
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfidenceDraft {
    raw: String,
    synced_bits: u64,
    decimal_separator: char,
    error: Option<String>,
}

/// Render the shared preset radio chips + validated decimal confidence-level input (`[0.01, 99.99]%`).
///
/// Returns `Some(level)` only when the user selects a preset or enters a valid new decimal level.
/// Out-of-range, non-finite, or malformed text shows an inline error without changing `spec.current`.
pub(in crate::egui_shell) fn render_confidence_level_control(
    form: &mut FormCtx<'_>,
    spec: &ConfidenceLevelControlSpec<'_>,
) -> Option<ConfidenceLevel> {
    let current_pct = spec.current.percent();
    let presets = [
        (format!("{}.90", spec.prefix), 90.0_f64, spec.preset_labels[0], spec.preset_tooltips[0]),
        (format!("{}.95", spec.prefix), 95.0_f64, spec.preset_labels[1], spec.preset_tooltips[1]),
        (format!("{}.99", spec.prefix), 99.0_f64, spec.preset_labels[2], spec.preset_tooltips[2]),
    ];
    let items: Vec<RadioItem<f64>> = presets
        .iter()
        .map(|(wid, pct, lbl, tip)| {
            let item = RadioItem::new(wid.as_str(), *lbl, *pct);
            if let Some(t) = tip { item.with_tooltip(t) } else { item }
        })
        .collect();

    let mut chosen: Option<ConfidenceLevel> = None;
    if let Some(pct) = form.radio_grid(items, |&p| (current_pct - p).abs() < 1e-6)
        && let Ok(level) = ConfidenceLevel::from_percent(pct)
    {
        chosen = Some(level);
    }

    let draft_id = Id::unique(("cb_conf_level_draft", spec.prefix));
    let synced_bits = chosen.map_or(current_pct, ConfidenceLevel::percent).to_bits();
    let mut draft = form.ui.ctx().data(|d| d.get_temp::<ConfidenceDraft>(draft_id)).unwrap_or_else(|| ConfidenceDraft {
        raw: curvebook_ui_kit::format_confidence_percent(current_pct, spec.decimal_separator),
        synced_bits: current_pct.to_bits(),
        decimal_separator: spec.decimal_separator,
        error: None,
    });
    if chosen.is_some() || (draft.error.is_none() && (draft.synced_bits != synced_bits || draft.decimal_separator != spec.decimal_separator)) {
        draft.raw = curvebook_ui_kit::format_confidence_percent(f64::from_bits(synced_bits), spec.decimal_separator);
        draft.synced_bits = synced_bits;
        draft.decimal_separator = spec.decimal_separator;
        draft.error = None;
    }

    let input_wid = format!("{}.input", spec.prefix);
    let input_id = form.ui.make_persistent_id(&input_wid);
    let tokens = form.tokens;
    let mut edited = false;
    let mut input_resp: Option<egui::Response> = None;
    form.ui.add_space(tokens.metrics.space_xxs);
    form.ui.horizontal(|row| {
        row.label(egui::RichText::new("Custom level (%)").size(tokens.metrics.font_ui_body_pt).color(tokens.text_muted));
        let edit_w = 88.0;
        let resp = super::input_border_scope(row, tokens, |ui| {
            ui.add(super::singleline_text_edit(&mut draft.raw).id(input_id).desired_width(edit_w).hint_text("1.01–99.99"))
        });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, String::from("Custom confidence level (%)")));
        if resp.changed() {
            edited = true;
        }
        input_resp = Some(resp);
    });
    if let Some(resp) = input_resp {
        form.record_response(
            &resp,
            FrameInspectEntryInput::new(&input_wid, "textbox", "Custom confidence level (%)").value(Some(json!(draft.raw))).enabled(true),
        );
    }

    if edited {
        match curvebook_ui_kit::parse_confidence_percent_input(&draft.raw, spec.decimal_separator) {
            Ok(level) => {
                draft.error = None;
                draft.synced_bits = level.percent().to_bits();
                draft.decimal_separator = spec.decimal_separator;
                if (level.percent() - current_pct).abs() > 1e-12 {
                    chosen = Some(level);
                }
            }
            Err(msg) => {
                draft.error = Some(msg);
            }
        }
    }

    if let Some(ref err) = draft.error {
        let err_wid = format!("{}.error", spec.prefix);
        let resp = form.ui.colored_label(tokens.link_red, err);
        form.record_response(&resp, FrameInspectEntryInput::new(&err_wid, "status", err).value(Some(json!(err))).enabled(true));
    }

    form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
    chosen
}
