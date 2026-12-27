//! Reusable thumbnail gallery builder (`docs/design-language.md` §7 **Gallery**, §7 **Swatch or card picker**).
//!
//! Renders up to six thumbnail cards inside a `surface_recessed` well with an optional trailing
//! **More…** button, supporting both inline action-strip galleries and Tier-2 floating popover
//! galleries with keyboard navigation, `active_bg` + `1 pt` accent selection, `2 pt` focus rings,
//! and AccessKit accessible names.

use curvebook_math::SafeClamp;
use egui::{Color32, Context, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use serde_json::{Value, json};

use super::{
    ButtonBorder, ButtonRole, ControlTooltipSpec, TooltipMode, centered_singleline_text_y, elided_galley, nested_corner_radius,
    paint_focus_ring_snapped, paint_rect_snapped, record_visible_viewport, record_visible_viewport_ranked, role_colors, show_float_frame,
    show_resolved_tooltip, snap_rect_px, snap_stroke_px,
};
use crate::z_layer::ZLayer;
use crate::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, Tokens};

/// Single interactive thumbnail card inside [`render_gallery_well`].
pub struct GalleryItemSpec<'a> {
    pub widget_id: &'a str,
    pub accessible_name: &'a str,
    pub caption: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub selected: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub command_id: Option<&'a str>,
    pub value: Option<Value>,
}

/// Optional trailing **More…** trigger inside [`render_gallery_well`].
pub struct GalleryMoreSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub accessible_name: &'a str,
    pub tooltip: Option<&'a str>,
    pub command_id: Option<&'a str>,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
}

/// Configuration for [`render_gallery_well`] (`design-language.md` §7 **Gallery**).
pub struct GalleryWellSpec<'a> {
    pub gallery_id: &'a str,
    pub card_size: Vec2,
    pub max_columns: Option<usize>,
    pub z_layer: ZLayer,
    pub action_rank: Option<ActionRank>,
    pub well_height: Option<f32>,
    pub well_padding: Vec2,
    pub card_gap: f32,
    pub outer_radius_pt: u8,
    pub more: Option<GalleryMoreSpec<'a>>,
    pub more_width: Option<f32>,
}

/// Configuration for [`popover_gallery`] (Tier-2 floating card anchored to a toolbar trigger).
pub struct PopoverGallerySpec<'a> {
    pub area_id: Id,
    pub container_widget_id: &'a str,
    pub container_label: &'a str,
    pub anchor: Rect,
    pub well: GalleryWellSpec<'a>,
}

/// Interaction outcome returned by [`render_gallery_well`] and [`popover_gallery`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GalleryOutput {
    pub clicked_index: Option<usize>,
    pub hovered_index: Option<usize>,
    pub more_clicked: bool,
    pub dismissed: bool,
    #[cfg(test)]
    pub popup_rect: Option<Rect>,
}

/// Measure the deterministic width of a **More…** button inside an inline gallery well.
#[must_use]
pub fn measure_gallery_more_width(painter: &egui::Painter, tokens: &Tokens, label: &str) -> f32 {
    let m = tokens.metrics;
    let font = FontId::proportional(m.font_ui_small_pt);
    let galley = painter.layout_no_wrap(label.to_owned(), font, tokens.text_primary);
    (galley.size().x.ceil() + m.space_lg).max(m.min_toolbar_target_pt + m.space_md)
}

/// Render a `surface_recessed` gallery well containing thumbnail cards (either one row or a
/// bounded `max_columns` grid) and an optional trailing **More…** button.
pub fn render_gallery_well(
    ui: &mut Ui,
    tokens: &Tokens,
    mut meta: Option<&mut FrameInspectMeta>,
    spec: &GalleryWellSpec<'_>,
    items: &[GalleryItemSpec<'_>],
    mut paint_thumb: impl FnMut(&egui::Painter, Rect, usize, bool),
) -> GalleryOutput {
    let m = tokens.metrics;
    let mut output = GalleryOutput::default();
    if items.is_empty() {
        return output;
    }

    let card_w = spec.card_size.x.max(m.min_hit_target_pt);
    let card_h = spec.card_size.y.max(m.min_hit_target_pt);
    let gap = spec.card_gap.max(m.space_xxs);
    let pad_x = spec.well_padding.x.max(m.space_xxs);
    let pad_y = spec.well_padding.y.max(m.space_xxs);
    let cols = spec.max_columns.map_or(items.len(), |c| c.max(1).min(items.len()));
    let rows = items.len().div_ceil(cols);

    let more_w = spec.more.as_ref().map_or(0.0, |more| {
        spec.more_width.unwrap_or_else(|| measure_gallery_more_width(ui.painter(), tokens, more.label)).max(m.min_toolbar_target_pt)
    });
    let has_more = spec.more.is_some();

    let inner_cards_w = (cols as f32) * card_w + ((cols.saturating_sub(1)) as f32) * gap;
    let inner_w = inner_cards_w + if has_more { m.space_xs + more_w } else { 0.0 };
    let inner_h = (rows as f32) * card_h + ((rows.saturating_sub(1)) as f32) * gap;
    let well_w = inner_w + pad_x * 2.0;
    let well_h = spec.well_height.unwrap_or(inner_h + pad_y * 2.0).max(inner_h + pad_y * 2.0);
    let v_pad = ((well_h - inner_h) * 0.5).max(pad_y);

    let well_radius = nested_corner_radius(spec.outer_radius_pt, m.space_xs, tokens);
    let card_radius = nested_corner_radius(m.radius_md, m.space_xxs, tokens);
    let well_stroke =
        if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };

    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let (well_rect, _) = ui.allocate_exact_size(Vec2::new(well_w, well_h), Sense::hover());
    if ui.is_rect_visible(well_rect) {
        let ppp = ui.painter().pixels_per_point();
        let snapped = snap_rect_px(well_rect, ppp);
        let stroke = if well_stroke == Stroke::NONE { Stroke::NONE } else { Stroke::new(snap_stroke_px(well_stroke.width, ppp), well_stroke.color) };
        ui.painter()
            .set(bg_idx, egui::Shape::Rect(egui::epaint::RectShape::new(snapped, well_radius, tokens.surface_recessed, stroke, StrokeKind::Inside)));
    }

    let mut focus_targets: Vec<(Id, bool)> = Vec::with_capacity(items.len() + usize::from(has_more));
    let start_x = well_rect.left() + pad_x;
    let start_y = well_rect.top() + v_pad;
    let row_h = card_h;

    let child_ui_rect = Rect::from_min_size(Pos2::new(start_x, start_y), Vec2::new(inner_w, inner_h));
    {
        let mut grid_ui = ui.new_child(egui::UiBuilder::new().max_rect(child_ui_rect));
        let grid_ui = &mut grid_ui;
        grid_ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
        let mut idx_base = 0usize;
        for row_items in items.chunks(cols) {
            let row_y = start_y + ((idx_base / cols) as f32) * (row_h + gap);
            for (col_idx, item) in row_items.iter().enumerate() {
                let idx = idx_base + col_idx;
                let card_x = start_x + (col_idx as f32) * (card_w + gap);
                let card_rect = Rect::from_min_size(Pos2::new(card_x, row_y), Vec2::new(card_w, card_h));
                let (focus_id, clicked, hovered) = render_gallery_card(
                    grid_ui,
                    tokens,
                    meta.as_deref_mut(),
                    GalleryCardDraw { spec, item, card_rect, card_radius, idx },
                    &mut paint_thumb,
                );
                focus_targets.push((focus_id, item.enabled));
                if hovered {
                    output.hovered_index = Some(idx);
                }
                if clicked {
                    output.clicked_index = Some(idx);
                }
            }
            idx_base += row_items.len();
        }

        if let Some(more) = spec.more.as_ref() {
            let more_x = start_x + inner_cards_w + m.space_xs;
            let more_rect = Rect::from_min_size(Pos2::new(more_x, start_y), Vec2::new(more_w, card_h));
            let (focus_id, clicked) = render_gallery_more_button(grid_ui, tokens, meta, spec, more, more_rect, card_radius);
            focus_targets.push((focus_id, more.enabled));
            if clicked {
                output.more_clicked = true;
            }
        }
    }

    handle_gallery_keyboard_nav(ui.ctx(), &focus_targets, cols, items.len(), has_more);
    output
}

fn record_gallery_entry(
    grid_ui: &Ui,
    meta: Option<&mut FrameInspectMeta>,
    resp: &egui::Response,
    spec: &GalleryWellSpec<'_>,
    entry: FrameInspectEntryInput<'_>,
) {
    let Some(m_ref) = meta else {
        return;
    };
    if let Some(rank) = spec.action_rank {
        record_visible_viewport_ranked(grid_ui, m_ref, resp, entry, rank);
    } else {
        record_visible_viewport(grid_ui, m_ref, resp, entry);
    }
}

struct GalleryCardDraw<'a> {
    spec: &'a GalleryWellSpec<'a>,
    item: &'a GalleryItemSpec<'a>,
    card_rect: Rect,
    card_radius: CornerRadius,
    idx: usize,
}

fn render_gallery_card(
    grid_ui: &mut Ui,
    tokens: &Tokens,
    meta: Option<&mut FrameInspectMeta>,
    card: GalleryCardDraw<'_>,
    paint_thumb: &mut impl FnMut(&egui::Painter, Rect, usize, bool),
) -> (Id, bool, bool) {
    let GalleryCardDraw { spec, item, card_rect, card_radius, idx } = card;
    let m = tokens.metrics;
    let card_id = grid_ui.make_persistent_id(("egui_shell.gallery.card", spec.gallery_id, item.widget_id));
    if !ui_rect_visible(grid_ui, card_rect) {
        return (card_id, false, false);
    }
    let mut resp = grid_ui.interact(card_rect, card_id, if item.enabled { Sense::click() } else { Sense::hover() });
    resp = if item.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let focus_id = resp.id;

    let hovered = item.enabled && resp.hovered();
    let pressed = item.enabled && resp.is_pointer_button_down_on();
    let (bg, stroke) = role_colors(tokens, ButtonRole::Picker, item.selected, item.enabled, hovered, pressed, ButtonBorder::None);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(grid_ui.painter(), card_rect, card_radius, bg, stroke, StrokeKind::Inside);
    }

    let (thumb_rect, caption_rect, caption_galley, ellipsized) = if let Some(cap) = item.caption {
        let cap_h = m.line_height_ui_small_pt;
        let thumb_h = (card_rect.height() - cap_h - m.space_xs * 2.0).max(m.space_lg);
        let t_rect = Rect::from_min_size(
            Pos2::new(card_rect.left() + m.space_xs, card_rect.top() + m.space_xs),
            Vec2::new((card_rect.width() - m.space_xs * 2.0).max(m.space_lg), thumb_h),
        );
        let c_rect = Rect::from_min_max(
            Pos2::new(card_rect.left() + m.space_xs, t_rect.bottom() + m.space_xxs),
            Pos2::new(card_rect.right() - m.space_xs, card_rect.bottom() - m.space_xxs),
        );
        let fg = gallery_fg_color(tokens, item.enabled, item.selected || hovered);
        let (galley, elided) =
            elided_galley(grid_ui.painter(), cap, FontId::proportional(m.font_ui_small_pt), fg, c_rect.width().max(m.min_hit_target_pt), false);
        (t_rect, Some((c_rect, fg)), Some(galley), elided)
    } else {
        (card_rect.shrink(m.space_xs), None, None, false)
    };

    paint_thumb(grid_ui.painter(), thumb_rect, idx, item.selected);

    if let (Some((c_rect, fg)), Some(galley)) = (caption_rect, caption_galley) {
        let tx = c_rect.center().x - galley.size().x * 0.5;
        let ty = centered_singleline_text_y(grid_ui.painter(), c_rect, &galley);
        grid_ui.painter().with_clip_rect(c_rect.intersect(grid_ui.clip_rect())).galley(Pos2::new(tx, ty), galley, fg);
    }
    if item.enabled && resp.has_focus() {
        paint_focus_ring_snapped(grid_ui.painter(), card_rect, card_radius, tokens);
    }

    let ak_name = item.accessible_name.to_owned();
    let ak_enabled = item.enabled;
    let ak_selected = item.selected;
    resp.widget_info(move || WidgetInfo::selected(Role::Button, ak_enabled, ak_selected, ak_name.clone()));

    let resp = show_resolved_tooltip(
        tokens,
        resp,
        ControlTooltipSpec {
            enabled: item.enabled,
            disabled_reason: item.disabled_reason,
            ellipsized,
            label: item.accessible_name,
            custom_tip: item.tooltip,
            mode: TooltipMode::Standard,
        },
    );
    record_gallery_entry(
        grid_ui,
        meta,
        &resp,
        spec,
        FrameInspectEntryInput {
            widget_id: item.widget_id,
            role: "button",
            label: item.accessible_name,
            command_id: item.command_id,
            value: Some(item.value.clone().unwrap_or_else(|| json!(item.selected))),
            enabled: item.enabled,
            disabled_reason: (!item.enabled).then_some(item.disabled_reason).flatten(),
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(item.accessible_name),
        },
    );
    (focus_id, item.enabled && resp.clicked(), hovered)
}

fn render_gallery_more_button(
    grid_ui: &mut Ui,
    tokens: &Tokens,
    meta: Option<&mut FrameInspectMeta>,
    spec: &GalleryWellSpec<'_>,
    more: &GalleryMoreSpec<'_>,
    more_rect: Rect,
    card_radius: CornerRadius,
) -> (Id, bool) {
    let m = tokens.metrics;
    let more_id = grid_ui.make_persistent_id(("egui_shell.gallery.more", spec.gallery_id, more.widget_id));
    let mut resp = grid_ui.interact(more_rect, more_id, if more.enabled { Sense::click() } else { Sense::hover() });
    resp = if more.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let focus_id = resp.id;

    let hovered = more.enabled && resp.hovered();
    let pressed = more.enabled && resp.is_pointer_button_down_on();
    let (bg, stroke) = role_colors(tokens, ButtonRole::Ghost, false, more.enabled, hovered, pressed, ButtonBorder::None);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(grid_ui.painter(), more_rect, card_radius, bg, stroke, StrokeKind::Inside);
    }

    let fg = gallery_fg_color(tokens, more.enabled, hovered || pressed);
    let (galley, ellipsized) = elided_galley(
        grid_ui.painter(),
        more.label,
        FontId::proportional(m.font_ui_small_pt),
        fg,
        (more_rect.width() - m.space_xs * 2.0).max(m.min_hit_target_pt),
        false,
    );
    let tx = more_rect.center().x - galley.size().x * 0.5;
    let ty = centered_singleline_text_y(grid_ui.painter(), more_rect, &galley);
    grid_ui.painter().with_clip_rect(more_rect.intersect(grid_ui.clip_rect())).galley(Pos2::new(tx, ty), galley, fg);

    if more.enabled && resp.has_focus() {
        paint_focus_ring_snapped(grid_ui.painter(), more_rect, card_radius, tokens);
    }

    let ak_name = more.accessible_name.to_owned();
    let ak_enabled = more.enabled;
    resp.widget_info(move || WidgetInfo::labeled(Role::Button, ak_enabled, ak_name.clone()));

    let resp = show_resolved_tooltip(
        tokens,
        resp,
        ControlTooltipSpec {
            enabled: more.enabled,
            disabled_reason: more.disabled_reason,
            ellipsized,
            label: more.accessible_name,
            custom_tip: more.tooltip,
            mode: TooltipMode::Standard,
        },
    );
    record_gallery_entry(
        grid_ui,
        meta,
        &resp,
        spec,
        FrameInspectEntryInput {
            widget_id: more.widget_id,
            role: "button",
            label: more.label,
            command_id: more.command_id,
            value: None,
            enabled: more.enabled,
            disabled_reason: (!more.enabled).then_some(more.disabled_reason).flatten(),
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(more.label),
        },
    );
    (focus_id, more.enabled && resp.clicked())
}

fn gallery_fg_color(tokens: &Tokens, enabled: bool, emphasized: bool) -> Color32 {
    if !enabled {
        tokens.text_disabled
    } else if emphasized {
        tokens.text_strong
    } else {
        tokens.text_primary
    }
}

fn ui_rect_visible(ui: &Ui, rect: Rect) -> bool {
    ui.is_rect_visible(rect) && rect.is_positive()
}

fn handle_gallery_keyboard_nav(ctx: &Context, targets: &[(Id, bool)], cols: usize, item_count: usize, has_more: bool) {
    let Some(focused_idx) = ctx.memory(|mem| targets.iter().position(|(id, enabled)| *enabled && mem.has_focus(*id))) else {
        return;
    };
    if let Some(&(focused_id, true)) = targets.get(focused_idx) {
        ctx.memory_mut(|mem| {
            mem.set_focus_lock_filter(focused_id, egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false });
        });
    }
    let next_enabled = |start: usize, step: isize| -> Option<usize> {
        let len = targets.len();
        if len == 0 {
            return None;
        }
        let mut cur = start as isize;
        for _ in 0..len {
            cur = (cur + step).rem_euclid(len as isize);
            let idx = cur as usize;
            if targets.get(idx).is_some_and(|(_, en)| *en) {
                return Some(idx);
            }
        }
        None
    };

    let mut target_idx: Option<usize> = None;
    if super::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::ArrowRight) {
        target_idx = next_enabled(focused_idx, 1);
    } else if super::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::ArrowLeft) {
        target_idx = next_enabled(focused_idx, -1);
    } else if super::consume_key_if_ctx(ctx, cols > 0 && item_count > cols, Modifiers::NONE, Key::ArrowDown) {
        let cand = focused_idx + cols;
        if cand < item_count && targets.get(cand).is_some_and(|(_, en)| *en) {
            target_idx = Some(cand);
        } else if has_more && focused_idx < item_count {
            let more_idx = item_count;
            if targets.get(more_idx).is_some_and(|(_, en)| *en) {
                target_idx = Some(more_idx);
            }
        }
    } else if super::consume_key_if_ctx(ctx, cols > 0 && focused_idx >= cols && focused_idx < item_count, Modifiers::NONE, Key::ArrowUp) {
        let cand = focused_idx - cols;
        if targets.get(cand).is_some_and(|(_, en)| *en) {
            target_idx = Some(cand);
        }
    } else if super::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Home) {
        target_idx = targets.iter().position(|(_, en)| *en);
    } else if super::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::End) {
        target_idx = targets.iter().rposition(|(_, en)| *en);
    }

    if let Some(idx) = target_idx
        && let Some(&(id, true)) = targets.get(idx)
    {
        ctx.memory_mut(|mem| mem.request_focus(id));
    }
}

/// Render a Tier-2 floating popover gallery (`show_float_frame` around [`render_gallery_well`]),
/// anchored below `spec.anchor` (flipping above when space below is insufficient), with `Esc` and
/// outside-click dismissal (`design-language.md` §7 **Gallery**, `V3.3`).
pub fn popover_gallery(
    ctx: &Context,
    tokens: &Tokens,
    mut meta: Option<&mut FrameInspectMeta>,
    spec: &PopoverGallerySpec<'_>,
    items: &[GalleryItemSpec<'_>],
    paint_thumb: impl FnMut(&egui::Painter, Rect, usize, bool),
) -> GalleryOutput {
    let mut output = GalleryOutput::default();
    if items.is_empty() {
        return output;
    }
    super::capture_popover_opener(ctx, spec.area_id, None);
    let m = tokens.metrics;
    let screen = ctx.content_rect();
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md as i8;
    let pad_f = f32::from(pad);

    let card_w = spec.well.card_size.x.max(m.min_hit_target_pt);
    let card_h = spec.well.card_size.y.max(m.min_hit_target_pt);
    let gap = spec.well.card_gap.max(m.space_xxs);
    let pad_x = spec.well.well_padding.x.max(m.space_xxs);
    let pad_y = spec.well.well_padding.y.max(m.space_xxs);
    let cols = spec.well.max_columns.map_or(items.len(), |c| c.max(1).min(items.len()));
    let rows = items.len().div_ceil(cols);
    let more_w = spec.well.more.as_ref().map_or(0.0, |more| {
        spec.well
            .more_width
            .unwrap_or_else(|| measure_gallery_more_width(&ctx.layer_painter(egui::LayerId::background()), tokens, more.label))
            .max(m.min_toolbar_target_pt)
    });
    let well_inner_w =
        (cols as f32) * card_w + ((cols.saturating_sub(1)) as f32) * gap + if spec.well.more.is_some() { m.space_xs + more_w } else { 0.0 };
    let well_inner_h = (rows as f32) * card_h + ((rows.saturating_sub(1)) as f32) * gap;
    let well_w = well_inner_w + pad_x * 2.0;
    let well_h = spec.well.well_height.unwrap_or(well_inner_h + pad_y * 2.0).max(well_inner_h + pad_y * 2.0);

    let inner_w = well_w.min((screen.width() - m.space_xl).max(card_w + pad_x * 2.0));
    let popup_w = inner_w + pad_f * 2.0;
    let popup_h = well_h + pad_f * 2.0;

    let min_x = screen.left() + m.space_xs;
    let max_x = (screen.right() - popup_w - m.space_xs).max(min_x);
    let desired_x = if spec.anchor.center().x > screen.center().x {
        (spec.anchor.right() - popup_w).clamp_or_lo(min_x, max_x)
    } else {
        spec.anchor.left().clamp_or_lo(min_x, max_x)
    };
    let below_y = spec.anchor.bottom() + m.space_xs;
    let above_y = spec.anchor.top() - m.space_xs - popup_h;
    let desired_y = if below_y + popup_h <= screen.bottom() - m.space_xs || above_y < screen.top() + m.space_xs {
        below_y.clamp_or_lo(screen.top() + m.space_xs, (screen.bottom() - popup_h - m.space_xs).max(screen.top() + m.space_xs))
    } else {
        above_y
    };

    let area_resp = egui::Area::new(spec.area_id)
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .default_size(Vec2::new(popup_w, popup_h))
        .order(Order::Foreground)
        .fade_in(false)
        .show(ctx, |ui| {
            show_float_frame(ui, tokens, egui::Margin::same(pad), CornerRadius::same(m.radius_lg), |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                output = render_gallery_well(ui, tokens, meta.as_deref_mut(), &spec.well, items, paint_thumb);
            });
        });

    let popup_rect = area_resp.response.rect;
    #[cfg(test)]
    {
        output.popup_rect = Some(popup_rect);
    }

    let ak_lbl = spec.container_label.to_owned();
    area_resp.response.widget_info(move || WidgetInfo::labeled(Role::Group, true, ak_lbl.clone()));
    if let Some(m_ref) = meta {
        m_ref.record(crate::FrameInspectNodeMeta {
            egui_id: area_resp.response.id,
            accesskit_id: area_resp.response.id.accesskit_id(),
            widget_id: spec.container_widget_id.to_owned(),
            role: String::from("group"),
            label: spec.container_label.to_owned(),
            command_id: None,
            value: Some(json!({ "count": items.len() })),
            enabled: true,
            disabled_reason: None,
            unclipped_rect: popup_rect,
            clipped_rect: m_ref.viewport_rect.intersect(popup_rect),
            z_layer: ZLayer::DropdownMenu,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
    }

    let esc_pressed = super::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape);
    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()).is_some_and(|p| !popup_rect.contains(p) && !spec.anchor.contains(p))
    });
    if output.clicked_index.is_some() || output.more_clicked {
        super::clear_popover_opener(ctx, spec.area_id);
    } else if esc_pressed {
        output.dismissed = true;
        let _ = super::restore_popover_opener(ctx, spec.area_id);
    } else if clicked_outside {
        output.dismissed = true;
        super::clear_popover_opener(ctx, spec.area_id);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::UiThemeMode;

    #[test]
    fn offscreen_gallery_card_does_not_emit_unnamed_accesskit_node() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let tokens = Tokens::for_mode(UiThemeMode::Light);
        let spec = GalleryWellSpec {
            gallery_id: "test_gallery",
            card_size: Vec2::new(80.0, 60.0),
            card_gap: 8.0,
            well_padding: Vec2::splat(8.0),
            max_columns: Some(1),
            outer_radius_pt: 8,
            well_height: None,
            z_layer: ZLayer::Workspace,
            action_rank: None,
            more: None,
            more_width: None,
        };
        let items = [
            GalleryItemSpec {
                widget_id: "card.visible",
                accessible_name: "Visible Card",
                caption: Some("Visible"),
                tooltip: None,
                command_id: None,
                value: None,
                selected: true,
                enabled: true,
                disabled_reason: None,
            },
            GalleryItemSpec {
                widget_id: "card.offscreen",
                accessible_name: "Offscreen Card",
                caption: Some("Offscreen"),
                tooltip: None,
                command_id: None,
                value: None,
                selected: false,
                enabled: true,
                disabled_reason: None,
            },
        ];

        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 90.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        let mut output = ctx.run_ui(raw, |ui| {
            ui.set_clip_rect(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 80.0)));
            let _ = render_gallery_well(ui, &tokens, Some(&mut meta), &spec, &items, |_p, _r, _i, _s| {});
        });
        output.textures_delta.clear();

        let update = output.platform_output.accesskit_update.as_ref().expect("accesskit update");
        for (_id, node) in &update.nodes {
            if matches!(node.role(), egui::accesskit::Role::Button | egui::accesskit::Role::GenericContainer)
                && node.supports_action(egui::accesskit::Action::Click)
            {
                let label = node.label().unwrap_or("");
                assert!(!label.is_empty(), "offscreen gallery card must not emit an unnamed clickable AccessKit node");
            }
        }
    }
}
