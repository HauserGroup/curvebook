use super::{MAX_FORMULA_BYTES, MAX_STRING_LITERAL_BYTES, parse_formula, rewrite_formula_column_refs, rewrite_formula_recoded_level_literals};

#[test]
fn rewrites_bracketed_bare_and_col_refs_preserving_literals_and_info() {
    let map = [("Dose", "Dose (mg/kg)")];
    for (src, exp) in [
        ("[Dose] / [Weight]", Some("[Dose (mg/kg)] / [Weight]")),
        ("= [ Dose ] / [Weight]", Some("= [Dose (mg/kg)] / [Weight]")),
        ("Dose / Weight", Some("[Dose (mg/kg)] / Weight")),
        ("dose * 2", Some("[Dose (mg/kg)] * 2")),
        ("col(\"Dose\") + col('Weight')", Some("col(\"Dose (mg/kg)\") + col('Weight')")),
        (
            "IF([Dose] > 0, \"[Dose] ok\", '[Dose]') + [Dose2] + [dose] + Info([Dose])",
            Some("IF([Dose (mg/kg)] > 0, \"[Dose] ok\", '[Dose]') + [Dose2] + [Dose (mg/kg)] + Info([Dose])"),
        ),
        ("\"[Dose]\" + [Dose_2] + Info([Dose])", None),
    ] {
        assert_eq!(rewrite_formula_column_refs(src, &map).as_deref(), exp);
    }

    // Exact-match precedence: when an unchanged sibling `dose` is also present, `[dose]` is preserved.
    let map_with_sibling = [("Dose", "Conc"), ("dose", "dose")];
    assert_eq!(rewrite_formula_column_refs("[Dose] + [dose]", &map_with_sibling).as_deref(), Some("[Conc] + [dose]"));

    // Ambiguous case-insensitive fallback: when two distinct renames differ only by case, `dOsE` is not rewritten.
    let map_ambiguous = [("Dose", "ConcA"), ("DOSE", "ConcB")];
    assert_eq!(
        rewrite_formula_column_refs("[Dose] + [DOSE] + [dOsE]", &map_ambiguous).as_deref(),
        Some("[ConcA] + [ConcB] + [dOsE]")
    );
}

#[test]
fn simultaneous_swap_and_closing_bracket_titles_parse_cleanly() {
    assert_eq!(rewrite_formula_column_refs("[Dose] / [Weight]", &[("Dose", "Weight"), ("Weight", "Dose")]).as_deref(), Some("[Weight] / [Dose]"));
    let with_bracket = rewrite_formula_column_refs("[Dose] * 2", &[("Dose", "Dose [mg]")]).unwrap();
    assert!(with_bracket == "col(\"Dose [mg]\") * 2" && parse_formula(&with_bracket).is_ok());
}

#[test]
fn aud_04_42_reserved_literals_are_never_rewritten_as_bare_idents() {
    assert_eq!(rewrite_formula_column_refs("=if([X] > 0, true, false) + nan", &[("true", "Flag"), ("false", "Zero"), ("nan", "Missing")]), None);
    assert_eq!(
        rewrite_formula_column_refs("=if([true] > 0, true, col(\"false\"))", &[("true", "Flag"), ("false", "Zero")]).as_deref(),
        Some("=if([Flag] > 0, true, col(\"Zero\"))")
    );
}

#[test]
fn aud_04_02_deep_left_leaning_ast_clone_eq_debug_and_drop_are_iterative() {
    let chain = vec!["1"; 8_191].join("+");
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            let ast = parse_formula(&chain).unwrap();
            let cloned = ast.clone();
            assert_eq!(ast, cloned);
            assert!(format!("{ast:?}").starts_with("Binary { op: Add"));
            drop((cloned, ast));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn aud_04_20_formula_byte_cap_and_string_literal_cap_enforced() {
    assert!(parse_formula(&(" ".repeat(MAX_FORMULA_BYTES + 1) + "1")).is_err());
    assert!(parse_formula(&format!("\"{}\"", "a".repeat(MAX_STRING_LITERAL_BYTES + 1))).is_err());
    assert!(parse_formula(&format!("\"{}\"", "a".repeat(MAX_STRING_LITERAL_BYTES))).is_ok());
}

#[test]
fn countif_with_where_folds_inner_edits_during_case_split_recode() {
    let cols = vec![String::from("Grp")];
    let observed = vec![String::from("Placebo"), String::from("placebo"), String::from("Control")];
    let mappings = vec![(String::from("Placebo"), String::from("Vehicle")), (String::from("Control"), String::from("Ctrl"))];

    let rewritten = rewrite_formula_recoded_level_literals("countif(Grp, \"Placebo\") WHERE Grp == \"Placebo\"", &cols, 0, &observed, &mappings)
        .expect("case-split countif with matching WHERE must rewrite");
    assert_eq!(
        rewritten,
        "((countif(Grp, \"Vehicle\") WHERE (Grp == \"Vehicle\" || Grp == \"placebo\")) + (countif(Grp, \"placebo\") WHERE (Grp == \"Vehicle\" || Grp == \"placebo\")))"
    );
    assert!(parse_formula(&rewritten).is_ok());

    let rewritten_ne = rewrite_formula_recoded_level_literals("countif(Grp, \"Placebo\") WHERE Grp != \"Control\"", &cols, 0, &observed, &mappings)
        .expect("case-split countif with single-target WHERE must rewrite");
    assert_eq!(rewritten_ne, "((countif(Grp, \"Vehicle\") WHERE Grp != \"Ctrl\") + (countif(Grp, \"placebo\") WHERE Grp != \"Ctrl\"))");
    assert!(parse_formula(&rewritten_ne).is_ok());
}
