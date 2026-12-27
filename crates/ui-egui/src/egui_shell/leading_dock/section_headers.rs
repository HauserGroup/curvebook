//! Navigator section folder headers, `+` creation actions, filtered counts, and disclosure triangles.

use curvebook_doc::SheetSection;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconPalette, IconWeight, paint_icon_at, paint_icon_with_palette, sheet_section_icon};
use crate::egui_shell::ui_kit::{TooltipSpec, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::command_tooltip;
use crate::tr;
use crate::workspace_nav::ActiveWorkspacePane;

use super::state::{FolderHeaderSpec, NavigatorTreeNode, focus_nav_tree_item, lock_nav_tree_arrows, section_header_widget_id, section_label_key};
use super::tree_rows::allocate_visible_slot;
use super::{LeadingDockEguiState, section_toolbar_ink};

pub(super) fn draw_disclosure_triangle(painter: &egui::Painter, center: Pos2, collapsed: bool, color: Color32) {
    let r = 3.2_f32;
    let stroke = Stroke::new(1.5, color);
    if collapsed {
        let top = Pos2::new(center.x - r * 0.45, center.y - r);
        let tip = Pos2::new(center.x + r * 0.65, center.y);
        let bot = Pos2::new(center.x - r * 0.45, center.y + r);
        painter.line_segment([top, tip], stroke);
        painter.line_segment([tip, bot], stroke);
    } else {
        let left = Pos2::new(center.x - r, center.y - r * 0.45);
        let tip = Pos2::new(center.x, center.y + r * 0.65);
        let right = Pos2::new(center.x + r, center.y - r * 0.45);
        painter.line_segment([left, tip], stroke);
        painter.line_segment([tip, right], stroke);
    }
}

struct SectionHeaderAction<'a> {
    widget_id: &'static str,
    label: &'a str,
    command_id: &'static str,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn resolve_section_header_action<'a>(app: &'a UiApp, section: SheetSection, enabled: bool) -> Option<SectionHeaderAction<'a>> {
    let doc = app.document();
    let locale = &app.locale;
    match section {
        SheetSection::Info => {
            let ok = !doc.info_sheets.is_empty();
            Some(SectionHeaderAction {
                widget_id: "nav.new.info",
                label: tr(locale, "nav.duplicate_first_info"),
                command_id: "sheet.duplicate",
                enabled: enabled && ok,
                disabled_reason: (!ok).then(|| tr(locale, "nav.disabled_need_info")),
            })
        }
        SheetSection::Graphs => {
            let ok = !doc.data_sheets.is_empty();
            Some(SectionHeaderAction {
                widget_id: "nav.new.graphs",
                label: tr(locale, "menu.insert.new_graph"),
                command_id: "graph.create",
                enabled: enabled && ok,
                disabled_reason: (!ok).then(|| tr(locale, "nav.disabled_need_data")),
            })
        }
        SheetSection::Layouts => {
            let ok = !doc.graph_sheets.is_empty() || !doc.result_sheets.is_empty() || !doc.data_sheets.is_empty();
            Some(SectionHeaderAction {
                widget_id: "nav.new.layouts",
                label: tr(locale, "menu.insert.new_layout"),
                command_id: "layout.create",
                enabled: enabled && ok,
                disabled_reason: (!ok).then(|| tr(locale, "nav.disabled_need_data_or_graph")),
            })
        }
        SheetSection::Data | SheetSection::Analyses => None,
    }
}

pub(super) fn render_folder_header(
    ui: &mut egui::Ui,
    app: &UiApp,
    spec: FolderHeaderSpec<'_>,
    state: &mut LeadingDockEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FolderHeaderSpec { section, count, collapsed, focused, show_top_divider, row_w, tokens, enabled } = spec;
    let folder_h = tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs;

    if show_top_divider {
        let (div_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, tokens.metrics.space_md), Sense::hover());
        crate::egui_shell::ui_kit::paint_hline_snapped(
            ui.painter(),
            div_rect.left() + tokens.metrics.space_xs,
            div_rect.right() - tokens.metrics.space_xs,
            div_rect.center().y,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
        );
    }

    if state.scroll_to_section == Some(section) {
        let predicted = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, folder_h));
        ui.scroll_to_rect(predicted, Some(egui::Align::Center));
        if !ui.ctx().will_discard() {
            state.scroll_to_section = None;
            ui.ctx().request_repaint();
        }
    }
    let Some((rect, _)) = allocate_visible_slot(ui, Vec2::new(row_w, folder_h), Sense::hover()) else {
        return;
    };

    let doc = app.document();
    let locale = &app.locale;
    let header_action = resolve_section_header_action(app, section, enabled);
    let btn_w = if header_action.is_some() { tokens.metrics.min_hit_target_pt } else { 0.0 };
    let header_rect = if btn_w > 0.0 {
        Rect::from_min_max(
            rect.min,
            Pos2::new((rect.right() - btn_w - tokens.metrics.space_xxs).max(rect.left() + tokens.metrics.min_hit_target_pt), rect.bottom()),
        )
    } else {
        rect
    };

    let mut resp = ui.interact(
        header_rect,
        ui.make_persistent_id(("nav_section_header", section_header_widget_id(section))),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let folder_name = tr(locale, section_label_key(section));
    let label = format!("{folder_name} ({count})");
    let pill_r = CornerRadius::same(tokens.metrics.radius_md);
    // Lightweight typographic header (`#2.4`, `V3.6`): transparent at rest so sheet titles carry
    // primary visual weight; hover uses `hover_bg` and HighContrast keeps an interactive outline.
    if enabled {
        if resp.hovered() {
            let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
                crate::egui_shell::ui_kit::control_stroke(tokens, true, false, true)
            } else {
                Stroke::NONE
            };
            crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), header_rect, pill_r, tokens.hover_bg, stroke, StrokeKind::Inside);
        }
        if focused {
            crate::egui_shell::ui_kit::paint_focus_ring_snapped(ui.painter(), header_rect, pill_r, tokens);
        }
    }

    let tri_fg = if !enabled {
        tokens.text_disabled
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_muted
    };
    draw_disclosure_triangle(ui.painter(), Pos2::new(header_rect.left() + tokens.metrics.space_md, header_rect.center().y), collapsed, tri_fg);
    let icon_x = header_rect.left() + tokens.metrics.space_xl + tokens.metrics.space_xxs;
    let icon_rect = Rect::from_min_size(Pos2::new(icon_x, header_rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let icon_palette = IconPalette::toolbar_solid(tokens, section_toolbar_ink(section), enabled, false);
    paint_icon_with_palette(ui.painter(), icon_rect, sheet_section_icon(section), IconWeight::Toolbar, icon_palette);

    let text_x = icon_rect.right() + tokens.metrics.space_xs;
    let count_str = count.to_string();
    let count_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let count_galley = ui.painter().layout_no_wrap(count_str, count_font, count_fg);
    let count_w = count_galley.size().x;
    // Flush-right count aligned inside `header_rect` with no phantom dead slot on sections without `+` (`#2.4`, `#2.7`).
    let count_right = header_rect.right() - tokens.metrics.space_xs;
    let text_max_w = (count_right - count_w - text_x - tokens.metrics.space_md).max(tokens.metrics.space_xl);
    let header_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        folder_name,
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        header_fg,
        text_max_w,
        true,
    );
    ui.painter().with_clip_rect(header_rect.shrink(tokens.metrics.space_xxs)).galley(
        Pos2::new(text_x, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), header_rect, &galley)),
        galley,
        header_fg,
    );
    ui.painter().galley(
        Pos2::new(count_right - count_w, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), header_rect, &count_galley)),
        count_galley,
        count_fg,
    );

    if elided {
        resp = show_tooltip(&resp, tokens, TooltipSpec::new(&label));
    }
    if resp.clicked() && enabled {
        state.focus_cursor = Some(NavigatorTreeNode::Section(section));
        state.focus_cursor_parent = None;
        state.keyboard_focus_sync_pending = false;
        focus_nav_tree_item(ui, &resp, state);
        intents.push(UiIntent::ToggleNavigatorSection { section });
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::Navigator });
    } else if enabled && state.keyboard_focus_sync_pending && state.focus_cursor == Some(NavigatorTreeNode::Section(section)) {
        state.keyboard_focus_sync_pending = false;
        focus_nav_tree_item(ui, &resp, state);
    } else if resp.has_focus() {
        lock_nav_tree_arrows(ui, resp.id);
        state.last_focused_tree_item_id = Some(resp.id);
    }
    let wid = section_header_widget_id(section);
    let a11y_lbl = label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TreeItem, enabled, a11y_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!collapsed));
    let header_disabled_reason = (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog"));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: wid,
            role: "treeitem",
            label: &label,
            command_id: None,
            value: Some(json!({
                "collapsed": collapsed,
                "expanded": !collapsed,
                "focused": focused,
                "count": count,
                "has_action": header_action.is_some(),
                "count_right_pt": count_right,
            })),
            enabled,
            disabled_reason: header_disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(&label),
        },
    );

    if let Some(action) = header_action {
        let btn_rect = Rect::from_min_max(Pos2::new(rect.right() - btn_w, rect.top()), rect.max);
        let mut btn_resp = ui.interact(
            btn_rect,
            ui.make_persistent_id(("nav_section_action", action.widget_id)),
            if action.enabled { Sense::click() } else { Sense::hover() },
        );
        if action.enabled {
            crate::egui_shell::widgets::paint_hover_row(
                ui,
                btn_rect,
                CornerRadius::same(tokens.metrics.radius_md),
                btn_resp.hovered(),
                false,
                tokens,
            );
        }
        let fg = if !action.enabled {
            tokens.text_disabled
        } else if btn_resp.hovered() {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        paint_icon_at(ui.painter(), btn_rect.center(), ICON_TEXT_PT, IconId::Plus, IconWeight::Regular, fg);
        let disabled_reason = (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")).or(action.disabled_reason);
        let summary = command_tooltip(app, action.command_id).map(|t| t.summary).filter(|s| !s.trim().is_empty());
        btn_resp = show_tooltip(
            &btn_resp,
            tokens,
            TooltipSpec { title: action.label, shortcut: None, summary, disabled_reason: (!action.enabled).then_some(disabled_reason).flatten() },
        );
        if btn_resp.clicked() && action.enabled {
            match section {
                SheetSection::Info => {
                    if let Some(first_info) = doc.info_sheets.first() {
                        intents.push_engine("sheet.duplicate", json!({ "sheet_id": first_info.id.as_str() }));
                    }
                }
                SheetSection::Graphs => {
                    let active_ds = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id));
                    if let Some(src) = active_ds.or_else(|| doc.data_sheets.first()) {
                        intents.push_engine("graph.create", json!({ "data_sheet_id": src.id.as_str() }));
                    }
                }
                SheetSection::Layouts => intents.push_engine("layout.create", json!({})),
                SheetSection::Data | SheetSection::Analyses => {}
            }
        }
        let a11y_btn_lbl = action.label.to_owned();
        btn_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, action.enabled, a11y_btn_lbl.clone()));
        meta.record_response(
            ui,
            &btn_resp,
            FrameInspectEntryInput {
                widget_id: action.widget_id,
                role: "button",
                label: action.label,
                command_id: Some(action.command_id),
                value: None,
                enabled: action.enabled,
                disabled_reason: (!action.enabled).then_some(disabled_reason).flatten(),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}
