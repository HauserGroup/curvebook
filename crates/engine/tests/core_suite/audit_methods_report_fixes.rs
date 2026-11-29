//! Permanent Wave 3 audit regression tests for `crates/engine/src/methods_report.rs`
//! covering findings #81, #82, #83, #102, #105, #106, #107, #108, #109, #110, #111, #112, #113, #114.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CiBound, ColumnDesignHint, ConfidenceLevel, ContingencyMethod, ContingencySpec, DataSheet, FactorialAnovaSpec,
    InfoSheet, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NestedTable, NonlinearFitSpec,
    OneWayAnovaSpec, OneWayMethod, PValueFormat, ParameterRule, ParameterScope, PassingBablokSpec, PowerAnalysisSpec, PowerEffectSpec,
    PowerSolveTarget, PowerTailMode, PowerTestFamily, ProjectDocument, RepeatedMeasuresDesign, ResidualCovariance, ResultCell, ResultScalarEntry,
    ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SurvivalAnalysisSpec, TableArchetype, TwoGroupSpec,
};
use curvebook_engine::Session;
use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
use serde_json::json;

use super::common::{
    TempDir, col_sheet, col_sheet_hint, contingency_sheet, grouped_rep_sheet, ok_cmd, rs, run_cmds, session_with, survival_sheet, xy_sheet,
};

fn find_tool_on_path(bin: &str) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH")
        && let Some(p) = std::env::split_paths(&path_var).map(|d| d.join(bin)).find(|c| c.is_file())
    {
        return Some(p);
    }
    let texbin = Path::new("/Library/TeX/texbin").join(bin);
    texbin.is_file().then_some(texbin)
}

fn assert_clean_room_prose(text: &str) {
    let lower = text.to_ascii_lowercase();
    for forbidden in ["graphpad", "prism", "dotmatics"] {
        assert!(!lower.contains(forbidden), "forbidden brand token `{forbidden}` in report:\n{text}");
    }
}

fn seed_three_group_column(id: &str) -> DataSheet {
    col_sheet(
        id,
        "ThreeGroup",
        &[("Ctrl", &[10.0, 11.0, 12.0, 9.5, 10.5]), ("Low", &[14.0, 15.0, 14.5, 16.0, 15.5]), ("High", &[22.0, 23.0, 21.5, 24.0, 22.5])],
    )
}

fn seed_rm_three_group_column(id: &str) -> DataSheet {
    col_sheet_hint(
        id,
        "RmCol",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Baseline", &[10.0, 11.2, 9.8, 10.6, 12.1]), ("DoseA", &[13.0, 14.8, 12.6, 13.9, 15.4]), ("DoseB", &[19.0, 20.5, 18.4, 19.7, 21.8])],
    )
}

fn rep_txt(doc: &ProjectDocument, id: &str) -> String {
    generate_methods_report(doc, &SheetId::new(id), ReportFormat::PlainText).unwrap()
}

#[test]
fn audit_105_108_latex_structural_and_unicode_infinity_compile() {
    let ct = contingency_sheet("ct-nnt", "NNT Infinity", &["Event", "NoEvent"], &["Arm A", "Arm B"], &[&[10.0, 12.0], &[11.0, 10.0]]);
    let mut session = session_with("TeX Compile Audit", vec![seed_three_group_column("col-3"), ct]);

    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "col-3", "sheet_id": "res-aov", "kind": "one_way_anova", "multiplicity": "tukey" }));
    let nnt_spec = AnalysisSpec::new(
        "res-nnt",
        "ct-nnt",
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_odds_and_risk_ratios: true,
            compute_sensitivity_specificity: true,
            compute_phi_and_cramers_v: true,
            ..ContingencySpec::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut session, "analysis.run", json!({ "spec": nnt_spec }));

    let mut synth_doc = session.document().clone();
    let mut synth_res =
        ResultSheet::new(AnalysisSpec::new("res-synth", "col-3", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    synth_res.status = ResultStatus::UpToDate;
    synth_res.tabs.push(ResultTab {
        id: String::from("sym-tab"),
        title: String::from("Unicode & Bracket Safety"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Estimate"), String::from("Interval")],
        row_labels: vec![String::from("[Agonist]"), String::from(" [-inf, 2.5]"), String::from("Stats Symbols")],
        rows: vec![
            vec![
                ResultCell::Number { value: 1.25, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) },
            ],
            vec![
                ResultCell::Number { value: 3.5, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Open },
            ],
            vec![
                ResultCell::Text(String::from("R² = 0.99; θ = 90°; κ = 0.8; ν = 4; Σ, Ω")),
                ResultCell::Text(String::from("x ≠ y; a ≈ b; u − v; c · d; e ÷ f; ∞")),
            ],
        ],
        footnotes: vec![String::from("Leading [bracket] row and ∞ symbol check.")],
    });
    synth_doc.add_result_sheet(synth_res).unwrap();

    let tex_aov = generate_methods_report(&synth_doc, &SheetId::new("res-aov"), ReportFormat::Latex).unwrap();
    let tex_nnt = generate_methods_report(&synth_doc, &SheetId::new("res-nnt"), ReportFormat::Latex).unwrap();
    let tex_synth = generate_methods_report(&synth_doc, &SheetId::new("res-synth"), ReportFormat::Latex).unwrap();

    for tex in [&tex_aov, &tex_nnt, &tex_synth] {
        assert!(!tex.contains("\\\\\\relax") && tex.contains(" \\\\\n\\hline") && !tex.contains('∞') && !tex.contains('²') && !tex.contains('°'));
        assert_eq!(tex.matches("\\begin{tabular}").count(), tex.matches("\\end{tabular}").count());
        assert_eq!(tex.matches("\\begin{itemize}").count(), tex.matches("\\end{itemize}").count());
        assert_clean_room_prose(tex);
    }
    assert!(
        tex_nnt.contains("$\\infty$")
            && tex_synth.contains("{[}Agonist]")
            && tex_synth.contains(" {[}-inf, 2.5]")
            && tex_synth.contains("\\textsuperscript{2}")
            && tex_synth.contains("$\\infty$")
    );

    let scratch = TempDir::new("tex-compile");
    let tex_path = scratch.child("report.tex");
    fs::write(&tex_path, format!("\\documentclass{{article}}\n\\begin{{document}}\n{tex_aov}\n{tex_nnt}\n{tex_synth}\n\\end{{document}}\n")).unwrap();
    for engine in ["pdflatex", "lualatex"] {
        let Some(bin) = find_tool_on_path(engine) else { continue };
        let mut cmd = Command::new(&bin);
        cmd.arg("-interaction=nonstopmode").arg("-halt-on-error").arg(format!("-output-directory={}", scratch.path.display())).arg(&tex_path);
        if engine == "lualatex" {
            let cache_dir = scratch.child("texmf-var");
            fs::create_dir_all(&cache_dir).unwrap();
            cmd.env("TEXMFVAR", &cache_dir).env("TEXMFCACHE", &cache_dir).env("HOME", &scratch.path);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{engine} failed:\n{}", String::from_utf8_lossy(&out.stdout));
        let pdf_path = scratch.child("report.pdf");
        assert!(fs::metadata(&pdf_path).is_ok_and(|m| m.len() > 0));
        let _ = fs::remove_file(&pdf_path);
    }
}

#[test]
fn audit_106_107_markdown_latex_escaping_newlines_and_bold_labels() {
    let ds = col_sheet(
        "col-xss",
        "Data `ticks` ~tilde~ [link](url)\nSecondLine",
        &[("Dose | [uM] <b\n> & *10*", &[10.0, 11.0, 12.0, 13.0]), ("Resp `tick` ~wave~ #tag", &[15.0, 16.0, 17.0, 18.0])],
    );
    let mut session = session_with("Proj *star* _em_ <img src=x onerror=alert(1)> & #1\n\n# FakeProj", vec![ds]);
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "col-xss", "sheet_id": "res-xss", "kind": "unpaired_t" }));

    let mut dirty_doc = session.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("res-xss")).unwrap().analysis.custom_title =
        Some(String::from("Res\n\n<script>alert(1)</script>\n# Injected heading\n---"));
    let md = generate_methods_report(&dirty_doc, &SheetId::new("res-xss"), ReportFormat::Markdown).unwrap();
    let tex = generate_methods_report(&dirty_doc, &SheetId::new("res-xss"), ReportFormat::Latex).unwrap();

    assert!(md.contains("\\<script\\>") && !md.contains(" <script>") && md.contains("\\<img") && !md.contains(" <img"));
    assert!(!md.lines().any(|l| l.starts_with("# Injected") || l.trim() == "---") && md.contains("\\*star\\*") && md.contains("\\_em\\_"));
    assert!(!md.contains(" :**") && !md.contains(": **"));
    for expected in [
        "**Project:** ",
        "**Analysis sheet:** ",
        "**Procedure:** ",
        "**Recalculation status:** ",
        "**Source table:** ",
        "**Observation exclusions:** ",
        "**Key scalar outputs:**",
    ] {
        assert!(md.contains(expected), "missing `{expected}`");
    }
    for line in tex.lines().filter(|l| l.starts_with("\\section*{") || l.starts_with("\\subsection*{") || l.starts_with("\\paragraph*{")) {
        assert!(line.ends_with('}'), "multi-line LaTeX heading: {line}");
    }

    if let Some(pandoc) = find_tool_on_path("pandoc") {
        use std::io::Write as _;
        for fmt in ["commonmark", "gfm"] {
            let mut child = Command::new(&pandoc)
                .args(["-f", fmt, "-t", "html"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.as_mut().unwrap().write_all(md.as_bytes()).unwrap();
            let rendered = child.wait_with_output().unwrap();
            let html = String::from_utf8_lossy(&rendered.stdout);
            assert!(
                rendered.status.success()
                    && !html.contains("<script")
                    && !html.contains("<img")
                    && !html.contains("<em>star</em>")
                    && html.contains("<strong>Project:</strong>")
                    && html.contains("<strong>Analysis sheet:</strong>")
            );
        }
    }
    if let Some(pdflatex) = find_tool_on_path("pdflatex") {
        let scratch = TempDir::new("tex-xss");
        let tex_path = scratch.child("xss.tex");
        fs::write(&tex_path, format!("\\documentclass{{article}}\n\\begin{{document}}\n{tex}\n\\end{{document}}\n")).unwrap();
        let out = Command::new(&pdflatex)
            .arg("-interaction=nonstopmode")
            .arg("-halt-on-error")
            .arg(format!("-output-directory={}", scratch.path.display()))
            .arg(&tex_path)
            .output()
            .unwrap();
        assert!(out.status.success());
    }
}

#[test]
fn audit_83_survival_multiplicity_plans() {
    let srv3 = survival_sheet(
        "srv-3",
        "Surv3",
        &["Ctrl", "LowDose", "HighDose"],
        &[
            (5.0, &[Some(1.0), Some(1.0), Some(0.0)]),
            (10.0, &[Some(1.0), Some(0.0), Some(0.0)]),
            (15.0, &[Some(1.0), Some(1.0), Some(0.0)]),
            (20.0, &[Some(1.0), Some(0.0), Some(1.0)]),
        ],
    );
    let srv2 = survival_sheet(
        "srv-2",
        "Surv2",
        &["Ctrl", "Drug"],
        &[(4.0, &[Some(1.0), Some(0.0)]), (8.0, &[Some(1.0), Some(1.0)]), (12.0, &[Some(1.0), Some(1.0)]), (16.0, &[Some(1.0), Some(1.0)])],
    );
    let mut session = session_with("Survival Plans", vec![srv3, srv2]);

    for (sid, src, mult) in [
        ("km-tuk", "srv-3", MultiplicityMethod::TukeyHsd),
        ("km-dun", "srv-3", MultiplicityMethod::Dunnett { control_column: 0 }),
        ("km-lsd", "srv-3", MultiplicityMethod::FisherLsd),
        ("km-2", "srv-2", MultiplicityMethod::TukeyHsd),
    ] {
        let spec = AnalysisSpec::new(
            sid,
            src,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
            }),
        )
        .unwrap();
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
    }
    let methods_of = |id: &str| rep_txt(session.document(), id).split("Stored Results Summary").next().unwrap().to_owned();
    assert!(methods_of("km-tuk").contains("Bonferroni FWER adjustment") && !methods_of("km-tuk").contains("Tukey"));
    assert!(
        methods_of("km-dun").contains("against control cohort Ctrl")
            && methods_of("km-dun").contains("Bonferroni FWER adjustment")
            && !methods_of("km-dun").contains("Dunnett")
    );
    assert!(rep_txt(session.document(), "km-lsd").contains("unadjusted Fisher's LSD P values"));
    assert!(methods_of("km-2").contains("pairwise log-rank post-hoc comparisons were not computed") && !methods_of("km-2").contains("Tukey"));
}

#[test]
fn audit_81_83_nested_welch_friedman_and_row_t_plans() {
    let mut nest = NestedTable::new(3, 3, 3).unwrap();
    for g in 0..3 {
        nest.groups[g].title = format!("Grp{}", g + 1);
        for u in 0..3 {
            for r in 0..3 {
                nest.groups[g].cells[u][r] = Cell::number(10.0 + (g as f64) * 4.0 + (u as f64) * 0.5 + (r as f64) * 0.1);
            }
        }
    }
    let grp_mr = grouped_rep_sheet(
        "grp-mr",
        "MultiRow",
        &["Gene_1", "Gene_2", "Gene_3", "Gene_4"],
        &[
            ("Ctrl", &[&[10.0, 10.2, 10.4], &[10.0, 10.2, 10.4], &[10.0, 10.2, 10.4], &[10.0, 10.2, 10.4]]),
            ("Treated", &[&[13.0, 13.2, 13.4], &[14.0, 14.2, 14.4], &[15.0, 15.2, 15.4], &[16.0, 16.2, 16.4]]),
        ],
    );
    let mut session = session_with(
        "Effective Plans",
        vec![
            DataSheet::new("nest-3", "Nested3", TableArchetype::Nested(nest)).unwrap(),
            seed_three_group_column("col-3"),
            seed_rm_three_group_column("rm-3"),
            grp_mr,
        ],
    );

    for (sid, two_group, expected) in
        [("nest-t", true, "Post-hoc pairwise comparisons were not computed"), ("nest-a2", false, "fewer than three groups were analyzed")]
    {
        let mut spec = AnalysisSpec::new(
            sid,
            "nest-3",
            AnalysisKind::NestedComparison(NestedAnalysisSpec {
                two_group_t_test: two_group,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
        )
        .unwrap();
        spec.selected_data_sets = vec![0, 1];
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
        let r = rep_txt(session.document(), sid);
        assert!(r.contains(expected) && !r.contains("Tukey"), "{sid}:\n{r}");
    }

    for (sid, mult, expected, forbidden) in [
        ("bf-none", MultiplicityMethod::None, "not requested (none computed)", "Games-Howell"),
        ("bf-bonf", MultiplicityMethod::Bonferroni, "Welch unequal-variance t tests", "Games-Howell"),
        ("bf-dun", MultiplicityMethod::Dunnett { control_column: 0 }, "heteroscedastic Dunnett loadings", "Games-Howell"),
        ("bf-trend", MultiplicityMethod::LinearTrend, "heteroscedastic polynomial test", "Tukey"),
    ] {
        let spec = AnalysisSpec::new(
            sid,
            "col-3",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::BrownForsytheAndWelch,
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
                ..Default::default()
            }),
        )
        .unwrap();
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
        let r = rep_txt(session.document(), sid);
        assert!(r.contains(expected) && !r.contains(forbidden), "{sid}:\n{r}");
    }

    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "rm-3", "sheet_id": "fr-dunn", "kind": "friedman", "multiplicity": "dunn" }));
    let fr = rep_txt(session.document(), "fr-dunn");
    assert!(fr.contains("within-block mean rank pairwise z-tests") && fr.contains("Bonferroni"));

    for (sid, mult, expected) in [
        ("mr-bh", MultiplicityMethod::BenjaminiHochbergFdr, "Benjamini-Hochberg"),
        ("mr-lsd", MultiplicityMethod::FisherLsd, "Fisher's unprotected LSD; no multiplicity correction"),
    ] {
        let spec = AnalysisSpec::new(
            sid,
            "grp-mr",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec {
                    method: mult,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        )
        .unwrap();
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
        let r = rep_txt(session.document(), sid);
        assert!(r.contains(expected) && !r.contains("multiplicity-adjusted confidence intervals"));
    }

    let mut legacy_doc = session.document().clone();
    let mut legacy_mr = ResultSheet::new(
        AnalysisSpec::new(
            "mr-legacy-tuk",
            "grp-mr",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::TukeyHsd,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    legacy_mr.status = ResultStatus::UpToDate;
    legacy_doc.add_result_sheet(legacy_mr).unwrap();
    let lrep = rep_txt(&legacy_doc, "mr-legacy-tuk");
    assert!(lrep.contains("Bonferroni FWER correction") && !lrep.contains("Tukey"));
}

#[test]
fn audit_82_alpha_aware_stars_and_legend() {
    let col2 = col_sheet("col-2", "TwoGroup", &[("Ctrl", &[10.0, 10.5, 11.0, 9.5, 10.2]), ("Treated", &[11.0, 11.5, 12.0, 10.5, 11.2])]);
    let col3p = col_sheet(
        "col-3p",
        "ThreeGroupP",
        &[("A", &[10.0, 11.0, 12.0, 9.0, 10.5]), ("B", &[10.9, 12.0, 12.8, 10.2, 11.5]), ("C", &[11.9, 13.0, 13.7, 11.3, 12.5])],
    );
    let mut session = session_with("Alpha Stars", vec![col2, col3p]);

    let mut spec_t = AnalysisSpec::new("res-t99", "col-2", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    spec_t.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    let mut spec_aov = AnalysisSpec::new(
        "res-aov99",
        "col-3p",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, threshold: 0.01, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    spec_aov.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    run_cmds(&mut session, &[("analysis.run", json!({ "spec": spec_t })), ("analysis.run", json!({ "spec": spec_aov }))]);

    for id in ["res-t99", "res-aov99"] {
        let rep = rep_txt(session.document(), id);
        assert!(
            rep.contains("alpha = 0.01")
                && rep.contains("p <= alpha")
                && rep.contains("ns for p > 0.01, * for p <= 0.01, ** for p <= 0.002, *** for p <= 0.0002, **** for p <= 0.00002")
        );
    }
    let t_p = rs(&session, "res-t99").lookup_scalar("PValue", None).unwrap();
    let t_rep = rep_txt(session.document(), "res-t99");
    assert!(t_p > 0.01 && t_p < 0.05 && t_rep.contains("(ns)") && !t_rep.contains("(*)"));

    let p_val = rs(&session, "res-aov99").lookup_scalar("P value", None).unwrap();
    let aov_rep = rep_txt(session.document(), "res-aov99");
    assert!(
        p_val > 0.01
            && p_val < 0.05
            && aov_rep.contains("0.0309 (ns)")
            && !aov_rep.contains("0.0309 (*)")
            && aov_rep.contains("0.0097 (*)")
            && !aov_rep.contains("0.0097 (**)")
    );

    let mut boundary_doc = session.document().clone();
    let mut b_spec = AnalysisSpec::new("res-apa99", "col-2", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    b_spec.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    b_spec.p_value_format = PValueFormat::Apa;
    let mut b_res = ResultSheet::new(b_spec).unwrap();
    b_res.status = ResultStatus::UpToDate;
    b_res.tabs.push(ResultTab {
        id: String::from("b-tab"),
        title: String::from("Boundary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("P value")],
        row_labels: vec![String::from("Exact boundary"), String::from("Above alpha")],
        rows: vec![
            vec![ResultCell::PValue { raw: 0.01, formatted: String::from(".010"), stars: String::from("ns") }],
            vec![ResultCell::PValue { raw: 0.0369, formatted: String::from(".037"), stars: String::from("*") }],
        ],
        footnotes: Vec::new(),
    });
    boundary_doc.add_result_sheet(b_res).unwrap();
    let b_rep = rep_txt(&boundary_doc, "res-apa99");
    assert!(!b_rep.contains("****") && b_rep.contains(".010 (*)") && b_rep.contains(".037 (ns)"));
}

#[test]
fn audit_109_110_factorial_rm_estimator_and_effect_sizes() {
    let grp = grouped_rep_sheet(
        "grp-rm",
        "Rm2Way",
        &["Pre", "Post"],
        &[
            ("T0", &[&[10.0, 10.5, 11.0], &[13.0, 13.5, 14.0]]),
            ("T1", &[&[12.0, 12.5, 13.0], &[15.0, 15.5, 16.0]]),
            ("T2", &[&[14.0, 14.5, 15.0], &[17.0, 17.5, 18.0]]),
        ],
    );
    let mut session = session_with("Factorial RM Estimator", vec![grp]);

    let rm_spec = AnalysisSpec::new(
        "res-rm-complete",
        "grp-rm",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            fit_reml_on_missing: true,
            compute_effect_sizes: true,
            ..Default::default()
        }),
    )
    .unwrap();
    let un_spec = AnalysisSpec::new(
        "res-rm-un",
        "grp-rm",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            residual_covariance: ResidualCovariance::Unstructured,
            compute_effect_sizes: true,
            ..Default::default()
        }),
    )
    .unwrap();
    run_cmds(&mut session, &[("analysis.run", json!({ "spec": rm_spec })), ("analysis.run", json!({ "spec": un_spec }))]);

    let rep_c = rep_txt(session.document(), "res-rm-complete");
    assert!(
        rep_c.contains("classical balanced repeated-measures ANOVA (OLS)")
            && !rep_c.contains("REML")
            && rep_c.contains("Partial eta-squared and eta-squared effect sizes were calculated")
            && !rep_c.contains("omega-squared")
    );

    let rep_u = rep_txt(session.document(), "res-rm-un");
    assert!(
        rep_u.contains("unstructured residual covariance matrix")
            && rep_u.contains("Partial eta-squared effect sizes were calculated")
            && !rep_u.contains("Partial eta-squared and eta-squared")
            && !rep_u.contains("omega-squared")
    );

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "grp-rm", "cells": [{ "row": 0, "col": 1, "subcol": 2 }] }));
    let rep_r = rep_txt(session.document(), "res-rm-complete");
    assert!(
        rep_r.contains("compound-symmetry")
            && rep_r.contains("REML")
            && !rep_r.contains("classical balanced")
            && rep_r.contains("Partial eta-squared effect sizes were calculated")
            && !rep_r.contains("Partial eta-squared and eta-squared")
            && !rep_r.contains("omega-squared")
    );
}

#[test]
fn audit_111_post_test_confidence_intervals() {
    let mut session = session_with("PostTest CIs", vec![seed_three_group_column("col-3")]);
    for (sid, mult, need, ban) in [
        ("aov-hs", MultiplicityMethod::HolmSidak, None, Some("confidence intervals were")),
        ("aov-bh", MultiplicityMethod::BenjaminiHochbergFdr, None, Some("confidence intervals")),
        ("aov-nk", MultiplicityMethod::NewmanKeuls, None, Some("confidence intervals")),
        ("aov-lsd", MultiplicityMethod::FisherLsd, Some("with unadjusted confidence intervals"), Some("multiplicity-adjusted confidence intervals")),
        ("aov-tuk", MultiplicityMethod::TukeyHsd, Some("with multiplicity-adjusted confidence intervals"), None),
        ("aov-bonf", MultiplicityMethod::Bonferroni, Some("with multiplicity-adjusted confidence intervals"), None),
    ] {
        let spec = AnalysisSpec::new(
            sid,
            "col-3",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec {
                    method: mult,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        )
        .unwrap();
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
        let rep = rep_txt(session.document(), sid);
        let mc_line = rep.lines().find(|l| l.contains("Multiple comparisons")).unwrap();
        if let Some(n) = need {
            assert!(mc_line.contains(n), "{sid}: {mc_line}");
        }
        if let Some(b) = ban {
            assert!(!mc_line.contains(b), "{sid}: {mc_line}");
        }
    }
}

#[test]
fn audit_112_power_analysis_effective_info_values() {
    let mut doc = ProjectDocument::new("Power Info Effective").unwrap();
    doc.add_data_sheet(seed_three_group_column("col-src")).unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-pwr", "Power Constants").unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    let p_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.80),
        effect: PowerEffectSpec::Standardized(0.5),
        info_sheet_id: Some(SheetId::new("info-pwr")),
        ..PowerAnalysisSpec::default()
    };
    run_cmds(
        &mut session,
        &[
            ("info.setConstant", json!({ "sheet_id": "info-pwr", "name": "Alpha", "value": 0.01, "kind": "number" })),
            ("info.setConstant", json!({ "sheet_id": "info-pwr", "name": "Target Power", "value": 0.95, "kind": "number" })),
            ("info.setConstant", json!({ "sheet_id": "info-pwr", "name": "Effect Size", "value": 0.5, "kind": "number" })),
            ("analysis.run", json!({ "source_sheet_id": "col-src", "sheet_id": "res-pwr-info", "kind": { "PowerAnalysis": p_spec } })),
        ],
    );
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let rep = generate_methods_report(session.document(), &SheetId::new("res-pwr-info"), fmt).unwrap();
        assert!(
            rep.contains("0.01")
                && rep.contains("99")
                && rep.contains("target power = 0.95")
                && !rep.contains("alpha = 0.05")
                && !rep.contains("target power = 0.8")
        );
    }
}

#[test]
fn audit_113_114_mi_settings_and_nonlinear_rules_and_102_pb() {
    let xy = xy_sheet(
        "xy-pb",
        "PB",
        "X",
        &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0],
        &[("Method A", &[13.0, 24.0, 35.0, 46.0, 57.0, 68.0]), ("Method B", &[8.5, 18.0, 27.5, 37.0, 46.5, 56.0])],
    );
    let mut session = session_with("MI Rules PB", vec![xy]);
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "spec": AnalysisSpec::new("res-pb", "xy-pb", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap() }),
    );
    let pb_rep = rep_txt(session.document(), "res-pb");
    assert!(pb_rep.contains("against the fitted regression line") && !pb_rep.contains("against the identity line"));

    let mut synth_doc = session.document().clone();
    let mut mi_res = ResultSheet::new(
        AnalysisSpec::new(
            "res-mi-clamp",
            "xy-pb",
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 1,
                max_iters: 0,
                seed: 7,
                response_column: None,
                predictor_columns: Vec::new(),
            }),
        )
        .unwrap(),
    )
    .unwrap();
    mi_res.status = ResultStatus::UpToDate;
    mi_res.scalars.push(ResultScalarEntry { key: String::from("Imputations (m)"), data_set_index: None, value: 2.0, units: None });
    mi_res.scalars.push(ResultScalarEntry { key: String::from("Max iterations"), data_set_index: None, value: 1.0, units: None });
    synth_doc.add_result_sheet(mi_res).unwrap();
    let mi_rep = rep_txt(&synth_doc, "res-mi-clamp");
    assert!(mi_rep.contains("m = 2 imputed datasets, max_iters = 1") && mi_rep.contains("clamped from requested m = 1, max_iters = 0"));

    let const_rule = |name: &str, v: f64| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::Constant(v),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    };
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_rules = vec![const_rule("EC50", 1e-7), const_rule("hillslope", 1.0), const_rule("HillSlope", 2.0)];
    let mut nl_res = ResultSheet::new(AnalysisSpec::new("res-nl-legacy", "xy-pb", AnalysisKind::NonlinearRegression(nl)).unwrap()).unwrap();
    nl_res.status = ResultStatus::UpToDate;
    synth_doc.add_result_sheet(nl_res).unwrap();
    let nl_rep = rep_txt(&synth_doc, "res-nl-legacy");
    assert!(
        nl_rep.contains("HillSlope: constrained to fixed constant 1")
            && !nl_rep.contains("fixed constant 2")
            && !nl_rep.contains("1e-7")
            && nl_rep.contains("Ignored 1 unrecognized and 1 superseded duplicate parameter rule(s)")
    );

    let mut dsl_nl = NonlinearFitSpec::new("custom_hill");
    dsl_nl.custom_dsl = Some(String::from("Y = Top * X / (Kd + X)"));
    dsl_nl.parameter_rules = vec![const_rule("kd", 5.0), const_rule("BogusParam", 9.0)];
    let mut dsl_res = ResultSheet::new(AnalysisSpec::new("res-dsl-rules", "xy-pb", AnalysisKind::NonlinearRegression(dsl_nl)).unwrap()).unwrap();
    dsl_res.status = ResultStatus::UpToDate;
    synth_doc.add_result_sheet(dsl_res).unwrap();
    let dsl_rep = rep_txt(&synth_doc, "res-dsl-rules");
    assert!(
        dsl_rep.contains("Kd: constrained to fixed constant 5")
            && !dsl_rep.contains("BogusParam")
            && dsl_rep.contains("Ignored 1 unrecognized and 0 superseded duplicate")
    );

    // AUD-02-27: missing result sheet returns ErrorCode::NotFound.
    assert_eq!(
        generate_methods_report(&synth_doc, &SheetId::new("missing-res"), ReportFormat::PlainText).unwrap_err().code,
        curvebook_doc::ErrorCode::NotFound
    );

    // AUD-02-23: Power info hooks resolve `N per group` on dirty fallback and fail result sheet on OOB Alpha = 1.5.
    let mut s_pwr = Session::new();
    ok_cmd(&mut s_pwr, "sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 2, "rows": 2, "auto_info": true }));
    let info_id = s_pwr.document().data_sheet(&SheetId::new("col-1")).unwrap().info_sheet_id.clone().unwrap();
    run_cmds(
        &mut s_pwr,
        &[
            ("info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "Alpha", "value": 0.05 })),
            ("info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "N per group", "value": 25.0 })),
            (
                "stats.run",
                json!({ "sheet_id": "pwr-1", "source_sheet_id": "col-1", "kind": "power", "solve_target": "Power", "info_sheet_id": info_id.as_str(), "sample_size": 10, "effect_size": 0.8 }),
            ),
        ],
    );
    let mut dirty_doc = s_pwr.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("pwr-1")).unwrap().status = ResultStatus::Dirty;
    assert!(rep_txt(&dirty_doc, "pwr-1").contains("25"));
    ok_cmd(&mut s_pwr, "info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "Alpha", "value": 1.5 }));
    assert!(matches!(rs(&s_pwr, "pwr-1").status, ResultStatus::Failed { .. }));

    // AUD-13-25: Deming methods report includes X-intercept extension and custom plot X bounds.
    let mut s_dem = session_with("Dem", vec![xy_sheet("xy-1", "D", "X", &[2.0, 4.0, 6.0, 8.0, 10.0], &[("A", &[5.1, 8.9, 13.2, 16.8, 21.1])])]);
    ok_cmd(
        &mut s_dem,
        "fit.run",
        json!({ "sheet_id": "dem-1", "source_sheet_id": "xy-1", "kind": "deming", "extend_line_to_x_intercept": true, "plot_x_min": 0.0, "plot_x_max": 25.0 }),
    );
    let dem_rep = rep_txt(s_dem.document(), "dem-1");
    assert!(dem_rep.contains("X-intercept") && dem_rep.contains("25"), "{dem_rep}");
}

#[test]
fn issue_78_engine_control_vs_all_commands_methods_report_and_conversion() {
    let mut gt = curvebook_doc::GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(2), 3, 2).unwrap();
    gt.row_titles = vec![String::from("R0"), String::from("R1")];
    for (c, title) in ["Ctrl", "Low", "High"].iter().enumerate() {
        gt.data_sets[c].title = (*title).to_owned();
    }
    let vals = [[[10.0, 10.5], [14.0, 14.5], [18.0, 18.5]], [[20.0, 20.5], [22.0, 22.5], [27.0, 27.5]]];
    for r in 0..2 {
        for c in 0..3 {
            for s in 0..2 {
                gt.data_sets[c].cells[r][s] = Cell::number(vals[r][c][s]);
            }
        }
    }
    let mut session = session_with(
        "Issue78 ControlVsAll",
        vec![seed_three_group_column("col-3"), DataSheet::new("grp-2w", "TwoWay", TableArchetype::Grouped(gt)).unwrap()],
    );

    // 1. One-way ANOVA with non-Dunnett control_column via command shorthands.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "aov-bonf-ctrl",
            "source_sheet_id": "col-3",
            "kind": "one_way_anova",
            "multiplicity": "bonferroni",
            "control_column": 1,
        }),
    );
    let r_bonf = rs(&session, "aov-bonf-ctrl");
    assert_eq!(r_bonf.pairwise_comparisons.len(), 2);
    assert!(r_bonf.pairwise_comparisons.iter().all(|p| p.group_b == 1));
    let rep_bonf = rep_txt(session.document(), "aov-bonf-ctrl");
    assert!(rep_bonf.contains("Bonferroni") && rep_bonf.contains("Control column"), "{rep_bonf}");

    // 2. Kruskal-Wallis with Dunn vs control via command shorthand.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "kw-dunn-ctrl",
            "source_sheet_id": "col-3",
            "kind": "kruskal_wallis",
            "multiplicity": "dunn_rank_sum",
            "control_column": 2,
        }),
    );
    let r_kw = rs(&session, "kw-dunn-ctrl");
    assert_eq!(r_kw.pairwise_comparisons.len(), 2);
    assert!(r_kw.pairwise_comparisons.iter().all(|p| p.group_b == 2));
    let rep_kw = rep_txt(session.document(), "kw-dunn-ctrl");
    assert!(rep_kw.contains("Control column") && rep_kw.contains("against the control group"), "{rep_kw}");

    // 3. Incompatible method (Tukey HSD + control_column) is rejected up front with BadInput.
    let err = session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "aov-bad-ctrl",
                "source_sheet_id": "col-3",
                "kind": "one_way_anova",
                "multiplicity": "tukey_hsd",
                "control_column": 0,
            }),
        )
        .unwrap_err();
    assert_eq!(err.code, curvebook_doc::ErrorCode::BadInput);

    // 4. Two-way ANOVA with explicit control_factor (both column=1 and row=0) and PerSliceFamilies.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "fac-col-ctrl",
            "source_sheet_id": "grp-2w",
            "kind": "two_way_anova",
            "multiplicity": "dunnett",
            "control_column": 0,
            "control_factor": 1,
            "comparison_family_mode": "per_slice_families",
        }),
    );
    let r_fac = rs(&session, "fac-col-ctrl");
    assert_eq!(r_fac.pairwise_comparisons.len(), 4);
    let rep_fac = rep_txt(session.document(), "fac-col-ctrl");
    assert!(rep_fac.contains("Control column-factor level") && rep_fac.contains("Ctrl"), "{rep_fac}");

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "fac-row-ctrl",
            "source_sheet_id": "grp-2w",
            "kind": "two_way_anova",
            "multiplicity": "sidak",
            "control_column": 0,
            "control_factor": 0,
            "comparison_family_mode": "per_slice_families",
        }),
    );
    let r_row = rs(&session, "fac-row-ctrl");
    assert_eq!(r_row.pairwise_comparisons.len(), 3);
    let rep_row = rep_txt(session.document(), "fac-row-ctrl");
    assert!(rep_row.contains("Control row-factor level") && rep_row.contains("R0"), "{rep_row}");

    // 5. Table conversion XY -> MultipleVariables remaps non-Dunnett MultiplicitySpec::control_column (+1 shift past X).
    let mut conv_doc = session_with(
        "RemapNonDunnett",
        vec![xy_sheet("xy-cv", "XY", "X", &[1.0, 2.0, 3.0], &[("Y0", &[10.0, 20.0, 30.0]), ("Y1", &[12.0, 22.0, 32.0])])],
    )
    .document()
    .clone();
    conv_doc
        .add_result_sheet(
            ResultSheet::new(
                AnalysisSpec::new(
                    "res-mrow-ctrl",
                    "xy-cv",
                    AnalysisKind::MultipleRowTTests(curvebook_doc::MultipleRowTestsSpec {
                        multiplicity: MultiplicitySpec {
                            method: MultiplicityMethod::HolmSidak,
                            control_column: Some(0),
                            ..MultiplicitySpec::default()
                        },
                        ..curvebook_doc::MultipleRowTestsSpec::default()
                    }),
                )
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    let mut s_conv = Session::from_document(conv_doc);
    ok_cmd(&mut s_conv, "table.convertArchetype", json!({ "sheet_id": "xy-cv", "target_kind": "MultipleVariables", "allow_lossy": true }));
    if let AnalysisKind::MultipleRowTTests(spec) = &rs(&s_conv, "res-mrow-ctrl").analysis.kind {
        assert_eq!(spec.multiplicity.control_column, Some(1), "Y[0] shifted to MV col 1 past X");
    } else {
        panic!("expected MultipleRowTTests");
    }
}

#[test]
fn issue_76_engine_selected_pairs_commands_report_and_table_convert() {
    let mut session = session_with(
        "SelectedPairsEngine",
        vec![
            col_sheet(
                "col-4",
                "FourGroups",
                &[
                    ("Ctrl", &[10.0, 11.0, 9.5, 10.5]),
                    ("Low", &[13.0, 13.5, 12.5, 13.0]),
                    ("Mid", &[16.0, 16.5, 15.5, 16.0]),
                    ("High", &[22.0, 23.0, 21.5, 22.5]),
                ],
            ),
            grouped_rep_sheet(
                "grp-2w",
                "TwoWay",
                &["R0", "R1"],
                &[
                    ("C0", &[&[10.0, 11.0, 9.0], &[12.0, 13.0, 11.0]]),
                    ("C1", &[&[14.0, 15.0, 13.0], &[18.0, 19.0, 17.0]]),
                    ("C2", &[&[20.0, 21.0, 19.0], &[26.0, 27.0, 25.0]]),
                ],
            ),
        ],
    );

    // 1. One-way ANOVA with selected_pairs via analysis.run shorthand.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "aov-sel",
            "source_sheet_id": "col-4",
            "kind": "one_way_anova",
            "multiplicity": "sidak",
            "selected_pairs": [[0, 1], [0, 3]],
        }),
    );
    let r_sel = rs(&session, "aov-sel");
    assert_eq!(r_sel.pairwise_comparisons.len(), 2);
    assert_eq!((r_sel.pairwise_comparisons[0].group_a, r_sel.pairwise_comparisons[0].group_b), (0, 1));
    assert_eq!((r_sel.pairwise_comparisons[1].group_a, r_sel.pairwise_comparisons[1].group_b), (0, 3));
    let rep_sel = rep_txt(session.document(), "aov-sel");
    assert!(rep_sel.contains("2 selected pair(s)") && rep_sel.contains("Ctrl") && rep_sel.contains("High"), "{rep_sel}");

    // 2. analysis.updateParams modifies selected_pairs, then clears via null back to all 6 pairs.
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "aov-sel", "selected_pairs": [[1, 2]] }));
    assert_eq!(rs(&session, "aov-sel").pairwise_comparisons.len(), 1);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "aov-sel", "selected_pairs": null }));
    assert_eq!(rs(&session, "aov-sel").pairwise_comparisons.len(), 6);

    // 3. Kruskal-Wallis with Dunn + selected_pairs.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "kw-sel",
            "source_sheet_id": "col-4",
            "kind": "kruskal_wallis",
            "multiplicity": "dunn_rank_sum",
            "selected_pairs": [[0, 2], [2, 3]],
        }),
    );
    assert_eq!(rs(&session, "kw-sel").pairwise_comparisons.len(), 2);
    let rep_kw = rep_txt(session.document(), "kw-sel");
    assert!(rep_kw.contains("2 selected pair(s)"), "{rep_kw}");

    // 4. Two-way ANOVA with column-factor selected_pairs and PerSliceFamilies.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "fac-sel",
            "source_sheet_id": "grp-2w",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "control_factor": 1,
            "comparison_family_mode": "per_slice_families",
            "selected_pairs": [[0, 1], [1, 2]],
        }),
    );
    assert_eq!(rs(&session, "fac-sel").pairwise_comparisons.len(), 4);
    let rep_fac = rep_txt(session.document(), "fac-sel");
    assert!(rep_fac.contains("2 selected column-factor pair(s)"), "{rep_fac}");

    // 5. Validation errors return BadInput up front.
    for bad_params in [
        json!({ "sheet_id": "b1", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [] }),
        json!({ "sheet_id": "b2", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[1, 1]] }),
        json!({ "sheet_id": "b3", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[0, 1], [1, 0]] }),
        json!({ "sheet_id": "b4", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 0, "selected_pairs": [[0, 1]] }),
        json!({ "sheet_id": "b5", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "tukey_hsd", "selected_pairs": [[0, 1]] }),
        json!({ "sheet_id": "b6", "source_sheet_id": "col-4", "kind": "multiple_row_t_tests", "multiplicity": "bonferroni", "selected_pairs": [[0, 1]] }),
    ] {
        let err = session.execute("analysis.run", bad_params).unwrap_err();
        assert_eq!(err.code, curvebook_doc::ErrorCode::BadInput);
    }

    // 6. Table conversion Column -> MultipleVariables remaps MultiplicitySpec::selected_pairs cleanly.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "aov-cv",
            "source_sheet_id": "col-4",
            "kind": "one_way_anova",
            "multiplicity": "sidak",
            "selected_pairs": [[0, 2], [1, 3]],
        }),
    );
    ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "col-4", "target_kind": "MultipleVariables", "allow_lossy": true }));
    if let AnalysisKind::OneWayAnova(spec) = &rs(&session, "aov-cv").analysis.kind {
        assert_eq!(spec.multiplicity.selected_pairs.as_deref(), Some(&[(0, 2), (1, 3)][..]));
    } else {
        panic!("expected OneWayAnova");
    }
}

#[test]
fn w3b_methods_report_accuracy_fixes() {
    use curvebook_doc::{
        AncovaSpec, CellExclusionNote, ColumnTable, CompetingRisksSpec, DescriptiveMetricVisibility, DescriptiveSpec, FrequencyBinningRule,
        FrequencyDistributionSpec, GlmDispersionMode, GlmFamily, GlmSpec, LognormalRowTestMode, MultipleVariablesTable, RegressionCiMethod,
        RemlZeroVariancePolicy, RmSphericityCorrection, RowStatisticsSpec, RowSummaryKind, SubcolumnMode, SumOfSquaresType, VariableRole,
    };

    // 1. VC-3: One-way RM GG post-hoc covers Tukey/Dunnett/NewmanKeuls/Duncan/Scheffe, and factorial gates sphericity/REML clauses.
    let rm_col = seed_rm_three_group_column("rm-vc3");
    let grp_fac = grouped_rep_sheet(
        "grp-vc3",
        "FactorialVC3",
        &["R0", "R1"],
        &[("C0", &[&[10.0, 11.0, 12.0], &[13.0, 14.0, 15.0]]), ("C1", &[&[16.0, 17.0, 18.0], &[20.0, 21.0, 22.0]])],
    );
    let mut s_vc3 = session_with("VC3", vec![rm_col, grp_fac]);
    for (sid, mult) in [("rm-tuk", MultiplicityMethod::TukeyHsd), ("rm-dun", MultiplicityMethod::Dunnett { control_column: 0 })] {
        let spec = AnalysisSpec::new(
            sid,
            "rm-vc3",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
                ..Default::default()
            }),
        )
        .unwrap();
        ok_cmd(&mut s_vc3, "analysis.run", json!({ "spec": spec }));
        let rep = rep_txt(s_vc3.document(), sid);
        assert!(rep.contains("Without assuming sphericity, matched-pair difference t contrasts (df = n - 1) were used"), "{sid}:\n{rep}");
    }
    let fac_none = AnalysisSpec::new(
        "fac-none",
        "grp-vc3",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::None,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
            ..Default::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut s_vc3, "analysis.run", json!({ "spec": fac_none }));
    let rep_fac_none = rep_txt(s_vc3.document(), "fac-none");
    assert!(!rep_fac_none.contains("Greenhouse-Geisser") && !rep_fac_none.contains("REML were dropped"), "{rep_fac_none}");

    let fac_reml = AnalysisSpec::new(
        "fac-reml",
        "grp-vc3",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            mixed_effects_reml: true,
            sphericity_correction: RmSphericityCorrection::HuynhFeldt,
            ..Default::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut s_vc3, "analysis.run", json!({ "spec": fac_reml }));
    assert!(!rep_txt(s_vc3.document(), "fac-reml").contains("Huynh-Feldt"));

    let fac_ols = AnalysisSpec::new(
        "fac-ols",
        "grp-vc3",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            mixed_effects_reml: false,
            fit_reml_on_missing: false,
            reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
            ..Default::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut s_vc3, "analysis.run", json!({ "spec": fac_ols }));
    assert!(!rep_txt(s_vc3.document(), "fac-ols").contains("REML were dropped"));

    // 2. W3-1: GLM ProfileLikelihood vs Linear / RobustSandwich / canonical Logistic.
    let mut mv = MultipleVariablesTable::new(3, 8).unwrap();
    mv.variables[0].title = String::from("Y");
    mv.variables[1].title = String::from("X1");
    mv.variables[2].title = String::from("X2");
    let rows_glm =
        [(0.0, 1.0, 2.0), (0.0, 2.0, 1.0), (1.0, 3.0, 3.0), (0.0, 4.0, 2.0), (1.0, 5.0, 5.0), (0.0, 6.0, 4.0), (1.0, 7.0, 6.0), (1.0, 8.0, 5.0)];
    for (r, (y, x1, x2)) in rows_glm.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(y);
        mv.variables[1].cells[r] = Cell::number(x1);
        mv.variables[2].cells[r] = Cell::number(x2);
    }
    let mut s_glm = session_with("W3-1 GLM", vec![DataSheet::new("mv-glm", "MV GLM", TableArchetype::MultipleVariables(mv)).unwrap()]);
    for (sid, family, disp, expect_prof, expect_text) in [
        ("glm-lin", GlmFamily::Linear, GlmDispersionMode::Canonical, false, "Student-t intervals"),
        ("glm-rob", GlmFamily::Logistic, GlmDispersionMode::RobustSandwich, false, "asymptotic Wald intervals"),
        ("glm-can", GlmFamily::Logistic, GlmDispersionMode::Canonical, true, "Venzon-Moolgavkar profile likelihood"),
    ] {
        let glm = GlmSpec {
            family,
            dispersion_mode: disp,
            ci_method: RegressionCiMethod::ProfileLikelihood,
            response_column: 0,
            predictor_columns: vec![1],
            ..Default::default()
        };
        ok_cmd(&mut s_glm, "analysis.run", json!({ "spec": AnalysisSpec::new(sid, "mv-glm", AnalysisKind::GeneralizedLinearModel(glm)).unwrap() }));
        let rep = rep_txt(s_glm.document(), sid);
        assert!(rep.contains(expect_text), "{sid}:\n{rep}");
        assert_eq!(rep.contains("Venzon-Moolgavkar"), expect_prof, "{sid}:\n{rep}");
    }

    // 3. W3-2: MultipleRowTTests lognormal_mode precedence over nonparametric.
    let grp_mr = grouped_rep_sheet(
        "grp-mr",
        "MR",
        &["GeneA", "GeneB"],
        &[("Ctrl", &[&[10.0, 12.0, 11.0], &[20.0, 22.0, 21.0]]), ("Drug", &[&[20.0, 24.0, 22.0], &[40.0, 44.0, 42.0]])],
    );
    let mut s_mr = session_with("W3-2", vec![grp_mr]);
    let mr_spec = AnalysisSpec::new(
        "mr-ratio",
        "grp-mr",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            nonparametric: true,
            lognormal_mode: LognormalRowTestMode::RatioPaired,
            ..Default::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut s_mr, "analysis.run", json!({ "spec": mr_spec }));
    let rep_mr = curvebook_engine::methods_report::generate_methods_report_with_scope(
        s_mr.document(),
        &SheetId::new("mr-ratio"),
        ReportFormat::PlainText,
        curvebook_engine::methods_report::ReportScope::Methods,
    )
    .unwrap();
    assert!(rep_mr.contains("ratio paired t-tests") && !rep_mr.contains("Wilcoxon") && !rep_mr.contains("Mann-Whitney"), "{rep_mr}");

    // 4. R19a-3: Unselected column excluded cells must not leak into manuscript or exclusion audit.
    let mut ds_3col = seed_three_group_column("col-ex");
    if let TableArchetype::Column(col) = &mut ds_3col.archetype {
        col.data_sets[2].cells[0][0] = Cell::excluded_number(999.0);
        col.data_sets[2].cells[1][0] = Cell::excluded_number(888.0);
    }
    ds_3col.exclusion_notes.push(CellExclusionNote {
        coord: curvebook_doc::CellCoord::new(0, 2, 0),
        reason_tag: String::from("outlier"),
        note: String::from("excluded"),
        timestamp_utc: String::from("2026-11-28T00:00:00Z"),
    });
    let mut s_ex = session_with("R19a-3", vec![ds_3col]);
    let mut aov_sel = AnalysisSpec::new("aov-01", "col-ex", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    aov_sel.selected_data_sets = vec![0, 1];
    ok_cmd(&mut s_ex, "analysis.run", json!({ "spec": aov_sel }));
    let rep_ex = rep_txt(s_ex.document(), "aov-01");
    let rep_ex_methods = curvebook_engine::methods_report::generate_methods_report_with_scope(
        s_ex.document(),
        &SheetId::new("aov-01"),
        ReportFormat::PlainText,
        curvebook_engine::methods_report::ReportScope::Methods,
    )
    .unwrap();
    assert!(
        rep_ex.contains("0 cells masked as excluded prior to analysis.")
            && !rep_ex.contains("2 observation(s)")
            && rep_ex_methods.contains("No observations were manually excluded prior to analysis.")
            && !rep_ex_methods.contains("2 observation(s)"),
        "full:\n{rep_ex}\nmethods:\n{rep_ex_methods}"
    );
    ok_cmd(
        &mut s_ex,
        "analysis.run",
        json!({ "spec": AnalysisSpec::new("tg-01", "col-ex", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap() }),
    );
    let rep_tg = rep_txt(s_ex.document(), "tg-01");
    assert!(rep_tg.contains("0 cells masked as excluded prior to analysis."), "{rep_tg}");

    // 5. W3-6: Frequency binning fallback disclosed in methods report.
    let col_const = col_sheet("col-const", "Const", &[("X", &[5.0, 5.0, 5.0, 5.0])]);
    let col_iqr0 = col_sheet("col-iqr0", "IQR0", &[("X", &[1.0, 2.0, 2.0, 2.0, 2.0, 3.0])]);
    let mut s_freq = session_with("W3-6", vec![col_const, col_iqr0]);
    ok_cmd(
        &mut s_freq,
        "analysis.run",
        json!({
            "spec": AnalysisSpec::new(
                "freq-const",
                "col-const",
                AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
                    binning_rule: FrequencyBinningRule::AutoScott,
                    ..Default::default()
                }),
            ).unwrap()
        }),
    );
    let rep_fc = rep_txt(s_freq.document(), "freq-const");
    assert!(rep_fc.contains("single unit-width bin") && !rep_fc.contains("Scott's normal-reference rule"), "{rep_fc}");

    ok_cmd(
        &mut s_freq,
        "analysis.run",
        json!({
            "spec": AnalysisSpec::new(
                "freq-iqr0",
                "col-iqr0",
                AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
                    binning_rule: FrequencyBinningRule::AutoFreedmanDiaconis,
                    ..Default::default()
                }),
            ).unwrap()
        }),
    );
    let rep_iqr = rep_txt(s_freq.document(), "freq-iqr0");
    assert!(rep_iqr.contains("Scott's normal-reference rule") && rep_iqr.contains("fallback"), "{rep_iqr}");

    // 6. W3-7: Kruskal-Wallis discloses exact permutation vs asymptotic chi-square P.
    let kw_small = col_sheet("kw-sm", "Small", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0]), ("C", &[7.0, 8.0, 9.0])]);
    let big_a: Vec<f64> = (1..=15).map(f64::from).collect();
    let big_b: Vec<f64> = (16..=30).map(f64::from).collect();
    let big_c: Vec<f64> = (31..=45).map(f64::from).collect();
    let kw_big = col_sheet("kw-lg", "Large", &[("A", &big_a), ("B", &big_b), ("C", &big_c)]);
    let mut s_kw = session_with("W3-7", vec![kw_small, kw_big]);
    for (sid, src, expected) in [
        ("kw-res-sm", "kw-sm", "exact conditional permutation P values"),
        ("kw-res-lg", "kw-lg", "asymptotic chi-square(k - 1) P-value approximation"),
    ] {
        ok_cmd(
            &mut s_kw,
            "analysis.run",
            json!({
                "spec": AnalysisSpec::new(
                    sid,
                    src,
                    AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }),
                ).unwrap()
            }),
        );
        let rep = rep_txt(s_kw.document(), sid);
        assert!(rep.contains(expected), "{sid}:\n{rep}");
    }

    // 7. N9-3: Competing risks 1-cohort omits Gray's test; ANCOVA skipped homogeneity disclosed.
    let cr_1 = survival_sheet("cr-1", "OneCohort", &["Only"], &[(5.0, &[Some(1.0)]), (10.0, &[Some(2.0)]), (15.0, &[Some(0.0)])]);
    let cr_2 = survival_sheet(
        "cr-2",
        "TwoCohort",
        &["A", "B"],
        &[(5.0, &[Some(1.0), Some(2.0)]), (10.0, &[Some(0.0), Some(1.0)]), (15.0, &[Some(1.0), Some(0.0)])],
    );
    let mut mv_anc = MultipleVariablesTable::new(3, 4).unwrap();
    mv_anc.variables[0].title = String::from("Y");
    mv_anc.variables[1].title = String::from("Grp");
    mv_anc.variables[1].role = VariableRole::Categorical;
    mv_anc.variables[2].title = String::from("Cov");
    for (r, (y, g, c)) in [(10.0, "A", 1.0), (12.0, "A", 2.0), (15.0, "B", 1.0), (17.0, "B", 2.0)].into_iter().enumerate() {
        mv_anc.variables[0].cells[r] = Cell::number(y);
        mv_anc.variables[1].cells[r] = Cell::text(g);
        mv_anc.variables[2].cells[r] = Cell::number(c);
    }
    let mut s_n9 = session_with("N9-3", vec![cr_1, cr_2, DataSheet::new("mv-anc", "MV ANCOVA", TableArchetype::MultipleVariables(mv_anc)).unwrap()]);
    ok_cmd(
        &mut s_n9,
        "analysis.run",
        json!({ "spec": AnalysisSpec::new("res-cr1", "cr-1", AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap() }),
    );
    let rep_cr1 = rep_txt(s_n9.document(), "res-cr1");
    assert!(!rep_cr1.contains("Gray's K-sample") && rep_cr1.contains("single cohort"), "{rep_cr1}");

    ok_cmd(
        &mut s_n9,
        "analysis.run",
        json!({ "spec": AnalysisSpec::new("res-cr2", "cr-2", AnalysisKind::CompetingRisks(CompetingRisksSpec::default())).unwrap() }),
    );
    assert!(rep_txt(s_n9.document(), "res-cr2").contains("Gray's K-sample"));

    ok_cmd(
        &mut s_n9,
        "analysis.run",
        json!({
            "spec": AnalysisSpec::new(
                "res-anc-skip",
                "mv-anc",
                AnalysisKind::Ancova(AncovaSpec {
                    response_column: 0,
                    group_column: 1,
                    covariate_columns: vec![2],
                    ss_type: SumOfSquaresType::TypeIII,
                    test_homogeneity_of_slopes: true,
                    multiplicity: MultiplicitySpec::default(),
                    compute_effect_sizes: true,
                }),
            ).unwrap()
        }),
    );
    assert!(rs(&s_n9, "res-anc-skip").tabs.iter().all(|t| t.id != "ancova-homogeneity"));
    let rep_anc = rep_txt(s_n9.document(), "res-anc-skip");
    assert!(!rep_anc.contains("Homogeneity of regression slopes was tested") && rep_anc.contains("skipped"), "{rep_anc}");

    // 8. G-5 + W6-1 / N8-5: RowStatistics MedianPercentiles cites Type 7; summary-mode Descriptive avoids false raw-mode claims.
    let rs_grp = grouped_rep_sheet("grp-rs", "RowStatsSrc", &["R0", "R1"], &[("C0", &[&[1.0, 2.0, 3.0, 4.0], &[10.0, 20.0, 30.0, 40.0]])]);
    let mut sum_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MeanSdN, 1, 2).unwrap();
    sum_col.data_sets[0].title = String::from("Cohort");
    for (r, (m, sd, n)) in [(10.0, 2.0, 5.0), (14.0, 3.0, 6.0)].into_iter().enumerate() {
        sum_col.data_sets[0].cells[r][0] = Cell::number(m);
        sum_col.data_sets[0].cells[r][1] = Cell::number(sd);
        sum_col.data_sets[0].cells[r][2] = Cell::number(n);
    }
    let mut iqr_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MedianIqr, 1, 1).unwrap();
    iqr_col.data_sets[0].title = String::from("MedIQR");
    iqr_col.data_sets[0].cells[0][0] = Cell::number(12.0);
    iqr_col.data_sets[0].cells[0][1] = Cell::number(8.0);
    iqr_col.data_sets[0].cells[0][2] = Cell::number(16.0);

    let mut s_g5 = session_with(
        "G5-W6",
        vec![
            rs_grp,
            DataSheet::new("col-sum", "Summary", TableArchetype::Column(sum_col)).unwrap(),
            DataSheet::new("col-iqr", "MedIQR", TableArchetype::Column(iqr_col)).unwrap(),
        ],
    );
    ok_cmd(
        &mut s_g5,
        "analysis.run",
        json!({
            "spec": AnalysisSpec::new(
                "res-rs-pct",
                "grp-rs",
                AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianPercentiles, upper_percentile: Some(90.0) }),
            ).unwrap()
        }),
    );
    let rep_rs = rep_txt(s_g5.document(), "res-rs-pct");
    assert!(rep_rs.contains("Hyndman-Fan type 7") && !rep_rs.contains("percentiles (Hyndman-Fan type 6)"), "{rep_rs}");

    let vis = DescriptiveMetricVisibility { sum: false, ..Default::default() };
    ok_cmd(
        &mut s_g5,
        "analysis.run",
        json!({
            "spec": AnalysisSpec::new(
                "res-desc-sum",
                "col-sum",
                AnalysisKind::DescriptiveStats(DescriptiveSpec {
                    normality_only: false,
                    run_normality_battery: true,
                    emit_qq_tabs: true,
                    hypothetical_value: Some(10.0),
                    visible_metrics: vis,
                    ..Default::default()
                }),
            ).unwrap()
        }),
    );
    let rep_sum = rep_txt(s_g5.document(), "res-desc-sum");
    assert!(
        rep_sum.contains("Pre-summarized descriptive statistics")
            && !rep_sum.contains("four-test battery")
            && !rep_sum.contains("Q-Q coordinate tables")
            && !rep_sum.contains("One-sample t and Wilcoxon")
            && !rep_sum.contains("metric group(s) hidden"),
        "{rep_sum}"
    );

    ok_cmd(
        &mut s_g5,
        "analysis.run",
        json!({ "spec": AnalysisSpec::new("res-desc-iqr", "col-iqr", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap() }),
    );
    let rep_iqr_desc = rep_txt(s_g5.document(), "res-desc-iqr");
    assert!(
        rep_iqr_desc.contains("entered medians and interquartile bounds") && !rep_iqr_desc.contains("arithmetic mean, SD, SEM, median, IQR, range"),
        "{rep_iqr_desc}"
    );
}
