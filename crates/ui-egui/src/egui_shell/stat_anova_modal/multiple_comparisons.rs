//! Multiple Comparisons tab and virtualized selected-pairs picker for the One-Way ANOVA modal.

use curvebook_doc::MultiplicityMethod;
use curvebook_math::SafeClamp;

use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, is_reml_mixed_effects_active, r1b_post_hoc_option_enabled, r3_control_column_picker};

use super::super::form_ctx::{FormCtx, RadioItem, StepperRowSpec};
use super::super::stats_modals::multiplicity_term_definition;
use super::super::{PendingUiIntents, StatParamsIntent, UiIntent};
use super::helpers::{column_titles_for_draft, modal_clipped_text, multiplicity_hover_help, post_hoc_banner_name};
use super::{AnovaModalEguiState, SelectedPairsFilterCache, TabRenderCtx};

/// `true` when `method` lives only in the collapsed "More methods" list, so the disclosure must
/// open on reopen and count it as modified.
pub(super) fn is_non_default_secondary_post_hoc_method(method: MultiplicityMethod) -> bool {
    !matches!(
        method,
        MultiplicityMethod::TukeyHsd
            | MultiplicityMethod::Dunnett { .. }
            | MultiplicityMethod::DunnRankSum
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::GamesHowell
            | MultiplicityMethod::BenjaminiHochbergFdr
    )
}

pub(super) fn render_tab_multiple_comparisons(
    form: &mut FormCtx<'_>,
    rc: TabRenderCtx<'_>,
    state: &mut AnovaModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let reml_active = is_reml_mixed_effects_active(rc.ep, rc.doc);
    let mult = &rc.anova.multiplicity;
    let gate = |m: MultiplicityMethod| r1b_post_hoc_option_enabled(rc.ep.assume_gaussian, reml_active, m);
    let tokens = form.tokens;
    let m = tokens.metrics;
    let meta = &mut *form.meta;
    let dunnett_method = MultiplicityMethod::Dunnett { control_column: rc.ep.control_column };

    #[derive(Clone, Copy)]
    enum PostHocPick {
        WidgetClick(&'static str),
        Slug(&'static str),
    }

    super::super::ui_kit::settings_card(form.ui, tokens, Some(tr(rc.locale, "stat_params.tab.multiple_comparisons")), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        let primary_methods: [(&str, PostHocPick, MultiplicityMethod); 7] = [
            ("edit.post_hoc.games_howell", PostHocPick::Slug("games_howell"), MultiplicityMethod::GamesHowell),
            ("edit.post_hoc.tukey", PostHocPick::WidgetClick("edit.post_hoc.tukey"), MultiplicityMethod::TukeyHsd),
            ("edit.post_hoc.dunnett", PostHocPick::WidgetClick("edit.post_hoc.dunnett"), dunnett_method),
            ("edit.post_hoc.holm_bonferroni", PostHocPick::Slug("holm_bonferroni"), MultiplicityMethod::HolmBonferroni),
            ("edit.post_hoc.holm_sidak", PostHocPick::Slug("holm_sidak"), MultiplicityMethod::HolmSidak),
            ("edit.post_hoc.bh", PostHocPick::Slug("bh"), MultiplicityMethod::BenjaminiHochbergFdr),
            ("edit.post_hoc.dunn", PostHocPick::WidgetClick("edit.post_hoc.dunn"), MultiplicityMethod::DunnRankSum),
        ];
        if let Some((_, pick)) = card.radio_two_col(
            primary_methods.into_iter().map(|(wid, pick, method)| {
                RadioItem::new(wid, post_hoc_banner_name(rc.locale, method), (method, pick))
                    .with_enablement(gate(method))
                    .with_tooltip(multiplicity_hover_help(rc.locale, method))
                    .with_definition(multiplicity_term_definition(rc.locale, method))
            }),
            |(method, _)| std::mem::discriminant(&mult.method) == std::mem::discriminant(method),
        ) {
            match pick {
                PostHocPick::WidgetClick(wid) => intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
                PostHocPick::Slug(slug) => intents.push(UiIntent::StatParams(StatParamsIntent::SetMultiplicityMethod { slug: slug.to_owned() })),
            }
        }

        card.ui.add_space(m.space_xs);
        let active_secondary = is_non_default_secondary_post_hoc_method(mult.method).then(|| post_hoc_banner_name(rc.locale, mult.method));
        if card.modal_method_disclosure_with_tooltip(
            "edit.post_hoc.more_toggle",
            tr(rc.locale, "stat_params.post_hoc.more_methods"),
            state.more_post_hoc_open,
            active_secondary,
            "Show additional multiplicity correction methods (Bonferroni, Hochberg, Hommel, \u{0160}\u{00ed}d\u{00e1}k, Scheff\u{00e9}, Fisher LSD, uncorrected, and adaptive FDR).",
        ) {
            state.more_post_hoc_open = !state.more_post_hoc_open;
        }
        if state.more_post_hoc_open {
            card.ui.add_space(m.space_xs);
            card.disclosure_subgroup_title(
                "Classical, Range & Contrast FWER",
                Some("Single-step, step-up, range, and simultaneous-contrast familywise error-rate adjustments."),
                true,
            );
            // R39.15 / I3.5 / V4.12: Compute once when the dialog opens so switching away and back
            // during the same edit session does not make the legacy Newman-Keuls option disappear.
            let include_legacy_nk = state.opened_with_legacy_nk;
            let fwer_secondary: [(&str, &str, MultiplicityMethod); 11] = [
                ("edit.post_hoc.bonferroni", "bonferroni", MultiplicityMethod::Bonferroni),
                ("edit.post_hoc.sidak", "sidak", MultiplicityMethod::Sidak),
                ("edit.post_hoc.hochberg", "hochberg", MultiplicityMethod::Hochberg),
                ("edit.post_hoc.hommel", "hommel", MultiplicityMethod::Hommel),
                ("edit.post_hoc.dunnett_t3", "dunnett_t3", MultiplicityMethod::DunnettT3),
                ("edit.post_hoc.tamhane_t2", "tamhane_t2", MultiplicityMethod::TamhaneT2),
                ("edit.post_hoc.newman_keuls", "newman_keuls", MultiplicityMethod::NewmanKeuls),
                ("edit.post_hoc.duncan", "duncan", MultiplicityMethod::Duncan),
                ("edit.post_hoc.scheffe", "scheffe", MultiplicityMethod::Scheffe),
                ("edit.post_hoc.fisher_lsd", "fisher_lsd", MultiplicityMethod::FisherLsd),
                ("edit.post_hoc.linear_trend", "linear_trend", MultiplicityMethod::LinearTrend),
            ];
            if let Some((_, slug)) = card.radio_two_col(
                fwer_secondary.into_iter().filter(|(_, _, method)| *method != MultiplicityMethod::NewmanKeuls || include_legacy_nk).map(
                    |(wid, slug, method)| {
                        let (label, tooltip): (String, &str) = if method == MultiplicityMethod::NewmanKeuls {
                            (
                                format!("{} (legacy)", post_hoc_banner_name(rc.locale, method)),
                                "Withdrawn from new analyses because Newman\u{2013}Keuls does not control the strong familywise error rate when comparing more than 3 groups. Shown here only because this saved analysis uses it.",
                            )
                        } else {
                            (post_hoc_banner_name(rc.locale, method).to_owned(), multiplicity_hover_help(rc.locale, method))
                        };
                        RadioItem::new(wid, label, (method, slug))
                            .with_enablement(gate(method))
                            .with_tooltip(tooltip)
                            .with_definition(multiplicity_term_definition(rc.locale, method))
                    },
                ),
                |(method, _)| mult.method == *method,
            ) {
                intents.push(UiIntent::StatParams(StatParamsIntent::SetMultiplicityMethod { slug: slug.to_owned() }));
            }

            card.disclosure_subgroup_title(
                "Adaptive FDR & Uncorrected",
                Some("Two-stage adaptive BKY, arbitrary-dependence Benjamini\u{2013}Yekutieli FDR, or unadjusted pairwise tests."),
                false,
            );
            let fdr_secondary: [(&str, &str, MultiplicityMethod); 3] = [
                ("edit.post_hoc.bky", "bky", MultiplicityMethod::TwoStageBkyFdr),
                ("edit.post_hoc.by", "by", MultiplicityMethod::BenjaminiYekutieliFdr),
                ("edit.post_hoc.none", "none", MultiplicityMethod::None),
            ];
            if let Some((_, slug)) = card.radio_two_col(
                fdr_secondary.into_iter().map(|(wid, slug, method)| {
                    RadioItem::new(wid, post_hoc_banner_name(rc.locale, method), (method, slug))
                        .with_enablement(gate(method))
                        .with_tooltip(multiplicity_hover_help(rc.locale, method))
                        .with_definition(multiplicity_term_definition(rc.locale, method))
                }),
                |(method, _)| mult.method == *method,
            ) {
                intents.push(UiIntent::StatParams(StatParamsIntent::SetMultiplicityMethod { slug: slug.to_owned() }));
            }
        }
    });

    form.ui.add_space(m.space_sm);
    super::super::ui_kit::settings_card(form.ui, tokens, Some("Comparison Scope & Threshold"), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        let threshold_txt = crate::grid_view::localize_decimal_str(format!("{:.3}", mult.threshold), rc.locale_preset);
        let threshold_lbl = if mult.method.is_fdr() { "FDR Q" } else { "Familywise Alpha" };
        let step = card.stepper_row(StepperRowSpec::new("edit.mult_threshold", threshold_lbl, &threshold_txt));
        if step != 0 {
            let delta = 0.01 * f64::from(step);
            if mult.method.is_fdr() {
                intents.push(UiIntent::StatParams(StatParamsIntent::StepMultiplicityThreshold { delta }));
            } else {
                // Keep familywise alpha and AnalysisSpec::confidence_level synchronized (CB-1897).
                let next_alpha = (mult.threshold + delta).clamp_or_lo(0.001, 0.50);
                if let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent((1.0 - next_alpha) * 100.0) {
                    intents.push(UiIntent::SetEditParamsConfidence { level });
                } else {
                    intents.push(UiIntent::StatParams(StatParamsIntent::StepMultiplicityThreshold { delta }));
                }
            }
        }

        // Under Mixed-Effects REML, keep the checkbox enabled if compare-against-control was already active
        // (preserved as Bonferroni + control_column on REML switch, `CB-1936`); otherwise gate via Dunnett
        // so all-pairs REML preserves the existing R1b disabled contract (`graph_and_app_modals.rs:573`).
        let cmp_ctrl_en = if reml_active && rc.ep.compare_against_control { gate(MultiplicityMethod::Bonferroni) } else { gate(dunnett_method) };
        if card.modal_checkbox(
            "edit.compare_against_control",
            "Compare all groups against a designated control column",
            rc.ep.compare_against_control,
            &cmp_ctrl_en,
        ) {
            intents.push(UiIntent::StatParams(StatParamsIntent::SetCompareAgainstControl { enabled: !rc.ep.compare_against_control }));
        }

        let ctrl_en = r3_control_column_picker(rc.ep.compare_against_control, mult.method);
        let titles = column_titles_for_draft(rc.doc, rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()));
        let ctrl_name = titles.get(rc.ep.control_column).cloned().unwrap_or_else(|| format!("Col {}", rc.ep.control_column + 1));
        let ctrl_lbl = format!("Control Column: {ctrl_name} (col {})", rc.ep.control_column + 1);
        if card.modal_seg_btn("edit.control_column", &ctrl_lbl, ctrl_en.enabled, &ctrl_en) {
            intents.push(UiIntent::StatParams(StatParamsIntent::CycleControlColumn));
        }

        let sel_pairs_active = mult.selected_pairs.is_some();
        let sel_pairs_en = if titles.len() >= 2 {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled("Selected-pairs comparisons require at least two columns.")
        };
        if card.modal_checkbox("edit.compare_selected_pairs", "Compare only selected pairs of columns", sel_pairs_active, &sel_pairs_en) {
            intents.push(UiIntent::StatParams(StatParamsIntent::SetCompareSelectedPairs { enabled: !sel_pairs_active }));
        }
        if let Some(chosen) = mult.selected_pairs.as_deref() {
            let active_cols: Vec<usize> = match rc.ep.draft.as_ref().map(|d| d.selected_data_sets.as_slice()) {
                Some(sel) if !sel.is_empty() => sel.iter().copied().filter(|&i| i < titles.len()).collect(),
                _ => (0..titles.len()).collect(),
            };
            let total_pairs = active_cols.len().saturating_mul(active_cols.len().saturating_sub(1)) / 2;
            if total_pairs > 15 {
                card.ui.label(
                    egui::RichText::new(format!("Selected {} of {total_pairs} column pairs:", chosen.len())).small().color(card.tokens.text_muted),
                );
                card.horizontal(|row| {
                    row.ui.label(egui::RichText::new("Filter pairs:").small().color(row.tokens.text_muted));
                    let edit_w = (row.ui.available_width() - if state.selected_pairs_filter.is_empty() { 4.0 } else { 56.0 }).max(96.0);
                    let resp = super::super::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                        ui.add_sized(
                            [edit_w, row.tokens.metrics.min_hit_target_pt],
                            super::super::ui_kit::singleline_text_edit(&mut state.selected_pairs_filter)
                                .id_salt("edit.selected_pairs.filter")
                                .hint_text("Filter column names..."),
                        )
                    });
                    row.record_input(&resp, "edit.selected_pairs.filter", "Filter pairs", &state.selected_pairs_filter, true);
                    if !state.selected_pairs_filter.is_empty()
                        && row.modal_seg_btn("edit.selected_pairs.filter_clear", "Clear", false, &ControlEnablement::enabled())
                    {
                        state.selected_pairs_filter.clear();
                        state.selected_pairs_cache = None;
                    }
                });
            } else if !state.selected_pairs_filter.is_empty() {
                state.selected_pairs_filter.clear();
                state.selected_pairs_cache = None;
            }

            let needle = state.selected_pairs_filter.trim().to_lowercase();
            let filtered_pairs_active = total_pairs > 15 && !needle.is_empty();
            let pair_count = if filtered_pairs_active {
                let fp = titles_fingerprint(&titles, &active_cols);
                ensure_filtered_pairs_cache(state, &needle, &active_cols, &titles, fp).len()
            } else {
                total_pairs
            };

            const PAIRS_PER_ROW: usize = 2;
            const ROW_H: f32 = 28.0;
            let num_rows = pair_count.div_ceil(PAIRS_PER_ROW);
            let chosen_lookup: Option<std::collections::HashSet<(usize, usize)>> =
                (chosen.len() > 16).then(|| chosen.iter().map(|&(a, b)| (a.min(b), a.max(b))).collect());
            let is_pair_chosen = |col_a: usize, col_b: usize| -> bool {
                let key = (col_a.min(col_b), col_a.max(col_b));
                match &chosen_lookup {
                    Some(set) => set.contains(&key),
                    None => chosen.iter().any(|&(x, y)| (x == col_a && y == col_b) || (x == col_b && y == col_a)),
                }
            };

            if pair_count == 0 {
                card.ui.label(
                    egui::RichText::new(if total_pairs == 0 {
                        "Need at least 2 selected data columns to form pairs."
                    } else {
                        "No column pairs match the current filter."
                    })
                    .small()
                    .color(card.tokens.text_muted),
                );
            } else {
                let card_tokens = card.tokens;
                let card_meta = &mut *card.meta;
                egui::ScrollArea::vertical()
                    .id_salt(("edit_selected_pairs_scroll", active_cols.len()))
                    .max_height(if total_pairs > 15 { 132.0 } else { 200.0 })
                    .auto_shrink([false, true])
                    .show_rows(card.ui, ROW_H, num_rows, |ui, row_range| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for row_idx in row_range {
                            let start = row_idx.saturating_mul(PAIRS_PER_ROW);
                            let end = (start + PAIRS_PER_ROW).min(pair_count);
                            ui.horizontal(|ui| {
                                let slot_w = ((ui.available_width() - 6.0) / PAIRS_PER_ROW as f32).max(80.0);
                                for idx in start..end {
                                    let pair = if filtered_pairs_active {
                                        state.selected_pairs_cache.as_ref().and_then(|c| c.pairs.get(idx).copied())
                                    } else {
                                        pair_positions_at(active_cols.len(), idx)
                                            .and_then(|(pos_a, pos_b)| Some((*active_cols.get(pos_a)?, *active_cols.get(pos_b)?)))
                                    };
                                    let Some((col_a, col_b)) = pair else {
                                        continue;
                                    };
                                    let is_chosen = is_pair_chosen(col_a, col_b);
                                    let lbl_a = titles.get(col_a).map_or("Col", String::as_str);
                                    let lbl_b = titles.get(col_b).map_or("Col", String::as_str);
                                    let chip_lbl = format!("{lbl_a} vs. {lbl_b}");
                                    let wid = format!("edit.selected_pair.{col_a}.{col_b}");
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(slot_w, card_tokens.metrics.min_hit_target_pt),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let mut slot = FormCtx::modal(ui, card_tokens, card_meta);
                                            if slot.modal_seg_btn(&wid, &chip_lbl, is_chosen, &ControlEnablement::enabled()) {
                                                intents.push(UiIntent::StatParams(StatParamsIntent::ToggleSelectedPair { a: col_a, b: col_b }));
                                            }
                                        },
                                    );
                                }
                            });
                        }
                    });
            }
        }

        if card.modal_checkbox(
            "edit.mult_report_ci",
            "Compute confidence intervals for pairwise differences",
            mult.report_confidence_intervals,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::StatParams(StatParamsIntent::ToggleMultiplicityReportCi));
        }
    });

    form.ui.add_space(m.space_md);
    super::super::ui_kit::settings_card(form.ui, tokens, Some(tr(rc.locale, "stat_params.section.cld_compat")), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        let cld_msg = cld_status_message(mult.method);
        modal_clipped_text(&mut card, "edit.mc.cld_status", "label", cld_msg, 11.5, tokens.text_muted, true);
    });
}

fn cld_status_message(method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::TukeyHsd
        | MultiplicityMethod::Bonferroni
        | MultiplicityMethod::HolmBonferroni
        | MultiplicityMethod::Hochberg
        | MultiplicityMethod::Hommel
        | MultiplicityMethod::Sidak
        | MultiplicityMethod::HolmSidak
        | MultiplicityMethod::GamesHowell
        | MultiplicityMethod::DunnRankSum
        | MultiplicityMethod::FisherLsd
        | MultiplicityMethod::NewmanKeuls
        | MultiplicityMethod::Duncan
        | MultiplicityMethod::Scheffe
        | MultiplicityMethod::DunnettT3
        | MultiplicityMethod::TamhaneT2 => "CLD supported: compact grouping letters (a, b, c) connect non-significantly different groups.",
        MultiplicityMethod::Dunnett { .. } | MultiplicityMethod::LinearTrend => {
            "CLD not applicable: Dunnett/Trend compare groups against a reference or linear contrast."
        }
        MultiplicityMethod::BenjaminiHochbergFdr | MultiplicityMethod::TwoStageBkyFdr | MultiplicityMethod::BenjaminiYekutieliFdr => {
            "CLD advisory: FDR-adjusted discovery thresholds do not define transitive equivalence letters."
        }
        MultiplicityMethod::None => "CLD inactive: select an all-pairwise FWER post-hoc test to generate letter groupings.",
    }
}

pub(super) fn pair_positions_at(m: usize, pair_idx: usize) -> Option<(usize, usize)> {
    let total = m.saturating_mul(m.saturating_sub(1)) / 2;
    if m < 2 || pair_idx >= total {
        return None;
    }
    let prefix = |pos_a: usize| -> usize { pos_a.saturating_mul(m.saturating_mul(2).saturating_sub(1 + pos_a)) / 2 };
    let mut lo = 0usize;
    let mut hi = m - 1;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if prefix(mid) <= pair_idx {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let start = prefix(lo);
    let pos_b = lo + 1 + (pair_idx - start);
    Some((lo, pos_b))
}

fn titles_fingerprint(titles: &[String], active_cols: &[usize]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    active_cols.len().hash(&mut h);
    for &c in active_cols {
        titles.get(c).hash(&mut h);
    }
    h.finish()
}

fn ensure_filtered_pairs_cache<'a>(
    state: &'a mut AnovaModalEguiState,
    needle: &str,
    active_cols: &[usize],
    titles: &[String],
    fingerprint: u64,
) -> &'a [(usize, usize)] {
    let cache_valid = state
        .selected_pairs_cache
        .as_ref()
        .is_some_and(|c| c.filter_lower == needle && c.titles_fingerprint == fingerprint && c.active_cols.as_slice() == active_cols);
    if !cache_valid {
        let titles_lower: Vec<String> = active_cols.iter().map(|&col| titles.get(col).map_or("col", String::as_str).to_lowercase()).collect();
        let col_matches: Vec<bool> = titles_lower.iter().map(|t| t.contains(needle)).collect();
        let may_cross_sep = needle.chars().any(|c| matches!(c, ' ' | 'v' | 's' | '.'));
        let mut pairs = Vec::new();
        if !may_cross_sep {
            let matching_positions: Vec<usize> = col_matches.iter().enumerate().filter_map(|(i, &m)| m.then_some(i)).collect();
            for (pos_a, &col_a) in active_cols.iter().enumerate() {
                if col_matches[pos_a] {
                    pairs.extend(active_cols.iter().skip(pos_a + 1).map(|&col_b| (col_a, col_b)));
                } else {
                    let start_m = matching_positions.partition_point(|&pos_b| pos_b <= pos_a);
                    pairs.extend(matching_positions[start_m..].iter().map(|&pos_b| (col_a, active_cols[pos_b])));
                }
            }
        } else {
            let mut scratch = String::with_capacity(64);
            for (pos_a, &col_a) in active_cols.iter().enumerate() {
                let la = &titles_lower[pos_a];
                for (offset, &col_b) in active_cols.iter().skip(pos_a + 1).enumerate() {
                    let pos_b = pos_a + 1 + offset;
                    if col_matches[pos_a] || col_matches[pos_b] {
                        pairs.push((col_a, col_b));
                        continue;
                    }
                    scratch.clear();
                    scratch.push_str(la);
                    scratch.push_str(" vs. ");
                    scratch.push_str(&titles_lower[pos_b]);
                    if scratch.contains(needle) {
                        pairs.push((col_a, col_b));
                    }
                }
            }
        }
        state.selected_pairs_cache = Some(SelectedPairsFilterCache {
            filter_lower: needle.to_owned(),
            active_cols: active_cols.to_vec(),
            titles_fingerprint: fingerprint,
            pairs,
        });
    }
    state.selected_pairs_cache.as_ref().map_or(&[], |c| c.pairs.as_slice())
}
