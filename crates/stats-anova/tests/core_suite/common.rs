//! Shared fixture builders, spec constructors, and result assertion helpers for
//! `curvebook-stats-anova` integration tests.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use curvebook_doc::{AnalysisKind, Cell, DataSheet, GroupedTable, ResultSheet, ResultTab, SheetId, SubcolumnMode, TableArchetype};
use curvebook_math::linalg::DenseMatrix;
use curvebook_stats_anova::{FactorialAnovaTerm, run_anova_analysis};
use curvebook_stats_core::StatsError;
use curvebook_stats_core::multiplicity::GroupComparisonInput;

pub use curvebook_testkit::assert_close;
pub use curvebook_testkit::stats_fixtures::*;

pub fn group_input(index: usize, label: &str, n: f64, mean: f64, sd: f64) -> GroupComparisonInput {
    GroupComparisonInput { index, label: label.to_owned(), n, mean, sd }
}

pub fn group_input_slice(index: usize, label: &str, data: &[f64]) -> GroupComparisonInput {
    let n = data.len() as f64;
    let mean = data.iter().sum::<f64>() / n;
    let var = data.iter().map(|&x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0);
    GroupComparisonInput { index, label: label.to_owned(), n, mean, sd: var.sqrt() }
}

pub fn run_kind(sheet: &DataSheet, kind: AnalysisKind) -> Result<ResultSheet, StatsError> {
    run_anova_analysis(sheet, &spec_for("res", sheet.id.as_str(), kind))
}

pub fn run_kind_sel(sheet: &DataSheet, kind: AnalysisKind, sel: Vec<usize>) -> Result<ResultSheet, StatsError> {
    run_anova_analysis(sheet, &spec_sel(sheet.id.as_str(), kind, sel))
}

pub fn run_kind_conf(sheet: &DataSheet, kind: AnalysisKind, pct: f64) -> Result<ResultSheet, StatsError> {
    run_anova_analysis(sheet, &spec_conf(sheet.id.as_str(), kind, pct))
}

pub fn run_kind_conf_stars(sheet: &DataSheet, kind: AnalysisKind, pct: f64) -> Result<ResultSheet, StatsError> {
    let mut spec = spec_conf(sheet.id.as_str(), kind, pct);
    spec.show_significance_stars = true;
    run_anova_analysis(sheet, &spec)
}

pub fn build_grouped_grid(id: &str, n_rows: usize, n_cols: usize, n_rep: usize) -> DataSheet {
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(n_rep), n_cols, n_rows).unwrap();
    for (c, ds) in g.data_sets.iter_mut().enumerate() {
        ds.title = format!("B{c}");
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + 3.0 * (r as f64) + 2.0 * (c as f64) + 0.4 * (s as f64) + 0.1 * ((r * c) as f64));
            }
        }
    }
    for (r, title) in g.row_titles.iter_mut().enumerate() {
        *title = format!("A{r}");
    }
    DataSheet::new(id, id, TableArchetype::Grouped(g)).unwrap()
}

pub fn cluster_g_matrix(cluster_ids: &[usize]) -> (DenseMatrix, usize) {
    let mut remap = BTreeMap::<usize, usize>::new();
    let mapped: Vec<usize> = cluster_ids
        .iter()
        .map(|&c| {
            let n = remap.len();
            *remap.entry(c).or_insert(n)
        })
        .collect();
    let ms = mapped.as_slice();
    let g: Vec<f64> = ms.iter().flat_map(|&ci| ms.iter().map(move |&cj| if ci == cj { 1.0 } else { 0.0 })).collect();
    (DenseMatrix::from_row_major(ms.len(), ms.len(), g).unwrap(), remap.len())
}

pub fn sum_contrast_two_way(a_ids: &[usize], b_ids: &[usize], a_lvls: usize, b_lvls: usize) -> DenseMatrix {
    let (da, db) = (a_lvls - 1, b_lvls - 1);
    let mut raw = Vec::with_capacity(a_ids.len() * (1 + da + db + da * db));
    for (&a, &b) in a_ids.iter().zip(b_ids) {
        let ca: Vec<f64> = (0..da)
            .map(|i| {
                if a == da {
                    -1.0
                } else if a == i {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        let cb: Vec<f64> = (0..db)
            .map(|i| {
                if b == db {
                    -1.0
                } else if b == i {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        raw.push(1.0);
        raw.extend_from_slice(&ca);
        raw.extend_from_slice(&cb);
        raw.extend(ca.iter().flat_map(|&va| cb.iter().map(move |&vb| va * vb)));
    }
    DenseMatrix::from_row_major(a_ids.len(), 1 + da + db + da * db, raw).unwrap()
}

pub fn grouped_from_opt_2x<const C: usize>(
    id: &str,
    row_f: &str,
    col_f: &str,
    row_lbls: &[&str],
    col_lbls: &[&str],
    grid: &[[[Option<f64>; C]; 2]],
) -> DataSheet {
    let mut entries = Vec::new();
    for (s, subj) in grid.iter().enumerate() {
        for (r, row) in subj.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if let Some(y) = *cell {
                    entries.push((s, c, r, y));
                }
            }
        }
    }
    grouped_sheet_entries(id, row_f, col_f, row_lbls, col_lbls, grid.len(), &entries)
}

pub fn build_3way_grouped(id: &str, n_rows: usize, n_subs: usize, entries: &[(usize, usize, usize, usize, f64)]) -> DataSheet {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(n_subs), 4, n_rows).unwrap();
    grp.row_factor_title = String::from("C");
    grp.column_factor_title = String::from("A_B");
    grp.three_way_grouping = Some(curvebook_doc::ThreeWayColumnGrouping {
        factor_1_name: String::from("A"),
        factor_1_levels: [String::from("A1"), String::from("A2")],
        factor_2_name: String::from("B"),
        factor_2_levels: [String::from("B1"), String::from("B2")],
    });
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        ds.title = format!("A{}B{}", (c / 2) + 1, (c % 2) + 1);
    }
    for &(s, l1, l2, r, y) in entries {
        let c = l1 * 2 + l2;
        grp.data_sets[c].cells[r][s] = Cell::number(y);
    }
    DataSheet::new(SheetId::new(id), "ThreeWayRM", TableArchetype::Grouped(grp)).unwrap()
}

pub fn build_3way_opt_grid(id: &str, grid: &[[[Option<f64>; 3]; 4]]) -> DataSheet {
    let mut entries = Vec::new();
    for (s, subj) in grid.iter().enumerate() {
        for (ab, row) in subj.iter().enumerate() {
            for (r, cell) in row.iter().enumerate() {
                if let Some(y) = *cell {
                    entries.push((s, ab / 2, ab % 2, r, y));
                }
            }
        }
    }
    build_3way_grouped(id, 3, grid.len(), &entries)
}

pub fn find_term<'a>(terms: &'a [FactorialAnovaTerm], name: &str) -> &'a FactorialAnovaTerm {
    let found = terms.iter().find(|t| t.name == name);
    assert!(found.is_some(), "missing term `{name}` in {terms:?}");
    found.unwrap()
}

pub fn extract_cov_grid(tab: &ResultTab) -> Vec<Vec<f64>> {
    tab.rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|c| {
                    assert!(matches!(c, curvebook_doc::ResultCell::Number { .. }), "expected numeric covariance/correlation cell, got {c:?}");
                    match c {
                        curvebook_doc::ResultCell::Number { value, .. } => *value,
                        _ => f64::NAN,
                    }
                })
                .collect()
        })
        .collect()
}

pub fn full_reml_loglik(sheet: &ResultSheet, n_minus_p: usize) -> f64 {
    scalar(sheet, "REML log-likelihood") - 0.5 * (n_minus_p as f64) * std::f64::consts::TAU.ln()
}

pub fn sum_contrast_one_way_matrix(tps: &[usize], t_levels: usize) -> DenseMatrix {
    let mut raw = Vec::with_capacity(tps.len() * t_levels);
    for &tp in tps {
        raw.push(1.0);
        for col in 0..(t_levels - 1) {
            if tp == t_levels - 1 {
                raw.push(-1.0);
            } else if tp == col {
                raw.push(1.0);
            } else {
                raw.push(0.0);
            }
        }
    }
    DenseMatrix::from_row_major(tps.len(), t_levels, raw).unwrap()
}

pub fn lcg_next_norm(state: &mut u64) -> f64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let u1 = ((*state >> 11) as f64 / (1u64 << 53) as f64).max(1e-12);
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let u2 = (*state >> 11) as f64 / (1u64 << 53) as f64;
    (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
}
