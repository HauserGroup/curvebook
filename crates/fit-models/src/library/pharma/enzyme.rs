//! Enzyme kinetics and inhibition built-in equations.
//!
//! Full references live in the parent [`super`] module header; primary sources include Michaelis &
//! Menten (1913), Haldane (1930), Morrison (1969), Cornish-Bowden (1974), and Segel (1975).

use curvebook_math::SafeClamp;

use super::binding::eval_hill_binding;
use super::{estimate_positive_x_midpoint, positive_or_default};
use crate::library::{ModelMeta, ParametricModel, all_finite_params, checked_eval_1d, data_x_min_max, data_y_min_max};
use crate::types::{DataPoint, EquationCategory};

/// Michaelis–Menten `v = Vmax * S / (Km + S)`; the `kcat` variant uses `Vmax = kcat * Et`.
/// Reference: Michaelis & Menten (1913); Segel (1975).
pub(super) struct MichaelisMenten {
    pub(super) meta: ModelMeta,
    pub(super) kcat_mode: bool,
}

impl ParametricModel for MichaelisMenten {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let s = x.first().copied()?;
        let p_len = self.meta.params.len();
        if !s.is_finite() || s < 0.0 || !all_finite_params(params, p_len) {
            return None;
        }
        let y = if self.kcat_mode {
            let (kcat, km, et) = (params[0], params[1], params[2]);
            if km <= 0.0 {
                return None;
            }
            let d = km + s;
            if !d.is_finite() || d <= 0.0 {
                return None;
            }
            (et * kcat) * (s / d)
        } else {
            let (vmax, km) = (params[0], params[1]);
            if km <= 0.0 {
                return None;
            }
            let d = km + s;
            if !d.is_finite() || d <= 0.0 {
                return None;
            }
            vmax * (s / d)
        };
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&s) = x.first() else {
            return false;
        };
        let p_len = self.meta.params.len();
        if !s.is_finite() || s < 0.0 || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        if self.kcat_mode {
            let (kcat, km, et) = (params[0], params[1], params[2]);
            if km <= 0.0 {
                return false;
            }
            let d = km + s;
            if !d.is_finite() || d <= 0.0 {
                return false;
            }
            out[0] = et * s / d;
            out[1] = -(et * kcat * s) / (d * d);
            out[2] = kcat * s / d;
        } else {
            let (vmax, km) = (params[0], params[1]);
            if km <= 0.0 {
                return false;
            }
            let d = km + s;
            if !d.is_finite() || d <= 0.0 {
                return false;
            }
            out[0] = s / d;
            out[1] = -(vmax * s) / (d * d);
        }
        out[..p_len].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let v_init = positive_or_default(ymax, 1.0);
        let km = estimate_positive_x_midpoint(points, 1e-30);
        if self.kcat_mode { vec![v_init, km, 1.0] } else { vec![v_init, km] }
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        if self.kcat_mode { vec![(Some(0.0), None), (Some(1e-30), None), (Some(0.0), None)] } else { vec![(Some(0.0), None), (Some(1e-30), None)] }
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        if self.kcat_mode {
            Some(format!(
                "Y = \\frac{{{} \\cdot {} \\cdot X}}{{{} + X}}",
                ctx.val("Et", "E_t"),
                ctx.factor("kcat", "k_{\\text{cat}}"),
                ctx.val("Km", "K_m"),
            ))
        } else {
            Some(format!("Y = \\frac{{{} \\cdot X}}{{{} + X}}", ctx.val("Vmax", "V_{\\max}"), ctx.val("Km", "K_m")))
        }
    }
}

/// Sigmoidal (Hill-type) kinetics `v = Vmax * S^h / (Khalf^h + S^h)`.
/// Reference: Hill (1910); Segel (1975).
pub(super) struct AllostericSigmoidal;

impl ParametricModel for AllostericSigmoidal {
    impl_static_meta!("allosteric_sigmoidal_kinetics", "Allosteric sigmoidal", EquationCategory::EnzymeKinetics, ["Vmax", "Khalf", "h"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let s = x.first().copied()?;
        if !all_finite_params(params, 3) {
            return None;
        }
        let (vmax, khalf, h) = (params[0], params[1], params[2]);
        eval_hill_binding(s, vmax, khalf, h)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        vec![positive_or_default(ymax, 1.0), estimate_positive_x_midpoint(points, 1e-30), 1.5]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-30), None), (Some(1e-30), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let h = ctx.val("h", "h");
        Some(format!(
            "Y = \\frac{{{} \\cdot X^{{{h}}}}}{{{}^{{{h}}} + X^{{{h}}}}}",
            ctx.val("Vmax", "V_{\\max}"),
            ctx.pow_base("Khalf", "K_{\\text{half}}"),
        ))
    }
}

/// Uncompetitive substrate inhibition `v = Vmax * S / (Km + S * (1 + S / Ki))`.
/// Reference: Haldane (1930); Segel (1975).
pub(super) struct SubstrateInhibition;

impl ParametricModel for SubstrateInhibition {
    impl_static_meta!("substrate_inhibition", "Substrate inhibition", EquationCategory::EnzymeKinetics, ["Vmax", "Km", "Ki"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let s = x.first().copied()?;
        if !s.is_finite() || s < 0.0 || !all_finite_params(params, 3) {
            return None;
        }
        let (vmax, km, ki) = (params[0], params[1], params[2]);
        if km <= 0.0 || ki <= 0.0 {
            return None;
        }
        let denom = km + s * (1.0 + s / ki);
        if !denom.is_finite() || denom <= 0.0 {
            return None;
        }
        let y = vmax * (s / denom);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (_, xmax) = data_x_min_max(points);
        let km = estimate_positive_x_midpoint(points, 1e-30);
        let ki = positive_or_default(xmax, 1.0).max(1e-30);
        vec![positive_or_default(ymax, 1.0) * 1.5, km, ki]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-30), None), (Some(1e-30), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = \\frac{{{} \\cdot X}}{{{} + X \\cdot (1 + X / {})}}",
            ctx.val("Vmax", "V_{\\max}"),
            ctx.val("Km", "K_m"),
            ctx.denom("Ki", "K_i"),
        ))
    }
}

#[derive(Clone, Copy)]
pub(super) enum EnzymeInhibMode {
    Competitive,
    Noncompetitive,
    Uncompetitive,
    Mixed,
}

/// Rapid-equilibrium reversible inhibition at inhibitor concentration `I`:
/// competitive (`Km_app = Km (1 + I/Ki)`), pure noncompetitive (`Vmax_app = Vmax / (1 + I/Ki)`),
/// uncompetitive (`Vmax` and `Km` both divided by `1 + I/(alpha Ki)`), and mixed
/// (`Vmax_app = Vmax / (1 + I/(alpha Ki))`, `Km_app = Km (1 + I/Ki) / (1 + I/(alpha Ki))`,
/// equivalent to Cornish-Bowden 1974 with `K'_i = alpha * Ki`).
/// Reference: Segel (1975); Cornish-Bowden (1974).
pub(super) struct EnzymeInhibition {
    pub(super) meta: ModelMeta,
    pub(super) mode: EnzymeInhibMode,
}

impl ParametricModel for EnzymeInhibition {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let s = x.first().copied()?;
        let p_len = self.meta.params.len();
        if !s.is_finite() || s < 0.0 || !all_finite_params(params, p_len) {
            return None;
        }
        let y = match self.mode {
            EnzymeInhibMode::Competitive => {
                let (vmax, km, ki, i_conc) = (params[0], params[1], params[2], params[3]);
                if km <= 0.0 || ki <= 0.0 || i_conc < 0.0 {
                    return None;
                }
                let denom = km * (1.0 + i_conc / ki) + s;
                if !denom.is_finite() || denom <= 0.0 {
                    return None;
                }
                vmax * (s / denom)
            }
            EnzymeInhibMode::Noncompetitive => {
                let (vmax, km, ki, i_conc) = (params[0], params[1], params[2], params[3]);
                if km <= 0.0 || ki <= 0.0 || i_conc < 0.0 {
                    return None;
                }
                let factor = 1.0 + i_conc / ki;
                let denom = km + s;
                if !factor.is_finite() || !denom.is_finite() || denom <= 0.0 {
                    return None;
                }
                (vmax / factor) * (s / denom)
            }
            EnzymeInhibMode::Uncompetitive => {
                let (vmax, km, aki, i_conc) = (params[0], params[1], params[2], params[3]);
                if km <= 0.0 || aki <= 0.0 || i_conc < 0.0 {
                    return None;
                }
                let factor = 1.0 + i_conc / aki;
                let denom = km + factor * s;
                if !denom.is_finite() || denom <= 0.0 {
                    return None;
                }
                vmax * (s / denom)
            }
            EnzymeInhibMode::Mixed => {
                let (vmax, km, ki, alpha, i_conc) = (params[0], params[1], params[2], params[3], params[4]);
                if km <= 0.0 || ki <= 0.0 || alpha <= 0.0 || i_conc < 0.0 {
                    return None;
                }
                let f1 = 1.0 + i_conc / ki;
                let f2 = 1.0 + i_conc / (alpha * ki);
                let denom = km * f1 + f2 * s;
                if !denom.is_finite() || denom <= 0.0 {
                    return None;
                }
                vmax * (s / denom)
            }
        };
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let vmax = positive_or_default(ymax, 1.0);
        let km = estimate_positive_x_midpoint(points, 1e-30);
        match self.mode {
            EnzymeInhibMode::Mixed => vec![vmax, km, 1.0, 1.0, 0.0],
            _ => vec![vmax, km, 1.0, 0.0],
        }
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        match self.mode {
            EnzymeInhibMode::Mixed => vec![(Some(0.0), None), (Some(1e-30), None), (Some(1e-30), None), (Some(1e-30), None), (Some(0.0), None)],
            _ => vec![(Some(0.0), None), (Some(1e-30), None), (Some(1e-30), None), (Some(0.0), None)],
        }
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let vmax = ctx.val("Vmax", "V_{\\max}");
        let km = ctx.val("Km", "K_m");
        let inh = ctx.val("I", "I");
        let s = match self.mode {
            EnzymeInhibMode::Competitive => format!("Y = \\frac{{{vmax} \\cdot X}}{{{km} \\cdot (1 + {inh} / {}) + X}}", ctx.denom("Ki", "K_i")),
            EnzymeInhibMode::Noncompetitive => format!("Y = \\frac{{{vmax} \\cdot X}}{{(1 + {inh} / {}) \\cdot ({km} + X)}}", ctx.denom("Ki", "K_i")),
            EnzymeInhibMode::Uncompetitive => {
                format!("Y = \\frac{{{vmax} \\cdot X}}{{{km} + X \\cdot (1 + {inh} / {})}}", ctx.denom("alphaKi", "\\alpha K_i"))
            }
            EnzymeInhibMode::Mixed => format!(
                "Y = \\frac{{{vmax} \\cdot X}}{{{km} \\cdot (1 + {inh} / {}) + X \\cdot (1 + {inh} / ({} \\cdot {}))}}",
                ctx.denom("Ki", "K_i"),
                ctx.val("Alpha", "\\alpha"),
                ctx.factor("Ki", "K_i"),
            ),
        };
        Some(s)
    }
}

/// Morrison tight-binding inhibition (X = total inhibitor concentration):
/// `v = Vo * (1 - ((Et + I + Ki_app) - sqrt((Et + I + Ki_app)^2 - 4 Et I)) / (2 Et))`, with
/// `Ki_app = Ki * (1 + S / Km)` (competitive inhibitor).
/// Reference: Morrison (1969).
pub(super) struct MorrisonKi;

impl ParametricModel for MorrisonKi {
    impl_static_meta!("morrison_tight_binding_ki", "Morrison tight-binding Ki", EquationCategory::EnzymeKinetics, ["Vo", "Et", "Ki", "S", "Km"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (i_conc, [vo, et, ki, s_conc, km]) = checked_eval_1d::<5>(x, params)?;
        if i_conc < 0.0 || et <= 0.0 || ki <= 0.0 || s_conc < 0.0 || km <= 0.0 {
            return None;
        }
        let ki_app = ki * (1.0 + s_conc / km);
        if !ki_app.is_finite() || ki_app <= 0.0 {
            return None;
        }
        if i_conc == 0.0 {
            return Some(vo);
        }
        let max_term = et.max(i_conc).max(ki_app);
        let (et_s, i_s, k_s) =
            if max_term > 1e150 || max_term < 1e-150 { (et / max_term, i_conc / max_term, ki_app / max_term) } else { (et, i_conc, ki_app) };
        let disc = (et_s - i_s + k_s).hypot(2.0 * i_s.sqrt() * k_s.sqrt());
        if !disc.is_finite() {
            return None;
        }
        let b = i_s + k_s - et_s;
        let frac = if b >= 0.0 {
            let denom = b + disc;
            if denom <= 0.0 || !denom.is_finite() {
                return None;
            }
            (2.0 * k_s) / denom
        } else {
            ((et_s - i_s - k_s) + disc) / (2.0 * et_s)
        };
        let y = vo * frac;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        vec![positive_or_default(ymax, 1.0), 1.0, 0.1, 1.0, 1.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-30), None), (Some(1e-30), None), (Some(0.0), None), (Some(1e-30), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let vo = ctx.val("Vo", "V_0");
        let et = ctx.val("Et", "E_t");
        let ki = ctx.val("Ki", "K_i");
        let s_val = ctx.val("S", "S");
        let km = ctx.denom("Km", "K_m");
        let et_f = ctx.factor("Et", "E_t");
        Some(format!(
            "Y = {vo} \\cdot (1 - \\frac{{{et} + X + {ki} \\cdot (1 + {s_val} / {km}) - \\sqrt{{({et} + X + {ki} \\cdot (1 + {s_val} / {km}))^{{2}} - 4 \\cdot {et_f} \\cdot X}}}}{{2 \\cdot {et_f}}})"
        ))
    }
}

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
