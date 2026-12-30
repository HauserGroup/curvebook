//! Publication export controls for `Crop to content`, `F2.6` minimal crop margin, and vector
//! `Text mode` (`Editable text` vs. `Convert text to outlines` + SVG `Embed fonts`) (`FIG-A11`).

use egui::Ui;

use crate::dialogs_canvas::{ExportFigureFormat, ExportFigureState};
use crate::egui_shell::form_ctx::{FormCtx, SegmentItem};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;

const CROP_MARGIN_OPTIONS_PT: [u8; 5] = [2, 4, 6, 8, 12];

/// Compute target physical width in points when the user scaled an SVG/PDF export width.
pub(super) fn vector_target_width_pt(ef: &ExportFigureState) -> Option<f64> {
    if !ef.size_chosen || !matches!(ef.format, ExportFigureFormat::Svg | ExportFigureFormat::Pdf) {
        return None;
    }
    let dpi_f = f64::from(ef.dpi.max(72));
    let w_pt = (f64::from(ef.width_px) / dpi_f) * 72.0;
    (w_pt.is_finite() && w_pt >= 18.0).then_some(w_pt)
}

/// Append `FIG-A11` crop, text-mode, font-embedding, and scaled vector width parameters to a
/// planned export command payload.
pub(super) fn append_publication_export_params(ef: &ExportFigureState, params: &mut serde_json::Value) {
    let Some(obj) = params.as_object_mut() else {
        return;
    };
    if ef.crop_to_content {
        obj.insert(String::from("crop_to_content"), serde_json::json!(true));
        obj.insert(String::from("crop_margin_pt"), serde_json::json!(f64::from(ef.crop_margin_pt)));
    }
    if matches!(ef.format, ExportFigureFormat::Svg | ExportFigureFormat::Pdf) {
        obj.insert(String::from("outline_text"), serde_json::json!(ef.outline_text));
        if let Some(tw) = vector_target_width_pt(ef) {
            obj.insert(String::from("target_width_pt"), serde_json::json!(tw));
        }
    }
    if ef.format == ExportFigureFormat::Svg && ef.embed_fonts && !ef.outline_text {
        obj.insert(String::from("embed_fonts"), serde_json::json!(true));
    }
}

/// Render `Crop to content` + `F2.6` margin selector and SVG/PDF `Text mode` controls inside the
/// Export Figure dialog.
pub(super) fn render_publication_export_controls(
    ui: &mut Ui,
    locale_raw: &str,
    ef: &ExportFigureState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    two_col_row: impl Fn(&mut Ui, &Tokens, &str, Option<&str>, bool, &mut dyn FnMut(&mut Ui, f32)),
) {
    let locale = normalize_locale(locale_raw);
    let enabled = ControlEnablement::enabled();
    if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
        "export.crop_to_content",
        tr(locale, "export.crop.to_content"),
        ef.crop_to_content,
        &enabled,
        tr(locale, "export.crop.to_content"),
    ) {
        let mut next = ef.clone();
        next.crop_to_content = !next.crop_to_content;
        intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
    }

    if ef.crop_to_content {
        let mut picked_margin: Option<u8> = None;
        let mut draw = |ctrl_ui: &mut Ui, _w: f32| {
            let items = CROP_MARGIN_OPTIONS_PT.map(|m| {
                let wid = match m {
                    2 => "export.crop_margin.2",
                    4 => "export.crop_margin.4",
                    6 => "export.crop_margin.6",
                    8 => "export.crop_margin.8",
                    _ => "export.crop_margin.12",
                };
                let lbl = match m {
                    2 => "2 pt",
                    4 => "4 pt",
                    6 => "6 pt",
                    8 => "8 pt",
                    _ => "12 pt",
                };
                SegmentItem::new(wid, lbl, m, ef.crop_margin_pt == m)
            });
            picked_margin = FormCtx::modal(ctrl_ui, tokens, meta).segmented_row(items);
        };
        two_col_row(ui, tokens, tr(locale, "export.crop.margin"), None, true, &mut draw);
        if let Some(m) = picked_margin {
            let mut next = ef.clone();
            next.crop_margin_pt = m;
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }
    }

    let is_svg_or_pdf = matches!(ef.format, ExportFigureFormat::Svg | ExportFigureFormat::Pdf);
    if is_svg_or_pdf {
        let mut picked_outline: Option<bool> = None;
        let mut draw = |ctrl_ui: &mut Ui, _w: f32| {
            picked_outline = FormCtx::modal(ctrl_ui, tokens, meta).segmented_row([
                SegmentItem::new("export.text_mode.editable", tr(locale, "export.text_mode.editable"), false, !ef.outline_text),
                SegmentItem::new("export.text_mode.outlines", tr(locale, "export.text_mode.outlines"), true, ef.outline_text),
            ]);
        };
        two_col_row(ui, tokens, tr(locale, "export.text_mode"), None, true, &mut draw);
        if let Some(outline) = picked_outline {
            let mut next = ef.clone();
            next.outline_text = outline;
            if outline {
                next.embed_fonts = false;
            }
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        if ef.format == ExportFigureFormat::Svg {
            let emb_en = if ef.outline_text {
                ControlEnablement::disabled("Embedded fonts are unavailable when text is converted to outlines")
            } else {
                ControlEnablement::enabled()
            };
            if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
                "export.svg.embed_fonts",
                tr(locale, "export.svg.embed_fonts"),
                ef.embed_fonts && !ef.outline_text,
                &emb_en,
                tr(locale, "export.svg.embed_fonts"),
            ) {
                let mut next = ef.clone();
                next.embed_fonts = !next.embed_fonts;
                intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
            }
        }
    }
}
