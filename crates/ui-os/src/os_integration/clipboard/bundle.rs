use curvebook_chart::{ChartScene, ScenePrimitive};
use curvebook_doc::{DataSheet, SheetCellRange, SheetId};
use curvebook_engine::Session;
use curvebook_format::{CsvOptions, export_datasheet_to_csv, format_cell_grid_delimited};
use curvebook_pdf::{PdfExportOptions, render_pdf_with_typography};
use curvebook_render::{
    RenderOptions, RenderTargetSpec, TiffCompression, encode_emf_with_typography, encode_png, encode_tiff, render_scene_with_options_and_typography,
};
use curvebook_svg::{SvgExportOptions, render_svg_with_typography};
use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource};
use serde::{Deserialize, Serialize};

const MIN_DPI: u16 = 72;
const MAX_DPI: u16 = 1200;

/// Default raster DPI used when copying a graph or layout figure to the system clipboard (`R10.42`).
pub const FIGURE_CLIPBOARD_DPI: u16 = 300;

/// Multi-flavor publication clipboard payload (`PDF`, `TIFF`, `SVG`, `HTML`, high-DPI `PNG`, and `EMF`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipboardBundle {
    pub pdf_bytes: Vec<u8>,
    pub svg: String,
    pub html: String,
    pub png_bytes: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiff_bytes: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emf_bytes: Option<Vec<u8>>,
    pub width_pt: f64,
    pub height_pt: f64,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    /// Fidelity warnings collected during compilation and clipboard encoding (scene warnings, font fallbacks, EMF flattening, DPI capping).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Flavor selection for [`ClipboardBundle::from_scene_with_flavors`] and
/// [`ClipboardBundle::from_sheet_with_flavors`] (`CB-472`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardFlavors {
    pub pdf: bool,
    pub svg: bool,
    pub html: bool,
    pub png: bool,
    pub tiff: bool,
    pub emf: bool,
}

impl ClipboardFlavors {
    /// Encode every clipboard flavor (`PDF`, `SVG`, `HTML`, `PNG`, `TIFF`, `EMF`).
    #[must_use]
    pub const fn all() -> Self {
        Self { pdf: true, svg: true, html: true, png: true, tiff: true, emf: true }
    }

    /// Platform-native flavor set matching what the host OS clipboard adapter actually consumes:
    /// - **macOS:** `PDF`, `SVG`, `HTML`, `PNG`, `TIFF` (skips `EMF`).
    /// - **Windows:** `SVG`, `HTML`, `PNG`, `EMF` (skips `PDF`, `TIFF`).
    /// - **Linux / other Unix:** `PNG` (single-selection `wl-copy`/`xclip` adapter returns on the
    ///   first submitted flavor, so encoding `PDF`/`SVG` would always be discarded).
    #[must_use]
    pub const fn platform_default() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self { pdf: true, svg: true, html: true, png: true, tiff: true, emf: false }
        }
        #[cfg(target_os = "windows")]
        {
            Self { pdf: false, svg: true, html: true, png: true, tiff: false, emf: true }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Self { pdf: false, svg: false, html: false, png: true, tiff: false, emf: false }
        }
    }
}

impl ClipboardBundle {
    /// Build a multi-flavor clipboard payload (`PDF`, `TIFF`, `SVG`, `HTML`, `PNG`, `EMF`) from a compiled [`ChartScene`].
    ///
    /// # Errors
    /// Returns an error if `dpi` is outside `72..=1200`, scene bounds are invalid, or any vector/raster encoder fails.
    pub fn from_scene(scene: &ChartScene, dpi: u16) -> Result<Self, String> {
        Self::from_scene_with_flavors(scene, dpi, ClipboardFlavors::all())
    }

    /// Build a clipboard payload from a compiled [`ChartScene`] encoding only the requested
    /// [`ClipboardFlavors`] (`CB-472`).
    ///
    /// # Errors
    /// Returns an error if `dpi` is outside `72..=1200`, scene bounds are invalid, or any requested
    /// vector/raster encoder fails.
    pub fn from_scene_with_flavors(scene: &ChartScene, dpi: u16, flavors: ClipboardFlavors) -> Result<Self, String> {
        if !(MIN_DPI..=MAX_DPI).contains(&dpi) {
            return Err(format!("clipboard DPI {dpi} out of supported range {MIN_DPI}..={MAX_DPI}"));
        }
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(String::from("scene dimensions must be finite and positive"));
        }

        let target = RenderTargetSpec::from_scene_capped(scene, None, None, dpi);
        let width_px = target.width_px;
        let height_px = target.height_px;
        let effective_dpi = target.dpi;
        let typography = ExportTypography::global_default();
        let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
        let mut warnings: Vec<String> = scene.warnings.iter().map(|w| format!("{}: {}", w.code, w.message)).collect();

        if effective_dpi < dpi {
            warnings.push(format!(
                "clipboard_dpi_capped: requested {dpi} DPI was capped to {effective_dpi} DPI ({width_px}x{height_px} px) to stay within raster limits"
            ));
        }

        let pdf_bytes = if flavors.pdf {
            let pdf_opts = PdfExportOptions { title: Some(scene.title.clone()), ..PdfExportOptions::default() };
            render_pdf_with_typography(scene, &pdf_opts, typography, Some(&mut fallbacks))
                .map_err(|err| format!("clipboard PDF encode failed: {err}"))?
        } else {
            Vec::new()
        };
        let svg = if flavors.svg {
            render_svg_with_typography(scene, &SvgExportOptions::default(), typography, Some(&mut fallbacks))
                .map_err(|err| format!("clipboard SVG encode failed: {err}"))?
        } else {
            String::new()
        };
        let need_raster = flavors.png || flavors.tiff || flavors.html;
        let raster = if need_raster {
            Some(
                render_scene_with_options_and_typography(
                    scene,
                    target,
                    RenderOptions { precise: true, supersample: true, ..RenderOptions::default() },
                    typography,
                    Some(&mut fallbacks),
                )
                .map_err(|err| format!("clipboard raster render failed: {err}"))?,
            )
        } else {
            None
        };
        let raw_png_bytes = if flavors.png || flavors.html {
            let r = raster.as_ref().ok_or_else(|| String::from("clipboard raster missing"))?;
            encode_png(r).map_err(|err| format!("clipboard PNG encode failed: {err}"))?
        } else {
            Vec::new()
        };
        let tiff_bytes = if flavors.tiff {
            let r = raster.as_ref().ok_or_else(|| String::from("clipboard raster missing"))?;
            Some(encode_tiff(r, TiffCompression::Deflate).map_err(|err| format!("clipboard TIFF encode failed: {err}"))?)
        } else {
            None
        };
        let html = if flavors.html {
            if !raw_png_bytes.is_empty() {
                build_html_clipboard_wrapper(&scene.title, &raw_png_bytes, "", scene.width_pt, scene.height_pt)
            } else if flavors.svg {
                build_html_clipboard_wrapper(&scene.title, &raw_png_bytes, &svg, scene.width_pt, scene.height_pt)
            } else {
                let svg_for_html = render_svg_with_typography(scene, &SvgExportOptions::default(), typography, Some(&mut fallbacks))
                    .map_err(|err| format!("clipboard SVG encode failed: {err}"))?;
                build_html_clipboard_wrapper(&scene.title, &raw_png_bytes, &svg_for_html, scene.width_pt, scene.height_pt)
            }
        } else {
            String::new()
        };
        let png_bytes = if flavors.png { raw_png_bytes } else { Vec::new() };
        let emf_bytes = if flavors.emf {
            let has_translucent = scene.primitives.iter().any(|p| match p {
                ScenePrimitive::Path { fill, stroke, .. } => {
                    fill.as_ref().is_some_and(|f| f.color.a > 0 && f.color.a < 255)
                        || stroke.as_ref().is_some_and(|s| s.color.a > 0 && s.color.a < 255)
                }
                ScenePrimitive::Text(t) => t.color.a > 0 && t.color.a < 255,
                _ => false,
            });
            if has_translucent {
                warnings
                    .push(String::from("emf_translucent_fill_flattened: EMF vector clipboard flavor flattens translucent fills, strokes, and text"));
            }
            Some(encode_emf_with_typography(scene, typography, Some(&mut fallbacks)).map_err(|err| format!("clipboard EMF encode failed: {err}"))?)
        } else {
            None
        };

        for ev in &fallbacks {
            let entry = match &ev.source {
                FontFallbackSource::MissingExportFont => {
                    format!("missing_export_font: no bundled export font available for {} character(s)", ev.char_count)
                }
                FontFallbackSource::RuntimeFontsDir { face_name } => {
                    format!("font_fallback_runtime_dir: fell back to runtime font '{face_name}' for {} character(s)", ev.char_count)
                }
                FontFallbackSource::HostSystemFont { face_name } => {
                    format!("font_fallback_host_system: fell back to host system font '{face_name}' for {} character(s)", ev.char_count)
                }
                FontFallbackSource::CleanroomStrokeOutline => {
                    format!("font_fallback_cleanroom_outline: fell back to cleanroom stroke outlines for {} character(s)", ev.char_count)
                }
                FontFallbackSource::RejectedEmbeddedFont => {
                    String::from("rejected_embedded_font: embedded font could not be read; clipboard export used fallback fonts")
                }
            };
            if !warnings.contains(&entry) {
                warnings.push(entry);
            }
        }

        Ok(Self {
            pdf_bytes,
            svg,
            html,
            png_bytes,
            tiff_bytes,
            emf_bytes,
            width_pt: scene.width_pt,
            height_pt: scene.height_pt,
            width_px,
            height_px,
            dpi: effective_dpi,
            warnings,
        })
    }

    /// Build a clipboard payload from a compiled [`ChartScene`] using [`ClipboardFlavors::platform_default`].
    ///
    /// # Errors
    /// Returns an error if `dpi` is outside `72..=1200`, scene bounds are invalid, or any requested
    /// vector/raster encoder fails.
    pub fn from_scene_for_platform(scene: &ChartScene, dpi: u16) -> Result<Self, String> {
        Self::from_scene_with_flavors(scene, dpi, ClipboardFlavors::platform_default())
    }

    /// Compile `sheet_id` from `session` and build its multi-flavor [`ClipboardBundle`].
    ///
    /// # Errors
    /// Returns an error if compiling `sheet_id` or rendering any clipboard flavor fails.
    pub fn from_sheet(session: &Session, sheet_id: &SheetId, dpi: u16) -> Result<Self, String> {
        Self::from_sheet_with_flavors(session, sheet_id, dpi, ClipboardFlavors::all())
    }

    /// Compile `sheet_id` from `session` and build a [`ClipboardBundle`] encoding only `flavors` (`CB-472`).
    ///
    /// # Errors
    /// Returns an error if compiling `sheet_id` or rendering any requested clipboard flavor fails.
    pub fn from_sheet_with_flavors(session: &Session, sheet_id: &SheetId, dpi: u16, flavors: ClipboardFlavors) -> Result<Self, String> {
        let scene = session.render_sheet_scene(sheet_id).map_err(|err| err.to_string())?;
        Self::from_scene_with_flavors(&scene, dpi, flavors)
    }

    /// Compile `sheet_id` from `session` and build a [`ClipboardBundle`] using
    /// [`ClipboardFlavors::platform_default`].
    ///
    /// # Errors
    /// Returns an error if compiling `sheet_id` or rendering any requested clipboard flavor fails.
    pub fn from_sheet_for_platform(session: &Session, sheet_id: &SheetId, dpi: u16) -> Result<Self, String> {
        Self::from_sheet_with_flavors(session, sheet_id, dpi, ClipboardFlavors::platform_default())
    }

    /// Format an entire [`DataSheet`] as a tab-delimited TSV payload preserving `*` exclusions.
    ///
    /// # Errors
    /// Returns an error if TSV formatting fails.
    pub fn tsv_from_datasheet(sheet: &DataSheet, decimal_separator: char) -> Result<String, String> {
        let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
        export_datasheet_to_csv(sheet, &opts).map_err(|err| err.to_string())
    }

    /// Format a rectangular [`SheetCellRange`] of `sheet` as TSV text preserving `*` exclusions,
    /// ambiguous active text, and locale decimals.
    #[must_use]
    pub fn tsv_from_datasheet_range(sheet: &DataSheet, range: SheetCellRange, decimal_separator: char) -> String {
        let grid = sheet.extract_cell_grid(range);
        if grid.is_empty() {
            return String::new();
        }
        let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
        format_cell_grid_delimited(&grid, &opts, false)
    }

    /// Names of non-empty clipboard flavors encoded inside this bundle.
    #[must_use]
    pub fn available_flavors(&self) -> Vec<&'static str> {
        let mut flavors = Vec::with_capacity(6);
        if !self.pdf_bytes.is_empty() {
            flavors.push("pdf");
        }
        if !self.svg.is_empty() {
            flavors.push("svg");
        }
        if !self.html.is_empty() {
            flavors.push("html");
        }
        if !self.png_bytes.is_empty() {
            flavors.push("png");
        }
        if self.tiff_bytes.as_ref().is_some_and(|bytes| !bytes.is_empty()) {
            flavors.push("tiff");
        }
        if self.emf_bytes.as_ref().is_some_and(|bytes| !bytes.is_empty()) {
            flavors.push("emf");
        }
        flavors
    }
}

/// Write a multi-flavor [`ClipboardBundle`] (`PDF`, `SVG`, `HTML`, `PNG`, `EMF`) to the host OS
/// clipboard using platform pasteboard integration.
///
/// # Errors
/// Returns an error if the bundle contains no valid payload or if an available clipboard adapter fails.
/// Build a Windows `CF_HTML` clipboard payload (`Version:0.9`) with 10-digit UTF-8 byte offsets.
#[must_use]
pub fn build_cf_html_payload(html_fragment: &str) -> String {
    const START_MARK: &str = "<!--StartFragment-->";
    const END_MARK: &str = "<!--EndFragment-->";
    const HEADER_TEMPLATE_LEN: usize = 105;

    let (body_html, frag_start_rel, frag_end_rel) = if let Some(s) = html_fragment.find(START_MARK)
        && let Some(after_start) = html_fragment.get(s + START_MARK.len()..)
        && let Some(e_rel) = after_start.find(END_MARK)
    {
        let fs = s + START_MARK.len();
        (html_fragment.to_owned(), fs, fs + e_rel)
    } else {
        let lower = html_fragment.to_ascii_lowercase();
        if let Some(body_open) = lower.find("<body")
            && let Some(after_body) = lower.get(body_open..)
            && let Some(gt_rel) = after_body.find('>')
            && let Some(body_close) = lower.rfind("</body>")
            && body_open + gt_rel < body_close
            && let Some(before) = html_fragment.get(..body_open + gt_rel + 1)
            && let Some(inner) = html_fragment.get(body_open + gt_rel + 1..body_close)
            && let Some(after) = html_fragment.get(body_close..)
        {
            let insert_start = body_open + gt_rel + 1;
            let wrapped = format!("{before}{START_MARK}{inner}{END_MARK}{after}");
            let fs = insert_start + START_MARK.len();
            let fe = fs + inner.len();
            (wrapped, fs, fe)
        } else {
            let prefix = "<!DOCTYPE html>\r\n<html>\r\n<body>\r\n<!--StartFragment-->";
            let suffix = "<!--EndFragment-->\r\n</body>\r\n</html>";
            let wrapped = format!("{prefix}{html_fragment}{suffix}");
            let fs = prefix.len();
            let fe = fs + html_fragment.len();
            (wrapped, fs, fe)
        }
    };

    let start_html = HEADER_TEMPLATE_LEN;
    let end_html = start_html + body_html.len();
    let start_fragment = start_html + frag_start_rel;
    let end_fragment = start_html + frag_end_rel;
    let header = format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    );
    debug_assert_eq!(header.len(), HEADER_TEMPLATE_LEN);
    format!("{header}{body_html}")
}

fn build_html_clipboard_wrapper(title: &str, png_bytes: &[u8], svg: &str, width_pt: f64, height_pt: f64) -> String {
    let escaped_title = escape_html(title);
    if !png_bytes.is_empty() {
        let b64 = curvebook_platform::base64::encode(png_bytes);
        format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title></head>\
<body><div class=\"curvebook-figure\" style=\"width:{width_pt:.3}pt;height:{height_pt:.3}pt;\"><img src=\"data:image/png;base64,{b64}\" alt=\"{escaped_title}\" style=\"display:block;width:{width_pt:.3}pt;height:auto;max-width:100%;\"/></div></body></html>"
        )
    } else {
        format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>{escaped_title}</title></head>\
<body><div class=\"curvebook-figure\" style=\"width:{width_pt:.3}pt;height:{height_pt:.3}pt;\">{svg}</div></body></html>"
        )
    }
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use curvebook_chart::{Path2D, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    #[test]
    fn clipboard_bundle_png_matches_precise_supersampled_file_raster() {
        let mut scene = ChartScene::new("clip-parity", "Clipboard Raster Parity", 60.0, 60.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(12.25, 0.0), PointPt::new(12.25, 60.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, 5.3), PointPt::new(60.0, 48.9)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.2)),
            clip: None,
        });
        let flavors = ClipboardFlavors { pdf: false, svg: false, html: false, png: true, tiff: false, emf: false };
        let bundle = ClipboardBundle::from_scene_with_flavors(&scene, 72, flavors).expect("build clipboard bundle");
        let target = RenderTargetSpec::from_scene_capped(&scene, None, None, 72);
        let expected_raster = render_scene_with_options_and_typography(
            &scene,
            target,
            RenderOptions { precise: true, supersample: true, ..RenderOptions::default() },
            ExportTypography::global_default(),
            None,
        )
        .expect("render precise supersampled reference");
        let expected_png = encode_png(&expected_raster).expect("encode reference PNG");
        assert_eq!(bundle.png_bytes, expected_png, "clipboard PNG must match precise supersampled file rasterization");
    }

    #[test]
    fn clipboard_bundle_preserves_scene_emf_and_dpi_cap_warnings() {
        let mut scene = ChartScene::new("clip-warn", "Clipboard Warnings", 2000.0, 2000.0, Some(Rgba8::WHITE));
        scene.warnings.push(curvebook_chart::ChartWarning::new("pending_fit_overlay", "fit pending"));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(50.0, 50.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::rgba(200, 0, 0, 128), 1.5)),
            clip: None,
        });
        let flavors = ClipboardFlavors { pdf: false, svg: false, html: false, png: true, tiff: false, emf: true };
        let bundle = ClipboardBundle::from_scene_with_flavors(&scene, 1200, flavors).expect("build bundle");
        assert!(bundle.dpi < 1200, "huge 2000x2000 pt scene at 1200 DPI should cap DPI");
        assert!(bundle.warnings.iter().any(|w| w.contains("pending_fit_overlay")), "missing scene warning: {:?}", bundle.warnings);
        assert!(bundle.warnings.iter().any(|w| w.contains("clipboard_dpi_capped")), "missing DPI cap warning: {:?}", bundle.warnings);
        assert!(bundle.warnings.iter().any(|w| w.contains("emf_translucent_fill_flattened")), "missing EMF warning: {:?}", bundle.warnings);
    }
}
