//! Top-bar popups (split presets, overflow, dropdowns, graph-type & palette galleries) and action-intent helpers.

use curvebook_math::SafeClamp;
use egui::{CornerRadius, Id, Pos2, Rect, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{ChangeGraphTypeState, GraphTypeOption};
use crate::egui_shell::graph_modals::{active_graph_type_option_id, paint_graph_type_thumbnail};
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconWeight, ToolbarIconInk, paint_icon_at};
use crate::egui_shell::trailing_studio::{apply_graph_palette_intent, graph_palette_short_label};
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, GalleryItemSpec, GalleryMoreSpec, GalleryWellSpec, PopoverGallerySpec,
    TooltipSpec, action_menu_popup, apply_muted_scroll_visuals, capture_popover_opener, centered_singleline_text_y, clear_popover_opener,
    consume_key_if, consume_key_if_ctx, elided_galley, float_edge_color, measure_gallery_more_width, paint_focus_ring_snapped, paint_rect_snapped,
    paint_scroll_overflow_cue, popover_gallery, record_visible_viewport, restore_popover_opener, show_elevated_frame, show_tooltip_for_control,
};
use crate::egui_shell::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, UiIntent, rgba8_to_color32};
use crate::inspect::ZLayer;
use crate::menus::{CommandTooltip, command_tooltip, default_command_action_rank, format_shortcut_for_platform};
use crate::tr;
use curvebook_doc::SheetId;
use curvebook_palette::PaletteId;

use super::menu_parity::push_menu_command_intent;
use super::right_group::collect_two_up_pair;
use super::tier2_groups::detect_tier2_context;
use super::tier2_ribbon::DropdownOptionSpec;
use super::{ActiveDropdownState, Tier1PopupsInput, Tier2ActionInput, Tier2ActionSpec, Tier2SheetContext, TopChromeEguiState, modal_reason};

pub(super) fn render_split_preset_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = input.app.document();
    let first_ds = doc.data_sheets.first().map(|s| s.id.as_str().to_owned());
    let first_gs = doc.graph_sheets.first().map(|s| s.id.as_str().to_owned());
    let first_rs = doc.result_sheets.first().map(|s| s.id.as_str().to_owned());
    let two_up_pair = collect_two_up_pair(doc, &input.app.split);
    let (cur_primary, cur_secondary) = input.app.split.resolve_sheets(doc);
    let tokens = input.tokens;
    let locale = input.app.locale.as_str();

    let single_sel = !input.app.split.enabled;
    let dg_enabled = first_ds.is_some() && first_gs.is_some();
    let dr_enabled = first_ds.is_some() && first_rs.is_some();
    let two_enabled = two_up_pair.is_some();
    let p_is_data = cur_primary.as_ref().is_some_and(|id| doc.data_sheet(id).is_some());
    let s_is_graph = cur_secondary.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
    let s_is_result = cur_secondary.as_ref().is_some_and(|id| doc.result_sheet(id).is_some());
    let dg_sel = input.app.split.enabled
        && p_is_data
        && s_is_graph
        && (input.app.split.ratio - crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO).abs() <= 0.05;
    let dr_sel = input.app.split.enabled && p_is_data && s_is_result && !dg_sel;
    let two_sel = input.app.split.enabled && !dg_sel && !dr_sel;
    let swap_enabled = input.app.split.enabled && cur_primary.is_some() && cur_secondary.is_some();

    let entries = [
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.single", tr(locale, "toolbar.split.preset.single"))
                .selected(single_sel)
                .value(Some(json!(single_sel))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.data_graph", tr(locale, "menu.window.split.data_graph"))
                .selected(dg_sel)
                .enabled(dg_enabled)
                .disabled_reason((!dg_enabled).then_some(tr(locale, "menu.window.split.need_data_graph")))
                .value(Some(json!(dg_sel))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.data_results", tr(locale, "menu.window.split.data_results"))
                .selected(dr_sel)
                .enabled(dr_enabled)
                .disabled_reason((!dr_enabled).then_some(tr(locale, "menu.window.split.need_data_results")))
                .value(Some(json!(dr_sel))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.two_up", tr(locale, "toolbar.split.preset.two_up"))
                .selected(two_sel)
                .enabled(two_enabled)
                .disabled_reason((!two_enabled).then_some(tr(locale, "menu.window.split.need_two_sheets")))
                .value(Some(json!(two_sel))),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::button_item("toolbar.split.preset.swap", tr(locale, "toolbar.split.preset.swap"))
                .enabled(swap_enabled)
                .disabled_reason((!swap_enabled).then_some(tr(locale, "toolbar.split.need_swap")))
                .value(Some(json!(false))),
        ),
    ];

    if !input.enabled {
        state.split_menu_open = false;
        return;
    }
    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec::dropdown(
            Id::unique("egui_shell.split.preset_popup"),
            "popup.toolbar.split",
            tr(locale, "toolbar.split.title"),
            ActionMenuAnchor::Trigger(anchor),
        ),
        &entries,
    );

    let split_payload = match out.clicked_entry {
        Some(0) => Some(json!({ "enabled": false })),
        Some(1) => first_ds
            .as_ref()
            .zip(first_gs.as_ref())
            .map(|(ds, gs)| json!({ "enabled": true, "primary_sheet_id": ds, "secondary_sheet_id": gs, "ratio": 0.4, "auto_pin_graph": true })),
        Some(2) => first_ds
            .as_ref()
            .zip(first_rs.as_ref())
            .map(|(ds, rs)| json!({ "enabled": true, "primary_sheet_id": ds, "secondary_sheet_id": rs, "ratio": 0.5, "auto_pin_graph": false })),
        Some(3) => two_up_pair
            .as_ref()
            .map(|(p, s)| json!({ "enabled": true, "primary_sheet_id": p, "secondary_sheet_id": s, "ratio": 0.5, "auto_pin_graph": false })),
        Some(4) => cur_primary
            .as_ref()
            .zip(cur_secondary.as_ref())
            .map(|(p, s)| json!({ "enabled": true, "primary_sheet_id": s.as_str(), "secondary_sheet_id": p.as_str() })),
        _ => None,
    };
    if let Some(payload) = split_payload {
        intents.push_ui("ui.split.toggle", payload);
        state.split_menu_open = false;
    } else if !input.enabled || out.dismissed {
        state.split_menu_open = false;
    }
}

pub(super) fn render_tier2_overflow_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    items: &[DropdownOptionSpec],
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    render_dropdown_options_popup(
        ctx,
        input,
        DropdownPopupRenderSpec {
            area_id: Id::unique("egui_shell.tier2.overflow_popup"),
            container_widget_id: "popup.toolbar.overflow",
            container_label: tr(&input.app.locale, "toolbar.overflow"),
            item_prefix: "toolbar.overflow.item",
        },
        items,
        anchor,
        meta,
        |hit_opt| {
            if let Some(opt) = hit_opt {
                if opt.widget_id == "toolbar.graph_palette" {
                    state.overflow_menu_open = false;
                    state.palette_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.graph_type" {
                    state.overflow_menu_open = false;
                    state.graph_type_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.split" {
                    state.overflow_menu_open = false;
                    state.split_menu_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.insert_col_or_rows" {
                    state.overflow_menu_open = false;
                    intents.push(UiIntent::ToggleInsertColRowsPopover { anchor_rect: Some(anchor) });
                    return;
                }
                if opt.command_id == "ui.canvas.preflight" {
                    state.overflow_menu_open = false;
                    state.gallery_anchor = Some(anchor);
                    emit_dropdown_option_intent(input.app, opt, intents);
                    return;
                }
                emit_dropdown_option_intent(input.app, opt, intents);
                state.overflow_menu_open = false;
            } else {
                state.overflow_menu_open = false;
            }
        },
    );
}

pub(super) fn render_toolbar_dropdown_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    dd: &ActiveDropdownState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let container_wid = format!("popup.{}", dd.id);
    render_dropdown_options_popup(
        ctx,
        input,
        DropdownPopupRenderSpec {
            area_id: Id::unique(("egui_shell.toolbar.dropdown_popup", dd.id.as_str())),
            container_widget_id: &container_wid,
            container_label: &dd.title,
            item_prefix: &dd.id,
        },
        &dd.items,
        anchor,
        meta,
        |hit_opt| {
            if let Some(opt) = hit_opt {
                if opt.widget_id == "toolbar.graph_palette" {
                    state.open_dropdown_id = None;
                    state.palette_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.graph_type" {
                    state.open_dropdown_id = None;
                    state.graph_type_gallery_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.split" {
                    state.open_dropdown_id = None;
                    state.split_menu_open = true;
                    state.gallery_anchor = Some(anchor);
                    return;
                }
                if opt.widget_id == "toolbar.insert_col_or_rows" {
                    state.open_dropdown_id = None;
                    intents.push(UiIntent::ToggleInsertColRowsPopover { anchor_rect: Some(anchor) });
                    return;
                }
                if opt.command_id == "ui.canvas.preflight" {
                    state.open_dropdown_id = None;
                    state.gallery_anchor = Some(anchor);
                    emit_dropdown_option_intent(input.app, opt, intents);
                    return;
                }
                emit_dropdown_option_intent(input.app, opt, intents);
                state.open_dropdown_id = None;
            } else {
                state.open_dropdown_id = None;
            }
        },
    );
}

struct DropdownPopupRenderSpec<'a> {
    area_id: Id,
    container_widget_id: &'a str,
    container_label: &'a str,
    item_prefix: &'a str,
}

fn render_dropdown_options_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    spec: DropdownPopupRenderSpec<'_>,
    items: &[DropdownOptionSpec],
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    on_finish: impl FnOnce(Option<&DropdownOptionSpec>),
) {
    if !input.enabled {
        on_finish(None);
        return;
    }
    let wids: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(idx, opt)| if opt.widget_id.is_empty() { format!("{}.item.{idx}", spec.item_prefix) } else { opt.widget_id.clone() })
        .collect();
    let entries: Vec<ActionMenuEntry<'_>> = items
        .iter()
        .zip(wids.iter())
        .map(|(opt, wid)| {
            ActionMenuEntry::Item(
                ActionMenuItem::button_item(wid, &opt.label)
                    .command_id((!opt.command_id.is_empty()).then_some(opt.command_id.as_str()))
                    .shortcut((!opt.shortcut.is_empty()).then_some(opt.shortcut.as_str()))
                    .tooltip((!opt.tooltip.is_empty()).then_some(opt.tooltip.as_str()))
                    .enabled(opt.enabled)
                    .disabled_reason(opt.disabled_reason.as_deref())
                    .value(Some(json!(false))),
            )
        })
        .collect();

    let out = action_menu_popup(
        ctx,
        input.tokens,
        Some(meta),
        ActionMenuSpec::dropdown(spec.area_id, spec.container_widget_id, spec.container_label, ActionMenuAnchor::Trigger(anchor)),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(opt) = items.get(hit)
        && opt.enabled
    {
        on_finish(Some(opt));
    } else if !input.enabled || out.dismissed {
        on_finish(None);
    }
}

fn resolve_graph_type_gallery_options(app: &UiApp) -> Option<(SheetId, &'static str, Vec<&'static GraphTypeOption>)> {
    if detect_tier2_context(app) != Tier2SheetContext::GraphSheet {
        return None;
    }
    let doc = app.document();
    let gs_id = doc.active_sheet_id.as_ref()?;
    let gs = doc.graph_sheet(gs_id)?;
    let mut cgt = ChangeGraphTypeState::default();
    cgt.open_for_graph(gs, doc);
    let active_id = active_graph_type_option_id(gs);
    let options = cgt.recommended_options();
    if options.is_empty() {
        return None;
    }
    Some((gs.id.clone(), active_id, options))
}

fn graph_type_gallery_caption(locale: &str, opt: &GraphTypeOption) -> &'static str {
    match opt.id {
        "xy.scatter" => "XY Scatter",
        "xy.scatter_line" => "Points + Line",
        "col.bar_replicates" => tr(locale, "inspector.graph.display.bar_replicates"),
        "col.before_after" => tr(locale, "nav.graph_kind.before_after"),
        "col.box_whisker" => "Box & Whiskers",
        "col.violin" => "Violin Plot",
        "col.raincloud" => "Raincloud",
        "col.aligned_dot" | "grouped.aligned_dot" => "Dot + Crossbar",
        "hist.bars" => tr(locale, "nav.graph_kind.histogram"),
        "hist.cumulative" => "Cumulative",
        "grouped.interleaved" => tr(locale, "inspector.graph.arr.interleaved"),
        "grouped.stacked" => tr(locale, "inspector.graph.arr.stacked"),
        "grouped.superimposed" => tr(locale, "inspector.graph.arr.superimposed"),
        "survival.km" => "Kaplan-Meier",
        "parts.donut" => "Donut / Pie",
        "mv.bubble" => "Bubble Plot",
        "diag.heatmap" => "Heatmap",
        "diag.volcano" => tr(locale, "inspector.graph.volcano_title"),
        "diag.bland_altman" => "Bland-Altman",
        "diag.roc" => "ROC Curve",
        "diag.forest" => "Forest Plot",
        "diag.residual" => "Residuals",
        "diag.normal_qq" => "Normal Q-Q",
        "diag.lognormal_qq" => "Lognormal Q-Q",
        "diag.dendrogram" => "Dendrogram",
        "diag.pca_biplot" => "PCA Biplot",
        "diag.estimation_plot" => "Estimation Plot",
        _ => opt.label,
    }
}

pub(super) fn render_graph_type_gallery_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some((gs_id, active_id, all_opts)) = resolve_graph_type_gallery_options(input.app) else {
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
        return;
    };
    let tokens = input.tokens;
    let m = tokens.metrics;
    let locale = tokens.locale;
    let shown: Vec<&'static GraphTypeOption> = all_opts.iter().copied().take(9).collect();
    let preview_id = state.graph_type_hover_option_id.as_deref().unwrap_or(active_id);
    let wids: Vec<String> = shown.iter().map(|opt| format!("toolbar.graph_type.card.{}", opt.id)).collect();
    let items: Vec<GalleryItemSpec<'_>> = shown
        .iter()
        .zip(wids.iter())
        .map(|(opt, wid)| {
            let caption = graph_type_gallery_caption(locale, opt);
            GalleryItemSpec {
                widget_id: wid.as_str(),
                accessible_name: opt.label,
                caption: Some(caption),
                tooltip: Some(opt.subtitle),
                selected: opt.id == preview_id,
                enabled: input.enabled,
                disabled_reason: modal_reason(input.enabled),
                command_id: Some("graph.setKind"),
                value: Some(json!({ "sheet_id": gs_id.as_str(), "option_id": opt.id, "caption": caption })),
            }
        })
        .collect();

    let painter = ctx.debug_painter();
    let caption_font = egui::FontId::proportional(m.font_ui_small_pt);
    let max_caption_w = items
        .iter()
        .filter_map(|item| item.caption)
        .map(|cap| painter.layout_no_wrap(cap.to_owned(), caption_font.clone(), tokens.text_primary).size().x.ceil())
        .fold(0.0_f32, f32::max);
    let more_label = tr(locale, "toolbar.more_ellipsis");
    let more_w = measure_gallery_more_width(&painter, tokens, more_label);
    let min_card_w = m.min_toolbar_target_pt * 4.0 + m.space_xs;
    let card_w = min_card_w.max(max_caption_w + m.space_xs * 2.0 + m.space_xxs);
    let card_h = m.action_strip_h + m.space_xs;
    let out = popover_gallery(
        ctx,
        tokens,
        Some(meta),
        &PopoverGallerySpec {
            area_id: Id::unique("egui_shell.toolbar.graph_type_gallery_popup"),
            container_widget_id: "popup.toolbar.graph_type",
            container_label: tr(locale, "toolbar.graph_type"),
            anchor,
            well: GalleryWellSpec {
                gallery_id: "toolbar.graph_type_gallery",
                card_size: Vec2::new(card_w, card_h),
                max_columns: Some(3),
                z_layer: ZLayer::DropdownMenu,
                action_rank: None,
                well_height: None,
                well_padding: Vec2::new(m.space_xs, m.space_xs),
                card_gap: m.space_xs,
                outer_radius_pt: m.radius_lg,
                more: Some(GalleryMoreSpec {
                    widget_id: "toolbar.graph_type.more",
                    label: more_label,
                    accessible_name: tr(locale, "cmd.ui.changeGraphType.open"),
                    tooltip: command_tooltip(input.app, "ui.changeGraphType.open").map(|t| t.summary),
                    command_id: Some("ui.changeGraphType.open"),
                    enabled: input.enabled,
                    disabled_reason: modal_reason(input.enabled),
                }),
                more_width: Some(more_w),
            },
        },
        &items,
        |painter, rect, card_idx, _selected| {
            if let Some(opt) = shown.get(card_idx) {
                paint_graph_type_thumbnail(painter, rect, opt.thumbnail, tokens, false);
            }
        },
    );

    state.graph_type_hover_option_id = out.hovered_index.and_then(|idx| shown.get(idx)).map(|opt| opt.id.to_owned());

    if let Some(hit) = out.clicked_index
        && let Some(opt) = shown.get(hit)
    {
        if opt.id != active_id
            && let Some(gs) = input.app.document().graph_sheet(&gs_id)
        {
            let mut cgt = ChangeGraphTypeState::default();
            cgt.open_for_graph(gs, input.app.document());
            cgt.select_option(opt.id);
            for intent in cgt.commit_intents(input.app.document()) {
                intents.push_engine(&intent.command_id, intent.params);
            }
        }
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
    } else if out.more_clicked {
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
        intents.push_ui("ui.changeGraphType.open", json!({}));
    } else if !input.enabled || out.dismissed {
        state.graph_type_gallery_open = false;
        state.graph_type_hover_option_id = None;
    }
}

fn palette_popover_caption(locale: &str, pal: PaletteId) -> &'static str {
    match pal {
        PaletteId::PaulTolHighContrast => "Tol HC",
        PaletteId::PaulTolVibrant => "Tol Vibrant",
        _ => graph_palette_short_label(locale, pal),
    }
}

fn handle_palette_popup_keyboard_nav(ctx: &egui::Context, area_id: Id, targets: &[(Id, bool)]) {
    if !targets.iter().any(|(_, enabled)| *enabled) {
        return;
    }
    let focused_idx = ctx.memory(|mem| targets.iter().position(|(id, enabled)| *enabled && mem.has_focus(*id)));
    if let Some(idx) = focused_idx
        && let Some(&(focused_id, true)) = targets.get(idx)
    {
        ctx.memory_mut(|mem| {
            mem.set_focus_lock_filter(focused_id, egui::EventFilter { tab: false, horizontal_arrows: false, vertical_arrows: true, escape: false });
        });
    }
    let step_enabled = |start: usize, step: isize| -> Option<usize> {
        let len = targets.len();
        let mut cur = start as isize;
        for _ in 0..len {
            cur = (cur + step).rem_euclid(len as isize);
            let idx = cur as usize;
            if targets.get(idx).is_some_and(|(_, en)| *en) {
                return Some(idx);
            }
        }
        None
    };

    let target_idx = if consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::ArrowDown) {
        match focused_idx {
            Some(idx) => step_enabled(idx, 1),
            None => targets.iter().position(|(_, en)| *en),
        }
    } else if consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::ArrowUp) {
        match focused_idx {
            Some(idx) => step_enabled(idx, -1),
            None => targets.iter().rposition(|(_, en)| *en),
        }
    } else if consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Home) {
        targets.iter().position(|(_, en)| *en)
    } else if consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::End) {
        targets.iter().rposition(|(_, en)| *en)
    } else {
        None
    };

    if let Some(idx) = target_idx
        && let Some(&(id, true)) = targets.get(idx)
    {
        ctx.memory_mut(|mem| {
            mem.request_focus(id);
            mem.set_focus_lock_filter(id, egui::EventFilter { tab: false, horizontal_arrows: false, vertical_arrows: true, escape: false });
        });
        ctx.data_mut(|d| {
            d.insert_temp(area_id.with("pending_focus"), id);
            d.insert_temp(area_id.with("scroll_to_focus"), id);
        });
        ctx.request_repaint();
    }
}

pub(super) fn render_palette_gallery_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    const TARGET_POPUP_W: f32 = 220.0;
    const SWATCH_COUNT: usize = 5;
    const CHIP_W: f32 = 10.0;
    const CHIP_H: f32 = 12.0;

    let doc = input.app.document();
    let Some(gs_id) = doc.active_sheet_id.as_ref() else {
        state.palette_gallery_open = false;
        return;
    };
    let Some(gs) = doc.graph_sheet(gs_id) else {
        state.palette_gallery_open = false;
        return;
    };

    let tokens = input.tokens;
    let m = tokens.metrics;
    let locale = tokens.locale;
    let area_id = Id::unique("egui_shell.toolbar.palette_gallery_popup");
    let container_label = tr(locale, "inspector.graph.palette");

    capture_popover_opener(ctx, area_id, None);
    let pending_focus_key = area_id.with("pending_focus");
    if let Some(pending_id) = ctx.data_mut(|d| {
        let id = d.get_temp::<Id>(pending_focus_key);
        if id.is_some() {
            d.remove::<Id>(pending_focus_key);
        }
        id
    }) {
        ctx.memory_mut(|mem| {
            mem.request_focus(pending_id);
            mem.set_focus_lock_filter(pending_id, egui::EventFilter { tab: false, horizontal_arrows: false, vertical_arrows: true, escape: false });
        });
    }
    let scroll_to_key = area_id.with("scroll_to_focus");
    let scroll_to_id: Option<Id> = ctx.data_mut(|d| {
        let id = d.get_temp(scroll_to_key);
        if id.is_some() {
            d.remove::<Id>(scroll_to_key);
        }
        id
    });

    let screen = ctx.content_rect();
    #[allow(clippy::cast_possible_truncation)]
    let pad_i8 = m.space_md as i8;
    let pad_f = f32::from(pad_i8);
    let row_h = m.min_toolbar_target_pt;
    let chip_gap = m.space_xxs;
    let strip_w = (SWATCH_COUNT as f32) * CHIP_W + ((SWATCH_COUNT - 1) as f32) * chip_gap;

    let label_font = egui::FontId::proportional(m.font_ui_body_pt);
    let measure_painter = ctx.layer_painter(egui::LayerId::background());
    let max_label_w = PaletteId::ALL
        .iter()
        .map(|&pal| {
            let cap = palette_popover_caption(locale, pal);
            measure_painter.layout_no_wrap(cap.to_owned(), label_font.clone(), tokens.text_primary).size().x.ceil()
        })
        .fold(0.0_f32, f32::max);
    let min_row_w = m.space_md + strip_w + m.space_md + max_label_w + m.space_xs + ICON_TEXT_PT + m.space_md;
    let max_popup_w = (screen.width() - m.space_xl).max(160.0);
    let popup_w = TARGET_POPUP_W.max(min_row_w + pad_f * 2.0).min(max_popup_w);
    let inner_w = (popup_w - pad_f * 2.0).max(120.0);

    let content_h = (PaletteId::ALL.len() as f32) * row_h;
    let max_popup_h = (screen.height() - m.space_xl).max(row_h + pad_f * 2.0);
    let needs_scroll = content_h + pad_f * 2.0 > max_popup_h;
    let popup_h = (content_h + pad_f * 2.0).min(max_popup_h);
    let max_inner_h = (popup_h - pad_f * 2.0).max(row_h);
    let row_w = if needs_scroll { (inner_w - m.scrollbar_width_pt - m.space_xs).max(120.0) } else { inner_w };

    let min_x = screen.left() + m.space_xs;
    let max_x = (screen.right() - popup_w - m.space_xs).max(min_x);
    let desired_x = if anchor.center().x > screen.center().x {
        (anchor.right() - popup_w).clamp_or_lo(min_x, max_x)
    } else {
        anchor.left().clamp_or_lo(min_x, max_x)
    };
    let below_y = anchor.bottom() + m.space_xs;
    let above_y = anchor.top() - m.space_xs - popup_h;
    let min_y = screen.top() + m.space_xs;
    let max_y = (screen.bottom() - popup_h - m.space_xs).max(min_y);
    let desired_y = if below_y + popup_h <= screen.bottom() - m.space_xs || above_y < min_y { below_y.clamp_or_lo(min_y, max_y) } else { above_y };

    let mut clicked_palette: Option<PaletteId> = None;
    let mut focus_targets: Vec<(Id, bool)> = Vec::with_capacity(PaletteId::ALL.len());

    let mut render_rows = |ui: &mut egui::Ui, meta: &mut FrameInspectMeta| {
        let row_radius = CornerRadius::same(m.radius_sm);
        for (idx, &pal) in PaletteId::ALL.iter().enumerate() {
            let wid = format!("toolbar.palette_gallery.card.{pal:?}");
            let item_id = area_id.with(("palette_row", idx, wid.as_str()));
            focus_targets.push((item_id, input.enabled));

            let selected = gs.spec.palette == pal;
            let sense = if input.enabled { egui::Sense::click() } else { egui::Sense::hover() };
            let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), egui::Sense::hover());
            let mut resp = ui.interact(rect, item_id, sense);
            if scroll_to_id == Some(item_id) {
                resp.scroll_to_me(None);
            }
            resp = if input.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };

            if input.enabled && resp.is_pointer_button_down_on() {
                paint_rect_snapped(ui.painter(), rect, row_radius, tokens.pressed_bg, Stroke::NONE, StrokeKind::Inside);
            } else {
                crate::egui_shell::widgets::paint_hover_row(ui, rect, row_radius, resp.hovered() && input.enabled, selected, tokens);
            }
            if input.enabled && resp.has_focus() {
                paint_focus_ring_snapped(ui.painter(), rect, row_radius, tokens);
            }

            let chips_x0 = rect.left() + m.space_md;
            let chip_y0 = (rect.center().y - CHIP_H * 0.5).round();
            for s_idx in 0..SWATCH_COUNT {
                let x0 = chips_x0 + (s_idx as f32) * (CHIP_W + chip_gap);
                let sw_rect = Rect::from_min_size(Pos2::new(x0, chip_y0), Vec2::new(CHIP_W, CHIP_H));
                let col = rgba8_to_color32(pal.color_at(s_idx).with_alpha(255));
                paint_rect_snapped(ui.painter(), sw_rect, CornerRadius::same(2), col, Stroke::NONE, StrokeKind::Inside);
            }

            let caption = palette_popover_caption(locale, pal);
            let fg = if !input.enabled {
                tokens.text_disabled
            } else if selected || resp.hovered() {
                tokens.text_strong
            } else {
                tokens.text_primary
            };
            let label_left = chips_x0 + strip_w + m.space_md;
            let label_right = (rect.right() - m.space_md - ICON_TEXT_PT - m.space_xs).max(label_left + m.space_xl);
            let (galley, ellipsized) = elided_galley(ui.painter(), caption, label_font.clone(), fg, (label_right - label_left).max(m.space_xl), true);
            let text_clip =
                Rect::from_min_max(Pos2::new(label_left - 1.0, rect.top()), Pos2::new(label_right + 1.0, rect.bottom())).intersect(ui.clip_rect());
            ui.painter().with_clip_rect(text_clip).galley(Pos2::new(label_left, centered_singleline_text_y(ui.painter(), rect, &galley)), galley, fg);

            if selected {
                let check_cx = rect.right() - m.space_md - ICON_TEXT_PT * 0.5;
                let check_tint = if input.enabled { tokens.accent } else { tokens.text_disabled };
                paint_icon_at(ui.painter(), Pos2::new(check_cx, rect.center().y), ICON_TEXT_PT, IconId::Check, IconWeight::Regular, check_tint);
            }

            let ak_label = pal.label().to_owned();
            let ak_enabled = input.enabled;
            resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, ak_enabled, selected, ak_label.clone()));

            let disabled_reason = (!input.enabled).then_some(modal_reason(input.enabled)).flatten();
            let resp = show_tooltip_for_control(
                &resp,
                tokens,
                caption,
                ellipsized,
                TooltipSpec { title: pal.label(), shortcut: None, summary: None, disabled_reason },
            );

            record_visible_viewport(
                ui,
                meta,
                &resp,
                FrameInspectEntryInput {
                    widget_id: wid.as_str(),
                    role: "button",
                    label: pal.label(),
                    command_id: Some("graph.setSpec"),
                    value: Some(json!({ "sheet_id": gs.id.as_str(), "palette": pal })),
                    enabled: input.enabled,
                    disabled_reason,
                    z_layer: ZLayer::DropdownMenu,
                    ellipsized,
                    full_label: ellipsized.then_some(pal.label()),
                },
            );

            let enter_activate = input.enabled
                && resp.has_focus()
                && (consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Enter)
                    || consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Space));
            if input.enabled && (resp.clicked() || enter_activate) {
                clicked_palette = Some(pal);
            }
        }
    };

    let area_resp = egui::Area::new(area_id)
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .default_size(Vec2::new(popup_w, popup_h))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ctx, |area_ui| {
            show_elevated_frame(
                area_ui,
                tokens,
                egui::Margin::same(pad_i8),
                CornerRadius::same(m.radius_md),
                float_edge_color(tokens),
                tokens.elevation_float,
                |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if needs_scroll {
                        let saved_scroll = apply_muted_scroll_visuals(ui, tokens);
                        let scroll_out = egui::ScrollArea::vertical()
                            .id_salt(area_id.with("scroll"))
                            .max_height(max_inner_h)
                            .auto_shrink([false, true])
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .show(ui, |scroll_ui| {
                                saved_scroll.restore(scroll_ui);
                                scroll_ui.set_width(row_w);
                                scroll_ui.set_max_width(row_w);
                                scroll_ui.spacing_mut().item_spacing.y = 0.0;
                                render_rows(scroll_ui, meta);
                            });
                        saved_scroll.restore(ui);
                        paint_scroll_overflow_cue(ui, tokens, scroll_out.inner_rect, scroll_out.content_size, scroll_out.state.clamped_offset());
                    } else {
                        render_rows(ui, meta);
                    }
                },
            );
        });

    if clicked_palette.is_none() {
        handle_palette_popup_keyboard_nav(ctx, area_id, &focus_targets);
    }

    let popup_rect = area_resp.response.rect;
    let ak_lbl = container_label.to_owned();
    area_resp.response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Group, true, ak_lbl.clone()));
    let clipped_rect = if meta.viewport_rect.is_positive() { meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
    meta.record(FrameInspectNodeMeta {
        egui_id: area_resp.response.id,
        accesskit_id: area_resp.response.id.accesskit_id(),
        widget_id: String::from("popup.toolbar.palette"),
        role: String::from("group"),
        label: container_label.to_owned(),
        command_id: None,
        value: Some(json!({ "count": PaletteId::ALL.len() })),
        enabled: true,
        disabled_reason: None,
        unclipped_rect: popup_rect,
        clipped_rect,
        z_layer: ZLayer::DropdownMenu,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    let esc_pressed = consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape);
    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
    });

    if let Some(pal) = clicked_palette {
        if gs.spec.palette != pal {
            apply_graph_palette_intent(gs, pal, intents);
        }
        clear_popover_opener(ctx, area_id);
        state.palette_gallery_open = false;
    } else if !input.enabled {
        clear_popover_opener(ctx, area_id);
        state.palette_gallery_open = false;
    } else if esc_pressed {
        let _ = restore_popover_opener(ctx, area_id);
        state.palette_gallery_open = false;
    } else if clicked_outside {
        clear_popover_opener(ctx, area_id);
        state.palette_gallery_open = false;
    }
}

pub(super) fn emit_dropdown_option_intent(app: &UiApp, opt: &DropdownOptionSpec, intents: &mut PendingUiIntents) {
    if matches!(opt.command_id.as_str(), "table.excludeCells" | "table.paste" | "table.pasteLink" | "edit.pasteResultTable" | "edit.pasteImage") {
        push_menu_command_intent(app, &opt.command_id, None, intents);
        return;
    }
    if let Some(var) = opt.variant.as_deref() {
        if opt.command_id == "ui.canvas.applyPreset" {
            intents.push_ui("ui.canvas.applyPreset", json!({ "preset": var, "resize_mode": "KeepTypographyPt" }));
            return;
        }
        intents.push_ui(&opt.command_id, json!({ "value": var }));
        return;
    }
    emit_action_fields(&opt.widget_id, &opt.command_id, &opt.params, opt.is_engine, opt.retarget_sheet_id.as_ref(), intents);
}

pub(super) fn resolve_command_shortcut_for_platform(app: &UiApp, command_id: &str, tip: Option<&CommandTooltip>) -> String {
    tip.map(|t| t.shortcut.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| app.shortcuts.active_combo(command_id))
        .filter(|s| !s.trim().is_empty())
        .map(format_shortcut_for_platform)
        .unwrap_or_default()
}

pub(super) fn format_command_tooltip(tip: Option<&CommandTooltip>) -> String {
    // R20.21 Locked Decision #13: render CommandTooltip.summary only in the GUI; leave .beginner for MCP/docs.
    match tip {
        Some(t) if !t.summary.trim().is_empty() => t.summary.to_owned(),
        _ => String::new(),
    }
}

pub(super) fn slot_action_rank(command_id: &str, primary: bool) -> ActionRank {
    if primary { ActionRank::Primary } else { default_command_action_rank(command_id).max(ActionRank::Secondary) }
}

pub(super) fn make_tier2_action(app: &UiApp, input: Tier2ActionInput<'_>, is_engine: bool, base_enabled: bool) -> Tier2ActionSpec {
    let Tier2ActionInput { widget_id, icon, label, command_id, params, enabled, disabled_reason, primary } = input;
    let eff_enabled = enabled && base_enabled;
    let rank = slot_action_rank(command_id, primary);
    let tip = command_tooltip(app, command_id);
    let shortcut = resolve_command_shortcut_for_platform(app, command_id, tip.as_ref());
    Tier2ActionSpec {
        widget_id: widget_id.to_owned(),
        icon,
        ink: ToolbarIconInk::Neutral,
        active_fill: false,
        label: label.to_owned(),
        shortcut,
        tooltip: format_command_tooltip(tip.as_ref()),
        command_id: command_id.to_owned(),
        params,
        is_engine,
        enabled: eff_enabled,
        disabled_reason: (!eff_enabled).then(|| disabled_reason.unwrap_or("modal dialog is active").to_owned()),
        rank,
        retarget_sheet_id: None,
    }
}

pub(super) fn make_engine_action(app: &UiApp, input: Tier2ActionInput<'_>, base_enabled: bool) -> Tier2ActionSpec {
    make_tier2_action(app, input, true, base_enabled)
}

pub(super) fn make_ui_action(app: &UiApp, input: Tier2ActionInput<'_>) -> Tier2ActionSpec {
    make_tier2_action(app, input, false, true)
}

pub(super) fn emit_tier2_action_intent(act: &Tier2ActionSpec, intents: &mut PendingUiIntents) {
    emit_action_fields(&act.widget_id, &act.command_id, &act.params, act.is_engine, act.retarget_sheet_id.as_ref(), intents);
}

pub(super) fn emit_action_fields(
    widget_id: &str,
    command_id: &str,
    params: &Value,
    is_engine: bool,
    retarget_sheet_id: Option<&SheetId>,
    intents: &mut PendingUiIntents,
) {
    if command_id == "sheet.delete" {
        if let Some(id) = params.get("sheet_id").and_then(Value::as_str).filter(|id| !id.is_empty()) {
            intents.push(UiIntent::RequestDeleteSheet { sheet_id: SheetId::new(id) });
        }
        return;
    }
    let transform_kind = match widget_id {
        "toolbar.extract_rearrange" | "toolbar.transform_run" => Some(crate::egui_shell::transform_modals::TransformModalKind::ExtractAndRearrange),
        "toolbar.sheet_transpose" => Some(crate::egui_shell::transform_modals::TransformModalKind::Transpose),
        "toolbar.normalize_simulate.normalize" => Some(crate::egui_shell::transform_modals::TransformModalKind::Normalize),
        "toolbar.normalize_simulate.baseline" => Some(crate::egui_shell::transform_modals::TransformModalKind::RemoveBaseline),
        "toolbar.normalize_simulate.transform" => Some(crate::egui_shell::transform_modals::TransformModalKind::TransformValues),
        "toolbar.sample.prune" => Some(crate::egui_shell::transform_modals::TransformModalKind::PruneRows),
        _ => None,
    };
    if let Some(kind) = transform_kind {
        if let Some(sid) = params.get("sheet_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            intents.push(UiIntent::OpenTransformModal { sheet_id: curvebook_doc::SheetId::new(sid), kind });
        }
        return;
    }
    if let Some(rs_id) = retarget_sheet_id {
        intents.push(UiIntent::OpenRetargetDialog { result_sheet_id: rs_id.clone(), target_data_sheet_id: None });
        return;
    }
    if command_id == "ui.import.data.open" {
        intents.push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::from_command_params(
            params,
            crate::SpreadsheetImportTrigger::MenuOrCommand,
        )));
        return;
    }
    if crate::menus::is_desktop_host_routed_command(command_id) {
        intents.push_ui(command_id, params.clone());
        return;
    }
    if is_engine {
        intents.push_engine(command_id, params.clone());
    } else {
        intents.push_ui(command_id, params.clone());
    }
}
