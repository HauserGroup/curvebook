//! Per-fit membership resolution and safe cross-population count reconciliation.
//!
//! Resolves the counting unit, source selection, linked-result state, and aggregate
//! [`ObservationAccounting`] separately for each analysis/fit without persisting duplicate row
//! data or inventing record identities when upstream sheets only store aggregate counts.

use super::{ObservationAccounting, ObservationAccountingKind, ResultSheet, ResultStatus, analyzed_column_indices};
use crate::TableArchetype;
use crate::analysis::{AnalysisKind, OneWayMethod};
use crate::ids::{SheetId, SourceCellId};
use crate::links::DataSheet;
use crate::project::ProjectDocument;

/// Unit in which a fit or analysis counts its primary observations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CountingUnit {
    /// Complete-case matched pairs (paired *t*, ratio paired *t*, Wilcoxon, paired sign, Bland–Altman).
    CompletePairs,
    /// Complete blocks or rows retained by listwise repeated-measures / multifactor ANOVA.
    CompleteBlocksOrRows,
    /// Individual active measurements retained by mixed-effects REML models.
    ActiveMeasurements,
    /// Predictor/response observations entered into a regression fit.
    FittedObservations,
    /// Subjects entered into a survival analysis (Kaplan–Meier, Cox PH, competing risks).
    Subjects,
    /// Individual numeric observations across unpaired groups.
    Observations,
    /// Pre-summarized table entries (e.g. mean/SD/N) rather than raw individual replicates.
    SummaryValues,
}

impl CountingUnit {
    /// Derive the counting unit from what the executed analysis actually recorded.
    #[must_use]
    pub const fn from_accounting_kind(kind: ObservationAccountingKind, summary_only: bool) -> Self {
        if summary_only {
            return Self::SummaryValues;
        }
        match kind {
            ObservationAccountingKind::Paired => Self::CompletePairs,
            ObservationAccountingKind::ListwiseAnova => Self::CompleteBlocksOrRows,
            ObservationAccountingKind::MixedEffectsAnova => Self::ActiveMeasurements,
            ObservationAccountingKind::Regression => Self::FittedObservations,
            ObservationAccountingKind::Survival => Self::Subjects,
            ObservationAccountingKind::Unpaired => Self::Observations,
        }
    }

    /// Infer the expected counting unit from an [`AnalysisKind`] when executed accounting is absent.
    #[must_use]
    pub fn from_analysis_kind(kind: &AnalysisKind, summary_only: bool) -> Self {
        if summary_only {
            return Self::SummaryValues;
        }
        match kind {
            AnalysisKind::TwoGroupComparison(tg) if tg.method.is_paired() => Self::CompletePairs,
            AnalysisKind::BlandAltman(_) => Self::CompletePairs,
            AnalysisKind::Survival(_) => Self::Subjects,
            AnalysisKind::LinearRegression(_)
            | AnalysisKind::NonlinearRegression(_)
            | AnalysisKind::SimpleLogisticRegression(_)
            | AnalysisKind::GeneralizedLinearModel(_)
            | AnalysisKind::PassingBablok(_)
            | AnalysisKind::Ancova(_) => Self::FittedObservations,
            AnalysisKind::OneWayAnova(ow)
                if matches!(
                    ow.method,
                    OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman
                ) =>
            {
                Self::CompleteBlocksOrRows
            }
            AnalysisKind::FactorialAnova(_) => Self::CompleteBlocksOrRows,
            _ => Self::Observations,
        }
    }
}

/// Freshness and validity state of the linked result backing a [`ResolvedMembership`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MembershipResultState {
    /// Up-to-date computed result with readable accounting (when recorded).
    Current,
    /// Frozen result snapshot (`frozen` or `FrozenStale`); counts describe the snapshot, not live edits.
    FrozenSnapshot,
    /// Dirty or pending result; stale accounting is withheld.
    Stale,
    /// Failed result; accounting is withheld.
    Failed,
    /// Imported external result without live CurveBook accounting.
    Imported,
    /// Unlinked raw data selection with no result sheet attached.
    Unlinked,
}

/// Explicit per-record identity availability for a resolved membership record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MembershipIdentityState {
    /// Aggregate counts may be verified via [`ObservationAccounting`], but per-record source
    /// identities are not persisted/supplied. Downstream consumers must not invent IDs.
    Unavailable,
    /// Verified per-record source identities supplied directly by a live computation.
    Explicit(Vec<SourceCellId>),
}

/// Reason two [`ResolvedMembership`] records cannot be subtracted or compared directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MembershipMismatch {
    /// Counting units differ (e.g. `CompletePairs` vs `Observations`, or `SummaryValues` vs `FittedObservations`).
    UnitMismatch {
        /// Counting unit of the left-hand membership.
        lhs: CountingUnit,
        /// Counting unit of the right-hand membership.
        rhs: CountingUnit,
    },
    /// Source sheets or analyzed column selections differ.
    PopulationMismatch {
        /// Concise reason explaining why the two populations cannot be subtracted.
        reason: &'static str,
    },
    /// At least one side lacks readable executed accounting (stale, failed, imported, unlinked, or absent).
    AccountingUnavailable {
        /// Which operand (`"lhs"` or `"rhs"`) lacked readable accounting.
        side: &'static str,
        /// Result state explaining why accounting was unavailable.
        state: MembershipResultState,
    },
}

/// Signed count difference between two compatible [`ResolvedMembership`] records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MembershipDiff {
    /// `self.analyzed - other.analyzed`.
    pub analyzed_delta: i128,
    /// `self.rows_omitted() - other.rows_omitted()`.
    pub omitted_delta: i128,
}

/// Resolved input selection, counting unit, freshness state, and executed accounting for one
/// specific fit, analysis result, or unlinked data selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMembership {
    /// Linked [`ResultSheet`] ID, or `None` when representing an unlinked data selection.
    pub result_sheet_id: Option<SheetId>,
    /// Resolved upstream source sheet ID supplying the rows/columns for this fit.
    pub source_sheet_id: Option<SheetId>,
    /// Zero-based analyzed column indices scoped strictly to this fit's specification.
    pub analyzed_columns: Vec<usize>,
    /// Total rows in the resolved source table, or `None` if the source table is unavailable.
    pub recorded_rows: Option<usize>,
    /// `true` when the resolved source table stores pre-summarized entries instead of raw replicates.
    pub summary_only: bool,
    /// Primary counting unit for this fit/selection.
    pub counting_unit: CountingUnit,
    /// Freshness/validity state of the linked result.
    pub result_state: MembershipResultState,
    /// Executed aggregate [`ObservationAccounting`], withheld (`None`) when stale, failed, or unlinked.
    pub accounting: Option<ObservationAccounting>,
    /// Per-record identity availability (`Unavailable` when only aggregate counts exist).
    pub identities: MembershipIdentityState,
}

/// Returns `true` when `ds` stores pre-summarized values (e.g. mean/SD/N) rather than raw replicates.
#[must_use]
pub fn table_is_summary_only(ds: &DataSheet) -> bool {
    match &ds.archetype {
        TableArchetype::Column(col) => col.subcolumn_mode.is_pre_summarized(),
        TableArchetype::Grouped(g) => g.subcolumn_mode.is_pre_summarized(),
        TableArchetype::Xy(xy) => xy.y_subcolumn_mode.is_pre_summarized(),
        TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::MultipleVariables(_)
        | TableArchetype::Nested(_) => false,
    }
}

fn resolve_source_table<'a>(res: &ResultSheet, doc: &'a ProjectDocument) -> Option<&'a DataSheet> {
    let src_id = res.analysis.source_sheet_id.as_ref()?;
    if let Some(ds) = doc.data_sheet(src_id) {
        return Some(ds);
    }
    doc.result_sheet(src_id).and_then(|upstream| upstream.analyzable_data.as_ref())
}

impl ResolvedMembership {
    /// Resolve membership independently for one [`ResultSheet`] inside `doc`.
    ///
    /// Reuses [`ResultSheet::observation_accounting`] (which preserves omission precedence and
    /// withholds stale/failed counts) and reports [`MembershipIdentityState::Unavailable`] when
    /// per-record source identities are not persisted.
    #[must_use]
    pub fn resolve_for_result(res: &ResultSheet, doc: &ProjectDocument) -> Self {
        let source_ds = resolve_source_table(res, doc);
        let source_sheet_id = res.analysis.source_sheet_id.clone();
        let analyzed_columns = source_ds.map_or_else(|| res.analysis.selected_data_sets.clone(), |ds| analyzed_column_indices(ds, &res.analysis));
        let summary_only = source_ds.is_some_and(table_is_summary_only);

        let result_state = match res.status {
            ResultStatus::Failed { .. } => MembershipResultState::Failed,
            ResultStatus::FrozenStale => {
                if res.is_computed_readable() {
                    MembershipResultState::FrozenSnapshot
                } else {
                    MembershipResultState::Stale
                }
            }
            ResultStatus::UpToDate if res.frozen => MembershipResultState::FrozenSnapshot,
            ResultStatus::UpToDate => MembershipResultState::Current,
            ResultStatus::Dirty => MembershipResultState::Stale,
            ResultStatus::Imported | ResultStatus::ImportedStale => MembershipResultState::Imported,
        };
        let recorded_rows = if result_state == MembershipResultState::FrozenSnapshot { None } else { source_ds.map(|ds| ds.archetype.row_count()) };

        let accounting = match result_state {
            MembershipResultState::Current | MembershipResultState::FrozenSnapshot => res.observation_accounting().copied(),
            MembershipResultState::Stale | MembershipResultState::Failed | MembershipResultState::Imported | MembershipResultState::Unlinked => None,
        };

        let counting_unit = match accounting {
            Some(acc) => CountingUnit::from_accounting_kind(acc.kind, summary_only),
            None => CountingUnit::from_analysis_kind(&res.analysis.kind, summary_only),
        };

        Self {
            result_sheet_id: Some(res.id.clone()),
            source_sheet_id,
            analyzed_columns,
            recorded_rows,
            summary_only,
            counting_unit,
            result_state,
            accounting,
            identities: MembershipIdentityState::Unavailable,
        }
    }

    /// Construct an unlinked membership description for a raw [`DataSheet`] selection.
    #[must_use]
    pub fn resolve_unlinked_data(ds: &DataSheet, selected_columns: Vec<usize>, counting_unit: CountingUnit) -> Self {
        let summary_only = table_is_summary_only(ds);
        let effective_unit = if summary_only { CountingUnit::SummaryValues } else { counting_unit };
        Self {
            result_sheet_id: None,
            source_sheet_id: Some(ds.id.clone()),
            analyzed_columns: selected_columns,
            recorded_rows: Some(ds.archetype.row_count()),
            summary_only,
            counting_unit: effective_unit,
            result_state: MembershipResultState::Unlinked,
            accounting: None,
            identities: MembershipIdentityState::Unavailable,
        }
    }

    /// Safely compare aggregate counts between two compatible memberships (`self - other`).
    ///
    /// # Errors
    /// Returns [`MembershipMismatch`] when counting units differ, populations/selections differ,
    /// or either side lacks readable executed accounting.
    pub fn reconcile_counts(&self, other: &Self) -> Result<MembershipDiff, MembershipMismatch> {
        if self.counting_unit != other.counting_unit {
            return Err(MembershipMismatch::UnitMismatch { lhs: self.counting_unit, rhs: other.counting_unit });
        }
        if self.source_sheet_id != other.source_sheet_id {
            return Err(MembershipMismatch::PopulationMismatch { reason: "source sheets differ" });
        }
        if self.analyzed_columns != other.analyzed_columns {
            return Err(MembershipMismatch::PopulationMismatch { reason: "analyzed column selections differ" });
        }
        if self.summary_only != other.summary_only {
            return Err(MembershipMismatch::PopulationMismatch { reason: "summary-only and raw tables cannot be subtracted" });
        }
        if self.result_state != other.result_state
            && (self.result_state == MembershipResultState::FrozenSnapshot || other.result_state == MembershipResultState::FrozenSnapshot)
        {
            return Err(MembershipMismatch::PopulationMismatch {
                reason: "cannot reconcile live counts against a frozen snapshot whose source table may have changed",
            });
        }
        let Some(lhs) = self.accounting else {
            return Err(MembershipMismatch::AccountingUnavailable { side: "lhs", state: self.result_state });
        };
        let Some(rhs) = other.accounting else {
            return Err(MembershipMismatch::AccountingUnavailable { side: "rhs", state: other.result_state });
        };
        Ok(MembershipDiff {
            analyzed_delta: (lhs.analyzed as i128) - (rhs.analyzed as i128),
            omitted_delta: (lhs.rows_omitted() as i128) - (rhs.rows_omitted() as i128),
        })
    }
}
