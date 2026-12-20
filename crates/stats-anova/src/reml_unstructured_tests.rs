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

#[test]
fn unstructured_reduce_design_mgs_fallback_keeps_extreme_scale_columns() {
    use super::unstructured_reduce_design;
    use curvebook_math::linalg::DenseMatrix;

    // 6x4 rank-deficient design: [intercept, extreme-scale covariate, duplicate of col 1, exact duplicate of col 0].
    for &scale in &[1e-16_f64, 1e-160_f64, 1e160_f64] {
        let cov = [-2.5, -1.5, -0.5, 0.5, 1.5, 2.5];
        let mut data = Vec::with_capacity(6 * 4);
        for &c in &cov {
            let v = c * scale;
            data.extend_from_slice(&[1.0, v, 2.0 * v, 1.0]);
        }
        let x = DenseMatrix::from_row_major(6, 4, data).unwrap();
        let (x_red, _terms, col_map, p_eff) = unstructured_reduce_design(&x, &[("Cov", 1, 2)]).unwrap();
        assert_eq!(p_eff, 2, "scale={scale:e}: expected rank 2, col_map={col_map:?}");
        assert_eq!(col_map[0], Some(0), "scale={scale:e}: intercept must be kept");
        assert_eq!(col_map[1], Some(1), "scale={scale:e}: extreme-scale covariate must be kept");
        assert_eq!(col_map[2], None, "scale={scale:e}: col 2 is collinear with col 1");
        assert_eq!(col_map[3], None, "scale={scale:e}: col 3 is collinear with col 0");
        assert_eq!(x_red.ncols(), 2);
    }
}
