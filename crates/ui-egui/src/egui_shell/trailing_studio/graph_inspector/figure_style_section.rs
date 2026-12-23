//! Graph-level `FigureStyle` override and reset section (`F2.7`) rendered inside
//! the Graph Inspector `Canvas` tab.

use curvebook_doc::{FigureStyle, FigureStyleProfile, GraphKind, GraphSheet};
use curvebook_math::SafeClamp;
use egui::Id;
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::helpers::{
    StudioButtonSpec, effective_disabled_reason, studio_disclosure_button_with_tooltip, studio_full_button, studio_subheader_with_tooltip,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};

fn fs_spinner_state(ui: &egui::Ui, sheet_id: &str, field: &str) -> ScrubUnitFieldState {
    let id = Id::unique(("graph_figure_style_spinner", sheet_id, field));
    ui.ctx().data(|d| d.get_temp::<ScrubUnitFieldState>(id)).unwrap_or_else(|| ScrubUnitFieldState::new(ScrubUnitKind::Points))
}

fn save_fs_spinner_state(ui: &egui::Ui, sheet_id: &str, field: &str, st: ScrubUnitFieldState) {
    crate::egui_shell::insert_temp_gc(ui.ctx(), Id::unique(("graph_figure_style_spinner", sheet_id, field)), st);
}

struct StyleRoleSpinnerSpec<'a> {
    field: &'a str,
    widget_id: &'a str,
    label_key: &'a str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
}

fn render_style_role_spinner(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    spec: StyleRoleSpinnerSpec<'_>,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    apply: impl FnOnce(&mut FigureStyle, f64),
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let mut st = fs_spinner_state(ui, gs.id.as_str(), spec.field);
    let cfg = ScrubUnitFieldConfig {
        command_id: Some("graph.setSpec"),
        step_per_pt: spec.step,
        decimals: spec.decimals,
        enabled: ctx_in.enabled,
        disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
        allow_unit_switch: false,
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new(spec.widget_id, tr(locale, spec.label_key), spec.min, spec.max)
    };
    let out = render_scrub_unit_field(ui, spec.value, &mut st, cfg, tokens, meta);
    save_fs_spinner_state(ui, gs.id.as_str(), spec.field, st);
    if let Some(next_val) = out.committed_value.map(|v| v.clamp_or_lo(spec.min, spec.max))
        && (next_val - spec.value).abs() > 1e-6
    {
        let mut next_style = gs.spec.figure_style.clone();
        apply(&mut next_style, next_val);
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "figure_style": next_style } }));
    }
}

pub(super) fn render_figure_style_section(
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
    let gap = tokens.metrics.space_xs;

    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(gap);

    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        (
            "inspector.graph.figure_style.toggle",
            tr(locale, "inspector.graph.figure_style.heading"),
            Some(tr(locale, "inspector.graph.figure_style.tooltip")),
        ),
        state.graph_inspector.figure_style_open,
        ctx_in.enabled,
    ) {
        state.graph_inspector.figure_style_open = !state.graph_inspector.figure_style_open;
    }

    if !state.graph_inspector.figure_style_open {
        return;
    }

    ui.add_space(gap);
    let profile_key = match gs.spec.figure_style.profile {
        FigureStyleProfile::UnifiedV1 => "inspector.graph.figure_style.profile_unified",
        FigureStyleProfile::LegacyV1 => "inspector.graph.figure_style.profile_legacy",
    };
    widgets::dim_name(ui, tr(locale, profile_key));

    if gs.spec.figure_style.profile == FigureStyleProfile::LegacyV1 {
        ui.add_space(gap);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.figure_style.upgrade_unified",
                tr(locale, "inspector.graph.figure_style.upgrade_unified"),
                tr(locale, "inspector.graph.figure_style.upgrade_unified.tooltip"),
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.updateFigureStyle")),
        ) {
            intents.push_engine("graph.updateFigureStyle", json!({ "sheet_id": gs.id.as_str() }));
        }
    }

    let resolved = curvebook_chart::resolve_figure_style(app.document(), &gs.spec);

    // Sub-group 1: Typography roles (`I5.8`).
    ui.add_space(tokens.metrics.space_sm);
    studio_subheader_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.figure_style.typography"),
        tr(locale, "inspector.graph.figure_style.tooltip"),
    );
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "title_pt",
            widget_id: "inspector.graph.figure_style.title_pt",
            label_key: "inspector.graph.figure_style.title_pt",
            value: resolved.title_pt,
            min: 6.0,
            max: 48.0,
            step: 0.5,
            decimals: 1,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.type_roles.title_pt = Some(v),
    );
    ui.add_space(gap);
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "legend_pt",
            widget_id: "inspector.graph.figure_style.legend_pt",
            label_key: "inspector.graph.figure_style.legend_pt",
            value: resolved.legend_pt,
            min: 4.0,
            max: 36.0,
            step: 0.5,
            decimals: 1,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.type_roles.legend_pt = Some(v),
    );
    ui.add_space(gap);
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "annotation_pt",
            widget_id: "inspector.graph.figure_style.annotation_pt",
            label_key: "inspector.graph.figure_style.annotation_pt",
            value: resolved.annotation_pt,
            min: 4.0,
            max: 36.0,
            step: 0.5,
            decimals: 1,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.type_roles.annotation_pt = Some(v),
    );

    // Sub-group 2: Strokes & Markers (`I5.8`).
    ui.add_space(tokens.metrics.space_sm);
    studio_subheader_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.figure_style.strokes_markers"),
        tr(locale, "inspector.graph.figure_style.tooltip"),
    );
    // `CB-1518`: `stroke_roles.axis_pt` drives Parts-of-Whole axis strokes; XY/Column/Grouped axes
    // use per-axis `AxisSpec.stroke_width_pt`, so hide `axis_pt` where it has no effect on axes.
    if matches!(gs.spec.kind, GraphKind::PartsOfWhole) {
        render_style_role_spinner(
            ui,
            gs,
            StyleRoleSpinnerSpec {
                field: "axis_pt",
                widget_id: "inspector.graph.figure_style.axis_pt",
                label_key: "inspector.graph.figure_style.axis_pt",
                value: resolved.axis_pt,
                min: 0.25,
                max: 6.0,
                step: 0.25,
                decimals: 2,
            },
            ctx_in,
            meta,
            intents,
            |fs, v| fs.stroke_roles.axis_pt = Some(v),
        );
        ui.add_space(gap);
    }
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "data_line_pt",
            widget_id: "inspector.graph.figure_style.data_line_pt",
            label_key: "inspector.graph.figure_style.data_line_pt",
            value: resolved.data_line_pt,
            min: 0.25,
            max: 6.0,
            step: 0.25,
            decimals: 2,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.stroke_roles.data_line_pt = Some(v),
    );
    ui.add_space(gap);
    let fit_curve_value = if matches!(gs.spec.kind, GraphKind::Xy) { resolved.resolve_xy_fit_curve_pt() } else { resolved.fit_curve_pt };
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "fit_curve_pt",
            widget_id: "inspector.graph.figure_style.fit_curve_pt",
            label_key: "inspector.graph.figure_style.fit_curve_pt",
            value: fit_curve_value,
            min: 0.25,
            max: 6.0,
            step: 0.25,
            decimals: 2,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.stroke_roles.fit_curve_pt = Some(v),
    );
    ui.add_space(gap);
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "error_bar_pt",
            widget_id: "inspector.graph.figure_style.error_bar_pt",
            label_key: "inspector.graph.figure_style.error_bar_pt",
            value: resolved.error_bar_pt,
            min: 0.25,
            max: 6.0,
            step: 0.25,
            decimals: 2,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.stroke_roles.error_bar_pt = Some(v),
    );
    ui.add_space(gap);
    render_style_role_spinner(
        ui,
        gs,
        StyleRoleSpinnerSpec {
            field: "marker_diameter_pt",
            widget_id: "inspector.graph.figure_style.marker_diameter_pt",
            label_key: "inspector.graph.figure_style.marker_diameter_pt",
            value: resolved.marker_diameter_pt,
            min: 1.0,
            max: 24.0,
            step: 0.5,
            decimals: 1,
        },
        ctx_in,
        meta,
        intents,
        |fs, v| fs.marker_role.diameter_pt = Some(v),
    );

    ui.add_space(tokens.metrics.space_sm);
    let has_overrides = gs.spec.figure_style.has_overrides();
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.figure_style.reset",
            tr(locale, "inspector.graph.figure_style.reset"),
            tr(locale, "inspector.graph.figure_style.reset.tooltip"),
            ctx_in.enabled && has_overrides,
        )
        .with_command_id(Some("graph.setSpec"))
        .with_disabled_reason((ctx_in.enabled && !has_overrides).then_some(tr(locale, "inspector.graph.figure_style.reset.disabled"))),
    ) {
        let clean_style = match gs.spec.figure_style.profile {
            FigureStyleProfile::UnifiedV1 => FigureStyle::unified_v1(),
            FigureStyleProfile::LegacyV1 => FigureStyle::legacy_v1(),
        };
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "figure_style": clean_style } }));
    }
}

#[cfg(test)]
mod tests {
    use super::render_figure_style_section;
    use crate::UiApp;
    use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
    use curvebook_doc::{
        ColumnDesignHint, ColumnTable, DataSheet, GraphKind, GraphSheet, PartsOfWholeTable, ProjectDocument, SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_engine::Session;

    fn render_section_meta(app: &UiApp, gs: &GraphSheet) -> FrameInspectMeta {
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = TrailingStudioEguiState::default();
        state.graph_inspector.figure_style_open = true;
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let ctx_in = TrailingStudioContext {
            tokens: &tokens,
            layout: tokens.metrics.solve_shell_layout(curvebook_ui_kit::ShellLayoutInput {
                viewport_w_pt: 1280.0,
                viewport_h_pt: 800.0,
                empty_workspace: false,
                navigator_open: true,
                inspector_open: true,
                family_open: false,
                leading_user_collapsed: false,
                trailing_user_collapsed: false,
                leading_width_override_pt: None,
                trailing_width_override_pt: None,
                host_draws_menu_bar: false,
                is_rtl: false,
            }),
            enabled: true,
            focused: true,
            selected_panel_index: None,
            selected_graph_annotation: None,
        };
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(360.0, 900.0))), ..Default::default() },
            |ui| {
                render_figure_style_section(ui, app, gs, &mut state, ctx_in, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();
        meta
    }

    #[test]
    fn cb_1518_xy_fit_curve_uses_resolved_xy_value_and_axis_pt_only_on_parts_of_whole() {
        let mut doc = ProjectDocument::new("FigureStyle").unwrap();
        let xy_ds = DataSheet::new("ds-xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(1), 1, 3).unwrap())).unwrap();
        let mut xy_gs = GraphSheet::new_uninitialized_for_data("g-xy", &xy_ds).unwrap();
        xy_gs.initialized = true;
        xy_gs.spec.kind = GraphKind::Xy;

        let col_ds = DataSheet::new(
            "ds-col",
            "Col",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap()),
        )
        .unwrap();
        let mut col_gs = GraphSheet::new_uninitialized_for_data("g-col", &col_ds).unwrap();
        col_gs.initialized = true;
        col_gs.spec.kind = GraphKind::Column;

        let pow_ds = DataSheet::new("ds-pow", "PoW", TableArchetype::PartsOfWhole(PartsOfWholeTable::new(1, 3).unwrap())).unwrap();
        let mut pow_gs = GraphSheet::new_uninitialized_for_data("g-pow", &pow_ds).unwrap();
        pow_gs.initialized = true;
        pow_gs.spec.kind = GraphKind::PartsOfWhole;

        for ds in [xy_ds, col_ds, pow_ds] {
            doc.add_data_sheet(ds).unwrap();
        }
        for gs in [xy_gs.clone(), col_gs.clone(), pow_gs.clone()] {
            doc.add_graph_sheet(gs).unwrap();
        }
        let app = UiApp::from_session(Session::from_document(doc));

        let xy_meta = render_section_meta(&app, &xy_gs);
        assert!(xy_meta.find_by_widget_id("inspector.graph.figure_style.axis_pt").is_none(), "XY must hide axis_pt");
        let xy_fit = xy_meta.find_by_widget_id("inspector.graph.figure_style.fit_curve_pt").expect("XY fit_curve_pt");
        let expected_xy_fit = curvebook_chart::resolve_figure_style(app.document(), &xy_gs.spec).resolve_xy_fit_curve_pt();
        assert!((expected_xy_fit - 1.75).abs() < 1e-6);
        let fit_val = xy_fit.value.as_ref().and_then(|v| v.get("value")).and_then(serde_json::Value::as_f64);
        assert_eq!(fit_val, Some(expected_xy_fit), "XY fit_curve_pt must display resolved XY width ({expected_xy_fit} pt), got {:?}", xy_fit.value);

        let col_meta = render_section_meta(&app, &col_gs);
        assert!(col_meta.find_by_widget_id("inspector.graph.figure_style.axis_pt").is_none(), "Column must hide axis_pt");

        let pow_meta = render_section_meta(&app, &pow_gs);
        assert!(pow_meta.find_by_widget_id("inspector.graph.figure_style.axis_pt").is_some(), "PartsOfWhole must show axis_pt");
    }
}
