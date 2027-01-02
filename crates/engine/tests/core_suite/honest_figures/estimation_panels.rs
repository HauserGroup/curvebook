//! An estimation plot with two panels: axis limits crop the panel with the values, and the panel with
//! the differences stays as it is.

use super::axis_window::{Allowed, Dir, compare};
use super::*;

/// The families of `other_families` that are drawn with two panels.
const TWO_PANELS: &[&str] = &["estimation plot, horizontal", "estimation plot, 4 groups", "estimation plot, 3 paired groups"];

/// The figure, or for a family with two panels the panel that the value axis belongs to.
pub(super) fn value_panel(name: &str, sc: ChartScene) -> ChartScene {
    if TWO_PANELS.contains(&name) { panel(&sc, true) } else { sc }
}

/// The part of a figure inside one panel. The panels are told apart by the clip of their symbols.
fn panel(sc: &ChartScene, first: bool) -> ChartScene {
    let clips =
        || sc.primitives.iter().filter_map(|p| if let ScenePrimitive::Path { clip: Some(c), fill: Some(_), .. } = p { Some(*c) } else { None });
    let rect = if first { clips().next() } else { clips().last() }.expect("a symbol with a clip");
    let inside = |c: &RectPt| {
        c.x >= rect.x - 0.01 && c.y >= rect.y - 0.01 && c.x + c.width <= rect.x + rect.width + 0.01 && c.y + c.height <= rect.y + rect.height + 0.01
    };
    let mut out = sc.clone();
    out.plot_rect_pt = rect;
    let beside = |p: PointPt| (p.x >= rect.x && p.x <= rect.x + rect.width) || (p.y >= rect.y - 3.0 && p.y <= rect.y + rect.height + 6.0);
    out.primitives.retain(|p| match p {
        ScenePrimitive::Path { clip: Some(c), .. } => inside(c),
        ScenePrimitive::Text(t) => beside(t.anchor_pt),
        _ => false,
    });
    out
}

#[test]
fn axis_limits_crop_only_the_panel_with_the_values() {
    let mut r = Report::default();
    let cols = [[12.0, 31.0, 22.0, 17.0, 26.0, 38.0], [17.0, 22.0, 33.0, 31.0, 29.0, 46.0], [30.0, 38.0, 16.0, 38.0, 38.0, 40.0]];
    for paired in [false, true] {
        for (orientation, key, page) in [("vertical", "y_axis", Dir::Y), ("horizontal", "x_axis", Dir::X)] {
            let mut s = Session::new();
            column_table(&mut s, "d", &cols.map(|c| some(&c)));
            graph(&mut s, "g", "d", None, Some("diag.estimation_plot"));
            let mode = if paired { json!({ "comparison_mode": "PairedRepeated", "paired_lines": true }) } else { json!({}) };
            ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g", "orientation": orientation, "estimation": mode }));
            let mut draw = |w: &Window| {
                axes(&mut s, "g", json!({ key: w.json() }));
                scene(&s, "g")
            };
            let wide = Window::lin(&[(0.0, 60.0)]);
            let base = draw(&wide);
            for w in [
                Window::lin(&[(15.0, 50.0)]),
                Window::lin(&[(0.0, 30.0)]),
                Window::lin(&[(0.0, 24.0), (34.0, 60.0)]),
                Window::on(Scale::Log10, &[(10.0, 50.0)]),
            ] {
                let sc = draw(&w);
                let case = format!("paired {paired}, {orientation}, {:?} {:?}", w.scale, w.segs);
                r.cases += 1;
                if w.scale == Scale::Linear {
                    // The gap in the line beside a group is as long on every axis, so it may differ there.
                    for (rule, detail) in compare(&panel(&base, true), &wide, &panel(&sc, true), &w, page, true, &Allowed::default()) {
                        r.push(rule, case.clone(), detail);
                    }
                }
                let hidden = cols.iter().flatten().filter(|v| !w.shows(**v)).count();
                if (hidden > 0) != says_data_missing(&sc) {
                    r.push("SILENT_OMISSION", case.clone(), format!("{hidden} values are off the axis; warnings: {}", warning_list(&sc)));
                }
                let glyphs = |sc: &ChartScene| shapes(sc).iter().filter(|x| is_glyph(x)).count();
                let drawn = glyphs(&panel(&sc, true));
                if drawn != 18 - hidden {
                    r.push("LOST_SYMBOL", case.clone(), format!("{drawn} symbols for {} visible values", 18 - hidden));
                }
                let heights = |sc: &ChartScene| {
                    let p = panel(sc, false);
                    let along = |c: PointPt| if page == Dir::Y { c.y - p.plot_rect_pt.y } else { c.x - p.plot_rect_pt.x };
                    shapes(&p).iter().filter(|x| is_glyph(x)).map(|x| format!("{:.1}", along(x.centre()))).collect::<Vec<_>>()
                };
                if page == Dir::Y && heights(&sc) != heights(&base) {
                    r.push("DIFFERENCES_MOVED", case, format!("{:?} instead of {:?}", heights(&sc), heights(&base)));
                }
            }
            // Limits for the groups have no meaning here, and the figure says that it ignores them.
            let groups_key = if key == "y_axis" { "x_axis" } else { "y_axis" };
            axes(&mut s, "g", json!({ groups_key: Window::lin(&[(0.0, 1.5)]).json() }));
            r.cases += 1;
            if !scene(&s, "g").warnings.iter().any(|w| w.code == "estimation_plot_axis_settings_ignored") {
                r.push("SILENTLY_IGNORED", format!("paired {paired}, {orientation}"), "limits of the group axis are ignored without a warning");
            }
        }
    }
    r.finish("estimation panels", &[]);
}
