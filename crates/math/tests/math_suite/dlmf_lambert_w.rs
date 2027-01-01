//! Oracle verification for DLMF §4.13 Lambert W functions (`lambert_w0`, `lambert_wm1`,
//! `lambert_w0_branch_offset`, `lambert_wm1_branch_offset`) against 120-dps `mpmath` reference
//! values in `crates/math/tests/oracles/dlmf_lambert_w.json`.

use curvebook_math::special::{lambert_w0, lambert_w0_branch_offset, lambert_wm1, lambert_wm1_branch_offset};
use curvebook_testkit::oracle::CaseFile;

const DLMF_LAMBERT_W_FILE: &str = "crates/math/tests/oracles/dlmf_lambert_w.json";

fn dlmf_lambert_w_oracles() -> CaseFile {
    CaseFile::from_json_str(DLMF_LAMBERT_W_FILE, include_str!("../oracles/dlmf_lambert_w.json")).unwrap()
}

#[test]
fn dlmf_lambert_w_matches_120dps_mpmath() {
    let cf = dlmf_lambert_w_oracles();
    for case in &cf.cases {
        let fn_name = case.inputs.get("fn").and_then(|v| v.as_str()).expect("oracle fn string");
        match fn_name {
            "lambert_w0" => {
                let x = case.input_f64(DLMF_LAMBERT_W_FILE, "x").unwrap();
                cf.assert_single(&case.id, lambert_w0(x).unwrap());
            }
            "lambert_wm1" => {
                let x = case.input_f64(DLMF_LAMBERT_W_FILE, "x").unwrap();
                cf.assert_single(&case.id, lambert_wm1(x).unwrap());
            }
            "lambert_w0_branch_offset" => {
                let delta = case.input_f64(DLMF_LAMBERT_W_FILE, "delta").unwrap();
                cf.assert_single(&case.id, lambert_w0_branch_offset(delta).unwrap());
            }
            "lambert_wm1_branch_offset" => {
                let delta = case.input_f64(DLMF_LAMBERT_W_FILE, "delta").unwrap();
                cf.assert_single(&case.id, lambert_wm1_branch_offset(delta).unwrap());
            }
            other => panic!("unexpected oracle fn {other:?} in case {}", case.id),
        }
    }
}

#[test]
fn dlmf_lambert_w_branch_offset_matches_direct_evaluation_away_from_singularity() {
    // oracle: analytical DLMF §4.13.E9_1 consistency W_k(-1/e + delta) == W_k(x) where x = -1/e + delta.
    let inv_e = 1.0_f64 / std::f64::consts::E;
    for &delta in &[0.02_f64, 0.05, 0.1, 0.25, 0.35] {
        let x = -inv_e + delta;
        let w0_off = lambert_w0_branch_offset(delta).unwrap();
        let w0_dir = lambert_w0(x).unwrap();
        assert!((w0_off - w0_dir).abs() <= 1e-14 * w0_dir.abs().max(1.0), "W_0 delta={delta}: off={w0_off:.17e} vs dir={w0_dir:.17e}");

        let wm1_off = lambert_wm1_branch_offset(delta).unwrap();
        let wm1_dir = lambert_wm1(x).unwrap();
        assert!((wm1_off - wm1_dir).abs() <= 1e-14 * wm1_dir.abs(), "W_-1 delta={delta}: off={wm1_off:.17e} vs dir={wm1_dir:.17e}");
    }
}
