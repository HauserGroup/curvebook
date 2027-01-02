//! `About CurveBook`, `Cite CurveBook`, and shared modal header/card helpers.

use curvebook_doc::CURVEBOOK_CITATION;
use egui::{Context, Key, Stroke, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;

use super::super::form_ctx::FormCtx;
use super::super::icons::IconId;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{self, ModalFrameCtx, ModalScrollMode, ModalShellSpec, show_modal_shell};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::modal_bounds;

pub(super) fn format_about_version_line(version: &str, build_sha: Option<&str>) -> String {
    let short_sha = build_sha.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(12).collect::<String>());
    match short_sha {
        Some(sha) => format!("CurveBook {version} ({sha})"),
        None => format!("CurveBook {version}"),
    }
}

/// Hairline card edge stroke (`card_edge` in Light/Dark, `border` in HighContrast).
pub(super) fn modal_card_stroke(tokens: &Tokens) -> Stroke {
    Stroke::new(tokens.metrics.stroke_thin_pt, ui_kit::card_edge_color(tokens))
}

/// Distinctly muted secondary caption/description ink (`icon_ink_neutral` in Light/Dark —
/// WCAG AA `>= 5.0:1` on `surface_card` with clear separation from `text_primary` — and
/// `text_muted` in `HighContrast` for `>= 7:1` AAA).
pub(super) fn secondary_text_color(tokens: &Tokens) -> egui::Color32 {
    match tokens.mode {
        crate::theme::UiThemeMode::HighContrast => tokens.text_muted,
        crate::theme::UiThemeMode::Light | crate::theme::UiThemeMode::Dark => tokens.icon_ink_neutral,
    }
}

/// Subtle paper-tint inset (`surface_backdrop`) for read-only code snippets (`V1.2`, `V3.1`),
/// adding a `1 pt` structural border only in `HighContrast` (`V2.10`).
#[allow(clippy::cast_possible_truncation)]
pub(super) fn modal_code_well_frame(tokens: &Tokens, margin_pt: f32) -> egui::Frame {
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    let stroke = if is_hc { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
    egui::Frame::new()
        .fill(tokens.surface_backdrop)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::same(margin_pt as i8))
}

/// Clean white/dark card container on `surface_card` with a crisp `card_edge` border.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn modal_card_frame(tokens: &Tokens, margin_pt: f32) -> egui::Frame {
    egui::Frame::new()
        .fill(tokens.surface_card)
        .stroke(modal_card_stroke(tokens))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_lg))
        .inner_margin(egui::Margin::same(margin_pt as i8))
}

/// Paint single-line inline text cap-height-aligned to `row_h` so labels and `ui_kit::link_button`
/// share an exact baseline (`V4.11`, `V5.8`, `V6.7`).
pub(super) fn paint_inline_row_text(ui: &mut Ui, text: &str, font: egui::FontId, color: egui::Color32, row_h: f32) {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x, row_h), ui_kit::static_text_sense(ui));
    let y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley);
    ui_kit::paint_static_text(ui, &resp, egui::pos2(rect.left(), y), galley, color);
}

/// Specification for the shared header lockup across `About`, `Cite`, `Help & Feedback`, and `User Manual`.
pub(super) struct ModalHeaderSpec<'a> {
    pub(super) width: f32,
    pub(super) show_brand_mark: bool,
    pub(super) title: &'a str,
    pub(super) close_widget_id: &'a str,
    pub(super) close_label: &'a str,
}

/// Render a clean modal header with optional CurveBook brand mark (painted directly on
/// `surface_card`, no placeholder gray tile), title + subtitle lockup, and optically right-aligned
/// `×` close button whose glyph lines up cleanly with the cards' right edge.
pub(super) fn render_modal_header(
    ui: &mut Ui,
    spec: ModalHeaderSpec<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    render_subtitle: impl FnOnce(&mut Ui, &mut FrameInspectMeta),
) -> bool {
    let mut closed = false;
    let close_dim = tokens.metrics.min_hit_target_pt;
    // Optical bleed into the generous outer dialog margin so the `14 pt` `×` glyph aligns
    // cleanly with the cards' right edge while preserving the full `24×24` WCAG 2.5.8 target.
    let close_optical_outset = tokens.metrics.space_xs;
    let mark_size = crate::egui_shell::brand::WELCOME_MARK_SIZE;
    let mark_gap = tokens.metrics.space_lg;
    let close_gap = tokens.metrics.space_md;
    let mark_reserve = if spec.show_brand_mark { mark_size.x + mark_gap } else { 0.0 };
    let text_col_w = (spec.width - mark_reserve - (close_dim - close_optical_outset) - close_gap).max(120.0);
    let header_h = if spec.show_brand_mark {
        tokens.metrics.line_height_ui_title_pt + tokens.metrics.min_hit_target_pt
    } else {
        tokens.metrics.line_height_ui_title_pt + tokens.metrics.line_height_ui_small_pt + tokens.metrics.space_xxs
    };

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(spec.width, header_h), egui::Sense::hover());

    let mut left_x = row_rect.left();
    if spec.show_brand_mark {
        let mark_slot = egui::Rect::from_min_size(egui::pos2(left_x, row_rect.top()), Vec2::new(mark_size.x, header_h));
        let mark_rect = egui::Rect::from_center_size(mark_slot.center(), mark_size);
        crate::egui_shell::brand::paint_mark(ui, mark_rect);
        left_x += mark_size.x + mark_gap;
    }

    let text_rect = egui::Rect::from_min_size(egui::pos2(left_x, row_rect.top()), Vec2::new(text_col_w, header_h));
    ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect).layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
        ui.set_min_width(text_col_w);
        ui.set_max_width(text_col_w);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(
            egui::RichText::new(spec.title)
                .font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens))
                .line_height(Some(tokens.metrics.line_height_ui_title_pt))
                .color(tokens.text_strong),
        );
        render_subtitle(ui, meta);
    });

    let close_rect = egui::Rect::from_min_size(
        egui::pos2(row_rect.right() - close_dim + close_optical_outset, row_rect.top() - tokens.metrics.space_xxs),
        Vec2::splat(close_dim),
    );
    let close_alloc = ui.interact(close_rect, ui.scope_id().with(spec.close_widget_id), egui::Sense::click());
    let close_resp = ui_kit::paint_icon_button_named(ui, close_alloc, IconId::X, spec.close_label, spec.close_label, false);
    FormCtx::modal(ui, tokens, meta).record_if_visible(&close_resp, FrameInspectEntryInput::new(spec.close_widget_id, "button", spec.close_label));
    if close_resp.clicked() {
        closed = true;
    }

    closed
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
    let (inner_w, max_h, _) = modal_bounds(ctx, 476.0);
    let build_sha = option_env!("CURVEBOOK_BUILD_SHA");
    let version_line = format_about_version_line(env!("CARGO_PKG_VERSION"), build_sha);
    let version_short = version_line.trim_start_matches("CurveBook ").to_owned();

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_app_modal", "dialog.about")), "dialog.about", title);
    spec.scroll_id_salt = Some(egui::Id::unique("app_modal.about.scroll"));
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, max_h);
    spec.render_default_title = false;
    spec.header_bottom_space = 0.0;
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: 0.0, always_visible: false };
    let header_reserve =
        tokens.metrics.line_height_ui_title_pt + tokens.metrics.min_hit_target_pt + tokens.metrics.space_md * 2.0 + tokens.metrics.space_lg * 3.0;
    spec.scroll_max_height = Some((max_h - header_reserve).max(96.0));

    let outer_pad = tokens.metrics.space_xs;
    #[allow(clippy::cast_possible_truncation)]
    let outer_pad_i8 = outer_pad as i8;
    let content_w = (inner_w - outer_pad * 2.0).max(160.0);
    let muted_ink = secondary_text_color(tokens);

    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        intents,
        |ui, meta, intents| {
            // 1. Clean branded header lockup directly on the modal surface (`V4.10`).
            egui::Frame::NONE.inner_margin(egui::Margin { left: outer_pad_i8, right: outer_pad_i8, top: outer_pad_i8, bottom: 0 }).show(ui, |ui| {
                ui.set_width(content_w);
                let closed = render_modal_header(
                    ui,
                    ModalHeaderSpec {
                        width: content_w,
                        show_brand_mark: true,
                        title: "CurveBook",
                        close_widget_id: "dialog.about.close",
                        close_label: close_lbl,
                    },
                    tokens,
                    meta,
                    |ui, meta| {
                        let row_h = tokens.metrics.min_hit_target_pt;
                        let meta_font = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
                        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
                            paint_inline_row_text(ui, &version_short, meta_font.clone(), muted_ink, row_h);
                            paint_inline_row_text(ui, "·", meta_font, muted_ink, row_h);
                            let releases_lbl = tr(locale, "dialog.about.releases");
                            let releases_link_lbl = format!("{releases_lbl} ↗");
                            let mut rel_spec = ui_kit::LinkButtonSpec::new("dialog.about.releases_link", &releases_link_lbl, ZLayer::ModalDialog);
                            rel_spec.font_size = tokens.metrics.font_ui_small_pt;
                            rel_spec.pad_x = tokens.metrics.space_xxs;
                            rel_spec.min_height = row_h;
                            rel_spec.tooltip = Some(ui_kit::TooltipSpec {
                                title: releases_lbl,
                                shortcut: None,
                                summary: Some(crate::os_integration::RELEASES_WEBSITE_URL),
                                disabled_reason: None,
                            });
                            rel_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                            if ui_kit::link_button(ui, tokens, meta, rel_spec).clicked() {
                                intents.push(UiIntent::OpenReleasesWebsite);
                            }
                        });
                    },
                );
                if closed {
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
                ui.add_space(tokens.metrics.space_lg);
            });
        },
        |ui, scroll_w, _h, meta, intents| {
            let body_w = (scroll_w - outer_pad * 2.0).max(160.0);
            egui::Frame::NONE
                .inner_margin(egui::Margin { left: outer_pad_i8, right: outer_pad_i8, top: 0, bottom: outer_pad_i8 })
                .show(ui, |ui| {
                    ui.set_width(body_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // 2. Quiet divider below header (`V6.2`).
                    let (hdr_div, _) = ui.allocate_exact_size(Vec2::new(body_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
                    ui_kit::paint_hline_snapped(
                        ui.painter(),
                        hdr_div.left(),
                        hdr_div.right(),
                        hdr_div.center().y,
                        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                    );
                    ui.add_space(tokens.metrics.space_xl);

                    // 3. Personal author letter/note directly on the clean white modal paper with a
                    //    delicate `1 pt` left margin rule (`V1.2`, `V3.1`, `V6.4`).
                    let rule_inset = tokens.metrics.space_xs;
                    let rule_w = tokens.metrics.stroke_thin_pt;
                    let letter_pad_left = rule_inset + rule_w + tokens.metrics.space_xl;
                    let letter_pad_right = tokens.metrics.space_md;
                    let letter_w = (body_w - letter_pad_left - letter_pad_right).max(120.0);
                    #[allow(clippy::cast_possible_truncation)]
                    let letter_resp = egui::Frame::NONE
                        .inner_margin(egui::Margin {
                            left: letter_pad_left as i8,
                            right: letter_pad_right as i8,
                            top: tokens.metrics.space_xs as i8,
                            bottom: tokens.metrics.space_xs as i8,
                        })
                        .show(ui, |ui| {
                            ui.set_width(letter_w);
                            ui.spacing_mut().item_spacing.y = 0.0;

                            ui.label(
                                egui::RichText::new("Hey,")
                                    .size(tokens.metrics.font_ui_body_pt)
                                    .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                    .italics()
                                    .color(tokens.text_strong),
                            );
                            ui.add_space(tokens.metrics.space_md);
                            ui_kit::wrapped_prose(
                                ui,
                                egui::RichText::new(
                                    "Thanks for using CurveBook. I hope you have as much fun using it as I have building it. After all, science should be fun, free, and open. If you find it useful, find a bug, or find yourself missing a feature, then shoot me an email.",
                                )
                                .size(tokens.metrics.font_ui_body_pt)
                                .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                .italics()
                                .color(tokens.text_primary),
                            );

                            ui.add_space(tokens.metrics.space_xl);

                            // Letter sign-off aligned right (`— Jakob · jakob@curvebook.org`).
                            let sig_row_h = tokens.metrics.min_hit_target_pt;
                            let sig_font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
                            ui.allocate_ui_with_layout(
                                Vec2::new(letter_w, sig_row_h),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
                                    let mut mail_spec =
                                        ui_kit::LinkButtonSpec::new("dialog.about.help_email", "jakob@curvebook.org", ZLayer::ModalDialog);
                                    mail_spec.font_size = tokens.metrics.font_ui_body_pt;
                                    mail_spec.pad_x = tokens.metrics.space_xxs;
                                    mail_spec.min_height = sig_row_h;
                                    mail_spec.tooltip = Some(ui_kit::TooltipSpec {
                                        title: tr(locale, "dialog.about.email_tooltip"),
                                        shortcut: None,
                                        summary: Some(crate::os_integration::HELP_MAILTO_URL),
                                        disabled_reason: None,
                                    });
                                    mail_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                                    if ui_kit::link_button(ui, tokens, meta, mail_spec).clicked() {
                                        intents.push(UiIntent::OpenHelpEmail);
                                    }
                                    paint_inline_row_text(ui, "·", sig_font.clone(), muted_ink, sig_row_h);
                                    paint_inline_row_text(ui, "— Jakob", sig_font, tokens.text_strong, sig_row_h);
                                },
                            );
                        });
                    let letter_rect = letter_resp.response.rect;
                    ui_kit::paint_vline_snapped(
                        ui.painter(),
                        letter_rect.left() + rule_inset,
                        letter_rect.top() + tokens.metrics.space_xs,
                        letter_rect.bottom() - tokens.metrics.space_xs,
                        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                    );

                    ui.add_space(tokens.metrics.space_xl);
                    let (div_rect, _) = ui.allocate_exact_size(Vec2::new(body_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
                    ui_kit::paint_hline_snapped(
                        ui.painter(),
                        div_rect.left(),
                        div_rect.right(),
                        div_rect.center().y,
                        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                    );
                    ui.add_space(tokens.metrics.space_md);

                    // 4. Footer: License flush left, standardized `GitHub ↗` link flush right to `body_w`.
                    let footer_h = tokens.metrics.min_hit_target_pt;
                    let footer_font = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
                    ui.allocate_ui_with_layout(Vec2::new(body_w, footer_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_width(body_w);
                        ui.spacing_mut().item_spacing.x = 0.0;
                        paint_inline_row_text(ui, "© 2026 CurveBook Contributors · MIT OR Apache-2.0", footer_font, muted_ink, footer_h);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let gh_lbl = tr(locale, "dialog.about.github");
                            let gh_link_lbl = format!("{gh_lbl} ↗");
                            let mut gh_spec = ui_kit::LinkButtonSpec::new("dialog.about.github_link", &gh_link_lbl, ZLayer::ModalDialog);
                            gh_spec.font_size = tokens.metrics.font_ui_small_pt;
                            gh_spec.pad_x = 0.0;
                            gh_spec.min_height = footer_h;
                            gh_spec.tooltip = Some(ui_kit::TooltipSpec {
                                title: gh_lbl,
                                shortcut: None,
                                summary: Some(CURVEBOOK_CITATION.repository_url),
                                disabled_reason: None,
                            });
                            gh_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                            if ui_kit::link_button(ui, tokens, meta, gh_spec).clicked() {
                                intents.push(UiIntent::OpenRepositoryUrl);
                            }
                        });
                    });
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

/// Balanced secondary copy button shared by `Copy reference` and `Copy BibTeX` (`V3.6`, `V7.2`).
fn paint_cite_copy_button(ui: &mut Ui, widget_id: &str, label: &str, copied: bool, tokens: &Tokens, meta: &mut FrameInspectMeta) -> egui::Response {
    let font = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
    let measure = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), tokens.text_strong);
    let icon_sz = tokens.metrics.font_ui_body_pt;
    let pad_x = tokens.metrics.space_lg;
    let gap = tokens.metrics.space_xs;
    let btn_w = (pad_x * 2.0 + icon_sz + gap + measure.size().x).max(tokens.metrics.min_hit_target_pt);
    let btn_h = tokens.metrics.min_toolbar_target_pt;
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(btn_w, btn_h), egui::Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;

    let bg = if resp.is_pointer_button_down_on() {
        tokens.pressed_bg
    } else if resp.hovered() {
        tokens.hover_bg
    } else {
        tokens.button_bg
    };
    let fg = tokens.text_strong;
    let stroke = if resp.has_focus() {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if is_hc {
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
    } else {
        // Canonical `V3.6` inline action hairline so copy buttons read unmistakably as clickable
        // controls at rest on Light/Dark modal paper (`V3.6` exception 3, `V7`).
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider)
    };

    ui_kit::paint_rect_snapped(ui.painter(), rect, egui::CornerRadius::same(tokens.metrics.radius_md), bg, stroke, egui::StrokeKind::Inside);
    let text_galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let icon = if copied { IconId::Check } else { IconId::Copy };
    let icon_center = egui::pos2(rect.left() + pad_x + icon_sz * 0.5, rect.center().y);
    crate::egui_shell::icons::paint_icon_at(ui.painter(), icon_center, icon_sz, icon, crate::egui_shell::icons::IconWeight::Regular, fg);
    let text_y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &text_galley);
    let text_pos = egui::pos2(rect.left() + pad_x + icon_sz + gap, text_y);
    ui.painter().galley(text_pos, text_galley, fg);

    let a11y = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, a11y.clone()));
    FormCtx::modal(ui, tokens, meta).record_if_visible(&resp, FrameInspectEntryInput::new(widget_id, "button", label));
    resp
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
    let (inner_w, max_h, _) = modal_bounds(ctx, 536.0);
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
    spec.render_default_title = false;
    spec.header_bottom_space = 0.0;
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: 0.0, always_visible: false };
    let header_reserve =
        tokens.metrics.line_height_ui_title_pt + tokens.metrics.min_hit_target_pt + tokens.metrics.space_md * 2.0 + tokens.metrics.space_lg * 3.0;
    spec.scroll_max_height = Some((max_h - header_reserve).max(96.0));

    let link_lbl = if CURVEBOOK_CITATION.concept_doi.is_some() {
        format!("{} ↗", tr(locale, "dialog.cite.zenodo_doi"))
    } else {
        format!("{} ↗", tr(locale, "dialog.cite.repository"))
    };
    let outer_pad = tokens.metrics.space_xs;
    #[allow(clippy::cast_possible_truncation)]
    let outer_pad_i8 = outer_pad as i8;
    let content_w = (inner_w - outer_pad * 2.0).max(160.0);
    let muted_ink = secondary_text_color(tokens);

    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        intents,
        |ui, meta, intents| {
            egui::Frame::NONE.inner_margin(egui::Margin { left: outer_pad_i8, right: outer_pad_i8, top: outer_pad_i8, bottom: 0 }).show(ui, |ui| {
                ui.set_width(content_w);
                let closed = render_modal_header(
                    ui,
                    ModalHeaderSpec { width: content_w, show_brand_mark: false, title, close_widget_id: "dialog.cite.close", close_label: close_lbl },
                    tokens,
                    meta,
                    |ui, meta| {
                        let row_h = tokens.metrics.min_hit_target_pt;
                        let meta_font = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
                        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
                            let ver_str = tr(locale, "dialog.cite.version").replace("{version}", version);
                            paint_inline_row_text(ui, &ver_str, meta_font.clone(), muted_ink, row_h);
                            paint_inline_row_text(ui, "·", meta_font, muted_ink, row_h);
                            let mut link_spec = ui_kit::LinkButtonSpec::new("dialog.cite.external_link", &link_lbl, ZLayer::ModalDialog);
                            link_spec.font_size = tokens.metrics.font_ui_small_pt;
                            link_spec.pad_x = tokens.metrics.space_xxs;
                            link_spec.min_height = row_h;
                            link_spec.tooltip = Some(ui_kit::TooltipSpec {
                                title: tr(locale, "dialog.cite.open_link"),
                                shortcut: None,
                                summary: Some(&citation_url),
                                disabled_reason: None,
                            });
                            link_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
                            if ui_kit::link_button(ui, tokens, meta, link_spec).clicked() {
                                intents.push(UiIntent::OpenCitationUrl);
                            }
                        });
                    },
                );
                if closed {
                    clear_copy_flags(ui.ctx());
                    intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
                ui.add_space(tokens.metrics.space_lg);
            });
        },
        |ui, scroll_w, _h, meta, _intents| {
            let body_w = (scroll_w - outer_pad * 2.0).max(160.0);
            egui::Frame::NONE.inner_margin(egui::Margin { left: outer_pad_i8, right: outer_pad_i8, top: 0, bottom: outer_pad_i8 }).show(ui, |ui| {
                ui.set_width(body_w);
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_h = tokens.metrics.min_toolbar_target_pt;
                let heading_font = crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens);
                let well_pad = tokens.metrics.space_md;
                let well_inner_w = (body_w - well_pad * 2.0).max(100.0);
                let modal_bg = if tokens.dark { tokens.surface_card } else { tokens.panel_bg };

                // Quiet divider below header (`V6.2`).
                let (hdr_div, _) = ui.allocate_exact_size(Vec2::new(body_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
                ui_kit::paint_hline_snapped(
                    ui.painter(),
                    hdr_div.left(),
                    hdr_div.right(),
                    hdr_div.center().y,
                    Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                );
                ui.add_space(tokens.metrics.space_lg);

                // 1. Plain-text reference directly on the crisp modal paper (`DP3` ink-on-paper, `V1.2`).
                let ref_heading = tr(locale, "dialog.cite.reference_heading");
                ui.allocate_ui_with_layout(Vec2::new(body_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    paint_inline_row_text(ui, ref_heading, heading_font.clone(), tokens.text_strong, row_h);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let copied = ui.ctx().data(|d| d.get_temp::<bool>(ref_copied_id).unwrap_or(false));
                        let lbl = if copied { tr(locale, "dialog.cite.copied") } else { tr(locale, "dialog.cite.copy_reference") };
                        let resp = paint_cite_copy_button(ui, "dialog.cite.copy_reference", lbl, copied, tokens, meta);
                        if resp.clicked() && !ui.ctx().will_discard() {
                            let status = app
                                .write_clipboard_text(&reference)
                                .unwrap_or_else(|err| crate::os_integration::OsAdapterStatus::unavailable("os-pasteboard", err));
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(ref_copied_id, status.available);
                                d.insert_temp(unavail_id, !status.available);
                            });
                        }
                    });
                });

                ui.add_space(tokens.metrics.space_md);

                let mut readonly_ref = reference.as_str();
                let edit_resp = ui.add(
                    ui_kit::multiline_text_edit(&mut readonly_ref)
                        .id_salt("dialog.cite.reference_text")
                        .font(egui::FontId::proportional(tokens.metrics.font_ui_body_pt))
                        .text_color(tokens.text_primary)
                        .background_color(modal_bg)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .desired_width(body_w)
                        .desired_rows(2),
                );
                let ak_ref = ref_heading.to_owned();
                edit_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_ref.clone()));
                FormCtx::modal(ui, tokens, meta).record_if_visible(
                    &edit_resp,
                    FrameInspectEntryInput::new("dialog.cite.reference_text", "textbox", ref_heading).value(Some(json!(reference))),
                );

                ui.add_space(tokens.metrics.space_xs);
                ui.label(
                    egui::RichText::new(tr(locale, "dialog.cite.plain_text_hint"))
                        .size(tokens.metrics.font_ui_small_pt)
                        .line_height(Some(tokens.metrics.line_height_ui_small_pt))
                        .color(muted_ink),
                );

                ui.add_space(tokens.metrics.space_lg);
                let (sec_div, _) = ui.allocate_exact_size(Vec2::new(body_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
                ui_kit::paint_hline_snapped(
                    ui.painter(),
                    sec_div.left(),
                    sec_div.right(),
                    sec_div.center().y,
                    Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                );
                ui.add_space(tokens.metrics.space_lg);

                // 2. BibTeX section with subtle `surface_backdrop` code inset (`V1.2`, `V3.1`).
                let bib_heading = tr(locale, "dialog.cite.bibtex_heading");
                ui.allocate_ui_with_layout(Vec2::new(body_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    paint_inline_row_text(ui, bib_heading, heading_font, tokens.text_strong, row_h);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let copied = ui.ctx().data(|d| d.get_temp::<bool>(bib_copied_id).unwrap_or(false));
                        let lbl = if copied { tr(locale, "dialog.cite.copied") } else { tr(locale, "dialog.cite.copy_bibtex") };
                        let resp = paint_cite_copy_button(ui, "dialog.cite.copy_bibtex", lbl, copied, tokens, meta);
                        if resp.clicked() && !ui.ctx().will_discard() {
                            let status = app
                                .write_clipboard_text(&bibtex)
                                .unwrap_or_else(|err| crate::os_integration::OsAdapterStatus::unavailable("os-pasteboard", err));
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(bib_copied_id, status.available);
                                d.insert_temp(unavail_id, !status.available);
                            });
                        }
                    });
                });

                ui.add_space(tokens.metrics.space_md);

                modal_code_well_frame(tokens, well_pad).show(ui, |ui| {
                    ui.set_width(well_inner_w);
                    let mut readonly_bib = bibtex.as_str();
                    let edit_resp = ui.add(
                        ui_kit::multiline_text_edit(&mut readonly_bib)
                            .id_salt("dialog.cite.bibtex_text")
                            .font(egui::FontId::monospace(tokens.metrics.font_ui_small_pt))
                            .text_color(tokens.text_primary)
                            .background_color(tokens.surface_backdrop)
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .desired_width(well_inner_w)
                            .desired_rows(7),
                    );
                    let ak_bib = bib_heading.to_owned();
                    edit_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_bib.clone()));
                    FormCtx::modal(ui, tokens, meta).record_if_visible(
                        &edit_resp,
                        FrameInspectEntryInput::new("dialog.cite.bibtex_text", "textbox", bib_heading).value(Some(json!(bibtex))),
                    );
                });

                if ctx.data(|d| d.get_temp::<bool>(unavail_id).unwrap_or(false)) {
                    ui.add_space(tokens.metrics.space_md);
                    ui.label(
                        egui::RichText::new(tr(locale, "dialog.cite.clipboard_unavailable")).size(tokens.metrics.font_ui_small_pt).color(muted_ink),
                    );
                }
            });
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
