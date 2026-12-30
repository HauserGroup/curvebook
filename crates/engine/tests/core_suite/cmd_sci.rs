//! End-to-end integration tests for `cmd_sci`, `cmd::registry()`, and `compile_sheet_scene`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use std::collections::BTreeSet;

use curvebook_engine::{cmd, cmd::helpers::compile_sheet_scene};

use super::common::{
    TempDir, assert_bad_input, assert_bad_inputs, col_sheet, err_cmd, gs, mv_sheet, ok_cmd, rs, run_cmds, scalar, session_with, survival_sheet,
    xy_4pl_sheet, xy_sheet,
};

fn anova_col(id: &str, offset: f64) -> DataSheet {
    let v: Vec<f64> = [10.2, 11.0, 9.8, 10.5, 10.1].iter().map(|x| x + offset).collect();
    let lo: Vec<f64> = [14.5, 15.2, 13.9, 14.8, 15.1].iter().map(|x| x + offset).collect();
    let hi: Vec<f64> = [22.4, 23.1, 21.8, 22.9, 23.0].iter().map(|x| x + offset).collect();
    col_sheet(id, "Treatment Response", &[("Vehicle", &v), ("Low Dose", &lo), ("High Dose", &hi)])
}

fn sample_survival_sheet(id: &str) -> DataSheet {
    survival_sheet(
        id,
        "Survival Cohort",
        &["Control", "Treated"],
        &[
            (4.0, &[Some(1.0), None]),
            (7.0, &[Some(1.0), None]),
            (10.0, &[Some(0.0), None]),
            (13.0, &[Some(1.0), None]),
            (18.0, &[Some(1.0), None]),
            (6.0, &[None, Some(1.0)]),
            (11.0, &[None, Some(0.0)]),
            (16.0, &[None, Some(1.0)]),
            (22.0, &[None, Some(0.0)]),
            (28.0, &[None, Some(1.0)]),
        ],
    )
}

fn sample_multivariate_sheet(id: &str) -> DataSheet {
    mv_sheet(
        id,
        "Multivariate Assay",
        &["S1", "S2", "S3", "S4", "S5", "S6"],
        &[
            ("Marker X", None, &[Cell::number(1.2), Cell::number(2.1), Cell::number(3.4), Cell::number(4.5), Cell::number(5.8), Cell::number(6.9)]),
            (
                "Marker Y",
                None,
                &[Cell::number(10.5), Cell::number(14.2), Cell::number(18.8), Cell::number(22.1), Cell::number(27.9), Cell::number(31.3)],
            ),
            (
                "Marker Z",
                None,
                &[Cell::number(24.0), Cell::number(31.0), Cell::number(39.0), Cell::number(46.0), Cell::number(54.0), Cell::number(62.0)],
            ),
            ("Weight", None, &[Cell::number(2.0), Cell::number(4.0), Cell::number(7.0), Cell::number(10.0), Cell::number(13.0), Cell::number(16.0)]),
            ("Status", None, &[Cell::number(0.0), Cell::number(0.0), Cell::number(1.0), Cell::number(1.0), Cell::number(1.0), Cell::number(0.0)]),
            (
                "Group",
                Some(VariableRole::Categorical),
                &[Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Treat"), Cell::text("Treat"), Cell::text("Treat"), Cell::text("Ctrl")],
            ),
        ],
    )
}

#[test]
fn test_4pl_fit_graph_overlay_styling_and_all_exports() {
    let dir = TempDir::new("cmd-sci-4pl");
    let mut session = session_with("4PL Pharmacology", vec![xy_4pl_sheet("data-4pl")]);

    // 1. Run 4PL nonlinear regression via shorthand dict and full typed AnalysisSpec JSON.
    let fit_out = ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "fit-4pl", "source_sheet_id": "data-4pl", "kind": "four_parameter_logistic", "confidence_bands": true, "title": "Compound A 4PL" }),
    );
    assert!(fit_out.mutated);
    assert_eq!(rs(&session, "fit-4pl").status, ResultStatus::UpToDate);
    assert!(!rs(&session, "fit-4pl").fitted_curves.is_empty());

    let typed_spec =
        AnalysisSpec::new("fit-typed", "data-4pl", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
            .unwrap();
    ok_cmd(&mut session, "analysis.run", json!({ "spec": typed_spec }));
    assert!(session.document().result_sheet(&SheetId::new("fit-typed")).is_some());

    // 2. Export analysis results to JSON and tidy/tab CSV.
    let (json_path, csv_path) = (dir.child("fit_4pl.json"), dir.child("fit_4pl.csv"));
    let exp_json =
        ok_cmd(&mut session, "analysis.exportJson", json!({ "sheet_id": "fit-4pl", "path": json_path.to_string_lossy(), "return_bytes": true }));
    assert!(!exp_json.mutated);
    let parsed_json: Value = serde_json::from_str(exp_json.payload["json"].as_str().unwrap()).unwrap();
    assert_eq!(parsed_json["id"], "fit-4pl");
    assert!(std::fs::read_to_string(&json_path).unwrap().contains("log_agonist_vs_response_4pl"));

    let exp_csv =
        ok_cmd(&mut session, "analysis.exportCsv", json!({ "sheet_id": "fit-4pl", "path": csv_path.to_string_lossy(), "return_bytes": true }));
    assert!(exp_csv.payload["csv"].as_str().unwrap().contains("fit-4pl"));
    assert!(std::fs::metadata(&csv_path).unwrap().len() > 20);

    // 3. Create uninitialized graph -> initialize -> configure axes, series, overlay, annotations.
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-4pl", "data_sheet_id": "data-4pl", "initialized": false }));
    assert!(!gs(&session, "g-4pl").initialized);

    run_cmds(
        &mut session,
        &[
            ("graph.initialize", json!({ "sheet_id": "g-4pl", "kind": "xy", "title": "Dose-Response Curve" })),
            (
                "graph.setAxes",
                json!({
                    "sheet_id": "g-4pl",
                    "frame_preset": "open_l",
                    "x_axis": { "title": "Log10 [Drug] (M)", "min": -10.0, "max": -3.5, "scale": "linear", "tick_format": "decimal" },
                    "y_axis": {
                        "title": "% Normalized Response",
                        "break_ornament": "double_slash",
                        "gap_width_pt": 8.0,
                        "tick_format": "decimal",
                        "segments": [{ "min": 0.0, "max": 40.0, "scale": "linear", "length_share": 0.4 }, { "min": 50.0, "max": 110.0, "scale": "linear", "length_share": 0.6 }]
                    }
                }),
            ),
        ],
    );
    assert!(gs(&session, "g-4pl").initialized);
    assert_eq!(gs(&session, "g-4pl").spec.y_axis.segments.len(), 2);
    let _ = err_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g-4pl", "axis": "y", "segments": [{}, {}, {}, {}] }));

    run_cmds(
        &mut session,
        &[
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-4pl", "series_index": 0, "legend_label": "Compound A (n=2)", "color": "#1F77B4", "marker": { "shape": "diamond", "fill_mode": "open", "size_pt": 6.0 }, "y_error_bars": { "metric": "sem", "direction": "both", "cap_width_pt": 5.0 }, "connecting_line": { "kind": "none" } }),
            ),
            (
                "graph.setRegressionOverlay",
                json!({ "sheet_id": "g-4pl", "result_sheet_id": "fit-4pl", "series_index": 0, "sample_segments": 300, "show_confidence_band": true, "shaded_ribbon": true }),
            ),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-4pl", "kind": "text", "text": "LogEC50 = {{scalar:fit-4pl:LogEC50:none}}", "x_pt": 180.0, "y_pt": 60.0 }),
            ),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g-4pl", "kind": "table", "result_sheet_id": "fit-4pl", "bounds_pt": [220.0, 150.0, 140.0, 60.0] }),
            ),
        ],
    );

    // Apply Style From preserving target data bindings.
    let mut target_doc = session.document().clone();
    target_doc.add_data_sheet(xy_4pl_sheet("data-4pl-2")).unwrap();
    session = Session::from_document(target_doc);
    run_cmds(
        &mut session,
        &[
            ("graph.create", json!({ "sheet_id": "g-4pl-2", "data_sheet_id": "data-4pl-2", "kind": "xy" })),
            ("graph.applyStyleFrom", json!({ "sheet_id": "g-4pl-2", "donor_sheet_id": "g-4pl" })),
        ],
    );
    let g2 = gs(&session, "g-4pl-2");
    assert_eq!(g2.spec.primary_source_sheet_id.as_str(), "data-4pl-2");
    assert_eq!(g2.spec.series[0].source_sheet_id.as_str(), "data-4pl-2");
    assert_eq!(g2.spec.frame_preset, FramePreset::OpenL);
    assert_eq!(g2.spec.y_axis.break_ornament, BreakOrnament::DoubleSlash);
    assert_eq!(g2.spec.y_axis.segments.len(), 1);

    // 4. Compile scene and export SVG, PDF, PNG, TIFF (both payload & file output).
    let scene = compile_sheet_scene(session.document(), &SheetId::new("g-4pl")).unwrap();
    assert!(scene.width_pt > 0.0 && scene.height_pt > 0.0);

    let (svg_path, pdf_path, png_path, tiff_path) = (dir.child("g.svg"), dir.child("g.pdf"), dir.child("g.png"), dir.child("g.tiff"));
    let svg_out = ok_cmd(&mut session, "export.svg", json!({ "sheet_id": "g-4pl", "path": svg_path.to_string_lossy(), "return_bytes": true }));
    let svg_str = svg_out.payload["svg"].as_str().unwrap();
    assert!(svg_str.contains("<svg") && curvebook_svg::validate_svg_structure(svg_str).is_ok());
    assert!(std::fs::read_to_string(&svg_path).unwrap().contains("<svg"));

    let pdf_out = ok_cmd(
        &mut session,
        "export.pdf",
        json!({ "sheet_id": "g-4pl", "color_space": "cmyk", "path": pdf_path.to_string_lossy(), "return_bytes": true }),
    );
    assert!(pdf_out.payload["byte_len"].as_u64().unwrap() > 100 && pdf_out.payload["base64"].as_str().unwrap().len() > 100);
    assert!(std::fs::read(&pdf_path).unwrap().starts_with(b"%PDF-"));
    // AUD-02-21: export.pdf grayscale & rejecting both sheet_id and sheet_ids.
    let gray = ok_cmd(&mut session, "export.pdf", json!({ "sheet_id": "g-4pl", "color_space": "grayscale" }));
    assert!(gray.payload["byte_len"].as_u64().unwrap() > 100 && gray.payload["color_space"] == "Grayscale");
    assert_bad_input(&mut session, "export.pdf", json!({ "sheet_id": "g-4pl", "sheet_ids": ["g-4pl"] }));

    let png_out = ok_cmd(&mut session, "export.png", json!({ "sheet_id": "g-4pl", "dpi": 150, "path": png_path.to_string_lossy() }));
    assert!(png_out.payload["byte_len"].as_u64().unwrap() > 100);
    assert!(std::fs::read(&png_path).unwrap().starts_with(&[0x89, b'P', b'N', b'G']));

    let tiff_out =
        ok_cmd(&mut session, "export.tiff", json!({ "sheet_id": "g-4pl", "dpi": 150, "compression": "lzw", "path": tiff_path.to_string_lossy() }));
    assert!(tiff_out.payload["byte_len"].as_u64().unwrap() > 100);
    let tiff_bytes = std::fs::read(&tiff_path).unwrap();
    assert!(tiff_bytes.starts_with(b"II*\0") || tiff_bytes.starts_with(b"MM\0*"));
}

#[test]
fn test_stats_anova_auto_brackets_update_params_and_retarget() {
    let mut session = session_with("ANOVA Study", vec![anova_col("col-1", 0.0), anova_col("col-2", 5.0), sample_survival_sheet("surv-incompatible")]);

    let anova_out = ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "stat-anova", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "tukey" }),
    );
    assert!(anova_out.payload["pairwise_comparisons_count"].as_u64().unwrap() >= 3);

    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column" }));
    let br_out = ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({ "sheet_id": "g-col", "result_sheet_id": "stat-anova", "significant_only": true, "style": "square", "label_mode": "stars" }),
    );
    assert!(br_out.payload["added"].as_u64().unwrap() >= 1);

    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({ "sheet_id": "g-col", "result_sheet_id": "stat-anova", "group_a": "Vehicle", "group_b": "High Dose", "style": "curly", "label_mode": "numeric" }),
    );
    // AUD-02-14: bracket label_mode rejects blank and preserves case in Custom label.
    assert_bad_input(
        &mut session,
        "graph.addComparisonBrackets",
        json!({ "sheet_id": "g-col", "result_sheet_id": "stat-anova", "label_mode": "   " }),
    );
    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({ "sheet_id": "g-col", "result_sheet_id": "stat-anova", "group_a": "Vehicle", "group_b": "Low Dose", "label_mode": "P < 0.001 (Bonferroni)" }),
    );
    let custom_br = gs(&session, "g-col").spec.comparisons.iter().find(|b| b.group_a == 0 && b.group_b == 1).expect("Vehicle vs Low Dose bracket");
    assert_eq!(custom_br.label_mode, BracketLabelMode::Custom("P < 0.001 (Bonferroni)".into()));
    assert!(compile_sheet_scene(session.document(), &SheetId::new("g-col")).unwrap().width_pt > 0.0);

    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "stat-anova", "kind": "kruskal_wallis", "multiplicity": "dunn", "confidence_percent": 99.0 }),
    );
    assert!(matches!(rs(&session, "stat-anova").analysis.kind, AnalysisKind::OneWayAnova(_)));

    ok_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "stat-anova", "source_sheet_id": "col-2" }));
    assert_eq!(rs(&session, "stat-anova").analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("col-2"));
    let _ = err_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "stat-anova", "source_sheet_id": "surv-incompatible" }));
    assert_eq!(rs(&session, "stat-anova").analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("col-2"));
}

#[test]
fn test_survival_km_and_cox_with_number_at_risk_graph() {
    let mut session = session_with("Survival & Cox Study", vec![sample_survival_sheet("surv-1"), sample_multivariate_sheet("mv-cox")]);
    run_cmds(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "stat-km", "source_sheet_id": "surv-1", "kind": "kaplan_meier" })),
            (
                "stats.run",
                json!({ "sheet_id": "stat-cox", "source_sheet_id": "mv-cox", "kind": "cox_ph", "time_column": 3, "status_column": 4, "predictor_columns": [0, 1] }),
            ),
            ("graph.create", json!({ "sheet_id": "g-surv", "data_sheet_id": "surv-1", "kind": "survival" })),
            ("graph.setSpec", json!({ "sheet_id": "g-surv", "survival_number_at_risk": true })),
        ],
    );

    assert!(!rs(&session, "stat-km").fitted_curves.is_empty());
    assert!(rs(&session, "stat-km").tabs.iter().any(|t| t.kind == ResultTabKind::NumberAtRisk));
    assert_eq!(rs(&session, "stat-cox").status, ResultStatus::UpToDate);
    assert!(gs(&session, "g-surv").spec.survival_number_at_risk);

    let scene = compile_sheet_scene(session.document(), &SheetId::new("g-surv")).unwrap();
    assert!(scene.width_pt > 0.0 && !scene.primitives.is_empty());
    assert!(ok_cmd(&mut session, "export.svg", json!({ "sheet_id": "g-surv" })).payload["svg"].as_str().unwrap().contains("<svg"));
}

#[test]
fn test_multivariate_pca_bubble_and_transform() {
    let mut session = session_with("Multivariate Bubble", vec![sample_multivariate_sheet("mv-1"), xy_4pl_sheet("xy-1")]);
    run_cmds(
        &mut session,
        &[
            ("transform.run", json!({ "sheet_id": "tr-log", "source_sheet_id": "xy-1", "kind": "math", "y_transform": "log10" })),
            ("stats.run", json!({ "sheet_id": "stat-pca", "source_sheet_id": "mv-1", "kind": "pca", "standardize": true })),
            ("graph.create", json!({ "sheet_id": "g-mv", "data_sheet_id": "mv-1" })),
            ("graph.setKind", json!({ "sheet_id": "g-mv", "kind": "multiple_variables" })),
            (
                "graph.setSeries",
                json!({ "sheet_id": "g-mv", "multivariate": { "x_column": 0, "y_column": 1, "color": { "column": 5, "categorical": true }, "size": { "column": 2, "min_radius_pt": 4.0, "max_radius_pt": 14.0 }, "label_column": 5, "show_convex_hulls": true } }),
            ),
        ],
    );
    assert_eq!(rs(&session, "tr-log").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "stat-pca").status, ResultStatus::UpToDate);
    assert_eq!(gs(&session, "g-mv").spec.kind, GraphKind::MultipleVariables);
    assert!(gs(&session, "g-mv").spec.multivariate.is_some());

    let scene = compile_sheet_scene(session.document(), &SheetId::new("g-mv")).unwrap();
    assert!(scene.width_pt > 0.0 && !scene.primitives.is_empty());
}

#[test]
fn test_aligned_layout_scene_compilation_and_exports() {
    let mut session = session_with("Publication Figure", vec![xy_4pl_sheet("xy-1"), anova_col("col-1", 0.0)]);
    run_cmds(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "stat-1", "source_sheet_id": "col-1", "kind": "one_way_anova" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column" })),
            (
                "layout.create",
                json!({ "sheet_id": "layout-fig1", "title": "Figure 1", "preset": "double_column", "grid_template": [2, 1], "panel_badges": "uppercase" }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "layout-fig1", "kind": "graph", "graph_sheet_id": "g-xy", "bounds_pt": [20.0, 20.0, 220.0, 140.0] }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "layout-fig1", "kind": "graph", "graph_sheet_id": "g-col", "bounds_pt": [32.0, 180.0, 220.0, 140.0] }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "layout-fig1", "kind": "table", "source_sheet_id": "stat-1", "bounds_pt": [265.0, 20.0, 210.0, 140.0] }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "layout-fig1", "kind": "text", "markdown": "**Panel summary**", "bounds_pt": [265.0, 180.0, 200.0, 30.0] }),
            ),
        ],
    );

    let align_out = ok_cmd(&mut session, "layout.alignOrigins", json!({ "sheet_id": "layout-fig1" }));
    assert_eq!(align_out.payload["align_plot_origins"], true);
    assert_eq!(align_out.payload["panels"][0]["x"], align_out.payload["panels"][1]["x"]);

    ok_cmd(&mut session, "layout.setSpec", json!({ "sheet_id": "layout-fig1", "orientation": "landscape" }));
    let scene = compile_sheet_scene(session.document(), &SheetId::new("layout-fig1")).unwrap();
    assert!(scene.width_pt > scene.height_pt && scene.primitives.len() >= 4);

    let svg = ok_cmd(&mut session, "export.svg", json!({ "sheet_id": "layout-fig1" }));
    assert!(curvebook_svg::validate_svg_structure(svg.payload["svg"].as_str().unwrap()).is_ok());
    for (id, params) in [
        ("export.pdf", json!({ "sheet_id": "layout-fig1" })),
        ("export.png", json!({ "sheet_id": "layout-fig1", "dpi": 150 })),
        ("export.tiff", json!({ "sheet_id": "layout-fig1", "dpi": 150, "compression": "deflate" })),
    ] {
        assert!(ok_cmd(&mut session, id, params).payload["byte_len"].as_u64().unwrap() > 100);
    }
}

#[test]
fn test_registry_completeness_and_undo_redo_of_sci_commands() {
    let reg = cmd::registry();
    let mut seen = BTreeSet::new();
    for spec in reg.specs() {
        assert!(!spec.id.is_empty() && !spec.label.is_empty());
        assert!(matches!(spec.id, "project.inspect" | "project.audit" | "table.simulateXy") || !spec.menu_path.is_empty(), "{}", spec.id);
        assert!(seen.insert(spec.id), "duplicate command id `{}`", spec.id);
    }

    for id in [
        "edit.undo",
        "edit.redo",
        "project.new",
        "sheet.createData",
        "table.setCell",
        "transform.run",
        "stats.run",
        "fit.run",
        "analysis.run",
        "analysis.updateParams",
        "analysis.retargetData",
        "analysis.exportJson",
        "analysis.exportCsv",
        "graph.create",
        "graph.initialize",
        "graph.setKind",
        "graph.setSpec",
        "graph.setAxes",
        "graph.setSeries",
        "graph.setRegressionOverlay",
        "graph.addComparisonBrackets",
        "graph.addAnnotation",
        "graph.applyStyleFrom",
        "layout.create",
        "layout.setSpec",
        "layout.addPanel",
        "layout.alignOrigins",
        "export.svg",
        "export.pdf",
        "export.png",
        "export.tiff",
    ] {
        assert!(reg.get(id).is_some(), "missing registry entry for `{id}`");
    }

    // Verify every command in cmd::registry() is recognized by Session (none returns unknown command).
    let mut session = Session::new();
    for spec in reg.specs() {
        if matches!(spec.id, "file.new" | "project.new") {
            continue;
        }
        if let Err(err) = session.execute(spec.id, json!({})) {
            assert!(!err.to_string().contains("unknown engine command"), "registered command `{}` not wired: {err}", spec.id);
        }
    }

    // Verify undo/redo around graph + analysis commands.
    let mut s2 = session_with("Undo Test", vec![anova_col("c1", 0.0)]);
    run_cmds(
        &mut s2,
        &[
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "c1", "kind": "column" })),
            ("graph.setAxes", json!({ "sheet_id": "g1", "axis": "y", "title": "Updated Axis" })),
        ],
    );
    assert_eq!(gs(&s2, "g1").spec.y_axis.title, "Updated Axis");
    ok_cmd(&mut s2, "edit.undo", json!({}));
    assert_ne!(gs(&s2, "g1").spec.y_axis.title, "Updated Axis");
    ok_cmd(&mut s2, "edit.redo", json!({}));
    assert_eq!(gs(&s2, "g1").spec.y_axis.title, "Updated Axis");
}

#[test]
fn test_malformed_and_non_ascii_color_strings_rejected_without_panic() {
    let mut session = session_with("Color Validation", vec![anova_col("c1", 0.0)]);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "c1", "kind": "column" }));

    for bad_color in ["#a€bb", "#a€bbcc", "#€€", "#12345", "#zzzzzz", ""] {
        let err = err_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "color": bad_color }));
        assert!(err.to_string().contains("invalid hex"), "unexpected error for `{bad_color}`: {err}");
    }
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "color": "#1F77B4CC" }));
}

#[test]
fn aud_02_04_10_15_22_24_and_ext_01_fit_graph_validation_and_x_scale_warnings() {
    // AUD-02-04: linear/deming fit.run preserves standard_addition, extend_line_to_x_intercept, and Deming VarianceRatio.
    let mut s_xy = session_with("XY", vec![xy_sheet("xy-1", "Dose", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Drug A", &[3.1, 4.9, 7.2, 8.8, 11.1])])]);
    run_cmds(
        &mut s_xy,
        &[
            (
                "fit.run",
                json!({ "sheet_id": "lin-std", "source_sheet_id": "xy-1", "kind": "linear", "standard_addition": true, "extend_line_to_x_intercept": true }),
            ),
            ("fit.run", json!({ "sheet_id": "dem-eq", "source_sheet_id": "xy-1", "kind": "deming" })),
            (
                "fit.run",
                json!({ "sheet_id": "dem-ratio", "source_sheet_id": "xy-1", "kind": "deming", "deming_error": { "VarianceRatio": { "lambda": 10.0 } }, "extend_line_to_x_intercept": true }),
            ),
        ],
    );
    let AnalysisKind::LinearRegression(ref lin) = rs(&s_xy, "lin-std").analysis.kind else { panic!("expected LinearRegression") };
    assert!(lin.standard_addition && lin.extend_line_to_x_intercept);
    let AnalysisKind::LinearRegression(ref dem) = rs(&s_xy, "dem-ratio").analysis.kind else { panic!("expected Deming") };
    assert!(dem.deming_error == DemingErrorSpec::VarianceRatio { lambda: 10.0 } && dem.extend_line_to_x_intercept);
    assert!((scalar(&s_xy, "dem-eq", "Slope") - scalar(&s_xy, "dem-ratio", "Slope")).abs() > 1e-6);

    // AUD-02-10: graph title stays synced across create, initialize, setSpec, and explicit inner spec.title.
    for (cmd_id, params, exp_sheet, exp_spec) in [
        ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy-1", "title": "Created Title" }), "Created Title", "Created Title"),
        ("graph.initialize", json!({ "sheet_id": "g1", "kind": "xy", "title": "Initialized Title" }), "Initialized Title", "Initialized Title"),
        ("graph.setSpec", json!({ "sheet_id": "g1", "title": "SetSpec Title" }), "SetSpec Title", "SetSpec Title"),
        (
            "graph.setSpec",
            json!({ "sheet_id": "g1", "title": "Sheet Label", "spec": { "title": "Explicit Inner Spec Title" } }),
            "Sheet Label",
            "Explicit Inner Spec Title",
        ),
    ] {
        ok_cmd(&mut s_xy, cmd_id, params);
        assert_eq!((gs(&s_xy, "g1").title.as_str(), gs(&s_xy, "g1").spec.title.as_str()), (exp_sheet, exp_spec));
    }

    // AUD-02-24: formatSelectedPoints mode="clear" removes stale out-of-bounds point override.
    let mut doc_oob = s_xy.document().clone();
    doc_oob.graph_sheet_mut(&SheetId::new("g1")).unwrap().spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 99,
        subcol: None,
        hidden: true,
        ..Default::default()
    });
    let mut s_oob = Session::from_document(doc_oob);
    let clr = ok_cmd(
        &mut s_oob,
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g1", "mode": "clear", "points": [{ "series_index": 0, "point_index": 99 }] }),
    );
    assert!(clr.payload["override_count"] == 0 && gs(&s_oob, "g1").spec.point_overrides.is_empty());

    // AUD-02-15 & AUD-02-22(1,2): misplaced create_graph/spec conflicts, strict graph.addAnnotation & edit.pasteResultTable validation.
    let mut s_v = session_with("Val", vec![col_sheet("col-1", "G", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])]);
    run_cmds(
        &mut s_v,
        &[
            ("stats.run", json!({ "sheet_id": "res-1", "source_sheet_id": "col-1", "kind": "descriptive" })),
            ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "col-1" })),
        ],
    );
    let spec_v = serde_json::to_value(AnalysisSpec::new("res-spec", "col-1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    assert_bad_inputs(
        &mut s_v,
        &[
            ("stats.run", json!({ "source_sheet_id": "col-1", "kind": "descriptive", "create_graph": true })),
            ("transform.run", json!({ "source_sheet_id": "col-1", "kind": "normalize", "graph_sheet_id": "g-99" })),
            ("analysis.run", json!({ "create_graph": true })),
            ("analysis.run", json!({ "sheet_id": "other-id", "spec": spec_v })),
            ("analysis.run", json!({ "source_sheet_id": "other-src", "spec": spec_v })),
            (
                "graph.addAnnotation",
                json!({ "sheet_id": "g1", "annotation": { "TextBox": { "bounds_pt": { "x": 10.0, "y": 10.0, "width": 80.0, "height": 20.0 }, "markdown": "hi", "bordered": false } }, "kind": "text" }),
            ),
            ("graph.addAnnotation", json!({ "sheet_id": "g1", "kind": "text", "text": "hi", "bordred": true })),
            ("graph.addAnnotation", json!({ "sheet_id": "g1", "kind": "text", "text": "hi", "x_pt": "not_a_number" })),
            ("graph.addAnnotation", json!({ "sheet_id": "g1", "kind": "shape", "shape": "triangle" })),
            ("edit.pasteResultTable", json!({ "source_sheet_id": "res-1", "target_sheet_id": "g1", "style": { "bogus_key": true } })),
        ],
    );

    // EXT-01: fit.run default equation picks agonist_vs_response_4pl vs log_agonist_vs_response_4pl by X scale, surfaces scale/identifiability warnings, and inspects multi-subcolumn X.
    let (raw_xs, raw_ys) = ([0.001, 0.01, 0.1, 1.0, 10.0, 100.0, 1000.0], [2.0, 5.0, 18.0, 50.0, 82.0, 95.0, 99.0]);
    let mut s_raw = session_with("Raw", vec![xy_sheet("xy-1", "D", "X", &raw_xs, &[("A", &raw_ys)])]);
    assert_eq!(
        ok_cmd(&mut s_raw, "fit.run", json!({ "sheet_id": "fit-raw", "source_sheet_id": "xy-1" })).payload["equation_id"],
        "agonist_vs_response_4pl"
    );
    assert!(matches!(&rs(&s_raw, "fit-raw").analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "agonist_vs_response_4pl"));

    let mut s_log = session_with("Log", vec![xy_sheet("xy-1", "D", "X", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0], &[("A", &raw_ys)])]);
    assert_eq!(
        ok_cmd(&mut s_log, "fit.run", json!({ "sheet_id": "fit-log", "source_sheet_id": "xy-1" })).payload["equation_id"],
        "log_agonist_vs_response_4pl"
    );

    let mut s_mis = session_with(
        "Mis",
        vec![xy_sheet("xy-1", "D", "X", &[1.0, 10.0, 100.0, 1_000.0, 10_000.0, 100_000.0], &[("A", &[2.0, 12.0, 48.0, 85.0, 97.0, 99.0])])],
    );
    let mis =
        ok_cmd(&mut s_mis, "fit.run", json!({ "sheet_id": "fit-mis", "source_sheet_id": "xy-1", "equation_id": "log_agonist_vs_response_4pl" }));
    assert!(!mis.payload["scale_warnings"].as_array().unwrap().is_empty() && !mis.warnings.is_empty());
    assert!(mis.payload["ambiguous"].is_boolean() && mis.payload["fit_status"].is_string() && mis.payload["identifiability_warnings"].is_array());

    let mut s_amb =
        session_with("Amb", vec![xy_sheet("xy-1", "D", "X", &[-9.0, -8.5, -8.0, -7.5, -7.0, -6.5], &[("A", &[1.0, 1.3, 2.2, 4.5, 9.8, 21.0])])]);
    let amb = ok_cmd(
        &mut s_amb,
        "fit.run",
        json!({ "sheet_id": "fit-amb", "source_sheet_id": "xy-1", "equation_id": "log_agonist_vs_response_4pl", "identify_unstable_parameters": true }),
    );
    assert!(amb.payload["ambiguous"].as_bool().unwrap() || !amb.payload["identifiability_warnings"].as_array().unwrap().is_empty());

    let mut mx =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::Single, 1, raw_xs.len())
            .unwrap();
    for (r, (&x, &y)) in raw_xs.iter().zip(&raw_ys).enumerate() {
        (mx.x_cells[r][0], mx.x_cells[r][1], mx.data_sets[0].cells[r][0]) = (Cell::empty(), Cell::number(x), Cell::number(y));
    }
    let mut doc_mx = ProjectDocument::new("Multi-X").unwrap();
    doc_mx.add_data_sheet(DataSheet::new("xy-mx", "Multi-X", TableArchetype::Xy(mx)).unwrap()).unwrap();
    assert_eq!(
        ok_cmd(&mut Session::from_document(doc_mx), "fit.run", json!({ "sheet_id": "fit-mx", "source_sheet_id": "xy-mx" })).payload["equation_id"],
        "agonist_vs_response_4pl"
    );
}

#[test]
fn engine_analysis_run_supports_r34_7_d1_options_and_xy_x_scope() {
    use curvebook_doc::{
        AnalysisKind, Cell, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DiagnosticCiMethod, ProjectDocument, RmSphericityCorrection,
        SubcolumnMode, TableArchetype, XColumnMode, XyTable, analysis_uses_xy_x, count_excluded_cells_scoped,
    };

    // 1. Linear Working-Hotelling bands + XY Descriptive include_x_column + scope & DAG recalc on X edit.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy.x_title = String::from("Conc");
    for (r, (x, y)) in [(1.0, 2.2), (2.0, 4.1), (3.0, 6.3), (4.0, 8.0), (5.0, 10.4)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut doc = ProjectDocument::new("D1 Wire").unwrap();
    doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();

    // 2. Duplicate-pair Deming table.
    let mut dup =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::RawReplicates(2), 1, 5)
            .unwrap();
    for (r, ((x1, x2), (y1, y2))) in [
        ((10.0, 10.8), (12.0, 12.2)),
        ((20.0, 20.9), (24.1, 24.3)),
        ((30.0, 29.2), (35.9, 36.2)),
        ((40.0, 40.7), (48.0, 48.2)),
        ((50.0, 49.1), (60.1, 59.8)),
    ]
    .into_iter()
    .enumerate()
    {
        dup.x_cells[r][0] = Cell::number(x1);
        dup.x_cells[r][1] = Cell::number(x2);
        dup.data_sets[0].cells[r][0] = Cell::number(y1);
        dup.data_sets[0].cells[r][1] = Cell::number(y2);
    }
    doc.add_data_sheet(DataSheet::new("xy-dup", "Dup", TableArchetype::Xy(dup)).unwrap()).unwrap();

    // 3. Contingency 2x2 table.
    let mut ct = ContingencyTable::new(2, 2).unwrap();
    ct.data_sets[0].cells[0][0] = Cell::number(42.0);
    ct.data_sets[1].cells[0][0] = Cell::number(8.0);
    ct.data_sets[0].cells[1][0] = Cell::number(5.0);
    ct.data_sets[1].cells[1][0] = Cell::number(45.0);
    doc.add_data_sheet(DataSheet::new("ct-1", "CT", TableArchetype::Contingency(ct)).unwrap()).unwrap();

    // 4. RM-ANOVA table.
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 5).unwrap();
    for (r, row) in [[10.0, 12.0, 15.0, 19.0], [11.0, 13.0, 18.0, 22.0], [9.0, 14.0, 16.0, 25.0], [13.0, 15.0, 21.0, 29.0], [12.0, 14.0, 19.0, 24.0]]
        .into_iter()
        .enumerate()
    {
        for (c, v) in row.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new("col-rm", "RM", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut session = Session::from_document(doc);

    // Run Working-Hotelling linear regression via JSON params.
    ok_cmd(&mut session, "fit.run", json!({ "sheet_id": "r-wh", "source_sheet_id": "xy-1", "kind": "linear", "working_hotelling_bands": true }));
    let r_wh = session.document().result_sheet(&curvebook_doc::SheetId::new("r-wh")).unwrap();
    assert!(matches!(r_wh.analysis.kind, AnalysisKind::LinearRegression(ref s) if s.working_hotelling_bands));
    assert!(r_wh.scalars.iter().any(|s| s.key == "WorkingHotellingMultiplier"));

    // Run Deming from duplicates via JSON params.
    ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "r-dem", "source_sheet_id": "xy-dup", "kind": "deming", "deming_error_from_duplicates": true }),
    );
    let r_dem = session.document().result_sheet(&curvebook_doc::SheetId::new("r-dem")).unwrap();
    assert!(matches!(r_dem.analysis.kind, AnalysisKind::LinearRegression(ref s) if s.deming_error_from_duplicates));
    assert!(r_dem.scalars.iter().any(|s| s.key == "DemingRepeatabilitySdX"));

    // Run Contingency with Clopper-Pearson diagnostic CIs via JSON params.
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "r-cp",
            "source_sheet_id": "ct-1",
            "kind": "fisher_exact",
            "compute_sensitivity_specificity": true,
            "diagnostic_ci_method": "clopper_pearson"
        }),
    );
    let r_cp = session.document().result_sheet(&curvebook_doc::SheetId::new("r-cp")).unwrap();
    assert!(matches!(r_cp.analysis.kind, AnalysisKind::Contingency(ref s) if s.diagnostic_ci_method == DiagnosticCiMethod::ClopperPearson));
    assert!(r_cp.tabs.iter().find(|t| t.id == "contingency-ratios").unwrap().row_labels.iter().any(|l| l.contains("Clopper-Pearson")));

    // Run RM-ANOVA with Huynh-Feldt primary correction via JSON params.
    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "r-hf", "source_sheet_id": "col-rm", "kind": "rm_one_way_anova", "sphericity_correction": "huynh_feldt" }),
    );
    let r_hf = session.document().result_sheet(&curvebook_doc::SheetId::new("r-hf")).unwrap();
    assert!(matches!(
        r_hf.analysis.kind,
        AnalysisKind::OneWayAnova(ref s) if s.effective_sphericity_correction() == RmSphericityCorrection::HuynhFeldt
    ));

    // Run XY Descriptive Statistics with include_x_column: true and verify scope + DAG recalc on X edit.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r-desc-x", "source_sheet_id": "xy-1", "kind": "descriptive", "include_x_column": true }));
    let r_dx = session.document().result_sheet(&curvebook_doc::SheetId::new("r-desc-x")).unwrap();
    assert!(analysis_uses_xy_x(&r_dx.analysis.kind));
    let mean_before = r_dx.scalars.iter().find(|s| s.key == "Mean" && s.data_set_index.is_none()).unwrap().value;
    assert!((mean_before - 3.0).abs() < 1e-12);

    // Edit an X cell -> DAG must invalidate and recompute X Mean!
    ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "xy-1", "row": 4, "value": 15.0 }));
    let r_dx_after = session.document().result_sheet(&curvebook_doc::SheetId::new("r-desc-x")).unwrap();
    let mean_after = r_dx_after.scalars.iter().find(|s| s.key == "Mean" && s.data_set_index.is_none()).unwrap().value;
    assert!((mean_after - 5.0).abs() < 1e-12, "X Mean must recompute after X edit, got {mean_after}");

    // Exclude an X cell -> count_excluded_cells_scoped counts it when include_x_column == true.
    ok_cmd(&mut session, "table.excludeCells", json!({ "sheet_id": "xy-1", "target": "x", "row": 0, "excluded": true }));
    let ds_xy = session.document().data_sheet(&curvebook_doc::SheetId::new("xy-1")).unwrap();
    let r_dx_ex = session.document().result_sheet(&curvebook_doc::SheetId::new("r-desc-x")).unwrap();
    assert_eq!(count_excluded_cells_scoped(ds_xy, &r_dx_ex.analysis, &[0]), 1);
}

#[test]
fn graph_series_patches_overlays_and_proportional_resize_regressions() {
    use curvebook_doc::{EmbeddedTableStyle, GraphAnnotation, GraphicalDataObject, RectPt, SheetId, SizePt};

    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "cols": 2, "rows": 5 }));
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "xy1", "values": [1.0, 2.0, 3.0, 4.0, 5.0] }));
    for r in 0..5 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy1", "row": r, "col": 0, "value": 2.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "xy1", "row": r, "col": 1, "value": 10.0 + 2.0 * r as f64 }));
    }

    // CB-1809 & CB-1817: all_series marker/line size/width edits do not resurrect hidden markers/lines; `{}` restores default without style_overrides.
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gxy", "data_sheet_id": "xy1", "kind": "xy", "option_id": "xy.scatter" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "series_index": 1, "marker": null, "connecting_line": { "kind": "straight" } }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "all_series": true, "marker": { "size_pt": 8.0 } }));
    if let GraphicalDataObject::ScatterAndLine { marker, .. } = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series[1].gdo {
        assert!(marker.is_none(), "CB-1809: all_series marker.size_pt must not resurrect hidden markers on series 1");
    }
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "all_series": true, "connecting_line": { "stroke_width_pt": 2.5 } }));
    if let GraphicalDataObject::ScatterAndLine { line, .. } = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series[0].gdo {
        assert!(line.is_none(), "CB-1809: all_series connecting_line.stroke_width_pt must not add line to scatter-only series 0");
    }
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gxy", "series_index": 1, "marker": {} }));
    let s1 = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series[1];
    assert!(matches!(&s1.gdo, GraphicalDataObject::ScatterAndLine { marker: Some(_), .. }));
    assert!(!s1.style_overrides.marker_shape && !s1.style_overrides.marker_size_pt, "CB-1817: {{}} must keep style_overrides false");

    // CB-1810: clear + all_series + result_sheet_id only clears matching overlay; replacing preserves shaded_ribbon when omitted.
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit_a", "source_sheet_id": "xy1", "equation_id": "straight_line", "selected_data_sets": [0] }));
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit_b", "source_sheet_id": "xy1", "equation_id": "straight_line", "selected_data_sets": [1] }));
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "series_index": 0, "result_sheet_id": "fit_a", "shaded_ribbon": false }));
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "series_index": 1, "result_sheet_id": "fit_b", "shaded_ribbon": true }));
    ok_cmd(
        &mut s,
        "graph.setRegressionOverlay",
        json!({ "sheet_id": "gxy", "series_index": 0, "result_sheet_id": "fit_a", "show_confidence_band": false }),
    );
    assert!(!s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series[0].regression_overlay.as_ref().unwrap().shaded_ribbon);
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "gxy", "all_series": true, "clear": true, "result_sheet_id": "fit_a" }));
    let gxy_s = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.series;
    assert!(gxy_s[0].regression_overlay.is_none() && gxy_s[1].regression_overlay.is_some());

    // CB-1700 & CB-1722 (graph half): ProportionalScale scales arrow width, table font, figure_style, and locked-aspect image uniformly.
    let png_b64 = encode_base64(&crate::graph_and_layout::encode_quadrant_png(50, 50));
    ok_cmd(
        &mut s,
        "graph.insertImage",
        json!({
            "sheet_id": "gxy",
            "bytes_base64": png_b64,
            "bounds_pt": [10.0, 10.0, 50.0, 50.0],
            "lock_aspect_ratio": true,
            "crop": { "left_pt": 2.0, "right_pt": 2.0, "top_pt": 2.0, "bottom_pt": 2.0 }
        }),
    );
    let mut rspec = s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec.clone();
    rspec.canvas_size_pt = SizePt::new(200.0, 200.0);
    rspec.figure_style.stroke_roles.axis_pt = Some(1.0);
    rspec.figure_style.type_roles.title_pt = Some(10.0);
    rspec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (10.0, 10.0),
        end_pt: (60.0, 60.0),
        arrowhead: true,
        dash: curvebook_palette::LineDashStyle::Solid,
        color: curvebook_palette::Rgba8::rgb(0, 0, 0),
        width_pt: Some(2.0),
    });
    rspec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("fit_a"),
        tab_id: None,
        bounds_pt: RectPt::new(10.0, 80.0, 80.0, 40.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle { font_size_pt: 8.0, ..Default::default() },
    });
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "gxy", "spec": rspec }));

    let target = curvebook_doc::FigureCanvasPreset::Slide16x9.dimensions_pt();
    let (sx, sy) = (target.width / 200.0, target.height / 200.0);
    let scale_1d = sx.min(sy);
    ok_cmd(&mut s, "graph.applyCanvasPreset", json!({ "sheet_id": "gxy", "preset": "Slide16x9", "resize_mode": "ProportionalScale" }));
    let resized = &s.document().graph_sheet(&SheetId::new("gxy")).unwrap().spec;
    assert!((resized.figure_style.stroke_roles.axis_pt.unwrap() - scale_1d).abs() < 1e-4);
    assert!((resized.figure_style.type_roles.title_pt.unwrap() - 10.0 * scale_1d).abs() < 1e-3);
    assert!(matches!(&resized.annotations[1], GraphAnnotation::LineOrArrow { width_pt: Some(w), .. } if (*w - 2.0 * scale_1d).abs() < 1e-3));
    assert!(
        matches!(&resized.annotations[2], GraphAnnotation::EmbeddedResultTable { style, .. } if (style.font_size_pt - 8.0 * scale_1d).abs() < 1e-3)
    );
    if let GraphAnnotation::EmbeddedImage { bounds_pt, crop, .. } = &resized.annotations[0] {
        let expected_side = 50.0 * scale_1d;
        let expected_x = 10.0 * sx + (50.0 * sx - expected_side) * 0.5;
        assert!((bounds_pt.width - bounds_pt.height).abs() < 1e-4 && (bounds_pt.width - expected_side).abs() < 1e-3);
        assert!((bounds_pt.x - expected_x).abs() < 1e-3);
        assert!((crop.left_pt - 2.0 * scale_1d).abs() < 1e-3 && (crop.top_pt - 2.0 * scale_1d).abs() < 1e-3);
    } else {
        panic!("expected EmbeddedImage");
    }
}

#[test]
fn layout_spec_unit_orientation_and_image_crop_regressions() {
    use curvebook_doc::{LayoutItem, PageOrientation, PhysicalUnit, SheetId};

    let mut s = Session::new();

    // CB-1725: partial spec with portrait width/height on a landscape layout updates orientation and does not swap.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_land", "width": 200.0, "height": 100.0, "unit": "mm", "orientation": "landscape" }));
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_land", "spec": { "width": 100.0, "height": 200.0 } }));
    let land_spec = &s.document().layout_sheet(&SheetId::new("lay_land")).unwrap().spec;
    assert_eq!(land_spec.orientation, PageOrientation::Portrait);
    let land_pt = land_spec.page_size_pt();
    assert!((land_pt.width - PhysicalUnit::Millimeters.to_points(100.0)).abs() < 1e-4);
    assert!((land_pt.height - PhysicalUnit::Millimeters.to_points(200.0)).abs() < 1e-4);

    // CB-1726: changing only unit converts stored width & height so physical size stays constant.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_unit", "width": 174.0, "height": 120.0, "unit": "mm" }));
    let pt_before = s.document().layout_sheet(&SheetId::new("lay_unit")).unwrap().spec.page_size_pt();
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_unit", "unit": "in" }));
    let after_top = &s.document().layout_sheet(&SheetId::new("lay_unit")).unwrap().spec;
    assert_eq!(after_top.unit, PhysicalUnit::Inches);
    assert!((after_top.page_size_pt().width - pt_before.width).abs() < 1e-4);
    ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "lay_unit", "spec": { "unit": "Centimeters" } }));
    let after_spec = &s.document().layout_sheet(&SheetId::new("lay_unit")).unwrap().spec;
    assert_eq!(after_spec.unit, PhysicalUnit::Centimeters);
    assert!((after_spec.page_size_pt().width - pt_before.width).abs() < 1e-4);

    // CB-1722 (layout half) & CB-1727: locked-aspect layout image stays square on page preset change; crop scales on resize.
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay_img", "width": 300.0, "height": 300.0, "unit": "pt" }));
    let png_b64 = encode_base64(&crate::graph_and_layout::encode_quadrant_png(100, 100));
    ok_cmd(
        &mut s,
        "layout.insertImage",
        json!({
            "sheet_id": "lay_img",
            "panel_id": "img1",
            "bytes_base64": png_b64,
            "bounds_pt": [20.0, 20.0, 200.0, 200.0],
            "lock_aspect_ratio": true,
            "crop": { "left_pt": 50.0, "right_pt": 0.0, "top_pt": 20.0, "bottom_pt": 0.0 }
        }),
    );
    ok_cmd(&mut s, "layout.updateImage", json!({ "sheet_id": "lay_img", "panel_id": "img1", "width_pt": 100.0 }));
    if let LayoutItem::EmbeddedImage { bounds_pt, crop, .. } = &s.document().layout_sheet(&SheetId::new("lay_img")).unwrap().spec.items[0] {
        assert!((bounds_pt.width - 100.0).abs() < 1e-6 && (bounds_pt.height - 100.0).abs() < 1e-6);
        assert!((crop.left_pt - 25.0).abs() < 1e-6 && (crop.top_pt - 10.0).abs() < 1e-6);
    }
    ok_cmd(&mut s, "layout.updateImage", json!({ "sheet_id": "lay_img", "panel_id": "img1", "width_pt": 40.0 }));
    if let LayoutItem::EmbeddedImage { bounds_pt, crop, .. } = &s.document().layout_sheet(&SheetId::new("lay_img")).unwrap().spec.items[0] {
        assert!((bounds_pt.width - 40.0).abs() < 1e-6 && (crop.left_pt - 10.0).abs() < 1e-6);
    }
    ok_cmd(&mut s, "layout.applyCanvasPreset", json!({ "sheet_id": "lay_img", "preset": "Slide16x9", "resize_mode": "ProportionalScale" }));
    if let LayoutItem::EmbeddedImage { bounds_pt, .. } = &s.document().layout_sheet(&SheetId::new("lay_img")).unwrap().spec.items[0] {
        assert!((bounds_pt.width - bounds_pt.height).abs() < 1e-4);
    }
}

/// Six columns with unrelated values. `Arm`, `Site` and `Status` hold two levels each.
fn column_choice_sheet(id: &str) -> DataSheet {
    let nums = |v: &[f64]| v.iter().map(|&x| Cell::number(x)).collect::<Vec<_>>();
    let words = |v: &[&str]| v.iter().map(|&x| Cell::text(x)).collect::<Vec<_>>();
    let n = 16_usize;
    let wave = |a: f64, b: f64| (0..n).map(|i| a + b * ((i * 7 + 3) % n) as f64 + ((i * i) % 5) as f64).collect::<Vec<_>>();
    let event: Vec<f64> = (0..n).map(|i| f64::from(u8::from(i % 3 != 0))).collect();
    let arm: Vec<&str> = (0..n).map(|i| if i % 2 == 0 { "ctl" } else { "drug" }).collect();
    let site: Vec<&str> = (0..n).map(|i| if (i / 2) % 2 == 0 { "north" } else { "south" }).collect();
    let status: Vec<&str> = (0..n).map(|i| if (i * 5) % 7 < 3 { "well" } else { "ill" }).collect();
    mv_sheet(
        id,
        "Column choice",
        &[],
        &[
            ("V0", None, &nums(&wave(100.0, 0.7))),
            ("V1", None, &nums(&wave(10.0, -0.4))),
            ("V2", None, &nums(&(0..n).map(|i| 20.0 + ((i * 11) % 13) as f64).collect::<Vec<_>>())),
            ("V3", None, &nums(&(0..n).map(|i| 5.0 + ((i * 3) % 11) as f64).collect::<Vec<_>>())),
            ("Event", None, &nums(&event)),
            ("Arm", Some(VariableRole::Categorical), &words(&arm)),
            ("Site", Some(VariableRole::Categorical), &words(&site)),
            ("Status", Some(VariableRole::Categorical), &words(&status)),
        ],
    )
}

/// `selected` must analyse the same columns as naming them with `columns`, on creation and on a later change.
fn assert_selection_names_columns(session: &mut Session, source: &str, kind: &str, first: &[usize], selected: &[usize], columns: &Value) {
    let mut named = json!({ "sheet_id": "named", "source_sheet_id": source, "kind": kind, "overwrite": true });
    named.as_object_mut().unwrap().extend(columns.as_object().unwrap().clone());
    ok_cmd(session, "stats.run", named);
    let run =
        |sel: &[usize]| json!({ "sheet_id": "by-selection", "source_sheet_id": source, "kind": kind, "selected_data_sets": sel, "overwrite": true });
    ok_cmd(session, "stats.run", run(selected));
    let expected = (rs(session, "named").analysis.kind.clone(), rs(session, "named").scalars.clone());
    let actual = (rs(session, "by-selection").analysis.kind.clone(), rs(session, "by-selection").scalars.clone());
    assert_eq!(actual, expected, "{kind} on `{source}` created with {selected:?}");

    ok_cmd(session, "stats.run", run(first));
    assert_ne!(rs(session, "by-selection").analysis.kind, expected.0, "{kind}: {first:?} must choose other columns");
    ok_cmd(session, "analysis.updateParams", json!({ "sheet_id": "by-selection", "selected_data_sets": selected }));
    let updated = (rs(session, "by-selection").analysis.kind.clone(), rs(session, "by-selection").scalars.clone());
    assert_eq!(updated, expected, "{kind} on `{source}` changed from {first:?} to {selected:?}");
    for id in ["named", "by-selection"] {
        ok_cmd(session, "sheet.delete", json!({ "sheet_id": id }));
    }
}

#[test]
fn a_selection_decides_which_columns_an_analysis_uses() {
    let v: [&[f64]; 4] = [
        &[101.0, 108.0, 103.0, 107.0, 105.0, 102.0],
        &[10.0, 12.0, 15.0, 11.0, 14.0, 13.0],
        &[11.5, 12.5, 16.0, 11.0, 15.5, 13.0],
        &[3.0, 9.0, 4.0, 8.0, 5.0, 6.0],
    ];
    let cols = [("V0", v[0]), ("V1", v[1]), ("V2", v[2]), ("V3", v[3])];
    let mut session = session_with(
        "Column choice",
        vec![
            column_choice_sheet("mv"),
            col_sheet("col", "Methods", &cols),
            xy_sheet("xy", "Methods XY", "Dose", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &cols),
        ],
    );
    let mut check = |source: &str, kind: &str, first: &[usize], selected: &[usize], columns: Value| {
        assert_selection_names_columns(&mut session, source, kind, first, selected, &columns);
    };
    for source in ["mv", "col", "xy"] {
        check(source, "bland_altman", &[1, 2], &[2, 3], json!({ "column_a": 2, "column_b": 3 }));
    }
    for source in ["mv", "col"] {
        check(source, "passing_bablok", &[1, 2], &[2, 3], json!({ "x_column": 2, "y_column": 3 }));
    }
    // On an XY table column 0 is X, so Y data set `i` is column `i + 1`.
    check("xy", "passing_bablok", &[1, 2], &[2, 3], json!({ "x_column": 3, "y_column": 4 }));
    check("xy", "passing_bablok", &[1, 2], &[2], json!({ "x_column": 0, "y_column": 3 }));
    check("xy", "multiple_linear", &[1], &[2], json!({ "response_column": 2 }));
    check("mv", "multiple_linear", &[1, 3], &[2, 3], json!({ "response_column": 2, "predictor_columns": [3] }));
    check("mv", "multiple_logistic", &[4, 2], &[4, 1, 3], json!({ "response_column": 4, "predictor_columns": [1, 3] }));
    check("mv", "multiple_poisson", &[4, 2], &[4, 1], json!({ "response_column": 4, "predictor_columns": [1] }));
    check("mv", "cox", &[3, 4, 2], &[3, 4, 1], json!({ "time_column": 3, "status_column": 4, "predictor_columns": [1] }));
    check("mv", "ancova", &[2, 5, 3], &[1, 5, 3], json!({ "response_column": 1, "group_column": 5, "covariate_columns": [3] }));
    check("mv", "two_way_anova", &[5, 6, 2], &[1, 6, 5], json!({ "multifactor_columns": [6, 5], "response_column": 1 }));
    check("mv", "cmh", &[5, 6, 7], &[7, 5, 6], json!({ "exposure_column": 7, "outcome_column": 5, "stratum_column": 6 }));
}

#[test]
fn a_selection_that_does_not_fit_the_analysis_is_refused() {
    let mut session = session_with("Column choice", vec![column_choice_sheet("mv")]);
    for (kind, selected) in [
        ("bland_altman", vec![1, 2, 3]),
        ("passing_bablok", vec![1]),
        ("multiple_linear", vec![2]),
        ("cox", vec![3, 4]),
        ("ancova", vec![2, 5]),
        ("two_way_anova", vec![1, 2, 5]),
        ("cmh", vec![5, 6]),
    ] {
        let err = assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "mv", "kind": kind, "selected_data_sets": selected }));
        assert!(err.message().contains("`selected_data_sets`"), "{kind}: {}", err.message());
    }
    assert!(session.document().result_sheets.is_empty());
}

#[test]
fn columns_named_beside_a_selection_keep_their_part() {
    let mut session = session_with("Column choice", vec![column_choice_sheet("mv")]);
    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "r", "source_sheet_id": "mv", "kind": "multiple_linear", "selected_data_sets": [1, 2, 3], "response_column": 2 }),
    );
    let glm_columns = |s: &Session| match &rs(s, "r").analysis.kind {
        AnalysisKind::GeneralizedLinearModel(glm) => (glm.response_column, glm.predictor_columns.clone()),
        other => panic!("expected a linear model, got {other:?}"),
    };
    assert_eq!(glm_columns(&session), (2, vec![1, 3]));

    // The dialog that changes the source lists ticked columns in table order: the response must stay the response.
    let retarget = |sel: &[usize]| json!({ "sheet_id": "r", "source_sheet_id": "mv", "selected_data_sets": sel });
    ok_cmd(&mut session, "analysis.retargetData", retarget(&[0, 1, 2]));
    assert_eq!(glm_columns(&session), (2, vec![1]));
    assert_bad_input(&mut session, "analysis.retargetData", retarget(&[0, 1]));
    assert_eq!(glm_columns(&session), (2, vec![1]));

    // A full kind object states its own columns.
    let kind = rs(&session, "r").analysis.kind.clone();
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "r", "kind": kind, "selected_data_sets": [0, 1, 2, 3] }));
    assert_eq!(glm_columns(&session), (2, vec![1]));
}

#[test]
fn stats_run_reply_names_the_multiple_comparisons_that_ran() {
    let mut s = session_with("Executed method", vec![anova_col("col-1", 0.0), sample_survival_sheet("surv")]);
    for (id, kind, requested, executed) in [
        ("welch", "one_way_anova", "TukeyHsd", "GamesHowell"),
        ("ordinary", "ordinary_one_way_anova", "TukeyHsd", "TukeyHsd"),
        ("ranks", "kruskal_wallis", "TukeyHsd", "DunnRankSum"),
    ] {
        let out = ok_cmd(&mut s, "stats.run", json!({ "sheet_id": id, "source_sheet_id": "col-1", "kind": kind, "multiplicity": "tukey" }));
        assert_eq!(out.payload["multiplicity"]["method"], requested, "{kind}: the request is still echoed");
        assert_eq!(out.payload["executed_multiplicity_method"], executed, "{kind}");
        let told = out.warnings.iter().any(|w| w.contains(executed) && w.contains(requested));
        assert_eq!(told, requested != executed, "{kind}: {:?}", out.warnings);
    }
    // Two arms have one comparison, so no multiple-comparisons method ran.
    let km = ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "km", "source_sheet_id": "surv", "kind": "survival", "multiplicity": "tukey" }));
    assert!(km.payload.get("executed_multiplicity_method").is_none(), "{}", km.payload);
}
