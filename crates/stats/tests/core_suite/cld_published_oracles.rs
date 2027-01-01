//! Published worked-example oracles for compact letter display (CLD).
//!
//! References:
//! - Piepho, H.-P. (2004). "An Algorithm for a Letter-Based Representation of
//!   All-Pairwise Comparisons." *Journal of Computational and Graphical Statistics*,
//!   13(2), 456–466. <https://doi.org/10.1198/1061860043515>

use crate::multiplicity::assert_cld_invariants;
use crate::prelude::*;
use curvebook_stats::cld::{
    CldGroupInput, CldOptions, CldOrdering, CldPairwiseInput, column_letter_token, compute_cld, compute_cld_from_details, compute_cld_from_matrix,
};
use curvebook_stats::multiplicity::{GroupComparisonInput, PairwiseComparisonDetail};

#[test]
fn piepho_2004_table1_verbatim_twenty_variety_wheat_cld() {
    // Verbatim transcription of Piepho (2004, JCGS 13(2):456-466, Table 1 & Table 2, pp. 462-463):
    // 20 CIMMYT wheat varieties evaluated across 34 locations (Edwards-Berry alpha = 0.05).
    // 18 significant pairs out of 190 unordered pairs; insert-and-absorb produces 4 maximal
    // letter columns totaling 56 assignments (sizes 17, 17, 14, 8).
    let oracles =
        load_oracle("crates/stats/tests/oracles/posthoc_multiplicity_published.json", include_str!("../oracles/posthoc_multiplicity_published.json"));
    let case_id = "piepho_2004_table1_wheat_20_varieties";
    let case = oracles.case(case_id).expect("case");
    let adjusted_means = case.input_f64_vec(&oracles.file, "adjusted_means").expect("adjusted_means");
    let sig_pairs_raw = case.input_value(&oracles.file, "sig_pairs_1based").expect("sig_pairs_1based").as_array().expect("pair array");
    let sig_pairs_1based: Vec<(usize, usize)> = sig_pairs_raw
        .iter()
        .map(|pair| {
            let arr = pair.as_array().expect("pair");
            (arr[0].as_u64().expect("a1") as usize, arr[1].as_u64().expect("b1") as usize)
        })
        .collect();
    assert_eq!(sig_pairs_1based.len(), 18, "Piepho (2004) Table 1 has exactly 18 significant pairs");

    let groups: Vec<CldGroupInput> =
        adjusted_means.iter().enumerate().map(|(i, &mean)| CldGroupInput { index: i, label: format!("V{}", i + 1), mean }).collect();

    let mut sig = vec![vec![false; 20]; 20];
    for &(a1, b1) in &sig_pairs_1based {
        sig[a1 - 1][b1 - 1] = true;
        sig[b1 - 1][a1 - 1] = true;
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("verbatim Piepho 2004 Table 1 CLD");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);

    let assert_piepho_result = |cld: &curvebook_stats::cld::CldResult| {
        let total_assignments: usize = cld.sorted_assignments.iter().map(|a| a.letter_columns.len()).sum();
        let mut counts_by_idx = vec![0_i64; 20];
        let mut col_sizes = vec![0_i64; cld.letter_count];
        for a in &cld.sorted_assignments {
            counts_by_idx[a.group_index] = a.letter_columns.len() as i64;
            for &c in &a.letter_columns {
                col_sizes[c] += 1;
            }
        }
        col_sizes.sort_unstable_by(|a, b| b.cmp(a));
        oracles.assert_case(
            case_id,
            &[
                ("letter_count", cld.letter_count.into()),
                ("total_assignments", total_assignments.into()),
                ("letter_counts_by_idx", counts_by_idx.into()),
                ("sorted_clique_sizes", col_sizes.into()),
            ],
        );
    };

    assert_piepho_result(&res);

    // Wire `compute_cld` and `compute_cld_from_details` directly on the published Piepho (2004)
    // Table 1 dataset alongside `CldResult::assignment_for_group`, `letters_for_label`, and
    // `column_letter_token` to verify full API parity.
    let mut pairwise_inputs = Vec::with_capacity(190);
    let mut pairwise_details = Vec::with_capacity(190);
    for i in 0..20 {
        for j in (i + 1)..20 {
            let is_sig = sig[i][j];
            let p_val = if is_sig { 0.01 } else { 0.50 };
            pairwise_inputs.push(CldPairwiseInput { group_a: i, group_b: j, p_value: Some(p_val), significant: is_sig });
            pairwise_details.push(PairwiseComparisonDetail {
                group_a: i,
                group_b: j,
                label_a: format!("V{}", i + 1),
                label_b: format!("V{}", j + 1),
                mean_diff: adjusted_means[i] - adjusted_means[j],
                se_diff: 0.1,
                statistic: if is_sig { 3.5 } else { 0.5 },
                df: 33.0,
                raw_p: p_val,
                adjusted_p_or_q: p_val,
                is_fdr_q: false,
                significant: is_sig,
                significance_alpha: Some(0.05),
                ci: None,
            });
        }
    }
    let res_direct = compute_cld(&groups, &pairwise_inputs, CldOptions::default()).expect("compute_cld Piepho 2004");
    assert_eq!(res_direct, res);
    assert_piepho_result(&res_direct);

    let comp_groups: Vec<GroupComparisonInput> = adjusted_means
        .iter()
        .enumerate()
        .map(|(i, &mean)| GroupComparisonInput { index: i, label: format!("V{}", i + 1), n: 34.0, mean, sd: 0.5 })
        .collect();
    let res_details = compute_cld_from_details(&comp_groups, &pairwise_details, CldOptions::default()).expect("compute_cld_from_details Piepho 2004");
    assert_eq!(res_details, res);
    assert_piepho_result(&res_details);

    for i in 0..20 {
        let lbl = format!("V{}", i + 1);
        let asg = res_direct.assignment_for_group(i).expect("assignment_for_group");
        assert_eq!(res_direct.letters_for_label(&lbl), Some(asg.letters.as_str()));
        let expected_token: String = asg.letter_columns.iter().map(|&c| column_letter_token(c, false)).collect();
        assert_eq!(asg.letters, expected_token);
    }
}

#[test]
fn cld_source_caption_matches_executed_trimmed_means_dunnett_t3_fallback() {
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod};
    use curvebook_stats::cld::describe_cld_source;

    use crate::common::{col_sheet, run_kind};

    let sheet = col_sheet(
        "trimmed-cld",
        &[
            ("A", &[1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0]),
            ("B", &[5.0, 6.0, 6.5, 7.0, 7.5, 8.0, 9.0]),
            ("C", &[10.0, 11.0, 11.5, 12.0, 12.5, 13.0, 14.0]),
        ],
    );
    for requested in [
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::Dunnett { control_column: 0 },
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::Duncan,
    ] {
        let rs = run_kind(
            &sheet,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::TrimmedMeansAnova,
                multiplicity: MultiplicitySpec { method: requested, threshold: 0.05, ..MultiplicitySpec::default() },
                ..Default::default()
            }),
        )
        .expect("trimmed-means ANOVA with SMM fallback");
        let meta = describe_cld_source(&rs, None);
        assert!(
            meta.test_name.contains("Dunnett") && meta.test_name.contains("T3"),
            "requested {requested:?} on TrimmedMeansAnova must credit Dunnett's T3 in CLD caption, got {:?}",
            meta.test_name
        );
    }
}

#[test]
fn survival_letter_caption_names_pairwise_log_rank_and_the_executed_adjustment() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, MultiplicityMethod, MultiplicitySpec, ResultSheet, SurvivalAnalysisSpec};

    let kind = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: false,
        gehan_breslow_wilcoxon: true,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        status_codes: None,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    });
    let res = ResultSheet::new(AnalysisSpec::new("r", "d", kind).expect("spec")).expect("result sheet");
    let caption = format!("{:?}", curvebook_stats::cld::describe_cld_source(&res, None));
    assert!(caption.contains("pairwise log-rank") && caption.contains("Bonferroni"), "{caption}");
    assert!(!caption.contains("Gehan") && !caption.contains("Tukey"), "{caption}");
}
