//! Consolidated egui shell, grid, modal, ingestion, and i18n/a11y integration test suite.
#![forbid(unsafe_code)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../human_wf_common/mod.rs"]
mod human_wf_common;

mod advanced_stats_ui;
mod adversarial_sweeps;
mod analysis_param_footers;
mod analyze_settings_first;
mod ancova_multivariate_ui;
mod bilingual_search;
mod buffered_studio_edits;
mod canvas_spatial_a11y;
mod chrome_motion_scroll;
mod cjk_rtl_hidpi_desktop_qa;
mod control_auth_and_panic;
mod data_table_integrity;
mod descriptive_custom_percentile_ui;
mod dialog_hygiene;
mod dialogs_canvas;
mod duplicate_controls;
mod external_links;
mod feedback_github_issue;
mod fixtures;
mod form_ctx_parity;
mod frame_budget_bench;
mod frequency_histogram_ui;
mod graph_and_app_modals;
mod graph_annotation_editing;
mod graph_presets;
mod grid_interactions;
mod gui_affordance;
mod gui_sanity_sweeps;
mod helpers;
mod i18n_hidpi_a11y;
mod i18n_theme;
mod in_situ_definitions;
mod inspector_alignment;
mod interaction_hidpi_qol;
mod layout_invariants;
mod makie_inspector_wiring;
mod manual_menu_paths;
mod menu_and_shortcuts;
mod menu_label_hygiene;
mod modal_hover_help;
mod navigator_hierarchy;
mod popup_matrix;
mod prelude;
mod pseudo_locale_audit;
mod randomization_seeds;
mod rm_sphericity_and_reduction_ui;
mod rv_ledger_third_pass_ui;
mod sheet_delete_confirm;
mod shell_chrome;
mod space_pan_and_undo_menu;
mod stage_and_split;
mod stats_and_fit_modals;
mod stats_modals_option_effectivity;
mod studio_and_footer;
mod toolbar_icons_and_labels;
mod toolbar_landmarks;
mod ui_parity_ux;
mod welcome_and_nav;
mod workspace_reorientation;
mod zz_overlap_probe;
