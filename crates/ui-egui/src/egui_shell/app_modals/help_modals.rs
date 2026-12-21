//! `Help & Feedback` and offline `User Manual` modals sharing the clean card layout.

use egui::{Stroke, Ui, Vec2};

use crate::UiApp;
use crate::inspect::ZLayer;

use super::super::icons::IconId;
use super::super::ui_kit;
use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::about_cite::{ModalHeaderSpec, format_about_version_line, modal_card_frame, modal_card_stroke, render_modal_header, secondary_text_color};

const HELP_ENV_COPIED_KEY: (&str, &str) = ("egui_shell_app_modal", "dialog.help.env_copied");

pub(super) fn format_env_info() -> String {
    let version_line = format_about_version_line(env!("CARGO_PKG_VERSION"), option_env!("CURVEBOOK_BUILD_SHA"));
    format!("{version_line}\nOS: {} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

pub(super) fn clear_help_links_ephemeral_state(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(HELP_ENV_COPIED_KEY), false));
}

struct ResourceCard<'a> {
    widget_id: &'a str,
    icon: IconId,
    badge: Option<&'a str>,
    title: &'a str,
    description: &'a str,
    tooltip_url: &'a str,
    intent: UiIntent,
}

fn layout_wrapped_body(painter: &egui::Painter, text: &str, color: egui::Color32, max_w: f32, tokens: &Tokens) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(tokens.metrics.font_ui_body_pt),
            color,
            line_height: Some(tokens.metrics.line_height_ui_body_pt),
            ..Default::default()
        },
    );
    job.wrap.max_width = max_w.max(40.0);
    painter.layout_job(job)
}

fn measure_resource_card_height(ui: &Ui, card: &ResourceCard<'_>, width: f32, tokens: &Tokens) -> f32 {
    let pad = tokens.metrics.space_lg;
    let text_w = (width - pad * 2.0).max(60.0);
    let top_row_h = tokens.metrics.space_xl + tokens.metrics.space_xs;
    let (title_galley, _) = ui_kit::elided_galley(
        ui.painter(),
        card.title,
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        tokens.text_strong,
        text_w,
        false,
    );
    let desc_galley = layout_wrapped_body(ui.painter(), card.description, secondary_text_color(tokens), text_w, tokens);
    (pad * 2.0 + top_row_h + tokens.metrics.space_md + title_galley.size().y + tokens.metrics.space_xs + desc_galley.size().y).ceil()
}

fn render_resource_card(
    ui: &mut Ui,
    card: ResourceCard<'_>,
    width: f32,
    height: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    let muted_ink = secondary_text_color(tokens);

    let bg = if pressed {
        tokens.pressed_bg
    } else if hovered {
        tokens.hover_bg
    } else {
        tokens.surface_card
    };
    let stroke = if resp.has_focus() {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if is_hc || hovered || pressed {
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
    } else {
        modal_card_stroke(tokens)
    };
    ui_kit::paint_rect_snapped(ui.painter(), rect, egui::CornerRadius::same(tokens.metrics.radius_lg), bg, stroke, egui::StrokeKind::Inside);

    let pad = tokens.metrics.space_lg;
    let top_row_h = tokens.metrics.space_xl + tokens.metrics.space_xs;
    let top_row_rect =
        egui::Rect::from_min_size(egui::pos2(rect.left() + pad, rect.top() + pad), Vec2::new((width - pad * 2.0).max(40.0), top_row_h));

    // Monochrome utility icon on the left (`V2.2`).
    let icon_sz = tokens.metrics.space_xl;
    let icon_col = if is_hc || hovered { tokens.text_strong } else { tokens.icon };
    crate::egui_shell::icons::paint_icon_at(
        ui.painter(),
        egui::pos2(top_row_rect.left() + icon_sz * 0.5, top_row_rect.center().y),
        icon_sz,
        card.icon,
        crate::egui_shell::icons::IconWeight::Regular,
        icon_col,
    );

    // Standardized `↗` external-link indicator on the top-right + optional version pill.
    let arrow_col = if hovered { tokens.text_strong } else { muted_ink };
    let arrow_galley = ui.painter().layout_no_wrap(String::from("↗"), egui::FontId::proportional(tokens.metrics.font_ui_body_pt), arrow_col);
    let arrow_x = top_row_rect.right() - arrow_galley.size().x;
    let arrow_y = ui_kit::centered_singleline_text_y(ui.painter(), top_row_rect, &arrow_galley);
    ui.painter().galley(egui::pos2(arrow_x, arrow_y), arrow_galley, arrow_col);

    if let Some(badge_txt) = card.badge {
        let pill_galley = ui.painter().layout_no_wrap(badge_txt.to_owned(), egui::FontId::proportional(tokens.metrics.font_ui_small_pt), muted_ink);
        let pill_w = pill_galley.size().x + tokens.metrics.space_lg;
        let pill_h = top_row_h;
        let pill_rect =
            egui::Rect::from_min_size(egui::pos2(arrow_x - tokens.metrics.space_md - pill_w, top_row_rect.top()), Vec2::new(pill_w, pill_h));
        ui_kit::paint_rect_snapped(
            ui.painter(),
            pill_rect,
            egui::CornerRadius::same(tokens.metrics.radius_sm),
            tokens.surface_backdrop,
            modal_card_stroke(tokens),
            egui::StrokeKind::Inside,
        );
        let ppp = ui.painter().pixels_per_point();
        let pill_text_y = ui_kit::snap_px(pill_rect.center().y - pill_galley.size().y * 0.5, ppp);
        ui.painter().galley(egui::pos2(pill_rect.center().x - pill_galley.size().x * 0.5, pill_text_y), pill_galley, muted_ink);
    }

    // Section title (`13 pt` Semibold) + wrapped body description (`13 pt` regular, clearly muted).
    let text_w = (rect.width() - pad * 2.0).max(60.0);
    let title_y = top_row_rect.bottom() + tokens.metrics.space_md;
    let (title_galley, _) = ui_kit::elided_galley(
        ui.painter(),
        card.title,
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        tokens.text_strong,
        text_w,
        false,
    );
    let desc_galley = layout_wrapped_body(ui.painter(), card.description, muted_ink, text_w, tokens);
    let clip = ui.painter().with_clip_rect(rect.shrink(tokens.metrics.space_xs));
    clip.galley(egui::pos2(rect.left() + pad, title_y), title_galley.clone(), tokens.text_strong);
    clip.galley(egui::pos2(rect.left() + pad, title_y + title_galley.size().y + tokens.metrics.space_xs), desc_galley, muted_ink);

    let a11y = format!("{} (opens in browser)", card.title);
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Link, true, a11y.clone()));
    let tip_summary = format!("Opens {}", card.tooltip_url);
    let resp = ui_kit::show_tooltip(
        &resp,
        tokens,
        ui_kit::TooltipSpec { title: card.title, shortcut: None, summary: Some(&tip_summary), disabled_reason: None },
    );
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: card.widget_id,
            role: "link",
            label: card.title,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
    if resp.clicked() {
        intents.push(card.intent);
    }
}

enum SupportRowIcon {
    Catalog(IconId),
    MailEnvelope,
}

/// Paint a crisp, pixel-snapped vector mail envelope icon balanced in visual weight with the
/// `16 pt` GitHub mark (`V6.7`, `V8.2`).
fn paint_mail_envelope_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, color: egui::Color32) {
    let ppp = painter.pixels_per_point();
    let w = ui_kit::snap_px(size * 0.94, ppp);
    let h = ui_kit::snap_px(size * 0.72, ppp);
    let rect = ui_kit::snap_rect_px(egui::Rect::from_center_size(center, Vec2::new(w, h)), ppp);
    let stroke = Stroke::new(ui_kit::snap_stroke_px(1.5, ppp), color);
    painter.rect_stroke(rect, egui::CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
    let flap_inset_x = stroke.width * 0.75;
    let flap_top_y = rect.top() + stroke.width * 0.85;
    let apex_y = ui_kit::snap_px(rect.center().y + h * 0.08, ppp);
    painter.add(egui::Shape::line(
        vec![
            egui::pos2(rect.left() + flap_inset_x, flap_top_y),
            egui::pos2(rect.center().x, apex_y),
            egui::pos2(rect.right() - flap_inset_x, flap_top_y),
        ],
        stroke,
    ));
}

struct SupportRow<'a> {
    widget_id: &'a str,
    icon: SupportRowIcon,
    title: &'a str,
    subtitle: &'a str,
    tooltip_url: &'a str,
    intent: UiIntent,
}

fn render_support_row(ui: &mut Ui, row: SupportRow<'_>, width: f32, tokens: &Tokens, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let pad_x = tokens.metrics.space_md;
    let pad_y = tokens.metrics.space_md;
    let icon_sz = tokens.metrics.space_xl;
    let icon_gap = tokens.metrics.space_lg;
    let muted_ink = secondary_text_color(tokens);
    let arrow_galley_m = ui.painter().layout_no_wrap(String::from("↗"), egui::FontId::proportional(tokens.metrics.font_ui_body_pt), muted_ink);
    let text_left_off = pad_x + icon_sz + icon_gap;
    let text_max_w = (width - text_left_off - pad_x - arrow_galley_m.size().x - tokens.metrics.space_md).max(40.0);

    let (title_galley, _) = ui_kit::elided_galley(
        ui.painter(),
        row.title,
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        tokens.text_strong,
        text_max_w,
        false,
    );
    let (sub_galley, _) =
        ui_kit::elided_galley(ui.painter(), row.subtitle, egui::FontId::proportional(tokens.metrics.font_ui_small_pt), muted_ink, text_max_w, false);
    let text_block_h = title_galley.size().y + tokens.metrics.space_xxs + sub_galley.size().y;
    let row_h = (text_block_h + pad_y * 2.0).max(tokens.metrics.min_hit_target_pt * 2.0);

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, row_h), egui::Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;

    let bg = if pressed {
        tokens.pressed_bg
    } else if hovered {
        tokens.hover_bg
    } else {
        egui::Color32::TRANSPARENT
    };
    let stroke = if resp.has_focus() {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if is_hc && (hovered || pressed) {
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
    } else {
        Stroke::NONE
    };
    if bg != egui::Color32::TRANSPARENT || stroke != Stroke::NONE {
        let row_radius = ui_kit::nested_corner_radius(tokens.metrics.radius_lg, tokens.metrics.space_xs, tokens);
        ui_kit::paint_rect_snapped(ui.painter(), rect, row_radius, bg, stroke, egui::StrokeKind::Inside);
    }

    let icon_center = egui::pos2(rect.left() + pad_x + icon_sz * 0.5, rect.center().y);
    let icon_fg = if is_hc || hovered { tokens.text_strong } else { tokens.icon };
    match row.icon {
        SupportRowIcon::Catalog(id) => {
            crate::egui_shell::icons::paint_icon_at(ui.painter(), icon_center, icon_sz, id, crate::egui_shell::icons::IconWeight::Regular, icon_fg);
        }
        SupportRowIcon::MailEnvelope => {
            paint_mail_envelope_icon(ui.painter(), icon_center, icon_sz, icon_fg);
        }
    }

    let text_left = rect.left() + text_left_off;
    let arrow_col = if hovered { tokens.text_strong } else { muted_ink };
    let arrow_galley = ui.painter().layout_no_wrap(String::from("↗"), egui::FontId::proportional(tokens.metrics.font_ui_body_pt), arrow_col);
    let arrow_x = rect.right() - pad_x - arrow_galley.size().x;
    let arrow_y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &arrow_galley);

    let y0 = rect.center().y - text_block_h * 0.5;
    let clip = ui.painter().with_clip_rect(rect.shrink(tokens.metrics.space_xxs));
    clip.galley(egui::pos2(text_left, y0), title_galley.clone(), tokens.text_strong);
    clip.galley(egui::pos2(text_left, y0 + title_galley.size().y + tokens.metrics.space_xxs), sub_galley, muted_ink);
    clip.galley(egui::pos2(arrow_x, arrow_y), arrow_galley, arrow_col);

    let a11y = format!("{} (opens in browser)", row.title);
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Link, true, a11y.clone()));
    let tip_summary = format!("Opens {}", row.tooltip_url);
    let resp = ui_kit::show_tooltip(
        &resp,
        tokens,
        ui_kit::TooltipSpec { title: row.title, shortcut: None, summary: Some(&tip_summary), disabled_reason: None },
    );
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: row.widget_id,
            role: "link",
            label: row.title,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
    if resp.clicked() {
        intents.push(row.intent);
    }
}

fn render_copy_env_row(ui: &mut Ui, app: &UiApp, width: f32, tokens: &Tokens, meta: &mut FrameInspectMeta) {
    let copied_id = egui::Id::unique(HELP_ENV_COPIED_KEY);
    let copied = ui.ctx().data(|d| d.get_temp::<bool>(copied_id).unwrap_or(false));
    let title = if copied { "Copied environment info" } else { "Copy environment info" };
    let version_line = format_about_version_line(env!("CARGO_PKG_VERSION"), option_env!("CURVEBOOK_BUILD_SHA"));
    let subtitle = format!("{version_line} · {} ({})", std::env::consts::OS, std::env::consts::ARCH);
    let trailing_text = if copied { "Copied" } else { "Copy" };

    let pad_x = tokens.metrics.space_md;
    let pad_y = tokens.metrics.space_md;
    let icon_sz = tokens.metrics.space_xl;
    let icon_gap = tokens.metrics.space_lg;
    let muted_ink = secondary_text_color(tokens);
    let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;
    let trailing_font = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
    let trailing_m = ui.painter().layout_no_wrap(trailing_text.to_owned(), trailing_font.clone(), muted_ink);
    let text_left_off = pad_x + icon_sz + icon_gap;
    let text_max_w = (width - text_left_off - pad_x - trailing_m.size().x - tokens.metrics.space_md).max(40.0);

    let title_col = if copied && !is_hc { tokens.link_green } else { tokens.text_strong };
    let (title_galley, _) =
        ui_kit::elided_galley(ui.painter(), title, crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens), title_col, text_max_w, false);
    let (sub_galley, _) =
        ui_kit::elided_galley(ui.painter(), &subtitle, egui::FontId::proportional(tokens.metrics.font_ui_small_pt), muted_ink, text_max_w, false);
    let text_block_h = title_galley.size().y + tokens.metrics.space_xxs + sub_galley.size().y;
    let row_h = (text_block_h + pad_y * 2.0).max(tokens.metrics.min_hit_target_pt * 2.0);

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(width, row_h), egui::Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();

    let bg = if pressed {
        tokens.pressed_bg
    } else if hovered {
        tokens.hover_bg
    } else {
        egui::Color32::TRANSPARENT
    };
    let stroke = if resp.has_focus() {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if is_hc && (hovered || pressed) {
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
    } else {
        Stroke::NONE
    };
    if bg != egui::Color32::TRANSPARENT || stroke != Stroke::NONE {
        let row_radius = ui_kit::nested_corner_radius(tokens.metrics.radius_lg, tokens.metrics.space_xs, tokens);
        ui_kit::paint_rect_snapped(ui.painter(), rect, row_radius, bg, stroke, egui::StrokeKind::Inside);
    }

    let icon_center = egui::pos2(rect.left() + pad_x + icon_sz * 0.5, rect.center().y);
    let icon_id = if copied { IconId::Check } else { IconId::Copy };
    let icon_fg = if copied && !is_hc {
        tokens.link_green
    } else if is_hc || hovered {
        tokens.text_strong
    } else {
        tokens.icon
    };
    crate::egui_shell::icons::paint_icon_at(ui.painter(), icon_center, icon_sz, icon_id, crate::egui_shell::icons::IconWeight::Regular, icon_fg);

    let text_left = rect.left() + text_left_off;
    let trailing_col = if copied && !is_hc {
        tokens.link_green
    } else if hovered || is_hc {
        tokens.text_strong
    } else {
        muted_ink
    };
    let trailing_galley = ui.painter().layout_no_wrap(trailing_text.to_owned(), trailing_font, trailing_col);
    let trailing_x = rect.right() - pad_x - trailing_galley.size().x;
    let trailing_y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &trailing_galley);

    let y0 = rect.center().y - text_block_h * 0.5;
    let clip = ui.painter().with_clip_rect(rect.shrink(tokens.metrics.space_xxs));
    clip.galley(egui::pos2(text_left, y0), title_galley.clone(), title_col);
    clip.galley(egui::pos2(text_left, y0 + title_galley.size().y + tokens.metrics.space_xxs), sub_galley, muted_ink);
    clip.galley(egui::pos2(trailing_x, trailing_y), trailing_galley, trailing_col);

    let a11y = title.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, a11y.clone()));
    let resp = ui_kit::show_tooltip(
        &resp,
        tokens,
        ui_kit::TooltipSpec {
            title: "Copy environment info",
            shortcut: None,
            summary: Some("Copy CurveBook version, build SHA, and OS/architecture for bug reports"),
            disabled_reason: None,
        },
    );
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "dialog.help.copy_env",
            role: "button",
            label: title,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
    if resp.clicked() && !ui.ctx().will_discard() {
        let status = app
            .write_clipboard_text(&format_env_info())
            .unwrap_or_else(|err| crate::os_integration::OsAdapterStatus::unavailable("os-pasteboard", err));
        ui.ctx().data_mut(|d| d.insert_temp(copied_id, status.available));
    }
}

pub(super) fn render_help_links_body(
    ui: &mut Ui,
    app: &UiApp,
    close_label: &str,
    tokens: &Tokens,
    width: f32,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let mut closed = false;
    let outer_pad = tokens.metrics.space_md;
    #[allow(clippy::cast_possible_truncation)]
    let outer_pad_i8 = outer_pad as i8;
    let content_w = (width - outer_pad * 2.0).max(160.0);
    let muted_ink = secondary_text_color(tokens);

    egui::Frame::NONE.inner_margin(egui::Margin::same(outer_pad_i8)).show(ui, |ui| {
        ui.set_width(content_w);
        ui.spacing_mut().item_spacing.y = 0.0;

        closed = render_modal_header(
            ui,
            ModalHeaderSpec { width: content_w, show_brand_mark: false, title: "Help & Feedback", close_widget_id: "dialog.help.close", close_label },
            tokens,
            meta,
            |ui, _| {
                ui.add_space(tokens.metrics.space_xxs);
                ui.label(
                    egui::RichText::new("Documentation, releases, and direct support")
                        .size(tokens.metrics.font_ui_small_pt)
                        .line_height(Some(tokens.metrics.line_height_ui_small_pt))
                        .color(muted_ink),
                );
            },
        );

        ui.add_space(tokens.metrics.space_lg);

        // 1. Two side-by-side content-sized resource cards (Online Manual + Releases) on clean `surface_card`.
        let ver_badge = format!("v{}", env!("CARGO_PKG_VERSION"));
        let card_gap = tokens.metrics.space_lg;
        let card_w = ((content_w - card_gap) * 0.5).max(120.0);

        let manual_card = ResourceCard {
            widget_id: "dialog.help.website",
            icon: IconId::BookOpen,
            badge: None,
            title: "Online Manual",
            description: "Guides, statistical methods, and figure recipes",
            tooltip_url: crate::os_integration::MANUAL_WEBSITE_URL,
            intent: UiIntent::OpenManualWebsite,
        };
        let releases_card = ResourceCard {
            widget_id: "dialog.help.releases",
            icon: IconId::Tag,
            badge: Some(&ver_badge),
            title: "Releases",
            description: "Check for newer versions and read release notes",
            tooltip_url: crate::os_integration::RELEASES_WEBSITE_URL,
            intent: UiIntent::OpenReleasesWebsite,
        };
        let shared_card_h =
            measure_resource_card_height(ui, &manual_card, card_w, tokens).max(measure_resource_card_height(ui, &releases_card, card_w, tokens));

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = card_gap;
            render_resource_card(ui, manual_card, card_w, shared_card_h, tokens, meta, intents);
            render_resource_card(ui, releases_card, card_w, shared_card_h, tokens, meta, intents);
        });

        ui.add_space(tokens.metrics.space_xl);

        // 2. Support & feedback section on clean `surface_card` + `card_edge` border with crisp divider.
        ui.label(
            egui::RichText::new("Report a bug or get in touch")
                .font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens))
                .color(tokens.text_strong),
        );
        ui.add_space(tokens.metrics.space_md);

        let inset = tokens.metrics.space_xs;
        let row_w = (content_w - inset * 2.0).max(120.0);
        let divider_left_inset = tokens.metrics.space_md + tokens.metrics.space_xl + tokens.metrics.space_lg;
        modal_card_frame(tokens, inset).show(ui, |ui| {
            ui.set_width(row_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            render_support_row(
                ui,
                SupportRow {
                    widget_id: "dialog.help.github_issues",
                    icon: SupportRowIcon::Catalog(IconId::GithubLogo),
                    title: "GitHub Issues",
                    subtitle: "Bug reports, numerical edge cases, and feature requests",
                    tooltip_url: crate::os_integration::GITHUB_ISSUES_URL,
                    intent: UiIntent::OpenGitHubIssues,
                },
                row_w,
                tokens,
                meta,
                intents,
            );
            let (div_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
            ui_kit::paint_hline_snapped(
                ui.painter(),
                div_rect.left() + divider_left_inset,
                div_rect.right() - tokens.metrics.space_md,
                div_rect.center().y,
                Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
            );
            render_support_row(
                ui,
                SupportRow {
                    widget_id: "dialog.help.email",
                    icon: SupportRowIcon::MailEnvelope,
                    title: "Email Jakob",
                    subtitle: "jakob@curvebook.org",
                    tooltip_url: crate::os_integration::HELP_MAILTO_URL,
                    intent: UiIntent::OpenHelpEmail,
                },
                row_w,
                tokens,
                meta,
                intents,
            );
            let (div_rect_2, _) = ui.allocate_exact_size(Vec2::new(row_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
            ui_kit::paint_hline_snapped(
                ui.painter(),
                div_rect_2.left() + divider_left_inset,
                div_rect_2.right() - tokens.metrics.space_md,
                div_rect_2.center().y,
                Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
            );
            render_copy_env_row(ui, app, row_w, tokens, meta);
        });
    });

    closed
}

struct ManualChapter {
    icon: IconId,
    short_title: &'static str,
    lead: &'static str,
    points: &'static [(&'static str, &'static str)],
    tip_keys: &'static [&'static str],
    tip_text: &'static str,
}

const MANUAL_CHAPTERS: [ManualChapter; 5] = [
    ManualChapter {
        icon: IconId::Table,
        short_title: "Tables & Archetypes",
        lead: "Choose the table structure that matches your experimental design.",
        points: &[
            (
                "Eight scientific archetypes",
                "XY (dose-response & curves), Column (one-way groups), Grouped (two-factor), Contingency, Survival, Parts of Whole, Multiple Variables, and Nested designs.",
            ),
            (
                "Clean expansion & precision",
                "Add columns or rows without shifting linked analyses, configure display decimals per column, and keep shared experiment constants on Info sheets.",
            ),
        ],
        tip_keys: &["Insert", "›", "Insert Column or Rows…"],
        tip_text: "Expand an existing table in place",
    },
    ManualChapter {
        icon: IconId::Function,
        short_title: "Variables & Formulas",
        lead: "Shape tabular variables while preserving full upstream provenance.",
        points: &[
            (
                "Typed variable roles",
                "Assign Continuous, Categorical, or Label roles in Multiple Variables tables, and recode categorical levels cleanly without mutating raw inputs.",
            ),
            (
                "Live calculated columns",
                "Derive live expressions referencing named columns (e.g. [Dose] / [Weight]) alongside Paste Link and per-cell exclusions with reasons.",
            ),
        ],
        tip_keys: &["Change", "›", "Recode Levels…"],
        tip_text: "Remap categorical levels safely",
    },
    ManualChapter {
        icon: IconId::CurveFit,
        short_title: "Analyses & Fitting",
        lead: "Run reproducible statistical tests and nonlinear regression with transparent diagnostics.",
        points: &[
            (
                "Archetype-matched presets",
                "Launch Quick Analysis presets matched to your active table, with honest defaults (Welch’s t-test, FWER follow-ups, 95% CI intervals).",
            ),
            (
                "Chained provenance & defaults",
                "Every Result sheet tracks source data, exclusions, and diagnostics. Save preferred methods as defaults or chain derived result tables downstream.",
            ),
        ],
        tip_keys: &["Analyze"],
        tip_text: "Opens methods matched to your active sheet",
    },
    ManualChapter {
        icon: IconId::Axes,
        short_title: "Graphs & Layouts",
        lead: "Style publication-ready figures directly from linked data and analysis sheets.",
        points: &[
            (
                "Direct styling & live links",
                "Customize symbols, error bars, palettes, and axes from any linked table or graph. Embed live Info or Analysis constants inside titles and callouts.",
            ),
            (
                "Comparison annotations",
                "Add Compact Letter Display or Pairwise Brackets for post-hoc comparisons, and arrange multi-panel figures cleanly on Layout sheets.",
            ),
        ],
        tip_keys: &["Insert", "›", "Link Constant"],
        tip_text: "Bind live statistics into figure text",
    },
    ManualChapter {
        icon: IconId::Export,
        short_title: "Shortcuts & Export",
        lead: "Navigate fast with the keyboard and export crisp vector or high-DPI figures offline.",
        points: &[
            (
                "Publication exports",
                "Export graphs and multi-panel layouts to searchable PDF 1.7, SVG, 2× supersampled PNG/TIFF, or Office-ready EMF with exact physical dimensions.",
            ),
            (
                "Offline & reproducible",
                "Everything runs locally on your machine with zero telemetry. Share self-contained .curvebook projects or export tabular results directly.",
            ),
        ],
        tip_keys: &["Ctrl / ⌘", "K"],
        tip_text: "Open the Command Palette from anywhere",
    },
];

fn paint_keycap_chip(ui: &mut Ui, label: &str, tokens: &Tokens, chip_h: f32) {
    let ppp = ui.painter().pixels_per_point();
    if label == "›" {
        let sep_col = secondary_text_color(tokens);
        let galley = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(tokens.metrics.font_ui_small_pt), sep_col);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x, chip_h), egui::Sense::hover());
        let text_y = ui_kit::snap_px(rect.center().y - galley.size().y * 0.5, ppp);
        ui.painter().galley(egui::pos2(rect.left(), text_y), galley, sep_col);
        return;
    }
    let galley = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_strong);
    let sz = Vec2::new(galley.size().x + tokens.metrics.space_lg, chip_h);
    let (rect, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
    ui_kit::paint_rect_snapped(
        ui.painter(),
        rect,
        egui::CornerRadius::same(tokens.metrics.radius_sm),
        tokens.surface_backdrop,
        modal_card_stroke(tokens),
        egui::StrokeKind::Inside,
    );
    let text_y = ui_kit::snap_px(rect.center().y - galley.size().y * 0.5, ppp);
    ui.painter().galley(egui::pos2(rect.center().x - galley.size().x * 0.5, text_y), galley, tokens.text_strong);
}

pub(super) fn render_user_manual_body(
    ui: &mut Ui,
    close_label: &str,
    tokens: &Tokens,
    width: f32,
    meta: &mut FrameInspectMeta,
    section: &mut usize,
) -> bool {
    let mut closed = false;
    let outer_pad = tokens.metrics.space_md;
    #[allow(clippy::cast_possible_truncation)]
    let outer_pad_i8 = outer_pad as i8;
    let content_w = (width - outer_pad * 2.0).max(200.0);
    let muted_ink = secondary_text_color(tokens);

    egui::Frame::NONE.inner_margin(egui::Margin::same(outer_pad_i8)).show(ui, |ui| {
        ui.set_width(content_w);
        ui.spacing_mut().item_spacing.y = 0.0;

        closed = render_modal_header(
            ui,
            ModalHeaderSpec {
                width: content_w,
                show_brand_mark: false,
                title: "User Manual",
                close_widget_id: "dialog.help.manual.close",
                close_label,
            },
            tokens,
            meta,
            |ui, _| {
                ui.add_space(tokens.metrics.space_xxs);
                ui.label(
                    egui::RichText::new("Quick reference for tables, analyses, and figures")
                        .size(tokens.metrics.font_ui_small_pt)
                        .line_height(Some(tokens.metrics.line_height_ui_small_pt))
                        .color(muted_ink),
                );
            },
        );

        ui.add_space(tokens.metrics.space_lg);

        if *section >= MANUAL_CHAPTERS.len() {
            *section = 0;
        }

        let nav_w = 196.0_f32.min((content_w * 0.30).max(156.0));
        let gap = tokens.metrics.space_lg;
        let card_w = (content_w - nav_w - gap).max(200.0);
        let is_hc = tokens.mode == crate::theme::UiThemeMode::HighContrast;

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

            // Left chapter rail: one clean selection cue (tinted `active_bg` pill with semibold
            // label and quiet monochrome icons — no stacked accent bar).
            ui.allocate_ui_with_layout(Vec2::new(nav_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
                let row_h = tokens.metrics.panel_header_h;
                let icon_sz = tokens.metrics.space_xl;
                let pad_x = tokens.metrics.space_md;
                let icon_gap = tokens.metrics.space_md;
                let body_font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
                let selected_font = crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens);

                for (idx, ch) in MANUAL_CHAPTERS.iter().enumerate() {
                    let selected = *section == idx;
                    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(nav_w, row_h), egui::Sense::click());
                    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let hovered = resp.hovered();
                    let pressed = resp.is_pointer_button_down_on();
                    let bg = if pressed {
                        tokens.pressed_bg
                    } else if selected {
                        tokens.active_bg
                    } else if hovered {
                        tokens.hover_bg
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let stroke = if resp.has_focus() {
                        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
                    } else if is_hc && (selected || hovered || pressed) {
                        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
                    } else {
                        Stroke::NONE
                    };
                    if bg != egui::Color32::TRANSPARENT || stroke != Stroke::NONE {
                        ui_kit::paint_rect_snapped(
                            ui.painter(),
                            rect,
                            egui::CornerRadius::same(tokens.metrics.radius_md),
                            bg,
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                    }
                    let icon_col = if is_hc || selected || hovered { tokens.text_strong } else { tokens.icon };
                    crate::egui_shell::icons::paint_icon_at(
                        ui.painter(),
                        egui::pos2(rect.left() + pad_x + icon_sz * 0.5, rect.center().y),
                        icon_sz,
                        ch.icon,
                        crate::egui_shell::icons::IconWeight::Regular,
                        icon_col,
                    );
                    let text_col = if selected { tokens.text_strong } else { tokens.text_primary };
                    let row_font = if selected { selected_font.clone() } else { body_font.clone() };
                    let text_left = rect.left() + pad_x + icon_sz + icon_gap;
                    let (galley, _) = ui_kit::elided_galley(
                        ui.painter(),
                        ch.short_title,
                        row_font,
                        text_col,
                        (rect.right() - tokens.metrics.space_md - text_left).max(40.0),
                        false,
                    );
                    let text_y = ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley);
                    ui.painter().galley(egui::pos2(text_left, text_y), galley, text_col);
                    let a11y = ch.short_title.to_owned();
                    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, true, selected, a11y.clone()));
                    meta.record_response(
                        ui,
                        &resp,
                        FrameInspectEntryInput {
                            widget_id: &format!("dialog.help.manual.sec.{idx}"),
                            role: "button",
                            label: ch.short_title,
                            command_id: None,
                            value: Some(serde_json::json!(selected)),
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::ModalDialog,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if resp.clicked() {
                        *section = idx;
                    }
                }
            });

            ui.add_space(gap);

            // Right editorial chapter pane on clean `surface_card` + `card_edge` border (`V4.10`).
            let ch = &MANUAL_CHAPTERS[*section];
            let card_pad = tokens.metrics.space_lg;
            modal_card_frame(tokens, card_pad).show(ui, |ui| {
                ui.vertical(|ui| {
                    let inner_card_w = (card_w - card_pad * 2.0).max(160.0);
                    ui.set_width(inner_card_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    ui.label(
                        egui::RichText::new(ch.short_title)
                            .font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens))
                            .line_height(Some(tokens.metrics.line_height_ui_title_pt))
                            .color(tokens.text_strong),
                    );
                    ui.add_space(tokens.metrics.space_xs);
                    ui_kit::wrapped_prose(
                        ui,
                        egui::RichText::new(ch.lead)
                            .size(tokens.metrics.font_ui_body_pt)
                            .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                            .color(muted_ink),
                    );

                    ui.add_space(tokens.metrics.space_lg);
                    let (div_rect, _) = ui.allocate_exact_size(Vec2::new(inner_card_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
                    ui_kit::paint_hline_snapped(
                        ui.painter(),
                        div_rect.left(),
                        div_rect.right(),
                        div_rect.center().y,
                        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                    );
                    ui.add_space(tokens.metrics.space_lg);

                    for (p_idx, (pt_title, pt_body)) in ch.points.iter().enumerate() {
                        if p_idx > 0 {
                            ui.add_space(tokens.metrics.space_lg);
                        }
                        ui.label(
                            egui::RichText::new(*pt_title)
                                .font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens))
                                .line_height(Some(tokens.metrics.line_height_ui_section_pt))
                                .color(tokens.text_strong),
                        );
                        ui.add_space(tokens.metrics.space_xs);
                        ui_kit::wrapped_prose(
                            ui,
                            egui::RichText::new(*pt_body)
                                .size(tokens.metrics.font_ui_body_pt)
                                .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                .color(tokens.text_primary),
                        );
                    }

                    ui.add_space(tokens.metrics.space_lg);
                    let (tip_div_rect, _) = ui.allocate_exact_size(Vec2::new(inner_card_w, tokens.metrics.stroke_thin_pt), egui::Sense::hover());
                    ui_kit::paint_hline_snapped(
                        ui.painter(),
                        tip_div_rect.left(),
                        tip_div_rect.right(),
                        tip_div_rect.center().y,
                        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
                    );
                    ui.add_space(tokens.metrics.space_md);

                    let chip_h = tokens.metrics.min_hit_target_pt;
                    let ppp = ui.painter().pixels_per_point();
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
                        for key in ch.tip_keys {
                            paint_keycap_chip(ui, key, tokens, chip_h);
                        }
                        ui.add_space(tokens.metrics.space_xs);
                        let tip_galley = ui.painter().layout_no_wrap(
                            ch.tip_text.to_owned(),
                            egui::FontId::proportional(tokens.metrics.font_ui_small_pt),
                            muted_ink,
                        );
                        let (tip_rect, _) = ui.allocate_exact_size(Vec2::new(tip_galley.size().x, chip_h), egui::Sense::hover());
                        let tip_y = ui_kit::snap_px(tip_rect.center().y - tip_galley.size().y * 0.5, ppp);
                        ui.painter().galley(egui::pos2(tip_rect.left(), tip_y), tip_galley, muted_ink);
                    });
                });
            });
        });
    });

    closed
}
