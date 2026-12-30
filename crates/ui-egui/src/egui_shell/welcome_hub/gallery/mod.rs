//! Archetype schema composer, starter templates, sample fixtures, clone pipeline, and vector preview (`§8.1`, `R15.3`).

use curvebook_doc::{
    Cell, CellValue, ColumnDesignHint, ColumnTable, DataSetColumn, DataSheet, GraphSheet, GroupedTable, InfoSheet, ProjectDocument, ResultSheet,
    SequenceProgression, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, VariableSource, XColumnMode, XyTable,
};
use curvebook_format::save_template_bytes;
use curvebook_math::SafeClamp;
use egui::{Align, CornerRadius, FontId, Id, Key, Layout, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use super::{
    ActionButtonSpec, ArchRailButtonSpec, DisclosureButtonSpec, LabelSpec, StepperSpec, WelcomeArchetypeChoice, WelcomeHubEguiState,
    WelcomeImportSource, WelcomeLeftMode, WelcomeMiddleCtx, WelcomeSchemaDraft, begin_pending_open, clear_pending_open, rect_visible_in_clip,
    render_action_button, render_check_toggle_mut, render_clipped_text_label, render_disclosure_button, render_glyph_row_button, render_int_stepper,
    render_pill_button, render_plain_clipped_label, render_plain_clipped_label_w, render_radio_grid_2col, render_radio_list, render_title_field,
    render_wrapped_status_text,
};
use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::i18n::{table_kind_label, tr_or_fallback};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::{SAMPLE_FIXTURES, SampleFixtureDescriptor, instantiate_sample_fixture, sample_fixture_instructional_note};

/// Starter `.cbtemplate` preset rendered inside `WelcomeLeftMode::StarterTemplates`.
mod builders;
mod clone_pipeline;
mod preview;

pub(super) use builders::{build_empty_create_params, build_starter_template_bytes, dispatch_sample_by_index};
pub use builders::{build_sample_creation_intent, build_sample_creation_intent_with_options};
#[cfg(test)]
pub(super) use builders::{dispatch_sample_creation, dispatch_sample_creation_from};
pub use clone_pipeline::{CloneExternalDonorInfo, CloneExternalDonorState};
pub(super) use clone_pipeline::{build_clone_pipeline_params, ensure_clone_source_default, render_clone_options_submodal};
#[cfg(test)]
pub(super) use clone_pipeline::{format_clone_pipeline_summary, info_override_capability, sync_clone_replicates_for_source};

fn render_usize_stepper(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: StepperSpec<'_, usize>) -> usize {
    let start = i64::try_from(*spec.range.start()).unwrap_or(0);
    let end = i64::try_from(*spec.range.end()).unwrap_or(i64::MAX);
    let val = i64::try_from(spec.value).unwrap_or(start);
    let out = render_int_stepper(
        ui,
        tokens,
        meta,
        StepperSpec { widget_id: spec.widget_id, label: spec.label, value: val, range: start..=end, enabled: spec.enabled, z_layer: spec.z_layer },
    );
    usize::try_from(out).unwrap_or(*spec.range.start())
}
pub(super) use preview::render_right_pane;

use clone_pipeline::render_middle_clone_pipeline;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StarterTemplateSpec {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    pub(super) archetype: WelcomeArchetypeChoice,
    pub(super) summary: &'static str,
}

pub(super) const STARTER_TEMPLATES: [StarterTemplateSpec; 4] = [
    StarterTemplateSpec {
        id: "dose_response_ic50",
        title: "Dose-Response IC50",
        archetype: WelcomeArchetypeChoice::Xy,
        summary: "XY table (triplicate Y) + linked XY graph + dose-response info sheet",
    },
    StarterTemplateSpec {
        id: "paired_treatment_column",
        title: "Paired Before / After",
        archetype: WelcomeArchetypeChoice::Column,
        summary: "Paired Column table + linked Column comparison plot + protocol notes",
    },
    StarterTemplateSpec {
        id: "kaplan_meier_cohort",
        title: "Kaplan–Meier Survival",
        archetype: WelcomeArchetypeChoice::Survival,
        summary: "2-cohort Survival table (1=event, 0=censored) + step curve scaffold",
    },
    StarterTemplateSpec {
        id: "two_way_grouped",
        title: "Two-Way Grouped Assay",
        archetype: WelcomeArchetypeChoice::Grouped,
        summary: "Grouped factorial table (triplicate subcolumns) + grouped bar graph",
    },
];

pub(super) fn apply_archetype_selection(state: &mut WelcomeHubEguiState, arch: WelcomeArchetypeChoice) {
    clear_pending_open(state);
    state.left_mode = WelcomeLeftMode::NewTableArchetype(arch);
    state.schema.archetype = arch;
    state.schema.entry_mode_sample = false;
    state.sample_error = None;
    if arch.is_additional() {
        state.additional_table_types_open = true;
    }
    if matches!(arch, WelcomeArchetypeChoice::PartsOfWhole) {
        state.schema.cols = 1;
    } else if state.schema.cols < 2 {
        state.schema.cols = 3;
    }
    if matches!(arch, WelcomeArchetypeChoice::Grouped) && state.schema.y_subcolumn_kind == 0 {
        state.schema.y_subcolumn_kind = 1;
    }
}

pub(super) fn render_middle_new_table(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>, arch: WelcomeArchetypeChoice) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let row_h = tokens.metrics.min_hit_target_pt;

    ui.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
    render_clipped_text_label(
        ui,
        "welcome.section.table_type",
        tr(locale, "welcome.section.table_type"),
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        tokens.text_strong,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xxs);

    let chip_w = ((content_w - 6.0) * 0.5).max(56.0);
    for pair in WelcomeArchetypeChoice::PRIMARY.chunks(2) {
        if rect_visible_in_clip(ui, Vec2::new(content_w, row_h)) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for &choice in pair {
                    let selected = arch == choice;
                    if render_arch_rail_button(
                        ui,
                        tokens,
                        cx.meta,
                        ArchRailButtonSpec { arch: choice, width: chip_w, selected, enabled, locale, z_layer },
                    ) && enabled
                    {
                        apply_archetype_selection(cx.state, choice);
                    }
                }
            });
        } else {
            ui.allocate_space(Vec2::new(content_w, row_h));
        }
    }

    if render_disclosure_button(
        ui,
        tokens,
        cx.meta,
        DisclosureButtonSpec {
            width: content_w,
            widget_id: "welcome.arch.additional_toggle",
            label: tr(locale, "welcome.section.additional_tables"),
            open: cx.state.additional_table_types_open,
            enabled,
            z_layer,
        },
    ) && enabled
    {
        cx.state.additional_table_types_open = !cx.state.additional_table_types_open;
    }

    if cx.state.additional_table_types_open {
        ui.add_space(tokens.metrics.space_xxs);
        for choice in WelcomeArchetypeChoice::ADDITIONAL {
            let selected = arch == choice;
            if render_arch_rail_button(ui, tokens, cx.meta, ArchRailButtonSpec { arch: choice, width: content_w, selected, enabled, locale, z_layer })
                && enabled
            {
                apply_archetype_selection(cx.state, choice);
            }
            ui.add_space(tokens.metrics.space_xxs);
        }
    }

    ui.add_space(tokens.metrics.space_xs);
    render_title_field(ui, cx, arch.label(locale));
    ui.add_space(tokens.metrics.space_xs);

    let active_arch = match cx.state.left_mode {
        WelcomeLeftMode::NewTableArchetype(a) => a,
        _ => arch,
    };
    render_archetype_schema_controls(ui, cx, active_arch);
}

pub(super) fn render_middle_import_data(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let external_rejected = matches!(cx.app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);

    render_clipped_text_label(
        ui,
        "welcome.import.heading",
        tr(locale, "welcome.import.heading"),
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        tokens.text_strong,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);
    render_clipped_text_label(
        ui,
        "welcome.import.subtitle",
        tr(locale, "welcome.import.subtitle"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);

    for src in WelcomeImportSource::ALL {
        let selected = cx.state.import_source == src;
        if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(src.widget_id(), src.label(locale), selected, enabled, z_layer))
            && enabled
        {
            cx.state.import_source = src;
            cx.state.open_file_error = None;
        }
        ui.add_space(tokens.metrics.space_xxs);
    }

    ui.add_space(tokens.metrics.space_xs);
    render_plain_clipped_label(ui, cx.state.import_source.summary(locale), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);

    if external_rejected && cx.state.import_source.requires_external_file() {
        ui.add_space(tokens.metrics.space_xs);
        render_wrapped_status_text(
            ui,
            "welcome.import.policy_notice",
            "External file access is disabled by host security policy.",
            tokens.text_muted,
            false,
            z_layer,
            cx.meta,
        );
    }

    if let Some(err_msg) = cx.state.open_file_error.as_deref() {
        ui.add_space(tokens.metrics.space_xs);
        render_wrapped_status_text(ui, "welcome.import.error", err_msg, tokens.error, true, z_layer, cx.meta);
    }
}

fn render_sample_example_mode_switcher(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let row_h = tokens.metrics.min_hit_target_pt;
    let seg_w = ((content_w - 6.0) * 0.5).max(52.0);
    let example_sel = matches!(cx.state.left_mode, WelcomeLeftMode::OpenExample);
    let sample_sel = matches!(cx.state.left_mode, WelcomeLeftMode::SampleData);
    if rect_visible_in_clip(ui, Vec2::new(content_w, row_h)) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if render_pill_button(
                ui,
                seg_w,
                tokens,
                cx.meta,
                LabelSpec::tab("welcome.mode.open_example", tr(locale, "welcome.mode.open_example"), example_sel, enabled, z_layer)
                    .command("ui.project.openExample"),
            ) && enabled
            {
                clear_pending_open(cx.state);
                cx.state.left_mode = WelcomeLeftMode::OpenExample;
                cx.state.sample_error = None;
            }
            if render_pill_button(
                ui,
                seg_w,
                tokens,
                cx.meta,
                LabelSpec::tab("welcome.sample.tab_datasets", tr(locale, "welcome.mode.sample_data"), sample_sel, enabled, z_layer),
            ) && enabled
            {
                clear_pending_open(cx.state);
                cx.state.left_mode = WelcomeLeftMode::SampleData;
                cx.state.sample_error = None;
            }
        });
    } else {
        ui.allocate_space(Vec2::new(content_w, row_h));
    }
}

pub(super) fn render_middle_open_example(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;

    render_clipped_text_label(
        ui,
        "welcome.example.heading",
        tr(locale, "welcome.mode.open_example"),
        FontId::proportional(tokens.metrics.font_ui_body_pt),
        tokens.text_strong,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);
    render_clipped_text_label(
        ui,
        "welcome.example.subtitle",
        tr(locale, "welcome.example.subtitle"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);

    let examples = curvebook_engine::EXAMPLE_PROJECTS;
    let sel_idx = cx.state.schema.selected_example_index.min(examples.len().saturating_sub(1));
    for (idx, ex) in examples.iter().enumerate() {
        let wid = format!("welcome.example.{}", ex.slug);
        if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(&wid, ex.title, idx == sel_idx, enabled, z_layer)) && enabled {
            cx.state.schema.selected_example_index = idx;
            cx.state.schema.archetype = WelcomeArchetypeChoice::from_table_kind(ex.archetype);
        }
        ui.add_space(tokens.metrics.space_xxs);
    }

    if let Some(chosen) = examples.get(sel_idx) {
        ui.add_space(tokens.metrics.space_xs);
        render_wrapped_status_text(ui, "welcome.example.summary", chosen.summary, tokens.text_muted, false, z_layer, cx.meta);
        ui.add_space(tokens.metrics.space_xs);
        let hint = match cx.state.schema.example_open_mode {
            curvebook_engine::ExampleOpenMode::StarterData => chosen.starter_hint,
            curvebook_engine::ExampleOpenMode::CompleteProject => tr(locale, "welcome.example.live_edit_hint"),
        };
        render_wrapped_status_text(ui, "welcome.example.hint", hint, tokens.text_primary, false, z_layer, cx.meta);
    }
}

pub(super) fn render_middle_sample_data(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;

    render_clipped_text_label(
        ui,
        "welcome.sample.heading",
        tr(locale, "welcome.mode.sample_data"),
        FontId::proportional(tokens.metrics.font_ui_body_pt),
        tokens.text_strong,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);
    render_sample_example_mode_switcher(ui, cx);
    ui.add_space(tokens.metrics.space_xs);
    render_clipped_text_label(
        ui,
        "welcome.sample.subtitle",
        tr(locale, "welcome.sample.subtitle"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);

    let sel_idx = cx.state.schema.selected_sample_index.min(SAMPLE_FIXTURES.len().saturating_sub(1));
    for (idx, fx) in SAMPLE_FIXTURES.iter().enumerate() {
        let wid = format!("welcome.sample.{}", fx.id);
        if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(&wid, fx.title, idx == sel_idx, enabled, z_layer)) && enabled {
            cx.state.schema.selected_sample_index = idx;
            cx.state.schema.archetype = WelcomeArchetypeChoice::from_table_kind(fx.kind);
            cx.state.sample_error = None;
        }
        ui.add_space(tokens.metrics.space_xxs);
    }

    let chosen_hint = if let Some(chosen) = SAMPLE_FIXTURES.get(sel_idx) {
        ui.add_space(tokens.metrics.space_xs);
        let detail = format!("{}: {}", table_kind_label(locale, chosen.kind), chosen.summary);
        render_plain_clipped_label(ui, &detail, FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
        chosen.title
    } else {
        ""
    };

    if !SAMPLE_FIXTURES.is_empty() {
        ui.add_space(tokens.metrics.space_xs);
        render_check_toggle_mut(
            ui,
            tokens,
            cx.meta,
            "welcome.toggle.sample_notes",
            tr_or_fallback(locale, "welcome.toggle.sample_notes", "Include instructional note"),
            &mut cx.state.schema.include_sample_notes,
            (enabled, None, z_layer),
        );
    }

    if let Some(err_msg) = cx.state.sample_error.as_deref() {
        ui.add_space(tokens.metrics.space_xs);
        render_wrapped_status_text(ui, "welcome.sample.error", err_msg, tokens.error, true, z_layer, cx.meta);
    }

    ui.add_space(tokens.metrics.space_xs);
    render_title_field(ui, cx, chosen_hint);
}

pub(super) fn render_middle_reuse_analysis(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let row_h = tokens.metrics.min_hit_target_pt;
    let has_data = !cx.app.document().data_sheets.is_empty();

    render_clipped_text_label(
        ui,
        "welcome.reuse.heading",
        tr(locale, "welcome.mode.reuse"),
        FontId::proportional(tokens.metrics.font_ui_body_pt),
        tokens.text_strong,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xxs);
    render_clipped_text_label(
        ui,
        "welcome.reuse.subtitle",
        tr(locale, "welcome.reuse.subtitle"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);

    let seg_w = ((content_w - 6.0) * 0.5).max(52.0);
    let tpl_sel = matches!(cx.state.left_mode, WelcomeLeftMode::StarterTemplates);
    let clone_sel = matches!(cx.state.left_mode, WelcomeLeftMode::ClonePipeline);
    let external_allowed = !matches!(cx.app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);
    let clone_enabled = enabled && (has_data || external_allowed);
    if rect_visible_in_clip(ui, Vec2::new(content_w, row_h)) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if render_pill_button(
                ui,
                seg_w,
                tokens,
                cx.meta,
                LabelSpec::tab("welcome.mode.template", tr(locale, "welcome.reuse.new_from_template"), tpl_sel, enabled, z_layer),
            ) && enabled
            {
                clear_pending_open(cx.state);
                cx.state.left_mode = WelcomeLeftMode::StarterTemplates;
                cx.state.reuse_prefers_clone = false;
                cx.state.template_error = None;
            }
            if render_pill_button(
                ui,
                seg_w,
                tokens,
                cx.meta,
                LabelSpec::tab("welcome.mode.clone", tr(locale, "btn.clone_pipeline"), clone_sel, clone_enabled, z_layer)
                    .disabled_reason((!has_data && !external_allowed).then_some("Create or open a Data table before cloning a pipeline")),
            ) && clone_enabled
            {
                clear_pending_open(cx.state);
                cx.state.left_mode = WelcomeLeftMode::ClonePipeline;
                cx.state.reuse_prefers_clone = true;
                if !has_data && external_allowed {
                    cx.state.clone_donor.external = true;
                }
                ensure_clone_source_default(cx.app, cx.state);
            }
        });
    } else {
        ui.allocate_space(Vec2::new(content_w, row_h));
    }
    ui.add_space(tokens.metrics.space_md);

    match cx.state.left_mode {
        WelcomeLeftMode::ClonePipeline => render_middle_clone_pipeline(ui, cx),
        _ => render_middle_starter_templates(ui, cx),
    }
}

fn render_archetype_schema_controls(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>, arch: WelcomeArchetypeChoice) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;

    match arch {
        WelcomeArchetypeChoice::Xy => {
            render_clipped_text_label(
                ui,
                "welcome.section.x_column",
                tr(locale, "welcome.section.x_column"),
                crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
                tokens.text_strong,
                z_layer,
                cx.meta,
            );
            let primary_x_opts =
                [("welcome.x_mode.numbers", tr(locale, "welcome.x_mode.numbers")), ("welcome.x_mode.numbers_error", "Numbers + X Error")];
            let more_x_opts = [
                (2usize, "welcome.x_mode.dates", tr(locale, "welcome.x_mode.dates")),
                (3usize, "welcome.x_mode.elapsed", tr(locale, "welcome.x_mode.elapsed")),
                (4usize, "welcome.x_mode.sequence", tr(locale, "welcome.x_mode.sequence")),
            ];
            if let Some(idx) =
                render_radio_grid_2col(ui, content_w, tokens, cx.meta, &primary_x_opts, cx.state.schema.x_mode_kind, (enabled, z_layer))
            {
                cx.state.schema.x_mode_kind = idx;
            }
            let active_more_x = more_x_opts.iter().find(|(idx, _, _)| *idx == cx.state.schema.x_mode_kind).map(|(_, _, lbl)| *lbl);
            let more_x_base = tr_or_fallback(locale, "welcome.section.more_x_formats", "More X formats");
            let more_x_label = match active_more_x {
                Some(sel) if !cx.state.more_x_formats_open => format!("{more_x_base} ({sel})"),
                _ => more_x_base.to_owned(),
            };
            if render_disclosure_button(
                ui,
                tokens,
                cx.meta,
                DisclosureButtonSpec {
                    width: content_w,
                    widget_id: "welcome.x_mode.more_toggle",
                    label: &more_x_label,
                    open: cx.state.more_x_formats_open,
                    enabled,
                    z_layer,
                },
            ) && enabled
            {
                cx.state.more_x_formats_open = !cx.state.more_x_formats_open;
            }
            if cx.state.more_x_formats_open
                && let Some(idx) =
                    render_radio_list(ui, content_w, tokens, cx.meta, &more_x_opts, cx.state.schema.x_mode_kind, (enabled, z_layer, 2.0))
            {
                cx.state.schema.x_mode_kind = idx;
            }
            ui.add_space(tokens.metrics.space_xs);
            render_clipped_text_label(
                ui,
                "welcome.section.y_format",
                tr(locale, "welcome.section.y_format"),
                crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
                tokens.text_strong,
                z_layer,
                cx.meta,
            );
            render_subcolumn_selector(ui, cx, true);
            render_dimension_steppers(ui, cx, tr(locale, "welcome.field.datasets"), tr(locale, "welcome.field.rows"), 1..=64);
        }
        WelcomeArchetypeChoice::Column => {
            render_clipped_text_label(
                ui,
                "welcome.section.col_design",
                tr(locale, "welcome.section.col_design"),
                crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
                tokens.text_strong,
                z_layer,
                cx.meta,
            );
            let col_opts = [
                (0, "welcome.design.unpaired", tr(locale, "welcome.design.unpaired")),
                (1, "welcome.design.paired", tr(locale, "welcome.design.paired")),
                (2, "welcome.design.precomputed", tr(locale, "welcome.design.precomputed")),
            ];
            if let Some(idx) = render_radio_list(ui, content_w, tokens, cx.meta, &col_opts, cx.state.schema.col_design_kind, (enabled, z_layer, 2.0))
            {
                cx.state.schema.col_design_kind = idx;
                cx.state.schema.paired_design = idx == 1;
                if idx == 2 {
                    cx.state.schema.y_subcolumn_kind = normalize_summary_subcolumn_kind(cx.state.schema.y_subcolumn_kind);
                }
            }
            if cx.state.schema.col_design_kind == 2 {
                ui.add_space(4.0);
                render_summary_subcolumn_selector(ui, cx);
            }
            ui.add_space(4.0);
            render_dimension_steppers(ui, cx, tr(locale, "welcome.field.datasets"), tr(locale, "welcome.field.rows"), 1..=64);
        }
        WelcomeArchetypeChoice::Grouped => {
            if cx.state.schema.y_subcolumn_kind == 0 {
                cx.state.schema.y_subcolumn_kind = 1;
            }
            render_clipped_text_label(
                ui,
                "welcome.section.y_format",
                tr(locale, "welcome.section.y_format"),
                crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
                tokens.text_strong,
                z_layer,
                cx.meta,
            );
            render_subcolumn_selector(ui, cx, false);
            ui.add_space(4.0);
            render_dimension_steppers(ui, cx, tr(locale, "welcome.field.datasets"), tr(locale, "welcome.field.rows"), 1..=64);
        }
        WelcomeArchetypeChoice::Contingency => {
            render_plain_clipped_label(
                ui,
                "Enter integer frequency counts per cross-tabulated cell.",
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
            );
            ui.add_space(4.0);
            render_dimension_steppers(ui, cx, "Columns", "Rows", 2..=32);
        }
        WelcomeArchetypeChoice::Survival => {
            let t_opts = [(0, "welcome.survival.time_elapsed", tr(locale, "welcome.x_mode.elapsed"))];
            cx.state.schema.survival_time_kind = 0;
            if let Some(idx) = render_radio_list(ui, content_w, tokens, cx.meta, &t_opts, 0, (enabled, z_layer, 2.0)) {
                cx.state.schema.survival_time_kind = idx;
            }
            ui.add_space(4.0);
            cx.state.schema.survival_event_code = render_int_stepper(
                ui,
                tokens,
                cx.meta,
                StepperSpec {
                    widget_id: "welcome.survival.event_code",
                    label: "Event code",
                    value: cx.state.schema.survival_event_code,
                    range: -99..=99,
                    enabled,
                    z_layer,
                },
            );
            cx.state.schema.survival_censored_code = render_int_stepper(
                ui,
                tokens,
                cx.meta,
                StepperSpec {
                    widget_id: "welcome.survival.censored_code",
                    label: "Censored code",
                    value: cx.state.schema.survival_censored_code,
                    range: -99..=99,
                    enabled,
                    z_layer,
                },
            );
            if cx.state.schema.survival_event_code == cx.state.schema.survival_censored_code {
                cx.state.schema.survival_censored_code = i64::from(cx.state.schema.survival_event_code == 0);
            }
            render_dimension_steppers(ui, cx, "Cohorts", tr(locale, "welcome.field.rows"), 1..=32);
        }
        WelcomeArchetypeChoice::PartsOfWhole => {
            for line in ["One slice or proportion per category row.", "Analysis computes proportions against column sums automatically."] {
                render_plain_clipped_label(ui, line, FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
            }
            render_dimension_steppers(ui, cx, "Series", "Categories", 1..=16);
        }
        WelcomeArchetypeChoice::MultipleVariables => {
            render_dimension_steppers(ui, cx, "Variables", "Observations", 1..=32);
            ui.add_space(4.0);
            render_clipped_text_label(
                ui,
                "welcome.mv.roles_heading",
                "Initial variable roles",
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
                z_layer,
                cx.meta,
            );
            let shown_vars = cx.state.schema.cols.clamp_or_lo(1, 32);
            if cx.state.schema.mv_role_kinds.len() < shown_vars {
                cx.state.schema.mv_role_kinds.resize(shown_vars, 0);
            }
            let roles = [("Cont", "Continuous"), ("Cat", "Categorical"), ("Lbl", "Label")];
            let chip_w = ((content_w - 58.0) / 3.0).clamp_or_lo(32.0, 68.0);
            let row_h = tokens.metrics.min_hit_target_pt;
            for v_idx in 0..shown_vars {
                if rect_visible_in_clip(ui, Vec2::new(content_w, row_h)) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        render_plain_clipped_label_w(
                            ui,
                            &format!("Var {}", v_idx + 1),
                            40.0,
                            FontId::proportional(tokens.metrics.font_ui_small_pt),
                            tokens.text_primary,
                        );
                        for (r_idx, (short, full)) in roles.iter().enumerate() {
                            let wid = format!("welcome.mv.role.{v_idx}.{full}");
                            if render_pill_button(
                                ui,
                                chip_w,
                                tokens,
                                cx.meta,
                                LabelSpec::radio(&wid, short, cx.state.schema.mv_role_kinds[v_idx] == r_idx, enabled, z_layer),
                            ) && enabled
                            {
                                cx.state.schema.mv_role_kinds[v_idx] = r_idx;
                            }
                        }
                    });
                } else {
                    ui.allocate_space(Vec2::new(content_w, row_h));
                }
                ui.add_space(2.0);
            }
        }
        WelcomeArchetypeChoice::Nested => {
            render_plain_clipped_label(
                ui,
                "Groups contain biological-unit subcolumns with technical rows.",
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
            );
            cx.state.schema.subcols = render_usize_stepper(
                ui,
                tokens,
                cx.meta,
                StepperSpec {
                    widget_id: "welcome.nested.depth",
                    label: "Subcolumn units",
                    value: cx.state.schema.subcols.max(2),
                    range: 2..=64,
                    enabled,
                    z_layer,
                },
            );
            render_dimension_steppers(ui, cx, "Groups", "Technical rows", 2..=32);
        }
    }
}

fn render_subcolumn_selector(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>, allow_single: bool) {
    let locale = cx.app.locale.as_str();
    let summary_opts = [
        (2usize, "welcome.subcol.mean_sd_n", tr(locale, "welcome.subcol.mean_sd_n")),
        (3usize, "welcome.subcol.mean_sem_n", tr(locale, "welcome.subcol.mean_sem_n")),
        (4usize, "welcome.subcol.mean_cv_n", tr(locale, "welcome.subcol.mean_cv_n")),
        (5usize, "welcome.subcol.mean_low_high", tr(locale, "welcome.subcol.mean_low_high")),
        (6usize, "welcome.subcol.upper_lower", tr(locale, "welcome.subcol.upper_lower")),
        (7usize, "welcome.subcol.median_iqr", tr(locale, "welcome.subcol.median_iqr")),
    ];
    if allow_single {
        let primary_y_opts =
            [("welcome.subcol.single", tr(locale, "welcome.subcol.single")), ("welcome.subcol.raw", tr(locale, "welcome.subcol.raw"))];
        if let Some(idx) =
            render_radio_grid_2col(ui, cx.content_w, cx.tokens, cx.meta, &primary_y_opts, cx.state.schema.y_subcolumn_kind, (cx.enabled, cx.z_layer))
        {
            cx.state.schema.y_subcolumn_kind = idx;
        }
    } else {
        let raw_opt = [(1usize, "welcome.subcol.raw", tr(locale, "welcome.subcol.raw"))];
        if let Some(idx) =
            render_radio_list(ui, cx.content_w, cx.tokens, cx.meta, &raw_opt, cx.state.schema.y_subcolumn_kind, (cx.enabled, cx.z_layer, 2.0))
        {
            cx.state.schema.y_subcolumn_kind = idx;
        }
    }
    if cx.state.schema.y_subcolumn_kind == 1 {
        cx.state.schema.subcols = render_usize_stepper(
            ui,
            cx.tokens,
            cx.meta,
            StepperSpec {
                widget_id: "welcome.stepper.replicates",
                label: tr(locale, "welcome.field.replicates"),
                value: cx.state.schema.subcols.max(2),
                range: 1..=256,
                enabled: cx.enabled,
                z_layer: cx.z_layer,
            },
        );
    }
    let active_summary = summary_opts.iter().find(|(idx, _, _)| *idx == cx.state.schema.y_subcolumn_kind).map(|(_, _, lbl)| *lbl);
    let summary_base = tr_or_fallback(locale, "welcome.section.summary_y_formats", "Summary error formats");
    let summary_label = match active_summary {
        Some(sel) if !cx.state.summary_y_formats_open => format!("{summary_base} ({sel})"),
        _ => summary_base.to_owned(),
    };
    if render_disclosure_button(
        ui,
        cx.tokens,
        cx.meta,
        DisclosureButtonSpec {
            width: cx.content_w,
            widget_id: "welcome.subcol.summary_toggle",
            label: &summary_label,
            open: cx.state.summary_y_formats_open,
            enabled: cx.enabled,
            z_layer: cx.z_layer,
        },
    ) && cx.enabled
    {
        cx.state.summary_y_formats_open = !cx.state.summary_y_formats_open;
    }
    if cx.state.summary_y_formats_open
        && let Some(idx) =
            render_radio_list(ui, cx.content_w, cx.tokens, cx.meta, &summary_opts, cx.state.schema.y_subcolumn_kind, (cx.enabled, cx.z_layer, 2.0))
    {
        cx.state.schema.y_subcolumn_kind = idx;
    }
}

const fn normalize_summary_subcolumn_kind(kind: usize) -> usize {
    match kind {
        2 | 3 | 7 => kind,
        _ => 2,
    }
}

fn render_summary_subcolumn_selector(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    cx.state.schema.y_subcolumn_kind = normalize_summary_subcolumn_kind(cx.state.schema.y_subcolumn_kind);
    let opts = [
        (2usize, "welcome.subcol.mean_sd_n", tr(locale, "welcome.subcol.mean_sd_n")),
        (3usize, "welcome.subcol.mean_sem_n", tr(locale, "welcome.subcol.mean_sem_n")),
        (7usize, "welcome.subcol.median_iqr", tr(locale, "welcome.subcol.median_iqr")),
    ];
    if let Some(idx) = render_radio_list(ui, cx.content_w, cx.tokens, cx.meta, &opts, cx.state.schema.y_subcolumn_kind, (cx.enabled, cx.z_layer, 2.0))
    {
        cx.state.schema.y_subcolumn_kind = idx;
    }
}

fn render_dimension_steppers(
    ui: &mut egui::Ui,
    cx: &mut WelcomeMiddleCtx<'_>,
    cols_label: &str,
    rows_label: &str,
    col_range: std::ops::RangeInclusive<usize>,
) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;

    render_clipped_text_label(
        ui,
        "welcome.section.dimensions",
        tr(locale, "welcome.section.dimensions"),
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
        tokens.text_strong,
        z_layer,
        meta,
    );
    state.schema.cols = render_usize_stepper(
        ui,
        tokens,
        meta,
        StepperSpec { widget_id: "welcome.stepper.cols", label: cols_label, value: state.schema.cols, range: col_range, enabled, z_layer },
    );
    state.schema.rows = render_usize_stepper(
        ui,
        tokens,
        meta,
        StepperSpec { widget_id: "welcome.stepper.rows", label: rows_label, value: state.schema.rows, range: 1..=10_000, enabled, z_layer },
    );
}

fn render_middle_starter_templates(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let app = cx.app;
    let locale = app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let external_rejected = matches!(app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);

    render_clipped_text_label(
        ui,
        "welcome.template.heading",
        tr(locale, "welcome.template.heading"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(4.0);
    let sel = cx.state.schema.selected_template_index.min(STARTER_TEMPLATES.len() - 1);
    for (idx, tpl) in STARTER_TEMPLATES.iter().enumerate() {
        let wid = format!("welcome.template.{idx}");
        if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(&wid, tpl.title, idx == sel, enabled, z_layer)) && enabled {
            cx.state.schema.selected_template_index = idx;
            cx.state.schema.archetype = tpl.archetype;
            cx.state.template_error = None;
        }
        ui.add_space(2.0);
    }
    if let Some(chosen) = STARTER_TEMPLATES.get(sel) {
        ui.add_space(4.0);
        render_plain_clipped_label(ui, chosen.summary, FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    }
    if let Some(ref err_msg) = cx.state.template_error {
        ui.add_space(4.0);
        render_wrapped_status_text(ui, "welcome.template.error", err_msg, tokens.error, true, z_layer, cx.meta);
    }
    ui.add_space(6.0);
    render_title_field(ui, cx, "");
    ui.add_space(6.0);
    let open_tpl_enabled = enabled && !external_rejected;
    if render_pill_button(
        ui,
        content_w.min(200.0),
        tokens,
        cx.meta,
        LabelSpec::button("welcome.btn.open_template_file", tr(locale, "welcome.btn.open_template_file"), false, open_tpl_enabled, z_layer)
            .disabled_reason(external_rejected.then_some("External file access is disabled by host security policy")),
    ) && open_tpl_enabled
    {
        cx.state.template_error = None;
        cx.state.open_file_error = None;
        begin_pending_open(app, cx.state, ui.ctx().cumulative_frame_nr(), true);
        cx.intents.push_engine("project.instantiateTemplate", json!({}));
    }
}

fn render_arch_rail_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ArchRailButtonSpec<'_>) -> bool {
    use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconWeight, paint_icon_at};
    let ArchRailButtonSpec { arch, width, selected, enabled, locale, z_layer } = spec;
    let label_spec = LabelSpec::radio(arch.widget_id(), arch.label(locale), selected, enabled, z_layer);
    let icon_id = match arch {
        WelcomeArchetypeChoice::Xy => IconId::ScatterCurve,
        WelcomeArchetypeChoice::Column | WelcomeArchetypeChoice::Grouped => IconId::BarChart,
        WelcomeArchetypeChoice::Survival => IconId::SurvivalSteps,
        WelcomeArchetypeChoice::PartsOfWhole => IconId::ChartDonut,
        _ => IconId::Table,
    };
    let weight = if selected { IconWeight::Fill } else { IconWeight::Regular };
    render_glyph_row_button(ui, width, tokens, meta, label_spec, true, |painter, rect, fg| {
        paint_icon_at(painter, rect.center(), ICON_TEXT_PT, icon_id, weight, fg);
    })
}
