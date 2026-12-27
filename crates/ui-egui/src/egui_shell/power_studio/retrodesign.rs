//! Gelman & Carlin (2014) Design Analysis (Retrodesign — Type S error & exaggeration ratio)
//! controls, live readouts, range table, and companion graph for `Power & Sample Size Studio`
//! (`R26.15`, `R26.19`).

use curvebook_math::SafeClamp;
use curvebook_stats::power::{DesignAnalysisOutcome, DesignAnalysisSummary, DesignCurvePoint, PowerAnalysisResult, RetrodesignPoint};
use egui::{Align2, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::grid_view::{localize_decimal_str, parse_localized_number_input};
use crate::i18n::{LocalePreset, tr};
use crate::modal_predicates::r_power_retrodesign_family;
use crate::power_wizard::PowerWizardState;

use super::super::PendingUiIntents;
use super::super::form_ctx::{FormCtx, OptionalF64Spec, SegmentItem};
use super::{PowerStudioEguiState, edit_power_state, render_calm_next_step_card};

const RETRO_SINGLE_ERR_KEY: &str = "power.retrodesign.assumed_effect";
const RETRO_MIN_ERR_KEY: &str = "power.retrodesign.range_min";
const RETRO_MAX_ERR_KEY: &str = "power.retrodesign.range_max";
const RETRO_ORDER_ERR_KEY: &str = "power.retrodesign.range_order";

/// Render the Stage 4 `Design Analysis` (Retrodesign) sub-tab inside `Power & Sample Size Studio`.
pub(super) fn render_retrodesign_tab(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    pw: &PowerWizardState,
    res: &PowerAnalysisResult,
    state: &mut PowerStudioEguiState,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let preset = &app.locale_preset;
    let family_en = r_power_retrodesign_family(pw.family);
    let m = form.tokens.metrics;

    form.section_title_with_tooltip(tr(locale, "power.retrodesign.heading"), tr(locale, "power.retrodesign.heading_tooltip"));

    if !family_en.enabled {
        clear_retrodesign_errors(state);
        let msg = tr(locale, "power.retrodesign.not_applicable");
        let resp = form.ui.add(egui::Label::new(egui::RichText::new(msg).small().color(form.tokens.text_muted)).wrap());
        form.record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new("power.retrodesign.not_applicable", "label", msg));
        return;
    }

    if form.modal_checkbox("power.retrodesign.enable", tr(locale, "power.retrodesign.enable"), pw.retrodesign_enabled, &family_en) {
        if pw.retrodesign_enabled {
            clear_retrodesign_errors(state);
        }
        edit_power_state(pw, intents, |next| {
            next.retrodesign_enabled = !next.retrodesign_enabled;
        });
    }

    if !pw.retrodesign_enabled {
        clear_retrodesign_errors(state);
        return;
    }

    form.ui.add_space(m.space_xs);
    if let Some(is_range) = form.segmented_row([
        SegmentItem::new("power.retrodesign.mode.single", tr(locale, "power.retrodesign.mode_single"), false, !pw.retrodesign_range_mode),
        SegmentItem::new("power.retrodesign.mode.range", tr(locale, "power.retrodesign.mode_range"), true, pw.retrodesign_range_mode),
    ]) {
        clear_retrodesign_errors(state);
        edit_power_state(pw, intents, |next| next.retrodesign_range_mode = is_range);
    }

    form.ui.add_space(m.space_xs);
    if pw.retrodesign_range_mode {
        state.retrodesign_errors.remove(RETRO_SINGLE_ERR_KEY);
        render_range_inputs(form, pw, preset, state, intents);
    } else {
        state.retrodesign_errors.remove(RETRO_MIN_ERR_KEY);
        state.retrodesign_errors.remove(RETRO_MAX_ERR_KEY);
        state.retrodesign_errors.remove(RETRO_ORDER_ERR_KEY);
        render_single_input(form, pw, preset, state, intents);
    }

    form.ui.add_space(m.space_xs);
    render_source_input(form, pw, state, intents);

    if let Some(DesignAnalysisOutcome::Computed(ref summary)) = res.design_analysis {
        form.ui.add_space(m.space_xs);
        render_retrodesign_readout_strip(form, res, summary, preset);

        if !summary.curve_sweep.is_empty() {
            form.ui.add_space(m.space_xs);
            render_retrodesign_companion_graph(form, res, summary, preset, state);
        }

        if !summary.range_points.is_empty() {
            form.ui.add_space(m.space_md);
            render_retrodesign_range_table(form, &summary.range_points, preset);
        }
    } else if state.retrodesign_errors.is_empty() {
        form.ui.add_space(m.space_xs);
        render_calm_next_step_card(
            form,
            "power.retrodesign.empty_prompt",
            "Enter an assumed true effect from outside this study to evaluate Type S error and exaggeration ratio.",
            None,
        );
    }
}

#[derive(Clone, Default)]
struct RetroSourceDraft {
    raw: String,
    synced: Option<String>,
}

/// Format the range-mode assumed-effect cue (`D=mid (lo–hi)`) when `summary.single` is `None` (`CB-1527`).
fn range_mode_effect_cue(summary: &DesignAnalysisSummary, preset: &LocalePreset) -> Option<String> {
    if summary.single.is_some() || summary.range_points.is_empty() {
        return None;
    }
    let mid = summary.range_points.get(summary.range_points.len() / 2)?;
    let first = summary.range_points.first()?;
    let last = summary.range_points.last()?;
    let mid_s = localize_decimal_str(format!("{:.3}", mid.assumed_true_effect), preset);
    if summary.range_points.len() >= 2 && (last.assumed_true_effect - first.assumed_true_effect).abs() > 1e-9 {
        let lo_s = localize_decimal_str(format!("{:.3}", first.assumed_true_effect), preset);
        let hi_s = localize_decimal_str(format!("{:.3}", last.assumed_true_effect), preset);
        Some(format!("D={mid_s} ({lo_s}–{hi_s})"))
    } else {
        Some(format!("D={mid_s}"))
    }
}

/// Render live Type S & exaggeration readouts in the 35% persistent Power Studio sidebar whenever
/// retrodesign is computed for the active design.
pub(super) fn render_sidebar_retrodesign_readout(form: &mut FormCtx<'_>, res: &PowerAnalysisResult, preset: &LocalePreset) {
    let Some(DesignAnalysisOutcome::Computed(ref summary)) = res.design_analysis else {
        return;
    };
    let Some(pt) = summary.single.or_else(|| summary.range_points.get(summary.range_points.len() / 2).copied()) else {
        return;
    };
    let locale = form.tokens.locale;
    let tokens = form.tokens;
    let m = tokens.metrics;
    form.ui.add_space(m.space_md);
    form.section_title_with_tooltip(tr(locale, "power.retrodesign.tab"), tr(locale, "power.retrodesign.heading_tooltip"));

    if let Some(cue) = range_mode_effect_cue(summary, preset) {
        let resp = form.ui.label(egui::RichText::new(&cue).small().color(tokens.text_muted));
        form.record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new("power.sidebar.retrodesign.effect", "status", &cue));
    }

    let pwr_str = format_percent(pt.power, preset);
    let type_s_str = format_opt_percent(pt.type_s, locale, preset);
    let exag_str = format_opt_exag(pt.exaggeration, locale, preset);

    for (wid, lbl, val) in [
        ("power.sidebar.retrodesign.power", tr(locale, "power.retrodesign.design_power"), pwr_str),
        ("power.sidebar.retrodesign.type_s", tr(locale, "power.retrodesign.type_s"), type_s_str),
        ("power.sidebar.retrodesign.exaggeration", tr(locale, "power.retrodesign.exaggeration"), exag_str),
    ] {
        let resp = form
            .ui
            .horizontal(|ui| {
                ui.label(egui::RichText::new(lbl).small().color(tokens.text_muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&val).small().strong().color(tokens.text_strong))
                })
                .inner
            })
            .inner;
        form.record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new(wid, "status", &val).value(Some(json!(val))));
    }
}

fn clear_retrodesign_errors(state: &mut PowerStudioEguiState) {
    state.retrodesign_errors.remove(RETRO_SINGLE_ERR_KEY);
    state.retrodesign_errors.remove(RETRO_MIN_ERR_KEY);
    state.retrodesign_errors.remove(RETRO_MAX_ERR_KEY);
    state.retrodesign_errors.remove(RETRO_ORDER_ERR_KEY);
}

fn render_single_input(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    preset: &LocalePreset,
    state: &mut PowerStudioEguiState,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let draft_id = Id::unique(("power_retro_single", state.retrodesign_open_generation));
    form.horizontal_wrapped(|row| {
        if let Some(updated) = row.optional_f64_input(
            OptionalF64Spec {
                widget_id: RETRO_SINGLE_ERR_KEY,
                error_key: RETRO_SINGLE_ERR_KEY,
                draft_id,
                label: tr(locale, "power.retrodesign.assumed_effect"),
                hint: "Enter value",
                width_pt: 88.0,
                current_value: pw.assumed_true_effect,
            },
            preset,
            &mut state.retrodesign_errors,
        ) {
            edit_power_state(pw, intents, |next| next.assumed_true_effect = updated);
        }
    });
    if let Some(err) = state.retrodesign_errors.get(RETRO_SINGLE_ERR_KEY) {
        form.inline_field_error("power.retrodesign.assumed_effect.error", err);
    }
}

fn render_range_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    preset: &LocalePreset,
    state: &mut PowerStudioEguiState,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let (cur_lo, cur_hi) = match pw.assumed_true_effect_range {
        Some([lo, hi]) => (lo, hi),
        None => (f64::NAN, f64::NAN),
    };
    let lo_id = Id::unique(("power_retro_min", state.retrodesign_open_generation));
    let hi_id = Id::unique(("power_retro_max", state.retrodesign_open_generation));
    let lo_err = state.retrodesign_errors.contains_key(RETRO_MIN_ERR_KEY) || state.retrodesign_errors.contains_key(RETRO_ORDER_ERR_KEY);
    let hi_err = state.retrodesign_errors.contains_key(RETRO_MAX_ERR_KEY) || state.retrodesign_errors.contains_key(RETRO_ORDER_ERR_KEY);

    let mut lo_draft = String::new();
    let mut hi_draft = String::new();
    let mut changed = false;
    form.horizontal_wrapped(|row| {
        let (ld, l_ch) = row.f64_draft_textbox(
            crate::egui_shell::form_ctx::DraftF64Spec {
                widget_id: RETRO_MIN_ERR_KEY,
                draft_id: lo_id,
                label: tr(locale, "power.retrodesign.range_min"),
                width_pt: 76.0,
                current_value: cur_lo,
            },
            preset,
            lo_err,
        );
        lo_draft = ld;
        changed |= l_ch;

        row.ui.add_space(row.tokens.metrics.space_md);
        let (hd, h_ch) = row.f64_draft_textbox(
            crate::egui_shell::form_ctx::DraftF64Spec {
                widget_id: RETRO_MAX_ERR_KEY,
                draft_id: hi_id,
                label: tr(locale, "power.retrodesign.range_max"),
                width_pt: 76.0,
                current_value: cur_hi,
            },
            preset,
            hi_err,
        );
        hi_draft = hd;
        changed |= h_ch;
    });

    if changed {
        let lo_trim = lo_draft.trim();
        let hi_trim = hi_draft.trim();
        let fin_err = tr(locale, "power.retrodesign.err_finite");
        let parsed_lo = if lo_trim.is_empty() {
            state.retrodesign_errors.remove(RETRO_MIN_ERR_KEY);
            None
        } else if let Some(v) = parse_localized_number_input(lo_trim, preset).filter(|v| v.is_finite()) {
            state.retrodesign_errors.remove(RETRO_MIN_ERR_KEY);
            Some(v)
        } else {
            state.retrodesign_errors.insert(String::from(RETRO_MIN_ERR_KEY), fin_err.to_owned());
            None
        };
        let parsed_hi = if hi_trim.is_empty() {
            state.retrodesign_errors.remove(RETRO_MAX_ERR_KEY);
            None
        } else if let Some(v) = parse_localized_number_input(hi_trim, preset).filter(|v| v.is_finite()) {
            state.retrodesign_errors.remove(RETRO_MAX_ERR_KEY);
            Some(v)
        } else {
            state.retrodesign_errors.insert(String::from(RETRO_MAX_ERR_KEY), fin_err.to_owned());
            None
        };
        if let (Some(lo), Some(hi)) = (parsed_lo, parsed_hi) {
            if lo <= hi {
                state.retrodesign_errors.remove(RETRO_ORDER_ERR_KEY);
                edit_power_state(pw, intents, |next| next.assumed_true_effect_range = Some([lo, hi]));
            } else {
                state.retrodesign_errors.insert(String::from(RETRO_ORDER_ERR_KEY), tr(locale, "power.retrodesign.err_range_order").to_owned());
            }
        } else {
            state.retrodesign_errors.remove(RETRO_ORDER_ERR_KEY);
            if lo_trim.is_empty() || hi_trim.is_empty() {
                edit_power_state(pw, intents, |next| next.assumed_true_effect_range = None);
            }
        }
    }

    for (key, wid) in [
        (RETRO_MIN_ERR_KEY, "power.retrodesign.range_min.error"),
        (RETRO_MAX_ERR_KEY, "power.retrodesign.range_max.error"),
        (RETRO_ORDER_ERR_KEY, "power.retrodesign.range_order.error"),
    ] {
        if let Some(err) = state.retrodesign_errors.get(key) {
            form.inline_field_error(wid, err);
        }
    }
}

fn render_source_input(form: &mut FormCtx<'_>, pw: &PowerWizardState, state: &PowerStudioEguiState, intents: &mut PendingUiIntents) {
    let locale = form.tokens.locale;
    let label = tr(locale, "power.retrodesign.source_label");
    let hint = tr(locale, "power.retrodesign.source_hint");
    let source_id = Id::unique(("power_retro_source", state.retrodesign_open_generation));
    let draft_key = Id::unique(("power_retro_source_draft", state.retrodesign_open_generation));
    let is_focused = form.ui.ctx().memory(|m| m.has_focus(source_id));
    let mut stored = form
        .ui
        .ctx()
        .data(|d| d.get_temp::<RetroSourceDraft>(draft_key))
        .unwrap_or_else(|| RetroSourceDraft { raw: pw.assumed_effect_source.clone().unwrap_or_default(), synced: pw.assumed_effect_source.clone() });
    if !is_focused && stored.synced != pw.assumed_effect_source {
        stored.raw = pw.assumed_effect_source.clone().unwrap_or_default();
        stored.synced = pw.assumed_effect_source.clone();
    }
    let mut changed = false;
    form.horizontal_wrapped(|row| {
        row.ui.label(label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(
                Vec2::new(240.0, row.tokens.metrics.min_hit_target_pt),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut stored.raw).id(source_id).hint_text(hint),
            )
        });
        row.record_input(&resp, "power.retrodesign.source", label, &stored.raw, true);
        changed = resp.changed();
    });
    if changed {
        let trimmed = stored.raw.trim().to_owned();
        let next_source = (!trimmed.is_empty()).then_some(trimmed);
        stored.synced = next_source.clone();
        edit_power_state(pw, intents, |next| {
            next.assumed_effect_source = next_source;
        });
    }
    form.ui.ctx().data_mut(|d| d.insert_temp(draft_key, stored));
}

fn render_retrodesign_readout_strip(form: &mut FormCtx<'_>, res: &PowerAnalysisResult, summary: &DesignAnalysisSummary, preset: &LocalePreset) {
    let tokens = form.tokens;
    let locale = tokens.locale;
    let m = tokens.metrics;
    let Some(pt) = summary.single.or_else(|| summary.range_points.get(summary.range_points.len() / 2).copied()) else {
        return;
    };

    let pwr_str = format_percent(pt.power, preset);
    let type_s_str = format_opt_percent(pt.type_s, locale, preset);
    let exag_str = format_opt_exag(pt.exaggeration, locale, preset);
    let se_str = localize_decimal_str(format!("{:.3}", pt.standard_error), preset);

    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(m.stroke_thin_pt, tokens.border))
        .corner_radius(CornerRadius::same(m.radius_md))
        .inner_margin(Vec2::new(m.space_md, m.space_xs))
        .show(form.ui, |ui| {
            let mut card = FormCtx::modal(ui, tokens, form.meta);
            card.horizontal_wrapped(|row| {
                let header_text = match range_mode_effect_cue(summary, preset) {
                    Some(cue) => format!("{} ({cue}, N={}, SE={se_str}):", tr(locale, "power.retrodesign.planned_marker"), res.n_per_group),
                    None => format!("{} (N={}, SE={se_str}):", tr(locale, "power.retrodesign.planned_marker"), res.n_per_group),
                };
                row.ui.label(egui::RichText::new(header_text).small().strong().color(tokens.text_strong));
                for (wid, lbl, val) in [
                    ("power.retrodesign.readout.power", tr(locale, "power.retrodesign.design_power"), &pwr_str),
                    ("power.retrodesign.readout.type_s", tr(locale, "power.retrodesign.type_s"), &type_s_str),
                    ("power.retrodesign.readout.exaggeration", tr(locale, "power.retrodesign.exaggeration"), &exag_str),
                ] {
                    row.ui.label(egui::RichText::new(format!("{lbl}:")).small().color(tokens.text_muted));
                    let r = row.ui.label(egui::RichText::new(val).small().strong().color(tokens.text_strong));
                    row.record_visible(&r, crate::egui_shell::FrameInspectEntryInput::new(wid, "status", val).value(Some(json!(val))));
                }
            });
        });
}

fn render_retrodesign_range_table(form: &mut FormCtx<'_>, points: &[RetrodesignPoint], preset: &LocalePreset) {
    let tokens = form.tokens;
    let locale = tokens.locale;
    let num_font = super::super::fonts::aligned_numeral_font_id(form.ui.ctx(), tokens);
    let hdr_font = super::super::fonts::section_heading_font_id(form.ui.ctx(), tokens);
    let col_widths = [72.0_f32, 72.0, 96.0, 104.0];
    let headers = [
        tr(locale, "power.retrodesign.table_col_d"),
        tr(locale, "power.retrodesign.table_col_power"),
        tr(locale, "power.retrodesign.table_col_type_s"),
        tr(locale, "power.retrodesign.table_col_exag"),
    ];
    let row_h = tokens.metrics.min_hit_target_pt;
    let col_gap = tokens.metrics.space_md;

    form.ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt("power_retrodesign_range_grid")
            .accessibility_role(egui::accesskit::Role::Grid)
            .accessibility_label(tr(locale, "power.retrodesign.mode_range")),
        |grid_ui| {
            let grid_id = grid_ui.unique_id();
            grid_ui.ctx().accesskit_node_builder(grid_id, |node| {
                node.set_row_count(points.len() + 1);
                node.set_column_count(headers.len());
            });
            grid_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = col_gap;
                for (&hdr, &col_w) in headers.iter().zip(col_widths.iter()) {
                    ui.allocate_ui_with_layout(egui::vec2(col_w, row_h), egui::Layout::right_to_left(egui::Align::Center), |cui| {
                        cui.label(egui::RichText::new(hdr).font(hdr_font.clone()).color(tokens.text_strong));
                    });
                }
            });
            for (idx, pt) in points.iter().enumerate() {
                let stripe = if idx % 2 == 1 { tokens.surface_recessed } else { egui::Color32::TRANSPARENT };
                let cells = [
                    localize_decimal_str(format!("{:.3}", pt.assumed_true_effect), preset),
                    format_percent(pt.power, preset),
                    format_opt_percent(pt.type_s, locale, preset),
                    format_opt_exag(pt.exaggeration, locale, preset),
                ];
                egui::Frame::NONE.fill(stripe).show(grid_ui, |row_ui| {
                    row_ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;
                        for (txt, &col_w) in cells.iter().zip(col_widths.iter()) {
                            ui.allocate_ui_with_layout(egui::vec2(col_w, row_h), egui::Layout::right_to_left(egui::Align::Center), |cui| {
                                cui.label(egui::RichText::new(txt).font(num_font.clone()).color(tokens.text_primary));
                            });
                        }
                    });
                });
            }
        },
    );
}

fn render_retrodesign_companion_graph(
    form: &mut FormCtx<'_>,
    res: &PowerAnalysisResult,
    summary: &DesignAnalysisSummary,
    preset: &LocalePreset,
    state: &mut PowerStudioEguiState,
) {
    let tokens = form.tokens;
    let locale = tokens.locale;
    let m = tokens.metrics;
    let title = tr(locale, "power.retrodesign.graph_title");

    form.section_title_with_tooltip(title, tr(locale, "power.retrodesign.heading_tooltip"));
    if let Some(use_n) = form.segmented_row([
        SegmentItem::new("power.retrodesign.xaxis.power", tr(locale, "power.retrodesign.x_axis_power"), false, !state.retrodesign_x_axis_is_n),
        SegmentItem::new("power.retrodesign.xaxis.n", tr(locale, "power.retrodesign.x_axis_n"), true, state.retrodesign_x_axis_is_n),
    ]) {
        state.retrodesign_x_axis_is_n = use_n;
    }
    form.ui.add_space(m.space_xs);

    let sweep = &summary.curve_sweep;
    let w = form.ui.available_width().clamp_or_lo(240.0, 560.0);
    let h = 186.0_f32;
    let (rect, resp) = form.ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());

    // Figure card styling (`docs/design-language.md` V3.4 / `docs/figure-design.md`): clean surface with crisp border.
    form.ui.painter().rect_filled(rect, CornerRadius::same(m.radius_md), tokens.surface_card);
    form.ui.painter().rect_stroke(rect, CornerRadius::same(m.radius_md), Stroke::new(m.stroke_thin_pt, tokens.card_edge), StrokeKind::Inside);

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 44.0, rect.top() + 42.0), Pos2::new(rect.right() - 44.0, rect.bottom() - 24.0));
    let axis_stroke = Stroke::new(m.stroke_thin_pt, tokens.text_muted);
    form.ui.painter().line_segment([plot.left_bottom(), plot.right_bottom()], axis_stroke);
    form.ui.painter().line_segment([plot.left_top(), plot.left_bottom()], axis_stroke);
    form.ui.painter().line_segment([plot.right_top(), plot.right_bottom()], axis_stroke);

    let planned_pt = summary.single.or_else(|| summary.range_points.get(summary.range_points.len() / 2).copied());
    let x_val = |pt: &DesignCurvePoint| if state.retrodesign_x_axis_is_n { pt.n } else { pt.power * 100.0 };
    let (x_min, x_max) = if state.retrodesign_x_axis_is_n {
        let lo = sweep.iter().map(|p| p.n).fold(f64::INFINITY, f64::min).min(res.n_per_group as f64);
        let hi = sweep.iter().map(|p| p.n).fold(f64::NEG_INFINITY, f64::max).max(res.n_per_group as f64);
        let lo = if lo.is_finite() { lo } else { 2.0 };
        let hi = if hi.is_finite() && hi > lo { hi } else { lo + 10.0 };
        (lo, hi)
    } else {
        let max_p =
            sweep.iter().map(|p| p.power * 100.0).chain(planned_pt.map(|p| p.power * 100.0)).filter(|v| v.is_finite()).fold(10.0_f64, f64::max);
        let nice_hi = if max_p <= 25.0 {
            25.0
        } else if max_p <= 50.0 {
            50.0
        } else {
            100.0
        };
        (0.0, nice_hi)
    };

    let planned_exag = planned_pt.and_then(|p| p.exaggeration).filter(|v| v.is_finite()).unwrap_or(2.0);
    let sweep_exag_p90 = sweep.iter().filter_map(|p| p.exaggeration).filter(|v| v.is_finite()).fold(2.0_f64, |acc, v| acc.max(v.min(10.0)));
    let y_exag_min = 0.75_f64;
    let y_exag_max = (planned_exag * 2.2).max(sweep_exag_p90).ceil().clamp_or_lo(3.0, 10.0);
    let y_types_max = 50.0_f64;

    let to_x = |xv: f64| -> f32 {
        let frac = ((xv - x_min) / (x_max - x_min).max(1e-9)).clamp_or_lo(0.0, 1.0) as f32;
        plot.left() + frac * plot.width()
    };
    let to_y_exag = |ex: f64| -> f32 {
        let frac = ((ex - y_exag_min) / (y_exag_max - y_exag_min).max(1e-9)).clamp_or_lo(0.0, 1.0) as f32;
        plot.bottom() - frac * plot.height()
    };
    let to_y_types = |ts_pct: f64| -> f32 {
        let frac = (ts_pct / y_types_max).clamp_or_lo(0.0, 1.0) as f32;
        plot.bottom() - frac * plot.height()
    };

    // Horizontal reference line at exaggeration = 1.0 ("no exaggeration")
    let y_ref_1 = to_y_exag(1.0);
    paint_dashed_segment(
        form.ui.painter(),
        Pos2::new(plot.left(), y_ref_1),
        Pos2::new(plot.right(), y_ref_1),
        Stroke::new(m.stroke_thin_pt, tokens.text_muted),
        5.0,
        4.0,
    );
    form.ui.painter().text(
        Pos2::new(plot.left() + 4.0, y_ref_1 - 3.0),
        Align2::LEFT_BOTTOM,
        tr(locale, "power.retrodesign.ref_no_exag"),
        FontId::proportional(m.font_ui_small_pt),
        tokens.text_muted,
    );

    // Exaggeration ratio polyline (solid accent stroke, left Y-axis)
    let exag_pts: Vec<Pos2> = sweep
        .iter()
        .filter_map(|pt| {
            pt.exaggeration.filter(|v| v.is_finite()).map(|ex| Pos2::new(to_x(x_val(pt)), to_y_exag(ex.clamp_or_lo(y_exag_min, y_exag_max))))
        })
        .collect();
    if exag_pts.len() >= 2 {
        form.ui.painter().add(egui::Shape::line(exag_pts, Stroke::new(2.0, tokens.accent)));
    }

    // Type S error polyline (dashed error stroke, right Y-axis — redundant line-style cue per V2.5)
    let types_pts: Vec<Pos2> = sweep
        .iter()
        .filter_map(|pt| {
            pt.type_s.filter(|v| v.is_finite()).map(|ts| Pos2::new(to_x(x_val(pt)), to_y_types((ts * 100.0).clamp_or_lo(0.0, y_types_max))))
        })
        .collect();
    for pair in types_pts.windows(2) {
        if let [a, b] = pair {
            paint_dashed_segment(form.ui.painter(), *a, *b, Stroke::new(2.0, tokens.error), 6.0, 4.0);
        }
    }

    // Planned-design vertical marker + points on both curves
    let planned_x_val =
        if state.retrodesign_x_axis_is_n { res.n_per_group as f64 } else { planned_pt.map_or(res.achieved_power * 100.0, |p| p.power * 100.0) };
    let planned_x = to_x(planned_x_val);
    paint_dashed_segment(
        form.ui.painter(),
        Pos2::new(planned_x, plot.top()),
        Pos2::new(planned_x, plot.bottom()),
        Stroke::new(1.5, tokens.text_strong),
        3.0,
        3.0,
    );
    let sweep_exag_clipped = sweep.iter().filter_map(|p| p.exaggeration).any(|v| v.is_finite() && v > y_exag_max);
    let planned_exag_clipped = planned_pt.and_then(|p| p.exaggeration).is_some_and(|v| v.is_finite() && v > y_exag_max);
    if let Some(pt) = planned_pt {
        if let Some(ex) = pt.exaggeration.filter(|v| v.is_finite()) {
            let cy = to_y_exag(ex.clamp_or_lo(y_exag_min, y_exag_max));
            form.ui.painter().circle_filled(Pos2::new(planned_x, cy), 4.5, tokens.accent);
            if ex > y_exag_max {
                form.ui.painter().text(
                    Pos2::new((planned_x + 6.0).min(plot.right() - 28.0), plot.top() + 2.0),
                    Align2::LEFT_TOP,
                    format!(">{y_exag_max:.0}\u{00d7}"),
                    FontId::proportional(m.font_ui_small_pt),
                    tokens.text_strong,
                );
            }
        }
        if let Some(ts) = pt.type_s.filter(|v| v.is_finite()) {
            let cy = to_y_types((ts * 100.0).clamp_or_lo(0.0, y_types_max));
            form.ui.painter().circle_filled(Pos2::new(planned_x, cy), 4.0, tokens.surface_card);
            form.ui.painter().circle_stroke(Pos2::new(planned_x, cy), 4.0, Stroke::new(2.0, tokens.error));
        }
    }

    // Interactive pointer hover crosshair
    let power_short = tr(locale, "power.retrodesign.power_short");
    let type_s_short = tr(locale, "power.retrodesign.type_s_short");
    let exag_short = tr(locale, "power.retrodesign.exag_short");
    let planned_prefix = match range_mode_effect_cue(summary, preset) {
        Some(cue) => format!("{} ({cue})", tr(locale, "power.retrodesign.planned_marker")),
        None => tr(locale, "power.retrodesign.planned_marker").to_owned(),
    };
    let mut readout = match planned_pt {
        Some(pt) => format!(
            "{planned_prefix}: {power_short} {}, {type_s_short} {}, {exag_short} {}",
            format_percent(pt.power, preset),
            format_opt_percent(pt.type_s, locale, preset),
            format_opt_exag(pt.exaggeration, locale, preset),
        ),
        None => planned_prefix,
    };
    if let Some(pos) = resp.hover_pos().filter(|p| plot.contains(*p)) {
        let frac = ((pos.x - plot.left()) / plot.width().max(1.0)).clamp_or_lo(0.0, 1.0);
        let x_hover = x_min + f64::from(frac) * (x_max - x_min);
        if let Some(nearest) = sweep.iter().min_by(|a, b| (x_val(a) - x_hover).abs().total_cmp(&(x_val(b) - x_hover).abs())) {
            let hx = to_x(x_val(nearest));
            form.ui.painter().line_segment([Pos2::new(hx, plot.top()), Pos2::new(hx, plot.bottom())], Stroke::new(1.0, tokens.border));
            readout = format!(
                "N={:.0} | {power_short} {} | {type_s_short} {} | {exag_short} {}",
                nearest.n,
                format_percent(nearest.power, preset),
                format_opt_percent(nearest.type_s, locale, preset),
                format_opt_exag(nearest.exaggeration, locale, preset),
            );
        }
    }

    // Top legend (row 1) and readout (row 2) stacked cleanly to prevent overlap across locales
    let small_font = FontId::proportional(m.font_ui_small_pt);
    let legend_y = rect.top() + 13.0;
    let readout_y = rect.top() + 30.0;
    form.ui.painter().line_segment([Pos2::new(plot.left(), legend_y), Pos2::new(plot.left() + 16.0, legend_y)], Stroke::new(2.0, tokens.accent));
    form.ui.painter().text(
        Pos2::new(plot.left() + 22.0, legend_y),
        Align2::LEFT_CENTER,
        tr(locale, "power.retrodesign.legend_exag"),
        small_font.clone(),
        tokens.text_primary,
    );
    paint_dashed_segment(
        form.ui.painter(),
        Pos2::new(plot.left() + 94.0, legend_y),
        Pos2::new(plot.left() + 110.0, legend_y),
        Stroke::new(2.0, tokens.error),
        5.0,
        3.0,
    );
    form.ui.painter().text(
        Pos2::new(plot.left() + 116.0, legend_y),
        Align2::LEFT_CENTER,
        tr(locale, "power.retrodesign.legend_type_s"),
        small_font.clone(),
        tokens.text_primary,
    );
    paint_dashed_segment(
        form.ui.painter(),
        Pos2::new(plot.left() + 198.0, legend_y),
        Pos2::new(plot.left() + 214.0, legend_y),
        Stroke::new(1.5, tokens.text_strong),
        3.0,
        3.0,
    );
    form.ui.painter().text(
        Pos2::new(plot.left() + 220.0, legend_y),
        Align2::LEFT_CENTER,
        tr(locale, "power.retrodesign.planned_marker"),
        small_font.clone(),
        tokens.text_muted,
    );
    form.ui.painter().text(Pos2::new(plot.left(), readout_y), Align2::LEFT_CENTER, &readout, small_font.clone(), tokens.text_strong);

    // Axis ticks & labels (neutral tick ink per V2.4 & figure-design.md)
    let top_exag_tick =
        if sweep_exag_clipped || planned_exag_clipped { format!("\u{2265}{y_exag_max:.0}\u{00d7}") } else { format!("{y_exag_max:.0}\u{00d7}") };
    form.ui.painter().text(Pos2::new(plot.left() - 6.0, plot.top()), Align2::RIGHT_TOP, top_exag_tick, small_font.clone(), tokens.text_muted);
    form.ui.painter().text(Pos2::new(plot.left() - 6.0, y_ref_1), Align2::RIGHT_CENTER, "1\u{00d7}", small_font.clone(), tokens.text_muted);
    form.ui.painter().text(Pos2::new(plot.right() + 6.0, plot.top()), Align2::LEFT_TOP, "50%", small_font.clone(), tokens.text_muted);
    form.ui.painter().text(Pos2::new(plot.right() + 6.0, plot.bottom()), Align2::LEFT_BOTTOM, "0%", small_font.clone(), tokens.text_muted);
    let (x_lo_lbl, x_hi_lbl) = if state.retrodesign_x_axis_is_n {
        (format!("N={x_min:.0}"), format!("N={x_max:.0}"))
    } else {
        (format!("{x_min:.0}%"), format!("{x_max:.0}%"))
    };
    form.ui.painter().text(Pos2::new(plot.left(), plot.bottom() + 4.0), Align2::LEFT_TOP, x_lo_lbl, small_font.clone(), tokens.text_muted);
    form.ui.painter().text(Pos2::new(plot.right(), plot.bottom() + 4.0), Align2::RIGHT_TOP, x_hi_lbl, small_font, tokens.text_muted);

    let ak_label = format!("{title}: {readout}");
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Image, true, ak_label.clone()));
    form.record_if_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new("power.retrodesign.graph", "image", &readout).value(Some(json!({
            "curve_points": sweep.len(),
            "planned_n": res.n_per_group,
            "x_axis": if state.retrodesign_x_axis_is_n { "n" } else { "power" },
            "ref_line": 1.0,
            "exaggeration_clipped": sweep_exag_clipped || planned_exag_clipped,
        }))),
    );
}

fn paint_dashed_segment(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, dash_len: f32, gap_len: f32) {
    let delta = b - a;
    let total = delta.length();
    if total < 0.5 || !total.is_finite() {
        return;
    }
    let dir = delta / total;
    let step = (dash_len + gap_len).max(1.0);
    let mut dist = 0.0_f32;
    while dist < total {
        let end = (dist + dash_len).min(total);
        painter.line_segment([a + dir * dist, a + dir * end], stroke);
        dist += step;
    }
}

fn format_percent(prob: f64, preset: &LocalePreset) -> String {
    localize_decimal_str(format!("{:.1}%", prob * 100.0), preset)
}

fn format_opt_percent(prob: Option<f64>, locale: &str, preset: &LocalePreset) -> String {
    match prob.filter(|v| v.is_finite()) {
        Some(v) => localize_decimal_str(format!("{:.2}%", v * 100.0), preset),
        None => tr(locale, "power.retrodesign.undefined").to_owned(),
    }
}

fn format_opt_exag(exag: Option<f64>, locale: &str, preset: &LocalePreset) -> String {
    match exag.filter(|v| v.is_finite()) {
        Some(v) => localize_decimal_str(format!("{v:.2}\u{00d7}"), preset),
        None => tr(locale, "power.retrodesign.undefined").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::range_mode_effect_cue;
    use crate::i18n::LocalePreset;
    use curvebook_stats::power::{DesignAnalysisSummary, RetrodesignPoint};

    #[test]
    fn cb_1527_range_mode_effect_cue_names_midpoint_and_span() {
        let mk = |d: f64| RetrodesignPoint {
            assumed_true_effect: d,
            standard_error: 0.1,
            alpha: 0.05,
            df: f64::INFINITY,
            critical_value: 1.96,
            power: 0.3,
            type_s: Some(0.05),
            exaggeration: Some(2.1),
        };
        let summary = DesignAnalysisSummary {
            single: None,
            range_points: vec![mk(0.20), mk(0.35), mk(0.50)],
            curve_assumed_effect: 0.35,
            curve_sweep: Vec::new(),
            assumed_effect_source: None,
        };
        let en = LocalePreset::for_locale("en");
        assert_eq!(range_mode_effect_cue(&summary, &en).as_deref(), Some("D=0.350 (0.200–0.500)"));
        let de = LocalePreset::for_locale("de");
        assert_eq!(range_mode_effect_cue(&summary, &de).as_deref(), Some("D=0,350 (0,200–0,500)"));

        // Single-effect mode returns None (no range suffix needed).
        let single_summary = DesignAnalysisSummary { single: Some(mk(0.35)), ..summary };
        assert!(range_mode_effect_cue(&single_summary, &en).is_none());
    }

    #[test]
    fn cb_1522_source_input_preserves_trailing_space_across_frames() {
        use super::render_source_input;
        use crate::egui_shell::form_ctx::FormCtx;
        use crate::egui_shell::power_studio::PowerStudioEguiState;
        use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
        use crate::power_wizard::PowerWizardState;

        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let state = PowerStudioEguiState::default();
        let mut pw = PowerWizardState::default();

        let step = |pw: &mut PowerWizardState, events: Vec<egui::Event>| -> FrameInspectMeta {
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(420.0, 120.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut form = FormCtx::modal(ui, &tokens, &mut meta);
                    render_source_input(&mut form, pw, &state, &mut intents);
                },
            );
            out.textures_delta.clear();
            for intent in intents.intents() {
                if let UiIntent::UpdatePowerWizardState(next) = intent {
                    *pw = (**next).clone();
                }
            }
            meta
        };

        let meta0 = step(&mut pw, Vec::new());
        let center = meta0.find_by_widget_id("power.retrodesign.source").expect("source input").clipped_rect.center();

        // Focus and type "Smith " — committed state trims to "Smith", but live draft must retain trailing space.
        let _ = step(
            &mut pw,
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        let _ = step(&mut pw, vec![egui::Event::Text(String::from("Smith "))]);
        assert_eq!(pw.assumed_effect_source.as_deref(), Some("Smith"));

        // Idle frame with trimmed committed state must not clobber the trailing space while focused.
        let _ = step(&mut pw, Vec::new());
        // Continuing with "2020" yields "Smith 2020" instead of "Smith2020".
        let _ = step(&mut pw, vec![egui::Event::Text(String::from("2020"))]);
        assert_eq!(pw.assumed_effect_source.as_deref(), Some("Smith 2020"));
    }
}
