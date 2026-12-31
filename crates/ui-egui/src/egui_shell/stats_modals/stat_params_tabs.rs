//! Shared Options and Diagnostics tabs for the statistical parameter modal.

use curvebook_doc::{AnalysisKind, MultiplicityMethod, ProjectDocument, StudyIntent, SurvivalAnalysisSpec, TableArchetype};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::UiApp;
use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::stat_anova_modal::{column_titles_for_draft, multiplicity_hover_help, post_hoc_banner_name};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r1b_post_hoc_option_enabled, r4_two_group_diagnostics};

use super::super::helpers::render_pvalue_format_controls;
use super::super::multiplicity_term_definition;

pub(super) fn render_stat_options_tab(
    ui: &mut Ui,
    state: &mut super::super::StatsModalsEguiState,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Confidence Level & Alpha",
        "Set the significance threshold (alpha) and corresponding confidence interval coverage (1 - alpha).",
    );
    let conf_out = crate::egui_shell::ui_kit::render_confidence_level_control(
        &mut form,
        &crate::egui_shell::ui_kit::ConfidenceLevelControlSpec {
            prefix: "edit.conf",
            session_seq: state.last_open_session_seq,
            current: spec.confidence_level,
            decimal_separator: crate::i18n::LocalePreset::for_locale(tokens.locale).decimal_separator,
            preset_labels: ["90% CI", "95% CI", "99% CI"],
            preset_tooltips: [None, None, None],
        },
    );
    if let Some(err) = conf_out.error {
        state.numeric_field_errors.insert(String::from("edit.conf.input"), err);
    } else {
        state.numeric_field_errors.remove("edit.conf.input");
    }
    if let Some(level) = conf_out.chosen {
        intents.push(UiIntent::SetEditParamsConfidence { level });
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "P-Value Display Precision",
        "Control how p-values are rounded and formatted in result tables (e.g., 4 decimals, APA, NEJM).",
    );
    render_pvalue_format_controls(&mut form, spec.p_value_format, spec.show_significance_stars, intents);

    form.ui.add_space(6.0);
    render_optional_study_fields_section(&mut form, state, spec, intents);

    if let AnalysisKind::DescriptiveStats(d) = &spec.kind {
        let locale = form.tokens.locale;
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            tr(locale, "desc.output_precision"),
            "Choose the number of significant digits or decimal places shown in numeric result tables.",
        );
        let sig_display = d.significant_digits.map_or_else(|| String::from("Auto"), |n| n.to_string());
        form.horizontal_wrapped(|row| {
            let sig_step = row.stepper_row(StepperRowSpec::new("edit.desc.sig_figs", tr(locale, "desc.sig_figs"), &sig_display));
            if sig_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::DescriptiveStats(ds) = kind {
                        let cur = i16::from(ds.significant_digits.unwrap_or(4));
                        let updated = (cur + i16::from(sig_step)).clamp_or_lo(1, 15) as u8;
                        ds.significant_digits = Some(updated);
                    }
                });
            }
            if d.significant_digits.is_some() && row.modal_seg_btn("edit.desc.sig_figs.auto", "Auto", false, &ControlEnablement::enabled()) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::DescriptiveStats(ds) = kind {
                        ds.significant_digits = None;
                    }
                });
            }
        });
        if form.modal_checkbox("edit.desc.save_as_default", tr(locale, "desc.save_as_default"), d.save_as_default, &ControlEnablement::enabled()) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::DescriptiveStats(ds) = kind {
                    ds.save_as_default = !d.save_as_default;
                }
            });
        }
    }
}

fn render_optional_study_fields_section(
    form: &mut FormCtx<'_>,
    state: &mut super::super::StatsModalsEguiState,
    spec: &curvebook_doc::AnalysisSpec,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let section_label = tr(locale, "study_fields.section");
    let has_any = spec.experimental_unit.is_some() || spec.target_estimand.is_some() || spec.study_intent.is_some();
    let tokens = form.tokens;
    let resp =
        egui::CollapsingHeader::new(section_label).id_salt(("study_fields", state.open_generation)).default_open(has_any).show(form.ui, |ui| {
            let mut inner = FormCtx::modal(ui, tokens, form.meta);
            let before_unit = state.experimental_unit_draft.clone();
            inner.modal_textbox_row(
                intents,
                crate::egui_shell::form_ctx::ModalTextboxSpec {
                    widget_id: "edit.study.experimental_unit",
                    label: tr(locale, "study_fields.experimental_unit.label"),
                    hint: tr(locale, "study_fields.experimental_unit.hint"),
                    width: 220.0,
                },
                &mut state.experimental_unit_draft,
            );
            if state.experimental_unit_draft != before_unit {
                let next = if state.experimental_unit_draft.trim().is_empty() { None } else { Some(state.experimental_unit_draft.clone()) };
                intents.push(UiIntent::StatParams(StatParamsIntent::SetExperimentalUnit { unit: next }));
            }

            let before_est = state.target_estimand_draft.clone();
            inner.modal_textbox_row(
                intents,
                crate::egui_shell::form_ctx::ModalTextboxSpec {
                    widget_id: "edit.study.target_estimand",
                    label: tr(locale, "study_fields.target_estimand.label"),
                    hint: tr(locale, "study_fields.target_estimand.hint"),
                    width: 220.0,
                },
                &mut state.target_estimand_draft,
            );
            if state.target_estimand_draft != before_est {
                let next = if state.target_estimand_draft.trim().is_empty() { None } else { Some(state.target_estimand_draft.clone()) };
                intents.push(UiIntent::StatParams(StatParamsIntent::SetTargetEstimand { estimand: next }));
            }

            inner.ui.add_space(4.0);
            inner.section_title_with_tooltip(tr(locale, "study_fields.intent.label"), tr(locale, "study_fields.intent.tooltip"));
            if let Some(intent) = inner.radio_grid(
                [
                    RadioItem::new("edit.study.intent.unset", tr(locale, "study_fields.intent.unset"), None),
                    RadioItem::new("edit.study.intent.prespecified", tr(locale, "study_fields.intent.prespecified"), Some(StudyIntent::PreSpecified)),
                    RadioItem::new("edit.study.intent.exploratory", tr(locale, "study_fields.intent.exploratory"), Some(StudyIntent::Exploratory)),
                ],
                |&choice| spec.study_intent == choice,
            ) {
                intents.push(UiIntent::StatParams(StatParamsIntent::SetStudyIntent { intent }));
            }
            inner.ui.label(egui::RichText::new(tr(locale, "study_fields.intent.note")).small().color(tokens.text_muted));
        });
    form.record_modal(&resp.header_response, "edit.study.section", "disclosure", section_label, None, true);
}

pub(super) fn render_stat_diagnostics_tab(
    ui: &mut Ui,
    app: &UiApp,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = app.locale.as_str();
    let mut form = FormCtx::modal(ui, tokens, meta);
    let section_title = tr(locale, "stat_params.tab.diagnostics");
    let qq_label = tr(locale, "stat_params.label.qq_diagnostics");
    let residuals_label = tr(locale, "stat_params.label.residuals_table");
    let auto_note = format!("{residuals_label} · {qq_label}");
    form.section_title_with_tooltip(section_title, &auto_note);
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(t) => {
            let diag_en = r4_two_group_diagnostics(t.method);
            let note = diag_en.disabled_reason.as_deref().unwrap_or(&auto_note);
            let resp = form.ui.add(egui::Label::new(egui::RichText::new(note).small().color(form.tokens.text_muted)).wrap());
            form.record_response(
                &resp,
                FrameInspectEntryInput::new("edit.diag.auto_note", "status", note)
                    .enabled(diag_en.enabled)
                    .disabled_reason(diag_en.disabled_reason.as_deref()),
            );
        }
        AnalysisKind::LinearRegression(lin) => {
            let pct_lbl = curvebook_ui_kit::format_confidence_percent(
                spec.confidence_level.percent(),
                crate::i18n::LocalePreset::for_locale(tokens.locale).decimal_separator,
            );
            let conf_band_lbl = format!("Plot {pct_lbl}% confidence bands");
            form.check_list(
                [
                    CheckItem::new("edit.lin.conf_bands", conf_band_lbl, lin.confidence_bands, true),
                    CheckItem::new("edit.lin.pred_bands", "Plot prediction bands", lin.prediction_bands, false),
                ],
                |is_conf| {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::LinearRegression(l) = kind {
                            if is_conf {
                                l.confidence_bands = !lin.confidence_bands;
                                if !l.confidence_bands {
                                    l.working_hotelling_bands = false;
                                }
                            } else {
                                l.prediction_bands = !lin.prediction_bands;
                            }
                        }
                    });
                },
            );
        }
        AnalysisKind::Survival(_) => {
            form.ui.label(
                egui::RichText::new(
                    "Proportional-hazards diagnostics, assumption checklist, and survival summary tables are reported automatically in the result sheet.",
                )
                .small()
                .color(form.tokens.text_muted),
            );
        }
        _ => {
            form.ui.label(
                egui::RichText::new("Assumption checks and analysis-specific diagnostic summaries are reported automatically in the result sheet.")
                    .small()
                    .color(form.tokens.text_muted),
            );
        }
    }
}

/// Return `true` when `method` lives inside `stat_params`'s collapsed "More methods" disclosure (`I5.6`).
#[must_use]
pub(in super::super) const fn is_secondary_stat_post_hoc_method(method: MultiplicityMethod) -> bool {
    !matches!(
        method,
        MultiplicityMethod::TukeyHsd
            | MultiplicityMethod::Dunnett { .. }
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::None
    )
}

fn km_multiplicity_slug(method: MultiplicityMethod) -> Option<&'static str> {
    match method {
        MultiplicityMethod::None => Some("none"),
        MultiplicityMethod::TukeyHsd => Some("tukey"),
        MultiplicityMethod::Sidak => Some("sidak"),
        MultiplicityMethod::Bonferroni => Some("bonferroni"),
        MultiplicityMethod::HolmBonferroni => Some("holm_bonferroni"),
        MultiplicityMethod::Hochberg => Some("hochberg"),
        MultiplicityMethod::Hommel => Some("hommel"),
        MultiplicityMethod::HolmSidak => Some("holm_sidak"),
        MultiplicityMethod::DunnettT3 => Some("dunnett_t3"),
        MultiplicityMethod::GamesHowell => Some("games_howell"),
        MultiplicityMethod::TamhaneT2 => Some("tamhane_t2"),
        MultiplicityMethod::DunnRankSum => Some("dunn"),
        MultiplicityMethod::LinearTrend => Some("linear_trend"),
        MultiplicityMethod::BenjaminiHochbergFdr => Some("bh"),
        MultiplicityMethod::BenjaminiYekutieliFdr => Some("by"),
        MultiplicityMethod::TwoStageBkyFdr => Some("bky"),
        MultiplicityMethod::NewmanKeuls => Some("newman_keuls"),
        MultiplicityMethod::Duncan => Some("duncan"),
        MultiplicityMethod::FisherLsd => Some("fisher_lsd"),
        MultiplicityMethod::Scheffe => Some("scheffe"),
        MultiplicityMethod::Dunnett { .. } => Some("dunnett"),
    }
}

fn apply_stat_multiplicity_method(
    spec: &curvebook_doc::AnalysisSpec,
    method: MultiplicityMethod,
    control_factor: Option<usize>,
    intents: &mut PendingUiIntents,
) {
    if matches!(spec.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }))
        && let Some(slug) = km_multiplicity_slug(method)
    {
        intents.push(UiIntent::StatParams(crate::egui_shell::StatParamsIntent::SetMultiplicityMethod { slug: String::from(slug) }));
        return;
    }
    let clear_pairs = !curvebook_doc::MultiplicitySpec::supports_selected_pairs(method);
    let clear_ctrl = matches!(method, MultiplicityMethod::Dunnett { .. }) || !curvebook_doc::MultiplicitySpec::supports_control_column(method);
    edit_analysis_draft(spec, intents, |kind| {
        let mult_opt = match kind {
            AnalysisKind::Ancova(a) => Some(&mut a.multiplicity),
            AnalysisKind::FactorialAnova(f) => Some(&mut f.multiplicity),
            AnalysisKind::NestedComparison(n) => Some(&mut n.multiplicity),
            AnalysisKind::MultipleRowTTests(mr) => Some(&mut mr.multiplicity),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
            _ => None,
        };
        if let Some(mult) = mult_opt {
            mult.method = method;
            if clear_ctrl {
                mult.control_column = None;
            }
            if clear_pairs {
                mult.selected_pairs = None;
            }
        }
        if let AnalysisKind::FactorialAnova(f) = kind
            && matches!(method, MultiplicityMethod::Dunnett { .. })
        {
            f.control_factor = control_factor;
        }
    });
}

/// Factor that the control of a factorial `spec` belongs to, and the levels with data of every factor.
pub(in super::super) fn factorial_control_levels(
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    fac: &curvebook_doc::FactorialAnovaSpec,
) -> (Option<usize>, Vec<Vec<(usize, String)>>) {
    let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| super::super::helpers::resolve_source_data_sheet(doc, src)) else {
        return (None, Vec::new());
    };
    let levels = curvebook_stats::anova::factorial_factor_levels(&ds.archetype, &spec.selected_data_sets, fac, &spec.level_numbering);
    let resolve = || curvebook_stats::anova::resolve_reference_factor(&ds.archetype, &spec.selected_data_sets, fac);
    let factor = fac.control_factor.or_else(resolve).or_else(|| levels.iter().position(|l| l.len() >= 2));
    (factor.filter(|&f| f < levels.len()), levels)
}

/// Resolve `(card_title, Vec<(index, label)>)` for the Dunnett control picker (`CB-1895`).
///
/// The numbers and names come from the numbering that the analysis itself uses, so the name shown
/// is the group that is compared.
pub(in super::super) fn dunnett_control_options(
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    locale: &str,
) -> (String, Vec<(usize, String)>) {
    let source_ds = spec.source_sheet_id.as_ref().and_then(|src| super::super::helpers::resolve_source_data_sheet(doc, src));
    let numbering = source_ds.and_then(|ds| match (&spec.kind, &ds.archetype) {
        (AnalysisKind::Ancova(anc), TableArchetype::MultipleVariables(_)) => curvebook_stats::anova::ancova_level_numbering(ds, spec, anc),
        (AnalysisKind::Survival(survival), TableArchetype::MultipleVariables(_)) => {
            curvebook_stats::survival::kaplan_meier_level_numbering(ds, spec, survival)
        }
        _ => None,
    });
    if let Some(current) = numbering {
        // The stored numbering also names a chosen group that has since lost its data.
        let shown = spec.level_numbering.first().filter(|stored| stored.columns == current.columns).unwrap_or(&current);
        let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
        let factor: Vec<&str> = current.columns.iter().filter_map(|&c| titles.get(c).map(String::as_str)).collect();
        return (format!("Dunnett Control Group ({})", factor.join(" / ")), shown.labels().into_iter().enumerate().collect());
    }
    match (&spec.kind, source_ds.map(|ds| &ds.archetype)) {
        (AnalysisKind::FactorialAnova(fac), Some(archetype)) => {
            let (factor, levels) = factorial_control_levels(doc, spec, fac);
            if let Some(factor) = factor {
                let title = match archetype {
                    TableArchetype::MultipleVariables(mv) => {
                        fac.multifactor_columns.get(factor).and_then(|&c| mv.variables.get(c)).map(|v| format!("Dunnett Control Level ({})", v.title))
                    }
                    TableArchetype::Grouped(_) if fac.three_way => {
                        let factors = crate::egui_shell::stats_modals::factorial_question::factorial_factor_metadata(doc, spec, fac, locale);
                        factors.iter().find(|(idx, _, _)| *idx == factor).map(|(_, lbl, _)| format!("Control Level ({lbl})"))
                    }
                    TableArchetype::Grouped(_) if factor == 0 => Some(format!("Control Level ({})", tr(locale, "stat_params.fac.row_factor"))),
                    _ => None,
                };
                return (title.unwrap_or_else(|| String::from("Dunnett Control Level")), levels.into_iter().nth(factor).unwrap_or_default());
            }
        }
        (AnalysisKind::Ancova(_), Some(TableArchetype::Xy(xy))) => {
            // The groups are the analysed data sets, counted in selection order.
            let selected: Vec<usize> =
                if spec.selected_data_sets.is_empty() { (0..xy.data_sets.len()).collect() } else { spec.selected_data_sets.clone() };
            let options = selected.iter().filter_map(|&c| xy.data_sets.get(c)).map(|d| d.title.clone()).enumerate().collect();
            return (String::from("Dunnett Control Group Column"), options);
        }
        _ => {}
    }
    let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
    let options =
        titles.into_iter().enumerate().filter(|(ci, _)| spec.selected_data_sets.is_empty() || spec.selected_data_sets.contains(ci)).collect();
    (String::from("Dunnett Control Group Column"), options)
}

/// Render the Multiplicity Adjustment / Post-Hoc tab for generalized statistical modals (`I5.6`–`I5.9`).
pub(super) fn render_stat_multiplicity_tab(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ep: &EditAnalysisParametersState,
    spec: &curvebook_doc::AnalysisSpec,
    state: &mut super::super::StatsModalsEguiState,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let reml_active = state.predicate_cache.is_reml_mixed_effects_active(app.mutation_seq(), ep, app.document());
    let cur = match &spec.kind {
        AnalysisKind::Ancova(a) => a.multiplicity.method,
        AnalysisKind::FactorialAnova(f) => f.multiplicity.method,
        AnalysisKind::NestedComparison(n) => n.multiplicity.method,
        AnalysisKind::MultipleRowTTests(m) => m.multiplicity.method,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity.method,
        _ => MultiplicityMethod::None,
    };
    let is_row_t = matches!(spec.kind, AnalysisKind::MultipleRowTTests(_));
    let locale = tokens.locale;
    let m = tokens.metrics;
    let (ctrl_card_title, ctrl_options) = dunnett_control_options(app.document(), spec, locale);
    let (control_factor, factor_levels) = match &spec.kind {
        AnalysisKind::FactorialAnova(f) => factorial_control_levels(app.document(), spec, f),
        _ => (None, Vec::new()),
    };
    let default_ctrl_col = match cur {
        MultiplicityMethod::Dunnett { control_column } => control_column,
        // These count factor levels or analysed data sets, not table columns.
        _ if matches!(spec.kind, AnalysisKind::Ancova(_) | AnalysisKind::FactorialAnova(_)) => ctrl_options.first().map_or(0, |(idx, _)| *idx),
        _ => {
            let cand = spec.selected_data_sets.first().copied().unwrap_or(ep.control_column);
            if ctrl_options.iter().any(|(idx, _)| *idx == cand) { cand } else { ctrl_options.first().map_or(0, |(idx, _)| *idx) }
        }
    };
    if matches!(spec.kind, AnalysisKind::FactorialAnova(_)) {
        super::super::factorial_question::render_factorial_posthoc_question_controls(ui, app.document(), spec, state, tokens, meta, intents);
        if cur == MultiplicityMethod::None {
            state.numeric_field_errors.remove("edit.fac.preselected_pairs");
            state.numeric_field_errors.remove("edit.fac.comparison_family_mode");
            ui.add(egui::Label::new(egui::RichText::new(tr(locale, "stat_params.fac.optin_hint")).small().color(tokens.text_muted)).wrap());
            return;
        }
    }
    let gate = |method: MultiplicityMethod| {
        if is_row_t
            && matches!(
                method,
                MultiplicityMethod::TukeyHsd | MultiplicityMethod::Duncan | MultiplicityMethod::Scheffe | MultiplicityMethod::Dunnett { .. }
            )
        {
            ControlEnablement::disabled(
                "Multiple Row t-Tests support Bonferroni, Holm\u{2013}Bonferroni, Hochberg, Hommel, \u{0160}\u{00ed}d\u{00e1}k, Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k, BH/BKY/BY FDR, or None.",
            )
        } else {
            r1b_post_hoc_option_enabled(ep.assume_gaussian, reml_active, method)
        }
    };
    let method_eq = |cand: &MultiplicityMethod| match (cur, *cand) {
        (MultiplicityMethod::Dunnett { .. }, MultiplicityMethod::Dunnett { .. }) => true,
        _ => cur == *cand,
    };

    crate::egui_shell::ui_kit::settings_card(ui, tokens, Some("Multiplicity Adjustment / Post-Hoc Method"), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        let primary_items = [
            ("tukey", "Tukey HSD (all-pairs)", MultiplicityMethod::TukeyHsd),
            ("dunnett", "Dunnett (compare vs. control)", MultiplicityMethod::Dunnett { control_column: default_ctrl_col }),
            ("holm_sidak", "Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k (step-down FWER)", MultiplicityMethod::HolmSidak),
            ("holm_bonferroni", tr(locale, "stat_params.post_hoc.holm_bonferroni_desc"), MultiplicityMethod::HolmBonferroni),
            ("bh", "Benjamini\u{2013}Hochberg (FDR)", MultiplicityMethod::BenjaminiHochbergFdr),
            ("none", "None (uncorrected)", MultiplicityMethod::None),
        ]
        .into_iter()
        .map(|(slug, lbl, method)| {
            RadioItem::new(format!("edit.post_hoc.{slug}"), lbl, method)
                .with_enablement(gate(method))
                .with_tooltip(multiplicity_hover_help(locale, method))
                .with_definition(multiplicity_term_definition(locale, method))
        });
        if let Some(method) = form.radio_grid(primary_items, method_eq) {
            apply_stat_multiplicity_method(spec, method, control_factor, intents);
        }

        form.ui.add_space(m.space_xs);
        let active_secondary = is_secondary_stat_post_hoc_method(cur).then(|| post_hoc_banner_name(locale, cur));
        if form.modal_method_disclosure_with_tooltip(
            "edit.post_hoc.more_toggle",
            tr(locale, "stat_params.post_hoc.more_methods"),
            state.stat_more_post_hoc_open,
            active_secondary,
            "Show additional FWER, step-up, simultaneous contrast, and adaptive FDR multiplicity methods.",
        ) {
            state.stat_more_post_hoc_open = !state.stat_more_post_hoc_open;
        }
        if state.stat_more_post_hoc_open {
            form.ui.add_space(m.space_xs);
            form.disclosure_subgroup_title(
                "Classical & Step-Up FWER",
                Some("Familywise error-rate methods controlling the probability of any false positive across all tests."),
                true,
            );
            let fwer_items = [
                ("bonferroni", "Bonferroni (FWER)", MultiplicityMethod::Bonferroni),
                ("sidak", "\u{0160}\u{00ed}d\u{00e1}k (FWER)", MultiplicityMethod::Sidak),
                ("hochberg", tr(locale, "stat_params.post_hoc.hochberg_desc"), MultiplicityMethod::Hochberg),
                ("hommel", tr(locale, "stat_params.post_hoc.hommel_desc"), MultiplicityMethod::Hommel),
            ]
            .into_iter()
            .map(|(slug, lbl, method)| {
                RadioItem::new(format!("edit.post_hoc.{slug}"), lbl, method)
                    .with_enablement(gate(method))
                    .with_tooltip(multiplicity_hover_help(locale, method))
                    .with_definition(multiplicity_term_definition(locale, method))
            });
            if let Some(method) = form.radio_grid(fwer_items, method_eq) {
                apply_stat_multiplicity_method(spec, method, control_factor, intents);
            }

            form.disclosure_subgroup_title(
                "Simultaneous Contrasts, Range & Adaptive FDR",
                Some("Simultaneous Scheff\u{00e9} contrasts, step-down Duncan ranges, two-stage BKY, and arbitrary-dependence BY false discovery rate."),
                false,
            );
            let other_items = [
                ("scheffe", "Scheff\u{00e9} (simultaneous contrasts)", MultiplicityMethod::Scheffe),
                ("duncan", tr(locale, "stat_params.post_hoc.duncan_desc"), MultiplicityMethod::Duncan),
                ("bky", "Two-Stage BKY (adaptive FDR)", MultiplicityMethod::TwoStageBkyFdr),
                ("by", tr(locale, "stat_params.post_hoc.by"), MultiplicityMethod::BenjaminiYekutieliFdr),
            ]
            .into_iter()
            .map(|(slug, lbl, method)| {
                RadioItem::new(format!("edit.post_hoc.{slug}"), lbl, method)
                    .with_enablement(gate(method))
                    .with_tooltip(multiplicity_hover_help(locale, method))
                    .with_definition(multiplicity_term_definition(locale, method))
            });
            if let Some(method) = form.radio_grid(other_items, method_eq) {
                apply_stat_multiplicity_method(spec, method, control_factor, intents);
            }
        }
    });

    let active_ctrl_col = match &spec.kind {
        AnalysisKind::Ancova(a) => a.multiplicity.effective_control_column(),
        AnalysisKind::FactorialAnova(f) => f.multiplicity.effective_control_column(),
        AnalysisKind::NestedComparison(n) => n.multiplicity.effective_control_column(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, reference_group, .. }) => {
            if multiplicity.effective_control_column().is_some() {
                if let Some(r) = reference_group {
                    match r {
                        curvebook_doc::StableGroupRef::Column { index } => Some(*index),
                        curvebook_doc::StableGroupRef::Level { label } => {
                            ctrl_options.iter().find(|(_, lbl)| lbl == label).map(|(ci, _)| *ci).or_else(|| multiplicity.effective_control_column())
                        }
                    }
                } else {
                    multiplicity.effective_control_column()
                }
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some(control_column) = active_ctrl_col
        && !ctrl_options.is_empty()
    {
        ui.add_space(m.space_lg);
        crate::egui_shell::ui_kit::settings_card(ui, tokens, Some(ctrl_card_title.as_str()), |ui| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            if let AnalysisKind::FactorialAnova(f) = &spec.kind {
                let names = super::super::factorial_three_way::factorial_factor_names(app.document(), spec, f, tokens.locale);
                let picked = form.segmented_row(names.iter().zip(&factor_levels).enumerate().map(|(factor, (name, levels))| {
                    SegmentItem::new(
                        format!("edit.post_hoc.control_factor.{factor}"),
                        name.as_str(),
                        (factor, levels),
                        control_factor == Some(factor),
                    )
                }));
                if let Some((factor, levels)) = picked
                    && let Some(&(first, _)) = levels.first()
                    && control_factor != Some(factor)
                {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::FactorialAnova(f) = kind {
                            f.control_factor = Some(factor);
                            f.multiplicity.method = MultiplicityMethod::Dunnett { control_column: first };
                        }
                    });
                }
            }
            if let Some(ci) = form.segmented_row(
                ctrl_options
                    .iter()
                    .map(|(ci, lbl)| SegmentItem::new(format!("edit.post_hoc.control_col.{ci}"), lbl.as_str(), *ci, control_column == *ci)),
            ) {
                let is_mv = spec
                    .source_sheet_id
                    .as_ref()
                    .and_then(|id| super::super::helpers::resolve_source_data_sheet(app.document(), id))
                    .is_some_and(|ds| matches!(ds.archetype, curvebook_doc::TableArchetype::MultipleVariables(_)));
                let chosen_label = ctrl_options.iter().find(|(opt_ci, _)| *opt_ci == ci).map(|(_, lbl)| lbl.clone());
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(f) = kind {
                        f.control_factor = control_factor;
                    }
                    let mult_opt = match kind {
                        AnalysisKind::Ancova(a) => Some(&mut a.multiplicity),
                        AnalysisKind::FactorialAnova(f) => Some(&mut f.multiplicity),
                        AnalysisKind::NestedComparison(n) => Some(&mut n.multiplicity),
                        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, reference_group, .. }) => {
                            *reference_group = if is_mv {
                                chosen_label.clone().map(|label| curvebook_doc::StableGroupRef::Level { label })
                            } else {
                                Some(curvebook_doc::StableGroupRef::Column { index: ci })
                            };
                            Some(multiplicity)
                        }
                        _ => None,
                    };
                    if let Some(mult) = mult_opt {
                        if let MultiplicityMethod::Dunnett { ref mut control_column } = mult.method {
                            *control_column = ci;
                            mult.control_column = None;
                        } else {
                            mult.control_column = Some(ci);
                        }
                    }
                });
            }
        });
    }
    if matches!(spec.kind, AnalysisKind::FactorialAnova(_)) {
        super::super::factorial_mv::render_factorial_comparison_family_controls(ui, app, state, spec, tokens, meta, intents);
    }
}
