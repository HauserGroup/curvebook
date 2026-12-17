#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::reset_h_inv_identity;

#[test]
fn reset_h_inv_identity_overwrites_dirty_buffer_with_exact_identity_matrix() {
    for k_dim in [1_usize, 2, 3, 5] {
        // Fill with non-identity values (non-unit diagonals, non-zero off-diagonals, negative entries).
        let mut h_inv: Vec<f64> = (0..(k_dim * k_dim)).map(|idx| (idx as f64) * 1.75 - 4.25).collect();

        reset_h_inv_identity(&mut h_inv, k_dim);

        for r in 0..k_dim {
            for c in 0..k_dim {
                let expected = if r == c { 1.0 } else { 0.0 };
                let got = h_inv[r * k_dim + c];
                assert_eq!(got, expected, "k_dim={k_dim}, ({r},{c}): got {got}, expected {expected}");
            }
        }

        // Calling reset a second time is idempotent.
        let snapshot = h_inv.clone();
        reset_h_inv_identity(&mut h_inv, k_dim);
        assert_eq!(h_inv, snapshot);
    }
}

#[test]
fn reset_h_inv_identity_handles_empty_slice_and_nonfinite_entries() {
    let mut empty: Vec<f64> = Vec::new();
    reset_h_inv_identity(&mut empty, 0);
    assert!(empty.is_empty());

    let mut dirty = vec![f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -99.0];
    reset_h_inv_identity(&mut dirty, 2);
    assert_eq!(dirty, vec![1.0, 0.0, 0.0, 1.0]);
}
