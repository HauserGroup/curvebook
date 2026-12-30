//! `Bubble Plot Channels` modal body (`gui-layout-spec.md` §8.11).

use curvebook_doc::{
    ColorChannelMapping, DataSheet, GraphicalDataObject, MultivariatePlotMode, ProjectDocument, SizeChannelMapping, TableArchetype, VariableRole,
    WhiskerMethod,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{ColormapId, PaletteId};
use egui::Ui;

use crate::dialogs_canvas::BubblePlotInspectorState;
use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec};
use crate::egui_shell::{FrameInspectMeta, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::helpers::{ButtonEntry, GraphModalCtx, record_button};
use super::state::GraphModalEguiState;

fn archetype_label(arch: &TableArchetype) -> &'static str {
    match arch {
        TableArchetype::Xy(_) => "XY",
        TableArchetype::Column(_) => "Column",
        TableArchetype::Grouped(_) => "Grouped",
        TableArchetype::Contingency(_) => "Contingency",
        TableArchetype::Survival(_) => "Survival",
        TableArchetype::PartsOfWhole(_) => "Parts of Whole",
        TableArchetype::MultipleVariables(_) => "Multiple Variables",
        TableArchetype::Nested(_) => "Nested",
    }
}

fn data_sheet_column_titles(ds: &DataSheet) -> Vec<String> {
    let raw: Vec<&str> = match &ds.archetype {
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| v.title.as_str()).collect(),
        TableArchetype::Xy(t) => {
            let mut cols = Vec::with_capacity(1 + t.data_sets.len());
            cols.push(if t.x_title.trim().is_empty() { "X" } else { t.x_title.as_str() });
            cols.extend(t.data_sets.iter().map(|d| d.title.as_str()));
            cols
        }
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|d| d.title.as_str()).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|c| c.title.as_str()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.title.as_str()).collect(),
    };
    raw.into_iter().enumerate().map(|(i, t)| if t.trim().is_empty() { format!("Column {}", i + 1) } else { t.trim().to_owned() }).collect()
}

fn resolve_source_table_context(doc: &ProjectDocument, bp: &BubblePlotInspectorState) -> (Vec<String>, Option<String>) {
    let source_ds = bp
        .graph_sheet_id
        .as_ref()
        .and_then(|gid| doc.graph_sheet(gid))
        .and_then(|gs| doc.data_sheet(&gs.spec.primary_source_sheet_id))
        .or_else(|| doc.active_sheet_id.as_ref().and_then(|sid| doc.data_sheet(sid)));

    let col_names: Vec<String> = if !bp.available_columns.is_empty() {
        bp.available_columns
            .iter()
            .enumerate()
            .map(|(i, c)| if c.title.trim().is_empty() { format!("Column {}", i + 1) } else { c.title.trim().to_owned() })
            .collect()
    } else if let Some(ds) = source_ds {
        data_sheet_column_titles(ds)
    } else {
        Vec::new()
    };

    let disabled_notice = if bp.available_columns.is_empty() {
        if let Some(ds) = source_ds {
            if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
                Some(String::from("No variable columns found in the source table. Add columns to map X, Y, color, size, and label channels."))
            } else {
                Some(format!(
                    "Channel mapping requires a Multiple Variables table (current source: {} — {}).",
                    ds.title,
                    archetype_label(&ds.archetype)
                ))
            }
        } else {
            Some(String::from("Channel mapping requires a graph linked to a Multiple Variables data table."))
        }
    } else if bp.available_columns.len() == 1 {
        Some(String::from("Add at least 2 variable columns to switch X/Y axes or map additional channels."))
    } else {
        None
    };

    (col_names, disabled_notice)
}

fn col_display_name(col_names: &[String], idx: usize) -> String {
    col_names.get(idx).cloned().unwrap_or_else(|| format!("Column {}", idx + 1))
}

fn is_numeric_column(bp: &BubblePlotInspectorState, idx: usize) -> bool {
    bp.available_columns.get(idx).is_some_and(|c| matches!(c.role, VariableRole::Continuous | VariableRole::Calculated))
}

/// Cycle the color column forward or backward across available columns, adapting `Categorical`
/// vs `Continuous` to the target column's [`VariableRole`] and guarding empty column lists (`AUD-10-54`).
fn step_bubble_color_column(draft: &mut BubblePlotInspectorState, forward: bool) -> bool {
    let n_cols = draft.available_columns.len();
    if n_cols == 0 {
        return false;
    }
    let next_col = match &draft.color_channel {
        ColorChannelMapping::Constant(_) => {
            if forward {
                0
            } else {
                n_cols - 1
            }
        }
        ColorChannelMapping::Categorical { column, .. } | ColorChannelMapping::Continuous { column, .. } => {
            if forward {
                (column + 1) % n_cols
            } else {
                (column + n_cols - 1) % n_cols
            }
        }
    };
    if is_numeric_column(draft, next_col) {
        match &draft.color_channel {
            ColorChannelMapping::Continuous { ramp, domain_clamp, scale, color_bins, lowclip, highclip, nan_color, center, .. } => {
                draft.color_channel = ColorChannelMapping::Continuous {
                    column: next_col,
                    ramp: ramp.clone(),
                    domain_clamp: *domain_clamp,
                    scale: *scale,
                    color_bins: *color_bins,
                    lowclip: *lowclip,
                    highclip: *highclip,
                    nan_color: *nan_color,
                    center: *center,
                };
            }
            _ => draft.set_color_continuous(next_col, ColormapId::Viridis, None),
        }
    } else {
        let palette = match &draft.color_channel {
            ColorChannelMapping::Categorical { palette, .. } => *palette,
            _ => PaletteId::default(),
        };
        draft.set_color_categorical(next_col, palette);
    }
    true
}

/// Cycle the color column forward across available columns (`AUD-10-54`).
pub(super) fn cycle_bubble_color_column(draft: &mut BubblePlotInspectorState) -> bool {
    step_bubble_color_column(draft, true)
}

pub(super) fn render_bubble_plot_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.bubble_plot.clone();
    let mut dirty = false;
    let (col_names, disabled_notice) = resolve_source_table_context(gctx.app.document(), &draft);

    if let Some(notice) = disabled_notice.as_deref() {
        ui.add(egui::Label::new(egui::RichText::new(notice).size(gctx.tokens.metrics.font_ui_small_pt).color(gctx.tokens.text_muted)).wrap());
        ui.add_space(6.0);
    }

    render_bubble_mode_and_axes(ui, state, gctx, &mut draft, &col_names, &mut dirty);
    ui.add_space(4.0);
    render_bubble_color_controls(ui, state, gctx, &mut draft, &col_names, &mut dirty);
    ui.add_space(4.0);
    render_bubble_size_controls(ui, state, gctx, &mut draft, &col_names, &mut dirty);
    ui.add_space(4.0);
    render_bubble_label_and_overlays(ui, gctx, &mut draft, &col_names, &mut dirty);

    if dirty {
        draft.edited = true;
        gctx.intents.push(UiIntent::UpdateBubblePlotState(Box::new(draft)));
    }
}

fn render_bubble_mode_and_axes(
    ui: &mut Ui,
    state: &mut GraphModalEguiState,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut BubblePlotInspectorState,
    col_names: &[String],
    dirty: &mut bool,
) {
    let col_count = draft.available_columns.len();

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip("Plot Mode:", tr(gctx.locale, "tooltip.graph.bubble.plot_mode"));
        let is_bubble = matches!(draft.plot_mode, MultivariatePlotMode::BubbleScatter);
        let is_cat_summary = matches!(draft.plot_mode, MultivariatePlotMode::CategoricalSummary { .. });
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "bubble.plot_mode.bubble_scatter",
                    label: "Bubble Scatter",
                    command_id: None,
                    selected: is_bubble,
                    enabled: true,
                    disabled_reason: None,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.bubble.mode_scatter"),
            )
            .clicked()
            && !is_bubble
        {
            if matches!(draft.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }) {
                state.bubble_saved_cat_summary = Some(draft.plot_mode.clone());
            }
            draft.plot_mode = MultivariatePlotMode::BubbleScatter;
            *dirty = true;
        }
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "bubble.plot_mode.categorical_summary",
                    label: "Categorical Summary",
                    command_id: None,
                    selected: is_cat_summary,
                    enabled: true,
                    disabled_reason: None,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.bubble.mode_categorical"),
            )
            .clicked()
            && !is_cat_summary
        {
            let restored = state.bubble_saved_cat_summary.clone().or_else(|| {
                draft
                    .synced_multivariate
                    .as_ref()
                    .and_then(Option::as_ref)
                    .map(|m| &m.plot_mode)
                    .filter(|pm| matches!(pm, MultivariatePlotMode::CategoricalSummary { .. }))
                    .cloned()
            });
            draft.plot_mode = restored.unwrap_or_else(|| {
                let color = PaletteId::default().color_at(0);
                MultivariatePlotMode::CategoricalSummary {
                    gdo: GraphicalDataObject::BoxAndWhisker {
                        whiskers: WhiskerMethod::Tukey1_5Iqr,
                        fill_color: color.with_alpha(190),
                        stroke_color: curvebook_palette::Rgba8::BLACK,
                        show_outliers: true,
                        show_all_points: false,
                    },
                    y_error_bars: None,
                }
            });
            *dirty = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(format!("X Column: {} | Y Column: {}", col_display_name(col_names, draft.x_column), col_display_name(col_names, draft.y_column)));
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.x_prev",
                label: "Prev X",
                command_id: None,
                selected: false,
                enabled: col_count > 1,
                disabled_reason: (col_count <= 1).then_some("Need at least 2 columns to cycle X"),
            },
            gctx.tokens,
        )
        .clicked()
            && col_count > 1
        {
            draft.x_column = (draft.x_column + col_count - 1) % col_count;
            draft.x_level_order_override = None;
            *dirty = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.x_next",
                label: "Next X",
                command_id: None,
                selected: false,
                enabled: col_count > 1,
                disabled_reason: (col_count <= 1).then_some("Need at least 2 columns to cycle X"),
            },
            gctx.tokens,
        )
        .clicked()
            && col_count > 1
        {
            draft.x_column = (draft.x_column + 1) % col_count;
            draft.x_level_order_override = None;
            *dirty = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.y_prev",
                label: "Prev Y",
                command_id: None,
                selected: false,
                enabled: col_count > 1,
                disabled_reason: (col_count <= 1).then_some("Need at least 2 columns to cycle Y"),
            },
            gctx.tokens,
        )
        .clicked()
            && col_count > 1
        {
            draft.y_column = (draft.y_column + col_count - 1) % col_count;
            *dirty = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.y_next",
                label: "Next Y",
                command_id: None,
                selected: false,
                enabled: col_count > 1,
                disabled_reason: (col_count <= 1).then_some("Need at least 2 columns to cycle Y"),
            },
            gctx.tokens,
        )
        .clicked()
            && col_count > 1
        {
            draft.y_column = (draft.y_column + 1) % col_count;
            *dirty = true;
        }
    });
}

fn stash_bubble_color_mode(state: &mut GraphModalEguiState, color: &ColorChannelMapping) {
    match color {
        ColorChannelMapping::Constant(_) => state.bubble_saved_color_uniform = Some(color.clone()),
        ColorChannelMapping::Categorical { .. } => state.bubble_saved_color_cat = Some(color.clone()),
        ColorChannelMapping::Continuous { .. } => state.bubble_saved_color_cont = Some(color.clone()),
    }
}

fn render_bubble_color_controls(
    ui: &mut Ui,
    state: &mut GraphModalEguiState,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut BubblePlotInspectorState,
    col_names: &[String],
    dirty: &mut bool,
) {
    let col_count = draft.available_columns.len();
    let has_cols = col_count > 0;
    let is_uniform = matches!(draft.color_channel, ColorChannelMapping::Constant(_));
    let is_cat = matches!(draft.color_channel, ColorChannelMapping::Categorical { .. });
    let is_cont = matches!(draft.color_channel, ColorChannelMapping::Continuous { .. });

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip("Color Mode:", tr(gctx.locale, "tooltip.graph.bubble.color_mode"));
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "bubble.color_mode.uniform",
                    label: "Uniform",
                    command_id: None,
                    selected: is_uniform,
                    enabled: true,
                    disabled_reason: None,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.bubble.color_uniform"),
            )
            .clicked()
            && !is_uniform
        {
            stash_bubble_color_mode(state, &draft.color_channel);
            let restored = state.bubble_saved_color_uniform.clone().or_else(|| {
                draft
                    .synced_multivariate
                    .as_ref()
                    .and_then(Option::as_ref)
                    .map(|m| &m.color)
                    .filter(|c| matches!(c, ColorChannelMapping::Constant(_)))
                    .cloned()
            });
            draft.color_channel = restored.unwrap_or_else(|| ColorChannelMapping::Constant(PaletteId::default().color_at(0)));
            *dirty = true;
        }
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "bubble.color_mode.categorical",
                    label: "Categorical",
                    command_id: None,
                    selected: is_cat,
                    enabled: has_cols,
                    disabled_reason: (!has_cols).then_some("No columns available for categorical coloring"),
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.bubble.color_categorical"),
            )
            .clicked()
            && !is_cat
            && has_cols
        {
            stash_bubble_color_mode(state, &draft.color_channel);
            if let Some(saved) = state.bubble_saved_color_cat.clone().or_else(|| {
                draft
                    .synced_multivariate
                    .as_ref()
                    .and_then(Option::as_ref)
                    .map(|m| &m.color)
                    .filter(|c| matches!(c, ColorChannelMapping::Categorical { .. }))
                    .cloned()
            }) {
                draft.color_channel = saved;
            } else {
                let col = match &draft.color_channel {
                    ColorChannelMapping::Categorical { column, .. } | ColorChannelMapping::Continuous { column, .. } => (*column).min(col_count - 1),
                    ColorChannelMapping::Constant(_) => draft
                        .available_columns
                        .iter()
                        .position(|c| !matches!(c.role, VariableRole::Continuous | VariableRole::Calculated))
                        .unwrap_or(0),
                };
                draft.set_color_categorical(col, PaletteId::default());
            }
            *dirty = true;
        }
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "bubble.color_mode.continuous",
                    label: "Continuous",
                    command_id: None,
                    selected: is_cont,
                    enabled: has_cols,
                    disabled_reason: (!has_cols).then_some("No columns available for continuous coloring"),
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.bubble.color_continuous"),
            )
            .clicked()
            && !is_cont
            && has_cols
        {
            stash_bubble_color_mode(state, &draft.color_channel);
            if let Some(saved) = state.bubble_saved_color_cont.clone().or_else(|| {
                draft
                    .synced_multivariate
                    .as_ref()
                    .and_then(Option::as_ref)
                    .map(|m| &m.color)
                    .filter(|c| matches!(c, ColorChannelMapping::Continuous { .. }))
                    .cloned()
            }) {
                draft.color_channel = saved;
            } else {
                let col = match &draft.color_channel {
                    ColorChannelMapping::Categorical { column, .. } | ColorChannelMapping::Continuous { column, .. } => (*column).min(col_count - 1),
                    ColorChannelMapping::Constant(_) => draft
                        .available_columns
                        .iter()
                        .position(|c| matches!(c.role, VariableRole::Continuous | VariableRole::Calculated))
                        .unwrap_or(0),
                };
                draft.set_color_continuous(col, ColormapId::Viridis, None);
            }
            *dirty = true;
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        let color_summary = match &draft.color_channel {
            ColorChannelMapping::Constant(_) => String::from("Color: Uniform"),
            ColorChannelMapping::Categorical { column, .. } => format!("Color: Categorical ({})", col_display_name(col_names, *column)),
            ColorChannelMapping::Continuous { column, .. } => format!("Color: Continuous ({})", col_display_name(col_names, *column)),
        };
        ui.label(color_summary);
        let can_cycle = has_cols && (col_count > 1 || matches!(draft.color_channel, ColorChannelMapping::Constant(_)));
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.color_col_prev",
                label: "Prev Color Col",
                command_id: None,
                selected: false,
                enabled: can_cycle,
                disabled_reason: (!can_cycle).then_some("No additional columns available for color channel"),
            },
            gctx.tokens,
        )
        .clicked()
            && can_cycle
            && step_bubble_color_column(draft, false)
        {
            *dirty = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.color_col_next",
                label: "Next Color Col",
                command_id: None,
                selected: false,
                enabled: can_cycle,
                disabled_reason: (!can_cycle).then_some("No additional columns available for color channel"),
            },
            gctx.tokens,
        )
        .clicked()
            && can_cycle
            && cycle_bubble_color_column(draft)
        {
            *dirty = true;
        }
    });
}

fn render_bubble_size_controls(
    ui: &mut Ui,
    state: &mut GraphModalEguiState,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut BubblePlotInspectorState,
    col_names: &[String],
    dirty: &mut bool,
) {
    let col_count = draft.available_columns.len();
    let is_size_var = matches!(draft.size_channel, SizeChannelMapping::Variable { .. });

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        let can_toggle_size = col_count > 0 || is_size_var;
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "bubble.size_variable",
                    label: "Variable Size",
                    command_id: None,
                    selected: is_size_var,
                    enabled: can_toggle_size,
                    disabled_reason: (!can_toggle_size).then_some("No columns available for variable bubble sizing"),
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.bubble.size_variable"),
            )
            .clicked()
            && can_toggle_size
        {
            if is_size_var {
                let keep_var_memory = draft
                    .synced_multivariate
                    .as_ref()
                    .and_then(Option::as_ref)
                    .is_some_and(|m| matches!(m.size, SizeChannelMapping::Variable { .. }))
                    || matches!(
                        draft.size_channel,
                        SizeChannelMapping::Variable { min_radius_pt, max_radius_pt, .. }
                            if (min_radius_pt - 2.5).abs() > 1e-6 || (max_radius_pt - 14.0).abs() > 1e-6
                    );
                if keep_var_memory {
                    state.bubble_saved_size_var = Some(draft.size_channel);
                }
                let restored = state.bubble_saved_size_const.or_else(|| {
                    draft
                        .synced_multivariate
                        .as_ref()
                        .and_then(Option::as_ref)
                        .map(|m| m.size)
                        .filter(|s| matches!(s, SizeChannelMapping::Constant { .. }))
                });
                draft.size_channel = restored.unwrap_or(SizeChannelMapping::Constant { radius_pt: 5.0 });
            } else {
                state.bubble_saved_size_const = Some(draft.size_channel);
                let restored = state.bubble_saved_size_var.or_else(|| {
                    draft
                        .synced_multivariate
                        .as_ref()
                        .and_then(Option::as_ref)
                        .map(|m| m.size)
                        .filter(|s| matches!(s, SizeChannelMapping::Variable { .. }))
                });
                draft.size_channel = restored.unwrap_or(SizeChannelMapping::Variable {
                    column: draft.x_column.min(col_count.saturating_sub(1)),
                    min_radius_pt: 2.5,
                    max_radius_pt: 14.0,
                });
            }
            *dirty = true;
        }
        if let SizeChannelMapping::Variable { column, min_radius_pt, max_radius_pt } = draft.size_channel {
            ui.label(format!("Size: {}", col_display_name(col_names, column)));
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: "bubble.size_col_prev",
                    label: "Prev Size Col",
                    command_id: None,
                    selected: false,
                    enabled: col_count > 1,
                    disabled_reason: (col_count <= 1).then_some("Need at least 2 columns to cycle size channel"),
                },
                gctx.tokens,
            )
            .clicked()
                && col_count > 1
            {
                draft.set_size_variable((column + col_count - 1) % col_count, min_radius_pt, max_radius_pt);
                *dirty = true;
            }
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: "bubble.size_col_next",
                    label: "Next Size Col",
                    command_id: None,
                    selected: false,
                    enabled: col_count > 1,
                    disabled_reason: (col_count <= 1).then_some("Need at least 2 columns to cycle size channel"),
                },
                gctx.tokens,
            )
            .clicked()
                && col_count > 1
            {
                draft.set_size_variable((column + 1) % col_count, min_radius_pt, max_radius_pt);
                *dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    state.mv_min_radius_spinner.refuse_out_of_range = true;
    state.mv_max_radius_spinner.refuse_out_of_range = true;
    match draft.size_channel {
        SizeChannelMapping::Constant { radius_pt } => {
            let cfg = ScrubUnitFieldConfig {
                step_per_pt: 0.5,
                decimals: 1,
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("bubble.size_pt", "Bubble Radius", 1.0, 24.0)
            };
            let out = render_scrub_unit_field(ui, radius_pt, &mut state.mv_min_radius_spinner, cfg, gctx.tokens, gctx.meta);
            if let Some(v) = out.committed_value {
                draft.size_channel = SizeChannelMapping::Constant { radius_pt: v.clamp_or_lo(0.5, 144.0) };
                *dirty = true;
            }
        }
        SizeChannelMapping::Variable { column, min_radius_pt, max_radius_pt } => {
            let min_cfg = ScrubUnitFieldConfig {
                step_per_pt: 0.5,
                decimals: 1,
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("bubble.min_radius", "Min Radius", 1.0, 24.0)
            };
            let min_out = render_scrub_unit_field(ui, min_radius_pt, &mut state.mv_min_radius_spinner, min_cfg, gctx.tokens, gctx.meta);
            let mut active_min = min_radius_pt;
            let mut active_max = max_radius_pt;
            if let Some(v) = min_out.committed_value {
                draft.set_size_variable(column, v, active_max);
                if let SizeChannelMapping::Variable { min_radius_pt: lo, max_radius_pt: hi, .. } = draft.size_channel {
                    active_min = lo;
                    active_max = hi;
                }
                *dirty = true;
            }

            let max_cfg = ScrubUnitFieldConfig {
                step_per_pt: 0.5,
                decimals: 1,
                allow_unit_switch: false,
                ..ScrubUnitFieldConfig::new("bubble.max_radius", "Max Radius", 1.0, active_min.max(36.0))
            };
            let max_out = render_scrub_unit_field(ui, active_max, &mut state.mv_max_radius_spinner, max_cfg, gctx.tokens, gctx.meta);
            if let Some(v) = max_out.committed_value {
                draft.set_size_variable(column, active_min, v);
                *dirty = true;
            }
        }
    }
}

fn render_bubble_label_and_overlays(
    ui: &mut Ui,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut BubblePlotInspectorState,
    col_names: &[String],
    dirty: &mut bool,
) {
    let col_count = draft.available_columns.len();
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        let label_summary = match draft.label_column {
            None => String::from("Label Column: None"),
            Some(col) => format!("Label Column: {}", col_display_name(col_names, col)),
        };
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(&label_summary, tr(gctx.locale, "tooltip.graph.bubble.label_column"));
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.label_col_prev",
                label: "Prev Label Col",
                command_id: None,
                selected: false,
                enabled: col_count > 0,
                disabled_reason: (col_count == 0).then_some("No columns available for point labels"),
            },
            gctx.tokens,
        )
        .clicked()
            && col_count > 0
        {
            draft.label_column = match draft.label_column {
                None => Some(col_count - 1),
                Some(0) => None,
                Some(c) => Some(c - 1),
            };
            *dirty = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "bubble.label_col_next",
                label: "Next Label Col",
                command_id: None,
                selected: draft.label_column.is_some(),
                enabled: col_count > 0,
                disabled_reason: (col_count == 0).then_some("No columns available for point labels"),
            },
            gctx.tokens,
        )
        .clicked()
            && col_count > 0
        {
            draft.label_column = match draft.label_column {
                None => Some(0),
                Some(c) if c + 1 < col_count => Some(c + 1),
                Some(_) => None,
            };
            *dirty = true;
        }
        if draft.label_column.is_some()
            && record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: "bubble.label_col_clear",
                    label: "Clear Label",
                    command_id: None,
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
        {
            draft.label_column = None;
            *dirty = true;
        }
    });

    ui.add_space(4.0);
    let locale = gctx.locale;
    if gctx.form(ui).modal_checkbox_with_tooltip(
        "bubble.show_convex_hulls",
        "Show convex hulls",
        draft.show_convex_hulls,
        &ControlEnablement::enabled(),
        tr(locale, "tooltip.graph.bubble.convex_hulls"),
    ) {
        draft.show_convex_hulls = !draft.show_convex_hulls;
        *dirty = true;
    }

    if gctx.form(ui).modal_checkbox_with_tooltip(
        "bubble.show_confidence_ellipses",
        "Show confidence ellipses",
        draft.show_confidence_ellipses,
        &ControlEnablement::enabled(),
        tr(locale, "tooltip.graph.bubble.confidence_ellipses"),
    ) {
        draft.show_confidence_ellipses = !draft.show_confidence_ellipses;
        *dirty = true;
    }
}
