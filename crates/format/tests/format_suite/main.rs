#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

mod archive_and_csv;
mod codec_xml_zip;
mod corrupt_archive_fuzz;
mod graph_style_schema_migration;
mod import_fidelity_guard;
mod ingestion_locale_matrix;
mod interchange_import_fidelity;
mod interop_and_export;
mod ooxml_export;
mod prop_format;
mod pzfx_and_external_archive_hardening;
mod pzfx_interop_defects;
mod recovery_and_interop_parity;
mod recovery_and_unpacked;
mod release_compat;
mod save_and_reopen_guard;
mod schema_and_migrations;
mod schemas_doc_parity;
mod unpacked_and_pzfx_budget;
mod v15_migration_and_template;
mod versioned_and_seams;
mod welch_schema_migration;
mod xlsx_and_delimited;
