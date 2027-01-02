//! Placing graphs on a page keeps their letters, legends and warnings.

use super::*;

fn two_series(s: &mut Session, n: usize, id: &str, gid: &str, names: &dyn Fn(usize) -> String) {
    series(s, n, id, None, gid, names);
}

fn series(s: &mut Session, n: usize, id: &str, info: Option<&str>, gid: &str, names: &dyn Fn(usize) -> String) {
    let cols: Vec<Vec<Col>> = (0..n).map(|k| vec![some(&[1.0 + k as f64, 3.0 + k as f64, 2.0 + k as f64])]).collect();
    xy_table_with_info(s, id, info, &[1.0, 2.0, 3.0], &cols);
    graph(s, gid, id, None, Some("xy.scatter_line"));
    for k in 0..n {
        ok_cmd(s, "graph.setSeries", json!({ "sheet_id": gid, "series_index": k, "legend_label": names(k) }));
    }
}

#[test]
fn a_page_reports_the_same_covered_data_as_the_graph_itself() {
    let mut r = Report::default();
    let mut reported = 0;
    for (x, y) in [(60.0, 60.0), (120.0, 90.0), (160.0, 70.0), (90.0, 120.0)] {
        for bounds in [[20.0, 20.0, 360.0, 260.0], [60.0, 90.0, 240.0, 180.0]] {
            let mut s = Session::new();
            two_series(&mut s, 3, "d", "g", &|k| format!("A rather long name {k}"));
            spec(&mut s, "g", json!({ "legend": { "visible": true, "position_pt": [x, y], "bordered": true, "mode": "LegendOnly" } }));
            ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column" }));
            ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": "g", "bounds_pt": bounds }));
            let covers = |sc: &ChartScene| curvebook_chart::preflight_check_scene(sc).iter().any(|i| i.code.starts_with("inlay_overlap"));
            let (own, page) = (covers(&scene(&s, "g")), covers(&layout_scene(&s, "l")));
            r.cases += 1;
            reported += usize::from(own);
            if own && !page {
                r.push(
                    "PAGE_HIDES_OVERLAP",
                    format!("legend at {x},{y} in {bounds:?}"),
                    "the graph reports that its legend covers data, the page does not",
                );
            }
        }
    }
    assert!(reported > 0, "no legend covers data, so this test checks nothing");
    r.finish("page overlap", &[]);
}

#[test]
fn panel_letters_follow_the_reading_order() {
    let mut r = Report::default();
    let orders: &[&[usize]] = &[&[0, 1, 2, 3], &[1, 0, 2, 3], &[3, 2, 1, 0], &[2, 3, 0, 1], &[0, 2, 1, 3]];
    for (rows, cols) in [(2_usize, 2_usize), (1, 4), (4, 1), (1, 2)] {
        for order in orders {
            for moved_in_grid in [false, true] {
                let mut s = Session::new();
                ok_cmd(
                    &mut s,
                    "layout.create",
                    json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column", "grid_template": [rows, cols], "panel_badges": "uppercase" }),
                );
                let slots: Vec<usize> = order.iter().copied().filter(|k| *k < rows * cols).collect();
                for (k, slot) in slots.iter().enumerate() {
                    let (d, g) = (format!("d{k}"), format!("g{k}"));
                    two_series(&mut s, 1, &d, &g, &|_| String::from("S"));
                    // Either add the panel to its cell, or add in reading order and move it in the aligned grid.
                    let at = if moved_in_grid { k } else { *slot };
                    ok_cmd(
                        &mut s,
                        "layout.addPanel",
                        json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": g, "row": at / cols, "col": at % cols }),
                    );
                }
                if moved_in_grid {
                    let ids: Vec<String> =
                        s.document().layout_sheet(&SheetId::new("l")).expect("layout").spec.items.iter().map(|i| i.id().to_owned()).collect();
                    let cells: Vec<Value> =
                        ids.iter().zip(&slots).map(|(id, slot)| json!({ "item_id": id, "row": slot / cols, "col": slot % cols })).collect();
                    ok_cmd(
                        &mut s,
                        "layout.setSpec",
                        json!({ "sheet_id": "l", "spec": { "protrusion_grid": { "enabled": true, "placements": cells } } }),
                    );
                }
                let sc = layout_scene(&s, "l");
                r.cases += 1;
                let mut letters: Vec<(i64, i64, String)> = texts(&sc)
                    .iter()
                    .map(|t| (t, t.rich.plain_text()))
                    .filter(|(_, x)| x.len() == 1 && ("A"..="D").contains(&x.as_str()))
                    .map(|(t, x)| ((t.anchor_pt.y / 40.0).round() as i64, t.anchor_pt.x.round() as i64, x))
                    .collect();
                letters.sort();
                let read: String = letters.iter().map(|l| l.2.as_str()).collect();
                let want: String = ["A", "B", "C", "D"].iter().take(slots.len()).copied().collect();
                if read != want {
                    r.push(
                        "PANEL_LETTERS",
                        format!("{rows}x{cols}, cells {slots:?}, moved in grid {moved_in_grid}"),
                        format!("letters read {read}, expected {want}"),
                    );
                }
            }
        }
    }
    r.finish("panel letters", &[]);
}

#[test]
fn a_shared_legend_names_every_series_or_says_so() {
    let mut r = Report::default();
    for n in [3_usize, 10, 18, 30] {
        for position in ["Right", "Bottom", "Top"] {
            for aligned in [false, true] {
                let mut s = Session::new();
                two_series(&mut s, n, "d1", "g1", &|k| format!("Strain {k:02}"));
                two_series(&mut s, n, "d2", "g2", &|k| format!("Strain {k:02}"));
                ok_cmd(
                    &mut s,
                    "layout.create",
                    json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column", "grid_template": [1, 2], "align_plot_origins": aligned }),
                );
                for (c, g) in ["g1", "g2"].iter().enumerate() {
                    ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": g, "row": 0, "col": c }));
                }
                let p = json!({ "sheet_id": "l", "spec": { "shared_legend": { "enabled": true, "merge": true, "unique": true, "position": position }, "protrusion_grid": { "enabled": aligned } } });
                ok_cmd(&mut s, "layout.setSpec", p);
                let sc = layout_scene(&s, "l");
                r.cases += 1;
                let shown = (0..n)
                    .filter(|k| {
                        texts(&sc).iter().any(|t| {
                            t.rich.plain_text() == format!("Strain {k:02}")
                                && (0.0..=sc.width_pt).contains(&t.anchor_pt.x)
                                && (0.0..=sc.height_pt).contains(&t.anchor_pt.y)
                        })
                    })
                    .count();
                if shown < n && !sc.warnings.iter().any(|w| w.code.contains("legend")) {
                    r.push(
                        "SHARED_LEGEND_ENTRY_LOST",
                        format!("{n} series, {position}, aligned={aligned}"),
                        format!("{shown} of {n} names are on the page and no warning mentions it"),
                    );
                }
            }
        }
    }
    r.finish("shared legend entries", &[]);
}

#[test]
fn a_shared_legend_fills_in_each_panels_own_info_values() {
    let mut r = Report::default();
    for hook in ["{{info:Compound}}", "{{info:Compound}} (nM)"] {
        for swap in [false, true] {
            let mut s = Session::new();
            let pairs = if swap {
                [("d2", "g2", "i2", "Beta"), ("d1", "g1", "i1", "Alpha")]
            } else {
                [("d1", "g1", "i1", "Alpha"), ("d2", "g2", "i2", "Beta")]
            };
            for (d, g, i, name) in pairs {
                series(&mut s, 1, d, Some(i), g, &|_| String::from(hook));
                ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": i, "name": "Compound", "value": name }));
            }
            ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column", "grid_template": [1, 2] }));
            for (c, g) in ["g1", "g2"].iter().enumerate() {
                ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": g, "row": 0, "col": c }));
            }
            ok_cmd(
                &mut s,
                "layout.setSpec",
                json!({ "sheet_id": "l", "spec": { "shared_legend": { "enabled": true, "merge": true, "unique": true } } }),
            );
            let sc = layout_scene(&s, "l");
            r.cases += 1;
            for name in ["Alpha", "Beta"] {
                let want = hook.replace("{{info:Compound}}", name);
                if !texts(&sc).iter().any(|t| t.rich.plain_text() == want) {
                    r.push("SHARED_LEGEND_WRONG_NAME", format!("{hook} swap={swap}"), format!("no entry reads \"{want}\""));
                }
            }
        }
    }
    r.finish("shared legend info values", &[]);
}
