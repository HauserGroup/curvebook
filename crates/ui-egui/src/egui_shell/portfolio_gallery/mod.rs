//! Portfolio Gallery center-stage browser (`R10.35`): live scene/table thumbnails,
//! selection & range sync, collapsible folder sections (`NavigatorOrder` / `Type` vs flat
//! `NameAsc` / `SeriesOrRows`), batch workflows, card context menu, and keyboard grid nav.

use curvebook_math::SafeClamp;
use std::collections::{BTreeSet, HashSet};

use curvebook_doc::{ProjectDocument, SheetFolderKind, SheetId, TableArchetype};
use egui::{Color32, CornerRadius, FontId, Id, Key, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::center_stage::inspect_input;
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, TickSliderSpec, TickSliderStop, TooltipSpec, action_menu_popup, show_tooltip,
    tick_slider,
};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{
    EguiShellViewState, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, doc_sheet_title, rgba8_to_color32,
};
use crate::i18n::{tr, tr_or_fallback};
use crate::inspect::ZLayer;
use crate::workspace_nav::{GalleryFolderCounts, GallerySortOrder, PortfolioCard};

mod card_thumb;
mod toolbar;

use card_thumb::{GalleryCardSpec, render_gallery_card};
use toolbar::{GalleryBatchToolbarSpec, GalleryPrimaryToolbarSpec, render_gallery_batch_toolbar, render_gallery_primary_toolbar};

pub(super) struct GalleryFrameIo<'a> {
    pub(super) views: &'a mut EguiShellViewState,
    pub(super) meta: &'a mut FrameInspectMeta,
    pub(super) intents: &'a mut PendingUiIntents,
}

pub(super) const GALLERY_DEFAULT_CARD_W_PT: f32 = 210.0;

/// Compute a responsive Portfolio Gallery card width so visible cards fit neatly across `stage_w_pt`.
#[must_use]
pub(super) fn compute_gallery_fit_zoom_pt(stage_w_pt: f32, card_count: usize) -> f32 {
    let inner_w = (stage_w_pt - 32.0).max(160.0);
    let spacing = 10.0_f32;
    let max_cols = ((inner_w + spacing) / (200.0 + spacing)).floor().clamp_or_lo(1.0, 5.0) as usize;
    let target_cols = if card_count == 0 { max_cols.min(3) } else { card_count.min(max_cols).max(1) };
    let fitted = (inner_w - spacing * (target_cols.saturating_sub(1) as f32)) / (target_cols as f32);
    fitted.clamp_or_lo(120.0, 260.0)
}

/// Active right-click context menu anchored to a Portfolio Gallery card (`R10.35` / `R20.16`).
#[derive(Debug, Clone, PartialEq)]
pub struct GalleryContextMenuState {
    pub sheet_id: SheetId,
    pub anchor_pos: Pos2,
    pub folder: SheetFolderKind,
    pub is_frozen: bool,
}

/// Active inline card rename draft inside Portfolio Gallery (`R10.35`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryInlineRenameState {
    pub sheet_id: SheetId,
    pub draft: String,
    pub request_focus: bool,
}

fn gallery_folder_slug(folder: SheetFolderKind) -> &'static str {
    match folder {
        SheetFolderKind::Data => "data",
        SheetFolderKind::Info => "info",
        SheetFolderKind::Results => "results",
        SheetFolderKind::Graphs => "graphs",
        SheetFolderKind::Layouts => "layouts",
    }
}

const fn gallery_folder_section_label_key(folder: SheetFolderKind) -> &'static str {
    match folder {
        SheetFolderKind::Data => "nav.data_tables",
        SheetFolderKind::Info => "nav.info",
        SheetFolderKind::Results => "nav.results",
        SheetFolderKind::Graphs => "nav.graphs",
        SheetFolderKind::Layouts => "nav.layouts",
    }
}

const GALLERY_NAV_SECTION_ORDER: [SheetFolderKind; 5] =
    [SheetFolderKind::Data, SheetFolderKind::Info, SheetFolderKind::Results, SheetFolderKind::Graphs, SheetFolderKind::Layouts];

const GALLERY_TYPE_SECTION_ORDER: [SheetFolderKind; 5] =
    [SheetFolderKind::Graphs, SheetFolderKind::Layouts, SheetFolderKind::Data, SheetFolderKind::Results, SheetFolderKind::Info];

struct GalleryBtnSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    tooltip: &'a str,
    enabled: bool,
    selected: bool,
    command_id: Option<&'a str>,
    disabled_reason: Option<&'a str>,
}

impl<'a> GalleryBtnSpec<'a> {
    const fn new(widget_id: &'a str, label: &'a str, enabled: bool) -> Self {
        Self { widget_id, label, tooltip: label, enabled, selected: false, command_id: None, disabled_reason: None }
    }

    const fn tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = tooltip;
        self
    }

    const fn command(mut self, command_id: &'a str) -> Self {
        self.command_id = Some(command_id);
        self
    }

    const fn disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

const fn gallery_section_order(sort_order: GallerySortOrder) -> [SheetFolderKind; 5] {
    match sort_order {
        GallerySortOrder::Type => GALLERY_TYPE_SECTION_ORDER,
        _ => GALLERY_NAV_SECTION_ORDER,
    }
}

fn is_rect_clipped_out(rect: Rect, clip: Rect) -> bool {
    let vis = rect.intersect(clip);
    vis.height() < 4.0 || vis.width() < 4.0
}

fn toggle_gallery_selection_set(snapshot: &BTreeSet<SheetId>, sheet_id: &SheetId, intents: &mut PendingUiIntents) {
    let mut next = snapshot.clone();
    if !next.remove(sheet_id) {
        next.insert(sheet_id.clone());
    }
    intents.push(UiIntent::SetGallerySelection { sheet_ids: next.into_iter().collect() });
}

fn open_gallery_sheet(sheet_id: &SheetId, views: &mut EguiShellViewState, intents: &mut PendingUiIntents) {
    views.center_stage.gallery_anchor_id = Some(sheet_id.clone());
    intents.push(UiIntent::SetLauncherOpen { open: false });
    intents.push(UiIntent::SetGallerySelection { sheet_ids: vec![sheet_id.clone()] });
    intents.push_engine("sheet.select", json!({ "sheet_id": sheet_id.as_str() }));
    intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
}

fn gallery_action_button(ui: &mut egui::Ui, tokens: &Tokens, spec: GalleryBtnSpec<'_>, meta: &mut FrameInspectMeta) -> egui::Response {
    let min_h = tokens.metrics.min_hit_target_pt;
    let role = if spec.selected { super::ui_kit::ButtonRole::Primary } else { super::ui_kit::ButtonRole::Secondary };
    let btn = super::ui_kit::egui_button(ui, RichText::new(spec.label).small(), role, spec.selected).min_size(Vec2::new(min_h, min_h));
    let mut resp = ui.add_enabled(spec.enabled, btn);
    let tip = if !spec.enabled { spec.disabled_reason.unwrap_or(spec.tooltip) } else { spec.tooltip };
    resp = show_tooltip(&resp, tokens, TooltipSpec::new(tip));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "button",
            label: spec.label,
            command_id: spec.command_id,
            value: spec.selected.then_some(json!(true)),
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then(|| tip.to_owned()).as_deref(),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    resp
}

fn trigger_gallery_delete(
    app: &UiApp,
    targets: &[SheetId],
    force_confirm: bool,
    views: &mut EguiShellViewState,
    intents: &mut PendingUiIntents,
    ctx: &egui::Context,
) {
    if targets.is_empty() {
        return;
    }
    let doc = app.document();
    let locale = app.locale.as_str();
    let Some((_, confirm)) = super::leading_dock::build_delete_confirm_state(doc, targets, app.mutation_seq(), locale) else {
        return;
    };
    if force_confirm || !confirm.dependents.is_empty() || !confirm.affected_surviving.is_empty() {
        views.leading_dock.delete_confirm = Some(confirm);
        ctx.request_repaint();
    } else if confirm.selected_targets.len() == 1 {
        intents.push(UiIntent::RequestDeleteSheet { sheet_id: confirm.sheet_id });
    } else {
        intents.push(UiIntent::RequestDeleteSheets { sheet_ids: confirm.selected_targets });
    }
}

fn handle_gallery_keyboard(
    ui: &egui::Ui,
    doc: &ProjectDocument,
    views: &mut EguiShellViewState,
    visible_ids: &[SheetId],
    cols: usize,
    intents: &mut PendingUiIntents,
) {
    if visible_ids.is_empty()
        || views.center_stage.gallery_context_menu.is_some()
        || views.center_stage.gallery_renaming.is_some()
        || ui.ctx().egui_wants_keyboard_input()
    {
        return;
    }

    let cols = cols.max(1);
    let select_all = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::COMMAND, Key::A)
        || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::CTRL, Key::A);
    if select_all {
        views.center_stage.gallery_anchor_id = visible_ids.first().cloned();
        intents.push(UiIntent::SetGallerySelection { sheet_ids: visible_ids.to_vec() });
        return;
    }

    let delta = ui.input(|i| {
        let arrow_shift = |k: Key| -> Option<bool> {
            i.key_pressed(k).then(|| {
                i.modifiers.shift
                    || i.events.iter().any(|ev| matches!(ev, egui::Event::Key { key, pressed: true, modifiers, .. } if *key == k && modifiers.shift))
            })
        };
        [(Key::ArrowRight, 1isize), (Key::ArrowLeft, -1isize), (Key::ArrowDown, cols as isize), (Key::ArrowUp, -(cols as isize))]
            .into_iter()
            .find_map(|(k, step)| arrow_shift(k).map(|shift| (step, shift)))
    });

    if let Some((step, shift)) = delta {
        let cur_idx = views
            .center_stage
            .gallery_focused_id
            .as_ref()
            .and_then(|id| visible_ids.iter().position(|v| v == id))
            .or_else(|| doc.active_sheet_id.as_ref().and_then(|id| visible_ids.iter().position(|v| v == id)))
            .unwrap_or(0);
        let max_idx = visible_ids.len().saturating_sub(1) as isize;
        let next_idx = (cur_idx as isize + step).clamp_or_lo(0, max_idx) as usize;
        let next_id = visible_ids[next_idx].clone();
        views.center_stage.gallery_focused_id = Some(next_id.clone());
        if shift {
            let anchor_idx = views.center_stage.gallery_anchor_id.as_ref().and_then(|id| visible_ids.iter().position(|v| v == id)).unwrap_or(cur_idx);
            let (lo, hi) = if anchor_idx <= next_idx { (anchor_idx, next_idx) } else { (next_idx, anchor_idx) };
            views.center_stage.gallery_anchor_id = Some(visible_ids[anchor_idx].clone());
            intents.push(UiIntent::SetGallerySelection { sheet_ids: visible_ids[lo..=hi].to_vec() });
        } else {
            views.center_stage.gallery_anchor_id = Some(next_id);
        }
        return;
    }

    let target_id = views
        .center_stage
        .gallery_focused_id
        .clone()
        .filter(|id| visible_ids.contains(id))
        .or_else(|| doc.active_sheet_id.as_ref().filter(|id| visible_ids.contains(id)).cloned())
        .or_else(|| visible_ids.first().cloned());

    if ui.input(|i| i.key_pressed(egui::Key::Space))
        && let Some(id) = target_id
    {
        views.center_stage.gallery_focused_id = Some(id.clone());
        views.center_stage.gallery_anchor_id = Some(id);
        return;
    }

    if ui.input(|i| i.key_pressed(egui::Key::Enter))
        && let Some(id) = target_id
    {
        open_gallery_sheet(&id, views, intents);
    }
}

struct GalleryCardGridSpec<'a> {
    doc: &'a ProjectDocument,
    cards_slice: &'a [&'a PortfolioCard],
    visible_ids: &'a [SheetId],
    selected_ids_snapshot: &'a BTreeSet<SheetId>,
    cols: usize,
    card_size: Vec2,
    spacing: f32,
    inner_w: f32,
    enabled: bool,
}

fn render_gallery_card_grid_chunked(grid_ui: &mut egui::Ui, app: &UiApp, spec: GalleryCardGridSpec<'_>, io: &mut GalleryFrameIo<'_>) {
    let GalleryCardGridSpec { doc, cards_slice, visible_ids, selected_ids_snapshot, cols, card_size, spacing, inner_w, enabled } = spec;
    let GalleryFrameIo { views, meta, intents } = io;
    let clip = grid_ui.clip_rect();
    for row_cards in cards_slice.chunks(cols.max(1)) {
        let pred_row = Rect::from_min_size(grid_ui.cursor().min, Vec2::new(inner_w, card_size.y));
        if is_rect_clipped_out(pred_row, clip) {
            grid_ui.allocate_space(Vec2::new(inner_w, card_size.y));
            continue;
        }
        grid_ui.horizontal(|row_ui| {
            row_ui.spacing_mut().item_spacing.x = spacing;
            for card in row_cards {
                render_gallery_card(
                    row_ui,
                    app,
                    doc,
                    GalleryCardSpec { card, visible_ids, selected_ids_snapshot, views, size: card_size, tokens: &Tokens::get(row_ui.ctx()), enabled },
                    meta,
                    intents,
                );
            }
        });
    }
}

fn render_gallery_context_menu(ctx: &egui::Context, app: &UiApp, doc: &ProjectDocument, tokens: &Tokens, enabled: bool, io: &mut GalleryFrameIo<'_>) {
    let GalleryFrameIo { views, meta, intents } = io;
    if !enabled {
        views.center_stage.gallery_context_menu = None;
        return;
    }
    let Some(menu) = views.center_stage.gallery_context_menu.clone() else {
        return;
    };
    let locale = app.locale.as_str();
    let sid = menu.sheet_id.as_str();
    let title = doc_sheet_title(doc, &menu.sheet_id).unwrap_or(sid).to_owned();
    let is_freezable = matches!(menu.folder, SheetFolderKind::Data | SheetFolderKind::Results);
    let is_renderable = matches!(menu.folder, SheetFolderKind::Graphs | SheetFolderKind::Layouts);
    let is_csv_eligible = matches!(menu.folder, SheetFolderKind::Data | SheetFolderKind::Results);
    let freeze_cmd = if menu.is_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
    let freeze_lbl = tr(locale, if menu.is_frozen { "cmd.sheet.unfreeze" } else { "cmd.sheet.freeze" });
    let frozen_reason = menu.is_frozen.then(|| tr(locale, "nav.frozen_badge"));

    #[derive(Clone, Copy)]
    enum GalCtxAction {
        Rename,
        Duplicate,
        DuplicateFamily,
        ToggleFreeze,
        ExportFigure,
        ExportCsv,
        Print,
        Delete,
    }

    let mut entries = vec![
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.rename", tr(locale, "cmd.sheet.rename"))
                .command_id(Some("sheet.rename"))
                .enabled(!menu.is_frozen)
                .disabled_reason(frozen_reason),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.duplicate", tr(locale, "cmd.sheet.duplicate")).command_id(Some("sheet.duplicate")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.duplicate_family", tr(locale, "cmd.sheet.duplicateFamily"))
                .command_id(Some("sheet.duplicateFamily")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.freeze", freeze_lbl)
                .command_id(Some(freeze_cmd))
                .enabled(is_freezable)
                .disabled_reason((!is_freezable).then(|| tr_or_fallback(locale, "gallery.batch.need_data", "Applies only to Data or Result sheets"))),
        ),
        ActionMenuEntry::Separator,
    ];
    let mut actions =
        vec![Some(GalCtxAction::Rename), Some(GalCtxAction::Duplicate), Some(GalCtxAction::DuplicateFamily), Some(GalCtxAction::ToggleFreeze), None];

    if is_renderable {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.export", tr_or_fallback(locale, "gallery.ctx.export", "Export"))
                .command_id(Some("ui.export.figure.open")),
        ));
        actions.push(Some(GalCtxAction::ExportFigure));
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.print", tr_or_fallback(locale, "gallery.ctx.print", "Print")).command_id(Some("ui.print.open")),
        ));
        actions.push(Some(GalCtxAction::Print));
    } else if is_csv_eligible {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("gallery.ctx.export_csv", tr_or_fallback(locale, "gallery.batch.export_csv", "Export CSV"))
                .command_id(Some("ui.export.tableCsv.open")),
        ));
        actions.push(Some(GalCtxAction::ExportCsv));
    }

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("gallery.ctx.delete", tr(locale, "cmd.sheet.delete"))
            .command_id(Some("sheet.delete"))
            .enabled(!menu.is_frozen)
            .disabled_reason(frozen_reason)
            .text_color((!menu.is_frozen).then_some(tokens.error)),
    ));
    actions.push(Some(GalCtxAction::Delete));

    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec {
            area_id: Id::unique(("gallery.card.context_menu", sid)),
            widget_id: "gallery.card.context_menu",
            label: &title,
            anchor: ActionMenuAnchor::Pointer(menu.anchor_pos),
            z_layer: ZLayer::ContextMenu,
            min_w: 176.0,
            max_w: 280.0,
            max_height: None,
            allow_outside_dismiss: true,
        },
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match action {
            GalCtxAction::Rename => {
                views.center_stage.gallery_renaming =
                    Some(GalleryInlineRenameState { sheet_id: menu.sheet_id.clone(), draft: title, request_focus: true });
            }
            GalCtxAction::Duplicate => intents.push_engine("sheet.duplicate", json!({ "sheet_id": sid })),
            GalCtxAction::DuplicateFamily => intents.push_engine("sheet.duplicateFamily", json!({ "sheet_id": sid })),
            GalCtxAction::ToggleFreeze => intents.push_engine(freeze_cmd, json!({ "sheet_id": sid })),
            GalCtxAction::ExportFigure => {
                intents.push(UiIntent::OpenExportFigure { sheet_id: menu.sheet_id.clone(), target_selected: false });
            }
            GalCtxAction::ExportCsv => {
                if matches!(menu.folder, SheetFolderKind::Results) {
                    intents.push_ui("ui.export.resultsCsv.open", json!({ "sheet_id": sid }));
                } else {
                    intents.push(UiIntent::OpenCsvExportForSheets { sheet_ids: vec![menu.sheet_id.clone()] });
                }
            }
            GalCtxAction::Print => intents.push(UiIntent::OpenPrintForSheets { sheet_ids: vec![menu.sheet_id.clone()] }),
            GalCtxAction::Delete => {
                trigger_gallery_delete(app, &[menu.sheet_id], false, views, intents, ctx);
            }
        }
        views.center_stage.gallery_context_menu = None;
    } else if out.dismissed {
        views.center_stage.gallery_context_menu = None;
    }
}

pub(super) fn render_portfolio_gallery(
    ui: &mut egui::Ui,
    app: &UiApp,
    rect: Rect,
    tokens: &Tokens,
    enabled: bool,
    io: &mut GalleryFrameIo<'_>,
) -> Option<Rect> {
    let doc = app.document();
    let locale = app.locale.as_str();
    ui.painter().rect_filled(rect, CornerRadius::ZERO, tokens.surface_bg);
    io.views.center_stage.gallery_last_stage_w_pt = rect.width();

    if io.views.center_stage.gallery_search == io.views.center_stage.last_synced_gallery_search
        && app.nav.gallery.search_query != io.views.center_stage.gallery_search
    {
        io.views.center_stage.gallery_search = app.nav.gallery.search_query.clone();
        io.views.center_stage.last_synced_gallery_search = app.nav.gallery.search_query.clone();
    }
    let effective_search = io.views.center_stage.gallery_search.clone();
    let selected_ids_snapshot = app.nav.gallery.selected_ids.clone();
    let sort_order = app.nav.gallery.sort_order;
    let cache_key = crate::egui_shell::center_stage::GalleryCardsCacheKey {
        mutation_seq: app.mutation_seq(),
        filter_folder: app.nav.gallery.filter_folder,
        search_query: effective_search.clone(),
        sort_order,
        current_family_only: app.nav.gallery.current_family_only,
        active_sheet_id: doc.active_sheet_id.clone(),
    };
    if !enabled {
        io.views.center_stage.gallery_context_menu = None;
        io.views.center_stage.gallery_renaming = None;
    }
    let cards: std::sync::Arc<Vec<PortfolioCard>> = if let Some((cached_key, cached_cards)) = io.views.center_stage.gallery_cards_cache.as_ref()
        && *cached_key == cache_key
    {
        std::sync::Arc::clone(cached_cards)
    } else {
        let built = std::sync::Arc::new(app.nav.build_gallery_cards_with(doc, &effective_search, sort_order, app.nav.gallery.current_family_only));
        io.views.center_stage.gallery_cards_cache = Some((cache_key, std::sync::Arc::clone(&built)));
        built
    };
    let counts = GalleryFolderCounts::from_document(doc);
    let show_sections = app.nav.gallery.filter_folder.is_none() && sort_order.uses_collapsible_sections();
    let visible_ids: Vec<SheetId> = if show_sections {
        gallery_section_order(sort_order)
            .into_iter()
            .filter(|f| !io.views.center_stage.gallery_collapsed_sections.contains(f))
            .flat_map(|f| cards.iter().filter(move |c| c.folder == f).map(|c| c.sheet_id.clone()))
            .collect()
    } else {
        cards.iter().map(|c| c.sheet_id.clone()).collect()
    };
    let mut selected_seen: HashSet<&SheetId> = HashSet::with_capacity(selected_ids_snapshot.len());
    let mut selected_ordered: Vec<SheetId> = Vec::with_capacity(selected_ids_snapshot.len());
    for card in cards.iter() {
        if selected_ids_snapshot.contains(&card.sheet_id) && selected_seen.insert(&card.sheet_id) {
            selected_ordered.push(card.sheet_id.clone());
        }
    }
    for id in &selected_ids_snapshot {
        if selected_seen.insert(id) {
            selected_ordered.push(id.clone());
        }
    }

    let visible_set: HashSet<&SheetId> = visible_ids.iter().collect();
    let hidden_selected_count = selected_ordered.iter().filter(|id| !visible_set.contains(id)).count();

    let inner_rect = rect.shrink(tokens.metrics.space_sm);
    let mut gal_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect).layout(egui::Layout::top_down(egui::Align::Min)));
    gal_ui.set_clip_rect(rect);
    gal_ui.spacing_mut().item_spacing.y = 3.0;

    render_gallery_primary_toolbar(
        &mut gal_ui,
        app,
        GalleryPrimaryToolbarSpec {
            inner_w: inner_rect.width(),
            tokens,
            enabled,
            visible_ids: &visible_ids,
            selected_count: selected_ids_snapshot.len(),
            hidden_selected_count,
            counts,
        },
        io,
    );
    if selected_ordered.len() >= 2 {
        render_gallery_batch_toolbar(
            &mut gal_ui,
            app,
            GalleryBatchToolbarSpec {
                doc,
                inner_w: inner_rect.width(),
                tokens,
                enabled,
                selected_ordered: &selected_ordered,
                visible_ids: &visible_ids,
                hidden_selected_count,
            },
            io,
        );
    }

    gal_ui.separator();

    if cards.is_empty() {
        gal_ui.label(RichText::new(tr_or_fallback(locale, "w5.gallery.empty", "No matching sheets in this view.")).color(tokens.text_muted));
        render_gallery_context_menu(ui.ctx(), app, doc, tokens, enabled, io);
        return None;
    }

    let est_inner_w = (inner_rect.width() - 16.0).max(140.0);
    let spacing = 8.0_f32;
    let est_desired_w = io.views.center_stage.gallery_zoom_pt.clamp_or_lo(120.0, est_inner_w);
    let est_cols = ((est_inner_w + spacing) / (est_desired_w + spacing)).floor().max(1.0) as usize;

    if enabled {
        let prev_focused = io.views.center_stage.gallery_focused_id.clone();
        let space_toggle_requested = gal_ui.input(|i| i.key_pressed(egui::Key::Space))
            && io.views.center_stage.gallery_context_menu.is_none()
            && io.views.center_stage.gallery_renaming.is_none()
            && !gal_ui.ctx().egui_wants_keyboard_input();
        handle_gallery_keyboard(&gal_ui, doc, io.views, &visible_ids, est_cols, io.intents);
        if space_toggle_requested && let Some(fid) = io.views.center_stage.gallery_focused_id.clone().or(prev_focused) {
            toggle_gallery_selection_set(&selected_ids_snapshot, &fid, io.intents);
        }
    }

    let scroll = egui::ScrollArea::vertical().id_salt("center_stage.gallery.scroll").auto_shrink([false, false]).show(&mut gal_ui, |grid_ui| {
        grid_ui.spacing_mut().item_spacing.y = 3.0;
        let inner_w = (inner_rect.width().min(grid_ui.available_width()) - 16.0).max(140.0);
        let desired_card_w = io.views.center_stage.gallery_zoom_pt.clamp_or_lo(120.0, inner_w);
        let cols = ((inner_w + spacing) / (desired_card_w + spacing)).floor().max(1.0) as usize;
        let card_w = ((inner_w - spacing * (cols.saturating_sub(1) as f32)) / (cols as f32)).max(120.0);
        let card_h = (desired_card_w * 0.62).clamp_or_lo(104.0, 172.0);
        let card_size = Vec2::new(card_w, card_h);
        let render_slice = |grid_ui: &mut egui::Ui, slice: &[&PortfolioCard], io: &mut GalleryFrameIo<'_>| {
            render_gallery_card_grid_chunked(
                grid_ui,
                app,
                GalleryCardGridSpec {
                    doc,
                    cards_slice: slice,
                    visible_ids: &visible_ids,
                    selected_ids_snapshot: &selected_ids_snapshot,
                    cols,
                    card_size,
                    spacing,
                    inner_w,
                    enabled,
                },
                io,
            );
        };

        if show_sections {
            for folder in gallery_section_order(sort_order) {
                let bucket: Vec<&PortfolioCard> = cards.iter().filter(|c| c.folder == folder).collect();
                if bucket.is_empty() {
                    continue;
                }
                let collapsed = io.views.center_stage.gallery_collapsed_sections.contains(&folder);
                let header_h = tokens.metrics.min_hit_target_pt;
                let pred_h = Rect::from_min_size(grid_ui.cursor().min, Vec2::new(inner_w, header_h));
                if is_rect_clipped_out(pred_h, grid_ui.clip_rect()) {
                    grid_ui.allocate_space(Vec2::new(inner_w, header_h));
                } else {
                    let (h_rect, h_resp) =
                        grid_ui.allocate_exact_size(Vec2::new(inner_w, header_h), if enabled { Sense::click() } else { Sense::hover() });
                    if h_resp.hovered() && enabled {
                        grid_ui.painter().rect_filled(h_rect, CornerRadius::same(tokens.metrics.radius_md), tokens.hover_bg);
                    }
                    let chev = if collapsed { "▸" } else { "▾" };
                    let sec_title = format!("{chev} {} ({})", tr(locale, gallery_folder_section_label_key(folder)), bucket.len());
                    grid_ui.painter().text(
                        Pos2::new(h_rect.left() + tokens.metrics.space_xs, h_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &sec_title,
                        FontId::proportional(tokens.metrics.font_ui_body_pt),
                        tokens.text_strong,
                    );
                    let sec_wid = format!("gallery.section.{}", gallery_folder_slug(folder));
                    let sec_a11y = sec_title.clone();
                    h_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::TreeItem, enabled, !collapsed, sec_a11y.clone()));
                    io.meta.record_response(
                        grid_ui,
                        &h_resp,
                        FrameInspectEntryInput {
                            widget_id: &sec_wid,
                            role: "treeitem",
                            label: &sec_title,
                            command_id: None,
                            value: Some(json!({ "collapsed": collapsed, "count": bucket.len() })),
                            enabled,
                            disabled_reason: None,
                            z_layer: ZLayer::Workspace,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if h_resp.clicked() && enabled {
                        if collapsed {
                            io.views.center_stage.gallery_collapsed_sections.retain(|f| *f != folder);
                        } else if !io.views.center_stage.gallery_collapsed_sections.contains(&folder) {
                            io.views.center_stage.gallery_collapsed_sections.push(folder);
                        }
                    }
                }
                if !collapsed {
                    render_slice(grid_ui, &bucket, io);
                }
            }
        } else {
            let flat: Vec<&PortfolioCard> = cards.iter().collect();
            render_slice(grid_ui, &flat, io);
        }
    });

    let scrollbar_rect_pt = (scroll.content_size.y > scroll.inner_rect.height() + 0.5).then(|| {
        let bar_w = gal_ui.spacing().scroll.bar_width.max(tokens.metrics.scroll_bar_hover_thickness);
        Rect::from_min_max(
            pos2((scroll.inner_rect.right() + 2.0).min(inner_rect.right()), scroll.inner_rect.top()),
            pos2((scroll.inner_rect.right() + 2.0 + bar_w).min(inner_rect.right()), scroll.inner_rect.bottom()),
        )
    });
    render_gallery_context_menu(ui.ctx(), app, doc, tokens, enabled, io);
    scrollbar_rect_pt
}

#[cfg(test)]
mod cb1872_tests {
    use super::*;

    #[test]
    fn cb_1872_hidden_selected_sheets_require_delete_confirmation_without_dependents() {
        let mut app = UiApp::new();
        app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 2, "cols": 1, "auto_graph": false }),
        )
        .expect("ds");
        for (id, title) in [("g-a", "Alpha"), ("g-b", "Beta"), ("g-c", "Gamma")] {
            app.execute_command("graph.create", json!({ "sheet_id": id, "data_sheet_id": "ds-1", "title": title })).expect("graph");
        }
        let targets = vec![SheetId::new("g-a"), SheetId::new("g-b"), SheetId::new("g-c")];
        let mut views = EguiShellViewState::default();
        let mut intents = PendingUiIntents::default();
        let ctx = egui::Context::default();

        // With hidden selected sheets (`force_confirm = true`), deletion must open the confirmation
        // modal even though none of the graphs have dependents.
        trigger_gallery_delete(&app, &targets, true, &mut views, &mut intents, &ctx);
        assert!(views.leading_dock.delete_confirm.is_some(), "CB-1872: hidden selected sheets must prompt confirmation before deleting");
        assert!(intents.is_empty(), "CB-1872: must not delete immediately when hidden sheets are selected");
    }
}
