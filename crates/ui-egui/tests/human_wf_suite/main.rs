//! Consolidated human-path workflow integration test suite (`WF-01`..`WF-65` + import/export).
#![forbid(unsafe_code)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../human_wf_common/mod.rs"]
mod human_wf_common;

mod human_wf_01_06;
mod human_wf_07_12;
mod human_wf_13_18;
mod human_wf_19_24;
mod human_wf_25_31;
mod human_wf_32_37;
mod human_wf_38_43;
mod human_wf_44_50;
mod human_wf_51_58;
mod human_wf_59_65;
mod human_wf_donors_and_cloning;
mod human_wf_extract_roles;
mod human_wf_graph_layout_export_controls;
mod human_wf_import_export;
mod human_wf_import_wizard;
mod human_wf_robust_retrodesign_contrasts;
mod human_wf_select_transpose_mv;
mod human_wf_table_edits;
mod human_wf_table_structure;
mod human_wf_user_equations_and_options;
mod info_sheet_create_pair_wf;
mod linked_sheets_scope;
mod visible_target_grid;
mod visible_target_split;
mod workflow_run_failure_png;
mod xlsx_live_link_wf;
