//! Explicit user-chosen dataset subset editing (`Select Datasets…`) and scoped point-override
//! reset controls for the Graph Inspector `Data` tab (`FIG-A10`, `R38.41`).
//!
//! Dispatches existing atomic undoable engine commands (`graph.setSeries` and
//! `graph.formatSelectedPoints`) without mutating source data or saved defaults.

use curvebook_doc::GraphSheet;
use egui::{CornerRadius, Vec2};
use serde_json::{Map, Value, json};

use crate::egui_shell::trailing_studio::helpers::{
    SeriesChipSwatch, StudioButtonSpec, StudioSeriesChipSpec, studio_full_button, studio_series_toggle_chip, studio_sized_button,
};
use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, rgba8_to_color32};
use crate::i18n::tr;

use super::super::push_per_series_patches;
use super::{series_primary_color, series_supports_line};

/// Return the deduplicated, in-bounds series indices targeted by the current selector state.
pub(super) fn resolved_target_indices(gs: &GraphSheet, state: &TrailingStudioEguiState) -> Vec<usize> {
    let count = gs.spec.series.len();
    if count == 0 {
        return Vec::new();
    }
    if state.graph_inspector.apply_all_series && count > 1 {
        return (0..count).collect();
    }
    if !state.graph_inspector.selected_series_subset.is_empty() {
        let mut out: Vec<usize> = state.graph_inspector.selected_series_subset.iter().copied().filter(|&i| i < count).collect();
        out.sort_unstable();
        out.dedup();
        if !out.is_empty() {
            return out;
        }
    }
    let idx = state.graph_series_index.min(count.saturating_sub(1));
    vec![idx]
}

pub(super) fn push_subset_series_patch(gs: &GraphSheet, indices: &[usize], mut fields: Map<String, Value>, intents: &mut PendingUiIntents) {
    if indices.is_empty() {
        return;
    }
    let patches: Vec<Value> = indices
        .iter()
        .map(|&idx| {
            let mut m = fields.clone();
            m.insert(String::from("series_index"), json!(idx));
            Value::Object(m)
        })
        .collect();
    fields.clear();
    push_per_series_patches(gs, patches, intents);
}

fn series_supports_connecting_line(gs: &GraphSheet, idx: usize) -> bool {
    gs.spec.series.get(idx).is_some_and(series_supports_line)
}

pub(super) fn render_subset_picker_and_override_resets(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let gap = tokens.metrics.space_xs;
    let count = gs.spec.series.len();

    if count >= 2 {
        let locale = tokens.locale;
        let subset_len = state.graph_inspector.selected_series_subset.iter().filter(|&&i| i < count).count();
        let button_label = if subset_len > 0 {
            tr(locale, "inspector.graph.select_datasets_count").replace("{n}", &subset_len.to_string())
        } else {
            tr(locale, "inspector.graph.select_datasets").to_owned()
        };
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.select_datasets",
                &button_label,
                "Choose a specific subset of datasets to format together in one undoable step",
                ctx_in.enabled,
            )
            .with_selected(state.graph_inspector.subset_picker_open || subset_len > 0),
        ) {
            state.graph_inspector.subset_picker_open = !state.graph_inspector.subset_picker_open;
        }

        if state.graph_inspector.subset_picker_open {
            let avail_w = ui.available_width().max(120.0);
            egui::Frame::NONE
                .fill(tokens.surface_recessed)
                .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |box_ui| {
                    box_ui.set_width((avail_w - 8.0).max(80.0));
                    box_ui.horizontal_wrapped(|row| {
                        row.spacing_mut().item_spacing = Vec2::splat(gap * 0.75);
                        for (idx, s) in gs.spec.series.iter().enumerate() {
                            let label = s.legend_label.clone().unwrap_or_else(|| format!("Series {}", idx + 1));
                            let swatch = rgba8_to_color32(series_primary_color(s).with_alpha(255));
                            let selected = state.graph_inspector.selected_series_subset.contains(&idx);
                            let wid = format!("inspector.graph.subset.{idx}");
                            if studio_series_toggle_chip(
                                row,
                                tokens,
                                meta,
                                &StudioSeriesChipSpec {
                                    label: &label,
                                    tooltip: "Toggle dataset in the bulk-edit subset",
                                    max_w: 140.0,
                                    selected,
                                    enabled: ctx_in.enabled,
                                    swatch: SeriesChipSwatch::Single(swatch),
                                    widget_id: &wid,
                                },
                            ) {
                                state.graph_inspector.apply_all_series = false;
                                if state.graph_inspector.selected_series_subset.contains(&idx) {
                                    state.graph_inspector.selected_series_subset.retain(|&v| v != idx);
                                } else {
                                    state.graph_inspector.selected_series_subset.push(idx);
                                    state.graph_inspector.selected_series_subset.sort_unstable();
                                }
                            }
                        }
                    });

                    let active_subset = resolved_target_indices(gs, state);
                    let has_subset = !state.graph_inspector.selected_series_subset.is_empty();
                    let subset_disabled_reason = (ctx_in.enabled && !has_subset).then_some("Select at least one dataset.");
                    let cell_w = ((box_ui.available_width() - gap) * 0.5).max(64.0);
                    box_ui.add_space(gap);
                    box_ui.horizontal(|row| {
                        row.spacing_mut().item_spacing.x = gap;
                        if studio_sized_button(
                            row,
                            tokens,
                            meta,
                            cell_w,
                            &StudioButtonSpec::new(
                                "inspector.graph.subset.opacity_half",
                                "Opacity 50%",
                                "Set fill/stroke opacity to 50% for the selected dataset subset",
                                ctx_in.enabled && has_subset,
                            )
                            .with_command_id(Some("graph.setSeries"))
                            .with_disabled_reason(subset_disabled_reason),
                        ) {
                            let mut fields = Map::new();
                            fields.insert(String::from("alpha"), json!(128));
                            push_subset_series_patch(gs, &active_subset, fields, intents);
                        }
                        if studio_sized_button(
                            row,
                            tokens,
                            meta,
                            cell_w,
                            &StudioButtonSpec::new(
                                "inspector.graph.subset.opacity_full",
                                "Opacity 100%",
                                "Set fill/stroke opacity to 100% for the selected dataset subset",
                                ctx_in.enabled && has_subset,
                            )
                            .with_command_id(Some("graph.setSeries"))
                            .with_disabled_reason(subset_disabled_reason),
                        ) {
                            let mut fields = Map::new();
                            fields.insert(String::from("alpha"), json!(255));
                            push_subset_series_patch(gs, &active_subset, fields, intents);
                        }
                    });

                    if active_subset.iter().any(|&i| series_supports_connecting_line(gs, i)) {
                        let line_targets: Vec<usize> = active_subset.iter().copied().filter(|&i| series_supports_connecting_line(gs, i)).collect();
                        box_ui.add_space(gap);
                        box_ui.horizontal(|row| {
                            row.spacing_mut().item_spacing.x = gap;
                            if studio_sized_button(
                                row,
                                tokens,
                                meta,
                                cell_w,
                                &StudioButtonSpec::new(
                                    "inspector.graph.subset.show_line",
                                    "Show line",
                                    "Connect points with lines for the selected dataset subset",
                                    ctx_in.enabled && has_subset,
                                )
                                .with_command_id(Some("graph.setSeries"))
                                .with_disabled_reason(subset_disabled_reason),
                            ) {
                                let mut fields = Map::new();
                                fields.insert(String::from("connecting_line"), json!({ "kind": "Straight" }));
                                push_subset_series_patch(gs, &line_targets, fields, intents);
                            }
                            if studio_sized_button(
                                row,
                                tokens,
                                meta,
                                cell_w,
                                &StudioButtonSpec::new(
                                    "inspector.graph.subset.hide_line",
                                    "Hide line",
                                    "Hide connecting lines for the selected dataset subset",
                                    ctx_in.enabled && has_subset,
                                )
                                .with_command_id(Some("graph.setSeries"))
                                .with_disabled_reason(subset_disabled_reason),
                            ) {
                                let mut fields = Map::new();
                                fields.insert(String::from("connecting_line"), Value::Null);
                                push_subset_series_patch(gs, &line_targets, fields, intents);
                            }
                        });
                    }
                });
        }
    }

    // Scoped point-override resets (series/subset scope and whole-graph scope).
    if !gs.spec.point_overrides.is_empty() {
        let targets = resolved_target_indices(gs, state);
        let scoped_overrides: Vec<Value> = gs
            .spec
            .point_overrides
            .iter()
            .filter(|ov| targets.contains(&ov.series_index))
            .map(|ov| match ov.subcol {
                Some(sc) => json!({ "series_index": ov.series_index, "point_index": ov.point_index, "subcol": sc }),
                None => json!({ "series_index": ov.series_index, "point_index": ov.point_index }),
            })
            .collect();
        let scoped_count = scoped_overrides.len();
        let total_count = gs.spec.point_overrides.len();

        if scoped_count > 0 && scoped_count < total_count {
            let lbl = format!("Reset series overrides ({scoped_count})");
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(
                    "inspector.graph.reset_series_overrides",
                    &lbl,
                    "Clear per-point style overrides on the targeted dataset(s) while preserving overrides on other datasets",
                    ctx_in.enabled,
                )
                .with_command_id(Some("graph.formatSelectedPoints")),
            ) {
                intents
                    .push_engine("graph.formatSelectedPoints", json!({ "sheet_id": gs.id.as_str(), "mode": "clear", "overrides": scoped_overrides }));
            }
        }
        let all_lbl = format!("Reset point overrides ({total_count})");
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.graph.reset_all_point_overrides",
                &all_lbl,
                "Clear all per-point style overrides on this graph in one undoable step",
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.formatSelectedPoints")),
        ) {
            intents.push_engine("graph.formatSelectedPoints", json!({ "sheet_id": gs.id.as_str(), "mode": "clear" }));
        }
    }
}
