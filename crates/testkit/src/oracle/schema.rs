//! Oracle case-file schema types, error definitions, and custom JSON codecs.

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Supported case-file schema version.
pub const ORACLE_SCHEMA_VERSION: u32 = 1;

pub(super) const fn default_schema_version() -> u32 {
    ORACLE_SCHEMA_VERSION
}

pub(super) fn default_json_object() -> Value {
    Value::Object(serde_json::Map::new())
}

/// Typed errors returned when loading, validating, or querying an oracle [`super::CaseFile`].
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

    pub(super) const fn is_numeric_compatible(&self) -> bool {
        matches!(
            self,
            Self::Float(_) | Self::Int(_) | Self::Uint(_) | Self::FloatVec(_) | Self::OptFloatVec(_) | Self::IntVec(_) | Self::FloatMatrix(_)
        )
    }

    pub(super) fn has_ragged_matrix(&self) -> bool {
        if let Self::FloatMatrix(rows) = self
            && let Some((first, rest)) = rows.split_first()
        {
            let width = first.len();
            return rest.iter().any(|r| r.len() != width);
        }
        false
    }

    /// Smallest strictly positive finite magnitude across all numeric elements, or `None` if no
    /// finite nonzero element exists.
    pub(super) fn min_nonzero_abs(&self) -> Option<f64> {
        let mut min_nz: Option<f64> = None;
        let mut visit = |v: f64| {
            let mag = v.abs();
            if mag.is_finite() && mag > 0.0 {
                min_nz = Some(min_nz.map_or(mag, |cur| cur.min(mag)));
            }
        };
        match self {
            Self::Float(v) => visit(*v),
            Self::Int(v) => visit(*v as f64),
            Self::Uint(v) => visit(*v as f64),
            Self::FloatVec(vec) => {
                for elem in vec {
                    if let FloatElement::Finite(v) = *elem {
                        visit(v);
                    }
                }
            }
            Self::OptFloatVec(vec) => {
                for elem in vec.iter().flatten() {
                    if let FloatElement::Finite(v) = *elem {
                        visit(v);
                    }
                }
            }
            Self::IntVec(vec) => {
                for &v in vec {
                    visit(v as f64);
                }
            }
            Self::FloatMatrix(rows) => {
                for row in rows {
                    for elem in row {
                        if let FloatElement::Finite(v) = *elem {
                            visit(v);
                        }
                    }
                }
            }
            Self::NonFinite(_)
            | Self::Bool(_)
            | Self::String(_)
            | Self::Null
            | Self::StringVec(_)
            | Self::BoolVec(_)
            | Self::OptBoolVec(_) => {}
        }
        min_nz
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
    /// Absolute tolerance: `|actual - expected| <= tol` ([`crate::metrics::assert_close`]).
    Abs { tol: f64 },
    /// Expected-relative tolerance: `|actual - expected| <= tol * |expected|` ([`crate::metrics::assert_rel_close`]).
    Rel { tol: f64 },
    /// Combined absolute + max-scaled relative tolerance ([`crate::metrics::assert_approx_eq`]).
    Approx { abs_tol: f64, rel_tol: f64 },
    /// Minimum NIST StRD Log Relative Error digits ([`crate::metrics::assert_lre_at_least`]).
    Lre { min_digits: f64 },
    /// Maximum IEEE-754 ULP distance ([`crate::metrics::assert_ulp_le`]).
    Ulp { max_ulps: u64 },
    /// Exact equality (booleans, integers, strings/enums, null, or exact finite floats).
    Exact,
    /// Explicit non-finite class match (`NaN`, `+Inf`, or `-Inf`).
    NonFinite,
}

const fn is_false(flag: &bool) -> bool {
    !*flag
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
    /// Explicit opt-in allowing `abs_tol >= min_nonzero(|expected|)` for quantities genuinely near
    /// zero (such as theoretical zero contrasts, near-zero log-probabilities `ln(1 - eps)`, or
    /// Monte Carlo gap terms). Left `false` by default so small *P*-values cannot silently accept `0`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_zero_compatible_tol: bool,
    /// Optional human note explaining the tolerance or edge case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// One oracle test case sharing `inputs` and `settings` across one or more [`Assertion`]s.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// Unique identifier within the [`super::CaseFile`].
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
    pub(super) assertion_index: BTreeMap<String, usize>,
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
