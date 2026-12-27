//! Inline canvas rich-text editor, floating formatting toolbar, and scientific symbol popover.
//!
//! Styled to `docs/design-language.md` Tier-2 floating chrome (`V3.3`, `V3.6`, `V4.6`, `V4.10`,
//! `V6.6`, `V6.7`, `V7.2`, `V7.4`, `V8.4`, `V8.7`): uniform `28 × 28 pt` ghost/toggle cells on
//! a `show_float_frame` surface with pixel-snapped dividers, SVG Bold/Italic glyphs, optically
//! balanced typographic superscript/subscript and `Ω` buttons, structured shortcut tooltips, and
//! a fixed-column ghost-cell symbol grid.

use curvebook_chart::{ChartScene, RectPt, TextHitKind};
use curvebook_doc::GraphSheet;
use curvebook_math::SafeClamp;
use curvebook_text::StyleToggle;
use curvebook_tools::{AxisKind, ImeEvent, InlineTextKey, InlineTextModifiers, InlineTextOutcome, InlineTextSession, InlineTextTarget};
use egui::{Color32, CornerRadius, FontId, Id, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde_json::json;

use crate::egui_shell::icons::{ICON_INLINE_PT, IconId, IconWeight, paint_icon_at};
use crate::egui_shell::ui_kit::{
    ButtonRole, InteractiveChromeSpec, TooltipMode, TooltipSpec, centered_singleline_text_y, nested_corner_radius, paint_focus_ring_snapped,
    paint_interactive_chrome, paint_rect_snapped, paint_vline_snapped, role_colors, show_float_frame, show_tooltip_with_mode,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};
use crate::inspect::ZLayer;
use crate::menus::format_shortcut_for_platform;

use super::CanvasViewEguiState;
use super::state::CanvasOverlayCtx;

/// Scientific quick-insert symbols exposed in the inline canvas text popover (`symbol`, `widget_slug`, `a11y_label`).
pub(super) const SCIENTIFIC_QUICK_SYMBOLS: &[(&str, &str, &str)] = &[
    ("μ", "mu", "Insert μ (micro)"),
    ("α", "alpha", "Insert α (alpha)"),
    ("β", "beta", "Insert β (beta)"),
    ("γ", "gamma", "Insert γ (gamma)"),
    ("Δ", "delta", "Insert Δ (Delta)"),
    ("±", "plus_minus", "Insert ± (plus-minus)"),
    ("°", "degree", "Insert ° (degree)"),
    ("≤", "leq", "Insert ≤ (less than or equal)"),
    ("≥", "geq", "Insert ≥ (greater than or equal)"),
    ("×", "times", "Insert × (multiplication)"),
    ("χ", "chi", "Insert χ (chi)"),
    ("²", "sup2", "Insert ² (squared)"),
    ("³", "sup3", "Insert ³ (cubed)"),
];

const SYMBOL_GRID_COLS: usize = 7;

#[derive(Clone, Copy)]
enum InlineFormatGlyph {
    Icon(IconId),
    Superscript,
    Subscript,
}

struct InlineFormatControl {
    widget_id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    toggle: StyleToggle,
    glyph: InlineFormatGlyph,
}

const INLINE_FORMAT_CONTROLS: &[InlineFormatControl] = &[
    InlineFormatControl {
        widget_id: "canvas.inline_text.bold",
        label: "Bold",
        shortcut: "Cmd+B",
        toggle: StyleToggle::Bold,
        glyph: InlineFormatGlyph::Icon(IconId::TextB),
    },
    InlineFormatControl {
        widget_id: "canvas.inline_text.italic",
        label: "Italic",
        shortcut: "Cmd+I",
        toggle: StyleToggle::Italic,
        glyph: InlineFormatGlyph::Icon(IconId::TextItalic),
    },
    InlineFormatControl {
        widget_id: "canvas.inline_text.superscript",
        label: "Superscript",
        shortcut: "Cmd+Shift+=",
        toggle: StyleToggle::Superscript,
        glyph: InlineFormatGlyph::Superscript,
    },
    InlineFormatControl {
        widget_id: "canvas.inline_text.subscript",
        label: "Subscript",
        shortcut: "Cmd+=",
        toggle: StyleToggle::Subscript,
        glyph: InlineFormatGlyph::Subscript,
    },
];

fn inline_target_screen_rect(ov: &CanvasOverlayCtx<'_>, scene: &ChartScene, target: &InlineTextTarget) -> Rect {
    let hit_kind = match target {
        InlineTextTarget::GraphTitle { .. } => Some(TextHitKind::GraphTitle),
        InlineTextTarget::AxisTitle { axis: AxisKind::X, .. } => Some(TextHitKind::XAxisTitle),
        InlineTextTarget::AxisTitle { axis: AxisKind::Y, .. } => Some(TextHitKind::YAxisTitle),
        InlineTextTarget::AxisTitle { axis: AxisKind::Y2, .. } => Some(TextHitKind::Y2AxisTitle),
        InlineTextTarget::TextBoxAnnotation { .. } => None,
    };
    let bounds_pt =
        hit_kind.and_then(|kind| scene.text_hit_targets.iter().find(|t| t.kind == kind).map(|t| t.bounds_pt)).unwrap_or_else(|| match target {
            InlineTextTarget::GraphTitle { .. } => RectPt::new(scene.width_pt * 0.25, 6.0, scene.width_pt * 0.5, 20.0),
            InlineTextTarget::AxisTitle { axis: AxisKind::X, .. } => {
                RectPt::new(scene.plot_rect_pt.x, (scene.plot_rect_pt.bottom() + 18.0).min(scene.height_pt - 20.0), scene.plot_rect_pt.width, 18.0)
            }
            InlineTextTarget::AxisTitle { axis: AxisKind::Y, .. } => RectPt::new(4.0, scene.plot_rect_pt.center().y - 12.0, 120.0, 20.0),
            InlineTextTarget::AxisTitle { axis: AxisKind::Y2, .. } => {
                RectPt::new((scene.width_pt - 124.0).max(4.0), scene.plot_rect_pt.center().y - 12.0, 120.0, 20.0)
            }
            InlineTextTarget::TextBoxAnnotation { .. } => RectPt::new(scene.plot_rect_pt.x, scene.plot_rect_pt.y, 140.0, 28.0),
        });

    let center_screen =
        pos2(ov.paper_rect.left() + (bounds_pt.center().x as f32) * ov.sx, ov.paper_rect.top() + (bounds_pt.center().y as f32) * ov.sy);
    let raw_w = (bounds_pt.width as f32) * ov.sx;
    let raw_h = (bounds_pt.height as f32) * ov.sy;
    let max_w = (ov.mat_rect.width() - 16.0).max(80.0);
    let max_h = (ov.mat_rect.height() - 40.0).max(24.0);
    let w = raw_w.max(168.0).min(max_w);
    let h = if target.allows_multiline() { raw_h.max(36.0).min(max_h) } else { 28.0_f32.min(max_h) };
    let left = (center_screen.x - 0.5 * w).clamp_or_lo(ov.mat_rect.left() + 4.0, (ov.mat_rect.right() - w - 4.0).max(ov.mat_rect.left() + 4.0));
    let top = (center_screen.y - 0.5 * h).clamp_or_lo(ov.mat_rect.top() + 4.0, (ov.mat_rect.bottom() - h - 4.0).max(ov.mat_rect.top() + 4.0));
    Rect::from_min_size(pos2(left, top), vec2(w, h)).intersect(ov.mat_rect)
}

fn route_inline_ime_and_clipboard_events(ui: &egui::Ui, session: &mut InlineTextSession) -> bool {
    let mut handled_ime_or_paste = false;
    let mut ime_events: Vec<ImeEvent> = Vec::new();
    let mut paste_texts: Vec<String> = Vec::new();
    let mut saw_copy = false;
    let mut saw_cut = false;

    ui.input_mut(|i| {
        i.events.retain(|ev| match ev {
            egui::Event::Ime(ime) => {
                #[allow(deprecated)]
                let mapped = match ime {
                    egui::ImeEvent::Enabled => Some(ImeEvent::Enabled),
                    egui::ImeEvent::Preedit { text, .. } => Some(ImeEvent::Preedit(text.clone())),
                    egui::ImeEvent::Commit(s) => Some(ImeEvent::Commit(s.clone())),
                    egui::ImeEvent::Disabled => Some(ImeEvent::Disabled),
                    egui::ImeEvent::DeleteSurrounding { .. } => None,
                };
                if let Some(ev) = mapped {
                    ime_events.push(ev);
                    false
                } else {
                    true
                }
            }
            egui::Event::Paste(text) => {
                paste_texts.push(text.clone());
                false
            }
            egui::Event::Copy => {
                saw_copy = true;
                false
            }
            egui::Event::Cut => {
                saw_cut = true;
                false
            }
            _ => true,
        });
    });

    for ev in ime_events {
        session.handle_ime(ev);
        handled_ime_or_paste = true;
    }
    if saw_copy && let Some(sel) = session.copy_selected_text() {
        ui.ctx().copy_text(sel);
        handled_ime_or_paste = true;
    }
    if saw_cut && let Some(cut) = session.cut_selected_text() {
        ui.ctx().copy_text(cut);
        handled_ime_or_paste = true;
    }
    for text in paste_texts {
        session.paste_plain_text(&text);
        handled_ime_or_paste = true;
    }
    handled_ime_or_paste
}

/// Paint toggle chrome matching `ButtonRole::Toggle` (`V2.3`, `V3.6`, `V7.2`, `V7.4`).
fn paint_toggle_cell_chrome(ui: &egui::Ui, rect: Rect, tokens: &Tokens, radius: CornerRadius, hovered: bool, pressed: bool, selected: bool) {
    let (bg, stroke) = role_colors(tokens, ButtonRole::Toggle, selected, true, hovered, pressed, crate::egui_shell::ui_kit::ButtonBorder::None);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }
}

/// Paint an optically balanced `x²` or `x₂` typographic pair centered inside `rect` (`V5.2`).
fn paint_script_glyph(ui: &egui::Ui, rect: Rect, tokens: &Tokens, is_superscript: bool, fg: Color32) {
    let m = tokens.metrics;
    let base_font = FontId::proportional(m.font_ui_body_pt);
    let script_font = FontId::proportional(m.font_ui_small_pt);
    let base_galley = ui.painter().layout_no_wrap(String::from("x"), base_font, fg);
    let script_galley = ui.painter().layout_no_wrap(String::from("2"), script_font, fg);

    let kern = 0.5_f32;
    let total_w = base_galley.size().x + kern + script_galley.size().x;
    let start_x = rect.center().x - 0.5 * total_w;
    let base_y = centered_singleline_text_y(ui.painter(), rect, &base_galley);
    let script_shift = if is_superscript { -m.space_xs } else { m.space_xs };
    let script_y = centered_singleline_text_y(ui.painter(), rect, &script_galley) + script_shift;

    ui.painter().galley(pos2(start_x, base_y), base_galley.clone(), fg);
    ui.painter().galley(pos2(start_x + base_galley.size().x + kern, script_y), script_galley, fg);
}

/// Paint a single centered glyph (e.g. `Ω`, `μ`, `α`) optically aligned on cap height (`V5.8`).
fn paint_centered_glyph(ui: &egui::Ui, rect: Rect, glyph: &str, font_size: f32, fg: Color32) {
    let galley = ui.painter().layout_no_wrap(glyph.to_owned(), FontId::proportional(font_size), fg);
    let x = rect.center().x - 0.5 * galley.size().x;
    let y = centered_singleline_text_y(ui.painter(), rect, &galley);
    ui.painter().galley(pos2(x, y), galley, fg);
}

/// Compute the floating formatting strip rectangle anchored cleanly above (or below) `edit_rect`.
fn compute_strip_rect(ov: &CanvasOverlayCtx<'_>, edit_rect: Rect) -> (Rect, bool) {
    let m = ov.tokens.metrics;
    let btn_side = m.min_toolbar_target_pt;
    let pad = m.space_xs;
    let gap = m.space_xxs;
    let divider_gutter = m.space_md;
    let btn_count = INLINE_FORMAT_CONTROLS.len() + 1; // 4 toggles + Ω trigger
    let natural_w = 2.0 * pad + (btn_count as f32) * btn_side + ((INLINE_FORMAT_CONTROLS.len().saturating_sub(1)) as f32) * gap + divider_gutter;
    let strip_w = natural_w.min((ov.mat_rect.width() - m.space_md).max(btn_side));
    let strip_h = 2.0 * pad + btn_side;

    let min_x = ov.mat_rect.left() + m.space_xs;
    let max_x = (ov.mat_rect.right() - strip_w - m.space_xs).max(min_x);
    let strip_x = (edit_rect.center().x - 0.5 * strip_w).clamp_or_lo(min_x, max_x);

    let above_y = edit_rect.top() - strip_h - m.space_md;
    let placed_above = above_y >= ov.mat_rect.top() + m.space_xs;
    let strip_y = if placed_above {
        above_y
    } else {
        let max_y = (ov.mat_rect.bottom() - strip_h - m.space_xs).max(ov.mat_rect.top() + m.space_xs);
        (edit_rect.bottom() + m.space_md).min(max_y)
    };
    let rect = Rect::from_min_size(pos2(strip_x, strip_y), vec2(strip_w, strip_h)).intersect(ov.mat_rect);
    (rect, placed_above)
}

/// Compute the floating scientific-symbol popover rectangle anchored to `strip_rect`.
fn compute_symbol_popover_rect(ov: &CanvasOverlayCtx<'_>, edit_rect: Rect, strip_rect: Rect, strip_above: bool) -> Rect {
    let m = ov.tokens.metrics;
    let cell = m.min_toolbar_target_pt;
    let gap = m.space_xs;
    let pad = m.space_md;
    let rows = SCIENTIFIC_QUICK_SYMBOLS.len().div_ceil(SYMBOL_GRID_COLS);

    let natural_w = 2.0 * pad + (SYMBOL_GRID_COLS as f32) * cell + ((SYMBOL_GRID_COLS.saturating_sub(1)) as f32) * gap;
    let natural_h = 2.0 * pad + (rows as f32) * cell + ((rows.saturating_sub(1)) as f32) * gap;
    let pop_w = natural_w.min((ov.mat_rect.width() - m.space_md).max(cell + 2.0 * pad));
    let pop_h = natural_h.min((ov.mat_rect.height() - m.space_md).max(cell + 2.0 * pad));

    let min_x = ov.mat_rect.left() + m.space_xs;
    let max_x = (ov.mat_rect.right() - pop_w - m.space_xs).max(min_x);
    let pop_x = (strip_rect.center().x - 0.5 * pop_w).clamp_or_lo(min_x, max_x);

    let min_y = ov.mat_rect.top() + m.space_xs;
    let max_y = (ov.mat_rect.bottom() - pop_h - m.space_xs).max(min_y);
    let pop_y = if strip_above {
        let above_strip = strip_rect.top() - pop_h - m.space_xs;
        if above_strip >= min_y { above_strip } else { (edit_rect.bottom() + m.space_md).min(max_y) }
    } else {
        let below_strip = strip_rect.bottom() + m.space_xs;
        if below_strip + pop_h <= ov.mat_rect.bottom() - m.space_xs {
            below_strip
        } else {
            (edit_rect.top() - pop_h - m.space_md).clamp_or_lo(min_y, max_y)
        }
    };
    Rect::from_min_size(pos2(pop_x, pop_y), vec2(pop_w, pop_h)).intersect(ov.mat_rect)
}

pub(super) fn render_inline_canvas_text_editor(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    scene: &ChartScene,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(session) = state.inline_text_session.as_mut() else {
        state.inline_symbol_popover_open = false;
        return;
    };
    if session.target.sheet_id() != &gs.id {
        return;
    }

    let edit_rect = inline_target_screen_rect(ov, scene, &session.target);
    if !edit_rect.is_positive() {
        state.inline_text_session = None;
        state.inline_symbol_popover_open = false;
        return;
    }

    let editor_id = Id::unique(("canvas_inline_text_editor", ov.is_secondary_split, gs.id.as_str()));
    let was_just_opened = session.needs_focus;
    let has_focus = ui.memory(|m| m.has_focus(editor_id));

    let mut outcome = InlineTextOutcome::Continue;
    let mut session_selection_mutated = false;
    if !was_just_opened && (has_focus || state.inline_symbol_popover_open) {
        session_selection_mutated = route_inline_ime_and_clipboard_events(ui, session);
        let key = |mods: egui::Modifiers, k: egui::Key| crate::egui_shell::ui_kit::consume_key_if(ui, true, mods, k);
        if key(egui::Modifiers::NONE, egui::Key::Escape) {
            if state.inline_symbol_popover_open {
                state.inline_symbol_popover_open = false;
            } else {
                outcome = session.handle_key(InlineTextKey::Escape, InlineTextModifiers::default());
            }
        } else if key(egui::Modifiers::NONE, egui::Key::Enter) {
            outcome = session.handle_key(InlineTextKey::Enter, InlineTextModifiers::default());
        } else if key(egui::Modifiers::COMMAND, egui::Key::Enter) {
            outcome = session.handle_key(InlineTextKey::Enter, InlineTextModifiers { command: true, ..Default::default() });
        } else if key(egui::Modifiers::COMMAND, egui::Key::A) {
            outcome = session.handle_key(InlineTextKey::Char('a'), InlineTextModifiers { command: true, ..Default::default() });
            session_selection_mutated = true;
        } else if key(egui::Modifiers::COMMAND, egui::Key::B) {
            outcome = session.handle_key(InlineTextKey::Char('b'), InlineTextModifiers { command: true, ..Default::default() });
        } else if key(egui::Modifiers::COMMAND, egui::Key::I) {
            outcome = session.handle_key(InlineTextKey::Char('i'), InlineTextModifiers { command: true, ..Default::default() });
        } else if key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Equals)
            || key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Plus)
            || key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Period)
        {
            outcome = session.handle_key(InlineTextKey::Char('='), InlineTextModifiers { command: true, shift: true, alt: false });
        } else if key(egui::Modifiers::COMMAND, egui::Key::Equals) || key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Comma) {
            outcome = session.handle_key(InlineTextKey::Char('='), InlineTextModifiers { command: true, shift: false, alt: false });
        }
    }

    let m = ov.tokens.metrics;
    let btn_side = m.min_toolbar_target_pt;
    let strip_pad = m.space_xs;
    #[allow(clippy::cast_possible_truncation)]
    let strip_pad_i8 = strip_pad as i8;
    let btn_radius = nested_corner_radius(m.radius_lg, strip_pad, ov.tokens);

    let (strip_rect, strip_above) = compute_strip_rect(ov, edit_rect);
    let mut strip_clicked = false;
    let mut strip_hovered = false;

    if strip_rect.is_positive() {
        if ui.rect_contains_pointer(strip_rect) {
            if ui.input(|i| i.pointer.any_released()) {
                strip_clicked = true;
            } else if ui.input(|i| i.pointer.any_down()) {
                strip_hovered = true;
            }
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip_rect), |ui| {
            show_float_frame(ui, ov.tokens, egui::Margin::same(strip_pad_i8), CornerRadius::same(m.radius_lg), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = m.space_xxs;

                    for ctrl in INLINE_FORMAT_CONTROLS {
                        let active = session.has_style(ctrl.toggle);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(btn_side), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = resp.hovered();
                        let pressed = resp.is_pointer_button_down_on();
                        paint_toggle_cell_chrome(ui, rect, ov.tokens, btn_radius, hovered, pressed, active);

                        match ctrl.glyph {
                            InlineFormatGlyph::Icon(icon_id) => {
                                let fg = if active { ov.tokens.selected_accent_text() } else { ov.tokens.icon };
                                paint_icon_at(ui.painter(), rect.center(), ICON_INLINE_PT, icon_id, IconWeight::Toolbar, fg);
                            }
                            InlineFormatGlyph::Superscript => {
                                let fg = if active { ov.tokens.selected_accent_text() } else { ov.tokens.text_primary };
                                paint_script_glyph(ui, rect, ov.tokens, true, fg);
                            }
                            InlineFormatGlyph::Subscript => {
                                let fg = if active { ov.tokens.selected_accent_text() } else { ov.tokens.text_primary };
                                paint_script_glyph(ui, rect, ov.tokens, false, fg);
                            }
                        }

                        let shortcut_str = format_shortcut_for_platform(ctrl.shortcut);
                        let resp = show_tooltip_with_mode(
                            &resp,
                            ov.tokens,
                            TooltipSpec { title: ctrl.label, shortcut: Some(&shortcut_str), summary: None, disabled_reason: None },
                            TooltipMode::ModalAlwaysOpen,
                        );
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, ctrl.label));
                        meta.record_response(
                            ui,
                            &resp,
                            FrameInspectEntryInput {
                                widget_id: ctrl.widget_id,
                                role: "button",
                                label: ctrl.label,
                                command_id: None,
                                value: Some(json!({ "active": active })),
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::FloatingOverlay,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                        if resp.clicked() {
                            let _ = session.toggle_style(ctrl.toggle);
                            strip_clicked = true;
                        } else if hovered || pressed {
                            strip_hovered = true;
                        }
                    }

                    // Quiet vertical divider separating style toggles from symbol insertion (V4.3, V6.7).
                    let div_w = (m.space_md - 2.0 * m.space_xxs).max(m.space_xxs);
                    let (div_rect, _) = ui.allocate_exact_size(vec2(div_w, btn_side), Sense::hover());
                    paint_vline_snapped(
                        ui.painter(),
                        div_rect.center().x,
                        div_rect.top() + m.space_xs,
                        div_rect.bottom() - m.space_xs,
                        Stroke::new(m.stroke_thin_pt, ov.tokens.divider),
                    );

                    // Scientific symbol quick-insert popover trigger (Ω).
                    let sym_open = state.inline_symbol_popover_open;
                    let (sym_rect, sym_resp) = ui.allocate_exact_size(Vec2::splat(btn_side), Sense::click());
                    let sym_resp = sym_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let sym_hovered = sym_resp.hovered();
                    let sym_pressed = sym_resp.is_pointer_button_down_on();
                    paint_toggle_cell_chrome(ui, sym_rect, ov.tokens, btn_radius, sym_hovered, sym_pressed, sym_open);
                    let sym_fg = if sym_open { ov.tokens.selected_accent_text() } else { ov.tokens.text_primary };
                    paint_centered_glyph(ui, sym_rect, "Ω", m.font_ui_title_pt, sym_fg);

                    let sym_resp = show_tooltip_with_mode(
                        &sym_resp,
                        ov.tokens,
                        TooltipSpec {
                            title: "Insert Scientific Symbol",
                            shortcut: None,
                            summary: Some("Greek letters, math operators, and powers"),
                            disabled_reason: None,
                        },
                        TooltipMode::ModalAlwaysOpen,
                    );
                    sym_resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sym_open, "Insert Scientific Symbol"));
                    meta.record_response(
                        ui,
                        &sym_resp,
                        FrameInspectEntryInput {
                            widget_id: "canvas.inline_text.symbols",
                            role: "button",
                            label: "Insert Scientific Symbol",
                            command_id: None,
                            value: Some(json!({ "open": sym_open })),
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::FloatingOverlay,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if sym_resp.clicked() {
                        state.inline_symbol_popover_open = !state.inline_symbol_popover_open;
                        strip_clicked = true;
                    } else if sym_hovered || sym_pressed {
                        strip_hovered = true;
                    }
                });
            });
        });
    }

    // Tier-2 floating scientific symbol quick-insert grid (ghost cells, V3.3, V3.6, V4.10).
    if state.inline_symbol_popover_open {
        let pop_rect = compute_symbol_popover_rect(ov, edit_rect, strip_rect, strip_above);
        if pop_rect.is_positive() {
            if ui.rect_contains_pointer(pop_rect) {
                if ui.input(|i| i.pointer.any_released()) {
                    strip_clicked = true;
                } else if ui.input(|i| i.pointer.any_down()) {
                    strip_hovered = true;
                }
            }
            #[allow(clippy::cast_possible_truncation)]
            let pop_pad_i8 = m.space_md as i8;
            let cell_radius = CornerRadius::same(m.radius_md);
            ui.scope_builder(egui::UiBuilder::new().max_rect(pop_rect), |ui| {
                show_float_frame(ui, ov.tokens, egui::Margin::same(pop_pad_i8), CornerRadius::same(m.radius_lg), |ui| {
                    ui.spacing_mut().item_spacing = vec2(m.space_xs, m.space_xs);
                    for row in SCIENTIFIC_QUICK_SYMBOLS.chunks(SYMBOL_GRID_COLS) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = m.space_xs;
                            for &(glyph, slug, a11y_label) in row {
                                let (cell_rect, btn) = ui.allocate_exact_size(Vec2::splat(btn_side), Sense::click());
                                let btn = btn.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let hovered = btn.hovered();
                                let pressed = btn.is_pointer_button_down_on();
                                paint_interactive_chrome(
                                    ui,
                                    cell_rect,
                                    ov.tokens,
                                    InteractiveChromeSpec {
                                        radius: cell_radius,
                                        base_bg: Color32::TRANSPARENT,
                                        base_border: None,
                                        hovered,
                                        selected: false,
                                        pressed,
                                        enabled: true,
                                    },
                                );
                                let fg = if hovered || pressed { ov.tokens.text_strong } else { ov.tokens.text_primary };
                                paint_centered_glyph(ui, cell_rect, glyph, m.font_ui_title_pt, fg);

                                let btn = show_tooltip_with_mode(&btn, ov.tokens, TooltipSpec::new(a11y_label), TooltipMode::ModalAlwaysOpen);
                                btn.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, a11y_label));
                                let wid = format!("canvas.inline_text.symbol.{slug}");
                                meta.record_response(
                                    ui,
                                    &btn,
                                    FrameInspectEntryInput {
                                        widget_id: &wid,
                                        role: "button",
                                        label: a11y_label,
                                        command_id: None,
                                        value: Some(json!({ "symbol": glyph })),
                                        enabled: true,
                                        disabled_reason: None,
                                        z_layer: ZLayer::FloatingOverlay,
                                        ellipsized: false,
                                        full_label: None,
                                    },
                                );
                                if btn.clicked() {
                                    session.insert_text(glyph);
                                    state.inline_symbol_popover_open = false;
                                    strip_clicked = true;
                                    session_selection_mutated = true;
                                } else if hovered || pressed {
                                    strip_hovered = true;
                                }
                            }
                        });
                    }
                });
            });
        }
    }

    let edit_radius = CornerRadius::same(m.radius_sm);
    paint_rect_snapped(ov.painter, edit_rect, edit_radius, ov.tokens.input_bg, Stroke::NONE, StrokeKind::Inside);
    paint_focus_ring_snapped(ov.painter, edit_rect, edit_radius, ov.tokens);

    let pad_x = m.space_xs;
    let inner = edit_rect.shrink2(vec2(pad_x, pad_x * 0.5));
    let composing = session.preedit_text.as_deref().is_some_and(|s| !s.is_empty());
    let mut display_buf = session.display_plain_text();
    let output = ui
        .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner);
            let widget = if session.multiline {
                crate::egui_shell::ui_kit::multiline_text_edit(&mut display_buf)
            } else {
                crate::egui_shell::ui_kit::singleline_text_edit(&mut display_buf)
            }
            .id(editor_id)
            .frame(egui::Frame::NONE)
            .clip_text(true)
            .text_color(ov.tokens.text_primary)
            .desired_width(inner.width().max(12.0));
            widget.show(ui)
        })
        .inner;

    let keep_open_for_toolbar = ov.preserve_inline_text_session || intents.has_pending_text_style_command();

    if !composing && output.response.changed() {
        session.sync_plain_text(&display_buf);
    }
    if !was_just_opened
        && !composing
        && !keep_open_for_toolbar
        && !session_selection_mutated
        && let Some(cc_range) = output.state.cursor.char_range()
    {
        session.set_selection_chars(cc_range.secondary.index.into(), cc_range.primary.index.into());
    }

    let a11y_label = session.target.accessible_label();
    output.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, a11y_label));
    meta.record_response(
        ui,
        &output.response,
        FrameInspectEntryInput {
            widget_id: "canvas.inline_text.editor",
            role: "textbox",
            label: a11y_label,
            command_id: None,
            value: Some(json!({ "markup": session.serialized_markup(), "composing": composing })),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::FloatingOverlay,
            ellipsized: false,
            full_label: None,
        },
    );

    if session.needs_focus || strip_clicked || session_selection_mutated {
        output.response.request_focus();
        let (anchor_chars, caret_chars) = session.selection_chars();
        let mut te_state = output.state;
        te_state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(anchor_chars), egui::text::CCursor::new(caret_chars))));
        te_state.store(ui.ctx(), output.response.id);
        session.needs_focus = false;
        ui.ctx().request_repaint();
    }

    match outcome {
        InlineTextOutcome::Cancel => {
            ui.memory_mut(|m| m.surrender_focus(editor_id));
            state.inline_text_session = None;
            state.inline_symbol_popover_open = false;
            ui.ctx().request_repaint();
        }
        InlineTextOutcome::Commit => {
            ui.memory_mut(|m| m.surrender_focus(editor_id));
            state.inline_symbol_popover_open = false;
            if let Some(finished) = state.inline_text_session.take()
                && let Some(intent) = finished.commit_intent(Some(gs))
            {
                intents.push_engine(intent.command_id, intent.params);
            }
            ui.ctx().request_repaint();
        }
        InlineTextOutcome::Continue => {
            if !was_just_opened
                && !strip_clicked
                && !strip_hovered
                && !state.inline_symbol_popover_open
                && !keep_open_for_toolbar
                && (output.response.lost_focus() || !output.response.has_focus())
            {
                if let Some(finished) = state.inline_text_session.take()
                    && let Some(intent) = finished.commit_intent(Some(gs))
                {
                    intents.push_engine(intent.command_id, intent.params);
                }
                ui.ctx().request_repaint();
            }
        }
    }
}
