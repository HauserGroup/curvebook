//! Structural observations for `.pzfx` XML and `.prism` ZIP archives (zero content leakage).

mod archive;
mod pzfx;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::interop_corpus::merge_counts;

pub use archive::{ArchiveObservation, HighLowOffsetProbe, observe_archive_bytes};
pub(super) use archive::{ObservedArchiveCache, file_name_ci, observe_archive_bytes_with_cache};
#[cfg(test)]
pub(super) use archive::{parse_lazy_zip_cd, read_lazy_entry, split_csv_probe_fields};
#[cfg(test)]
pub(super) use pzfx::decode_cp1252_for_observation;
pub use pzfx::{PzfxObservation, observe_pzfx_bytes};

/// Aggregate numeric distribution percentiles (min, p50, p95, max).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SizeDistribution {
    pub count: usize,
    pub min: u64,
    pub p50: u64,
    pub p95: u64,
    pub max: u64,
    pub total: u64,
}

impl SizeDistribution {
    #[must_use]
    pub fn from_samples(samples: &mut [u64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        samples.sort_unstable();
        let n = samples.len();
        let p50_idx = (n - 1) / 2;
        let p95_idx = ((n - 1) * 95) / 100;
        let total = samples.iter().copied().fold(0u64, u64::saturating_add);
        Self {
            count: n,
            min: samples.first().copied().unwrap_or(0),
            p50: samples.get(p50_idx).copied().unwrap_or(0),
            p95: samples.get(p95_idx).copied().unwrap_or(0),
            max: samples.last().copied().unwrap_or(0),
            total,
        }
    }

    pub(super) fn to_json(&self) -> Value {
        json!({
            "count": self.count,
            "min": self.min,
            "p50": self.p50,
            "p95": self.p95,
            "max": self.max,
            "total": self.total,
        })
    }
}

/// Structural CV 2-subcolumn diagnostic summary computed purely from aggregate statistics (never
/// stores raw cell values).
#[derive(Debug, Clone, Default)]
pub struct CvDiagnosticStats {
    pub cv_tables: usize,
    pub cv_y_columns: usize,
    pub declared_subcolumns_hist: BTreeMap<String, usize>,
    pub actual_subcolumns_hist: BTreeMap<usize, usize>,
    pub table_type_hist: BTreeMap<String, usize>,
    pub ev_format_hist: BTreeMap<String, usize>,
    pub numeric_pairs: usize,
    pub s1_gt_abs_s0_count: usize,
    pub s1_le_100_when_abs_s0_lt_0_1: usize,
    pub s1_gt_100_when_abs_s0_gt_1000: usize,
    pub s1_values_in_0_to_100: usize,
    pub log10_abs_s0_sum: f64,
    pub log10_s1_sum: f64,
    pub log10_s0_sq_sum: f64,
    pub log10_s1_sq_sum: f64,
    pub log10_cross_sum: f64,
    pub log10_pairs: usize,
    pub ratios_s1_over_abs_s0: Vec<f64>,
    pub abs_s0_samples: Vec<f64>,
    pub s1_samples: Vec<f64>,
}

impl CvDiagnosticStats {
    fn record_pair(&mut self, s0: f64, s1: f64) {
        if !s0.is_finite() || !s1.is_finite() {
            return;
        }
        self.numeric_pairs += 1;
        let a0 = s0.abs();
        self.abs_s0_samples.push(a0);
        self.s1_samples.push(s1);
        if s1 > a0 {
            self.s1_gt_abs_s0_count += 1;
        }
        if (0.0..=100.0).contains(&s1) {
            self.s1_values_in_0_to_100 += 1;
        }
        if a0 > 0.0 && a0 < 0.1 && s1 > 0.0 && s1 <= 100.0 {
            self.s1_le_100_when_abs_s0_lt_0_1 += 1;
        }
        if a0 > 1000.0 && s1 > 100.0 {
            self.s1_gt_100_when_abs_s0_gt_1000 += 1;
        }
        if a0 > 0.0 {
            self.ratios_s1_over_abs_s0.push(s1 / a0);
            if s1 > 0.0 {
                let lx = a0.log10();
                let ly = s1.log10();
                self.log10_abs_s0_sum += lx;
                self.log10_s1_sum += ly;
                self.log10_s0_sq_sum += lx * lx;
                self.log10_s1_sq_sum += ly * ly;
                self.log10_cross_sum += lx * ly;
                self.log10_pairs += 1;
            }
        }
    }

    pub(super) fn merge(&mut self, other: &Self) {
        self.cv_tables += other.cv_tables;
        self.cv_y_columns += other.cv_y_columns;
        merge_counts(&mut self.declared_subcolumns_hist, &other.declared_subcolumns_hist);
        merge_counts(&mut self.actual_subcolumns_hist, &other.actual_subcolumns_hist);
        merge_counts(&mut self.table_type_hist, &other.table_type_hist);
        merge_counts(&mut self.ev_format_hist, &other.ev_format_hist);
        self.numeric_pairs += other.numeric_pairs;
        self.s1_gt_abs_s0_count += other.s1_gt_abs_s0_count;
        self.s1_le_100_when_abs_s0_lt_0_1 += other.s1_le_100_when_abs_s0_lt_0_1;
        self.s1_gt_100_when_abs_s0_gt_1000 += other.s1_gt_100_when_abs_s0_gt_1000;
        self.s1_values_in_0_to_100 += other.s1_values_in_0_to_100;
        self.log10_abs_s0_sum += other.log10_abs_s0_sum;
        self.log10_s1_sum += other.log10_s1_sum;
        self.log10_s0_sq_sum += other.log10_s0_sq_sum;
        self.log10_s1_sq_sum += other.log10_s1_sq_sum;
        self.log10_cross_sum += other.log10_cross_sum;
        self.log10_pairs += other.log10_pairs;
        self.ratios_s1_over_abs_s0.extend_from_slice(&other.ratios_s1_over_abs_s0);
        self.abs_s0_samples.extend_from_slice(&other.abs_s0_samples);
        self.s1_samples.extend_from_slice(&other.s1_samples);
    }

    pub(super) fn log_log_slope_and_r(&self) -> (Option<f64>, Option<f64>) {
        if self.log10_pairs < 3 {
            return (None, None);
        }
        let n = self.log10_pairs as f64;
        let sxx = self.log10_s0_sq_sum - (self.log10_abs_s0_sum * self.log10_abs_s0_sum) / n;
        let syy = self.log10_s1_sq_sum - (self.log10_s1_sum * self.log10_s1_sum) / n;
        let sxy = self.log10_cross_sum - (self.log10_abs_s0_sum * self.log10_s1_sum) / n;
        let slope = if sxx > 1e-12 { Some(sxy / sxx) } else { None };
        let r = if sxx > 1e-12 && syy > 1e-12 { Some(sxy / (sxx * syy).sqrt()) } else { None };
        (slope, r)
    }

    pub(super) fn to_json(&self) -> Value {
        let (slope, corr) = self.log_log_slope_and_r();
        json!({
            "cv_tables": self.cv_tables,
            "cv_y_columns": self.cv_y_columns,
            "declared_subcolumns": self.declared_subcolumns_hist,
            "actual_subcolumns": self.actual_subcolumns_hist,
            "table_types": self.table_type_hist,
            "ev_formats": self.ev_format_hist,
            "numeric_pairs": self.numeric_pairs,
            "s1_gt_abs_s0_count": self.s1_gt_abs_s0_count,
            "s1_in_0_100_count": self.s1_values_in_0_to_100,
            "s1_le_100_when_abs_s0_lt_0_1": self.s1_le_100_when_abs_s0_lt_0_1,
            "s1_gt_100_when_abs_s0_gt_1000": self.s1_gt_100_when_abs_s0_gt_1000,
            "abs_s0_quantiles": f64_quantiles_json(&self.abs_s0_samples),
            "s1_quantiles": f64_quantiles_json(&self.s1_samples),
            "ratio_s1_over_abs_s0_quantiles": f64_quantiles_json(&self.ratios_s1_over_abs_s0),
            "log10_slope_s1_vs_abs_s0": slope,
            "log10_pearson_r": corr,
        })
    }
}

fn f64_quantiles_json(values: &[f64]) -> Value {
    if values.is_empty() {
        return json!(null);
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return json!(null);
    }
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let at = |pct: usize| sorted.get(((n - 1) * pct) / 100).copied().unwrap_or(0.0);
    json!({
        "min": at(0),
        "p25": at(25),
        "p50": at(50),
        "p75": at(75),
        "max": at(100),
    })
}
