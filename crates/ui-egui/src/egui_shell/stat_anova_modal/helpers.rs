//! Shared helpers, localization lookups, clipped/selectable text, and multiplicity dropdown for `stat_anova_modal`.

use curvebook_doc::{MultiplicityMethod, ProjectDocument, SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use egui::{Color32, FontId, Response, Ui};
use serde_json::json;

use crate::egui_shell::ui_kit::record_widget;
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::r1b_post_hoc_option_enabled;

use super::super::form_ctx::{FormCtx, StepperRowSpec};
use super::super::widgets::dropdown;
use super::super::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, StatParamsIntent, UiIntent};
use super::{AnovaModalTab, TabRenderCtx};

fn post_hoc_method_key(method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => "stat_params.post_hoc.none",
        MultiplicityMethod::TukeyHsd => "stat_params.post_hoc.tukey",
        MultiplicityMethod::Dunnett { .. } => "stat_params.post_hoc.dunnett",
        MultiplicityMethod::Sidak => "stat_params.post_hoc.sidak",
        MultiplicityMethod::Bonferroni => "stat_params.post_hoc.bonferroni",
        MultiplicityMethod::HolmBonferroni => "stat_params.post_hoc.holm_bonferroni",
        MultiplicityMethod::Hochberg => "stat_params.post_hoc.hochberg",
        MultiplicityMethod::Hommel => "stat_params.post_hoc.hommel",
        MultiplicityMethod::HolmSidak => "stat_params.post_hoc.holm_sidak",
        MultiplicityMethod::DunnettT3 => "stat_params.post_hoc.dunnett_t3",
        MultiplicityMethod::GamesHowell => "stat_params.post_hoc.games_howell",
        MultiplicityMethod::TamhaneT2 => "stat_params.post_hoc.tamhane_t2",
        MultiplicityMethod::DunnRankSum => "stat_params.post_hoc.dunn",
        MultiplicityMethod::LinearTrend => "stat_params.post_hoc.linear_trend",
        MultiplicityMethod::BenjaminiHochbergFdr => "stat_params.post_hoc.bh",
        MultiplicityMethod::BenjaminiYekutieliFdr => "stat_params.post_hoc.by",
        MultiplicityMethod::TwoStageBkyFdr => "stat_params.post_hoc.bky",
        MultiplicityMethod::NewmanKeuls => "stat_params.post_hoc.newman_keuls",
        MultiplicityMethod::Duncan => "stat_params.post_hoc.duncan",
        MultiplicityMethod::FisherLsd => "stat_params.post_hoc.fisher_lsd",
        MultiplicityMethod::Scheffe => "stat_params.post_hoc.scheffe",
    }
}

pub(in crate::egui_shell) fn post_hoc_banner_name(locale: &str, method: MultiplicityMethod) -> &'static str {
    tr(locale, post_hoc_method_key(method))
}

/// Concise, localized one-line hover help explaining each multiple-comparison choice (`R10.49`).
#[must_use]
pub fn multiplicity_hover_help(locale: &str, method: MultiplicityMethod) -> &'static str {
    match method {
        MultiplicityMethod::None => tr(locale, "stat_params.post_hoc.help.none"),
        MultiplicityMethod::TukeyHsd => tr(locale, "stat_params.post_hoc.help.tukey"),
        MultiplicityMethod::Dunnett { .. } => tr(locale, "stat_params.post_hoc.help.dunnett"),
        MultiplicityMethod::DunnRankSum => tr(locale, "stat_params.post_hoc.help.dunn"),
        MultiplicityMethod::Bonferroni => tr(locale, "stat_params.post_hoc.help.bonferroni"),
        MultiplicityMethod::HolmBonferroni => tr(locale, "stat_params.post_hoc.help.holm_bonferroni"),
        MultiplicityMethod::Hochberg => tr(locale, "stat_params.post_hoc.help.hochberg"),
        MultiplicityMethod::Hommel => tr(locale, "stat_params.post_hoc.help.hommel"),
        MultiplicityMethod::Sidak => tr(locale, "stat_params.post_hoc.help.sidak"),
        MultiplicityMethod::HolmSidak => tr(locale, "stat_params.post_hoc.help.holm_sidak"),
        MultiplicityMethod::Duncan => tr(locale, "stat_params.post_hoc.help.duncan"),
        MultiplicityMethod::Scheffe => tr(locale, "stat_params.post_hoc.help.scheffe"),
        MultiplicityMethod::FisherLsd => tr(locale, "stat_params.post_hoc.help.fisher_lsd"),
        MultiplicityMethod::GamesHowell => tr(locale, "stat_params.post_hoc.help.games_howell"),
        MultiplicityMethod::DunnettT3 => tr(locale, "stat_params.post_hoc.help.dunnett_t3"),
        MultiplicityMethod::TamhaneT2 => tr(locale, "stat_params.post_hoc.help.tamhane_t2"),
        MultiplicityMethod::BenjaminiHochbergFdr => tr(locale, "stat_params.post_hoc.help.bh"),
        MultiplicityMethod::TwoStageBkyFdr => tr(locale, "stat_params.post_hoc.help.bky"),
        MultiplicityMethod::BenjaminiYekutieliFdr => tr(locale, "stat_params.post_hoc.help.by"),
        MultiplicityMethod::NewmanKeuls => tr(locale, "stat_params.post_hoc.help.newman_keuls"),
        MultiplicityMethod::LinearTrend => tr(locale, "stat_params.post_hoc.help.linear_trend"),
    }
}

pub(super) fn render_multiplicity_dropdown(
    form: &mut FormCtx<'_>,
    rc: &TabRenderCtx<'_>,
    reml_active: bool,
    salt: &str,
    intents: &mut PendingUiIntents,
) {
    let selected_text = post_hoc_banner_name(rc.locale, rc.anova.multiplicity.method);
    let options: [(&str, MultiplicityMethod); 17] = [
        ("tukey", MultiplicityMethod::TukeyHsd),
        ("dunnett", MultiplicityMethod::Dunnett { control_column: rc.ep.control_column }),
        ("dunn", MultiplicityMethod::DunnRankSum),
        ("bonferroni", MultiplicityMethod::Bonferroni),
        ("holm_bonferroni", MultiplicityMethod::HolmBonferroni),
        ("hochberg", MultiplicityMethod::Hochberg),
        ("hommel", MultiplicityMethod::Hommel),
        ("sidak", MultiplicityMethod::Sidak),
        ("holm_sidak", MultiplicityMethod::HolmSidak),
        ("duncan", MultiplicityMethod::Duncan),
        ("scheffe", MultiplicityMethod::Scheffe),
        ("fisher_lsd", MultiplicityMethod::FisherLsd),
        ("games_howell", MultiplicityMethod::GamesHowell),
        ("bh", MultiplicityMethod::BenjaminiHochbergFdr),
        ("bky", MultiplicityMethod::TwoStageBkyFdr),
        ("by", MultiplicityMethod::BenjaminiYekutieliFdr),
        ("none", MultiplicityMethod::None),
    ];

    let tokens = form.tokens;
    let cb = dropdown(salt, selected_text).width((form.ui.available_width() - 8.0).clamp_or_lo(120.0, 260.0)).emphasized_border(true).show_ui(
        form.ui,
        |ui| {
            for (slug, method) in options {
                let lbl = post_hoc_banner_name(rc.locale, method);
                let en = r1b_post_hoc_option_enabled(rc.ep.assume_gaussian, reml_active, method);
                let resp = ui.add_enabled(en.enabled, egui::Button::selectable(rc.anova.multiplicity.method == method, lbl));
                if !ui.clip_rect().intersects(resp.rect) {
                    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_hidden());
                }
                let tip = multiplicity_hover_help(rc.locale, method);
                let spec = if let Some(reason) = en.disabled_reason.as_deref() {
                    crate::egui_shell::ui_kit::TooltipSpec::new(lbl).with_disabled_reason(reason)
                } else {
                    crate::egui_shell::ui_kit::TooltipSpec::new(lbl).with_summary(tip)
                };
                let resp = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, spec);
                if en.enabled && resp.clicked() {
                    intents.push(UiIntent::StatParams(StatParamsIntent::SetMultiplicityMethod { slug: slug.to_owned() }));
                }
            }
        },
    );
    if let Some(popup_resp) = &cb.popup_response {
        let popup_rect = popup_resp.rect;
        let clipped = if form.meta.viewport_rect.is_positive() { form.meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
        if clipped.is_positive() {
            popup_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Menu, true, "Multiplicity Method"));
            form.meta.record(FrameInspectNodeMeta {
                egui_id: popup_resp.id,
                accesskit_id: popup_resp.id.accesskit_id(),
                widget_id: format!("popup.{salt}"),
                role: String::from("listbox"),
                label: String::from("Multiplicity Method"),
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
    let vis_clip = if form.meta.viewport_rect.is_positive() { form.ui.clip_rect().intersect(form.meta.viewport_rect) } else { form.ui.clip_rect() };
    if !vis_clip.intersects(cb.response.rect) {
        form.ui.ctx().accesskit_node_builder(cb.response.id, |node| node.set_hidden());
    }
    record_widget(
        form.ui,
        form.meta,
        &cb.response,
        crate::egui_shell::ui_kit::WidgetMetaSpec {
            value: Some(json!(selected_text)),
            ellipsized: cb.ellipsized,
            full_label: cb.ellipsized.then_some(selected_text),
            ..crate::egui_shell::ui_kit::WidgetMetaSpec::new("edit.multiplicity_method", "combobox", selected_text, form.z_layer)
        },
    );
}

pub(super) fn render_alpha_stepper(form: &mut FormCtx<'_>, rc: &TabRenderCtx<'_>, intents: &mut PendingUiIntents) {
    let alpha = (1.0 - rc.conf_pct / 100.0).clamp_or_lo(0.0001, 0.9899);
    let alpha_label = tr(rc.locale, "stat_params.label.alpha");
    let alpha_txt = crate::grid_view::localize_decimal_str(format!("{alpha:.4}"), rc.locale_preset);
    let step = form.stepper_row(StepperRowSpec::new("edit.alpha", alpha_label, &alpha_txt));
    if step != 0 {
        let next_alpha = (alpha + 0.01 * f64::from(step)).clamp_or_lo(0.0001, 0.9899);
        let next_conf = ((1.0 - next_alpha) * 100.0).clamp_or_lo(1.01, 99.99);
        if let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(next_conf) {
            intents.push(UiIntent::SetEditParamsConfidence { level });
        }
    }
}

pub(super) fn modal_clipped_text(form: &mut FormCtx<'_>, widget_id: &str, role: &str, text: &str, font_size: f32, color: Color32, record_meta: bool) {
    let max_w = form.ui.available_width().max(24.0);
    let _ = form.clipped_label(super::super::ui_kit::ClippedLabelSpec {
        widget_id,
        role,
        text,
        max_w,
        fixed_width: false,
        min_h: 18.0,
        font: FontId::proportional(font_size),
        color,
        z_layer: form.z_layer,
        tooltip: None,
        record_meta,
        record_value: true,
        skip_offscreen: false,
    });
}

pub(in crate::egui_shell) use curvebook_ui_kit::widgets::{ClippedTextSpec, render_clipped_text};

/// Render a wrapping, selectable status/warning/error label with `FrameInspectMeta` registration
/// so users can highlight and copy modal diagnostics (`Cmd/Ctrl+C`).
pub(in crate::egui_shell) fn render_selectable_status_text(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ClippedTextSpec<'_>) -> Response {
    let mut resp = ui.add(egui::Label::new(egui::RichText::new(spec.text).size(spec.font_size).color(spec.color)).wrap().selectable(true));
    if let Some(tip) = spec.tooltip {
        let tokens = crate::egui_shell::Tokens::get(ui.ctx());
        resp = crate::egui_shell::ui_kit::show_tooltip(&resp, &tokens, crate::egui_shell::ui_kit::TooltipSpec::new(tip));
    }
    if spec.record_meta {
        record_widget(
            ui,
            meta,
            &resp,
            crate::egui_shell::ui_kit::WidgetMetaSpec {
                value: Some(json!(spec.text)),
                enabled: ui.is_enabled(),
                ..crate::egui_shell::ui_kit::WidgetMetaSpec::new(spec.widget_id, spec.role, spec.text, spec.z_layer)
            },
        );
    }
    resp
}

pub(in crate::egui_shell) fn column_titles_for_draft(doc: &ProjectDocument, src_id: Option<&SheetId>) -> Vec<String> {
    let Some(id) = src_id else {
        return Vec::new();
    };
    let Some(ds) = doc.data_sheet(id).or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref())) else {
        return Vec::new();
    };
    match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Xy(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|c| c.title.clone()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| v.title.clone()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.title.clone()).collect(),
    }
}

/// Column titles indexed from `X = 0`, `Y0 = 1`, ... on `XyTable` (matching `PassingBablok` and
/// `Multivariate` analyses); identical to [`column_titles_for_draft`] on all other archetypes.
pub(in crate::egui_shell) fn xy_with_x_column_titles(doc: &ProjectDocument, src_id: Option<&SheetId>) -> Vec<String> {
    if let Some(ds) = src_id.and_then(|id| doc.resolve_source_data_sheet(id))
        && let TableArchetype::Xy(xy) = &ds.archetype
    {
        let mut titles = Vec::with_capacity(1 + xy.data_sets.len());
        let x_title = xy.x_title.trim();
        titles.push(if x_title.is_empty() { String::from("X") } else { x_title.to_owned() });
        for (i, col) in xy.data_sets.iter().enumerate() {
            let t = col.title.trim();
            titles.push(if t.is_empty() { format!("Y{}", i + 1) } else { t.to_owned() });
        }
        return titles;
    }
    column_titles_for_draft(doc, src_id)
}

pub(super) fn tab_label(locale: &str, tab: AnovaModalTab) -> &str {
    match tab {
        AnovaModalTab::ExperimentalDesign => tr(locale, "stat_params.tab.experimental_design"),
        AnovaModalTab::AssumptionsAndTest => tr(locale, "stat_params.tab.repeated_measures"),
        AnovaModalTab::MultipleComparisons => tr(locale, "stat_params.tab.multiple_comparisons"),
        AnovaModalTab::Options => tr(locale, "stat_params.tab.options"),
        AnovaModalTab::ResidualsAndPlots => tr(locale, "stat_params.tab.diagnostics"),
    }
}

pub(super) fn localized_modal_title(locale: &str) -> String {
    let params = tr(locale, "anova.parameters_prefix");
    let family = tr(locale, "analysis.one_way_anova");
    format!("{params}: {family}")
}
