//! Clean-room ECMA-376 Office Open XML (`.pptx` and `.docx`) package writers.
//!
//! Layer L3 container module: accepts pre-rendered figure bytes (PNG+SVG, EMF, or PNG) and
//! structured document items from callers without depending on sibling rendering crates.

pub mod docx;
pub mod opc;
pub mod pptx;

use curvebook_format_core::error::FormatError;

pub use docx::{DocxDocumentInput, DocxExportOptions, DocxItem, DocxTable, DocxTextRun, export_docx_bytes};
pub use opc::{MAX_OOXML_MEDIA_BYTES, MAX_OOXML_OUTPUT_BYTES, MAX_OOXML_PARTS};
pub use pptx::{PptxExportOptions, PptxSlide, PptxSlideSize, export_pptx_bytes};

/// English Metric Units (EMU) per PostScript point (`1 pt = 1/72 in = 12,700 EMU`).
pub const EMU_PER_POINT: f64 = 12_700.0;

/// English Metric Units (EMU) per inch (`914,400 EMU`).
pub const EMU_PER_INCH: i64 = 914_400;

/// Maximum coordinate magnitude permitted for figure dimensions (100 inches in EMU).
const MAX_FIGURE_DIM_EMU: i64 = 100 * EMU_PER_INCH;

/// DrawingML extension URI for embedded SVG vector blips (`asvg:svgBlip`).
pub(crate) const SVG_BLIP_EXT_URI: &str = "{96DAC541-7B7A-43D3-8B79-37D633B846F1}";

/// XML namespace for DrawingML (`a:`).
pub(crate) const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// XML namespace for Office Open XML relationships (`r:`).
pub(crate) const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// XML namespace for `asvg:svgBlip` vector extensions inside `<a:blip>`.
pub(crate) const NS_ASVG: &str = "http://schemas.microsoft.com/office/drawing/2016/SVG/main";

/// Vector/raster image encoding mode for figures embedded in `.pptx` and `.docx` packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OoxmlVectorFormat {
    /// High-DPI PNG primary blip paired with an `asvg:svgBlip` vector extension (default).
    #[default]
    PngWithSvg,
    /// Legacy Windows Enhanced Metafile (`.emf`) primary blip.
    Emf,
    /// Raster PNG-only primary blip without a vector extension.
    PngOnly,
}

/// Pre-rendered figure image bytes embedded in an OOXML slide or document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OoxmlFigureImage {
    /// Primary PNG fallback paired with an `asvg:svgBlip` vector SVG payload.
    PngWithSvg { png_bytes: Vec<u8>, svg_bytes: Vec<u8> },
    /// Legacy Enhanced Metafile (`.emf`) vector payload.
    Emf { emf_bytes: Vec<u8> },
    /// Raster PNG-only payload.
    PngOnly { png_bytes: Vec<u8> },
}

impl OoxmlFigureImage {
    /// Validate that every image payload is non-empty and within `MAX_OOXML_MEDIA_BYTES`.
    pub(crate) fn validate(&self, figure_name: &str) -> Result<(), FormatError> {
        match self {
            Self::PngWithSvg { png_bytes, svg_bytes } => {
                validate_media_slice("PNG", png_bytes, figure_name)?;
                validate_media_slice("SVG", svg_bytes, figure_name)?;
            }
            Self::Emf { emf_bytes } => {
                validate_media_slice("EMF", emf_bytes, figure_name)?;
            }
            Self::PngOnly { png_bytes } => {
                validate_media_slice("PNG", png_bytes, figure_name)?;
            }
        }
        Ok(())
    }
}

fn validate_media_slice(kind: &str, bytes: &[u8], figure_name: &str) -> Result<(), FormatError> {
    if bytes.is_empty() {
        return Err(FormatError::ExportRefused { reason: format!("figure `{figure_name}` has empty {kind} payload") });
    }
    if bytes.len() > MAX_OOXML_MEDIA_BYTES {
        return Err(FormatError::ExportRefused {
            reason: format!("figure `{figure_name}` {kind} payload ({} bytes) exceeds limit of {MAX_OOXML_MEDIA_BYTES} bytes", bytes.len()),
        });
    }
    Ok(())
}

/// Pre-rendered figure with physical dimensions in PostScript points.
#[derive(Debug, Clone, PartialEq)]
pub struct OoxmlFigure {
    /// Human-readable figure name (used for `cNvPr` / `wp:docPr` names).
    pub name: String,
    /// Meaningful non-visual description written to `descr` attributes (`R38.14`, `03a`).
    /// Falls back to `name` only when absent or blank.
    pub description: Option<String>,
    /// Native figure width in PostScript points (must be finite and `> 0`).
    pub width_pt: f64,
    /// Native figure height in PostScript points (must be finite and `> 0`).
    pub height_pt: f64,
    /// Pre-rendered image payload.
    pub image: OoxmlFigureImage,
}

impl OoxmlFigure {
    /// Validate dimensions and image bytes, returning native `(width_emu, height_emu)`.
    pub(crate) fn validate_and_emu(&self) -> Result<(i64, i64), FormatError> {
        let w = pt_to_emu(self.width_pt, "width_pt", &self.name)?;
        let h = pt_to_emu(self.height_pt, "height_pt", &self.name)?;
        self.image.validate(&self.name)?;
        Ok((w, h))
    }
}

/// Convert a positive finite PostScript-point dimension into English Metric Units (EMU).
pub(crate) fn pt_to_emu(pt: f64, field: &str, context: &str) -> Result<i64, FormatError> {
    if !pt.is_finite() {
        return Err(FormatError::NonFiniteFloat { location: format!("OOXML figure `{context}` {field}") });
    }
    if pt <= 0.0 {
        return Err(FormatError::ExportRefused { reason: format!("OOXML figure `{context}` {field} must be positive (got {pt})") });
    }
    let scaled = (pt * EMU_PER_POINT).round();
    if !scaled.is_finite() || scaled < 1.0 || scaled > MAX_FIGURE_DIM_EMU as f64 {
        return Err(FormatError::ExportRefused { reason: format!("OOXML figure `{context}` {field} ({pt} pt) is out of supported EMU bounds") });
    }
    #[allow(clippy::cast_possible_truncation)]
    Ok(scaled as i64)
}

/// Uniformly scale `(src_w, src_h)` to fill `(box_w, box_h)` while preserving aspect ratio.
#[must_use]
pub(crate) fn fit_fill_emu(src_w: i64, src_h: i64, box_w: i64, box_h: i64) -> (i64, i64) {
    let scale_w = box_w as f64 / src_w as f64;
    let scale_h = box_h as f64 / src_h as f64;
    let scale = scale_w.min(scale_h);
    #[allow(clippy::cast_possible_truncation)]
    let out_w = ((src_w as f64 * scale).round() as i64).min(box_w).max(1);
    #[allow(clippy::cast_possible_truncation)]
    let out_h = ((src_h as f64 * scale).round() as i64).min(box_h).max(1);
    (out_w, out_h)
}

/// Uniformly scale `(src_w, src_h)` down to fit `(max_w, max_h)` without upscaling.
#[must_use]
pub(crate) fn fit_clamp_emu(src_w: i64, src_h: i64, max_w: i64, max_h: i64) -> (i64, i64) {
    let scale_w = max_w as f64 / src_w as f64;
    let scale_h = max_h as f64 / src_h as f64;
    let scale = scale_w.min(scale_h).min(1.0);
    #[allow(clippy::cast_possible_truncation)]
    let out_w = ((src_w as f64 * scale).round() as i64).min(max_w).max(1);
    #[allow(clippy::cast_possible_truncation)]
    let out_h = ((src_h as f64 * scale).round() as i64).min(max_h).max(1);
    (out_w, out_h)
}

/// Write an `<a:blip>` element (with optional `asvg:svgBlip` extension) inside `<p:blipFill>` or
/// `<pic:blipFill>`.
pub(crate) fn write_blip_element(w: &mut opc::OoxmlXmlWriter, primary_rid: &str, svg_rid: Option<&str>) -> Result<(), FormatError> {
    if let Some(svg_id) = svg_rid {
        w.start("a:blip", &[("r:embed", primary_rid)])?;
        w.start("a:extLst", &[])?;
        w.start("a:ext", &[("uri", SVG_BLIP_EXT_URI)])?;
        w.empty("asvg:svgBlip", &[("xmlns:asvg", NS_ASVG), ("r:embed", svg_id)])?;
        w.end("a:ext")?;
        w.end("a:extLst")?;
        w.end("a:blip")
    } else {
        w.empty("a:blip", &[("r:embed", primary_rid)])
    }
}
