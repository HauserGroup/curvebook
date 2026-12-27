use curvebook_chart::{PointPt, RectPt};
use curvebook_tools::bbox::{
    BboxCursor, BboxHandle, MIN_EDGE_HANDLE_SPAN_PT, ResizeOptions, hit_handle, in_rotate_zone, normalize_deg_180, resize_rect_for_drag,
    rotate_deg_for_drag, rotation_handle_pos,
};
use curvebook_tools::canvas::{PhysicalUnit, compute_edge_scroll_delta};
use curvebook_tools::guides::{SnapOrientation, SnapSolveInput, SnapSource, UserGuide, solve_snap_guides};
use curvebook_tools::readout::GestureReadout;
use curvebook_tools::unit_expr::{DecimalLocale, DimensionUnit, UnitExprError, UnitExprOptions, eval_dimension_pt};
use proptest::prelude::*;

#[test]
fn all_eight_handles_have_distinct_slugs_labels_opposites_and_cursors() {
    let rect = RectPt::new(10.0, 20.0, 120.0, 60.0);
    let mut slugs = std::collections::BTreeSet::new();
    let mut labels = std::collections::BTreeSet::new();
    let mut refs = std::collections::BTreeSet::new();
    for h in BboxHandle::ALL {
        assert!(slugs.insert(h.slug()), "duplicate slug {}", h.slug());
        assert!(labels.insert(h.label()), "duplicate label {}", h.label());
        assert!(refs.insert(h.reference_index()), "duplicate ref idx {}", h.reference_index());
        assert_ne!(h.reference_index(), 4, "center index 4 is reserved");
        assert_eq!(h.opposite().opposite(), h);
        assert_eq!(hit_handle(rect, h.pos(rect), 3.0), Some(h));
    }
    assert_eq!(BboxHandle::TopLeft.cursor(), BboxCursor::ResizeNwSe);
    assert_eq!(BboxHandle::BottomRight.cursor(), BboxCursor::ResizeNwSe);
    assert_eq!(BboxHandle::TopRight.cursor(), BboxCursor::ResizeNeSw);
    assert_eq!(BboxHandle::BottomLeft.cursor(), BboxCursor::ResizeNeSw);
    assert_eq!(BboxHandle::Left.cursor(), BboxCursor::ResizeHorizontal);
    assert_eq!(BboxHandle::Right.cursor(), BboxCursor::ResizeHorizontal);
    assert_eq!(BboxHandle::Top.cursor(), BboxCursor::ResizeVertical);
    assert_eq!(BboxHandle::Bottom.cursor(), BboxCursor::ResizeVertical);
}

#[test]
fn hit_handle_suppresses_edge_midpoints_below_min_span_and_handles_non_finite() {
    let tiny = RectPt::new(0.0, 0.0, MIN_EDGE_HANDLE_SPAN_PT - 2.0, MIN_EDGE_HANDLE_SPAN_PT - 2.0);
    assert_eq!(hit_handle(tiny, PointPt::new(0.0, 0.0), 2.0), Some(BboxHandle::TopLeft));
    assert_eq!(hit_handle(tiny, PointPt::new(tiny.width * 0.5, 0.0), 1.0), None);
    assert_eq!(hit_handle(tiny, PointPt::new(f64::NAN, 0.0), 2.0), None);
    assert_eq!(hit_handle(tiny, PointPt::new(0.0, 0.0), -1.0), None);
}

#[test]
fn proportional_corner_drag_on_wide_box_resists_cross_axis_jitter() {
    let wide = RectPt::new(0.0, 0.0, 300.0, 20.0);
    let opts = ResizeOptions { proportional: true, ..Default::default() };
    let r = resize_rect_for_drag(wide, BboxHandle::BottomRight, PointPt::new(300.0, 21.0), opts);
    assert!((r.width - 300.0).abs() < 0.5, "small cross-axis slip should barely change width: {r:?}");
    assert!((r.width / r.height - 15.0).abs() < 1e-6);

    let mut last_w = wide.width;
    for i in 1..=10 {
        let step = 3.0 * f64::from(i);
        let slip = f64::from(i % 2);
        let next = resize_rect_for_drag(wide, BboxHandle::BottomRight, PointPt::new(300.0 + step, 20.0 + slip), opts);
        assert!(next.width > last_w, "step {i}: expected monotonic growth, got {} <= {last_w}", next.width);
        last_w = next.width;
    }
}

#[test]
fn rotation_handle_and_rotate_zone_and_angle_snapping() {
    let rect = RectPt::new(20.0, 40.0, 100.0, 50.0);
    assert_eq!(rotation_handle_pos(rect, 18.0), PointPt::new(70.0, 22.0));
    assert_eq!(in_rotate_zone(rect, PointPt::new(12.0, 32.0), 4.0, 20.0), Some(BboxHandle::TopLeft));
    assert_eq!(in_rotate_zone(rect, PointPt::new(30.0, 50.0), 4.0, 20.0), None);
    assert_eq!(normalize_deg_180(360.0), 0.0);
    assert_eq!(normalize_deg_180(-180.0), 180.0);
    assert_eq!(normalize_deg_180(f64::NAN), 0.0);

    let snapped = rotate_deg_for_drag(PointPt::new(0.0, 0.0), PointPt::new(10.0, 0.0), PointPt::new(10.0, 10.0), 0.0, Some(15.0));
    assert!((snapped - 45.0).abs() < 1e-9);
}

#[test]
fn smart_guides_solve_equal_vertical_gap_and_centered_horizontal_gap() {
    // Centered between two horizontal siblings: [0..50] and [150..200], cand width 40 => centered at x = 80 (gap 30 on each side).
    let h_sibs = [RectPt::new(0.0, 20.0, 50.0, 40.0), RectPt::new(150.0, 20.0, 50.0, 40.0)];
    let h_out = solve_snap_guides(&SnapSolveInput {
        candidate: RectPt::new(82.0, 20.0, 40.0, 40.0),
        page_bounds: None,
        page_margin_pt: None,
        siblings: &h_sibs,
        plot_origins: &[],
        user_guides: &[],
        snap_to_grid: false,
        grid_pt: 6.0,
        tolerance_pt: 5.0,
        resize_handle: None,
        min_span_pt: 12.0,
    });
    assert!((h_out.snapped_rect.x - 80.0).abs() < 1e-9);
    assert!(h_out.guides.iter().any(|g| g.source == SnapSource::EqualGap && g.orientation == SnapOrientation::Horizontal));

    // Continuing vertical gap: [20..60] and [80..120] (gap 20) => cand near y = 140 snaps to 140.
    let v_sibs = [RectPt::new(10.0, 20.0, 60.0, 40.0), RectPt::new(10.0, 80.0, 60.0, 40.0)];
    let v_out = solve_snap_guides(&SnapSolveInput {
        candidate: RectPt::new(10.0, 143.0, 60.0, 40.0),
        page_bounds: None,
        page_margin_pt: None,
        siblings: &v_sibs,
        plot_origins: &[],
        user_guides: &[],
        snap_to_grid: false,
        grid_pt: 6.0,
        tolerance_pt: 5.0,
        resize_handle: None,
        min_span_pt: 12.0,
    });
    assert!((v_out.snapped_rect.y - 140.0).abs() < 1e-9);
    assert!(v_out.guides.iter().any(|g| g.source == SnapSource::EqualGap && g.orientation == SnapOrientation::Vertical));
}

#[test]
fn readout_formats_units_and_sanitizes_negative_zero_and_nan() {
    let mv = GestureReadout::from_move(RectPt::new(10.0, 10.0, 50.0, 50.0), RectPt::new(10.0, 10.0, 50.0, 50.0));
    assert_eq!(mv.format_compact(), "Δx +0.0, Δy +0.0 pt");

    let rs = GestureReadout::from_resize(RectPt::new(0.0, 0.0, 72.0, 36.0));
    assert_eq!(rs.format_in_unit(PhysicalUnit::Inches), "1.00 × 0.50 in");
    assert!(rs.format_in_unit(PhysicalUnit::Millimeters).ends_with(" mm"));

    let rot = GestureReadout::from_rotate(f64::NAN);
    assert_eq!(rot.format_compact(), "0.0°");
}

fn arb_handle() -> impl Strategy<Value = BboxHandle> {
    prop::sample::select(BboxHandle::ALL.to_vec())
}

proptest! {
    #[test]
    fn prop_resize_rect_always_finite_and_respects_min_span_and_anchors(
        x in -500.0_f64..500.0,
        y in -500.0_f64..500.0,
        w in 20.0_f64..400.0,
        h in 20.0_f64..400.0,
        px in -600.0_f64..1000.0,
        py in -600.0_f64..1000.0,
        handle in arb_handle(),
        proportional in any::<bool>(),
        from_center in any::<bool>(),
        min_span in 8.0_f64..24.0,
    ) {
        let initial = RectPt::new(x, y, w, h);
        let opts = ResizeOptions {
            proportional,
            from_center,
            min_width_pt: min_span,
            min_height_pt: min_span,
        };
        let out = resize_rect_for_drag(initial, handle, PointPt::new(px, py), opts);
        prop_assert!(out.x.is_finite() && out.y.is_finite() && out.width.is_finite() && out.height.is_finite());
        prop_assert!(out.width + 1e-6 >= min_span);
        prop_assert!(out.height + 1e-6 >= min_span);

        if from_center {
            prop_assert!((out.center().x - initial.center().x).abs() < 1e-5);
            prop_assert!((out.center().y - initial.center().y).abs() < 1e-5);
        } else if !proportional {
            let opp_before = handle.opposite().pos(initial);
            let opp_after = handle.opposite().pos(out);
            let (ax, ay) = handle.axes();
            if ax {
                prop_assert!((opp_after.x - opp_before.x).abs() < 1e-5);
            }
            if ay {
                prop_assert!((opp_after.y - opp_before.y).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn prop_solve_snap_guides_move_is_bounded_by_tolerance(
        cx in 0.0_f64..400.0,
        cy in 0.0_f64..400.0,
        cw in 20.0_f64..150.0,
        ch in 20.0_f64..150.0,
        sx in 0.0_f64..400.0,
        sy in 0.0_f64..400.0,
        tol in 1.0_f64..10.0,
    ) {
        let cand = RectPt::new(cx, cy, cw, ch);
        let sibs = [RectPt::new(sx, sy, 60.0, 40.0)];
        let out = solve_snap_guides(&SnapSolveInput {
            candidate: cand,
            page_bounds: Some(RectPt::new(0.0, 0.0, 500.0, 500.0)),
            page_margin_pt: Some(36.0),
            siblings: &sibs,
            plot_origins: &[],
            user_guides: &[],
            snap_to_grid: true,
            grid_pt: 6.0,
            tolerance_pt: tol,
            resize_handle: None,
            min_span_pt: 12.0,
        });
        prop_assert!(out.snapped_rect.x.is_finite() && out.snapped_rect.y.is_finite());
        prop_assert!((out.snapped_rect.x - cand.x).abs() <= tol + 1e-6);
        prop_assert!((out.snapped_rect.y - cand.y).abs() <= tol + 1e-6);
        prop_assert!((out.snapped_rect.width - cand.width).abs() < 1e-9);
        prop_assert!((out.snapped_rect.height - cand.height).abs() < 1e-9);
    }

    #[test]
    fn prop_unit_expr_roundtrips_under_dot_and_comma_locales(
        val in 0.1_f64..10_000.0,
        divisor in 1.0_f64..20.0,
    ) {
        let dot_str = format!("{val:.3} mm / {divisor:.2}");
        let comma_str = dot_str.replace('.', ",");
        let dot_pt = eval_dimension_pt(&dot_str, UnitExprOptions { locale: DecimalLocale::DotComma, ..Default::default() });
        let comma_pt = eval_dimension_pt(&comma_str, UnitExprOptions { locale: DecimalLocale::CommaSemicolon, ..Default::default() });
        prop_assert!(dot_pt.is_ok() && comma_pt.is_ok());
        if let (Ok(a), Ok(b)) = (dot_pt, comma_pt) {
            prop_assert!((a - b).abs() < 1e-6, "dot={a} vs comma={b}");
        }
    }

    #[test]
    fn prop_edge_scroll_delta_clamps_velocity_and_pan_bounds(
        px in -100.0_f64..900.0,
        py in -100.0_f64..700.0,
        pan_x in -1500.0_f64..1500.0,
        pan_y in -1500.0_f64..1500.0,
        max_step in 1.0_f64..32.0,
        max_pan in 100.0_f64..2000.0,
    ) {
        let vp = RectPt::new(0.0, 0.0, 800.0, 600.0);
        let d = compute_edge_scroll_delta(vp, PointPt::new(px, py), [pan_x, pan_y], 28.0, max_step, max_pan);
        prop_assert!(d[0].is_finite() && d[1].is_finite());
        prop_assert!(d[0].abs() <= max_step + 1e-9);
        prop_assert!(d[1].abs() <= max_step + 1e-9);
        if pan_x.abs() <= max_pan {
            prop_assert!((pan_x + d[0]).abs() <= max_pan + 1e-9);
        }
        if pan_y.abs() <= max_pan {
            prop_assert!((pan_y + d[1]).abs() <= max_pan + 1e-9);
        }
    }
}

#[test]
fn user_guide_snapping_works_in_move_and_resize_modes() {
    let guides =
        [UserGuide { orientation: SnapOrientation::Vertical, pos_pt: 120.0 }, UserGuide { orientation: SnapOrientation::Horizontal, pos_pt: 85.0 }];
    let mv = solve_snap_guides(&SnapSolveInput {
        candidate: RectPt::new(122.0, 83.0, 60.0, 40.0),
        page_bounds: Some(RectPt::new(0.0, 0.0, 400.0, 300.0)),
        page_margin_pt: None,
        siblings: &[],
        plot_origins: &[],
        user_guides: &guides,
        snap_to_grid: false,
        grid_pt: 6.0,
        tolerance_pt: 5.0,
        resize_handle: None,
        min_span_pt: 12.0,
    });
    assert!((mv.snapped_rect.x - 120.0).abs() < 1e-9);
    assert!((mv.snapped_rect.y - 85.0).abs() < 1e-9);
    assert!(mv.guides.iter().any(|g| g.source == SnapSource::UserGuide));

    let rs = solve_snap_guides(&SnapSolveInput {
        candidate: RectPt::new(40.0, 20.0, 78.0, 40.0), // right = 118, within 5pt of 120
        page_bounds: Some(RectPt::new(0.0, 0.0, 400.0, 300.0)),
        page_margin_pt: None,
        siblings: &[],
        plot_origins: &[],
        user_guides: &guides,
        snap_to_grid: false,
        grid_pt: 6.0,
        tolerance_pt: 5.0,
        resize_handle: Some(BboxHandle::Right),
        min_span_pt: 12.0,
    });
    assert!((rs.snapped_rect.right() - 120.0).abs() < 1e-9);
    assert!((rs.snapped_rect.x - 40.0).abs() < 1e-9);
}

#[test]
fn unit_expr_handles_all_units_locales_and_error_guards() {
    let dot = UnitExprOptions::default();
    let comma = UnitExprOptions { locale: DecimalLocale::CommaSemicolon, ..Default::default() };

    assert!((eval_dimension_pt("89 mm", dot).unwrap_or(-1.0) - 89.0 * 72.0 / 25.4).abs() < 1e-9);
    assert!((eval_dimension_pt("3.5 in", dot).unwrap_or(-1.0) - 252.0).abs() < 1e-9);
    assert!((eval_dimension_pt("3,5 in", comma).unwrap_or(-1.0) - 252.0).abs() < 1e-9);
    assert!((eval_dimension_pt("180 / 2", dot).unwrap_or(-1.0) - 90.0).abs() < 1e-9);
    assert!((eval_dimension_pt("(10 + 5) * 2 pt", dot).unwrap_or(-1.0) - 30.0).abs() < 1e-9);
    assert!((eval_dimension_pt("2,54 cm", comma).unwrap_or(-1.0) - 72.0).abs() < 1e-9);
    assert!((eval_dimension_pt("96 px", UnitExprOptions { dpi: 96.0, ..dot }).unwrap_or(-1.0) - 72.0).abs() < 1e-9);
    assert_eq!(eval_dimension_pt("10 / 0", dot), Err(UnitExprError::DivisionByZero));
    assert_eq!(eval_dimension_pt("10 mm * 2 mm", dot), Err(UnitExprError::IncompatibleUnits));
    assert!(matches!(eval_dimension_pt(&"1".repeat(300), dot), Err(UnitExprError::InputTooLong { .. })));
    assert_eq!(eval_dimension_pt("10", UnitExprOptions { default_unit: DimensionUnit::Inches, ..dot }), Ok(720.0));
}

#[test]
fn resize_rect_from_center_preserves_center_when_cross_axis_clamps_to_min_span() {
    let initial = RectPt::new(0.0, 0.0, 20.0, 20.0);
    let opts = ResizeOptions { proportional: false, from_center: true, min_width_pt: 22.5, min_height_pt: 22.5 };
    for handle in [BboxHandle::Top, BboxHandle::Bottom, BboxHandle::Left, BboxHandle::Right] {
        let out = resize_rect_for_drag(initial, handle, PointPt::new(0.0, 0.0), opts);
        assert!(out.width + 1e-6 >= opts.min_width_pt);
        assert!(out.height + 1e-6 >= opts.min_height_pt);
        assert!((out.center().x - initial.center().x).abs() < 1e-9, "handle={handle:?} shifted center.x: {out:?}");
        assert!((out.center().y - initial.center().y).abs() < 1e-9, "handle={handle:?} shifted center.y: {out:?}");
    }
}
