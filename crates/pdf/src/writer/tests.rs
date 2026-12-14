use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint};
use curvebook_doc::{CropInsetsPt, ImageMimeKind};
use curvebook_palette::Rgba8;

use super::{MAX_PDF_OUTPUT_BYTES, PdfError, PdfExportOptions, PdfImageRegistry, fnv1a_64, render_pdf_page_refs_with_limits};

#[test]
fn aud11_06_raw_stream_budget_rejects_compression_bomb_before_flate() {
    let mut path = Path2D::new();
    path.commands.push(PathCmd::MoveTo(PointPt::new(10.0, 10.0)));
    for _ in 0..500 {
        path.commands.push(PathCmd::LineTo(PointPt::new(20.0, 20.0)));
    }
    let mut scene = ChartScene::new("pdf-bomb", "Bomb", 100.0, 100.0, None);
    scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), clip: None });
    // Even with Flate compression enabled (where 500 identical lines compress to < 100 bytes),
    // the incremental raw-stream budget (2048 bytes) must reject the scene before finishing.
    let opts = PdfExportOptions { compress_streams: true, ..PdfExportOptions::default() };
    let err = render_pdf_page_refs_with_limits(&[&scene], &opts, 2048, 32 * 1024 * 1024).expect_err("must reject over-raw-budget stream");
    assert!(matches!(err, PdfError::ResourceLimit { .. }));
}

#[test]
fn aud11_15_pdf_image_registry_verifies_byte_equality_on_hash_bucket_collision() {
    let img_a = SceneRasterImage {
        asset_id: String::new(),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255],
        bounds_pt: RectPt::new(0.0, 0.0, 20.0, 20.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
    };
    let img_b = SceneRasterImage { rgba: vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255], ..img_a.clone() };
    let opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
    let mut reg = PdfImageRegistry::default();
    let mut cum = 0usize;

    let idx_a = reg.register(&img_a, &opts, &mut cum, MAX_PDF_OUTPUT_BYTES).expect("register img_a");
    assert_eq!(idx_a, 0);
    // Inject an adversarial hash-bucket collision: place `idx_a` into `img_b`'s FNV-1a bucket.
    let colliding_key = (2u32, 2u32, fnv1a_64(&img_b.rgba));
    reg.buckets.entry(colliding_key).or_default().push(idx_a);

    // Byte-equality verification must reject `idx_a` and register `img_b` as a distinct entry.
    let idx_b = reg.register(&img_b, &opts, &mut cum, MAX_PDF_OUTPUT_BYTES).expect("register colliding img_b");
    assert_eq!(idx_b, 1, "hash-bucket collision with different pixels must not reuse img_a");
    assert_eq!(reg.entries.len(), 2);

    // Re-registering identical `img_b` bytes must deduplicate cleanly to `idx_b`.
    let img_b_dup = img_b.clone();
    let idx_b2 = reg.register(&img_b_dup, &opts, &mut cum, MAX_PDF_OUTPUT_BYTES).expect("register dup img_b");
    assert_eq!(idx_b2, idx_b);
    assert_eq!(reg.entries.len(), 2);
}

#[test]
fn pdf_path_group_deduplicates_clip_and_paint_and_resets_dash() {
    use curvebook_chart::FillPaint;
    use curvebook_palette::LineDashStyle;

    let clip = Some(RectPt::new(10.0, 10.0, 180.0, 180.0));
    let fill = Some(FillPaint::solid(Rgba8::rgba(20, 90, 200, 180)));
    let stroke = Some(StrokePaint::solid(Rgba8::rgb(10, 20, 30), 1.0));
    let dashed = Some(StrokePaint { dash: LineDashStyle::Dashed, ..StrokePaint::solid(Rgba8::rgb(10, 20, 30), 1.0) });

    let mut scene = ChartScene::new("pdf-state", "State", 200.0, 200.0, None);
    for i in 0..20 {
        let x = 20.0 + f64::from(i) * 5.0;
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x, 40.0, 3.0, 3.0)),
            fill,
            stroke,
            clip,
        });
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(20.0, 60.0), PointPt::new(100.0, 60.0)),
        fill: None,
        stroke: dashed,
        clip,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(20.0, 80.0), PointPt::new(100.0, 80.0)),
        fill: None,
        stroke,
        clip,
    });

    let opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
    let bytes = render_pdf_page_refs_with_limits(&[&scene], &opts, 2 * 1024 * 1024, MAX_PDF_OUTPUT_BYTES).expect("render pdf");
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(text.matches("re W n").count(), 1, "consecutive same-clip paths must share one clip group");
    assert_eq!(text.matches("/GSa180 gs").count(), 1, "identical alpha must be emitted once for the marker run");
    assert!(text.contains("[] 0 d\n"), "transition from dashed to solid stroke in same group must reset dash");
}
