//! Unit tests for `param_spellings`.

use super::*;

#[test]
fn all_spelling_tables_have_unique_canonical_snake_case_primary() {
    assert_eq!(ALL.len(), 70);
    for (name, list) in ALL {
        assert!(list.len() >= 2, "{name} should have at least one alias");
        let primary = list[0];
        assert!(!primary.is_empty(), "{name} primary must be non-empty");
        assert!(!primary.chars().any(char::is_uppercase), "{name} primary `{primary}` must be lowercase snake_case");
        for (idx, candidate) in list.iter().enumerate() {
            assert!(list.iter().position(|x| x == candidate) == Some(idx), "{name} contains duplicate spelling `{candidate}`");
        }
    }
}

#[test]
fn context_sensitive_disambiguation_matches_schemas() {
    assert_eq!(canonical_command_param_alias("sheet.rename", &[], None, "new_title"), Some("title"));
    assert_eq!(canonical_command_param_alias("table.importPlateMap", &[], None, "wells"), Some("roles"));
    assert_eq!(canonical_command_param_alias("table.importPlateMap", &["template"], None, "roles"), Some("wells"));
    assert_eq!(canonical_command_param_alias("graph.addAnnotation", &[], Some("shape"), "color"), Some("stroke_color"));
    assert_eq!(canonical_command_param_alias("graph.addAnnotation", &[], Some("line"), "color"), None);
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("pvalue_stack"), "alpha"), Some("threshold"));
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("one_way_anova"), "threshold"), Some("alpha"));
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("cox_ph"), "time_column"), None);
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("kaplan_meier"), "time_column"), Some("mv_time_column"));
    assert_eq!(canonical_batch_input_key("sheetId"), Some("sheet"));
    assert_eq!(canonical_batch_export_key("pdfVersion"), Some("pdf_version"));
    assert_eq!(canonical_batch_command_key("method"), Some("cmd"));
}

#[test]
fn top_level_command_alias_table_has_unique_entries_without_explicit_overlap() {
    let mut seen = std::collections::BTreeSet::new();
    for entry in TOP_LEVEL_COMMAND_ALIASES {
        assert!(!entry.commands.is_empty());
        for &cmd_id in entry.commands {
            assert!(seen.insert(cmd_id), "duplicate command_id `{cmd_id}` in TOP_LEVEL_COMMAND_ALIASES");
            assert!(!is_analysis_family_command(cmd_id), "analysis-family `{cmd_id}` belongs in explicit dispatch");
            assert!(
                !matches!(cmd_id, "graph.addAnnotation" | "table.convertArchetype" | "stats.pvalueStack"),
                "explicit command `{cmd_id}` must not duplicate in TOP_LEVEL_COMMAND_ALIASES"
            );
        }
    }
}

#[test]
fn ancova_manova_competing_risks_and_factorial_preserve_canonical_column_keys() {
    for kind in ["ancova", "general_ancova", "one_way_ancova", "analysis_of_covariance", "stats.ancova", "Ancova"] {
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "group_column"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "response_column"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &["params"], Some(kind), "group_column"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &["params"], Some(kind), "response_column"), None, "kind={kind}");
    }
    for kind in ["manova", "one_way_manova", "multivariate_anova", "stats.manova", "Manova"] {
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "group_column"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &["params"], Some(kind), "group_column"), None, "kind={kind}");
    }
    for kind in ["competing_risks", "competing_risk", "cif", "aalen_johansen", "gray_test", "stats.competing_risks", "CompetingRisks"] {
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "group_column"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "time_column"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "status_column"), None, "kind={kind}");
    }
    for kind in ["two_way_anova", "factorial_anova", "three_way_anova", "FactorialAnova"] {
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "response_column"), None, "kind={kind}");
    }
    // Two-group and Kaplan-Meier comparisons still normalize legacy column aliases to `mv_*`.
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("unpaired_t"), "group_column"), Some("mv_group_column"));
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("unpaired_t"), "response_column"), Some("mv_response_column"));
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("kaplan_meier"), "group_column"), Some("mv_group_column"));
}

#[test]
fn curve_calculus_remove_baseline_and_monte_carlo_preserve_canonical_keys() {
    for kind in [
        "curve_calculus",
        "curve-calculus",
        "smooth_differentiate_integrate",
        "SmoothDifferentiateIntegrate",
        "differentiate",
        "smooth",
        "transform.curve_calculus",
        "transform.CurveCalculus",
        "CurveCalculus",
        "curveCalculus",
        "remove_baseline",
        "remove-baseline",
        "RemoveBaseline",
        "removeBaseline",
        "baseline",
        "Baseline",
        "transform.remove_baseline",
        "transform.RemoveBaseline",
    ] {
        assert_eq!(canonical_command_param_alias("transform.run", &[], Some(kind), "operation"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("transform.run", &[], Some(kind), "preset"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &["params"], Some(kind), "operation"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &["params"], Some(kind), "preset"), None, "kind={kind}");
    }
    assert_eq!(canonical_command_param_alias("transform.run", &[], Some("math"), "operation"), Some("y_transform"));
    assert_eq!(canonical_command_param_alias("transform.run", &[], Some("math"), "preset"), Some("y_transform"));

    for kind in [
        "monte_carlo",
        "monte-carlo",
        "MonteCarlo",
        "monte_carlo_simulation",
        "monte-carlo-simulation",
        "MonteCarloSimulation",
        "monteCarloSimulation",
        "stats.monte_carlo",
        "stats.MonteCarlo",
        "transform.monte_carlo",
    ] {
        assert_eq!(canonical_command_param_alias("stats.run", &[], Some(kind), "iterations"), None, "kind={kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &["params"], Some(kind), "iterations"), None, "kind={kind}");
    }
    assert_eq!(canonical_command_param_alias("stats.run", &[], Some("mice"), "iterations"), Some("max_iters"));
}

#[test]
fn analysis_update_params_without_kind_preserves_ambiguous_canonical_keys() {
    // When `analysis.updateParams` omits `kind`, `operation`, `preset`, and `iterations`
    // must remain untouched at both root (`&[]`) and nested `&["params"]` paths.
    for path in [&[][..], &["params"][..]] {
        for key in ["operation", "preset", "iterations"] {
            assert_eq!(canonical_command_param_alias("analysis.updateParams", path, None, key), None, "path={path:?}, key={key}");
        }
    }
    // Unambiguous aliases still normalize on `analysis.updateParams` without `kind`.
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], None, "patch"), Some("params"));
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], None, "deming_model_ii"), Some("deming"));
    // Explicit `kind` on `analysis.updateParams` still applies kind-scoped rewrites.
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], Some("math"), "operation"), Some("y_transform"));
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], Some("math"), "preset"), Some("y_transform"));
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], Some("mice"), "iterations"), Some("max_iters"));
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], Some("RemoveBaseline"), "operation"), None);
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], Some("CurveCalculus"), "operation"), None);
    assert_eq!(canonical_command_param_alias("analysis.updateParams", &[], Some("MonteCarloSimulation"), "iterations"), None);
}
