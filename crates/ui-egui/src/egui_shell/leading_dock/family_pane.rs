//! Scoped Linked sheets pane (`§3`, `§4`, `§8`): header, fixed scope line, `Sources` / `Used by`
//! groups, integrated Info rows with snippets, and single-tooltip row rendering.

use std::collections::BTreeSet;

use curvebook_doc::{ProjectDocument, SheetId, SheetSection};
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_at, paint_icon_with_palette};
use crate::egui_shell::ui_kit::{TooltipSpec, show_domain_tooltip, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::{ActiveWorkspacePane, FamilyPaneNode, FamilyRelation};

use super::family_keyboard::{
    FamilyKeyboardCtx, build_family_focus_targets, consume_shift_f10, focus_family_item, handle_family_keyboard, open_family_context_menu,
    sync_family_item_keyboard_focus,
};
pub(super) use super::family_summary::build_sheet_hover_summary;
use super::family_summary::{
    InfoRowSummary, build_sheet_hover_summary_with_sources, compute_active_chain, direct_upstream_sources, section_rank, summarize_info_sheet,
};
use super::section_headers::draw_disclosure_triangle;
use super::state::FamilyFocusTarget;
use super::tree_rows::{
    NavIconTone, NavSheetIconSpec, RowBadgesSpec, allocate_visible_slot, compute_badge_strip_width_for, paint_nav_sheet_icon, paint_row_badges_for,
};
use super::{LeadingDockContext, LeadingDockEguiState};

/// Minimum width (in logical points) reserved for the scoped sheet `<Title>` before the
/// `Use current sheet` control switches from a text button to an icon button (`§4.1`).
const MIN_SCOPE_TITLE_WIDTH_PT: f32 = 80.0;

const fn family_header_height(tokens: &Tokens) -> f32 {
    tokens.metrics.min_hit_target_pt + tokens.metrics.space_xs
}

const fn family_scope_line_height(tokens: &Tokens) -> f32 {
    tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs
}

const fn family_single_row_height(tokens: &Tokens) -> f32 {
    tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs
}

const fn family_two_line_row_height(tokens: &Tokens) -> f32 {
    tokens.metrics.min_hit_target_pt + tokens.metrics.space_lg
}

fn resolve_scoped_sheet_id<'a>(app: &'a UiApp, doc: &'a ProjectDocument) -> Option<&'a SheetId> {
    app.nav
        .family_anchor_sheet_id
        .as_ref()
        .filter(|id| doc.sheet_section(id).is_some())
        .or_else(|| doc.family_anchor_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()))
        .or_else(|| doc.active_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()))
}

fn node_is_two_line(doc: &ProjectDocument, node: &FamilyPaneNode) -> bool {
    if node.section == SheetSection::Info && doc.info_sheet(&node.sheet_id).and_then(summarize_info_sheet).is_some() {
        return true;
    }
    node.has_duplicate_title && node.subtitle.is_some()
}

/// Estimate the natural scroll-area content height of `app.nav.family_nodes`.
fn estimate_family_scroll_content_height(app: &UiApp, tokens: &Tokens) -> f32 {
    let m = tokens.metrics;
    let doc = app.document();
    let single_row_h = family_single_row_height(tokens);
    let two_line_row_h = family_two_line_row_height(tokens);
    let group_heading_h = m.font_ui_small_pt + m.space_xs;

    let mut upstream_count = 0usize;
    let mut downstream_count = 0usize;
    let mut rows_h = 0.0_f32;
    for node in &app.nav.family_nodes {
        match node.relation {
            FamilyRelation::Upstream => {
                upstream_count += 1;
                rows_h += if node_is_two_line(doc, node) { two_line_row_h } else { single_row_h };
            }
            FamilyRelation::Downstream => {
                downstream_count += 1;
                rows_h += if node_is_two_line(doc, node) { two_line_row_h } else { single_row_h };
            }
            FamilyRelation::Anchor => {}
        }
    }
    let mut extra_h = 0.0_f32;
    if upstream_count > 0 {
        extra_h += group_heading_h;
    }
    if downstream_count > 0 {
        if upstream_count > 0 {
            extra_h += m.space_xs;
        }
        extra_h += group_heading_h;
    }
    let bottom_pad = m.space_md;
    (rows_h + extra_h + bottom_pad).ceil()
}

fn render_family_header(
    ui: &mut egui::Ui,
    app: &UiApp,
    ctx_in: &LeadingDockContext<'_>,
    collapsed: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let avail_w = ui.available_width().max(96.0);
    let header_h = family_header_height(tokens);
    let pad_x = tokens.metrics.space_md;
    let right_pad = pad_x + tokens.metrics.space_xs;
    let count = app.nav.family_nodes.iter().filter(|n| n.relation != FamilyRelation::Anchor).count();

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, header_h), Sense::hover());
    // Align Linked sheets header horizontally with Navigator section headers so the disclosure
    // chevron, icon, title, and flush-right count sit on the exact same vertical rails.
    let inner_left = row_rect.left() + pad_x;
    let inner_right = (row_rect.right() - right_pad).max(inner_left + 96.0);
    let rect = Rect::from_min_max(Pos2::new(inner_left, row_rect.top()), Pos2::new(inner_right, row_rect.bottom()));

    let mut resp = ui.interact(rect, ui.make_persistent_id("family_header_toggle"), if enabled { Sense::click() } else { Sense::hover() });
    let pill_r = CornerRadius::same(tokens.metrics.radius_md);
    if enabled && resp.hovered() {
        let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            crate::egui_shell::ui_kit::control_stroke(tokens, true, false, true)
        } else {
            Stroke::NONE
        };
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, pill_r, tokens.hover_bg, stroke, StrokeKind::Inside);
    }

    let hovered = enabled && resp.hovered();
    let tri_fg = if !enabled {
        tokens.text_disabled
    } else if hovered {
        tokens.text_strong
    } else {
        tokens.text_muted
    };
    draw_disclosure_triangle(ui.painter(), Pos2::new(rect.left() + tokens.metrics.space_md, rect.center().y), collapsed, tri_fg);

    let icon_x = rect.left() + tokens.metrics.space_xl + tokens.metrics.space_xxs;
    let icon_rect = Rect::from_min_size(Pos2::new(icon_x, rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let family_palette = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, enabled, false);
    paint_icon_with_palette(ui.painter(), icon_rect, IconId::GitFork, IconWeight::Toolbar, family_palette);

    let family_title = tr(&app.locale, "nav.family");
    let label = if count > 0 { format!("{family_title} ({count})") } else { family_title.to_owned() };
    let text_x = icon_rect.right() + tokens.metrics.space_xs;
    let count_right = rect.right() - tokens.metrics.space_xs;
    let count_galley = (count > 0).then(|| {
        let small_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        ui.painter().layout_no_wrap(count.to_string(), small_font, count_fg)
    });
    let text_max_w = match &count_galley {
        Some(g) => (count_right - g.size().x - text_x - tokens.metrics.space_md).max(tokens.metrics.space_xl),
        None => (count_right - text_x).max(tokens.metrics.space_xl),
    };
    let header_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        family_title,
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        header_fg,
        text_max_w,
        true,
    );
    ui.painter().with_clip_rect(rect.shrink(tokens.metrics.space_xxs)).galley(
        Pos2::new(text_x, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)),
        galley,
        header_fg,
    );
    if let Some(count_galley) = count_galley {
        let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let count_w = count_galley.size().x;
        ui.painter().galley(
            Pos2::new(count_right - count_w, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &count_galley)),
            count_galley,
            count_fg,
        );
    }

    if elided {
        resp = show_tooltip(&resp, tokens, TooltipSpec::new(&label));
    }

    // The disclosure state is exposed via `set_expanded`; keep the accessible name the full,
    // un-ellipsized title without a decorative arrow glyph.
    let a11y_lbl = label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!collapsed));
    let disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "family.header.toggle",
            role: "button",
            label: &label,
            command_id: Some("ui.family.toggle"),
            value: Some(json!({
                "selected": !collapsed,
                "collapsed": collapsed,
                "expanded": !collapsed,
                "count": count,
                "sub_pane": true,
                "count_right_pt": count_right,
            })),
            enabled,
            disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(&label),
        },
    );
    if resp.clicked() && enabled {
        intents.push_ui("ui.family.toggle", json!({}));
    }
}

fn split_links_for_template(template: &str) -> (&str, &str) {
    match template.split_once("{title}") {
        Some((prefix, suffix)) => (prefix, suffix),
        None => (template, ""),
    }
}

/// Fixed `26 pt` scope line rendered outside the scroll area whenever expanded and a scope exists (`§4.1`).
fn render_family_scope_line(
    ui: &mut egui::Ui,
    app: &UiApp,
    scoped_id: &SheetId,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = &app.locale;
    let doc = app.document();
    let avail_w = ui.available_width().max(96.0);
    let scope_h = family_scope_line_height(tokens);
    let pad_x = tokens.metrics.space_md;
    let right_pad = pad_x + tokens.metrics.space_xs;

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, scope_h), Sense::hover());
    let inner_left = row_rect.left() + pad_x;
    let inner_right = (row_rect.right() - right_pad).max(inner_left + 96.0);
    let inner_w = inner_right - inner_left;

    let scoped_title = doc_sheet_title(doc, scoped_id).unwrap_or(scoped_id.as_str());
    let active_other = doc.active_sheet_id.as_ref().filter(|aid| *aid != scoped_id && doc.sheet_section(aid).is_some());
    let small_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let muted_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let disabled_reason = (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog"));

    let (prefix_raw, suffix_raw) = split_links_for_template(tr(locale, "nav.family.links_for"));
    let prefix_galley = (!prefix_raw.is_empty()).then(|| ui.painter().layout_no_wrap(prefix_raw.to_owned(), small_font.clone(), muted_fg));
    let suffix_galley = (!suffix_raw.is_empty()).then(|| ui.painter().layout_no_wrap(suffix_raw.to_owned(), small_font.clone(), muted_fg));
    let prefix_w = prefix_galley.as_ref().map_or(0.0, |g| g.size().x);
    let suffix_w = suffix_galley.as_ref().map_or(0.0, |g| g.size().x);

    if let Some(prefix_galley) = prefix_galley {
        let py = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), row_rect, &prefix_galley);
        ui.painter().galley(Pos2::new(inner_left, py), prefix_galley, muted_fg);
    }

    let title_left = inner_left + prefix_w;
    let gap = tokens.metrics.space_xs;

    if let Some(active_id) = active_other {
        let use_current_lbl = tr(locale, "nav.family.use_current");
        let use_current_tip = tr(locale, "nav.family.use_current_tip");
        let use_text_galley = ui.painter().layout_no_wrap(use_current_lbl.to_owned(), small_font.clone(), muted_fg);
        let text_btn_w = (use_text_galley.size().x + tokens.metrics.space_md).max(tokens.metrics.min_hit_target_pt);
        let remaining_with_text = inner_w - prefix_w - suffix_w - gap - text_btn_w;
        let use_icon_btn = remaining_with_text < MIN_SCOPE_TITLE_WIDTH_PT;
        let use_btn_w = if use_icon_btn { tokens.metrics.min_hit_target_pt } else { text_btn_w };
        let use_btn_rect = Rect::from_min_max(
            Pos2::new((inner_right - use_btn_w).max(title_left + tokens.metrics.min_hit_target_pt), row_rect.top()),
            Pos2::new(inner_right, row_rect.bottom()),
        );

        let title_area_right = (use_btn_rect.left() - gap).max(title_left + tokens.metrics.min_hit_target_pt);
        let btn_pad_x = tokens.metrics.space_xxs;
        let target_rect_left = (title_left - btn_pad_x).max(inner_left);
        let title_avail_w = (title_area_right - target_rect_left - suffix_w).max(tokens.metrics.min_hit_target_pt);
        let title_max_text_w = (title_avail_w - btn_pad_x * 2.0).max(tokens.metrics.space_lg);

        let return_label = tr(locale, "nav.family.links_for_return_tip").replace("{title}", scoped_title);
        let title_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
        let (title_galley, title_elided) =
            crate::egui_shell::ui_kit::elided_galley(ui.painter(), scoped_title, small_font.clone(), title_fg, title_max_text_w, true);
        let target_btn_w = (title_galley.size().x + btn_pad_x * 2.0).min(title_avail_w).max(tokens.metrics.min_hit_target_pt);
        let target_rect = Rect::from_min_size(Pos2::new(target_rect_left, row_rect.top()), Vec2::new(target_btn_w, scope_h));

        let mut target_resp =
            ui.interact(target_rect, ui.make_persistent_id("family_scope_target_btn"), if enabled { Sense::click() } else { Sense::hover() });
        sync_family_item_keyboard_focus(ui, &target_resp, &FamilyFocusTarget::ScopeTarget, enabled, state);
        if enabled {
            target_resp = target_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let target_kbd_focused =
            enabled && (target_resp.has_focus() || (ctx_in.family_focused && state.family_focus_cursor == Some(FamilyFocusTarget::ScopeTarget)));
        let target_show_ring = target_kbd_focused && state.family_focus_ring_visible;
        crate::egui_shell::ui_kit::paint_interactive_chrome(
            ui,
            target_rect,
            tokens,
            crate::egui_shell::ui_kit::InteractiveChromeSpec {
                radius: CornerRadius::same(tokens.metrics.radius_md),
                base_bg: egui::Color32::TRANSPARENT,
                base_border: target_show_ring.then_some(tokens.focus_ring),
                hovered: enabled && target_resp.hovered(),
                selected: false,
                pressed: enabled && target_resp.is_pointer_button_down_on(),
                enabled,
            },
        );
        let ty = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), target_rect, &title_galley);
        ui.painter().with_clip_rect(target_rect.shrink2(Vec2::new(tokens.metrics.space_xxs, 0.0))).galley(
            Pos2::new(target_rect.left() + btn_pad_x, ty),
            title_galley,
            title_fg,
        );

        target_resp = show_tooltip(&target_resp, tokens, TooltipSpec { title: &return_label, shortcut: None, summary: None, disabled_reason });
        let a11y_return = return_label.clone();
        target_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_return.clone()));
        meta.record_response(
            ui,
            &target_resp,
            FrameInspectEntryInput {
                widget_id: "family.scope.target",
                role: "button",
                label: &return_label,
                command_id: Some("sheet.select"),
                value: Some(json!({
                    "sheet_id": scoped_id.as_str(),
                    "is_button": true,
                    "title": scoped_title,
                    "focused": target_kbd_focused,
                })),
                enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: title_elided,
                full_label: title_elided.then_some(return_label.as_str()),
            },
        );
        if target_resp.clicked() && enabled {
            state.family_focus_cursor = Some(FamilyFocusTarget::ScopeTarget);
            state.family_focus_ring_visible = false;
            focus_family_item(ui, &target_resp, state);
            intents.push_engine("sheet.select", json!({ "sheet_id": scoped_id.as_str(), "mode": "family" }));
            intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::FamilyStrip });
        }

        if let Some(suffix_galley) = suffix_galley {
            let sy = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), row_rect, &suffix_galley);
            let sx = target_rect.right().min(use_btn_rect.left() - suffix_w);
            ui.painter().galley(Pos2::new(sx, sy), suffix_galley, muted_fg);
        }

        let mut use_resp =
            ui.interact(use_btn_rect, ui.make_persistent_id("family_scope_use_current"), if enabled { Sense::click() } else { Sense::hover() });
        sync_family_item_keyboard_focus(ui, &use_resp, &FamilyFocusTarget::UseCurrent, enabled, state);
        if enabled {
            use_resp = use_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let use_kbd_focused =
            enabled && (use_resp.has_focus() || (ctx_in.family_focused && state.family_focus_cursor == Some(FamilyFocusTarget::UseCurrent)));
        let use_show_ring = use_kbd_focused && state.family_focus_ring_visible;
        crate::egui_shell::ui_kit::paint_interactive_chrome(
            ui,
            use_btn_rect,
            tokens,
            crate::egui_shell::ui_kit::InteractiveChromeSpec {
                radius: CornerRadius::same(tokens.metrics.radius_md),
                base_bg: egui::Color32::TRANSPARENT,
                base_border: use_show_ring.then_some(tokens.focus_ring),
                hovered: enabled && use_resp.hovered(),
                selected: false,
                pressed: enabled && use_resp.is_pointer_button_down_on(),
                enabled,
            },
        );
        let use_fg = if !enabled {
            tokens.text_disabled
        } else if use_resp.hovered() {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        if use_icon_btn {
            paint_icon_at(ui.painter(), use_btn_rect.center(), ICON_TEXT_PT, IconId::Crosshair, IconWeight::Regular, use_fg);
        } else {
            let painted_galley = ui.painter().layout_no_wrap(use_current_lbl.to_owned(), small_font, use_fg);
            let uy = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), use_btn_rect, &painted_galley);
            let ux = use_btn_rect.center().x - painted_galley.size().x * 0.5;
            ui.painter().galley(Pos2::new(ux, uy), painted_galley, use_fg);
        }
        use_resp =
            show_tooltip(&use_resp, tokens, TooltipSpec { title: use_current_lbl, shortcut: None, summary: Some(use_current_tip), disabled_reason });
        let a11y_use = use_current_lbl.to_owned();
        use_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_use.clone()));
        meta.record_response(
            ui,
            &use_resp,
            FrameInspectEntryInput {
                widget_id: "family.scope.use_current",
                role: "button",
                label: use_current_lbl,
                command_id: Some("sheet.select"),
                value: Some(json!({
                    "sheet_id": active_id.as_str(),
                    "icon_only": use_icon_btn,
                    "focused": use_kbd_focused,
                })),
                enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if use_resp.clicked() && enabled {
            state.family_focus_cursor = Some(FamilyFocusTarget::UseCurrent);
            state.family_focus_ring_visible = false;
            focus_family_item(ui, &use_resp, state);
            intents.push_engine("sheet.select", json!({ "sheet_id": active_id.as_str(), "mode": "navigator" }));
            intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::FamilyStrip });
        }
    } else {
        let title_avail_w = (inner_right - title_left - suffix_w).max(tokens.metrics.space_xl);
        let title_fg = if enabled { tokens.text_primary } else { tokens.text_disabled };
        let (title_galley, title_elided) =
            crate::egui_shell::ui_kit::elided_galley(ui.painter(), scoped_title, small_font, title_fg, title_avail_w, true);
        let rendered_w = title_galley.size().x.min(title_avail_w).max(tokens.metrics.space_lg);
        let target_rect = Rect::from_min_size(Pos2::new(title_left, row_rect.top()), Vec2::new(rendered_w, scope_h));
        let mut target_resp = ui.interact(target_rect, ui.make_persistent_id("family_scope_target_lbl"), Sense::hover());

        let ty = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), target_rect, &title_galley);
        ui.painter().with_clip_rect(target_rect).galley(Pos2::new(target_rect.left(), ty), title_galley, title_fg);
        if title_elided {
            target_resp = show_tooltip(&target_resp, tokens, TooltipSpec::new(scoped_title));
        }
        let a11y_title = scoped_title.to_owned();
        target_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, enabled, a11y_title.clone()));
        meta.record_response(
            ui,
            &target_resp,
            FrameInspectEntryInput {
                widget_id: "family.scope.target",
                role: "label",
                label: scoped_title,
                command_id: None,
                value: Some(json!({
                    "sheet_id": scoped_id.as_str(),
                    "is_button": false,
                    "title": scoped_title,
                })),
                enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: title_elided,
                full_label: title_elided.then_some(scoped_title),
            },
        );
        if let Some(suffix_galley) = suffix_galley {
            let sy = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), row_rect, &suffix_galley);
            ui.painter().galley(Pos2::new(target_rect.right(), sy), suffix_galley, muted_fg);
        }
    }
}

fn paint_family_top_divider(ui: &mut egui::Ui, tokens: &Tokens) {
    let strip_rect = ui.available_rect_before_wrap();
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        strip_rect.left(),
        strip_rect.right(),
        ui.cursor().top(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    ui.add_space(tokens.metrics.stroke_thin_pt);
}

pub(super) fn render_family_collapsed_strip(
    ui: &mut egui::Ui,
    app: &UiApp,
    ctx_in: &LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    ui.spacing_mut().item_spacing.y = 0.0;
    paint_family_top_divider(ui, tokens);
    ui.add_space(tokens.metrics.space_xxs);
    render_family_header(ui, app, ctx_in, true, meta, intents);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FamilyGroupKind {
    Upstream,
    Downstream,
}

impl FamilyGroupKind {
    fn heading(self, locale: &str) -> &'static str {
        match self {
            Self::Upstream => tr(locale, "nav.family.sources"),
            Self::Downstream => tr(locale, "nav.family.used_by"),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Upstream => "upstream",
            Self::Downstream => "downstream",
        }
    }
}

fn group_family_nodes(nodes: &[FamilyPaneNode]) -> Vec<(FamilyGroupKind, Vec<&FamilyPaneNode>)> {
    let mut upstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Upstream).collect();
    let mut downstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Downstream).collect();

    // Order `Sources` by stage (Data -> Info -> Results -> Graphs), furthest hop distance first,
    // then Navigator order (Rust's `sort_by` is stable and `nodes` arrives in Navigator order).
    upstream.sort_by(|a, b| section_rank(a.section).cmp(&section_rank(b.section)).then(b.hop_distance.cmp(&a.hop_distance)));
    // Order `Used by` by stage (Data -> Info -> Results -> Graphs -> Layouts), nearest hop distance
    // first, then Navigator order.
    downstream.sort_by(|a, b| section_rank(a.section).cmp(&section_rank(b.section)).then(a.hop_distance.cmp(&b.hop_distance)));

    let mut groups = Vec::with_capacity(2);
    if !upstream.is_empty() {
        groups.push((FamilyGroupKind::Upstream, upstream));
    }
    if !downstream.is_empty() {
        groups.push((FamilyGroupKind::Downstream, downstream));
    }
    groups
}

pub(super) fn render_family_pane(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = &app.locale;
    let doc = app.document();
    let pad_x = tokens.metrics.space_md;
    ui.spacing_mut().item_spacing.y = 0.0;

    paint_family_top_divider(ui, tokens);
    ui.add_space(tokens.metrics.space_xxs);
    render_family_header(ui, app, ctx_in, false, meta, intents);

    let scoped_id = resolve_scoped_sheet_id(app, doc);
    let active_other = scoped_id.and_then(|sid| doc.active_sheet_id.as_ref().filter(|aid| *aid != sid && doc.sheet_section(aid).is_some()));
    let groups = group_family_nodes(&app.nav.family_nodes);
    let focus_targets = build_family_focus_targets(active_other.is_some(), &groups);
    handle_family_keyboard(ui, FamilyKeyboardCtx { app, dock: ctx_in, scoped_id, active_other, targets: &focus_targets }, state, intents);

    if let Some(scoped_id) = scoped_id {
        render_family_scope_line(ui, app, scoped_id, state, ctx_in, meta, intents);
        ui.add_space(tokens.metrics.space_xxs);
    }

    if groups.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(pad_x + tokens.metrics.space_xs);
            ui.label(egui::RichText::new(tr(locale, "nav.family_empty")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        });
        return;
    }

    let active_chain = compute_active_chain(doc);

    let needs_vscroll = estimate_family_scroll_content_height(app, tokens) > ui.available_height() + 1.0;
    let row_pad_left = tokens.metrics.space_sm;
    let row_pad_right = if needs_vscroll { pad_x + tokens.metrics.space_xs } else { tokens.metrics.space_sm };
    let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
    let fam_scroll = egui::ScrollArea::vertical().id_salt("leading_family_scroll").animated(false).auto_shrink([false, false]).show(ui, |ui| {
        saved_scroll.restore(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        let row_w = (ui.available_width() - row_pad_left - row_pad_right).max(96.0);
        ui.horizontal(|ui| {
            ui.add_space(row_pad_left);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut row_idx = 0usize;
                for (group_idx, (group_kind, group_nodes)) in groups.iter().enumerate() {
                    render_family_group_heading(ui, *group_kind, group_idx > 0, row_w, tokens, enabled);
                    for node in group_nodes {
                        let idx = row_idx;
                        row_idx += 1;
                        render_family_node_row(
                            ui,
                            FamilyNodeRowCtx { app, doc, dock: ctx_in, row_w, group_kind: *group_kind, node, idx, active_chain: &active_chain },
                            state,
                            meta,
                            intents,
                        );
                    }
                }
                ui.add_space(tokens.metrics.space_md);
            });
        });
    });
    saved_scroll.restore(ui);
    crate::egui_shell::ui_kit::paint_vertical_scroll_overflow_cue(
        ui,
        tokens,
        fam_scroll.inner_rect,
        fam_scroll.content_size,
        fam_scroll.state.clamped_offset(),
    );
}

fn render_family_group_heading(ui: &mut egui::Ui, group_kind: FamilyGroupKind, add_top_gap: bool, row_w: f32, tokens: &Tokens, enabled: bool) {
    if add_top_gap {
        ui.add_space(tokens.metrics.space_xs);
    }
    let grp_h = tokens.metrics.font_ui_small_pt + tokens.metrics.space_xs;
    let Some((grp_rect, _)) = allocate_visible_slot(ui, Vec2::new(row_w, grp_h), Sense::hover()) else {
        return;
    };
    let grp_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let grp_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let heading = group_kind.heading(tokens.locale);
    let grp_galley = ui.painter().layout_no_wrap(heading.to_owned(), grp_font, grp_fg);
    ui.painter().galley(
        Pos2::new(
            grp_rect.left() + tokens.metrics.space_xs,
            crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), grp_rect, &grp_galley),
        ),
        grp_galley,
        grp_fg,
    );
}

struct FamilyNodeRowCtx<'a> {
    app: &'a UiApp,
    doc: &'a ProjectDocument,
    dock: &'a LeadingDockContext<'a>,
    row_w: f32,
    group_kind: FamilyGroupKind,
    node: &'a FamilyPaneNode,
    idx: usize,
    active_chain: &'a BTreeSet<SheetId>,
}

fn paint_family_row_background(ui: &egui::Ui, rect: Rect, is_active: bool, kbd_focused: bool, hovered: bool, enabled: bool, tokens: &Tokens) {
    // Mark open sheet with `selection_unemphasized_bg` (`V2.7`), NEVER `active_bg` or a leading accent bar.
    let row_radius = CornerRadius::same(tokens.metrics.radius_md);
    if is_active {
        let fill = if enabled && hovered { tokens.hover_bg } else { tokens.selection_unemphasized_bg };
        let stroke = if kbd_focused {
            Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
        } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
        } else {
            Stroke::NONE
        };
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, row_radius, fill, stroke, StrokeKind::Inside);
    } else {
        if enabled {
            crate::egui_shell::widgets::paint_hover_row(ui, rect, row_radius, hovered, false, tokens);
        }
        if kbd_focused {
            crate::egui_shell::ui_kit::paint_rect_snapped(
                ui.painter(),
                rect,
                row_radius,
                egui::Color32::TRANSPARENT,
                Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring),
                StrokeKind::Inside,
            );
        }
    }
}

fn build_family_row_tooltip_summary(
    doc: &ProjectDocument,
    node: &FamilyPaneNode,
    info_summary: Option<&InfoRowSummary>,
    upstream_sources: &[SheetId],
    locale: &str,
) -> String {
    let source_count = upstream_sources.len();
    let mut fam_summary = if let Some(info) = info_summary {
        info.full_text.clone()
    } else {
        build_sheet_hover_summary_with_sources(doc, &node.sheet_id, node.subtitle.as_deref(), locale, Some(upstream_sources))
    };
    if source_count > 1 {
        let sources_phrase = tr(locale, "nav.family.upstream_sources_count").replace("{count}", &source_count.to_string());
        let old_tag = format!("Sources ({source_count}):");
        let new_tag = format!("{sources_phrase}:");
        if fam_summary.contains(&old_tag) {
            fam_summary = fam_summary.replace(&old_tag, &new_tag);
        } else if fam_summary.is_empty() {
            fam_summary = sources_phrase;
        } else {
            fam_summary = format!("{fam_summary} • {sources_phrase}");
        }
    }
    if let Some(orig) = node.origin.as_ref() {
        let origin_tip = format!("{} {} ({})", tr(locale, "nav.origin_badge_prefix"), orig.source_label, orig.source_format);
        if fam_summary.is_empty() {
            fam_summary = origin_tip;
        } else {
            fam_summary.push('\n');
            fam_summary.push_str(&origin_tip);
        }
    }
    if node.is_active {
        let current_lbl = tr(locale, "nav.family.current_sheet");
        fam_summary = if fam_summary.is_empty() { current_lbl.to_owned() } else { format!("{current_lbl} • {fam_summary}") };
    }
    fam_summary
}

pub(super) fn emit_family_row_click(doc: &ProjectDocument, clicked_id: &SheetId, intents: &mut PendingUiIntents) {
    // If the document has no stored scope (`family_anchor_sheet_id == None`) while a valid open
    // sheet exists, pin that open sheet as the scope first so the list stays stable after the
    // first row click (`§3.2`).
    if doc.family_anchor_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none())
        && let Some(open_id) = doc.active_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some())
        && open_id != clicked_id
    {
        intents.push_engine("sheet.select", json!({ "sheet_id": open_id.as_str(), "mode": "navigator" }));
    }
    intents.push_engine("sheet.select", json!({ "sheet_id": clicked_id.as_str(), "mode": "family" }));
}

fn format_family_row_a11y_label(node: &FamilyPaneNode, info_summary: Option<&InfoRowSummary>, source_count: usize) -> String {
    let base_a11y = match info_summary {
        Some(info) => format!("{} — {}", node.title, info.snippet),
        None => node.title.clone(),
    };
    match (node.is_active, source_count > 1) {
        (true, true) => format!("{base_a11y} (current, {source_count} upstream sources)"),
        (true, false) => format!("{base_a11y} (current)"),
        (false, true) => format!("{base_a11y} ({source_count} upstream sources)"),
        (false, false) => base_a11y,
    }
}

fn family_row_badges_spec(node: &FamilyPaneNode) -> RowBadgesSpec {
    RowBadgesSpec {
        color_tag: node.color_tag,
        has_origin: node.origin.is_some(),
        is_dirty: node.is_dirty,
        is_frozen: node.is_frozen,
        has_link_colors: !node.link_colors.is_empty(),
    }
}

fn render_family_node_row(
    ui: &mut egui::Ui,
    ctx: FamilyNodeRowCtx<'_>,
    state: &mut LeadingDockEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FamilyNodeRowCtx { app, doc, dock: ctx_in, row_w, group_kind, node, idx, active_chain } = ctx;
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let info_summary = if node.section == SheetSection::Info { doc.info_sheet(&node.sheet_id).and_then(summarize_info_sheet) } else { None };
    let second_line: Option<String> = if let Some(ref info) = info_summary {
        Some(info.snippet.clone())
    } else if node.has_duplicate_title {
        node.subtitle.as_deref().map(|s| super::tree_rows::localize_nav_subtitle(&app.locale, s).into_owned())
    } else {
        None
    };
    let show_sub = second_line.is_some();
    let row_h = if show_sub { family_two_line_row_height(tokens) } else { family_single_row_height(tokens) };
    if state.family_scroll_to_sheet.as_ref() == Some(&node.sheet_id) {
        let predicted = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, row_h));
        ui.scroll_to_rect(predicted, Some(egui::Align::Center));
        if !ui.ctx().will_discard() {
            state.family_scroll_to_sheet = None;
            ui.ctx().request_repaint();
        }
    }
    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(row_w, row_h), if enabled { Sense::click() } else { Sense::hover() }) else {
        return;
    };
    let row_target = FamilyFocusTarget::Row(node.sheet_id.clone());
    sync_family_item_keyboard_focus(ui, &resp, &row_target, enabled, state);
    let kbd_focused = enabled && (resp.has_focus() || (ctx_in.family_focused && state.family_focus_cursor.as_ref() == Some(&row_target)));
    let show_focus_ring = kbd_focused && state.family_focus_ring_visible;
    let in_chain = node.is_active || active_chain.contains(&node.sheet_id);

    paint_family_row_background(ui, rect, node.is_active, show_focus_ring, resp.hovered(), enabled, tokens);

    let line1_y = if show_sub { rect.top() + tokens.metrics.space_lg } else { rect.center().y };
    if node.is_active {
        let dot_col = if enabled { tokens.accent } else { tokens.text_disabled };
        ui.painter().circle_filled(Pos2::new(rect.left() + 5.0, line1_y), 2.0, dot_col);
    }

    let icon_x = rect.left() + tokens.metrics.space_sm + 2.5;
    let icon_rect = Rect::from_min_size(Pos2::new(icon_x, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let icon_tone = if node.is_active { NavIconTone::CurrentFocus } else { NavIconTone::Neutral };
    paint_nav_sheet_icon(
        ui.painter(),
        icon_rect,
        doc,
        tokens,
        NavSheetIconSpec { section: node.section, sheet_id: &node.sheet_id, enabled, tone: icon_tone },
    );

    let badges_spec = family_row_badges_spec(node);
    let status_badge_w = compute_badge_strip_width_for(badges_spec);
    let upstream_sources = direct_upstream_sources(doc, &node.sheet_id);
    let source_count = upstream_sources.len();
    let dep_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let badge_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let badge_galley = (source_count > 1).then(|| ui.painter().layout_no_wrap(format!("{source_count}\u{2192}"), dep_font, badge_fg));
    let badge_reserve = match (status_badge_w > 0.0, &badge_galley) {
        (true, Some(g)) => 4.0 + status_badge_w + tokens.metrics.space_xxs + g.size().x + tokens.metrics.space_xs,
        (true, None) => 4.0 + status_badge_w + tokens.metrics.space_xs,
        (false, Some(g)) => g.size().x + tokens.metrics.space_xs,
        (false, None) => tokens.metrics.space_xs,
    };

    let text_x = icon_rect.right() + tokens.metrics.space_xxs;
    let max_text_w = (rect.right() - text_x - badge_reserve).max(tokens.metrics.space_xl);
    let fg = if !enabled {
        tokens.text_disabled
    } else if node.is_active {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let title_font = if node.is_active {
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens)
    } else {
        FontId::proportional(tokens.metrics.font_ui_body_pt)
    };
    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), &node.title, title_font, fg, max_text_w, true);
    let line1_bot = if show_sub { rect.top() + 20.0 } else { rect.bottom() };
    let title_y =
        if show_sub { line1_y - galley.size().y * 0.5 } else { crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley) };
    ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(rect.right() - badge_reserve, line1_bot))).galley(
        Pos2::new(text_x, title_y),
        galley,
        fg,
    );

    if status_badge_w > 0.0 {
        paint_row_badges_for(ui.painter(), rect, line1_y, badges_spec, tokens);
    }
    if let Some(badge_galley) = badge_galley {
        let badge_y = if show_sub {
            line1_y - badge_galley.size().y * 0.5
        } else {
            crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &badge_galley)
        };
        let badge_x = if status_badge_w > 0.0 {
            rect.right() - 4.0 - status_badge_w - tokens.metrics.space_xxs - badge_galley.size().x
        } else {
            rect.right() - badge_galley.size().x - 1.0
        };
        ui.painter().galley(Pos2::new(badge_x, badge_y), badge_galley, badge_fg);
    }

    if let Some(ref sub_text) = second_line {
        let sub_max_w = (rect.right() - text_x - tokens.metrics.space_xs).max(tokens.metrics.space_xl);
        let sub_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let (sub_galley, _) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            sub_text,
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            sub_fg,
            sub_max_w,
            true,
        );
        ui.painter()
            .with_clip_rect(Rect::from_min_max(
                Pos2::new(text_x, rect.top() + 19.0),
                Pos2::new(rect.right() - tokens.metrics.space_xs, rect.bottom() - tokens.metrics.space_xxs),
            ))
            .galley(Pos2::new(text_x, rect.top() + 20.0), sub_galley, sub_fg);
    }

    let fam_disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
    if resp.hovered() || resp.contains_pointer() || resp.has_focus() {
        let fam_summary = build_family_row_tooltip_summary(doc, node, info_summary.as_ref(), &upstream_sources, &app.locale);
        let fam_spec = TooltipSpec {
            title: &node.title,
            shortcut: None,
            summary: (!fam_summary.is_empty()).then_some(fam_summary.as_str()),
            disabled_reason: fam_disabled_reason,
        };
        resp = show_domain_tooltip(&resp, tokens, &node.title, elided, fam_spec);
    }

    if enabled && resp.secondary_clicked() {
        let anchor = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(rect.center());
        state.family_focus_cursor = Some(row_target.clone());
        state.family_focus_ring_visible = false;
        open_family_context_menu(state, node, anchor);
    } else if enabled && kbd_focused && state.context_menu.is_none() && state.renaming_sheet_id.is_none() && consume_shift_f10(ui, true) {
        open_family_context_menu(state, node, rect.center());
    }

    if resp.clicked() && enabled {
        state.family_focus_cursor = Some(row_target);
        state.family_focus_ring_visible = false;
        focus_family_item(ui, &resp, state);
        emit_family_row_click(doc, &node.sheet_id, intents);
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::FamilyStrip });
    }

    let wid = format!("family.node.{}", node.sheet_id.as_str());
    let a11y_lbl = format_family_row_a11y_label(node, info_summary.as_ref(), source_count);
    let a11y_widget_lbl = a11y_lbl.clone();
    let active = node.is_active;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::TreeItem, enabled, active, a11y_widget_lbl.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: &wid,
            role: "treeitem",
            label: &a11y_lbl,
            command_id: Some("sheet.select"),
            value: Some(json!({
                "sheet_id": node.sheet_id.as_str(),
                "idx": idx,
                "in_chain": in_chain,
                "is_current": node.is_active,
                "primary_selected": false,
                "relation": group_kind.as_str(),
                "source_count": source_count,
                "has_badges": status_badge_w > 0.0,
                "is_dirty": node.is_dirty,
                "is_frozen": node.is_frozen,
                "has_color_tag": node.color_tag.is_some(),
                "has_origin": node.origin.is_some(),
                "has_link_colors": !node.link_colors.is_empty(),
                "focused": kbd_focused,
                "title_max_w_pt": max_text_w,
                "row_h": row_h,
            })),
            enabled,
            disabled_reason: fam_disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(a11y_lbl.as_str()),
        },
    );
}
