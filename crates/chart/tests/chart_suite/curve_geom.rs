use curvebook_chart::curve_geom::{bezpath_to_path, clip_cubic_to_rect, path_tight_bounds_pt, path_to_bezpath};
use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AxisSegment, Cell, ConnectingLineStyle, DataSheet, GraphSheet, GraphicalDataObject, LineConnectionKind, ProjectDocument, SheetId,
    SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_math::AxisScale;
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
    PointPt::new(
        w0 * p0.x + w1 * c1.x + w2 * c2.x + w3 * p3.x,
        w0 * p0.y + w1 * c1.y + w2 * c2.y + w3 * p3.y,
    )
}

fn point_in_rect(p: PointPt, r: RectPt, tol: f64) -> bool {
    p.x >= r.x - tol && p.x <= r.right() + tol && p.y >= r.y - tol && p.y <= r.bottom() + tol
}

#[test]
fn clip_cubic_fast_accept_and_reject() {
    let rect = RectPt::new(10.0, 20.0, 100.0, 80.0);
    // Entirely inside
    let inside = clip_cubic_to_rect(
        PointPt::new(20.0, 30.0),
        PointPt::new(40.0, 90.0),
        PointPt::new(80.0, 25.0),
        PointPt::new(100.0, 70.0),
        rect,
    );
    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].0, PointPt::new(20.0, 30.0));
    assert_eq!(inside[0].3, PointPt::new(100.0, 70.0));

    // Entirely outside
    let outside = clip_cubic_to_rect(
        PointPt::new(200.0, 200.0),
        PointPt::new(220.0, 250.0),
        PointPt::new(240.0, 210.0),
        PointPt::new(260.0, 230.0),
        rect,
    );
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
            assert!(
                point_in_rect(pt, rect, 1e-4),
                "clipped cubic sample {pt:?} outside rect {rect:?}"
            );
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
            PathCmd::CubicTo {
                c1: PointPt::new(0.0, 100.0),
                c2: PointPt::new(100.0, 100.0),
                to: PointPt::new(100.0, 0.0),
            },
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

    let nan_path = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::LineTo(PointPt::new(f64::NAN, 10.0)),
        ],
    };
    assert!(path_tight_bounds_pt(&nan_path).is_none());

    let inf_path = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::CubicTo {
                c1: PointPt::new(10.0, f64::INFINITY),
                c2: PointPt::new(20.0, 10.0),
                to: PointPt::new(30.0, 0.0),
            },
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
            PathCmd::CubicTo {
                c1: PointPt::new(30.0, 30.0),
                c2: PointPt::new(40.0, 10.0),
                to: PointPt::new(50.0, 20.0),
            },
            PathCmd::Close,
        ],
    };
    let round_tripped = bezpath_to_path(&path_to_bezpath(&path));
    assert_eq!(round_tripped, path);

    let hostile = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(f64::NAN, 0.0)),
            PathCmd::LineTo(PointPt::new(5.0, 5.0)),
            PathCmd::CubicTo {
                c1: PointPt::new(10.0, f64::NEG_INFINITY),
                c2: PointPt::new(15.0, 5.0),
                to: PointPt::new(20.0, 5.0),
            },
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
    graph.spec.y_axis.segments = vec![AxisSegment {
        min: Some(0.0),
        max: Some(10.0),
        scale: AxisScale::Linear,
        length_share: 1.0,
        ..AxisSegment::default()
    }];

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
                                assert!(
                                    point_in_rect(pt, *clip_rect, 1e-3),
                                    "clipped spline sample {pt:?} outside clip rect {clip_rect:?}"
                                );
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
    assert!(
        cubic_count > 0,
        "clipped broken-axis spline must emit native PathCmd::CubicTo segments instead of 24-step polylines"
    );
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
}
