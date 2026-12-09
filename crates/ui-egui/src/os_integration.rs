//! Native OS clipboard multi-flavor bundles (`PDF`, `SVG`, `HTML`, `PNG`, `EMF`) and host
//! pasteboard / print-spooler integration (`docs/evidence/platforms.md` `G10`, `G11`, `G13`).

use curvebook_math::SafeClamp;
use std::time::Duration;

use curvebook_chart::ChartScene;
use curvebook_doc::MAX_IMAGE_ASSET_BYTES;
use curvebook_doc::{CURVEBOOK_CITATION, DataSheet, SheetCellRange, SheetId, SoftwareCitation};
use curvebook_engine::Session;
use curvebook_format::{CsvOptions, export_datasheet_to_csv, format_cell_token, write_delimited_records};
use curvebook_pdf::{PdfExportOptions, render_pdf};
use curvebook_platform::PlatformError;
use curvebook_platform::process::{DEFAULT_IDLE_TIMEOUT, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_WALL_TIMEOUT, ProcessCommand, ProcessOutput};
use curvebook_render::{RenderTargetSpec, TiffCompression, encode_emf, encode_png, encode_tiff, render_scene};
use curvebook_svg::{SvgExportOptions, render_svg};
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
    /// - **Linux / other Unix:** `PNG`, `PDF`, `SVG` (skips `TIFF`, `HTML`, `EMF`).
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
            Self { pdf: true, svg: true, html: false, png: true, tiff: false, emf: false }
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

        let pdf_bytes = if flavors.pdf {
            let pdf_opts = PdfExportOptions { title: Some(scene.title.clone()), ..PdfExportOptions::default() };
            render_pdf(scene, &pdf_opts).map_err(|err| format!("clipboard PDF encode failed: {err}"))?
        } else {
            Vec::new()
        };
        let svg = if flavors.svg {
            render_svg(scene, &SvgExportOptions::default()).map_err(|err| format!("clipboard SVG encode failed: {err}"))?
        } else {
            String::new()
        };
        let need_raster = flavors.png || flavors.tiff || flavors.html;
        let raster = if need_raster {
            Some(render_scene(scene, target).map_err(|err| format!("clipboard raster render failed: {err}"))?)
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
            if flavors.svg {
                build_html_clipboard_wrapper(&scene.title, &raw_png_bytes, &svg, scene.width_pt, scene.height_pt)
            } else {
                let svg_for_html = render_svg(scene, &SvgExportOptions::default()).map_err(|err| format!("clipboard SVG encode failed: {err}"))?;
                build_html_clipboard_wrapper(&scene.title, &raw_png_bytes, &svg_for_html, scene.width_pt, scene.height_pt)
            }
        } else {
            String::new()
        };
        let png_bytes = if flavors.png { raw_png_bytes } else { Vec::new() };
        let emf_bytes = if flavors.emf {
            Some(encode_emf(scene).map_err(|err| format!("clipboard EMF encode failed: {err}"))?)
        } else {
            None
        };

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

    /// Format a rectangular [`SheetCellRange`] of `sheet` as TSV text preserving `*` exclusions and locale decimals.
    #[must_use]
    pub fn tsv_from_datasheet_range(sheet: &DataSheet, range: SheetCellRange, decimal_separator: char) -> String {
        let grid = sheet.extract_cell_grid(range);
        if grid.is_empty() {
            return String::new();
        }
        let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
        let rows: Vec<Vec<String>> = grid.iter().map(|row| row.iter().map(|cell| format_cell_token(cell, &opts)).collect()).collect();
        write_delimited_records(&rows, &opts)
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

/// Execution / availability state returned by native OS pasteboard and print spool adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsAdapterAvailability {
    Submitted,
    Read,
    Cancelled,
    Unavailable,
}

/// Structured status returned by OS pasteboard and print spool integration helpers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsAdapterStatus {
    pub available: bool,
    pub availability: OsAdapterAvailability,
    pub backend: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
}

impl OsAdapterStatus {
    /// Construct an [`OsAdapterStatus`] representing a missing tool or headless environment.
    #[must_use]
    pub fn unavailable(backend: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            available: false,
            availability: OsAdapterAvailability::Unavailable,
            backend: backend.into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        }
    }

    fn submitted(backend: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            available: true,
            availability: OsAdapterAvailability::Submitted,
            backend: backend.into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn cancelled(backend: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            available: true,
            availability: OsAdapterAvailability::Cancelled,
            backend: backend.into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        }
    }

    fn with_text(mut self, text: Option<String>) -> Self {
        self.text = text;
        self
    }

    fn with_job_id(mut self, job_id: Option<String>) -> Self {
        self.job_id = job_id;
        self
    }

    fn read_ok(backend: impl Into<String>, detail: impl Into<String>, text: Option<String>) -> Self {
        Self { available: true, availability: OsAdapterAvailability::Read, backend: backend.into(), detail: detail.into(), text, job_id: None }
    }
}

/// Injectable platform clipboard adapter used by [`crate::UiApp`] and `EguiHumanPathDriver`.
///
/// Production desktop sessions delegate to [`SystemPlatformClipboardAdapter`], while parallel
/// human-path tests install `StubPlatformClipboardAdapter` (or a custom implementation) to
/// capture multi-flavor [`ClipboardBundle`] payloads without mutating the live OS pasteboard.
pub trait PlatformClipboardAdapter: std::fmt::Debug + Send + Sync {
    /// Write UTF-8 plain/TSV text to the platform clipboard.
    ///
    /// # Errors
    /// Returns a descriptive error string when the clipboard backend fails unexpectedly.
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, String>;

    /// Write a slide/document-friendly multi-flavor [`ClipboardBundle`] (`%PDF-1.7`, `TIFF`, `SVG`,
    /// `<img>`-backed `HTML`, `PNG`, `EMF`, omitting raw `<svg>` XML plain-text) to the platform clipboard.
    ///
    /// # Errors
    /// Returns a descriptive error string when the bundle is empty or the clipboard backend fails.
    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, String>;

    /// Clipboard flavors this adapter consumes when writing a figure bundle (`CB-472`).
    ///
    /// Defaults to [`ClipboardFlavors::all`] so test/mock adapters can inspect every flavor;
    /// [`SystemPlatformClipboardAdapter`] overrides this with [`ClipboardFlavors::platform_default`].
    fn preferred_flavors(&self) -> ClipboardFlavors {
        ClipboardFlavors::all()
    }

    /// Read plain UTF-8 text from the platform clipboard, if supported by the adapter.
    ///
    /// # Errors
    /// Returns a descriptive error string when the clipboard backend fails unexpectedly.
    fn read_text(&self) -> Result<OsAdapterStatus, String> {
        Ok(OsAdapterStatus::unavailable("platform-clipboard", "clipboard read unsupported on this adapter"))
    }

    /// Read PNG/JPEG/TIFF raster image bytes from the platform clipboard, if present.
    ///
    /// # Errors
    /// Returns a descriptive error string when reading clipboard image data fails unexpectedly.
    fn read_image_bytes(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }
}

/// Default platform clipboard adapter delegating to native OS pasteboard tools on desktop targets.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemPlatformClipboardAdapter;

impl PlatformClipboardAdapter for SystemPlatformClipboardAdapter {
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, String> {
        write_os_pasteboard(text)
    }

    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, String> {
        write_os_clipboard_bundle(bundle)
    }

    fn preferred_flavors(&self) -> ClipboardFlavors {
        ClipboardFlavors::platform_default()
    }

    fn read_text(&self) -> Result<OsAdapterStatus, String> {
        read_os_pasteboard()
    }

    fn read_image_bytes(&self) -> Result<Option<Vec<u8>>, String> {
        read_os_clipboard_image_bytes()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
struct StubClipboardInner {
    bundles: Vec<ClipboardBundle>,
    texts: Vec<String>,
    image_bytes: Option<Vec<u8>>,
    available: bool,
}

/// Deterministic in-memory clipboard adapter stub used by `EguiHumanPathDriver` and tests
/// to capture [`ClipboardBundle`] and UTF-8 text writes with zero live OS pasteboard mutation.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone)]
pub struct StubPlatformClipboardAdapter {
    inner: std::sync::Arc<curvebook_platform::sync::RwLock<StubClipboardInner>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for StubPlatformClipboardAdapter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StubPlatformClipboardAdapter {
    fn with_available(lock_name: &'static str, available: bool) -> Self {
        Self {
            inner: std::sync::Arc::new(curvebook_platform::sync::RwLock::named(
                lock_name,
                StubClipboardInner { available, ..StubClipboardInner::default() },
            )),
        }
    }

    /// Construct an available in-memory clipboard stub with empty capture buffers.
    #[must_use]
    pub fn new() -> Self {
        Self::with_available("ui.stub_clipboard", true)
    }

    /// Construct an in-memory clipboard stub simulating a headless environment (`available = false`)
    /// while still recording submitted payloads.
    #[must_use]
    pub fn unavailable() -> Self {
        Self::with_available("ui.stub_clipboard.unavailable", false)
    }

    /// Return all captured multi-flavor [`ClipboardBundle`] writes in submission order.
    #[must_use]
    pub fn captured_bundles(&self) -> Vec<ClipboardBundle> {
        self.inner.read_or_recover().map(|guard| guard.bundles.clone()).unwrap_or_default()
    }

    /// Return the most recently captured [`ClipboardBundle`], if any.
    #[must_use]
    pub fn last_bundle(&self) -> Option<ClipboardBundle> {
        self.inner.read_or_recover().ok().and_then(|guard| guard.bundles.last().cloned())
    }

    /// Return all captured plain-text / TSV writes in submission order.
    #[must_use]
    pub fn captured_texts(&self) -> Vec<String> {
        self.inner.read_or_recover().map(|guard| guard.texts.clone()).unwrap_or_default()
    }

    /// Return the most recently captured plain-text / TSV write, if any.
    #[must_use]
    pub fn last_text(&self) -> Option<String> {
        self.inner.read_or_recover().ok().and_then(|guard| guard.texts.last().cloned())
    }

    /// Seed plain UTF-8 / TSV text into the stub clipboard so raw `Cmd/Ctrl+V` reads it.
    pub fn seed_text(&self, text: impl Into<String>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.image_bytes = None;
            guard.texts.push(text.into());
        }
    }

    /// Seed encoded PNG/JPEG/TIFF bytes into the stub clipboard for image paste testing.
    pub fn seed_image_bytes(&self, bytes: Vec<u8>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.image_bytes = Some(bytes);
        }
    }

    /// Clear all captured bundle, text, and seeded image entries.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.bundles.clear();
            guard.texts.clear();
            guard.image_bytes = None;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlatformClipboardAdapter for StubPlatformClipboardAdapter {
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, String> {
        let mut guard = self.inner.write_or_recover().map_err(|err| err.to_string())?;
        guard.image_bytes = None;
        guard.texts.push(text.to_owned());
        if guard.available {
            Ok(OsAdapterStatus::submitted("stub-pasteboard", format!("captured {} UTF-8 bytes", text.len())))
        } else {
            Ok(OsAdapterStatus::unavailable("stub-pasteboard", "stubbed pasteboard marked unavailable"))
        }
    }

    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, String> {
        let flavors = bundle.available_flavors();
        if flavors.is_empty() {
            return Err(String::from("cannot write empty clipboard bundle to pasteboard"));
        }
        let mut guard = self.inner.write_or_recover().map_err(|err| err.to_string())?;
        guard.bundles.push(bundle.clone());
        if guard.available {
            Ok(OsAdapterStatus::submitted("stub-pasteboard", format!("captured {} pasteboard flavors ({})", flavors.len(), flavors.join(", "))))
        } else {
            Ok(OsAdapterStatus::unavailable("stub-pasteboard", "stubbed pasteboard marked unavailable"))
        }
    }

    fn read_text(&self) -> Result<OsAdapterStatus, String> {
        let guard = self.inner.read_or_recover().map_err(|err| err.to_string())?;
        if !guard.available {
            return Ok(OsAdapterStatus::unavailable("stub-pasteboard", "stubbed pasteboard marked unavailable"));
        }
        let text = guard.texts.last().cloned();
        let len = text.as_deref().map_or(0, str::len);
        Ok(OsAdapterStatus::submitted("stub-pasteboard", format!("read {len} UTF-8 bytes")).with_text(text))
    }

    fn read_image_bytes(&self) -> Result<Option<Vec<u8>>, String> {
        let guard = self.inner.read_or_recover().map_err(|err| err.to_string())?;
        if !guard.available {
            return Ok(None);
        }
        Ok(guard.image_bytes.clone())
    }
}

/// Canonical CurveBook GitHub issue template chooser URL opened by `app.feedback`.
pub const GITHUB_FEEDBACK_URL: &str = "https://github.com/HauserGroup/curvebook/issues/new/choose";

/// Canonical CurveBook GitHub issues index URL opened from the Help dialog.
pub const GITHUB_ISSUES_URL: &str = "https://github.com/HauserGroup/curvebook/issues";

/// Canonical CurveBook online user manual URL opened from the Help dialog.
pub const MANUAL_WEBSITE_URL: &str = "https://curvebook.org/manual/latest/index.html";

/// Canonical CurveBook help email link opened from the About dialog.
pub const HELP_MAILTO_URL: &str = "mailto:jakob@curvebook.org";

/// Validate that `url` matches [`GITHUB_FEEDBACK_URL`] exactly.
///
/// Rejects arbitrary origins, query strings, fragments, non-HTTPS schemes, whitespace,
/// quotes, and control characters so URL openers can never act as generic launchers.
///
/// # Errors
/// Returns a descriptive error string when `url` is not equal to [`GITHUB_FEEDBACK_URL`].
pub fn validate_github_issue_url(url: &str) -> Result<(), String> {
    if url == GITHUB_FEEDBACK_URL { Ok(()) } else { Err(format!("external URL must match `{GITHUB_FEEDBACK_URL}` exactly")) }
}

/// Validate that `url` exactly matches an allowlisted CurveBook external URL (`GITHUB_FEEDBACK_URL`,
/// [`CURVEBOOK_CITATION`]'s repository URL, or its minted concept DOI URL when configured).
///
/// # Errors
/// Returns a descriptive error string when `url` is not in the compile-time exact-match allowlist.
pub fn validate_external_url(url: &str) -> Result<(), String> {
    validate_external_url_with_doi(url, CURVEBOOK_CITATION.concept_doi)
}

pub(crate) fn validate_external_url_with_doi(url: &str, concept_doi: Option<&str>) -> Result<(), String> {
    if url == GITHUB_FEEDBACK_URL
        || url == GITHUB_ISSUES_URL
        || url == MANUAL_WEBSITE_URL
        || url == CURVEBOOK_CITATION.repository_url
        || url == HELP_MAILTO_URL
    {
        return Ok(());
    }
    if let Some(doi) = concept_doi.map(str::trim).filter(|d| !d.is_empty())
        && url == SoftwareCitation::doi_url_for(doi)
    {
        return Ok(());
    }
    Err(format!("external URL `{url}` is not on CurveBook's exact-match allowlist"))
}

/// Injectable platform URL opener used by [`crate::UiApp`] for allowlisted external links.
///
/// Interactive desktop sessions install [`SystemPlatformUrlOpener::live`], while headless and
/// test sessions keep the default [`SystemPlatformUrlOpener::guarded`] or install `StubPlatformUrlOpener`.
pub trait PlatformUrlOpener: std::fmt::Debug + Send + Sync {
    /// Open an allowlisted CurveBook external URL (feedback chooser, citation DOI, or repository)
    /// in the user's browser.
    ///
    /// # Errors
    /// Returns an error if `url` fails [`validate_external_url`] or if an active OS launcher fails.
    fn open_external_url(&self, url: &str) -> Result<OsAdapterStatus, String>;
}

/// Production URL opener delegating to the host OS browser launcher (`open` on macOS,
/// `xdg-open` on Unix, PowerShell `Start-Process` via stdin on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemPlatformUrlOpener {
    allow_live_launch: bool,
}

impl SystemPlatformUrlOpener {
    /// Construct a guarded opener that only launches an OS browser when
    /// `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set (safe default for tests and headless sessions).
    #[must_use]
    pub const fn guarded() -> Self {
        Self { allow_live_launch: false }
    }

    /// Construct a live interactive opener for user-driven desktop windows.
    #[must_use]
    pub const fn live() -> Self {
        Self { allow_live_launch: true }
    }
}

impl PlatformUrlOpener for SystemPlatformUrlOpener {
    fn open_external_url(&self, url: &str) -> Result<OsAdapterStatus, String> {
        open_allowlisted_external_url(url, self.allow_live_launch)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
struct StubUrlOpenerInner {
    urls: Vec<String>,
    available: bool,
}

/// In-memory [`PlatformUrlOpener`] test double recording allowlisted URL launches with zero OS side effects.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone)]
pub struct StubPlatformUrlOpener {
    inner: std::sync::Arc<curvebook_platform::sync::RwLock<StubUrlOpenerInner>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for StubPlatformUrlOpener {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StubPlatformUrlOpener {
    fn with_available(lock_name: &'static str, available: bool) -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::RwLock::named(lock_name, StubUrlOpenerInner { urls: Vec::new(), available })) }
    }

    /// Construct an available URL opener stub.
    #[must_use]
    pub fn new() -> Self {
        Self::with_available("ui.stub_url_opener", true)
    }

    /// Construct an unavailable URL opener stub that still records submitted allowlisted URLs.
    #[must_use]
    pub fn unavailable() -> Self {
        Self::with_available("ui.stub_url_opener.unavailable", false)
    }

    /// Return all captured URLs in submission order.
    #[must_use]
    pub fn captured_urls(&self) -> Vec<String> {
        self.inner.read_or_recover().map(|guard| guard.urls.clone()).unwrap_or_default()
    }

    /// Return the most recently captured URL, if any.
    #[must_use]
    pub fn last_url(&self) -> Option<String> {
        self.inner.read_or_recover().ok().and_then(|guard| guard.urls.last().cloned())
    }

    /// Clear all captured URLs.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.urls.clear();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlatformUrlOpener for StubPlatformUrlOpener {
    fn open_external_url(&self, url: &str) -> Result<OsAdapterStatus, String> {
        validate_external_url(url)?;
        let mut guard = self.inner.write_or_recover().map_err(|err| err.to_string())?;
        guard.urls.push(url.to_owned());
        if guard.available {
            Ok(OsAdapterStatus::submitted("stub-browser", format!("captured {} URL bytes", url.len())).with_text(Some(url.to_owned())))
        } else {
            Ok(OsAdapterStatus::unavailable("stub-browser", "stubbed browser launcher marked unavailable"))
        }
    }
}

/// OS file-dialog modality requested by native menu, toolbar, or welcome file actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeFileDialogKind {
    OpenFile,
    PickFolder,
    SaveFile,
}

/// Canonical dialog request descriptor sent to a [`PlatformFileDialogAdapter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeFileDialogRequest {
    pub command_id: String,
    pub kind: NativeFileDialogKind,
    pub filter_label: String,
    pub extensions: Vec<String>,
    pub default_file_name: Option<String>,
    /// Optional starting directory for the native file picker (`PR118-03`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_directory: Option<String>,
}

/// Injectable OS file-dialog backend used by the desktop host and human-path tests (`R10.30`).
pub trait PlatformFileDialogAdapter: std::fmt::Debug + Send + Sync {
    /// Prompt the user with `request`, returning `Ok(None)` when cancelled.
    ///
    /// # Errors
    /// Returns an error string if presenting the native OS dialog fails unexpectedly.
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<std::path::PathBuf>, String>;
}

#[derive(Debug, Default)]
struct StubPlatformFileDialogInner {
    requests: Vec<NativeFileDialogRequest>,
    keyed_responses: std::collections::BTreeMap<String, std::collections::VecDeque<Option<std::path::PathBuf>>>,
    queued_responses: std::collections::VecDeque<Option<std::path::PathBuf>>,
}

/// Deterministic in-memory [`PlatformFileDialogAdapter`] stub recording every prompt and returning
/// scripted paths from per-command or FIFO queues.
#[derive(Debug, Clone)]
pub struct StubPlatformFileDialogAdapter {
    inner: std::sync::Arc<curvebook_platform::sync::RwLock<StubPlatformFileDialogInner>>,
}

impl Default for StubPlatformFileDialogAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl StubPlatformFileDialogAdapter {
    /// Construct an empty stub file-dialog adapter.
    #[must_use]
    pub fn new() -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::RwLock::named("ui.stub_file_dialog", StubPlatformFileDialogInner::default())) }
    }

    /// Enqueue a response for a specific `command_id` (`"project.open"`, `"file.save_as"`, `"export.svg"`, ...).
    pub fn push_response(&self, command_id: impl Into<String>, path: Option<std::path::PathBuf>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.keyed_responses.entry(command_id.into()).or_default().push_back(path);
        }
    }

    /// Builder helper queueing a response for `command_id`.
    #[must_use]
    pub fn with_response(self, command_id: impl Into<String>, path: Option<std::path::PathBuf>) -> Self {
        self.push_response(command_id, path);
        self
    }

    /// Enqueue a FIFO response consumed when no command-specific response is queued.
    pub fn push_next(&self, path: Option<std::path::PathBuf>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.queued_responses.push_back(path);
        }
    }

    /// Builder helper queueing a FIFO response consumed when no command-specific response is queued.
    #[must_use]
    pub fn with_next(self, path: Option<std::path::PathBuf>) -> Self {
        self.push_next(path);
        self
    }

    /// Return a snapshot of every [`NativeFileDialogRequest`] received by this adapter.
    #[must_use]
    pub fn requests(&self) -> Vec<NativeFileDialogRequest> {
        self.inner.read_or_recover().map(|guard| guard.requests.clone()).unwrap_or_default()
    }

    /// Clear all recorded requests and queued responses.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.requests.clear();
            guard.keyed_responses.clear();
            guard.queued_responses.clear();
        }
    }
}

impl PlatformFileDialogAdapter for StubPlatformFileDialogAdapter {
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<std::path::PathBuf>, String> {
        let mut guard = self.inner.write_or_recover().map_err(|err| format!("stub file dialog lock error: {err}"))?;
        guard.requests.push(request.clone());
        if let Some(queue) = guard.keyed_responses.get_mut(&request.command_id)
            && let Some(resp) = queue.pop_front()
        {
            return Ok(resp);
        }
        if let Some(resp) = guard.queued_responses.pop_front() {
            return Ok(resp);
        }
        Ok(None)
    }
}

#[cfg(any(target_os = "windows", test))]
fn build_windows_url_opener_candidate(stage_dir: &std::path::Path) -> Result<OsCommandCandidate, String> {
    const PS_OPEN_URL: &str =
        "$url = [Console]::In.ReadToEnd().Trim()\nif (-not [string]::IsNullOrWhiteSpace($url)) { Start-Process -FilePath $url }\n";
    let ps1_path = stage_dir.join("open_url.ps1");
    curvebook_platform::write_atomic(&ps1_path, PS_OPEN_URL.as_bytes()).map_err(|err| format!("failed to stage PowerShell URL launcher: {err}"))?;
    Ok(OsCommandCandidate {
        program: String::from("powershell"),
        args: vec![
            String::from("-NoProfile"),
            String::from("-NonInteractive"),
            String::from("-ExecutionPolicy"),
            String::from("Bypass"),
            String::from("-File"),
            ps1_path.to_string_lossy().into_owned(),
        ],
    })
}

/// Validate `url` against [`validate_github_issue_url`] and open it in the
/// host OS browser when `allow_live_launch` is `true` or `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set.
///
/// # Errors
/// Returns an error if `url` fails allowlist validation or if spawning the host launcher fails.
pub fn open_github_issue_url(url: &str, allow_live_launch: bool) -> Result<OsAdapterStatus, String> {
    validate_github_issue_url(url)?;
    open_allowlisted_external_url(url, allow_live_launch)
}

/// Validate `url` against [`validate_external_url`] and open it in the host OS browser when
/// `allow_live_launch` is `true` or `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set.
///
/// # Errors
/// Returns an error if `url` fails allowlist validation or if spawning the host launcher fails.
pub fn open_allowlisted_external_url(url: &str, allow_live_launch: bool) -> Result<OsAdapterStatus, String> {
    validate_external_url(url)?;
    if !allow_live_launch && std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        return Ok(OsAdapterStatus::unavailable("os-browser", "browser launch disabled in headless/test mode; open the URL manually"));
    }

    #[cfg(target_os = "macos")]
    let (candidate, stdin_payload, _stage_guard): (OsCommandCandidate, Option<&[u8]>, Option<StageDirGuard>) =
        (OsCommandCandidate { program: String::from("/usr/bin/open"), args: vec![url.to_owned()] }, None, None);
    #[cfg(all(unix, not(target_os = "macos")))]
    let (candidate, stdin_payload, _stage_guard): (OsCommandCandidate, Option<&[u8]>, Option<StageDirGuard>) =
        (OsCommandCandidate { program: String::from("xdg-open"), args: vec![url.to_owned()] }, None, None);
    #[cfg(target_os = "windows")]
    let (candidate, stdin_payload, _stage_guard): (OsCommandCandidate, Option<&[u8]>, Option<StageDirGuard>) = {
        let stage_dir = StageDirGuard::create("open-url")?;
        let cand = build_windows_url_opener_candidate(stage_dir.path())?;
        (cand, Some(url.as_bytes()), Some(stage_dir))
    };

    match run_candidate_with_stdio(&candidate, stdin_payload, ProcessBounds::default(), false)? {
        CandidateOutcome::Completed(_output) => {
            Ok(OsAdapterStatus::submitted(candidate.program, "opened allowlisted CurveBook URL in default browser").with_text(Some(url.to_owned())))
        }
        CandidateOutcome::NotFound => Ok(OsAdapterStatus::unavailable(candidate.program, "OS browser launcher not found; open the URL manually")),
    }
}

#[derive(Debug, Clone)]
struct OsCommandCandidate {
    program: String,
    args: Vec<String>,
}

impl OsCommandCandidate {
    fn new(program: impl Into<String>, args: &[&str]) -> Self {
        Self { program: program.into(), args: args.iter().map(|&s| s.to_owned()).collect() }
    }
}

/// Write UTF-8 text (`TSV`, `SVG`, or `HTML`) to the host OS clipboard using platform tools
/// (`pbcopy` on macOS, `wl-copy`/`xclip` on Linux, `clip`/`powershell` on Windows).
///
/// Missing OS clipboard binaries or headless display environments return
/// `Ok(OsAdapterStatus { available: false, availability: OsAdapterAvailability::Unavailable, .. })`
/// without panicking.
///
/// # Errors
/// Returns a structured error string if spawning or executing an available clipboard adapter fails.
pub fn write_os_pasteboard(text: &str) -> Result<OsAdapterStatus, String> {
    let candidates = os_pasteboard_write_candidates();
    if candidates.is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }
    write_os_pasteboard_with(&candidates, text)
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

static STAGE_DIR_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const MAX_STAGE_DIR_CREATE_ATTEMPTS: usize = 32;

const STALE_PREVIEW_MAX_AGE_SECS: u64 = 3600;

fn stage_dir_nonce(seq: u64) -> u64 {
    let time_ns =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0_u64, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    let stack_probe = (&seq as *const u64) as usize as u64;
    let pid = u64::from(std::process::id());
    let mut x = time_ns ^ stack_probe.rotate_left(17) ^ pid.rotate_left(33) ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn cleanup_stale_stage_dirs(base: &std::path::Path, prefix: &str) {
    let full_prefix = format!("curvebook-{prefix}-");
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(&full_prefix) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Ok(modified) = meta.modified()
            && let Ok(age) = now.duration_since(modified)
            && age.as_secs() >= STALE_PREVIEW_MAX_AGE_SECS
        {
            let _ = curvebook_platform::fs::remove_dir_all_if_not_symlink(&path);
        }
    }
}

struct StageDirGuard {
    path: std::path::PathBuf,
    disarmed: bool,
}

impl StageDirGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let base = std::env::temp_dir();
        if prefix == "print-preview" || prefix == "print-dialog" {
            cleanup_stale_stage_dirs(&base, "print-preview");
            cleanup_stale_stage_dirs(&base, "print-dialog");
        }
        Self::create_in(&base, prefix)
    }

    fn create_in(base: &std::path::Path, prefix: &str) -> Result<Self, String> {
        let pid = std::process::id();
        let mut last_err = String::new();
        for _ in 0..MAX_STAGE_DIR_CREATE_ATTEMPTS {
            let seq = STAGE_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nonce = stage_dir_nonce(seq);
            let path = base.join(format!("curvebook-{prefix}-{pid}-{nonce:016x}"));
            let builder = {
                #[cfg(unix)]
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(not(unix))]
                let builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder
            };
            match builder.create(&path) {
                Ok(()) => {
                    let meta =
                        std::fs::symlink_metadata(&path).map_err(|err| format!("failed to inspect staging dir '{}': {err}", path.display()))?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        return Err(format!("staging path '{}' is not a regular directory", path.display()));
                    }
                    return Ok(Self { path, disarmed: false });
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    last_err = err.to_string();
                }
                Err(err) => {
                    return Err(format!("failed to create staging dir '{}': {err}", path.display()));
                }
            }
        }
        Err(format!("failed to allocate unique staging dir after {MAX_STAGE_DIR_CREATE_ATTEMPTS} attempts: {last_err}"))
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if !self.disarmed {
            let _ = curvebook_platform::fs::remove_dir_all_if_not_symlink(&self.path);
        }
    }
}

/// Write a slide/document-friendly [`ClipboardBundle`] to the native OS pasteboard without raw
/// XML `<svg>` plain-text fallback, prioritizing vector (`PDF`/`SVG`/`EMF`), high-DPI bitmap
/// (`TIFF`/`PNG`), and `<img>`-backed HTML flavors so Word, PowerPoint, Keynote, and Google Docs
/// paste rendered graphics cleanly instead of raw SVG source text (`R10.42`).
///
/// # Errors
/// Returns an error if `bundle` has no populated flavors or writing to the OS pasteboard fails.
pub fn write_os_clipboard_bundle(bundle: &ClipboardBundle) -> Result<OsAdapterStatus, String> {
    let flavors = bundle.available_flavors();
    if flavors.is_empty() {
        return Err(String::from("cannot write empty clipboard bundle to OS pasteboard"));
    }
    write_os_clipboard_bundle_platform(bundle, &flavors)
}

#[cfg(target_os = "macos")]
fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    const JXA_WRITE_PASTEBOARD: &str = "\
ObjC.import('Foundation');
ObjC.import('AppKit');
function run(argv) {
  var mapping = [
    ['com.adobe.pdf', argv[0]],
    ['public.tiff', argv[1]],
    ['public.png', argv[2]],
    ['public.svg-image', argv[3]],
    ['public.html', argv[4]]
  ];
  var types = $.NSMutableArray.alloc.init;
  var payloads = [];
  for (var i = 0; i < mapping.length; i++) {
    var uti = mapping[i][0];
    var path = mapping[i][1];
    if (!path || path.length === 0) continue;
    var data = $.NSData.dataWithContentsOfFile($(path));
    if (data && !data.isNil() && Number(data.length) > 0) {
      types.addObject($(uti));
      payloads.push([uti, data]);
    }
  }
  if (payloads.length === 0) return '0';
  var pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  pb.declareTypesOwner(types, $());
  var wrote = 0;
  for (var j = 0; j < payloads.length; j++) {
    if (pb.setDataForType(payloads[j][1], $(payloads[j][0]))) {
      wrote++;
    }
  }
  return String(wrote);
}";

    let stage_dir = StageDirGuard::create("pb-write")?;
    let pdf_arg = stage_optional_file(stage_dir.path(), "clip.pdf", &bundle.pdf_bytes)?;
    let tiff_arg = stage_optional_file(stage_dir.path(), "clip.tiff", bundle.tiff_bytes.as_deref().unwrap_or(&[]))?;
    let png_arg = stage_optional_file(stage_dir.path(), "clip.png", &bundle.png_bytes)?;
    let svg_arg = stage_optional_file(stage_dir.path(), "clip.svg", bundle.svg.as_bytes())?;
    let html_arg = stage_optional_file(stage_dir.path(), "clip.html", bundle.html.as_bytes())?;

    let candidate = OsCommandCandidate {
        program: String::from("/usr/bin/osascript"),
        args: vec![
            String::from("-l"),
            String::from("JavaScript"),
            String::from("-e"),
            String::from(JXA_WRITE_PASTEBOARD),
            pdf_arg,
            tiff_arg,
            png_arg,
            svg_arg,
            html_arg,
        ],
    };
    if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, ProcessBounds::default()) {
        let wrote_count = String::from_utf8_lossy(&output.stdout).trim().parse::<usize>().unwrap_or(0);
        if wrote_count > 0 {
            return Ok(OsAdapterStatus::submitted(
                "osascript-nspasteboard",
                format!("wrote {} pasteboard flavors ({wrote_count} UTIs: {})", flavors.len(), flavors.join(", ")),
            ));
        }
    }

    drop(stage_dir);
    Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"))
}

#[cfg(target_os = "windows")]
fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    const PS_WRITE_PASTEBOARD: &str = r#"param(
  [string]$EmfPath,
  [string]$PngPath,
  [string]$HtmlPath,
  [string]$SvgPath
)
Add-Type -AssemblyName System.Windows.Forms
$dataObj = New-Object System.Windows.Forms.DataObject
$wrote = 0
if ($HtmlPath -and (Test-Path -LiteralPath $HtmlPath)) {
  $htmlBytes = [System.IO.File]::ReadAllBytes($HtmlPath)
  $htmlStream = New-Object System.IO.MemoryStream(, $htmlBytes)
  $dataObj.SetData('HTML Format', $false, $htmlStream)
  $wrote++
}
if ($SvgPath -and (Test-Path -LiteralPath $SvgPath)) {
  $svgBytes = [System.IO.File]::ReadAllBytes($SvgPath)
  $svgStream = New-Object System.IO.MemoryStream(, $svgBytes)
  $dataObj.SetData('image/svg+xml', $false, $svgStream)
  $wrote++
}
if ($PngPath -and (Test-Path -LiteralPath $PngPath)) {
  $pngBytes = [System.IO.File]::ReadAllBytes($PngPath)
  $pngStream = New-Object System.IO.MemoryStream(, $pngBytes)
  $dataObj.SetData('PNG', $false, $pngStream)
  $wrote++
}
if ($wrote -gt 0) {
  [System.Windows.Forms.Clipboard]::SetDataObject($dataObj, $true)
}
if ($EmfPath -and (Test-Path -LiteralPath $EmfPath)) {
  $emfBytes = [System.IO.File]::ReadAllBytes($EmfPath)
  if ($emfBytes.Length -gt 0) {
    $src = @"
using System;
using System.Runtime.InteropServices;
public static class LcEmfClip {
  [DllImport("gdi32.dll")] public static extern IntPtr SetEnhMetaFileBits(uint cbBuffer, byte[] lpData);
  [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr hWndNewOwner);
  [DllImport("user32.dll")] public static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);
  [DllImport("user32.dll")] public static extern bool CloseClipboard();
}
"@
    Add-Type -TypeDefinition $src -ErrorAction Stop
    $hemf = [LcEmfClip]::SetEnhMetaFileBits([uint32]$emfBytes.Length, $emfBytes)
    if ($hemf -ne [IntPtr]::Zero -and [LcEmfClip]::OpenClipboard([IntPtr]::Zero)) {
      try {
        [void][LcEmfClip]::SetClipboardData(14, $hemf)
        $wrote++
      } finally {
        [void][LcEmfClip]::CloseClipboard()
      }
    }
  }
}
Write-Output $wrote
"#;

    let stage_dir = StageDirGuard::create("pb-win")?;
    let emf_bytes = bundle.emf_bytes.as_deref().unwrap_or(&[]);
    let emf_arg = stage_optional_file(stage_dir.path(), "clip.emf", emf_bytes)?;
    let png_arg = stage_optional_file(stage_dir.path(), "clip.png", &bundle.png_bytes)?;
    let cf_html = if bundle.html.is_empty() { String::new() } else { build_cf_html_payload(&bundle.html) };
    let html_arg = stage_optional_file(stage_dir.path(), "clip.html", cf_html.as_bytes())?;
    let svg_arg = stage_optional_file(stage_dir.path(), "clip.svg", bundle.svg.as_bytes())?;
    let ps1_path = stage_dir.path().join("write_bundle.ps1");
    curvebook_platform::write_atomic(&ps1_path, PS_WRITE_PASTEBOARD.as_bytes())
        .map_err(|err| format!("failed to stage PowerShell clipboard helper: {err}"))?;

    let candidate = OsCommandCandidate {
        program: String::from("powershell"),
        args: vec![
            String::from("-NoProfile"),
            String::from("-NonInteractive"),
            String::from("-STA"),
            String::from("-ExecutionPolicy"),
            String::from("Bypass"),
            String::from("-File"),
            ps1_path.to_string_lossy().into_owned(),
            emf_arg,
            png_arg,
            html_arg,
            svg_arg,
        ],
    };
    if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, ProcessBounds::default()) {
        let wrote_count = String::from_utf8_lossy(&output.stdout).trim().parse::<usize>().unwrap_or(0);
        if wrote_count > 0 {
            return Ok(OsAdapterStatus::submitted(
                "powershell-win32-clipboard",
                format!("wrote {} clipboard flavors ({wrote_count} formats: {})", flavors.len(), flavors.join(", ")),
            ));
        }
    }

    drop(stage_dir);
    Ok(OsAdapterStatus::unavailable(
        "powershell-win32-clipboard",
        "multi-flavor figure clipboard unavailable; refusing to overwrite clipboard with placeholder text",
    ))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, _flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    if os_pasteboard_write_candidates().is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }

    let mime_payloads: [(&str, &str, &[u8]); 3] =
        [("image/png", "png", &bundle.png_bytes), ("application/pdf", "pdf", &bundle.pdf_bytes), ("image/svg+xml", "svg", bundle.svg.as_bytes())];
    for (mime, flavor, bytes) in mime_payloads {
        if bytes.is_empty() {
            continue;
        }
        let mut candidates = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            candidates.push(OsCommandCandidate::new("wl-copy", &["--type", mime]));
        }
        if has_nonempty_env("DISPLAY") {
            candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", mime]));
        }
        for candidate in &candidates {
            if let Ok(Some(_output)) = spawn_candidate_discard_output(candidate, Some(bytes)) {
                return Ok(OsAdapterStatus::submitted(
                    candidate.program.clone(),
                    format!("wrote {} bytes as {mime} (flavor: {flavor})", bytes.len()),
                ));
            }
        }
    }

    Ok(OsAdapterStatus::unavailable(
        "os-pasteboard",
        "binary figure clipboard backend unavailable; refusing to overwrite clipboard with placeholder text",
    ))
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn stage_optional_file(dir: &std::path::Path, filename: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    let path = dir.join(filename);
    curvebook_platform::write_atomic(&path, bytes).map_err(|err| format!("failed to stage '{filename}': {err}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Read binary `%PDF-` bytes from the host OS clipboard when a PDF representation is available.
///
/// # Errors
/// Returns a descriptive error string when the clipboard lacks PDF data or the host OS backend is unavailable.
pub fn read_os_clipboard_pdf_bytes() -> Result<Vec<u8>, String> {
    #[cfg(target_os = "macos")]
    {
        const JXA_READ_PDF: &str = "\
ObjC.import('Foundation');
ObjC.import('AppKit');
function run(argv) {
  var outPath = argv[0];
  var pb = $.NSPasteboard.generalPasteboard;
  var data = pb.dataForType($('com.adobe.pdf'));
  if (!data || data.isNil() || Number(data.length) === 0) return 'EMPTY';
  return data.writeToFileAtomically($(outPath), true) ? String(data.length) : 'ERR';
}";
        let stage_dir = StageDirGuard::create("pb-read-pdf")?;
        let out_path = stage_dir.path().join("read.pdf");
        let candidate = OsCommandCandidate {
            program: String::from("/usr/bin/osascript"),
            args: vec![
                String::from("-l"),
                String::from("JavaScript"),
                String::from("-e"),
                String::from(JXA_READ_PDF),
                out_path.to_string_lossy().into_owned(),
            ],
        };
        let CandidateOutcome::Completed(output) = run_candidate(&candidate, None, ProcessBounds::default())? else {
            return Err(String::from("macOS osascript clipboard reader is unavailable"));
        };
        let marker = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if marker == "EMPTY" {
            return Err(String::from("OS pasteboard does not contain a `com.adobe.pdf` entry"));
        }
        if marker == "ERR" {
            return Err(String::from("failed to write pasteboard PDF bytes to staging file"));
        }
        const MAX_PASTEBOARD_PDF_BYTES: usize = 128 * 1024 * 1024;
        let bytes = curvebook_platform::fs::read_regular_file_bytes(&out_path, MAX_PASTEBOARD_PDF_BYTES)
            .map_err(|err| format!("failed to read staged pasteboard PDF: {err}"))?;
        if bytes.is_empty() {
            return Err(String::from("staged pasteboard `com.adobe.pdf` entry was empty"));
        }
        Ok(bytes)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut candidates = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            candidates.push(OsCommandCandidate::new("wl-paste", &["--type", "application/pdf"]));
        }
        if has_nonempty_env("DISPLAY") {
            candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", "application/pdf", "-o"]));
        }
        for candidate in &candidates {
            if let Ok(Some(output)) = spawn_candidate_with_stdin(candidate, None)
                && !output.stdout.is_empty()
            {
                return Ok(output.stdout);
            }
        }
        Err(String::from("OS clipboard does not contain `application/pdf` data or no display session is active"))
    }
    #[cfg(target_os = "windows")]
    {
        Err(String::from("reading binary PDF clipboard entries is not supported on Windows without a host PDF consumer"))
    }
}

/// Read PNG, JPEG, or TIFF raster image bytes from the host OS clipboard when available (`WF-57`).
///
/// # Errors
/// Returns a descriptive error string only when a host clipboard backend errors unexpectedly;
/// returns `Ok(None)` when the clipboard holds no raster image or no display session is active.
pub fn read_os_clipboard_image_bytes() -> Result<Option<Vec<u8>>, String> {
    #[cfg(target_os = "macos")]
    {
        const JXA_READ_IMG: &str = "\
ObjC.import('Foundation');
ObjC.import('AppKit');
function run(argv) {
  var outPath = argv[0];
  var pb = $.NSPasteboard.generalPasteboard;
  var types = ['public.png', 'public.jpeg', 'public.tiff'];
  for (var i = 0; i < types.length; i++) {
    var data = pb.dataForType($(types[i]));
    if (data && !data.isNil() && Number(data.length) > 0) {
      return data.writeToFileAtomically($(outPath), true) ? String(data.length) : 'ERR';
    }
  }
  return 'EMPTY';
}";
        let stage_dir = StageDirGuard::create("pb-read-img")?;
        let out_path = stage_dir.path().join("clipboard-image.bin");
        let candidate = OsCommandCandidate {
            program: String::from("/usr/bin/osascript"),
            args: vec![
                String::from("-l"),
                String::from("JavaScript"),
                String::from("-e"),
                String::from(JXA_READ_IMG),
                out_path.to_string_lossy().into_owned(),
            ],
        };
        let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, ProcessBounds::default()) else {
            return Ok(None);
        };
        let marker = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if marker == "EMPTY" || marker == "ERR" || !out_path.exists() {
            return Ok(None);
        }
        let bytes = curvebook_platform::fs::read_regular_file_bytes(&out_path, MAX_IMAGE_ASSET_BYTES)
            .map_err(|err| format!("failed to read staged pasteboard image: {err}"))?;
        Ok((!bytes.is_empty()).then_some(bytes))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut candidates = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            candidates.push(OsCommandCandidate::new("wl-paste", &["--type", "image/png"]));
        }
        if has_nonempty_env("DISPLAY") {
            candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", "image/png", "-o"]));
        }
        for candidate in &candidates {
            if let Ok(Some(output)) = spawn_candidate_with_stdin(candidate, None)
                && !output.stdout.is_empty()
                && output.stdout.len() <= MAX_IMAGE_ASSET_BYTES
            {
                return Ok(Some(output.stdout));
            }
        }
        Ok(None)
    }
    #[cfg(target_os = "windows")]
    {
        let stage_dir = StageDirGuard::create("pb-read-img")?;
        let out_path = stage_dir.path().join("clipboard-image.png");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $img = [System.Windows.Forms.Clipboard]::GetImage(); if ($null -ne $img) {{ $img.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); 'OK' }} else {{ 'EMPTY' }}",
            out_path.to_string_lossy().replace('\'', "''")
        );
        let candidate = OsCommandCandidate::new("powershell", &["-NoProfile", "-NonInteractive", "-STA", "-Command", &script]);
        let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, ProcessBounds::default()) else {
            return Ok(None);
        };
        let marker = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if marker != "OK" || !out_path.exists() {
            return Ok(None);
        }
        let bytes = curvebook_platform::fs::read_regular_file_bytes(&out_path, MAX_IMAGE_ASSET_BYTES)
            .map_err(|err| format!("failed to read staged pasteboard image: {err}"))?;
        Ok((!bytes.is_empty()).then_some(bytes))
    }
}

/// Read UTF-8 plain-text payload from the host OS clipboard.
///
/// # Errors
/// Returns a descriptive error string if the OS clipboard adapter is unavailable or holds no UTF-8 text.
pub fn read_os_clipboard_text() -> Result<String, String> {
    let status = read_os_pasteboard()?;
    if status.availability != OsAdapterAvailability::Read {
        return Err(status.detail);
    }
    status.text.ok_or_else(|| String::from("OS clipboard returned no UTF-8 text payload"))
}

/// Discover configured OS print queue names (`lpstat -a` on Unix/macOS, `Get-Printer` on Windows),
/// returning an empty `Vec` gracefully when no spooler is available.
#[must_use]
pub fn discover_os_printers() -> Vec<String> {
    #[cfg(unix)]
    {
        let bounds =
            ProcessBounds { wall_timeout: Duration::from_secs(3), idle_timeout: Duration::from_secs(2), max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES };
        for prog in ["lpstat", "/usr/bin/lpstat"] {
            let candidate = OsCommandCandidate::new(prog, &["-a"]);
            if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, bounds) {
                let parsed = parse_lpstat_printers(&String::from_utf8_lossy(&output.stdout));
                if !parsed.is_empty() {
                    return parsed;
                }
                return Vec::new();
            }
        }
        Vec::new()
    }
    #[cfg(target_os = "windows")]
    {
        let bounds =
            ProcessBounds { wall_timeout: Duration::from_secs(4), idle_timeout: Duration::from_secs(3), max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES };
        let candidate =
            OsCommandCandidate::new("powershell", &["-NoProfile", "-NonInteractive", "-Command", "Get-Printer | ForEach-Object { $_.Name }"]);
        if let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, bounds) {
            return parse_windows_printers(&String::from_utf8_lossy(&output.stdout));
        }
        Vec::new()
    }
}

#[cfg(any(unix, test))]
fn parse_lpstat_printers(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("lpstat:") || lower.starts_with("no destinations") {
            continue;
        }
        if let Some(name) = trimmed.split_whitespace().next()
            && validate_printer_name_value(name).is_ok()
            && !out.iter().any(|existing: &String| existing == name)
        {
            out.push(name.to_owned());
        }
    }
    out
}

#[cfg(any(target_os = "windows", test))]
fn parse_windows_printers(stdout: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let name = line.trim();
        if !name.is_empty() && validate_printer_name_value(name).is_ok() && !out.iter().any(|existing: &String| existing == name) {
            out.push(name.to_owned());
        }
    }
    out
}

fn validate_printer_name_value(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(String::from("printer name must not be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(String::from("printer name must not begin with '-'"));
    }
    if trimmed.chars().any(|ch| ch.is_control() || matches!(ch, '\n' | '\r' | '\0')) {
        return Err(String::from("printer name contains invalid control characters"));
    }
    Ok(trimmed)
}

const WINDOWS_RESERVED_STEMS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_windows_reserved_stem(stem: &str) -> bool {
    WINDOWS_RESERVED_STEMS.iter().any(|&res| stem.eq_ignore_ascii_case(res))
}

const fn is_forbidden_filename_char(ch: char) -> bool {
    ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0')
}

/// Sanitize an arbitrary sheet or project title into a cross-platform filename stem,
/// preserving Unicode letters/digits (`char::is_alphanumeric()`) plus `-` and `_`,
/// stripping path separators and control characters, guarding Windows reserved device names,
/// and capping length cleanly on UTF-8 character boundaries.
#[must_use]
pub fn sanitize_filename_stem(raw: &str, separator: char, max_chars: usize, fallback: &str) -> String {
    let sep = if matches!(separator, '-' | '_') { separator } else { '_' };
    let char_cap = max_chars.clamp_or_lo(1, 128);
    let byte_cap = char_cap.saturating_mul(2).clamp_or_lo(16, 120);
    let mut out = String::with_capacity(raw.len().min(byte_cap));
    let mut count = 0usize;

    for ch in raw.trim().chars() {
        if count >= char_cap {
            break;
        }
        if is_forbidden_filename_char(ch) {
            if !out.is_empty() && !out.ends_with(sep) && out.len() + sep.len_utf8() <= byte_cap {
                out.push(sep);
                count += 1;
            }
            continue;
        }
        if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
            if out.len() + ch.len_utf8() > byte_cap {
                break;
            }
            out.push(ch);
            count += 1;
        } else if (ch.is_whitespace() || ch == '.') && !out.is_empty() && !out.ends_with(sep) {
            if out.len() + sep.len_utf8() > byte_cap {
                break;
            }
            out.push(sep);
            count += 1;
        }
    }

    let trimmed = out.trim_matches(['-', '_', '.']);
    if trimmed.is_empty() {
        String::from(fallback)
    } else if is_windows_reserved_stem(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

fn sanitize_print_title(raw: &str) -> String {
    sanitize_filename_stem(raw, '-', 64, "curvebook-print")
}

/// Stage a print spool PDF cleanly via `curvebook_platform::write_atomic` and launch OS print preview
/// only when `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set in the environment.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_print_preview_dialog(spool: &crate::PrintSpoolOutput) -> Result<OsAdapterStatus, String> {
    open_os_print_preview_dialog_titled(spool, "curvebook-print")
}

#[cfg(any(target_os = "windows", test))]
fn build_windows_preview_candidate(stage_dir: &std::path::Path, pdf_path: &std::path::Path) -> Result<OsCommandCandidate, String> {
    const PS_OPEN_PREVIEW: &str = "param([Parameter(Mandatory=$true)][string]$PdfPath)\nStart-Process -FilePath $PdfPath\n";
    let ps1_path = stage_dir.join("open_preview.ps1");
    curvebook_platform::write_atomic(&ps1_path, PS_OPEN_PREVIEW.as_bytes())
        .map_err(|err| format!("failed to stage PowerShell preview launcher: {err}"))?;
    Ok(OsCommandCandidate {
        program: String::from("powershell"),
        args: vec![
            String::from("-NoProfile"),
            String::from("-NonInteractive"),
            String::from("-ExecutionPolicy"),
            String::from("Bypass"),
            String::from("-File"),
            ps1_path.to_string_lossy().into_owned(),
            String::from("-PdfPath"),
            pdf_path.to_string_lossy().into_owned(),
        ],
    })
}

/// Stage a print spool PDF cleanly under `<safe_title>.pdf` and open host print preview when enabled.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_print_preview_dialog_titled(spool: &crate::PrintSpoolOutput, title: &str) -> Result<OsAdapterStatus, String> {
    open_os_print_dialog_impl(spool, title, false, false)
}

/// Stage a print spool PDF cleanly under `<safe_title>.pdf` and open the native OS print dialog
/// (falling back to OS PDF preview when a direct native print portal is unavailable).
///
/// Interactive desktop sessions pass `allow_live_launch = true`; headless and test sessions pass
/// `false` so OS dialogs never spawn unless `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is explicitly set.
///
/// # Errors
/// Returns an error if `spool` does not contain a valid `%PDF-` payload or if atomic staging fails.
pub fn open_os_system_print_dialog_titled(spool: &crate::PrintSpoolOutput, title: &str, allow_live_launch: bool) -> Result<OsAdapterStatus, String> {
    open_os_print_dialog_impl(spool, title, allow_live_launch, true)
}

#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XdgPortalPrintOutcome {
    Submitted,
    Cancelled,
    Failed,
}

#[cfg(all(unix, not(target_os = "macos")))]
trait XdgPrintPortalAdapter {
    fn sender_segment(&self) -> String;
    fn subscribe_response(&mut self, request_path: &str) -> bool;
    fn call_print(&mut self, pdf_file: &std::fs::File, title: &str, handle_token: &str) -> Option<String>;
    fn await_response(&mut self, actual_handle_path: &str, predicted_path: &str) -> Option<u32>;
}

#[cfg(all(unix, not(target_os = "macos")))]
struct ZbusPrintPortalAdapter {
    conn: zbus::blocking::Connection,
    destination: &'static str,
    predicted_signals: Option<zbus::blocking::proxy::SignalIterator<'static>>,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl ZbusPrintPortalAdapter {
    fn connect_session() -> Option<Self> {
        let conn = zbus::blocking::Connection::session().ok()?;
        Some(Self { conn, destination: "org.freedesktop.portal.Desktop", predicted_signals: None })
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
impl XdgPrintPortalAdapter for ZbusPrintPortalAdapter {
    fn sender_segment(&self) -> String {
        self.conn.unique_name().map_or_else(|| String::from("peer"), |name| name.as_str().trim_start_matches(':').replace('.', "_"))
    }

    fn subscribe_response(&mut self, request_path: &str) -> bool {
        let Ok(path) = zbus::zvariant::OwnedObjectPath::try_from(request_path) else {
            return false;
        };
        let Ok(proxy) = zbus::blocking::Proxy::new(&self.conn, self.destination, path, "org.freedesktop.portal.Request") else {
            return false;
        };
        let Ok(signals) = proxy.receive_signal("Response") else {
            return false;
        };
        self.predicted_signals = Some(signals);
        true
    }

    fn call_print(&mut self, pdf_file: &std::fs::File, title: &str, handle_token: &str) -> Option<String> {
        use std::collections::HashMap;
        use zbus::zvariant::{Fd, OwnedObjectPath, Value};

        let mut options: HashMap<&str, Value<'_>> = HashMap::new();
        options.insert("modal", Value::from(false));
        options.insert("handle_token", Value::from(handle_token));
        let fd = Fd::from(pdf_file);
        let reply = self
            .conn
            .call_method(
                Some(self.destination),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Print"),
                "Print",
                &("", title, fd, options),
            )
            .ok()?;
        let actual_handle: OwnedObjectPath = reply.body().deserialize().ok()?;
        Some(actual_handle.as_str().to_owned())
    }

    fn await_response(&mut self, actual_handle_path: &str, predicted_path: &str) -> Option<u32> {
        use std::collections::HashMap;
        use zbus::zvariant::{OwnedObjectPath, OwnedValue};

        let signal = if actual_handle_path == predicted_path {
            self.predicted_signals.as_mut()?.next()?
        } else {
            let path = OwnedObjectPath::try_from(actual_handle_path).ok()?;
            let proxy = zbus::blocking::Proxy::new(&self.conn, self.destination, path, "org.freedesktop.portal.Request").ok()?;
            let mut signals = proxy.receive_signal("Response").ok()?;
            signals.next()?
        };
        let (response_code, _results): (u32, HashMap<String, OwnedValue>) = signal.body().deserialize().ok()?;
        Some(response_code)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn try_open_xdg_print_portal_with<A: XdgPrintPortalAdapter>(adapter: &mut A, pdf_path: &std::path::Path, title: &str) -> Option<OsAdapterStatus> {
    let file = curvebook_platform::open_regular_file_readonly(pdf_path).ok()?;
    let seq = STAGE_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let handle_token = format!("curvebook_print_{}_{:016x}", std::process::id(), stage_dir_nonce(seq));
    let sender_seg = adapter.sender_segment();
    let predicted_path = format!("/org/freedesktop/portal/desktop/request/{sender_seg}/{handle_token}");

    // Subscribe to `org.freedesktop.portal.Request.Response` BEFORE invoking `Print` so fast
    // portal responses cannot race ahead of the match rule, and keep the connection alive until completion.
    if !adapter.subscribe_response(&predicted_path) {
        return None;
    }
    let actual_handle = adapter.call_print(&file, title, &handle_token)?;
    let response_code = adapter.await_response(&actual_handle, &predicted_path)?;
    let outcome = match response_code {
        0 => XdgPortalPrintOutcome::Submitted,
        1 => XdgPortalPrintOutcome::Cancelled,
        _ => XdgPortalPrintOutcome::Failed,
    };
    match outcome {
        XdgPortalPrintOutcome::Submitted => {
            Some(OsAdapterStatus::submitted("org.freedesktop.portal.Print", format!("printed `{title}` via system print dialog")))
        }
        XdgPortalPrintOutcome::Cancelled => {
            Some(OsAdapterStatus::cancelled("org.freedesktop.portal.Print", format!("system print dialog cancelled for `{title}`")))
        }
        XdgPortalPrintOutcome::Failed => None,
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn try_open_xdg_print_portal(pdf_path: &std::path::Path, title: &str) -> Option<OsAdapterStatus> {
    let mut adapter = ZbusPrintPortalAdapter::connect_session()?;
    try_open_xdg_print_portal_with(&mut adapter, pdf_path, title)
}

fn open_os_print_dialog_impl(
    spool: &crate::PrintSpoolOutput,
    title: &str,
    allow_live_launch: bool,
    prefer_native_portal: bool,
) -> Result<OsAdapterStatus, String> {
    if !spool.pdf_bytes.starts_with(b"%PDF-") {
        return Err(String::from("print preview payload must start with `%PDF-` signature"));
    }
    let safe_title = sanitize_print_title(title);
    let mut stage_dir = StageDirGuard::create(if prefer_native_portal { "print-dialog" } else { "print-preview" })?;
    let pdf_path = stage_dir.path().join(format!("{safe_title}.pdf"));
    curvebook_platform::write_atomic(&pdf_path, &spool.pdf_bytes)
        .map_err(|err| format!("failed to stage print preview PDF '{}': {err}", pdf_path.display()))?;

    if !allow_live_launch && std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        let backend = if prefer_native_portal { "os-print-dialog" } else { "os-print-preview" };
        return Ok(OsAdapterStatus::unavailable(
            backend,
            format!(
                "staged {} PDF bytes as `{safe_title}.pdf` (GUI launch disabled unless CURVEBOOK_ALLOW_OS_GUI_DIALOG is set)",
                spool.pdf_bytes.len()
            ),
        ));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    if prefer_native_portal && let Some(status) = try_open_xdg_print_portal(&pdf_path, &safe_title) {
        return Ok(status);
    }

    #[cfg(target_os = "macos")]
    let candidate = {
        let path_str = pdf_path.to_string_lossy().into_owned();
        OsCommandCandidate { program: String::from("/usr/bin/open"), args: vec![String::from("-a"), String::from("Preview"), path_str] }
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidate = {
        let path_str = pdf_path.to_string_lossy().into_owned();
        OsCommandCandidate { program: String::from("xdg-open"), args: vec![path_str] }
    };
    #[cfg(target_os = "windows")]
    let candidate = build_windows_preview_candidate(stage_dir.path(), &pdf_path)?;

    // Use `discard_output()` so detached viewers launched by `xdg-open` / `open` / `Start-Process`
    // do not inherit captured pipes (preventing idle-timeout kills and post-close SIGPIPE).
    match run_candidate_with_stdio(&candidate, None, ProcessBounds::default(), false)? {
        CandidateOutcome::Completed(_output) => {
            stage_dir.disarm();
            Ok(OsAdapterStatus::submitted(candidate.program, format!("opened print preview `{safe_title}.pdf` ({} bytes)", spool.pdf_bytes.len())))
        }
        CandidateOutcome::NotFound => {
            Ok(OsAdapterStatus::unavailable(candidate.program, format!("OS print preview launcher not found after staging `{safe_title}.pdf`")))
        }
    }
}

/// Read UTF-8 text from the host OS clipboard using platform tools (`pbpaste` on macOS,
/// `wl-paste`/`xclip` on Linux, `powershell Get-Clipboard` on Windows).
///
/// Missing OS clipboard binaries or headless display environments return
/// `Ok(OsAdapterStatus { available: false, availability: OsAdapterAvailability::Unavailable, .. })`
/// without panicking.
///
/// # Errors
/// Returns a structured error string if an available clipboard adapter fails or returns non-UTF-8
/// output.
pub fn read_os_pasteboard() -> Result<OsAdapterStatus, String> {
    let candidates = os_pasteboard_read_candidates();
    if candidates.is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }
    read_os_pasteboard_with(&candidates)
}

/// Submit a physical-scale [`crate::PrintSpoolOutput`] PDF payload to the host OS print spooler
/// (`lp` / `lpr`).
///
/// Missing print-spool binaries return
/// `Ok(OsAdapterStatus { available: false, availability: OsAdapterAvailability::Unavailable, .. })`
/// without panicking.
///
/// # Errors
/// Returns a structured error string if `spool.pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary rejects the job.
pub fn submit_os_print_job(spool: &crate::PrintSpoolOutput, printer: Option<&str>) -> Result<OsAdapterStatus, String> {
    submit_os_print_job_with_copies(spool, printer, 1)
}

/// Submit a physical-scale [`crate::PrintSpoolOutput`] PDF payload to the host OS print spooler
/// (`lp` / `lpr`) with an explicit copy count (`1..=999`).
///
/// # Errors
/// Returns a structured error string if `spool.pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary rejects the job.
pub fn submit_os_print_job_with_copies(spool: &crate::PrintSpoolOutput, printer: Option<&str>, copies: u16) -> Result<OsAdapterStatus, String> {
    submit_os_print_pdf_bytes_with_copies(&spool.pdf_bytes, printer, copies)
}

/// Submit raw `%PDF-` bytes to the host OS print spooler (`lp` / `lpr`).
///
/// # Errors
/// Returns a structured error string if `pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary fails.
pub fn submit_os_print_pdf_bytes(pdf_bytes: &[u8], printer: Option<&str>) -> Result<OsAdapterStatus, String> {
    submit_os_print_pdf_bytes_with_copies(pdf_bytes, printer, 1)
}

/// Submit raw `%PDF-` bytes to the host OS print spooler (`lp` / `lpr`) with an explicit copy count
/// (`1..=999`, forwarded via `-n <copies>` for `lp` and `-# <copies>` for `lpr` when `copies > 1`).
///
/// # Errors
/// Returns a structured error string if `pdf_bytes` is not a valid PDF payload, `printer` is
/// invalid, or an available print-spool binary fails.
pub fn submit_os_print_pdf_bytes_with_copies(pdf_bytes: &[u8], printer: Option<&str>, copies: u16) -> Result<OsAdapterStatus, String> {
    let clean_printer = validate_printer_name(printer)?;
    let candidates = os_print_candidates(clean_printer, copies.clamp_or_lo(1, 999));
    submit_os_print_bytes_with(&candidates, pdf_bytes)
}

fn validate_printer_name(printer: Option<&str>) -> Result<Option<&str>, String> {
    let Some(raw) = printer else {
        return Ok(None);
    };
    validate_printer_name_value(raw).map(Some)
}

#[cfg(test)]
fn write_os_clipboard_bundle_with(
    candidates: &[OsCommandCandidate],
    bundle: &ClipboardBundle,
    primary_text: &str,
    flavors: &[&str],
) -> Result<OsAdapterStatus, String> {
    let _ = bundle;
    if primary_text.is_empty() {
        return Ok(OsAdapterStatus::unavailable(
            "os-pasteboard",
            "no textual clipboard representation available; refusing to write placeholder text",
        ));
    }
    let mut status = write_os_pasteboard_with(candidates, primary_text)?;
    if status.available {
        status.detail = format!("wrote clipboard bundle ({}) via {}", flavors.join(", "), status.backend);
    }
    Ok(status)
}

fn run_first_available_candidate(
    candidates: &[OsCommandCandidate],
    stdin_bytes: Option<&[u8]>,
    capture_output: bool,
    missing_detail: &str,
    on_completed: impl FnOnce(&OsCommandCandidate, ProcessOutput) -> Result<OsAdapterStatus, String>,
) -> Result<OsAdapterStatus, String> {
    let mut missing = Vec::new();
    for candidate in candidates {
        let outcome = if capture_output {
            spawn_candidate_with_stdin(candidate, stdin_bytes)?
        } else {
            spawn_candidate_discard_output(candidate, stdin_bytes)?
        };
        if let Some(output) = outcome {
            return on_completed(candidate, output);
        }
        missing.push(candidate.program.as_str());
    }
    Ok(OsAdapterStatus::unavailable(missing.join("/"), missing_detail))
}

fn write_os_pasteboard_with(candidates: &[OsCommandCandidate], text: &str) -> Result<OsAdapterStatus, String> {
    run_first_available_candidate(candidates, Some(text.as_bytes()), false, "no OS clipboard adapter binary found on PATH", |candidate, output| {
        let detail = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let detail = if detail.is_empty() { format!("wrote {} bytes to OS pasteboard", text.len()) } else { detail };
        Ok(OsAdapterStatus::submitted(candidate.program.clone(), detail))
    })
}

fn read_os_pasteboard_with(candidates: &[OsCommandCandidate]) -> Result<OsAdapterStatus, String> {
    run_first_available_candidate(candidates, None, true, "no OS clipboard adapter binary found on PATH", |candidate, output| {
        let text = String::from_utf8(output.stdout).map_err(|err| format!("OS pasteboard returned non-UTF-8 text: {err}"))?;
        let detail = format!("read {} bytes from OS pasteboard", text.len());
        Ok(OsAdapterStatus::read_ok(candidate.program.clone(), detail, Some(text)))
    })
}

fn submit_os_print_bytes_with(candidates: &[OsCommandCandidate], pdf_bytes: &[u8]) -> Result<OsAdapterStatus, String> {
    if !pdf_bytes.starts_with(b"%PDF-") {
        return Err(String::from("print spool payload must start with `%PDF-` signature"));
    }
    run_first_available_candidate(candidates, Some(pdf_bytes), true, "no OS print spooler binary (`lp`/`lpr`) found on PATH", |candidate, output| {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let job_id = (!stdout.is_empty()).then_some(stdout.clone());
        let detail = if stdout.is_empty() { format!("submitted {} PDF bytes to print spool", pdf_bytes.len()) } else { stdout };
        Ok(OsAdapterStatus::submitted(candidate.program.clone(), detail).with_job_id(job_id))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProcessBounds {
    wall_timeout: Duration,
    idle_timeout: Duration,
    max_output_bytes: usize,
}

impl Default for ProcessBounds {
    fn default() -> Self {
        Self { wall_timeout: DEFAULT_WALL_TIMEOUT, idle_timeout: DEFAULT_IDLE_TIMEOUT, max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CandidateOutcome {
    NotFound,
    Completed(ProcessOutput),
}

fn spawn_candidate_with_stdin(candidate: &OsCommandCandidate, stdin_bytes: Option<&[u8]>) -> Result<Option<ProcessOutput>, String> {
    match run_candidate(candidate, stdin_bytes, ProcessBounds::default())? {
        CandidateOutcome::NotFound => Ok(None),
        CandidateOutcome::Completed(output) => Ok(Some(output)),
    }
}

fn spawn_candidate_discard_output(candidate: &OsCommandCandidate, stdin_bytes: Option<&[u8]>) -> Result<Option<ProcessOutput>, String> {
    match run_candidate_with_stdio(candidate, stdin_bytes, ProcessBounds::default(), false)? {
        CandidateOutcome::NotFound => Ok(None),
        CandidateOutcome::Completed(output) => Ok(Some(output)),
    }
}

fn run_candidate(candidate: &OsCommandCandidate, stdin_bytes: Option<&[u8]>, bounds: ProcessBounds) -> Result<CandidateOutcome, String> {
    run_candidate_with_stdio(candidate, stdin_bytes, bounds, true)
}

fn run_candidate_with_stdio(
    candidate: &OsCommandCandidate,
    stdin_bytes: Option<&[u8]>,
    bounds: ProcessBounds,
    capture_output: bool,
) -> Result<CandidateOutcome, String> {
    let mut cmd = ProcessCommand::new(&candidate.program)
        .args(&candidate.args)
        .wall_timeout(bounds.wall_timeout)
        .idle_timeout(bounds.idle_timeout)
        .max_output_bytes(bounds.max_output_bytes);
    if !capture_output {
        cmd = cmd.discard_output();
    }
    if let Some(bytes) = stdin_bytes {
        cmd = cmd.stdin_bytes(bytes);
    }

    let output = match cmd.run() {
        Ok(output) => output,
        Err(PlatformError::ProgramNotFound { .. }) => return Ok(CandidateOutcome::NotFound),
        Err(PlatformError::TimedOut { program, kind, limit_ms }) => {
            return Err(format!("`{program}` timed out after {limit_ms}ms ({kind} deadline exceeded)"));
        }
        Err(PlatformError::OutputLimitExceeded { program, stream, limit_bytes }) => {
            return Err(format!("`{program}` exceeded {stream} output cap of {limit_bytes} bytes"));
        }
        Err(err) => return Err(format!("failed to run `{}`: {err}", candidate.program)),
    };

    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let detail = if stderr.is_empty() { String::from("no stderr output") } else { stderr };
        let status = match output.status_code {
            Some(code) => format!("exit code {code}"),
            None => String::from("signal termination"),
        };
        return Err(format!("`{}` exited with {status}: {detail}", candidate.program));
    }
    Ok(CandidateOutcome::Completed(output))
}

fn os_pasteboard_write_candidates() -> Vec<OsCommandCandidate> {
    #[cfg(target_os = "macos")]
    {
        vec![OsCommandCandidate::new("pbcopy", &[]), OsCommandCandidate::new("/usr/bin/pbcopy", &[])]
    }
    #[cfg(target_os = "windows")]
    {
        vec![
            OsCommandCandidate::new("clip", &[]),
            OsCommandCandidate::new("powershell", &["-NoProfile", "-NonInteractive", "-Command", "$input | Set-Clipboard"]),
        ]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut out = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            out.push(OsCommandCandidate::new("wl-copy", &[]));
        }
        if has_nonempty_env("DISPLAY") {
            out.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard"]));
        }
        out
    }
}

fn os_pasteboard_read_candidates() -> Vec<OsCommandCandidate> {
    #[cfg(target_os = "macos")]
    {
        vec![OsCommandCandidate::new("pbpaste", &[]), OsCommandCandidate::new("/usr/bin/pbpaste", &[])]
    }
    #[cfg(target_os = "windows")]
    {
        vec![OsCommandCandidate::new("powershell", &["-NoProfile", "-NonInteractive", "-Command", "Get-Clipboard"])]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut out = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            out.push(OsCommandCandidate::new("wl-paste", &["--no-newline"]));
        }
        if has_nonempty_env("DISPLAY") {
            out.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-o"]));
        }
        out
    }
}

fn os_print_candidates(printer: Option<&str>, copies: u16) -> Vec<OsCommandCandidate> {
    let clamped_copies = copies.clamp_or_lo(1, 999);
    let copies_str = clamped_copies.to_string();

    let mut lp_args: Vec<String> = Vec::new();
    if let Some(p) = printer {
        lp_args.push(String::from("-d"));
        lp_args.push(p.to_owned());
    }
    if clamped_copies > 1 {
        lp_args.push(String::from("-n"));
        lp_args.push(copies_str.clone());
    }
    let lp = OsCommandCandidate { program: String::from("lp"), args: lp_args };

    let mut lpr_args: Vec<String> = Vec::new();
    if let Some(p) = printer {
        lpr_args.push(String::from("-P"));
        lpr_args.push(p.to_owned());
    }
    if clamped_copies > 1 {
        lpr_args.push(String::from("-#"));
        lpr_args.push(copies_str);
    }
    let lpr = OsCommandCandidate { program: String::from("lpr"), args: lpr_args };

    #[cfg(target_os = "windows")]
    {
        vec![lpr, lp]
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![lp, lpr]
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn has_nonempty_env(key: &str) -> bool {
    std::env::var_os(key).is_some_and(|v| !v.is_empty())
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
mod tests {
    use curvebook_chart::{ChartScene, PointPt, RectPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use super::{
        ClipboardBundle, OsAdapterAvailability, OsCommandCandidate, read_os_pasteboard_with, submit_os_print_bytes_with, submit_os_print_job,
        write_os_clipboard_bundle_with, write_os_pasteboard_with,
    };
    use crate::{PrintJobSpec, PrintSpoolOutput};

    #[test]
    fn os_adapters_handle_missing_tools_and_invalid_inputs_safely() -> Result<(), Box<dyn std::error::Error>> {
        let missing = [OsCommandCandidate::new("curvebook-nonexistent-os-tool-1", &[])];
        let write_unavail = write_os_pasteboard_with(&missing, "hello")?;
        assert!(!write_unavail.available);
        assert_eq!(write_unavail.availability, OsAdapterAvailability::Unavailable);

        let read_unavail = read_os_pasteboard_with(&missing)?;
        assert!(!read_unavail.available);
        assert_eq!(read_unavail.availability, OsAdapterAvailability::Unavailable);
        assert!(read_unavail.text.is_none());

        let print_unavail = submit_os_print_bytes_with(&missing, b"%PDF-1.7\n%%EOF\n")?;
        assert!(!print_unavail.available);
        assert_eq!(print_unavail.availability, OsAdapterAvailability::Unavailable);

        let bad_spool = PrintSpoolOutput { pdf_bytes: b"not-a-pdf".to_vec(), page_count: 0, page_sizes_pt: Vec::new(), scale_percent: 100.0 };
        assert!(submit_os_print_job(&bad_spool, None).is_err());

        let valid_spool = PrintSpoolOutput {
            pdf_bytes: b"%PDF-1.7\n%%EOF\n".to_vec(),
            page_count: 1,
            page_sizes_pt: vec![(100.0, 100.0)],
            scale_percent: PrintJobSpec::default().scale_percent,
        };
        assert!(submit_os_print_job(&valid_spool, Some("-malicious-flag")).is_err());
        assert!(submit_os_print_job(&valid_spool, Some("   ")).is_err());

        #[cfg(unix)]
        {
            let write_fallback = [OsCommandCandidate::new("curvebook-missing-bin", &[]), OsCommandCandidate::new("sh", &["-c", "cat >/dev/null"])];
            let ok_write = write_os_pasteboard_with(&write_fallback, "x\ty\n1\t2\n")?;
            assert!(ok_write.available);
            assert_eq!(ok_write.availability, OsAdapterAvailability::Submitted);

            let read_mock = [OsCommandCandidate::new("printf", &["alpha\tbeta"])];
            let ok_read = read_os_pasteboard_with(&read_mock)?;
            assert!(ok_read.available);
            assert_eq!(ok_read.availability, OsAdapterAvailability::Read);
            assert_eq!(ok_read.text.as_deref(), Some("alpha\tbeta"));

            let print_mock = [OsCommandCandidate::new("sh", &["-c", "cat >/dev/null && printf 'request id is Mock-1'"])];
            let ok_print = submit_os_print_bytes_with(&print_mock, &valid_spool.pdf_bytes)?;
            assert!(ok_print.available);
            assert_eq!(ok_print.availability, OsAdapterAvailability::Submitted);
            assert_eq!(ok_print.job_id.as_deref(), Some("request id is Mock-1"));

            let failing = [OsCommandCandidate::new("sh", &["-c", "echo 'printer offline' >&2; exit 2"])];
            match submit_os_print_bytes_with(&failing, &valid_spool.pdf_bytes) {
                Err(err) => assert!(err.contains("printer offline")),
                Ok(other) => return Err(format!("expected failure status, got {other:?}").into()),
            }
        }
        Ok(())
    }

    #[test]
    fn clipboard_bundle_populates_valid_emf_and_writes_bundle_status() -> Result<(), Box<dyn std::error::Error>> {
        let mut scene = ChartScene::new("s1", "Bundle Test", 200.0, 120.0, None);
        scene.primitives.push(ScenePrimitive::Path {
            path: curvebook_chart::Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(190.0, 110.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
        let bundle = ClipboardBundle::from_scene(&scene, 144)?;
        let emf = bundle.emf_bytes.as_deref().ok_or("missing emf_bytes")?;
        assert!(emf.len() >= 88);
        assert_eq!(&emf[0..4], &1u32.to_le_bytes());
        assert_eq!(&emf[40..44], &0x464D_4520u32.to_le_bytes());
        let tiff = bundle.tiff_bytes.as_deref().ok_or("missing tiff_bytes")?;
        assert!(tiff.starts_with(b"II*\0"), "expected little-endian TIFF header");
        assert!(bundle.available_flavors().contains(&"emf"));
        assert!(bundle.available_flavors().contains(&"tiff"));
        assert!(bundle.html.contains("<img src=\"data:image/png;base64,"), "HTML wrapper must embed PNG img fallback");
        assert!(!bundle.html.contains("<svg "), "HTML wrapper should embed PNG img rather than raw inline <svg> when raster exists");

        #[cfg(unix)]
        {
            let write_mock = [OsCommandCandidate::new("sh", &["-c", "cat >/dev/null"])];
            let status = write_os_clipboard_bundle_with(&write_mock, &bundle, &bundle.svg, &bundle.available_flavors())?;
            assert!(status.available);
            assert!(status.detail.contains("emf"));
            assert!(status.detail.contains("tiff"));

            // AUD-07-13: when no textual representation is provided (`primary_text == ""`), the
            // text-only fallback helper must refuse to overwrite the clipboard with placeholder text.
            let slide_status = write_os_clipboard_bundle_with(&write_mock, &bundle, "", &bundle.available_flavors())?;
            assert!(!slide_status.available);
            assert_eq!(slide_status.availability, OsAdapterAvailability::Unavailable);
        }
        let _ = RectPt::new(0.0, 0.0, 1.0, 1.0);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn os_command_enforces_timeouts_and_output_caps() {
        use std::time::Duration;

        use super::{ProcessBounds, run_candidate};

        let sleepy = OsCommandCandidate::new("sh", &["-c", "sleep 2"]);
        let timeout_bounds = ProcessBounds { wall_timeout: Duration::from_millis(80), idle_timeout: Duration::from_secs(2), max_output_bytes: 4096 };
        let err = run_candidate(&sleepy, None, timeout_bounds).unwrap_err();
        assert!(err.contains("timed out"), "unexpected timeout err: {err}");

        let noisy = OsCommandCandidate::new("sh", &["-c", "yes curvebook_cap_test"]);
        let cap_bounds = ProcessBounds { wall_timeout: Duration::from_secs(2), idle_timeout: Duration::from_secs(2), max_output_bytes: 512 };
        let cap_err = run_candidate(&noisy, None, cap_bounds).unwrap_err();
        assert!(cap_err.contains("output cap"), "unexpected cap err: {cap_err}");

        // GAP-04-01: detached launchers run with `capture_output = false` (`discard_output()`)
        // must not fail on `idle_timeout` while still alive within `wall_timeout`, and must return
        // success immediately when a detached viewer stays alive after the launcher exits 0.
        let slow_launcher = OsCommandCandidate::new("sh", &["-c", "sleep 0.2"]);
        let launcher_bounds = ProcessBounds { wall_timeout: Duration::from_secs(2), idle_timeout: Duration::from_millis(50), max_output_bytes: 4096 };
        let outcome = super::run_candidate_with_stdio(&slow_launcher, None, launcher_bounds, false).expect("discard_output ignores idle_timeout");
        assert!(matches!(outcome, super::CandidateOutcome::Completed(ref out) if out.success));
    }

    #[test]
    fn build_cf_html_payload_computes_exact_utf8_byte_offsets() {
        let frag = "<b>IC<sub>50</sub> αβγ 日本語</b>";
        let payload = super::build_cf_html_payload(frag);
        assert!(payload.starts_with("Version:0.9\r\n"));

        let parse_offset = |label: &str| -> usize {
            let line = payload.lines().find(|l| l.starts_with(label)).unwrap_or_else(|| panic!("missing {label}"));
            let digits = line.trim_start_matches(label).trim();
            assert_eq!(digits.len(), 10, "expected 10-digit zero-padded offset for {label}, got {digits:?}");
            digits.parse::<usize>().expect("valid usize offset")
        };

        let start_html = parse_offset("StartHTML:");
        let end_html = parse_offset("EndHTML:");
        let start_frag = parse_offset("StartFragment:");
        let end_frag = parse_offset("EndFragment:");

        assert_eq!(end_html, payload.len());
        let html_slice = payload.get(start_html..end_html).expect("valid StartHTML..EndHTML");
        assert!(html_slice.starts_with("<!DOCTYPE html>"));
        assert!(html_slice.ends_with("</html>"));
        assert_eq!(payload.get(start_frag..end_frag), Some(frag));

        let wrapped_doc = "<!DOCTYPE html><html><head></head><body><div>α</div></body></html>";
        let wrapped_cf = super::build_cf_html_payload(wrapped_doc);
        let ws = wrapped_cf
            .lines()
            .find(|l| l.starts_with("StartFragment:"))
            .and_then(|l| l.trim_start_matches("StartFragment:").trim().parse::<usize>().ok())
            .expect("StartFragment");
        let we = wrapped_cf
            .lines()
            .find(|l| l.starts_with("EndFragment:"))
            .and_then(|l| l.trim_start_matches("EndFragment:").trim().parse::<usize>().ok())
            .expect("EndFragment");
        assert_eq!(wrapped_cf.get(ws..we), Some("<div>α</div>"));
    }

    #[test]
    fn printer_discovery_parsers_and_print_preview_staging_are_clean() {
        let lp_sample = "\
lpstat: warning
Laser_Lab_01 accepting requests since Mon Nov 14 10:00:00 2026
PDF_Printer accepting requests since Mon Nov 14 10:00:00 2026
Laser_Lab_01 accepting requests since Mon Nov 14 10:00:00 2026
-badflag accepting requests
";
        assert_eq!(super::parse_lpstat_printers(lp_sample), vec!["Laser_Lab_01", "PDF_Printer"]);
        assert_eq!(
            super::parse_windows_printers("Microsoft Print to PDF\r\nCanon Pro\r\nMicrosoft Print to PDF\r\n"),
            vec!["Microsoft Print to PDF", "Canon Pro"]
        );
        assert_eq!(super::sanitize_print_title("  ../../Figure 1 (Final).pdf  "), "Figure-1-Final-pdf");

        let _ = super::discover_os_printers();

        let bad_spool = PrintSpoolOutput { pdf_bytes: b"bad".to_vec(), page_count: 1, page_sizes_pt: vec![(612.0, 792.0)], scale_percent: 100.0 };
        assert!(super::open_os_print_preview_dialog(&bad_spool).is_err());
        assert!(super::open_os_system_print_dialog_titled(&bad_spool, "Bad", false).is_err());

        let valid_spool = PrintSpoolOutput {
            pdf_bytes: b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n".to_vec(),
            page_count: 1,
            page_sizes_pt: vec![(612.0, 792.0)],
            scale_percent: 100.0,
        };
        if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
            let status = super::open_os_print_preview_dialog_titled(&valid_spool, "Dose Response Figure").expect("stage print preview");
            assert_eq!(status.availability, OsAdapterAvailability::Unavailable);
            assert!(status.detail.contains("Dose-Response-Figure.pdf"));

            let sys_status = super::open_os_system_print_dialog_titled(&valid_spool, "Dose Response Figure", false).expect("stage system print");
            assert_eq!(sys_status.availability, OsAdapterAvailability::Unavailable);
            assert_eq!(sys_status.backend, "os-print-dialog");
            assert!(sys_status.detail.contains("Dose-Response-Figure.pdf"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn r1_s11_08_write_os_pasteboard_with_does_not_wait_on_backgrounded_child_stdio() -> Result<(), String> {
        let candidates =
            [OsCommandCandidate { program: String::from("sh"), args: vec![String::from("-c"), String::from("cat >/dev/null; (sleep 5) &")] }];
        let start = std::time::Instant::now();
        let status = super::write_os_pasteboard_with(&candidates, "hello clipboard")?;
        let elapsed = start.elapsed();
        if status.availability != OsAdapterAvailability::Submitted {
            return Err(format!("expected Submitted status, got {:?}", status));
        }
        if elapsed >= std::time::Duration::from_secs(2) {
            return Err(format!("pasteboard write blocked {elapsed:?} waiting for backgrounded child"));
        }
        Ok(())
    }

    #[test]
    fn r2_s10_11_12_stage_dir_guard_and_windows_ps1_preview_launcher() -> Result<(), String> {
        let root = std::env::temp_dir().join(format!("curvebook-r2s10-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
        let d1_path = {
            let g1 = super::StageDirGuard::create_in(&root, "r2s10")?;
            let g2 = super::StageDirGuard::create_in(&root, "r2s10")?;
            if g1.path() == g2.path() {
                return Err(String::from("expected distinct randomized staging directories"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(g1.path()).map_err(|e| format!("stat: {e}"))?.permissions().mode() & 0o777;
                if mode != 0o700 {
                    return Err(format!("expected 0o700 mode on staging dir, got {mode:o}"));
                }
            }
            let pdf = g1.path().join("figure.pdf");
            let cand = super::build_windows_preview_candidate(g1.path(), &pdf)?;
            if cand.program != "powershell" || !cand.args.windows(2).any(|w| w[0] == "-File" && w[1].ends_with("open_preview.ps1")) {
                return Err(format!("expected -File open_preview.ps1 launcher, got {:?}", cand.args));
            }
            if cand.args.iter().any(|a| a == "-Command" || a.contains("$args[0]")) {
                return Err(format!("unexpected -Command string interpolation in {:?}", cand.args));
            }
            let ps1 = std::fs::read_to_string(g1.path().join("open_preview.ps1")).map_err(|e| format!("read ps1: {e}"))?;
            if !ps1.contains("param(") || !ps1.contains("-FilePath $PdfPath") {
                return Err(format!("unexpected open_preview.ps1 content: {ps1}"));
            }
            g1.path().to_path_buf()
        };
        if d1_path.exists() {
            return Err(format!("StageDirGuard did not remove '{}' on drop", d1_path.display()));
        }
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn rv53_sanitize_print_title_preserves_unicode_and_guards_traversal_and_reserved_stems() {
        assert_eq!(super::sanitize_print_title("数据"), "数据");
        assert_eq!(super::sanitize_print_title("图表"), "图表");
        assert_ne!(super::sanitize_print_title("数据"), super::sanitize_print_title("图表"));
        assert_eq!(super::sanitize_print_title("График доза"), "График-доза");
        assert_eq!(super::sanitize_print_title("منحنى الاستجابة"), "منحنى-الاستجابة");
        assert_eq!(super::sanitize_print_title("עקומת מינון"), "עקומת-מינון");
        assert_eq!(super::sanitize_print_title("../foo"), "foo");
        assert_eq!(super::sanitize_print_title("..\\..\\foo:bar*baz?\0"), "foo-bar-baz");
        assert_eq!(super::sanitize_print_title("CON"), "_CON");
        assert_eq!(super::sanitize_print_title("con"), "_con");
        assert_eq!(super::sanitize_print_title("LPT1"), "_LPT1");
        assert_eq!(super::sanitize_print_title("COM9..."), "_COM9");
        assert_eq!(super::sanitize_print_title("   ///...   "), "curvebook-print");

        let long_cjk = "数据图表".repeat(40);
        let capped = super::sanitize_print_title(&long_cjk);
        assert!(capped.chars().count() <= 64 && capped.len() <= 120 && !capped.is_empty());
    }

    #[test]
    fn validate_github_issue_url_accepts_only_exact_feedback_chooser_url() {
        assert!(super::validate_github_issue_url(super::GITHUB_FEEDBACK_URL).is_ok());
        for bad in [
            "",
            "http://github.com/HauserGroup/curvebook/issues/new/choose",
            "https://github.com/HauserGroup/curvebook/issues/new",
            "https://github.com/HauserGroup/curvebook/issues/new?template=bug_report.yml",
            "https://github.com/HauserGroup/curvebook/issues/new/choose?template=bug_report.yml",
            "https://github.com/HauserGroup/curvebook/issues/new/choose/",
            "https://github.com/HauserGroup/curvebook/issues/new/choose#frag",
            "https://github.com/HauserGroup/curvebook/issues/new/choose.evil.example/",
            "https://github.com/other/repo/issues/new/choose",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(super::validate_github_issue_url(bad).is_err(), "expected `{bad}` to be rejected");
        }
    }

    #[test]
    fn url_opener_enforces_github_allowlist_and_guards_headless_launch() -> Result<(), String> {
        use super::{GITHUB_FEEDBACK_URL, OsAdapterAvailability, PlatformUrlOpener, StubPlatformUrlOpener, SystemPlatformUrlOpener};

        let stub = StubPlatformUrlOpener::new();
        assert!(stub.open_external_url("https://example.com/evil").is_err());
        assert!(stub.open_external_url("https://github.com/HauserGroup/curvebook/issues/new?template=bug_report.yml&title=Test").is_err());
        assert!(stub.open_external_url("https://github.com/HauserGroup/curvebook/issues/new/choose?template=bug_report.yml").is_err());
        assert!(stub.captured_urls().is_empty());

        let status = stub.open_external_url(GITHUB_FEEDBACK_URL)?;
        assert!(status.available);
        assert_eq!(status.availability, OsAdapterAvailability::Submitted);
        assert_eq!(stub.last_url().as_deref(), Some(GITHUB_FEEDBACK_URL));

        let repo_status = stub.open_external_url(curvebook_doc::CURVEBOOK_CITATION.repository_url)?;
        assert!(repo_status.available);
        assert_eq!(stub.last_url().as_deref(), Some(curvebook_doc::CURVEBOOK_CITATION.repository_url));
        assert!(stub.open_external_url("https://doi.org/10.5281/zenodo.9999999").is_err());
        assert!(super::validate_external_url_with_doi("https://doi.org/10.5281/zenodo.1234567", Some("10.5281/zenodo.1234567")).is_ok());
        assert!(super::validate_external_url_with_doi("https://doi.org/10.5281/zenodo.9999999", Some("10.5281/zenodo.1234567")).is_err());
        assert!(super::validate_external_url_with_doi("https://doi.org/10.5281/zenodo.1234567?x=1", Some("10.5281/zenodo.1234567")).is_err());

        let guarded = SystemPlatformUrlOpener::guarded();
        assert!(guarded.open_external_url("javascript:alert(1)").is_err());
        if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
            let guarded_status = guarded.open_external_url(GITHUB_FEEDBACK_URL)?;
            assert!(!guarded_status.available);
            assert_eq!(guarded_status.availability, OsAdapterAvailability::Unavailable);
            assert!(!guarded_status.detail.contains("Markdown"));
        }

        {
            let root = std::env::temp_dir().join(format!("curvebook-url-ps1-test-{}", std::process::id()));
            std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
            let dir = super::StageDirGuard::create_in(&root, "url")?;
            let cand = super::build_windows_url_opener_candidate(dir.path())?;
            assert_eq!(cand.program, "powershell");
            let ps1 = std::fs::read_to_string(dir.path().join("open_url.ps1")).map_err(|e| format!("read ps1: {e}"))?;
            assert!(ps1.contains("[Console]::In.ReadToEnd()"));
            assert!(ps1.contains("Start-Process -FilePath $url"));
            drop(dir);
            let _ = std::fs::remove_dir_all(&root);
        }
        Ok(())
    }

    #[test]
    fn os_print_candidates_forward_copies_and_empty_clipboard_fallback_is_unavailable() -> Result<(), String> {
        // AUD-07-12: copy count > 1 adds `-n <copies>` to lp and `-# <copies>` to lpr, clamped to 1..=999.
        let cands = super::os_print_candidates(Some("LabPrinter"), 4);
        let lp = cands.iter().find(|c| c.program == "lp").ok_or("missing lp candidate")?;
        assert_eq!(lp.args, vec!["-d", "LabPrinter", "-n", "4"]);
        let lpr = cands.iter().find(|c| c.program == "lpr").ok_or("missing lpr candidate")?;
        assert_eq!(lpr.args, vec!["-P", "LabPrinter", "-#", "4"]);

        let single = super::os_print_candidates(None, 1);
        let lp1 = single.iter().find(|c| c.program == "lp").ok_or("missing lp single")?;
        assert!(lp1.args.is_empty(), "single copy must omit -n flag");
        let lpr1 = single.iter().find(|c| c.program == "lpr").ok_or("missing lpr single")?;
        assert!(lpr1.args.is_empty(), "single copy must omit -# flag");

        let clamped = super::os_print_candidates(None, 5000);
        let lp_max = clamped.iter().find(|c| c.program == "lp").ok_or("missing lp max")?;
        assert_eq!(lp_max.args, vec!["-n", "999"]);

        // AUD-07-13: write_os_clipboard_bundle_with refuses placeholder text when primary_text is empty.
        let bundle = super::ClipboardBundle {
            pdf_bytes: Vec::new(),
            svg: String::new(),
            html: String::new(),
            png_bytes: vec![0x89, b'P', b'N', b'G'],
            tiff_bytes: None,
            emf_bytes: None,
            width_pt: 100.0,
            height_pt: 80.0,
            width_px: 100,
            height_px: 80,
            dpi: 72,
        };
        let status = super::write_os_clipboard_bundle_with(&[], &bundle, "", &["png"])?;
        assert!(!status.available);
        assert_eq!(status.availability, super::OsAdapterAvailability::Unavailable);
        assert!(!status.detail.contains("curvebook-figure"));

        // PR121-02: wide scene at 300 DPI scales uniformly via RenderTargetSpec::from_scene_capped
        // and reports the effective DPI rather than distorting the aspect ratio.
        let wide_scene = curvebook_chart::ChartScene::new("g-wide", "Wide", 2048.0, 144.0, None);
        let wide_bundle = super::ClipboardBundle::from_scene(&wide_scene, 300)?;
        assert_eq!(wide_bundle.width_px, 8192);
        assert_eq!(wide_bundle.height_px, 576);
        assert_eq!(wide_bundle.dpi, 288);
        Ok(())
    }

    #[test]
    fn stale_stage_dir_cleanup_sweeps_both_print_preview_and_print_dialog() -> Result<(), String> {
        let root = std::env::temp_dir().join(format!("curvebook-stale-sweep-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;

        let fresh_preview = super::StageDirGuard::create_in(&root, "print-preview")?;
        let fresh_dialog = super::StageDirGuard::create_in(&root, "print-dialog")?;
        let fresh_preview_path = fresh_preview.path().to_path_buf();
        let fresh_dialog_path = fresh_dialog.path().to_path_buf();

        // Both fresh dirs must survive stale sweeps.
        super::cleanup_stale_stage_dirs(&root, "print-preview");
        super::cleanup_stale_stage_dirs(&root, "print-dialog");
        assert!(fresh_preview_path.is_dir(), "fresh print-preview dir must remain readable");
        assert!(fresh_dialog_path.is_dir(), "fresh print-dialog dir must remain readable");

        // Verify `StageDirGuard::create("print-dialog")` uses the same retention sweep policy
        // as `print-preview` without failing.
        let live_dialog = super::StageDirGuard::create("print-dialog")?;
        assert!(live_dialog.path().is_dir());
        drop(live_dialog);

        drop(fresh_preview);
        drop(fresh_dialog);
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn xdg_print_portal_handles_success_cancellation_and_failure_responses() -> Result<(), String> {
        struct MockPortal {
            response_code: Option<u32>,
            subscribed_path: Option<String>,
            subscribed_before_print: bool,
            print_called: bool,
            awaited_response: bool,
        }
        impl super::XdgPrintPortalAdapter for MockPortal {
            fn sender_segment(&self) -> String {
                String::from("1_42")
            }
            fn subscribe_response(&mut self, request_path: &str) -> bool {
                self.subscribed_path = Some(request_path.to_owned());
                self.subscribed_before_print = !self.print_called;
                true
            }
            fn call_print(&mut self, _pdf_file: &std::fs::File, _title: &str, handle_token: &str) -> Option<String> {
                self.print_called = true;
                Some(format!("/org/freedesktop/portal/desktop/request/1_42/{handle_token}"))
            }
            fn await_response(&mut self, actual_handle_path: &str, predicted_path: &str) -> Option<u32> {
                assert_eq!(actual_handle_path, predicted_path);
                assert_eq!(self.subscribed_path.as_deref(), Some(predicted_path));
                self.awaited_response = true;
                self.response_code
            }
        }

        let root = std::env::temp_dir().join(format!("curvebook-xdg-portal-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
        let pdf_path = root.join("sample.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.4\n%%EOF\n").map_err(|e| format!("write pdf: {e}"))?;

        for (response_code, expected_avail) in [
            (Some(0_u32), Some(super::OsAdapterAvailability::Submitted)),
            (Some(1_u32), Some(super::OsAdapterAvailability::Cancelled)),
            (Some(2_u32), None),
            (None, None),
        ] {
            let mut portal =
                MockPortal { response_code, subscribed_path: None, subscribed_before_print: false, print_called: false, awaited_response: false };
            let status = super::try_open_xdg_print_portal_with(&mut portal, &pdf_path, "Assay Figure");
            assert!(portal.subscribed_before_print, "must subscribe to Request.Response before calling Print");
            assert!(portal.print_called, "must call Print");
            assert!(portal.awaited_response, "must keep portal session alive through Request.Response");
            assert_eq!(
                status.as_ref().map(|s| s.availability),
                expected_avail,
                "portal response_code={response_code:?} produced unexpected status: {status:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    }

    #[test]
    fn clipboard_bundle_from_scene_with_flavors_encodes_only_requested_formats() -> Result<(), String> {
        let scene = ChartScene::new("flavor-test", "Flavor Selective", 120.0, 80.0, None);

        let png_only = ClipboardBundle::from_scene_with_flavors(
            &scene,
            144,
            super::ClipboardFlavors { pdf: false, svg: false, html: false, png: true, tiff: false, emf: false },
        )?;
        assert_eq!(png_only.available_flavors(), vec!["png"]);
        assert!(png_only.pdf_bytes.is_empty());
        assert!(png_only.svg.is_empty());
        assert!(png_only.html.is_empty());
        assert!(png_only.tiff_bytes.is_none());
        assert!(png_only.emf_bytes.is_none());
        assert!(png_only.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        let platform = ClipboardBundle::from_scene_for_platform(&scene, 144)?;
        #[cfg(target_os = "macos")]
        {
            assert!(!platform.pdf_bytes.is_empty());
            assert!(platform.tiff_bytes.is_some());
            assert!(platform.emf_bytes.is_none());
        }
        #[cfg(target_os = "windows")]
        {
            assert!(platform.pdf_bytes.is_empty());
            assert!(platform.tiff_bytes.is_none());
            assert!(platform.emf_bytes.is_some());
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            assert!(!platform.png_bytes.is_empty());
            assert!(!platform.pdf_bytes.is_empty());
            assert!(!platform.svg.is_empty());
            assert!(platform.html.is_empty());
            assert!(platform.tiff_bytes.is_none());
            assert!(platform.emf_bytes.is_none());
        }
        Ok(())
    }
}
