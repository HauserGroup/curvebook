//! Protrusion grid layout (`F6.3`, `F6.6`) and shared page-level legend (`F6.4`)
//! inspector controls rendered inside the Page Layout Composer's `Arrange` section.

use curvebook_doc::{LayoutSheet, SharedLegendPosition};
use curvebook_math::SafeClamp;
use egui::Id;
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, ui_kit};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::TrailingStudioContext;
use super::super::helpers::{StudioCtx, StudioSegmentedOption, StudioSwitchPatchSpec, studio_segmented_patch_row, studio_switch_patch_row};

fn gap_spinner_state(ui: &egui::Ui, key: (&str, &str)) -> ScrubUnitFieldState {
    let id = Id::unique(key);
    ui.ctx().data(|d| d.get_temp::<ScrubUnitFieldState>(id)).unwrap_or_else(|| ScrubUnitFieldState::new(ScrubUnitKind::Points))
}

fn save_gap_spinner_state(ui: &egui::Ui, key: (&str, &str), st: ScrubUnitFieldState) {
    crate::egui_shell::insert_temp_gc(ui.ctx(), Id::unique(key), st);
}

pub(super) fn render_protrusion_grid_and_shared_legend_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    margin_mm: u16,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let spec = &ls.spec;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;

    // Independent horizontal (column) and vertical (row) grid gutters (`F6.3`, `R34.14`).
    if !spec.protrusion_grid.enabled {
        let col_key = ("layout_col_gutter", ls.id.as_str());
        let mut col_st = gap_spinner_state(ui, col_key);
        let col_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.col_gutter", tr(locale, "inspector.layout.protrusion_col_gap"), 0.0, 144.0)
        };
        let col_out = render_scrub_unit_field(ui, spec.col_gutter_pt, &mut col_st, col_cfg, tokens, meta);
        save_gap_spinner_state(ui, col_key, col_st);
        if let Some(next_col) = col_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_col - spec.col_gutter_pt).abs() > 1e-6
        {
            if let Some((rows, cols)) = spec.grid_template
                && !spec.items.is_empty()
            {
                let mut next_spec = spec.clone();
                next_spec.col_gutter_pt = next_col;
                let next_items = super::arrange_layout_grid_items_with_doc(Some(app.document()), &next_spec, rows, cols, margin_mm);
                intents
                    .push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "col_gutter_pt": next_col, "items": next_items } }));
            } else {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "col_gutter_pt": next_col }));
            }
        }

        ui.add_space(gap);
        let row_key = ("layout_row_gutter", ls.id.as_str());
        let mut row_st = gap_spinner_state(ui, row_key);
        let row_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.row_gutter", tr(locale, "inspector.layout.protrusion_row_gap"), 0.0, 144.0)
        };
        let row_out = render_scrub_unit_field(ui, spec.row_gutter_pt, &mut row_st, row_cfg, tokens, meta);
        save_gap_spinner_state(ui, row_key, row_st);
        if let Some(next_row) = row_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_row - spec.row_gutter_pt).abs() > 1e-6
        {
            if let Some((rows, cols)) = spec.grid_template
                && !spec.items.is_empty()
            {
                let mut next_spec = spec.clone();
                next_spec.row_gutter_pt = next_row;
                let next_items = super::arrange_layout_grid_items_with_doc(Some(app.document()), &next_spec, rows, cols, margin_mm);
                intents
                    .push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "row_gutter_pt": next_row, "items": next_items } }));
            } else {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "row_gutter_pt": next_row }));
            }
        }
        ui.add_space(gap);
    }

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.layout.protrusion_grid.enabled",
            tr(locale, "inspector.layout.protrusion_grid"),
            spec.protrusion_grid.enabled,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "studio.tip.layout_protrusion_grid")),
        |next| {
            let mut next_pg = spec.protrusion_grid.clone();
            next_pg.enabled = next;
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "protrusion_grid": next_pg } }));
        },
    );

    if spec.protrusion_grid.enabled {
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.layout.protrusion_grid.tight_fit",
                tr(locale, "inspector.layout.protrusion_tight_fit"),
                spec.protrusion_grid.tight_fit,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "studio.tip.layout_protrusion_tight_fit")),
            |next| {
                let mut next_pg = spec.protrusion_grid.clone();
                next_pg.tight_fit = next;
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "protrusion_grid": next_pg } }));
            },
        );

        ui.add_space(gap);
        let col_key = ("protrusion_col_gap", ls.id.as_str());
        let mut col_st = gap_spinner_state(ui, col_key);
        let col_lbl = tr(locale, "inspector.layout.protrusion_col_gap");
        let col_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.protrusion_grid.col_gap", col_lbl, 0.0, 144.0)
        };
        let cur_col_gap = spec.protrusion_grid.col_gap_pt.unwrap_or(spec.col_gutter_pt);
        let col_out = render_scrub_unit_field(ui, cur_col_gap, &mut col_st, col_cfg, tokens, meta);
        if ctx_in.enabled {
            let _ = ui_kit::show_domain_tooltip(
                &col_out.response,
                tokens,
                col_lbl,
                false,
                ui_kit::TooltipSpec::new(col_lbl).with_summary(tr(locale, "studio.tip.layout_protrusion_grid")),
            );
        }
        save_gap_spinner_state(ui, col_key, col_st);
        if let Some(next_col) = col_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_col - cur_col_gap).abs() > 1e-6
        {
            let mut next_pg = spec.protrusion_grid.clone();
            next_pg.col_gap_pt = None;
            intents.push_engine(
                "layout.setSpec",
                json!({ "sheet_id": ls.id.as_str(), "spec": { "col_gutter_pt": next_col, "protrusion_grid": next_pg } }),
            );
        }

        ui.add_space(gap);
        let row_key = ("protrusion_row_gap", ls.id.as_str());
        let mut row_st = gap_spinner_state(ui, row_key);
        let row_lbl = tr(locale, "inspector.layout.protrusion_row_gap");
        let row_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.protrusion_grid.row_gap", row_lbl, 0.0, 144.0)
        };
        let cur_row_gap = spec.protrusion_grid.row_gap_pt.unwrap_or(spec.row_gutter_pt);
        let row_out = render_scrub_unit_field(ui, cur_row_gap, &mut row_st, row_cfg, tokens, meta);
        if ctx_in.enabled {
            let _ = ui_kit::show_domain_tooltip(
                &row_out.response,
                tokens,
                row_lbl,
                false,
                ui_kit::TooltipSpec::new(row_lbl).with_summary(tr(locale, "studio.tip.layout_protrusion_grid")),
            );
        }
        save_gap_spinner_state(ui, row_key, row_st);
        if let Some(next_row) = row_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_row - cur_row_gap).abs() > 1e-6
        {
            let mut next_pg = spec.protrusion_grid.clone();
            next_pg.row_gap_pt = None;
            intents.push_engine(
                "layout.setSpec",
                json!({ "sheet_id": ls.id.as_str(), "spec": { "row_gutter_pt": next_row, "protrusion_grid": next_pg } }),
            );
        }
    }

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.layout.shared_legend.enabled",
            tr(locale, "inspector.layout.shared_legend"),
            spec.shared_legend.enabled,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "studio.tip.layout_shared_legend")),
        |next| {
            let mut next_sl = spec.shared_legend.clone();
            next_sl.enabled = next;
            if next {
                next_sl.merge = true;
                next_sl.unique = true;
            }
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "shared_legend": next_sl } }));
        },
    );

    if spec.shared_legend.enabled {
        let pos_opts = [
            StudioSegmentedOption::new(
                "inspector.layout.shared_legend.pos.right",
                tr(locale, "inspector.layout.pos_right"),
                SharedLegendPosition::Right,
            ),
            StudioSegmentedOption::new(
                "inspector.layout.shared_legend.pos.bottom",
                tr(locale, "inspector.layout.pos_bottom"),
                SharedLegendPosition::Bottom,
            ),
            StudioSegmentedOption::new("inspector.layout.shared_legend.pos.top", tr(locale, "inspector.layout.pos_top"), SharedLegendPosition::Top),
            StudioSegmentedOption::new(
                "inspector.layout.shared_legend.pos.left",
                tr(locale, "inspector.layout.pos_left"),
                SharedLegendPosition::Left,
            ),
        ];
        let cur_pos = matches!(
            spec.shared_legend.position,
            SharedLegendPosition::Right | SharedLegendPosition::Bottom | SharedLegendPosition::Top | SharedLegendPosition::Left
        )
        .then_some(spec.shared_legend.position);
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &pos_opts,
            cur_pos,
            Some(tr(locale, "studio.tip.layout_shared_legend_pos")),
            ctx_in.enabled,
            |next_pos| {
                let mut next_sl = spec.shared_legend.clone();
                next_sl.position = next_pos;
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "shared_legend": next_sl } }));
            },
        );
    }
}
