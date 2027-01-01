//! Independent 120-dps `mpmath` oracle checks for NIST DLMF Ch. 5 gamma, polygamma,
//! factorial, and Pochhammer functions (`R43.1`).

use curvebook_math::special::{factorial, ln_gamma_sign, pochhammer, polygamma, trigamma};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

const DLMF_POLYGAMMA_FILE: &str = "crates/math/tests/oracles/dlmf_polygamma.json";

#[test]
fn dlmf_ch5_gamma_polygamma_factorial_and_pochhammer_match_120dps_mpmath() {
    let cf = CaseFile::from_json_str(DLMF_POLYGAMMA_FILE, include_str!("../oracles/dlmf_polygamma.json")).unwrap();
    for case in &cf.cases {
        let fn_name = case.inputs.get("fn").and_then(|v| v.as_str()).expect("oracle fn string");
        match fn_name {
            "ln_gamma_sign" => {
                let x = case.input_f64(DLMF_POLYGAMMA_FILE, "x").unwrap();
                let (ln_abs, sign) = ln_gamma_sign(x).unwrap();
                cf.assert_case(&case.id, &[("ln_abs", ActualValue::from(ln_abs)), ("sign", ActualValue::from(f64::from(sign)))]);
            }
            "factorial" => {
                let n = u32::try_from(case.inputs.get("n").and_then(|v| v.as_u64()).expect("factorial n")).unwrap();
                cf.assert_single(&case.id, factorial(n).unwrap());
            }
            "trigamma" => {
                let x = case.input_f64(DLMF_POLYGAMMA_FILE, "x").unwrap();
                cf.assert_single(&case.id, trigamma(x).unwrap());
            }
            "polygamma" => {
                let m = u32::try_from(case.inputs.get("m").and_then(|v| v.as_u64()).expect("polygamma m")).unwrap();
                let x = case.input_f64(DLMF_POLYGAMMA_FILE, "x").unwrap();
                cf.assert_single(&case.id, polygamma(m, x).unwrap());
            }
            "pochhammer" => {
                let a = case.input_f64(DLMF_POLYGAMMA_FILE, "a").unwrap();
                let n = u32::try_from(case.inputs.get("n").and_then(|v| v.as_u64()).expect("pochhammer n")).unwrap();
                cf.assert_single(&case.id, pochhammer(a, n).unwrap());
            }
            other => panic!("unexpected oracle fn {other:?} in case {}", case.id),
        }
    }
}
