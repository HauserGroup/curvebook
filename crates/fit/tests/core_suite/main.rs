#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
pub(crate) mod common;

mod builtin_grad_and_derived;
mod comparison_and_ci;
mod curve_contrasts;
mod d1_bates_watts_curvature;
mod d1_core_gap_oracles;
mod d1_custom_equations;
mod d1_edge_matrix;
mod d1_fit_uncertainty;
mod d1_hougaard_skewness;
mod d1_nist_and_pharma_oracles;
mod d1_nist_reparam_builtins;
mod d1_non_nist_fitting;
mod d1_physics_and_cauchy;
mod d1_r18_1_solver_weighting_rout;
mod d1_r18_2_identifiability_compare;
mod d1_r18_3_extended_equations;
mod d1_r18_4_dsl_builtins_and_init_rules;
mod d1_r18_5_linear_deming;
mod d1_r23_6_fit_oracles;
mod dsl_and_ode;
mod dsl_fuzz_props;
mod equations_and_dsl_blocks;
mod library_and_equations;
mod linear_and_deming;
mod oracles;
mod pharma_binding_fit;
mod prop_fit;
mod relative_potency;
mod sebaugh_and_diagnostics;
mod solver;
mod summary_mode_matrix_oracles;
