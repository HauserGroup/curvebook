//! Common imports and helpers shared across `curvebook-stats` `core_suite` submodules.
#![allow(unused_imports)]

pub(crate) use crate::helpers::{
    conf, conf_95, lazy_oracle, load_oracle, load_published_posthoc_oracles, load_scipy_statsmodels_oracles, load_two_group_oracles, oracle_file,
};
pub(crate) use curvebook_doc::analysis::AlternativeHypothesis;
pub(crate) use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, EquivalenceBoundsUnit, EquivalenceSpec};
pub(crate) use curvebook_math::{ConfidenceLevel, DenseMatrix};
pub(crate) use curvebook_stats::{StatsError, run_analysis};
pub(crate) use curvebook_testkit::assert_approx_eq;
pub(crate) use curvebook_testkit::oracle::{ActualValue, Case, CaseFile};
