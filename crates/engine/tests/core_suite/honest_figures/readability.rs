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
                    behind.push((shape, *f));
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

type Build = fn(&mut Session);

/// Figures without a value axis that a window could crop.
const NO_AXIS: &[(&str, Build)] = &[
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
    match option.split('.').next().unwrap_or_default() {
        "col" => column_table(&mut s, "d", &cols),
        "grouped" => grouped_table(&mut s, "d", &nested),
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
        // More horizontal names than this do not fit in the height of the page.
        let counts: &[usize] = if option.ends_with("horizontal") { &[3, 4, 6, 7, 9] } else { &[3, 4, 6] };
        for &n in counts {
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
    for n in [4, 12, 24] {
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

/// Names beside a heatmap or under a tree stay apart when there are many of them.
#[test]
fn names_of_many_rows_and_columns_do_not_overlap() {
    let mut r = Report::default();
    for option in ["diag.heatmap", "diag.param_corr_heatmap", "diag.dendrogram"] {
        for (rows, cols) in [(9, 4), (30, 8), (60, 3), (60, 14), (110, 30)] {
            for angle in ["Horizontal0", "Angled45", "Vertical90"] {
                let mut s = Session::new();
                let names: Vec<String> = (0..cols).map(|c| format!("Treatment {}", c + 1)).collect();
                let vars: Vec<(&str, &str, Vec<Value>)> = names
                    .iter()
                    .enumerate()
                    .map(|(c, n)| {
                        (n.as_str(), "Continuous", (0..rows).map(|i| json!(((i * 7 + c * 5) % 23) as f64 + 0.1 * (i % 5) as f64)).collect())
                    })
                    .collect();
                super::mv_table(&mut s, "d", &vars);
                graph(&mut s, "g", "d", None, Some(option));
                if option != "diag.dendrogram" {
                    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "heatmap_labels": { "column_angle": angle } }));
                }
                r.cases += 1;
                let case = format!("{option}, {rows} rows, {cols} columns, {angle}");
                let sc = scene(&s, "g");
                check_text(&mut r, &case, &sc);
                // A name that has no room may be missing, but the figure says how many are.
                if option == "diag.heatmap" {
                    let drawn = texts(&sc).iter().filter(|t| t.rich.plain_text().starts_with("Treatment ")).count();
                    let said = sc
                        .warnings
                        .iter()
                        .find(|w| w.message.contains("column names are left out"))
                        .map_or(0, |w| w.message.split(' ').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0));
                    if drawn + said != cols {
                        r.push("SILENT_NAMES", case, format!("{drawn} of {cols} column names are drawn and {said} are announced as missing"));
                    }
                }
            }
        }
    }
    r.finish("many names", &[]);
}

/// Names are left out only when smaller type does not make room for them.
#[test]
fn a_heatmap_of_usual_size_shows_every_name() {
    let mut r = Report::default();
    for (cols, rows) in [(4, 6), (13, 6), (13, 14)] {
        for angle in ["angled_45", "horizontal_0", "vertical_90"] {
            let mut s = Session::new();
            let names: Vec<String> = (1..=cols).map(|k| format!("Marker {k}")).collect();
            // Long names of rows leave less width for the cells.
            let row_names: Vec<String> = (1..=rows).map(|k| format!("Recovery {k}")).collect();
            let value = |c: usize, i: usize| Some(((i * 7 + c * 13 + i * c) % 29) as f64);
            grouped_table(&mut s, "d", &(0..cols).map(|c| vec![(0..rows).map(|i| value(c, i)).collect()]).collect::<Vec<_>>());
            ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": names }));
            ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": row_names }));
            graph(&mut s, "g", "d", None, Some("diag.heatmap"));
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "heatmap_labels": { "column_angle": angle } }));
            let sc = scene(&s, "g");
            let case = format!("{cols} columns, {rows} rows, {angle}");
            r.cases += 1;
            check_text(&mut r, &case, &sc);
            let all: Vec<&String> = names.iter().chain(&row_names).collect();
            let drawn = texts(&sc).iter().filter(|t| all.contains(&&t.rich.plain_text())).count();
            if drawn != all.len() || sc.warnings.iter().any(|w| w.code == "heatmap_names_omitted") {
                r.push("NAME_MISSING", case, format!("{drawn} of {} names; warnings: {}", all.len(), warning_list(&sc)));
            }
        }
    }
    r.finish("usual heatmaps", &[]);
}

/// A group without its name cannot be identified, so names of many groups stand upright instead.
#[test]
fn names_of_many_groups_stand_upright_and_are_all_there() {
    let mut r = Report::default();
    for option in ["col.scatter_bar", "col.box_tukey", "grouped.interleaved"] {
        for n in [8, 12, 16, 20, 24] {
            let mut s = Session::new();
            let cols: Vec<Col> = (0..n).map(|k| some(&[3.0 + k as f64, 5.0, 6.0 + k as f64, 8.0])).collect();
            let names: Vec<String> = (1..=n).map(|k| format!("Group {k}")).collect();
            if option.starts_with("col") {
                column_table(&mut s, "d", &cols);
                ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": names }));
            } else {
                grouped_table(&mut s, "d", &[vec![(0..n).map(|k| Some(4.0 + k as f64)).collect()]]);
                ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": names }));
            }
            graph(&mut s, "g", "d", None, Some(option));
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "legend": { "visible": false } }));
            let sc = scene(&s, "g");
            let case = format!("{option}, {n} groups");
            r.cases += 1;
            check_text(&mut r, &case, &sc);
            for name in names.iter().filter(|name| !texts(&sc).iter().any(|t| t.rich.plain_text() == **name)) {
                r.push("NAME_MISSING", case.clone(), format!("{name} is not in the figure"));
            }
            // Names beside each other touch long before they overlap by as much as other texts may.
            let boxes: Vec<_> = texts(&sc).into_iter().filter(|t| names.contains(&t.rich.plain_text())).flat_map(line_boxes).collect();
            let touching = boxes.windows(2).filter(|w| overlap(&w[0], &w[1]) > 0.1).count();
            if touching > 0 {
                r.push("NAMES_TOUCH", case, format!("{touching} pairs of names touch"));
            }
        }
    }
    r.finish("many groups", &[]);
}

/// Black text on dark paper cannot be read, which the check before export has to say.
#[test]
fn the_figure_check_reports_text_on_dark_paper() {
    let mut r = Report::default();
    let paper = |v: u8| json!({ "r": v, "g": v, "b": v, "a": 255 });
    for (fill, is_dark) in [(Value::Null, false), (paper(255), false), (paper(200), false), (paper(128), false), (paper(60), true), (paper(0), true)]
    {
        for option in PRESETS {
            let mut s = long_names(option, 3, (252.0, 180.0), "Concentration (nmol/L)");
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "paper_fill": fill }));
            r.cases += 1;
            let said = preflight(&s).contains("text_on_dark_background");
            if said != is_dark {
                r.push("DARK_PAPER", format!("{option}, paper {fill}"), format!("reported: {said}"));
            }
        }
    }
    r.finish("dark paper", &[]);
}

/// Survival curves of `arms` groups, with the table of numbers at risk below.
fn survival(arms: usize) -> Session {
    let mut s = Session::new();
    let rows = arms * 8;
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": "survival", "cols": arms, "rows": rows }));
    let times: Vec<f64> = (0..rows).map(|r| 2.0 + ((r * 7) % 31) as f64).collect();
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "values": times }));
    let edits: Vec<Value> = (0..rows).map(|r| json!({ "row": r, "col": r % arms, "subcol": 0, "value": i32::from(r % 5 != 3) })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": (0..arms).map(|k| format!("Arm {}", k + 1)).collect::<Vec<_>>() }));
    graph(&mut s, "g", "d", None, Some("survival.km"));
    s
}

/// Names in the table of numbers at risk have the colour of their curve, but dark enough to read.
#[test]
fn a_survival_figure_with_many_groups_can_be_read() {
    let mut r = Report::default();
    for palette in ["Curvebook", "CurvebookBright", "OkabeIto", "ColorBrewerSet2", "ColorBrewerDark2", "MonochromePrint"] {
        for arms in [2, 4, 6] {
            let mut s = survival(arms);
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "spec": { "palette": palette } }));
            r.cases += 1;
            check_text(&mut r, &format!("{arms} arms, {palette}"), &scene(&s, "g"));
        }
    }
    r.finish("survival groups", &[]);
}

/// Numbers on the two sides of an axis break stay apart, and every part of the axis keeps one.
#[test]
fn numbers_beside_an_axis_break_do_not_touch() {
    let mut r = Report::default();
    for segs in [[(0.0, 100.0), (1000.0, 1200.0)], [(0.0, 10.0), (90.0, 110.0)], [(0.0, 6.0), (18.0, 32.0)], [(0.0, 0.05), (0.9, 1.0)]] {
        for (name, mut s) in [("survival", survival(2)), ("xy", long_names("xy.scatter_line", 2, (252.0, 180.0), "Y"))] {
            let w = Window::lin(&segs);
            axes(&mut s, "g", json!({ "x_axis": w.json() }));
            let sc = scene(&s, "g");
            let case = format!("{name}, {segs:?}");
            r.cases += 1;
            check_text(&mut r, &case, &sc);
            let labels = labels_and_legends::tick_labels(&sc, axis_window::Dir::X);
            for (lo, hi) in segs {
                if !labels.iter().any(|l| l.0 >= lo - 1e-9 && l.0 <= hi + 1e-9) {
                    r.push("NO_NUMBER", case.clone(), format!("the part from {lo} to {hi} has no number: {labels:?}"));
                }
            }
        }
    }
    r.finish("numbers beside a break", &[]);
}

/// Names of the rows and columns of a page stay apart.
#[test]
fn names_of_rows_and_columns_on_a_page_do_not_overlap() {
    let mut r = Report::default();
    let long = ["Wild-type littermates, 12 weeks", "Conditional knockout animals, 12 weeks old"];
    for names in [["WT", "KO"], long] {
        for (key, other) in [("row_labels", "col_labels"), ("col_labels", "row_labels")] {
            let mut s = long_names("xy.scatter_line", 2, (252.0, 180.0), "Y");
            ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "l", "title": "Figure", "grid_template": [2, 2] }));
            ok_cmd(&mut s, "layout.setSpec", json!({ "sheet_id": "l", "spec": { key: names, other: ["A", "B"] } }));
            for _ in 0..4 {
                ok_cmd(&mut s, "layout.addPanel", json!({ "sheet_id": "l", "kind": "graph", "graph_sheet_id": "g" }));
            }
            let sc = layout_scene(&s, "l");
            let case = format!("{key} {names:?}");
            assert!(texts(&sc).iter().any(|t| t.rich.plain_text() == names[1]), "{case}: not on the page");
            r.cases += 1;
            let mut found = Report::default();
            check_text(&mut found, &case, &sc);
            for (rule, case, detail) in found.violations.into_iter().filter(|v| names.iter().any(|n| v.2.contains(n))) {
                r.push(rule, case, detail);
            }
        }
    }
    r.finish("names on a page", &[]);
}

/// Horizontal groups with names of very different length: the legend below may not squeeze them.
#[test]
fn names_of_horizontal_groups_do_not_overlap() {
    let mut r = Report::default();
    for option in ["col.scatter_bar", "col.box_tukey", "col.bar_replicates"] {
        for n in [5, 7, 8] {
            let mut s = Session::new();
            let cols: Vec<Col> = (0..n).map(|k| some(&[3.0 + k as f64, 5.0, 6.0 + k as f64, 8.0])).collect();
            column_table(&mut s, "d", &cols);
            let names: Vec<String> = (0..n).map(|k| format!("Compound {} {}", k + 11, ["high dose 100 mg/kg", "low", "vehicle"][k % 3])).collect();
            ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": names }));
            graph(&mut s, "g", "d", None, Some(option));
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": "horizontal" }));
            let sc = scene(&s, "g");
            let case = format!("{option}, {n} names");
            r.cases += 1;
            check_text(&mut r, &case, &sc);
            for name in names.iter().filter(|n| !texts(&sc).iter().any(|t| t.rich.plain_text() == **n)) {
                r.push("NAME_LOST", case.clone(), format!("\"{name}\" is not in the figure"));
            }
        }
    }
    r.finish("horizontal names", &[]);
}

/// Two or three groups with long names, compared in a contingency or an estimation plot.
#[test]
fn names_of_compared_groups_fit_on_the_page() {
    let mut r = Report::default();
    for names in [["WT", "KO", "Het"], ["Untreated control mice", "High dose treated mice", "Low dose treated mice"]] {
        for orientation in ["vertical", "horizontal"] {
            for (w, h) in [(252.0, 180.0), (360.0, 260.0)] {
                for n in [0, 2, 3] {
                    let mut s = Session::new();
                    if n == 0 {
                        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": "contingency", "cols": 2, "rows": 3 }));
                        fill_cells(&mut s, "d", &[vec![some(&[12.0, 30.0, 4.0])], vec![some(&[25.0, 8.0, 17.0])]]);
                        ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": names }));
                        graph(&mut s, "g", "d", Some("contingency"), None);
                    } else {
                        column_table(&mut s, "d", &(0..n).map(|k| some(&[3.0 + k as f64, 5.0, 6.0, 8.0 + k as f64])).collect::<Vec<_>>());
                        ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": names[..n] }));
                        graph(&mut s, "g", "d", None, None);
                        ok_cmd(
                            &mut s,
                            "graph.setKind",
                            json!({ "sheet_id": "g", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }),
                        );
                    }
                    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": orientation }));
                    spec(&mut s, "g", json!({ "canvas_size_pt": { "width": w, "height": h } }));
                    r.cases += 1;
                    let kind = if n == 0 { "contingency" } else { "estimation" };
                    let case = format!("{kind}, {n} groups, {orientation}, {w} x {h}, {names:?}");
                    let sc = scene(&s, "g");
                    check_text(&mut r, &case, &sc);
                    for t in texts(&sc).iter().map(|t| t.rich.plain_text()).filter(|t| t.contains('\u{2026}')) {
                        r.push("TEXT_CUT", case.clone(), format!("{t:?} has lost a part"));
                    }
                }
            }
        }
    }
    r.finish("names of compared groups", &[]);
}

/// A gap statistic plot numbers as many cluster counts as have room.
#[test]
fn cluster_counts_under_a_gap_plot_do_not_overlap() {
    let mut r = Report::default();
    for k_max in [5, 10, 15] {
        for (w, h) in [(252.0, 180.0), (150.0, 110.0)] {
            let mut s = Session::new();
            let col = |f: &dyn Fn(f64) -> f64| (1..=k_max).map(|k| json!(f(f64::from(k)))).collect::<Vec<_>>();
            let cols = [("k", "Continuous", col(&|k| k)), ("Gap", "Continuous", col(&|k| 0.3 + 0.1 * k.ln())), ("SE", "Continuous", col(&|_| 0.02))];
            super::mv_table(&mut s, "d", &cols);
            graph(&mut s, "g", "d", None, Some("diag.gap_statistic"));
            spec(&mut s, "g", json!({ "canvas_size_pt": { "width": w, "height": h } }));
            r.cases += 1;
            check_text(&mut r, &format!("{k_max} counts, {w} x {h}"), &scene(&s, "g"));
        }
    }
    r.finish("cluster counts", &[]);
}
