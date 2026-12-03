//! Consolidated R15–R18 egui shell, grid, modal, and ingestion integration test suite.
#![forbid(unsafe_code)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../human_wf_common/mod.rs"]
mod human_wf_common;

mod advanced_stats_ui;
mod analysis_param_footers;
mod analyze_settings_first;
mod ancova_multivariate_ui;
mod audit_da_06_hosts;
mod audit_p6_sec14;
mod audit_p7_sec18;
mod audit_p8_web_vws;
mod audit_r2_s10;
mod audit_w1_sec13_01;
mod audit_w1_sec18_01_export;
mod audit_w1_sec18_modals;
mod buffered_studio_edits;
mod cjk_rtl_hidpi_desktop_qa;
mod control_auth_and_panic;
mod descriptive_custom_percentile_ui;
mod dialogs_canvas;
mod feedback_github_issue;
mod form_ctx_parity;
mod frequency_histogram_ui;
mod graph_presets;
mod grid_interactions;
mod helpers;
mod i18n_theme;
mod interaction_hidpi_qol;
mod manual_menu_paths;
mod menu_label_hygiene;
mod modal_hover_help;
mod popup_matrix;
mod r15_1_driver_and_i18n;
mod r15_1_host_inspect_raster;
mod r15_2_anova_coexist;
mod r15_4_graph_and_app_modals;
mod r15_4_stats_fit_power;
mod r15_6_wave_b_sci_modals;
mod r18_5_linear_deming;
mod r18_7_spline_lowess;
mod r19_2_levene_ui;
mod rm_sphericity_and_reduction_ui;
mod rv_ledger_third_pass_ui;
mod sheet_delete_confirm;
mod shell_chrome;
mod stage_and_split;
mod studio_and_footer;
mod ui_parity_ux;
mod welcome_and_nav;
mod zz_overlap_probe;
