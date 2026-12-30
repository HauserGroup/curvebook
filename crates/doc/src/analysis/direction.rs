//! Explicit subtraction direction and stable group/cohort references (`R39.7`, `R38.2` §2.1),
//! plus Bland–Altman method-comparison specification.

#[cfg(doc)]
use crate::TableKind;

#[cfg(doc)]
use super::AnalysisSpec;
use super::default_col_b;

/// Explicit subtraction direction for two-group and row-wise comparisons (`R39.7`).
///
/// Omitted legacy specs deserialize as `None` and follow historic `FirstMinusSecond` (`A - B` /
/// `A / B`) ordering. Reversing twice recovers identical estimates, negated differences (or
/// reciprocal ratios), inverted confidence limits, and swapped group labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum DifferenceDirection {
    /// First selected group minus (or divided by) second selected group (`A - B`, `A / B`).
    #[default]
    #[serde(alias = "first_minus_second", alias = "a_minus_b")]
    FirstMinusSecond,
    /// Second selected group minus (or divided by) first selected group (`B - A`, `B / A`).
    #[serde(alias = "second_minus_first", alias = "b_minus_a")]
    SecondMinusFirst,
}

impl DifferenceDirection {
    /// Return `true` when this direction reverses the historic `A - B` order.
    #[must_use]
    pub const fn is_reversed(self) -> bool {
        matches!(self, Self::SecondMinusFirst)
    }

    /// Return the opposite subtraction direction.
    #[must_use]
    pub const fn flipped(self) -> Self {
        match self {
            Self::FirstMinusSecond => Self::SecondMinusFirst,
            Self::SecondMinusFirst => Self::FirstMinusSecond,
        }
    }
}

/// Stable reference to a baseline/control group or cohort (`R39.7`, `R38.2` §2.1).
///
/// Avoids silent rebinding or clamping to index `0`: if the referenced column index or level label
/// is absent from the analyzed groups, callers must fail with a typed error.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StableGroupRef {
    /// Zero-based source column index (or cohort index on `SurvivalTable`).
    Column {
        /// Zero-based column/cohort index.
        index: usize,
    },
    /// Categorical level or cohort label matching `LevelNumbering` / column title.
    Level {
        /// Exact level or cohort label.
        label: String,
    },
}

/// Bland-Altman method-comparison specification (`column_a` vs `column_b`; Bland & Altman 1986, 1999).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BlandAltmanSpec {
    /// Zero-based index of measurement method *A*.
    #[serde(default)]
    pub column_a: usize,
    /// Zero-based index of reference/comparison measurement method *B*.
    #[serde(default = "default_col_b")]
    pub column_b: usize,
    /// When `false`, evaluates absolute differences `A - B` vs pair averages `(A + B) / 2`; when `true`, evaluates percentage differences `100 * (A - B) / ((A + B) / 2)`. Limits of agreement are `bias ± z_{1 - alpha/2} * SD_diff` at [`AnalysisSpec::confidence_level`].
    #[serde(default)]
    pub percent_difference: bool,
    /// Explicit comparison mode on [`TableKind::Xy`] tables: `Some(true)` locks comparison to `X` versus `Y[xy_y_column.unwrap_or(0)]` regardless of whether additional `Y` data sets are added later, `Some(false)` compares `Y[column_a]` versus `Y[column_b]`, and `None` preserves legacy auto-selection (`X` vs `Y[xy_y_column.unwrap_or(0)]` when one `Y` data set exists, `Y[column_a]` vs `Y[column_b]` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xy_compare_x_vs_y: Option<bool>,
    /// Zero-based `Y` data-set index (`XyTable::data_sets`) compared against `X` in XY X-vs-Y mode; defaults to `0` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xy_y_column: Option<usize>,
}

impl BlandAltmanSpec {
    /// Zero-based `Y` data-set index compared against `X` in XY X-vs-Y mode (`0` when `xy_y_column` is `None`).
    #[must_use]
    pub const fn effective_xy_y_column(&self) -> usize {
        match self.xy_y_column {
            Some(idx) => idx,
            None => 0,
        }
    }
}

impl Default for BlandAltmanSpec {
    fn default() -> Self {
        Self { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: None, xy_y_column: None }
    }
}
