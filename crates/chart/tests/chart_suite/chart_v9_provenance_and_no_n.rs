//! Chart rendering tests for schema v9 imported curve overlay labels, imported-hook isolation,
//! and 2-subcolumn `SubcolumnMode::MeanSd` / `MeanSem` error bars (schema v9 §3.4, §3.5).

use curvebook_chart::{PathCmd, ScenePrimitive, compile_graph, extract_fit_summary_entries};
use curvebook_doc::{
    AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, CurveSamplePoint, DataSheet, ErrorBarMetric, ErrorBarSpec, FittedCurveOverlay, GraphSheet,
    GraphSpec, ProjectDocument, RegressionOverlaySpec, ResultScalarEntry, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype,
    XColumnMode, XyTable,
};

fn collect_scene_text(scene: &curvebook_chart::ChartScene) -> Vec<String> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect()
}

#[test]
fn v9_imported_overlay_renders_with_visible_imported_and_stale_labels_and_blocks_hooks() {
    let mut doc = ProjectDocument::new("Imported Overlay Chart").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
    xy.data_sets[0].title = String::from("Compound A");
    xy.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(25.0)], vec![Cell::number(40.0)]].into();
    doc.add_data_sheet(DataSheet::new("xy-1", "Dose", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut imp = ResultSheet::new_imported(
        AnalysisSpec::new_imported_snapshot("imp-fit", Some(SheetId::new("xy-1")), "Imported 4PL").unwrap(),
        "external_archive",
        "4PL Fit",
        "Imported from external file",
    )
    .unwrap();
    imp.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(0), value: 2.0, units: Some(String::from("uM")) });
    imp.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("imported_4pl"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 10.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 2.0, y: 25.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 3.0, y: 40.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(imp).unwrap();

    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.title = String::from("Dose IC50={{result:imp-fit:0:IC50}}");
    gspec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("imp-fit"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    let gs = GraphSheet {
        id: SheetId::new("g-1"),
        title: String::from("Dose Plot"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.add_graph_sheet(gs).unwrap();

    // 1. Fresh imported overlay: visible "Imported" label on scene & fit-summary entries; inline hook NOT expanded to "2".
    let scene = compile_graph(&doc.graph_sheets[0], &doc).unwrap();
    let texts = collect_scene_text(&scene);
    assert!(texts.iter().any(|t| t.contains("Imported")), "expected visible Imported overlay label in scene texts: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("IC50=2")), "inline {{result:...}} hook must not resolve scalars from imported results: {texts:?}");
    let summary_entries = extract_fit_summary_entries(&doc.graph_sheets[0], &doc, 6);
    assert_eq!(summary_entries.len(), 1);
    assert_eq!(summary_entries[0].imported_label.as_deref(), Some("Imported (not computed by CurveBook)"));

    // 2. Stale imported overlay: visible "Imported (stale)" label on scene & fit-summary entries.
    doc.result_sheet_mut(&SheetId::new("imp-fit")).unwrap().status = ResultStatus::ImportedStale;
    let stale_scene = compile_graph(&doc.graph_sheets[0], &doc).unwrap();
    let stale_texts = collect_scene_text(&stale_scene);
    assert!(stale_texts.iter().any(|t| t.contains("Imported (stale)")), "expected stale label in scene texts: {stale_texts:?}");
    let stale_entries = extract_fit_summary_entries(&doc.graph_sheets[0], &doc, 6);
    assert_eq!(stale_entries[0].imported_label.as_deref(), Some("Imported (stale)"));
}

#[test]
fn v9_mean_sd_and_mean_sem_plot_error_bars_and_warn_when_ci95_requested() {
    let mut doc = ProjectDocument::new("No-N Summary Graphs").unwrap();

    // XY with MeanSd Y and MeanSem X.
    let mut xy = XyTable::new(SubcolumnMode::MeanSd, 1, 3).unwrap();
    xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSem };
    xy.x_cells =
        vec![vec![Cell::number(1.0), Cell::number(0.1)], vec![Cell::number(2.0), Cell::number(0.15)], vec![Cell::number(3.0), Cell::number(0.2)]]
            .into();
    xy.data_sets[0].cells =
        vec![vec![Cell::number(10.0), Cell::number(1.2)], vec![Cell::number(20.0), Cell::number(1.8)], vec![Cell::number(30.0), Cell::number(2.4)]]
            .into();
    doc.add_data_sheet(DataSheet::new("xy-sd", "XY MeanSd", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.series[0].x_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
    gspec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    let gs_sd = GraphSheet {
        id: SheetId::new("g-xy-sd"),
        title: String::from("XY SD"),
        initialized: true,
        spec: gspec.clone(),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let scene_sd = compile_graph(&gs_sd, &doc).unwrap();
    assert!(!scene_sd.primitives.is_empty());
    assert!(!scene_sd.warnings.iter().any(|w| w.code == "missing_sample_size_for_ci"));
    // TA-6: Verify actual XY vertical MeanSd and horizontal MeanSem error-bar stems centered on each point.
    assert_eq!(scene_sd.plotted_points.len(), 3);
    for pt in &scene_sd.plotted_points {
        let has_vert_stem = scene_sd.primitives.iter().any(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) }
                    if matches!(path.commands.as_slice(), [PathCmd::MoveTo(a), PathCmd::LineTo(b)]
                        if (a.x - b.x).abs() < 1e-4 && (a.x - pt.center_pt.x).abs() < 1e-4 && (a.y - b.y).abs() > 2.0)
            )
        });
        let has_horiz_stem = scene_sd.primitives.iter().any(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) }
                    if matches!(path.commands.as_slice(), [PathCmd::MoveTo(a), PathCmd::LineTo(b)]
                        if (a.y - b.y).abs() < 1e-4 && (a.y - pt.center_pt.y).abs() < 1e-4 && (a.x - b.x).abs() > 2.0)
            )
        });
        assert!(has_vert_stem, "expected vertical MeanSd error bar stem at {:?}", pt.center_pt);
        assert!(has_horiz_stem, "expected horizontal MeanSem error bar stem at {:?}", pt.center_pt);
    }

    // Requesting 95% CI on MeanSd (no N) emits `missing_sample_size_for_ci` warning without panicking.
    gspec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
    let gs_ci = GraphSheet {
        id: SheetId::new("g-xy-ci"),
        title: String::from("XY CI"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let scene_ci = compile_graph(&gs_ci, &doc).unwrap();
    assert!(
        scene_ci.warnings.iter().any(|w| w.code == "missing_sample_size_for_ci"),
        "expected missing_sample_size_for_ci warning, got {:?}",
        scene_ci.warnings
    );

    // Column table with MeanSem compiles cleanly.
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSem, 2, 1).unwrap();
    col.data_sets[0].cells = vec![vec![Cell::number(15.0), Cell::number(1.5)]].into();
    col.data_sets[1].cells = vec![vec![Cell::number(22.0), Cell::number(2.1)]].into();
    doc.add_data_sheet(DataSheet::new("col-sem", "Col MeanSem", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut gspec_col = GraphSpec::default_for_data_sheet(&doc.data_sheets[1]);
    for s in &mut gspec_col.series {
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
    }
    let gs_col = GraphSheet {
        id: SheetId::new("g-col-sem"),
        title: String::from("Col SEM"),
        initialized: true,
        spec: gspec_col,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let scene_col = compile_graph(&gs_col, &doc).unwrap();
    assert!(!scene_col.primitives.is_empty());
    let vert_stems: Vec<(f64, f64, f64)> = scene_col
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } => {
                if let [PathCmd::MoveTo(a), PathCmd::LineTo(b)] = path.commands.as_slice()
                    && (a.x - b.x).abs() < 1e-4
                    && (a.y - b.y).abs() > 2.0
                    && a.x > scene_col.plot_rect_pt.x + 1.0
                    && a.x < scene_col.plot_rect_pt.right() - 1.0
                {
                    Some((a.x, a.y.min(b.y), a.y.max(b.y)))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    assert!(vert_stems.len() >= 2, "expected Column MeanSem vertical error-bar stems for both bars, got {vert_stems:?}");
}

#[test]
fn graph_fit_memberships_keeps_two_fits_on_one_selection_separate() {
    use curvebook_chart::{CountingUnit, MembershipIdentityState, MembershipResultState, resolve_graph_fit_memberships};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, LinearRegressionSpec, ObservationAccounting, ObservationAccountingKind, RegressionOverlaySpec, ResultSheet,
        ResultStatus,
    };

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for r in 0..6 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 2.0);
    }
    let ds = DataSheet::new(SheetId::new("xy-ov"), "XY", TableArchetype::Xy(xy)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut r1 =
        ResultSheet::new(AnalysisSpec::new("fit-1", "xy-ov", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap();
    r1.status = ResultStatus::UpToDate;
    r1.observation_accounting = Some(ObservationAccounting::new(ObservationAccountingKind::Regression, 6));

    let mut r2 =
        ResultSheet::new(AnalysisSpec::new("fit-2", "xy-ov", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap();
    r2.status = ResultStatus::UpToDate;
    r2.frozen = true;
    r2.observation_accounting =
        Some(ObservationAccounting { omitted_out_of_range: 2, ..ObservationAccounting::new(ObservationAccountingKind::Regression, 4) });

    doc.add_result_sheet(r1).unwrap();
    doc.add_result_sheet(r2).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-two-fits"), &ds).unwrap();
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-1"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let mut s2 = gs.spec.series[0].clone();
    s2.regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-2"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    gs.spec.series.push(s2);

    let memberships = resolve_graph_fit_memberships(&gs, &doc);
    assert_eq!(memberships.len(), 2, "two distinct fits on one selection must not collapse into one count");
    assert_eq!(memberships[0].result_sheet_id, Some(SheetId::new("fit-1")));
    assert_eq!(memberships[0].result_state, MembershipResultState::Current);
    assert_eq!(memberships[0].accounting.map(|a| a.analyzed), Some(6));
    assert_eq!(memberships[0].counting_unit, CountingUnit::FittedObservations);
    assert_eq!(memberships[0].identities, MembershipIdentityState::Unavailable);
    assert_eq!(memberships[1].result_sheet_id, Some(SheetId::new("fit-2")));
    assert_eq!(memberships[1].result_state, MembershipResultState::FrozenSnapshot);
    assert_eq!(memberships[1].accounting.map(|a| (a.analyzed, a.omitted_out_of_range)), Some((4, 2)));
}

#[test]
fn visibility_fixture_display_accounting_covers_5_7_8_10_break_clip_and_log_zero_once() {
    use curvebook_chart::{DisplayLayerKind, DisplayOmissionReason, ResolvedMembership, resolve_graph_fit_memberships};
    use curvebook_doc::{AnalysisKind, AnalysisSpec, AxisScale, AxisSegment, AxisSpec, LinearRegressionSpec, RegressionOverlaySpec};

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = if r < 2 { Cell::excluded_number(y) } else { Cell::number(y) };
    }
    let ds = DataSheet::new(SheetId::new("xy-1085"), "Responses", TableArchetype::Xy(xy)).unwrap();
    let fit_spec = AnalysisSpec::new("fit-1085", "xy-1085", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    let fit_res = curvebook_fit::execute_analysis(&fit_spec, &ds, &Default::default()).unwrap();

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_result_sheet(fit_res).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1085"), &ds).unwrap();
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-1085"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });

    let layer_of = |sc: &curvebook_chart::ChartScene, kind: DisplayLayerKind| {
        sc.display_accounting.iter().find(|e| e.series_index == 0 && e.layer == kind).cloned().expect("layer accounting present")
    };

    let mut log_y = AxisSpec::linear("Response");
    log_y.segments[0].scale = AxisScale::Log10;
    let lin_y = AxisSpec::linear("Response");

    // 5, 7, 8, and 10 visible points across (Y scale, hide_excluded_points); fitted membership stays fixed at 8.
    for (y_axis, hide_excl, exp_active_vis, exp_active_log_omit, exp_zero_log, exp_excl_vis, exp_excl_hidden) in
        [(&log_y, true, 5, 3, 1, 0, 2), (&log_y, false, 5, 3, 1, 2, 0), (&lin_y, true, 8, 0, 0, 0, 2), (&lin_y, false, 8, 0, 0, 2, 0)]
    {
        gs.spec.y_axis = y_axis.clone();
        gs.spec.hide_excluded_points = hide_excl;
        let sc = compile_graph(&gs, &doc).unwrap();
        let active = layer_of(&sc, DisplayLayerKind::ActivePoints);
        let excl = layer_of(&sc, DisplayLayerKind::ExcludedPoints);

        assert_eq!(active.visible_count, exp_active_vis);
        assert_eq!(active.omitted_count(DisplayOmissionReason::NonPositiveOnLogAxis), exp_active_log_omit);
        assert_eq!(active.zero_on_log_count, exp_zero_log);
        assert_eq!(active.total_accounted(), 8);

        assert_eq!(excl.visible_count, exp_excl_vis);
        assert_eq!(excl.omitted_count(DisplayOmissionReason::ExcludedHidden), exp_excl_hidden);
        assert_eq!(excl.total_accounted(), 2);
        assert_eq!(active.visible_count + excl.visible_count, exp_active_vis + exp_excl_vis);
        assert_eq!(active.total_accounted() + excl.total_accounted(), 10);

        let fit_mem = resolve_graph_fit_memberships(&gs, &doc);
        assert_eq!(fit_mem.len(), 1);
        assert_eq!(fit_mem[0].accounting.map(|a| (a.analyzed, a.omitted_excluded)), Some((8, 2)));
        let _ = ResolvedMembership::resolve_for_result(doc.result_sheet(&SheetId::new("fit-1085")).unwrap(), &doc);
    }

    // Manual frame clip vs scale break produce distinct omission reasons.
    let mut clipped_y = AxisSpec::linear("Response");
    clipped_y.segments[0].min = Some(3.0);
    clipped_y.segments[0].max = Some(9.0);
    gs.spec.y_axis = clipped_y;
    gs.spec.hide_excluded_points = true;
    let sc_clip = compile_graph(&gs, &doc).unwrap();
    let clip_active = layer_of(&sc_clip, DisplayLayerKind::ActivePoints);
    assert_eq!(clip_active.omitted_count(DisplayOmissionReason::FrameClipped), 5); // -2, -1, 0, 2, 10
    assert_eq!(clip_active.omitted_count(DisplayOmissionReason::AxisBreakGap), 0);

    let mut broken_y = AxisSpec::linear("Response");
    broken_y.segments = vec![
        AxisSegment { scale: AxisScale::Linear, min: Some(-2.0), max: Some(2.0), ..AxisSegment::default() },
        AxisSegment { scale: AxisScale::Linear, min: Some(6.0), max: Some(10.0), ..AxisSegment::default() },
    ];
    gs.spec.y_axis = broken_y;
    let sc_break = compile_graph(&gs, &doc).unwrap();
    let break_active = layer_of(&sc_break, DisplayLayerKind::ActivePoints);
    assert_eq!(break_active.omitted_count(DisplayOmissionReason::AxisBreakGap), 1); // y = 4
    assert_eq!(break_active.omitted_count(DisplayOmissionReason::FrameClipped), 0);

    // Log-log origin (0.0, 0.0) contributes ONCE to NonPositiveOnLogAxis and zero_on_log_count.
    let mut xy0 = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    for (r, (x, y)) in [(0.0, 0.0), (1.0, 2.0), (2.0, 4.0)].into_iter().enumerate() {
        xy0.x_cells[r][0] = Cell::number(x);
        xy0.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds0 = DataSheet::new(SheetId::new("xy-log0"), "LogLog", TableArchetype::Xy(xy0)).unwrap();
    let mut doc0 = ProjectDocument::default();
    doc0.add_data_sheet(ds0.clone()).unwrap();
    let mut gs0 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-log0"), &ds0).unwrap();
    gs0.spec.x_axis.segments[0].scale = AxisScale::Log10;
    gs0.spec.y_axis.segments[0].scale = AxisScale::Log10;
    let sc0 = compile_graph(&gs0, &doc0).unwrap();
    let a0 = layer_of(&sc0, DisplayLayerKind::ActivePoints);
    assert_eq!(a0.visible_count, 2);
    assert_eq!(a0.omitted_count(DisplayOmissionReason::NonPositiveOnLogAxis), 1);
    assert_eq!(a0.zero_on_log_count, 1);
    assert_eq!(a0.total_accounted(), 3);
}

#[test]
fn factual_captions_reconcile_10_8_5_unknown_units_unequal_groups_stale_norm_and_executed_adjustment() {
    use curvebook_chart::{CaptionClause, FigureCaptionFacts, NormalizationProvenance};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AxisScale, AxisSpec, BracketLabelMode, BracketStyle, ErrorCode, LinearRegressionSpec, MultiplicityMethod,
        MultiplicitySpec, NormalizeAnchor, OneWayAnovaSpec, OneWayMethod, PairwiseBracketSpec, RegressionOverlaySpec, TransformAnalysisSpec,
    };

    // 1. 10/8/5 visibility fixture on log Y: exact reconciliation, unknown units, log != normalization.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = if r < 2 { Cell::excluded_number(y) } else { Cell::number(y) };
    }
    let ds = DataSheet::new(SheetId::new("xy-cap"), "Responses", TableArchetype::Xy(xy)).unwrap();
    let fit_spec = AnalysisSpec::new("fit-cap", "xy-cap", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    let fit_res = curvebook_fit::execute_analysis(&fit_spec, &ds, &Default::default()).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_result_sheet(fit_res).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cap"), &ds).unwrap();
    gs.title = String::from("Dose Response");
    gs.spec.y_axis = AxisSpec::linear("Response");
    gs.spec.y_axis.segments[0].scale = AxisScale::Log10;
    gs.spec.hide_excluded_points = true;
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-cap"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let sc = compile_graph(&gs, &doc).unwrap();
    let facts = FigureCaptionFacts::resolve(&gs, &sc, &doc);
    let english = facts.render_english();
    assert!(english.contains("10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"), "{english}");
    assert!(english.contains("3 non-positive on log axis (1 equal to zero)"), "{english}");
    assert!(english.contains("not data normalisation"), "{english}");
    assert!(english.contains("Y-axis units are not recorded."), "{english}");
    assert!(facts.clauses.contains(&CaptionClause::Normalization(NormalizationProvenance::None)));

    // 2. Stale/Failed results withhold analyzed count and executed adjustment claims.
    doc.result_sheet_mut(&SheetId::new("fit-cap")).unwrap().status = ResultStatus::Dirty;
    let stale_facts = FigureCaptionFacts::resolve(&gs, &sc, &doc);
    let stale_text = stale_facts.render_english();
    assert!(stale_text.contains("stale (pending recalculation); analyzed count and adjustment claims are withheld"), "{stale_text}");
    assert!(!stale_facts.clauses.iter().any(|c| matches!(c, CaptionClause::OmissionReconciliation { .. })));

    doc.result_sheet_mut(&SheetId::new("fit-cap")).unwrap().status =
        ResultStatus::Failed { code: ErrorCode::SolverFailed, message: String::from("boom") };
    let failed_text = FigureCaptionFacts::resolve(&gs, &sc, &doc).render_english();
    assert!(failed_text.contains("failed; analyzed count and adjustment claims are withheld"), "{failed_text}");

    // 3. Unequal groups + executed OneWayAnova multiplicity fallback (KruskalWallis requesting TukeyHsd executes Dunn rank-sum).
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64 + 1.0);
    }
    for r in 0..5 {
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 10.0);
    }
    let cds = DataSheet::new(SheetId::new("col-ug"), "Groups", TableArchetype::Column(col)).unwrap();
    let ow = OneWayAnovaSpec {
        method: OneWayMethod::KruskalWallis,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::default()
    };
    let mut ow_res = ResultSheet::new(AnalysisSpec::new("kw-1", "col-ug", AnalysisKind::OneWayAnova(ow)).unwrap()).unwrap();
    ow_res.status = ResultStatus::UpToDate;
    let mut doc_ug = ProjectDocument::default();
    doc_ug.add_data_sheet(cds.clone()).unwrap();
    doc_ug.add_result_sheet(ow_res).unwrap();
    let mut gs_ug = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ug"), &cds).unwrap();
    gs_ug.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("kw-1"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: None,
        cells: None,
    });
    let sc_ug = compile_graph(&gs_ug, &doc_ug).unwrap();
    let ug_text = FigureCaptionFacts::resolve(&gs_ug, &sc_ug, &doc_ug).render_english();
    assert!(ug_text.contains("Group sizes (unequal): Control (n = 3), Treated (n = 5)."), "{ug_text}");
    assert!(ug_text.contains("Multiplicity adjustment executed: Dunn rank-sum (alpha = 0.05)."), "{ug_text}");
    assert!(!ug_text.contains("Tukey HSD"), "must report executed method, never unexecuted spec intent: {ug_text}");

    // 4. Display-only normalisation (plotted sheet normalised, linked fit reads raw unnormalised table).
    let norm_spec = AnalysisSpec::new(
        "norm-1",
        "xy-cap",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    let mut norm_res = ResultSheet::new(norm_spec).unwrap();
    norm_res.status = ResultStatus::UpToDate;
    doc.result_sheet_mut(&SheetId::new("fit-cap")).unwrap().status = ResultStatus::UpToDate;
    doc.add_result_sheet(norm_res).unwrap();
    let mut gs_norm = gs.clone();
    gs_norm.id = SheetId::new("g-norm");
    gs_norm.spec.primary_source_sheet_id = SheetId::new("norm-1");
    let norm_text = FigureCaptionFacts::resolve(&gs_norm, &sc, &doc).render_english();
    assert!(norm_text.contains("Display-only normalisation:"), "{norm_text}");
    assert!(norm_text.contains("linked analysis used unnormalised input values"), "{norm_text}");

    // 5. Custom formatter overrides clauses cleanly for localization.
    let custom = facts.render_with_formatter(&|c| match c {
        CaptionClause::UnitUnknown { axis } => Some(format!("CUSTOM_UNIT_{axis}")),
        _ => None,
    });
    assert!(custom.contains("CUSTOM_UNIT_Y"), "{custom}");
}

#[test]
fn mixed_series_dispersion_labels_and_legacy_preflight_notice_cover_fd24_and_fd25() {
    use curvebook_chart::FigureCaptionFacts;
    use curvebook_chart::scales::{dispersion_caption_for_graph, legacy_unlabelled_dispersion_preflight_issue};
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec, FigureStyleProfile, GraphicalDataObject, WhiskerMethod};

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).unwrap();
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Treated");
    col.data_sets[2].title = String::from("BoxGrp");
    for r in 0..5 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64 + 10.0);
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 20.0);
        col.data_sets[2].cells[r][0] = Cell::number(r as f64 + 30.0);
    }
    let ds = DataSheet::new(SheetId::new("col-fd24"), "Mixed", TableArchetype::Column(col)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fd24"), &ds).unwrap();
    // Explicit override label on series 0 + mixed SD, 95% CI, and Tukey whiskers.
    gs.spec.series[0].legend_label = Some(String::from("Vehicle (override)"));
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    gs.spec.series[1].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
    gs.spec.series[2].gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        show_outliers: true,
        fill_color: curvebook_palette::Rgba8::rgba(120, 140, 180, 180),
        stroke_color: curvebook_palette::Rgba8::rgb(20, 20, 20),
        show_all_points: false,
    };

    let cap = dispersion_caption_for_graph(&gs.spec, &doc).expect("mixed dispersion caption");
    assert!(cap.contains("Vehicle (override): SD"), "{cap}");
    assert!(cap.contains("Treated: 95% CI"), "{cap}");
    assert!(cap.contains("BoxGrp: whiskers: Tukey 1.5"), "{cap}");

    let scene = compile_graph(&gs, &doc).unwrap();
    let facts_text = FigureCaptionFacts::resolve(&gs, &scene, &doc).render_english();
    assert!(facts_text.contains("Vehicle (override): SD") && facts_text.contains("Treated: 95% CI"), "{facts_text}");

    // UnifiedV1 emits no legacy missing-label preflight notice.
    assert!(legacy_unlabelled_dispersion_preflight_issue(&gs.spec, &doc).is_none());

    // LegacyV1 emits a quiet dismissible info notice without mutating the compiled scene.
    gs.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
    let legacy_scene_before = compile_graph(&gs, &doc).unwrap();
    let issue = legacy_unlabelled_dispersion_preflight_issue(&gs.spec, &doc).expect("legacy FD25 preflight notice");
    assert_eq!(issue.code, "legacy_missing_dispersion_label");
    assert_eq!(issue.severity, "info");
    assert!(issue.message.contains("Vehicle (override): SD") && issue.message.contains("Treated: 95% CI"), "{}", issue.message);
    assert_eq!(compile_graph(&gs, &doc).unwrap().primitives, legacy_scene_before.primitives);

    // Dismissing the advisory silences the preflight notice.
    gs.spec.dismissed_advisories.push(String::from("legacy_missing_dispersion_label"));
    assert!(legacy_unlabelled_dispersion_preflight_issue(&gs.spec, &doc).is_none());
}

#[test]
fn figure_description_verifies_vpd7_linear_log_restyling_example_c_and_empty_view() {
    use curvebook_chart::{DisplayOmissionReason, FigureDescription};
    use curvebook_doc::{AnalysisKind, AnalysisSpec, AxisScale, AxisSpec, LinearRegressionSpec, RegressionOverlaySpec, SizePt};
    use curvebook_palette::PaletteId;

    // 1. VPD7 on Linear, Log10, and after restyling (palette, size, title).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = if r < 2 { Cell::excluded_number(y) } else { Cell::number(y) };
    }
    let ds = DataSheet::new(SheetId::new("xy-vpd7"), "Responses", TableArchetype::Xy(xy)).unwrap();
    let fit_spec = AnalysisSpec::new("fit-vpd7", "xy-vpd7", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    let fit_res = curvebook_fit::execute_analysis(&fit_spec, &ds, &Default::default()).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_result_sheet(fit_res).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-vpd7"), &ds).unwrap();
    gs.title = String::from("VPD7 Plot");
    gs.spec.hide_excluded_points = true;
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-vpd7"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });

    // Linear display: 8 visible active, 2 hidden excluded, all 10 exact values preserved.
    let sc_lin = compile_graph(&gs, &doc).unwrap();
    let d_lin = FigureDescription::from_graph(&gs, &sc_lin, &doc);
    assert!(!d_lin.is_empty_view);
    assert_eq!(d_lin.exact_values.len(), 10);
    assert_eq!(d_lin.exact_values.iter().filter(|v| v.visible).count(), 8);
    assert_eq!(d_lin.exact_values.iter().filter(|v| v.omission_reason == Some(DisplayOmissionReason::ExcludedHidden)).count(), 2);

    // Log10 display: 5 visible active, 3 non-positive on log axis (1 zero), 2 hidden excluded; exact data unchanged.
    gs.spec.y_axis = AxisSpec::linear("Response");
    gs.spec.y_axis.segments[0].scale = AxisScale::Log10;
    let sc_log = compile_graph(&gs, &doc).unwrap();
    let d_log = FigureDescription::from_graph(&gs, &sc_log, &doc);
    assert_eq!(d_log.exact_values.len(), 10);
    assert_eq!(d_log.exact_values.iter().filter(|v| v.visible).count(), 5);
    assert_eq!(d_log.exact_values.iter().filter(|v| v.omission_reason == Some(DisplayOmissionReason::NonPositiveOnLogAxis)).count(), 3);
    assert_eq!(d_log.exact_values.iter().map(|v| (v.x, v.y)).collect::<Vec<_>>(), d_lin.exact_values.iter().map(|v| (v.x, v.y)).collect::<Vec<_>>());
    assert!(d_log.overview.contains("10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"), "{}", d_log.overview);

    // Restyling (palette, canvas size) leaves exact values, omissions, and reconciliation invariant.
    gs.spec.palette = PaletteId::PaulTolMuted;
    gs.spec.canvas_size_pt = SizePt::new(320.0, 220.0);
    let sc_restyle = compile_graph(&gs, &doc).unwrap();
    let d_restyle = FigureDescription::from_graph(&gs, &sc_restyle, &doc);
    assert_eq!(d_restyle.exact_values, d_log.exact_values);
    assert_eq!(d_restyle.omissions, d_log.omissions);
    assert_eq!(d_restyle.caption, d_log.caption);

    // 2. Example c (VPD2) without a fitted model: recover 4 nM, 60%, 35%, +25 pp on Linear & Log10 & restyle.
    let mut ex_xy = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    ex_xy.x_title = String::from("Dose (nM)");
    ex_xy.data_sets[0].title = String::from("Response A (%)");
    ex_xy.data_sets[1].title = String::from("Response B (%)");
    for (r, (d, a, b)) in [(1.0, 15.0, 5.0), (2.0, 30.0, 15.0), (4.0, 60.0, 35.0), (8.0, 80.0, 65.0), (16.0, 95.0, 85.0)].into_iter().enumerate() {
        ex_xy.x_cells[r][0] = Cell::number(d);
        ex_xy.data_sets[0].cells[r][0] = Cell::number(a);
        ex_xy.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ex_ds = DataSheet::new(SheetId::new("xy-exc"), "Dose Gap", TableArchetype::Xy(ex_xy)).unwrap();
    let mut ex_doc = ProjectDocument::default();
    ex_doc.add_data_sheet(ex_ds.clone()).unwrap();
    let mut ex_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-exc"), &ex_ds).unwrap();
    ex_gs.spec.x_axis.title = String::from("Dose (nM)");
    ex_gs.spec.y_axis.title = String::from("Response (%)");
    let d_exc_lin = FigureDescription::from_graph(&ex_gs, &compile_graph(&ex_gs, &ex_doc).unwrap(), &ex_doc);
    let gap_4 = d_exc_lin.signed_comparisons.iter().find(|g| (g.x - 4.0).abs() < 1e-12).expect("gap at 4 nM");
    assert_eq!((gap_4.value_a, gap_4.value_b, gap_4.signed_diff), (60.0, 35.0, 25.0));
    assert_eq!(gap_4.x_unit.as_deref(), Some("nM"));
    assert_eq!(gap_4.diff_unit.as_deref(), Some("percentage points"));
    assert!(d_exc_lin.overview.contains("+25 percentage points at 4 nM (60% vs 35%)"), "{}", d_exc_lin.overview);

    ex_gs.spec.y_axis.segments[0].scale = AxisScale::Log10;
    ex_gs.spec.palette = PaletteId::OkabeIto;
    let d_exc_log = FigureDescription::from_graph(&ex_gs, &compile_graph(&ex_gs, &ex_doc).unwrap(), &ex_doc);
    assert_eq!(d_exc_log.signed_comparisons, d_exc_lin.signed_comparisons);

    // 3. Unit mismatch and repeated X refuse ambiguous subtraction honestly.
    let mut mm_xy = XyTable::new(SubcolumnMode::Single, 2, 2).unwrap();
    mm_xy.data_sets[0].title = String::from("A (%)");
    mm_xy.data_sets[1].title = String::from("B (mg)");
    for r in 0..2 {
        mm_xy.x_cells[r][0] = Cell::number(r as f64 + 1.0);
        mm_xy.data_sets[0].cells[r][0] = Cell::number(10.0);
        mm_xy.data_sets[1].cells[r][0] = Cell::number(5.0);
    }
    let mm_ds = DataSheet::new(SheetId::new("xy-mm"), "Mismatch", TableArchetype::Xy(mm_xy)).unwrap();
    let mut mm_doc = ProjectDocument::default();
    mm_doc.add_data_sheet(mm_ds.clone()).unwrap();
    let mm_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mm"), &mm_ds).unwrap();
    let d_mm = FigureDescription::from_graph(&mm_gs, &compile_graph(&mm_gs, &mm_doc).unwrap(), &mm_doc);
    assert!(d_mm.signed_comparisons.is_empty());
    assert!(d_mm.comparison_unavailable_reason.as_deref().is_some_and(|r| r.contains("units differ")));

    // 4. Empty view explains why zero points are drawn while retaining source observations.
    let mut emp_xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    for r in 0..2 {
        emp_xy.x_cells[r][0] = Cell::number(r as f64 + 1.0);
        emp_xy.data_sets[0].cells[r][0] = Cell::excluded_number(r as f64 + 10.0);
    }
    let emp_ds = DataSheet::new(SheetId::new("xy-emp"), "All Excluded", TableArchetype::Xy(emp_xy)).unwrap();
    let mut emp_doc = ProjectDocument::default();
    emp_doc.add_data_sheet(emp_ds.clone()).unwrap();
    let mut emp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-emp"), &emp_ds).unwrap();
    emp_gs.spec.hide_excluded_points = true;
    let d_emp = FigureDescription::from_graph(&emp_gs, &compile_graph(&emp_gs, &emp_doc).unwrap(), &emp_doc);
    assert!(d_emp.is_empty_view);
    assert!(d_emp.empty_view_reason.as_deref().is_some_and(|r| r.contains("2 source observation(s) remain accessible")));
    assert_eq!(d_emp.exact_values.len(), 2);

    // 5. LegacyV1 profile never draws excluded points even when hide_excluded_points is false.
    let mut legacy_gs = emp_gs.clone();
    legacy_gs.spec.hide_excluded_points = false;
    legacy_gs.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let sc_legacy = compile_graph(&legacy_gs, &emp_doc).unwrap();
    let d_legacy = FigureDescription::from_graph(&legacy_gs, &sc_legacy, &emp_doc);
    assert!(d_legacy.is_empty_view, "LegacyV1 all-excluded graph must report empty view");
    assert!(
        d_legacy.exact_values.iter().all(|v| !v.visible && v.omission_reason == Some(DisplayOmissionReason::ExcludedHidden)),
        "LegacyV1 excluded points must be reported as ExcludedHidden: {:?}",
        d_legacy.exact_values
    );

    // 6. GeneratedSequence X mode preserves X values and computes signed comparisons without x_cells.
    let mut gen_xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    gen_xy.x_mode = XColumnMode::GeneratedSequence { start: 1.0, step: 3.0, progression: curvebook_doc::SequenceProgression::Arithmetic };
    gen_xy.data_sets[0].title = String::from("Response A (%)");
    gen_xy.data_sets[1].title = String::from("Response B (%)");
    for (r, (a, b)) in [(15.0, 5.0), (60.0, 35.0), (95.0, 85.0)].into_iter().enumerate() {
        gen_xy.data_sets[0].cells[r][0] = Cell::number(a);
        gen_xy.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let gen_ds = DataSheet::new(SheetId::new("xy-gen"), "Generated X", TableArchetype::Xy(gen_xy)).unwrap();
    let mut gen_doc = ProjectDocument::default();
    gen_doc.add_data_sheet(gen_ds.clone()).unwrap();
    let mut gen_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-gen"), &gen_ds).unwrap();
    gen_gs.spec.x_axis.title = String::from("Dose (nM)");
    gen_gs.spec.y_axis.title = String::from("Response (%)");
    let d_gen = FigureDescription::from_graph(&gen_gs, &compile_graph(&gen_gs, &gen_doc).unwrap(), &gen_doc);
    assert_eq!(d_gen.exact_values.len(), 6);
    assert!(d_gen.exact_values.iter().all(|v| v.visible && v.x.is_some()), "{:?}", d_gen.exact_values);
    let gen_gap_4 = d_gen.signed_comparisons.iter().find(|g| (g.x - 4.0).abs() < 1e-12).expect("gap at generated X=4");
    assert_eq!((gen_gap_4.value_a, gen_gap_4.value_b, gen_gap_4.signed_diff), (60.0, 35.0, 25.0));

    // 7. RawReplicates XY exposes every replicate subcolumn rather than dropping subcols 1..k.
    let mut rep_xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 2).unwrap();
    rep_xy.x_cells[0][0] = Cell::number(1.0);
    rep_xy.x_cells[1][0] = Cell::number(2.0);
    rep_xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    rep_xy.data_sets[0].cells[0][1] = Cell::number(12.0);
    rep_xy.data_sets[0].cells[1][0] = Cell::number(20.0);
    rep_xy.data_sets[0].cells[1][1] = Cell::number(22.0);
    let rep_ds = DataSheet::new(SheetId::new("xy-rep"), "Replicates", TableArchetype::Xy(rep_xy)).unwrap();
    let mut rep_doc = ProjectDocument::default();
    rep_doc.add_data_sheet(rep_ds.clone()).unwrap();
    let rep_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-rep"), &rep_ds).unwrap();
    let d_rep = FigureDescription::from_graph(&rep_gs, &compile_graph(&rep_gs, &rep_doc).unwrap(), &rep_doc);
    assert_eq!(d_rep.exact_values.len(), 4, "all replicate subcolumns must be exposed: {:?}", d_rep.exact_values);
}

#[test]
fn chart_suppresses_bands_for_persisted_unsupported_fit_precision_classes() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DatasetFitPrecision, FitPrecisionClass, FittedCurveOverlay, NonlinearFitSpec, RegressionOverlaySpec,
        ResultStatus, XyTable,
    };

    for (class, expected_code) in [
        (FitPrecisionClass::ExactZeroResidual, Some("exact_zero_residual_bands_suppressed")),
        (FitPrecisionClass::SaturatedZeroDf, Some("saturated_zero_df_bands_suppressed")),
        (FitPrecisionClass::Underdetermined, Some("underdetermined_bands_suppressed")),
        (FitPrecisionClass::BoundActive, Some("bound_active_bands_suppressed")),
        (FitPrecisionClass::Ambiguous, Some("ambiguous_bands_suppressed")),
        (FitPrecisionClass::Robust, Some("robust_bands_suppressed")),
        (FitPrecisionClass::NearExactNoisy, None),
        (FitPrecisionClass::PositiveDf, None),
    ] {
        let mut doc = ProjectDocument::new("Precision Bands").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
        for (r, (x, y)) in [(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).unwrap();
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        doc.add_data_sheet(DataSheet::new("xy-pb", "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();
        let an = AnalysisSpec::new("res-pb", "xy-pb", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).unwrap();
        let mut rs = ResultSheet::new(an).unwrap();
        rs.status = ResultStatus::UpToDate;
        rs.fit_precision_classes = vec![DatasetFitPrecision { data_set_index: 0, precision_class: class }];
        rs.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("straight_line"),
            converged: true,
            ambiguous: class == FitPrecisionClass::Ambiguous,
            points: vec![
                CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: Some(0.5), ci_upper: Some(1.5), pred_lower: Some(0.0), pred_upper: Some(2.0) },
                CurveSamplePoint { x: 2.0, y: 3.0, ci_lower: Some(2.5), ci_upper: Some(3.5), pred_lower: Some(2.0), pred_upper: Some(4.0) },
            ],
        });
        doc.add_result_sheet(rs).unwrap();
        let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
        gspec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("res-pb"),
            sample_segments: 256,
            show_confidence_band: true,
            show_prediction_band: true,
            shaded_ribbon: true,
        });
        let gs = GraphSheet {
            id: SheetId::new("g-pb"),
            title: String::from("PB"),
            initialized: true,
            spec: gspec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        let scene = compile_graph(&gs, &doc).unwrap();
        if let Some(code) = expected_code {
            assert!(
                scene.warnings.iter().any(|w| w.code == code),
                "expected warning `{code}` for {class:?}, got {:?}",
                scene.warnings.iter().map(|w| &w.code).collect::<Vec<_>>()
            );
        } else {
            assert!(
                scene.warnings.iter().all(|w| !w.code.ends_with("_bands_suppressed")),
                "did not expect band suppression for {class:?}, got {:?}",
                scene.warnings.iter().map(|w| &w.code).collect::<Vec<_>>()
            );
        }
    }
}
