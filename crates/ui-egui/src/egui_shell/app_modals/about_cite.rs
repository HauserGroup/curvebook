//! `About CurveBook` and `Cite CurveBook` modals.

use curvebook_doc::CURVEBOOK_CITATION;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Context, Key, Stroke, Ui};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::{ModalCaptureSpec, finalize_egui_modal_response};
use super::super::ui_kit;
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, app_button, modal_bounds, render_modal_close_x_button, render_trailing_modal_footer, report_from_capture};
use super::{AppModalFrameReport, AppModalsEguiState};

fn format_about_version_line(version: &str, build_sha: Option<&str>) -> String {
    let short_sha = build_sha.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(12).collect::<String>());
    match short_sha {
        Some(sha) => format!("CurveBook {version} ({sha})"),
        None => format!("CurveBook {version}"),
    }
}

fn format_about_diagnostic_summary(app: &UiApp, build_sha: Option<&str>) -> String {
    let version_line = format_about_version_line(env!("CARGO_PKG_VERSION"), build_sha);
    format!(
        "{version_line}\nTheme: {:?} ({:.0}%)\nLocale: {}\nOS: {} ({})",
        app.theme.mode,
        app.theme.ui_scale * 100.0,
        normalize_locale(&app.locale),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

pub(crate) fn render_about_modal(
    ctx: &Context,
    app: &UiApp,
    _state: &AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> AppModalFrameReport {
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "menu.help.about");
    let close_lbl = tr(locale, "btn.close");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 460.0);
    let build_sha = option_env!("CURVEBOOK_BUILD_SHA");
    let version_line = format_about_version_line(env!("CARGO_PKG_VERSION"), build_sha);
    let copied_id = egui::Id::unique(("egui_shell_app_modal", "dialog.about.copied"));
    let unavail_id = egui::Id::unique("about.copy_version.unavailable");

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        ctx.data_mut(|d| {
            d.insert_temp(copied_id, false);
            d.insert_temp(unavail_id, false);
        });
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let modal_resp = egui::Modal::new(egui::Id::unique(("egui_shell_app_modal", "dialog.about"))).backdrop_color(tokens.scrim).show(ctx, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.set_max_height(max_h);
        crate::egui_shell::ui_kit::apply_platform_scroll_style(ui, tokens);

        ui.horizontal(|ui| {
            ui.set_width(inner_w);
            ui.heading(title);
            if render_modal_close_x_button(ui, "dialog.about.close", close_lbl, tokens, meta) {
                ctx.data_mut(|d| {
                    d.insert_temp(copied_id, false);
                    d.insert_temp(unavail_id, false);
                });
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
        });
        ui.add_space(4.0);

        egui::ScrollArea::vertical()
            .id_salt("app_modal.about.scroll")
            .max_height((max_h - 108.0).max(80.0))
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                ui.set_width(body_w);
                ui.set_max_width(body_w);
                ui.horizontal(|ui| {
                    let mark_size = crate::egui_shell::brand::ABOUT_MARK_SIZE;
                    let (mark_rect, _) = ui.allocate_exact_size(mark_size, egui::Sense::hover());
                    crate::egui_shell::brand::paint_mark(ui, mark_rect);
                    let text_w = curvebook_math::SafeClamp::clamp_or_lo(
                        body_w - mark_size.x - ui.spacing().item_spacing.x,
                        80.0,
                        crate::egui_shell::ui_kit::PROSE_MAX_WIDTH_PT,
                    );
                    ui.vertical(|ui| {
                        ui.set_max_width(text_w);
                        ui.label(egui::RichText::new(&version_line).strong());
                        crate::egui_shell::ui_kit::wrapped_prose(
                            ui,
                            "Native scientific biostatistics, curve fitting, and publication graphing suite.",
                        );
                    });
                });
                ui.add_space(8.0);
                let citation_ref = CURVEBOOK_CITATION.plain_text_reference(Some(env!("CARGO_PKG_VERSION")));
                ui.label(egui::RichText::new(tr(locale, "dialog.cite.reference_heading")).strong().small());
                crate::egui_shell::ui_kit::wrapped_prose(ui, egui::RichText::new(&citation_ref).small().color(tokens.text_muted));
                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = tokens.metrics.space_md;
                    let mut gh_spec = ui_kit::LinkButtonSpec::new("dialog.about.github_link", "GitHub ↗", ZLayer::ModalDialog);
                    gh_spec.font_size = tokens.metrics.font_ui_body_pt;
                    gh_spec.tooltip = Some(ui_kit::TooltipSpec {
                        title: "Open GitHub in browser",
                        shortcut: None,
                        summary: Some(CURVEBOOK_CITATION.repository_url),
                        disabled_reason: None,
                    });
                    gh_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                    if ui_kit::link_button(ui, tokens, meta, gh_spec).clicked() {
                        intents.push(UiIntent::OpenRepositoryUrl);
                    }
                    ui.label(egui::RichText::new("(opens in browser)").small().color(tokens.text_muted));
                    ui.label(egui::RichText::new("·").small().color(tokens.text_muted));
                    ui.label(egui::RichText::new("Help:").small().color(tokens.text_muted));
                    let mut mail_spec = ui_kit::LinkButtonSpec::new("dialog.about.help_email", "jakob@curvebook.org", ZLayer::ModalDialog);
                    mail_spec.font_size = tokens.metrics.font_ui_body_pt;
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
                });
                ui.add_space(8.0);
                crate::egui_shell::ui_kit::wrapped_prose(ui, "Copyright © 2026 CurveBook Contributors · MIT OR Apache-2.0");
                crate::egui_shell::ui_kit::wrapped_prose(
                    ui,
                    egui::RichText::new("See NOTICE and ATTRIBUTION.md in the distribution for third-party licenses and clean-room notices.")
                        .color(tokens.text_muted),
                );
            });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);

        let copied = ctx.data(|d| d.get_temp::<bool>(copied_id).unwrap_or(false));
        let copy_lbl = if copied { "Copied" } else { "Copy version info" };
        let cite_lbl = tr(locale, "menu.help.cite");
        let feedback_lbl = tr(locale, "menu.help.feedback");
        render_trailing_modal_footer(
            ui,
            meta,
            body_w,
            &[copy_lbl],
            &[cite_lbl, feedback_lbl],
            tokens,
            intents,
            |ui, meta, _intents| {
                let copy_resp = app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: "dialog.about.copy_version",
                        label: copy_lbl,
                        command_id: None,
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                    },
                    tokens,
                );
                if copy_resp.clicked() && !ctx.will_discard() {
                    let summary = format_about_diagnostic_summary(app, build_sha);
                    let status = app
                        .write_clipboard_text(&summary)
                        .unwrap_or_else(|err| crate::os_integration::OsAdapterStatus::unavailable("os-pasteboard", err));
                    ctx.data_mut(|d| {
                        d.insert_temp(copied_id, status.available);
                        d.insert_temp(unavail_id, !status.available);
                    });
                }
            },
            |ui, meta, intents| {
                let cite_resp = app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: "dialog.about.cite",
                        label: cite_lbl,
                        command_id: Some("app.cite"),
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                    },
                    tokens,
                );
                if cite_resp.clicked() {
                    ctx.data_mut(|d| {
                        d.insert_temp(copied_id, false);
                        d.insert_temp(unavail_id, false);
                    });
                    intents.push_ui("app.cite", json!({}));
                }
                let feedback_resp = app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: "dialog.about.send_feedback",
                        label: feedback_lbl,
                        command_id: Some("app.feedback"),
                        selected: false,
                        enabled: true,
                        disabled_reason: None,
                    },
                    tokens,
                );
                if feedback_resp.clicked() {
                    ctx.data_mut(|d| {
                        d.insert_temp(copied_id, false);
                        d.insert_temp(unavail_id, false);
                    });
                    intents.push_ui("app.feedback", json!({}));
                }
            },
        );
        if ctx.data(|d| d.get_temp::<bool>(unavail_id).unwrap_or(false)) {
            ui.label(egui::RichText::new("Host clipboard unavailable in this session.").small().color(tokens.text_muted));
        }
    });

    if modal_resp.backdrop_response.clicked() {
        ctx.data_mut(|d| {
            d.insert_temp(copied_id, false);
            d.insert_temp(unavail_id, false);
        });
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    modal_resp.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Dialog, true, title));
    let capture =
        finalize_egui_modal_response(ctx, &modal_resp, ModalCaptureSpec { widget_id: "dialog.about", title, z_dialog: ZLayer::ModalDialog }, meta);
    report_from_capture(capture)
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
    egui::Frame::NONE
        .fill(tokens.surface_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            let edit_w = (spec.body_w - 16.0).max(80.0);
            let mut readonly_text = spec.content;
            let font = if spec.monospace {
                egui::FontId::monospace(tokens.metrics.font_ui_small_pt)
            } else {
                egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
            };
            let edit_resp = ui.add(
                egui::TextEdit::multiline(&mut readonly_text)
                    .id_salt(spec.text_widget_id)
                    .font(font)
                    .text_color(tokens.text_primary)
                    .background_color(tokens.surface_bg)
                    .frame(egui::Frame::NONE)
                    .desired_width(edit_w)
                    .desired_rows(spec.desired_rows),
            );
            FormCtx::modal(ui, tokens, meta).record_if_visible(
                &edit_resp,
                spec.text_widget_id,
                "textbox",
                spec.heading,
                None,
                Some(json!(spec.content)),
                true,
                None,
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
) -> AppModalFrameReport {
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

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        clear_copy_flags(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let modal_resp = egui::Modal::new(egui::Id::unique(("egui_shell_app_modal", "dialog.cite"))).backdrop_color(tokens.scrim).show(ctx, |ui| {
        ui.set_min_width(inner_w);
        ui.set_max_width(inner_w);
        ui.set_max_height(max_h);
        crate::egui_shell::ui_kit::apply_platform_scroll_style(ui, tokens);

        ui.horizontal(|ui| {
            ui.set_width(inner_w);
            ui.heading(title);
            if render_modal_close_x_button(ui, "dialog.cite.close", close_lbl, tokens, meta) {
                clear_copy_flags(ctx);
                intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
            }
        });
        ui.add_space(4.0);

        egui::ScrollArea::vertical()
            .id_salt("app_modal.cite.scroll")
            .max_height((max_h - 84.0).max(120.0))
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                ui.set_width(body_w);
                ui.set_max_width(body_w);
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
            });
    });

    if modal_resp.backdrop_response.clicked() {
        clear_copy_flags(ctx);
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    modal_resp.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Dialog, true, title));
    let capture =
        finalize_egui_modal_response(ctx, &modal_resp, ModalCaptureSpec { widget_id: "dialog.cite", title, z_dialog: ZLayer::ModalDialog }, meta);
    report_from_capture(capture)
}
