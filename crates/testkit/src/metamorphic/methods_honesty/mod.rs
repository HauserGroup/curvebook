//! Universal `honest-methods` oracle verifying that `ResultSheet` labels, footnotes,
//! checklists, assumptions, and generated methods-report narratives match the calculation
//! that actually ran (`docs/audit/classes.md`, `docs/pitfalls.md #10`).

mod effects_and_params;
mod executed_method;
mod multiplicity;
mod options_and_formula;
#[cfg(test)]
mod tests;
mod text;

use curvebook_doc::{AnalysisKind, ResultSheet, ResultStatus};

use self::effects_and_params::{check_effects_and_params_honesty, check_sheet_assumptions_and_checklist_honesty};
use self::executed_method::{check_executed_method_honesty, check_rm_shrinkage_checklist_honesty};
use self::multiplicity::{check_multiplicity_prose, check_result_sheet_multiplicity_labels};
use self::options_and_formula::check_options_and_formula_honesty;
use self::text::{affirms_any, extract_methods_prose, mentions_any, normalize_text};
use crate::metamorphic::runner::CoherenceViolation;

/// Inspect `sheet` directly (without a methods report string) for internal label dishonesty:
/// - Multiplicity table headers, summary row labels, and footnotes (`CB-1855` class: unadjusted
///   *P* values labelled adjusted, FDR *q* values labelled as FWER, named correction mismatches,
///   and `m` comparison-count mismatches).
/// - Confidence-level percentages on table CI column headers.
/// - Assumption/checklist and default-rationale contradictions (`CB-2034` class: paired/matched
///   analyses described as unpaired / independent groups).
#[must_use]
pub fn check_result_sheet_label_honesty(sheet: &ResultSheet) -> Vec<CoherenceViolation> {
    let mut violations = Vec::new();
    if !sheet.is_computed_readable() {
        return violations;
    }
    check_result_sheet_multiplicity_labels(sheet, &mut violations);
    check_sheet_assumptions_and_checklist_honesty(sheet, &mut violations);
    check_rm_shrinkage_checklist_honesty(sheet, &mut violations);
    violations
}

/// Check full `honest-methods` compliance for `sheet` and its generated `report_text`
/// (supporting `PlainText`, `Markdown`, and `LaTeX` in both `Methods` and `FullReport` scopes):
/// 1. Status & staleness honesty (`Failed`, `Imported`, `ImportedStale`, `Dirty`, `FrozenStale`).
/// 2. Table header, row label & footnote honesty (`CB-1855` class, via [`check_result_sheet_label_honesty`]).
/// 3. Multiplicity correction & comparison count (`m` / family size) honesty.
/// 4. Executed method, estimator, runtime *P*-value algorithm, CI-method & fallback honesty (`CB-2034` class).
/// 5. Ignored formula & ignored option honesty (`CB-2030` class).
/// 6. Effect-size omission & false-claim honesty (`CB-2035` class).
/// 7. Alpha, confidence level, sidedness, sphericity, pairing & sample-accounting honesty.
#[must_use]
pub fn check_methods_report_honesty(sheet: &ResultSheet, report_text: &str) -> Vec<CoherenceViolation> {
    let mut violations = Vec::new();
    let full_norm = normalize_text(report_text);

    // 1. Status & provenance gates (`Failed`, `Imported`, `ImportedStale`, `Dirty`, `FrozenStale`).
    if check_status_and_staleness_honesty(sheet, &full_norm, &mut violations) {
        return violations;
    }

    // 2. Direct ResultSheet label/header/footnote/checklist honesty (always checked for readable computed sheets).
    violations.extend(check_result_sheet_label_honesty(sheet));

    // Isolate the methods prose (stripping verbatim Stored Results Summary / Diagnostics tables in FullReport).
    let prose = extract_methods_prose(report_text);

    // 3. Multiplicity correction & comparison count (`m`) in methods prose.
    check_multiplicity_prose(sheet, &prose, &mut violations);

    // 4. Executed method, estimator, runtime P-value method, CI fallback & nonlinear overrides (`CB-2034`).
    check_executed_method_honesty(sheet, &prose, &mut violations);

    // 5. Ignored formula & ignored options (`CB-2030`).
    check_options_and_formula_honesty(sheet, &prose, &mut violations);

    // 6 & 7. Effect sizes (`CB-2035`), alpha/confidence, sidedness, sphericity, pairing & accounting.
    check_effects_and_params_honesty(sheet, &prose, &mut violations);

    violations
}

/// Check status, provenance, and staleness disclosure. Returns `true` when the sheet is not a
/// computed readable sheet (`Failed`, `Imported`, `ImportedStale`, or `Dirty`) and no further
/// computed-tab cross-checks should run.
fn check_status_and_staleness_honesty(sheet: &ResultSheet, full_norm: &str, violations: &mut Vec<CoherenceViolation>) -> bool {
    let id = sheet.id.as_str();

    if matches!(sheet.status, ResultStatus::Failed { .. }) {
        let discloses_failure = mentions_any(full_norm, &["failed", "did not complete", "could not", "did not produce"]);
        if !discloses_failure {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Failed sheet `{id}` does not disclose failure (CB-112)"),
            ));
        }
        if affirms_any(
            full_norm,
            &[
                "was performed",
                "were performed",
                "were conducted",
                "was conducted",
                "was fitted",
                "were fitted",
                "were compared",
                "was compared",
                "were evaluated",
                "was evaluated",
                "were computed",
                "was computed",
                "were calculated",
            ],
        ) {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Failed sheet `{id}` falsely claims analysis was performed/computed (CB-112)"),
            ));
        }
        return true;
    }

    let is_imported = sheet.provenance.is_imported()
        || matches!(sheet.status, ResultStatus::Imported | ResultStatus::ImportedStale)
        || matches!(sheet.analysis.kind, AnalysisKind::ImportedSnapshot(_));
    if is_imported {
        if !mentions_any(full_norm, &["imported", "snapshot"]) {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Imported sheet `{id}` does not disclose imported provenance (CB-113)"),
            ));
        }
        let falsely_claims_computed = full_norm.contains("was performed in curvebook")
            || full_norm.contains("were performed in curvebook")
            || (full_norm.contains("computed by curvebook") && !full_norm.contains("not computed by curvebook"));
        if falsely_claims_computed {
            violations.push(CoherenceViolation::new(
                "methods_report_dishonest",
                format!("methods_report for Imported sheet `{id}` falsely claims CurveBook performed it (CB-113)"),
            ));
        }
        if matches!(sheet.status, ResultStatus::ImportedStale)
            && !mentions_any(full_norm, &["stale", "out of date", "out-of-date", "outdated", "changed after import", "edited or removed"])
        {
            violations.push(CoherenceViolation::new(
                "staleness_undisclosed",
                format!("methods_report for ImportedStale sheet `{id}` does not disclose that the snapshot is stale / out of date"),
            ));
        }
        return true;
    }

    if matches!(sheet.status, ResultStatus::Dirty) {
        if !mentions_any(
            full_norm,
            &["dirty", "pending recalculation", "stale", "out of date", "out-of-date", "outdated", "not up to date", "needs recalculation"],
        ) {
            violations.push(CoherenceViolation::new(
                "staleness_undisclosed",
                format!("methods_report for Dirty (out-of-date) sheet `{id}` does not disclose that recalculation is pending / out of date"),
            ));
        }
        return true;
    }

    if matches!(sheet.status, ResultStatus::FrozenStale)
        && !mentions_any(full_norm, &["stale", "out of date", "out-of-date", "outdated", "changed while frozen", "frozen snapshot"])
    {
        violations.push(CoherenceViolation::new(
            "staleness_undisclosed",
            format!("methods_report for FrozenStale sheet `{id}` does not disclose that upstream data changed while frozen / result is stale"),
        ));
    }

    false
}
