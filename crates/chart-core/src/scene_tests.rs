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
        rgba: curvebook_doc::SharedVec::from_vec(vec![255; 16]),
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

#[test]
fn detect_inlay_overlaps_catches_inlay_and_data_collisions_without_false_positives() {
    use curvebook_doc::{AnnotationShapeKind, GraphAnnotation, ProjectDocument, RectPt as DocRectPt};
    use curvebook_palette::LineDashStyle;

    // 1. Non-overlapping stacked inlays inside plot area away from data -> clean.
    let mut clean = ChartScene::new("inlay-clean", "Clean", 440.0, 304.0, Some(Rgba8::WHITE));
    clean.plot_rect_pt = RectPt::new(56.0, 28.0, 360.0, 224.0);
    clean.inlay_bounds.push(SceneInlayBounds {
        kind: SceneInlayKind::Legend,
        label: String::from("Legend"),
        bounds_pt: RectPt::new(64.0, 36.0, 100.0, 34.0),
        plot_rect_pt: None,
    });
    clean.inlay_bounds.push(SceneInlayBounds {
        kind: SceneInlayKind::ModelEquation,
        label: String::from("ModelEquation #0"),
        bounds_pt: RectPt::new(64.0, 78.0, 140.0, 34.0),
        plot_rect_pt: None,
    });
    clean.inlay_bounds.push(SceneInlayBounds {
        kind: SceneInlayKind::EmbeddedResultTable,
        label: String::from("EmbeddedResultTable #1"),
        bounds_pt: RectPt::new(64.0, 120.0, 150.0, 56.0),
        plot_rect_pt: None,
    });
    clean.with_group("series-0-wt", |s| {
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(64.0, 230.0), PointPt::new(400.0, 200.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::rgb(0, 114, 178), 1.5)),
            clip: Some(s.plot_rect_pt),
        });
    });
    clean.plotted_points.push(PlottedPointMeta {
        center_pt: PointPt::new(300.0, 210.0),
        radius_pt: 3.0,
        source_cell: SourceCellId { sheet_id: curvebook_doc::SheetId::new("ds-1"), row: 0, col: 0, subcol: 0 },
        series_label: String::from("WT"),
        value_summary: String::new(),
    });
    assert!(detect_inlay_overlaps(&clean).is_empty(), "non-overlapping inlays must stay clean: {:?}", detect_inlay_overlaps(&clean));

    // 2. Overlapping Legend and ModelEquation -> emits `inlay_overlap`.
    let mut ov = clean.clone();
    ov.inlay_bounds[1].bounds_pt = RectPt::new(64.0, 62.0, 140.0, 34.0);
    let ov_issues = detect_inlay_overlaps(&ov);
    assert!(ov_issues.iter().any(|i| i.code == "inlay_overlap"), "expected inlay_overlap: {ov_issues:?}");
    assert!(!ov_issues.iter().any(|i| i.code == "inlay_overlaps_data"), "unexpected data overlap: {ov_issues:?}");

    // 3. Inset table crossing a curve segment AND covering a plotted point -> emits exactly one `inlay_overlaps_data`.
    let mut curve_hit = clean.clone();
    curve_hit.inlay_bounds[2].bounds_pt = RectPt::new(220.0, 195.0, 100.0, 40.0);
    let hit_issues = detect_inlay_overlaps(&curve_hit);
    let data_hits: Vec<_> = hit_issues.iter().filter(|i| i.code == "inlay_overlaps_data").collect();
    assert_eq!(data_hits.len(), 1, "expected exactly one inlay_overlaps_data per offending inlay: {hit_issues:?}");

    // 3b. Pure curve intersection with zero plotted_points inside the box also triggers `inlay_overlaps_data`.
    let mut curve_only = clean.clone();
    curve_only.plotted_points.clear();
    curve_only.inlay_bounds[2].bounds_pt = RectPt::new(140.0, 205.0, 80.0, 35.0);
    let curve_only_issues = detect_inlay_overlaps(&curve_only);
    assert!(
        curve_only_issues.iter().any(|i| i.code == "inlay_overlaps_data"),
        "curve crossing inlay must trigger inlay_overlaps_data: {curve_only_issues:?}"
    );

    // 4. LineOrArrow and Shape annotations do NOT register as inlays and do NOT trigger false overlap warnings.
    let mut ann_scene = clean;
    let doc = ProjectDocument::default();
    let anns = [
        GraphAnnotation::LineOrArrow {
            start_pt: (64.0, 36.0),
            end_pt: (310.0, 215.0),
            arrowhead: true,
            dash: LineDashStyle::Solid,
            color: Rgba8::BLACK,
            width_pt: Some(1.0),
        },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Rectangle,
            bounds_pt: DocRectPt::new(64.0, 36.0, 250.0, 190.0),
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0, // design-token-exempt: unit test fixture
            dash: LineDashStyle::Dashed,
            fill_color: None,
        },
    ];
    let inlay_count_before = ann_scene.inlay_bounds.len();
    crate::scales::render_annotations(&anns, &doc, None, &mut ann_scene);
    assert_eq!(ann_scene.inlay_bounds.len(), inlay_count_before, "LineOrArrow and Shape must not record inlay_bounds");
    assert!(detect_inlay_overlaps(&ann_scene).is_empty(), "LineOrArrow and Shape must not cause false overlap warnings");
}

#[test]
fn inset_fit_summary_and_ungrouped_legend_do_not_self_collide_in_preflight() {
    use curvebook_doc::{LegendSpec, ProjectDocument};
    use curvebook_palette::LineDashStyle;

    use crate::fit_summary::{FitSummaryEntry, FitSummaryMetric, render_fit_summary_card};
    use crate::scales::{LegendEntry, render_legend};

    let mut scene = ChartScene::new("inlay-self", "SelfCheck", 440.0, 304.0, Some(Rgba8::WHITE));
    scene.plot_rect_pt = RectPt::new(56.0, 28.0, 360.0, 224.0);
    // Data curve runs along the bottom of the plot, well clear of top-left and top-right insets.
    scene.with_group("series-0-wt", |s| {
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(64.0, 232.0), PointPt::new(400.0, 224.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::rgb(0, 114, 178), 1.5)),
            clip: Some(s.plot_rect_pt),
        });
    });

    // 1. Inset FitSummary (emits PushClip + swatch rects + divider rules, ungrouped) in top-left.
    let fit_entries = vec![
        FitSummaryEntry {
            series_label: String::from("Wild-Type"),
            equation_label: String::from("4PL"),
            color: Rgba8::rgb(0, 114, 178),
            converged: true,
            ambiguous: false,
            imported_label: None,
            metrics: vec![FitSummaryMetric { label: String::from("EC50"), formatted_value: String::from("1.41e-7") }],
        },
        FitSummaryEntry {
            series_label: String::from("Variant R1"),
            equation_label: String::from("4PL"),
            color: Rgba8::rgb(213, 94, 0),
            converged: true,
            ambiguous: false,
            imported_label: None,
            metrics: vec![FitSummaryMetric { label: String::from("EC50"), formatted_value: String::from("1.12e-6") }],
        },
    ];
    render_fit_summary_card(&mut scene, &fit_entries, RectPt::new(64.0, 36.0, 128.0, 74.0), 8.0, true);

    // 2. Ungrouped Legend placed inside top-right of plot_rect_pt away from the FitSummary and data curve.
    let legend_spec = LegendSpec { visible: true, bordered: true, position_pt: Some((290.0, 36.0)), ..LegendSpec::default() };
    let legend_entries = vec![
        LegendEntry::line(String::from("Wild-Type"), Rgba8::rgb(0, 114, 178), LineDashStyle::Solid),
        LegendEntry::line(String::from("Variant R1"), Rgba8::rgb(213, 94, 0), LineDashStyle::Dashed),
    ];
    render_legend(&legend_spec, &legend_entries, &ProjectDocument::default(), None, &mut scene);

    assert_eq!(scene.inlay_bounds.len(), 2);
    let issues = detect_inlay_overlaps(&scene);
    assert!(issues.is_empty(), "inset FitSummary and ungrouped Legend must not self-collide: {issues:?}");

    // 3. Moving an inset FitSummary directly across the data curve MUST still emit `inlay_overlaps_data`.
    render_fit_summary_card(&mut scene, &fit_entries, RectPt::new(160.0, 196.0, 128.0, 48.0), 8.0, true);
    let hit_issues = detect_inlay_overlaps(&scene);
    assert!(
        hit_issues.iter().any(|i| i.code == "inlay_overlaps_data"),
        "inset FitSummary crossing real curve must still report inlay_overlaps_data: {hit_issues:?}"
    );
}

#[test]
fn preflight_skips_empty_clipped_text_and_flags_non_finite_font_size_and_path_bbox_works() {
    // invisible text inside empty clip emits zero preflight warnings.
    let mut s_empty_clip = ChartScene::new("pf-empty-clip", "Empty Clip", 100.0, 100.0, Some(Rgba8::WHITE));
    s_empty_clip.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(10.0, 10.0, 0.0, 0.0) });
    s_empty_clip.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Hidden Tiny"),
        anchor_pt: PointPt::new(50.0, 50.0),
        font_size_pt: 2.0, // design-token-exempt: unit test fixture
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    s_empty_clip.primitives.push(ScenePrimitive::PopClip);
    assert!(preflight_check_scene(&s_empty_clip).is_empty(), "empty-clipped text must not trigger preflight issues");

    // visible text with non-finite font_size_pt is flagged as clipped/non-finite.
    for bad_fs in [f64::NAN, f64::INFINITY] {
        let mut s_bad_fs = ChartScene::new("pf-bad-fs", "Bad FS", 100.0, 100.0, Some(Rgba8::WHITE));
        s_bad_fs.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("Corrupt"),
            anchor_pt: PointPt::new(20.0, 20.0),
            font_size_pt: bad_fs,
            anchor: TextAnchor::Start,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        let issues = preflight_check_scene(&s_bad_fs);
        assert!(issues.iter().any(|i| i.message.contains("non-finite")), "non-finite font_size_pt ({bad_fs}) must emit preflight issue: {issues:?}");
    }

    // Path2D::bbox_pt returns None for empty/non-finite and tight control-point box for finite paths.
    assert_eq!(Path2D::new().bbox_pt(), None);
    let r = Path2D::rect(RectPt::new(5.0, 10.0, 20.0, 30.0)).bbox_pt().expect("rect bbox");
    assert!((r.x - 5.0).abs() < 1e-12 && (r.y - 10.0).abs() < 1e-12 && (r.width - 20.0).abs() < 1e-12 && (r.height - 30.0).abs() < 1e-12);
}

#[test]
fn display_accounting_deduplicates_passes_and_counts_zero_once() {
    use super::{DisplayLayerKind, DisplayOmissionReason, SeriesDisplayAccounting};

    let mut scene = ChartScene::new("acct", "Acct", 252.0, 180.0, Some(Rgba8::WHITE));
    let mut first = SeriesDisplayAccounting::new(0, "Series A", DisplayLayerKind::ActivePoints);
    first.visible_count = 5;
    first.record_omission(DisplayOmissionReason::NonPositiveOnLogAxis, false);
    first.record_omission(DisplayOmissionReason::NonPositiveOnLogAxis, true);
    assert_eq!(first.omitted_count(DisplayOmissionReason::NonPositiveOnLogAxis), 2);
    assert_eq!(first.zero_on_log_count, 1);
    assert_eq!(first.total_omitted(), 2, "zero must be a subset count, never added twice");
    assert_eq!(first.total_accounted(), 7);

    scene.record_display_accounting(first);
    let mut second_pass = SeriesDisplayAccounting::new(0, "Series A", DisplayLayerKind::ActivePoints);
    second_pass.visible_count = 5;
    second_pass.record_omission(DisplayOmissionReason::NonPositiveOnLogAxis, false);
    second_pass.record_omission(DisplayOmissionReason::NonPositiveOnLogAxis, false);
    second_pass.record_omission(DisplayOmissionReason::NonPositiveOnLogAxis, true);
    scene.record_display_accounting(second_pass);

    assert_eq!(scene.display_accounting.len(), 1, "repeated pass for same (series, layer) must replace, not append");
    assert_eq!(scene.display_accounting[0].total_omitted(), 3);
    assert_eq!(scene.display_accounting[0].zero_on_log_count, 1);
}
