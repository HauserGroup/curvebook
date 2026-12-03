//! Consolidated R10/R13 UI latency, virtualization, and performance integration test suite.
#![forbid(unsafe_code)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../human_wf_common/mod.rs"]
mod human_wf_common;

mod grid_perf_s1;
mod perf_gates;
mod suite_helpers;
