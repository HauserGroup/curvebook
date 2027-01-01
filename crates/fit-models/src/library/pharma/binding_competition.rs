//! Mass-balance helpers for competitive ligand-binding models with receptor/ligand depletion.

use curvebook_math::SafeClamp;

#[inline]
pub(super) fn eval_competition_mass_balance(r: f64, rt: f64, hot_nm: f64, kd: f64, i_tot: f64, ki: f64) -> (f64, f64) {
    let d_d = kd + r;
    let d_i = ki + r;
    let p_d = r / d_d;
    let q_d = kd / d_d;
    let p_i = r / d_i;
    let q_i = ki / d_i;
    let g = (r - rt) + p_d * hot_nm + p_i * i_tot;
    let gp = 1.0 + (hot_nm / d_d) * q_d + (i_tot / d_i) * q_i;
    (g, gp)
}

pub(super) fn tighten_competition_bracket(rt: f64, hot_nm: f64, kd: f64, i_tot: f64, ki: f64) -> (f64, f64) {
    let mut lo = 0.0_f64;
    let mut hi = rt;
    let inv_lo = 1.0 + hot_nm / kd + i_tot / ki;
    if inv_lo.is_finite() && inv_lo > 0.0 {
        let cand_lo = (rt / inv_lo).min(rt);
        if cand_lo > 0.0 {
            let (g_lo, _) = eval_competition_mass_balance(cand_lo, rt, hot_nm, kd, i_tot, ki);
            if g_lo.is_finite() {
                if g_lo <= 0.0 {
                    lo = cand_lo;
                } else {
                    hi = cand_lo;
                }
            }
        }
    }
    let inv_hi = 1.0 + hot_nm / (kd + rt) + i_tot / (ki + rt);
    if inv_hi.is_finite() && inv_hi > 0.0 {
        let cand_hi = (rt / inv_hi).clamp_or_lo(lo, hi);
        if cand_hi > lo && cand_hi < hi {
            let (g_hi, _) = eval_competition_mass_balance(cand_hi, rt, hot_nm, kd, i_tot, ki);
            if g_hi.is_finite() {
                if g_hi >= 0.0 {
                    hi = cand_hi;
                } else {
                    lo = cand_hi;
                }
            }
        }
    }
    (lo, hi)
}
