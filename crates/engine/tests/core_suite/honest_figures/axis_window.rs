//! Changing the axis window may only crop a figure. The same figure is drawn on a wide axis and on
//! a narrow or broken one. Inside the visible window both must show the same marks at the same
//! values, and points that drop out must be announced.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    X,
    Y,
}

impl Dir {
    pub const fn key(self) -> &'static str {
        match self {
            Self::X => "x_axis",
            Self::Y => "y_axis",
        }
    }
}

/// A figure plus the axis that is windowed in the test.
pub(super) struct Figure {
    pub name: &'static str,
    pub build: fn(&mut Session, &Data),
    /// Axis spec key that is changed, and the direction it has on the page.
    pub key: Dir,
    pub page: Dir,
    /// Point symbols may move across the value axis to avoid each other (swarms and jitter).
    swarm: bool,
}

/// Values used by all figures: a few groups with very different levels.
#[derive(Debug, Clone)]
pub struct Data {
    pub name: String,
    pub groups: Vec<Vec<f64>>,
    pub xs: Vec<f64>,
}

/// Small deterministic generator (numerical recipes LCG), so failures repeat.
pub struct Lcg(u64);

impl Lcg {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }
    pub fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as f64) / f64::from(1_u32 << 31)
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + self.unit() * (hi - lo)
    }
}

pub(super) fn positive_data() -> Vec<Data> {
    let mut out = vec![Data {
        name: String::from("means 5, 50, 6, 80"),
        groups: vec![
            vec![4.0, 5.0, 6.0, 5.0, 5.0],
            vec![42.0, 50.0, 58.0, 49.0, 51.0],
            vec![5.0, 6.0, 7.0, 6.5, 5.5],
            vec![72.0, 80.0, 88.0, 79.0, 81.0],
        ],
        xs: vec![5.0, 20.0, 45.0, 70.0, 90.0],
    }];
    // Error bars long enough to cross a break.
    out.push(Data {
        name: String::from("wide spread"),
        groups: vec![
            vec![1.0, 1.0, 1.0, 1.0, 60.0],
            vec![5.0, 5.0, 30.0, 5.0, 5.0],
            vec![60.0, 70.0, 20.0, 90.0, 95.0],
            vec![40.0, 45.0, 50.0, 2.0, 98.0],
        ],
        xs: vec![5.0, 20.0, 45.0, 70.0, 90.0],
    });
    let mut rng = Lcg::new(20_270_101);
    for k in 0..3 {
        let groups = (0..4)
            .map(|_| {
                let m = rng.range(8.0, 85.0);
                (0..5).map(|_| (m + rng.range(-7.0, 7.0)).clamp_or_lo(1.0, 98.0)).collect()
            })
            .collect();
        let xs = (0..5).map(|i| f64::from(i) * 18.0 + rng.range(4.0, 16.0)).collect();
        out.push(Data { name: format!("random {k}"), groups, xs });
    }
    out
}

fn signed_data() -> Vec<Data> {
    let mut out = vec![Data {
        name: String::from("means -60, 30, -90, 70"),
        groups: vec![
            vec![-55.0, -60.0, -65.0, -61.0, -59.0],
            vec![25.0, 30.0, 35.0, 31.0, 29.0],
            vec![-85.0, -90.0, -95.0, -91.0, -89.0],
            vec![65.0, 70.0, 75.0, 71.0, 69.0],
        ],
        xs: vec![5.0, 20.0, 45.0, 70.0, 90.0],
    }];
    let mut rng = Lcg::new(7);
    for k in 0..2 {
        let groups = (0..4)
            .map(|_| {
                let m = rng.range(-85.0, 85.0);
                (0..5).map(|_| m + rng.range(-8.0, 8.0)).collect()
            })
            .collect();
        out.push(Data { name: format!("signed random {k}"), groups, xs: vec![8.0, 24.0, 41.0, 66.0, 93.0] });
    }
    out
}

fn cols(d: &Data) -> Vec<Col> {
    d.groups.iter().map(|g| some(g)).collect()
}

/// Two XY series with three replicates, whose centres walk through the group levels.
fn xy_reps(d: &Data) -> Vec<Vec<Col>> {
    let level = |r: usize, k: usize| d.groups[r % 4][k % 5];
    (0..2).map(|c| (0..3).map(|k| (0..5).map(|r| Some(level(r + c, k))).collect()).collect()).collect()
}

fn column_fig(s: &mut Session, d: &Data, option: &str) {
    column_table(s, "d", &cols(d));
    graph(s, "g", "d", None, Some(option));
}

fn horizontal(s: &mut Session) {
    spec(s, "g", json!({ "orientation": "Horizontal" }));
}

fn grouped_fig(s: &mut Session, d: &Data, option: &str) {
    let g: Vec<Vec<Col>> = (0..2).map(|c| (0..3).map(|k| (0..2).map(|r| Some(d.groups[2 * c + r][k])).collect()).collect()).collect();
    grouped_table(s, "d", &g);
    graph(s, "g", "d", None, Some(option));
}

fn xy_fig(s: &mut Session, d: &Data, metric: &str) {
    xy_table(s, "d", &d.xs, &xy_reps(d));
    graph(s, "g", "d", None, Some("xy.scatter_line"));
    ok_cmd(s, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "y_error_bars": { "metric": metric } }));
}

fn survival_fig(s: &mut Session, d: &Data) {
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "d", "kind": "survival", "cols": 2, "rows": 10 }));
    let times: Vec<f64> = d.groups.iter().take(2).flatten().map(|v| v.abs().max(1.0)).collect();
    ok_cmd(s, "table.setXCells", json!({ "sheet_id": "d", "values": times }));
    let edits: Vec<Value> = (0..10).map(|r| json!({ "row": r, "col": r % 2, "subcol": 0, "value": if r % 4 == 3 { 0 } else { 1 } })).collect();
    ok_cmd(s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    graph(s, "g", "d", None, Some("survival.km"));
}

fn hist_fig(s: &mut Session, d: &Data, option: &str, gaussian: bool) {
    let all: Vec<f64> = d.groups.iter().flatten().copied().collect();
    column_table(s, "d", &[some(&all)]);
    graph(s, "g", "d", None, Some(option));
    let mut h = json!({ "show_gaussian_overlay": gaussian });
    h["binning_rule"] = json!({ "ExplicitWidth": { "width": 10.0 } });
    spec(s, "g", json!({ "histogram": h }));
}

fn bubble_fig(s: &mut Session, d: &Data) {
    let n = 12;
    let x: Vec<Value> = (0..n).map(|i| json!(d.groups[i % 4][i % 5])).collect();
    let y: Vec<Value> = (0..n).map(|i| json!(d.groups[(i + 1) % 4][(i * 2) % 5])).collect();
    mv_table(s, "d", &[("Length", "Continuous", x), ("Weight", "Continuous", y)]);
    graph(s, "g", "d", None, Some("mv.bubble"));
}

fn mv_groups_fig(s: &mut Session, d: &Data, gdo: Option<Value>) {
    let mut g = Vec::new();
    let mut y = Vec::new();
    for (i, vals) in d.groups.iter().enumerate() {
        for v in vals {
            g.push(json!(format!("G{}", i + 1)));
            y.push(json!(v));
        }
    }
    mv_table(s, "d", &[("Group", "Categorical", g), ("Weight", "Continuous", y)]);
    graph(s, "g", "d", None, Some("mv.bubble"));
    if let Some(gdo) = gdo {
        // The look of a groups figure lives in its encoding, not in a series.
        let mut enc = serde_json::to_value(&gs(s, "g").spec.multivariate).unwrap();
        let mode = enc.pointer_mut("/plot_mode/CategoricalSummary/gdo").expect("a groups figure has a categorical summary");
        *mode = gdo;
        spec(s, "g", json!({ "multivariate": enc }));
    }
}

fn threshold_fig(s: &mut Session, d: &Data) {
    xy_table(s, "d", &d.xs, &[vec![some(&d.groups[1])]]);
    graph(s, "g", "d", None, Some("xy.scatter"));
}

pub(super) const FIGURES: &[Figure] = &[
    Figure { name: "xy line with SD", build: |s, d| xy_fig(s, d, "sd"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "xy line with range", build: |s, d| xy_fig(s, d, "range"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "xy line with SD, X window", build: |s, d| xy_fig(s, d, "sd"), key: Dir::X, page: Dir::X, swarm: true },
    Figure { name: "column scatter bar", build: |s, d| column_fig(s, d, "col.scatter_bar"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column bar", build: |s, d| column_fig(s, d, "col.bar_replicates"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column box tukey", build: |s, d| column_fig(s, d, "col.box_tukey"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column box min-max", build: |s, d| column_fig(s, d, "col.box_whisker"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column violin", build: |s, d| column_fig(s, d, "col.violin"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column raincloud", build: |s, d| column_fig(s, d, "col.raincloud"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column dots", build: |s, d| column_fig(s, d, "col.aligned_dot"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "column before-after", build: |s, d| column_fig(s, d, "col.before_after"), key: Dir::Y, page: Dir::Y, swarm: false },
    Figure {
        name: "column bar, horizontal",
        build: |s, d| {
            column_fig(s, d, "col.bar_replicates");
            horizontal(s);
        },
        key: Dir::X,
        page: Dir::X,
        swarm: true,
    },
    Figure {
        name: "column box, horizontal",
        build: |s, d| {
            column_fig(s, d, "col.box_tukey");
            horizontal(s);
        },
        key: Dir::X,
        page: Dir::X,
        swarm: true,
    },
    Figure { name: "grouped interleaved", build: |s, d| grouped_fig(s, d, "grouped.interleaved"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "grouped superimposed", build: |s, d| grouped_fig(s, d, "grouped.superimposed"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "grouped dots", build: |s, d| grouped_fig(s, d, "grouped.aligned_dot"), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure { name: "bubble, Y window", build: bubble_fig, key: Dir::Y, page: Dir::Y, swarm: false },
    Figure { name: "bubble, X window", build: bubble_fig, key: Dir::X, page: Dir::X, swarm: false },
    Figure { name: "mv groups", build: |s, d| mv_groups_fig(s, d, None), key: Dir::Y, page: Dir::Y, swarm: true },
    Figure {
        name: "mv groups with line",
        build: |s, d| {
            mv_groups_fig(
                s,
                d,
                Some(json!({ "ScatterAndLine": {
                    "marker": { "shape": "Circle", "size_pt": 6.0, "fill_mode": "Filled", "fill_color": { "r": 0, "g": 0, "b": 200, "a": 255 }, "stroke_color": { "r": 0, "g": 0, "b": 200, "a": 255 }, "stroke_width_pt": 1.0 },
                    "line": { "kind": "PointToPoint", "color": { "r": 0, "g": 0, "b": 200, "a": 255 }, "stroke_width_pt": 1.0, "dash_style": "Solid" },
                    "area_fill": null } })),
            );
        },
        key: Dir::Y,
        page: Dir::Y,
        swarm: true,
    },
    Figure {
        name: "mv groups as bars",
        build: |s, d| {
            mv_groups_fig(
                s,
                d,
                Some(
                    json!({ "BarWithReplicates": { "summary": "Mean", "fill_color": { "r": 0, "g": 90, "b": 200, "a": 255 }, "border_color": { "r": 0, "g": 0, "b": 0, "a": 255 }, "border_width_pt": 1.0, "replicate_overlay": null } }),
                ),
            );
        },
        key: Dir::Y,
        page: Dir::Y,
        swarm: true,
    },
];

/// Figures whose value axis has a fixed natural range, so they get their own windows.
pub(super) const POSITIVE_ONLY: &[Figure] = &[
    Figure { name: "survival, time window", build: survival_fig, key: Dir::X, page: Dir::X, swarm: false },
    Figure { name: "survival, percent window", build: survival_fig, key: Dir::Y, page: Dir::Y, swarm: false },
    Figure { name: "histogram bars, X window", build: |s, d| hist_fig(s, d, "hist.bars", false), key: Dir::X, page: Dir::X, swarm: false },
    Figure { name: "histogram curve, X window", build: |s, d| hist_fig(s, d, "hist.curve", false), key: Dir::X, page: Dir::X, swarm: false },
    Figure {
        name: "histogram cumulative, Y window",
        build: |s, d| hist_fig(s, d, "hist.cumulative", false),
        key: Dir::Y,
        page: Dir::Y,
        swarm: false,
    },
];

const COUNTS: &[Figure] = &[
    Figure { name: "histogram bars, count window", build: |s, d| hist_fig(s, d, "hist.bars", false), key: Dir::Y, page: Dir::Y, swarm: false },
    Figure { name: "histogram curve, count window", build: |s, d| hist_fig(s, d, "hist.curve", false), key: Dir::Y, page: Dir::Y, swarm: false },
    Figure { name: "histogram step, count window", build: |s, d| hist_fig(s, d, "hist.step", false), key: Dir::Y, page: Dir::Y, swarm: false },
    Figure {
        name: "histogram with Gaussian, count window",
        build: |s, d| hist_fig(s, d, "hist.bars", true),
        key: Dir::Y,
        page: Dir::Y,
        swarm: false,
    },
];

/// Cloud of points with a cell index for fast nearest-neighbour tests.
struct Cloud {
    cells: std::collections::HashMap<(i64, i64), Vec<PointPt>>,
    size: f64,
}

impl Cloud {
    fn new(pts: &[PointPt], size: f64) -> Self {
        let mut cells: std::collections::HashMap<(i64, i64), Vec<PointPt>> = std::collections::HashMap::new();
        for p in pts {
            cells.entry(((p.x / size).floor() as i64, (p.y / size).floor() as i64)).or_default().push(*p);
        }
        Self { cells, size }
    }
    fn near(&self, p: PointPt, tol_x: f64, tol_y: f64) -> bool {
        let (rx, ry) = ((tol_x / self.size).ceil() as i64, (tol_y / self.size).ceil() as i64);
        let (cx, cy) = ((p.x / self.size).floor() as i64, (p.y / self.size).floor() as i64);
        (cx - rx..=cx + rx).any(|i| {
            (cy - ry..=cy + ry)
                .any(|j| self.cells.get(&(i, j)).is_some_and(|v| v.iter().any(|q| (q.x - p.x).abs() <= tol_x && (q.y - p.y).abs() <= tol_y)))
        })
    }
}

struct Ink {
    strokes: Vec<PointPt>,
    /// Full length of the short strokes that `strokes` holds by their middle.
    short: Vec<PointPt>,
    glyphs: Vec<PointPt>,
    areas: Vec<Shape>,
    /// Areas and symbols: everything that covers paper.
    covers: Vec<Shape>,
}

fn in_rect(p: PointPt, r: RectPt, m: f64) -> bool {
    p.x >= r.x - m && p.x <= r.x + r.width + m && p.y >= r.y - m && p.y <= r.y + r.height + m
}

fn ink(scene: &ChartScene, step: f64, page: Dir) -> Ink {
    let pr = scene.plot_rect_pt;
    let mut out = Ink { strokes: Vec::new(), short: Vec::new(), glyphs: Vec::new(), areas: Vec::new(), covers: Vec::new() };
    for s in data_shapes(scene) {
        let b = s.bbox();
        if s.closed || s.filled {
            out.covers.push(s.clone());
        }
        if is_glyph(&s) {
            let c = s.centre();
            if in_rect(c, pr, 0.3) {
                out.glyphs.push(c);
            }
            continue;
        }
        if s.closed || s.filled {
            out.areas.push(s);
            continue;
        }
        let clip = s.clip.unwrap_or(pr);
        // Caps and censoring ticks have a fixed size in points: they keep their place, not their span.
        let (along, other) = if page == Dir::Y { (b.height, b.width) } else { (b.width, b.height) };
        let short = other < 0.01 && along <= 7.5;
        if short {
            let c = PointPt { x: b.x + b.width / 2.0, y: b.y + b.height / 2.0 };
            if in_rect(c, clip, 0.01) && in_rect(c, pr, 0.01) {
                out.strokes.push(c);
            }
        }
        for sub in &s.subpaths {
            for w in sub.windows(2) {
                let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
                let n = (len / step).ceil().max(1.0) as usize;
                for i in 0..=n {
                    let t = i as f64 / n as f64;
                    let p = PointPt { x: w[0].x + (w[1].x - w[0].x) * t, y: w[0].y + (w[1].y - w[0].y) * t };
                    if in_rect(p, clip, 0.01) && in_rect(p, pr, 0.01) {
                        if short { &mut out.short } else { &mut out.strokes }.push(p);
                    }
                }
            }
        }
    }
    out
}

struct Map<'a> {
    from: RectPt,
    to: RectPt,
    wide: &'a Window,
    narrow: &'a Window,
    pub page: Dir,
}

impl Map<'_> {
    fn forward(&self, p: PointPt) -> Option<PointPt> {
        let (f, t) = (self.from, self.to);
        match self.page {
            Dir::Y => {
                let v = self.wide.value_at(f.y + f.height - p.y, f.height)?;
                Some(PointPt { x: t.x + (p.x - f.x) / f.width * t.width, y: t.y + t.height - self.narrow.pos(v, t.height)? })
            }
            Dir::X => {
                let v = self.wide.value_at(p.x - f.x, f.width)?;
                Some(PointPt { x: t.x + self.narrow.pos(v, t.width)?, y: t.y + (p.y - f.y) / f.height * t.height })
            }
        }
    }
    fn backward(&self, p: PointPt) -> Option<PointPt> {
        Map { from: self.to, to: self.from, wide: self.narrow, narrow: self.wide, page: self.page }.forward(p)
    }
    /// Data value and position along the other axis, for messages.
    fn describe(&self, p: PointPt) -> String {
        let t = self.to;
        let (v, other) = match self.page {
            Dir::Y => (self.narrow.value_at(t.y + t.height - p.y, t.height), (p.x - t.x) / t.width),
            Dir::X => (self.narrow.value_at(p.x - t.x, t.width), (p.y - t.y) / t.height),
        };
        format!("value {} at {:.0}% across", v.map_or_else(|| String::from("in the gap"), |v| format!("{v:.3}")), other * 100.0)
    }
}

/// Differences between two windows that the design allows, worked out from the typed numbers.
#[derive(Debug, Default)]
pub(super) struct Allowed {
    /// Ranges across the value axis (0 to 1) where lines may be missing.
    line_gaps: Vec<(f64, f64)>,
    /// Symbols on the zero line stand for empty bins, not for data.
    zero_symbols: bool,
}

/// A group whose mean is off the axis loses its mean line and error bar, which a warning must say
/// (`check_announced`), and a line that joins means stops where a neighbour is off the axis or
/// beyond a break.
fn allowed(fig: &Figure, d: &Data, w: &Window) -> Allowed {
    let mut out = Allowed { zero_symbols: fig.name.starts_with("histogram curve"), ..Allowed::default() };
    if !fig.name.starts_with("column") && !fig.name.starts_with("mv groups") {
        return out;
    }
    let means = group_means(d);
    let n = means.len() as f64;
    let across = |lo: f64, hi: f64| if fig.name.contains("horizontal") { (1.0 - hi / n, 1.0 - lo / n) } else { (lo / n, hi / n) };
    let seg = |v: f64| w.segs.iter().position(|(lo, hi)| v >= *lo && v <= *hi);
    for (i, m) in means.iter().enumerate() {
        let at = i as f64;
        if seg(*m).is_none() {
            out.line_gaps.push(across(at, at + 1.0));
        }
        if fig.name.ends_with("with line") && means.get(i + 1).is_some_and(|next| seg(*m).is_none() || seg(*m) != seg(*next)) {
            out.line_gaps.push(across(at + 0.5, at + 1.5));
        }
    }
    out
}

fn group_means(d: &Data) -> Vec<f64> {
    d.groups.iter().map(|g| g.iter().sum::<f64>() / g.len() as f64).collect()
}

/// Typed numbers that the window keeps out of the figure must be announced, whatever shape shows them.
fn check_announced(report: &mut Report, case: &str, fig: &Figure, d: &Data, w: &Window, wide: (&ChartScene, &Window), narrow: &ChartScene) {
    let draws_means = ["column scatter bar", "column bar", "column dots", "mv groups"].iter().any(|n| fig.name.starts_with(n));
    if draws_means {
        let off = group_means(d).iter().filter(|m| !w.shows(**m)).count();
        let said = narrow.warnings.iter().filter(|x| x.message.contains("summary value of") || x.message.contains("bar value")).count();
        if said < off {
            report.push("SILENT_SUMMARY", case, format!("{off} means are off the axis but {said} are announced ({})", warning_list(narrow)));
        }
    }
    let values: Vec<f64> = d.groups.iter().flatten().copied().collect();
    let hidden = if fig.name.starts_with("column") || fig.name.starts_with("grouped") {
        values.iter().take(if fig.name.starts_with("column") { values.len() } else { 0 }).filter(|v| !w.shows(**v)).count()
    } else if fig.name.starts_with("histogram") && fig.key == Dir::X {
        // A bin is 10 wide, so a value further than that from every visible range has no visible bin.
        values.iter().filter(|v| w.segs.iter().all(|(lo, hi)| **v < lo - 10.0 || **v > hi + 10.0)).count()
    } else if fig.name.starts_with("histogram bars, count") {
        let pr = wide.0.plot_rect_pt;
        let tops = data_shapes(wide.0).into_iter().filter(|x| x.filled && !is_glyph(x)).map(|x| pr.y + pr.height - x.bbox().y);
        tops.filter_map(|t| wide.1.value_at(t, pr.height)).filter(|v| *v > 0.05 && !w.shows((v * 1e6).round() / 1e6)).count()
    } else {
        0
    };
    if hidden > 0 && !says_data_missing(narrow) {
        report.push("SILENT_OMISSION", case, format!("{hidden} typed values are off the axis and no warning says so ({})", warning_list(narrow)));
    }
}

/// Compare one figure on two windows. Returns `(rule, detail)` per kind of mismatch.
pub(super) fn compare(
    wide: &ChartScene,
    ww: &Window,
    narrow: &ChartScene,
    nw: &Window,
    fig_page: Dir,
    swarm: bool,
    ok: &Allowed,
) -> Vec<(&'static str, String)> {
    let map = Map { from: wide.plot_rect_pt, to: narrow.plot_rect_pt, wide: ww, narrow: nw, page: fig_page };
    let (wi, ni) = (ink(wide, 0.4, fig_page), ink(narrow, 1.5, fig_page));
    let mut out = Vec::new();

    let wide_strokes: Vec<PointPt> = wi.strokes.iter().filter_map(|p| map.forward(*p)).collect();
    let wide_glyphs: Vec<PointPt> = wi.glyphs.iter().filter_map(|p| map.forward(*p)).collect();
    let pr = narrow.plot_rect_pt;
    let slot = if swarm { 26.0 } else { 2.5 };
    // One point of paper on the wide axis covers `zoom` points on the narrow one.
    let along = 2.5 + (nw.density() / ww.density()).max(1.0);
    let (tol_gx, tol_gy) = if fig_page == Dir::Y { (slot, along) } else { (along, slot) };

    // A short line can count as a symbol in one drawing and as a stroke in the other.
    let all = |a: &[PointPt], b: &[PointPt]| Cloud::new(&[a, b].concat(), 4.0);
    let wide_short = wi.short.iter().filter_map(|p| map.forward(*p));
    let wide_all = all(&wide_strokes, &wide_glyphs.iter().copied().chain(wide_short).collect::<Vec<_>>());
    let narrow_all = all(&ni.strokes, &[&ni.glyphs[..], &ni.short[..]].concat());
    let tol = 4.0;

    let extra: Vec<PointPt> = ni.strokes.iter().copied().filter(|p| !wide_all.near(*p, tol, tol)).collect();
    if extra.len() >= 3 {
        out.push(("INVENTED_LINE", format!("{} samples of line drawn where the wide axis has none, first {}", extra.len(), map.describe(extra[0]))));
    }
    // Points close to an axis end or a break are cut by the crop itself.
    let (ax, ay) = if fig_page == Dir::Y { (0.0, 4.0) } else { (4.0, 0.0) };
    let inner = |p: &PointPt| {
        let (a, b) = (PointPt { x: p.x - ax, y: p.y - ay }, PointPt { x: p.x + ax, y: p.y + ay });
        in_rect(*p, pr, -4.0) && map.backward(a).is_some() && map.backward(b).is_some()
    };
    // Lines that lead to a hidden symbol may end with it: SILENT_OMISSION covers the symbol.
    let cross = |p: &PointPt, r: RectPt| if fig_page == Dir::Y { (p.x - r.x) / r.width } else { (p.y - r.y) / r.height };
    let gone: Vec<f64> = wi.glyphs.iter().filter(|p| map.forward(**p).is_none()).map(|p| cross(p, wide.plot_rect_pt)).collect();
    let leads_to_hidden = |p: &PointPt| gone.iter().any(|g| (g - cross(p, pr)).abs() < 0.25);
    let in_gap = |p: &PointPt| ok.line_gaps.iter().any(|(lo, hi)| (*lo..=*hi).contains(&cross(p, pr)));
    let lost: Vec<PointPt> =
        wide_strokes.iter().copied().filter(|p| inner(p) && !leads_to_hidden(p) && !in_gap(p) && !narrow_all.near(*p, tol, tol)).collect();
    if lost.len() >= 6 {
        out.push(("LOST_LINE", format!("{} samples of line missing inside the window, first {}", lost.len(), map.describe(lost[0]))));
    }

    let covered = |areas: &[Shape], p: PointPt| areas.iter().any(|a| a.contains(p));
    let wg = all(&wide_glyphs, &wide_strokes);
    for p in ni.glyphs.iter().filter(|p| !wg.near(**p, tol_gx, tol_gy) && !map.backward(**p).is_some_and(|q| covered(&wi.covers, q))).take(1) {
        out.push(("INVENTED_POINT", format!("symbol drawn at {} but the wide axis has none there", map.describe(*p))));
    }
    let ng = all(&ni.glyphs, &ni.strokes);
    for p in wide_glyphs.iter().filter(|p| inner(p) && !ng.near(**p, tol_gx, tol_gy) && !covered(&ni.covers, **p)).take(1) {
        out.push(("LOST_POINT", format!("symbol at {} is missing although it lies inside the window", map.describe(*p))));
    }

    // Filled and closed shapes: compare covered area on a grid, ignoring a thin rim.
    let mut bad_extra = None;
    let mut bad_lost = None;
    let m = 3.0;
    for i in 0..48 {
        for j in 0..60 {
            let p = PointPt { x: pr.x + pr.width * (f64::from(i) + 0.5) / 48.0, y: pr.y + pr.height * (f64::from(j) + 0.5) / 60.0 };
            let ring = [(0.0, 0.0), (m, 0.0), (-m, 0.0), (0.0, m), (0.0, -m)].map(|(dx, dy)| PointPt { x: p.x + dx, y: p.y + dy });
            if !ring.iter().all(|q| in_rect(*q, pr, 0.0)) {
                continue;
            }
            let back: Vec<PointPt> = ring.iter().filter_map(|q| map.backward(*q)).collect();
            if back.len() < ring.len() {
                continue;
            }
            let hits = |areas: &[Shape], at: &[PointPt]| at.iter().filter(|q| covered(areas, **q)).count();
            if bad_extra.is_none() && hits(&ni.areas, &ring) == ring.len() && hits(&wi.covers, &back) == 0 {
                bad_extra = Some(p);
            }
            if bad_lost.is_none() && hits(&wi.areas, &back) == back.len() && hits(&ni.covers, &ring) == 0 {
                bad_lost = Some(p);
            }
        }
    }
    if let Some(p) = bad_extra {
        out.push(("INVENTED_AREA", format!("area filled at {} but not on the wide axis", map.describe(p))));
    }
    if let Some(p) = bad_lost {
        out.push(("LOST_AREA", format!("area at {} is missing although it lies inside the window", map.describe(p))));
    }

    // A group outside the window must not leave a thin bar on the edge.
    for a in &ni.areas {
        let Some(b) = a.visible_bbox() else { continue };
        let (thin, c) = (if fig_page == Dir::Y { b.height } else { b.width }, PointPt { x: b.x + b.width / 2.0, y: b.y + b.height / 2.0 });
        if thin >= 1.5 || !in_rect(c, pr, 0.5) {
            continue;
        }
        let nudge = |d: f64| {
            if fig_page == Dir::Y {
                PointPt { x: c.x, y: (c.y + d).clamp_or_lo(pr.y, pr.y + pr.height) }
            } else {
                PointPt { x: (c.x + d).clamp_or_lo(pr.x, pr.x + pr.width), y: c.y }
            }
        };
        let has_wide = [-2.5, -1.0, 0.0, 1.0, 2.5].iter().any(|d| {
            map.backward(nudge(*d)).is_some_and(|q| {
                wi.areas.iter().any(|w| {
                    let wb = w.bbox();
                    in_rect(q, wb, 1.5)
                })
            })
        });
        if !has_wide {
            out.push(("SLIVER", format!("a {thin:.2} pt thin bar is drawn at {} for a value that is off the axis", map.describe(c))));
            break;
        }
    }

    let zero_line = wide.plot_rect_pt.y + wide.plot_rect_pt.height;
    let hidden = wi.glyphs.iter().filter(|p| map.forward(**p).is_none() && !(ok.zero_symbols && (p.y - zero_line).abs() < 0.5)).count();
    if hidden > 0 && !says_data_missing(narrow) {
        out.push((
            "SILENT_OMISSION",
            format!("{hidden} symbols fall outside the window and no warning says so (warnings: {})", warning_list(narrow)),
        ));
    }
    out
}

fn sweep(report: &mut Report, figures: &[Figure], datasets: &[Data], wide: &Window, windows: &[Window]) {
    for fig in figures {
        for d in datasets {
            let mut s = Session::new();
            (fig.build)(&mut s, d);
            let mut patch = json!({});
            patch[fig.key.key()] = wide.json();
            axes(&mut s, "g", patch);
            let base = scene(&s, "g");
            assert!(!data_shapes(&base).is_empty(), "{}: nothing drawn on the wide axis", fig.name);
            for w in windows {
                let mut patch = json!({});
                patch[fig.key.key()] = w.json();
                axes(&mut s, "g", patch);
                let sc = scene(&s, "g");
                report.cases += 1;
                let case = format!("{} | {} | {:?} {:?}", fig.name, d.name, w.scale, w.segs);
                for (rule, detail) in compare(&base, wide, &sc, w, fig.page, fig.swarm, &allowed(fig, d, w)) {
                    // Pairing lines stop at a break by design (`emit_before_after_trajectory`).
                    if rule == "LOST_LINE" && fig.name.contains("before-after") && w.segs.len() > 1 {
                        continue;
                    }
                    report.push(rule, case.clone(), detail);
                }
                check_announced(report, &case, fig, d, w, (&base, wide), &sc);
                labels_and_legends::check_ticks(report, &case, &sc, w, fig.page);
            }
        }
    }
}

#[test]
fn a_narrow_or_broken_linear_axis_only_crops_the_figure() {
    let mut r = Report::default();
    let wide = Window::lin(&[(0.0, 100.0)]);
    let windows = [
        Window::lin(&[(10.0, 60.0)]),
        Window::lin(&[(0.0, 30.0)]),
        Window::lin(&[(20.0, 100.0)]),
        Window::lin(&[(0.0, 10.0), (40.0, 100.0)]),
        Window::lin(&[(0.0, 10.0), (60.0, 100.0)]),
        Window::lin(&[(0.0, 20.0), (35.0, 60.0), (75.0, 100.0)]),
    ];
    sweep(&mut r, FIGURES, &positive_data(), &wide, &windows);
    sweep(&mut r, POSITIVE_ONLY, &positive_data(), &wide, &windows);
    r.finish("linear windows", &[]);
}

#[test]
fn a_window_on_signed_values_only_crops_the_figure() {
    let mut r = Report::default();
    let wide = Window::lin(&[(-120.0, 120.0)]);
    let windows = [
        Window::lin(&[(-100.0, -50.0), (-10.0, 100.0)]),
        Window::lin(&[(-100.0, -20.0)]),
        Window::lin(&[(-50.0, 50.0)]),
        Window::lin(&[(20.0, 120.0)]),
        Window::lin(&[(-120.0, -70.0), (-40.0, -20.0), (10.0, 100.0)]),
    ];
    sweep(&mut r, FIGURES, &signed_data(), &wide, &windows);
    r.finish("signed windows", &[]);
}

#[test]
fn a_window_on_a_log_axis_only_crops_the_figure() {
    let mut r = Report::default();
    let wide = Window::log(&[(0.1, 1000.0)]);
    let windows =
        [Window::log(&[(1.0, 100.0)]), Window::log(&[(10.0, 1000.0)]), Window::log(&[(0.1, 20.0)]), Window::log(&[(1.0, 10.0), (30.0, 300.0)])];
    sweep(&mut r, FIGURES, &positive_data(), &wide, &windows);
    r.finish("log windows", &[]);
}

#[test]
fn a_window_on_any_other_scale_only_crops_the_figure() {
    let mut r = Report::default();
    for scale in [Scale::Log2, Scale::Ln] {
        let windows = [&[(1.0, 100.0)][..], &[(10.0, 1000.0)], &[(1.0, 10.0), (30.0, 300.0)]].map(|w| Window::on(scale, w));
        sweep(&mut r, FIGURES, &positive_data()[..2], &Window::on(scale, &[(0.1, 1000.0)]), &windows);
    }
    for scale in [Scale::Symlog, Scale::Asinh] {
        let windows = [&[(-100.0, -20.0)][..], &[(-50.0, 50.0)], &[(-120.0, -40.0), (10.0, 100.0)]].map(|w| Window::on(scale, w));
        sweep(&mut r, FIGURES, &signed_data()[..2], &Window::on(scale, &[(-120.0, 120.0)]), &windows);
    }
    // 1/x squeezes large values together, so its wide axis starts at 4 and not at 1: the crop must not
    // magnify the wide figure more than the comparison can resolve.
    for (scale, lo) in [(Scale::Logit, 1.0), (Scale::Reciprocal, 4.0)] {
        let windows = [&[(10.0, 60.0)][..], &[(20.0, 99.5)], &[(lo, 20.0), (40.0, 99.5)]].map(|w| Window::on(scale, w));
        sweep(&mut r, FIGURES, &positive_data()[..2], &Window::on(scale, &[(lo, 99.5)]), &windows);
    }
    r.finish("other scales", &[]);
}

#[test]
fn a_window_on_histogram_counts_only_crops_the_figure() {
    let mut r = Report::default();
    let wide = Window::lin(&[(0.0, 12.0)]);
    let windows = [Window::lin(&[(0.0, 2.5)]), Window::lin(&[(1.5, 12.0)]), Window::lin(&[(0.0, 1.5), (3.5, 12.0)])];
    sweep(&mut r, COUNTS, &positive_data(), &wide, &windows);
    r.finish("count windows", &[]);
}

#[test]
fn shaded_ranges_and_reference_lines_follow_the_axis_window() {
    let mut r = Report::default();
    let wide = Window::lin(&[(0.0, 100.0)]);
    let windows = [
        Window::lin(&[(10.0, 60.0)]),
        Window::lin(&[(25.0, 100.0)]),
        Window::lin(&[(0.0, 30.0), (40.0, 100.0)]),
        Window::lin(&[(0.0, 10.0), (35.0, 60.0), (75.0, 100.0)]),
    ];
    let bands = [(0.0, 50.0), (20.0, 90.0), (5.0, 95.0)];
    for key in [Dir::Y, Dir::X] {
        for (lo, hi) in bands {
            let mut s = Session::new();
            threshold_fig(&mut s, &positive_data()[0]);
            let axis = |w: &Window| {
                let mut a = w.json();
                let col = json!({ "r": 200, "g": 200, "b": 0, "a": 90 });
                a["thresholds"] =
                    json!([{ "value": lo, "shade_to": hi, "label": null, "color": col, "stroke_width_pt": 1.0, "dash_style": "Solid" }]);
                let mut p = json!({});
                p[key.key()] = a;
                p
            };
            axes(&mut s, "g", axis(&wide));
            let base = scene(&s, "g");
            assert!(data_shapes(&base).iter().any(|x| x.filled && !is_glyph(x)), "no shaded range on the wide axis");
            for w in &windows {
                axes(&mut s, "g", axis(w));
                let sc = scene(&s, "g");
                r.cases += 1;
                let case = format!("range {lo}-{hi} on {key:?} | {:?}", w.segs);
                for (rule, detail) in compare(&base, &wide, &sc, w, key, false, &Allowed::default()) {
                    r.push(rule, case.clone(), detail);
                }
            }
        }
    }
    r.finish("shaded ranges", &[]);
}
