//! A response that never varies, or varies only by rounding error, holds no effect: every ANOVA and
//! ANCOVA reports F = 0 and P = 1 with R squared and effect sizes blank, whatever value repeats.

use crate::common::*;
use curvebook_doc::*;
use curvebook_stats_core::StatsError;

type Design = RepeatedMeasuresDesign;

const LEVELS: [f64; 4] = [0.1, 0.7, 7.4, 98.6];
const SIZES: [usize; 5] = [3, 6, 7, 10, 11];

/// The same value each time, or the same value up to its last bit on every third call.
fn constant(y: f64, jitter: bool) -> impl Fn(usize) -> f64 {
    move |i| if jitter && i % 3 == 1 { f64::from_bits(y.to_bits() + 1) } else { y }
}

fn two_way_table(rows: usize, cols: usize, reps: usize, y: &dyn Fn(usize) -> f64) -> DataSheet {
    grouped_sheet_fill("g", cols, rows, reps, |c, r, s| Some(y((c * rows + r) * reps + s)))
}

fn three_way_table(n: usize, y: &dyn Fn(usize) -> f64) -> DataSheet {
    let cells: Vec<_> = (0..n * 12).map(|i| (i / 12, (i / 6) % 2, (i / 3) % 2, i % 3, y(i))).collect();
    build_3way_grouped("g3", 3, n, &cells)
}

/// Response in column 0, factors with 3, 2 and 2 levels in columns 1 to 3, covariates in columns 4 and 5.
fn variables_table(reps: usize, y: &dyn Fn(usize) -> f64) -> DataSheet {
    let n = 12 * reps;
    let text = |f: &dyn Fn(usize) -> usize| -> Vec<Cell> { (0..n).map(|i| Cell::text(format!("L{}", f(i)))).collect() };
    let number = |f: &dyn Fn(usize) -> f64| -> Vec<Cell> { (0..n).map(|i| Cell::number(f(i))).collect() };
    let factor = Some(VariableRole::Categorical);
    mv_cells_sheet(
        "mv",
        &[
            ("Y", Some(VariableRole::Continuous), &number(y)),
            ("A", factor, &text(&|i| i % 3)),
            ("B", factor, &text(&|i| (i / 3) % 2)),
            ("C", factor, &text(&|i| (i / 6) % 2)),
            ("X1", Some(VariableRole::Continuous), &number(&|i| ((i * 7) % 11) as f64 + 0.3)),
            ("X2", Some(VariableRole::Continuous), &number(&|i| ((i * 5) % 13) as f64 * 0.17)),
        ],
    )
}

fn assert_no_effect(res: &ResultSheet, label: &str) {
    let mut tests = 0;
    for s in &res.scalars {
        let key = s.key.as_str();
        if key == "F" || key.ends_with(" F") || key.starts_with("F (") {
            tests += 1;
            assert_eq!(s.value, 0.0, "{label}: {key}");
        } else if (key == "P value" || key.ends_with(": P") || key.starts_with("P value (") || key.ends_with(" P value")) && !key.contains("hericity")
        {
            assert_eq!(s.value, 1.0, "{label}: {key}");
        }
        let share = ["R squared", "ta squared", "Omega squared", "eta^2"].iter().any(|w| key.contains(w));
        assert!(!share, "{label}: {key} = {} explains a share of no variation", s.value);
    }
    assert!(tests > 0, "{label}: no F reported");
    for p in &res.pairwise_comparisons {
        assert_eq!((p.estimate_diff, p.raw_p_or_q, p.significant), (Some(0.0), 1.0, false), "{label}: {} vs {}", p.label_a, p.label_b);
    }
    let table = tab_by_kind(res, ResultTabKind::AnovaTable);
    let blank_columns =
        table.column_headers.iter().enumerate().filter(|(_, h)| h.to_lowercase().contains("eta") || h.to_lowercase().contains("omega"));
    for (col, header) in blank_columns {
        for row in &table.rows {
            assert_eq!(row.get(col), Some(&ResultCell::Empty), "{label}: {header}");
        }
    }
    let reason = "does not vary";
    assert!(res.tabs.iter().flat_map(|t| &t.footnotes).any(|f| f.contains(reason)), "{label}: reason missing");
    assert_all_sheet_numbers_finite(res, label);
}

fn tukey() -> MultiplicitySpec {
    MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() }
}

fn for_each_constant(check: impl Fn(&dyn Fn(usize) -> f64, usize, &str)) {
    for y in LEVELS {
        for n in SIZES {
            for jitter in [false, true] {
                check(&constant(y, jitter), n, &format!("y={y} n={n} jitter={jitter}"));
            }
        }
    }
}

#[test]
fn constant_response_has_no_effect_in_ordinary_factorial_anova() {
    for_each_constant(|y, n, label| {
        for ss_type in [SumOfSquaresType::TypeI, SumOfSquaresType::TypeIII] {
            let base = FactorialAnovaSpec { ss_type, multiplicity: tukey(), ..FactorialAnovaSpec::default() };
            let two = run_kind(&two_way_table(3, 2, n, y), AnalysisKind::FactorialAnova(base.clone())).unwrap();
            assert_no_effect(&two, &format!("two-way {ss_type:?} {label}"));
            let spec = FactorialAnovaSpec { three_way: true, max_interaction_order: 3, ..base.clone() };
            let three = run_kind(&three_way_table(n, y), AnalysisKind::FactorialAnova(spec)).unwrap();
            assert_no_effect(&three, &format!("three-way {ss_type:?} {label}"));
            let spec = FactorialAnovaSpec { response_column: Some(0), multifactor_columns: vec![1, 2, 3], ..base };
            let multi = run_kind(&variables_table(n, y), AnalysisKind::FactorialAnova(spec)).unwrap();
            assert_no_effect(&multi, &format!("multifactor {ss_type:?} {label}"));
        }
    });
}

#[test]
fn constant_response_has_no_effect_in_ancova() {
    for_each_constant(|y, n, label| {
        for ss_type in [SumOfSquaresType::TypeI, SumOfSquaresType::TypeIII] {
            let spec = AncovaSpec {
                response_column: 0,
                group_column: 1,
                covariate_columns: vec![4, 5],
                ss_type,
                test_homogeneity_of_slopes: true,
                multiplicity: tukey(),
                ..AncovaSpec::default()
            };
            let res = run_kind(&variables_table(n, y), AnalysisKind::Ancova(spec)).unwrap();
            let label = format!("{ss_type:?} {label}");
            assert_no_effect(&res, &label);
            let slopes = tab_by_id(&res, "ancova-covariate-slopes");
            for row in &slopes.rows {
                assert_eq!((cell_num(&row[1]), cell_num(&row[2]), cell_p(&row[4])), (0.0, 0.0, 1.0), "{label}: slope");
            }
            for row in &tab_by_id(&res, "ancova-adjusted-means").rows {
                assert_eq!(cell_num(&row[2]), y(0), "{label}: adjusted mean");
            }
            assert!(!res.tabs.iter().flat_map(|t| &t.footnotes).any(|f| f.contains("NaN")), "{label}: NaN in a footnote");
        }
    });
}

#[test]
fn constant_response_has_no_effect_in_repeated_measures_factorial_anova() {
    for y in LEVELS {
        for (n, jitter) in [(3, false), (7, false), (7, true)] {
            let value = constant(y, jitter);
            for design in [Design::RowFactorMatched, Design::ColumnFactorMatched, Design::BothFactorsMatched] {
                for three_way in [false, true] {
                    let classical = FactorialAnovaSpec {
                        three_way,
                        max_interaction_order: if three_way { 3 } else { 2 },
                        repeated_measures: design,
                        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
                        multiplicity: tukey(),
                        ..FactorialAnovaSpec::default()
                    };
                    let mut specs = vec![classical.clone()];
                    for cov in [ResidualCovariance::CompoundSymmetry, ResidualCovariance::Unstructured, ResidualCovariance::Ar1] {
                        // AR(1) needs one ordered within-subject factor.
                        let within =
                            usize::from(three_way && design == Design::ColumnFactorMatched) + usize::from(design == Design::BothFactorsMatched);
                        if cov != ResidualCovariance::Ar1 || within == 0 {
                            specs.push(FactorialAnovaSpec {
                                mixed_effects_reml: true,
                                residual_covariance: cov,
                                sphericity_correction: RmSphericityCorrection::None,
                                ..classical.clone()
                            });
                        }
                    }
                    let sheet = if three_way { three_way_table(n, &value) } else { two_way_table(3, 2, n, &value) };
                    for spec in specs {
                        let label = format!(
                            "y={y} n={n} jitter={jitter} three_way={three_way} {design:?} reml={} {:?}",
                            spec.mixed_effects_reml, spec.residual_covariance
                        );
                        let res = run_kind(&sheet, AnalysisKind::FactorialAnova(spec)).unwrap_or_else(|e| panic!("{label}: {e}"));
                        assert_no_effect(&res, &label);
                    }
                }
            }
        }
    }
}

#[test]
fn constant_response_has_no_effect_in_one_way_and_nested_anova() {
    for_each_constant(|y, n, label| {
        let cols: Vec<Vec<f64>> = (0..3).map(|c| (0..n).map(|i| y(c * n + i)).collect()).collect();
        let sheet = col_sheet("c", &[("a", &cols[0]), ("b", &cols[1]), ("c", &cols[2])]);
        for method in [OneWayMethod::OrdinaryAnova, OneWayMethod::RepeatedMeasures] {
            for reml in [false, true] {
                let mut spec = OneWayAnovaSpec::for_method(method);
                if method == OneWayMethod::RepeatedMeasures {
                    spec.sphericity_correction = curvebook_doc::RmSphericityCorrection::GreenhouseGeisser;
                }
                spec.multiplicity = tukey();
                spec.mixed_effects_reml = reml;
                let res = run_kind(&sheet, AnalysisKind::OneWayAnova(spec)).unwrap();
                assert_no_effect(&res, &format!("{method:?} reml={reml} {label}"));
            }
        }
        let reps: Vec<Vec<f64>> = (0..6).map(|u| (0..n).map(|i| y(u * n + i)).collect()).collect();
        let units: Vec<&[f64]> = reps.iter().map(Vec::as_slice).collect();
        let nested = nested_sheet("n", &[("a", &units[..3]), ("b", &units[3..])]);
        let res = run_kind(&nested, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())).unwrap();
        assert_eq!((scalar(&res, "F (among groups)"), scalar(&res, "P value (groups)")), (0.0, 1.0), "nested {label}");
    });
}

/// Welch's test needs a standard error above zero in every group, so it refuses instead.
#[test]
fn constant_groups_are_refused_by_welch_anova() {
    let v = [7.4; 6];
    let sheet = col_sheet("c", &[("a", &v), ("b", &v), ("c", &v)]);
    let spec = OneWayAnovaSpec::for_method(OneWayMethod::WelchAnova);
    let err = run_kind(&sheet, AnalysisKind::OneWayAnova(spec)).unwrap_err();
    assert!(matches!(err, StatsError::ZeroVarianceGroups { ref groups, .. } if groups == &["a", "b", "c"]), "{err:?}");
}

/// F does not change when the response is shifted or rescaled, so a small effect on a large baseline
/// and nanomolar data give the F of the same steps in plain units.
#[test]
fn small_effects_on_a_large_baseline_and_nanomolar_data_are_still_analysed() {
    let step = |i: usize| ((i * 7) % 5) as f64 + if i.is_multiple_of(3) { 4.0 } else { 0.0 } + if (i / 6).is_multiple_of(3) { 4.0 } else { 0.0 };
    type View<'a> = (&'a str, &'a dyn Fn(usize) -> f64, f64);
    let views: [View<'_>; 2] = [("1e6 + 1e-3 steps", &|i| 1e6 + 1e-3 * step(i), 1e-5), ("nanomolar", &|i| 1e-9 * step(i), 1e-6)];
    let two = FactorialAnovaSpec::default();
    let rm = FactorialAnovaSpec {
        repeated_measures: Design::RowFactorMatched,
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        ..two.clone()
    };
    let reml = FactorialAnovaSpec { mixed_effects_reml: true, sphericity_correction: RmSphericityCorrection::None, ..rm.clone() };
    let three = FactorialAnovaSpec { three_way: true, max_interaction_order: 3, ..two.clone() };
    let multi = FactorialAnovaSpec { response_column: Some(0), multifactor_columns: vec![1, 2], ..two.clone() };
    let ancova = AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![4], ..AncovaSpec::default() };
    let run = |y: &dyn Fn(usize) -> f64| -> Vec<ResultSheet> {
        let grouped = two_way_table(3, 2, 6, y);
        let mut out: Vec<ResultSheet> = [&two, &rm, &reml].map(|s| run_kind(&grouped, AnalysisKind::FactorialAnova(s.clone())).unwrap()).into();
        out.push(run_kind(&three_way_table(6, y), AnalysisKind::FactorialAnova(three.clone())).unwrap());
        out.push(run_kind(&variables_table(6, y), AnalysisKind::FactorialAnova(multi.clone())).unwrap());
        out.push(run_kind(&variables_table(6, y), AnalysisKind::Ancova(ancova.clone())).unwrap());
        out
    };
    let plain = run(&step);
    for (label, y, tol) in views {
        for (i, (a, b)) in plain.iter().zip(run(y)).enumerate() {
            let mut largest = 0.0_f64;
            for s in a.scalars.iter().filter(|s| s.key.ends_with(": F") || s.key == "Group F") {
                largest = largest.max(s.value);
                assert_close(scalar(&b, &s.key), s.value, tol * s.value.max(1.0), &format!("{label} analysis {i} {}", s.key));
            }
            assert!(largest > 1.0, "{label} analysis {i}: no effect in the reference");
        }
    }
}

fn assert_no_zero_width_cis(res: &ResultSheet, label: &str) {
    for tab in &res.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                if let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = cell {
                    let scale = lo.abs().max(hi.abs());
                    assert!(
                        lo != hi && !(scale > 0.0 && (hi - lo).abs() <= 1e-12 * scale),
                        "{label}: tab `{}`[{r_idx},{c_idx}] emitted zero-width CI [{lo}, {hi}]",
                        tab.id
                    );
                }
            }
        }
    }
}

#[test]
fn friedman_and_kruskal_wallis_ignore_single_ulp_dust() {
    let a = [0.3_f64; 6];
    let b = [0.1_f64 + 0.2_f64; 6];
    let c = [0.3_f64; 6];
    assert_ne!(a[0].to_bits(), b[0].to_bits());
    let sheet = col_sheet("ulp-rank", &[("A", &a), ("B", &b), ("C", &c)]);

    let mut fr_spec = OneWayAnovaSpec::for_method(OneWayMethod::Friedman);
    fr_spec.multiplicity = MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, ..MultiplicitySpec::default() };
    let fr = run_kind(&sheet, AnalysisKind::OneWayAnova(fr_spec)).unwrap();
    assert_eq!(scalar(&fr, "Friedman Q"), 0.0);
    assert_eq!(scalar(&fr, "P value"), 1.0);
    assert_eq!(scalar(&fr, "Kendall's W"), 0.0);
    for pw in &fr.pairwise_comparisons {
        assert!(!pw.significant && pw.raw_p_or_q == 1.0, "Friedman Dunn false significance: {pw:?}");
    }

    let mut kw_spec = OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis);
    kw_spec.multiplicity = MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, ..MultiplicitySpec::default() };
    let kw = run_kind(&sheet, AnalysisKind::OneWayAnova(kw_spec)).unwrap();
    assert_eq!(scalar(&kw, "Kruskal-Wallis H"), 0.0);
    assert_eq!(scalar(&kw, "P value"), 1.0);
    for pw in &kw.pairwise_comparisons {
        assert!(!pw.significant && pw.raw_p_or_q == 1.0, "KW Dunn false significance: {pw:?}");
    }
}

#[test]
fn reml_omits_fake_likelihood_on_zero_variance_and_preserves_huge_offset_equivariance() {
    let c = [5.0; 6];
    let const_col = col_sheet("reml-const", &[("A", &c), ("B", &c), ("C", &c)]);
    let const_fac = two_way_table(3, 2, 5, &|_| 5.0);
    for cov in [ResidualCovariance::CompoundSymmetry, ResidualCovariance::Ar1, ResidualCovariance::Unstructured] {
        let mut ow_spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
        ow_spec.mixed_effects_reml = true;
        ow_spec.residual_covariance = cov;
        ow_spec.multiplicity = tukey();
        let res = run_kind(&const_col, AnalysisKind::OneWayAnova(ow_spec)).unwrap();
        for key in ["REML log-likelihood", "REML AIC", "REML BIC"] {
            assert!(res.lookup_scalar(key, None).is_none(), "1-way REML {cov:?} fabricated {key}");
        }
        assert_no_zero_width_cis(&res, &format!("1-way REML const {cov:?}"));
        assert!(!res.tabs.iter().flat_map(|t| &t.footnotes).any(|f| f.contains("NaN")));

        let fac_spec = FactorialAnovaSpec {
            repeated_measures: Design::RowFactorMatched,
            mixed_effects_reml: true,
            residual_covariance: cov,
            sphericity_correction: RmSphericityCorrection::None,
            multiplicity: tukey(),
            ..FactorialAnovaSpec::default()
        };
        let fres = run_kind(&const_fac, AnalysisKind::FactorialAnova(fac_spec)).unwrap();
        for key in ["REML log-likelihood", "REML AIC", "REML BIC"] {
            assert!(fres.lookup_scalar(key, None).is_none(), "2-way REML {cov:?} fabricated {key}");
        }
        assert_no_zero_width_cis(&fres, &format!("2-way REML const {cov:?}"));
        assert!(!fres.tabs.iter().flat_map(|t| &t.footnotes).any(|f| f.contains("NaN")));
    }

    // Huge-offset equivariance (1e12 + {0, 1, 2}-scale data) across CS, AR(1), and Unstructured REML.
    let g0 = [10.0, 11.0, 9.0, 12.0, 10.0, 12.0];
    let g1 = [13.0, 15.0, 12.0, 16.0, 14.0, 15.0];
    let g2 = [18.0, 20.0, 17.0, 21.0, 19.0, 20.0];
    let o0: Vec<f64> = g0.iter().map(|v| 1e12 + (v - 10.0)).collect();
    let o1: Vec<f64> = g1.iter().map(|v| 1e12 + (v - 10.0)).collect();
    let o2: Vec<f64> = g2.iter().map(|v| 1e12 + (v - 10.0)).collect();
    let base_sheet = col_sheet("reml-base", &[("A", &g0), ("B", &g1), ("C", &g2)]);
    let off_sheet = col_sheet("reml-off", &[("A", &o0), ("B", &o1), ("C", &o2)]);
    for cov in [ResidualCovariance::CompoundSymmetry, ResidualCovariance::Ar1, ResidualCovariance::Unstructured] {
        let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
        spec.mixed_effects_reml = true;
        spec.residual_covariance = cov;
        spec.multiplicity = MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() };
        let b = run_kind(&base_sheet, AnalysisKind::OneWayAnova(spec.clone())).unwrap();
        let o = run_kind(&off_sheet, AnalysisKind::OneWayAnova(spec)).unwrap();
        assert_close(scalar(&o, "P value"), scalar(&b, "P value"), 1e-4, &format!("REML 1e12 offset P {cov:?}"));
    }
}

#[test]
fn ancova_extreme_scales_and_degenerate_ci_guards() {
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_anova::{AncovaObservations, fit_general_ancova};

    let base_rows: Vec<(usize, Vec<f64>, f64)> = vec![
        (0, vec![1.0], 10.2),
        (0, vec![2.0], 12.1),
        (0, vec![3.0], 14.3),
        (0, vec![4.0], 16.0),
        (1, vec![1.0], 15.1),
        (1, vec![2.0], 17.3),
        (1, vec![3.0], 19.0),
        (1, vec![4.0], 21.2),
    ];
    let mk_obs = |scale: f64| AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("G"),
        group_levels: vec![String::from("A"), String::from("B")],
        covariate_names: vec![String::from("X")],
        rows: base_rows.iter().map(|(g, xs, y)| (*g, xs.clone(), *y * scale)).collect(),
        omitted_rows: 0,
    };
    let mult = tukey();
    let base = fit_general_ancova(&mk_obs(1.0), SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
    for scale in [1e-170_f64, 1e160_f64] {
        let s = fit_general_ancova(&mk_obs(scale), SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
        assert_close(s.group_term.f_statistic, base.group_term.f_statistic, 1e-8 * base.group_term.f_statistic.max(1.0), "ANCOVA group F");
        assert_close(s.group_term.p_value, base.group_term.p_value, 1e-8, "ANCOVA group P");
        assert_close(
            s.covariate_terms[0].f_statistic,
            base.covariate_terms[0].f_statistic,
            1e-8 * base.covariate_terms[0].f_statistic.max(1.0),
            "ANCOVA cov F",
        );
    }

    // Sheet-level ANCOVA at 1e-170 preserves Group P and non-zero-width CIs; at 1e160 fails cleanly.
    let mk_mv = |scale: f64| {
        let ys: Vec<Cell> = base_rows.iter().map(|(_, _, y)| Cell::number(*y * scale)).collect();
        let gs: Vec<Cell> = base_rows.iter().map(|(g, _, _)| Cell::text(if *g == 0 { "A" } else { "B" })).collect();
        let xs: Vec<Cell> = base_rows.iter().map(|(_, x, _)| Cell::number(x[0])).collect();
        mv_cells_sheet(
            "anc-scale",
            &[("Y", Some(VariableRole::Continuous), &ys), ("G", Some(VariableRole::Categorical), &gs), ("X", Some(VariableRole::Continuous), &xs)],
        )
    };
    let anc_spec = AnalysisKind::Ancova(AncovaSpec {
        response_column: 0,
        group_column: 1,
        covariate_columns: vec![2],
        multiplicity: tukey(),
        ..AncovaSpec::default()
    });
    let sheet_base = run_kind(&mk_mv(1.0), anc_spec.clone()).unwrap();
    let sheet_tiny = run_kind(&mk_mv(1e-170), anc_spec.clone()).unwrap();
    assert_close(scalar(&sheet_tiny, "Group P value"), scalar(&sheet_base, "Group P value"), 1e-8, "ANCOVA 1e-170 Group P value");
    assert_no_zero_width_cis(&sheet_tiny, "ANCOVA 1e-170");
    assert!(matches!(run_kind(&mk_mv(1e160), anc_spec.clone()), Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))));

    // Constant response and exact zero-residual ANCOVA omit zero-width CIs and undefined SE=0 slope inference.
    let const_res = run_kind(
        &variables_table(5, &|_| 7.4),
        AnalysisKind::Ancova(AncovaSpec {
            response_column: 0,
            group_column: 1,
            covariate_columns: vec![4],
            multiplicity: tukey(),
            ..AncovaSpec::default()
        }),
    )
    .unwrap();
    assert_no_zero_width_cis(&const_res, "ANCOVA constant");

    let exact_ys: Vec<Cell> = base_rows.iter().map(|(g, x, _)| Cell::number(5.0 + 2.0 * x[0] + if *g == 1 { 3.0 } else { 0.0 })).collect();
    let exact_gs: Vec<Cell> = base_rows.iter().map(|(g, _, _)| Cell::text(if *g == 0 { "A" } else { "B" })).collect();
    let exact_xs: Vec<Cell> = base_rows.iter().map(|(_, x, _)| Cell::number(x[0])).collect();
    let exact_mv = mv_cells_sheet(
        "anc-exact",
        &[
            ("Y", Some(VariableRole::Continuous), &exact_ys),
            ("G", Some(VariableRole::Categorical), &exact_gs),
            ("X", Some(VariableRole::Continuous), &exact_xs),
        ],
    );
    let exact_res = run_kind(&exact_mv, anc_spec).unwrap();
    assert_no_zero_width_cis(&exact_res, "ANCOVA exact_zero_resid");
    let slopes = tab_by_id(&exact_res, "ancova-covariate-slopes");
    assert_close(cell_num(&slopes.rows[0][1]), 2.0, 1e-12, "exact-fit slope estimate");
    assert_eq!(slopes.rows[0][2], ResultCell::Empty, "exact-fit slope SE must be omitted when residual error is zero");
    assert_eq!(slopes.rows[0][4], ResultCell::Empty, "exact-fit slope P must be omitted when residual error is zero");
}

#[test]
fn extreme_scale_subnormal_one_way_rm_two_way_and_constant_distinct_posthoc() {
    use curvebook_stats_anova::{fit_rm_three_way_anova, fit_rm_two_way_anova, fit_rm_two_way_split_plot_anova};

    let g0 = [10.0, 11.0, 9.0, 12.0, 10.0, 12.0];
    let g1 = [13.0, 15.0, 12.0, 16.0, 14.0, 15.0];
    let g2 = [18.0, 20.0, 17.0, 21.0, 19.0, 20.0];
    let base_sheet = col_sheet("ow-base", &[("A", &g0), ("B", &g1), ("C", &g2)]);
    let mut ow_tukey = OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova);
    ow_tukey.multiplicity = tukey();
    let base_res = run_kind(&base_sheet, AnalysisKind::OneWayAnova(ow_tukey.clone())).unwrap();
    for (lbl, scale) in [("1e-300", 1e-300_f64), ("min_pos", f64::MIN_POSITIVE), ("5e-324", 5e-324_f64)] {
        let s0: Vec<f64> = g0.iter().map(|v| v * scale).collect();
        let s1: Vec<f64> = g1.iter().map(|v| v * scale).collect();
        let s2: Vec<f64> = g2.iter().map(|v| v * scale).collect();
        let sheet = col_sheet("ow-tiny", &[("A", &s0), ("B", &s1), ("C", &s2)]);
        let res = run_kind(&sheet, AnalysisKind::OneWayAnova(ow_tukey.clone())).unwrap();
        if lbl != "5e-324" {
            assert_close(scalar(&res, "P value"), scalar(&base_res, "P value"), 1e-4, &format!("ordinary {lbl} P"));
        }
        assert_no_zero_width_cis(&res, &format!("ordinary {lbl}"));
        let mc = tab_by_id(&res, "multiple-comparisons");
        assert!(mc.rows.iter().all(|r| r[1].as_f64().is_some_and(|se| se > 0.0)), "ordinary {lbl}: positive SE expected");
    }

    // Overflowing SS/MS fails with typed DomainError on ordinary ANOVA and sphericity-assumed RM ANOVA.
    let big0: Vec<f64> = g0.iter().map(|v| v * 1e160).collect();
    let big1: Vec<f64> = g1.iter().map(|v| v * 1e160).collect();
    let big2: Vec<f64> = g2.iter().map(|v| v * 1e160).collect();
    let big_sheet = col_sheet("ow-big", &[("A", &big0), ("B", &big1), ("C", &big2)]);
    assert!(matches!(
        run_kind(&big_sheet, AnalysisKind::OneWayAnova(ow_tukey)),
        Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))
    ));
    let mut rm_none = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
    rm_none.multiplicity = MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() };
    assert!(matches!(run_kind(&big_sheet, AnalysisKind::OneWayAnova(rm_none)), Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))));

    // RM two-way (balanced + split-plot) and RM three-way scale invariance at 1e-170 and 1e160.
    let subj2: Vec<Vec<Vec<f64>>> = vec![
        vec![vec![10.1, 14.3], vec![15.2, 22.8]],
        vec![vec![11.4, 15.0], vec![16.1, 23.1]],
        vec![vec![12.0, 16.9], vec![16.5, 25.4]],
        vec![vec![13.3, 17.2], vec![18.4, 25.9]],
        vec![vec![13.9, 18.8], vec![18.7, 27.7]],
    ];
    let (rm2_base, _) = fit_rm_two_way_anova(&subj2, "A", "B", Design::BothFactorsMatched).unwrap();
    let sp_groups = vec![subj2[0..3].iter().map(|b| b[0].clone()).collect::<Vec<_>>(), subj2[2..5].iter().map(|b| b[1].clone()).collect::<Vec<_>>()];
    let sp_base = fit_rm_two_way_split_plot_anova(
        &sp_groups,
        ["G", "T"],
        Design::ColumnFactorMatched,
        SumOfSquaresType::TypeIII,
        true,
        RmSphericityCorrection::None,
    )
    .unwrap();
    let subj3: Vec<Vec<Vec<Vec<f64>>>> = (0..5)
        .map(|s| {
            let sf = s as f64;
            (0..2)
                .map(|a| {
                    (0..2)
                        .map(|b| {
                            (0..2)
                                .map(|c| {
                                    let noise = (((s * 7 + a * 5 + b * 3 + c * 2) % 11) as f64) * 0.17;
                                    5.0 + sf + 2.0 * a as f64 + 3.0 * b as f64 + 4.0 * c as f64 + 0.3 * (a * b + c) as f64 + noise
                                })
                                .collect()
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    let rm3_base = fit_rm_three_way_anova(&subj3, ["A", "B", "C"], [true, true, true], RmSphericityCorrection::None).unwrap();
    for scale in [1e-170_f64, 1e160_f64] {
        let s2: Vec<Vec<Vec<f64>>> = subj2.iter().map(|b| b.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect()).collect();
        let (rm2_s, _) = fit_rm_two_way_anova(&s2, "A", "B", Design::BothFactorsMatched).unwrap();
        for (ts, tb) in rm2_s.terms.iter().zip(&rm2_base.terms) {
            if let (Some(fs), Some(fb)) = (ts.f_statistic, tb.f_statistic) {
                assert_close(fs, fb, 1e-8 * fb.max(1.0), "rm_two_way F scale invariance");
            }
        }
        let sp_s_in: Vec<Vec<Vec<f64>>> = sp_groups.iter().map(|g| g.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect()).collect();
        let sp_s = fit_rm_two_way_split_plot_anova(
            &sp_s_in,
            ["G", "T"],
            Design::ColumnFactorMatched,
            SumOfSquaresType::TypeIII,
            true,
            RmSphericityCorrection::None,
        )
        .unwrap();
        for (ts, tb) in sp_s.anova.terms.iter().zip(&sp_base.anova.terms) {
            if let (Some(fs), Some(fb)) = (ts.f_statistic, tb.f_statistic) {
                assert_close(fs, fb, 1e-8 * fb.max(1.0), "split_plot F scale invariance");
            }
        }
        let s3: Vec<Vec<Vec<Vec<f64>>>> =
            subj3.iter().map(|x| x.iter().map(|y| y.iter().map(|z| z.iter().map(|&v| v * scale).collect()).collect()).collect()).collect();
        let rm3_s = fit_rm_three_way_anova(&s3, ["A", "B", "C"], [true, true, true], RmSphericityCorrection::None).unwrap();
        for (ts, tb) in rm3_s.anova.terms.iter().zip(&rm3_base.anova.terms) {
            if let (Some(fs), Some(fb)) = (ts.f_statistic, tb.f_statistic) {
                assert_close(fs, fb, 1e-8 * fb.max(1.0), "rm_three_way F scale invariance");
            }
        }
    }

    // Constant-distinct groups ([5,5,5], [6,6,6], [7,7,7]): omit undefined pooled-SE post-hoc comparisons.
    let cd_sheet = col_sheet("cd-567", &[("G1", &[5.0, 5.0, 5.0]), ("G2", &[6.0, 6.0, 6.0]), ("G3", &[7.0, 7.0, 7.0])]);
    for mult in [tukey(), MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() }] {
        let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova);
        spec.multiplicity = mult;
        let res = run_kind(&cd_sheet, AnalysisKind::OneWayAnova(spec)).unwrap();
        assert!(res.pairwise_comparisons.is_empty(), "constant-distinct pooled post-hoc should be omitted");
        assert!(res.checklist.iter().any(|c| c.assumption == "Post-hoc multiple comparisons" && c.status == ChecklistStatus::Warn));
        assert_no_zero_width_cis(&res, "constant_distinct_5_6_7");
    }
}

#[test]
fn additive_rm_zero_residual_per_group_ulp_dust_and_games_howell_zero_se_guards() {
    // 1. Additive O(1) RM blocks have zero residual variance even though column SDs are > 0:
    //    never reconstruct RM residual MSE from between-subject SDs, and omit undefined contrasts.
    let add_rm = col_sheet_hint(
        "add-rm",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("C1", &[10.0, 20.0, 30.0, 40.0]), ("C2", &[15.0, 25.0, 35.0, 45.0]), ("C3", &[20.0, 30.0, 40.0, 50.0])],
    );
    for (gg, method) in [
        (false, MultiplicityMethod::TukeyHsd),
        (false, MultiplicityMethod::LinearTrend),
        (true, MultiplicityMethod::TukeyHsd),
        (true, MultiplicityMethod::HolmBonferroni),
    ] {
        let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
        spec.sphericity_correction =
            if gg { curvebook_doc::RmSphericityCorrection::GreenhouseGeisser } else { curvebook_doc::RmSphericityCorrection::None };
        spec.multiplicity = MultiplicitySpec { method, ..MultiplicitySpec::default() };
        let res = run_kind(&add_rm, AnalysisKind::OneWayAnova(spec)).unwrap();
        assert!(res.pairwise_comparisons.is_empty(), "additive RM gg={gg} {method:?}: zero-SE contrasts must be omitted");
        assert!(res.checklist.iter().any(|c| c.assumption == "Post-hoc multiple comparisons" && c.status == ChecklistStatus::Warn));
        assert_no_zero_width_cis(&res, &format!("additive RM gg={gg} {method:?}"));
    }
    let mut rm_gg_lt = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
    rm_gg_lt.sphericity_correction = curvebook_doc::RmSphericityCorrection::GreenhouseGeisser;
    rm_gg_lt.multiplicity = MultiplicitySpec { method: MultiplicityMethod::LinearTrend, ..MultiplicitySpec::default() };
    let res_lt = run_kind(&add_rm, AnalysisKind::OneWayAnova(rm_gg_lt)).unwrap();
    let lt_tab = tab_by_id(&res_lt, "linear-trend");
    assert_eq!(lt_tab.rows[0][4], ResultCell::Empty, "RM GG linear trend F omitted on zero slope SE");
    assert_eq!(lt_tab.rows[0][5], ResultCell::Empty, "RM GG linear trend P omitted on zero slope SE");

    // 2. Per-group 1-ULP rounding dust at distinct group levels: Welch refuses; Ordinary omits zero-MSE post-hoc.
    let ulp_a = [0.3_f64, 0.3, 0.1 + 0.2, 0.1 + 0.2];
    let ulp_b = [1.3_f64, 1.3, 1.1 + 0.2, 1.1 + 0.2];
    let ulp_sheet = col_sheet("per-grp-ulp", &[("A", &ulp_a), ("B", &ulp_b)]);
    for wm in [OneWayMethod::WelchAnova, OneWayMethod::BrownForsytheAndWelch] {
        let err = run_kind(&ulp_sheet, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(wm))).unwrap_err();
        assert!(matches!(err, StatsError::ZeroVarianceGroups { .. }), "{wm:?}: expected ZeroVarianceGroups, got {err:?}");
    }
    let mut ord_ulp = OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova);
    ord_ulp.multiplicity = tukey();
    let res_ord = run_kind(&ulp_sheet, AnalysisKind::OneWayAnova(ord_ulp)).unwrap();
    assert!(res_ord.pairwise_comparisons.is_empty(), "per-group 1-ULP ordinary post-hoc should be omitted");
    assert_no_zero_width_cis(&res_ord, "per-group 1-ULP ordinary");

    // 3. Games-Howell / Tamhane T2 / Dunnett T3 on A=[5,5,5], B=[2,2,2], C=[1,2,3]:
    //    omit zero-SE A vs B while retaining valid finite A vs C and B vs C.
    let mix_sheet = col_sheet("gh-mix", &[("A", &[5.0, 5.0, 5.0]), ("B", &[2.0, 2.0, 2.0]), ("C", &[1.0, 2.0, 3.0])]);
    for method in [MultiplicityMethod::GamesHowell, MultiplicityMethod::TamhaneT2, MultiplicityMethod::DunnettT3] {
        let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova);
        spec.multiplicity = MultiplicitySpec { method, ..MultiplicitySpec::default() };
        let res = run_kind(&mix_sheet, AnalysisKind::OneWayAnova(spec)).unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 2, "{method:?}: expected A vs B omitted and 2 valid pairs kept");
        assert!(
            res.pairwise_comparisons.iter().all(|p| !(p.label_a == "A" && p.label_b == "B")),
            "{method:?}: zero-SE pair A vs B should be omitted"
        );
        let mc = tab_by_id(&res, "multiple-comparisons");
        assert!(mc.footnotes.iter().any(|f| f.contains("A vs B")), "{method:?}: missing omission footnote");
        assert_no_zero_width_cis(&res, &format!("gh-mix {method:?}"));
    }
}

#[test]
fn extreme_scale_run_blocked_rm_posthoc_summary_welch_and_nested_overflow_guards() {
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_anova::{
        FactorialObservations, RunBlockInput, fit_factorial_anova, ordinary_one_way_from_summary, run_blocked_comparison,
        unequal_variance_one_way_anova,
    };

    // 1. run_blocked_comparison at 1e-170 preserves positive SE, finite non-zero-width CI, and P value.
    let labels = vec![String::from("Ctrl"), String::from("Drug")];
    let mk_runs = |scale: f64| {
        vec![
            RunBlockInput {
                run_label: String::from("R1"),
                condition_replicates: vec![vec![10.0 * scale, 10.2 * scale], vec![14.5 * scale, 14.9 * scale]],
            },
            RunBlockInput {
                run_label: String::from("R2"),
                condition_replicates: vec![vec![12.1 * scale, 12.3 * scale], vec![17.2 * scale, 17.6 * scale]],
            },
            RunBlockInput {
                run_label: String::from("R3"),
                condition_replicates: vec![vec![11.0 * scale, 11.4 * scale], vec![15.1 * scale, 15.3 * scale]],
            },
            RunBlockInput {
                run_label: String::from("R4"),
                condition_replicates: vec![vec![13.2 * scale, 13.0 * scale], vec![18.8 * scale, 19.2 * scale]],
            },
        ]
    };
    let rb_base = run_blocked_comparison(&labels, &mk_runs(1.0), 0, ConfidenceLevel::DEFAULT_95).unwrap();
    let rb_tiny = run_blocked_comparison(&labels, &mk_runs(1e-170), 0, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(rb_tiny.contrasts[0].se_block > 0.0, "run_blocked 1e-170 se_block must stay > 0");
    assert!(rb_tiny.contrasts[0].ci_block.0 < rb_tiny.contrasts[0].ci_block.1, "run_blocked 1e-170 CI must have positive width");
    assert_close(rb_tiny.contrasts[0].p_value_block, rb_base.contrasts[0].p_value_block, 1e-8, "run_blocked 1e-170 P");

    // 2. Two-way and three-way RM factorial post-hoc at 1e-170 match unit scale without MSE underflow.
    let mk_2w = |scale: f64| {
        let vals =
            [[[10.1, 11.4, 12.0, 13.3, 13.9], [14.3, 15.0, 16.9, 17.2, 18.8]], [[15.2, 16.1, 16.5, 18.4, 18.7], [22.8, 23.1, 25.4, 25.9, 27.7]]];
        grouped_sheet_fill("rm2-tiny", 2, 2, 5, |c, r, s| Some(vals[r][c][s] * scale))
    };
    let rm2_spec = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: Design::BothFactorsMatched,
        sphericity_correction: RmSphericityCorrection::None,
        multiplicity: tukey(),
        ..FactorialAnovaSpec::default()
    });
    let rm2_base = run_kind(&mk_2w(1.0), rm2_spec.clone()).unwrap();
    let rm2_tiny = run_kind(&mk_2w(1e-170), rm2_spec).unwrap();
    assert_eq!(rm2_tiny.pairwise_comparisons.len(), rm2_base.pairwise_comparisons.len());
    for (a, b) in rm2_tiny.pairwise_comparisons.iter().zip(&rm2_base.pairwise_comparisons) {
        assert_close(a.raw_p_or_q, b.raw_p_or_q, 1e-8, "RM two-way 1e-170 post-hoc P");
    }
    assert_no_zero_width_cis(&rm2_tiny, "RM two-way 1e-170");

    // 3. ordinary_one_way_from_summary at 1e-200 matches unit scale; Welch/BF handles 1e308 and 5e-324.
    let sum_base = [group_input(0, "A", 6.0, 10.0, 1.2), group_input(1, "B", 6.0, 14.0, 1.5), group_input(2, "C", 6.0, 19.0, 1.1)];
    let sum_tiny: Vec<_> = sum_base.iter().map(|g| group_input(g.index, &g.label, g.n, g.mean * 1e-200, g.sd * 1e-200)).collect();
    let s_base = ordinary_one_way_from_summary(&sum_base, ConfidenceLevel::DEFAULT_95).unwrap();
    let s_tiny = ordinary_one_way_from_summary(&sum_tiny, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_close(s_tiny.f_statistic, s_base.f_statistic, 1e-8 * s_base.f_statistic.max(1.0), "summary ANOVA 1e-200 F");
    assert_close(s_tiny.p_value, s_base.p_value, 1e-8, "summary ANOVA 1e-200 P");

    let uv_big =
        [group_input(0, "A", 6.0, 0.4e308, 0.05e308), group_input(1, "B", 6.0, 0.6e308, 0.06e308), group_input(2, "C", 6.0, 0.8e308, 0.04e308)];
    let uv_big_res = unequal_variance_one_way_anova(&uv_big).unwrap();
    assert!(uv_big_res.welch_w.is_finite() && uv_big_res.brown_forsythe_f_star.is_finite() && uv_big_res.brown_forsythe_p.is_finite());

    let uv_sub = [group_input(0, "A", 6.0, 10.0 * 5e-324, 5e-324), group_input(1, "B", 6.0, 20.0 * 5e-324, 5e-324)];
    let uv_sub_res = unequal_variance_one_way_anova(&uv_sub).unwrap();
    assert!(uv_sub_res.welch_w.is_finite() && uv_sub_res.welch_w > 0.0 && uv_sub_res.brown_forsythe_f_star.is_finite());

    // 4. Nested ANOVA sheet at 1e160 fails cleanly with DomainError rather than dropping SS/MS/variance cells.
    let nt_big = nested_sheet(
        "nt-big",
        &[
            ("A", &[&[10.0e160, 10.4e160, 10.8e160], &[11.2e160, 11.6e160, 12.0e160]]),
            ("B", &[&[15.0e160, 15.5e160, 16.0e160], &[16.5e160, 17.0e160, 17.5e160]]),
        ],
    );
    assert!(matches!(
        run_kind(&nt_big, AnalysisKind::NestedComparison(NestedAnalysisSpec::default())),
        Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))
    ));

    // 5. Exact noiseless factorial clamps roundoff SS_residual to 0.0.
    let exact_fac = FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B")],
        factor_levels: vec![vec![String::from("A0"), String::from("A1")], vec![String::from("B0"), String::from("B1")]],
        rows: vec![
            (vec![0, 0], 10.3),
            (vec![0, 0], 10.3),
            (vec![0, 1], 12.3),
            (vec![0, 1], 12.3),
            (vec![1, 0], 13.3),
            (vec![1, 0], 13.3),
            (vec![1, 1], 15.3),
            (vec![1, 1], 15.3),
        ],
    };
    let fac_res = fit_factorial_anova(&exact_fac, 1, SumOfSquaresType::TypeIII).unwrap();
    assert_eq!(fac_res.ss_residual, 0.0, "exact noiseless factorial must clamp roundoff SS_residual to 0.0");
}

#[test]
fn subnormal_ten_group_and_rm_identical_groups_do_not_fabricate_significance() {
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_anova::{nested_one_way_anova, ordinary_one_way_anova, rm_one_way_anova};

    let pair = [3.0 * 5e-324_f64, 5.0 * 5e-324_f64];
    let labels = ["G0", "G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8", "G9"];
    let groups: Vec<(&str, &[f64])> = labels.iter().map(|&l| (l, pair.as_slice())).collect();
    let ow = ordinary_one_way_anova(&groups, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(ow.f_statistic, 0.0, "10 identical subnormal groups must have F == 0");
    assert_eq!(ow.p_value, 1.0, "10 identical subnormal groups must have P == 1");

    // 10 identical subnormal RM blocks (each row has equal conditions, subjects vary).
    let blocks: Vec<Vec<f64>> = (0..10)
        .map(|s| {
            let v = if s % 2 == 0 { 3.0 * 5e-324_f64 } else { 5.0 * 5e-324_f64 };
            vec![v; 4]
        })
        .collect();
    let rm = rm_one_way_anova(&blocks).unwrap();
    assert_eq!(rm.f_treatment, 0.0, "identical subnormal RM conditions must have F == 0");
    assert_eq!(rm.p_uncorrected, 1.0, "identical subnormal RM conditions must have P == 1");

    // Identical subnormal nested groups must also yield F == 0, P == 1.
    let sub_a = [3.0 * 5e-324_f64, 5.0 * 5e-324_f64];
    let sub_b = [4.0 * 5e-324_f64, 6.0 * 5e-324_f64];
    let nt = nested_table(&[("A", &[&sub_a, &sub_b]), ("B", &[&sub_a, &sub_b])]);
    let nr = nested_one_way_anova(&nt, true).unwrap();
    assert!(nr.f_among_groups <= 1e-12, "identical subnormal nested groups F={}", nr.f_among_groups);
    assert!(nr.p_among_groups >= 0.999, "identical subnormal nested groups P={}", nr.p_among_groups);
}

#[test]
fn ordinary_one_way_unbalanced_opposite_sign_1e308_matches_unit_scale() {
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats_anova::ordinary_one_way_anova;

    let a_unit = [-1.6, -1.4, -1.6, -1.4, -1.6, -1.4, -1.6, -1.4, -1.6, -1.4];
    let b_unit = [1.4, 1.6];
    let a_big = [-1.6e308, -1.4e308, -1.6e308, -1.4e308, -1.6e308, -1.4e308, -1.6e308, -1.4e308, -1.6e308, -1.4e308];
    let b_big = [1.4e308, 1.6e308];

    let unit = ordinary_one_way_anova(&[("A", &a_unit), ("B", &b_unit)], ConfidenceLevel::DEFAULT_95).unwrap();
    let big = ordinary_one_way_anova(&[("A", &a_big), ("B", &b_big)], ConfidenceLevel::DEFAULT_95).unwrap();

    assert!(big.f_statistic.is_finite() && big.f_statistic > 0.0, "expected finite positive F, got {}", big.f_statistic);
    assert!(
        (big.f_statistic - unit.f_statistic).abs() <= 1e-11 * unit.f_statistic,
        "1e308 F ({}) should match unit scale ({})",
        big.f_statistic,
        unit.f_statistic
    );
    assert!((big.p_value - unit.p_value).abs() <= 1e-12, "1e308 P ({}) should match unit scale ({})", big.p_value, unit.p_value);
    assert!((big.r_squared - unit.r_squared).abs() <= 1e-12, "1e308 R^2 ({}) should match unit scale ({})", big.r_squared, unit.r_squared);
    assert!(
        (big.effect_sizes.eta_squared - unit.effect_sizes.eta_squared).abs() <= 1e-12,
        "1e308 eta^2 ({}) should match unit scale ({})",
        big.effect_sizes.eta_squared,
        unit.effect_sizes.eta_squared
    );
}

#[test]
fn rm_subject_linear_trend_handles_huge_baseline_subject_and_near_overflow_scale() {
    // 1. A single 1e17-baseline subject alongside O(1) sloped subjects must NOT snap genuine slopes to 0.
    let sh_1e17 = col_sheet_hint(
        "rm-lt-1e17",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("T0", &[1e17, 10.0, 10.0, 10.0]), ("T1", &[1e17, 12.0, 15.0, 14.0]), ("T2", &[1e17, 14.0, 20.0, 18.0])],
    );
    let mut spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures);
    spec.sphericity_correction = curvebook_doc::RmSphericityCorrection::GreenhouseGeisser;
    spec.multiplicity = MultiplicitySpec { method: MultiplicityMethod::LinearTrend, ..MultiplicitySpec::default() };
    let res = run_kind(&sh_1e17, AnalysisKind::OneWayAnova(spec.clone())).unwrap();
    let lt = tab_by_id(&res, "linear-trend");
    assert!(cell_num(&lt.rows[0][0]) > 2.0, "1e17 baseline subject must not zero O(1) mean slope");
    assert!(cell_num(&lt.rows[0][1]) > 0.0, "1e17 baseline subject must not zero SE");
    assert!(scalar(&res, "Linear trend F") > 1.0 && scalar(&res, "Linear trend P") < 0.5);

    // 2. 1e14 offset with real varying O(1) slopes retains positive SE and finite F.
    let sh_1e14 = col_sheet_hint(
        "rm-lt-1e14",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("T0", &[1e14, 1e14, 1e14, 1e14]),
            ("T1", &[1e14 + 2.0, 1e14 + 5.0, 1e14 + 3.0, 1e14 + 4.0]),
            ("T2", &[1e14 + 4.0, 1e14 + 10.0, 1e14 + 6.0, 1e14 + 8.0]),
        ],
    );
    let res_14 = run_kind(&sh_1e14, AnalysisKind::OneWayAnova(spec.clone())).unwrap();
    let lt_14 = tab_by_id(&res_14, "linear-trend");
    assert!(cell_num(&lt_14.rows[0][1]) > 0.0, "1e14 offset must keep positive SE");
    assert!(scalar(&res_14, "Linear trend F").is_finite() && scalar(&res_14, "Linear trend F") > 10.0);

    // 3. 1e308-scale RM blocks compute finite F and P without row-sum overflow.
    let sh_308 = col_sheet_hint(
        "rm-lt-308",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("T0", &[0.1e308, 0.12e308, 0.08e308, 0.11e308]),
            ("T1", &[0.2e308, 0.25e308, 0.17e308, 0.22e308]),
            ("T2", &[0.3e308, 0.36e308, 0.29e308, 0.33e308]),
        ],
    );
    let res_308 = run_kind(&sh_308, AnalysisKind::OneWayAnova(spec)).unwrap();
    assert!(scalar(&res_308, "Linear trend F").is_finite() && scalar(&res_308, "Linear trend F") > 10.0);
    assert!(scalar(&res_308, "Linear trend P").is_finite() && scalar(&res_308, "Linear trend P") < 0.05);
}

#[test]
fn ancova_exact_zero_residual_omits_blank_f_zero_p_and_zero_emm_se() {
    // 1. Exact parallel-slope fit: Y = 5 + 2*X + 3*I(Group=B)
    let xs: Vec<Cell> = [1.0, 2.0, 3.0, 4.0, 1.0, 2.0, 3.0, 4.0].into_iter().map(Cell::number).collect();
    let gs: Vec<Cell> = ["A", "A", "A", "A", "B", "B", "B", "B"].into_iter().map(Cell::text).collect();
    let ys_par: Vec<Cell> = [7.0, 9.0, 11.0, 13.0, 10.0, 12.0, 14.0, 16.0].into_iter().map(Cell::number).collect();
    let mv_par = mv_cells_sheet(
        "anc-exact-par",
        &[("Y", Some(VariableRole::Continuous), &ys_par), ("G", Some(VariableRole::Categorical), &gs), ("X", Some(VariableRole::Continuous), &xs)],
    );
    let spec = AnalysisKind::Ancova(AncovaSpec {
        response_column: 0,
        group_column: 1,
        covariate_columns: vec![2],
        test_homogeneity_of_slopes: true,
        multiplicity: tukey(),
        ..AncovaSpec::default()
    });
    let res_par = run_kind(&mv_par, spec.clone()).unwrap();
    let tbl = tab_by_id(&res_par, "ancova-table");
    // Non-zero exact effects must omit BOTH F and P (never blank F + P < 0.0001).
    assert_eq!(tbl.rows[0][3], ResultCell::Empty, "exact-fit Group F must be omitted");
    assert_eq!(tbl.rows[0][4], ResultCell::Empty, "exact-fit Group P must be omitted");
    assert_eq!(tbl.rows[1][3], ResultCell::Empty, "exact-fit Covariate F must be omitted");
    assert_eq!(tbl.rows[1][4], ResultCell::Empty, "exact-fit Covariate P must be omitted");
    let emm = tab_by_id(&res_par, "ancova-adjusted-means");
    for row in &emm.rows {
        assert_eq!(row[3], ResultCell::Empty, "exact-fit adjusted mean SE must be omitted");
        assert_eq!(row[4], ResultCell::Empty, "exact-fit adjusted mean CI must be omitted");
    }

    // 2. Exact non-parallel-slope fit: Y = 5 + 2*X (Group A), Y = 5 + 4*X (Group B)
    let ys_nonpar: Vec<Cell> = [7.0, 9.0, 11.0, 13.0, 9.0, 13.0, 17.0, 21.0].into_iter().map(Cell::number).collect();
    let mv_nonpar = mv_cells_sheet(
        "anc-exact-nonpar",
        &[("Y", Some(VariableRole::Continuous), &ys_nonpar), ("G", Some(VariableRole::Categorical), &gs), ("X", Some(VariableRole::Continuous), &xs)],
    );
    let res_np = run_kind(&mv_nonpar, spec).unwrap();
    let hom = tab_by_id(&res_np, "ancova-homogeneity");
    assert_eq!(hom.rows[0][3], ResultCell::Empty, "exact non-parallel homogeneity F must be omitted");
    assert_eq!(hom.rows[0][4], ResultCell::Empty, "exact non-parallel homogeneity P must be omitted");
    assert!(!res_np.checklist.iter().any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("NaN") || m.contains("inf"))));
}
