use super::{CanvasDialogState, ExportFigureFormat};
use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
use curvebook_palette::Rgba8;
use curvebook_text::RichText;

#[test]
fn fd12_refresh_preflight_uses_raster_export_scale_for_raster_formats() {
    let mut scene = ChartScene::new("g-1", "Test", 252.0, 180.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Sample"),
        anchor_pt: PointPt::new(126.0, 90.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 8.5,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut dialogs: CanvasDialogState<()> = CanvasDialogState::default();
    dialogs.export_figure.format = ExportFigureFormat::Svg;
    dialogs.refresh_preflight(&scene);
    assert!(dialogs.preflight_issues.is_empty(), "vector SVG at 1.0x scale should have no min_font_size issue: {:?}", dialogs.preflight_issues);

    // Downscaled raster export (300 px at 300 dpi = 72 pt wide => scale = 72/252 ≈ 0.286; 8.5 * 0.286 ≈ 2.43 pt < 5.0 pt).
    dialogs.export_figure.format = ExportFigureFormat::Png;
    dialogs.export_figure.width_px = 300;
    dialogs.export_figure.height_px = 214;
    dialogs.export_figure.dpi = 300;
    dialogs.refresh_preflight(&scene);
    assert!(
        dialogs.preflight_issues.iter().any(|i| i.code == "min_font_size"),
        "raster PNG downscaled below 5 pt floor must trigger min_font_size preflight issue: {:?}",
        dialogs.preflight_issues
    );
}
