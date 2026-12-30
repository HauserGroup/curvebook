//! ANOVA commands run the design, model and correction they were asked for, and say what ran.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_engine::methods_report::{ReportScope, generate_methods_report_with_scope};

use crate::prelude::*;

/// Six subjects (rows) measured under three conditions (columns).
const SUBJECTS: [[f64; 3]; 6] =
    [[10.0, 11.8, 13.1], [18.9, 20.1, 21.8], [27.0, 28.4, 29.2], [34.2, 36.0, 37.4], [42.6, 43.7, 45.5], [50.1, 51.7, 53.3]];

fn column_session(hint: ColumnDesignHint, columns: usize) -> Session {
    let mut table = ColumnTable::new(hint, columns, SUBJECTS.len()).unwrap();
    for (c, data_set) in table.data_sets.iter_mut().enumerate() {
        for (r, row) in SUBJECTS.iter().enumerate() {
            data_set.cells[r][0] = Cell::number(row[c]);
        }
    }
    session_with("Columns", vec![DataSheet::new("d", "D", TableArchetype::Column(table)).unwrap()])
}

/// A complete 2 x 2 x 3 table of three subjects per cell with a clear A x B interaction.
fn grouped_session(value: impl Fn(usize, usize, usize) -> f64) -> Session {
    let mut table = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 3).unwrap();
    table.row_factor_title = String::from("Time");
    table.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Vehicle"), String::from("Compound")],
        factor_2_name: String::from("Dose"),
        factor_2_levels: [String::from("Low"), String::from("High")],
    });
    for (c, data_set) in table.data_sets.iter_mut().enumerate() {
        for (r, row) in data_set.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(value(c, r, s));
            }
        }
    }
    session_with("Grouped", vec![DataSheet::new("d", "D", TableArchetype::Grouped(table)).unwrap()])
}

fn varied(c: usize, r: usize, s: usize) -> f64 {
    let (a, b, noise) = (c / 2, c % 2, ((s * 7 + c * 5 + r * r * 3 + c * r * s) % 11) as f64 * 0.19);
    10.0 + 4.2 * a as f64 + 2.5 * b as f64 + 3.1 * r as f64 + 1.3 * (a * b) as f64 + 0.8 * s as f64 + noise
}

fn run(s: &mut Session, extra: Value) -> CommandOutcome {
    let mut params = json!({ "source_sheet_id": "d", "sheet_id": "r" });
    params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    if s.document().result_sheet(&SheetId::new("r")).is_some() {
        ok_cmd(s, "sheet.delete", json!({ "sheet_id": "r" }));
    }
    ok_cmd(s, "stats.run", params)
}

fn factorial(s: &Session) -> FactorialAnovaSpec {
    let AnalysisKind::FactorialAnova(spec) = &rs(s, "r").analysis.kind else { panic!("factorial ANOVA expected") };
    spec.clone()
}

fn terms(s: &Session) -> Vec<String> {
    rs(s, "r").scalars.iter().filter_map(|sc| sc.key.strip_suffix(": F")).map(String::from).collect()
}

fn numbers(s: &Session) -> Vec<(String, f64)> {
    rs(s, "r").scalars.iter().map(|sc| (sc.key.clone(), sc.value)).collect()
}

fn is_reml(s: &Session) -> bool {
    rs(s, "r").tabs.iter().any(|t| t.id == "mixed-reml")
}

fn methods(s: &Session) -> String {
    generate_methods_report_with_scope(s.document(), &SheetId::new("r"), ReportFormat::PlainText, ReportScope::Methods).unwrap()
}

#[test]
fn matched_columns_get_a_matched_test_or_a_warning() {
    let method = |s: &Session| match &rs(s, "r").analysis.kind {
        AnalysisKind::OneWayAnova(spec) => spec.method,
        other => panic!("one-way ANOVA expected: {other:?}"),
    };
    let warned = |out: &CommandOutcome| out.warnings.iter().filter(|w| w.contains("marked as matched")).cloned().collect::<Vec<_>>();
    let mut matched = column_session(ColumnDesignHint::PairedRepeatedMeasures, 3);
    let mut unmatched = column_session(ColumnDesignHint::UnpairedReplicates, 3);

    // Without a named test the table decides.
    let out = run(&mut matched, json!({}));
    assert_eq!((method(&matched), warned(&out)), (OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }, vec![]));
    let out = run(&mut unmatched, json!({}));
    assert_eq!((method(&unmatched), warned(&out)), (OneWayMethod::WelchAnova, vec![]));

    // A named test runs as named, and says so when it ignores the matching.
    for (kind, better) in [
        ("one_way_anova", Some("rm_one_way_anova")),
        ("ordinary_one_way_anova", Some("rm_one_way_anova")),
        ("kruskal_wallis", Some("friedman")),
        ("lognormal_welch_anova", Some("lognormal_rm_anova")),
        ("rm_one_way_anova", None),
        ("friedman", None),
        ("descriptive_stats", None),
    ] {
        let warnings = warned(&run(&mut matched, json!({ "kind": kind })));
        assert_eq!(warnings.len(), usize::from(better.is_some()), "{kind}: {warnings:?}");
        assert!(better.is_none_or(|b| warnings[0].contains(&format!("; {b} compares matched columns"))), "{kind}: {warnings:?}");
        assert_eq!(warned(&run(&mut unmatched, json!({ "kind": kind }))).len(), 0, "{kind}");
    }
    let mut two = column_session(ColumnDesignHint::PairedRepeatedMeasures, 2);
    for (kind, warns) in [("t_test", true), ("welch_t", true), ("mann_whitney", true), ("paired_t", false), ("wilcoxon", false)] {
        assert_eq!(warned(&run(&mut two, json!({ "kind": kind }))).len(), usize::from(warns), "{kind}");
    }
}

#[test]
fn repeated_measures_command_fits_the_requested_terms() {
    let selective = json!({ "terms": [{ "Main": 0 }, { "Main": 1 }, { "Main": 2 }, { "Interaction2": [0, 2] }] });
    let mut s = grouped_session(varied);
    let base = json!({ "kind": "three_way_anova", "repeated_measures": "row_factor_matched" });
    let with = |extra: Value| {
        let mut out = base.clone();
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    let full = ["Drug", "Dose", "Time", "Drug × Dose", "Drug × Time", "Dose × Time", "Drug × Dose × Time"];

    run(&mut s, base.clone());
    assert_eq!(
        (terms(&s), is_reml(&s), factorial(&s).sphericity_correction),
        (full.map(String::from).to_vec(), false, RmSphericityCorrection::GreenhouseGeisser)
    );
    assert!(!methods(&s).contains("only these terms"));

    // Models that classical ANOVA cannot fit run as mixed-effects models, with or without
    // "no correction" spelled out, and the methods text names their terms.
    for extra in [json!({ "formula": selective }), json!({ "formula": selective, "sphericity_correction": "none" })] {
        run(&mut s, with(extra));
        assert_eq!((terms(&s).join(", "), is_reml(&s)), (String::from("Drug, Dose, Time, Drug × Time"), true));
        let text = methods(&s);
        assert!(text.contains("The fitted model contained only these terms: Drug, Dose, Time, Drug × Time."), "{text}");
        assert!(text.contains("mixed-effects restricted maximum likelihood"), "{text}");
    }
    for extra in [json!({ "max_interaction_order": 2 }), json!({ "max_interaction_order": 2, "sphericity_correction": "none" })] {
        run(&mut s, with(extra));
        assert_eq!((terms(&s), is_reml(&s)), (full[..6].iter().map(|t| (*t).to_owned()).collect(), true));
    }
    run(&mut s, json!({ "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "formula": { "terms": [{ "Main": 0 }] } }));
    assert_eq!((terms(&s), factorial(&s).mixed_effects_reml), (vec![String::from("Time")], true));

    // A correction belongs to classical ANOVA, so it cannot be combined with those formulas.
    let params = with(json!({ "source_sheet_id": "d", "formula": selective, "sphericity_correction": "greenhouse_geisser" }));
    let message = err_cmd(&mut s, "stats.run", params).message().to_owned();
    assert!(message.contains("mixed_effects_reml = true"), "{message}");
}

/// The correction changes P values only: neither a command nor an edit changes the model with it.
#[test]
fn sphericity_setting_never_chooses_the_estimator() {
    let mut s = grouped_session(varied);
    let base = json!({ "kind": "three_way_anova", "repeated_measures": "row_factor_matched" });
    run(&mut s, base.clone());
    let corrected = numbers(&s);
    let f_values = |numbers: &[(String, f64)]| -> Vec<(String, f64)> { numbers.iter().filter(|(key, _)| key.ends_with(": F")).cloned().collect() };

    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "sphericity_correction": "none" }));
    let uncorrected = numbers(&s);
    assert!(!is_reml(&s));
    assert_eq!(f_values(&uncorrected), f_values(&corrected));
    assert_ne!(uncorrected, corrected);
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "sphericity_correction": "greenhouse_geisser" }));
    assert_eq!(numbers(&s), corrected);

    let mut params = base;
    params["sphericity_correction"] = json!("none");
    run(&mut s, params);
    assert!(!is_reml(&s));
    assert_eq!(numbers(&s), uncorrected);

    // A saved analysis keeps the meaning it was saved with: no flags and no correction was REML.
    let saved = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        ..FactorialAnovaSpec::default()
    };
    run(&mut s, json!({ "kind": AnalysisKind::FactorialAnova(saved.clone()) }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "compute_effect_sizes": true }));
    assert_eq!((factorial(&s), is_reml(&s)), (saved, true));
}

#[test]
fn methods_text_says_welch_effect_sizes_are_classical_estimates() {
    let mut s = column_session(ColumnDesignHint::UnpairedReplicates, 3);
    for (kind, omission_needle) in [
        ("welch_anova", "Omnibus eta squared and omega squared are omitted under Welch's ANOVA"),
        ("brown_forsythe", "Omnibus eta squared and omega squared are omitted under Welch's ANOVA"),
        ("lognormal_welch_anova", "Omnibus log-scale eta squared and omega squared are omitted under Lognormal Welch's ANOVA"),
    ] {
        run(&mut s, json!({ "kind": kind, "compute_effect_sizes": true }));
        let res = rs(&s, "r");
        assert!(res.tabs.iter().all(|t| t.id != "effect-sizes"), "{kind} must omit un-intervaled omnibus effect-sizes tab");
        assert!(
            res.tabs
                .iter()
                .flat_map(|t| &t.footnotes)
                .any(|f| f.contains(omission_needle) && f.contains("noncentral-F confidence intervals do not apply under heteroscedasticity")),
            "{kind} missing omission footnote: {:?}",
            res.tabs.iter().flat_map(|t| &t.footnotes).collect::<Vec<_>>()
        );
        let text = methods(&s);
        assert!(!text.contains("Cohen's f"), "{kind}: {text}");
        run(&mut s, json!({ "kind": kind, "compute_effect_sizes": false }));
        assert!(!methods(&s).contains("Cohen's f"), "{kind}");
    }
}

/// Undefined effect sizes are blank with a reason in results, exports, methods text and saved files.
#[test]
fn constant_response_is_reported_without_nan() {
    let mut sessions = vec![];
    for kind in ["ordinary_one_way_anova", "rm_one_way_anova"] {
        let mut s = column_session(ColumnDesignHint::UnpairedReplicates, 3);
        let edits: Vec<Value> = (0..18).map(|i| json!({ "row": i / 3, "col": i % 3, "value": 0.1 })).collect();
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
        run(&mut s, json!({ "kind": kind, "compute_effect_sizes": true }));
        sessions.push((kind.to_owned(), s));
    }
    for (kind, axis, reml) in [
        ("two_way_anova", "none", false),
        ("two_way_anova", "row_factor_matched", false),
        ("three_way_anova", "row_factor_matched", false),
        ("three_way_anova", "row_factor_matched", true),
    ] {
        let mut s = grouped_session(|_, _, _| 0.1);
        run(&mut s, json!({ "kind": kind, "repeated_measures": axis, "mixed_effects_reml": reml, "compute_effect_sizes": true }));
        sessions.push((format!("{kind} {axis} reml={reml}"), s));
    }
    for (label, mut s) in sessions {
        let res = rs(&s, "r");
        assert_eq!(res.status, ResultStatus::UpToDate, "{label}");
        let is_f = |key: &str| key == "F" || key == "F (treatment)" || key.ends_with(": F");
        assert!(res.scalars.iter().any(|sc| is_f(&sc.key)), "{label}: {:?}", res.scalars);
        assert!(res.scalars.iter().filter(|sc| is_f(&sc.key)).all(|sc| sc.value == 0.0), "{label}: {:?}", res.scalars);
        assert!(res.tabs.iter().flat_map(|t| &t.footnotes).any(|n| n.contains("The response does not vary")), "{label}");
        let saved = serde_json::to_string(s.document()).unwrap();
        let text = methods(&s);
        let csv = ok_cmd(&mut s, "analysis.exportCsv", json!({ "sheet_id": "r" })).payload.to_string();
        for (place, content) in [("saved file", &saved), ("methods", &text), ("export", &csv)] {
            assert!(!content.contains("NaN") && !content.contains("nan,"), "{label}: {place}: {content}");
        }
        let reason = if label.ends_with("reml=true") {
            "Effect sizes are not reported for REML"
        } else {
            "Effect sizes are undefined and not reported, because the response does not vary."
        };
        assert!(text.contains(reason), "{label}: {text}");
        let reopened: ProjectDocument = serde_json::from_str(&saved).unwrap();
        assert_eq!(reopened.result_sheet(&SheetId::new("r")).unwrap(), rs(&s, "r"), "{label}");
    }
}
