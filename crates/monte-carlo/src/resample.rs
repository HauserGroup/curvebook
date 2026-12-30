//! Deterministic bootstrap and multinomial resampling kernels for Monte Carlo simulation.
//!
//! # References
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Monographs on
//!   Statistics and Applied Probability, 57. Chapman & Hall/CRC.
//!   <https://doi.org/10.1201/9780429246593>
//! - Kachitvichyanukul, V., & Schmeiser, B. W. (1988). Binomial random variate generation.
//!   *Communications of the ACM*, 31(2), 216–222. <https://doi.org/10.1145/42372.42381>
//! - Neumaier, A. (1974). Rundungsfehleranalyse einiger Verfahren zur Summation endlicher Summen.
//!   *Zeitschrift für Angewandte Mathematik und Mechanik*, 54(1), 39–51.
//!   <https://doi.org/10.1002/zamm.19740540106>

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    Cell, DataSetColumn, DataSheet, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, RepeatedMeasuresDesign, TableArchetype, VariableRole,
};
use curvebook_math::{DeterministicRng, SafeClamp};

use super::{BootstrapDesignContext, MonteCarloExecError, check_cancelled};

pub(super) fn validate_bootstrap_source_table(template: &DataSheet) -> Result<(), MonteCarloExecError> {
    match &template.archetype {
        TableArchetype::PartsOfWhole(pow) => {
            for col in &pow.data_sets {
                validate_multinomial_cols(std::slice::from_ref(col), "Parts-of-whole")?;
            }
            Ok(())
        }
        TableArchetype::Contingency(cont) => validate_multinomial_cols(&cont.data_sets, "Contingency"),
        TableArchetype::Xy(_)
        | TableArchetype::Column(_)
        | TableArchetype::Grouped(_)
        | TableArchetype::Survival(_)
        | TableArchetype::MultipleVariables(_)
        | TableArchetype::Nested(_) => Ok(()),
    }
}

fn validate_multinomial_cols(cols: &[DataSetColumn], table_label: &str) -> Result<(), MonteCarloExecError> {
    for col in cols {
        for row in &col.cells {
            if let Some(v) = row.first().and_then(Cell::active_number) {
                if !v.is_finite() || v < 0.0 {
                    return Err(MonteCarloExecError::Domain(format!("{table_label} bootstrap requires non-negative integer counts (found {v})")));
                }
                if v.fract() != 0.0 {
                    return Err(MonteCarloExecError::Domain(format!(
                        "{table_label} bootstrap requires non-negative integer counts (found non-integer value {v}); fractions or percentages cannot be resampled as multinomial counts"
                    )));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn bootstrap_resample_datasheet(
    template: &DataSheet,
    design: BootstrapDesignContext,
    seed: u64,
    cancelled: Option<&AtomicBool>,
) -> Result<DataSheet, MonteCarloExecError> {
    check_cancelled(cancelled)?;
    let mut rng = DeterministicRng::from_seed(seed);
    let mut out = template.clone();
    match &mut out.archetype {
        TableArchetype::Xy(xy) => resample_xy_table(&mut rng, xy).map_err(MonteCarloExecError::Domain)?,
        TableArchetype::Column(col) => {
            if design.column_paired {
                resample_column_paired(&mut rng, col).map_err(MonteCarloExecError::Domain)?;
            } else {
                resample_column_table(&mut rng, col);
            }
        }
        TableArchetype::Grouped(grp) => resample_grouped_table(&mut rng, grp, design.grouped_rm),
        TableArchetype::PartsOfWhole(pow) => resample_parts_of_whole_table(&mut rng, pow, cancelled)?,
        TableArchetype::Contingency(cont) => resample_contingency_table(&mut rng, cont, cancelled)?,
        TableArchetype::Survival(surv) => resample_survival_table(&mut rng, surv).map_err(MonteCarloExecError::Domain)?,
        TableArchetype::MultipleVariables(mv) => resample_mv_table(&mut rng, mv).map_err(MonteCarloExecError::Domain)?,
        TableArchetype::Nested(nt) => resample_nested_table(&mut rng, nt),
    }
    Ok(out)
}

fn resample_xy_table(rng: &mut DeterministicRng, xy: &mut curvebook_doc::XyTable) -> Result<(), String> {
    let n = xy.row_count();
    if n == 0 {
        return Err(String::from("cannot bootstrap empty XY table"));
    }
    let is_generated = matches!(xy.x_mode, curvebook_doc::XColumnMode::GeneratedSequence { .. });
    let orig_x: curvebook_doc::SharedVec<Vec<Cell>> = if is_generated {
        let mat: curvebook_doc::SharedVec<Vec<Cell>> = (0..n).map(|r| vec![xy.materialized_x_cell_at(r)]).collect();
        xy.x_cells = mat.clone();
        xy.x_mode = curvebook_doc::XColumnMode::Numbers { subcolumn_mode: curvebook_doc::SubcolumnMode::Single };
        mat
    } else {
        xy.x_cells.clone()
    };
    let has_y = |r: usize| xy.data_sets.iter().any(|ds_col| ds_col.cells.get(r).is_some_and(|row| row.iter().any(|c| !c.excluded && !c.is_empty())));
    let has_x = |r: usize| orig_x.get(r).is_some_and(|row| row.iter().any(|c| !c.excluded && !c.is_empty()));
    let mut active_rows: Vec<usize> =
        if is_generated { (0..n).filter(|&r| has_y(r)).collect() } else { (0..n).filter(|&r| has_x(r) && has_y(r)).collect() };
    if active_rows.is_empty() && !is_generated {
        active_rows = (0..n).filter(|&r| has_y(r)).collect();
    }
    if active_rows.is_empty() {
        return Err(String::from("cannot bootstrap empty XY table"));
    }
    let orig_titles = xy.row_titles.clone();
    let orig_sets: Vec<_> = xy.data_sets.iter().map(|c| c.cells.clone()).collect();
    for (dst_r, src_r) in sample_bootstrap_pairs(rng, &active_rows) {
        if let (Some(dst), Some(src)) = (xy.x_cells.get_mut(dst_r), orig_x.get(src_r)) {
            *dst = src.clone();
        }
        if let (Some(dst), Some(src)) = (xy.row_titles.get_mut(dst_r), orig_titles.get(src_r)) {
            *dst = src.clone();
        }
        for (c_idx, ds_col) in xy.data_sets.iter_mut().enumerate() {
            if let (Some(dst), Some(src)) = (ds_col.cells.get_mut(dst_r), orig_sets.get(c_idx).and_then(|rows| rows.get(src_r))) {
                *dst = src.clone();
            }
        }
    }
    Ok(())
}

fn resample_column_paired(rng: &mut DeterministicRng, col: &mut curvebook_doc::ColumnTable) -> Result<(), String> {
    let n_rows = col.row_count();
    let active_rows: Vec<usize> = (0..n_rows)
        .filter(|&r| col.data_sets.iter().any(|ds_col| ds_col.cells.get(r).and_then(|row| row.first()).is_some_and(|c| !c.excluded && !c.is_empty())))
        .collect();
    if active_rows.is_empty() {
        return Err(String::from("cannot bootstrap empty paired Column table"));
    }
    let orig_titles = col.row_titles.clone();
    let orig_cols: Vec<_> = col.data_sets.iter().map(|c| c.cells.clone()).collect();
    for (dst_r, src_r) in sample_bootstrap_pairs(rng, &active_rows) {
        if let (Some(dst), Some(src)) = (col.row_titles.get_mut(dst_r), orig_titles.get(src_r)) {
            *dst = src.clone();
        }
        for (c_idx, ds_col) in col.data_sets.iter_mut().enumerate() {
            if let (Some(dst), Some(src)) = (ds_col.cells.get_mut(dst_r), orig_cols.get(c_idx).and_then(|rows| rows.get(src_r))) {
                *dst = src.clone();
            }
        }
    }
    Ok(())
}
fn resample_column_table(rng: &mut DeterministicRng, col: &mut curvebook_doc::ColumnTable) {
    for ds_col in &mut col.data_sets {
        let active_vals: Vec<Cell> = ds_col.cells.iter().filter_map(|r| r.first()).filter(|c| !c.excluded && !c.is_empty()).cloned().collect();
        if active_vals.is_empty() {
            continue;
        }
        let picks = sample_bootstrap_indices(rng, active_vals.len());
        let mut active_slot = 0_usize;
        for row in &mut ds_col.cells {
            if let Some(cell) = row.first_mut()
                && !cell.excluded
                && !cell.is_empty()
            {
                if let Some(&src_i) = picks.get(active_slot)
                    && let Some(sampled) = active_vals.get(src_i)
                {
                    *cell = sampled.clone();
                }
                active_slot = active_slot.saturating_add(1);
            }
        }
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_possible_wrap)]
pub(super) fn sample_binomial(rng: &mut DeterministicRng, n: u64, p_in: f64) -> u64 {
    if n == 0 || !p_in.is_finite() || p_in <= 0.0 {
        return 0;
    }
    if p_in >= 1.0 {
        return n;
    }
    if p_in > 0.5 {
        return n.saturating_sub(sample_binomial(rng, n, 1.0 - p_in));
    }
    let p = p_in;
    let nf = n as f64;
    let np = nf * p;
    if np < 30.0 {
        let q = 1.0 - p;
        let s = p / q;
        let a = (nf + 1.0) * s;
        let mut r = (nf * (-p).ln_1p()).exp();
        let mut u = rng.next_f64();
        let mut x = 0_u64;
        while u > r && x < n && r > 0.0 {
            u -= r;
            x += 1;
            r *= a / (x as f64) - s;
        }
        return x;
    }
    // Exact BTPE algorithm (Kachitvichyanukul & Schmeiser 1988) in O(1) expected time.
    let q = 1.0 - p;
    let r_ratio = p / q;
    let ln_r = r_ratio.ln();
    let fm = np + p;
    let m = fm.floor() as i128;
    let mf = m as f64;
    let p1 = (2.195 * (np * q).sqrt() - 4.6 * q).floor() + 0.5;
    let xm = mf + 0.5;
    let xl = xm - p1;
    let xr = xm + p1;
    let c = 0.134 + 20.5 / (15.3 + mf);
    let a = (fm - xl) / (fm - xl * p);
    let laml = a * (1.0 + a * 0.5);
    let a2 = (xr - fm) / (xr * q);
    let lamr = a2 * (1.0 + a2 * 0.5);
    let p2 = p1 * (1.0 + 2.0 * c);
    let p3 = p2 + c / laml;
    let p4 = p3 + c / lamr;
    let log_m = curvebook_math::special::ln_gamma(mf + 1.0).unwrap_or(0.0)
        + curvebook_math::special::ln_gamma((i128::from(n) - m) as f64 + 1.0).unwrap_or(0.0);

    for _ in 0..10_000 {
        let u = rng.next_f64() * p4;
        let mut v = rng.next_f64();
        let y: i128;
        if u <= p1 {
            y = (xm - p1 * v + u).floor() as i128;
            if y >= 0 && y <= i128::from(n) {
                return y as u64;
            }
            continue;
        } else if u <= p2 {
            let x = xl + (u - p1) / c;
            v = v * c + 1.0 - (xm - x).abs() / p1;
            if v > 1.0 || v <= 0.0 {
                continue;
            }
            y = x.floor() as i128;
        } else if u <= p3 {
            let x = xl + v.max(1e-18).ln() / laml;
            if x < 0.0 {
                continue;
            }
            y = x.floor() as i128;
            v *= (u - p2) * laml;
        } else {
            let x = xr - v.max(1e-18).ln() / lamr;
            if !x.is_finite() {
                continue;
            }
            y = x.floor() as i128;
            v *= (u - p3) * lamr;
        }
        if y < 0 || y > i128::from(n) {
            continue;
        }
        let yu = y as u64;
        let log_y = curvebook_math::special::ln_gamma(yu as f64 + 1.0).unwrap_or(0.0)
            + curvebook_math::special::ln_gamma((n - yu) as f64 + 1.0).unwrap_or(0.0);
        let log_accept = log_m - log_y + ((y - m) as f64) * ln_r;
        if v.max(1e-300).ln() <= log_accept {
            return yu;
        }
    }
    (np + (np * q).sqrt() * rng.standard_normal()).round().clamp_or_lo(0.0, nf) as u64
}

fn resample_multinomial_cols(
    rng: &mut DeterministicRng,
    cols: &mut [DataSetColumn],
    table_label: &str,
    cancelled: Option<&AtomicBool>,
) -> Result<(), MonteCarloExecError> {
    validate_multinomial_cols(cols, table_label)?;
    // O(k) multinomial count resampling via sequential binomial conditional draws.
    let mut coords: Vec<(usize, usize)> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    let mut total_n = 0_u64;
    for (c_idx, col) in cols.iter().enumerate() {
        for (r_idx, row) in col.cells.iter().enumerate() {
            if let Some(v) = row.first().and_then(Cell::active_number)
                && v >= 0.0
            {
                coords.push((c_idx, r_idx));
                weights.push(v);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    total_n = total_n.saturating_add(v.round() as u64);
                }
            }
        }
    }
    let max_w = weights.iter().copied().fold(0.0_f64, f64::max);
    if !max_w.is_finite() || max_w <= 0.0 || total_n == 0 || coords.is_empty() {
        return Ok(());
    }
    let norm_w: Vec<f64> = weights.iter().map(|&w| w / max_w).collect();
    let mut suffix_w = vec![0.0_f64; norm_w.len()];
    let mut acc = curvebook_math::sum::NeumaierSum::new();
    for idx in (0..norm_w.len()).rev() {
        if let Some(&w) = norm_w.get(idx) {
            acc.add(w);
            if let Some(slot) = suffix_w.get_mut(idx) {
                *slot = acc.total();
            }
        }
    }
    let mut counts = vec![0_u64; coords.len()];
    let mut remaining_n = total_n;
    for (idx, (&w, &rem_w)) in norm_w.iter().zip(suffix_w.iter()).enumerate() {
        check_cancelled(cancelled)?;
        if remaining_n == 0 || rem_w <= 0.0 {
            break;
        }
        if idx + 1 == norm_w.len() {
            if let Some(slot) = counts.get_mut(idx) {
                *slot = remaining_n;
            }
            break;
        }
        let p = (w / rem_w).clamp_or_lo(0.0, 1.0);
        let drawn = sample_binomial(rng, remaining_n, p);
        if let Some(slot) = counts.get_mut(idx) {
            *slot = drawn;
        }
        remaining_n = remaining_n.saturating_sub(drawn);
    }
    for (&(c_idx, r_idx), &cnt) in coords.iter().zip(&counts) {
        if let Some(cell) = cols.get_mut(c_idx).and_then(|c| c.cells.get_mut(r_idx)).and_then(|r| r.first_mut()) {
            #[allow(clippy::cast_precision_loss)]
            {
                *cell = Cell::number(cnt as f64);
            }
        }
    }
    Ok(())
}

fn resample_contingency_table(
    rng: &mut DeterministicRng,
    cont: &mut curvebook_doc::ContingencyTable,
    cancelled: Option<&AtomicBool>,
) -> Result<(), MonteCarloExecError> {
    resample_multinomial_cols(rng, &mut cont.data_sets, "Contingency", cancelled)
}

fn resample_parts_of_whole_table(
    rng: &mut DeterministicRng,
    pow: &mut curvebook_doc::PartsOfWholeTable,
    cancelled: Option<&AtomicBool>,
) -> Result<(), MonteCarloExecError> {
    for col in &mut pow.data_sets {
        resample_multinomial_cols(rng, std::slice::from_mut(col), "Parts-of-whole", cancelled)?;
    }
    Ok(())
}

fn resample_survival_table(rng: &mut DeterministicRng, surv: &mut curvebook_doc::SurvivalTable) -> Result<(), String> {
    let n = surv.times.len();
    if n == 0 {
        return Err(String::from("cannot bootstrap empty Survival table"));
    }
    let has_time = |r: usize| surv.times.get(r).is_some_and(|c| !c.excluded && !c.is_empty());
    let has_cohort =
        |r: usize| surv.cohorts.iter().any(|cohort| cohort.cells.get(r).is_some_and(|row| row.iter().any(|c| !c.excluded && !c.is_empty())));
    let mut active_rows: Vec<usize> = (0..n).filter(|&r| has_time(r) && has_cohort(r)).collect();
    if active_rows.is_empty() {
        active_rows = (0..n).filter(|&r| has_time(r)).collect();
    }
    if active_rows.is_empty() {
        return Err(String::from("cannot bootstrap empty Survival table"));
    }
    let orig_times = surv.times.clone();
    let orig_cohorts: Vec<_> = surv.cohorts.iter().map(|c| c.cells.clone()).collect();
    for (dst_r, src_r) in sample_bootstrap_pairs(rng, &active_rows) {
        if let (Some(dst), Some(src)) = (surv.times.get_mut(dst_r), orig_times.get(src_r)) {
            *dst = src.clone();
        }
        for (c_idx, cohort) in surv.cohorts.iter_mut().enumerate() {
            if let (Some(dst), Some(src)) = (cohort.cells.get_mut(dst_r), orig_cohorts.get(c_idx).and_then(|rows| rows.get(src_r))) {
                *dst = src.clone();
            }
        }
    }
    Ok(())
}

/// Pin row-order- and frequency-dependent categorical level orderings on a
/// [`MultipleVariablesTable`] to their baseline explicit level sequence so bootstrap row draws
/// never reorder group indices (`F3`).
pub(super) fn pin_mv_categorical_level_orders(mv: &mut MultipleVariablesTable) {
    for var in &mut mv.variables {
        if var.role == VariableRole::Categorical
            && matches!(var.level_order.order, LevelOrderKind::EntryOrder | LevelOrderKind::FrequencyDescending | LevelOrderKind::FrequencyAscending)
        {
            let levels: Vec<String> = var.ordered_levels().into_iter().map(|s| s.level).collect();
            if !levels.is_empty() {
                var.level_order = LevelOrderSpec { order: LevelOrderKind::Explicit(levels), reversed: false };
            }
        }
    }
}

fn resample_mv_table(rng: &mut DeterministicRng, mv: &mut MultipleVariablesTable) -> Result<(), String> {
    pin_mv_categorical_level_orders(mv);
    let n = mv.row_count();
    if n == 0 {
        return Err(String::from("cannot bootstrap empty MultipleVariables table"));
    }
    let active_rows: Vec<usize> =
        (0..n).filter(|&r| mv.variables.iter().any(|v| v.cells.get(r).is_some_and(|c| !c.excluded && !c.is_empty()))).collect();
    if active_rows.is_empty() {
        return Err(String::from("cannot bootstrap empty MultipleVariables table"));
    }
    let orig_titles = mv.row_titles.clone();
    let orig_vars: Vec<_> = mv.variables.iter().map(|v| v.cells.clone()).collect();
    for (dst_r, src_r) in sample_bootstrap_pairs(rng, &active_rows) {
        if let (Some(dst), Some(src)) = (mv.row_titles.get_mut(dst_r), orig_titles.get(src_r)) {
            *dst = src.clone();
        }
        for (v_idx, var) in mv.variables.iter_mut().enumerate() {
            if let (Some(dst), Some(src)) = (var.cells.get_mut(dst_r), orig_vars.get(v_idx).and_then(|rows| rows.get(src_r))) {
                *dst = src.clone();
            }
        }
    }
    Ok(())
}

fn resample_nested_table(rng: &mut DeterministicRng, nt: &mut curvebook_doc::NestedTable) {
    // Two-stage hierarchical bootstrap: resample biological units (subcolumns) within each group
    // first, then resample technical replicates within each drawn unit.
    for grp in &mut nt.groups {
        let n_rows = grp.cells.len();
        let n_units = grp.biological_unit_count();
        if n_rows == 0 || n_units == 0 {
            continue;
        }
        let active_units: Vec<usize> =
            (0..n_units).filter(|&u| grp.cells.iter().any(|row| row.get(u).is_some_and(|c| !c.excluded && !c.is_empty()))).collect();
        if active_units.is_empty() {
            continue;
        }
        let orig = grp.cells.clone();
        for (dst_u, src_u) in sample_bootstrap_pairs(rng, &active_units) {
            let mut active_rows = Vec::new();
            for (r, row) in grp.cells.iter_mut().enumerate() {
                if let (Some(dst), Some(src)) = (row.get_mut(dst_u), orig.get(r).and_then(|orow| orow.get(src_u))) {
                    *dst = src.clone();
                    if !dst.excluded && !dst.is_empty() {
                        active_rows.push(r);
                    }
                }
            }
            if active_rows.len() <= 1 {
                continue;
            }
            let drawn_reps: Vec<Cell> = active_rows.iter().filter_map(|&r| grp.cells.get(r).and_then(|row| row.get(dst_u)).cloned()).collect();
            let rep_picks = sample_bootstrap_indices(rng, drawn_reps.len());
            for (&r, &rep_pick) in active_rows.iter().zip(rep_picks.iter()) {
                if let (Some(dst), Some(src)) = (grp.cells.get_mut(r).and_then(|row| row.get_mut(dst_u)), drawn_reps.get(rep_pick)) {
                    *dst = src.clone();
                }
            }
        }
    }
}

fn resample_grouped_table(rng: &mut DeterministicRng, grp: &mut curvebook_doc::GroupedTable, rm: RepeatedMeasuresDesign) {
    match rm {
        RepeatedMeasuresDesign::None => {
            for ds_col in &mut grp.data_sets {
                for row_cells in &mut ds_col.cells {
                    let active_slots: Vec<usize> =
                        row_cells.iter().enumerate().filter_map(|(s, c)| (!c.excluded && !c.is_empty()).then_some(s)).collect();
                    if active_slots.len() <= 1 {
                        continue;
                    }
                    let orig: Vec<Cell> = active_slots.iter().filter_map(|&s| row_cells.get(s).cloned()).collect();
                    let picks = sample_bootstrap_indices(rng, orig.len());
                    for (&dst_s, &pick) in active_slots.iter().zip(picks.iter()) {
                        if let (Some(dst), Some(src)) = (row_cells.get_mut(dst_s), orig.get(pick)) {
                            *dst = src.clone();
                        }
                    }
                }
            }
        }
        RepeatedMeasuresDesign::RowFactorMatched => {
            for ds_col in &mut grp.data_sets {
                let n_sub = ds_col.subcolumn_count();
                let active_subs: Vec<usize> =
                    (0..n_sub).filter(|&s| ds_col.cells.iter().any(|row| row.get(s).is_some_and(|c| !c.excluded && !c.is_empty()))).collect();
                if active_subs.len() <= 1 {
                    continue;
                }
                let orig = ds_col.cells.clone();
                for (dst_s, src_s) in sample_bootstrap_pairs(rng, &active_subs) {
                    for (r, row) in ds_col.cells.iter_mut().enumerate() {
                        if let (Some(dst), Some(src)) = (row.get_mut(dst_s), orig.get(r).and_then(|orow| orow.get(src_s))) {
                            *dst = src.clone();
                        }
                    }
                }
            }
        }
        RepeatedMeasuresDesign::ColumnFactorMatched => {
            let n_rows = grp.row_count();
            let max_sub = grp.data_sets.iter().map(DataSetColumn::subcolumn_count).max().unwrap_or(0);
            for r in 0..n_rows {
                let active_subs: Vec<usize> = (0..max_sub)
                    .filter(|&s| {
                        grp.data_sets.iter().any(|col| col.cells.get(r).and_then(|row| row.get(s)).is_some_and(|c| !c.excluded && !c.is_empty()))
                    })
                    .collect();
                if active_subs.len() <= 1 {
                    continue;
                }
                let orig_row: Vec<Vec<Cell>> = grp.data_sets.iter().map(|c| c.cells.get(r).cloned().unwrap_or_default()).collect();
                for (dst_s, src_s) in sample_bootstrap_pairs(rng, &active_subs) {
                    for (c_idx, col) in grp.data_sets.iter_mut().enumerate() {
                        if let (Some(dst), Some(src)) =
                            (col.cells.get_mut(r).and_then(|row| row.get_mut(dst_s)), orig_row.get(c_idx).and_then(|row| row.get(src_s)))
                        {
                            *dst = src.clone();
                        }
                    }
                }
            }
        }
        RepeatedMeasuresDesign::BothFactorsMatched => {
            let max_sub = grp.data_sets.iter().map(DataSetColumn::subcolumn_count).max().unwrap_or(0);
            let active_subs: Vec<usize> = (0..max_sub)
                .filter(|&s| grp.data_sets.iter().any(|col| col.cells.iter().any(|row| row.get(s).is_some_and(|c| !c.excluded && !c.is_empty()))))
                .collect();
            if active_subs.len() <= 1 {
                return;
            }
            let orig_cols: Vec<_> = grp.data_sets.iter().map(|c| c.cells.clone()).collect();
            for (dst_s, src_s) in sample_bootstrap_pairs(rng, &active_subs) {
                for (c_idx, col) in grp.data_sets.iter_mut().enumerate() {
                    for (r, row) in col.cells.iter_mut().enumerate() {
                        if let (Some(dst), Some(src)) =
                            (row.get_mut(dst_s), orig_cols.get(c_idx).and_then(|rows| rows.get(r)).and_then(|orow| orow.get(src_s)))
                        {
                            *dst = src.clone();
                        }
                    }
                }
            }
        }
    }
}

fn sample_bootstrap_pairs(rng: &mut DeterministicRng, active: &[usize]) -> Vec<(usize, usize)> {
    sample_bootstrap_indices(rng, active.len())
        .into_iter()
        .enumerate()
        .filter_map(|(slot, pick)| Some((*active.get(slot)?, *active.get(pick)?)))
        .collect()
}

fn sample_bootstrap_indices(rng: &mut DeterministicRng, n: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        #[allow(clippy::cast_possible_truncation)]
        let idx = (rng.next_u64() % (n as u64)) as usize;
        out.push(idx);
    }
    out
}
