#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod,
    SheetId, TableArchetype,
};
use curvebook_math::dist::student_t_two_sided_p;

use super::families::{CriticalValueMemo, compare_independent_newman_keuls};
use super::{NamedSliceContrast, welch_two_slice_stats};
use crate::{StatsError, run_analysis};

/// `CB-1102`: a between-subject level whose SD overflows `f64::MAX` must give a conservative
/// `se = +Inf` (p = 1), not `se = 0` (p = 0), in the RM Welch between-level contrast.
#[test]
fn welch_two_slice_stats_keeps_overflowed_sd_infinite() {
    let (diff, se, df) = welch_two_slice_stats(&[-1.5e308, 1.5e308], &[0.0, 1.0]).unwrap();
    assert!(diff.abs() <= 1.0 && se == f64::INFINITY && df == 1.0, "diff={diff}, se={se}, df={df}");
    let p = student_t_two_sided_p(diff / se, df).unwrap();
    assert!((p - 1.0).abs() < 1e-12, "p={p}");
}

#[test]
fn critical_value_is_computed_once_per_distinct_df_and_errors_are_not_cached() {
    let mut memo = CriticalValueMemo::new();
    let mut calls = 0usize;
    let mut eval = |memo: &mut CriticalValueMemo, df: f64| {
        memo.get(6, 3, df, |d| {
            calls += 1;
            Ok(d.sqrt())
        })
        .unwrap()
    };
    // A pooled-df family of many pairs evaluates the inverse once; values stay bit-identical.
    let first = eval(&mut memo, 37.0);
    for _ in 0..500 {
        assert_eq!(eval(&mut memo, 37.0).to_bits(), first.to_bits());
    }
    // Welch-style families with distinct df evaluate each df once.
    for df in [12.5, 19.25, 12.5, 19.25] {
        assert_eq!(eval(&mut memo, df).to_bits(), df.sqrt().to_bits());
    }
    assert_eq!(calls, 3);

    // A failed inversion propagates and is retried rather than cached.
    let err = memo.get(6, 3, 4.0, |_| Err(StatsError::InvalidParameter { name: "df", value: 4.0 }));
    assert!(err.is_err());
    assert_eq!(memo.get(6, 3, 4.0, |d| Ok(d * 2.0)).unwrap(), 8.0);
    // Different family sizes at the same df are separate entries.
    assert_eq!(memo.get(7, 3, 37.0, |d| Ok(d + 1.0)).unwrap(), 38.0);
}

#[test]
fn critical_value_memo_max_isf_separates_alpha_levels() {
    let mut shared = CriticalValueMemo::new();
    let q_05 = shared.max_isf(0.05, 1, 4, 20.0).unwrap();
    let q_01 = shared.max_isf(0.01, 1, 4, 20.0).unwrap();
    assert!(q_01 > q_05 + 0.5, "alpha=0.01 critical value ({q_01}) must exceed alpha=0.05 ({q_05})");

    let mut fresh_05 = CriticalValueMemo::new();
    let mut fresh_01 = CriticalValueMemo::new();
    assert_eq!(q_05.to_bits(), fresh_05.max_isf(0.05, 1, 4, 20.0).unwrap().to_bits());
    assert_eq!(q_01.to_bits(), fresh_01.max_isf(0.01, 1, 4, 20.0).unwrap().to_bits());
    // Cache hits return bit-identical values for each alpha.
    assert_eq!(shared.max_isf(0.05, 1, 4, 20.0).unwrap().to_bits(), q_05.to_bits());
    assert_eq!(shared.max_isf(0.01, 1, 4, 20.0).unwrap().to_bits(), q_01.to_bits());
}

#[test]
fn rm_nonsphericity_duncan_exceeds_raw_p_and_matches_studentized_range() -> Result<(), Box<dyn std::error::Error>> {
    // 1a. Independent 2-level slice contrasts (N6-2): each slice spans c = 2 means, so Duncan
    //     protection alpha_2 = alpha coincides with step-down SNK across m_rem slices.
    let df = 12.0;
    let entries = [
        NamedSliceContrast { id_a: 0, id_b: 3, label_a: "A", label_b: "D", diff: 3.0, se: 1.0, df },
        NamedSliceContrast { id_a: 0, id_b: 2, label_a: "A", label_b: "C", diff: 2.5, se: 1.0, df },
        NamedSliceContrast { id_a: 0, id_b: 1, label_a: "A", label_b: "B", diff: 2.0, se: 1.0, df },
    ];
    let stats: Vec<f64> = entries.iter().map(|e| e.diff / e.se).collect();
    let raw_p: Vec<f64> = stats.iter().map(|&t| student_t_two_sided_p(t, df)).collect::<Result<_, _>>()?;
    let mut memo = CriticalValueMemo::new();
    let duncan = compare_independent_newman_keuls(&entries, &stats, &raw_p, 0.05, &mut memo, true)?;
    let snk = compare_independent_newman_keuls(&entries, &stats, &raw_p, 0.05, &mut memo, false)?;
    for i in 0..3 {
        assert!((duncan[i].adjusted_p_or_q - snk[i].adjusted_p_or_q).abs() < 1e-12, "2-level slice Duncan == SNK at {i}");
    }
    assert!(duncan[0].adjusted_p_or_q > raw_p[0] + 1e-3);
    assert!((duncan[2].adjusted_p_or_q - raw_p[2]).abs() < 1e-12, "final 1-slice step equals raw_p");

    // 1b. Direct 4-mean Duncan contrast-family check against R 4.5.2 Studentized range formula:
    //     df = 12, span 4 (t = 3.0) -> 0.016051, span 3 (t = 2.5) -> 0.034091.
    let levels = vec![(0, "A".into()), (1, "B".into()), (2, "C".into()), (3, "D".into())];
    let level_means = vec![Some(0.0), Some(1.0), Some(2.5), Some(3.0)];
    let pairs = vec![
        (0, 3, super::ContrastEstimate { diff: -3.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (0, 2, super::ContrastEstimate { diff: -2.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (1, 3, super::ContrastEstimate { diff: -2.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (0, 1, super::ContrastEstimate { diff: -1.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (1, 2, super::ContrastEstimate { diff: -1.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (2, 3, super::ContrastEstimate { diff: -0.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
    ];
    let mspec = MultiplicitySpec { method: MultiplicityMethod::Duncan, ..MultiplicitySpec::default() };
    let (fam_dunc, _) = super::compare_contrast_family(super::ContrastFamilyEval {
        levels: &levels,
        level_means: &level_means,
        mult_spec: &mspec,
        confidence: curvebook_math::ConfidenceLevel::DEFAULT_95,
        n_slices: 1,
        pairs,
    })?;
    let oracles = curvebook_testkit::oracle::CaseFile::from_json_str("unit_oracles.json", include_str!("../../../tests/oracles/unit_oracles.json"))?;
    oracles.assert_case(
        "posthoc_duncan_4mean_df12",
        &[("span4_adjusted_p", fam_dunc[0].adjusted_p_or_q.into()), ("span3_adjusted_p", fam_dunc[1].adjusted_p_or_q.into())],
    );

    // 2. End-to-end non-sphericity RM one-way ANOVA (Geisser-Greenhouse) with Duncan vs Fisher LSD vs SNK.
    let mut tbl = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 6)?;
    let data = [
        ("T0", [10.0, 11.2, 9.8, 10.5, 10.9, 10.1]),
        ("T1", [10.7, 11.8, 10.9, 11.1, 11.5, 10.9]),
        ("T2", [11.6, 12.9, 11.4, 12.2, 12.8, 12.0]),
        ("T3", [13.2, 15.1, 12.6, 14.0, 14.9, 13.7]),
    ];
    for (c, (title, vals)) in data.into_iter().enumerate() {
        tbl.data_sets[c].title = String::from(title);
        for (r, v) in vals.into_iter().enumerate() {
            tbl.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("rm-duncan"), "RM Non-Sphericity", TableArchetype::Column(tbl))?;
    let run_rm = |method: MultiplicityMethod| -> Result<Vec<f64>, Box<dyn std::error::Error>> {
        let spec = AnalysisSpec::new(
            SheetId::new("res-rm"),
            SheetId::new("rm-duncan"),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                multiplicity: MultiplicitySpec { method, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )?;
        let rs = run_analysis(&ds, &spec)?;
        Ok(rs.pairwise_comparisons.iter().map(|p| p.raw_p_or_q).collect())
    };
    let p_lsd = run_rm(MultiplicityMethod::FisherLsd)?;
    let p_dunc = run_rm(MultiplicityMethod::Duncan)?;
    let p_snk = run_rm(MultiplicityMethod::NewmanKeuls)?;
    assert_eq!(p_dunc.len(), 6);
    let strictly_adjusted = p_dunc.iter().zip(&p_lsd).filter(|&(&d, &raw)| d > raw * 1.05 && d > raw + 1e-12).count();
    assert!(strictly_adjusted >= 3, "expected RM non-sphericity Duncan to adjust multi-span contrasts above raw_p: {p_dunc:?} vs {p_lsd:?}");
    for i in 0..6 {
        assert!(p_dunc[i] >= p_lsd[i] - 1e-12 && p_dunc[i] <= p_snk[i] + 1e-12, "pair {i}: lsd={} dunc={} snk={}", p_lsd[i], p_dunc[i], p_snk[i]);
    }
    Ok(())
}
