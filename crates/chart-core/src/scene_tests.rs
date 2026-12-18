use super::*;
use curvebook_doc::{CropInsetsPt, ImageMimeKind};

#[test]
fn preflight_checks_paths_images_nonfinite_anchors_transparency_and_negative_clips() {
    // 1. Unclipped path extending off-canvas (including via stroke half-width) emits `path_outside_canvas`.
    let mut s_path = ChartScene::new("pf-path", "Path", 100.0, 100.0, Some(Rgba8::WHITE));
    s_path.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(50.0, 50.0), PointPt::new(100.0, 50.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 10.0)),
        clip: None,
    });
    let issues = preflight_check_scene(&s_path);
    assert!(issues.iter().any(|i| i.code == "path_outside_canvas"), "expected path_outside_canvas: {issues:?}");

    // 2. Path extending off-canvas but clipped inside canvas stays clean.
    let mut s_clipped = ChartScene::new("pf-clip", "Clipped", 100.0, 100.0, Some(Rgba8::WHITE));
    s_clipped.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(-50.0, 50.0), PointPt::new(200.0, 50.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
        clip: Some(RectPt::new(10.0, 10.0, 80.0, 80.0)),
    });
    assert!(preflight_check_scene(&s_clipped).is_empty());

    // 3. Rotated RasterImage whose rotated corners overflow canvas emits `image_outside_canvas`.
    let mut s_img = ChartScene::new("pf-img", "Img", 100.0, 100.0, Some(Rgba8::WHITE));
    s_img.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from("img-1"),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        rgba: vec![255; 16],
        bounds_pt: RectPt::new(75.0, 35.0, 24.0, 30.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 45.0,
        clip: None,
        content_hash: Default::default(),
    }));
    let img_issues = preflight_check_scene(&s_img);
    assert!(img_issues.iter().any(|i| i.code == "image_outside_canvas"), "expected image_outside_canvas: {img_issues:?}");

    // 4. Non-finite text anchor is flagged instead of silently coerced to (0, 0).
    let mut s_nan = ChartScene::new("pf-nan", "NaN", 100.0, 100.0, Some(Rgba8::WHITE));
    s_nan.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Bad anchor"),
        anchor_pt: PointPt::new(f64::NAN, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 8.0, // design-token-exempt: unit test fixture
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let nan_issues = preflight_check_scene(&s_nan);
    assert!(
        nan_issues.iter().any(|i| i.code == "text_outside_canvas" && i.message.contains("non-finite")),
        "expected non-finite text issue: {nan_issues:?}"
    );

    // 5. Fully transparent Text/Path primitives are skipped.
    let mut s_trans = ChartScene::new("pf-trans", "Trans", 100.0, 100.0, Some(Rgba8::WHITE));
    s_trans.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Ghost"),
        anchor_pt: PointPt::new(-50.0, -50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 2.0, // design-token-exempt: unit test fixture
        rotation_deg: 0.0,
        color: Rgba8::TRANSPARENT,
    }));
    s_trans.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(-50.0, 50.0), PointPt::new(200.0, 50.0)),
        fill: Some(FillPaint::solid(Rgba8::TRANSPARENT)),
        stroke: Some(StrokePaint::solid(Rgba8::TRANSPARENT, 0.05)),
        clip: None,
    });
    assert!(preflight_check_scene(&s_trans).is_empty());

    // 6. Negative-width/height PushClip is normalized to zero-extent before pushing.
    let mut s_neg_clip = ChartScene::new("pf-neg", "NegClip", 100.0, 100.0, Some(Rgba8::WHITE));
    s_neg_clip.primitives.push(ScenePrimitive::PushClip { rect: RectPt { x: 20.0, y: 20.0, width: -10.0, height: -10.0 } });
    s_neg_clip.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(-50.0, 50.0), PointPt::new(200.0, 50.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    s_neg_clip.primitives.push(ScenePrimitive::PopClip);
    assert!(preflight_check_scene(&s_neg_clip).is_empty());
}

#[test]
fn with_group_elides_empty_groups_and_wraps_non_empty_groups() {
    let mut scene = ChartScene::new("grp-test", "Groups", 200.0, 100.0, None);
    assert!(scene.primitives.is_empty());

    // Empty group must be completely elided.
    scene.with_group("empty-section", |_scene| {});
    assert!(scene.primitives.is_empty(), "empty with_group must emit zero primitives");

    // Non-empty group wraps emitted primitives with balanced PushGroup / PopGroup.
    scene.with_group("axes", |s| {
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(10.0, 90.0), PointPt::new(190.0, 90.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
    });
    assert_eq!(scene.primitives.len(), 3);
    assert!(matches!(scene.primitives.first(), Some(ScenePrimitive::PushGroup { id }) if id == "axes"));
    assert!(matches!(scene.primitives.get(1), Some(ScenePrimitive::Path { .. })));
    assert!(matches!(scene.primitives.get(2), Some(ScenePrimitive::PopGroup)));

    // ChartScene::new with a background wraps it in a "background" group and reports 3 leading bg primitives.
    let bg_scene = ChartScene::new("grp-bg", "Bg", 200.0, 100.0, Some(Rgba8::WHITE));
    assert_eq!(bg_scene.leading_full_bg_primitive_count(Rgba8::WHITE), 3);
    assert!(bg_scene.has_matching_full_bg_rect(Rgba8::WHITE));
    assert!(matches!(bg_scene.primitives.first(), Some(ScenePrimitive::PushGroup { id }) if id == "background"));
}
