//! Three-Way ANOVA (`2 × 2 × R` Grouped and 3-factor Multiple Variables) controls for
//! `Analyze Data...`, `Parameters: Factorial / Multifactor ANOVA` Design tab, and Repeated Measures tab.

use curvebook_doc::{AnalysisKind, AnalysisSpec, FactorialAnovaSpec, ProjectDocument, RepeatedMeasuresDesign, ResidualCovariance, TableArchetype};
use egui::{Label, RichText};

use crate::UiApp;
use crate::dialogs_canvas::AnalyzeDialogState;
use crate::egui_shell::form_ctx::{FormCtx, edit_analysis_draft};
use crate::egui_shell::{AnalyzePickerIntent, FrameInspectEntryInput, PendingUiIntents, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r_factorial_three_way_edit_allowed, r1_sphericity_or_reml_control, r1b_sphericity_correction};

use super::helpers::resolve_source_data_sheet;

/// Resolve three-way within-subject flags in canonical `[factor_0, factor_1, factor_2]` axis order,
/// matching `curvebook_stats_anova::sheet::factorial::grouped::effective_three_way_rm_factors`.
#[must_use]
pub(super) fn effective_three_way_rm_flags(f: &FactorialAnovaSpec) -> [bool; 3] {
    if let Some(flags) = f.three_way_rm_factors {
        return flags;
    }
    match f.repeated_measures {
        RepeatedMeasuresDesign::None => [false, false, false],
        RepeatedMeasuresDesign::RowFactorMatched => [false, false, true],
        RepeatedMeasuresDesign::ColumnFactorMatched => [true, true, false],
        RepeatedMeasuresDesign::BothFactorsMatched => [true, true, true],
    }
}

/// Map three-way RM flags `[factor_1, factor_2, row]` on a `GroupedTable` onto the matching coarse
/// [`RepeatedMeasuresDesign`] so tab enablement, banners, and legacy predicates stay synchronized.
#[must_use]
fn sync_grouped_repeated_measures_from_three_way(flags: [bool; 3]) -> RepeatedMeasuresDesign {
    match flags {
        [false, false, false] => RepeatedMeasuresDesign::None,
        [false, false, true] => RepeatedMeasuresDesign::RowFactorMatched,
        [true, false, false] | [false, true, false] | [true, true, false] => RepeatedMeasuresDesign::ColumnFactorMatched,
        [true, false, true] | [false, true, true] | [true, true, true] => RepeatedMeasuresDesign::BothFactorsMatched,
    }
}

/// Whether repeated measures is currently active on a [`FactorialAnovaSpec`] (2-way or 3-way).
#[must_use]
pub(super) fn factorial_rm_is_active(f: &FactorialAnovaSpec) -> bool {
    f.repeated_measures != RepeatedMeasuresDesign::None || (f.three_way && f.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&v| v)))
}

/// Compute `(reml_controls_enablement, sphericity_enablement)` for the Factorial RM tab.
#[must_use]
pub(super) fn factorial_rm_enablements(
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    f: &FactorialAnovaSpec,
    reml_active: bool,
) -> (ControlEnablement, ControlEnablement) {
    let rm_active = factorial_rm_is_active(f);
    let is_mv = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| resolve_source_data_sheet(doc, src))
        .is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_)));
    let reml_ctrl_en = if is_mv && rm_active {
        ControlEnablement::disabled(
            "Mixed-effects REML is available for Grouped tables; Multiple Variables three-way RM uses classical balanced RM with sphericity corrections.",
        )
    } else {
        r1_sphericity_or_reml_control(rm_active)
    };
    let sph_en = r1b_sphericity_correction(rm_active, reml_active);
    (reml_ctrl_en, sph_en)
}

fn render_muted_status_note(form: &mut FormCtx<'_>, widget_id: &str, text: &str) {
    let resp = form.ui.add(Label::new(RichText::new(text).size(form.tokens.metrics.font_ui_small_pt).color(form.tokens.text_muted)).wrap());
    form.record_response(&resp, FrameInspectEntryInput::new(widget_id, "status", text));
}

/// Render Factorial ANOVA entry-specific options in `Analyze Data...` picker:
/// the `Three-way ANOVA` toggle (for `Grouped` and `MultipleVariables` tables) and REML covariance.
pub(super) fn render_analyze_factorial_options(form: &mut FormCtx<'_>, app: &UiApp, az: &AnalyzeDialogState, intents: &mut PendingUiIntents) {
    let source_arch = az.source_sheet_id.as_ref().and_then(|id| resolve_source_data_sheet(app.document(), id)).map(|ds| &ds.archetype);
    if let Some(arch) = source_arch
        && matches!(arch, TableArchetype::Grouped(_) | TableArchetype::MultipleVariables(_))
    {
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            "Factorial Design",
            "Enable three-way ANOVA to decompose 4 grouped columns (2 \u{00d7} 2) across the row factor, or 3 categorical factors in a Multiple Variables table.",
        );
        let tw_en = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.three_way");
        let (label, tooltip) = match arch {
            TableArchetype::Grouped(_) => (
                "Three-way ANOVA (2\u{00d7}2\u{00d7}R)",
                "Analyze 4 selected columns as a 2 \u{00d7} 2 column-factor design crossed with the row factor.",
            ),
            _ => ("Three-way ANOVA (3 factors)", "Analyze 3 categorical factor columns in a three-way factorial ANOVA model."),
        };
        if form.modal_checkbox_with_tooltip("analyze.factorial.three_way", label, az.factorial_three_way, &tw_en, tooltip) {
            intents.push(UiIntent::AnalyzePicker(AnalyzePickerIntent::ToggleFactorialThreeWay));
        }
    }

    form.ui.add_space(6.0);
    form.section_title("REML Residual Covariance Structure");
    let cov_en = crate::modal_predicates::evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.residual_covariance");
    let cov_lbl = match az.factorial_residual_covariance {
        ResidualCovariance::CompoundSymmetry => "Compound Symmetry",
        ResidualCovariance::Unstructured => "Unstructured",
        ResidualCovariance::Ar1 => "AR(1)",
    };
    if form.modal_seg_btn("analyze.factorial.residual_covariance", cov_lbl, false, &cov_en) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("analyze.factorial.residual_covariance") });
    }
}

/// Render the `Three-way ANOVA` toggle and active factor summary inside the Factorial ANOVA Design tab.
pub(super) fn render_factorial_three_way_design_controls(
    form: &mut FormCtx<'_>,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    f: &FactorialAnovaSpec,
    intents: &mut PendingUiIntents,
) {
    let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src)) else {
        return;
    };
    match &ds.archetype {
        TableArchetype::Grouped(grp) => {
            let tw_en = if crate::modal_predicates::three_way_toggled(doc, spec, f).is_none() {
                ControlEnablement::disabled(tr(form.tokens.locale, "stat_params.fac.reference_blocks_change"))
            } else {
                r_factorial_three_way_edit_allowed(doc, spec, f)
            };
            let toggled = form.modal_checkbox_with_tooltip(
                "edit.fac.three_way",
                "Three-way ANOVA (2 \u{00d7} 2 column factors \u{00d7} row factor)",
                f.three_way,
                &tw_en,
                "Treat the 4 selected columns as two 2-level factors crossed with the row factor.",
            );
            if toggled {
                let enable = !f.three_way;
                let converted = crate::modal_predicates::three_way_toggled(doc, spec, f);
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        if let Some(converted) = converted {
                            *fa = converted;
                        }
                        if enable {
                            fa.three_way = true;
                            fa.max_interaction_order = fa.max_interaction_order.max(3);
                        } else {
                            fa.three_way = false;
                            fa.three_way_rm_factors = None;
                        }
                    }
                });
            }
            if f.three_way {
                let row_title = if grp.row_factor_title.trim().is_empty() { "Row Factor" } else { grp.row_factor_title.trim() };
                let summary = if let Some(g) = grp.three_way_grouping.as_ref() {
                    format!(
                        "Active factors: {} ({}/{}) \u{00d7} {} ({}/{}) \u{00d7} {row_title}",
                        g.factor_1_name, g.factor_1_levels[0], g.factor_1_levels[1], g.factor_2_name, g.factor_2_levels[0], g.factor_2_levels[1],
                    )
                } else {
                    format!("Active factors: Factor A (A1/A2) \u{00d7} Factor B (B1/B2) \u{00d7} {row_title}")
                };
                render_muted_status_note(form, "edit.fac.three_way.summary", &summary);
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            let tw_en = r_factorial_three_way_edit_allowed(doc, spec, f);
            let toggled = form.modal_checkbox_with_tooltip(
                "edit.fac.three_way",
                "Three-way ANOVA (3 selected factors)",
                f.three_way,
                &tw_en,
                "Fit a three-way factorial model (including optional balanced three-way repeated measures) across the 3 selected factor columns.",
            );
            if toggled {
                let enable = !f.three_way;
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FactorialAnova(fa) = kind {
                        if enable {
                            fa.three_way = true;
                            fa.max_interaction_order = fa.max_interaction_order.max(3);
                        } else {
                            fa.three_way = false;
                            fa.three_way_rm_factors = None;
                        }
                    }
                });
            }
            if f.three_way && f.multifactor_columns.len() == 3 {
                let names: Vec<&str> = f
                    .multifactor_columns
                    .iter()
                    .enumerate()
                    .map(|(i, &c)| {
                        mv.variables.get(c).map(|v| v.title.trim()).filter(|s| !s.is_empty()).unwrap_or(match i {
                            0 => "Factor 1",
                            1 => "Factor 2",
                            _ => "Factor 3",
                        })
                    })
                    .collect();
                let summary = format!("Active factors: {} \u{00d7} {} \u{00d7} {}", names[0], names[1], names[2]);
                render_muted_status_note(form, "edit.fac.three_way.summary", &summary);
            }
        }
        _ => {}
    }
}

/// Names of the factors of a factorial design, in factor order.
pub(super) fn factorial_factor_names(doc: &ProjectDocument, spec: &AnalysisSpec, f: &FactorialAnovaSpec, locale: &str) -> Vec<String> {
    match spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src)).map(|ds| &ds.archetype) {
        Some(TableArchetype::Grouped(grouped)) if !f.three_way => {
            let title = grouped.row_factor_title.trim();
            let rows = if title.is_empty() { tr(locale, "transform.extract.role.row_factor") } else { title };
            vec![rows.to_owned(), tr(locale, "transform.extract.role.column_factor").to_owned()]
        }
        Some(TableArchetype::MultipleVariables(mv)) => {
            f.multifactor_columns.iter().filter_map(|&c| mv.variables.get(c)).map(|v| v.title.clone()).collect()
        }
        _ => three_way_factor_names(doc, spec, f).0.to_vec(),
    }
}

fn three_way_factor_names(doc: &ProjectDocument, spec: &AnalysisSpec, f: &FactorialAnovaSpec) -> ([String; 3], bool) {
    let source = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src));
    match source.map(|ds| &ds.archetype) {
        Some(TableArchetype::Grouped(grp)) => {
            let f1 = grp.three_way_grouping.as_ref().map(|g| g.factor_1_name.trim()).filter(|s| !s.is_empty()).unwrap_or("Factor A").to_owned();
            let f2 = grp.three_way_grouping.as_ref().map(|g| g.factor_2_name.trim()).filter(|s| !s.is_empty()).unwrap_or("Factor B").to_owned();
            let f3 = if grp.row_factor_title.trim().is_empty() { String::from("Row Factor") } else { grp.row_factor_title.trim().to_owned() };
            ([f1, f2, f3], false)
        }
        Some(TableArchetype::MultipleVariables(mv)) => {
            let name_at = |axis: usize, fallback: &str| {
                f.multifactor_columns
                    .get(axis)
                    .and_then(|&c| mv.variables.get(c))
                    .map(|v| v.title.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(fallback)
                    .to_owned()
            };
            ([name_at(0, "Factor 1"), name_at(1, "Factor 2"), name_at(2, "Factor 3")], true)
        }
        _ => ([String::from("Factor A"), String::from("Factor B"), String::from("Row Factor")], false),
    }
}

/// Render the 3 within-subject factor checkboxes (`edit.fac.rm3.{0,1,2}`) for three-way ANOVA
/// inside the Repeated Measures tab, keeping `three_way_rm_factors` and `repeated_measures` in sync.
pub(super) fn render_factorial_three_way_rm_controls(
    form: &mut FormCtx<'_>,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    f: &FactorialAnovaSpec,
    intents: &mut PendingUiIntents,
) {
    let flags = effective_three_way_rm_flags(f);
    let (names, is_mv) = three_way_factor_names(doc, spec, f);
    form.section_title_with_tooltip(
        "Repeated-Measures Factors (Three-Way)",
        "Check every factor measured repeatedly on the same subjects. Unchecked factors are treated as between-subjects factors.",
    );
    let en = ControlEnablement::enabled();
    for (idx, name) in names.iter().enumerate() {
        let wid = format!("edit.fac.rm3.{idx}");
        let lbl = format!("Repeated measures on {name}");
        let tip = format!("Treat \"{name}\" as a within-subjects (repeated-measures) factor.");
        if form.modal_checkbox_with_tooltip(&wid, &lbl, flags[idx], &en, &tip) {
            let mut next = flags;
            next[idx] = !next[idx];
            let any_rm = next.iter().any(|&v| v);
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FactorialAnova(fa) = kind {
                    fa.three_way_rm_factors = any_rm.then_some(next);
                    if is_mv {
                        fa.repeated_measures = RepeatedMeasuresDesign::None;
                        fa.mixed_effects_reml = false;
                        fa.residual_covariance = ResidualCovariance::CompoundSymmetry;
                    } else {
                        fa.repeated_measures = sync_grouped_repeated_measures_from_three_way(next);
                    }
                }
            });
        }
    }
    if is_mv {
        render_muted_status_note(
            form,
            "edit.fac.rm3.mv_note",
            "Multiple Variables three-way repeated measures matches subjects using a Label column as subject ID.",
        );
    }
}
