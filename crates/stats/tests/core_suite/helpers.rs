//! Shared oracle-loading and confidence-spec helpers for `curvebook-stats` `core_suite`.

use curvebook_math::ConfidenceLevel;
use curvebook_testkit::oracle::CaseFile;

pub(crate) fn load_oracle(name: &str, json: &str) -> CaseFile {
    CaseFile::from_json_str(name, json).unwrap_or_else(|err| panic!("valid oracle case file {name}: {err}"))
}

macro_rules! ref_lazy {
    ($f:ident, $n:literal, $j:expr) => {
        fn $f() -> &'static $crate::prelude::CaseFile {
            static O: std::sync::LazyLock<$crate::prelude::CaseFile> = std::sync::LazyLock::new(|| $crate::helpers::load_oracle($n, $j));
            &O
        }
    };
}
pub(crate) use ref_lazy;

pub(crate) fn conf(percent: f64) -> ConfidenceLevel {
    ConfidenceLevel::new(percent).unwrap()
}

pub(crate) fn conf_95() -> ConfidenceLevel {
    ConfidenceLevel::DEFAULT_95
}
