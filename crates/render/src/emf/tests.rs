use super::text::EmfTextSpanSpec;
use super::{EmfWriter, MAX_EMF_BEZIER_CHUNK_POINTS, SceneMetrics};
use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, StrokePaint};
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, RichSpan};

#[test]
fn aud11_11_emf_writer_enforces_budget_before_unbounded_bezier_or_text_buffering() {
    let scene = ChartScene::new("emf-budget", "Budget", 100.0, 100.0, Some(Rgba8::WHITE));
    let metrics = SceneMetrics::from_scene(&scene).expect("metrics");

    // 1. Tight budget rejects a long cubic path when flushing bounded chunks instead of buffering unboundedly.
    let mut bezier_writer = EmfWriter::new(metrics, Rgba8::WHITE).expect("writer");
    bezier_writer.max_output_bytes = 32 * 1024;
    let mut path = Path2D::new();
    path.commands.push(PathCmd::MoveTo(PointPt::new(0.0, 0.0)));
    let n_cubics = (MAX_EMF_BEZIER_CHUNK_POINTS / 3) * 3;
    for i in 0..n_cubics {
        let x = f64::from(u32::try_from(i).unwrap_or(0)) * 0.01;
        path.commands.push(PathCmd::CubicTo { c1: PointPt::new(x + 0.002, 1.0), c2: PointPt::new(x + 0.006, 2.0), to: PointPt::new(x + 0.01, 0.0) });
    }
    let err = bezier_writer.emit_path(&path, None, Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), None).expect_err("must reject over-budget bezier");
    assert!(err.to_string().contains("exceeds maximum"));

    // 2. Tight budget rejects oversized text span before allocating utf16/dx buffers.
    let mut text_writer = EmfWriter::new(metrics, Rgba8::WHITE).expect("writer");
    text_writer.max_output_bytes = 256;
    let huge_span = RichSpan::plain("A".repeat(10_000));
    let text_err = text_writer
        .emit_text_span(EmfTextSpanSpec {
            span: &huge_span,
            origin_pt: PointPt::new(10.0, 20.0),
            size_pt: 12.0,
            rad: 0.0,
            escapement_tenths: 0,
            color: Rgba8::BLACK,
            typography: ExportTypography::global_default(),
            is_visual_rtl: false,
        })
        .expect_err("must reject over-budget text span pre-allocation");
    assert!(text_err.to_string().contains("exceeds maximum"));
}

fn collect_emf_records(bytes: &[u8]) -> Vec<(u32, &[u8])> {
    let mut records = Vec::new();
    let mut off = 0usize;
    while off + 8 <= bytes.len() {
        let i_type = u32::from_le_bytes(bytes[off..off + 4].try_into().expect("i_type"));
        let n_size = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().expect("n_size")) as usize;
        assert!(n_size >= 8 && n_size.is_multiple_of(4) && off + n_size <= bytes.len(), "malformed EMF record at {off}");
        records.push((i_type, &bytes[off + 8..off + n_size]));
        off += n_size;
    }
    assert_eq!(off, bytes.len());
    records
}

#[test]
fn emf_underline_alpha_blend_nonfinite_clip_and_handle_cache_invariants() {
    use super::{
        BLENDFUNCTION_SRC_ALPHA, EMR_ALPHABLEND, EMR_CREATEBRUSHINDIRECT, EMR_CREATEPEN, EMR_DELETEOBJECT, EMR_EXTCREATEFONTINDIRECTW,
        EMR_EXTCREATEPEN, EMR_INTERSECTCLIPRECT, EMR_RESTOREDC, EMR_SAVEDC, EMR_STRETCHDIBITS, encode_emf,
    };
    use curvebook_chart::{FillPaint, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, TextAnchor};
    use curvebook_text::{RichText, SpanScript, SpanSlope, SpanWeight};

    // 1. CB-402: lfUnderline reflects RichSpan::underline and is keyed separately in font cache.
    let mut underline_scene = ChartScene::new("emf-u", "Underline", 200.0, 100.0, Some(Rgba8::WHITE));
    underline_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![
            RichSpan::plain("Plain "),
            RichSpan {
                text: String::from("Underlined"),
                script: SpanScript::Baseline,
                weight: SpanWeight::Regular,
                slope: SpanSlope::Upright,
                underline: true,
                color: None,
                font_family: None,
                scale: 1.0,
            },
        ]),
        anchor_pt: PointPt::new(10.0, 40.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let u_bytes = encode_emf(&underline_scene).expect("encode underline emf");
    let u_recs = collect_emf_records(&u_bytes);
    // In EMR_EXTCREATEFONTINDIRECTW payload: handle(4) + lfHeight(4) + lfWidth(4) + lfEsc(4) + lfOri(4) + lfWeight(4) + lfItalic(1) + lfUnderline(1) => byte index 25.
    let underline_flags: Vec<u8> = u_recs.iter().filter(|&&(t, _)| t == EMR_EXTCREATEFONTINDIRECTW).map(|&(_, p)| p[25]).collect();
    assert_eq!(underline_flags, vec![0, 1], "expected one plain and one underlined font record");

    // 2. CB-403: transparent raster skipped, opaque uses SRCCOPY, semi-transparent uses EMR_ALPHABLEND with premultiplied BGRA.
    let make_img_prim = |rgba: Vec<u8>| {
        ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: String::from("img"),
            media_type: curvebook_doc::ImageMimeKind::Png,
            pixel_size: (2, 1),
            rgba: curvebook_doc::SharedVec::from_vec(rgba),
            bounds_pt: RectPt::new(10.0, 10.0, 20.0, 10.0),
            crop: curvebook_doc::CropInsetsPt::default(),
            rotation_deg: 0.0,
            clip: None,
            content_hash: Default::default(),
        })
    };

    let mut transp_scene = ChartScene::new("emf-t", "Transparent", 100.0, 100.0, Some(Rgba8::WHITE));
    transp_scene.primitives.push(make_img_prim(vec![0, 0, 0, 0, 255, 0, 0, 0]));
    let t_bytes = encode_emf(&transp_scene).expect("transparent emf");
    let t_recs = collect_emf_records(&t_bytes);
    assert!(t_recs.iter().all(|&(t, _)| t != EMR_STRETCHDIBITS && t != EMR_ALPHABLEND));

    let mut opaque_scene = ChartScene::new("emf-o", "Opaque", 100.0, 100.0, Some(Rgba8::WHITE));
    opaque_scene.primitives.push(make_img_prim(vec![255, 0, 0, 255, 0, 255, 0, 255]));
    let o_bytes = encode_emf(&opaque_scene).expect("opaque emf");
    let o_recs = collect_emf_records(&o_bytes);
    assert_eq!(o_recs.iter().filter(|&&(t, _)| t == EMR_STRETCHDIBITS).count(), 1);
    assert_eq!(o_recs.iter().filter(|&&(t, _)| t == EMR_ALPHABLEND).count(), 0);

    let mut alpha_scene = ChartScene::new("emf-a", "Alpha", 100.0, 100.0, Some(Rgba8::WHITE));
    alpha_scene.primitives.push(make_img_prim(vec![200, 100, 50, 128, 0, 0, 0, 0]));
    let a_bytes = encode_emf(&alpha_scene).expect("alpha emf");
    let a_recs = collect_emf_records(&a_bytes);
    assert_eq!(a_recs.iter().filter(|&&(t, _)| t == EMR_STRETCHDIBITS).count(), 0);
    let ab_payloads: Vec<&[u8]> = a_recs.iter().filter(|&&(t, _)| t == EMR_ALPHABLEND).map(|&(_, p)| p).collect();
    assert_eq!(ab_payloads.len(), 1);
    let ab = ab_payloads[0];
    // BlendFunction is at payload offset 32..36 (record offset 40..44).
    let blend_fn = u32::from_le_bytes(ab[32..36].try_into().expect("blend_fn"));
    assert_eq!(blend_fn, BLENDFUNCTION_SRC_ALPHA);
    let off_bmi = u32::from_le_bytes(ab[76..80].try_into().expect("off_bmi"));
    let off_bits = u32::from_le_bytes(ab[84..88].try_into().expect("off_bits"));
    assert_eq!((off_bmi, off_bits), (108, 148));
    // Every premultiplied BGRA pixel must satisfy b, g, r <= a.
    let bits = &ab[(off_bits as usize - 8)..];
    for px in bits.as_chunks::<4>().0 {
        assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3], "non-premultiplied pixel: {px:?}");
    }

    // 3. CB-443: non-finite inner PushClip still emits SAVEDC + empty INTERSECTCLIPRECT so PopClip does not pop outer clip.
    let mut clip_scene = ChartScene::new("emf-c", "Clip", 100.0, 100.0, Some(Rgba8::WHITE));
    clip_scene.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(10.0, 10.0, 80.0, 80.0) });
    clip_scene.primitives.push(ScenePrimitive::PushClip { rect: RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 } });
    clip_scene.primitives.push(ScenePrimitive::PopClip);
    clip_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(20.0, 20.0, 20.0, 20.0)),
        fill: Some(FillPaint::solid(Rgba8::BLACK)),
        stroke: None,
        clip: None,
    });
    clip_scene.primitives.push(ScenePrimitive::PopClip);
    let c_bytes = encode_emf(&clip_scene).expect("clip emf");
    let c_recs = collect_emf_records(&c_bytes);
    assert_eq!(c_recs.iter().filter(|&&(t, _)| t == EMR_SAVEDC).count(), 2);
    assert_eq!(c_recs.iter().filter(|&&(t, _)| t == EMR_RESTOREDC).count(), 2);
    let clip_rects: Vec<[i32; 4]> = c_recs
        .iter()
        .filter(|&&(t, _)| t == EMR_INTERSECTCLIPRECT)
        .map(|&(_, p)| {
            [
                i32::from_le_bytes(p[0..4].try_into().expect("l")),
                i32::from_le_bytes(p[4..8].try_into().expect("t")),
                i32::from_le_bytes(p[8..12].try_into().expect("r")),
                i32::from_le_bytes(p[12..16].try_into().expect("b")),
            ]
        })
        .collect();
    assert_eq!(clip_rects.len(), 2);
    assert_eq!(clip_rects[1], [0, 0, 0, 0]);

    // 4. CB-468: repeated identical paths & text reuse cached GDI handles and delete all handles before EOF.
    let mut dense_scene = ChartScene::new("emf-cache", "Cache", 200.0, 200.0, Some(Rgba8::WHITE));
    for i in 0..40 {
        let x = 10.0 + f64::from(i) * 3.0;
        dense_scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x, 10.0, 2.0, 2.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(20, 90, 180))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
        dense_scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("42"),
            anchor_pt: PointPt::new(x, 50.0),
            anchor: TextAnchor::Start,
            font_size_pt: 10.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
    let d_bytes = encode_emf(&dense_scene).expect("dense emf");
    let d_recs = collect_emf_records(&d_bytes);
    let created_brushes = d_recs.iter().filter(|&&(t, _)| t == EMR_CREATEBRUSHINDIRECT).count();
    let created_pens = d_recs.iter().filter(|&&(t, _)| t == EMR_CREATEPEN || t == EMR_EXTCREATEPEN).count();
    let created_fonts = d_recs.iter().filter(|&&(t, _)| t == EMR_EXTCREATEFONTINDIRECTW).count();
    let deleted_objs = d_recs.iter().filter(|&&(t, _)| t == EMR_DELETEOBJECT).count();
    assert!(created_brushes <= 2, "expected cached brushes <= 2, got {created_brushes}");
    assert_eq!(created_pens, 1, "expected 1 cached pen");
    assert_eq!(created_fonts, 1, "expected 1 cached font");
    assert_eq!(deleted_objs, created_brushes + created_pens + created_fonts, "all cached handles must be deleted");
}

#[test]
fn bounds_rect_and_point_is_finite_guards() {
    use super::{BoundsRect, point_is_finite};

    let mut b = BoundsRect::empty();
    assert_eq!(b.as_ltrb(50, 60), [0, 0, 50, 60]);

    b.include_pt(10, 20);
    assert_eq!(b.as_ltrb(50, 60), [10, 20, 10, 20]);
    b.include_pt(-5, 40);
    assert_eq!(b.as_ltrb(50, 60), [-5, 20, 10, 40]);

    let mut other = BoundsRect::empty();
    b.include_rect(other);
    assert_eq!(b.as_ltrb(50, 60), [-5, 20, 10, 40]);

    other.include_pt(-12, 5);
    other.include_pt(25, 45);
    b.include_rect(other);
    assert_eq!(b.as_ltrb(50, 60), [-12, 5, 25, 45]);

    assert!(point_is_finite(PointPt::new(0.0, -12.5)));
    assert!(!point_is_finite(PointPt::new(f64::NAN, 0.0)));
    assert!(!point_is_finite(PointPt::new(0.0, f64::INFINITY)));
    assert!(!point_is_finite(PointPt::new(f64::NEG_INFINITY, 1.0)));
}

#[test]
fn emf_rejects_excessive_clip_nesting_and_non_finite_path_vertices() {
    use super::{MAX_EMF_CLIP_DEPTH, encode_emf};
    use curvebook_chart::{RectPt, ScenePrimitive};

    let mut deep = ChartScene::new("emf-clip", "DeepClip", 100.0, 100.0, Some(Rgba8::WHITE));
    for _ in 0..=MAX_EMF_CLIP_DEPTH {
        deep.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(0.0, 0.0, 50.0, 50.0) });
    }
    let err = encode_emf(&deep).expect_err("exceeding MAX_EMF_CLIP_DEPTH must fail");
    assert!(matches!(err, crate::RenderError::InvalidTarget { .. }), "expected InvalidTarget, got {err:?}");

    let mut bad_path = ChartScene::new("emf-nan", "NanPath", 100.0, 100.0, Some(Rgba8::WHITE));
    bad_path.primitives.push(ScenePrimitive::Path {
        path: Path2D { commands: vec![PathCmd::MoveTo(PointPt::new(10.0, 10.0)), PathCmd::LineTo(PointPt::new(f64::NAN, 20.0))] },
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let err = encode_emf(&bad_path).expect_err("non-finite path vertex must fail");
    assert!(matches!(err, crate::RenderError::InvalidTarget { .. }), "expected InvalidTarget, got {err:?}");
}

#[test]
fn emf_font_pitch_and_family_reflects_monospace_serif_and_sans() {
    use super::{EMR_EXTCREATEFONTINDIRECTW, encode_emf};
    use curvebook_chart::{PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_text::RichText;

    let mut scene = ChartScene::new("emf-fonts", "Fonts", 240.0, 120.0, Some(Rgba8::WHITE));
    for (idx, fam) in ["Courier New", "Times New Roman", "Arial"].into_iter().enumerate() {
        let mut span = RichSpan::plain("iiiMMM");
        span.font_family = Some(String::from(fam));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::new(vec![span]),
            anchor_pt: PointPt::new(10.0, 20.0 + (idx as f64) * 25.0),
            anchor: TextAnchor::Start,
            font_size_pt: 12.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
    let bytes = encode_emf(&scene).expect("encode emf fonts");
    let mut pitches = Vec::new();
    let mut off = 0_usize;
    while off + 8 <= bytes.len() {
        let rec_type = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let rec_size = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]) as usize;
        if rec_type == EMR_EXTCREATEFONTINDIRECTW && off + 40 < bytes.len() {
            // Header (8) + ihFont (4) + LOGFONTW offset 27 = lfPitchAndFamily (byte offset 39 from record start).
            pitches.push(bytes[off + 39]);
        }
        if rec_size < 8 || off + rec_size > bytes.len() {
            break;
        }
        off += rec_size;
    }
    assert_eq!(pitches, vec![0x31, 0x12, 0x22], "expected FIXED|MODERN, VARIABLE|ROMAN, VARIABLE|SWISS");
}

#[test]
fn emf_translucent_stroke_and_text_blend_over_filled_layer_and_narrow_non_round_uses_extpen() {
    use super::{EMR_CREATEPEN, EMR_EXTCREATEPEN, EMR_SETTEXTCOLOR, encode_emf};
    use curvebook_chart::{FillPaint, LineCap, LineJoin, PositionedText, RectPt, ScenePrimitive, TextAnchor};
    use curvebook_palette::LineDashStyle;
    use curvebook_text::RichText;

    let mut scene = ChartScene::new("emf-under-blend", "Under Blend", 120.0, 100.0, Some(Rgba8::WHITE));
    // Dark filled rectangle covering [10..90, 10..90] on a WHITE canvas background.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(10.0, 10.0, 80.0, 80.0)),
        fill: Some(FillPaint::solid(Rgba8::BLACK)),
        stroke: None,
        clip: None,
    });
    // Translucent white 0.75 pt Butt/Miter stroke inside the dark rectangle.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(20.0, 30.0), PointPt::new(70.0, 30.0)),
        fill: None,
        stroke: Some(StrokePaint {
            color: Rgba8::rgba(255, 255, 255, 128),
            width_pt: 0.75,
            dash: LineDashStyle::Solid,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
        }),
        clip: None,
    });
    // Translucent white text inside the dark rectangle.
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("OverDark"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::rgba(255, 255, 255, 128),
    }));

    let bytes = encode_emf(&scene).expect("encode under-blend emf");
    let recs = collect_emf_records(&bytes);
    assert_eq!(recs.iter().filter(|&&(t, _)| t == EMR_CREATEPEN).count(), 0, "0.75 pt Butt/Miter must use EMR_EXTCREATEPEN");
    let ext_pens: Vec<&[u8]> = recs.iter().filter(|&&(t, _)| t == EMR_EXTCREATEPEN).map(|&(_, p)| p).collect();
    assert_eq!(ext_pens.len(), 1);
    // EXTLOGPEN layout inside EMR_EXTCREATEPEN payload:
    // handle(4) + offBmi(4) + cbBmi(4) + offBits(4) + cbBits(4) + elpPenStyle(4) + elpWidth(4) + elpBrushStyle(4) + elpColor(4)
    let pen_style = u32::from_le_bytes(ext_pens[0][20..24].try_into().expect("pen_style"));
    let pen_colorref = u32::from_le_bytes(ext_pens[0][32..36].try_into().expect("pen_colorref"));
    assert_eq!(pen_style, 0x0001_2200, "expected PS_GEOMETRIC | PS_ENDCAP_FLAT | PS_JOIN_MITER");
    let pen_r = (pen_colorref & 0xFF) as u8;
    assert!((120..=136).contains(&pen_r), "translucent white stroke over black must blend near 128, got COLORREF {pen_colorref:#010X}");

    let text_colors: Vec<u32> =
        recs.iter().filter(|&&(t, _)| t == EMR_SETTEXTCOLOR).map(|&(_, p)| u32::from_le_bytes(p[0..4].try_into().expect("text_colorref"))).collect();
    assert_eq!(text_colors.len(), 1);
    let txt_r = (text_colors[0] & 0xFF) as u8;
    assert!((120..=136).contains(&txt_r), "translucent white text over black must blend near 128, got COLORREF {:#010X}", text_colors[0]);
}

#[test]
fn emf_sets_halftone_stretch_miter_limit_4_rtl_ignorelanguage_and_recent_layer_blending() {
    use super::{
        EMR_CREATEBRUSHINDIRECT, EMR_EXTTEXTOUTW, EMR_SETMITERLIMIT, EMR_SETSTRETCHBLTMODE, MAX_EMF_CLIP_DEPTH, STRETCH_HALFTONE, encode_emf,
    };
    use curvebook_chart::{FillPaint, PositionedText, RectPt, ScenePrimitive, TextAnchor};
    use curvebook_text::RichText;

    // CB-1787: MAX_EMF_CLIP_DEPTH shares MAX_RASTER_CLIP_DEPTH (256).
    assert_eq!(MAX_EMF_CLIP_DEPTH, crate::MAX_RASTER_CLIP_DEPTH);

    let mut scene = ChartScene::new("emf-p3", "EMF P3", 200.0, 200.0, Some(Rgba8::WHITE));
    // 550 white filler rects outside target region, then shape #551 = dark bar at [50..150, 50..150],
    // then translucent white band over the dark bar (CB-1786).
    for i in 0..550u32 {
        let x = f64::from(i % 40);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x, 0.0, 2.0, 2.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(240, 240, 240))),
            stroke: None,
            clip: None,
        });
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(50.0, 50.0, 100.0, 100.0)),
        fill: Some(FillPaint::solid(Rgba8::BLACK)),
        stroke: None,
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(60.0, 60.0, 80.0, 80.0)),
        fill: Some(FillPaint::solid(Rgba8::rgba(255, 255, 255, 128))),
        stroke: None,
        clip: None,
    });
    // RTL text must mark EMR_EXTTEXTOUTW fOptions with ETO_IGNORELANGUAGE (0x1000) (CB-1782).
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום"),
        anchor_pt: PointPt::new(20.0, 180.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let bytes = encode_emf(&scene).expect("encode emf p3");
    let recs = collect_emf_records(&bytes);

    // CB-1785: EMR_SETSTRETCHBLTMODE = STRETCH_HALFTONE (4).
    let stretch_modes: Vec<u32> = recs
        .iter()
        .filter(|&&(t, _)| t == EMR_SETSTRETCHBLTMODE)
        .map(|&(_, p)| u32::from_le_bytes(p[0..4].try_into().expect("stretch mode")))
        .collect();
    assert_eq!(stretch_modes, vec![STRETCH_HALFTONE]);

    // CB-1783: EMR_SETMITERLIMIT = 4.0f32.
    let miter_limits: Vec<f32> =
        recs.iter().filter(|&&(t, _)| t == EMR_SETMITERLIMIT).map(|&(_, p)| f32::from_le_bytes(p[0..4].try_into().expect("miter limit"))).collect();
    assert_eq!(miter_limits, vec![4.0_f32]);

    // CB-1786: Last created brush must be blended gray (~128), NOT white (255).
    let brush_colors: Vec<u32> = recs
        .iter()
        .filter(|&&(t, _)| t == EMR_CREATEBRUSHINDIRECT)
        .map(|&(_, p)| u32::from_le_bytes(p[8..12].try_into().expect("brush colorref")))
        .collect();
    let last_r = (brush_colors.last().copied().expect("brush") & 0xFF) as u8;
    assert!((120..=136).contains(&last_r), "shape #552 over shape #551 black must blend to ~128 gray, got {last_r}");

    // CB-1782: EMR_EXTTEXTOUTW fOptions (at payload offset 28 + 16 = 44) includes ETO_IGNORELANGUAGE (0x1000).
    let text_foptions: Vec<u32> =
        recs.iter().filter(|&&(t, _)| t == EMR_EXTTEXTOUTW).map(|&(_, p)| u32::from_le_bytes(p[44..48].try_into().expect("fOptions"))).collect();
    assert_eq!(text_foptions.len(), 1);
    assert_eq!(text_foptions[0] & 0x1000, 0x1000, "RTL EMF text must set ETO_IGNORELANGUAGE, got {:#X}", text_foptions[0]);
}
