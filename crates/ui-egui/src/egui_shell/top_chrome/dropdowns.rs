//! Top-bar popups (split presets, overflow, dropdowns, graph-type & palette galleries) and action-intent helpers.

use egui::{CornerRadius, Id, Pos2, Rect, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{ChangeGraphTypeState, GraphTypeOption};
use crate::egui_shell::graph_modals::{active_graph_type_option_id, paint_graph_type_thumbnail};
use crate::egui_shell::icons::ToolbarIconInk;
use crate::egui_shell::trailing_studio::{apply_graph_palette_intent, graph_palette_short_label};
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, GalleryItemSpec, GalleryMoreSpec, GalleryWellSpec, PopoverGallerySpec,
    action_menu_popup, measure_gallery_more_width, paint_rect_snapped, popover_gallery,
};
use crate::egui_shell::{ActionRank, FrameInspectMeta, PendingUiIntents, UiIntent, rgba8_to_color32};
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

pub(super) fn render_palette_gallery_popup(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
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
    let wids: Vec<String> = PaletteId::ALL.iter().map(|pal| format!("toolbar.palette_gallery.card.{pal:?}")).collect();
    let items: Vec<GalleryItemSpec<'_>> = PaletteId::ALL
        .iter()
        .zip(wids.iter())
        .map(|(&pal, wid)| GalleryItemSpec {
            widget_id: wid.as_str(),
            accessible_name: pal.label(),
            caption: Some(palette_popover_caption(locale, pal)),
            tooltip: Some(pal.label()),
            selected: gs.spec.palette == pal,
            enabled: input.enabled,
            disabled_reason: modal_reason(input.enabled),
            command_id: Some("graph.setSpec"),
            value: Some(json!({ "sheet_id": gs.id.as_str(), "palette": pal })),
        })
        .collect();

    let card_w = m.min_toolbar_target_pt * 3.0 + m.space_xl + m.space_md;
    let card_h = m.action_strip_h - m.space_xs;
    let out = popover_gallery(
        ctx,
        tokens,
        Some(meta),
        &PopoverGallerySpec {
            area_id: Id::unique("egui_shell.toolbar.palette_gallery_popup"),
            container_widget_id: "popup.toolbar.palette",
            container_label: tr(locale, "inspector.graph.palette"),
            anchor,
            well: GalleryWellSpec {
                gallery_id: "toolbar.palette_gallery",
                card_size: Vec2::new(card_w, card_h),
                max_columns: Some(3),
                z_layer: ZLayer::DropdownMenu,
                action_rank: None,
                well_height: None,
                well_padding: Vec2::new(m.space_xs, m.space_xs),
                card_gap: m.space_xs,
                outer_radius_pt: m.radius_lg,
                more: None,
                more_width: None,
            },
        },
        &items,
        |painter, rect, idx, _selected| {
            let Some(&pal) = PaletteId::ALL.get(idx) else {
                return;
            };
            let swatch_count = 5usize;
            let bar_gap = m.space_xxs;
            let bar_w = ((rect.width() - bar_gap * ((swatch_count - 1) as f32)) / (swatch_count as f32)).max(m.space_xs);
            for s_idx in 0..swatch_count {
                let x0 = rect.left() + (s_idx as f32) * (bar_w + bar_gap);
                let sw_rect = Rect::from_min_size(Pos2::new(x0, rect.top()), Vec2::new(bar_w, rect.height()));
                let col = rgba8_to_color32(pal.color_at(s_idx).with_alpha(255));
                paint_rect_snapped(painter, sw_rect, CornerRadius::same(m.radius_sm), col, Stroke::NONE, StrokeKind::Inside);
            }
        },
    );

    if let Some(hit) = out.clicked_index
        && let Some(&pal) = PaletteId::ALL.get(hit)
    {
        if gs.spec.palette != pal {
            apply_graph_palette_intent(gs, pal, intents);
        }
        state.palette_gallery_open = false;
    } else if !input.enabled || out.dismissed {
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
