//! Text in a figure can be read: it stands out from what is behind it, stays on the page and does
//! not run into other text.

use curvebook_chart::{FillPaint, TextAnchor};
use curvebook_palette::Rgba8;
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{RICH_TEXT_LINE_HEIGHT_MULT, RichText, measure_text_pt};

use super::axis_window::{FIGURES, POSITIVE_ONLY, positive_data};
use super::other_families::FAMILIES;
use super::*;

/// Corners of each line of the drawn text, turned with it.
fn line_boxes(t: &PositionedText) -> Vec<[PointPt; 4]> {
    let (sin, cos) = t.rotation_deg.to_radians().sin_cos();
    let line_box = |(i, line): (usize, &RichText)| {
        let width = measure_text_pt(line, t.font_size_pt).width_pt;
        let x0 = match t.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -width / 2.0,
            TextAnchor::End => -width,
        };
        // Capitals and digits fill about 0.72 em above the line; most labels have nothing below it.
        let down = i as f64 * t.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
        let up = down - 0.72 * t.font_size_pt;
        [(x0, up), (x0 + width, up), (x0 + width, down), (x0, down)]
            .map(|(x, y)| PointPt { x: t.anchor_pt.x + x * cos - y * sin, y: t.anchor_pt.y + x * sin + y * cos })
    };
    split_rich_text_lines(&t.rich).iter().enumerate().map(line_box).collect()
}

/// Overlap depth of two turned boxes: the smallest push that separates them.
fn overlap(a: &[PointPt; 4], b: &[PointPt; 4]) -> f64 {
    let mut depth = f64::INFINITY;
    for s in [a, b] {
        for i in 0..2 {
            let (nx, ny) = (s[i + 1].y - s[i].y, s[i].x - s[i + 1].x);
            let len = nx.hypot(ny);
            if len < 1e-9 {
                return 0.0;
            }
            let span = |q: &[PointPt; 4]| {
                q.iter().map(|p| (p.x * nx + p.y * ny) / len).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
            };
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            depth = depth.min(a1.min(b1) - a0.max(b0));
        }
    }
    depth
}

/// `top` painted on an opaque colour.
fn over(top: Rgba8, under: Rgba8) -> Rgba8 {
    let a = f64::from(top.a) / 255.0;
    let mix = |t: u8, u: u8| (f64::from(t) * a + f64::from(u) * (1.0 - a)).round() as u8;
    Rgba8 { r: mix(top.r, under.r), g: mix(top.g, under.g), b: mix(top.b, under.b), a: 255 }
}

fn check_text(r: &mut Report, case: &str, sc: &ChartScene) {
    let mut behind: Vec<(Shape, FillPaint)> = Vec::new();
    let mut boxes: Vec<(String, [PointPt; 4])> = Vec::new();
    let paper = sc.background.unwrap_or(Rgba8::WHITE);
    let mut paths = shapes(sc).into_iter();
    for prim in &sc.primitives {
        match prim {
            ScenePrimitive::Path { path, fill, .. } if !path.commands.is_empty() => {
                let Some(shape) = paths.next() else { continue };
                // A label may lie on a point symbol; only areas count as its background.
                if let Some(f) = fill.as_ref().filter(|_| !is_glyph(&shape)) {
                    behind.push((shape, f.clone()));
                }
            }
            ScenePrimitive::Text(t) => {
                let text = t.rich.plain_text();
                if text.trim().is_empty() {
                    continue;
                }
                for q in line_boxes(t) {
                    let mid = PointPt { x: (q[0].x + q[2].x) / 2.0, y: (q[0].y + q[2].y) / 2.0 };
                    let ground = behind.iter().filter(|(s, _)| s.contains(mid)).fold(paper, |under, (_, f)| over(f.color, under));
                    let ratio = over(t.color, ground).contrast_ratio(ground);
                    if ratio < 3.0 {
                        r.push("TEXT_FAINT", case, format!("\"{text}\" has a contrast of {ratio:.1} to 1 against {ground:?}"));
                    }
                    if q.iter().any(|p| p.x < -1.5 || p.y < -1.5 || p.x > sc.width_pt + 1.5 || p.y > sc.height_pt + 1.5) {
                        r.push("TEXT_OFF_PAGE", case, format!("\"{text}\" runs off the page"));
                    }
                    boxes.push((text.clone(), q));
                }
            }
            _ => {}
        }
    }
    for (i, (a, qa)) in boxes.iter().enumerate() {
        for (b, qb) in &boxes[..i] {
            let depth = overlap(qa, qb);
            if depth > 1.5 {
                r.push("TEXT_OVERLAP", case, format!("\"{b}\" and \"{a}\" overlap by {depth:.1} pt"));
            }
        }
    }
}

/// Figures without a value axis that a window could crop.
const NO_AXIS: &[(&str, fn(&mut Session))] = &[
    ("heatmap", |s| {
        matrix(s);
        ok_cmd(s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "diagnostic", "option_id": "diag.heatmap" }));
    }),
    ("correlation matrix", |s| {
        matrix(s);
        ok_cmd(s, "stats.run", json!({ "sheet_id": "res", "source_sheet_id": "d", "kind": "correlation" }));
        ok_cmd(s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "res", "kind": "diagnostic", "option_id": "diag.heatmap" }));
    }),
    ("dendrogram", |s| {
        matrix(s);
        ok_cmd(s, "stats.run", json!({ "sheet_id": "res", "source_sheet_id": "d", "kind": "clustering" }));
        ok_cmd(s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "res", "kind": "dendrogram" }));
    }),
    ("donut", |s| parts(s, "parts.donut")),
    ("pie", |s| parts(s, "parts.pie")),
    ("stacked fraction bar", |s| parts(s, "parts.stacked_bar")),
];

fn matrix(s: &mut Session) {
    let col = |k: usize| (0..9).map(|i| json!(((i * 7 + k * 5) % 11) as f64 - 4.0 + 0.3 * k as f64)).collect::<Vec<_>>();
    mv_table(
        s,
        "d",
        &[("Alpha", "Continuous", col(0)), ("Beta", "Continuous", col(1)), ("Gamma", "Continuous", col(2)), ("Delta", "Continuous", col(3))],
    );
}

fn parts(s: &mut Session, option: &str) {
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "d", "kind": "parts_of_whole", "cols": 1, "rows": 6 }));
    ok_cmd(
        s,
        "table.setRowTitles",
        json!({ "sheet_id": "d", "titles": ["Neurons", "Astrocytes", "Microglia", "Pericytes", "Endothelium", "Other"] }),
    );
    fill_cells(s, "d", &[vec![some(&[48.0, 22.0, 14.0, 9.0, 5.0, 2.0])]]);
    graph(s, "g", "d", None, Some(option));
}

const PRESETS: &[&str] =
    &["col.scatter_bar", "col.box_tukey", "col.bar_replicates, horizontal", "grouped.interleaved", "grouped.stacked", "xy.scatter_line"];

/// A figure with `n` data sets that carry long names.
fn long_names(option: &str, n: usize, page: (f64, f64), y_title: &str) -> Session {
    let mut s = Session::new();
    let names = |n: usize| (0..n).map(|k| format!("Treatment arm {} high dose", k + 1)).collect::<Vec<_>>();
    let cols: Vec<Col> = (0..n).map(|k| some(&[3.0 + k as f64, 5.0, 6.0 + k as f64, 8.0])).collect();
    let nested: Vec<Vec<Col>> = cols.iter().map(|c| vec![c.clone()]).collect();
    match &option[..3] {
        "col" => column_table(&mut s, "d", &cols),
        "gro" => grouped_table(&mut s, "d", &nested),
        _ => xy_table(&mut s, "d", &[1.0, 2.0, 3.0, 4.0], &nested),
    }
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": names(n) }));
    if option.starts_with("gro") {
        ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": names(4) }));
    }
    graph(&mut s, "g", "d", None, Some(option.split(',').next().unwrap()));
    if option.ends_with("horizontal") {
        ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "horizontal" }));
    }
    axes(&mut s, "g", json!({ "y_axis": { "title": y_title } }));
    spec(&mut s, "g", json!({ "title": "Concentration after the first dose", "canvas_size_pt": { "width": page.0, "height": page.1 } }));
    s
}

#[test]
fn long_names_fit_on_a_page_of_the_usual_size() {
    let mut r = Report::default();
    for option in PRESETS {
        for n in [3, 4, 6] {
            let s = long_names(option, n, (252.0, 180.0), "Concentration (nmol/L)");
            r.cases += 1;
            check_text(&mut r, &format!("{option}, {n} long names"), &scene(&s, "g"));
        }
    }
    r.finish("long names", &[]);
}

/// So much text cannot fit on a small page; the check before export has to say so.
#[test]
fn the_figure_check_reports_text_that_cannot_be_read() {
    let mut r = Report::default();
    for n in [4, 12] {
        for option in PRESETS {
            for page in [(252.0, 180.0), (150.0, 110.0)] {
                let case = format!("{option}, {n} long names, {page:?}");
                let s = long_names(option, n, page, "Plasma concentration of the free drug (nmol/L)");
                let mut found = Report::default();
                check_text(&mut found, &case, &scene(&s, "g"));
                let issues = preflight(&s);
                r.cases += 1;
                for (rule, code) in [("TEXT_OFF_PAGE", "text_outside_canvas"), ("TEXT_OVERLAP", "text_overlap")] {
                    if let Some(v) = found.violations.iter().find(|v| v.0 == rule)
                        && !issues.contains(code)
                    {
                        r.push(rule, &case, format!("{}, and the figure check does not say so", v.2));
                    }
                }
            }
        }
    }
    r.finish("figure check", &[]);
}

fn preflight(s: &Session) -> String {
    let doc = s.document();
    format!("{:?}", curvebook_chart::preflight_check_scene(&curvebook_chart::compile_graph(doc.graph_sheet(&"g".into()).unwrap(), doc).unwrap()))
}

/// Numbers along an axis are left out before they touch.
#[test]
fn axis_numbers_do_not_touch_on_a_short_axis() {
    let mut r = Report::default();
    for option in ["col.scatter_bar", "col.bar_replicates, horizontal", "xy.scatter_line"] {
        for top in [1.0, 9.0, 1234.0, 0.0031] {
            for page in [(90.0, 180.0), (120.0, 90.0), (252.0, 75.0), (252.0, 180.0)] {
                let mut s = Session::new();
                let col = some(&[top * 0.2, top * 0.5, top * 0.7, top]);
                if option.starts_with("col") {
                    column_table(&mut s, "d", &[col.clone(), col]);
                } else {
                    xy_table(&mut s, "d", &[top, 2.0 * top, 3.0 * top, 4.0 * top], &[vec![col]]);
                }
                graph(&mut s, "g", "d", None, Some(option.split(',').next().unwrap()));
                if option.ends_with("horizontal") {
                    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "horizontal" }));
                }
                spec(&mut s, "g", json!({ "canvas_size_pt": { "width": page.0, "height": page.1 } }));
                let sc = scene(&s, "g");
                let numbers: Vec<(String, [PointPt; 4])> = texts(&sc)
                    .into_iter()
                    .filter(|t| t.rich.plain_text().replace(',', "").parse::<f64>().is_ok())
                    .flat_map(|t| line_boxes(t).into_iter().map(|q| (t.rich.plain_text(), q)))
                    .collect();
                r.cases += 1;
                for (i, (a, qa)) in numbers.iter().enumerate() {
                    for (b, qb) in &numbers[..i] {
                        if overlap(qa, qb) > 0.3 {
                            r.push("NUMBERS_TOUCH", format!("{option}, values up to {top}, {page:?}"), format!("\"{b}\" and \"{a}\""));
                        }
                    }
                }
            }
        }
    }
    r.finish("axis numbers", &[]);
}

#[test]
fn text_in_every_graph_family_can_be_read() {
    let mut r = Report::default();
    let papers = [Value::Null, json!({ "r": 255, "g": 251, "b": 235, "a": 255 }), json!({ "r": 241, "g": 245, "b": 249, "a": 255 })];
    let d = &positive_data()[0];
    for f in FIGURES.iter().chain(POSITIVE_ONLY) {
        let mut s = Session::new();
        (f.build)(&mut s, d);
        r.cases += 1;
        check_text(&mut r, f.name, &scene(&s, "g"));
    }
    for f in FAMILIES {
        let mut s = Session::new();
        (f.build)(&mut s);
        for paper in &papers {
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "paper_fill": paper }));
            r.cases += 1;
            check_text(&mut r, f.name, &scene(&s, "g"));
        }
    }
    for (name, build) in NO_AXIS {
        let mut s = Session::new();
        build(&mut s);
        for paper in &papers {
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "paper_fill": paper }));
            r.cases += 1;
            check_text(&mut r, name, &scene(&s, "g"));
        }
    }
    r.finish("readable text", &[]);
}
