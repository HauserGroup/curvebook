#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod analysis_and_format_invariants;
mod analysis_descriptors;
mod doc_v9_core;
mod error_and_schema;
mod prop_serde;
mod qol_doc_types;
mod sheet_and_table_invariants;
mod summary_mode_matrix;
mod table_format_metadata;
