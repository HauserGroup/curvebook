//! Area Under the Curve (AUC) specification types (`R17.7` / `R19.2` / `#1.7`).

/// Reference baseline policy for [`AreaUnderCurveSpec`] (`R17.7` / `R19.2`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AucBaseline {
    /// Constant horizontal reference *Y* baseline (default `0.0`).
    Fixed {
        /// Finite baseline *Y* value.
        value: f64,
    },
    /// Use each series's *Y* value at the start of its active integration window
    /// (`x_min`, linearly interpolated if between sampled knots; first finite point when `x_min` is omitted).
    FirstPoint,
}

impl Default for AucBaseline {
    fn default() -> Self {
        Self::Fixed { value: 0.0 }
    }
}

/// How replicate subcolumns on an `XY` table are handled by [`AreaUnderCurveSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum AucReplicateMode {
    /// Integrate the per-row mean curve without an AUC standard error (default when
    /// `independent_time_points == false` on legacy saved projects).
    #[default]
    #[serde(alias = "row_mean_only", alias = "row_means", alias = "row_mean")]
    RowMeanOnly,
    /// Integrate the per-row mean curve and propagate analytical Bailer (1988) standard errors
    /// assuming independent cohorts/subjects at each time point (`independent_time_points == true`).
    #[serde(alias = "independent_cohorts_bailer", alias = "independent_cohorts", alias = "bailer")]
    IndependentCohortsBailer,
    /// Integrate each replicate subcolumn independently as a longitudinal subject trajectory
    /// (Matthews et al. 1990), emitting one AUC per subject for downstream group comparisons
    /// and summarizing each dataset with `n_subjects`, mean AUC, SD, SEM, and Student-*t* CI.
    #[serde(alias = "per_subject", alias = "subject", alias = "longitudinal")]
    PerSubject,
}

/// Standalone trapezoidal Area Under the Curve (AUC) and peak-detection specification (`R17.7` / `R19.2`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AreaUnderCurveSpec {
    /// Horizontal reference baseline (default [`AucBaseline::Fixed`] at `0.0`).
    #[serde(default)]
    pub baseline: AucBaseline,
    /// Optional lower *X* integration bound (linearly interpolated when falling between sampled knots).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_min: Option<f64>,
    /// Optional upper *X* integration bound (linearly interpolated when falling between sampled knots).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_max: Option<f64>,
    /// Whether replicate time-point means come from independent cohorts/subjects (Bailer 1988).
    /// Legacy flag kept synchronized with [`Self::replicate_mode`]: when `replicate_mode` is `None`,
    /// `true` maps to [`AucReplicateMode::IndependentCohortsBailer`] and `false` to [`AucReplicateMode::RowMeanOnly`].
    #[serde(default)]
    pub independent_time_points: bool,
    /// Explicit replicate handling mode on `XY` tables (`None` resolves from
    /// [`Self::independent_time_points`] so legacy saved projects and scripts never shift silently).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicate_mode: Option<AucReplicateMode>,
    /// Minimum peak height above baseline required to retain a peak (default `0.0`).
    #[serde(default)]
    pub min_peak_height: f64,
    /// Minimum fraction of positive area in `[0.0, 1.0]` required to retain a peak (default `0.0`).
    #[serde(default)]
    pub min_area_fraction: f64,
}

impl AreaUnderCurveSpec {
    /// Resolve the effective [`AucReplicateMode`], honoring explicit [`Self::replicate_mode`]
    /// and falling back to legacy [`Self::independent_time_points`] (`SP4.3`).
    #[must_use]
    pub const fn effective_replicate_mode(&self) -> AucReplicateMode {
        if let Some(mode) = self.replicate_mode {
            return mode;
        }
        if self.independent_time_points { AucReplicateMode::IndependentCohortsBailer } else { AucReplicateMode::RowMeanOnly }
    }

    /// Update [`Self::replicate_mode`] while keeping legacy [`Self::independent_time_points`]
    /// synchronized (`true` iff [`AucReplicateMode::IndependentCohortsBailer`]).
    pub const fn set_replicate_mode(&mut self, mode: AucReplicateMode) {
        self.replicate_mode = Some(mode);
        self.independent_time_points = matches!(mode, AucReplicateMode::IndependentCohortsBailer);
    }
}

impl Default for AreaUnderCurveSpec {
    fn default() -> Self {
        Self {
            baseline: AucBaseline::default(),
            x_min: None,
            x_max: None,
            independent_time_points: false,
            replicate_mode: None,
            min_peak_height: 0.0,
            min_area_fraction: 0.0,
        }
    }
}
