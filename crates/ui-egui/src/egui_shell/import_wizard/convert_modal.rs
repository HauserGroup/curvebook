//! `Convert Table Archetype...` modal body.

use curvebook_doc::{MAX_SUBCOLUMNS, SubcolumnMode, TableKind};
use curvebook_math::SafeClamp;
use egui::{RichText, Stroke, Ui, vec2};

use crate::dialogs_canvas::{SUMMARY_SUBCOLUMN_MODES, subcolumn_mode_label, subcolumn_mode_slug};
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{UiIntent, widgets};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::ImportModalCtx;

fn bordered_choice_pill(ui: &mut Ui, tokens: &crate::egui_shell::Tokens, label: &str, selected: bool, enabled: bool) -> egui::Response {
    let mut text = RichText::new(label);
    if selected {
        text = text.font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens)).color(tokens.text_strong);
    }
    let min_h = tokens.metrics.min_hit_target_pt.max(24.0);
    let role = if selected {
        crate::egui_shell::ui_kit::ButtonRole::Toggle
    } else {
        crate::egui_shell::ui_kit::ButtonRole::Secondary
    };
    let btn = crate::egui_shell::ui_kit::egui_button(ui, text, role, selected)
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
        .min_size(vec2(min_h, min_h));
    let resp = ui.add_enabled(enabled, btn);
    if !selected && enabled {
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            resp.rect,
            egui::CornerRadius::same(tokens.metrics.radius_md),
            egui::Color32::TRANSPARENT,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border),
            egui::StrokeKind::Inside,
        );
    }
    resp
}

pub(super) fn render_convert_archetype_body(ui: &mut Ui, cx: &mut ImportModalCtx<'_>, body_h: f32) {
    let app = cx.app;
    let tokens = cx.tokens;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let ca = &app.canvas_dialogs.convert_archetype;
    egui::ScrollArea::vertical().id_salt("convert_archetype_scroll").max_height(body_h).auto_shrink([false, false]).show(ui, |body| {
        body.label(
            RichText::new(format!("Source Table Format: {}", ca.source_kind.unwrap_or(TableKind::Column).label()))
                .strong()
                .color(tokens.text_primary),
        );
        body.add_space(6.0);
        body.label("Target Table Format:");
        body.horizontal_wrapped(|row| {
            for (kind, slug, lbl) in [
                (TableKind::Xy, "xy", "Coordinate (XY)"),
                (TableKind::Column, "column", "Column"),
                (TableKind::Grouped, "grouped", "Grouped"),
                (TableKind::Contingency, "contingency", "Contingency"),
                (TableKind::Survival, "survival", "Survival"),
                (TableKind::PartsOfWhole, "parts_of_whole", "Parts of Whole"),
                (TableKind::MultipleVariables, "multiple_variables", "Multiple Variables"),
                (TableKind::Nested, "nested", "Nested"),
            ] {
                let active = ca.target_kind == kind;
                let r = bordered_choice_pill(row, tokens, lbl, active, true);
                FormCtx::modal(row, tokens, meta).record_modal(&r, &format!("convert.target.{slug}"), "radio", lbl, Some(active.to_string()), true);
                if r.clicked() {
                    intents.push(UiIntent::SetConvertArchetypeTarget { target_kind: kind });
                }
            }
        });

        body.add_space(6.0);
        if let (Some(src_kind), Some(src_mode)) = (ca.source_kind, ca.source_subcolumn_mode) {
            let subcol_enabled = !ca.frozen && ca.target_kind == src_kind;
            let cur_target = ca.target_subcolumn_mode.unwrap_or(src_mode);
            body.label(RichText::new(tr(tokens.locale, "convert.subcolumns.section")).strong().color(tokens.text_primary));
            if ca.frozen {
                widgets::dim_label(body, tr(tokens.locale, "convert.subcolumns.frozen_note"));
            } else if ca.target_kind != src_kind {
                widgets::dim_label(body, tr(tokens.locale, "convert.subcolumns.apply_format_first"));
            }

            if !src_mode.is_pre_summarized() {
                if src_kind == TableKind::Column {
                    let lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::Single);
                    let r = bordered_choice_pill(body, tokens, lbl, true, false);
                    FormCtx::modal(body, tokens, meta).record_modal(&r, "convert.subcol.single", "radio", lbl, Some(String::from("true")), false);
                    widgets::dim_label(body, tr(tokens.locale, "convert.subcolumns.column_single_only"));
                } else {
                    body.horizontal_wrapped(|row| {
                        if src_kind.allows_subcolumn_mode(SubcolumnMode::Single) {
                            let active = matches!(cur_target, SubcolumnMode::Single);
                            let lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::Single);
                            let r = bordered_choice_pill(row, tokens, lbl, active, subcol_enabled);
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &r,
                                "convert.subcol.single",
                                "radio",
                                lbl,
                                Some(active.to_string()),
                                subcol_enabled,
                            );
                            if r.clicked() && subcol_enabled {
                                intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: SubcolumnMode::Single });
                            }
                        }
                        let default_reps = if src_kind == TableKind::Xy {
                            ca.replicate_count.clamp_or_lo(2, MAX_SUBCOLUMNS)
                        } else {
                            ca.replicate_count.clamp_or_lo(1, MAX_SUBCOLUMNS)
                        };
                        if src_kind.allows_subcolumn_mode(SubcolumnMode::RawReplicates(default_reps)) {
                            let active = matches!(cur_target, SubcolumnMode::RawReplicates(_));
                            let lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::RawReplicates(default_reps));
                            let r = bordered_choice_pill(row, tokens, lbl, active, subcol_enabled);
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &r,
                                "convert.subcol.raw_replicates",
                                "radio",
                                lbl,
                                Some(active.to_string()),
                                subcol_enabled,
                            );
                            if r.clicked() && subcol_enabled {
                                intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: SubcolumnMode::RawReplicates(default_reps) });
                            }
                        }
                    });

                    if let SubcolumnMode::RawReplicates(reps) = cur_target {
                        body.add_space(4.0);
                        body.horizontal(|row| {
                            row.label(tr(tokens.locale, "convert.subcolumns.replicates_label"));
                            let can_dec = subcol_enabled && reps > 1;
                            let dec_r = row.add_enabled(
                                can_dec,
                                crate::egui_shell::ui_kit::egui_button(row, "-", crate::egui_shell::ui_kit::ButtonRole::Secondary, false)
                                    .min_size(vec2(26.0, 22.0)),
                            );
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &dec_r,
                                "convert.subcol.replicates_dec",
                                "button",
                                "-",
                                Some(reps.to_string()),
                                can_dec,
                            );
                            if dec_r.clicked() && can_dec {
                                let next = reps.saturating_sub(1).max(1);
                                let next_mode =
                                    if next == 1 && src_kind == TableKind::Xy { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(next) };
                                intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: next_mode });
                            }

                            row.label(RichText::new(reps.to_string()).strong().color(tokens.text_primary));

                            let can_inc = subcol_enabled && reps < MAX_SUBCOLUMNS;
                            let inc_r = row.add_enabled(
                                can_inc,
                                crate::egui_shell::ui_kit::egui_button(row, "+", crate::egui_shell::ui_kit::ButtonRole::Secondary, false)
                                    .min_size(vec2(26.0, 22.0)),
                            );
                            FormCtx::modal(row, tokens, meta).record_modal(
                                &inc_r,
                                "convert.subcol.replicates_inc",
                                "button",
                                "+",
                                Some(reps.to_string()),
                                can_inc,
                            );
                            if inc_r.clicked() && can_inc {
                                let next = reps.saturating_add(1).min(MAX_SUBCOLUMNS);
                                intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: SubcolumnMode::RawReplicates(next) });
                            }
                        });
                    }
                }
            } else {
                body.horizontal_wrapped(|row| {
                    for &mode in SUMMARY_SUBCOLUMN_MODES {
                        if !src_kind.allows_subcolumn_mode(mode) {
                            continue;
                        }
                        let active = cur_target == mode;
                        let lbl = subcolumn_mode_label(tokens.locale, mode);
                        let wid = format!("convert.subcol.{}", subcolumn_mode_slug(mode));
                        let r = bordered_choice_pill(row, tokens, lbl, active, subcol_enabled);
                        FormCtx::modal(row, tokens, meta).record_modal(&r, &wid, "radio", lbl, Some(active.to_string()), subcol_enabled);
                        if r.clicked() && subcol_enabled {
                            intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: mode });
                        }
                    }
                });
            }
            body.add_space(6.0);
        }

        if FormCtx::modal(body, tokens, meta).modal_checkbox(
            "convert.allow_lossy",
            "Allow lossy reshape if structure drops subcolumns or X values",
            ca.allow_lossy,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("convert.allow_lossy") });
        }

        if FormCtx::modal(body, tokens, meta).modal_checkbox(
            "convert.preview_only",
            "Preview mapping without mutating table",
            ca.preview_only,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("convert.preview_only") });
        }

        if ca.preview_ready {
            body.add_space(6.0);
            egui::Frame::new()
                .fill(tokens.panel_bg)
                .stroke(Stroke::new(1.0, if ca.preview_lossy { tokens.link_red } else { tokens.border }))
                .corner_radius(4.0)
                .inner_margin(vec2(8.0, 6.0))
                .show(body, |box_ui| {
                    box_ui.label(
                        RichText::new(format!(
                            "Preserved cells: {} · Dropped cells: {} · Preserved exclusions: {}",
                            ca.preserved_cells, ca.dropped_cells, ca.preserved_exclusions
                        ))
                        .color(tokens.text_primary),
                    );
                    for w in &ca.preview_warnings {
                        box_ui.label(RichText::new(format!("Warning: {w}")).color(tokens.link_red).size(tokens.metrics.font_ui_small_pt));
                    }
                });
        }
    });
}
