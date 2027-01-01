//! 120-dps `mpmath` oracle checks for DLMF Ch. 7 Faddeeva `w(z)`, normalized Voigt profile,
//! Dawson's integral, `erfi`, and `erf_inv` (`R43.3`).

use curvebook_math::special::{dawson, erf_inv, erfi, faddeeva_w, voigt_profile};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

#[test]
fn dlmf_faddeeva_voigt_dawson_erfi_and_erf_inv_match_120_dps_mpmath_oracles() {
    const DLMF_FADDEEVA_FILE: &str = "crates/math/tests/oracles/dlmf_faddeeva.json";
    let cf = CaseFile::from_json_str(DLMF_FADDEEVA_FILE, include_str!("../oracles/dlmf_faddeeva.json")).unwrap();
    for case in &cf.cases {
        let id = case.id.as_str();
        if id.starts_with("dawson_") {
            let x = case.input_f64(DLMF_FADDEEVA_FILE, "x").unwrap();
            cf.assert_single(id, dawson(x));
        } else if id.starts_with("erfi_") {
            let x = case.input_f64(DLMF_FADDEEVA_FILE, "x").unwrap();
            cf.assert_single(id, erfi(x).unwrap());
        } else if id.starts_with("erf_inv_") {
            let x = case.input_f64(DLMF_FADDEEVA_FILE, "x").unwrap();
            cf.assert_single(id, erf_inv(x).unwrap());
        } else if id.starts_with("faddeeva_w_") {
            let x = case.input_f64(DLMF_FADDEEVA_FILE, "x").unwrap();
            let y = case.input_f64(DLMF_FADDEEVA_FILE, "y").unwrap();
            let (re, im) = faddeeva_w(x, y).unwrap();
            cf.assert_case(id, &[("re", ActualValue::from(re)), ("im", ActualValue::from(im))]);
        } else if id.starts_with("voigt_") {
            let x = case.input_f64(DLMF_FADDEEVA_FILE, "x").unwrap();
            let sigma = case.input_f64(DLMF_FADDEEVA_FILE, "sigma").unwrap();
            let gamma = case.input_f64(DLMF_FADDEEVA_FILE, "gamma").unwrap();
            cf.assert_single(id, voigt_profile(x, sigma, gamma).unwrap());
        } else {
            panic!("unhandled dlmf_faddeeva oracle case: {id}");
        }
    }
}
