//! External `.pzfx` / `.prism` interop corpus harness, structural observer, and conformance
//! profile machinery (§1.1, §1.2, §1.3, §6.3).
//!
//! Safety invariants:
//! - Refuses to run if a repo-internal corpus path is not gitignored (`git check-ignore`), has any
//!   tracked files (`git ls-files`), or contains symlinks escaping the corpus root.
//! - Verifies SHA-256 checksums against `provenance.tsv` (generated or verified via
//!   `tools/interop-corpus/scripts/fetch_corpus.py`), skipping dotfiles and non-format files.
//! - Emits aggregate counts only on stdout (never prints filenames, titles, cell values, or vendor
//!   strings). `--observe` writes structural-only observations into a gitignored ledger directory.

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_platform::sha256::sha256_hex;

use xtask::scan_util::lower_ext;

pub mod conformance;
mod discovery;
pub mod observe;
pub mod report;

pub use conformance::{
    CandidateStructure, ConformanceReport, DeclaredCoverage, DialectProfile, DialectProfileBuilder, EXCLUSION_LIST, FeatureOutcome, FeatureSupport,
    OrderSupport, ProfileExclusion, PzfxConformanceSummary, StaticFeatureCoverage, candidate_from_pzfx_observation, check_conformance,
    check_conformance_with_warned_gaps, classify_pzfx_diff_location, exclusion_reason, verify_static_coverage_table,
};
pub use discovery::{
    DiscoveredCorpus, DiscoveredFile, InteropFormat, ProvenanceEntry, discover_corpus_files, parse_provenance_tsv, validate_corpus_root,
    validate_ledger_dir,
};
pub use observe::{
    ArchiveObservation, CvDiagnosticStats, HighLowOffsetProbe, PzfxObservation, SizeDistribution, observe_archive_bytes, observe_pzfx_bytes,
};
pub use report::{AnalysisClassDiagnosticSummary, CorpusRunSummary, DesignVariantDiagnostic, EnginePipelineSummary};

use conformance::{
    PipelineFileInput, PipelineRunOutputs, enforce_strict_gates, evaluate_pzfx_corpus_conformance, fold_archive_observation, fold_pzfx_observation,
    run_engine_pipeline_for_file, seed_analysis_mapping_diagnostics,
};
use discovery::read_bounded_bytes;
use report::{print_aggregate_summary, write_observation_ledger};

/// Default relative path to the local gitignored external interop corpus.
pub(crate) const DEFAULT_CORPUS_DIR: &str = "corpus/third-party-prism";

pub(crate) const CORPUS_ENV_VAR: &str = "CURVEBOOK_EXTERNAL_INTEROP_CORPUS";
const DEFAULT_LEDGER_REL: &str = "plan/format-observations";
const MAX_CORPUS_FILE_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_ZIP_ENTRIES: usize = 100_000;
pub(crate) const MAX_ZIP_JSON_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_ZIP_CSV_PROBE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_ZIP_TOTAL_READ_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const MAX_XML_DEPTH: usize = 256;

/// Minimum corpus file support required for a writer feature to be `Conformant` (§6.3).
pub const MIN_CONFORMANCE_FILES: usize = 3;
/// Minimum distinct source records required for a writer feature to be `Conformant` (§6.3).
pub const MIN_CONFORMANCE_SOURCES: usize = 2;
/// Minimum distinct `.prism` files required before §5 / §6.3 `.prism` design (§1.3).
pub const MIN_ARCHIVE_GATE_FILES: usize = 20;
/// Minimum distinct major versions required before §5 / §6.3 `.prism` design (§1.3).
pub const MIN_ARCHIVE_GATE_MAJOR_VERSIONS: usize = 2;

const USAGE: &str = "\
usage: cargo run -p curvebook-interop-corpus -- [options]

options:
  --strict              fail loudly on missing/mismatched provenance entries or unexpected import errors
  --observe             write structural-only observations and dialect profiles to the gitignored ledger
  --corpus <dir>        override corpus root (else CURVEBOOK_EXTERNAL_INTEROP_CORPUS, else default local corpus)
  --ledger-dir <dir>    override gitignored output directory for --observe (default: plan/format-observations)
  --structural-only     run provenance and structural observation without CurveBook importer/engine pipeline
  -h, --help            print this help message
";

/// CLI entry point for the `curvebook-interop-corpus` binary.
pub fn run_cli() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = match Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent) {
        Some(r) => r.to_path_buf(),
        None => {
            eprintln!("interop-corpus error: manifest has no workspace root");
            return ExitCode::FAILURE;
        }
    };
    match run(&root, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("interop-corpus error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Parsed CLI options for `cargo xtask interop-corpus`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteropCorpusOptions {
    pub strict: bool,
    pub observe: bool,
    pub structural_only: bool,
    pub help: bool,
    pub corpus_override: Option<PathBuf>,
    pub ledger_dir_override: Option<PathBuf>,
}

/// Parse CLI arguments for `cargo xtask interop-corpus`.
pub fn parse_args(args: &[String]) -> Result<InteropCorpusOptions, String> {
    let mut strict = false;
    let mut observe = false;
    let mut structural_only = false;
    let mut help = false;
    let mut corpus_override = None;
    let mut ledger_dir_override = None;
    let mut idx = 0usize;
    while let Some(arg) = args.get(idx) {
        match arg.as_str() {
            "--strict" => strict = true,
            "--observe" => observe = true,
            "--structural-only" => structural_only = true,
            "-h" | "--help" => help = true,
            "--corpus" => {
                idx += 1;
                let val = args.get(idx).ok_or_else(|| format!("missing value for `--corpus`\n\n{USAGE}"))?;
                corpus_override = Some(PathBuf::from(val));
            }
            "--ledger-dir" => {
                idx += 1;
                let val = args.get(idx).ok_or_else(|| format!("missing value for `--ledger-dir`\n\n{USAGE}"))?;
                ledger_dir_override = Some(PathBuf::from(val));
            }
            other => return Err(format!("unknown `cargo xtask interop-corpus` flag `{other}`\n\n{USAGE}")),
        }
        idx += 1;
    }
    Ok(InteropCorpusOptions { strict, observe, structural_only, help, corpus_override, ledger_dir_override })
}

/// Entry point invoked by `cargo xtask interop-corpus`.
pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let opts = parse_args(args)?;
    if opts.help {
        print!("{USAGE}");
        return Ok(());
    }
    let summary = run_with_options(root, &opts)?;
    print_aggregate_summary(&summary);
    if opts.strict {
        enforce_strict_gates(&summary)?;
    }
    Ok(())
}

fn resolve_corpus_dir(root: &Path, opts: &InteropCorpusOptions) -> PathBuf {
    if let Some(dir) = &opts.corpus_override {
        return if dir.is_absolute() { dir.clone() } else { root.join(dir) };
    }
    if let Ok(raw) = std::env::var(CORPUS_ENV_VAR)
        && !raw.trim().is_empty()
    {
        let p = PathBuf::from(raw.trim());
        return if p.is_absolute() { p } else { root.join(p) };
    }
    root.join(DEFAULT_CORPUS_DIR)
}

fn resolve_ledger_dir(root: &Path, opts: &InteropCorpusOptions) -> PathBuf {
    match &opts.ledger_dir_override {
        Some(dir) if dir.is_absolute() => dir.clone(),
        Some(dir) => root.join(dir),
        None => root.join(DEFAULT_LEDGER_REL),
    }
}

pub fn run_with_options(workspace_root: &Path, opts: &InteropCorpusOptions) -> Result<CorpusRunSummary, String> {
    let corpus_dir = resolve_corpus_dir(workspace_root, opts);
    let canon_corpus = validate_corpus_root(workspace_root, &corpus_dir)?;
    let ledger_dir = if opts.observe {
        let dir = resolve_ledger_dir(workspace_root, opts);
        validate_ledger_dir(workspace_root, &dir)?;
        Some(dir)
    } else {
        None
    };

    let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let observed_at = format!("unix:{now_secs}");

    let prov_path = canon_corpus.join("provenance.tsv");
    let (provenance_present, provenance_map) = if prov_path.is_file() {
        let raw = read_bounded_bytes(&prov_path, 64 * 1024 * 1024)?;
        let text = std::str::from_utf8(&raw).map_err(|e| format!("provenance.tsv is not valid UTF-8: {e}"))?;
        (true, parse_provenance_tsv(text)?)
    } else {
        (false, BTreeMap::new())
    };

    let discovered = discover_corpus_files(&canon_corpus)?;
    let mut summary = CorpusRunSummary {
        observed_at: observed_at.clone(),
        provenance_present,
        skipped_dotfiles: discovered.skipped_dotfiles,
        skipped_manifests_and_logs: discovered.skipped_manifests_and_logs,
        skipped_partial_downloads: discovered.skipped_partial_downloads,
        skipped_other_non_format: discovered.skipped_other_non_format,
        structural_only: opts.structural_only,
        ..CorpusRunSummary::default()
    };

    let mut seen_rel_paths = BTreeSet::new();
    let mut pzfx_sizes = Vec::new();
    let mut pcff_sizes = Vec::new();
    let mut archive_sizes = Vec::new();
    let mut archive_entries = Vec::new();
    let mut trailing_sizes = Vec::new();
    let mut template_sizes = Vec::new();
    let mut import_durations_ms = Vec::new();

    let mut pzfx_obs_records = Vec::new();
    let mut archive_obs_records = Vec::new();
    let mut pzfx_profile_builder = DialectProfileBuilder::new(".pzfx");
    let mut archive_profile_builder = DialectProfileBuilder::new(".prism");

    let mut reexported_pzfx_candidates: Vec<(CandidateStructure, BTreeSet<String>)> = Vec::new();

    {
        summary.pipeline.enabled = !opts.structural_only;
        if summary.pipeline.enabled {
            seed_analysis_mapping_diagnostics(&mut summary.pipeline.archive_analysis_diagnostics);
        }
    }

    for item in &discovered.files {
        seen_rel_paths.insert(item.rel_path.clone());
        let bytes = match read_bounded_bytes(&item.abs_path, MAX_CORPUS_FILE_BYTES) {
            Ok(b) => b,
            Err(_) => {
                summary.read_errors += 1;
                continue;
            }
        };
        let actual_sha = sha256_hex(&bytes);
        let file_id = format!("sha256:{actual_sha}");
        let (source, record_id, licence) = match provenance_map.get(&item.rel_path) {
            Some(entry) => {
                let mut ok = true;
                if actual_sha != entry.expected_sha256 {
                    summary.provenance_hash_mismatch += 1;
                    ok = false;
                }
                if entry.expected_bytes.is_some_and(|exp| exp != bytes.len() as u64) {
                    summary.provenance_size_mismatch += 1;
                    ok = false;
                }
                if ok {
                    summary.provenance_verified += 1;
                }
                (entry.source.as_str(), entry.record_id.as_str(), entry.licence.as_str())
            }
            None => {
                summary.provenance_missing += 1;
                ("unrecorded", "unrecorded:unknown", "unrecorded")
            }
        };

        bump_key(&mut summary.counts_by_source, source);
        bump_key(&mut summary.counts_by_licence, licence);

        let record_pcff = |summary: &mut CorpusRunSummary, pcff_sizes: &mut Vec<u64>, fmt: InteropFormat| {
            summary.pcff_binary_total += 1;
            match fmt {
                InteropFormat::BinaryPzf => summary.pzf_ext_total += 1,
                InteropFormat::Pzfx => summary.pcff_with_pzfx_ext += 1,
                InteropFormat::ZipArchive => summary.pcff_with_archive_ext += 1,
            }
            pcff_sizes.push(bytes.len() as u64);
            bump_key(&mut summary.counts_by_format, InteropFormat::BinaryPzf.label());
        };

        let mut observed_archive_cache = None;
        let known_corrupt = match item.declared_format {
            InteropFormat::BinaryPzf => {
                record_pcff(&mut summary, &mut pcff_sizes, InteropFormat::BinaryPzf);
                continue;
            }
            InteropFormat::Pzfx if bytes.starts_with(b"PCFF") => {
                record_pcff(&mut summary, &mut pcff_sizes, InteropFormat::Pzfx);
                continue;
            }
            InteropFormat::ZipArchive if bytes.starts_with(b"PCFF") => {
                record_pcff(&mut summary, &mut pcff_sizes, InteropFormat::ZipArchive);
                continue;
            }
            InteropFormat::Pzfx => {
                summary.pzfx_xml_total += 1;
                pzfx_sizes.push(bytes.len() as u64);
                bump_key(&mut summary.counts_by_format, InteropFormat::Pzfx.label());
                if let Some(obs) = observe_pzfx_bytes(&bytes, &file_id, &observed_at, source, record_id, licence) {
                    let corrupt = obs.parse_error_class.is_some();
                    fold_pzfx_observation(&obs, &mut summary, &mut trailing_sizes, &mut template_sizes, &mut pzfx_profile_builder);
                    if ledger_dir.is_some() {
                        pzfx_obs_records.push(obs.to_ledger_json());
                    }
                    corrupt
                } else {
                    false
                }
            }
            InteropFormat::ZipArchive => {
                summary.archive_total += 1;
                archive_sizes.push(bytes.len() as u64);
                bump_key(&mut summary.counts_by_format, InteropFormat::ZipArchive.label());
                let (obs, cache) = observe::observe_archive_bytes_with_cache(&bytes, &file_id, &observed_at, source, record_id, licence);
                observed_archive_cache = cache;
                let corrupt = is_known_corrupt_archive(&obs);
                archive_entries.push(obs.entry_count as u64);
                fold_archive_observation(&obs, &mut summary, &mut archive_profile_builder);
                if ledger_dir.is_some() {
                    archive_obs_records.push(obs.to_ledger_json());
                }
                corrupt
            }
        };
        let _ = known_corrupt;
        if !opts.structural_only {
            run_engine_pipeline_for_file(
                PipelineFileInput {
                    fmt: item.declared_format,
                    bytes: &bytes,
                    observed_cache: observed_archive_cache.as_ref(),
                    record_id,
                    known_corrupt,
                },
                &mut PipelineRunOutputs {
                    pipeline: &mut summary.pipeline,
                    durations_ms: &mut import_durations_ms,
                    reexported_pzfx_candidates: &mut reexported_pzfx_candidates,
                },
            );
        }
    }

    for prov_rel in provenance_map.keys() {
        let ext = lower_ext(prov_rel);
        if matches!(ext.as_str(), "pzfx" | "prism" | "pzf") && !seen_rel_paths.contains(prov_rel) {
            summary.provenance_missing_on_disk += 1;
        }
    }

    summary.pzfx_size_dist = SizeDistribution::from_samples(&mut pzfx_sizes);
    summary.pcff_size_dist = SizeDistribution::from_samples(&mut pcff_sizes);
    summary.archive_size_dist = SizeDistribution::from_samples(&mut archive_sizes);
    summary.archive_entry_count_dist = SizeDistribution::from_samples(&mut archive_entries);
    summary.pzfx_trailing_bytes_dist = SizeDistribution::from_samples(&mut trailing_sizes);
    summary.pzfx_template_bytes_dist = SizeDistribution::from_samples(&mut template_sizes);
    summary.pipeline.import_ms_dist = SizeDistribution::from_samples(&mut import_durations_ms);
    summary.archive_gate_met =
        summary.archive_total >= MIN_ARCHIVE_GATE_FILES && summary.archive_major_versions.len() >= MIN_ARCHIVE_GATE_MAJOR_VERSIONS;

    let pzfx_profile = pzfx_profile_builder.build();
    let archive_profile = archive_profile_builder.build();

    if !opts.structural_only {
        evaluate_pzfx_corpus_conformance(&pzfx_profile, &reexported_pzfx_candidates, &mut summary.pipeline.pzfx_conformance);
    }

    if let Some(dir) = ledger_dir {
        write_observation_ledger(&dir, &summary, &pzfx_obs_records, &archive_obs_records, &pzfx_profile, &archive_profile)?;
    }

    Ok(summary)
}

fn is_known_corrupt_archive(obs: &ArchiveObservation) -> bool {
    obs.parse_error_class.as_deref().is_some_and(|c| c != "zip_entry_limit_exceeded")
        || obs.dialect == "invalid_document_json"
        || matches!(
            obs.dialect.as_str(),
            "unreadable_document_json:invalid_lfh"
                | "unreadable_document_json:crc_mismatch"
                | "unreadable_document_json:deflate_error"
                | "unreadable_document_json:payload_truncated"
                | "unreadable_document_json:unsupported_compression"
                | "unreadable_document_json:lfh_offset_overflow"
                | "unreadable_document_json:comp_size_overflow"
                | "unreadable_document_json:data_end_overflow"
        )
}

fn bump_count<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    *map.entry(key).or_insert(0) += 1;
}

pub(crate) fn bump_key(map: &mut BTreeMap<String, usize>, key: &str) {
    if let Some(v) = map.get_mut(key) {
        *v += 1;
    } else {
        map.insert(key.to_owned(), 1);
    }
}

pub(crate) fn merge_counts<K: Ord + Clone>(dst: &mut BTreeMap<K, usize>, src: &BTreeMap<K, usize>) {
    for (k, v) in src {
        *dst.entry(k.clone()).or_insert(0) += *v;
    }
}

#[cfg(test)]
mod tests;
