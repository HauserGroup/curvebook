//! Oracle case-file deserialization and structural validation (`CaseFile`).

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::assert::{ActualValue, assert_assertion, assert_case};
use super::schema::{
    Assertion, Case, Comparator, ExpectedValue, Kind, ORACLE_SCHEMA_VERSION, OracleError, default_json_object, default_schema_version,
};

/// Raw serde representation of a case supporting both multi-assertion and single-assertion forms.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCase {
    id: String,
    kind: Kind,
    source: String,
    #[serde(default = "default_json_object")]
    inputs: Value,
    #[serde(default = "default_json_object")]
    settings: Value,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    assertions: Option<Vec<Assertion>>,
    #[serde(default, deserialize_with = "deserialize_present_expected")]
    expected: Option<ExpectedValue>,
    #[serde(default)]
    comparator: Option<Comparator>,
    #[serde(default)]
    allow_zero_compatible_tol: bool,
}

fn deserialize_present_expected<'de, D>(deserializer: D) -> Result<Option<ExpectedValue>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    ExpectedValue::deserialize(deserializer).map(Some)
}

/// Raw serde representation of a case file with strict unknown-field rejection.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCaseFile {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    generator: Option<String>,
    #[serde(default)]
    versions: BTreeMap<String, String>,
    #[serde(default)]
    notes: Option<String>,
    cases: Vec<RawCase>,
}

/// Validated oracle case file loaded from JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseFile {
    /// Logical file path/name supplied to [`CaseFile::from_json_str`], used in diagnostics.
    pub file: String,
    /// Schema version (currently [`ORACLE_SCHEMA_VERSION`] = `1`).
    pub schema_version: u32,
    /// Generator script path (optional for published/certified/exact hand-derived files).
    pub generator: Option<String>,
    /// Recorded interpreter and package versions.
    pub versions: BTreeMap<String, String>,
    /// Optional file-level notes.
    pub notes: Option<String>,
    /// Ordered validated cases.
    pub cases: Vec<Case>,
    case_index: BTreeMap<String, usize>,
}

impl CaseFile {
    /// Parse and validate an oracle case file from JSON text (typically `include_str!(...)`).
    ///
    /// Rejects unknown fields, unknown [`Kind`] or [`Comparator`] variants, unsupported schema
    /// versions, empty/whitespace-only sources or IDs, duplicate case or assertion IDs, invalid
    /// comparator tolerances, ragged matrices, and incompatible comparator/value combinations.
    pub fn from_json_str(file: impl Into<String>, json: &str) -> Result<Self, OracleError> {
        let file = file.into();
        let raw: RawCaseFile = serde_json::from_str(json).map_err(|err| OracleError::Parse { file: file.clone(), message: err.to_string() })?;

        if raw.schema_version != ORACLE_SCHEMA_VERSION {
            return Err(OracleError::UnsupportedSchemaVersion { file, found: raw.schema_version, supported: ORACLE_SCHEMA_VERSION });
        }
        if raw.cases.is_empty() {
            return Err(OracleError::EmptyCaseFile { file });
        }

        let mut cases = Vec::with_capacity(raw.cases.len());
        let mut case_index = BTreeMap::new();

        for (case_idx, raw_case) in raw.cases.into_iter().enumerate() {
            if raw_case.id.trim().is_empty() {
                return Err(OracleError::EmptyCaseId { file, case_index: case_idx });
            }
            if case_index.contains_key(&raw_case.id) {
                return Err(OracleError::DuplicateCaseId { file, case_id: raw_case.id });
            }
            if raw_case.source.trim().is_empty() {
                return Err(OracleError::EmptySource { file, case_id: raw_case.id });
            }
            if !raw_case.inputs.is_object() {
                return Err(OracleError::NonObjectSection { file, case_id: raw_case.id, section: "inputs" });
            }
            if !raw_case.settings.is_object() {
                return Err(OracleError::NonObjectSection { file, case_id: raw_case.id, section: "settings" });
            }

            let assertions = match (raw_case.assertions, raw_case.expected, raw_case.comparator) {
                (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                    return Err(OracleError::AmbiguousAssertions { file, case_id: raw_case.id });
                }
                (None, Some(_), None) | (None, None, Some(_)) => {
                    return Err(OracleError::IncompleteSingleAssertion { file, case_id: raw_case.id });
                }
                (None, None, None) => {
                    return Err(OracleError::EmptyAssertions { file, case_id: raw_case.id });
                }
                (None, Some(expected), Some(comparator)) => {
                    vec![Assertion {
                        name: String::from("value"),
                        expected,
                        comparator,
                        allow_zero_compatible_tol: raw_case.allow_zero_compatible_tol,
                        notes: None,
                    }]
                }
                (Some(list), None, None) => {
                    if list.is_empty() {
                        return Err(OracleError::EmptyAssertions { file, case_id: raw_case.id });
                    }
                    list
                }
            };

            let mut assertion_index = BTreeMap::new();
            for (a_idx, assertion) in assertions.iter().enumerate() {
                if assertion.name.trim().is_empty() {
                    return Err(OracleError::EmptyAssertionName { file, case_id: raw_case.id, assertion_index: a_idx });
                }
                if assertion_index.contains_key(&assertion.name) {
                    return Err(OracleError::DuplicateAssertionName { file, case_id: raw_case.id, assertion_name: assertion.name.clone() });
                }
                validate_assertion(&file, &raw_case.id, assertion)?;
                assertion_index.insert(assertion.name.clone(), a_idx);
            }

            case_index.insert(raw_case.id.clone(), case_idx);
            cases.push(Case {
                id: raw_case.id,
                kind: raw_case.kind,
                source: raw_case.source,
                inputs: raw_case.inputs,
                settings: raw_case.settings,
                notes: raw_case.notes,
                assertions,
                assertion_index,
            });
        }

        Ok(Self { file, schema_version: raw.schema_version, generator: raw.generator, versions: raw.versions, notes: raw.notes, cases, case_index })
    }

    /// Look up a case by ID.
    pub fn case(&self, case_id: &str) -> Result<&Case, OracleError> {
        self.case_index
            .get(case_id)
            .and_then(|&idx| self.cases.get(idx))
            .ok_or_else(|| OracleError::MissingCase { file: self.file.clone(), case_id: case_id.to_owned() })
    }

    /// Assert a single named assertion on `case_id`.
    #[track_caller]
    #[allow(clippy::panic)]
    pub fn assert_assertion(&self, case_id: &str, assertion_name: &str, actual: impl Into<ActualValue>) {
        let case = match self.case(case_id) {
            Ok(c) => c,
            Err(err) => panic!("{err}"),
        };
        let assertion = match case.assertion(&self.file, assertion_name) {
            Ok(a) => a,
            Err(err) => panic!("{err}"),
        };
        assert_assertion(&self.file, case_id, assertion, actual);
    }

    /// Assert every named assertion in `case_id` against the supplied `(name, actual)` pairs.
    #[track_caller]
    pub fn assert_case(&self, case_id: &str, actuals: &[(&str, ActualValue)]) {
        assert_case(self, case_id, actuals);
    }

    /// Assert a single-assertion case directly without naming `"value"`.
    #[track_caller]
    #[allow(clippy::panic)]
    pub fn assert_single(&self, case_id: &str, actual: impl Into<ActualValue>) {
        let case = match self.case(case_id) {
            Ok(c) => c,
            Err(err) => panic!("{err}"),
        };
        let Some(assertion) = case.single_assertion() else {
            panic!("{} :: {case_id}: assert_single requires a single-assertion case, found {} assertions", self.file, case.assertions.len());
        };
        assert_assertion(&self.file, case_id, assertion, actual);
    }
}

fn validate_assertion(file: &str, case_id: &str, assertion: &Assertion) -> Result<(), OracleError> {
    if assertion.expected.has_ragged_matrix() {
        return Err(OracleError::RaggedMatrix { file: file.to_owned(), case_id: case_id.to_owned(), assertion_name: assertion.name.clone() });
    }

    match assertion.comparator {
        Comparator::Abs { tol } => {
            if !tol.is_finite() || tol < 0.0 {
                return Err(OracleError::InvalidTolerance {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: format!("abs tol={tol} must be finite and >= 0"),
                });
            }
            if !assertion.expected.is_numeric_compatible() {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("`abs` comparator requires numeric expected value"),
                });
            }
            if !assertion.allow_zero_compatible_tol
                && tol > 0.0
                && let Some(min_nz) = assertion.expected.min_nonzero_abs()
                && tol >= min_nz
            {
                return Err(OracleError::InvalidTolerance {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: format!(
                        "abs tol={tol:.3e} >= min nonzero |expected|={min_nz:.3e} would accept 0; use `rel`/`lre` or set `allow_zero_compatible_tol: true` for near-zero quantities"
                    ),
                });
            }
        }
        Comparator::Rel { tol } => {
            if !tol.is_finite() || tol < 0.0 {
                return Err(OracleError::InvalidTolerance {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: format!("rel tol={tol} must be finite and >= 0"),
                });
            }
            if !assertion.expected.is_numeric_compatible() {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("`rel` comparator requires numeric expected value"),
                });
            }
        }
        Comparator::Approx { abs_tol, rel_tol } => {
            if !abs_tol.is_finite() || abs_tol < 0.0 || !rel_tol.is_finite() || rel_tol < 0.0 {
                return Err(OracleError::InvalidTolerance {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: format!("approx abs_tol={abs_tol}, rel_tol={rel_tol} must be finite and >= 0"),
                });
            }
            if !assertion.expected.is_numeric_compatible() {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("`approx` comparator requires numeric expected value"),
                });
            }
            if !assertion.allow_zero_compatible_tol
                && abs_tol > 0.0
                && let Some(min_nz) = assertion.expected.min_nonzero_abs()
                && abs_tol >= min_nz
            {
                return Err(OracleError::InvalidTolerance {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: format!(
                        "approx abs_tol={abs_tol:.3e} >= min nonzero |expected|={min_nz:.3e} would accept 0; set `abs_tol: 0`, use `rel`/`lre`, or set `allow_zero_compatible_tol: true` for near-zero quantities"
                    ),
                });
            }
        }
        Comparator::Lre { min_digits } => {
            if !min_digits.is_finite() || min_digits < 0.0 {
                return Err(OracleError::InvalidTolerance {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: format!("lre min_digits={min_digits} must be finite and >= 0"),
                });
            }
            if !assertion.expected.is_numeric_compatible() {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("`lre` comparator requires numeric expected value"),
                });
            }
        }
        Comparator::Ulp { .. } => {
            if !assertion.expected.is_numeric_compatible() {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("`ulp` comparator requires numeric expected value"),
                });
            }
        }
        Comparator::Exact => {
            if matches!(assertion.expected, ExpectedValue::NonFinite(_)) {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("use `non_finite` comparator for non-finite expected values"),
                });
            }
        }
        Comparator::NonFinite => {
            if !matches!(assertion.expected, ExpectedValue::NonFinite(_)) {
                return Err(OracleError::IncompatibleComparator {
                    file: file.to_owned(),
                    case_id: case_id.to_owned(),
                    assertion_name: assertion.name.clone(),
                    detail: String::from("`non_finite` comparator requires a non-finite expected value"),
                });
            }
        }
    }
    Ok(())
}
