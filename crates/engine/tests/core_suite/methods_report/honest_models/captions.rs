//! Generated `honest-methods` guard tests for Graph, CLD, Nested & Dispersion Captions
//! (`docs/pitfalls.md #10`).
//!
//! Verifies that rendered scene captions/subtitles (`curvebook_chart::compile_graph`),
//! `format_cld_caption`, `nested_graph_unit_summary`, and `result.generateReport` figure
//! paragraphs truthfully name the ACTUAL executed test, ACTUAL multiplicity correction,
//! ACTUAL effective alpha/Q, and ACTUAL error-bar / whisker / raw-replicate geometry drawn.

use curvebook_chart::{nested_graph_unit_summary, scales::dispersion_caption_for_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, Cell, ColumnDesignHint, ConfidenceLevel, ErrorBarMetric, FactorialAnovaSpec,
    FactorialComparisonFamilyMode, GraphicalDataObject, MultiplicityMethod, MultiplicitySpec, NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod,
    RepeatedMeasuresDesign, ResultStatus, SheetId, SubcolumnMode, SummaryMeasure, SurvivalAnalysisSpec, TableArchetype, VariableRole, WhiskerMethod,
};
use curvebook_engine::Session;
use curvebook_palette::Rgba8;
use curvebook_stats::cld::format_cld_caption;
use serde_json::json;

use super::{
    assert_no_violations, build_grouped_sheet_simple, build_mv_sheet, build_nested_sheet, build_presummarized_col, build_presummarized_xy,
    compile_session_graph, doc_session, exec_report, exec_spec, fetch_plain_reports, methods_prose_only, push_if_missing, push_if_present,
    scene_has_error_bars, scene_text_strings, tab_by_id,
};
use crate::common::{col_sheet, col_sheet_hint, ok_cmd, survival_sheet, xy_rep_sheet, xy_sheet};

fn find_dispersion_scene_text(texts: &[String]) -> Option<&str> {
    texts.iter().find(|t| t.starts_with("Error bars:") || t.starts_with("Whiskers:")).map(String::as_str)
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
    if find_nested_scene_text(&texts_bal).is_none() {
        violations.push(format!("[g-nest-sem] nested unit summary caption missing from rendered scene texts: {texts_bal:?}"));
    }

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
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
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
