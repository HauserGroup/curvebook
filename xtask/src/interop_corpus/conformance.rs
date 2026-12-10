//! Dialect-profile conformance checks, synthetic writer suite, engine/fidelity pipeline,
//! and `--strict` regression gates for `cargo xtask interop-corpus`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::observe::{ArchiveObservation, PzfxObservation, file_name_ci, observe_pzfx_bytes};
use super::report::{AnalysisClassDiagnosticSummary, CorpusRunSummary, EnginePipelineSummary, format_map};
use super::{InteropFormat, MIN_CONFORMANCE_FILES, MIN_CONFORMANCE_SOURCES, bump_count, bump_key, merge_counts};

/// corpus files (§6.3 item 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileExclusion {
    pub format: &'static str,
    pub feature: &'static str,
    pub reason: &'static str,
}

const fn excl(format: &'static str, feature: &'static str, reason: &'static str) -> ProfileExclusion {
    ProfileExclusion { format, feature, reason }
}

/// Tracked, documented §6.3 exclusion list.
pub const EXCLUSION_LIST: &[ProfileExclusion] = &[
    excl(".pzfx", "attr:OriginalVersion@CreatedByProgram", "vendor-identifying creator program string must never be forged"),
    excl(".pzfx", "attr:OriginalVersion@CreatedByVersion", "vendor-identifying creator application version must never be forged"),
    excl(".pzfx", "attr:OriginalVersion@Login", "depositor login name reveals personal user identity"),
    excl(".pzfx", "attr:OriginalVersion@DateTime", "wall-clock creation timestamp breaks deterministic byte-identical export"),
    excl(".pzfx", "attr:OriginalVersion@Machine", "depositor machine hostname reveals user environment"),
    excl(".pzfx", "attr:OriginalVersion@FilePath", "local filesystem path reveals user directory structure"),
    excl(".pzfx", "attr:OriginalVersion@RegisteredTo", "software registration owner reveals user/institution identity"),
    excl(".pzfx", "attr:MostRecentVersion@CreatedByProgram", "vendor-identifying creator program string must never be forged"),
    excl(".pzfx", "attr:MostRecentVersion@CreatedByVersion", "vendor-identifying creator application version must never be forged"),
    excl(".pzfx", "attr:MostRecentVersion@Login", "depositor login name reveals personal user identity"),
    excl(".pzfx", "attr:MostRecentVersion@DateTime", "wall-clock modification timestamp breaks deterministic byte-identical export"),
    excl(".pzfx", "attr:MostRecentVersion@RegisteredTo", "software registration owner reveals user/institution identity"),
    excl(".pzfx", "elem:<Root>/Template", "opaque binary/template blob is not CurveBook-authored data"),
    excl(".prism", "key:document.json:createdBy", "vendor/creator identity field must never be copied"),
    excl(".prism", "key:document.json:modifiedBy", "vendor/modifier identity field must never be copied"),
    excl(".prism", "key:document.json:creationDate", "wall-clock creation timestamp breaks deterministic export"),
    excl(".prism", "key:document.json:modificationDate", "wall-clock modification timestamp breaks deterministic export"),
    excl(".prism", "key:document.json:createdAt", "wall-clock timestamp breaks deterministic export"),
    excl(".prism", "key:document.json:updatedAt", "wall-clock timestamp breaks deterministic export"),
    excl(".prism", "key:document.json:author", "depositor identity metadata must never be copied"),
    excl(".prism", "key:document.json:filePath", "local user filesystem path must never be emitted"),
];

/// Returns the exclusion reason if `(format, feature)` appears on [`EXCLUSION_LIST`].
#[must_use]
pub fn exclusion_reason(format: &str, feature: &str) -> Option<&'static str> {
    EXCLUSION_LIST.iter().find(|e| e.format == format && e.feature == feature).map(|e| e.reason)
}

/// Corpus support for a single structural feature across distinct files and source records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeatureSupport {
    pub file_count: usize,
    pub source_count: usize,
}

impl FeatureSupport {
    #[must_use]
    pub const fn meets_threshold(&self) -> bool {
        self.file_count >= MIN_CONFORMANCE_FILES && self.source_count >= MIN_CONFORMANCE_SOURCES
    }
}

/// Observed ordering support between two sibling child elements `(earlier, later)` under `parent`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderSupport {
    pub files_ab: usize,
    pub sources_ab: usize,
    pub files_ba: usize,
    pub sources_ba: usize,
}

/// Structural dialect profile derived from real corpus files (§6.3 item 1).
#[derive(Debug, Clone, Default)]
pub struct DialectProfile {
    pub format: String,
    pub total_files: usize,
    pub total_sources: usize,
    pub features: BTreeMap<String, FeatureSupport>,
    pub orders: BTreeMap<(String, String, String), OrderSupport>,
}

impl DialectProfile {
    /// Compute the set of non-excluded structural features present in 100% of profiled files
    /// (provided the corpus itself meets the minimum `k >= 3` files across `>= 2` sources gate).
    #[must_use]
    pub fn required_features(&self) -> BTreeSet<String> {
        if self.total_files < MIN_CONFORMANCE_FILES || self.total_sources < MIN_CONFORMANCE_SOURCES {
            return BTreeSet::new();
        }
        self.features
            .iter()
            .filter(|(feat, sup)| sup.file_count == self.total_files && exclusion_reason(&self.format, feat).is_none())
            .map(|(feat, _)| feat.clone())
            .collect()
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        let feats: Map<String, Value> =
            self.features.iter().map(|(k, v)| (k.clone(), json!({ "files": v.file_count, "sources": v.source_count }))).collect();
        let req: Vec<String> = self.required_features().into_iter().collect();
        let mut ord_list = Vec::new();
        for ((parent, a, b), s) in &self.orders {
            if s.files_ab >= MIN_CONFORMANCE_FILES && s.sources_ab >= MIN_CONFORMANCE_SOURCES && s.files_ba == 0 {
                ord_list.push(json!({
                    "parent": parent,
                    "before": a,
                    "after": b,
                    "files": s.files_ab,
                    "sources": s.sources_ab,
                }));
            }
        }
        json!({
            "format": self.format,
            "total_files": self.total_files,
            "total_sources": self.total_sources,
            "min_conformance_files": MIN_CONFORMANCE_FILES,
            "min_conformance_sources": MIN_CONFORMANCE_SOURCES,
            "required_non_excluded_features": req,
            "unanimous_child_orders": ord_list,
            "features": feats,
        })
    }
}

/// Accumulator that builds a [`DialectProfile`] from observed per-file feature sets.
#[derive(Debug, Default)]
pub struct DialectProfileBuilder {
    format: String,
    file_ids: BTreeSet<String>,
    source_ids: BTreeSet<String>,
    feature_files: BTreeMap<String, BTreeSet<String>>,
    feature_sources: BTreeMap<String, BTreeSet<String>>,
    order_files: BTreeMap<(String, String, String), BTreeSet<String>>,
    order_sources: BTreeMap<(String, String, String), BTreeSet<String>>,
}

impl DialectProfileBuilder {
    #[must_use]
    pub fn new(format: impl Into<String>) -> Self {
        Self { format: format.into(), ..Self::default() }
    }

    /// Record one observed corpus file's structural features and per-parent child orders.
    pub fn record_file(&mut self, file_id: &str, record_id: &str, features: &BTreeSet<String>, parent_orders: &BTreeMap<String, Vec<String>>) {
        self.file_ids.insert(file_id.to_owned());
        self.source_ids.insert(record_id.to_owned());
        for feat in features {
            self.feature_files.entry(feat.clone()).or_default().insert(file_id.to_owned());
            self.feature_sources.entry(feat.clone()).or_default().insert(record_id.to_owned());
        }
        for (parent, seq) in parent_orders {
            for (i, earlier) in seq.iter().enumerate() {
                for later in seq.iter().skip(i + 1) {
                    let key = (parent.clone(), earlier.clone(), later.clone());
                    self.order_files.entry(key.clone()).or_default().insert(file_id.to_owned());
                    self.order_sources.entry(key).or_default().insert(record_id.to_owned());
                }
            }
        }
    }

    #[must_use]
    pub fn build(self) -> DialectProfile {
        let mut features = BTreeMap::new();
        for (feat, files) in self.feature_files {
            let sources = self.feature_sources.get(&feat).map_or(0, BTreeSet::len);
            features.insert(feat, FeatureSupport { file_count: files.len(), source_count: sources });
        }
        let mut orders = BTreeMap::new();
        for ((parent, a, b), files_ab) in &self.order_files {
            let sources_ab = self.order_sources.get(&(parent.clone(), a.clone(), b.clone())).map_or(0, BTreeSet::len);
            let rev_key = (parent.clone(), b.clone(), a.clone());
            let files_ba = self.order_files.get(&rev_key).map_or(0, BTreeSet::len);
            let sources_ba = self.order_sources.get(&rev_key).map_or(0, BTreeSet::len);
            orders.insert((parent.clone(), a.clone(), b.clone()), OrderSupport { files_ab: files_ab.len(), sources_ab, files_ba, sources_ba });
        }
        DialectProfile { format: self.format, total_files: self.file_ids.len(), total_sources: self.source_ids.len(), features, orders }
    }
}

/// Structural features emitted by a candidate writer output for §6.3 conformance evaluation.
#[derive(Debug, Clone, Default)]
pub struct CandidateStructure {
    pub emitted_features: BTreeSet<String>,
    pub parent_child_orders: BTreeMap<String, Vec<String>>,
    /// High-level feature coverage keys (e.g. `archetype=XY|mode=MeanSd|attr=YFormat:SD`).
    pub coverage_features: BTreeSet<String>,
}

/// Three §6.3 conformance outcomes per feature or structural check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureOutcome {
    Conformant,
    NonConformant { reason: String },
    InsufficientCorpusCoverage { files: usize, sources: usize },
}

/// Aggregate result of checking a writer candidate against a [`DialectProfile`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConformanceReport {
    pub feature_outcomes: BTreeMap<String, FeatureOutcome>,
    pub violations: Vec<String>,
}

impl ConformanceReport {
    #[must_use]
    pub fn has_non_conformant(&self) -> bool {
        !self.violations.is_empty() || self.feature_outcomes.values().any(|o| matches!(o, FeatureOutcome::NonConformant { .. }))
    }
}

/// Evaluate a candidate writer output against `profile` following §6.3 rules:
/// 1. Any emitted feature on [`EXCLUSION_LIST`] is `NonConformant`.
/// 2. Any missing feature from `profile.required_features()` is `NonConformant`.
/// 3. Any reversed unanimous child order (`>= k` files, `>= 2` sources, 0 reversed in corpus) is `NonConformant`.
/// 4. Each emitted structural feature and coverage feature gets `Conformant`, `NonConformant`, or
///    `InsufficientCorpusCoverage`.
#[must_use]
pub fn check_conformance(profile: &DialectProfile, candidate: &CandidateStructure) -> ConformanceReport {
    check_conformance_with_warned_gaps(profile, candidate, &BTreeSet::new())
}

/// Evaluate a candidate writer output against `profile` while treating zero-file features that
/// were explicitly acknowledged by a runtime `InsufficientCorpusCoverage` export warning as
/// [`FeatureOutcome::InsufficientCorpusCoverage`] rather than [`FeatureOutcome::NonConformant`] (§6.3 item 4).
#[must_use]
pub fn check_conformance_with_warned_gaps(
    profile: &DialectProfile,
    candidate: &CandidateStructure,
    warned_insufficient: &BTreeSet<String>,
) -> ConformanceReport {
    let mut report = ConformanceReport::default();

    for req in profile.required_features() {
        if !candidate.emitted_features.contains(&req) {
            let reason = format!("missing required non-excluded feature `{req}` present in 100% of corpus files");
            report.violations.push(reason.clone());
            report.feature_outcomes.insert(req, FeatureOutcome::NonConformant { reason });
        }
    }

    for feat in &candidate.emitted_features {
        if let Some(reason) = exclusion_reason(&profile.format, feat) {
            let msg = format!("emitted excluded feature `{feat}` ({reason})");
            report.violations.push(msg.clone());
            report.feature_outcomes.insert(feat.clone(), FeatureOutcome::NonConformant { reason: msg });
            continue;
        }
        match profile.features.get(feat) {
            Some(sup) if sup.meets_threshold() => {
                report.feature_outcomes.insert(feat.clone(), FeatureOutcome::Conformant);
            }
            Some(sup) => {
                report
                    .feature_outcomes
                    .insert(feat.clone(), FeatureOutcome::InsufficientCorpusCoverage { files: sup.file_count, sources: sup.source_count });
            }
            None if warned_insufficient.contains(feat) => {
                report.feature_outcomes.insert(feat.clone(), FeatureOutcome::InsufficientCorpusCoverage { files: 0, sources: 0 });
            }
            None => {
                let reason = format!("emitted feature `{feat}` never observed in corpus profile");
                report.violations.push(reason.clone());
                report.feature_outcomes.insert(feat.clone(), FeatureOutcome::NonConformant { reason });
            }
        }
    }

    for feat in &candidate.coverage_features {
        let sup = profile.features.get(feat).cloned().unwrap_or_default();
        let outcome = if sup.meets_threshold() {
            FeatureOutcome::Conformant
        } else {
            FeatureOutcome::InsufficientCorpusCoverage { files: sup.file_count, sources: sup.source_count }
        };
        report.feature_outcomes.insert(feat.clone(), outcome);
    }

    for (parent, seq) in &candidate.parent_child_orders {
        for (i, earlier) in seq.iter().enumerate() {
            for later in seq.iter().skip(i + 1) {
                let rev_key = (parent.clone(), later.clone(), earlier.clone());
                if let Some(ord) = profile.orders.get(&rev_key)
                    && ord.files_ab >= MIN_CONFORMANCE_FILES
                    && ord.sources_ab >= MIN_CONFORMANCE_SOURCES
                    && ord.files_ba == 0
                {
                    let reason = format!(
                        "reversed unanimous child order under `{parent}`: emitted `{earlier}` before `{later}`, corpus always orders `{later}` before `{earlier}`"
                    );
                    report.violations.push(reason.clone());
                    report.feature_outcomes.insert(format!("order:{parent}:{earlier}<{later}"), FeatureOutcome::NonConformant { reason });
                }
            }
        }
    }

    report
}

/// Static coverage status declared next to a writer (`crates/format/src/pzfx/export.rs`, §6.3 item 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredCoverage {
    Conformant,
    InsufficientCoverage,
}

/// Single row of a writer's tracked static feature-coverage table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticFeatureCoverage {
    pub feature: &'static str,
    pub declared: DeclaredCoverage,
}

/// Verify that a writer's tracked static feature-coverage table does not over-claim `Conformant`
/// for any feature that fails the corpus profile's `k >= 3` files across `>= 2` sources gate.
pub fn verify_static_coverage_table(profile: &DialectProfile, table: &[StaticFeatureCoverage]) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    for row in table {
        let sup = profile.features.get(row.feature).cloned().unwrap_or_default();
        if row.declared == DeclaredCoverage::Conformant && !sup.meets_threshold() {
            errors.push(format!(
                "feature `{}` is statically marked Conformant but corpus profile has only {} file(s) across {} source(s) (need >= {MIN_CONFORMANCE_FILES} files, >= {MIN_CONFORMANCE_SOURCES} sources)",
                row.feature, sup.file_count, sup.source_count
            ));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

// ================================================================================================
// Corpus Execution & Aggregation
// ================================================================================================

/// Aggregate §6.3 `.pzfx` corpus conformance and static coverage-table verification results.
#[derive(Debug, Clone, Default)]
pub struct PzfxConformanceSummary {
    pub evaluated: bool,
    pub static_table_rows_total: usize,
    pub static_table_conformant_rows: usize,
    pub static_table_insufficient_rows: usize,
    pub static_table_sync_errors: Vec<String>,
    pub synthetic_cases_total: usize,
    pub synthetic_determinism_ok: usize,
    pub synthetic_roundtrip_ok: usize,
    pub synthetic_roundtrip_diffs: usize,
    pub synthetic_conformant_cases: usize,
    pub synthetic_non_conformant_cases: usize,
    pub synthetic_violations: BTreeMap<String, usize>,
    pub synthetic_insufficient_features: BTreeMap<String, usize>,
    pub reexported_files_checked: usize,
    pub reexported_conformant_files: usize,
    pub reexported_non_conformant_files: usize,
    pub reexported_violations: BTreeMap<String, usize>,
    pub reexported_insufficient_features: BTreeMap<String, usize>,
}

impl PzfxConformanceSummary {
    pub(super) fn to_json(&self) -> Value {
        json!({
            "evaluated": self.evaluated,
            "static_table_rows_total": self.static_table_rows_total,
            "static_table_conformant_rows": self.static_table_conformant_rows,
            "static_table_insufficient_rows": self.static_table_insufficient_rows,
            "static_table_sync_errors": self.static_table_sync_errors,
            "synthetic_cases_total": self.synthetic_cases_total,
            "synthetic_determinism_ok": self.synthetic_determinism_ok,
            "synthetic_roundtrip_ok": self.synthetic_roundtrip_ok,
            "synthetic_roundtrip_diffs": self.synthetic_roundtrip_diffs,
            "synthetic_conformant_cases": self.synthetic_conformant_cases,
            "synthetic_non_conformant_cases": self.synthetic_non_conformant_cases,
            "synthetic_violations": self.synthetic_violations,
            "synthetic_insufficient_features": self.synthetic_insufficient_features,
            "reexported_files_checked": self.reexported_files_checked,
            "reexported_conformant_files": self.reexported_conformant_files,
            "reexported_non_conformant_files": self.reexported_non_conformant_files,
            "reexported_violations": self.reexported_violations,
            "reexported_insufficient_features": self.reexported_insufficient_features,
        })
    }
}

/// Per-design Step 7 cached-vs-recomputed agreement and source-diversity counters.
pub(super) fn fold_pzfx_observation(
    obs: &PzfxObservation,
    summary: &mut CorpusRunSummary,
    trailing_sizes: &mut Vec<u64>,
    template_sizes: &mut Vec<u64>,
    profile_builder: &mut DialectProfileBuilder,
) {
    bump_key(&mut summary.pzfx_encodings, &obs.encoding);
    bump_key(&mut summary.pzfx_xml_versions, obs.xml_schema_version.as_deref().unwrap_or("<missing>"));
    bump_key(&mut summary.pzfx_root_shapes, &obs.root_shape);
    if let Some(err) = &obs.parse_error_class {
        bump_key(&mut summary.pzfx_parse_errors, err);
    }
    summary.pzfx_with_doctype += usize::from(obs.has_doctype);
    if obs.trailing_non_ws_bytes > 0 {
        summary.pzfx_with_trailing_non_ws += 1;
        trailing_sizes.push(obs.trailing_non_ws_bytes as u64);
    }
    bump_key(&mut summary.pzfx_trailing_classes, &obs.trailing_class);
    if obs.template_elements > 0 {
        summary.pzfx_with_template += 1;
        summary.pzfx_template_elements_total += obs.template_elements;
        template_sizes.push(obs.template_total_bytes as u64);
    }
    merge_counts(&mut summary.pzfx_template_body_classes, &obs.template_body_classes);
    summary.pzfx_tables_total += obs.table_count;
    summary.pzfx_huge_tables_total += obs.huge_table_count;
    summary.pzfx_files_with_huge_table += usize::from(obs.huge_table_count > 0);
    for (ycols, subcols, _rows, tt) in &obs.huge_table_dims {
        summary.pzfx_huge_table_min_ycols = Some(summary.pzfx_huge_table_min_ycols.map_or(*ycols, |m| m.min(*ycols)));
        summary.pzfx_huge_table_max_ycols = summary.pzfx_huge_table_max_ycols.max(*ycols);
        summary.pzfx_huge_table_min_subcols = Some(summary.pzfx_huge_table_min_subcols.map_or(*subcols, |m| m.min(*subcols)));
        summary.pzfx_huge_table_max_subcols = summary.pzfx_huge_table_max_subcols.max(*subcols);
        bump_key(&mut summary.pzfx_huge_table_types, tt);
    }
    summary.pzfx_max_regular_ycols = summary.pzfx_max_regular_ycols.max(obs.max_regular_table_ycols);
    summary.pzfx_max_regular_subcols = summary.pzfx_max_regular_subcols.max(obs.max_regular_table_subcols);
    merge_counts(&mut summary.pzfx_table_types, &obs.table_type_hist);
    merge_counts(&mut summary.pzfx_y_formats, &obs.y_format_hist);
    merge_counts(&mut summary.pzfx_y_format_subcols, &obs.y_format_subcols_hist);
    merge_counts(&mut summary.pzfx_x_formats, &obs.x_format_hist);
    merge_counts(&mut summary.pzfx_x_ev_formats, &obs.x_ev_format_hist);
    merge_counts(&mut summary.pzfx_x_ev_subcols, &obs.x_ev_subcols_hist);
    summary.pzfx_table_seq_refs += obs.table_seq_ref_count;
    summary.pzfx_table_seq_direct_tables += obs.table_seq_direct_table_count;
    merge_counts(&mut summary.pzfx_table_seq_selected, &obs.table_seq_selected_values);
    summary.pzfx_info_seq_refs += obs.info_seq_ref_count;
    summary.pzfx_info_seq_direct_infos += obs.info_seq_direct_info_count;
    merge_counts(&mut summary.pzfx_info_seq_selected, &obs.info_seq_selected_values);
    merge_counts(&mut summary.pzfx_color_attrs, &obs.color_attr_names);
    merge_counts(&mut summary.pzfx_x_prog_attrs, &obs.x_progression_attr_names);
    merge_counts(&mut summary.pzfx_excluded_values, &obs.excluded_attr_values);
    merge_counts(&mut summary.pzfx_rich_text_tags, &obs.rich_text_tags);
    summary.pzfx_files_with_symbol_font += usize::from(obs.has_symbol_font);
    summary.pzfx_files_with_subcol_titles += usize::from(obs.has_subcolumn_titles);
    summary.pzfx_files_with_decimals += usize::from(obs.has_decimals_attr);
    merge_counts(&mut summary.pzfx_info_constant_shapes, &obs.info_constant_shapes);
    summary.pzfx_cv_diagnostics.merge(&obs.cv_diagnostics);

    if obs.parse_error_class.is_none() && obs.root_shape != "xslt_wrapped_root" {
        let features = pzfx_observation_feature_set(obs);
        profile_builder.record_file(&obs.file_id, &obs.record_id, &features, &obs.parent_child_orders);
    }
}

fn pzfx_observation_feature_set(obs: &PzfxObservation) -> BTreeSet<String> {
    let mut features = BTreeSet::new();
    for (parent, child) in &obs.parent_child_pairs {
        features.insert(format!("elem:{parent}/{child}"));
    }
    for (elem, attrs) in &obs.element_attrs {
        for attr in attrs {
            features.insert(format!("attr:{elem}@{attr}"));
        }
    }
    for tt in obs.table_type_hist.keys() {
        features.insert(format!("table_type:{tt}"));
    }
    for yf in obs.y_format_subcols_hist.keys() {
        features.insert(format!("y_format:{yf}"));
    }
    features
}

/// Convert a parsed [`PzfxObservation`] into a [`CandidateStructure`] for §6.3 conformance checks.
#[must_use]
pub fn candidate_from_pzfx_observation(obs: &PzfxObservation) -> CandidateStructure {
    CandidateStructure {
        emitted_features: pzfx_observation_feature_set(obs),
        parent_child_orders: obs.parent_child_orders.clone(),
        coverage_features: BTreeSet::new(),
    }
}

/// Normalize a `PzfxDataLayerDifference::location` into a structural-only class with all sheet IDs
/// and numeric indices stripped so zero user identifiers leak into summaries or ledgers.
#[must_use]
pub fn classify_pzfx_diff_location(location: &str) -> String {
    let mut out = String::with_capacity(location.len());
    let mut depth = 0usize;
    for ch in location.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    if out.is_empty() { String::from("unknown") } else { out }
}

pub(super) fn extract_backtick_feature(detail: &str) -> Option<String> {
    let rest = detail.strip_prefix("feature `")?;
    let end = rest.find('`')?;
    rest.get(..end).filter(|s| !s.is_empty()).map(str::to_owned)
}

pub(super) fn classify_blocking_option(raw: &str) -> String {
    if raw.starts_with("unmapped nonlinear equation ") {
        return String::from("unmapped_nonlinear_equation");
    }
    if let Some((prefix, rest)) = raw.split_once('`')
        && let Some((tok, _)) = rest.split_once('`')
    {
        let clean_prefix = prefix.trim().replace(' ', "_");
        let is_enum = !tok.is_empty() && tok.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        return if is_enum { format!("{clean_prefix}:{tok}") } else { format!("{clean_prefix}:<other>") };
    }
    raw.trim().replace(' ', "_")
}

pub(super) fn fold_archive_observation(obs: &ArchiveObservation, summary: &mut CorpusRunSummary, profile_builder: &mut DialectProfileBuilder) {
    if let Some(err) = &obs.parse_error_class {
        bump_key(&mut summary.archive_parse_errors, err);
        return;
    }
    summary.archive_zip64_count += usize::from(obs.uses_zip64);
    summary.archive_backslash_count += usize::from(obs.has_backslash_paths);
    summary.archive_non_utf8_count += usize::from(obs.has_non_utf8_names);
    for &m in &obs.compression_methods {
        bump_count(&mut summary.archive_compression_methods, m);
    }
    summary.archive_csv_entries_total += obs.csv_entries;
    summary.archive_json_entries_total += obs.json_entries;
    summary.archive_image_entries_total += obs.image_entries;
    summary.archive_xml_entries_total += obs.xml_entries;
    summary.archive_opaque_entries_total += obs.opaque_entries;
    summary.archive_files_with_opaque += usize::from(obs.opaque_entries > 0);
    merge_counts(&mut summary.archive_opaque_extensions, &obs.opaque_extensions);
    merge_counts(&mut summary.archive_path_templates, &obs.path_templates);
    bump_key(&mut summary.archive_dialects, &obs.dialect);
    if let Some(av) = &obs.app_version {
        bump_key(&mut summary.archive_app_versions, av);
    }
    if let Some(maj) = obs.major_version {
        bump_count(&mut summary.archive_major_versions, maj);
    }
    for (k, v) in &obs.version_keys {
        bump_key(summary.archive_version_keys.entry(k.clone()).or_default(), v);
    }
    for (k, ty) in &obs.document_json_keys {
        bump_count(&mut summary.archive_document_json_keys, format!("{k}:{ty}"));
    }
    merge_counts(&mut summary.archive_sheets_subkeys, &obs.sheets_subkeys);
    for k in &obs.sheet_attrs_map_keys {
        bump_key(&mut summary.archive_sheet_attrs_map_keys, k);
    }
    for (role, keys) in &obs.role_json_keys {
        let entry = summary.archive_role_json_keys.entry(role.clone()).or_default();
        for k in keys {
            bump_key(entry, k);
        }
    }
    merge_counts(&mut summary.archive_data_formats, &obs.data_formats);
    merge_counts(&mut summary.archive_table_types, &obs.table_types);
    merge_counts(&mut summary.archive_analysis_classes, &obs.analysis_classes);
    merge_counts(&mut summary.archive_csv_header_probe, &obs.csv_header_probe);
    merge_counts(&mut summary.archive_x_vs_row_titles_probe, &obs.x_vs_row_titles_probe);
    merge_counts(&mut summary.archive_analysis_result_shapes, &obs.analysis_result_shapes);
    summary.archive_files_with_analysis_params += usize::from(obs.has_analysis_params_json);
    summary.archive_files_with_graph_previews += usize::from(obs.has_graph_previews);
    summary.archive_files_with_exclusions += usize::from(obs.has_exclusions_key);
    summary.archive_files_with_info_sheets += usize::from(obs.has_info_sheets);
    summary.archive_high_low_probe.merge(&obs.high_low_probe);
    summary.archive_cv_probe.merge(&obs.zip_cv_probe);

    let mut features = BTreeSet::new();
    for k in obs.document_json_keys.keys() {
        features.insert(format!("key:document.json:{k}"));
    }
    for tpl in obs.path_templates.keys() {
        features.insert(format!("zip_path:{tpl}"));
    }
    for fmt in obs.data_formats.keys() {
        features.insert(format!("dataFormat:{fmt}"));
    }
    profile_builder.record_file(&obs.file_id, &obs.record_id, &features, &BTreeMap::new());
}

fn class_mapping_status(foreign_class: &str) -> &'static str {
    let mut matched = curvebook_format::VERIFIED_ANALYSIS_DESIGNS.iter().filter(|vd| vd.foreign_class.eq_ignore_ascii_case(foreign_class)).peekable();
    let Some(first) = matched.next() else {
        return "Unverified";
    };
    let whole_class = matched.peek().is_none()
        && first.experimental_design.is_none()
        && first.tail == curvebook_format::DesignTail::NotApplicable
        && first.post_test_family.is_none()
        && first.post_test.is_none();
    if whole_class { "Verified" } else { "PartiallyVerified" }
}

pub(super) fn seed_analysis_mapping_diagnostics(map: &mut BTreeMap<String, AnalysisClassDiagnosticSummary>) {
    use curvebook_format::ANALYSIS_MAPPINGS;
    for row in ANALYSIS_MAPPINGS {
        let status = class_mapping_status(row.foreign_class);
        map.entry(row.foreign_class.to_owned()).or_insert_with(|| AnalysisClassDiagnosticSummary {
            mapping_status: status.to_owned(),
            curvebook_kind: row.curvebook_kind_label.to_owned(),
            ..AnalysisClassDiagnosticSummary::default()
        });
    }
}

fn record_import_error(fmt: InteropFormat, err: &curvebook_format::FormatError, known_corrupt: bool, pipeline: &mut EnginePipelineSummary) {
    pipeline.import_err += 1;
    bump_count(&mut pipeline.parse_failure_classes, format!("{}:{}", fmt.label(), format_error_class(err)));
    let subcls = format!("{}:{}", fmt.label(), format_error_subclass(err));
    bump_count(&mut pipeline.parse_failure_subclasses, subcls.clone());
    let (import_err, safety_err, corrupt_err, valid_err) = match fmt {
        InteropFormat::Pzfx => (
            &mut pipeline.pzfx_import_err,
            &mut pipeline.pzfx_safety_cap_err,
            &mut pipeline.pzfx_known_corrupt_err,
            &mut pipeline.pzfx_valid_import_err,
        ),
        InteropFormat::ZipArchive => (
            &mut pipeline.archive_import_err,
            &mut pipeline.archive_safety_cap_err,
            &mut pipeline.archive_known_corrupt_err,
            &mut pipeline.archive_valid_import_err,
        ),
        InteropFormat::BinaryPzf => return,
    };
    *import_err += 1;
    if is_documented_safety_cap_error(err) {
        *safety_err += 1;
        bump_count(&mut pipeline.safety_cap_refusal_classes, subcls);
    } else if known_corrupt {
        *corrupt_err += 1;
        bump_count(&mut pipeline.corrupt_file_classes, subcls);
    } else {
        *valid_err += 1;
    }
}

fn record_roundtrip_error(stage: &str, err: &curvebook_format::FormatError, pipeline: &mut EnginePipelineSummary) {
    pipeline.curvebook_roundtrip_err += 1;
    let cls = format!("{stage}:{}", format_error_subclass(err));
    bump_count(&mut pipeline.curvebook_roundtrip_err_classes, cls.clone());
    if is_documented_safety_cap_error(err) {
        pipeline.curvebook_roundtrip_safety_cap_err += 1;
        bump_count(&mut pipeline.safety_cap_refusal_classes, format!(".curvebook:{cls}"));
    } else {
        pipeline.curvebook_roundtrip_unexpected_err += 1;
    }
}

fn collect_warned_insufficient(warnings: &[curvebook_format::PzfxExportWarning], mut hist: Option<&mut BTreeMap<String, usize>>) -> BTreeSet<String> {
    use curvebook_format::PzfxExportWarningKind;

    let mut out = BTreeSet::new();
    for w in warnings {
        if w.kind == PzfxExportWarningKind::InsufficientCorpusCoverage
            && let Some(feat) = extract_backtick_feature(&w.message)
        {
            if let Some(ref mut map) = hist {
                bump_key(map, &feat);
            }
            out.insert(feat);
        }
    }
    out
}

fn run_pzfx_reexport_check(
    doc: &curvebook_doc::ProjectDocument,
    pipeline: &mut EnginePipelineSummary,
    reexported_pzfx_candidates: &mut Vec<(CandidateStructure, BTreeSet<String>)>,
) {
    use curvebook_format::{compare_pzfx_data_layer, export_pzfx_bytes, import_pzfx_bytes};

    let export_rep = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| export_pzfx_bytes(doc))) {
        Err(_) => {
            pipeline.pzfx_export_panics += 1;
            return;
        }
        Ok(Err(_)) => {
            pipeline.pzfx_export_err += 1;
            return;
        }
        Ok(Ok(rep)) => rep,
    };
    pipeline.pzfx_export_ok += 1;
    for w in &export_rep.warnings {
        bump_count(&mut pipeline.pzfx_export_warning_kinds, format!("{:?}", w.kind));
    }
    let warned_insufficient = collect_warned_insufficient(&export_rep.warnings, Some(&mut pipeline.pzfx_export_insufficient_features));
    for group in &export_rep.preflight.dropped {
        bump_count(&mut pipeline.pzfx_export_dropped_kinds, format!("{:?}", group.kind));
    }
    if let Some(reexp_obs) = observe_pzfx_bytes(&export_rep.bytes, "reexport", "unix:0", "reexport", "reexport:0", "internal") {
        reexported_pzfx_candidates.push((candidate_from_pzfx_observation(&reexp_obs), warned_insufficient));
    }

    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import_pzfx_bytes(&export_rep.bytes))) {
        Err(_) => pipeline.pzfx_reimport_panics += 1,
        Ok(Err(err)) => {
            pipeline.pzfx_reimport_err += 1;
            bump_count(&mut pipeline.pzfx_reimport_err_classes, format_error_subclass(&err));
        }
        Ok(Ok(reimported)) => {
            pipeline.pzfx_reimport_ok += 1;
            let diff = compare_pzfx_data_layer(doc, &reimported.document);
            pipeline.pzfx_reexport_tables_compared = pipeline.pzfx_reexport_tables_compared.saturating_add(diff.tables_compared);
            pipeline.pzfx_reexport_cells_compared = pipeline.pzfx_reexport_cells_compared.saturating_add(diff.cells_compared);
            pipeline.pzfx_reexport_info_sheets_compared = pipeline.pzfx_reexport_info_sheets_compared.saturating_add(diff.info_sheets_compared);
            if diff.is_identical() {
                pipeline.pzfx_reexport_identical += 1;
            } else {
                pipeline.pzfx_reexport_diff_files += 1;
                pipeline.pzfx_reexport_diffs_total = pipeline.pzfx_reexport_diffs_total.saturating_add(diff.differences.len());
                for d in &diff.differences {
                    let cls = classify_pzfx_diff_location(&d.location);
                    let subcls = classify_pzfx_diff_subclass(&cls, &d.expected, &d.actual);
                    bump_count(&mut pipeline.pzfx_reexport_diff_classes, cls);
                    bump_count(&mut pipeline.pzfx_reexport_diff_subclasses, subcls);
                }
            }
        }
    }
}

pub(super) fn run_engine_pipeline_for_file(
    fmt: InteropFormat,
    bytes: &[u8],
    record_id: &str,
    known_corrupt: bool,
    pipeline: &mut EnginePipelineSummary,
    durations_ms: &mut Vec<u64>,
    reexported_pzfx_candidates: &mut Vec<(CandidateStructure, BTreeSet<String>)>,
) {
    use curvebook_doc::TableArchetype;
    use curvebook_format::{FormatError, ImportWarningKind, import_prism_bytes, import_pzfx_bytes, open_project_bytes, save_project_bytes};

    pipeline.attempted += 1;
    let start = std::time::Instant::now();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match fmt {
        InteropFormat::Pzfx => import_pzfx_bytes(bytes),
        InteropFormat::ZipArchive => import_prism_bytes(bytes),
        InteropFormat::BinaryPzf => Err(FormatError::UnsupportedFormat { reason: String::from("binary") }),
    }));
    durations_ms.push(u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX));

    let report = match res {
        Err(_) => {
            pipeline.panics += 1;
            match fmt {
                InteropFormat::Pzfx => pipeline.pzfx_panics += 1,
                InteropFormat::ZipArchive => pipeline.archive_panics += 1,
                InteropFormat::BinaryPzf => {}
            }
            return;
        }
        Ok(Err(err)) => {
            record_import_error(fmt, &err, known_corrupt, pipeline);
            return;
        }
        Ok(Ok(rep)) => rep,
    };

    pipeline.import_ok += 1;
    match fmt {
        InteropFormat::Pzfx => pipeline.pzfx_import_ok += 1,
        InteropFormat::ZipArchive => pipeline.archive_import_ok += 1,
        InteropFormat::BinaryPzf => {}
    }

    for w in &report.warnings {
        let kind_label = format!("{:?}", w.kind);
        bump_count(&mut pipeline.warning_kinds, kind_label.clone());
        if matches!(
            w.kind,
            ImportWarningKind::IgnoredSection
                | ImportWarningKind::UnsupportedAnalysis
                | ImportWarningKind::UnsupportedEquation
                | ImportWarningKind::UnsupportedGraphOrLayout
                | ImportWarningKind::UnsupportedScript
                | ImportWarningKind::UnsupportedChunk
                | ImportWarningKind::UnsupportedTableType
        ) {
            bump_count(&mut pipeline.dropped_sections, kind_label);
        }
    }

    for ds in &report.document.data_sheets {
        bump_count(&mut pipeline.archetypes, format!("{:?}", ds.archetype.kind()));
        let mode = match &ds.archetype {
            TableArchetype::Xy(t) => Some(t.y_subcolumn_mode),
            TableArchetype::Column(t) => Some(t.subcolumn_mode),
            TableArchetype::Grouped(t) => Some(t.subcolumn_mode),
            _ => None,
        };
        if let Some(m) = mode {
            bump_count(&mut pipeline.subcolumn_modes, format!("{m:?}"));
        }
    }

    // Step 4 & §6.2: `.pzfx` export -> re-import -> data-layer fidelity + §6.3 candidate capture.
    if fmt == InteropFormat::Pzfx {
        run_pzfx_reexport_check(&report.document, pipeline, reexported_pzfx_candidates);
    }

    // §6.2 & Step 7 for `.prism`: CSV/JSON data-layer fidelity + cached-result diagnostic comparison.
    if fmt == InteropFormat::ZipArchive {
        verify_archive_data_layer_and_analyses(bytes, record_id, &report, pipeline);
    }

    // Step 5: Promoted-analysis finalization + engine recalculation + rebuilt `.prism` graph preflight.
    let mut session_for_graphs: Option<curvebook_engine::Session> = None;
    let mut finalized_doc_storage: Option<curvebook_doc::ProjectDocument> = None;
    let recalc_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut working_doc = report.document.clone();
        let mut working_warnings = report.warnings.clone();
        let finalize_res =
            curvebook_engine::services::finalize_promoted_imported_analyses(&mut working_doc, &report.promoted_analyses, &mut working_warnings, None);
        let mut session = curvebook_engine::Session::from_document(working_doc);
        let res = finalize_res.and_then(|_| session.recalculate_all());
        (res, session)
    }));
    match recalc_res {
        Ok((Ok(()), session)) => {
            pipeline.engine_recalc_ok += 1;
            finalized_doc_storage = Some(session.document().clone());
            session_for_graphs = Some(session);
        }
        Ok((Err(_), _)) | Err(_) => pipeline.engine_recalc_err += 1,
    }

    let doc_after_step5 = finalized_doc_storage.as_ref().unwrap_or(&report.document);
    if fmt == InteropFormat::ZipArchive && !doc_after_step5.graph_sheets.is_empty() {
        check_rebuilt_archive_graphs(doc_after_step5, session_for_graphs.as_mut(), pipeline);
    }

    // Step 6: Native `.curvebook` round-trip across all document sheet collections and image assets.
    match save_project_bytes(doc_after_step5) {
        Ok(saved) => match open_project_bytes(&saved) {
            Ok(reopened) => {
                if reopened.data_sheets == doc_after_step5.data_sheets
                    && reopened.graph_sheets == doc_after_step5.graph_sheets
                    && reopened.result_sheets == doc_after_step5.result_sheets
                    && reopened.info_sheets == doc_after_step5.info_sheets
                    && reopened.layout_sheets == doc_after_step5.layout_sheets
                    && reopened.image_assets == doc_after_step5.image_assets
                    && reopened.active_sheet_id == doc_after_step5.active_sheet_id
                {
                    pipeline.curvebook_roundtrip_ok += 1;
                } else {
                    pipeline.curvebook_roundtrip_diffs += 1;
                }
            }
            Err(err) => record_roundtrip_error("open", &err, pipeline),
        },
        Err(err) => record_roundtrip_error("save", &err, pipeline),
    }
}

fn check_rebuilt_archive_graphs(
    doc: &curvebook_doc::ProjectDocument,
    mut session: Option<&mut curvebook_engine::Session>,
    pipeline: &mut EnginePipelineSummary,
) {
    pipeline.archive_graphs_rebuilt_files += 1;
    for gs in &doc.graph_sheets {
        pipeline.archive_graphs_rebuilt += 1;
        bump_count(&mut pipeline.archive_graphs_rebuilt_by_kind, format!("{:?}", gs.spec.kind));
        pipeline.archive_graph_annotations_imported = pipeline.archive_graph_annotations_imported.saturating_add(gs.spec.annotations.len());
        if let Some(ref mut active_session) = session {
            let sheet_id = gs.id.as_str().to_owned();
            let pf = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                active_session.execute("graph.preflightCheck", json!({ "sheet_id": sheet_id }))
            }));
            match pf {
                Ok(Ok(_)) => pipeline.archive_graphs_preflight_ok += 1,
                Ok(Err(_)) => pipeline.archive_graphs_preflight_err += 1,
                Err(_) => pipeline.archive_graphs_preflight_panics += 1,
            }
        }
    }
}

pub(super) fn is_documented_safety_cap_error(err: &curvebook_format::FormatError) -> bool {
    use curvebook_doc::DocError;
    use curvebook_format::FormatError;

    match err {
        FormatError::FileTooLarge { .. } | FormatError::XmlDepthExceeded { .. } | FormatError::ZipBomb { .. } => true,
        FormatError::XmlParse { .. } => format_error_subclass(err) == "XmlParse:limit_exceeded",
        FormatError::CsvParse { .. } => format_error_subclass(err) == "CsvParse:limit_exceeded",
        FormatError::Doc(
            DocError::TooManyRows { .. }
            | DocError::TooManyDataSets { .. }
            | DocError::TooManySubcolumns { .. }
            | DocError::TooManyCells { .. }
            | DocError::TooManySheets { .. }
            | DocError::TooManyLayoutItems { .. }
            | DocError::TooManyImageAssets { .. },
        ) => true,
        _ => false,
    }
}

pub(super) fn classify_pzfx_diff_subclass(cls: &str, expected: &str, actual: &str) -> String {
    if cls == "data.x_mode" {
        return if expected.starts_with("DateOrElapsedTime") && actual.starts_with("DateOrElapsedTime") {
            String::from("data.x_mode:date_elapsed_unit_label")
        } else {
            String::from("data.x_mode:variant_change")
        };
    }
    if expected.trim() == actual.trim() {
        return format!("{cls}:leading_or_trailing_ws");
    }
    if expected.replace("\r\n", "\n") == actual.replace("\r\n", "\n") {
        return format!("{cls}:crlf_vs_lf");
    }
    if expected.is_empty() && !actual.is_empty() {
        return format!("{cls}:empty_became_non_empty");
    }
    if !expected.is_empty() && actual.is_empty() {
        return format!("{cls}:non_empty_became_empty");
    }
    let has_markup_trigger = |s: &str| s.contains('*') || s.contains('$') || s.contains('^') || s.contains('~') || s.contains('\\');
    if has_markup_trigger(expected) || has_markup_trigger(actual) {
        return format!("{cls}:markup_or_escape_roundtrip");
    }
    if expected.contains('\n') || actual.contains('\n') {
        return format!("{cls}:multiline_newline_diff");
    }
    format!("{cls}:other_text_diff")
}

pub(super) fn format_error_subclass(err: &curvebook_format::FormatError) -> String {
    use curvebook_doc::DocError;
    use curvebook_format::FormatError;

    match err {
        FormatError::Doc(de) => {
            let sub = match de {
                DocError::EmptyIdentifier => "EmptyIdentifier",
                DocError::InvalidIdentifier { .. } => "InvalidIdentifier",
                DocError::TooManyRows { .. } => "TooManyRows",
                DocError::TooManyDataSets { .. } => "TooManyDataSets",
                DocError::TooManySubcolumns { .. } => "TooManySubcolumns",
                DocError::TooManyCells { .. } => "TooManyCells",
                DocError::ProjectCellTextTooLarge { .. } => "ProjectCellTextTooLarge",
                DocError::TooManyLayoutItems { .. } => "TooManyLayoutItems",
                DocError::TooManySheets { .. } => "TooManySheets",
                DocError::TooManyImageAssets { .. } => "TooManyImageAssets",
                DocError::ImageAssetsTooLarge { .. } => "ImageAssetsTooLarge",
                DocError::TitleTooLong { .. } => "TitleTooLong",
                DocError::InvalidSubcolumnCount { .. } => "InvalidSubcolumnCount",
                DocError::IncompatibleSubcolumnMode { .. } => "IncompatibleSubcolumnMode",
                DocError::SheetFrozen { .. } => "SheetFrozen",
                DocError::CellOutOfBounds { .. } => "CellOutOfBounds",
                DocError::InvalidCellValue { .. } => "InvalidCellValue",
                DocError::InvalidGraphSpec { .. } => "InvalidGraphSpec",
                DocError::SheetNotFound { .. } => "SheetNotFound",
                DocError::SheetIndexOutOfBounds { .. } => "SheetIndexOutOfBounds",
                DocError::DuplicateSheetId { .. } => "DuplicateSheetId",
                DocError::InvalidConfidenceLevel { .. } => "InvalidConfidenceLevel",
                DocError::InvalidAxisSegments { .. } => "InvalidAxisSegments",
                DocError::InvalidAxisSegmentOrder { .. } => "InvalidAxisSegmentOrder",
                DocError::IncompatibleRetargetTable { .. } => "IncompatibleRetargetTable",
            };
            format!("Doc:{sub}")
        }
        FormatError::ZipBomb { reason } => {
            let low = reason.to_ascii_lowercase();
            let sub = if low.contains("entries") || low.contains("entry count") {
                "entry_count_cap"
            } else if low.contains("ratio") {
                "compression_ratio_cap"
            } else if low.contains("total") || low.contains("uncompressed") || low.contains("budget") {
                "uncompressed_bytes_cap"
            } else if low.contains("entry `") || low.contains("per-entry") {
                "entry_size_cap"
            } else {
                "other"
            };
            format!("ZipBomb:{sub}")
        }
        FormatError::XmlParse { reason, .. } => {
            let low = reason.to_ascii_lowercase();
            let sub = if low.contains("entity") || low.contains("character reference") || low.contains("amp") {
                "entity_or_charref"
            } else if low.contains("unclosed") || low.contains("eof") || low.contains("unexpected end") {
                "unclosed_or_eof"
            } else if low.contains("mismatch") || low.contains("closing") {
                "mismatched_tag"
            } else if low.contains("control") || low.contains("invalid char") || low.contains("utf") || low.contains("encoding") {
                "invalid_char_or_encoding"
            } else if low.contains("attr") || low.contains("quote") {
                "attribute_syntax"
            } else if low.starts_with("malformed xml")
                || low.contains("ill-formed")
                || low.contains("does not match")
                || low.contains("not closed")
                || low.contains("not found before end")
                || low.contains("unexpected end tag")
                || low.contains("unexpected token")
                || low.contains("syntax")
            {
                "xml_malformed"
            } else if low.contains("exceed")
                || low.contains("limit")
                || low.contains("maximum")
                || low.contains("node count")
                || low.contains("too many nodes")
                || low.contains("max_bytes")
                || low.contains("max_nodes")
            {
                "limit_exceeded"
            } else {
                "other_syntax"
            };
            format!("XmlParse:{sub}")
        }
        FormatError::CsvParse { reason, .. } => {
            let low = reason.to_ascii_lowercase();
            let sub = if low.contains("quote") {
                "quote_syntax"
            } else if low.contains("limit") || low.contains("max") || low.contains("budget") {
                "limit_exceeded"
            } else {
                "other_syntax"
            };
            format!("CsvParse:{sub}")
        }
        FormatError::FileTooLarge { .. } => String::from("FileTooLarge"),
        other => String::from(format_error_class(other)),
    }
}

struct LoadedArchiveTableData {
    sheet_meta: curvebook_format::prism::schema::ExternalDataSheetJson,
    x_set: Option<curvebook_format::prism::schema::ExternalDataSetJson>,
    y_sets: Vec<curvebook_format::prism::schema::ExternalDataSetJson>,
    csv_text: String,
}

enum LoadedArchiveTable {
    Ready(Box<LoadedArchiveTableData>),
    Ignored,
    SkippedWithWarning,
}

fn load_archive_table_for_check(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    sheet_uid: &str,
) -> LoadedArchiveTable {
    use curvebook_format::prism::import::is_supported_external_table_plan;
    use curvebook_format::prism::schema::{ExternalDataSetJson, ExternalDataSheetJson, IdLookup};

    let IdLookup::Found(sheet_path) = id_index.find_data_sheet_json(sheet_uid) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Ok(Some(sheet_bytes)) = zip_index.read_entry(&sheet_path) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Ok(sheet_val) = serde_json::from_slice::<Value>(&sheet_bytes) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Some(sheet_meta) = ExternalDataSheetJson::from_json(&sheet_val) else {
        return LoadedArchiveTable::Ignored;
    };
    if sheet_meta.is_analysis_view() {
        return LoadedArchiveTable::Ignored;
    }
    let Some(table_uid) = sheet_meta.table.uid.as_deref().filter(|s| !s.trim().is_empty()) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let IdLookup::Found(csv_path) = id_index.find_table_csv(table_uid) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Some(x_set) = load_opt_dataset_for_check(zip_index, id_index, sheet_meta.table.x_data_set.as_deref()) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    if sheet_meta.table.row_titles_data_set.is_some()
        && load_opt_dataset_for_check(zip_index, id_index, sheet_meta.table.row_titles_data_set.as_deref()).is_none()
    {
        return LoadedArchiveTable::SkippedWithWarning;
    }
    let mut y_sets: Vec<ExternalDataSetJson> = Vec::with_capacity(sheet_meta.table.data_sets.len());
    for ds_uid in &sheet_meta.table.data_sets {
        let Some(Some(ds)) = load_opt_dataset_for_check(zip_index, id_index, Some(ds_uid.as_str())) else {
            return LoadedArchiveTable::SkippedWithWarning;
        };
        y_sets.push(ds);
    }
    if !is_supported_external_table_plan(&sheet_meta, &y_sets) {
        return LoadedArchiveTable::SkippedWithWarning;
    }
    let Ok(Some(csv_bytes)) = zip_index.read_entry(&csv_path) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Ok(csv_text) = String::from_utf8(csv_bytes) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    LoadedArchiveTable::Ready(Box::new(LoadedArchiveTableData { sheet_meta, x_set, y_sets, csv_text }))
}

fn verify_archive_data_layer_and_analyses(
    bytes: &[u8],
    record_id: &str,
    report: &curvebook_format::ImportReport,
    pipeline: &mut EnginePipelineSummary,
) {
    use curvebook_format::prism::import::external_archive_zip_limits;
    use curvebook_format::prism::schema::{ArchiveIdIndex, ExternalDocumentIndex, is_external_indexed_document};
    use curvebook_format::zip::{ZipIndex, ZipReadOptions};

    let Ok(mut zip_index) = ZipIndex::from_bytes_with_options(bytes, external_archive_zip_limits(), ZipReadOptions::external_interop()) else {
        return;
    };
    let doc_path = zip_index
        .entry_names()
        .find(|p| p.eq_ignore_ascii_case("document.json"))
        .or_else(|| zip_index.entry_names().find(|p| !p.starts_with("__MACOSX/") && file_name_ci(p, "document.json")))
        .map(str::to_owned);
    let Some(doc_path) = doc_path else {
        return;
    };
    let Ok(Some(raw_doc)) = zip_index.read_entry(&doc_path) else {
        return;
    };
    let clean_doc = raw_doc.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw_doc);
    let Ok(doc_val) = serde_json::from_slice::<Value>(clean_doc) else {
        return;
    };
    if !is_external_indexed_document(&doc_val) {
        return;
    }

    let id_index = ArchiveIdIndex::from_zip_index(&zip_index);
    let doc_index = ExternalDocumentIndex::from_json(&doc_val);

    pipeline.archive_fidelity_files_checked += 1;
    let mut file_diffs = 0usize;
    let mut imported_ds_idx = 0usize;
    let mut data_uid_to_sheet_id: BTreeMap<String, curvebook_doc::SheetId> = BTreeMap::new();
    let mut data_set_positions = curvebook_format::ExternalDataSetPositions::new();

    for sheet_uid in &doc_index.data_sheet_ids {
        let LoadedArchiveTableData { sheet_meta, x_set, y_sets, csv_text } = match load_archive_table_for_check(&mut zip_index, &id_index, sheet_uid)
        {
            LoadedArchiveTable::Ready(data) => *data,
            LoadedArchiveTable::Ignored => continue,
            LoadedArchiveTable::SkippedWithWarning => {
                pipeline.archive_fidelity_tables_skipped_with_warning += 1;
                continue;
            }
        };

        let Some(imported_ds) = report.document.data_sheets.get(imported_ds_idx) else {
            file_diffs += 1;
            bump_key(&mut pipeline.archive_fidelity_diff_classes, "missing_imported_data_sheet");
            break;
        };
        imported_ds_idx += 1;
        data_uid_to_sheet_id.insert(sheet_uid.clone(), imported_ds.id.clone());
        for (pos, ds_uid) in sheet_meta.table.data_sets.iter().enumerate() {
            data_set_positions.insert(ds_uid.clone(), (sheet_uid.clone(), pos));
        }

        let (cells_checked, table_diffs) = compare_external_csv_against_datasheet(
            &sheet_meta,
            x_set.as_ref(),
            &y_sets,
            &csv_text,
            imported_ds,
            &mut pipeline.archive_fidelity_diff_classes,
        );
        pipeline.archive_fidelity_tables_checked += 1;
        pipeline.archive_fidelity_cells_checked = pipeline.archive_fidelity_cells_checked.saturating_add(cells_checked);
        file_diffs = file_diffs.saturating_add(table_diffs);
    }

    if imported_ds_idx != report.document.data_sheets.len() {
        file_diffs += 1;
        bump_key(&mut pipeline.archive_fidelity_diff_classes, "extra_imported_data_sheet");
    }

    if file_diffs > 0 {
        pipeline.archive_fidelity_diff_files += 1;
        pipeline.archive_fidelity_diffs_total = pipeline.archive_fidelity_diffs_total.saturating_add(file_diffs);
    }

    // Step 7: `.prism` cached-result diagnostic comparison per `analysisClass`.
    let source_maps = ArchiveSourceMaps { data_uid_to_sheet_id: &data_uid_to_sheet_id, data_set_positions: &data_set_positions };
    run_archive_analysis_diagnostics(&mut zip_index, &id_index, &doc_index, &source_maps, &report.document, record_id, pipeline);
}

fn load_opt_dataset_for_check(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    uid_opt: Option<&str>,
) -> Option<Option<curvebook_format::prism::schema::ExternalDataSetJson>> {
    use curvebook_format::prism::schema::{ExternalDataSetJson, IdLookup};
    let Some(uid) = uid_opt else {
        return Some(None);
    };
    let IdLookup::Found(path) = id_index.find_dataset_json(uid) else {
        return None;
    };
    let bytes = zip_index.read_entry(&path).ok()??;
    let val = serde_json::from_slice::<Value>(&bytes).ok()?;
    ExternalDataSetJson::from_json(&val).map(Some)
}

struct CsvLayoutSpec<'a> {
    has_rt: bool,
    rt_cols: usize,
    x_fmt: &'a str,
    x_csv_cols: usize,
}

struct CellCheckCounters<'a> {
    cells_checked: usize,
    diffs: usize,
    diff_classes: &'a mut BTreeMap<String, usize>,
}

impl CellCheckCounters<'_> {
    fn record_diff(&mut self, cls: &str) {
        self.diffs += 1;
        bump_key(self.diff_classes, cls);
    }

    fn check_cell(&mut self, exp: &curvebook_doc::Cell, act: &curvebook_doc::Cell, prefix: &str) {
        use curvebook_doc::CellValue;

        self.cells_checked += 1;
        if exp.excluded != act.excluded {
            self.diffs += 1;
            bump_count(self.diff_classes, format!("{prefix}_excluded_mismatch"));
        }
        let vals_eq = match (&exp.value, &act.value) {
            (CellValue::Empty, CellValue::Empty) => true,
            (CellValue::Number(a), CellValue::Number(b)) => floats_close_1e12(*a, *b),
            (CellValue::Text(a), CellValue::Text(b)) => a == b,
            _ => false,
        };
        if !vals_eq {
            self.diffs += 1;
            bump_count(self.diff_classes, format!("{prefix}_value_mismatch"));
        }
    }
}

fn compare_external_csv_x_and_titles(
    sheet_meta: &curvebook_format::prism::schema::ExternalDataSheetJson,
    x_set: Option<&curvebook_format::prism::schema::ExternalDataSetJson>,
    records: &[Vec<String>],
    imported_ds: &curvebook_doc::DataSheet,
    csv_opts: &curvebook_format::csv::CsvOptions,
    layout: &CsvLayoutSpec<'_>,
    counters: &mut CellCheckCounters<'_>,
) {
    use curvebook_doc::{Cell, MAX_TITLE_BYTES, TableArchetype, XColumnMode, truncate_utf8_to_bytes};
    use curvebook_format::csv::parse_cell_token;

    if layout.has_rt {
        let imported_rt: &[String] = match &imported_ds.archetype {
            TableArchetype::Xy(t) => &t.row_titles,
            TableArchetype::Column(t) => &t.row_titles,
            TableArchetype::Grouped(t) => &t.row_titles,
            TableArchetype::Contingency(t) => &t.row_titles,
            TableArchetype::Survival(t) => &t.row_titles,
            TableArchetype::PartsOfWhole(t) => &t.slice_labels,
            TableArchetype::MultipleVariables(t) => &t.row_titles,
            TableArchetype::Nested(t) => &t.row_titles,
        };
        for (r, rec) in records.iter().enumerate() {
            let expected = truncate_utf8_to_bytes(rec.first().map(String::as_str).unwrap_or("").trim(), MAX_TITLE_BYTES);
            let actual = imported_rt.get(r).map(String::as_str).unwrap_or("");
            if expected != actual {
                counters.record_diff("row_title_mismatch");
            }
        }
    }

    match &imported_ds.archetype {
        TableArchetype::Xy(xy) if layout.x_csv_cols > 0 => {
            let x_subs = xy.x_mode.subcolumn_count();
            if x_subs != layout.x_csv_cols {
                counters.record_diff("x_subcolumn_count_mismatch");
            }
            for (r, rec) in records.iter().enumerate() {
                for s in 0..x_subs.min(layout.x_csv_cols) {
                    let raw = rec.get(layout.rt_cols + s).map(String::as_str).unwrap_or("");
                    let mut exp = parse_cell_token(raw, csv_opts);
                    if x_set.and_then(|xs| xs.replicates.get(s)).is_some_and(|rep| rep.excluded_rows.contains(&r)) {
                        exp.excluded = true;
                    }
                    let act = xy.x_cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty);
                    counters.check_cell(&exp, &act, "x_cell");
                }
            }
        }
        TableArchetype::Xy(xy) if sheet_meta.table.x_data_set.is_some() && layout.x_fmt == "series" => {
            let rep = x_set.and_then(|s| s.replicates.first());
            let exp_start = rep.and_then(|r| r.start_value).unwrap_or(0.0);
            let exp_step = rep.and_then(|r| r.interval).unwrap_or(1.0);
            match xy.x_mode {
                XColumnMode::GeneratedSequence { start, step, .. } => {
                    if !floats_close_1e12(start, exp_start) || !floats_close_1e12(step, exp_step) {
                        counters.record_diff("x_series_params_mismatch");
                    }
                }
                _ => counters.record_diff("x_series_mode_mismatch"),
            }
        }
        TableArchetype::Survival(surv) if sheet_meta.table.x_data_set.is_some() => {
            if layout.x_fmt == "series" {
                let rep = x_set.and_then(|s| s.replicates.first());
                let exp_start = rep.and_then(|r| r.start_value).unwrap_or(0.0);
                let exp_step = rep.and_then(|r| r.interval).unwrap_or(1.0);
                for r in 0..records.len().max(1) {
                    let val = exp_start + (r as f64) * exp_step;
                    let exp = if val.is_finite() { Cell::number(val) } else { Cell::empty() };
                    let act = surv.times.get(r).cloned().unwrap_or_else(Cell::empty);
                    counters.check_cell(&exp, &act, "survival_time");
                }
            } else {
                for (r, rec) in records.iter().enumerate() {
                    let raw = rec.get(layout.rt_cols).map(String::as_str).unwrap_or("");
                    let mut exp = parse_cell_token(raw, csv_opts);
                    if x_set.and_then(|xs| xs.replicates.first()).is_some_and(|rep| rep.excluded_rows.contains(&r)) {
                        exp.excluded = true;
                    }
                    let act = surv.times.get(r).cloned().unwrap_or_else(Cell::empty);
                    counters.check_cell(&exp, &act, "survival_time");
                }
            }
        }
        _ => {}
    }
}

fn compare_external_csv_against_datasheet(
    sheet_meta: &curvebook_format::prism::schema::ExternalDataSheetJson,
    x_set: Option<&curvebook_format::prism::schema::ExternalDataSetJson>,
    y_sets: &[curvebook_format::prism::schema::ExternalDataSetJson],
    csv_text: &str,
    imported_ds: &curvebook_doc::DataSheet,
    diff_classes: &mut BTreeMap<String, usize>,
) -> (usize, usize) {
    use curvebook_doc::{Cell, CellValue, DataSetColumn, TableArchetype};
    use curvebook_format::csv::{CsvOptions, parse_delimited_records};

    let csv_opts = CsvOptions { header_rows: 0, has_row_titles: false, parse_asterisk_exclusions: true, ..CsvOptions::csv() };
    let Ok(records) = parse_delimited_records(csv_text, &csv_opts) else {
        bump_key(diff_classes, "csv_parse_error");
        return (0, 1);
    };

    let mut counters = CellCheckCounters { cells_checked: 0, diffs: 0, diff_classes };
    let expected_rows = records.len().max(1);
    if imported_ds.archetype.row_count() != expected_rows {
        counters.record_diff("row_count_mismatch");
    }
    let has_rt = sheet_meta.table.row_titles_data_set.is_some();
    let rt_cols = usize::from(has_rt);

    let x_fmt = sheet_meta
        .table
        .x_data_set_format
        .as_deref()
        .or_else(|| x_set.and_then(|s| s.format.as_deref()))
        .unwrap_or("y_single")
        .trim()
        .to_ascii_lowercase();
    let x_csv_cols = if sheet_meta.table.x_data_set.is_none() {
        0
    } else {
        match x_fmt.as_str() {
            "series" => 0,
            "y_errorbar" | "date_se" => 2,
            _ => 1,
        }
    };
    let y_start = rt_cols + x_csv_cols;
    let layout = CsvLayoutSpec { has_rt, rt_cols, x_fmt: &x_fmt, x_csv_cols };

    compare_external_csv_x_and_titles(sheet_meta, x_set, &records, imported_ds, &csv_opts, &layout, &mut counters);

    // 3. Verify Y datasets.
    let raw_fmt = sheet_meta.table.data_format.as_deref().map(str::trim).unwrap_or("y_single").to_ascii_lowercase();
    let is_text_mode = matches!(raw_fmt.as_str(), "text" | "text_replicates");
    let default_stride = match raw_fmt.as_str() {
        "y_sd_n" | "y_se_n" | "y_cv_n" | "y_high_low" => 3,
        "y_sd" | "y_se" | "y_cv" | "y_plus_minus" => 2,
        "y_replicates" | "text_replicates" => {
            let max_ds = y_sets.iter().map(|ds| ds.replicates.len()).max().unwrap_or(1);
            sheet_meta.table.replicates_count.unwrap_or(max_ds).max(max_ds).max(1)
        }
        _ => 1,
    };

    let mut verify_ds_columns = |cols: &[DataSetColumn], target_subs: usize, censored_code: Option<i64>| {
        if cols.len() != y_sets.len() {
            counters.record_diff("y_column_count_mismatch");
        }
        let mut csv_col_base = y_start;
        for (col_idx, ds_meta) in y_sets.iter().enumerate() {
            let Some(act_col) = cols.get(col_idx) else {
                counters.record_diff("missing_y_column");
                break;
            };
            let ds_reps = ds_meta.replicates.len();
            let ds_width = if ds_reps > 0 { ds_reps } else { default_stride };
            let use_swap_3 = raw_fmt == "y_high_low" || (raw_fmt == "y_plus_minus" && ds_reps >= 3);
            let use_dup_2 = raw_fmt == "y_plus_minus" && !use_swap_3;
            if ((use_swap_3 || use_dup_2) && target_subs != 3) || (!use_swap_3 && !use_dup_2 && ds_width > target_subs) {
                counters.record_diff("y_subcolumn_width_mismatch");
            }

            for (r, rec) in records.iter().enumerate() {
                if use_swap_3 {
                    let c0 = parse_ext_cell_for_check(rec, csv_col_base, r, 0, ds_meta, false, &csv_opts);
                    let c_plus = parse_ext_cell_for_check(rec, csv_col_base + 1, r, 1, ds_meta, false, &csv_opts);
                    let c_minus = parse_ext_cell_for_check(rec, csv_col_base + 2, r, 2, ds_meta, false, &csv_opts);
                    for (s, exp) in [(0, &c0), (1, &c_minus), (2, &c_plus)] {
                        let act = act_col.cell(r, s).cloned().unwrap_or_else(Cell::empty);
                        counters.check_cell(exp, &act, "y_cell");
                    }
                } else if use_dup_2 {
                    let c0 = parse_ext_cell_for_check(rec, csv_col_base, r, 0, ds_meta, false, &csv_opts);
                    let c_err = parse_ext_cell_for_check(rec, csv_col_base + 1, r, 1, ds_meta, false, &csv_opts);
                    for (s, exp) in [(0, &c0), (1, &c_err), (2, &c_err)] {
                        let act = act_col.cell(r, s).cloned().unwrap_or_else(Cell::empty);
                        counters.check_cell(exp, &act, "y_cell");
                    }
                } else {
                    for s in 0..ds_width.min(target_subs) {
                        let mut exp = parse_ext_cell_for_check(rec, csv_col_base + s, r, s, ds_meta, is_text_mode, &csv_opts);
                        if s == 0
                            && exp.is_empty()
                            && let Some(cc) = censored_code
                            && ds_meta.replicates.first().is_some_and(|rep| rep.censored_rows.contains(&r))
                        {
                            exp.value = CellValue::Number(cc as f64);
                        }
                        let act = act_col.cell(r, s).cloned().unwrap_or_else(Cell::empty);
                        counters.check_cell(&exp, &act, "y_cell");
                    }
                }
            }
            csv_col_base = csv_col_base.saturating_add(ds_width);
        }
    };

    match &imported_ds.archetype {
        TableArchetype::Xy(t) => verify_ds_columns(&t.data_sets, t.y_subcolumn_mode.subcolumn_count(), None),
        TableArchetype::Column(t) => verify_ds_columns(&t.data_sets, t.subcolumn_mode.subcolumn_count(), None),
        TableArchetype::Grouped(t) => verify_ds_columns(&t.data_sets, t.subcolumn_mode.subcolumn_count(), None),
        TableArchetype::Contingency(t) => verify_ds_columns(&t.data_sets, 1, None),
        TableArchetype::PartsOfWhole(t) => verify_ds_columns(&t.data_sets, 1, None),
        TableArchetype::Survival(t) => verify_ds_columns(&t.cohorts, 1, Some(t.censored_code)),
        TableArchetype::MultipleVariables(mv) => {
            if mv.variables.len() != y_sets.len() {
                counters.record_diff("mv_variable_count_mismatch");
            }
            let mut csv_col_base = y_start;
            for (col_idx, ds_meta) in y_sets.iter().enumerate() {
                let Some(act_var) = mv.variables.get(col_idx) else {
                    counters.record_diff("missing_mv_variable");
                    break;
                };
                let is_str = ds_meta.replicates.first().and_then(|r| r.value_type.as_deref()).is_some_and(|vt| vt.eq_ignore_ascii_case("string"));
                for (r, rec) in records.iter().enumerate() {
                    let exp = parse_ext_cell_for_check(rec, csv_col_base, r, 0, ds_meta, is_str, &csv_opts);
                    let act = act_var.cells.get(r).cloned().unwrap_or_else(Cell::empty);
                    counters.check_cell(&exp, &act, "mv_cell");
                }
                csv_col_base = csv_col_base.saturating_add(ds_meta.replicates.len().max(1));
            }
        }
        TableArchetype::Nested(nested) => {
            if nested.groups.len() != y_sets.len() {
                counters.record_diff("nested_group_count_mismatch");
            }
            let units = nested.groups.first().map_or(1, curvebook_doc::NestedGroupColumn::biological_unit_count).max(1);
            let mut csv_col_base = y_start;
            for (col_idx, ds_meta) in y_sets.iter().enumerate() {
                let Some(act_grp) = nested.groups.get(col_idx) else {
                    counters.record_diff("missing_nested_group");
                    break;
                };
                let ds_width = if ds_meta.replicates.is_empty() { units } else { ds_meta.replicates.len() };
                if ds_width > units {
                    counters.record_diff("nested_subcolumn_width_mismatch");
                }
                for (r, rec) in records.iter().enumerate() {
                    for s in 0..ds_width.min(units) {
                        let exp = parse_ext_cell_for_check(rec, csv_col_base + s, r, s, ds_meta, false, &csv_opts);
                        let act = act_grp.cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty);
                        counters.check_cell(&exp, &act, "nested_cell");
                    }
                }
                csv_col_base = csv_col_base.saturating_add(ds_width);
            }
        }
    }

    (counters.cells_checked, counters.diffs)
}

fn parse_ext_cell_for_check(
    rec: &[String],
    csv_col: usize,
    row_idx: usize,
    rep_idx: usize,
    ds_meta: &curvebook_format::prism::schema::ExternalDataSetJson,
    force_text: bool,
    csv_opts: &curvebook_format::csv::CsvOptions,
) -> curvebook_doc::Cell {
    use curvebook_doc::Cell;
    use curvebook_format::csv::parse_cell_token;

    let raw = rec.get(csv_col).map(String::as_str).unwrap_or("");
    let mut cell = if force_text {
        let trimmed = raw.trim();
        if trimmed.is_empty() { Cell::empty() } else { Cell::text(trimmed) }
    } else {
        parse_cell_token(raw, csv_opts)
    };
    if ds_meta.replicates.get(rep_idx).is_some_and(|rep| rep.excluded_rows.contains(&row_idx)) {
        cell.excluded = true;
    }
    cell
}

fn floats_close_1e12(a: f64, b: f64) -> bool {
    let a = if a == 0.0 { 0.0 } else { a };
    let b = if b == 0.0 { 0.0 } else { b };
    let tol = 1e-12 * a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= tol
}

pub(super) fn resolve_transform_output_dataset_indices(
    sheet_obj: &serde_json::Map<String, Value>,
    source_uid: Option<&str>,
    selected_data_sets: &[usize],
    positions: &curvebook_format::ExternalDataSetPositions,
    cached_y_count: usize,
) -> Vec<usize> {
    if !selected_data_sets.is_empty() && selected_data_sets.len() == cached_y_count {
        return selected_data_sets.to_vec();
    }
    if let Some(src) = source_uid
        && let Some(items) = sheet_obj.get("inputDataSets").and_then(Value::as_array)
    {
        let mapped: Vec<usize> = items
            .iter()
            .filter_map(|item| item.as_str().or_else(|| item.get("uid").and_then(Value::as_str)))
            .filter_map(|uid| positions.get(uid).and_then(|(owner, pos)| (owner == src).then_some(*pos)))
            .collect();
        if mapped.len() == cached_y_count {
            return mapped;
        }
    }
    (0..cached_y_count).collect()
}
/// Per-archive lookup tables shared by the analysis diagnostics pass.
struct ArchiveSourceMaps<'a> {
    data_uid_to_sheet_id: &'a BTreeMap<String, curvebook_doc::SheetId>,
    data_set_positions: &'a curvebook_format::ExternalDataSetPositions,
}

fn read_analysis_json(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    analysis_uid: &str,
    filename: &str,
) -> Option<Value> {
    let curvebook_format::prism::schema::IdLookup::Found(path) = id_index.find_analysis_entry(analysis_uid, filename) else {
        return None;
    };
    let bytes = zip_index.read_entry(&path).ok()??;
    serde_json::from_slice::<Value>(&bytes).ok()
}

fn record_blocked_analysis(
    diag_entry: &mut AnalysisClassDiagnosticSummary,
    variant_label: String,
    design_key: curvebook_format::AnalysisDesignKey,
    reasons: &[String],
) {
    diag_entry.translated_blocked += 1;
    diag_entry.variant_mut(variant_label, design_key).translated_blocked += 1;
    for opt in reasons {
        bump_count(&mut diag_entry.blocking_reason_classes, classify_blocking_option(opt));
    }
}

fn run_archive_analysis_diagnostics(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    doc_index: &curvebook_format::prism::schema::ExternalDocumentIndex,
    source_maps: &ArchiveSourceMaps<'_>,
    imported_doc: &curvebook_doc::ProjectDocument,
    record_id: &str,
    pipeline: &mut EnginePipelineSummary,
) {
    use curvebook_doc::{AnalysisSpec, ProjectDocument, ResultSheet, ResultStatus, SheetId};
    use curvebook_format::{
        CACHED_SCALAR_LINKS, CachedTransformTable, cached_values_for_link, check_control_in_selection, check_source_sheet_option_compatibility,
        compare_recomputed_against_cached_results, compare_recomputed_transform_against_cached_table, count_analyzable_finite_cells,
        extract_analysis_design_key, find_analysis_mapping, load_cached_transform_table, primary_input_data_sheet_uid, resolve_selected_data_sets,
        translate_analysis_parameters,
    };

    for analysis_uid in &doc_index.analysis_sheet_ids {
        let Some(sheet_val) = read_analysis_json(zip_index, id_index, analysis_uid, "sheet.json") else {
            continue;
        };
        let Some(sheet_obj) = sheet_val.as_object() else {
            continue;
        };

        let raw_class = sheet_obj.get("analysisClass").and_then(Value::as_str).unwrap_or("UNKNOWN").trim();
        let class_key = if raw_class.is_empty() { String::from("UNKNOWN") } else { raw_class.to_owned() };
        let mapping_row = find_analysis_mapping(&class_key);

        let diag_entry = pipeline.archive_analysis_diagnostics.entry(class_key.clone()).or_insert_with(|| {
            let (status, kind_label) = match mapping_row {
                Some(row) => (class_mapping_status(row.foreign_class), row.curvebook_kind_label),
                None => ("Unmapped", "<unmapped>"),
            };
            AnalysisClassDiagnosticSummary {
                mapping_status: status.to_owned(),
                curvebook_kind: kind_label.to_owned(),
                ..AnalysisClassDiagnosticSummary::default()
            }
        });
        diag_entry.analyses_observed += 1;

        let Some(row) = mapping_row else {
            continue;
        };

        let Some(params_val) = read_analysis_json(zip_index, id_index, analysis_uid, "parameters.json") else {
            diag_entry.translated_blocked += 1;
            bump_key(&mut diag_entry.blocking_reason_classes, "missing_parameters_json");
            continue;
        };
        let design_key = extract_analysis_design_key(&class_key, &params_val);
        let variant_label = design_key.canonical_label();
        let Some(mut translated) = translate_analysis_parameters(&class_key, &params_val) else {
            continue;
        };
        let source_uid = primary_input_data_sheet_uid(sheet_obj, source_maps.data_uid_to_sheet_id);
        let selected_data_sets = match resolve_selected_data_sets(sheet_obj, source_uid, source_maps.data_set_positions) {
            Ok(sel) => sel,
            Err(reason) => {
                translated.blocking_options.push(reason);
                Vec::new()
            }
        };
        if let Err(reason) = check_control_in_selection(&translated.kind, &selected_data_sets) {
            translated.blocking_options.push(reason);
        }
        if !translated.blocking_options.is_empty() {
            record_blocked_analysis(diag_entry, variant_label, design_key, &translated.blocking_options);
            continue;
        }
        diag_entry.translated_clean += 1;

        // Resolve the primary input DataSheet exactly as the importer does.
        let source_ds = source_uid
            .and_then(|uid| source_maps.data_uid_to_sheet_id.get(uid))
            .and_then(|sid| imported_doc.data_sheet(sid))
            .filter(|ds| translated.kind.is_compatible_with(ds.archetype.kind()));
        let Some(source_ds) = source_ds else {
            diag_entry.incompatible_or_unresolved_source += 1;
            continue;
        };
        if let Err(reason) = check_source_sheet_option_compatibility(&class_key, &params_val, source_ds) {
            diag_entry.translated_clean = diag_entry.translated_clean.saturating_sub(1);
            record_blocked_analysis(diag_entry, variant_label, design_key, &[reason]);
            continue;
        }

        let is_transform_math = class_key.eq_ignore_ascii_case("TRNSFORM");
        let cached_transform_table =
            if is_transform_math { load_cached_transform_table(zip_index, id_index, analysis_uid, sheet_obj).ok().flatten() } else { None };
        let results_val = read_analysis_json(zip_index, id_index, analysis_uid, "results.json").unwrap_or(Value::Null);
        let cached_link_values: usize = if let Some(ref tbl) = cached_transform_table {
            CachedTransformTable::finite_value_count(tbl)
        } else {
            CACHED_SCALAR_LINKS
                .iter()
                .filter(|l| l.foreign_class.eq_ignore_ascii_case(&class_key))
                .map(|l| cached_values_for_link(l, &results_val).len())
                .sum()
        };
        diag_entry.cached_scalars_total = diag_entry.cached_scalars_total.saturating_add(cached_link_values);

        let recompute_outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<ResultSheet, String> {
            let mut tmp_doc = ProjectDocument::new("Diagnostic").map_err(|e| e.to_string())?;
            if let Some(info_id) = &source_ds.info_sheet_id
                && let Some(info) = imported_doc.info_sheet(info_id)
            {
                tmp_doc.add_info_sheet(info.clone()).map_err(|e| e.to_string())?;
            }
            tmp_doc.add_data_sheet(source_ds.clone()).map_err(|e| e.to_string())?;
            let mut spec = AnalysisSpec::new("diag-res", source_ds.id.clone(), translated.kind.clone()).map_err(|e| e.to_string())?;
            spec.selected_data_sets = selected_data_sets.clone();
            let rs = ResultSheet::new(spec).map_err(|e| e.to_string())?;
            tmp_doc.add_result_sheet(rs).map_err(|e| e.to_string())?;
            let _ = curvebook_engine::dag::recalculate_project_with_report(&mut tmp_doc).map_err(|e| e.to_string())?;
            tmp_doc.result_sheet(&SheetId::new("diag-res")).cloned().ok_or_else(|| String::from("missing diagnostic result sheet"))
        }));

        match recompute_outcome {
            Err(_) => {
                diag_entry.recompute_panics += 1;
                diag_entry.variant_mut(variant_label, design_key).recompute_panics += 1;
            }
            Ok(Ok(recomputed)) if recomputed.status == ResultStatus::UpToDate => {
                diag_entry.recomputed_ok += 1;
                let recomputed_val_count = if is_transform_math { count_analyzable_finite_cells(&recomputed) } else { recomputed.scalars.len() };
                diag_entry.recomputed_scalars_total = diag_entry.recomputed_scalars_total.saturating_add(recomputed_val_count);
                let cmp = if let Some(ref tbl) = cached_transform_table {
                    let out_indices = resolve_transform_output_dataset_indices(
                        sheet_obj,
                        source_uid,
                        &selected_data_sets,
                        source_maps.data_set_positions,
                        tbl.y_data_sets.len(),
                    );
                    compare_recomputed_transform_against_cached_table(&recomputed, tbl, &out_indices, row.absolute_tolerance, row.relative_tolerance)
                } else {
                    compare_recomputed_against_cached_results(&recomputed, &class_key, &results_val, row.absolute_tolerance, row.relative_tolerance)
                };
                let pw_agreed = cmp.pairwise_compared_count.saturating_sub(cmp.pairwise_disagreements);
                let variant = diag_entry.variant_mut(variant_label, design_key);
                variant.recomputed_ok += 1;
                variant.pairwise_compared = variant.pairwise_compared.saturating_add(cmp.pairwise_compared_count);
                variant.pairwise_agreed = variant.pairwise_agreed.saturating_add(pw_agreed);
                if cmp.compared_count > 0 {
                    variant.analyses_compared += 1;
                    variant.source_records_compared.insert(record_id.to_owned());
                    if cmp.disagreements.is_empty() {
                        variant.analyses_fully_agreed += 1;
                    }
                } else if cached_link_values > 0 {
                    variant.cached_uncompared += 1;
                }
                for d in &cmp.disagreements {
                    bump_key(&mut variant.disagreed_scalar_keys, &d.key);
                }
                merge_counts(&mut diag_entry.compared_scalar_keys, &cmp.compared_by_key);
                diag_entry.scalars_compared = diag_entry.scalars_compared.saturating_add(cmp.compared_count);
                diag_entry.scalars_disagreed = diag_entry.scalars_disagreed.saturating_add(cmp.disagreements.len());
                diag_entry.scalars_agreed = diag_entry.scalars_agreed.saturating_add(cmp.compared_count.saturating_sub(cmp.disagreements.len()));
                diag_entry.pairwise_compared = diag_entry.pairwise_compared.saturating_add(cmp.pairwise_compared_count);
                diag_entry.pairwise_agreed = diag_entry.pairwise_agreed.saturating_add(pw_agreed);
                for d in &cmp.disagreements {
                    bump_key(&mut diag_entry.disagreed_scalar_keys, &d.key);
                }
            }
            Ok(Err(_) | Ok(_)) => {
                diag_entry.recomputed_failed += 1;
                diag_entry.variant_mut(variant_label, design_key).recomputed_failed += 1;
            }
        }
    }
}

fn fold_conformance_report(
    conf: &ConformanceReport,
    conformant: &mut usize,
    non_conformant: &mut usize,
    violations: &mut BTreeMap<String, usize>,
    insufficient: &mut BTreeMap<String, usize>,
) {
    if conf.has_non_conformant() {
        *non_conformant += 1;
        for v in &conf.violations {
            bump_key(violations, v);
        }
    } else {
        *conformant += 1;
    }
    for (feat, outcome) in &conf.feature_outcomes {
        if matches!(outcome, FeatureOutcome::InsufficientCorpusCoverage { .. }) {
            bump_key(insufficient, feat);
        }
    }
}

pub(super) fn evaluate_pzfx_corpus_conformance(
    pzfx_profile: &DialectProfile,
    reexported_candidates: &[(CandidateStructure, BTreeSet<String>)],
    out: &mut PzfxConformanceSummary,
) {
    use curvebook_format::{PZFX_FEATURE_CORPUS_COVERAGE, PzfxFeatureCoverageStatus, compare_pzfx_data_layer, export_pzfx_bytes, import_pzfx_bytes};

    out.static_table_rows_total = PZFX_FEATURE_CORPUS_COVERAGE.len();
    for row in PZFX_FEATURE_CORPUS_COVERAGE {
        match row.status {
            PzfxFeatureCoverageStatus::Conformant => out.static_table_conformant_rows += 1,
            PzfxFeatureCoverageStatus::InsufficientCoverage => out.static_table_insufficient_rows += 1,
        }
    }

    if pzfx_profile.total_files < MIN_CONFORMANCE_FILES || pzfx_profile.total_sources < MIN_CONFORMANCE_SOURCES {
        return;
    }
    out.evaluated = true;

    // 1. Verify tracked `PZFX_FEATURE_CORPUS_COVERAGE` static table sync against real corpus profile.
    let static_rows: Vec<StaticFeatureCoverage> = PZFX_FEATURE_CORPUS_COVERAGE
        .iter()
        .map(|row| StaticFeatureCoverage {
            feature: row.feature,
            declared: match row.status {
                PzfxFeatureCoverageStatus::Conformant => DeclaredCoverage::Conformant,
                PzfxFeatureCoverageStatus::InsufficientCoverage => DeclaredCoverage::InsufficientCoverage,
            },
        })
        .collect();
    if let Err(sync_errs) = verify_static_coverage_table(pzfx_profile, &static_rows) {
        out.static_table_sync_errors = sync_errs;
    }

    // 2. Broad synthetic CurveBook project suite covering every archetype, subcolumn mode, X mode,
    //    metadata feature, and table dimension tier (§6.3 items 3–5).
    let synthetic_docs = build_synthetic_pzfx_conformance_suite();
    out.synthetic_cases_total = synthetic_docs.len();
    for (case_label, doc) in synthetic_docs {
        let Ok(rep1) = export_pzfx_bytes(&doc) else {
            out.synthetic_non_conformant_cases += 1;
            bump_count(&mut out.synthetic_violations, format!("synthetic_export_failed:{case_label}"));
            continue;
        };
        let Ok(rep2) = export_pzfx_bytes(&doc) else {
            out.synthetic_non_conformant_cases += 1;
            bump_count(&mut out.synthetic_violations, format!("synthetic_export2_failed:{case_label}"));
            continue;
        };
        if rep1.bytes == rep2.bytes {
            out.synthetic_determinism_ok += 1;
        }
        match import_pzfx_bytes(&rep1.bytes) {
            Ok(reimp) => {
                let diff = compare_pzfx_data_layer(&doc, &reimp.document);
                if diff.is_identical() {
                    out.synthetic_roundtrip_ok += 1;
                } else {
                    out.synthetic_roundtrip_diffs += 1;
                    for d in &diff.differences {
                        let cls = classify_pzfx_diff_location(&d.location);
                        bump_count(&mut out.synthetic_violations, format!("synthetic_roundtrip_diff:{case_label}:{cls}"));
                    }
                }
            }
            Err(_) => {
                out.synthetic_roundtrip_diffs += 1;
                bump_count(&mut out.synthetic_violations, format!("synthetic_reimport_failed:{case_label}"));
            }
        }

        let warned_insufficient = collect_warned_insufficient(&rep1.warnings, None);
        let Some(obs) = observe_pzfx_bytes(&rep1.bytes, "synthetic", "unix:0", "synthetic", "synthetic:0", "internal") else {
            out.synthetic_non_conformant_cases += 1;
            bump_count(&mut out.synthetic_violations, format!("synthetic_observe_failed:{case_label}"));
            continue;
        };
        let cand = candidate_from_pzfx_observation(&obs);
        let conf = check_conformance_with_warned_gaps(pzfx_profile, &cand, &warned_insufficient);
        fold_conformance_report(
            &conf,
            &mut out.synthetic_conformant_cases,
            &mut out.synthetic_non_conformant_cases,
            &mut out.synthetic_violations,
            &mut out.synthetic_insufficient_features,
        );
    }

    // 3. Re-exported real corpus `.pzfx` files checked against `pzfx_profile`.
    out.reexported_files_checked = reexported_candidates.len();
    for (cand, warned_insufficient) in reexported_candidates {
        let conf = check_conformance_with_warned_gaps(pzfx_profile, cand, warned_insufficient);
        fold_conformance_report(
            &conf,
            &mut out.reexported_conformant_files,
            &mut out.reexported_non_conformant_files,
            &mut out.reexported_violations,
            &mut out.reexported_insufficient_features,
        );
    }
}

fn single_sheet_doc(proj_title: &str, sheet_title: &str, archetype: curvebook_doc::TableArchetype) -> Option<curvebook_doc::ProjectDocument> {
    let mut doc = curvebook_doc::ProjectDocument::new(proj_title).ok()?;
    doc.add_data_sheet(curvebook_doc::DataSheet::new("Table0", sheet_title, archetype).ok()?).ok()?;
    Some(doc)
}

fn fill_datasets(
    cols: &mut [curvebook_doc::DataSetColumn],
    rows: usize,
    subs: usize,
    title_prefix: Option<&str>,
    mut cell_fn: impl FnMut(usize, usize, usize) -> curvebook_doc::Cell,
) {
    for (c, ds) in cols.iter_mut().enumerate() {
        if let Some(prefix) = title_prefix {
            ds.title = format!("{prefix} {}", c + 1);
        }
        for r in 0..rows {
            for s in 0..subs {
                if let Some(slot) = ds.cell_mut(r, s) {
                    *slot = cell_fn(c, r, s);
                }
            }
        }
    }
}

fn build_synthetic_pzfx_conformance_suite() -> Vec<(&'static str, curvebook_doc::ProjectDocument)> {
    let mut cases = Vec::new();
    push_synthetic_xy_and_column_cases(&mut cases);
    push_synthetic_grouped_and_other_archetypes(&mut cases);
    push_synthetic_metadata_and_wide_cases(&mut cases);
    cases
}

fn push_synthetic_xy_and_column_cases(cases: &mut Vec<(&'static str, curvebook_doc::ProjectDocument)>) {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, SequenceProgression, SubcolumnMode, TableArchetype, XColumnMode, XyTable};

    let all_subcol_modes: &[(&'static str, SubcolumnMode)] = &[
        ("single", SubcolumnMode::Single),
        ("rep3", SubcolumnMode::RawReplicates(3)),
        ("mean_sd", SubcolumnMode::MeanSd),
        ("mean_sem", SubcolumnMode::MeanSem),
        ("mean_sd_n", SubcolumnMode::MeanSdN),
        ("mean_sem_n", SubcolumnMode::MeanSemN),
        ("mean_cv_n", SubcolumnMode::MeanCvN),
        ("mean_low_high", SubcolumnMode::MeanLowHigh),
        ("upper_lower_limits", SubcolumnMode::UpperLowerLimits),
        ("median_iqr", SubcolumnMode::MedianIqr),
    ];

    for &(tag, mode) in all_subcol_modes {
        if let Ok(mut xy) = XyTable::new(mode, 2, 3) {
            xy.x_title = String::from("Dose");
            xy.x_display_decimals = Some(2);
            for (r, row) in xy.x_cells.iter_mut().take(3).enumerate() {
                if let Some(slot) = row.first_mut() {
                    *slot = Cell::number((r + 1) as f64);
                }
            }
            for ds in &mut xy.data_sets {
                ds.display_decimals = Some(3);
            }
            fill_datasets(&mut xy.data_sets, 3, mode.subcolumn_count(), Some("Series"), |c, r, s| {
                if r == 2 && s == 0 && c == 0 { Cell::excluded_number(10.0 + (r + c + s) as f64) } else { Cell::number(5.0 + (r * 2 + c + s) as f64) }
            });
            if let Some(doc) = single_sheet_doc("Synthetic XY", "XY Study", TableArchetype::Xy(xy)) {
                cases.push((tag, doc));
            }
        }
        if !matches!(mode, SubcolumnMode::RawReplicates(_)) {
            let hint = if mode.is_pre_summarized() { ColumnDesignHint::PrecomputedError } else { ColumnDesignHint::UnpairedReplicates };
            if let Ok(mut col) = ColumnTable::new_with_subcolumns(hint, mode, 2, 3) {
                fill_datasets(&mut col.data_sets, 3, mode.subcolumn_count(), Some("Group"), |c, r, s| Cell::number(20.0 + (r + c + s) as f64));
                if let Some(doc) = single_sheet_doc("Synthetic Column", "Column Study", TableArchetype::Column(col)) {
                    cases.push((tag, doc));
                }
            }
        }
    }

    let x_mode_specs: &[(&'static str, XColumnMode)] = &[
        ("xy_x_seq", XColumnMode::GeneratedSequence { start: 0.0, step: 2.5, progression: SequenceProgression::Arithmetic }),
        ("xy_x_time", XColumnMode::DateOrElapsedTime { unit_label: String::from("Time") }),
        ("xy_x_err_sd", XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }),
        ("xy_x_err_sem", XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSem }),
    ];
    for (tag, x_mode) in x_mode_specs {
        if let Ok(mut xy) = XyTable::new_with_x_mode(x_mode.clone(), SubcolumnMode::Single, 1, 3) {
            xy.x_title = String::from("Time");
            for (r, row) in xy.x_cells.iter_mut().take(3).enumerate() {
                for (s, slot) in row.iter_mut().take(x_mode.subcolumn_count()).enumerate() {
                    *slot = Cell::number((r + 1) as f64 + 0.1 * (s as f64));
                }
            }
            fill_datasets(&mut xy.data_sets, 3, 1, None, |_, r, _| Cell::number(10.0 + (r as f64)));
            if let Some(doc) = single_sheet_doc("Synthetic XY XMode", "XY XMode", TableArchetype::Xy(xy)) {
                cases.push((tag, doc));
            }
        }
    }
}

fn push_synthetic_grouped_and_other_archetypes(cases: &mut Vec<(&'static str, curvebook_doc::ProjectDocument)>) {
    use curvebook_doc::{
        Cell, ContingencyTable, GroupedTable, MultipleVariablesTable, NestedTable, PartsOfWholeTable, SubcolumnMode, SurvivalTable, TableArchetype,
        VariableRole,
    };

    for &(tag, mode) in &[
        ("grouped_rep1", SubcolumnMode::RawReplicates(1)),
        ("grouped_rep3", SubcolumnMode::RawReplicates(3)),
        ("grouped_sdn", SubcolumnMode::MeanSdN),
        ("grouped_sen", SubcolumnMode::MeanSemN),
    ] {
        if let Ok(mut grp) = GroupedTable::new(mode, 2, 2) {
            grp.row_titles = vec![String::from("Control"), String::from("Treated")];
            let subs = mode.subcolumn_count();
            if subs > 1 {
                for ds in &mut grp.data_sets {
                    ds.subcolumn_titles = (0..subs).map(|s| format!("Sub {}", s + 1)).collect();
                }
            }
            fill_datasets(&mut grp.data_sets, 2, subs, Some("Dose"), |c, r, s| Cell::number(30.0 + (r + c + s) as f64));
            if let Some(doc) = single_sheet_doc("Synthetic Grouped", "Grouped Study", TableArchetype::Grouped(grp)) {
                cases.push((tag, doc));
            }
        }
    }
    if let Ok(mut cont) = ContingencyTable::new(2, 2) {
        cont.row_titles = vec![String::from("Positive"), String::from("Negative")];
        fill_datasets(&mut cont.data_sets, 2, 1, Some("Arm"), |c, r, _| Cell::number((10 + c * 5 + r * 3) as f64));
        if let Some(doc) = single_sheet_doc("Synthetic Contingency", "Contingency", TableArchetype::Contingency(cont)) {
            cases.push(("contingency", doc));
        }
    }
    if let Ok(mut surv) = SurvivalTable::new(2, 3) {
        surv.time_title = String::from("Days");
        for (slot, t) in surv.times.iter_mut().zip([5.0, 12.0, 20.0]) {
            *slot = Cell::number(t);
        }
        if let Some(slot) = surv.cohorts.first_mut().and_then(|c| c.cell_mut(0, 0)) {
            *slot = Cell::number(1.0);
        }
        if let Some(slot) = surv.cohorts.get_mut(1).and_then(|c| c.cell_mut(1, 0)) {
            *slot = Cell::number(0.0);
        }
        if let Some(doc) = single_sheet_doc("Synthetic Survival", "Survival", TableArchetype::Survival(surv)) {
            cases.push(("survival", doc));
        }
    }
    if let Ok(mut pow) = PartsOfWholeTable::new(1, 3) {
        pow.slice_labels = vec![String::from("A"), String::from("B"), String::from("C")];
        let vals = [25.0, 50.0, 25.0];
        fill_datasets(&mut pow.data_sets, 3, 1, None, |_, r, _| Cell::number(vals.get(r).copied().unwrap_or(0.0)));
        if let Some(doc) = single_sheet_doc("Synthetic PartsOfWhole", "Parts", TableArchetype::PartsOfWhole(pow)) {
            cases.push(("parts_of_whole", doc));
        }
    }
    if let Ok(mut mv) = MultipleVariablesTable::new(2, 2) {
        if let Some(v0) = mv.variables.first_mut() {
            v0.title = String::from("Age");
            v0.role = VariableRole::Continuous;
            v0.cells = vec![Cell::number(34.0), Cell::number(41.0)];
        }
        if let Some(v1) = mv.variables.get_mut(1) {
            v1.title = String::from("Cohort");
            v1.role = VariableRole::Categorical;
            v1.cells = vec![Cell::text("Alpha"), Cell::text("Beta")];
        }
        if let Some(doc) = single_sheet_doc("Synthetic MV", "Multivariable", TableArchetype::MultipleVariables(mv)) {
            cases.push(("multivariable", doc));
        }
    }
    if let Ok(mut nested) = NestedTable::new(2, 3, 2) {
        for (g, grp) in nested.groups.iter_mut().enumerate() {
            grp.title = format!("Arm {}", g + 1);
            grp.subcolumn_titles = vec![format!("A{g}U1"), format!("A{g}U2"), format!("A{g}U3")];
            for (r, row) in grp.cells.iter_mut().take(2).enumerate() {
                for (s, slot) in row.iter_mut().take(3).enumerate() {
                    *slot = Cell::number((10 + g * 5 + r + s) as f64);
                }
            }
        }
        if let Some(doc) = single_sheet_doc("Synthetic Nested", "Nested", TableArchetype::Nested(nested)) {
            cases.push(("nested", doc));
        }
    }
}

fn push_synthetic_metadata_and_wide_cases(cases: &mut Vec<(&'static str, curvebook_doc::ProjectDocument)>) {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, FloatingNote, InfoConstant, InfoSheet, ProjectDocument, RectPt, SheetId,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_palette::Rgba8;

    let rich = (|| -> Option<ProjectDocument> {
        let mut doc = ProjectDocument::new("Synthetic Rich Metadata").ok()?;
        let mut info0 = InfoSheet::new_preseeded("Info0", "Project Info").ok()?;
        let mut info1 = InfoSheet::new_preseeded("Info1", "Table Info").ok()?;
        let mut xy = XyTable::new(SubcolumnMode::MeanSd, 1, 2).ok()?;
        info0.notes_markdown = String::from("Primary notes");
        info0.constants = vec![
            InfoConstant::new("Experiment Date", ConstantValue::Date(String::from("2026-11-26")), None).ok()?,
            InfoConstant::new("Lot", ConstantValue::Number(42.0), None).ok()?,
        ];
        info1.notes_markdown = String::from("Embedded info notes");
        info1.constants = vec![InfoConstant::new("Protocol", ConstantValue::Text(String::from("Standard")), None).ok()?];
        if let Some(slot) = xy.x_cells.first_mut().and_then(|row| row.first_mut()) {
            *slot = Cell::number(1.0);
        }
        if let Some(ds) = xy.data_sets.first_mut() {
            for (s, v) in [(0, 12.0), (1, 1.5)] {
                if let Some(slot) = ds.cell_mut(0, s) {
                    *slot = Cell::number(v);
                }
            }
        }
        let mut sheet = DataSheet::new("Table0", "**Bold** *Italic* H~2~O x^2^", TableArchetype::Xy(xy)).ok()?;
        sheet.color_tag = Some(Rgba8::rgb(255, 255, 0));
        sheet.info_sheet_id = Some(info1.id.clone());
        sheet.floating_notes.push(FloatingNote::new("Note0", RectPt::new(10.0, 20.0, 180.0, 60.0), "**Note** line1\n*line2*"));
        doc.add_info_sheet(info0).ok()?;
        doc.add_info_sheet(info1).ok()?;
        doc.add_data_sheet(sheet).ok()?;
        let _ = doc.select_in_navigator(&SheetId::new("Info0"));
        Some(doc)
    })();
    if let Some(doc) = rich {
        cases.push(("rich_metadata", doc));
    }
    for (tag, proj_title, sheet_title, col_count) in
        [("huge_table", "Synthetic HugeTable", "Huge", 105), ("table1024", "Synthetic Table1024", "Wide", 257)]
    {
        if let Ok(mut col) = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, col_count, 1) {
            fill_datasets(&mut col.data_sets, 1, 1, None, |c, _, _| Cell::number(c as f64));
            if let Some(doc) = single_sheet_doc(proj_title, sheet_title, TableArchetype::Column(col)) {
                cases.push((tag, doc));
            }
        }
    }
}

pub(super) fn format_error_class(err: &curvebook_format::FormatError) -> &'static str {
    use curvebook_format::FormatError;
    match err {
        FormatError::Io(_) => "Io",
        FormatError::Json(_) => "Json",
        FormatError::Doc(_) => "Doc",
        FormatError::InvalidZip { .. } => "InvalidZip",
        FormatError::CorruptCrc { .. } => "CorruptCrc",
        FormatError::UnsupportedCompression { .. } => "UnsupportedCompression",
        FormatError::ZipBomb { .. } => "ZipBomb",
        FormatError::FileTooLarge { .. } => "FileTooLarge",
        FormatError::UnsafePath { .. } => "UnsafePath",
        FormatError::DuplicateEntry { .. } => "DuplicateEntry",
        FormatError::MissingArchiveEntry { .. } => "MissingArchiveEntry",
        FormatError::UnsupportedSchemaVersion { .. } => "UnsupportedSchemaVersion",
        FormatError::InvalidArchiveKind { .. } => "InvalidArchiveKind",
        FormatError::DependencyCycle { .. } => "DependencyCycle",
        FormatError::NonFiniteFloat { .. } => "NonFiniteFloat",
        FormatError::CsvParse { .. } => "CsvParse",
        FormatError::XmlParse { .. } => "XmlParse",
        FormatError::XmlDepthExceeded { .. } => "XmlDepthExceeded",
        FormatError::UnsupportedFormat { .. } => "UnsupportedFormat",
        FormatError::InvalidPipeline { .. } => "InvalidPipeline",
        FormatError::ExportRefused { .. } => "ExportRefused",
        FormatError::InvalidJournal { .. } => "InvalidJournal",
        FormatError::JournalLimitExceeded { .. } => "JournalLimitExceeded",
        FormatError::WorksheetRangeExceeded { .. } => "WorksheetRangeExceeded",
    }
}

pub(super) fn check_verified_design_gates(
    diagnostics: &BTreeMap<String, AnalysisClassDiagnosticSummary>,
    verified_designs: &[curvebook_format::VerifiedAnalysisDesign],
    failures: &mut Vec<String>,
) {
    use curvebook_format::{
        MIN_VERIFIED_DESIGN_AGREEMENT_DEN, MIN_VERIFIED_DESIGN_AGREEMENT_NUM, MIN_VERIFIED_DESIGN_ANALYSES, MIN_VERIFIED_DESIGN_SOURCES,
    };

    for vd in verified_designs {
        let label = vd.design_key().canonical_label();
        let Some(variant) = diagnostics.get(vd.foreign_class).and_then(|cls| cls.variants.get(&label)) else {
            failures.push(format!(
                "VERIFIED_ANALYSIS_DESIGNS `{label}` missing from corpus diagnostics (requires >= {MIN_VERIFIED_DESIGN_ANALYSES} analyses)"
            ));
            continue;
        };
        if variant.analyses_compared < MIN_VERIFIED_DESIGN_ANALYSES {
            failures.push(format!(
                "VERIFIED_ANALYSIS_DESIGNS `{label}` has only {} analyses compared (requires >= {MIN_VERIFIED_DESIGN_ANALYSES})",
                variant.analyses_compared
            ));
        }
        let sources = variant.source_records_compared.len();
        if sources < MIN_VERIFIED_DESIGN_SOURCES {
            failures.push(format!(
                "VERIFIED_ANALYSIS_DESIGNS `{label}` has only {sources} distinct source record(s) (requires >= {MIN_VERIFIED_DESIGN_SOURCES})"
            ));
        }
        let lhs = (variant.analyses_fully_agreed as u128).saturating_mul(MIN_VERIFIED_DESIGN_AGREEMENT_DEN as u128);
        let rhs = (variant.analyses_compared as u128).saturating_mul(MIN_VERIFIED_DESIGN_AGREEMENT_NUM as u128);
        if variant.analyses_compared > 0 && lhs < rhs {
            let pct = (variant.analyses_fully_agreed as f64) * 100.0 / (variant.analyses_compared as f64);
            failures.push(format!(
                "VERIFIED_ANALYSIS_DESIGNS `{label}` agreement {}/{} ({pct:.2}%) is below {MIN_VERIFIED_DESIGN_AGREEMENT_NUM}%",
                variant.analyses_fully_agreed, variant.analyses_compared
            ));
        }
        if variant.recompute_panics > 0 {
            failures.push(format!("VERIFIED_ANALYSIS_DESIGNS `{label}` recorded {} recompute panic(s)", variant.recompute_panics));
        }
        if variant.recomputed_failed > 0 {
            failures.push(format!("VERIFIED_ANALYSIS_DESIGNS `{label}` recorded {} failed recomputation(s)", variant.recomputed_failed));
        }
        if variant.cached_uncompared > 0 {
            failures.push(format!(
                "VERIFIED_ANALYSIS_DESIGNS `{label}` had {} analysis/analyses with cached results that compared 0 scalar keys",
                variant.cached_uncompared
            ));
        }
        if vd.requires_pairwise_check && variant.pairwise_compared == 0 {
            failures.push(format!("VERIFIED_ANALYSIS_DESIGNS `{label}` requires pairwise verification but recorded 0 pairwise comparisons"));
        }
    }
}

pub(super) fn enforce_strict_gates(summary: &CorpusRunSummary) -> Result<(), String> {
    let mut failures = Vec::new();
    if !summary.provenance_present {
        failures.push(String::from("provenance.tsv is missing"));
    }
    if summary.provenance_missing > 0 {
        failures.push(format!("{} format file(s) missing provenance.tsv entry", summary.provenance_missing));
    }
    if summary.provenance_hash_mismatch > 0 {
        failures.push(format!("{} file(s) failed SHA-256 verification", summary.provenance_hash_mismatch));
    }
    if summary.provenance_size_mismatch > 0 {
        failures.push(format!("{} file(s) failed byte-size verification", summary.provenance_size_mismatch));
    }
    if summary.provenance_missing_on_disk > 0 {
        failures.push(format!("{} provenance.tsv format entries missing on disk", summary.provenance_missing_on_disk));
    }
    if summary.read_errors > 0 {
        failures.push(format!("{} file read error(s)", summary.read_errors));
    }
    let p = &summary.pipeline;
    if !summary.structural_only && !p.enabled {
        failures.push(String::from(
            "engine pipeline is disabled under --strict (rebuild xtask with `--features docs-site` or unset `CURVEBOOK_INTEROP_NO_DELEGATE`)",
        ));
    }
    if p.panics > 0 || p.pzfx_export_panics > 0 || p.pzfx_reimport_panics > 0 || p.archive_graphs_preflight_panics > 0 {
        failures.push(format!(
            "panic(s) during CurveBook pipeline (import={}, pzfx_export={}, pzfx_reimport={}, graph_preflight={})",
            p.panics, p.pzfx_export_panics, p.pzfx_reimport_panics, p.archive_graphs_preflight_panics
        ));
    }
    if p.archive_graphs_preflight_err > 0 {
        failures.push(format!("{} rebuilt .prism graph preflight error(s)", p.archive_graphs_preflight_err));
    }
    let analysis_panics: usize = p.archive_analysis_diagnostics.values().map(|d| d.recompute_panics).sum();
    if analysis_panics > 0 {
        failures.push(format!("{analysis_panics} panic(s) during .prism analysis recomputation"));
    }
    if p.enabled {
        if p.pzfx_valid_import_err > 0 {
            failures.push(format!("{} unexpected .pzfx import error(s) on valid XML files", p.pzfx_valid_import_err));
        }
        if p.archive_valid_import_err > 0 {
            failures.push(format!("{} unexpected .prism import error(s) on valid archives", p.archive_valid_import_err));
        }
        if p.pzfx_export_err > 0 {
            failures.push(format!("{} .pzfx export error(s)", p.pzfx_export_err));
        }
        if p.pzfx_reimport_err > 0 {
            failures.push(format!("{} .pzfx re-import error(s)", p.pzfx_reimport_err));
        }
        if p.pzfx_reexport_diff_files > 0 {
            failures.push(format!(
                "{} .pzfx file(s) had {} data-layer diff(s) after re-export ({})",
                p.pzfx_reexport_diff_files,
                p.pzfx_reexport_diffs_total,
                format_map(&p.pzfx_reexport_diff_classes)
            ));
        }
        if p.engine_recalc_err > 0 {
            failures.push(format!("{} engine recalculation error(s)", p.engine_recalc_err));
        }
        if p.curvebook_roundtrip_unexpected_err > 0 || p.curvebook_roundtrip_diffs > 0 {
            failures.push(format!(
                ".curvebook round-trip failures (unexpected_err={}, safety_cap_err={}, diffs={})",
                p.curvebook_roundtrip_unexpected_err, p.curvebook_roundtrip_safety_cap_err, p.curvebook_roundtrip_diffs
            ));
        }
        {
            let missing_mappings: Vec<&str> = curvebook_format::ANALYSIS_MAPPINGS
                .iter()
                .map(|row| row.foreign_class)
                .filter(|cls| !p.archive_analysis_diagnostics.contains_key(*cls))
                .collect();
            if !missing_mappings.is_empty() {
                failures.push(format!(
                    "{} ANALYSIS_MAPPINGS row(s) missing from Step 7 diagnostics ({})",
                    missing_mappings.len(),
                    missing_mappings.join(", ")
                ));
            }
            if summary.archive_gate_met {
                check_verified_design_gates(&p.archive_analysis_diagnostics, curvebook_format::VERIFIED_ANALYSIS_DESIGNS, &mut failures);
            }
        }
        if p.archive_fidelity_diff_files > 0 {
            failures.push(format!(
                "{} .prism file(s) had {} data-layer diff(s) against CSV/JSON ({})",
                p.archive_fidelity_diff_files,
                p.archive_fidelity_diffs_total,
                format_map(&p.archive_fidelity_diff_classes)
            ));
        }
        let conf = &p.pzfx_conformance;
        if conf.evaluated {
            if !conf.static_table_sync_errors.is_empty() {
                failures.push(format!(
                    "PZFX_FEATURE_CORPUS_COVERAGE sync failed with {} error(s): {}",
                    conf.static_table_sync_errors.len(),
                    conf.static_table_sync_errors.join("; ")
                ));
            }
            if conf.synthetic_determinism_ok < conf.synthetic_cases_total {
                failures
                    .push(format!(".pzfx synthetic determinism failed ({}/{} identical)", conf.synthetic_determinism_ok, conf.synthetic_cases_total));
            }
            if conf.synthetic_roundtrip_diffs > 0 {
                failures.push(format!("{} .pzfx synthetic case(s) had round-trip data-layer diffs", conf.synthetic_roundtrip_diffs));
            }
            if conf.synthetic_non_conformant_cases > 0 {
                failures.push(format!(
                    "{} .pzfx synthetic case(s) failed §6.3 conformance ({})",
                    conf.synthetic_non_conformant_cases,
                    format_map(&conf.synthetic_violations)
                ));
            }
            if conf.reexported_non_conformant_files > 0 {
                failures.push(format!(
                    "{} re-exported corpus .pzfx file(s) failed §6.3 conformance ({})",
                    conf.reexported_non_conformant_files,
                    format_map(&conf.reexported_violations)
                ));
            }
        }
    }
    if failures.is_empty() { Ok(()) } else { Err(format!("interop-corpus --strict failed:\n  {}", failures.join("\n  "))) }
}
