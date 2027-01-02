#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
//! Generator-driven `honest-figures` class guard: every plotted mark, axis tick, legend entry and
//! omission warning reflects the data and the axis limits.
//!
//! Figures are built only through `Session::execute` JSON commands and compiled with the public
//! `compile_graph` / `compile_layout`, so this directory copies verbatim into the historical proof
//! worktrees (`2b4a344b1`, `ce0a6c415`). Expected positions come from the numbers that were typed
//! into the table and from the axis limits that were asked for, never from the chart code.

mod axis_window;
mod cut_data;
mod estimation_panels;
mod incomplete_rows;
mod labels_and_legends;
mod layouts;
mod other_families;
mod readability;
mod shapes_and_tables;

use std::collections::BTreeMap;

use curvebook_chart::{ChartScene, ChartWarningSeverity, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, compile_graph, compile_layout};

use curvebook_math::SafeClamp;

use crate::prelude::*;

// ---------------------------------------------------------------------------
// Violation report
// ---------------------------------------------------------------------------

/// A finding that is known and left open. The count is strict: the guard fails when the fault
/// spreads and also when it disappears, so an entry cannot outlive its bug.
#[derive(Debug, Clone, Copy)]
pub struct ExpectedFinding {
    pub id: &'static str,
    pub rule: &'static str,
    pub case_contains: &'static str,
    pub expected_count: usize,
}

#[derive(Debug, Default)]
pub struct Report {
    pub violations: Vec<(&'static str, String, String)>,
    pub cases: usize,
}

impl Report {
    pub fn push(&mut self, rule: &'static str, case: impl Into<String>, detail: impl Into<String>) {
        self.violations.push((rule, case.into(), detail.into()));
    }

    #[track_caller]
    pub fn finish(self, suite: &str, expected: &[ExpectedFinding]) {
        assert!(self.cases > 0, "honest_figures::{suite} ran 0 cases");
        let mut seen = vec![0_usize; expected.len()];
        let mut by_rule: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (rule, case, detail) in &self.violations {
            if let Some(i) = expected.iter().position(|e| e.rule == *rule && case.contains(e.case_contains)) {
                seen[i] += 1;
            } else {
                by_rule.entry(rule).or_default().push(format!("{case} :: {detail}"));
            }
        }
        let mut msg = String::new();
        for (rule, items) in &by_rule {
            msg.push_str(&format!("\n[{rule}] {} violation(s)\n", items.len()));
            for item in items.iter().take(40) {
                msg.push_str(&format!("  - {item}\n"));
            }
            if items.len() > 40 {
                msg.push_str(&format!("  ... and {} more\n", items.len() - 40));
            }
        }
        for (e, n) in expected.iter().zip(&seen) {
            if *n != e.expected_count {
                msg.push_str(&format!("\n[{}] expected {} known violation(s) of {}, saw {n}\n", e.id, e.expected_count, e.rule));
            }
        }
        eprintln!("[honest_figures::{suite}] {} cases, {} violation(s)", self.cases, self.violations.len());
        assert!(msg.is_empty(), "\n=== honest_figures::{suite} ==={msg}");
    }
}

// ---------------------------------------------------------------------------
// Building figures through public commands
// ---------------------------------------------------------------------------

/// One column of cells; `None` leaves the cell blank.
pub type Col = Vec<Option<f64>>;

pub fn some(vals: &[f64]) -> Col {
    vals.iter().copied().map(Some).collect()
}

fn fill_cells(s: &mut Session, id: &str, cols: &[Vec<Col>]) {
    // cols[c][subcol][row]
    let mut edits = Vec::new();
    for (c, subs) in cols.iter().enumerate() {
        for (k, col) in subs.iter().enumerate() {
            for (r, v) in col.iter().enumerate() {
                if let Some(v) = v {
                    edits.push(json!({ "row": r, "col": c, "subcol": k, "value": v }));
                }
            }
        }
    }
    if !edits.is_empty() {
        ok_cmd(s, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
    }
}

pub fn column_table(s: &mut Session, id: &str, cols: &[Col]) {
    let rows = cols.iter().map(Vec::len).max().unwrap_or(1);
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": id, "kind": "column", "cols": cols.len(), "rows": rows }));
    let nested: Vec<Vec<Col>> = cols.iter().map(|c| vec![c.clone()]).collect();
    fill_cells(s, id, &nested);
}

/// `cols[c][replicate][row]`
pub fn xy_table(s: &mut Session, id: &str, xs: &[f64], cols: &[Vec<Col>]) {
    xy_table_with_info(s, id, None, xs, cols);
}

/// XY table with its own info sheet, whose values `{{info:...}}` labels read.
pub fn xy_table_with_info(s: &mut Session, id: &str, info: Option<&str>, xs: &[f64], cols: &[Vec<Col>]) {
    let reps = cols.iter().map(Vec::len).max().unwrap_or(1);
    let mut p = json!({ "sheet_id": id, "kind": "xy", "cols": cols.len(), "rows": xs.len(), "subcolumn_mode": "single" });
    if let Some(info) = info {
        p["info_sheet_id"] = json!(info);
    }
    if reps > 1 {
        p["subcolumn_mode"] = json!("replicates");
        p["replicates"] = json!(reps);
    }
    ok_cmd(s, "sheet.createData", p);
    ok_cmd(s, "table.setXCells", json!({ "sheet_id": id, "values": xs }));
    fill_cells(s, id, cols);
}

/// `cols[c][replicate][row]`
pub fn grouped_table(s: &mut Session, id: &str, cols: &[Vec<Col>]) {
    let reps = cols.iter().map(Vec::len).max().unwrap_or(1);
    let rows = cols.iter().flatten().map(Vec::len).max().unwrap_or(1);
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": id, "kind": "grouped", "cols": cols.len(), "rows": rows, "replicates": reps }));
    fill_cells(s, id, cols);
}

/// Multiple-variables table from typed text or number cells, with explicit roles.
pub fn mv_table(s: &mut Session, id: &str, vars: &[(&str, &str, Vec<Value>)]) {
    let rows = vars.iter().map(|v| v.2.len()).max().unwrap_or(1);
    let decl: Vec<Value> = vars.iter().map(|(title, role, _)| json!({ "title": title, "role": role })).collect();
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": id, "kind": "multiple_variables", "cols": vars.len(), "rows": rows, "variables": decl }));
    let mut edits = Vec::new();
    for (c, (_, _, cells)) in vars.iter().enumerate() {
        for (r, v) in cells.iter().enumerate() {
            edits.push(json!({ "row": r, "col": c, "subcol": 0, "value": v }));
        }
    }
    ok_cmd(s, "table.setCells", json!({ "sheet_id": id, "edits": edits }));
}

pub fn graph(s: &mut Session, id: &str, data: &str, kind: Option<&str>, option: Option<&str>) {
    let mut p = json!({ "sheet_id": id, "data_sheet_id": data, "initialized": true });
    if let Some(k) = kind {
        p["kind"] = json!(k);
    }
    if let Some(o) = option {
        p["option_id"] = json!(o);
    }
    ok_cmd(s, "graph.create", p);
}

pub fn axes(s: &mut Session, id: &str, patch: Value) {
    let mut p = patch;
    p["sheet_id"] = json!(id);
    ok_cmd(s, "graph.setAxes", p);
}

pub fn spec(s: &mut Session, id: &str, patch: Value) {
    ok_cmd(s, "graph.setSpec", json!({ "sheet_id": id, "spec": patch }));
}

pub fn scene(s: &Session, id: &str) -> ChartScene {
    compile_graph(gs(s, id), s.document()).unwrap_or_else(|e| panic!("compile graph {id}: {e:?}"))
}

pub fn layout_scene(s: &Session, id: &str) -> ChartScene {
    compile_layout(ls(s, id), s.document()).unwrap_or_else(|e| panic!("compile layout {id}: {e:?}"))
}

// ---------------------------------------------------------------------------
// Axis windows
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    Linear,
    Log10,
    Log2,
    Ln,
    /// Log-odds of a percentage.
    Logit,
    Reciprocal,
    /// Linear below 1, decades above, both signs.
    Symlog,
    /// Inverse hyperbolic sine with scale 5.
    Asinh,
}

impl Scale {
    pub fn json(self) -> Value {
        match self {
            Self::Linear => json!("Linear"),
            Self::Log10 => json!("Log10"),
            Self::Log2 => json!("Log2"),
            Self::Ln => json!("Ln"),
            Self::Logit => json!({ "Logit": "Percent" }),
            Self::Reciprocal => json!("Reciprocal"),
            Self::Symlog => json!({ "Symlog10": { "linthresh": 1.0 } }),
            Self::Asinh => json!({ "Asinh": { "scale": 5.0 } }),
        }
    }
    pub fn g(self, v: f64) -> f64 {
        match self {
            Self::Linear => v,
            Self::Log10 => v.log10(),
            Self::Log2 => v.log2(),
            Self::Ln => v.ln(),
            Self::Logit => (v / (100.0 - v)).ln(),
            Self::Reciprocal => 1.0 / v,
            Self::Symlog => v.signum() * (1.0 + v.abs()).log10(),
            Self::Asinh => (v / 5.0).asinh(),
        }
    }
    fn inverse(self, u: f64) -> f64 {
        match self {
            Self::Linear => u,
            Self::Log10 => 10_f64.powf(u),
            Self::Log2 => u.exp2(),
            Self::Ln => u.exp(),
            Self::Logit => 100.0 / (1.0 + (-u).exp()),
            Self::Reciprocal => 1.0 / u,
            Self::Symlog => u.signum() * (10_f64.powf(u.abs()) - 1.0),
            Self::Asinh => 5.0 * u.sinh(),
        }
    }
}

/// An axis as the user asks for it: explicit segments, in order.
#[derive(Debug, Clone)]
pub struct Window {
    pub scale: Scale,
    pub segs: Vec<(f64, f64)>,
}

pub const GAP_PT: f64 = 12.0;

impl Window {
    pub fn lin(segs: &[(f64, f64)]) -> Self {
        Self { scale: Scale::Linear, segs: segs.to_vec() }
    }
    pub fn on(scale: Scale, segs: &[(f64, f64)]) -> Self {
        Self { scale, segs: segs.to_vec() }
    }
    pub fn log(segs: &[(f64, f64)]) -> Self {
        Self { scale: Scale::Log10, segs: segs.to_vec() }
    }

    pub fn json(&self) -> Value {
        let segs: Vec<Value> =
            self.segs.iter().map(|(lo, hi)| json!({ "min": lo, "max": hi, "scale": self.scale.json(), "length_share": 1.0 })).collect();
        json!({ "segments": segs, "gap_width_pt": GAP_PT })
    }

    /// Position of `v` as a distance from the axis start for an axis of length `len`.
    pub fn pos(&self, v: f64, len: f64) -> Option<f64> {
        let n = self.segs.len() as f64;
        let gap = if self.segs.len() > 1 { GAP_PT.min(len * 0.25 / (n - 1.0)) } else { 0.0 };
        let seg_len = (len - gap * (n - 1.0)) / n;
        self.segs.iter().enumerate().find_map(|(i, &(lo, hi))| {
            let (a, b, u) = (self.scale.g(lo), self.scale.g(hi), self.scale.g(v));
            let tol = 1e-9 * (b - a).abs();
            (u >= a.min(b) - tol && u <= a.max(b) + tol).then_some((i as f64) * (seg_len + gap) + (u - a) / (b - a) * seg_len)
        })
    }

    /// Value at a distance from the axis start; `None` inside a gap.
    pub fn value_at(&self, d: f64, len: f64) -> Option<f64> {
        let n = self.segs.len() as f64;
        let gap = if self.segs.len() > 1 { GAP_PT.min(len * 0.25 / (n - 1.0)) } else { 0.0 };
        let seg_len = (len - gap * (n - 1.0)) / n;
        self.segs.iter().enumerate().find_map(|(i, &(lo, hi))| {
            let t = (d - (i as f64) * (seg_len + gap)) / seg_len;
            let (a, b) = (self.scale.g(lo), self.scale.g(hi));
            (-1e-9..=1.0 + 1e-9).contains(&t).then(|| self.scale.inverse(a + t * (b - a)))
        })
    }

    /// Largest share of the axis length that one unit takes.
    pub fn density(&self) -> f64 {
        let n = self.segs.len() as f64;
        self.segs.iter().map(|&(lo, hi)| 1.0 / (n * (self.scale.g(hi) - self.scale.g(lo)).abs())).fold(0.0, f64::max)
    }

    pub fn shows(&self, v: f64) -> bool {
        self.pos(v, 100.0).is_some()
    }
}

// ---------------------------------------------------------------------------
// Ink: what is actually drawn in the plot area
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Shape {
    pub subpaths: Vec<Vec<PointPt>>,
    pub closed: bool,
    pub clip: Option<RectPt>,
    pub filled: bool,
    pub stroked: bool,
    pub dashed: bool,
}

impl Shape {
    pub fn bbox(&self) -> RectPt {
        let pts = || self.subpaths.iter().flatten();
        let (x0, x1) = pts().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (y0, y1) = pts().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.y), b.max(p.y)));
        RectPt { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
    }

    /// The data point of a symbol: a triangle is drawn around its centroid, everything else around the
    /// middle of its box.
    pub fn centre(&self) -> PointPt {
        let b = self.bbox();
        match self.subpaths.as_slice() {
            [t] if t.len() == 3 => PointPt { x: t.iter().map(|p| p.x).sum::<f64>() / 3.0, y: t.iter().map(|p| p.y).sum::<f64>() / 3.0 },
            _ => PointPt { x: b.x + b.width / 2.0, y: b.y + b.height / 2.0 },
        }
    }

    /// Bounding box after clipping; `None` when nothing is left.
    pub fn visible_bbox(&self) -> Option<RectPt> {
        let b = self.bbox();
        let Some(c) = self.clip else { return Some(b) };
        let (x0, x1) = (b.x.max(c.x), (b.x + b.width).min(c.x + c.width));
        let (y0, y1) = (b.y.max(c.y), (b.y + b.height).min(c.y + c.height));
        (x1 >= x0 && y1 >= y0).then_some(RectPt { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
    }

    pub fn contains(&self, p: PointPt) -> bool {
        if let Some(c) = self.clip
            && (p.x < c.x || p.x > c.x + c.width || p.y < c.y || p.y > c.y + c.height)
        {
            return false;
        }
        let mut inside = false;
        for sub in &self.subpaths {
            let n = sub.len();
            for i in 0..n {
                let (a, b) = (sub[i], sub[(i + 1) % n]);
                if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

fn flatten(cmds: &[PathCmd]) -> (Vec<Vec<PointPt>>, bool) {
    let mut subs: Vec<Vec<PointPt>> = Vec::new();
    let mut closed = false;
    let lerp = |a: PointPt, b: PointPt, t: f64| PointPt { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
    for c in cmds {
        match *c {
            PathCmd::MoveTo(p) => subs.push(vec![p]),
            PathCmd::LineTo(p) => {
                if let Some(s) = subs.last_mut() {
                    s.push(p);
                }
            }
            PathCmd::QuadTo { control, to } => {
                if let Some(s) = subs.last_mut() {
                    let from = *s.last().unwrap();
                    s.extend((1..=6).map(|i| {
                        let t = f64::from(i) / 6.0;
                        lerp(lerp(from, control, t), lerp(control, to, t), t)
                    }));
                }
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let Some(s) = subs.last_mut() {
                    let from = *s.last().unwrap();
                    s.extend((1..=6).map(|i| {
                        let t = f64::from(i) / 6.0;
                        let (a, b, c) = (lerp(from, c1, t), lerp(c1, c2, t), lerp(c2, to, t));
                        lerp(lerp(a, b, t), lerp(b, c, t), t)
                    }));
                }
            }
            PathCmd::Close => closed = true,
        }
    }
    subs.retain(|s| !s.is_empty());
    (subs, closed)
}

fn intersect(a: Option<RectPt>, b: RectPt) -> RectPt {
    let Some(a) = a else { return b };
    let (x0, x1) = (a.x.max(b.x), (a.x + a.width).min(b.x + b.width));
    let (y0, y1) = (a.y.max(b.y), (a.y + a.height).min(b.y + b.height));
    RectPt { x: x0, y: y0, width: (x1 - x0).max(0.0), height: (y1 - y0).max(0.0) }
}

/// Every path in drawing order, with the clip that applies to it.
pub fn shapes(scene: &ChartScene) -> Vec<Shape> {
    let mut stack: Vec<RectPt> = Vec::new();
    let mut out = Vec::new();
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::PushClip { rect } => {
                let r = intersect(stack.last().copied(), *rect);
                stack.push(r);
            }
            ScenePrimitive::PopClip => {
                stack.pop();
            }
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let (subpaths, closed) = flatten(&path.commands);
                if subpaths.is_empty() {
                    continue;
                }
                let clip = match (stack.last().copied(), clip) {
                    (None, None) => None,
                    (Some(a), None) => Some(a),
                    (a, Some(b)) => Some(intersect(a, *b)),
                };
                out.push(Shape {
                    subpaths,
                    closed,
                    clip,
                    filled: fill.as_ref().is_some_and(|f| f.color.a > 0),
                    // Faint lines of 0.5 pt lead from a label to its point; they show no data.
                    stroked: stroke.as_ref().is_some_and(|st| st.width_pt > 0.0 && st.color.a > 0 && (st.width_pt, st.color.a) != (0.5, 175)),
                    dashed: stroke.as_ref().is_some_and(|st| st.dash != curvebook_palette::LineDashStyle::Solid),
                });
            }
            _ => {}
        }
    }
    out
}

/// Marks that carry data: paths clipped to the plot area. Axis lines, ticks and text are not clipped.
pub fn data_shapes(scene: &ChartScene) -> Vec<Shape> {
    shapes(scene).into_iter().filter(|s| s.clip.is_some() && (s.filled || s.stroked)).collect()
}

/// Largest extent of a point symbol. Bigger shapes are bars, boxes, bands and curves.
pub const GLYPH_PT: f64 = 13.0;

pub fn is_glyph(s: &Shape) -> bool {
    let b = s.bbox();
    // A short bar is a rectangle that is not square; a symbol never is.
    let bar = s.closed
        && s.subpaths.len() == 1
        && s.subpaths[0].len() == 4
        && (b.width - b.height).abs() > 0.05
        && s.subpaths[0].iter().all(|p| (p.x - b.x).abs() < 1e-6 || (p.x - b.x - b.width).abs() < 1e-6);
    // A small violin is closed too, but it is flat or has many points.
    let round = b.width.min(b.height) >= 0.6 * b.width.max(b.height) && s.subpaths.iter().map(Vec::len).sum::<usize>() <= 30;
    s.closed && b.width <= GLYPH_PT && b.height <= GLYPH_PT && !bar && round
}

pub fn texts(scene: &ChartScene) -> Vec<&PositionedText> {
    scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t) } else { None }).collect()
}

/// True when some warning tells the reader that data are not shown.
pub fn says_data_missing(scene: &ChartScene) -> bool {
    const WORDS: &[&str] = &[
        "omit",
        "skipped",
        "clipped",
        "outside",
        "hidden",
        "not shown",
        "below the axis",
        "beyond",
        "left out",
        "cut off",
        "not drawn",
        "truncated",
    ];
    scene.warnings.iter().filter(|w| w.severity != ChartWarningSeverity::Advisory).any(|w| {
        let m = w.message.to_lowercase();
        WORDS.iter().any(|k| m.contains(k))
    })
}

pub fn warning_list(scene: &ChartScene) -> String {
    scene.warnings.iter().map(|w| w.code.as_str()).collect::<Vec<_>>().join(", ")
}
