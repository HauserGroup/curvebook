//! Column tier classification and cached table-width layout for results tables.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use curvebook_doc::{ResultCell, ResultSheet, ResultTab, SheetId};
use curvebook_math::SafeClamp;
use egui::{FontId, Id, Rect};

use crate::UiApp;
use crate::egui_shell::Tokens;
use crate::i18n::tr_or_fallback;

use super::formatting::format_result_cell_semantic_with_se;
use super::state::{CachedResultTableLayout, ObservedNumericColWidths};

#[derive(Clone, Copy)]
pub(super) struct ResultPointerInput {
    pub(super) ptr_down: bool,
    pub(super) ptr_pressed: bool,
    pub(super) ptr_pos: Option<egui::Pos2>,
    pub(super) mod_shift_now: bool,
    pub(super) mod_cmd_now: bool,
}

#[derive(Clone, Copy)]
pub(super) struct ResultTableLayout<'a> {
    pub(super) col_start: usize,
    pub(super) col_end: usize,
    pub(super) row_stub_w: f32,
    pub(super) col_widths: &'a [f32],
    pub(super) col_x_offsets: &'a [f32],
    pub(super) row_h: f32,
    pub(super) total_w: f32,
    pub(super) visible_clip: Rect,
    pub(super) pane_focused: bool,
    pub(super) high_contrast: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColTier {
    Ci,
    Primary,
    RowStub,
    Secondary,
}

impl ColTier {
    const fn slack_weight(self) -> f32 {
        match self {
            Self::Ci => 2.0,
            Self::Primary | Self::RowStub => 1.0,
            Self::Secondary => 0.5,
        }
    }
}

fn classify_col_tier(header: &str, sampled_cells: &[&ResultCell]) -> (ColTier, f32, f32) {
    let lower = header.trim().to_ascii_lowercase();
    let is_ci_header = lower == "ci"
        || lower.ends_with(" ci")
        || lower.contains("95% ci")
        || lower.contains("90% ci")
        || lower.contains("99% ci")
        || lower.contains("ci (")
        || lower.contains("confidence interval")
        || lower.contains("profile");
    if is_ci_header || sampled_cells.iter().any(|c| matches!(c, ResultCell::ConfidenceInterval { .. })) {
        return (ColTier::Ci, 144.0, 320.0);
    }

    const PRIMARY_TERMS: &[&str] = &[
        "best-fit",
        "value",
        "estimate",
        "mean",
        "median",
        "slope",
        "intercept",
        "ic50",
        "ec50",
        "logec50",
        "logic50",
        "hill",
        "p value",
        "p-value",
        "p.value",
        "adjusted p",
        "std",
        "se",
        "r2",
        "r squared",
        "r²",
        "aicc",
        "sum of",
        "df",
        "ratio",
        "diff",
        "q",
        "n",
        "f (",
        "t (",
    ];
    let is_primary_header = PRIMARY_TERMS.iter().any(|term| lower.contains(term));
    let has_numeric_or_p = sampled_cells.iter().any(|c| matches!(c, ResultCell::PValue { .. } | ResultCell::Number { .. } | ResultCell::Integer(_)));
    if is_primary_header || has_numeric_or_p {
        return (ColTier::Primary, 92.0, 180.0);
    }

    const LONG_TEXT_TERMS: &[&str] = &["summary", "note", "diagnostic", "assumption", "interpretation", "detail", "reason", "method", "equation"];
    let max_w = if LONG_TEXT_TERMS.iter().any(|term| lower.contains(term)) { 240.0 } else { 160.0 };
    (ColTier::Secondary, 84.0, max_w)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn collect_bounded_sample_rows(total_rows: usize, vis_start: usize) -> Vec<usize> {
    if total_rows <= 256 {
        return (0..total_rows).collect();
    }
    let mut seen = BTreeSet::new();
    for r in 0..128.min(total_rows) {
        seen.insert(r);
    }
    for r in total_rows.saturating_sub(64)..total_rows {
        seen.insert(r);
    }
    let vis_end = (vis_start + 64).min(total_rows);
    for r in vis_start.min(total_rows)..vis_end {
        if seen.len() >= 256 {
            break;
        }
        seen.insert(r);
    }
    seen.into_iter().take(256).collect()
}

fn shrink_tier_toward_min(widths: &mut [f32], mins: &[f32], tiers: &[ColTier], target_tier: ColTier, deficit: &mut f32) {
    if *deficit <= 0.5 {
        return;
    }
    let total_headroom: f32 = widths
        .iter()
        .zip(mins.iter())
        .zip(tiers.iter())
        .filter(|((_, _), tier)| **tier == target_tier)
        .map(|((&w, &min_w), _)| (w - min_w).max(0.0))
        .sum();
    if total_headroom <= 0.5 {
        return;
    }
    let take = (*deficit).min(total_headroom);
    for ((w, &min_w), &tier) in widths.iter_mut().zip(mins.iter()).zip(tiers.iter()) {
        if tier == target_tier {
            let room = (*w - min_w).max(0.0);
            if room > 0.0 {
                let delta = (take * (room / total_headroom)).min(room);
                *w -= delta;
                *deficit -= delta;
            }
        }
    }
}

/// Returns `true` when `cell` carries a scientific number, p-value, integer, or confidence interval
/// that must never be elided with `"…"` (`R27.5`).
#[must_use]
pub(super) const fn is_numeric_or_ci_cell(cell: &ResultCell) -> bool {
    matches!(cell, ResultCell::Number { .. } | ResultCell::PValue { .. } | ResultCell::Integer(_) | ResultCell::ConfidenceInterval { .. })
}

pub(super) struct TableLayoutInput<'a> {
    pub(super) app: &'a UiApp,
    pub(super) rs: &'a ResultSheet,
    pub(super) active_tab_idx: usize,
    pub(super) tab: &'a ResultTab,
    pub(super) is_survival_summary: bool,
    pub(super) num_cols: usize,
    pub(super) avail_w: f32,
    pub(super) vis_row_start: usize,
    pub(super) tokens: &'a Tokens,
    pub(super) manual_col_widths: &'a BTreeMap<(SheetId, usize, usize), f32>,
    pub(super) manual_row_stub_width: Option<f32>,
    pub(super) manual_col_widths_rev: u64,
}

#[derive(Clone)]
struct CachedResultSeContext {
    sheet_id: SheetId,
    tab_idx: usize,
    mutation_seq: u64,
    tab_id: String,
    row_count: usize,
    col_count: usize,
    se_ctx: Arc<curvebook_doc::ResultTabSeContext>,
}

pub(super) fn cached_result_se_context(
    ctx: &egui::Context,
    sheet_id: &SheetId,
    tab_idx: usize,
    mutation_seq: u64,
    tab: &ResultTab,
) -> Arc<curvebook_doc::ResultTabSeContext> {
    let cache_id = Id::unique(("cb_results_se_ctx", sheet_id.as_str(), tab_idx));
    crate::egui_shell::keep_alive_in_ctx(ctx, cache_id, move |c| {
        c.data_mut(|d| {
            d.remove_temp::<Option<CachedResultSeContext>>(cache_id);
        });
    });
    let row_count = tab.rows.len();
    let col_count = tab.column_headers.len();
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<CachedResultSeContext>>(cache_id)).flatten()
        && cached.sheet_id == *sheet_id
        && cached.tab_idx == tab_idx
        && cached.mutation_seq == mutation_seq
        && cached.tab_id == tab.id
        && cached.row_count == row_count
        && cached.col_count == col_count
    {
        return cached.se_ctx;
    }
    let se_ctx = Arc::new(curvebook_doc::ResultTabSeContext::from_tab(tab));
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            Some(CachedResultSeContext {
                sheet_id: sheet_id.clone(),
                tab_idx,
                mutation_seq,
                tab_id: tab.id.clone(),
                row_count,
                col_count,
                se_ctx: Arc::clone(&se_ctx),
            }),
        );
    });
    se_ctx
}

pub(super) fn compute_or_reuse_table_layout(
    ui: &egui::Ui,
    input: &TableLayoutInput<'_>,
    observed_numeric_widths: &mut Option<ObservedNumericColWidths>,
) -> (f32, Vec<f32>, Vec<f32>, f32, f32) {
    let TableLayoutInput {
        app,
        rs,
        active_tab_idx,
        tab,
        is_survival_summary,
        num_cols,
        avail_w,
        vis_row_start,
        tokens,
        manual_col_widths,
        manual_row_stub_width,
        manual_col_widths_rev,
    } = *input;
    let avail_w_q = (avail_w * 2.0).round() as i32;
    let vis_bucket = vis_row_start / 64;
    let font_size_q = (tokens.metrics.font_ui_body_pt * 10.0).round() as i32;
    let sig_figs = rs.analysis.kind.output_significant_digits();
    let p_fmt = rs.analysis.p_value_format;
    let locale = app.locale.as_str();
    let decimal_separator = app.number_preset().decimal_separator;
    if crate::egui_shell::sheet_find_bar::set_active_find_locale(&rs.id, &app.number_preset()) {
        ui.ctx().request_repaint();
    }

    let obs_matches = observed_numeric_widths.as_ref().is_some_and(|obs| {
        obs.sheet_id == rs.id
            && obs.tab_idx == active_tab_idx
            && obs.mutation_seq == app.mutation_seq()
            && obs.row_count == tab.rows.len()
            && obs.col_count == num_cols
            && obs.font_size_q == font_size_q
            && obs.p_fmt == p_fmt
            && obs.sig_figs == sig_figs
            && obs.locale == locale
            && obs.decimal_separator == decimal_separator
    });
    if !obs_matches {
        *observed_numeric_widths = Some(ObservedNumericColWidths {
            sheet_id: rs.id.clone(),
            tab_idx: active_tab_idx,
            mutation_seq: app.mutation_seq(),
            row_count: tab.rows.len(),
            col_count: num_cols,
            font_size_q,
            p_fmt,
            sig_figs,
            locale: locale.to_owned(),
            decimal_separator,
            col_floors: vec![0.0; num_cols],
        });
    }
    let cache_id = Id::unique(("cb_results_col_layout", rs.id.as_str(), active_tab_idx));
    crate::egui_shell::keep_alive_temp::<CachedResultTableLayout>(ui.ctx(), cache_id);
    if let Some(c) = ui.ctx().data(|d| d.get_temp::<CachedResultTableLayout>(cache_id))
        && c.sheet_id == rs.id
        && c.tab_idx == active_tab_idx
        && c.mutation_seq == app.mutation_seq()
        && c.row_count == tab.rows.len()
        && c.col_count == num_cols
        && c.avail_w_q == avail_w_q
        && c.vis_bucket == vis_bucket
        && c.font_size_q == font_size_q
        && c.p_fmt == p_fmt
        && c.sig_figs == sig_figs
        && c.locale == locale
        && c.decimal_separator == decimal_separator
        && c.manual_col_widths_rev == manual_col_widths_rev
        && observed_numeric_widths.as_ref().is_none_or(|o| {
            c.col_widths
                .iter()
                .zip(o.col_floors.iter())
                .enumerate()
                .all(|(col_idx, (&w, &floor))| manual_col_widths.contains_key(&(rs.id.clone(), active_tab_idx, col_idx)) || w + 0.5 >= floor)
        })
    {
        return (c.row_stub_w, c.col_widths.clone(), c.col_x_offsets.clone(), c.total_w, c.natural_table_width_pt);
    }

    let sample_rows = collect_bounded_sample_rows(tab.rows.len(), vis_row_start);
    let pad_chrome = 16.0_f32;
    let hdr_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let num_font = crate::egui_shell::fonts::aligned_numeral_font_id(ui.ctx(), tokens);
    let bold_num_font = if crate::egui_shell::fonts::has_bold_font(ui.ctx()) {
        FontId::new(tokens.metrics.font_grid_numeral_pt, egui::FontFamily::Name(crate::egui_shell::fonts::BOLD_FONT_FAMILY.into()))
    } else {
        num_font.clone()
    };

    let measure_w = |text: &str, font: &FontId| -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), tokens.text_primary).size().x)
    };

    let corner_lbl = tr_or_fallback(locale, "results.row_metric", "Row / Metric");
    let mut natural_stub_w = measure_w(corner_lbl, &hdr_font) + pad_chrome;
    for &r_idx in &sample_rows {
        if let Some(lbl) = tab.row_labels.get(r_idx) {
            natural_stub_w = natural_stub_w.max(measure_w(lbl, &hdr_font) + pad_chrome);
        }
    }
    let stub_min = 120.0_f32;
    let stub_max = 260.0_f32;
    natural_stub_w = natural_stub_w.clamp_or_lo(stub_min, stub_max);

    let mut tiers = Vec::with_capacity(num_cols + 1);
    let mut min_ws = Vec::with_capacity(num_cols + 1);
    let mut max_ws = Vec::with_capacity(num_cols + 1);
    let mut natural_ws = Vec::with_capacity(num_cols + 1);

    tiers.push(ColTier::RowStub);
    min_ws.push(stub_min);
    max_ws.push(stub_max);
    natural_ws.push(natural_stub_w);

    let se_ctx = cached_result_se_context(ui.ctx(), &rs.id, active_tab_idx, app.mutation_seq(), tab);
    for c_idx in 0..num_cols {
        let h_txt = tab.column_headers.get(c_idx).map_or("", String::as_str);
        let fallback_col = format!("Col {}", c_idx + 1);
        let display_h = if h_txt.is_empty() { fallback_col.as_str() } else { h_txt };
        let sampled_cells: Vec<&ResultCell> = sample_rows.iter().filter_map(|&r_idx| tab.rows.get(r_idx).and_then(|row| row.get(c_idx))).collect();
        let (tier, tier_min, tier_max) = classify_col_tier(display_h, &sampled_cells);
        let mut max_text_w = measure_w(display_h, &hdr_font) + pad_chrome;
        let mut max_numeric_w = observed_numeric_widths.as_ref().and_then(|o| o.col_floors.get(c_idx).copied()).unwrap_or(0.0);
        for &r_idx in &sample_rows {
            if let Some(cell) = tab.rows.get(r_idx).and_then(|row| row.get(c_idx)) {
                let fmt =
                    format_result_cell_semantic_with_se(cell, p_fmt, is_survival_summary, sig_figs, se_ctx.decimals_for_cell(r_idx, c_idx), locale);
                if !fmt.text.is_empty() {
                    let f = if fmt.is_significant { &bold_num_font } else { &num_font };
                    let cell_w = measure_w(&fmt.text, f) + pad_chrome;
                    max_text_w = max_text_w.max(cell_w);
                    if is_numeric_or_ci_cell(cell) {
                        max_numeric_w = max_numeric_w.max(cell_w);
                    }
                }
            }
        }
        if let Some(obs) = observed_numeric_widths.as_mut()
            && let Some(slot) = obs.col_floors.get_mut(c_idx)
            && max_numeric_w > *slot
        {
            *slot = max_numeric_w;
        }
        // R27.5: numeric and CI columns are never clamped below their full formatted value width
        // and never shrunk below that width when the viewport narrows; overflow uses horizontal scroll.
        let effective_min = tier_min.max(max_numeric_w);
        let effective_max = tier_max.max(effective_min);
        let natural_w = max_text_w.clamp_or_lo(tier_min, tier_max).max(max_numeric_w);
        tiers.push(tier);
        min_ws.push(effective_min);
        max_ws.push(effective_max);
        natural_ws.push(natural_w);
    }

    let natural_table_width_pt: f32 = natural_ws.iter().sum();
    let mut resolved_ws = natural_ws.clone();
    let sum_min: f32 = min_ws.iter().sum();

    if natural_table_width_pt <= avail_w {
        let caps: Vec<f32> = natural_ws.iter().zip(max_ws.iter()).map(|(&nat, &max_auto)| (nat * 1.45).min(max_auto)).collect();
        let mut slack = avail_w - natural_table_width_pt;
        for _ in 0..3 {
            if slack <= 0.5 {
                break;
            }
            let total_weight: f32 = resolved_ws
                .iter()
                .zip(caps.iter())
                .zip(tiers.iter())
                .filter(|&((&w, &cap), _)| w + 0.5 < cap)
                .map(|((_, _), tier)| tier.slack_weight())
                .sum();
            if total_weight <= 0.0 {
                break;
            }
            let round_slack = slack;
            for ((w, &cap), &tier) in resolved_ws.iter_mut().zip(caps.iter()).zip(tiers.iter()) {
                let headroom = (cap - *w).max(0.0);
                if headroom > 0.0 {
                    let add = (round_slack * (tier.slack_weight() / total_weight)).min(headroom);
                    *w += add;
                    slack -= add;
                }
            }
        }
    } else {
        let mut deficit = natural_table_width_pt - avail_w;
        shrink_tier_toward_min(&mut resolved_ws, &min_ws, &tiers, ColTier::Secondary, &mut deficit);
        shrink_tier_toward_min(&mut resolved_ws, &min_ws, &tiers, ColTier::RowStub, &mut deficit);
        shrink_tier_toward_min(&mut resolved_ws, &min_ws, &tiers, ColTier::Primary, &mut deficit);
        if avail_w >= sum_min {
            shrink_tier_toward_min(&mut resolved_ws, &min_ws, &tiers, ColTier::Ci, &mut deficit);
        }
    }

    let mut preferred_ws = natural_ws.clone();
    if let Some(stub_override) = manual_row_stub_width {
        let clamped = stub_override.clamp_or_lo(60.0, 600.0);
        resolved_ws[0] = clamped;
        preferred_ws[0] = clamped;
    }
    for c_idx in 0..num_cols {
        if let Some(&col_override) = manual_col_widths.get(&(rs.id.clone(), active_tab_idx, c_idx)) {
            let clamped = col_override.clamp_or_lo(48.0, 600.0);
            resolved_ws[1 + c_idx] = clamped;
            preferred_ws[1 + c_idx] = clamped;
        }
    }
    let preferred_table_width_pt: f32 = preferred_ws.iter().sum();

    let row_stub_w = resolved_ws[0];
    let col_widths = resolved_ws[1..].to_vec();
    let mut col_x_offsets = Vec::with_capacity(num_cols + 1);
    col_x_offsets.push(row_stub_w);
    for &w in &col_widths {
        let next_x = col_x_offsets.last().copied().unwrap_or(row_stub_w) + w;
        col_x_offsets.push(next_x);
    }
    let total_w = col_x_offsets.last().copied().unwrap_or(row_stub_w).max(avail_w);

    let cached_layout = CachedResultTableLayout {
        sheet_id: rs.id.clone(),
        tab_idx: active_tab_idx,
        mutation_seq: app.mutation_seq(),
        row_count: tab.rows.len(),
        col_count: num_cols,
        avail_w_q,
        vis_bucket,
        font_size_q,
        p_fmt,
        sig_figs,
        locale: locale.to_owned(),
        decimal_separator,
        manual_col_widths_rev,
        row_stub_w,
        col_widths: col_widths.clone(),
        col_x_offsets: col_x_offsets.clone(),
        total_w,
        natural_table_width_pt,
        preferred_table_width_pt,
    };
    crate::egui_shell::insert_temp_gc(ui.ctx(), cache_id, cached_layout);
    (row_stub_w, col_widths, col_x_offsets, total_w, natural_table_width_pt)
}

/// Resolve the content-preferred table width (sum of natural column widths with manual overrides
/// applied, before viewport slack expansion or narrow shrinking) for sizing the Results Tier-1 card.
pub(super) fn estimate_result_table_preferred_width_pt(
    ui: &egui::Ui,
    input: &TableLayoutInput<'_>,
    observed_numeric_widths: &mut Option<ObservedNumericColWidths>,
) -> f32 {
    let font_size_q = (input.tokens.metrics.font_ui_body_pt * 10.0).round() as i32;
    let sig_figs = input.rs.analysis.kind.output_significant_digits();
    let p_fmt = input.rs.analysis.p_value_format;
    let locale = input.app.locale.as_str();
    let decimal_separator = input.app.number_preset().decimal_separator;
    let vis_bucket = input.vis_row_start / 64;
    let cache_id = Id::unique(("cb_results_col_layout", input.rs.id.as_str(), input.active_tab_idx));
    if let Some(c) = ui.ctx().data(|d| d.get_temp::<CachedResultTableLayout>(cache_id))
        && c.sheet_id == input.rs.id
        && c.tab_idx == input.active_tab_idx
        && c.mutation_seq == input.app.mutation_seq()
        && c.row_count == input.tab.rows.len()
        && c.col_count == input.num_cols
        && c.vis_bucket == vis_bucket
        && c.font_size_q == font_size_q
        && c.p_fmt == p_fmt
        && c.sig_figs == sig_figs
        && c.locale == locale
        && c.decimal_separator == decimal_separator
        && c.manual_col_widths_rev == input.manual_col_widths_rev
        && observed_numeric_widths.as_ref().is_none_or(|o| {
            c.col_widths.iter().zip(o.col_floors.iter()).enumerate().all(|(col_idx, (&w, &floor))| {
                input.manual_col_widths.contains_key(&(input.rs.id.clone(), input.active_tab_idx, col_idx)) || w + 0.5 >= floor
            })
        })
    {
        return c.preferred_table_width_pt;
    }
    let _ = compute_or_reuse_table_layout(ui, input, observed_numeric_widths);
    ui.ctx().data(|d| d.get_temp::<CachedResultTableLayout>(cache_id)).map_or(input.avail_w, |c| c.preferred_table_width_pt)
}
