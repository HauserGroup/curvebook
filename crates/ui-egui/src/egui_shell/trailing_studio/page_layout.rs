//! Page Layout Composer studio surface.

#[path = "page_layout_grid.rs"]
mod grid;

use std::collections::BTreeMap;

use curvebook_doc::{LayoutItem, LayoutSheet, LayoutSpec, PageOrientation, PanelBadgeStyle, RectPt};
use curvebook_math::SafeClamp;
use egui::Vec2;
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::i18n::tr;

use super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioCtx, StudioDropdownOption, StudioMenuPatchSpec, StudioSegmentedOption, StudioSwitchPatchSpec,
    effective_disabled_reason, studio_chip, studio_disclosure_button_with_tooltip, studio_full_button, studio_menu_patch_row,
    studio_segmented_patch_row, studio_subheader_with_tooltip, studio_switch_patch_row,
};
use super::{
    LayoutPanelSizeDraft, PendingStudioEditOp, TrailingStudioContext, TrailingStudioEguiState, layout_item_bounds_mut_ref,
    set_studio_panel_size_preview,
};

/// Fit a natural `(nat_w, nat_h)` size proportionally inside `cell` (preserving native size when
/// it fits, or scaling down to fit inside `cell`, centered within `cell`).
fn fit_size_in_cell(cell: RectPt, nat_w: f64, nat_h: f64) -> RectPt {
    let nw = if nat_w.is_finite() && nat_w > 0.0 { nat_w.max(16.0) } else { cell.width.max(16.0) };
    let nh = if nat_h.is_finite() && nat_h > 0.0 { nat_h.max(16.0) } else { cell.height.max(16.0) };
    let scale = (cell.width / nw).min(cell.height / nh).min(1.0);
    let w = (nw * scale).max(16.0).min(cell.width.max(16.0));
    let h = (nh * scale).max(16.0).min(cell.height.max(16.0));
    let x = cell.x + (cell.width - w).max(0.0) * 0.5;
    let y = cell.y + (cell.height - h).max(0.0) * 0.5;
    RectPt::new(x, y, w, h)
}

/// Auto-arrange `LiveGraph`/`LiveTable` panels inside the printable page bounds, expanding rows
/// when `panel_count > rows * cols` so excess panels are never pushed off-page (`AUD-09-19`).
#[must_use]
pub fn arrange_layout_grid_items(spec: &LayoutSpec, rows_u8: u8, cols_u8: u8, margin_mm: u16) -> Vec<LayoutItem> {
    arrange_layout_grid_items_with_doc(None, spec, rows_u8, cols_u8, margin_mm)
}

/// Doc-aware variant of [`arrange_layout_grid_items`] that preserves each `LiveGraph` panel's
/// source `GraphSheet` natural `canvas_size_pt` / aspect ratio inside its grid cell (`#15`).
#[must_use]
pub(super) fn arrange_layout_grid_items_with_doc(
    doc: Option<&curvebook_doc::ProjectDocument>,
    spec: &LayoutSpec,
    rows_u8: u8,
    cols_u8: u8,
    margin_mm: u16,
) -> Vec<LayoutItem> {
    let page = spec.page_size_pt();
    let margin = f64::from(margin_mm) * (72.0 / 25.4);
    let col_gutter = if spec.col_gutter_pt.is_finite() { spec.col_gutter_pt.max(0.0) } else { 12.0 };
    let row_gutter = if spec.row_gutter_pt.is_finite() { spec.row_gutter_pt.max(0.0) } else { 12.0 };
    let cols = usize::from(cols_u8.max(1));
    let panel_count = spec.items.iter().filter(|item| matches!(item, LayoutItem::LiveGraph { .. } | LayoutItem::LiveTable { .. })).count();
    let rows = usize::from(rows_u8.max(1)).max(panel_count.div_ceil(cols));
    let usable_w = (page.width - 2.0 * margin - col_gutter * ((cols - 1) as f64)).max(40.0);
    let usable_h = (page.height - 2.0 * margin - row_gutter * ((rows - 1) as f64)).max(40.0);
    let cell_w = usable_w / (cols as f64);
    let cell_h = usable_h / (rows as f64);
    let mut updated = spec.items.clone();
    let mut grid_slot = 0usize;
    for item in &mut updated {
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, .. } => {
                let col = grid_slot % cols;
                let row = grid_slot / cols;
                let cell = RectPt::new(margin + (col as f64) * (cell_w + col_gutter), margin + (row as f64) * (cell_h + row_gutter), cell_w, cell_h);
                if let Some(gs) = doc.and_then(|d| d.graph_sheet(graph_sheet_id)) {
                    *bounds_pt = fit_size_in_cell(cell, gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height);
                } else {
                    *bounds_pt = fit_size_in_cell(cell, bounds_pt.width, bounds_pt.height);
                }
                grid_slot += 1;
            }
            LayoutItem::LiveTable { bounds_pt, .. } => {
                let col = grid_slot % cols;
                let row = grid_slot / cols;
                *bounds_pt =
                    RectPt::new(margin + (col as f64) * (cell_w + col_gutter), margin + (row as f64) * (cell_h + row_gutter), cell_w, cell_h);
                grid_slot += 1;
            }
            LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
        }
    }
    updated
}

#[derive(Clone)]
struct GridPreReflowSnapshot {
    grid: (u8, u8),
    panels: BTreeMap<String, ReflowBounds>,
}

#[derive(Clone, Copy)]
struct ReflowBounds {
    original: RectPt,
    arranged: RectPt,
}

fn grid_panel_bounds(item: &LayoutItem) -> Option<RectPt> {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } => Some(*bounds_pt),
        LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => None,
    }
}

fn grid_preset_items(ctx: &egui::Context, app: &UiApp, layout: &LayoutSheet, grid: (u8, u8), margin_mm: u16) -> Vec<LayoutItem> {
    let spec = &layout.spec;
    let key = egui::Id::unique(("curvebook.page_layout.grid_snapshot", layout.id.as_str()));
    let snapshot = ctx.data(|d| d.get_temp::<GridPreReflowSnapshot>(key)).filter(|snap| Some(snap.grid) != spec.grid_template);
    if let Some(snapshot) = &snapshot
        && snapshot.grid == grid
    {
        let mut items = spec.items.clone();
        for item in &mut items {
            if let Some(bounds) = snapshot.panels.get(item.id())
                && grid_panel_bounds(item) == Some(bounds.arranged)
                && let Some(current) = layout_item_bounds_mut_ref(item)
            {
                *current = bounds.original;
            }
        }
        ctx.data_mut(|d| d.remove::<GridPreReflowSnapshot>(key));
        return items;
    }

    let items = arrange_layout_grid_items_with_doc(Some(app.document()), spec, grid.0, grid.1, margin_mm);
    if let Some(original_grid) = snapshot.as_ref().map(|snap| snap.grid).or(spec.grid_template) {
        let panels = spec
            .items
            .iter()
            .zip(&items)
            .filter_map(|(old, new)| {
                let before = grid_panel_bounds(old)?;
                let arranged = grid_panel_bounds(new)?;
                let original = snapshot
                    .as_ref()
                    .and_then(|snap| snap.panels.get(old.id()))
                    .filter(|bounds| bounds.arranged == before)
                    .map_or(before, |bounds| bounds.original);
                Some((old.id().to_owned(), ReflowBounds { original, arranged }))
            })
            .collect();
        crate::egui_shell::insert_temp_gc(ctx, key, GridPreReflowSnapshot { grid: original_grid, panels });
    }
    items
}

fn render_layout_section_header(
    ui: &mut egui::Ui,
    tokens: &crate::egui_shell::Tokens,
    meta: &mut FrameInspectMeta,
    header: (&str, &str, &str),
    open: &mut bool,
    enabled: bool,
) {
    let (widget_id, label, tooltip) = header;
    if studio_disclosure_button_with_tooltip(ui, tokens, meta, (widget_id, label, Some(tooltip)), *open, enabled) {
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

    let unit_str = match spec.unit {
        curvebook_doc::PhysicalUnit::Millimeters => "mm",
        curvebook_doc::PhysicalUnit::Centimeters => "cm",
        curvebook_doc::PhysicalUnit::Inches => "in",
        curvebook_doc::PhysicalUnit::Points => "pt",
    };
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("curvebook.trailing_studio.layout_dpi"), state.layout.dpi));
    crate::egui_shell::keep_alive_temp::<GridPreReflowSnapshot>(ui.ctx(), egui::Id::unique(("curvebook.page_layout.grid_snapshot", ls.id.as_str())));

    let dims_label = crate::grid_view::localize_decimal_str(format!("{:.1} × {:.1} {unit_str}", spec.width, spec.height), &app.locale_preset);
    ui.label(egui::RichText::new(dims_label).size(tokens.metrics.font_ui_small_pt).strong().color(tokens.text_strong));

    // Hoist Add Graph Panel to the top of Page Layout Composer so it is immediately reachable (#13).
    let _ = render_layout_add_panel_controls(ui, app, ls, ctx_in, meta, intents);
    widgets::divider(ui);
    render_layout_section_header(
        ui,
        tokens,
        meta,
        ("inspector.layout.section.page", tr(locale, "inspector.layout.section.page"), tr(locale, "tooltip.studio.layout.section_page")),
        &mut state.layout.section_page_open,
        ctx_in.enabled,
    );
    if state.layout.section_page_open {
        let page_pt = spec.page_size_pt();
        let short_mm = (page_pt.width.min(page_pt.height) * 25.4 / 72.0).abs();
        let long_mm = (page_pt.width.max(page_pt.height) * 25.4 / 72.0).abs();
        let is_85 = spec.unit == curvebook_doc::PhysicalUnit::Millimeters && (spec.width - 85.0).abs() < 0.5 && (spec.height - 85.0).abs() < 0.5;
        let is_114 = spec.unit == curvebook_doc::PhysicalUnit::Millimeters && (spec.width - 114.0).abs() < 0.5 && (spec.height - 90.0).abs() < 0.5;
        let is_174 = spec.unit == curvebook_doc::PhysicalUnit::Millimeters && (spec.width - 174.0).abs() < 0.5 && (spec.height - 120.0).abs() < 0.5;
        let is_a4 = (short_mm - 210.0).abs() < 1.0 && (long_mm - 297.0).abs() < 1.0;
        let is_letter = (short_mm - 215.9).abs() < 1.0 && (long_mm - 279.4).abs() < 1.0;

        let letter_lbl = tr(locale, "inspector.layout.preset_letter");
        let preset_opts = [
            StudioDropdownOption::new("inspector.layout.preset.85mm", "85 mm", is_85, 0u8),
            StudioDropdownOption::new("inspector.layout.preset.114mm", "114 mm", is_114, 1u8),
            StudioDropdownOption::new("inspector.layout.preset.174mm", "174 mm", is_174, 2u8),
            StudioDropdownOption::new("inspector.layout.preset.a4", "A4", is_a4, 3u8),
            StudioDropdownOption::new("inspector.layout.preset.letter", letter_lbl, is_letter, 4u8),
        ];
        let cur_preset_lbl = preset_opts.iter().find(|opt| opt.selected).map_or_else(|| tr(locale, "export.journal_width.custom"), |opt| opt.label);
        let presets_lbl = tr(locale, "inspector.layout.journal_presets");
        studio_menu_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &mut state.layout.preset_menu_open,
            &StudioMenuPatchSpec {
                popup_tag: (),
                popup_id: egui::Id::unique(("inspector.layout.preset", ls.id.as_str())),
                popup_widget_id: "popup.inspector.layout.preset",
                popup_title: presets_lbl,
                widget_id: "inspector.layout.preset",
                label: presets_lbl,
                value_text: cur_preset_lbl,
                is_mixed: false,
                tooltip: tr(locale, "tooltip.studio.layout.journal_presets"),
                swatch: None,
                enabled: ctx_in.enabled,
                command_id: Some("layout.setSpec"),
            },
            &preset_opts,
            None,
            |picked| {
                let payload = match picked {
                    0 => json!({ "sheet_id": ls.id.as_str(), "preset": "85mm" }),
                    1 => json!({ "sheet_id": ls.id.as_str(), "width": 114.0, "height": 90.0, "unit": "mm" }),
                    2 => json!({ "sheet_id": ls.id.as_str(), "preset": "174mm" }),
                    3 => json!({ "sheet_id": ls.id.as_str(), "preset": "a4_portrait" }),
                    _ => json!({ "sheet_id": ls.id.as_str(), "preset": "letter_portrait" }),
                };
                intents.push_engine("layout.setSpec", payload);
            },
        );

        studio_subheader_with_tooltip(
            ui,
            tokens,
            tr(locale, "inspector.layout.orientation_margins"),
            tr(locale, "tooltip.studio.layout.orient_margins"),
        );
        let orient_opts = [
            StudioSegmentedOption::new("inspector.layout.orient.portrait", tr(locale, "inspector.layout.portrait"), "portrait")
                .with_tooltip(tr(locale, "studio.tip.layout_orient_portrait")),
            StudioSegmentedOption::new("inspector.layout.orient.landscape", tr(locale, "inspector.layout.landscape"), "landscape")
                .with_tooltip(tr(locale, "studio.tip.layout_orient_landscape")),
        ];
        let cur_orient = if spec.orientation == PageOrientation::Portrait { "portrait" } else { "landscape" };
        studio_segmented_patch_row(ui, &mut StudioCtx::new(tokens, meta), &orient_opts, Some(cur_orient), (None, None), ctx_in.enabled, |orient| {
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "orientation": orient }));
        });

        let mut staged_margin: Option<(u16, u16)> = None;
        let has_grid = spec.grid_template.is_some();
        let cur_margin_mm =
            state.layout.margin_mm_by_sheet.get(&ls.id).copied().unwrap_or_else(|| grid::infer_layout_margin_mm(Some(app.document()), spec));
        state.layout.margin_mm = cur_margin_mm;
        let margin_cmd = (has_grid && !spec.items.is_empty()).then_some("layout.setSpec");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(egui::RichText::new(tr(locale, "inspector.layout.margins")).size(tokens.metrics.font_ui_body_pt).color(tokens.text_muted));
            let dec_enabled = ctx_in.enabled && has_grid && cur_margin_mm > 2;
            let dec_reason = if !ctx_in.enabled {
                None
            } else if !has_grid {
                Some(tr(locale, "tooltip.studio.layout.disabled.margin_freeform"))
            } else if cur_margin_mm <= 2 {
                Some(tr(locale, "tooltip.studio.layout.disabled.margin_min"))
            } else {
                None
            };
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec::new("inspector.layout.margin.dec", "-", tr(locale, "studio.tip.layout_margin_dec"), 28.0, dec_enabled)
                    .with_command_id(margin_cmd)
                    .with_disabled_reason(dec_reason),
            ) {
                let next_mm = cur_margin_mm.saturating_sub(2).max(2);
                state.layout.margin_mm = next_mm;
                state.layout.margin_mm_by_sheet.insert(ls.id.clone(), next_mm);
                if has_grid && !spec.items.is_empty() && next_mm != cur_margin_mm {
                    staged_margin = Some((next_mm, cur_margin_mm));
                }
            }
            ui.label(egui::RichText::new(format!("{cur_margin_mm} mm")).size(tokens.metrics.font_ui_body_pt).strong().color(tokens.text_primary));
            let inc_enabled = ctx_in.enabled && has_grid && cur_margin_mm < 40;
            let inc_reason = if !ctx_in.enabled {
                None
            } else if !has_grid {
                Some(tr(locale, "tooltip.studio.layout.disabled.margin_freeform"))
            } else if cur_margin_mm >= 40 {
                Some(tr(locale, "tooltip.studio.layout.disabled.margin_max"))
            } else {
                None
            };
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec::new("inspector.layout.margin.inc", "+", tr(locale, "studio.tip.layout_margin_inc"), 28.0, inc_enabled)
                    .with_command_id(margin_cmd)
                    .with_disabled_reason(inc_reason),
            ) {
                let next_mm = (cur_margin_mm + 2).min(40);
                state.layout.margin_mm = next_mm;
                state.layout.margin_mm_by_sheet.insert(ls.id.clone(), next_mm);
                if has_grid && !spec.items.is_empty() && next_mm != cur_margin_mm {
                    staged_margin = Some((next_mm, cur_margin_mm));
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

        studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.layout.dpi_snap"), tr(locale, "tooltip.studio.layout.dpi_snap"));
        let dpi_opts = [
            StudioSegmentedOption::new("inspector.layout.dpi.300", "300 DPI", 300u16).with_tooltip(tr(locale, "studio.tip.layout_dpi_300")),
            StudioSegmentedOption::new("inspector.layout.dpi.600", "600 DPI", 600u16).with_tooltip(tr(locale, "studio.tip.layout_dpi_600")),
            StudioSegmentedOption::new("inspector.layout.dpi.1200", "1200 DPI", 1200u16).with_tooltip(tr(locale, "studio.tip.layout_dpi_1200")),
        ];
        studio_segmented_patch_row(ui, &mut StudioCtx::new(tokens, meta), &dpi_opts, Some(state.layout.dpi), (None, None), ctx_in.enabled, |dpi| {
            state.layout.dpi = dpi;
        });

        let snap_ctx = ui.ctx().clone();
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.layout.snap",
                tr(locale, "inspector.layout.snap_to_grid"),
                state.layout.snap_enabled,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "studio.tip.layout_snap")),
            |next| {
                state.layout.snap_enabled = next;
                super::set_studio_snap_enabled(&snap_ctx, next);
            },
        );
    }

    widgets::divider(ui);
    render_layout_section_header(
        ui,
        tokens,
        meta,
        ("inspector.layout.section.arrange", tr(locale, "inspector.layout.section.arrange"), tr(locale, "tooltip.studio.layout.section_arrange")),
        &mut state.layout.section_arrange_open,
        ctx_in.enabled,
    );
    if state.layout.section_arrange_open {
        studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.layout.grid"), tr(locale, "tooltip.studio.layout.grid"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
            for (rows, cols, lbl) in [(1u8, 1u8, "1×1"), (1, 2, "1×2"), (2, 1, "2×1"), (2, 2, "2×2"), (2, 3, "2×3")] {
                let wid = format!("inspector.layout.grid.{rows}x{cols}");
                let sel = spec.grid_template == Some((rows, cols));
                if studio_chip(
                    ui,
                    tokens,
                    meta,
                    &StudioChipSpec::new(&wid, lbl, tr(locale, "studio.tip.layout_grid"), 46.0, ctx_in.enabled)
                        .with_selected(sel)
                        .with_pick_one(true)
                        .with_command_id(Some("layout.setSpec")),
                ) {
                    if spec.items.is_empty() {
                        intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "grid_template": [rows, cols] }));
                    } else {
                        let next_items = grid_preset_items(ui.ctx(), app, ls, (rows, cols), state.layout.margin_mm);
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
                    &StudioChipSpec::new(
                        "inspector.layout.grid.reflow",
                        tr(locale, "inspector.layout.section.arrange"),
                        tr(locale, "studio.tip.layout_grid"),
                        112.0,
                        ctx_in.enabled,
                    )
                    .with_command_id(Some("layout.setSpec")),
                )
            {
                let next_items = arrange_layout_grid_items_with_doc(Some(app.document()), spec, rows, cols, state.layout.margin_mm);
                intents.push_engine(
                    "layout.setSpec",
                    json!({
                        "sheet_id": ls.id.as_str(),
                        "spec": { "grid_template": [rows, cols], "items": next_items },
                    }),
                );
            }
        });

        studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.layout.alignment_badges"), tr(locale, "tooltip.studio.layout.align_badges"));
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.layout.align_origins",
                tr(locale, "inspector.layout.align_origins"),
                spec.align_plot_origins,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "studio.tip.layout_align_origins")),
            |next| {
                let payload = if next {
                    json!({ "sheet_id": ls.id.as_str(), "align": true, "normalize_bounds": true })
                } else {
                    json!({ "sheet_id": ls.id.as_str(), "align": false })
                };
                intents.push_engine("layout.alignOrigins", payload);
            },
        );

        let badge_modes = [
            StudioSegmentedOption::new("inspector.layout.badge.uppercase", "A, B", (PanelBadgeStyle::UpperCaseLetters, "uppercase")),
            StudioSegmentedOption::new("inspector.layout.badge.lowercase", "a, b", (PanelBadgeStyle::LowerCaseLetters, "lowercase")),
            StudioSegmentedOption::new("inspector.layout.badge.none", tr(locale, "r13.common.none"), (PanelBadgeStyle::None, "none")),
        ];
        let cur_badge = badge_modes.iter().find(|opt| opt.value.0 == spec.panel_badges).map(|opt| opt.value);
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &badge_modes,
            cur_badge,
            (Some(tr(locale, "studio.tip.layout_badges")), None),
            ctx_in.enabled,
            |(_, slug)| {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "panel_badges": slug }));
            },
        );

        let has_live_graphs = spec.items.iter().any(|it| matches!(it, LayoutItem::LiveGraph { .. }));
        let can_reorder = ctx_in.enabled && spec.items.len() >= 2;
        let target_panel_idx = ctx_in.selected_panel_index.unwrap_or(0).min(spec.items.len().saturating_sub(1));

        let mut rcx = crate::egui_shell::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, crate::inspect::ZLayer::Workspace);
        render_selected_panel_bounds_controls(ui, &mut rcx, ls, target_panel_idx, state, ctx_in);

        studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.layout.zorder_scaling"), tr(locale, "tooltip.studio.layout.zorder_scaling"));
        let zorder_disabled = (!can_reorder).then_some(tr(locale, "studio.disabled.need_two_panels"));
        grid::render_layout_zorder_strip(
            ui,
            tokens,
            meta,
            &grid::LayoutZOrderStripSpec { sheet_id: ls.id.as_str(), target_panel_idx, can_reorder, disabled_reason: zorder_disabled },
            intents,
        );

        ui.add_space(2.0);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.layout.equalize_scaling",
                tr(locale, "cmd.ui.layout.equalizeScaling.open"),
                tr(locale, "studio.tip.layout_equalize_scaling"),
                ctx_in.enabled && has_live_graphs,
            )
            .with_command_id(Some("ui.layout.equalizeScaling.open"))
            .with_disabled_reason((!has_live_graphs).then_some(tr(locale, "studio.disabled.need_one_live_graph"))),
        ) {
            intents.push_ui("ui.layout.equalizeScaling.open", json!({ "sheet_id": ls.id.as_str() }));
        }

        ui.add_space(tokens.metrics.space_xs);
        grid::render_protrusion_grid_and_shared_legend_controls(ui, app, ls, state.layout.margin_mm, ctx_in, meta, intents);
    }

    ui.add_space(tokens.metrics.space_xs);
    widgets::divider(ui);
    let mut insert_open = state.layout.section_insert_open.unwrap_or(ls.spec.items.is_empty());
    let prev_insert_open = insert_open;
    render_layout_section_header(
        ui,
        tokens,
        meta,
        ("inspector.layout.section.insert", tr(locale, "inspector.layout.section.insert"), tr(locale, "tooltip.studio.layout.section_insert")),
        &mut insert_open,
        ctx_in.enabled,
    );
    if insert_open != prev_insert_open {
        state.layout.section_insert_open = Some(insert_open);
    }
    if insert_open {
        grid::render_layout_media_controls(ui, app, ls, ctx_in, meta, intents);
    }

    // R27.3: Toolbar owns Export Figure for the active layout sheet;
    // keep inspector copy only when pinned to a different layout sheet.
    if app.document().active_sheet_id.as_ref() != Some(&ls.id) {
        ui.add_space(tokens.metrics.space_lg);
        widgets::divider(ui);
        ui.add_space(tokens.metrics.space_xs);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.layout.export_fig",
                tr(locale, "cmd.ui.export.figure.open"),
                tr(locale, "studio.tip.layout_export"),
                ctx_in.enabled,
            )
            .with_primary(true)
            .with_command_id(Some("ui.export.figure.open")),
        ) {
            intents.push_ui("ui.export.figure.open", json!({ "sheet_id": ls.id.as_str(), "dpi": state.layout.dpi }));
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
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.layout.add_graph_panel"), tr(locale, "tooltip.studio.layout.add_graph"));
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
                &StudioChipSpec::new(&widget_id, &label, &tip, 156.0, ctx_in.enabled).with_command_id(Some("layout.addPanel")),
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

struct DimStepperResult {
    changed: bool,
    dragged: bool,
    drag_stopped: bool,
    editing: bool,
    lost_focus: bool,
    cancelled: bool,
}

#[derive(Clone, Default)]
struct DimTextDraft {
    text: String,
    opened_text: String,
    edited: bool,
    needs_focus: bool,
}

struct PanelDimRowSpec<'a> {
    vis_clip: egui::Rect,
    layout_id: &'a str,
    short_label: &'a str,
    a11y_label: &'static str,
    widget_id: &'a str,
    payload_key: &'a str,
    target_panel_idx: usize,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn panel_dim_stepper_ids(layout_id: &str, target_panel_idx: usize, widget_id: &str) -> (egui::Id, egui::Id) {
    (
        egui::Id::unique(("page_layout.dim_stepper.draft", layout_id, target_panel_idx, widget_id)),
        egui::Id::unique(("page_layout.dim_stepper.edit", layout_id, target_panel_idx, widget_id)),
    )
}

struct StepperCapSpec<'a> {
    vis_clip: egui::Rect,
    widget_id: &'a str,
    glyph: &'a str,
    a11y_label: &'static str,
    size: Vec2,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn render_panel_dim_drag_row(
    ui: &mut egui::Ui,
    sctx: &mut StudioCtx<'_>,
    locale_preset: &crate::i18n::LocalePreset,
    spec: &PanelDimRowSpec<'_>,
    value: &mut f64,
) -> Option<DimStepperResult> {
    let tokens = sctx.tokens;
    let vis_clip = spec.vis_clip;
    let a11y_label = spec.a11y_label;
    let widget_id = spec.widget_id;
    let payload_key = spec.payload_key;
    let target_panel_idx = spec.target_panel_idx;
    let enabled = spec.enabled;
    let row_h = 24.0_f32;
    let spin_size = Vec2::new(48.0, row_h);
    let step_btn_size = Vec2::new(24.0, row_h);
    let step_pt = 5.0_f64;
    let (draft_key, edit_id) = panel_dim_stepper_ids(spec.layout_id, target_panel_idx, widget_id);
    let dec_wid = format!("{widget_id}.dec");
    let inc_wid = format!("{widget_id}.inc");

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.label(format!("{}:", spec.short_label));
        let top = ui.cursor().top();
        if top >= vis_clip.bottom() || top + row_h <= vis_clip.top() {
            ui.allocate_space(Vec2::new(step_btn_size.x * 2.0 + spin_size.x + 8.0, row_h));
            return None;
        }

        let mut changed = false;
        let dec_enabled = enabled && *value > 24.0 + 1e-6;
        let inc_enabled = enabled && *value < 2000.0 - 1e-6;
        let dec_reason =
            spec.disabled_reason.or_else(|| (enabled && !dec_enabled).then_some(tr(tokens.locale, "tooltip.studio.layout.disabled.panel_min")));
        let inc_reason =
            spec.disabled_reason.or_else(|| (enabled && !inc_enabled).then_some(tr(tokens.locale, "tooltip.studio.layout.disabled.panel_max")));

        let dec_resp = render_stepper_cap_button(
            ui,
            sctx,
            &StepperCapSpec {
                vis_clip,
                widget_id: &dec_wid,
                glyph: "−",
                a11y_label,
                size: step_btn_size,
                enabled: dec_enabled,
                disabled_reason: dec_reason,
            },
        );
        if dec_enabled && dec_resp.clicked() {
            *value = (*value - step_pt).clamp_or_lo(24.0, 2000.0);
            ui.ctx().data_mut(|d| d.remove_temp::<DimTextDraft>(draft_key));
            changed = true;
        }

        let existing_draft = ui.ctx().data(|d| d.get_temp::<DimTextDraft>(draft_key));
        let (dragged, drag_stopped, editing, lost_focus, cancelled) = if let Some(mut draft) = existing_draft
            && enabled
        {
            let was_just_opened = draft.needs_focus;
            let has_edit_focus = ui.ctx().memory(|m| m.has_focus(edit_id));
            let escape_pressed =
                !was_just_opened && has_edit_focus && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape);
            let enter_pressed =
                !was_just_opened && has_edit_focus && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Enter);

            let (box_rect, _) = ui.allocate_exact_size(spin_size, egui::Sense::hover());
            let radius = egui::CornerRadius::same(tokens.metrics.radius_sm);
            ui.painter().rect(box_rect, radius, tokens.input_bg, egui::Stroke::new(1.5, tokens.accent), egui::StrokeKind::Inside);
            let inner = box_rect.shrink2(Vec2::new(4.0, 2.0));
            let resp = ui
                .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_clip_rect(inner);
                    ui.add_sized(
                        inner.size(),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut draft.text)
                            .id(edit_id)
                            .frame(egui::Frame::NONE)
                            .text_color(tokens.text_primary)
                            .desired_width(inner.width().max(12.0)),
                    )
                })
                .inner;
            if draft.needs_focus {
                resp.request_focus();
                draft.needs_focus = false;
                ui.ctx().request_repaint();
            }
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, enabled, a11y_label));
            let spin_disabled_reason = effective_disabled_reason(enabled, spec.disabled_reason, tokens.locale);
            let resp = if let Some(reason) = spin_disabled_reason {
                crate::egui_shell::ui_kit::show_tooltip(
                    &resp,
                    tokens,
                    crate::egui_shell::ui_kit::TooltipSpec::new(a11y_label).with_disabled_reason(reason),
                )
            } else {
                resp
            };
            if box_rect.intersect(vis_clip).is_positive() {
                crate::egui_shell::form_ctx::FormCtx::workspace(ui, tokens, sctx.meta).record_visible(
                    &resp,
                    crate::egui_shell::FrameInspectEntryInput::new(widget_id, "spinbutton", a11y_label)
                        .command_id(Some("layout.setSpec"))
                        .value(Some(json!({ payload_key: *value, "panel_index": target_panel_idx })))
                        .enabled(enabled)
                        .disabled_reason(spin_disabled_reason),
                );
            }
            let dec_locale = if locale_preset.decimal_separator == ',' {
                curvebook_tools::unit_expr::DecimalLocale::CommaSemicolon
            } else {
                curvebook_tools::unit_expr::DecimalLocale::DotComma
            };
            if resp.changed() {
                draft.edited = true;
            }
            let was_edited = draft.edited && draft.text != draft.opened_text;
            let parsed = was_edited
                .then(|| {
                    curvebook_tools::unit_expr::eval_dimension_pt(
                        &draft.text,
                        curvebook_tools::unit_expr::UnitExprOptions {
                            locale: dec_locale,
                            default_unit: curvebook_tools::unit_expr::DimensionUnit::Points,
                            dpi: 96.0,
                        },
                    )
                    .ok()
                    .filter(|v| v.is_finite())
                })
                .flatten();
            if escape_pressed {
                ui.memory_mut(|m| m.surrender_focus(edit_id));
                ui.ctx().data_mut(|d| d.remove_temp::<DimTextDraft>(draft_key));
                (false, false, false, false, true)
            } else if enter_pressed || (!was_just_opened && resp.lost_focus()) {
                if let Some(v) = parsed {
                    *value = v.clamp_or_lo(24.0, 2000.0);
                    changed = true;
                }
                ui.memory_mut(|m| m.surrender_focus(edit_id));
                ui.ctx().data_mut(|d| d.remove_temp::<DimTextDraft>(draft_key));
                (false, false, false, true, false)
            } else {
                if let Some(v) = parsed {
                    *value = v.clamp_or_lo(24.0, 2000.0);
                }
                crate::egui_shell::insert_temp_gc(ui.ctx(), draft_key, draft);
                (false, false, true, false, false)
            }
        } else {
            let (box_rect, resp) = ui.allocate_exact_size(spin_size, if enabled { egui::Sense::click_and_drag() } else { egui::Sense::hover() });
            let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal) } else { resp };
            let radius = egui::CornerRadius::same(tokens.metrics.radius_sm);
            let hovered = enabled && resp.hovered();
            let fill = if !enabled {
                tokens.surface_recessed
            } else if hovered || resp.dragged() {
                tokens.hover_bg
            } else {
                tokens.input_bg
            };
            let border_col = if !enabled {
                tokens.divider
            } else if resp.dragged() {
                tokens.accent
            } else {
                tokens.input_border
            };
            ui.painter().rect(box_rect, radius, fill, egui::Stroke::new(tokens.metrics.stroke_thin_pt, border_col), egui::StrokeKind::Inside);
            let fg = if enabled { tokens.text_primary } else { tokens.text_disabled };
            ui.painter().text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("{:.0} pt", *value),
                egui::FontId::proportional(tokens.metrics.font_ui_small_pt),
                fg,
            );
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, enabled, a11y_label));
            let spin_disabled_reason = effective_disabled_reason(enabled, spec.disabled_reason, tokens.locale);
            let resp = if let Some(reason) = spin_disabled_reason {
                crate::egui_shell::ui_kit::show_tooltip(
                    &resp,
                    tokens,
                    crate::egui_shell::ui_kit::TooltipSpec::new(a11y_label).with_disabled_reason(reason),
                )
            } else {
                resp
            };
            if box_rect.intersect(vis_clip).is_positive() {
                crate::egui_shell::form_ctx::FormCtx::workspace(ui, tokens, sctx.meta).record_visible(
                    &resp,
                    crate::egui_shell::FrameInspectEntryInput::new(widget_id, "spinbutton", a11y_label)
                        .command_id(Some("layout.setSpec"))
                        .value(Some(json!({ payload_key: *value, "panel_index": target_panel_idx })))
                        .enabled(enabled)
                        .disabled_reason(spin_disabled_reason),
                );
            }

            let mut is_dragged = false;
            let mut is_drag_stopped = false;
            let mut started_edit = false;
            if enabled {
                if resp.dragged() {
                    let dx = f64::from(resp.drag_delta().x);
                    if dx.abs() > 0.0 {
                        *value = (*value + dx).clamp_or_lo(24.0, 2000.0);
                        changed = true;
                    }
                    is_dragged = true;
                } else if resp.drag_stopped() {
                    is_drag_stopped = true;
                } else if resp.clicked() {
                    let init = format!("{:.0}", *value);
                    crate::egui_shell::insert_temp_gc(
                        ui.ctx(),
                        draft_key,
                        DimTextDraft { text: init.clone(), opened_text: init, edited: false, needs_focus: true },
                    );
                    started_edit = true;
                    ui.ctx().request_repaint();
                }
            }
            (is_dragged, is_drag_stopped, started_edit, false, false)
        };

        let inc_resp = render_stepper_cap_button(
            ui,
            sctx,
            &StepperCapSpec {
                vis_clip,
                widget_id: &inc_wid,
                glyph: "+",
                a11y_label,
                size: step_btn_size,
                enabled: inc_enabled,
                disabled_reason: inc_reason,
            },
        );
        if inc_enabled && inc_resp.clicked() {
            *value = (*value + step_pt).clamp_or_lo(24.0, 2000.0);
            ui.ctx().data_mut(|d| d.remove_temp::<DimTextDraft>(draft_key));
            changed = true;
        }

        Some(DimStepperResult { changed, dragged, drag_stopped, editing, lost_focus, cancelled })
    })
    .inner
}

fn render_stepper_cap_button(ui: &mut egui::Ui, sctx: &mut StudioCtx<'_>, spec: &StepperCapSpec<'_>) -> egui::Response {
    let tokens = sctx.tokens;
    let enabled = spec.enabled;
    let (rect, resp) = ui.allocate_exact_size(spec.size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let fill = if !enabled {
        tokens.surface_recessed
    } else if pressed {
        tokens.pressed_bg
    } else if hovered {
        tokens.hover_bg
    } else {
        tokens.button_bg
    };
    let border = if !enabled {
        tokens.divider
    } else if hovered || pressed {
        tokens.accent
    } else {
        tokens.input_border
    };
    let fg = if enabled { tokens.text_primary } else { tokens.text_disabled };
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(tokens.metrics.radius_sm),
        fill,
        egui::Stroke::new(tokens.metrics.stroke_thin_pt, border),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, spec.glyph, egui::FontId::proportional(tokens.metrics.font_ui_body_pt), fg);
    let ak_lbl = format!("{} ({})", spec.a11y_label, spec.glyph);
    let ak_clone = ak_lbl.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_clone.clone()));
    let eff_disabled_reason = effective_disabled_reason(enabled, spec.disabled_reason, tokens.locale);
    let resp = if let Some(reason) = eff_disabled_reason {
        crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(&ak_lbl).with_disabled_reason(reason))
    } else {
        resp
    };
    let clipped = rect.intersect(spec.vis_clip);
    if clipped.is_positive() && clipped.height() >= 20.0 && clipped.width() >= 20.0 {
        crate::egui_shell::form_ctx::FormCtx::workspace(ui, tokens, sctx.meta).record_visible(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new(spec.widget_id, "button", &ak_lbl)
                .command_id(Some("layout.setSpec"))
                .enabled(enabled)
                .disabled_reason(eff_disabled_reason),
        );
    }
    resp
}

fn render_selected_panel_bounds_controls(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ls: &LayoutSheet,
    target_panel_idx: usize,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
) {
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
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
    let aligned_grid_locks_size = matches!(item, LayoutItem::LiveGraph { .. })
        && !matches!(ls.spec.style_profile, curvebook_doc::FigureStyleProfile::LegacyV1)
        && ls.spec.protrusion_grid.enabled;
    let enabled = ctx_in.enabled && !aligned_grid_locks_size;
    let size_disabled_reason =
        (ctx_in.enabled && aligned_grid_locks_size).then_some(tr(ctx_in.tokens.locale, "tooltip.studio.layout.disabled.aligned_grid_size"));
    let will_discard = ui.ctx().will_discard();
    let matching_draft = state.layout.panel_size_draft.as_ref().filter(|d| enabled && d.sheet_id == ls.id && d.item_id == item_id).cloned();
    if !will_discard && matching_draft.is_none() && state.layout.panel_size_draft.is_some() {
        flush_existing_draft(state, intents);
    }

    let locale = ctx_in.tokens.locale;
    studio_subheader_with_tooltip(
        ui,
        ctx_in.tokens,
        tr(locale, "inspector.layout.selected_panel_size"),
        tr(locale, "tooltip.studio.layout.panel_size"),
    );
    let mut w_pt = matching_draft.as_ref().map_or(bounds.width, |d| d.width_pt);
    let mut h_pt = matching_draft.as_ref().map_or(bounds.height, |d| d.height_pt);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let (w_sized, h_sized) = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut sctx = StudioCtx::new(ctx_in.tokens, meta);
            let w_res = render_panel_dim_drag_row(
                ui,
                &mut sctx,
                &app.locale_preset,
                &PanelDimRowSpec {
                    vis_clip,
                    layout_id: ls.id.as_str(),
                    short_label: "W",
                    a11y_label: tr(locale, "inspector.layout.panel_width"),
                    widget_id: "inspector.layout.panel.width_pt",
                    payload_key: "width_pt",
                    target_panel_idx,
                    enabled,
                    disabled_reason: size_disabled_reason,
                },
                &mut w_pt,
            );
            let h_res = render_panel_dim_drag_row(
                ui,
                &mut sctx,
                &app.locale_preset,
                &PanelDimRowSpec {
                    vis_clip,
                    layout_id: ls.id.as_str(),
                    short_label: "H",
                    a11y_label: tr(locale, "inspector.layout.panel_height"),
                    widget_id: "inspector.layout.panel.height_pt",
                    payload_key: "height_pt",
                    target_panel_idx,
                    enabled,
                    disabled_reason: size_disabled_reason,
                },
                &mut h_pt,
            );
            (w_res, h_res)
        })
        .inner;

    // Preview live during drag/edit and commit a single `layout.setSpec` on drag release, Enter, or
    // focus loss so multi-frame drags produce 1 undo entry and 1 recovery checkpoint (`GAP-07-06`).
    // Never clamp untouched saved panel bounds (< 24 pt or > 2000 pt) on unedited focus/blur;
    // `render_panel_dim_drag_row` already clamps `*value` on every actual drag, step, or typed edit.
    let w_dragging = enabled && w_sized.as_ref().is_some_and(|r| r.dragged);
    let h_dragging = enabled && h_sized.as_ref().is_some_and(|r| r.dragged);
    let w_editing = enabled && w_sized.as_ref().is_some_and(|r| r.editing);
    let h_editing = enabled && h_sized.as_ref().is_some_and(|r| r.editing);
    let w_changed = enabled && w_sized.as_ref().is_some_and(|r| r.changed);
    let h_changed = enabled && h_sized.as_ref().is_some_and(|r| r.changed);
    let was_dragging_w = matching_draft.as_ref().is_some_and(|d| d.dragging_w);
    let was_dragging_h = matching_draft.as_ref().is_some_and(|d| d.dragging_h);
    let was_editing_w = matching_draft.as_ref().is_some_and(|d| d.editing_w);
    let was_editing_h = matching_draft.as_ref().is_some_and(|d| d.editing_h);

    let w_finished = enabled
        && (w_sized.as_ref().is_some_and(|r| r.drag_stopped)
            || (was_dragging_w && !w_dragging)
            || w_sized.as_ref().is_some_and(|r| r.lost_focus)
            || (was_editing_w && !w_editing));
    let h_finished = enabled
        && (h_sized.as_ref().is_some_and(|r| r.drag_stopped)
            || (was_dragging_h && !h_dragging)
            || h_sized.as_ref().is_some_and(|r| r.lost_focus)
            || (was_editing_h && !h_editing));
    let w_cancelled = enabled && w_sized.as_ref().is_some_and(|r| r.cancelled);
    let h_cancelled = enabled && h_sized.as_ref().is_some_and(|r| r.cancelled);
    let instant_w = w_changed && !w_dragging && !w_editing;
    let instant_h = h_changed && !h_dragging && !h_editing;

    let escape_cancelled =
        (w_finished || h_finished) && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape);
    if w_cancelled || h_cancelled || escape_cancelled {
        set_studio_panel_size_preview(ui.ctx(), None);
        if !will_discard {
            state.layout.panel_size_draft = None;
        }
    } else if w_dragging || h_dragging || w_editing || h_editing {
        let next_w = if w_dragging || w_editing || w_changed { w_pt } else { matching_draft.as_ref().map_or(bounds.width, |d| d.width_pt) };
        let next_h = if h_dragging || h_editing || h_changed { h_pt } else { matching_draft.as_ref().map_or(bounds.height, |d| d.height_pt) };
        set_studio_panel_size_preview(ui.ctx(), Some((ls.id.clone(), target_panel_idx, next_w, next_h)));
        if !will_discard {
            state.layout.panel_size_draft = Some(LayoutPanelSizeDraft {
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
        let commit_w = if (w_finished && (w_changed || was_dragging_w)) || instant_w {
            w_pt
        } else if w_finished {
            bounds.width
        } else {
            matching_draft.as_ref().map_or(bounds.width, |d| d.width_pt)
        };
        let commit_h = if (h_finished && (h_changed || was_dragging_h)) || instant_h {
            h_pt
        } else if h_finished {
            bounds.height
        } else {
            matching_draft.as_ref().map_or(bounds.height, |d| d.height_pt)
        };
        set_studio_panel_size_preview(ui.ctx(), None);
        if !will_discard {
            state.layout.panel_size_draft = None;
        }
        if (commit_w - bounds.width).abs() > 1e-6 || (commit_h - bounds.height).abs() > 1e-6 {
            let mut next_items = state.overlay_layout_items(app.document(), ls);
            if let Some(it) = next_items.iter_mut().find(|it| it.id() == item_id)
                && let Some(b) = layout_item_bounds_mut_ref(it)
            {
                b.width = commit_w;
                b.height = commit_h;
            }
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": next_items } }));
        }
    } else {
        set_studio_panel_size_preview(ui.ctx(), None);
        if !will_discard {
            state.layout.panel_size_draft = None;
        }
    }
}

#[cfg(test)]
#[path = "page_layout_tests.rs"]
mod tests;
