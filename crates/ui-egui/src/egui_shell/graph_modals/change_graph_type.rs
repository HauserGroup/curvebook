//! `Change Graph Type` modal body, graph-type option cards, thumbnail glyphs, and memoized live
//! dataset preview with Bezier subdivision and ear-clipping concave tessellation
//! (`gui-layout-spec.md` §8.11B).

use curvebook_chart::{ChartScene, compile_graph};
#[cfg(test)]
use curvebook_chart::{Path2D, PathCmd, PointPt};
use curvebook_doc::{ColumnDesignHint, ErrorBarMetric, GraphSheet, SummaryMeasure, SurvivalDisplayMetric, TableKind};
use curvebook_engine::cmd::graph_presets::find_graph_preset;
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{ChangeGraphTypeState, GRAPH_TYPE_OPTIONS, GraphTypeOption, ThumbnailGlyphKind};
use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec};
use crate::egui_shell::{FrameInspectMeta, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;
use crate::theme::UiThemeMode;

use super::super::Tokens;
use super::super::tex_cache::TexCache;
use super::helpers::{ButtonEntry, GraphModalCtx, layout_elided, record_button, rgba_to_color32};
use super::state::{CachedPreviewScenePolys, GraphModalEguiState, GraphTypeFamily, GraphTypePreviewCache};

#[cfg(test)]
pub(super) const MAX_EAR_CLIP_VERTICES: usize = 512;

fn option_matches_selected(opt_id: &str, selected_id: &str) -> bool {
    opt_id == selected_id
        || (opt_id == "parts.donut" && matches!(selected_id, "parts.pie" | "parts.stacked_bar"))
        || (opt_id == "hist.bars" && matches!(selected_id, "hist.curve" | "hist.step"))
}

fn option_for_compatibility_hint(selected_id: &str) -> Option<GraphTypeOption> {
    let mapped = match selected_id {
        "diag.param_corr_heatmap" => "diag.heatmap",
        "diag.homoscedasticity" | "diag.actual_vs_predicted" | "diag.residual_vs_row" => "diag.residual",
        "diag.gap_statistic" => "diag.dendrogram",
        other => other,
    };
    GRAPH_TYPE_OPTIONS.iter().find(|o| option_matches_selected(o.id, mapped)).copied()
}

pub(super) fn render_change_graph_type_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.change_graph_type.clone();
    let mut dirty = false;

    // Family filter strip & Show All toggle.
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        for &fam in &GraphTypeFamily::ALL {
            let selected = fam == state.graph_type_family && !(fam == GraphTypeFamily::All && !state.graph_type_show_all);
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("graph_type.family.{}", fam.slug()),
                    label: fam.label(),
                    command_id: None,
                    selected,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                state.graph_type_family = fam;
                state.graph_type_show_all = fam == GraphTypeFamily::All;
            }
        }
        let show_all_lbl = tr(gctx.locale, "cgt.show_all");
        let show_all_tip = tr(gctx.locale, "tooltip.graph.cgt.show_all");
        if gctx.form(ui).modal_checkbox_with_tooltip(
            "graph_type.show_all",
            show_all_lbl,
            state.graph_type_show_all,
            &ControlEnablement::enabled(),
            show_all_tip,
        ) {
            state.graph_type_show_all = !state.graph_type_show_all;
            state.graph_type_family = if state.graph_type_show_all { GraphTypeFamily::All } else { GraphTypeFamily::Recommended };
        }
    });
    ui.add_space(6.0);

    // Build visible options cleanly from GRAPH_TYPE_OPTIONS.
    let base_options: Vec<&'static GraphTypeOption> = if state.graph_type_show_all || state.graph_type_family != GraphTypeFamily::Recommended {
        GRAPH_TYPE_OPTIONS.iter().filter(|opt| state.graph_type_family.matches(opt)).collect()
    } else {
        draft.recommended_options()
    };

    let cols = if gctx.body_w >= 640.0 {
        3
    } else if gctx.body_w >= 440.0 {
        2
    } else {
        1
    };
    let card_w = ((gctx.body_w - 8.0 * ((cols - 1) as f32)) / (cols as f32)).max(180.0);

    for row_chunk in base_options.chunks(cols) {
        ui.horizontal(|ui| {
            for &opt in row_chunk {
                let selected = option_matches_selected(opt.id, draft.selected_option_id.as_str());
                let compatible = draft.source_table_kind.is_none_or(|k| opt.compatible_tables.contains(&k));
                let resp = render_graph_type_card(ui, gctx, opt, card_w, selected, compatible);
                if resp.clicked() && !selected {
                    draft.select_option(opt.id);
                    dirty = true;
                }
            }
        });
        ui.add_space(3.0);
    }

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);

    let vis_clip = if gctx.meta.viewport_rect.is_positive() { ui.clip_rect().intersect(gctx.meta.viewport_rect) } else { ui.clip_rect() };
    let active_opt = option_for_compatibility_hint(draft.selected_option_id.as_str());
    let active_preset = find_graph_preset(draft.selected_option_id.as_str());
    let keeps_type = draft.initial_option_id.as_deref() == Some(draft.selected_option_id.as_str());
    // Keep summary visible on `col.before_after` to preserve the paired-column modal workflow contract.
    let show_summary = active_preset.is_some_and(|p| p.supports_summary_measure || p.id == "col.before_after");
    let show_error_bars = active_preset.is_some_and(|p| {
        let kind = p.resolve_kind(draft.initial_graph_kind.filter(|_| keeps_type), draft.source_table_kind);
        let arr = draft.initial_grouped_arrangement.filter(|_| keeps_type).or(p.grouped_arrangement);
        p.supports_error_bars_for(kind, arr)
    });
    if show_summary || show_error_bars {
        if ui.cursor().top() < vis_clip.bottom() {
            render_cgt_summary_and_error_bars(ui, gctx, &mut draft, &mut dirty, show_summary, show_error_bars);
        } else {
            ui.allocate_space(Vec2::new(gctx.body_w, if show_summary && show_error_bars { 56.0 } else { 28.0 }));
        }
        ui.add_space(6.0);
    }

    if draft.selected_option_id.starts_with("parts.") {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            ui.strong("Parts Style:");
            for (opt_id, lbl) in [("parts.donut", "Donut"), ("parts.pie", "Pie"), ("parts.stacked_bar", "Stacked Bar")] {
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("graph_type.style.{opt_id}"),
                        label: lbl,
                        command_id: None,
                        selected: draft.selected_option_id == opt_id,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.selected_option_id = opt_id.to_owned();
                    dirty = true;
                }
            }
        });
        ui.add_space(6.0);
    } else if matches!(draft.selected_option_id.as_str(), "hist.bars" | "hist.curve" | "hist.step") {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            ui.strong("Histogram Style:");
            for (opt_id, lbl) in [("hist.bars", "Bars"), ("hist.curve", "XY Curve"), ("hist.step", "Step Outline")] {
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("graph_type.style.{opt_id}"),
                        label: lbl,
                        command_id: None,
                        selected: draft.selected_option_id == opt_id,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.selected_option_id = opt_id.to_owned();
                    dirty = true;
                }
            }
        });
        ui.add_space(6.0);
    }

    let is_survival = draft.selected_option_id.starts_with("survival.");
    if is_survival {
        if ui.cursor().top() < vis_clip.bottom() {
            render_cgt_survival_options(ui, gctx, &mut draft, &mut dirty);
        } else {
            ui.allocate_space(Vec2::new(gctx.body_w, 56.0));
        }
        ui.add_space(6.0);
    }

    // Compatibility Hint Banner.
    let hint_text = build_compatibility_hint(draft.source_table_kind, draft.column_design_hint, active_opt.as_ref(), gctx.locale);
    if ui.cursor().top() < vis_clip.bottom() {
        egui::Frame::group(ui.style())
            .fill(gctx.tokens.panel_bg)
            .stroke(Stroke::new(1.0, gctx.tokens.border))
            .corner_radius(CornerRadius::same(4))
            .show(ui, |ui| {
                ui.set_max_width((gctx.body_w - 14.0).max(160.0));
                let lbl_resp = ui.add(egui::Label::new(egui::RichText::new(&hint_text).small()).wrap());
                if lbl_resp.rect.intersect(vis_clip).is_positive() {
                    gctx.form(ui).record_text(&lbl_resp, "graph_type.compatibility_hint", &hint_text);
                }
            });
    } else {
        ui.allocate_space(Vec2::new(gctx.body_w, 32.0));
    }

    ui.add_space(6.0);
    render_live_dataset_preview(ui, state, gctx, &draft);

    if dirty {
        gctx.intents.push(UiIntent::UpdateChangeGraphTypeState(Box::new(draft)));
    }
}

fn render_cgt_summary_and_error_bars(
    ui: &mut Ui,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut ChangeGraphTypeState,
    dirty: &mut bool,
    show_summary: bool,
    show_error_bars: bool,
) {
    if show_summary {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
                .strong_label_with_tooltip(tr(gctx.locale, "w5.graph_type.summary"), tr(gctx.locale, "tooltip.graph.cgt.summary"));
            for (slug, lbl, val, tip_key) in [
                ("mean", "Mean", SummaryMeasure::Mean, "tooltip.graph.cgt.sum_mean"),
                ("median", "Median", SummaryMeasure::Median, "tooltip.graph.cgt.sum_median"),
                ("geomean", "Geom. Mean", SummaryMeasure::GeometricMean, "tooltip.graph.cgt.sum_geomean"),
            ] {
                if FormCtx::modal(ui, gctx.tokens, gctx.meta)
                    .modal_button_with_tooltip(
                        ModalButtonSpec {
                            widget_id: &format!("graph_type.sum.{slug}"),
                            label: lbl,
                            command_id: None,
                            selected: draft.summary_measure == val,
                            enabled: true,
                            disabled_reason: None,
                            primary: false,
                            ranked: true,
                        },
                        tr(gctx.locale, tip_key),
                    )
                    .clicked()
                {
                    draft.summary_measure = val;
                    *dirty = true;
                }
            }
        });
    }
    if show_summary && show_error_bars {
        ui.add_space(4.0);
    }
    if show_error_bars {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
                .strong_label_with_tooltip(tr(gctx.locale, "w5.graph_type.error_bars"), tr(gctx.locale, "tooltip.graph.cgt.error_bars"));
            let active_eb = draft.effective_error_bar_metric();
            if FormCtx::modal(ui, gctx.tokens, gctx.meta)
                .modal_button_with_tooltip(
                    ModalButtonSpec {
                        widget_id: "graph_type.eb.none",
                        label: "None",
                        command_id: None,
                        selected: active_eb.is_none(),
                        enabled: true,
                        disabled_reason: None,
                        primary: false,
                        ranked: true,
                    },
                    "Do not display error bars on data series.",
                )
                .clicked()
            {
                draft.choose_error_bar(None);
                *dirty = true;
            }
            for (slug, lbl, metric, tip_key) in [
                ("sd", "SD", ErrorBarMetric::Sd, "tooltip.graph.cgt.eb_sd"),
                ("sem", "SEM", ErrorBarMetric::Sem, "tooltip.graph.cgt.eb_sem"),
                ("ci95", "95% CI", ErrorBarMetric::ConfidenceInterval95, "tooltip.graph.cgt.eb_ci95"),
                ("iqr", "IQR", ErrorBarMetric::InterquartileRange, "tooltip.graph.cgt.eb_iqr"),
                ("range", "Range", ErrorBarMetric::Range, "tooltip.graph.cgt.eb_range"),
            ] {
                if FormCtx::modal(ui, gctx.tokens, gctx.meta)
                    .modal_button_with_tooltip(
                        ModalButtonSpec {
                            widget_id: &format!("graph_type.eb.{slug}"),
                            label: lbl,
                            command_id: None,
                            selected: active_eb == Some(metric),
                            enabled: true,
                            disabled_reason: None,
                            primary: false,
                            ranked: true,
                        },
                        tr(gctx.locale, tip_key),
                    )
                    .clicked()
                {
                    draft.choose_error_bar(Some(metric));
                    *dirty = true;
                }
            }
        });
    }
}

fn render_cgt_survival_options(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, draft: &mut ChangeGraphTypeState, dirty: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .strong_label_with_tooltip("Survival Y:", tr(gctx.locale, "tooltip.graph.cgt.survival_y"));
        for (slug, lbl, metric) in [
            ("pct_survival", "% Survival", SurvivalDisplayMetric::PercentSurvival),
            ("pct_event", "% Event", SurvivalDisplayMetric::PercentCumulativeEvent),
            ("fraction", "Fraction", SurvivalDisplayMetric::FractionSurvival),
            ("fraction_event", "Event (frac)", SurvivalDisplayMetric::FractionCumulativeEvent),
        ] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("graph_type.survival.metric.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.survival_metric == metric,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.survival_metric = metric;
                *dirty = true;
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .strong_label_with_tooltip("Curve:", tr(gctx.locale, "tooltip.graph.cgt.survival_curve"));
        for (slug, lbl, stair) in [("staircase", "Staircase", true), ("point_to_point", "Point-to-point", false)] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("graph_type.survival.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.survival_staircase == stair,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.survival_staircase = stair;
                *dirty = true;
            }
        }
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip("Error:", tr(gctx.locale, "tooltip.graph.cgt.survival_error"));
        for (slug, lbl, err_opt) in
            [("none", "None", None), ("sem", "SEM", Some(ErrorBarMetric::Sem)), ("ci95", "95% CI", Some(ErrorBarMetric::ConfidenceInterval95))]
        {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("graph_type.survival.err.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.survival_error_display == err_opt,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.survival_error_display = err_opt;
                *dirty = true;
            }
        }
    });
}

fn build_compatibility_hint(
    src_kind: Option<TableKind>,
    design_hint: Option<ColumnDesignHint>,
    opt: Option<&GraphTypeOption>,
    locale: &str,
) -> String {
    if let Some(o) = opt
        && let Some(kind) = src_kind
        && !o.compatible_tables.contains(&kind)
    {
        let kind_label = match kind {
            TableKind::Xy => "XY",
            TableKind::Column => "Column",
            TableKind::Grouped => "Grouped",
            TableKind::Contingency => "Contingency",
            TableKind::Survival => "Survival",
            TableKind::PartsOfWhole => "Parts of Whole",
            TableKind::MultipleVariables => "Multiple Variables",
            TableKind::Nested => "Nested",
        };
        return format!("{} ({kind_label} -> {})", tr(locale, "cgt.hint.cross_table"), o.label);
    }
    if design_hint == Some(ColumnDesignHint::PairedRepeatedMeasures) {
        return tr(locale, "cgt.hint.paired").to_owned();
    }
    tr(locale, "cgt.hint.compatible").to_owned()
}

fn render_graph_type_card(
    ui: &mut Ui,
    gctx: &mut GraphModalCtx<'_>,
    opt: &GraphTypeOption,
    card_w: f32,
    selected: bool,
    compatible: bool,
) -> Response {
    let card_h = 46.0_f32;
    let vis_clip = if gctx.meta.viewport_rect.is_positive() { ui.clip_rect().intersect(gctx.meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + card_h <= vis_clip.top() {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
        return resp;
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    let fill_color = if selected {
        gctx.tokens.active_bg
    } else if resp.is_pointer_button_down_on() {
        gctx.tokens.pressed_bg
    } else if resp.hovered() {
        gctx.tokens.hover_bg
    } else {
        gctx.tokens.surface_bg
    };
    let stroke = if resp.has_focus() {
        Stroke::new(gctx.tokens.metrics.stroke_focus_pt, gctx.tokens.focus_ring)
    } else if selected {
        Stroke::new(gctx.tokens.metrics.stroke_thin_pt, gctx.tokens.accent)
    } else {
        Stroke::new(gctx.tokens.metrics.stroke_thin_pt, gctx.tokens.border)
    };
    ui.painter().rect(rect, CornerRadius::same(gctx.tokens.metrics.radius_md), fill_color, stroke, StrokeKind::Inside);

    let thumb_rect = Rect::from_min_size(rect.min + Vec2::new(7.0, 7.0), Vec2::new(32.0, 32.0));
    paint_graph_type_thumbnail(ui.painter(), thumb_rect, opt.thumbnail, gctx.tokens, true);

    let text_x = thumb_rect.right() + 7.0;
    let text_w = (rect.right() - text_x - 6.0).max(40.0);
    let small_pt = gctx.tokens.metrics.font_ui_small_pt;
    let (title_galley, elided) = layout_elided(ui.painter(), opt.label, text_w, gctx.tokens.text_primary, small_pt);
    ui.painter().galley(Pos2::new(text_x, rect.top() + 6.0), title_galley, gctx.tokens.text_primary);

    let tag = if compatible { opt.subtitle } else { "Cross-table format hint" };
    let (sub_galley, _) = layout_elided(ui.painter(), tag, text_w, gctx.tokens.text_muted, small_pt);
    ui.painter().galley(Pos2::new(text_x, rect.top() + 24.0), sub_galley, gctx.tokens.text_muted);

    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, opt.label));
    let resp = crate::egui_shell::ui_kit::show_tooltip_with_mode(
        &resp,
        gctx.tokens,
        crate::egui_shell::ui_kit::TooltipSpec::new(opt.label).with_summary(opt.subtitle),
        crate::egui_shell::ui_kit::TooltipMode::ModalAlwaysOpen,
    );
    if rect.intersect(vis_clip).is_positive() {
        gctx.form(ui).record_modal_entry(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new(&format!("graph_type.card.{}", opt.id), "option", opt.label)
                .value(Some(json!({ "selected": selected, "compatible": compatible })))
                .ellipsized(elided),
        );
    }
    resp
}

/// Resolve the canonical `GRAPH_TYPE_OPTIONS` preset ID currently represented by `gs`.
#[must_use]
pub(in crate::egui_shell) fn active_graph_type_option_id(gs: &GraphSheet) -> &'static str {
    crate::dialogs_canvas::active_graph_type_option_id(gs)
}

/// Paint a schematic two-colour graph-type thumbnail shared by the `Change Graph Type` dialog
/// and the inline toolbar gallery (`docs/design-language.md` §7, V6.7, V8.2).
pub(in crate::egui_shell) fn paint_graph_type_thumbnail(
    painter: &egui::Painter,
    rect: Rect,
    kind: ThumbnailGlyphKind,
    tokens: &Tokens,
    draw_frame: bool,
) {
    let inner = if draw_frame {
        painter.rect(rect, CornerRadius::same(4), tokens.panel_bg, Stroke::new(1.0, tokens.border), StrokeKind::Inside);
        rect.shrink(3.0)
    } else {
        rect.shrink(tokens.metrics.space_xxs)
    };
    let side = inner.width().min(inner.height()).max(1.0);
    let square = Rect::from_center_size(inner.center(), Vec2::splat(side));
    crate::egui_shell::icons::paint_thumbnail(painter, square, kind, tokens);
}

/// Resolve or compile the memoized live preview [`ChartScene`] on `state`, returning `(scene_opt, recompiled)`
/// so repeated hover/scroll repaints avoid per-frame `compile_graph` (`AUD-10-54`).
pub(super) fn get_or_compile_preview<'a>(
    state: &'a mut GraphModalEguiState,
    app: &UiApp,
    cgt: &ChangeGraphTypeState,
) -> (Option<&'a Result<ChartScene, String>>, bool) {
    let Some(gid) = cgt.graph_sheet_id.as_ref() else {
        state.graph_type_preview_cache = None;
        return (None, false);
    };
    let doc = app.document();
    let Some(gs) = doc.graph_sheet(gid) else {
        state.graph_type_preview_cache = None;
        return (None, false);
    };
    let undo_depth = app.session().undo_depth();
    let redo_depth = app.session().redo_depth();
    let sheet_counts = (doc.data_sheets.len(), doc.result_sheets.len(), doc.graph_sheets.len());

    let hit = state.graph_type_preview_cache.as_ref().is_some_and(|c| {
        c.graph_sheet_id == *gid
            && c.selected_option_id == cgt.selected_option_id
            && c.summary_measure == cgt.summary_measure
            && c.error_bar_metric == cgt.error_bar_metric
            && c.error_bar_choice == (cgt.error_bar_enabled, cgt.error_bar_chosen)
            && c.survival_metric == cgt.survival_metric
            && c.survival_staircase == cgt.survival_staircase
            && c.survival_error_display == cgt.survival_error_display
            && c.undo_depth == undo_depth
            && c.redo_depth == redo_depth
            && c.sheet_counts == sheet_counts
            && c.source_spec == gs.spec
    });

    if !hit {
        let mut temp: GraphSheet = gs.clone();
        let _ = cgt.apply_to_spec(&mut temp.spec);
        let compiled = app.session().with_file_hooks(|| compile_graph(&temp, doc)).map_err(|e| e.to_string());
        state.graph_type_preview_cache = Some(GraphTypePreviewCache {
            graph_sheet_id: gid.clone(),
            selected_option_id: cgt.selected_option_id.clone(),
            summary_measure: cgt.summary_measure,
            error_bar_metric: cgt.error_bar_metric,
            error_bar_choice: (cgt.error_bar_enabled, cgt.error_bar_chosen),
            survival_metric: cgt.survival_metric,
            survival_staircase: cgt.survival_staircase,
            survival_error_display: cgt.survival_error_display,
            source_spec: gs.spec.clone(),
            undo_depth,
            redo_depth,
            sheet_counts,
            compiled,
            mesh_cache: None,
        });
    }
    (state.graph_type_preview_cache.as_ref().map(|c| &c.compiled), !hit)
}

#[derive(Clone, PartialEq, Eq)]
struct CgtPreviewTexKey {
    graph_sheet_id: curvebook_doc::SheetId,
    selected_option_id: String,
    undo_depth: usize,
    redo_depth: usize,
    sheet_counts: (usize, usize, usize),
    paper_w_q: i32,
    paper_h_q: i32,
    width_px: u32,
    height_px: u32,
}

const MAX_CACHED_CGT_PREVIEW_TEXTURES: usize = 4;

pub(super) fn paint_cached_preview_scene(ui_painter: &egui::Painter, state: &mut GraphModalEguiState, paper: Rect) {
    // Fit the compiled scene's natural aspect ratio inside `paper` instead of stretching it to the
    // full banner width.
    let fitted = state
        .graph_type_preview_cache
        .as_ref()
        .and_then(|c| c.compiled.as_ref().ok())
        .filter(|s| s.width_pt.is_finite() && s.height_pt.is_finite() && s.width_pt > 0.0 && s.height_pt > 0.0)
        .map_or(paper, |scene| {
            #[allow(clippy::cast_possible_truncation)]
            let sw = scene.width_pt as f32;
            #[allow(clippy::cast_possible_truncation)]
            let sh = scene.height_pt as f32;
            let scale = (paper.width() / sw).min(paper.height() / sh).max(0.01);
            let draw_w = (sw * scale).min(paper.width()).max(1.0);
            let draw_h = (sh * scale).min(paper.height()).max(1.0);
            Rect::from_center_size(paper.center(), Vec2::new(draw_w, draw_h))
        });
    let paper_w_q = (fitted.width() * 2.0).round() as i32;
    let paper_h_q = (fitted.height() * 2.0).round() as i32;
    let ctx = ui_painter.ctx();
    let ppp = ctx.pixels_per_point().max(1.0);
    let width_px = ((fitted.width().max(1.0) * ppp).round() as u32).clamp_or_lo(16, 1024);
    let height_px = ((fitted.height().max(1.0) * ppp).round() as u32).clamp_or_lo(16, 1024);

    let cache_id = egui::Id::unique("cb_cgt_preview_raster_tex");
    let tex_key = state.graph_type_preview_cache.as_ref().map(|c| CgtPreviewTexKey {
        graph_sheet_id: c.graph_sheet_id.clone(),
        selected_option_id: c.selected_option_id.clone(),
        undo_depth: c.undo_depth,
        redo_depth: c.redo_depth,
        sheet_counts: c.sheet_counts,
        paper_w_q,
        paper_h_q,
        width_px,
        height_px,
    });

    crate::egui_shell::keep_alive_in_ctx(ctx, cache_id, move |c| {
        c.data_mut(|d| {
            d.remove_temp::<TexCache<CgtPreviewTexKey>>(cache_id);
        });
    });
    let ctx_tag = crate::egui_shell::tex_cache::context_tag(ctx);
    let mut cached_tex = tex_key.as_ref().and_then(|key| {
        ctx.data_mut(|d| d.get_temp_mut_or_insert_with(cache_id, || TexCache::new(MAX_CACHED_CGT_PREVIEW_TEXTURES)).get_with_tag(ctx_tag, key))
    });

    let needs_build = state.graph_type_preview_cache.as_ref().is_some_and(|c| {
        c.compiled.is_ok() && (cached_tex.is_none() || c.mesh_cache.as_ref().is_none_or(|m| m.paper_w_q != paper_w_q || m.paper_h_q != paper_h_q))
    });
    if needs_build
        && let Some(cache) = state.graph_type_preview_cache.as_mut()
        && let Ok(scene) = &cache.compiled
        && let Some(key) = tex_key
    {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let dpi = (72.0 * ppp).round().clamp_or_lo(72.0, 600.0) as u16;
        if let Ok(raster) = curvebook_render::render_scene(scene, curvebook_render::RenderTargetSpec { width_px, height_px, dpi }) {
            let size = [raster.width_px as usize, raster.height_px as usize];
            let color_img = if scene.background.is_none_or(|bg| bg.a == u8::MAX) {
                egui::ColorImage::from_rgba_premultiplied(size, &raster.rgba)
            } else {
                egui::ColorImage::from_rgba_unmultiplied(size, &raster.rgba)
            };
            let texture = ctx.load_texture("cb_cgt_preview_tex", color_img, egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| {
                d.get_temp_mut_or_insert_with(cache_id, || TexCache::new(MAX_CACHED_CGT_PREVIEW_TEXTURES)).insert_with_tag(
                    ctx_tag,
                    key,
                    texture.clone(),
                );
            });
            cached_tex = Some(texture);
        }
        cache.mesh_cache = Some(CachedPreviewScenePolys { paper_w_q, paper_h_q, primitives: Vec::new() });
        state.mesh_rebuild_count = state.mesh_rebuild_count.saturating_add(1);
    }

    let clipped = ui_painter.with_clip_rect(paper);
    if let Some(tex) = cached_tex {
        clipped.image(tex.id(), fitted, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), rgba_to_color32(Rgba8::WHITE));
    }
}

fn render_live_dataset_preview(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>, draft: &ChangeGraphTypeState) {
    ui.label(egui::RichText::new(tr(gctx.locale, "w5.graph_type.preview")).strong());
    ui.add_space(3.0);
    let preview_w = gctx.body_w;
    let preview_h = 140.0_f32;
    let vis_clip = if gctx.meta.viewport_rect.is_positive() { ui.clip_rect().intersect(gctx.meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + preview_h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(preview_w, preview_h));
        return;
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(preview_w, preview_h), Sense::hover());
    let paper_tokens = Tokens::for_mode(UiThemeMode::Light);
    let paper_fill = paper_tokens.surface_bg;
    let paper_muted_ink = paper_tokens.text_muted;
    ui.painter().rect(rect, CornerRadius::same(6), paper_fill, Stroke::new(1.0, gctx.tokens.border), StrokeKind::Inside);

    let has_primitives = {
        let (compiled, _) = get_or_compile_preview(state, gctx.app, draft);
        match compiled {
            Some(Ok(scene)) if !scene.primitives.is_empty() => Ok(true),
            Some(Ok(_)) => Ok(false),
            Some(Err(err)) => Err(err.clone()),
            None => Ok(false),
        }
    };
    match has_primitives {
        Ok(true) => {
            paint_cached_preview_scene(ui.painter(), state, rect.shrink(6.0));
        }
        Err(err) => {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, err, FontId::proportional(gctx.tokens.metrics.font_ui_small_pt), paper_muted_ink);
        }
        _ => {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr(gctx.locale, "cgt.preview.empty"),
                FontId::proportional(gctx.tokens.metrics.font_ui_small_pt),
                paper_muted_ink,
            );
        }
    }

    if rect.intersect(vis_clip).is_positive() {
        let preview_lbl = tr(gctx.locale, "w5.graph_type.preview").to_owned();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Image, true, preview_lbl.clone()));
        let preview_text = tr(gctx.locale, "w5.graph_type.preview");
        gctx.form(ui).record_modal_entry(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new("graph_type.preview_pane", "img", preview_text)
                .value(Some(json!({ "selected_option": draft.selected_option_id }))),
        );
    }
}

#[cfg(test)]
const QUAD_BEZIER_STEPS: usize = 8;
#[cfg(test)]
const CUBIC_BEZIER_STEPS: usize = 10;

/// Flatten a [`Path2D`] into screen-space polylines, subdividing quadratic and cubic Beziers
/// cleanly instead of jumping straight to endpoints (`AUD-10-54`).
#[cfg(test)]
pub(super) fn flatten_path_subpaths(path: &Path2D, map_pt: impl Fn(PointPt) -> Pos2) -> Vec<(Vec<Pos2>, bool)> {
    let mut subpaths: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut pts: Vec<Pos2> = Vec::new();
    let mut closed = false;
    let mut cur: Option<PointPt> = None;

    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if pts.len() >= 2 {
                    subpaths.push((std::mem::take(&mut pts), closed));
                } else {
                    pts.clear();
                }
                closed = false;
                pts.push(map_pt(p));
                cur = Some(p);
            }
            PathCmd::LineTo(p) => {
                pts.push(map_pt(p));
                cur = Some(p);
            }
            PathCmd::QuadTo { control, to } => {
                if let Some(p0) = cur {
                    for step in 1..=QUAD_BEZIER_STEPS {
                        let t = (step as f64) / (QUAD_BEZIER_STEPS as f64);
                        let u = 1.0 - t;
                        let x = u * u * p0.x + 2.0 * u * t * control.x + t * t * to.x;
                        let y = u * u * p0.y + 2.0 * u * t * control.y + t * t * to.y;
                        pts.push(map_pt(PointPt::new(x, y)));
                    }
                } else {
                    pts.push(map_pt(to));
                }
                cur = Some(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let Some(p0) = cur {
                    for step in 1..=CUBIC_BEZIER_STEPS {
                        let t = (step as f64) / (CUBIC_BEZIER_STEPS as f64);
                        let u = 1.0 - t;
                        let u2 = u * u;
                        let t2 = t * t;
                        let x = u2 * u * p0.x + 3.0 * u2 * t * c1.x + 3.0 * u * t2 * c2.x + t2 * t * to.x;
                        let y = u2 * u * p0.y + 3.0 * u2 * t * c1.y + 3.0 * u * t2 * c2.y + t2 * t * to.y;
                        pts.push(map_pt(PointPt::new(x, y)));
                    }
                } else {
                    pts.push(map_pt(to));
                }
                cur = Some(to);
            }
            PathCmd::Close => closed = true,
        }
    }
    if pts.len() >= 2 {
        subpaths.push((pts, closed));
    }
    subpaths
}

#[cfg(test)]
fn cross2(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

#[cfg(test)]
fn near_pos(a: Pos2, b: Pos2) -> bool {
    (a - b).length_sq() < 1e-6
}

#[cfg(test)]
fn point_in_oriented_triangle(p: Pos2, a: Pos2, b: Pos2, c: Pos2, orient: f32) -> bool {
    if near_pos(p, a) || near_pos(p, b) || near_pos(p, c) {
        return false;
    }
    let eps = -1e-4_f32;
    orient * cross2(a, b, p) >= eps && orient * cross2(b, c, p) >= eps && orient * cross2(c, a, p) >= eps
}

/// Triangulate a simple (possibly concave) 2D polygon using panic-free ear-clipping (`AUD-10-54`).
/// Returns vertex-index triples into `verts_out` (the cleaned deduplicated vertex list).
#[cfg(test)]
pub(super) fn triangulate_polygon_ear_clip(pts: &[Pos2]) -> (Vec<Pos2>, Vec<[u32; 3]>) {
    let mut verts: Vec<Pos2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        if verts.last().is_none_or(|&prev| !near_pos(prev, p)) {
            verts.push(p);
        }
    }
    while verts.len() >= 2 && verts.first().zip(verts.last()).is_some_and(|(&a, &b)| near_pos(a, b)) {
        verts.pop();
    }
    if verts.len() > MAX_EAR_CLIP_VERTICES {
        let total = verts.len();
        let mut decimated = Vec::with_capacity(MAX_EAR_CLIP_VERTICES);
        for i in 0..MAX_EAR_CLIP_VERTICES {
            let idx = i.saturating_mul(total) / MAX_EAR_CLIP_VERTICES;
            let p = verts[idx];
            if decimated.last().is_none_or(|&prev| !near_pos(prev, p)) {
                decimated.push(p);
            }
        }
        while decimated.len() >= 2 && decimated.first().zip(decimated.last()).is_some_and(|(&a, &b)| near_pos(a, b)) {
            decimated.pop();
        }
        verts = decimated;
    }
    if verts.len() < 3 || u32::try_from(verts.len()).is_err() {
        return (verts, Vec::new());
    }

    let mut signed_area2 = 0.0_f32;
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        signed_area2 += a.x * b.y - b.x * a.y;
    }
    if signed_area2.abs() < 1e-6 {
        return (verts, Vec::new());
    }
    let orient = if signed_area2 > 0.0 { 1.0_f32 } else { -1.0_f32 };

    let mut remaining: Vec<usize> = (0..verts.len()).collect();
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(verts.len().saturating_sub(2));
    let max_iters = verts.len().saturating_mul(verts.len()).saturating_add(16);

    for _ in 0..max_iters {
        if remaining.len() <= 3 {
            break;
        }
        let n = remaining.len();
        let mut clipped_pos: Option<usize> = None;
        for i in 0..n {
            let prev = remaining[(i + n - 1) % n];
            let curr = remaining[i];
            let next = remaining[(i + 1) % n];
            let (a, b, c) = (verts[prev], verts[curr], verts[next]);
            if orient * cross2(a, b, c) <= 1e-6 {
                continue;
            }
            let contains_other = remaining
                .iter()
                .copied()
                .any(|idx| idx != prev && idx != curr && idx != next && point_in_oriented_triangle(verts[idx], a, b, c, orient));
            if !contains_other {
                if let (Ok(i0), Ok(i1), Ok(i2)) = (u32::try_from(prev), u32::try_from(curr), u32::try_from(next)) {
                    tris.push([i0, i1, i2]);
                }
                clipped_pos = Some(i);
                break;
            }
        }
        if let Some(pos) = clipped_pos {
            let _ = remaining.try_remove(pos);
            continue;
        }
        // Fallback for collinear or near-degenerate edges: prune a collinear vertex safely.
        let collinear = (0..n).find(|&i| {
            let prev = remaining[(i + n - 1) % n];
            let curr = remaining[i];
            let next = remaining[(i + 1) % n];
            cross2(verts[prev], verts[curr], verts[next]).abs() <= 1e-5
        });
        if let Some(pos) = collinear {
            let _ = remaining.try_remove(pos);
        } else {
            break;
        }
    }

    if remaining.len() == 3
        && let (Ok(i0), Ok(i1), Ok(i2)) = (u32::try_from(remaining[0]), u32::try_from(remaining[1]), u32::try_from(remaining[2]))
    {
        tris.push([i0, i1, i2]);
    }
    (verts, tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb_1332_change_graph_type_preview_texture_cache_is_evicted_by_memory_gc() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};

        let mut doc = ProjectDocument::default();
        let xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
        let ds = DataSheet::new(SheetId::new("ds-1"), "Data 1", TableArchetype::Xy(xy))?;
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds)?;
        doc.data_sheets.push(ds);
        let compiled = compile_graph(&gs, &doc).map_err(|e| e.to_string());
        assert!(compiled.is_ok(), "compile_graph failed: {compiled:?}");

        let ctx = egui::Context::default();
        let cache_id = egui::Id::unique("cb_cgt_preview_raster_tex");
        let mut state = GraphModalEguiState {
            graph_type_preview_cache: Some(GraphTypePreviewCache {
                graph_sheet_id: gs.id,
                selected_option_id: String::from("xy_scatter"),
                summary_measure: SummaryMeasure::Mean,
                error_bar_metric: ErrorBarMetric::Sd,
                error_bar_choice: (true, false),
                survival_metric: Default::default(),
                survival_staircase: Default::default(),
                survival_error_display: Default::default(),
                source_spec: gs.spec,
                undo_depth: 0,
                redo_depth: 0,
                sheet_counts: (1, 0, 1),
                compiled,
                mesh_cache: None,
            }),
            ..Default::default()
        };

        let paper = Rect::from_min_size(Pos2::ZERO, Vec2::new(64.0, 64.0));
        let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_cached_preview_scene(ui.painter(), &mut state, paper);
        });
        out1.textures_delta.clear();
        assert!(
            ctx.data(|d| d.get_temp::<TexCache<CgtPreviewTexKey>>(cache_id)).is_some_and(|c| !c.is_empty()),
            "painting change-graph-type preview must populate TexCache"
        );

        // Two omitted frames trigger EguiMemoryGc eviction when the modal closes.
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        out2.textures_delta.clear();
        let mut out3 = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        out3.textures_delta.clear();
        assert!(
            ctx.data(|d| d.get_temp::<TexCache<CgtPreviewTexKey>>(cache_id)).is_none(),
            "EguiMemoryGc must evict cb_cgt_preview_raster_tex after the dialog stops rendering"
        );
        Ok(())
    }
}
