//! Per-series appearance controls (regression overlays, symbols, lines, bars, error bars).

use curvebook_doc::{ErrorBarDirection, ErrorBarMetric, GraphKind, GraphicalDataObject, ResultSheet, SeriesSpec};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape};
use egui::Vec2;
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents};
use crate::i18n::{tr, tr_or_fallback};

use super::super::super::helpers::{
    StudioChipSpec, StudioCtx, StudioDropdownOption, StudioEditCtx, StudioMenuPatchSpec, StudioSegmentedOption, StudioSeriesTarget,
    StudioSpinnerKind, StudioSpinnerRowSpec, StudioSwitchPatchSpec, studio_chip, studio_menu_patch_row, studio_section_header_with_tooltip,
    studio_segmented_patch_row, studio_series_spinner_row, studio_switch_patch_row, studio_two_col_row,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::super::GraphInspectorPopup;
use super::{
    SeriesTarget, current_series_line, current_series_marker, push_existing_error_bar_patch, push_existing_series_field, push_series_field,
    series_supports_line, uniform_by, uniform_eb_direction,
};

fn marker_fill_label(locale: &str, mode: MarkerFillMode) -> &'static str {
    match mode {
        MarkerFillMode::Filled => tr(locale, "inspector.graph.fill.filled"),
        MarkerFillMode::Open => tr(locale, "inspector.graph.fill.open"),
        MarkerFillMode::SemiFilledTop => tr(locale, "inspector.graph.fill.semi_top"),
        MarkerFillMode::SemiFilledBottom => tr(locale, "inspector.graph.fill.semi_bottom"),
        MarkerFillMode::SemiFilledLeft => tr(locale, "inspector.graph.fill.semi_left"),
        MarkerFillMode::SemiFilledRight => tr(locale, "inspector.graph.fill.semi_right"),
    }
}

fn line_dash_label(locale: &str, dash: LineDashStyle) -> &'static str {
    match dash {
        LineDashStyle::Solid => tr(locale, "inspector.graph.line_dash.solid"),
        LineDashStyle::Dashed => tr(locale, "inspector.graph.line_dash.dashed"),
        LineDashStyle::Dotted => tr(locale, "inspector.graph.line_dash.dotted"),
        LineDashStyle::LongDash => tr(locale, "inspector.graph.line_dash.long_dash"),
        LineDashStyle::DashDot => tr(locale, "inspector.graph.line_dash.dash_dot"),
        LineDashStyle::DashDotDot => tr(locale, "inspector.graph.line_dash.dash_dot_dot"),
    }
}

fn error_bar_metric_label(locale: &str, metric: Option<ErrorBarMetric>) -> &'static str {
    match metric {
        None => tr(locale, "import_preview.filter.none"),
        Some(ErrorBarMetric::Sd) => "SD",
        Some(ErrorBarMetric::Sem) => "SEM",
        Some(ErrorBarMetric::ConfidenceInterval95) => tr(locale, "inspector.graph.eb.ci95"),
        Some(ErrorBarMetric::InterquartileRange) => "IQR",
        Some(ErrorBarMetric::Range) => tr(locale, "inspector.graph.eb.range"),
        Some(ErrorBarMetric::ExplicitSubcolumns) => tr(locale, "inspector.graph.eb.explicit"),
    }
}

fn is_overlay_eligible_for_series(rs: &ResultSheet, series: &SeriesSpec) -> bool {
    if matches!(rs.status, curvebook_doc::ResultStatus::Failed { .. }) {
        return false;
    }
    let has_non_roc_curve = rs.fitted_curves.iter().any(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC"));
    let kind_ok = crate::egui_shell::dialog_actions::is_xy_overlay_compatible_result(rs)
        || (matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::ImportedSnapshot(_)) && has_non_roc_curve);
    if !kind_ok {
        return false;
    }
    if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| series.source_sheet_id != *src) {
        return false;
    }
    if has_non_roc_curve {
        rs.fitted_curves.iter().any(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC") && fc.data_set_index == series.data_set_index)
    } else if rs.status == curvebook_doc::ResultStatus::Dirty {
        rs.analysis.selected_data_sets.is_empty() || rs.analysis.selected_data_sets.contains(&series.data_set_index)
    } else {
        false
    }
}

fn build_restore_overlay_payload(
    gs_id: &str,
    series_index: usize,
    saved: Option<&curvebook_doc::RegressionOverlaySpec>,
    compatible_fits: &[&ResultSheet],
) -> Option<Value> {
    let valid_saved = saved.filter(|ov| compatible_fits.iter().any(|rs| rs.id == ov.result_sheet_id));
    let mut payload = Map::new();
    payload.insert(String::from("sheet_id"), json!(gs_id));
    payload.insert(String::from("series_index"), json!(series_index));
    if let Some(ov) = valid_saved {
        payload.insert(String::from("result_sheet_id"), json!(ov.result_sheet_id.as_str()));
        payload.insert(String::from("sample_segments"), json!(ov.sample_segments));
        payload.insert(String::from("show_confidence_band"), json!(ov.show_confidence_band));
        payload.insert(String::from("show_prediction_band"), json!(ov.show_prediction_band));
        payload.insert(String::from("shaded_ribbon"), json!(ov.shaded_ribbon));
        return Some(Value::Object(payload));
    }
    let rs = compatible_fits.last()?;
    payload.insert(String::from("result_sheet_id"), json!(rs.id.as_str()));
    payload.insert(String::from("show_confidence_band"), json!(false));
    payload.insert(String::from("show_prediction_band"), json!(false));
    payload.insert(String::from("shaded_ribbon"), json!(false));
    Some(Value::Object(payload))
}

pub(super) fn render_regression_overlay_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, targets, sel_idx, apply_all, .. } = target;
    if gs.spec.kind != GraphKind::Xy {
        return;
    }
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let compatible_fits: Vec<&ResultSheet> = app
        .document()
        .result_sheets
        .iter()
        .filter(|rs| !targets.is_empty() && targets.iter().any(|s| is_overlay_eligible_for_series(rs, s)))
        .collect();
    let any_overlay = targets.iter().any(|s| s.regression_overlay.is_some());
    if !compatible_fits.is_empty() || any_overlay {
        studio_section_header_with_tooltip(
            ui,
            tokens,
            tr(locale, "fg.regression_overlay"),
            None,
            true,
            tr(locale, "tooltip.studio.data.regression_overlay"),
        );
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = Vec2::splat(gap);
            let chip_max_w = row.available_width().max(140.0);
            for (idx, rs) in compatible_fits.iter().enumerate() {
                let mut eligible = targets.iter().filter(|s| is_overlay_eligible_for_series(rs, s)).peekable();
                let selected =
                    eligible.peek().is_some() && eligible.all(|s| s.regression_overlay.as_ref().is_some_and(|o| o.result_sheet_id == rs.id));
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(
                        &format!("inspector.graph.overlay.attach.{idx}"),
                        rs.title(),
                        tr(locale, "studio.tip.attach_overlay"),
                        chip_max_w,
                        ctx_in.enabled,
                    )
                    .with_selected(selected)
                    .with_border(if selected {
                        crate::egui_shell::ui_kit::ButtonBorder::None
                    } else {
                        crate::egui_shell::ui_kit::ButtonBorder::QuietHairline
                    })
                    .with_command_id(Some("graph.setRegressionOverlay")),
                ) {
                    if selected {
                        // `CB-1810`: clear ONLY series using this specific fit result sheet, never
                        // wiping unrelated fits attached to other series when "All series" is active.
                        if apply_all {
                            let matching_cmds: Vec<(String, Value)> = gs
                                .spec
                                .series
                                .iter()
                                .enumerate()
                                .filter(|(_, s)| s.regression_overlay.as_ref().is_some_and(|o| o.result_sheet_id == rs.id))
                                .map(|(s_idx, _)| {
                                    (
                                        String::from("graph.setRegressionOverlay"),
                                        json!({
                                            "sheet_id": gs.id.as_str(),
                                            "clear": true,
                                            "series_index": s_idx,
                                            "result_sheet_id": rs.id.as_str(),
                                        }),
                                    )
                                })
                                .collect();
                            if matching_cmds.len() == 1 {
                                if let Some((cmd, params)) = matching_cmds.into_iter().next() {
                                    intents.push_engine(cmd, params);
                                }
                            } else if !matching_cmds.is_empty() {
                                intents.push(crate::egui_shell::UiIntent::EngineCommandGroup { commands: matching_cmds });
                            }
                        } else {
                            intents.push_engine(
                                "graph.setRegressionOverlay",
                                json!({
                                    "sheet_id": gs.id.as_str(),
                                    "clear": true,
                                    "series_index": sel_idx,
                                    "result_sheet_id": rs.id.as_str(),
                                }),
                            );
                        }
                    } else {
                        let existing_ov = targets.iter().find_map(|s| s.regression_overlay.as_ref());
                        let show_ci = existing_ov.is_none_or(|o| o.show_confidence_band);
                        let show_pi = existing_ov.is_some_and(|o| o.show_prediction_band);
                        let shaded_ribbon = existing_ov.is_some_and(|o| o.shaded_ribbon);
                        let mut payload = Map::new();
                        payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
                        payload.insert(String::from("result_sheet_id"), json!(rs.id.as_str()));
                        payload.insert(String::from("show_confidence_band"), json!(show_ci));
                        payload.insert(String::from("show_prediction_band"), json!(show_pi));
                        payload.insert(String::from("shaded_ribbon"), json!(shaded_ribbon));
                        if let Some(ov) = existing_ov {
                            payload.insert(String::from("sample_segments"), json!(ov.sample_segments));
                        }
                        if apply_all {
                            payload.insert(String::from("all_series"), json!(true));
                        } else {
                            payload.insert(String::from("series_index"), json!(sel_idx));
                        }
                        intents.push_engine("graph.setRegressionOverlay", Value::Object(payload));
                    }
                }
            }
            if any_overlay
                && studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(
                        "inspector.graph.overlay.clear",
                        tr(locale, "fg.clear_overlay"),
                        tr(locale, "studio.tip.clear_overlay"),
                        120.0,
                        ctx_in.enabled,
                    )
                    .with_border(crate::egui_shell::ui_kit::ButtonBorder::QuietHairline)
                    .with_command_id(Some("graph.setRegressionOverlay")),
                )
            {
                let mut payload = Map::new();
                payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
                payload.insert(String::from("clear"), json!(true));
                if apply_all {
                    payload.insert(String::from("all_series"), json!(true));
                } else {
                    payload.insert(String::from("series_index"), json!(sel_idx));
                }
                intents.push_engine("graph.setRegressionOverlay", Value::Object(payload));
            }
        });
    }

    if any_overlay || !compatible_fits.is_empty() {
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.graph.hide_fitted_curve",
                tr(locale, "inspector.graph.fitted_curve_overlay"),
                any_overlay,
                ctx_in.enabled,
            ),
            |next| {
                if !next {
                    if apply_all {
                        for (i, s) in gs.spec.series.iter().enumerate() {
                            if let Some(ov) = &s.regression_overlay {
                                state.graph_inspector.saved_regression_overlay.insert((gs.id.clone(), i), ov.clone());
                            }
                        }
                    } else if let Some(ov) = gs.spec.series.get(sel_idx).and_then(|s| s.regression_overlay.as_ref()) {
                        state.graph_inspector.saved_regression_overlay.insert((gs.id.clone(), sel_idx), ov.clone());
                    }
                    push_series_field(gs, sel_idx, apply_all, "regression_overlay", Value::Null, intents);
                } else if apply_all {
                    let cmds: Vec<(String, Value)> = gs
                        .spec
                        .series
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            let s_fits: Vec<&ResultSheet> =
                                compatible_fits.iter().copied().filter(|rs| is_overlay_eligible_for_series(rs, s)).collect();
                            let saved = state.graph_inspector.saved_regression_overlay.get(&(gs.id.clone(), i));
                            build_restore_overlay_payload(gs.id.as_str(), i, saved, &s_fits).map(|p| (String::from("graph.setRegressionOverlay"), p))
                        })
                        .collect();
                    if cmds.len() == 1 {
                        if let Some((cmd, params)) = cmds.into_iter().next() {
                            intents.push_engine(cmd, params);
                        }
                    } else if !cmds.is_empty() {
                        intents.push(crate::egui_shell::UiIntent::EngineCommandGroup { commands: cmds });
                    }
                } else {
                    let saved = state.graph_inspector.saved_regression_overlay.get(&(gs.id.clone(), sel_idx));
                    if let Some(payload) = build_restore_overlay_payload(gs.id.as_str(), sel_idx, saved, &compatible_fits) {
                        intents.push_engine("graph.setRegressionOverlay", payload);
                    }
                }
            },
        );
    }
}

pub(super) fn render_symbol_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let sample_marker = super::resolved_series_marker(app.document(), gs, series, sel_idx).or_else(|| {
        targets.iter().enumerate().find_map(|(i, s)| {
            let series_idx = if apply_all { i } else { sel_idx };
            super::resolved_series_marker(app.document(), gs, s, series_idx)
        })
    });
    let any_marker = sample_marker.is_some();
    let marker = sample_marker.unwrap_or_default();

    studio_section_header_with_tooltip(ui, tokens, tr(locale, "inspector.graph.symbol"), None, true, tr(locale, "tooltip.studio.data.symbol"));

    let shapes = [
        StudioSegmentedOption::new("inspector.graph.shape.Circle", "●", MarkerShape::Circle).with_tooltip(tr(locale, "inspector.shape.circle")),
        StudioSegmentedOption::new("inspector.graph.shape.Square", "■", MarkerShape::Square).with_tooltip(tr(locale, "inspector.shape.square")),
        StudioSegmentedOption::new("inspector.graph.shape.TriangleUp", "▲", MarkerShape::TriangleUp)
            .with_tooltip(tr(locale, "inspector.shape.triangle")),
        StudioSegmentedOption::new("inspector.graph.shape.Diamond", "◆", MarkerShape::Diamond).with_tooltip(tr(locale, "inspector.shape.diamond")),
    ];
    let uniform_shape = {
        let mut iter = targets.iter().enumerate().map(|(i, s)| {
            let series_idx = if apply_all { i } else { sel_idx };
            super::resolved_series_marker(app.document(), gs, s, series_idx).map(|m| m.shape)
        });
        iter.next().filter(|first| iter.all(|v| v == *first)).flatten()
    };
    let shape_tip = tr(locale, "studio.tip.marker_shape");
    let no_sym_reason = (ctx_in.enabled && !any_marker).then_some(tr(locale, "tooltip.studio.data.disabled.no_symbols"));
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "fg.symbol_shape", "Shape"), ctx_in.enabled && any_marker, |right_ui, _| {
        studio_segmented_patch_row(
            right_ui,
            &mut StudioCtx::new(tokens, meta),
            &shapes,
            uniform_shape,
            (Some(shape_tip), no_sym_reason),
            ctx_in.enabled && any_marker,
            |shape| {
                push_existing_series_field(
                    gs,
                    sel_idx,
                    apply_all,
                    "marker",
                    json!({ "shape": shape }),
                    |s| current_series_marker(s).is_some(),
                    intents,
                );
            },
        );
    });
    studio_series_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.symbol_size_pt",
            label: tr(locale, "fg.symbol_size"),
            command_id: Some("graph.setSeries"),
            field: "symbol_size_pt",
            value: marker.size_pt,
            min: 1.0,
            max: 24.0,
            step: 0.5,
            enabled: ctx_in.enabled && any_marker,
            kind: StudioSpinnerKind::LengthPt { allow_unit_switch: true },
        },
        no_sym_reason,
        |st| &mut st.graph_inspector.symbol_size_spinner,
        |_, size_pt, intents| {
            push_existing_series_field(
                gs,
                sel_idx,
                apply_all,
                "marker",
                json!({ "size_pt": size_pt }),
                |s| current_series_marker(s).is_some(),
                intents,
            );
        },
    );

    let uniform_fill = uniform_by(targets, |s| current_series_marker(s).map(|m| m.fill_mode));
    let fill_text = match uniform_fill {
        Some(Some(mode)) => marker_fill_label(locale, mode),
        Some(None) => tr(locale, "inspector.graph.fill.hidden"),
        None => tr(locale, "inspector.mixed"),
    };
    let fill_options = [
        ("inspector.graph.fill.filled", MarkerFillMode::Filled),
        ("inspector.graph.fill.open", MarkerFillMode::Open),
        ("inspector.graph.fill.semi_top", MarkerFillMode::SemiFilledTop),
        ("inspector.graph.fill.semi_bottom", MarkerFillMode::SemiFilledBottom),
    ]
    .map(|(wid, m)| StudioDropdownOption {
        widget_id: wid,
        label: marker_fill_label(locale, m),
        selected: uniform_fill == Some(Some(m)),
        value: m,
    });
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::SymbolFill,
            popup_id: egui::Id::unique(("inspector_graph_fill_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.symbol_fill",
            popup_title: tr(locale, "inspector.graph.symbol_fill"),
            widget_id: "inspector.graph.symbol_fill",
            label: tr(locale, "fg.symbol_fill"),
            value_text: fill_text,
            is_mixed: uniform_fill.is_none(),
            tooltip: tr(locale, "studio.tip.marker_fill"),
            swatch: None,
            enabled: ctx_in.enabled && any_marker,
            command_id: Some("graph.setSeries"),
        },
        &fill_options,
        no_sym_reason,
        |mode| {
            push_existing_series_field(
                gs,
                sel_idx,
                apply_all,
                "marker",
                json!({ "fill_mode": mode }),
                |s| current_series_marker(s).is_some(),
                intents,
            )
        },
    );
}

pub(super) fn render_line_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let sample_line = current_series_line(series).or_else(|| targets.iter().find_map(current_series_line));
    let any_scatter = targets.iter().any(|s| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }));

    studio_section_header_with_tooltip(ui, tokens, tr(locale, "inspector.graph.line"), None, true, tr(locale, "tooltip.studio.data.line"));

    if any_scatter {
        let uniform_dash = uniform_by(targets, |s| current_series_line(s).map(|(d, _)| d));
        let style_text = match uniform_dash {
            Some(Some(dash)) => line_dash_label(locale, dash),
            Some(None) => tr(locale, "r13.common.none"),
            None => tr(locale, "inspector.mixed"),
        };
        let options = [
            ("inspector.graph.line_dash.solid", Some(LineDashStyle::Solid)),
            ("inspector.graph.line_dash.dashed", Some(LineDashStyle::Dashed)),
            ("inspector.graph.line_dash.dotted", Some(LineDashStyle::Dotted)),
            ("inspector.graph.line_dash.long_dash", Some(LineDashStyle::LongDash)),
            ("inspector.graph.line_dash.none", None),
        ]
        .map(|(wid, opt)| StudioDropdownOption {
            widget_id: wid,
            label: opt.map_or_else(|| tr(locale, "r13.common.none"), |d| line_dash_label(locale, d)),
            selected: uniform_dash == Some(opt),
            value: opt,
        });
        studio_menu_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &mut state.graph_inspector.active_popup,
            &StudioMenuPatchSpec {
                popup_tag: GraphInspectorPopup::LineStyle,
                popup_id: egui::Id::unique(("inspector_graph_line_popup", gs.id.as_str())),
                popup_widget_id: "popup.inspector.graph.line_dash",
                popup_title: tr(locale, "inspector.graph.line_style"),
                widget_id: "inspector.graph.line_dash",
                label: tr(locale, "fg.line_dash"),
                value_text: style_text,
                is_mixed: uniform_dash.is_none(),
                tooltip: tr(locale, "studio.tip.line_dash"),
                swatch: None,
                enabled: ctx_in.enabled,
                command_id: Some("graph.setSeries"),
            },
            &options,
            None,
            |opt| {
                if let Some(dash) = opt {
                    if apply_all {
                        let patches: Vec<Value> = gs
                            .spec
                            .series
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| matches!(s.gdo, GraphicalDataObject::ScatterAndLine { .. }))
                            .map(|(i, s)| {
                                let line_patch = if current_series_line(s).is_some() {
                                    json!({ "dash_style": dash })
                                } else {
                                    json!({ "kind": "PointToPoint", "dash_style": dash })
                                };
                                json!({ "series_index": i, "connecting_line": line_patch })
                            })
                            .collect();
                        if !patches.is_empty() {
                            intents.push_engine("graph.setSeries", json!({ "sheet_id": gs.id.as_str(), "series": patches }));
                        }
                    } else {
                        let line_patch = if current_series_line(series).is_some() {
                            json!({ "dash_style": dash })
                        } else {
                            json!({ "kind": "PointToPoint", "dash_style": dash })
                        };
                        push_series_field(gs, sel_idx, false, "connecting_line", line_patch, intents);
                    }
                } else {
                    push_series_field(gs, sel_idx, apply_all, "connecting_line", Value::Null, intents);
                }
            },
        );
    }

    let sample_line_series =
        current_series_line(series).map(|(_, w)| (series, w)).or_else(|| targets.iter().find_map(|s| current_series_line(s).map(|(_, w)| (s, w))));
    let fig_style = curvebook_chart::resolve_figure_style(app.document(), &gs.spec);
    let cur_width = sample_line_series.map_or(fig_style.data_line_pt, |(s, stored_w)| {
        let default_w = match &s.gdo {
            GraphicalDataObject::KaplanMeierStep { .. } => 1.8,
            _ => 1.5,
        };
        fig_style.resolve_data_line_pt(stored_w, default_w, s.style_overrides.line_stroke_width_pt)
    });
    studio_series_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.line_width_pt",
            label: tr(locale, "inspector.width"),
            command_id: Some("graph.setSeries"),
            field: "line_width_pt",
            value: cur_width,
            min: 0.25,
            max: 8.0,
            step: 0.25,
            enabled: ctx_in.enabled && sample_line.is_some(),
            kind: StudioSpinnerKind::LengthPt { allow_unit_switch: true },
        },
        (ctx_in.enabled && sample_line.is_none()).then_some(tr(locale, "tooltip.studio.data.disabled.no_line")),
        |st| &mut st.graph_inspector.line_width_spinner,
        |_, width_pt, intents| {
            push_existing_series_field(
                gs,
                sel_idx,
                apply_all,
                "connecting_line",
                json!({ "stroke_width_pt": width_pt }),
                |s| series_supports_line(s) && current_series_line(s).is_some(),
                intents,
            );
        },
    );
}

pub(super) fn render_bar_width_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, series, targets, sel_idx, apply_all } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let disp_w = series.bar_width_override_pt.or_else(|| targets.iter().find_map(|s| s.bar_width_override_pt)).unwrap_or(24.0);
    let all_auto = targets.iter().all(|s| s.bar_width_override_pt.is_none());

    studio_section_header_with_tooltip(ui, tokens, tr(locale, "fg.bar_width"), None, true, tr(locale, "tooltip.studio.data.bar_width"));
    studio_series_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        StudioSeriesTarget { sheet_id: &gs.id, series_index: sel_idx, apply_all },
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.bar_width_pt",
            label: tr(locale, "inspector.width"),
            command_id: Some("graph.setSeries"),
            field: "bar_width_pt",
            value: disp_w,
            min: 2.0,
            max: 120.0,
            step: 1.0,
            enabled: ctx_in.enabled && !all_auto,
            kind: StudioSpinnerKind::LengthPt { allow_unit_switch: true },
        },
        (ctx_in.enabled && all_auto).then_some(tr(locale, "tooltip.studio.data.disabled.bar_auto")),
        |st| &mut st.graph_inspector.bar_width_spinner,
        |_, width_pt, intents| push_series_field(gs, sel_idx, apply_all, "bar_width_pt", json!(width_pt), intents),
    );

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.bar_width_auto", tr(locale, "fg.bar_width_auto"), all_auto, ctx_in.enabled)
            .with_tooltip(tr(locale, "studio.tip.bar_width_auto")),
        |next_auto| {
            if !next_auto {
                if apply_all {
                    let cmds: Vec<(String, Value)> = gs
                        .spec
                        .series
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            let w = s
                                .bar_width_override_pt
                                .or_else(|| state.graph_inspector.saved_bar_width_pt.get(&(gs.id.clone(), i)).copied())
                                .unwrap_or(disp_w);
                            (String::from("graph.setSeries"), json!({ "sheet_id": gs.id.as_str(), "series_index": i, "bar_width_pt": w }))
                        })
                        .collect();
                    if cmds.len() == 1 {
                        if let Some((cmd, params)) = cmds.into_iter().next() {
                            intents.push_engine(cmd, params);
                        }
                    } else if !cmds.is_empty() {
                        intents.push(crate::egui_shell::UiIntent::EngineCommandGroup { commands: cmds });
                    }
                } else {
                    let w = state.graph_inspector.saved_bar_width_pt.get(&(gs.id.clone(), sel_idx)).copied().unwrap_or(disp_w);
                    push_series_field(gs, sel_idx, false, "bar_width_pt", json!(w), intents);
                }
            } else {
                if apply_all {
                    for (i, s) in gs.spec.series.iter().enumerate() {
                        if let Some(w) = s.bar_width_override_pt {
                            state.graph_inspector.saved_bar_width_pt.insert((gs.id.clone(), i), w);
                        }
                    }
                } else if let Some(w) = series.bar_width_override_pt {
                    state.graph_inspector.saved_bar_width_pt.insert((gs.id.clone(), sel_idx), w);
                }
                push_series_field(gs, sel_idx, apply_all, "bar_width_pt", Value::Null, intents);
            }
        },
    );
}

fn series_supports_error_bars(series: &SeriesSpec) -> bool {
    matches!(
        series.gdo,
        GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::AlignedDotPlot { .. } | GraphicalDataObject::ScatterAndLine { .. }
    )
}

pub(super) fn render_error_bar_controls(
    ui: &mut egui::Ui,
    target: SeriesTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, targets, sel_idx, apply_all, .. } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let eb_supported = targets.iter().any(series_supports_error_bars);
    let eb_enabled = ctx_in.enabled && eb_supported;
    let eb_disabled_reason = (ctx_in.enabled && !eb_supported).then_some(tr(locale, "studio.disabled.error_bars_plot_style"));
    let uniform_metric = uniform_by(targets, |s| s.y_error_bars.map(|e| e.metric));
    let any_eb = targets.iter().any(|s| s.y_error_bars.is_some());
    let metric_text = uniform_metric.map_or_else(|| tr(locale, "inspector.mixed"), |m| error_bar_metric_label(locale, m));

    studio_section_header_with_tooltip(ui, tokens, tr(locale, "w5.graph_type.error_bars"), None, true, tr(locale, "tooltip.studio.data.error_bars"));

    let eb_options = [
        ("inspector.graph.eb.off", None),
        ("inspector.graph.eb.sd", Some(ErrorBarMetric::Sd)),
        ("inspector.graph.eb.sem", Some(ErrorBarMetric::Sem)),
        ("inspector.graph.eb.ci95", Some(ErrorBarMetric::ConfidenceInterval95)),
        ("inspector.graph.eb.iqr", Some(ErrorBarMetric::InterquartileRange)),
        ("inspector.graph.eb.range", Some(ErrorBarMetric::Range)),
    ]
    .map(|(wid, m)| StudioDropdownOption {
        widget_id: wid,
        label: error_bar_metric_label(locale, m),
        selected: uniform_metric == Some(m),
        value: m,
    });
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::ErrorBarMetric,
            popup_id: egui::Id::unique(("inspector_graph_eb_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.eb_metric",
            popup_title: tr(locale, "inspector.graph.eb.metric_title"),
            widget_id: "inspector.graph.eb_metric",
            label: tr(locale, "inspector.graph.eb.metric"),
            value_text: metric_text,
            is_mixed: uniform_metric.is_none(),
            tooltip: tr(locale, "studio.tip.error_bar_metric"),
            swatch: None,
            enabled: eb_enabled,
            command_id: Some("graph.setSeries"),
        },
        &eb_options,
        eb_disabled_reason,
        |opt| {
            let val = opt.map_or(Value::Null, |m| json!({ "metric": m }));
            push_series_field(gs, sel_idx, apply_all, "y_error_bars", val, intents);
        },
    );

    if any_eb {
        let dirs = [
            StudioSegmentedOption::new("inspector.graph.eb_dir.both", tr(locale, "r13.axes.dir_both"), ErrorBarDirection::Both),
            StudioSegmentedOption::new("inspector.graph.eb_dir.upper", tr(locale, "inspector.graph.eb_dir.upper"), ErrorBarDirection::UpperOnly),
            StudioSegmentedOption::new("inspector.graph.eb_dir.lower", tr(locale, "inspector.graph.eb_dir.lower"), ErrorBarDirection::LowerOnly),
        ];
        let uniform_dir = uniform_eb_direction(targets);
        let dir_tip = tr(locale, "studio.tip.error_bar_direction");
        studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.graph.eb.direction", "Direction"), eb_enabled, |right_ui, _| {
            studio_segmented_patch_row(
                right_ui,
                &mut StudioCtx::new(tokens, meta),
                &dirs,
                uniform_dir,
                (Some(dir_tip), eb_disabled_reason),
                eb_enabled,
                |dir| {
                    push_existing_error_bar_patch(gs, sel_idx, apply_all, json!({ "direction": dir }), intents);
                },
            );
        });
    }
}
