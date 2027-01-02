//! Shared modal chrome, action button, live formula bar, TeX equation preview, role badge, and picker helpers.

use curvebook_doc::{
    AnalysisKind, ContingencyMethod, DataSheet, MixedModelDfMethod, MultiplicityMethod, PValueFormat, ProjectDocument, ResidualCovariance, SheetId,
    VariableRole,
};
use curvebook_math::SafeClamp;
use curvebook_text::{EquationSegment, SpanScript, SpanSlope, SpanWeight, parse_equation_segments};
use egui::{Color32, Context, CornerRadius, FontId, Pos2, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::inspect::ZLayer;
use crate::modal_predicates::{ControlEnablement, r9_pvalue_precision_spinner};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::stat_anova_modal::{
    ClippedTextSpec, column_titles_for_draft, render_clipped_text, render_selectable_status_text, xy_with_x_column_titles,
};
use crate::egui_shell::ui_kit::{
    AnalysisParamFooterAction, AnalysisParamFooterSpec, ButtonRole, ButtonSpec, ButtonWidth, ModalFrameCtx, ModalShellSpec, button, record_widget,
    render_analysis_param_footer, show_modal_shell,
};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};

use super::term_glossary::{mixed_df_definition, residual_covariance_definition};

/// Host context passed to [`show_analysis_modal`].
pub(in crate::egui_shell) struct AnalysisModalHost<'a, S> {
    pub(in crate::egui_shell) ctx: &'a Context,
    pub(in crate::egui_shell) app: &'a crate::UiApp,
    pub(in crate::egui_shell) tokens: &'a Tokens,
    pub(in crate::egui_shell) meta: &'a mut FrameInspectMeta,
    pub(in crate::egui_shell) intents: &'a mut PendingUiIntents,
    pub(in crate::egui_shell) state: &'a mut S,
}

/// Render a centered, responsive analysis dialog using a [`ModalShellSpec`] preset with pinned
/// header/footer, `ZLayer::ModalBackdrop` capture, `FrameInspectMeta` registration, and cancel
/// dispatch on close-X or clean backdrop click (`CB-913`).
pub(in crate::egui_shell) fn show_analysis_modal<S, H, B, F>(
    host: AnalysisModalHost<'_, S>,
    spec: ModalShellSpec<'_>,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> ModalCaptureReport
where
    H: FnOnce(&mut Ui, &mut S, &mut FrameInspectMeta, &mut PendingUiIntents),
    B: FnOnce(&mut Ui, &mut S, f32, f32, &mut FrameInspectMeta, &mut PendingUiIntents),
    F: FnOnce(&mut Ui, &mut S, &mut FrameInspectMeta, &mut PendingUiIntents),
{
    let AnalysisModalHost { ctx, app, tokens, meta, intents, state } = host;
    let inner_w = spec.min_size.x.max(240.0);
    let footer_h = spec.footer_reserve_pt.max(36.0);
    let mut shared = (state, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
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
        crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ctx);
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        shared.1.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, shared.1) {
        crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ctx);
    }
    crate::egui_shell::ui_kit::render_active_term_definition_popover(ctx, tokens, meta);
    out.capture
}

/// Render the standard analysis-parameter modal footer and dispatch Cancel / Method Reference /
/// Apply / Commit intents cleanly (`CB-913`).
pub(in crate::egui_shell) fn dispatch_analysis_param_footer(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &AnalysisParamFooterSpec<'_>,
    show_method_reference: Option<&mut bool>,
    intents: &mut PendingUiIntents,
) {
    match render_analysis_param_footer(ui, tokens, meta, spec) {
        AnalysisParamFooterAction::None => {}
        AnalysisParamFooterAction::Cancel => {
            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ui.ctx());
            let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
        AnalysisParamFooterAction::ToggleMethodReference => {
            if let Some(flag) = show_method_reference {
                *flag = !*flag;
            }
        }
        AnalysisParamFooterAction::Apply => {
            intents.push(UiIntent::DialogButtonAction { action: String::from("apply") });
        }
        AnalysisParamFooterAction::Commit => {
            crate::egui_shell::ui_kit::dismiss_active_term_definition_popover(ui.ctx());
            intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
        }
    }
}

/// Render the shared P-value precision selector, custom decimal-digits stepper, and significance
/// stars checkbox used by analysis parameter modals (`CB-913`).
pub(in crate::egui_shell) fn render_pvalue_format_controls(
    form: &mut FormCtx<'_>,
    p_value_format: PValueFormat,
    show_significance_stars: bool,
    intents: &mut PendingUiIntents,
) {
    if let Some(slug) = form.segmented_row([
        SegmentItem::new("edit.pval.four_decimal", "0.0001", "four_decimal", matches!(p_value_format, PValueFormat::FourDecimal)),
        SegmentItem::new("edit.pval.apa", "APA", "apa", matches!(p_value_format, PValueFormat::Apa)),
        SegmentItem::new("edit.pval.nejm", "NEJM", "nejm", matches!(p_value_format, PValueFormat::Nejm)),
        SegmentItem::new("edit.pval.custom", "Custom", "custom", matches!(p_value_format, PValueFormat::Custom { .. })),
    ]) {
        intents.push(UiIntent::StatParams(StatParamsIntent::SetPValueFormat { slug: slug.to_owned() }));
    }

    let digits = match p_value_format {
        PValueFormat::FourDecimal => 4,
        PValueFormat::Apa | PValueFormat::Nejm => 3,
        PValueFormat::Custom { decimals, .. } => decimals,
    };
    let r9_en = r9_pvalue_precision_spinner(&p_value_format);
    let digits_val = digits.to_string();
    let step = form.stepper_row(StepperRowSpec::new("edit.pvalue.digits", "Custom P-Value Decimal Digits", &digits_val).with_enablement(r9_en));
    if step != 0 {
        intents.push(UiIntent::StatParams(StatParamsIntent::StepPValueDigits { delta: i32::from(step) }));
    }

    form.ui.add_space(form.tokens.metrics.space_xs);
    if form.modal_checkbox("edit.pval.show_stars", "Show significance stars (* / ns)", show_significance_stars, &ControlEnablement::enabled()) {
        intents.push(UiIntent::StatParams(StatParamsIntent::SetShowSignificanceStars { show: !show_significance_stars }));
    }
}

/// Specification for [`render_x_scale_warning_banner`].
pub(in crate::egui_shell) struct XScaleWarningBannerSpec<'a> {
    pub(in crate::egui_shell) equation_id: &'a str,
    pub(in crate::egui_shell) reason: &'a str,
    pub(in crate::egui_shell) suggested_equation_id: Option<&'a str>,
    pub(in crate::egui_shell) status_widget_id: &'a str,
    pub(in crate::egui_shell) switch_non_log_widget_id: &'a str,
    pub(in crate::egui_shell) switch_log_widget_id: &'a str,
    pub(in crate::egui_shell) use_segmented_switch: bool,
}

/// Render the shared dose-response X-scale mismatch warning banner, returning the suggested
/// alternative equation ID if the user clicks the quick-switch button (`CB-913`).
pub(in crate::egui_shell) fn render_x_scale_warning_banner(form: &mut FormCtx<'_>, spec: XScaleWarningBannerSpec<'_>) -> Option<String> {
    let XScaleWarningBannerSpec {
        equation_id,
        reason,
        suggested_equation_id,
        status_widget_id,
        switch_non_log_widget_id,
        switch_log_widget_id,
        use_segmented_switch,
    } = spec;
    let tokens = form.tokens;
    let is_log_model = curvebook_fit::is_log_x_equation_id(equation_id);
    let alt_name =
        suggested_equation_id.map(|alt_id| curvebook_fit::get_builtin_model(alt_id).map_or_else(|| alt_id.to_owned(), |m| m.name().to_owned()));
    let msg = if let Some(ref name) = alt_name {
        if is_log_model {
            format!("X-scale mismatch: {reason} Suggested non-log counterpart: {name}.")
        } else {
            format!("X-scale mismatch: {reason} Suggested log-transformed counterpart: {name}.")
        }
    } else {
        format!("X-scale mismatch: {reason} Transform X to log10(X) before fitting this log-X model.")
    };
    let mut switched: Option<String> = None;
    form.ui.add_space(tokens.metrics.space_xs);
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_xs))
        .show(form.ui, |ui| {
            let mut frame_form = FormCtx::modal(ui, tokens, form.meta);
            render_selectable_status_text(
                frame_form.ui,
                frame_form.meta,
                ClippedTextSpec {
                    widget_id: status_widget_id,
                    role: "status",
                    text: &msg,
                    font_size: tokens.metrics.font_ui_small_pt,
                    color: tokens.warning,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: Some(&msg),
                    record_meta: true,
                },
            );
            if let (Some(alt_id), Some(name)) = (suggested_equation_id, alt_name.as_deref()) {
                let switch_wid = if is_log_model { switch_non_log_widget_id } else { switch_log_widget_id };
                let btn_label = format!("Switch to {name}");
                let clicked = if use_segmented_switch {
                    frame_form.modal_seg_btn(switch_wid, &btn_label, false, &ControlEnablement::enabled())
                } else {
                    frame_form.ui.add_space(tokens.metrics.space_xs);
                    render_modal_action_button(
                        frame_form.ui,
                        tokens,
                        frame_form.meta,
                        ModalActionButtonSpec {
                            widget_id: switch_wid,
                            label: &btn_label,
                            primary: false,
                            selected: false,
                            enablement: &ControlEnablement::enabled(),
                        },
                    )
                };
                if clicked {
                    switched = Some(alt_id.to_owned());
                }
            }
        });
    switched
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
    let measured = if segments.is_empty() { None } else { Some(build_measured_equation_tree(ui, &segments, font_size, tokens.text_strong)) };
    let eq_h = measured.as_ref().map_or(font_size * 1.2, MeasuredEqTree::height);
    let card_h = (eq_h + 22.0).clamp_or_lo(44.0, 116.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    let r_md = CornerRadius::same(tokens.metrics.radius_md);
    ui.painter().rect_filled(rect, r_md, tokens.surface_card);
    ui.painter().rect_stroke(rect, r_md, Stroke::new(1.0, tokens.border), StrokeKind::Inside);

    if let Some(tree) = measured {
        let origin_x = rect.left() + ((rect.width() - tree.width.min(rect.width() - 16.0)) * 0.5).max(8.0);
        let cy = rect.center().y - (tree.descent - tree.ascent) * 0.5;
        let painter = ui.painter().with_clip_rect(rect.shrink(4.0));
        paint_measured_equation_tree(&painter, origin_x, cy, &tree, tokens.text_strong);
    } else {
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
    }

    let a11y = tex.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y.clone()));
    let resp = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(tex));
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

enum MeasuredEqItem {
    Span { galley: std::sync::Arc<egui::Galley>, dy: f32 },
    Fraction { num: MeasuredEqTree, den: MeasuredEqTree, frac_w: f32, bar_gap: f32 },
}

struct MeasuredEqTree {
    items: Vec<MeasuredEqItem>,
    width: f32,
    ascent: f32,
    descent: f32,
}

impl MeasuredEqTree {
    fn height(&self) -> f32 {
        self.ascent + self.descent
    }
}

fn build_measured_equation_tree(ui: &Ui, segments: &[EquationSegment], font_size: f32, color: Color32) -> MeasuredEqTree {
    let mut items = Vec::new();
    let mut total_w = 0.0_f32;
    let mut ascent = font_size * 0.60;
    let mut descent = font_size * 0.60;
    for seg in segments {
        match seg {
            EquationSegment::Inline(rich) => {
                for span in &rich.spans {
                    let (scale, dy) = match span.script {
                        SpanScript::Baseline => (1.0, 0.0),
                        SpanScript::Superscript => (0.80, -font_size * 0.34),
                        SpanScript::Subscript => (0.78, font_size * 0.24),
                    };
                    let mut job = egui::text::LayoutJob::single_section(
                        span.text.clone(),
                        egui::text::TextFormat {
                            font_id: FontId::proportional((font_size * scale).max(9.0)),
                            color,
                            italics: span.slope == SpanSlope::Italic,
                            extra_letter_spacing: if span.weight == SpanWeight::Bold { 0.2 } else { 0.0 },
                            ..Default::default()
                        },
                    );
                    job.wrap = egui::text::TextWrapping::no_max_width();
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let h = galley.size().y;
                    total_w += galley.size().x;
                    ascent = ascent.max((h * 0.5 - dy).max(0.0));
                    descent = descent.max((h * 0.5 + dy).max(0.0));
                    items.push(MeasuredEqItem::Span { galley, dy });
                }
            }
            EquationSegment::Fraction { numerator, denominator } => {
                let sub_size = (font_size * 0.90).max(10.0);
                let bar_gap = (font_size * 0.34).max(5.0);
                let num = build_measured_equation_tree(ui, numerator, sub_size, color);
                let den = build_measured_equation_tree(ui, denominator, sub_size, color);
                let frac_w = num.width.max(den.width) + 8.0;
                total_w += frac_w + 4.0;
                ascent = ascent.max(bar_gap + num.height());
                descent = descent.max(bar_gap + den.height());
                items.push(MeasuredEqItem::Fraction { num, den, frac_w, bar_gap });
            }
        }
    }
    MeasuredEqTree { items, width: total_w, ascent, descent }
}

fn paint_measured_equation_tree(painter: &egui::Painter, origin_x: f32, cy: f32, tree: &MeasuredEqTree, color: Color32) {
    let mut cx = origin_x;

    for item in &tree.items {
        match item {
            MeasuredEqItem::Span { galley, dy } => {
                let w = galley.size().x;
                let h = galley.size().y;
                painter.galley(Pos2::new(cx, cy - h * 0.5 + *dy), std::sync::Arc::clone(galley), color);
                cx += w;
            }
            MeasuredEqItem::Fraction { num, den, frac_w, bar_gap } => {
                let num_cy = cy - *bar_gap - num.descent;
                let den_cy = cy + *bar_gap + den.ascent;
                paint_measured_equation_tree(painter, cx + (*frac_w - num.width) * 0.5, num_cy, num, color);
                painter.line_segment([Pos2::new(cx + 1.0, cy), Pos2::new(cx + *frac_w - 1.0, cy)], Stroke::new(1.1, color));
                paint_measured_equation_tree(painter, cx + (*frac_w - den.width) * 0.5, den_cy, den, color);
                cx += *frac_w + 4.0;
            }
        }
    }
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
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        "REML Denominator Degrees of Freedom",
        "Method for approximating denominator degrees of freedom in mixed-effects F-tests (e.g., Satterthwaite or Kenward\u{2013}Roger).",
    );
    if let Some(method) = form.segmented_row([
        SegmentItem::new("edit.rm.df.kr", "Kenward\u{2013}Roger", MixedModelDfMethod::KenwardRoger, current == MixedModelDfMethod::KenwardRoger)
            .with_enablement(enablement.clone())
            .with_definition(mixed_df_definition(locale, MixedModelDfMethod::KenwardRoger)),
        SegmentItem::new("edit.rm.df.sat", "Satterthwaite", MixedModelDfMethod::Satterthwaite, current == MixedModelDfMethod::Satterthwaite)
            .with_enablement(enablement.clone())
            .with_definition(mixed_df_definition(locale, MixedModelDfMethod::Satterthwaite)),
    ]) {
        edit_analysis_draft(spec, intents, |kind| match kind {
            AnalysisKind::FactorialAnova(f) => f.df_method = method,
            AnalysisKind::NestedComparison(n) => n.df_method = method,
            _ => {}
        });
    }
}

/// Shared subtraction-direction selector (`A - B` vs `B - A`) reused across two-group,
/// multiple-row, and nested *t*-test dialogs (`R39.7`, `EW-A09`).
pub(super) fn render_difference_direction_selector(
    form: &mut FormCtx<'_>,
    spec: &curvebook_doc::AnalysisSpec,
    current: curvebook_doc::DifferenceDirection,
    intents: &mut PendingUiIntents,
) {
    use curvebook_doc::DifferenceDirection;
    let mut picked = None;
    form.horizontal(|row| {
        row.section_title_with_tooltip(
            "Subtraction Direction",
            "Controls whether estimates, differences, ratios, and confidence intervals are computed as first group minus/over second (A \u{2212} B) or reversed (B \u{2212} A).",
        );
        row.ui.add_space(row.tokens.metrics.space_sm);
        picked = row.segmented_row([
            SegmentItem::new(
                "edit.direction.a_minus_b",
                "A \u{2212} B",
                DifferenceDirection::FirstMinusSecond,
                current == DifferenceDirection::FirstMinusSecond,
            ),
            SegmentItem::new(
                "edit.direction.b_minus_a",
                "B \u{2212} A",
                DifferenceDirection::SecondMinusFirst,
                current == DifferenceDirection::SecondMinusFirst,
            ),
        ]);
    });
    if let Some(dir) = picked {
        edit_analysis_draft(spec, intents, |kind| match kind {
            AnalysisKind::TwoGroupComparison(tg) => tg.difference_direction = Some(dir),
            AnalysisKind::MultipleRowTTests(mr) => mr.difference_direction = Some(dir),
            AnalysisKind::NestedComparison(n) => n.difference_direction = Some(dir),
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
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        "REML Residual Covariance Structure",
        "Correlation structure assumed across repeated measurements on the same subject (e.g., Compound Symmetry or AR(1)).",
    );
    if let Some(cov) = form.segmented_row([
        SegmentItem::new("edit.reml.cs", "Compound Symmetry", ResidualCovariance::CompoundSymmetry, current == ResidualCovariance::CompoundSymmetry)
            .with_enablement(enablement.clone())
            .with_definition(residual_covariance_definition(locale, ResidualCovariance::CompoundSymmetry)),
        SegmentItem::new("edit.reml.un", "Unstructured", ResidualCovariance::Unstructured, current == ResidualCovariance::Unstructured)
            .with_enablement(enablement.clone())
            .with_definition(residual_covariance_definition(locale, ResidualCovariance::Unstructured)),
        SegmentItem::new("edit.reml.ar1", "AR(1)", ResidualCovariance::Ar1, current == ResidualCovariance::Ar1)
            .with_enablement(enablement.clone())
            .with_definition(residual_covariance_definition(locale, ResidualCovariance::Ar1)),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(f) = kind {
                f.residual_covariance = cov;
            }
        });
    }
}

fn render_dataset_checklist_for_titles(
    form: &mut FormCtx<'_>,
    titles: &[String],
    selected_data_sets: &[usize],
    show_title: bool,
    one_sample_explicit: bool,
    intents: &mut PendingUiIntents,
) {
    let all_selected = if one_sample_explicit {
        !titles.is_empty() && selected_data_sets.len() == titles.len() && (0..titles.len()).all(|i| selected_data_sets.contains(&i))
    } else {
        selected_data_sets.is_empty()
            || (!titles.is_empty() && selected_data_sets.len() == titles.len() && (0..titles.len()).all(|i| selected_data_sets.contains(&i)))
    };
    if show_title {
        if titles.is_empty() {
            return;
        }
        form.horizontal(|row| {
            row.section_title_with_tooltip(
                "Included Data Sets / Columns",
                "Choose which data columns are included in this analysis. Unchecked columns remain untouched in the source table.",
            );
            row.ui.add_space(row.tokens.metrics.space_md);
            if row.modal_checkbox("edit.dataset.all", "All Data Sets / Columns", all_selected, &ControlEnablement::enabled()) {
                intents.push(UiIntent::StatParams(StatParamsIntent::SelectAllDatasets));
            }
        });
    } else if form.modal_checkbox("edit.dataset.all", "All Data Sets / Columns", all_selected, &ControlEnablement::enabled()) {
        intents.push(UiIntent::StatParams(StatParamsIntent::SelectAllDatasets));
    }
    let items = titles.iter().enumerate().map(|(idx, col_title)| {
        let on = if selected_data_sets.is_empty() { if one_sample_explicit { idx == 0 } else { true } } else { selected_data_sets.contains(&idx) };
        CheckItem::new(format!("edit.dataset.{idx}"), col_title.as_str(), on, idx)
    });
    form.check_list(items, |idx| {
        intents.push(UiIntent::StatParams(StatParamsIntent::ToggleDataset { idx }));
    });
}

pub(in crate::egui_shell) fn render_dataset_checklist_with_title(
    form: &mut FormCtx<'_>,
    doc: &ProjectDocument,
    source_sheet_id: Option<&SheetId>,
    selected_data_sets: &[usize],
    show_title: bool,
    one_sample_explicit: bool,
    intents: &mut PendingUiIntents,
) {
    let titles = column_titles_for_draft(doc, source_sheet_id);
    render_dataset_checklist_for_titles(form, &titles, selected_data_sets, show_title, one_sample_explicit, intents);
}

pub(super) fn render_dataset_checklist(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    let one_sample_explicit = matches!(&spec.kind, AnalysisKind::TwoGroupComparison(tg) if tg.method.is_one_sample());
    let titles = if matches!(spec.kind, AnalysisKind::Multivariate(_)) {
        xy_with_x_column_titles(doc, spec.source_sheet_id.as_ref())
    } else {
        column_titles_for_draft(doc, spec.source_sheet_id.as_ref())
    };
    render_dataset_checklist_for_titles(&mut form, &titles, &spec.selected_data_sets, true, one_sample_explicit, intents);
}

/// Resolve the source [`DataSheet`] for an analysis, delegating to [`ProjectDocument::resolve_source_data_sheet`]
/// so chained transform/normalize/prune results resolve consistently (`CB-1507`).
pub(in crate::egui_shell) fn resolve_source_data_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Option<&'a DataSheet> {
    doc.resolve_source_data_sheet(id)
}

pub(super) fn df_method_label(m: MixedModelDfMethod) -> &'static str {
    match m {
        MixedModelDfMethod::KenwardRoger => "Kenward\u{2013}Roger df",
        MixedModelDfMethod::Satterthwaite => "Satterthwaite df",
    }
}

pub(super) fn multiplicity_short_label(m: MultiplicityMethod) -> &'static str {
    match m {
        MultiplicityMethod::None => "None",
        MultiplicityMethod::TukeyHsd => "Tukey HSD",
        MultiplicityMethod::Dunnett { .. } => "Dunnett",
        MultiplicityMethod::Sidak => "\u{0160}\u{00ed}d\u{00e1}k",
        MultiplicityMethod::Bonferroni => "Bonferroni",
        MultiplicityMethod::HolmBonferroni => "Holm\u{2013}Bonferroni",
        MultiplicityMethod::Hochberg => "Hochberg",
        MultiplicityMethod::Hommel => "Hommel",
        MultiplicityMethod::HolmSidak => "Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k",
        MultiplicityMethod::DunnettT3 => "Dunnett T3",
        MultiplicityMethod::GamesHowell => "Games\u{2013}Howell",
        MultiplicityMethod::TamhaneT2 => "Tamhane T2",
        MultiplicityMethod::DunnRankSum => "Dunn",
        MultiplicityMethod::LinearTrend => "Linear Trend",
        MultiplicityMethod::BenjaminiHochbergFdr => "BH FDR",
        MultiplicityMethod::BenjaminiYekutieliFdr => "BY FDR",
        MultiplicityMethod::TwoStageBkyFdr => "BKY FDR",
        MultiplicityMethod::NewmanKeuls => "Newman\u{2013}Keuls",
        MultiplicityMethod::Duncan => "Duncan",
        MultiplicityMethod::FisherLsd => "Fisher LSD",
        MultiplicityMethod::Scheffe => "Scheff\u{00e9}",
    }
}

pub(super) fn contingency_method_label(m: ContingencyMethod) -> &'static str {
    match m {
        ContingencyMethod::PearsonChiSquare { yates_continuity: true } => "Chi-Square + Yates",
        ContingencyMethod::PearsonChiSquare { yates_continuity: false } => "Pearson Chi-Square",
        ContingencyMethod::LikelihoodRatioG2 => "Likelihood Ratio G^2",
        ContingencyMethod::FisherExact => "Fisher's Exact",
        ContingencyMethod::BarnardExact => "Barnard's Exact",
        ContingencyMethod::CochranArmitageTrend => "Cochran\u{2013}Armitage Trend",
        ContingencyMethod::McNemarPaired => "McNemar Paired",
        ContingencyMethod::CohenKappa { .. } => "Cohen's Kappa",
        ContingencyMethod::FleissKappa => "Fleiss' Kappa",
        ContingencyMethod::ExactBinomial => "Exact Binomial",
    }
}

pub(super) fn method_reference_text(spec: &curvebook_doc::AnalysisSpec) -> &'static str {
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(_) => {
            "Student (1908), Welch\u{2013}Satterthwaite (1947), Mann\u{2013}Whitney (1947), Wilcoxon (1945) & Hodges\u{2013}Lehmann (1963) shift CIs."
        }
        AnalysisKind::FactorialAnova(_) => {
            "Type III orthogonal contrasts (Maxwell, Delaney & Kelley 2017) with Kenward\u{2013}Roger (1997) / Satterthwaite REML mixed-effects."
        }
        AnalysisKind::GeneralizedLinearModel(_) => {
            "McCullagh & Nelder (1989) IRLS maximum likelihood with canonical identity/logit/log links and VIF collinearity checks."
        }
        AnalysisKind::Survival(_) => {
            "Kaplan & Meier (1958), Mantel\u{2013}Cox log-rank, Greenwood CIs (Kalbfleisch & Prentice 2002), and Cox (1972) PH with Efron/Breslow/Exact ties."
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
            "Savitzky\u{2013}Golay (1964) local polynomial smoothing, Cleveland (1979) LOWESS, centered finite-difference derivatives, and cumulative trapezoidal integration."
        }
        AnalysisKind::RowStatistics(_) => {
            "Per-row replicate summaries: arithmetic mean (SD, SEM, %CV, Student-t CI), Hyndman & Fan (1996) Type-7 quantiles/percentiles, and log-scale geometric mean/SD."
        }
        AnalysisKind::FractionOfTotal(_) => {
            "Row, column, and grand-total proportions/percentages with Wilson (1927) score and Clopper & Pearson (1934) exact beta-quantile binomial confidence intervals."
        }
        AnalysisKind::Manova(_) => {
            "One-way MANOVA H/E SSCP matrices with Pillai (1955), Wilks (1932) / Rao (1951), Hotelling\u{2013}Lawley, and Roy criteria (Rencher 2002)."
        }
        AnalysisKind::CompetingRisks(_) => {
            "Aalen & Johansen (1978) cumulative incidence function with Marubini\u{2013}Valsecchi/Greenwood SE and Gray (1988) K-sample subdistribution test."
        }
        AnalysisKind::CochranMantelHaenszel(_) => {
            "Mantel & Haenszel (1959) stratified 2x2xK chi-square test, Robins\u{2013}Breslow\u{2013}Greenland (1986) common OR CI, and Breslow\u{2013}Day/Tarone (1985) homogeneity test."
        }
        _ => "Exact peer-reviewed CurveBook statistical reference equations and confidence limits evaluated at the active alpha level.",
    }
}
