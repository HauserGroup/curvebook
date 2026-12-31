//! Clean-room Compact Letter Display (CLD) engine using the Piepho (2004)
//! insert-and-absorb plus sweeping algorithm.
//!
//! # Reference
//! - Piepho, H.-P. (2004). An algorithm for a letter-based representation of
//!   all-pairwise comparisons. *Journal of Computational and Graphical Statistics*,
//!   13(2), 456–466. <https://doi.org/10.1198/1061860043515>

use std::cmp::Ordering;
use std::collections::{BTreeMap, VecDeque};

use curvebook_doc::{AnalysisKind, MultiplicityMethod, OneWayMethod, PairwiseComparisonRecord, ResultSheet, SurvivalAnalysisSpec};

pub use curvebook_doc::CldOrdering;

use crate::StatsError;
use crate::multiplicity::{GroupComparisonInput, PairwiseComparisonDetail};

/// Single group input for Piepho (2004) CLD generation.
#[derive(Debug, Clone, PartialEq)]
pub struct CldGroupInput {
    /// Zero-based group/column identifier matching [`PairwiseComparisonRecord::group_a`] / `group_b`.
    pub index: usize,
    /// Group display label.
    pub label: String,
    /// Summary location measure (mean, median, or mean rank) used for monotonic ordering.
    pub mean: f64,
}

/// Pairwise significance input between two distinct groups.
#[derive(Debug, Clone, PartialEq)]
pub struct CldPairwiseInput {
    /// Zero-based index of the first compared group (`group_a != group_b`).
    pub group_a: usize,
    /// Zero-based index of the second compared group.
    pub group_b: usize,
    /// Multiplicity-adjusted p-value or FDR q-value, when available.
    pub p_value: Option<f64>,
    /// Precomputed rejection flag under the analysis procedure's significance rule.
    pub significant: bool,
}

/// Options governing Piepho (2004) ordering, case, and significance thresholding.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CldOptions {
    /// Display sort order applied to groups before assigning compact letters (e.g. descending or ascending mean).
    pub ordering: CldOrdering,
    /// Emit uppercase letters (`"A"`, `"AB"`, ...) when `true`, or lowercase (`"a"`, `"ab"`, ...) when `false`.
    pub uppercase: bool,
    /// Optional explicit threshold (`p <= alpha`) overriding [`CldPairwiseInput::significant`].
    pub alpha_override: Option<f64>,
}

/// Per-group CLD assignment emitted in sorted monotonic display order.
#[derive(Debug, Clone, PartialEq)]
pub struct CldGroupAssignment {
    /// Zero-based group identifier copied from [`CldGroupInput::index`].
    pub group_index: usize,
    /// Group display label copied from [`CldGroupInput::label`].
    pub label: String,
    /// Summary location measure (mean, median, or mean rank) used for display sorting.
    pub mean: f64,
    /// Zero-based rank after applying [`CldOptions::ordering`].
    pub rank: usize,
    /// Zero-based column indices assigned to this group (in display order `0..letter_count`).
    pub letter_columns: Vec<usize>,
    /// Compact display text (`"a"`, `"ab"`, `"aa"`, ...).
    pub letters: String,
}

/// Complete Piepho (2004) Compact Letter Display solution.
#[derive(Debug, Clone, PartialEq)]
pub struct CldResult {
    /// Assignments sorted monotonically according to [`CldOptions::ordering`].
    pub sorted_assignments: Vec<CldGroupAssignment>,
    /// Final non-redundant boolean columns (`letter_count x n`), indexed `[col][rank]`.
    pub columns: Vec<Vec<bool>>,
    /// Number of distinct letter columns retained after absorption and sweeping.
    pub letter_count: usize,
}

impl CldResult {
    /// Empty CLD result for zero-group input.
    #[must_use]
    pub fn empty() -> Self {
        Self { sorted_assignments: Vec::new(), columns: Vec::new(), letter_count: 0 }
    }

    /// Look up the assignment for a group by original `group_index`.
    #[must_use]
    pub fn assignment_for_group(&self, group_index: usize) -> Option<&CldGroupAssignment> {
        self.sorted_assignments.iter().find(|a| a.group_index == group_index)
    }

    /// Look up assigned CLD text for a group by original `group_index`.
    #[must_use]
    pub fn letters_for_group(&self, group_index: usize) -> Option<&str> {
        self.assignment_for_group(group_index).map(|a| a.letters.as_str())
    }

    /// Look up assigned CLD text for a group by trimmed label match.
    #[must_use]
    pub fn letters_for_label(&self, label: &str) -> Option<&str> {
        let needle = label.trim();
        self.sorted_assignments.iter().find(|a| a.label.trim() == needle).map(|a| a.letters.as_str())
    }

    /// Return whether two groups share at least one letter column (`true` means not significantly different).
    #[must_use]
    pub fn share_any_letter(&self, group_a: usize, group_b: usize) -> Option<bool> {
        let a = self.assignment_for_group(group_a)?;
        let b = self.assignment_for_group(group_b)?;
        if group_a == group_b {
            return Some(!a.letters.is_empty());
        }
        Some(a.letter_columns.iter().any(|col| b.letter_columns.contains(col)))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct BitCol {
    words: Vec<u64>,
    len: usize,
}

impl BitCol {
    fn all_ones(len: usize) -> Self {
        let word_count = len.div_ceil(64);
        let mut words = vec![u64::MAX; word_count];
        let rem = len % 64;
        if rem != 0
            && let Some(last) = words.last_mut()
        {
            *last = (1_u64 << rem) - 1;
        }
        Self { words, len }
    }

    fn get(&self, row: usize) -> bool {
        if row >= self.len {
            return false;
        }
        let word = self.words.get(row / 64).copied().unwrap_or(0);
        ((word >> (row % 64)) & 1) != 0
    }

    fn clear(&mut self, row: usize) {
        if row < self.len
            && let Some(word) = self.words.get_mut(row / 64)
        {
            *word &= !(1_u64 << (row % 64));
        }
    }

    fn without(&self, row: usize) -> Self {
        let mut cloned = self.clone();
        cloned.clear(row);
        cloned
    }

    fn is_subset_of(&self, other: &Self) -> bool {
        self.words.iter().zip(other.words.iter()).all(|(a, b)| (a & b) == *a)
    }

    fn is_empty(&self) -> bool {
        self.words.iter().all(|w| *w == 0)
    }

    fn cmp_piepho(&self, other: &Self) -> Ordering {
        for r in 0..self.len {
            match (self.get(r), other.get(r)) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
        }
        Ordering::Equal
    }

    fn member_rows(&self) -> Vec<usize> {
        let mut rows = Vec::new();
        for r in 0..self.len {
            if self.get(r) {
                rows.push(r);
            }
        }
        rows
    }

    fn to_bool_vec(&self) -> Vec<bool> {
        (0..self.len).map(|r| self.get(r)).collect()
    }
}

/// Maximum intermediate or final clique columns permitted during Piepho (2004) insert-and-absorb
/// enumeration before returning [`StatsError::InvalidParameter`] (`"cld_complexity_limit"`),
/// preventing exponential `O(3^{n/3})` CPU/memory blowup on pathological non-transitive graphs.
pub const MAX_CLD_COLUMNS: usize = 4_096;

fn absorb_insert(cols: &mut Vec<BitCol>, candidate: BitCol) {
    if candidate.is_empty() {
        return;
    }
    if cols.iter().any(|existing| candidate.is_subset_of(existing)) {
        return;
    }
    cols.retain(|existing| !existing.is_subset_of(&candidate));
    cols.push(candidate);
}

fn insert_and_absorb(n: usize, sig_matrix: &[bool]) -> Result<Vec<BitCol>, StatsError> {
    let mut cols = vec![BitCol::all_ones(n)];
    for i in 0..n {
        for j in (i + 1)..n {
            if !sig_matrix.get(i * n + j).copied().unwrap_or(false) {
                continue;
            }
            let mut next_cols = Vec::with_capacity(cols.len() + 1);
            let mut conflicts = Vec::new();
            for col in cols {
                if col.get(i) && col.get(j) {
                    conflicts.push(col);
                } else {
                    next_cols.push(col);
                }
            }
            if conflicts.is_empty() {
                cols = next_cols;
                continue;
            }
            for col in conflicts {
                absorb_insert(&mut next_cols, col.without(i));
                if next_cols.len() > MAX_CLD_COLUMNS {
                    return Err(StatsError::InvalidParameter { name: "cld_complexity_limit", value: next_cols.len() as f64 });
                }
                absorb_insert(&mut next_cols, col.without(j));
                if next_cols.len() > MAX_CLD_COLUMNS {
                    return Err(StatsError::InvalidParameter { name: "cld_complexity_limit", value: next_cols.len() as f64 });
                }
            }
            cols = next_cols;
        }
    }
    cols.sort_by(BitCol::cmp_piepho);
    Ok(cols)
}

fn is_column_redundant(cols: &[BitCol], active: &[bool], candidate_idx: usize) -> bool {
    let Some(col) = cols.get(candidate_idx) else {
        return false;
    };
    let members = col.member_rows();
    if members.len() <= 1 {
        return members
            .iter()
            .all(|&r| cols.iter().enumerate().any(|(k, other)| k != candidate_idx && active.get(k).copied().unwrap_or(false) && other.get(r)));
    }
    for (idx_a, &r1) in members.iter().enumerate() {
        let row_covered = cols.iter().enumerate().any(|(k, other)| k != candidate_idx && active.get(k).copied().unwrap_or(false) && other.get(r1));
        if !row_covered {
            return false;
        }
        for &r2 in members.iter().skip(idx_a + 1) {
            let pair_covered = cols
                .iter()
                .enumerate()
                .any(|(k, other)| k != candidate_idx && active.get(k).copied().unwrap_or(false) && other.get(r1) && other.get(r2));
            if !pair_covered {
                return false;
            }
        }
    }
    true
}

fn sweep_redundant_columns(cols: Vec<BitCol>) -> Vec<BitCol> {
    let mut active = vec![true; cols.len()];
    // Scan in reverse canonical Piepho order so upper monotonic blocks stay intact on ties.
    for idx in (0..cols.len()).rev() {
        if is_column_redundant(&cols, &active, idx)
            && let Some(slot) = active.get_mut(idx)
        {
            *slot = false;
        }
    }
    let mut kept: Vec<BitCol> = cols.into_iter().zip(active).filter_map(|(c, keep)| keep.then_some(c)).collect();
    kept.sort_by(BitCol::cmp_piepho);
    kept
}

/// Format zero-based column index as bijective base-26 token (`0 -> "a"`, `25 -> "z"`, `26 -> "aa"`, `27 -> "ab"`).
#[must_use]
pub fn column_letter_token(mut index: usize, uppercase: bool) -> String {
    let base = if uppercase { b'A' } else { b'a' };
    let mut rev_digits = Vec::new();
    loop {
        let rem = (index % 26) as u8;
        rev_digits.push(base + rem);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    rev_digits.reverse();
    String::from_utf8(rev_digits).unwrap_or_default()
}

fn format_group_letters(letter_cols: &[usize], total_cols: usize, uppercase: bool) -> String {
    let tokens: Vec<String> = letter_cols.iter().map(|&c| column_letter_token(c, uppercase)).collect();
    if total_cols > 26 && tokens.len() > 1 { tokens.join(" ") } else { tokens.concat() }
}

fn validate_options(options: CldOptions) -> Result<(), StatsError> {
    if let Some(alpha) = options.alpha_override
        && (!alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0)
    {
        return Err(StatsError::InvalidParameter { name: "alpha_override", value: alpha });
    }
    Ok(())
}

fn validate_and_sort_groups(groups: &[CldGroupInput], ordering: CldOrdering) -> Result<Vec<(usize, &CldGroupInput)>, StatsError> {
    let mut seen_indices = BTreeMap::new();
    for g in groups {
        if !g.mean.is_finite() {
            return Err(StatsError::InvalidParameter { name: "mean", value: g.mean });
        }
        if seen_indices.insert(g.index, ()).is_some() {
            return Err(StatsError::InvalidParameter { name: "group_index", value: g.index as f64 });
        }
    }
    let mut indexed: Vec<(usize, &CldGroupInput)> = groups.iter().enumerate().collect();
    indexed.sort_by(|(_, a), (_, b)| {
        let mean_cmp = match ordering {
            CldOrdering::DescendingMean => b.mean.total_cmp(&a.mean),
            CldOrdering::AscendingMean => a.mean.total_cmp(&b.mean),
        };
        mean_cmp.then_with(|| a.index.cmp(&b.index))
    });
    Ok(indexed)
}

/// Maximum number of groups accepted by [`compute_cld`] and [`compute_cld_from_matrix`] to bound
/// the `O(n^2)` significance matrix and pairwise comparison storage.
pub const MAX_CLD_GROUPS: usize = 2_048;

fn validate_cld_group_count(n: usize) -> Result<(), StatsError> {
    if n > MAX_CLD_GROUPS || n.checked_mul(n).is_none() {
        return Err(StatsError::InvalidParameter { name: "cld_groups", value: n as f64 });
    }
    Ok(())
}

fn build_significance_matrix(
    sorted_groups: &[(usize, &CldGroupInput)],
    pairs: &[CldPairwiseInput],
    alpha_override: Option<f64>,
) -> Result<Vec<bool>, StatsError> {
    let n = sorted_groups.len();
    validate_cld_group_count(n)?;
    let mut pos_by_group = BTreeMap::new();
    for (rank, &(_, g)) in sorted_groups.iter().enumerate() {
        pos_by_group.insert(g.index, rank);
    }

    let mut sig_matrix = vec![false; n * n];
    let mut seen_matrix = vec![false; n * n];
    for p in pairs {
        let Some(&ra) = pos_by_group.get(&p.group_a) else {
            return Err(StatsError::MissingColumn { index: p.group_a });
        };
        let Some(&rb) = pos_by_group.get(&p.group_b) else {
            return Err(StatsError::MissingColumn { index: p.group_b });
        };
        if let Some(pv) = p.p_value
            && (!pv.is_finite() || !(0.0..=1.0).contains(&pv))
        {
            return Err(StatsError::InvalidParameter { name: "p_value", value: pv });
        }
        if ra == rb {
            continue;
        }
        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
        let is_sig = match (alpha_override, p.p_value) {
            (Some(alpha), Some(pv)) => pv <= alpha,
            _ => p.significant,
        };
        let flat = lo * n + hi;
        let reverse_flat = hi * n + lo;
        if seen_matrix.get(flat).copied().unwrap_or(false) && sig_matrix.get(flat).copied().unwrap_or(false) != is_sig {
            return Err(StatsError::InvalidParameter { name: "significant", value: 0.0 });
        }
        if let Some(cell) = seen_matrix.get_mut(flat) {
            *cell = true;
        }
        if let Some(cell) = seen_matrix.get_mut(reverse_flat) {
            *cell = true;
        }
        if let Some(cell) = sig_matrix.get_mut(flat) {
            *cell = is_sig;
        }
        if let Some(cell) = sig_matrix.get_mut(reverse_flat) {
            *cell = is_sig;
        }
    }

    for i in 0..n {
        for j in (i + 1)..n {
            if !seen_matrix.get(i * n + j).copied().unwrap_or(false) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "complete all-pairwise comparisons (Tukey, Games-Howell, Dunn, Sidak, Holm-Sidak, or Bonferroni)",
                });
            }
        }
    }
    Ok(sig_matrix)
}

/// Compute Piepho (2004) Compact Letter Display from explicit groups and pairwise decisions.
///
/// # Errors
/// Returns [`StatsError`] on invalid `alpha_override`, non-finite group means or p-values, duplicate
/// group IDs, contradictory pair entries, or incomplete pair graphs (such as control-only Dunnett).
pub fn compute_cld(groups: &[CldGroupInput], pairs: &[CldPairwiseInput], options: CldOptions) -> Result<CldResult, StatsError> {
    validate_options(options)?;
    validate_cld_group_count(groups.len())?;
    if groups.is_empty() {
        return if pairs.is_empty() { Ok(CldResult::empty()) } else { Err(StatsError::EmptyInput) };
    }
    let sorted = validate_and_sort_groups(groups, options.ordering)?;
    let n = sorted.len();

    if n == 1 {
        for p in pairs {
            if let Some(pv) = p.p_value
                && (!pv.is_finite() || !(0.0..=1.0).contains(&pv))
            {
                return Err(StatsError::InvalidParameter { name: "p_value", value: pv });
            }
        }
        if let Some(&(_, g0)) = sorted.first() {
            let letter = column_letter_token(0, options.uppercase);
            return Ok(CldResult {
                sorted_assignments: vec![CldGroupAssignment {
                    group_index: g0.index,
                    label: g0.label.clone(),
                    mean: g0.mean,
                    rank: 0,
                    letter_columns: vec![0],
                    letters: letter,
                }],
                columns: vec![vec![true]],
                letter_count: 1,
            });
        }
    }

    let sig_matrix = build_significance_matrix(&sorted, pairs, options.alpha_override)?;
    let absorbed = insert_and_absorb(n, &sig_matrix)?;
    let swept = sweep_redundant_columns(absorbed);

    let total_cols = swept.len();
    let columns: Vec<Vec<bool>> = swept.iter().map(BitCol::to_bool_vec).collect();
    let mut assignments = Vec::with_capacity(n);
    for (rank, &(_, group)) in sorted.iter().enumerate() {
        let mut letter_columns = Vec::new();
        for (col_idx, col) in swept.iter().enumerate() {
            if col.get(rank) {
                letter_columns.push(col_idx);
            }
        }
        let letters = format_group_letters(&letter_columns, total_cols, options.uppercase);
        assignments.push(CldGroupAssignment {
            group_index: group.index,
            label: group.label.clone(),
            mean: group.mean,
            rank,
            letter_columns,
            letters,
        });
    }

    Ok(CldResult { sorted_assignments: assignments, columns, letter_count: total_cols })
}

/// Compute Piepho (2004) CLD directly from an `n x n` symmetric boolean significance matrix
/// indexed in `groups` slice order.
///
/// # Errors
/// Returns [`StatsError`] if matrix dimensions do not match `groups.len()`, diagonal entries are
/// `true`, the matrix is asymmetric, or group validation fails.
pub fn compute_cld_from_matrix(groups: &[CldGroupInput], significant_matrix: &[Vec<bool>], options: CldOptions) -> Result<CldResult, StatsError> {
    let n = groups.len();
    validate_cld_group_count(n)?;
    if significant_matrix.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: significant_matrix.len() });
    }
    for row in significant_matrix {
        if row.len() != n {
            return Err(StatsError::DimensionMismatch { expected: n, actual: row.len() });
        }
    }
    let mut pairs = Vec::with_capacity(n.saturating_mul(n.saturating_sub(1)) / 2);
    for (i, gi) in groups.iter().enumerate() {
        if significant_matrix.get(i).and_then(|r| r.get(i)).copied().unwrap_or(false) {
            return Err(StatsError::InvalidParameter { name: "significant_diagonal", value: i as f64 });
        }
        for (j, gj) in groups.iter().enumerate().skip(i + 1) {
            let sij = significant_matrix.get(i).and_then(|r| r.get(j)).copied().unwrap_or(false);
            let sji = significant_matrix.get(j).and_then(|r| r.get(i)).copied().unwrap_or(false);
            if sij != sji {
                return Err(StatsError::InvalidParameter { name: "significant_asymmetry", value: 1.0 });
            }
            pairs.push(CldPairwiseInput { group_a: gi.index, group_b: gj.index, p_value: None, significant: sij });
        }
    }
    compute_cld(groups, &pairs, options)
}

/// Compute Piepho (2004) CLD from [`multiplicity`](crate::multiplicity) group inputs and pairwise details.
///
/// # Errors
/// Returns [`StatsError`] on invalid options or incomplete (e.g. Dunnett) comparison sets.
pub fn compute_cld_from_details(
    groups: &[GroupComparisonInput],
    details: &[PairwiseComparisonDetail],
    options: CldOptions,
) -> Result<CldResult, StatsError> {
    let cld_groups: Vec<CldGroupInput> = groups.iter().map(|g| CldGroupInput { index: g.index, label: g.label.clone(), mean: g.mean }).collect();
    let cld_pairs: Vec<CldPairwiseInput> = details
        .iter()
        .map(|d| CldPairwiseInput { group_a: d.group_a, group_b: d.group_b, p_value: Some(d.adjusted_p_or_q), significant: d.significant })
        .collect();
    compute_cld(&cld_groups, &cld_pairs, options)
}

fn solve_relative_means_bfs(group_indices: &[usize], records: &[PairwiseComparisonRecord]) -> BTreeMap<usize, f64> {
    let mut adj: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
    for rec in records {
        if let Some(diff) = rec.estimate_diff
            && diff.is_finite()
        {
            // rec.estimate_diff == mean_a - mean_b
            adj.entry(rec.group_a).or_default().push((rec.group_b, -diff));
            adj.entry(rec.group_b).or_default().push((rec.group_a, diff));
        }
    }

    let mut resolved = BTreeMap::new();
    for &start in group_indices {
        if resolved.contains_key(&start) {
            continue;
        }
        resolved.insert(start, 0.0_f64);
        let mut queue = VecDeque::new();
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            let cur_val = resolved.get(&cur).copied().unwrap_or(0.0);
            if let Some(edges) = adj.get(&cur) {
                for &(nxt, delta) in edges {
                    if let std::collections::btree_map::Entry::Vacant(entry) = resolved.entry(nxt) {
                        entry.insert(cur_val + delta);
                        queue.push_back(nxt);
                    }
                }
            }
        }
    }
    resolved
}

fn compute_cld_from_records_inner(
    records: &[PairwiseComparisonRecord],
    group_means_override: Option<&[(usize, f64)]>,
    allow_additive_diff_inference: bool,
    options: CldOptions,
) -> Result<CldResult, StatsError> {
    if records.is_empty() {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "all-pairwise comparison records" });
    }

    let mut labels_by_idx: BTreeMap<usize, String> = BTreeMap::new();
    for rec in records {
        for (idx, lbl) in [(rec.group_a, rec.label_a.as_str()), (rec.group_b, rec.label_b.as_str())] {
            match labels_by_idx.get(&idx) {
                Some(existing) if existing != lbl => {
                    return Err(StatsError::IncompatibleAnalysisSpec {
                        expected: "single all-pairwise comparison factor without conflicting group IDs",
                    });
                }
                None => {
                    labels_by_idx.insert(idx, lbl.to_owned());
                }
                _ => {}
            }
        }
    }

    let override_map: BTreeMap<usize, f64> = group_means_override.unwrap_or(&[]).iter().copied().collect();
    let group_indices: Vec<usize> = labels_by_idx.keys().copied().collect();
    let inferred = if allow_additive_diff_inference { solve_relative_means_bfs(&group_indices, records) } else { BTreeMap::new() };

    let groups: Vec<CldGroupInput> = labels_by_idx
        .into_iter()
        .map(|(index, label)| {
            let mean = override_map.get(&index).copied().or_else(|| inferred.get(&index).copied()).unwrap_or(-(index as f64));
            CldGroupInput { index, label, mean }
        })
        .collect();

    let pairs: Vec<CldPairwiseInput> = records
        .iter()
        .map(|r| CldPairwiseInput { group_a: r.group_a, group_b: r.group_b, p_value: Some(r.raw_p_or_q), significant: r.significant })
        .collect();

    compute_cld(&groups, &pairs, options)
}

/// Compute Piepho (2004) CLD from [`PairwiseComparisonRecord`] slices, using `group_means_override`
/// when available and inferring relative ordering from additive `estimate_diff` otherwise.
///
/// # Errors
/// Returns [`StatsError`] on empty records, missing pairs (e.g. Dunnett), conflicting group labels
/// (e.g. mixed multi-factor scopes), or invalid CLD parameters.
pub fn compute_cld_from_records(
    records: &[PairwiseComparisonRecord],
    group_means_override: Option<&[(usize, f64)]>,
    options: CldOptions,
) -> Result<CldResult, StatsError> {
    compute_cld_from_records_inner(records, group_means_override, true, options)
}

/// Compute Piepho (2004) CLD directly from a completed [`ResultSheet`].
///
/// # Errors
/// Returns [`StatsError`] if the sheet lacks complete all-pairwise comparisons or fails validation.
pub fn compute_cld_from_result_sheet(
    sheet: &ResultSheet,
    group_means_override: Option<&[(usize, f64)]>,
    options: CldOptions,
) -> Result<CldResult, StatsError> {
    if let Some(ov) = options.alpha_override
        && let Some(mult) = sheet.analysis.kind.multiplicity_spec()
        && mult.method == MultiplicityMethod::TwoStageBkyFdr
        && (ov - mult.threshold).abs() > 1e-12
    {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "Two-stage Benjamini-Krieger-Yekutieli FDR q values are valid only at the configured Q; re-run the analysis at the desired Q instead of overriding alpha_override",
        });
    }
    let allow_diff = !matches!(sheet.analysis.kind, AnalysisKind::Survival(_));
    compute_cld_from_records_inner(&sheet.pairwise_comparisons, group_means_override, allow_diff, options)
}

/// Metadata describing the executed pairwise comparison test and significance threshold
/// backing a Compact Letter Display (`SP7.4`; Piepho, 2018).
#[derive(Debug, Clone, PartialEq)]
pub struct CldCaptionMeta {
    /// Human-readable name of the executed pairwise comparison test (for example, `"Tukey's HSD"`).
    pub test_name: String,
    /// Effective significance threshold (`alpha` or FDR `Q`) used to assign letter groupings.
    pub threshold: f64,
    /// `true` when `threshold` is an FDR `Q` cutoff rather than a familywise / per-comparison `alpha`.
    pub is_fdr: bool,
    /// Subject noun (`"Means"` for mean-based tests; `"Groups"` for rank or survival tests).
    pub subject: &'static str,
}

const fn cld_multiplicity_test_name(method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => "unadjusted pairwise comparisons",
        MultiplicityMethod::TukeyHsd => "Tukey's HSD",
        MultiplicityMethod::Dunnett { .. } => "Dunnett's test",
        MultiplicityMethod::Sidak => "\u{0160}\u{00ed}d\u{00e1}k's test",
        MultiplicityMethod::Bonferroni => "Bonferroni's test",
        MultiplicityMethod::HolmBonferroni => "Holm\u{2013}Bonferroni test",
        MultiplicityMethod::Hochberg => "Hochberg's test",
        MultiplicityMethod::Hommel => "Hommel's test",
        MultiplicityMethod::HolmSidak => "Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k test",
        MultiplicityMethod::DunnettT3 => "Dunnett's T3 test",
        MultiplicityMethod::GamesHowell => "Games\u{2013}Howell test",
        MultiplicityMethod::TamhaneT2 => "Tamhane's T2 test",
        MultiplicityMethod::DunnRankSum => "Dunn's rank-sum test",
        MultiplicityMethod::LinearTrend => "linear trend contrast",
        MultiplicityMethod::BenjaminiHochbergFdr => "Benjamini\u{2013}Hochberg FDR",
        MultiplicityMethod::BenjaminiYekutieliFdr => "Benjamini\u{2013}Yekutieli FDR",
        MultiplicityMethod::TwoStageBkyFdr => "two-stage Benjamini\u{2013}Krieger\u{2013}Yekutieli FDR",
        MultiplicityMethod::NewmanKeuls => "Newman\u{2013}Keuls test",
        MultiplicityMethod::Duncan => "Duncan's multiple range test",
        MultiplicityMethod::FisherLsd => "Fisher's unprotected LSD",
        MultiplicityMethod::Scheffe => "Scheff\u{00e9}'s test",
    }
}

fn clean_cld_threshold(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.05;
    }
    (v * 1e12).round() / 1e12
}

fn executed_factorial_cld_multiplicity_method(sheet: &ResultSheet, spec: &curvebook_doc::FactorialAnovaSpec) -> MultiplicityMethod {
    if spec.multiplicity.method == MultiplicityMethod::Scheffe {
        let mc_tabs: Vec<_> = sheet.tabs.iter().filter(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons).collect();
        if !mc_tabs.is_empty()
            && mc_tabs.iter().all(|t| {
                t.footnotes
                    .iter()
                    .any(|f| f.contains("Scheffe correction was replaced with Sidak") || f.contains("Correction: \u{0160}\u{00ed}d\u{00e1}k"))
            })
        {
            return MultiplicityMethod::Sidak;
        }
    }
    spec.multiplicity.method
}

/// Derive the executed pairwise test name, effective threshold, and subject noun for a CLD
/// backed by `sheet` (Piepho, 2018; `SP7.4`).
#[must_use]
pub fn describe_cld_source(sheet: &ResultSheet, alpha_override: Option<f64>) -> CldCaptionMeta {
    let default_alpha = sheet.analysis.confidence_level.alpha();
    let (test_name, spec_threshold, spec_is_fdr, subject) = match &sheet.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => {
            let is_rank = matches!(spec.method, OneWayMethod::KruskalWallis | OneWayMethod::Friedman);
            let effective_method = crate::anova::executed_one_way_multiplicity_method(spec);
            let test_name = if is_rank && spec.multiplicity.method.is_unadjusted() {
                String::from("unadjusted Dunn's rank-sum test")
            } else if is_rank && matches!(effective_method, MultiplicityMethod::None | MultiplicityMethod::DunnRankSum) {
                String::from("Dunn's rank-sum test")
            } else {
                String::from(cld_multiplicity_test_name(effective_method))
            };
            let subject = if is_rank {
                "Groups"
            } else if spec.method == OneWayMethod::TrimmedMeansAnova {
                "Trimmed means"
            } else {
                "Means"
            };
            (test_name, spec.multiplicity.threshold, effective_method.is_fdr(), subject)
        }
        AnalysisKind::Ancova(spec) => {
            let name = format!("ANCOVA adjusted means ({})", cld_multiplicity_test_name(spec.multiplicity.method));
            (name, spec.multiplicity.threshold, spec.multiplicity.method.is_fdr(), "Means")
        }
        AnalysisKind::FactorialAnova(spec) => {
            let effective_method = executed_factorial_cld_multiplicity_method(sheet, spec);
            (String::from(cld_multiplicity_test_name(effective_method)), spec.multiplicity.threshold, effective_method.is_fdr(), "Means")
        }
        AnalysisKind::NestedComparison(spec) => (
            String::from(cld_multiplicity_test_name(spec.multiplicity.method)),
            spec.multiplicity.threshold,
            spec.multiplicity.method.is_fdr(),
            "Means",
        ),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            // Pairwise survival P values are always log-rank, whichever overall test was chosen.
            let executed = curvebook_stats_survival::survival::executed_survival_multiplicity_method(multiplicity);
            let name = if executed == MultiplicityMethod::None {
                String::from("unadjusted pairwise log-rank test")
            } else {
                format!("pairwise log-rank ({})", cld_multiplicity_test_name(executed))
            };
            (name, multiplicity.threshold, executed.is_fdr(), "Groups")
        }
        _ => (sheet.analysis.kind.derive_auto_title(), default_alpha, false, "Means"),
    };

    let fdr = spec_is_fdr || sheet.pairwise_comparisons.iter().any(|r| r.is_fdr_q);
    let (threshold, is_fdr) = if let Some(ov) = alpha_override.filter(|a| a.is_finite() && *a > 0.0 && *a < 1.0) {
        (clean_cld_threshold(ov), fdr)
    } else if fdr && spec_threshold.is_finite() && spec_threshold > 0.0 && spec_threshold < 1.0 {
        (clean_cld_threshold(spec_threshold), true)
    } else {
        (clean_cld_threshold(default_alpha), fdr)
    };

    CldCaptionMeta { test_name, threshold, is_fdr, subject }
}

/// Format the concise self-explaining caption for a Compact Letter Display (`SP7.4`; Piepho, 2018).
///
/// Always states that means (or groups) sharing at least one letter are not significantly
/// different, naming the executed test and significance level, without implying that differing
/// letter sets (`ab` vs `bc`) indicate a difference or that a shared letter proves equality.
#[must_use]
pub fn format_cld_caption(sheet: &ResultSheet, alpha_override: Option<f64>) -> String {
    let meta = describe_cld_source(sheet, alpha_override);
    let cutoff = curvebook_math::format_exact_float(meta.threshold);
    let sym = if meta.is_fdr { "Q" } else { "\u{03b1}" };
    format!(
        "{} sharing at least one letter are not significantly different ({}, {sym} = {cutoff}); sharing a letter does not prove equality, and overlapping sets (e.g. ab vs bc) do not differ.",
        meta.subject, meta.test_name
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_cld_rejects_excessive_group_count() {
        let groups: Vec<CldGroupInput> = (0..=MAX_CLD_GROUPS).map(|i| CldGroupInput { index: i, label: format!("G{i}"), mean: i as f64 }).collect();
        let err = compute_cld(&groups, &[], CldOptions::default()).expect_err("groups.len() > MAX_CLD_GROUPS must be rejected");
        assert!(matches!(err, StatsError::InvalidParameter { name: "cld_groups", .. }));

        let err_m = compute_cld_from_matrix(&groups, &[], CldOptions::default())
            .expect_err("compute_cld_from_matrix must reject groups.len() > MAX_CLD_GROUPS");
        assert!(matches!(err_m, StatsError::InvalidParameter { name: "cld_groups", .. }));
    }

    #[test]
    fn describe_cld_source_uses_confidence_alpha_for_non_fdr_and_executed_fallback_names() {
        use curvebook_doc::{AnalysisSpec, MultiplicitySpec, OneWayAnovaSpec};
        use curvebook_math::ConfidenceLevel;

        let make_sheet = |method: OneWayMethod, mult_method: MultiplicityMethod, threshold: f64, conf: ConfidenceLevel| {
            let mut spec = AnalysisSpec::new(
                "res-1",
                "ds-1",
                AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                    method,
                    multiplicity: MultiplicitySpec { method: mult_method, threshold, ..MultiplicitySpec::default() },
                    ..OneWayAnovaSpec::for_method(method)
                }),
            )
            .unwrap();
            spec.confidence_level = conf;
            ResultSheet::new(spec).unwrap()
        };

        // CB-1254: FWER at 99% confidence (alpha = 0.01) ignores default multiplicity.threshold = 0.05.
        let s_99 = make_sheet(OneWayMethod::OrdinaryAnova, MultiplicityMethod::TukeyHsd, 0.05, ConfidenceLevel::PERCENT_99);
        let meta_99 = describe_cld_source(&s_99, None);
        assert!((meta_99.threshold - 0.01).abs() < 1e-12, "expected alpha = 0.01, got {}", meta_99.threshold);
        assert!(!meta_99.is_fdr);

        // CB-1254: FDR continues to use multiplicity.threshold (`Q`).
        let s_fdr = make_sheet(OneWayMethod::WelchAnova, MultiplicityMethod::BenjaminiHochbergFdr, 0.10, ConfidenceLevel::DEFAULT_95);
        let meta_fdr = describe_cld_source(&s_fdr, None);
        assert!((meta_fdr.threshold - 0.10).abs() < 1e-12, "expected Q = 0.10, got {}", meta_fdr.threshold);
        assert!(meta_fdr.is_fdr);

        // CB-1257: Welch ANOVA with TukeyHsd/NewmanKeuls/Duncan maps to Games-Howell.
        for mm in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::NewmanKeuls, MultiplicityMethod::Duncan] {
            let s_welch = make_sheet(OneWayMethod::WelchAnova, mm, 0.05, ConfidenceLevel::DEFAULT_95);
            let meta_w = describe_cld_source(&s_welch, None);
            assert_eq!(meta_w.test_name, "Games\u{2013}Howell test", "Welch + {mm:?}");
        }

        // CB-1257 / CB-1855: Kruskal-Wallis / Friedman parametric fallbacks map to Dunn's rank-sum test,
        // while explicit pairwise adjustments (e.g. Bonferroni) keep their executed correction name.
        for ow in [OneWayMethod::KruskalWallis, OneWayMethod::Friedman] {
            for mm in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::GamesHowell] {
                let s_rank = make_sheet(ow, mm, 0.05, ConfidenceLevel::DEFAULT_95);
                let meta_r = describe_cld_source(&s_rank, None);
                assert_eq!(meta_r.test_name, "Dunn's rank-sum test", "{ow:?} + {mm:?}");
                assert_eq!(meta_r.subject, "Groups");
            }
            let s_bonf = make_sheet(ow, MultiplicityMethod::Bonferroni, 0.05, ConfidenceLevel::DEFAULT_95);
            let meta_b = describe_cld_source(&s_bonf, None);
            assert_eq!(meta_b.test_name, "Bonferroni's test", "{ow:?} + Bonferroni");
            assert_eq!(meta_b.subject, "Groups");
        }

        // CB-1606: Overriding cutoff on an FDR sheet keeps is_fdr = true (`Q = 0.01`, not `alpha = 0.01`).
        let cap_bh = format_cld_caption(&s_fdr, Some(0.01));
        assert!(cap_bh.contains("Q = 0.01"), "FDR override must stay captioned as Q: {cap_bh}");
        assert!(!cap_bh.contains("\u{03b1} = 0.01"), "FDR override must not use alpha: {cap_bh}");

        // CB-1606: Two-stage BKY FDR refuses a different alpha_override because stored q values depend on Q.
        let s_bky = make_sheet(OneWayMethod::OrdinaryAnova, MultiplicityMethod::TwoStageBkyFdr, 0.05, ConfidenceLevel::DEFAULT_95);
        let err_bky = compute_cld_from_result_sheet(&s_bky, None, CldOptions { alpha_override: Some(0.01), ..CldOptions::default() })
            .expect_err("two-stage BKY must reject mismatched Q override");
        assert!(matches!(err_bky, StatsError::IncompatibleAnalysisSpec { .. }));
    }

    #[test]
    fn describe_cld_source_discloses_unadjusted_rank_and_survival_comparisons() {
        use curvebook_doc::{AnalysisSpec, MultiplicitySpec, OneWayAnovaSpec};
        use curvebook_math::ConfidenceLevel;

        for ow in [OneWayMethod::KruskalWallis, OneWayMethod::Friedman] {
            for mm in [MultiplicityMethod::None, MultiplicityMethod::FisherLsd] {
                let spec = AnalysisSpec::new(
                    "res-rank-unadj",
                    "ds-1",
                    AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                        method: ow,
                        multiplicity: MultiplicitySpec { method: mm, ..MultiplicitySpec::default() },
                        ..OneWayAnovaSpec::for_method(ow)
                    }),
                )
                .unwrap();
                let sheet = ResultSheet::new(spec).unwrap();
                let meta = describe_cld_source(&sheet, None);
                assert_eq!(meta.test_name, "unadjusted Dunn's rank-sum test", "{ow:?} + {mm:?}");
                assert_eq!(meta.subject, "Groups");
                assert!(!meta.is_fdr);
                let cap = format_cld_caption(&sheet, None);
                assert!(cap.contains("unadjusted Dunn's rank-sum test"), "{cap}");
            }
        }

        for mm in [MultiplicityMethod::None, MultiplicityMethod::FisherLsd] {
            let mut spec = AnalysisSpec::new(
                "res-km-unadj",
                "ds-surv",
                AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                    log_rank_mantel_cox: true,
                    gehan_breslow_wilcoxon: false,
                    trend_test: false,
                    asymmetrical_greenwood_ci: true,
                    multiplicity: MultiplicitySpec { method: mm, ..MultiplicitySpec::default() },
                    mv_time_column: None,
                    mv_status_column: None,
                    mv_group_column: None,
                    event_code: None,
                    censored_code: None,
                    treat_other_as: Default::default(),
                    ratio_median_ci: false,
                    mv_status_columns: Vec::new(),
                    mv_group_columns: Vec::new(),
                    compute_rmst: false,
                    rmst_horizon: None,
                    reference_group: None,
                }),
            )
            .unwrap();
            spec.confidence_level = ConfidenceLevel::DEFAULT_95;
            let sheet = ResultSheet::new(spec).unwrap();
            let meta = describe_cld_source(&sheet, None);
            assert_eq!(meta.test_name, "unadjusted pairwise log-rank test", "KM + {mm:?}");
            assert_eq!(meta.subject, "Groups");
        }

        // F41: FactorialAnova 2-level simple-effects Scheffe -> Sidak override must caption as Sidak.
        let fac_spec = AnalysisSpec::new(
            "res-fac-sidak",
            "ds-grp",
            AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..MultiplicitySpec::default() },
                ..curvebook_doc::FactorialAnovaSpec::default()
            }),
        )
        .unwrap();
        let mut fac_sheet = ResultSheet::new(fac_spec).unwrap();
        fac_sheet.tabs.push(curvebook_doc::ResultTab {
            id: "multiple-comparisons-factor-a".to_owned(),
            title: "Simple Effects".to_owned(),
            kind: curvebook_doc::ResultTabKind::MultipleComparisons,
            column_headers: vec!["Adjusted P".to_owned()],
            row_labels: vec!["A vs B".to_owned()],
            rows: vec![vec![curvebook_doc::ResultCell::Empty]],
            footnotes: vec!["Scheffe correction was replaced with Sidak for 2-level simple effects (1 df per slice).".to_owned()],
        });
        assert_eq!(describe_cld_source(&fac_sheet, None).test_name, "\u{0160}\u{00ed}d\u{00e1}k's test");

        // F80e: TrimmedMeansAnova uses "Trimmed means" as its CLD caption subject.
        let trim_spec = AnalysisSpec::new(
            "res-trim",
            "ds-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::TrimmedMeansAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::for_method(OneWayMethod::TrimmedMeansAnova)
            }),
        )
        .unwrap();
        let trim_sheet = ResultSheet::new(trim_spec).unwrap();
        let trim_meta = describe_cld_source(&trim_sheet, None);
        assert_eq!(trim_meta.subject, "Trimmed means");
        assert!(format_cld_caption(&trim_sheet, None).starts_with("Trimmed means sharing at least one letter"));
    }
}
