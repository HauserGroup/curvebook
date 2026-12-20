use super::*;
use crate::library::list_builtin_equations;

#[test]
fn number_formatting_avoids_neg_zero_and_uses_clean_decimals_or_sci() {
    assert_eq!(format_number_sig_figs(0.0, 4), "0");
    assert_eq!(format_number_sig_figs(-0.0, 4), "0");
    assert_eq!(format_number_sig_figs(f64::NAN, 4), "\\text{NaN}");
    assert_eq!(format_number_sig_figs(f64::INFINITY, 4), "\\infty");
    assert_eq!(format_number_sig_figs(f64::NEG_INFINITY, 4), "-\\infty");
    assert_eq!(format_number_sig_figs(12.345, 3), "12.3");
    assert_eq!(format_number_sig_figs(2.500, 4), "2.5");
    assert_eq!(format_number_sig_figs(100.0, 3), "100");
    assert_eq!(format_number_sig_figs(0.0001234, 3), "0.000123");
    assert_eq!(format_number_sig_figs(0.00001234, 3), "1.23 \\times 10^{-5}");
    assert_eq!(format_number_sig_figs(-0.00001234, 3), "-1.23 \\times 10^{-5}");
    assert_eq!(format_number_sig_figs(1_234_567.0, 4), "1.235 \\times 10^{6}");
    assert_eq!(format_number_sig_figs(9.999, 2), "10");
}

#[test]
fn polynomial_formatting_symbolic_and_substituted_normalizes_signs() {
    assert_eq!(format_polynomial_equation_tex(1, false, &[], false, 4), "Y = \\text{Slope} \\cdot X + \\text{Intercept}");
    assert_eq!(format_polynomial_equation_tex(1, true, &[], false, 4), "Y = \\text{Slope} \\cdot X");
    assert_eq!(
        format_polynomial_equation_tex(1, false, &[("Slope".into(), -2.5), ("YIntercept".into(), -1.25)], true, 4,),
        "Y = -2.5 \\cdot X - 1.25"
    );
    assert_eq!(format_polynomial_equation_tex(2, false, &[], false, 4), "Y = b_0 + b_1 \\cdot X + b_2 \\cdot X^2");
    assert_eq!(
        format_polynomial_equation_tex(3, false, &[("b0".into(), 1.5), ("b1".into(), -2.5), ("b2".into(), -0.25), ("b3".into(), 4.0)], true, 4,),
        "Y = 1.5 - 2.5 \\cdot X - 0.25 \\cdot X^2 + 4 \\cdot X^3"
    );
}

#[test]
fn canonical_landmark_equations_match_publication_tex() {
    let mm = format_model_equation_tex("michaelis_menten", None, &[], false, 4);
    assert_eq!(mm, "Y = \\frac{V_{\\max} \\cdot X}{K_m + X}");

    let mm_sub = format_model_equation_tex("michaelis_menten", None, &[("Vmax".into(), 120.0), ("Km".into(), 4.5)], true, 4);
    assert_eq!(mm_sub, "Y = \\frac{120 \\cdot X}{4.5 + X}");

    let hill = format_model_equation_tex("allosteric_sigmoidal_kinetics", None, &[], false, 4);
    assert_eq!(hill, "Y = \\frac{V_{\\max} \\cdot X^{h}}{K_{\\text{half}}^{h} + X^{h}}");

    let bind = format_model_equation_tex("one_site_specific_binding", None, &[], false, 4);
    assert_eq!(bind, "Y = \\frac{B_{\\max} \\cdot X}{K_d + X}");

    let lq = format_model_equation_tex("linear_quadratic_survival", None, &[], false, 4);
    assert_eq!(lq, "Y = \\exp(-(\\alpha \\cdot D + \\beta \\cdot D^2))");

    let nelson = format_model_equation_tex("nist_nelson", None, &[("b1".into(), 2.59), ("b2".into(), -1.75), ("b3".into(), -0.02)], true, 4);
    assert_eq!(nelson, "Y = 2.59 + 1.75 \\cdot X_1 \\cdot \\exp(0.02 \\cdot X_2)");
}

fn has_balanced_braces(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

#[test]
fn every_builtin_equation_formats_cleanly_in_symbolic_and_substituted_modes() {
    let catalog = list_builtin_equations();
    assert!(catalog.len() >= 117, "expected >= 117 built-ins, got {}", catalog.len());

    let mut missing_params = Vec::new();
    for entry in &catalog {
        let sym = format_model_equation_tex(&entry.id, None, &[], false, 4);
        assert!(!sym.is_empty(), "empty symbolic output for {}", entry.id);
        assert!(sym.contains('='), "missing '=' in symbolic output for {}: {sym}", entry.id);
        assert!(has_balanced_braces(&sym), "unbalanced braces in symbolic {}: {sym}", entry.id);
        assert!(!sym.contains("+ -"), "sign artifact '+ -' in symbolic {}: {sym}", entry.id);
        assert!(!sym.contains("- -"), "sign artifact '- -' in symbolic {}: {sym}", entry.id);
        assert!(!sym.starts_with("Y = f(X;"), "hit unknown fallback for built-in {}: {sym}", entry.id);
        assert!(!sym.starts_with("Y = f_{"), "hit empty unknown fallback for built-in {}: {sym}", entry.id);

        let pos_params: Vec<(String, f64)> = entry.param_names.iter().enumerate().map(|(i, p)| (p.clone(), 11.13 + (i as f64) * 3.17)).collect();
        let pos = format_model_equation_tex(&entry.id, None, &pos_params, true, 4);
        assert!(!pos.is_empty() && pos.contains('='), "bad pos substituted {}: {pos}", entry.id);
        assert!(has_balanced_braces(&pos), "unbalanced braces in pos {}: {pos}", entry.id);
        assert!(!pos.contains("+ -") && !pos.contains("- -"), "sign artifact in pos {}: {pos}", entry.id);
        assert!(!pos.contains("NaN"), "NaN in pos {}: {pos}", entry.id);

        if entry.id != "motulsky_mahan_kinetics" {
            for (pname, pval) in &pos_params {
                let needle = format_number_sig_figs(*pval, 4);
                if !pos.contains(&needle) {
                    missing_params.push(format!("{}: param `{pname}` ({needle}) not in `{pos}` (all params: {:?})", entry.id, entry.param_names));
                }
            }
        }

        let neg_params: Vec<(String, f64)> = entry.param_names.iter().enumerate().map(|(i, p)| (p.clone(), -(1.25 + (i as f64) * 0.5))).collect();
        let neg = format_model_equation_tex(&entry.id, None, &neg_params, true, 4);
        assert!(!neg.is_empty() && neg.contains('='), "bad neg substituted {}: {neg}", entry.id);
        assert!(has_balanced_braces(&neg), "unbalanced braces in neg {}: {neg}", entry.id);
        assert!(!neg.contains("+ -") && !neg.contains("- -") && !neg.contains("--"), "sign artifact in neg {}: {neg}", entry.id);
        assert!(!neg.contains("NaN"), "NaN in neg {}: {neg}", entry.id);
    }
    assert!(missing_params.is_empty(), "missing parameter substitutions:\n{}", missing_params.join("\n"));
}

#[test]
fn custom_dsl_parses_and_substitutes_cleanly() {
    let dsl = "# custom enzyme model\nY = (Vmax * X) / (Km + X)\n[InitialValues]\nVmax = 100\n";
    let sym = format_model_equation_tex("custom_dsl", Some(dsl), &[], false, 4);
    assert_eq!(sym, "Y = \\frac{\\text{Vmax} \\cdot X}{\\text{Km} + X}");

    let sub = format_model_equation_tex(
        "custom_dsl",
        Some("Y = a * exp(-k * X) + b"),
        &[("a".into(), 5.5), ("k".into(), -0.25), ("b".into(), -3.0)],
        true,
        4,
    );
    assert_eq!(sub, "Y = 5.5 \\cdot \\exp(0.25 \\cdot X) - 3");

    let boundary = format_model_equation_tex(
        "custom_dsl",
        Some("<A> Y = sqrt(Km^2 + K * X) + log10(K) - ln(X) ; inline comment"),
        &[("K".into(), 2.0), ("Km".into(), 5.0)],
        true,
        4,
    );
    assert_eq!(boundary, "Y = \\sqrt{5^{2} + 2 \\cdot X} + \\log(2) - \\ln(X)");

    let exp10_eq = format_model_equation_tex("custom_dsl", Some("Y = exp10(a - b * X)"), &[], false, 4);
    assert_eq!(exp10_eq, "Y = 10^{a - b \\cdot X}");

    // Aliases resolve cleanly.
    assert_eq!(format_model_equation_tex("4pl", None, &[], false, 4), format_model_equation_tex("log_agonist_vs_response_4pl", None, &[], false, 4));
    assert_eq!(format_model_equation_tex("boxbod", None, &[], false, 4), format_model_equation_tex("nist_boxbod", None, &[], false, 4));
    assert_eq!(format_model_equation_tex("quadratic", None, &[], false, 4), "Y = b_0 + b_1 \\cdot X + b_2 \\cdot X^2");

    let fb = format_model_equation_tex("totally_unknown_id", None, &[("k1".into(), 2.5), ("k2".into(), -1.0)], true, 4);
    assert_eq!(fb, "Y = f(X; \\text{k1} = 2.5, \\text{k2} = -1)");

    let fb_empty = format_model_equation_tex("totally_unknown_id", None, &[], false, 4);
    assert_eq!(fb_empty, "Y = f_{\\text{totally\\_unknown\\_id}}(X)");
}

#[test]
fn greek_parameters_fractional_exponents_and_operators_format_for_2d_math() {
    let greek_dsl = "Y = Delta * exp(-theta * X / tau_fast) + alpha_1 * sin(kappa * X + phi) + Omega";
    let sym = format_model_equation_tex("custom_dsl", Some(greek_dsl), &[], false, 4);
    assert_eq!(
        sym,
        "Y = \\Delta \\cdot \\exp(-\\frac{\\theta \\cdot X}{\\tau_{\\text{fast}}}) + \\alpha_{1} \\cdot \\sin(\\kappa \\cdot X + \\phi) + \\Omega"
    );

    let sub = format_model_equation_tex(
        "custom_dsl",
        Some(greek_dsl),
        &[("Delta".into(), 12.5), ("theta".into(), 2.0), ("tau_fast".into(), 4.0), ("Omega".into(), -1.5)],
        true,
        4,
    );
    assert!(sub.contains("12.5 \\cdot \\exp(-\\frac{2 \\cdot X}{4})"), "sub={sub}");
    assert!(sub.contains("- 1.5"), "sub={sub}");

    let frac_pow = format_model_equation_tex("custom_dsl", Some("Y = A * (X / t_e)^(-1 / beta) + erf(gamma * X)"), &[], false, 4);
    assert_eq!(frac_pow, "Y = A \\cdot (\\frac{X}{t_{e}})^{-\\frac{1}{\\beta}} + \\erf(\\gamma \\cdot X)");

    let misra1c = format_model_equation_tex("nist_misra1c", None, &[], false, 4);
    assert_eq!(misra1c, "Y = b_1 \\cdot (1 - (1 + 2 \\cdot b_2 \\cdot X)^{-\\frac{1}{2}})");
    let rat43 = format_model_equation_tex("nist_rat43", None, &[], false, 4);
    assert_eq!(rat43, "Y = \\frac{b_1}{(1 + \\exp(b_2 - b_3 \\cdot X))^{\\frac{1}{b_4}}}");
    let roszman = format_model_equation_tex("nist_roszman1", None, &[], false, 4);
    assert_eq!(roszman, "Y = b_1 - b_2 \\cdot X - \\frac{\\arctan(\\frac{b_3}{X - b_4})}{\\pi}");
}

#[test]
fn rv23_and_rv24_tex_text_escapes_and_mul_unary_signs() {
    assert_eq!(escape_tex_text(r"a<b\c>d*e"), r"a\textless{}b\textbackslash{}c\textgreater{}d\*e");
    assert_eq!(normalize_tex_signs(r"a \cdot -3"), r"a \cdot -3");
    assert_eq!(normalize_tex_signs(r"a \cdot - 3"), r"a \cdot -3");
    assert_eq!(normalize_tex_signs(r"a \times -3"), r"a \times -3");
    assert_eq!(normalize_tex_signs(r"a \cdot +X"), r"a \cdot X");
    assert_eq!(normalize_tex_signs(r"t - 3"), r"t - 3");
    assert_eq!(normalize_tex_signs(r"s - 3"), r"s - 3");
}

#[test]
fn custom_dsl_ode_sci_literals_and_unary_pow_precedence_match_dsl_parser() {
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y0 = A0\ndY/dt = -k * Y"), &[], false, 4), "\\frac{dY}{dt} = -k \\cdot Y");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y' = -k * Y"), &[("k".into(), 0.25)], true, 4), "Y' = -0.25 \\cdot Y");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = 1.25e-5 * X + 0.5"), &[], false, 4), "Y = 1.25 \\times 10^{-5} \\cdot X + 0.5");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = 2^-3^2 + X^-2"), &[], false, 4), "Y = 2^{-3^{2}} + X^{-2}");
}

#[test]
fn custom_dsl_enforces_cumulative_dataset_index_cap() {
    // DA-04-01 regression: cumulative dataset indices across lines are capped at MAX_TOTAL_DATASET_INDICES (50_000).
    let within_cap = "<0:9999>Y=X\n".repeat(5);
    assert_eq!(format_model_equation_tex("custom_dsl", Some(&within_cap), &[], false, 4), "Y = X");

    let over_cap = "<0:9999>Y=X\n".repeat(6);
    assert_eq!(format_model_equation_tex("custom_dsl", Some(&over_cap), &[], false, 4), "Y = f(X)");
}

#[test]
fn custom_dsl_left_nested_powers_parenthesize_outer_base() {
    // DA-04-03 regression: left-nested powers whose inner base starts with `(` must not emit double superscripts.
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = ((a + b)^2)^3"), &[], false, 4), "Y = ((a + b)^{2})^{3}");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = ((-a)^b)^c"), &[], false, 4), "Y = ((-a)^{b})^{c}");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = (a^b)^c"), &[], false, 4), "Y = (a^{b})^{c}");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = pow(a + b, 2)^3"), &[], false, 4), "Y = ((a + b)^{2})^{3}");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = exp10(X)^2"), &[], false, 4), "Y = (10^{X})^{2}");
    // Single-level parenthesized base stays cleanly unwrapped (no double parens).
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = (a + b)^2"), &[], false, 4), "Y = (a + b)^{2}");
}

#[test]
fn gap_01_01_and_02_fallback_escapes_chained_carets_html_and_unmatched_delims() {
    // Exceeds DSL MAX_PARSE_DEPTH (128), so formatting enters `fallback_custom_dsl_tex`.
    let chained = format!("Y = X{}", "^2".repeat(150));
    let tex_chained = format_model_equation_tex("custom_dsl", Some(&chained), &[], false, 4);
    assert!(tex_chained.contains("\\^"), "excessive fallback carets must be escaped: {tex_chained}");

    let short_chain = format_model_equation_tex("custom_dsl", Some("Y = X^2^3 @ 1"), &[], false, 4);
    assert!(short_chain.contains("\\^"), "chained fallback caret must be escaped: {short_chain}");

    let unmatched = format_model_equation_tex("custom_dsl", Some("Y = ((([|(|(<b>x"), &[], false, 4);
    assert!(unmatched.contains("\\(") && unmatched.contains("\\[") && unmatched.contains("\\text{|}"), "got: {unmatched}");
    assert!(unmatched.contains("\\textless{}") && unmatched.contains("\\textgreater{}"), "got: {unmatched}");
    assert!(!unmatched.contains("<b>"), "got: {unmatched}");
}

#[test]
fn every_builtin_model_provides_own_tex_template() {
    let ctx = TexEquationCtx { params: &[], data_set_index: None, substituted: false, sig_figs: 4 };
    for entry in crate::library::list_builtin_equations() {
        let model = crate::library::get_builtin_model(&entry.id).expect("catalog entry must resolve");
        let tex = model.format_tex(&ctx);
        assert!(tex.as_deref().is_some_and(|s| !s.trim().is_empty()), "built-in model `{}` must implement format_tex", entry.id);
    }
}

#[test]
fn multi_branch_global_models_format_per_dataset_and_combined_equations() {
    // HV-465: OneSiteTotalAndNsGlobal & TwoSiteTotalAndNsGlobal respect data_set_index().
    let ctx_none = TexEquationCtx { params: &[], data_set_index: None, substituted: false, sig_figs: 4 };
    let ctx_ds0 = TexEquationCtx { params: &[], data_set_index: Some(0), substituted: false, sig_figs: 4 };
    let ctx_ds1 = TexEquationCtx { params: &[], data_set_index: Some(1), substituted: false, sig_figs: 4 };
    assert_eq!((ctx_none.data_set_index(), ctx_ds0.data_set_index(), ctx_ds1.data_set_index()), (None, Some(0), Some(1)));

    for id in ["one_site_total_and_ns_global", "two_site_total_and_ns_global"] {
        let total = format_model_equation_tex_for_dataset(id, None, &[], Some(0), false, 4);
        assert!(total.contains("B_{\\max"), "{id} ds0 must show Total equation: {total}");
        let ns_sym = format_model_equation_tex_for_dataset(id, None, &[], Some(1), false, 4);
        assert_eq!(ns_sym, "Y = \\text{NS} \\cdot X + \\text{Background}", "{id} ds1 symbolic mismatch");
        let ns_sub = format_model_equation_tex_for_dataset(
            id,
            None,
            &[("NS".into(), 0.05), ("Background".into(), 12.0), ("Bmax".into(), 500.0), ("BmaxHi".into(), 300.0)],
            Some(2),
            true,
            4,
        );
        assert_eq!(ns_sub, "Y = 0.05 \\cdot X + 12", "{id} ds2 substituted must omit specific binding terms");
    }

    // HV-434: Ec50ShiftRatio renders both Control & Shifted when dataset is None, and single branch per dataset.
    for id in ["ec50_shift_ratio_log", "ec50_shift_ratio_conc"] {
        let both = format_model_equation_tex_for_dataset(id, None, &[], None, false, 4);
        assert!(both.contains("Y_{\\text{ctrl}}") && both.contains("Y_{\\text{shifted}}"), "{id} combined: {both}");
        let ds0 = format_model_equation_tex_for_dataset(id, None, &[], Some(0), false, 4);
        assert!(!ds0.contains("Ratio"), "{id} control ds0 must omit EC50Ratio: {ds0}");
        let ds1 = format_model_equation_tex_for_dataset(id, None, &[], Some(1), false, 4);
        assert!(ds1.contains("Ratio"), "{id} shifted ds1 must include EC50Ratio: {ds1}");
    }
}

#[test]
fn subtraction_avoids_double_parens_and_richards_parenthesizes_scientific_s_denom() {
    // HV-466(a): no double-parenthesized RHS on `a - (b ± c)`.
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = a - (b + c)"), &[], false, 4), "Y = a - (b + c)");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = a - (b - c)"), &[], false, 4), "Y = a - (b - c)");
    assert_eq!(format_model_equation_tex("custom_dsl", Some("Y = (a - b) - c"), &[], false, 4), "Y = a - b - c");

    // HV-466(b): RichardsFivePl wraps scientific-notation S in `1 / (5 \times 10^{-5})`.
    let log_params = [("Bottom".into(), 0.0), ("Top".into(), 100.0), ("LogEC50".into(), -7.0), ("HillSlope".into(), 1.0), ("S".into(), 5e-5)];
    let log_tex = format_model_equation_tex("log_agonist_vs_response_5pl", None, &log_params, true, 4);
    assert!(log_tex.contains("2^{1 / (5 \\times 10^{-5})}"), "log 5PL must wrap scientific S denom: {log_tex}");

    let conc_params = [("Bottom".into(), 0.0), ("Top".into(), 100.0), ("EC50".into(), 1e-7), ("HillSlope".into(), 1.0), ("S".into(), 5e-5)];
    let conc_tex = format_model_equation_tex("agonist_vs_response_5pl", None, &conc_params, true, 4);
    assert!(conc_tex.contains("2^{1 / (5 \\times 10^{-5})}"), "conc 5PL must wrap scientific S denom: {conc_tex}");
}

#[test]
fn motulsky_mahan_format_tex_avoids_ks_cancellation_when_ks_much_smaller_than_kf() {
    // HV-467: slow-off-rate competitor kinetics where K_S ~ 1e-20 << K_F ~ 1.0.
    // Naive `0.5 * (ka + kb - disc)` cancels to 0.0 and drops to symbolic `K_F, K_S`.
    let params = [
        ("Bmax".into(), 100.0),
        ("kon1".into(), 1e8),
        ("koff1".into(), 1e-20),
        ("kon2".into(), 1e6),
        ("koff2".into(), 1e-20),
        ("L".into(), 1e-8),
        ("I".into(), 1e-26),
    ];
    let tex = format_model_equation_tex("motulsky_mahan_kinetics", None, &params, true, 4);
    assert!(!tex.contains("K_F") && !tex.contains("K_S"), "must substitute numerical K_F and K_S: {tex}");
    assert!(tex.contains("1 \\times 10^{-20}"), "cancellation-free K_S must format as 1e-20: {tex}");
}
