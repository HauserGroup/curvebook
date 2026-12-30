//! `Convert Table Archetype...` modal body.

use curvebook_doc::{MAX_SUBCOLUMNS, SubcolumnMode, TableKind};
use curvebook_math::SafeClamp;
use egui::{RichText, Stroke, Ui, vec2};

use crate::dialogs_canvas::{SUMMARY_SUBCOLUMN_MODES, subcolumn_mode_label, subcolumn_mode_slug};
use crate::egui_shell::form_ctx::{FormCtx, RadioItem};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, UiIntent, widgets};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::{ImportModalCtx, attach_modal_disabled_tooltip};

pub(super) fn render_convert_archetype_body(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>, body_h: f32) {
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
        FormCtx::modal(body, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(tokens.locale, "import.convert.target_format"), tr(tokens.locale, "tooltip.import.convert.target_kind"));
        let target_en = |kind: TableKind| {
            let supported =
                matches!(kind, TableKind::Xy | TableKind::Column | TableKind::Grouped | TableKind::Contingency | TableKind::MultipleVariables)
                    || ca.source_kind == Some(kind);
            if supported {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled("Converting to this table format is not yet supported.")
            }
        };
        let target_items = [
            RadioItem::new("convert.target.xy", "XY", TableKind::Xy).with_enablement(target_en(TableKind::Xy)),
            RadioItem::new("convert.target.column", "Column", TableKind::Column).with_enablement(target_en(TableKind::Column)),
            RadioItem::new("convert.target.grouped", "Grouped", TableKind::Grouped).with_enablement(target_en(TableKind::Grouped)),
            RadioItem::new("convert.target.contingency", "Contingency", TableKind::Contingency).with_enablement(target_en(TableKind::Contingency)),
            RadioItem::new("convert.target.survival", "Survival", TableKind::Survival).with_enablement(target_en(TableKind::Survival)),
            RadioItem::new("convert.target.parts_of_whole", "Parts of Whole", TableKind::PartsOfWhole)
                .with_enablement(target_en(TableKind::PartsOfWhole)),
            RadioItem::new("convert.target.multiple_variables", "Multiple Variables", TableKind::MultipleVariables)
                .with_enablement(target_en(TableKind::MultipleVariables)),
            RadioItem::new("convert.target.nested", "Nested", TableKind::Nested).with_enablement(target_en(TableKind::Nested)),
        ];
        if let Some(kind) = FormCtx::modal(body, tokens, meta).radio_grid(target_items, |k| *k == ca.target_kind) {
            intents.push(UiIntent::SetConvertArchetypeTarget { target_kind: kind });
        }

        body.add_space(6.0);
        if let (Some(src_kind), Some(src_mode)) = (ca.source_kind, ca.source_subcolumn_mode) {
            let subcol_enabled = !ca.frozen && ca.target_kind == src_kind;
            let subcol_disabled_reason = if ca.frozen {
                Some(tr(tokens.locale, "tooltip.import.disabled.convert_frozen"))
            } else if ca.target_kind != src_kind {
                Some(tr(tokens.locale, "tooltip.import.disabled.convert_apply_first"))
            } else {
                None
            };
            let cur_target = ca.target_subcolumn_mode.unwrap_or(src_mode);
            FormCtx::modal(body, tokens, &mut FrameInspectMeta::default())
                .strong_label_with_tooltip(tr(tokens.locale, "convert.subcolumns.section"), tr(tokens.locale, "tooltip.import.convert.subcolumns"));
            if ca.frozen {
                widgets::dim_label(body, tr(tokens.locale, "convert.subcolumns.frozen_note"));
            } else if ca.target_kind != src_kind {
                widgets::dim_label(body, tr(tokens.locale, "convert.subcolumns.apply_format_first"));
            }

            let subcol_en = match subcol_disabled_reason {
                Some(reason) => ControlEnablement::disabled(reason),
                None => ControlEnablement::enabled(),
            };
            if !src_mode.is_pre_summarized() {
                if src_kind == TableKind::Column {
                    let lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::Single);
                    let col_reason = tr(tokens.locale, "tooltip.import.disabled.convert_column_single");
                    let _ = FormCtx::modal(body, tokens, meta).radio_grid(
                        [RadioItem::new("convert.subcol.single", lbl, SubcolumnMode::Single)
                            .with_enablement(ControlEnablement::disabled(col_reason))],
                        |_| true,
                    );
                    widgets::dim_label(body, tr(tokens.locale, "convert.subcolumns.column_single_only"));
                } else {
                    let mut raw_items: Vec<RadioItem<'_, SubcolumnMode>> = Vec::new();
                    if src_kind.allows_subcolumn_mode(SubcolumnMode::Single) {
                        raw_items.push(
                            RadioItem::new(
                                "convert.subcol.single",
                                subcolumn_mode_label(tokens.locale, SubcolumnMode::Single),
                                SubcolumnMode::Single,
                            )
                            .with_enablement(subcol_en.clone()),
                        );
                    }
                    let default_reps = if src_kind == TableKind::Xy {
                        ca.replicate_count.clamp_or_lo(2, MAX_SUBCOLUMNS)
                    } else {
                        ca.replicate_count.clamp_or_lo(1, MAX_SUBCOLUMNS)
                    };
                    if src_kind.allows_subcolumn_mode(SubcolumnMode::RawReplicates(default_reps)) {
                        raw_items.push(
                            RadioItem::new(
                                "convert.subcol.raw_replicates",
                                subcolumn_mode_label(tokens.locale, SubcolumnMode::RawReplicates(default_reps)),
                                SubcolumnMode::RawReplicates(default_reps),
                            )
                            .with_enablement(subcol_en.clone()),
                        );
                    }
                    if let Some(target_mode) = FormCtx::modal(body, tokens, meta).radio_grid(raw_items, |m| {
                        matches!(
                            (m, cur_target),
                            (SubcolumnMode::Single, SubcolumnMode::Single) | (SubcolumnMode::RawReplicates(_), SubcolumnMode::RawReplicates(_))
                        )
                    }) && subcol_enabled
                    {
                        intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode });
                    }

                    if let SubcolumnMode::RawReplicates(reps) = cur_target {
                        body.add_space(tokens.metrics.space_xs);
                        let min_h = tokens.metrics.min_hit_target_pt.max(24.0);
                        body.horizontal(|row| {
                            row.label(tr(tokens.locale, "convert.subcolumns.replicates_label"));
                            let can_dec = subcol_enabled && reps > 1;
                            let dec_reason = (!can_dec)
                                .then(|| subcol_disabled_reason.unwrap_or_else(|| tr(tokens.locale, "tooltip.import.disabled.convert_rep_min")));
                            let dec_r = row.add_enabled(
                                can_dec,
                                crate::egui_shell::ui_kit::egui_button(row, "−", crate::egui_shell::ui_kit::ButtonRole::Secondary, false)
                                    .min_size(vec2(26.0, min_h)),
                            );
                            dec_r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_dec, "Decrease replicates"));
                            if let Some(reason) = dec_reason {
                                attach_modal_disabled_tooltip(&dec_r, tokens, "Decrease replicates", reason);
                            }
                            FormCtx::modal(row, tokens, meta).record_modal_entry(
                                &dec_r,
                                FrameInspectEntryInput {
                                    disabled_reason: dec_reason,
                                    ..FrameInspectEntryInput::modal("convert.subcol.replicates_dec", "button", "−", Some(reps.to_string()), can_dec)
                                },
                            );
                            if dec_r.clicked() && can_dec {
                                let next = reps.saturating_sub(1).max(1);
                                let next_mode =
                                    if next == 1 && src_kind == TableKind::Xy { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(next) };
                                intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: next_mode });
                            }

                            row.label(RichText::new(reps.to_string()).strong().color(tokens.text_primary));

                            let can_inc = subcol_enabled && reps < MAX_SUBCOLUMNS;
                            let inc_reason = (!can_inc)
                                .then(|| subcol_disabled_reason.unwrap_or_else(|| tr(tokens.locale, "tooltip.import.disabled.convert_rep_max")));
                            let inc_r = row.add_enabled(
                                can_inc,
                                crate::egui_shell::ui_kit::egui_button(row, "+", crate::egui_shell::ui_kit::ButtonRole::Secondary, false)
                                    .min_size(vec2(26.0, min_h)),
                            );
                            inc_r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_inc, "Increase replicates"));
                            if let Some(reason) = inc_reason {
                                attach_modal_disabled_tooltip(&inc_r, tokens, "Increase replicates", reason);
                            }
                            FormCtx::modal(row, tokens, meta).record_modal_entry(
                                &inc_r,
                                FrameInspectEntryInput {
                                    disabled_reason: inc_reason,
                                    ..FrameInspectEntryInput::modal("convert.subcol.replicates_inc", "button", "+", Some(reps.to_string()), can_inc)
                                },
                            );
                            if inc_r.clicked() && can_inc {
                                let next = reps.saturating_add(1).min(MAX_SUBCOLUMNS);
                                intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: SubcolumnMode::RawReplicates(next) });
                            }
                        });
                    }
                }
            } else {
                let sum_items: Vec<RadioItem<'_, SubcolumnMode>> = SUMMARY_SUBCOLUMN_MODES
                    .iter()
                    .copied()
                    .filter(|&mode| src_kind.allows_subcolumn_mode(mode))
                    .map(|mode| {
                        RadioItem::new(format!("convert.subcol.{}", subcolumn_mode_slug(mode)), subcolumn_mode_label(tokens.locale, mode), mode)
                            .with_enablement(subcol_en.clone())
                    })
                    .collect();
                if let Some(mode) = FormCtx::modal(body, tokens, meta).radio_grid(sum_items, |&m| m == cur_target)
                    && subcol_enabled
                {
                    intents.push(UiIntent::SetConvertArchetypeSubcolumnMode { target_mode: mode });
                }
            }
            body.add_space(6.0);
        }

        if FormCtx::modal(body, tokens, meta).modal_checkbox_with_tooltip(
            "convert.allow_lossy",
            "Allow lossy reshape if structure drops subcolumns or X values",
            ca.allow_lossy,
            &ControlEnablement::enabled(),
            tr(tokens.locale, "tooltip.import.convert.allow_lossy"),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("convert.allow_lossy") });
        }

        if FormCtx::modal(body, tokens, meta).modal_checkbox_with_tooltip(
            "convert.preview_only",
            "Preview mapping without mutating table",
            ca.preview_only,
            &ControlEnablement::enabled(),
            tr(tokens.locale, "tooltip.import.convert.preview_only"),
        ) {
            intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("convert.preview_only") });
        }

        if ca.preview_ready {
            body.add_space(tokens.metrics.space_md);
            egui::Frame::new()
                .fill(tokens.panel_bg)
                .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, if ca.preview_lossy { tokens.warning } else { tokens.border }))
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(vec2(tokens.metrics.space_md, tokens.metrics.space_xs))
                .show(body, |box_ui| {
                    box_ui.label(
                        RichText::new(format!(
                            "Preserved cells: {} · Dropped cells: {} · Preserved exclusions: {}",
                            ca.preserved_cells, ca.dropped_cells, ca.preserved_exclusions
                        ))
                        .color(tokens.text_primary),
                    );
                    for w in &ca.preview_warnings {
                        box_ui.horizontal(|row| {
                            let icon_sz = tokens.metrics.font_ui_small_pt;
                            let (ir, _) = row.allocate_exact_size(vec2(icon_sz, icon_sz), egui::Sense::hover());
                            crate::egui_shell::icons::paint_icon_at(
                                row.painter(),
                                ir.center(),
                                icon_sz,
                                crate::egui_shell::icons::IconId::WarningTriangle,
                                crate::egui_shell::icons::IconWeight::Regular,
                                tokens.warning,
                            );
                            row.label(RichText::new(format!("Warning: {w}")).color(tokens.warning).size(tokens.metrics.font_ui_small_pt));
                        });
                    }
                });
        }
    });
}
