//! XY, Survival, and MultipleVariables layout-edit worlds, plus extended XY/MV analyses and `F7`
//! (XY `Multivariate` X=0 remap & MV multi-Y `NonlinearRegression` curve-indexed rules/contrasts).

use super::*;

/// X with one or two Y columns and analyses that take them without naming them.
pub(super) fn small_xy_world(name: &'static str, titles: &[&str]) -> World {
    let cols = titles.len();
    let mut s = table("xy", titles, 9, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [11, 12, 13, 14, 15, 16, 17, 18, 19] }));
    fill(&mut s, 9, cols, 1, |r, c, k| json!(value(r, [2, 0][c], k) + r as f64 * [0.4, 1.0][c]));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("bland", json!({ "kind": "bland_altman" })),
            ("passing", json!({ "kind": "passing_bablok" })),
            ("passing-last", json!({ "kind": "passing_bablok", "x_column": 0, "y_column": cols })),
            ("correlation", json!({ "kind": "correlation_matrix" })),
        ],
    );
    run_all(&mut s, "fit.run", &[("line", json!({ "kind": "linear" })), ("curve", json!({ "kind": "quadratic" }))]);
    graph(&mut s, "g", "xy", None);
    let mut edits = layout_edits(9, cols, &[json!({ "by": "x", "direction": "desc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Alfa", "Zulu"));
    World { name, base: s, edits }
}

/// Response, Dose (4 levels), Age, Event, Site (2 levels), Weight.
pub(super) fn variables_world() -> World {
    let rows = 32;
    let mut s = table("multiple_variables", &["Response", "Dose", "Age", "Event", "Site", "Weight"], rows, 1);
    let doses = ["Vehicle", "Lower", "Middle", "Upper"];
    let mut edits = Vec::new();
    for row in 0..rows {
        let dose = row % 4;
        let noise = |k: usize| ((row * 53 + k * 31 + row * row * 7) % 89) as f64 / 89.0;
        let cells = [
            json!(10.0 + [0.0, 4.0, 1.5, 6.0][dose] + 3.0 * noise(1)),
            json!(doses[dose]),
            json!(30.0 + 25.0 * noise(2)),
            json!(i32::from(noise(3) > 0.25)),
            json!(["North", "South"][(row / 4) % 2]),
            json!(60.0 + 20.0 * noise(4)),
        ];
        edits.extend(cells.into_iter().enumerate().map(|(col, value)| json!({ "row": row, "col": col, "value": value })));
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    let km = |extra: Value| {
        let mut out = json!({ "kind": "kaplan_meier", "mv_time_column": 0, "mv_status_column": 3, "multiplicity": "bonferroni" });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    let ancova = |extra: Value| {
        let mut out = json!({ "kind": "ancova", "response_column": 0, "group_column": 1, "covariate_columns": [2] });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "stats.run",
        &[
            ("ancova", ancova(json!({ "multiplicity": "bonferroni", "control_column": 0 }))),
            ("ancova-pairs", ancova(json!({ "multiplicity": "bonferroni", "selected_pairs": [[0, 2], [1, 3]] }))),
            (
                "factorial",
                json!({ "kind": "two_way_anova", "multifactor_columns": [1, 4], "response_column": 0, "multiplicity": "bonferroni", "control_column": 0 }),
            ),
            (
                "factorial-cells",
                json!({ "kind": "two_way_anova", "multifactor_columns": [1, 4], "response_column": 0, "multiplicity": "bonferroni",
                        "comparison_family_mode": "preselected_pairs", "preselected_pairs": [[0, 5], [3, 6]] }),
            ),
            ("km", km(json!({ "mv_group_column": 1, "control_column": 0 }))),
            ("km-pairs", km(json!({ "mv_group_column": 1, "selected_pairs": [[0, 2], [1, 3]] }))),
            ("km-composite", km(json!({ "mv_group_columns": [1, 4], "control_column": 0 }))),
            ("site-t", json!({ "kind": "unpaired_t", "mv_group_column": 4, "mv_response_column": 0 })),
            (
                "glm",
                json!({ "kind": "glm", "family": "linear", "response_column": 0, "predictor_columns": [1, 2], "reference_levels": [[1, "Vehicle"]] }),
            ),
            ("glm-default", json!({ "kind": "glm", "family": "linear", "response_column": 0, "predictor_columns": [1, 2] })),
            (
                "cox",
                json!({ "kind": "cox_ph", "time_column": 0, "status_column": 3, "predictor_columns": [1, 2], "reference_levels": [[1, "Vehicle"]] }),
            ),
            ("manova", json!({ "kind": "manova", "group_column": 1, "response_columns": [0, 2, 5] })),
            ("desc", json!({ "kind": "descriptive_stats", "selected_data_sets": [2] })),
            ("bland", json!({ "kind": "bland_altman", "column_a": 2, "column_b": 5 })),
        ],
    );
    let fit = |extra: Value| {
        let mut out = json!({ "kind": "straight_line", "mv_group_columns": [1], "mv_x_columns": [2], "mv_y_column": 0 });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "fit.run",
        &[
            (
                "curves",
                fit(
                    json!({ "parameter_contrasts": { "family": { "VsControl": { "control_dataset_index": 0 } }, "adjustment": "Holm", "prefer_profile_ci": false } }),
                ),
            ),
            ("curves-plain", fit(json!({}))),
            ("curve-constants", fit(json!({ "parameter_rules": [{ "name": "Slope", "scope": { "PerDatasetConstant": [[0, 0.1], [2, 0.4]] } }] }))),
        ],
    );
    run_all(
        &mut s,
        "stats.run",
        &[
            ("risks", json!({ "kind": "competing_risks", "time_column": 0, "status_column": 3, "group_column": 1 })),
            ("site-yuen", json!({ "kind": "yuen_t", "mv_group_column": 4, "mv_response_column": 0 })),
        ],
    );
    graph(&mut s, "g", "column", None);
    quote(&mut s, "g", "Age mean {{result:desc:2:mean}}");
    quote(&mut s, "g", "Vehicle slope {{result:curves-plain:0:Slope}}");
    quote(&mut s, "g", "Middle slope {{result:curves:2:Slope}}");
    quote(&mut s, "g", "Lower events {{result:risks:1:Primary events}}");
    quote(&mut s, "g", "South trimmed mean {{result:site-yuen:1:TrimmedMean}}");
    let mut edits = layout_edits(0, 6, &by_column(&[0, 1, 2]));
    edits.extend([1, 17, 32].map(|row| edit("table.insertRows", json!({ "sheet_id": "d", "at_row": row, "count": 1 }))));
    for order in ["alphabetical", "entry_order"] {
        edits.push(edit("table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "order": order })));
    }
    for levels in [["Upper", "Vehicle", "Middle", "Lower"], ["Lower", "Middle", "Upper", "Vehicle"]] {
        edits.push(edit("table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "levels": levels })));
    }
    edits.push(edit("table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Site", "levels": ["South", "North"] })));
    edits.push(rename("table.recodeLevels", json!({ "sheet_id": "d", "title": "Dose", "mappings": { "Vehicle": "Zulu" } }), "Vehicle", "Zulu"));
    edits.push(rename("table.recodeLevels", json!({ "sheet_id": "d", "title": "Dose", "mappings": { "Middle": "Amber" } }), "Middle", "Amber"));
    edits.extend(["Vehicle", "Middle"].map(|level| Edit {
        command: "table.excludeCells",
        params: json!({ "level": level }),
        renames: Vec::new(),
        effect: Effect::ExcludeAndRestore,
    }));
    World { name: "variables", base: s, edits }
}

pub(super) fn xy_world() -> World {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla", "Delta"], 8, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8] }));
    fill(&mut s, 8, 4, 1, |r, c, k| json!(value(r, [2, 0, 3, 1][c], k) + r as f64 * [0.4, 1.0, 0.2, 0.7][c]));
    run_all(&mut s, "fit.run", &[("line", json!({ "kind": "linear", "selected_data_sets": [1, 3] })), ("lines", json!({ "kind": "linear" }))]);
    run_all(
        &mut s,
        "stats.run",
        &[
            ("ancova", json!({ "kind": "ancova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("desc", json!({ "kind": "descriptive_stats", "selected_data_sets": [3] })),
            ("bland", json!({ "kind": "bland_altman", "column_a": 1, "column_b": 3 })),
            ("bland-xy-y2", json!({ "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 2 })),
            ("passing", json!({ "kind": "passing_bablok", "x_column": 0, "y_column": 2 })),
        ],
    );
    run_all(
        &mut s,
        "transform.run",
        &[
            ("log", json!({ "kind": "math", "y_transform": "log10" })),
            (
                "norm",
                json!({ "kind": "normalize", "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "ControlColumnMean": { "column": 3 } } }),
            ),
            ("base", json!({ "kind": "remove_baseline", "baseline_columns": [2], "operation": "difference" })),
        ],
    );
    let fixed_slope = json!([{ "name": "Slope", "scope": { "HookedConstant": quoted_scalar("line", "Slope", 1) } }]);
    run_all(
        &mut s,
        "fit.run",
        &[
            ("log-line", json!({ "source_sheet_id": "log", "kind": "linear", "selected_data_sets": [2] })),
            ("curves", json!({ "kind": "straight_line" })),
            ("quoted-slope", json!({ "kind": "straight_line", "selected_data_sets": [3], "parameter_rules": fixed_slope })),
        ],
    );
    graph(&mut s, "g", "xy", None);
    quote(&mut s, "g", "Delta slope {{result:line:3:Slope}}");
    quote(&mut s, "g", "Carla log slope {{result:log-line:2:Slope}}");
    quote(&mut s, "g", "Bravo curve slope {{result:curves:1:Slope [DS2]}}");
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "g", "series_index": 3, "result_sheet_id": "line", "data_set_index": 3 }));
    let mut edits = layout_edits(8, 4, &[json!({ "by": "x", "direction": "desc" }), json!({ "col": 2, "direction": "asc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.extend([exclude("col", 1), exclude("col", 3)]);
    World { name: "xy", base: s, edits }
}

pub(super) fn survival_world() -> World {
    let mut s = table("survival", &["Alfa", "Bravo", "Carla", "Delta"], 24, 1);
    let times: Vec<f64> = (0..24).map(|r| value(r, r % 4, 0)).collect();
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": times }));
    let events: Vec<Value> = (0..24).map(|r| json!({ "row": r, "col": r % 4, "value": i32::from(r % 5 != 4) })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": events }));
    let km = |extra: Value| {
        let mut out = json!({ "kind": "kaplan_meier", "multiplicity": "bonferroni" });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "stats.run",
        &[
            ("km", km(json!({ "control_column": 1 }))),
            ("km-pairs", km(json!({ "selected_pairs": [[0, 2], [1, 3]] }))),
            ("km-part", km(json!({ "selected_data_sets": [1, 2, 3], "control_column": 2 }))),
            ("km-two", json!({ "kind": "kaplan_meier", "selected_data_sets": [1, 3] })),
        ],
    );
    graph(&mut s, "g", "survival", None);
    let mut edits = layout_edits(5, 4, &[json!({ "by": "x", "direction": "desc" }), json!({ "by": "x", "direction": "asc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.push(exclude("col", 1));
    World { name: "survival", base: s, edits }
}

/// Extended XY analyses previously absent from the guard:
/// `FitSplineLowess`, `AreaUnderCurve`, `CurveCalculus`, and `PruneRows`.
pub(super) fn extended_xy_world() -> World {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla", "Delta"], 10, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] }));
    fill(&mut s, 10, 4, 1, |r, c, _| {
        let x = (r + 1) as f64;
        json!(3.0 + [0.4, 1.1, 0.7, 1.5][c] * x + 0.08 * x * x + value(r, c, 0) * 0.05)
    });
    run_all(
        &mut s,
        "transform.run",
        &[
            ("spline", json!({ "kind": "cubic_spline", "selected_data_sets": [1, 3] })),
            ("auc", json!({ "kind": "auc", "selected_data_sets": [1, 3] })),
            ("deriv", json!({ "kind": "curve_calculus", "operation": "first_derivative", "selected_data_sets": [1, 3] })),
            ("prune", json!({ "kind": "prune_rows", "every_k_rows": 2, "selected_data_sets": [1, 3] })),
        ],
    );
    // PruneRows depends on row order by definition, so fuzz column inserts/copies/renames here
    // (row sorts on XY AUC/spline/calculus are checked in `extended_xy_row_order_invariance`).
    let mut edits = Vec::new();
    edits.extend((0..=4).map(|col| edit("table.insertColumn", json!({ "sheet_id": "d", "at_col": col, "title": "New" }))));
    edits.extend((0..4).map(copied_column));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    World { name: "extended_xy", base: s, edits }
}

/// Binary-Y XY table exercising `SimpleLogisticRegression`.
pub(super) fn simple_logistic_world() -> World {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla"], 12, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] }));
    let cols_y = [[0, 0, 0, 0, 0, 1, 0, 1, 1, 1, 1, 1], [0, 0, 0, 1, 0, 0, 1, 1, 1, 1, 1, 1], [0, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1]];
    fill(&mut s, 12, 3, 1, |r, c, _| json!(cols_y[c][r]));
    run_all(&mut s, "stats.run", &[("slog", json!({ "kind": "simple_logistic", "selected_data_sets": [1] }))]);
    let mut edits = layout_edits(12, 3, &[json!({ "by": "x", "direction": "desc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    World { name: "simple_logistic", base: s, edits }
}

/// Extended MV table exercising `CochranMantelHaenszel`, `Multivariate` (`Pca`, `Clustering`,
/// `MultipleImputation`, `CorrelationMatrix`), and `RandomSample` (`stratify_column`).
pub(super) fn extended_mv_world() -> World {
    let rows = 16;
    let mut s = table("multiple_variables", &["Exposure", "Outcome", "Stratum", "Count", "MetricA", "MetricB", "MetricC"], rows, 1);
    let mut cells = Vec::new();
    for r in 0..rows {
        let exp = if (r / 4) % 2 == 0 { "E1" } else { "E2" };
        let out = if (r / 2) % 2 == 0 { "O1" } else { "O2" };
        let strat = if r < 8 { "S1" } else { "S2" };
        let cnt = 6.0 + ((r * 7 + 3) % 11) as f64;
        let a = 10.0 + (r as f64) * 1.3 + value(r, 0, 0) * 0.2;
        let b = 25.0 - (r as f64) * 0.7 + value(r, 1, 0) * 0.3;
        let c = 5.0 + ((r % 5) as f64) * 2.1 + value(r, 2, 0) * 0.25;
        let row_vals = [
            json!(exp),
            json!(out),
            json!(strat),
            json!(cnt),
            json!(a),
            // One missing cell in MetricB so MultipleImputation genuinely imputes.
            if r == 5 { Value::Null } else { json!(b) },
            json!(c),
        ];
        cells.extend(row_vals.into_iter().enumerate().map(|(col, v)| json!({ "row": r, "col": col, "value": v })));
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": cells }));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("cmh", json!({ "kind": "cmh", "exposure_column": 0, "outcome_column": 1, "stratum_column": 2, "count_column": 3 })),
            ("pca", json!({ "kind": "pca", "selected_data_sets": [4, 5, 6] })),
            ("cluster", json!({ "kind": "kmeans", "selected_data_sets": [4, 6], "k_clusters": 2 })),
            ("mi", json!({ "kind": "multiple_imputation", "selected_data_sets": [4, 5, 6] })),
            ("corr", json!({ "kind": "correlation_matrix", "selected_data_sets": [4, 6] })),
        ],
    );
    run_all(
        &mut s,
        "transform.run",
        &[("sample", json!({ "kind": "random_sample", "seed": 11, "sample_size": 8, "stratify_column": 2, "selected_data_sets": [2, 4, 6] }))],
    );
    // Column inserts, copies, renames, and categorical recodes keep all selected variables and strata aligned.
    let mut edits = Vec::new();
    edits.extend((0..=7).map(|col| edit("table.insertColumn", json!({ "sheet_id": "d", "at_col": col, "title": "New" }))));
    edits.push(copied_column(4));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "MetricA", "Zulu"));
    edits.push(rename("table.recodeLevels", json!({ "sheet_id": "d", "title": "Exposure", "mappings": { "E1": "Arm1" } }), "E1", "Arm1"));
    World { name: "extended_mv", base: s, edits }
}

/// XY table with hooked `TransformAnalysisSpec::Simulate` (`hooked_means`) and
/// `NonlinearFitSpec::plot_distribution` (`parameter_hooks`) referencing `desc` mean of `"Carla"`.
pub(super) fn hooked_simulate_and_distribution_world() -> World {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla", "Delta"], 8, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8] }));
    fill(&mut s, 8, 4, 1, |r, c, _| json!(value(r, [2, 0, 4, 1][c], 0)));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats", "selected_data_sets": [2] }));

    let carla_hook = HookSource::ResultScalar { result_sheet_id: SheetId::new("desc"), parameter_key: String::from("Mean"), data_set_index: Some(2) };

    // 1. TransformAnalysisSpec::Simulate with SimulationMode::Column hooked_means.
    let sim_spec = AnalysisSpec::new(
        "sim-hooked",
        "d",
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 42,
            row_count: 6,
            replicates: 1,
            x_min: 0.0,
            x_max: 5.0,
            equation_id: String::from("straight_line"),
            parameters: Vec::new(),
            noise: SimulationNoise::None,
            simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
                column_means: vec![0.0],
                hooked_means: vec![Some(carla_hook.clone())],
                within_sd: 1.0,
                random_effect_sd: None,
                outlier_fraction: 0.0,
                outlier_shift_sd: 0.0,
            })),
        }),
    )
    .unwrap();
    run_spec(&mut s, sim_spec);

    // 2. NonlinearFitSpec with plot_distribution.parameter_hooks referencing Carla's mean.
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.plot_distribution = Some(TheoreticalDistributionSpec {
        family: TheoreticalDistributionFamily::Normal,
        parameters: vec![0.0, 2.0],
        parameter_hooks: vec![Some(carla_hook), None],
        cumulative: false,
        tail_shade: DistributionTailShade::None,
    });
    let dist_spec = AnalysisSpec::new("dist-hooked", "d", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    run_spec(&mut s, dist_spec);

    let mut edits = layout_edits(8, 4, &by_column(&[0, 2]));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Carla", "Zulu"));
    World { name: "hooked_sim_dist", base: s, edits }
}

// ---------------------------------------------------------------------------
// Original 5 XY / Survival / MV guard tests (MUST stay green on base commit)
// ---------------------------------------------------------------------------

#[test]
fn layout_edits_keep_what_a_small_xy_table_compares() {
    guard(&small_xy_world("one Y", &["Alfa"]), &[]);
}

#[test]
fn layout_edits_keep_what_a_two_y_table_compares() {
    guard(&small_xy_world("two Y", &["Alfa", "Bravo"]), &[]);
}

#[test]
fn layout_edits_keep_what_a_variables_table_compares() {
    guard(&variables_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_xy_table_compares() {
    guard(&xy_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_survival_table_compares() {
    guard(&survival_world(), &[]);
}

// ---------------------------------------------------------------------------
// Expanded XY / MV guard tests + F7 red-first guard
// ---------------------------------------------------------------------------

#[test]
fn layout_edits_keep_what_extended_xy_and_mv_analyses_compare() {
    guard(&extended_xy_world(), &[]);
    guard(&simple_logistic_world(), &[]);
    guard(&extended_mv_world(), &[]);
    guard(&hooked_simulate_and_distribution_world(), &[]);
}

/// F7: (a) On `XyTable`, `Multivariate` analyses (`PCA`, `CorrelationMatrix`, `Clustering`,
/// `MultipleImputation`) index `0 = X, 1 = Y0, ...` and must keep `0` on `X` while shifting Y
/// columns by `+1` on `table.insertColumn(0)`;
/// (b) On `MultipleVariables`, `NonlinearRegression` with `mv_y_columns` and empty
/// `mv_group_columns` numbers curves `0..M` and must keep `VsControl::control_dataset_index` and
/// `PerDatasetConstant` curve-indexed rather than shifting them as table columns.
#[test]
fn f7_xy_multivariate_and_mv_multi_y_nonlinear_remap_correctly_on_column_insert() {
    // (a) XY Multivariate (PCA & CorrelationMatrix) with explicit selected_data_sets = [0 (X), 2 (Bravo)].
    let mut s_xy = table("xy", &["Alfa", "Bravo", "Carla"], 10, 1);
    ok_cmd(&mut s_xy, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] }));
    fill(&mut s_xy, 10, 3, 1, |r, c, _| {
        let x = (r + 1) as f64;
        json!(5.0 + [0.3, 2.2, -1.4][c] * x + value(r, c, 0) * 0.2)
    });
    run_all(
        &mut s_xy,
        "stats.run",
        &[
            ("xy-pca", json!({ "kind": "pca", "selected_data_sets": [0, 2] })),
            ("xy-corr", json!({ "kind": "correlation_matrix", "selected_data_sets": [0, 2] })),
        ],
    );
    let pca_before = result_facts(s_xy.document(), rs(&s_xy, "xy-pca"));
    let corr_before = result_facts(s_xy.document(), rs(&s_xy, "xy-corr"));

    // Insert a leading Y column at 0 and populate it with unrelated values.
    ok_cmd(&mut s_xy, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "InsertedY" }));
    let fill_ins: Vec<Value> = (0..10).map(|r| json!({ "row": r, "col": 0, "value": 500.0 - 37.0 * ((r * 3) % 7) as f64 })).collect();
    ok_cmd(&mut s_xy, "table.setCells", json!({ "sheet_id": "d", "edits": fill_ins }));

    assert_eq!(
        rs(&s_xy, "xy-pca").analysis.selected_data_sets,
        vec![0, 3],
        "F7(a): XY PCA selected_data_sets [0 (X), 2 (Bravo)] must remap to [0 (X), 3 (Bravo)]"
    );
    assert_eq!(
        rs(&s_xy, "xy-corr").analysis.selected_data_sets,
        vec![0, 3],
        "F7(a): XY CorrelationMatrix selected_data_sets [0 (X), 2 (Bravo)] must remap to [0 (X), 3 (Bravo)]"
    );
    assert_eq!(difference(&pca_before, &result_facts(s_xy.document(), rs(&s_xy, "xy-pca"))), None, "F7(a): XY PCA values drifted");
    assert_eq!(difference(&corr_before, &result_facts(s_xy.document(), rs(&s_xy, "xy-corr"))), None, "F7(a): XY CorrelationMatrix values drifted");

    // (b) MV NonlinearRegression with mv_y_columns = [1, 2] (empty mv_group_columns),
    // VsControl = 0 (Y_Ctrl) and PerDatasetConstant on curve 0.
    let mut s_mv = table("multiple_variables", &["Dose", "Y_Ctrl", "Y_Drug"], 8, 1);
    let mut mv_edits = Vec::new();
    for r in 0..8 {
        let x = (r + 1) as f64;
        mv_edits.push(json!({ "row": r, "col": 0, "value": x }));
        mv_edits.push(json!({ "row": r, "col": 1, "value": 2.0 + 1.5 * x + (r % 2) as f64 * 0.05 }));
        mv_edits.push(json!({ "row": r, "col": 2, "value": 4.0 + 3.8 * x + (r % 3) as f64 * 0.04 }));
    }
    ok_cmd(&mut s_mv, "table.setCells", json!({ "sheet_id": "d", "edits": mv_edits }));
    ok_cmd(
        &mut s_mv,
        "fit.run",
        json!({
            "sheet_id": "mv-multi-y",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "mv_x_columns": [0],
            "mv_y_columns": [1, 2],
            "parameter_rules": [{ "name": "YIntercept", "scope": { "PerDatasetConstant": [[0, 2.0]] } }],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let slope0_before = rs(&s_mv, "mv-multi-y").lookup_scalar("Slope", Some(0)).unwrap();
    let slope1_before = rs(&s_mv, "mv-multi-y").lookup_scalar("Slope", Some(1)).unwrap();

    ok_cmd(&mut s_mv, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));

    let after = rs(&s_mv, "mv-multi-y");
    assert_eq!(after.status, ResultStatus::UpToDate);
    match &after.analysis.kind {
        AnalysisKind::NonlinearRegression(nl) => {
            assert_eq!(nl.mv_x_columns, vec![1]);
            assert_eq!(nl.mv_y_columns, vec![2, 3]);
            assert_eq!(
                nl.parameter_contrasts.as_ref().map(|c| &c.family),
                Some(&CurveContrastFamily::VsControl { control_dataset_index: 0 }),
                "F7(b): mv_y_columns VsControl must stay curve-indexed at 0 (not shifted to 1)"
            );
            assert_eq!(
                nl.parameter_rules[0].scope,
                ParameterScope::PerDatasetConstant(vec![(0, 2.0)]),
                "F7(b): mv_y_columns PerDatasetConstant must stay curve-indexed at 0"
            );
        }
        other => panic!("expected NonlinearRegression, got {other:?}"),
    }
    let slope0_after = after.lookup_scalar("Slope", Some(0)).unwrap();
    let slope1_after = after.lookup_scalar("Slope", Some(1)).unwrap();
    assert!(close(slope0_before, slope0_after), "F7(b): Y_Ctrl slope changed {slope0_before} -> {slope0_after}");
    assert!(close(slope1_before, slope1_after), "F7(b): Y_Drug slope changed {slope1_before} -> {slope1_after}");
}

/// F7b (Decision #3): `XY -> MultipleVariables` conversion preserves `Pca { pcr_outcome_column }`
/// and `Multivariate` `selected_data_sets` in `0 = X, 1 = Y0, ...` space (matching
/// `stats-multivariate/extract.rs:128-140`), so `Some(0)` stays `Some(0)` (X) and `Some(1)` stays
/// `Some(1)` (Y0).
#[test]
fn f7b_xy_to_mv_pca_pcr_outcome_preserves_x_is_zero_space() {
    let mut s = table("xy", &["Alfa", "Bravo"], 6, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut s, 6, 2, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64));
    let mut doc = s.document().clone();
    for (id, pcr_col, sel) in [("res-pca-x", Some(0), vec![1, 2]), ("res-pca-y0", Some(1), vec![0, 2])] {
        let mut spec = AnalysisSpec::new(
            id,
            "d",
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: pcr_col,
                retention_rule: Default::default(),
                emit_extra_matrices: false,
            }),
        )
        .unwrap();
        spec.selected_data_sets = sel;
        doc.add_result_sheet(ResultSheet::new(spec).unwrap()).unwrap();
    }
    let mut s = Session::from_document(doc);
    ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "MultipleVariables", "allow_lossy": true }));
    assert!(
        matches!(rs(&s, "res-pca-x").analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: Some(0), .. })),
        "F7b: XY -> MV conversion must keep PCA pcr_outcome_column Some(0) on X, got {:?}",
        rs(&s, "res-pca-x").analysis.kind
    );
    assert_eq!(rs(&s, "res-pca-x").analysis.selected_data_sets, vec![1, 2]);
    assert!(
        matches!(rs(&s, "res-pca-y0").analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: Some(1), .. })),
        "F7b: XY -> MV conversion must keep PCA pcr_outcome_column Some(1) on Y0, got {:?}",
        rs(&s, "res-pca-y0").analysis.kind
    );
    assert_eq!(rs(&s, "res-pca-y0").analysis.selected_data_sets, vec![0, 2]);
}

/// F59: MV `GeneralizedLinearModel` (linear & logistic binary text outcome) and
/// `CoxProportionalHazards` must preserve their default `EntryOrder` categorical reference level
/// (`Control`) and binary `0/1` outcome polarity (`No -> 0, Yes -> 1`) across single-row exclusion
/// (`table.excludeCells` on row 0), `table.deleteRows([0])`, and `table.insertRows(0)`.
#[test]
fn f59_mv_glm_logistic_and_cox_preserve_reference_level_and_polarity_across_row_edits() {
    let find_term_beta = |s: &Session, sheet_id: &str, needle: &str| -> f64 {
        let res = rs(s, sheet_id);
        for tab in &res.tabs {
            for (r, lbl) in tab.row_labels.iter().enumerate() {
                if lbl.contains(needle)
                    && let Some(val) = tab.rows.get(r).and_then(|row| {
                        row.iter().find_map(|c| match c {
                            ResultCell::Number { value, .. } if value.is_finite() => Some(*value),
                            _ => None,
                        })
                    })
                {
                    return val;
                }
            }
        }
        panic!(
            "could not find finite coefficient matching `{needle}` in `{sheet_id}` tabs: {:?}",
            res.tabs.iter().map(|t| &t.row_labels).collect::<Vec<_>>()
        );
    };

    // (a) Linear GLM default reference level (`Control` vs `Drug`, Drug - Control ~ +20).
    let mk_lin = || {
        let mut s = table("multiple_variables", &["Treatment", "Y"], 8, 1);
        let rows = [
            ("Control", 10.0),
            ("Drug", 30.0),
            ("Control", 11.0),
            ("Drug", 31.5),
            ("Control", 9.5),
            ("Drug", 29.5),
            ("Control", 10.5),
            ("Drug", 31.0),
        ];
        let mut edits = Vec::new();
        for (r, (tr, y)) in rows.into_iter().enumerate() {
            edits.push(json!({ "row": r, "col": 0, "value": tr }));
            edits.push(json!({ "row": r, "col": 1, "value": y }));
        }
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
        ok_cmd(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "glm", "source_sheet_id": "d", "kind": "glm", "family": "linear", "response_column": 1, "predictor_columns": [0] }),
        );
        assert!(find_term_beta(&s, "glm", "Drug") > 10.0);
        s
    };

    let mut s_excl = mk_lin();
    ok_cmd(&mut s_excl, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }], "excluded": true }));
    assert!(
        find_term_beta(&s_excl, "glm", "Drug") > 10.0,
        "F59(a1): excluding row 0 of `Treatment` must keep `Control` as GLM reference (Drug vs Control > +10)"
    );

    let mut s_del = mk_lin();
    ok_cmd(&mut s_del, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    assert!(find_term_beta(&s_del, "glm", "Drug") > 10.0, "F59(a2): deleting row 0 must keep `Control` as GLM reference (Drug vs Control > +10)");

    let mut s_ins = mk_lin();
    ok_cmd(&mut s_ins, "table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 }));
    ok_cmd(
        &mut s_ins,
        "table.setCells",
        json!({ "sheet_id": "d", "edits": [{ "row": 0, "col": 0, "value": "Drug" }, { "row": 0, "col": 1, "value": 32.0 }] }),
    );
    assert!(
        find_term_beta(&s_ins, "glm", "Drug") > 10.0,
        "F59(a3): inserting a `Drug` row at row 0 must keep `Control` as GLM reference (Drug vs Control > +10)"
    );

    // (b) Logistic GLM binary text outcome (`No -> 0, Yes -> 1`; higher X predicts `Yes`, so beta_X > 0).
    let mk_log = || {
        let mut s = table("multiple_variables", &["Outcome", "X"], 10, 1);
        let rows = [
            ("No", 1.0),
            ("Yes", 10.0),
            ("No", 2.0),
            ("Yes", 11.0),
            ("No", 3.0),
            ("Yes", 9.0),
            ("No", 4.0),
            ("Yes", 12.0),
            ("No", 5.0),
            ("Yes", 8.0),
        ];
        let mut edits = Vec::new();
        for (r, (o, x)) in rows.into_iter().enumerate() {
            edits.push(json!({ "row": r, "col": 0, "value": o }));
            edits.push(json!({ "row": r, "col": 1, "value": x }));
        }
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
        ok_cmd(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "log", "source_sheet_id": "d", "kind": "logistic_glm", "response_column": 0, "predictor_columns": [1] }),
        );
        assert!(find_term_beta(&s, "log", "X") > 0.0);
        s
    };

    let mut sl_excl = mk_log();
    ok_cmd(&mut sl_excl, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }], "excluded": true }));
    assert!(find_term_beta(&sl_excl, "log", "X") > 0.0, "F59(b1): excluding row 0 must not invert logistic binary text outcome 0/1 polarity");

    let mut sl_del = mk_log();
    ok_cmd(&mut sl_del, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    assert!(find_term_beta(&sl_del, "log", "X") > 0.0, "F59(b2): deleting row 0 must not invert logistic binary text outcome 0/1 polarity");

    // (c) CoxPH default reference level (`Control` vs `Drug`, Drug shorter survival -> positive beta).
    let mut sc = table("multiple_variables", &["Time", "Status", "Treatment"], 10, 1);
    let c_rows = [
        (20.0, 1.0, "Control"),
        (2.0, 1.0, "Drug"),
        (22.0, 1.0, "Control"),
        (3.0, 1.0, "Drug"),
        (25.0, 0.0, "Control"),
        (4.0, 1.0, "Drug"),
        (28.0, 1.0, "Control"),
        (5.0, 1.0, "Drug"),
        (30.0, 1.0, "Control"),
        (6.0, 0.0, "Drug"),
    ];
    let mut c_edits = Vec::new();
    for (r, (t, st, tr)) in c_rows.into_iter().enumerate() {
        c_edits.push(json!({ "row": r, "col": 0, "value": t }));
        c_edits.push(json!({ "row": r, "col": 1, "value": st }));
        c_edits.push(json!({ "row": r, "col": 2, "value": tr }));
    }
    ok_cmd(&mut sc, "table.setCells", json!({ "sheet_id": "d", "edits": c_edits }));
    ok_cmd(
        &mut sc,
        "stats.run",
        json!({ "sheet_id": "cox", "source_sheet_id": "d", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
    );
    assert!(find_term_beta(&sc, "cox", "Drug") > 0.0);
    ok_cmd(&mut sc, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 2 }], "excluded": true }));
    assert!(find_term_beta(&sc, "cox", "Drug") > 0.0, "F59(c): excluding row 0 must keep `Control` as CoxPH reference");
}

/// F64: `table.convertArchetype(MultipleVariables -> Xy)` must preserve curve-indexed
/// `GraphAnnotation::ModelEquation` indices (`0 = Alfa`, `1 = Bravo`) instead of shifting `1 -> 0`
/// and dropping `0` (`MovedToX`).
#[test]
fn f64_convert_archetype_mv_to_xy_preserves_curve_indexed_model_equations() {
    let mut s = table("multiple_variables", &["Dose", "Alfa", "Bravo"], 6, 1);
    let mut edits = Vec::new();
    for r in 0..6 {
        let x = (r + 1) as f64;
        edits.push(json!({ "row": r, "col": 0, "value": x }));
        edits.push(json!({ "row": r, "col": 1, "value": 2.0 + 3.0 * x }));
        edits.push(json!({ "row": r, "col": 2, "value": 5.0 + 8.0 * x }));
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    ok_cmd(
        &mut s,
        "fit.run",
        json!({ "sheet_id": "fit", "source_sheet_id": "d", "kind": "straight_line", "mv_x_columns": [0], "mv_y_columns": [1, 2] }),
    );
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "multiple_variables" }));
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        for idx in [0, 1] {
            gs.spec.annotations.push(GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("fit"),
                data_set_index: idx,
                mode: EquationDisplayMode::Substituted,
                bounds_pt: RectPt::new(10.0, 10.0 + idx as f64 * 28.0, 120.0, 24.0),
                font_size_pt: 9.0,
                bordered: false,
            });
        }
        s = Session::from_document(doc);
    }

    ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "d", "target_kind": "Xy", "allow_lossy": true }));
    let eq_indices: Vec<usize> = s
        .document()
        .graph_sheet(&SheetId::new("g"))
        .unwrap()
        .spec
        .annotations
        .iter()
        .filter_map(|a| match a {
            GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } if result_sheet_id.as_str() == "fit" => Some(*data_set_index),
            _ => None,
        })
        .collect();
    assert_eq!(
        eq_indices,
        vec![0, 1],
        "F64: MV -> Xy conversion must preserve curve-indexed ModelEquations [0 (Alfa), 1 (Bravo)], got {eq_indices:?}"
    );
}

/// F66: `table.importCsv` (`mode: "insert_rows"`) and `table.pasteLink` (`mode: "insert_rows"`)
/// must pin MV `EntryOrder` categorical levels (`Control` before `Drug`), AND `table.reverseRows`
/// must also pin text-only MV columns whose role is not `Categorical`.
#[test]
fn f66_import_csv_paste_link_insert_rows_and_reverse_rows_pin_mv_entry_order() {
    let mk_mv = || {
        let mut s = table("multiple_variables", &["Treatment", "Y"], 4, 1);
        let rows = [("Control", 10.0), ("Drug", 20.0), ("Control", 12.0), ("Drug", 22.0)];
        let mut edits = Vec::new();
        for (r, (tr, y)) in rows.into_iter().enumerate() {
            edits.push(json!({ "row": r, "col": 0, "value": tr }));
            edits.push(json!({ "row": r, "col": 1, "value": y }));
        }
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
        s
    };
    let levels_of = |s: &Session, col: usize| -> Vec<String> {
        let TableArchetype::MultipleVariables(mv) = &ds(s, "d").archetype else { panic!("expected MV") };
        mv.variables[col].ordered_levels().into_iter().map(|l| l.level).collect()
    };

    // (a) table.importCsv (mode: "insert_rows", start_row: 0) inserting `"Drug,25"` must keep ["Control", "Drug"].
    let mut s_csv = mk_mv();
    ok_cmd(
        &mut s_csv,
        "table.importCsv",
        json!({ "sheet_id": "d", "replace": false, "has_header": false, "mode": "insert_rows", "start_row": 0, "csv": "Drug,25\n" }),
    );
    assert_eq!(levels_of(&s_csv, 0), vec!["Control", "Drug"], "F66(a): importCsv insert_rows(0) flipped MV EntryOrder");

    // (b) table.pasteLink (mode: "insert_rows", start_row: 0) inserting `"Drug"` row must keep ["Control", "Drug"].
    let mut s_link = mk_mv();
    ok_cmd(&mut s_link, "sheet.createData", json!({ "sheet_id": "src", "kind": "multiple_variables", "cols": 2, "rows": 1 }));
    ok_cmd(
        &mut s_link,
        "table.setCells",
        json!({ "sheet_id": "src", "edits": [{ "row": 0, "col": 0, "value": "Drug" }, { "row": 0, "col": 1, "value": 25.0 }] }),
    );
    ok_cmd(&mut s_link, "table.pasteLink", json!({ "target_sheet_id": "d", "source_sheet_id": "src", "mode": "insert_rows", "start_row": 0 }));
    assert_eq!(levels_of(&s_link, 0), vec!["Control", "Drug"], "F66(b): pasteLink insert_rows(0) flipped MV EntryOrder");

    // (c) table.reverseRows on a text-only MV column whose role is `Label` (not `Categorical`) must pin EntryOrder.
    let mut s_txt = table("multiple_variables", &["Tag", "Y"], 3, 1);
    ok_cmd(
        &mut s_txt,
        "table.setCells",
        json!({
            "sheet_id": "d",
            "edits": [
                { "row": 0, "col": 0, "value": "First" }, { "row": 0, "col": 1, "value": 1.0 },
                { "row": 1, "col": 0, "value": "Second" }, { "row": 1, "col": 1, "value": 2.0 },
                { "row": 2, "col": 0, "value": "Third" }, { "row": 2, "col": 1, "value": 3.0 }
            ]
        }),
    );
    {
        let mut doc = s_txt.document().clone();
        if let TableArchetype::MultipleVariables(mv) = &mut doc.data_sheet_mut(&SheetId::new("d")).unwrap().archetype {
            mv.variables[0].lock_role(curvebook_doc::VariableRole::Label);
        }
        s_txt = Session::from_document(doc);
    }
    ok_cmd(&mut s_txt, "table.reverseRows", json!({ "sheet_id": "d" }));
    assert_eq!(
        levels_of(&s_txt, 0),
        vec!["First", "Second", "Third"],
        "F66(c): table.reverseRows must pin text-only MV column EntryOrder (even when role is Label)"
    );
}

/// F59d (Decision #5): MV `TwoGroupComparison` (one-tailed `Greater` + mean difference),
/// `CochranMantelHaenszel` (common OR), and Logistic `GLM` (text binary outcome) pin their initial
/// `[lvl_0, lvl_1]` polarity in `AnalysisSpec::level_numbering` across explicit level reversal,
/// `FrequencyDescending` + exclusion frequency flips, and `Alphabetical` + `recodeLevels` renames
/// (`Alpha -> Zeta`), and fail naming BOTH column title and missing pinned level when a pinned
/// level is completely excluded.
#[test]
fn f59d_mv_two_group_cmh_and_logistic_glm_pin_polarity_across_reorders_recodes_and_exclusions() {
    let find_beta = |s: &Session, sheet_id: &str, needle: &str| -> f64 {
        for tab in &rs(s, sheet_id).tabs {
            for (r, lbl) in tab.row_labels.iter().enumerate() {
                if lbl.contains(needle)
                    && let Some(v) = tab.rows.get(r).and_then(|row| {
                        row.iter().find_map(|c| match c {
                            ResultCell::Number { value, .. } if value.is_finite() => Some(*value),
                            _ => None,
                        })
                    })
                {
                    return v;
                }
            }
        }
        panic!("missing finite beta `{needle}` in `{sheet_id}`");
    };
    let tg_metrics = |s: &Session| -> (f64, f64, f64, String, String) {
        let res = rs(s, "tg");
        assert_eq!(res.status, ResultStatus::UpToDate, "tg must be UpToDate");
        let cmp = &res.pairwise_comparisons[0];
        (
            cmp.estimate_diff.unwrap(),
            res.lookup_scalar("t", None).unwrap(),
            res.lookup_scalar("PValue", None).unwrap(),
            cmp.label_a.clone(),
            cmp.label_b.clone(),
        )
    };
    let cmh_or = |s: &Session| -> f64 {
        let res = rs(s, "cmh");
        assert_eq!(res.status, ResultStatus::UpToDate, "cmh must be UpToDate");
        res.lookup_scalar("Common OR (Mantel-Haenszel)", None).unwrap()
    };

    // Build a 16-row MV table supporting all three analyses without separation or zero CMH cells:
    // - Col 0 `Arm` (`Alpha` n=9 vs `Beta` n=7; `Alpha` mean ~ 33 > `Beta` mean ~ 13 -> Greater P << 0.01)
    // - Col 1 `Y` (continuous response for `tg`)
    // - Col 2 `Outcome` (`No` n=9 vs `Yes` n=7; CMH S1 (3,1,1,3) & S2 (4,1,1,2) -> OR_MH > 1)
    // - Col 3 `Stratum` (`S1`, `S2` for `cmh`)
    // - Col 4 `Score` (overlapping predictor where higher Score -> `Yes`, so logistic beta > 0)
    // Excluding 3 `(Alpha, No)` rows (0, 2, 8) flips FrequencyDescending on BOTH `Arm` (6 < 7)
    // and `Outcome` (6 < 7) while keeping every CMH cell >= 1 and logistic non-separated!
    let data = [
        ("Alpha", 30.0, "No", "S1", 2.0),
        ("Beta", 10.0, "No", "S1", 3.0),
        ("Alpha", 31.5, "No", "S1", 1.5),
        ("Beta", 11.0, "Yes", "S1", 14.0),
        ("Alpha", 32.0, "No", "S1", 4.0),
        ("Beta", 9.5, "Yes", "S1", 16.0),
        ("Alpha", 29.5, "Yes", "S1", 5.0),
        ("Beta", 12.0, "Yes", "S1", 18.0),
        ("Alpha", 33.0, "No", "S2", 2.5),
        ("Beta", 10.5, "No", "S2", 11.0),
        ("Alpha", 34.0, "No", "S2", 3.5),
        ("Alpha", 31.0, "Yes", "S2", 15.0),
        ("Alpha", 32.5, "No", "S2", 4.5),
        ("Beta", 11.5, "Yes", "S2", 17.0),
        ("Alpha", 33.5, "No", "S2", 1.0),
        ("Beta", 12.5, "Yes", "S2", 19.0),
    ];
    let mk = || {
        let mut s = table("multiple_variables", &["Arm", "Y", "Outcome", "Stratum", "Score"], data.len(), 1);
        let edits: Vec<Value> = data
            .iter()
            .enumerate()
            .flat_map(|(r, &(arm, y, out, st, score))| {
                [
                    json!({ "row": r, "col": 0, "value": arm }),
                    json!({ "row": r, "col": 1, "value": y }),
                    json!({ "row": r, "col": 2, "value": out }),
                    json!({ "row": r, "col": 3, "value": st }),
                    json!({ "row": r, "col": 4, "value": score }),
                ]
            })
            .collect();
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
        run_all(
            &mut s,
            "stats.run",
            &[
                ("tg", json!({ "kind": "unpaired_t", "mv_group_column": 0, "mv_response_column": 1, "two_tailed": false, "alternative": "Greater" })),
                ("cmh", json!({ "kind": "cmh", "exposure_column": 0, "outcome_column": 2, "stratum_column": 3 })),
                ("log", json!({ "kind": "logistic_glm", "response_column": 2, "predictor_columns": [4] })),
            ],
        );
        s
    };

    let s0 = mk();
    let (diff0, t0, p0, la0, lb0) = tg_metrics(&s0);
    let or0 = cmh_or(&s0);
    let beta0 = find_beta(&s0, "log", "Score");
    assert!(diff0 > 15.0 && p0 < 0.01 && la0 == "Alpha" && lb0 == "Beta");
    assert!(or0 > 1.0 && beta0 > 0.0);

    // (a) Reversing explicit categorical order on `Arm` & `Outcome` preserves exact sign, one-tailed P, OR_MH, and logistic beta.
    let mut sa = mk();
    ok_cmd(&mut sa, "table.setCategoricalOrder", json!({ "sheet_id": "d", "col": 0, "levels": ["Beta", "Alpha"] }));
    ok_cmd(&mut sa, "table.setCategoricalOrder", json!({ "sheet_id": "d", "col": 2, "levels": ["Yes", "No"] }));
    let (da, ta, pa, la, lb) = tg_metrics(&sa);
    assert!(close(da, diff0) && close(ta, t0) && close(pa, p0) && la == "Alpha" && lb == "Beta", "F59d(a) tg drifted: {da} {ta} {pa} ({la} vs {lb})");
    assert!(close(cmh_or(&sa), or0), "F59d(a) CMH OR flipped: {} vs {or0}", cmh_or(&sa));
    assert!(close(find_beta(&sa, "log", "Score"), beta0), "F59d(a) Logistic beta flipped: {} vs {beta0}", find_beta(&sa, "log", "Score"));

    // (b) FrequencyDescending + excluding 3 `(Alpha, No)` rows (flipping frequency leader Alpha/No -> Beta/Yes) keeps polarity unflipped!
    let mut sb = mk();
    ok_cmd(&mut sb, "table.setCategoricalOrder", json!({ "sheet_id": "d", "col": 0, "order": "frequency_descending" }));
    ok_cmd(&mut sb, "table.setCategoricalOrder", json!({ "sheet_id": "d", "col": 2, "order": "frequency_descending" }));
    let excl3: Vec<Value> = [0, 2, 8].into_iter().flat_map(|r| [json!({ "row": r, "col": 0 }), json!({ "row": r, "col": 2 })]).collect();
    ok_cmd(&mut sb, "table.excludeCells", json!({ "sheet_id": "d", "cells": excl3, "excluded": true }));
    let (db, tb, pb, lab, lbb) = tg_metrics(&sb);
    assert!(db > 15.0 && tb > 0.0 && pb < 0.01 && lab == "Alpha" && lbb == "Beta", "F59d(b) tg flipped under FrequencyDescending: {db} {pb}");
    assert!(cmh_or(&sb) > 1.0, "F59d(b) CMH OR inverted under FrequencyDescending: {}", cmh_or(&sb));
    assert!(find_beta(&sb, "log", "Score") > 0.0, "F59d(b) Logistic beta inverted under FrequencyDescending: {}", find_beta(&sb, "log", "Score"));

    // (c) Alphabetical + recodeLevels (`Alpha -> Zeta` and `No -> Zero`) preserves exact sign/P/OR/beta and updates labels cleanly!
    let mut sc = mk();
    ok_cmd(&mut sc, "table.setCategoricalOrder", json!({ "sheet_id": "d", "col": 0, "order": "alphabetical" }));
    ok_cmd(&mut sc, "table.setCategoricalOrder", json!({ "sheet_id": "d", "col": 2, "order": "alphabetical" }));
    ok_cmd(&mut sc, "table.recodeLevels", json!({ "sheet_id": "d", "col": 0, "mappings": { "Alpha": "Zeta" } }));
    ok_cmd(&mut sc, "table.recodeLevels", json!({ "sheet_id": "d", "col": 2, "mappings": { "No": "Zero" } }));
    let (dc, tc, pc, lac, lbc) = tg_metrics(&sc);
    assert!(
        close(dc, diff0) && close(tc, t0) && close(pc, p0) && lac == "Zeta" && lbc == "Beta",
        "F59d(c) tg drifted after recode: {dc} {pc} ({lac} vs {lbc})"
    );
    assert!(close(cmh_or(&sc), or0), "F59d(c) CMH OR drifted after recode: {} vs {or0}", cmh_or(&sc));
    assert!(
        close(find_beta(&sc, "log", "Score"), beta0),
        "F59d(c) Logistic beta drifted after recode: {} vs {beta0}",
        find_beta(&sc, "log", "Score")
    );

    // (d) Excluding ALL rows of pinned level `Alpha` (in `Arm`) or `No` (in `Outcome`) fails naming BOTH column title and missing level.
    let mut sd = mk();
    let alpha_cells: Vec<Value> = data.iter().enumerate().filter(|(_, d)| d.0 == "Alpha").map(|(r, _)| json!({ "row": r, "col": 0 })).collect();
    ok_cmd(&mut sd, "table.excludeCells", json!({ "sheet_id": "d", "cells": alpha_cells, "excluded": true }));
    for id in ["tg", "cmh"] {
        match &rs(&sd, id).status {
            ResultStatus::Failed { message, .. } => {
                assert!(
                    message.contains("Arm") && message.contains("Alpha"),
                    "F59d(d) `{id}` failure must name column `Arm` and missing pinned level `Alpha`, got:\n  {message}"
                );
            }
            other => panic!("F59d(d) `{id}` must fail when pinned level `Alpha` is excluded, got {other:?}"),
        }
    }
    let mut sd_out = mk();
    let no_cells: Vec<Value> = data.iter().enumerate().filter(|(_, d)| d.2 == "No").map(|(r, _)| json!({ "row": r, "col": 2 })).collect();
    ok_cmd(&mut sd_out, "table.excludeCells", json!({ "sheet_id": "d", "cells": no_cells, "excluded": true }));
    for id in ["cmh", "log"] {
        match &rs(&sd_out, id).status {
            ResultStatus::Failed { message, .. } => {
                assert!(
                    message.contains("Outcome") && message.contains("No"),
                    "F59d(d) `{id}` failure must name column `Outcome` and missing pinned level `No`, got:\n  {message}"
                );
            }
            other => panic!("F59d(d) `{id}` must fail when pinned level `No` is excluded, got {other:?}"),
        }
    }
}
