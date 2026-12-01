//! Published worked-example oracles for compact letter display (CLD).
//!
//! References:
//! - Piepho, H.-P. (2004). "An Algorithm for a Letter-Based Representation of
//!   All-Pairwise Comparisons." *Journal of Computational and Graphical Statistics*,
//!   13(2), 456–466. <https://doi.org/10.1198/1061860043515>

use curvebook_stats::cld::{CldGroupInput, CldOptions, CldOrdering, compute_cld_from_matrix};

use crate::r1011_cld_piepho_oracles::assert_cld_invariants;

#[test]
fn piepho_2004_table1_verbatim_twenty_variety_wheat_cld() {
    // Verbatim transcription of Piepho (2004, JCGS 13(2):456-466, Table 1 & Table 2, pp. 462-463):
    // 20 CIMMYT wheat varieties evaluated across 34 locations (Edwards-Berry alpha = 0.05).
    // 18 significant pairs out of 190 unordered pairs; insert-and-absorb produces 4 maximal
    // letter columns totaling 56 assignments (sizes 17, 17, 14, 8).
    let adjusted_means: [f64; 20] =
        [3.85, 4.11, 3.88, 4.04, 4.15, 4.01, 4.18, 3.99, 4.06, 4.20, 4.02, 3.70, 4.03, 4.03, 4.01, 4.03, 3.89, 4.18, 4.02, 3.42];
    let groups: Vec<CldGroupInput> =
        adjusted_means.iter().enumerate().map(|(i, &mean)| CldGroupInput { index: i, label: format!("V{}", i + 1), mean }).collect();

    // 1-based significant pairs from Piepho (2004) Table 1, converted to 0-based indices.
    let sig_pairs_1based: &[(usize, usize)] = &[
        (2, 20),
        (3, 18),
        (3, 20),
        (4, 20),
        (5, 12),
        (5, 20),
        (6, 20),
        (7, 12),
        (7, 20),
        (9, 20),
        (10, 12),
        (10, 20),
        (11, 20),
        (12, 16),
        (12, 18),
        (13, 20),
        (16, 20),
        (18, 20),
    ];
    assert_eq!(sig_pairs_1based.len(), 18, "Piepho (2004) Table 1 has exactly 18 significant pairs");

    let mut sig = vec![vec![false; 20]; 20];
    for &(a1, b1) in sig_pairs_1based {
        sig[a1 - 1][b1 - 1] = true;
        sig[b1 - 1][a1 - 1] = true;
    }

    let res = compute_cld_from_matrix(&groups, &sig, CldOptions::default()).expect("verbatim Piepho 2004 Table 1 CLD");
    assert_cld_invariants(&res, &groups, |a, b| sig[a][b], CldOrdering::DescendingMean);

    assert_eq!(res.letter_count, 4, "Piepho (2004) Table 2 IA has exactly 4 letter columns");
    let total_assignments: usize = res.sorted_assignments.iter().map(|a| a.letter_columns.len()).sum();
    assert_eq!(total_assignments, 56, "Piepho (2004) Table 2 IA has exactly 56 letter assignments");

    // Verify exact letter counts per variety match Table 2 IA column:
    // 4 letters: V1, V8, V14, V15, V17, V19 (6 varieties)
    // 3 letters: V2, V4, V6, V9, V11, V13 (6 varieties)
    // 2 letters: V3, V5, V7, V10, V12, V16 (6 varieties)
    // 1 letter:  V18, V20 (2 varieties)
    let expected_counts_by_idx: [usize; 20] = [4, 3, 2, 3, 2, 3, 2, 4, 3, 2, 3, 2, 3, 4, 4, 2, 4, 1, 4, 1];
    for a in &res.sorted_assignments {
        assert_eq!(
            a.letter_columns.len(),
            expected_counts_by_idx[a.group_index],
            "variety V{} letter count mismatch vs Piepho (2004) Table 2 IA",
            a.group_index + 1
        );
    }

    // Verify the exact 4 maximal clique sizes (17, 17, 14, 8) match Table 2 IA columns a, b, c, d.
    let mut col_sizes = vec![0usize; res.letter_count];
    for a in &res.sorted_assignments {
        for &c in &a.letter_columns {
            col_sizes[c] += 1;
        }
    }
    col_sizes.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(col_sizes, vec![17, 17, 14, 8]);
}
