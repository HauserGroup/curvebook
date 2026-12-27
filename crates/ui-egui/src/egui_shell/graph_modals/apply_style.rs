//! `Apply Style From` modal body (`gui-layout-spec.md` §8.11, `figure-design.md` `F6.1`).

use crate::egui_shell::{DonorPickerTarget, UiIntent};
use curvebook_doc::{FramePreset, GraphSpec, SheetId};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::donor_picker::{DonorSourceAction, DonorSourcePickerSpec, render_donor_source_picker};
use super::helpers::{ButtonEntry, GraphModalCtx, record_button};

fn frame_preset_label(locale: &str, preset: FramePreset) -> &'static str {
    match preset {
        FramePreset::OpenL => tr(locale, "inspector.axes.frame.open_l"),
        FramePreset::OffsetRangeTufte => tr(locale, "inspector.axes.frame.tufte"),
        FramePreset::PlainBoxed => tr(locale, "inspector.axes.frame.boxed"),
        FramePreset::DualYSecondaryRight => tr(locale, "inspector.axes.frame.dual_y"),
        FramePreset::OriginCrossing => tr(locale, "inspector.axes.frame.origin"),
    }
}

fn rgba8_to_color32(c: Rgba8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a) // design-token-exempt: plotted figure palette/paper preview swatch
}

fn render_compact_style_preview(ui: &mut Ui, gctx: &GraphModalCtx<'_>, preview: &GraphSpec) {
    let tokens = gctx.tokens;
    let frame = egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider))
        .corner_radius(tokens.metrics.radius_md)
        .inner_margin(egui::Margin::same(tokens.metrics.space_md as i8));
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            let preview_size = Vec2::new(112.0, 68.0); // design-token-exempt: compact schematic figure preview canvas
            let (rect, _) = ui.allocate_exact_size(preview_size, egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let paper = preview.paper_fill.map_or(tokens.paper_white, rgba8_to_color32);
            painter.rect_filled(rect, tokens.metrics.radius_sm, paper);
            painter.rect_stroke(rect, tokens.metrics.radius_sm, Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider), egui::StrokeKind::Inside);

            let resolved = curvebook_chart::resolve_figure_style(gctx.app.document(), preview);
            let axis_w = (resolved.axis_pt as f32).clamp_or_lo(0.75, 2.5);
            let axis_col = Color32::from_rgb(32, 32, 32); // design-token-exempt: figure ink on white figure paper preview
            let pad_l = 16.0_f32;
            let pad_r = if preview.legend.visible { 30.0_f32 } else { 10.0_f32 };
            let pad_t = 10.0_f32;
            let pad_b = 14.0_f32;
            let plot = Rect::from_min_max(Pos2::new(rect.left() + pad_l, rect.top() + pad_t), Pos2::new(rect.right() - pad_r, rect.bottom() - pad_b));
            let axis_stroke = Stroke::new(axis_w, axis_col);
            painter.line_segment([plot.left_top(), plot.left_bottom()], axis_stroke);
            painter.line_segment([plot.left_bottom(), plot.right_bottom()], axis_stroke);
            if matches!(preview.frame_preset, FramePreset::PlainBoxed) {
                painter.line_segment([plot.left_top(), plot.right_top()], axis_stroke);
                painter.line_segment([plot.right_top(), plot.right_bottom()], axis_stroke);
            } else if matches!(preview.frame_preset, FramePreset::DualYSecondaryRight) {
                painter.line_segment([plot.right_top(), plot.right_bottom()], axis_stroke);
            }

            let eb_w = (resolved.error_bar_pt as f32).clamp_or_lo(0.6, 2.4);
            let eb_cap = (resolved.error_cap_width_pt as f32 * 0.5).clamp_or_lo(1.5, 5.0);
            let marker_r = (resolved.marker_diameter_pt as f32 * 0.45).clamp_or_lo(1.8, 4.5);
            let data_line_w = (resolved.data_line_pt as f32).clamp_or_lo(0.75, 2.5);
            let mut prev_pt: Option<Pos2> = None;
            let sample_fracs: [(f32, f32); 3] = [(0.18, 0.72), (0.50, 0.36), (0.82, 0.24)];
            for (idx, (fx, fy)) in sample_fracs.into_iter().enumerate() {
                let cx = plot.left() + plot.width() * fx;
                let cy = plot.top() + plot.height() * fy;
                let col = rgba8_to_color32(preview.palette.color_at(idx));
                let cur = Pos2::new(cx, cy);
                if let Some(prev) = prev_pt {
                    painter.line_segment([prev, cur], Stroke::new(data_line_w, rgba8_to_color32(preview.palette.color_at(0))));
                }
                prev_pt = Some(cur);
                let eb_stroke = Stroke::new(eb_w, col);
                let half_err = 6.0_f32;
                painter.line_segment([Pos2::new(cx, cy - half_err), Pos2::new(cx, cy + half_err)], eb_stroke);
                painter.line_segment([Pos2::new(cx - eb_cap, cy - half_err), Pos2::new(cx + eb_cap, cy - half_err)], eb_stroke);
                painter.line_segment([Pos2::new(cx - eb_cap, cy + half_err), Pos2::new(cx + eb_cap, cy + half_err)], eb_stroke);
                painter.circle_filled(cur, marker_r, col);
            }

            if preview.legend.visible {
                let leg = Rect::from_min_max(Pos2::new(plot.right() + 4.0, plot.top()), Pos2::new(rect.right() - 4.0, plot.top() + 26.0));
                if preview.legend.bordered {
                    painter.rect_stroke(leg, 1.0, Stroke::new(0.75, axis_col), egui::StrokeKind::Inside);
                }
                for idx in 0..2 {
                    let y = leg.top() + 7.0 + (idx as f32) * 10.0;
                    let col = rgba8_to_color32(preview.palette.color_at(idx));
                    painter.circle_filled(Pos2::new(leg.left() + 5.0, y), 2.2, col);
                    painter.line_segment([Pos2::new(leg.left() + 10.0, y), Pos2::new(leg.right() - 3.0, y)], Stroke::new(1.0, axis_col));
                }
            }

            ui.add_space(tokens.metrics.space_md);
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(tr(gctx.locale, "r13.apply_style.preview")).strong());
                ui.label(
                    egui::RichText::new(format!(
                        "{} · {} · {:.0}×{:.0} pt",
                        preview.palette.label(),
                        frame_preset_label(gctx.locale, preview.frame_preset),
                        preview.canvas_size_pt.width,
                        preview.canvas_size_pt.height
                    ))
                    .small()
                    .color(tokens.text_muted),
                );
                ui.horizontal(|ui| {
                    for idx in 0..5 {
                        let (sw_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover()); // design-token-exempt: palette swatch chip
                        ui.painter().rect_filled(sw_rect, tokens.metrics.radius_sm, rgba8_to_color32(preview.palette.color_at(idx)));
                    }
                });
            });
        });
    });
}

pub(super) fn render_apply_style_body(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>) {
    let asf = &gctx.app.canvas_dialogs.apply_style;
    let locale = gctx.locale;
    ui.label(egui::RichText::new(tr(locale, "r13.apply_style.donor")).strong());
    let picker_action = render_donor_source_picker(
        ui,
        gctx,
        &DonorSourcePickerSpec {
            target: DonorPickerTarget::ApplyStyle,
            id_prefix: "apply_style",
            is_external: asf.donor_source_external,
            loaded_path: asf.donor_path.as_deref(),
            path_draft: &asf.donor_path_draft,
            error: asf.donor_error.as_deref(),
            str_source_current: tr(locale, "apply_style.source_current"),
            str_source_external: tr(locale, "apply_style.source_external"),
            str_recent_label: tr(locale, "apply_style.recent_label"),
            str_recent_placeholder: tr(locale, "apply_style.recent_placeholder"),
            str_no_recent: tr(locale, "apply_style.no_recent"),
            str_file_label: tr(locale, "apply_style.file_label"),
            str_file_hint: tr(locale, "apply_style.file_hint"),
            str_load: tr(locale, "apply_style.load_file"),
            str_browse: tr(locale, "apply_style.browse"),
            str_external_loaded: tr(locale, "apply_style.external_loaded"),
            str_external_pick_prompt: tr(locale, "apply_style.external_pick_prompt"),
        },
    );
    match picker_action {
        DonorSourceAction::None => {}
        DonorSourceAction::SwitchToExternal => {
            let mut next = asf.clone();
            next.donor_source_external = true;
            if next.donor_path.is_none() {
                next.donor_candidates.clear();
                next.external_donor_specs.clear();
                next.donor_graph_id = None;
            }
            gctx.intents.push(UiIntent::UpdateApplyStyleState(Box::new(next)));
        }
        DonorSourceAction::UpdateDraft(draft) => {
            let mut next = asf.clone();
            next.donor_path_draft = draft;
            next.donor_error = None;
            gctx.intents.push(UiIntent::UpdateApplyStyleState(Box::new(next)));
        }
    }

    ui.add_space(gctx.tokens.metrics.space_xs);
    if asf.donor_candidates.is_empty() {
        if !asf.donor_source_external {
            ui.label(egui::RichText::new(tr(locale, "r13.apply_style.no_donor_hint")).color(gctx.tokens.text_muted));
        } else if asf.donor_path.is_some() {
            ui.label(egui::RichText::new(tr(locale, "apply_style.external_no_donors")).color(gctx.tokens.text_muted));
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (idx, (id, title)) in asf.donor_candidates.iter().enumerate() {
                let selected = asf.donor_graph_id.as_ref() == Some(id);
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("apply_style.donor.{idx}"),
                        label: title,
                        command_id: None,
                        selected,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    let mut next = asf.clone();
                    next.donor_graph_id = Some(id.clone());
                    gctx.intents.push(UiIntent::UpdateApplyStyleState(Box::new(next)));
                }
            }
        });
    }

    ui.add_space(gctx.tokens.metrics.space_md);
    ui.label(egui::RichText::new(tr(gctx.locale, "r13.apply_style.targets")).strong());
    if !asf.target_candidates.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            let sel_all_lbl = tr(gctx.locale, "r13.apply_style.select_all");
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: "apply_style.target.select_all",
                    label: sel_all_lbl,
                    command_id: None,
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                let mut next = asf.clone();
                let external = asf.donor_path.is_some();
                let mut all_targets: Vec<SheetId> = asf
                    .target_candidates
                    .iter()
                    .filter(|(id, _)| external || asf.donor_graph_id.as_ref() != Some(id))
                    .map(|(id, _)| id.clone())
                    .collect();
                if all_targets.is_empty() {
                    all_targets = asf.target_candidates.iter().map(|(id, _)| id.clone()).collect();
                }
                next.target_graph_id = all_targets.first().cloned();
                next.target_graph_ids = all_targets;
                gctx.intents.push(UiIntent::UpdateApplyStyleState(Box::new(next)));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (idx, (id, title)) in asf.target_candidates.iter().enumerate() {
                let checked = asf.target_graph_ids.contains(id) || (asf.target_graph_ids.is_empty() && asf.target_graph_id.as_ref() == Some(id));
                if gctx.form(ui).modal_checkbox(&format!("apply_style.target.{idx}"), title, checked, &ControlEnablement::enabled()) {
                    let mut next = asf.clone();
                    if next.target_graph_ids.is_empty()
                        && let Some(cur) = next.target_graph_id.clone()
                    {
                        next.target_graph_ids.push(cur);
                    }
                    if !checked {
                        if !next.target_graph_ids.contains(id) {
                            next.target_graph_ids.push(id.clone());
                        }
                    } else {
                        next.target_graph_ids.retain(|t| t != id);
                    }
                    next.target_graph_id = next.target_graph_ids.first().cloned();
                    gctx.intents.push(UiIntent::UpdateApplyStyleState(Box::new(next)));
                }
            }
        });
    }

    ui.add_space(gctx.tokens.metrics.space_md);
    for (wid, lbl, val) in [
        ("apply_style.clone_palette", tr(gctx.locale, "r13.apply_style.clone_palette"), asf.clone_palette),
        ("apply_style.clone_frame_and_axes", tr(gctx.locale, "r13.apply_style.clone_frame_and_axes"), asf.clone_frame_and_axes),
        ("apply_style.clone_error_bars_and_legend", tr(gctx.locale, "r13.apply_style.clone_error_bars_and_legend"), asf.clone_error_bars_and_legend),
        ("apply_style.clone_marks_and_annotations", tr(gctx.locale, "r13.apply_style.clone_marks_and_annotations"), asf.clone_marks_and_annotations),
    ] {
        if gctx.form(ui).modal_checkbox(wid, lbl, val, &ControlEnablement::enabled()) {
            gctx.intents.push(UiIntent::DialogWidgetClick { widget_id: (wid).into() });
        }
    }

    #[derive(Clone, PartialEq, Eq)]
    struct ApplyStylePreviewCacheKey {
        mutation_seq: u64,
        donor_load_seq: u64,
        donor_path: Option<String>,
        donor_graph_id: Option<SheetId>,
        target_graph_id: Option<SheetId>,
        target_graph_ids: Vec<SheetId>,
        clone_palette: bool,
        clone_frame_and_axes: bool,
        clone_error_bars_and_legend: bool,
        clone_marks_and_annotations: bool,
        reset_target_overrides: bool,
    }
    #[derive(Clone)]
    struct ApplyStylePreviewCache {
        key: ApplyStylePreviewCacheKey,
        preserved_count: usize,
        preview: Option<std::sync::Arc<GraphSpec>>,
    }
    let cache_key = ApplyStylePreviewCacheKey {
        mutation_seq: gctx.app.mutation_seq(),
        donor_load_seq: asf.donor_load_seq,
        donor_path: asf.donor_path.clone(),
        donor_graph_id: asf.donor_graph_id.clone(),
        target_graph_id: asf.target_graph_id.clone(),
        target_graph_ids: asf.target_graph_ids.clone(),
        clone_palette: asf.clone_palette,
        clone_frame_and_axes: asf.clone_frame_and_axes,
        clone_error_bars_and_legend: asf.clone_error_bars_and_legend,
        clone_marks_and_annotations: asf.clone_marks_and_annotations,
        reset_target_overrides: asf.reset_target_overrides,
    };
    let cache_id = egui::Id::unique("apply_style.preview_cache");
    let cached_hit = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Option<ApplyStylePreviewCache>>(cache_id)
            .as_ref()
            .filter(|cached| cached.key == cache_key)
            .map(|cached| (cached.preserved_count, cached.preview.clone()))
    });
    let (preserved, preview_opt) = match cached_hit {
        Some(hit) => hit,
        None => {
            let preserved_count = asf.preview_preserved_override_count(gctx.app.document());
            let preview = asf.preview_applied_spec(gctx.app.document()).map(std::sync::Arc::new);
            ui.ctx().data_mut(|d| {
                d.insert_temp(cache_id, Some(ApplyStylePreviewCache { key: cache_key, preserved_count, preview: preview.clone() }));
            });
            (preserved_count, preview)
        }
    };
    ui.add_space(gctx.tokens.metrics.space_xs);
    let reset_lbl = if preserved > 0 {
        format!("{} ({preserved})", tr(gctx.locale, "r13.apply_style.reset_target_overrides"))
    } else {
        tr(gctx.locale, "r13.apply_style.reset_target_overrides").to_owned()
    };
    let reset_enable = if preserved > 0 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(tr(gctx.locale, "r13.apply_style.no_overrides_to_reset"))
    };
    if gctx.form(ui).modal_checkbox("apply_style.reset_target_overrides", &reset_lbl, asf.reset_target_overrides && preserved > 0, &reset_enable) {
        gctx.intents.push(UiIntent::DialogWidgetClick { widget_id: "apply_style.reset_target_overrides".into() });
    }
    if preserved > 0 && !asf.reset_target_overrides {
        ui.label(
            egui::RichText::new(format!("{} ({preserved})", tr(gctx.locale, "r13.apply_style.preserved_overrides")))
                .small()
                .color(gctx.tokens.text_muted),
        );
    }

    if let Some(preview) = preview_opt {
        ui.add_space(gctx.tokens.metrics.space_md);
        render_compact_style_preview(ui, gctx, &preview);
    }
}
