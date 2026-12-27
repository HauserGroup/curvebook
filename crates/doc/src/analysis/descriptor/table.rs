//! Declarative [`ALL_ANALYSIS_DESCRIPTORS`] table assembled from core and advanced slices.

use crate::TableKind;

use super::table_advanced::ADVANCED_ANALYSIS_DESCRIPTORS;
use super::table_core::CORE_ANALYSIS_DESCRIPTORS;
use super::types::{AnalysisKindDescriptor, AnalysisKindId};

pub(super) const XY_ONLY: &[TableKind] = &[TableKind::Xy];
pub(super) const XY_GROUPED_MV: &[TableKind] = &[TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables];
pub(super) const COL_XY_GROUPED_MV: &[TableKind] = &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables];
pub(super) const GROUPED_XY_COL_MV: &[TableKind] = &[TableKind::Grouped, TableKind::Xy, TableKind::Column, TableKind::MultipleVariables];
pub(super) const COL_XY_MV: &[TableKind] = &[TableKind::Column, TableKind::Xy, TableKind::MultipleVariables];
pub(super) const MV_XY_COL: &[TableKind] = &[TableKind::MultipleVariables, TableKind::Xy, TableKind::Column];
pub(super) const MV_XY: &[TableKind] = &[TableKind::MultipleVariables, TableKind::Xy];
pub(super) const COL_MV: &[TableKind] = &[TableKind::Column, TableKind::MultipleVariables];
pub(super) const COL_GROUPED_MV: &[TableKind] = &[TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables];
pub(super) const GROUPED_MV: &[TableKind] = &[TableKind::Grouped, TableKind::MultipleVariables];
pub(super) const SURVIVAL_MV: &[TableKind] = &[TableKind::Survival, TableKind::MultipleVariables];
pub(super) const CONTINGENCY_TABLES: &[TableKind] = &[TableKind::Contingency, TableKind::PartsOfWhole, TableKind::Column];
pub(super) const CONTINGENCY_MV: &[TableKind] = &[TableKind::Contingency, TableKind::MultipleVariables];
pub(super) const MV_ONLY: &[TableKind] = &[TableKind::MultipleVariables];
pub(super) const NESTED_ONLY: &[TableKind] = &[TableKind::Nested];
pub(super) const FRACTION_OF_TOTAL_TABLES: &[TableKind] =
    &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::Contingency, TableKind::PartsOfWhole, TableKind::MultipleVariables];

const fn concat_analysis_descriptors(
    first: [AnalysisKindDescriptor; 16],
    second: [AnalysisKindDescriptor; 17],
) -> [AnalysisKindDescriptor; AnalysisKindId::COUNT] {
    let [a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15] = first;
    let [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15, b16] = second;
    [a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15, b16]
}

/// Exhaustive declarative metadata table covering every [`crate::AnalysisKind`] variant in canonical order.
pub const ALL_ANALYSIS_DESCRIPTORS: [AnalysisKindDescriptor; AnalysisKindId::COUNT] =
    concat_analysis_descriptors(CORE_ANALYSIS_DESCRIPTORS, ADVANCED_ANALYSIS_DESCRIPTORS);
