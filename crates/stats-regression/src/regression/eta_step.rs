//! Step limit shared by the damped Newton loops of the generalized linear models.
//!
//! References:
//! - Conn, A. R., Gould, N. I. M., & Toint, P. L. (2000). *Trust-Region Methods* (§6.1). SIAM.
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman & Hall.

/// Largest change in any row's linear predictor that one Newton step may make.
///
/// The first steps are kept short, because a full step from the null model can overshoot into
/// saturated fitted values. A fixed limit cannot reach a fit in which one row lies far from the
/// rest (a raw dose of 10000 among doses near 10), so the limit grows while steps succeed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EtaStepLimit {
    start: f64,
    limit: f64,
}

impl EtaStepLimit {
    const GROWTH: f64 = 4.0;

    pub(crate) const fn new(start: f64) -> Self {
        Self { start, limit: start }
    }

    /// Fraction of a Newton step to try first, given the step's largest linear-predictor change.
    pub(crate) fn initial_scale(&self, max_eta_jump: f64) -> f64 {
        if max_eta_jump > self.limit { self.limit / max_eta_jump } else { 1.0 }
    }

    /// Update the limit after a step was accepted at `scale`.
    pub(crate) fn accepted(&mut self, max_eta_jump: f64, scale: f64) {
        let tried = self.initial_scale(max_eta_jump);
        if scale < tried {
            // Step halving was needed: the quadratic model held only up to this length.
            self.limit = (max_eta_jump * scale).max(self.start);
        } else if tried < 1.0 {
            let grown = self.limit * Self::GROWTH;
            if grown.is_finite() {
                self.limit = grown;
            }
        }
    }
}
