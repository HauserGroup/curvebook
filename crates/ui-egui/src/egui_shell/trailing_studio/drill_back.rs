//! Data Point Drill-Back studio surface.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use curvebook_doc::{GraphSheet, SourceCellId};
use curvebook_tools::GridCellCoord;
use egui::Stroke;
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent, widgets};
use crate::i18n::tr;

use super::helpers::{StudioButtonSpec, studio_full_button};
use super::{TrailingStudioContext, TrailingStudioEguiState};

#[derive(Clone)]
struct CachedDrillBackIndex {
    scene: Weak<curvebook_chart::ChartScene>,
    cell_map: Arc<HashMap<SourceCellId, usize>>,
}

fn lookup_drilled_point<'a>(
    ctx: &egui::Context,
    sheet_id: &curvebook_doc::SheetId,
    scene: &'a Arc<curvebook_chart::ChartScene>,
    brushed: &SourceCellId,
) -> Option<&'a curvebook_chart::PlottedPointMeta> {
    let scene_weak = Arc::downgrade(scene);
    let cache_id = egui::Id::unique(("cb_drill_back_cell_index", sheet_id.as_str()));
    crate::egui_shell::keep_alive_temp::<CachedDrillBackIndex>(ctx, cache_id);
    let cell_map = ctx.data_mut(|d| {
        if let Some(cached) = d.get_temp::<CachedDrillBackIndex>(cache_id)
            && cached.scene.strong_count() > 0
            && Weak::ptr_eq(&cached.scene, &scene_weak)
        {
            return Arc::clone(&cached.cell_map);
        }
        let mut map = HashMap::with_capacity(scene.plotted_points.len());
        for (idx, pt) in scene.plotted_points.iter().enumerate() {
            map.entry(pt.source_cell.clone()).or_insert(idx);
        }
        let arc = Arc::new(map);
        d.insert_temp(cache_id, CachedDrillBackIndex { scene: scene_weak, cell_map: Arc::clone(&arc) });
        arc
    });
    let &idx = cell_map.get(brushed)?;
    scene.plotted_points.get(idx)
}

pub(super) fn render_data_point_drill_back_studio(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let doc = app.document();

    let back_lbl = format!("← {}", tr(locale, "inspector.drill_back.back"));
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: &back_lbl,
            tooltip: tr(locale, "studio.tip.drill_clear"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.drill_back.back",
            command_id: None,
            disabled_reason: None,
        },
    ) {
        intents.push(UiIntent::ClearBrush);
    }

    let Some(brushed) = app.brushed_cell.clone() else {
        widgets::dim_name(ui, tr(locale, "inspector.drill_back.empty_hint"));
        return;
    };

    let _ = state;
    let scene_opt = crate::egui_shell::canvas_view::resolve_cached_scene(ui.ctx(), app, &gs.id, "canvas");
    let matched_pt = scene_opt.as_ref().and_then(|scene| lookup_drilled_point(ui.ctx(), &gs.id, scene, &brushed));
    let brushed_on_graph = matched_pt.is_some()
        || gs.spec.primary_source_sheet_id == brushed.sheet_id
        || gs.spec.series.iter().any(|s| s.source_sheet_id == brushed.sheet_id);

    let src_ds = doc.data_sheet(&brushed.sheet_id);
    let src_title = src_ds.map_or(brushed.sheet_id.as_str(), |d| d.title.as_str());
    let cell_opt = src_ds.and_then(|d| d.cell(curvebook_doc::CellCoord::new(brushed.row, brushed.col, brushed.subcol)));
    let currently_excluded = cell_opt.is_some_and(|c| c.excluded);
    let raw_val = cell_opt.map_or(String::from("—"), |c| match &c.value {
        curvebook_doc::CellValue::Empty => String::from(tr(locale, "inspector.drill_back.empty_cell")),
        curvebook_doc::CellValue::Number(_) | curvebook_doc::CellValue::Text(_) => crate::grid_view::format_cell_display(c, &app.locale_preset),
    });

    ui.add_space(4.0);
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(1.0, tokens.divider))
        .corner_radius(f32::from(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            let body = tokens.metrics.font_ui_body_pt;
            ui.label(egui::RichText::new(src_title).font(super::super::fonts::section_heading_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
            ui.label(
                egui::RichText::new(format!(
                    "{} {}  •  {} {}  •  {} {}",
                    tr(locale, "inspector.drill_back.row"),
                    brushed.row + 1,
                    tr(locale, "inspector.drill_back.col"),
                    brushed.col + 1,
                    tr(locale, "inspector.drill_back.subcol"),
                    brushed.subcol + 1,
                ))
                .size(body)
                .color(tokens.text_primary),
            );
            ui.label(egui::RichText::new(format!("{}: {raw_val}", tr(locale, "inspector.value"))).size(body).color(tokens.text_primary));
            if let Some(pt) = matched_pt {
                ui.label(
                    egui::RichText::new(format!("{}: {}", tr(locale, "inspector.graph.series"), pt.series_label)).size(body).color(tokens.text_muted),
                );
                ui.label(egui::RichText::new(pt.value_summary.as_str()).size(body).color(tokens.text_primary));
                let coords = crate::grid_view::localize_decimal_str(format!("({:.1}, {:.1})", pt.center_pt.x, pt.center_pt.y), &app.locale_preset);
                ui.label(
                    egui::RichText::new(format!("{}: {coords} pt", tr(locale, "inspector.graph.tab.canvas")))
                        .size(tokens.metrics.font_ui_small_pt)
                        .color(tokens.text_muted),
                );
            }
            if !brushed_on_graph {
                ui.label(egui::RichText::new(tr(locale, "inspector.drill_back.not_plotted")).size(body).color(tokens.text_muted));
            }
            if currently_excluded {
                ui.label(egui::RichText::new(tr(locale, "inspector.drill_back.excluded_status")).size(body).strong().color(tokens.link_red));
            }
        });

    ui.add_space(6.0);
    let src_exists = src_ds.is_some();
    let ds_frozen = src_ds.is_some_and(|d| d.frozen);
    let exclude_lbl =
        if currently_excluded { tr(locale, "inspector.drill_back.include_point") } else { tr(locale, "inspector.drill_back.exclude_point") };
    let exclude_enabled = ctx_in.enabled && src_exists && !ds_frozen;
    let exclude_disabled_reason = if !src_exists {
        Some(tr(locale, "studio.disabled.source_sheet_missing"))
    } else if ds_frozen {
        Some(tr(locale, "studio.disabled.source_sheet_frozen"))
    } else {
        None
    };
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: exclude_lbl,
            tooltip: if currently_excluded { tr(locale, "studio.tip.drill_include") } else { tr(locale, "studio.tip.drill_exclude") },
            selected: currently_excluded,
            pick_one: false,
            enabled: exclude_enabled,
            primary: false,
            widget_id: "inspector.drill_back.toggle_exclude",
            command_id: Some("table.excludeCells"),
            disabled_reason: exclude_disabled_reason,
        },
    ) {
        intents.push_engine(
            "table.excludeCells",
            json!({
                "sheet_id": brushed.sheet_id.as_str(),
                "row": brushed.row,
                "col": brushed.col,
                "subcol": brushed.subcol,
                "excluded": !currently_excluded,
            }),
        );
    }

    let resolved_series_idx = brushed_on_graph
        .then(|| {
            gs.spec.series.iter().position(|s| s.source_sheet_id == brushed.sheet_id && s.data_set_index == brushed.col).or_else(|| {
                gs.spec.series.iter().position(|s| {
                    s.data_set_index == brushed.col
                        && doc.result_sheet(&s.source_sheet_id).is_some_and(|rs| rs.analysis.source_sheet_id.as_ref() == Some(&brushed.sheet_id))
                })
            })
        })
        .flatten();
    let format_enabled = ctx_in.enabled && resolved_series_idx.is_some();
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(locale, "inspector.drill_back.format_point"),
            tooltip: tr(locale, "studio.tip.drill_format_point"),
            selected: false,
            pick_one: false,
            enabled: format_enabled,
            primary: false,
            widget_id: "inspector.drill_back.format_point",
            command_id: Some("ui.formatPoints.open"),
            disabled_reason: (ctx_in.enabled && resolved_series_idx.is_none()).then_some(tr(locale, "studio.disabled.brushed_not_on_graph")),
        },
    ) && let Some(series_idx) = resolved_series_idx
    {
        let subcol_count = src_ds.map_or(1, |d| crate::grid_view::data_set_subcolumn_count(&d.archetype, brushed.col));
        let mut pt_obj = json!({
            "series_index": series_idx,
            "point_index": brushed.row,
        });
        if subcol_count > 1
            && let Some(map) = pt_obj.as_object_mut()
        {
            map.insert(String::from("subcol"), json!(brushed.subcol));
        }
        intents.push_ui(
            "ui.formatPoints.open",
            json!({
                "sheet_id": gs.id.as_str(),
                "points": [pt_obj],
            }),
        );
    }

    ui.add_space(4.0);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(tokens.locale, "inspector.drill_back.go"),
            tooltip: tr(locale, "studio.tip.drill_jump"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled && src_exists,
            primary: true,
            widget_id: "inspector.drill_back.jump",
            command_id: Some("sheet.select"),
            disabled_reason: (!src_exists).then_some(tr(locale, "studio.disabled.source_sheet_missing")),
        },
    ) {
        intents.push_engine("sheet.select", json!({ "sheet_id": brushed.sheet_id.as_str() }));
        intents.push(UiIntent::SelectGridCell {
            sheet_id: Some(brushed.sheet_id.clone()),
            coord: GridCellCoord::new(brushed.row, brushed.col, brushed.subcol),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use curvebook_chart::{ChartScene, PlottedPointMeta, PointPt};
    use curvebook_doc::{SheetId, SourceCellId};

    use super::{CachedDrillBackIndex, lookup_drilled_point};

    fn scene_with_point(x: f64, y: f64, cell: SourceCellId) -> Arc<ChartScene> {
        let mut scene = ChartScene::new("gs-aba", "ABA", 360.0, 260.0, None);
        scene.plotted_points.push(PlottedPointMeta {
            center_pt: PointPt::new(x, y),
            radius_pt: 3.0,
            source_cell: cell,
            series_label: String::from("S1"),
            value_summary: format!("{y}"),
        });
        Arc::new(scene)
    }

    #[test]
    fn hv296_drill_back_cache_uses_weak_scene_identity_and_gc_evicts_when_omitted() {
        let ctx = egui::Context::default();
        crate::egui_shell::EguiMemoryGc::ensure_registered(&ctx);
        let sheet = SheetId::from("gs-aba");
        let cell_a = SourceCellId { sheet_id: SheetId::from("ds-1"), row: 0, col: 0, subcol: 0 };
        let cell_b = SourceCellId { sheet_id: SheetId::from("ds-1"), row: 1, col: 0, subcol: 0 };
        let cache_id = egui::Id::unique(("cb_drill_back_cell_index", sheet.as_str()));

        // Frame 1: populate cache for scene 1, then drop scene 1 and allocate scene 2.
        let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let s1 = scene_with_point(1.0, 2.0, cell_a.clone());
            assert_eq!(lookup_drilled_point(ui.ctx(), &sheet, &s1, &cell_a).map(|p| p.center_pt.y), Some(2.0));
            drop(s1);
            let s2 = scene_with_point(3.0, 9.0, cell_b.clone());
            assert_eq!(lookup_drilled_point(ui.ctx(), &sheet, &s2, &cell_b).map(|p| p.center_pt.y), Some(9.0));
            assert!(lookup_drilled_point(ui.ctx(), &sheet, &s2, &cell_a).is_none());
        });
        out1.textures_delta.clear();
        assert!(ctx.data(|d| d.get_temp::<CachedDrillBackIndex>(cache_id)).is_some());

        // Frame 2: omit lookup -> EguiMemoryGc sweeps CachedDrillBackIndex at end of frame 2.
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        out2.textures_delta.clear();
        assert!(ctx.data(|d| d.get_temp::<CachedDrillBackIndex>(cache_id)).is_none());
    }
}
