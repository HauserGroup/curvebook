//! An axis that cuts off something drawn from the data says so, whatever shape shows the data.

use super::axis_window::{Dir, FIGURES, positive_data};
use super::estimation_panels::value_panel;
use super::other_families::{FAMILIES, auto_range};
use super::*;

/// Families that show data only as symbols, so that every line in them is a reference line.
const LINES_ARE_REFERENCES: &[&str] =
    &["volcano", "homoscedasticity", "QQ", "Bland-Altman", "residual", "actual vs predicted", "PCA biplot", "gap statistic"];

/// Data values at the two ends of everything drawn from the data along the value axis.
///
/// The end of an area that lies nearer to zero is its baseline, which is not a data value.
fn drawn_ends(scene: &ChartScene, axis: &Window, page: Dir, only_symbols: bool) -> Vec<f64> {
    let pr = scene.plot_rect_pt;
    let (start, len) = if page == Dir::Y { (pr.y + pr.height, pr.height) } else { (pr.x, pr.width) };
    let value = |pt: f64| axis.value_at(if page == Dir::Y { start - pt } else { pt - start }, len);
    let mut out = Vec::new();
    for s in data_shapes(scene) {
        if is_glyph(&s) {
            let c = s.centre();
            out.extend(value(if page == Dir::Y { c.y } else { c.x }));
            continue;
        }
        if only_symbols {
            continue;
        }
        let Some(b) = s.visible_bbox() else { continue };
        // A line across the whole plot marks one value on the axis, such as no difference.
        let (thin, long, full) = if page == Dir::Y { (b.height, b.width, pr.width) } else { (b.width, b.height, pr.height) };
        if !s.filled && thin < 0.01 && long > 0.98 * full {
            continue;
        }
        let ends = if page == Dir::Y { [b.y, b.y + b.height] } else { [b.x, b.x + b.width] };
        let ends: Vec<f64> = ends.iter().filter_map(|p| value(*p)).collect();
        if s.filled || s.closed {
            out.extend(ends.into_iter().max_by(|a, b| a.abs().total_cmp(&b.abs())));
        } else {
            out.extend(ends);
        }
    }
    out
}

fn check(r: &mut Report, name: &str, s: &mut Session, key: &str, page: Dir) {
    let Some((lo, hi)) = auto_range(&value_panel(name, scene(s, "g")), page) else { return };
    let set = |s: &mut Session, w: &Window| {
        let mut p = json!({});
        p[key] = w.json();
        axes(s, "g", p);
        value_panel(name, scene(s, "g"))
    };
    let wide = Window::lin(&[(lo, hi)]);
    let base = set(s, &wide);
    let ends = drawn_ends(&base, &wide, page, LINES_ARE_REFERENCES.iter().any(|n| name.starts_with(n)));
    let (min, max) = ends.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let span = max - min;
    let quiet = warning_list(&base);
    for (from, to) in [(min - 0.02 * span, max - 0.04 * span), (min - 0.02 * span, max - 0.12 * span), (min + 0.04 * span, max + 0.02 * span)] {
        let round = |v: f64| format!("{v:.3e}").parse::<f64>().unwrap();
        let w = Window::lin(&[(round(from.max(lo)), round(to.min(hi)))]);
        let sc = set(s, &w);
        r.cases += 1;
        let (a, b) = w.segs[0];
        let cut = ends.iter().filter(|v| **v < a - 0.01 * span || **v > b + 0.01 * span).count();
        let ignored = sc.warnings.iter().any(|w| w.code.starts_with("estimation_plot_axis_settings_ignored"));
        if cut > 0 && !ignored && !says_data_missing(&sc) {
            let detail =
                format!("{cut} ends of bars, lines or symbols lie beyond the axis; warnings: [{}], before the cut: [{quiet}]", warning_list(&sc));
            r.push("SILENT_CUT", format!("{name} | {key} {:.3?}", w.segs), detail);
        }
    }
}

#[test]
fn an_axis_that_cuts_off_data_says_so() {
    let mut r = Report::default();
    for f in FIGURES {
        for d in &positive_data() {
            let mut s = Session::new();
            (f.build)(&mut s, d);
            check(&mut r, &format!("{} | {}", f.name, d.name), &mut s, f.key.key(), f.page);
        }
    }
    for f in FAMILIES {
        for &(key, page) in f.axes {
            let mut s = Session::new();
            (f.build)(&mut s);
            check(&mut r, f.name, &mut s, key, page);
        }
    }
    r.finish("data cut by the axis", &[]);
}

/// The message about a centre that the axis does not show names the group and its own value.
#[test]
fn a_hidden_centre_is_named_with_its_own_value() {
    let mut r = Report::default();
    let mut case = |name: &str, s: &mut Session, w: &Window, want: [&str; 2]| {
        axes(s, "g", json!({ "y_axis": w.json() }));
        let sc = scene(s, "g");
        r.cases += 1;
        if !sc.warnings.iter().any(|w| want.iter().all(|t| w.message.contains(t))) {
            r.push("CENTRE_NOT_NAMED", format!("{name} {:?}", w.segs), format!("no message with {want:?}: {:?}", sc.warnings));
        }
    };
    let broken = Window::lin(&[(0.0, 20.0), (40.0, 80.0)]);
    for option in ["col.box_tukey", "col.raincloud"] {
        let mut s = Session::new();
        column_table(&mut s, "d", &[some(&[5.0, 10.0, 30.0, 60.0, 70.0]), some(&[8.0, 12.0, 15.0, 50.0, 60.0])]);
        ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "d", "titles": ["Control", "Treated"] }));
        graph(&mut s, "g", "d", None, Some(option));
        case(option, &mut s, &broken, ["'Control'", "(30)"]);
    }
    let mut s = Session::new();
    grouped_table(&mut s, "d", &[vec![some(&[8.0, 20.0, 3.0])], vec![some(&[14.0, 5.0, 30.0])], vec![some(&[6.0, 17.0, 9.0])]]);
    graph(&mut s, "g", "d", None, Some("grouped.stacked"));
    case("grouped.stacked", &mut s, &Window::lin(&[(0.0, 12.0)]), ["(6)", "in its stack"]);
    case("grouped.stacked", &mut s, &Window::lin(&[(0.0, 24.0), (32.0, 50.0)]), ["(6)", "in its stack"]);
    r.finish("hidden centres", &[]);
}
