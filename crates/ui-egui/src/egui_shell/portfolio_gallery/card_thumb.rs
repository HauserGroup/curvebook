//! Portfolio Gallery card layout, label/checkbox rendering, and live thumbnail painting.

use super::{
    BTreeSet, Color32, CornerRadius, EguiShellViewState, FontId, FrameInspectEntryInput, FrameInspectMeta, GalleryContextMenuState, Id,
    PendingUiIntents, PortfolioCard, Pos2, ProjectDocument, Rect, SafeClamp, Sense, SheetFolderKind, SheetId, Stroke, StrokeKind, TableArchetype,
    Tokens, UiApp, UiIntent, Vec2, ZLayer, inspect_input, is_rect_clipped_out, json, open_gallery_sheet, pos2, rgba8_to_color32,
    toggle_gallery_selection_set, tr_or_fallback,
};

pub(super) struct GalleryCardSpec<'a> {
    pub(super) card: &'a PortfolioCard,
    pub(super) visible_ids: &'a [SheetId],
    pub(super) selected_ids_snapshot: &'a BTreeSet<SheetId>,
    pub(super) views: &'a mut EguiShellViewState,
    pub(super) size: Vec2,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
}

#[derive(Clone, Copy)]
struct GalleryCardDrawCtx<'a> {
    locale: &'a str,
    card: &'a PortfolioCard,
    selected: bool,
    card_rect: Rect,
    tokens: &'a Tokens,
    enabled: bool,
}

fn paint_ellipsized_card_line(painter: &egui::Painter, clip: Rect, pos: Pos2, max_width: f32, text: String, font_size: f32, color: Color32) {
    let mut job = egui::text::LayoutJob::single_section(text, egui::text::TextFormat::simple(FontId::proportional(font_size), color));
    job.wrap = egui::text::TextWrapping { max_width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    painter.with_clip_rect(clip).galley(pos, galley, color);
}

fn render_gallery_card_label_area(
    ui: &mut egui::Ui,
    draw: GalleryCardDrawCtx<'_>,
    views: &mut EguiShellViewState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let GalleryCardDrawCtx { locale, card, card_rect, tokens, enabled, .. } = draw;
    if !enabled {
        views.center_stage.gallery_renaming = None;
    }
    let renaming_this = enabled && views.center_stage.gallery_renaming.as_ref().is_some_and(|r| r.sheet_id == card.sheet_id);
    let text_clip = card_rect.shrink(4.0).intersect(ui.clip_rect());
    if renaming_this && let Some(ref mut ren) = views.center_stage.gallery_renaming {
        let edit_rect =
            Rect::from_min_max(pos2(card_rect.left() + 6.0, card_rect.bottom() - 34.0), pos2(card_rect.right() - 6.0, card_rect.bottom() - 14.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
        let edit_resp = crate::egui_shell::ui_kit::input_border_scope(&mut child, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut ren.draft).id(Id::unique(("gallery.rename_input", card.sheet_id.as_str()))))
        });
        let just_focused = ren.request_focus;
        if just_focused {
            edit_resp.request_focus();
            if let Some(mut te_state) = egui::TextEdit::load_state(child.ctx(), edit_resp.id) {
                let end = egui::text::CCursor::new(ren.draft.chars().count());
                te_state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                te_state.store(child.ctx(), edit_resp.id);
            }
            if !child.ctx().will_discard() {
                ren.request_focus = false;
            }
        }
        meta.record_response(
            &child,
            &edit_resp,
            inspect_input("gallery.card.rename_input", "textbox", &ren.draft, Some("sheet.rename"), None, true, ZLayer::Workspace),
        );
        let cancel = child.input(|i| i.key_pressed(egui::Key::Escape));
        let enter = child.input(|i| i.key_pressed(egui::Key::Enter));
        if cancel {
            views.center_stage.gallery_renaming = None;
        } else if !just_focused && (enter || edit_resp.lost_focus()) {
            let trimmed = ren.draft.trim().to_owned();
            if !trimmed.is_empty() && trimmed != card.title {
                intents.push_engine("sheet.rename", json!({ "sheet_id": card.sheet_id.as_str(), "title": trimmed }));
            }
            views.center_stage.gallery_renaming = None;
        }
        return;
    }
    if !text_clip.is_positive() || text_clip.width() < 20.0 {
        return;
    }

    let title_pos = pos2(card_rect.left() + 8.0, card_rect.bottom() - 31.0);
    let active_pill_w = if card.active { 38.0 } else { 0.0 };
    let max_title_w = (text_clip.right() - title_pos.x - 4.0 - active_pill_w).min(card_rect.width() - 16.0).max(16.0);
    paint_ellipsized_card_line(ui.painter(), text_clip, title_pos, max_title_w, card.title.clone(), 11.5, tokens.text_primary);

    if card.active {
        let active_lbl = tr_or_fallback(locale, "gallery.badge.active", "Active");
        let pill_rect = Rect::from_min_max(
            pos2((card_rect.right() - 44.0).max(title_pos.x + 12.0), card_rect.bottom() - 31.0),
            pos2(card_rect.right() - 6.0, card_rect.bottom() - 17.0),
        );
        ui.painter().rect(
            pill_rect,
            CornerRadius::same(3),
            tokens.surface_recessed,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            pill_rect.center(),
            egui::Align2::CENTER_CENTER,
            active_lbl,
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_strong,
        );
    }

    let sub_pos = pos2(card_rect.left() + 8.0, card_rect.bottom() - 15.0);
    let sub_max_w = (text_clip.right() - sub_pos.x - 4.0).min(card_rect.width() - 16.0).max(16.0);
    paint_ellipsized_card_line(
        ui.painter(),
        text_clip,
        sub_pos,
        sub_max_w,
        format!("{} · {}", card.badge_label, card.subtitle),
        tokens.metrics.font_ui_small_pt,
        tokens.text_muted,
    );
}

fn render_gallery_card_checkbox(
    ui: &mut egui::Ui,
    draw: GalleryCardDrawCtx<'_>,
    chk_rect: Rect,
    card_hovered: bool,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) -> Option<egui::Response> {
    let GalleryCardDrawCtx { locale, card, selected, tokens, .. } = draw;
    if is_rect_clipped_out(chk_rect, ui.clip_rect()) {
        return None;
    }
    let r = ui.interact(
        chk_rect,
        ui.make_persistent_id(("gallery_card_chk", card.sheet_id.as_str())),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if selected || card_hovered || r.hovered() {
        let box_rect = Rect::from_center_size(chk_rect.center(), Vec2::splat(16.0));
        let box_fill = if selected { tokens.accent_strong } else { tokens.panel_bg };
        let box_stroke = if selected { tokens.accent } else { tokens.border };
        ui.painter().rect(box_rect, CornerRadius::same(3), box_fill, Stroke::new(1.2, box_stroke), StrokeKind::Inside);
        if selected {
            let p1 = pos2(box_rect.left() + 3.5, box_rect.center().y);
            let p2 = pos2(box_rect.left() + 6.8, box_rect.bottom() - 4.0);
            let p3 = pos2(box_rect.right() - 3.5, box_rect.top() + 4.0);
            ui.painter().line_segment([p1, p2], Stroke::new(1.8, tokens.on_accent));
            ui.painter().line_segment([p2, p3], Stroke::new(1.8, tokens.on_accent));
        }
    }
    let chk_wid = format!("gallery.card.select.{}", card.sheet_id.as_str());
    let chk_lbl = format!("{}: {}", tr_or_fallback(locale, "gallery.select_card", "Select"), card.title);
    let chk_a11y = chk_lbl.clone();
    let chk_selected = selected;
    r.widget_info(move || egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, chk_selected, chk_a11y.clone()));
    meta.record_response(
        ui,
        &r,
        FrameInspectEntryInput {
            widget_id: &chk_wid,
            role: "checkbox",
            label: &chk_lbl,
            command_id: None,
            value: Some(json!(selected)),
            enabled,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    Some(r)
}

pub(super) fn render_gallery_card(
    ui: &mut egui::Ui,
    app: &UiApp,
    doc: &ProjectDocument,
    spec: GalleryCardSpec<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let GalleryCardSpec { card, visible_ids, selected_ids_snapshot, views, size, tokens, enabled } = spec;
    let locale = app.locale.as_str();
    let (card_rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let selected = selected_ids_snapshot.contains(&card.sheet_id);
    let is_focused = views.center_stage.gallery_focused_id.as_ref() == Some(&card.sheet_id);

    let bg = if selected {
        tokens.selection_unemphasized_bg
    } else if card.active {
        tokens.active_bg
    } else if resp.hovered() {
        tokens.hover_bg
    } else {
        tokens.panel_bg
    };
    let (border_w, border_col) = if selected {
        (2.0, tokens.accent)
    } else if card.active {
        (1.5, tokens.text_strong)
    } else {
        (1.0, tokens.border)
    };
    ui.painter().rect(card_rect, CornerRadius::same(4), bg, Stroke::new(border_w, border_col), StrokeKind::Inside);
    if is_focused {
        ui.painter().rect_stroke(card_rect.expand(1.5), CornerRadius::same(5), Stroke::new(1.5, tokens.focus_ring), StrokeKind::Outside);
    }

    let synchronous_raster = views.canvas_view.synchronous_raster;
    let thumb_inset = if matches!(card.folder, SheetFolderKind::Graphs | SheetFolderKind::Layouts) { 2.0 } else { tokens.metrics.space_sm };
    let thumb_rect = Rect::from_min_max(
        pos2(
            card_rect.left() + thumb_inset,
            card_rect.top() + if matches!(card.folder, SheetFolderKind::Graphs | SheetFolderKind::Layouts) { 2.0 } else { tokens.metrics.space_xs },
        ),
        pos2(card_rect.right() - thumb_inset, card_rect.bottom() - 34.0),
    );
    paint_gallery_thumbnail(ui, app, doc, card, thumb_rect, tokens, synchronous_raster);
    let draw = GalleryCardDrawCtx { locale, card, selected, card_rect, tokens, enabled };
    render_gallery_card_label_area(ui, draw, views, meta, intents);

    let wid = format!("gallery.card.{}", card.sheet_id.as_str());
    let card_a11y = format!("{} ({})", card.title, card.badge_label);
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, card_a11y.clone()));
    meta.record_response(
        ui,
        &resp,
        inspect_input(
            &wid,
            "button",
            &card.title,
            Some("sheet.select"),
            Some(json!({ "sheet_id": card.sheet_id.as_str() })),
            enabled,
            ZLayer::Workspace,
        ),
    );

    // Paint and interact with corner selection checkbox LAST in the bottom-right label footer so
    // it never obscures table/graph thumbnails or top-right status badges while keeping a full
    // `min_hit_target_pt` target for batch selection.
    let chk_size = tokens.metrics.min_hit_target_pt;
    let chk_rect = Rect::from_min_size(Pos2::new(card_rect.right() - chk_size - 4.0, card_rect.bottom() - chk_size - 5.0), Vec2::splat(chk_size))
        .intersect(card_rect);
    let chk_resp = render_gallery_card_checkbox(ui, draw, chk_rect, resp.hovered(), enabled, meta);

    if (resp.secondary_clicked() || chk_resp.as_ref().is_some_and(egui::Response::secondary_clicked)) && enabled {
        let anchor_pos = ui.ctx().pointer_latest_pos().unwrap_or_else(|| card_rect.center());
        views.center_stage.gallery_context_menu =
            Some(GalleryContextMenuState { sheet_id: card.sheet_id.clone(), anchor_pos, folder: card.folder, is_frozen: card.is_frozen });
    } else if chk_resp.as_ref().is_some_and(egui::Response::clicked) && enabled {
        views.center_stage.gallery_anchor_id = Some(card.sheet_id.clone());
        views.center_stage.gallery_focused_id = Some(card.sheet_id.clone());
        toggle_gallery_selection_set(selected_ids_snapshot, &card.sheet_id, intents);
    } else if resp.clicked() && enabled {
        let pointer_in_chk = ui.ctx().pointer_latest_pos().is_some_and(|p| chk_rect.contains(p));
        if pointer_in_chk {
            return;
        }
        let modifiers = ui.input(|i| {
            i.events
                .iter()
                .rev()
                .find_map(|ev| match ev {
                    egui::Event::PointerButton { pressed: false, modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or(i.modifiers)
        });
        if modifiers.command || modifiers.ctrl {
            views.center_stage.gallery_anchor_id = Some(card.sheet_id.clone());
            toggle_gallery_selection_set(selected_ids_snapshot, &card.sheet_id, intents);
        } else if modifiers.shift {
            let anchor_pos = views
                .center_stage
                .gallery_anchor_id
                .as_ref()
                .and_then(|aid| visible_ids.iter().position(|id| id == aid))
                .or_else(|| visible_ids.iter().position(|id| selected_ids_snapshot.contains(id)))
                .or_else(|| doc.active_sheet_id.as_ref().and_then(|aid| visible_ids.iter().position(|id| id == aid)))
                .unwrap_or(0);
            let click_pos = visible_ids.iter().position(|id| id == &card.sheet_id).unwrap_or(anchor_pos);
            let (lo, hi) = if anchor_pos <= click_pos { (anchor_pos, click_pos) } else { (click_pos, anchor_pos) };
            if views.center_stage.gallery_anchor_id.is_none() {
                views.center_stage.gallery_anchor_id = visible_ids.get(anchor_pos).cloned();
            }
            intents.push(UiIntent::SetGallerySelection { sheet_ids: visible_ids[lo..=hi].to_vec() });
        } else {
            open_gallery_sheet(&card.sheet_id, views, intents);
        }
    }
}

fn data_sheet_preview_headers(arch: &TableArchetype) -> Vec<String> {
    match arch {
        TableArchetype::Xy(t) => {
            let mut cols = vec![if t.x_title.trim().is_empty() { String::from("X") } else { t.x_title.clone() }];
            for d in t.data_sets.iter().take(2) {
                cols.push(d.title.clone());
            }
            cols
        }
        TableArchetype::Survival(t) => {
            let mut cols = vec![String::from("Time")];
            for c in t.cohorts.iter().take(2) {
                cols.push(c.title.clone());
            }
            cols
        }
        TableArchetype::Column(t) => t.data_sets.iter().take(3).map(|d| d.title.clone()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().take(3).map(|d| d.title.clone()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().take(3).map(|d| d.title.clone()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().take(3).map(|d| d.title.clone()).collect(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().take(3).map(|v| v.title.clone()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().take(3).map(|g| g.title.clone()).collect(),
    }
}

fn data_sheet_preview_cell_text(arch: &TableArchetype, row: usize, visual_col: usize, app: &UiApp) -> String {
    let has_leading_x = matches!(arch, TableArchetype::Xy(_) | TableArchetype::Survival(_));
    let cell_opt = if has_leading_x && visual_col == 0 {
        crate::grid_view::effective_x_or_time_cell(arch, row, 0)
    } else {
        let data_col = if has_leading_x { visual_col.saturating_sub(1) } else { visual_col };
        arch.data_cell(curvebook_doc::CellCoord::new(row, data_col, 0)).map(std::borrow::Cow::Borrowed)
    };
    cell_opt.map(|c| crate::grid_view::format_cell_display(&c, &app.locale_preset)).unwrap_or_default()
}

fn paint_gallery_status_cues(painter: &egui::Painter, rect: Rect, card: &PortfolioCard, scene_warn: bool, tokens: &Tokens) {
    let mut right_cursor = rect.right() - 6.0;
    if let Some(tag) = card.color_tag {
        let dot_center = pos2(right_cursor - 4.0, rect.top() + 8.0);
        painter.circle_filled(dot_center, 4.5, rgba8_to_color32(tag));
        painter.circle_stroke(dot_center, 4.5, Stroke::new(0.8, tokens.border));
        right_cursor -= 13.0;
    }

    let badge: Option<(&str, Color32)> = if card.is_frozen {
        Some(("Frozen", tokens.stale))
    } else if card.is_uninitialized {
        Some(("Uninit", tokens.border))
    } else if card.is_warning_or_stale || scene_warn {
        Some(("Warn", tokens.warning))
    } else {
        None
    };

    if let Some((txt, stroke_col)) = badge
        && right_cursor - rect.left() >= 48.0
    {
        let pill_w = (txt.len() as f32) * 5.6 + 8.0;
        let pill = Rect::from_min_max(pos2((right_cursor - pill_w).max(rect.left() + 26.0), rect.top() + 3.0), pos2(right_cursor, rect.top() + 15.0));
        painter.rect(
            pill,
            CornerRadius::same(3),
            tokens.surface_recessed,
            Stroke::new(tokens.metrics.stroke_thin_pt, stroke_col),
            StrokeKind::Inside,
        );
        painter.text(pill.center(), egui::Align2::CENTER_CENTER, txt, FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_strong);
    }
}

fn paint_gallery_thumbnail(
    ui: &egui::Ui,
    app: &UiApp,
    doc: &ProjectDocument,
    card: &PortfolioCard,
    rect: Rect,
    tokens: &Tokens,
    synchronous_raster: bool,
) {
    if !rect.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect);
    let is_visual_sheet = matches!(card.folder, SheetFolderKind::Graphs | SheetFolderKind::Layouts);
    if !is_visual_sheet {
        painter.rect(rect, CornerRadius::same(2), tokens.surface_bg, Stroke::new(0.8, tokens.border), StrokeKind::Inside);
    }
    let mut scene_warn = false;

    match card.folder {
        SheetFolderKind::Graphs | SheetFolderKind::Layouts => {
            if card.is_uninitialized {
                painter.rect_filled(rect, CornerRadius::same(2), tokens.surface_recessed);
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Uninitialized",
                    FontId::proportional(tokens.metrics.font_ui_small_pt),
                    tokens.text_muted,
                );
            } else {
                scene_warn =
                    crate::egui_shell::canvas_view::render_gallery_scene_thumbnail(ui, app, &card.sheet_id, rect, tokens, synchronous_raster);
            }
        }
        SheetFolderKind::Data => {
            if let Some(ds) = doc.data_sheet(&card.sheet_id) {
                let rows = ds.archetype.row_count();
                let cols = ds.archetype.column_count();
                let headers = data_sheet_preview_headers(&ds.archetype);
                let col_n = headers.len().clamp_or_lo(1, 3);
                let header_h = 15.0_f32;
                let footer_h = 15.0_f32;
                let hdr_rect = Rect::from_min_max(rect.min, pos2(rect.right(), (rect.top() + header_h).min(rect.bottom())));
                painter.rect_filled(hdr_rect, CornerRadius::ZERO, tokens.header_bg);
                let col_w = (rect.width() / (col_n as f32)).max(24.0);
                let paint_cell_line = |col_left: f32, y_center: f32, y_top: f32, y_bottom: f32, text: String, color: Color32| {
                    let col_clip = Rect::from_min_max(pos2(col_left, y_top), pos2((col_left + col_w).min(rect.right()), y_bottom)).intersect(rect);
                    let max_w = (col_clip.width() - 6.0).max(4.0);
                    let mut job = egui::text::LayoutJob::single_section(
                        text,
                        egui::text::TextFormat::simple(FontId::proportional(tokens.metrics.font_ui_small_pt), color),
                    );
                    job.wrap = egui::text::TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                    let galley = painter.layout_job(job);
                    let pos = pos2(col_left + 4.0, y_center - galley.size().y * 0.5);
                    painter.with_clip_rect(col_clip).galley(pos, galley, color);
                };
                for (c_idx, hdr) in headers.iter().take(col_n).enumerate() {
                    let col_left = rect.left() + (c_idx as f32) * col_w;
                    paint_cell_line(col_left, hdr_rect.center().y, hdr_rect.top(), hdr_rect.bottom(), hdr.trim().to_owned(), tokens.text_strong);
                }
                let row_h = 13.0_f32;
                let rows_bottom = (rect.bottom() - footer_h).max(hdr_rect.bottom());
                for r_idx in 0..rows.min(4) {
                    let y0 = hdr_rect.bottom() + (r_idx as f32) * row_h;
                    if y0 + row_h > rows_bottom {
                        break;
                    }
                    painter.line_segment([pos2(rect.left() + 2.0, y0), pos2(rect.right() - 2.0, y0)], Stroke::new(0.6, tokens.divider));
                    for c_idx in 0..col_n {
                        let cell_txt = data_sheet_preview_cell_text(&ds.archetype, r_idx, c_idx, app);
                        let col_left = rect.left() + (c_idx as f32) * col_w;
                        paint_cell_line(col_left, y0 + row_h * 0.5, y0, y0 + row_h, cell_txt.trim().to_owned(), tokens.text_primary);
                    }
                }
                let footer_rect = Rect::from_min_max(pos2(rect.left(), rows_bottom), rect.max);
                painter.rect_filled(footer_rect, CornerRadius::ZERO, tokens.surface_bg);
                painter.line_segment([pos2(rect.left() + 2.0, rows_bottom), pos2(rect.right() - 2.0, rows_bottom)], Stroke::new(0.6, tokens.divider));
                paint_ellipsized_card_line(
                    &painter,
                    footer_rect,
                    pos2(rect.left() + 5.0, rows_bottom + 2.0),
                    (rect.width() - 10.0).max(16.0),
                    format!("{rows} × {cols}"),
                    tokens.metrics.font_ui_small_pt,
                    tokens.text_muted,
                );
            }
        }
        SheetFolderKind::Results => {
            if let Some(rs) = doc.result_sheet(&card.sheet_id) {
                let left_pad = 24.0_f32;
                let title_max_w = (rect.width() - left_pad - 8.0).max(20.0);
                paint_ellipsized_card_line(
                    &painter,
                    rect,
                    pos2(rect.left() + left_pad, rect.top() + 6.0),
                    title_max_w,
                    rs.analysis.kind.derive_auto_title(),
                    tokens.metrics.font_ui_small_pt,
                    tokens.text_strong,
                );

                let (status_lbl, status_col) = match &rs.status {
                    curvebook_doc::ResultStatus::Failed { .. } => ("Failed", tokens.link_red),
                    curvebook_doc::ResultStatus::Dirty => ("Pending", tokens.warning),
                    curvebook_doc::ResultStatus::Imported => ("Imported", tokens.accent),
                    curvebook_doc::ResultStatus::ImportedStale => ("Imported (stale)", tokens.warning),
                    curvebook_doc::ResultStatus::FrozenStale => ("Frozen (stale)", tokens.warning),
                    curvebook_doc::ResultStatus::UpToDate => {
                        if rs.checklist.iter().any(|c| c.status == curvebook_doc::ChecklistStatus::Violated) {
                            ("Violated", tokens.link_red)
                        } else if rs.checklist.iter().any(|c| c.status == curvebook_doc::ChecklistStatus::Warn) {
                            ("Warn", tokens.warning)
                        } else {
                            ("Pass", tokens.link_green)
                        }
                    }
                };
                let badge_r = Rect::from_min_max(
                    pos2(rect.left() + 6.0, rect.top() + 24.0),
                    pos2((rect.left() + 72.0).min(rect.right() - 6.0), (rect.top() + 38.0).min(rect.bottom() - 4.0)),
                );
                if badge_r.height() >= 10.0 && badge_r.width() >= 20.0 {
                    painter.rect(badge_r, CornerRadius::same(3), tokens.surface_recessed, Stroke::new(0.8, status_col), StrokeKind::Inside);
                    painter.text(
                        badge_r.center(),
                        egui::Align2::CENTER_CENTER,
                        status_lbl,
                        FontId::proportional(tokens.metrics.font_ui_small_pt),
                        tokens.text_strong,
                    );
                }

                let headline = if let Some(sc) = rs.scalars.first() {
                    format!("{} = {:.4}", sc.key, sc.value)
                } else if let Some(tab) = rs.tabs.first()
                    && let Some(row) = tab.rows.first()
                    && let Some(cell) = row.iter().find(|c| !matches!(c, curvebook_doc::ResultCell::Empty))
                {
                    let val = crate::egui_shell::results_view::format_result_cell_display_text(cell, rs, tab);
                    let lbl = tab.row_labels.first().map(String::as_str).unwrap_or("");
                    if lbl.is_empty() { val } else { format!("{lbl}: {val}") }
                } else {
                    String::from(status_lbl)
                };
                let headline_y = rect.top() + 44.0;
                if headline_y + 12.0 <= rect.bottom() {
                    paint_ellipsized_card_line(
                        &painter,
                        rect,
                        pos2(rect.left() + 6.0, headline_y),
                        (rect.width() - 12.0).max(16.0),
                        headline,
                        tokens.metrics.font_ui_small_pt,
                        tokens.text_primary,
                    );
                }
            }
        }
        SheetFolderKind::Info => {
            if let Some(info) = doc.info_sheet(&card.sheet_id) {
                let mut y = rect.top() + 6.0;
                let line_h = 13.0_f32;
                let max_line_w = (rect.width() - 12.0).max(16.0);
                for (idx, c) in info
                    .constants
                    .iter()
                    .filter(|c| !c.value.display_text().is_empty())
                    .chain(info.constants.iter().filter(|c| c.value.display_text().is_empty()))
                    .take(3)
                    .enumerate()
                {
                    if y + line_h > rect.bottom() - 4.0 {
                        break;
                    }
                    let val_txt = c.value.display_text();
                    let line = if val_txt.is_empty() { format!("{}: —", c.name) } else { format!("{}: {val_txt}", c.name) };
                    let x_left = if idx == 0 { rect.left() + 24.0 } else { rect.left() + 6.0 };
                    let row_max_w = (rect.right() - x_left - 6.0).max(16.0);
                    paint_ellipsized_card_line(
                        &painter,
                        rect,
                        pos2(x_left, y),
                        row_max_w,
                        line,
                        tokens.metrics.font_ui_small_pt,
                        tokens.text_primary,
                    );
                    y += line_h;
                }
                if let Some(note_line) = info.notes_markdown.lines().map(str::trim).find(|l| !l.is_empty())
                    && y + line_h <= rect.bottom() - 2.0
                {
                    paint_ellipsized_card_line(
                        &painter,
                        rect,
                        pos2(rect.left() + 6.0, y),
                        max_line_w,
                        note_line.to_owned(),
                        tokens.metrics.font_ui_small_pt,
                        tokens.text_muted,
                    );
                }
            }
        }
    }

    paint_gallery_status_cues(&painter, rect, card, scene_warn, tokens);
}
