#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

mod batch_and_direct_commands;
mod brand_surface_sweep;
mod cli_v2_and_mcp_smoke;
mod convert_and_info;
mod cross_frontend_parity;
mod input_hardening;
mod mcp_live_attach_parity;
mod mcp_stdio_and_headless;
mod path_policy_and_mcp_workdir;
mod preflight_audit;
mod pzfx_and_archive_export;
mod release_compatibility;
mod slice0_vertical_gate;
mod wire_alias_retirement;
mod workflow_guides;
