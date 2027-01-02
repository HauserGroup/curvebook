//! Welcome Hub right-hand inspector pane and vector table/plot schematics.

use super::{
    CornerRadius, FontId, FrameInspectMeta, LabelSpec, Pos2, Rect, SAMPLE_FIXTURES, STARTER_TEMPLATES, SafeClamp, Sense, Stroke, StrokeKind, Tokens,
    UiApp, Vec2, WelcomeArchetypeChoice, WelcomeHubEguiState, WelcomeLeftMode, WelcomeSchemaDraft, ZLayer, render_check_toggle_mut,
    render_clipped_text_label, render_pill_button, tr,
};

pub(in crate::egui_shell::welcome_hub) fn render_right_pane(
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
    let _ = super::super::show_welcome_scroll(ui, "welcome_right_pane_scroll", tokens, |ui| {
        let preview_w = (ui.available_width() - 12.0).max(96.0);
        ui.set_max_width(preview_w);
        render_clipped_text_label(
            ui,
            "welcome.section.preview",
            tr(locale, "welcome.section.preview"),
            crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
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
                crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
                tokens.text_strong,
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
            curvebook_engine::EXAMPLE_PROJECTS.get(idx).map_or(state.schema.archetype, |ex| WelcomeArchetypeChoice::from_table_kind(ex.archetype))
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
            .and_then(|id| {
                if state.clone_donor.external {
                    state.clone_donor.donors.iter().find(|d| &d.sheet_id == id).map(|d| d.kind)
                } else {
                    app.document().data_sheet(id).map(|ds| ds.archetype.kind())
                }
            })
            .map_or(state.schema.archetype, WelcomeArchetypeChoice::from_table_kind),
        WelcomeLeftMode::OpenFile | WelcomeLeftMode::ImportData => state.schema.archetype,
    }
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
                    "X (SD)"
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
                let (g, _) = crate::egui_shell::ui_kit::elided_galley(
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

    let c1 = tokens.graph_thumb_primary;
    let c2 = tokens.graph_thumb_secondary;
    match arch {
        WelcomeArchetypeChoice::Xy => {
            // Individual replicate points + smooth trend curve (and optional CI whiskers),
            // matching CurveBook's observations-first XY default (SP2.1 / VP1.1).
            let means = [(0.14_f32, 0.22_f32), (0.38, 0.48), (0.62, 0.72), (0.86, 0.86)];
            let curve_pts: Vec<Pos2> =
                means.iter().map(|&(tx, ty)| Pos2::new(plot.left() + plot.width() * tx, plot.bottom() - plot.height() * ty)).collect();
            for pair in curve_pts.windows(2) {
                painter.line_segment([pair[0], pair[1]], Stroke::new(1.4, c1));
            }
            let show_replicates = schema.y_subcolumn_kind > 0 || schema.x_mode_kind == 1;
            for &(tx, ty) in &means {
                let cx = plot.left() + plot.width() * tx;
                let cy = plot.bottom() - plot.height() * ty;
                if show_replicates {
                    for (dx, dy) in [(-2.6_f32, -4.0_f32), (0.0, 0.5), (2.6, 3.8)] {
                        painter.circle_filled(Pos2::new(cx + dx, cy + dy), 1.9, c1);
                    }
                    painter.vline(cx, (cy - 6.0)..=(cy + 6.0), Stroke::new(0.9, c2));
                } else {
                    painter.circle_filled(Pos2::new(cx, cy), 2.6, c1);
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
                // Individual observations + mean crossbar + 95% CI whisker (SP2.2 / VP1.1 default).
                let groups: &[(f32, f32, &[f32])] =
                    &[(0.22, 0.42, &[0.31, 0.39, 0.46, 0.52]), (0.52, 0.72, &[0.60, 0.69, 0.76, 0.83]), (0.82, 0.56, &[0.45, 0.53, 0.59, 0.67])];
                let half_bar = (plot.width() * 0.08).clamp_or_lo(4.0, 9.0);
                for (i, &(gx, mean_y, pts)) in groups.iter().enumerate() {
                    let cx = plot.left() + plot.width() * gx;
                    let col = if i == 1 { c2 } else { c1 };
                    let ci_half = plot.height() * 0.11;
                    let my = plot.bottom() - plot.height() * mean_y;
                    for (j, &py) in pts.iter().enumerate() {
                        let jitter = ((j as f32) - 1.5) * 2.2;
                        let pt = Pos2::new(cx + jitter, plot.bottom() - plot.height() * py);
                        painter.circle_filled(pt, 2.0, col);
                    }
                    painter.vline(cx, (my - ci_half)..=(my + ci_half), Stroke::new(1.1, tokens.text_strong));
                    painter.hline((cx - half_bar)..=(cx + half_bar), my, Stroke::new(1.8, tokens.text_strong));
                }
            }
        }
        WelcomeArchetypeChoice::Grouped => {
            // Interleaved individual observations + mean crossbar + CI whisker (SP2.2 / VP1.1 default).
            let half_bar = (plot.width() * 0.045).clamp_or_lo(3.0, 6.0);
            for g in 0..3 {
                let gx = plot.left() + plot.width() * (0.19 + g as f32 * 0.30);
                for s in 0..2 {
                    let cx = gx + (s as f32 - 0.5) * (plot.width() * 0.11);
                    let mean_y = (0.36 + ((g + s * 2) as f32 * 0.11)).min(0.82);
                    let my = plot.bottom() - plot.height() * mean_y;
                    let ci_half = plot.height() * 0.09;
                    let col = if s == 0 { c1 } else { c2 };
                    for (j, dy) in [-0.08_f32, -0.02, 0.04, 0.09].iter().enumerate() {
                        let jitter = ((j as f32) - 1.5) * 1.4;
                        let pt = Pos2::new(cx + jitter, plot.bottom() - plot.height() * (mean_y + dy).clamp_or_lo(0.08, 0.94));
                        if s == 0 {
                            painter.circle_filled(pt, 1.8, col);
                        } else {
                            let sq = Rect::from_center_size(pt, Vec2::splat(3.4));
                            painter.rect_filled(sq, CornerRadius::ZERO, col);
                        }
                    }
                    painter.vline(cx, (my - ci_half)..=(my + ci_half), Stroke::new(1.0, tokens.text_strong));
                    painter.hline((cx - half_bar)..=(cx + half_bar), my, Stroke::new(1.5, tokens.text_strong));
                }
            }
        }
        WelcomeArchetypeChoice::Contingency => {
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
