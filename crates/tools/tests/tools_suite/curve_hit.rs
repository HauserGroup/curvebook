use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_palette::Rgba8;
use curvebook_tools::{CurveSnapReadout, PhysicalUnit, hit_test_graph_curves, nearest_point_on_path};
use proptest::prelude::*;

fn eval_cubic(p0: PointPt, c1: PointPt, c2: PointPt, p3: PointPt, t: f64) -> PointPt {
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

#[test]
fn nearest_point_on_line_quad_cubic_and_close_edge() {
    // 1. Straight line from (0, 0) to (100, 0).
    let line = Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(100.0, 0.0));
    let hit = nearest_point_on_path(&line, PointPt::new(42.0, 7.5), 10.0).expect("should hit line");
    assert!((hit.nearest_pt.x - 42.0).abs() < 1e-3);
    assert!((hit.nearest_pt.y - 0.0).abs() < 1e-3);
    assert!((hit.distance_pt - 7.5).abs() < 1e-3);
    assert_eq!(hit.segment_index, 0);
    assert!((hit.t - 0.42).abs() < 1e-3);
    assert!(nearest_point_on_path(&line, PointPt::new(42.0, 7.5), 5.0).is_none());

    // 2. Quadratic Bézier: (0, 0) -> ctrl (50, 100) -> (100, 0); apex at t=0.5 is (50, 50).
    let quad = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::QuadTo { control: PointPt::new(50.0, 100.0), to: PointPt::new(100.0, 0.0) },
        ],
    };
    let q_hit = nearest_point_on_path(&quad, PointPt::new(50.0, 56.0), 10.0).expect("should hit quad apex");
    assert!((q_hit.nearest_pt.x - 50.0).abs() < 1e-2);
    assert!((q_hit.nearest_pt.y - 50.0).abs() < 1e-2);
    assert!((q_hit.distance_pt - 6.0).abs() < 1e-2);

    // 3. Cubic Bézier: (0, 0) -> (0, 100), (100, 100) -> (100, 0); apex at t=0.5 is (50, 75).
    let cubic = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::CubicTo {
                c1: PointPt::new(0.0, 100.0),
                c2: PointPt::new(100.0, 100.0),
                to: PointPt::new(100.0, 0.0),
            },
        ],
    };
    let c_hit = nearest_point_on_path(&cubic, PointPt::new(50.0, 80.0), 10.0).expect("should hit cubic apex");
    assert!((c_hit.nearest_pt.x - 50.0).abs() < 1e-2);
    assert!((c_hit.nearest_pt.y - 75.0).abs() < 1e-2);
    assert!((c_hit.distance_pt - 5.0).abs() < 1e-2);

    // 4. Closed triangle: query near the closing edge (0, 100) -> (0, 0).
    let tri = Path2D::polygon(&[PointPt::new(0.0, 0.0), PointPt::new(100.0, 0.0), PointPt::new(0.0, 100.0)]);
    let close_hit = nearest_point_on_path(&tri, PointPt::new(-3.0, 50.0), 5.0).expect("should hit closing edge");
    assert!((close_hit.nearest_pt.x - 0.0).abs() < 1e-3);
    assert!((close_hit.nearest_pt.y - 50.0).abs() < 1e-3);
    assert_eq!(close_hit.segment_index, 2);
}

#[test]
fn nearest_point_handles_hostile_and_degenerate_inputs() {
    let line = Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(10.0, 10.0));
    assert!(nearest_point_on_path(&Path2D::new(), PointPt::new(0.0, 0.0), 10.0).is_none());
    assert!(nearest_point_on_path(&line, PointPt::new(f64::NAN, 0.0), 10.0).is_none());
    assert!(nearest_point_on_path(&line, PointPt::new(0.0, f64::INFINITY), 10.0).is_none());
    assert!(nearest_point_on_path(&line, PointPt::new(0.0, 0.0), f64::NAN).is_none());
    assert!(nearest_point_on_path(&line, PointPt::new(0.0, 0.0), -1.0).is_none());

    let hostile = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(f64::NAN, 0.0)),
            PathCmd::LineTo(PointPt::new(10.0, 10.0)),
            PathCmd::CubicTo {
                c1: PointPt::new(f64::INFINITY, 0.0),
                c2: PointPt::new(20.0, 10.0),
                to: PointPt::new(30.0, 10.0),
            },
            PathCmd::MoveTo(PointPt::new(50.0, 50.0)),
            PathCmd::LineTo(PointPt::new(60.0, 50.0)),
        ],
    };
    let hit = nearest_point_on_path(&hostile, PointPt::new(55.0, 52.0), 5.0).expect("valid trailing segment should still be hittable");
    assert!((hit.nearest_pt.x - 55.0).abs() < 1e-3);
    assert!((hit.distance_pt - 2.0).abs() < 1e-3);
}

#[test]
fn hit_test_graph_curves_respects_clip_stroke_and_readout_format() {
    let mut scene = ChartScene::new("g-hit", "Curve Hit", 300.0, 200.0, None);
    scene.plot_rect_pt = RectPt::new(20.0, 20.0, 260.0, 160.0);

    // Primitive 0: invisible transparent stroke (must be ignored).
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(30.0, 100.0), PointPt::new(250.0, 100.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::TRANSPARENT, 2.0)),
        clip: Some(scene.plot_rect_pt),
    });

    // Primitive 1: visible cubic curve clipped to left half [20, 150].
    let clip_left = RectPt::new(20.0, 20.0, 130.0, 160.0);
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(30.0, 120.0)),
                PathCmd::CubicTo {
                    c1: PointPt::new(70.0, 40.0),
                    c2: PointPt::new(110.0, 40.0),
                    to: PointPt::new(200.0, 120.0),
                },
            ],
        },
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::rgb(20, 90, 180), 1.75)),
        clip: Some(clip_left),
    });

    // Query near the curve inside clip_left -> hits primitive 1.
    let target_on_curve = eval_cubic(
        PointPt::new(30.0, 120.0),
        PointPt::new(70.0, 40.0),
        PointPt::new(110.0, 40.0),
        PointPt::new(200.0, 120.0),
        0.35,
    );
    let scene_hit = hit_test_graph_curves(&scene, PointPt::new(target_on_curve.x, target_on_curve.y + 2.0), 6.0)
        .expect("should hit visible curve inside clip");
    assert_eq!(scene_hit.primitive_index, 1);
    assert!(scene_hit.hit.distance_pt <= 2.05);

    // Query near the unclipped tail at x=195 (outside clip_left) -> None.
    assert!(hit_test_graph_curves(&scene, PointPt::new(195.0, 118.0), 6.0).is_none());

    // Format snapped readout in points, inches, and JSON.
    let readout = CurveSnapReadout::from_hit(scene_hit.hit);
    assert!(readout.format_compact().ends_with(" pt"));
    assert!(readout.format_in_unit(PhysicalUnit::Inches).ends_with(" in"));
    assert_eq!(readout.to_json()["kind"], "curve_snap");
}

proptest! {
    #[test]
    fn prop_nearest_point_on_cubic_matches_dense_sampling(
        x0 in -50.0f64..150.0,
        y0 in -50.0f64..150.0,
        x1 in -50.0f64..150.0,
        y1 in -50.0f64..150.0,
        x2 in -50.0f64..150.0,
        y2 in -50.0f64..150.0,
        x3 in -50.0f64..150.0,
        y3 in -50.0f64..150.0,
        qx in -60.0f64..160.0,
        qy in -60.0f64..160.0,
    ) {
        let p0 = PointPt::new(x0, y0);
        let c1 = PointPt::new(x1, y1);
        let c2 = PointPt::new(x2, y2);
        let p3 = PointPt::new(x3, y3);
        let q = PointPt::new(qx, qy);

        let path = Path2D {
            commands: vec![PathCmd::MoveTo(p0), PathCmd::CubicTo { c1, c2, to: p3 }],
        };
        let hit = nearest_point_on_path(&path, q, 1000.0).expect("must find nearest point within 1000 pt");

        // Distance reported must match Euclidean distance to returned nearest_pt.
        let exact_d = (hit.nearest_pt.x - q.x).hypot(hit.nearest_pt.y - q.y);
        prop_assert!((hit.distance_pt - exact_d).abs() < 1e-5);
        prop_assert!(hit.t >= -1e-9 && hit.t <= 1.0 + 1e-9);

        // Analytic nearest distance must be <= dense brute-force minimum (+ 1e-2 pt accuracy).
        let mut brute_min = f64::INFINITY;
        for i in 0..=200 {
            let t = (i as f64) / 200.0;
            let sp = eval_cubic(p0, c1, c2, p3, t);
            brute_min = brute_min.min((sp.x - q.x).hypot(sp.y - q.y));
        }
        prop_assert!(
            hit.distance_pt <= brute_min + 1e-2,
            "kurbo nearest {} > brute-force min {}", hit.distance_pt, brute_min
        );
    }
}
