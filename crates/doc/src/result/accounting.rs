//! Observation-accounting records shared between computed results, checklists, and methods reports.

use super::{ResultScalarEntry, ResultSheet};

/// Analysis category controlling observation-accounting units and methods-report phrasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationAccountingKind {
    /// Complete-case pairing across two matched columns/series (paired *t*, ratio paired *t*, Wilcoxon, paired sign, Bland–Altman).
    Paired,
    /// Listwise/complete-case repeated-measures or multifactor ANOVA filtering.
    ListwiseAnova,
    /// Mixed-effects REML repeated-measures ANOVA retaining all active measurements without listwise subject deletion.
    MixedEffectsAnova,
    /// Regression filtering across linear, Deming, nonlinear, GLM, simple logistic, and Passing–Bablok models.
    Regression,
    /// Survival analysis subject, event, and censoring accounting (Kaplan–Meier, Cox PH).
    Survival,
    /// Unpaired / column-wise analyses (unpaired/Welch/Mann–Whitney/KS, one-way ordinary/Welch/Kruskal–Wallis ANOVA, descriptive, outlier, Levene, nested).
    Unpaired,
}

/// Structured observation accounting recorded by a computed analysis so result views, checklists,
/// and methods reports agree on the exact counts analyzed, omitted, and ignored.
///
/// Every omitted row or observation is classified under at most one mutually exclusive reason in
/// canonical precedence order:
/// 1. [`Self::omitted_excluded`] — contained a cell masked as excluded,
/// 2. [`Self::omitted_non_numeric`] — contained a non-numeric or non-finite cell where a number was required,
/// 3. [`Self::omitted_invalid`] — failed a domain validity rule (e.g. an excluded survival status code),
/// 4. [`Self::omitted_missing`] — lacked a required value (blank partner, factor, predictor, time, or status),
/// 5. [`Self::omitted_out_of_range`] — filtered out by an explicit X/Y range filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ObservationAccounting {
    /// Analysis family determining units and phrasing.
    pub kind: ObservationAccountingKind,
    /// Primary count analyzed (complete pairs, complete blocks/rows, fitted observations,
    /// survival subjects, or active numeric observations across unpaired groups).
    pub analyzed: usize,
    /// Number of survival events analyzed (`Some` for Kaplan–Meier and Cox PH; `None` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<usize>,
    /// Number of censored survival subjects analyzed (`Some` for Kaplan–Meier and Cox PH; `None` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub censored: Option<usize>,
    /// Rows/observations omitted because a required cell was masked as excluded.
    #[serde(default)]
    pub omitted_excluded: usize,
    /// Rows/observations omitted because a required numeric cell held non-numeric text or a non-finite value.
    #[serde(default)]
    pub omitted_non_numeric: usize,
    /// Rows/observations omitted because a value violated an analysis domain rule (e.g. excluded survival status code).
    #[serde(default)]
    pub omitted_invalid: usize,
    /// Rows/observations omitted because one or more required cells were empty/missing.
    #[serde(default)]
    pub omitted_missing: usize,
    /// Observations excluded by an explicit range filter (such as regression X/Y range bounds).
    #[serde(default)]
    pub omitted_out_of_range: usize,
    /// Total unexcluded non-numeric or non-finite cells ignored in examined numeric columns.
    #[serde(default)]
    pub ignored_non_numeric_cells: usize,
    /// Total cells masked as excluded within the analyzed column/table scope.
    #[serde(default)]
    pub excluded_cells: usize,
}

impl ObservationAccounting {
    /// Construct a zero-omission accounting record for `kind` with `analyzed` primary units.
    #[must_use]
    pub const fn new(kind: ObservationAccountingKind, analyzed: usize) -> Self {
        Self {
            kind,
            analyzed,
            events: None,
            censored: None,
            omitted_excluded: 0,
            omitted_non_numeric: 0,
            omitted_invalid: 0,
            omitted_missing: 0,
            omitted_out_of_range: 0,
            ignored_non_numeric_cells: 0,
            excluded_cells: 0,
        }
    }

    /// Construct a survival accounting record with exact subject, event, and censoring counts.
    #[must_use]
    pub const fn survival(analyzed: usize, events: usize, censored: usize) -> Self {
        Self { events: Some(events), censored: Some(censored), ..Self::new(ObservationAccountingKind::Survival, analyzed) }
    }

    /// Total rows/observations omitted for any reason.
    #[must_use]
    pub const fn rows_omitted(&self) -> usize {
        self.omitted_excluded
            .saturating_add(self.omitted_non_numeric)
            .saturating_add(self.omitted_invalid)
            .saturating_add(self.omitted_missing)
            .saturating_add(self.omitted_out_of_range)
    }

    /// Convert [`PairedObservationAccounting`] into a full [`ObservationAccounting`] record.
    #[must_use]
    pub const fn from_paired(paired: PairedObservationAccounting, ignored_non_numeric_cells: usize, excluded_cells: usize) -> Self {
        Self {
            kind: ObservationAccountingKind::Paired,
            analyzed: paired.pairs_analyzed,
            events: None,
            censored: None,
            omitted_excluded: paired.omitted_excluded,
            omitted_non_numeric: paired.omitted_non_numeric,
            omitted_invalid: 0,
            omitted_missing: paired.omitted_missing_partner,
            omitted_out_of_range: 0,
            ignored_non_numeric_cells,
            excluded_cells,
        }
    }
}

/// Complete-case pairing counts for a paired analysis, stored as whole-table result scalars so the
/// results view, constant hooks, and the methods report all read the counts the analysis itself used.
///
/// Every omitted row is counted under exactly one reason, checked in this order: an excluded cell,
/// then a non-numeric cell, then an empty partner value. Rows where both cells are empty lie outside
/// the data and are not counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PairedObservationAccounting {
    /// Complete pairs entered into the analysis.
    pub pairs_analyzed: usize,
    /// Rows omitted because one member of the pair was masked as excluded.
    pub omitted_excluded: usize,
    /// Rows omitted because one member of the pair held non-numeric text.
    pub omitted_non_numeric: usize,
    /// Rows omitted because one member of the pair was empty.
    pub omitted_missing_partner: usize,
}

impl PairedObservationAccounting {
    /// Scalar key for [`Self::pairs_analyzed`].
    pub const KEY_PAIRS_ANALYZED: &'static str = "PairsAnalyzed";
    /// Scalar key for [`Self::omitted_excluded`].
    pub const KEY_OMITTED_EXCLUDED: &'static str = "PairsOmittedExcluded";
    /// Scalar key for [`Self::omitted_non_numeric`].
    pub const KEY_OMITTED_NON_NUMERIC: &'static str = "PairsOmittedNonNumeric";
    /// Scalar key for [`Self::omitted_missing_partner`].
    pub const KEY_OMITTED_MISSING_PARTNER: &'static str = "PairsOmittedMissingPartner";

    /// Total rows omitted for any reason.
    #[must_use]
    pub fn rows_omitted(&self) -> usize {
        self.omitted_excluded.saturating_add(self.omitted_non_numeric).saturating_add(self.omitted_missing_partner)
    }

    /// Append these counts to `sheet.scalars` as whole-table entries.
    pub fn push_scalars(&self, sheet: &mut ResultSheet) {
        for (key, count) in [
            (Self::KEY_PAIRS_ANALYZED, self.pairs_analyzed),
            (Self::KEY_OMITTED_EXCLUDED, self.omitted_excluded),
            (Self::KEY_OMITTED_NON_NUMERIC, self.omitted_non_numeric),
            (Self::KEY_OMITTED_MISSING_PARTNER, self.omitted_missing_partner),
        ] {
            sheet.scalars.push(ResultScalarEntry { key: String::from(key), data_set_index: None, value: count as f64, units: None });
        }
    }

    pub(super) fn from_result(sheet: &ResultSheet) -> Option<Self> {
        let count = |key: &str| -> Option<usize> {
            let v = sheet.lookup_scalar(key, None)?;
            // Counts are written as exact non-negative integers; reject anything else rather than guess.
            if v >= 0.0 && v.fract() == 0.0 && v <= u32::MAX as f64 { usize::try_from(v as u64).ok() } else { None }
        };
        Some(Self {
            pairs_analyzed: count(Self::KEY_PAIRS_ANALYZED)?,
            omitted_excluded: count(Self::KEY_OMITTED_EXCLUDED)?,
            omitted_non_numeric: count(Self::KEY_OMITTED_NON_NUMERIC)?,
            omitted_missing_partner: count(Self::KEY_OMITTED_MISSING_PARTNER)?,
        })
    }
}
