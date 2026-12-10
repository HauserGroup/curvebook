//! §6.3 dialect profile, exclusion list, and static feature-coverage table verification.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::interop_corpus::{MIN_CONFORMANCE_FILES, MIN_CONFORMANCE_SOURCES};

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
