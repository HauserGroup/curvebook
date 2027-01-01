//! 120-dps `mpmath` oracle checks for DLMF Ch. 10 scaled, real-order, and spherical Bessel
//! functions (`R43.5`).

use curvebook_math::special::{
    bessel_i_nu, bessel_i_nu_scaled, bessel_i_scaled, bessel_j_nu, bessel_k_nu, bessel_k_nu_scaled, bessel_k_scaled, bessel_y_nu, spherical_bessel_i,
    spherical_bessel_j, spherical_bessel_k, spherical_bessel_y,
};
use curvebook_testkit::oracle::CaseFile;

#[test]
fn dlmf_bessel_120dps_mpmath_oracles() {
    const BESSEL_FILE: &str = "crates/math/tests/oracles/dlmf_bessel.json";
    let cf = CaseFile::from_json_str(BESSEL_FILE, include_str!("../oracles/dlmf_bessel.json")).unwrap();
    for case in &cf.cases {
        let fn_name = case.inputs.get("fn").and_then(|v| v.as_str()).expect("fn input");
        let x = case.input_f64(BESSEL_FILE, "x").unwrap();
        let got = match fn_name {
            "bessel_i_scaled" => {
                let n = i32::try_from(case.input_i64(BESSEL_FILE, "n").unwrap()).unwrap();
                bessel_i_scaled(n, x).unwrap()
            }
            "bessel_k_scaled" => {
                let n = i32::try_from(case.input_i64(BESSEL_FILE, "n").unwrap()).unwrap();
                bessel_k_scaled(n, x).unwrap()
            }
            "bessel_j_nu" => bessel_j_nu(case.input_f64(BESSEL_FILE, "nu").unwrap(), x).unwrap(),
            "bessel_y_nu" => bessel_y_nu(case.input_f64(BESSEL_FILE, "nu").unwrap(), x).unwrap(),
            "bessel_i_nu" => bessel_i_nu(case.input_f64(BESSEL_FILE, "nu").unwrap(), x).unwrap(),
            "bessel_i_nu_scaled" => bessel_i_nu_scaled(case.input_f64(BESSEL_FILE, "nu").unwrap(), x).unwrap(),
            "bessel_k_nu" => bessel_k_nu(case.input_f64(BESSEL_FILE, "nu").unwrap(), x).unwrap(),
            "bessel_k_nu_scaled" => bessel_k_nu_scaled(case.input_f64(BESSEL_FILE, "nu").unwrap(), x).unwrap(),
            "spherical_bessel_j" => {
                let n = u32::try_from(case.input_i64(BESSEL_FILE, "n").unwrap()).unwrap();
                spherical_bessel_j(n, x).unwrap()
            }
            "spherical_bessel_y" => {
                let n = u32::try_from(case.input_i64(BESSEL_FILE, "n").unwrap()).unwrap();
                spherical_bessel_y(n, x).unwrap()
            }
            "spherical_bessel_i" => {
                let n = u32::try_from(case.input_i64(BESSEL_FILE, "n").unwrap()).unwrap();
                spherical_bessel_i(n, x).unwrap()
            }
            "spherical_bessel_k" => {
                let n = u32::try_from(case.input_i64(BESSEL_FILE, "n").unwrap()).unwrap();
                spherical_bessel_k(n, x).unwrap()
            }
            other => panic!("unexpected Bessel oracle fn: {other}"),
        };
        cf.assert_single(&case.id, got);
    }
}
