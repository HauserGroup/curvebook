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
    let top_level = r#"{"unknown_top": 1, "cases": [{"id": "a", "kind": "exact", "source": "s", "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
    assert!(matches!(CaseFile::from_json_str("f.json", top_level), Err(OracleError::Parse { .. })));

    let case_level = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "extra": true, "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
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
    let bad_nf =
        r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": {"non_finite": "Infinity"}, "comparator": {"kind": "non_finite"}}]}"#;
    assert!(matches!(CaseFile::from_json_str("f.json", bad_nf), Err(OracleError::Parse { .. })));

    // Incompatible comparator (abs on bool)
    let bad_cmp = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": true, "comparator": {"kind": "abs", "tol": 1e-6}}]}"#;
    assert!(matches!(CaseFile::from_json_str("f.json", bad_cmp), Err(OracleError::IncompatibleComparator { .. })));

    // Incompatible comparator (non_finite on finite number)
    let bad_nf_cmp = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": 1.0, "comparator": {"kind": "non_finite"}}]}"#;
    assert!(matches!(CaseFile::from_json_str("f.json", bad_nf_cmp), Err(OracleError::IncompatibleComparator { .. })));

    // Ragged matrix
    let ragged =
        r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "expected": [[1.0, 2.0], [3.0]], "comparator": {"kind": "abs", "tol": 1e-6}}]}"#;
    assert!(matches!(CaseFile::from_json_str("f.json", ragged), Err(OracleError::RaggedMatrix { .. })));

    // Non-object inputs
    let bad_in = r#"{"cases": [{"id": "a", "kind": "exact", "source": "s", "inputs": [1, 2], "expected": 1.0, "comparator": {"kind": "exact"}}]}"#;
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

#[test]
fn single_assertion_case_accepts_null_expected_and_rejects_ambiguous_null() {
    let json = r#"{"cases": [{
        "id": "null_single",
        "kind": "exact",
        "source": "analytical",
        "expected": null,
        "comparator": { "kind": "exact" }
    }]}"#;
    let cf = CaseFile::from_json_str("null.json", json).expect("single-assertion null case must parse");
    cf.assert_single("null_single", ActualValue::Null);
    cf.assert_single("null_single", Option::<f64>::None);

    let ambig = r#"{"cases": [{
        "id": "ambig_null",
        "kind": "exact",
        "source": "analytical",
        "expected": null,
        "assertions": [{ "name": "x", "expected": null, "comparator": { "kind": "exact" } }]
    }]}"#;
    assert!(matches!(CaseFile::from_json_str("null.json", ambig), Err(OracleError::AmbiguousAssertions { .. })));
}

#[test]
fn assert_assertion_bridges_opt_bool_vec_and_empty_float_matrix() {
    let json = r#"{"cases": [{
        "id": "bridging",
        "kind": "exact",
        "source": "bridging test",
        "assertions": [
            { "name": "empty_opt_bool", "expected": [], "comparator": { "kind": "exact" } },
            { "name": "empty_matrix", "expected": [], "comparator": { "kind": "abs", "tol": 1e-12 } },
            { "name": "all_null_opt_bool", "expected": [null, null], "comparator": { "kind": "exact" } },
            { "name": "all_some_opt_bool", "expected": [true, false], "comparator": { "kind": "exact" } }
        ]
    }]}"#;
    let cf = CaseFile::from_json_str("bridge.json", json).expect("valid bridging case");
    cf.assert_assertion("bridging", "empty_opt_bool", ActualValue::OptBoolVec(Vec::new()));
    cf.assert_assertion("bridging", "empty_matrix", ActualValue::FloatMatrix(Vec::new()));
    cf.assert_assertion("bridging", "all_null_opt_bool", ActualValue::OptBoolVec(vec![None, None]));
    cf.assert_assertion("bridging", "all_some_opt_bool", ActualValue::OptBoolVec(vec![Some(true), Some(false)]));
}

#[test]
#[should_panic(expected = "bridge.json :: mismatch :: all_null_opt_bool")]
fn assert_assertion_all_null_opt_bool_vec_rejects_some_bool() {
    let json = r#"{"cases": [{
        "id": "mismatch",
        "kind": "exact",
        "source": "bridging test",
        "assertions": [
            { "name": "all_null_opt_bool", "expected": [null, null], "comparator": { "kind": "exact" } }
        ]
    }]}"#;
    let cf = CaseFile::from_json_str("bridge.json", json).unwrap();
    cf.assert_assertion("mismatch", "all_null_opt_bool", ActualValue::OptBoolVec(vec![None, Some(true)]));
}

#[test]
#[should_panic(expected = "bridge.json :: mismatch :: all_some_opt_bool")]
fn assert_assertion_bool_vec_to_opt_bool_vec_rejects_none() {
    let json = r#"{"cases": [{
        "id": "mismatch",
        "kind": "exact",
        "source": "bridging test",
        "assertions": [
            { "name": "all_some_opt_bool", "expected": [true, false], "comparator": { "kind": "exact" } }
        ]
    }]}"#;
    let cf = CaseFile::from_json_str("bridge.json", json).unwrap();
    cf.assert_assertion("mismatch", "all_some_opt_bool", ActualValue::OptBoolVec(vec![Some(true), None]));
}

#[test]
fn cb1952_loader_rejects_abs_tol_that_accepts_zero_unless_explicitly_marked() {
    let bad_approx = r#"{"cases": [{
        "id": "small_p",
        "kind": "tool",
        "source": "synthetic",
        "assertions": [
            { "name": "p_value", "expected": 2.7e-20, "comparator": { "kind": "approx", "abs_tol": 1e-12, "rel_tol": 1e-3 } }
        ]
    }]}"#;
    let err = CaseFile::from_json_str("p.json", bad_approx).expect_err("abs_tol >= |expected| must fail");
    assert!(matches!(err, OracleError::InvalidTolerance { .. }), "got {err:?}");

    let bad_vec = r#"{"cases": [{
        "id": "vec_p",
        "kind": "tool",
        "source": "synthetic",
        "assertions": [
            { "name": "p_vec", "expected": [0.5, 1e-15], "comparator": { "kind": "abs", "tol": 1e-10 } }
        ]
    }]}"#;
    assert!(matches!(CaseFile::from_json_str("v.json", bad_vec), Err(OracleError::InvalidTolerance { .. })));

    // Switching to abs_tol: 0 or rel comparator loads cleanly and rejects 0.0.
    let good_rel = r#"{"cases": [{
        "id": "small_p",
        "kind": "tool",
        "source": "synthetic",
        "assertions": [
            { "name": "p_value", "expected": 2.7e-20, "comparator": { "kind": "rel", "tol": 1e-3 } },
            { "name": "p_approx_zero_abs", "expected": 2.7e-20, "comparator": { "kind": "approx", "abs_tol": 0.0, "rel_tol": 1e-3 } },
            { "name": "near_zero_diff", "expected": 1.65e-15, "comparator": { "kind": "abs", "tol": 1e-12 }, "allow_zero_compatible_tol": true }
        ]
    }]}"#;
    let cf = CaseFile::from_json_str("ok.json", good_rel).expect("rel, abs_tol=0, and opted-in near-zero should load");
    cf.assert_assertion("small_p", "p_value", 2.7e-20);
    cf.assert_assertion("small_p", "p_approx_zero_abs", 2.7e-20);
    cf.assert_assertion("small_p", "near_zero_diff", 0.0);
}
