//! Consolidated integration suite for light `xtask` policy, release, and security gates.

#![forbid(unsafe_code)]

mod common;
mod decoupled_gates;
mod policy_and_security;
mod release_gates;
mod zip_helper;
