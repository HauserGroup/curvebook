#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

mod import_fidelity;
mod import_fidelity_guard;
mod issue_59_pzfx_decimal_comma;
mod pzfx_full_roundtrip;
mod pzfx_hardening;
mod pzfx_interop_defects;
