//! Canonical built-in equation library organized by [`EquationCategory`]: Dose–Response,
//! Receptor Binding, Enzyme Kinetics, Exponential, Growth, Peaks, Waves, Standard Curves /
//! Polynomials, Radiobiology, and all 27 NIST StRD nonlinear regression models.
//!
//! Per D1 (AGENTS.md), every built-in equation cites the published source of its functional form:
//! full references sit in the `//!` header of each submodule ([`pharma`], [`curves`], [`nist`]) and
//! short `Author (Year)` citations on each model. General references for the nonlinear least-squares
//! models in this library:
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression: A Practical Guide to Curve Fitting*. New York: Oxford University Press.
//! - Seber, G. A. F., & Wild, C. J. (1989). *Nonlinear Regression*. New York: Wiley.
//! - Bates, D. M., & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Wilks, S. S. (1938). "The large-sample distribution of the likelihood ratio for testing composite
//!   hypotheses." *Annals of Mathematical Statistics*, 9(1), 60–62.
//! - Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. New York: Marcel Dekker.
//! - NIST Statistical Reference Datasets, Nonlinear Regression:
//!   <https://www.itl.nist.gov/div898/strd/nls/nls_main.shtml>.

use std::collections::{BTreeSet, VecDeque};

use curvebook_math::SafeClamp;

/// Implement [`ParametricModel`] metadata methods (`id`, `name`, `category`, `param_names`)
/// from compile-time literals using a lazily initialized static parameter slice.
macro_rules! impl_static_meta {
    ($id:literal, $name:literal, $cat:expr, [$($param:literal),+ $(,)?]) => {
        fn id(&self) -> &str {
            $id
        }
        fn name(&self) -> &str {
            $name
        }
        fn category(&self) -> EquationCategory {
            $cat
        }
        fn param_names(&self) -> &[String] {
            static PARAMS: std::sync::LazyLock<Vec<String>> =
                std::sync::LazyLock::new(|| crate::library::param_names_vec(&[$($param),+]));
            &PARAMS
        }
    };
}

/// Delegate [`ParametricModel`] metadata methods (`id`, `name`, `category`, `param_names`)
/// to a `self.meta: ModelMeta` field.
macro_rules! impl_meta_methods {
    () => {
        fn id(&self) -> &str {
            self.meta.id
        }
        fn name(&self) -> &str {
            self.meta.name
        }
        fn category(&self) -> EquationCategory {
            self.meta.category
        }
        fn param_names(&self) -> &[String] {
            &self.meta.params
        }
    };
}

pub mod curves;
mod formulas;
pub mod nist;
pub mod pharma;

/// Canonical DSL template and display formula metadata for a built-in equation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinEquationFormula {
    /// Executable CurveBook equation DSL body (`Y = ...` or implicit equation).
    pub dsl_body: String,
    /// Optional `[Transforms]` DSL lines for derived scalars (e.g. `EC50 = 10^LogEC50`).
    pub dsl_transforms: Option<&'static str>,
    /// Optional curated plain-text single-line display formula (falls back to `dsl_body` when `None`).
    pub display_plain: Option<&'static str>,
    /// Optional curated LaTeX display formula.
    pub display_tex: Option<&'static str>,
}

impl BuiltinEquationFormula {
    /// Return the curated plain-text display formula, or `dsl_body` when no override is set.
    #[must_use]
    pub fn plain_formula(&self) -> &str {
        self.display_plain.unwrap_or(&self.dsl_body)
    }

    /// Return `(plain, latex)` display formulas when a curated LaTeX representation is available.
    #[must_use]
    pub fn display_pair(&self) -> Option<(String, String)> {
        let tex = self.display_tex?;
        Some((self.plain_formula().to_owned(), tex.to_owned()))
    }
}

/// Look up the canonical DSL template and display formula metadata for a built-in equation ID.
#[must_use]
pub fn builtin_equation_formula(equation_id: &str) -> Option<BuiltinEquationFormula> {
    formulas::builtin_equation_formula_impl(equation_id)
}

use crate::types::{DataPoint, DerivedScalar, EquationCategory};
use curvebook_doc::{ParameterRule, RelationalConstraint};

/// Shared metadata descriptor for multi-variant [`ParametricModel`] implementations.
#[derive(Debug, Clone)]
pub(crate) struct ModelMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub category: EquationCategory,
    pub params: Vec<String>,
}

impl ModelMeta {
    pub(crate) fn new(id: &'static str, name: &'static str, category: EquationCategory, params: &[&str]) -> Self {
        Self { id, name, category, params: param_names_vec(params) }
    }
}

pub(crate) fn param_names_vec(slice: &[&str]) -> Vec<String> {
    slice.iter().map(|s| (*s).to_owned()).collect()
}

/// Trait implemented by every built-in or user-defined parametric curve model.
pub trait ParametricModel: Send + Sync {
    /// Immutable canonical identifier (e.g., `"log_agonist_vs_response_4pl"`, `"michaelis_menten"`).
    fn id(&self) -> &str;
    /// Human-readable equation title.
    fn name(&self) -> &str;
    /// Library namespace category.
    fn category(&self) -> EquationCategory;
    /// Ordered parameter names matching indices `0..param_count()`.
    fn param_names(&self) -> &[String];
    /// Number of parameters `P`.
    fn param_count(&self) -> usize {
        self.param_names().len()
    }
    /// Evaluate `f(x; theta)` for observation predictor slice `x` (`x[0]` for 1D) and dataset index.
    /// Returns `None` if `x` or `params` fall outside the mathematical domain or overflow `f64`.
    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64>;
    /// Optional analytical gradient `df/dtheta_k` written into `out` (`len == param_count()`).
    /// Returns `true` if analytical derivatives were written, or `false` to fall back to central differences.
    fn grad(&self, _x: &[f64], _params: &[f64], _dataset_index: usize, _out: &mut [f64]) -> bool {
        false
    }
    /// Deterministic data-driven initial parameter estimates from `(x, y)` observations.
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64>;
    /// Deterministic data-driven initial parameter estimates using optional numeric dataset
    /// column-title values (e.g., for custom DSL `MeanColumnTitle` / `LogMeanColumnTitle`
    /// initial-value anchors). Defaults to [`ParametricModel::initial_guess`].
    fn initial_guess_with_column_titles(&self, points: &[DataPoint], column_titles: &[f64]) -> Vec<f64> {
        let _ = column_titles;
        self.initial_guess(points)
    }
    /// Whether `eval` and `grad` interpret `dataset_index` as the raw sheet column index
    /// (e.g., `<A>`, `<B>` dataset selectors in [`crate::CompiledDslModel`]) rather than the
    /// 0-based ordinal index among selected datasets. Built-in multi-dataset models use
    /// ordinal indices (`false`) so non-column-A selections route correctly.
    fn uses_sheet_dataset_index(&self) -> bool {
        false
    }
    /// Optional default `(lower_bound, upper_bound)` per parameter.
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None); self.param_count()]
    }
    /// Optional default parameter rules (such as fixing `XCenter` to the sample mean in centered
    /// polynomials so the Jacobian stays full rank) when the caller provides no explicit rule for
    /// that parameter name.
    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        Vec::new()
    }
    /// Optional default relational inequality constraints (e.g. from custom DSL `[Constraints]`
    /// blocks such as `KFast > KSlow`).
    fn default_relational_constraints(&self) -> Vec<RelationalConstraint> {
        Vec::new()
    }
    /// Optional parameter names that MUST be bound as fixed/hooked/column-title constants by the
    /// caller before fitting (e.g. custom DSL `[Constraints]` mandatory-constant prompts).
    fn mandatory_constant_params(&self) -> &[String] {
        &[]
    }
    /// Whether parameter `param_idx` enters the model evaluation for `dataset_index` (ordinal
    /// index when `uses_sheet_dataset_index()` is `false`, or raw sheet index otherwise).
    /// Models with dataset-branching equations (such as `operational_model_agonist` `<A>` vs `<~A>`)
    /// override this so unused per-dataset local slots are omitted from the free parameter vector.
    fn param_used_in_dataset(&self, _param_idx: usize, _dataset_index: usize) -> bool {
        true
    }
    /// Derived scalar transforms (e.g., `EC50`, `t_half`, `Span`, inflection point).
    fn derived_transforms(&self, _params: &[f64]) -> Vec<DerivedScalar> {
        Vec::new()
    }
    /// Dataset-aware derived scalar transforms; defaults to [`ParametricModel::derived_transforms`].
    fn derived_transforms_for_dataset(&self, params: &[f64], _dataset_index: usize) -> Vec<DerivedScalar> {
        self.derived_transforms(params)
    }
    /// Render this model's equation in canonical TeX-subset notation using `ctx`.
    ///
    /// Built-in models override this to keep their TeX representation adjacent to their `eval`/`grad`
    /// definitions. Custom DSL models return `None` and are formatted from their parsed AST.
    fn format_tex(&self, _ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        None
    }
}

#[inline]
pub(crate) fn all_finite_params(params: &[f64], count: usize) -> bool {
    params.get(..count).is_some_and(|slice| slice.iter().all(|v| v.is_finite()))
}

#[inline]
pub(crate) fn push_finite_scalar(out: &mut Vec<DerivedScalar>, name: &str, value: f64) {
    if value.is_finite() {
        out.push(DerivedScalar::new(name.to_owned(), value, None));
    }
}

/// Shared input-checking prologue for 1D `eval`: validates a finite `x[0]` and `N` finite parameters.
#[inline]
pub(crate) fn checked_eval_1d<const N: usize>(x: &[f64], params: &[f64]) -> Option<(f64, [f64; N])> {
    let x0 = *x.first()?;
    if !x0.is_finite() {
        return None;
    }
    let slice = params.get(..N)?;
    if !slice.iter().all(|v| v.is_finite()) {
        return None;
    }
    let mut arr = [0.0; N];
    arr.copy_from_slice(slice);
    Some((x0, arr))
}

/// Shared input-checking prologue for 1D `grad`: validates a finite `x[0]`, `N` finite parameters,
/// and gradient buffer capacity `out.len() >= N`.
#[inline]
pub(crate) fn checked_grad_1d<const N: usize>(x: &[f64], params: &[f64], out: &[f64]) -> Option<(f64, [f64; N])> {
    if out.len() < N {
        return None;
    }
    checked_eval_1d::<N>(x, params)
}

/// Metadata summary for cataloging available built-in equations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquationCatalogEntry {
    /// Canonical snake_case identifier accepted by `get_builtin_model` (case-insensitive, `-` / `_` normalized).
    pub id: String,
    /// Human-readable display name shown in equation pickers and report headers.
    pub name: String,
    /// Functional equation family category (`EquationCategory`).
    pub category: EquationCategory,
    /// Ordered parameter names matching the model's parameter vector layout.
    pub param_names: Vec<String>,
}

/// Single-source-of-truth registration entry for a built-in parametric model.
pub(crate) struct BuiltinEquationSpec {
    /// Canonical snake_case identifier exposed in the catalogue.
    pub id: &'static str,
    /// Additional normalized aliases accepted by [`get_builtin_model`].
    pub aliases: &'static [&'static str],
    /// Factory constructing the model instance.
    pub build: fn() -> Box<dyn ParametricModel>,
}

impl BuiltinEquationSpec {
    #[must_use]
    pub(crate) const fn new(id: &'static str, aliases: &'static [&'static str], build: fn() -> Box<dyn ParametricModel>) -> Self {
        Self { id, aliases, build }
    }

    #[must_use]
    pub fn matches(&self, norm_id: &str) -> bool {
        self.id == norm_id || self.aliases.contains(&norm_id)
    }

    #[must_use]
    pub fn catalog_entry(&self) -> EquationCatalogEntry {
        let m = (self.build)();
        EquationCatalogEntry { id: m.id().to_owned(), name: m.name().to_owned(), category: m.category(), param_names: m.param_names().to_vec() }
    }
}

/// Resolve a normalized equation identifier against an ordered family registration slice.
pub(crate) fn resolve_from_specs(specs: &[BuiltinEquationSpec], norm_id: &str) -> Option<Box<dyn ParametricModel>> {
    specs.iter().find(|spec| spec.matches(norm_id)).map(|spec| (spec.build)())
}

/// Extract canonical IDs from an ordered family registration slice at compile time.
pub(crate) const fn spec_ids<const N: usize>(specs: &[BuiltinEquationSpec]) -> [&'static str; N] {
    let mut out = [""; N];
    let mut i = 0;
    while i < N && i < specs.len() {
        out[i] = specs[i].id;
        i += 1;
    }
    out
}

/// Directed mathematical nesting edge asserting that `simpler_id` is an exact special case of
/// `complex_id` obtained under `restriction` (Seber & Wild 1989, §2.2, §5.3; Bates & Watts 1988,
/// §3.10; Wilks 1938; Motulsky & Christopoulos 2004, Ch. 21–22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NestedEquationEdge {
    /// Canonical ID of the simpler (nested / null) built-in equation.
    pub simpler_id: &'static str,
    /// Canonical ID of the more general (superset / alternative) built-in equation.
    pub complex_id: &'static str,
    /// Exact mathematical parameter restriction yielding `simpler_id` from `complex_id`.
    pub restriction: &'static str,
}

impl NestedEquationEdge {
    const fn new(simpler_id: &'static str, complex_id: &'static str, restriction: &'static str) -> Self {
        Self { simpler_id, complex_id, restriction }
    }
}

/// Verified mathematical nesting relationship between two compared equations (`R30.10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NestingRelation {
    /// Both candidates use the same equation family (e.g., parameter sharing across datasets,
    /// fixed constant parameter, or parameter-equals-theoretical-value comparison).
    SameEquation,
    /// The first equation is strictly nested inside the second equation (`A ⊂ B`).
    FirstNestedInSecond,
    /// The second equation is strictly nested inside the first equation (`B ⊂ A`).
    SecondNestedInFirst,
}

/// Declarative DAG of mathematically verified strict nesting edges (`simpler ⊂ complex`) across
/// CurveBook's built-in equation library (`R30.10`). Transitive reachability (e.g. `straight_line ⊂
/// polynomial_2 ⊂ polynomial_3`, `3pl ⊂ 4pl ⊂ 5pl`, `one_phase_decay ⊂ two_phase_decay ⊂
/// three_phase_decay`) is derived automatically from these edges.
pub const NESTED_EQUATION_EDGES: &[NestedEquationEdge] = &[
    // --- Dose-response: Log-X Agonist ---
    NestedEquationEdge::new("horizontal_line", "log_agonist_vs_response_3pl", "Top = Bottom"),
    NestedEquationEdge::new("log_agonist_vs_response_normalized", "log_agonist_vs_response_normalized_var", "HillSlope = 1"),
    NestedEquationEdge::new("log_agonist_vs_response_normalized", "log_agonist_vs_response_3pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("log_agonist_vs_response_normalized_var", "log_agonist_vs_response_4pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("log_agonist_vs_response_3pl", "log_agonist_vs_response_4pl", "HillSlope = 1"),
    NestedEquationEdge::new("log_agonist_vs_response_4pl", "log_agonist_vs_response_5pl", "S = 1"),
    NestedEquationEdge::new("log_agonist_vs_response_4pl", "biphasic_dose_response", "Frac = 1"),
    NestedEquationEdge::new("log_agonist_vs_response_4pl", "bell_shaped_dose_response", "Plateau2 = Dip"),
    NestedEquationEdge::new("horizontal_line", "classic_sigmoidal_dose_response", "Top = Bottom"),
    NestedEquationEdge::new("classic_sigmoidal_dose_response", "classic_sigmoidal_dose_response_variable_slope", "HillSlope = 1"),
    // --- Dose-response: Linear-X Agonist ---
    NestedEquationEdge::new("horizontal_line", "agonist_vs_response_3pl", "Top = Bottom"),
    NestedEquationEdge::new("agonist_vs_response_normalized", "agonist_vs_response_normalized_var", "HillSlope = 1"),
    NestedEquationEdge::new("agonist_vs_response_normalized", "agonist_vs_response_3pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("agonist_vs_response_normalized_var", "agonist_vs_response_4pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("agonist_vs_response_3pl", "agonist_vs_response_4pl", "HillSlope = 1"),
    NestedEquationEdge::new("agonist_vs_response_4pl", "agonist_vs_response_5pl", "S = 1"),
    NestedEquationEdge::new("agonist_vs_response_4pl", "biphasic_dose_response_conc", "Frac = 1"),
    NestedEquationEdge::new("agonist_vs_response_4pl", "bell_shaped_dose_response_conc", "Plateau2 = Dip"),
    // --- Dose-response: Log-X Inhibitor ---
    NestedEquationEdge::new("horizontal_line", "log_inhibitor_vs_response_3pl", "Top = Bottom"),
    NestedEquationEdge::new("log_inhibitor_vs_response_normalized", "log_inhibitor_vs_response_normalized_var", "HillSlope = 1"),
    NestedEquationEdge::new("log_inhibitor_vs_response_normalized", "log_inhibitor_vs_response_3pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("log_inhibitor_vs_response_normalized_var", "log_inhibitor_vs_response_4pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("log_inhibitor_vs_response_3pl", "log_inhibitor_vs_response_4pl", "HillSlope = 1"),
    // --- Dose-response: Linear-X Inhibitor ---
    // Note: `inhibitor_vs_response_normalized_var` uses `100 / (1 + (IC50 / X)^HillSlope)`
    // (negative `HillSlope` for descending inhibition), so `HillSlope = -1` recovers
    // `inhibitor_vs_response_normalized`, while `inhibitor_vs_response_4pl` recovers it at
    // `Bottom = 0, Top = 100` (descending, negated HillSlope) or `Bottom = 100, Top = 0`.
    NestedEquationEdge::new("horizontal_line", "inhibitor_vs_response_3pl", "Top = Bottom"),
    NestedEquationEdge::new("inhibitor_vs_response_normalized", "inhibitor_vs_response_normalized_var", "HillSlope = -1"),
    NestedEquationEdge::new("inhibitor_vs_response_normalized", "inhibitor_vs_response_3pl", "Bottom = 0, Top = 100"),
    NestedEquationEdge::new("inhibitor_vs_response_normalized_var", "inhibitor_vs_response_4pl", "Bottom = 0, Top = 100 (or Bottom = 100, Top = 0)"),
    NestedEquationEdge::new("inhibitor_vs_response_3pl", "inhibitor_vs_response_4pl", "HillSlope = 1"),
    // --- EC50 Shift (Schild) ---
    NestedEquationEdge::new("ec50_shift_gaddum_schild_unity_log", "ec50_shift_gaddum_schild", "SchildSlope = 1"),
    NestedEquationEdge::new("ec50_shift_gaddum_schild_unity_conc", "ec50_shift_gaddum_schild_conc", "SchildSlope = 1"),
    // --- Receptor Binding ---
    NestedEquationEdge::new("one_site_specific_binding", "one_site_specific_hill", "h = 1"),
    NestedEquationEdge::new("one_site_specific_binding", "one_site_total_and_ns", "NS = 0, Background = 0"),
    NestedEquationEdge::new("one_site_specific_binding", "two_sites_specific_binding", "BmaxLo = 0"),
    NestedEquationEdge::new("one_site_total_and_ns_global", "two_site_total_and_ns_global", "BmaxLo = 0"),
    NestedEquationEdge::new("horizontal_line", "one_site_fit_ki", "Top = Bottom"),
    NestedEquationEdge::new("one_site_fit_ki", "two_sites_fit_ki", "FractionHi = 1"),
    NestedEquationEdge::new("horizontal_line", "one_site_fit_logic50", "Top = Bottom"),
    NestedEquationEdge::new("one_site_fit_logic50", "two_sites_fit_logic50", "FractionHi = 1"),
    NestedEquationEdge::new("classic_one_site_binding", "classic_two_site_binding", "Bmax2 = 0"),
    NestedEquationEdge::new("horizontal_line", "classic_one_site_competition", "Top = Bottom"),
    NestedEquationEdge::new("classic_one_site_competition", "classic_two_site_competition", "Fraction_1 = 1"),
    // --- Enzyme Kinetics ---
    NestedEquationEdge::new("michaelis_menten", "allosteric_sigmoidal_kinetics", "h = 1"),
    NestedEquationEdge::new("noncompetitive_inhibition", "mixed_model_inhibition", "Alpha = 1"),
    // --- Exponential Decay, Association & Growth ---
    NestedEquationEdge::new("horizontal_line", "one_phase_decay", "Y0 = Plateau (or K = 0)"),
    NestedEquationEdge::new("one_phase_decay", "two_phase_decay", "PercentFast = 100 (or KFast = KSlow)"),
    NestedEquationEdge::new("two_phase_decay", "three_phase_decay", "PercentSlow = 0 (or KSlow = KVerySlow)"),
    NestedEquationEdge::new("horizontal_line", "one_phase_association", "Plateau = Y0 (or K = 0)"),
    NestedEquationEdge::new("one_phase_association", "two_phase_association", "PercentFast = 100 (or KFast = KSlow)"),
    NestedEquationEdge::new("horizontal_line", "classic_one_phase_decay", "Span = 0"),
    NestedEquationEdge::new("classic_one_phase_decay", "classic_two_phase_decay", "Span2 = 0"),
    NestedEquationEdge::new("horizontal_line", "classic_one_phase_association", "Ymax = 0"),
    NestedEquationEdge::new("classic_one_phase_association", "classic_two_phase_association", "Ymax2 = 0"),
    NestedEquationEdge::new("horizontal_line", "dissociation_one_phase", "Y0 = NS"),
    NestedEquationEdge::new("horizontal_line", "exponential_plateau", "YM = Y0"),
    NestedEquationEdge::new("horizontal_line", "exponential_growth", "k = 0"),
    NestedEquationEdge::new("horizontal_line", "malthusian_growth", "k = 0"),
    NestedEquationEdge::new("horizontal_line", "logistic_growth", "k = 0"),
    NestedEquationEdge::new("horizontal_line", "boltzmann_sigmoid", "Top = Bottom"),
    NestedEquationEdge::new("horizontal_line", "gompertz_growth", "k = 0"),
    // --- Lines, Polynomials & Standard Curves ---
    NestedEquationEdge::new("horizontal_line", "straight_line", "Slope = 0"),
    NestedEquationEdge::new("line_through_origin", "straight_line", "YIntercept = 0"),
    NestedEquationEdge::new("straight_line", "polynomial_2", "B2 = 0"),
    NestedEquationEdge::new("polynomial_2", "polynomial_3", "B3 = 0"),
    NestedEquationEdge::new("polynomial_3", "polynomial_4", "B4 = 0"),
    NestedEquationEdge::new("polynomial_4", "polynomial_5", "B5 = 0"),
    NestedEquationEdge::new("polynomial_5", "polynomial_6", "B6 = 0"),
    NestedEquationEdge::new("horizontal_line", "centered_poly_1", "B1 = 0"),
    NestedEquationEdge::new("centered_poly_1", "centered_poly_2", "B2 = 0"),
    NestedEquationEdge::new("centered_poly_2", "centered_poly_3", "B3 = 0"),
    NestedEquationEdge::new("centered_poly_3", "centered_poly_4", "B4 = 0"),
    NestedEquationEdge::new("centered_poly_4", "centered_poly_5", "B5 = 0"),
    NestedEquationEdge::new("centered_poly_5", "centered_poly_6", "B6 = 0"),
    NestedEquationEdge::new("straight_line", "segmental_linear", "Slope2 = Slope1"),
    NestedEquationEdge::new("straight_line", "hinge_smooth_hyperbolic", "Slope2 = Slope1"),
    NestedEquationEdge::new("straight_line", "pade_1_1", "B1 = 0"),
    NestedEquationEdge::new("horizontal_line", "semi_log_line", "Slope = 0"),
    NestedEquationEdge::new("horizontal_line", "logarithmic_curve", "a = 0"),
    NestedEquationEdge::new("power_law", "power_series_two_term", "C = 0"),
    // --- Peaks & Waves ---
    NestedEquationEdge::new("gaussian", "gaussian_baseline", "Baseline = 0"),
    NestedEquationEdge::new("horizontal_line", "gaussian_baseline", "Amplitude = 0"),
    NestedEquationEdge::new("gaussian", "sum_of_two_gaussians", "Amp2 = 0"),
    NestedEquationEdge::new("lorentzian", "sum_of_two_lorentzians", "Amplitude2 = 0"),
    NestedEquationEdge::new("horizontal_line", "cumulative_gaussian", "Top = Bottom"),
    NestedEquationEdge::new("standard_sine_wave", "sine_wave", "Baseline = 0"),
    NestedEquationEdge::new("horizontal_line", "sine_wave", "Amplitude = 0"),
    NestedEquationEdge::new("standard_sine_wave", "damped_sine_wave", "K = 0"),
];

/// Resolve any built-in equation ID or alias (case-insensitive, `-` / `_` normalized) to its
/// canonical static identifier, or `None` for custom DSL / unknown equations.
#[must_use]
pub fn canonical_builtin_equation_id(equation_id: &str) -> Option<&'static str> {
    let norm = normalize_id(equation_id);
    pharma::PHARMA_SPECS.iter().chain(curves::CURVE_SPECS.iter()).chain(nist::NIST_SPECS.iter()).find(|spec| spec.matches(&norm)).map(|spec| spec.id)
}

fn is_strictly_nested(simpler_canon: &'static str, complex_canon: &'static str) -> bool {
    if simpler_canon == complex_canon {
        return false;
    }
    let mut visited: BTreeSet<&'static str> = BTreeSet::new();
    let mut queue: VecDeque<&'static str> = VecDeque::new();
    visited.insert(simpler_canon);
    queue.push_back(simpler_canon);
    while let Some(cur) = queue.pop_front() {
        for edge in NESTED_EQUATION_EDGES {
            if edge.simpler_id == cur {
                if edge.complex_id == complex_canon {
                    return true;
                }
                if visited.insert(edge.complex_id) {
                    queue.push_back(edge.complex_id);
                }
            }
        }
    }
    false
}

/// Determine whether two built-in equation identifiers (or aliases) have a verified mathematical
/// nesting relationship in [`NESTED_EQUATION_EDGES`] (or resolve to the same built-in equation).
///
/// Returns `None` if either identifier is unknown / custom DSL or if no verified nesting path
/// exists between the two equations.
#[must_use]
pub fn builtin_nesting_relation(equation_a: &str, equation_b: &str) -> Option<NestingRelation> {
    let canon_a = canonical_builtin_equation_id(equation_a)?;
    let canon_b = canonical_builtin_equation_id(equation_b)?;
    if canon_a == canon_b {
        return Some(NestingRelation::SameEquation);
    }
    if is_strictly_nested(canon_a, canon_b) {
        return Some(NestingRelation::FirstNestedInSecond);
    }
    if is_strictly_nested(canon_b, canon_a) {
        return Some(NestingRelation::SecondNestedInFirst);
    }
    None
}

/// List all distinct canonical built-in equation IDs that are strictly nested with `equation_id`
/// (either simpler special cases or more general supersets), excluding `equation_id` itself.
#[must_use]
pub fn nested_builtin_partners(equation_id: &str) -> Vec<&'static str> {
    let Some(canon) = canonical_builtin_equation_id(equation_id) else {
        return Vec::new();
    };
    let mut partners: BTreeSet<&'static str> = BTreeSet::new();
    let mut fwd_queue: VecDeque<&'static str> = VecDeque::from([canon]);
    while let Some(cur) = fwd_queue.pop_front() {
        for edge in NESTED_EQUATION_EDGES {
            if edge.simpler_id == cur && edge.complex_id != canon && partners.insert(edge.complex_id) {
                fwd_queue.push_back(edge.complex_id);
            }
        }
    }
    let mut rev_queue: VecDeque<&'static str> = VecDeque::from([canon]);
    while let Some(cur) = rev_queue.pop_front() {
        for edge in NESTED_EQUATION_EDGES {
            if edge.complex_id == cur && edge.simpler_id != canon && partners.insert(edge.simpler_id) {
                rev_queue.push_back(edge.simpler_id);
            }
        }
    }
    partners.into_iter().collect()
}

/// Look up any built-in equation by canonical `equation_id` (case-insensitive, `-` / `_` normalized).
#[must_use]
pub fn get_builtin_model(equation_id: &str) -> Option<Box<dyn ParametricModel>> {
    let norm = normalize_id(equation_id);
    pharma::resolve_pharma_model(&norm).or_else(|| curves::resolve_curve_model(&norm)).or_else(|| nist::resolve_nist_model(&norm))
}

/// List all built-in equations across every [`EquationCategory`].
#[must_use]
pub fn list_builtin_equations() -> Vec<EquationCatalogEntry> {
    pharma::PHARMA_SPECS.iter().chain(curves::CURVE_SPECS.iter()).chain(nist::NIST_SPECS.iter()).map(BuiltinEquationSpec::catalog_entry).collect()
}

pub(crate) fn normalize_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().replace(['-', ' '], "_")
}

#[inline]
pub(crate) fn safe_exp(arg: f64) -> Option<f64> {
    if !arg.is_finite() || arg > 700.0 {
        return None;
    }
    let v = arg.exp();
    v.is_finite().then_some(v)
}

/// Compute `1 - exp(arg)` without catastrophic cancellation near `arg = 0`, returning `None` on overflow.
#[inline]
pub(crate) fn safe_one_minus_exp(arg: f64) -> Option<f64> {
    if !arg.is_finite() || arg > 700.0 {
        return None;
    }
    if arg == 0.0 {
        return Some(0.0);
    }
    let v = -arg.exp_m1();
    v.is_finite().then_some(v)
}

/// Compute `ln(a / b)` for positive `a, b` without cancellation when `a ≈ b`
/// and without intermediate overflow/underflow when `a / b` is extreme.
#[inline]
pub(crate) fn ln_ratio(a: f64, b: f64) -> f64 {
    let r = a / b;
    if (0.5..=2.0).contains(&r) {
        ((a - b) / b).ln_1p()
    } else if r.is_finite() && r > 0.0 {
        r.ln()
    } else {
        a.ln() - b.ln()
    }
}

/// Compute `log10(1 + x)` without catastrophic cancellation for small `|x|`.
#[inline]
pub(crate) fn log10_1p(x: f64) -> f64 {
    x.ln_1p() / core::f64::consts::LN_10
}

/// Compute `z * exp(-z) - (1 - exp(-z))` without double cancellation for small `|z|`.
/// Uses the 8-term Horner series `-z^2 * (1/2 - z/3 + z^2/8 - ...)` for `|z| < 5e-2`.
#[inline]
pub(crate) fn assoc_koff_grad_factor(z: f64, e: f64, one_minus_e: f64) -> f64 {
    if z.abs() < 5e-2 {
        -(z * z)
            * (0.5 + z * (-1.0 / 3.0 + z * (0.125 + z * (-1.0 / 30.0 + z * (1.0 / 144.0 + z * (-1.0 / 840.0 + z * (1.0 / 5760.0 - z / 45_360.0)))))))
    } else {
        z * e - one_minus_e
    }
}

pub(crate) fn data_y_min_max(points: &[DataPoint]) -> (f64, f64) {
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for p in points {
        if p.y.is_finite() {
            y_min = y_min.min(p.y);
            y_max = y_max.max(p.y);
        }
    }
    if !y_min.is_finite() || !y_max.is_finite() { (0.0, 1.0) } else { (y_min, y_max) }
}

/// Return `v` when it is finite and strictly positive, otherwise `fallback`.
#[inline]
pub(crate) fn positive_or_default(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

pub(crate) fn data_x_min_max(points: &[DataPoint]) -> (f64, f64) {
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    for p in points {
        let x = p.x0();
        if x.is_finite() {
            x_min = x_min.min(x);
            x_max = x_max.max(x);
        }
    }
    if !x_min.is_finite() || !x_max.is_finite() { (0.0, 1.0) } else { (x_min, x_max) }
}

/// Estimate X at which Y crosses the midpoint `(y_min + y_max) / 2` via sorted linear scan.
pub(crate) fn estimate_x_at_ymid(points: &[DataPoint]) -> f64 {
    let mut sorted: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
    if sorted.is_empty() {
        return 0.0;
    }
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for &(_, y) in &sorted {
        y_min = y_min.min(y);
        y_max = y_max.max(y);
    }
    let y_mid = 0.5 * y_min + 0.5 * y_max;
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in sorted.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if (y0 <= y_mid && y1 >= y_mid) || (y0 >= y_mid && y1 <= y_mid) {
            let dy = y1 - y0;
            if dy.abs() > 1e-15 && dy.is_finite() {
                let frac = ((y_mid - y0) / dy).clamp_or_lo(0.0, 1.0);
                let est = x0 + frac * (x1 - x0);
                return if est.is_finite() { est } else { 0.5 * x0 + 0.5 * x1 };
            }
            return 0.5 * x0 + 0.5 * x1;
        }
    }
    0.5 * sorted[0].0 + 0.5 * sorted[sorted.len() - 1].0
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{curves, get_builtin_model, list_builtin_equations, nist, pharma};

    #[test]
    fn family_registrations_drive_catalog_and_resolver_without_drift() {
        let mut seen_tokens = BTreeSet::new();
        let all_specs = pharma::PHARMA_SPECS.iter().chain(curves::CURVE_SPECS.iter()).chain(nist::NIST_SPECS.iter());

        let mut expected_ids = Vec::new();
        for spec in all_specs {
            assert!(seen_tokens.insert(spec.id), "duplicate canonical equation id `{}`", spec.id);
            let built = (spec.build)();
            assert_eq!(built.id(), spec.id, "factory id mismatch for `{}`", spec.id);
            let resolved = get_builtin_model(spec.id).unwrap_or_else(|| panic!("canonical id `{}` failed to resolve", spec.id));
            assert_eq!(resolved.id(), spec.id);
            for &alias in spec.aliases {
                assert!(seen_tokens.insert(alias), "duplicate equation alias `{alias}`");
                let alias_model = get_builtin_model(alias).unwrap_or_else(|| panic!("alias `{alias}` failed to resolve"));
                assert_eq!(alias_model.id(), spec.id, "alias `{alias}` resolved to wrong canonical id");
            }
            expected_ids.push(spec.id);
        }

        let pharma_spec_ids: Vec<&str> = pharma::PHARMA_SPECS.iter().map(|s| s.id).collect();
        let curve_spec_ids: Vec<&str> = curves::CURVE_SPECS.iter().map(|s| s.id).collect();
        let nist_spec_ids: Vec<&str> = nist::NIST_SPECS.iter().map(|s| s.id).collect();
        assert_eq!(pharma::PHARMA_EQUATION_IDS, pharma_spec_ids.as_slice());
        assert_eq!(curves::CURVE_EQUATION_IDS, curve_spec_ids.as_slice());
        assert_eq!(nist::NIST_EQUATION_IDS, nist_spec_ids.as_slice());

        let catalog = list_builtin_equations();
        let catalog_ids: Vec<&str> = catalog.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(catalog_ids, expected_ids);
        assert_eq!(catalog.len(), 74 + 69 + 27);

        // Spot-check representative aliases across all three families (including hyphen/case normalization).
        assert_eq!(get_builtin_model("4PL").unwrap().id(), "log_agonist_vs_response_4pl");
        assert_eq!(get_builtin_model("gaddum-schild").unwrap().id(), "ec50_shift_gaddum_schild");
        assert_eq!(get_builtin_model("centered-quadratic").unwrap().id(), "centered_poly_2");
        assert_eq!(get_builtin_model("semilog_line").unwrap().id(), "semi_log_line");
        assert_eq!(get_builtin_model("misra1a").unwrap().id(), "nist_misra1a");
        assert_eq!(get_builtin_model("nist_bennett5").unwrap().id(), "nist_bennett5");
        assert!(get_builtin_model("nist_nist_misra1a").is_none());
    }

    #[test]
    fn nesting_registry_edges_are_valid_canonical_acyclic_and_monotone_in_params() {
        let mut seen = BTreeSet::new();
        for edge in super::NESTED_EQUATION_EDGES {
            assert_ne!(edge.simpler_id, edge.complex_id, "self-edge on {}", edge.simpler_id);
            assert!(seen.insert((edge.simpler_id, edge.complex_id)), "duplicate nesting edge {} -> {}", edge.simpler_id, edge.complex_id);
            assert_eq!(
                super::canonical_builtin_equation_id(edge.simpler_id),
                Some(edge.simpler_id),
                "non-canonical simpler_id `{}`",
                edge.simpler_id
            );
            assert_eq!(
                super::canonical_builtin_equation_id(edge.complex_id),
                Some(edge.complex_id),
                "non-canonical complex_id `{}`",
                edge.complex_id
            );
            assert!(!edge.restriction.trim().is_empty(), "empty restriction on {} -> {}", edge.simpler_id, edge.complex_id);
            let simpler = get_builtin_model(edge.simpler_id).unwrap();
            let complex = get_builtin_model(edge.complex_id).unwrap();
            assert!(
                simpler.param_count() < complex.param_count(),
                "nested edge {} ({} params) -> {} ({} params) must strictly increase parameter count",
                edge.simpler_id,
                simpler.param_count(),
                edge.complex_id,
                complex.param_count()
            );
            assert!(
                !super::is_strictly_nested(edge.complex_id, edge.simpler_id),
                "cycle detected involving {} <-> {}",
                edge.simpler_id,
                edge.complex_id
            );
        }
    }

    #[test]
    fn nesting_queries_accept_verified_pairs_and_reject_non_nested_pairs() {
        use super::{NestingRelation, builtin_nesting_relation, nested_builtin_partners};

        assert_eq!(builtin_nesting_relation("straight_line", "quadratic"), Some(NestingRelation::FirstNestedInSecond));
        assert_eq!(builtin_nesting_relation("polynomial_4", "straight_line"), Some(NestingRelation::SecondNestedInFirst));
        assert_eq!(builtin_nesting_relation("log_agonist_vs_response_3pl", "5pl"), Some(NestingRelation::FirstNestedInSecond));
        assert_eq!(builtin_nesting_relation("one_phase_decay", "three_phase_decay"), Some(NestingRelation::FirstNestedInSecond));
        assert_eq!(builtin_nesting_relation("one_site_fit_ki", "two_sites_fit_ki"), Some(NestingRelation::FirstNestedInSecond));
        assert_eq!(builtin_nesting_relation("one_phase_decay", "one_phase_decay"), Some(NestingRelation::SameEquation));

        for (a, b) in [
            ("straight_line", "one_phase_decay"),
            ("one_phase_decay", "straight_line"),
            ("straight_line", "log_agonist_vs_response_4pl"),
            ("michaelis_menten", "gaussian"),
            ("one_phase_decay", "michaelis_menten"),
            ("custom_user_dsl", "one_phase_decay"),
            ("custom_user_dsl", "custom_user_dsl"),
        ] {
            assert_eq!(builtin_nesting_relation(a, b), None, "expected non-nested for ({a}, {b})");
        }

        let decay_partners = nested_builtin_partners("one_phase_decay");
        assert!(decay_partners.contains(&"two_phase_decay"));
        assert!(decay_partners.contains(&"three_phase_decay"));
        assert!(decay_partners.contains(&"horizontal_line"));
        assert!(!decay_partners.contains(&"straight_line"));
    }

    #[test]
    fn nesting_registry_restrictions_reference_valid_complex_parameters() {
        for edge in super::NESTED_EQUATION_EDGES {
            let complex = get_builtin_model(edge.complex_id).unwrap();
            let params = complex.param_names();
            for token in edge.restriction.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                if token.is_empty() || token == "or" || token.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                assert!(
                    params.iter().any(|p| p == token),
                    "nesting edge {} -> {} restriction `{}` cites nonexistent parameter `{token}` (valid: {:?})",
                    edge.simpler_id,
                    edge.complex_id,
                    edge.restriction,
                    params,
                );
            }
        }
        let classic_comp = super::NESTED_EQUATION_EDGES
            .iter()
            .find(|e| e.simpler_id == "classic_one_site_competition" && e.complex_id == "classic_two_site_competition")
            .unwrap();
        assert_eq!(classic_comp.restriction, "Fraction_1 = 1");
        let two_lor = super::NESTED_EQUATION_EDGES.iter().find(|e| e.simpler_id == "lorentzian" && e.complex_id == "sum_of_two_lorentzians").unwrap();
        assert_eq!(two_lor.restriction, "Amplitude2 = 0");
    }

    #[test]
    fn cancellation_free_helpers_preserve_precision_at_extremes() {
        // 1 - exp(-1e-16) == 1e-16 to 15+ digits (naive `1.0 - exp(-z)` loses ~50 bits).
        let om = super::safe_one_minus_exp(-1e-16).unwrap();
        assert!((om - 1e-16).abs() <= 1e-28, "safe_one_minus_exp(-1e-16) = {om:e}");
        assert_eq!(super::safe_one_minus_exp(0.0), Some(0.0));
        assert_eq!(super::safe_one_minus_exp(701.0), None);

        // ln((1 + 1e-14) * 1e-9 / 1e-9) == 1e-14 (naive `a.ln() - b.ln()` loses ~49 bits).
        let c50 = 1e-9_f64;
        let c = c50 * (1.0 + 1e-14);
        let expected_ln = ((c - c50) / c50) - 0.5 * ((c - c50) / c50).powi(2);
        let lr = super::ln_ratio(c, c50);
        assert!((lr - expected_ln).abs() <= 1e-26, "ln_ratio({c:e}, {c50:e}) = {lr:e} vs {expected_ln:e}");
        // Extreme exponents without intermediate overflow/underflow.
        assert!((super::ln_ratio(1e300, 1e-300) - (600.0 * core::f64::consts::LN_10)).abs() <= 1e-11);
        assert!((super::ln_ratio(1e-300, 1e300) + (600.0 * core::f64::consts::LN_10)).abs() <= 1e-11);

        // log10(1 + 1e-16) == 1e-16 / ln(10) (naive `(1 + x).log10()` collapses to 0.0).
        let l10 = super::log10_1p(1e-16);
        let exp_l10 = 1e-16 / core::f64::consts::LN_10;
        assert!((l10 - exp_l10).abs() <= 1e-28, "log10_1p(1e-16) = {l10:e} vs {exp_l10:e}");
    }

    #[test]
    fn extreme_regime_model_eval_and_grad_avoid_cancellation() {
        // 1. AssociationOneConc::grad dY/dKoff at small kobs*t (double cancellation: previously ~830x off).
        let assoc1 = get_builtin_model("association_kinetics_one_conc").unwrap();
        let params = [1e7, 100.0, 0.01, 1.0]; // u = 0.01, koff = 0.01, kobs = 0.02, z = 2e-10
        let mut grad = [0.0_f64; 4];
        assert!(assoc1.grad(&[1e-8], &params, 0, &mut grad));
        // Exact Taylor: dY/dkoff = bmax * u / kobs^2 * (-z^2/2 + z^3/3 - ...) = -5e-17 * (1 - 4e-10/3).
        let expected_dkoff = -5e-17_f64;
        assert!(
            (grad[2] - expected_dkoff).abs() <= 1e-9 * expected_dkoff.abs(),
            "AssociationOneConc dY/dkoff = {:e}, expected {:e}",
            grad[2],
            expected_dkoff
        );
        let y_tiny = assoc1.eval(&[1e-14], &params, 0).unwrap();
        assert!((y_tiny - 1e-14).abs() <= 1e-24, "AssociationOneConc eval(1e-14) = {y_tiny:e}");

        // 2. OnePhaseAssociation / OnePhaseDecay / ExponentialPlateau / NistMisra1a at small k*t.
        let one_assoc = get_builtin_model("one_phase_association").unwrap();
        let y_oa = one_assoc.eval(&[1e-14], &[0.0, 100.0, 1.0], 0).unwrap();
        assert!((y_oa - 1e-12).abs() <= 1e-22, "OnePhaseAssociation eval(1e-14) = {y_oa:e}");
        let mut g_oa = [0.0_f64; 3];
        assert!(one_assoc.grad(&[1e-14], &[0.0, 100.0, 1.0], 0, &mut g_oa));
        assert!((g_oa[1] - 1e-14).abs() <= 1e-24, "OnePhaseAssociation grad[1](1e-14) = {:e}", g_oa[1]);

        let misra = get_builtin_model("nist_misra1a").unwrap();
        let y_m = misra.eval(&[1e-14], &[250.0, 1.0], 0).unwrap();
        assert!((y_m - 2.5e-12).abs() <= 1e-22, "Misra1a eval(1e-14) = {y_m:e}");

        // 3. TwoPhaseAssociation::grad dY/dPercentFast when k_fast ≈ k_slow.
        let two_assoc = get_builtin_model("two_phase_association").unwrap();
        let mut g_ta = [0.0_f64; 5];
        let k_fast = 1.0 + 1e-12_f64;
        let dk = k_fast - 1.0; // exact in f64 by Sterbenz's lemma
        assert!(two_assoc.grad(&[1.0], &[0.0, 100.0, 50.0, k_fast, 1.0], 0, &mut g_ta));
        let expected_dpct = 100.0 * 0.01 * (-1.0_f64).exp() * dk;
        assert!(
            (g_ta[2] - expected_dpct).abs() <= 1e-11 * expected_dpct.abs(),
            "TwoPhaseAssociation grad[2] = {:e}, expected {:e}",
            g_ta[2],
            expected_dpct
        );

        // 4. LinearDoseResponse::grad dY/dHillSlope near c == EC50.
        let lin_dr = get_builtin_model("agonist_vs_response_normalized_var").unwrap();
        let c50 = 1e-9_f64;
        let c = c50 * (1.0 + 1e-13);
        let mut g_dr = [0.0_f64; 2];
        assert!(lin_dr.grad(&[c], &[c50, 1.0], 0, &mut g_dr));
        // At c = c50*(1+delta), sig = 0.5, dsig = 0.25, dY/dh = 100 * 0.25 * ln(c/c50) = 25 * delta.
        let expected_dh = 25.0 * ((c - c50) / c50);
        assert!((g_dr[1] - expected_dh).abs() <= 1e-9 * expected_dh.abs(), "LinearDoseResponse grad[1] = {:e}, expected {:e}", g_dr[1], expected_dh);

        // 5. TwoSiteKi derived LogIC50 retains tiny Cheng-Prusoff shift.
        let ki2 = get_builtin_model("two_sites_fit_ki").unwrap();
        let derived = ki2.derived_transforms(&[100.0, 0.0, 0.5, 0.0, 0.0, 1e-15, 1.0, 1.0]);
        let log_ic50_hi = derived.iter().find(|d| d.name == "LogIC50Hi").unwrap().value;
        let expected_shift = 1e-15 / core::f64::consts::LN_10;
        assert!((log_ic50_hi - expected_shift).abs() <= 1e-26, "TwoSiteKi LogIC50Hi = {log_ic50_hi:e}, expected {expected_shift:e}");

        // 6. MotulskyMahanKinetics::eval when koff2 dominates (previously wiped out `1 - koff2/kf` to 0).
        let mm = get_builtin_model("motulsky_mahan_kinetics").unwrap();
        let mm_params = [100.0, 100.0, 1e-5, 100.0, 1e4, 1e-12, 1e-15];
        let y_mm = mm.eval(&[1e-4], &mm_params, 0).unwrap();
        // Verify positive and accurate against exact analytical value (~1.00000000000001e-12).
        assert!(y_mm > 0.0 && (y_mm - 1e-12).abs() <= 1e-17, "MotulskyMahan eval = {y_mm:e}");
    }
}
