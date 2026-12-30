//! Unified frozen 2-tier column headers and row-title header band across all 8 table archetypes.

use std::collections::HashSet;
use std::ops::Range;

use curvebook_doc::{ColumnDesignHint, ColumnProfile, DataSheet, SheetId, SubcolumnMode, TableArchetype, XColumnMode, default_column_label};
use egui::{Align, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};

use crate::grid_view::grid_tr;
use crate::inspect::ZLayer;

use super::super::column_profile::{CachedSheetColumnProfiles, HEADER_PROFILE_CUE_SLOT_W_PT, HeaderProfileCueSpec, paint_header_profile_cue};
use super::super::{FrameInspectEntryInput, UiIntent};
use super::GridInlineEditTarget;
use super::inline_edit::begin_inline_edit;
use super::mv_roles::render_mv_tier2_role_chip;
use super::nested_header::{
    choose_nested_row_axis_display_label, nested_bio_unit_tooltip, nested_group_tooltip, nested_tier2_bg, paint_nested_group_header_title,
    render_nested_corner_tier2_label,
};
use super::shared::{
    CellTextStyle, ColHeaderSortTarget, GridDragOutcome, MultiGridCtx, MultiGridFrameState, SelectionFastLookup, compute_visible_range,
    is_multi_click_edit, open_col_header_context_menu, paint_find_highlight, record_meta_if_enabled, record_meta_with_unclipped_if_enabled,
    render_ellipsized_text, render_ellipsized_text_in_layout, set_grid_focus_active,
};

pub(super) fn is_factor_title_editing(state: &super::ColumnGridEguiState, _sheet_id: &SheetId) -> bool {
    state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::RowFactorTitle)
}

pub(super) fn current_row_factor_title(arch: &TableArchetype) -> Option<&str> {
    match arch {
        TableArchetype::Grouped(g) => Some(g.row_factor_title.as_str()),
        TableArchetype::Contingency(c) => Some(c.row_factor_title.as_str()),
        _ => None,
    }
}

/// Tooltip design-hint tag for a [`curvebook_doc::ColumnTable`] (`AUD-13-24`).
///
/// Pre-summarized subcolumn modes (`MeanSdN`, `MeanSemN`, `MeanCvN`, `MeanLowHigh`,
/// `UpperLowerLimits`, `MedianIqr`) always display `"Summary"` alongside explicit
/// [`ColumnDesignHint::PrecomputedError`].
#[must_use]
pub fn column_design_hint_tag(col_t: &curvebook_doc::ColumnTable) -> &'static str {
    if col_t.subcolumn_mode.is_pre_summarized() {
        return "Summary";
    }
    match col_t.design_hint {
        ColumnDesignHint::UnpairedReplicates => "Unpaired",
        ColumnDesignHint::PairedRepeatedMeasures => "Paired",
        ColumnDesignHint::PrecomputedError => "Summary",
    }
}

pub(super) fn column_subcolumn_role_label(mode: SubcolumnMode, subcol: usize, locale: &str) -> String {
    match mode {
        SubcolumnMode::Single => String::from("Y"),
        SubcolumnMode::MeanSd => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => grid_tr(locale, "w5.grid_core.sd_col", "SD").to_owned(),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::MeanSem => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => grid_tr(locale, "w5.grid_core.sem_col", "SEM").to_owned(),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::MeanSdN => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => grid_tr(locale, "w5.grid_core.sd_col", "SD").to_owned(),
            2 => grid_tr(locale, "w5.grid_core.n_col", "N").to_owned(),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::MeanSemN => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => grid_tr(locale, "w5.grid_core.sem_col", "SEM").to_owned(),
            2 => grid_tr(locale, "w5.grid_core.n_col", "N").to_owned(),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::MeanCvN => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => String::from("%CV"),
            2 => grid_tr(locale, "w5.grid_core.n_col", "N").to_owned(),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::MeanLowHigh => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => String::from("-Err"),
            2 => String::from("+Err"),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::UpperLowerLimits => match subcol {
            0 => grid_tr(locale, "w5.grid_core.mean_col", "Mean").to_owned(),
            1 => grid_tr(locale, "w5.grid_core.min_col", "Min").to_owned(),
            2 => grid_tr(locale, "w5.grid_core.max_col", "Max").to_owned(),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::MedianIqr => match subcol {
            0 => grid_tr(locale, "w5.grid_core.median_col", "Median").to_owned(),
            1 => String::from("Q1"),
            2 => String::from("Q3"),
            _ => format!("Y{}", subcol + 1),
        },
        SubcolumnMode::RawReplicates(n) => {
            if n <= 1 && subcol == 0 {
                String::from("Y")
            } else {
                format!("Y{}", subcol + 1)
            }
        }
    }
}

pub(super) fn render_multi_corner(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) {
    let app = mctx.app;
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let cr = geom.corner_rect;
    ui.painter().rect_filled(cr, 0.0, tokens.header_bg);
    if geom.nested_summary_rect.is_none() {
        ui.painter().rect_stroke(cr, 0.0, Stroke::new(1.0, tokens.border), StrokeKind::Inside);
    }

    let y1 = cr.min.y;
    let y2 = y1 + geom.h_tier1;
    let y3 = cr.max.y;
    let x_mid = cr.min.x + geom.row_num_w;
    let x_end = cr.max.x;
    let rt_band_label = row_titles_band_label(ds, &app.locale);

    let hash_r = Rect::from_min_max(pos2(cr.min.x, y1), pos2(x_mid, y2));
    let hash_resp = ui
        .scope_builder(UiBuilder::new().id_salt("grid_corner_hash").max_rect(hash_r).accessibility_parent(mctx.a11y.header_row0_id), |ui| {
            ui.interact(hash_r, ui.make_persistent_id("grid.corner.row_num"), if blocked { Sense::hover() } else { Sense::click() })
        })
        .inner;
    render_ellipsized_text(
        ui,
        hash_r,
        "#",
        CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted, Align::Center),
    );
    hash_resp.widget_info(|| WidgetInfo::labeled(egui::Role::ColumnHeader, true, String::from("#")));
    ui.ctx().accesskit_node_builder(hash_resp.id, |node| {
        node.set_row_index(0);
        node.set_column_index(0);
    });
    record_meta_if_enabled(
        ui,
        fstate.meta,
        fstate.state.record_inspect_meta,
        &hash_resp,
        FrameInspectEntryInput {
            widget_id: "grid.corner.row_num",
            role: "label",
            label: "#",
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    if !blocked && hash_resp.secondary_clicked() {
        let pos = hash_resp.interact_pointer_pos().unwrap_or_else(|| hash_resp.rect.center());
        open_col_header_context_menu(fstate, pos, ColHeaderSortTarget::RowTitle, rt_band_label.clone());
        ui.ctx().request_repaint();
    }

    let rt_hdr_r = Rect::from_min_max(pos2(x_mid, y1), pos2(x_end, y2));
    let is_nested = matches!(ds.archetype, TableArchetype::Nested(_));
    let row_factor = current_row_factor_title(&ds.archetype).map(str::to_owned);
    let row_factor_editable = !blocked && !ds.frozen && !geom.row_titles_collapsed && row_factor.is_some();
    let editing_row_factor =
        row_factor_editable && fstate.state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::RowFactorTitle);
    if !editing_row_factor {
        let rt_sense = if blocked { Sense::hover() } else { Sense::click() };
        let rt_resp = ui
            .scope_builder(UiBuilder::new().id_salt("grid_corner_rt").max_rect(rt_hdr_r).accessibility_parent(mctx.a11y.header_row0_id), |ui| {
                ui.interact(rt_hdr_r, ui.make_persistent_id("grid.row_titles.band"), rt_sense)
            })
            .inner;
        let mut rt_elided = false;
        if !geom.row_titles_collapsed {
            let text_rect = rt_hdr_r.shrink2(vec2(5.0, 1.0));
            let display_label =
                if is_nested { choose_nested_row_axis_display_label(ui, text_rect, tokens, mctx.locale).0 } else { rt_band_label.as_str() };
            let (elided, _) = render_ellipsized_text(
                ui,
                text_rect,
                display_label,
                CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_strong, Align::LEFT),
            );
            rt_elided = elided;
            if rt_elided {
                fstate.state.ellipsized_headers += 1;
            }
        }
        if row_factor_editable && rt_resp.hovered() {
            ui.painter().rect_filled(rt_hdr_r, CornerRadius::ZERO, tokens.hover_bg);
            let _ = crate::egui_shell::ui_kit::show_tooltip(
                &rt_resp,
                tokens,
                crate::egui_shell::ui_kit::TooltipSpec::new(crate::i18n::tr(mctx.locale, "grid.tooltip.edit_row_factor_title")),
            );
        } else if is_nested && rt_resp.hovered() {
            let _ = crate::egui_shell::ui_kit::show_tooltip(
                &rt_resp,
                tokens,
                crate::egui_shell::ui_kit::TooltipSpec::new(&rt_band_label)
                    .with_summary(crate::i18n::tr(mctx.locale, "grid.nested.tooltip_row_axis")),
            );
        }
        let acc_rt = rt_band_label.clone();
        let has_row_factor = row_factor.is_some();
        let role = if has_row_factor { egui::Role::Button } else { egui::Role::ColumnHeader };
        rt_resp.widget_info(move || WidgetInfo::labeled(role, !has_row_factor || row_factor_editable, acc_rt.clone()));
        ui.ctx().accesskit_node_builder(rt_resp.id, |node| {
            node.set_row_index(0);
            node.set_column_index(1);
            if is_nested {
                node.set_description(crate::i18n::tr(mctx.locale, "grid.nested.tooltip_row_axis").to_owned());
            }
        });
        record_meta_if_enabled(
            ui,
            fstate.meta,
            fstate.state.record_inspect_meta,
            &rt_resp,
            FrameInspectEntryInput {
                widget_id: "grid.row_titles.band",
                role: if has_row_factor { "button" } else { "label" },
                label: &rt_band_label,
                command_id: row_factor.as_ref().map(|_| "table.setTitles"),
                value: row_factor.as_deref().map(|rf| serde_json::Value::String(rf.to_owned())),
                enabled: !has_row_factor || row_factor_editable,
                disabled_reason: (has_row_factor && !row_factor_editable).then_some("Frozen or blocked"),
                z_layer: ZLayer::Workspace,
                ellipsized: is_nested && rt_elided,
                full_label: (is_nested && rt_elided).then_some(rt_band_label.as_str()),
            },
        );
        if row_factor_editable
            && is_multi_click_edit(&rt_resp)
            && let Some(rf) = row_factor.as_deref()
        {
            begin_inline_edit(ui, mctx, fstate, GridInlineEditTarget::RowFactorTitle, rf.to_owned());
        } else if !blocked && rt_resp.secondary_clicked() {
            let pos = rt_resp.interact_pointer_pos().unwrap_or_else(|| rt_resp.rect.center());
            open_col_header_context_menu(fstate, pos, ColHeaderSortTarget::RowTitle, rt_band_label);
            ui.ctx().request_repaint();
        }
    }

    if is_nested && geom.h_tier2 > 0.0 {
        let tier2_r = Rect::from_min_max(pos2(cr.min.x, y2), pos2(cr.max.x, y3));
        render_nested_corner_tier2_label(ui, mctx, fstate, tier2_r);
    }

    let p = ui.painter();
    if geom.h_tier2 > 0.0 {
        p.line_segment([pos2(cr.min.x, y2), pos2(cr.max.x, y2)], Stroke::new(1.0, tokens.divider));
    }
    let x_mid_bottom = if is_nested && geom.h_tier2 > 0.0 { y2 } else { y3 };
    p.line_segment([pos2(x_mid, y1), pos2(x_mid, x_mid_bottom)], Stroke::new(1.0, tokens.divider));
    if geom.nested_summary_rect.is_some() {
        p.line_segment([pos2(cr.max.x, y1), pos2(cr.max.x, y3)], Stroke::new(1.5, tokens.border));
    }
    p.line_segment([pos2(cr.min.x, y3), pos2(cr.max.x, y3)], Stroke::new(1.5, tokens.border));
}

fn row_titles_band_label(ds: &DataSheet, locale: &str) -> String {
    match &ds.archetype {
        TableArchetype::Grouped(g) if !g.row_factor_title.trim().is_empty() => g.row_factor_title.clone(),
        TableArchetype::Contingency(c) if !c.row_factor_title.trim().is_empty() => c.row_factor_title.clone(),
        TableArchetype::PartsOfWhole(_) => String::from("Slice Labels"),
        TableArchetype::Nested(_) => crate::i18n::tr(locale, "grid.nested.tech_replicates").to_owned(),
        _ => grid_tr(locale, "cmd.ui.view.rowTitles.toggle", "Row Titles").to_owned(),
    }
}

pub(super) struct MultiColHeaderView<'a> {
    pub(super) scroll_x: f32,
    pub(super) vis_flat_hint: &'a Range<usize>,
    pub(super) active_mv_operands: &'a HashSet<usize>,
    pub(super) sel: &'a SelectionFastLookup<'a>,
    pub(super) drag_outcome: &'a GridDragOutcome,
    pub(super) profiles: &'a CachedSheetColumnProfiles,
}

pub(super) fn render_multi_column_headers(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, view: &MultiColHeaderView<'_>) {
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let hdr_rect = geom.col_header_rect;
    if !hdr_rect.is_positive() {
        return;
    }
    let vis_flat = if view.vis_flat_hint.is_empty() {
        compute_visible_range(view.scroll_x, hdr_rect.width(), geom.subcol_w, geom.total_flat_cols)
    } else {
        view.vis_flat_hint.clone()
    };

    ui.scope_builder(UiBuilder::new().id_salt("grid_col_headers").max_rect(hdr_rect).accessibility_parent(mctx.a11y.header_row0_id), |hdr_ui| {
        hdr_ui.set_clip_rect(hdr_rect);
        hdr_ui.painter().rect_filled(hdr_rect, 0.0, tokens.header_bg);

        let y1 = hdr_rect.min.y;
        let y2 = y1 + geom.h_tier1;
        let y3 = hdr_rect.max.y;

        if matches!(mctx.ds.archetype, TableArchetype::Nested(_)) && geom.h_tier2 > 0.0 {
            hdr_ui.painter().rect_filled(Rect::from_min_max(pos2(hdr_rect.min.x, y2), pos2(hdr_rect.max.x, y3)), 0.0, nested_tier2_bg(tokens));
        }

        if geom.x_subcols > 0 && vis_flat.start < geom.x_subcols {
            render_multi_x_headers(hdr_ui, mctx, fstate, &vis_flat, view.scroll_x, view.drag_outcome, view.profiles);
        }

        let vis_data_start = vis_flat.start.saturating_sub(geom.x_subcols);
        let vis_data_end = vis_flat.end.saturating_sub(geom.x_subcols);
        if vis_data_start < vis_data_end && geom.col_count > 0 {
            render_multi_data_col_headers(hdr_ui, mctx, fstate, vis_data_start..vis_data_end, view);
        }

        if geom.h_tier2 > 0.0 {
            hdr_ui.painter().line_segment([pos2(hdr_rect.min.x, y2), pos2(hdr_rect.max.x, y2)], Stroke::new(1.0, tokens.divider));
        }
        hdr_ui.painter().line_segment([pos2(hdr_rect.min.x, y3), pos2(hdr_rect.max.x, y3)], Stroke::new(1.5, tokens.border));
    });
}

fn header_title_text_rect(title_r: Rect, has_cue: bool) -> Rect {
    if has_cue {
        Rect::from_min_max(pos2(title_r.min.x + 3.0, title_r.min.y + 1.0), pos2(title_r.max.x - 1.0, title_r.max.y - 1.0))
    } else {
        title_r.shrink2(vec2(4.0, 1.0))
    }
}

fn render_multi_x_headers(
    hdr_ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    vis_flat: &Range<usize>,
    scroll_x: f32,
    drag_outcome: &GridDragOutcome,
    profiles: &CachedSheetColumnProfiles,
) {
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let hdr_rect = geom.col_header_rect;
    let y1 = hdr_rect.min.y;
    let y2 = y1 + geom.h_tier1;
    let y3 = hdr_rect.max.y;
    let x_x0 = hdr_rect.min.x - scroll_x;
    #[allow(clippy::cast_precision_loss)]
    let x_w = (geom.x_subcols as f32) * geom.subcol_w;
    let super_x = if matches!(ds.archetype, TableArchetype::Survival(_)) { "Time" } else { "X" };

    for sx in 0..geom.x_subcols {
        if !vis_flat.contains(&sx) {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let sx_x0 = x_x0 + (sx as f32) * geom.subcol_w;
        let sx_x1 = sx_x0 + geom.subcol_w;
        let x_col_sel = fstate.aux.x_full_subcol_selected(geom, sx) || fstate.aux.x_contains_subcol(sx);

        let t1_raw = Rect::from_min_max(pos2(sx_x0, y1), pos2(sx_x1, y2));
        let t1_r = t1_raw.intersect(hdr_rect);
        let x_title = x_column_title(&ds.archetype, sx, mctx.locale);
        let editing_x_title = fstate.state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::XTitle { subcol: sx });
        if t1_r.width() > 2.0 && !editing_x_title {
            let wid = format!("grid.x_title.{sx}");
            let x_title_editable = !blocked && !ds.frozen && sx == 0;
            let x_profile = profiles.x_column(sx);
            let show_x_cue = x_profile.is_some_and(ColumnProfile::has_notable_cue) && t1_r.width() >= 44.0;
            let (title_r, cue_r) = if show_x_cue {
                let split_x = (t1_r.max.x - HEADER_PROFILE_CUE_SLOT_W_PT).max(t1_r.min.x + 8.0);
                (Rect::from_min_max(t1_r.min, pos2(split_x, t1_r.max.y)), Some(Rect::from_min_max(pos2(split_x, t1_r.min.y), t1_r.max)))
            } else {
                (t1_r, None)
            };
            let resp = hdr_ui.interact(title_r, hdr_ui.make_persistent_id(&wid), if blocked { Sense::hover() } else { Sense::click_and_drag() });
            let x_sentinel = crate::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL;
            let x_find_active = sx == 0 && fstate.state.active_find_matches.as_ref().is_some_and(|h| h.active_col_title == Some(x_sentinel));
            let x_find_match =
                x_find_active || (sx == 0 && fstate.state.active_find_matches.as_ref().is_some_and(|h| h.matching_col_titles.contains(&x_sentinel)));
            if x_find_match {
                super::shared::paint_find_highlight(hdr_ui, t1_r, tokens, x_find_active);
            } else if x_col_sel {
                let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.header_bg };
                hdr_ui.painter().rect_filled(t1_r, 0.0, fill);
            } else if resp.hovered() && x_title_editable {
                hdr_ui.painter().rect_filled(t1_r, 0.0, tokens.hover_bg);
            }
            render_ellipsized_text(
                hdr_ui,
                header_title_text_rect(title_r, show_x_cue),
                &x_title,
                CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_strong, Align::Center),
            );
            if let (Some(cr), Some(prof)) = (cue_r, x_profile) {
                let cwid = format!("grid.x_profile_cue.{sx}");
                let cue_title = if x_title.trim().is_empty() { super_x } else { x_title.as_str() };
                paint_header_profile_cue(
                    hdr_ui,
                    tokens,
                    &HeaderProfileCueSpec {
                        cue_rect: cr,
                        locale: mctx.locale,
                        wid: &cwid,
                        col_title: cue_title,
                        profile: prof,
                        record_meta: fstate.state.record_inspect_meta,
                    },
                    fstate.meta,
                );
            }
            let acc = format!("X Title: {x_title}");
            resp.widget_info(move || WidgetInfo::labeled(egui::Role::ColumnHeader, x_title_editable, acc.clone()));
            hdr_ui.ctx().accesskit_node_builder(resp.id, |node| {
                node.set_row_index(0);
                node.set_column_index(mctx.a11y.data_col_offset + sx);
            });
            record_meta_with_unclipped_if_enabled(
                hdr_ui,
                fstate.meta,
                fstate.state.record_inspect_meta,
                &resp,
                t1_raw,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "button",
                    label: &x_title,
                    command_id: Some("table.setTitles"),
                    value: Some(serde_json::Value::String(x_title.clone())),
                    enabled: x_title_editable,
                    disabled_reason: if blocked {
                        Some("modal dialog is active")
                    } else if ds.frozen {
                        Some("Data sheet is frozen (read-only).")
                    } else if sx != 0 {
                        Some("X error subcolumn title is derived.")
                    } else {
                        None
                    },
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if !drag_outcome.suppress_click_this_frame && resp.clicked() {
                if x_title_editable {
                    begin_inline_edit(hdr_ui, mctx, fstate, GridInlineEditTarget::XTitle { subcol: sx }, x_title);
                } else if !drag_outcome.press_selected_x && !blocked && geom.row_count > 0 {
                    fstate.aux.selected_x_anchor = Some((0, sx));
                    fstate.aux.selected_x_cell = Some((geom.row_count - 1, sx));
                    super::shared::push_select_x_range_if_needed(mctx.app, &ds.id, (0, sx), (geom.row_count - 1, sx), fstate.intents);
                    set_grid_focus_active(hdr_ui, true);
                    hdr_ui.ctx().request_repaint();
                }
            } else if !blocked && resp.secondary_clicked() {
                let pos = resp.interact_pointer_pos().unwrap_or_else(|| resp.rect.center());
                let label = if x_title.trim().is_empty() { super_x.to_owned() } else { x_title };
                open_col_header_context_menu(fstate, pos, ColHeaderSortTarget::X { subcol: None }, label);
                hdr_ui.ctx().request_repaint();
            }
        }

        if geom.h_tier2 > 0.0 {
            let t2_r = Rect::from_min_max(pos2(sx_x0, y2), pos2(sx_x1, y3)).intersect(hdr_rect);
            let x_sub_lbl = x_subcolumn_label(&ds.archetype, sx, &mctx.app.locale);
            if t2_r.width() > 2.0 {
                let swid = format!("grid.subcol_hdr.x.{sx}");
                let tier2_parent = mctx.a11y.header_row1_id.unwrap_or(mctx.a11y.header_row0_id);
                let sresp = hdr_ui
                    .scope_builder(UiBuilder::new().id_salt(("grid_x_subhdr", sx)).max_rect(t2_r).accessibility_parent(tier2_parent), |sub_ui| {
                        sub_ui.interact(t2_r, sub_ui.make_persistent_id(&swid), if blocked { Sense::hover() } else { Sense::click_and_drag() })
                    })
                    .inner;
                if x_col_sel {
                    let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.header_bg };
                    hdr_ui.painter().rect_filled(t2_r, 0.0, fill);
                }
                let x_sub_col = if x_col_sel && mctx.pane_focused { tokens.text_strong } else { tokens.text_muted };
                render_ellipsized_text(
                    hdr_ui,
                    t2_r.shrink2(vec2(3.0, 1.0)),
                    &x_sub_lbl,
                    CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_small_pt), x_sub_col, Align::Center),
                );
                let acc_s = x_sub_lbl.clone();
                sresp.widget_info(move || WidgetInfo::labeled(egui::Role::ColumnHeader, true, acc_s.clone()));
                hdr_ui.ctx().accesskit_node_builder(sresp.id, |node| {
                    node.set_row_index(1);
                    node.set_column_index(mctx.a11y.data_col_offset + sx);
                });
                record_meta_if_enabled(
                    hdr_ui,
                    fstate.meta,
                    fstate.state.record_inspect_meta,
                    &sresp,
                    FrameInspectEntryInput {
                        widget_id: &swid,
                        role: "columnheader",
                        label: &x_sub_lbl,
                        command_id: None,
                        value: None,
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if !drag_outcome.suppress_click_this_frame && !drag_outcome.press_selected_x && sresp.clicked() && !blocked && geom.row_count > 0 {
                    fstate.aux.selected_x_anchor = Some((0, sx));
                    fstate.aux.selected_x_cell = Some((geom.row_count - 1, sx));
                    super::shared::push_select_x_range_if_needed(mctx.app, &ds.id, (0, sx), (geom.row_count - 1, sx), fstate.intents);
                    set_grid_focus_active(hdr_ui, true);
                    hdr_ui.ctx().request_repaint();
                } else if !blocked && sresp.secondary_clicked() {
                    let pos = sresp.interact_pointer_pos().unwrap_or_else(|| sresp.rect.center());
                    open_col_header_context_menu(fstate, pos, ColHeaderSortTarget::X { subcol: Some(sx) }, x_sub_lbl);
                    hdr_ui.ctx().request_repaint();
                }
            }
        }
        hdr_ui.painter().line_segment([pos2(sx_x1, y1), pos2(sx_x1, y3)], Stroke::new(1.0, tokens.divider));
    }
    let x_sep_x = x_x0 + x_w;
    hdr_ui.painter().line_segment([pos2(x_sep_x, y1), pos2(x_sep_x, y3)], Stroke::new(1.5, tokens.border));
}

struct ColTier1Slot {
    col: usize,
    span_subs: usize,
    t1_r: Rect,
    t1_raw: Rect,
}

struct ColSubcolumnTier2Slot {
    col: usize,
    span_subs: usize,
    cx0: f32,
    mv_operand_tinted: bool,
}

fn render_multi_data_col_headers(
    hdr_ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    vis_data: Range<usize>,
    view: &MultiColHeaderView<'_>,
) {
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let hdr_rect = geom.col_header_rect;
    let y1 = hdr_rect.min.y;
    let y2 = y1 + geom.h_tier1;
    let y3 = hdr_rect.max.y;
    let first_col = geom.flat_data_to_coord(vis_data.start).map_or(0, |(c, _)| c);
    let last_col = geom.flat_data_to_coord(vis_data.end.saturating_sub(1)).map_or(geom.col_count - 1, |(c, _)| c);

    for col in first_col..=last_col.min(geom.col_count.saturating_sub(1)) {
        let (span_flat_start, span_subs) = geom.col_span_flat(col);
        #[allow(clippy::cast_precision_loss)]
        let cx0 = hdr_rect.min.x + (span_flat_start as f32) * geom.subcol_w - view.scroll_x;
        #[allow(clippy::cast_precision_loss)]
        let cx1 = cx0 + (span_subs as f32) * geom.subcol_w;
        let any_col_selected = fstate.aux.selected_x_cell.is_none() && view.sel.contains_col(geom, col);
        let mv_operand = view.active_mv_operands.contains(&col);

        let t1_raw = Rect::from_min_max(pos2(cx0, y1), pos2(cx1, y2));
        let t1_r = t1_raw.intersect(hdr_rect);
        if mv_operand {
            hdr_ui.painter().rect_filled(t1_r, 0.0, tokens.accent.linear_multiply(0.14));
        } else if any_col_selected {
            let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.header_bg };
            hdr_ui.painter().rect_filled(t1_r, 0.0, fill);
        }

        if t1_r.width() > 4.0 && fstate.state.inline_edit.as_ref().is_none_or(|e| e.target != GridInlineEditTarget::ColumnTitle { col }) {
            render_data_col_tier1_title(
                hdr_ui,
                mctx,
                fstate,
                ColTier1Slot { col, span_subs, t1_r, t1_raw },
                view.drag_outcome,
                view.profiles.data_column(col),
            );
        }

        if geom.h_tier2 > 0.0 {
            if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
                if let Some(var) = mv.variables.get(col) {
                    let chip_raw = Rect::from_min_max(pos2(cx0, y2), pos2(cx1, y3));
                    let chip_r = chip_raw.intersect(hdr_rect);
                    if mv_operand {
                        hdr_ui.painter().rect_filled(chip_r, 0.0, tokens.accent.linear_multiply(0.14));
                    } else if any_col_selected {
                        let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.header_bg };
                        hdr_ui.painter().rect_filled(chip_r, 0.0, fill);
                    }
                    if chip_r.width() > 6.0 {
                        let tier2_parent = mctx.a11y.header_row1_id.unwrap_or(mctx.a11y.header_row0_id);
                        hdr_ui.scope_builder(
                            UiBuilder::new().id_salt(("grid_mv_role_hdr", col)).max_rect(chip_r).accessibility_parent(tier2_parent),
                            |sub_ui| {
                                sub_ui.set_clip_rect(hdr_rect);
                                render_mv_tier2_role_chip(sub_ui, mctx, fstate, col, var, chip_r, chip_raw);
                            },
                        );
                    }
                }
            } else {
                render_subcolumn_tier2_cells(
                    hdr_ui,
                    mctx,
                    fstate,
                    ColSubcolumnTier2Slot { col, span_subs, cx0, mv_operand_tinted: mv_operand },
                    view,
                );
            }
        }
        hdr_ui.painter().line_segment([pos2(cx1, y1), pos2(cx1, y3)], Stroke::new(1.25, tokens.border));
    }
}

fn render_data_col_tier1_title(
    hdr_ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    slot: ColTier1Slot,
    drag_outcome: &GridDragOutcome,
    profile: Option<&ColumnProfile>,
) {
    let ColTier1Slot { col, span_subs, t1_r, t1_raw } = slot;
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let last_row = geom.row_count.saturating_sub(1);
    let col_title = data_column_title(&ds.archetype, col);
    let wid = format!("grid.col_title.{col}");
    let col_editable = !blocked && !ds.frozen;
    let show_cue = profile.is_some_and(ColumnProfile::has_notable_cue) && t1_r.width() >= 44.0;
    let (title_r, title_raw, cue_r) = if show_cue {
        let split_x = (t1_r.max.x - HEADER_PROFILE_CUE_SLOT_W_PT).max(t1_r.min.x + 8.0);
        let raw_split_x = (t1_raw.max.x - HEADER_PROFILE_CUE_SLOT_W_PT).max(t1_raw.min.x + 8.0);
        (
            Rect::from_min_max(t1_r.min, pos2(split_x, t1_r.max.y)),
            Rect::from_min_max(t1_raw.min, pos2(raw_split_x, t1_raw.max.y)),
            Some(Rect::from_min_max(pos2(split_x, t1_r.min.y), t1_r.max)),
        )
    } else {
        (t1_r, t1_raw, None)
    };
    let resp = hdr_ui.interact(title_r, hdr_ui.make_persistent_id(&wid), if blocked { Sense::hover() } else { Sense::click_and_drag() });
    let col_find_active = fstate.state.active_find_matches.as_ref().is_some_and(|h| h.active_col_title == Some(col));
    let col_find_match = col_find_active || fstate.state.active_find_matches.as_ref().is_some_and(|h| h.matching_col_titles.contains(&col));
    if col_find_match {
        paint_find_highlight(hdr_ui, t1_r, tokens, col_find_active);
    } else if resp.hovered() && col_editable {
        hdr_ui.painter().rect_filled(t1_r, 0.0, tokens.hover_bg);
    }
    let is_nested = matches!(ds.archetype, TableArchetype::Nested(_));
    let ellip = if is_nested {
        paint_nested_group_header_title(
            hdr_ui,
            header_title_text_rect(title_raw, show_cue),
            header_title_text_rect(title_r, show_cue),
            &col_title,
            tokens,
            mctx.locale,
        )
    } else {
        let (elided, _) = render_ellipsized_text_in_layout(
            hdr_ui,
            header_title_text_rect(title_raw, show_cue),
            header_title_text_rect(title_r, show_cue),
            &col_title,
            CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_strong, Align::Center),
        );
        elided
    };
    if ellip {
        fstate.state.ellipsized_headers += 1;
    }
    if resp.hovered() {
        if is_nested {
            let group_tip = nested_group_tooltip(&col_title, span_subs, mctx.locale);
            let _ = crate::egui_shell::ui_kit::show_tooltip(
                &resp,
                tokens,
                crate::egui_shell::ui_kit::TooltipSpec::new(&col_title).with_summary(&group_tip),
            );
        } else if ellip {
            let _ = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(&col_title));
        }
    }
    let acc = if is_nested { format!("{}: {col_title}", crate::i18n::tr(mctx.locale, "grid.nested.group")) } else { col_title.clone() };
    resp.widget_info(move || WidgetInfo::labeled(egui::Role::ColumnHeader, col_editable, acc.clone()));
    let (span_flat_start, _) = geom.col_span_flat(col);
    hdr_ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_row_index(0);
        node.set_column_index(mctx.a11y.data_col_offset + geom.x_subcols + span_flat_start);
        if span_subs > 1 {
            node.set_column_span(span_subs);
        }
        if is_nested {
            node.set_description(nested_group_tooltip(&col_title, span_subs, mctx.locale));
        }
    });
    record_meta_with_unclipped_if_enabled(
        hdr_ui,
        fstate.meta,
        fstate.state.record_inspect_meta,
        &resp,
        title_raw,
        FrameInspectEntryInput {
            widget_id: &wid,
            role: "button",
            label: &col_title,
            command_id: Some("table.setTitles"),
            value: Some(serde_json::Value::String(col_title.clone())),
            enabled: col_editable,
            disabled_reason: if blocked {
                Some("modal dialog is active")
            } else if ds.frozen {
                Some("Data sheet is frozen (read-only).")
            } else {
                None
            },
            z_layer: ZLayer::Workspace,
            ellipsized: ellip,
            full_label: ellip.then_some(col_title.as_str()),
        },
    );
    if let (Some(cr), Some(prof)) = (cue_r, profile) {
        let cwid = format!("grid.col_profile_cue.{col}");
        let cue_title = if col_title.trim().is_empty() { default_column_label(col) } else { col_title.clone() };
        paint_header_profile_cue(
            hdr_ui,
            tokens,
            &HeaderProfileCueSpec {
                cue_rect: cr,
                locale: mctx.locale,
                wid: &cwid,
                col_title: &cue_title,
                profile: prof,
                record_meta: fstate.state.record_inspect_meta,
            },
            fstate.meta,
        );
    }
    if !drag_outcome.suppress_click_this_frame && resp.clicked() {
        if col_editable {
            begin_inline_edit(hdr_ui, mctx, fstate, GridInlineEditTarget::ColumnTitle { col }, col_title);
        } else if !drag_outcome.press_selected_data && !blocked && geom.row_count > 0 {
            fstate.aux.clear_x_selection();
            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: curvebook_tools::GridCellCoord::new(0, col, 0) });
            fstate.intents.push(UiIntent::ExtendGridSelection {
                sheet_id: Some(ds.id.clone()),
                coord: curvebook_tools::GridCellCoord::new(last_row, col, span_subs.saturating_sub(1)),
            });
            set_grid_focus_active(hdr_ui, true);
            hdr_ui.ctx().request_repaint();
        }
    } else if !blocked && resp.secondary_clicked() {
        let pos = resp.interact_pointer_pos().unwrap_or_else(|| resp.rect.center());
        let label = if col_title.trim().is_empty() { default_column_label(col) } else { col_title };
        open_col_header_context_menu(fstate, pos, ColHeaderSortTarget::Column { col, subcol: None }, label);
        hdr_ui.ctx().request_repaint();
    }
}

fn render_subcolumn_tier2_cells(
    hdr_ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    slot: ColSubcolumnTier2Slot,
    view: &MultiColHeaderView<'_>,
) {
    let ColSubcolumnTier2Slot { col, span_subs, cx0, mv_operand_tinted } = slot;
    let sel = view.sel;
    let drag_outcome = view.drag_outcome;
    let app = mctx.app;
    let ds = mctx.ds;
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let hdr_rect = geom.col_header_rect;
    let y2 = hdr_rect.min.y + geom.h_tier1;
    let y3 = hdr_rect.max.y;
    let is_nested = matches!(ds.archetype, TableArchetype::Nested(_));
    let is_column = matches!(ds.archetype, TableArchetype::Column(_));
    let last_row = geom.row_count.saturating_sub(1);
    for subcol in 0..span_subs {
        #[allow(clippy::cast_precision_loss)]
        let sx0 = cx0 + (subcol as f32) * geom.subcol_w;
        let sx1 = sx0 + geom.subcol_w;
        let t2_raw = Rect::from_min_max(pos2(sx0, y2), pos2(sx1, y3));
        let t2_r = t2_raw.intersect(hdr_rect);
        if t2_r.width() <= 2.0 {
            continue;
        }
        let editing_sub = fstate.state.inline_edit.as_ref().is_some_and(|e| e.target == GridInlineEditTarget::SubcolumnTitle { col, subcol });
        if editing_sub {
            continue;
        }
        let sub_lbl = data_subcolumn_header_label(ds, col, subcol, &app.locale);
        let swid = if is_nested || is_column { format!("grid.subcol_title.{col}.{subcol}") } else { format!("grid.subcol_hdr.{col}.{subcol}") };
        let sub_editable = is_nested && !blocked && !ds.frozen;
        let sense = if blocked { Sense::hover() } else { Sense::click_and_drag() };
        let tier2_parent = mctx.a11y.header_row1_id.unwrap_or(mctx.a11y.header_row0_id);
        let sresp = hdr_ui
            .scope_builder(UiBuilder::new().id_salt(("grid_subcol_hdr", col, subcol)).max_rect(t2_r).accessibility_parent(tier2_parent), |sub_ui| {
                sub_ui.interact(t2_r, sub_ui.make_persistent_id(&swid), sense)
            })
            .inner;
        let flat_data_col = geom.coord_to_flat_all(false, col, subcol).saturating_sub(geom.x_subcols);
        let subcol_selected =
            fstate.aux.selected_x_cell.is_none() && (sel.contains_full_flat_col(geom, flat_data_col) || sel.contains_flat_col(geom, flat_data_col));
        if mv_operand_tinted {
            hdr_ui.painter().rect_filled(t2_r, 0.0, tokens.accent.linear_multiply(0.14));
        } else if subcol_selected {
            let fill = if mctx.pane_focused { tokens.active_bg } else { tokens.header_bg };
            hdr_ui.painter().rect_filled(t2_r, 0.0, fill);
        } else if is_nested && sresp.hovered() && sub_editable {
            hdr_ui.painter().rect_filled(t2_r, 0.0, tokens.hover_bg);
        } else if is_nested {
            hdr_ui.painter().rect_filled(t2_r, 0.0, nested_tier2_bg(tokens));
        }
        let fg = if (mv_operand_tinted || subcol_selected) && mctx.pane_focused {
            tokens.text_strong
        } else if is_nested {
            tokens.text_primary
        } else {
            tokens.text_muted
        };
        let (sub_elided, _) = render_ellipsized_text(
            hdr_ui,
            t2_r.shrink2(vec2(3.0, 1.0)),
            &sub_lbl,
            CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_small_pt), fg, Align::Center),
        );
        if sub_elided {
            fstate.state.ellipsized_headers += 1;
        }
        if sresp.hovered() {
            show_subcolumn_header_tooltip(&sresp, ds, col, &sub_lbl, sub_elided, tokens, mctx.locale);
        }
        let acc_s = if is_nested { format!("{}: {sub_lbl}", crate::i18n::tr(mctx.locale, "grid.nested.bio_unit")) } else { sub_lbl.clone() };
        let role = if is_nested { egui::Role::Button } else { egui::Role::ColumnHeader };
        let role_str = if is_nested { "button" } else { "columnheader" };
        sresp.widget_info(move || WidgetInfo::labeled(role, !is_nested || sub_editable, acc_s.clone()));
        hdr_ui.ctx().accesskit_node_builder(sresp.id, |node| {
            node.set_row_index(1);
            node.set_column_index(mctx.a11y.data_col_offset + geom.x_subcols + flat_data_col);
            if is_nested {
                let group_title = data_column_title(&ds.archetype, col);
                node.set_description(nested_bio_unit_tooltip(&sub_lbl, &group_title, mctx.locale));
            }
        });
        record_meta_with_unclipped_if_enabled(
            hdr_ui,
            fstate.meta,
            fstate.state.record_inspect_meta,
            &sresp,
            t2_raw,
            FrameInspectEntryInput {
                widget_id: &swid,
                role: role_str,
                label: &sub_lbl,
                command_id: is_nested.then_some("table.setSubcolumnTitles"),
                value: is_nested.then(|| serde_json::Value::String(sub_lbl.clone())),
                enabled: !is_nested || sub_editable,
                disabled_reason: if is_nested && blocked {
                    Some("modal dialog is active")
                } else if is_nested && ds.frozen {
                    Some("Data sheet is frozen (read-only).")
                } else {
                    None
                },
                z_layer: ZLayer::Workspace,
                ellipsized: sub_elided,
                full_label: sub_elided.then_some(sub_lbl.as_str()),
            },
        );
        if !drag_outcome.suppress_click_this_frame && sresp.clicked() {
            if sub_editable {
                begin_inline_edit(hdr_ui, mctx, fstate, GridInlineEditTarget::SubcolumnTitle { col, subcol }, sub_lbl);
            } else if !drag_outcome.press_selected_data && !blocked && geom.row_count > 0 {
                fstate.aux.clear_x_selection();
                fstate
                    .intents
                    .push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: curvebook_tools::GridCellCoord::new(0, col, subcol) });
                fstate.intents.push(UiIntent::ExtendGridSelection {
                    sheet_id: Some(ds.id.clone()),
                    coord: curvebook_tools::GridCellCoord::new(last_row, col, subcol),
                });
                set_grid_focus_active(hdr_ui, true);
                hdr_ui.ctx().request_repaint();
            }
        } else if !blocked && sresp.secondary_clicked() {
            let pos = sresp.interact_pointer_pos().unwrap_or_else(|| sresp.rect.center());
            let col_title = data_column_title(&ds.archetype, col);
            let label = if col_title.trim().is_empty() { sub_lbl } else { format!("{col_title} ({sub_lbl})") };
            open_col_header_context_menu(fstate, pos, ColHeaderSortTarget::Column { col, subcol: Some(subcol) }, label);
            hdr_ui.ctx().request_repaint();
        }
        if subcol + 1 < span_subs {
            hdr_ui.painter().line_segment([pos2(sx1, y2), pos2(sx1, y3)], Stroke::new(1.0, tokens.divider));
        }
    }
}

fn show_subcolumn_header_tooltip(
    sresp: &egui::Response,
    ds: &DataSheet,
    col: usize,
    sub_lbl: &str,
    sub_elided: bool,
    tokens: &super::super::Tokens,
    locale: &str,
) {
    if let TableArchetype::Column(col_t) = &ds.archetype {
        let hint_tag = column_design_hint_tag(col_t);
        let _ = crate::egui_shell::ui_kit::show_tooltip(sresp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(sub_lbl).with_summary(hint_tag));
    } else if matches!(ds.archetype, TableArchetype::Nested(_)) {
        let group_title = data_column_title(&ds.archetype, col);
        let unit_tip = nested_bio_unit_tooltip(sub_lbl, &group_title, locale);
        let _ = crate::egui_shell::ui_kit::show_tooltip(sresp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(sub_lbl).with_summary(&unit_tip));
    } else if sub_elided {
        let _ = crate::egui_shell::ui_kit::show_tooltip(sresp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(sub_lbl));
    }
}

fn x_column_title(arch: &TableArchetype, subcol: usize, locale: &str) -> String {
    match arch {
        TableArchetype::Xy(xy) => {
            if subcol >= 1 {
                match &xy.x_mode {
                    XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.subcolumn_count() > 1 => {
                        let role = column_subcolumn_role_label(*subcolumn_mode, subcol, locale);
                        format!("X ({role})")
                    }
                    _ => String::from("X Error"),
                }
            } else {
                xy.x_title.clone()
            }
        }
        TableArchetype::Survival(s) => s.time_title.clone(),
        _ => String::from("X"),
    }
}

fn x_subcolumn_label(arch: &TableArchetype, subcol: usize, locale: &str) -> String {
    match arch {
        TableArchetype::Xy(xy) => match &xy.x_mode {
            XColumnMode::Numbers { subcolumn_mode } => {
                if subcolumn_mode.subcolumn_count() > 1 && subcol > 0 {
                    column_subcolumn_role_label(*subcolumn_mode, subcol, locale)
                } else {
                    String::from("X")
                }
            }
            XColumnMode::DateOrElapsedTime { unit_label } => {
                if unit_label.trim().is_empty() {
                    String::from("Time")
                } else {
                    format!("Time ({unit_label})")
                }
            }
            XColumnMode::GeneratedSequence { .. } => String::from("Seq"),
        },
        TableArchetype::Survival(_) => String::from("Time"),
        _ => String::from("X"),
    }
}

fn data_column_title(arch: &TableArchetype, col: usize) -> String {
    let raw = arch.column_title(col).unwrap_or("");
    if matches!(arch, TableArchetype::Column(_)) && raw.is_empty() { default_column_label(col) } else { raw.to_owned() }
}

fn data_subcolumn_header_label(ds: &DataSheet, col: usize, subcol: usize, locale: &str) -> String {
    match &ds.archetype {
        TableArchetype::Xy(t) => column_subcolumn_role_label(t.y_subcolumn_mode, subcol, locale),
        TableArchetype::Grouped(t) => column_subcolumn_role_label(t.subcolumn_mode, subcol, locale),
        TableArchetype::Column(t) => column_subcolumn_role_label(t.subcolumn_mode, subcol, locale),
        TableArchetype::Contingency(_) => String::from("Count"),
        TableArchetype::Survival(s) => format!("Event({}) / Cens({})", s.event_code, s.censored_code),
        TableArchetype::PartsOfWhole(_) => String::from("Value"),
        TableArchetype::MultipleVariables(_) => String::from("Var"),
        TableArchetype::Nested(t) => t
            .groups
            .get(col)
            .and_then(|g| g.subcolumn_titles.get(subcol))
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Unit {}", subcol + 1)),
    }
}

pub(super) fn row_title_at(arch: &TableArchetype, row: usize) -> String {
    arch.row_title(row).unwrap_or_default().to_owned()
}
