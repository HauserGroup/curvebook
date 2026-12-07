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
    ActionButtonSpec, ArchRailButtonSpec, LabelSpec, StepperSpec, WelcomeArchetypeChoice, WelcomeHubEguiState, WelcomeImportSource, WelcomeLeftMode,
    WelcomeMiddleCtx, WelcomeSchemaDraft, begin_pending_open, clear_pending_open, rect_visible_in_clip, render_action_button,
    render_check_toggle_mut, render_clipped_text_label, render_disclosure_button, render_glyph_row_button, render_i64_stepper, render_pill_button,
    render_plain_clipped_label, render_plain_clipped_label_w, render_radio_grid_2col, render_radio_list, render_title_field, render_usize_stepper,
    render_wrapped_status_text,
};
use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::i18n::{table_kind_label, tr_or_fallback};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::{SAMPLE_FIXTURES, SampleFixtureDescriptor, instantiate_sample_fixture, sample_fixture_instructional_note};

/// Starter `.cbtemplate` preset rendered inside `WelcomeLeftMode::StarterTemplates`.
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
        title: "Kaplan-Meier Survival",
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

fn source_sheet_replicate_count(ds: &DataSheet) -> Option<(usize, std::ops::RangeInclusive<usize>)> {
    match &ds.archetype {
        TableArchetype::Xy(t) => Some((t.y_subcolumn_mode.subcolumn_count().clamp_or_lo(1, 256), 1..=256)),
        TableArchetype::Grouped(t) => Some((t.subcolumn_mode.subcolumn_count().clamp_or_lo(1, 256), 1..=256)),
        TableArchetype::Nested(t) => {
            let units = t.groups.first().map_or(3, |g| g.biological_unit_count()).clamp_or_lo(2, 64);
            Some((units, 2..=64))
        }
        TableArchetype::Column(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::MultipleVariables(_) => None,
    }
}

pub(super) fn clone_override_replicates_capability(ds: &DataSheet, clear_y_values: bool) -> Result<std::ops::RangeInclusive<usize>, &'static str> {
    match &ds.archetype {
        TableArchetype::Xy(t) if t.y_subcolumn_mode.is_pre_summarized() && !clear_y_values => {
            Err("Enable Clear Y response cells to convert pre-summarized subcolumns into raw replicates")
        }
        TableArchetype::Grouped(t) if t.subcolumn_mode.is_pre_summarized() && !clear_y_values => {
            Err("Enable Clear Y response cells to convert pre-summarized subcolumns into raw replicates")
        }
        TableArchetype::Xy(_) | TableArchetype::Grouped(_) => Ok(1..=256),
        TableArchetype::Nested(_) => Ok(2..=64),
        TableArchetype::Column(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::MultipleVariables(_) => Err("Replicate subcolumn overrides only apply to XY, Grouped, and Nested tables"),
    }
}

pub(super) fn sync_clone_replicates_for_source(schema: &mut WelcomeSchemaDraft, ds: &DataSheet) {
    if let Some((count, _range)) = source_sheet_replicate_count(ds) {
        schema.clone_override_replicates_count = count;
    }
    schema.clone_override_replicates = false;
}

pub(super) fn format_clone_pipeline_summary(doc: &ProjectDocument, schema: &WelcomeSchemaDraft, locale: &str) -> String {
    let override_suffix = schema
        .clone_source_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id))
        .and_then(|ds| clone_override_replicates_capability(ds, schema.clone_clear_values).ok())
        .filter(|_| schema.clone_override_replicates)
        .map(|range| {
            let reps = schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end());
            format!(" • {}: {}", tr_or_fallback(locale, "welcome.clone.replicates_count", "Replicates"), reps)
        })
        .unwrap_or_default();
    format!(
        "Links: {} • Data: {} • Analyses: {}{}",
        if schema.clone_include_downstream { "Preserve" } else { "Table only" },
        if schema.clone_clear_values { "Clear" } else { "Copy" },
        if schema.clone_rerun_analyses { "Re-run" } else { "Deferred" },
        override_suffix,
    )
}

pub(super) fn ensure_clone_source_default(app: &UiApp, state: &mut WelcomeHubEguiState) {
    let doc = app.document();
    let valid_existing = state.schema.clone_source_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some());
    if !valid_existing {
        let active_ds = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id));
        let chosen = active_ds.or_else(|| doc.data_sheets.first());
        state.schema.clone_source_sheet_id = chosen.map(|ds| ds.id.clone());
        if let Some(ds) = chosen {
            sync_clone_replicates_for_source(&mut state.schema, ds);
        } else {
            state.schema.clone_override_replicates = false;
        }
    } else if let Some(ds) = state.schema.clone_source_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
        match clone_override_replicates_capability(ds, state.schema.clone_clear_values) {
            Ok(range) => {
                state.schema.clone_override_replicates_count = state.schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end());
            }
            Err(_) => {
                state.schema.clone_override_replicates = false;
            }
        }
    }
}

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

    render_clipped_text_label(
        ui,
        "welcome.section.table_type",
        tr(locale, "welcome.section.table_type"),
        FontId::proportional(tokens.metrics.font_ui_body_pt),
        tokens.text_strong,
        z_layer,
        cx.meta,
    );
    ui.add_space(tokens.metrics.space_xs);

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
        ui.add_space(tokens.metrics.space_xxs);
    }

    if render_disclosure_button(
        ui,
        content_w,
        tokens,
        cx.meta,
        "welcome.arch.additional_toggle",
        tr(locale, "welcome.section.additional_tables"),
        cx.state.additional_table_types_open,
        enabled,
        z_layer,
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
        FontId::proportional(tokens.metrics.font_ui_body_pt),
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
        render_wrapped_status_text(ui, "welcome.import.error", err_msg, tokens.link_red, true, z_layer, cx.meta);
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
        render_wrapped_status_text(ui, "welcome.sample.error", err_msg, tokens.link_red, true, z_layer, cx.meta);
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
    let clone_enabled = enabled && has_data;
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
                    .disabled_reason((!has_data).then_some("Create or open a Data table before cloning a pipeline")),
            ) && clone_enabled
            {
                clear_pending_open(cx.state);
                cx.state.left_mode = WelcomeLeftMode::ClonePipeline;
                cx.state.reuse_prefers_clone = true;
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
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
                z_layer,
                cx.meta,
            );
            let x_opts = [
                ("welcome.x_mode.numbers", tr(locale, "welcome.x_mode.numbers")),
                ("welcome.x_mode.numbers_error", "Numbers + X Error"),
                ("welcome.x_mode.dates", tr(locale, "welcome.x_mode.dates")),
                ("welcome.x_mode.elapsed", tr(locale, "welcome.x_mode.elapsed")),
                ("welcome.x_mode.sequence", tr(locale, "welcome.x_mode.sequence")),
            ];
            if let Some(idx) = render_radio_grid_2col(ui, content_w, tokens, cx.meta, &x_opts, cx.state.schema.x_mode_kind, (enabled, z_layer)) {
                cx.state.schema.x_mode_kind = idx;
            }
            ui.add_space(4.0);
            render_clipped_text_label(
                ui,
                "welcome.section.y_format",
                tr(locale, "welcome.section.y_format"),
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
                z_layer,
                cx.meta,
            );
            render_subcolumn_selector(ui, cx);
            render_dimension_steppers(ui, cx, tr(locale, "welcome.field.datasets"), tr(locale, "welcome.field.rows"), 1..=64);
        }
        WelcomeArchetypeChoice::Column => {
            render_clipped_text_label(
                ui,
                "welcome.section.col_design",
                tr(locale, "welcome.section.col_design"),
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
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
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
                z_layer,
                cx.meta,
            );
            render_subcolumn_selector(ui, cx);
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
            let t_opts = [
                (0, "welcome.survival.time_elapsed", tr(locale, "welcome.x_mode.elapsed")),
                (1, "welcome.survival.time_date", tr(locale, "welcome.x_mode.dates")),
            ];
            if let Some(idx) = render_radio_list(ui, content_w, tokens, cx.meta, &t_opts, cx.state.schema.survival_time_kind, (enabled, z_layer, 2.0))
            {
                cx.state.schema.survival_time_kind = idx;
            }
            ui.add_space(4.0);
            cx.state.schema.survival_event_code = render_i64_stepper(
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
            cx.state.schema.survival_censored_code = render_i64_stepper(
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

fn render_subcolumn_selector(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let sub_opts = [
        ("welcome.subcol.single", tr(locale, "welcome.subcol.single")),
        ("welcome.subcol.raw", tr(locale, "welcome.subcol.raw")),
        ("welcome.subcol.mean_sd_n", tr(locale, "welcome.subcol.mean_sd_n")),
        ("welcome.subcol.mean_sem_n", tr(locale, "welcome.subcol.mean_sem_n")),
        ("welcome.subcol.mean_cv_n", tr(locale, "welcome.subcol.mean_cv_n")),
        ("welcome.subcol.mean_low_high", tr(locale, "welcome.subcol.mean_low_high")),
        ("welcome.subcol.upper_lower", tr(locale, "welcome.subcol.upper_lower")),
        ("welcome.subcol.median_iqr", tr(locale, "welcome.subcol.median_iqr")),
    ];
    if let Some(idx) =
        render_radio_grid_2col(ui, cx.content_w, cx.tokens, cx.meta, &sub_opts, cx.state.schema.y_subcolumn_kind, (cx.enabled, cx.z_layer))
    {
        cx.state.schema.y_subcolumn_kind = idx;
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
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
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
        render_wrapped_status_text(ui, "welcome.template.error", err_msg, tokens.link_red, true, z_layer, cx.meta);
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

fn render_middle_clone_pipeline(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let app = cx.app;
    let locale = app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;

    render_clipped_text_label(
        ui,
        "welcome.clone.heading",
        tr(locale, "welcome.clone.heading"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(4.0);

    if app.document().data_sheets.is_empty() {
        render_plain_clipped_label(
            ui,
            "Create or open a Data table before cloning a pipeline.",
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_muted,
        );
        return;
    }

    render_plain_clipped_label(ui, tr(locale, "welcome.clone.source"), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    for ds in &app.document().data_sheets {
        let selected = cx.state.schema.clone_source_sheet_id.as_ref() == Some(&ds.id);
        let wid = format!("welcome.clone.source.{}", ds.id.as_str());
        let title = doc_sheet_title(app.document(), &ds.id).unwrap_or(ds.id.as_str()).to_owned();
        if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(&wid, &title, selected, enabled, z_layer))
            && enabled
            && cx.state.schema.clone_source_sheet_id.as_ref() != Some(&ds.id)
        {
            cx.state.schema.clone_source_sheet_id = Some(ds.id.clone());
            sync_clone_replicates_for_source(&mut cx.state.schema, ds);
        }
        ui.add_space(2.0);
    }

    ui.add_space(6.0);
    render_title_field(ui, cx, "Cloned Run");

    ui.add_space(6.0);
    let summary = format_clone_pipeline_summary(app.document(), &cx.state.schema, locale);
    render_plain_clipped_label(ui, &summary, FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    ui.add_space(4.0);

    if render_pill_button(
        ui,
        content_w.min(180.0),
        tokens,
        cx.meta,
        LabelSpec::button("welcome.btn.clone_options", "Clone Options", cx.state.clone_options_open, enabled, z_layer),
    ) && enabled
    {
        cx.state.clone_options_snapshot = Some(cx.state.schema.clone());
        cx.state.clone_options_open = true;
    }
}

pub(super) fn render_right_pane(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    enabled: bool,
    z_layer: ZLayer,
    meta: &mut FrameInspectMeta,
) -> Option<Rect> {
    let locale = &app.locale;
    let mut schematic_rect = None;
    let show_auto_options = matches!(state.left_mode, WelcomeLeftMode::NewTableArchetype(_) | WelcomeLeftMode::SampleData);
    egui::ScrollArea::vertical().id_salt("welcome_right_pane_scroll").auto_shrink([false, false]).show(ui, |ui| {
        let preview_w = (ui.available_width() - 12.0).max(96.0);
        ui.set_max_width(preview_w);
        render_clipped_text_label(
            ui,
            "welcome.section.preview",
            tr(locale, "welcome.section.preview"),
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            tokens.text_strong,
            z_layer,
            meta,
        );
        ui.add_space(4.0);

        let arch = active_preview_archetype(app, state);
        let box_h = if show_auto_options {
            (ui.available_height() - 122.0).clamp_or_lo(72.0, 148.0)
        } else {
            (ui.available_height() - 54.0).clamp_or_lo(84.0, 176.0)
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(preview_w, box_h), Sense::hover());
        schematic_rect = Some(rect);

        ui.painter().rect_filled(rect, CornerRadius::same(tokens.metrics.radius_lg), tokens.paper_white);
        ui.painter().rect_stroke(rect, CornerRadius::same(tokens.metrics.radius_lg), Stroke::new(1.0, tokens.border), StrokeKind::Inside);

        let inset = tokens.metrics.space_xs + tokens.metrics.space_xxs;
        let split_x = rect.left() + rect.width() * 0.56;
        let table_rect = Rect::from_min_max(rect.min + Vec2::splat(inset), Pos2::new(split_x - 3.0, rect.bottom() - inset));
        let plot_rect = Rect::from_min_max(Pos2::new(split_x + 3.0, rect.top() + inset), rect.max - Vec2::splat(inset));
        draw_vector_table_schematic(ui.painter(), table_rect, arch, &state.schema, tokens);
        draw_vector_plot_preview(ui.painter(), plot_rect, arch, &state.schema, tokens);

        ui.add_space(6.0);
        let pipeline = match state.left_mode {
            WelcomeLeftMode::OpenFile => tr(locale, "welcome.open.pipeline_label"),
            WelcomeLeftMode::ImportData => tr(locale, "welcome.import.pipeline_label"),
            WelcomeLeftMode::ClonePipeline => {
                if state.schema.clone_include_downstream {
                    "Data -> Analyses -> Graphs -> Layouts"
                } else {
                    "Data only"
                }
            }
            WelcomeLeftMode::OpenExample => {
                let idx = state.schema.selected_example_index.min(curvebook_engine::EXAMPLE_PROJECTS.len().saturating_sub(1));
                match (state.schema.example_open_mode, curvebook_engine::EXAMPLE_PROJECTS.get(idx).map(|ex| ex.id)) {
                    (curvebook_engine::ExampleOpenMode::StarterData, _) => "Data + Info (Tutorial Starter)",
                    (curvebook_engine::ExampleOpenMode::CompleteProject, Some(curvebook_engine::ExampleProjectId::PublicationFigureLayout)) => {
                        "Data -> Analyses -> Two-Panel Layout"
                    }
                    (curvebook_engine::ExampleOpenMode::CompleteProject, _) => "Data -> Analysis -> Styled Graph",
                }
            }
            WelcomeLeftMode::StarterTemplates => "Data -> Info -> Linked Graph",
            WelcomeLeftMode::NewTableArchetype(_) | WelcomeLeftMode::SampleData => match (state.schema.auto_info, state.schema.auto_graph) {
                (true, true) => "Data + Info + Graph",
                (true, false) => "Data + Info",
                (false, true) => "Data + Graph",
                (false, false) => "Data only",
            },
        };
        render_clipped_text_label(
            ui,
            "welcome.preview.pipeline",
            pipeline,
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_muted,
            z_layer,
            meta,
        );

        if matches!(state.left_mode, WelcomeLeftMode::OpenExample) {
            ui.add_space(tokens.metrics.space_md);
            let mode_w = ui.available_width().clamp_or_lo(120.0, 260.0);
            let complete_sel = matches!(state.schema.example_open_mode, curvebook_engine::ExampleOpenMode::CompleteProject);
            if render_pill_button(
                ui,
                mode_w,
                tokens,
                meta,
                LabelSpec::radio("welcome.example.mode.complete", "Finished Example", complete_sel, enabled, z_layer),
            ) && enabled
            {
                state.schema.example_open_mode = curvebook_engine::ExampleOpenMode::CompleteProject;
            }
            ui.add_space(tokens.metrics.space_xxs);
            if render_pill_button(
                ui,
                mode_w,
                tokens,
                meta,
                LabelSpec::radio("welcome.example.mode.starter", "Starter Data Only", !complete_sel, enabled, z_layer),
            ) && enabled
            {
                state.schema.example_open_mode = curvebook_engine::ExampleOpenMode::StarterData;
            }
        }

        if show_auto_options {
            ui.add_space(tokens.metrics.space_md);
            render_clipped_text_label(
                ui,
                "welcome.section.options",
                tr(locale, "welcome.section.options"),
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
                z_layer,
                meta,
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.toggle.auto_graph",
                tr(locale, "welcome.toggle.auto_graph"),
                &mut state.schema.auto_graph,
                (enabled, None, z_layer),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.toggle.auto_info",
                tr(locale, "welcome.toggle.auto_info"),
                &mut state.schema.auto_info,
                (enabled, None, z_layer),
            );
        }
    });
    schematic_rect
}

fn active_preview_archetype(app: &UiApp, state: &WelcomeHubEguiState) -> WelcomeArchetypeChoice {
    match state.left_mode {
        WelcomeLeftMode::NewTableArchetype(a) => a,
        WelcomeLeftMode::OpenExample => {
            let idx = state.schema.selected_example_index.min(curvebook_engine::EXAMPLE_PROJECTS.len().saturating_sub(1));
            curvebook_engine::EXAMPLE_PROJECTS
                .get(idx)
                .map_or(state.schema.archetype, |ex| WelcomeArchetypeChoice::from_table_kind(ex.archetype))
        }
        WelcomeLeftMode::SampleData => {
            let idx = state.schema.selected_sample_index.min(SAMPLE_FIXTURES.len().saturating_sub(1));
            SAMPLE_FIXTURES.get(idx).map_or(state.schema.archetype, |fx| WelcomeArchetypeChoice::from_table_kind(fx.kind))
        }
        WelcomeLeftMode::StarterTemplates => {
            STARTER_TEMPLATES.get(state.schema.selected_template_index).map_or(WelcomeArchetypeChoice::Xy, |t| t.archetype)
        }
        WelcomeLeftMode::ClonePipeline => state
            .schema
            .clone_source_sheet_id
            .as_ref()
            .and_then(|id| app.document().data_sheet(id))
            .map_or(state.schema.archetype, |ds| WelcomeArchetypeChoice::from_table_kind(ds.archetype.kind())),
        WelcomeLeftMode::OpenFile | WelcomeLeftMode::ImportData => state.schema.archetype,
    }
}

pub(super) fn render_clone_options_submodal(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) -> Option<Rect> {
    let locale = &app.locale;
    let screen = ui.ctx().content_rect();
    let modal_w = (screen.width() - 24.0).clamp_or_lo(260.0, 420.0);
    let modal_h = (screen.height() - 24.0).clamp_or_lo(240.0, 420.0);
    let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));
    let mut modal_rect_out = None;

    egui::Area::new(Id::unique("welcome_clone_options_modal")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
        let (_, bg_resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(screen, CornerRadius::ZERO, tokens.scrim);
        if bg_resp.clicked() || (enabled && ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))) {
            if let Some(snap) = state.clone_options_snapshot.take() {
                state.schema = snap;
            }
            state.clone_options_open = false;
        }

        let mut modal_ui = ui.new_child(egui::UiBuilder::new().max_rect(modal_rect).layout(Layout::top_down(Align::Min)));
        modal_ui.set_clip_rect(modal_rect);
        let frame_resp = egui::Frame::NONE
            .fill(tokens.surface_bg)
            .stroke(Stroke::new(1.0, tokens.border))
            .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(&mut modal_ui, |ui| {
                let z = ZLayer::ModalDialog;
                render_clipped_text_label(
                    ui,
                    "welcome.clone_modal.heading",
                    "Clone Options",
                    FontId::proportional(tokens.metrics.font_ui_title_pt),
                    tokens.text_strong,
                    z,
                    meta,
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("welcome_clone_options_scroll")
                    .max_height((modal_h - 86.0).max(96.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let downstream_en = enabled && state.schema.clone_include_downstream;
                        render_check_toggle_mut(
                            ui,
                            tokens,
                            meta,
                            "welcome.clone.preserve_links",
                            tr(locale, "welcome.clone.analyses"),
                            &mut state.schema.clone_include_downstream,
                            (enabled, None, z),
                        );
                        render_check_toggle_mut(
                            ui,
                            tokens,
                            meta,
                            "welcome.clone.graphs",
                            tr(locale, "welcome.clone.graphs"),
                            &mut state.schema.clone_graphs,
                            (downstream_en, None, z),
                        );
                        render_check_toggle_mut(
                            ui,
                            tokens,
                            meta,
                            "welcome.clone.layouts",
                            tr(locale, "welcome.clone.layouts"),
                            &mut state.schema.clone_layouts,
                            (downstream_en, None, z),
                        );

                        ui.add_space(6.0);
                        let row_w = (ui.available_width() - 8.0).max(120.0);
                        let data_opts = [
                            (0, "welcome.clone.copy_data", "Copy existing data"),
                            (1, "welcome.clone.clear_data", tr(locale, "welcome.clone.clear_y")),
                        ];
                        if let Some(choice) =
                            render_radio_list(ui, row_w, tokens, meta, &data_opts, usize::from(state.schema.clone_clear_values), (enabled, z, 2.0))
                        {
                            state.schema.clone_clear_values = choice == 1;
                        }

                        ui.add_space(2.0);
                        render_check_toggle_mut(
                            ui,
                            tokens,
                            meta,
                            "welcome.clone.keep_x",
                            tr(locale, "welcome.clone.keep_x"),
                            &mut state.schema.clone_keep_x,
                            (enabled, None, z),
                        );
                        render_check_toggle_mut(
                            ui,
                            tokens,
                            meta,
                            "welcome.clone.rerun_analyses",
                            "Re-run analyses immediately",
                            &mut state.schema.clone_rerun_analyses,
                            (enabled && state.schema.clone_include_downstream, None, z),
                        );

                        let override_cap = match state.schema.clone_source_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id)) {
                            Some(ds) => clone_override_replicates_capability(ds, state.schema.clone_clear_values),
                            None => Err("Select a Data table to clone"),
                        };
                        let (override_allowed, override_range, override_disabled_reason) = match override_cap {
                            Ok(range) => (true, range, (!enabled).then_some("Blocked by modal")),
                            Err(reason) => {
                                state.schema.clone_override_replicates = false;
                                (false, 1..=256, Some(reason))
                            }
                        };
                        let override_checkbox_enabled = enabled && override_allowed;
                        render_check_toggle_mut(
                            ui,
                            tokens,
                            meta,
                            "welcome.clone.override_replicates",
                            tr_or_fallback(locale, "welcome.clone.override_replicates", "Override replicate subcolumns"),
                            &mut state.schema.clone_override_replicates,
                            (override_checkbox_enabled, override_disabled_reason, z),
                        );

                        let stepper_enabled = override_checkbox_enabled && state.schema.clone_override_replicates;
                        state.schema.clone_override_replicates_count = render_usize_stepper(
                            ui,
                            tokens,
                            meta,
                            StepperSpec {
                                widget_id: "welcome.clone.override_replicates_count",
                                label: tr_or_fallback(locale, "welcome.clone.replicates_count", "Replicates"),
                                value: state.schema.clone_override_replicates_count.clamp_or_lo(*override_range.start(), *override_range.end()),
                                range: override_range,
                                enabled: stepper_enabled,
                                z_layer: z,
                            },
                        );
                    });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if render_action_button(
                        ui,
                        tokens,
                        meta,
                        ActionButtonSpec {
                            max_w: 92.0,
                            primary: false,
                            enabled,
                            label: tr(locale, "btn.close"),
                            widget_id: "welcome.clone_modal.close",
                            command_id: None,
                            disabled_reason: None,
                            z_layer: z,
                        },
                    ) && enabled
                    {
                        if let Some(snap) = state.clone_options_snapshot.take() {
                            state.schema = snap;
                        }
                        state.clone_options_open = false;
                    }
                    if render_action_button(
                        ui,
                        tokens,
                        meta,
                        ActionButtonSpec {
                            max_w: 92.0,
                            primary: true,
                            enabled,
                            label: tr(locale, "btn.apply"),
                            widget_id: "welcome.clone_modal.apply",
                            command_id: None,
                            disabled_reason: None,
                            z_layer: z,
                        },
                    ) && enabled
                    {
                        state.clone_options_snapshot = None;
                        state.clone_options_open = false;
                    }
                });
            });
        modal_rect_out = Some(frame_resp.response.rect);
    });
    modal_rect_out
}

pub(super) fn build_empty_create_params(arch: WelcomeArchetypeChoice, schema: &WelcomeSchemaDraft, locale: &str) -> Value {
    let title = if schema.title.trim().is_empty() { arch.label(locale).to_owned() } else { schema.title.trim().to_owned() };
    let mut obj = json!({
        "kind": arch.as_command_kind(),
        "title": title,
        "cols": schema.cols.clamp_or_lo(1, 64),
        "rows": schema.rows.clamp_or_lo(1, 10_000),
        "auto_graph": schema.auto_graph,
        "auto_info": schema.auto_info,
    });
    if let Some(map) = obj.as_object_mut() {
        match arch {
            WelcomeArchetypeChoice::Xy => {
                let x_mode = match schema.x_mode_kind {
                    1 => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN },
                    2 => XColumnMode::DateOrElapsedTime { unit_label: String::from("Date") },
                    3 => XColumnMode::DateOrElapsedTime { unit_label: String::from("min") },
                    4 => XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic },
                    _ => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
                };
                map.insert(String::from("x_mode"), json!(x_mode));
                map.insert(String::from("x_title"), json!(schema.x_title));
                map.insert(String::from("subcolumn_mode"), json!(subcolumn_mode_from_index(schema.y_subcolumn_kind, schema.subcols)));
            }
            WelcomeArchetypeChoice::Column => {
                let (design, subcol) = match schema.col_design_kind {
                    1 => (ColumnDesignHint::PairedRepeatedMeasures, SubcolumnMode::Single),
                    2 => (
                        ColumnDesignHint::PrecomputedError,
                        subcolumn_mode_from_index(normalize_summary_subcolumn_kind(schema.y_subcolumn_kind), schema.subcols),
                    ),
                    _ => (ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single),
                };
                map.insert(String::from("design_hint"), json!(design));
                map.insert(String::from("subcolumn_mode"), json!(subcol));
            }
            WelcomeArchetypeChoice::Grouped => {
                map.insert(String::from("subcolumn_mode"), json!(subcolumn_mode_from_index(schema.y_subcolumn_kind.max(1), schema.subcols)));
                map.insert(String::from("replicates"), json!(schema.subcols.clamp_or_lo(1, 256)));
                map.insert(String::from("row_factor_title"), json!(schema.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(schema.column_factor_title));
            }
            WelcomeArchetypeChoice::Contingency => {
                map.insert(String::from("row_factor_title"), json!(schema.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(schema.column_factor_title));
            }
            WelcomeArchetypeChoice::Survival => {
                let time_title = if schema.survival_time_kind == 1 { "Date" } else { schema.survival_time_title.as_str() };
                map.insert(String::from("time_title"), json!(time_title));
                map.insert(String::from("event_code"), json!(schema.survival_event_code));
                map.insert(String::from("censored_code"), json!(schema.survival_censored_code));
            }
            WelcomeArchetypeChoice::PartsOfWhole => {
                map.insert(String::from("cols"), json!(schema.cols.clamp_or_lo(1, 16)));
            }
            WelcomeArchetypeChoice::MultipleVariables => {
                let n = schema.cols.clamp_or_lo(1, 32);
                let mut vars = Vec::with_capacity(n);
                for idx in 0..n {
                    let role = match schema.mv_role_kinds.get(idx).copied().unwrap_or(0) {
                        1 => "categorical",
                        2 => "label",
                        _ => "continuous",
                    };
                    vars.push(json!({ "title": format!("Var {}", idx + 1), "role": role }));
                }
                map.insert(String::from("variables"), Value::Array(vars));
            }
            WelcomeArchetypeChoice::Nested => {
                map.insert(String::from("replicates"), json!(schema.subcols.clamp_or_lo(2, 64)));
            }
        }
    }
    obj
}

fn subcolumn_mode_from_index(idx: usize, replicates: usize) -> SubcolumnMode {
    match idx {
        1 => SubcolumnMode::RawReplicates(replicates.clamp_or_lo(1, 256)),
        2 => SubcolumnMode::MeanSdN,
        3 => SubcolumnMode::MeanSemN,
        4 => SubcolumnMode::MeanCvN,
        5 => SubcolumnMode::MeanLowHigh,
        6 => SubcolumnMode::UpperLowerLimits,
        7 => SubcolumnMode::MedianIqr,
        _ => SubcolumnMode::Single,
    }
}

#[cfg(test)]
fn matching_samples_in(fixtures: &'static [SampleFixtureDescriptor], arch: WelcomeArchetypeChoice) -> Vec<&'static SampleFixtureDescriptor> {
    fixtures.iter().filter(|f| f.kind == arch.table_kind()).collect()
}

/// Queue creation of the selected sample fixture at `schema.selected_sample_index` from `catalog`.
///
/// Never falls back to an empty table: an empty catalog, or a fixture that fails to build,
/// returns a localized error and queues nothing.
pub(super) fn dispatch_sample_by_index(
    app: &UiApp,
    catalog: &'static [SampleFixtureDescriptor],
    schema: &WelcomeSchemaDraft,
    intents: &mut PendingUiIntents,
) -> Result<(), String> {
    let Some(fx) = catalog.get(schema.selected_sample_index.min(catalog.len().saturating_sub(1))) else {
        return Err(tr(&app.locale, "welcome.sample.unavailable").to_owned());
    };
    match build_sample_creation_intent_with_options(app, fx.id, Some(&schema.title), schema.auto_graph, schema.auto_info, schema.include_sample_notes)
    {
        Ok(intent) => {
            intents.push(intent);
            Ok(())
        }
        Err(err) => Err(format!("{} {err}", tr(&app.locale, "welcome.sample.load_failed"))),
    }
}

/// Build an atomic [`UiIntent::EngineCommandGroup`] instantiating sample fixture `fixture_id`.
///
/// # Errors
/// Returns an error string if `fixture_id` is unknown or cannot be constructed.
pub fn build_sample_creation_intent(
    app: &UiApp,
    fixture_id: &str,
    title_override: Option<&str>,
    auto_graph: bool,
    auto_info: bool,
) -> Result<UiIntent, String> {
    build_sample_creation_intent_with_options(app, fixture_id, title_override, auto_graph, auto_info, false)
}

/// Build an atomic [`UiIntent::EngineCommandGroup`] instantiating sample fixture `fixture_id`,
/// optionally appending a clean-room instructional [`curvebook_doc::FloatingNote`] via `sheet.addFloatingNote`.
///
/// # Errors
/// Returns an error string if `fixture_id` is unknown or cannot be constructed.
pub fn build_sample_creation_intent_with_options(
    app: &UiApp,
    fixture_id: &str,
    title_override: Option<&str>,
    auto_graph: bool,
    auto_info: bool,
    include_sample_notes: bool,
) -> Result<UiIntent, String> {
    let doc = app.document();
    let new_sid = next_unique_sheet_id(doc, "data");
    let ds = instantiate_sample_fixture(fixture_id, new_sid.clone()).map_err(|e| e.to_string())?;
    let title = title_override.map(str::trim).filter(|s| !s.is_empty()).map_or_else(|| ds.title.clone(), str::to_owned);
    let mut create_obj = json!({
        "sheet_id": new_sid.as_str(),
        "title": title,
        "kind": ds.archetype.kind(),
        "cols": ds.archetype.column_count().max(1),
        "rows": ds.archetype.row_count().max(1),
        "auto_graph": auto_graph,
        "auto_info": auto_info,
    });
    if let Some(map) = create_obj.as_object_mut() {
        match &ds.archetype {
            TableArchetype::Xy(t) => {
                map.insert(String::from("x_mode"), json!(t.x_mode));
                map.insert(String::from("x_title"), json!(t.x_title));
                map.insert(String::from("subcolumn_mode"), json!(t.y_subcolumn_mode));
            }
            TableArchetype::Column(t) => {
                map.insert(String::from("design_hint"), json!(t.design_hint));
                map.insert(String::from("subcolumn_mode"), json!(t.subcolumn_mode));
            }
            TableArchetype::Grouped(t) => {
                map.insert(String::from("subcolumn_mode"), json!(t.subcolumn_mode));
                map.insert(String::from("row_factor_title"), json!(t.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(t.column_factor_title));
            }
            TableArchetype::Contingency(t) => {
                map.insert(String::from("row_factor_title"), json!(t.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(t.column_factor_title));
            }
            TableArchetype::Survival(t) => {
                map.insert(String::from("time_title"), json!(t.time_title));
                map.insert(String::from("event_code"), json!(t.event_code));
                map.insert(String::from("censored_code"), json!(t.censored_code));
            }
            TableArchetype::MultipleVariables(t) => {
                let vars: Vec<Value> = t
                    .variables
                    .iter()
                    .map(|v| {
                        let role = if matches!(v.source, VariableSource::Calculated { .. }) { json!("continuous") } else { json!(v.role) };
                        json!({ "title": v.title, "role": role })
                    })
                    .collect();
                map.insert(String::from("variables"), Value::Array(vars));
            }
            TableArchetype::Nested(t) => {
                let reps = t.groups.first().map_or(2, |g| g.subcolumn_titles.len().max(1));
                map.insert(String::from("replicates"), json!(reps));
            }
            TableArchetype::PartsOfWhole(_) => {}
        }
    }
    let mut commands = vec![(String::from("sheet.createData"), create_obj)];
    collect_sample_population_commands(new_sid.as_str(), &ds.archetype, &mut commands);
    if include_sample_notes && let Some(note) = sample_fixture_instructional_note(fixture_id) {
        commands.push((
            String::from("sheet.addFloatingNote"),
            json!({
                "sheet_id": new_sid.as_str(),
                "body_markdown": note,
                "bounds_pt": { "x": 24.0, "y": 24.0, "width": 260.0, "height": 116.0 },
            }),
        ));
    }
    Ok(UiIntent::EngineCommandGroup { commands })
}

#[cfg(test)]
pub(super) fn dispatch_sample_creation(
    app: &UiApp,
    arch: WelcomeArchetypeChoice,
    schema: &WelcomeSchemaDraft,
    intents: &mut PendingUiIntents,
) -> Result<(), String> {
    dispatch_sample_creation_from(app, SAMPLE_FIXTURES, arch, schema, intents)
}

/// Queue creation of the selected sample fixture drawn from `catalog`.
///
/// Never falls back to an empty table: an archetype with no fixture, or a fixture that fails to
/// build, returns a localised error and queues nothing.
#[cfg(test)]
pub(super) fn dispatch_sample_creation_from(
    app: &UiApp,
    catalog: &'static [SampleFixtureDescriptor],
    arch: WelcomeArchetypeChoice,
    schema: &WelcomeSchemaDraft,
    intents: &mut PendingUiIntents,
) -> Result<(), String> {
    let fixtures = matching_samples_in(catalog, arch);
    let Some(fx) = fixtures.get(schema.selected_sample_index.min(fixtures.len().saturating_sub(1))) else {
        return Err(tr(&app.locale, "welcome.sample.unavailable").to_owned());
    };
    match build_sample_creation_intent_with_options(app, fx.id, Some(&schema.title), schema.auto_graph, schema.auto_info, schema.include_sample_notes)
    {
        Ok(intent) => {
            intents.push(intent);
            Ok(())
        }
        Err(err) => Err(format!("{} {err}", tr(&app.locale, "welcome.sample.load_failed"))),
    }
}

fn collect_sample_population_commands(sid: &str, arch: &TableArchetype, commands: &mut Vec<(String, Value)>) {
    let mut x_edits = Vec::new();
    match arch {
        TableArchetype::Xy(t) => {
            for (r, subs) in t.x_cells.iter().enumerate() {
                for (s, cell) in subs.iter().enumerate() {
                    push_cell_edit(&mut x_edits, r, None, Some(s), cell);
                }
            }
        }
        TableArchetype::Survival(t) => {
            for (r, cell) in t.times.iter().enumerate() {
                push_cell_edit(&mut x_edits, r, None, Some(0), cell);
            }
        }
        _ => {}
    }
    if !x_edits.is_empty() {
        commands.push((String::from("table.setXCells"), json!({ "sheet_id": sid, "edits": x_edits })));
    }

    let col_titles: Vec<String> = match arch {
        TableArchetype::Xy(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| v.title.clone()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.title.clone()).collect(),
    };
    if col_titles.iter().any(|t| !t.trim().is_empty()) {
        commands.push((String::from("table.setTitles"), json!({ "sheet_id": sid, "titles": col_titles })));
    }

    let row_titles: &[String] = match arch {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    };
    if row_titles.iter().any(|t| !t.trim().is_empty()) {
        let titles: Vec<Option<String>> = row_titles.iter().map(|t| (!t.trim().is_empty()).then(|| t.clone())).collect();
        commands.push((String::from("table.setRowTitles"), json!({ "sheet_id": sid, "titles": titles })));
    }

    if let TableArchetype::Nested(t) = arch {
        for (col, grp) in t.groups.iter().enumerate() {
            if grp.subcolumn_titles.iter().any(|s| !s.trim().is_empty()) {
                commands.push((String::from("table.setSubcolumnTitles"), json!({ "sheet_id": sid, "col": col, "titles": grp.subcolumn_titles })));
            }
        }
    }

    let mut edits = Vec::new();
    match arch {
        TableArchetype::Xy(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Column(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Grouped(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Contingency(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::PartsOfWhole(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Survival(t) => collect_dataset_edits(&t.cohorts, &mut edits),
        TableArchetype::MultipleVariables(t) => {
            for (c, var) in t.variables.iter().enumerate() {
                if matches!(var.source, VariableSource::Calculated { .. }) {
                    continue;
                }
                for (r, cell) in var.cells.iter().enumerate() {
                    push_cell_edit(&mut edits, r, Some(c), Some(0), cell);
                }
            }
        }
        TableArchetype::Nested(t) => {
            for (c, grp) in t.groups.iter().enumerate() {
                for (r, subs) in grp.cells.iter().enumerate() {
                    for (s, cell) in subs.iter().enumerate() {
                        push_cell_edit(&mut edits, r, Some(c), Some(s), cell);
                    }
                }
            }
        }
    }
    if !edits.is_empty() {
        commands.push((String::from("table.setCells"), json!({ "sheet_id": sid, "edits": edits })));
    }

    if let TableArchetype::MultipleVariables(t) = arch {
        for (col, var) in t.variables.iter().enumerate() {
            if let VariableSource::Calculated { formula } = &var.source {
                commands.push((
                    String::from("table.setCalculatedVariable"),
                    json!({ "sheet_id": sid, "col": col, "title": var.title, "formula": formula }),
                ));
            }
        }
    }
}

fn collect_dataset_edits(cols: &[DataSetColumn], out: &mut Vec<Value>) {
    for (c, col) in cols.iter().enumerate() {
        for (r, subs) in col.cells.iter().enumerate() {
            for (s, cell) in subs.iter().enumerate() {
                push_cell_edit(out, r, Some(c), Some(s), cell);
            }
        }
    }
}

fn push_cell_edit(out: &mut Vec<Value>, row: usize, col: Option<usize>, subcol: Option<usize>, cell: &Cell) {
    let val = match &cell.value {
        CellValue::Empty => return,
        CellValue::Number(v) if v.is_finite() => json!(v),
        CellValue::Number(_) => return,
        CellValue::Text(s) => json!(s),
    };
    let mut obj = json!({ "row": row, "value": val, "excluded": cell.excluded });
    if let Some(map) = obj.as_object_mut() {
        if let Some(c) = col {
            map.insert(String::from("col"), json!(c));
        }
        if let Some(s) = subcol {
            map.insert(String::from("subcol"), json!(s));
        }
    }
    out.push(obj);
}

fn next_unique_sheet_id(doc: &ProjectDocument, prefix: &str) -> SheetId {
    for idx in 1..10_000 {
        let candidate = SheetId::from(format!("{prefix}-{idx}"));
        if doc.sheet_section(&candidate).is_none() {
            return candidate;
        }
    }
    SheetId::from(format!("{prefix}-new"))
}

pub(super) fn build_starter_template_bytes(template_id: &str) -> Result<Vec<u8>, String> {
    let mut doc = ProjectDocument::new("Starter Template").map_err(|e| e.to_string())?;
    let data_id = SheetId::from("data-1");
    let info_id = SheetId::from("info-1");
    let graph_id = SheetId::from("graph-1");

    let (ds_title, arch) = match template_id {
        "dose_response_ic50" => {
            let mut xy =
                XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(3), 2, 8)
                    .map_err(|e| e.to_string())?;
            xy.x_title = String::from("Log[Agonist] (M)");
            ("Dose-Response IC50", TableArchetype::Xy(xy))
        }
        "paired_treatment_column" => {
            let col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 10).map_err(|e| e.to_string())?;
            ("Paired Before / After", TableArchetype::Column(col))
        }
        "kaplan_meier_cohort" => {
            let surv = SurvivalTable::new(2, 16).map_err(|e| e.to_string())?;
            ("Kaplan-Meier Cohort", TableArchetype::Survival(surv))
        }
        _ => {
            let grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3).map_err(|e| e.to_string())?;
            ("Two-Way Grouped Assay", TableArchetype::Grouped(grp))
        }
    };

    let mut ds = DataSheet::new(data_id.clone(), ds_title, arch).map_err(|e| e.to_string())?;
    ds.info_sheet_id = Some(info_id.clone());
    doc.title = String::from(ds_title);
    let graph = GraphSheet::new_uninitialized_for_data(graph_id, &ds).map_err(|e| e.to_string())?;
    doc.data_sheets.push(ds);
    let mut info = InfoSheet::new_preseeded(info_id, format!("{ds_title} Info")).map_err(|e| e.to_string())?;
    info.linked_data_sheets = vec![data_id.clone()];
    info.notes_markdown = format!("Starter template: {ds_title}");
    doc.info_sheets.push(info);
    doc.graph_sheets.push(graph);
    doc.result_sheets = Vec::<ResultSheet>::new();
    doc.active_sheet_id = Some(data_id);

    save_template_bytes(&doc).map_err(|e| e.to_string())
}

fn draw_vector_table_schematic(painter: &egui::Painter, rect: Rect, arch: WelcomeArchetypeChoice, schema: &WelcomeSchemaDraft, tokens: &Tokens) {
    if !rect.is_positive() {
        return;
    }
    let has_x = matches!(arch, WelcomeArchetypeChoice::Xy | WelcomeArchetypeChoice::Survival);
    let rows = 5usize;
    let data_cols = match arch {
        WelcomeArchetypeChoice::PartsOfWhole => 1,
        _ => schema.cols.clamp_or_lo(2, 3),
    };
    let total_cols = data_cols + usize::from(has_x) + 1;
    let col_w = rect.width() / (total_cols as f32);
    let row_h = rect.height() / (rows as f32);

    for r in 0..rows {
        for c in 0..total_cols {
            let cell = Rect::from_min_size(Pos2::new(rect.left() + c as f32 * col_w, rect.top() + r as f32 * row_h), Vec2::new(col_w, row_h));
            if r == 0 {
                let fill = if c == 0 {
                    tokens.header_bg
                } else if has_x && c == 1 {
                    tokens.active_bg
                } else {
                    tokens.panel_bg
                };
                painter.rect_filled(cell, CornerRadius::ZERO, fill);
            }
            painter.rect_stroke(cell, CornerRadius::ZERO, Stroke::new(0.8, tokens.divider), StrokeKind::Inside);

            let label = match (r, c, has_x) {
                (0, 0, _) => String::from("#"),
                (0, 1, true) => String::from(if matches!(arch, WelcomeArchetypeChoice::Survival) {
                    "Time"
                } else if schema.x_mode_kind == 1 {
                    "X±Err"
                } else {
                    "X"
                }),
                (0, idx, _) => {
                    let k = idx - 1 - usize::from(has_x);
                    match arch {
                        WelcomeArchetypeChoice::MultipleVariables => match schema.mv_role_kinds.get(k).copied().unwrap_or(0) {
                            1 => format!("V{}(Cat)", k + 1),
                            2 => format!("V{}(Lbl)", k + 1),
                            _ => format!("V{}", k + 1),
                        },
                        WelcomeArchetypeChoice::Column if schema.paired_design || schema.col_design_kind == 1 => format!("Pair {}", k + 1),
                        WelcomeArchetypeChoice::Survival => format!("C{} ({}/{})", k + 1, schema.survival_event_code, schema.survival_censored_code),
                        _ => format!("Y{}", k + 1),
                    }
                }
                _ => continue,
            };
            let fg = if r == 0 { tokens.text_strong } else { tokens.text_muted };
            if col_w >= 18.0 && row_h >= 14.0 {
                let (g, _) = super::super::ui_kit::elided_galley(
                    painter,
                    &label,
                    FontId::proportional(tokens.metrics.font_ui_small_pt),
                    fg,
                    (col_w - 4.0).max(8.0),
                    false,
                );
                let text_clip = cell.shrink(1.0).intersect(painter.clip_rect());
                if text_clip.is_positive() {
                    painter.with_clip_rect(text_clip).galley(Pos2::new(cell.left() + 2.0, cell.center().y - g.size().y * 0.5), g, fg);
                }
            }
        }
    }
}

fn draw_vector_plot_preview(painter: &egui::Painter, rect: Rect, arch: WelcomeArchetypeChoice, schema: &WelcomeSchemaDraft, tokens: &Tokens) {
    if !rect.is_positive() {
        return;
    }
    let plot = rect.shrink(6.0);
    if !plot.is_positive() {
        return;
    }
    painter.vline(plot.left(), plot.y_range(), Stroke::new(1.0, tokens.text_muted));
    painter.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0, tokens.text_muted));

    let c1 = tokens.accent;
    let c2 = tokens.link_green;
    match arch {
        WelcomeArchetypeChoice::Xy => {
            let pts = [(0.15, 0.25), (0.35, 0.55), (0.60, 0.72), (0.85, 0.88)];
            let screen_pts: Vec<Pos2> =
                pts.iter().map(|&(tx, ty)| Pos2::new(plot.left() + plot.width() * tx, plot.bottom() - plot.height() * ty)).collect();
            for pair in screen_pts.windows(2) {
                painter.line_segment([pair[0], pair[1]], Stroke::new(1.6, c1));
            }
            for &p in &screen_pts {
                painter.circle_filled(p, 2.8, c1);
                if schema.y_subcolumn_kind > 0 || schema.x_mode_kind == 1 {
                    painter.vline(p.x, (p.y - 6.0)..=(p.y + 6.0), Stroke::new(1.0, c1));
                }
            }
        }
        WelcomeArchetypeChoice::Column | WelcomeArchetypeChoice::Nested => {
            if matches!(arch, WelcomeArchetypeChoice::Column) && (schema.paired_design || schema.col_design_kind == 1) {
                for row in [(0.3, 0.55), (0.45, 0.75), (0.25, 0.45)] {
                    let a = Pos2::new(plot.left() + plot.width() * 0.28, plot.bottom() - plot.height() * row.0);
                    let b = Pos2::new(plot.left() + plot.width() * 0.72, plot.bottom() - plot.height() * row.1);
                    painter.line_segment([a, b], Stroke::new(1.2, c1));
                    painter.circle_filled(a, 2.5, c1);
                    painter.circle_filled(b, 2.5, c2);
                }
            } else {
                for (i, h) in [0.42_f32, 0.78, 0.58].iter().enumerate() {
                    let bw = plot.width() * 0.18;
                    let x = plot.left() + plot.width() * (0.16 + i as f32 * 0.28);
                    let top = plot.bottom() - plot.height() * *h;
                    let bar = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + bw, plot.bottom()));
                    painter.rect_filled(bar, CornerRadius::same(2), if i == 1 { c2 } else { c1 });
                }
            }
        }
        WelcomeArchetypeChoice::Grouped | WelcomeArchetypeChoice::Contingency => {
            for g in 0..3 {
                let gx = plot.left() + plot.width() * (0.12 + g as f32 * 0.30);
                let bw = plot.width() * 0.10;
                for s in 0..2 {
                    let h = 0.35 + ((g + s * 2) as f32 * 0.12);
                    let top = plot.bottom() - plot.height() * h.min(0.88);
                    let bar =
                        Rect::from_min_max(Pos2::new(gx + s as f32 * (bw + 2.0), top), Pos2::new(gx + s as f32 * (bw + 2.0) + bw, plot.bottom()));
                    painter.rect_filled(bar, CornerRadius::same(1), if s == 0 { c1 } else { c2 });
                }
            }
        }
        WelcomeArchetypeChoice::Survival => {
            let steps = [(0.0, 0.92), (0.3, 0.92), (0.3, 0.70), (0.62, 0.70), (0.62, 0.44), (0.9, 0.44)];
            let pts: Vec<Pos2> =
                steps.iter().map(|&(tx, ty)| Pos2::new(plot.left() + plot.width() * tx, plot.bottom() - plot.height() * ty)).collect();
            for pair in pts.windows(2) {
                painter.line_segment([pair[0], pair[1]], Stroke::new(1.6, c1));
            }
            painter.vline(pts[2].x, (pts[2].y - 4.0)..=(pts[2].y + 4.0), Stroke::new(1.2, c2));
        }
        WelcomeArchetypeChoice::PartsOfWhole => {
            let center = plot.center();
            let rad = plot.width().min(plot.height()) * 0.36;
            painter.circle_stroke(center, rad, Stroke::new(6.0, c1));
            painter.circle_stroke(center, (rad - 6.0).max(4.0), Stroke::new(2.0, c2));
        }
        WelcomeArchetypeChoice::MultipleVariables => {
            for (tx, ty, r, col) in [(0.2, 0.25, 3.0, c1), (0.42, 0.50, 4.2, c2), (0.65, 0.68, 3.4, c1), (0.82, 0.84, 4.6, c2)] {
                painter.circle_filled(Pos2::new(plot.left() + plot.width() * tx, plot.bottom() - plot.height() * ty), r, col);
            }
        }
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
