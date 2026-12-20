//! Shared oracle-loading and confidence-spec helpers for `curvebook-stats` `core_suite`.

use curvebook_math::ConfidenceLevel;
use curvebook_testkit::oracle::CaseFile;

pub(crate) fn load_oracle(name: &str, json: &str) -> CaseFile {
    CaseFile::from_json_str(name, json).unwrap_or_else(|err| panic!("valid oracle case file {name}: {err}"))
}

macro_rules! oracle_file {
    ($name:literal) => {
        $crate::helpers::load_oracle($name, include_str!(concat!("../oracles/", $name)))
    };
    ($label:expr, $name:literal) => {
        $crate::helpers::load_oracle($label, include_str!(concat!("../oracles/", $name)))
    };
}
pub(crate) use oracle_file;

macro_rules! lazy_oracle {
    ($fn_name:ident, $name:literal) => {
        fn $fn_name() -> &'static $crate::prelude::CaseFile {
            static ORACLES: std::sync::LazyLock<$crate::prelude::CaseFile> = std::sync::LazyLock::new(|| $crate::helpers::oracle_file!($name));
            &ORACLES
        }
    };
}
pub(crate) use lazy_oracle;

pub(crate) fn load_published_posthoc_oracles() -> CaseFile {
    oracle_file!("crates/stats/tests/oracles/posthoc_multiplicity_published.json", "posthoc_multiplicity_published.json")
}

pub(crate) fn load_two_group_oracles() -> CaseFile {
    oracle_file!("two_group.json")
}

pub(crate) fn load_scipy_statsmodels_oracles() -> CaseFile {
    oracle_file!("scipy_statsmodels_oracles.json")
}

pub(crate) fn conf(percent: f64) -> ConfidenceLevel {
    ConfidenceLevel::new(percent).unwrap()
}

pub(crate) fn conf_95() -> ConfidenceLevel {
    ConfidenceLevel::DEFAULT_95
}
