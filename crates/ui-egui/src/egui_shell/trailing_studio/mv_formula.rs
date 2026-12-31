//! Multiple-Variables (MV) variable & formula studio surface.

use std::collections::BTreeSet;

use curvebook_doc::{DataSheet, LevelOrderKind, MultipleVariablesTable, VariableColumn, VariableRole, VariableSource};
use curvebook_transform::{DependencyTarget, extract_dependencies, parse_formula, validate_no_formula_cycle};
use egui::{Stroke, Vec2};
use serde_json::json;

use crate::egui_shell::column_profile::{StudioCaches, render_column_profile_card};
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, OKABE_ITO_SERIES_PALETTE, PendingUiIntents, ShellRenderCtx, widgets};
use crate::i18n::tr;

use super::helpers::{
    SCROLL_BAR_RESERVE_PT, SECTION_BTN_H, StudioButtonSpec, StudioChipOption, StudioChipSpec, StudioCtx, StudioSegmentedOption,
    effective_disabled_reason, studio_action_grid, studio_chip, studio_full_button, studio_segmented_patch_row, studio_subheader_with_tooltip,
};
use super::{MvFormulaStudioState, MvOperandHighlight, TrailingStudioContext, TrailingStudioEguiState};

/// Cache key for memoized MV formula operand highlights, syntax validation, and cycle checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MvFormulaEvalCacheKey {
    pub sheet_id: curvebook_doc::SheetId,
    pub mutation_seq: u64,
    pub active_col: usize,
    pub creating_new_col: bool,
    pub formula: String,
    pub locale: String,
}

/// Memoized MV formula evaluation bundle stored on [`MvFormulaStudioState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MvFormulaEvalCache {
    pub key: MvFormulaEvalCacheKey,
    pub operand_highlights: Vec<MvOperandHighlight>,
    pub syntax_status: Result<String, String>,
    pub formula_status: Result<String, String>,
}

struct MvFormulaEvalCtx<'a> {
    ds: &'a DataSheet,
    mv: &'a MultipleVariablesTable,
    mutation_seq: u64,
    active_col: usize,
    creating_new_col: bool,
    locale: &'a str,
}

fn ensure_mv_formula_eval(mv_state: &mut MvFormulaStudioState, eval_ctx: &MvFormulaEvalCtx<'_>, formula: &str) {
    let hit = mv_state.eval_cache.as_ref().is_some_and(|c| {
        c.key.sheet_id == eval_ctx.ds.id
            && c.key.mutation_seq == eval_ctx.mutation_seq
            && c.key.active_col == eval_ctx.active_col
            && c.key.creating_new_col == eval_ctx.creating_new_col
            && c.key.formula == formula
            && c.key.locale == eval_ctx.locale
    });
    if hit {
        if let Some(cached) = mv_state.eval_cache.as_ref()
            && mv_state.operand_highlights != cached.operand_highlights
        {
            mv_state.operand_highlights.clone_from(&cached.operand_highlights);
        }
        return;
    }
    let operand_highlights = resolve_formula_operand_highlights(&eval_ctx.mv.variables, formula);
    let valid_msg = || {
        format!(
            "{} · {}: {}",
            tr(eval_ctx.locale, "inspector.mv.formula_valid"),
            tr(eval_ctx.locale, "inspector.mv.operand_highlights"),
            operand_highlights.len()
        )
    };
    let syntax_status = if formula.trim().is_empty() {
        Ok(tr(eval_ctx.locale, "inspector.mv.formula_empty_hint").to_owned())
    } else {
        parse_formula(formula).map(|_| valid_msg()).map_err(|e| e.to_string())
    };
    let formula_status = if formula.trim().is_empty() || eval_ctx.creating_new_col {
        syntax_status.clone()
    } else {
        validate_no_formula_cycle(eval_ctx.mv, eval_ctx.active_col, formula).map(|()| valid_msg()).map_err(|e| e.to_string())
    };
    mv_state.operand_highlights.clone_from(&operand_highlights);
    mv_state.eval_cache = Some(MvFormulaEvalCache {
        key: MvFormulaEvalCacheKey {
            sheet_id: eval_ctx.ds.id.clone(),
            mutation_seq: eval_ctx.mutation_seq,
            active_col: eval_ctx.active_col,
            creating_new_col: eval_ctx.creating_new_col,
            formula: formula.to_owned(),
            locale: eval_ctx.locale.to_owned(),
        },
        operand_highlights,
        syntax_status,
        formula_status,
    });
}

/// Extract colored column operand highlights from an MV formula expression in deterministic palette order.
#[must_use]
pub fn resolve_formula_operand_highlights(vars: &[VariableColumn], formula: &str) -> Vec<MvOperandHighlight> {
    let Ok(expr) = parse_formula(formula) else {
        return Vec::new();
    };
    let deps = extract_dependencies(&expr);
    let mut seen_cols = BTreeSet::new();
    let mut out = Vec::new();

    for dep in deps {
        let resolved_idx = match dep {
            DependencyTarget::ColumnIndex(idx) if idx < vars.len() => Some(idx),
            DependencyTarget::ColumnName(ref name) => {
                let needle = name.trim();
                vars.iter().position(|v| v.title.trim().eq_ignore_ascii_case(needle))
            }
            DependencyTarget::InfoConstant(_) | DependencyTarget::ColumnIndex(_) => None,
        };
        if let Some(idx) = resolved_idx
            && seen_cols.insert(idx)
        {
            let swatch = OKABE_ITO_SERIES_PALETTE[idx % OKABE_ITO_SERIES_PALETTE.len()];
            let [r, g, b, _] = swatch.to_array();
            out.push(MvOperandHighlight {
                variable_index: idx,
                variable_title: vars[idx].title.clone(),
                color_rgb: [r, g, b],
                color_hex: format!("#{r:02X}{g:02X}{b:02X}"),
            });
        }
    }
    out
}

struct FormulaFnEntry {
    name: &'static str,
    signature: &'static str,
    insert: &'static str,
    summary: &'static str,
}

const STUDIO_FORMULA_FUNCS: &[FormulaFnEntry] = &[
    FormulaFnEntry { name: "ln", signature: "ln(x)", insert: "ln(", summary: "Natural logarithm base e" },
    FormulaFnEntry { name: "log10", signature: "log10(x)", insert: "log10(", summary: "Common base-10 logarithm" },
    FormulaFnEntry { name: "exp", signature: "exp(x)", insert: "exp(", summary: "Exponential e^x" },
    FormulaFnEntry { name: "sqrt", signature: "sqrt(x)", insert: "sqrt(", summary: "Square root of x >= 0" },
    FormulaFnEntry { name: "abs", signature: "abs(x)", insert: "abs(", summary: "Absolute magnitude |x|" },
    FormulaFnEntry { name: "mean", signature: "mean(var)", insert: "mean(", summary: "Column arithmetic mean" },
    FormulaFnEntry { name: "sd", signature: "sd(var)", insert: "sd(", summary: "Sample standard deviation" },
    FormulaFnEntry { name: "sem", signature: "sem(var)", insert: "sem(", summary: "Standard error of the mean" },
    FormulaFnEntry { name: "median", signature: "median(var)", insert: "median(", summary: "Sample median (50th pct)" },
    FormulaFnEntry { name: "iqr", signature: "iqr(var)", insert: "iqr(", summary: "Interquartile range Q3 - Q1" },
    FormulaFnEntry { name: "if", signature: "if(cond, t, f)", insert: "if(", summary: "Conditional branch per row" },
    FormulaFnEntry { name: "coalesce", signature: "coalesce(a, b)", insert: "coalesce(", summary: "First non-missing value" },
    FormulaFnEntry { name: "info", signature: "info(\"Key\")", insert: "info(\"", summary: "Linked InfoSheet constant" },
    FormulaFnEntry { name: "countif", signature: "countif(cond)", insert: "countif(", summary: "Conditional row count" },
    FormulaFnEntry { name: "sumif", signature: "sumif(var, cond)", insert: "sumif(", summary: "Conditional column sum" },
    FormulaFnEntry { name: "meanif", signature: "meanif(var, cond)", insert: "meanif(", summary: "Conditional column mean" },
    FormulaFnEntry { name: "count", signature: "count(var)", insert: "count(", summary: "Active numeric cell count" },
    FormulaFnEntry { name: "counta", signature: "counta(var)", insert: "counta(", summary: "Active non-empty numeric or text count" },
    FormulaFnEntry { name: "sum", signature: "sum(var)", insert: "sum(", summary: "Column or row-wise sum" },
    FormulaFnEntry { name: "min", signature: "min(var)", insert: "min(", summary: "Column or row-wise minimum" },
    FormulaFnEntry { name: "max", signature: "max(var)", insert: "max(", summary: "Column or row-wise maximum" },
    FormulaFnEntry { name: "var", signature: "var(var)", insert: "var(", summary: "Sample variance" },
    FormulaFnEntry { name: "geo_mean", signature: "geo_mean(var)", insert: "geo_mean(", summary: "Column geometric mean (x > 0)" },
    FormulaFnEntry { name: "percentile", signature: "percentile(var, p)", insert: "percentile(", summary: "Column p-th percentile (0 to 100)" },
    FormulaFnEntry { name: "countaif", signature: "countaif(var, cond)", insert: "countaif(", summary: "Conditional non-empty cell count" },
    FormulaFnEntry { name: "minif", signature: "minif(var, cond)", insert: "minif(", summary: "Conditional column minimum" },
    FormulaFnEntry { name: "maxif", signature: "maxif(var, cond)", insert: "maxif(", summary: "Conditional column maximum" },
    FormulaFnEntry { name: "sdif", signature: "sdif(var, cond)", insert: "sdif(", summary: "Conditional sample standard deviation" },
    FormulaFnEntry { name: "semif", signature: "semif(var, cond)", insert: "semif(", summary: "Conditional standard error of the mean" },
    FormulaFnEntry { name: "log", signature: "log(x[, base])", insert: "log(", summary: "Base-10 or arbitrary-base logarithm" },
    FormulaFnEntry { name: "log2", signature: "log2(x)", insert: "log2(", summary: "Base-2 logarithm" },
    FormulaFnEntry { name: "exp10", signature: "exp10(x)", insert: "exp10(", summary: "Base-10 antilogarithm 10^x" },
    FormulaFnEntry { name: "pow", signature: "pow(x, y)", insert: "pow(", summary: "Raise x to the power y" },
    FormulaFnEntry { name: "mod", signature: "mod(x, y)", insert: "mod(", summary: "Remainder of x divided by y" },
    FormulaFnEntry { name: "fact", signature: "fact(n)", insert: "fact(", summary: "Integer factorial n! (0 <= n <= 170)" },
    FormulaFnEntry { name: "perc", signature: "perc(x)", insert: "perc(", summary: "Convert percentage x to fraction x / 100" },
    FormulaFnEntry { name: "pi", signature: "pi([n])", insert: "pi(", summary: "Circle constant pi (or n * pi)" },
    FormulaFnEntry { name: "null", signature: "null", insert: "null", summary: "Missing or empty cell value literal" },
    FormulaFnEntry { name: "rad", signature: "rad(deg)", insert: "rad(", summary: "Convert degrees to radians" },
    FormulaFnEntry { name: "deg", signature: "deg(rad)", insert: "deg(", summary: "Convert radians to degrees" },
    FormulaFnEntry { name: "asinh", signature: "asinh(x)", insert: "asinh(", summary: "Inverse hyperbolic sine" },
    FormulaFnEntry { name: "acosh", signature: "acosh(x)", insert: "acosh(", summary: "Inverse hyperbolic cosine (x >= 1)" },
    FormulaFnEntry { name: "atanh", signature: "atanh(x)", insert: "atanh(", summary: "Inverse hyperbolic tangent (|x| < 1)" },
    FormulaFnEntry { name: "floor", signature: "floor(x)", insert: "floor(", summary: "Largest integer <= x" },
    FormulaFnEntry { name: "ceil", signature: "ceil(x)", insert: "ceil(", summary: "Smallest integer >= x" },
    FormulaFnEntry { name: "round", signature: "round(x[, digits])", insert: "round(", summary: "Round x to nearest integer or digits" },
    FormulaFnEntry { name: "trunc", signature: "trunc(x)", insert: "trunc(", summary: "Truncate fractional part toward zero" },
    FormulaFnEntry { name: "clamp", signature: "clamp(x, lo, hi)", insert: "clamp(", summary: "Constrain x to interval [lo, hi]" },
    FormulaFnEntry { name: "sign", signature: "sign(x)", insert: "sign(", summary: "Sign of x (-1, 0, or 1)" },
    FormulaFnEntry { name: "gauss", signature: "gauss(mean, sd[, seed])", insert: "gauss(", summary: "Seeded Gaussian random draw" },
    FormulaFnEntry { name: "rnd", signature: "rnd(lo, hi[, seed])", insert: "rnd(", summary: "Seeded uniform random draw in [lo, hi)" },
    FormulaFnEntry { name: "concatenate", signature: "concatenate(a, b)", insert: "concatenate(", summary: "Join text and numbers into a string" },
    FormulaFnEntry { name: "gamma", signature: "gamma(x)", insert: "gamma(", summary: "Euler gamma function Gamma(x)" },
    FormulaFnEntry { name: "gammaln", signature: "gammaln(x)", insert: "gammaln(", summary: "Natural logarithm of |Gamma(x)|" },
    FormulaFnEntry { name: "igamma", signature: "igamma(a, x)", insert: "igamma(", summary: "Regularized lower incomplete gamma P(a, x)" },
    FormulaFnEntry { name: "igammac", signature: "igammac(a, x)", insert: "igammac(", summary: "Regularized upper incomplete gamma Q(a, x)" },
    FormulaFnEntry { name: "psi", signature: "psi(x)", insert: "psi(", summary: "Digamma function d/dx ln Gamma(x)" },
    FormulaFnEntry { name: "beta", signature: "beta(a, b)", insert: "beta(", summary: "Euler beta function B(a, b)" },
    FormulaFnEntry { name: "ibeta", signature: "ibeta(a, b, x)", insert: "ibeta(", summary: "Regularized incomplete beta I_x(a, b)" },
    FormulaFnEntry { name: "besselj", signature: "besselj(n, x)", insert: "besselj(", summary: "Bessel function of the first kind J_n(x)" },
    FormulaFnEntry { name: "bessely", signature: "bessely(n, x)", insert: "bessely(", summary: "Bessel function of the second kind Y_n(x)" },
    FormulaFnEntry { name: "besseli", signature: "besseli(n, x)", insert: "besseli(", summary: "Modified Bessel function of the first kind I_n(x)" },
    FormulaFnEntry { name: "besselk", signature: "besselk(n, x)", insert: "besselk(", summary: "Modified Bessel function of the second kind K_n(x)" },
    FormulaFnEntry {
        name: "hypgeometricm",
        signature: "hypgeometricm(a, b, z)",
        insert: "hypgeometricm(",
        summary: "Confluent hypergeometric function M(a, b, z)",
    },
    FormulaFnEntry {
        name: "hypgeometricu",
        signature: "hypgeometricu(a, b, z)",
        insert: "hypgeometricu(",
        summary: "Confluent hypergeometric function U(a, b, z)",
    },
    FormulaFnEntry {
        name: "hypgeometricf",
        signature: "hypgeometricf(a, b, c, x)",
        insert: "hypgeometricf(",
        summary: "Gauss hypergeometric function 2F1(a, b; c; x)",
    },
];

/// Return the canonical formula signature shown by the trailing Formula Studio (`#14`).
#[must_use]
pub fn studio_formula_signature(name: &str) -> Option<&'static str> {
    STUDIO_FORMULA_FUNCS.iter().find(|entry| entry.name == name).map(|entry| entry.signature)
}

pub(in crate::egui_shell) fn unique_new_calc_title(mv: &MultipleVariablesTable, draft: &str) -> String {
    let base = draft.trim();
    let candidate = if base.is_empty() {
        format!("Calc {}", mv.variables.len() + 1)
    } else {
        curvebook_doc::truncate_utf8_to_bytes(base, curvebook_doc::MAX_TITLE_BYTES).to_owned()
    };
    if mv.find_variable(&candidate).is_none() {
        return candidate;
    }
    for n in 2..10_000 {
        let suffix = format!(" ({n})");
        let max_base = curvebook_doc::MAX_TITLE_BYTES.saturating_sub(suffix.len());
        let prefix = curvebook_doc::truncate_utf8_to_bytes(&candidate, max_base);
        let numbered = format!("{prefix}{suffix}");
        if mv.find_variable(&numbered).is_none() {
            return numbered;
        }
    }
    format!("Calc {}", mv.variables.len() + 1)
}

fn role_label(locale: &str, role: VariableRole) -> &'static str {
    match role {
        VariableRole::Continuous => tr(locale, "inspector.mv.continuous"),
        VariableRole::Categorical => tr(locale, "inspector.mv.categorical"),
        VariableRole::Label => tr(locale, "inspector.label"),
        VariableRole::Calculated => tr(locale, "inspector.mv.role_calculated"),
    }
}

fn render_mv_variable_selector(
    ui: &mut egui::Ui,
    ds: &DataSheet,
    mv: &MultipleVariablesTable,
    active_col: usize,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let tokens = ctx_in.tokens;
    let editable = ctx_in.enabled && !ds.frozen;
    let frozen_reason = ds.frozen.then_some(tr(tokens.locale, "studio.disabled.sheet_frozen_ro"));
    let col_count = mv.variables.len();
    let creating_new_col = active_col == col_count;
    studio_subheader_with_tooltip(ui, tokens, tr(tokens.locale, "mv.panel.var_name"), tr(tokens.locale, "tooltip.studio.mv.select_var"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
        let max_w = (ui.available_width() * 0.48).max(60.0);
        for (idx, var) in mv.variables.iter().enumerate() {
            let hl = state.mv.operand_highlights.iter().find(|h| h.variable_index == idx).map(MvOperandHighlight::color32);
            let wid = format!("inspector.mv.col.{idx}");
            let r = studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec::new(&wid, &var.title, "", max_w, ctx_in.enabled)
                    .with_selected(idx == active_col)
                    .with_pick_one(true)
                    .with_operand_highlight(hl),
            );
            if r {
                state.mv.selected_col = idx;
                state.mv.synced_sheet = Some(ds.id.clone());
                state.mv.synced_col = Some(idx);
                state.mv.synced_source = Some(var.source.clone());
                state.mv.draft_dirty = false;
                state.mv.title_draft = var.title.clone();
                state.mv.formula_draft = match &var.source {
                    VariableSource::Calculated { formula } => formula.clone(),
                    VariableSource::Entered => String::new(),
                };
                state.mv.recode_from.clear();
                state.mv.recode_to.clear();
            }
        }
        let new_col_lbl = format!("+ {}", tr(tokens.locale, "toolbar.new"));
        let new_col_border =
            if creating_new_col { crate::egui_shell::ui_kit::ButtonBorder::None } else { crate::egui_shell::ui_kit::ButtonBorder::QuietHairline };
        let new_col_clicked = studio_chip(
            ui,
            tokens,
            meta,
            &StudioChipSpec::new("inspector.mv.new_calc_col", &new_col_lbl, tr(tokens.locale, "studio.tip.mv_new_calc"), 92.0, editable)
                .with_selected(creating_new_col)
                .with_border(new_col_border)
                .with_disabled_reason(frozen_reason),
        );
        if new_col_clicked {
            if creating_new_col {
                state.mv.saved_new_calc_draft = Some((state.mv.title_draft.clone(), state.mv.formula_draft.clone()));
                let fallback_col = state.mv.prev_selected_col.min(col_count.saturating_sub(1));
                state.mv.selected_col = fallback_col;
                state.mv.synced_sheet = Some(ds.id.clone());
                state.mv.synced_col = Some(fallback_col);
                if let Some(var) = mv.variables.get(fallback_col) {
                    state.mv.synced_source = Some(var.source.clone());
                    state.mv.title_draft = var.title.clone();
                    state.mv.formula_draft = match &var.source {
                        VariableSource::Calculated { formula } => formula.clone(),
                        VariableSource::Entered => String::new(),
                    };
                } else {
                    state.mv.synced_source = None;
                    state.mv.title_draft.clear();
                    state.mv.formula_draft.clear();
                }
                state.mv.draft_dirty = false;
            } else {
                state.mv.prev_selected_col = active_col;
                state.mv.selected_col = col_count;
                state.mv.synced_sheet = Some(ds.id.clone());
                state.mv.synced_col = Some(col_count);
                state.mv.synced_source = None;
                if let Some((saved_title, saved_formula)) = state.mv.saved_new_calc_draft.clone() {
                    state.mv.title_draft = if saved_title.trim().is_empty() { unique_new_calc_title(mv, "") } else { saved_title };
                    state.mv.formula_draft = saved_formula;
                    state.mv.draft_dirty = !state.mv.formula_draft.is_empty();
                } else {
                    state.mv.draft_dirty = false;
                    state.mv.title_draft = unique_new_calc_title(mv, "");
                    state.mv.formula_draft.clear();
                }
                state.mv.sub_tab = 0;
            }
        }
    });
}

/// Keep the selection, and with it the draft, on the same variable when columns were added or removed.
///
/// "New column" is stored as the number after the last column, so it moves with the column count.
pub(super) fn follow_moved_columns(ds: &DataSheet, mv: &MultipleVariablesTable, state: &mut MvFormulaStudioState) {
    let same_titles = state.synced_titles.iter().eq(mv.variables.iter().map(|v| &v.title));
    if state.synced_sheet.as_ref() == Some(&ds.id) && same_titles {
        return;
    }
    let titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
    let before = std::mem::replace(&mut state.synced_titles, titles);
    let added = state.added_title.take();
    if state.synced_sheet.as_ref() != Some(&ds.id) || before.is_empty() {
        return;
    }
    let unique_moved_pos = |column: usize| -> Option<usize> {
        let title = before.get(column)?;
        if title.trim().is_empty() || before.iter().filter(|t| *t == title).count() != 1 {
            return None;
        }
        let mut matches = state.synced_titles.iter().enumerate().filter_map(|(i, t)| (t == title).then_some(i));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    };
    if before.len() == mv.variables.len() {
        if let (Some(old_title), Some(new_title)) = (before.get(state.selected_col), state.synced_titles.get(state.selected_col))
            && old_title != new_title
        {
            if let Some(first) = unique_moved_pos(state.selected_col) {
                state.selected_col = first;
                state.synced_col = state.synced_col.map(|_| first);
            } else if state.title_draft == *old_title {
                state.title_draft = new_title.clone();
            }
            state.eval_cache = None;
        }
        return;
    }
    let previous = unique_moved_pos(state.prev_selected_col);
    let selected = if state.selected_col == before.len() {
        // The applied column takes over the selection; otherwise the draft is still for a new one.
        let last = state.synced_titles.len().saturating_sub(1);
        let is_added = added.is_some() && state.synced_titles.last() == added.as_ref();
        Some(if is_added { last } else { state.synced_titles.len() })
    } else {
        unique_moved_pos(state.selected_col)
    };
    if let Some(column) = previous {
        state.prev_selected_col = column;
    }
    match selected {
        Some(column) => {
            state.selected_col = column;
            state.synced_col = state.synced_col.map(|_| column);
        }
        // The variable is gone or ambiguous by title, and its draft must not land on another one.
        None => {
            state.synced_col = None;
            state.draft_dirty = false;
            state.formula_draft.clear();
            state.eval_cache = None;
        }
    }
}

pub(super) fn sync_mv_formula_drafts(ds: &DataSheet, mv: &MultipleVariablesTable, active_col: usize, state: &mut TrailingStudioEguiState) {
    let col_count = mv.variables.len();
    let current_source = mv.variables.get(active_col).map(|v| &v.source);
    let sheet_or_col_changed = state.mv.synced_sheet.as_ref() != Some(&ds.id) || state.mv.synced_col != Some(active_col);
    let source_changed = match (state.mv.synced_source.as_ref(), current_source) {
        (Some(prev), Some(curr)) => prev != curr,
        (None, Some(VariableSource::Calculated { .. })) | (Some(_), None) => true,
        (None, Some(VariableSource::Entered)) | (None, None) => false,
    };
    if sheet_or_col_changed || (source_changed && !state.mv.draft_dirty) {
        if sheet_or_col_changed {
            state.mv.recode_from.clear();
            state.mv.recode_to.clear();
        }
        state.mv.synced_sheet = Some(ds.id.clone());
        state.mv.synced_col = Some(active_col);
        state.mv.synced_source = current_source.cloned();
        state.mv.draft_dirty = false;
        if let Some(var) = mv.variables.get(active_col) {
            if sheet_or_col_changed || matches!(var.source, VariableSource::Calculated { .. }) {
                state.mv.title_draft = var.title.clone();
            }
            state.mv.formula_draft = match &var.source {
                VariableSource::Calculated { formula } => formula.clone(),
                VariableSource::Entered => String::new(),
            };
        } else {
            state.mv.title_draft = format!("Calc {}", col_count + 1);
            state.mv.formula_draft.clear();
        }
    } else if source_changed || (state.mv.synced_source.is_none() && current_source.is_some()) {
        state.mv.synced_source = current_source.cloned();
    }
}

fn attach_mv_disabled_tooltip(
    resp: egui::Response,
    tokens: &crate::egui_shell::Tokens,
    label: &str,
    disabled_reason: Option<&str>,
) -> egui::Response {
    if let Some(reason) = disabled_reason {
        crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(label).with_disabled_reason(reason))
    } else {
        resp
    }
}

fn render_mv_function_reference(
    ui: &mut egui::Ui,
    ds: &DataSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let editable = ctx_in.enabled && !ds.frozen;
    let frozen_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen_ro"));
    ui.add_space(tokens.metrics.space_xxs);
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "mv.panel.func_ref"), tr(locale, "tooltip.studio.mv.func_ref"));
    let filter_hint = tr(locale, "mv.panel.search_funcs");
    let fn_filter_id = ui.make_persistent_id("inspector.mv.fn_filter");
    let fn_filter_w = ui.available_width().max(tokens.metrics.min_hit_target_pt);
    let fn_filter_h = tokens.metrics.min_hit_target_pt;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let fn_filter_top = ui.cursor().top();
    let fn_filter_focused = ui.ctx().memory(|m| m.has_focus(fn_filter_id));
    if !fn_filter_focused && (fn_filter_top >= vis_clip.bottom() || fn_filter_top + fn_filter_h <= vis_clip.top()) {
        ui.allocate_space(Vec2::new(fn_filter_w, fn_filter_h));
    } else {
        let mut fn_filter_edit = crate::egui_shell::ui_kit::singleline_text_edit(&mut state.mv.fn_filter)
            .id(fn_filter_id)
            .desired_width(fn_filter_w)
            .hint_text(filter_hint);
        if !ctx_in.enabled {
            fn_filter_edit = fn_filter_edit.interactive(false);
        }
        let fn_filter_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| ui.add(fn_filter_edit));
        let fn_filter_disabled_reason = effective_disabled_reason(ctx_in.enabled, None, locale);
        let fn_filter_resp = attach_mv_disabled_tooltip(fn_filter_resp, tokens, filter_hint, fn_filter_disabled_reason);
        let fn_filter_ak_label = filter_hint.to_owned();
        let fn_filter_enabled = ctx_in.enabled;
        fn_filter_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, fn_filter_enabled, fn_filter_ak_label.clone()));
        FormCtx::workspace(ui, tokens, meta).record_visible(
            &fn_filter_resp,
            crate::egui_shell::FrameInspectEntryInput::new("inspector.mv.fn_filter", "textbox", filter_hint)
                .value(Some(json!(state.mv.fn_filter)))
                .enabled(ctx_in.enabled)
                .disabled_reason(fn_filter_disabled_reason),
        );
    }
    let filter_lower = state.mv.fn_filter.trim().to_ascii_lowercase();
    let fn_scroll_h = 3.0 * (SECTION_BTN_H + tokens.metrics.space_xs);
    let fn_inner_max_w = (ui.available_width() - SCROLL_BAR_RESERVE_PT).max(120.0);
    let chip_max_w = fn_inner_max_w.min(132.0);
    ui.add_space(tokens.metrics.space_xs);
    let fn_scroll_top = ui.cursor().top();
    let avail_vis_h = (vis_clip.bottom() - fn_scroll_top).max(0.0);
    let fully_above_clip = fn_scroll_top + fn_scroll_h <= vis_clip.top();
    let too_clipped_for_scrollbar = avail_vis_h < 68.0_f32.min(fn_scroll_h);
    if fully_above_clip || too_clipped_for_scrollbar {
        // Reserve full layout height inside the outer inspector ScrollArea without spawning an
        // offscreen/straddling nested ScrollBar whose handle would bleed across `vis_clip` (`1440x600`).
        ui.allocate_space(Vec2::new(fn_inner_max_w + SCROLL_BAR_RESERVE_PT, fn_scroll_h));
    } else {
        let clamped_h = fn_scroll_h.min(avail_vis_h);
        let resp = ui.scope(|ui| {
            let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
            let scroll_out =
                egui::ScrollArea::vertical().id_salt("egui_shell.mv_fn_ref.scroll").max_height(clamped_h).auto_shrink([false, true]).show(ui, |ui| {
                    saved_scroll.restore(ui);
                    ui.set_max_width(fn_inner_max_w);
                    let mut matched_any = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
                        for (idx, func) in STUDIO_FORMULA_FUNCS.iter().enumerate() {
                            if !filter_lower.is_empty()
                                && !func.name.to_ascii_lowercase().contains(&filter_lower)
                                && !func.signature.to_ascii_lowercase().contains(&filter_lower)
                                && !func.summary.to_ascii_lowercase().contains(&filter_lower)
                            {
                                continue;
                            }
                            matched_any = true;
                            let wid = format!("inspector.mv.fn.{idx}");
                            let r = studio_chip(
                                ui,
                                tokens,
                                meta,
                                &StudioChipSpec::new(&wid, func.name, func.summary, chip_max_w, editable)
                                    .with_selected(state.mv.selected_fn == func.name)
                                    .with_pick_one(true)
                                    .with_disabled_reason(frozen_reason),
                            );
                            if r {
                                state.mv.selected_fn = String::from(func.name);
                                state.mv.formula_draft.push_str(func.insert);
                                state.mv.draft_dirty = true;
                            }
                        }
                    });
                    if !matched_any {
                        widgets::dim_name(ui, tr(locale, "mv.panel.no_matching_funcs"));
                    }
                });
            saved_scroll.restore(ui);
            crate::egui_shell::ui_kit::paint_scroll_overflow_cue(
                ui,
                tokens,
                scroll_out.inner_rect,
                scroll_out.content_size,
                scroll_out.state.clamped_offset(),
            );
        });
        let used_h = resp.response.rect.height();
        if used_h + 0.5 < fn_scroll_h && clamped_h + 0.5 < fn_scroll_h {
            ui.allocate_space(Vec2::new(1.0, (fn_scroll_h - used_h).max(0.0)));
        }
    }

    if let Some(spec) = STUDIO_FORMULA_FUNCS.iter().find(|f| f.name == state.mv.selected_fn) {
        egui::Frame::NONE
            .fill(tokens.surface_recessed)
            .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider))
            .corner_radius(tokens.metrics.radius_md)
            .inner_margin(egui::Margin::symmetric(tokens.metrics.space_sm.round() as i8, tokens.metrics.space_xs.round() as i8))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(spec.signature)
                        .font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens))
                        .color(tokens.text_strong),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(spec.summary)
                            .size(tokens.metrics.font_ui_body_pt)
                            .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                            .color(tokens.text_muted),
                    )
                    .wrap(),
                );
            });
    }
}

fn render_mv_active_column_profile(
    ui: &mut egui::Ui,
    tokens: &crate::egui_shell::Tokens,
    ds: &DataSheet,
    active_col: usize,
    mutation_seq: u64,
    profile_cache: &mut crate::egui_shell::ColumnProfileCache,
    meta: &mut FrameInspectMeta,
) {
    let curvebook_doc::TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return;
    };
    let Some(var) = mv.variables.get(active_col) else {
        return;
    };
    if let Some(profile) = profile_cache.data_column_profile(ds, mutation_seq, active_col) {
        ui.add_space(tokens.metrics.space_xxs);
        render_column_profile_card(ui, tokens, &var.title, &profile, meta, "inspector.table.column_profile");
    }
}

fn render_mv_formula_status_line(
    ui: &mut egui::Ui,
    tokens: &crate::egui_shell::Tokens,
    is_empty_draft: bool,
    formula_status: &Result<String, String>,
) {
    match formula_status {
        Ok(msg) if is_empty_draft => {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(msg)
                        .size(tokens.metrics.font_ui_small_pt)
                        .line_height(Some(tokens.metrics.line_height_ui_small_pt))
                        .color(tokens.text_muted),
                )
                .wrap(),
            );
        }
        Ok(msg) => {
            ui.label(egui::RichText::new(msg).size(tokens.metrics.font_ui_body_pt).color(tokens.link_green));
        }
        Err(err) => {
            ui.label(egui::RichText::new(err).size(tokens.metrics.font_ui_body_pt).color(tokens.link_red));
        }
    }
}

pub(super) fn render_mv_formula_studio(
    ui: &mut egui::Ui,
    rcx: &mut ShellRenderCtx<'_>,
    ds: &DataSheet,
    mv: &MultipleVariablesTable,
    state: &mut TrailingStudioEguiState,
    caches: &mut StudioCaches<'_>,
    ctx_in: TrailingStudioContext<'_>,
) {
    let mutation_seq = rcx.app.mutation_seq();
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let profile_cache = &mut *caches.column_profiles;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let editable = ctx_in.enabled && !ds.frozen;
    let frozen_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen_ro"));
    let col_count = mv.variables.len();
    follow_moved_columns(ds, mv, &mut state.mv);
    // Allow `state.mv.selected_col == col_count` to represent creating a brand-new calculated column (`AUD-09-18`).
    if state.mv.selected_col > col_count {
        state.mv.selected_col = 0;
    }
    let active_col = state.mv.selected_col;

    // Sync formula & title drafts cleanly whenever selected sheet, column, or column source changes
    // (including unlinking a Calculated column into Entered values or undoing back to Calculated).
    sync_mv_formula_drafts(ds, mv, active_col, state);

    // Keep live colored operand column outline highlights synced with the active formula!
    let effective_formula = if !state.mv.formula_draft.trim().is_empty() {
        state.mv.formula_draft.clone()
    } else if let Some(VariableSource::Calculated { formula }) = mv.variables.get(active_col).map(|v| &v.source) {
        formula.clone()
    } else {
        String::new()
    };
    let init_eval_ctx = MvFormulaEvalCtx { ds, mv, mutation_seq, active_col, creating_new_col: active_col == col_count, locale };
    ensure_mv_formula_eval(&mut state.mv, &init_eval_ctx, &effective_formula);

    // Variable selector row
    render_mv_variable_selector(ui, ds, mv, active_col, state, ctx_in, meta);
    let active_col = state.mv.selected_col.min(col_count);
    let creating_new_col = active_col == col_count;

    render_mv_active_column_profile(ui, tokens, ds, active_col, mutation_seq, profile_cache, meta);

    ui.add_space(tokens.metrics.space_xxs);
    let tab_specs = [
        crate::egui_shell::ui_kit::UnderlineTabSpec { widget_id: "inspector.mv.sub_tab.formula", label: tr(locale, "mv.editor_btn"), tooltip: None },
        crate::egui_shell::ui_kit::UnderlineTabSpec {
            widget_id: "inspector.mv.sub_tab.roles",
            label: tr(locale, "inspector.mv.role_and_levels"),
            tooltip: None,
        },
    ];
    if let Some(next_sub) = crate::egui_shell::ui_kit::underline_tab_bar_with_enabled(
        ui,
        tokens,
        meta,
        &tab_specs,
        state.mv.sub_tab,
        ctx_in.enabled,
        crate::inspect::ZLayer::Workspace,
    ) {
        state.mv.sub_tab = next_sub;
    }
    ui.add_space(tokens.metrics.space_xxs);
    if ds.frozen {
        ui.colored_label(tokens.text_muted, tr(locale, "inspector.mv.frozen_locked"));
        ui.add_space(2.0);
    }

    if state.mv.sub_tab == 0 {
        let edit_disabled_reason = effective_disabled_reason(editable, frozen_reason, locale);
        let title_hint = tr(locale, "inspector.mv.variable_title_hint");
        let mut resp_title =
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.mv.title_draft).desired_width(ui.available_width()).hint_text(title_hint);
        if !editable {
            resp_title = resp_title.interactive(false);
        }
        let title_resp = attach_mv_disabled_tooltip(
            crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| ui.add(resp_title)),
            tokens,
            title_hint,
            edit_disabled_reason,
        );
        if title_resp.changed() {
            state.mv.draft_dirty = true;
        }

        ui.add_space(tokens.metrics.space_xxs);
        studio_subheader_with_tooltip(ui, tokens, "f(x) =", tr(locale, "tooltip.studio.mv.formula_expr"));
        let placeholder_col = mv
            .variables
            .iter()
            .find(|v| matches!(v.role, VariableRole::Continuous))
            .or_else(|| mv.variables.first())
            .map_or("Dose", |v| v.title.as_str());
        let formula_hint = format!("= [{placeholder_col}] * 2");
        let mut formula_edit =
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.mv.formula_draft).desired_width(ui.available_width()).hint_text(formula_hint);
        if !editable {
            formula_edit = formula_edit.interactive(false);
        }
        let f_resp = attach_mv_disabled_tooltip(
            crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| ui.add(formula_edit)),
            tokens,
            tr(locale, "inspector.mv.formula_label"),
            edit_disabled_reason,
        );
        if f_resp.changed() {
            state.mv.draft_dirty = true;
        }
        FormCtx::workspace(ui, tokens, meta).record_visible(
            &f_resp,
            crate::egui_shell::FrameInspectEntryInput::new("inspector.mv.formula_input", "textbox", tr(locale, "inspector.mv.formula_label"))
                .command_id(Some("table.setCalculatedVariable"))
                .value(Some(json!(state.mv.formula_draft)))
                .enabled(editable)
                .disabled_reason(edit_disabled_reason),
        );

        // Memoized operand highlights, syntax validation, and cycle check.
        let draft_snapshot = state.mv.formula_draft.clone();
        let eval_ctx = MvFormulaEvalCtx { ds, mv, mutation_seq, active_col, creating_new_col, locale };
        ensure_mv_formula_eval(&mut state.mv, &eval_ctx, &draft_snapshot);
        let (syntax_ok, formula_ok) = if let Some(cached) = state.mv.eval_cache.as_ref() {
            render_mv_formula_status_line(ui, tokens, draft_snapshot.trim().is_empty(), &cached.formula_status);
            (cached.syntax_status.is_ok(), cached.formula_status.is_ok())
        } else {
            (false, false)
        };

        // Colored operand column outline chips
        if !state.mv.operand_highlights.is_empty() {
            ui.add_space(2.0);
            widgets::dim_name(ui, tr(locale, "inspector.mv.operand_highlights"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
                for (i, hl) in state.mv.operand_highlights.iter().enumerate() {
                    let lbl = format!("[{}] {}", hl.variable_title, hl.color_hex);
                    let wid = format!("inspector.mv.operand_highlight.{i}");
                    let _ = studio_chip(
                        ui,
                        tokens,
                        meta,
                        &StudioChipSpec::new(
                            &wid,
                            &lbl,
                            &tr(locale, "studio.tip.mv_operand_outline").replace("{col}", &hl.variable_title).replace("{color}", &hl.color_hex),
                            ui.available_width(),
                            true,
                        )
                        .with_operand_highlight(Some(hl.color32()))
                        .with_role("text"),
                    );
                }
            });
        }

        let is_entered_col = mv.variables.get(active_col).is_some_and(|v| matches!(v.source, VariableSource::Entered));
        let is_calculated_col =
            !creating_new_col && mv.variables.get(active_col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }));
        let can_apply = editable && !state.mv.formula_draft.trim().is_empty() && formula_ok;
        let apply_reason = frozen_reason.or_else(|| (!can_apply).then_some(tr(locale, "studio.disabled.mv_enter_formula_apply")));
        let apply_label = if creating_new_col { tr(locale, "inspector.mv.add_calculated_col") } else { tr(locale, "inspector.mv.apply_formula") };
        ui.add_space(tokens.metrics.space_xxs);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.mv.apply_formula",
                apply_label,
                if creating_new_col { tr(locale, "studio.tip.mv_save_append") } else { tr(locale, "studio.tip.mv_save_formula") },
                can_apply,
            )
            .with_primary(true)
            .with_command_id(Some("table.setCalculatedVariable"))
            .with_disabled_reason(apply_reason),
        ) {
            let title = if creating_new_col {
                unique_new_calc_title(mv, &state.mv.title_draft)
            } else if state.mv.title_draft.trim().is_empty() {
                format!("Calc {}", col_count + 1)
            } else {
                state.mv.title_draft.trim().to_owned()
            };
            let mut params = json!({
                "sheet_id": ds.id.as_str(),
                "title": title.as_str(),
                "formula": state.mv.formula_draft.trim(),
            });
            if !creating_new_col
                && active_col < col_count
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert(String::from("col"), json!(active_col));
            }
            if creating_new_col {
                state.mv.saved_new_calc_draft = None;
                state.mv.added_title = Some(title.clone());
            }
            state.mv.draft_dirty = false;
            intents.push_engine("table.setCalculatedVariable", params);
        }

        // Offer one-click unlinking on Calculated columns to freeze computed cells into static Entered data.
        if is_calculated_col {
            ui.add_space(tokens.metrics.space_xs);
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(
                    "inspector.mv.unlink_formula",
                    tr(locale, "mv.panel.unlink_formula"),
                    tr(locale, "mv.panel.unlink_formula_tooltip"),
                    editable,
                )
                .with_command_id(Some("table.unlinkCalculatedVariable"))
                .with_disabled_reason(frozen_reason),
            ) {
                state.mv.draft_dirty = false;
                intents.push_engine(
                    "table.unlinkCalculatedVariable",
                    json!({
                        "sheet_id": ds.id.as_str(),
                        "col": active_col,
                    }),
                );
            }
        }

        // Always provide a safe create-new-column path when an Entered column is focused so users
        // never overwrite entered data in-place or hit self-cycle errors (`AUD-09-18`).
        if is_entered_col {
            let can_add_new = editable && !state.mv.formula_draft.trim().is_empty() && syntax_ok;
            let add_reason = frozen_reason.or_else(|| (!can_add_new).then_some(tr(locale, "studio.disabled.mv_enter_formula_add")));
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(
                    "inspector.mv.add_new_formula",
                    tr(locale, "inspector.mv.add_new_calculated_col"),
                    tr(locale, "studio.tip.mv_append_calc"),
                    can_add_new,
                )
                .with_command_id(Some("table.setCalculatedVariable"))
                .with_disabled_reason(add_reason),
            ) {
                let title = unique_new_calc_title(mv, &state.mv.title_draft);
                state.mv.draft_dirty = false;
                intents.push_engine(
                    "table.setCalculatedVariable",
                    json!({
                        "sheet_id": ds.id.as_str(),
                        "title": title,
                        "formula": state.mv.formula_draft.trim(),
                    }),
                );
            }
        }

        ui.add_space(tokens.metrics.space_xs);
        studio_subheader_with_tooltip(ui, tokens, tr(locale, "mv.panel.column_vars"), tr(locale, "tooltip.studio.mv.column_vars"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
            let max_w = (ui.available_width() * 0.48).max(56.0);
            for (idx, var) in mv.variables.iter().enumerate() {
                let hl = state.mv.operand_highlights.iter().find(|h| h.variable_index == idx).map(MvOperandHighlight::color32);
                let wid = format!("inspector.mv.insert_var.{idx}");
                let r = studio_chip(
                    ui,
                    tokens,
                    meta,
                    &StudioChipSpec::new(&wid, &format!("[{}]", var.title), tr(locale, "studio.tip.mv_insert_var"), max_w, editable)
                        .with_operand_highlight(hl)
                        .with_disabled_reason(frozen_reason),
                );
                if r {
                    if !state.mv.formula_draft.is_empty() && !state.mv.formula_draft.ends_with(['(', ' ', '+', '-', '*', '/']) {
                        state.mv.formula_draft.push(' ');
                    }
                    state.mv.formula_draft.push('[');
                    state.mv.formula_draft.push_str(&var.title);
                    state.mv.formula_draft.push(']');
                    state.mv.draft_dirty = true;
                }
            }
        });

        render_mv_function_reference(ui, ds, state, ctx_in, meta);
    } else {
        render_mv_role_and_levels_tab(ui, ds, rcx.app.locale_preset.decimal_separator, state, ctx_in, meta, intents);
    }

    ui.add_space(tokens.metrics.space_lg);
    widgets::divider(ui);
    ui.add_space(tokens.metrics.space_xs);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.mv.manage_vars",
            tr(locale, "inspector.mv.manage_all_vars"),
            tr(locale, "studio.tip.mv_open_formula_bar"),
            ctx_in.enabled,
        )
        .with_command_id(Some("ui.table.openFormulaBar")),
    ) {
        let mut open_params = json!({ "sheet_id": ds.id.as_str(), "col": active_col });
        if creating_new_col {
            let new_title =
                if state.mv.title_draft.trim().is_empty() { unique_new_calc_title(mv, "") } else { state.mv.title_draft.trim().to_owned() };
            if let Some(obj) = open_params.as_object_mut() {
                obj.insert(String::from("title"), json!(new_title));
            }
        }
        intents.push_ui("ui.table.openFormulaBar", open_params);
    }
    super::study_design_panel::render_study_design_section(ui, ds, mutation_seq, &mut state.study_design, &ctx_in, meta, intents);
    ui.add_space(tokens.metrics.space_md);
}

fn render_mv_role_and_levels_tab(
    ui: &mut egui::Ui,
    ds: &DataSheet,
    decimal_separator: char,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let curvebook_doc::TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return;
    };
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let active_col = state.mv.selected_col;
    let Some(var) = mv.variables.get(active_col) else {
        widgets::dim_name(ui, tr(locale, "inspector.mv.create_before_role"));
        return;
    };
    let editable = ctx_in.enabled && !ds.frozen;
    let frozen_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen_ro"));
    let cur_role = var.role;
    ui.label(
        egui::RichText::new(format!("{} ({})", var.title, role_label(locale, cur_role)))
            .font(super::super::fonts::section_heading_font_id(ui.ctx(), tokens))
            .color(tokens.text_strong),
    );
    let role_enabled = editable && cur_role != VariableRole::Calculated;
    let role_disabled_reason =
        frozen_reason.or_else(|| (cur_role == VariableRole::Calculated).then_some(tr(locale, "studio.disabled.mv_calc_role_locked")));
    let role_items = [
        StudioSegmentedOption::new("inspector.mv.role.continuous", tr(locale, "inspector.mv.continuous"), (VariableRole::Continuous, "continuous")),
        StudioSegmentedOption::new(
            "inspector.mv.role.categorical",
            tr(locale, "inspector.mv.categorical"),
            (VariableRole::Categorical, "categorical"),
        ),
        StudioSegmentedOption::new("inspector.mv.role.label", tr(locale, "inspector.label"), (VariableRole::Label, "label")),
    ];
    let cur_role_pair = role_items.iter().find(|opt| opt.value.0 == cur_role).map(|opt| opt.value);
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &role_items,
        cur_role_pair,
        (Some(tr(locale, "studio.tip.mv_assign_role")), role_disabled_reason),
        role_enabled,
        |(_, role_slug)| {
            intents.push_variable_role(&ds.id, active_col, role_slug, decimal_separator);
        },
    );

    if cur_role == VariableRole::Categorical {
        ui.add_space(6.0);
        studio_subheader_with_tooltip(ui, tokens, tr(locale, "mv.vars.order_mode"), tr(locale, "tooltip.studio.mv.level_order"));
        let order_tip = tr(locale, "studio.tip.mv_level_order");
        studio_action_grid(
            ui,
            &mut StudioCtx::new(tokens, meta),
            2,
            true,
            Some("table.setCategoricalOrder"),
            [
                ("inspector.mv.order.entry_order", "entry_order", tr(locale, "inspector.mv.order_entry"), LevelOrderKind::EntryOrder),
                ("inspector.mv.order.alphabetical", "alphabetical", "A-Z", LevelOrderKind::Alphabetical),
                (
                    "inspector.mv.order.frequency_descending",
                    "frequency_descending",
                    tr(locale, "inspector.mv.order_freq_desc"),
                    LevelOrderKind::FrequencyDescending,
                ),
                (
                    "inspector.mv.order.frequency_ascending",
                    "frequency_ascending",
                    tr(locale, "inspector.mv.order_freq_asc"),
                    LevelOrderKind::FrequencyAscending,
                ),
            ]
            .into_iter()
            .map(|(wid, order_slug, lbl, kind)| {
                StudioChipOption::new(wid, lbl, order_tip, var.level_order.order == kind, editable, order_slug).with_disabled_reason(frozen_reason)
            }),
            |order_slug| {
                intents.push_engine(
                    "table.setCategoricalOrder",
                    json!({ "sheet_id": ds.id.as_str(), "col": active_col, "order": order_slug, "reversed": var.level_order.reversed }),
                );
            },
        );

        ui.add_space(4.0);
        let edit_disabled_reason = effective_disabled_reason(editable, frozen_reason, locale);
        let from_hint = tr(locale, "inspector.mv.recode_from_hint");
        let to_hint = tr(locale, "inspector.mv.recode_to_hint");
        crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            let mut from_edit =
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.mv.recode_from).desired_width(ui.available_width()).hint_text(from_hint);
            if !editable {
                from_edit = from_edit.interactive(false);
            }
            let from_resp = ui.add(from_edit);
            let _ = attach_mv_disabled_tooltip(from_resp, tokens, from_hint, edit_disabled_reason);
            let mut to_edit =
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.mv.recode_to).desired_width(ui.available_width()).hint_text(to_hint);
            if !editable {
                to_edit = to_edit.interactive(false);
            }
            let to_resp = ui.add(to_edit);
            let _ = attach_mv_disabled_tooltip(to_resp, tokens, to_hint, edit_disabled_reason);
        });
        let can_recode = editable && !state.mv.recode_from.trim().is_empty() && !state.mv.recode_to.trim().is_empty();
        let recode_reason = frozen_reason.or_else(|| (!can_recode).then_some(tr(locale, "studio.disabled.mv_enter_recode_levels")));
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.mv.recode_apply",
                tr(locale, "inspector.mv.recode_level"),
                tr(locale, "studio.tip.mv_apply_recode"),
                can_recode,
            )
            .with_command_id(Some("table.recodeLevels"))
            .with_disabled_reason(recode_reason),
        ) {
            let mut map = serde_json::Map::new();
            map.insert(state.mv.recode_from.trim().to_owned(), json!(state.mv.recode_to.trim()));
            intents.push_engine("table.recodeLevels", json!({ "sheet_id": ds.id.as_str(), "col": active_col, "mappings": map }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{SheetId, TableArchetype};

    #[test]
    fn mv_formula_eval_cache_hits_on_same_key_and_invalidates_on_changes() {
        let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
        mv.variables[0].title = String::from("Dose");
        mv.variables[1].title = String::from("Response");
        let ds = DataSheet::new(SheetId::try_new("mv-1").unwrap(), "MV", TableArchetype::MultipleVariables(mv.clone())).unwrap();
        let mut state = MvFormulaStudioState::default();

        let ctx0 = MvFormulaEvalCtx { ds: &ds, mv: &mv, mutation_seq: 1, active_col: 1, creating_new_col: false, locale: "en" };
        ensure_mv_formula_eval(&mut state, &ctx0, "= [Dose] * 2");
        let first = state.eval_cache.clone().expect("cache populated");
        assert!(first.syntax_status.is_ok());
        assert!(first.formula_status.is_ok());
        assert_eq!(first.operand_highlights.len(), 1);
        assert_eq!(state.operand_highlights, first.operand_highlights);

        // Same key reuses cached statuses without altering the cached key.
        ensure_mv_formula_eval(&mut state, &ctx0, "= [Dose] * 2");
        assert_eq!(state.eval_cache.as_ref(), Some(&first));

        // Self-referencing formula on active_col 1 fails cycle check, while creating_new_col succeeds.
        ensure_mv_formula_eval(&mut state, &ctx0, "= [Response] + 1");
        assert!(state.eval_cache.as_ref().expect("cycle cache").formula_status.is_err());
        let ctx_new = MvFormulaEvalCtx { creating_new_col: true, ..ctx0 };
        ensure_mv_formula_eval(&mut state, &ctx_new, "= [Response] + 1");
        assert!(state.eval_cache.as_ref().expect("new col cache").formula_status.is_ok());
    }
}
