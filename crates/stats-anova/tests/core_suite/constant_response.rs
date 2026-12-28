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
        for method in [OneWayMethod::OrdinaryAnova, OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }] {
            for reml in [false, true] {
                let mut spec = OneWayAnovaSpec::for_method(method);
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
