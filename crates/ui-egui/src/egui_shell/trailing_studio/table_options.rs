//! Retroactive Table Structure Inspector controls (`R34.8` Slice 3):
//! - Column `Design` segmented control (`table.setColumnDesignHint`)
//! - XY `X Column` dropdown + inline Sequence / Elapsed Time controls + confirm card (`table.setXyMode`)
//! - Grouped collapsible `Grouped Structure` section (`table.setGroupedStructure`)

use curvebook_doc::{
    ColumnDesignHint, ColumnTable, DataSheet, GroupedTable, SequenceProgression, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping, XColumnMode,
    XyTable,
};
use egui::{Stroke, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, ui_kit, widgets};
use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::{tr, tr_or_fallback};
use crate::inspect::ZLayer;

use super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioCtx, StudioSegmentedOption, StudioSwitchPatchSpec, StudioTextInputSpec, record_studio_error_label,
    studio_chip, studio_full_button, studio_section_header, studio_segmented_patch_row, studio_sized_button, studio_switch_patch_row,
    studio_text_input, studio_two_col_row,
};
use super::{PendingXyModeConfirm, TrailingStudioContext, TrailingStudioEguiState};

struct TableOptionsCtx<'a> {
    app: &'a UiApp,
    ds: &'a DataSheet,
    ctx_in: &'a TrailingStudioContext<'a>,
}

pub(super) fn render_table_structure_options_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    ds: &DataSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tctx = TableOptionsCtx { app, ds, ctx_in };
    match &ds.archetype {
        TableArchetype::Column(col) => {
            state.pending_xy_mode_confirm = None;
            render_column_design_section(ui, ds, col, ctx_in, meta, intents);
        }
        TableArchetype::Xy(xy) => {
            render_xy_mode_section(ui, &tctx, xy, state, meta, intents);
        }
        TableArchetype::Grouped(grp) => {
            state.pending_xy_mode_confirm = None;
            render_grouped_structure_section(ui, &tctx, grp, state, meta, intents);
        }
        _ => {
            state.pending_xy_mode_confirm = None;
        }
    }
}

// ============================================================================
// 1. Column Design Hint (`table.setColumnDesignHint`)
// ============================================================================

fn render_column_design_section(
    ui: &mut egui::Ui,
    ds: &DataSheet,
    col: &ColumnTable,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let is_presum = col.subcolumn_mode.is_pre_summarized();
    let enabled = ctx_in.enabled && !ds.frozen && !is_presum;
    let disabled_reason = if ds.frozen {
        Some(tr(locale, "studio.disabled.sheet_frozen"))
    } else if is_presum {
        Some(tr_or_fallback(locale, "inspector.table.design.disabled_presummarized", "Pre-summarized Column tables use Precomputed Error design."))
    } else {
        None
    };

    studio_section_header(ui, tokens, tr_or_fallback(locale, "inspector.table.design.section", "Column Design"), None, true);
    let current = match col.design_hint {
        ColumnDesignHint::UnpairedReplicates => Some(ColumnDesignHint::UnpairedReplicates),
        ColumnDesignHint::PairedRepeatedMeasures => Some(ColumnDesignHint::PairedRepeatedMeasures),
        ColumnDesignHint::PrecomputedError => None,
    };
    let unpaired_lbl = tr_or_fallback(locale, "inspector.table.design.unpaired", "Unpaired");
    let paired_lbl = tr_or_fallback(locale, "inspector.table.design.paired", "Paired / RM");
    let options = [
        StudioSegmentedOption::new("inspector.table.design.unpaired", unpaired_lbl, ColumnDesignHint::UnpairedReplicates)
            .with_tooltip(tr_or_fallback(locale, "inspector.table.design.unpaired_tip", "Independent observations stacked in each column"))
            .with_inspect_value(json!("UnpairedReplicates")),
        StudioSegmentedOption::new("inspector.table.design.paired", paired_lbl, ColumnDesignHint::PairedRepeatedMeasures)
            .with_tooltip(tr_or_fallback(locale, "inspector.table.design.paired_tip", "Matched subjects or repeated measures across rows"))
            .with_inspect_value(json!("PairedRepeatedMeasures")),
    ];

    let mut chosen: Option<ColumnDesignHint> = None;
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.table.design.label", "Design"), enabled, |right_ui, _| {
        let mut sctx = StudioCtx::new(tokens, meta);
        studio_segmented_patch_row(right_ui, &mut sctx, &options, current, (None, disabled_reason), enabled, |next| {
            chosen = Some(next);
        });
    });

    if let Some(next_hint) = chosen
        && next_hint != col.design_hint
    {
        intents.push_engine(
            "table.setColumnDesignHint",
            json!({
                "sheet_id": ds.id.as_str(),
                "design_hint": next_hint,
            }),
        );
    }
}

// ============================================================================
// 2. XY X-Column Mode (`table.setXyMode`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XModeChoice {
    Numbers,
    ErrorBars,
    GeneratedSequence,
    ElapsedTime,
    CalendarDate,
}

impl XModeChoice {
    const ALL: [Self; 5] = [Self::Numbers, Self::ErrorBars, Self::GeneratedSequence, Self::ElapsedTime, Self::CalendarDate];

    fn from_mode(mode: &XColumnMode) -> Self {
        match mode {
            XColumnMode::Numbers { subcolumn_mode } => {
                if subcolumn_mode.subcolumn_count() > 1 {
                    Self::ErrorBars
                } else {
                    Self::Numbers
                }
            }
            XColumnMode::GeneratedSequence { .. } => Self::GeneratedSequence,
            XColumnMode::DateOrElapsedTime { unit_label } => {
                if unit_label.trim().eq_ignore_ascii_case("date") {
                    Self::CalendarDate
                } else {
                    Self::ElapsedTime
                }
            }
        }
    }

    const fn slug(self) -> &'static str {
        match self {
            Self::Numbers => "numbers",
            Self::ErrorBars => "error_bars",
            Self::GeneratedSequence => "generated_sequence",
            Self::ElapsedTime => "elapsed_time",
            Self::CalendarDate => "calendar_date",
        }
    }

    fn label(self, locale: &str) -> &'static str {
        match self {
            Self::Numbers => tr_or_fallback(locale, "inspector.table.x_mode.numbers", "Numbers"),
            Self::ErrorBars => tr_or_fallback(locale, "inspector.table.x_mode.error_bars", "X Error Bars (\u{00b1}SD)"),
            Self::GeneratedSequence => tr_or_fallback(locale, "inspector.table.x_mode.generated_sequence", "Generated Sequence"),
            Self::ElapsedTime => tr_or_fallback(locale, "inspector.table.x_mode.elapsed_time", "Elapsed Time"),
            Self::CalendarDate => tr_or_fallback(locale, "inspector.table.x_mode.calendar_date", "Calendar Date"),
        }
    }

    fn default_target_mode(self) -> XColumnMode {
        match self {
            Self::Numbers => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            Self::ErrorBars => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd },
            Self::GeneratedSequence => XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic },
            Self::ElapsedTime => XColumnMode::DateOrElapsedTime { unit_label: String::from("min") },
            Self::CalendarDate => XColumnMode::DateOrElapsedTime { unit_label: String::from("Date") },
        }
    }
}

fn xy_mode_lossy_warnings(xy: &XyTable, target: &XColumnMode) -> Vec<String> {
    let mut warnings = Vec::new();
    let was_seq = matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. });
    let to_seq = matches!(target, XColumnMode::GeneratedSequence { .. });
    if !was_seq && to_seq {
        let non_empty: usize = xy.x_cells.iter().flat_map(|r| r.iter()).filter(|c| !c.is_empty()).count();
        if non_empty > 0 {
            warnings.push(format!("Switching to Generated Sequence supersedes {non_empty} non-empty manual X cell(s)."));
        }
    } else if !was_seq && !to_seq {
        let new_w = target.subcolumn_count();
        let dropped_err: usize = xy.x_cells.iter().flat_map(|r| r.iter().skip(new_w)).filter(|c| !c.is_empty()).count();
        let dropped_excl: usize = xy.x_cells.iter().flat_map(|r| r.iter().skip(new_w)).filter(|c| c.excluded).count();
        if dropped_err > 0 {
            warnings.push(format!("Switching X column drops {dropped_err} non-empty X error cell(s)."));
        }
        if dropped_excl > 0 {
            warnings.push(format!("Switching X column drops {dropped_excl} X error cell exclusion(s)."));
        }
    }
    warnings
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
fn validate_sequence_params_ui(start: f64, step: f64, progression: SequenceProgression, row_count: usize) -> Result<(), String> {
    if !start.is_finite() || !step.is_finite() {
        return Err(String::from("Start and step must be finite numbers."));
    }
    if step == 0.0 {
        return Err(String::from("Step must be non-zero."));
    }
    if progression == SequenceProgression::Geometric {
        if start == 0.0 {
            return Err(String::from("Geometric start must be non-zero."));
        }
        if step <= 0.0 {
            return Err(String::from("Geometric ratio must be greater than 0."));
        }
    }
    for r in 0..row_count {
        let val = match progression {
            SequenceProgression::Arithmetic => start + (r as f64) * step,
            SequenceProgression::Geometric => {
                let Ok(exp) = i32::try_from(r) else {
                    return Err(String::from("Sequence exceeds row exponent range."));
                };
                start * step.powi(exp)
            }
        };
        if !val.is_finite() {
            return Err(format!("Sequence overflows at row {}.", r + 1));
        }
    }
    Ok(())
}

fn sync_xy_mode_draft(
    draft: &mut super::XyModeStudioDraft,
    sheet_id: &curvebook_doc::SheetId,
    xy: &XyTable,
    mutation_seq: u64,
    preset: &crate::i18n::LocalePreset,
) {
    let key = (sheet_id.clone(), mutation_seq, preset.decimal_separator);
    if draft.synced_key.as_ref() == Some(&key) {
        return;
    }
    draft.synced_key = Some(key);
    draft.validation_error = None;
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { start, step, .. } => {
            draft.start_draft = format_localized_draft_f64(*start, preset);
            draft.step_draft = format_localized_draft_f64(*step, preset);
        }
        XColumnMode::DateOrElapsedTime { unit_label } => {
            draft.unit_draft = unit_label.clone();
        }
        XColumnMode::Numbers { .. } => {}
    }
}

fn render_xy_mode_section(
    ui: &mut egui::Ui,
    tctx: &TableOptionsCtx<'_>,
    xy: &XyTable,
    state: &mut TrailingStudioEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let app = tctx.app;
    let ds = tctx.ds;
    let ctx_in = tctx.ctx_in;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let mutation_seq = app.mutation_seq();
    let enabled = ctx_in.enabled && !ds.frozen;
    let disabled_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen"));

    if state
        .pending_xy_mode_confirm
        .as_ref()
        .is_some_and(|p| p.sheet_id != ds.id || p.source_mode != xy.x_mode || p.mutation_seq != mutation_seq || ds.frozen)
    {
        state.pending_xy_mode_confirm = None;
    }

    sync_xy_mode_draft(&mut state.xy_mode_draft, &ds.id, xy, mutation_seq, &app.locale_preset);

    studio_section_header(ui, tokens, tr_or_fallback(locale, "inspector.table.x_mode.section", "X Column"), None, true);
    let current_choice = XModeChoice::from_mode(&xy.x_mode);
    let selected_lbl = current_choice.label(locale);
    let mut picked_choice: Option<XModeChoice> = None;

    let mode_row_lbl = tr_or_fallback(locale, "inspector.table.subcol.mode_label", "Mode");
    studio_two_col_row(ui, tokens, mode_row_lbl, enabled, |right_ui, right_w| {
        let dd = widgets::dropdown(("inspector.table.x_mode.dropdown", ds.id.as_str()), selected_lbl)
            .width(right_w)
            .enabled(enabled)
            .disabled_reason(disabled_reason.map(str::to_owned))
            .emphasized_border(true)
            .accessible_name(format!("{}: {selected_lbl}", tr_or_fallback(locale, "inspector.table.x_mode.label", "X Column")))
            .show_ui(right_ui, |popup_ui| {
                for choice in XModeChoice::ALL {
                    let lbl = choice.label(locale);
                    let is_cur = choice == current_choice;
                    let item_resp = popup_ui.add(ui_kit::egui_button(popup_ui, lbl, ui_kit::ButtonRole::Toggle, is_cur));
                    let wid = format!("inspector.table.x_mode.opt.{}", choice.slug());
                    FormCtx::new(popup_ui, tokens, meta, ZLayer::DropdownMenu).record_visible(
                        &item_resp,
                        FrameInspectEntryInput::new(&wid, "menuitemradio", lbl)
                            .command_id(Some("table.setXyMode"))
                            .value(Some(json!({ "selected": is_cur })))
                            .enabled(enabled),
                    );
                    if item_resp.clicked() {
                        picked_choice = Some(choice);
                        popup_ui.close();
                    }
                }
            });
        FormCtx::workspace(right_ui, tokens, meta).record_visible(
            &dd.response,
            FrameInspectEntryInput::new("inspector.table.x_mode.dropdown", "combobox", selected_lbl)
                .command_id(Some("table.setXyMode"))
                .value(Some(json!(current_choice.slug())))
                .enabled(enabled)
                .disabled_reason(disabled_reason),
        );
    });

    if let Some(choice) = picked_choice
        && choice != current_choice
    {
        let target_mode = choice.default_target_mode();
        let warnings = xy_mode_lossy_warnings(xy, &target_mode);
        if warnings.is_empty() {
            state.pending_xy_mode_confirm = None;
            intents.push_engine(
                "table.setXyMode",
                json!({
                    "sheet_id": ds.id.as_str(),
                    "x_mode": target_mode,
                }),
            );
        } else {
            state.pending_xy_mode_confirm =
                Some(PendingXyModeConfirm { sheet_id: ds.id.clone(), source_mode: xy.x_mode.clone(), target_mode, warnings, mutation_seq });
        }
    }

    // Inline controls for active GeneratedSequence or ElapsedTime modes.
    let inline_ctx = XyInlineControlsCtx { app, ds, ctx_in, enabled, disabled_reason };
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { start, step, progression } => {
            render_xy_sequence_controls(ui, &inline_ctx, xy.row_count(), (*start, *step, *progression), state, meta, intents);
        }
        XColumnMode::DateOrElapsedTime { unit_label } if current_choice == XModeChoice::ElapsedTime => {
            render_xy_elapsed_unit_controls(ui, &inline_ctx, unit_label, state, meta, intents);
        }
        _ => {}
    }

    // Inline confirmation card when switching X mode would discard manual X values or X error bars.
    if let Some(pending) = state.pending_xy_mode_confirm.clone().filter(|p| p.sheet_id == ds.id) {
        ui.add_space(4.0);
        egui::Frame::new().fill(tokens.panel_bg).stroke(Stroke::new(1.0, tokens.link_red)).corner_radius(4.0).inner_margin(Vec2::new(6.0, 6.0)).show(
            ui,
            |box_ui| {
                box_ui.label(
                    egui::RichText::new(tr_or_fallback(locale, "inspector.table.x_mode.confirm_title", "Confirm X Column Change"))
                        .font(crate::egui_shell::fonts::section_heading_font_id(box_ui.ctx(), tokens))
                        .color(tokens.link_red),
                );
                for w in &pending.warnings {
                    box_ui.add(
                        egui::Label::new(
                            egui::RichText::new(w)
                                .size(tokens.metrics.font_ui_body_pt)
                                .line_height(Some(tokens.metrics.line_height_ui_body_pt))
                                .color(tokens.text_primary),
                        )
                        .wrap(),
                    );
                }
                box_ui.add_space(4.0);
                box_ui.horizontal(|row| {
                    row.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    let apply_lbl = tr(locale, "btn.apply");
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: apply_lbl,
                            tooltip: tr_or_fallback(locale, "inspector.table.x_mode.confirm_title", "Confirm X Column Change"),
                            max_w: 116.0,
                            selected: true,
                            pick_one: false,
                            enabled,
                            border: ui_kit::ButtonBorder::DestructiveAccent,
                            operand_highlight: None,
                            widget_id: "inspector.table.x_mode.confirm_apply",
                            role: "button",
                            command_id: Some("table.setXyMode"),
                            disabled_reason,
                        },
                    ) {
                        state.pending_xy_mode_confirm = None;
                        intents.push_engine(
                            "table.setXyMode",
                            json!({
                                "sheet_id": ds.id.as_str(),
                                "x_mode": pending.target_mode,
                            }),
                        );
                    }
                    let cancel_lbl = tr(locale, "btn.cancel");
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: cancel_lbl,
                            tooltip: cancel_lbl,
                            max_w: 116.0,
                            selected: false,
                            pick_one: false,
                            enabled: ctx_in.enabled,
                            border: ui_kit::ButtonBorder::None,
                            operand_highlight: None,
                            widget_id: "inspector.table.x_mode.confirm_cancel",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                    ) {
                        state.pending_xy_mode_confirm = None;
                    }
                });
            },
        );
    }
}

struct XyInlineControlsCtx<'a> {
    app: &'a UiApp,
    ds: &'a DataSheet,
    ctx_in: &'a TrailingStudioContext<'a>,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn render_xy_sequence_controls(
    ui: &mut egui::Ui,
    ic: &XyInlineControlsCtx<'_>,
    row_count: usize,
    seq: (f64, f64, SequenceProgression),
    state: &mut TrailingStudioEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let (cur_start, cur_step, cur_prog) = seq;
    let app = ic.app;
    let ds = ic.ds;
    let tokens = ic.ctx_in.tokens;
    let enabled = ic.enabled;
    let disabled_reason = ic.disabled_reason;
    let locale = tokens.locale;
    ui.add_space(tokens.metrics.space_xs);

    let prog_options = [
        StudioSegmentedOption::new(
            "inspector.table.x_mode.seq.arithmetic",
            tr_or_fallback(locale, "inspector.table.x_mode.seq.arithmetic", "Linear"),
            SequenceProgression::Arithmetic,
        )
        .with_inspect_value(json!("Arithmetic")),
        StudioSegmentedOption::new(
            "inspector.table.x_mode.seq.geometric",
            tr_or_fallback(locale, "inspector.table.x_mode.seq.geometric", "Geometric"),
            SequenceProgression::Geometric,
        )
        .with_inspect_value(json!("Geometric")),
    ];
    let mut picked_prog: Option<SequenceProgression> = None;
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.table.x_mode.seq.progression", "Progression"), enabled, |right_ui, _| {
        let mut sctx = StudioCtx::new(tokens, meta);
        studio_segmented_patch_row(right_ui, &mut sctx, &prog_options, Some(cur_prog), (None, disabled_reason), enabled, |next| {
            picked_prog = Some(next);
        });
    });
    if let Some(next_prog) = picked_prog
        && next_prog != cur_prog
    {
        let (next_start, next_step) = if next_prog == SequenceProgression::Geometric {
            (if cur_start == 0.0 { 1.0 } else { cur_start }, if cur_step <= 0.0 || (cur_step - 1.0).abs() < f64::EPSILON { 2.0 } else { cur_step })
        } else {
            (cur_start, cur_step)
        };
        if let Err(msg) = validate_sequence_params_ui(next_start, next_step, next_prog, row_count) {
            state.xy_mode_draft.validation_error = Some(msg);
        } else {
            state.xy_mode_draft.validation_error = None;
            intents.push_engine(
                "table.setXyMode",
                json!({
                    "sheet_id": ds.id.as_str(),
                    "x_mode": XColumnMode::GeneratedSequence { start: next_start, step: next_step, progression: next_prog },
                }),
            );
        }
    }

    let mut commit_requested = false;
    ui.add_space(tokens.metrics.space_xxs);
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.table.x_mode.seq.start", "Start"), enabled, |right_ui, right_w| {
        let r = studio_text_input(
            right_ui,
            tokens,
            meta,
            &mut state.xy_mode_draft.start_draft,
            &StudioTextInputSpec {
                id: right_ui.make_persistent_id(("inspector.table.x_mode.seq.start", ds.id.as_str())),
                widget_id: "inspector.table.x_mode.seq.start",
                label: tr_or_fallback(locale, "inspector.table.x_mode.seq.start", "Start"),
                hint: "0",
                width: right_w,
                enabled,
            },
            disabled_reason,
        );
        if r.lost_focus() && right_ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            commit_requested = true;
        }
    });

    let step_lbl = if cur_prog == SequenceProgression::Geometric {
        tr_or_fallback(locale, "inspector.table.x_mode.seq.ratio", "Ratio")
    } else {
        tr_or_fallback(locale, "inspector.table.x_mode.seq.step", "Step")
    };
    ui.add_space(tokens.metrics.space_xxs);
    studio_two_col_row(ui, tokens, step_lbl, enabled, |right_ui, right_w| {
        let r = studio_text_input(
            right_ui,
            tokens,
            meta,
            &mut state.xy_mode_draft.step_draft,
            &StudioTextInputSpec {
                id: right_ui.make_persistent_id(("inspector.table.x_mode.seq.step", ds.id.as_str())),
                widget_id: "inspector.table.x_mode.seq.step",
                label: step_lbl,
                hint: "1",
                width: right_w,
                enabled,
            },
            disabled_reason,
        );
        if r.lost_focus() && right_ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            commit_requested = true;
        }
    });

    ui.add_space(tokens.metrics.space_xs);
    let apply_lbl = tr(locale, "btn.apply");
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: apply_lbl,
            tooltip: tr_or_fallback(locale, "inspector.table.x_mode.seq.apply_tip", "Apply sequence start and step"),
            selected: false,
            pick_one: false,
            enabled,
            primary: false,
            widget_id: "inspector.table.x_mode.seq.apply",
            command_id: Some("table.setXyMode"),
            disabled_reason,
        },
    ) {
        commit_requested = true;
    }

    if commit_requested {
        let start_val = parse_localized_number_input(&state.xy_mode_draft.start_draft, &app.locale_preset);
        let step_val = parse_localized_number_input(&state.xy_mode_draft.step_draft, &app.locale_preset);
        match (start_val, step_val) {
            (Some(s), Some(st)) => match validate_sequence_params_ui(s, st, cur_prog, row_count) {
                Ok(()) => {
                    state.xy_mode_draft.validation_error = None;
                    intents.push_engine(
                        "table.setXyMode",
                        json!({
                            "sheet_id": ds.id.as_str(),
                            "x_mode": XColumnMode::GeneratedSequence { start: s, step: st, progression: cur_prog },
                        }),
                    );
                }
                Err(msg) => state.xy_mode_draft.validation_error = Some(msg),
            },
            _ => {
                state.xy_mode_draft.validation_error = Some(String::from("Enter finite numeric start and step values."));
            }
        }
    }

    if let Some(ref err) = state.xy_mode_draft.validation_error {
        ui.add_space(tokens.metrics.space_xxs);
        record_studio_error_label(ui, tokens, meta, "inspector.table.x_mode.seq.error", err);
    }
}

fn render_xy_elapsed_unit_controls(
    ui: &mut egui::Ui,
    ic: &XyInlineControlsCtx<'_>,
    cur_unit: &str,
    state: &mut TrailingStudioEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ds = ic.ds;
    let tokens = ic.ctx_in.tokens;
    let enabled = ic.enabled;
    let disabled_reason = ic.disabled_reason;
    let locale = tokens.locale;
    ui.add_space(tokens.metrics.space_xs);
    let mut commit_requested = false;
    studio_two_col_row(ui, tokens, tr_or_fallback(locale, "inspector.table.x_mode.unit", "Unit"), enabled, |right_ui, right_w| {
        let r = studio_text_input(
            right_ui,
            tokens,
            meta,
            &mut state.xy_mode_draft.unit_draft,
            &StudioTextInputSpec {
                id: right_ui.make_persistent_id(("inspector.table.x_mode.elapsed_unit", ds.id.as_str())),
                widget_id: "inspector.table.x_mode.elapsed_unit",
                label: tr_or_fallback(locale, "inspector.table.x_mode.unit", "Unit"),
                hint: "min",
                width: right_w,
                enabled,
            },
            disabled_reason,
        );
        if r.lost_focus() && right_ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            commit_requested = true;
        }
    });
    ui.add_space(tokens.metrics.space_xs);
    let apply_lbl = tr(locale, "btn.apply");
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: apply_lbl,
            tooltip: tr_or_fallback(locale, "inspector.table.x_mode.unit_apply_tip", "Apply elapsed time unit label"),
            selected: false,
            pick_one: false,
            enabled,
            primary: false,
            widget_id: "inspector.table.x_mode.elapsed_apply",
            command_id: Some("table.setXyMode"),
            disabled_reason,
        },
    ) {
        commit_requested = true;
    }

    if commit_requested {
        let next_unit = state.xy_mode_draft.unit_draft.trim().to_owned();
        if next_unit != cur_unit {
            intents.push_engine(
                "table.setXyMode",
                json!({
                    "sheet_id": ds.id.as_str(),
                    "x_mode": XColumnMode::DateOrElapsedTime { unit_label: next_unit },
                }),
            );
        }
    }
}

// ============================================================================
// 3. Grouped Structure (`table.setGroupedStructure`)
// ============================================================================

fn spacing_list_sep(decimal_sep: char) -> &'static str {
    if decimal_sep == ',' { "; " } else { ", " }
}

fn format_spacing_draft(spacing: Option<&[Option<f64>]>, preset: &crate::i18n::LocalePreset) -> String {
    let Some(vals) = spacing else {
        return String::new();
    };
    let sep = spacing_list_sep(preset.decimal_separator);
    vals.iter().map(|opt| opt.map_or_else(String::new, |v| format_localized_draft_f64(v, preset))).collect::<Vec<_>>().join(sep)
}

fn parse_spacing_draft(raw: &str, row_count: usize, preset: &crate::i18n::LocalePreset) -> Result<Vec<Option<f64>>, String> {
    let sep = if preset.decimal_separator == ',' { ';' } else { ',' };
    let parts: Vec<&str> = raw.split(sep).collect();
    if parts.len() != row_count {
        return Err(format!("Expected {row_count} values separated by `{sep}` (got {}).", parts.len()));
    }
    let mut out = Vec::with_capacity(row_count);
    for (idx, part) in parts.iter().enumerate() {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            out.push(None);
        } else if let Some(v) = parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()) {
            out.push(Some(v));
        } else {
            return Err(format!("Invalid numeric value at row {}: `{trimmed}`.", idx + 1));
        }
    }
    Ok(out)
}

fn sync_grouped_structure_draft(
    gs: &mut super::GroupedStructureStudioState,
    sheet_id: &curvebook_doc::SheetId,
    grp: &GroupedTable,
    mutation_seq: u64,
    preset: &crate::i18n::LocalePreset,
) {
    let key = (sheet_id.clone(), mutation_seq, preset.decimal_separator);
    if gs.synced_key.as_ref() == Some(&key) {
        return;
    }
    gs.synced_key = Some(key);
    gs.spacing_error = None;
    gs.three_way_error = None;
    gs.spacing_enabled = grp.row_numeric_spacing.is_some();
    gs.spacing_draft = format_spacing_draft(grp.row_numeric_spacing.as_deref(), preset);
    if let Some(ref tw) = grp.three_way_grouping {
        gs.three_way_enabled = true;
        gs.factor_1_name = tw.factor_1_name.clone();
        gs.factor_1_levels = tw.factor_1_levels.clone();
        gs.factor_2_name = tw.factor_2_name.clone();
        gs.factor_2_levels = tw.factor_2_levels.clone();
    } else {
        gs.three_way_enabled = false;
        if gs.factor_1_name.is_empty() {
            gs.factor_1_name = String::from("Factor B");
            gs.factor_1_levels = [String::from("B1"), String::from("B2")];
        }
        if gs.factor_2_name.is_empty() {
            gs.factor_2_name = String::from("Factor C");
            gs.factor_2_levels = [String::from("C1"), String::from("C2")];
        }
    }
}

fn render_grouped_structure_section(
    ui: &mut egui::Ui,
    tctx: &TableOptionsCtx<'_>,
    grp: &GroupedTable,
    state: &mut TrailingStudioEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let app = tctx.app;
    let ds = tctx.ds;
    let ctx_in = tctx.ctx_in;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let enabled = ctx_in.enabled && !ds.frozen;
    let disabled_reason = ds.frozen.then_some(tr(locale, "studio.disabled.sheet_frozen"));
    let decimal_sep = app.locale_preset.decimal_separator;

    sync_grouped_structure_draft(&mut state.grouped_structure, &ds.id, grp, app.mutation_seq(), &app.locale_preset);

    ui.add_space(tokens.metrics.space_sm);
    let title = tr_or_fallback(locale, "inspector.table.grouped.section", "Grouped Structure");
    let toggle_resp = widgets::section_toggle_name(ui, title, state.grouped_structure.section_open);
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &toggle_resp,
        FrameInspectEntryInput::new("inspector.table.grouped_structure.toggle", "button", title)
            .value(Some(json!(state.grouped_structure.section_open))),
    );
    if toggle_resp.clicked() {
        state.grouped_structure.section_open = !state.grouped_structure.section_open;
    }

    if !state.grouped_structure.section_open {
        return;
    }

    ui.add_space(tokens.metrics.space_xs);

    // A. Row Numeric Spacing
    let mut toggle_spacing: Option<bool> = None;
    let _ = studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.table.grouped.spacing_enabled",
            tr_or_fallback(locale, "inspector.table.grouped.spacing_label", "Proportional Row X Spacing"),
            state.grouped_structure.spacing_enabled,
            enabled,
        )
        .with_disabled_reason(disabled_reason),
        |next| toggle_spacing = Some(next),
    );
    if let Some(next_on) = toggle_spacing {
        state.grouped_structure.spacing_enabled = next_on;
        state.grouped_structure.spacing_error = None;
        if !next_on {
            if grp.row_numeric_spacing.is_some() {
                intents.push_engine("table.setGroupedStructure", json!({ "sheet_id": ds.id.as_str(), "row_numeric_spacing": null }));
            }
        } else if state.grouped_structure.spacing_draft.trim().is_empty() {
            let defaults: Vec<Option<f64>> = (0..grp.row_count()).map(|i| Some((i + 1) as f64)).collect();
            state.grouped_structure.spacing_draft = format_spacing_draft(Some(&defaults), &app.locale_preset);
        }
    }

    if state.grouped_structure.spacing_enabled {
        let mut apply_spacing = false;
        let sep_hint = if decimal_sep == ',' { "0; 10; 30" } else { "0, 10, 30" };
        let r = studio_text_input(
            ui,
            tokens,
            meta,
            &mut state.grouped_structure.spacing_draft,
            &StudioTextInputSpec {
                id: ui.make_persistent_id(("inspector.table.grouped.spacing_values", ds.id.as_str())),
                widget_id: "inspector.table.grouped.spacing_values",
                label: tr_or_fallback(locale, "inspector.table.grouped.spacing_values", "Row X Coordinates"),
                hint: sep_hint,
                width: ui.available_width(),
                enabled,
            },
            disabled_reason,
        );
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            apply_spacing = true;
        }
        ui.add_space(tokens.metrics.space_xs);
        if grp.row_numeric_spacing.is_some() {
            let gap = tokens.metrics.space_xs;
            let half_w = ((ui.available_width() - gap) * 0.5).max(64.0);
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = gap;
                if studio_sized_button(
                    row,
                    tokens,
                    meta,
                    half_w,
                    &StudioButtonSpec {
                        label: tr(locale, "btn.apply"),
                        tooltip: tr_or_fallback(locale, "inspector.table.grouped.spacing_apply_tip", "Apply row numeric spacing"),
                        selected: false,
                        pick_one: false,
                        enabled,
                        primary: false,
                        widget_id: "inspector.table.grouped.spacing_apply",
                        command_id: Some("table.setGroupedStructure"),
                        disabled_reason,
                    },
                ) {
                    apply_spacing = true;
                }
                if studio_sized_button(
                    row,
                    tokens,
                    meta,
                    half_w,
                    &StudioButtonSpec {
                        label: tr(locale, "cmd.ui.table.clear"),
                        tooltip: tr_or_fallback(locale, "inspector.table.grouped.spacing_clear_tip", "Clear to even row spacing"),
                        selected: false,
                        pick_one: false,
                        enabled,
                        primary: false,
                        widget_id: "inspector.table.grouped.spacing_clear",
                        command_id: Some("table.setGroupedStructure"),
                        disabled_reason,
                    },
                ) {
                    state.grouped_structure.spacing_enabled = false;
                    state.grouped_structure.spacing_error = None;
                    intents.push_engine("table.setGroupedStructure", json!({ "sheet_id": ds.id.as_str(), "row_numeric_spacing": null }));
                }
            });
        } else if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "btn.apply"),
                tooltip: tr_or_fallback(locale, "inspector.table.grouped.spacing_apply_tip", "Apply row numeric spacing"),
                selected: false,
                pick_one: false,
                enabled,
                primary: false,
                widget_id: "inspector.table.grouped.spacing_apply",
                command_id: Some("table.setGroupedStructure"),
                disabled_reason,
            },
        ) {
            apply_spacing = true;
        }
        if apply_spacing {
            match parse_spacing_draft(&state.grouped_structure.spacing_draft, grp.row_count(), &app.locale_preset) {
                Ok(coords) => {
                    state.grouped_structure.spacing_error = None;
                    intents.push_engine("table.setGroupedStructure", json!({ "sheet_id": ds.id.as_str(), "row_numeric_spacing": coords }));
                }
                Err(msg) => state.grouped_structure.spacing_error = Some(msg),
            }
        }
        if let Some(ref err) = state.grouped_structure.spacing_error {
            ui.add_space(tokens.metrics.space_xxs);
            record_studio_error_label(ui, tokens, meta, "inspector.table.grouped.spacing_error", err);
        }
    }

    ui.add_space(tokens.metrics.space_sm);

    // B. 2×2 Three-Way Column Grouping
    let can_three_way = enabled && grp.data_sets.len() == 4;
    let three_way_disabled_reason = disabled_reason.or_else(|| {
        (grp.data_sets.len() != 4).then_some(tr_or_fallback(
            locale,
            "inspector.table.grouped.three_way_needs_four",
            "Requires exactly 4 data-set columns (2\u{00d7}2).",
        ))
    });
    let mut toggle_three_way: Option<bool> = None;
    let _ = studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.table.grouped.three_way_enabled",
            tr_or_fallback(locale, "inspector.table.grouped.three_way_label", "2\u{00d7}2 Three-Way Grouping"),
            state.grouped_structure.three_way_enabled,
            can_three_way || (enabled && grp.three_way_grouping.is_some()),
        )
        .with_disabled_reason(three_way_disabled_reason),
        |next| toggle_three_way = Some(next),
    );
    if let Some(next_on) = toggle_three_way {
        state.grouped_structure.three_way_enabled = next_on;
        state.grouped_structure.three_way_error = None;
        if !next_on && grp.three_way_grouping.is_some() {
            intents.push_engine("table.setGroupedStructure", json!({ "sheet_id": ds.id.as_str(), "three_way_grouping": null }));
        }
    }

    if state.grouped_structure.three_way_enabled && grp.data_sets.len() == 4 {
        let mut apply_tw = false;
        let fields: [(&str, &str, &str); 6] = [
            ("inspector.table.grouped.f1_name", "Factor 1", "Factor B"),
            ("inspector.table.grouped.f1_l0", "F1 Level 1", "B1"),
            ("inspector.table.grouped.f1_l1", "F1 Level 2", "B2"),
            ("inspector.table.grouped.f2_name", "Factor 2", "Factor C"),
            ("inspector.table.grouped.f2_l0", "F2 Level 1", "C1"),
            ("inspector.table.grouped.f2_l1", "F2 Level 2", "C2"),
        ];
        for (idx, (wid, lbl, hint)) in fields.into_iter().enumerate() {
            ui.add_space(tokens.metrics.space_xxs);
            let buf = match idx {
                0 => &mut state.grouped_structure.factor_1_name,
                1 => &mut state.grouped_structure.factor_1_levels[0],
                2 => &mut state.grouped_structure.factor_1_levels[1],
                3 => &mut state.grouped_structure.factor_2_name,
                4 => &mut state.grouped_structure.factor_2_levels[0],
                _ => &mut state.grouped_structure.factor_2_levels[1],
            };
            studio_two_col_row(ui, tokens, lbl, can_three_way, |right_ui, right_w| {
                let r = studio_text_input(
                    right_ui,
                    tokens,
                    meta,
                    buf,
                    &StudioTextInputSpec {
                        id: right_ui.make_persistent_id((wid, ds.id.as_str())),
                        widget_id: wid,
                        label: lbl,
                        hint,
                        width: right_w,
                        enabled: can_three_way,
                    },
                    three_way_disabled_reason,
                );
                if r.lost_focus() && right_ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    apply_tw = true;
                }
            });
        }
        ui.add_space(tokens.metrics.space_xs);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "btn.apply"),
                tooltip: tr_or_fallback(locale, "inspector.table.grouped.three_way_apply_tip", "Apply three-way column grouping"),
                selected: false,
                pick_one: false,
                enabled: can_three_way,
                primary: false,
                widget_id: "inspector.table.grouped.three_way_apply",
                command_id: Some("table.setGroupedStructure"),
                disabled_reason: three_way_disabled_reason,
            },
        ) {
            apply_tw = true;
        }
        if apply_tw {
            let tw = ThreeWayColumnGrouping {
                factor_1_name: state.grouped_structure.factor_1_name.trim().to_owned(),
                factor_1_levels: [
                    state.grouped_structure.factor_1_levels[0].trim().to_owned(),
                    state.grouped_structure.factor_1_levels[1].trim().to_owned(),
                ],
                factor_2_name: state.grouped_structure.factor_2_name.trim().to_owned(),
                factor_2_levels: [
                    state.grouped_structure.factor_2_levels[0].trim().to_owned(),
                    state.grouped_structure.factor_2_levels[1].trim().to_owned(),
                ],
            };
            if tw.factor_1_name.is_empty()
                || tw.factor_2_name.is_empty()
                || tw.factor_1_levels.iter().any(|s| s.is_empty())
                || tw.factor_2_levels.iter().any(|s| s.is_empty())
            {
                state.grouped_structure.three_way_error = Some(String::from("All factor names and level labels must be non-empty."));
            } else {
                state.grouped_structure.three_way_error = None;
                intents.push_engine("table.setGroupedStructure", json!({ "sheet_id": ds.id.as_str(), "three_way_grouping": tw }));
            }
        }
        if let Some(ref err) = state.grouped_structure.three_way_error {
            ui.add_space(tokens.metrics.space_xxs);
            record_studio_error_label(ui, tokens, meta, "inspector.table.grouped.three_way_error", err);
        }
    }
}
