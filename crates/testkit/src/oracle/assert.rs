//! Runtime actual values and typed oracle assertion helpers.

use std::collections::BTreeSet;

use crate::metrics::{assert_approx_eq, assert_close, assert_lre_at_least, assert_rel_close, assert_ulp_le};

use super::schema::{Assertion, Comparator, ExpectedValue, FloatElement};
use super::validate::CaseFile;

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
        (ExpectedValue::BoolVec(exp), ActualValue::OptBoolVec(act)) => {
            let lifted: Vec<Option<bool>> = exp.iter().copied().map(Some).collect();
            if act != lifted {
                panic!("{label}: exact optional bool vector mismatch: actual={act:?} != expected={lifted:?}");
            }
        }
        (ExpectedValue::OptFloatVec(exp), ActualValue::OptBoolVec(act)) if exp.iter().all(Option::is_none) => {
            let lifted: Vec<Option<bool>> = vec![None; exp.len()];
            if act != lifted {
                panic!("{label}: exact optional bool vector mismatch: actual={act:?} != expected={lifted:?}");
            }
        }
        // Empty FloatVec matches empty IntVec / StringVec / BoolVec / OptBoolVec / FloatMatrix because JSON `[]` has no element type tag.
        (ExpectedValue::FloatVec(exp), ActualValue::IntVec(act)) if exp.is_empty() && act.is_empty() => {}
        (ExpectedValue::FloatVec(exp), ActualValue::StringVec(act)) if exp.is_empty() && act.is_empty() => {}
        (ExpectedValue::FloatVec(exp), ActualValue::BoolVec(act)) if exp.is_empty() && act.is_empty() => {}
        (ExpectedValue::FloatVec(exp), ActualValue::OptBoolVec(act)) if exp.is_empty() && act.is_empty() => {}
        (ExpectedValue::FloatVec(exp), ActualValue::FloatMatrix(act)) if exp.is_empty() && act.is_empty() => {}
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
