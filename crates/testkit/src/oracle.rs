//! Typed oracle case-file loader and assertion helpers (`R28.4`).
//!
//! Oracle case files live under `crates/<crate>/tests/oracles/<module>.json` and are loaded at
//! compile time via `include_str!` through [`CaseFile::from_json_str`]. Each case pairs a
//! provenance [`Kind`] and non-empty `source` with shared `inputs`/`settings` and one or more
//! named [`Assertion`]s, each carrying an [`ExpectedValue`] and an explicit [`Comparator`].
//!
//! All numeric assertions delegate directly to [`crate::metrics`] (`assert_close`,
//! `assert_rel_close`, `assert_approx_eq`, `assert_lre_at_least`, `assert_ulp_le`) so every
//! comparator preserves its exact semantics and reports the file, case ID, and assertion name
//! on failure.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{self, Deserializer};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::metrics::{assert_approx_eq, assert_close, assert_lre_at_least, assert_rel_close, assert_ulp_le};

/// Supported case-file schema version.
pub const ORACLE_SCHEMA_VERSION: u32 = 1;

const fn default_schema_version() -> u32 {
    ORACLE_SCHEMA_VERSION
}

fn default_json_object() -> Value {
    Value::Object(serde_json::Map::new())
}

/// Typed errors returned when loading, validating, or querying an oracle [`CaseFile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OracleError {
    /// Failed to parse JSON or unknown field / invalid enum variant encountered.
    Parse { file: String, message: String },
    /// Unsupported `schema_version` field.
    UnsupportedSchemaVersion { file: String, found: u32, supported: u32 },
    /// Case file has no cases.
    EmptyCaseFile { file: String },
    /// A case has an empty or whitespace-only `id`.
    EmptyCaseId { file: String, case_index: usize },
    /// Two cases in the same file share an `id`.
    DuplicateCaseId { file: String, case_id: String },
    /// A case has an empty or whitespace-only `source`.
    EmptySource { file: String, case_id: String },
    /// `inputs` or `settings` is not a JSON object.
    NonObjectSection { file: String, case_id: String, section: &'static str },
    /// A case provides both `assertions` and single-assertion `expected`/`comparator`.
    AmbiguousAssertions { file: String, case_id: String },
    /// A case provides only one of `expected` or `comparator`.
    IncompleteSingleAssertion { file: String, case_id: String },
    /// A case has neither `assertions` nor `expected`/`comparator`, or `assertions` is empty.
    EmptyAssertions { file: String, case_id: String },
    /// An assertion has an empty or whitespace-only `name`.
    EmptyAssertionName { file: String, case_id: String, assertion_index: usize },
    /// Two assertions in the same case share a `name`.
    DuplicateAssertionName { file: String, case_id: String, assertion_name: String },
    /// A numeric comparator has a non-finite or negative tolerance / `min_digits`.
    InvalidTolerance { file: String, case_id: String, assertion_name: String, detail: String },
    /// The assertion's [`Comparator`] is incompatible with its [`ExpectedValue`].
    IncompatibleComparator { file: String, case_id: String, assertion_name: String, detail: String },
    /// A matrix expectation has ragged (unequal-length) rows.
    RaggedMatrix { file: String, case_id: String, assertion_name: String },
    /// Requested case ID does not exist in the file.
    MissingCase { file: String, case_id: String },
    /// Requested assertion name does not exist in the case.
    MissingAssertion { file: String, case_id: String, assertion_name: String },
    /// Requested input or setting key is missing or has the wrong JSON type.
    InvalidInput { file: String, case_id: String, section: &'static str, key: String, detail: String },
}

impl fmt::Display for OracleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse { file, message } => write!(f, "{file}: failed to parse oracle case file: {message}"),
            Self::UnsupportedSchemaVersion { file, found, supported } => {
                write!(f, "{file}: unsupported oracle schema_version {found} (supported: {supported})")
            }
            Self::EmptyCaseFile { file } => write!(f, "{file}: oracle case file contains no cases"),
            Self::EmptyCaseId { file, case_index } => write!(f, "{file}: case[{case_index}] has empty id"),
            Self::DuplicateCaseId { file, case_id } => write!(f, "{file}: duplicate case id `{case_id}`"),
            Self::EmptySource { file, case_id } => write!(f, "{file} :: {case_id}: source must be non-empty"),
            Self::NonObjectSection { file, case_id, section } => {
                write!(f, "{file} :: {case_id}: `{section}` must be a JSON object")
            }
            Self::AmbiguousAssertions { file, case_id } => {
                write!(f, "{file} :: {case_id}: specify either `assertions` or single-assertion `expected`+`comparator`, not both")
            }
            Self::IncompleteSingleAssertion { file, case_id } => {
                write!(f, "{file} :: {case_id}: single-assertion shorthand requires both `expected` and `comparator`")
            }
            Self::EmptyAssertions { file, case_id } => write!(f, "{file} :: {case_id}: case must contain at least one assertion"),
            Self::EmptyAssertionName { file, case_id, assertion_index } => {
                write!(f, "{file} :: {case_id}: assertion[{assertion_index}] has empty name")
            }
            Self::DuplicateAssertionName { file, case_id, assertion_name } => {
                write!(f, "{file} :: {case_id}: duplicate assertion name `{assertion_name}`")
            }
            Self::InvalidTolerance { file, case_id, assertion_name, detail } => {
                write!(f, "{file} :: {case_id} :: {assertion_name}: invalid comparator parameter: {detail}")
            }
            Self::IncompatibleComparator { file, case_id, assertion_name, detail } => {
                write!(f, "{file} :: {case_id} :: {assertion_name}: incompatible comparator: {detail}")
            }
            Self::RaggedMatrix { file, case_id, assertion_name } => {
                write!(f, "{file} :: {case_id} :: {assertion_name}: matrix rows must have equal length")
            }
            Self::MissingCase { file, case_id } => write!(f, "{file}: missing case `{case_id}`"),
            Self::MissingAssertion { file, case_id, assertion_name } => {
                write!(f, "{file} :: {case_id}: missing assertion `{assertion_name}`")
            }
            Self::InvalidInput { file, case_id, section, key, detail } => {
                write!(f, "{file} :: {case_id}: invalid {section} key `{key}`: {detail}")
            }
        }
    }
}

impl std::error::Error for OracleError {}

/// Provenance evidence kind (R28 rule 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// NIST StRD certified values.
    Certified,
    /// Value from a peer-reviewed paper, published table, or worked example.
    Published,
    /// Black-box call to an independently implemented and validated reference tool.
    Tool,
    /// Exact or high-precision arithmetic using an independent method.
    Exact,
    /// Pins current behaviour only (does not satisfy D1 on its own).
    Regression,
}

/// Explicit non-finite IEEE-754 floating-point outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NonFiniteKind {
    /// `f64::NAN`.
    #[serde(rename = "NaN")]
    NaN,
    /// `f64::INFINITY`.
    #[serde(rename = "+Inf")]
    PosInf,
    /// `f64::NEG_INFINITY`.
    #[serde(rename = "-Inf")]
    NegInf,
}

impl NonFiniteKind {
    /// Returns `true` if `actual` matches this non-finite class.
    #[must_use]
    pub fn matches(self, actual: f64) -> bool {
        match self {
            Self::NaN => actual.is_nan(),
            Self::PosInf => actual.is_infinite() && actual.is_sign_positive(),
            Self::NegInf => actual.is_infinite() && actual.is_sign_negative(),
        }
    }

    /// Canonical tag string (`"NaN"`, `"+Inf"`, `"-Inf"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NaN => "NaN",
            Self::PosInf => "+Inf",
            Self::NegInf => "-Inf",
        }
    }
}

/// A single floating-point element inside a vector or matrix that may be finite or explicitly non-finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatElement {
    /// Finite `f64` value.
    Finite(f64),
    /// Explicit non-finite value (`NaN`, `+Inf`, or `-Inf`).
    NonFinite(NonFiniteKind),
}

impl FloatElement {
    /// Convert to `f64` (`NaN`, `+Inf`, `-Inf` for non-finite variants).
    #[must_use]
    pub const fn to_f64(self) -> f64 {
        match self {
            Self::Finite(v) => v,
            Self::NonFinite(NonFiniteKind::NaN) => f64::NAN,
            Self::NonFinite(NonFiniteKind::PosInf) => f64::INFINITY,
            Self::NonFinite(NonFiniteKind::NegInf) => f64::NEG_INFINITY,
        }
    }
}

/// Typed expected value stored in an [`Assertion`].
#[derive(Debug, Clone, PartialEq)]
pub enum ExpectedValue {
    /// Finite scalar `f64`.
    Float(f64),
    /// Explicit non-finite scalar (`NaN`, `+Inf`, `-Inf`).
    NonFinite(NonFiniteKind),
    /// Signed 64-bit integer.
    Int(i64),
    /// Unsigned 64-bit integer (for values exceeding `i64::MAX`).
    Uint(u64),
    /// Boolean flag.
    Bool(bool),
    /// String or enum label.
    String(String),
    /// Explicit JSON `null` (absent / undefined / blank result).
    Null,
    /// 1D vector of floats (finite or explicitly non-finite).
    FloatVec(Vec<FloatElement>),
    /// 1D vector of optional floats (`null` for missing/blank cells).
    OptFloatVec(Vec<Option<FloatElement>>),
    /// 2D rectangular matrix of floats (finite or explicitly non-finite).
    FloatMatrix(Vec<Vec<FloatElement>>),
    /// 1D vector of signed 64-bit integers.
    IntVec(Vec<i64>),
    /// 1D vector of strings / enum labels.
    StringVec(Vec<String>),
    /// 1D vector of booleans.
    BoolVec(Vec<bool>),
    /// 1D vector of optional booleans (`null` for missing/blank cells).
    OptBoolVec(Vec<Option<bool>>),
}

impl ExpectedValue {
    /// Extract as finite `f64` if this value is a scalar number (`Float`, `Int`, or `Uint`).
    #[must_use]
    pub fn as_finite_f64(&self) -> Option<f64> {
        match *self {
            Self::Float(v) if v.is_finite() => Some(v),
            Self::Int(v) => Some(v as f64),
            Self::Uint(v) => Some(v as f64),
            _ => None,
        }
    }

    /// Extract as `f64` vector if this value is `FloatVec` or `IntVec`.
    #[must_use]
    pub fn as_float_elements(&self) -> Option<Vec<FloatElement>> {
        match self {
            Self::FloatVec(v) => Some(v.clone()),
            Self::IntVec(v) => Some(v.iter().map(|&n| FloatElement::Finite(n as f64)).collect()),
            _ => None,
        }
    }

    /// Extract as `bool` if this value is `Bool`.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(b) => Some(b),
            _ => None,
        }
    }

    /// Extract as `i64` if this value is `Int` or fits in `i64`.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(v) => Some(v),
            Self::Uint(v) => i64::try_from(v).ok(),
            _ => None,
        }
    }

    /// Extract as `u64` if this value is `Uint` or a non-negative `Int`.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Self::Uint(v) => Some(v),
            Self::Int(v) => u64::try_from(v).ok(),
            _ => None,
        }
    }

    /// Extract as `&str` if this value is `String`.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns `true` if this value is `ExpectedValue::Null`.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    const fn is_numeric_compatible(&self) -> bool {
        matches!(
            self,
            Self::Float(_) | Self::Int(_) | Self::Uint(_) | Self::FloatVec(_) | Self::OptFloatVec(_) | Self::IntVec(_) | Self::FloatMatrix(_)
        )
    }

    fn has_ragged_matrix(&self) -> bool {
        if let Self::FloatMatrix(rows) = self
            && let Some((first, rest)) = rows.split_first()
        {
            let width = first.len();
            return rest.iter().any(|r| r.len() != width);
        }
        false
    }
}

fn parse_non_finite_object(map: &serde_json::Map<String, Value>) -> Result<NonFiniteKind, String> {
    if map.len() != 1 {
        let keys: Vec<&str> = map.keys().map(String::as_str).collect();
        return Err(format!("expected `{{\"non_finite\": \"NaN\"|\"+Inf\"|\"-Inf\"}}`, got object with keys {keys:?}"));
    }
    let Some(val) = map.get("non_finite") else {
        let keys: Vec<&str> = map.keys().map(String::as_str).collect();
        return Err(format!("unknown object key(s) {keys:?} in expected value; only `{{\"non_finite\": ...}}` is allowed"));
    };
    let Some(tag) = val.as_str() else {
        return Err(String::from("`non_finite` value must be a string (`\"NaN\"`, `\"+Inf\"`, or `\"-Inf\"`)"));
    };
    match tag {
        "NaN" => Ok(NonFiniteKind::NaN),
        "+Inf" => Ok(NonFiniteKind::PosInf),
        "-Inf" => Ok(NonFiniteKind::NegInf),
        other => Err(format!("unknown non_finite tag `{other}` (expected `NaN`, `+Inf`, or `-Inf`)")),
    }
}

fn parse_float_element(val: &Value) -> Result<FloatElement, String> {
    match val {
        Value::Number(n) => {
            let f = n.as_f64().ok_or_else(|| format!("number `{n}` cannot be represented as finite f64"))?;
            if !f.is_finite() {
                return Err(format!("non-finite numeric literal `{n}`"));
            }
            Ok(FloatElement::Finite(f))
        }
        Value::Object(map) => parse_non_finite_object(map).map(FloatElement::NonFinite),
        other => Err(format!("expected number or non_finite object, got {other}")),
    }
}

impl<'de> Deserialize<'de> for ExpectedValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let val = Value::deserialize(deserializer)?;
        match val {
            Value::Null => Ok(Self::Null),
            Value::Bool(b) => Ok(Self::Bool(b)),
            Value::String(s) => Ok(Self::String(s)),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Ok(Self::Int(i))
                } else if let Some(u) = n.as_u64() {
                    Ok(Self::Uint(u))
                } else if let Some(f) = n.as_f64() {
                    if !f.is_finite() {
                        return Err(de::Error::custom(format!("non-finite numeric literal `{n}`")));
                    }
                    Ok(Self::Float(f))
                } else {
                    Err(de::Error::custom(format!("unsupported JSON number `{n}`")))
                }
            }
            Value::Object(map) => parse_non_finite_object(&map).map(Self::NonFinite).map_err(de::Error::custom),
            Value::Array(arr) => {
                if arr.is_empty() {
                    return Ok(Self::FloatVec(Vec::new()));
                }
                if arr.iter().all(Value::is_array) {
                    let mut rows = Vec::with_capacity(arr.len());
                    for row_val in &arr {
                        let Some(row_arr) = row_val.as_array() else {
                            return Err(de::Error::custom("matrix element must be an array"));
                        };
                        let mut row = Vec::with_capacity(row_arr.len());
                        for elem in row_arr {
                            row.push(parse_float_element(elem).map_err(de::Error::custom)?);
                        }
                        rows.push(row);
                    }
                    return Ok(Self::FloatMatrix(rows));
                }
                if arr.iter().all(Value::is_boolean) {
                    return Ok(Self::BoolVec(arr.iter().filter_map(Value::as_bool).collect()));
                }
                if arr.iter().any(Value::is_boolean) && arr.iter().all(|v| v.is_boolean() || v.is_null()) {
                    return Ok(Self::OptBoolVec(arr.iter().map(Value::as_bool).collect()));
                }
                if arr.iter().all(Value::is_string) {
                    return Ok(Self::StringVec(arr.iter().filter_map(Value::as_str).map(str::to_owned).collect()));
                }
                if arr.iter().all(|v| v.as_i64().is_some()) {
                    return Ok(Self::IntVec(arr.iter().filter_map(Value::as_i64).collect()));
                }
                if arr.iter().any(Value::is_null) {
                    let mut opts = Vec::with_capacity(arr.len());
                    for elem in &arr {
                        if elem.is_null() {
                            opts.push(None);
                        } else {
                            opts.push(Some(parse_float_element(elem).map_err(de::Error::custom)?));
                        }
                    }
                    return Ok(Self::OptFloatVec(opts));
                }
                let mut floats = Vec::with_capacity(arr.len());
                for elem in &arr {
                    floats.push(parse_float_element(elem).map_err(de::Error::custom)?);
                }
                Ok(Self::FloatVec(floats))
            }
        }
    }
}

struct NonFiniteWrapper(NonFiniteKind);

impl Serialize for NonFiniteWrapper {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry("non_finite", self.0.as_str())?;
        map.end()
    }
}

impl Serialize for FloatElement {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Finite(v) => serializer.serialize_f64(v),
            Self::NonFinite(nf) => NonFiniteWrapper(nf).serialize(serializer),
        }
    }
}

impl Serialize for ExpectedValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Float(v) => serializer.serialize_f64(*v),
            Self::NonFinite(nf) => NonFiniteWrapper(*nf).serialize(serializer),
            Self::Int(v) => serializer.serialize_i64(*v),
            Self::Uint(v) => serializer.serialize_u64(*v),
            Self::Bool(b) => serializer.serialize_bool(*b),
            Self::String(s) => serializer.serialize_str(s),
            Self::Null => serializer.serialize_none(),
            Self::FloatVec(v) => v.serialize(serializer),
            Self::OptFloatVec(v) => v.serialize(serializer),
            Self::FloatMatrix(m) => m.serialize(serializer),
            Self::IntVec(v) => v.serialize(serializer),
            Self::StringVec(v) => v.serialize(serializer),
            Self::BoolVec(v) => v.serialize(serializer),
            Self::OptBoolVec(v) => v.serialize(serializer),
        }
    }
}

/// Per-assertion comparison rule and tolerance (R28 rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Comparator {
    /// Absolute tolerance: `|actual - expected| <= tol` ([`assert_close`]).
    Abs { tol: f64 },
    /// Expected-relative tolerance: `|actual - expected| <= tol * |expected|` ([`assert_rel_close`]).
    Rel { tol: f64 },
    /// Combined absolute + max-scaled relative tolerance ([`assert_approx_eq`]).
    Approx { abs_tol: f64, rel_tol: f64 },
    /// Minimum NIST StRD Log Relative Error digits ([`assert_lre_at_least`]).
    Lre { min_digits: f64 },
    /// Maximum IEEE-754 ULP distance ([`assert_ulp_le`]).
    Ulp { max_ulps: u64 },
    /// Exact equality (booleans, integers, strings/enums, null, or exact finite floats).
    Exact,
    /// Explicit non-finite class match (`NaN`, `+Inf`, or `-Inf`).
    NonFinite,
}

/// One named expectation within a [`Case`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assertion {
    /// Unique name of this assertion within its parent [`Case`].
    pub name: String,
    /// Expected value (scalar, vector, matrix, exact flag/integer/string, null, or non-finite).
    pub expected: ExpectedValue,
    /// Exact comparator and tolerance to apply.
    pub comparator: Comparator,
    /// Optional human note explaining the tolerance or edge case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// One oracle test case sharing `inputs` and `settings` across one or more [`Assertion`]s.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// Unique identifier within the [`CaseFile`].
    pub id: String,
    /// Evidence kind (`certified`, `published`, `tool`, `exact`, or `regression`).
    pub kind: Kind,
    /// Provenance source (generator script & section, NIST dataset, literature citation, or derivation note).
    pub source: String,
    /// Shared structured inputs (always a JSON object).
    pub inputs: Value,
    /// Shared structured settings (always a JSON object).
    pub settings: Value,
    /// Optional notes for this case.
    pub notes: Option<String>,
    /// Ordered assertions for this case (always non-empty; single-assertion cases have one entry named `"value"`).
    pub assertions: Vec<Assertion>,
    /// Name -> index map for O(log n) assertion lookup.
    assertion_index: BTreeMap<String, usize>,
}

impl Case {
    /// Look up a named assertion in this case.
    pub fn assertion(&self, file: &str, name: &str) -> Result<&Assertion, OracleError> {
        self.assertion_index.get(name).and_then(|&idx| self.assertions.get(idx)).ok_or_else(|| OracleError::MissingAssertion {
            file: file.to_owned(),
            case_id: self.id.clone(),
            assertion_name: name.to_owned(),
        })
    }

    /// Return the sole assertion if this case has exactly one assertion.
    #[must_use]
    pub fn single_assertion(&self) -> Option<&Assertion> {
        if self.assertions.len() == 1 { self.assertions.first() } else { None }
    }

    /// Look up a raw JSON value in `inputs` by key.
    pub fn input_value(&self, file: &str, key: &str) -> Result<&Value, OracleError> {
        self.inputs.get(key).ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("missing key"),
        })
    }

    /// Look up a raw JSON value in `settings` by key.
    pub fn setting_value(&self, file: &str, key: &str) -> Result<&Value, OracleError> {
        self.settings.get(key).ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "settings",
            key: key.to_owned(),
            detail: String::from("missing key"),
        })
    }

    /// Extract a finite `f64` from `inputs`.
    pub fn input_f64(&self, file: &str, key: &str) -> Result<f64, OracleError> {
        value_as_f64(self.input_value(file, key)?, file, &self.id, "inputs", key)
    }

    /// Extract a finite `f64` vector from `inputs`.
    pub fn input_f64_vec(&self, file: &str, key: &str) -> Result<Vec<f64>, OracleError> {
        value_as_f64_vec(self.input_value(file, key)?, file, &self.id, "inputs", key)
    }

    /// Extract a `Vec<Option<f64>>` (allowing `null` for missing cells) from `inputs`.
    pub fn input_opt_f64_vec(&self, file: &str, key: &str) -> Result<Vec<Option<f64>>, OracleError> {
        let val = self.input_value(file, key)?;
        let arr = val.as_array().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected JSON array"),
        })?;
        arr.iter()
            .enumerate()
            .map(|(i, elem)| if elem.is_null() { Ok(None) } else { value_as_f64(elem, file, &self.id, "inputs", &format!("{key}[{i}]")).map(Some) })
            .collect()
    }

    /// Extract a 2D `Vec<Vec<f64>>` matrix from `inputs`.
    pub fn input_f64_matrix(&self, file: &str, key: &str) -> Result<Vec<Vec<f64>>, OracleError> {
        let val = self.input_value(file, key)?;
        let rows = val.as_array().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected JSON array of arrays"),
        })?;
        rows.iter().enumerate().map(|(r, row)| value_as_f64_vec(row, file, &self.id, "inputs", &format!("{key}[{r}]"))).collect()
    }

    /// Extract a `Vec<usize>` from `inputs`.
    pub fn input_usize_vec(&self, file: &str, key: &str) -> Result<Vec<usize>, OracleError> {
        let val = self.input_value(file, key)?;
        let arr = val.as_array().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected JSON array"),
        })?;
        arr.iter()
            .enumerate()
            .map(|(i, elem)| {
                let u = elem.as_u64().ok_or_else(|| OracleError::InvalidInput {
                    file: file.to_owned(),
                    case_id: self.id.clone(),
                    section: "inputs",
                    key: format!("{key}[{i}]"),
                    detail: String::from("expected non-negative integer"),
                })?;
                usize::try_from(u).map_err(|_| OracleError::InvalidInput {
                    file: file.to_owned(),
                    case_id: self.id.clone(),
                    section: "inputs",
                    key: format!("{key}[{i}]"),
                    detail: String::from("integer out of usize range"),
                })
            })
            .collect()
    }

    /// Extract a `Vec<String>` from `inputs`.
    pub fn input_str_vec(&self, file: &str, key: &str) -> Result<Vec<String>, OracleError> {
        let val = self.input_value(file, key)?;
        let arr = val.as_array().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected JSON array of strings"),
        })?;
        arr.iter()
            .enumerate()
            .map(|(i, elem)| {
                elem.as_str().map(str::to_owned).ok_or_else(|| OracleError::InvalidInput {
                    file: file.to_owned(),
                    case_id: self.id.clone(),
                    section: "inputs",
                    key: format!("{key}[{i}]"),
                    detail: String::from("expected string"),
                })
            })
            .collect()
    }

    /// Extract a `&str` from `inputs`.
    pub fn input_str(&self, file: &str, key: &str) -> Result<&str, OracleError> {
        self.input_value(file, key)?.as_str().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected string"),
        })
    }

    /// Extract a `bool` from `inputs`.
    pub fn input_bool(&self, file: &str, key: &str) -> Result<bool, OracleError> {
        self.input_value(file, key)?.as_bool().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected boolean"),
        })
    }

    /// Extract an `i64` from `inputs`.
    pub fn input_i64(&self, file: &str, key: &str) -> Result<i64, OracleError> {
        self.input_value(file, key)?.as_i64().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "inputs",
            key: key.to_owned(),
            detail: String::from("expected integer"),
        })
    }

    /// Extract a finite `f64` from `settings`.
    pub fn setting_f64(&self, file: &str, key: &str) -> Result<f64, OracleError> {
        value_as_f64(self.setting_value(file, key)?, file, &self.id, "settings", key)
    }

    /// Extract a `&str` from `settings`.
    pub fn setting_str(&self, file: &str, key: &str) -> Result<&str, OracleError> {
        self.setting_value(file, key)?.as_str().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "settings",
            key: key.to_owned(),
            detail: String::from("expected string"),
        })
    }

    /// Extract a `bool` from `settings`.
    pub fn setting_bool(&self, file: &str, key: &str) -> Result<bool, OracleError> {
        self.setting_value(file, key)?.as_bool().ok_or_else(|| OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: self.id.clone(),
            section: "settings",
            key: key.to_owned(),
            detail: String::from("expected boolean"),
        })
    }
}

fn value_as_f64(val: &Value, file: &str, case_id: &str, section: &'static str, key: &str) -> Result<f64, OracleError> {
    let f = val.as_f64().ok_or_else(|| OracleError::InvalidInput {
        file: file.to_owned(),
        case_id: case_id.to_owned(),
        section,
        key: key.to_owned(),
        detail: String::from("expected JSON number"),
    })?;
    if !f.is_finite() {
        return Err(OracleError::InvalidInput {
            file: file.to_owned(),
            case_id: case_id.to_owned(),
            section,
            key: key.to_owned(),
            detail: String::from("expected finite number"),
        });
    }
    Ok(f)
}

fn value_as_f64_vec(val: &Value, file: &str, case_id: &str, section: &'static str, key: &str) -> Result<Vec<f64>, OracleError> {
    let arr = val.as_array().ok_or_else(|| OracleError::InvalidInput {
        file: file.to_owned(),
        case_id: case_id.to_owned(),
        section,
        key: key.to_owned(),
        detail: String::from("expected JSON array"),
    })?;
    arr.iter().enumerate().map(|(i, elem)| value_as_f64(elem, file, case_id, section, &format!("{key}[{i}]"))).collect()
}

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
    #[serde(default)]
    expected: Option<ExpectedValue>,
    #[serde(default)]
    comparator: Option<Comparator>,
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
                    vec![Assertion { name: String::from("value"), expected, comparator, notes: None }]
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

/// Runtime actual value supplied to [`assert_assertion`] or [`assert_case`].
#[derive(Debug, Clone, PartialEq)]
pub enum ActualValue {
    Float(f64),
    Int(i64),
    Uint(u64),
    Bool(bool),
    String(String),
    Null,
    FloatVec(Vec<f64>),
    OptFloatVec(Vec<Option<f64>>),
    FloatMatrix(Vec<Vec<f64>>),
    IntVec(Vec<i64>),
    StringVec(Vec<String>),
    BoolVec(Vec<bool>),
    OptBoolVec(Vec<Option<bool>>),
}

impl From<f64> for ActualValue {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}
impl From<Option<f64>> for ActualValue {
    fn from(v: Option<f64>) -> Self {
        match v {
            Some(x) => Self::Float(x),
            None => Self::Null,
        }
    }
}
impl From<i64> for ActualValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}
impl From<u64> for ActualValue {
    fn from(v: u64) -> Self {
        Self::Uint(v)
    }
}
impl From<usize> for ActualValue {
    fn from(v: usize) -> Self {
        Self::Uint(v as u64)
    }
}
impl From<bool> for ActualValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<&str> for ActualValue {
    fn from(v: &str) -> Self {
        Self::String(v.to_owned())
    }
}
impl From<String> for ActualValue {
    fn from(v: String) -> Self {
        Self::String(v)
    }
}
impl From<Vec<f64>> for ActualValue {
    fn from(v: Vec<f64>) -> Self {
        Self::FloatVec(v)
    }
}
impl From<&[f64]> for ActualValue {
    fn from(v: &[f64]) -> Self {
        Self::FloatVec(v.to_vec())
    }
}
impl From<Vec<Vec<f64>>> for ActualValue {
    fn from(v: Vec<Vec<f64>>) -> Self {
        Self::FloatMatrix(v)
    }
}
impl From<Vec<i64>> for ActualValue {
    fn from(v: Vec<i64>) -> Self {
        Self::IntVec(v)
    }
}
impl From<Vec<String>> for ActualValue {
    fn from(v: Vec<String>) -> Self {
        Self::StringVec(v)
    }
}
impl From<Vec<bool>> for ActualValue {
    fn from(v: Vec<bool>) -> Self {
        Self::BoolVec(v)
    }
}
impl From<Vec<Option<f64>>> for ActualValue {
    fn from(v: Vec<Option<f64>>) -> Self {
        Self::OptFloatVec(v)
    }
}
impl From<Vec<Option<bool>>> for ActualValue {
    fn from(v: Vec<Option<bool>>) -> Self {
        Self::OptBoolVec(v)
    }
}

fn format_label(file: &str, case_id: &str, assertion_name: &str) -> String {
    format!("{file} :: {case_id} :: {assertion_name}")
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_float_elem(actual: f64, expected: FloatElement, comparator: Comparator, label: &str) {
    match expected {
        FloatElement::NonFinite(nf) => {
            if !nf.matches(actual) {
                panic!("{label}: expected non-finite {}, got {actual:?}", nf.as_str());
            }
        }
        FloatElement::Finite(exp) => match comparator {
            Comparator::Abs { tol } => assert_close(actual, exp, tol, label),
            Comparator::Rel { tol } => assert_rel_close(actual, exp, tol, label),
            Comparator::Approx { abs_tol, rel_tol } => assert_approx_eq(actual, exp, abs_tol, rel_tol, label),
            Comparator::Lre { min_digits } => assert_lre_at_least(actual, exp, min_digits, label),
            Comparator::Ulp { max_ulps } => assert_ulp_le(actual, exp, max_ulps, label),
            Comparator::Exact => {
                if !actual.is_finite() || !exp.is_finite() || actual != exp {
                    panic!("{label}: exact float mismatch: actual={actual:.17e} != expected={exp:.17e}");
                }
            }
            Comparator::NonFinite => {
                panic!("{label}: non_finite comparator cannot be applied to finite expected value {exp:.17e}");
            }
        },
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_int_vs_expected(exp: i64, act: i64, comparator: Comparator, label: &str) {
    if comparator == Comparator::Exact {
        if act != exp {
            panic!("{label}: exact int mismatch: actual={act} != expected={exp}");
        }
    } else {
        assert_float_elem(act as f64, FloatElement::Finite(exp as f64), comparator, label);
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_uint_vs_expected(exp: u64, act: u64, comparator: Comparator, label: &str) {
    if comparator == Comparator::Exact {
        if act != exp {
            panic!("{label}: exact uint mismatch: actual={act} != expected={exp}");
        }
    } else {
        assert_float_elem(act as f64, FloatElement::Finite(exp as f64), comparator, label);
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_float_vec_elem(exp: &[FloatElement], act: &[f64], comparator: Comparator, label: &str) {
    if act.len() != exp.len() {
        panic!("{label}: vector length mismatch: actual={} != expected={}", act.len(), exp.len());
    }
    for (i, (&a, &e)) in act.iter().zip(exp.iter()).enumerate() {
        assert_float_elem(a, e, comparator, &format!("{label}[{i}]"));
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_opt_float_vec_elem(exp: &[Option<FloatElement>], act: &[Option<f64>], comparator: Comparator, label: &str) {
    if act.len() != exp.len() {
        panic!("{label}: optional vector length mismatch: actual={} != expected={}", act.len(), exp.len());
    }
    for (i, (&a, &e)) in act.iter().zip(exp.iter()).enumerate() {
        match (a, e) {
            (None, None) => {}
            (Some(av), Some(ev)) => assert_float_elem(av, ev, comparator, &format!("{label}[{i}]")),
            (av, ev) => panic!("{label}[{i}]: optional float mismatch: actual={av:?} != expected={ev:?}"),
        }
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_int_vec_elem(exp: &[i64], act: &[i64], comparator: Comparator, label: &str) {
    if act.len() != exp.len() {
        panic!("{label}: int vector length mismatch: actual={} != expected={}", act.len(), exp.len());
    }
    for (i, (&a, &e)) in act.iter().zip(exp.iter()).enumerate() {
        assert_int_vs_expected(e, a, comparator, &format!("{label}[{i}]"));
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn assert_float_matrix_elem(exp: &[Vec<FloatElement>], act: &[Vec<f64>], comparator: Comparator, label: &str) {
    if act.len() != exp.len() {
        panic!("{label}: matrix row count mismatch: actual={} != expected={}", act.len(), exp.len());
    }
    for (r, (a_row, e_row)) in act.iter().zip(exp.iter()).enumerate() {
        assert_float_vec_elem(e_row, a_row, comparator, &format!("{label}[{r}]"));
    }
}

/// Assert a single [`Assertion`] against `actual`, preserving the exact semantics of its [`Comparator`].
///
/// Failure messages always include `file`, `case_id`, and `assertion.name`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_assertion(file: &str, case_id: &str, assertion: &Assertion, actual: impl Into<ActualValue>) {
    let actual = actual.into();
    let label = format_label(file, case_id, &assertion.name);
    let cmp = assertion.comparator;

    match (&assertion.expected, actual) {
        (ExpectedValue::NonFinite(nf), ActualValue::Float(act)) => {
            assert_float_elem(act, FloatElement::NonFinite(*nf), cmp, &label);
        }
        (ExpectedValue::Float(exp), ActualValue::Float(act)) => {
            assert_float_elem(act, FloatElement::Finite(*exp), cmp, &label);
        }
        (ExpectedValue::Int(exp), ActualValue::Float(act)) => {
            assert_float_elem(act, FloatElement::Finite(*exp as f64), cmp, &label);
        }
        (ExpectedValue::Uint(exp), ActualValue::Float(act)) => {
            assert_float_elem(act, FloatElement::Finite(*exp as f64), cmp, &label);
        }
        (ExpectedValue::Int(exp), ActualValue::Int(act)) => {
            assert_int_vs_expected(*exp, act, cmp, &label);
        }
        (ExpectedValue::Int(exp), ActualValue::Uint(act)) => match i64::try_from(act) {
            Ok(act_i) => assert_int_vs_expected(*exp, act_i, cmp, &label),
            Err(_) => panic!("{label}: exact int mismatch: actual={act} != expected={exp}"),
        },
        (ExpectedValue::Uint(exp), ActualValue::Uint(act)) => {
            assert_uint_vs_expected(*exp, act, cmp, &label);
        }
        (ExpectedValue::Uint(exp), ActualValue::Int(act)) => match u64::try_from(act) {
            Ok(act_u) => assert_uint_vs_expected(*exp, act_u, cmp, &label),
            Err(_) => panic!("{label}: exact uint mismatch: actual={act} != expected={exp}"),
        },
        (ExpectedValue::Bool(exp), ActualValue::Bool(act)) if act == *exp => {}
        (ExpectedValue::Bool(exp), ActualValue::Bool(act)) => {
            panic!("{label}: exact bool mismatch: actual={act} != expected={exp}");
        }
        (ExpectedValue::String(exp), ActualValue::String(act)) if act == *exp => {}
        (ExpectedValue::String(exp), ActualValue::String(act)) => {
            panic!("{label}: exact string mismatch: actual={act:?} != expected={exp:?}");
        }
        (ExpectedValue::Null, ActualValue::Null) => {}
        (ExpectedValue::FloatVec(exp), ActualValue::FloatVec(act)) => {
            assert_float_vec_elem(exp, &act, cmp, &label);
        }
        (ExpectedValue::OptFloatVec(exp), ActualValue::OptFloatVec(act)) => {
            assert_opt_float_vec_elem(exp, &act, cmp, &label);
        }
        (ExpectedValue::FloatVec(exp), ActualValue::OptFloatVec(act)) => {
            let lifted: Vec<Option<FloatElement>> = exp.iter().copied().map(Some).collect();
            assert_opt_float_vec_elem(&lifted, &act, cmp, &label);
        }
        (ExpectedValue::IntVec(exp), ActualValue::OptFloatVec(act)) => {
            let lifted: Vec<Option<FloatElement>> = exp.iter().map(|&e| Some(FloatElement::Finite(e as f64))).collect();
            assert_opt_float_vec_elem(&lifted, &act, cmp, &label);
        }
        (ExpectedValue::IntVec(exp), ActualValue::FloatVec(act)) => {
            let lifted: Vec<FloatElement> = exp.iter().map(|&e| FloatElement::Finite(e as f64)).collect();
            assert_float_vec_elem(&lifted, &act, cmp, &label);
        }
        (ExpectedValue::IntVec(exp), ActualValue::IntVec(act)) => {
            assert_int_vec_elem(exp, &act, cmp, &label);
        }
        (ExpectedValue::FloatMatrix(exp), ActualValue::FloatMatrix(act)) => {
            assert_float_matrix_elem(exp, &act, cmp, &label);
        }
        (ExpectedValue::StringVec(exp), ActualValue::StringVec(act)) if act == *exp => {}
        (ExpectedValue::StringVec(exp), ActualValue::StringVec(act)) => {
            panic!("{label}: exact string vector mismatch: actual={act:?} != expected={exp:?}");
        }
        (ExpectedValue::BoolVec(exp), ActualValue::BoolVec(act)) if act == *exp => {}
        (ExpectedValue::BoolVec(exp), ActualValue::BoolVec(act)) => {
            panic!("{label}: exact bool vector mismatch: actual={act:?} != expected={exp:?}");
        }
        (ExpectedValue::OptBoolVec(exp), ActualValue::OptBoolVec(act)) if act == *exp => {}
        (ExpectedValue::OptBoolVec(exp), ActualValue::OptBoolVec(act)) => {
            panic!("{label}: exact optional bool vector mismatch: actual={act:?} != expected={exp:?}");
        }
        // Empty FloatVec matches empty IntVec / StringVec / BoolVec because JSON `[]` has no element type tag.
        (ExpectedValue::FloatVec(exp), ActualValue::IntVec(act)) if exp.is_empty() && act.is_empty() => {}
        (ExpectedValue::FloatVec(exp), ActualValue::StringVec(act)) if exp.is_empty() && act.is_empty() => {}
        (ExpectedValue::FloatVec(exp), ActualValue::BoolVec(act)) if exp.is_empty() && act.is_empty() => {}
        (expected, actual) => {
            panic!("{label}: value type mismatch: expected {expected:?}, got {actual:?}");
        }
    }
}

/// Assert every named assertion in `case_id` against the provided `(assertion_name, actual)` pairs.
///
/// Fails if any assertion in the case is omitted, if an unknown assertion name is passed, or if
/// a duplicate name is passed in `actuals`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_case(file: &CaseFile, case_id: &str, actuals: &[(&str, ActualValue)]) {
    let case = match file.case(case_id) {
        Ok(c) => c,
        Err(err) => panic!("{err}"),
    };
    let mut seen = BTreeSet::new();
    for (name, actual) in actuals {
        if !seen.insert(*name) {
            panic!("{} :: {case_id}: duplicate actual value provided for assertion `{name}`", file.file);
        }
        let assertion = match case.assertion(&file.file, name) {
            Ok(a) => a,
            Err(err) => panic!("{err}"),
        };
        assert_assertion(&file.file, case_id, assertion, actual.clone());
    }
    for assertion in &case.assertions {
        if !seen.contains(assertion.name.as_str()) {
            panic!("{} :: {case_id}: missing actual value for assertion `{}`", file.file, assertion.name);
        }
    }
}

/// Typed convenience wrapper for scalar `f64` assertions.
#[track_caller]
pub fn assert_scalar(file: &str, case_id: &str, assertion: &Assertion, actual: f64) {
    assert_assertion(file, case_id, assertion, ActualValue::Float(actual));
}

/// Typed convenience wrapper for 1D `f64` slice assertions.
#[track_caller]
pub fn assert_vector(file: &str, case_id: &str, assertion: &Assertion, actual: &[f64]) {
    assert_assertion(file, case_id, assertion, ActualValue::FloatVec(actual.to_vec()));
}

/// Typed convenience wrapper for 2D `f64` matrix assertions.
#[track_caller]
pub fn assert_matrix(file: &str, case_id: &str, assertion: &Assertion, actual: &[Vec<f64>]) {
    assert_assertion(file, case_id, assertion, ActualValue::FloatMatrix(actual.to_vec()));
}

/// Typed convenience wrapper for exact boolean assertions.
#[track_caller]
pub fn assert_exact_bool(file: &str, case_id: &str, assertion: &Assertion, actual: bool) {
    assert_assertion(file, case_id, assertion, ActualValue::Bool(actual));
}

/// Typed convenience wrapper for exact signed integer assertions.
#[track_caller]
pub fn assert_exact_i64(file: &str, case_id: &str, assertion: &Assertion, actual: i64) {
    assert_assertion(file, case_id, assertion, ActualValue::Int(actual));
}

/// Typed convenience wrapper for exact unsigned integer assertions.
#[track_caller]
pub fn assert_exact_u64(file: &str, case_id: &str, assertion: &Assertion, actual: u64) {
    assert_assertion(file, case_id, assertion, ActualValue::Uint(actual));
}

/// Typed convenience wrapper for exact string/enum assertions.
#[track_caller]
pub fn assert_exact_str(file: &str, case_id: &str, assertion: &Assertion, actual: &str) {
    assert_assertion(file, case_id, assertion, ActualValue::String(actual.to_owned()));
}

/// Typed convenience wrapper for explicit non-finite assertions (`NaN`, `+Inf`, `-Inf`).
#[track_caller]
pub fn assert_non_finite(file: &str, case_id: &str, assertion: &Assertion, actual: f64) {
    assert_assertion(file, case_id, assertion, ActualValue::Float(actual));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_multi_assertion_barnard_style_case_and_all_comparators() {
        let json = r#"{
            "schema_version": 1,
            "generator": "crates/stats/tests/reference/stats_blackbox_python_oracles.py",
            "versions": { "python": "3.13.14", "scipy": "1.15.2" },
            "cases": [
                {
                    "id": "barnard_2x2_small",
                    "kind": "tool",
                    "source": "stats_blackbox_python_oracles.py §2",
                    "inputs": { "table": [[1, 5], [4, 2]] },
                    "settings": { "alternative": "two-sided" },
                    "assertions": [
                        { "name": "p_value", "expected": 0.14285714285714285, "comparator": { "kind": "rel", "tol": 1e-6 } },
                        { "name": "nuisance_pi", "expected": 0.5, "comparator": { "kind": "abs", "tol": 1e-4 } },
                        { "name": "used_asymptotic_fallback", "expected": false, "comparator": { "kind": "exact" } },
                        { "name": "df", "expected": 1, "comparator": { "kind": "exact" } },
                        { "name": "method_tag", "expected": "wald", "comparator": { "kind": "exact" } }
                    ]
                },
                {
                    "id": "single_shorthand_lre_ulp_approx",
                    "kind": "certified",
                    "source": "NIST StRD NumAcc1",
                    "inputs": { "x": [1.0, 2.0, 3.0] },
                    "expected": 2.0,
                    "comparator": { "kind": "lre", "min_digits": 15.0 }
                },
                {
                    "id": "non_finite_and_collections",
                    "kind": "exact",
                    "source": "analytical derivation: log(0) = -Inf, 0/0 = NaN, 1/0 = +Inf",
                    "assertions": [
                        { "name": "nan_out", "expected": { "non_finite": "NaN" }, "comparator": { "kind": "non_finite" } },
                        { "name": "pinf_out", "expected": { "non_finite": "+Inf" }, "comparator": { "kind": "non_finite" } },
                        { "name": "ninf_out", "expected": { "non_finite": "-Inf" }, "comparator": { "kind": "non_finite" } },
                        { "name": "vec_mixed", "expected": [1.0, { "non_finite": "NaN" }, { "non_finite": "+Inf" }], "comparator": { "kind": "ulp", "max_ulps": 2 } },
                        { "name": "mat_2x2", "expected": [[1.0, 2.0], [3.0, 4.0]], "comparator": { "kind": "approx", "abs_tol": 1e-12, "rel_tol": 1e-12 } },
                        { "name": "blank", "expected": null, "comparator": { "kind": "exact" } }
                    ]
                }
            ]
        }"#;

        let cf = CaseFile::from_json_str("tests/oracles/demo.json", json).expect("valid case file");
        assert_eq!(cf.cases.len(), 3);
        assert_eq!(cf.versions.get("scipy").map(String::as_str), Some("1.15.2"));

        cf.assert_case(
            "barnard_2x2_small",
            &[
                ("p_value", (0.14285714285714285_f64 + 1e-10).into()),
                ("nuisance_pi", 0.50005_f64.into()),
                ("used_asymptotic_fallback", false.into()),
                ("df", 1_i64.into()),
                ("method_tag", "wald".into()),
            ],
        );

        cf.assert_single("single_shorthand_lre_ulp_approx", 2.0_f64);

        let c3 = cf.case("non_finite_and_collections").expect("case");
        assert_non_finite(&cf.file, &c3.id, c3.assertion(&cf.file, "nan_out").unwrap(), f64::NAN);
        assert_non_finite(&cf.file, &c3.id, c3.assertion(&cf.file, "pinf_out").unwrap(), f64::INFINITY);
        assert_non_finite(&cf.file, &c3.id, c3.assertion(&cf.file, "ninf_out").unwrap(), f64::NEG_INFINITY);
        assert_vector(&cf.file, &c3.id, c3.assertion(&cf.file, "vec_mixed").unwrap(), &[1.0 + f64::EPSILON, f64::NAN, f64::INFINITY]);
        assert_matrix(&cf.file, &c3.id, c3.assertion(&cf.file, "mat_2x2").unwrap(), &[vec![1.0, 2.0], vec![3.0, 4.0]]);
        cf.assert_assertion("non_finite_and_collections", "blank", Option::<f64>::None);
    }

    #[test]
    fn rejects_unknown_fields_at_every_level() {
        let top_level =
            r#"{"unknown_top": 1, "cases": [{"id": "a", "kind": "exact", "source": "s", "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", top_level), Err(OracleError::Parse { .. })));

        let case_level =
            r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "extra": true, "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", case_level), Err(OracleError::Parse { .. })));

        let comp_level =
            r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": 1.0, "comparator": {"kind": "abs", "tol": 1e-6, "oops": 1}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", comp_level), Err(OracleError::Parse { .. })));

        let expected_obj =
            r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": {"bad_key": "NaN"}, "comparator": {"kind": "non_finite"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", expected_obj), Err(OracleError::Parse { .. })));
    }

    #[test]
    fn rejects_unknown_kind_empty_source_and_duplicate_ids() {
        let bad_kind = r#"{"cases": [{"id": "a", "kind": "guesswork", "source": "s", "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", bad_kind), Err(OracleError::Parse { .. })));

        let empty_src = r#"{"cases": [{"id": "a", "kind": "tool", "source": "   ", "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", empty_src), Err(OracleError::EmptySource { .. })));

        let dup_case = r#"{"cases": [
            {"id": "dup", "kind": "exact", "source": "s1", "expected": 1.0, "comparator": {"kind": "exact"}},
            {"id": "dup", "kind": "exact", "source": "s2", "expected": 2.0, "comparator": {"kind": "exact"}}
        ]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", dup_case), Err(OracleError::DuplicateCaseId { .. })));

        let dup_assert = r#"{"cases": [{
            "id": "c1", "kind": "exact", "source": "s1",
            "assertions": [
                {"name": "p", "expected": 1.0, "comparator": {"kind": "abs", "tol": 1e-6}},
                {"name": "p", "expected": 2.0, "comparator": {"kind": "abs", "tol": 1e-6}}
            ]
        }]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", dup_assert), Err(OracleError::DuplicateAssertionName { .. })));
    }

    #[test]
    fn rejects_malformed_hostile_and_incompatible_inputs() {
        // Unsupported schema version
        let bad_ver =
            r#"{"schema_version": 99, "cases": [{"id": "a", "kind": "exact", "source": "s", "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", bad_ver), Err(OracleError::UnsupportedSchemaVersion { found: 99, .. })));

        // Empty cases
        assert!(matches!(CaseFile::from_json_str("f.json", r#"{"cases": []}"#), Err(OracleError::EmptyCaseFile { .. })));

        // Ambiguous single + multi assertions
        let ambig = r#"{"cases": [{
            "id": "a", "kind": "exact", "source": "s",
            "expected": 1.0, "comparator": {"kind": "exact"},
            "assertions": [{"name": "x", "expected": 1.0, "comparator": {"kind": "exact"}}]
        }]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", ambig), Err(OracleError::AmbiguousAssertions { .. })));

        // Negative tolerance
        let neg_tol = r#"{"cases": [{"id": "a", "kind": "tool", "source": "s", "expected": 1.0, "comparator": {"kind": "abs", "tol": -1e-6}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", neg_tol), Err(OracleError::InvalidTolerance { .. })));

        // Non-finite tag typo
        let bad_nf = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": {"non_finite": "Infinity"}, "comparator": {"kind": "non_finite"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", bad_nf), Err(OracleError::Parse { .. })));

        // Incompatible comparator (abs on bool)
        let bad_cmp = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": true, "comparator": {"kind": "abs", "tol": 1e-6}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", bad_cmp), Err(OracleError::IncompatibleComparator { .. })));

        // Incompatible comparator (non_finite on finite number)
        let bad_nf_cmp = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": 1.0, "comparator": {"kind": "non_finite"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", bad_nf_cmp), Err(OracleError::IncompatibleComparator { .. })));

        // Ragged matrix
        let ragged = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": [[1.0, 2.0], [3.0]], "comparator": {"kind": "abs", "tol": 1e-6}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", ragged), Err(OracleError::RaggedMatrix { .. })));

        // Non-object inputs
        let bad_in =
            r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "inputs": [1, 2], "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
        assert!(matches!(CaseFile::from_json_str("f.json", bad_in), Err(OracleError::NonObjectSection { section: "inputs", .. })));

        // Truncated JSON
        assert!(matches!(CaseFile::from_json_str("f.json", "{not valid json"), Err(OracleError::Parse { .. })));
    }

    #[test]
    #[should_panic(expected = "demo.json :: case_a :: p_value")]
    fn failure_message_names_file_case_and_assertion() {
        let json = r#"{"cases": [{
            "id": "case_a", "kind": "tool", "source": "script.R §1",
            "assertions": [{"name": "p_value", "expected": 0.05, "comparator": {"kind": "rel", "tol": 1e-6}}]
        }]}"#;
        let cf = CaseFile::from_json_str("demo.json", json).unwrap();
        cf.assert_assertion("case_a", "p_value", 0.06_f64);
    }

    #[test]
    #[should_panic(expected = "missing actual value for assertion `nuisance_pi`")]
    fn assert_case_fails_when_assertion_is_omitted() {
        let json = r#"{"cases": [{
            "id": "barnard", "kind": "tool", "source": "script.py §1",
            "assertions": [
                {"name": "p_value", "expected": 0.05, "comparator": {"kind": "rel", "tol": 1e-6}},
                {"name": "nuisance_pi", "expected": 0.5, "comparator": {"kind": "abs", "tol": 1e-4}}
            ]
        }]}"#;
        let cf = CaseFile::from_json_str("demo.json", json).unwrap();
        cf.assert_case("barnard", &[("p_value", 0.05_f64.into())]);
    }

    #[test]
    #[should_panic(expected = "duplicate actual value provided for assertion `p_value`")]
    fn assert_case_fails_on_duplicate_actual() {
        let json = r#"{"cases": [{
            "id": "barnard", "kind": "tool", "source": "script.py §1",
            "assertions": [{"name": "p_value", "expected": 0.05, "comparator": {"kind": "rel", "tol": 1e-6}}]
        }]}"#;
        let cf = CaseFile::from_json_str("demo.json", json).unwrap();
        cf.assert_case("barnard", &[("p_value", 0.05_f64.into()), ("p_value", 0.05_f64.into())]);
    }

    #[test]
    #[should_panic(expected = "missing assertion `unknown_field`")]
    fn assert_case_fails_on_unknown_assertion_name() {
        let json = r#"{"cases": [{
            "id": "barnard", "kind": "tool", "source": "script.py §1",
            "assertions": [{"name": "p_value", "expected": 0.05, "comparator": {"kind": "rel", "tol": 1e-6}}]
        }]}"#;
        let cf = CaseFile::from_json_str("demo.json", json).unwrap();
        cf.assert_case("barnard", &[("unknown_field", 0.05_f64.into())]);
    }

    #[test]
    #[should_panic(expected = "nf.json :: inf_case :: pos_inf")]
    fn non_finite_rejects_opposite_sign_infinity() {
        let json = r#"{"cases": [{
            "id": "inf_case", "kind": "exact", "source": "limit",
            "assertions": [{"name": "pos_inf", "expected": {"non_finite": "+Inf"}, "comparator": {"kind": "non_finite"}}]
        }]}"#;
        let cf = CaseFile::from_json_str("nf.json", json).unwrap();
        cf.assert_assertion("inf_case", "pos_inf", f64::NEG_INFINITY);
    }

    #[test]
    #[should_panic(expected = "nf.json :: nan_case :: nan_val")]
    fn non_finite_rejects_finite_when_nan_expected() {
        let json = r#"{"cases": [{
            "id": "nan_case", "kind": "exact", "source": "0/0",
            "assertions": [{"name": "nan_val", "expected": {"non_finite": "NaN"}, "comparator": {"kind": "non_finite"}}]
        }]}"#;
        let cf = CaseFile::from_json_str("nf.json", json).unwrap();
        cf.assert_assertion("nan_case", "nan_val", 0.0_f64);
    }

    #[test]
    #[should_panic(expected = "cmp.json :: lre_case :: value")]
    fn lre_comparator_fails_below_min_digits() {
        let json = r#"{"cases": [{
            "id": "lre_case", "kind": "certified", "source": "NIST",
            "expected": 1.0, "comparator": {"kind": "lre", "min_digits": 12.0}
        }]}"#;
        let cf = CaseFile::from_json_str("cmp.json", json).unwrap();
        cf.assert_single("lre_case", 1.0 + 1e-6);
    }

    #[test]
    #[should_panic(expected = "cmp.json :: ulp_case :: value")]
    fn ulp_comparator_fails_above_max_ulps() {
        let json = r#"{"cases": [{
            "id": "ulp_case", "kind": "exact", "source": "IEEE-754",
            "expected": 1.0, "comparator": {"kind": "ulp", "max_ulps": 2}
        }]}"#;
        let cf = CaseFile::from_json_str("cmp.json", json).unwrap();
        cf.assert_single("ulp_case", 1.0 + 10.0 * f64::EPSILON);
    }

    #[test]
    #[should_panic(expected = "cmp.json :: exact_case :: flag")]
    fn exact_bool_mismatch_panics_with_label() {
        let json = r#"{"cases": [{
            "id": "exact_case", "kind": "regression", "source": "issue #1",
            "assertions": [{"name": "flag", "expected": true, "comparator": {"kind": "exact"}}]
        }]}"#;
        let cf = CaseFile::from_json_str("cmp.json", json).unwrap();
        cf.assert_assertion("exact_case", "flag", false);
    }

    #[test]
    fn supports_all_five_kinds_u64_and_bit_exact_float_roundtrip() {
        let big_u64 = u64::MAX;
        let tricky_f64 = 0.14285714285714285_f64;
        let tiny_f64 = 1.2345678901234567e-307_f64;
        let json = format!(
            r#"{{
                "cases": [
                    {{"id": "k1", "kind": "certified", "source": "NIST StRD", "expected": {tricky_f64:.17}, "comparator": {{"kind": "exact"}}}},
                    {{"id": "k2", "kind": "published", "source": "Textbook p. 42", "expected": {tiny_f64:.17e}, "comparator": {{"kind": "exact"}}}},
                    {{"id": "k3", "kind": "tool", "source": "R 4.6.1", "expected": {big_u64}, "comparator": {{"kind": "exact"}}}},
                    {{"id": "k4", "kind": "exact", "source": "closed form", "expected": -42, "comparator": {{"kind": "exact"}}}},
                    {{"id": "k5", "kind": "regression", "source": "issue #42", "expected": "converged", "comparator": {{"kind": "exact"}}}}
                ]
            }}"#
        );
        let cf = CaseFile::from_json_str("kinds.json", &json).expect("valid");
        assert_eq!(cf.case("k1").unwrap().kind, Kind::Certified);
        assert_eq!(cf.case("k2").unwrap().kind, Kind::Published);
        assert_eq!(cf.case("k3").unwrap().kind, Kind::Tool);
        assert_eq!(cf.case("k4").unwrap().kind, Kind::Exact);
        assert_eq!(cf.case("k5").unwrap().kind, Kind::Regression);

        // Verify bit-exact IEEE-754 float_roundtrip decoding.
        match cf.case("k1").unwrap().single_assertion().unwrap().expected {
            ExpectedValue::Float(v) => assert_eq!(v.to_bits(), tricky_f64.to_bits()),
            ref other => panic!("expected Float, got {other:?}"),
        }
        match cf.case("k2").unwrap().single_assertion().unwrap().expected {
            ExpectedValue::Float(v) => assert_eq!(v.to_bits(), tiny_f64.to_bits()),
            ref other => panic!("expected Float, got {other:?}"),
        }
        assert_exact_u64(&cf.file, "k3", cf.case("k3").unwrap().single_assertion().unwrap(), big_u64);
        assert_exact_i64(&cf.file, "k4", cf.case("k4").unwrap().single_assertion().unwrap(), -42);
        assert_exact_str(&cf.file, "k5", cf.case("k5").unwrap().single_assertion().unwrap(), "converged");
    }

    #[test]
    fn all_committed_oracle_case_files_parse_cleanly() {
        let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("crates/testkit must reside two levels below workspace root");
        let mut parsed = 0usize;
        for crate_dir in ["crates/math", "crates/stats", "crates/fit", "crates/transform", "crates/chart", "crates/engine"] {
            let oracles_dir = workspace_root.join(crate_dir).join("tests/oracles");
            if !oracles_dir.is_dir() {
                continue;
            }
            let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&oracles_dir)
                .expect("read_dir tests/oracles")
                .map(|e| e.expect("dir entry").path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
                .collect();
            paths.sort();
            for path in paths {
                let rel = path.strip_prefix(workspace_root).expect("strip workspace root").to_string_lossy().replace('\\', "/");
                let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"));
                let cf = CaseFile::from_json_str(&rel, &raw).unwrap_or_else(|e| panic!("invalid oracle case file {rel}: {e}"));
                assert!(!cf.cases.is_empty(), "{rel}: expected at least one case");
                parsed += 1;
            }
        }
        assert!(parsed > 0, "expected at least one committed oracle case file in workspace");
    }
}
