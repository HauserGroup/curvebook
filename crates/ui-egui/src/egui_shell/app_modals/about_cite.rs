//! `About CurveBook` and `Cite CurveBook` modals.

use curvebook_doc::CURVEBOOK_CITATION;
use egui::{Context, Key, Stroke, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{self, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, app_button, modal_bounds};

fn format_about_version_line(version: &str, build_sha: Option<&str>) -> String {
    let short_sha = build_sha.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(12).collect::<String>());
    match short_sha {
        Some(sha) => format!("CurveBook {version} ({sha})"),
        None => format!("CurveBook {version}"),
    }
}

fn push_four_point_sparkle(shapes: &mut Vec<egui::Shape>, center: egui::Pos2, outer_r: f32, inner_r: f32, color: egui::Color32) {
    let vertical_diamond = vec![
        egui::pos2(center.x, center.y - outer_r),
        egui::pos2(center.x + inner_r, center.y),
        egui::pos2(center.x, center.y + outer_r),
        egui::pos2(center.x - inner_r, center.y),
    ];
    let horizontal_diamond = vec![
        egui::pos2(center.x - outer_r, center.y),
        egui::pos2(center.x, center.y - inner_r),
        egui::pos2(center.x + outer_r, center.y),
        egui::pos2(center.x, center.y + inner_r),
    ];
    shapes.push(egui::Shape::convex_polygon(vertical_diamond, color, Stroke::NONE));
    shapes.push(egui::Shape::convex_polygon(horizontal_diamond, color, Stroke::NONE));
}

fn build_note_card_whimsy_bg(painter: &egui::Painter, rect: egui::Rect, tokens: &Tokens) -> Vec<egui::Shape> {
    if tokens.mode == crate::theme::UiThemeMode::HighContrast || !rect.is_positive() {
        return Vec::new();
    }
    let mut shapes = Vec::new();

    // Subtle lab-notebook dot grid inset cleanly inside the rounded corners.
    let dot_col = tokens.divider.gamma_multiply(0.55);
    let grid_rect = rect.shrink(9.0);
    if grid_rect.is_positive() {
        let step = 12.0_f32;
        let mut y = grid_rect.top();
        let mut rows = 0u32;
        while y <= grid_rect.bottom() && rows < 32 {
            let mut x = grid_rect.left();
            let mut cols = 0u32;
            while x <= grid_rect.right() && cols < 64 {
                shapes.push(egui::Shape::circle_filled(egui::pos2(x, y), 0.85, dot_col));
                x += step;
                cols += 1;
            }
            y += step;
            rows += 1;
        }
    }

    // Soft oversized decorative opening quote mark nestled in the top-left corner.
    let quote_col = tokens.icon_ink_purple.gamma_multiply(0.14);
    let quote_galley = painter.layout_no_wrap(String::from("“"), egui::FontId::proportional(tokens.metrics.font_ui_title_pt * 2.4), quote_col);
    shapes.push(egui::Shape::galley(egui::pos2(rect.left() + 6.0, rect.top() - 4.0), quote_galley, quote_col));

    // Delicate pair of vector sparkles tucked into the top-right margin.
    push_four_point_sparkle(&mut shapes, egui::pos2(rect.right() - 12.0, rect.top() + 11.0), 4.2, 1.3, tokens.icon_ink_orange.gamma_multiply(0.48));
    push_four_point_sparkle(&mut shapes, egui::pos2(rect.right() - 20.5, rect.top() + 16.5), 2.3, 0.75, tokens.icon_ink_cyan.gamma_multiply(0.48));

    shapes
}

fn paint_mini_sigmoid_doodle(painter: &egui::Painter, rect: egui::Rect, tokens: &Tokens) {
    if !rect.is_positive() {
        return;
    }
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    let axis_col = if is_hc { tokens.border } else { tokens.text_muted.gamma_multiply(0.32) };
    let curve_col = if is_hc { tokens.accent } else { tokens.icon_ink_cyan };

    let plot = rect.shrink2(egui::vec2(3.0, 2.0));
    if !plot.is_positive() {
        return;
    }

    // Tiny L-shaped micro-axes.
    let axis_stroke = Stroke::new(0.9, axis_col);
    painter.line_segment([egui::pos2(plot.left(), plot.top()), egui::pos2(plot.left(), plot.bottom())], axis_stroke);
    painter.line_segment([egui::pos2(plot.left(), plot.bottom()), egui::pos2(plot.right(), plot.bottom())], axis_stroke);

    let sigmoid = |t: f32| -> f32 { 1.0 / (1.0 + (-6.5 * (t - 0.5)).exp()) };
    let map_pt = |t: f32, y_norm: f32| -> egui::Pos2 {
        let x = plot.left() + 3.0 + t * (plot.width() - 6.0).max(1.0);
        let y = plot.bottom() - 2.5 - y_norm * (plot.height() - 5.0).max(1.0);
        egui::pos2(x, y)
    };

    // Smooth fitted 4PL sigmoid curve + soft confidence halo.
    let samples = 18usize;
    let mut curve_pts = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let t = i as f32 / samples as f32;
        curve_pts.push(map_pt(t, sigmoid(t)));
    }
    if !is_hc {
        painter.add(egui::Shape::line(curve_pts.clone(), Stroke::new(4.2, curve_col.gamma_multiply(0.16))));
    }
    painter.add(egui::Shape::line(curve_pts, Stroke::new(1.5, curve_col)));

    // Miniature scattered data points with micro error bars in CurveBook landmark inks.
    let data_pts: [(f32, f32); 6] = [(0.08, -0.04), (0.24, 0.08), (0.41, -0.07), (0.58, 0.09), (0.75, -0.06), (0.91, 0.03)];
    let dot_palette = if is_hc {
        [tokens.text_strong, tokens.text_strong, tokens.text_strong]
    } else {
        [tokens.icon_ink_purple, tokens.icon_ink_orange, tokens.icon_ink_blue]
    };
    for (idx, (t, resid)) in data_pts.iter().enumerate() {
        let y_norm = curvebook_math::SafeClamp::clamp_or_lo(sigmoid(*t) + *resid, 0.0, 1.0);
        let center = map_pt(*t, y_norm);
        let col = dot_palette[idx % dot_palette.len()];
        let err_half = 2.2;
        painter.line_segment(
            [egui::pos2(center.x, center.y - err_half), egui::pos2(center.x, center.y + err_half)],
            Stroke::new(0.75, col.gamma_multiply(0.55)),
        );
        painter.circle_filled(center, 2.3, tokens.surface_recessed);
        painter.circle_filled(center, 1.55, col);
    }
}

pub(crate) fn render_about_modal(
    ctx: &Context,
    app: &UiApp,
    _state: &AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "menu.help.about");
    let close_lbl = tr(locale, "btn.close");
    let (inner_w, max_h, _) = modal_bounds(ctx, 420.0);
    let build_sha = option_env!("CURVEBOOK_BUILD_SHA");
    let version_line = format_about_version_line(env!("CARGO_PKG_VERSION"), build_sha);
    let version_short = version_line.trim_start_matches("CurveBook ").to_owned();
    let cite_lbl = tr(locale, "menu.help.cite");

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_app_modal", "dialog.about")), "dialog.about", title);
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, max_h);
    spec.render_default_title = false;
    spec.header_bottom_space = 0.0;

    let out = show_modal_shell(
        ctx,
        tokens,
        meta,
        spec,
        intents,
        |_, _, _| {},
        |ui, _w, _h, meta, intents| {
            // 1. Header: CurveBook mark next to Name & version, with close X top-right.
            ui.horizontal(|ui| {
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing.x = tokens.metrics.space_md;
                let mark_sz = egui::Vec2::splat(40.0);
                let (mark_rect, _) = ui.allocate_exact_size(mark_sz, egui::Sense::hover());
                ui.painter().rect_filled(mark_rect, egui::CornerRadius::same(tokens.metrics.radius_lg), tokens.surface_recessed);
                crate::egui_shell::brand::paint_mark(ui, mark_rect.shrink(6.0));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("CurveBook").font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong),
                    );
                    ui.label(egui::RichText::new(&version_short).small().color(tokens.text_muted));
                });
                let close_dim = tokens.metrics.min_hit_target_pt;
                let spacer = (ui.available_width() - close_dim).max(tokens.metrics.space_sm);
                ui.add_space(spacer);
                let (_, close_alloc) = ui.allocate_exact_size(egui::Vec2::splat(close_dim), egui::Sense::click());
                let close_resp = ui_kit::paint_icon_button_named(ui, close_alloc, crate::egui_shell::icons::IconId::X, close_lbl, close_lbl, false);
                FormCtx::modal(ui, tokens, meta)
                    .record_if_visible(&close_resp, FrameInspectEntryInput::new("dialog.about.close", "button", close_lbl));
                if close_resp.clicked() {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            });

            ui.add_space(tokens.metrics.space_md);

            // 2. Personal note card: lab-notebook dot grid, miniature fitted sigmoid doodle, and signature inside.
            let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
            let card_stroke_col = if is_hc { tokens.border } else { tokens.card_edge };
            let mut bg_shape_idx = None;
            let note_card = egui::Frame::new()
                .fill(tokens.surface_recessed)
                .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, card_stroke_col))
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_lg))
                .inner_margin(egui::Margin::symmetric(14, 11))
                .show(ui, |ui| {
                    bg_shape_idx = Some(ui.painter().add(egui::Shape::Noop));
                    let card_inner_w = (inner_w - 28.0).max(120.0);
                    ui.set_width(card_inner_w);
                    crate::egui_shell::ui_kit::wrapped_prose(
                        ui,
                        egui::RichText::new(
                            "“Hey, thanks for using CurveBook. I hope you have as much fun using it as I have building it. After all, science should be fun, free, and open. If you find it useful, find a bug, or find yourself missing a feature, then shoot me an email.”",
                        )
                        .size(tokens.metrics.font_ui_small_pt)
                        .italics()
                        .color(tokens.text_primary),
                    );

                    ui.add_space(tokens.metrics.space_xs);

                    let sig_row_h = tokens.metrics.min_hit_target_pt.max(24.0);
                    ui.allocate_ui_with_layout(egui::Vec2::new(card_inner_w, sig_row_h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.label(egui::RichText::new(")").small().color(tokens.text_muted));
                        let mut mail_spec = ui_kit::LinkButtonSpec::new("dialog.about.help_email", "jakob@curvebook.org", ZLayer::ModalDialog);
                        mail_spec.font_size = tokens.metrics.font_ui_small_pt;
                        mail_spec.pad_x = 1.0;
                        mail_spec.min_height = sig_row_h;
                        mail_spec.tooltip = Some(ui_kit::TooltipSpec {
                            title: "Email for help",
                            shortcut: None,
                            summary: Some(crate::os_integration::HELP_MAILTO_URL),
                            disabled_reason: None,
                        });
                        mail_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                        if ui_kit::link_button(ui, tokens, meta, mail_spec).clicked() {
                            intents.push(UiIntent::OpenHelpEmail);
                        }
                        ui.label(egui::RichText::new("(").small().color(tokens.text_muted));
                        ui.add_space(tokens.metrics.space_xs);
                        ui.label(egui::RichText::new("– Jakob").size(tokens.metrics.font_ui_body_pt).italics().color(tokens.text_strong));

                        let rem_w = ui.available_width();
                        if rem_w >= 64.0 {
                            let (rem_rect, _) = ui.allocate_exact_size(egui::Vec2::new(rem_w, sig_row_h), egui::Sense::hover());
                            let doodle_w = curvebook_math::SafeClamp::clamp_or_lo(rem_w - tokens.metrics.space_md, 52.0, 88.0);
                            let doodle_rect = egui::Rect::from_min_size(
                                egui::pos2(rem_rect.left(), rem_rect.center().y - 10.0),
                                egui::vec2(doodle_w, 20.0),
                            );
                            paint_mini_sigmoid_doodle(ui.painter(), doodle_rect, tokens);
                        }
                    });
                });
            if let Some(idx) = bg_shape_idx {
                let bg_shapes = build_note_card_whimsy_bg(ui.painter(), note_card.response.rect, tokens);
                ui.painter().set(idx, egui::Shape::Vec(bg_shapes));
            }

            ui.add_space(tokens.metrics.space_md);

            // 3. Citation card with Cite CurveBook link directly inside.
            egui::Frame::new()
                .fill(tokens.surface_recessed)
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_lg))
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    let card_inner_w = (inner_w - 24.0).max(120.0);
                    ui.set_width(card_inner_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let citation_ref = CURVEBOOK_CITATION.plain_text_reference(Some(env!("CARGO_PKG_VERSION")));
                    crate::egui_shell::ui_kit::wrapped_prose(ui, egui::RichText::new(&citation_ref).small().color(tokens.text_muted));
                    ui.add_space(6.0);
                    let cite_label_arrow = format!("{cite_lbl} →");
                    ui.horizontal(|ui| {
                        let mut cite_spec = ui_kit::LinkButtonSpec::new("dialog.about.cite", &cite_label_arrow, ZLayer::ModalDialog);
                        cite_spec.font_size = tokens.metrics.font_ui_small_pt;
                        cite_spec.tooltip = Some(ui_kit::TooltipSpec {
                            title: cite_lbl,
                            shortcut: None,
                            summary: Some("Copy BibTeX, RIS, CSL-JSON, or plain-text citation"),
                            disabled_reason: None,
                        });
                        cite_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                        if ui_kit::link_button(ui, tokens, meta, cite_spec).clicked() {
                            intents.push_ui("app.cite", json!({}));
                        }
                    });
                });

            ui.add_space(8.0);

            // 4. Footer: License on the left, official GitHub Invertocat + ↗ offsite link on the right.
            ui.horizontal(|ui| {
                ui.set_width(inner_w);
                ui.label(egui::RichText::new("© 2026 CurveBook Contributors · MIT OR Apache-2.0").small().color(tokens.text_muted));
                let gh_btn_w = 40.0_f32;
                let spacer = (ui.available_width() - gh_btn_w).max(4.0);
                ui.add_space(spacer);

                let (gh_rect, gh_resp) = ui.allocate_exact_size(egui::Vec2::new(gh_btn_w, 28.0), egui::Sense::click());
                let gh_resp = gh_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if gh_resp.hovered() {
                    ui.painter().rect_filled(gh_rect, egui::CornerRadius::same(tokens.metrics.radius_md), tokens.hover_bg);
                }
                let gh_col = if gh_resp.hovered() { tokens.text_strong } else { tokens.icon };
                crate::egui_shell::icons::paint_icon_at(
                    ui.painter(),
                    egui::pos2(gh_rect.left() + 13.0, gh_rect.center().y),
                    crate::egui_shell::icons::ICON_TOOLBAR_PT,
                    crate::egui_shell::icons::IconId::GithubLogo,
                    crate::egui_shell::icons::IconWeight::Regular,
                    gh_col,
                );
                let arrow_galley =
                    ui.painter().layout_no_wrap(String::from("↗"), egui::FontId::proportional(tokens.metrics.font_ui_small_pt), gh_col);
                ui.painter().galley(egui::pos2(gh_rect.left() + 26.0, gh_rect.center().y - arrow_galley.size().y * 0.5), arrow_galley, gh_col);
                gh_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, "GitHub"));
                let gh_resp = ui_kit::show_tooltip(
                    &gh_resp,
                    tokens,
                    ui_kit::TooltipSpec { title: "GitHub", shortcut: None, summary: Some(CURVEBOOK_CITATION.repository_url), disabled_reason: None },
                );
                meta.record_response(
                    ui,
                    &gh_resp,
                    FrameInspectEntryInput {
                        widget_id: "dialog.about.github_link",
                        role: "link",
                        label: "GitHub",
                        command_id: None,
                        value: None,
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::ModalDialog,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if gh_resp.clicked() {
                    intents.push(UiIntent::OpenRepositoryUrl);
                }
            });
        },
        |_, _, _| {},
    );

    if out.backdrop_clicked {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }
    let _ = crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents);
    out.capture
}

struct CiteCopyBlock<'a> {
    heading: &'a str,
    text_widget_id: &'a str,
    btn_widget_id: &'a str,
    copy_label: &'a str,
    copied_label: &'a str,
    content: &'a str,
    desired_rows: usize,
    monospace: bool,
    copied_id: egui::Id,
    unavail_id: egui::Id,
    body_w: f32,
}

fn render_cite_copy_block(ui: &mut Ui, app: &UiApp, spec: CiteCopyBlock<'_>, tokens: &Tokens, meta: &mut FrameInspectMeta) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(spec.heading).strong());
        let copied = ui.ctx().data(|d| d.get_temp::<bool>(spec.copied_id).unwrap_or(false));
        let lbl = if copied { spec.copied_label } else { spec.copy_label };
        let resp = app_button(
            ui,
            meta,
            AppBtn { widget_id: spec.btn_widget_id, label: lbl, command_id: None, selected: false, enabled: true, disabled_reason: None },
            tokens,
        );
        if resp.clicked() && !ui.ctx().will_discard() {
            let status = app
                .write_clipboard_text(spec.content)
                .unwrap_or_else(|err| crate::os_integration::OsAdapterStatus::unavailable("os-pasteboard", err));
            ui.ctx().data_mut(|d| {
                d.insert_temp(spec.copied_id, status.available);
                d.insert_temp(spec.unavail_id, !status.available);
            });
        }
    });
    ui.add_space(4.0);
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, if is_hc { tokens.border } else { tokens.card_edge }))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_lg))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let edit_w = (spec.body_w - 20.0).max(80.0);
            let mut readonly_text = spec.content;
            let font = if spec.monospace {
                egui::FontId::monospace(tokens.metrics.font_ui_small_pt)
            } else {
                egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
            };
            let edit_resp = ui.add(
                crate::egui_shell::ui_kit::multiline_text_edit(&mut readonly_text)
                    .id_salt(spec.text_widget_id)
                    .font(font)
                    .text_color(tokens.text_primary)
                    .background_color(tokens.surface_recessed)
                    .frame(egui::Frame::NONE)
                    .desired_width(edit_w)
                    .desired_rows(spec.desired_rows),
            );
            FormCtx::modal(ui, tokens, meta).record_if_visible(
                &edit_resp,
                crate::egui_shell::FrameInspectEntryInput::new(spec.text_widget_id, "textbox", spec.heading).value(Some(json!(spec.content))),
            );
        });
}

pub(super) fn render_cite_modal(
    ctx: &Context,
    app: &UiApp,
    _state: &AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "dialog.cite.title");
    let close_lbl = tr(locale, "btn.close");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 480.0);
    let version = env!("CARGO_PKG_VERSION");
    let reference = CURVEBOOK_CITATION.plain_text_reference(Some(version));
    let bibtex = CURVEBOOK_CITATION.bibtex(Some(version));
    let citation_url = CURVEBOOK_CITATION.primary_citation_url();
    let ref_copied_id = egui::Id::unique(("egui_shell_app_modal", "dialog.cite.ref_copied"));
    let bib_copied_id = egui::Id::unique(("egui_shell_app_modal", "dialog.cite.bib_copied"));
    let unavail_id = egui::Id::unique(("egui_shell_app_modal", "dialog.cite.clipboard_unavailable"));

    let clear_copy_flags = |ctx: &Context| {
        ctx.data_mut(|d| {
            d.insert_temp(ref_copied_id, false);
            d.insert_temp(bib_copied_id, false);
            d.insert_temp(unavail_id, false);
        });
    };

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        clear_copy_flags(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_app_modal", "dialog.cite")), "dialog.cite", title);
    spec.scroll_id_salt = Some(egui::Id::unique("app_modal.cite.scroll"));
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, max_h);
    spec.show_close_x = true;
    spec.close_widget_id = Some("dialog.cite.close");
    spec.close_label = Some(close_lbl);
    spec.post_header_space = 4.0;
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: (inner_w - body_w).max(0.0), always_visible: false };
    spec.scroll_max_height = Some((max_h - 84.0).max(120.0));

    let out = show_modal_shell(
        ctx,
        tokens,
        meta,
        spec,
        intents,
        |_, _, _| {},
        |ui, _w, _h, meta, intents| {
            ui.label(egui::RichText::new(format!("{} {version}", CURVEBOOK_CITATION.title)).strong());
            ui.add_space(8.0);

            render_cite_copy_block(
                ui,
                app,
                CiteCopyBlock {
                    heading: tr(locale, "dialog.cite.reference_heading"),
                    text_widget_id: "dialog.cite.reference_text",
                    btn_widget_id: "dialog.cite.copy_reference",
                    copy_label: tr(locale, "dialog.cite.copy_reference"),
                    copied_label: tr(locale, "dialog.cite.copied"),
                    content: &reference,
                    desired_rows: 3,
                    monospace: false,
                    copied_id: ref_copied_id,
                    unavail_id,
                    body_w,
                },
                tokens,
                meta,
            );
            ui.add_space(10.0);

            render_cite_copy_block(
                ui,
                app,
                CiteCopyBlock {
                    heading: tr(locale, "dialog.cite.bibtex_heading"),
                    text_widget_id: "dialog.cite.bibtex_text",
                    btn_widget_id: "dialog.cite.copy_bibtex",
                    copy_label: tr(locale, "dialog.cite.copy_bibtex"),
                    copied_label: tr(locale, "dialog.cite.copied"),
                    content: &bibtex,
                    desired_rows: 8,
                    monospace: true,
                    copied_id: bib_copied_id,
                    unavail_id,
                    body_w,
                },
                tokens,
                meta,
            );
            ui.add_space(8.0);

            let mut link_spec = ui_kit::LinkButtonSpec::new("dialog.cite.external_link", &citation_url, ZLayer::ModalDialog);
            link_spec.font_size = tokens.metrics.font_ui_small_pt;
            link_spec.max_width = Some(body_w);
            link_spec.tooltip = Some(ui_kit::TooltipSpec::new(tr(locale, "dialog.cite.open_link")));
            link_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
            if ui_kit::link_button(ui, tokens, meta, link_spec).clicked() {
                intents.push(UiIntent::OpenCitationUrl);
            }

            if ctx.data(|d| d.get_temp::<bool>(unavail_id).unwrap_or(false)) {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(tr(locale, "dialog.cite.clipboard_unavailable")).small().color(tokens.text_muted));
            }
        },
        |_, _, _| {},
    );

    if out.backdrop_clicked || out.close_x_clicked {
        clear_copy_flags(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }
    if crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents) {
        clear_copy_flags(ctx);
    }
    out.capture
}
