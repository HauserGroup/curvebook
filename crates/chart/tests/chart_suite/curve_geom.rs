use curvebook_chart::curve_geom::{
    DEFAULT_CURVE_FIT_TOLERANCE_PT, bezpath_to_path, build_fitted_violin_path, clip_cubic_to_rect, fit_polyline_to_cubics, path_tight_bounds_pt,
    path_to_bezpath,
};
use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AxisSegment, Cell, ConnectingLineStyle, DataSheet, GraphSheet, GraphicalDataObject, LineConnectionKind, ProjectDocument, SheetId, SubcolumnMode,
    TableArchetype, XyTable,
};
use curvebook_math::{AxisScale, SafeClamp};
use curvebook_palette::{LineDashStyle, Rgba8};
use proptest::prelude::*;

fn eval_cubic_pt(p0: PointPt, c1: PointPt, c2: PointPt, p3: PointPt, t: f64) -> PointPt {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    let w0 = mt2 * mt;
    let w1 = 3.0 * mt2 * t;
    let w2 = 3.0 * mt * t2;
    let w3 = t2 * t;
    PointPt::new(w0 * p0.x + w1 * c1.x + w2 * c2.x + w3 * p3.x, w0 * p0.y + w1 * c1.y + w2 * c2.y + w3 * p3.y)
}

fn point_in_rect(p: PointPt, r: RectPt, tol: f64) -> bool {
    p.x >= r.x - tol && p.x <= r.right() + tol && p.y >= r.y - tol && p.y <= r.bottom() + tol
}

#[test]
fn clip_cubic_fast_accept_and_reject() {
    let rect = RectPt::new(10.0, 20.0, 100.0, 80.0);
    // Entirely inside
    let inside = clip_cubic_to_rect(PointPt::new(20.0, 30.0), PointPt::new(40.0, 90.0), PointPt::new(80.0, 25.0), PointPt::new(100.0, 70.0), rect);
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].0, PointPt::new(20.0, 30.0));
    assert_eq!(inside[0].3, PointPt::new(100.0, 70.0));

    // Entirely outside
    let outside =
        clip_cubic_to_rect(PointPt::new(200.0, 200.0), PointPt::new(220.0, 250.0), PointPt::new(240.0, 210.0), PointPt::new(260.0, 230.0), rect);
    assert!(outside.is_empty());
}

#[test]
fn clip_cubic_exits_and_reenters_rect_preserving_native_cubics() {
    // Arching cubic that starts inside, arcs above the top edge (y < 20), and re-enters.
    let rect = RectPt::new(0.0, 20.0, 100.0, 80.0);
    let p0 = PointPt::new(10.0, 40.0);
    let c1 = PointPt::new(30.0, -40.0);
    let c2 = PointPt::new(70.0, -40.0);
    let p3 = PointPt::new(90.0, 40.0);

    let pieces = clip_cubic_to_rect(p0, c1, c2, p3, rect);
    assert_eq!(pieces.len(), 2, "expected 2 native cubic subsegments for exit + re-entry");

    for &(sp0, sc1, sc2, sp3) in &pieces {
        for i in 0..=40 {
            let t = (i as f64) / 40.0;
            let pt = eval_cubic_pt(sp0, sc1, sc2, sp3, t);
            assert!(point_in_rect(pt, rect, 1e-4), "clipped cubic sample {pt:?} outside rect {rect:?}");
        }
    }

    // Start of first piece matches p0; end of second piece matches p3.
    assert!((pieces[0].0.x - p0.x).abs() < 1e-6 && (pieces[0].0.y - p0.y).abs() < 1e-6);
    assert!((pieces[1].3.x - p3.x).abs() < 1e-6 && (pieces[1].3.y - p3.y).abs() < 1e-6);
    // Exit and re-entry endpoints lie on the top edge y = 20.0.
    assert!((pieces[0].3.y - 20.0).abs() < 1e-4);
    assert!((pieces[1].0.y - 20.0).abs() < 1e-4);
}

#[test]
fn clip_cubic_hostile_floats_never_panic() {
    let rect = RectPt::new(0.0, 0.0, 100.0, 100.0);
    let nan_pt = PointPt::new(f64::NAN, 10.0);
    let inf_pt = PointPt::new(f64::INFINITY, 10.0);
    let ok = PointPt::new(10.0, 10.0);
    assert!(clip_cubic_to_rect(nan_pt, ok, ok, ok, rect).is_empty());
    assert!(clip_cubic_to_rect(ok, inf_pt, ok, ok, rect).is_empty());
    assert!(clip_cubic_to_rect(ok, ok, ok, ok, RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 }).is_empty());
    assert!(clip_cubic_to_rect(ok, ok, ok, ok, RectPt { x: 0.0, y: 0.0, width: -5.0, height: 10.0 }).is_empty());
}

#[test]
fn tight_bounds_strictly_tighter_than_control_hull() {
    // Symmetric cubic from (0, 0) to (100, 0) with control points at (0, 100) and (100, 100).
    // At t = 0.5, y(0.5) = 3*(0.25)*(0.5)*100 + 3*(0.5)*(0.25)*100 = 75.0 (control hull is 100.0).
    let path = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::CubicTo { c1: PointPt::new(0.0, 100.0), c2: PointPt::new(100.0, 100.0), to: PointPt::new(100.0, 0.0) },
        ],
    };
    let bounds = path.tight_bounds_pt().expect("finite cubic should have tight bounds");
    assert!((bounds.x - 0.0).abs() < 1e-9);
    assert!((bounds.y - 0.0).abs() < 1e-9);
    assert!((bounds.width - 100.0).abs() < 1e-9);
    assert!((bounds.height - 75.0).abs() < 1e-9, "expected exact height 75.0, got {}", bounds.height);
    assert!(bounds.bottom() < 100.0 - 20.0, "tight bounds must be strictly tighter than control-point hull");
}

#[test]
fn tight_bounds_handles_empty_degenerate_and_non_finite_paths() {
    assert!(Path2D::new().tight_bounds_pt().is_none());
    assert!(Path2D { commands: vec![PathCmd::Close] }.tight_bounds_pt().is_none());

    let single_move = Path2D { commands: vec![PathCmd::MoveTo(PointPt::new(12.5, 34.0))] };
    let b = single_move.tight_bounds_pt().expect("single MoveTo should produce point rect");
    assert!((b.x - 12.5).abs() < 1e-12 && (b.y - 34.0).abs() < 1e-12 && b.width == 0.0 && b.height == 0.0);

    let multi_move = Path2D { commands: vec![PathCmd::MoveTo(PointPt::new(12.5, 34.0)), PathCmd::MoveTo(PointPt::new(2.5, 44.0))] };
    let mb = multi_move.tight_bounds_pt().expect("segmentless multi-MoveTo should produce union bbox");
    assert!((mb.x - 2.5).abs() < 1e-12 && (mb.y - 34.0).abs() < 1e-12 && (mb.width - 10.0).abs() < 1e-12 && (mb.height - 10.0).abs() < 1e-12);

    let nan_path = Path2D { commands: vec![PathCmd::MoveTo(PointPt::new(0.0, 0.0)), PathCmd::LineTo(PointPt::new(f64::NAN, 10.0))] };
    assert!(path_tight_bounds_pt(&nan_path).is_none());

    let inf_path = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::CubicTo { c1: PointPt::new(10.0, f64::INFINITY), c2: PointPt::new(20.0, 10.0), to: PointPt::new(30.0, 0.0) },
        ],
    };
    assert!(path_tight_bounds_pt(&inf_path).is_none());
}

#[test]
fn path_bezpath_round_trip_and_non_finite_filtering() {
    let path = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(1.0, 2.0)),
            PathCmd::LineTo(PointPt::new(10.0, 20.0)),
            PathCmd::QuadTo { control: PointPt::new(15.0, 5.0), to: PointPt::new(25.0, 20.0) },
            PathCmd::CubicTo { c1: PointPt::new(30.0, 30.0), c2: PointPt::new(40.0, 10.0), to: PointPt::new(50.0, 20.0) },
            PathCmd::Close,
        ],
    };
    let round_tripped = bezpath_to_path(&path_to_bezpath(&path));
    assert_eq!(round_tripped, path);

    let hostile = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(f64::NAN, 0.0)),
            PathCmd::LineTo(PointPt::new(5.0, 5.0)),
            PathCmd::CubicTo { c1: PointPt::new(10.0, f64::NEG_INFINITY), c2: PointPt::new(15.0, 5.0), to: PointPt::new(20.0, 5.0) },
        ],
    };
    let sanitized = bezpath_to_path(&path_to_bezpath(&hostile));
    assert_eq!(sanitized.commands, vec![PathCmd::MoveTo(PointPt::new(5.0, 5.0))]);
}

#[test]
fn clipped_xy_broken_axis_spline_emits_native_cubic_to() {
    let mut doc = ProjectDocument::new("Spline Clip Test").unwrap();
    let xs = [0.0, 2.0, 4.0, 6.0, 8.0, 10.0];
    let ys = [1.0, 4.0, 15.0, 3.0, 12.0, 2.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, xs.len()).unwrap();
    for (r, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("d-spline", "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut graph = GraphSheet::new_uninitialized_for_data("g-spline", doc.data_sheet(&SheetId::new("d-spline")).unwrap()).unwrap();
    for s in &mut graph.spec.series {
        s.gdo = GraphicalDataObject::ScatterAndLine {
            marker: None,
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::MonotonicCubicSpline,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.5,
                color: Rgba8::rgb(20, 80, 180),
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
    }
    // Broken X axis + tight Y range [0, 10] forces cubic clipping against both segment and Y bounds.
    graph.spec.x_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(3.5), scale: AxisScale::Linear, length_share: 0.45, ..AxisSegment::default() },
        AxisSegment { min: Some(5.5), max: Some(10.0), scale: AxisScale::Linear, length_share: 0.55, ..AxisSegment::default() },
    ];
    graph.spec.y_axis.segments =
        vec![AxisSegment { min: Some(0.0), max: Some(10.0), scale: AxisScale::Linear, length_share: 1.0, ..AxisSegment::default() }];

    let scene: ChartScene = compile_graph(&graph, &doc).expect("scene should compile");

    let mut cubic_count = 0usize;
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, stroke: Some(_), clip: Some(clip_rect), .. } = prim {
            let mut cur: Option<PointPt> = None;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(p) => cur = Some(p),
                    PathCmd::LineTo(p) => cur = Some(p),
                    PathCmd::CubicTo { c1, c2, to } => {
                        cubic_count += 1;
                        if let Some(p0) = cur {
                            for i in 0..=20 {
                                let t = (i as f64) / 20.0;
                                let pt = eval_cubic_pt(p0, c1, c2, to, t);
                                assert!(point_in_rect(pt, *clip_rect, 1e-3), "clipped spline sample {pt:?} outside clip rect {clip_rect:?}");
                            }
                        }
                        cur = Some(to);
                    }
                    PathCmd::QuadTo { to, .. } => cur = Some(to),
                    PathCmd::Close => {}
                }
            }
        }
    }
    assert!(cubic_count > 0, "clipped broken-axis spline must emit native PathCmd::CubicTo segments instead of 24-step polylines");
}

proptest! {
    #[test]
    fn prop_clip_cubic_containment(
        x0 in -50.0f64..150.0,
        y0 in -50.0f64..150.0,
        x1 in -50.0f64..150.0,
        y1 in -50.0f64..150.0,
        x2 in -50.0f64..150.0,
        y2 in -50.0f64..150.0,
        x3 in -50.0f64..150.0,
        y3 in -50.0f64..150.0,
        rx in 0.0f64..50.0,
        ry in 0.0f64..50.0,
        rw in 1.0f64..100.0,
        rh in 1.0f64..100.0,
    ) {
        let p0 = PointPt::new(x0, y0);
        let c1 = PointPt::new(x1, y1);
        let c2 = PointPt::new(x2, y2);
        let p3 = PointPt::new(x3, y3);
        let rect = RectPt::new(rx, ry, rw, rh);

        let clipped = clip_cubic_to_rect(p0, c1, c2, p3, rect);
        for &(sp0, sc1, sc2, sp3) in &clipped {
            for i in 0..=20 {
                let t = (i as f64) / 20.0;
                let pt = eval_cubic_pt(sp0, sc1, sc2, sp3, t);
                prop_assert!(pt.x.is_finite() && pt.y.is_finite());
                prop_assert!(
                    point_in_rect(pt, rect, 1e-3),
                    "sample {:?} outside {:?}", pt, rect
                );
            }
        }
    }

    #[test]
    fn prop_tight_bounds_encloses_samples_and_fits_in_hull(
        x0 in -100.0f64..100.0,
        y0 in -100.0f64..100.0,
        x1 in -100.0f64..100.0,
        y1 in -100.0f64..100.0,
        x2 in -100.0f64..100.0,
        y2 in -100.0f64..100.0,
        x3 in -100.0f64..100.0,
        y3 in -100.0f64..100.0,
    ) {
        let p0 = PointPt::new(x0, y0);
        let c1 = PointPt::new(x1, y1);
        let c2 = PointPt::new(x2, y2);
        let p3 = PointPt::new(x3, y3);
        let path = Path2D {
            commands: vec![
                PathCmd::MoveTo(p0),
                PathCmd::CubicTo { c1, c2, to: p3 },
            ],
        };
        let bounds = path.tight_bounds_pt().expect("finite cubic must have bounds");

        // All samples must lie within tight bounds.
        for i in 0..=64 {
            let t = (i as f64) / 64.0;
            let pt = eval_cubic_pt(p0, c1, c2, p3, t);
            prop_assert!(point_in_rect(pt, bounds, 1e-7));
        }

        // Tight bounds must lie within control-point hull.
        let hull_min_x = x0.min(x1).min(x2).min(x3);
        let hull_max_x = x0.max(x1).max(x2).max(x3);
        let hull_min_y = y0.min(y1).min(y2).min(y3);
        let hull_max_y = y0.max(y1).max(y2).max(y3);
        prop_assert!(bounds.x >= hull_min_x - 1e-7);
        prop_assert!(bounds.right() <= hull_max_x + 1e-7);
        prop_assert!(bounds.y >= hull_min_y - 1e-7);
        prop_assert!(bounds.bottom() <= hull_max_y + 1e-7);
    }

    #[test]
    fn prop_fit_polyline_preserves_endpoints_and_bounds_error(
        amp in 5.0f64..60.0,
        freq in 0.5f64..2.5,
        phase in 0.0f64..std::f64::consts::TAU,
    ) {
        let n = 160usize;
        let pts: Vec<PointPt> = (0..n)
            .map(|i| {
                let t = (i as f64) / ((n - 1) as f64);
                let x = 20.0 + t * 240.0;
                let y = 120.0 + amp * (t * freq * std::f64::consts::TAU + phase).sin();
                PointPt::new(x, y)
            })
            .collect();

        let fitted = fit_polyline_to_cubics(&pts, DEFAULT_CURVE_FIT_TOLERANCE_PT);
        prop_assert!(fitted.commands.len() >= 2);
        prop_assert!(fitted.commands.len() <= pts.len());

        // Exact start and end preservation.
        prop_assert_eq!(fitted.commands.first(), Some(&PathCmd::MoveTo(pts[0])));
        let end_pt = match fitted.commands.last() {
            Some(PathCmd::LineTo(p) | PathCmd::MoveTo(p)) => Some(*p),
            Some(PathCmd::QuadTo { to, .. } | PathCmd::CubicTo { to, .. }) => Some(*to),
            _ => None,
        };
        prop_assert_eq!(end_pt, pts.last().copied());

        // Sample fitted path and verify every sample stays within 2x of the nominal tolerance
        // (`kurbo::fit_to_bezpath` uses quadrature-estimated error on high-curvature sinusoids).
        let fitted_samples = sample_path_dense(&fitted, 16);
        for sp in fitted_samples {
            let dist = min_dist_to_polyline(sp, &pts);
            prop_assert!(
                dist <= 2.0 * DEFAULT_CURVE_FIT_TOLERANCE_PT,
                "fitted sample {:?} deviated by {} pt (> 0.30 pt)", sp, dist
            );
        }
    }
}

fn sample_path_dense(path: &Path2D, steps_per_seg: usize) -> Vec<PointPt> {
    let mut out = Vec::new();
    let mut cur: Option<PointPt> = None;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                out.push(p);
                cur = Some(p);
            }
            PathCmd::LineTo(p) => {
                if let Some(p0) = cur {
                    for s in 1..=steps_per_seg {
                        let t = (s as f64) / (steps_per_seg as f64);
                        out.push(PointPt::new(p0.x + t * (p.x - p0.x), p0.y + t * (p.y - p0.y)));
                    }
                }
                cur = Some(p);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let Some(p0) = cur {
                    for s in 1..=steps_per_seg {
                        let t = (s as f64) / (steps_per_seg as f64);
                        out.push(eval_cubic_pt(p0, c1, c2, to, t));
                    }
                }
                cur = Some(to);
            }
            PathCmd::QuadTo { control, to } => {
                if let Some(p0) = cur {
                    for s in 1..=steps_per_seg {
                        let t = (s as f64) / (steps_per_seg as f64);
                        let mt = 1.0 - t;
                        out.push(PointPt::new(
                            mt * mt * p0.x + 2.0 * mt * t * control.x + t * t * to.x,
                            mt * mt * p0.y + 2.0 * mt * t * control.y + t * t * to.y,
                        ));
                    }
                }
                cur = Some(to);
            }
            PathCmd::Close => {}
        }
    }
    out
}

fn dist_point_to_segment(p: PointPt, a: PointPt, b: PointPt) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-18 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp_or_lo(0.0, 1.0);
    let qx = a.x + t * dx;
    let qy = a.y + t * dy;
    (p.x - qx).hypot(p.y - qy)
}

fn min_dist_to_polyline(p: PointPt, poly: &[PointPt]) -> f64 {
    poly.windows(2).map(|w| dist_point_to_segment(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
}

#[test]
fn fit_polyline_to_cubics_compresses_hill_and_kde_within_tolerance() {
    // 256-point Hill / 4PL dose-response curve in plot coordinates.
    let n = 256usize;
    let hill: Vec<PointPt> = (0..n)
        .map(|i| {
            let u = (i as f64) / ((n - 1) as f64);
            let log_x = -3.0 + 6.0 * u;
            let y_val = 1.0 / (1.0 + 10.0_f64.powf(-1.4 * log_x));
            PointPt::new(40.0 + u * 300.0, 220.0 - y_val * 160.0)
        })
        .collect();

    let fitted = fit_polyline_to_cubics(&hill, DEFAULT_CURVE_FIT_TOLERANCE_PT);
    let cubic_count = fitted.commands.iter().filter(|c| matches!(c, PathCmd::CubicTo { .. })).count();
    assert!(cubic_count > 0, "expected native CubicTo segments for Hill curve");
    assert!(
        fitted.commands.len() * 5 <= hill.len(),
        "expected >= 5x command reduction: {} commands vs {} input points",
        fitted.commands.len(),
        hill.len()
    );

    // Check bidirectional error between fitted path and input Hill polyline.
    let dense = sample_path_dense(&fitted, 24);
    let max_fit_to_poly = dense.iter().map(|&p| min_dist_to_polyline(p, &hill)).fold(0.0_f64, f64::max);
    assert!(max_fit_to_poly <= DEFAULT_CURVE_FIT_TOLERANCE_PT + 1e-2, "Hill curve fit error {max_fit_to_poly:.4} pt exceeded tolerance");

    // 128-point Gaussian KDE violin profile.
    let kde_n = 128usize;
    let mut right = Vec::with_capacity(kde_n);
    let mut left = Vec::with_capacity(kde_n);
    for i in 0..kde_n {
        let u = (i as f64) / ((kde_n - 1) as f64);
        let z = -3.0 + 6.0 * u;
        let density = (-0.5 * z * z).exp();
        let py = 40.0 + u * 180.0;
        let half_w = density * 28.0;
        right.push(PointPt::new(100.0 + half_w, py));
        left.push(PointPt::new(100.0 - half_w, py));
    }

    let violin = build_fitted_violin_path(&right, &left, DEFAULT_CURVE_FIT_TOLERANCE_PT);
    assert_eq!(violin.commands.last(), Some(&PathCmd::Close));
    assert!(violin.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })), "violin contour should emit native CubicTo segments");
    assert!(
        violin.commands.len() * 5 <= right.len() + left.len(),
        "expected >= 5x command reduction on KDE violin: {} commands vs {} input points",
        violin.commands.len(),
        right.len() + left.len()
    );
}

#[test]
fn fit_polyline_to_cubics_handles_degenerate_and_hostile_inputs() {
    assert!(fit_polyline_to_cubics(&[], 0.15).is_empty());
    assert_eq!(fit_polyline_to_cubics(&[PointPt::new(1.0, 2.0)], 0.15).commands.len(), 1);
    assert_eq!(fit_polyline_to_cubics(&[PointPt::new(0.0, 0.0), PointPt::new(10.0, 10.0)], 0.15).commands.len(), 2);
    // Duplicate points collapse cleanly without NaN or panic.
    let dup = vec![PointPt::new(5.0, 5.0); 20];
    let p_dup = fit_polyline_to_cubics(&dup, 0.15);
    assert_eq!(p_dup.commands, vec![PathCmd::MoveTo(PointPt::new(5.0, 5.0))]);

    // Hostile non-finite points and non-finite tolerance.
    let hostile = vec![
        PointPt::new(f64::NAN, 0.0),
        PointPt::new(0.0, 0.0),
        PointPt::new(10.0, 5.0),
        PointPt::new(f64::INFINITY, 10.0),
        PointPt::new(20.0, 15.0),
        PointPt::new(30.0, 10.0),
        PointPt::new(40.0, 0.0),
    ];
    let p_hostile = fit_polyline_to_cubics(&hostile, f64::NAN);
    assert!(p_hostile.tight_bounds_pt().is_some());
}

#[test]
fn fit_polyline_to_cubics_does_not_collapse_backtracking_collinear_polyline() {
    // Collinear excursion goes out to x=200 before backtracking to x=10; collapsing directly
    // from (0,0) to (10,0) would silently drop (100,0), (200,0), and (50,0).
    let backtrack =
        vec![PointPt::new(0.0, 0.0), PointPt::new(100.0, 0.0), PointPt::new(200.0, 0.0), PointPt::new(50.0, 0.0), PointPt::new(10.0, 0.0)];
    let fitted = fit_polyline_to_cubics(&backtrack, DEFAULT_CURVE_FIT_TOLERANCE_PT);
    let bounds = fitted.tight_bounds_pt().expect("non-empty bounds");
    assert!(
        fitted.commands.len() > 2 && bounds.right() >= 199.5,
        "backtracking collinear polyline must not collapse to 2-point chord: cmds={:?}, bounds={bounds:?}",
        fitted.commands
    );
}

#[test]
fn fit_polyline_to_cubics_large_dense_sawtooth_bounds_fit_error() {
    let n = 2_400usize;
    let pts: Vec<PointPt> = (0..n)
        .map(|i| {
            let x = (i as f64) * 0.25;
            let phase = (i % 16) as f64;
            let y = if phase < 8.0 { phase * 3.0 } else { (16.0 - phase) * 3.0 };
            PointPt::new(x, y)
        })
        .collect();
    let fitted = fit_polyline_to_cubics(&pts, DEFAULT_CURVE_FIT_TOLERANCE_PT);
    let dense = sample_path_dense(&fitted, 16);
    let max_err = dense.iter().map(|&p| min_dist_to_polyline(p, &pts)).fold(0.0_f64, f64::max);
    assert!(max_err <= 1.5 * DEFAULT_CURVE_FIT_TOLERANCE_PT + 1e-2, "fitted dense sawtooth error {max_err:.4} exceeded 1.5x tolerance");
}
