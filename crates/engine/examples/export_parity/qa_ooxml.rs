//! Headless LibreOffice OOXML (`.pptx` and `.docx`) interoperability verifier (`R10.24` / `R17.9`).
//!
//! Converts every generated `.pptx` and `.docx` artifact to PDF via
//! `libreoffice --headless --convert-to pdf`, renders each page via `pdftoppm -png`,
//! checks expected slide/page counts, verifies non-blank raster content on every page,
//! and validates extracted PDF text for multi-section `.docx`/`.pptx` reports.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use curvebook_platform::process::ProcessCommand;
use serde::{Deserialize, Serialize};

use super::manifest::{Manifest, ManifestEntry};

const LIBREOFFICE_TIMEOUT: Duration = Duration::from_secs(120);
const TOOL_PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const PDFTOPPM_TIMEOUT: Duration = Duration::from_secs(60);
const PDFTOTEXT_TIMEOUT: Duration = Duration::from_secs(30);
const RENDER_DPI: &str = "150";

const MIN_PDF_BYTES: usize = 1024;
const MIN_PNG_BYTES: usize = 1024;
const MIN_IMAGE_DIM_PX: u32 = 200;
const WHITE_CHANNEL_THRESHOLD: u8 = 245;
const DARK_CHANNEL_THRESHOLD: u8 = 200;

static QA_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageRasterStats {
    pub page_index: usize,
    pub png_bytes: usize,
    pub width_px: u32,
    pub height_px: u32,
    pub non_white_pixels: u64,
    pub dark_pixels: u64,
    pub non_white_ratio: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OoxmlQaExpectation {
    pub expected_exact_pages: Option<usize>,
    pub min_pages: usize,
    pub max_pages: usize,
    pub min_per_page_non_white_pixels: u64,
    pub min_per_page_non_white_ratio: f64,
    pub min_peak_non_white_ratio: f64,
    pub required_text_snippets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OoxmlEntryQaReport {
    pub fixture: String,
    pub mode: String,
    pub relative_path: String,
    pub passed: bool,
    pub expected_pages: String,
    pub rendered_pages: usize,
    pub pdf_bytes: usize,
    pub min_non_white_pct: Option<f64>,
    pub max_non_white_pct: Option<f64>,
    pub pages: Vec<PageRasterStats>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OoxmlQaReport {
    pub libreoffice_version: String,
    pub passed: bool,
    pub total_entries: usize,
    pub passed_entries: usize,
    pub entries: Vec<OoxmlEntryQaReport>,
}

impl OoxmlQaReport {
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("### OOXML LibreOffice Interoperability QA (`.pptx` & `.docx`)\n\n");
        out.push_str(&format!("- Tool: `{}`\n", self.libreoffice_version));
        out.push_str(&format!(
            "- Status: **{}** ({}/{} passed)\n\n",
            if self.passed { "PASS" } else { "FAIL" },
            self.passed_entries,
            self.total_entries
        ));
        out.push_str("| Fixture | Mode | Status | Pages (Rendered / Expected) | PDF Size | Min / Max Ink % | Error |\n");
        out.push_str("|---|---|---|---|---|---|---|\n");
        for e in &self.entries {
            let status = if e.passed { "PASS" } else { "FAIL" };
            let ink = match (e.min_non_white_pct, e.max_non_white_pct) {
                (Some(lo), Some(hi)) => format!("{lo:.2}% / {hi:.2}%"),
                _ => String::from("-"),
            };
            let err = e.error.as_deref().unwrap_or("-").replace('|', "\\|").replace('\n', " ");
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} / {} | {} B | {} | {} |\n",
                e.fixture, e.mode, status, e.rendered_pages, e.expected_pages, e.pdf_bytes, ink, err
            ));
        }
        out
    }
}

pub fn is_ooxml_mode(mode: &str) -> bool {
    matches!(mode, "pptx_svg" | "pptx_emf" | "docx_svg" | "docx_emf")
}

pub fn expectation_for_entry(entry: &ManifestEntry) -> OoxmlQaExpectation {
    let is_pptx = entry.mode.starts_with("pptx_");
    let is_multipage = entry.fixture == "multipage_layout";
    if is_pptx {
        let exact = entry.page_count.max(if is_multipage { 3 } else { 1 });
        let required_text_snippets = if is_multipage { vec![String::from("Layout Page 1"), String::from("Layout Page 2")] } else { Vec::new() };
        OoxmlQaExpectation {
            expected_exact_pages: Some(exact),
            min_pages: exact,
            max_pages: exact,
            min_per_page_non_white_pixels: 2_000,
            min_per_page_non_white_ratio: 0.003,
            min_peak_non_white_ratio: 0.006,
            required_text_snippets,
        }
    } else {
        let min_pages = if is_multipage { 2 } else { 1 };
        let required_text_snippets = if is_multipage {
            vec![
                String::from("multipage_layout"),
                String::from("Figure 1"),
                String::from("Figure 2"),
                String::from("Statistical Methods"),
                String::from("Vmax"),
                String::from("Km"),
            ]
        } else {
            vec![String::from("xy_scientific"), String::from("Figure 1")]
        };
        OoxmlQaExpectation {
            expected_exact_pages: None,
            min_pages,
            max_pages: 16,
            min_per_page_non_white_pixels: 500,
            min_per_page_non_white_ratio: 0.0005,
            min_peak_non_white_ratio: 0.004,
            required_text_snippets,
        }
    }
}

fn format_expected_pages(exp: &OoxmlQaExpectation) -> String {
    match exp.expected_exact_pages {
        Some(n) => format!("{n}"),
        None => format!("{}..={}", exp.min_pages, exp.max_pages),
    }
}

/// Analyze a rendered PNG page and reject tiny/corrupt outputs.
pub fn analyze_rendered_png(page_index: usize, png_bytes: &[u8]) -> Result<PageRasterStats, String> {
    if png_bytes.len() < MIN_PNG_BYTES {
        return Err(format!("page {page_index} PNG is too small ({} B < {MIN_PNG_BYTES} B)", png_bytes.len()));
    }
    let img = image::load_from_memory(png_bytes).map_err(|e| format!("failed to decode page {page_index} PNG: {e}"))?;
    let rgba = img.to_rgba8();
    let (width_px, height_px) = rgba.dimensions();
    if width_px < MIN_IMAGE_DIM_PX || height_px < MIN_IMAGE_DIM_PX {
        return Err(format!("page {page_index} dimensions {width_px}x{height_px} are below minimum {MIN_IMAGE_DIM_PX}x{MIN_IMAGE_DIM_PX}"));
    }

    let total_pixels = u64::from(width_px).saturating_mul(u64::from(height_px)).max(1);
    let mut non_white_pixels: u64 = 0;
    let mut dark_pixels: u64 = 0;
    for px in rgba.pixels() {
        let r = px.0[0];
        let g = px.0[1];
        let b = px.0[2];
        let a = px.0[3];
        if a > 0 && (r < WHITE_CHANNEL_THRESHOLD || g < WHITE_CHANNEL_THRESHOLD || b < WHITE_CHANNEL_THRESHOLD) {
            non_white_pixels = non_white_pixels.saturating_add(1);
            if r < DARK_CHANNEL_THRESHOLD || g < DARK_CHANNEL_THRESHOLD || b < DARK_CHANNEL_THRESHOLD {
                dark_pixels = dark_pixels.saturating_add(1);
            }
        }
    }
    let non_white_ratio = (non_white_pixels as f64) / (total_pixels as f64);
    Ok(PageRasterStats { page_index, png_bytes: png_bytes.len(), width_px, height_px, non_white_pixels, dark_pixels, non_white_ratio })
}

/// Validate page count and non-blank ink statistics across all rendered pages.
pub fn validate_page_stats(pages: &[PageRasterStats], exp: &OoxmlQaExpectation) -> Result<(), String> {
    let count = pages.len();
    if let Some(exact) = exp.expected_exact_pages {
        if count != exact {
            return Err(format!("rendered page/slide count {count} does not match expected exact count {exact}"));
        }
    } else if count < exp.min_pages || count > exp.max_pages {
        return Err(format!("rendered page count {count} is outside expected range {}..={}", exp.min_pages, exp.max_pages));
    }

    let mut peak_ratio = 0.0_f64;
    for page in pages {
        if page.non_white_pixels < exp.min_per_page_non_white_pixels || page.non_white_ratio < exp.min_per_page_non_white_ratio {
            return Err(format!(
                "page {} appears blank ({} non-white px, {:.4}% < min {} px / {:.4}%)",
                page.page_index,
                page.non_white_pixels,
                page.non_white_ratio * 100.0,
                exp.min_per_page_non_white_pixels,
                exp.min_per_page_non_white_ratio * 100.0
            ));
        }
        if page.non_white_ratio > peak_ratio {
            peak_ratio = page.non_white_ratio;
        }
    }

    if peak_ratio < exp.min_peak_non_white_ratio {
        return Err(format!(
            "peak page ink {:.4}% is below required figure threshold {:.4}% (embedded figures may be missing)",
            peak_ratio * 100.0,
            exp.min_peak_non_white_ratio * 100.0
        ));
    }
    Ok(())
}

/// Verify extracted PDF text contains all required snippets (whitespace-normalized).
pub fn check_required_text(extracted_text: &str, required_snippets: &[String]) -> Result<(), String> {
    if required_snippets.is_empty() {
        return Ok(());
    }
    let normalized = extracted_text.split_whitespace().collect::<Vec<&str>>().join(" ");
    for snippet in required_snippets {
        let needle = snippet.split_whitespace().collect::<Vec<&str>>().join(" ");
        if !normalized.contains(&needle) {
            return Err(format!("expected text snippet `{snippet}` not found in LibreOffice-converted PDF text"));
        }
    }
    Ok(())
}

/// Sort `pdftoppm` output files numerically by their trailing `-<page>.png` number.
pub fn sort_pdftoppm_pages(paths: &mut [PathBuf]) {
    paths.sort_by(|a, b| {
        let parse_num = |p: &Path| -> u64 {
            p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.rsplit('-').next()).and_then(|n| n.parse::<u64>().ok()).unwrap_or(u64::MAX)
        };
        parse_num(a).cmp(&parse_num(b)).then_with(|| a.cmp(b))
    });
}

fn make_qa_temp_dir(label: &str) -> Result<PathBuf, String> {
    let seq = QA_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cb-ooxml-qa-{label}-{}-{seq}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create temp dir {}: {e}", dir.display()))?;
    Ok(dir)
}

fn probe_libreoffice() -> Result<(String, String), String> {
    for bin in ["libreoffice", "soffice"] {
        if let Ok(out) = ProcessCommand::new(bin).arg("--version").wall_timeout(TOOL_PROBE_TIMEOUT).idle_timeout(TOOL_PROBE_TIMEOUT).run()
            && out.success
        {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            let display = if ver.is_empty() { bin.to_owned() } else { ver };
            return Ok((bin.to_owned(), display));
        }
    }
    Err(String::from("LibreOffice (`libreoffice` or `soffice`) is not installed or failed `--version`"))
}

fn probe_tool(tool: &str) -> Result<(), String> {
    let out = ProcessCommand::new(tool)
        .arg("-v")
        .wall_timeout(TOOL_PROBE_TIMEOUT)
        .idle_timeout(TOOL_PROBE_TIMEOUT)
        .run()
        .map_err(|e| format!("required tool `{tool}` unavailable: {e}"))?;
    if !out.success {
        return Err(format!("required tool `{tool}` failed `-v` probe"));
    }
    Ok(())
}

fn path_to_file_uri(path: &Path) -> Result<String, String> {
    let abs =
        if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().map_err(|e| format!("failed to resolve cwd: {e}"))?.join(path) };
    let raw = abs.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len().saturating_add(16));
    encoded.push_str("file://");
    if !raw.starts_with('/') {
        encoded.push('/');
    }
    for b in raw.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b':');
        if safe {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(encoded)
}

fn convert_ooxml_to_pdf(lo_bin: &str, input_path: &Path, work_dir: &Path) -> Result<PathBuf, String> {
    let profile_dir = work_dir.join("lo-profile");
    let pdf_dir = work_dir.join("pdf-out");
    fs::create_dir_all(&profile_dir).map_err(|e| format!("failed to create {}: {e}", profile_dir.display()))?;
    fs::create_dir_all(&pdf_dir).map_err(|e| format!("failed to create {}: {e}", pdf_dir.display()))?;

    let profile_uri = path_to_file_uri(&profile_dir)?;
    let out = ProcessCommand::new(lo_bin)
        .arg("--headless")
        .arg("--norestore")
        .arg("--nofirststartwizard")
        .arg(format!("-env:UserInstallation={profile_uri}"))
        .arg("--convert-to")
        .arg("pdf")
        .arg("--outdir")
        .arg(pdf_dir.to_string_lossy())
        .arg(input_path.to_string_lossy())
        .env("HOME", profile_dir.to_string_lossy())
        .env("XDG_CONFIG_HOME", profile_dir.to_string_lossy())
        .env("SAL_USE_VCLPLUGIN", "svp")
        .wall_timeout(LIBREOFFICE_TIMEOUT)
        .idle_timeout(LIBREOFFICE_TIMEOUT)
        .run()
        .map_err(|e| format!("failed to run `{lo_bin}` on {}: {e}", input_path.display()))?;

    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "`{lo_bin}` exited with {:?} on {} (stdout: {}, stderr: {})",
            out.status_code,
            input_path.display(),
            stdout.trim(),
            stderr.trim()
        ));
    }

    let stem = input_path.file_stem().and_then(|s| s.to_str()).ok_or_else(|| format!("invalid file stem for {}", input_path.display()))?;
    let pdf_path = pdf_dir.join(format!("{stem}.pdf"));
    if !pdf_path.is_file() {
        return Err(format!("`{lo_bin}` succeeded but expected PDF {} was not created", pdf_path.display()));
    }
    Ok(pdf_path)
}

fn render_pdf_pages(pdf_path: &Path, png_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(png_dir).map_err(|e| format!("failed to create {}: {e}", png_dir.display()))?;
    let prefix = png_dir.join("page");
    let out = ProcessCommand::new("pdftoppm")
        .arg("-png")
        .arg("-r")
        .arg(RENDER_DPI)
        .arg(pdf_path.to_string_lossy())
        .arg(prefix.to_string_lossy())
        .wall_timeout(PDFTOPPM_TIMEOUT)
        .idle_timeout(PDFTOPPM_TIMEOUT)
        .run()
        .map_err(|e| format!("failed to run pdftoppm on {}: {e}", pdf_path.display()))?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("pdftoppm failed on {} (exit {:?}): {}", pdf_path.display(), out.status_code, stderr.trim()));
    }

    let mut pages = Vec::new();
    let entries = fs::read_dir(png_dir).map_err(|e| format!("failed to read {}: {e}", png_dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("dir entry error: {e}"))?.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with("page-")
            && name.ends_with(".png")
        {
            pages.push(path);
        }
    }
    sort_pdftoppm_pages(&mut pages);
    Ok(pages)
}

fn extract_pdf_text(pdf_path: &Path) -> Result<String, String> {
    let out = ProcessCommand::new("pdftotext")
        .arg(pdf_path.to_string_lossy())
        .arg("-")
        .wall_timeout(PDFTOTEXT_TIMEOUT)
        .idle_timeout(PDFTOTEXT_TIMEOUT)
        .run()
        .map_err(|e| format!("failed to run pdftotext on {}: {e}", pdf_path.display()))?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("pdftotext failed on {} (exit {:?}): {}", pdf_path.display(), out.status_code, stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn verify_one_ooxml_entry(lo_bin: &str, dir: &Path, entry: &ManifestEntry, render_dir: Option<&Path>) -> OoxmlEntryQaReport {
    let exp = expectation_for_entry(entry);
    let expected_pages = format_expected_pages(&exp);
    let input_path = dir.join(&entry.relative_path);

    let tmp_dir = match make_qa_temp_dir(&format!("{}-{}", entry.fixture, entry.mode)) {
        Ok(d) => d,
        Err(err) => {
            return OoxmlEntryQaReport {
                fixture: entry.fixture.clone(),
                mode: entry.mode.clone(),
                relative_path: entry.relative_path.clone(),
                passed: false,
                expected_pages,
                rendered_pages: 0,
                pdf_bytes: 0,
                min_non_white_pct: None,
                max_non_white_pct: None,
                pages: Vec::new(),
                error: Some(err),
            };
        }
    };

    let mut pdf_bytes_len = 0usize;
    let mut page_stats: Vec<PageRasterStats> = Vec::new();

    let result = (|| -> Result<(), String> {
        if !input_path.is_file() {
            return Err(format!("OOXML artifact missing at {}", input_path.display()));
        }
        let pdf_path = convert_ooxml_to_pdf(lo_bin, &input_path, &tmp_dir)?;
        let pdf_bytes = fs::read(&pdf_path).map_err(|e| format!("failed to read {}: {e}", pdf_path.display()))?;
        pdf_bytes_len = pdf_bytes.len();
        if pdf_bytes_len < MIN_PDF_BYTES || !pdf_bytes.starts_with(b"%PDF-") {
            return Err(format!("converted PDF {} is invalid or too small ({pdf_bytes_len} B)", pdf_path.display()));
        }

        let png_dir = tmp_dir.join("png-out");
        let page_paths = render_pdf_pages(&pdf_path, &png_dir)?;
        for (idx, png_path) in page_paths.iter().enumerate() {
            let png_bytes = fs::read(png_path).map_err(|e| format!("failed to read {}: {e}", png_path.display()))?;
            let stats = analyze_rendered_png(idx + 1, &png_bytes)?;
            page_stats.push(stats);

            if let Some(save_root) = render_dir {
                let dst_dir = save_root.join(&entry.fixture).join(&entry.mode);
                fs::create_dir_all(&dst_dir).map_err(|e| format!("failed to create {}: {e}", dst_dir.display()))?;
                let dst = dst_dir.join(format!("page-{}.png", idx + 1));
                fs::write(&dst, &png_bytes).map_err(|e| format!("failed to write {}: {e}", dst.display()))?;
            }
        }

        validate_page_stats(&page_stats, &exp)?;
        if !exp.required_text_snippets.is_empty() {
            let text = extract_pdf_text(&pdf_path)?;
            check_required_text(&text, &exp.required_text_snippets)?;
        }
        Ok(())
    })();

    let _ = fs::remove_dir_all(&tmp_dir);

    let min_non_white_pct = page_stats.iter().map(|p| p.non_white_ratio * 100.0).reduce(f64::min);
    let max_non_white_pct = page_stats.iter().map(|p| p.non_white_ratio * 100.0).reduce(f64::max);
    let (passed, error) = match result {
        Ok(()) => (true, None),
        Err(msg) => (false, Some(format!("[fixture={} mode={}] {msg}", entry.fixture, entry.mode))),
    };

    OoxmlEntryQaReport {
        fixture: entry.fixture.clone(),
        mode: entry.mode.clone(),
        relative_path: entry.relative_path.clone(),
        passed,
        expected_pages,
        rendered_pages: page_stats.len(),
        pdf_bytes: pdf_bytes_len,
        min_non_white_pct,
        max_non_white_pct,
        pages: page_stats,
        error,
    }
}

pub fn run_verify_ooxml_with_report(
    dir: &Path,
    require_tools: bool,
    report_json: Option<&Path>,
    summary_md: Option<&Path>,
    render_dir: Option<&Path>,
) -> Result<OoxmlQaReport, String> {
    let manifest_path = dir.join("manifest.json");
    let raw = fs::read_to_string(&manifest_path).map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    let manifest: Manifest = serde_json::from_str(&raw).map_err(|e| format!("failed to parse {}: {e}", manifest_path.display()))?;

    let ooxml_entries: Vec<&ManifestEntry> = manifest.entries.iter().filter(|e| is_ooxml_mode(&e.mode)).collect();
    if ooxml_entries.is_empty() {
        return Err(format!("manifest {} contains no OOXML (.pptx/.docx) entries", manifest_path.display()));
    }

    let (lo_bin, lo_version) = match probe_libreoffice() {
        Ok(pair) => pair,
        Err(err) => {
            if require_tools {
                return Err(format!("--require-tools set: {err}"));
            }
            return Err(err);
        }
    };
    probe_tool("pdftoppm")?;
    probe_tool("pdftotext")?;

    let mut entries = Vec::with_capacity(ooxml_entries.len());
    for entry in ooxml_entries {
        entries.push(verify_one_ooxml_entry(&lo_bin, dir, entry, render_dir));
    }

    let total_entries = entries.len();
    let passed_entries = entries.iter().filter(|e| e.passed).count();
    let passed = passed_entries == total_entries && total_entries > 0;

    let report = OoxmlQaReport { libreoffice_version: lo_version, passed, total_entries, passed_entries, entries };

    if let Some(json_path) = report_json {
        if let Some(parent) = json_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        let body = serde_json::to_string_pretty(&report).map_err(|e| format!("failed to serialize OOXML QA report: {e}"))?;
        fs::write(json_path, body).map_err(|e| format!("failed to write {}: {e}", json_path.display()))?;
    }

    let md = report.to_markdown();
    if let Some(md_path) = summary_md {
        if let Some(parent) = md_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        fs::write(md_path, &md).map_err(|e| format!("failed to write {}: {e}", md_path.display()))?;
    }

    Ok(report)
}
