#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

mod auc;
mod auc_published_oracles;
mod d1_core_gap_oracles;
mod d1_curve_transforms;
mod d1_formula_and_reduction;
mod d1_normalization;
mod d1_r18_7_spline_lowess;
mod d1_randomization;
mod formula_and_windows;
mod ops_import_and_simulation;
mod prop_transform;
mod qol_reshape_convert;
mod relations;
mod reshape_and_plate;
mod summary_mode_matrix_oracles;
mod transform_v9_no_n_modes;
mod unit_transform;
