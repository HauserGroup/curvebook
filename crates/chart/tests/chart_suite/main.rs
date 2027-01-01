#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "../common/mod.rs"]
mod common;

mod adv_layout;
mod annotations_and_layout;
mod axes_scales_geometry;
mod axes_ticks_equations_and_overlays;
mod chart_v9_provenance_and_no_n;
mod colorbar_and_colormaps;
mod column_summary_modes;
mod curve_geom;
mod diagnostics_and_distributions;
mod direct_labels_and_advisories;
mod equations_and_overlays;
mod estimation_plot;
mod estimation_plot_sources;
mod export_typography;
mod forest_plot;
mod histogram_chart;
mod legacy_scene_equivalence;
mod nested_unit_summary;
mod point_brushing_preflight;
mod protrusion_layout_and_shared_legend;
mod reference_renders;
mod residual_diagnostic_sources;
mod scales_axes;
mod scene_fidelity;
mod survival_diagnostics_and_multivariate;
mod survival_km_tests;
mod ticks_and_diag_parity;
mod visual_encoding;
mod volcano_plot;
mod xy_col;
