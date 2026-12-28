//! R32.3 cross-platform figure-export parity harness (`generate`, `compare`, and `verify-ooxml`).
//!
//! Usage:
//! - `cargo run --locked -p curvebook-engine --example export_parity -- generate --out-dir <DIR> [--allow-font-free]`
//! - `cargo run --locked -p curvebook-engine --example export_parity -- compare --baseline <DIR> --candidate <DIR> --os-label <LABEL> [--require-pdf-tools] [--report <JSON>] [--summary-md <MD>]`
//! - `cargo run --locked -p curvebook-engine --example export_parity -- verify-ooxml --dir <DIR> [--require-tools] [--report <JSON>] [--summary-md <MD>] [--render-dir <DIR>]`

pub mod compare_emf;
pub mod compare_ooxml;
pub mod compare_pdf;
pub mod compare_raster;
pub mod compare_svg;
pub mod fixtures;
pub mod manifest;
pub mod qa_ooxml;
pub mod sha256;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use compare_emf::compare_emf_bytes;
use compare_ooxml::compare_ooxml_bytes;
use compare_pdf::compare_pdf_files;
use compare_raster::{RasterKind, compare_raster_bytes};
use compare_svg::compare_svg_bytes;
use manifest::{ComparisonMetrics, EntryComparisonReport, Manifest, ManifestEntry, ParityReport};
use sha256::sha256_hex;

enum CliCommand {
    Generate {
        out_dir: PathBuf,
        allow_font_free: bool,
    },
    Compare {
        baseline: PathBuf,
        candidate: PathBuf,
        os_label: String,
        require_pdf_tools: bool,
        report_json: Option<PathBuf>,
        summary_md: Option<PathBuf>,
    },
    VerifyOoxml {
        dir: PathBuf,
        require_tools: bool,
        report_json: Option<PathBuf>,
        summary_md: Option<PathBuf>,
        render_dir: Option<PathBuf>,
    },
}

fn next_arg(args: &[String], idx: &mut usize, flag: &str) -> Result<String, String> {
    *idx += 1;
    args.get(*idx).cloned().ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_cli(args: &[String]) -> Result<CliCommand, String> {
    let sub = args.get(1).map(String::as_str).ok_or_else(|| String::from("expected subcommand `generate`, `compare`, or `verify-ooxml`"))?;

    match sub {
        "generate" => {
            let mut out_dir: Option<PathBuf> = None;
            let mut allow_font_free = false;
            let mut i = 2usize;
            while i < args.len() {
                let flag = args.get(i).map(String::as_str).unwrap_or("");
                match flag {
                    "--out-dir" => out_dir = Some(PathBuf::from(next_arg(args, &mut i, "--out-dir")?)),
                    "--allow-font-free" => allow_font_free = true,
                    other => return Err(format!("unknown argument for `generate`: {other}")),
                }
                i += 1;
            }
            let out_dir = out_dir.ok_or("`generate` requires --out-dir <DIR>")?;
            Ok(CliCommand::Generate { out_dir, allow_font_free })
        }
        "compare" => {
            let mut baseline: Option<PathBuf> = None;
            let mut candidate: Option<PathBuf> = None;
            let mut os_label: Option<String> = None;
            let mut require_pdf_tools = false;
            let mut report_json: Option<PathBuf> = None;
            let mut summary_md: Option<PathBuf> = None;
            let mut i = 2usize;
            while i < args.len() {
                let flag = args.get(i).map(String::as_str).unwrap_or("");
                match flag {
                    "--baseline" => baseline = Some(PathBuf::from(next_arg(args, &mut i, "--baseline")?)),
                    "--candidate" => candidate = Some(PathBuf::from(next_arg(args, &mut i, "--candidate")?)),
                    "--os-label" => os_label = Some(next_arg(args, &mut i, "--os-label")?),
                    "--require-pdf-tools" => require_pdf_tools = true,
                    "--report" => report_json = Some(PathBuf::from(next_arg(args, &mut i, "--report")?)),
                    "--summary-md" => summary_md = Some(PathBuf::from(next_arg(args, &mut i, "--summary-md")?)),
                    other => return Err(format!("unknown argument for `compare`: {other}")),
                }
                i += 1;
            }
            Ok(CliCommand::Compare {
                baseline: baseline.ok_or("`compare` requires --baseline <DIR>")?,
                candidate: candidate.ok_or("`compare` requires --candidate <DIR>")?,
                os_label: os_label.ok_or("`compare` requires --os-label <LABEL>")?,
                require_pdf_tools,
                report_json,
                summary_md,
            })
        }
        "verify-ooxml" => {
            let mut dir: Option<PathBuf> = None;
            let mut require_tools = false;
            let mut report_json: Option<PathBuf> = None;
            let mut summary_md: Option<PathBuf> = None;
            let mut render_dir: Option<PathBuf> = None;
            let mut i = 2usize;
            while i < args.len() {
                let flag = args.get(i).map(String::as_str).unwrap_or("");
                match flag {
                    "--dir" => dir = Some(PathBuf::from(next_arg(args, &mut i, "--dir")?)),
                    "--require-tools" => require_tools = true,
                    "--report" => report_json = Some(PathBuf::from(next_arg(args, &mut i, "--report")?)),
                    "--summary-md" => summary_md = Some(PathBuf::from(next_arg(args, &mut i, "--summary-md")?)),
                    "--render-dir" => render_dir = Some(PathBuf::from(next_arg(args, &mut i, "--render-dir")?)),
                    other => return Err(format!("unknown argument for `verify-ooxml`: {other}")),
                }
                i += 1;
            }
            Ok(CliCommand::VerifyOoxml { dir: dir.ok_or("`verify-ooxml` requires --dir <DIR>")?, require_tools, report_json, summary_md, render_dir })
        }
        other => Err(format!("unknown subcommand '{other}' (expected `generate`, `compare`, or `verify-ooxml`)")),
    }
}

fn load_manifest(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join("manifest.json");
    let raw = fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("failed to parse {}: {e}", path.display()))
}

fn compare_one_entry(
    baseline_dir: &Path,
    candidate_dir: &Path,
    base_entry: &ManifestEntry,
    cand_entry: &ManifestEntry,
    os_label: &str,
    require_pdf_tools: bool,
) -> EntryComparisonReport {
    let base_path = baseline_dir.join(&base_entry.relative_path);
    let cand_path = candidate_dir.join(&cand_entry.relative_path);

    let base_bytes = match fs::read(&base_path) {
        Ok(b) => b,
        Err(e) => {
            return EntryComparisonReport {
                fixture: base_entry.fixture.clone(),
                mode: base_entry.mode.clone(),
                relative_path: base_entry.relative_path.clone(),
                os_label: os_label.to_owned(),
                passed: false,
                byte_match: false,
                baseline_sha256: base_entry.sha256.clone(),
                candidate_sha256: cand_entry.sha256.clone(),
                max_coord_delta: None,
                max_pixel_delta: None,
                first_diff: Some(format!("failed to read baseline {}: {e}", base_path.display())),
                notes: Vec::new(),
            };
        }
    };
    let cand_bytes = match fs::read(&cand_path) {
        Ok(b) => b,
        Err(e) => {
            return EntryComparisonReport {
                fixture: base_entry.fixture.clone(),
                mode: base_entry.mode.clone(),
                relative_path: base_entry.relative_path.clone(),
                os_label: os_label.to_owned(),
                passed: false,
                byte_match: false,
                baseline_sha256: sha256_hex(&base_bytes),
                candidate_sha256: cand_entry.sha256.clone(),
                max_coord_delta: None,
                max_pixel_delta: None,
                first_diff: Some(format!("failed to read candidate {}: {e}", cand_path.display())),
                notes: Vec::new(),
            };
        }
    };

    let base_sha = sha256_hex(&base_bytes);
    let cand_sha = sha256_hex(&cand_bytes);
    let byte_match = base_bytes == cand_bytes;
    let mut metrics = ComparisonMetrics::default();

    let cmp_result = match base_entry.mode.as_str() {
        "pdf" => compare_pdf_files(
            &base_entry.fixture,
            &base_path,
            &cand_path,
            &base_entry.warnings,
            &cand_entry.warnings,
            require_pdf_tools,
            &mut metrics,
        ),
        "svg_outlined" | "svg_embedded" | "svg_editable" => {
            compare_svg_bytes(&base_entry.mode, &base_entry.fixture, &base_bytes, &cand_bytes, &mut metrics)
        }
        "emf" => compare_emf_bytes(&base_bytes, &cand_bytes, &mut metrics),
        "png" => compare_raster_bytes(RasterKind::Png, &base_bytes, &cand_bytes, &mut metrics),
        "tiff" => compare_raster_bytes(RasterKind::Tiff, &base_bytes, &cand_bytes, &mut metrics),
        "jpeg" => compare_raster_bytes(RasterKind::Jpeg, &base_bytes, &cand_bytes, &mut metrics),
        "pptx_svg" | "pptx_emf" | "docx_svg" | "docx_emf" => {
            compare_ooxml_bytes(&base_entry.fixture, &base_entry.mode, &base_bytes, &cand_bytes, &mut metrics)
        }
        other => Err(format!("unsupported parity mode '{other}'")),
    };

    let (passed, first_diff) = match cmp_result {
        Ok(()) => (true, None),
        Err(msg) => (false, Some(format!("[os={os_label} fixture={} mode={}] {msg}", base_entry.fixture, base_entry.mode))),
    };

    EntryComparisonReport {
        fixture: base_entry.fixture.clone(),
        mode: base_entry.mode.clone(),
        relative_path: base_entry.relative_path.clone(),
        os_label: os_label.to_owned(),
        passed,
        byte_match,
        baseline_sha256: base_sha,
        candidate_sha256: cand_sha,
        max_coord_delta: metrics.max_coord_delta,
        max_pixel_delta: metrics.max_pixel_delta,
        first_diff,
        notes: metrics.notes,
    }
}

pub fn run_compare_with_report(
    baseline_dir: &Path,
    candidate_dir: &Path,
    os_label: &str,
    require_pdf_tools: bool,
    report_json: Option<&Path>,
    summary_md: Option<&Path>,
) -> Result<ParityReport, String> {
    let base_manifest = load_manifest(baseline_dir)?;
    let cand_manifest = load_manifest(candidate_dir)?;

    let mut cand_map: BTreeMap<(String, String), &ManifestEntry> = BTreeMap::new();
    for entry in &cand_manifest.entries {
        cand_map.insert((entry.fixture.clone(), entry.mode.clone()), entry);
    }

    let mut results = Vec::with_capacity(base_manifest.entries.len());
    for base_entry in &base_manifest.entries {
        let key = (base_entry.fixture.clone(), base_entry.mode.clone());
        let report = if let Some(cand_entry) = cand_map.get(&key) {
            compare_one_entry(baseline_dir, candidate_dir, base_entry, cand_entry, os_label, require_pdf_tools)
        } else {
            EntryComparisonReport {
                fixture: base_entry.fixture.clone(),
                mode: base_entry.mode.clone(),
                relative_path: base_entry.relative_path.clone(),
                os_label: os_label.to_owned(),
                passed: false,
                byte_match: false,
                baseline_sha256: base_entry.sha256.clone(),
                candidate_sha256: String::new(),
                max_coord_delta: None,
                max_pixel_delta: None,
                first_diff: Some(format!("[os={os_label} fixture={} mode={}] missing from candidate manifest", base_entry.fixture, base_entry.mode)),
                notes: Vec::new(),
            }
        };
        results.push(report);
    }

    let total_entries = results.len();
    let passed_entries = results.iter().filter(|r| r.passed).count();
    let byte_exact_entries = results.iter().filter(|r| r.byte_match).count();
    let all_passed = passed_entries == total_entries && total_entries > 0;

    let report = ParityReport {
        os_label: os_label.to_owned(),
        baseline_os: base_manifest.os,
        baseline_arch: base_manifest.arch,
        candidate_os: cand_manifest.os,
        candidate_arch: cand_manifest.arch,
        passed: all_passed,
        total_entries,
        passed_entries,
        byte_exact_entries,
        entries: results,
    };

    if let Some(json_path) = report_json {
        if let Some(parent) = json_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        let body = serde_json::to_string_pretty(&report).map_err(|e| format!("failed to serialize report: {e}"))?;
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

fn run_compare(
    baseline_dir: &Path,
    candidate_dir: &Path,
    os_label: &str,
    require_pdf_tools: bool,
    report_json: Option<&Path>,
    summary_md: Option<&Path>,
) -> Result<bool, String> {
    let report = run_compare_with_report(baseline_dir, candidate_dir, os_label, require_pdf_tools, report_json, summary_md)?;
    println!("{}", report.to_markdown());
    if !report.passed {
        for e in report.entries.iter().filter(|e| !e.passed) {
            if let Some(diff) = &e.first_diff {
                eprintln!("PARITY FAILURE: {diff}");
            }
        }
    }
    Ok(report.passed)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let cmd = match parse_cli(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    match cmd {
        CliCommand::Generate { out_dir, allow_font_free } => match fixtures::run_generate(&out_dir, allow_font_free) {
            Ok(manifest) => {
                println!(
                    "Generated {} parity artifacts in {} (os={}, arch={}, bundled_fonts={})",
                    manifest.entries.len(),
                    out_dir.display(),
                    manifest.os,
                    manifest.arch,
                    manifest.has_bundled_fonts
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
        CliCommand::Compare { baseline, candidate, os_label, require_pdf_tools, report_json, summary_md } => {
            match run_compare(&baseline, &candidate, &os_label, require_pdf_tools, report_json.as_deref(), summary_md.as_deref()) {
                Ok(true) => ExitCode::SUCCESS,
                Ok(false) => ExitCode::FAILURE,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        CliCommand::VerifyOoxml { dir, require_tools, report_json, summary_md, render_dir } => {
            match qa_ooxml::run_verify_ooxml_with_report(&dir, require_tools, report_json.as_deref(), summary_md.as_deref(), render_dir.as_deref()) {
                Ok(report) => {
                    println!("{}", report.to_markdown());
                    if !report.passed {
                        for entry in report.entries.iter().filter(|e| !e.passed) {
                            if let Some(err) = &entry.error {
                                eprintln!("OOXML QA FAILURE: {err}");
                            }
                        }
                        return ExitCode::FAILURE;
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
