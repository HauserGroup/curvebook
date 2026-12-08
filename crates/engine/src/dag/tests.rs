use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, ResultSheet, TableArchetype, TransformAnalysisSpec,
};

use super::recalc::{compute_dirty_closure, validate_result_sheet_finite};
use super::topo::topological_order_with_dependents;
use super::*;

#[test]
fn self_cycle_on_result_sheet_is_rejected_without_corrupting_doc() {
    let mut doc = ProjectDocument::new("self-cycle-test").expect("doc");
    let tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col table");
    let ds = DataSheet::new("data-1", "Data", TableArchetype::Column(tbl)).expect("data sheet");
    doc.data_sheets.push(ds);

    let analysis =
        AnalysisSpec::new("res-1", "res-1", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }))
            .expect("analysis spec");
    let mut res = ResultSheet::new(analysis).expect("result sheet");
    let out_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("out table");
    res.analyzable_data = Some(DataSheet::new("res-1-out", "Out", TableArchetype::Column(out_tbl)).expect("out"));
    doc.result_sheets.push(res);

    let before = doc.clone();
    let err = recalculate_project(&mut doc).expect_err("self-cycle must fail");
    assert!(err.to_string().contains("self-referential"));
    assert_eq!(doc.result_sheets.len(), before.result_sheets.len());
    assert_eq!(doc.result_sheets[0].status, before.result_sheets[0].status);
}

#[test]
fn empty_unlinked_data_sheet_counts_zero_and_recalc_report_tracks_order() {
    let mut doc = ProjectDocument::new("report-test").expect("doc");
    let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col table");
    tbl.data_sets[0].cells[0][0] = Cell::number(4.0);
    let ds = DataSheet::new("data-1", "Data", TableArchetype::Column(tbl)).expect("ds");
    doc.data_sheets.push(ds);

    let report = recalculate_project_with_report(&mut doc).expect("recalc succeeds");
    assert_eq!(report.evaluated_order, vec![SheetId::new("data-1")]);
    assert!(report.updated_data_sheets.is_empty());
    assert_eq!(report.total_updated(), 0);
}

#[test]
fn validate_result_sheet_finite_rejects_non_finite_outputs() {
    use curvebook_doc::{
        CiBound, CurveSamplePoint, FittedCurveOverlay, LinearRegressionSpec, PairwiseComparisonRecord, ResultCell, ResultScalarEntry, ResultTab,
        ResultTabKind, SequenceProgression, XColumnMode, XyTable,
    };

    let make_base = || -> ResultSheet {
        let spec = AnalysisSpec::new("res-nf", "data-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
        ResultSheet::new(spec).expect("res")
    };
    let id = SheetId::new("res-nf");

    assert!(validate_result_sheet_finite(&make_base(), &id).is_ok());

    let mut r_scalar = make_base();
    r_scalar.scalars.push(ResultScalarEntry { key: String::from("Slope"), data_set_index: None, value: f64::NAN, units: None });
    assert!(validate_result_sheet_finite(&r_scalar, &id).is_err());

    let mut r_tab = make_base();
    r_tab.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("CI")],
        row_labels: vec![String::from("Top")],
        rows: vec![vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(f64::NEG_INFINITY), upper: CiBound::Open }]],
        footnotes: Vec::new(),
    });
    assert!(validate_result_sheet_finite(&r_tab, &id).is_err());

    let mut r_cmp = make_base();
    r_cmp.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("A"),
        label_b: String::from("B"),
        estimate_diff: Some(f64::INFINITY),
        raw_p_or_q: 0.05,
        is_fdr_q: false,
        significant: true,
    });
    assert!(validate_result_sheet_finite(&r_cmp, &id).is_err());

    let mut r_curve = make_base();
    r_curve.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("ba"),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint { x: 1.0, y: f64::INFINITY, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }],
    });
    assert!(validate_result_sheet_finite(&r_curve, &id).is_err());

    let mut r_data = make_base();
    let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 1).expect("xy");
    xy.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: f64::NAN, progression: SequenceProgression::Arithmetic };
    r_data.analyzable_data = Some(DataSheet::new("res-nf-out", "Out", TableArchetype::Xy(xy)).expect("ds"));
    assert!(validate_result_sheet_finite(&r_data, &id).is_err());

    let note = curvebook_doc::FloatingNote::new("note-keep", curvebook_doc::RectPt::new(10.0, 10.0, 120.0, 40.0), "Keep across transient failure");
    r_curve.floating_notes.push(note.clone());
    clear_failed_result_sheet(&mut r_curve, ErrorCode::SolverFailed, String::from("non-finite"));
    assert!(matches!(r_curve.status, ResultStatus::Failed { code: ErrorCode::SolverFailed, .. }));
    assert!(r_curve.fitted_curves.is_empty());
    assert!(r_curve.scalars.is_empty());
    assert!(r_curve.tabs.is_empty());
    assert!(r_curve.analyzable_data.is_none());
    assert_eq!(r_curve.floating_notes, vec![note]);
}

#[test]
fn recompute_result_sheet_routes_all_descriptor_strategies() {
    use curvebook_doc::{
        DescriptiveSpec, LinearRegressionSpec, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, SubcolumnMode, XyTable,
    };

    let mut doc = ProjectDocument::new("descriptor-routing-test").expect("doc");

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy");
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0), (4.0, 8.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("xy ds")).expect("add xy");

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4).expect("col");
    for (r, y) in [10.0, 12.0, 14.0, 16.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("col-1", "Column", TableArchetype::Column(col)).expect("col ds")).expect("add col");

    // Transform strategy
    let tr_spec =
        AnalysisSpec::new("res-tr", "col-1", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true }))
            .expect("tr spec");
    doc.add_result_sheet(ResultSheet::new(tr_spec).expect("tr res")).expect("add tr");

    // Fit strategy
    let fit_spec = AnalysisSpec::new("res-fit", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("fit spec");
    doc.add_result_sheet(ResultSheet::new(fit_spec).expect("fit res")).expect("add fit");

    // Stats strategy
    let stats_spec = AnalysisSpec::new("res-stats", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("stats spec");
    doc.add_result_sheet(ResultSheet::new(stats_spec).expect("stats res")).expect("add stats");

    // PowerWithInfoHooks strategy
    let pwr = PowerAnalysisSpec {
        family: PowerTestFamily::OneSampleT,
        solve_target: PowerSolveTarget::SampleSize,
        effect: PowerEffectSpec::Standardized(0.8),
        ..PowerAnalysisSpec::default()
    };
    let pwr_spec = AnalysisSpec::new("res-pwr", "col-1", AnalysisKind::PowerAnalysis(pwr)).expect("pwr spec");
    doc.add_result_sheet(ResultSheet::new(pwr_spec).expect("pwr res")).expect("add pwr");

    let report = recalculate_project_with_report(&mut doc).expect("recalc succeeds");
    assert!(report.failed_result_sheets.is_empty());
    assert_eq!(report.updated_result_sheets.len(), 4);
    for id in ["res-tr", "res-fit", "res-stats", "res-pwr"] {
        let rs = doc.result_sheet(&SheetId::new(id)).expect("result sheet present");
        assert_eq!(rs.status, ResultStatus::UpToDate, "{id} should be UpToDate");
    }
}

#[test]
fn topological_order_with_dependents_tracks_deleted_upstream_seeds_and_detects_cycles() {
    use curvebook_doc::DescriptiveSpec;

    let mut doc = ProjectDocument::default();
    // Result sheet referencing a deleted/missing upstream sheet ID `deleted-ds`.
    let orphan_spec = AnalysisSpec::new("res-orphan", "deleted-ds", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    doc.add_result_sheet(ResultSheet::new(orphan_spec).expect("res")).expect("add res");

    let (order, dependents) = topological_order_with_dependents(&doc).expect("acyclic");
    assert_eq!(order, vec![SheetId::new("res-orphan")]);
    assert!(
        dependents.get(&SheetId::new("deleted-ds")).is_some_and(|children| children.contains(&SheetId::new("res-orphan"))),
        "dependents map must retain edges from deleted upstream IDs for dirty-closure propagation"
    );
    let dirty = compute_dirty_closure(&doc, &order, &dependents, &[SheetId::new("deleted-ds")], None);
    assert!(dirty.contains(&SheetId::new("res-orphan")));

    // Mutual cycle between two result sheets must still be rejected by Kahn's check alone.
    let mut cyc_doc = ProjectDocument::default();
    let mut spec_a = AnalysisSpec::new("res-a", "res-b", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec a");
    spec_a.source_sheet_id = Some(SheetId::new("res-b"));
    let mut spec_b = AnalysisSpec::new("res-b", "res-a", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec b");
    spec_b.source_sheet_id = Some(SheetId::new("res-a"));
    cyc_doc.add_result_sheet(ResultSheet::new(spec_a).expect("ra")).expect("add ra");
    cyc_doc.add_result_sheet(ResultSheet::new(spec_b).expect("rb")).expect("add rb");
    let err = topological_order(&cyc_doc).expect_err("mutual cycle must fail");
    assert_eq!(err.code, ErrorCode::CycleDetected);
}
