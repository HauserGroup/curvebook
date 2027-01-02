//! The crop rule of `axis_window` for the remaining graph families: overlays, second axis, stacked
//! and contingency bars, nested tables and the diagnostic plots.

use super::axis_window::{Allowed, Dir, Lcg, compare};
use super::estimation_panels::value_panel;
use super::*;

pub(super) struct Family {
    pub name: &'static str,
    pub build: fn(&mut Session),
    /// Axis spec keys that are windowed, each with its direction on the page.
    pub axes: &'static [(&'static str, Dir)],
}

const BOTH: &[(&str, Dir)] = &[("x_axis", Dir::X), ("y_axis", Dir::Y)];
const Y: &[(&str, Dir)] = &[("y_axis", Dir::Y)];
const X: &[(&str, Dir)] = &[("x_axis", Dir::X)];

fn series_gdo(s: &mut Session, gdo: Value) {
    ok_cmd(s, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "gdo": gdo }));
}

fn blue(a: u8) -> Value {
    json!({ "r": 0, "g": 60, "b": 200, "a": a })
}

fn xy(s: &mut Session) {
    let xs = [1.0, 3.0, 5.0, 8.0, 12.0, 15.0, 19.0];
    let reps = [[2.0, 9.0, 14.0, 11.0, 30.0, 28.0, 41.0], [4.0, 7.0, 16.0, 13.0, 27.0, 33.0, 44.0]];
    xy_table(s, "d", &xs, &[vec![some(&reps[0]), some(&reps[1])]]);
    graph(s, "g", "d", None, Some("xy.scatter_line"));
}

fn marker_line(fill: Value) -> Value {
    json!({ "ScatterAndLine": {
        "marker": { "shape": "Circle", "size_pt": 5.0, "fill_mode": "Filled", "fill_color": blue(255), "stroke_color": blue(255), "stroke_width_pt": 1.0 },
        "line": { "kind": "PointToPoint", "color": blue(255), "stroke_width_pt": 1.0, "dash_style": "Solid" },
        "area_fill": fill } })
}

fn fitted(s: &mut Session, equation: &str) {
    xy(s);
    ok_cmd(s, "fit.run", json!({ "sheet_id": "fit", "source_sheet_id": "d", "equation_id": equation }));
    ok_cmd(s, "graph.setRegressionOverlay", json!({ "sheet_id": "g", "series_index": 0, "result_sheet_id": "fit", "shaded_ribbon": true }));
}

fn groups(n: usize, seed: u64) -> Vec<Col> {
    let mut rng = Lcg::new(seed);
    (0..n).map(|k| (0..7).map(|_| Some(10.0 + 14.0 * k as f64 + rng.range(-8.0, 8.0))).collect()).collect()
}

/// Columns of matched values, so that lines join the rows.
fn paired_groups(n: usize) -> Vec<Col> {
    let base = [12.0, 31.0, 22.0, 17.0, 26.0, 38.0];
    let shift = [[0.0; 6], [5.0, -9.0, 11.0, 14.0, 3.0, 8.0], [18.0, 7.0, -6.0, 21.0, 12.0, 2.0]];
    shift.iter().take(n).map(|d| base.iter().zip(d).map(|(b, d)| Some(b + d)).collect()).collect()
}

fn estimation(s: &mut Session, cols: &[Col], spec: Value) {
    column_table(s, "d", cols);
    graph(s, "g", "d", None, None);
    ok_cmd(s, "graph.setKind", json!({ "sheet_id": "g", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }));
    let mut p = spec;
    p["sheet_id"] = json!("g");
    ok_cmd(s, "graph.setSpec", p);
}

fn diagnostic(s: &mut Session, option: &str, stats: Value) {
    let mut p = stats;
    p["sheet_id"] = json!("res");
    p["source_sheet_id"] = json!("d");
    ok_cmd(s, "stats.run", p);
    ok_cmd(s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "res", "kind": "diagnostic", "option_id": option }));
    ok_cmd(s, "graph.setKind", json!({ "sheet_id": "g", "kind": "diagnostic", "option_id": option }));
}

fn regression(s: &mut Session, option: &str) {
    let mut rng = Lcg::new(11);
    let x: Vec<f64> = (0..24).map(|i| 1.0 + f64::from(i) * 0.7).collect();
    let z: Vec<f64> = (0..24).map(|_| rng.range(0.0, 9.0)).collect();
    let y: Vec<f64> = x.iter().zip(&z).map(|(x, z)| 3.0 + 2.0 * x - z + rng.range(-3.0, 3.0)).collect();
    let cells = |v: &[f64]| v.iter().map(|v| json!(v)).collect::<Vec<_>>();
    mv_table(s, "d", &[("Dose", "Continuous", cells(&x)), ("Age", "Continuous", cells(&z)), ("Weight", "Continuous", cells(&y))]);
    diagnostic(s, option, json!({ "kind": "linear_glm", "response_column": 2, "predictor_columns": [0, 1], "emit_influence_diagnostics": true }));
}

/// A yes-or-no outcome with the bins that show the calibration.
fn logistic(s: &mut Session) {
    let mut rng = Lcg::new(31);
    let x: Vec<f64> = (0..60).map(|i| f64::from(i) * 0.2).collect();
    let y = x.iter().map(|x| json!(i32::from(x + rng.range(-5.0, 5.0) > 6.0))).collect();
    mv_table(s, "d", &[("Dose", "Continuous", x.iter().map(|v| json!(v)).collect()), ("Cured", "Continuous", y)]);
    diagnostic(s, "diag.actual_vs_predicted", json!({ "kind": "logistic_glm", "response_column": 1, "predictor_columns": [0] }));
}

pub(super) const FAMILIES: &[Family] = &[
    Family {
        name: "xy with area fill",
        build: |s| {
            xy(s);
            series_gdo(s, marker_line(json!({ "fill_color": blue(90), "baseline_y": 0.0 })));
        },
        axes: BOTH,
    },
    Family {
        name: "xy as bars",
        build: |s| {
            xy(s);
            series_gdo(
                s,
                json!({ "BarWithReplicates": { "summary": "Mean", "fill_color": blue(255), "border_color": blue(255), "border_width_pt": 1.0, "replicate_overlay": null } }),
            );
        },
        axes: BOTH,
    },
    Family {
        name: "xy on the right axis",
        build: |s| {
            xy(s);
            ok_cmd(s, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "bind_to_right_y2": true }));
        },
        axes: &[("y2_axis", Dir::Y)],
    },
    Family { name: "xy with straight line", build: |s| fitted(s, "straight_line"), axes: BOTH },
    Family { name: "xy with parabola", build: |s| fitted(s, "polynomial_2"), axes: BOTH },
    Family {
        name: "grouped stacked",
        build: |s| {
            let g: Vec<Vec<Col>> = vec![vec![some(&[8.0, 20.0, 3.0])], vec![some(&[14.0, 5.0, 30.0])], vec![some(&[6.0, 17.0, 9.0])]];
            grouped_table(s, "d", &g);
            graph(s, "g", "d", None, Some("grouped.stacked"));
        },
        axes: Y,
    },
    Family {
        name: "contingency",
        build: |s| {
            ok_cmd(s, "sheet.createData", json!({ "sheet_id": "d", "kind": "contingency", "cols": 2, "rows": 3 }));
            fill_cells(s, "d", &[vec![some(&[12.0, 30.0, 4.0])], vec![some(&[25.0, 8.0, 17.0])]]);
            graph(s, "g", "d", Some("contingency"), None);
        },
        axes: Y,
    },
    Family {
        name: "nested",
        build: |s| {
            ok_cmd(s, "sheet.createData", json!({ "sheet_id": "d", "kind": "nested", "cols": 2, "rows": 5, "replicates": 3 }));
            let mut rng = Lcg::new(5);
            let cols: Vec<Vec<Col>> = (0..2)
                .map(|c| {
                    (0..3).map(|k| (0..5).map(|_| Some(12.0 + 25.0 * f64::from(c) + 4.0 * f64::from(k) + rng.range(-6.0, 6.0))).collect()).collect()
                })
                .collect();
            fill_cells(s, "d", &cols);
            graph(s, "g", "d", None, None);
        },
        axes: Y,
    },
    Family {
        name: "estimation plot",
        build: |s| {
            column_table(s, "d", &groups(2, 3));
            graph(s, "g", "d", None, None);
            ok_cmd(s, "graph.setKind", json!({ "sheet_id": "g", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }));
        },
        axes: Y,
    },
    Family {
        name: "estimation plot, paired",
        build: |s| {
            estimation(
                s,
                &paired_groups(2),
                json!({ "estimation_paired_lines": true, "estimation": { "comparison_mode": "PairedRepeated", "paired_lines": true } }),
            )
        },
        axes: Y,
    },
    Family { name: "estimation plot, horizontal", build: |s| estimation(s, &groups(2, 3), json!({ "orientation": "horizontal" })), axes: X },
    Family { name: "estimation plot, 4 groups", build: |s| estimation(s, &groups(4, 8), json!({ "orientation": "vertical" })), axes: Y },
    Family {
        name: "estimation plot, 3 paired groups",
        build: |s| estimation(s, &paired_groups(3), json!({ "estimation": { "comparison_mode": "PairedRepeated", "paired_lines": true } })),
        axes: Y,
    },
    Family {
        name: "volcano",
        build: |s| {
            let mut rng = Lcg::new(77);
            let fc: Vec<Value> = (0..40).map(|_| json!(rng.range(-4.0, 4.0))).collect();
            let p: Vec<Value> = (0..40).map(|_| json!(10f64.powf(-rng.range(0.0, 6.0)))).collect();
            mv_table(s, "d", &[("log2FC", "Continuous", fc), ("P value", "Continuous", p)]);
            graph(s, "g", "d", None, None);
            ok_cmd(s, "graph.setKind", json!({ "sheet_id": "g", "option_id": "diag.volcano", "kind": { "Diagnostic": "Volcano" } }));
        },
        axes: BOTH,
    },
    Family {
        name: "homoscedasticity",
        build: |s| {
            column_table(s, "d", &groups(4, 9));
            diagnostic(s, "diag.homoscedasticity", json!({ "kind": "one_way_anova" }));
        },
        axes: BOTH,
    },
    Family {
        name: "QQ",
        build: |s| {
            column_table(s, "d", &groups(1, 2));
            diagnostic(s, "diag.normal_qq", json!({ "kind": "descriptive_stats", "emit_qq_tabs": true }));
        },
        axes: BOTH,
    },
    Family {
        name: "contrast forest",
        build: |s| {
            column_table(s, "d", &groups(4, 21));
            diagnostic(s, "diag.forest", json!({ "kind": "one_way_anova", "multiplicity": "tukey" }));
        },
        axes: X,
    },
    Family {
        name: "Bland-Altman",
        build: |s| {
            column_table(s, "d", &groups(2, 31));
            diagnostic(s, "diag.bland_altman", json!({ "kind": "bland_altman" }));
        },
        axes: BOTH,
    },
    Family {
        name: "ROC",
        build: |s| {
            column_table(s, "d", &groups(2, 41));
            diagnostic(s, "diag.roc", json!({ "kind": "roc" }));
        },
        axes: BOTH,
    },
    Family { name: "residuals", build: |s| regression(s, "diag.residual"), axes: BOTH },
    Family { name: "actual vs predicted", build: |s| regression(s, "diag.actual_vs_predicted"), axes: BOTH },
    Family { name: "actual vs predicted, yes or no", build: logistic, axes: BOTH },
    Family { name: "residual vs row", build: |s| regression(s, "diag.residual_vs_row"), axes: BOTH },
    Family {
        name: "PCA biplot",
        build: |s| {
            let mut rng = Lcg::new(17);
            let mut col = |k: f64| (0..16).map(|i| json!(k * f64::from(i) + rng.range(-3.0, 3.0))).collect::<Vec<_>>();
            mv_table(s, "d", &[("A", "Continuous", col(1.0)), ("B", "Continuous", col(-0.5)), ("C", "Continuous", col(0.2))]);
            diagnostic(s, "diag.pca_biplot", json!({ "kind": "pca" }));
        },
        axes: BOTH,
    },
    Family {
        name: "dendrogram",
        build: |s| {
            let mut rng = Lcg::new(29);
            let mut col = || (0..9).map(|i| json!(4.0 * f64::from(i / 3) + rng.range(-1.0, 1.0))).collect::<Vec<_>>();
            mv_table(s, "d", &[("A", "Continuous", col()), ("B", "Continuous", col())]);
            graph(s, "g", "d", None, Some("diag.dendrogram"));
        },
        axes: Y,
    },
    Family {
        name: "gap statistic",
        build: |s| {
            let mut rng = Lcg::new(23);
            let mut col = || (0..18).map(|i| json!(10.0 * f64::from(i / 6) + rng.range(-1.0, 1.0))).collect::<Vec<_>>();
            mv_table(s, "d", &[("A", "Continuous", col()), ("B", "Continuous", col())]);
            diagnostic(s, "diag.gap_statistic", json!({ "kind": "kmeans", "k_sweep_max": 5, "consensus_optimal_k": true }));
        },
        axes: Y,
    },
];

/// The range that an automatic axis shows, read from its tick labels.
pub(super) fn auto_range(scene: &ChartScene, page: Dir) -> Option<(f64, f64)> {
    let labels = labels_and_legends::tick_labels(scene, page);
    let len = if page == Dir::Y { scene.plot_rect_pt.height } else { scene.plot_rect_pt.width };
    let a = labels.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
    let b = labels.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let slope = (b.0 - a.0) / (b.1 - a.1);
    let round = |v: f64| format!("{v:.3e}").parse::<f64>().unwrap();
    (slope.is_finite() && slope > 0.0).then(|| (round(a.0 - a.1 * slope), round(a.0 + (len - a.1) * slope)))
}

#[test]
fn a_window_on_any_other_graph_family_only_crops_the_figure() {
    let mut r = Report::default();
    for f in FAMILIES {
        for &(key, page) in f.axes {
            let mut s = Session::new();
            (f.build)(&mut s);
            let Some((lo, hi)) = auto_range(&value_panel(f.name, scene(&s, "g")), page) else {
                r.push("NO_TICKS", format!("{} {key}", f.name), "the automatic axis has no readable ticks");
                continue;
            };
            let at = |t: f64| lo + t * (hi - lo);
            let wide = Window::lin(&[(lo, hi)]);
            let set = |s: &mut Session, w: &Window| {
                let mut p = json!({});
                p[key] = w.json();
                axes(s, "g", p);
                value_panel(f.name, scene(s, "g"))
            };
            let base = set(&mut s, &wide);
            for w in [
                Window::lin(&[(at(0.22), at(0.81))]),
                Window::lin(&[(at(0.0), at(0.57))]),
                Window::lin(&[(at(0.43), at(1.0))]),
                Window::lin(&[(at(0.0), at(0.31)), (at(0.52), at(1.0))]),
            ] {
                let sc = set(&mut s, &w);
                if w.segs.len() > 1 && sc.warnings.iter().any(|w| w.code == "estimation_plot_segmented_y_unsupported") {
                    continue; // The figure says that it ignores the break.
                }
                r.cases += 1;
                let case = format!("{} | {key} {:.3?}", f.name, w.segs);
                if sc.warnings.iter().any(|w| w.code == "estimation_plot_axis_settings_ignored") {
                    if format!("{:?}", sc.primitives) != format!("{:?}", base.primitives) {
                        r.push("IGNORED_BUT_CHANGED", case, "the warning says that the limits are ignored, but the figure changed");
                    }
                    continue;
                }
                for (rule, detail) in compare(&base, &wide, &sc, &w, page, true, &Allowed::default()) {
                    r.push(rule, case.clone(), detail);
                }
                if key != "y2_axis" {
                    labels_and_legends::check_ticks(&mut r, &case, &sc, &w, page);
                }
            }
        }
    }
    r.finish("other families", &[]);
}
