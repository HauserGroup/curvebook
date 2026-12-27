//! Protrusion grid layout (`F6.3`, `F6.6`) and shared page-level legend (`F6.4`)
//! inspector controls rendered inside the Page Layout Composer's `Arrange` section.

use curvebook_doc::{LayoutItem, LayoutSheet, SharedLegendPosition};
use curvebook_math::SafeClamp;
use egui::{Id, Key};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, ui_kit};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::TrailingStudioContext;
use super::super::helpers::{
    StudioChipSpec, StudioCtx, StudioSegmentedOption, StudioSwitchPatchSpec, StudioTextInputSpec, effective_disabled_reason, studio_chip,
    studio_dim_label_with_tooltip, studio_segmented_patch_row, studio_switch_patch_row, studio_text_input,
};

fn gap_spinner_state(ui: &egui::Ui, key: (&str, &str)) -> ScrubUnitFieldState {
    let id = Id::unique(key);
    ui.ctx().data(|d| d.get_temp::<ScrubUnitFieldState>(id)).unwrap_or_else(|| ScrubUnitFieldState::new(ScrubUnitKind::Points))
}

fn save_gap_spinner_state(ui: &egui::Ui, key: (&str, &str), st: ScrubUnitFieldState) {
    crate::egui_shell::insert_temp_gc(ui.ctx(), Id::unique(key), st);
}

pub(super) fn render_protrusion_grid_and_shared_legend_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    margin_mm: u16,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let spec = &ls.spec;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;

    // Independent horizontal (column) and vertical (row) grid gutters (`F6.3`, `R34.14`).
    if !spec.protrusion_grid.enabled {
        let col_key = ("layout_col_gutter", ls.id.as_str());
        let mut col_st = gap_spinner_state(ui, col_key);
        let col_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.col_gutter", tr(locale, "inspector.layout.protrusion_col_gap"), 0.0, 144.0)
        };
        let col_out = render_scrub_unit_field(ui, spec.col_gutter_pt, &mut col_st, col_cfg, tokens, meta);
        save_gap_spinner_state(ui, col_key, col_st);
        if let Some(next_col) = col_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_col - spec.col_gutter_pt).abs() > 1e-6
        {
            if let Some((rows, cols)) = spec.grid_template
                && !spec.items.is_empty()
            {
                let mut next_spec = spec.clone();
                next_spec.col_gutter_pt = next_col;
                let next_items = super::arrange_layout_grid_items_with_doc(Some(app.document()), &next_spec, rows, cols, margin_mm);
                intents
                    .push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "col_gutter_pt": next_col, "items": next_items } }));
            } else {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "col_gutter_pt": next_col }));
            }
        }

        ui.add_space(gap);
        let row_key = ("layout_row_gutter", ls.id.as_str());
        let mut row_st = gap_spinner_state(ui, row_key);
        let row_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.row_gutter", tr(locale, "inspector.layout.protrusion_row_gap"), 0.0, 144.0)
        };
        let row_out = render_scrub_unit_field(ui, spec.row_gutter_pt, &mut row_st, row_cfg, tokens, meta);
        save_gap_spinner_state(ui, row_key, row_st);
        if let Some(next_row) = row_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_row - spec.row_gutter_pt).abs() > 1e-6
        {
            if let Some((rows, cols)) = spec.grid_template
                && !spec.items.is_empty()
            {
                let mut next_spec = spec.clone();
                next_spec.row_gutter_pt = next_row;
                let next_items = super::arrange_layout_grid_items_with_doc(Some(app.document()), &next_spec, rows, cols, margin_mm);
                intents
                    .push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "row_gutter_pt": next_row, "items": next_items } }));
            } else {
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "row_gutter_pt": next_row }));
            }
        }
        ui.add_space(gap);
    }

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.layout.protrusion_grid.enabled",
            tr(locale, "inspector.layout.protrusion_grid"),
            spec.protrusion_grid.enabled,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "studio.tip.layout_protrusion_grid")),
        |next| {
            let mut next_pg = spec.protrusion_grid.clone();
            next_pg.enabled = next;
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "protrusion_grid": next_pg } }));
        },
    );

    if spec.protrusion_grid.enabled {
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.layout.protrusion_grid.tight_fit",
                tr(locale, "inspector.layout.protrusion_tight_fit"),
                spec.protrusion_grid.tight_fit,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "studio.tip.layout_protrusion_tight_fit")),
            |next| {
                let mut next_pg = spec.protrusion_grid.clone();
                next_pg.tight_fit = next;
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "protrusion_grid": next_pg } }));
            },
        );

        ui.add_space(gap);
        let col_key = ("protrusion_col_gap", ls.id.as_str());
        let mut col_st = gap_spinner_state(ui, col_key);
        let col_lbl = tr(locale, "inspector.layout.protrusion_col_gap");
        let col_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.protrusion_grid.col_gap", col_lbl, 0.0, 144.0)
        };
        let cur_col_gap = spec.protrusion_grid.col_gap_pt.unwrap_or(spec.col_gutter_pt);
        let col_out = render_scrub_unit_field(ui, cur_col_gap, &mut col_st, col_cfg, tokens, meta);
        if ctx_in.enabled {
            let _ = ui_kit::show_domain_tooltip(
                &col_out.response,
                tokens,
                col_lbl,
                false,
                ui_kit::TooltipSpec::new(col_lbl).with_summary(tr(locale, "studio.tip.layout_protrusion_grid")),
            );
        }
        save_gap_spinner_state(ui, col_key, col_st);
        if let Some(next_col) = col_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_col - cur_col_gap).abs() > 1e-6
        {
            let mut next_pg = spec.protrusion_grid.clone();
            next_pg.col_gap_pt = None;
            intents.push_engine(
                "layout.setSpec",
                json!({ "sheet_id": ls.id.as_str(), "spec": { "col_gutter_pt": next_col, "protrusion_grid": next_pg } }),
            );
        }

        ui.add_space(gap);
        let row_key = ("protrusion_row_gap", ls.id.as_str());
        let mut row_st = gap_spinner_state(ui, row_key);
        let row_lbl = tr(locale, "inspector.layout.protrusion_row_gap");
        let row_cfg = ScrubUnitFieldConfig {
            command_id: Some("layout.setSpec"),
            step_per_pt: 2.0,
            decimals: 1,
            enabled: ctx_in.enabled,
            disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.layout.protrusion_grid.row_gap", row_lbl, 0.0, 144.0)
        };
        let cur_row_gap = spec.protrusion_grid.row_gap_pt.unwrap_or(spec.row_gutter_pt);
        let row_out = render_scrub_unit_field(ui, cur_row_gap, &mut row_st, row_cfg, tokens, meta);
        if ctx_in.enabled {
            let _ = ui_kit::show_domain_tooltip(
                &row_out.response,
                tokens,
                row_lbl,
                false,
                ui_kit::TooltipSpec::new(row_lbl).with_summary(tr(locale, "studio.tip.layout_protrusion_grid")),
            );
        }
        save_gap_spinner_state(ui, row_key, row_st);
        if let Some(next_row) = row_out.committed_value.map(|v| v.clamp_or_lo(0.0, 144.0))
            && (next_row - cur_row_gap).abs() > 1e-6
        {
            let mut next_pg = spec.protrusion_grid.clone();
            next_pg.row_gap_pt = None;
            intents.push_engine(
                "layout.setSpec",
                json!({ "sheet_id": ls.id.as_str(), "spec": { "row_gutter_pt": next_row, "protrusion_grid": next_pg } }),
            );
        }
    }

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.layout.shared_legend.enabled",
            tr(locale, "inspector.layout.shared_legend"),
            spec.shared_legend.enabled,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "studio.tip.layout_shared_legend")),
        |next| {
            let mut next_sl = spec.shared_legend.clone();
            next_sl.enabled = next;
            if next {
                next_sl.merge = true;
                next_sl.unique = true;
            }
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "shared_legend": next_sl } }));
        },
    );

    if spec.shared_legend.enabled {
        let pos_opts = [
            StudioSegmentedOption::new(
                "inspector.layout.shared_legend.pos.right",
                tr(locale, "inspector.layout.pos_right"),
                SharedLegendPosition::Right,
            ),
            StudioSegmentedOption::new(
                "inspector.layout.shared_legend.pos.bottom",
                tr(locale, "inspector.layout.pos_bottom"),
                SharedLegendPosition::Bottom,
            ),
            StudioSegmentedOption::new("inspector.layout.shared_legend.pos.top", tr(locale, "inspector.layout.pos_top"), SharedLegendPosition::Top),
            StudioSegmentedOption::new(
                "inspector.layout.shared_legend.pos.left",
                tr(locale, "inspector.layout.pos_left"),
                SharedLegendPosition::Left,
            ),
        ];
        let cur_pos = matches!(
            spec.shared_legend.position,
            SharedLegendPosition::Right | SharedLegendPosition::Bottom | SharedLegendPosition::Top | SharedLegendPosition::Left
        )
        .then_some(spec.shared_legend.position);
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &pos_opts,
            cur_pos,
            (Some(tr(locale, "studio.tip.layout_shared_legend_pos")), None),
            ctx_in.enabled,
            |next_pos| {
                let mut next_sl = spec.shared_legend.clone();
                next_sl.position = next_pos;
                intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "shared_legend": next_sl } }));
            },
        );
    }

    ui.add_space(gap);
    render_shared_linked_grid_labels_controls(ui, app, ls, ctx_in, meta, intents);
}

#[derive(Clone, Default)]
struct GridLabelsDraft {
    row_labels: String,
    col_labels: String,
    row_dirty: bool,
    col_dirty: bool,
    synced_seq: Option<u64>,
}

/// Format positional layout grid labels losslessly so embedded commas, quotes, and blank
/// placeholder entries round-trip without shifting subsequent labels (`CB-1520`).
fn format_grid_labels(labels: &[String]) -> String {
    if labels.is_empty() {
        return String::new();
    }
    if labels.len() == 1 && labels[0].is_empty() {
        return String::from("\"\"");
    }
    labels
        .iter()
        .map(|lbl| {
            let needs_quote = lbl.contains(',')
                || lbl.contains('"')
                || (!lbl.is_empty() && (lbl.starts_with(char::is_whitespace) || lbl.ends_with(char::is_whitespace)));
            if needs_quote { format!("\"{}\"", lbl.replace('"', "\"\"")) } else { lbl.clone() }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parse positional layout grid labels while preserving quoted commas and blank slots (`CB-1520`).
fn parse_grid_labels(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut was_quoted = false;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' && cur.trim().is_empty() && !was_quoted {
            cur.clear();
            in_quotes = true;
            was_quoted = true;
        } else if ch == ',' {
            out.push(if was_quoted { cur.clone() } else { cur.trim().to_owned() });
            cur.clear();
            was_quoted = false;
        } else {
            cur.push(ch);
        }
    }
    out.push(if was_quoted { cur } else { cur.trim().to_owned() });
    out
}

fn render_shared_linked_grid_labels_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let spec = &ls.spec;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.layout.share_linked_grid_labels",
            tr(locale, "inspector.layout.share_linked_grid_labels"),
            spec.share_linked_grid_labels,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "inspector.layout.share_linked_grid_labels.tooltip")),
        |next| {
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "share_linked_grid_labels": next }));
        },
    );

    if !spec.share_linked_grid_labels {
        return;
    }

    let draft_key = Id::unique(("inspector_layout_grid_labels_draft", ls.id.as_str()));
    let row_id = Id::unique(("inspector_layout_row_labels", ls.id.as_str()));
    let col_id = Id::unique(("inspector_layout_col_labels", ls.id.as_str()));
    let any_focused = ui.ctx().memory(|m| m.has_focus(row_id) || m.has_focus(col_id));
    let mut draft = ui.ctx().data(|d| d.get_temp::<GridLabelsDraft>(draft_key)).unwrap_or_default();
    if draft.synced_seq != Some(app.mutation_seq()) && !any_focused {
        draft.synced_seq = Some(app.mutation_seq());
        draft.row_labels = format_grid_labels(&spec.row_labels);
        draft.col_labels = format_grid_labels(&spec.col_labels);
        draft.row_dirty = false;
        draft.col_dirty = false;
    }

    let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
    let input_w = ui.available_width().max(80.0);

    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.layout.row_labels"), tr(locale, "inspector.layout.row_labels.tooltip"));
    let row_resp = studio_text_input(
        ui,
        tokens,
        meta,
        &mut draft.row_labels,
        &StudioTextInputSpec {
            id: row_id,
            widget_id: "inspector.layout.row_labels",
            label: tr(locale, "inspector.layout.row_labels"),
            hint: tr(locale, "inspector.layout.row_labels.hint"),
            width: input_w,
            enabled: ctx_in.enabled,
        },
        None,
    );
    if row_resp.changed() {
        draft.row_dirty = true;
    }
    if ctx_in.enabled && draft.row_dirty && (row_resp.lost_focus() || (enter_pressed && row_resp.has_focus())) {
        draft.row_dirty = false;
        let next_rows = parse_grid_labels(&draft.row_labels);
        if next_rows != spec.row_labels {
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "row_labels": next_rows }));
        }
    }

    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.layout.col_labels"), tr(locale, "inspector.layout.col_labels.tooltip"));
    let col_resp = studio_text_input(
        ui,
        tokens,
        meta,
        &mut draft.col_labels,
        &StudioTextInputSpec {
            id: col_id,
            widget_id: "inspector.layout.col_labels",
            label: tr(locale, "inspector.layout.col_labels"),
            hint: tr(locale, "inspector.layout.col_labels.hint"),
            width: input_w,
            enabled: ctx_in.enabled,
        },
        None,
    );
    if col_resp.changed() {
        draft.col_dirty = true;
    }
    if ctx_in.enabled && draft.col_dirty && (col_resp.lost_focus() || (enter_pressed && col_resp.has_focus())) {
        draft.col_dirty = false;
        let next_cols = parse_grid_labels(&draft.col_labels);
        if next_cols != spec.col_labels {
            intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "col_labels": next_cols }));
        }
    }
    crate::egui_shell::insert_temp_gc(ui.ctx(), draft_key, draft);

    let live_graphs: Vec<(&str, String)> = spec
        .items
        .iter()
        .filter_map(|item| match item {
            LayoutItem::LiveGraph { id, graph_sheet_id, .. } => {
                let title = app.document().graph_sheet(graph_sheet_id).map_or_else(|| id.clone(), |g| g.title.clone());
                Some((id.as_str(), title))
            }
            _ => None,
        })
        .collect();
    if !live_graphs.is_empty() {
        ui.add_space(gap);
        studio_dim_label_with_tooltip(
            ui,
            tokens,
            tr(locale, "inspector.layout.keep_own_axis_labels"),
            tr(locale, "inspector.layout.keep_own_axis_labels.tooltip"),
        );
        ui.horizontal_wrapped(|row| {
            row.spacing_mut().item_spacing = egui::vec2(gap, gap);
            for (idx, (panel_id, title)) in live_graphs.iter().enumerate() {
                let kept = spec.panel_keeps_own_axis_labels(panel_id);
                let wid = format!("inspector.layout.keep_own_axis_labels.{idx}");
                if studio_chip(
                    row,
                    tokens,
                    meta,
                    &StudioChipSpec::new(&wid, title, tr(locale, "inspector.layout.keep_own_axis_labels.tooltip"), 148.0, ctx_in.enabled)
                        .with_selected(kept)
                        .with_command_id(Some("layout.setSpec")),
                ) {
                    let mut next_ids = spec.keep_own_axis_label_panel_ids.clone();
                    if kept {
                        next_ids.retain(|pid| pid != panel_id);
                    } else {
                        next_ids.push((*panel_id).to_owned());
                    }
                    intents.push_engine("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "keep_own_axis_label_panel_ids": next_ids }));
                }
            }
        });
    }
}

#[derive(Clone, Copy)]
enum ZOrderGlyph {
    Front,
    Forward,
    Backward,
    Back,
}

fn paint_zorder_glyph(painter: &egui::Painter, rect: egui::Rect, glyph: ZOrderGlyph, color: egui::Color32, stroke_w: f32) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(stroke_w, color);
    let draw_chev = |y_tip: f32, y_wing: f32| {
        let p0 = egui::pos2(cx - 4.0, y_wing);
        let p1 = egui::pos2(cx, y_tip);
        let p2 = egui::pos2(cx + 4.0, y_wing);
        painter.line_segment([p0, p1], stroke);
        painter.line_segment([p1, p2], stroke);
    };
    match glyph {
        ZOrderGlyph::Front => {
            painter.line_segment([egui::pos2(cx - 4.5, cy - 4.5), egui::pos2(cx + 4.5, cy - 4.5)], stroke);
            draw_chev(cy - 1.5, cy + 1.5);
            draw_chev(cy + 2.0, cy + 5.0);
        }
        ZOrderGlyph::Forward => {
            draw_chev(cy - 3.5, cy + 0.5);
            painter.line_segment([egui::pos2(cx, cy - 3.0), egui::pos2(cx, cy + 4.5)], stroke);
        }
        ZOrderGlyph::Backward => {
            painter.line_segment([egui::pos2(cx, cy - 4.5), egui::pos2(cx, cy + 3.0)], stroke);
            draw_chev(cy + 3.5, cy - 0.5);
        }
        ZOrderGlyph::Back => {
            draw_chev(cy - 2.0, cy - 5.0);
            draw_chev(cy + 1.5, cy - 1.5);
            painter.line_segment([egui::pos2(cx - 4.5, cy + 4.5), egui::pos2(cx + 4.5, cy + 4.5)], stroke);
        }
    }
}

pub(super) struct LayoutZOrderStripSpec<'a> {
    pub(super) sheet_id: &'a str,
    pub(super) target_panel_idx: usize,
    pub(super) can_reorder: bool,
    pub(super) disabled_reason: Option<&'a str>,
}

pub(super) fn render_layout_zorder_strip(
    ui: &mut egui::Ui,
    tokens: &crate::egui_shell::Tokens,
    meta: &mut FrameInspectMeta,
    spec: &LayoutZOrderStripSpec<'_>,
    intents: &mut PendingUiIntents,
) {
    let LayoutZOrderStripSpec { sheet_id, target_panel_idx, can_reorder, disabled_reason } = *spec;
    let m = tokens.metrics;
    let locale = tokens.locale;
    let gap = m.space_xs;
    let btn_h = m.min_hit_target_pt;
    let avail_w = ui.available_width().max(btn_h * 4.0 + gap * 3.0);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + btn_h <= vis_clip.top() {
        ui.allocate_space(egui::Vec2::new(avail_w, btn_h));
        return;
    }
    let cell_w = ((avail_w - gap * 3.0) / 4.0).max(btn_h);
    let eff_reason = effective_disabled_reason(can_reorder, disabled_reason, locale);
    let items = [
        ("inspector.layout.zorder.front", ZOrderGlyph::Front, tr(locale, "cmd.ui.layout.bringToFront"), "bring_to_front"),
        ("inspector.layout.zorder.forward", ZOrderGlyph::Forward, tr(locale, "cmd.ui.layout.bringForward"), "bring_forward"),
        ("inspector.layout.zorder.backward", ZOrderGlyph::Backward, tr(locale, "cmd.ui.layout.sendBackward"), "send_backward"),
        ("inspector.layout.zorder.back", ZOrderGlyph::Back, tr(locale, "cmd.ui.layout.sendToBack"), "send_to_back"),
    ];
    let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = gap;
        for (wid, glyph, label, action_str) in items {
            let (rect, mut resp) =
                row.allocate_exact_size(egui::Vec2::new(cell_w, btn_h), if can_reorder { egui::Sense::click() } else { egui::Sense::hover() });
            if row.is_rect_visible(rect) {
                let fill = if !can_reorder {
                    egui::Color32::TRANSPARENT
                } else if resp.is_pointer_button_down_on() {
                    tokens.pressed_bg
                } else if resp.hovered() {
                    tokens.hover_bg
                } else {
                    egui::Color32::TRANSPARENT
                };
                let stroke = if resp.has_focus() {
                    egui::Stroke::new(m.stroke_focus_pt, tokens.focus_ring)
                } else if high_contrast {
                    egui::Stroke::new(m.stroke_thin_pt, tokens.border)
                } else {
                    egui::Stroke::new(m.stroke_thin_pt, tokens.divider)
                };
                ui_kit::paint_rect_snapped(row.painter(), rect, egui::CornerRadius::same(m.radius_md), fill, stroke, egui::StrokeKind::Inside);
                let fg = if !can_reorder {
                    tokens.text_disabled
                } else if resp.hovered() {
                    tokens.text_strong
                } else {
                    tokens.text_primary
                };
                paint_zorder_glyph(row.painter(), rect, glyph, fg, (m.stroke_thin_pt * 1.35).max(1.25));
            }
            let acc_lbl = label.to_owned();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_reorder, acc_lbl.clone()));
            let mut tip = ui_kit::TooltipSpec::new(label);
            if let Some(reason) = eff_reason {
                tip = tip.with_disabled_reason(reason);
            }
            resp = ui_kit::show_tooltip(&resp, tokens, tip);
            crate::egui_shell::form_ctx::FormCtx::workspace(row, tokens, meta).record_visible(
                &resp,
                crate::egui_shell::FrameInspectEntryInput::new(wid, "button", label)
                    .command_id(Some("layout.reorderPanel"))
                    .enabled(can_reorder)
                    .disabled_reason(eff_reason),
            );
            if can_reorder && resp.clicked() {
                intents.push_engine("layout.reorderPanel", json!({ "sheet_id": sheet_id, "panel_index": target_panel_idx, "action": action_str }));
            }
        }
    });
}

pub(super) fn render_layout_media_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    ls: &LayoutSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let sel = ctx_in.selected_panel_index;
    let img_idx = sel
        .filter(|&i| matches!(ls.spec.items.get(i), Some(curvebook_doc::LayoutItem::EmbeddedImage { .. })))
        .or_else(|| ls.spec.items.iter().position(|it| matches!(it, curvebook_doc::LayoutItem::EmbeddedImage { .. })));
    let table_idx = sel
        .filter(|&i| matches!(ls.spec.items.get(i), Some(curvebook_doc::LayoutItem::LiveTable { .. })))
        .or_else(|| ls.spec.items.iter().position(|it| matches!(it, curvebook_doc::LayoutItem::LiveTable { .. })));
    super::super::helpers::render_canvas_media_buttons(
        ui,
        app,
        super::super::helpers::MediaControlsSpec {
            prefix: "layout",
            sheet_id: &ls.id,
            insert_cmd: "layout.insertImage",
            idx_key: "panel_index",
            img_idx,
            table_idx,
        },
        ctx_in,
        meta,
        intents,
    );
}

/// Infer a layout sheet's current outer page margin in millimetres (`2..=40`, rounded to an even
/// mm step) from its placed grid panels so switching layouts shows that page's margin (`CB-1812`).
///
/// Graphs smaller than their grid cells are centred inside each cell (`fit_size_in_cell`), so
/// measuring outer edges alone confuses centring slack with page margins. When a multi-row or
/// multi-column `grid_template` is active, recover the margin from off-centre cell centres (where
/// centring slack cancels), falling back to edge distance when no off-centre slot exists or panels
/// were moved off the grid.
pub(super) fn infer_layout_margin_mm(doc: Option<&curvebook_doc::ProjectDocument>, spec: &curvebook_doc::LayoutSpec) -> u16 {
    const PT_PER_MM: f64 = 72.0 / 25.4;
    const MAX_MARGIN_PT: f64 = 40.0 * PT_PER_MM;

    let page = spec.page_size_pt();
    let mut panels = Vec::new();
    let mut min_edge_pt = f64::INFINITY;
    let mut single_graph_unshrunk = false;
    for item in &spec.items {
        let (b, unshrunk) = match item {
            curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, .. } => {
                let unshrunk = doc.and_then(|d| d.graph_sheet(graph_sheet_id)).is_some_and(|gs| {
                    let nat = gs.spec.canvas_size_pt;
                    nat.width.is_finite() && nat.height.is_finite() && bounds_pt.width + 0.5 >= nat.width && bounds_pt.height + 0.5 >= nat.height
                });
                (*bounds_pt, unshrunk)
            }
            curvebook_doc::LayoutItem::LiveTable { bounds_pt, .. } => (*bounds_pt, false),
            curvebook_doc::LayoutItem::TextCallout { .. } | curvebook_doc::LayoutItem::EmbeddedImage { .. } => continue,
        };
        if b.x.is_finite() && b.y.is_finite() && b.width.is_finite() && b.height.is_finite() {
            panels.push(b);
            single_graph_unshrunk = unshrunk;
            min_edge_pt = min_edge_pt.min(b.x).min(b.y).min(page.width - (b.x + b.width)).min(page.height - (b.y + b.height));
        }
    }
    if panels.is_empty() || !min_edge_pt.is_finite() || min_edge_pt < 0.0 {
        return 8;
    }

    if let Some((rows_u8, cols_u8)) = spec.grid_template {
        let cols = usize::from(cols_u8.max(1));
        let rows = usize::from(rows_u8.max(1)).max(panels.len().div_ceil(cols));
        let col_gutter = if spec.col_gutter_pt.is_finite() { spec.col_gutter_pt.max(0.0) } else { 12.0 };
        let row_gutter = if spec.row_gutter_pt.is_finite() { spec.row_gutter_pt.max(0.0) } else { 12.0 };
        let mut estimates = Vec::new();
        for (slot, b) in panels.iter().enumerate() {
            let col = slot % cols;
            let row = slot / cols;
            if cols > 1 {
                let k_x = (2 * col + 1) as f64 - (cols as f64);
                if k_x.abs() > 1e-6 {
                    let cx = b.x + b.width * 0.5;
                    let step_x = (cx - page.width * 0.5) / (k_x * 0.5);
                    let m_x = 0.5 * (page.width + col_gutter - (cols as f64) * step_x);
                    if m_x.is_finite() && (0.0..=MAX_MARGIN_PT + 2.0).contains(&m_x) {
                        estimates.push(m_x);
                    }
                }
            }
            if rows > 1 {
                let k_y = (2 * row + 1) as f64 - (rows as f64);
                if k_y.abs() > 1e-6 {
                    let cy = b.y + b.height * 0.5;
                    let step_y = (cy - page.height * 0.5) / (k_y * 0.5);
                    let m_y = 0.5 * (page.height + row_gutter - (rows as f64) * step_y);
                    if m_y.is_finite() && (0.0..=MAX_MARGIN_PT + 2.0).contains(&m_y) {
                        estimates.push(m_y);
                    }
                }
            }
        }
        if !estimates.is_empty() {
            estimates.sort_by(f64::total_cmp);
            let median_pt = estimates[estimates.len() / 2];
            if estimates.iter().all(|&m| (m - median_pt).abs() <= 4.0) {
                let raw_mm = (median_pt / PT_PER_MM).round();
                return (((raw_mm / 2.0).round() * 2.0).clamp_or_lo(2.0, 40.0)) as u16;
            }
        }
    }

    if min_edge_pt > MAX_MARGIN_PT + 1.0 || (panels.len() == 1 && single_graph_unshrunk && min_edge_pt > 8.0 * PT_PER_MM) {
        return 8;
    }
    let raw_mm = (min_edge_pt / PT_PER_MM).round();
    let stepped = ((raw_mm / 2.0).round() * 2.0).clamp_or_lo(2.0, 40.0);
    stepped as u16
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{LayoutItem, LayoutSpec, PageOrientation, RectPt, SheetId};

    use super::{format_grid_labels, infer_layout_margin_mm, parse_grid_labels};

    #[test]
    fn cb_1520_grid_labels_roundtrip_preserves_commas_quotes_and_blanks() {
        let cases: &[Vec<String>] = &[
            vec![],
            vec![String::new()],
            vec![String::from("Curve A"), String::from("Curve B")],
            vec![String::from("10 µM, 24 h"), String::from("Vehicle")],
            vec![String::new(), String::from("Treated"), String::new()],
            vec![String::from("Say \"Hi\", now"), String::from(" leading ")],
        ];
        for expected in cases {
            let formatted = format_grid_labels(expected);
            let parsed = parse_grid_labels(&formatted);
            assert_eq!(&parsed, expected, "formatted={formatted:?}");
        }
        // Plain human-typed comma list still parses identically.
        assert_eq!(parse_grid_labels("Curve A, Curve B"), vec![String::from("Curve A"), String::from("Curve B")]);
        assert_eq!(parse_grid_labels(", Treated"), vec![String::new(), String::from("Treated")]);
    }

    #[test]
    fn issue_647_page_layout_margin_ignores_centring_slack() {
        let make_small_panel = |idx: usize| LayoutItem::LiveGraph {
            id: format!("p-{idx}"),
            graph_sheet_id: SheetId::new(format!("g-{idx}")),
            bounds_pt: RectPt::new(0.0, 0.0, 120.0, 90.0),
            scale_percent: 100.0,
            badge_override: None,
        };

        // Centred graphs smaller than their grid cells add large centring slack; the inferred margin
        // must still recover the exact grid margin across multi-column and multi-row layouts.
        for (rows, cols, count) in [(1_u8, 2_u8, 2_usize), (2, 1, 2), (2, 2, 4), (2, 3, 6)] {
            for margin_mm in [6_u16, 8, 16, 24] {
                let mut spec = LayoutSpec {
                    width: 215.9,
                    height: 279.4,
                    orientation: PageOrientation::Portrait,
                    grid_template: Some((rows, cols)),
                    items: (0..count).map(make_small_panel).collect(),
                    ..LayoutSpec::default()
                };
                spec.items = super::super::arrange_layout_grid_items_with_doc(None, &spec, rows, cols, margin_mm);
                assert_eq!(infer_layout_margin_mm(None, &spec), margin_mm, "grid {rows}x{cols} at {margin_mm} mm must ignore centring slack");
            }
        }

        // Single 1x1 small centred graph whose slack exceeds max margin (40 mm) must fall back to default 8 mm, not clamp to 40 mm.
        let mut small_single = LayoutSpec {
            width: 215.9,
            height: 279.4,
            orientation: PageOrientation::Portrait,
            grid_template: Some((1, 1)),
            items: vec![make_small_panel(0)],
            ..LayoutSpec::default()
        };
        small_single.items = super::super::arrange_layout_grid_items_with_doc(None, &small_single, 1, 1, 8);
        assert_eq!(infer_layout_margin_mm(None, &small_single), 8, "1x1 small centred graph should not report 40 mm from page centring slack");

        // Single 1x1 wide graph constrained by 20 mm margin still recovers 20 mm.
        let mut wide_single = LayoutSpec {
            width: 215.9,
            height: 279.4,
            orientation: PageOrientation::Portrait,
            grid_template: Some((1, 1)),
            items: vec![LayoutItem::LiveGraph {
                id: String::from("p-wide"),
                graph_sheet_id: SheetId::new("g-wide"),
                bounds_pt: RectPt::new(0.0, 0.0, 560.0, 340.0),
                scale_percent: 100.0,
                badge_override: None,
            }],
            ..LayoutSpec::default()
        };
        wide_single.items = super::super::arrange_layout_grid_items_with_doc(None, &wide_single, 1, 1, 20);
        assert_eq!(infer_layout_margin_mm(None, &wide_single), 20, "1x1 edge-constrained graph must still recover 20 mm");
    }
}
