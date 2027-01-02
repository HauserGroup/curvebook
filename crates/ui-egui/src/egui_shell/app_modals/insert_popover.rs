//! Non-blocking compact popover for inserting rows or a column into the active data table.

use curvebook_doc::{ProjectDocument, SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use egui::{Context, CornerRadius, Id, Key, Modifiers, Order, Pos2, Rect, Role, Ui, WidgetInfo};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, SegmentItem, StepperRowSpec, attach_text_input_a11y};
use super::super::ui_kit::{self, ButtonRole, TooltipSpec, egui_button, show_float_frame, show_tooltip};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens};
use super::AppModalsEguiState;

/// Ephemeral state for the compact `Insert Column or Rows` non-blocking popover.
#[derive(Debug, Clone, PartialEq)]
pub struct InsertColRowsPopoverState {
    pub sheet_id: SheetId,
    pub opened_active_sheet_id: Option<SheetId>,
    pub is_mv: bool,
    pub insert_column: bool,
    pub row_count: usize,
    pub at_row: Option<usize>,
    pub insert_rows_at_selection: bool,
    pub col_title: String,
    pub at_col: Option<usize>,
    pub insert_col_at_selection: bool,
    pub mv_role_idx: usize,
    pub anchor_rect: Option<Rect>,
}

/// Build [`InsertColRowsPopoverState`] for `sheet_id`.
#[must_use]
pub fn build_insert_col_or_rows_popover(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    default_column: bool,
    at_row: Option<usize>,
    at_col: Option<usize>,
    anchor_rect: Option<Rect>,
) -> Option<InsertColRowsPopoverState> {
    let ds = doc.data_sheet(sheet_id)?;
    let is_mv = matches!(ds.archetype, TableArchetype::MultipleVariables(_));
    let next_label = if is_mv {
        format!("Variable {}", curvebook_doc::default_column_label(ds.archetype.column_count()))
    } else {
        curvebook_doc::default_column_label(ds.archetype.column_count())
    };
    Some(InsertColRowsPopoverState {
        sheet_id: sheet_id.clone(),
        opened_active_sheet_id: doc.active_sheet_id.clone(),
        is_mv,
        insert_column: default_column,
        row_count: 1,
        at_row,
        insert_rows_at_selection: at_row.is_some(),
        col_title: next_label,
        at_col,
        insert_col_at_selection: false,
        mv_role_idx: 0,
        anchor_rect,
    })
}

fn record_popover_text_input(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    buf: &mut String,
    width: f32,
) -> egui::Response {
    let resp = ui_kit::input_border_scope(ui, tokens, |ui| ui.add(ui_kit::singleline_text_edit(buf).desired_width(width)));
    attach_text_input_a11y(ui, &resp, None, label);
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "textbox",
            label,
            command_id: None,
            value: Some(serde_json::Value::String(buf.clone())),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::DropdownMenu,
            ellipsized: false,
            full_label: None,
        },
    );
    resp
}

fn emit_insert_commit(popover: &InsertColRowsPopoverState, intents: &mut PendingUiIntents) {
    if !popover.insert_column {
        intents.push_exec(curvebook_engine::EngineCommand::TableInsertRows(curvebook_engine::cmd::table::InsertRowsParams {
            sheet_id: popover.sheet_id.as_str().to_owned(),
            at_row: popover.insert_rows_at_selection.then_some(popover.at_row).flatten(),
            count: Some(popover.row_count.max(1)),
        }));
    } else {
        let trimmed = popover.col_title.trim();
        let title = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        let at_col = popover.insert_col_at_selection.then_some(popover.at_col).flatten();
        let role = if popover.is_mv && popover.mv_role_idx > 0 {
            Some(String::from(if popover.mv_role_idx == 1 { "categorical" } else { "label" }))
        } else {
            None
        };
        intents.push_exec(curvebook_engine::EngineCommand::TableInsertColumn(curvebook_engine::cmd::table::InsertColumnParams {
            sheet_id: popover.sheet_id.as_str().to_owned(),
            at_col,
            title,
            role,
        }));
    }
}

/// Render the non-blocking `Insert Column or Rows` popover when open.
///
/// Dismisses cleanly (with zero engine commands) on `Escape`, outside click, active sheet change,
/// or when the target sheet is deleted/frozen. Blocking modals clear this popover before calling.
pub fn render_insert_col_rows_popover(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    ribbon_rect: Option<Rect>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let area_id = Id::unique("egui_shell_insert_col_rows_popover");
    let Some(mut popover) = state.insert_col_rows_popover.take() else {
        return;
    };

    let doc = app.document();
    if doc.active_sheet_id != popover.opened_active_sheet_id || doc.data_sheet(&popover.sheet_id).is_none_or(|ds| ds.frozen) {
        ui_kit::clear_popover_opener(ctx, area_id);
        return;
    }

    ui_kit::capture_popover_opener(ctx, area_id, None);

    let m = tokens.metrics;
    let screen = ctx.content_rect();
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md as i8;
    let pad_f = f32::from(pad);
    let pop_w = (screen.width() - m.space_xl).clamp_or_lo(240.0, 320.0);
    let inner_w = (pop_w - pad_f * 2.0).max(200.0);

    let min_x = screen.left() + m.space_sm;
    let max_x = (screen.right() - pop_w - m.space_sm).max(min_x);
    let (desired_x, desired_y) = if let Some(anchor) = popover.anchor_rect {
        let x = if anchor.center().x > screen.center().x {
            (anchor.right() - pop_w).clamp_or_lo(min_x, max_x)
        } else {
            anchor.left().clamp_or_lo(min_x, max_x)
        };
        let y = (anchor.bottom() + m.space_xs).max(screen.top() + m.space_sm);
        (x, y)
    } else {
        let ribbon_bottom = ribbon_rect.map_or(screen.top() + 56.0, |r| r.bottom());
        let x = (screen.center().x - pop_w * 0.5).clamp_or_lo(min_x, max_x);
        let y = (ribbon_bottom + m.space_xs).max(screen.top() + m.space_sm);
        (x, y)
    };

    let locale = normalize_locale(&app.locale);
    let insert_lbl = tr(locale, "btn.insert");

    let mut submitted = false;
    let mut enter_submitted = false;
    let mut can_commit = true;

    // popup-size-exempt: fixed-width structured insert-rows/column popover with explicit set_width and viewport-constrained placement
    let area_resp = egui::Area::new(area_id)
        .order(Order::Foreground)
        .fade_in(false)
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .constrain_to(screen.shrink(m.space_sm))
        .show(ctx, |pop_ui| {
            show_float_frame(pop_ui, tokens, egui::Margin::same(pad), CornerRadius::same(m.radius_md), |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.y = m.space_sm;

                let mut fctx = FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu);
                let mode_items = [
                    SegmentItem::new("dialog.table.insert.mode.rows", "Rows", false, !popover.insert_column),
                    SegmentItem::new("dialog.table.insert.mode.column", "Column", true, popover.insert_column),
                ];
                if let Some(next_col_mode) = fctx.segmented_row(mode_items) {
                    popover.insert_column = next_col_mode;
                }

                if !popover.insert_column {
                    let count_text = popover.row_count.to_string();
                    let step = FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).stepper_row(StepperRowSpec::new(
                        "dialog.table.insert.row_count",
                        "Rows",
                        &count_text,
                    ));
                    if step < 0 {
                        popover.row_count = popover.row_count.saturating_sub(1).clamp_or_lo(1, 500);
                    } else if step > 0 {
                        popover.row_count = popover.row_count.saturating_add(1).clamp_or_lo(1, 500);
                    }
                    if let Some(sel_r) = popover.at_row {
                        let label = format!("Insert above row {}", sel_r + 1);
                        if FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).modal_checkbox(
                            "dialog.table.insert.at_row",
                            &label,
                            popover.insert_rows_at_selection,
                            &ControlEnablement::enabled(),
                        ) {
                            popover.insert_rows_at_selection = !popover.insert_rows_at_selection;
                        }
                    }
                    can_commit = true;
                } else {
                    ui.label(egui::RichText::new("Column title (optional)").size(m.font_ui_small_pt).color(tokens.text_muted));
                    let input_resp =
                        record_popover_text_input(ui, tokens, meta, "dialog.table.insert.col_title", "Column title", &mut popover.col_title, inner_w);
                    enter_submitted = input_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if let Some(sel_c) = popover.at_col {
                        let label = format!("Insert before column {}", sel_c + 1);
                        if FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).modal_checkbox(
                            "dialog.table.insert.at_col",
                            &label,
                            popover.insert_col_at_selection,
                            &ControlEnablement::enabled(),
                        ) {
                            popover.insert_col_at_selection = !popover.insert_col_at_selection;
                        }
                    }
                    if popover.is_mv {
                        let mut role_ctx = FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu);
                        let role_items = [
                            SegmentItem::new("dialog.table.insert.role.auto", "Auto", 0usize, popover.mv_role_idx == 0),
                            SegmentItem::new("dialog.table.insert.role.cat", "Categorical", 1usize, popover.mv_role_idx == 1),
                            SegmentItem::new("dialog.table.insert.role.lbl", "Label", 2usize, popover.mv_role_idx == 2),
                        ];
                        if let Some(next_role) = role_ctx.segmented_row(role_items) {
                            popover.mv_role_idx = next_role;
                        }
                    }
                    can_commit = popover.col_title.trim().len() <= curvebook_doc::MAX_TITLE_BYTES;
                    if !can_commit {
                        ui.label(
                            egui::RichText::new(format!("Title must be <= {} bytes.", curvebook_doc::MAX_TITLE_BYTES)).small().color(tokens.error),
                        );
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r_ui| {
                    let label_text: egui::WidgetText =
                        if can_commit { egui::RichText::new(insert_lbl).color(tokens.on_accent).into() } else { insert_lbl.into() };
                    let btn = egui_button(r_ui, label_text, ButtonRole::Primary, false);
                    let disabled_reason = (!can_commit).then_some("Column title exceeds the maximum allowed length");
                    let resp = r_ui.add_enabled(can_commit, btn);
                    let resp = if let Some(reason) = disabled_reason {
                        show_tooltip(&resp, tokens, TooltipSpec::new(insert_lbl).with_disabled_reason(reason))
                    } else {
                        resp
                    };
                    meta.record_response(
                        r_ui,
                        &resp,
                        FrameInspectEntryInput {
                            widget_id: "dialog.table.insert.submit",
                            role: "button",
                            label: insert_lbl,
                            command_id: None,
                            value: None,
                            enabled: can_commit,
                            disabled_reason,
                            z_layer: ZLayer::DropdownMenu,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if resp.clicked() && can_commit {
                        submitted = true;
                    }
                });
            });
        });

    let popup_rect = area_resp.response.rect;
    area_resp.response.widget_info(|| WidgetInfo::labeled(Role::Group, true, String::from("Insert Column or Rows")));
    meta.record(FrameInspectNodeMeta {
        egui_id: area_resp.response.id,
        accesskit_id: area_resp.response.id.accesskit_id(),
        widget_id: String::from("popover.table.insert_col_rows"),
        role: String::from("group"),
        label: String::from("Insert Column or Rows"),
        command_id: None,
        value: Some(json!({ "sheet_id": popover.sheet_id.as_str(), "insert_column": popover.insert_column })),
        enabled: true,
        disabled_reason: None,
        unclipped_rect: popup_rect,
        clipped_rect: meta.viewport_rect.intersect(popup_rect),
        z_layer: ZLayer::DropdownMenu,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    if !submitted && can_commit {
        let enter_pressed = if enter_submitted {
            let _ = ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter);
            true
        } else {
            !ctx.egui_wants_keyboard_input() && ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
        };
        if enter_pressed {
            submitted = true;
        }
    }

    let esc_pressed = !submitted && ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape);
    let clicked_outside = !submitted
        && !esc_pressed
        && ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .latest_pos()
                    .or_else(|| i.pointer.interact_pos())
                    .is_some_and(|p| !popup_rect.contains(p) && popover.anchor_rect.is_none_or(|a| !a.contains(p)))
        });

    if submitted {
        emit_insert_commit(&popover, intents);
        ui_kit::clear_popover_opener(ctx, area_id);
    } else if esc_pressed {
        let _ = ui_kit::restore_popover_opener(ctx, area_id);
    } else if clicked_outside {
        ui_kit::clear_popover_opener(ctx, area_id);
    } else {
        state.insert_col_rows_popover = Some(popover);
    }
}
