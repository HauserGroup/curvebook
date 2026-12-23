//! Clone-pipeline source selection, replicate overrides, and clone-options submodal.

use super::{
    ActionButtonSpec, Align, DataSheet, FontId, FrameInspectMeta, Id, Key, LabelSpec, Layout, Modifiers, ProjectDocument, Rect, SafeClamp,
    StepperSpec, TableArchetype, Tokens, UiApp, Vec2, WelcomeHubEguiState, WelcomeMiddleCtx, WelcomeSchemaDraft, ZLayer, doc_sheet_title,
    render_action_button, render_check_toggle_mut, render_clipped_text_label, render_pill_button, render_plain_clipped_label, render_radio_list,
    render_title_field, render_usize_stepper, tr, tr_or_fallback,
};
use crate::egui_shell::ui_kit::{ModalFrameCtx, ModalScrollMode, ModalShellSpec, show_modal_shell};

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

pub(in crate::egui_shell::welcome_hub) fn clone_override_replicates_capability(
    ds: &DataSheet,
    clear_y_values: bool,
) -> Result<std::ops::RangeInclusive<usize>, &'static str> {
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

pub(in crate::egui_shell::welcome_hub) fn sync_clone_replicates_for_source(schema: &mut WelcomeSchemaDraft, ds: &DataSheet) {
    if let Some((count, _range)) = source_sheet_replicate_count(ds) {
        schema.clone_override_replicates_count = count;
    }
    schema.clone_override_replicates = false;
}

pub(in crate::egui_shell::welcome_hub) fn format_clone_pipeline_summary(doc: &ProjectDocument, schema: &WelcomeSchemaDraft, locale: &str) -> String {
    let override_suffix = schema
        .clone_source_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id))
        .and_then(|ds| clone_override_replicates_capability(ds, schema.clone_clear_values).ok())
        .filter(|_| schema.clone_override_replicates)
        .map(|range| {
            let reps = schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end());
            format!(" · {}: {}", tr_or_fallback(locale, "welcome.clone.replicates_count", "Replicates"), reps)
        })
        .unwrap_or_default();
    format!(
        "Links: {} · Data: {} · Analyses: {}{}",
        if schema.clone_include_downstream { "Preserve" } else { "Table only" },
        if schema.clone_clear_values { "Clear" } else { "Copy" },
        if schema.clone_rerun_analyses { "Re-run" } else { "Deferred" },
        override_suffix,
    )
}

pub(in crate::egui_shell::welcome_hub) fn ensure_clone_source_default(app: &UiApp, state: &mut WelcomeHubEguiState) {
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

pub(super) fn render_middle_clone_pipeline(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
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

pub(in crate::egui_shell::welcome_hub) fn render_clone_options_submodal(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) -> Option<Rect> {
    let ctx = ui.ctx();
    let locale = &app.locale;
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 24.0).clamp_or_lo(260.0, 420.0);
    let modal_h = (screen.height() - 24.0).clamp_or_lo(240.0, 420.0);

    if enabled && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if let Some(snap) = state.clone_options_snapshot.take() {
            state.schema = snap;
        }
        state.clone_options_open = false;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        return None;
    }

    let z = ZLayer::ModalDialog;
    let mut spec = ModalShellSpec::new(Id::unique("welcome_clone_options_modal"), "welcome.clone_modal", "Clone Options");
    spec.scroll_id_salt = Some(Id::unique("welcome_clone_options_scroll"));
    spec.min_size = Vec2::new(modal_w, 0.0);
    spec.max_size = Vec2::new(modal_w, modal_h);
    spec.render_default_title = false;
    spec.show_close_x = false;
    spec.post_header_space = tokens.metrics.space_xs;
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: 0.0, always_visible: false };
    spec.scroll_max_height = Some((modal_h - 86.0).max(96.0));
    spec.footer_separator = true;
    spec.constrain_to_screen = true;

    let mut cancel_clicked = false;
    let mut ok_clicked = false;
    let mut shared = (&mut *state, &mut cancel_clicked, &mut ok_clicked);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |ui, meta, _| {
            render_clipped_text_label(
                ui,
                "welcome.clone_modal.heading",
                "Clone Options",
                crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens),
                tokens.text_strong,
                z,
                meta,
            );
        },
        |ui, _w, _h, meta, (state, _, _)| {
            let downstream_en = enabled && state.schema.clone_include_downstream;
            let graphs_reason =
                (!downstream_en).then_some(if !enabled { "Blocked by modal" } else { "Enable Preserve linked analyses to clone downstream graphs" });
            let layouts_reason =
                (!downstream_en).then_some(if !enabled { "Blocked by modal" } else { "Enable Preserve linked analyses to clone page layouts" });
            let rerun_reason = (!downstream_en).then_some(if !enabled {
                "Blocked by modal"
            } else {
                "Enable Preserve linked analyses to re-run analyses immediately"
            });
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.preserve_links",
                tr(locale, "welcome.clone.analyses"),
                &mut state.schema.clone_include_downstream,
                (enabled, (!enabled).then_some("Blocked by modal"), z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.graphs",
                tr(locale, "welcome.clone.graphs"),
                &mut state.schema.clone_graphs,
                (downstream_en, graphs_reason, z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.layouts",
                tr(locale, "welcome.clone.layouts"),
                &mut state.schema.clone_layouts,
                (downstream_en, layouts_reason, z),
            );

            ui.add_space(tokens.metrics.space_md);
            let row_w = (ui.available_width() - tokens.metrics.space_md).max(120.0);
            let data_opts =
                [(0, "welcome.clone.copy_data", "Copy existing data"), (1, "welcome.clone.clear_data", tr(locale, "welcome.clone.clear_y"))];
            if let Some(choice) =
                render_radio_list(ui, row_w, tokens, meta, &data_opts, usize::from(state.schema.clone_clear_values), (enabled, z, 2.0))
            {
                state.schema.clone_clear_values = choice == 1;
            }

            ui.add_space(tokens.metrics.space_xxs);
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.keep_x",
                tr(locale, "welcome.clone.keep_x"),
                &mut state.schema.clone_keep_x,
                (enabled, (!enabled).then_some("Blocked by modal"), z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.rerun_analyses",
                "Re-run analyses immediately",
                &mut state.schema.clone_rerun_analyses,
                (downstream_en, rerun_reason, z),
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
        },
        |ui, meta, (_, cancel_clicked, ok_clicked)| {
            ui.add_space(tokens.metrics.space_xs);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if render_action_button(
                    ui,
                    tokens,
                    meta,
                    ActionButtonSpec {
                        max_w: 92.0,
                        primary: true,
                        enabled,
                        label: tr(locale, "btn.ok"),
                        widget_id: "welcome.clone_modal.apply",
                        command_id: None,
                        disabled_reason: (!enabled).then_some("Blocked by modal"),
                        z_layer: z,
                    },
                ) && enabled
                {
                    **ok_clicked = true;
                }
                ui.add_space(tokens.metrics.space_md);
                if render_action_button(
                    ui,
                    tokens,
                    meta,
                    ActionButtonSpec {
                        max_w: 92.0,
                        primary: false,
                        enabled,
                        label: tr(locale, "btn.cancel"),
                        widget_id: "welcome.clone_modal.close",
                        command_id: None,
                        disabled_reason: (!enabled).then_some("Blocked by modal"),
                        z_layer: z,
                    },
                ) && enabled
                {
                    **cancel_clicked = true;
                }
            });
        },
    );

    if enabled && (out.backdrop_clicked || cancel_clicked) {
        if let Some(snap) = state.clone_options_snapshot.take() {
            state.schema = snap;
        }
        state.clone_options_open = false;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    } else if enabled
        && (ok_clicked || (!ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)))
    {
        state.clone_options_snapshot = None;
        state.clone_options_open = false;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    out.capture.dialog_rect_pt
}
