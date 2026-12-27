use curvebook_doc::{MultiplicityMethod, MultiplicitySpec};

use super::{GroupComparisonInput, compare_groups_pairwise};

/// Cross-validated against R 4.5.2 (`p.adjust(..., "holm")` and exact Duncan Studentized range
/// `1 - (1 - ptukey(q, span, df, lower.tail = FALSE))^(1 / (span - 1))` with step-down monotonicity).
#[test]
fn d1_oracle_holm_bonferroni_and_duncan_match_r_4_5_2() -> Result<(), Box<dyn std::error::Error>> {
    let oracles =
        curvebook_testkit::oracle::CaseFile::from_json_str("unit_oracles.json", include_str!("../../stats/tests/oracles/unit_oracles.json"))?;
    let groups = vec![
        GroupComparisonInput { index: 0, label: String::from("A"), n: 5.0, mean: 10.4, sd: 0.45 },
        GroupComparisonInput { index: 1, label: String::from("B"), n: 5.0, mean: 12.2, sd: 0.32 },
        GroupComparisonInput { index: 2, label: String::from("C"), n: 6.0, mean: 14.0, sd: 0.37 },
        GroupComparisonInput { index: 3, label: String::from("D"), n: 4.0, mean: 18.0, sd: 0.39 },
    ];
    let mse = 0.15125;
    let df = 16.0;

    let holm_spec = MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, threshold: 0.05, ..MultiplicitySpec::default() };
    let holm = compare_groups_pairwise(&groups, mse, df, &holm_spec)?;
    for det in &holm {
        assert!(det.ci.is_none());
    }

    let dunc_spec = MultiplicitySpec { method: MultiplicityMethod::Duncan, threshold: 0.05, ..MultiplicitySpec::default() };
    let dunc = compare_groups_pairwise(&groups, mse, df, &dunc_spec)?;
    let snk_spec = MultiplicitySpec { method: MultiplicityMethod::NewmanKeuls, threshold: 0.05, ..MultiplicitySpec::default() };
    let snk = compare_groups_pairwise(&groups, mse, df, &snk_spec)?;
    let tuk_spec = MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..MultiplicitySpec::default() };
    let tuk = compare_groups_pairwise(&groups, mse, df, &tuk_spec)?;
    for (idx, ((d, s), t)) in dunc.iter().zip(&snk).zip(&tuk).enumerate() {
        assert!(d.adjusted_p_or_q <= s.adjusted_p_or_q + 1e-15, "Duncan <= SNK violated at {idx}");
        assert!(s.adjusted_p_or_q <= t.adjusted_p_or_q + 1e-15, "SNK <= Tukey violated at {idx}");
        assert!(d.ci.is_none());
    }
    oracles.assert_case(
        "multiplicity_holm_duncan_wide_sep",
        &[
            ("holm_p", holm.iter().map(|d| d.adjusted_p_or_q).collect::<Vec<_>>().into()),
            ("duncan_p", dunc.iter().map(|d| d.adjusted_p_or_q).collect::<Vec<_>>().into()),
        ],
    );

    // Moderate-separation unbalanced dataset (p in [1e-4, 0.2]): verifies exact Studentized-range
    // protection-level inversion against R 4.5.2 to 6+ significant digits.
    let mod_groups = vec![
        GroupComparisonInput { index: 0, label: String::from("A"), n: 5.0, mean: 10.0, sd: 0.6 },
        GroupComparisonInput { index: 1, label: String::from("B"), n: 5.0, mean: 10.6, sd: 0.6 },
        GroupComparisonInput { index: 2, label: String::from("C"), n: 6.0, mean: 11.4, sd: 0.6 },
        GroupComparisonInput { index: 3, label: String::from("D"), n: 4.0, mean: 12.1, sd: 0.6 },
    ];
    let mod_holm = compare_groups_pairwise(&mod_groups, 0.36, 16.0, &holm_spec)?;
    let mod_dunc = compare_groups_pairwise(&mod_groups, 0.36, 16.0, &dunc_spec)?;
    oracles.assert_case(
        "multiplicity_holm_duncan_moderate_sep",
        &[
            ("holm_p", mod_holm.iter().map(|d| d.adjusted_p_or_q).collect::<Vec<_>>().into()),
            ("duncan_p", mod_dunc.iter().map(|d| d.adjusted_p_or_q).collect::<Vec<_>>().into()),
        ],
    );
    Ok(())
}

/// Reference `O(m^2)` Hommel (1988) closed-testing implementation kept as a test oracle for
/// the linear-time Meijer, Krebs & Goeman (2019) implementation.
fn hommel_adjust_quadratic_oracle(raw_p: &[f64]) -> Vec<f64> {
    use curvebook_math::SafeClamp;
    let m = raw_p.len();
    if m == 0 {
        return Vec::new();
    }
    let mut order: Vec<(usize, f64)> = raw_p.iter().copied().enumerate().map(|(i, p)| (i, p.clamp_or_lo(0.0, 1.0))).collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut sorted_adj: Vec<f64> = order.iter().map(|&(_, p)| p).collect();
    let mut c_by_start = vec![0.0_f64; m];
    c_by_start[m - 1] = order[m - 1].1;
    for j in 2..=m {
        let start = m - j;
        let jf = j as f64;
        let mut d_j = f64::INFINITY;
        for k in 2..=j {
            d_j = d_j.min(jf * order[start + k - 1].1 / (k as f64));
        }
        c_by_start[start] = (jf * order[start].1).min(d_j);
        for r in 0..start {
            let cand = (jf * order[r].1).min(d_j);
            if cand > sorted_adj[r] {
                sorted_adj[r] = cand;
            }
        }
    }
    let mut prefix_max_c = 0.0_f64;
    for (r, adj_r) in sorted_adj.iter_mut().enumerate() {
        prefix_max_c = prefix_max_c.max(c_by_start[r]);
        *adj_r = (*adj_r).max(prefix_max_c).clamp_or_lo(0.0, 1.0);
    }
    let mut out = vec![0.0_f64; m];
    for (&(orig_idx, _), adj) in order.iter().zip(sorted_adj) {
        out[orig_idx] = adj;
    }
    out
}

#[test]
fn linear_hommel_matches_quadratic_oracle_on_random_tied_and_edge_cases() {
    let edge_cases: &[&[f64]] = &[
        &[],
        &[0.03],
        &[0.0, 0.0, 0.0],
        &[1.0, 1.0, 1.0, 1.0],
        &[0.001, 0.002, 0.9],
        &[0.01, 0.01, 0.01, 0.04, 0.04, 0.5, 0.5, 0.99],
        &[0.05, 0.001, 0.02, 0.02, 0.8, 0.0001, 0.3, 0.04],
    ];
    for (case_idx, case) in edge_cases.iter().enumerate() {
        let fast = super::hommel_adjust_finite(case);
        let slow = hommel_adjust_quadratic_oracle(case);
        assert_eq!(fast.len(), slow.len(), "case {case_idx}");
        for (i, (&f, &s)) in fast.iter().zip(&slow).enumerate() {
            assert!((f - s).abs() <= 1e-14, "case {case_idx} idx {i}: fast={f} slow={s}");
        }
    }

    // Deterministic PRNG tests across varied sizes and distributions (uniform, log-uniform, heavy ties).
    let mut state: u64 = 0x5EED_C0DE_1243_0001;
    let mut next_u64 = || -> u64 {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        state
    };
    for m in [2_usize, 3, 5, 10, 25, 64, 150] {
        for mode in 0..3 {
            let mut raw = Vec::with_capacity(m);
            for _ in 0..m {
                let u = ((next_u64() >> 11) as f64) / ((1_u64 << 53) as f64);
                let p = match mode {
                    0 => u,
                    1 => 10.0_f64.powf(-6.0 * u),
                    _ => ((u * 8.0).floor() / 8.0).min(1.0),
                };
                raw.push(p);
            }
            let fast = super::hommel_adjust_finite(&raw);
            let slow = hommel_adjust_quadratic_oracle(&raw);
            for (i, (&f, &s)) in fast.iter().zip(&slow).enumerate() {
                assert!((f - s).abs() <= 1e-14, "m={m} mode={mode} idx={i}: fast={f} slow={s}");
            }
        }
    }
}
