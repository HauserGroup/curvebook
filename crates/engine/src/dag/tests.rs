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

#[test]
fn topological_order_with_dependents_matches_reference_kahn_on_450_sheet_project() {
    use std::collections::{BTreeMap, BTreeSet, VecDeque};

    use curvebook_doc::{
        ConstantValue, EmbeddedTableStyle, GraphSheet, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet,
        InternalLinkKind, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, NonlinearFitSpec, ParameterRule,
        ParameterScope, RectPt, RegressionOverlaySpec, SheetCellRange,
    };

    use super::recalc::walk_origin_info_sheet_id;
    use super::topo::{validate_graph_spec_acyclic, validate_layout_spec_acyclic};

    let mut doc = ProjectDocument::new("450-sheet DAG parity").expect("doc");

    // 10 InfoSheets with interleaved lexicographic prefixes.
    for i in 0..10 {
        let mut info = InfoSheet::new_preseeded(format!("i-{i:03}"), format!("Info {i}")).expect("info");
        info.set_constant("Scale", ConstantValue::Number(2.0 + i as f64), None).expect("const");
        doc.add_info_sheet(info).expect("add info");
    }

    // 110 DataSheets with InfoSheet links and LinkedDataRegion chains.
    let mut data_sheets = Vec::with_capacity(110);
    for i in 0..110 {
        let tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        // Interleave prefixes `a-` and `z-` to stress deterministic lexicographic tie-breaking.
        let id = if i % 2 == 0 { format!("z-data-{i:03}") } else { format!("a-data-{i:03}") };
        let mut ds = DataSheet::new(id, format!("Data {i}"), TableArchetype::Column(tbl)).expect("ds");
        if i % 3 == 0 {
            ds.info_sheet_id = Some(SheetId::new(format!("i-{:03}", i % 10)));
        }
        if i > 0 && i % 2 == 1 {
            let prev_id = format!("z-data-{:03}", i - 1);
            ds.add_linked_region(LinkedDataRegion {
                id: format!("lnk-{i}"),
                spec: ImportLinkSpec {
                    source: LinkSource::InternalSheet {
                        sheet_id: SheetId::new(prev_id),
                        kind: InternalLinkKind::DataSheet,
                        tab_id: None,
                        range: SheetCellRange::default(),
                    },
                    filter: ImportFilterSpec::default(),
                    placement: ImportPlacementSpec::default(),
                },
                target_range: SheetCellRange::default(),
                provenance_summary: String::from("linked chain"),
                owned_cells: None,
            })
            .expect("add link");
        }
        data_sheets.push(ds.clone());
        doc.add_data_sheet(ds).expect("add ds");
    }

    // 150 ResultSheets including deep chains with unpinned InfoConstant hooks and ResultScalar hooks.
    let mut result_ids: Vec<String> = Vec::with_capacity(150);
    for i in 0..150 {
        let res_id = if i % 3 == 0 { format!("m-res-{i:03}") } else { format!("b-res-{i:03}") };
        let src_id = if i < 50 { data_sheets[i % data_sheets.len()].id.as_str().to_owned() } else { result_ids[i - 1].clone() };
        let mut fit = NonlinearFitSpec::new("one_site_fit_ki");
        if i % 4 == 0 {
            fit.parameter_rules.push(ParameterRule {
                name: String::from("Scale"),
                scope: ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("Scale") }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            });
        }
        if i > 12 && i % 6 == 0 {
            fit.parameter_rules.push(ParameterRule {
                name: String::from("Prior"),
                scope: ParameterScope::HookedConstant(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new(result_ids[i - 9].clone()),
                    parameter_key: String::from("Ki"),
                    data_set_index: None,
                }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            });
        }
        let spec = AnalysisSpec::new(res_id.clone(), src_id, AnalysisKind::NonlinearRegression(Box::new(fit))).expect("spec");
        doc.add_result_sheet(ResultSheet::new(spec).expect("rs")).expect("add rs");
        result_ids.push(res_id);
    }

    // 100 GraphSheets referencing DataSheets, ResultSheet overlays, and inline hooks.
    let mut graph_ids = Vec::with_capacity(100);
    for i in 0..100 {
        let gid = format!("g-{i:03}");
        let mut gs = GraphSheet::new_uninitialized_for_data(gid.clone(), &data_sheets[i % data_sheets.len()]).expect("gs");
        gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new(result_ids[i % result_ids.len()].clone()),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        if i % 5 == 0 {
            gs.spec.title = String::from("Plot {{info::Scale}}");
        }
        doc.add_graph_sheet(gs).expect("add gs");
        graph_ids.push(gid);
    }

    // 80 LayoutSheets referencing Graphs and DataSheets.
    for i in 0..80 {
        let mut lspec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
        lspec.items.push(LayoutItem::LiveGraph {
            id: format!("panel-g-{i}"),
            graph_sheet_id: SheetId::new(graph_ids[i % graph_ids.len()].clone()),
            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 80.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        lspec.items.push(LayoutItem::LiveTable {
            id: format!("panel-t-{i}"),
            source_sheet_id: data_sheets[i % data_sheets.len()].id.clone(),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 100.0, 100.0, 60.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
        doc.add_layout_sheet(LayoutSheet::new(format!("l-{i:03}"), format!("Layout {i}"), lspec).expect("ls")).expect("add ls");
    }

    assert_eq!(doc.total_sheet_count(), 450);

    // Reference direct-scan Kahn implementation matching pre-index semantics line-for-line.
    let reference_kahn = |doc: &ProjectDocument| -> (Vec<SheetId>, BTreeMap<SheetId, Vec<SheetId>>) {
        let mut nodes = BTreeSet::new();
        for id in doc
            .data_sheets
            .iter()
            .map(|s| &s.id)
            .chain(doc.info_sheets.iter().map(|s| &s.id))
            .chain(doc.result_sheets.iter().map(|s| &s.id))
            .chain(doc.graph_sheets.iter().map(|s| &s.id))
            .chain(doc.layout_sheets.iter().map(|s| &s.id))
        {
            nodes.insert(id.clone());
        }
        let mut in_degree: BTreeMap<SheetId, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<SheetId, Vec<SheetId>> = BTreeMap::new();
        for id in &nodes {
            in_degree.insert(id.clone(), 0);
            dependents.insert(id.clone(), Vec::new());
        }
        for id in &nodes {
            let deps = doc.upstream_dependencies(id);
            let mut existing_deg = 0usize;
            for dep in deps {
                if nodes.contains(&dep) {
                    existing_deg += 1;
                }
                dependents.entry(dep).or_default().push(id.clone());
            }
            in_degree.insert(id.clone(), existing_deg);
        }
        let mut queue: VecDeque<SheetId> = in_degree.iter().filter(|&(_, &deg)| deg == 0).map(|(id, _)| id.clone()).collect();
        let mut order = Vec::with_capacity(nodes.len());
        while let Some(curr) = queue.pop_front() {
            order.push(curr.clone());
            if let Some(children) = dependents.get(&curr) {
                for child in children {
                    if let Some(deg) = in_degree.get_mut(child) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(child.clone());
                        }
                    }
                }
            }
        }
        for rs in &doc.result_sheets {
            if rs.analysis.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: None, .. }))
                && let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
                && let Some(origin_info) = walk_origin_info_sheet_id(doc, src_id)
            {
                dependents.entry(origin_info.clone()).or_default().push(rs.id.clone());
            }
        }
        (order, dependents)
    };

    let (ref_order, ref_dependents) = reference_kahn(&doc);
    let (indexed_order, indexed_dependents) = topological_order_with_dependents(&doc).expect("acyclic 450-sheet DAG");
    assert_eq!(indexed_order.len(), 450);
    assert_eq!(indexed_order, ref_order, "indexed topological order must match reference Kahn order identically");
    assert_eq!(indexed_dependents, ref_dependents, "indexed dependents map must match reference identically");

    // Verify graph/layout acyclicity validators work over the 450-sheet indexed graph.
    let sample_graph = &doc.graph_sheets[99];
    validate_graph_spec_acyclic(&doc, &sample_graph.id, &sample_graph.spec).expect("valid graph spec");
    let sample_layout = &doc.layout_sheets[79];
    validate_layout_spec_acyclic(&doc, &sample_layout.id, &sample_layout.spec).expect("valid layout spec");

    // Inject a cross-sheet cycle in the 450-sheet graph and verify identical CycleDetected error.
    let mut cyclic = doc.clone();
    cyclic.result_sheets[140].analysis.source_sheet_id = Some(SheetId::new(result_ids[149].clone()));
    let err = topological_order(&cyclic).expect_err("cyclic 450-sheet DAG must fail");
    assert_eq!(err.code, ErrorCode::CycleDetected);
    assert_eq!(err.message(), "cyclic dependency detected across project sheets");
}
