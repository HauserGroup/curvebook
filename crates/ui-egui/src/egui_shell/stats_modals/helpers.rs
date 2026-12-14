//! Shared modal chrome, action button, live formula bar, TeX equation preview, role badge, and picker helpers.

use curvebook_doc::{
    AnalysisKind, ContingencyMethod, DataSheet, MixedModelDfMethod, MultiplicityMethod, ProjectDocument, ResidualCovariance, SheetId, VariableRole,
};
use curvebook_math::SafeClamp;
use curvebook_text::{EquationSegment, SpanScript, SpanSlope, SpanWeight, parse_equation_segments};
use egui::{Color32, Context, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, SegmentItem, edit_analysis_draft};
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::stat_anova_modal::{ClippedTextSpec, column_titles_for_draft, render_clipped_text};
use crate::egui_shell::ui_kit::{ButtonRole, ButtonSpec, ButtonWidth, ModalScrollMode, ModalShellSpec, button, record_widget, show_modal_shell};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

/// Shared modal chrome configuration for Wave 4 native `egui` dialogs (`R15.4`).
pub(in crate::egui_shell) struct Wave4ModalShell<'a> {
    pub(in crate::egui_shell) widget_id: &'a str,
    pub(in crate::egui_shell) title: &'a str,
    pub(in crate::egui_shell) subtitle_or_banner: Option<&'a str>,
    pub(in crate::egui_shell) banner_widget_id: &'a str,
    pub(in crate::egui_shell) max_width_pt: f32,
    pub(in crate::egui_shell) max_height_pt: f32,
    pub(in crate::egui_shell) use_body_scroll: bool,
    pub(in crate::egui_shell) footer_reserve_pt: f32,
}

/// Host context passed to [`show_wave4_modal`].
pub(in crate::egui_shell) struct Wave4ModalHost<'a, S> {
    pub(in crate::egui_shell) ctx: &'a Context,
    pub(in crate::egui_shell) tokens: &'a Tokens,
    pub(in crate::egui_shell) meta: &'a mut FrameInspectMeta,
    pub(in crate::egui_shell) intents: &'a mut PendingUiIntents,
    pub(in crate::egui_shell) state: &'a mut S,
}

/// Render a centered, responsive Wave 4 `egui::Modal` shell with pinned header/footer,
/// `VisibleWhenNeeded` vertical scrollbar gutter (zero `Role::ScrollBar` overlap),
/// `ZLayer::ModalBackdrop` capture, and `FrameInspectMeta` registration.
pub(in crate::egui_shell) fn show_wave4_modal<S, H, B, F>(
    host: Wave4ModalHost<'_, S>,
    cfg: Wave4ModalShell<'_>,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> ModalCaptureReport
where
    H: FnOnce(&mut Ui, &mut S, &mut FrameInspectMeta, &mut PendingUiIntents),
    B: FnOnce(&mut Ui, &mut S, f32, f32, &mut FrameInspectMeta, &mut PendingUiIntents),
    F: FnOnce(&mut Ui, &mut S, &mut FrameInspectMeta, &mut PendingUiIntents),
{
    let Wave4ModalHost { ctx, tokens, meta, intents, state } = host;
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 24.0).clamp_or_lo(280.0, cfg.max_width_pt);
    let modal_h = (screen.height() - 24.0).clamp_or_lo(240.0, cfg.max_height_pt);
    let inner_w = (modal_w - 24.0).max(240.0);
    let inner_h = (modal_h - 24.0).max(180.0);
    let footer_h = cfg.footer_reserve_pt.max(36.0);

    let mut spec = ModalShellSpec::new(Id::unique(("wave4_modal", cfg.widget_id)), cfg.widget_id, cfg.title);
    spec.scroll_id_salt = Some(Id::unique(("wave4_body_scroll", cfg.widget_id)));
    spec.min_size = Vec2::new(inner_w, inner_h);
    spec.max_size = Vec2::new(inner_w, inner_h);
    spec.constrain_to_screen = true;
    spec.show_close_x = true;
    spec.banner = cfg.subtitle_or_banner;
    spec.banner_widget_id = cfg.banner_widget_id;
    spec.scroll_mode = if cfg.use_body_scroll {
        ModalScrollMode::Vertical { drag_scroll: false, gutter_pt: 18.0, always_visible: false }
    } else {
        ModalScrollMode::None
    };
    spec.fill_scroll_height = true;
    spec.use_window_frame = true;
    spec.footer_reserve_pt = footer_h;
    spec.footer_separator = true;
    spec.post_header_space = 4.0;

    let mut shared = (state, intents);
    let out = show_modal_shell(
        ctx,
        tokens,
        meta,
        spec,
        &mut shared,
        |ui, meta, (state, intents)| header_extra(ui, state, meta, intents),
        |ui, w, h, meta, (state, intents)| body_fn(ui, state, w, h, meta, intents),
        |ui, meta, (state, intents)| {
            ui.allocate_ui(Vec2::new(inner_w, (footer_h - 6.0).max(28.0)), |ui| {
                footer_fn(ui, state, meta, intents);
            });
        },
    );
    if out.close_x_clicked {
        shared.1.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }
    out.capture
}

/// Configuration for [`render_modal_action_button`].
pub(in crate::egui_shell) struct ModalActionButtonSpec<'a> {
    pub(in crate::egui_shell) widget_id: &'a str,
    pub(in crate::egui_shell) label: &'a str,
    pub(in crate::egui_shell) primary: bool,
    pub(in crate::egui_shell) selected: bool,
    pub(in crate::egui_shell) enablement: &'a ControlEnablement,
}

/// Shared modal button renderer supporting primary styling, truncation tooltips, and disabled reasons.
pub(in crate::egui_shell) fn render_modal_action_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: ModalActionButtonSpec<'_>,
) -> bool {
    let min_w: f32 = if spec.primary { 92.0 } else { 66.0 };
    let max_w = (ui.available_width() - 4.0).max(48.0);
    let role = if spec.primary {
        ButtonRole::Primary
    } else if spec.selected {
        ButtonRole::Toggle
    } else {
        ButtonRole::Secondary
    };
    let (_, clicked) = button(
        ui,
        tokens,
        Some(meta),
        role,
        ButtonSpec {
            widget_id: spec.widget_id,
            width: ButtonWidth::FitText { min_w, max_w, pad_x: 18.0 },
            height: 25.0,
            font_size: 11.5,
            selected: spec.selected,
            enabled: spec.enablement.enabled,
            disabled_reason: spec.enablement.disabled_reason.as_deref(),
            z_layer: ZLayer::ModalDialog,
            skip_offscreen: true,
            ..ButtonSpec::new(spec.label)
        },
    );
    clicked
}

/// Draw a highlighted live symbolic formula bar (`widget_id`: e.g. `"edit.formula_bar"`).
pub(in crate::egui_shell) fn render_formula_bar(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    title: &str,
    formula: &str,
) {
    let w = ui.available_width().max(120.0);
    let box_frame = egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Vec2::new(8.0, 5.0));
    box_frame.show(ui, |ui| {
        ui.set_width((w - 16.0).max(80.0));
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(format!("{title}:")).small().strong().color(tokens.text_muted));
            render_clipped_text(
                ui,
                meta,
                ClippedTextSpec {
                    widget_id,
                    role: "status",
                    text: formula,
                    font_size: 11.5,
                    color: tokens.text_strong,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: Some(formula),
                    record_meta: true,
                },
            );
        });
    });
}

/// Render TeX math parsed by [`curvebook_text::parse_equation_segments`] into a compact visual card.
pub(in crate::egui_shell) fn render_tex_equation_preview(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    tex: &str,
    font_size: f32,
) {
    let segments = parse_equation_segments(tex);
    let avail_w = ui.available_width().max(120.0);
    let (eq_w, eq_h) = measure_equation_segments(ui, &segments, font_size);
    let card_h = (eq_h + 16.0).clamp_or_lo(36.0, 92.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    let r_md = CornerRadius::same(tokens.metrics.radius_md);
    ui.painter().rect_filled(rect, r_md, tokens.panel_bg);
    ui.painter().rect_stroke(rect, r_md, Stroke::new(1.0, tokens.border), StrokeKind::Inside);

    if segments.is_empty() {
        let mut job =
            egui::text::LayoutJob::single_section(tex.to_owned(), egui::TextFormat::simple(FontId::proportional(font_size), tokens.text_strong));
        job.wrap = egui::text::TextWrapping {
            max_width: (rect.width() - 16.0).max(40.0),
            max_rows: 2,
            break_anywhere: false,
            overflow_character: Some('…'),
        };
        let g = ui.painter().layout_job(job);
        ui.painter().with_clip_rect(rect.shrink(6.0)).galley(Pos2::new(rect.left() + 8.0, rect.center().y - g.size().y * 0.5), g, tokens.text_strong);
    } else {
        let origin = Pos2::new(rect.left() + ((rect.width() - eq_w.min(rect.width() - 16.0)) * 0.5).max(8.0), rect.center().y - eq_h * 0.5);
        let painter = ui.painter().with_clip_rect(rect.shrink(4.0));
        paint_equation_segments(ui, &painter, origin, &segments, font_size, tokens.text_strong);
    }

    let a11y = tex.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y.clone()));
    let resp = resp.on_hover_text(tex);
    record_widget(
        ui,
        meta,
        &resp,
        crate::egui_shell::ui_kit::WidgetMetaSpec {
            value: Some(json!({ "tex": tex })),
            ..crate::egui_shell::ui_kit::WidgetMetaSpec::new(widget_id, "label", tex, ZLayer::ModalDialog)
        },
    );
}

fn measure_equation_segments(ui: &Ui, segments: &[EquationSegment], font_size: f32) -> (f32, f32) {
    let mut total_w = 0.0_f32;
    let mut max_h = font_size * 1.15;
    for seg in segments {
        match seg {
            EquationSegment::Inline(rich) => {
                for span in &rich.spans {
                    let scale = match span.script {
                        SpanScript::Baseline => 1.0,
                        SpanScript::Superscript | SpanScript::Subscript => 0.72,
                    };
                    let font = FontId::proportional((font_size * scale).max(7.0));
                    let galley = ui.fonts_mut(|f| f.layout_no_wrap(span.text.clone(), font, Color32::BLACK));
                    total_w += galley.size().x;
                    max_h = max_h.max(galley.size().y);
                }
            }
            EquationSegment::Fraction { numerator, denominator } => {
                let (nw, nh) = measure_equation_segments(ui, numerator, font_size * 0.85);
                let (dw, dh) = measure_equation_segments(ui, denominator, font_size * 0.85);
                total_w += nw.max(dw) + 8.0;
                max_h = max_h.max(nh + dh + 6.0);
            }
        }
    }
    (total_w, max_h)
}

fn paint_equation_segments(ui: &Ui, painter: &egui::Painter, origin: Pos2, segments: &[EquationSegment], font_size: f32, color: Color32) -> Rect {
    let (total_w, total_h) = measure_equation_segments(ui, segments, font_size);
    let cy = origin.y + total_h * 0.5;
    let mut cx = origin.x;

    for seg in segments {
        match seg {
            EquationSegment::Inline(rich) => {
                for span in &rich.spans {
                    let (scale, dy) = match span.script {
                        SpanScript::Baseline => (1.0, 0.0),
                        SpanScript::Superscript => (0.72, -font_size * 0.28),
                        SpanScript::Subscript => (0.72, font_size * 0.22),
                    };
                    let mut job = egui::text::LayoutJob::single_section(
                        span.text.clone(),
                        egui::text::TextFormat {
                            font_id: FontId::proportional((font_size * scale).max(7.0)),
                            color,
                            italics: span.slope == SpanSlope::Italic,
                            extra_letter_spacing: if span.weight == SpanWeight::Bold { 0.2 } else { 0.0 },
                            ..Default::default()
                        },
                    );
                    job.wrap = egui::text::TextWrapping::no_max_width();
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let w = galley.size().x;
                    let h = galley.size().y;
                    painter.galley(Pos2::new(cx, cy - h * 0.5 + dy), galley, color);
                    cx += w;
                }
            }
            EquationSegment::Fraction { numerator, denominator } => {
                let sub_size = (font_size * 0.85).max(7.0);
                let (nw, nh) = measure_equation_segments(ui, numerator, sub_size);
                let (dw, _dh) = measure_equation_segments(ui, denominator, sub_size);
                let frac_w = nw.max(dw) + 6.0;
                paint_equation_segments(ui, painter, Pos2::new(cx + (frac_w - nw) * 0.5, cy - nh - 2.0), numerator, sub_size, color);
                painter.line_segment([Pos2::new(cx + 1.0, cy), Pos2::new(cx + frac_w - 1.0, cy)], Stroke::new(1.0, color));
                paint_equation_segments(ui, painter, Pos2::new(cx + (frac_w - dw) * 0.5, cy + 2.0), denominator, sub_size, color);
                cx += frac_w + 2.0;
            }
        }
    }
    Rect::from_min_size(origin, Vec2::new(total_w.max(1.0), total_h.max(1.0)))
}

/// Render an Okabe-Ito-derived variable role tag (`NUM`, `CAT`, `LBL`, `FX=`).
pub(in crate::egui_shell) fn render_mv_role_badge(ui: &mut Ui, tokens: &Tokens, role: VariableRole, inferred: bool) {
    use crate::egui_shell::ui_kit::{StatusBadgeSpec, StatusBadgeTone, status_badge};
    let (tag, tone) = match role {
        VariableRole::Continuous => ("NUM", StatusBadgeTone::Neutral),
        VariableRole::Categorical => ("CAT", StatusBadgeTone::RoleCat),
        VariableRole::Label => ("LBL", StatusBadgeTone::Neutral),
        VariableRole::Calculated => ("FX=", StatusBadgeTone::Provenance),
    };
    let text = if inferred { format!("{tag}*") } else { String::from(tag) };
    let _ = status_badge(ui, tokens, StatusBadgeSpec::new(&text, tone).with_dashed_border(inferred));
}

pub(super) fn render_df_method_picker(
    ui: &mut Ui,
    spec: &curvebook_doc::AnalysisSpec,
    current: MixedModelDfMethod,
    enablement: &ControlEnablement,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.ui.add_space(4.0);
    form.section_title("REML Denominator Degrees of Freedom");
    if let Some(method) = form.segmented_row([
        SegmentItem::new("edit.rm.df.kr", "Kenward-Roger", MixedModelDfMethod::KenwardRoger, current == MixedModelDfMethod::KenwardRoger)
            .with_enablement(enablement.clone()),
        SegmentItem::new("edit.rm.df.sat", "Satterthwaite", MixedModelDfMethod::Satterthwaite, current == MixedModelDfMethod::Satterthwaite)
            .with_enablement(enablement.clone()),
    ]) {
        edit_analysis_draft(spec, intents, |kind| match kind {
            AnalysisKind::FactorialAnova(f) => f.df_method = method,
            AnalysisKind::NestedComparison(n) => n.df_method = method,
            _ => {}
        });
    }
}

pub(super) fn render_cov_structure_picker(
    ui: &mut Ui,
    spec: &curvebook_doc::AnalysisSpec,
    current: ResidualCovariance,
    enablement: &ControlEnablement,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.ui.add_space(4.0);
    form.section_title("REML Residual Covariance Structure");
    if let Some(cov) = form.segmented_row([
        SegmentItem::new("edit.reml.cs", "Compound Symmetry", ResidualCovariance::CompoundSymmetry, current == ResidualCovariance::CompoundSymmetry)
            .with_enablement(enablement.clone()),
        SegmentItem::new("edit.reml.un", "Unstructured", ResidualCovariance::Unstructured, current == ResidualCovariance::Unstructured)
            .with_enablement(enablement.clone()),
        SegmentItem::new("edit.reml.ar1", "AR(1)", ResidualCovariance::Ar1, current == ResidualCovariance::Ar1).with_enablement(enablement.clone()),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(f) = kind {
                f.residual_covariance = cov;
            }
        });
    }
}

pub(super) fn render_dataset_checklist(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
    if titles.is_empty() {
        return;
    }
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title("Included Data Sets / Columns");
    let sel = &spec.selected_data_sets;
    let items = std::iter::once(CheckItem::new("edit.dataset.all", "All Data Sets / Columns", sel.is_empty(), None)).chain(
        titles.iter().enumerate().map(|(idx, col_title)| {
            let on = sel.is_empty() || sel.contains(&idx);
            CheckItem::new(format!("edit.dataset.{idx}"), col_title.as_str(), on, Some(idx))
        }),
    );
    form.check_list(items, |choice| {
        let intent = match choice {
            None => crate::egui_shell::StatParamsIntent::SelectAllDatasets,
            Some(idx) => crate::egui_shell::StatParamsIntent::ToggleDataset { idx },
        };
        intents.push(UiIntent::StatParams(intent));
    });
}

/// Resolve the source [`DataSheet`] for an analysis, falling back to `ResultSheet::analyzable_data`
/// when an analysis chains onto an upstream `Transform` / `Normalize` / `PruneRows` result sheet.
pub(super) fn resolve_source_data_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Option<&'a DataSheet> {
    doc.data_sheet(id).or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref()))
}

pub(super) fn df_method_label(m: MixedModelDfMethod) -> &'static str {
    match m {
        MixedModelDfMethod::KenwardRoger => "Kenward-Roger df",
        MixedModelDfMethod::Satterthwaite => "Satterthwaite df",
    }
}

pub(super) fn multiplicity_short_label(m: MultiplicityMethod) -> &'static str {
    match m {
        MultiplicityMethod::None => "None",
        MultiplicityMethod::TukeyHsd => "Tukey HSD",
        MultiplicityMethod::Dunnett { .. } => "Dunnett",
        MultiplicityMethod::Sidak => "Sidak",
        MultiplicityMethod::Bonferroni => "Bonferroni",
        MultiplicityMethod::HolmBonferroni => "Holm-Bonferroni",
        MultiplicityMethod::Hochberg => "Hochberg",
        MultiplicityMethod::Hommel => "Hommel",
        MultiplicityMethod::HolmSidak => "Holm-Sidak",
        MultiplicityMethod::DunnettT3 => "Dunnett T3",
        MultiplicityMethod::GamesHowell => "Games-Howell",
        MultiplicityMethod::TamhaneT2 => "Tamhane T2",
        MultiplicityMethod::DunnRankSum => "Dunn",
        MultiplicityMethod::LinearTrend => "Linear Trend",
        MultiplicityMethod::BenjaminiHochbergFdr => "BH FDR",
        MultiplicityMethod::BenjaminiYekutieliFdr => "BY FDR",
        MultiplicityMethod::TwoStageBkyFdr => "BKY FDR",
        MultiplicityMethod::NewmanKeuls => "Newman-Keuls",
        MultiplicityMethod::Duncan => "Duncan",
        MultiplicityMethod::FisherLsd => "Fisher LSD",
        MultiplicityMethod::Scheffe => "Scheff\u{00e9}",
    }
}

pub(super) fn contingency_method_label(m: ContingencyMethod) -> &'static str {
    match m {
        ContingencyMethod::PearsonChiSquare { yates_continuity: true } => "Chi-square + Yates",
        ContingencyMethod::PearsonChiSquare { yates_continuity: false } => "Pearson Chi-square",
        ContingencyMethod::LikelihoodRatioG2 => "Likelihood Ratio G^2",
        ContingencyMethod::FisherExact => "Fisher's Exact",
        ContingencyMethod::BarnardExact => "Barnard's Exact",
        ContingencyMethod::CochranArmitageTrend => "Cochran-Armitage Trend",
        ContingencyMethod::McNemarPaired => "McNemar Paired",
        ContingencyMethod::CohenKappa { .. } => "Cohen's Kappa",
        ContingencyMethod::FleissKappa => "Fleiss' Kappa",
        ContingencyMethod::ExactBinomial => "Exact Binomial",
    }
}

pub(super) fn method_reference_text(spec: &curvebook_doc::AnalysisSpec) -> &'static str {
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(_) => {
            "Student (1908), Welch-Satterthwaite (1947), Mann-Whitney (1947), Wilcoxon (1945) & Hodges-Lehmann (1963) shift CIs."
        }
        AnalysisKind::FactorialAnova(_) => {
            "Type III orthogonal contrasts (Maxwell, Delaney & Kelley 2017) with Kenward-Roger (1997) / Satterthwaite REML mixed-effects."
        }
        AnalysisKind::GeneralizedLinearModel(_) => {
            "McCullagh & Nelder (1989) IRLS maximum likelihood with canonical identity/logit/log links and VIF collinearity checks."
        }
        AnalysisKind::Survival(_) => {
            "Kaplan & Meier (1958), Mantel-Cox log-rank, Greenwood CIs (Kalbfleisch & Prentice 2002), and Cox (1972) PH with Efron/Breslow/Exact ties."
        }
        AnalysisKind::Multivariate(_) => {
            "Jolliffe (2002) SVD PCA, Horn (1965) parallel analysis, Ward/UPGMA hierarchical + k-means++ clustering, and Rubin (1987) MICE pooling."
        }
        AnalysisKind::AreaUnderCurve(_) => {
            "Trapezoidal partial-AUC with linear boundary interpolation (Yeh & Kwan 1978) and exact knot-weighted independent-cohort SE (Bailer 1988)."
        }
        AnalysisKind::FrequencyDistribution(_) => {
            "Sturges (1926), Scott (1979), and Freedman & Diaconis (1981) histogram binning with Hyndman & Fan (1996) Type-7 IQR and exact empirical CDF."
        }
        AnalysisKind::Ancova(_) => {
            "One-way k-group ANCOVA with Type III/I SS, grand-mean-centered adjusted means (EMMs), and group-by-covariate slope homogeneity F-test (Maxwell & Delaney 2004; Kutner et al. 2005)."
        }
        AnalysisKind::CurveCalculus(_) => {
            "Savitzky-Golay (1964) local polynomial smoothing, Cleveland (1979) LOWESS, centered finite-difference derivatives, and cumulative trapezoidal integration."
        }
        AnalysisKind::RowStatistics(_) => {
            "Per-row replicate summaries: arithmetic mean (SD, SEM, %CV, Student-t CI), Hyndman & Fan (1996) Type-7 quantiles/percentiles, and log-scale geometric mean/SD."
        }
        AnalysisKind::FractionOfTotal(_) => {
            "Row, column, and grand-total proportions/percentages with Wilson (1927) score and Clopper & Pearson (1934) exact beta-quantile binomial confidence intervals."
        }
        AnalysisKind::Manova(_) => {
            "One-way MANOVA H/E SSCP matrices with Pillai (1955), Wilks (1932) / Rao (1951), Hotelling-Lawley, and Roy criteria (Rencher 2002)."
        }
        AnalysisKind::CompetingRisks(_) => {
            "Aalen & Johansen (1978) cumulative incidence function with Marubini-Valsecchi/Greenwood SE and Gray (1988) K-sample subdistribution test."
        }
        AnalysisKind::CochranMantelHaenszel(_) => {
            "Mantel & Haenszel (1959) stratified 2x2xK chi-square test, Robins-Breslow-Greenland (1986) common OR CI, and Breslow-Day/Tarone (1985) homogeneity test."
        }
        _ => "Exact peer-reviewed CurveBook statistical reference equations and confidence limits evaluated at the active alpha level.",
    }
}
