//! Tick labels name the value at their own position, and a legend explains exactly the marks that
//! are drawn.

use curvebook_text::SpanScript;

use super::axis_window::Dir;
use super::*;

/// Read a tick label back as a number: `1,000`, `−3`, `10⁵`, `2×10³`, `e³`, `1.5e-6`, `10.001 k`.
pub fn read_label(t: &PositionedText) -> Option<f64> {
    let mut txt = String::new();
    for span in &t.rich.spans {
        if span.script == SpanScript::Superscript {
            txt.push('^');
        }
        txt.push_str(&span.text);
    }
    read_number(&txt)
}

fn read_number(raw: &str) -> Option<f64> {
    let s: String = raw.replace(['\u{2212}', '\u{2013}'], "-").replace([',', '\u{202f}', '\u{2009}', '\u{a0}', ' '], "");
    if s.is_empty() {
        return None;
    }
    if let Ok(v) = s.parse::<f64>() {
        return Some(v);
    }
    if let Some((base, exp)) = s.split_once("10^") {
        let e: f64 = exp.parse().ok()?;
        let head = base.trim_end_matches(['\u{d7}', '\u{b7}', '*', 'x']);
        let m = match head {
            "" => 1.0,
            "-" => -1.0,
            _ => head.parse().ok()?,
        };
        return Some(m * 10_f64.powf(e));
    }
    // Ticks of a natural-log axis: `e³`, `2·e³`.
    if let Some((base, exp)) = s.split_once("e^") {
        let m: f64 = if base.is_empty() { 1.0 } else { base.trim_end_matches(['\u{d7}', '\u{b7}', '*', 'x']).parse().ok()? };
        return Some(m * exp.parse::<f64>().ok()?.exp());
    }
    let last = s.chars().last()?;
    let f = match last {
        'f' => 1e-15,
        'p' => 1e-12,
        'n' => 1e-9,
        '\u{b5}' | '\u{3bc}' | 'u' => 1e-6,
        'm' => 1e-3,
        'k' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        'T' => 1e12,
        '%' => 1.0,
        _ => return None,
    };
    s.strip_suffix(last)?.parse::<f64>().ok().map(|v| v * f)
}

/// A factor such as `×10³` printed once at the end of the axis.
fn axis_factor(scene: &ChartScene) -> f64 {
    texts(scene)
        .iter()
        .find_map(|t| {
            let mut txt = String::new();
            for span in &t.rich.spans {
                if span.script == SpanScript::Superscript {
                    txt.push('^');
                }
                txt.push_str(&span.text);
            }
            let body = txt.trim().trim_start_matches('(').trim_end_matches(')').to_string();
            body.strip_prefix('\u{d7}').and_then(|b| read_number(b.trim()))
        })
        .unwrap_or(1.0)
}

/// `(label value, distance from the axis start, label text)` of the numbers along one axis.
pub fn tick_labels(scene: &ChartScene, page: Dir) -> Vec<(f64, f64, String)> {
    let p = scene.plot_rect_pt;
    let factor = axis_factor(scene);
    let bottom = p.y + p.height;
    texts(scene)
        .iter()
        .filter(|t| match page {
            Dir::Y => t.anchor_pt.x < p.x && t.anchor_pt.y > p.y - 6.0 && t.anchor_pt.y < bottom + 12.0 && t.rotation_deg == 0.0,
            Dir::X => {
                t.anchor != curvebook_chart::TextAnchor::End
                    && t.anchor_pt.y > bottom
                    && t.anchor_pt.y < bottom + 26.0
                    && t.anchor_pt.x > p.x - 8.0
                    && t.anchor_pt.x < p.x + p.width + 8.0
            }
        })
        .filter_map(|t| {
            let v = read_label(t)? * factor;
            let d = if page == Dir::Y { bottom - t.anchor_pt.y } else { t.anchor_pt.x - p.x };
            Some((v, d, t.rich.plain_text()))
        })
        .collect()
}

/// Every numeric tick label sits at the position of the value it prints.
pub fn check_ticks(report: &mut Report, case: &str, scene: &ChartScene, w: &Window, page: Dir) {
    check_ticks_with(report, case, scene, w, page, |v| vec![v]);
}

fn check_ticks_with(report: &mut Report, case: &str, scene: &ChartScene, w: &Window, page: Dir, means: impl Fn(f64) -> Vec<f64>) {
    let len = if page == Dir::Y { scene.plot_rect_pt.height } else { scene.plot_rect_pt.width };
    let labels = tick_labels(scene, page);
    if labels.len() < 2 {
        report.push("TICKS_MISSING", case, format!("only {} readable tick label(s) on the axis", labels.len()));
        return;
    }
    // Labels are centred on their tick with one constant offset; take it from the median.
    let err = |v: f64, d: f64| means(v).into_iter().filter_map(|u| w.pos(u, len)).map(|e| d - e).min_by(|a, b| a.abs().total_cmp(&b.abs()));
    let mut offs: Vec<f64> = labels.iter().filter_map(|(v, d, _)| err(*v, *d)).collect();
    offs.sort_by(f64::total_cmp);
    let mid = offs.get(offs.len() / 2).copied().unwrap_or(0.0).clamp_or_lo(-6.0, 6.0);
    for (v, d, txt) in &labels {
        match err(*v, *d) {
            None => report.push("TICK_OFF_AXIS", case, format!("label \"{txt}\" ({v}) is printed although the value is not on the axis")),
            Some(e) if (e - mid).abs() > 1.5 => {
                let at = w.value_at(d - mid, len).unwrap_or(f64::NAN);
                report.push("TICK_WRONG_VALUE", case, format!("label \"{txt}\" stands at {at}, {:.1} pt from the value it names", (e - mid).abs()));
            }
            Some(_) => {}
        }
    }
}

const COLORS: [(u8, u8, u8); 3] = [(200, 30, 30), (30, 90, 200), (20, 140, 60)];

fn rgba(i: usize) -> Value {
    let (r, g, b) = COLORS[i % 3];
    json!({ "r": r, "g": g, "b": b, "a": 255 })
}

#[test]
fn tick_labels_name_the_value_at_their_position() {
    let mut r = Report::default();
    let lin: &[(f64, f64)] = &[
        (0.0, 7.0),
        (-3.0, 3.0),
        (0.1, 0.9),
        (999.9, 1000.1),
        (100_000.0, 100_040.0),
        (10_000.0, 10_002.0),
        (0.0, 1e9),
        (0.0, 3e-9),
        (-2.5e-6, 7.5e-6),
        (1e6, 1.000_002e6),
        (-100_040.0, -100_000.0),
        (12_345.0, 98_765.0),
    ];
    let log: &[(f64, f64)] = &[(1.0, 1e6), (1e-9, 1e-3), (2.0, 9.0), (50.0, 200.0), (95.0, 105.0), (1000.0, 1040.0), (0.5, 50.0)];
    let formats = ["Decimal", "PowerOfTenSuperscript", "ScientificE", "EngineeringSi", "AbsoluteDecimal"];
    let positive: &[(f64, f64)] = &[(1.0, 1000.0), (0.5, 8.0), (20.0, 90.0), (100.0, 104.0), (1e-6, 1e-2)];
    let signed: &[(f64, f64)] = &[(-1000.0, 1000.0), (0.0, 5.0), (-3.0, 40.0), (1e4, 1e6), (-0.4, 0.3)];
    let percent: &[(f64, f64)] = &[(1.0, 99.0), (0.1, 99.9), (20.0, 80.0), (96.0, 99.5)];
    let scales = [
        (Scale::Linear, lin),
        (Scale::Log10, log),
        (Scale::Log2, positive),
        (Scale::Ln, positive),
        (Scale::Reciprocal, positive),
        (Scale::Symlog, signed),
        (Scale::Asinh, signed),
        (Scale::Logit, percent),
    ];
    for (scale, ranges) in scales {
        for &(lo, hi) in ranges {
            let w = Window { scale, segs: vec![(lo, hi)] };
            let at = |t: f64| w.value_at(t * 100.0, 100.0).unwrap();
            for page in [Dir::Y, Dir::X] {
                let pts: Vec<f64> = [0.2, 0.5, 0.8].iter().map(|t| at(*t)).collect();
                let other = vec![1.0, 2.0, 3.0];
                let (xs, ys) = if page == Dir::Y { (other, pts) } else { (pts, other) };
                let mut s = Session::new();
                xy_table(&mut s, "d", &xs, &[vec![some(&ys)]]);
                graph(&mut s, "g", "d", None, Some("xy.scatter"));
                for f in formats {
                    let mut a = w.json();
                    a["tick_format"] = json!(f);
                    let mut p = json!({});
                    p[if page == Dir::Y { "y_axis" } else { "x_axis" }] = a;
                    axes(&mut s, "g", p);
                    let sc = scene(&s, "g");
                    r.cases += 1;
                    let case = format!("{f} {page:?} {scale:?} {lo}..{hi}");
                    if f == "AbsoluteDecimal" {
                        check_ticks_with(&mut r, &case, &sc, &w, page, |v| vec![v, -v]);
                    } else {
                        check_ticks(&mut r, &case, &sc, &w, page);
                    }
                }
            }
        }
    }
    r.finish("tick labels", &[]);
}

#[test]
fn series_that_look_different_get_their_own_legend_entry() {
    let mut r = Report::default();
    let marker = |shape: &str, fill: &str, c: usize| json!({ "shape": shape, "fill_mode": fill, "size_pt": 6.0, "fill_color": rgba(c), "stroke_color": rgba(c), "stroke_width_pt": 1.0 });
    let line = |dash: &str, c: usize| json!({ "kind": "PointToPoint", "dash_style": dash, "stroke_width_pt": 1.0, "color": rgba(c) });
    let looks: Vec<(&str, Value, Value)> = vec![
        ("red circle", marker("Circle", "Filled", 0), Value::Null),
        ("red square", marker("Square", "Filled", 0), Value::Null),
        ("open red circle", marker("Circle", "Open", 0), Value::Null),
        ("blue circle", marker("Circle", "Filled", 1), Value::Null),
        ("red circle on a line", marker("Circle", "Filled", 0), line("Solid", 0)),
        ("red circle on a dashed line", marker("Circle", "Filled", 0), line("Dashed", 0)),
    ];
    for (i, a) in looks.iter().enumerate() {
        for b in looks.iter().skip(i) {
            let mut s = Session::new();
            xy_table(&mut s, "d", &[1.0, 2.0, 3.0], &[vec![some(&[1.0, 2.0, 3.0])], vec![some(&[3.0, 5.0, 4.0])]]);
            graph(&mut s, "g", "d", None, Some("xy.scatter_line"));
            for (k, look) in [a, b].into_iter().enumerate() {
                ok_cmd(
                    &mut s,
                    "graph.setSeries",
                    json!({ "sheet_id": "g", "series_index": k, "legend_label": "Control",
                            "gdo": { "ScatterAndLine": { "marker": look.1, "line": look.2, "area_fill": null } } }),
                );
            }
            spec(&mut s, "g", json!({ "legend": { "visible": true, "position_pt": null, "bordered": false, "mode": "LegendOnly" } }));
            let sc = scene(&s, "g");
            r.cases += 1;
            let n = texts(&sc).iter().filter(|t| t.rich.plain_text() == "Control").count();
            let same = a.0 == b.0;
            if !same && n < 2 {
                r.push("LEGEND_MERGED", format!("{} and {}", a.0, b.0), format!("two looks share {n} legend entry"));
            }
            if n == 0 {
                r.push("LEGEND_MISSING", format!("{} and {}", a.0, b.0), "no legend entry at all");
            }
            // The same graph on a page whose panels share one legend.
            ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "preset": "double_column", "grid_template": [1, 2] }));
            ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": "g", "row": 0, "col": 0 }));
            ok_cmd(
                &mut s,
                "layout.setSpec",
                json!({ "sheet_id": "l", "spec": { "shared_legend": { "enabled": true, "merge": true, "unique": true } } }),
            );
            let page = layout_scene(&s, "l");
            r.cases += 1;
            let n = texts(&page).iter().filter(|t| t.rich.plain_text() == "Control").count();
            // `merge` may fold a symbol into the key that shows the same symbol on a line; two symbols
            // or two line styles may not share a key.
            let folds = a.1 == b.1 && (a.2.is_null() || b.2.is_null());
            if !same && !folds && n < 2 {
                r.push("SHARED_LEGEND_MERGED", format!("{} and {}", a.0, b.0), format!("two looks share {n} entry of the shared legend"));
            }
        }
    }
    r.finish("legend looks", &[]);
}

/// Strokes that belong to a legend: inside its box and not clipped to the plot.
fn legend_shapes(scene: &ChartScene) -> Vec<Shape> {
    let boxes: Vec<RectPt> = scene.inlay_bounds.iter().filter(|b| b.kind == curvebook_chart::SceneInlayKind::Legend).map(|b| b.bounds_pt).collect();
    shapes(scene)
        .into_iter()
        .filter(|s| {
            let b = s.bbox();
            s.clip.is_none()
                && boxes
                    .iter()
                    .any(|r| b.x >= r.x - 1.0 && b.y >= r.y - 1.0 && b.x + b.width <= r.x + r.width + 1.0 && b.y + b.height <= r.y + r.height + 1.0)
        })
        .collect()
}

#[test]
fn a_legend_shows_only_line_styles_that_the_plot_draws() {
    let mut r = Report::default();
    let column = ["col.scatter_bar", "col.bar_replicates", "col.aligned_dot", "col.before_after", "col.box_tukey", "col.violin"];
    let grouped = ["grouped.interleaved", "grouped.stacked", "grouped.superimposed", "grouped.aligned_dot"];
    for palette in ["MonochromePrint", "OkabeIto"] {
        for option in column.iter().chain(&grouped).chain(&["xy.scatter", "xy.scatter_line"]) {
            for restyle in ["as created", "connecting line", "marker and line"] {
                let mut s = Session::new();
                let vals: Vec<Col> = (0..4).map(|k| some(&[3.0 + f64::from(k), 5.0, 6.0 + f64::from(k), 8.0])).collect();
                if option.starts_with("col.") {
                    column_table(&mut s, "d", &vals);
                } else if option.starts_with("grouped.") {
                    grouped_table(&mut s, "d", &(0..4).map(|k| vec![vals[k].clone(), some(&[4.0, 6.0, 5.0, 7.0])]).collect::<Vec<_>>());
                } else {
                    xy_table(&mut s, "d", &[1.0, 2.0, 3.0, 4.0], &(0..4).map(|k| vec![vals[k].clone()]).collect::<Vec<_>>());
                }
                graph(&mut s, "g", "d", None, Some(option));
                spec(&mut s, "g", json!({ "palette": palette }));
                let line = json!({ "kind": "PointToPoint", "dash_style": "Solid", "stroke_width_pt": 1.0, "color": rgba(0) });
                let p = match restyle {
                    "connecting line" => json!({ "sheet_id": "g", "all_series": true, "connecting_line": line }),
                    "marker and line" => {
                        let m = json!({ "shape": "Circle", "fill_mode": "Filled", "size_pt": 6.0, "fill_color": rgba(0), "stroke_color": rgba(0), "stroke_width_pt": 1.0 });
                        json!({ "sheet_id": "g", "all_series": true, "gdo": { "ScatterAndLine": { "marker": m, "line": line, "area_fill": null } } })
                    }
                    _ => json!({ "sheet_id": "g", "all_series": true }),
                };
                if restyle != "as created" && s.execute("graph.setSeries", p).is_err() {
                    continue;
                }
                spec(&mut s, "g", json!({ "legend": { "visible": true, "position_pt": null, "bordered": false, "mode": "LegendOnly" } }));
                let sc = scene(&s, "g");
                r.cases += 1;
                let key_dashed = legend_shapes(&sc).iter().any(|x| x.dashed);
                let plot_dashed = data_shapes(&sc).iter().any(|x| x.dashed);
                if key_dashed && !plot_dashed {
                    r.push(
                        "LEGEND_UNDRAWN_STYLE",
                        format!("{option} {palette} restyled={restyle}"),
                        "the legend shows a dashed line that the plot does not draw",
                    );
                }
            }
        }
    }
    r.finish("legend line styles", &[]);
}

#[test]
fn every_series_is_named_or_the_reader_is_told() {
    let mut r = Report::default();
    for n in [2_usize, 5, 9, 16, 24, 40] {
        for bordered in [false, true] {
            let mut s = Session::new();
            let cols: Vec<Vec<Col>> = (0..n).map(|k| vec![some(&[1.0 + k as f64, 2.0 + k as f64, 3.0])]).collect();
            xy_table(&mut s, "d", &[1.0, 2.0, 3.0], &cols);
            graph(&mut s, "g", "d", None, Some("xy.scatter_line"));
            for k in 0..n {
                ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "series_index": k, "legend_label": format!("Strain {k:02}") }));
            }
            spec(&mut s, "g", json!({ "legend": { "visible": true, "position_pt": null, "bordered": bordered, "mode": "LegendOnly" } }));
            let sc = scene(&s, "g");
            r.cases += 1;
            let page = RectPt { x: 0.0, y: 0.0, width: sc.width_pt, height: sc.height_pt };
            let shown = (0..n)
                .filter(|k| {
                    texts(&sc).iter().any(|t| {
                        let p = t.anchor_pt;
                        t.rich.plain_text() == format!("Strain {k:02}") && p.x >= page.x && p.x <= page.width && p.y >= page.y && p.y <= page.height
                    })
                })
                .count();
            if shown < n && !sc.warnings.iter().any(|w| w.code.contains("legend")) {
                r.push(
                    "LEGEND_ENTRY_LOST",
                    format!("{n} series, bordered={bordered}"),
                    format!("{shown} of {n} names are on the page and no warning mentions it"),
                );
            }
        }
    }
    r.finish("legend entries", &[]);
}

/// Colours of a grouped figure stand for columns and the axis names the rows, so the legend is
/// needed even when both have the same names.
#[test]
fn a_grouped_figure_keeps_the_key_to_its_colours() {
    let mut r = Report::default();
    let sets: [&[&str]; 3] = [
        &["WT", "KO", "Het"],
        &["Vehicle control", "Compound A 10 mg", "Compound B 10 mg"],
        &["Untreated wild-type littermate control animals (n = 8)", "Low dose (5 mg/kg) treated animals (n = 8)", "High dose (n = 8)"],
    ];
    for option in ["grouped.interleaved", "grouped.stacked", "grouped.aligned_dot"] {
        for names in sets {
            for orientation in ["vertical", "horizontal"] {
                for (w, h) in [(252.0, 180.0), (200.0, 150.0), (360.0, 260.0)] {
                    let mut s = Session::new();
                    grouped_table(&mut s, "d", &(0..3).map(|k| vec![some(&[3.0 + f64::from(k), 5.0, 8.0])]).collect::<Vec<_>>());
                    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": names }));
                    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": names }));
                    graph(&mut s, "g", "d", None, Some(option));
                    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": orientation }));
                    spec(&mut s, "g", json!({ "canvas_size_pt": { "width": w, "height": h } }));
                    let sc = scene(&s, "g");
                    r.cases += 1;
                    if sc.warnings.iter().any(|w| w.code == "legend_omitted_repeats_axis") {
                        r.push(
                            "KEY_LOST",
                            format!("{option}, {orientation}, {names:?}, {w} x {h}"),
                            "the legend is left out, so nothing explains the colours",
                        );
                    }
                }
            }
        }
    }
    r.finish("key to the colours", &[]);
}

/// Wide logarithmic axes need no more than six decimals: the ticks are far apart.
#[test]
fn numbers_on_a_wide_log_axis_stay_short() {
    let mut r = Report::default();
    for (scale, lo, hi) in [(Scale::Log2, 1.0, 1e9), (Scale::Ln, 1e-4, 1e6), (Scale::Ln, 1.0, 3e5), (Scale::Log10, 1e-9, 1e3)] {
        let mut s = Session::new();
        xy_table(&mut s, "d", &[1.0, 2.0, 3.0], &[vec![some(&[2.0 * lo, (lo * hi).sqrt(), hi / 2.0])]]);
        graph(&mut s, "g", "d", None, Some("xy.scatter_line"));
        axes(&mut s, "g", json!({ "y_axis": Window::on(scale, &[(lo, hi)]).json() }));
        r.cases += 1;
        for (_, _, text) in tick_labels(&scene(&s, "g"), Dir::Y) {
            let decimals = text.split_once('.').map_or(0, |(_, d)| d.chars().take_while(char::is_ascii_digit).count());
            if decimals > 6 {
                r.push("LONG_NUMBER", format!("{scale:?} {lo} to {hi}"), format!("\"{text}\" has {decimals} decimals"));
            }
        }
    }
    r.finish("wide log axis", &[]);
}

/// When numbers are left out for lack of room, zero stays.
#[test]
fn a_crowded_axis_keeps_its_zero() {
    let mut r = Report::default();
    let mut thinned = 0;
    for (lo, hi) in [(-20.0, 140.0), (-30.0, 50.0), (-1000.0, 9000.0), (-0.3, 1.2)] {
        for (w, h) in [(252.0, 180.0), (120.0, 90.0), (90.0, 80.0)] {
            let mut s = Session::new();
            let mid = (lo + hi) / 2.0;
            xy_table(&mut s, "d", &[lo, mid, hi], &[vec![some(&[lo, mid, hi])]]);
            graph(&mut s, "g", "d", None, Some("xy.scatter"));
            axes(&mut s, "g", json!({ "x_axis": Window::lin(&[(lo, hi)]).json(), "y_axis": Window::lin(&[(lo, hi)]).json() }));
            spec(&mut s, "g", json!({ "canvas_size_pt": { "width": w, "height": h } }));
            let sc = scene(&s, "g");
            for page in [Dir::X, Dir::Y] {
                let labels = tick_labels(&sc, page);
                r.cases += 1;
                thinned += usize::from(labels.len() < 5);
                if !labels.iter().any(|l| l.0 == 0.0) {
                    r.push("NO_ZERO", format!("{lo} to {hi}, {w} x {h}, {page:?}"), format!("{labels:?}"));
                }
            }
        }
    }
    assert!(thinned > 0, "no axis was crowded, so this test checks nothing");
    r.finish("zero on a crowded axis", &[]);
}
