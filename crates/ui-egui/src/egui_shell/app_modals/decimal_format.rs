//! Live `Change › Decimal Format` popover for Data Tables and Result Sheets.

use curvebook_doc::{AnalysisKind, PValueFormat, ProjectDocument, SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use egui::{Context, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem, StepperRowSpec};
use super::super::ui_kit::{self, centered_singleline_text_y, elided_galley, paint_rect_snapped, snap_px, snap_rect_px, snap_stroke_px};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;

/// Target state for the non-blocking live `Decimal Format` popover.
#[derive(Debug, Clone, PartialEq)]
pub struct DecimalFormatPopoverState {
    /// Toolbar button rect when opened from the ribbon; `None` falls back to top-center beneath the ribbon.
    pub anchor_rect: Option<Rect>,
    /// Active sheet at the time the popover opened, used to auto-close when switching sheets.
    pub opened_active_sheet_id: Option<SheetId>,
    /// Active sheet formatting model.
    pub kind: DecimalFormatPopoverKind,
}

impl DecimalFormatPopoverState {
    /// Return the target sheet ID owned by this popover.
    #[must_use]
    pub const fn sheet_id(&self) -> &SheetId {
        match &self.kind {
            DecimalFormatPopoverKind::DataTable { sheet_id, .. } | DecimalFormatPopoverKind::ResultSheet { sheet_id, .. } => sheet_id,
        }
    }
}

/// Sheet-specific state for [`DecimalFormatPopoverState`].
#[derive(Debug, Clone, PartialEq)]
pub enum DecimalFormatPopoverKind {
    DataTable {
        sheet_id: SheetId,
        is_xy: bool,
        column_labels: Vec<String>,
        /// Stored display precision for each dropdown target (`[All Columns, (X Column if XY), col 0, col 1, ...]`).
        target_decimals: Vec<Option<u8>>,
        selected_target: usize,
        automatic: bool,
        decimals: u8,
        /// True when columns disagree on `display_decimals` so `"All Columns"` is mixed.
        all_cols_mixed: bool,
    },
    ResultSheet {
        sheet_id: SheetId,
        supports_sig_digits: bool,
        is_nonlinear: bool,
        automatic_sig: bool,
        sig_digits: u8,
        p_value_format: PValueFormat,
        /// Exact saved significant digits on open / after last live commit.
        initial_sig_digits: Option<u8>,
        /// Exact saved P-value format on open / after last live commit.
        initial_p_value_format: PValueFormat,
        /// Remembered `(decimals, scientific_below)` for `PValueFormat::Custom` across toggle-away-and-back.
        saved_custom_p_format: (u8, Option<f64>),
    },
}

/// Typical and below-floor example P values shown beside each format choice.
const P_EXAMPLE_TYPICAL: f64 = 0.0123;
const P_EXAMPLE_TINY: f64 = 0.000_04;
const POPOVER_PREFERRED_INNER_W_PT: f32 = 344.0;

/// Build [`DecimalFormatPopoverState`] for an active Data or Result sheet.
#[must_use]
pub fn build_decimal_format_popover(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    preferred_col: Option<usize>,
    anchor_rect: Option<Rect>,
) -> Option<DecimalFormatPopoverState> {
    if let Some(ds) = doc.data_sheet(sheet_id) {
        let (is_xy, x_dec, column_labels, col_decimals): (bool, Option<u8>, Vec<String>, Vec<Option<u8>>) = match &ds.archetype {
            TableArchetype::Xy(t) => (
                true,
                t.x_display_decimals,
                t.data_sets.iter().map(|c| c.title.clone()).collect(),
                t.data_sets.iter().map(|c| c.display_decimals).collect(),
            ),
            TableArchetype::Column(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::Grouped(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::Contingency(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::PartsOfWhole(t) => {
                (false, None, t.data_sets.iter().map(|c| c.title.clone()).collect(), t.data_sets.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::Survival(t) => {
                (false, None, t.cohorts.iter().map(|c| c.title.clone()).collect(), t.cohorts.iter().map(|c| c.display_decimals).collect())
            }
            TableArchetype::MultipleVariables(t) => {
                (false, None, t.variables.iter().map(|v| v.title.clone()).collect(), t.variables.iter().map(|v| v.display_decimals).collect())
            }
            TableArchetype::Nested(_) => return None,
        };
        let (all_cols_dec, all_cols_mixed) = {
            let mut iter = is_xy.then_some(x_dec).into_iter().chain(col_decimals.iter().copied());
            match iter.next() {
                Some(first) if iter.all(|d| d == first) => (first, false),
                Some(_) => (None, true),
                None => (None, false),
            }
        };
        let mut target_decimals = Vec::with_capacity(1 + usize::from(is_xy) + col_decimals.len());
        target_decimals.push(all_cols_dec);
        if is_xy {
            target_decimals.push(x_dec);
        }
        target_decimals.extend(col_decimals);

        let selected_target = match preferred_col {
            Some(c) if c < column_labels.len() => usize::from(is_xy) + 1 + c,
            _ => 0,
        };
        let current_dec = target_decimals.get(selected_target).copied().flatten();
        return Some(DecimalFormatPopoverState {
            anchor_rect,
            opened_active_sheet_id: doc.active_sheet_id.clone(),
            kind: DecimalFormatPopoverKind::DataTable {
                sheet_id: sheet_id.clone(),
                is_xy,
                column_labels,
                target_decimals,
                selected_target,
                automatic: current_dec.is_none(),
                decimals: current_dec.unwrap_or(3),
                all_cols_mixed,
            },
        });
    }

    if let Some(rs) = doc.result_sheet(sheet_id) {
        let is_nonlinear = matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_));
        let is_descriptive = matches!(rs.analysis.kind, AnalysisKind::DescriptiveStats(_));
        let current_sig = rs.analysis.kind.output_significant_digits();
        let saved_custom_p_format = match rs.analysis.p_value_format {
            PValueFormat::Custom { decimals, scientific_below } => (decimals, scientific_below),
            _ => (4, None),
        };
        return Some(DecimalFormatPopoverState {
            anchor_rect,
            opened_active_sheet_id: doc.active_sheet_id.clone(),
            kind: DecimalFormatPopoverKind::ResultSheet {
                sheet_id: sheet_id.clone(),
                supports_sig_digits: is_nonlinear || is_descriptive,
                is_nonlinear,
                automatic_sig: current_sig.is_none(),
                sig_digits: current_sig.unwrap_or(4),
                p_value_format: rs.analysis.p_value_format,
                initial_sig_digits: current_sig,
                initial_p_value_format: rs.analysis.p_value_format,
                saved_custom_p_format,
            },
        });
    }
    None
}

/// Render the non-blocking live `Decimal Format` popover on [`ZLayer::DropdownMenu`].
pub fn render_decimal_format_popover(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    top_chrome_bottom_y: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(mut popover) = state.decimal_format_popover.take() else {
        return;
    };
    let locale = normalize_locale(&app.locale);
    let m = tokens.metrics;
    let screen = ctx.content_rect();
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md as i8;
    let pad_f = f32::from(pad);
    let inner_w = POPOVER_PREFERRED_INNER_W_PT.min((screen.width() - m.space_xl - pad_f * 2.0).max(220.0));
    let popup_w = inner_w + pad_f * 2.0;

    let min_x = screen.left() + m.space_xs;
    let max_x = (screen.right() - popup_w - m.space_xs).max(min_x);
    let min_y = screen.top() + m.space_xs;
    let max_y = (screen.bottom() - 80.0).max(min_y);
    let (desired_x, desired_y) = if let Some(anchor) = popover.anchor_rect {
        let x = if anchor.center().x > screen.center().x {
            (anchor.right() - popup_w).clamp_or_lo(min_x, max_x)
        } else {
            anchor.left().clamp_or_lo(min_x, max_x)
        };
        let y = (anchor.bottom() + m.space_xs).clamp_or_lo(min_y, max_y);
        (x, y)
    } else {
        let x = (screen.center().x - popup_w * 0.5).clamp_or_lo(min_x, max_x);
        let y = (top_chrome_bottom_y + m.space_xs).clamp_or_lo(min_y, max_y);
        (x, y)
    };

    let area_id = Id::unique("egui_shell.decimal_format_popover");
    let mut dropdown_popup_rect: Option<Rect> = None;
    let mut dropdown_interacted = false;

    let area_resp = egui::Area::new(area_id)
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .order(Order::Foreground)
        .fade_in(false)
        .show(ctx, |ui| {
            ui_kit::show_elevated_frame(
                ui,
                tokens,
                egui::Margin::same(pad),
                CornerRadius::same(m.radius_md),
                ui_kit::float_edge_color(tokens),
                tokens.elevation_float,
                |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    let (dd_rect, dd_used) = render_decimal_format_body(ui, tokens, meta, locale, &mut popover.kind, intents);
                    dropdown_popup_rect = dd_rect;
                    dropdown_interacted = dd_used;
                },
            );
        });

    let popup_rect = area_resp.response.rect;
    let title = tr(locale, "dialog.decimal_format.title");
    let ak_title = title.to_owned();
    area_resp.response.widget_info(move || WidgetInfo::labeled(egui::Role::Group, true, ak_title.clone()));
    meta.record(FrameInspectNodeMeta {
        egui_id: area_resp.response.id,
        accesskit_id: area_resp.response.id.accesskit_id(),
        widget_id: String::from("dialog.table.decimal_format"),
        role: String::from("group"),
        label: title.to_owned(),
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect: popup_rect,
        clipped_rect: meta.viewport_rect.intersect(popup_rect),
        z_layer: ZLayer::DropdownMenu,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    let esc_pressed = ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape);
    let clicked_outside = !dropdown_interacted
        && ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()).is_some_and(|p| {
                    !popup_rect.contains(p)
                        && !popover.anchor_rect.is_some_and(|a| a.contains(p))
                        && !dropdown_popup_rect.is_some_and(|r| r.contains(p))
                })
        });

    if esc_pressed || clicked_outside {
        intents.push(UiIntent::CloseDecimalFormatPopover);
    } else {
        state.decimal_format_popover = Some(popover);
    }
}

fn render_decimal_format_body(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    kind: &mut DecimalFormatPopoverKind,
    intents: &mut PendingUiIntents,
) -> (Option<Rect>, bool) {
    match kind {
        DecimalFormatPopoverKind::DataTable { .. } => render_data_table_body(ui, tokens, meta, locale, kind, intents),
        DecimalFormatPopoverKind::ResultSheet { .. } => {
            render_result_sheet_body(ui, tokens, meta, locale, kind, intents);
            (None, false)
        }
    }
}

fn render_data_table_body(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    kind: &mut DecimalFormatPopoverKind,
    intents: &mut PendingUiIntents,
) -> (Option<Rect>, bool) {
    let DecimalFormatPopoverKind::DataTable {
        sheet_id,
        is_xy,
        column_labels,
        target_decimals,
        selected_target,
        automatic,
        decimals,
        all_cols_mixed,
    } = kind
    else {
        return (None, false);
    };
    let mut choices: Vec<String> = vec![String::from("All Columns")];
    if *is_xy {
        choices.push(String::from("X Column"));
    }
    for (idx, lbl) in column_labels.iter().enumerate() {
        let text = if lbl.trim().is_empty() { curvebook_doc::default_column_label(idx) } else { lbl.clone() };
        choices.push(text);
    }
    FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).section_title(tr(locale, "dialog.decimal_format.title"));
    ui.add_space(tokens.metrics.space_xxs);
    ui.label("Target column:");
    let prev_target = *selected_target;
    let cur_lbl = choices.get(*selected_target).map_or("All Columns", String::as_str).to_owned();
    let dd_value = cur_lbl.clone();
    let mut picked_col = false;
    let dd = crate::egui_shell::widgets::dropdown("dialog.table.decimal_format.col", cur_lbl).emphasized_border(true).show_ui(ui, |ui| {
        for (i, ch) in choices.iter().enumerate() {
            if ui
                .add(crate::egui_shell::ui_kit::egui_button(ui, ch, crate::egui_shell::ui_kit::ButtonRole::Toggle, *selected_target == i))
                .clicked()
            {
                *selected_target = i;
                picked_col = true;
            }
        }
    });
    let dd_popup_rect = dd.popup_response.as_ref().map(|r| r.rect);
    FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).record_visible(
        &dd.response,
        FrameInspectEntryInput {
            widget_id: "dialog.table.decimal_format.col",
            role: "combobox",
            label: "Target column",
            command_id: None,
            value: Some(json!(dd_value)),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::DropdownMenu,
            ellipsized: false,
            full_label: None,
        },
    );
    if *selected_target != prev_target {
        let next_dec = target_decimals.get(*selected_target).copied().flatten();
        *automatic = next_dec.is_none();
        *decimals = next_dec.unwrap_or(3);
    }
    let is_mixed_all = *selected_target == 0 && *all_cols_mixed;
    ui.add_space(6.0);
    let mut fctx = FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu);
    let mode_items = [
        RadioItem::new("dialog.table.decimal_format.auto", "Automatic", true),
        RadioItem::new("dialog.table.decimal_format.fixed", "Fixed Decimal Places", false),
    ];
    let mut changed = false;
    if let Some(next_auto) = fctx.radio_grid(mode_items, |v| !is_mixed_all && v == automatic)
        && (is_mixed_all || next_auto != *automatic)
    {
        *automatic = next_auto;
        changed = true;
    }
    if !*automatic && !is_mixed_all {
        ui.add_space(4.0);
        let dec_text = decimals.to_string();
        let step = FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).stepper_row(StepperRowSpec::new(
            "dialog.table.decimal_format.decimals",
            "Decimals (0-15)",
            &dec_text,
        ));
        let next_dec = step_u8(*decimals, step).min(15);
        if next_dec != *decimals {
            *decimals = next_dec;
            changed = true;
        }
    }
    if changed {
        let dec_val = (!*automatic).then_some(*decimals);
        let initial_dec = target_decimals.get(*selected_target).copied().flatten();
        if is_mixed_all || dec_val != initial_dec {
            emit_data_table_commit(sheet_id, *is_xy, *selected_target, dec_val, intents);
            update_target_decimals_cache(target_decimals, all_cols_mixed, *selected_target, dec_val);
        }
    }
    (dd_popup_rect, picked_col)
}

fn update_target_decimals_cache(target_decimals: &mut [Option<u8>], all_cols_mixed: &mut bool, selected_target: usize, dec_val: Option<u8>) {
    if selected_target == 0 {
        for slot in target_decimals.iter_mut() {
            *slot = dec_val;
        }
        *all_cols_mixed = false;
        return;
    }
    if let Some(slot) = target_decimals.get_mut(selected_target) {
        *slot = dec_val;
    }
    let mut rest = target_decimals.iter().skip(1).copied();
    let (all_dec, mixed) = match rest.next() {
        Some(first) if rest.all(|d| d == first) => (first, false),
        Some(_) => (None, true),
        None => (dec_val, false),
    };
    if let Some(first_slot) = target_decimals.first_mut() {
        *first_slot = all_dec;
    }
    *all_cols_mixed = mixed;
}

fn render_result_sheet_body(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    kind: &mut DecimalFormatPopoverKind,
    intents: &mut PendingUiIntents,
) {
    let DecimalFormatPopoverKind::ResultSheet {
        sheet_id,
        supports_sig_digits,
        is_nonlinear,
        automatic_sig,
        sig_digits,
        p_value_format,
        initial_sig_digits,
        initial_p_value_format,
        saved_custom_p_format,
    } = kind
    else {
        return;
    };
    if *supports_sig_digits {
        FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).section_title(tr(locale, "dialog.decimal_format.sig_digits"));
        ui.add_space(tokens.metrics.space_xxs);
        let mut fctx = FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu);
        let mut sig_interacted = false;
        if fctx.modal_radio(
            "dialog.table.decimal_format.sig_auto",
            tr(locale, "dialog.decimal_format.automatic"),
            *automatic_sig,
            &ControlEnablement::enabled(),
        ) && !*automatic_sig
        {
            *automatic_sig = true;
            sig_interacted = true;
        }
        if fctx.modal_radio(
            "dialog.table.decimal_format.sig_fixed",
            tr(locale, "dialog.decimal_format.fixed"),
            !*automatic_sig,
            &ControlEnablement::enabled(),
        ) && *automatic_sig
        {
            *automatic_sig = false;
            sig_interacted = true;
        }
        if !*automatic_sig {
            let sig_text = sig_digits.to_string();
            let step = indented_stepper(
                ui,
                tokens,
                meta,
                "dialog.table.decimal_format.sig_digits",
                tr(locale, "dialog.decimal_format.digits"),
                &sig_text,
            );
            if step != 0 {
                let next = step_u8(*sig_digits, step).clamp_or_lo(1, 15);
                if next != *sig_digits {
                    *sig_digits = next;
                    sig_interacted = true;
                }
            }
        }
        if sig_interacted {
            let next_sig = (!*automatic_sig).then_some(*sig_digits);
            if next_sig != *initial_sig_digits {
                emit_result_sheet_sig_commit(sheet_id, *is_nonlinear, next_sig, intents);
                *initial_sig_digits = next_sig;
            }
        }
        ui.add_space(tokens.metrics.space_md);
    }

    FormCtx::new(ui, tokens, meta, ZLayer::DropdownMenu).section_title(tr(locale, "dialog.decimal_format.p_format"));
    ui.add_space(tokens.metrics.space_xxs);
    let custom_choice = match *p_value_format {
        PValueFormat::Custom { decimals, scientific_below } => {
            *saved_custom_p_format = (decimals, scientific_below);
            PValueFormat::Custom { decimals, scientific_below }
        }
        _ => PValueFormat::Custom { decimals: saved_custom_p_format.0, scientific_below: saved_custom_p_format.1 },
    };
    let choices = [
        ("dialog.table.decimal_format.p_4dec", "dialog.decimal_format.p_four_decimal", PValueFormat::FourDecimal, false),
        ("dialog.table.decimal_format.p_apa", "dialog.decimal_format.p_apa", PValueFormat::Apa, false),
        ("dialog.table.decimal_format.p_nejm", "dialog.decimal_format.p_nejm", PValueFormat::Nejm, false),
        ("dialog.table.decimal_format.p_custom", "dialog.decimal_format.custom", custom_choice, true),
    ];
    let mut picked = None;
    ui.vertical(|col| {
        col.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
        for (widget_id, label_key, fmt, is_custom) in choices {
            let selected = std::mem::discriminant(&fmt) == std::mem::discriminant(p_value_format);
            let preview = if is_custom && !selected {
                None
            } else {
                Some(format!("{} \u{b7} {}", fmt.format_p(P_EXAMPLE_TYPICAL), fmt.format_p(P_EXAMPLE_TINY)))
            };
            if render_p_value_format_row(col, tokens, meta, widget_id, tr(locale, label_key), preview.as_deref(), selected, is_custom) {
                picked = Some(fmt);
            }
        }
    });
    if let Some(next) = picked
        && std::mem::discriminant(&next) != std::mem::discriminant(p_value_format)
    {
        *p_value_format = next;
        if *p_value_format != *initial_p_value_format {
            emit_result_sheet_p_commit(sheet_id, *p_value_format, intents);
            *initial_p_value_format = *p_value_format;
        }
    }
    if let PValueFormat::Custom { decimals, scientific_below } = p_value_format {
        ui.add_space(tokens.metrics.space_xxs);
        let p_text = decimals.to_string();
        let step = indented_stepper(
            ui,
            tokens,
            meta,
            "dialog.table.decimal_format.p_decimals",
            tr(locale, "dialog.decimal_format.decimal_places"),
            &p_text,
        );
        if step != 0 {
            let next = step_u8(*decimals, step).clamp_or_lo(1, 15);
            if next != *decimals {
                *decimals = next;
                *saved_custom_p_format = (*decimals, *scientific_below);
                let next_fmt = PValueFormat::Custom { decimals: *decimals, scientific_below: *scientific_below };
                if next_fmt != *initial_p_value_format {
                    emit_result_sheet_p_commit(sheet_id, next_fmt, intents);
                    *initial_p_value_format = next_fmt;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_p_value_format_row(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    preview: Option<&str>,
    selected: bool,
    record_custom_example: bool,
) -> bool {
    let m = tokens.metrics;
    let row_w = ui.available_width().max(120.0);
    let row_h = m.min_hit_target_pt.max(30.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let radius = CornerRadius::same(m.radius_sm);

    if selected {
        let border_col = if is_hc { tokens.accent } else { tokens.accent.linear_multiply(0.5) };
        paint_rect_snapped(ui.painter(), rect, radius, tokens.active_bg, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);
    } else if pressed {
        paint_rect_snapped(ui.painter(), rect, radius, tokens.pressed_bg, Stroke::NONE, StrokeKind::Inside);
    } else if hovered {
        let border = if is_hc { Stroke::new(m.stroke_thin_pt, tokens.hover_border) } else { Stroke::NONE };
        paint_rect_snapped(ui.painter(), rect, radius, tokens.hover_bg, border, StrokeKind::Inside);
    }

    let ppp = ui.painter().pixels_per_point();
    let pad_x = m.space_sm;
    let radio_r = 7.5_f32;
    let radio_box = snap_rect_px(
        Rect::from_min_size(Pos2::new(rect.left() + pad_x, rect.center().y - radio_r), Vec2::splat(radio_r * 2.0)),
        ppp,
    );
    let radio_center = Pos2::new(snap_px(radio_box.center().x, ppp), snap_px(radio_box.center().y, ppp));
    let radio_fill = if selected {
        if pressed {
            tokens.accent_pressed
        } else if hovered {
            tokens.accent_hover
        } else {
            tokens.accent_strong
        }
    } else if pressed {
        tokens.pressed_bg
    } else if hovered {
        tokens.hover_bg
    } else {
        tokens.input_bg
    };
    let radio_border = if selected {
        if hovered || pressed { tokens.accent_hover } else { tokens.accent }
    } else if hovered || pressed {
        if is_hc { tokens.text_primary } else { tokens.hover_border }
    } else {
        tokens.input_border
    };
    ui.painter().circle(radio_center, radio_r, radio_fill, Stroke::new(snap_stroke_px(m.stroke_thin_pt, ppp), radio_border));
    if selected {
        ui.painter().circle_filled(radio_center, 3.0, tokens.on_accent);
    }
    if resp.has_focus() {
        ui_kit::paint_focus_ring_snapped(ui.painter(), rect.expand(1.0), radius, tokens);
    }

    let mut right_limit = rect.right() - pad_x;
    if let Some(ex) = preview {
        let mono_font = FontId::monospace(m.font_ui_small_pt);
        let ex_galley = ui.painter().layout_no_wrap(ex.to_owned(), mono_font, tokens.text_muted);
        let ex_w = ex_galley.size().x;
        let ex_x = (rect.right() - pad_x - ex_w).max(radio_box.right() + m.space_md);
        let ex_y = centered_singleline_text_y(ui.painter(), rect, &ex_galley);
        let ex_rect = Rect::from_min_size(Pos2::new(ex_x, rect.top()), Vec2::new((rect.right() - pad_x - ex_x).max(0.0), rect.height()));
        ui.painter().with_clip_rect(ex_rect.intersect(ui.clip_rect())).galley(Pos2::new(ex_x, ex_y), ex_galley, tokens.text_muted);
        right_limit = (ex_x - m.space_sm).max(radio_box.right() + m.space_sm);

        if record_custom_example {
            let ex_id = ui.scope_id().with("p_custom_example");
            meta.record(FrameInspectNodeMeta {
                egui_id: ex_id,
                accesskit_id: ex_id.accesskit_id(),
                widget_id: String::from("dialog.table.decimal_format.p_custom.example"),
                role: String::from("label"),
                label: ex.to_owned(),
                command_id: None,
                value: Some(json!(ex)),
                enabled: true,
                disabled_reason: None,
                unclipped_rect: ex_rect,
                clipped_rect: meta.viewport_rect.intersect(ex_rect),
                z_layer: ZLayer::DropdownMenu,
                ellipsized: false,
                full_label: None,
                action_rank: None,
            });
        }
    }

    let label_x = radio_box.right() + m.space_sm;
    let label_max_w = (right_limit - label_x).max(24.0);
    let label_fg = if selected { tokens.selected_accent_text() } else { tokens.text_primary };
    let (lbl_galley, ellipsized) = elided_galley(ui.painter(), label, FontId::proportional(m.font_ui_body_pt), label_fg, label_max_w, false);
    let lbl_y = centered_singleline_text_y(ui.painter(), rect, &lbl_galley);
    let lbl_clip = Rect::from_min_max(Pos2::new(label_x, rect.top()), Pos2::new(right_limit, rect.bottom()));
    ui.painter().with_clip_rect(lbl_clip.intersect(ui.clip_rect())).galley(Pos2::new(label_x, lbl_y), lbl_galley, label_fg);

    let ak_name = label.to_owned();
    resp.widget_info(move || WidgetInfo::selected(egui::Role::RadioButton, true, selected, ak_name.clone()));
    ui_kit::record_visible_viewport(
        ui,
        meta,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "radio",
            label,
            command_id: None,
            value: Some(json!(selected)),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::DropdownMenu,
            ellipsized,
            full_label: ellipsized.then_some(label),
        },
    );
    resp.clicked()
}

fn emit_data_table_commit(sheet_id: &SheetId, is_xy: bool, selected_target: usize, dec_val: Option<u8>, intents: &mut PendingUiIntents) {
    let (col, x_column) = if is_xy && selected_target == 1 {
        (None, Some(true))
    } else if selected_target > usize::from(is_xy) {
        let col_idx = selected_target.saturating_sub(1 + usize::from(is_xy));
        (Some(col_idx), is_xy.then_some(false))
    } else {
        (None, None)
    };
    intents.push_exec(curvebook_engine::EngineCommand::TableSetDisplayDecimals(curvebook_engine::cmd::table::SetDisplayDecimalsParams {
        sheet_id: sheet_id.as_str().to_owned(),
        col,
        decimals: dec_val,
        x_column,
    }));
}

fn emit_result_sheet_sig_commit(sheet_id: &SheetId, is_nonlinear: bool, next_sig: Option<u8>, intents: &mut PendingUiIntents) {
    let sig_val = match next_sig {
        None => Value::Null,
        Some(n) => json!(n),
    };
    let key = if is_nonlinear { "output_significant_digits" } else { "significant_digits" };
    let mut inner = Map::new();
    inner.insert(String::from(key), sig_val);
    intents.push_exec(curvebook_engine::EngineCommand::AnalysisUpdateParams(curvebook_engine::cmd::analysis::AnalysisUpdateParams {
        sheet_id: sheet_id.as_str().to_owned(),
        p_value_format: None,
        params: Some(Value::Object(inner)),
        ..Default::default()
    }));
}

fn emit_result_sheet_p_commit(sheet_id: &SheetId, p_value_format: PValueFormat, intents: &mut PendingUiIntents) {
    intents.push_exec(curvebook_engine::EngineCommand::AnalysisUpdateParams(curvebook_engine::cmd::analysis::AnalysisUpdateParams {
        sheet_id: sheet_id.as_str().to_owned(),
        p_value_format: serde_json::to_value(p_value_format).ok(),
        params: None,
        ..Default::default()
    }));
}

fn step_u8(value: u8, step: i8) -> u8 {
    match step {
        s if s < 0 => value.saturating_sub(1),
        s if s > 0 => value.saturating_add(1),
        _ => value,
    }
}

/// Render a stepper row indented under the radio it belongs to, capped to a compact width so the
/// label sits next to its control instead of being pushed to the far edge of the popover.
fn indented_stepper(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, id_prefix: &str, label: &str, value_text: &str) -> i8 {
    let indent = tokens.metrics.space_xl + tokens.metrics.space_xs;
    let mut step = 0;
    ui.horizontal(|row| {
        row.add_space(indent);
        row.vertical(|col| {
            col.set_max_width(250.0);
            step = FormCtx::new(col, tokens, meta, ZLayer::DropdownMenu).stepper_row(StepperRowSpec::new(id_prefix, label, value_text));
        });
    });
    step
}
