//! Physical-size publication print spool specification (`PrintJobSpec`) and scene geometry transforms.

use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_engine::Session;
use curvebook_palette::Rgba8;
use curvebook_pdf::{PdfColorSpace, PdfExportOptions, render_pdf_pages};
use curvebook_ui_os::PrintSpoolOutput;
use serde::{Deserialize, Serialize};

const CROP_MARGIN_PT: f64 = 18.0;

/// Physical-size print spool specification (`docs/implementation/graphing-and-layouts.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintJobSpec {
    pub sheet_ids: Vec<SheetId>,
    pub scale_percent: f64,
    pub crop_marks: bool,
    pub bleed_pt: f64,
    pub color_space: PdfColorSpace,
    pub title: Option<String>,
}

impl Default for PrintJobSpec {
    fn default() -> Self {
        Self { sheet_ids: Vec::new(), scale_percent: 100.0, crop_marks: false, bleed_pt: 0.0, color_space: PdfColorSpace::Srgb, title: None }
    }
}

impl PrintJobSpec {
    /// Exact `100%` physical-size publication print preset.
    #[must_use]
    pub fn publication_100_percent() -> Self {
        Self::default()
    }

    /// Enable corner crop marks and symmetric bleed border (in PostScript points) around each printed page.
    #[must_use]
    pub fn with_crop_and_bleed(mut self, bleed_pt: f64) -> Self {
        self.crop_marks = true;
        self.bleed_pt = bleed_pt.max(0.0);
        self
    }

    /// Generate a physical-scale multi-page PDF spool payload from `session`.
    ///
    /// # Errors
    /// Returns an error if `scale_percent`/`bleed_pt` are invalid, no printable graph/layout sheets exist,
    /// or PDF encoding fails.
    pub fn spool_pdf(&self, session: &Session) -> Result<PrintSpoolOutput, String> {
        if !self.scale_percent.is_finite() || !(1.0..=1000.0).contains(&self.scale_percent) {
            return Err(format!("print scale_percent {} out of valid range 1.0..=1000.0", self.scale_percent));
        }
        if !self.bleed_pt.is_finite() || self.bleed_pt < 0.0 || self.bleed_pt > 144.0 {
            return Err(format!("print bleed_pt {} out of valid range 0.0..=144.0", self.bleed_pt));
        }

        let target_ids = resolve_print_sheet_ids(&self.sheet_ids, session.document())?;
        let scale_factor = self.scale_percent / 100.0;
        // Bleed only applies when crop marks are enabled (CB-1941); unchecked crop marks ignore stale bleed_pt.
        let effective_bleed_pt = if self.crop_marks { self.bleed_pt } else { 0.0 };
        let outer_margin = if self.crop_marks { CROP_MARGIN_PT.max(effective_bleed_pt + 4.0) } else { 0.0 };

        let mut pages = Vec::with_capacity(target_ids.len());
        let mut trim_sizes = Vec::with_capacity(target_ids.len());
        for sheet_id in &target_ids {
            let compiled = session.render_sheet_scene(sheet_id).map_err(|err| err.to_string())?;
            let scaled = scale_scene_for_print(&compiled, scale_factor);
            trim_sizes.push((scaled.width_pt, scaled.height_pt));
            let decorated = if self.crop_marks { decorate_scene_for_print(&scaled, outer_margin, true) } else { scaled };
            pages.push(decorated);
        }

        let page_sizes_pt: Vec<(f64, f64)> = pages.iter().map(|p| (p.width_pt, p.height_pt)).collect();
        let (page_trim_pts, page_bleed_pts) = compute_page_pdf_boxes(&trim_sizes, outer_margin, effective_bleed_pt, self.crop_marks);
        let title = self.title.clone().or_else(|| Some(session.document().title.clone()));
        let pdf_opts = PdfExportOptions {
            color_space: self.color_space,
            compress_streams: true,
            title,
            creator: String::from("CurveBook Print Spooler"),
            outline_text: false,
            page_trim_pts,
            page_bleed_pts,
            ..PdfExportOptions::default()
        };
        let pdf_bytes = render_pdf_pages(&pages, &pdf_opts).map_err(|err| format!("print PDF spool failed: {err}"))?;

        Ok(PrintSpoolOutput { pdf_bytes, page_count: pages.len(), page_sizes_pt, scale_percent: self.scale_percent })
    }
}

/// Collect all graph and layout sheet identifiers in `doc` for rendering or printing.
///
/// # Errors
/// Returns an error when `doc` contains neither graphs nor layouts.
pub fn collect_all_renderable_ids(doc: &ProjectDocument) -> Result<Vec<SheetId>, String> {
    let mut ids: Vec<SheetId> = doc.graph_sheets.iter().map(|g| g.id.clone()).collect();
    ids.extend(doc.layout_sheets.iter().map(|l| l.id.clone()));
    if ids.is_empty() {
        return Err(String::from("no graph or layout sheets exist in project to render"));
    }
    Ok(ids)
}

fn resolve_print_sheet_ids(requested: &[SheetId], doc: &ProjectDocument) -> Result<Vec<SheetId>, String> {
    if !requested.is_empty() {
        return Ok(requested.to_vec());
    }
    collect_all_renderable_ids(doc)
}

fn map_scene_geometry(
    scene: &ChartScene,
    width_pt: f64,
    height_pt: f64,
    scalar: f64,
    map_pt: impl Fn(PointPt) -> PointPt,
    map_rect: impl Fn(RectPt) -> RectPt,
) -> ChartScene {
    let primitives = scene.primitives.iter().map(|prim| transform_primitive(prim, scalar, &map_pt, &map_rect)).collect();
    let plotted_points = scene
        .plotted_points
        .iter()
        .map(|p| {
            let mut next = p.clone();
            next.center_pt = map_pt(p.center_pt);
            next.radius_pt *= scalar;
            next
        })
        .collect();
    let text_hit_targets = scene
        .text_hit_targets
        .iter()
        .map(|t| {
            let mut next = t.clone();
            next.bounds_pt = map_rect(t.bounds_pt);
            next.font_size_pt *= scalar;
            next
        })
        .collect();
    let mut out = ChartScene::new(scene.sheet_id.clone(), scene.title.clone(), width_pt, height_pt, scene.background);
    out.plot_rect_pt = map_rect(scene.plot_rect_pt);
    out.primitives = primitives;
    out.warnings = scene.warnings.clone();
    out.plotted_points = plotted_points;
    out.text_hit_targets = text_hit_targets;
    out.resolved_x_domain = scene.resolved_x_domain;
    out.resolved_y_domain = scene.resolved_y_domain;
    out.custom_bracket_labels = scene.custom_bracket_labels.clone();
    out.direct_labels = scene
        .direct_labels
        .iter()
        .map(|dl| {
            let mut next = dl.clone();
            next.default_anchor_pt = map_pt(dl.default_anchor_pt);
            next.anchor_pt = map_pt(dl.anchor_pt);
            next.bounds_pt = map_rect(dl.bounds_pt);
            next
        })
        .collect();
    out.annotation_spans = scene.annotation_spans.clone();
    out.raster_layers = scene
        .raster_layers
        .iter()
        .map(|layer| {
            let mut next = layer.clone();
            next.bounds_pt = map_rect(layer.bounds_pt);
            next.clip = layer.clip.map(&map_rect);
            next
        })
        .collect();
    out
}

fn scale_scene_for_print(scene: &ChartScene, factor: f64) -> ChartScene {
    if (factor - 1.0).abs() <= f64::EPSILON {
        return scene.clone();
    }
    map_scene_geometry(
        scene,
        (scene.width_pt * factor).max(1.0),
        (scene.height_pt * factor).max(1.0),
        factor,
        |pt| PointPt::new(pt.x * factor, pt.y * factor),
        |r| RectPt::new(r.x * factor, r.y * factor, r.width * factor, r.height * factor),
    )
}

fn decorate_scene_for_print(scene: &ChartScene, margin_pt: f64, crop_marks: bool) -> ChartScene {
    let mut out = map_scene_geometry(
        scene,
        scene.width_pt + 2.0 * margin_pt,
        scene.height_pt + 2.0 * margin_pt,
        1.0,
        |pt| PointPt::new(pt.x + margin_pt, pt.y + margin_pt),
        |r| RectPt::new(r.x + margin_pt, r.y + margin_pt, r.width, r.height),
    );
    if crop_marks {
        push_corner_crop_marks(&mut out.primitives, margin_pt, scene.width_pt, scene.height_pt);
    }
    out
}

fn transform_primitive<FP, FR>(prim: &ScenePrimitive, scalar: f64, map_pt: &FP, map_rect: &FR) -> ScenePrimitive
where
    FP: Fn(PointPt) -> PointPt,
    FR: Fn(RectPt) -> RectPt,
{
    match prim {
        ScenePrimitive::Path { path, fill, stroke, clip } => {
            let commands = path
                .commands
                .iter()
                .map(|cmd| match *cmd {
                    PathCmd::MoveTo(pt) => PathCmd::MoveTo(map_pt(pt)),
                    PathCmd::LineTo(pt) => PathCmd::LineTo(map_pt(pt)),
                    PathCmd::QuadTo { control, to } => PathCmd::QuadTo { control: map_pt(control), to: map_pt(to) },
                    PathCmd::CubicTo { c1, c2, to } => PathCmd::CubicTo { c1: map_pt(c1), c2: map_pt(c2), to: map_pt(to) },
                    PathCmd::Close => PathCmd::Close,
                })
                .collect();
            let scaled_stroke = stroke.map(|mut s| {
                s.width_pt *= scalar;
                s
            });
            ScenePrimitive::Path { path: Path2D { commands }, fill: *fill, stroke: scaled_stroke, clip: clip.map(map_rect) }
        }
        ScenePrimitive::Text(text) => {
            let mut next = text.clone();
            next.anchor_pt = map_pt(text.anchor_pt);
            next.font_size_pt *= scalar;
            ScenePrimitive::Text(next)
        }
        ScenePrimitive::RasterImage(img) => {
            let mut next = img.clone();
            next.bounds_pt = map_rect(img.bounds_pt);
            next.crop = curvebook_doc::CropInsetsPt {
                left_pt: img.crop.left_pt * scalar,
                right_pt: img.crop.right_pt * scalar,
                top_pt: img.crop.top_pt * scalar,
                bottom_pt: img.crop.bottom_pt * scalar,
            };
            next.clip = img.clip.map(map_rect);
            ScenePrimitive::RasterImage(next)
        }
        ScenePrimitive::PushClip { rect } => ScenePrimitive::PushClip { rect: map_rect(*rect) },
        ScenePrimitive::PopClip => ScenePrimitive::PopClip,
        ScenePrimitive::PushGroup { id } => ScenePrimitive::PushGroup { id: id.clone() },
        ScenePrimitive::PopGroup => ScenePrimitive::PopGroup,
    }
}

fn push_corner_crop_marks(primitives: &mut Vec<ScenePrimitive>, margin_pt: f64, trim_w: f64, trim_h: f64) {
    let x0 = margin_pt;
    let y0 = margin_pt;
    let x1 = margin_pt + trim_w;
    let y1 = margin_pt + trim_h;
    let gap = 3.0;
    let len = (margin_pt - gap - 2.0).max(6.0);
    let mark_stroke = Some(StrokePaint::solid(Rgba8::BLACK, 0.5));

    let segments = [
        (PointPt::new(x0 - gap - len, y0), PointPt::new(x0 - gap, y0)),
        (PointPt::new(x0, y0 - gap - len), PointPt::new(x0, y0 - gap)),
        (PointPt::new(x1 + gap, y0), PointPt::new(x1 + gap + len, y0)),
        (PointPt::new(x1, y0 - gap - len), PointPt::new(x1, y0 - gap)),
        (PointPt::new(x0 - gap - len, y1), PointPt::new(x0 - gap, y1)),
        (PointPt::new(x0, y1 + gap), PointPt::new(x0, y1 + gap + len)),
        (PointPt::new(x1 + gap, y1), PointPt::new(x1 + gap + len, y1)),
        (PointPt::new(x1, y1 + gap), PointPt::new(x1, y1 + gap + len)),
    ];
    for (from, to) in segments {
        primitives.push(ScenePrimitive::Path { path: Path2D::line(from, to), fill: None, stroke: mark_stroke, clip: None });
    }
}

type PerPageBoxes = (Option<Vec<Option<RectPt>>>, Option<Vec<Option<RectPt>>>);

fn compute_page_pdf_boxes(trim_sizes: &[(f64, f64)], outer_margin: f64, bleed_pt: f64, crop_marks: bool) -> PerPageBoxes {
    if (!crop_marks && bleed_pt <= 0.0) || trim_sizes.is_empty() {
        return (None, None);
    }
    let mut trims = Vec::with_capacity(trim_sizes.len());
    let mut bleeds = Vec::with_capacity(trim_sizes.len());
    for &(w, h) in trim_sizes {
        let trim_box = RectPt::new(outer_margin, outer_margin, w, h);
        let bleed_box = if bleed_pt > 0.0 {
            let inset = (outer_margin - bleed_pt).max(0.0);
            RectPt::new(inset, inset, w + 2.0 * bleed_pt, h + 2.0 * bleed_pt)
        } else {
            trim_box
        };
        trims.push(Some(trim_box));
        bleeds.push(Some(bleed_box));
    }
    (Some(trims), Some(bleeds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{LayoutSheet, LayoutSpec, PhysicalUnit};
    use serde_json::json;

    #[test]
    fn cb_1941_spool_pdf_ignores_stale_bleed_when_crop_marks_disabled() {
        let mut sess = Session::new();
        sess.execute("sheet.createData", json!({ "sheet_id": "d-1", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true })).expect("data");
        let gid = sess.document().graph_sheets[0].id.clone();

        let no_bleed = PrintJobSpec { sheet_ids: vec![gid.clone()], crop_marks: false, bleed_pt: 0.0, ..PrintJobSpec::default() };
        let stale_bleed = PrintJobSpec { sheet_ids: vec![gid], crop_marks: false, bleed_pt: 12.0, ..PrintJobSpec::default() };

        let out_clean = no_bleed.spool_pdf(&sess).expect("spool clean");
        let out_stale = stale_bleed.spool_pdf(&sess).expect("spool stale");
        assert_eq!(out_stale.page_sizes_pt, out_clean.page_sizes_pt, "bleed_pt must not expand page when crop_marks=false");
        assert!(!String::from_utf8_lossy(&out_stale.pdf_bytes).contains("/BleedBox"));
    }

    #[test]
    fn mixed_size_multipage_spool_pdf_emits_per_page_trim_and_bleed_boxes() {
        let mut doc = ProjectDocument::default();
        let small = LayoutSpec { width: 200.0, height: 150.0, unit: PhysicalUnit::Points, ..LayoutSpec::default() };
        let large = LayoutSpec { width: 400.0, height: 300.0, unit: PhysicalUnit::Points, ..LayoutSpec::default() };
        doc.add_layout_sheet(LayoutSheet::new("lay-small", "Small", small).expect("small")).expect("add small");
        doc.add_layout_sheet(LayoutSheet::new("lay-large", "Large", large).expect("large")).expect("add large");
        let sess = Session::from_document(doc);

        let spec = PrintJobSpec { sheet_ids: vec![SheetId::new("lay-small"), SheetId::new("lay-large")], ..PrintJobSpec::publication_100_percent() }
            .with_crop_and_bleed(9.0);
        let out = spec.spool_pdf(&sess).expect("spool mixed-size pdf");
        assert_eq!(out.page_count, 2);

        // outer_margin = max(18.0, 9.0 + 4.0) = 18.0; bleed inset = 18.0 - 9.0 = 9.0.
        // Page 1 (200x150): MediaBox 236x186, TrimBox [18 18 218 168], BleedBox [9 9 227 177].
        // Page 2 (400x300): MediaBox 436x336, TrimBox [18 18 418 318], BleedBox [9 9 427 327].
        let pdf_text = String::from_utf8_lossy(&out.pdf_bytes);
        assert!(pdf_text.contains("/TrimBox [18.000 18.000 218.000 168.000]"), "missing page 1 TrimBox in PDF");
        assert!(pdf_text.contains("/BleedBox [9.000 9.000 227.000 177.000]"), "missing page 1 BleedBox in PDF");
        assert!(pdf_text.contains("/TrimBox [18.000 18.000 418.000 318.000]"), "missing page 2 TrimBox in PDF");
        assert!(pdf_text.contains("/BleedBox [9.000 9.000 427.000 327.000]"), "missing page 2 BleedBox in PDF");
    }
}
