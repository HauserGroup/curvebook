//! Axis range parsing, auto-bounds scanning, segment-seed helpers, and `Min`/`Max`/`Auto` controls.

use curvebook_doc::{
    AxisSegment, AxisSpec, CellValue, GraphAxisScale, GraphSheet, GraphicalDataObject, LogitDomain, ProjectDocument, SubcolumnMode, TableArchetype,
};
use egui::Id;

use crate::UiApp;
use crate::egui_shell::FrameInspectMeta;
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, format_localized_draft_f64, tr};

use super::super::super::helpers::{
    StudioChipSpec, StudioCtx, StudioRangeFieldSpec, StudioRangePairSpec, studio_chip, studio_dim_label_with_tooltip, studio_range_pair_inputs,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::{AxisEditBatch, AxisTarget};

fn parse_optional_bound(raw: &str, label: &str, preset: &LocalePreset) -> Result<Option<f64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("Invalid {label} `{trimmed}`"))
}

fn validate_segment_bounds(seg: &AxisSegment, min: Option<f64>, max: Option<f64>) -> Result<(), String> {
    if min.is_some_and(|v| !v.is_finite()) || max.is_some_and(|v| !v.is_finite()) {
        return Err(String::from("Axis bounds must be finite numbers"));
    }
    if let (Some(lo), Some(hi)) = (min, max)
        && lo >= hi
    {
        return Err(format!("Axis minimum ({lo}) must be strictly less than maximum ({hi})"));
    }
    let mut trial = seg.clone();
    trial.min = min;
    trial.max = max;
    let trial_axis = AxisSpec { segments: vec![trial], ..AxisSpec::linear("") };
    trial_axis.validate().map_err(|e| e.to_string())
}

pub(super) fn seeded_next_segment_min(prev: &AxisSegment) -> Option<f64> {
    let hi = prev.max.filter(|&hi| hi.is_finite() && prev.min.is_none_or(|lo| lo < hi))?;
    let cand = match prev.scale {
        GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln => hi * 2.0,
        GraphAxisScale::Logit(LogitDomain::Proportion) => (hi + 1.0) * 0.5,
        GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => (hi + 100.0) * 0.5,
        GraphAxisScale::Linear | GraphAxisScale::Reciprocal | GraphAxisScale::Symlog10 { .. } | GraphAxisScale::Asinh { .. } => {
            hi + prev.min.map_or(1.0, |lo| (hi - lo).abs().max(1.0) * 0.25)
        }
    };
    (cand > hi && is_valid_seeded_min_for_scale(cand, prev.scale)).then_some(cand)
}

pub(super) fn is_valid_seeded_min_for_scale(val: f64, scale: GraphAxisScale) -> bool {
    if !val.is_finite() {
        return false;
    }
    match scale {
        GraphAxisScale::Linear | GraphAxisScale::Symlog10 { .. } | GraphAxisScale::Asinh { .. } => true,
        GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln => val > 0.0,
        GraphAxisScale::Reciprocal => val != 0.0,
        GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => val > 0.0 && val < 100.0,
        GraphAxisScale::Logit(LogitDomain::Proportion) => val > 0.0 && val < 1.0,
    }
}

fn default_manual_bounds_for_scale(scale: GraphAxisScale) -> (f64, f64) {
    match scale {
        GraphAxisScale::Linear => (0.0, 10.0),
        GraphAxisScale::Symlog10 { linthresh } => (-10.0 * linthresh.abs().max(1.0), 10.0 * linthresh.abs().max(1.0)),
        GraphAxisScale::Asinh { scale: s } => (-10.0 * s.abs().max(1.0), 10.0 * s.abs().max(1.0)),
        GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln => (1.0, 100.0),
        GraphAxisScale::Reciprocal => (1.0, 10.0),
        GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => (1.0, 99.0),
        GraphAxisScale::Logit(LogitDomain::Proportion) => (0.01, 0.99),
    }
}

fn scan_cell_rows(rows: &[Vec<curvebook_doc::Cell>], mode: SubcolumnMode, scale: GraphAxisScale, lo: &mut f64, hi: &mut f64) {
    let mut record = |v: f64| {
        if is_valid_seeded_min_for_scale(v, scale) {
            *lo = lo.min(v);
            *hi = hi.max(v);
        }
    };
    for row in rows {
        match mode {
            SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => {
                for cell in row {
                    if !cell.excluded
                        && let CellValue::Number(v) = cell.value
                    {
                        record(v);
                    }
                }
            }
            SubcolumnMode::MeanSd | SubcolumnMode::MeanSem | SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN => {
                let mean = row.first().filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) => Some(v),
                    _ => None,
                });
                let err = row.get(1).filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) if v.is_finite() => Some(v.abs()),
                    _ => None,
                });
                if let Some(m) = mean {
                    record(m);
                    if let Some(e) = err {
                        record(m - e);
                        record(m + e);
                    }
                }
            }
            SubcolumnMode::MeanCvN => {
                let mean = row.first().filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) => Some(v),
                    _ => None,
                });
                let cv = row.get(1).filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) if v.is_finite() => Some(v.abs()),
                    _ => None,
                });
                if let Some(m) = mean {
                    record(m);
                    if let Some(pct) = cv {
                        let e = (m.abs() * pct) / 100.0;
                        record(m - e);
                        record(m + e);
                    }
                }
            }
            SubcolumnMode::MeanLowHigh => {
                let mean = row.first().filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) => Some(v),
                    _ => None,
                });
                let lo_e = row.get(1).filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) if v.is_finite() => Some(v.abs()),
                    _ => None,
                });
                let hi_e = row.get(2).filter(|c| !c.excluded).and_then(|c| match c.value {
                    CellValue::Number(v) if v.is_finite() => Some(v.abs()),
                    _ => None,
                });
                if let Some(m) = mean {
                    record(m);
                    if let Some(e) = lo_e {
                        record(m - e);
                    }
                    if let Some(e) = hi_e {
                        record(m + e);
                    }
                }
            }
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                for cell in row.iter().take(3) {
                    if !cell.excluded
                        && let CellValue::Number(v) = cell.value
                    {
                        record(v);
                    }
                }
            }
        }
    }
}

fn scan_datasets_for_axis(
    datasets: &[curvebook_doc::DataSetColumn],
    mode: SubcolumnMode,
    gs: &GraphSheet,
    want_y2: bool,
    scale: GraphAxisScale,
    lo: &mut f64,
    hi: &mut f64,
) {
    let mut has_bars = false;
    for series in &gs.spec.series {
        if series.bind_to_right_y2 == want_y2
            && let Some(col) = datasets.get(series.data_set_index)
        {
            if matches!(series.gdo, GraphicalDataObject::BarWithReplicates { .. }) {
                has_bars = true;
            }
            scan_cell_rows(&col.cells, mode, scale, lo, hi);
        }
    }
    if has_bars && matches!(scale, GraphAxisScale::Linear) && lo.is_finite() && hi.is_finite() {
        *lo = lo.min(0.0);
        *hi = hi.max(0.0);
    }
}

fn compute_auto_axis_bounds(doc: &ProjectDocument, gs: &GraphSheet, target: u8, seg: &AxisSegment) -> (f64, f64) {
    // `CB-1806`: ask the chart compiler for the exact drawn domain of primary X/Y axes so turning
    // off "Auto" seeds from what is actually rendered (survival, bars with zero baseline,
    // pre-summarized Mean+SD+N, contingency, parts-of-whole, nested, diagnostics, etc.).
    let axis_scale_matches = match target {
        0 => gs.spec.x_axis.segments.first().is_some_and(|s| s.scale == seg.scale),
        1 => gs.spec.y_axis.segments.first().is_some_and(|s| s.scale == seg.scale),
        _ => false,
    };
    if axis_scale_matches
        && let Ok(scene) = curvebook_chart::compile_graph(gs, doc)
        && let Some((lo, hi)) = if target == 0 { scene.resolved_x_domain } else { scene.resolved_y_domain }
        && validate_segment_bounds(seg, Some(lo), Some(hi)).is_ok()
    {
        return (lo, hi);
    }

    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let ds_opt = doc
        .data_sheet(&gs.spec.primary_source_sheet_id)
        .or_else(|| doc.result_sheet(&gs.spec.primary_source_sheet_id).and_then(|r| r.analyzable_data.as_ref()));

    if let Some(ds) = ds_opt {
        let want_y2 = target == 2;
        match &ds.archetype {
            TableArchetype::Xy(xy) if target == 0 => scan_cell_rows(&xy.x_cells, SubcolumnMode::Single, seg.scale, &mut lo, &mut hi),
            TableArchetype::Xy(xy) => scan_datasets_for_axis(&xy.data_sets, xy.y_subcolumn_mode, gs, want_y2, seg.scale, &mut lo, &mut hi),
            TableArchetype::Column(col_tbl) if target == 0 && !col_tbl.data_sets.is_empty() => {
                lo = 0.0;
                hi = col_tbl.data_sets.len() as f64;
            }
            TableArchetype::Column(col_tbl) => {
                scan_datasets_for_axis(&col_tbl.data_sets, col_tbl.subcolumn_mode, gs, want_y2, seg.scale, &mut lo, &mut hi)
            }
            TableArchetype::Grouped(grp) if target == 0 => {
                lo = 0.0;
                hi = grp.row_titles.len().max(1) as f64;
            }
            TableArchetype::Grouped(grp) => scan_datasets_for_axis(&grp.data_sets, grp.subcolumn_mode, gs, want_y2, seg.scale, &mut lo, &mut hi),
            TableArchetype::MultipleVariables(mv) => {
                if let Some(enc) = &gs.spec.multivariate
                    && let Some(var) = mv.variables.get(if target == 0 { enc.x_column } else { enc.y_column })
                {
                    for cell in &var.cells {
                        if !cell.excluded
                            && let CellValue::Number(v) = cell.value
                            && is_valid_seeded_min_for_scale(v, seg.scale)
                        {
                            lo = lo.min(v);
                            hi = hi.max(v);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if lo.is_finite() && hi.is_finite() {
        let candidate = if lo < hi {
            (lo, hi)
        } else {
            match seg.scale {
                GraphAxisScale::Linear | GraphAxisScale::Symlog10 { .. } | GraphAxisScale::Asinh { .. } => (lo - 1.0, hi + 1.0),
                GraphAxisScale::Reciprocal if lo < 0.0 => (lo * 2.0, hi * 0.5),
                GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln | GraphAxisScale::Reciprocal => (lo * 0.5, hi * 2.0),
                GraphAxisScale::Logit(LogitDomain::Percent) | GraphAxisScale::Probit => ((lo * 0.5).max(0.1), (hi + (100.0 - hi) * 0.5).min(99.9)),
                GraphAxisScale::Logit(LogitDomain::Proportion) => ((lo * 0.5).max(0.001), (hi + (1.0 - hi) * 0.5).min(0.999)),
            }
        };
        if validate_segment_bounds(seg, Some(candidate.0), Some(candidate.1)).is_ok() {
            return candidate;
        }
    }
    default_manual_bounds_for_scale(seg.scale)
}

pub(super) fn render_axes_bounds_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    axis_target: AxisTarget<'_>,
    seg: &AxisSegment,
    ids: (Id, Id),
    axis_batch: &mut AxisEditBatch,
    ctx: (&mut TrailingStudioEguiState, TrailingStudioContext<'_>, &mut FrameInspectMeta),
) {
    let AxisTarget { gs, target, seg_idx } = axis_target;
    let (min_id, max_id) = ids;
    let (state, ctx_in, meta) = ctx;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let auto_lbl = tr(locale, "axes.auto");
    // #41a: Group Range label + Auto toggle cleanly on a compact row and show explicit Min / Max labels.
    ui.add_space(gap);
    let is_auto = state.graph_inspector.axis_min_draft.trim().is_empty()
        && state.graph_inspector.axis_max_draft.trim().is_empty()
        && seg.min.is_none()
        && seg.max.is_none();
    let bounds_enabled = ctx_in.enabled && !seg.zero_dose_anchor;
    let anchor_disabled_reason = (ctx_in.enabled && seg.zero_dose_anchor).then_some(tr(locale, "studio.disabled.zero_dose_anchor_auto"));
    let mut auto_toggled = false;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = tokens.metrics.space_sm;
        studio_dim_label_with_tooltip(row, tokens, tr(locale, "inspector.axes.range"), tr(locale, "tooltip.studio.axes.range"));
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec::new("inspector.graph.axes.auto", auto_lbl, tr(locale, "studio.tip.axis_auto_range"), 64.0, bounds_enabled)
                .with_selected(is_auto)
                .with_disabled_reason(anchor_disabled_reason)
                .with_border(if is_auto {
                    crate::egui_shell::ui_kit::ButtonBorder::None
                } else {
                    crate::egui_shell::ui_kit::ButtonBorder::QuietHairline
                })
                .with_command_id(Some("graph.setAxes")),
        ) {
            auto_toggled = true;
        }
    });
    if auto_toggled {
        if is_auto {
            let (lo, hi) = compute_auto_axis_bounds(app.document(), gs, target, seg);
            state.graph_inspector.axis_min_draft = format_localized_draft_f64(lo, &app.locale_preset);
            state.graph_inspector.axis_max_draft = format_localized_draft_f64(hi, &app.locale_preset);
            state.graph_inspector.axis_bounds_error = None;
            axis_batch.update_validated(|next_axis| {
                if let Some(s) = next_axis.segments.get_mut(seg_idx) {
                    s.min = Some(lo);
                    s.max = Some(hi);
                }
            });
        } else {
            state.graph_inspector.axis_min_draft.clear();
            state.graph_inspector.axis_max_draft.clear();
            state.graph_inspector.axis_bounds_error = None;
            axis_batch.update_segment(seg_idx, |s| {
                s.min = None;
                s.max = None;
            });
        }
    }
    ui.add_space(gap);
    studio_range_pair_inputs(
        ui,
        &mut StudioCtx::new(tokens, meta),
        (&mut state.graph_inspector.axis_min_draft, &mut state.graph_inspector.axis_max_draft, &mut state.graph_inspector.axis_bounds_error),
        &StudioRangePairSpec {
            min: StudioRangeFieldSpec {
                id: min_id,
                widget_id: "inspector.graph.axes.min",
                label: tr(locale, "axes.min"),
                hint: auto_lbl,
                inline_prefix: Some(tr(locale, "axes.min")),
            },
            max: StudioRangeFieldSpec {
                id: max_id,
                widget_id: "inspector.graph.axes.max",
                label: tr(locale, "axes.max"),
                hint: auto_lbl,
                inline_prefix: Some(tr(locale, "axes.max")),
            },
            width: 58.0,
            enabled: bounds_enabled,
            track_events: !auto_toggled,
            error_widget_id: "inspector.graph.axes.bounds_error",
        },
        None,
        |min_s, max_s, commit| {
            let lo_opt = parse_optional_bound(min_s, "axis minimum", &app.locale_preset)?;
            let hi_opt = parse_optional_bound(max_s, "axis maximum", &app.locale_preset)?;
            validate_segment_bounds(seg, lo_opt, hi_opt)?;
            if commit && (seg.min != lo_opt || seg.max != hi_opt) {
                let mut next_axis = axis_batch.axis.clone();
                if let Some(s) = next_axis.segments.get_mut(seg_idx) {
                    s.min = lo_opt;
                    s.max = hi_opt;
                }
                if next_axis.validate().is_ok() {
                    axis_batch.stage(next_axis);
                }
            }
            Ok(())
        },
    );
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AxisSegment, Cell, GraphAxisScale, GraphSheet, GraphSpec, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};

    use super::compute_auto_axis_bounds;

    #[test]
    fn single_value_log_and_reciprocal_auto_bounds_stay_positive_around_tiny_data() {
        let mut doc = ProjectDocument::new("tiny-axis-bounds").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 1).unwrap();
        xy.x_cells[0][0] = Cell::number(1.0e-9);
        xy.data_sets[0].cells[0][0] = Cell::number(1.0e-9);
        let ds = curvebook_doc::DataSheet::new("ds-1", "Data", TableArchetype::Xy(xy)).unwrap();
        let gs = GraphSheet {
            id: SheetId::from("gs-1"),
            title: String::from("G"),
            initialized: true,
            spec: GraphSpec::default_for_data_sheet(&ds),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        doc.data_sheets.push(ds);
        doc.graph_sheets.push(gs);

        for scale in [GraphAxisScale::Log10, GraphAxisScale::Log2, GraphAxisScale::Ln, GraphAxisScale::Reciprocal] {
            let seg = AxisSegment { scale, ..AxisSegment::default() };
            let (lo, hi) = compute_auto_axis_bounds(&doc, &doc.graph_sheets[0], 1, &seg);
            assert!(lo > 0.0 && lo < 1.0e-9 && hi > 1.0e-9 && hi < 1.0e-8, "scale={scale:?}: ({lo}, {hi})");
        }
    }

    #[test]
    fn cb_1806_auto_bounds_match_drawn_survival_bars_and_presummarized() {
        // 1. Survival table to 60 months: X must reach >= 60 (not 10), Y must stay in 0..=1.2 (not 0..10).
        let mut doc = ProjectDocument::new("cb1806-surv").unwrap();
        let mut surv = curvebook_doc::SurvivalTable::new(1, 3).unwrap();
        surv.times[0] = Cell::number(10.0);
        surv.cohorts[0].cells[0][0] = Cell::number(1.0);
        surv.times[1] = Cell::number(30.0);
        surv.cohorts[0].cells[1][0] = Cell::number(1.0);
        surv.times[2] = Cell::number(60.0);
        surv.cohorts[0].cells[2][0] = Cell::number(0.0);
        let ds_surv = curvebook_doc::DataSheet::new("ds-surv", "Survival", TableArchetype::Survival(surv)).unwrap();
        let gs_surv = GraphSheet {
            id: SheetId::from("gs-surv"),
            title: String::from("KM"),
            initialized: true,
            spec: GraphSpec::default_for_data_sheet(&ds_surv),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        doc.data_sheets.push(ds_surv);
        doc.graph_sheets.push(gs_surv);
        let (x_lo, x_hi) = compute_auto_axis_bounds(&doc, &doc.graph_sheets[0], 0, &doc.graph_sheets[0].spec.x_axis.segments[0]);
        let (y_lo, y_hi) = compute_auto_axis_bounds(&doc, &doc.graph_sheets[0], 1, &doc.graph_sheets[0].spec.y_axis.segments[0]);
        assert!(x_lo <= 0.0 && x_hi >= 60.0, "CB-1806 survival X must cover 0..60: ({x_lo}, {x_hi})");
        assert!(y_lo <= 0.0 && y_hi <= 1.2, "CB-1806 survival Y must stay on proportion scale, not 0..10: ({y_lo}, {y_hi})");

        // 2. Column bars of 90, 95, 100: Y must keep the zero baseline (lo == 0.0, not 90.0).
        let mut bar_doc = ProjectDocument::new("cb1806-bars").unwrap();
        let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 3, 1).unwrap();
        col.data_sets[0].cells[0][0] = Cell::number(90.0);
        col.data_sets[1].cells[0][0] = Cell::number(95.0);
        col.data_sets[2].cells[0][0] = Cell::number(100.0);
        let ds_bar = curvebook_doc::DataSheet::new("ds-bar", "Bars", TableArchetype::Column(col)).unwrap();
        let mut bar_spec = GraphSpec::default_for_data_sheet(&ds_bar);
        for (idx, s) in bar_spec.series.iter_mut().enumerate() {
            s.gdo = curvebook_doc::GraphicalDataObject::BarWithReplicates {
                summary: curvebook_doc::SummaryMeasure::Mean,
                fill_color: bar_spec.palette.color_at(idx).with_alpha(210),
                border_color: curvebook_palette::Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
            };
        }
        let gs_bar = GraphSheet {
            id: SheetId::from("gs-bar"),
            title: String::from("Bars"),
            initialized: true,
            spec: bar_spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        bar_doc.data_sheets.push(ds_bar);
        bar_doc.graph_sheets.push(gs_bar);
        let (bar_lo, bar_hi) = compute_auto_axis_bounds(&bar_doc, &bar_doc.graph_sheets[0], 1, &bar_doc.graph_sheets[0].spec.y_axis.segments[0]);
        assert!(bar_lo <= 0.0 && bar_hi >= 100.0, "CB-1806 bars must keep 0 baseline: ({bar_lo}, {bar_hi})");

        // 3. Pre-summarized Mean+SD+N on Y2 fallback: N=500 must NOT inflate Y bounds.
        let mut xy_doc = ProjectDocument::new("cb1806-presum").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 2).unwrap();
        xy.x_cells[0][0] = Cell::number(1.0);
        xy.x_cells[1][0] = Cell::number(2.0);
        xy.data_sets[0].cells[0][0] = Cell::number(10.0);
        xy.data_sets[0].cells[0][1] = Cell::number(1.0);
        xy.data_sets[0].cells[0][2] = Cell::number(500.0); // N, not a Y value!
        xy.data_sets[0].cells[1][0] = Cell::number(12.0);
        xy.data_sets[0].cells[1][1] = Cell::number(1.0);
        xy.data_sets[0].cells[1][2] = Cell::number(500.0);
        let ds_xy = curvebook_doc::DataSheet::new("ds-xy", "PreSum", TableArchetype::Xy(xy)).unwrap();
        let mut xy_spec = GraphSpec::default_for_data_sheet(&ds_xy);
        xy_spec.series[0].bind_to_right_y2 = true;
        let gs_xy = GraphSheet {
            id: SheetId::from("gs-xy"),
            title: String::from("PreSum"),
            initialized: true,
            spec: xy_spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        xy_doc.data_sheets.push(ds_xy);
        xy_doc.graph_sheets.push(gs_xy);
        let (y2_lo, y2_hi) = compute_auto_axis_bounds(&xy_doc, &xy_doc.graph_sheets[0], 2, &AxisSegment::default());
        assert!(y2_lo >= 8.0 && y2_hi <= 15.0, "CB-1806 Mean+SD+N must not treat N=500 as a Y value: ({y2_lo}, {y2_hi})");

        // 4. Pre-summarized Column Mean+SD+N on Y2 fallback: N=500 must NOT inflate Y bounds.
        let mut col_presum_doc = ProjectDocument::new("cb1806-col-presum").unwrap();
        let mut col_ps = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::PrecomputedError, 1, 2).unwrap();
        col_ps.data_sets[0].cells[0][0] = Cell::number(20.0);
        col_ps.data_sets[0].cells[0][1] = Cell::number(2.0);
        col_ps.data_sets[0].cells[0][2] = Cell::number(500.0); // N, not a Y value!
        col_ps.data_sets[0].cells[1][0] = Cell::number(24.0);
        col_ps.data_sets[0].cells[1][1] = Cell::number(2.0);
        col_ps.data_sets[0].cells[1][2] = Cell::number(500.0);
        let ds_col_ps = curvebook_doc::DataSheet::new("ds-col-ps", "ColPreSum", TableArchetype::Column(col_ps)).unwrap();
        let mut col_ps_spec = GraphSpec::default_for_data_sheet(&ds_col_ps);
        col_ps_spec.series[0].bind_to_right_y2 = true;
        let gs_col_ps = GraphSheet {
            id: SheetId::from("gs-col-ps"),
            title: String::from("ColPreSum"),
            initialized: true,
            spec: col_ps_spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        col_presum_doc.data_sheets.push(ds_col_ps);
        col_presum_doc.graph_sheets.push(gs_col_ps);
        let (c_lo, c_hi) = compute_auto_axis_bounds(&col_presum_doc, &col_presum_doc.graph_sheets[0], 2, &AxisSegment::default());
        assert!(c_lo >= 0.0 && c_hi <= 30.0, "CB-1806 Column Mean+SD+N must not treat N=500 as a Y value: ({c_lo}, {c_hi})");
    }
}
