//! Page Layout Composer studio surface.

use curvebook_doc::{LayoutItem, LayoutSheet, LayoutSpec, PageOrientation, PanelBadgeStyle, RectPt};
use curvebook_math::SafeClamp;
use egui::Vec2;
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{SegmentedOption, segmented_control};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::helpers::{MediaControlsSpec, StudioButtonSpec, StudioChipSpec, render_canvas_media_buttons, studio_chip, studio_full_button};
use super::{LayoutPanelSizeDraft, PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState, set_studio_panel_size_preview};

/// Auto-arrange `LiveGraph`/`LiveTable` panels inside the printable page bounds, expanding rows
/// when `panel_count > rows * cols` so excess panels are never pushed off-page (`AUD-09-19`).
#[must_use]
pub fn arrange_layout_grid_items(spec: &LayoutSpec, rows_u8: u8, cols_u8: u8, margin_mm: u16) -> Vec<LayoutItem> {
    let page = spec.page_size_pt();
    let margin = f64::from(margin_mm) * (72.0 / 25.4);
    let gutter = 12.0_f64;
    let cols = usize::from(cols_u8.max(1));
    let panel_count = spec.items.iter().filter(|item| matches!(item, LayoutItem::LiveGraph { .. } | LayoutItem::LiveTable { .. })).count();
    let rows = usize::from(rows_u8.max(1)).max(panel_count.div_ceil(cols));
    let usable_w = (page.width - 2.0 * margin - gutter * ((cols - 1) as f64)).max(40.0);
    let usable_h = (page.height - 2.0 * margin - gutter * ((rows - 1) as f64)).max(40.0);
    let cell_w = usable_w / (cols as f64);
    let cell_h = usable_h / (rows as f64);
    let mut updated = spec.items.clone();
    let mut grid_slot = 0usize;
    for item in &mut updated {
        if let LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } = item {
            let col = grid_slot % cols;
            let row = grid_slot / cols;
            *bounds_pt = RectPt::new(margin + (col as f64) * (cell_w + gutter), margin + (row as f64) * (cell_h + gutter), cell_w, cell_h);
            grid_slot += 1;
        }
    }
    updated
}

fn render_layout_section_header(
    ui: &mut egui::Ui,
    tokens: &crate::egui_shell::Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    open: &mut bool,
    enabled: bool,
) {
    let prefix = if *open { "▾" } else { "▸" };
    let title = format!("{prefix} {label}");
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: &title,
            tooltip: label,
            selected: false,
            pick_one: false,
            enabled,
            primary: false,
            widget_id,
            command_id: None,
            disabled_reason: None,
        },
    ) {
        *open = !*open;
    }
}

pub(super) fn render_page_layout_composer_studio(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let spec = &ls.spec;

    ui.label(
        egui::RichText::new(format!("{:.1} × {:.1} {:?}", spec.width, spec.height, spec.unit))
            .size(tokens.metrics.font_ui_small_pt)
            .strong()
            .color(tokens.text_strong),
    );

    ui.add_space(2.0);
    render_layout_section_header(
        ui,
        tokens,
        meta,
        "inspector.layout.section.page",
        tr(locale, "inspector.layout.section.page"),
        &mut state.layout_section_page_open,
        ctx_in.enabled,
    );
    if state.layout_section_page_open {
        ui.add_space(2.0);
        widgets::subheader_name(ui, tr(locale, "inspector.layout.journal_presets"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            let is_85 = (spec.width - 85.0).abs() < 0.5;
            let is_114 = (spec.width - 114.0).abs() < 0.5;
            let is_174 = (spec.width - 174.0).abs() < 0.5;

            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: "85 mm",
                    tooltip: tr(locale, "studio.tip.layout_preset_1col"),
                    max_w: 68.0,
                    selected: is_85,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: "inspector.layout.preset.85mm",
                    role: "button",
                    command_id: Some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "preset": "85mm" }));
            }
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: "114 mm",
                    tooltip: tr(locale, "studio.tip.layout_preset_15col"),
                    max_w: 68.0,
                    selected: is_114,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: "inspector.layout.preset.114mm",
                    role: "button",
                    command_id: Some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "width": 114.0, "height": 90.0, "unit": "mm" }));
            }
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: "174 mm",
                    tooltip: tr(locale, "studio.tip.layout_preset_2col"),
                    max_w: 68.0,
                    selected: is_174,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: "inspector.layout.preset.174mm",
                    role: "button",
                    command_id: Some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "preset": "174mm" }));
            }
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: "A4",
                    tooltip: tr(locale, "studio.tip.layout_preset_a4"),
                    max_w: 48.0,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: "inspector.layout.preset.a4",
                    role: "button",
                    command_id: Some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "preset": "a4_portrait" }));
            }
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: tr(locale, "inspector.layout.preset_letter"),
                    tooltip: tr(locale, "studio.tip.layout_preset_letter"),
                    max_w: 92.0,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: "inspector.layout.preset.letter",
                    role: "button",
                    command_id: Some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "preset": "letter_portrait" }));
            }
        });

        ui.add_space(2.0);
        widgets::subheader_name(ui, tr(locale, "inspector.layout.orientation_margins"));
        let is_port = spec.orientation == PageOrientation::Portrait;
        let orient_opts = [
            SegmentedOption {
                widget_id: "inspector.layout.orient.portrait",
                label: tr(locale, "inspector.layout.portrait"),
                tooltip: Some(tr(locale, "studio.tip.layout_orient_portrait")),
                value: None,
            },
            SegmentedOption {
                widget_id: "inspector.layout.orient.landscape",
                label: tr(locale, "inspector.layout.landscape"),
                tooltip: Some(tr(locale, "studio.tip.layout_orient_landscape")),
                value: None,
            },
        ];
        if let Some(chosen) = segmented_control(ui, tokens, meta, &orient_opts, usize::from(!is_port), ctx_in.enabled, ZLayer::Workspace) {
            let orient = if chosen == 0 { "portrait" } else { "landscape" };
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "orientation": orient }));
        }

        ui.add_space(2.0);
        let mut staged_margin: Option<(u16, u16)> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(egui::RichText::new(tr(locale, "inspector.layout.margins")).size(tokens.metrics.font_ui_body_pt).color(tokens.text_muted));
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: "-",
                    tooltip: tr(locale, "studio.tip.layout_margin_dec"),
                    max_w: 28.0,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled && state.layout_margin_mm > 2,
                    border_override: None,
                    widget_id: "inspector.layout.margin.dec",
                    role: "button",
                    command_id: (!spec.items.is_empty()).then_some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                let prev = state.layout_margin_mm;
                state.layout_margin_mm = state.layout_margin_mm.saturating_sub(2).max(2);
                if !spec.items.is_empty() && state.layout_margin_mm != prev {
                    staged_margin = Some((state.layout_margin_mm, prev));
                }
            }
            ui.label(
                egui::RichText::new(format!("{} mm", state.layout_margin_mm))
                    .size(tokens.metrics.font_ui_body_pt)
                    .strong()
                    .color(tokens.text_primary),
            );
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: "+",
                    tooltip: tr(locale, "studio.tip.layout_margin_inc"),
                    max_w: 28.0,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled && state.layout_margin_mm < 40,
                    border_override: None,
                    widget_id: "inspector.layout.margin.inc",
                    role: "button",
                    command_id: (!spec.items.is_empty()).then_some("layout.setSpec"),
                    disabled_reason: None,
                },
            ) {
                let prev = state.layout_margin_mm;
                state.layout_margin_mm = (state.layout_margin_mm + 2).min(40);
                if !spec.items.is_empty() && state.layout_margin_mm != prev {
                    staged_margin = Some((state.layout_margin_mm, prev));
                }
            }
        });
        if let Some((next_mm, anchor_mm)) = staged_margin {
            state.stage_pending_edit(
                ui,
                app,
                "inspector.layout.margin",
                PendingStudioEditOp::LayoutMargin { sheet_id: ls.id.clone(), margin_mm: next_mm, anchor_margin_mm: anchor_mm },
                true,
                intents,
            );
        }

        ui.add_space(2.0);
        widgets::subheader_name(ui, tr(locale, "inspector.layout.dpi_snap"));
        let dpi_vals = [
            (300u16, "inspector.layout.dpi.300", "300 DPI", tr(locale, "studio.tip.layout_dpi_300")),
            (600u16, "inspector.layout.dpi.600", "600 DPI", tr(locale, "studio.tip.layout_dpi_600")),
            (1200u16, "inspector.layout.dpi.1200", "1200 DPI", tr(locale, "studio.tip.layout_dpi_1200")),
        ];
        let dpi_opts: Vec<SegmentedOption<'_>> =
            dpi_vals.iter().map(|&(_, wid, lbl, tip)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some(tip), value: None }).collect();
        let active_dpi = dpi_vals.iter().position(|(d, ..)| state.layout_dpi == *d).unwrap_or(usize::MAX);
        if let Some(chosen) = segmented_control(ui, tokens, meta, &dpi_opts, active_dpi, ctx_in.enabled, ZLayer::Workspace) {
            state.layout_dpi = dpi_vals[chosen].0;
        }

        ui.add_space(tokens.metrics.space_xs);
        if crate::egui_shell::ui_kit::switch_row(
            ui,
            tokens,
            meta,
            crate::egui_shell::ui_kit::SwitchRowSpec {
                widget_id: "inspector.layout.snap",
                label: tr(locale, "inspector.layout.snap_on"),
                checked: state.snap_enabled,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                tooltip: Some(tr(locale, "studio.tip.layout_snap")),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: serde_json::Value::Bool(state.snap_enabled),
                tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::Standard,
            },
        ) {
            state.snap_enabled = !state.snap_enabled;
            super::set_studio_snap_enabled(ui.ctx(), state.snap_enabled);
        }
    }

    ui.add_space(tokens.metrics.space_xs);
    widgets::divider(ui);
    render_layout_section_header(
        ui,
        tokens,
        meta,
        "inspector.layout.section.arrange",
        tr(locale, "inspector.layout.section.arrange"),
        &mut state.layout_section_arrange_open,
        ctx_in.enabled,
    );
    if state.layout_section_arrange_open {
        ui.add_space(2.0);
        widgets::subheader_name(ui, tr(locale, "inspector.layout.grid"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (rows, cols, lbl) in [(1u8, 1u8, "1×1"), (1, 2, "1×2"), (2, 1, "2×1"), (2, 2, "2×2"), (2, 3, "2×3")] {
                let wid = format!("inspector.layout.grid.{rows}x{cols}");
                let sel = spec.grid_template == Some((rows, cols));
                if studio_chip(
                    ui,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: lbl,
                        tooltip: tr(locale, "studio.tip.layout_grid"),
                        max_w: 46.0,
                        selected: sel,
                        pick_one: true,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: &wid,
                        role: "button",
                        command_id: Some("layout.setSpec"),
                        disabled_reason: None,
                    },
                ) {
                    if spec.items.is_empty() {
                        intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "grid_template": [rows, cols] }));
                    } else {
                        let next_items = arrange_layout_grid_items(spec, rows, cols, state.layout_margin_mm);
                        intents.push_engine(
                            "layout.setSpec",
                            json!({
                                "sheet_id": ls.id.as_str(),
                                "spec": { "grid_template": [rows, cols], "items": next_items },
                            }),
                        );
                    }
                }
            }
            if let Some((rows, cols)) = spec.grid_template
                && !spec.items.is_empty()
                && studio_chip(
                    ui,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: tr(locale, "inspector.layout.section.arrange"),
                        tooltip: tr(locale, "studio.tip.layout_grid"),
                        max_w: 112.0,
                        selected: false,
                        pick_one: false,
                        enabled: ctx_in.enabled,
                        border_override: None,
                        widget_id: "inspector.layout.grid.reflow",
                        role: "button",
                        command_id: Some("layout.setSpec"),
                        disabled_reason: None,
                    },
                )
            {
                let next_items = arrange_layout_grid_items(spec, rows, cols, state.layout_margin_mm);
                intents.push_engine(
                    "layout.setSpec",
                    json!({
                        "sheet_id": ls.id.as_str(),
                        "spec": { "grid_template": [rows, cols], "items": next_items },
                    }),
                );
            }
        });

        ui.add_space(4.0);
        widgets::subheader_name(ui, tr(locale, "inspector.layout.alignment_badges"));
        if crate::egui_shell::ui_kit::switch_row(
            ui,
            tokens,
            meta,
            crate::egui_shell::ui_kit::SwitchRowSpec {
                widget_id: "inspector.layout.align_origins",
                label: tr(locale, "inspector.layout.align_origins"),
                checked: spec.align_plot_origins,
                enabled: ctx_in.enabled,
                disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
                tooltip: Some(tr(locale, "studio.tip.layout_align_origins")),
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: serde_json::Value::Bool(spec.align_plot_origins),
                tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::Standard,
            },
        ) {
            intents.push_engine(
                "layout.alignOrigins",
                json!({ "sheet_id": ls.id.as_str(), "align": !spec.align_plot_origins, "normalize_bounds": true }),
            );
        }

        let badge_modes = [
            (PanelBadgeStyle::UpperCaseLetters, "inspector.layout.badge.uppercase", "uppercase", "A, B"),
            (PanelBadgeStyle::LowerCaseLetters, "inspector.layout.badge.lowercase", "lowercase", "a, b"),
            (PanelBadgeStyle::None, "inspector.layout.badge.none", "none", tr(locale, "r13.common.none")),
        ];
        let badge_opts: Vec<SegmentedOption<'_>> = badge_modes
            .iter()
            .map(|&(_, wid, _, lbl)| SegmentedOption {
                widget_id: wid,
                label: lbl,
                tooltip: Some(tr(locale, "studio.tip.layout_badges")),
                value: None,
            })
            .collect();
        let active_badge = badge_modes.iter().position(|(st, ..)| spec.panel_badges == *st).unwrap_or(usize::MAX);
        if let Some(chosen) = segmented_control(ui, tokens, meta, &badge_opts, active_badge, ctx_in.enabled, ZLayer::Workspace) {
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "panel_badges": badge_modes[chosen].2 }));
        }

        let has_live_graphs = spec.items.iter().any(|it| matches!(it, LayoutItem::LiveGraph { .. }));
        let can_reorder = ctx_in.enabled && spec.items.len() >= 2;
        let target_panel_idx = ctx_in.selected_panel_index.unwrap_or(0).min(spec.items.len().saturating_sub(1));

        render_selected_panel_bounds_controls(ui, app, ls, target_panel_idx, state, ctx_in, meta, intents);

        ui.add_space(2.0);
        widgets::subheader_name(ui, tr(locale, "inspector.layout.zorder_scaling"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (slug, icon, tip_lbl, action_str) in [
                ("front", "⤒", tr(locale, "inspector.layout.zorder_front"), "bring_to_front"),
                ("forward", "↑", tr(locale, "inspector.layout.zorder_forward"), "bring_forward"),
                ("backward", "↓", tr(locale, "inspector.layout.zorder_backward"), "send_backward"),
                ("back", "⤓", tr(locale, "inspector.layout.zorder_back"), "send_to_back"),
            ] {
                let wid = format!("inspector.layout.zorder.{slug}");
                if studio_chip(
                    ui,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: icon,
                        tooltip: tip_lbl,
                        max_w: 36.0,
                        selected: false,
                        pick_one: false,
                        enabled: can_reorder,
                        border_override: None,
                        widget_id: &wid,
                        role: "button",
                        command_id: Some("layout.reorderPanel"),
                        disabled_reason: (!can_reorder).then_some(tr(locale, "studio.disabled.need_two_panels")),
                    },
                ) {
                    intents.push_engine(
                        "layout.reorderPanel",
                        json!({ "sheet_id": ls.id.as_str(), "panel_index": target_panel_idx, "action": action_str }),
                    );
                }
            }
        });

        ui.add_space(4.0);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "cmd.ui.layout.equalizeScaling.open"),
                tooltip: tr(locale, "studio.tip.layout_equalize_scaling"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled && has_live_graphs,
                primary: false,
                widget_id: "inspector.layout.equalize_scaling",
                command_id: Some("ui.layout.equalizeScaling.open"),
                disabled_reason: (!has_live_graphs).then_some(tr(locale, "studio.disabled.need_one_live_graph")),
            },
        ) {
            intents.push_ui("ui.layout.equalizeScaling.open", json!({ "sheet_id": ls.id.as_str() }));
        }
    }

    ui.add_space(tokens.metrics.space_xs);
    widgets::divider(ui);
    let mut insert_open = state.layout_section_insert_open.unwrap_or(ls.spec.items.is_empty());
    let prev_insert_open = insert_open;
    render_layout_section_header(
        ui,
        tokens,
        meta,
        "inspector.layout.section.insert",
        tr(locale, "inspector.layout.section.insert"),
        &mut insert_open,
        ctx_in.enabled,
    );
    if insert_open != prev_insert_open {
        state.layout_section_insert_open = Some(insert_open);
    }
    if insert_open {
        if render_layout_add_panel_controls(ui, app, ls, ctx_in, meta, intents) {
            state.layout_section_insert_open = Some(true);
        }
        render_layout_media_controls(ui, app, ls, ctx_in, meta, intents);
    }

    // R27.3: Toolbar owns Page Layout Composer and Export Figure for the active layout sheet;
    // keep inspector copies only when pinned to a different layout sheet.
    if app.document().active_sheet_id.as_ref() != Some(&ls.id) {
        ui.add_space(tokens.metrics.space_lg);
        widgets::divider(ui);
        ui.add_space(tokens.metrics.space_xs);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "cmd.ui.layout.composer.open"),
                tooltip: tr(locale, "studio.tip.layout_composer"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: "inspector.layout.more_composer",
                command_id: Some("ui.layout.composer.open"),
                disabled_reason: None,
            },
        ) {
            intents.push_ui("ui.layout.composer.open", json!({ "sheet_id": ls.id.as_str() }));
        }
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "cmd.ui.export.figure.open"),
                tooltip: tr(locale, "studio.tip.layout_export"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled,
                primary: true,
                widget_id: "inspector.layout.export_fig",
                command_id: Some("ui.export.figure.open"),
                disabled_reason: None,
            },
        ) {
            intents.push_ui("ui.export.figure.open", json!({ "sheet_id": ls.id.as_str(), "dpi": state.layout_dpi }));
        }
    }
}

fn render_layout_add_panel_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    ui.add_space(4.0);
    widgets::subheader_name(ui, tr(locale, "inspector.layout.add_graph_panel"));
    let graphs = &app.document().graph_sheets;
    if graphs.is_empty() {
        ui.label(
            egui::RichText::new(tr(locale, "inspector.layout.no_graph_sheets"))
                .size(tokens.metrics.font_ui_body_pt)
                .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                .color(tokens.text_muted),
        );
        return false;
    }
    let mut added = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (idx, gs) in graphs.iter().enumerate() {
            let label = format!("+ {}", gs.title);
            let widget_id = format!("studio.layout.add_panel.{idx}");
            let tip = tr(locale, "studio.tip.layout_add_panel").replace("{title}", &gs.title);
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: &label,
                    tooltip: &tip,
                    max_w: 156.0,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &widget_id,
                    role: "button",
                    command_id: Some("layout.addPanel"),
                    disabled_reason: None,
                },
            ) {
                added = true;
                intents.push_engine(
                    "layout.addPanel",
                    json!({
                        "sheet_id": ls.id.as_str(),
                        "kind": "graph",
                        "graph_sheet_id": gs.id.as_str(),
                    }),
                );
            }
        }
    });
    added
}

fn layout_item_bounds_mut(item: &mut LayoutItem) -> Option<&mut RectPt> {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::EmbeddedImage { bounds_pt, .. } => {
            Some(bounds_pt)
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_selected_panel_bounds_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    target_panel_idx: usize,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let flush_existing_draft = |state: &mut TrailingStudioEguiState, intents: &mut PendingUiIntents| {
        if let Some((cmd_id, params)) = state.take_panel_size_draft_for_flush(app.document()) {
            intents.push_engine(cmd_id, params);
        }
    };
    let Some(item) = ls.spec.items.get(target_panel_idx) else {
        set_studio_panel_size_preview(ui.ctx(), None);
        if !ui.ctx().will_discard() {
            flush_existing_draft(state, intents);
        }
        return;
    };
    let bounds = match item {
        LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
        _ => {
            set_studio_panel_size_preview(ui.ctx(), None);
            if !ui.ctx().will_discard() {
                flush_existing_draft(state, intents);
            }
            return;
        }
    };
    let item_id = item.id();
    let enabled = ctx_in.enabled;
    let will_discard = ui.ctx().will_discard();
    let matching_draft = state.panel_size_draft.as_ref().filter(|d| enabled && d.sheet_id == ls.id && d.item_id == item_id).cloned();
    if !will_discard && matching_draft.is_none() && state.panel_size_draft.is_some() {
        flush_existing_draft(state, intents);
    }

    let locale = ctx_in.tokens.locale;
    ui.add_space(2.0);
    widgets::subheader_name(ui, tr(locale, "inspector.layout.selected_panel_size"));
    let mut w_pt = matching_draft.as_ref().map_or(bounds.width, |d| d.width_pt);
    let mut h_pt = matching_draft.as_ref().map_or(bounds.height, |d| d.height_pt);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let spin_size = Vec2::new(68.0, 24.0);
    let panel_width_lbl = tr(locale, "inspector.layout.panel_width");
    let panel_height_lbl = tr(locale, "inspector.layout.panel_height");
    let w_sized = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(format!("{}:", tr(locale, "inspector.width")));
            let w_top = ui.cursor().top();
            if w_top >= vis_clip.bottom() || w_top + spin_size.y <= vis_clip.top() {
                ui.allocate_space(spin_size);
                None
            } else {
                let resp = crate::egui_shell::ui_kit::input_border_scope(ui, ctx_in.tokens, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.add_sized(spin_size, egui::DragValue::new(&mut w_pt).range(24.0..=2000.0).speed(1.0).suffix(" pt"))
                    })
                    .inner
                });
                resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, enabled, panel_width_lbl));
                if resp.rect.intersect(vis_clip).is_positive() {
                    crate::egui_shell::form_ctx::FormCtx::workspace(ui, ctx_in.tokens, meta).record_visible(
                        &resp,
                        "inspector.layout.panel.width_pt",
                        "spinbutton",
                        panel_width_lbl,
                        Some("layout.setSpec"),
                        Some(json!({ "width_pt": w_pt, "panel_index": target_panel_idx })),
                        enabled,
                        None,
                    );
                }
                Some(resp)
            }
        })
        .inner;
    let h_sized = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(format!("{}:", tr(locale, "inspector.height")));
            let h_top = ui.cursor().top();
            if h_top >= vis_clip.bottom() || h_top + spin_size.y <= vis_clip.top() {
                ui.allocate_space(spin_size);
                None
            } else {
                let resp = crate::egui_shell::ui_kit::input_border_scope(ui, ctx_in.tokens, |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.add_sized(spin_size, egui::DragValue::new(&mut h_pt).range(24.0..=2000.0).speed(1.0).suffix(" pt"))
                    })
                    .inner
                });
                resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, enabled, panel_height_lbl));
                if resp.rect.intersect(vis_clip).is_positive() {
                    crate::egui_shell::form_ctx::FormCtx::workspace(ui, ctx_in.tokens, meta).record_visible(
                        &resp,
                        "inspector.layout.panel.height_pt",
                        "spinbutton",
                        panel_height_lbl,
                        Some("layout.setSpec"),
                        Some(json!({ "height_pt": h_pt, "panel_index": target_panel_idx })),
                        enabled,
                        None,
                    );
                }
                Some(resp)
            }
        })
        .inner;

    // Preview live during drag/edit and commit a single `layout.setSpec` on drag release, Enter, or
    // focus loss so multi-frame drags produce 1 undo entry and 1 recovery checkpoint (`GAP-07-06`).
    let escape_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let w_clamped = w_pt.clamp_or_lo(24.0, 2000.0);
    let h_clamped = h_pt.clamp_or_lo(24.0, 2000.0);
    let w_dragging = enabled && w_sized.as_ref().is_some_and(egui::Response::dragged);
    let h_dragging = enabled && h_sized.as_ref().is_some_and(egui::Response::dragged);
    let w_editing = enabled && w_sized.as_ref().is_some_and(egui::Response::has_focus);
    let h_editing = enabled && h_sized.as_ref().is_some_and(egui::Response::has_focus);
    let was_dragging_w = matching_draft.as_ref().is_some_and(|d| d.dragging_w);
    let was_dragging_h = matching_draft.as_ref().is_some_and(|d| d.dragging_h);
    let was_editing_w = matching_draft.as_ref().is_some_and(|d| d.editing_w);
    let was_editing_h = matching_draft.as_ref().is_some_and(|d| d.editing_h);

    let w_finished = enabled
        && (w_sized.as_ref().is_some_and(egui::Response::drag_stopped)
            || (was_dragging_w && !w_dragging)
            || w_sized.as_ref().is_some_and(egui::Response::lost_focus)
            || (was_editing_w && !w_editing));
    let h_finished = enabled
        && (h_sized.as_ref().is_some_and(egui::Response::drag_stopped)
            || (was_dragging_h && !h_dragging)
            || h_sized.as_ref().is_some_and(egui::Response::lost_focus)
            || (was_editing_h && !h_editing));
    let instant_w = enabled && w_sized.as_ref().is_some_and(egui::Response::changed) && !w_dragging && !w_editing;
    let instant_h = enabled && h_sized.as_ref().is_some_and(egui::Response::changed) && !h_dragging && !h_editing;

    if escape_pressed && (w_finished || h_finished) {
        set_studio_panel_size_preview(ui.ctx(), None);
        if !will_discard {
            state.panel_size_draft = None;
        }
    } else if w_dragging || h_dragging || w_editing || h_editing {
        let next_w = if w_dragging || w_editing || w_sized.as_ref().is_some_and(egui::Response::changed) {
            w_clamped
        } else {
            matching_draft.as_ref().map_or(bounds.width, |d| d.width_pt)
        };
        let next_h = if h_dragging || h_editing || h_sized.as_ref().is_some_and(egui::Response::changed) {
            h_clamped
        } else {
            matching_draft.as_ref().map_or(bounds.height, |d| d.height_pt)
        };
        set_studio_panel_size_preview(ui.ctx(), Some((ls.id.clone(), target_panel_idx, next_w, next_h)));
        if !will_discard {
            state.panel_size_draft = Some(LayoutPanelSizeDraft {
                sheet_id: ls.id.clone(),
                item_id: item_id.to_owned(),
                panel_index: target_panel_idx,
                width_pt: next_w,
                height_pt: next_h,
                dragging_w: w_dragging,
                dragging_h: h_dragging,
                editing_w: w_editing,
                editing_h: h_editing,
            });
        }
    } else if w_finished || h_finished || instant_w || instant_h {
        let commit_w = if w_finished || instant_w { w_clamped } else { matching_draft.as_ref().map_or(bounds.width, |d| d.width_pt) };
        let commit_h = if h_finished || instant_h { h_clamped } else { matching_draft.as_ref().map_or(bounds.height, |d| d.height_pt) };
        set_studio_panel_size_preview(ui.ctx(), None);
        if !will_discard {
            state.panel_size_draft = None;
        }
        if (commit_w - bounds.width).abs() > 1e-6 || (commit_h - bounds.height).abs() > 1e-6 {
            let mut next_items = state.overlay_layout_items(ls);
            if let Some(it) = next_items.iter_mut().find(|it| it.id() == item_id)
                && let Some(b) = layout_item_bounds_mut(it)
            {
                b.width = commit_w;
                b.height = commit_h;
            }
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": next_items } }));
        }
    } else {
        set_studio_panel_size_preview(ui.ctx(), None);
        if !will_discard {
            state.panel_size_draft = None;
        }
    }
}

fn render_layout_media_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let sel = ctx_in.selected_panel_index;
    let img_idx = sel
        .filter(|&i| matches!(ls.spec.items.get(i), Some(LayoutItem::EmbeddedImage { .. })))
        .or_else(|| ls.spec.items.iter().position(|it| matches!(it, LayoutItem::EmbeddedImage { .. })));
    let table_idx = sel
        .filter(|&i| matches!(ls.spec.items.get(i), Some(LayoutItem::LiveTable { .. })))
        .or_else(|| ls.spec.items.iter().position(|it| matches!(it, LayoutItem::LiveTable { .. })));
    render_canvas_media_buttons(
        ui,
        app,
        MediaControlsSpec { prefix: "layout", sheet_id: &ls.id, insert_cmd: "layout.insertImage", idx_key: "panel_index", img_idx, table_idx },
        ctx_in,
        meta,
        intents,
    );
}
