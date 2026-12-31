//! Receptor saturation, competitive binding, ligand depletion, allosteric binding, and binding kinetics.
//!
//! Full references live in the parent [`super`] module header; primary sources include Langmuir
//! (1918), Hill (1910), Cheng & Prusoff (1973), Motulsky & Mahan (1984), Ehlert (1988), DeBlasi et
//! al. (1989), Swillens (1995), Wang (1995), Christopoulos & Kenakin (2002), Motulsky &
//! Christopoulos (2004), and Hulme & Trevethick (2010).

use super::{estimate_positive_x_midpoint, positive_or_default, safe_pow10, shared_global_rule, sigmoid_from_log_x};
use crate::library::{
    ModelMeta, ParametricModel, all_finite_params, assoc_koff_grad_factor, checked_eval_1d, data_x_min_max, data_y_min_max, estimate_x_at_ymid,
    ln_ratio, log10_1p, push_finite_scalar, safe_exp, safe_one_minus_exp,
};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};
use curvebook_doc::ParameterRule;
use curvebook_math::SafeClamp;

/// One-site saturation binding `B = Bmax * X / (Kd + X)` (rectangular hyperbola), optionally with
/// a Hill exponent (`Bmax * X^h / (Kd^h + X^h)`) or with linear nonspecific binding plus background
/// (`+ NS * X + Background`).
/// Reference: Langmuir (1918) isotherm / mass-action binding; Hill (1910) for the Hill variant;
/// see Hulme & Trevethick (2010) and Motulsky & Christopoulos (2004).
pub(super) struct OneSiteBinding {
    pub(super) meta: ModelMeta,
    pub(super) with_hill: bool,
    pub(super) with_ns: bool,
}

pub(super) fn eval_hill_binding(c: f64, scale: f64, kd: f64, h: f64) -> Option<f64> {
    if !c.is_finite() || c < 0.0 || !scale.is_finite() || !kd.is_finite() || kd <= 0.0 || !h.is_finite() {
        return None;
    }
    if c == 0.0 {
        return (h > 0.0).then_some(0.0);
    }
    let base = c / kd;
    let ratio = if base.is_finite() && base > 0.0 {
        base.powf(h)
    } else {
        let log_arg = h * ln_ratio(c, kd);
        if !log_arg.is_finite() {
            return None;
        }
        if log_arg > 709.0 {
            f64::INFINITY
        } else if log_arg < -745.0 {
            0.0
        } else {
            log_arg.exp()
        }
    };
    if !ratio.is_finite() {
        return (ratio.is_infinite() && ratio.is_sign_positive()).then_some(scale);
    }
    if ratio == 0.0 {
        return Some(0.0);
    }
    let y = scale * (ratio / (1.0 + ratio));
    y.is_finite().then_some(y)
}

impl ParametricModel for OneSiteBinding {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        let p_len = self.meta.params.len();
        if c < 0.0 || !c.is_finite() || !all_finite_params(params, p_len) {
            return None;
        }
        let (bmax, kd) = (params[0], params[1]);
        if kd <= 0.0 {
            return None;
        }
        if self.with_hill {
            return eval_hill_binding(c, bmax, kd, params[2]);
        }
        let frac = if c == 0.0 {
            0.0
        } else {
            let r = c / kd;
            if r.is_infinite() {
                1.0
            } else if r == 0.0 {
                let log_r = ln_ratio(c, kd);
                if log_r < -745.0 {
                    0.0
                } else {
                    let rv = log_r.exp();
                    rv / (1.0 + rv)
                }
            } else {
                r / (1.0 + r)
            }
        };
        let spec = bmax * frac;
        let y = if self.with_ns {
            let (ns, bg) = (params[2], params[3]);
            if !ns.is_finite() || !bg.is_finite() {
                return None;
            }
            spec + ns * c + bg
        } else {
            spec
        };
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        if self.with_hill {
            return false;
        }
        let Some(&c) = x.first() else {
            return false;
        };
        let p_len = self.meta.params.len();
        if !c.is_finite() || c < 0.0 || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        let (bmax, kd) = (params[0], params[1]);
        if kd <= 0.0 {
            return false;
        }
        let denom = kd + c;
        if !denom.is_finite() || denom <= 0.0 {
            return false;
        }
        out[0] = c / denom;
        out[1] = -(bmax * c) / (denom * denom);
        if self.with_ns {
            out[2] = c;
            out[3] = 1.0;
        }
        out[..p_len].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let kd = estimate_positive_x_midpoint(points, 1e-30);
        if self.with_hill {
            vec![ymax, kd, 1.0]
        } else if self.with_ns {
            vec![positive_or_default(ymax - ymin, 1.0), kd, 0.0, ymin]
        } else {
            vec![positive_or_default(ymax, 1.0), kd]
        }
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        let mut b = vec![(Some(0.0), None), (Some(1e-30), None)];
        if self.with_hill {
            b.push((Some(0.05), Some(20.0)));
        } else if self.with_ns {
            b.push((Some(0.0), None));
            b.push((None, None));
        }
        b
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let s = if self.with_hill {
            let h = ctx.val("h", "h");
            format!("Y = \\frac{{{} \\cdot X^{{{h}}}}}{{{}^{{{h}}} + X^{{{h}}}}}", ctx.val("Bmax", "B_{\\max}"), ctx.pow_base("Kd", "K_d"))
        } else if self.with_ns {
            format!(
                "Y = \\frac{{{} \\cdot X}}{{{} + X}} + {} \\cdot X + {}",
                ctx.val("Bmax", "B_{\\max}"),
                ctx.val("Kd", "K_d"),
                ctx.val("NS", "\\text{NS}"),
                ctx.val("Background", "\\text{Background}"),
            )
        } else {
            format!("Y = \\frac{{{} \\cdot X}}{{{} + X}}", ctx.val("Bmax", "B_{\\max}"), ctx.val("Kd", "K_d"))
        };
        Some(s)
    }
}

/// Two independent classes of sites: sum of two `Bmax * X / (Kd + X)` hyperbolas.
/// Reference: Langmuir (1918) isotherm summed over two site classes; Hulme & Trevethick (2010).
pub(super) struct TwoSiteBinding {
    pub(super) meta: ModelMeta,
    pub(super) with_grad_and_bounds: bool,
}

impl ParametricModel for TwoSiteBinding {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if !c.is_finite() || c < 0.0 || !all_finite_params(params, 4) {
            return None;
        }
        let (b1, kd1, b2, kd2) = (params[0], params[1], params[2], params[3]);
        if kd1 <= 0.0 || kd2 <= 0.0 {
            return None;
        }
        let y = b1 * (c / (kd1 + c)) + b2 * (c / (kd2 + c));
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        if !self.with_grad_and_bounds {
            return false;
        }
        let Some(&c) = x.first() else {
            return false;
        };
        if !c.is_finite() || c < 0.0 || !all_finite_params(params, 4) || out.len() < 4 {
            return false;
        }
        let (b1, kd1, b2, kd2) = (params[0], params[1], params[2], params[3]);
        if kd1 <= 0.0 || kd2 <= 0.0 {
            return false;
        }
        let d1 = kd1 + c;
        let d2 = kd2 + c;
        out[0] = c / d1;
        out[1] = -(b1 * c) / (d1 * d1);
        out[2] = c / d2;
        out[3] = -(b2 * c) / (d2 * d2);
        out[..4].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let kd = estimate_positive_x_midpoint(points, 1e-30);
        vec![0.5 * ymax, 0.2 * kd, 0.5 * ymax, 5.0 * kd]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-30), None), (None, None), (Some(1e-30), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let (b1, b1_tex, k1, k1_tex, b2, b2_tex, k2, k2_tex) = if self.with_grad_and_bounds {
            ("Bmax1", "B_{\\max,1}", "Kd1", "K_{d,1}", "Bmax2", "B_{\\max,2}", "Kd2", "K_{d,2}")
        } else {
            ("BmaxHi", "B_{\\max,\\text{Hi}}", "KdHi", "K_{d,\\text{Hi}}", "BmaxLo", "B_{\\max,\\text{Lo}}", "KdLo", "K_{d,\\text{Lo}}")
        };
        Some(format!(
            "Y = \\frac{{{} \\cdot X}}{{{} + X}} + \\frac{{{} \\cdot X}}{{{} + X}}",
            ctx.val(b1, b1_tex),
            ctx.val(k1, k1_tex),
            ctx.val(b2, b2_tex),
            ctx.val(k2, k2_tex),
        ))
    }
}

/// One-site competition (Hill slope 1) with `LogIC50 = LogKi + log10(1 + [hot] / Kd_hot)`.
/// Reference: Cheng & Prusoff (1973); log-X form per Motulsky & Christopoulos (2004).
pub(super) struct CompetitionOneSiteKi;

impl ParametricModel for CompetitionOneSiteKi {
    impl_static_meta!(
        "one_site_fit_ki",
        "One-site competitive binding, Ki by Cheng–Prusoff",
        EquationCategory::ReceptorBinding,
        ["Top", "Bottom", "LogKi", "HotConc_nM", "HotKd_nM"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 5) {
            return None;
        }
        let (top, bottom, log_ki, hot_conc, hot_kd) = (params[0], params[1], params[2], params[3], params[4]);
        if hot_conc < 0.0 || hot_kd <= 0.0 {
            return None;
        }
        let log_ic50 = log_ki + log10_1p(hot_conc / hot_kd);
        let (sig, _) = sigmoid_from_log_x(x0, log_ic50, -1.0)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymax, ymin, estimate_x_at_ymid(points), 1.0, 1.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (Some(0.0), None), (Some(1e-30), None)]
    }
    fn mandatory_constant_params(&self) -> &[String] {
        static REQUIRED: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec![String::from("HotConc_nM"), String::from("HotKd_nM")]);
        &REQUIRED
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        super::one_site_ki_derived(params)
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + 10^{{X - {} - \\log(1 + {} / {})}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("LogKi", "\\log K_i"),
            ctx.val("HotConc_nM", "\\text{HotConc}_{\\text{nM}}"),
            ctx.denom("HotKd_nM", "\\text{HotKd}_{\\text{nM}}"),
        ))
    }
}

/// Two-site competition with independent Cheng & Prusoff (1973) radioligand `Kd` per site:
/// `LogIC50Hi = LogKiHi + log10(1 + HotNM / HotKdNMHi)`,
/// `LogIC50Lo = LogKiLo + log10(1 + HotNM / HotKdNMLo)`.
/// Reference: Cheng & Prusoff (1973); Motulsky & Christopoulos (2004).
pub(super) struct CompetitionTwoSiteKi;

impl ParametricModel for CompetitionTwoSiteKi {
    impl_static_meta!(
        "two_sites_fit_ki",
        "Two-site competitive binding (Ki)",
        EquationCategory::ReceptorBinding,
        ["Top", "Bottom", "FractionHi", "LogKiHi", "LogKiLo", "HotNM", "HotKdNMHi", "HotKdNMLo"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 8) {
            return None;
        }
        let (top, bottom, f_hi, log_ki_hi, log_ki_lo, hot_nm, hot_kd_hi, hot_kd_lo) =
            (params[0], params[1], params[2], params[3], params[4], params[5], params[6], params[7]);
        if hot_nm < 0.0 || hot_kd_hi <= 0.0 || hot_kd_lo <= 0.0 {
            return None;
        }
        let log_ic50_hi = log_ki_hi + log10_1p(hot_nm / hot_kd_hi);
        let log_ic50_lo = log_ki_lo + log10_1p(hot_nm / hot_kd_lo);
        let (s1, _) = sigmoid_from_log_x(x0, log_ic50_hi, -1.0)?;
        let (s2, _) = sigmoid_from_log_x(x0, log_ic50_lo, -1.0)?;
        let y = bottom + (top - bottom) * (f_hi * s1 + (1.0 - f_hi) * s2);
        y.is_finite().then_some(y)
    }
    fn mandatory_constant_params(&self) -> &[String] {
        static REQUIRED: std::sync::LazyLock<Vec<String>> =
            std::sync::LazyLock::new(|| vec![String::from("HotNM"), String::from("HotKdNMHi"), String::from("HotKdNMLo")]);
        &REQUIRED
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let m = estimate_x_at_ymid(points);
        vec![ymax, ymin, 0.5, m - 1.0, m + 1.0, 1.0, 1.0, 10.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![
            (None, None),
            (None, None),
            (Some(0.0), Some(1.0)),
            (None, None),
            (None, None),
            (Some(0.0), None),
            (Some(1e-30), None),
            (Some(1e-30), None),
        ]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 8 {
            let (top, bottom, log_ki_hi, log_ki_lo, hot_nm, hot_kd_hi, hot_kd_lo) =
                (params[0], params[1], params[3], params[4], params[5], params[6], params[7]);
            if let Some(ki_hi) = safe_pow10(log_ki_hi) {
                push_finite_scalar(&mut out, "KiHi", ki_hi);
            }
            if let Some(ki_lo) = safe_pow10(log_ki_lo) {
                push_finite_scalar(&mut out, "KiLo", ki_lo);
            }
            if hot_nm >= 0.0 && hot_kd_hi > 0.0 && log_ki_hi.is_finite() {
                push_finite_scalar(&mut out, "LogIC50Hi", log_ki_hi + log10_1p(hot_nm / hot_kd_hi));
            }
            if hot_nm >= 0.0 && hot_kd_lo > 0.0 && log_ki_lo.is_finite() {
                push_finite_scalar(&mut out, "LogIC50Lo", log_ki_lo + log10_1p(hot_nm / hot_kd_lo));
            }
            if top.is_finite() && bottom.is_finite() {
                push_finite_scalar(&mut out, "Span", top - bottom);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let f_hi = ctx.val("FractionHi", "\\text{Fraction}_{\\text{Hi}}");
        let hot = ctx.val("HotNM", "\\text{HotNM}");
        let kd_hi = ctx.denom("HotKdNMHi", "K_{d,\\text{Hi}}");
        let kd_lo = ctx.denom("HotKdNMLo", "K_{d,\\text{Lo}}");
        Some(format!(
            "Y = {bot} + ({top} - {bot}) \\cdot (\\frac{{{f_hi}}}{{1 + 10^{{X - {} - \\log(1 + {hot} / {kd_hi})}}}} + \\frac{{1 - {f_hi}}}{{1 + 10^{{X - {} - \\log(1 + {hot} / {kd_lo})}}}})",
            ctx.val("LogKiHi", "\\log K_{i,\\text{Hi}}"),
            ctx.val("LogKiLo", "\\log K_{i,\\text{Lo}}"),
        ))
    }
}

/// Single-exponential dissociation `Y = (Y0 - NS) * exp(-Koff * t) + NS`.
/// Reference: mass-action binding kinetics, Motulsky & Christopoulos (2004).
pub(super) struct DissociationOnePhase;

impl ParametricModel for DissociationOnePhase {
    impl_static_meta!("dissociation_one_phase", "One-phase exponential dissociation", EquationCategory::ReceptorBinding, ["Y0", "NS", "Koff"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, ns, koff]) = checked_eval_1d::<3>(x, params)?;
        let e = safe_exp(-koff * t)?;
        let y = (y0 - ns) * e + ns;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span = positive_or_default(xmax - xmin, 1.0);
        vec![ymax, ymin, 1.0 / span]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ns = ctx.val("NS", "\\text{NS}");
        Some(format!("Y = ({} - {ns}) \\cdot \\exp(-{} \\cdot X) + {ns}", ctx.val("Y0", "Y_0"), ctx.val("Koff", "K_{\\text{off}}")))
    }
}

/// Association kinetics at a single radioligand concentration parameterized in `Kon` (M^-1 min^-1)
/// and `Bmax`, given fixed `Koff` (min^-1) and `Hotnm` (nM):
/// `L = Hotnm * 1e-9`, `Kd = Koff / Kon`, `Kobs = Kon * L + Koff`, `occ = L / (L + Kd)`,
/// `Y = (occ * Bmax) * (1 - exp(-Kobs * t))`.
/// Reference: mass-action binding kinetics, Motulsky & Christopoulos (2004).
pub(super) struct AssociationOneConc;

impl ParametricModel for AssociationOneConc {
    impl_static_meta!(
        "association_kinetics_one_conc",
        "One phase association (one concentration of hot)",
        EquationCategory::ReceptorBinding,
        ["Kon", "Bmax", "Koff", "Hotnm"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 4) {
            return None;
        }
        let (kon, bmax, koff, hotnm) = (params[0], params[1], params[2], params[3]);
        if kon <= 0.0 || koff < 0.0 || hotnm < 0.0 {
            return None;
        }
        let l = hotnm * 1e-9;
        let kobs = kon * l + koff;
        if !kobs.is_finite() || kobs <= 0.0 {
            return None;
        }
        let occ = (kon * l) / kobs;
        let one_minus_e = safe_one_minus_exp(-kobs * t)?;
        let y = (occ * bmax) * one_minus_e;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 4) || out.len() < 4 {
            return false;
        }
        let (kon, bmax, koff, hotnm) = (params[0], params[1], params[2], params[3]);
        if kon <= 0.0 || koff < 0.0 || hotnm < 0.0 {
            return false;
        }
        let l = hotnm * 1e-9;
        let u = kon * l;
        let kobs = u + koff;
        if !kobs.is_finite() || kobs <= 0.0 {
            return false;
        }
        let z = kobs * t;
        let (Some(e), Some(one_minus_e)) = (safe_exp(-z), safe_one_minus_exp(-z)) else {
            return false;
        };
        let inv_kobs = 1.0 / kobs;
        let inv_kobs2 = inv_kobs * inv_kobs;
        let occ = u * inv_kobs;
        let eq = bmax * occ;
        let d_du = bmax * (koff * inv_kobs2) * one_minus_e + eq * t * e;
        out[0] = d_du * l;
        out[1] = occ * one_minus_e;
        out[2] = bmax * (u * inv_kobs2) * assoc_koff_grad_factor(z, e, one_minus_e);
        out[3] = d_du * kon * 1e-9;
        out[..4].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let kobs_est = 2.0 / positive_or_default(xmax - xmin, 1.0);
        vec![1e6, positive_or_default(ymax, 1.0), 0.01_f64.min(0.5 * kobs_est), 10.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(1e-12), None), (Some(0.0), None), (Some(0.0), None), (Some(0.0), None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 4 && all_finite_params(params, 4) {
            let (kon, bmax, koff, hotnm) = (params[0], params[1], params[2], params[3]);
            if kon > 0.0 && koff >= 0.0 {
                push_finite_scalar(&mut out, "Kd", koff / kon);
            }
            if kon > 0.0 && koff >= 0.0 && hotnm >= 0.0 {
                let l = hotnm * 1e-9;
                let kobs = kon * l + koff;
                if kobs > 0.0 {
                    push_finite_scalar(&mut out, "Kobs", kobs);
                    push_finite_scalar(&mut out, "Eq", bmax * (kon * l / kobs));
                    push_finite_scalar(&mut out, "HalfLife", core::f64::consts::LN_2 / kobs);
                }
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bmax = ctx.val("Bmax", "B_{\\max}");
        let kon = ctx.val("Kon", "K_{\\text{on}}");
        let kon_f = ctx.factor("Kon", "K_{\\text{on}}");
        let koff = ctx.val("Koff", "K_{\\text{off}}");
        let l = format!("({} \\cdot 10^{{-9}})", ctx.val("Hotnm", "\\text{Hot}_{\\text{nM}}"));
        Some(format!(
            "Y = \\frac{{{bmax} \\cdot {kon_f} \\cdot {l}}}{{{kon} \\cdot {l} + {koff}}} \\cdot (1 - \\exp(-({kon} \\cdot {l} + {koff}) \\cdot X))"
        ))
    }
}

/// Association at radioligand concentration `L` with `Kobs = Kon * L + Koff` and plateau
/// `Bmax * L / (L + Koff / Kon)`.
/// Reference: mass-action binding kinetics, Motulsky & Christopoulos (2004); this is the
/// competitor-free special case of Motulsky & Mahan (1984).
pub(super) struct AssociationTwoConc;

impl ParametricModel for AssociationTwoConc {
    impl_static_meta!(
        "association_kinetics_two_conc",
        "Association kinetics at multiple radioligand concentrations",
        EquationCategory::ReceptorBinding,
        ["Bmax", "Kon", "Koff", "LigandConc"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [bmax, kon, koff, conc]) = checked_eval_1d::<4>(x, params)?;
        let kobs = kon * conc + koff;
        if !kobs.is_finite() || kobs <= 0.0 {
            return None;
        }
        let one_minus_e = safe_one_minus_exp(-kobs * t)?;
        let eq = bmax * (kon * conc / kobs);
        let y = eq * one_minus_e;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        vec![ymax, 1e6, 0.01, 1e-8]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bmax = ctx.val("Bmax", "B_{\\max}");
        let kon = ctx.val("Kon", "K_{\\text{on}}");
        let kon_f = ctx.factor("Kon", "K_{\\text{on}}");
        let koff = ctx.val("Koff", "K_{\\text{off}}");
        let lig = ctx.factor("LigandConc", "\\text{LigandConc}");
        Some(format!(
            "Y = \\frac{{{bmax} \\cdot {kon_f} \\cdot {lig}}}{{{kon} \\cdot {lig} + {koff}}} \\cdot (1 - \\exp(-({kon} \\cdot {lig} + {koff}) \\cdot X))"
        ))
    }
}

/// Association (as `association_kinetics_two_conc`) until `Time0`, then dissociation at `Koff`
/// from the level reached at `Time0`.
/// Reference: mass-action binding kinetics, Motulsky & Christopoulos (2004).
pub(super) struct AssocThenDissoc;

impl ParametricModel for AssocThenDissoc {
    impl_static_meta!(
        "assoc_then_dissoc",
        "Association then dissociation",
        EquationCategory::ReceptorBinding,
        ["Bmax", "Kon", "Koff", "LigandConc", "Time0"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [bmax, kon, koff, conc, t0]) = checked_eval_1d::<5>(x, params)?;
        let kobs = kon * conc + koff;
        if !kobs.is_finite() || kobs <= 0.0 {
            return None;
        }
        let eq = bmax * (kon * conc / kobs);
        if !eq.is_finite() {
            return None;
        }
        let y = if t < t0 { eq * safe_one_minus_exp(-kobs * t)? } else { eq * safe_one_minus_exp(-kobs * t0)? * safe_exp(-koff * (t - t0))? };
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymax, 1e6, 0.05, 1e-8, 0.5 * (xmin + xmax)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bmax = ctx.val("Bmax", "B_{\\max}");
        let kon = ctx.val("Kon", "K_{\\text{on}}");
        let kon_f = ctx.factor("Kon", "K_{\\text{on}}");
        let koff = ctx.val("Koff", "K_{\\text{off}}");
        let lig = ctx.factor("LigandConc", "\\text{LigandConc}");
        let t0 = ctx.val("Time0", "\\text{Time}_0");
        Some(format!(
            "Y = \\frac{{{bmax} \\cdot {kon_f} \\cdot {lig}}}{{{kon} \\cdot {lig} + {koff}}} \\cdot (1 - \\exp(-({kon} \\cdot {lig} + {koff}) \\cdot \\min(X, {t0}))) \\cdot \\exp(-{koff} \\cdot \\max(0, X - {t0}))"
        ))
    }
}

pub(super) fn split_total_and_ns_datasets(points: &[DataPoint]) -> (Vec<DataPoint>, Vec<DataPoint>) {
    let min_ds = points
        .iter()
        .filter(|p| p.x0().is_finite() && p.y.is_finite())
        .map(|p| p.data_set_index)
        .min()
        .or_else(|| points.iter().map(|p| p.data_set_index).min());
    let Some(first_ds) = min_ds else {
        return (Vec::new(), Vec::new());
    };
    let ds0 = points.iter().filter(|p| p.data_set_index == first_ds).cloned().collect();
    let ds1 = points.iter().filter(|p| p.data_set_index != first_ds).cloned().collect();
    (ds0, ds1)
}

fn estimate_global_ns_and_bg(primary: &[DataPoint], ds1: &[DataPoint]) -> (f64, f64) {
    let (ymin, ymax) = data_y_min_max(primary);
    let (_, xmax) = data_x_min_max(primary);
    let finite_ds1: Vec<(f64, f64)> = ds1.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
    if finite_ds1.len() >= 2 {
        let n = finite_ds1.len() as f64;
        let mx = finite_ds1.iter().map(|&(x, _)| x).sum::<f64>() / n;
        let my = finite_ds1.iter().map(|&(_, y)| y).sum::<f64>() / n;
        let mut sxx = 0.0_f64;
        let mut sxy = 0.0_f64;
        for &(x, y) in &finite_ds1 {
            let dx = x - mx;
            sxx += dx * dx;
            sxy += dx * (y - my);
        }
        let slope = if sxx > 1e-30 && sxx.is_finite() && sxy.is_finite() { (sxy / sxx).max(0.0) } else { 0.0 };
        let bg = my - slope * mx;
        if slope.is_finite() && bg.is_finite() {
            return (slope, bg);
        }
    }
    (((ymax - ymin) / xmax.max(1e-12)) * 0.05, ymin)
}

/// Global one-site total and nonspecific binding (`dataset 0` = Total, `dataset >= 1` = Nonspecific).
/// Reference: Langmuir (1918) specific term plus linear nonspecific binding; shared-parameter
/// global fit per Motulsky & Christopoulos (2004).
pub(super) struct OneSiteTotalAndNsGlobal;

impl ParametricModel for OneSiteTotalAndNsGlobal {
    impl_static_meta!(
        "one_site_total_and_ns_global",
        "One-site total and nonspecific binding (global)",
        EquationCategory::ReceptorBinding,
        ["Bmax", "Kd", "NS", "Background"]
    );

    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 < 0.0 || params.len() < 4 || !params[..4].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bmax, kd, ns, bg] = [params[0], params[1], params[2], params[3]];
        if dataset_index == 0 {
            if kd <= 0.0 {
                return None;
            }
            let y = bmax * x0 / (kd + x0) + ns * x0 + bg;
            y.is_finite().then_some(y)
        } else {
            let y = ns * x0 + bg;
            y.is_finite().then_some(y)
        }
    }

    fn grad(&self, x: &[f64], params: &[f64], dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || x0 < 0.0 || params.len() < 4 || out.len() < 4 || !params[..4].iter().all(|v| v.is_finite()) {
            return false;
        }
        if dataset_index == 0 {
            let [bmax, kd] = [params[0], params[1]];
            if kd <= 0.0 {
                return false;
            }
            let denom = kd + x0;
            out[0] = x0 / denom;
            out[1] = -bmax * x0 / (denom * denom);
            out[2] = x0;
            out[3] = 1.0;
        } else {
            out[0] = 0.0;
            out[1] = 0.0;
            out[2] = x0;
            out[3] = 1.0;
        }
        out[..4].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ds0, ds1) = split_total_and_ns_datasets(points);
        let primary = if ds0.is_empty() { points } else { &ds0 };
        let (ymin, ymax) = data_y_min_max(primary);
        let (_, xmax) = data_x_min_max(primary);
        let kd = estimate_positive_x_midpoint(primary, 1e-30);
        let (ns, bg) = estimate_global_ns_and_bg(primary, &ds1);
        let bmax = positive_or_default((ymax - bg - ns * xmax).max(ymax - ymin), 1.0);
        vec![bmax, kd, ns, bg]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-30), None), (Some(0.0), None), (None, None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![shared_global_rule("Bmax"), shared_global_rule("Kd"), shared_global_rule("NS"), shared_global_rule("Background")]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ns = ctx.val("NS", "\\text{NS}");
        let bg = ctx.val("Background", "\\text{Background}");
        if ctx.data_set_index().is_some_and(|ds| ds > 0) {
            return Some(format!("Y = {ns} \\cdot X + {bg}"));
        }
        Some(format!("Y = \\frac{{{} \\cdot X}}{{{} + X}} + {ns} \\cdot X + {bg}", ctx.val("Bmax", "B_{\\max}"), ctx.val("Kd", "K_d")))
    }
}

/// Global two-site total and nonspecific binding (`dataset 0` = Total, `dataset >= 1` = Nonspecific).
/// Reference: two-site Langmuir (1918) specific term plus linear nonspecific binding; global fit
/// per Motulsky & Christopoulos (2004).
pub(super) struct TwoSiteTotalAndNsGlobal;

impl ParametricModel for TwoSiteTotalAndNsGlobal {
    impl_static_meta!(
        "two_site_total_and_ns_global",
        "Two-site total and nonspecific binding (global)",
        EquationCategory::ReceptorBinding,
        ["BmaxHi", "KdHi", "BmaxLo", "KdLo", "NS", "Background"]
    );

    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 < 0.0 || params.len() < 6 || !params[..6].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bmax_hi, kd_hi, bmax_lo, kd_lo, ns, bg] = [params[0], params[1], params[2], params[3], params[4], params[5]];
        if dataset_index == 0 {
            if kd_hi <= 0.0 || kd_lo <= 0.0 {
                return None;
            }
            let y = bmax_hi * x0 / (kd_hi + x0) + bmax_lo * x0 / (kd_lo + x0) + ns * x0 + bg;
            y.is_finite().then_some(y)
        } else {
            let y = ns * x0 + bg;
            y.is_finite().then_some(y)
        }
    }

    fn grad(&self, x: &[f64], params: &[f64], dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || x0 < 0.0 || params.len() < 6 || out.len() < 6 || !params[..6].iter().all(|v| v.is_finite()) {
            return false;
        }
        if dataset_index == 0 {
            let [bmax_hi, kd_hi, bmax_lo, kd_lo] = [params[0], params[1], params[2], params[3]];
            if kd_hi <= 0.0 || kd_lo <= 0.0 {
                return false;
            }
            let denom_hi = kd_hi + x0;
            let denom_lo = kd_lo + x0;
            out[0] = x0 / denom_hi;
            out[1] = -bmax_hi * x0 / (denom_hi * denom_hi);
            out[2] = x0 / denom_lo;
            out[3] = -bmax_lo * x0 / (denom_lo * denom_lo);
            out[4] = x0;
            out[5] = 1.0;
        } else {
            out[0] = 0.0;
            out[1] = 0.0;
            out[2] = 0.0;
            out[3] = 0.0;
            out[4] = x0;
            out[5] = 1.0;
        }
        out[..6].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ds0, ds1) = split_total_and_ns_datasets(points);
        let primary = if ds0.is_empty() { points } else { &ds0 };
        let (ymin, ymax) = data_y_min_max(primary);
        let (_, xmax) = data_x_min_max(primary);
        let (ns, bg) = estimate_global_ns_and_bg(primary, &ds1);
        let spec_pts: Vec<DataPoint> = primary.iter().map(|p| DataPoint::xy(p.x0(), p.y - (ns * p.x0() + bg))).collect();
        let (_, spec_ymax) = data_y_min_max(&spec_pts);
        let bmax_tot = positive_or_default(spec_ymax.max(ymax - bg - ns * xmax).max(ymax - ymin), 1.0);
        let raw_kd = estimate_x_at_ymid(&spec_pts);
        let kd_mid = positive_or_default(raw_kd, 0.2 * positive_or_default(xmax, 1e-9));
        let kd_hi = positive_or_default(0.2 * kd_mid, 1e-12);
        let kd_lo = positive_or_default(5.0 * kd_mid, 1e-12);
        vec![0.5 * bmax_tot, kd_hi, 0.5 * bmax_tot, kd_lo, ns, bg]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-15), None), (Some(0.0), None), (Some(1e-15), None), (Some(0.0), None), (None, None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![
            shared_global_rule("BmaxHi"),
            shared_global_rule("KdHi"),
            shared_global_rule("BmaxLo"),
            shared_global_rule("KdLo"),
            shared_global_rule("NS"),
            shared_global_rule("Background"),
        ]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ns = ctx.val("NS", "\\text{NS}");
        let bg = ctx.val("Background", "\\text{Background}");
        if ctx.data_set_index().is_some_and(|ds| ds > 0) {
            return Some(format!("Y = {ns} \\cdot X + {bg}"));
        }
        Some(format!(
            "Y = \\frac{{{} \\cdot X}}{{{} + X}} + \\frac{{{} \\cdot X}}{{{} + X}} + {ns} \\cdot X + {bg}",
            ctx.val("BmaxHi", "B_{\\max,\\text{Hi}}"),
            ctx.val("KdHi", "K_{d,\\text{Hi}}"),
            ctx.val("BmaxLo", "B_{\\max,\\text{Lo}}"),
            ctx.val("KdLo", "K_{d,\\text{Lo}}"),
        ))
    }
}

/// Specific saturation binding with ligand depletion (Swillens 1995 / Morrison quadratic root).
/// Free ligand solves `Total = Free * (1 + NS) + Rt * Free / (Kd + Free)`.
/// Reference: Swillens (1995); quadratic-root treatment as in Morrison (1969).
pub(super) struct OneSiteSpecificLigandDepletion;

impl OneSiteSpecificLigandDepletion {
    fn solve_free_ligand(hot_tot: f64, rt: f64, kd: f64, ns: f64) -> Option<(f64, f64)> {
        let a = 1.0 + ns;
        if !a.is_finite() || a <= 0.0 || !kd.is_finite() || kd <= 0.0 || !rt.is_finite() || rt < 0.0 || !hot_tot.is_finite() || hot_tot < 0.0 {
            return None;
        }
        if hot_tot == 0.0 {
            return Some((0.0, a));
        }
        let r_a = rt / a;
        let x_a = hot_tot / a;
        if !r_a.is_finite() || !x_a.is_finite() {
            return None;
        }
        let scale = kd.max(r_a).max(x_a);
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let k_s = kd / scale;
        let r_s = r_a / scale;
        let x_s = x_a / scale;
        let q_s = (r_s - x_s) + k_s;
        let disc_s = q_s.hypot(2.0 * k_s.sqrt() * x_s.sqrt());
        if !disc_s.is_finite() {
            return None;
        }
        let l_s = if q_s >= 0.0 {
            let denom = q_s + disc_s;
            if !denom.is_finite() || denom <= 0.0 {
                return None;
            }
            (2.0 * k_s * x_s) / denom
        } else {
            0.5 * (-q_s + disc_s)
        };
        let l_free = scale * l_s;
        l_free.is_finite().then_some((l_free, a))
    }
}

impl ParametricModel for OneSiteSpecificLigandDepletion {
    impl_static_meta!(
        "one_site_specific_ligand_depletion",
        "One-site specific binding with ligand depletion",
        EquationCategory::ReceptorBinding,
        ["Rt", "Kd", "NS"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let hot_tot = x.first().copied()?;
        if !hot_tot.is_finite() || hot_tot < 0.0 || params.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [rt, kd, ns] = [params[0], params[1], params[2]];
        let (l_free, _) = Self::solve_free_ligand(hot_tot, rt, kd, ns)?;
        let denom = kd + l_free;
        if !denom.is_finite() || denom <= 0.0 {
            return None;
        }
        let y = rt * (l_free / denom);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&hot_tot) = x.first() else {
            return false;
        };
        if !hot_tot.is_finite() || hot_tot < 0.0 || params.len() < 3 || out.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [rt, kd, ns] = [params[0], params[1], params[2]];
        let Some((l_free, a)) = Self::solve_free_ligand(hot_tot, rt, kd, ns) else {
            return false;
        };
        let denom = kd + l_free;
        let p = l_free / denom;
        let q = kd / denom;
        let df_dl = a + rt * q / denom;
        if df_dl <= 0.0 || !df_dl.is_finite() {
            return false;
        }
        let y = rt * p;
        out[0] = (a * p) / df_dl;
        out[1] = -(a * rt * p) / (denom * df_dl);
        out[2] = -(y * q) / df_dl;
        out[..3].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let kd = estimate_positive_x_midpoint(points, 1e-30);
        vec![positive_or_default(ymax, 1.0), kd, 0.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-30), None), (Some(0.0), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let rt = ctx.val("Rt", "R_t");
        let kd = ctx.val("Kd", "K_d");
        let ns = ctx.val("NS", "\\text{NS}");
        Some(format!(
            "Y = \\frac{{{rt} + X + {kd} \\cdot (1 + {ns}) - \\sqrt{{({kd} \\cdot (1 + {ns}) + {rt} - X)^{{2}} + 4 \\cdot (1 + {ns}) \\cdot {kd} \\cdot X}}}}{{2}}"
        ))
    }
}

pub(super) struct CompetitionDepletionState {
    pub(super) r: f64,
    pub(super) kd_nm: f64,
    pub(super) ns: f64,
    pub(super) kd: f64,
    pub(super) hot_nm: f64,
    pub(super) ki: f64,
    pub(super) i_tot: f64,
}

#[inline]
fn eval_competition_mass_balance(r: f64, rt: f64, hot_nm: f64, kd: f64, i_tot: f64, ki: f64) -> (f64, f64) {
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

fn tighten_competition_bracket(rt: f64, hot_nm: f64, kd: f64, i_tot: f64, ki: f64) -> (f64, f64) {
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

/// One-site competitive binding with depletion of both radioligand and unlabeled competitor (`X = log10[Competitor M]`).
/// Solves the exact mass balance `Rt = R + Hot * R / (Kd * (1 + NS) + R) + I * R / (Ki + R)` numerically
/// for free receptor `R`; `Y` is the total bound radioligand (specific + nonspecific `NS * FreeHot`),
/// `Hot * (R + NS * Kd) / (Kd * (1 + NS) + R)`, where `FreeHot = Hot * Kd / (Kd * (1 + NS) + R)`.
/// Reference: exact two-ligand competition with depletion and nonspecific binding, Swillens (1995);
/// see also Wang (1995).
pub(super) struct OneSiteCompetitionLigandDepletion;

impl OneSiteCompetitionLigandDepletion {
    fn solve_free_receptor(x0: f64, params: &[f64]) -> Option<CompetitionDepletionState> {
        if !x0.is_finite() || params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [rt, hot_nm, kd_nm, log_ki, ns] = [params[0], params[1], params[2], params[3], params[4]];
        if rt < 0.0 || hot_nm < 0.0 || kd_nm <= 0.0 || ns < 0.0 {
            return None;
        }
        let i_tot = safe_pow10(x0 + 9.0)?;
        let ki = safe_pow10(log_ki + 9.0)?;
        let kd = kd_nm * (1.0 + ns);
        if !kd.is_finite() || kd <= 0.0 || ki <= 0.0 {
            return None;
        }
        if rt == 0.0 {
            return Some(CompetitionDepletionState { r: 0.0, kd_nm, ns, kd, hot_nm, ki, i_tot });
        }
        let (mut lo, mut hi) = tighten_competition_bracket(rt, hot_nm, kd, i_tot, ki);
        let mut r = 0.5 * (lo + hi);
        let mut prev_step = (hi - lo).max(0.0);
        for _ in 0..64 {
            if (hi - lo) <= 1e-14 * r.max(1e-300) {
                break;
            }
            let (g, gp) = eval_competition_mass_balance(r, rt, hot_nm, kd, i_tot, ki);
            if !g.is_finite() || !gp.is_finite() || gp < 1.0 {
                let mid = 0.5 * (lo + hi);
                if mid == lo || mid == hi || mid == r {
                    break;
                }
                prev_step = (hi - lo).max(0.0);
                r = mid;
                continue;
            }
            if g == 0.0 {
                break;
            }
            if g < 0.0 {
                lo = r;
            } else {
                hi = r;
            }
            let delta = g / gp;
            let r_new = r - delta;
            let step_abs = delta.abs();
            if r_new.is_finite() && r_new > lo && r_new < hi && step_abs <= 0.5 * prev_step {
                prev_step = step_abs;
                r = r_new;
                if step_abs <= 1e-14 * r.max(1e-300) {
                    break;
                }
            } else {
                let mid = 0.5 * (lo + hi);
                prev_step = (hi - lo).max(0.0);
                if mid == lo || mid == hi || mid == r {
                    break;
                }
                r = mid;
            }
        }
        r.is_finite().then_some(CompetitionDepletionState { r, kd_nm, ns, kd, hot_nm, ki, i_tot })
    }
}

impl ParametricModel for OneSiteCompetitionLigandDepletion {
    impl_static_meta!(
        "one_site_competition_ligand_depletion",
        "One-site competitive binding with ligand depletion",
        EquationCategory::ReceptorBinding,
        ["Rt", "HotNM", "KdNM", "LogKi", "NS"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        let st = Self::solve_free_receptor(x0, params)?;
        let y = ((st.r + st.ns * st.kd_nm) / (st.kd + st.r)) * st.hot_nm;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if out.len() < 5 {
            return false;
        }
        let Some(st) = Self::solve_free_receptor(x0, params) else {
            return false;
        };
        let d_d = st.kd + st.r;
        let d_i = st.ki + st.r;
        let p_d = st.r / d_d;
        let q_d = st.kd / d_d;
        let q_i = st.ki / d_i;
        let one_plus_ns = 1.0 + st.ns;
        let alpha = (st.hot_nm / d_d) * q_d;
        let alpha_sp = (st.hot_nm / d_d) * (st.kd_nm / d_d);
        let beta = (st.i_tot / d_i) * q_i;
        let rest_g = 1.0 + beta;
        let g_prime = alpha + rest_g;
        if !g_prime.is_finite() || g_prime < 1.0 {
            return false;
        }
        // Y = (B*_sp + NS * HotNM) / (1 + NS) where B*_sp = HotNM * p_d, so all partials remain cancellation-free.
        out[0] = alpha_sp / g_prime;
        out[1] = (st.ns + p_d * (rest_g / g_prime)) / one_plus_ns;
        out[2] = -((st.hot_nm * p_d) / d_d) * (rest_g / g_prime);
        out[3] = alpha_sp * (core::f64::consts::LN_10 * st.r * beta) / g_prime;
        out[4] = ((st.hot_nm * st.kd_nm) / (d_d * one_plus_ns)) * ((alpha + q_d * rest_g) / g_prime);
        out[..5].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let rt_guess = if ymax.is_finite() && ymax > 0.0 { 2.0 * ymax } else { 1.0 };
        let log_ki = if points.is_empty() { -8.0 } else { estimate_x_at_ymid(points) };
        vec![rt_guess, 1.0, 1.0, log_ki, 0.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(0.0), None), (Some(1e-15), None), (None, None), (Some(0.0), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let rt = ctx.val("Rt", "R_t");
        let hot_f = ctx.factor("HotNM", "\\text{HotNM}");
        let kd = ctx.val("KdNM", "K_{d,\\text{nM}}");
        let kd_f = ctx.factor("KdNM", "K_{d,\\text{nM}}");
        let log_ki = ctx.val("LogKi", "\\log K_i");
        let ns = ctx.val("NS", "\\text{NS}");
        let r_free = format!("R({rt}, {log_ki}, X)");
        Some(format!("Y = \\frac{{({r_free} + {ns} \\cdot {kd_f}) \\cdot {hot_f}}}{{{kd} \\cdot (1 + {ns}) + {r_free}}}"))
    }
}

/// Allosteric ternary-complex saturation binding with modulator concentration `ModConc`:
/// `B = Bmax * X / (X + Kd * (1 + ModConc/Kb) / (1 + alpha * ModConc/Kb))`.
/// Reference: Ehlert (1988).
pub(super) struct AllostericModulatorSaturation;

impl ParametricModel for AllostericModulatorSaturation {
    impl_static_meta!(
        "allosteric_modulator_saturation",
        "Allosteric modulator saturation binding",
        EquationCategory::ReceptorBinding,
        ["Bmax", "Kd", "alpha", "Kb", "ModConc"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 < 0.0 || params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bmax, kd, alpha, kb, mod_conc] = [params[0], params[1], params[2], params[3], params[4]];
        if kd <= 0.0 || kb <= 0.0 || alpha < 0.0 || mod_conc < 0.0 {
            return None;
        }
        let u = mod_conc / kb;
        let num_factor = 1.0 + alpha * u;
        let mod_factor = 1.0 + u;
        let denom = kd * mod_factor + x0 * num_factor;
        if denom <= 0.0 {
            return None;
        }
        let y = bmax * x0 * num_factor / denom;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || x0 < 0.0 || params.len() < 5 || out.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [bmax, kd, alpha, kb, mod_conc] = [params[0], params[1], params[2], params[3], params[4]];
        if kd <= 0.0 || kb <= 0.0 || alpha < 0.0 || mod_conc < 0.0 {
            return false;
        }
        let u = mod_conc / kb;
        let n = 1.0 + alpha * u;
        let m = 1.0 + u;
        let denom = kd * m + x0 * n;
        if denom <= 0.0 {
            return false;
        }
        let d2 = denom * denom;
        out[0] = (x0 * n) / denom;
        out[1] = -(bmax * x0 * n * m) / d2;
        out[2] = (bmax * x0 * kd * m * u) / d2;
        out[3] = -(bmax * x0 * kd * (alpha - 1.0) * u) / (kb * d2);
        out[4] = (bmax * x0 * kd * (alpha - 1.0)) / (kb * d2);
        out[..5].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let kd = estimate_positive_x_midpoint(points, 1e-30);
        vec![positive_or_default(ymax, 1.0), kd, 1.0, 1e-6, 0.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-30), None), (Some(0.0), None), (Some(1e-30), None), (Some(0.0), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let mod_c = ctx.val("ModConc", "\\text{ModConc}");
        let kb = ctx.denom("Kb", "K_b");
        let alpha = ctx.val("alpha", "\\alpha");
        Some(format!(
            "Y = \\frac{{{} \\cdot X \\cdot (1 + {alpha} \\cdot {mod_c} / {kb})}}{{{} \\cdot (1 + {mod_c} / {kb}) + X \\cdot (1 + {alpha} \\cdot {mod_c} / {kb})}}",
            ctx.val("Bmax", "B_{\\max}"),
            ctx.val("Kd", "K_d"),
        ))
    }
}

/// Homologous one-site competitive binding (`Kd_cold == Kd_hot`, `X = log10[Cold]`):
/// `B = Bmax * Hot / (Hot + Cold + Kd) + NS`.
/// Reference: DeBlasi, O'Reilly & Motulsky (1989).
pub(super) struct HomologousOneSiteCompetition;

impl ParametricModel for HomologousOneSiteCompetition {
    impl_static_meta!(
        "homologous_one_site_competition",
        "Homologous one-site competitive binding",
        EquationCategory::ReceptorBinding,
        ["Bmax", "Kd", "NS", "HotConc"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < 4 || !params[..4].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bmax, kd, ns, hot_conc] = [params[0], params[1], params[2], params[3]];
        if kd <= 0.0 || hot_conc <= 0.0 {
            return None;
        }
        let cold = safe_pow10(x0)?;
        let denom = hot_conc + cold + kd;
        let y = bmax * hot_conc / denom + ns;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 4 || out.len() < 4 || !params[..4].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [bmax, kd, _, hot_conc] = [params[0], params[1], params[2], params[3]];
        if kd <= 0.0 || hot_conc <= 0.0 {
            return false;
        }
        let Some(cold) = safe_pow10(x0) else {
            return false;
        };
        let denom = hot_conc + cold + kd;
        let d2 = denom * denom;
        out[0] = hot_conc / denom;
        out[1] = -(bmax * hot_conc) / d2;
        out[2] = 1.0;
        out[3] = (bmax * (cold + kd)) / d2;
        out[..4].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let x_mid = estimate_x_at_ymid(points);
        let ic50 = safe_pow10(x_mid).unwrap_or(1e-9).max(1e-18);
        let hot = 0.5 * ic50;
        let kd = 0.5 * ic50;
        let bmax = 2.0 * positive_or_default(ymax - ymin, 1.0);
        vec![bmax, kd, ymin, hot]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-18), None), (None, None), (Some(1e-18), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let hot = ctx.val("HotConc", "\\text{HotConc}");
        Some(format!(
            "Y = \\frac{{{} \\cdot {hot}}}{{{hot} + 10^{{X}} + {}}} + {}",
            ctx.val("Bmax", "B_{\\max}"),
            ctx.val("Kd", "K_d"),
            ctx.val("NS", "\\text{NS}"),
        ))
    }
}

/// Motulsky-Mahan (1984) closed-form competitive binding kinetics vs time `t = X`.
/// Reference: Motulsky & Mahan (1984), eq. for radioligand binding in the presence of an unlabeled
/// competitor (`kon1`/`koff1` radioligand, `kon2`/`koff2` competitor).
pub(super) struct MotulskyMahanKinetics;

impl ParametricModel for MotulskyMahanKinetics {
    impl_static_meta!(
        "motulsky_mahan_kinetics",
        "Motulsky-Mahan competitive binding kinetics",
        EquationCategory::ReceptorBinding,
        ["Bmax", "kon1", "koff1", "kon2", "koff2", "L", "I"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || t < 0.0 || params.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bmax, kon1, koff1, kon2, koff2, l, i] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        if bmax < 0.0 || kon1 < 0.0 || koff1 < 0.0 || kon2 < 0.0 || koff2 <= 0.0 || l < 0.0 || i < 0.0 {
            return None;
        }
        if t == 0.0 || kon1 == 0.0 || l == 0.0 {
            return Some(0.0);
        }
        let ka = kon1 * l + koff1;
        let kb = kon2 * i + koff2;
        let s = (ka - kb).hypot(2.0 * (kon1 * l).sqrt() * (kon2 * i).sqrt());
        let kf = 0.5 * (ka + kb + s);
        let kf_ks = kon1 * l * koff2 + koff1 * kon2 * i + koff1 * koff2;
        if kf <= 0.0 || kf_ks <= 0.0 {
            return None;
        }
        let ks = kf_ks / kf;
        let z_s = -ks * t;
        let term1 = (koff2 / kf_ks) * (-z_s.exp_m1());
        let z_diff = -s * t;
        let phi1 = if z_diff.abs() < 1e-7 { 1.0 + z_diff * (0.5 + z_diff / 6.0) } else { z_diff.exp_m1() / z_diff };
        // Rewrite `1 - koff2 / kf = ((kf - kb) + kon2 * i) / kf` without cancellation when `koff2 ≈ kf`.
        let kf_minus_kb = if ka >= kb { 0.5 * ((ka - kb) + s) } else { (2.0 * (kon1 * l) * (kon2 * i)) / (s + (kb - ka)) };
        let term2 = ((kf_minus_kb + kon2 * i) / kf) * z_s.exp() * t * phi1;
        let y = bmax * kon1 * l * (term1 + term2);
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        vec![positive_or_default(ymax, 1.0), 1e6, 0.1, 1e6, 0.1, 1e-8, 1e-8]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(0.0), None), (Some(0.0), None), (Some(0.0), None), (Some(1e-12), None), (Some(0.0), None), (Some(0.0), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bmax = ctx.val("Bmax", "B_{\\max}");
        let kon1 = ctx.factor("kon1", "k_{\\text{on},1}");
        let koff2 = ctx.val("koff2", "k_{\\text{off},2}");
        let l = ctx.factor("L", "L");
        if ctx.substituted()
            && let (Some(k1), Some(kr1), Some(k2), Some(kr2), Some(lv), Some(iv)) =
                (ctx.find("kon1"), ctx.find("koff1"), ctx.find("kon2"), ctx.find("koff2"), ctx.find("L"), ctx.find("I"))
            && [k1, kr1, k2, lv, iv].into_iter().all(|v| v >= 0.0)
            && kr2 > 0.0
        {
            let ka = k1 * lv + kr1;
            let kb = k2 * iv + kr2;
            let s = (ka - kb).hypot(2.0 * (k1 * lv).sqrt() * (k2 * iv).sqrt());
            let kf = 0.5 * (ka + kb + s);
            let kf_ks = k1 * lv * kr2 + kr1 * k2 * iv + kr1 * kr2;
            if s.is_finite() && s > 0.0 && kf.is_finite() && kf > 0.0 && kf_ks.is_finite() && kf_ks > 0.0 {
                let ks = kf_ks / kf;
                if ks.is_finite() && ks > 0.0 && kf > ks {
                    let kf_s = ctx.num(kf);
                    let ks_s = ctx.num(ks);
                    let ks_f = ctx.factor_num(ks);
                    return Some(format!(
                        "Y = \\frac{{{bmax} \\cdot {kon1} \\cdot {l}}}{{{kf_s} - {ks_s}}} \\cdot (\\frac{{{koff2} \\cdot ({kf_s} - {ks_s})}}{{{kf_s} \\cdot {ks_f}}} + \\frac{{{koff2} - {kf_s}}}{{{kf_s}}} \\cdot \\exp(-{kf_s} \\cdot X) - \\frac{{{koff2} - {ks_s}}}{{{ks_s}}} \\cdot \\exp(-{ks_s} \\cdot X))"
                    ));
                }
            }
        }
        Some(format!(
            "Y = \\frac{{{bmax} \\cdot {kon1} \\cdot {l}}}{{K_F - K_S}} \\cdot (\\frac{{{koff2} \\cdot (K_F - K_S)}}{{K_F \\cdot K_S}} + \\frac{{{koff2} - K_F}}{{K_F}} \\cdot \\exp(-K_F \\cdot X) - \\frac{{{koff2} - K_S}}{{K_S}} \\cdot \\exp(-K_S \\cdot X))"
        ))
    }
}

/// One-site total saturation binding accounting for ligand depletion (Swillens 1995):
/// fits total bound radioligand `Y` (cpm) vs. total added radioligand `X` (cpm) holding
/// `SpecAct` (cpm/fmol) and `Vol` (mL) constant, with `Kd_cpm = Kd * Vol * 1000 * SpecAct`:
/// `a = -(1 + NS)`, `b = Kd_cpm * (1 + NS) + X * (1 + 2 * NS) + Bmax`,
/// `c = -X * (NS * Kd_cpm + NS * X + Bmax)`, `Y = (-b + sqrt(b^2 - 4*a*c)) / (2*a)`.
///
/// Reference: Swillens (1995).
pub(super) struct OneSiteTotalLigandDepletion;

impl ParametricModel for OneSiteTotalLigandDepletion {
    impl_static_meta!(
        "one_site_total_ligand_depletion",
        "One-site total binding, accounting for ligand depletion",
        EquationCategory::ReceptorBinding,
        ["Bmax", "Kd", "NS", "SpecAct", "Vol"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 < 0.0 || params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bmax, kd, ns, spec_act, vol] = [params[0], params[1], params[2], params[3], params[4]];
        if bmax < 0.0 || kd <= 0.0 || ns < 0.0 || spec_act <= 0.0 || vol <= 0.0 {
            return None;
        }
        if x0 == 0.0 {
            return Some(0.0);
        }
        let kd_cpm = kd * vol * 1000.0 * spec_act;
        if !kd_cpm.is_finite() || kd_cpm <= 0.0 {
            return None;
        }
        // Divide the quadratic by a_neg = (1 + NS) >= 1 and rescale by max(kd_cpm, x0, bmax / a_neg),
        // then evaluate the exact non-cancelling discriminant (kd + (bmax - x0)/a_neg)^2 + 4 * kd * (x0/a_neg).
        let a_neg = 1.0 + ns;
        let f_ns = ns / a_neg;
        let b_a = bmax / a_neg;
        let scale = kd_cpm.max(x0).max(b_a);
        if !a_neg.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let k_s = kd_cpm / scale;
        let x_s = x0 / scale;
        let b_as = b_a / scale;
        let x_as = x_s / a_neg;
        let b_s = k_s + (1.0 + f_ns) * x_s + b_as;
        let disc_s = ((b_as - x_as) + k_s).hypot(2.0 * k_s.sqrt() * x_as.sqrt());
        let denom_s = b_s + disc_s;
        if !disc_s.is_finite() || !denom_s.is_finite() || denom_s <= 0.0 {
            return None;
        }
        let frac = (2.0 * (f_ns * k_s + f_ns * x_s + b_as)) / denom_s;
        if !frac.is_finite() {
            return None;
        }
        let y = x0 * frac.min(1.0);
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (_, xmax) = data_x_min_max(points);
        let spec_act = 2000.0;
        let vol = 0.5;
        let kd_guess = positive_or_default(estimate_x_at_ymid(points).abs() / (vol * 1000.0 * spec_act), 1e-4);
        let ns_guess = if xmax > 0.0 { (0.05 * ymax / xmax).clamp_or_lo(0.0, 0.5) } else { 0.01 };
        vec![positive_or_default(ymax, 1.0), kd_guess, ns_guess, spec_act, vol]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (Some(1e-15), None), (Some(0.0), None), (Some(1e-15), None), (Some(1e-15), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            let kd_cpm = params[1] * params[4] * 1000.0 * params[3];
            if kd_cpm > 0.0 {
                push_finite_scalar(&mut out, "Kd_cpm", kd_cpm);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bmax = ctx.val("Bmax", "B_{\\max}");
        let kd = ctx.val("Kd", "K_d");
        let ns = ctx.val("NS", "\\text{NS}");
        let sa = ctx.factor("SpecAct", "\\text{SpecAct}");
        let vol = ctx.factor("Vol", "\\text{Vol}");
        let kd_cpm = format!("({kd} \\cdot {vol} \\cdot 1000 \\cdot {sa})");
        let b_term = format!("{kd_cpm} \\cdot (1 + {ns}) + X \\cdot (1 + 2 \\cdot {ns}) + {bmax}");
        let c_term = format!("X \\cdot ({ns} \\cdot {kd_cpm} + {ns} \\cdot X + {bmax})");
        Some(format!("Y = \\frac{{2 \\cdot {c_term}}}{{{b_term} + \\sqrt{{({b_term})^{{2}} - 4 \\cdot (1 + {ns}) \\cdot {c_term}}}}}"))
    }
}

/// Two-site competitive binding fitting two log10 inhibitory/potency sites directly:
/// `Y = Bottom + (Top - Bottom) * [Frac / (1 + 10^(X - Log1)) + (1 - Frac) / (1 + 10^(X - Log2))]`.
///
/// Reference: two-site Langmuir (1918) competition per Motulsky & Christopoulos (2004).
pub(super) struct CompetitionTwoSiteLog {
    pub(super) meta: ModelMeta,
    pub(super) classic: bool,
}

impl ParametricModel for CompetitionTwoSiteLog {
    impl_meta_methods!();

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, f_hi, log_hi, log_lo] = [params[0], params[1], params[2], params[3], params[4]];
        let (s1, _) = sigmoid_from_log_x(x0, log_hi, -1.0)?;
        let (s2, _) = sigmoid_from_log_x(x0, log_lo, -1.0)?;
        let y = bottom + (top - bottom) * (f_hi * s1 + (1.0 - f_hi) * s2);
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let m = estimate_x_at_ymid(points);
        vec![ymin, ymax, 0.5, m - 1.0, m + 1.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), Some(1.0)), (None, None), (None, None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            let (lbl_1, lbl_2) = if self.classic { ("EC50_1", "EC50_2") } else { ("IC50_Hi", "IC50_Lo") };
            if let Some(c1) = safe_pow10(params[3]) {
                push_finite_scalar(&mut out, lbl_1, c1);
            }
            if let Some(c2) = safe_pow10(params[4]) {
                push_finite_scalar(&mut out, lbl_2, c2);
            }
            if params[0].is_finite() && params[1].is_finite() {
                push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let (f_key, f_tex, l1_key, l1_tex, l2_key, l2_tex) = if self.classic {
            ("Fraction_1", "\\text{Fraction}_1", "LogEC50_1", "\\log\\text{EC}_{50,1}", "LogEC50_2", "\\log\\text{EC}_{50,2}")
        } else {
            (
                "FractionHi",
                "\\text{Fraction}_{\\text{Hi}}",
                "LogIC50_Hi",
                "\\log\\text{IC}_{50,\\text{Hi}}",
                "LogIC50_Lo",
                "\\log\\text{IC}_{50,\\text{Lo}}",
            )
        };
        let frac = ctx.val(f_key, f_tex);
        Some(format!(
            "Y = {bot} + ({top} - {bot}) \\cdot (\\frac{{{frac}}}{{1 + 10^{{X - {}}}}} + \\frac{{1 - {frac}}}{{1 + 10^{{X - {}}}}})",
            ctx.val(l1_key, l1_tex),
            ctx.val(l2_key, l2_tex),
        ))
    }
}

/// Allosteric modulator radioligand titration (`X = log10[A] (M)`):
/// `K_app = HotKdNM * (1 + [A] / KB) / (1 + alpha * [A] / KB)`,
/// `Y = Y0 * (RadioligandNM + HotKdNM) / (RadioligandNM + K_app)`,
/// where `KB = 10^LogKB` and `alpha = 10^LogAlpha`.
///
/// Reference: Ehlert (1988); Christopoulos & Kenakin (2002).
pub(super) struct AllostericModulatorCompetition;

impl ParametricModel for AllostericModulatorCompetition {
    impl_static_meta!(
        "allosteric_modulator_competition",
        "Allosteric modulator titration (radioligand competition)",
        EquationCategory::ReceptorBinding,
        ["Y0", "LogKB", "LogAlpha", "RadioligandNM", "HotKdNM"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [y0, log_kb, log_alpha, hot_nm, hot_kd_nm] = [params[0], params[1], params[2], params[3], params[4]];
        if hot_nm < 0.0 || hot_kd_nm <= 0.0 {
            return None;
        }
        let eval_with_k_app = |k_app: f64| -> Option<f64> {
            let denom = hot_nm + k_app;
            if !denom.is_finite() || denom <= 0.0 {
                return None;
            }
            let y = y0 * (hot_nm + hot_kd_nm) / denom;
            y.is_finite().then_some(y)
        };
        let eval_overflow_factor = |log_f: f64| -> Option<f64> {
            let log_k_app = hot_kd_nm.log10() + log_f;
            if log_k_app > 300.0 { Some(0.0) } else { eval_with_k_app(safe_pow10(log_k_app)?) }
        };
        let log_u = x0 - log_kb;
        let log_au = log_u + log_alpha;
        let factor = if log_u > 100.0 && log_au > 100.0 {
            let log_f = -log_alpha;
            if log_f < -300.0 {
                0.0
            } else if log_f > 300.0 {
                return eval_overflow_factor(log_f);
            } else {
                safe_pow10(log_f)?
            }
        } else if log_u < -100.0 && log_au < -100.0 {
            1.0
        } else if log_au > 300.0 {
            let log_num = if log_u > 20.0 {
                log_u
            } else if log_u < -20.0 {
                0.0
            } else {
                10.0_f64.powf(log_u).ln_1p() / core::f64::consts::LN_10
            };
            let log_f = log_num - log_au;
            if log_f < -300.0 { 0.0 } else { safe_pow10(log_f)? }
        } else if log_u > 300.0 {
            let log_den = if log_au > 20.0 {
                log_au
            } else if log_au < -20.0 {
                0.0
            } else {
                10.0_f64.powf(log_au).ln_1p() / core::f64::consts::LN_10
            };
            let log_f = log_u - log_den;
            if log_f <= 300.0 { safe_pow10(log_f)? } else { return eval_overflow_factor(log_f) }
        } else {
            let u = if log_u < -300.0 { 0.0 } else { safe_pow10(log_u)? };
            let au = if log_au < -300.0 { 0.0 } else { safe_pow10(log_au)? };
            (1.0 + u) / (1.0 + au)
        };
        if !factor.is_finite() {
            return None;
        }
        eval_with_k_app(hot_kd_nm * factor)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        vec![positive_or_default(ymax, 1.0), estimate_x_at_ymid(points), -0.5, 1.0, 1.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (Some(0.0), None), (Some(1e-15), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            if let Some(kb) = safe_pow10(params[1]) {
                out.push(DerivedScalar::new("KB", kb, None));
            }
            if let Some(alpha) = safe_pow10(params[2]) {
                out.push(DerivedScalar::new("Alpha", alpha, None));
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let y0 = ctx.val("Y0", "Y_0");
        let log_kb = ctx.val("LogKB", "\\log K_B");
        let log_alpha = ctx.val("LogAlpha", "\\log\\alpha");
        let hot = ctx.val("RadioligandNM", "[\\text{Hot}]");
        let kd = ctx.val("HotKdNM", "K_{d,\\text{hot}}");
        Some(format!(
            "Y = {y0} \\cdot \\frac{{{hot} + {kd}}}{{{hot} + {kd} \\cdot \\frac{{1 + 10^{{X - {log_kb}}}}}{{1 + 10^{{X - {log_kb} + {log_alpha}}}}}}}"
        ))
    }
}
