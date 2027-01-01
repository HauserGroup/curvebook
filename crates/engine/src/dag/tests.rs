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
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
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
    let xy = XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 1).expect("xy");
    let mut ds_nf = DataSheet::new("res-nf-out", "Out", TableArchetype::Xy(xy)).expect("ds");
    if let TableArchetype::Xy(ref mut xy_mut) = ds_nf.archetype {
        xy_mut.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: f64::NAN, progression: SequenceProgression::Arithmetic };
    }
    r_data.analyzable_data = Some(ds_nf);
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
                source_digest: None,
                record_source_constants: false,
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

#[test]
fn early_cutoff_skips_unchanged_and_out_of_scope_edits_but_recomputes_on_real_input_changes() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, FloatingNote, ProjectDocument, RectPt,
        ResultSheet, TableArchetype,
    };
    use curvebook_palette::Rgba8;
    use serde_json::json;

    use crate::Session;
    use crate::dag::{RecalcFingerprintCache, recalculate_dirty_with_links_report_cached};

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
    for (col_idx, vals) in [[10.0, 12.0, 14.0, 16.0], [20.0, 22.0, 24.0, 26.0], [100.0, 200.0, 300.0, 400.0]].into_iter().enumerate() {
        for (row_idx, v) in vals.into_iter().enumerate() {
            table.data_sets[col_idx].cells[row_idx][0] = Cell::number(v);
        }
    }

    let ds_id = SheetId::new("data-early-cutoff");
    let rs_id = SheetId::new("res-early-cutoff");
    let ds = DataSheet::new(ds_id.clone(), "Dose Groups", TableArchetype::Column(table)).expect("data sheet");

    let mut spec = AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    // Restrict analysis to columns 0 and 1; column 2 is out of scope.
    spec.selected_data_sets = vec![0, 1];
    let rs = ResultSheet::new(spec).expect("result sheet");

    let mut doc = ProjectDocument::default();
    doc.data_sheets.push(ds);
    doc.result_sheets.push(rs);

    let mut cache = RecalcFingerprintCache::new();
    let (first, _) = recalculate_dirty_with_links_report_cached(&mut doc, std::slice::from_ref(&ds_id), None, None, false, &mut cache)
        .expect("initial cached recalc");
    assert_eq!(first.updated_result_sheets, vec![rs_id.clone()]);
    assert_eq!(cache.len(), 1);

    // 1. Non-computational edits (floating note, color tag, row_titles_expanded) must cut off cleanly.
    doc.data_sheets[0].color_tag = Some(Rgba8::rgba(10, 20, 30, 255));
    doc.data_sheets[0].floating_notes.push(FloatingNote::new("note-1", RectPt::new(0.0, 0.0, 120.0, 60.0), "Lab observation"));
    if let TableArchetype::Column(ref mut ct) = doc.data_sheets[0].archetype {
        ct.row_titles_expanded = true;
    }
    let (meta_pass, _) = recalculate_dirty_with_links_report_cached(&mut doc, std::slice::from_ref(&ds_id), None, None, false, &mut cache)
        .expect("metadata-only recalc");
    assert!(meta_pass.updated_result_sheets.is_empty(), "non-computational metadata edit must trigger early cutoff");

    // 2. Editing an unanalyzed column (column 2, outside selected_data_sets = [0, 1]) must cut off cleanly.
    if let TableArchetype::Column(ref mut ct) = doc.data_sheets[0].archetype {
        ct.data_sets[2].cells[0][0] = Cell::number(999.0);
    }
    let (out_of_scope_pass, _) = recalculate_dirty_with_links_report_cached(&mut doc, std::slice::from_ref(&ds_id), None, None, false, &mut cache)
        .expect("out-of-scope column recalc");
    assert!(out_of_scope_pass.updated_result_sheets.is_empty(), "out-of-scope column edit must trigger early cutoff");

    // 3. Editing an analyzed cell (column 0) must invalidate the fingerprint and recompute.
    if let TableArchetype::Column(ref mut ct) = doc.data_sheets[0].archetype {
        ct.data_sets[0].cells[0][0] = Cell::number(18.0);
    }
    let (in_scope_pass, _) = recalculate_dirty_with_links_report_cached(&mut doc, std::slice::from_ref(&ds_id), None, None, false, &mut cache)
        .expect("in-scope cell recalc");
    assert_eq!(in_scope_pass.updated_result_sheets, vec![rs_id.clone()]);

    // 4. Toggling cell exclusion on an analyzed cell must invalidate and recompute.
    if let TableArchetype::Column(ref mut ct) = doc.data_sheets[0].archetype {
        ct.data_sets[0].cells[0][0].excluded = true;
    }
    let (exclude_pass, _) = recalculate_dirty_with_links_report_cached(&mut doc, std::slice::from_ref(&ds_id), None, None, false, &mut cache)
        .expect("exclusion toggle recalc");
    assert_eq!(exclude_pass.updated_result_sheets, vec![rs_id.clone()]);

    // 5. Session end-to-end: fast table.setCell on out-of-scope column skips recompute,
    //    and undo/redo clears cache cleanly without stale hits.
    let mut session = Session::from_document(doc);
    let initial_report = session.recalculate_all_with_report().expect("session initial recalc");
    assert_eq!(initial_report.updated_result_sheets, vec![rs_id.clone()]);

    let second_report = session.recalculate_all_with_report().expect("session second recalc");
    assert!(second_report.updated_result_sheets.is_empty(), "unchanged session recalculate_all must hit early cutoff");

    let out_of_scope_outcome = session
        .execute("table.setCell", json!({ "sheet_id": "data-early-cutoff", "row": 1, "col": 2, "value": 777.0 }))
        .expect("setCell on unanalyzed column");
    assert_eq!(out_of_scope_outcome.payload["recalculated_sheets"], json!(0));

    let in_scope_outcome = session
        .execute("table.setCell", json!({ "sheet_id": "data-early-cutoff", "row": 1, "col": 0, "value": 42.0 }))
        .expect("setCell on analyzed column");
    assert_eq!(in_scope_outcome.payload["recalculated_sheets"], json!(1));

    assert!(session.undo().expect("undo"));
    let post_undo_report = session.recalculate_all_with_report().expect("recalc after undo");
    assert_eq!(post_undo_report.updated_result_sheets, vec![rs_id]);

    // 6. Transform analyses must recompute when display/shape metadata propagated into output changes.
    let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 3).expect("xy");
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    xy.x_cells[2][0] = Cell::number(3.0);
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    xy.data_sets[0].cells[1][0] = Cell::number(20.0);
    xy.data_sets[0].cells[2][0] = Cell::number(30.0);
    let xy_id = SheetId::new("xy-prune");
    let tr_id = SheetId::new("res-prune");
    let tr_spec = AnalysisSpec::new(
        tr_id.clone(),
        xy_id.clone(),
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::PruneRows { every_k_rows: 1, average_window: false }),
    )
    .expect("prune spec");
    let mut tr_doc = ProjectDocument::default();
    tr_doc.data_sheets.push(DataSheet::new(xy_id.clone(), "XY", TableArchetype::Xy(xy)).expect("ds"));
    tr_doc.result_sheets.push(ResultSheet::new(tr_spec).expect("rs"));
    let mut tr_cache = RecalcFingerprintCache::new();
    let (tr1, _) = recalculate_dirty_with_links_report_cached(&mut tr_doc, std::slice::from_ref(&xy_id), None, None, false, &mut tr_cache)
        .expect("initial transform");
    assert_eq!(tr1.updated_result_sheets, vec![tr_id.clone()]);
    if let TableArchetype::Xy(ref mut tbl) = tr_doc.data_sheets[0].archetype {
        tbl.x_display_decimals = Some(4);
    }
    let (tr2, _) = recalculate_dirty_with_links_report_cached(&mut tr_doc, std::slice::from_ref(&xy_id), None, None, false, &mut tr_cache)
        .expect("recompute after x_display_decimals edit");
    assert_eq!(tr2.updated_result_sheets, vec![tr_id]);
}

#[test]
fn multi_sheet_recalc_shares_calculated_text_and_work_budgets_with_atomic_rollback() {
    use curvebook_doc::{Cell, DataSheet, ErrorCode, MultipleVariablesTable, ProjectDocument, TableArchetype};

    use crate::dag::recalculate_project_with_report;

    // 1. Shared 128 MiB calculated-text budget across multiple DataSheets:
    //    3 sheets * (12,800 rows * 4,096 bytes = 50 MiB) = 150 MiB > 128 MiB (each sheet <= 64 MiB alone).
    let rows_text = 12_800_usize;
    let lit_4k = format!("=\"{}\"", "t".repeat(4_096));
    let mut text_doc = ProjectDocument::new("MultiSheetTextBudget").unwrap();
    for idx in 0..3 {
        let mut mv = MultipleVariablesTable::new(2, rows_text).unwrap();
        mv.variables[0].title = String::from("Seed");
        mv.variables[1].title = String::from("CalcText");
        mv.variables[1].cells[0] = Cell::text(format!("sentinel-sheet-{idx}"));
        mv.variables[1].set_calculated_formula(&lit_4k);
        text_doc.add_data_sheet(DataSheet::new(format!("mv-t-{idx}"), format!("MV {idx}"), TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    }
    let before_text_doc = text_doc.clone();
    let text_err = recalculate_project_with_report(&mut text_doc).expect_err("150 MiB calculated text across 3 sheets must exceed 128 MiB budget");
    assert_eq!(text_err.code, ErrorCode::BadInput);
    assert_eq!(text_doc, before_text_doc, "failed multi-sheet recalculation must roll back all sheets");
    drop(text_doc);
    drop(before_text_doc);

    // 2. Shared 100M row-operation budget across multiple DataSheets:
    //    Each sheet has 300 `(-A)` terms over 40,000 rows (~35.96M static ops < 50M single-sheet cap;
    //    24M dynamic ops charged per sheet), so 1 sheet succeeds alone while 4 sheets exceed 100M ops.
    let rows_ops = 40_000_usize;
    let terms: Vec<&str> = vec!["(-A)"; 300];
    let flat_ops_formula = format!("={}", terms.join(" + "));
    let mut ops_doc = ProjectDocument::new("MultiSheetOpsBudget").unwrap();
    for idx in 0..4 {
        let mut mv = MultipleVariablesTable::new(2, rows_ops).unwrap();
        mv.variables[0].title = String::from("A");
        for r in 0..rows_ops {
            mv.variables[0].cells[r] = Cell::number(1.0);
        }
        mv.variables[1].title = String::from("CalcOps");
        mv.variables[1].cells[0] = Cell::number(42.0);
        mv.variables[1].set_calculated_formula(&flat_ops_formula);
        ops_doc.add_data_sheet(DataSheet::new(format!("mv-o-{idx}"), format!("Ops {idx}"), TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    }
    let mut single_sheet = ops_doc.data_sheets[0].clone();
    assert_eq!(curvebook_transform::evaluate_data_sheet_calculated_variables(&mut single_sheet, None).unwrap(), vec![1]);
    drop(single_sheet);

    let before_ops_doc = ops_doc.clone();
    let ops_err = recalculate_project_with_report(&mut ops_doc).expect_err("4 sheets * ~24M-36M ops must exceed 100M multi-sheet budget");
    assert_eq!(ops_err.code, ErrorCode::ResourceLimit);
    assert_eq!(ops_doc, before_ops_doc, "failed multi-sheet work limit must roll back earlier sheets");
}

#[test]
fn binary_streaming_fingerprint_covers_all_archetypes_and_fails_closed_on_non_finite() {
    use curvebook_doc::analysis::AnalysisRecomputeStrategy;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellValue, ContingencyTable, DataSheet, DescriptiveSpec, MultipleVariablesTable, NestedTable,
        PartsOfWholeTable, ProjectDocument, ResultSheet, SheetId, SurvivalTable, TableArchetype,
    };

    use super::fingerprint::compute_result_input_fingerprint;

    let doc = ProjectDocument::new("Fingerprints").unwrap();

    // Verify MultipleVariables, Nested, Survival, Contingency, and PartsOfWhole hash deterministically
    // and change when cell payloads mutate.
    let mut mv = MultipleVariablesTable::new(2, 2).unwrap();
    mv.variables[0].cells[0] = Cell::number(1.25);
    let mut mv_ds = DataSheet::new("mv1", "MV", TableArchetype::MultipleVariables(mv)).unwrap();
    let rs_mv = ResultSheet::new(AnalysisSpec::new("res-mv", "mv1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    let fp1 = compute_result_input_fingerprint(&doc, &SheetId::new("mv1"), &mv_ds, &rs_mv, AnalysisRecomputeStrategy::Stats).expect("mv fp");
    if let TableArchetype::MultipleVariables(ref mut m) = mv_ds.archetype {
        m.variables[0].cells[0] = Cell::number(1.26);
    }
    let fp2 = compute_result_input_fingerprint(&doc, &SheetId::new("mv1"), &mv_ds, &rs_mv, AnalysisRecomputeStrategy::Stats).expect("mv fp2");
    assert_ne!(fp1, fp2);

    // Non-finite float cell fails closed (returns None).
    if let TableArchetype::MultipleVariables(ref mut m) = mv_ds.archetype {
        m.variables[0].cells[0].value = CellValue::Number(f64::NAN);
    }
    assert!(compute_result_input_fingerprint(&doc, &SheetId::new("mv1"), &mv_ds, &rs_mv, AnalysisRecomputeStrategy::Stats).is_none());

    // Nested, Survival, Contingency, PartsOfWhole also produce distinct fingerprints on cell edits.
    let mut nested = NestedTable::new(2, 2, 2).unwrap();
    nested.groups[0].cells[0][0] = Cell::number(4.0);
    let mut nested_ds = DataSheet::new("n1", "Nested", TableArchetype::Nested(nested)).unwrap();
    let rs_n = ResultSheet::new(AnalysisSpec::new("res-n", "n1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    let n_fp1 = compute_result_input_fingerprint(&doc, &SheetId::new("n1"), &nested_ds, &rs_n, AnalysisRecomputeStrategy::Stats).unwrap();
    if let TableArchetype::Nested(ref mut n) = nested_ds.archetype {
        n.groups[0].cells[0][0].excluded = true;
    }
    let n_fp2 = compute_result_input_fingerprint(&doc, &SheetId::new("n1"), &nested_ds, &rs_n, AnalysisRecomputeStrategy::Stats).unwrap();
    assert_ne!(n_fp1, n_fp2);

    let surv = SurvivalTable::new(2, 2).unwrap();
    let surv_ds = DataSheet::new("s1", "Surv", TableArchetype::Survival(surv)).unwrap();
    let rs_s = ResultSheet::new(AnalysisSpec::new("res-s", "s1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    assert!(compute_result_input_fingerprint(&doc, &SheetId::new("s1"), &surv_ds, &rs_s, AnalysisRecomputeStrategy::Stats).is_some());

    let cont = ContingencyTable::new(2, 2).unwrap();
    let cont_ds = DataSheet::new("c1", "Cont", TableArchetype::Contingency(cont)).unwrap();
    let rs_c = ResultSheet::new(AnalysisSpec::new("res-c", "c1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    assert!(compute_result_input_fingerprint(&doc, &SheetId::new("c1"), &cont_ds, &rs_c, AnalysisRecomputeStrategy::Stats).is_some());

    let pow = PartsOfWholeTable::new(1, 2).unwrap();
    let pow_ds = DataSheet::new("p1", "PoW", TableArchetype::PartsOfWhole(pow)).unwrap();
    let rs_p = ResultSheet::new(AnalysisSpec::new("res-p", "p1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    assert!(compute_result_input_fingerprint(&doc, &SheetId::new("p1"), &pow_ds, &rs_p, AnalysisRecomputeStrategy::Stats).is_some());
}

#[test]
fn dag_error_enrichment_names_missing_excluded_and_degenerate_groups_across_analyses() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CmhSpec, ColumnDesignHint, ColumnTable, CovariateProfile, CurveContrastAdjustment, CurveContrastFamily,
        CurveParameterContrastSpec, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode, GlmFamily, GlmSpec, GroupedTable, LevelOrderKind,
        LevelOrderSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec,
        OneWayMethod, ProjectDocument, ResultSheet, ResultStatus, RocCiMethod, RocSpec, SubcolumnMode, SurvivalAnalysisSpec, TableArchetype,
        TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, VariableRole,
    };

    fn failed_message(doc: &ProjectDocument, res_id: &str) -> String {
        match &doc.result_sheet(&SheetId::new(res_id)).unwrap().status {
            ResultStatus::Failed { message, .. } => message.clone(),
            other => panic!("expected Failed for {res_id}, got {other:?}"),
        }
    }

    // 1. One-way ANOVA: excluded control_column, singleton group_n = 1, and unselected selected_pairs.
    let mut doc = ProjectDocument::new("F14-Enrichment").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[1].title = String::from("LowDose");
    col.data_sets[2].title = String::from("HighDose");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        col.data_sets[0].cells[r][0].excluded = true; // Vehicle completely excluded!
        col.data_sets[1].cells[r][0] = Cell::number(15.0 + r as f64);
        col.data_sets[2].cells[r][0] = Cell::number(25.0 + r as f64);
    }
    doc.add_data_sheet(DataSheet::new("col-ctrl", "Dose Table", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut anova_ctrl = OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova);
    anova_ctrl.multiplicity =
        MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, control_column: Some(0), ..Default::default() };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-anova-ctrl", "col-ctrl", AnalysisKind::OneWayAnova(anova_ctrl)).unwrap()).unwrap())
        .unwrap();

    // Selected pair referencing excluded Vehicle.
    let mut anova_pair = OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova);
    anova_pair.multiplicity = MultiplicitySpec { method: MultiplicityMethod::Bonferroni, selected_pairs: Some(vec![(0, 2)]), ..Default::default() };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-anova-pair", "col-ctrl", AnalysisKind::OneWayAnova(anova_pair)).unwrap()).unwrap())
        .unwrap();

    // Normalize against excluded Vehicle control column.
    let norm_spec = AnalysisSpec::new(
        "res-norm-ctrl",
        "col-ctrl",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
            output_percent: true,
            per_data_set: false,
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(norm_spec).unwrap()).unwrap();

    // 2. Singleton group (n = 1) in Welch one-way ANOVA + ROC DeLong singleton group.
    let mut col_sing = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    col_sing.data_sets[0].title = String::from("Ctrl");
    col_sing.data_sets[1].title = String::from("SingletonArm");
    col_sing.data_sets[2].title = String::from("Treated");
    for r in 0..4 {
        col_sing.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        col_sing.data_sets[2].cells[r][0] = Cell::number(20.0 + r as f64);
    }
    col_sing.data_sets[1].cells[0][0] = Cell::number(14.0);
    doc.add_data_sheet(DataSheet::new("col-sing", "Singleton Table", TableArchetype::Column(col_sing)).unwrap()).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new("res-welch-sing", "col-sing", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::WelchAnova)))
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut roc_spec = AnalysisSpec::new(
        "res-roc-sing",
        "col-sing",
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    )
    .unwrap();
    roc_spec.selected_data_sets = vec![0, 1];
    doc.add_result_sheet(ResultSheet::new(roc_spec).unwrap()).unwrap();

    // 3. Multivariate table with excluded level "Vehicle" for GLM reference_levels, Cox covariate_profile_level,
    //    Two-Group MV, CMH exposure_levels_must_be_2, and NonlinearRegression VsControl.
    let mut mv = MultipleVariablesTable::new(6, 6).unwrap();
    mv.variables[0].title = String::from("Treatment");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false };
    mv.variables[1].title = String::from("Response");
    mv.variables[2].title = String::from("Time");
    mv.variables[3].title = String::from("Status");
    mv.variables[4].title = String::from("OutcomeCat");
    mv.variables[4].lock_role(VariableRole::Categorical);
    mv.variables[5].title = String::from("Stratum");
    mv.variables[5].lock_role(VariableRole::Categorical);
    for r in 0..6 {
        let trt = if r < 3 { "Vehicle" } else { "Drug" };
        let mut trt_cell = Cell::text(trt);
        if r < 3 {
            trt_cell.excluded = true; // Exclude entire Vehicle level!
        }
        mv.variables[0].cells[r] = trt_cell;
        mv.variables[1].cells[r] = Cell::number(10.0 + (r as f64) * 2.5);
        mv.variables[2].cells[r] = Cell::number(5.0 + (r as f64) * 3.0);
        mv.variables[3].cells[r] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
        mv.variables[4].cells[r] = Cell::text(if r % 2 == 0 { "Yes" } else { "No" });
        mv.variables[5].cells[r] = Cell::text("S1");
    }
    doc.add_data_sheet(DataSheet::new("mv-excl", "MV Excluded", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    // GLM with reference_levels targeting missing Vehicle.
    let glm_spec = GlmSpec {
        family: GlmFamily::Linear,
        response_column: 1,
        predictor_columns: vec![0],
        reference_levels: vec![(0, String::from("Vehicle"))],
        ..Default::default()
    };
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-glm-ref", "mv-excl", AnalysisKind::GeneralizedLinearModel(glm_spec)).unwrap()).unwrap(),
    )
    .unwrap();

    // Cox PH with covariate_profile referencing missing Vehicle.
    let cox_spec = SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 2,
        status_column: 3,
        predictor_columns: vec![0],
        reference_levels: Vec::new(),
        tie_method: curvebook_doc::CoxTieMethod::Efron,
        formula: None,
        covariate_profiles: vec![CovariateProfile {
            label: String::from("BaselineProfile"),
            numeric_values: Vec::new(),
            categorical_values: vec![(0, String::from("Vehicle"))],
        }],
        nested_comparison: None,
        emit_cox_snell_residuals: false,
        ci_method: curvebook_doc::RegressionCiMethod::Wald,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        status_codes: None,
    };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-cox-prof", "mv-excl", AnalysisKind::Survival(cox_spec)).unwrap()).unwrap()).unwrap();

    // Two-group MV with Treatment collapsed to only Drug (Vehicle excluded).
    let tg_spec = TwoGroupSpec { method: TwoGroupMethod::WelchT, mv_group_column: Some(0), mv_response_column: Some(1), ..Default::default() };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-tg-mv", "mv-excl", AnalysisKind::TwoGroupComparison(tg_spec)).unwrap()).unwrap())
        .unwrap();

    // CMH with exposure_column = Treatment (only 1 active level left!).
    let cmh_spec = CmhSpec { exposure_column: Some(0), outcome_column: Some(4), stratum_column: Some(5), ..Default::default() };
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-cmh-mv", "mv-excl", AnalysisKind::CochranMantelHaenszel(cmh_spec)).unwrap()).unwrap(),
    )
    .unwrap();

    // NonlinearRegression on MV: (a) VsControl emits warning naming excluded Vehicle;
    // (b) explicitly selecting ONLY excluded Vehicle curve fails naming Vehicle.
    let mut nl_spec = NonlinearFitSpec::new("straight_line");
    nl_spec.mv_group_columns = vec![0];
    nl_spec.mv_x_columns = vec![2];
    nl_spec.mv_y_columns = vec![1];
    nl_spec.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: 1 },
        adjustment: CurveContrastAdjustment::Holm,
        prefer_profile_ci: true,
        ..CurveParameterContrastSpec::default()
    });
    let mut nl_analysis = AnalysisSpec::new("res-nl-ctrl", "mv-excl", AnalysisKind::NonlinearRegression(Box::new(nl_spec.clone()))).unwrap();
    nl_analysis.level_numbering = vec![curvebook_doc::LevelNumbering::single(0, vec![String::from("Drug"), String::from("Vehicle")])];
    doc.add_result_sheet(ResultSheet::new(nl_analysis).unwrap()).unwrap();

    nl_spec.parameter_contrasts = None;
    let mut nl_sel_analysis = AnalysisSpec::new("res-nl-sel", "mv-excl", AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap();
    nl_sel_analysis.selected_data_sets = vec![1];
    nl_sel_analysis.level_numbering = vec![curvebook_doc::LevelNumbering::single(0, vec![String::from("Drug"), String::from("Vehicle")])];
    doc.add_result_sheet(ResultSheet::new(nl_sel_analysis).unwrap()).unwrap();

    // Kaplan-Meier on MV with excluded Vehicle control cohort.
    let km_spec = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, control_column: Some(1), ..Default::default() },
        mv_time_column: Some(2),
        mv_status_column: Some(3),
        mv_group_column: Some(0),
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        status_codes: None,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };
    let mut km_analysis = AnalysisSpec::new("res-km-ctrl", "mv-excl", AnalysisKind::Survival(km_spec)).unwrap();
    km_analysis.level_numbering = vec![curvebook_doc::LevelNumbering::single(0, vec![String::from("Drug"), String::from("Vehicle")])];
    doc.add_result_sheet(ResultSheet::new(km_analysis).unwrap()).unwrap();

    // 4. Grouped table: preselected_pairs OOB/self + F6 three_way_column_count pass-through check.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(2), 6, 2).unwrap();
    gt.row_titles = vec![String::from("WT"), String::from("KO")];
    assert_eq!(gt.data_sets.len(), 6);
    for (c, ds) in gt.data_sets.iter_mut().enumerate() {
        ds.title = format!("Col{}", c + 1);
        assert_eq!(ds.cells.len(), 2);
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(10.0 + (c + r) as f64);
            row[1] = Cell::number(11.0 + (c + r) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("gt-6", "Grouped 6", TableArchetype::Grouped(gt)).unwrap()).unwrap();
    let fac_3w = FactorialAnovaSpec { three_way: true, ..Default::default() };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-fac-f6", "gt-6", AnalysisKind::FactorialAnova(fac_3w)).unwrap()).unwrap()).unwrap();

    let fac_pre = FactorialAnovaSpec {
        comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
        preselected_pairs: vec![(0, 0)],
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
        ..Default::default()
    };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-fac-pre", "gt-6", AnalysisKind::FactorialAnova(fac_pre)).unwrap()).unwrap())
        .unwrap();

    recalculate_project(&mut doc).unwrap();

    let msg_ctrl = failed_message(&doc, "res-anova-ctrl");
    assert!(msg_ctrl.contains("Vehicle") && msg_ctrl.contains("control_column"), "anova ctrl: {msg_ctrl}");

    let msg_pair = failed_message(&doc, "res-anova-pair");
    assert!(msg_pair.contains("Vehicle") && msg_pair.contains("HighDose") && msg_pair.contains("selected_pairs"), "anova pair: {msg_pair}");

    let msg_norm = failed_message(&doc, "res-norm-ctrl");
    assert!(msg_norm.contains("Vehicle"), "norm ctrl: {msg_norm}");

    let msg_welch = failed_message(&doc, "res-welch-sing");
    assert!(msg_welch.contains("SingletonArm") && msg_welch.contains("group_n"), "welch singleton: {msg_welch}");

    let msg_roc = failed_message(&doc, "res-roc-sing");
    assert!(msg_roc.contains("SingletonArm") && msg_roc.contains("DeLong"), "roc singleton: {msg_roc}");

    let msg_glm = failed_message(&doc, "res-glm-ref");
    assert!(msg_glm.contains("Treatment") && msg_glm.contains("Vehicle"), "glm ref: {msg_glm}");

    let msg_cox = failed_message(&doc, "res-cox-prof");
    assert!(msg_cox.contains("Treatment") && msg_cox.contains("Vehicle"), "cox profile/collapsed: {msg_cox}");

    let msg_tg = failed_message(&doc, "res-tg-mv");
    assert!(msg_tg.contains("Treatment") && msg_tg.contains("Vehicle"), "two-group mv: {msg_tg}");

    let msg_cmh = failed_message(&doc, "res-cmh-mv");
    assert!(msg_cmh.contains("Treatment") && msg_cmh.contains("Vehicle") && msg_cmh.contains("exposure_levels_must_be_2"), "cmh mv: {msg_cmh}");

    let nl_ctrl_rs = doc.result_sheet(&SheetId::new("res-nl-ctrl")).unwrap();
    assert!(
        nl_ctrl_rs.checklist.iter().any(|c| c.explanation.contains("Vehicle")),
        "nl vs-control warning must name Vehicle: {:?}",
        nl_ctrl_rs.checklist
    );

    let msg_nl_sel = failed_message(&doc, "res-nl-sel");
    assert!(msg_nl_sel.contains("Vehicle") && msg_nl_sel.contains("selected_data_sets"), "nl selected curve: {msg_nl_sel}");

    let km_rs = doc.result_sheet(&SheetId::new("res-km-ctrl")).unwrap();
    if let ResultStatus::Failed { message, .. } = &km_rs.status {
        assert!(message.contains("Vehicle"), "km excluded control must name Vehicle: {message}");
    }

    // F6 invariant: exact message preserved and MUST NOT expose `three_way_column_count`.
    let msg_f6 = failed_message(&doc, "res-fac-f6");
    assert!(
        msg_f6.contains("grouped three-way ANOVA requires exactly 4 columns") && !msg_f6.contains("three_way_column_count"),
        "F6 message must stay clean: {msg_f6}"
    );

    let msg_pre = failed_message(&doc, "res-fac-pre");
    assert!(msg_pre.contains("WT") && msg_pre.contains("Col1") && msg_pre.contains("preselected_pairs"), "preselected_pairs: {msg_pre}");
}

#[test]
fn end_to_end_monte_carlo_mv_nonlinear_fit_preserves_entry_order_group_identity() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, LevelOrderKind, LevelOrderSpec, MonteCarloSpec, MonteCarloTrackedScalar, MultipleVariablesTable,
        NonlinearFitSpec, ProjectDocument, ResultSheet, ResultStatus, TableArchetype, VariableRole,
    };

    let mut doc = ProjectDocument::new("MC-MV-Fit-F3").unwrap();
    // Two cleanly separated linear curves in an MV table with EntryOrder:
    //   Vehicle (index 0): y = 2 * x + 10
    //   Drug    (index 1): y = 20 * x + 100
    // 4 rows per group (8 rows total): enough to fit cleanly on most bootstrap draws, yet small
    // enough that row 0 flips to "Drug" in ~50% of draws and one group occasionally drops to < 2 distinct X.
    let mut mv = MultipleVariablesTable::new(3, 8).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false };
    mv.variables[1].title = String::from("X");
    mv.variables[2].title = String::from("Y");
    let rows = [
        ("Vehicle", 1.0, 12.0),
        ("Vehicle", 2.0, 14.0),
        ("Vehicle", 3.0, 16.0),
        ("Vehicle", 4.0, 18.0),
        ("Drug", 1.0, 120.0),
        ("Drug", 2.0, 140.0),
        ("Drug", 3.0, 160.0),
        ("Drug", 4.0, 180.0),
    ];
    for (r, (g, x, y)) in rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::number(x);
        mv.variables[2].cells[r] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("mv-nl", "MV NL", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.mv_group_columns = vec![0];
    nl.mv_x_columns = vec![1];
    nl.mv_y_columns = vec![2];
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-nl", "mv-nl", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap()).unwrap())
        .unwrap();
    recalculate_project(&mut doc).unwrap();

    let nl_res = doc.result_sheet(&SheetId::new("res-nl")).unwrap();
    assert_eq!(nl_res.status, ResultStatus::UpToDate);
    let slope_key =
        nl_res.scalars.iter().find(|s| s.data_set_index == Some(0) && (s.value - 2.0).abs() < 1e-6).expect("Vehicle slope = 2").key.clone();
    let drug_slope = nl_res.lookup_scalar(&slope_key, Some(1)).expect("Drug slope");
    assert!((drug_slope - 20.0).abs() < 1e-6, "expected Drug slope 20, got {drug_slope}");

    let mc = MonteCarloSpec {
        seed: 42,
        iterations: 25,
        downstream_result_sheet_id: Some(SheetId::new("res-nl")),
        tracked_scalars: vec![
            MonteCarloTrackedScalar {
                label: String::from("Vehicle Slope"),
                result_sheet_id: Some(SheetId::new("res-nl")),
                parameter_key: slope_key.clone(),
                data_set_index: Some(0),
            },
            MonteCarloTrackedScalar {
                label: String::from("Drug Slope"),
                result_sheet_id: Some(SheetId::new("res-nl")),
                parameter_key: slope_key,
                data_set_index: Some(1),
            },
        ],
        hit_rules: Vec::new(),
        exclude_flagged_fits: false,
    };
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-mc", "mv-nl", AnalysisKind::MonteCarloSimulation(mc)).unwrap()).unwrap()).unwrap();
    recalculate_project(&mut doc).unwrap();

    let mc_res = doc.result_sheet(&SheetId::new("res-mc")).unwrap();
    assert_eq!(mc_res.status, ResultStatus::UpToDate);
    let retained = mc_res.lookup_scalar("RetainedIterations", None).unwrap_or(0.0);
    assert!(retained >= 5.0, "expected retained iterations, got {retained}");
    // Because both curves are exact noiseless lines, EVERY retained draw must keep Vehicle at 2.0
    // and Drug at 20.0 — any EntryOrder flip or dropout shift would contaminate the mean/min/max!
    let veh_mean = mc_res.lookup_scalar("Vehicle Slope (All Mean)", None).expect("veh mean");
    let veh_sd = mc_res.lookup_scalar("Vehicle Slope (All SD)", None).unwrap_or(0.0);
    let drug_mean = mc_res.lookup_scalar("Drug Slope (All Mean)", None).expect("drug mean");
    let drug_sd = mc_res.lookup_scalar("Drug Slope (All SD)", None).unwrap_or(0.0);
    assert!((veh_mean - 2.0).abs() < 1e-4 && veh_sd < 1e-4, "Vehicle contaminated: mean={veh_mean}, sd={veh_sd}");
    assert!((drug_mean - 20.0).abs() < 1e-4 && drug_sd < 1e-4, "Drug contaminated: mean={drug_mean}, sd={drug_sd}");
}
