//! Clean-room ECMA-376 PresentationML (`.pptx`) package writer.

use crate::error::FormatError;

use super::opc::{
    CT_EMF, CT_PNG, CT_SVG, MAX_OOXML_OUTPUT_BYTES, MAX_OOXML_PARTS, OoxmlXmlWriter, OpcPackage, OpcRelationship, REL_IMAGE, REL_OFFICE_DOC,
    build_rels_xml,
};
use super::{OoxmlFigure, OoxmlFigureImage, fit_fill_emu, write_blip_element};

const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";

const CT_PRESENTATION: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const CT_SLIDE_MASTER: &str = "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
const CT_SLIDE_LAYOUT: &str = "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
const CT_SLIDE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const CT_THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const CT_PRES_PROPS: &str = "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml";
const CT_VIEW_PROPS: &str = "application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml";
const CT_TABLE_STYLES: &str = "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";

const REL_SLIDE_MASTER: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster";
const REL_SLIDE_LAYOUT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
const REL_SLIDE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";
const REL_THEME: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
const REL_PRES_PROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
const REL_VIEW_PROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps";
const REL_TABLE_STYLES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles";

const SLIDE_MARGIN_X_EMU: i64 = 457_200; // 0.5 in
const SLIDE_MARGIN_Y_EMU: i64 = 365_760; // 0.4 in
const TITLE_TOP_EMU: i64 = 228_600; // 0.25 in
const TITLE_HEIGHT_EMU: i64 = 548_640; // 0.6 in
const FIGURE_TOP_WITH_TITLE_EMU: i64 = 868_680; // 0.95 in

/// Presentation slide canvas dimensions in English Metric Units (EMU).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PptxSlideSize {
    /// Widescreen 16:9 (`13.333 in × 7.5 in`, `12,192,000 × 6,858,000 EMU`, default).
    #[default]
    Widescreen16x9,
    /// Standard 4:3 (`10 in × 7.5 in`, `9,144,000 × 6,858,000 EMU`).
    Standard4x3,
}

impl PptxSlideSize {
    /// Return `(width_emu, height_emu)` for this slide size.
    #[must_use]
    pub const fn dimensions_emu(self) -> (i64, i64) {
        match self {
            Self::Widescreen16x9 => (12_192_000, 6_858_000),
            Self::Standard4x3 => (9_144_000, 6_858_000),
        }
    }

    const fn sld_sz_type(self) -> Option<&'static str> {
        match self {
            Self::Widescreen16x9 => None,
            Self::Standard4x3 => Some("screen4x3"),
        }
    }
}

/// One slide to emit into a PowerPoint `.pptx` deck.
#[derive(Debug, Clone, PartialEq)]
pub struct PptxSlide {
    /// Optional title placed in a clean text box at the top of the slide.
    pub title: Option<String>,
    /// Pre-rendered figure centered inside the slide's safe margins.
    pub figure: OoxmlFigure,
}

/// Options governing `.pptx` package generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PptxExportOptions {
    /// Slide canvas aspect ratio (`16:9` default or `4:3`).
    pub slide_size: PptxSlideSize,
    /// Optional presentation title written to `docProps/core.xml`.
    pub title: Option<String>,
    /// Creator metadata written to `docProps/core.xml`.
    pub creator: String,
    /// Maximum cumulative uncompressed bytes permitted in the generated package.
    pub max_output_bytes: usize,
}

impl Default for PptxExportOptions {
    fn default() -> Self {
        Self { slide_size: PptxSlideSize::Widescreen16x9, title: None, creator: String::from("CurveBook"), max_output_bytes: MAX_OOXML_OUTPUT_BYTES }
    }
}

struct SlideMediaRefs {
    primary_rid: String,
    svg_rid: Option<String>,
}

struct SlidePlacement {
    x: i64,
    y: i64,
    cx: i64,
    cy: i64,
}

/// Build a deterministic, ECMA-376-compliant `.pptx` byte buffer containing one slide per entry in
/// `slides`.
pub fn export_pptx_bytes(slides: &[PptxSlide], opts: &PptxExportOptions) -> Result<Vec<u8>, FormatError> {
    if slides.is_empty() {
        return Err(FormatError::ExportRefused { reason: String::from("cannot export PowerPoint presentation with zero slides") });
    }

    let mut pkg = OpcPackage::new(MAX_OOXML_PARTS, opts.max_output_bytes)?;
    pkg.add_root_rel(OpcRelationship::new("rId1", REL_OFFICE_DOC, "ppt/presentation.xml"));
    let doc_title = opts.title.as_deref().unwrap_or("CurveBook Presentation");
    pkg.add_doc_props(doc_title, &opts.creator, "CurveBook")?;

    add_shared_presentation_parts(&mut pkg)?;

    let mut pres_rels = vec![
        OpcRelationship::new("rId1", REL_SLIDE_MASTER, "slideMasters/slideMaster1.xml"),
        OpcRelationship::new("rId2", REL_PRES_PROPS, "presProps.xml"),
        OpcRelationship::new("rId3", REL_VIEW_PROPS, "viewProps.xml"),
        OpcRelationship::new("rId4", REL_THEME, "theme/theme1.xml"),
        OpcRelationship::new("rId5", REL_TABLE_STYLES, "tableStyles.xml"),
    ];

    let mut media_counter: usize = 0;
    let mut slide_rel_ids: Vec<(u32, String)> = Vec::with_capacity(slides.len());

    for (idx, slide) in slides.iter().enumerate() {
        let slide_num = idx.saturating_add(1);
        let sld_id = 256u32
            .checked_add(u32::try_from(idx).map_err(|_| FormatError::ExportRefused { reason: String::from("too many slides") })?)
            .ok_or_else(|| FormatError::ExportRefused { reason: String::from("slide ID overflow") })?;
        let pres_rid = format!("rId{}", idx.saturating_add(6));
        pres_rels.push(OpcRelationship::new(&pres_rid, REL_SLIDE, format!("slides/slide{slide_num}.xml")));
        slide_rel_ids.push((sld_id, pres_rid));

        add_single_slide(&mut pkg, slide_num, slide, opts.slide_size, &mut media_counter)?;
    }

    let pres_xml = build_presentation_xml(&slide_rel_ids, opts.slide_size)?;
    pkg.add_part("ppt/presentation.xml", Some(CT_PRESENTATION), pres_xml)?;
    pkg.add_part("ppt/_rels/presentation.xml.rels", None, build_rels_xml(&pres_rels)?)?;

    pkg.finish()
}

fn add_shared_presentation_parts(pkg: &mut OpcPackage) -> Result<(), FormatError> {
    pkg.add_part("ppt/slideMasters/slideMaster1.xml", Some(CT_SLIDE_MASTER), build_slide_master_xml()?)?;
    pkg.add_part(
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        None,
        build_rels_xml(&[
            OpcRelationship::new("rId1", REL_SLIDE_LAYOUT, "../slideLayouts/slideLayout1.xml"),
            OpcRelationship::new("rId2", REL_THEME, "../theme/theme1.xml"),
        ])?,
    )?;

    pkg.add_part("ppt/slideLayouts/slideLayout1.xml", Some(CT_SLIDE_LAYOUT), build_slide_layout_xml()?)?;
    pkg.add_part(
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        None,
        build_rels_xml(&[OpcRelationship::new("rId1", REL_SLIDE_MASTER, "../slideMasters/slideMaster1.xml")])?,
    )?;

    pkg.add_part("ppt/theme/theme1.xml", Some(CT_THEME), build_theme_xml()?)?;
    pkg.add_part("ppt/presProps.xml", Some(CT_PRES_PROPS), build_pres_props_xml()?)?;
    pkg.add_part("ppt/viewProps.xml", Some(CT_VIEW_PROPS), build_view_props_xml()?)?;
    pkg.add_part("ppt/tableStyles.xml", Some(CT_TABLE_STYLES), build_table_styles_xml()?)?;
    Ok(())
}

fn add_single_slide(
    pkg: &mut OpcPackage,
    slide_num: usize,
    slide: &PptxSlide,
    slide_size: PptxSlideSize,
    media_counter: &mut usize,
) -> Result<(), FormatError> {
    let (native_w, native_h) = slide.figure.validate_and_emu()?;
    let mut slide_rels = vec![OpcRelationship::new("rId1", REL_SLIDE_LAYOUT, "../slideLayouts/slideLayout1.xml")];
    let media_refs = register_slide_media(pkg, &slide.figure.image, media_counter, &mut slide_rels)?;

    let clean_title = slide.title.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let placement = compute_figure_placement(slide_size, clean_title.is_some(), native_w, native_h);
    let slide_xml = build_slide_xml(clean_title, &slide.figure.name, slide_size, &placement, &media_refs)?;

    pkg.add_part(format!("ppt/slides/slide{slide_num}.xml"), Some(CT_SLIDE), slide_xml)?;
    pkg.add_part(format!("ppt/slides/_rels/slide{slide_num}.xml.rels"), None, build_rels_xml(&slide_rels)?)?;
    Ok(())
}

fn register_slide_media(
    pkg: &mut OpcPackage,
    image: &OoxmlFigureImage,
    media_counter: &mut usize,
    slide_rels: &mut Vec<OpcRelationship>,
) -> Result<SlideMediaRefs, FormatError> {
    match image {
        OoxmlFigureImage::PngWithSvg { png_bytes, svg_bytes } => {
            pkg.register_default_type("png", CT_PNG);
            pkg.register_default_type("svg", CT_SVG);
            *media_counter = media_counter.saturating_add(1);
            let png_idx = *media_counter;
            let png_name = format!("image{png_idx}.png");
            pkg.add_part(format!("ppt/media/{png_name}"), None, png_bytes.clone())?;
            slide_rels.push(OpcRelationship::new("rId2", REL_IMAGE, format!("../media/{png_name}")));

            *media_counter = media_counter.saturating_add(1);
            let svg_idx = *media_counter;
            let svg_name = format!("image{svg_idx}.svg");
            pkg.add_part(format!("ppt/media/{svg_name}"), None, svg_bytes.clone())?;
            slide_rels.push(OpcRelationship::new("rId3", REL_IMAGE, format!("../media/{svg_name}")));

            Ok(SlideMediaRefs { primary_rid: String::from("rId2"), svg_rid: Some(String::from("rId3")) })
        }
        OoxmlFigureImage::Emf { emf_bytes } => {
            pkg.register_default_type("emf", CT_EMF);
            *media_counter = media_counter.saturating_add(1);
            let emf_name = format!("image{}.emf", *media_counter);
            pkg.add_part(format!("ppt/media/{emf_name}"), None, emf_bytes.clone())?;
            slide_rels.push(OpcRelationship::new("rId2", REL_IMAGE, format!("../media/{emf_name}")));
            Ok(SlideMediaRefs { primary_rid: String::from("rId2"), svg_rid: None })
        }
        OoxmlFigureImage::PngOnly { png_bytes } => {
            pkg.register_default_type("png", CT_PNG);
            *media_counter = media_counter.saturating_add(1);
            let png_name = format!("image{}.png", *media_counter);
            pkg.add_part(format!("ppt/media/{png_name}"), None, png_bytes.clone())?;
            slide_rels.push(OpcRelationship::new("rId2", REL_IMAGE, format!("../media/{png_name}")));
            Ok(SlideMediaRefs { primary_rid: String::from("rId2"), svg_rid: None })
        }
    }
}

fn compute_figure_placement(slide_size: PptxSlideSize, has_title: bool, native_w: i64, native_h: i64) -> SlidePlacement {
    let (slide_w, slide_h) = slide_size.dimensions_emu();
    let box_x = SLIDE_MARGIN_X_EMU;
    let box_w = (slide_w - 2 * SLIDE_MARGIN_X_EMU).max(1);
    let box_y = if has_title { FIGURE_TOP_WITH_TITLE_EMU } else { SLIDE_MARGIN_Y_EMU };
    let box_h = (slide_h - box_y - SLIDE_MARGIN_Y_EMU).max(1);
    let (cx, cy) = fit_fill_emu(native_w, native_h, box_w, box_h);
    let x = box_x + (box_w - cx) / 2;
    let y = box_y + (box_h - cy) / 2;
    SlidePlacement { x, y, cx, cy }
}

fn build_presentation_xml(slide_rel_ids: &[(u32, String)], slide_size: PptxSlideSize) -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("p:presentation", &[("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P)])?;
    w.start("p:sldMasterIdLst", &[])?;
    w.empty("p:sldMasterId", &[("id", "2147483648"), ("r:id", "rId1")])?;
    w.end("p:sldMasterIdLst")?;

    w.start("p:sldIdLst", &[])?;
    for (sld_id, rid) in slide_rel_ids {
        let id_str = sld_id.to_string();
        w.empty("p:sldId", &[("id", &id_str), ("r:id", rid)])?;
    }
    w.end("p:sldIdLst")?;

    let (cx, cy) = slide_size.dimensions_emu();
    let cx_s = cx.to_string();
    let cy_s = cy.to_string();
    if let Some(sz_type) = slide_size.sld_sz_type() {
        w.empty("p:sldSz", &[("cx", &cx_s), ("cy", &cy_s), ("type", sz_type)])?;
    } else {
        w.empty("p:sldSz", &[("cx", &cx_s), ("cy", &cy_s)])?;
    }
    w.empty("p:notesSz", &[("cx", "6858000"), ("cy", "9144000")])?;
    w.start("p:defaultTextStyle", &[])?;
    w.empty("a:defPPr", &[])?;
    w.end("p:defaultTextStyle")?;
    w.end("p:presentation")?;
    Ok(w.into_bytes())
}

fn build_slide_xml(
    title: Option<&str>,
    figure_name: &str,
    slide_size: PptxSlideSize,
    placement: &SlidePlacement,
    media: &SlideMediaRefs,
) -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("p:sld", &[("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P)])?;
    w.start("p:cSld", &[])?;
    w.start("p:spTree", &[])?;

    write_group_shape_header(&mut w)?;

    let mut next_shape_id: u32 = 2;
    if let Some(title_text) = title {
        write_title_shape(&mut w, next_shape_id, title_text, slide_size)?;
        next_shape_id = next_shape_id.saturating_add(1);
    }

    write_picture_shape(&mut w, next_shape_id, figure_name, placement, media)?;

    w.end("p:spTree")?;
    w.end("p:cSld")?;
    w.start("p:clrMapOvr", &[])?;
    w.empty("a:masterClrMapping", &[])?;
    w.end("p:clrMapOvr")?;
    w.end("p:sld")?;
    Ok(w.into_bytes())
}

fn write_group_shape_header(w: &mut OoxmlXmlWriter) -> Result<(), FormatError> {
    w.start("p:nvGrpSpPr", &[])?;
    w.empty("p:cNvPr", &[("id", "1"), ("name", "")])?;
    w.empty("p:cNvGrpSpPr", &[])?;
    w.empty("p:nvPr", &[])?;
    w.end("p:nvGrpSpPr")?;
    w.start("p:grpSpPr", &[])?;
    w.start("a:xfrm", &[])?;
    w.empty("a:off", &[("x", "0"), ("y", "0")])?;
    w.empty("a:ext", &[("cx", "0"), ("cy", "0")])?;
    w.empty("a:chOff", &[("x", "0"), ("y", "0")])?;
    w.empty("a:chExt", &[("cx", "0"), ("cy", "0")])?;
    w.end("a:xfrm")?;
    w.end("p:grpSpPr")
}

fn write_title_shape(w: &mut OoxmlXmlWriter, shape_id: u32, title_text: &str, slide_size: PptxSlideSize) -> Result<(), FormatError> {
    let (slide_w, _) = slide_size.dimensions_emu();
    let id_s = shape_id.to_string();
    let x_s = SLIDE_MARGIN_X_EMU.to_string();
    let y_s = TITLE_TOP_EMU.to_string();
    let cx_s = (slide_w - 2 * SLIDE_MARGIN_X_EMU).max(1).to_string();
    let cy_s = TITLE_HEIGHT_EMU.to_string();

    w.start("p:sp", &[])?;
    w.start("p:nvSpPr", &[])?;
    w.empty("p:cNvPr", &[("id", &id_s), ("name", "Title")])?;
    w.empty("p:cNvSpPr", &[("txBox", "1")])?;
    w.empty("p:nvPr", &[])?;
    w.end("p:nvSpPr")?;

    w.start("p:spPr", &[])?;
    w.start("a:xfrm", &[])?;
    w.empty("a:off", &[("x", &x_s), ("y", &y_s)])?;
    w.empty("a:ext", &[("cx", &cx_s), ("cy", &cy_s)])?;
    w.end("a:xfrm")?;
    w.start("a:prstGeom", &[("prst", "rect")])?;
    w.empty("a:avLst", &[])?;
    w.end("a:prstGeom")?;
    w.empty("a:noFill", &[])?;
    w.end("p:spPr")?;

    w.start("p:txBody", &[])?;
    w.empty("a:bodyPr", &[("wrap", "square"), ("lIns", "0"), ("tIns", "0"), ("rIns", "0"), ("bIns", "0"), ("anchor", "ctr")])?;
    w.empty("a:lstStyle", &[])?;
    w.start("a:p", &[])?;
    w.empty("a:pPr", &[("algn", "l")])?;
    w.start("a:r", &[])?;
    w.start("a:rPr", &[("lang", "en-US"), ("sz", "2000"), ("b", "1")])?;
    w.start("a:solidFill", &[])?;
    w.empty("a:schemeClr", &[("val", "tx1")])?;
    w.end("a:solidFill")?;
    w.end("a:rPr")?;
    w.text_elem("a:t", &[], title_text)?;
    w.end("a:r")?;
    w.end("a:p")?;
    w.end("p:txBody")?;
    w.end("p:sp")
}

fn write_picture_shape(
    w: &mut OoxmlXmlWriter,
    shape_id: u32,
    figure_name: &str,
    placement: &SlidePlacement,
    media: &SlideMediaRefs,
) -> Result<(), FormatError> {
    let id_s = shape_id.to_string();
    let display_name = if figure_name.trim().is_empty() { "Figure" } else { figure_name };
    let x_s = placement.x.to_string();
    let y_s = placement.y.to_string();
    let cx_s = placement.cx.to_string();
    let cy_s = placement.cy.to_string();

    w.start("p:pic", &[])?;
    w.start("p:nvPicPr", &[])?;
    w.empty("p:cNvPr", &[("id", &id_s), ("name", display_name), ("descr", display_name)])?;
    w.start("p:cNvPicPr", &[])?;
    w.empty("a:picLocks", &[("noChangeAspect", "1")])?;
    w.end("p:cNvPicPr")?;
    w.empty("p:nvPr", &[])?;
    w.end("p:nvPicPr")?;

    w.start("p:blipFill", &[])?;
    write_blip_element(w, &media.primary_rid, media.svg_rid.as_deref())?;
    w.start("a:stretch", &[])?;
    w.empty("a:fillRect", &[])?;
    w.end("a:stretch")?;
    w.end("p:blipFill")?;

    w.start("p:spPr", &[])?;
    w.start("a:xfrm", &[])?;
    w.empty("a:off", &[("x", &x_s), ("y", &y_s)])?;
    w.empty("a:ext", &[("cx", &cx_s), ("cy", &cy_s)])?;
    w.end("a:xfrm")?;
    w.start("a:prstGeom", &[("prst", "rect")])?;
    w.empty("a:avLst", &[])?;
    w.end("a:prstGeom")?;
    w.end("p:spPr")?;
    w.end("p:pic")
}

fn build_slide_master_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("p:sldMaster", &[("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P)])?;
    w.start("p:cSld", &[])?;
    w.start("p:bg", &[])?;
    w.start("p:bgRef", &[("idx", "1001")])?;
    w.empty("a:schemeClr", &[("val", "bg1")])?;
    w.end("p:bgRef")?;
    w.end("p:bg")?;
    w.start("p:spTree", &[])?;
    write_group_shape_header(&mut w)?;
    w.end("p:spTree")?;
    w.end("p:cSld")?;
    w.empty(
        "p:clrMap",
        &[
            ("bg1", "lt1"),
            ("tx1", "dk1"),
            ("bg2", "lt2"),
            ("tx2", "dk2"),
            ("accent1", "accent1"),
            ("accent2", "accent2"),
            ("accent3", "accent3"),
            ("accent4", "accent4"),
            ("accent5", "accent5"),
            ("accent6", "accent6"),
            ("hlink", "hlink"),
            ("folHlink", "folHlink"),
        ],
    )?;
    w.start("p:sldLayoutIdLst", &[])?;
    w.empty("p:sldLayoutId", &[("id", "2147483649"), ("r:id", "rId1")])?;
    w.end("p:sldLayoutIdLst")?;
    w.start("p:txStyles", &[])?;
    w.empty("p:titleStyle", &[])?;
    w.empty("p:bodyStyle", &[])?;
    w.empty("p:otherStyle", &[])?;
    w.end("p:txStyles")?;
    w.end("p:sldMaster")?;
    Ok(w.into_bytes())
}

fn build_slide_layout_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("p:sldLayout", &[("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P), ("type", "blank"), ("preserve", "1")])?;
    w.start("p:cSld", &[("name", "Blank")])?;
    w.start("p:spTree", &[])?;
    write_group_shape_header(&mut w)?;
    w.end("p:spTree")?;
    w.end("p:cSld")?;
    w.start("p:clrMapOvr", &[])?;
    w.empty("a:masterClrMapping", &[])?;
    w.end("p:clrMapOvr")?;
    w.end("p:sldLayout")?;
    Ok(w.into_bytes())
}

fn build_theme_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("a:theme", &[("xmlns:a", NS_A), ("name", "CurveBook Theme")])?;
    w.start("a:themeElements", &[])?;
    write_theme_color_scheme(&mut w)?;
    write_theme_font_scheme(&mut w)?;
    write_theme_format_scheme(&mut w)?;
    w.end("a:themeElements")?;
    w.empty("a:objectDefaults", &[])?;
    w.empty("a:extraClrSchemeLst", &[])?;
    w.end("a:theme")?;
    Ok(w.into_bytes())
}

fn write_theme_color_scheme(w: &mut OoxmlXmlWriter) -> Result<(), FormatError> {
    w.start("a:clrScheme", &[("name", "CurveBook")])?;
    write_sys_clr(w, "a:dk1", "windowText", "000000")?;
    write_sys_clr(w, "a:lt1", "window", "FFFFFF")?;
    write_srgb_clr(w, "a:dk2", "1F2937")?;
    write_srgb_clr(w, "a:lt2", "F3F4F6")?;
    write_srgb_clr(w, "a:accent1", "2563EB")?;
    write_srgb_clr(w, "a:accent2", "DC2626")?;
    write_srgb_clr(w, "a:accent3", "059669")?;
    write_srgb_clr(w, "a:accent4", "7C3AED")?;
    write_srgb_clr(w, "a:accent5", "D97706")?;
    write_srgb_clr(w, "a:accent6", "0891B2")?;
    write_srgb_clr(w, "a:hlink", "1D4ED8")?;
    write_srgb_clr(w, "a:folHlink", "6D28D9")?;
    w.end("a:clrScheme")
}

fn write_sys_clr(w: &mut OoxmlXmlWriter, tag: &str, val: &str, last_clr: &str) -> Result<(), FormatError> {
    w.start(tag, &[])?;
    w.empty("a:sysClr", &[("val", val), ("lastClr", last_clr)])?;
    w.end(tag)
}

fn write_srgb_clr(w: &mut OoxmlXmlWriter, tag: &str, hex: &str) -> Result<(), FormatError> {
    w.start(tag, &[])?;
    w.empty("a:srgbClr", &[("val", hex)])?;
    w.end(tag)
}

fn write_theme_font_scheme(w: &mut OoxmlXmlWriter) -> Result<(), FormatError> {
    w.start("a:fontScheme", &[("name", "CurveBook")])?;
    w.start("a:majorFont", &[])?;
    w.empty("a:latin", &[("typeface", "Calibri")])?;
    w.empty("a:ea", &[("typeface", "")])?;
    w.empty("a:cs", &[("typeface", "")])?;
    w.end("a:majorFont")?;
    w.start("a:minorFont", &[])?;
    w.empty("a:latin", &[("typeface", "Calibri")])?;
    w.empty("a:ea", &[("typeface", "")])?;
    w.empty("a:cs", &[("typeface", "")])?;
    w.end("a:minorFont")?;
    w.end("a:fontScheme")
}

fn write_theme_format_scheme(w: &mut OoxmlXmlWriter) -> Result<(), FormatError> {
    w.start("a:fmtScheme", &[("name", "CurveBook")])?;

    w.start("a:fillStyleLst", &[])?;
    for _ in 0..3 {
        w.start("a:solidFill", &[])?;
        w.empty("a:schemeClr", &[("val", "phClr")])?;
        w.end("a:solidFill")?;
    }
    w.end("a:fillStyleLst")?;

    w.start("a:lnStyleLst", &[])?;
    for width in ["6350", "12700", "19050"] {
        w.start("a:ln", &[("w", width), ("cap", "flat"), ("cmpd", "sng"), ("algn", "ctr")])?;
        w.start("a:solidFill", &[])?;
        w.empty("a:schemeClr", &[("val", "phClr")])?;
        w.end("a:solidFill")?;
        w.empty("a:prstDash", &[("val", "solid")])?;
        w.end("a:ln")?;
    }
    w.end("a:lnStyleLst")?;

    w.start("a:effectStyleLst", &[])?;
    for _ in 0..3 {
        w.start("a:effectStyle", &[])?;
        w.empty("a:effectLst", &[])?;
        w.end("a:effectStyle")?;
    }
    w.end("a:effectStyleLst")?;

    w.start("a:bgFillStyleLst", &[])?;
    for _ in 0..3 {
        w.start("a:solidFill", &[])?;
        w.empty("a:schemeClr", &[("val", "phClr")])?;
        w.end("a:solidFill")?;
    }
    w.end("a:bgFillStyleLst")?;

    w.end("a:fmtScheme")
}

fn build_pres_props_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.empty("p:presentationPr", &[("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P)])?;
    Ok(w.into_bytes())
}

fn build_view_props_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("p:viewPr", &[("xmlns:a", NS_A), ("xmlns:r", NS_R), ("xmlns:p", NS_P)])?;
    w.start("p:normalViewPr", &[])?;
    w.empty("p:restoredLeft", &[("sz", "15620")])?;
    w.empty("p:restoredTop", &[("sz", "94660")])?;
    w.end("p:normalViewPr")?;
    w.start("p:slideViewPr", &[])?;
    w.start("p:cSldViewPr", &[])?;
    w.start("p:cViewPr", &[])?;
    w.start("p:scale", &[])?;
    w.empty("a:sx", &[("n", "100"), ("d", "100")])?;
    w.empty("a:sy", &[("n", "100"), ("d", "100")])?;
    w.end("p:scale")?;
    w.empty("p:origin", &[("x", "0"), ("y", "0")])?;
    w.end("p:cViewPr")?;
    w.end("p:cSldViewPr")?;
    w.end("p:slideViewPr")?;
    w.end("p:viewPr")?;
    Ok(w.into_bytes())
}

fn build_table_styles_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.empty("a:tblStyleLst", &[("xmlns:a", NS_A), ("def", "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}")])?;
    Ok(w.into_bytes())
}
