//! Seeded experimental subject randomization, uniform/stratified row sampling, and probability
//! distribution column simulation (`R9.14` / `QOL-14`, `docs/planning/calculators-and-quick-stats.md` §4).
//!
//! References:
//! - Durstenfeld, R. (1964). Algorithm 235: Random permutation. *Communications of the ACM*,
//!   7(7), 420. `doi:10.1145/364520.364540`.
//! - Hörmann, W. (1993). The generation of binomial random variates. *Journal of Statistical
//!   Computation and Simulation*, 46(1-2), 101-110. `doi:10.1080/00949659308811496`.

use curvebook_math::SafeClamp;
use std::collections::{BTreeSet, HashMap, HashSet};

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, CellValue, ColumnDesignHint, ColumnTable, DataSheet, DocError, MAX_TITLE_BYTES, MultipleVariablesTable,
    PlateCellOrigin, SheetId, TableArchetype, VariableRole, validate_data_sets, validate_rows, validate_title,
};
use curvebook_math::{
    DeterministicRng,
    special::{deviance_bd0, stirling_err},
};

use crate::error::TransformError;
use crate::import::validate_cell_budget;
use crate::ops::reshape_select::try_retain_rows;
use crate::ops::{bounded_suffixed_str, snapshot_calculated_variables};

/// Largest exact-integer `f64` trial count (`2^53`) permitted for [`SimulatedDistribution::Binomial`].
const MAX_BINOMIAL_TRIALS: u64 = 1_u64 << 53;
const HALF_LN_2PI: f64 = 0.918_938_533_204_672_7;

const fn default_group_weight() -> usize {
    1
}

/// Experimental subject-to-treatment allocation scheme for [`randomize_subjects_to_groups`].
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum AllocationScheme {
    /// Assign counts across arms via largest-remainder (Hamilton) integer apportionment preserving
    /// `weights` ratios, then shuffle globally across all `N` subjects (Durstenfeld 1964).
    ///
    /// **Deterministic tie-breaking contract:** When `N % sum(weights) != 0` and multiple arms
    /// share the same largest remainder `(N * w_i) mod sum(weights)`, surplus slots are assigned
    /// deterministically in **ascending arm-index order** (`0, 1, ...`), matching
    /// `docs/implementation/data-tables-and-transforms.md`. Note that this introduces a systematic
    /// lower-index (arm-0) surplus bias across seeds whenever `N` is not divisible by
    /// `sum(weights)` (for example, `3` vs `2` on `N = 5` with `[1, 1]` for every seed). Use
    /// [`Self::CompleteBalancedUnbiased`] when unbiased marginal allocation across seeds is desired.
    #[default]
    CompleteBalanced,
    /// Assign counts across arms via largest-remainder (Hamilton) integer apportionment with
    /// **seeded random tie-breaking** across equal-remainder tie groups (`rng.shuffle` over each
    /// tied-remainder group), then shuffle globally across all `N` subjects (Durstenfeld 1964).
    ///
    /// Deterministic per PRNG seed while achieving exact marginal allocation probabilities
    /// `w_j / sum(w)` across seeds for symmetric equal-remainder arms when `N % sum(weights) != 0`.
    CompleteBalancedUnbiased,
    /// Sequential permuted blocks whose sizes are fixed (`block_sizes.len() == 1`) or drawn
    /// uniformly per block from `block_sizes` (`block_sizes.len() > 1`). Every block size must be
    /// a positive multiple of `sum(weights)` within the bounded per-block capacity limit
    /// (Matts & Lachin, *Controlled Clinical Trials*, 1988, 9(4), 327–344).
    PermutedBlock {
        /// Candidate positive block sizes (each an integer multiple of the total group allocation weight sum).
        block_sizes: Vec<usize>,
    },
}

/// Named treatment arm and relative allocation weight for [`SubjectRandomizationConfig`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupAllocationWeight {
    /// Non-empty treatment arm label (for example `"Vehicle"` or `"Drug 10 mg/kg"`).
    pub label: String,
    /// Positive integer allocation ratio weight (`>= 1`, default `1`; e.g. `[1, 2]` for `1:2` control:treatment allocation).
    #[serde(default = "default_group_weight")]
    pub weight: usize,
}

impl GroupAllocationWeight {
    /// Create a treatment arm with default allocation weight `1`.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), weight: 1 }
    }

    /// Create a treatment arm with explicit integer allocation weight.
    #[must_use]
    pub fn with_weight(label: impl Into<String>, weight: usize) -> Self {
        Self { label: label.into(), weight }
    }
}

/// Configuration for seeded subject-to-group randomization ([`randomize_subjects_to_groups`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SubjectRandomizationConfig {
    /// Identifier assigned to the generated schedule [`DataSheet`].
    pub sheet_id: String,
    /// Display title assigned to the generated schedule [`DataSheet`].
    pub title: String,
    /// Ordered unique subject/animal identifiers (`len >= 1`).
    pub subject_ids: Vec<String>,
    /// Treatment arms and positive integer allocation ratio weights (`len >= 1`).
    pub groups: Vec<GroupAllocationWeight>,
    /// Complete balanced Durstenfeld shuffle vs Matts–Lachin permuted-block randomization.
    pub scheme: AllocationScheme,
    /// 64-bit `DeterministicRng` seed recorded in ARRIVE provenance metadata.
    pub seed: u64,
}

impl SubjectRandomizationConfig {
    /// Construct a configuration for `subject_count` sequentially numbered subjects (`"1"..=N`).
    ///
    /// Prefer [`Self::try_from_subject_count`] when `subject_count` originates from untrusted or
    /// user-supplied input so `subject_count <= MAX_ROWS` is validated before allocating `subject_ids`.
    #[must_use]
    pub fn from_subject_count(
        sheet_id: impl Into<String>,
        title: impl Into<String>,
        subject_count: usize,
        groups: Vec<GroupAllocationWeight>,
        scheme: AllocationScheme,
        seed: u64,
    ) -> Self {
        let subject_ids = (1..=subject_count).map(|i| i.to_string()).collect();
        Self { sheet_id: sheet_id.into(), title: title.into(), subject_ids, groups, scheme, seed }
    }

    /// Fallibly construct a configuration for `subject_count` sequentially numbered subjects
    /// (`"1"..=N`), validating `subject_count <= MAX_ROWS` before allocating `subject_ids`.
    ///
    /// # Errors
    /// Returns [`TransformError::Doc`] (`DocError::TooManyRows`) when `subject_count > MAX_ROWS`.
    pub fn try_from_subject_count(
        sheet_id: impl Into<String>,
        title: impl Into<String>,
        subject_count: usize,
        groups: Vec<GroupAllocationWeight>,
        scheme: AllocationScheme,
        seed: u64,
    ) -> Result<Self, TransformError> {
        validate_rows(subject_count)?;
        let subject_ids = (1..=subject_count).map(|i| i.to_string()).collect();
        Ok(Self { sheet_id: sheet_id.into(), title: title.into(), subject_ids, groups, scheme, seed })
    }
}

/// Generated randomization schedule sheet alongside ARRIVE guideline metadata constants.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RandomizationOutput {
    /// `MultipleVariables` schedule sheet with `Subject_ID`, `Allocation_Order`, `Block_Index`, `Block_Size`, and `Assigned_Group` columns.
    pub data_sheet: DataSheet,
    /// Key–value ARRIVE 2.0 reproducibility metadata pairs (PRNG seed, scheme, arm ratios, total `N`) suitable for `InfoSheet` insertion.
    pub arrive_constants: Vec<(String, String)>,
}

/// Configuration for deterministic row sampling without replacement ([`random_sample_rows`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RowSampleConfig {
    /// 64-bit `DeterministicRng` seed ensuring reproducible row selection.
    pub seed: u64,
    /// Number of rows (`1..=source_rows`) to draw without replacement.
    pub sample_size: usize,
    /// Optional zero-based categorical column index partitioning rows into strata prior to sampling; `None` performs simple random sampling.
    #[serde(default)]
    pub stratify_column: Option<usize>,
    /// When `true` and `stratify_column` is `Some(_)`, allocates draws proportionally to stratum sizes; when `false`, splits draws evenly across strata.
    #[serde(default)]
    pub proportional_allocation: bool,
    /// Optional explicit [`SheetId`] string for the sampled output sheet; `None` derives `<source>-sample`.
    #[serde(default)]
    pub output_id: Option<String>,
    /// Optional explicit display title for the sampled output sheet; `None` derives `<title> (Sample)`.
    #[serde(default)]
    pub output_title: Option<String>,
}

/// Probability distribution family supported by [`simulate_distribution_columns`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SimulatedDistribution {
    /// Continuous uniform distribution over `[min, max)` (`min < max`, finite).
    Uniform {
        /// Inclusive lower support bound.
        min: f64,
        /// Exclusive upper support bound (`> min`).
        max: f64,
    },
    /// Univariate normal (Gaussian) distribution `N(mean, sd^2)`.
    Gaussian {
        /// Population mean `mu` (finite).
        mean: f64,
        /// Population standard deviation `sigma >= 0` (finite).
        sd: f64,
    },
    /// Lognormal distribution `exp(N(mean_log, sd_log^2))` parameterized on the natural-log scale.
    LogNormal {
        /// Mean `mu` of `ln(X)` (finite).
        mean_log: f64,
        /// Standard deviation `sigma >= 0` of `ln(X)` (finite).
        sd_log: f64,
    },
    /// Discrete binomial count distribution `Binomial(trials, p)` (Hörmann 1993 BTPE / inversion).
    Binomial {
        /// Number of Bernoulli trials `n` (`<= 2^53` for exact `f64` integer representation).
        trials: u64,
        /// Per-trial success probability `p in [0.0, 1.0]`.
        p: f64,
    },
    /// Discrete Poisson count distribution `Poisson(lambda)`.
    Poisson {
        /// Non-negative rate / mean parameter `lambda >= 0.0` (finite).
        lambda: f64,
    },
    /// Continuous exponential waiting-time distribution with density `rate * exp(-rate * x)` for `x >= 0`.
    Exponential {
        /// Strictly positive rate parameter `lambda > 0.0` (`mean = 1 / rate`).
        rate: f64,
    },
}

/// Single named output column specification for [`DistributionSimulationConfig`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SimulatedColumnSpec {
    /// Column or variable header title (`<= MAX_TITLE_BYTES`).
    pub name: String,
    /// Parametric probability distribution sampled across `n_rows`.
    pub distribution: SimulatedDistribution,
}

/// Configuration for seeded multi-distribution column simulation ([`simulate_distribution_columns`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DistributionSimulationConfig {
    /// Identifier assigned to the simulated output [`DataSheet`].
    pub sheet_id: String,
    /// Display title assigned to the simulated output [`DataSheet`].
    pub title: String,
    /// Number of independent simulated observations (`1..=MAX_ROWS`) per column.
    pub n_rows: usize,
    /// 64-bit `DeterministicRng` seed ensuring reproducible draws across platforms.
    pub seed: u64,
    /// Non-empty list of column specifications (`1..=MAX_DATA_SETS`).
    pub columns: Vec<SimulatedColumnSpec>,
    /// When `true`, emits a [`MultipleVariablesTable`] with `Continuous` variable columns; when `false`, emits an unpaired [`ColumnTable`].
    #[serde(default)]
    pub use_multiple_variables: bool,
}

/// Deterministically randomize subjects across treatment arms and emit an ARRIVE-compliant
/// `MultipleVariables` schedule sheet (`Subject_ID`, `Allocation_Order`, `Block_Index`,
/// `Block_Size`, `Assigned_Group`).
///
/// # Errors
/// Returns [`TransformError::InvalidSpec`] when subjects/groups are empty, weights are zero, or
/// permuted block sizes are not positive multiples of the sum of weights.
#[allow(clippy::cast_precision_loss)]
pub fn randomize_subjects_to_groups(config: &SubjectRandomizationConfig) -> Result<RandomizationOutput, TransformError> {
    let sum_weights = validate_randomization_config(config)?;
    let n = config.subject_ids.len();
    let assignments = assign_subject_groups(config, sum_weights)?;

    let mut mv = MultipleVariablesTable::new(5, n)?;
    let titles = ["Subject_ID", "Allocation_Order", "Block_Index", "Block_Size", "Assigned_Group"];
    let roles = [VariableRole::Categorical, VariableRole::Continuous, VariableRole::Continuous, VariableRole::Continuous, VariableRole::Categorical];
    for (col_idx, (col_title, role)) in titles.iter().zip(roles.iter()).enumerate() {
        if let Some(var) = mv.variables.get_mut(col_idx) {
            var.title = (*col_title).to_owned();
            var.lock_role(*role);
        }
    }

    let mut realized_counts = vec![0_usize; config.groups.len()];
    for (r, (group_idx, block_idx, block_size)) in assignments.iter().enumerate() {
        let Some(subject_id) = config.subject_ids.get(r) else {
            continue;
        };
        let Some(group) = config.groups.get(*group_idx) else {
            continue;
        };
        if let Some(slot) = realized_counts.get_mut(*group_idx) {
            *slot += 1;
        }
        set_mv_cell(&mut mv, 0, r, Cell::text(subject_id.trim()));
        set_mv_cell(&mut mv, 1, r, Cell::number((r + 1) as f64));
        set_mv_cell(&mut mv, 2, r, Cell::number(*block_idx as f64));
        set_mv_cell(&mut mv, 3, r, Cell::number(*block_size as f64));
        set_mv_cell(&mut mv, 4, r, Cell::text(group.label.trim()));
    }

    let data_sheet = DataSheet::new(config.sheet_id.as_str(), config.title.as_str(), TableArchetype::MultipleVariables(mv))?;
    let arrive_constants = build_arrive_constants(config, n, &realized_counts);
    Ok(RandomizationOutput { data_sheet, arrive_constants })
}

/// Deterministically sample `config.sample_size` unique rows from `source` **without replacement**
/// via partial Fisher–Yates shuffling (optionally stratified proportionally or equally across
/// `config.stratify_column`).
///
/// Selected row indices are sorted in ascending original row order to preserve row-paired
/// semantics on `Xy`, `Survival`, and matched `Column` tables while keeping source observations
/// unmutated.
///
/// # Errors
/// Returns [`TransformError::InvalidSpec`] when `sample_size == 0`, `sample_size > row_count`,
/// `stratify_column` is out of bounds, or `output_id` / `output_title` is invalid.
/// Sample `config.sample_size` rows without replacement from `source` (`R9.14`), returning the
/// sampled [`DataSheet`] together with the eligible non-blank, non-excluded population row count.
pub fn random_sample_rows_with_population(source: &DataSheet, config: &RowSampleConfig) -> Result<(DataSheet, usize), TransformError> {
    let (selected, population_size) = sample_row_indices_with_population(source, config)?;
    let id = config.output_id.clone().unwrap_or_else(|| bounded_suffixed_str(source.id.as_str(), "-sample", MAX_SHEET_ID_BYTES));
    if id.trim().is_empty() {
        return Err(TransformError::Doc(DocError::EmptyIdentifier));
    }
    let title = config.output_title.clone().unwrap_or_else(|| bounded_suffixed_str(&source.title, " (Random Sample)", MAX_TITLE_BYTES));
    validate_title(&title)?;

    let mut out = source.clone();
    out.id = SheetId::new(id);
    out.title = title;
    out.frozen = false;
    out.linked_regions.clear();
    try_retain_rows(&mut out.archetype, &selected)?;
    snapshot_calculated_variables(&mut out.archetype);
    out.exclusion_notes = remap_exclusion_notes(&source.exclusion_notes, &selected);
    out.plate_well_origins = remap_plate_well_origins(&source.plate_well_origins, &selected);
    out.prune_stale_plate_well_origins();
    out.validate()?;
    Ok((out, population_size))
}

/// Sample `config.sample_size` rows without replacement from `source` (`R9.14`), preserving
/// column types, titles, row titles, and surviving exclusion/plate provenance.
pub fn random_sample_rows(source: &DataSheet, config: &RowSampleConfig) -> Result<DataSheet, TransformError> {
    random_sample_rows_with_population(source, config).map(|(sheet, _)| sheet)
}

fn cell_has_active_value(cell: &Cell) -> bool {
    if cell.excluded {
        return false;
    }
    match &cell.value {
        CellValue::Empty => false,
        CellValue::Text(s) => !s.trim().is_empty(),
        CellValue::Number(v) => v.is_finite(),
    }
}

fn row_has_active_value(arch: &TableArchetype, row: usize, xy_has_any_y: bool) -> bool {
    match arch {
        TableArchetype::Column(t) => t.data_sets.iter().any(|c| c.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value))),
        TableArchetype::Grouped(t) => t.data_sets.iter().any(|c| c.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value))),
        TableArchetype::Contingency(t) => t.data_sets.iter().any(|c| c.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value))),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().any(|c| c.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value))),
        TableArchetype::Xy(t) => {
            if t.data_sets.iter().any(|c| c.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value))) {
                return true;
            }
            match t.x_mode {
                curvebook_doc::XColumnMode::GeneratedSequence { .. } => !xy_has_any_y && t.x_value_at(row).is_some(),
                _ => t.x_cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value)),
            }
        }
        TableArchetype::Survival(t) => {
            t.times.get(row).is_some_and(cell_has_active_value)
                || t.cohorts.iter().any(|c| c.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value)))
        }
        TableArchetype::MultipleVariables(t) => t.variables.iter().any(|v| v.cells.get(row).is_some_and(cell_has_active_value)),
        TableArchetype::Nested(t) => t.groups.iter().any(|g| g.cells.get(row).is_some_and(|r| r.iter().any(cell_has_active_value))),
    }
}

fn sample_row_indices_with_population(source: &DataSheet, config: &RowSampleConfig) -> Result<(Vec<usize>, usize), TransformError> {
    source.archetype.validate()?;
    let row_count = source.archetype.row_count();
    if config.sample_size == 0 {
        return Err(TransformError::InvalidSpec { message: String::from("random sample_size must be >= 1") });
    }
    if let Some(col_idx) = config.stratify_column {
        if config.sample_size > row_count {
            return Err(TransformError::InvalidSpec {
                message: format!("random sample_size ({}) exceeds table row count ({row_count})", config.sample_size),
            });
        }
        let col_count = source.archetype.column_count();
        if col_idx >= col_count {
            return Err(TransformError::InvalidSpec {
                message: format!("stratify_column index {col_idx} out of bounds for table with {col_count} column(s)"),
            });
        }
        return sample_stratified_indices(source, col_idx, config);
    }

    let xy_has_any_y = matches!(
        &source.archetype,
        TableArchetype::Xy(xy) if xy.data_sets.iter().any(|c| c.cells.iter().any(|r| r.iter().any(cell_has_active_value)))
    );
    let mut pool: Vec<usize> = (0..row_count).filter(|&r| row_has_active_value(&source.archetype, r, xy_has_any_y)).collect();
    let eligible_rows = pool.len();
    if eligible_rows == 0 {
        return Err(TransformError::InvalidSpec { message: String::from("source table contains no active non-empty, non-excluded rows to sample") });
    }
    if config.sample_size > eligible_rows {
        return Err(TransformError::InvalidSpec {
            message: format!("random sample_size ({}) exceeds eligible non-empty row count ({eligible_rows})", config.sample_size),
        });
    }

    let mut rng = DeterministicRng::from_seed(config.seed);
    partial_fisher_yates(&mut pool, config.sample_size, &mut rng);
    pool.truncate(config.sample_size);
    pool.sort_unstable();
    Ok((pool, eligible_rows))
}

/// Compute the sorted, strictly distinct sampled row indices for [`random_sample_rows`].
///
/// # Errors
/// Returns [`TransformError::InvalidSpec`] when `sample_size == 0`, `sample_size > eligible_rows`, or
/// `stratify_column` is out of bounds.
pub fn sample_row_indices(source: &DataSheet, config: &RowSampleConfig) -> Result<Vec<usize>, TransformError> {
    sample_row_indices_with_population(source, config).map(|(indices, _)| indices)
}

/// Generate a synthetic `Column` or `MultipleVariables` [`DataSheet`] populated from independent
/// seeded probability distribution streams per column.
///
/// # Errors
/// Returns [`TransformError::InvalidSpec`] when `n_rows == 0`, `columns` is empty, or any
/// distribution parameter violates its mathematical domain.
pub fn simulate_distribution_columns(config: &DistributionSimulationConfig) -> Result<DataSheet, TransformError> {
    validate_simulation_config(config)?;

    let mut master_rng = DeterministicRng::from_seed(config.seed);
    let archetype = if config.use_multiple_variables {
        let mut mv = MultipleVariablesTable::new(config.columns.len(), config.n_rows)?;
        for (c, spec) in config.columns.iter().enumerate() {
            let col_seed = master_rng.next_u64();
            let mut col_rng = DeterministicRng::from_seed(col_seed);
            if let Some(var) = mv.variables.get_mut(c) {
                var.title = spec.name.clone();
                var.lock_role(VariableRole::Continuous);
                for r in 0..config.n_rows {
                    let v = sample_distribution_value(&mut col_rng, spec.distribution)?;
                    if let Some(cell) = var.cells.get_mut(r) {
                        *cell = Cell::number(v);
                    }
                }
            }
        }
        TableArchetype::MultipleVariables(mv)
    } else {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, config.columns.len(), config.n_rows)?;
        for (c, spec) in config.columns.iter().enumerate() {
            let col_seed = master_rng.next_u64();
            let mut col_rng = DeterministicRng::from_seed(col_seed);
            if let Some(ds) = table.data_sets.get_mut(c) {
                ds.title = spec.name.clone();
                for r in 0..config.n_rows {
                    let v = sample_distribution_value(&mut col_rng, spec.distribution)?;
                    if let Some(cell) = ds.cells.get_mut(r).and_then(|row| row.get_mut(0)) {
                        *cell = Cell::number(v);
                    }
                }
            }
        }
        TableArchetype::Column(table)
    };

    Ok(DataSheet::new(config.sheet_id.as_str(), config.title.as_str(), archetype)?)
}

fn set_mv_cell(mv: &mut MultipleVariablesTable, col: usize, row: usize, cell: Cell) {
    if let Some(slot) = mv.variables.get_mut(col).and_then(|v| v.cells.get_mut(row)) {
        *slot = cell;
    }
}

fn validate_randomization_config(config: &SubjectRandomizationConfig) -> Result<usize, TransformError> {
    if config.sheet_id.trim().is_empty() {
        return Err(TransformError::Doc(DocError::EmptyIdentifier));
    }
    validate_title(&config.title)?;
    if config.subject_ids.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("subject_ids must not be empty") });
    }
    validate_rows(config.subject_ids.len())?;
    let mut seen_subjects = BTreeSet::new();
    for (idx, sid) in config.subject_ids.iter().enumerate() {
        let trimmed = sid.trim();
        if trimmed.is_empty() {
            return Err(TransformError::InvalidSpec { message: format!("subject_ids[{idx}] must not be blank") });
        }
        validate_title(sid)?;
        if !seen_subjects.insert(trimmed) {
            return Err(TransformError::InvalidSpec { message: format!("duplicate subject_id `{trimmed}` at subject_ids[{idx}]") });
        }
    }
    if config.groups.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("groups must not be empty") });
    }
    let mut seen_groups = BTreeSet::new();
    let mut sum_weights = 0_usize;
    for (idx, g) in config.groups.iter().enumerate() {
        let trimmed = g.label.trim();
        if trimmed.is_empty() {
            return Err(TransformError::InvalidSpec { message: format!("groups[{idx}].label must not be blank") });
        }
        validate_title(&g.label)?;
        if !seen_groups.insert(trimmed) {
            return Err(TransformError::InvalidSpec { message: format!("duplicate group label `{trimmed}` at groups[{idx}].label") });
        }
        if g.weight == 0 {
            return Err(TransformError::InvalidSpec { message: format!("groups[{idx}] (`{trimmed}`) weight must be >= 1") });
        }
        sum_weights = sum_weights
            .checked_add(g.weight)
            .ok_or_else(|| TransformError::InvalidSpec { message: String::from("sum of group weights overflows") })?;
    }
    if let AllocationScheme::PermutedBlock { block_sizes } = &config.scheme {
        if block_sizes.is_empty() {
            return Err(TransformError::InvalidSpec { message: String::from("PermutedBlock block_sizes must not be empty") });
        }
        let n_subjects = config.subject_ids.len();
        let max_block_size = n_subjects.saturating_mul(16).clamp_or_lo(65_536, curvebook_doc::MAX_ROWS);
        for &b in block_sizes {
            if b == 0 {
                return Err(TransformError::InvalidSpec {
                    message: format!("PermutedBlock size {b} must be a positive multiple of sum(weights) = {sum_weights}"),
                });
            }
            if b > max_block_size {
                return Err(TransformError::InvalidSpec {
                    message: format!("PermutedBlock size {b} exceeds maximum permitted block size {max_block_size} for {n_subjects} subject(s)"),
                });
            }
            if b % sum_weights != 0 {
                return Err(TransformError::InvalidSpec {
                    message: format!("PermutedBlock size {b} must be a positive multiple of sum(weights) = {sum_weights}"),
                });
            }
        }
    }
    Ok(sum_weights)
}

fn assign_subject_groups(config: &SubjectRandomizationConfig, sum_weights: usize) -> Result<Vec<(usize, usize, usize)>, TransformError> {
    let n = config.subject_ids.len();
    let mut rng = DeterministicRng::from_seed(config.seed);

    match &config.scheme {
        AllocationScheme::CompleteBalanced => {
            let weights: Vec<usize> = config.groups.iter().map(|g| g.weight).collect();
            let counts = hamilton_apportion(n, &weights);
            let mut pool = Vec::with_capacity(n);
            for (g_idx, &count) in counts.iter().enumerate() {
                pool.resize(pool.len() + count, g_idx);
            }
            rng.shuffle(&mut pool);
            Ok(pool.into_iter().map(|g_idx| (g_idx, 1, n)).collect())
        }
        AllocationScheme::CompleteBalancedUnbiased => {
            let weights: Vec<usize> = config.groups.iter().map(|g| g.weight).collect();
            let counts = hamilton_apportion_unbiased(n, &weights, &mut rng);
            let mut pool = Vec::with_capacity(n);
            for (g_idx, &count) in counts.iter().enumerate() {
                pool.resize(pool.len() + count, g_idx);
            }
            rng.shuffle(&mut pool);
            Ok(pool.into_iter().map(|g_idx| (g_idx, 1, n)).collect())
        }
        AllocationScheme::PermutedBlock { block_sizes } => {
            let mut out = Vec::with_capacity(n);
            let mut block_idx = 0_usize;
            let Some(&first_block_size) = block_sizes.first() else {
                return Err(TransformError::InvalidSpec { message: String::from("PermutedBlock requires at least one block size") });
            };
            while out.len() < n {
                block_idx += 1;
                let block_size = if block_sizes.len() == 1 {
                    first_block_size
                } else {
                    let picked = rng.gen_index(block_sizes.len()).unwrap_or(0);
                    block_sizes.get(picked).copied().unwrap_or(first_block_size)
                };
                let mult = block_size / sum_weights;
                let mut block = Vec::new();
                block.try_reserve_exact(block_size).map_err(|_| TransformError::InvalidSpec {
                    message: format!("PermutedBlock size {block_size} exceeds available memory capacity"),
                })?;
                for (g_idx, g) in config.groups.iter().enumerate() {
                    let count = g
                        .weight
                        .checked_mul(mult)
                        .ok_or_else(|| TransformError::InvalidSpec { message: String::from("block slot count overflow") })?;
                    block.resize(block.len() + count, g_idx);
                }
                rng.shuffle(&mut block);
                let take = (n - out.len()).min(block_size);
                for g_idx in block.into_iter().take(take) {
                    out.push((g_idx, block_idx, block_size));
                }
            }
            Ok(out)
        }
    }
}

fn build_arrive_constants(config: &SubjectRandomizationConfig, total_subjects: usize, realized_counts: &[usize]) -> Vec<(String, String)> {
    let method = match &config.scheme {
        AllocationScheme::CompleteBalanced => String::from("complete_balanced"),
        AllocationScheme::CompleteBalancedUnbiased => String::from("complete_balanced_unbiased"),
        AllocationScheme::PermutedBlock { .. } => String::from("permuted_block"),
    };
    let ratio = config.groups.iter().map(|g| g.weight.to_string()).collect::<Vec<_>>().join(":");
    let realized = config.groups.iter().zip(realized_counts.iter()).map(|(g, &c)| format!("{}={c}", g.label.trim())).collect::<Vec<_>>().join(", ");
    let block_sizes = match &config.scheme {
        AllocationScheme::CompleteBalanced | AllocationScheme::CompleteBalancedUnbiased => total_subjects.to_string(),
        AllocationScheme::PermutedBlock { block_sizes } => block_sizes.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
    };
    vec![
        (String::from("randomization.seed"), config.seed.to_string()),
        (String::from("randomization.method"), method),
        (String::from("randomization.allocation_ratio"), ratio),
        (String::from("randomization.realized_counts"), realized),
        (String::from("randomization.block_sizes"), block_sizes),
        (String::from("randomization.total_subjects"), total_subjects.to_string()),
    ]
}

/// Largest-remainder (Hamilton) integer apportionment of `total` units across `weights`.
///
/// Assigns base quotas `floor(total * w_i / sum(weights))` and distributes remaining units to
/// entries with largest exact remainders `(total * w_i) mod sum(weights)`, breaking ties deterministically
/// in **ascending index order** (`0, 1, ...`).
fn hamilton_apportion(total: usize, weights: &[usize]) -> Vec<usize> {
    hamilton_apportion_impl(total, weights, None)
}

/// Largest-remainder (Hamilton) integer apportionment breaking equal-remainder ties uniformly at
/// random via `rng.shuffle` over each tied-remainder group (Durstenfeld 1964).
fn hamilton_apportion_unbiased(total: usize, weights: &[usize], rng: &mut DeterministicRng) -> Vec<usize> {
    hamilton_apportion_impl(total, weights, Some(rng))
}

fn hamilton_apportion_impl(total: usize, weights: &[usize], rng: Option<&mut DeterministicRng>) -> Vec<usize> {
    let k = weights.len();
    let mut alloc = vec![0_usize; k];
    if total == 0 || k == 0 {
        return alloc;
    }
    let total_weight: u128 = weights.iter().map(|&w| w as u128).sum();
    if total_weight == 0 {
        return alloc;
    }
    let total_u128 = total as u128;
    let mut remainders: Vec<(usize, u128)> = Vec::with_capacity(k);
    let mut assigned = 0_usize;

    for ((idx, &w), slot) in weights.iter().enumerate().zip(alloc.iter_mut()) {
        let num = total_u128 * (w as u128);
        #[allow(clippy::cast_possible_truncation)]
        let base = (num / total_weight) as usize;
        let rem = num % total_weight;
        *slot = base;
        assigned += base;
        remainders.push((idx, rem));
    }

    let leftover = total.saturating_sub(assigned);
    remainders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if let Some(rng) = rng {
        let mut start = 0;
        while let Some(&(_, rem_val)) = remainders.get(start) {
            let mut end = start + 1;
            while remainders.get(end).is_some_and(|&(_, r)| r == rem_val) {
                end += 1;
            }
            if end - start > 1
                && let Some(tie_slice) = remainders.get_mut(start..end)
            {
                rng.shuffle(tie_slice);
            }
            start = end;
        }
    }
    for &(idx, _) in remainders.iter().take(leftover) {
        if let Some(slot) = alloc.get_mut(idx) {
            *slot += 1;
        }
    }
    alloc
}

fn extract_active_stratum_key(arch: &TableArchetype, row: usize, col: usize) -> Option<String> {
    let cell = arch.data_cell(CellCoord::new(row, col, 0))?;
    if cell.excluded {
        return None;
    }
    match &cell.value {
        CellValue::Empty => None,
        CellValue::Text(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        CellValue::Number(v) if v.is_finite() => {
            let normalized = if *v == 0.0 { 0.0 } else { *v };
            Some(format!("{normalized}"))
        }
        CellValue::Number(_) => None,
    }
}

fn sample_stratified_indices(source: &DataSheet, col_idx: usize, config: &RowSampleConfig) -> Result<(Vec<usize>, usize), TransformError> {
    let row_count = source.archetype.row_count();
    let mut strata: Vec<Vec<usize>> = Vec::new();
    let mut key_to_stratum: HashMap<String, usize> = HashMap::new();
    let mut eligible_rows = 0_usize;

    for r in 0..row_count {
        let Some(key) = extract_active_stratum_key(&source.archetype, r, col_idx) else {
            continue;
        };
        eligible_rows += 1;
        if let Some(&s_idx) = key_to_stratum.get(&key) {
            if let Some(bucket) = strata.get_mut(s_idx) {
                bucket.push(r);
            }
        } else {
            let s_idx = strata.len();
            key_to_stratum.insert(key, s_idx);
            strata.push(vec![r]);
        }
    }

    if eligible_rows == 0 {
        return Err(TransformError::InvalidSpec {
            message: format!("stratify_column {col_idx} contains no active non-empty, non-excluded stratum values"),
        });
    }
    if config.sample_size > eligible_rows {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "random sample_size ({}) exceeds active stratified row count ({eligible_rows}) in stratify_column {col_idx}",
                config.sample_size
            ),
        });
    }

    let sizes: Vec<usize> = strata.iter().map(Vec::len).collect();
    let targets = if config.proportional_allocation {
        apportion_stratified_proportional(config.sample_size, &sizes)
    } else {
        apportion_stratified_equal(config.sample_size, &sizes)
    };

    let mut rng = DeterministicRng::from_seed(config.seed);
    let mut selected = Vec::with_capacity(config.sample_size);
    for (bucket, &take) in strata.iter_mut().zip(targets.iter()) {
        if take == 0 {
            continue;
        }
        partial_fisher_yates(bucket, take, &mut rng);
        selected.extend(bucket.iter().take(take).copied());
    }
    selected.sort_unstable();
    Ok((selected, eligible_rows))
}

/// Iterative constrained Hamilton allocation for stratified proportional sampling (`sum n_h = S`, `l_h <= n_h <= N_h`).
///
/// Enforces minimum-one clamping (`l_h = 1` when `sample_size >= stratum_sizes.len()` and `N_h >= 1`)
/// and stratum-capacity capping (`n_h <= N_h`), freezing any clamped strata and re-running largest-remainder
/// apportionment (with ascending stratum-index tie-breaks) on the residual `remaining` budget across active strata.
fn apportion_stratified_proportional(sample_size: usize, stratum_sizes: &[usize]) -> Vec<usize> {
    let s_count = stratum_sizes.len();
    let mut alloc = vec![0_usize; s_count];
    if sample_size == 0 || s_count == 0 {
        return alloc;
    }

    let enforce_min_one = sample_size >= s_count;
    let mut active: Vec<usize> = (0..s_count).collect();
    let mut remaining = sample_size;

    loop {
        if active.is_empty() || remaining == 0 {
            break;
        }
        let active_weights: Vec<usize> = active.iter().filter_map(|&idx| stratum_sizes.get(idx).copied()).collect();
        let proposal = hamilton_apportion(remaining, &active_weights);

        let mut clamped_any = false;
        let mut next_active = Vec::with_capacity(active.len());

        for (&stratum_idx, &proposed) in active.iter().zip(proposal.iter()) {
            let cap = stratum_sizes.get(stratum_idx).copied().unwrap_or(0);
            if enforce_min_one && proposed == 0 && cap >= 1 {
                if let Some(slot) = alloc.get_mut(stratum_idx) {
                    *slot = 1;
                }
                remaining = remaining.saturating_sub(1);
                clamped_any = true;
            } else if proposed > cap {
                if let Some(slot) = alloc.get_mut(stratum_idx) {
                    *slot = cap;
                }
                remaining = remaining.saturating_sub(cap);
                clamped_any = true;
            } else {
                next_active.push(stratum_idx);
            }
        }

        if !clamped_any {
            for (&stratum_idx, &proposed) in active.iter().zip(proposal.iter()) {
                if let Some(slot) = alloc.get_mut(stratum_idx) {
                    *slot = proposed;
                }
            }
            break;
        }
        active = next_active;
    }

    alloc
}

/// Equal-size stratified water-filling allocation subject to per-stratum capacity (`0 <= n_h <= N_h`).
///
/// Repeatedly distributes `remaining / |unsaturated|` evenly across strata with `n_h < N_h`, allocating
/// residual units (`remaining < |unsaturated|`) one-by-one in **ascending stratum-index order**.
fn apportion_stratified_equal(sample_size: usize, stratum_sizes: &[usize]) -> Vec<usize> {
    let s_count = stratum_sizes.len();
    let mut alloc = vec![0_usize; s_count];
    let mut remaining = sample_size;

    while remaining > 0 {
        let unsaturated: Vec<usize> =
            alloc.iter().zip(stratum_sizes.iter()).enumerate().filter_map(|(i, (&a, &cap))| (a < cap).then_some(i)).collect();
        if unsaturated.is_empty() {
            break;
        }
        let step = remaining / unsaturated.len();
        if step == 0 {
            for &idx in unsaturated.iter().take(remaining) {
                if let Some(slot) = alloc.get_mut(idx) {
                    *slot += 1;
                }
            }
            break;
        }
        for idx in unsaturated {
            if let (Some(slot), Some(&cap)) = (alloc.get_mut(idx), stratum_sizes.get(idx)) {
                let add = step.min(cap.saturating_sub(*slot));
                *slot += add;
                remaining -= add;
            }
        }
    }
    alloc
}

/// First `k` steps of a Fisher-Yates shuffle (Durstenfeld 1964, run front to back): position `i`
/// swaps with a uniformly chosen position in `i..n`, so `pool[..k]` is a uniform random sample
/// without replacement.
fn partial_fisher_yates(pool: &mut [usize], k: usize, rng: &mut DeterministicRng) {
    let n = pool.len();
    let take = k.min(n);
    for i in 0..take {
        if let Some(offset) = rng.gen_index(n - i) {
            pool.swap(i, i + offset);
        }
    }
}

pub(crate) fn remap_exclusion_notes(notes: &[CellExclusionNote], selected_rows: &[usize]) -> Vec<CellExclusionNote> {
    if notes.is_empty() {
        return Vec::new();
    }
    let mut old_to_new: HashMap<usize, usize> = HashMap::with_capacity(selected_rows.len());
    for (new_row, &old_row) in selected_rows.iter().enumerate() {
        old_to_new.insert(old_row, new_row);
    }
    let mut remapped: Vec<CellExclusionNote> = notes
        .iter()
        .filter_map(|note| {
            old_to_new.get(&note.coord.row).map(|&new_row| CellExclusionNote {
                coord: CellCoord::new(new_row, note.coord.col, note.coord.subcol),
                reason_tag: note.reason_tag.clone(),
                note: note.note.clone(),
                timestamp_utc: note.timestamp_utc.clone(),
            })
        })
        .collect();
    remapped.sort_by_key(|n| n.coord);
    remapped
}

pub(crate) fn remap_plate_well_origins(origins: &[PlateCellOrigin], kept_rows: &[usize]) -> Vec<PlateCellOrigin> {
    if origins.is_empty() {
        return Vec::new();
    }
    let mut old_to_new: HashMap<usize, usize> = HashMap::with_capacity(kept_rows.len());
    for (new_row, &old_row) in kept_rows.iter().enumerate() {
        old_to_new.insert(old_row, new_row);
    }
    let mut remapped: Vec<PlateCellOrigin> = origins
        .iter()
        .filter_map(|origin| {
            old_to_new
                .get(&origin.coord.row)
                .map(|&new_row| PlateCellOrigin { coord: CellCoord::new(new_row, origin.coord.col, origin.coord.subcol), well: origin.well.clone() })
        })
        .collect();
    remapped.sort_by_key(|o| o.coord);
    remapped.dedup_by_key(|o| o.coord);
    remapped
}

pub(crate) fn remap_swapped_error_origins(origins: &mut [PlateCellOrigin], swapped_rows: &[usize], col: usize) {
    if origins.is_empty() || swapped_rows.is_empty() {
        return;
    }
    let swapped: HashSet<usize> = swapped_rows.iter().copied().collect();
    let mut changed = false;
    for origin in origins.iter_mut() {
        if origin.coord.col == col && (origin.coord.subcol == 1 || origin.coord.subcol == 2) && swapped.contains(&origin.coord.row) {
            origin.coord.subcol = if origin.coord.subcol == 1 { 2 } else { 1 };
            changed = true;
        }
    }
    if changed {
        origins.sort_by_key(|o| o.coord);
    }
}

pub(crate) fn remap_swapped_error_origins_batch(origins: &mut [PlateCellOrigin], swapped: &[(usize, usize)]) {
    if origins.is_empty() || swapped.is_empty() {
        return;
    }
    let swapped_set: HashSet<(usize, usize)> = swapped.iter().copied().collect();
    let mut changed = false;
    for origin in origins.iter_mut() {
        if (origin.coord.subcol == 1 || origin.coord.subcol == 2) && swapped_set.contains(&(origin.coord.row, origin.coord.col)) {
            origin.coord.subcol = if origin.coord.subcol == 1 { 2 } else { 1 };
            changed = true;
        }
    }
    if changed {
        origins.sort_by_key(|o| o.coord);
    }
}

fn validate_simulation_config(config: &DistributionSimulationConfig) -> Result<(), TransformError> {
    if config.sheet_id.trim().is_empty() {
        return Err(TransformError::Doc(DocError::EmptyIdentifier));
    }
    validate_title(&config.title)?;
    if config.n_rows == 0 {
        return Err(TransformError::InvalidSpec { message: String::from("distribution simulation n_rows must be >= 1") });
    }
    validate_rows(config.n_rows)?;
    if config.columns.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("distribution simulation columns must not be empty") });
    }
    validate_data_sets(config.columns.len())?;
    validate_cell_budget(config.n_rows, config.columns.len(), 1, 0, "distribution simulation")?;

    for (idx, col) in config.columns.iter().enumerate() {
        validate_title(&col.name)?;
        validate_distribution(idx, col.distribution)?;
    }
    Ok(())
}

fn validate_distribution(col_idx: usize, dist: SimulatedDistribution) -> Result<(), TransformError> {
    match dist {
        SimulatedDistribution::Uniform { min, max } => {
            if !min.is_finite() || !max.is_finite() || min >= max {
                return Err(TransformError::InvalidSpec {
                    message: format!("column {col_idx} Uniform requires finite min < max, got [{min}, {max}]"),
                });
            }
        }
        SimulatedDistribution::Gaussian { mean, sd } => {
            if !mean.is_finite() || !sd.is_finite() || sd < 0.0 {
                return Err(TransformError::InvalidSpec {
                    message: format!("column {col_idx} Gaussian requires finite mean and sd >= 0, got mean={mean}, sd={sd}"),
                });
            }
        }
        SimulatedDistribution::LogNormal { mean_log, sd_log } => {
            if !mean_log.is_finite() || !sd_log.is_finite() || sd_log < 0.0 {
                return Err(TransformError::InvalidSpec {
                    message: format!("column {col_idx} LogNormal requires finite mean_log and sd_log >= 0, got mean_log={mean_log}, sd_log={sd_log}"),
                });
            }
        }
        SimulatedDistribution::Binomial { trials, p } => {
            if trials > MAX_BINOMIAL_TRIALS {
                return Err(TransformError::InvalidSpec {
                    message: format!("column {col_idx} Binomial trials ({trials}) exceeds exact f64 integer bound {MAX_BINOMIAL_TRIALS}"),
                });
            }
            if !p.is_finite() || !(0.0..=1.0).contains(&p) {
                return Err(TransformError::InvalidSpec { message: format!("column {col_idx} Binomial probability p must lie in [0, 1], got {p}") });
            }
        }
        SimulatedDistribution::Poisson { lambda } => {
            if !lambda.is_finite() || !(0.0..=1e15).contains(&lambda) {
                return Err(TransformError::InvalidSpec {
                    message: format!("column {col_idx} Poisson lambda must be finite in [0, 1e15], got {lambda}"),
                });
            }
        }
        SimulatedDistribution::Exponential { rate } => {
            if !rate.is_finite() || rate <= 0.0 {
                return Err(TransformError::InvalidSpec { message: format!("column {col_idx} Exponential rate must be finite and > 0, got {rate}") });
            }
        }
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn sample_distribution_value(rng: &mut DeterministicRng, dist: SimulatedDistribution) -> Result<f64, TransformError> {
    let val = match dist {
        SimulatedDistribution::Uniform { min, max } => {
            let u = rng.next_f64();
            (1.0 - u) * min + u * max
        }
        SimulatedDistribution::Gaussian { mean, sd } => {
            if sd == 0.0 {
                mean
            } else {
                rng.normal(mean, sd)?
            }
        }
        SimulatedDistribution::LogNormal { mean_log, sd_log } => {
            let z = if sd_log == 0.0 { mean_log } else { rng.normal(mean_log, sd_log)? };
            let exp_z = z.exp();
            if !exp_z.is_finite() {
                return Err(TransformError::EvalError { message: format!("LogNormal sample exp({z}) overflowed finite f64 range") });
            }
            exp_z
        }
        SimulatedDistribution::Binomial { trials, p } => sample_binomial(rng, trials, p)? as f64,
        SimulatedDistribution::Poisson { lambda } => rng.poisson(lambda)? as f64,
        SimulatedDistribution::Exponential { rate } => -rng.next_open_f64().ln() / rate,
    };
    if !val.is_finite() {
        return Err(TransformError::EvalError { message: format!("simulated sample for {dist:?} overflowed finite f64 range") });
    }
    Ok(val)
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn sample_binomial(rng: &mut DeterministicRng, trials: u64, p: f64) -> Result<u64, TransformError> {
    if trials > MAX_BINOMIAL_TRIALS {
        return Err(TransformError::InvalidSpec {
            message: format!("Binomial trials ({trials}) exceeds exact f64 integer bound {MAX_BINOMIAL_TRIALS}"),
        });
    }
    if trials == 0 || p == 0.0 {
        return Ok(0);
    }
    if p == 1.0 {
        return Ok(trials);
    }
    let flip = p > 0.5;
    let q = if flip { 1.0 - p } else { p };
    if q == 0.0 {
        return Ok(if flip { trials } else { 0 });
    }

    let drawn = if trials <= 32 {
        let mut count = 0_u64;
        for _ in 0..trials {
            if rng.next_f64() < q {
                count += 1;
            }
        }
        count
    } else if (trials as f64) * q < 10.0 {
        sample_binomial_geo(rng, trials, q)
    } else {
        sample_binomial_btrs(rng, trials, q)
    };

    Ok(if flip { trials - drawn } else { drawn })
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn sample_binomial_geo(rng: &mut DeterministicRng, trials: u64, q: f64) -> u64 {
    let ln_1_q = (-q).ln_1p();
    if !ln_1_q.is_finite() || ln_1_q >= 0.0 {
        return 0;
    }
    let mut sum = 0_u64;
    let mut k = 0_u64;
    loop {
        let u = rng.next_open_f64();
        let gap_minus_one = (u.ln() / ln_1_q).floor();
        let remaining = trials - sum;
        if !gap_minus_one.is_finite() || gap_minus_one < 0.0 || gap_minus_one >= (remaining as f64) {
            break;
        }
        let step_minus_one = gap_minus_one as u64;
        if step_minus_one >= remaining {
            break;
        }
        sum += step_minus_one + 1;
        k += 1;
    }
    k
}

// Hörmann (1993) BTRS transformed rejection for binomial with n * q >= 10, q <= 0.5.
// Set-up constants b, a, c and the mode follow the paper's Table 1 and BTRS step 0. Alpha uses
// Table 1's `(2.83 + 5.1 / b) * spq` (also used in the paper's BTRD); the printed BTRS listing
// shows `1.5 / b`, which disagrees with Table 1. The paper's `us >= 0.07 && v <= v_r` squeeze is
// omitted, which only costs speed. The acceptance test compares against the log-pmf ratio computed
// with Loader's saddlepoint form instead of the paper's Stirling log-factorials.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn sample_binomial_btrs(rng: &mut DeterministicRng, trials: u64, q: f64) -> u64 {
    let n = trials as f64;
    let s = (n * q * (1.0 - q)).sqrt();
    let b = 1.15 + 2.53 * s;
    let a = -0.0873 + 0.0248 * b + 0.01 * q;
    let c = n * q + 0.5;
    let alpha = (2.83 + 5.1 / b) * s;
    let mode = ((n * q + q).floor() as u64).min(trials);
    let ln_pm = ln_binomial_pmf(trials, mode, q);

    for _ in 0..10_000 {
        let u = rng.next_open_f64() - 0.5;
        let v = rng.next_open_f64();
        let us = 0.5 - u.abs();
        let k_f = ((2.0 * a / us + b) * u + c).floor();
        if !k_f.is_finite() || k_f < 0.0 || k_f > n {
            continue;
        }
        let k = k_f as u64;
        if k > trials {
            continue;
        }
        let lhs = (v * alpha / (a / (us * us) + b)).ln();
        let rhs = ln_binomial_pmf(trials, k, q) - ln_pm;
        if lhs <= rhs {
            return k;
        }
    }
    mode
}

/// Evaluate `ln C(n, k) q^k (1 - q)^(n - k)` via Loader's saddlepoint deviance without
/// subtracting `O(n)` log-factorial and log-probability terms.
#[allow(clippy::cast_precision_loss)]
fn ln_binomial_pmf(trials: u64, k: u64, q: f64) -> f64 {
    let nf = trials as f64;
    if k == 0 {
        return nf * (-q).ln_1p();
    }
    if k == trials {
        return nf * q.ln();
    }
    let kf = k as f64;
    let mf = (trials - k) as f64;
    let main = -HALF_LN_2PI + 0.5 * (nf / (kf * mf)).ln();
    let corr = stirling_err(nf) - stirling_err(kf) - stirling_err(mf);
    let dev = deviance_bd0(kf, nf * q) + deviance_bd0(mf, nf * (1.0 - q));
    main + corr - dev
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellCoord, CellExclusionNote, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DocError,
        GroupedTable, MAX_ROWS, MAX_TITLE_BYTES, MultipleVariablesTable, NestedTable, PartsOfWholeTable, SequenceProgression, SubcolumnMode,
        SurvivalTable, TableArchetype, TransformAnalysisSpec, VariableRole, VariableSource, XyTable,
    };
    use curvebook_math::sum::SummaryMoments;
    use serde::Deserialize;

    use super::{
        AllocationScheme, DistributionSimulationConfig, GroupAllocationWeight, RowSampleConfig, SimulatedColumnSpec, SimulatedDistribution,
        SubjectRandomizationConfig, random_sample_rows, randomize_subjects_to_groups, sample_row_indices, simulate_distribution_columns,
    };
    use crate::error::TransformError;
    use crate::ops::{TransformContext, execute_analysis_transform};
    use crate::test_helpers as th;

    fn mv_counts(sheet: &DataSheet, col: usize) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for cell in &th::as_mv(sheet).variables[col].cells {
            *counts.entry(cell.active_text().unwrap().to_owned()).or_insert(0) += 1;
        }
        counts
    }

    fn assert_counts(counts: &BTreeMap<String, usize>, expected: &[(&str, usize)]) {
        for &(k, v) in expected {
            assert_eq!(counts.get(k).copied(), Some(v), "key={k}");
        }
    }

    fn assert_arrive(pairs: &[(String, String)], expected: &[(&str, &str)]) {
        let map: BTreeMap<&str, &str> = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        for &(k, v) in expected {
            assert_eq!(map.get(k).copied(), Some(v), "arrive key={k}");
        }
    }

    fn weights(gs: &[(&str, usize)]) -> Vec<GroupAllocationWeight> {
        gs.iter().map(|&(l, w)| if w == 1 { GroupAllocationWeight::new(l) } else { GroupAllocationWeight::with_weight(l, w) }).collect()
    }

    fn rand_cfg(n: usize, gs: &[(&str, usize)], scheme: AllocationScheme, seed: u64) -> SubjectRandomizationConfig {
        SubjectRandomizationConfig::from_subject_count("r", "R", n, weights(gs), scheme, seed)
    }

    fn sample_cfg(seed: u64, n: usize, strat: Option<usize>, prop: bool) -> RowSampleConfig {
        RowSampleConfig { seed, sample_size: n, stratify_column: strat, proportional_allocation: prop, output_id: None, output_title: None }
    }

    fn strata_cells(runs: &[(&str, usize)]) -> Vec<Cell> {
        runs.iter().flat_map(|&(s, n)| vec![Cell::text(s); n]).collect()
    }

    fn sim_cfg(n_rows: usize, seed: u64, cols: &[(&str, SimulatedDistribution)], mv: bool) -> DistributionSimulationConfig {
        let columns = cols.iter().map(|&(n, d)| SimulatedColumnSpec { name: n.to_owned(), distribution: d }).collect();
        DistributionSimulationConfig { sheet_id: String::from("sim"), title: String::from("Sim"), n_rows, seed, columns, use_multiple_variables: mv }
    }

    #[test]
    fn complete_balanced_weighted_randomization_is_reproducible_and_exact() {
        let cfg = rand_cfg(20, &[("HighDose", 2), ("LowDose", 1), ("Vehicle", 1)], AllocationScheme::CompleteBalanced, 202_601);
        let out_a = randomize_subjects_to_groups(&cfg).unwrap();
        assert_eq!(out_a, randomize_subjects_to_groups(&cfg).unwrap());
        let mut cfg_other = cfg.clone();
        cfg_other.seed = 9999;
        assert_ne!(out_a.data_sheet, randomize_subjects_to_groups(&cfg_other).unwrap().data_sheet);

        assert_counts(&mv_counts(&out_a.data_sheet, 4), &[("HighDose", 10), ("LowDose", 5), ("Vehicle", 5)]);
        let mv = th::as_mv(&out_a.data_sheet);
        let titles: Vec<&str> = mv.variables.iter().map(|v| v.title.as_str()).collect();
        assert_eq!(titles, ["Subject_ID", "Allocation_Order", "Block_Index", "Block_Size", "Assigned_Group"]);
        let (v0, v1, v2, v3, v4) = (&mv.variables[0], &mv.variables[1], &mv.variables[2], &mv.variables[3], &mv.variables[4]);
        assert_eq!((v0.role, v1.role, v4.role), (VariableRole::Categorical, VariableRole::Continuous, VariableRole::Categorical));
        assert_eq!((th::num(&v1.cells[0]), th::num(&v1.cells[19]), th::num(&v2.cells[0]), th::num(&v3.cells[0])), (1.0, 20.0, 1.0, 20.0));
        assert_arrive(
            &out_a.arrive_constants,
            &[
                ("randomization.seed", "202601"),
                ("randomization.method", "complete_balanced"),
                ("randomization.allocation_ratio", "2:1:1"),
                ("randomization.block_sizes", "20"),
                ("randomization.total_subjects", "20"),
            ],
        );
    }

    #[test]
    fn permuted_block_fixed_and_variable_sizes_balance_per_block_and_trim_cleanly() {
        let mut fixed_cfg = rand_cfg(14, &[("A", 1), ("B", 1)], AllocationScheme::PermutedBlock { block_sizes: vec![4] }, 77);
        fixed_cfg.subject_ids = (1..=14).map(|i| format!("M-{i:02}")).collect();
        let fmv = th::into_mv(randomize_subjects_to_groups(&fixed_cfg).unwrap().data_sheet);
        assert_eq!(fmv.row_count(), 14);
        for blk in 0..3 {
            let mut counts = (0_usize, 0_usize);
            for r in (blk * 4)..(blk * 4 + 4) {
                assert_eq!((th::num(&fmv.variables[2].cells[r]), th::num(&fmv.variables[3].cells[r])), ((blk + 1) as f64, 4.0));
                match fmv.variables[4].cells[r].active_text() {
                    Some("A") => counts.0 += 1,
                    Some("B") => counts.1 += 1,
                    other => panic!("unexpected group {other:?}"),
                }
            }
            assert_eq!(counts, (2, 2));
        }
        assert_eq!((th::num(&fmv.variables[2].cells[12]), th::num(&fmv.variables[2].cells[13])), (4.0, 4.0));

        let mut multi_cfg = rand_cfg(32, &[("Drug", 2), ("Placebo", 2)], AllocationScheme::PermutedBlock { block_sizes: vec![4, 8] }, 4242);
        multi_cfg.subject_ids = (1..=32).map(|i| format!("S{i}")).collect();
        let multi_out = randomize_subjects_to_groups(&multi_cfg).unwrap();
        let mmv = th::as_mv(&multi_out.data_sheet);
        let (mut seen_sizes, mut row) = (BTreeSet::new(), 0);
        while row < mmv.row_count() {
            let (b_idx, b_sz) = (th::num(&mmv.variables[2].cells[row]) as usize, th::num(&mmv.variables[3].cells[row]) as usize);
            assert!(b_sz == 4 || b_sz == 8);
            seen_sizes.insert(b_sz);
            let end = (row + b_sz).min(mmv.row_count());
            let mut counts = (0_usize, 0_usize);
            for r in row..end {
                assert_eq!((th::num(&mmv.variables[2].cells[r]) as usize, th::num(&mmv.variables[3].cells[r]) as usize), (b_idx, b_sz));
                match mmv.variables[4].cells[r].active_text() {
                    Some("Drug") => counts.0 += 1,
                    Some("Placebo") => counts.1 += 1,
                    other => panic!("unexpected group {other:?}"),
                }
            }
            if end - row == b_sz {
                assert_eq!(counts, (b_sz / 2, b_sz / 2));
            }
            row = end;
        }
        assert_eq!(seen_sizes.len(), 2);
        assert_arrive(
            &multi_out.arrive_constants,
            &[("randomization.method", "permuted_block"), ("randomization.block_sizes", "4, 8"), ("randomization.allocation_ratio", "2:2")],
        );
    }

    #[test]
    fn group_weight_serde_defaults_omitted_weight_to_one_and_validates_errors() {
        let de = serde::de::value::MapDeserializer::<_, serde::de::value::Error>::new([("label", "Control")].into_iter());
        let parsed = GroupAllocationWeight::deserialize(de).unwrap();
        assert_eq!((parsed.label.as_str(), parsed.weight), ("Control", 1));

        let bad_cfgs = [
            rand_cfg(0, &[("A", 1)], AllocationScheme::CompleteBalanced, 1),
            rand_cfg(10, &[("A", 2), ("B", 1)], AllocationScheme::PermutedBlock { block_sizes: vec![4] }, 1),
            rand_cfg(10, &[("A", 0), ("B", 1)], AllocationScheme::CompleteBalanced, 1),
        ];
        for cfg in &bad_cfgs {
            assert!(matches!(randomize_subjects_to_groups(cfg), Err(TransformError::InvalidSpec { .. })));
        }
    }

    #[test]
    fn uniform_and_stratified_row_sampling_preserves_metadata_and_strata() {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 20).unwrap();
        (xy.x_title, xy.data_sets[0].title) = (String::from("Dose"), String::from("Response"));
        for r in 0..20 {
            xy.set_x_cell(r, Cell::number((r + 1) as f64)).unwrap();
            xy.row_titles[r] = format!("R{r}");
            xy.data_sets[0].cells[r] = th::nums(&[(r * 10) as f64, (r * 10 + 1) as f64]);
        }
        let mut xy_sheet = DataSheet::new("xy-pop", "XY Pop", TableArchetype::Xy(xy)).unwrap();
        xy_sheet.exclusion_notes.push(CellExclusionNote {
            coord: CellCoord::new(5, 0, 0),
            reason_tag: String::from("outlier"),
            note: String::from("bubble"),
            timestamp_utc: String::from("2026-11-14T00:00:00Z"),
        });

        let cfg = sample_cfg(555, 8, None, false);
        let idx1 = sample_row_indices(&xy_sheet, &cfg).unwrap();
        assert_eq!(idx1, sample_row_indices(&xy_sheet, &cfg).unwrap());
        assert_eq!((idx1.len(), idx1.iter().copied().collect::<BTreeSet<_>>().len()), (8, 8));

        let sampled_xy = random_sample_rows(&xy_sheet, &cfg).unwrap();
        let sxy = th::as_xy(&sampled_xy);
        assert_eq!((sxy.row_count(), sxy.y_subcolumn_mode), (8, SubcolumnMode::RawReplicates(2)));
        for (new_r, &orig_r) in idx1.iter().enumerate() {
            assert_eq!(sxy.x_value_at(new_r), Some((orig_r + 1) as f64));
            assert_eq!(sxy.row_titles[new_r], format!("R{orig_r}"));
            assert_eq!(sxy.data_sets[0].cells[new_r][1].active_number(), Some((orig_r * 10 + 1) as f64));
        }
        assert_eq!(sampled_xy.exclusion_notes.first().map(|n| n.coord.row), idx1.iter().position(|&r| r == 5));

        let strata = strata_cells(&[("North", 50), ("South", 30), ("West", 20)]);
        let bio: Vec<Cell> = (0..100).map(|r| Cell::number(r as f64)).collect();
        let mv_sheet =
            th::mv_sheet("mv-pop", &[("Cohort", Some(VariableRole::Categorical), strata), ("Biomarker", Some(VariableRole::Continuous), bio)]);
        let rs = TransformAnalysisSpec::RandomSample { seed: 1234, sample_size: 20, stratify_column: Some(0), proportional_allocation: true };
        let prop_spec = AnalysisSpec::new("an-sample-prop", "mv-pop", AnalysisKind::Transform(rs)).unwrap();
        let prop_res = execute_analysis_transform(&mv_sheet, &prop_spec, &TransformContext::default()).unwrap();
        assert_eq!(
            (prop_res.lookup_scalar("sample_size", None), prop_res.lookup_scalar("population_size", None), prop_res.lookup_scalar("seed", None)),
            (Some(20.0), Some(100.0), Some(1234.0))
        );
        assert_counts(&mv_counts(prop_res.analyzable_data.as_ref().unwrap(), 0), &[("North", 10), ("South", 6), ("West", 4)]);
        let eq_sheet = random_sample_rows(&mv_sheet, &sample_cfg(1234, 18, Some(0), false)).unwrap();
        assert_counts(&mv_counts(&eq_sheet, 0), &[("North", 6), ("South", 6), ("West", 6)]);
    }

    #[test]
    fn row_sampling_supports_remaining_archetypes_and_validates_inputs() {
        let mut ctg = ContingencyTable::new(2, 8).unwrap();
        for r in 0..8 {
            ctg.row_titles[r] = format!("Cat{r}");
            (ctg.data_sets[0].cells[r][0], ctg.data_sets[1].cells[r][0]) = (Cell::number((r + 1) as f64), Cell::number((r + 2) as f64));
        }
        let mut col_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 10).unwrap();
        for r in 0..10 {
            col_tbl.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        }
        let mut grp_tbl = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 12).unwrap();
        for r in 0..12 {
            grp_tbl.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        }
        let mut pow_tbl = PartsOfWholeTable::new(1, 9).unwrap();
        for r in 0..9 {
            pow_tbl.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        }
        let mut srv_tbl = SurvivalTable::new(2, 10).unwrap();
        for r in 0..10 {
            srv_tbl.times[r] = Cell::number((r + 1) as f64);
            srv_tbl.cohorts[0].cells[r][0] = Cell::number(1.0);
        }
        let mut nst_tbl = NestedTable::new(2, 3, 11).unwrap();
        for r in 0..11 {
            nst_tbl.groups[0].cells[r][0] = Cell::number((r + 1) as f64);
        }
        let col_sheet = DataSheet::new("col-pop", "Col", TableArchetype::Column(col_tbl)).unwrap();
        let sheets = [
            col_sheet.clone(),
            DataSheet::new("grp-pop", "Grp", TableArchetype::Grouped(grp_tbl)).unwrap(),
            DataSheet::new("ctg-pop", "Ctg", TableArchetype::Contingency(ctg)).unwrap(),
            DataSheet::new("pow-pop", "PoW", TableArchetype::PartsOfWhole(pow_tbl)).unwrap(),
            DataSheet::new("srv-pop", "Srv", TableArchetype::Survival(srv_tbl)).unwrap(),
            DataSheet::new("nst-pop", "Nst", TableArchetype::Nested(nst_tbl)).unwrap(),
        ];
        for (idx, sheet) in sheets.iter().enumerate() {
            assert_eq!(random_sample_rows(sheet, &sample_cfg((idx + 1) as u64, 4, None, false)).unwrap().archetype.row_count(), 4);
        }
        for bad in [sample_cfg(1, 11, None, false), sample_cfg(1, 0, None, false), sample_cfg(1, 4, Some(9), true)] {
            assert!(matches!(random_sample_rows(&col_sheet, &bad), Err(TransformError::InvalidSpec { .. })));
        }
    }

    #[test]
    fn proportional_apportionment_clamps_small_stratum_to_one_and_equal_handles_saturation() {
        let sheet = th::mv_sheet("stratum-edge", &[("Group", None, strata_cells(&[("Major", 90), ("Minor", 9), ("Tiny", 1)]))]);
        for (cfg, expected) in [
            (sample_cfg(11, 5, Some(0), true), [("Major", 3), ("Minor", 1), ("Tiny", 1)]),
            (sample_cfg(12, 15, Some(0), false), [("Tiny", 1), ("Minor", 7), ("Major", 7)]),
        ] {
            assert_counts(&mv_counts(&random_sample_rows(&sheet, &cfg).unwrap(), 0), &expected);
        }
    }

    #[test]
    fn continuous_simulated_distributions_match_moments_and_mv_mode() {
        use SimulatedDistribution as D;
        let cols = [
            ("Unif", D::Uniform { min: -2.0, max: 6.0 }),
            ("Gauss", D::Gaussian { mean: 10.0, sd: 2.5 }),
            ("LogN", D::LogNormal { mean_log: 0.5, sd_log: 0.4 }),
            ("Exp", D::Exponential { rate: 0.5 }),
        ];
        let cfg = sim_cfg(5_000, 2026, &cols, false);
        let sheet_a = simulate_distribution_columns(&cfg).unwrap();
        assert_eq!(sheet_a, simulate_distribution_columns(&cfg).unwrap());
        let col_tbl = th::as_col(&sheet_a);
        assert_eq!((col_tbl.data_sets.len(), col_tbl.row_count()), (4, 5_000));

        let (ln_m, ln_v) = ((0.58_f64).exp(), (0.16_f64.exp() - 1.0) * (1.16_f64).exp());
        for (col, [mean, mtol, var, vtol], ok) in [
            (0, [2.0, 0.16, 64.0 / 12.0, 0.35], (|x: f64| (-2.0..6.0).contains(&x)) as fn(f64) -> bool),
            (1, [10.0, 0.18, 6.25, 0.63], |_| true),
            (2, [ln_m, 0.06, ln_v, 0.10], |x| x > 0.0),
            (3, [2.0, 0.15, 4.0, 0.80], |x| x > 0.0),
        ] {
            let vals = col_tbl.active_column_values(col);
            assert!(vals.iter().all(|&x| ok(x)), "bounds col {col}");
            let m = SummaryMoments::from_slice(&vals).unwrap();
            th::assert_close(m.mean, mean, mtol);
            th::assert_close(m.sample_variance().unwrap(), var, vtol);
        }

        let mv =
            th::into_mv(simulate_distribution_columns(&DistributionSimulationConfig { use_multiple_variables: true, n_rows: 12, ..cfg }).unwrap());
        assert_eq!((mv.variables.len(), mv.row_count(), mv.variables[0].role), (4, 12, VariableRole::Continuous));
    }

    #[test]
    fn discrete_simulated_distributions_match_moments_and_bounds() {
        use SimulatedDistribution as D;
        let cols = [
            ("BinomSmall", D::Binomial { trials: 20, p: 0.3 }),
            ("BinomLarge", D::Binomial { trials: 500, p: 0.72 }),
            ("BinomGeo", D::Binomial { trials: 10_000, p: 0.0005 }),
            ("PoisSmall", D::Poisson { lambda: 4.5 }),
            ("PoisLarge", D::Poisson { lambda: 1_000.0 }),
            ("PoisZero", D::Poisson { lambda: 0.0 }),
            ("BinomZero", D::Binomial { trials: 50, p: 0.0 }),
            ("BinomOne", D::Binomial { trials: 50, p: 1.0 }),
        ];
        let col_tbl = th::into_col(simulate_distribution_columns(&sim_cfg(5_000, 271_828, &cols, false)).unwrap());
        for (col, max_b, mean, mtol, var, vtol) in [
            (0, Some(20.0), 6.0, 0.15, 4.2, 0.42),
            (1, Some(500.0), 360.0, 0.71, 100.8, 10.1),
            (2, Some(10_000.0), 5.0, 0.16, 4.9975, 0.55),
            (3, None, 4.5, 0.15, 4.5, 0.48),
            (4, None, 1000.0, 2.24, 1000.0, 100.0),
        ] {
            let vals = col_tbl.active_column_values(col);
            assert!(vals.iter().all(|&x| x >= 0.0 && max_b.is_none_or(|hi| x <= hi) && x.fract() == 0.0));
            let m = SummaryMoments::from_slice(&vals).unwrap();
            th::assert_close(m.mean, mean, mtol);
            th::assert_close(m.sample_variance().unwrap(), var, vtol);
        }
        for (col, exact) in [(5, 0.0), (6, 0.0), (7, 50.0)] {
            assert!(col_tbl.active_column_values(col).iter().all(|&x| x == exact));
        }
    }

    #[test]
    fn simulated_distribution_parameter_validation_errors() {
        use SimulatedDistribution as D;
        for dist in [
            D::Uniform { min: 5.0, max: 5.0 },
            D::Uniform { min: 6.0, max: 2.0 },
            D::Gaussian { mean: 0.0, sd: -1.0 },
            D::LogNormal { mean_log: 0.0, sd_log: -0.1 },
            D::Binomial { trials: 10, p: 1.2 },
            D::Binomial { trials: 10, p: -0.01 },
            D::Poisson { lambda: -0.5 },
            D::Exponential { rate: 0.0 },
            D::Exponential { rate: -2.0 },
        ] {
            assert!(matches!(simulate_distribution_columns(&sim_cfg(10, 1, &[("X", dist)], false)), Err(TransformError::InvalidSpec { .. })));
        }
    }

    #[test]
    fn aud04_14_random_sample_snapshots_calculated_mv_variables() {
        let mut mv = MultipleVariablesTable::new(2, 6).unwrap();
        (mv.variables[0].title, mv.variables[1].title) = (String::from("X"), String::from("Z"));
        mv.variables[0].cells = (1..=6).map(|r| Cell::number(r as f64)).collect();
        mv.variables[1].set_calculated_formula("=([X] - mean([X])) / sd([X])");
        crate::formula::evaluate_calculated_variables(&mut mv, None).unwrap();
        let orig_z: Vec<f64> = mv.variables[1].cells.iter().map(th::num).collect();
        let sheet = DataSheet::new("mv-samp", "MV Samp", TableArchetype::MultipleVariables(mv)).unwrap();

        let cfg = sample_cfg(42, 3, None, false);
        let idxs = sample_row_indices(&sheet, &cfg).unwrap();
        let mut out_mv = th::into_mv(random_sample_rows(&sheet, &cfg).unwrap());
        assert_eq!((out_mv.variables[1].source.clone(), out_mv.variables[1].role), (VariableSource::Entered, VariableRole::Continuous));
        assert!(crate::formula::evaluate_calculated_variables(&mut out_mv, None).unwrap().is_empty());
        for (new_r, &orig_r) in idxs.iter().enumerate() {
            th::assert_close(th::num(&out_mv.variables[1].cells[new_r]), orig_z[orig_r], 1e-12);
        }
    }

    #[test]
    fn aud04_24_try_from_subject_count_rejects_excess_rows_before_alloc() {
        let gs = weights(&[("A", 1), ("B", 1)]);
        let err = SubjectRandomizationConfig::try_from_subject_count("too", "Too", MAX_ROWS + 1, gs.clone(), AllocationScheme::CompleteBalanced, 1)
            .unwrap_err();
        assert!(matches!(err, TransformError::Doc(DocError::TooManyRows { .. })), "unexpected err: {err:?}");
        let ok = SubjectRandomizationConfig::try_from_subject_count("ok", "OK", 4, gs, AllocationScheme::CompleteBalanced, 7).unwrap();
        assert_eq!(ok.subject_ids, vec!["1", "2", "3", "4"]);
    }

    #[test]
    fn aud04_45_random_sample_validates_source_and_output_and_guards_generated_sequence() {
        let mut ragged_sheet =
            DataSheet::new("rag", "Ragged", TableArchetype::MultipleVariables(MultipleVariablesTable::new(2, 4).unwrap())).unwrap();
        if let TableArchetype::MultipleVariables(mv) = &mut ragged_sheet.archetype {
            mv.variables[1].cells.truncate(2);
        }
        let cfg = sample_cfg(1, 2, None, false);
        assert!(matches!(sample_row_indices(&ragged_sheet, &cfg), Err(TransformError::Doc(_))));
        assert!(matches!(random_sample_rows(&ragged_sheet, &cfg), Err(TransformError::Doc(_))));

        let mut mv = MultipleVariablesTable::new(1, 3).unwrap();
        mv.variables[0].cells = th::nums(&[1.0, 2.0, 3.0]);
        let long_sheet = DataSheet::new("samp-long", "S".repeat(MAX_TITLE_BYTES), TableArchetype::MultipleVariables(mv)).unwrap();
        let sampled = random_sample_rows(&long_sheet, &cfg).unwrap();
        assert!(sampled.validate().is_ok() && sampled.title.len() <= MAX_TITLE_BYTES);
        let bad_cfg = RowSampleConfig { output_id: Some(String::from("bad\0id")), ..cfg };
        assert!(matches!(random_sample_rows(&long_sheet, &bad_cfg), Err(TransformError::Doc(DocError::InvalidIdentifier { .. }))));

        let seq_xy = th::xy_gen_seq(0.0, 1.0, SequenceProgression::Arithmetic, SubcolumnMode::RawReplicates(300), 1, 100_000);
        let seq_sheet = DataSheet::new("seq-cap", "Seq Cap", TableArchetype::Xy(seq_xy)).unwrap();
        assert!(matches!(
            random_sample_rows(&seq_sheet, &sample_cfg(1, 100_000, None, false)),
            Err(TransformError::Doc(DocError::TooManyCells { .. }))
        ));
    }

    #[test]
    fn aud04_49_complete_balanced_unbiased_d1_marginal_counts_and_arrive_metadata() {
        // Durstenfeld (1964) over tied Hamilton remainders: N=5, [1,1] => Binomial(10_000, 0.5), z=6.0 bounds [4_700, 5_300].
        let gs = weights(&[("Control", 1), ("Drug", 1)]);
        let (mut arm0_surplus, mut total_arm0, mut total_arm1) = (0_usize, 0_usize, 0_usize);
        for seed in 1..=10_000_u64 {
            let cfg = SubjectRandomizationConfig::try_from_subject_count("u5", "U5", 5, gs.clone(), AllocationScheme::CompleteBalancedUnbiased, seed)
                .unwrap();
            let out = randomize_subjects_to_groups(&cfg).unwrap();
            let counts = mv_counts(&out.data_sheet, 4);
            let (c0, c1) = (counts.get("Control").copied().unwrap_or(0), counts.get("Drug").copied().unwrap_or(0));
            if seed == 1 {
                assert_eq!(out, randomize_subjects_to_groups(&cfg).unwrap());
                assert_arrive(
                    &out.arrive_constants,
                    &[
                        ("randomization.method", "complete_balanced_unbiased"),
                        ("randomization.block_sizes", "5"),
                        ("randomization.realized_counts", &format!("Control={c0}, Drug={c1}")),
                    ],
                );
            }
            assert!((c0 == 3 && c1 == 2) || (c0 == 2 && c1 == 3), "unexpected split ({c0}, {c1})");
            arm0_surplus += usize::from(c0 == 3);
            (total_arm0, total_arm1) = (total_arm0 + c0, total_arm1 + c1);
        }
        assert!((4_700..=5_300).contains(&arm0_surplus), "arm0 surplus {arm0_surplus} outside [4700, 5300]");
        assert_eq!(total_arm0 + total_arm1, 50_000);
        assert!((24_700..=25_300).contains(&total_arm0), "total arm0 {total_arm0} outside [24700, 25300]");

        for seed in 1..=10_u64 {
            let cfg =
                SubjectRandomizationConfig::try_from_subject_count("d5", "D5", 5, gs.clone(), AllocationScheme::CompleteBalanced, seed).unwrap();
            assert_counts(&mv_counts(&randomize_subjects_to_groups(&cfg).unwrap().data_sheet, 4), &[("Control", 3), ("Drug", 2)]);
        }
    }
}
