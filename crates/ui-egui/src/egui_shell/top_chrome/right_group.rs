//! Top-bar right utility group, inline unified search capsule/dropdown, and macOS merged title strip.

use std::sync::Arc;

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, SplitWorkspaceState};
use crate::egui_shell::command_palette::{
    SEARCH_EMPTY_SUBTITLE, commit_unified_search_item_with_live, disabled_reason_for_item, paint_inline_ghost_completion,
    paint_unified_search_row_content, render_search_empty_state, resolve_palette_route, select_empty_search_quip,
};
use crate::egui_shell::top_bar_fit::SearchVisibility;
use crate::egui_shell::ui_kit::{InteractiveChromeSpec, LinkButtonSpec, TooltipSpec, link_button, paint_interactive_chrome_with_focus, show_tooltip};
use crate::egui_shell::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::{command_tooltip, format_shortcut_for_platform_locale};
use crate::search_engine::{SearchRecents, UnifiedSearchAction, compute_ghost_completion};
use crate::tr;

use super::icons::{CommandPaletteIconSpec, SplitIconSpec, render_command_palette_icon_button, render_split_icon_button};
use super::{
    DropdownMenuContainerSpec, Tier1Anchors, Tier1BarInput, Tier1PopupsInput, TopChromeEguiState, TopChromeLiveViews, modal_reason,
    record_dropdown_menu_container,
};

#[derive(Clone, Copy)]
pub(super) struct UnifiedRightGroupSpec<'a> {
    pub(super) input: Tier1BarInput<'a>,
    pub(super) search_vis: SearchVisibility,
    pub(super) split_toggle: bool,
}

pub(super) fn render_unified_right_group(
    ui: &mut egui::Ui,
    spec: UnifiedRightGroupSpec<'_>,
    state: &mut TopChromeEguiState,
    anchors: &mut Tier1Anchors,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let UnifiedRightGroupSpec { input: Tier1BarInput { app, ctx_in, enabled }, search_vis, split_toggle } = spec;
    let tokens = ctx_in.tokens;
    if !matches!(search_vis, SearchVisibility::Hidden) {
        let base_label = tr(&app.locale, "toolbar.palette");
        let plat_shortcut = format_shortcut_for_platform_locale(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"), &app.locale);
        let selected = matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
        let tip_text = command_tooltip(app, "ui.palette.open").map(|t| t.summary).unwrap_or("");
        match search_vis {
            SearchVisibility::Field => {
                let capsule_rect = render_inline_search_capsule(
                    ui,
                    InlineSearchCapsuleSpec {
                        app,
                        tokens,
                        search_recents: ctx_in.search_recents,
                        live: ctx_in.live,
                        base_label,
                        plat_shortcut: &plat_shortcut,
                        tip_text,
                        selected,
                        enabled,
                    },
                    state,
                    meta,
                    intents,
                );
                anchors.search_capsule = Some(capsule_rect);
            }
            SearchVisibility::Icon | SearchVisibility::Hidden => {
                state.search_dropdown_open = false;
                let pal_resp = render_command_palette_icon_button(
                    ui,
                    tokens,
                    meta,
                    CommandPaletteIconSpec { label: base_label, shortcut: &plat_shortcut, summary: tip_text, selected, enabled, in_grid: true },
                );
                if pal_resp.clicked() && enabled {
                    state.close_all_popups();
                    intents.push(UiIntent::SetPaletteOpen { open: true });
                }
            }
        }
    } else {
        state.search_dropdown_open = false;
    }

    if split_toggle {
        let split_sc = app
            .shortcuts
            .active_combo("ui.split.toggle")
            .filter(|s| !s.trim().is_empty())
            .map(|combo| format_shortcut_for_platform_locale(combo, &app.locale));
        let split_enabled = enabled && app.document().total_sheet_count() > 0;
        let split_reason = if !enabled {
            Some("modal dialog is active")
        } else if app.document().total_sheet_count() == 0 {
            Some(tr(&app.locale, "toolbar.split.empty_disabled_reason"))
        } else {
            None
        };
        let selected = app.split.enabled || state.split_menu_open;
        let split_resp = render_split_icon_button(
            ui,
            tokens,
            meta,
            SplitIconSpec {
                shortcut: split_sc.as_deref(),
                summary: tr(&app.locale, "tooltip.split.summary"),
                selected,
                enabled: split_enabled,
                disabled_reason: split_reason,
                in_grid: !ctx_in.host_draws_menu_bar,
            },
        );
        anchors.split = Some(split_resp.rect);
        if split_resp.clicked() && split_enabled {
            let next = !state.split_menu_open;
            state.close_all_popups();
            state.split_menu_open = next;
        }
    }
}

#[derive(Clone, Copy)]
struct InlineSearchCapsuleSpec<'a> {
    app: &'a UiApp,
    tokens: &'a Tokens,
    search_recents: &'a SearchRecents,
    live: TopChromeLiveViews,
    base_label: &'a str,
    plat_shortcut: &'a str,
    tip_text: &'a str,
    selected: bool,
    enabled: bool,
}

fn render_inline_search_capsule(
    ui: &mut egui::Ui,
    spec: InlineSearchCapsuleSpec<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> Rect {
    let InlineSearchCapsuleSpec { app, tokens, search_recents, live, base_label, plat_shortcut, tip_text, selected, enabled } = spec;
    let search_input_id = Id::unique("egui_shell.toolbar.search_input");
    let input_focused = ui.ctx().memory(|m| m.focused()) == Some(search_input_id);

    if enabled && (state.search_dropdown_open || input_focused) {
        consume_inline_search_keys(ui.ctx(), app, live, state, search_recents, search_input_id, intents);
    }

    let sc_font_pt = crate::egui_shell::fonts::SHORTCUT_PILL_FONT_PT;
    let (sc_galley, _) = layout_single_line_job(ui.painter(), plat_shortcut, 64.0, tokens.text_muted, sc_font_pt);
    let kbd_btn_w = (sc_galley.size().x + 12.0).clamp_or_lo(32.0, 68.0);
    let capsule_w = SEARCH_CAPSULE_W_PT;
    let capsule_h = tokens.metrics.min_toolbar_target_pt;
    let input_w = (capsule_w - kbd_btn_w - 10.0).max(72.0);

    let frame_stroke = if input_focused && enabled {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else {
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.input_border)
    };
    let frame_fill = if enabled { tokens.surface_card } else { tokens.panel_bg };

    let capsule_resp = egui::Frame::NONE
        .fill(frame_fill)
        .stroke(frame_stroke)
        .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.set_height(capsule_h - 4.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let prev_query = state.search_query.clone();
                let search_hint = tr(&app.locale, "palette.inline_search_hint");
                let edit_out = ui
                    .add_enabled_ui(enabled, |ui| {
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.search_query)
                            .id(search_input_id)
                            .frame(egui::Frame::NONE)
                            .hint_text(search_hint)
                            .desired_width(input_w)
                            .min_size(Vec2::new(input_w, (capsule_h - 4.0).max(tokens.metrics.min_hit_target_pt)))
                            .show(ui)
                    })
                    .inner;
                let edit_resp = edit_out.response.clone();
                if enabled && (edit_resp.gained_focus() || edit_resp.changed() || edit_resp.clicked()) {
                    state.close_menus_keep_search();
                    state.search_dropdown_open = true;
                }
                if state.search_query != prev_query {
                    state.search_selected_index = 0;
                }
                if enabled && !state.search_query.is_empty() && (edit_resp.has_focus() || state.search_dropdown_open) {
                    let top_hits = state.query_cache.query(app, &state.search_query, 1, search_recents).to_vec();
                    if let Some(suffix) = compute_ghost_completion(&state.search_query, top_hits.first()) {
                        paint_inline_ghost_completion(ui, &edit_out, &state.search_query, &suffix, tokens);
                    }
                }
                meta.record_response(
                    ui,
                    &edit_resp,
                    FrameInspectEntryInput {
                        widget_id: "toolbar.search_input",
                        role: "textbox",
                        label: search_hint,
                        command_id: None,
                        value: Some(json!(state.search_query)),
                        enabled,
                        disabled_reason: modal_reason(enabled),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );

                let pill_h = (capsule_h - tokens.metrics.space_md).max(20.0);
                let (pal_rect, mut pal_resp) =
                    ui.allocate_exact_size(Vec2::new(kbd_btn_w, pill_h), if enabled { Sense::click() } else { Sense::hover() });
                if !enabled {
                    pal_resp = pal_resp.on_hover_cursor(egui::CursorIcon::Default);
                }
                let pill_radius = CornerRadius::same(tokens.metrics.radius_sm);
                paint_interactive_chrome_with_focus(
                    ui,
                    pal_rect,
                    tokens,
                    InteractiveChromeSpec {
                        radius: pill_radius,
                        base_bg: Color32::TRANSPARENT,
                        base_border: matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast).then_some(tokens.border),
                        hovered: pal_resp.hovered(),
                        selected,
                        pressed: pal_resp.is_pointer_button_down_on(),
                        enabled,
                    },
                    pal_resp.has_focus(),
                );
                let pill_fg = if !enabled {
                    tokens.text_disabled
                } else if selected {
                    tokens.text_strong
                } else {
                    tokens.text_muted
                };
                let (pill_galley, _) = layout_single_line_job(ui.painter(), plat_shortcut, (kbd_btn_w - 6.0).max(16.0), pill_fg, sc_font_pt);
                let pill_y = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), pal_rect, &pill_galley);
                ui.painter().with_clip_rect(pal_rect.shrink(1.0)).galley(
                    Pos2::new(pal_rect.center().x - pill_galley.size().x * 0.5, pill_y),
                    pill_galley,
                    pill_fg,
                );
                let pal_resp = show_tooltip(
                    &pal_resp,
                    tokens,
                    TooltipSpec {
                        title: base_label,
                        shortcut: Some(plat_shortcut),
                        summary: (!tip_text.is_empty()).then_some(tip_text),
                        disabled_reason: modal_reason(enabled),
                    },
                );
                let ak_lbl = base_label.to_owned();
                pal_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_lbl.clone()));
                meta.record_response(
                    ui,
                    &pal_resp,
                    FrameInspectEntryInput {
                        widget_id: "toolbar.command_palette",
                        role: "button",
                        label: base_label,
                        command_id: Some("ui.palette.open"),
                        value: Some(json!(selected)),
                        enabled,
                        disabled_reason: modal_reason(enabled),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if pal_resp.clicked() && enabled {
                    let carry = state.search_query.clone();
                    state.close_all_popups();
                    if carry.is_empty() {
                        intents.push(UiIntent::SetPaletteOpen { open: true });
                    } else {
                        intents.push(UiIntent::OpenPaletteWithQuery { query: carry });
                    }
                }
            });
        });

    capsule_resp.response.rect
}

pub(crate) fn query_inline_search_items(
    app: &UiApp,
    live: TopChromeLiveViews,
    cache: &mut crate::search_engine::UnifiedQueryCache,
    query: &str,
    recents: &SearchRecents,
) -> Vec<crate::search_engine::UnifiedSearchItem> {
    let mut items = cache.query(app, query, 10, recents).to_vec();
    for item in &mut items {
        if let UnifiedSearchAction::RunCommand { command_id, is_ui_command } = &item.action {
            let live_ok = live.ui_command_enabled(app, command_id);
            let route_ok = matches!(command_id.as_str(), "sheet.delete" | "ui.info.removeConstant")
                || resolve_palette_route(app, command_id, *is_ui_command).is_some();
            item.enabled = command_id != "ui.result.applyRemediation" && live_ok && route_ok;
        }
    }
    items
}

fn consume_inline_search_keys(
    ctx: &egui::Context,
    app: &UiApp,
    live: TopChromeLiveViews,
    state: &mut TopChromeEguiState,
    search_recents: &SearchRecents,
    search_input_id: Id,
    intents: &mut PendingUiIntents,
) {
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        state.search_dropdown_open = false;
        ctx.memory_mut(|m| m.surrender_focus(search_input_id));
        return;
    }
    let items = query_inline_search_items(app, live, &mut state.query_cache, &state.search_query, search_recents);
    if !items.is_empty() && state.search_selected_index >= items.len() {
        state.search_selected_index = items.len() - 1;
    }
    if let Some(suffix) = compute_ghost_completion(&state.search_query, items.first())
        && !suffix.is_empty()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Tab)
    {
        state.search_query.push_str(&suffix);
        state.search_selected_index = 0;
        return;
    }
    if !items.is_empty() {
        if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::ArrowDown) {
            state.search_selected_index = (state.search_selected_index + 1) % items.len();
            state.search_dropdown_open = true;
        } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::ArrowUp) {
            state.search_selected_index = if state.search_selected_index == 0 { items.len() - 1 } else { state.search_selected_index - 1 };
            state.search_dropdown_open = true;
        }
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
        && let Some(item) = items.get(state.search_selected_index)
        && item.enabled
    {
        commit_unified_search_item_with_live(app, Some(live), item, intents);
        state.search_dropdown_open = false;
        state.search_query.clear();
        ctx.memory_mut(|m| m.surrender_focus(search_input_id));
    }
}

pub(super) fn render_inline_search_dropdown(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let items = query_inline_search_items(input.app, input.live, &mut state.query_cache, &state.search_query, input.search_recents);
    if items.is_empty() {
        state.search_selected_index = 0;
    } else if state.search_selected_index >= items.len() {
        state.search_selected_index = items.len() - 1;
    }

    let screen = ctx.content_rect();
    let tokens = input.tokens;
    let plat_shortcut =
        format_shortcut_for_platform_locale(input.app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"), &input.app.locale);
    let footer_label = tr(&input.app.locale, "palette.open_full_search").replace("{shortcut}", &plat_shortcut);
    let measured_w = ctx.fonts_mut(|f| {
        let title_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
        let small_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let mut max_w = f.layout_no_wrap(footer_label.clone(), small_font.clone(), tokens.text_primary).size().x.ceil() + 24.0;
        if items.is_empty() {
            let quip = select_empty_search_quip(&state.search_query);
            let head_w = f.layout_no_wrap(quip.to_owned(), title_font.clone(), tokens.text_primary).size().x.ceil() + 24.0;
            let empty_sub = tr(&input.app.locale, "palette.empty_subtitle");
            let sub_str = if empty_sub.is_empty() { SEARCH_EMPTY_SUBTITLE } else { empty_sub };
            let sub_w = f.layout_no_wrap(sub_str.to_owned(), small_font.clone(), tokens.text_muted).size().x.ceil() + 24.0;
            max_w = max_w.max(head_w).max(sub_w);
        } else {
            for item in &items {
                let bw = (f.layout_no_wrap(item.category_badge.clone(), small_font.clone(), tokens.text_primary).size().x
                    + tokens.metrics.space_sm * 2.0
                    + tokens.metrics.space_xs)
                    .ceil()
                    .max(48.0);
                let tw = f.layout_no_wrap(item.title.clone(), title_font.clone(), tokens.text_strong).size().x.ceil();
                let sw = if item.subtitle.is_empty() {
                    0.0
                } else {
                    f.layout_no_wrap(format!("· {}", item.subtitle), small_font.clone(), tokens.text_muted).size().x.ceil() + 8.0
                };
                let scw = if item.shortcut.is_empty() {
                    0.0
                } else {
                    let psc = format_shortcut_for_platform_locale(&item.shortcut, &input.app.locale);
                    f.layout_no_wrap(psc, small_font.clone(), tokens.text_muted).size().x.ceil() + 18.0
                };
                max_w = max_w.max(bw + tw + sw + scw + 36.0);
            }
        }
        max_w
    });
    let max_popup_w = (screen.width() - 16.0).clamp_or_lo(180.0, 420.0);
    let min_popup_w = 180.0_f32.min(max_popup_w);
    let popup_w = (measured_w + 14.0).ceil().clamp_or_lo(min_popup_w, max_popup_w);
    let inner_w = (popup_w - 14.0).max(120.0);
    let desired_y = (anchor.bottom() + 4.0).clamp_or_lo(screen.top() + 4.0, (screen.bottom() - 84.0).max(screen.top() + 4.0));
    let avail_below = (screen.bottom() - desired_y - 4.0).max(80.0);
    let est_h = (if items.is_empty() { 132.0 } else { (items.len() as f32) * 32.0 + 44.0 }).min(avail_below);
    let max_list_h = (avail_below - 48.0).max(48.0);
    let desired_x = (anchor.right() - popup_w).clamp_or_lo(screen.left() + 4.0, (screen.right() - popup_w - 4.0).max(screen.left() + 4.0));

    // popup-size-exempt: bounded live-search results popover with custom badge/subtitle rows and explicit set_width
    let area_resp = egui::Area::new(Id::unique("egui_shell.toolbar.search_dropdown"))
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .default_size(Vec2::new(popup_w, est_h))
        .fade_in(false)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            #[allow(clippy::cast_possible_truncation)]
            let pad = tokens.metrics.space_md as i8;
            let row_radius = crate::egui_shell::ui_kit::nested_corner_radius(tokens.metrics.radius_lg, tokens.metrics.space_md, tokens);
            crate::egui_shell::ui_kit::show_float_frame(ui, tokens, egui::Margin::same(pad), CornerRadius::same(tokens.metrics.radius_lg), |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                if items.is_empty() {
                    render_search_empty_state(ui, tokens, &state.search_query, true);
                } else {
                    crate::egui_shell::ui_kit::apply_platform_scroll_style(ui, tokens);
                    egui::ScrollArea::vertical().id_salt("toolbar.search_scroll").max_height(max_list_h).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(inner_w);
                        for (idx, item) in items.iter().enumerate() {
                            let is_selected = idx == state.search_selected_index;
                            let row_w = inner_w;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(row_w, 30.0), if item.enabled { Sense::click() } else { Sense::hover() });
                            let bg = if !item.enabled {
                                Color32::TRANSPARENT
                            } else if is_selected {
                                tokens.active_bg
                            } else if resp.hovered() {
                                tokens.hover_bg
                            } else {
                                Color32::TRANSPARENT
                            };
                            let border = if is_selected { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent) } else { Stroke::NONE };
                            crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, row_radius, bg, border, StrokeKind::Inside);
                            let row_paint = paint_unified_search_row_content(ui, rect, item, tokens);
                            let command_id_opt = match &item.action {
                                UnifiedSearchAction::RunCommand { command_id, .. } => Some(command_id.as_str()),
                                _ => None,
                            };
                            let wid = format!("toolbar.search_item.{idx}");
                            let disabled_reason = (!item.enabled).then(|| disabled_reason_for_item(input.app, item));
                            meta.record_ranked_response(
                                ui,
                                &resp,
                                FrameInspectEntryInput {
                                    widget_id: &wid,
                                    role: "button",
                                    label: &item.title,
                                    command_id: command_id_opt,
                                    value: row_paint.subtitle_visible.then(|| json!(item.subtitle)),
                                    enabled: item.enabled,
                                    disabled_reason,
                                    z_layer: ZLayer::DropdownMenu,
                                    ellipsized: row_paint.title_ellipsized,
                                    full_label: row_paint.title_ellipsized.then_some(item.title.as_str()),
                                },
                                ActionRank::Secondary,
                            );
                            if resp.clicked() && item.enabled {
                                commit_unified_search_item_with_live(input.app, Some(input.live), item, intents);
                                state.search_dropdown_open = false;
                                state.search_query.clear();
                            }
                        }
                    });
                }

                ui.separator();
                let footer_resp = link_button(
                    ui,
                    tokens,
                    meta,
                    LinkButtonSpec {
                        font_size: tokens.metrics.font_ui_small_pt,
                        command_id: Some("ui.palette.open"),
                        min_width: Some(inner_w),
                        center_text: true,
                        pad_x: 6.0,
                        ..LinkButtonSpec::new("toolbar.search_open_palette", &footer_label, ZLayer::DropdownMenu)
                    },
                );
                if footer_resp.clicked() {
                    let carry = state.search_query.clone();
                    state.search_dropdown_open = false;
                    intents.push(UiIntent::OpenPaletteWithQuery { query: carry });
                }
            });
        });

    let popup_rect = area_resp.response.rect;
    let search_sugg_lbl = tr(&input.app.locale, "palette.search_suggestions");
    area_resp.response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, search_sugg_lbl));
    record_dropdown_menu_container(
        meta,
        DropdownMenuContainerSpec {
            egui_id: area_resp.response.id,
            widget_id: String::from("toolbar.search_dropdown"),
            label: search_sugg_lbl.to_owned(),
            command_id: None,
            value: Some(json!({ "count": items.len(), "anchor_rect": [anchor.min.x, anchor.min.y, anchor.max.x, anchor.max.y] })),
            enabled: true,
            unclipped_rect: popup_rect,
            clipped_rect: meta.viewport_rect.intersect(popup_rect),
        },
    );

    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
    });
    if clicked_outside {
        state.search_dropdown_open = false;
    }
}

pub(super) const SEARCH_CAPSULE_W_PT: f32 = 176.0;

pub(crate) fn viewport_command_for_titlebar_double_click(
    action: curvebook_platform::MacosTitlebarDoubleClickAction,
    is_maximized: bool,
) -> Option<egui::ViewportCommand> {
    match action {
        curvebook_platform::MacosTitlebarDoubleClickAction::Maximize => Some(egui::ViewportCommand::Maximized(!is_maximized)),
        curvebook_platform::MacosTitlebarDoubleClickAction::Minimize => Some(egui::ViewportCommand::Minimized(true)),
        curvebook_platform::MacosTitlebarDoubleClickAction::None => None,
    }
}

fn handle_top_strip_drag_zone(ui: &mut egui::Ui, rect: Rect, salt: &str, state: &TopChromeEguiState, enabled: bool, is_maximized: bool) {
    if !rect.is_positive() {
        return;
    }
    let resp = ui.interact(rect, Id::unique(salt), if enabled { Sense::click_and_drag() } else { Sense::hover() });
    if !enabled {
        return;
    }
    if resp.double_clicked_by(egui::PointerButton::Primary) {
        let action = state.titlebar_double_click_override.unwrap_or_else(curvebook_platform::macos_titlebar_double_click_action);
        if let Some(cmd) = viewport_command_for_titlebar_double_click(action, is_maximized) {
            ui.ctx().send_viewport_cmd(cmd);
        }
    } else if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

fn render_macos_top_strip_title(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    middle_rect: Rect,
    window_center_x: f32,
    project_title: &str,
    dirty: bool,
) {
    let m = tokens.metrics;
    let avail_w = (middle_rect.width() - m.space_md).max(0.0);
    if avail_w < 36.0 {
        return;
    }
    let font = crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens);
    let pad_x = m.space_xs;
    let dot_galley = ui.painter().layout_no_wrap(String::from(" •"), font.clone(), tokens.text_strong);
    let dot_w = dot_galley.size().x;
    let text_max = (avail_w - pad_x * 2.0 - dot_w).max(16.0);
    let (title_galley, ellipsized) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), project_title, font, tokens.text_strong, text_max, true);
    let slot_w = (title_galley.size().x + dot_w + pad_x * 2.0).min(avail_w).max(m.min_hit_target_pt);
    let min_left = middle_rect.left() + m.space_xs;
    let max_left = (middle_rect.right() - m.space_xs - slot_w).max(min_left);
    let left = (window_center_x - slot_w * 0.5).clamp_or_lo(min_left, max_left).round();
    let slot_h = m.min_toolbar_target_pt.min(middle_rect.height());
    let top = (middle_rect.center().y - slot_h * 0.5).round();
    let slot_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(slot_w, slot_h));

    let resp = ui.interact(slot_rect, Id::unique("egui_shell.toolbar.project_title"), Sense::hover());
    let title_y = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), slot_rect, &title_galley);
    let text_x = slot_rect.left() + pad_x;
    let title_draw_w = title_galley.size().x;
    ui.painter().with_clip_rect(slot_rect.shrink(m.space_xxs)).galley(Pos2::new(text_x, title_y), title_galley, tokens.text_strong);
    if dirty {
        let dot_y = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), slot_rect, &dot_galley);
        ui.painter().with_clip_rect(slot_rect.shrink(m.space_xxs)).galley(Pos2::new(text_x + title_draw_w, dot_y), dot_galley, tokens.text_strong);
    }

    let display_title = if dirty { format!("{project_title} •") } else { project_title.to_owned() };
    let ak_label = display_title.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TitleBar, true, ak_label.clone()));
    let resp = if ellipsized { show_tooltip(&resp, tokens, TooltipSpec::new(&display_title)) } else { resp };
    if slot_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.project_title",
                role: "titlebar",
                label: &display_title,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(display_title.as_str()),
            },
        );
    }
}

pub(super) fn render_macos_top_strip(ui: &mut egui::Ui, input: Tier1BarInput<'_>, state: &TopChromeEguiState, meta: &mut FrameInspectMeta) {
    let Tier1BarInput { app: _, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    let m = tokens.metrics;
    let strip_rect = ui.available_rect_before_wrap();
    let side_pad = m.space_md;
    let traffic_inset =
        if ctx_in.is_fullscreen { 0.0 } else { state.traffic_light_inset_override_pt.unwrap_or(m.macos_traffic_lights_inset_w).max(0.0) };
    let middle_left = (strip_rect.left() + if traffic_inset > 0.0 { traffic_inset } else { side_pad }).min(strip_rect.right() - side_pad);
    let middle_right = (strip_rect.right() - side_pad).max(middle_left);
    let middle_rect = Rect::from_min_max(Pos2::new(middle_left, strip_rect.top()), Pos2::new(middle_right, strip_rect.bottom()));

    // V3.7: Merged macOS top strip carries traffic lights and centered title + dirty dot.
    // `Home`, `New`, `Undo`, `Redo`, `Pane`, and `Search` live in the Tier-2 captioned toolbar band.
    if traffic_inset > 0.0 {
        let inset_rect =
            Rect::from_min_max(strip_rect.min, Pos2::new((strip_rect.left() + traffic_inset).min(strip_rect.right()), strip_rect.bottom()));
        handle_top_strip_drag_zone(ui, inset_rect, "egui_shell.top_strip.inset_drag", state, enabled, ctx_in.is_maximized);
    }
    handle_top_strip_drag_zone(ui, middle_rect, "egui_shell.top_strip.drag", state, enabled, ctx_in.is_maximized);

    render_macos_top_strip_title(ui, tokens, meta, middle_rect, strip_rect.center().x, ctx_in.project_title, ctx_in.dirty);
}

pub(super) fn collect_two_up_pair(doc: &curvebook_doc::ProjectDocument, split: &SplitWorkspaceState) -> Option<(String, String)> {
    let ids: Vec<&str> = doc
        .data_sheets
        .iter()
        .map(|s| s.id.as_str())
        .chain(doc.result_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.graph_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.layout_sheets.iter().map(|s| s.id.as_str()))
        .collect();
    if ids.len() < 2 {
        return None;
    }
    let primary = doc.active_sheet_id.as_ref().or(split.primary_sheet_id.as_ref()).map_or(ids[0], SheetId::as_str);
    let secondary = ids.iter().copied().find(|&id| id != primary).unwrap_or(ids[1]);
    Some((primary.to_owned(), secondary.to_owned()))
}

pub(super) fn localized_home_label(locale: &str) -> &'static str {
    tr(locale, "chrome.home")
}

pub(super) fn layout_single_line_job(
    painter: &egui::Painter,
    text: &str,
    max_width: f32,
    color: Color32,
    font_size: f32,
) -> (Arc<egui::Galley>, bool) {
    crate::egui_shell::ui_kit::elided_galley(painter, text, FontId::proportional(font_size), color, max_width, true)
}

pub(super) fn render_single_line_title_badge(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    project_title: &str,
    dirty: bool,
    max_w: f32,
) {
    let text_max = (max_w - 8.0).max(16.0);
    let slot_title = format!("{project_title} •");
    let display_title = if dirty { slot_title.clone() } else { project_title.to_owned() };
    let font_pt = tokens.metrics.font_ui_small_pt;
    let (slot_galley, _) = layout_single_line_job(ui.painter(), &slot_title, text_max, tokens.text_strong, font_pt);
    let (galley, ellipsized) = layout_single_line_job(ui.painter(), &display_title, text_max, tokens.text_strong, font_pt);
    let w = (slot_galley.size().x + 8.0).min(max_w).max(24.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
    ui.painter().with_clip_rect(rect.shrink(2.0)).galley(
        Pos2::new(rect.left() + 4.0, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)),
        galley,
        tokens.text_strong,
    );
    let ak_label = display_title.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_label.clone()));
    let resp = if ellipsized { show_tooltip(&resp, tokens, TooltipSpec::new(&display_title)) } else { resp };
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.project_title",
                role: "label",
                label: &display_title,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(display_title.as_str()),
            },
        );
    }
}
