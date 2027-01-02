//! Box plots, cumulative curves and tables inside a figure agree with the numbers in the sheet.

use super::axis_window::Lcg;
use super::*;

/// Value under a point for a single-segment linear Y axis.
fn y_value(scene: &ChartScene, w: &Window, y: f64) -> f64 {
    let p = scene.plot_rect_pt;
    w.value_at(p.y + p.height - y, p.height).unwrap_or(f64::NAN)
}

#[test]
fn whiskers_start_at_the_box_and_end_at_a_measured_value() {
    let mut r = Report::default();
    let mut rng = Lcg::new(99);
    let mut samples: Vec<Vec<f64>> = vec![
        vec![0.0, 0.0, 0.0, 0.0, 0.0, 100.0],
        vec![100.0, 100.0, 100.0, 100.0, 0.0],
        vec![1.0, 2.0, 3.0, 4.0, 90.0],
        vec![10.0, 50.0, 52.0, 54.0, 95.0],
    ];
    for _ in 0..12 {
        let n = 4 + (rng.unit() * 5.0) as usize;
        let mut v: Vec<f64> = (0..n).map(|_| rng.range(30.0, 45.0)).collect();
        v[0] = rng.range(0.0, 100.0);
        samples.push(v);
    }
    let w = Window::lin(&[(-5.0, 105.0)]);
    for option in ["col.box_tukey", "col.box_whisker"] {
        for v in &samples {
            let mut s = Session::new();
            column_table(&mut s, "d", &[some(v)]);
            graph(&mut s, "g", "d", None, Some(option));
            axes(&mut s, "g", json!({ "y_axis": w.json() }));
            let sc = scene(&s, "g");
            r.cases += 1;
            let case = format!("{option} {v:.1?}");
            let marks = data_shapes(&sc);
            // The box is the widest closed shape; whisker stems are vertical open lines.
            let Some(bx) = marks.iter().filter(|m| m.closed && !is_glyph(m)).map(Shape::bbox).max_by(|a, b| a.width.total_cmp(&b.width)) else {
                continue;
            };
            for m in marks.iter().filter(|m| !m.closed && !m.filled) {
                let b = m.bbox();
                if b.width > 0.01 || b.height < 0.5 {
                    continue;
                }
                let inside = (b.y + b.height).min(bx.y + bx.height) - b.y.max(bx.y);
                if inside > 1.0 {
                    r.push("WHISKER_IN_BOX", case.clone(), format!("a whisker runs {inside:.1} pt inside the box"));
                }
                for end in [b.y, b.y + b.height] {
                    let u = y_value(&sc, &w, end);
                    let at_box = (end - bx.y).abs() < 0.6 || (end - bx.y - bx.height).abs() < 0.6;
                    if !at_box && !v.iter().any(|d| (d - u).abs() < 0.4) {
                        r.push("WHISKER_END", case.clone(), format!("a whisker ends at {u:.2}, which is not a measured value"));
                    }
                }
            }
        }
    }
    r.finish("whiskers", &[]);
}

/// Width of the filled outline around `v`, as a share of the plot width, for each of `n` groups.
fn widths(sc: &ChartScene, w: &Window, v: f64, n: usize) -> Vec<f64> {
    let p = sc.plot_rect_pt;
    let y = p.y + p.height - w.pos(v, p.height).unwrap();
    let areas: Vec<Shape> = data_shapes(sc).into_iter().filter(|x| x.filled && !is_glyph(x)).collect();
    let steps = 600;
    (0..n)
        .map(|g| {
            let inside = |i: &i32| {
                let x = p.x + p.width * (g as f64 + f64::from(*i) / f64::from(steps)) / n as f64;
                areas.iter().any(|a| a.contains(PointPt { x, y }))
            };
            (0..steps).filter(inside).count() as f64 / f64::from(steps)
        })
        .collect()
}

#[test]
fn a_violin_keeps_its_width_when_the_axis_is_cropped() {
    let mut r = Report::default();
    // One group has its widest place off every window, one is centred, one has two peaks.
    let groups = [
        some(&[5.0, 5.5, 6.0, 5.0, 4.5, 30.0, 45.0]),
        some(&[40.0, 45.0, 50.0, 55.0, 60.0, 30.0, 70.0]),
        some(&[8.0, 9.0, 10.0, 11.0, 80.0, 81.0, 50.0]),
    ];
    for option in ["col.violin", "col.raincloud"] {
        let mut s = Session::new();
        column_table(&mut s, "d", &groups);
        graph(&mut s, "g", "d", None, Some(option));
        let mut draw = |w: &Window| {
            axes(&mut s, "g", json!({ "y_axis": w.json() }));
            scene(&s, "g")
        };
        let wide = Window::lin(&[(-20.0, 120.0)]);
        let base = draw(&wide);
        for w in
            [Window::lin(&[(20.0, 100.0)]), Window::lin(&[(0.0, 40.0)]), Window::lin(&[(35.0, 65.0)]), Window::lin(&[(20.0, 45.0), (55.0, 100.0)])]
        {
            let sc = draw(&w);
            r.cases += 1;
            for v in [3.0, 9.0, 24.0, 31.0, 38.0, 44.0, 57.0, 63.0, 79.0].into_iter().filter(|v| w.shows(*v)) {
                let (a, b) = (widths(&base, &wide, v, groups.len()), widths(&sc, &w, v, groups.len()));
                for (g, (a, b)) in a.iter().zip(&b).enumerate() {
                    if (a - b).abs() > 0.03 {
                        let case = format!("{option} {:?}", w.segs);
                        r.push(
                            "WIDTH_CHANGED",
                            case,
                            format!("group {g} at {v} takes {:.0} % of its slot, but {:.0} % on the wide axis", 100.0 * b, 100.0 * a),
                        );
                    }
                }
            }
        }
    }
    r.finish("violin widths", &[]);
}

#[test]
fn a_cumulative_curve_counts_the_values_up_to_each_x() {
    let mut r = Report::default();
    let mut rng = Lcg::new(4);
    for k in 0..6 {
        let v: Vec<f64> = (0..24).map(|_| rng.range(3.0, 97.0)).collect();
        for option in ["hist.cumulative", "hist.curve", "hist.step"] {
            for width in [10.0, 25.0] {
                let mut s = Session::new();
                column_table(&mut s, "d", &[some(&v)]);
                graph(&mut s, "g", "d", None, Some(option));
                spec(&mut s, "g", json!({ "histogram": { "cumulative": true, "binning_rule": { "ExplicitWidth": { "width": width } } } }));
                let (wx, wy) = (Window::lin(&[(-30.0, 130.0)]), Window::lin(&[(0.0, 26.0)]));
                axes(&mut s, "g", json!({ "x_axis": wx.json(), "y_axis": wy.json() }));
                let sc = scene(&s, "g");
                r.cases += 1;
                let p = sc.plot_rect_pt;
                let case = format!("{option} width {width} sample {k}");
                let mut bad = None;
                for m in data_shapes(&sc).iter().filter(|m| !m.closed && !m.filled && !is_glyph(m)) {
                    for q in m.subpaths.iter().flatten() {
                        let (x, y) = (wx.value_at(q.x - p.x, p.width), wy.value_at(p.y + p.height - q.y, p.height));
                        let (Some(x), Some(y)) = (x, y) else { continue };
                        // A step may stand on either side of its edge; a point on the curve may not.
                        let lo = v.iter().filter(|d| **d <= x + 1e-6).count() as f64;
                        let prev = v.iter().filter(|d| **d <= x - width).count() as f64;
                        let ok = if option == "hist.step" {
                            y.abs() < 0.01 || y >= prev - 0.2 && y <= v.iter().filter(|d| **d <= x + width).count() as f64 + 0.2
                        } else {
                            (y - lo).abs() < 0.3
                        };
                        if !ok && bad.is_none() {
                            bad = Some(format!("the curve reads {y:.1} at x = {x:.1}, but {lo} values are that small"));
                        }
                    }
                }
                if let Some(b) = bad {
                    r.push("CUMULATIVE_SHIFTED", case, b);
                }
            }
        }
    }
    r.finish("cumulative curves", &[]);
}

/// Rows that a reader can find in the scene, by a marker text that is unique per row.
fn missing_rows(sc: &ChartScene, keys: &[String]) -> usize {
    let all: Vec<String> = texts(sc).iter().map(|t| t.rich.plain_text()).collect();
    keys.iter().filter(|k| !all.iter().any(|t| t.contains(k.as_str()))).count()
}

fn admits_missing_rows(sc: &ChartScene) -> bool {
    texts(sc).iter().any(|t| t.rich.plain_text().contains("more"))
        || sc.warnings.iter().any(|w| w.code.contains("table") || w.message.contains("row"))
}

#[test]
fn a_table_in_a_figure_shows_every_row_or_says_how_many_are_missing() {
    let mut r = Report::default();
    for k in [3_usize, 4, 5, 7] {
        let mut s = Session::new();
        let cols: Vec<Col> =
            (0..k).map(|c| some(&[1.0 + c as f64 * 3.0, 2.0 + c as f64 * 3.0, 3.5 + c as f64 * 3.0, 2.2 + c as f64 * 3.0])).collect();
        column_table(&mut s, "d", &cols);
        ok_cmd(&mut s, "stats.run", json!({ "kind": "one_way_anova", "source_sheet_id": "d", "sheet_id": "res", "multiplicity": "tukey" }));
        graph(&mut s, "g", "d", None, Some("col.scatter_bar"));
        let tabs: Vec<(String, usize)> = rs(&s, "res").tabs.iter().map(|t| (t.id.clone(), t.rows.len())).collect();
        for (tab, n) in tabs {
            let keys: Vec<String> =
                rs(&s, "res").tabs.iter().find(|t| t.id == tab).unwrap().row_labels.iter().filter(|t| !t.trim().is_empty()).cloned().collect();
            let mut s2 = Session::from_document(s.document().clone());
            ok_cmd(
                &mut s2,
                "graph.addAnnotation",
                json!({ "sheet_id": "g", "kind": "table", "result_sheet_id": "res", "tab_id": tab, "bounds_pt": [60.0, 40.0, 260.0, 150.0] }),
            );
            ok_cmd(&mut s2, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column" }));
            ok_cmd(
                &mut s2,
                "layout.addPanel",
                json!({ "sheet_id": "l", "kind": "table", "source_sheet_id": "res", "tab_id": tab, "bounds_pt": [20.0, 20.0, 260.0, 120.0] }),
            );
            for (place, sc) in [("graph", scene(&s2, "g")), ("page", layout_scene(&s2, "l"))] {
                r.cases += 1;
                let miss = missing_rows(&sc, &keys);
                if miss > 0 && !admits_missing_rows(&sc) {
                    r.push(
                        "TABLE_ROWS_LOST",
                        format!("{k} groups, tab {tab} ({n} rows) on a {place}"),
                        format!("{miss} rows are missing and nothing says so"),
                    );
                }
            }
        }
    }
    for (rows, picked) in [(5_usize, None), (30, None), (30, Some(vec![24_usize])), (30, Some(vec![0, 12, 29])), (80, None)] {
        let mut s = Session::new();
        column_table(&mut s, "d", &[(0..rows).map(|i| Some(1000.0 + i as f64)).collect()]);
        let keys: Vec<String> = (0..rows).filter(|i| picked.as_ref().is_none_or(|p| p.contains(i))).map(|i| format!("{}", 1000 + i)).collect();
        ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column" }));
        ok_cmd(
            &mut s,
            "layout.addPanel",
            json!({ "sheet_id": "l", "kind": "table", "source_sheet_id": "d", "bounds_pt": [20.0, 20.0, 200.0, 160.0] }),
        );
        if let Some(p) = &picked {
            let mut items = serde_json::to_value(&ls(&s, "l").spec.items).unwrap();
            set_key(&mut items, "selected_rows", &json!(p));
            ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "l", "spec": { "items": items } }));
        }
        let sc = layout_scene(&s, "l");
        r.cases += 1;
        let miss = missing_rows(&sc, &keys);
        if miss > 0 && !admits_missing_rows(&sc) {
            r.push(
                "TABLE_ROWS_LOST",
                format!("data table with {rows} rows, picked {picked:?}"),
                format!("{miss} of {} rows are missing and nothing says so", keys.len()),
            );
        }
    }
    r.finish("tables in figures", &[]);
}

/// Set `key` wherever it can live on a layout table item.
fn set_key(v: &mut Value, key: &str, val: &Value) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| set_key(x, key, val)),
        Value::Object(o) => {
            if o.contains_key("source_sheet_id") {
                o.insert(key.to_string(), val.clone());
            }
            o.values_mut().for_each(|x| set_key(x, key, val));
        }
        _ => {}
    }
}

/// A new forest plot of a column called "Hazard ratio" uses the ratio scale. A saved one keeps its
/// look and says that it reads the column as a difference.
#[test]
fn a_forest_plot_of_ratios_marks_one_as_no_effect_or_says_so() {
    let mut r = Report::default();
    for (title, low, is_ratio) in [("Hazard ratio", 0.5, true), ("OR", 0.5, true), ("Hazard ratio", -0.5, false), ("Mean difference", 0.5, false)] {
        for saved_earlier in [false, true] {
            let mut s = Session::new();
            let col = |v: [f64; 3]| v.iter().map(|v| json!(v)).collect::<Vec<_>>();
            super::mv_table(
                &mut s,
                "d",
                &[
                    (title, "Continuous", col([low, 1.2, 4.0])),
                    ("Lower", "Continuous", col([low - 0.3, 0.9, 1.5])),
                    ("Upper", "Continuous", col([low + 0.6, 1.6, 12.0])),
                ],
            );
            graph(&mut s, "g", "d", None, Some("diag.forest"));
            let mut set = |patch: Value| {
                spec(&mut s, "g", patch);
                scene(&s, "g")
            };
            if saved_earlier {
                set(json!({ "forest_ratio_from_title": false }));
            }
            set(json!({ "forest_show_pooled_diamond": true }));
            let [auto, ratio, difference] = [Value::Null, json!(true), json!(false)].map(|v| set(json!({ "forest_ratio_scale": v })));
            let shape = |sc: &ChartScene| format!("{:?}", sc.primitives);
            let case = format!("{title} from {low}, saved earlier: {saved_earlier}");
            r.cases += 1;
            let expected = if is_ratio && !saved_earlier { &ratio } else { &difference };
            if shape(&auto) != shape(expected) || shape(&ratio) == shape(&difference) {
                r.push("WRONG_SCALE", &case, format!("ratio scale expected: {}", is_ratio && !saved_earlier));
            }
            let said = |sc: &ChartScene| sc.warnings.iter().any(|w| w.message.contains("as a difference"));
            let names_ratio = title != "Mean difference";
            if said(&auto) != (names_ratio && (saved_earlier || !is_ratio)) || said(&ratio) || said(&difference) {
                r.push("RATIO_AS_DIFFERENCE", &case, format!("announced: {}", said(&auto)));
            }
        }
    }
    r.finish("forest plot of ratios", &[]);
}
