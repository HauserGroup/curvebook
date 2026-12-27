//! Synthetic `.pzfx` writer conformance suite and `--strict` gate evaluation.

use std::collections::{BTreeMap, BTreeSet};

use super::pipeline::{PzfxConformanceSummary, candidate_from_pzfx_observation, classify_pzfx_diff_location, collect_warned_insufficient};
use super::profile::{
    CandidateStructure, ConformanceReport, DeclaredCoverage, DialectProfile, FeatureOutcome, StaticFeatureCoverage,
    check_conformance_with_warned_gaps, verify_static_coverage_table,
};
use crate::observe::observe_pzfx_bytes;
use crate::report::{AnalysisClassDiagnosticSummary, CorpusRunSummary, format_map};
use crate::{MIN_CONFORMANCE_FILES, MIN_CONFORMANCE_SOURCES, bump_count, bump_key};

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

pub(crate) fn evaluate_pzfx_corpus_conformance(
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
            v0.cells = vec![Cell::number(34.0), Cell::number(41.0)].into();
        }
        if let Some(v1) = mv.variables.get_mut(1) {
            v1.title = String::from("Cohort");
            v1.role = VariableRole::Categorical;
            v1.cells = vec![Cell::text("Alpha"), Cell::text("Beta")].into();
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
        FormatError::UnsupportedZip64 { .. } => "UnsupportedZip64",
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
        FormatError::XmlLimitExceeded { .. } => "XmlLimitExceeded",
        FormatError::XmlDepthExceeded { .. } => "XmlDepthExceeded",
        FormatError::UnsupportedFormat { .. } => "UnsupportedFormat",
        FormatError::InvalidPipeline { .. } => "InvalidPipeline",
        FormatError::ExportRefused { .. } => "ExportRefused",
        FormatError::InvalidJournal { .. } => "InvalidJournal",
        FormatError::LeaseContention { .. } => "LeaseContention",
        FormatError::JournalLimitExceeded { .. } => "JournalLimitExceeded",
        FormatError::WorksheetRangeExceeded { .. } => "WorksheetRangeExceeded",
        FormatError::ReadOnlyTarget { .. } => "ReadOnlyTarget",
        FormatError::ModifiedExternally { .. } => "ModifiedExternally",
    }
}

pub(crate) fn check_verified_design_gates(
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

pub(crate) fn enforce_strict_gates(summary: &CorpusRunSummary) -> Result<(), String> {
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
