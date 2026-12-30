//! Publication-grade Volcano plot tests (`R26.11`): bounded 2D label repulsion with
//! leader lines, TopN ranking modes, pinned labels, `Xy` `row_titles`, exact-zero
//! `p = 0` ceiling markers, hit counts, natural cutoffs, `-log10(q)`/`log2FC` axes,
//! and 20,000-point hybrid raster NS + crisp vector hits scene compilation.

use curvebook_chart::compile_graph;
use curvebook_chart::scene::{PathCmd, ScenePrimitive};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, GroupedTable, LognormalRowTestMode,
    MAX_VOLCANO_AUTO_LABELS, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, ProjectDocument, SheetId, SubcolumnMode, TableArchetype,
    VolcanoLabelMode, VolcanoLabelRank, VolcanoNsRenderMode, XyTable,
};

fn build_omics_xy_doc(n_rows: usize, include_p_zero: bool) -> (ProjectDocument, GraphSheet) {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n_rows).expect("xy");
    xy.x_title = String::from("log2 Fold Change");
    xy.data_sets[0].title = String::from("FDR q");
    xy.row_titles = (0..n_rows).map(|i| format!("Gene_{i:05}")).collect();
    for i in 0..n_rows {
        let log2fc = if i < 8 {
            2.0 + (i as f64) * 0.25
        } else if i < 16 {
            -2.0 - ((i - 8) as f64) * 0.25
        } else {
            (((i % 120) as f64) - 60.0) * 0.015
        };
        let q = if include_p_zero && i == 0 {
            0.0
        } else if i < 16 {
            10.0_f64.powf(-(4.0 + ((16 - i) as f64) * 0.4))
        } else {
            0.20 + ((i % 75) as f64) * 0.01
        };
        xy.set_x_cell(i, Cell::number(log2fc)).unwrap();
        xy.data_sets[0].cells[i][0] = Cell::number(q);
    }
    let ds = DataSheet::new(SheetId::new("xy-volc"), "Omics Screen", TableArchetype::Xy(xy)).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-volc"), &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs.spec.volcano.p_threshold = Some(0.05);
    gs.spec.volcano.fc_lower = Some(-1.0);
    gs.spec.volcano.fc_upper = Some(1.0);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();
    (doc, gs)
}

#[test]
fn volcano_labels_p_zero_ceiling_hit_counts_and_xy_row_titles() {
    let (mut doc, mut gs) = build_omics_xy_doc(40, true);
    gs.spec.volcano.label_mode = VolcanoLabelMode::TopN;
    gs.spec.volcano.top_n_labels = 8;
    gs.spec.volcano.pinned_labels = vec![String::from("Gene_00025")]; // NS feature explicitly pinned
    doc.graph_sheets[0] = gs.clone();

    let scene = compile_graph(&gs, &doc).expect("compile volcano");
    assert!(scene.warnings.iter().any(|w| w.code == "volcano_p_zero_capped"), "expected p = 0 ceiling warning, got {:?}", scene.warnings);

    // Exact-zero p value must emit TriangleUp polygon marker.
    assert!(
        scene.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Path { path, fill: Some(_), .. }
                if matches!(path.commands.as_slice(), [PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(p2), PathCmd::Close] if p0.y < p1.y && (p1.y - p2.y).abs() < 1e-6)
        )),
        "p = 0 capped hit must emit TriangleUp marker"
    );

    // Verify Gene_00000 and pinned Gene_00025 text labels appear and sit inside plot_rect_pt.
    let texts: Vec<_> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t.rich.plain_text() == "Gene_00000"));
    assert!(texts.iter().any(|t| t.rich.plain_text() == "Gene_00025"));

    let hit_labels: Vec<_> = texts.iter().filter(|t| t.rich.plain_text().starts_with("Gene_")).collect();
    assert_eq!(hit_labels.len(), 9, "8 TopN + 1 pinned label");
    for lbl in &hit_labels {
        assert!(
            lbl.anchor_pt.x >= scene.plot_rect_pt.x
                && lbl.anchor_pt.x <= scene.plot_rect_pt.right()
                && lbl.anchor_pt.y >= scene.plot_rect_pt.y
                && lbl.anchor_pt.y <= scene.plot_rect_pt.bottom(),
            "hit label `{}` outside plot_rect_pt: {:?}",
            lbl.rich.plain_text(),
            lbl.anchor_pt
        );
    }

    // No two placed gene label origins may sit atop the exact same position.
    for i in 0..hit_labels.len() {
        for j in (i + 1)..hit_labels.len() {
            let dx = hit_labels[i].anchor_pt.x - hit_labels[j].anchor_pt.x;
            let dy = hit_labels[i].anchor_pt.y - hit_labels[j].anchor_pt.y;
            assert!(
                dx.abs() >= 4.0 || dy.abs() >= 6.0,
                "labels `{}` and `{}` overlapped",
                hit_labels[i].rich.plain_text(),
                hit_labels[j].rich.plain_text()
            );
        }
    }

    // Hit counts summary must match 8 Up / 8 Down / 24 Below threshold.
    assert!(texts.iter().any(|t| t.rich.plain_text().contains("Up (8)")));
    assert!(texts.iter().any(|t| t.rich.plain_text().contains("Down (8)")));
    assert!(texts.iter().any(|t| t.rich.plain_text().contains("Below threshold (24)")));
    // FDR q Y-axis title detected cleanly from data set title.
    assert!(texts.iter().any(|t| t.rich.plain_text().contains("-log10(q)")));

    // TopN hard cap & PinnedOnly mode.
    gs.spec.volcano.top_n_labels = MAX_VOLCANO_AUTO_LABELS + 50;
    let sc_cap = compile_graph(&gs, &doc).expect("compile capped volcano");
    let capped_gene_labels =
        sc_cap.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("Gene_"))).count();
    assert!(capped_gene_labels <= usize::from(MAX_VOLCANO_AUTO_LABELS) + 1);

    gs.spec.volcano.label_mode = VolcanoLabelMode::PinnedOnly;
    let sc_pinned = compile_graph(&gs, &doc).expect("pinned only");
    let pinned_only: Vec<_> = sc_pinned
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("Gene_") => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert_eq!(pinned_only, vec![String::from("Gene_00025")]);

    // Switching ranking metric still yields clean non-empty labels without errors.
    gs.spec.volcano.label_mode = VolcanoLabelMode::TopN;
    gs.spec.volcano.top_n_labels = 3;
    gs.spec.volcano.pinned_labels.clear();
    gs.spec.volcano.label_rank_by = VolcanoLabelRank::EffectSize;
    let sc_eff = compile_graph(&gs, &doc).expect("effect rank");
    let eff_count = sc_eff.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("Gene_"))).count();
    assert_eq!(eff_count, 3);
}

#[test]
fn volcano_multiple_row_lognormal_and_20k_omics_hybrid_raster_compile() {
    // 1. Linked MultipleRowTTests (Lognormal + BH FDR) emits -log10(q) vs log2 Fold Change.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 4).unwrap();
    grp.data_sets[0].title = String::from("Ctrl");
    grp.data_sets[1].title = String::from("Trt");
    grp.row_titles = vec![String::from("UpG"), String::from("DnG"), String::from("Ns1"), String::from("Ns2")];
    for rep in 0..3 {
        let j = ((rep as f64) - 1.0) * 0.04;
        grp.data_sets[0].cells[0][rep] = Cell::number(2.0 + j);
        grp.data_sets[1].cells[0][rep] = Cell::number(16.0 + j);
        grp.data_sets[0].cells[1][rep] = Cell::number(16.0 + j);
        grp.data_sets[1].cells[1][rep] = Cell::number(2.0 + j);
        grp.data_sets[0].cells[2][rep] = Cell::number(5.0 + j);
        grp.data_sets[1].cells[2][rep] = Cell::number(5.1 + j);
        grp.data_sets[0].cells[3][rep] = Cell::number(6.0 + j);
        grp.data_sets[1].cells[3][rep] = Cell::number(5.9 + j);
    }
    let ds = DataSheet::new(SheetId::new("grp-log"), "Log Screen", TableArchetype::Grouped(grp)).unwrap();
    let spec = AnalysisSpec::new(
        SheetId::new("res-log"),
        SheetId::new("grp-log"),
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            assume_equal_sd: true,
            lognormal_mode: LognormalRowTestMode::Lognormal,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.05, ..MultiplicitySpec::default() },
            ..MultipleRowTestsSpec::default()
        }),
    )
    .unwrap();
    let res = curvebook_stats::run_analysis(&ds, &spec).expect("mrt lognormal");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-log"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_result_sheet(res).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();
    let sc_mr = compile_graph(&gs, &doc).expect("compile linked lognormal volcano");
    assert!(sc_mr.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "-log10(q)")));
    assert!(sc_mr.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "log2 Fold Change")));

    // 2. 20,000-point hybrid raster NS + crisp vector hits scene compile.
    let (mut doc_20k, mut gs_20k) = build_omics_xy_doc(20_000, false);
    gs_20k.spec.volcano.ns_render_mode = VolcanoNsRenderMode::Auto;
    gs_20k.spec.volcano.top_n_labels = 10;
    doc_20k.graph_sheets[0] = gs_20k.clone();
    let sc_20k = compile_graph(&gs_20k, &doc_20k).expect("compile 20k volcano");
    assert!(
        sc_20k.primitives.iter().any(|p| matches!(p, ScenePrimitive::RasterImage(_))),
        "20k Auto volcano must emit RasterImage for >2,500 NS points"
    );
    let filled_vector_paths = sc_20k.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), .. })).count();
    assert!((16..=64).contains(&filled_vector_paths), "expected only crisp vector hit markers + legend swatches (got {filled_vector_paths})");
}

#[test]
fn cb_140_volcano_p_value_header_applies_neg_log10_and_omits_out_of_range_rows() {
    // 1. XY volcano with "P value" header (not FDR/q) keeps -log10 transform & drops p > 1 or p < 0.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy");
    xy.x_title = String::from("log2 Fold Change");
    xy.data_sets[0].title = String::from("P value");
    let rows = [(2.0, 0.001), (-1.5, 0.01), (0.2, 0.5), (3.0, 1.2)];
    for (i, (x, p)) in rows.into_iter().enumerate() {
        xy.set_x_cell(i, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[i][0] = Cell::number(p);
    }
    let ds = DataSheet::new(SheetId::new("xy-p"), "Volcano P", TableArchetype::Xy(xy)).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-p"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();
    let sc = compile_graph(&gs, &doc).expect("xy p volcano");
    assert_eq!(sc.plotted_points.len(), 3, "p = 1.2 out of [0, 1] must be omitted");
    assert!(sc.warnings.iter().any(|w| w.code == "volcano_invalid_p_value"), "expected volcano_invalid_p_value warning: {:?}", sc.warnings);
    // Point p=0.001 (-log10=3) must be higher on screen (smaller Y) than p=0.01 (-log10=2) and p=0.5 (-log10~0.301).
    let y0 = sc.plotted_points.iter().find(|pt| pt.source_cell.row == 0).unwrap().center_pt.y;
    let y1 = sc.plotted_points.iter().find(|pt| pt.source_cell.row == 1).unwrap().center_pt.y;
    let y2 = sc.plotted_points.iter().find(|pt| pt.source_cell.row == 2).unwrap().center_pt.y;
    assert!(y0 < y1 && y1 < y2, "expected -log10 ordering y(0.001) < y(0.01) < y(0.5), got {y0}, {y1}, {y2}");
    // Verify -log10 linearity: (y2 - y0) / (y1 - y0) == (3 - 0.30103) / (3 - 2).
    let expected_ratio = (3.0 - 0.5_f64.log10().abs()) / (3.0 - 2.0);
    let actual_ratio = (y2 - y0) / (y1 - y0);
    assert!((actual_ratio - expected_ratio).abs() < 1e-6, "non-log10 Y scale: actual={actual_ratio} vs expected={expected_ratio}");

    // 2. MultipleVariables volcano with "Adjusted P" header behaves identically.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].title = String::from("log2 Fold Change");
    mv.variables[1].title = String::from("Adjusted P");
    for (i, (x, p)) in [(2.0, 0.001), (-1.5, 0.01), (0.2, 0.5), (-2.0, -0.1)].into_iter().enumerate() {
        mv.variables[0].cells[i] = Cell::number(x);
        mv.variables[1].cells[i] = Cell::number(p);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-p"), "MV Volcano", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mvp"), &ds_mv).unwrap();
    gs_mv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    let mut doc_mv = ProjectDocument::default();
    doc_mv.add_data_sheet(ds_mv).unwrap();
    doc_mv.add_graph_sheet(gs_mv.clone()).unwrap();
    let sc_mv = compile_graph(&gs_mv, &doc_mv).expect("mv p volcano");
    assert_eq!(sc_mv.plotted_points.len(), 3, "p = -0.1 out of [0, 1] must be omitted");
    assert!(sc_mv.warnings.iter().any(|w| w.code == "volcano_invalid_p_value"));
}

#[test]
fn cb_141_cb_142_volcano_unadjusted_p_title_and_exact_two_fold_classification() {
    // 1. CB-141: MultipleRowTTests with MultiplicityMethod::None displays "-log10(P)" (not "-log10(adj. P)").
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    grp.row_titles = vec![String::from("Hit_2x"), String::from("NullGene")];
    grp.data_sets[0].title = String::from("Ctrl");
    grp.data_sets[1].title = String::from("Trt");
    for rep in 0..3 {
        let jit = (rep as f64 - 1.0) * 0.05;
        // Exact 2x mean ratio (4.0 vs 2.0) -> log2(4/2) ~ 0.9999999999999999, P << 0.05
        grp.data_sets[0].cells[0][rep] = Cell::number(4.0 + jit * 2.0);
        grp.data_sets[1].cells[0][rep] = Cell::number(2.0 + jit);
        grp.data_sets[0].cells[1][rep] = Cell::number(5.0 + jit);
        grp.data_sets[1].cells[1][rep] = Cell::number(5.0 + jit);
    }
    let ds = DataSheet::new(SheetId::new("grp-141"), "TwoFold", TableArchetype::Grouped(grp)).unwrap();
    let spec_none = AnalysisSpec::new(
        SheetId::new("res-none"),
        SheetId::new("grp-141"),
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            assume_equal_sd: true,
            lognormal_mode: LognormalRowTestMode::Lognormal,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, threshold: 0.05, ..MultiplicitySpec::default() },
            ..MultipleRowTestsSpec::default()
        }),
    )
    .unwrap();
    let res_none = curvebook_stats::run_analysis(&ds, &spec_none).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-141"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs.spec.volcano.fc_lower = Some(-1.0);
    gs.spec.volcano.fc_upper = Some(1.0);
    gs.spec.volcano.p_threshold = Some(0.05);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_result_sheet(res_none).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let sc_none = compile_graph(&gs, &doc).expect("compile unadjusted volcano");
    let texts: Vec<String> = sc_none
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "-log10(P)"), "unadjusted multiplicity must label '-log10(P)': {texts:?}");
    assert!(!texts.iter().any(|t| t == "-log10(adj. P)"), "must not falsely claim adj. P when multiplicity=None: {texts:?}");
    // CB-142: Exact two-fold Hit_2x (log2FC ~ 1.0) must be classified Up (Up (1), not Up (0)).
    assert!(texts.iter().any(|t| t == "Up (1)"), "exact 2-fold change with P < 0.05 must classify as Up (1): {texts:?}");
}

#[test]
fn cb_784_volcano_pinned_labels_cap_prevents_unbounded_repulsion() {
    let mut doc = ProjectDocument::new("CB-784").unwrap();
    let n_rows = 200;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n_rows).unwrap();
    xy.x_title = String::from("log2FC");
    if let Some(ds0) = xy.data_sets.first_mut() {
        ds0.title = String::from("-log10(P)");
    }
    for r in 0..n_rows {
        xy.set_x_cell(r, Cell::number(2.0 + (r as f64) * 0.01)).unwrap();
        if let Some(cell) = xy.data_sets.first_mut().and_then(|ds| ds.cells.get_mut(r)).and_then(|row| row.first_mut()) {
            *cell = Cell::number(3.0 + (r as f64) * 0.01);
        }
        if let Some(rt) = xy.row_titles.get_mut(r) {
            *rt = String::from("DUP_GENE");
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-784"), "Volc", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let ds_ref = doc.data_sheet(&SheetId::new("xy-784")).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-784"), ds_ref).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs.spec.volcano.top_n_labels = 0;
    gs.spec.volcano.pinned_labels = vec![String::from("DUP_GENE")];

    let sc = compile_graph(&gs, &doc).expect("compile volcano with duplicate pinned labels");
    assert!(
        sc.warnings.iter().any(|w| w.code == "volcano_pinned_labels_truncated"),
        "duplicate pinned labels exceeding cap must emit volcano_pinned_labels_truncated, got {:?}",
        sc.warnings
    );
    let dup_label_count = sc.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "DUP_GENE")).count();
    assert_eq!(dup_label_count, curvebook_doc::MAX_VOLCANO_PINNED_LABELS);
}

#[test]
fn volcano_exact_neg_log10_coordinates_threshold_line_and_hit_counts() {
    use curvebook_palette::LineDashStyle;

    // 10 features with exact powers-of-ten P values (-log10(10^-k) == k):
    // 2 Up (FC >= 1, P <= 0.05), 2 Down (FC <= -1, P <= 0.05), 6 Below threshold.
    let rows: [(f64, i32); 10] = [(2.0, 4), (1.5, 2), (-2.5, 5), (-1.2, 3), (0.5, 3), (-0.4, 2), (2.2, 1), (-1.8, 1), (0.1, 0), (-0.2, 1)];

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, rows.len()).expect("xy");
    xy.x_title = String::from("log2 Fold Change");
    xy.data_sets[0].title = String::from("P value");
    for (r, &(fc, k)) in rows.iter().enumerate() {
        xy.row_titles[r] = format!("Feat_{r}");
        xy.set_x_cell(r, Cell::number(fc)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(10.0_f64.powi(-k));
    }

    let ds = DataSheet::new(SheetId::new("xy-volc-exact"), "Exact Volcano", TableArchetype::Xy(xy)).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-volc-exact"), &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs.spec.volcano.p_threshold = Some(0.05);
    gs.spec.volcano.fc_lower = Some(-1.0);
    gs.spec.volcano.fc_upper = Some(1.0);
    gs.spec.volcano.show_hit_counts = true;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let scene = compile_graph(&gs, &doc).expect("compile exact volcano");
    assert!(scene.warnings.is_empty(), "unexpected warnings: {:?}", scene.warnings);
    assert_eq!(scene.plotted_points.len(), rows.len());

    let (x_min, x_max) = scene.resolved_x_domain.expect("resolved x domain");
    let (y_min, y_max) = scene.resolved_y_domain.expect("resolved y domain");
    let plot = scene.plot_rect_pt;
    let px_to_x = |px: f64| x_min + ((px - plot.x) / plot.width) * (x_max - x_min);
    let py_to_y = |py: f64| y_min + ((plot.bottom() - py) / plot.height) * (y_max - y_min);

    for (r, &(fc, k)) in rows.iter().enumerate() {
        let pt = scene.plotted_points.iter().find(|p| p.source_cell.row == r).unwrap_or_else(|| panic!("missing plotted point for row {r}"));
        let got_x = px_to_x(pt.center_pt.x);
        let got_y = py_to_y(pt.center_pt.y);
        assert!((got_x - fc).abs() < 1e-9, "row {r}: log2FC coordinate {got_x} != {fc}");
        assert!((got_y - f64::from(k)).abs() < 1e-9, "row {r}: -log10(10^-{k}) coordinate {got_y} != {k}");
    }

    // Horizontal dashed threshold line at y = -log10(0.05).
    let horiz_thresh_ys: Vec<f64> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) }
                if st.dash == LineDashStyle::Dashed && path.commands.len() == 2 =>
            {
                if let (PathCmd::MoveTo(p0), PathCmd::LineTo(p1)) = (path.commands[0], path.commands[1])
                    && (p0.y - p1.y).abs() < 1e-6
                    && (p1.x - p0.x).abs() > plot.width * 0.9
                {
                    Some(py_to_y(p0.y))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(horiz_thresh_ys.len(), 1, "expected 1 horizontal dashed p=0.05 threshold line, got {horiz_thresh_ys:?}");
    let expected_p_thresh = -0.05_f64.log10();
    assert!(
        (horiz_thresh_ys[0] - expected_p_thresh).abs() < 1e-9,
        "p=0.05 threshold line y={} != -log10(0.05)={expected_p_thresh}",
        horiz_thresh_ys[0]
    );

    let texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "Up (2)"), "expected `Up (2)` in {texts:?}");
    assert!(texts.iter().any(|t| t == "Down (2)"), "expected `Down (2)` in {texts:?}");
    assert!(texts.iter().any(|t| t == "Below threshold (6)"), "expected `Below threshold (6)` in {texts:?}");
}

#[test]
fn f24_unlinked_xy_volcano_and_column_bland_altman_respect_remapped_series() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable};

    // 1. Unlinked XY Volcano with remapped series [1] reads Y1 (P value) instead of inserted Y0.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    xy.x_title = "log2FC".into();
    xy.data_sets[0].title = "Inserted".into();
    xy.data_sets[1].title = "P value".into();
    for (r, (fc, p_val)) in [(2.5, 0.001), (0.1, 0.8), (-2.2, 0.002)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(fc)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(0.95);
        xy.data_sets[1].cells[r][0] = Cell::number(p_val);
    }
    let ds_xy = DataSheet::new(SheetId::new("xy-volc-f24"), "VolcF24", TableArchetype::Xy(xy)).unwrap();
    let mut gs_volc = GraphSheet::new_uninitialized_for_data(SheetId::new("g-volc-f24"), &ds_xy).unwrap();
    gs_volc.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs_volc.spec.series.try_remove(0); // Remapped to [1].
    let mut doc_v = ProjectDocument::default();
    doc_v.add_data_sheet(ds_xy).unwrap();
    let sc_v = compile_graph(&gs_volc, &doc_v).expect("compile remapped xy volcano");
    assert!(sc_v.plotted_points.iter().all(|p| p.source_cell.col == 1), "XY Volcano must plot remapped series col 1");
    let v_texts: Vec<String> =
        sc_v.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
    assert!(v_texts.iter().any(|t| t == "Up (1)") && v_texts.iter().any(|t| t == "Down (1)"), "expected Up (1) and Down (1) from Y1: {v_texts:?}");

    // 2. Unlinked Column Bland-Altman with remapped series [1, 2] compares MethodA vs MethodB, not Inserted col 0.
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
    col.data_sets[0].title = "Inserted".into();
    col.data_sets[1].title = "MethodA".into();
    col.data_sets[2].title = "MethodB".into();
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(1000.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(10.0 + r as f64);
        col.data_sets[2].cells[r][0] = Cell::number(12.0 + r as f64);
    }
    let ds_ba = DataSheet::new(SheetId::new("col-ba-f24"), "BaF24", TableArchetype::Column(col)).unwrap();
    let mut gs_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba-f24"), &ds_ba).unwrap();
    gs_ba.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs_ba.spec.series.try_remove(0); // Remapped to [1, 2].
    let mut doc_ba = ProjectDocument::default();
    doc_ba.add_data_sheet(ds_ba).unwrap();
    let sc_ba = compile_graph(&gs_ba, &doc_ba).expect("compile remapped ba");
    assert!(sc_ba.plotted_points.iter().all(|p| p.source_cell.col == 1), "Bland-Altman must plot remapped series col 1");
    let ba_texts: Vec<String> =
        sc_ba.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
    assert!(ba_texts.iter().any(|t| t == "Bias: -2.00"), "Bland-Altman must compute Bias=-2.00 for cols [1,2], got {ba_texts:?}");
}

#[test]
fn f46_unlinked_mv_volcano_xy_gap_statistic_and_frozen_stale_bland_altman() {
    use curvebook_doc::{
        BlandAltmanSpec, ColumnDesignHint, ColumnTable, CurveSamplePoint, FittedCurveOverlay, MultipleVariablesTable, ResultScalarEntry, ResultSheet,
        ResultStatus,
    };

    // 1. Unlinked MV Volcano with multivariate=None respects remapped series [1, 2].
    let mut mv = MultipleVariablesTable::new(3, 3).unwrap();
    mv.variables[0].title = "Inserted".into();
    mv.variables[1].title = "log2FC".into();
    mv.variables[2].title = "P value".into();
    for (r, (fc, p_val)) in [(2.5, 0.001), (0.1, 0.8), (-2.2, 0.002)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(0.0);
        mv.variables[1].cells[r] = Cell::number(fc);
        mv.variables[2].cells[r] = Cell::number(p_val);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-volc-f46"), "MvVolcF46", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-volc-f46"), &ds_mv).unwrap();
    gs_mv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gs_mv.spec.multivariate = None;
    gs_mv.spec.series.try_remove(0); // Remapped to [1, 2].
    let mut doc_mv = ProjectDocument::default();
    doc_mv.add_data_sheet(ds_mv).unwrap();
    let sc_mv = compile_graph(&gs_mv, &doc_mv).expect("compile mv volcano");
    assert!(sc_mv.plotted_points.iter().all(|p| p.source_cell.col == 2), "MV Volcano must read remapped series [1, 2]");
    let mv_texts: Vec<String> =
        sc_mv.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
    assert!(mv_texts.iter().any(|t| t == "Up (1)") && mv_texts.iter().any(|t| t == "Down (1)"), "{mv_texts:?}");

    // 2. Unlinked XY Gap Statistic respects remapped series [1, 2].
    let mut xy_gap = XyTable::new(SubcolumnMode::Single, 3, 4).unwrap();
    xy_gap.x_title = "k".into();
    xy_gap.data_sets[0].title = "Inserted".into();
    xy_gap.data_sets[1].title = "Gap(k)".into();
    xy_gap.data_sets[2].title = "SE".into();
    for (r, (k, gap, se)) in [(1.0, 0.2, 0.05), (2.0, 0.6, 0.04), (3.0, 0.55, 0.05), (4.0, 0.4, 0.06)].into_iter().enumerate() {
        xy_gap.set_x_cell(r, Cell::number(k)).unwrap();
        xy_gap.data_sets[0].cells[r][0] = Cell::number(99.0);
        xy_gap.data_sets[1].cells[r][0] = Cell::number(gap);
        xy_gap.data_sets[2].cells[r][0] = Cell::number(se);
    }
    let ds_gap = DataSheet::new(SheetId::new("xy-gap-f46"), "GapF46", TableArchetype::Xy(xy_gap)).unwrap();
    let mut gs_gap = GraphSheet::new_uninitialized_for_data(SheetId::new("g-gap-f46"), &ds_gap).unwrap();
    gs_gap.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot);
    gs_gap.spec.series.try_remove(0); // Remapped to [1, 2].
    let mut doc_gap = ProjectDocument::default();
    doc_gap.add_data_sheet(ds_gap).unwrap();
    let sc_gap = compile_graph(&gs_gap, &doc_gap).expect("compile gap");
    let (_, gap_y_hi) = sc_gap.resolved_y_domain.expect("gap y domain");
    assert!(gap_y_hi < 5.0, "XY Gap Statistic must read remapped series [1, 2], not col 0=99: y_hi={gap_y_hi}");

    // 3. FrozenStale Bland-Altman result does not attach live DataSheet SourceCellIds onto frozen points.
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 3).unwrap();
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number(100.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(50.0 + r as f64);
    }
    let ds_ba = DataSheet::new(SheetId::new("col-ba-fs"), "BaFs", TableArchetype::Column(col)).unwrap();
    let mut res_ba = ResultSheet::new(
        AnalysisSpec::new(SheetId::new("res-ba-fs"), ds_ba.id.clone(), AnalysisKind::BlandAltman(BlandAltmanSpec::default())).unwrap(),
    )
    .unwrap();
    res_ba.frozen = true;
    res_ba.status = ResultStatus::FrozenStale;
    res_ba.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: "BlandAltman".into(),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 10.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 12.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 14.0, y: 3.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    res_ba.scalars.push(ResultScalarEntry { key: "Bias".into(), value: 2.0, units: None, data_set_index: None });
    res_ba.scalars.push(ResultScalarEntry { key: "LoALower".into(), value: 0.04, units: None, data_set_index: None });
    res_ba.scalars.push(ResultScalarEntry { key: "LoAUpper".into(), value: 3.96, units: None, data_set_index: None });
    let mut gs_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba-fs"), &ds_ba).unwrap();
    gs_ba.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs_ba.spec.primary_source_sheet_id = res_ba.id.clone();
    let mut doc_ba = ProjectDocument::default();
    doc_ba.add_data_sheet(ds_ba).unwrap();
    doc_ba.add_result_sheet(res_ba.clone()).unwrap();
    let sc_ba = compile_graph(&gs_ba, &doc_ba).expect("compile frozen stale ba");
    assert_eq!(sc_ba.plotted_points.len(), 3);
    assert!(
        sc_ba.plotted_points.iter().all(|p| p.source_cell.sheet_id == res_ba.id),
        "FrozenStale Bland-Altman must not attach live DataSheet SourceCellIds: {:?}",
        sc_ba.plotted_points
    );
}
