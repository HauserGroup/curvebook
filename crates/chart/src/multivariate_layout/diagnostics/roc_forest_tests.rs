use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CiBound, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, GroupedTable, OneWayAnovaSpec, ProjectDocument,
    ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SizePt, SubcolumnMode, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_testkit::oracle::CaseFile;
use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

use super::{ForestEntry, compute_pooled_forest_entry};
use crate::{ScenePrimitive, TextAnchor, compile_graph};

fn entry(label: &str, estimate: f64, lower: f64, upper: f64) -> ForestEntry {
    ForestEntry {
        label: String::from(label),
        estimate,
        lower,
        upper,
        lower_open: false,
        upper_open: false,
        is_pooled: false,
        is_point_only: false,
        is_unavailable: false,
        is_dimmed: false,
        right_text_override: None,
    }
}

#[test]
fn pooled_fixed_effect_matches_statsmodels_meta_analysis() {
    let oracles = CaseFile::from_json_str(
        "crates/chart/tests/oracles/forest_meta_oracles.json",
        include_str!("../../../tests/oracles/forest_meta_oracles.json"),
    )
    .expect("load forest meta-analysis oracles");
    let lin_case = oracles.case("forest_pooled_fixed_effect_linear").expect("linear case");
    let z = lin_case.input_f64(&oracles.file, "z_95").expect("z_95");
    let lin_est = lin_case.input_f64_vec(&oracles.file, "estimates").expect("estimates");
    let lin_se = lin_case.input_f64_vec(&oracles.file, "se").expect("se");
    let linear = [
        entry("S1", lin_est[0], lin_est[0] - lin_se[0] * z, lin_est[0] + lin_se[0] * z),
        entry("S2", lin_est[1], lin_est[1] - lin_se[1] * z, lin_est[1] + lin_se[1] * z),
    ];
    let mut warnings = Vec::new();
    let pooled = compute_pooled_forest_entry(&linear, false, ConfidenceLevel::DEFAULT_95, &mut warnings).expect("pooled entry");
    assert!(warnings.is_empty());
    assert!(pooled.is_pooled);
    oracles.assert_case(
        "forest_pooled_fixed_effect_linear",
        &[("estimate", pooled.estimate.into()), ("lower", pooled.lower.into()), ("upper", pooled.upper.into())],
    );

    let ratio_case = oracles.case("forest_pooled_fixed_effect_ratio").expect("ratio case");
    let ratio_est = ratio_case.input_f64_vec(&oracles.file, "estimates").expect("estimates");
    let ratio_se = ratio_case.input_f64_vec(&oracles.file, "log_se").expect("log_se");
    let ratio = [
        entry("S1", ratio_est[0], (ratio_est[0].ln() - ratio_se[0] * z).exp(), (ratio_est[0].ln() + ratio_se[0] * z).exp()),
        entry("S2", ratio_est[1], (ratio_est[1].ln() - ratio_se[1] * z).exp(), (ratio_est[1].ln() + ratio_se[1] * z).exp()),
    ];
    let pooled_or = compute_pooled_forest_entry(&ratio, true, ConfidenceLevel::DEFAULT_95, &mut warnings).expect("pooled OR");
    oracles.assert_case(
        "forest_pooled_fixed_effect_ratio",
        &[("estimate", pooled_or.estimate.into()), ("lower", pooled_or.lower.into()), ("upper", pooled_or.upper.into())],
    );
}

#[test]
fn forest_plot_narrow_canvas_fits_study_labels_and_ci_text() {
    let mut grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 2).expect("grp");
    grp.row_titles = vec!["Very Long Multicenter Randomized Trial Study 1".into(), "Very Long Multicenter Randomized Trial Study 2".into()];
    grp.data_sets[0].cells[0] = vec![Cell::number(1.45), Cell::number(1.12), Cell::number(1.88)];
    grp.data_sets[0].cells[1] = vec![Cell::number(1.62), Cell::number(1.20), Cell::number(2.19)];
    let ds = DataSheet::new(SheetId::new("fe-narrow"), "FeNarrow", TableArchetype::Grouped(grp)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fe-narrow"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs.spec.forest_show_pooled_diamond = true;
    gs.spec.canvas_size_pt = SizePt { width: 220.0, height: 180.0 };
    let scene = compile_graph(&gs, &doc).expect("compile");
    let typo = ExportTypography::default();
    for p in &scene.primitives {
        if let ScenePrimitive::Text(t) = p
            && t.rotation_deg == 0.0
            && t.anchor_pt.y >= scene.plot_rect_pt.y
            && t.anchor_pt.y <= scene.plot_rect_pt.bottom()
        {
            let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
            match t.anchor {
                TextAnchor::End => assert!(t.anchor_pt.x - w >= -0.5, "forest label '{}' clipped left", t.rich.plain_text()),
                TextAnchor::Start => assert!(t.anchor_pt.x + w <= scene.width_pt + 0.5, "forest CI '{}' clipped right", t.rich.plain_text()),
                TextAnchor::Middle => {}
            }
        }
    }
}

#[test]
fn forest_x_bounds_pads_linear_and_log_ranges() {
    let grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 1).expect("grp");
    let ds = DataSheet::new(SheetId::new("fe-bounds"), "FeBounds", TableArchetype::Grouped(grp)).expect("ds");
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fe-bounds"), &ds).expect("gs");

    let entries = [entry("A", 2.0, 1.0, 3.0)];
    let (lin_lo, lin_hi) = super::forest_x_bounds(&entries, &gs, 0.0, false);
    assert!((lin_lo - (-0.3)).abs() < 1e-12 && (lin_hi - 3.3).abs() < 1e-12, "linear bounds: ({lin_lo}, {lin_hi})");

    let log_entries = [entry("A", 2.0, 1.0, 4.0)];
    let (log_lo, log_hi) = super::forest_x_bounds(&log_entries, &gs, 1.0, true);
    assert!((log_lo - 0.8).abs() < 1e-12 && (log_hi - 5.0).abs() < 1e-12, "log bounds: ({log_lo}, {log_hi})");

    let (fb_lo, fb_hi) = super::forest_x_bounds(&[], &gs, f64::NAN, true);
    assert!((fb_lo - 0.4).abs() < 1e-12 && (fb_hi - 2.5).abs() < 1e-12, "fallback log bounds: ({fb_lo}, {fb_hi})");
}

#[test]
fn zero_width_and_rounding_width_forest_intervals_are_omitted() {
    let texts_of = |scene: &crate::ChartScene| -> Vec<String> {
        scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect()
    };

    // 1. All-degenerate rows (`[5.0, 5.0]` exact & `[0.3, 0.1+0.2]` 1-ULP) emit `invalid_forest_interval`
    // + `empty_forest` and never render `"5.00 [5.00, 5.00]"`.
    let mut grp_only = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 2).expect("grp");
    grp_only.row_titles = vec![String::from("ExactZero"), String::from("UlpZero")];
    grp_only.data_sets[0].cells[0] = vec![Cell::number(5.0), Cell::number(5.0), Cell::number(5.0)];
    grp_only.data_sets[0].cells[1] = vec![Cell::number(0.3), Cell::number(0.3), Cell::number(0.1 + 0.2)];
    let ds_only = DataSheet::new(SheetId::new("fe-zero-only"), "ZeroOnly", TableArchetype::Grouped(grp_only)).expect("ds");
    let mut doc_only = ProjectDocument::default();
    doc_only.add_data_sheet(ds_only.clone()).expect("add");
    let mut gs_only = GraphSheet::new_uninitialized_for_data(SheetId::new("g-zero-only"), &ds_only).expect("gs");
    gs_only.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    let sc_only = compile_graph(&gs_only, &doc_only).expect("compile");
    assert!(sc_only.warnings.iter().any(|w| w.code == "invalid_forest_interval"), "warnings: {:?}", sc_only.warnings);
    assert!(sc_only.warnings.iter().any(|w| w.code == "empty_forest"), "warnings: {:?}", sc_only.warnings);
    let t_only = texts_of(&sc_only);
    assert!(!t_only.iter().any(|t| t.contains("5.00 [5.00, 5.00]") || t == "ExactZero" || t == "UlpZero"), "texts: {t_only:?}");

    // 2. Mixed valid + zero-width study rows with `forest_show_pooled_diamond = true` omits the zero-width
    // row AND suppresses the pooled diamond with `pooled_diamond_degenerate_ci` (even when >= 2 valid rows remain).
    let mut grp_mix = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 3).expect("grp");
    grp_mix.row_titles = vec![String::from("Study 1"), String::from("Study 2"), String::from("ZeroWidth")];
    grp_mix.data_sets[0].cells[0] = vec![Cell::number(1.0), Cell::number(0.5), Cell::number(1.5)];
    grp_mix.data_sets[0].cells[1] = vec![Cell::number(2.0), Cell::number(1.5), Cell::number(2.5)];
    grp_mix.data_sets[0].cells[2] = vec![Cell::number(5.0), Cell::number(5.0), Cell::number(5.0)];
    let ds_mix = DataSheet::new(SheetId::new("fe-mix"), "Mix", TableArchetype::Grouped(grp_mix)).expect("ds");
    let mut doc_mix = ProjectDocument::default();
    doc_mix.add_data_sheet(ds_mix.clone()).expect("add");
    let mut gs_mix = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mix"), &ds_mix).expect("gs");
    gs_mix.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_mix.spec.forest_show_pooled_diamond = true;
    let sc_mix = compile_graph(&gs_mix, &doc_mix).expect("compile");
    assert!(sc_mix.warnings.iter().any(|w| w.code == "invalid_forest_interval"), "warnings: {:?}", sc_mix.warnings);
    assert!(sc_mix.warnings.iter().any(|w| w.code == "pooled_diamond_degenerate_ci"), "warnings: {:?}", sc_mix.warnings);
    let t_mix = texts_of(&sc_mix);
    assert!(t_mix.iter().any(|t| t == "Study 1") && t_mix.iter().any(|t| t == "Study 2"), "valid studies missing: {t_mix:?}");
    assert!(!t_mix.iter().any(|t| t == "ZeroWidth" || t.contains("5.00 [5.00, 5.00]") || t.contains("Pooled")), "texts: {t_mix:?}");

    // 3. Linked ResultSheet with a zero-width CI row omits it and never falls back to raw columns.
    let spec =
        AnalysisSpec::new(SheetId::new("res-fe-zero"), ds_mix.id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
    let mut res = ResultSheet::new(spec).expect("res");
    res.status = ResultStatus::UpToDate;
    res.tabs.push(ResultTab {
        id: String::from("params"),
        title: String::from("Effects"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Estimate"), String::from("95% CI")],
        row_labels: vec![String::from("ZeroTerm")],
        rows: vec![vec![
            ResultCell::Number { value: 5.0, prefix: None, units: None },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(5.0), upper: CiBound::Finite(5.0) },
        ]],
        footnotes: Vec::new(),
    });
    doc_mix.add_result_sheet(res).expect("add res");
    let mut gs_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-res-zero"), &ds_mix).expect("gs");
    gs_res.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_res.spec.primary_source_sheet_id = SheetId::new("res-fe-zero");
    let sc_res = compile_graph(&gs_res, &doc_mix).expect("compile");
    assert!(sc_res.warnings.iter().any(|w| w.code == "invalid_forest_interval"), "warnings: {:?}", sc_res.warnings);
    assert!(sc_res.warnings.iter().any(|w| w.code == "empty_forest"), "warnings: {:?}", sc_res.warnings);
    assert!(!texts_of(&sc_res).iter().any(|t| t == "ZeroTerm" || t.contains("5.00 [5.00, 5.00]")));
}
