//! `Change Graph Type` modal body, graph-type option cards, thumbnail glyphs, and memoized live
//! dataset preview with Bezier subdivision and ear-clipping concave tessellation
//! (`gui-layout-spec.md` §8.11B).

use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, ScenePrimitive, compile_graph};
use curvebook_doc::{
    ColumnDesignHint, DiagnosticPlotKind, ErrorBarMetric, GraphKind, GraphSheet, GroupedArrangement, SummaryMeasure, SurvivalDisplayMetric, TableKind,
};
use curvebook_math::SafeClamp;
use egui::{Align2, CornerRadius, FontId, Mesh, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{ChangeGraphTypeState, GRAPH_TYPE_OPTIONS, GraphTypeOption, ThumbnailGlyphKind};
use crate::egui_shell::UiIntent;
use crate::i18n::tr;
use crate::theme::UiThemeMode;

use super::super::Tokens;
use super::helpers::{ButtonEntry, GraphModalCtx, layout_elided, record_button, rgba_to_color32};
use super::state::{CachedPreviewPrimitive, CachedPreviewScenePolys, GraphModalEguiState, GraphTypeFamily, GraphTypePreviewCache};

pub(super) const MAX_EAR_CLIP_VERTICES: usize = 512;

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
        let mut show_all = state.graph_type_show_all;
        let show_all_lbl = tr(gctx.locale, "cgt.show_all");
        let chk = ui.checkbox(&mut show_all, show_all_lbl);
        gctx.form(ui).record_checkbox(&chk, "graph_type.show_all", show_all_lbl, show_all);
        if chk.changed() {
            state.graph_type_show_all = show_all;
            state.graph_type_family = if show_all { GraphTypeFamily::All } else { GraphTypeFamily::Recommended };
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
                let selected = draft.selected_option_id == opt.id;
                let compatible = draft.source_table_kind.is_none_or(|k| opt.compatible_tables.contains(&k));
                let resp = render_graph_type_card(ui, gctx, opt, card_w, selected, compatible);
                if resp.clicked() {
                    draft.selected_option_id = opt.id.to_owned();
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
    let active_opt = GRAPH_TYPE_OPTIONS.iter().find(|o| o.id == draft.selected_option_id).copied();
    let supports_summary = active_opt.is_some_and(|o| matches!(o.graph_kind, GraphKind::Column | GraphKind::Grouped | GraphKind::Xy));
    if supports_summary {
        if ui.cursor().top() < vis_clip.bottom() {
            render_cgt_summary_and_error_bars(ui, gctx, &mut draft, &mut dirty);
        } else {
            ui.allocate_space(Vec2::new(gctx.body_w, 56.0));
        }
        ui.add_space(6.0);
    }

    let is_survival = draft.selected_option_id.starts_with("survival.") || draft.source_table_kind == Some(TableKind::Survival);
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

fn render_cgt_summary_and_error_bars(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, draft: &mut ChangeGraphTypeState, dirty: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(egui::RichText::new(tr(gctx.locale, "w5.graph_type.summary")).strong());
        for (slug, lbl, val) in [
            ("mean", "Mean", SummaryMeasure::Mean),
            ("median", "Median", SummaryMeasure::Median),
            ("geomean", "Geom. Mean", SummaryMeasure::GeometricMean),
        ] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("graph_type.sum.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.summary_measure == val,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.summary_measure = val;
                *dirty = true;
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(egui::RichText::new(tr(gctx.locale, "w5.graph_type.error_bars")).strong());
        for (slug, lbl, metric) in [
            ("sd", "SD", ErrorBarMetric::Sd),
            ("sem", "SEM", ErrorBarMetric::Sem),
            ("ci95", "95% CI", ErrorBarMetric::ConfidenceInterval95),
            ("iqr", "IQR", ErrorBarMetric::InterquartileRange),
            ("range", "Range", ErrorBarMetric::Range),
        ] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("graph_type.eb.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.error_bar_metric == metric,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.error_bar_metric = metric;
                *dirty = true;
            }
        }
    });
}

fn render_cgt_survival_options(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, draft: &mut ChangeGraphTypeState, dirty: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(egui::RichText::new("Survival Y:").strong());
        for (slug, lbl, metric) in [
            ("pct_survival", "% Survival", SurvivalDisplayMetric::PercentSurvival),
            ("pct_event", "% Event", SurvivalDisplayMetric::PercentCumulativeEvent),
            ("fraction", "Fraction", SurvivalDisplayMetric::FractionSurvival),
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
        ui.label(egui::RichText::new("Curve:").strong());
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
        ui.label("Error:");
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
        return format!("{} ({:?} -> {})", tr(locale, "cgt.hint.cross_table"), kind, o.label);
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
    let stroke_color = if selected { gctx.tokens.accent } else { gctx.tokens.border };
    let fill_color = if selected {
        gctx.tokens.active_bg
    } else if resp.hovered() {
        gctx.tokens.panel_bg
    } else {
        gctx.tokens.surface_bg
    };
    ui.painter().rect(rect, CornerRadius::same(6), fill_color, Stroke::new(if selected { 1.5 } else { 1.0 }, stroke_color), StrokeKind::Inside);

    let thumb_rect = Rect::from_min_size(rect.min + Vec2::new(7.0, 7.0), Vec2::new(32.0, 32.0));
    paint_graph_type_thumbnail(ui.painter(), thumb_rect, opt.thumbnail, gctx.tokens, true);

    let text_x = thumb_rect.right() + 7.0;
    let text_w = (rect.right() - text_x - 6.0).max(40.0);
    let (title_galley, elided) = layout_elided(ui.painter(), opt.label, text_w, gctx.tokens.text_primary, 11.5);
    ui.painter().galley(Pos2::new(text_x, rect.top() + 6.0), title_galley, gctx.tokens.text_primary);

    let tag = if compatible { opt.subtitle } else { "Cross-table format hint" };
    let (sub_galley, _) = layout_elided(ui.painter(), tag, text_w, gctx.tokens.text_muted, 10.0);
    ui.painter().galley(Pos2::new(text_x, rect.top() + 24.0), sub_galley, gctx.tokens.text_muted);

    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, opt.label));
    if elided || resp.hovered() {
        resp.clone().on_hover_text(format!("{}\n{}", opt.label, opt.subtitle));
    }
    if rect.intersect(vis_clip).is_positive() {
        gctx.form(ui).record_modal_ellipsized(
            &resp,
            &format!("graph_type.card.{}", opt.id),
            "option",
            opt.label,
            None,
            Some(json!({ "selected": selected, "compatible": compatible })),
            true,
            None,
            elided,
        );
    }
    resp
}

/// Resolve the canonical `GRAPH_TYPE_OPTIONS` preset ID currently represented by `gs`.
#[must_use]
pub(in crate::egui_shell) fn active_graph_type_option_id(gs: &GraphSheet) -> &'static str {
    let first_gdo = gs.spec.series.first().map(|s| &s.gdo);
    match gs.spec.kind {
        GraphKind::Xy => match first_gdo {
            Some(curvebook_doc::GraphicalDataObject::ScatterAndLine { line: Some(_), .. }) => "xy.scatter_line",
            _ => "xy.scatter",
        },
        GraphKind::Column => match first_gdo {
            Some(curvebook_doc::GraphicalDataObject::BeforeAfterLines { .. }) => "col.before_after",
            Some(curvebook_doc::GraphicalDataObject::BoxAndWhisker { .. }) => "col.box_whisker",
            Some(curvebook_doc::GraphicalDataObject::Violin { half_violin_with_points: true, .. }) => "col.raincloud",
            Some(curvebook_doc::GraphicalDataObject::Violin { half_violin_with_points: false, .. }) => "col.violin",
            Some(curvebook_doc::GraphicalDataObject::AlignedDotPlot { .. }) => "col.aligned_dot",
            _ => "col.bar_replicates",
        },
        GraphKind::Histogram => {
            if gs.spec.histogram.cumulative {
                "hist.cumulative"
            } else {
                "hist.bars"
            }
        }
        GraphKind::Grouped => match gs.spec.grouped_arrangement {
            GroupedArrangement::Stacked => "grouped.stacked",
            GroupedArrangement::Superimposed => "grouped.superimposed",
            _ => "grouped.interleaved",
        },
        GraphKind::Contingency => match gs.spec.grouped_arrangement {
            GroupedArrangement::Stacked => "grouped.stacked",
            _ => "grouped.interleaved",
        },
        GraphKind::Survival => "survival.km",
        GraphKind::PartsOfWhole => "parts.donut",
        GraphKind::MultipleVariables => "mv.bubble",
        GraphKind::Diagnostic(diag) => match diag {
            DiagnosticPlotKind::Heatmap | DiagnosticPlotKind::ParameterCorrelationHeatmap => "diag.heatmap",
            DiagnosticPlotKind::Volcano => "diag.volcano",
            DiagnosticPlotKind::BlandAltman => "diag.bland_altman",
            DiagnosticPlotKind::RocCurve => "diag.roc",
            DiagnosticPlotKind::ForestPlot => "diag.forest",
            DiagnosticPlotKind::ResidualPlot
            | DiagnosticPlotKind::HomoscedasticityPlot
            | DiagnosticPlotKind::ActualVsPredictedPlot
            | DiagnosticPlotKind::ResidualVsRowPlot => "diag.residual",
            DiagnosticPlotKind::NormalQqPlot => "diag.normal_qq",
            DiagnosticPlotKind::LognormalQqPlot => "diag.lognormal_qq",
            DiagnosticPlotKind::Dendrogram | DiagnosticPlotKind::GapStatisticPlot => "diag.dendrogram",
            DiagnosticPlotKind::PcaBiplot => "diag.pca_biplot",
            DiagnosticPlotKind::EstimationPlot => "diag.estimation_plot",
        },
    }
}

/// Paint a schematic graph-type thumbnail shared by the `Change Graph Type` dialog and the inline gallery.
pub(in crate::egui_shell) fn paint_graph_type_thumbnail(
    painter: &egui::Painter,
    rect: Rect,
    kind: ThumbnailGlyphKind,
    tokens: &Tokens,
    draw_frame: bool,
) {
    let inner = if draw_frame {
        painter.rect(rect, CornerRadius::same(4), tokens.panel_bg, Stroke::new(1.0, tokens.border), StrokeKind::Inside);
        rect.shrink(5.0)
    } else {
        rect.shrink(tokens.metrics.space_xxs)
    };
    let c0 = tokens.accent;
    let c1 = tokens.text_primary;
    let st = Stroke::new(1.5, c0);
    let axis_st = Stroke::new(1.0, tokens.text_muted);
    painter.line_segment([Pos2::new(inner.left(), inner.top()), Pos2::new(inner.left(), inner.bottom())], axis_st);
    painter.line_segment([Pos2::new(inner.left(), inner.bottom()), Pos2::new(inner.right(), inner.bottom())], axis_st);

    match kind {
        ThumbnailGlyphKind::Scatter | ThumbnailGlyphKind::Volcano | ThumbnailGlyphKind::BlandAltman | ThumbnailGlyphKind::ResidualPlot => {
            for (fx, fy) in [(0.25, 0.72), (0.45, 0.45), (0.65, 0.58), (0.82, 0.25)] {
                painter.circle_filled(lerp_rect(inner, fx, fy), 2.3, c0);
            }
        }
        ThumbnailGlyphKind::ScatterLine | ThumbnailGlyphKind::RocCurve | ThumbnailGlyphKind::NormalQqPlot => {
            let pts = [lerp_rect(inner, 0.15, 0.8), lerp_rect(inner, 0.4, 0.55), lerp_rect(inner, 0.65, 0.35), lerp_rect(inner, 0.9, 0.18)];
            painter.add(egui::Shape::line(pts.to_vec(), st));
            for p in pts {
                painter.circle_filled(p, 2.0, c1);
            }
        }
        ThumbnailGlyphKind::LognormalQqPlot => {
            painter.line_segment([lerp_rect(inner, 0.12, 0.86), lerp_rect(inner, 0.9, 0.16)], Stroke::new(1.0, tokens.text_muted));
            let pts = [lerp_rect(inner, 0.18, 0.82), lerp_rect(inner, 0.45, 0.66), lerp_rect(inner, 0.72, 0.44), lerp_rect(inner, 0.9, 0.16)];
            painter.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.5, tokens.role_fx)));
            for p in pts {
                painter.circle_filled(p, 2.1, c0);
            }
        }
        ThumbnailGlyphKind::BarReplicates | ThumbnailGlyphKind::GroupedInterleaved | ThumbnailGlyphKind::StackedBar => {
            for (idx, h) in [0.45, 0.75, 0.6].iter().enumerate() {
                let x = inner.left() + 4.0 + (idx as f32) * (inner.width() / 3.2);
                let top = inner.bottom() - inner.height() * *h;
                painter.rect_filled(Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + 6.0, inner.bottom())), CornerRadius::ZERO, c0);
            }
        }
        ThumbnailGlyphKind::BeforeAfter => {
            for (y0, y1) in [(0.7, 0.3), (0.5, 0.2), (0.8, 0.55)] {
                let p0 = lerp_rect(inner, 0.25, y0);
                let p1 = lerp_rect(inner, 0.75, y1);
                painter.line_segment([p0, p1], st);
                painter.circle_filled(p0, 2.0, c1);
                painter.circle_filled(p1, 2.0, c0);
            }
        }
        ThumbnailGlyphKind::BoxWhisker | ThumbnailGlyphKind::ForestPlot => {
            for (fx, top, bot) in [(0.35, 0.35, 0.65), (0.7, 0.2, 0.55)] {
                let cx = inner.left() + inner.width() * fx;
                painter.line_segment([Pos2::new(cx, inner.top() + 3.0), Pos2::new(cx, inner.bottom() - 3.0)], Stroke::new(1.0, c1));
                painter.rect(
                    Rect::from_min_max(
                        Pos2::new(cx - 4.0, inner.top() + inner.height() * top),
                        Pos2::new(cx + 4.0, inner.top() + inner.height() * bot),
                    ),
                    CornerRadius::ZERO,
                    tokens.active_bg,
                    st,
                    StrokeKind::Inside,
                );
            }
        }
        ThumbnailGlyphKind::Violin | ThumbnailGlyphKind::AlignedDot => {
            let pts = [lerp_rect(inner, 0.5, 0.15), lerp_rect(inner, 0.75, 0.45), lerp_rect(inner, 0.5, 0.85), lerp_rect(inner, 0.25, 0.45)];
            painter.add(egui::Shape::convex_polygon(pts.to_vec(), tokens.active_bg, st));
        }
        ThumbnailGlyphKind::KaplanMeier => {
            let pts = [
                lerp_rect(inner, 0.1, 0.2),
                lerp_rect(inner, 0.4, 0.2),
                lerp_rect(inner, 0.4, 0.5),
                lerp_rect(inner, 0.75, 0.5),
                lerp_rect(inner, 0.75, 0.8),
                lerp_rect(inner, 0.95, 0.8),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), st));
        }
        ThumbnailGlyphKind::Donut => {
            let c = inner.center();
            let r = inner.width().min(inner.height()) * 0.42;
            painter.circle_stroke(c, r, Stroke::new(4.0, c0));
        }
        ThumbnailGlyphKind::BubbleScatter => {
            painter.circle_filled(lerp_rect(inner, 0.3, 0.6), 4.0, c0);
            painter.circle_filled(lerp_rect(inner, 0.65, 0.35), 6.0, tokens.active_bg);
            painter.circle_stroke(lerp_rect(inner, 0.65, 0.35), 6.0, st);
        }
        ThumbnailGlyphKind::Heatmap => {
            let cw = inner.width() / 3.0;
            let ch = inner.height() / 3.0;
            for r in 0..3 {
                for c in 0..3 {
                    let idx = (r * 3 + c) as f32;
                    let t = (idx / 8.0).clamp_or_lo(0.0, 1.0);
                    let cell_col = tokens.panel_bg.lerp_to_gamma(tokens.accent_strong, t * 0.85 + 0.15);
                    let cell =
                        Rect::from_min_size(Pos2::new(inner.left() + (c as f32) * cw, inner.top() + (r as f32) * ch), Vec2::new(cw - 1.0, ch - 1.0));
                    painter.rect_filled(cell, CornerRadius::ZERO, cell_col);
                }
            }
        }
        ThumbnailGlyphKind::Histogram => {
            let heights = [0.25_f32, 0.55, 0.88, 0.62, 0.30];
            let bw = (inner.width() - 4.0) / (heights.len() as f32);
            for (idx, h) in heights.iter().enumerate() {
                let x0 = inner.left() + 2.0 + (idx as f32) * bw;
                let top = inner.bottom() - inner.height() * *h;
                let bar = Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + bw, inner.bottom()));
                painter.rect(bar, CornerRadius::ZERO, c0.gamma_multiply(0.75), Stroke::new(1.0, c1), StrokeKind::Inside);
            }
        }
        ThumbnailGlyphKind::Dendrogram => {
            let p_l1 = lerp_rect(inner, 0.20, 0.90);
            let p_l2 = lerp_rect(inner, 0.42, 0.90);
            let p_l3 = lerp_rect(inner, 0.64, 0.90);
            let p_l4 = lerp_rect(inner, 0.86, 0.90);
            let y1 = lerp_rect(inner, 0.0, 0.62).y;
            let y2 = lerp_rect(inner, 0.0, 0.48).y;
            let y3 = lerp_rect(inner, 0.0, 0.22).y;
            painter.line_segment([p_l1, Pos2::new(p_l1.x, y1)], st);
            painter.line_segment([p_l2, Pos2::new(p_l2.x, y1)], st);
            painter.line_segment([Pos2::new(p_l1.x, y1), Pos2::new(p_l2.x, y1)], st);
            painter.line_segment([p_l3, Pos2::new(p_l3.x, y2)], st);
            painter.line_segment([p_l4, Pos2::new(p_l4.x, y2)], st);
            painter.line_segment([Pos2::new(p_l3.x, y2), Pos2::new(p_l4.x, y2)], st);
            let m12 = 0.5 * (p_l1.x + p_l2.x);
            let m34 = 0.5 * (p_l3.x + p_l4.x);
            painter.line_segment([Pos2::new(m12, y1), Pos2::new(m12, y3)], st);
            painter.line_segment([Pos2::new(m34, y2), Pos2::new(m34, y3)], st);
            painter.line_segment([Pos2::new(m12, y3), Pos2::new(m34, y3)], st);
        }
        ThumbnailGlyphKind::PcaBiplot => {
            let c = inner.center();
            painter.line_segment([Pos2::new(inner.left(), c.y), Pos2::new(inner.right(), c.y)], Stroke::new(0.8, tokens.text_muted));
            painter.line_segment([Pos2::new(c.x, inner.top()), Pos2::new(c.x, inner.bottom())], Stroke::new(0.8, tokens.text_muted));
            for (fx, fy) in [(0.25, 0.35), (0.34, 0.68), (0.72, 0.28), (0.78, 0.64)] {
                painter.circle_filled(lerp_rect(inner, fx, fy), 2.1, c0);
            }
            let arrow_st = Stroke::new(1.5, c1);
            for (fx, fy) in [(0.84, 0.22), (0.22, 0.26), (0.75, 0.78)] {
                painter.line_segment([c, lerp_rect(inner, fx, fy)], arrow_st);
            }
        }
        ThumbnailGlyphKind::EstimationPlot => {
            // Left raw clusters (Group A & B)
            for (fx, fy) in [(0.18, 0.72), (0.24, 0.62), (0.21, 0.54)] {
                painter.circle_filled(lerp_rect(inner, fx, fy), 1.8, c1);
            }
            for (fx, fy) in [(0.45, 0.42), (0.51, 0.30), (0.48, 0.22)] {
                painter.circle_filled(lerp_rect(inner, fx, fy), 1.8, c0);
            }
            // Alignment reference lines to right floating difference axis
            let ref_st = Stroke::new(0.8, tokens.text_muted);
            painter.line_segment([lerp_rect(inner, 0.22, 0.62), lerp_rect(inner, 0.88, 0.62)], ref_st);
            painter.line_segment([lerp_rect(inner, 0.48, 0.31), lerp_rect(inner, 0.88, 0.31)], ref_st);
            // Floating difference spine + effect estimate dot & CI bar
            painter.line_segment([lerp_rect(inner, 0.88, 0.16), lerp_rect(inner, 0.88, 0.74)], axis_st);
            painter.line_segment([lerp_rect(inner, 0.76, 0.18), lerp_rect(inner, 0.76, 0.44)], Stroke::new(1.5, c1));
            painter.circle_filled(lerp_rect(inner, 0.76, 0.31), 2.5, c1);
        }
    }
}

fn lerp_rect(rect: Rect, fx: f32, fy: f32) -> Pos2 {
    Pos2::new(rect.left() + rect.width() * fx, rect.top() + rect.height() * fy)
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
        let compiled = compile_graph(&temp, doc).map_err(|e| e.to_string());
        state.graph_type_preview_cache = Some(GraphTypePreviewCache {
            graph_sheet_id: gid.clone(),
            selected_option_id: cgt.selected_option_id.clone(),
            summary_measure: cgt.summary_measure,
            error_bar_metric: cgt.error_bar_metric,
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

pub(super) fn paint_cached_preview_scene(ui_painter: &egui::Painter, state: &mut GraphModalEguiState, paper: Rect) {
    let paper_w_q = (paper.width() * 2.0).round() as i32;
    let paper_h_q = (paper.height() * 2.0).round() as i32;
    let needs_build = state
        .graph_type_preview_cache
        .as_ref()
        .is_some_and(|c| c.compiled.is_ok() && c.mesh_cache.as_ref().is_none_or(|m| m.paper_w_q != paper_w_q || m.paper_h_q != paper_h_q));
    if needs_build
        && let Some(cache) = state.graph_type_preview_cache.as_mut()
        && let Ok(scene) = &cache.compiled
    {
        let built = build_cached_preview_polys(scene, paper.size(), paper_w_q, paper_h_q);
        cache.mesh_cache = Some(built);
        state.mesh_rebuild_count = state.mesh_rebuild_count.saturating_add(1);
    }

    let clipped = ui_painter.with_clip_rect(paper);
    let offset = paper.min.to_vec2();
    if let Some(cache) = state.graph_type_preview_cache.as_ref()
        && let Some(polys) = cache.mesh_cache.as_ref()
    {
        for prim in &polys.primitives {
            if let Some(mesh) = &prim.local_fill_mesh {
                let mut translated = mesh.clone();
                for v in &mut translated.vertices {
                    v.pos += offset;
                }
                clipped.add(egui::Shape::mesh(translated));
            }
            if let Some((pts, closed, stroke)) = &prim.local_stroke {
                let translated_pts: Vec<Pos2> = pts.iter().map(|&p| p + offset).collect();
                if *closed {
                    clipped.add(egui::Shape::closed_line(translated_pts, *stroke));
                } else {
                    clipped.add(egui::Shape::line(translated_pts, *stroke));
                }
            }
        }
    }
}

fn render_live_dataset_preview(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>, draft: &ChangeGraphTypeState) {
    ui.label(egui::RichText::new(tr(gctx.locale, "w5.graph_type.preview")).strong());
    ui.add_space(3.0);
    let preview_w = gctx.body_w;
    let preview_h = 96.0_f32;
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
        gctx.form(ui).record_modal_full(
            &resp,
            "graph_type.preview_pane",
            "img",
            preview_text,
            None,
            Some(json!({ "selected_option": draft.selected_option_id })),
            true,
            None,
        );
    }
}

const QUAD_BEZIER_STEPS: usize = 8;
const CUBIC_BEZIER_STEPS: usize = 10;

/// Flatten a [`Path2D`] into screen-space polylines, subdividing quadratic and cubic Beziers
/// cleanly instead of jumping straight to endpoints (`AUD-10-54`).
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

fn cross2(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn near_pos(a: Pos2, b: Pos2) -> bool {
    (a - b).length_sq() < 1e-6
}

fn point_in_oriented_triangle(p: Pos2, a: Pos2, b: Pos2, c: Pos2, orient: f32) -> bool {
    if near_pos(p, a) || near_pos(p, b) || near_pos(p, c) {
        return false;
    }
    let eps = -1e-4_f32;
    orient * cross2(a, b, p) >= eps && orient * cross2(b, c, p) >= eps && orient * cross2(c, a, p) >= eps
}

/// Triangulate a simple (possibly concave) 2D polygon using panic-free ear-clipping (`AUD-10-54`).
/// Returns vertex-index triples into `verts_out` (the cleaned deduplicated vertex list).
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
            remaining.remove(pos);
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
            remaining.remove(pos);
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

fn build_cached_preview_polys(scene: &ChartScene, paper_size: Vec2, paper_w_q: i32, paper_h_q: i32) -> CachedPreviewScenePolys {
    let sx = paper_size.x.max(1.0) / (scene.width_pt.max(1.0) as f32);
    let sy = paper_size.y.max(1.0) / (scene.height_pt.max(1.0) as f32);
    let map_pt = |pt: PointPt| Pos2::new((pt.x as f32) * sx, (pt.y as f32) * sy);
    let mut primitives = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill, stroke, .. } = prim {
            for (pts, closed) in flatten_path_subpaths(path, map_pt) {
                if pts.len() < 2 {
                    continue;
                }
                let local_fill_mesh = if closed && let Some(f) = fill.as_ref() {
                    let color = rgba_to_color32(f.color);
                    let (verts, tris) = triangulate_polygon_ear_clip(&pts);
                    if tris.is_empty() {
                        None
                    } else {
                        let mut mesh = Mesh::default();
                        mesh.vertices.reserve(verts.len());
                        for pos in verts {
                            mesh.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color });
                        }
                        mesh.indices.reserve(tris.len().saturating_mul(3));
                        for [i0, i1, i2] in tris {
                            mesh.indices.extend_from_slice(&[i0, i1, i2]);
                        }
                        Some(mesh)
                    }
                } else {
                    None
                };
                let local_stroke =
                    stroke.as_ref().map(|s| (pts, closed, Stroke::new(((s.width_pt as f32) * sx).max(0.75), rgba_to_color32(s.color))));
                if local_fill_mesh.is_some() || local_stroke.is_some() {
                    primitives.push(CachedPreviewPrimitive { local_fill_mesh, local_stroke });
                }
            }
        }
    }
    CachedPreviewScenePolys { paper_w_q, paper_h_q, primitives }
}
