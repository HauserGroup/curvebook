//! Generated `honest-methods` guard tests for Graph, CLD, Nested & Dispersion Captions
//! (`docs/pitfalls.md #10`).
//!
//! Verifies that rendered scene captions/subtitles (`curvebook_chart::compile_graph`),
//! `format_cld_caption`, `nested_graph_unit_summary`, and `result.generateReport` figure
//! paragraphs truthfully name the ACTUAL executed test, ACTUAL multiplicity correction,
//! ACTUAL effective alpha/Q, and ACTUAL error-bar / whisker / raw-replicate geometry drawn.

use curvebook_chart::{
    CompileOptions, FitSummarySpec, compile_graph, compile_graph_with_options, equation_box::resolve_model_equation_tex, nested_graph_unit_summary,
    scales::dispersion_caption_for_graph,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, Cell, ColorChannelMapping, ColumnDesignHint, ConfidenceLevel, CurveSamplePoint, DataSheet,
    DiagnosticPlotKind, EmbeddedTableStyle, EquationDisplayMode, ErrorBarMetric, ErrorBarSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode,
    FittedCurveOverlay, GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject, LinearRegressionSpec, MultiplicityMethod, MultiplicitySpec,
    MultivariateGraphEncoding, MultivariatePlotMode, NestedAnalysisSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, RectPt as DocRectPt,
    RegressionOverlaySpec, RepeatedMeasuresDesign, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId,
    SizeChannelMapping, SubcolumnMode, SummaryMeasure, SurvivalAnalysisSpec, TableArchetype, TwoGroupMethod, TwoGroupSpec, VariableRole,
    WhiskerMethod, XColumnMode, XyTable,
};
use curvebook_engine::Session;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::cld::format_cld_caption;
use serde_json::json;

use super::{
    assert_no_violations, build_grouped_sheet_simple, build_mv_sheet, build_nested_sheet, build_presummarized_col, build_presummarized_xy,
    compile_session_graph, doc_session, exec_report, exec_spec, fetch_plain_reports, methods_prose_only, push_if_missing, push_if_present,
    scene_has_error_bars, scene_text_strings, tab_by_id,
};
use crate::common::{col_sheet, col_sheet_hint, ok_cmd, survival_sheet, xy_rep_sheet, xy_sheet};

fn find_dispersion_scene_text(texts: &[String]) -> Option<&str> {
    texts.iter().find(|t| t.starts_with("Error bars:") || t.starts_with("Whiskers:") || t.starts_with("Dispersion by series:")).map(String::as_str)
}

fn find_cld_scene_text(texts: &[String]) -> Option<&str> {
    texts.iter().find(|t| t.contains("sharing at least one letter are not significantly different")).map(String::as_str)
}

fn find_nested_scene_text(texts: &[String]) -> Option<&str> {
    texts.iter().find(|t| t.starts_with("n = ") && (t.contains("unit means") || t.contains("inferential error bars"))).map(String::as_str)
}

#[test]
fn honest_models_graph_dispersion_and_small_n_captions() {
    // Datasets for Column (large-n, small-n, mixed-n, non-positive for GeometricMean),
    // Grouped (mixed-n), XY (single, raw reps large-n, raw reps small-n, mixed-n),
    // and pre-summarized (MeanSdN, MeanSemN, MeanCvN, MeanLowHigh, UpperLowerLimits, MedianIqr).
    let ds_col_lg =
        col_sheet("col-lg", "LargeN Column", &[("Ctrl", &[10.0, 11.0, 12.0, 13.0, 14.0, 15.0]), ("Drug", &[20.0, 21.0, 22.0, 23.0, 24.0, 25.0])]);
    let ds_col_sm = col_sheet("col-sm", "SmallN Column", &[("Ctrl", &[10.0, 11.0, 12.0]), ("Drug", &[20.0, 21.0, 22.0])]);
    let ds_col_mix = col_sheet("col-mix", "MixedN Column", &[("SmallGrp", &[10.0, 11.0]), ("LargeGrp", &[20.0, 21.0, 22.0, 23.0, 24.0, 25.0])]);
    let ds_col_neg = col_sheet("col-neg", "Signed Column", &[("Neg", &[-5.0, -2.0, 0.0, 3.0, 6.0]), ("Pos", &[10.0, 12.0, 14.0, 16.0, 18.0])]);
    let ds_grp_mix = build_grouped_sheet_simple(
        "grp-mix",
        "Grouped MixedN",
        &["Low", "High"],
        &[("Veh", &[&[10.0, 11.0], &[15.0, 16.0, 17.0, 18.0, 19.0]]), ("Tx", &[&[12.0, 13.0, 14.0, 15.0, 16.0], &[20.0, 21.0, 22.0, 23.0, 24.0]])],
    );
    let ds_xy_single = xy_sheet("xy-s1", "XY Single", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.0, 4.0, 6.0, 8.0])]);
    let ds_xy_lg = xy_rep_sheet(
        "xy-lg",
        "XY LargeN",
        "X",
        &[1.0, 2.0, 3.0],
        &[("Y", &[&[10.0, 11.0, 12.0, 13.0, 14.0], &[20.0, 21.0, 22.0, 23.0, 24.0], &[30.0, 31.0, 32.0, 33.0, 34.0]])],
    );
    let ds_xy_sm = xy_rep_sheet("xy-sm", "XY SmallN", "X", &[1.0, 2.0, 3.0], &[("Y", &[&[10.0, 11.0], &[20.0, 21.0], &[30.0, 31.0]])]);
    let ds_xy_mlh = build_presummarized_xy(
        "xy-mlh",
        "MeanLowHigh",
        SubcolumnMode::MeanLowHigh,
        &[1.0, 2.0, 3.0],
        &[vec![10.0, 8.0, 12.0], vec![20.0, 17.0, 23.0], vec![30.0, 27.0, 33.0]],
    );
    let ds_col_cvn = build_presummarized_col("col-cvn", "MeanCvN", SubcolumnMode::MeanCvN, &[("A", &[10.0, 15.0, 6.0]), ("B", &[20.0, 10.0, 6.0])]);
    let ds_col_semn = build_presummarized_col("col-semn", "MeanSemN", SubcolumnMode::MeanSemN, &[("A", &[10.0, 1.5, 6.0]), ("B", &[20.0, 2.0, 6.0])]);
    let ds_col_iqr =
        build_presummarized_col("col-iqr", "MedianIqr", SubcolumnMode::MedianIqr, &[("A", &[10.0, 8.0, 12.0]), ("B", &[20.0, 17.0, 23.0])]);

    let mut session = doc_session(
        "Honest Dispersion Captions",
        vec![
            ds_col_lg,
            ds_col_sm,
            ds_col_mix,
            ds_col_neg,
            ds_grp_mix,
            ds_xy_single,
            ds_xy_lg,
            ds_xy_sm,
            ds_xy_mlh,
            ds_col_cvn,
            ds_col_semn,
            ds_col_iqr,
        ],
    );
    let mut violations = Vec::new();

    // 1. Metric parity on large-n Column graph: every error-bar metric must name ONLY itself!
    let metrics = [
        ("g-col-sd", ErrorBarMetric::Sd, "SD", &["SEM", "95% CI", "IQR", "Range"][..]),
        ("g-col-sem", ErrorBarMetric::Sem, "SEM", &["SD", "95% CI", "IQR", "Range"]),
        ("g-col-ci95", ErrorBarMetric::ConfidenceInterval95, "95% CI", &["SD", "SEM", "IQR", "Range"]),
        ("g-col-iqr", ErrorBarMetric::InterquartileRange, "IQR", &["SD", "SEM", "95% CI", "Range"]),
        ("g-col-range", ErrorBarMetric::Range, "Range", &["SD", "SEM", "95% CI", "IQR"]),
    ];
    for (gid, metric, expected, forbidden) in metrics {
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": "col-lg", "kind": "column", "title": gid }));
        for s_idx in 0..2 {
            ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": gid, "series_index": s_idx, "y_error_bars": { "metric": metric } }));
        }
        let (gs, scene) = compile_session_graph(&session, gid);
        let texts = scene_text_strings(&scene);
        let drawn = scene_has_error_bars(&scene);
        let scene_cap = find_dispersion_scene_text(&texts);
        if !drawn {
            violations.push(format!("[{gid}] expected error bars to be drawn for {metric:?}"));
        }
        match scene_cap {
            None => violations.push(format!("[{gid}] error bars drawn for {metric:?} but scene emitted no dispersion subtitle")),
            Some(cap) => {
                push_if_missing(&mut violations, gid, "scene_caption", cap, expected, "dispersion caption must name drawn metric");
                for &ban in forbidden {
                    push_if_present(&mut violations, gid, "scene_caption", cap, ban, "dispersion caption must not name another metric");
                }
            }
        }
        // Check dispersion_caption_for_graph agrees with scene subtitle.
        let helper_cap = dispersion_caption_for_graph(&gs.spec, session.document());
        if helper_cap.as_deref() != scene_cap {
            violations.push(format!("[{gid}] dispersion_caption_for_graph={helper_cap:?} disagrees with rendered scene subtitle={scene_cap:?}"));
        }
    }

    // 1b. Mixed-series Column graph (series 0 = SD, series 1 = SEM) must name BOTH SD and SEM!
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-col-mixed", "data_sheet_id": "col-lg", "kind": "column", "title": "Mixed SD SEM" }));
    ok_cmd(
        &mut session,
        "graph.setSeries",
        json!({ "sheet_id": "g-col-mixed", "series_index": 0, "y_error_bars": { "metric": ErrorBarMetric::Sd } }),
    );
    ok_cmd(
        &mut session,
        "graph.setSeries",
        json!({ "sheet_id": "g-col-mixed", "series_index": 1, "y_error_bars": { "metric": ErrorBarMetric::Sem } }),
    );
    let (_, scene_mixed) = compile_session_graph(&session, "g-col-mixed");
    if let Some(cap) = find_dispersion_scene_text(&scene_text_strings(&scene_mixed)) {
        push_if_missing(&mut violations, "g-col-mixed", "scene_caption", cap, "SD", "mixed graph must name SD");
        push_if_missing(&mut violations, "g-col-mixed", "scene_caption", cap, "SEM", "mixed graph must name SEM");
        push_if_present(&mut violations, "g-col-mixed", "scene_caption", cap, "95% CI", "mixed SD/SEM graph must not name 95% CI");
    } else {
        violations.push(String::from("[g-col-mixed] mixed SD/SEM graph emitted no dispersion caption"));
    }

    // 2. Small-n suppression honesty (`n <= 3`):
    //    (a) Default Column graph on all-small-n table -> NO error bars drawn, NO "Error bars:" caption!
    ok_cmd(
        &mut session,
        "graph.create",
        json!({ "sheet_id": "g-sm-default", "data_sheet_id": "col-sm", "kind": "column", "title": "SmallN Default" }),
    );
    let (_, scene_sm) = compile_session_graph(&session, "g-sm-default");
    let texts_sm = scene_text_strings(&scene_sm);
    if !scene_has_error_bars(&scene_sm)
        && let Some(cap) = find_dispersion_scene_text(&texts_sm)
    {
        violations.push(format!("[g-sm-default] no error bars drawn on small-n column graph, yet scene emitted `{cap}`"));
    }
    // Check methods-report figure dispersion paragraph does NOT lie about suppressed error bars!
    let _ = exec_spec(&mut session, &AnalysisSpec::new("res-col-sm", "col-sm", AnalysisKind::DescriptiveStats(Default::default())).expect("spec"));
    let rep_sm = fetch_plain_reports(&mut session, "res-col-sm");
    if !scene_has_error_bars(&scene_sm) {
        push_if_present(
            &mut violations,
            "g-sm-default",
            "methods_report",
            methods_prose_only(&rep_sm.full_plain),
            "Figure dispersion",
            "methods report must not claim figure error bars when small-n suppression drew none",
        );
    }

    //    (b) Default XY graph on all-small-n table -> NO error bars drawn, NO "Error bars:" caption!
    ok_cmd(
        &mut session,
        "graph.create",
        json!({ "sheet_id": "g-xy-sm-default", "data_sheet_id": "xy-sm", "kind": "xy", "title": "XY SmallN Default" }),
    );
    let (_, scene_xy_sm) = compile_session_graph(&session, "g-xy-sm-default");
    let texts_xy_sm = scene_text_strings(&scene_xy_sm);
    if !scene_has_error_bars(&scene_xy_sm)
        && let Some(cap) = find_dispersion_scene_text(&texts_xy_sm)
    {
        violations.push(format!("[g-xy-sm-default] no error bars drawn on small-n XY graph, yet scene emitted `{cap}`"));
    }

    //    (c) Explicit SD on small-n Column graph -> error bars ARE drawn, caption names SD!
    ok_cmd(
        &mut session,
        "graph.create",
        json!({ "sheet_id": "g-sm-sd", "data_sheet_id": "col-sm", "kind": "column", "title": "SmallN Explicit SD" }),
    );
    for s_idx in 0..2 {
        ok_cmd(
            &mut session,
            "graph.setSeries",
            json!({ "sheet_id": "g-sm-sd", "series_index": s_idx, "y_error_bars": { "metric": ErrorBarMetric::Sd } }),
        );
    }
    let (_, scene_sm_sd) = compile_session_graph(&session, "g-sm-sd");
    let texts_sm_sd = scene_text_strings(&scene_sm_sd);
    if !scene_has_error_bars(&scene_sm_sd) {
        violations.push(String::from("[g-sm-sd] explicit SD on small-n column graph should draw error bars"));
    } else if let Some(cap) = find_dispersion_scene_text(&texts_sm_sd) {
        push_if_missing(&mut violations, "g-sm-sd", "scene_caption", cap, "SD", "explicit SD small-n graph must label SD");
        push_if_present(&mut violations, "g-sm-sd", "scene_caption", cap, "95% CI", "explicit SD graph must not label 95% CI");
    } else {
        violations.push(String::from("[g-sm-sd] explicit SD drew error bars but omitted dispersion subtitle"));
    }

    //    (d) Mixed-n Column & Grouped default graphs -> error bars drawn on n>=5, omitted on n<=3:
    //        caption must say 95% CI AND note omitted small-n group!
    for (gid, src) in [("g-col-mix-default", "col-mix"), ("g-grp-mix-default", "grp-mix")] {
        let kind = if src.starts_with("col") { "column" } else { "grouped" };
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind, "title": gid }));
        let (_, scene_mix) = compile_session_graph(&session, gid);
        let texts_mix = scene_text_strings(&scene_mix);
        if scene_has_error_bars(&scene_mix)
            && let Some(cap) = find_dispersion_scene_text(&texts_mix)
            && cap.contains("95% CI")
            && !cap.contains("not drawn")
        {
            violations.push(format!("[{gid}] mixed-n default 95% CI omitted small-n group(s) without disclosing `not drawn` in caption: `{cap}`"));
        }
    }

    check_presummarized_and_box_dispersion_captions(&mut session, &mut violations);
    assert_no_violations("honest_models_graph_dispersion_captions", &violations);
}

fn check_presummarized_and_box_dispersion_captions(session: &mut Session, violations: &mut Vec<String>) {
    // 3. Single-subcolumn XY table with y_error_bars set -> cannot draw error bars, MUST NOT emit "Error bars:"!
    ok_cmd(session, "graph.create", json!({ "sheet_id": "g-xy-s1", "data_sheet_id": "xy-s1", "kind": "xy", "title": "Single XY" }));
    ok_cmd(session, "graph.setSeries", json!({ "sheet_id": "g-xy-s1", "series_index": 0, "y_error_bars": { "metric": ErrorBarMetric::Sd } }));
    let (_, scene_s1) = compile_session_graph(session, "g-xy-s1");
    let texts_s1 = scene_text_strings(&scene_s1);
    if !scene_has_error_bars(&scene_s1) && find_dispersion_scene_text(&texts_s1).is_some() {
        violations.push(format!(
            "[g-xy-s1] single-subcolumn XY drew no error bars but emitted dispersion caption: {:?}",
            find_dispersion_scene_text(&texts_s1)
        ));
    }

    // 4. Pre-summarized tables: caption must reflect entered subcolumn semantics!
    for (gid, src, kind, n_series, metric, expected, forbidden) in [
        ("g-presum-mlh", "xy-mlh", "xy", 1_usize, ErrorBarMetric::ConfidenceInterval95, "entered limits", "95% CI"),
        ("g-presum-cvn", "col-cvn", "column", 2, ErrorBarMetric::ExplicitSubcolumns, "SD", "SEM"),
        ("g-presum-semn", "col-semn", "column", 2, ErrorBarMetric::ExplicitSubcolumns, "SEM", "SD"),
        ("g-presum-iqr", "col-iqr", "column", 2, ErrorBarMetric::ExplicitSubcolumns, "IQR", "SD"),
    ] {
        ok_cmd(session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": kind, "title": gid }));
        for s_idx in 0..n_series {
            ok_cmd(session, "graph.setSeries", json!({ "sheet_id": gid, "series_index": s_idx, "y_error_bars": { "metric": metric } }));
        }
        let (_, scene) = compile_session_graph(session, gid);
        let texts = scene_text_strings(&scene);
        if scene_has_error_bars(&scene) {
            match find_dispersion_scene_text(&texts) {
                None => violations.push(format!("[{gid}] pre-summarized error bars drawn without dispersion caption")),
                Some(cap) => {
                    push_if_missing(violations, gid, "scene_caption", cap, expected, "pre-summarized caption mismatch");
                    push_if_present(violations, gid, "scene_caption", cap, forbidden, "pre-summarized caption mislabelled metric");
                }
            }
        }
    }

    // 5. GeometricMean summary with SD error bars on strictly positive vs non-positive data!
    ok_cmd(session, "graph.create", json!({ "sheet_id": "g-geo-pos", "data_sheet_id": "col-lg", "kind": "column", "title": "Geo Pos" }));
    for s_idx in 0..2 {
        ok_cmd(
            session,
            "graph.setSeries",
            json!({ "sheet_id": "g-geo-pos", "series_index": s_idx, "summary_measure": SummaryMeasure::GeometricMean, "y_error_bars": { "metric": ErrorBarMetric::Sd } }),
        );
    }
    let (_, scene_geo) = compile_session_graph(session, "g-geo-pos");
    if let Some(cap) = find_dispersion_scene_text(&scene_text_strings(&scene_geo)) {
        push_if_missing(violations, "g-geo-pos", "scene_caption", cap, "geometric SD", "GeometricMean + SD must label geometric SD");
    }

    ok_cmd(session, "graph.create", json!({ "sheet_id": "g-geo-neg", "data_sheet_id": "col-neg", "kind": "column", "title": "Geo Signed" }));
    for s_idx in 0..2 {
        ok_cmd(
            session,
            "graph.setSeries",
            json!({ "sheet_id": "g-geo-neg", "series_index": s_idx, "summary_measure": SummaryMeasure::GeometricMean, "y_error_bars": { "metric": ErrorBarMetric::Sd } }),
        );
    }
    let (_, scene_geo_neg) = compile_session_graph(session, "g-geo-neg");
    if !scene_has_error_bars(&scene_geo_neg)
        && let Some(cap) = find_dispersion_scene_text(&scene_text_strings(&scene_geo_neg))
    {
        violations.push(format!("[g-geo-neg] GeometricMean on non-positive data drew no error bars, yet emitted `{cap}`"));
    }

    // 6. BoxAndWhisker whisker-method caption parity.
    for (gid, w_method, expected) in [
        ("g-box-tukey", WhiskerMethod::Tukey1_5Iqr, "Tukey"),
        ("g-box-minmax", WhiskerMethod::MinToMax, "min"),
        ("g-box-5-95", WhiskerMethod::Percentile5To95, "5\u{2013}95th"),
    ] {
        ok_cmd(session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": "col-lg", "kind": "column", "title": gid }));
        let box_gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: w_method,
            fill_color: Rgba8::rgb(120, 160, 200),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
        for s_idx in 0..2 {
            ok_cmd(session, "graph.setSeries", json!({ "sheet_id": gid, "series_index": s_idx, "gdo": box_gdo, "y_error_bars": null }));
        }
        let (_, scene_box) = compile_session_graph(session, gid);
        match find_dispersion_scene_text(&scene_text_strings(&scene_box)) {
            None => violations.push(format!("[{gid}] BoxAndWhisker omitted whisker caption")),
            Some(cap) => {
                push_if_missing(violations, gid, "scene_caption", cap, "Whiskers:", "box plot must label Whiskers");
                push_if_missing(violations, gid, "scene_caption", cap, expected, "box plot must name configured whisker rule");
                push_if_present(violations, gid, "scene_caption", cap, "Error bars:", "box plot without error bars must not claim Error bars");
            }
        }
    }

    // 7. XY large-n with SEM error bars.
    ok_cmd(session, "graph.create", json!({ "sheet_id": "g-xy-sem", "data_sheet_id": "xy-lg", "kind": "xy", "title": "XY SEM" }));
    ok_cmd(session, "graph.setSeries", json!({ "sheet_id": "g-xy-sem", "series_index": 0, "y_error_bars": { "metric": ErrorBarMetric::Sem } }));
    let (_, scene_xy_sem) = compile_session_graph(session, "g-xy-sem");
    if let Some(cap) = find_dispersion_scene_text(&scene_text_strings(&scene_xy_sem)) {
        push_if_missing(violations, "g-xy-sem", "scene_caption", cap, "SEM", "XY SEM graph must label SEM");
        push_if_present(violations, "g-xy-sem", "scene_caption", cap, "SD", "XY SEM graph must not label SD");
    } else {
        violations.push(String::from("[g-xy-sem] XY SEM drew error bars without dispersion subtitle"));
    }
}

#[test]
fn honest_models_nested_graph_captions_and_fallbacks() {
    let ds_nest_bal = build_nested_sheet(
        "nest-bal",
        "Balanced Mice",
        "Mouse",
        "Well",
        &[
            ("Vehicle", &[&[10.0, 10.5, 11.0], &[11.0, 11.5, 12.0], &[9.5, 10.0, 10.5], &[10.8, 11.2, 11.6], &[10.2, 10.6, 11.0]]),
            ("Drug", &[&[18.0, 18.5, 19.0], &[19.0, 19.5, 20.0], &[17.5, 18.0, 18.5], &[18.8, 19.2, 19.6], &[18.2, 18.6, 19.0]]),
        ],
    );
    let ds_nest_n1 = build_nested_sheet(
        "nest-n1",
        "Single Unit Nested",
        "Mouse",
        "Well",
        &[("Vehicle", &[&[10.0, 10.5, 11.0]]), ("Drug", &[&[18.0, 18.5, 19.0]])],
    );
    let ds_nest_low = build_nested_sheet(
        "nest-low",
        "Three Unit Nested",
        "Donor",
        "Slide",
        &[("Ctrl", &[&[10.0, 10.4], &[11.0, 11.4], &[12.0, 12.4]]), ("Tx", &[&[16.0, 16.4], &[17.0, 17.4], &[18.0, 18.4]])],
    );

    let mut session = doc_session("Honest Nested Captions", vec![ds_nest_bal, ds_nest_n1, ds_nest_low]);
    let mut violations = Vec::new();

    // 1. Balanced 5-mouse/group nested graph with SEM error bars.
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-nest-sem", "data_sheet_id": "nest-bal", "kind": "column", "title": "Nested SEM" }));
    ok_cmd(
        &mut session,
        "graph.setSeries",
        json!({ "sheet_id": "g-nest-sem", "series_index": 0, "y_error_bars": { "metric": ErrorBarMetric::Sem } }),
    );
    let (gs_bal, scene_bal) = compile_session_graph(&session, "g-nest-sem");
    let texts_bal = scene_text_strings(&scene_bal);
    let TableArchetype::Nested(ref nest_bal_tbl) = session.document().data_sheet(&SheetId::new("nest-bal")).unwrap().archetype else {
        panic!("expected nested");
    };
    let summary_bal = nested_graph_unit_summary(&gs_bal, nest_bal_tbl).expect("nested summary");
    push_if_missing(&mut violations, "g-nest-sem", "nested_summary", &summary_bal, "n = 5 mice/group", "must infer pluralized unit noun and n=5");
    push_if_missing(&mut violations, "g-nest-sem", "nested_summary", &summary_bal, "from wells", "must infer replicate noun");
    push_if_missing(&mut violations, "g-nest-sem", "nested_summary", &summary_bal, "SEM", "must name SEM");
    push_if_present(&mut violations, "g-nest-sem", "nested_summary", &summary_bal, "SD", "must not name SD when SEM drawn");
    if let Some(leaked) = find_nested_scene_text(&texts_bal) {
        violations.push(format!("[g-nest-sem] nested unit summary footnote must not be rendered on canvas (VP8.4), found `{leaked}`"));
    }
    let caption_bal = curvebook_chart::FigureCaptionFacts::resolve(&gs_bal, &scene_bal, session.document()).render_english();
    push_if_missing(
        &mut violations,
        "g-nest-sem",
        "figure_caption",
        &caption_bal,
        "n = 5 mice/group",
        "separate figure caption must retain nested unit summary",
    );

    // Also verify methods report includes the exact nested graph summary!
    let _ = exec_spec(
        &mut session,
        &AnalysisSpec::new(
            "res-nest-bal",
            "nest-bal",
            AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: true, ..Default::default() }),
        )
        .expect("spec"),
    );
    let rep_bal = fetch_plain_reports(&mut session, "res-nest-bal");
    push_if_missing(
        &mut violations,
        "g-nest-sem",
        "methods_report",
        &rep_bal.methods_plain,
        &summary_bal,
        "methods report must match nested graph summary",
    );

    // 2. Single-unit (n = 1) nested graph with inferential SEM requested -> MUST omit error bars and disclose omission!
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-nest-n1", "data_sheet_id": "nest-n1", "kind": "column", "title": "Nested N=1" }));
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g-nest-n1", "series_index": 0, "y_error_bars": { "metric": ErrorBarMetric::Sem } }));
    let (gs_n1, scene_n1) = compile_session_graph(&session, "g-nest-n1");
    let texts_n1 = scene_text_strings(&scene_n1);
    let TableArchetype::Nested(ref nest_n1_tbl) = session.document().data_sheet(&SheetId::new("nest-n1")).unwrap().archetype else {
        panic!("expected nested");
    };
    let summary_n1 = nested_graph_unit_summary(&gs_n1, nest_n1_tbl).expect("n1 summary");
    if scene_has_error_bars(&scene_n1) {
        violations.push(String::from("[g-nest-n1] n=1 nested graph must not draw inferential SEM error bars from technical replicates"));
    }
    push_if_missing(
        &mut violations,
        "g-nest-n1",
        "nested_summary",
        &summary_n1,
        "omitted for n = 1",
        "n=1 nested caption must state inferential bars omitted",
    );
    push_if_present(&mut violations, "g-nest-n1", "nested_summary", &summary_n1, "bars show SEM", "n=1 nested caption must not claim SEM bars drawn");
    if let Some(disp) = find_dispersion_scene_text(&texts_n1) {
        violations.push(format!("[g-nest-n1] n=1 nested graph drew no error bars but emitted dispersion subtitle `{disp}`"));
    }

    // 3. Low-unit (n = 3 < 5) nested graph with BoxAndWhisker -> falls back to unit-mean points; must NOT claim whiskers/distributions!
    ok_cmd(
        &mut session,
        "graph.create",
        json!({ "sheet_id": "g-nest-low-box", "data_sheet_id": "nest-low", "kind": "column", "title": "Nested Low Box" }),
    );
    let box_gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        fill_color: Rgba8::rgb(120, 160, 200),
        stroke_color: Rgba8::BLACK,
        show_outliers: true,
        show_all_points: false,
    };
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g-nest-low-box", "series_index": 0, "gdo": box_gdo, "y_error_bars": null }));
    let (gs_low, scene_low) = compile_session_graph(&session, "g-nest-low-box");
    let texts_low = scene_text_strings(&scene_low);
    let TableArchetype::Nested(ref nest_low_tbl) = session.document().data_sheet(&SheetId::new("nest-low")).unwrap().archetype else {
        panic!("expected nested");
    };
    let summary_low = nested_graph_unit_summary(&gs_low, nest_low_tbl).expect("low summary");
    push_if_missing(
        &mut violations,
        "g-nest-low-box",
        "nested_summary",
        &summary_low,
        "points are unit means",
        "low-n nested box fallback must state points are unit means",
    );
    push_if_present(
        &mut violations,
        "g-nest-low-box",
        "nested_summary",
        &summary_low,
        "distributions summarize",
        "all-fallback low-n nested box must not claim distributions drawn",
    );
    if let Some(disp) = find_dispersion_scene_text(&texts_low) {
        violations.push(format!("[g-nest-low-box] all-fallback n=3 nested box plot must not emit whisker caption `{disp}`"));
    }

    assert_no_violations("honest_models_nested_captions", &violations);
}

struct CldExpectation<'a> {
    case_label: &'a str,
    res_id: &'a str,
    graph_id: &'a str,
    alpha_override: Option<f64>,
    expected_test_substrings: &'a [&'a str],
    forbidden_test_substrings: &'a [&'a str],
    expected_cutoff: &'a str,
    forbidden_cutoff: &'a str,
}

fn check_cld_caption_honesty(session: &mut Session, exp: &CldExpectation<'_>, violations: &mut Vec<String>) {
    let CldExpectation {
        case_label,
        res_id,
        graph_id,
        alpha_override,
        expected_test_substrings,
        forbidden_test_substrings,
        expected_cutoff,
        forbidden_cutoff,
    } = *exp;
    let sheet = session.document().result_sheet(&SheetId::new(res_id)).expect("res sheet").clone();
    let (_, scene) = compile_session_graph(session, graph_id);
    let texts = scene_text_strings(&scene);
    let helper_caption = format_cld_caption(&sheet, alpha_override);
    let scene_caption = find_cld_scene_text(&texts);
    let rep_methods = exec_report(session, res_id, "plain", "methods");
    let rep_full = exec_report(session, res_id, "plain", "full");

    if scene_caption.is_none() {
        violations.push(format!("[{case_label}] CLD enabled on `{graph_id}` (warnings={:?}) but no CLD caption rendered in scene", scene.warnings));
    } else if scene_caption != Some(helper_caption.as_str()) {
        violations.push(format!("[{case_label}] rendered CLD caption {:?} != format_cld_caption {:?}", scene_caption, helper_caption));
    }

    // Check helper caption, rendered scene caption, AND both methods-report scopes!
    let surfaces: Vec<(&str, &str)> = [
        Some(("cld_caption", helper_caption.as_str())),
        scene_caption.map(|c| ("scene_cld", c)),
        Some(("methods_report", rep_methods.as_str())),
        Some(("full_report", methods_prose_only(&rep_full))),
    ]
    .into_iter()
    .flatten()
    .collect();

    for (surface, txt) in surfaces {
        for &need in expected_test_substrings {
            push_if_missing(violations, case_label, surface, txt, need, "CLD surface must name executed test");
        }
        for &ban in forbidden_test_substrings {
            push_if_present(violations, case_label, surface, txt, ban, "CLD surface must not misname test");
        }
        if !expected_cutoff.is_empty() {
            push_if_missing(violations, case_label, surface, txt, expected_cutoff, "CLD surface must state effective alpha/Q");
        }
        if !forbidden_cutoff.is_empty() && (surface == "cld_caption" || surface == "scene_cld") {
            push_if_present(violations, case_label, surface, txt, forbidden_cutoff, "CLD caption must not state wrong alpha/Q");
        }
    }

    // Cross-check against ResultSheet multiple-comparisons tab: if the tab computed UNADJUSTED P
    // values (never false-positiving on "Adjusted P" + "Marginal CI"), CLD caption must disclose it!
    if let Some(mc_tab) = sheet.tabs.iter().find(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons) {
        let has_unadjusted_p_col = mc_tab.column_headers.iter().any(|h| h.to_ascii_lowercase().contains("unadjusted p"));
        let has_adjusted_p_col = mc_tab.column_headers.iter().any(|h| {
            let hl = h.to_ascii_lowercase();
            (hl.contains("adjusted p") && !hl.contains("unadjusted")) || hl.contains("fdr q")
        });
        let title_l = mc_tab.title.to_ascii_lowercase();
        let tab_is_unadjusted = has_unadjusted_p_col
            || (!has_adjusted_p_col
                && (title_l.contains("uncorrected")
                    || title_l.contains("unadjusted")
                    || title_l.contains("fisher")
                    || mc_tab.footnotes.iter().any(|f| {
                        let fl = f.to_ascii_lowercase();
                        fl.contains("unadjusted p") || fl.contains("without multiplicity") || fl.contains("unprotected")
                    })));
        if tab_is_unadjusted {
            let cap_lower = helper_caption.to_ascii_lowercase();
            let caption_acknowledges_unadjusted = cap_lower.contains("unadjusted") || cap_lower.contains("unprotected") || cap_lower.contains("lsd");
            if !caption_acknowledges_unadjusted {
                violations.push(format!(
                    "[{case_label}][cld_unadjusted_mismatch] ResultSheet MultipleComparisons tab `{}` ({:?}) computed UNADJUSTED pairwise P values, but CLD caption `{helper_caption}` does not disclose unadjusted/unprotected comparisons!",
                    mc_tab.title, mc_tab.column_headers
                ));
            }
        }
    }
}

#[test]
fn honest_models_cld_and_bracket_captions_across_fallbacks_and_alphas() {
    let ds_col = col_sheet(
        "col-cld",
        "Three Arm Study",
        &[("Vehicle", &[10.0, 10.8, 10.4, 11.2, 10.6]), ("LowDose", &[15.0, 15.8, 15.4, 16.2, 15.6]), ("HighDose", &[24.0, 24.8, 24.4, 25.2, 24.6])],
    );
    let ds_rm = col_sheet_hint(
        "rm-cld",
        "RM Three Arm",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("T0", &[10.0, 11.0, 12.0, 13.0, 14.0]), ("T1", &[14.5, 15.6, 16.4, 17.5, 18.6]), ("T2", &[22.0, 23.2, 24.1, 25.0, 26.2])],
    );
    let ds_nest = build_nested_sheet(
        "nest-cld",
        "Nested Three Arm",
        "Mouse",
        "Well",
        &[
            ("Veh", &[&[10.0, 10.4], &[10.6, 11.0], &[10.2, 10.8]]),
            ("Low", &[&[15.0, 15.4], &[15.6, 16.0], &[15.2, 15.8]]),
            ("High", &[&[24.0, 24.4], &[24.6, 25.0], &[24.2, 24.8]]),
        ],
    );
    let ds_mv_anc = build_mv_sheet(
        "mv-anc",
        "ANCOVA Cohort",
        &[
            ("Resp", None, vec![10.0, 11.0, 10.5, 11.5, 16.0, 17.0, 16.5, 17.5, 25.0, 26.0, 25.5, 26.5].into_iter().map(Cell::number).collect()),
            (
                "Group",
                Some(VariableRole::Categorical),
                vec!["A", "A", "A", "A", "B", "B", "B", "B", "C", "C", "C", "C"].into_iter().map(Cell::text).collect(),
            ),
            ("Cov", None, vec![1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 3.0, 4.0].into_iter().map(Cell::number).collect()),
        ],
    );
    let ds_grp = build_grouped_sheet_simple(
        "grp-cld",
        "TwoWay CLD",
        &["Day1", "Day7"],
        &[
            ("Ctrl", &[&[10.0, 10.5, 11.0], &[11.0, 11.5, 12.0]]),
            ("Mid", &[&[15.0, 15.5, 16.0], &[18.0, 18.5, 19.0]]),
            ("High", &[&[23.0, 23.5, 24.0], &[29.0, 29.5, 30.0]]),
        ],
    );
    let ds_surv = survival_sheet(
        "srv-cld",
        "Three Cohort Surv",
        &["Ctrl", "Low", "High"],
        &[
            (3.0, &[Some(1.0), Some(0.0), Some(0.0)]),
            (5.0, &[Some(1.0), Some(1.0), Some(0.0)]),
            (8.0, &[Some(1.0), Some(1.0), Some(0.0)]),
            (12.0, &[Some(1.0), Some(1.0), Some(1.0)]),
            (18.0, &[Some(1.0), Some(0.0), Some(1.0)]),
            (25.0, &[Some(0.0), Some(1.0), Some(0.0)]),
        ],
    );

    let mut session = doc_session("Honest CLD Captions", vec![ds_col, ds_rm, ds_nest, ds_mv_anc, ds_grp, ds_surv]);
    let mut violations = Vec::new();

    // Helper closure to create analysis + column/grouped/survival graph + CLD.
    struct CldCase<'a> {
        id: &'a str,
        src: &'a str,
        graph_kind: &'a str,
        kind: AnalysisKind,
        conf_pct: f64,
        alpha_override: Option<f64>,
        expect_test: &'a [&'a str],
        ban_test: &'a [&'a str],
        expect_cutoff: &'a str,
        ban_cutoff: &'a str,
    }

    let cases: Vec<CldCase<'_>> = vec![
        // 1. Ordinary ANOVA + Tukey at 99% confidence (alpha = 0.01, default multiplicity.threshold=0.05 MUST NOT win!)
        CldCase {
            id: "cld-ord-tukey-99",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 99.0,
            alpha_override: None,
            expect_test: &["Tukey"],
            ban_test: &["Games", "Dunn"],
            expect_cutoff: "\u{03b1} = 0.01",
            ban_cutoff: "\u{03b1} = 0.05",
        },
        // 2. Welch ANOVA + TukeyHsd -> falls back to Games-Howell!
        CldCase {
            id: "cld-welch-tukey-fb",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::WelchAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: Some(0.01),
            expect_test: &["Games\u{2013}Howell"],
            ban_test: &["Tukey"],
            expect_cutoff: "\u{03b1} = 0.01",
            ban_cutoff: "\u{03b1} = 0.05",
        },
        // 3. TrimmedMeans ANOVA + TukeyHsd -> falls back to Dunnett's T3!
        CldCase {
            id: "cld-trim-tukey-fb",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::TrimmedMeansAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &["Dunnett's T3"],
            ban_test: &["Tukey"],
            expect_cutoff: "\u{03b1} = 0.05",
            ban_cutoff: "\u{03b1} = 0.01",
        },
        // 4. Kruskal-Wallis + TukeyHsd -> falls back to Dunn's rank-sum!
        CldCase {
            id: "cld-kw-tukey-fb",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::KruskalWallis,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &["Dunn's rank-sum"],
            ban_test: &["Tukey"],
            expect_cutoff: "\u{03b1} = 0.05",
            ban_cutoff: "",
        },
        // 5. Kruskal-Wallis + FisherLsd (UNADJUSTED!) -> must NOT label adjusted Dunn's rank-sum!
        CldCase {
            id: "cld-kw-fisher-lsd-unadj",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::KruskalWallis,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &[],
            ban_test: &["Tukey", "Bonferroni"],
            expect_cutoff: "\u{03b1} = 0.05",
            ban_cutoff: "",
        },
        // 6. Friedman + Bonferroni -> must name Bonferroni, not Tukey!
        CldCase {
            id: "cld-friedman-bonf",
            src: "rm-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::Friedman,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &["Bonferroni"],
            ban_test: &["Tukey"],
            expect_cutoff: "\u{03b1} = 0.05",
            ban_cutoff: "",
        },
        // 7. OneWayAnova + BH FDR at Q = 0.10 (must label Q = 0.1, never alpha = 0.05!)
        CldCase {
            id: "cld-fdr-q010",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.10, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &["Benjamini\u{2013}Hochberg FDR"],
            ban_test: &["Tukey"],
            expect_cutoff: "Q = 0.1",
            ban_cutoff: "\u{03b1} =",
        },
        // 8. OneWayAnova + FisherLsd (unadjusted parametric!) -> must name Fisher's unprotected LSD!
        CldCase {
            id: "cld-ord-fisher-lsd",
            src: "col-cld",
            graph_kind: "column",
            kind: AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &["Fisher's unprotected LSD"],
            ban_test: &["Tukey", "Bonferroni"],
            expect_cutoff: "\u{03b1} = 0.05",
            ban_cutoff: "",
        },
        // 9. Nested ANOVA + Tukey at 90% confidence (alpha = 0.1).
        CldCase {
            id: "cld-nested-tukey-90",
            src: "nest-cld",
            graph_kind: "column",
            kind: AnalysisKind::NestedComparison(NestedAnalysisSpec {
                two_group_t_test: false,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 90.0,
            alpha_override: None,
            expect_test: &["Tukey"],
            ban_test: &["Games", "Dunn"],
            expect_cutoff: "\u{03b1} = 0.1",
            ban_cutoff: "\u{03b1} = 0.05",
        },
        // 10. Factorial 2-way ANOVA + Sidak on Grouped graph (SingleGrandFamily gives all-pairwise cells for CLD!).
        CldCase {
            id: "cld-fac-sidak",
            src: "grp-cld",
            graph_kind: "grouped",
            kind: AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                repeated_measures: RepeatedMeasuresDesign::None,
                comparison_family_mode: FactorialComparisonFamilyMode::SingleGrandFamily,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Sidak, ..Default::default() },
                ..Default::default()
            }),
            conf_pct: 95.0,
            alpha_override: None,
            expect_test: &["\u{0160}\u{00ed}d\u{00e1}k"],
            ban_test: &["Scheff", "Tukey"],
            expect_cutoff: "\u{03b1} = 0.05",
            ban_cutoff: "",
        },
    ];

    for c in cases {
        let mut spec = AnalysisSpec::new(c.id, c.src, c.kind).expect("cld analysis spec");
        spec.confidence_level = ConfidenceLevel::from_percent(c.conf_pct).expect("conf");
        let _ = exec_spec(&mut session, &spec);

        let gid = format!("g-{}", c.id);
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": c.src, "kind": c.graph_kind, "title": c.id }));
        let mut cld_params = json!({ "sheet_id": gid, "enabled": true, "result_sheet_id": c.id });
        if let Some(ov) = c.alpha_override {
            cld_params["alpha_override"] = json!(ov);
        }
        ok_cmd(&mut session, "graph.setCompactLetterDisplay", cld_params);
        check_cld_caption_honesty(
            &mut session,
            &CldExpectation {
                case_label: c.id,
                res_id: c.id,
                graph_id: &gid,
                alpha_override: c.alpha_override,
                expected_test_substrings: c.expect_test,
                forbidden_test_substrings: c.ban_test,
                expected_cutoff: c.expect_cutoff,
                forbidden_cutoff: c.ban_cutoff,
            },
            &mut violations,
        );
    }

    // 11. Survival Kaplan-Meier + TukeyHsd -> falls back to Bonferroni! Check format_cld_caption directly + methods report.
    let surv_spec = AnalysisSpec::new(
        "cld-surv-tukey-fb",
        "srv-cld",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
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
        }),
    )
    .expect("surv spec");
    let surv_sheet = exec_spec(&mut session, &surv_spec);
    let surv_cap = format_cld_caption(&surv_sheet, None);
    push_if_missing(&mut violations, "cld-surv-tukey-fb", "cld_caption", &surv_cap, "Bonferroni", "KM Tukey fallback must name Bonferroni");
    push_if_present(&mut violations, "cld-surv-tukey-fb", "cld_caption", &surv_cap, "Tukey", "KM Tukey fallback must not claim Tukey");

    // 12. ANCOVA + FisherLsd (unadjusted!) vs ANCOVA + TukeyHsd -> verify format_cld_caption AND table headers!
    for (id, mult, expect_sub, ban_sub) in [
        ("cld-anc-lsd", MultiplicityMethod::FisherLsd, "Fisher's unprotected LSD", "Tukey"),
        ("cld-anc-tuk", MultiplicityMethod::TukeyHsd, "Tukey", "Fisher"),
    ] {
        let anc_spec = AnalysisSpec::new(
            id,
            "mv-anc",
            AnalysisKind::Ancova(AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![2],
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
                ..Default::default()
            }),
        )
        .expect("ancova spec");
        let anc_sheet = exec_spec(&mut session, &anc_spec);
        let anc_cap = format_cld_caption(&anc_sheet, None);
        push_if_missing(&mut violations, id, "cld_caption", &anc_cap, expect_sub, "ANCOVA CLD caption must name executed post-hoc");
        push_if_present(&mut violations, id, "cld_caption", &anc_cap, ban_sub, "ANCOVA CLD caption must not misname post-hoc");
        if mult == MultiplicityMethod::FisherLsd
            && let Some(mc_tab) = anc_sheet.tabs.iter().find(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons)
        {
            for h in &mc_tab.column_headers {
                if h.to_ascii_lowercase().contains("adjusted") && !h.to_ascii_lowercase().contains("unadjusted") {
                    violations.push(format!("[{id}][ancova_tab] FisherLsd tab header `{h}` falsely claims adjusted P values"));
                }
            }
        }
    }

    // 13. Stale/Dirty result sheet attached to CLD must emit `"stale_cld_result"` warning on compile_graph!
    let mut stale_doc = session.document().clone();
    stale_doc.result_sheet_mut(&SheetId::new("cld-ord-tukey-99")).expect("res").status = ResultStatus::Dirty;
    let stale_sess = Session::from_document(stale_doc);
    let (_, stale_scene) = compile_session_graph(&stale_sess, "g-cld-ord-tukey-99");
    if !stale_scene.warnings.iter().any(|w| w.code == "stale_cld_result") {
        violations.push(format!(
            "[cld-stale-warning] Dirty result attached to CLD graph must emit `stale_cld_result` warning, got: {:?}",
            stale_scene.warnings
        ));
    }

    // 14. Custom bracket label via `graph.addComparisonBrackets` disclosed as user-typed text!
    ok_cmd(
        &mut session,
        "graph.create",
        json!({ "sheet_id": "g-br-custom", "data_sheet_id": "col-cld", "kind": "column", "title": "Bracket Custom" }),
    );
    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "g-br-custom",
            "result_sheet_id": "cld-ord-tukey-99",
            "group_a": 0,
            "group_b": 2,
            "label_mode": { "Custom": "Exploratory p < 0.01" }
        }),
    );
    let br_rep = exec_report(&mut session, "cld-ord-tukey-99", "plain", "methods");
    push_if_missing(&mut violations, "g-br-custom", "methods_report", &br_rep, "Exploratory p < 0.01", "custom bracket text must be echoed");
    push_if_missing(&mut violations, "g-br-custom", "methods_report", &br_rep, "user-typed text", "custom bracket must be labelled user-typed text");

    // 15. Verify no CLD sheet tab leaks an unadjusted P value labelled adjusted.
    if let Some(kw_lsd) = session.document().result_sheet(&SheetId::new("cld-kw-fisher-lsd-unadj"))
        && let Some(mc_tab) = tab_by_id(kw_lsd, "multiple-comparisons")
    {
        for h in &mc_tab.column_headers {
            if h.to_ascii_lowercase().contains("adjusted") && !h.to_ascii_lowercase().contains("unadjusted") {
                violations.push(format!("[cld-kw-fisher-lsd-unadj][tab] unadjusted KW+FisherLsd header `{h}` claims Adjusted"));
            }
        }
    }

    assert_no_violations("honest_models_cld_and_brackets", &violations);
}

fn base_mv_enc(y_column: usize) -> MultivariateGraphEncoding {
    MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column,
        color: ColorChannelMapping::Constant(Rgba8::BLACK),
        size: SizeChannelMapping::Constant { radius_pt: 3.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    }
}

#[test]
fn honest_models_f57_dispersion_and_nested_honesty() {
    let mut violations = Vec::new();
    let ds_sdn = build_presummarized_col("f57-sdn", "MeanSdN", SubcolumnMode::MeanSdN, &[("A", &[10.0, 2.0, 6.0]), ("B", &[20.0, 3.0, 6.0])]);
    let ds_iqr = build_presummarized_col("f57-iqr", "MedianIqr", SubcolumnMode::MedianIqr, &[("A", &[10.0, 8.0, 12.0]), ("B", &[20.0, 17.0, 23.0])]);
    let ds_col_lg = col_sheet("f57-col", "ColLg", &[("A", &[10.0, 11.0, 12.0, 13.0, 14.0]), ("B", &[20.0, 21.0, 22.0, 23.0, 24.0])]);
    let ds_surv = survival_sheet(
        "f57-surv",
        "Surv",
        &["Ctrl", "Drug"],
        &[
            (2.0, &[Some(1.0), Some(0.0)]),
            (5.0, &[Some(1.0), Some(1.0)]),
            (9.0, &[Some(1.0), Some(0.0)]),
            (14.0, &[Some(0.0), Some(1.0)]),
            (20.0, &[Some(1.0), Some(1.0)]),
        ],
    );
    let ds_mv = build_mv_sheet(
        "f57-mv",
        "MV Cat",
        &[
            ("Grp", Some(VariableRole::Categorical), vec!["A", "A", "A", "A", "A", "B", "B", "B", "B", "B"].into_iter().map(Cell::text).collect()),
            ("Val", None, vec![10.0, 11.0, 12.0, 13.0, 14.0, 20.0, 21.0, 22.0, 23.0, 24.0].into_iter().map(Cell::number).collect()),
        ],
    );
    let ds_nest = build_nested_sheet(
        "f57-nest",
        "Nested F57",
        "Mouse",
        "Well",
        &[("Ctrl", &[&[10.0, 11.0], &[12.0, 13.0], &[14.0, 15.0], &[16.0, 17.0], &[18.0, 19.0]]), ("Drug", &[&[20.0, 21.0], &[22.0, 23.0]])],
    );
    let make_xy_xrep = |id: &str, k: usize, x_cells: Vec<Vec<Cell>>| {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(4), 1, 2).expect("xy");
        xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(k) };
        xy.x_cells = x_cells.into();
        xy.data_sets[0].title = String::from("Resp");
        xy.data_sets[0].cells =
            vec![[10.0, 11.0, 12.0, 13.0].into_iter().map(Cell::number).collect(), [20.0, 21.0, 22.0, 23.0].into_iter().map(Cell::number).collect()]
                .into();
        DataSheet::new(SheetId::new(id), id, TableArchetype::Xy(xy)).expect("ds")
    };
    let ds_xy_xsm = make_xy_xrep(
        "f57-xy-xsm",
        3,
        vec![vec![Cell::number(1.0), Cell::number(1.1), Cell::number(1.2)], vec![Cell::number(5.0), Cell::number(5.2), Cell::empty()]],
    );
    let ds_xy_xmix = make_xy_xrep(
        "f57-xy-xmix",
        5,
        vec![
            vec![Cell::number(1.0), Cell::number(1.2), Cell::empty(), Cell::empty(), Cell::empty()],
            [5.0, 5.1, 5.2, 5.3, 5.4].into_iter().map(Cell::number).collect(),
        ],
    );
    let mut session = doc_session("F57 Honesty", vec![ds_sdn, ds_iqr, ds_col_lg, ds_surv, ds_mv, ds_nest, ds_xy_xsm, ds_xy_xmix]);

    // 1. Pre-summarized BoxAndWhisker & Raincloud never claim whiskers.
    let box_gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        fill_color: Rgba8::rgb(120, 160, 200),
        stroke_color: Rgba8::BLACK,
        show_outliers: true,
        show_all_points: false,
    };
    let rain_gdo = GraphicalDataObject::Raincloud {
        whiskers: WhiskerMethod::Percentile5To95,
        fill_color: Rgba8::rgb(120, 160, 200),
        stroke_color: Rgba8::BLACK,
        clip_to_observed_range: true,
        point_style: Default::default(),
        marker: None,
    };
    for (gid, src, gdo) in [("g-f57-box-sdn", "f57-sdn", &box_gdo), ("g-f57-box-iqr", "f57-iqr", &box_gdo), ("g-f57-rain-sdn", "f57-sdn", &rain_gdo)]
    {
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": src, "kind": "column", "title": gid }));
        for s_idx in 0..2 {
            ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": gid, "series_index": s_idx, "gdo": gdo, "y_error_bars": null }));
        }
        let (gs, scene) = compile_session_graph(&session, gid);
        if dispersion_caption_for_graph(&gs.spec, session.document()).is_some() || find_dispersion_scene_text(&scene_text_strings(&scene)).is_some() {
            violations.push(format!("[{gid}] pre-summarized box/raincloud emitted whisker caption"));
        }
    }

    // 2. Survival dispersion: 99% KM CI (not hardcoded 95% CI), SE for Sem, empty for Sd/IQR/Range/Explicit, empty for CI-less Cox.
    let km_kind = serde_json::from_value(json!({"Survival":{"KaplanMeier":{"log_rank_mantel_cox":true,"gehan_breslow_wilcoxon":false,"trend_test":false,"asymmetrical_greenwood_ci":true,"multiplicity":MultiplicitySpec::default()}}})).expect("km");
    let mut km99 = AnalysisSpec::new("res-f57-km99", "f57-surv", km_kind).expect("km99 spec");
    km99.confidence_level = ConfidenceLevel::PERCENT_99;
    let _ = exec_spec(&mut session, &km99);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-f57-km99", "data_sheet_id": "f57-surv", "kind": "survival", "title": "KM 99" }));
    let mut km_doc = session.document().clone();
    let km_gs = km_doc.graph_sheet_mut(&SheetId::new("g-f57-km99")).expect("gs");
    for s in &mut km_gs.spec.series {
        if let GraphicalDataObject::KaplanMeierStep { show_greenwood_ci, error_display, .. } = &mut s.gdo {
            *show_greenwood_ci = true;
            *error_display = None;
        }
    }
    let km_gs_99 = km_gs.clone();
    let cap_km99 = dispersion_caption_for_graph(&km_gs_99.spec, &km_doc).unwrap_or_default();
    let sc_km99 = compile_graph(&km_gs_99, &km_doc).expect("compile km99");
    let km99_tx = scene_text_strings(&sc_km99);
    let scene_cap_km99 = find_dispersion_scene_text(&km99_tx).unwrap_or("");
    for (surf, txt) in [("dispersion", cap_km99.as_str()), ("scene", scene_cap_km99)] {
        push_if_missing(&mut violations, "f57-km99", surf, txt, "99% CI", "99% KM CI must label 99% CI");
        push_if_present(&mut violations, "f57-km99", surf, txt, "95% CI", "99% KM CI must not claim 95% CI");
    }
    for (metric, expect_some) in [
        (ErrorBarMetric::Sem, Some("SE")),
        (ErrorBarMetric::Sd, None),
        (ErrorBarMetric::InterquartileRange, None),
        (ErrorBarMetric::Range, None),
        (ErrorBarMetric::ExplicitSubcolumns, None),
    ] {
        let mut g_m = km_gs_99.clone();
        for s in &mut g_m.spec.series {
            if let GraphicalDataObject::KaplanMeierStep { show_greenwood_ci, error_display, .. } = &mut s.gdo {
                *show_greenwood_ci = true;
                *error_display = Some(metric);
            }
        }
        let got = dispersion_caption_for_graph(&g_m.spec, &km_doc);
        if expect_some.map_or(got.is_some(), |tok| !got.as_deref().is_some_and(|c| c.contains(tok))) {
            violations.push(format!("[f57-km-{metric:?}] expected {expect_some:?}, got {got:?}"));
        }
    }
    let cox_kind = serde_json::from_value(json!({"Survival":{"CoxProportionalHazards":{"time_column":0,"status_column":1,"predictor_columns":[2],"reference_levels":[],"tie_method":"Efron"}}})).expect("cox");
    let cox_spec = AnalysisSpec::new("res-f57-cox", "f57-surv", cox_kind).expect("cox spec");
    let mut cox_rs = ResultSheet::new(cox_spec).expect("cox rs");
    cox_rs.status = ResultStatus::UpToDate;
    cox_rs.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("cox_baseline"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 5.0, y: 0.7, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    km_doc.add_result_sheet(cox_rs).expect("add cox");
    let mut g_cox = km_gs_99.clone();
    g_cox.id = SheetId::new("g-f57-cox");
    g_cox.spec.primary_source_sheet_id = SheetId::new("res-f57-cox");
    if let Some(cap) = dispersion_caption_for_graph(&g_cox.spec, &km_doc) {
        violations.push(format!("[f57-cox-no-ci] CI-less Cox curve must emit None, got `{cap}`"));
    }

    // 3. FloatingBar & BeforeAfterLines never claim undrawn error bars (Column & Nested).
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-f57-float", "data_sheet_id": "f57-col", "kind": "column", "title": "Float" }));
    let float_gdo = GraphicalDataObject::FloatingBar {
        summary: Some(SummaryMeasure::Mean),
        fill_color: Rgba8::rgb(120, 160, 200),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
    };
    ok_cmd(
        &mut session,
        "graph.setSeries",
        json!({ "sheet_id": "g-f57-float", "series_index": 0, "gdo": float_gdo, "y_error_bars": { "metric": ErrorBarMetric::Sd } }),
    );
    ok_cmd(
        &mut session,
        "graph.setSeries",
        json!({ "sheet_id": "g-f57-float", "series_index": 1, "y_error_bars": { "metric": ErrorBarMetric::Sem } }),
    );
    let (gs_flt, sc_flt) = compile_session_graph(&session, "g-f57-float");
    let cap_flt = dispersion_caption_for_graph(&gs_flt.spec, session.document()).unwrap_or_default();
    push_if_missing(&mut violations, "f57-float-mixed", "dispersion", &cap_flt, "SEM", "mixed FloatingBar+Bar must keep SEM");
    push_if_present(&mut violations, "f57-float-mixed", "dispersion", &cap_flt, "SD", "FloatingBar SD must not leak");
    if let Some(sc_cap) = find_dispersion_scene_text(&scene_text_strings(&sc_flt)) {
        push_if_present(&mut violations, "f57-float-mixed", "scene", sc_cap, "SD", "FloatingBar SD must not leak into scene");
    }
    let mut g_ba = gs_flt.clone();
    for s in &mut g_ba.spec.series {
        s.gdo = GraphicalDataObject::BeforeAfterLines { line_color: Rgba8::BLACK, stroke_width_pt: 1.0, marker: None };
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    if let Some(cap_ba) = dispersion_caption_for_graph(&g_ba.spec, session.document()) {
        violations.push(format!("[f57-col-ba] Cartesian BeforeAfterLines must not claim SD, got `{cap_ba}`"));
    }

    // 4. Nested FloatingBar, BeforeAfterLines, GeometricMean, and mixed SD + omitted 95% CI.
    let nest_ds = session.document().data_sheet(&SheetId::new("f57-nest")).expect("nest");
    let TableArchetype::Nested(ref nest_tbl) = nest_ds.archetype else { panic!("expected nested") };
    for (tag, gdo) in [
        ("f57-nest-float", float_gdo),
        ("f57-nest-ba", GraphicalDataObject::BeforeAfterLines { line_color: Rgba8::BLACK, stroke_width_pt: 1.0, marker: None }),
    ] {
        let mut gn = GraphSheet::new_uninitialized_for_data(SheetId::new(tag), nest_ds).expect("g");
        for s in &mut gn.spec.series {
            s.gdo = gdo.clone();
            s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
        }
        let sum = nested_graph_unit_summary(&gn, nest_tbl).unwrap_or_default();
        push_if_present(&mut violations, tag, "nested_summary", &sum, "SD", "undrawn GDO must not claim SD");
    }
    let mut g_nest_geo = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nf57-geo"), nest_ds).expect("g");
    for s in &mut g_nest_geo.spec.series {
        s.gdo = GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::GeometricMean, marker: Default::default(), show_crossbar: true };
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    let sum_geo = nested_graph_unit_summary(&g_nest_geo, nest_tbl).unwrap_or_default();
    push_if_missing(&mut violations, "f57-nest-geo", "nested_summary", &sum_geo, "geometric SD", "nested GeometricMean+SD must label geometric SD");

    let mut g_nest_mix = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nf57-mix"), nest_ds).expect("g");
    g_nest_mix.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    g_nest_mix.spec.series[1].y_error_bars = Some(ErrorBarSpec::default());
    let sum_mix = nested_graph_unit_summary(&g_nest_mix, nest_tbl).unwrap_or_default();
    push_if_missing(&mut violations, "f57-nest-mix", "nested_summary", &sum_mix, "SD", "mixed nested must keep SD");
    push_if_present(&mut violations, "f57-nest-mix", "nested_summary", &sum_mix, "not drawn for 1 group", "omitted 95% CI must not attach to SD");

    // 5. MultipleVariables CategoricalSummary labels drawn y_error_bars across Box/Raincloud/Violin/BeforeAfter.
    let mv_ds = session.document().data_sheet(&SheetId::new("f57-mv")).expect("mv");
    let violin_gdo = GraphicalDataObject::Violin {
        fill_color: Rgba8::rgb(120, 160, 200),
        stroke_color: Rgba8::BLACK,
        show_median_and_quartiles: true,
        half_violin_with_points: false,
        clip_to_observed_range: true,
    };
    let ba_gdo = GraphicalDataObject::BeforeAfterLines { line_color: Rgba8::BLACK, stroke_width_pt: 1.0, marker: None };
    let mut g_mv_base = base_mv_enc(1);
    for (tag, gdo, expect_w) in [("mv-box", box_gdo, true), ("mv-rain", rain_gdo, true), ("mv-violin", violin_gdo, false), ("mv-ba", ba_gdo, false)] {
        let mut g_mv = GraphSheet::new_uninitialized_for_data(SheetId::new(tag), mv_ds).expect("g_mv");
        g_mv.spec.kind = GraphKind::MultipleVariables;
        g_mv_base.plot_mode = MultivariatePlotMode::CategoricalSummary {
            gdo,
            y_error_bars: Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() }),
        };
        g_mv.spec.multivariate = Some(g_mv_base.clone());
        let cap_mv = dispersion_caption_for_graph(&g_mv.spec, session.document()).unwrap_or_default();
        push_if_missing(&mut violations, tag, "dispersion", &cap_mv, "SD", "MV CategoricalSummary must label SD");
        if expect_w {
            push_if_missing(&mut violations, tag, "dispersion", &cap_mv, "whiskers:", "MV Box/Raincloud must label whiskers");
        }
    }

    // 6. XY x_error_bars small-n omissions (all-small-n and mixed-n).
    for (id, expect_in, expect_out, expect_warn) in
        [("f57-xy-xsm", "SD", Some("95% CI"), false), ("f57-xy-xmix", "95% CI not drawn for 1 point", None, true)]
    {
        let xds = session.document().data_sheet(&SheetId::new(id)).expect("xds");
        let mut gx = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{id}")), xds).expect("gx");
        gx.spec.series[0].x_error_bars = Some(ErrorBarSpec::default());
        gx.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
        let cap = dispersion_caption_for_graph(&gx.spec, session.document()).unwrap_or_default();
        push_if_missing(&mut violations, id, "dispersion", &cap, expect_in, "XY x_error_bars caption mismatch");
        if let Some(ban) = expect_out {
            push_if_present(&mut violations, id, "dispersion", &cap, ban, "omitted all-small-n X 95% CI must not leak");
        }
        if expect_warn {
            let sc = compile_graph(&gx, session.document()).expect("compile");
            if !sc.warnings.iter().any(|w| w.code == "small_n_error_bar_omitted") {
                violations.push(format!("[{id}] missing small_n_error_bar_omitted notice"));
            }
        }
    }
    assert_no_violations("honest_models_f57_dispersion_and_nested", &violations);
}

#[test]
fn honest_models_f58b_and_f59_brackets_disclosures_volcano_legend_and_estimation() {
    let mut violations = Vec::new();
    // Arm means chosen so live 99% CI TukeyHSD yields adjusted p in (0.002, 0.01] for Ctrl vs Mid -> "*" at alpha=0.01!
    let ds_col = col_sheet(
        "f58-col",
        "Arms",
        &[("Ctrl", &[10.0, 11.2, 9.4, 10.6, 10.8]), ("Mid", &[12.6, 13.8, 12.0, 13.2, 13.4]), ("Hi", &[24.0, 25.2, 23.4, 24.6, 24.8])],
    );
    let ds_xy = xy_sheet("f59-xy", "Dose", "X", &[1.0, 2.0, 3.0, 4.0], &[("Drug", &[2.0, 4.0, 6.0, 8.0])]);
    let ds_mv_volc = build_mv_sheet(
        "f59-volc-mv",
        "Omics",
        &[
            ("log2FC", None, vec![-2.0, -0.5, 1.5, 2.5].into_iter().map(Cell::number).collect()),
            ("-log10(q)", None, vec![3.0, 0.4, 2.2, 4.1].into_iter().map(Cell::number).collect()),
            ("-log10(adj. P)", None, vec![2.8, 0.3, 1.9, 3.7].into_iter().map(Cell::number).collect()),
        ],
    );
    let mut session = doc_session("F58b F59", vec![ds_col, ds_xy, ds_mv_volc]);

    // 1. F58b: Live 99% CI TukeyHSD (default threshold = 0.05) bracket stars match executed result sheet!
    let mut live99 = AnalysisSpec::new(
        "res-f58b-live",
        "f58-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("spec");
    live99.confidence_level = ConfidenceLevel::PERCENT_99;
    let live_rs = exec_spec(&mut session, &live99);
    let pair01 = live_rs.pairwise_comparisons.iter().find(|r| (r.group_a, r.group_b) == (0, 1)).expect("pair 0-1");
    let expected_live_stars = if pair01.significant { live_rs.analysis.p_value_format.stars_at_alpha(pair01.raw_p_or_q, 0.01) } else { "ns" };
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-f58b-live", "data_sheet_id": "f58-col", "kind": "column", "title": "Live99" }));
    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({ "sheet_id": "g-f58b-live", "result_sheet_id": "res-f58b-live", "group_a": 0, "group_b": 1, "label_mode": "SummaryStars", "hide_if_non_significant": false }),
    );
    let (_, sc_live) = compile_session_graph(&session, "g-f58b-live");
    if !scene_text_strings(&sc_live).iter().any(|t| t == expected_live_stars) {
        violations.push(format!(
            "[f58b-live-99] bracket stars must match result sheet `{expected_live_stars}` (p={:.5}), got {:?}",
            pair01.raw_p_or_q,
            scene_text_strings(&sc_live)
        ));
    }
    // Pin exact boundary p=0.005 at 99% CI FWER -> "*", NOT "**" (while alpha=0.05 would give "**").
    let mut doc = session.document().clone();
    let mut rs99 = live_rs;
    rs99.id = SheetId::new("res-f58b-99");
    rs99.pairwise_comparisons[0].raw_p_or_q = 0.005;
    rs99.pairwise_comparisons[0].significant = true;
    doc.add_result_sheet(rs99).expect("add");
    let col_ds = doc.data_sheet(&SheetId::new("f58-col")).expect("col").clone();
    let mut g_f58 = doc.graph_sheet(&SheetId::new("g-f58b-live")).expect("g").clone();
    g_f58.id = SheetId::new("g-f58b");
    g_f58.spec.comparisons[0].result_sheet_id = SheetId::new("res-f58b-99");
    let tx_f58 = scene_text_strings(&compile_graph(&g_f58, &doc).expect("compile f58b"));
    if !tx_f58.iter().any(|t| t == "*") || tx_f58.iter().any(|t| t == "**") {
        violations.push(format!("[f58b-99-stars] expected '*' (no '**') for p=0.005 at 99% FWER, got {tx_f58:?}"));
    }

    // 2. F59: Stale/frozen/imported CLD & bracket visual disclosures.
    let mut g_cld_stale = g_f58.clone();
    g_cld_stale.spec.pairwise_display_mode = curvebook_doc::PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
    g_cld_stale.spec.compact_letter_display = Some(curvebook_doc::CompactLetterDisplaySpec::new(SheetId::new("res-f58b-99")));
    for (status, expect_cld, expect_br) in [
        (ResultStatus::Dirty, "(stale)", "stale"),
        (ResultStatus::FrozenStale, "[Frozen (stale)]", "Frozen (stale)"),
        (ResultStatus::ImportedStale, "[Imported (stale)]", "Imported (stale)"),
    ] {
        let mut d_st = doc.clone();
        d_st.result_sheet_mut(&SheetId::new("res-f58b-99")).expect("rs").status = status.clone();
        let tx_st = scene_text_strings(&compile_graph(&g_cld_stale, &d_st).expect("compile stale"));
        push_if_missing(
            &mut violations,
            &format!("f59-cld-{status:?}"),
            "cld_caption",
            find_cld_scene_text(&tx_st).unwrap_or(""),
            expect_cld,
            "CLD must disclose status",
        );
        if !tx_st.iter().any(|t| t.contains("Comparisons:") && t.contains(expect_br)) {
            violations.push(format!("[f59-br-{status:?}] missing bracket badge `{expect_br}` in {tx_st:?}"));
        }
    }

    // 3. F59: XY FrozenStale + ambiguous + bandless legend swatch, ModelEquation, EmbeddedTable, FitSummary (both Ambiguous and Did not converge).
    let mut nl_rs = ResultSheet::new(
        AnalysisSpec::new("res-f59-nl", "f59-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).expect("spec"),
    )
    .expect("rs");
    nl_rs.status = ResultStatus::FrozenStale;
    nl_rs.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 2.0, units: None },
        ResultScalarEntry { key: String::from("YIntercept"), data_set_index: Some(0), value: 0.0, units: None },
    ];
    nl_rs.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Slope")],
        rows: vec![vec![curvebook_doc::ResultCell::Number { value: 2.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    nl_rs.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("straight_line"),
        converged: true,
        ambiguous: true,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 4.0, y: 8.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(nl_rs).expect("add nl");
    let eq_tex = resolve_model_equation_tex(&doc, &SheetId::new("res-f59-nl"), 0, EquationDisplayMode::Substituted).unwrap_or_default();
    push_if_missing(&mut violations, "f59-eq-frozen", "tex", &eq_tex, "frozen (stale)", "FrozenStale equation must disclose frozen (stale)");

    let xy_ds = doc.data_sheet(&SheetId::new("f59-xy")).expect("xy");
    let mut g_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f59-xy"), xy_ds).expect("g_xy");
    g_xy.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-f59-nl"),
        sample_segments: 64,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    g_xy.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-f59-nl"),
        tab_id: None,
        bounds_pt: DocRectPt::new(10.0, 10.0, 140.0, 60.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    let opts = CompileOptions { fit_summary: FitSummarySpec { enabled: true, ..FitSummarySpec::default() } };
    let sc_xy = compile_graph_with_options(&g_xy, &doc, &opts).expect("compile xy");
    let tx_xy = scene_text_strings(&sc_xy);
    if !tx_xy.iter().any(|t| t.contains("Frozen (stale)")) || !sc_xy.warnings.iter().any(|w| w.code == "stale_embedded_result_table") {
        violations.push(format!("[f59-xy-frozen] missing Frozen (stale) tag or stale_embedded_result_table warning: {tx_xy:?}"));
    }
    if !tx_xy.iter().any(|t| t.contains("Ambiguous fit")) || !tx_xy.iter().any(|t| t.contains("Frozen (upstream changed)")) {
        violations.push(format!("[f59-fit-summary-amb] FitSummary must preserve BOTH Ambiguous fit and Frozen status: {tx_xy:?}"));
    }
    if let Some(leg) = sc_xy.legend_entries.first() {
        push_if_missing(&mut violations, "f59-xy-legend", "label", &leg.label, "Frozen (stale)", "legend must tag Frozen (stale)");
        push_if_missing(&mut violations, "f59-xy-legend", "label", &leg.label, "Ambiguous", "legend must tag Ambiguous");
        if leg.dash_style != Some(LineDashStyle::Dashed) || leg.band_color.is_some() {
            violations.push(format!("[f59-xy-legend] ambiguous bandless swatch wrong: dash={:?} band={:?}", leg.dash_style, leg.band_color));
        }
    }
    // Unconverged + FrozenStale preserves "Did not converge" alongside "Frozen (upstream changed)" and emits no band swatch; Imported embedded table shows "Imported".
    let mut doc_unconv = doc.clone();
    doc_unconv.result_sheet_mut(&SheetId::new("res-f59-nl")).expect("nl").fitted_curves[0].converged = false;
    let sc_uc = compile_graph_with_options(&g_xy, &doc_unconv, &opts).expect("compile unconv");
    let tx_uc = scene_text_strings(&sc_uc);
    if !tx_uc.iter().any(|t| t.contains("Did not converge")) || !tx_uc.iter().any(|t| t.contains("Frozen (upstream changed)")) {
        violations.push(format!("[f59-fit-summary-unconv] must preserve BOTH Did not converge and Frozen status: {tx_uc:?}"));
    }
    if sc_uc.legend_entries.first().is_some_and(|l| l.band_color.is_some()) {
        violations.push(String::from("[f59-xy-unconv] unconverged legend must not draw band swatch"));
    }
    doc_unconv.result_sheet_mut(&SheetId::new("res-f59-nl")).expect("nl").status = ResultStatus::Imported;
    let tx_imp_tbl = scene_text_strings(&compile_graph(&g_xy, &doc_unconv).expect("compile imp"));
    if !tx_imp_tbl.iter().any(|t| t == "Imported") {
        violations.push(format!("[f59-embedded-imp] Imported embedded table missing `Imported` banner: {tx_imp_tbl:?}"));
    }

    // 4. F59: Volcano Y-axis for pre-transformed "-log10(q)" / "-log10(adj. P)" and FWER ANOVA target.
    let mv_volc = doc.data_sheet(&SheetId::new("f59-volc-mv")).expect("volc");
    for (y_col, expected) in [(1_usize, "-log10(q)"), (2_usize, "-log10(adj. P)")] {
        let mut gv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f59-volc"), mv_volc).expect("gv");
        gv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
        gv.spec.y_axis.title.clear();
        gv.spec.multivariate = Some(base_mv_enc(y_col));
        let tx_v = scene_text_strings(&compile_graph(&gv, &doc).expect("volcano"));
        if !tx_v.iter().any(|t| t == expected) {
            violations.push(format!("[f59-volc-col{y_col}] expected Y-axis `{expected}`, got {tx_v:?}"));
        }
    }
    let mut gv_aov = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f59-volc-aov"), &col_ds).expect("gv_aov");
    gv_aov.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gv_aov.spec.primary_source_sheet_id = SheetId::new("res-f58b-99");
    gv_aov.spec.y_axis.title.clear();
    let tx_va = scene_text_strings(&compile_graph(&gv_aov, &doc).expect("volcano aov"));
    if !tx_va.iter().any(|t| t == "-log10(adj. P)") {
        violations.push(format!("[f59-volc-aov] FWER ANOVA volcano must label `-log10(adj. P)`, got {tx_va:?}"));
    }

    // 5. F59: Gardner-Altman fractional 99.9% CI + ImportedStale LinearRegression equation disclosure.
    let mut tg_spec = AnalysisSpec::new(
        "res-f59-tg999",
        "f58-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
    )
    .expect("tg");
    tg_spec.confidence_level = ConfidenceLevel::from_percent(99.9).expect("99.9");
    tg_spec.selected_data_sets = vec![0, 1];
    let _ = exec_spec(&mut session, &tg_spec);
    let mut g_est = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f59-est"), &col_ds).expect("est");
    g_est.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    g_est.spec.primary_source_sheet_id = SheetId::new("res-f59-tg999");
    let tx_est = scene_text_strings(&compile_graph(&g_est, session.document()).expect("est")).join(" | ");
    push_if_missing(&mut violations, "f59-est-999", "scene", &tx_est, "99.9% CI", "Gardner-Altman 99.9% CI must not round to 100%");
    push_if_present(&mut violations, "f59-est-999", "scene", &tx_est, "100% CI", "Gardner-Altman 99.9% CI rounded to 100% CI");

    let mut lin_rs =
        ResultSheet::new(AnalysisSpec::new("res-f59-lin", "f59-xy", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("lin"))
            .expect("rs");
    lin_rs.status = ResultStatus::ImportedStale;
    lin_rs.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 2.0, units: None },
        ResultScalarEntry { key: String::from("YIntercept"), data_set_index: Some(0), value: 0.5, units: None },
    ];
    doc.add_result_sheet(lin_rs).expect("add lin");
    let lin_tex = resolve_model_equation_tex(&doc, &SheetId::new("res-f59-lin"), 0, EquationDisplayMode::Substituted).unwrap_or_default();
    push_if_missing(
        &mut violations,
        "f59-lin-imp-stale",
        "tex",
        &lin_tex,
        "imported (stale)",
        "ImportedStale linear equation must disclose imported (stale)",
    );

    assert_no_violations("honest_models_f58b_and_f59", &violations);
}

mod round2;
