//! An axis that cuts off something drawn from the data says so, whatever shape shows the data.

use super::axis_window::{Dir, FIGURES, positive_data};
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
    let Some((lo, hi)) = auto_range(&scene(s, "g"), page) else { return };
    let set = |s: &mut Session, w: &Window| {
        let mut p = json!({});
        p[key] = w.json();
        axes(s, "g", p);
        scene(s, "g")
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
