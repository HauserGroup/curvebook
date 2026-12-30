//! Curated in-window menu parity, submenu variant resolution, and Tier-1 menu bar rendering.

mod model;

use std::sync::Arc;

use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, Pos2, Sense, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{ButtonRole, TooltipSpec, control_stroke, egui_button, show_menu_item_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::i18n::{BETA_ACTIVE_LOCALES, locale_picker_label, normalize_locale};
use crate::inspect::ZLayer;
use crate::menus::command_disabled_reason_for_app;
use crate::menus::shortcuts::format_shortcut_for_platform_locale;
use crate::tr;

pub use model::{
    InWindowMenuItemParity, InWindowMenuNode, InWindowMenuSectionParity, collect_in_window_menu_sections, effective_menu_item_enabled,
    flatten_nodes_for_overflow, is_menu_item_visible, max_menu_nesting_depth, submenu_variants_for_command,
};
pub(super) use model::{localized_submenu_variant_label, next_unused_constant_name};

use super::right_group::{layout_single_line_job, render_single_line_title_badge};
use super::{
    DropdownMenuContainerSpec, MenuRenderCtx, Tier1BarInput, TopChromeEguiState, TopMenuButtonSpec, modal_reason, record_dropdown_menu_container,
};
use model::{
    CachedMenuBarSections, MenuBarCacheKey, is_menu_action_checked, is_submenu_variant_selected, split_variant_disabled_reason,
    submenu_disabled_reason, submenu_has_enabled_action,
};

fn apply_menu_popup_style(ui: &mut egui::Ui, tokens: &crate::egui_shell::Tokens) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    let spacing = ui.spacing_mut();
    spacing.button_padding = Vec2::new(10.0, 4.0);
    spacing.icon_spacing = 20.0;
    spacing.item_spacing = Vec2::new(6.0, 2.0);
    ui.visuals_mut().widgets.noninteractive.bg_stroke = egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.card_edge);
}

fn shortcut_rich_text(tokens: &crate::egui_shell::Tokens, shortcut: &str, enabled: bool) -> egui::RichText {
    egui::RichText::new(shortcut).color(if enabled { tokens.text_muted } else { tokens.text_disabled })
}

pub(super) fn render_tier1_menu_bar(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Tier1BarInput { app, ctx_in, enabled: _ } = input;
    let tokens = ctx_in.tokens;
    let total_w = ui.available_width().max(40.0);

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        state.active_in_window_menu = None;
        let menu_cache_key = MenuBarCacheKey::from_app(app, ctx_in.has_pending_edit, ctx_in.live);
        let menu_cache_id = egui::Id::unique("cb_tier1_menu_sections_cache");
        let sections: Arc<Vec<InWindowMenuSectionParity>> = ui.ctx().data_mut(|d| {
            if let Some(cached) = d.get_temp::<CachedMenuBarSections>(menu_cache_id)
                && cached.key == menu_cache_key
            {
                return Arc::clone(&cached.sections);
            }
            let mut built = collect_in_window_menu_sections(app);
            fn apply_live_item_override(app: &UiApp, has_pending_edit: bool, live: super::TopChromeLiveViews, item: &mut InWindowMenuItemParity) {
                if live.is_stage_hidden(app) && crate::menus::tooltips::command_requires_visible_stage(&item.command_id) {
                    item.enabled = false;
                } else if has_pending_edit && item.command_id == "edit.undo" {
                    item.enabled = true;
                    item.label = app.tr("menu.edit.undo").to_owned();
                } else if has_pending_edit && item.command_id == "edit.redo" {
                    item.enabled = false;
                    item.label = app.tr("menu.edit.redo").to_owned();
                } else if item.command_id.starts_with("ui.text.")
                    || matches!(
                        item.command_id.as_str(),
                        "ui.layout.bringToFront"
                            | "ui.layout.bringForward"
                            | "ui.layout.sendBackward"
                            | "ui.layout.sendToBack"
                            | "ui.info.removeConstant"
                    )
                {
                    item.enabled = effective_menu_item_enabled(&item.command_id, live.ui_command_enabled(app, &item.command_id));
                }
            }
            fn apply_live_menu_overrides(app: &UiApp, has_pending_edit: bool, live: super::TopChromeLiveViews, nodes: &mut [InWindowMenuNode]) {
                for node in nodes {
                    match node {
                        InWindowMenuNode::Action(item) => apply_live_item_override(app, has_pending_edit, live, item),
                        InWindowMenuNode::Submenu { children, .. } => apply_live_menu_overrides(app, has_pending_edit, live, children),
                        InWindowMenuNode::SectionHeader(_) | InWindowMenuNode::Separator => {}
                    }
                }
            }
            let effective_pending = ctx_in.has_pending_edit || app.egui_views.has_pending_edit(app.document());
            for sec in &mut built {
                for item in &mut sec.items {
                    apply_live_item_override(app, effective_pending, ctx_in.live, item);
                }
                apply_live_menu_overrides(app, effective_pending, ctx_in.live, &mut sec.nodes);
            }
            let arc = Arc::new(built);
            d.insert_temp(menu_cache_id, CachedMenuBarSections { key: menu_cache_key, sections: Arc::clone(&arc) });
            arc
        });
        let dirty_slot_title = format!("{} •", ctx_in.project_title);
        let menu_font_pt = tokens.metrics.font_ui_body_pt;
        let (title_galley, _) = layout_single_line_job(ui.painter(), &dirty_slot_title, 220.0, tokens.text_strong, menu_font_pt);
        let desired_title_w = (title_galley.size().x + 12.0).clamp_or_lo(48.0, 220.0);

        let all_menus_w: f32 = sections
            .iter()
            .map(|sec| {
                let (galley, _) = layout_single_line_job(ui.painter(), &sec.title, 160.0, tokens.text_primary, menu_font_pt);
                (galley.size().x + 14.0).clamp_or_lo(32.0, 174.0) + 4.0
            })
            .sum();
        let title_reserve = if total_w >= all_menus_w + desired_title_w + 8.0 { desired_title_w } else { 0.0 };
        let menu_budget = (total_w - title_reserve - if title_reserve > 0.0 { 8.0 } else { 0.0 }).max(54.0);
        render_inline_menu_bar(ui, input, &sections, menu_budget, state, meta, intents);

        let title_slack = (ui.available_width() - 4.0).max(0.0);
        if title_reserve > 0.0 && title_slack >= 48.0 {
            let filler = (ui.available_width() - title_slack.min(desired_title_w)).max(0.0);
            if filler > 0.0 {
                ui.add_space(filler);
            }
            let title_slot_w = title_slack.min(desired_title_w);
            render_single_line_title_badge(ui, tokens, meta, ctx_in.project_title, ctx_in.dirty, title_slot_w);
        }
    });
}

pub(super) fn render_inline_menu_bar(
    ui: &mut egui::Ui,
    input: Tier1BarInput<'_>,
    sections: &[InWindowMenuSectionParity],
    budget_w: f32,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Tier1BarInput { app, ctx_in, enabled } = input;
    let tokens = ctx_in.tokens;
    let prev_menu_opener = state.active_in_window_menu_opener.take();
    if sections.is_empty() {
        return;
    }

    let overflow_lbl = "⋯";
    let overflow_btn_w = 34.0;
    let mut visible_count = 0usize;
    let mut acc_w = 0.0_f32;
    let mut measured_widths = Vec::with_capacity(sections.len());
    let menu_font_pt = tokens.metrics.font_ui_body_pt;
    for sec in sections {
        let (galley, _) = layout_single_line_job(ui.painter(), &sec.title, 160.0, tokens.text_primary, menu_font_pt);
        measured_widths.push((galley.size().x + 14.0).clamp_or_lo(32.0, 174.0));
    }
    for (idx, w) in measured_widths.iter().enumerate() {
        let has_more_after = idx + 1 < sections.len();
        let reserve = if has_more_after { overflow_btn_w + 4.0 } else { 0.0 };
        if acc_w + *w + reserve <= budget_w {
            acc_w += *w + 4.0;
            visible_count += 1;
        } else {
            break;
        }
    }

    let actual_w = (acc_w + if visible_count < sections.len() { overflow_btn_w } else { 0.0 }).clamp_or_lo(34.0, budget_w);
    let mut first_menu_id: Option<egui::Id> = None;
    ui.allocate_ui(Vec2::new(actual_w, tokens.metrics.min_hit_target_pt), |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (sec, &sec_w) in sections.iter().take(visible_count).zip(measured_widths.iter()) {
                let btn_id =
                    render_top_menu_button(ui, TopMenuButtonSpec { app, tokens, sec, sec_w, enabled, live: ctx_in.live }, state, meta, intents);
                if first_menu_id.is_none() {
                    first_menu_id = Some(btn_id);
                }
            }
            if visible_count < sections.len() {
                let ov_size = Vec2::new(overflow_btn_w, tokens.metrics.min_hit_target_pt);
                let ov_resp = ui.add_enabled_ui(enabled, |ui| ui.allocate_response(ov_size, Sense::click())).inner;
                let ov_open = enabled && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&ov_resp));
                let ov_bg = if ov_open {
                    tokens.active_bg
                } else if ov_resp.hovered() && enabled {
                    tokens.hover_bg
                } else {
                    Color32::TRANSPARENT
                };
                let r = CornerRadius::same(tokens.metrics.radius_md);
                if ov_open || (ov_resp.hovered() && enabled) {
                    ui.painter().rect(ov_resp.rect, r, ov_bg, control_stroke(tokens, enabled, false, true), StrokeKind::Inside);
                }
                if ov_resp.has_focus() && enabled {
                    ui.painter().rect_stroke(
                        ov_resp.rect,
                        r,
                        egui::Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring),
                        StrokeKind::Inside,
                    );
                }
                let ov_fg = if enabled { tokens.text_primary } else { tokens.text_disabled };
                let (ov_galley, _) = layout_single_line_job(ui.painter(), overflow_lbl, (overflow_btn_w - 6.0).max(12.0), ov_fg, menu_font_pt);
                ui.painter().with_clip_rect(ov_resp.rect.shrink(2.0)).galley(
                    Pos2::new(ov_resp.rect.center().x - ov_galley.size().x * 0.5, ov_resp.rect.center().y - ov_galley.size().y * 0.5),
                    ov_galley,
                    ov_fg,
                );
                if first_menu_id.is_none() {
                    first_menu_id = Some(ov_resp.id);
                }
                let ov_lbl_text = tr(&app.locale, "toolbar.overflow");
                let ov_resp = crate::egui_shell::ui_kit::show_tooltip(
                    &ov_resp,
                    tokens,
                    TooltipSpec { title: ov_lbl_text, shortcut: None, summary: None, disabled_reason: modal_reason(enabled) },
                );
                let ak_lbl = ov_lbl_text.to_owned();
                ov_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_lbl.clone()));
                meta.record_response(
                    ui,
                    &ov_resp,
                    FrameInspectEntryInput {
                        widget_id: "menu.bar.overflow",
                        role: "menu",
                        label: tr(&app.locale, "toolbar.overflow"),
                        command_id: None,
                        value: Some(json!(ov_open)),
                        enabled,
                        disabled_reason: modal_reason(enabled),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if enabled {
                    let mctx = MenuRenderCtx { app, tokens, locale: tokens.locale, live: ctx_in.live };
                    show_instant_menu_popup(ui.ctx(), &ov_resp, |ui| {
                        apply_menu_popup_style(ui, mctx.tokens);
                        state.active_in_window_menu = Some(String::from("menu.bar.overflow"));
                        state.active_in_window_menu_opener = Some(ov_resp.id);
                        for sec in &sections[visible_count..] {
                            let flattened = flatten_nodes_for_overflow(&sec.nodes);
                            let sub = egui::containers::menu::SubMenuButton::new(&sec.title)
                                .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
                                .ui(ui, |ui| {
                                    apply_menu_popup_style(ui, mctx.tokens);
                                    let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, mctx.tokens);
                                    let max_h = (meta.viewport_rect.height() - 56.0).max(160.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt(("overflow_menu_scroll", &sec.menu_key))
                                        .animated(false)
                                        .auto_shrink([true, true])
                                        .max_height(max_h)
                                        .show(ui, |ui| {
                                            saved_scroll.restore(ui);
                                            render_section_menu_nodes(ui, mctx, &sec.menu_key, &flattened, true, meta, intents);
                                        });
                                    saved_scroll.restore(ui);
                                    record_menu_popup_container(
                                        ui,
                                        meta,
                                        MenuPopupContainerInput {
                                            unclipped_rect: ui.min_rect(),
                                            widget_id: &format!("popup.{}", sec.menu_key),
                                            label: &sec.title,
                                            command_id: None,
                                            value: Some(json!(true)),
                                            enabled: true,
                                        },
                                    );
                                });
                            record_menu_popup_response(
                                ui,
                                &sub.0,
                                meta,
                                MenuPopupInspect {
                                    widget_id: &sec.menu_key,
                                    label: &sec.title,
                                    command_id: None,
                                    selected: None,
                                    enabled: true,
                                    disabled_reason: None,
                                },
                            );
                        }
                        record_menu_popup_container(
                            ui,
                            meta,
                            MenuPopupContainerInput {
                                unclipped_rect: ui.min_rect(),
                                widget_id: "popup.menu.bar.overflow",
                                label: tr(&app.locale, "toolbar.overflow"),
                                command_id: None,
                                value: Some(json!(true)),
                                enabled: true,
                            },
                        );
                    });
                }
            }
        });
    });
    state.first_menu_button_id = first_menu_id;
    let (primary_pressed, interact_pos) = ui.ctx().input(|i| (i.pointer.primary_pressed(), i.pointer.interact_pos()));
    let pointer_pressed_outside = primary_pressed
        && prev_menu_opener.is_some_and(|op| ui.ctx().read_response(op).is_none_or(|r| interact_pos.is_none_or(|p| !r.rect.contains(p))));
    if (prev_menu_opener.is_some() || state.active_in_window_menu_opener.is_some())
        && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape)
    {
        egui::Popup::close_all(ui.ctx());
    }
    if let Some(prev_opener) = prev_menu_opener
        && state.active_in_window_menu_opener.is_none()
        && enabled
        && intents.is_empty()
        && !pointer_pressed_outside
        && !crate::egui_shell::ui_kit::is_text_edit_focused(ui.ctx())
    {
        ui.ctx().memory_mut(|m| m.request_focus(prev_opener));
    }
    handle_menu_bar_keyboard_activation(ui, app, enabled, state);
}

/// Decide whether the in-window menu bar should receive keyboard focus this frame.
///
/// `F10` always activates the menu bar; a lone `Alt` release activates it only when
/// `alt_selects_menu_bar` is explicitly enabled.
#[must_use]
pub const fn should_activate_menu_bar_from_keyboard(f10_pressed: bool, lone_alt_released: bool, alt_selects_menu_bar: bool) -> bool {
    f10_pressed || (lone_alt_released && alt_selects_menu_bar)
}

fn handle_menu_bar_keyboard_activation(ui: &egui::Ui, app: &UiApp, enabled: bool, state: &mut TopChromeEguiState) {
    if !enabled {
        state.alt_tap_armed = false;
        return;
    }
    let text_edit_focused = crate::egui_shell::ui_kit::is_text_edit_focused(ui.ctx());
    // Bare `F10` activates the menu bar; modified chords such as `Shift+F10` (context menu)
    // must pass through untouched because egui's logical modifier match ignores Shift on `NONE`.
    let bare_f10_event = ui.ctx().input(|i| {
        !i.modifiers.shift
            && i.events.iter().any(|ev| {
                matches!(
                    ev,
                    egui::Event::Key { key: egui::Key::F10, pressed: true, modifiers, .. }
                        if modifiers.matches_exact(egui::Modifiers::NONE)
                )
            })
    });
    let f10_pressed =
        !text_edit_focused && bare_f10_event && crate::egui_shell::ui_kit::consume_key_if(ui, enabled, egui::Modifiers::NONE, egui::Key::F10);

    let (alt_held, other_mod_held, any_key_or_pointer) = ui.ctx().input(|i| {
        let m = i.modifiers;
        let other_mod = m.ctrl || m.shift || m.mac_cmd || m.command;
        let any_key = i.events.iter().any(|ev| matches!(ev, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)));
        (m.alt, other_mod, any_key || i.pointer.any_pressed())
    });

    let mut lone_alt_released = false;
    if text_edit_focused || other_mod_held || any_key_or_pointer {
        state.alt_tap_armed = false;
    } else if alt_held {
        state.alt_tap_armed = true;
    } else if state.alt_tap_armed {
        state.alt_tap_armed = false;
        lone_alt_released = true;
    }

    if should_activate_menu_bar_from_keyboard(f10_pressed, lone_alt_released, app.alt_selects_menu_bar)
        && let Some(first_id) = state.first_menu_button_id
    {
        ui.ctx().memory_mut(|m| m.request_focus(first_id));
    }
}

fn render_top_menu_button(
    ui: &mut egui::Ui,
    spec: TopMenuButtonSpec<'_>,
    state: &mut TopChromeEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> egui::Id {
    let TopMenuButtonSpec { app, tokens, sec, sec_w, enabled, live } = spec;
    let (galley, ellipsized) =
        layout_single_line_job(ui.painter(), &sec.title, (sec_w - 10.0).max(16.0), tokens.text_primary, tokens.metrics.font_ui_body_pt);
    let resp = ui.add_enabled_ui(enabled, |ui| ui.allocate_response(Vec2::new(sec_w, tokens.metrics.min_hit_target_pt), Sense::click())).inner;
    let is_open = enabled && egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let bg = if is_open {
        tokens.active_bg
    } else if (resp.hovered() || resp.has_focus()) && enabled {
        tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let r = CornerRadius::same(tokens.metrics.radius_md);
    if is_open || ((resp.hovered() || resp.has_focus()) && enabled) {
        let stroke = if resp.has_focus() && !is_open {
            egui::Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
        } else {
            control_stroke(tokens, enabled, false, true)
        };
        ui.painter().rect(resp.rect, r, bg, stroke, StrokeKind::Inside);
    }
    let fg = if enabled { tokens.text_primary } else { tokens.text_disabled };
    ui.painter().with_clip_rect(resp.rect.shrink(3.0)).galley(
        Pos2::new(resp.rect.center().x - galley.size().x * 0.5, resp.rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    let ak_label = sec.title.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, ak_label.clone()));
    if resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &sec.menu_key,
                role: "menu",
                label: &sec.title,
                command_id: None,
                value: Some(json!(is_open)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(sec.title.as_str()),
            },
        );
    }

    if enabled {
        let mctx = MenuRenderCtx { app, tokens, locale: tokens.locale, live };
        show_instant_menu_popup(ui.ctx(), &resp, |ui| {
            apply_menu_popup_style(ui, mctx.tokens);
            state.active_in_window_menu = Some(sec.menu_key.clone());
            state.active_in_window_menu_opener = Some(resp.id);
            render_section_menu_nodes(ui, mctx, &sec.menu_key, &sec.nodes, false, meta, intents);
            record_menu_popup_container(
                ui,
                meta,
                MenuPopupContainerInput {
                    unclipped_rect: ui.min_rect(),
                    widget_id: &format!("popup.{}", sec.menu_key),
                    label: &sec.title,
                    command_id: None,
                    value: Some(json!(true)),
                    enabled: true,
                },
            );
        });
    }
    resp.id
}

/// Render an in-window `egui::Popup::menu` at `0 ms` with zero fade-in latency (`V9.1`, `DPD5`).
fn show_instant_menu_popup(ctx: &egui::Context, resp: &egui::Response, add_contents: impl FnOnce(&mut egui::Ui)) {
    let prev_anim = ctx.global_style().animation_time;
    if prev_anim > 0.0 {
        ctx.global_style_mut(|s| s.animation_time = 0.0);
    }
    egui::Popup::menu(resp).show(|ui| {
        ui.set_opacity(1.0);
        add_contents(ui);
    });
    if prev_anim > 0.0 {
        ctx.global_style_mut(|s| s.animation_time = prev_anim);
    }
}

struct MenuPopupContainerInput<'a> {
    unclipped_rect: egui::Rect,
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    value: Option<serde_json::Value>,
    enabled: bool,
}

fn record_menu_popup_container(ui: &mut egui::Ui, meta: &mut FrameInspectMeta, input: MenuPopupContainerInput<'_>) {
    let popup_rect = input.unclipped_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
    if !popup_rect.is_positive() {
        return;
    }
    let popup_id = ui.scope_id().with(input.widget_id);
    let p_resp = ui.interact(popup_rect, popup_id, Sense::hover());
    let p_lbl = input.label.to_owned();
    p_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, input.enabled, p_lbl.clone()));
    record_dropdown_menu_container(
        meta,
        DropdownMenuContainerSpec {
            egui_id: p_resp.id,
            widget_id: input.widget_id.to_owned(),
            label: input.label.to_owned(),
            command_id: input.command_id.map(str::to_owned),
            value: input.value,
            enabled: input.enabled,
            unclipped_rect: input.unclipped_rect,
            clipped_rect: popup_rect,
        },
    );
}

struct MenuPopupInspect<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    selected: Option<bool>,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn record_menu_popup_response(ui: &egui::Ui, resp: &egui::Response, meta: &mut FrameInspectMeta, spec: MenuPopupInspect<'_>) {
    if !resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        return;
    }
    let effective_disabled_reason = if spec.enabled { None } else { spec.disabled_reason };
    if let Some(reason) = effective_disabled_reason {
        ui.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_description(reason);
        });
    }
    meta.record_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "menuitem",
            label: spec.label,
            command_id: spec.command_id,
            value: spec.selected.map(|s| json!(s)),
            enabled: spec.enabled,
            disabled_reason: effective_disabled_reason,
            z_layer: ZLayer::DropdownMenu,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn attach_menu_item_a11y(ui: &egui::Ui, resp: &egui::Response, label: &str, enabled: bool, checked: Option<bool>) {
    let ak_lbl = label.to_owned();
    if let Some(is_checked) = checked {
        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, enabled, is_checked, ak_lbl.clone()));
        ui.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_toggled(if is_checked { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False });
        });
    } else {
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, ak_lbl.clone()));
    }
}

const fn menu_section_header_color(tokens: &crate::egui_shell::Tokens) -> Color32 {
    tokens.text_muted
}

fn render_menu_section_header(
    ui: &mut egui::Ui,
    tokens: &crate::egui_shell::Tokens,
    title: &str,
    reserve_check_gutter: bool,
    with_top_divider: bool,
    meta: &mut FrameInspectMeta,
    header_widget_id: &str,
) {
    if with_top_divider {
        ui.separator();
    }
    let left_pad = if reserve_check_gutter { 22.0 } else { 10.0 };
    let font = if crate::egui_shell::fonts::has_bold_font(ui.ctx()) {
        egui::FontId::new(tokens.metrics.font_ui_small_pt, egui::FontFamily::Name(Arc::from(crate::egui_shell::fonts::BOLD_FONT_FAMILY)))
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_small_pt)
    };
    let fg = menu_section_header_color(tokens);
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, fg);
    let min_size = Vec2::new(galley.size().x + left_pad + 10.0, (galley.size().y + 5.0).max(18.0));
    let (rect, resp) = ui.allocate_at_least(min_size, Sense::hover());
    ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(Pos2::new(rect.left() + left_pad, rect.top() + 3.0), galley, fg);
    let ak_lbl = title.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_lbl.clone()));
    if resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: header_widget_id,
                role: "label",
                label: title,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::DropdownMenu,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}

fn nodes_have_checkable_action(app: &UiApp, live: super::TopChromeLiveViews, nodes: &[InWindowMenuNode]) -> bool {
    nodes.iter().any(|node| matches!(node, InWindowMenuNode::Action(item) if is_menu_action_checked(app, live, &item.command_id).is_some()))
}

struct MenuNodeRenderOpts<'a> {
    section_key: &'a str,
    reserve_check_gutter: bool,
    flatten_submenus: bool,
    emitted_any: &'a mut bool,
    header_counter: &'a mut usize,
}

fn render_section_menu_nodes(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    section_key: &str,
    nodes: &[InWindowMenuNode],
    flatten_submenus: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let reserve_check_gutter = nodes_have_checkable_action(mctx.app, mctx.live, nodes);
    let mut emitted_any = false;
    let mut header_counter = 0usize;
    let mut pending_separator = false;
    for node in nodes {
        match node {
            InWindowMenuNode::SectionHeader(title) => {
                let wid = format!("menu.section.{section_key}.{header_counter}");
                header_counter += 1;
                render_menu_section_header(ui, mctx.tokens, title, reserve_check_gutter, emitted_any, meta, &wid);
                emitted_any = true;
                pending_separator = false;
            }
            InWindowMenuNode::Separator => {
                if emitted_any {
                    pending_separator = true;
                }
            }
            InWindowMenuNode::Action(item) => {
                let starts_flattened_section =
                    flatten_submenus && (submenu_variants_for_command(&item.command_id).is_some() || item.command_id == "ui.locale.set");
                if starts_flattened_section {
                    pending_separator = false;
                } else if pending_separator {
                    ui.separator();
                    pending_separator = false;
                }
                let mut opts = MenuNodeRenderOpts {
                    section_key,
                    reserve_check_gutter,
                    flatten_submenus,
                    emitted_any: &mut emitted_any,
                    header_counter: &mut header_counter,
                };
                render_menu_leaf_item(ui, mctx, item, &mut opts, meta, intents);
                emitted_any = true;
                if starts_flattened_section {
                    pending_separator = true;
                }
            }
            InWindowMenuNode::Submenu { id, title, children } => {
                if flatten_submenus {
                    let flat_children = flatten_nodes_for_overflow(children);
                    if !matches!(flat_children.first(), Some(InWindowMenuNode::SectionHeader(_))) {
                        let wid = format!("menu.section.{section_key}.{header_counter}");
                        header_counter += 1;
                        render_menu_section_header(ui, mctx.tokens, title, reserve_check_gutter, emitted_any, meta, &wid);
                        emitted_any = true;
                    }
                    pending_separator = false;
                    render_section_menu_nodes(ui, mctx, id, &flat_children, true, meta, intents);
                    continue;
                }
                if pending_separator {
                    ui.separator();
                    pending_separator = false;
                }
                let sub_enabled = submenu_has_enabled_action(children);
                let sub_disabled_reason = (!sub_enabled).then(|| submenu_disabled_reason(mctx.app, children)).flatten();
                let sub_title = if reserve_check_gutter { format!("    {title}") } else { title.clone() };
                let sub = ui
                    .add_enabled_ui(sub_enabled, |ui| {
                        ui.menu_button(sub_title, |ui| {
                            apply_menu_popup_style(ui, mctx.tokens);
                            render_section_menu_nodes(ui, mctx, id, children, false, meta, intents);
                        })
                    })
                    .inner;
                let sub_resp = show_menu_item_tooltip(
                    &sub.response,
                    mctx.tokens,
                    title,
                    false,
                    TooltipSpec { title, shortcut: None, summary: None, disabled_reason: sub_disabled_reason },
                );
                record_menu_popup_response(
                    ui,
                    &sub_resp,
                    meta,
                    MenuPopupInspect {
                        widget_id: id,
                        label: title,
                        command_id: None,
                        selected: None,
                        enabled: sub_enabled,
                        disabled_reason: sub_disabled_reason,
                    },
                );
                emitted_any = true;
            }
        }
    }
}

fn render_submenu_variant_items(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    item: &InWindowMenuItemParity,
    variants: &[(&'static str, &'static str)],
    disabled_reason: Option<&'static str>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let reserve_check_gutter = variants.iter().any(|&(_, variant)| is_submenu_variant_selected(mctx.app, &item.command_id, variant).is_some());
    for &(v_fallback, variant) in variants {
        let v_label = localized_submenu_variant_label(mctx.app.locale.as_str(), &item.command_id, variant, v_fallback);
        let is_selected = is_submenu_variant_selected(mctx.app, &item.command_id, variant);
        let v_enabled = item.enabled
            && if item.command_id == "ui.split.toggle" {
                let doc = mctx.app.document();
                match variant {
                    "data_graph" => !doc.data_sheets.is_empty() && !doc.graph_sheets.is_empty(),
                    "data_results" => !doc.data_sheets.is_empty() && !doc.result_sheets.is_empty(),
                    "two_up" => doc.data_sheets.len() + doc.result_sheets.len() + doc.graph_sheets.len() + doc.layout_sheets.len() >= 2,
                    _ => true,
                }
            } else {
                true
            };
        let v_disabled_reason = if !v_enabled {
            disabled_reason.or_else(|| (item.command_id == "ui.split.toggle").then(|| split_variant_disabled_reason(mctx.locale, variant)).flatten())
        } else {
            None
        };
        let selected = is_selected == Some(true);
        let display_label = if selected {
            format!("✓ {v_label}")
        } else if reserve_check_gutter {
            format!("    {v_label}")
        } else {
            v_label.to_owned()
        };
        let mut btn = egui_button(ui, display_label, ButtonRole::Ghost, false);
        let opt_shortcut = (!item.shortcut.is_empty()
            && ((item.command_id == "ui.canvas.applyPreset" && variant == "SingleColumn88mm")
                || (item.command_id == "ui.split.toggle" && variant == "toggle")))
            .then(|| format_shortcut_for_platform_locale(&item.shortcut, mctx.locale));
        if let Some(sc) = opt_shortcut.as_deref() {
            btn = btn.shortcut_text(shortcut_rich_text(mctx.tokens, sc, v_enabled));
        }
        let mut resp = ui.add_enabled(v_enabled, btn);
        attach_menu_item_a11y(ui, &resp, v_label, v_enabled, is_selected);
        if item.command_id == "sheet.setColorTag"
            && variant != "clear"
            && let Some((_, rgba)) =
                curvebook_doc::SHEET_COLOR_TAG_PRESETS.iter().find(|(_, c)| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b) == variant)
        {
            let sw_center = egui::pos2(resp.rect.right() - 12.0, resp.rect.center().y);
            let sw_col = egui::Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a);
            ui.painter().circle_filled(sw_center, 5.0, sw_col);
            ui.painter().circle_stroke(sw_center, 5.0, egui::Stroke::new(1.0, mctx.tokens.border));
        }
        resp = show_menu_item_tooltip(
            &resp,
            mctx.tokens,
            v_label,
            false,
            TooltipSpec { title: v_label, shortcut: opt_shortcut.as_deref(), summary: None, disabled_reason: v_disabled_reason },
        );
        record_menu_popup_response(
            ui,
            &resp,
            meta,
            MenuPopupInspect {
                widget_id: &format!("popup.menu.{}.opt.{}", item.command_id, variant),
                label: v_label,
                command_id: Some(&item.command_id),
                selected: is_selected,
                enabled: v_enabled,
                disabled_reason: v_disabled_reason,
            },
        );
        if resp.clicked() && v_enabled {
            push_menu_command_intent(mctx.app, &item.command_id, Some(variant), intents);
            ui.close();
        }
    }
}

struct LocaleOptionCtx<'a> {
    mctx: MenuRenderCtx<'a>,
    item: &'a InWindowMenuItemParity,
    active_canonical: &'a str,
    disabled_reason: Option<&'static str>,
    row_height_pt: f32,
}

fn render_locale_option_row(
    ui: &mut egui::Ui,
    ctx: &LocaleOptionCtx<'_>,
    idx: usize,
    loc: &str,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let canonical = normalize_locale(loc);
    let caption = locale_picker_label(loc);
    let is_selected = canonical == ctx.active_canonical;
    let display_caption = if is_selected { format!("✓ {caption}") } else { format!("    {caption}") };
    let btn = egui_button(ui, display_caption, ButtonRole::Ghost, false).min_size(Vec2::new(0.0, ctx.row_height_pt));
    let mut opt_resp = ui.add_enabled(ctx.item.enabled, btn);
    attach_menu_item_a11y(ui, &opt_resp, &caption, ctx.item.enabled, Some(is_selected));
    opt_resp = show_menu_item_tooltip(
        &opt_resp,
        ctx.mctx.tokens,
        &caption,
        false,
        TooltipSpec { title: &caption, shortcut: None, summary: None, disabled_reason: ctx.disabled_reason },
    );
    record_menu_popup_response(
        ui,
        &opt_resp,
        meta,
        MenuPopupInspect {
            widget_id: &format!("popup.menu.ui.locale.set.opt.{idx}"),
            label: &caption,
            command_id: Some("ui.locale.set"),
            selected: Some(is_selected),
            enabled: ctx.item.enabled,
            disabled_reason: ctx.disabled_reason,
        },
    );
    if opt_resp.clicked() && ctx.item.enabled {
        push_menu_command_intent(ctx.mctx.app, &ctx.item.command_id, Some(canonical), intents);
        ui.close();
    }
}

fn render_locale_variant_items(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    item: &InWindowMenuItemParity,
    disabled_reason: Option<&'static str>,
    row_height_pt: f32,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let active_canonical = normalize_locale(mctx.locale);
    let row_ctx = LocaleOptionCtx { mctx, item, active_canonical, disabled_reason, row_height_pt };

    for (idx, &loc) in BETA_ACTIVE_LOCALES.iter().enumerate() {
        render_locale_option_row(ui, &row_ctx, idx, loc, meta, intents);
    }
}

fn render_menu_leaf_item(
    ui: &mut egui::Ui,
    mctx: MenuRenderCtx<'_>,
    item: &InWindowMenuItemParity,
    opts: &mut MenuNodeRenderOpts<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let plat_shortcut = (!item.shortcut.is_empty()).then(|| format_shortcut_for_platform_locale(&item.shortcut, mctx.locale));
    let disabled_reason = (!item.enabled).then(|| command_disabled_reason_for_app(mctx.app, &item.command_id));
    let sub_trigger_label = if opts.reserve_check_gutter { format!("    {}", item.label) } else { item.label.clone() };
    if let Some(variants) = submenu_variants_for_command(&item.command_id) {
        if opts.flatten_submenus {
            let wid = format!("menu.section.{}.{}", opts.section_key, *opts.header_counter);
            *opts.header_counter += 1;
            render_menu_section_header(ui, mctx.tokens, &item.label, opts.reserve_check_gutter, *opts.emitted_any, meta, &wid);
            *opts.emitted_any = true;
            render_submenu_variant_items(ui, mctx, item, variants, disabled_reason, meta, intents);
            return;
        }
        let sub = ui
            .add_enabled_ui(item.enabled, |ui| {
                ui.menu_button(&sub_trigger_label, |ui| {
                    apply_menu_popup_style(ui, mctx.tokens);
                    render_submenu_variant_items(ui, mctx, item, variants, disabled_reason, meta, intents);
                })
            })
            .inner;
        let sub_resp = show_menu_item_tooltip(
            &sub.response,
            mctx.tokens,
            &item.label,
            false,
            TooltipSpec { title: &item.label, shortcut: plat_shortcut.as_deref(), summary: None, disabled_reason },
        );
        record_menu_popup_response(
            ui,
            &sub_resp,
            meta,
            MenuPopupInspect {
                widget_id: &format!("menu.{}", item.command_id),
                label: &item.label,
                command_id: Some(&item.command_id),
                selected: None,
                enabled: item.enabled,
                disabled_reason,
            },
        );
        return;
    }

    if item.command_id == "ui.locale.set" {
        const LOCALE_ROW_HEIGHT_PT: f32 = 24.0;
        const LOCALE_VISIBLE_ROWS: f32 = 9.0;
        const LOCALE_ROW_GAP_PT: f32 = 2.0;
        const LOCALE_SCROLL_MAX_H_PT: f32 = LOCALE_VISIBLE_ROWS * LOCALE_ROW_HEIGHT_PT + (LOCALE_VISIBLE_ROWS - 1.0) * LOCALE_ROW_GAP_PT;
        if opts.flatten_submenus {
            let wid = format!("menu.section.{}.{}", opts.section_key, *opts.header_counter);
            *opts.header_counter += 1;
            render_menu_section_header(ui, mctx.tokens, &item.label, opts.reserve_check_gutter, *opts.emitted_any, meta, &wid);
            *opts.emitted_any = true;
            render_locale_variant_items(ui, mctx, item, disabled_reason, LOCALE_ROW_HEIGHT_PT, meta, intents);
            return;
        }
        let sub = ui
            .add_enabled_ui(item.enabled, |ui| {
                egui::containers::menu::SubMenuButton::new(&sub_trigger_label)
                    .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
                    .ui(ui, |ui| {
                        apply_menu_popup_style(ui, mctx.tokens);
                        let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, mctx.tokens);
                        let scroll_out = egui::ScrollArea::vertical()
                            .id_salt("popup.menu.ui.locale.set")
                            .animated(false)
                            .min_scrolled_height(LOCALE_SCROLL_MAX_H_PT)
                            .max_height(LOCALE_SCROLL_MAX_H_PT)
                            .show(ui, |ui| {
                                saved_scroll.restore(ui);
                                render_locale_variant_items(ui, mctx, item, disabled_reason, LOCALE_ROW_HEIGHT_PT, meta, intents);
                            });
                        saved_scroll.restore(ui);
                        record_menu_popup_container(
                            ui,
                            meta,
                            MenuPopupContainerInput {
                                unclipped_rect: scroll_out.inner_rect,
                                widget_id: "popup.menu.ui.locale.set",
                                label: &item.label,
                                command_id: Some("ui.locale.set"),
                                value: None,
                                enabled: item.enabled,
                            },
                        );
                    })
            })
            .inner;
        let sub_resp = show_menu_item_tooltip(
            &sub.0,
            mctx.tokens,
            &item.label,
            false,
            TooltipSpec { title: &item.label, shortcut: plat_shortcut.as_deref(), summary: None, disabled_reason },
        );
        record_menu_popup_response(
            ui,
            &sub_resp,
            meta,
            MenuPopupInspect {
                widget_id: "menu.ui.locale.set",
                label: &item.label,
                command_id: Some("ui.locale.set"),
                selected: None,
                enabled: item.enabled,
                disabled_reason,
            },
        );
        return;
    }

    let is_checked = is_menu_action_checked(mctx.app, mctx.live, &item.command_id);
    let display_label = if is_checked == Some(true) {
        format!("✓ {}", item.label)
    } else if opts.reserve_check_gutter {
        format!("    {}", item.label)
    } else {
        item.label.clone()
    };
    let mut btn = egui_button(ui, display_label, ButtonRole::Ghost, false);
    if let Some(sc) = plat_shortcut.as_deref() {
        btn = btn.shortcut_text(shortcut_rich_text(mctx.tokens, sc, item.enabled));
    }
    let mut resp = ui.add_enabled(item.enabled, btn);
    attach_menu_item_a11y(ui, &resp, &item.label, item.enabled, is_checked);
    resp = show_menu_item_tooltip(
        &resp,
        mctx.tokens,
        &item.label,
        false,
        TooltipSpec { title: &item.label, shortcut: plat_shortcut.as_deref(), summary: None, disabled_reason },
    );
    record_menu_popup_response(
        ui,
        &resp,
        meta,
        MenuPopupInspect {
            widget_id: &format!("menu.{}", item.command_id),
            label: &item.label,
            command_id: Some(&item.command_id),
            selected: is_checked,
            enabled: item.enabled,
            disabled_reason,
        },
    );
    if resp.clicked() {
        push_menu_command_intent(mctx.app, &item.command_id, None, intents);
        ui.close();
    }
}

pub(super) fn push_menu_command_intent(app: &UiApp, command_id: &str, variant: Option<&str>, intents: &mut PendingUiIntents) {
    if let Some(var) = variant {
        match command_id {
            "ui.theme.set" => intents.push_ui("ui.theme.set", json!({ "mode": var })),
            "ui.locale.set" => intents.push_ui("ui.locale.set", json!({ "locale": var })),
            "ui.previewFilter.set" => intents.push_ui("ui.previewFilter.set", json!({ "filter": var })),
            "ui.workspace.preset" => intents.push_ui("ui.workspace.preset", json!({ "preset": var })),
            "ui.split.toggle" => {
                if var == "toggle" {
                    intents.push_ui("ui.split.toggle", json!({}));
                } else {
                    intents.push_ui("ui.split.toggle", json!({ "preset": var }));
                }
            }
            "ui.canvas.applyPreset" | "graph.applyCanvasPreset" | "layout.applyCanvasPreset" => {
                let doc = app.document();
                let target = match command_id {
                    "graph.applyCanvasPreset" => crate::control_io::host_routing::active_graph_sheet_id(doc),
                    "layout.applyCanvasPreset" => crate::control_io::host_routing::active_layout_sheet_id(doc),
                    _ => crate::control_io::host_routing::active_renderable_sheet_id(doc),
                };
                if let Some(sid) = target.filter(|id| !crate::control_io::host_routing::is_stage_hidden_by_overlay(app) && !doc.is_sheet_frozen(id)) {
                    intents.push_ui("ui.canvas.applyPreset", json!({ "sheet_id": sid.as_str(), "preset": var, "resize_mode": "KeepTypographyPt" }));
                } else {
                    let reason = command_disabled_reason_for_app(app, command_id);
                    intents.push(UiIntent::PublishNotice { severity: crate::dialogs_canvas::NoticeSeverity::Warning, message: reason.to_owned() });
                }
            }
            "sheet.setColorTag" => {
                if let Some(sid) = app.document().active_sheet_id.as_ref() {
                    let color_val = if var == "clear" { serde_json::Value::Null } else { json!(var) };
                    intents.push_engine("sheet.setColorTag", json!({ "sheet_id": sid.as_str(), "color": color_val }));
                }
            }
            other => intents.push_ui(other, json!({ "value": var })),
        }
        return;
    }
    if matches!(command_id, "ui.import.data.open" | "table.importCsv" | "table.importXlsx") {
        intents
            .push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::MenuOrCommand)));
        return;
    }
    if crate::menus::is_desktop_host_routed_command(command_id) {
        intents.push_ui(command_id, json!({}));
        return;
    }
    let is_ui = crate::menus::UI_COMMANDS.iter().any(|spec| spec.id == command_id)
        || command_id.starts_with("ui.")
        || command_id.starts_with("app.")
        || command_id == "view.zoomActualSize";
    match crate::egui_shell::command_palette::resolve_shell_command_route(app, command_id, is_ui) {
        Some(crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { command_id, params }) => {
            intents.push_ui(command_id, params);
        }
        Some(crate::egui_shell::command_palette::PaletteCommandRoute::EngineCommand { command_id, params }) => {
            intents.push_engine(command_id, params);
        }
        Some(crate::egui_shell::command_palette::PaletteCommandRoute::DirectIntent(intent)) => {
            intents.push(intent);
        }
        None => {
            let reason = command_disabled_reason_for_app(app, command_id);
            let message = if reason.trim().is_empty() { format!("Cannot run `{command_id}` in the current context.") } else { reason.to_owned() };
            intents.push(UiIntent::PublishNotice { severity: crate::dialogs_canvas::NoticeSeverity::Warning, message });
        }
    }
}

#[cfg(test)]
mod menu_bar_activation_tests {
    use super::should_activate_menu_bar_from_keyboard;

    #[test]
    fn f10_always_focuses_menu_bar_while_lone_alt_is_gated_on_preference() {
        assert!(should_activate_menu_bar_from_keyboard(true, false, false));
        assert!(should_activate_menu_bar_from_keyboard(true, false, true));
        assert!(!should_activate_menu_bar_from_keyboard(false, true, false));
        assert!(should_activate_menu_bar_from_keyboard(false, true, true));
        assert!(!should_activate_menu_bar_from_keyboard(false, false, true));
    }

    #[test]
    fn menu_dispatch_routes_exclude_cells_and_non_ui_prefix_ui_commands_cb1879_cb1880() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype};
        use curvebook_engine::Session;
        use curvebook_tools::GridCellCoord;

        let mut doc = ProjectDocument::default();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).expect("col");
        doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(col)).expect("ds")).expect("add");
        doc.select_in_navigator(&SheetId::new("d1")).expect("select");
        let mut app = crate::UiApp::from_session(Session::from_document(doc));
        app.grid.set_selected_coords_for_sheet(&SheetId::new("d1"), vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 0, 0)]);

        let mut intents = crate::egui_shell::PendingUiIntents::new();
        super::push_menu_command_intent(&app, "table.excludeCells", None, &mut intents);
        assert!(
            intents.intents().iter().any(|it| matches!(it, crate::egui_shell::UiIntent::EngineCommand { command_id, params } if command_id == "table.excludeCells" && params.get("cells").is_some())),
            "CB-1879: table.excludeCells from menu/toolbar must emit EngineCommand with selected cells"
        );

        for cmd in ["edit.copyGraphStyle", "edit.pasteGraphStyle", "help.copy_troubleshooting_info"] {
            let mut ui_intents = crate::egui_shell::PendingUiIntents::new();
            super::push_menu_command_intent(&app, cmd, None, &mut ui_intents);
            assert!(
                ui_intents.intents().iter().any(|it| matches!(it, crate::egui_shell::UiIntent::UiCommand { command_id, .. } if command_id == cmd)),
                "CB-1880: window menu must route UI command `{cmd}`"
            );
        }

        // Unroutable command surfaces a warning notice instead of silently doing nothing.
        let mut bad_intents = crate::egui_shell::PendingUiIntents::new();
        super::push_menu_command_intent(&app, "table.nonexistentCommand", None, &mut bad_intents);
        assert!(bad_intents.intents().iter().any(|it| matches!(it, crate::egui_shell::UiIntent::PublishNotice { .. })));

        // F33: ui.canvas.applyPreset on a DataSheet must not inject a hidden Graph sheet_id.
        let mut preset_intents = crate::egui_shell::PendingUiIntents::new();
        super::push_menu_command_intent(&app, "ui.canvas.applyPreset", Some("Slide16x9"), &mut preset_intents);
        assert!(preset_intents.intents().iter().all(|it| !matches!(it, crate::egui_shell::UiIntent::UiCommand { .. })));

        // F36: TopChromeLiveViews::ui_command_enabled honors has_pending_edit for Undo/Redo and blocks behind Launcher.
        let mut live = super::super::TopChromeLiveViews::from_app_and_views(&app, &app.egui_views);
        assert!(!live.ui_command_enabled(&app, "edit.undo"), "empty undo stack without pending edit");
        live.has_pending_edit = true;
        assert!(live.ui_command_enabled(&app, "edit.undo"), "pending inline edit enables Undo");
        assert!(!live.ui_command_enabled(&app, "edit.redo"), "pending inline edit disables Redo");
        live.launcher_open = true;
        assert!(!live.ui_command_enabled(&app, "edit.undo"), "Launcher hides stage and disables Undo even with pending edit");

        // F33b: graph/layout.applyCanvasPreset with variant refuse mismatched figure sheets.
        app.execute_command("graph.create", serde_json::json!({ "sheet_id": "g1", "data_sheet_id": "d1" })).expect("g1");
        app.execute_command("layout.create", serde_json::json!({ "sheet_id": "l1", "title": "L1" })).expect("l1");
        for (sheet, bad_cmd) in [("l1", "graph.applyCanvasPreset"), ("g1", "layout.applyCanvasPreset")] {
            app.execute_command("sheet.select", serde_json::json!({ "sheet_id": sheet })).expect("select");
            let mut bad = crate::egui_shell::PendingUiIntents::new();
            super::push_menu_command_intent(&app, bad_cmd, Some("Slide16x9"), &mut bad);
            assert!(bad.intents().iter().all(|it| !matches!(it, crate::egui_shell::UiIntent::UiCommand { .. })), "{bad_cmd} on {sheet}");
        }
    }
}
