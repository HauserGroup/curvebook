use std::borrow::Cow;
use std::fmt::Write as FmtWrite;

use curvebook_chart::{
    ChartScene, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage,
    StrokePaint,
};
use curvebook_palette::Rgba8;
use curvebook_text::metrics::{reorder_rich_text_bidi, reorder_rich_text_bidi_with_logical, rich_contains_rtl, split_rich_text_lines};
use curvebook_text::{
    ExportFallbackEvent, ExportTypography, GlyphOutlineCmd, PositionedGlyphOutline, RICH_TEXT_LINE_HEIGHT_MULT, RichText, SpanSlope, SpanWeight,
    TextLayoutContext, outline_visual_rich_text_rotated_with_typography_and_ctx, script_baseline_offset_pt,
};

use super::fonts::{
    EmbeddedFaceUsage, EmbeddedPdfFonts, PdfFontId, PdfTextEncoding, PreparedPdfSegment, PreparedSpan, SelectableSpanSpec, effective_span_font_size,
    prepare_selectable_span, write_pdf_bytes_literal,
};
use super::forms::PdfFormRegistry;
use super::images::PdfImageRegistry;
use super::ocg::PdfOcgRegistry;
use super::stream_fmt::{check_finite_pt, f2, f3, f6, validate_clip_rect, validate_path_commands, write_fill_color, write_stroke_color};
use super::text_shaping::emit_shaped_identity_run;
use super::{
    PageEncodeBudgets, PageResourcesUsed, PdfColorSpace, PdfError, PdfExportOptions, PdfVersion, check_finite_rect, checked_pdf_scalar, norm_tiny,
    norm_zero, rect_to_pdf_box,
};

pub(super) struct PageStreamEncodeCtx<'a, 'b> {
    pub(super) options: &'b PdfExportOptions,
    pub(super) embedded_fonts: &'b EmbeddedPdfFonts<'b>,
    pub(super) doc_face_usage: &'b mut [EmbeddedFaceUsage],
    pub(super) typography: &'b ExportTypography,
    pub(super) fallbacks: Option<&'b mut Vec<ExportFallbackEvent>>,
    pub(super) text_ctx: &'b mut TextLayoutContext,
    pub(super) images: &'b mut PdfImageRegistry<'a>,
    pub(super) ocgs: &'b mut PdfOcgRegistry,
    pub(super) forms: &'b mut PdfFormRegistry,
    pub(super) budgets: &'b mut PageEncodeBudgets<'b>,
}

pub(super) fn encode_page_stream<'a, 'b>(
    scene: &'a ChartScene,
    resolved_layers: &[curvebook_render::ResolvedRasterLayer],
    encode: PageStreamEncodeCtx<'a, 'b>,
) -> Result<(String, PageResourcesUsed), PdfError> {
    let PageStreamEncodeCtx { options, embedded_fonts, doc_face_usage, typography, fallbacks, text_ctx, images, ocgs, forms, budgets } = encode;
    forms.scan_page(scene, resolved_layers);
    let estimated_buf = scene.primitives.len().saturating_mul(96).max(1024).min(budgets.raw_stream_limit).min(1024 * 1024);
    let mut ctx = StreamCtx {
        buf: String::with_capacity(estimated_buf),
        used: PageResourcesUsed::default(),
        page_h: scene.height_pt,
        color_space: options.color_space,
        outline_text: options.outline_text,
        options,
        embedded_fonts,
        doc_face_usage,
        typography,
        fallbacks,
        text_ctx,
        images,
        ocgs,
        forms,
        cumulative_raw_stream_bytes: *budgets.cumulative_raw_stream_bytes,
        raw_stream_limit: budgets.raw_stream_limit,
        cumulative_stream_bytes: budgets.cumulative_stream_bytes,
        max_output_bytes: budgets.max_output_bytes,
        path_group_open: false,
        path_group_clip: None,
        path_state: PdfPathGraphicsState::default(),
    };
    let mut open_frames: Vec<OpenPageFrame> = Vec::new();
    let mut ocg_stack: Vec<usize> = Vec::new();
    let mut idx = 0_usize;
    let mut layer_cursor = 0_usize;

    while let Some(prim) = scene.primitives.get(idx) {
        if let Some(layer) = resolved_layers.get(layer_cursor)
            && idx == layer.primitive_start
        {
            ctx.close_path_group();
            ctx.emit_ephemeral_raster_image(&layer.image)?;
            idx = layer.primitive_end;
            layer_cursor += 1;
            ctx.check_raw_stream_budget()?;
            continue;
        }
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                ctx.emit_path(path, *fill, *stroke, *clip)?;
            }
            ScenePrimitive::Text(text) => {
                if !ctx.path_group_is_clean_for_nested_item() {
                    ctx.close_path_group();
                }
                ctx.emit_text(text)?;
            }
            ScenePrimitive::RasterImage(raster) => {
                if !ctx.path_group_is_clean_for_nested_item() {
                    ctx.close_path_group();
                }
                ctx.emit_raster_image(raster)?;
            }
            ScenePrimitive::PushClip { rect } => {
                ctx.close_path_group();
                ctx.push_clip(*rect)?;
                open_frames.push(OpenPageFrame::Clip);
            }
            ScenePrimitive::PopClip => {
                ctx.close_path_group();
                if let Some(pos) = open_frames.iter().rposition(|f| matches!(f, OpenPageFrame::Clip)) {
                    let _ = open_frames.try_remove(pos);
                    ctx.buf.push_str("Q\n");
                }
            }
            ScenePrimitive::PushGroup { id } => {
                if options.version == PdfVersion::Pdf17 {
                    ctx.close_path_group();
                    let parent = ocg_stack.last().copied();
                    let ocg_idx = ctx.ocgs.register(parent, id);
                    ctx.used.ocgs.insert(ocg_idx);
                    let _ = writeln!(ctx.buf, "/OC /OC{ocg_idx} BDC");
                    ocg_stack.push(ocg_idx);
                    open_frames.push(OpenPageFrame::Ocg);
                }
            }
            ScenePrimitive::PopGroup => {
                if options.version == PdfVersion::Pdf17 && ocg_stack.pop().is_some() {
                    ctx.close_path_group();
                    if let Some(pos) = open_frames.iter().rposition(|f| matches!(f, OpenPageFrame::Ocg)) {
                        let _ = open_frames.try_remove(pos);
                    }
                    ctx.buf.push_str("EMC\n");
                }
            }
        }
        ctx.check_raw_stream_budget()?;
        idx += 1;
    }

    ctx.close_path_group();
    while let Some(frame) = open_frames.pop() {
        match frame {
            OpenPageFrame::Clip => ctx.buf.push_str("Q\n"),
            OpenPageFrame::Ocg => ctx.buf.push_str("EMC\n"),
        }
    }
    ctx.check_raw_stream_budget()?;

    Ok((ctx.buf, ctx.used))
}

#[derive(Clone, Copy)]
enum OpenPageFrame {
    Clip,
    Ocg,
}

/// Tracked PDF graphics state inside an open path `q ... Q` group (`CB-1160`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PdfPathGraphicsState {
    fill_alpha: u8,
    stroke_alpha: u8,
    fill_color: Option<(u8, u8, u8)>,
    stroke_color: Option<(u8, u8, u8)>,
    line_width_bits: Option<u64>,
    line_cap: Option<LineCap>,
    line_join: Option<LineJoin>,
    miter_limit_set: bool,
    dash: Option<(curvebook_palette::LineDashStyle, u64)>,
}

impl Default for PdfPathGraphicsState {
    fn default() -> Self {
        Self {
            fill_alpha: 255,
            stroke_alpha: 255,
            fill_color: None,
            stroke_color: None,
            line_width_bits: None,
            line_cap: None,
            line_join: None,
            miter_limit_set: false,
            dash: None,
        }
    }
}

struct StreamCtx<'a, 'b> {
    buf: String,
    used: PageResourcesUsed,
    page_h: f64,
    color_space: PdfColorSpace,
    outline_text: bool,
    options: &'b PdfExportOptions,
    embedded_fonts: &'b EmbeddedPdfFonts<'b>,
    doc_face_usage: &'b mut [EmbeddedFaceUsage],
    typography: &'b ExportTypography,
    fallbacks: Option<&'b mut Vec<ExportFallbackEvent>>,
    images: &'b mut PdfImageRegistry<'a>,
    ocgs: &'b mut PdfOcgRegistry,
    forms: &'b mut PdfFormRegistry,
    cumulative_raw_stream_bytes: usize,
    raw_stream_limit: usize,
    cumulative_stream_bytes: &'b mut usize,
    max_output_bytes: usize,
    text_ctx: &'b mut TextLayoutContext,
    path_group_open: bool,
    path_group_clip: Option<RectPt>,
    path_state: PdfPathGraphicsState,
}

impl<'a> StreamCtx<'a, '_> {
    fn path_group_is_clean_for_nested_item(&self) -> bool {
        self.path_group_clip.is_none()
            && self.path_state.fill_alpha == 255
            && self.path_state.stroke_alpha == 255
            && self.path_state.dash.is_none()
            && self.path_state.line_cap.is_none_or(|c| c == LineCap::Butt)
            && self.path_state.line_join.is_none_or(|j| j == LineJoin::Miter)
    }

    fn close_path_group(&mut self) {
        if self.path_group_open {
            self.buf.push_str("Q\n");
            self.path_group_open = false;
            self.path_group_clip = None;
            self.path_state = PdfPathGraphicsState::default();
        }
    }
    fn check_raw_stream_budget(&self) -> Result<(), PdfError> {
        let projected = self.cumulative_raw_stream_bytes.saturating_add(self.buf.len());
        if projected > self.raw_stream_limit {
            return Err(PdfError::ResourceLimit {
                message: format!("PDF uncompressed content stream size {projected} bytes exceeds maximum {} bytes", self.raw_stream_limit),
            });
        }
        Ok(())
    }

    fn y_pdf(&self, y_scene: f64) -> Result<f64, PdfError> {
        checked_pdf_scalar(self.page_h - y_scene, "y coordinate")
    }

    fn emit_raster_image(&mut self, raster: &'a SceneRasterImage) -> Result<(), PdfError> {
        let im_idx = self.images.register(raster, self.options, self.cumulative_stream_bytes, self.max_output_bytes)?;
        self.emit_registered_raster_image(raster, im_idx)
    }

    fn emit_ephemeral_raster_image(&mut self, raster: &SceneRasterImage) -> Result<(), PdfError> {
        let im_idx = self.images.register_ephemeral(raster, self.options, self.cumulative_stream_bytes, self.max_output_bytes)?;
        self.emit_registered_raster_image(raster, im_idx)
    }

    fn emit_registered_raster_image(&mut self, raster: &SceneRasterImage, im_idx: usize) -> Result<(), PdfError> {
        let b = raster.bounds_pt;
        check_finite_rect(b, "raster image bounds")?;
        if b.width <= 0.0 || b.height <= 0.0 || !raster.rotation_deg.is_finite() {
            return Err(PdfError::InvalidScene { message: String::from("PDF raster image dimensions and rotation must be valid") });
        }
        let Some(vis_doc) = raster.crop.visible_rect(curvebook_doc::RectPt::from(b)) else {
            return Ok(());
        };
        let vis = RectPt::from(vis_doc);
        self.used.images.insert(im_idx);

        self.buf.push_str("q\n");
        if let Some(c) = raster.clip {
            let [llx, lly, _, _] = validate_clip_rect(c, self.page_h, "raster image clip")?;
            let _ = writeln!(self.buf, "{} {} {} {} re W n", f3(llx), f3(lly), f3(norm_zero(c.width)), f3(norm_zero(c.height)));
        }

        if raster.rotation_deg.abs() > 1e-9 {
            let cx = checked_pdf_scalar(b.x + 0.5 * b.width, "raster rotation center x")?;
            let cy_scene = checked_pdf_scalar(b.y + 0.5 * b.height, "raster rotation center y")?;
            let cy_pdf = self.y_pdf(cy_scene)?;
            let (sin_t, cos_t) = raster.rotation_deg.to_radians().sin_cos();
            let _ = writeln!(self.buf, "1 0 0 1 {} {} cm", f3(cx), f3(cy_pdf));
            let _ = writeln!(self.buf, "{} {} {} {} 0 0 cm", f6(cos_t), f6(norm_tiny(-sin_t)), f6(sin_t), f6(cos_t));
            let _ = writeln!(self.buf, "1 0 0 1 {} {} cm", f3(norm_zero(-cx)), f3(norm_zero(-cy_pdf)));
        }

        let is_cropped = raster.crop.left_pt > 0.0 || raster.crop.right_pt > 0.0 || raster.crop.top_pt > 0.0 || raster.crop.bottom_pt > 0.0;
        if is_cropped {
            let [vx, vy, _, _] = rect_to_pdf_box(vis, self.page_h, "raster image crop")?;
            let vw = checked_pdf_scalar(vis.width, "raster image crop width")?;
            let vh = checked_pdf_scalar(vis.height, "raster image crop height")?;
            let _ = writeln!(self.buf, "{} {} {} {} re W n", f3(vx), f3(vy), f3(vw), f3(vh));
        }

        let [bx, by, _, _] = rect_to_pdf_box(b, self.page_h, "raster image bounds")?;
        let bw = checked_pdf_scalar(b.width, "raster image width")?;
        let bh = checked_pdf_scalar(b.height, "raster image height")?;
        let _ = writeln!(self.buf, "{} 0 0 {} {} {} cm", f3(bw), f3(bh), f3(bx), f3(by));
        let _ = writeln!(self.buf, "/Im{im_idx} Do");
        self.buf.push_str("Q\n");
        Ok(())
    }

    fn push_clip(&mut self, rect: RectPt) -> Result<(), PdfError> {
        let [llx, lly, _, _] = validate_clip_rect(rect, self.page_h, "clip rect")?;
        self.buf.push_str("q\n");
        let w = norm_zero(rect.width);
        let h = norm_zero(rect.height);
        let _ = writeln!(self.buf, "{} {} {} {} re W n", f3(llx), f3(lly), f3(w), f3(h));
        Ok(())
    }

    fn emit_path(&mut self, path: &Path2D, fill: Option<FillPaint>, stroke: Option<StrokePaint>, clip: Option<RectPt>) -> Result<(), PdfError> {
        if path.is_empty() {
            return Ok(());
        }
        if let Some(st) = stroke
            && (!st.width_pt.is_finite() || st.width_pt < 0.0)
        {
            return Err(PdfError::InvalidScene { message: String::from("PDF stroke width must be finite and non-negative") });
        }
        let active_fill = fill.filter(|f| f.color.a > 0);
        let active_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt > 0.0);
        if active_fill.is_none() && active_stroke.is_none() {
            validate_path_commands(path, self.page_h)?;
            if let Some(r) = clip {
                let _ = validate_clip_rect(r, self.page_h, "path clip rect")?;
            }
            return Ok(());
        }

        if !self.path_group_open || self.path_group_clip != clip {
            self.close_path_group();
            self.buf.push_str("q\n");
            if let Some(r) = clip {
                let [llx, lly, _, _] = validate_clip_rect(r, self.page_h, "path clip rect")?;
                let w = norm_zero(r.width);
                let h = norm_zero(r.height);
                let _ = writeln!(self.buf, "{} {} {} {} re W n", f3(llx), f3(lly), f3(w), f3(h));
            }
            self.path_group_open = true;
            self.path_group_clip = clip;
            self.path_state = PdfPathGraphicsState::default();
        }

        self.emit_path_alpha(active_fill, active_stroke);
        if let Some(f) = active_fill {
            let rgb = (f.color.r, f.color.g, f.color.b);
            if self.path_state.fill_color != Some(rgb) {
                write_fill_color(&mut self.buf, f.color, self.color_space);
                self.buf.push('\n');
                self.path_state.fill_color = Some(rgb);
            }
        }
        if let Some(st) = active_stroke {
            self.emit_stroke_style(st)?;
        }
        if let Some(stamp) = self.forms.match_path(path, active_fill, active_stroke, self.page_h) {
            self.used.forms.insert(stamp.form_idx);
            let _ = writeln!(self.buf, "q 1 0 0 1 {} {} cm /M{} Do Q", f3(stamp.ox), f3(stamp.oy), stamp.form_idx);
            return Ok(());
        }
        self.emit_path_commands(path)?;

        let even_odd = active_fill.is_some_and(|f| f.fill_rule == FillRule::EvenOdd);
        match (active_fill.is_some(), active_stroke.is_some(), even_odd) {
            (true, true, true) => self.buf.push_str("B*\n"),
            (true, true, false) => self.buf.push_str("B\n"),
            (true, false, true) => self.buf.push_str("f*\n"),
            (true, false, false) => self.buf.push_str("f\n"),
            (false, true, _) => self.buf.push_str("S\n"),
            (false, false, _) => {}
        }
        Ok(())
    }

    fn emit_path_alpha(&mut self, fill: Option<FillPaint>, stroke: Option<StrokePaint>) {
        match (fill, stroke) {
            (Some(f), Some(st)) => {
                if self.path_state.fill_alpha != f.color.a {
                    self.used.gs_both.insert(f.color.a);
                    let _ = writeln!(self.buf, "/GSa{:03} gs", f.color.a);
                    self.path_state.fill_alpha = f.color.a;
                    self.path_state.stroke_alpha = f.color.a;
                }
                if self.path_state.stroke_alpha != st.color.a {
                    self.used.gs_stroke.insert(st.color.a);
                    let _ = writeln!(self.buf, "/GSs{:03} gs", st.color.a);
                    self.path_state.stroke_alpha = st.color.a;
                }
            }
            (Some(f), None) => {
                if self.path_state.fill_alpha != f.color.a {
                    self.used.gs_both.insert(f.color.a);
                    let _ = writeln!(self.buf, "/GSa{:03} gs", f.color.a);
                    self.path_state.fill_alpha = f.color.a;
                    self.path_state.stroke_alpha = f.color.a;
                }
            }
            (None, Some(st)) => {
                if self.path_state.stroke_alpha != st.color.a {
                    self.used.gs_both.insert(st.color.a);
                    let _ = writeln!(self.buf, "/GSa{:03} gs", st.color.a);
                    self.path_state.fill_alpha = st.color.a;
                    self.path_state.stroke_alpha = st.color.a;
                }
            }
            (None, None) => {}
        }
    }

    fn emit_stroke_style(&mut self, st: StrokePaint) -> Result<(), PdfError> {
        let stroke_w = checked_pdf_scalar(st.width_pt, "stroke width")?;
        let rgb = (st.color.r, st.color.g, st.color.b);
        let need_color = self.path_state.stroke_color != Some(rgb);
        let w_bits = stroke_w.to_bits();
        let need_w = self.path_state.line_width_bits != Some(w_bits);
        let need_cap = self.path_state.line_cap != Some(st.cap);
        let need_join = self.path_state.line_join != Some(st.join);
        // PDF defaults miter limit to 10; emit `4 M` for miter joins to match SVG and raster (`CB-1783`).
        let need_miter = st.join == LineJoin::Miter && !self.path_state.miter_limit_set;

        if need_color || need_w || need_cap || need_join || need_miter {
            let mut wrote_any = false;
            if need_color {
                write_stroke_color(&mut self.buf, st.color, self.color_space);
                self.path_state.stroke_color = Some(rgb);
                wrote_any = true;
            }
            if need_w {
                if wrote_any {
                    self.buf.push(' ');
                }
                let _ = write!(self.buf, "{} w", f3(stroke_w));
                self.path_state.line_width_bits = Some(w_bits);
                wrote_any = true;
            }
            if need_cap {
                if wrote_any {
                    self.buf.push(' ');
                }
                let cap_code = match st.cap {
                    LineCap::Butt => 0,
                    LineCap::Round => 1,
                    LineCap::Square => 2,
                };
                let _ = write!(self.buf, "{cap_code} J");
                self.path_state.line_cap = Some(st.cap);
                wrote_any = true;
            }
            if need_join {
                if wrote_any {
                    self.buf.push(' ');
                }
                let join_code = match st.join {
                    LineJoin::Miter => 0,
                    LineJoin::Round => 1,
                    LineJoin::Bevel => 2,
                };
                let _ = write!(self.buf, "{join_code} j");
                self.path_state.line_join = Some(st.join);
                wrote_any = true;
            }
            if need_miter {
                if wrote_any {
                    self.buf.push(' ');
                }
                self.buf.push_str("4 M");
                self.path_state.miter_limit_set = true;
            }
            self.buf.push('\n');
        }

        let mults = st.dash.dash_multipliers();
        let desired_dash = (!mults.is_empty()).then_some((st.dash, w_bits));
        if self.path_state.dash != desired_dash {
            if mults.is_empty() {
                self.buf.push_str("[] 0 d\n");
            } else {
                self.buf.push('[');
                for (idx, &m) in mults.iter().enumerate() {
                    if idx > 0 {
                        self.buf.push(' ');
                    }
                    let dash_len = checked_pdf_scalar((m * st.width_pt).max(0.1), "stroke dash length")?;
                    let _ = write!(self.buf, "{}", f3(dash_len));
                }
                self.buf.push_str("] 0 d\n");
            }
            self.path_state.dash = desired_dash;
        }
        Ok(())
    }

    fn emit_path_commands(&mut self, path: &Path2D) -> Result<(), PdfError> {
        let mut cur = PointPt::new(0.0, 0.0);
        let mut start = cur;
        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(pt) => {
                    check_finite_pt(pt, "MoveTo")?;
                    let x = checked_pdf_scalar(pt.x, "MoveTo.x")?;
                    let y = self.y_pdf(pt.y)?;
                    let _ = writeln!(self.buf, "{} {} m", f3(x), f3(y));
                    cur = pt;
                    start = pt;
                }
                PathCmd::LineTo(pt) => {
                    check_finite_pt(pt, "LineTo")?;
                    let x = checked_pdf_scalar(pt.x, "LineTo.x")?;
                    let y = self.y_pdf(pt.y)?;
                    let _ = writeln!(self.buf, "{} {} l", f3(x), f3(y));
                    cur = pt;
                }
                PathCmd::QuadTo { control, to } => {
                    check_finite_pt(control, "QuadTo.control")?;
                    check_finite_pt(to, "QuadTo.to")?;
                    // Overflow-safe quadratic-to-cubic degree elevation:
                    // C1 = 1/3 P0 + 2/3 P1, C2 = 1/3 P2 + 2/3 P1.
                    let c1x = checked_pdf_scalar((1.0 / 3.0) * cur.x + (2.0 / 3.0) * control.x, "QuadTo.c1.x")?;
                    let c1y = self.y_pdf((1.0 / 3.0) * cur.y + (2.0 / 3.0) * control.y)?;
                    let c2x = checked_pdf_scalar((1.0 / 3.0) * to.x + (2.0 / 3.0) * control.x, "QuadTo.c2.x")?;
                    let c2y = self.y_pdf((1.0 / 3.0) * to.y + (2.0 / 3.0) * control.y)?;
                    let tx = checked_pdf_scalar(to.x, "QuadTo.to.x")?;
                    let ty = self.y_pdf(to.y)?;
                    let _ = writeln!(self.buf, "{} {} {} {} {} {} c", f3(c1x), f3(c1y), f3(c2x), f3(c2y), f3(tx), f3(ty));
                    cur = to;
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    check_finite_pt(c1, "CubicTo.c1")?;
                    check_finite_pt(c2, "CubicTo.c2")?;
                    check_finite_pt(to, "CubicTo.to")?;
                    let c1x = checked_pdf_scalar(c1.x, "CubicTo.c1.x")?;
                    let c1y = self.y_pdf(c1.y)?;
                    let c2x = checked_pdf_scalar(c2.x, "CubicTo.c2.x")?;
                    let c2y = self.y_pdf(c2.y)?;
                    let tx = checked_pdf_scalar(to.x, "CubicTo.to.x")?;
                    let ty = self.y_pdf(to.y)?;
                    let _ = writeln!(self.buf, "{} {} {} {} {} {} c", f3(c1x), f3(c1y), f3(c2x), f3(c2y), f3(tx), f3(ty));
                    cur = to;
                }
                PathCmd::Close => {
                    self.buf.push_str("h\n");
                    cur = start;
                }
            }
            self.check_raw_stream_budget()?;
        }
        Ok(())
    }

    fn emit_text(&mut self, text: &PositionedText) -> Result<(), PdfError> {
        check_finite_pt(text.anchor_pt, "Text.anchor_pt")?;
        if !text.font_size_pt.is_finite() || !text.rotation_deg.is_finite() {
            return Err(PdfError::InvalidScene { message: String::from("text font size and rotation must be finite") });
        }
        if text.font_size_pt <= 0.0 || text.rich.is_empty() {
            return Ok(());
        }
        let has_visible = text.rich.spans.iter().any(|s| !s.text.is_empty() && s.color.unwrap_or(text.color).a > 0);
        if !has_visible {
            return Ok(());
        }
        if self.outline_text { self.emit_outlined_text(text) } else { self.emit_selectable_text(text) }
    }

    fn emit_selectable_text(&mut self, text: &PositionedText) -> Result<(), PdfError> {
        let lines = split_rich_text_lines(&text.rich);
        let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
        let rad = text.rotation_deg.to_radians();
        let (raw_sin, raw_cos) = rad.sin_cos();
        let mut state = SelectableTextState {
            anchor_pt: text.anchor_pt,
            base_color: text.color,
            font_size_pt: text.font_size_pt,
            cos_a: norm_tiny(raw_cos),
            sin_a: norm_tiny(raw_sin),
            active_alpha: if text.color.a > 0 { text.color.a } else { 255 },
            active_color: text.color,
            active_font: None,
            active_rise: 0.0,
            active_bold_stroke: false,
            active_bold_width: 0.0,
            active_stroke_color: None,
            active_italic_slant: false,
            pen_u: 0.0,
            line_v: 0.0,
            in_text_block: false,
            pending_underlines: Vec::new(),
        };

        for (line_idx, line) in lines.iter().enumerate() {
            let line_visible = line.spans.iter().any(|s| !s.text.is_empty() && s.color.unwrap_or(text.color).a > 0);
            if !line_visible {
                continue;
            }
            let visual_spans;
            let span_inputs: Vec<(&curvebook_text::RichSpan, &str, bool)> = if rich_contains_rtl(line) {
                visual_spans = reorder_rich_text_bidi_with_logical(line);
                visual_spans.iter().map(|vs| (&vs.span, vs.logical_text.as_str(), vs.is_rtl)).collect()
            } else {
                line.spans.iter().map(|s| (s, s.text.as_str(), false)).collect()
            };
            let prepared_spans: Vec<PreparedSpan<'_>> = span_inputs
                .into_iter()
                .map(|(span, logical_text, is_rtl)| {
                    prepare_selectable_span(
                        SelectableSpanSpec { span, logical_text, is_rtl, base_color: text.color, base_font_size_pt: text.font_size_pt },
                        self.embedded_fonts,
                        self.typography,
                        self.fallbacks.as_deref_mut(),
                        self.text_ctx,
                    )
                })
                .collect();
            let line_width: f64 = prepared_spans.iter().map(|p| p.width_pt).sum();
            state.pen_u = text.anchor.horizontal_offset_pt(line_width);
            state.line_v = (line_idx as f64) * line_step;
            state.pending_underlines.clear();

            for prepared in &prepared_spans {
                self.emit_prepared_selectable_span(prepared, &mut state)?;
            }

            self.close_selectable_block(&mut state);
            self.emit_pending_underlines(&mut state)?;
        }
        Ok(())
    }

    fn open_selectable_block(&mut self, state: &mut SelectableTextState, color: Rgba8, italic_slant: bool) -> Result<(), PdfError> {
        if state.in_text_block {
            return Ok(());
        }
        // Emit page-level graphics state alpha outside `BT ... ET` per PDF 1.4 operator rules.
        self.buf.push_str("q\n");
        state.active_alpha = if color.a > 0 { color.a } else { 255 };
        if state.active_alpha < 255 {
            self.used.gs_both.insert(state.active_alpha);
            let _ = writeln!(self.buf, "/GSa{:03} gs", state.active_alpha);
        }
        write_fill_color(&mut self.buf, color, self.color_space);
        self.buf.push('\n');
        state.active_color = color;
        state.active_font = None;
        state.active_rise = 0.0;
        state.active_bold_stroke = false;
        state.active_bold_width = 0.0;
        state.active_stroke_color = None;
        state.active_italic_slant = italic_slant;
        self.buf.push_str("BT\n");
        self.emit_text_matrix(state.anchor_pt, state.pen_u, state.line_v, state.cos_a, state.sin_a, italic_slant)?;
        state.in_text_block = true;
        Ok(())
    }

    fn close_selectable_block(&mut self, state: &mut SelectableTextState) {
        if !state.in_text_block {
            return;
        }
        if state.active_bold_stroke {
            self.buf.push_str("0 Tr\n");
            state.active_bold_stroke = false;
            state.active_bold_width = 0.0;
            state.active_stroke_color = None;
        }
        if state.active_rise.abs() > 1e-4 {
            self.buf.push_str("0 Ts\n");
            state.active_rise = 0.0;
        }
        self.buf.push_str("ET\nQ\n");
        state.in_text_block = false;
        state.active_font = None;
        state.active_italic_slant = false;
    }

    fn emit_prepared_selectable_span(&mut self, prepared: &PreparedSpan<'_>, state: &mut SelectableTextState) -> Result<(), PdfError> {
        let span = prepared.span;
        if span.text.is_empty() {
            return Ok(());
        }
        let span_color = prepared.color;
        if span_color.a == 0 {
            self.close_selectable_block(state);
            state.pen_u += prepared.width_pt;
            return Ok(());
        }

        let span_size = effective_span_font_size(state.font_size_pt, span);
        let span_rise = norm_zero(-script_baseline_offset_pt(span.script, state.font_size_pt));
        let embedded_face = self.embedded_fonts.face_for_style(span.weight, span.slope);
        let want_bold_stroke = span.weight == SpanWeight::Bold && embedded_face.is_some_and(|f| !f.is_natively_bold());
        let want_italic_slant = span.slope == SpanSlope::Italic && embedded_face.is_some_and(|f| !f.is_natively_italic());

        for seg in &prepared.segments {
            match seg {
                PreparedPdfSegment::PdfText { font, encoding, width_pt } => {
                    let is_ttf = font.is_embedded_truetype();
                    let style = SpanPdfStyle {
                        color: span_color,
                        size_pt: span_size,
                        rise_pt: span_rise,
                        bold_stroke: is_ttf && want_bold_stroke,
                        italic_slant: is_ttf && want_italic_slant,
                    };
                    let seg_u_start = state.pen_u;
                    self.emit_pdf_text_segment(*font, encoding, style, state)?;
                    state.pen_u += *width_pt;
                    if !state.pen_u.is_finite() {
                        return Err(PdfError::InvalidScene { message: String::from("non-finite PDF text pen position") });
                    }
                    if span.underline && *width_pt > 0.0 {
                        let v0 = state.line_v - span_rise + span_size * 0.12;
                        let v1 = state.line_v - span_rise + span_size * 0.18;
                        state.push_underline(seg_u_start, state.pen_u, v0, v1, span_color);
                    }
                    self.check_raw_stream_budget()?;
                }
                PreparedPdfSegment::Outlined { glyphs, actual_text, width_pt } => {
                    self.emit_prepared_outlined_segment(glyphs, actual_text, *width_pt, state)?;
                    self.check_raw_stream_budget()?;
                }
            }
        }
        Ok(())
    }

    fn emit_pdf_text_segment(
        &mut self,
        font: PdfFontId,
        encoding: &PdfTextEncoding,
        style: SpanPdfStyle,
        state: &mut SelectableTextState,
    ) -> Result<(), PdfError> {
        if encoding.is_empty() {
            return Ok(());
        }
        self.used.fonts.insert(font);
        let embedded_face_idx = self.embedded_fonts.face_index_for_font_id(font);
        if let Some(face_idx) = embedded_face_idx {
            self.used.embedded_faces.insert(face_idx);
        }
        if state.in_text_block && style.color.a != state.active_alpha {
            self.close_selectable_block(state);
        }
        if !state.in_text_block {
            self.open_selectable_block(state, style.color, style.italic_slant)?;
        } else {
            if style.color != state.active_color {
                write_fill_color(&mut self.buf, style.color, self.color_space);
                self.buf.push('\n');
                state.active_color = style.color;
            }
            if style.italic_slant != state.active_italic_slant {
                self.emit_text_matrix(state.anchor_pt, state.pen_u, state.line_v, state.cos_a, state.sin_a, style.italic_slant)?;
                state.active_italic_slant = style.italic_slant;
            }
        }
        if style.bold_stroke {
            let stroke_w = checked_pdf_scalar((style.size_pt * 0.032).max(0.15), "text bold stroke width")?;
            if !state.active_bold_stroke {
                self.buf.push_str("2 Tr\n");
                state.active_bold_stroke = true;
            }
            if state.active_stroke_color != Some(style.color) {
                write_stroke_color(&mut self.buf, style.color, self.color_space);
                self.buf.push('\n');
                state.active_stroke_color = Some(style.color);
            }
            if (stroke_w - state.active_bold_width).abs() > 1e-4 {
                let _ = writeln!(self.buf, "{} w 1 J 1 j", f3(stroke_w));
                state.active_bold_width = stroke_w;
            }
        } else if state.active_bold_stroke {
            self.buf.push_str("0 Tr\n");
            state.active_bold_stroke = false;
        }
        if (style.rise_pt - state.active_rise).abs() > 1e-4 {
            let rise = checked_pdf_scalar(style.rise_pt, "text rise")?;
            let _ = writeln!(self.buf, "{} Ts", f3(rise));
            state.active_rise = style.rise_pt;
        }
        let size_pt = checked_pdf_scalar(style.size_pt, "text font size")?;
        let size_key = (size_pt * 100.0).round();
        let need_tf = state.active_font.is_none_or(|(pf, ps)| pf != font || (ps - size_key).abs() > 0.5);
        if need_tf {
            let _ = writeln!(self.buf, "/{} {} Tf", font.tag(), f2(size_pt));
            state.active_font = Some((font, size_key));
        }
        match encoding {
            PdfTextEncoding::SingleByte(bytes) => {
                write_pdf_bytes_literal(&mut self.buf, bytes);
                self.buf.push_str(" Tj\n");
            }
            PdfTextEncoding::ShapedIdentity { glyphs, trailing_adj_1000 } => {
                let usage = embedded_face_idx
                    .and_then(|idx| self.doc_face_usage.get_mut(idx))
                    .ok_or_else(|| PdfError::InvalidScene { message: String::from("missing embedded font CID table for Type0 text run") })?;
                emit_shaped_identity_run(&mut self.buf, glyphs, *trailing_adj_1000, style.rise_pt, size_pt, usage)?;
            }
        }
        Ok(())
    }

    fn emit_prepared_outlined_segment(
        &mut self,
        glyphs: &[PositionedGlyphOutline],
        actual_text: &str,
        width_pt: f64,
        state: &mut SelectableTextState,
    ) -> Result<(), PdfError> {
        // Close any active `BT ... ET` and outer alpha `q ... Q` before emitting vector glyph outlines.
        self.close_selectable_block(state);
        let xform = TextOutlineTransform {
            ax: state.anchor_pt.x,
            ay: state.anchor_pt.y,
            u_start: state.pen_u,
            v_start: state.line_v,
            cos_a: state.cos_a,
            sin_a: state.sin_a,
            page_h: self.page_h,
        };
        let tagged = self.begin_actual_text_span(actual_text);
        for glyph in glyphs {
            self.emit_single_outlined_glyph(glyph, state.base_color, &xform)?;
        }
        if tagged {
            self.end_actual_text_span();
        }
        state.pen_u += width_pt;
        if !state.pen_u.is_finite() {
            return Err(PdfError::InvalidScene { message: String::from("non-finite PDF outlined text pen position") });
        }
        Ok(())
    }

    fn emit_text_matrix(&mut self, anchor_pt: PointPt, pen_u: f64, line_v: f64, cos_a: f64, sin_a: f64, italic_slant: bool) -> Result<(), PdfError> {
        let tx = checked_pdf_scalar(anchor_pt.x + pen_u * cos_a - line_v * sin_a, "text matrix tx")?;
        let y_scene = anchor_pt.y + pen_u * sin_a + line_v * cos_a;
        let ty = self.y_pdf(y_scene)?;
        let slant = if italic_slant { 0.2125 } else { 0.0 };
        let c = norm_tiny(sin_a + slant * cos_a);
        let d = norm_tiny(cos_a - slant * sin_a);
        if !cos_a.is_finite() || !sin_a.is_finite() || !c.is_finite() || !d.is_finite() {
            return Err(PdfError::InvalidScene { message: String::from("non-finite PDF text matrix component") });
        }
        let _ = writeln!(self.buf, "{} {} {} {} {} {} Tm", f6(cos_a), f6(norm_tiny(-sin_a)), f6(c), f6(d), f3(tx), f3(ty));
        Ok(())
    }

    fn emit_outlined_text(&mut self, text: &PositionedText) -> Result<(), PdfError> {
        let lines = split_rich_text_lines(&text.rich);
        let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
        let rad = text.rotation_deg.to_radians();
        let (sin_a, cos_a) = rad.sin_cos();

        for (line_idx, line) in lines.iter().enumerate() {
            let visual_line: Cow<'_, RichText> = if rich_contains_rtl(line) { Cow::Owned(reorder_rich_text_bidi(line)) } else { Cow::Borrowed(line) };
            let outlines = outline_visual_rich_text_rotated_with_typography_and_ctx(
                &visual_line,
                (0.0, 0.0),
                text.font_size_pt,
                0.0,
                self.typography,
                self.fallbacks.as_deref_mut(),
                self.text_ctx,
            );
            if outlines.is_empty() {
                continue;
            }
            let line_width: f64 = outlines.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
            let u_start = text.anchor.horizontal_offset_pt(line_width);
            let v_start = (line_idx as f64) * line_step;
            let xform = TextOutlineTransform { ax: text.anchor_pt.x, ay: text.anchor_pt.y, u_start, v_start, cos_a, sin_a, page_h: self.page_h };

            let logical_line: String = line.spans.iter().map(|s| s.text.as_str()).collect();
            let tagged = self.begin_actual_text_span(&logical_line);
            for glyph in &outlines {
                self.emit_single_outlined_glyph(glyph, text.color, &xform)?;
            }
            if tagged {
                self.end_actual_text_span();
            }
        }
        Ok(())
    }

    /// Open a PDF 1.5+ `/Span << /ActualText <FEFF...> >> BDC` marked-content span when emitting
    /// PDF 1.7 and `text` is non-empty, so outlined or fallback glyphs copy-paste cleanly as exact
    /// Unicode text (ISO 32000-1 §14.9.4).
    fn begin_actual_text_span(&mut self, text: &str) -> bool {
        if self.options.version != PdfVersion::Pdf17 || text.is_empty() {
            return false;
        }
        self.buf.push_str("/Span << /ActualText <FEFF");
        for unit in text.encode_utf16() {
            let _ = write!(self.buf, "{unit:04X}");
        }
        self.buf.push_str("> >> BDC\n");
        true
    }

    fn end_actual_text_span(&mut self) {
        self.buf.push_str("EMC\n");
    }

    fn emit_single_outlined_glyph(
        &mut self,
        glyph: &PositionedGlyphOutline,
        default_color: Rgba8,
        xform: &TextOutlineTransform,
    ) -> Result<(), PdfError> {
        if glyph.commands.is_empty() {
            return Ok(());
        }
        let color = glyph.color.unwrap_or(default_color);
        if color.a == 0 {
            return Ok(());
        }

        // All emitted glyph contours are closed filled outlines (`CB-1788`).
        self.buf.push_str("q\n");
        if color.a < 255 {
            self.used.gs_both.insert(color.a);
            let _ = writeln!(self.buf, "/GSa{:03} gs", color.a);
        }
        write_fill_color(&mut self.buf, color, self.color_space);
        self.buf.push('\n');

        let mut cur_scene = PointPt::new(0.0, 0.0);
        let mut start_scene = cur_scene;
        for cmd in &glyph.commands {
            match *cmd {
                GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                    let p = xform.to_pdf(x_pt, y_pt)?;
                    let _ = writeln!(self.buf, "{} {} m", f3(norm_zero(p.x)), f3(norm_zero(p.y)));
                    cur_scene = PointPt::new(x_pt, y_pt);
                    start_scene = cur_scene;
                }
                GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                    let p = xform.to_pdf(x_pt, y_pt)?;
                    let _ = writeln!(self.buf, "{} {} l", f3(norm_zero(p.x)), f3(norm_zero(p.y)));
                    cur_scene = PointPt::new(x_pt, y_pt);
                }
                GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                    let c1x = (1.0 / 3.0) * cur_scene.x + (2.0 / 3.0) * cx_pt;
                    let c1y = (1.0 / 3.0) * cur_scene.y + (2.0 / 3.0) * cy_pt;
                    let c2x = (1.0 / 3.0) * x_pt + (2.0 / 3.0) * cx_pt;
                    let c2y = (1.0 / 3.0) * y_pt + (2.0 / 3.0) * cy_pt;
                    let p1 = xform.to_pdf(c1x, c1y)?;
                    let p2 = xform.to_pdf(c2x, c2y)?;
                    let p3 = xform.to_pdf(x_pt, y_pt)?;
                    let _ = writeln!(
                        self.buf,
                        "{} {} {} {} {} {} c",
                        f3(norm_zero(p1.x)),
                        f3(norm_zero(p1.y)),
                        f3(norm_zero(p2.x)),
                        f3(norm_zero(p2.y)),
                        f3(norm_zero(p3.x)),
                        f3(norm_zero(p3.y)),
                    );
                    cur_scene = PointPt::new(x_pt, y_pt);
                }
                GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                    let p1 = xform.to_pdf(c1x_pt, c1y_pt)?;
                    let p2 = xform.to_pdf(c2x_pt, c2y_pt)?;
                    let p3 = xform.to_pdf(x_pt, y_pt)?;
                    let _ = writeln!(
                        self.buf,
                        "{} {} {} {} {} {} c",
                        f3(norm_zero(p1.x)),
                        f3(norm_zero(p1.y)),
                        f3(norm_zero(p2.x)),
                        f3(norm_zero(p2.y)),
                        f3(norm_zero(p3.x)),
                        f3(norm_zero(p3.y)),
                    );
                    cur_scene = PointPt::new(x_pt, y_pt);
                }
                GlyphOutlineCmd::Close => {
                    self.buf.push_str("h\n");
                    cur_scene = start_scene;
                }
            }
            self.check_raw_stream_budget()?;
        }

        self.buf.push_str("f\nQ\n");
        Ok(())
    }

    fn emit_pending_underlines(&mut self, state: &mut SelectableTextState) -> Result<(), PdfError> {
        if state.pending_underlines.is_empty() {
            return Ok(());
        }
        let xform = TextOutlineTransform {
            ax: state.anchor_pt.x,
            ay: state.anchor_pt.y,
            u_start: 0.0,
            v_start: 0.0,
            cos_a: state.cos_a,
            sin_a: state.sin_a,
            page_h: self.page_h,
        };
        for ul in state.pending_underlines.drain(..) {
            if ul.color.a == 0 {
                continue;
            }
            let p0 = xform.to_pdf(ul.u0, ul.v0)?;
            let p1 = xform.to_pdf(ul.u1, ul.v0)?;
            let p2 = xform.to_pdf(ul.u1, ul.v1)?;
            let p3 = xform.to_pdf(ul.u0, ul.v1)?;
            self.buf.push_str("q\n");
            if ul.color.a < 255 {
                self.used.gs_both.insert(ul.color.a);
                let _ = writeln!(self.buf, "/GSa{:03} gs", ul.color.a);
            }
            write_fill_color(&mut self.buf, ul.color, self.color_space);
            self.buf.push('\n');
            let _ = writeln!(self.buf, "{} {} m", f3(p0.x), f3(p0.y));
            let _ = writeln!(self.buf, "{} {} l", f3(p1.x), f3(p1.y));
            let _ = writeln!(self.buf, "{} {} l", f3(p2.x), f3(p2.y));
            let _ = writeln!(self.buf, "{} {} l", f3(p3.x), f3(p3.y));
            self.buf.push_str("h\nf\nQ\n");
            self.check_raw_stream_budget()?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct PendingPdfUnderline {
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    color: Rgba8,
}

struct SelectableTextState {
    anchor_pt: PointPt,
    base_color: Rgba8,
    font_size_pt: f64,
    cos_a: f64,
    sin_a: f64,
    active_alpha: u8,
    active_color: Rgba8,
    active_font: Option<(PdfFontId, f64)>,
    active_rise: f64,
    active_bold_stroke: bool,
    active_bold_width: f64,
    active_stroke_color: Option<Rgba8>,
    active_italic_slant: bool,
    pen_u: f64,
    line_v: f64,
    in_text_block: bool,
    pending_underlines: Vec<PendingPdfUnderline>,
}

impl SelectableTextState {
    fn push_underline(&mut self, u0: f64, u1: f64, v0: f64, v1: f64, color: Rgba8) {
        if let Some(last) = self.pending_underlines.last_mut()
            && (last.u1 - u0).abs() <= 1e-6
            && (last.v0 - v0).abs() <= 1e-6
            && (last.v1 - v1).abs() <= 1e-6
            && last.color == color
        {
            last.u1 = u1;
            return;
        }
        self.pending_underlines.push(PendingPdfUnderline { u0, u1, v0, v1, color });
    }
}

#[derive(Clone, Copy)]
struct SpanPdfStyle {
    color: Rgba8,
    size_pt: f64,
    rise_pt: f64,
    bold_stroke: bool,
    italic_slant: bool,
}

struct TextOutlineTransform {
    ax: f64,
    ay: f64,
    u_start: f64,
    v_start: f64,
    cos_a: f64,
    sin_a: f64,
    page_h: f64,
}

impl TextOutlineTransform {
    fn to_pdf(&self, local_x: f64, local_y: f64) -> Result<PointPt, PdfError> {
        if !local_x.is_finite() || !local_y.is_finite() {
            return Err(PdfError::InvalidScene { message: String::from("non-finite glyph outline coordinate") });
        }
        let u = self.u_start + local_x;
        let v = self.v_start + local_y;
        let x_scene = checked_pdf_scalar(self.ax + u * self.cos_a - v * self.sin_a, "outlined glyph x")?;
        let y_scene = self.ay + u * self.sin_a + v * self.cos_a;
        let y_pdf = checked_pdf_scalar(self.page_h - y_scene, "outlined glyph y")?;
        Ok(PointPt::new(x_scene, y_pdf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miter_join_emits_miter_limit_4_and_outlined_glyphs_always_fill() {
        let options = PdfExportOptions::default();
        let typography = ExportTypography::default();
        let embedded = EmbeddedPdfFonts::empty();
        let mut usage = Vec::new();
        let mut images = PdfImageRegistry::default();
        let mut ocgs = PdfOcgRegistry::default();
        let mut forms = PdfFormRegistry::default();
        let mut cumulative_stream_bytes = 0_usize;
        let mut text_ctx = TextLayoutContext::default();
        let mut ctx = StreamCtx {
            buf: String::new(),
            used: PageResourcesUsed::default(),
            page_h: 100.0,
            color_space: PdfColorSpace::Srgb,
            outline_text: true,
            options: &options,
            embedded_fonts: &embedded,
            doc_face_usage: &mut usage,
            typography: &typography,
            fallbacks: None,
            images: &mut images,
            ocgs: &mut ocgs,
            forms: &mut forms,
            cumulative_raw_stream_bytes: 0,
            raw_stream_limit: 1024 * 1024,
            cumulative_stream_bytes: &mut cumulative_stream_bytes,
            max_output_bytes: 1024 * 1024,
            text_ctx: &mut text_ctx,
            path_group_open: false,
            path_group_clip: None,
            path_state: PdfPathGraphicsState::default(),
        };
        let mut path = Path2D::new();
        path.commands.push(PathCmd::MoveTo(PointPt::new(10.0, 10.0)));
        path.commands.push(PathCmd::LineTo(PointPt::new(20.0, 80.0)));
        path.commands.push(PathCmd::LineTo(PointPt::new(22.0, 10.0)));
        let miter_stroke = StrokePaint { join: LineJoin::Miter, ..StrokePaint::solid(Rgba8::BLACK, 2.0) };
        ctx.emit_path(&path, None, Some(miter_stroke), None).expect("emit miter path");
        ctx.close_path_group();
        assert!(ctx.buf.contains("0 j 4 M\n"), "miter join must set PDF miter limit 4:\n{}", ctx.buf);

        ctx.buf.clear();
        let mut state = SelectableTextState {
            anchor_pt: PointPt::new(10.0, 40.0),
            base_color: Rgba8::BLACK,
            font_size_pt: 20.0,
            cos_a: 1.0,
            sin_a: 0.0,
            active_alpha: 255,
            active_color: Rgba8::BLACK,
            active_font: None,
            active_rise: 0.0,
            active_bold_stroke: false,
            active_bold_width: 0.0,
            active_stroke_color: None,
            active_italic_slant: false,
            pen_u: 0.0,
            line_v: 0.0,
            in_text_block: false,
            pending_underlines: Vec::new(),
        };
        let closed_cmds = vec![
            GlyphOutlineCmd::MoveTo { x_pt: 0.0, y_pt: 0.0 },
            GlyphOutlineCmd::LineTo { x_pt: 5.0, y_pt: 0.0 },
            GlyphOutlineCmd::LineTo { x_pt: 5.0, y_pt: 8.0 },
            GlyphOutlineCmd::Close,
        ];
        let glyphs = vec![PositionedGlyphOutline {
            codepoint: 'x',
            origin_x_pt: 0.0,
            origin_y_pt: 0.0,
            advance_x_pt: 6.0,
            color: None,
            commands: closed_cmds,
            font_cache_id: 0,
            glyph_id: 0,
            font_size_pt: 12.0,
            synthetic_slant: false,
            underlined: false,
        }];
        ctx.emit_prepared_outlined_segment(&glyphs, "x", 6.0, &mut state).expect("emit outlined glyph");
        assert!(ctx.buf.contains("f\nQ\n"), "outlined glyphs must fill:\n{}", ctx.buf);
        assert!(!ctx.buf.contains("S\nQ\n"), "outlined glyphs must not stroke:\n{}", ctx.buf);
    }
}
