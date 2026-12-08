//! Multiplicity & FDR specifications (`docs/implementation/statistics-implementation.md` §4).

/// Familywise error-rate (FWER) or false-discovery-rate (FDR) procedure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum MultiplicityMethod {
    /// No post-hoc multiple-comparisons adjustment (unadjusted pairwise comparisons or omnibus test only).
    #[default]
    #[serde(alias = "none")]
    None,
    /// Tukey's Honestly Significant Difference all-pairwise Studentized range test under pooled MSE (Tukey 1953; Kramer 1956 for unequal sample sizes).
    #[serde(alias = "tukey", alias = "tukey_hsd")]
    TukeyHsd,
    /// Dunnett's many-to-one test comparing every treatment group against a designated control column under pooled MSE (Dunnett 1955).
    Dunnett {
        /// Zero-based index of the reference control group column within the analyzed groups.
        control_column: usize,
    },
    /// Single-step Šídák FWER adjustment `p_adj = 1 - (1 - p)^m` assuming positive orthant dependence / independence (Šídák 1967).
    #[serde(alias = "sidak")]
    Sidak,
    /// Classical single-step Bonferroni FWER bound `p_adj = min(1, m * p)` valid under arbitrary dependence (Dunn 1961).
    #[serde(alias = "bonferroni")]
    Bonferroni,
    /// Sequential step-down Holm–Šídák FWER procedure (`1 - (1 - p_(i))^(m - i + 1)` with monotonicity enforcement; Holm 1979; Šídák 1967).
    #[serde(alias = "holm_sidak")]
    HolmSidak,
    /// Sequential step-down Holm–Bonferroni FWER procedure (`min(1, max_{j<=i} (m - j + 1) * p_(j))`; Holm 1979).
    #[serde(alias = "holm_bonferroni", alias = "holm")]
    HolmBonferroni,
    /// Sequential step-up Hochberg FWER procedure (`min(1, min_{j>=i} (m - j + 1) * p_(j))`; Hochberg 1988; Wright 1992), valid under independent or positively dependent tests (Sarkar & Chang 1997).
    #[serde(alias = "hochberg", alias = "hochberg_1988")]
    Hochberg,
    /// Closed-testing Hommel FWER procedure based on Simes' intersection test (Hommel 1988; Wright 1992), valid under independent or positively dependent tests (Sarkar 1998).
    #[serde(alias = "hommel", alias = "hommel_1988")]
    Hommel,
    /// Duncan's new multiple range test using Studentized range critical values with protection levels `alpha_p = 1 - (1 - alpha)^(p - 1)` (Duncan 1955; omits simultaneous CIs and does not strongly control FWER for `> 2` groups).
    #[serde(alias = "duncan", alias = "duncan_mrt", alias = "duncan_multiple_range")]
    Duncan,
    /// Dunnett's T3 all-pairwise Studentized maximum modulus test for unequal variances and small sample sizes using Welch–Satterthwaite *df* (Dunnett 1980).
    #[serde(alias = "dunnett_t3")]
    DunnettT3,
    /// Games–Howell all-pairwise Studentized range test for heteroscedastic groups with Welch–Satterthwaite *df* (Games & Howell 1976).
    #[serde(alias = "games_howell")]
    GamesHowell,
    /// Tamhane's T2 conservative all-pairwise Šídák-*t* test for unequal variances using Welch–Satterthwaite *df* (Tamhane 1979).
    #[serde(alias = "tamhane_t2")]
    TamhaneT2,
    /// Dunn's nonparametric rank-sum post-hoc comparisons following Kruskal–Wallis or Friedman tests with Bonferroni adjustment (Dunn 1964).
    #[serde(alias = "dunn", alias = "dunn_rank_sum")]
    DunnRankSum,
    /// Orthogonal linear polynomial trend contrast across ordered columns (`1 df` linear slope test; Zar 2010).
    #[serde(alias = "linear_trend")]
    LinearTrend,
    /// Benjamini–Hochberg linear step-up False Discovery Rate procedure emitting *q*-values (Benjamini & Hochberg 1995).
    #[serde(alias = "benjamini_hochberg", alias = "bh", alias = "BH", alias = "fdr")]
    BenjaminiHochbergFdr,
    /// Benjamini–Yekutieli conservative harmonic-sum FDR procedure valid under arbitrary test dependence (Benjamini & Yekutieli 2001).
    #[serde(alias = "benjamini_yekutieli", alias = "by", alias = "BY")]
    BenjaminiYekutieliFdr,
    /// Two-stage adaptive linear step-up Benjamini–Krieger–Yekutieli FDR procedure estimating `pi_0` (Benjamini, Krieger, & Yekutieli 2006).
    #[serde(alias = "benjamini_krieger_yekutieli", alias = "bky")]
    TwoStageBkyFdr,
    /// Student–Newman–Keuls stepwise range test (Newman 1939; Keuls 1952; does not strongly control FWER for `> 3` groups and omits simultaneous CIs).
    #[serde(alias = "newman_keuls", alias = "student_newman_keuls", alias = "snk")]
    NewmanKeuls,
    /// Unadjusted Fisher's Least Significant Difference pairwise *t* comparisons using the omnibus residual MSE and *df* (Fisher 1935).
    #[serde(alias = "fisher_lsd", alias = "lsd", alias = "uncorrected_fisher_lsd")]
    FisherLsd,
    /// Scheffé's simultaneous FWER procedure valid across all possible linear contrasts (`sqrt((k - 1) F_{alpha, k-1, df_err})`; Scheffé 1953).
    #[serde(alias = "scheffe", alias = "scheffé")]
    Scheffe,
}

impl MultiplicityMethod {
    /// Returns `true` for generic *p*-value-based FWER/FDR pairwise adjustment procedures
    /// (Bonferroni, Šídák, Holm–Bonferroni, Hochberg, Hommel, Holm–Šídák, Benjamini–Hochberg,
    /// Benjamini–Yekutieli, and two-stage BKY) that operate directly on raw *p*-values without
    /// requiring ANOVA MSE/Studentized-range or rank-sum distributions.
    #[must_use]
    pub const fn is_pairwise_adjustment(self) -> bool {
        match self {
            Self::Bonferroni
            | Self::Sidak
            | Self::HolmBonferroni
            | Self::Hochberg
            | Self::Hommel
            | Self::HolmSidak
            | Self::BenjaminiHochbergFdr
            | Self::BenjaminiYekutieliFdr
            | Self::TwoStageBkyFdr => true,
            Self::None
            | Self::TukeyHsd
            | Self::Dunnett { .. }
            | Self::Duncan
            | Self::DunnettT3
            | Self::GamesHowell
            | Self::TamhaneT2
            | Self::DunnRankSum
            | Self::LinearTrend
            | Self::NewmanKeuls
            | Self::FisherLsd
            | Self::Scheffe => false,
        }
    }

    /// Returns `true` when this procedure controls the false discovery rate (`Q`) rather than
    /// the familywise error rate (`alpha`).
    #[must_use]
    pub const fn is_fdr(self) -> bool {
        matches!(self, Self::BenjaminiHochbergFdr | Self::BenjaminiYekutieliFdr | Self::TwoStageBkyFdr)
    }
}

/// Multiple-comparisons configuration shared across ANOVA, nonparametrics, and survival curves.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MultiplicitySpec {
    /// Selected FWER, FDR, or unadjusted post-hoc comparison procedure.
    pub method: MultiplicityMethod,
    /// Target false discovery rate `Q` in `(0, 1)` for FDR methods (`BenjaminiHochbergFdr`,
    /// `BenjaminiYekutieliFdr`, `TwoStageBkyFdr`), or familywise `alpha` (synced with the analysis
    /// `ConfidenceLevel` for FWER / unadjusted procedures so stars, flags, and CIs agree).
    pub threshold: f64,
    /// When `true`, computes simultaneous confidence intervals at the configured analysis `ConfidenceLevel` where supported by `method`.
    pub report_confidence_intervals: bool,
    /// Optional zero-based reference control group index restricting comparisons to the `k - 1`
    /// treatment-versus-control family instead of all `k * (k - 1) / 2` pairs.
    ///
    /// Mutually exclusive with [`Self::selected_pairs`]. Supported for `Dunnett`, `Bonferroni`,
    /// `Sidak`, `HolmSidak`, `DunnRankSum`, `FisherLsd`, `DunnettT3`, `TamhaneT2`, and the three
    /// FDR procedures (`BenjaminiHochbergFdr`, `BenjaminiYekutieliFdr`, `TwoStageBkyFdr`). Leave
    /// `None` for all-pairwise comparisons or when `method` is already
    /// `MultiplicityMethod::Dunnett { control_column }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_column: Option<usize>,
    /// Optional explicit list of zero-based `(group_a, group_b)` pairs restricting comparisons to a
    /// planned subset of `m = pairs.len()` pairwise contrasts (Hsu 1996) instead of all
    /// `k * (k - 1) / 2` pairs.
    ///
    /// Mutually exclusive with [`Self::control_column`] and [`MultiplicityMethod::Dunnett`].
    /// Supported for `Bonferroni`, `Sidak`, `HolmSidak`, `DunnRankSum`, `FisherLsd`, `DunnettT3`,
    /// `TamhaneT2`, and the three FDR procedures (`BenjaminiHochbergFdr`, `BenjaminiYekutieliFdr`,
    /// `TwoStageBkyFdr`). Leave `None` for all-pairwise (or control-versus-all) comparisons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_pairs: Option<Vec<(usize, usize)>>,
}

impl Default for MultiplicitySpec {
    fn default() -> Self {
        Self { method: MultiplicityMethod::None, threshold: 0.05, report_confidence_intervals: true, control_column: None, selected_pairs: None }
    }
}

impl MultiplicitySpec {
    /// Return `true` when `method` supports restricting pairwise comparisons to a many-to-one
    /// control-versus-all family (`k - 1` comparisons against a designated control group).
    #[must_use]
    pub const fn supports_control_column(method: MultiplicityMethod) -> bool {
        method.is_pairwise_adjustment()
            || matches!(
                method,
                MultiplicityMethod::Dunnett { .. }
                    | MultiplicityMethod::DunnRankSum
                    | MultiplicityMethod::FisherLsd
                    | MultiplicityMethod::Scheffe
                    | MultiplicityMethod::DunnettT3
                    | MultiplicityMethod::TamhaneT2
            )
    }

    /// Return `true` when `method` supports restricting pairwise comparisons to an explicit planned
    /// subset of `m` pairs (`Self::selected_pairs`; Hsu 1996).
    #[must_use]
    pub const fn supports_selected_pairs(method: MultiplicityMethod) -> bool {
        method.is_pairwise_adjustment()
            || matches!(
                method,
                MultiplicityMethod::DunnRankSum
                    | MultiplicityMethod::FisherLsd
                    | MultiplicityMethod::Scheffe
                    | MultiplicityMethod::DunnettT3
                    | MultiplicityMethod::TamhaneT2
            )
    }

    /// Return the effective zero-based control index if `self` configures a many-to-one
    /// control-versus-all family (either via [`MultiplicityMethod::Dunnett`] or
    /// [`Self::control_column`]).
    #[must_use]
    pub const fn effective_control_column(&self) -> Option<usize> {
        match self.method {
            MultiplicityMethod::Dunnett { control_column } => Some(control_column),
            _ => self.control_column,
        }
    }

    /// Return the effective significance alpha for post-hoc decisions and star formatting:
    /// FDR procedures use [`Self::threshold`] (`Q`), while FWER and unadjusted procedures use
    /// `confidence_alpha` (`1 - confidence`) so stars, flags, and intervals stay consistent.
    #[must_use]
    pub const fn effective_significance_alpha(&self, confidence_alpha: f64) -> f64 {
        if self.method.is_fdr() { self.threshold } else { confidence_alpha }
    }

    /// Return a copy of `self` targeting `control_column` (updating the variant payload when
    /// `self.method` is [`MultiplicityMethod::Dunnett`] and setting [`Self::control_column`]
    /// otherwise).
    #[must_use]
    pub fn with_control_column(mut self, control_column: usize) -> Self {
        match &mut self.method {
            MultiplicityMethod::Dunnett { control_column: c } => {
                *c = control_column;
                self.control_column = None;
            }
            _ => {
                self.control_column = Some(control_column);
            }
        }
        self
    }

    /// Return a copy of `self` restricting comparisons to `pairs`.
    #[must_use]
    pub fn with_selected_pairs(mut self, pairs: Vec<(usize, usize)>) -> Self {
        self.selected_pairs = Some(pairs);
        self
    }
}
