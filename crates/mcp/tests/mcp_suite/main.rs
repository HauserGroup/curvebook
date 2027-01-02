#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

mod file_formats_and_export;
mod gui_tools_surface;
mod issue_59_pzfx_decimal_comma;
mod live_attach_and_parity;
mod mcp_e2e;
mod mcp_surface;
mod project_audit;
mod protocol_and_usability;
mod protocol_props;
mod pzfx_and_archive_export;
mod schema_runtime_parity;
mod security_and_workdir;
mod undo_rollback_mcp_guard;
mod user_equations_and_monte_carlo_mcp;
mod wire_contract_sweeps;
