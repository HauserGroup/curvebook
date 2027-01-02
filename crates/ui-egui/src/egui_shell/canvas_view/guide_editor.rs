//! Double-click ruler guide position editor popover (parsing `mm`/`in`/`pt` via `unit_expr`
//! under both `dot_comma` and `comma_semicolon` locales per `docs/pitfalls.md` #17).

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use curvebook_tools::canvas::PhysicalUnit;
use curvebook_tools::guides::{SnapOrientation, UserGuide};
use curvebook_tools::unit_expr::{DecimalLocale, DimensionUnit, UnitExprOptions, eval_dimension_pt};
use egui::{CornerRadius, Id, Order, Pos2, Rect, Stroke, pos2};

use crate::UiApp;

use super::CanvasViewEguiState;
use super::distance_guides::resolve_distance_unit;
use super::layout_hud::{UserGuidesInput, round_tenth_pt};

/// Active inline coordinate editor popover for a double-clicked session-only ruler guide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserGuideEditState {
    pub sheet_id: SheetId,
    pub guide_index: usize,
    pub draft_text: String,
    pub just_opened: bool,
}

const fn physical_to_dimension_unit(unit: PhysicalUnit) -> DimensionUnit {
    match unit {
        PhysicalUnit::Points => DimensionUnit::Points,
        PhysicalUnit::Millimeters => DimensionUnit::Millimeters,
        PhysicalUnit::Inches => DimensionUnit::Inches,
    }
}

const fn physical_suffix(unit: PhysicalUnit) -> &'static str {
    match unit {
        PhysicalUnit::Points => "pt",
        PhysicalUnit::Millimeters => "mm",
        PhysicalUnit::Inches => "in",
    }
}

const fn physical_decimals(unit: PhysicalUnit) -> usize {
    match unit {
        PhysicalUnit::Points | PhysicalUnit::Millimeters => 1,
        PhysicalUnit::Inches => 2,
    }
}

/// Format a ruler guide coordinate in `unit` matching the active locale's decimal separator
/// (`docs/pitfalls.md` #17).
#[must_use]
pub(super) fn format_guide_position_draft(pos_pt: f64, unit: PhysicalUnit, decimal_separator: char) -> String {
    let val = if pos_pt.is_finite() { unit.from_points(pos_pt) } else { 0.0 };
    let decimals = physical_decimals(unit);
    let mut num = format!("{val:.decimals$}");
    if decimal_separator == ',' {
        num = num.replace('.', ",");
    }
    format!("{num} {}", physical_suffix(unit))
}

/// Parse a user-entered ruler guide position string into canonical document points using
/// `curvebook_tools::unit_expr`, honoring both `dot_comma` and `comma_semicolon` locales.
#[must_use]
pub(super) fn parse_guide_position_pt(raw: &str, default_unit: PhysicalUnit, decimal_separator: char) -> Option<f64> {
    let locale = if decimal_separator == ',' { DecimalLocale::CommaSemicolon } else { DecimalLocale::DotComma };
    eval_dimension_pt(raw, UnitExprOptions { locale, default_unit: physical_to_dimension_unit(default_unit), dpi: 96.0 })
        .ok()
        .filter(|v| v.is_finite())
}

/// Open the anchored ruler guide position editor pre-filled in active ruler units.
pub(super) fn open_user_guide_editor(
    ctx: &egui::Context,
    app: &UiApp,
    sheet_id: &SheetId,
    guide_index: usize,
    guide: UserGuide,
    state: &mut CanvasViewEguiState,
) {
    let unit = resolve_distance_unit(ctx, app.canvas_dialogs.ruler_unit);
    let draft_text = format_guide_position_draft(guide.pos_pt, unit, app.locale_preset.decimal_separator);
    state.editing_user_guide = Some(UserGuideEditState { sheet_id: sheet_id.clone(), guide_index, draft_text, just_opened: true });
    ctx.request_repaint();
}

/// Render the anchored coordinate editor popover for a double-clicked user guide.
pub(super) fn render_user_guide_position_popover(ui: &mut egui::Ui, app: &UiApp, input: &UserGuidesInput<'_>, state: &mut CanvasViewEguiState) {
    let Some(edit_sheet_id) = state.editing_user_guide.as_ref().map(|e| e.sheet_id.clone()) else {
        return;
    };
    if !input.enabled || edit_sheet_id != *input.sheet_id {
        if !input.enabled {
            state.editing_user_guide = None;
        }
        return;
    }
    let guide_idx = match state.editing_user_guide.as_ref() {
        Some(e) => e.guide_index,
        None => return,
    };
    let Some(guide) = state.user_guides.get(input.sheet_id).and_then(|v| v.get(guide_idx)).copied() else {
        state.editing_user_guide = None;
        return;
    };

    let sx = (input.paper_rect.width() / input.scene_size_pt.0.max(1.0)).max(1e-4);
    let sy = (input.paper_rect.height() / input.scene_size_pt.1.max(1.0)).max(1e-4);
    let raw_anchor = match guide.orientation {
        SnapOrientation::Vertical => pos2(input.paper_rect.left() + (guide.pos_pt as f32) * sx + 6.0, input.mat_rect.top() + 12.0),
        SnapOrientation::Horizontal => pos2(input.mat_rect.left() + 12.0, input.paper_rect.top() + (guide.pos_pt as f32) * sy + 6.0),
    };
    let pop_w = 148.0_f32;
    let pop_h = 32.0_f32;
    let max_x = (input.mat_rect.right() - pop_w - 4.0).max(input.mat_rect.left() + 4.0);
    let max_y = (input.mat_rect.bottom() - pop_h - 4.0).max(input.mat_rect.top() + 4.0);
    let anchor = pos2(raw_anchor.x.clamp_or_lo(input.mat_rect.left() + 4.0, max_x), raw_anchor.y.clamp_or_lo(input.mat_rect.top() + 4.0, max_y));

    let area_id = Id::unique(("canvas_user_guide_editor_area", input.is_secondary_split, input.sheet_id.as_str(), guide_idx));
    let edit_id = Id::unique(("canvas_user_guide_editor_input", input.is_secondary_split, input.sheet_id.as_str(), guide_idx));
    let unit = resolve_distance_unit(ui.ctx(), app.canvas_dialogs.ruler_unit);
    let dec_sep = app.locale_preset.decimal_separator;
    let tokens = input.tokens;

    let mut commit_pos: Option<Option<f64>> = None; // Some(Some(pos)) = update, Some(None) = delete
    let mut cancel = false;

    let area_resp = egui::Area::new(area_id).order(Order::Foreground).fixed_pos(anchor).show(ui.ctx(), |area_ui| {
        let frame = egui::Frame::NONE
            .fill(tokens.panel_bg)
            .stroke(Stroke::new(1.0, tokens.accent))
            .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
            .inner_margin(egui::Margin::symmetric(6, 4));
        frame.show(area_ui, |f_ui| {
            f_ui.horizontal(|row| {
                let axis_lbl = match guide.orientation {
                    SnapOrientation::Vertical => "X",
                    SnapOrientation::Horizontal => "Y",
                };
                row.label(egui::RichText::new(axis_lbl).small().color(tokens.text_muted));
                let Some(edit) = state.editing_user_guide.as_mut() else { return };
                let was_just_opened = edit.just_opened;
                let esc = !was_just_opened && crate::egui_shell::ui_kit::consume_key_if(row, true, egui::Modifiers::NONE, egui::Key::Escape);
                let enter = !was_just_opened && crate::egui_shell::ui_kit::consume_key_if(row, true, egui::Modifiers::NONE, egui::Key::Enter);
                let te_resp = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |in_ui| {
                    in_ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut edit.draft_text)
                            .id(edit_id)
                            .desired_width(82.0)
                            .text_color(tokens.text_primary),
                    )
                });
                if was_just_opened {
                    te_resp.request_focus();
                    if !row.ctx().will_discard() {
                        edit.just_opened = false;
                    }
                    row.ctx().request_repaint();
                }
                let del_resp = row.small_button("×");
                if del_resp.clicked() {
                    commit_pos = Some(None);
                } else if esc {
                    cancel = true;
                } else if enter {
                    let trimmed = edit.draft_text.trim();
                    if trimmed.is_empty() {
                        commit_pos = Some(None);
                    } else if let Some(parsed_pt) = parse_guide_position_pt(trimmed, unit, dec_sep) {
                        let max_span = match guide.orientation {
                            SnapOrientation::Vertical => f64::from(input.scene_size_pt.0.max(1.0)),
                            SnapOrientation::Horizontal => f64::from(input.scene_size_pt.1.max(1.0)),
                        };
                        commit_pos = Some(Some(round_tenth_pt(parsed_pt.clamp_or_lo(0.0, max_span))));
                    }
                } else if !was_just_opened && te_resp.lost_focus() {
                    cancel = true;
                }
            });
        });
    });

    let clicked_outside = !state.editing_user_guide.as_ref().is_some_and(|e| e.just_opened)
        && ui.input(|i| i.pointer.any_pressed())
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p: Pos2| !Rect::from_min_size(area_resp.response.rect.min, area_resp.response.rect.size()).contains(p));
    if clicked_outside {
        cancel = true;
    }

    if let Some(action) = commit_pos {
        ui.memory_mut(|m| m.surrender_focus(edit_id));
        state.editing_user_guide = None;
        if let Some(list) = state.user_guides.get_mut(input.sheet_id) {
            match action {
                Some(next_pt) => {
                    if let Some(entry) = list.get_mut(guide_idx) {
                        entry.pos_pt = next_pt;
                    }
                }
                None => {
                    let _ = list.try_remove(guide_idx);
                }
            }
        }
        ui.ctx().request_repaint();
    } else if cancel {
        ui.memory_mut(|m| m.surrender_focus(edit_id));
        state.editing_user_guide = None;
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::SheetId;
    use curvebook_tools::canvas::PhysicalUnit;
    use curvebook_tools::guides::{SnapOrientation, UserGuide};
    use egui::{Pos2, Rect, vec2};

    use super::*;
    use crate::egui_shell::Tokens;

    #[test]
    fn guide_position_formatting_and_parsing_honor_dot_and_comma_locales() {
        // Dot-comma locale
        let draft_mm = format_guide_position_draft(72.0, PhysicalUnit::Millimeters, '.');
        assert_eq!(draft_mm, "25.4 mm");
        let pt = parse_guide_position_pt("85 mm", PhysicalUnit::Points, '.').expect("85 mm");
        assert!((pt - 85.0 * 72.0 / 25.4).abs() < 1e-6);
        let pt_in = parse_guide_position_pt("2.5 in", PhysicalUnit::Millimeters, '.').expect("2.5 in");
        assert!((pt_in - 180.0).abs() < 1e-6);

        // Comma-semicolon locale (Pitfall #17: comma is decimal separator, not 1000x corruption)
        let draft_de = format_guide_position_draft(72.0, PhysicalUnit::Millimeters, ',');
        assert_eq!(draft_de, "25,4 mm");
        let pt_de = parse_guide_position_pt("25,4", PhysicalUnit::Millimeters, ',').expect("25,4 mm");
        assert!((pt_de - 72.0).abs() < 1e-3);
        let pt_in_de = parse_guide_position_pt("1,5 in", PhysicalUnit::Points, ',').expect("1,5 in");
        assert!((pt_in_de - 108.0).abs() < 1e-6);
    }

    #[test]
    fn guide_editor_popover_commits_on_enter_cancels_on_escape_and_removes_on_empty() {
        let ctx = egui::Context::default();
        let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
        let app = UiApp::new();
        let sid = SheetId::from("lay-guide-test");
        let mut state = CanvasViewEguiState::default();
        state.user_guides.insert(sid.clone(), vec![UserGuide { orientation: SnapOrientation::Vertical, pos_pt: 50.0 }]);

        let run = |events: Vec<egui::Event>, st: &mut CanvasViewEguiState| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let painter = ui.painter().clone();
                    let input = UserGuidesInput {
                        painter: &painter,
                        sheet_id: &sid,
                        mat_rect: Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0)),
                        paper_rect: Rect::from_min_size(pos2(20.0, 20.0), vec2(400.0, 300.0)),
                        scene_size_pt: (400.0, 300.0),
                        enabled: true,
                        is_secondary_split: false,
                        tokens: &tokens,
                    };
                    render_user_guide_position_popover(ui, &app, &input, st);
                },
            );
            out.textures_delta.clear();
        };

        // Open, warm focus frame, then press Escape -> cancels without mutating.
        open_user_guide_editor(&ctx, &app, &sid, 0, UserGuide { orientation: SnapOrientation::Vertical, pos_pt: 50.0 }, &mut state);
        run(Vec::new(), &mut state);
        assert!(state.editing_user_guide.is_some());
        run(
            vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            &mut state,
        );
        assert!(state.editing_user_guide.is_none());
        assert_eq!(state.user_guides.get(&sid).and_then(|v| v.first()).map(|g| g.pos_pt), Some(50.0));

        // Open, set draft to "2 in" (144 pt), press Enter -> updates guide to 144.0 pt.
        open_user_guide_editor(&ctx, &app, &sid, 0, UserGuide { orientation: SnapOrientation::Vertical, pos_pt: 50.0 }, &mut state);
        run(Vec::new(), &mut state);
        if let Some(e) = state.editing_user_guide.as_mut() {
            e.draft_text = String::from("2 in");
        }
        run(
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            &mut state,
        );
        assert!(state.editing_user_guide.is_none());
        assert_eq!(state.user_guides.get(&sid).and_then(|v| v.first()).map(|g| g.pos_pt), Some(144.0));

        // Open, clear draft to empty, press Enter -> removes guide.
        open_user_guide_editor(&ctx, &app, &sid, 0, UserGuide { orientation: SnapOrientation::Vertical, pos_pt: 144.0 }, &mut state);
        run(Vec::new(), &mut state);
        if let Some(e) = state.editing_user_guide.as_mut() {
            e.draft_text.clear();
        }
        run(
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            &mut state,
        );
        assert!(state.editing_user_guide.is_none());
        assert!(state.user_guides.get(&sid).is_some_and(Vec::is_empty));
    }
}
