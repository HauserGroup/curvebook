//! Factorial ANOVA design, repeated-measures, and comparison-family controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode, MultiplicityMethod, SumOfSquaresType, TableArchetype,
};
use curvebook_math::SafeClamp;
use egui::Ui;
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{EditAnalysisParametersState, toggle_sorted_col};
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec, SegmentItem, edit_analysis_draft};
use crate::egui_shell::ui_kit::{WidgetMetaSpec, record_widget};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};

use super::StatsModalsEguiState;
pub(super) use super::factorial_three_way::{factorial_rm_enablements, render_factorial_three_way_rm_controls};
use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};
use super::linear_regression::render_numeric_field_errors;
use super::term_glossary::sum_of_squares_definition;

pub(super) fn render_factorial_anova_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ep: &EditAnalysisParametersState,
    spec: &AnalysisSpec,
    state: &mut super::StatsModalsEguiState,
) {
    let AnalysisKind::FactorialAnova(f) = &spec.kind else {
        return;
    };
    let doc = rcx.app.document();
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let paired_en =
        state.predicate_cache.paired_or_matched_allowed(rcx.app.mutation_seq(), doc, spec.source_sheet_id.as_ref(), &spec.selected_data_sets);
    let mut form = FormCtx::modal(ui, tokens, meta);

    if form.modal_checkbox("edit.paired_or_matched", tr(tokens.locale, "stat_params.label.paired_matched"), ep.paired_or_matched, &paired_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.paired_or_matched") });
    }
    super::factorial_three_way::render_factorial_three_way_design_controls(&mut form, doc, spec, f, ep.pending_create, intents);
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        "Factorial & Sum of Squares Structure",
        "Choose main-effects vs. interaction terms and Type I or Type III sum-of-squares decomposition for unbalanced designs.",
    );
    let locale = tokens.locale;
    if let Some(ss_type) = form.segmented_row([
        SegmentItem::new("edit.fac.ss_type_iii", "Type III SS (Marginal)", SumOfSquaresType::TypeIII, f.ss_type == SumOfSquaresType::TypeIII)
            .with_definition(sum_of_squares_definition(locale, SumOfSquaresType::TypeIII)),
        SegmentItem::new("edit.fac.ss_type_i", "Type I SS (Sequential)", SumOfSquaresType::TypeI, f.ss_type == SumOfSquaresType::TypeI)
            .with_definition(sum_of_squares_definition(locale, SumOfSquaresType::TypeI)),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.ss_type = ss_type;
            }
        });
    }
    form.ui.add_space(4.0);
    let is_two_way_grouped = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| resolve_source_data_sheet(doc, src))
        .is_some_and(|ds| matches!(ds.archetype, TableArchetype::Grouped(_)))
        && !f.three_way;
    let ord3_en = if is_two_way_grouped {
        ControlEnablement::disabled("Three-way interactions require a 3-way or multi-factor design with at least 3 factors.")
    } else {
        ControlEnablement::enabled()
    };
    if let Some(ord) = form.segmented_row([
        SegmentItem::new("edit.fac.order.1", "Main effects only", 1usize, f.max_interaction_order == 1),
        SegmentItem::new("edit.fac.order.2", "Up to 2-way interactions", 2, f.max_interaction_order == 2),
        SegmentItem::new("edit.fac.order.3", "Up to 3-way interactions", 3, f.max_interaction_order == 3).with_enablement(ord3_en),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.max_interaction_order = ord;
            }
        });
    }
    if form.modal_checkbox(
        "edit.compute_effect_sizes",
        "Report eta-squared & partial eta-squared",
        f.compute_effect_sizes,
        &ControlEnablement::enabled(),
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.compute_effect_sizes = !f.compute_effect_sizes;
            }
        });
    }
    if is_two_way_grouped
        && let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src))
        && let TableArchetype::Grouped(grouped) = &ds.archetype
    {
        render_two_way_factor_name_inputs(&mut form, ds.id.as_str(), grouped, state);
    }
    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src))
        && let TableArchetype::MultipleVariables(mv) = &ds.archetype
    {
        form.ui.add_space(4.0);
        form.section_title_with_tooltip(
            "Outcome (Y) & Categorical Factors",
            "Assign the continuous outcome column and the categorical grouping factors for the factorial model.",
        );
        let tokens = form.tokens;
        let meta = &mut *form.meta;
        egui::Grid::new("edit_fac_mv_grid").num_columns(3).spacing([8.0, 4.0]).show(form.ui, |grid_ui| {
            let mut grid_form = FormCtx::modal(grid_ui, tokens, meta);
            // A factor column stays while the control group or pairs are levels of it.
            let locked = f
                .control_factor
                .or_else(|| curvebook_stats::anova::resolve_reference_factor(&ds.archetype, &spec.selected_data_sets, f))
                .filter(|_| f.names_levels());
            let pinned =
                curvebook_doc::FactorialAnovaSpec { control_factor: locked.or(f.control_factor), preselected_pairs: Vec::new(), ..f.clone() };
            for (idx, var) in mv.variables.iter().enumerate() {
                let is_locked = locked.and_then(|factor| f.multifactor_columns.get(factor)) == Some(&idx);
                let change_en = if is_locked {
                    ControlEnablement::disabled(tr(tokens.locale, "stat_params.fac.reference_blocks_change"))
                } else {
                    ControlEnablement::enabled()
                };
                grid_form.horizontal(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    if row.modal_seg_btn(&format!("edit.fac.resp.{idx}"), "Y", f.response_column == Some(idx), &change_en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                fa.response_column = Some(idx);
                                set_factor_columns(fa, &pinned, f.multifactor_columns.iter().copied().filter(|&c| c != idx).collect());
                                if fa.three_way && fa.multifactor_columns.len() != 3 {
                                    fa.set_three_way(false, false);
                                }
                            }
                        });
                    }
                    let fac_en = if f.response_column == Some(idx) {
                        ControlEnablement::disabled("Outcome column cannot also be a factor.")
                    } else {
                        change_en
                    };
                    if row.modal_seg_btn(&format!("edit.fac.col.{idx}"), "Fac", f.multifactor_columns.contains(&idx), &fac_en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                let mut factors = f.multifactor_columns.clone();
                                toggle_sorted_col(&mut factors, idx);
                                set_factor_columns(fa, &pinned, factors);
                                if fa.three_way && fa.multifactor_columns.len() != 3 {
                                    fa.set_three_way(false, false);
                                }
                            }
                        });
                    }
                });
                if idx % 3 == 2 {
                    grid_form.ui.end_row();
                }
            }
        });
    }
    form.ui.add_space(6.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

/// Render editable row- and column-factor name inputs (`EW-A08`) staged in `state` and applied
/// via `table.setTitles` only when the user clicks OK/Apply (`I5.3`, `U11`).
pub(super) fn render_two_way_factor_name_inputs(
    form: &mut FormCtx<'_>,
    sheet_id: &str,
    grouped: &curvebook_doc::GroupedTable,
    state: &mut StatsModalsEguiState,
) {
    let locale = form.tokens.locale;
    let open_generation = state.open_generation;
    let fields: [(&str, &str, &str, &str, bool); 2] = [
        ("edit.fac.row_factor_title", "edit_fac_row_factor_title", tr(locale, "stat_params.fac.row_factor"), grouped.row_factor_title.as_str(), true),
        (
            "edit.fac.col_factor_title",
            "edit_fac_col_factor_title",
            tr(locale, "stat_params.fac.column_factor"),
            grouped.column_factor_title.as_str(),
            false,
        ),
    ];
    form.ui.add_space(4.0);
    let tokens = form.tokens;
    let meta = &mut *form.meta;
    egui::Grid::new("edit_fac_grouped_factor_names").num_columns(2).spacing([8.0, 4.0]).show(form.ui, |grid_ui| {
        let mut grid_form = FormCtx::modal(grid_ui, tokens, meta);
        for (widget_id, salt, label, current, is_row) in fields {
            grid_form.ui.label(label);
            let pending_slot = if is_row { &mut state.fac_pending_row_title } else { &mut state.fac_pending_col_title };
            let effective = pending_slot.as_ref().filter(|(sid, _)| sid == sheet_id).map_or(current, |(_, title)| title.as_str());
            let draft_id = egui::Id::unique((salt, sheet_id, open_generation));
            crate::egui_shell::keep_alive_temp::<String>(grid_form.ui.ctx(), draft_id);
            let mut draft: String = grid_form.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| effective.to_owned());
            let resp = crate::egui_shell::ui_kit::input_border_scope(grid_form.ui, grid_form.tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text(label).desired_width(180.0))
            });
            let acc_label = label.to_owned();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, acc_label.clone()));
            grid_form.record_visible(
                &resp,
                crate::egui_shell::FrameInspectEntryInput::new(widget_id, "textbox", label).value(Some(serde_json::json!(draft))),
            );
            if resp.changed() {
                grid_form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
                let trimmed = draft.trim();
                if trimmed != current.trim() {
                    *pending_slot = Some((sheet_id.to_owned(), trimmed.to_owned()));
                } else if pending_slot.as_ref().is_some_and(|(sid, _)| sid == sheet_id) {
                    *pending_slot = None;
                }
            } else if !resp.has_focus() && !resp.lost_focus() && draft != effective {
                draft = effective.to_owned();
                grid_form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            }
            grid_form.ui.end_row();
        }
    });
    let has_pending = state.fac_pending_row_title.as_ref().is_some_and(|(sid, _)| sid == sheet_id)
        || state.fac_pending_col_title.as_ref().is_some_and(|(sid, _)| sid == sheet_id);
    if has_pending {
        form.ui.add_space(2.0);
        form.ui.label(egui::RichText::new("Renames the factor on the data table when you click OK.").small().color(tokens.text_muted));
    }
}

/// Give `fa` other factor columns, keeping the control or pairs of `pinned` on their factor.
///
/// Preselected cells belong to the previous design and are cleared.
pub(super) fn set_factor_columns(fa: &mut FactorialAnovaSpec, pinned: &FactorialAnovaSpec, factors: Vec<usize>) {
    if factors == fa.multifactor_columns {
        return;
    }
    if let Some(moved) = pinned.with_factor_columns(factors) {
        fa.multifactor_columns = moved.multifactor_columns;
        fa.control_factor = moved.control_factor;
        fa.preselected_pairs.clear();
    }
}

/// Render the `fit_reml_on_missing` toggle inside the Factorial ANOVA Repeated-Measures tab (`R34.13`).
pub(super) fn render_factorial_reml_on_missing(
    form: &mut FormCtx<'_>,
    spec: &AnalysisSpec,
    f: &FactorialAnovaSpec,
    rm_ctrl_en: &ControlEnablement,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    if form.modal_checkbox("edit.fac.fit_reml_on_missing", tr(locale, "stat_params.fac.fit_reml_on_missing"), f.fit_reml_on_missing, rm_ctrl_en) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FactorialAnova(fa) = kind {
                fa.fit_reml_on_missing = !f.fit_reml_on_missing;
            }
        });
    }
}

/// Synchronize Factorial ANOVA Comparisons-tab validation errors regardless of which tab is visible.
pub(super) fn sync_factorial_comparison_errors(f: &FactorialAnovaSpec, locale: &str, state: &mut StatsModalsEguiState) {
    let is_preselected = f.comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs;
    let is_dunnett = matches!(f.multiplicity.method, MultiplicityMethod::Dunnett { .. });
    let family_supported = curvebook_stats::anova::factorial_family_mode_is_supported(f.comparison_family_mode, &f.multiplicity);
    if family_supported || (is_preselected && is_dunnett) {
        state.numeric_field_errors.remove("edit.fac.comparison_family_mode");
    } else {
        state
            .numeric_field_errors
            .insert(String::from("edit.fac.comparison_family_mode"), String::from(tr(locale, "stat_params.fac.family_conflict")));
    }
    if is_preselected {
        let has_valid_pairs = !f.preselected_pairs.is_empty() && f.preselected_pairs.iter().all(|&(a, b)| a != b);
        if is_dunnett && f.multiplicity.method != MultiplicityMethod::None {
            state
                .numeric_field_errors
                .insert(String::from("edit.fac.preselected_pairs"), String::from(tr(locale, "stat_params.fac.preselected_dunnett_conflict")));
        } else if f.multiplicity.method != MultiplicityMethod::None && !has_valid_pairs {
            state
                .numeric_field_errors
                .insert(String::from("edit.fac.preselected_pairs"), String::from(tr(locale, "stat_params.fac.preselected_empty")));
        } else {
            state.numeric_field_errors.remove("edit.fac.preselected_pairs");
        }
    } else {
        state.numeric_field_errors.remove("edit.fac.preselected_pairs");
    }
}

const ALL_FAMILY_MODES: [FactorialComparisonFamilyMode; 6] = [
    FactorialComparisonFamilyMode::Standard,
    FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
    FactorialComparisonFamilyMode::PerSliceFamilies,
    FactorialComparisonFamilyMode::TwoFactorFamilies,
    FactorialComparisonFamilyMode::SingleGrandFamily,
    FactorialComparisonFamilyMode::PreselectedPairs,
];

fn family_mode_label(locale: &str, mode: FactorialComparisonFamilyMode) -> &'static str {
    match mode {
        FactorialComparisonFamilyMode::Standard => tr(locale, "stat_params.fac.family.standard"),
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => tr(locale, "stat_params.fac.family.one_factor_diff"),
        FactorialComparisonFamilyMode::PerSliceFamilies => tr(locale, "stat_params.fac.family.per_slice"),
        FactorialComparisonFamilyMode::TwoFactorFamilies => tr(locale, "stat_params.fac.family.two_factor"),
        FactorialComparisonFamilyMode::SingleGrandFamily => tr(locale, "stat_params.fac.family.grand"),
        FactorialComparisonFamilyMode::PreselectedPairs => tr(locale, "stat_params.fac.family.preselected"),
    }
}

const fn family_mode_slug(mode: FactorialComparisonFamilyMode) -> &'static str {
    match mode {
        FactorialComparisonFamilyMode::Standard => "standard",
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => "one_factor_diff",
        FactorialComparisonFamilyMode::PerSliceFamilies => "per_slice",
        FactorialComparisonFamilyMode::TwoFactorFamilies => "two_factor",
        FactorialComparisonFamilyMode::SingleGrandFamily => "grand",
        FactorialComparisonFamilyMode::PreselectedPairs => "preselected",
    }
}

pub(super) fn record_mv_dropdown_popup(row: &mut FormCtx<'_>, popup_resp: Option<&egui::Response>, popup_wid: &str, label: &str) {
    if let Some(resp) = popup_resp {
        let popup_rect = resp.rect;
        let clipped = if row.meta.viewport_rect.is_positive() { row.meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
        if clipped.is_positive() {
            let owned = label.to_owned();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, owned.clone()));
            row.meta.record(FrameInspectNodeMeta {
                egui_id: resp.id,
                accesskit_id: resp.id.accesskit_id(),
                widget_id: popup_wid.to_owned(),
                role: String::from("listbox"),
                label: label.to_owned(),
                command_id: None,
                value: Some(json!(true)),
                enabled: true,
                disabled_reason: None,
                unclipped_rect: popup_rect,
                clipped_rect: clipped,
                z_layer: ZLayer::DropdownMenu,
                ellipsized: false,
                full_label: None,
                action_rank: None,
            });
        }
    }
}

/// Render Factorial ANOVA `comparison_family_mode` and `preselected_pairs` controls inside the Comparisons tab (`R34.13`).
pub(super) fn render_factorial_comparison_family_controls(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let AnalysisKind::FactorialAnova(f) = &spec.kind else {
        state.numeric_field_errors.remove("edit.fac.preselected_pairs");
        state.numeric_field_errors.remove("edit.fac.comparison_family_mode");
        return;
    };
    let locale = tokens.locale;
    let m = tokens.metrics;
    ui.add_space(m.space_lg);
    crate::egui_shell::ui_kit::settings_card(ui, tokens, Some(tr(locale, "stat_params.fac.family_mode_title")), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        form.ui.label(egui::RichText::new(tr(locale, "stat_params.fac.family_mode_tooltip")).small().color(tokens.text_muted));
        form.ui.add_space(m.space_xs);

        let cur_label = family_mode_label(locale, f.comparison_family_mode);
        let mut picked_mode: Option<FactorialComparisonFamilyMode> = None;
        form.horizontal(|row| {
            let drop_w = (row.ui.available_width() - 8.0).clamp_or_lo(200.0, 340.0);
            let cb = dropdown("edit_fac_comparison_family_mode", cur_label)
                .width(drop_w)
                .emphasized_border(true)
                .accessible_name(format!("{}: {cur_label}", tr(locale, "stat_params.fac.family_mode_title")))
                .show_ui(row.ui, |ui| {
                    for &mode in &ALL_FAMILY_MODES {
                        let lbl = family_mode_label(locale, mode);
                        let is_sel = f.comparison_family_mode == mode;
                        let supported = curvebook_stats::anova::factorial_family_mode_is_supported(mode, &f.multiplicity);
                        let reason = (!supported).then(|| tr(locale, "stat_params.fac.family_conflict"));
                        let mut resp = ui.add_enabled(supported, egui::Button::selectable(is_sel, lbl));
                        if let Some(reason) = reason {
                            resp = crate::egui_shell::ui_kit::show_tooltip(
                                &resp,
                                tokens,
                                crate::egui_shell::ui_kit::TooltipSpec::new(lbl).with_disabled_reason(reason),
                            );
                        }
                        let wid = format!("edit.fac.family.{}", family_mode_slug(mode));
                        record_widget(
                            ui,
                            row.meta,
                            &resp,
                            WidgetMetaSpec {
                                value: Some(json!(is_sel)),
                                enabled: supported,
                                disabled_reason: reason,
                                ..WidgetMetaSpec::new(&wid, "option", lbl, ZLayer::DropdownMenu)
                            },
                        );
                        if supported && resp.clicked() {
                            picked_mode = Some(mode);
                        }
                    }
                });
            record_mv_dropdown_popup(
                row,
                cb.popup_response.as_ref(),
                "popup.edit_fac_comparison_family_mode",
                tr(locale, "stat_params.fac.family_mode_title"),
            );
            record_widget(
                row.ui,
                row.meta,
                &cb.response,
                WidgetMetaSpec {
                    value: Some(json!(cur_label)),
                    ellipsized: cb.ellipsized,
                    full_label: cb.ellipsized.then_some(cur_label),
                    ..WidgetMetaSpec::new("edit.fac.comparison_family_mode", "combobox", cur_label, row.z_layer)
                },
            );
        });
        let is_preselected = f.comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs;
        let cell_labels = if is_preselected || picked_mode == Some(FactorialComparisonFamilyMode::PreselectedPairs) {
            state.predicate_cache.factorial_cells(app.mutation_seq(), app.document(), spec, f)
        } else {
            std::sync::Arc::from([])
        };
        let first_pair = match &cell_labels[..] {
            [(a, _), (b, _), ..] => Some((*a, *b)),
            _ => None,
        };
        if let Some(mode) = picked_mode {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FactorialAnova(fa) = kind {
                    fa.comparison_family_mode = mode;
                    if mode == FactorialComparisonFamilyMode::PreselectedPairs && fa.preselected_pairs.is_empty() {
                        fa.preselected_pairs.extend(first_pair);
                    }
                }
            });
        }

        sync_factorial_comparison_errors(f, locale, state);
        render_numeric_field_errors(&mut form, state, &["edit.fac.comparison_family_mode"]);
        if is_preselected {
            let source_ds = spec.source_sheet_id.as_ref().and_then(|id| app.document().resolve_source_data_sheet(id));
            let label_for_cell = |flat_idx: usize| -> String {
                cell_labels
                    .iter()
                    .find(|(ci, _)| *ci == flat_idx)
                    .map(|(_, lbl)| lbl.clone())
                    .or_else(|| {
                        source_ds.and_then(|ds| {
                            curvebook_stats::anova::factorial_cell_label(&ds.archetype, &spec.selected_data_sets, f, &spec.level_numbering, flat_idx)
                        })
                    })
                    .unwrap_or_else(|| format!("Cell {}", flat_idx + 1))
            };
            form.ui.add_space(m.space_sm);
            form.section_title_with_tooltip(tr(locale, "stat_params.fac.preselected_title"), tr(locale, "stat_params.fac.family_mode_tooltip"));

            let mut remove_idx: Option<usize> = None;
            for (idx, &(cell_a, cell_b)) in f.preselected_pairs.iter().enumerate() {
                let mut next_a: Option<usize> = None;
                let mut next_b: Option<usize> = None;
                let lbl_a = label_for_cell(cell_a);
                let lbl_b = label_for_cell(cell_b);
                form.horizontal_wrapped(|row| {
                    let cb_a = dropdown(format!("edit_fac_presel_a_{idx}"), &lbl_a)
                        .width(150.0)
                        .emphasized_border(true)
                        .accessible_name(format!("Pair {} Cell A: {lbl_a}", idx + 1))
                        .show_ui(row.ui, |ui| {
                            for (ci, clbl) in cell_labels.iter() {
                                let is_sel = cell_a == *ci;
                                let resp = ui.add(egui::Button::selectable(is_sel, clbl));
                                let opt_wid = format!("edit.fac.preselected.{idx}.a.{ci}");
                                record_widget(
                                    ui,
                                    row.meta,
                                    &resp,
                                    WidgetMetaSpec {
                                        value: Some(json!(is_sel)),
                                        ..WidgetMetaSpec::new(&opt_wid, "option", clbl, ZLayer::DropdownMenu)
                                    },
                                );
                                if resp.clicked() {
                                    next_a = Some(*ci);
                                }
                            }
                        });
                    record_mv_dropdown_popup(row, cb_a.popup_response.as_ref(), &format!("popup.edit_fac_presel_a_{idx}"), "Cell A");
                    record_widget(
                        row.ui,
                        row.meta,
                        &cb_a.response,
                        WidgetMetaSpec {
                            value: Some(json!(lbl_a)),
                            ellipsized: cb_a.ellipsized,
                            full_label: cb_a.ellipsized.then_some(lbl_a.as_str()),
                            ..WidgetMetaSpec::new(&format!("edit.fac.preselected.{idx}.a"), "combobox", &lbl_a, row.z_layer)
                        },
                    );

                    row.ui.label("vs");

                    let cb_b = dropdown(format!("edit_fac_presel_b_{idx}"), &lbl_b)
                        .width(150.0)
                        .emphasized_border(true)
                        .accessible_name(format!("Pair {} Cell B: {lbl_b}", idx + 1))
                        .show_ui(row.ui, |ui| {
                            for (ci, clbl) in cell_labels.iter() {
                                let is_sel = cell_b == *ci;
                                let resp = ui.add(egui::Button::selectable(is_sel, clbl));
                                let opt_wid = format!("edit.fac.preselected.{idx}.b.{ci}");
                                record_widget(
                                    ui,
                                    row.meta,
                                    &resp,
                                    WidgetMetaSpec {
                                        value: Some(json!(is_sel)),
                                        ..WidgetMetaSpec::new(&opt_wid, "option", clbl, ZLayer::DropdownMenu)
                                    },
                                );
                                if resp.clicked() {
                                    next_b = Some(*ci);
                                }
                            }
                        });
                    record_mv_dropdown_popup(row, cb_b.popup_response.as_ref(), &format!("popup.edit_fac_presel_b_{idx}"), "Cell B");
                    record_widget(
                        row.ui,
                        row.meta,
                        &cb_b.response,
                        WidgetMetaSpec {
                            value: Some(json!(lbl_b)),
                            ellipsized: cb_b.ellipsized,
                            full_label: cb_b.ellipsized.then_some(lbl_b.as_str()),
                            ..WidgetMetaSpec::new(&format!("edit.fac.preselected.{idx}.b"), "combobox", &lbl_b, row.z_layer)
                        },
                    );

                    let rm_wid = format!("edit.fac.preselected.{idx}.remove");
                    if row
                        .modal_button(ModalButtonSpec {
                            widget_id: &rm_wid,
                            label: tr(locale, "stat_params.fac.preselected_remove"),
                            command_id: None,
                            selected: false,
                            primary: false,
                            enabled: true,
                            disabled_reason: None,
                            ranked: false,
                        })
                        .clicked()
                    {
                        remove_idx = Some(idx);
                    }
                });
                if next_a.is_some() || next_b.is_some() {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::FactorialAnova(fa) = kind
                            && let Some(pair) = fa.preselected_pairs.get_mut(idx)
                        {
                            if let Some(a) = next_a {
                                pair.0 = a;
                            }
                            if let Some(b) = next_b {
                                pair.1 = b;
                            }
                        }
                    });
                }
            }

            if let Some(rm) = remove_idx {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        let _ = fa.preselected_pairs.try_remove(rm);
                    }
                });
            }

            if form
                .modal_button(ModalButtonSpec {
                    widget_id: "edit.fac.preselected.add",
                    label: tr(locale, "stat_params.fac.preselected_add"),
                    command_id: None,
                    selected: false,
                    primary: false,
                    enabled: first_pair.is_some(),
                    disabled_reason: first_pair.is_none().then(|| tr(locale, "stat_params.fac.preselected_no_cells")),
                    ranked: false,
                })
                .clicked()
                && let Some(mut next_pair) = first_pair
            {
                'find_pair: for (i, &(a, _)) in cell_labels.iter().enumerate() {
                    for &(b, _) in cell_labels.iter().skip(i + 1) {
                        if !f.preselected_pairs.contains(&(a, b)) && !f.preselected_pairs.contains(&(b, a)) {
                            next_pair = (a, b);
                            break 'find_pair;
                        }
                    }
                }
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        fa.preselected_pairs.push(next_pair);
                    }
                });
            }

            sync_factorial_comparison_errors(f, locale, state);
            render_numeric_field_errors(&mut form, state, &["edit.fac.preselected_pairs"]);
        } else {
            state.numeric_field_errors.remove("edit.fac.preselected_pairs");
        }
    });
}
