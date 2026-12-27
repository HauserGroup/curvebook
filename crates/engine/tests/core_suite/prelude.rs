//! Shared prelude for `crates/engine/tests/core_suite` integration tests.
#![allow(unused_imports)]

pub use ::image;
pub use curvebook_doc::*;
pub use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
pub use curvebook_engine::{Caller, CommandOutcome, EngineCommand, EngineError, ExternalPathPolicy, Session};
pub use serde_json::{Map, Value, json};

pub use crate::common::*;
