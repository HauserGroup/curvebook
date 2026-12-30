//! Structured Table & Selection studio surface.

use curvebook_doc::{DataSheet, MAX_SUBCOLUMNS, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, TableKind, default_column_label};
use egui::{CornerRadius, FontId, Sense, Stroke, StrokeKind, Vec2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{SUMMARY_SUBCOLUMN_MODES, sheet_subcolumn_mode, subcolumn_mode_label, subcolumn_mode_slug};
use crate::egui_shell::column_profile::{StudioCaches, render_column_profile_card};
use crate::egui_shell::data_grid::ResolvedGridSelection;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::ui_kit::{TooltipSpec, show_tooltip};
use crate::egui_shell::{ExcludedCellCountCache, FrameInspectMeta, PendingUiIntents, UiIntent, widgets};
use crate::i18n::{table_kind_label, tr, tr_or_fallback};

use super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioSegmentItem, StudioStepperSpec, studio_chip, studio_full_button, studio_section_header,
    studio_segmented_bar, studio_sized_button, studio_stepper, studio_two_col_row,
};
use super::{TrailingStudioContext, TrailingStudioEguiState};

fn localized_selection_summary(locale: &str, selection: &ResolvedGridSelection) -> String {
    match selection {
        ResolvedGridSelection::Discontiguous(coords) => match coords.as_slice() {
            [] => String::from(tr(locale, "inspector.table.no_cells_selected")),
            [only] => {
                format!(
                    "{} {} \u{00b7} {} {}",
                    tr(locale, "inspector.drill_back.row"),
                    only.row + 1,
                    tr(locale, "inspector.drill_back.col"),
                    only.col + 1
                )
            }
            many => format!("{} {}", many.len(), tr(locale, "inspector.table.selected_cells_discontiguous")),
        },
        ResolvedGridSelection::Ranges(ranges) => match ranges.as_slice() {
            [] => String::from(tr(locale, "inspector.table.no_cells_selected")),
            [only] => {
                let r0 = only.start.row.min(only.end.row) + 1;
                let r1 = only.start.row.max(only.end.row) + 1;
                let c0 = only.start.col.min(only.end.col) + 1;
                let c1 = only.start.col.max(only.end.col) + 1;
                let row_part = if r0 == r1 {
                    format!("{} {r0}", tr(locale, "inspector.drill_back.row"))
                } else {
                    format!("{} {r0}\u{2013}{r1}", tr(locale, "welcome.field.rows"))
                };
                let col_part = if c0 == c1 {
                    format!("{} {c0}", tr(locale, "inspector.drill_back.col"))
                } else {
                    format!("{} {c0}\u{2013}{c1}", tr(locale, "inspector.table.cols"))
                };
                format!("{row_part} \u{00b7} {col_part}")
            }
            many => {
                let total_cells = many.iter().fold(0usize, |acc, r| {
                    let rows = r.start.row.abs_diff(r.end.row).saturating_add(1);
                    let cols = r.start.col.abs_diff(r.end.col).saturating_add(1);
                    acc.saturating_add(rows.saturating_mul(cols))
                });
                format!("{total_cells} {}", tr(locale, "inspector.table.selected_cells_discontiguous"))
            }
        },
    }
}

/// Build `table.setDisplayDecimals` payloads targeting the active X column, selected column(s),
/// or the whole sheet when no column subset is selected (`CB-120`).
#[must_use]
pub fn build_set_display_decimals_payloads(app: &UiApp, ds: &DataSheet, decimals: Option<u8>) -> Vec<serde_json::Value> {
    if matches!(ds.archetype, TableArchetype::Xy(_)) && app.grid.active_x_cell_for_sheet(&ds.id).is_some() {
        return vec![json!({ "sheet_id": ds.id.as_str(), "x_column": true, "decimals": decimals })];
    }
    let total_cols = ds.archetype.column_count();
    let selected_cols = selected_data_columns_for_sheet(app, ds);
    if !selected_cols.is_empty() && selected_cols.len() < total_cols {
        return selected_cols.into_iter().map(|col| json!({ "sheet_id": ds.id.as_str(), "col": col, "decimals": decimals })).collect();
    }
    vec![json!({ "sheet_id": ds.id.as_str(), "decimals": decimals })]
}

fn selected_data_columns_for_sheet(app: &UiApp, ds: &DataSheet) -> Vec<usize> {
    let Some(sel) = crate::egui_shell::data_grid::resolve_grid_selection(app, ds) else {
        return Vec::new();
    };
    let mut cols: Vec<usize> = match sel {
        ResolvedGridSelection::Discontiguous(coords) => coords.into_iter().map(|c| c.col).collect(),
        ResolvedGridSelection::Ranges(ranges) => ranges.into_iter().flat_map(|r| r.start.col..=r.end.col).collect(),
    };
    let max_col = ds.archetype.column_count();
    cols.retain(|&c| c < max_col);
    cols.sort_unstable();
    cols.dedup();
    cols
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisplayDecimalsSelection {
    Auto,
    Fixed(u8),
    Mixed,
}

fn active_sheet_display_decimals(app: &UiApp, ds: &DataSheet) -> DisplayDecimalsSelection {
    let from_opt = |opt: Option<u8>| match opt {
        Some(d) => DisplayDecimalsSelection::Fixed(d),
        None => DisplayDecimalsSelection::Auto,
    };
    if matches!(ds.archetype, TableArchetype::Xy(_)) && app.grid.active_x_cell_for_sheet(&ds.id).is_some() {
        return from_opt(crate::egui_shell::data_grid::effective_column_display_decimals(ds, true, 0, None));
    }
    let selected_cols = selected_data_columns_for_sheet(app, ds);
    if let Some(&first) = selected_cols.first() {
        let first_val = crate::egui_shell::data_grid::effective_column_display_decimals(ds, false, first, None);
        if selected_cols.iter().skip(1).all(|&c| crate::egui_shell::data_grid::effective_column_display_decimals(ds, false, c, None) == first_val) {
            return from_opt(first_val);
        }
        return DisplayDecimalsSelection::Mixed;
    }
    let n = ds.archetype.column_count();
    if n == 0 {
        return DisplayDecimalsSelection::Auto;
    }
    let first = crate::egui_shell::data_grid::effective_column_display_decimals(ds, false, 0, None);
    let uniform = (1..n).all(|c| crate::egui_shell::data_grid::effective_column_display_decimals(ds, false, c, None) == first)
        && (!matches!(ds.archetype, TableArchetype::Xy(_))
            || crate::egui_shell::data_grid::effective_column_display_decimals(ds, true, 0, None) == first);
    if uniform { from_opt(first) } else { DisplayDecimalsSelection::Mixed }
}

fn find_downstream_graph_for_data(doc: &ProjectDocument, ds_id: &SheetId) -> Option<SheetId> {
    doc.graph_sheets.iter().find(|g| &g.spec.primary_source_sheet_id == ds_id).map(|g| g.id.clone())
}

fn active_selected_data_column_for_sheet(app: &UiApp, ds: &DataSheet) -> Option<usize> {
    let max_col = ds.archetype.column_count();
    if let Some(active) = app.grid.active_cell_for_sheet(&ds.id)
        && active.col < max_col
    {
        return Some(active.col);
    }
    selected_data_columns_for_sheet(app, ds).into_iter().next()
}

fn data_column_title_for_profile(ds: &DataSheet, col: usize) -> String {
    let raw = crate::dialogs_canvas::data_column_title(ds, col).unwrap_or("");
    if raw.trim().is_empty() { default_column_label(col) } else { raw.to_owned() }
}

fn x_column_title_for_profile(ds: &DataSheet, subcol: usize) -> String {
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            if subcol >= 1 {
                String::from("±X Error")
            } else if xy.x_title.trim().is_empty() {
                String::from("X")
            } else {
                xy.x_title.clone()
            }
        }
        TableArchetype::Survival(s) => {
            if s.time_title.trim().is_empty() {
                String::from("Time")
            } else {
                s.time_title.clone()
            }
        }
        _ => String::from("X"),
    }
}

fn render_table_column_profile_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    ds: &DataSheet,
    profile_cache: &mut crate::egui_shell::ColumnProfileCache,
    tokens: &crate::egui_shell::Tokens,
    meta: &mut FrameInspectMeta,
) {
    let target = if matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_))
        && let Some((_, sx)) = app.grid.active_x_cell_for_sheet(&ds.id)
    {
        Some((true, sx, x_column_title_for_profile(ds, sx)))
    } else {
        active_selected_data_column_for_sheet(app, ds).map(|col| (false, col, data_column_title_for_profile(ds, col)))
    };
    let Some((is_x, idx, col_title)) = target else {
        return;
    };
    let profile = if is_x {
        profile_cache.x_column_profile(ds, app.mutation_seq(), idx)
    } else {
        profile_cache.data_column_profile(ds, app.mutation_seq(), idx)
    };
    let Some(profile) = profile else {
        return;
    };
    ui.add_space(tokens.metrics.space_xs);
    studio_section_header(ui, tokens, tr(tokens.locale, "inspector.table.profile.section"), None, false);
    render_column_profile_card(ui, tokens, &col_title, &profile, meta, "inspector.table.column_profile");
}

pub(super) fn render_table_selection_studio(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ds: Option<&DataSheet>,
    state: &mut TrailingStudioEguiState,
    caches: &mut StudioCaches<'_>,
    ctx_in: TrailingStudioContext<'_>,
) {
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let doc = app.document();
    let Some(ds) = ds else {
        widgets::dim_name(ui, tr(locale, "inspector.no_active_sheet"));
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "inspector.table.open_data_table"),
                tooltip: tr(locale, "studio.tip.select_sheet_from_nav"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled && !doc.data_sheets.is_empty(),
                primary: false,
                widget_id: "inspector.table.select_first",
                command_id: Some("sheet.select"),
                disabled_reason: doc.data_sheets.is_empty().then_some(tr(locale, "studio.disabled.no_data_sheets")),
            },
        ) && let Some(first) = doc.data_sheets.first()
        {
            intents.push_engine("sheet.select", json!({ "sheet_id": first.id.as_str() }));
        }
        return;
    };

    render_table_summary_and_excluded_pill(ui, app, ds, caches.excluded, tokens, meta);
    render_table_column_profile_section(ui, app, ds, caches.column_profiles, tokens, meta);
    render_table_display_decimals_section(ui, app, ds, state, &ctx_in, meta, intents);

    if let Some(current_mode) = sheet_subcolumn_mode(ds) {
        let mut sub_rcx = crate::egui_shell::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, crate::inspect::ZLayer::Workspace);
        render_subcolumn_mode_section(ui, &mut sub_rcx, ds, current_mode, state, ctx_in);
    } else {
        state.pending_subcolumn_confirm = None;
    }

    super::table_options::render_table_structure_options_section(ui, app, ds, state, &ctx_in, meta, intents);
    super::study_design_panel::render_study_design_section(ui, ds, app.mutation_seq(), &mut state.study_design, &ctx_in, meta, intents);

    render_table_selection_subset_section(ui, app, ds, state, &ctx_in, meta, intents);
    render_table_linked_regions_and_format_section(ui, doc, ds, &ctx_in, meta, intents);
}

fn count_localized_noun(n: usize, is_en: bool, en_singular: &str, en_plural: &str, loc_singular: &str, loc_plural: &str) -> String {
    let noun = if is_en {
        if n == 1 { en_singular } else { en_plural }
    } else if n == 1 {
        loc_singular
    } else {
        loc_plural
    };
    format!("{n} {noun}")
}

fn format_subcolumn_structure(
    rows_lbl: &str,
    cols: usize,
    mode: SubcolumnMode,
    use_column_noun_when_single: bool,
    locale: &str,
    is_en: bool,
) -> String {
    let ds_lbl =
        count_localized_noun(cols, is_en, "data set", "data sets", tr(locale, "welcome.field.datasets"), tr(locale, "welcome.field.datasets"));
    if let SubcolumnMode::RawReplicates(n) = mode
        && n > 1
    {
        let reps_lbl = count_localized_noun(
            n,
            is_en,
            "replicate",
            "replicates",
            tr(locale, "transform.extract.role.replicate"),
            tr(locale, "subcol.mode.raw_replicates"),
        );
        format!("{rows_lbl}, {ds_lbl}, {reps_lbl}")
    } else if mode.is_pre_summarized() {
        let mode_lbl = subcolumn_mode_label(locale, mode).replace(" / ", "/");
        format!("{rows_lbl}, {ds_lbl} ({mode_lbl})")
    } else if use_column_noun_when_single {
        let cols_lbl = count_localized_noun(cols, is_en, "column", "columns", tr(locale, "table.column"), tr(locale, "import_preview.unit.columns"));
        format!("{rows_lbl}, {cols_lbl}")
    } else {
        format!("{rows_lbl}, {ds_lbl}")
    }
}

/// Format a [`DataSheet`]'s table type and structure clearly without ambiguous `"R×C"` shorthand
/// (`R10.65`, `V8.5`).
///
/// Examples:
/// - `"XY table · 20 rows, 7 data sets, 3 replicates"`
/// - `"XY table · 20 rows, 7 data sets (Mean/SD)"`
/// - `"Column table · 20 rows, 7 columns"`
#[must_use]
pub fn format_data_sheet_structure_summary(ds: &DataSheet, locale: &str) -> String {
    let is_en = crate::i18n::normalize_locale(locale) == "en";
    let kind_lbl = table_kind_label(locale, ds.kind());
    let table_word = if is_en { "table" } else { tr(locale, "import_preview.table_generic") };
    let rows_lbl = count_localized_noun(
        ds.archetype.row_count(),
        is_en,
        "row",
        "rows",
        tr(locale, "inspector.drill_back.row"),
        tr(locale, "import_preview.unit.rows"),
    );
    let cols = ds.archetype.column_count();

    let structure = match &ds.archetype {
        TableArchetype::Xy(t) => format_subcolumn_structure(&rows_lbl, cols, t.y_subcolumn_mode, false, locale, is_en),
        TableArchetype::Column(t) => format_subcolumn_structure(&rows_lbl, cols, t.subcolumn_mode, true, locale, is_en),
        TableArchetype::Grouped(t) => format_subcolumn_structure(&rows_lbl, cols, t.subcolumn_mode, false, locale, is_en),
        TableArchetype::Nested(t) => {
            let groups_lbl = count_localized_noun(cols, is_en, "group", "groups", tr(locale, "plate.group.label"), tr(locale, "plate.group.label"));
            let subcols = t.groups.first().map_or(0, |g| g.biological_unit_count());
            let uniform = subcols > 1 && t.groups.iter().all(|g| g.biological_unit_count() == subcols);
            if uniform {
                let sub_lbl = count_localized_noun(
                    subcols,
                    is_en,
                    "subcolumn",
                    "subcolumns",
                    tr(locale, "table.column"),
                    tr(locale, "import_preview.unit.columns"),
                );
                format!("{rows_lbl}, {groups_lbl}, {sub_lbl}")
            } else {
                format!("{rows_lbl}, {groups_lbl}")
            }
        }
        TableArchetype::Survival(_) => {
            let cohorts_lbl =
                count_localized_noun(cols, is_en, "cohort", "cohorts", tr(locale, "welcome.field.datasets"), tr(locale, "welcome.field.datasets"));
            format!("{rows_lbl}, {cohorts_lbl}")
        }
        TableArchetype::MultipleVariables(_) => {
            let vars_lbl =
                count_localized_noun(cols, is_en, "variable", "variables", tr(locale, "table.column"), tr(locale, "import_preview.unit.columns"));
            format!("{rows_lbl}, {vars_lbl}")
        }
        TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => {
            let cols_lbl =
                count_localized_noun(cols, is_en, "column", "columns", tr(locale, "table.column"), tr(locale, "import_preview.unit.columns"));
            format!("{rows_lbl}, {cols_lbl}")
        }
    };

    format!("{kind_lbl} {table_word} \u{00b7} {structure}")
}

/// Paint a quiet, uniform metadata badge (`surface_recessed` fill, `radius_sm`, subtle hairline
/// border, `text_primary` label) shared by table summary, excluded-cell count, and read-only mode
/// readouts (`V1.2`, `V7.8`). Wraps gracefully when narrow so longer readouts never clip.
fn paint_quiet_meta_badge(ui: &mut egui::Ui, tokens: &crate::egui_shell::Tokens, text: &str) -> egui::Response {
    let m = tokens.metrics;
    let font = FontId::proportional(m.font_ui_small_pt);
    let pad_x = m.space_md;
    let pad_y = (m.space_xs * 0.75).max(3.0);
    let avail_w = ui.available_width().max(40.0);
    let max_text_w = (avail_w - pad_x * 2.0).max(24.0);
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(font, tokens.text_primary));
    job.wrap = egui::text::TextWrapping { max_width: max_text_w, ..Default::default() };
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let badge_w = (galley.size().x + pad_x * 2.0).min(avail_w);
    let badge_h = (galley.size().y + pad_y * 2.0).max(22.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(badge_w, badge_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let rounding = CornerRadius::same(m.radius_sm);
        let stroke_col = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.border } else { tokens.divider };
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            rect,
            rounding,
            tokens.surface_recessed,
            Stroke::new(m.stroke_thin_pt, stroke_col),
            StrokeKind::Inside,
        );
        let text_pos = egui::pos2(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5);
        ui.painter().with_clip_rect(rect.shrink2(vec2(pad_x * 0.5, 0.0))).galley(text_pos, galley, tokens.text_primary);
    }
    resp
}

fn render_table_summary_and_excluded_pill(
    ui: &mut egui::Ui,
    app: &UiApp,
    ds: &DataSheet,
    excluded_cache: &mut ExcludedCellCountCache,
    tokens: &crate::egui_shell::Tokens,
    meta: &mut FrameInspectMeta,
) {
    let locale = tokens.locale;
    let doc = app.document();
    let meta_text = format_data_sheet_structure_summary(ds, locale);
    let excluded_count = excluded_cache.data_sheet_excluded_count(doc, app.mutation_seq(), &ds.id);

    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
        let meta_resp = paint_quiet_meta_badge(row, tokens, &meta_text);
        let meta_a11y = meta_text.clone();
        meta_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, meta_a11y.clone()));
        FormCtx::workspace(row, tokens, meta)
            .record_visible(&meta_resp, crate::egui_shell::FrameInspectEntryInput::new("inspector.table.structure_summary", "status", &meta_text));
        if excluded_count > 0 {
            let pill_title = tr(tokens.locale, "inspector.table.excluded_cells");
            let pill_label = format!("{pill_title}: {excluded_count}");
            let pill_resp = paint_quiet_meta_badge(row, tokens, &pill_label);
            let pill_a11y = pill_label.clone();
            pill_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, pill_a11y.clone()));
            let _ = show_tooltip(
                &pill_resp,
                tokens,
                TooltipSpec {
                    title: pill_title,
                    shortcut: None,
                    summary: Some(tr(tokens.locale, "inspector.table.excluded_cells_tooltip")),
                    disabled_reason: None,
                },
            );
            FormCtx::workspace(row, tokens, meta).record_visible(
                &pill_resp,
                crate::egui_shell::FrameInspectEntryInput::new("inspector.table.excluded_count_indicator", "status", &pill_label)
                    .value(Some(json!(excluded_count))),
            );
        }
    });
    if ds.frozen {
        ui.add_space(tokens.metrics.space_xs);
        ui.label(egui::RichText::new(tr(locale, "convert.subcolumns.frozen_note")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
    }
}

fn render_table_display_decimals_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    ds: &DataSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    const MAX_DISPLAY_DECIMALS: u8 = 15;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    studio_section_header(ui, tokens, tr(locale, "inspector.table.display_decimals"), None, true);
    let decimals_sel = active_sheet_display_decimals(app, ds);
    let shown_decimals = match decimals_sel {
        DisplayDecimalsSelection::Fixed(d) => Some(d),
        DisplayDecimalsSelection::Auto | DisplayDecimalsSelection::Mixed => None,
    };
    state.table_decimals = shown_decimals;
    super::set_studio_table_decimals(ui.ctx(), None);
    let decimals_cmd_id = curvebook_engine::cmd::registry().get("table.setDisplayDecimals").map(|spec| spec.id);
    let dec_enabled = ctx_in.enabled && (!ds.frozen || decimals_cmd_id.is_none());
    let dec_disabled_reason = (ds.frozen && decimals_cmd_id.is_some()).then_some(tr(locale, "convert.subcolumns.frozen_note"));

    let mut next_opt: Option<Option<u8>> = None;
    let auto_lbl = tr(locale, "axes.auto");
    let is_auto = decimals_sel == DisplayDecimalsSelection::Auto;
    let val_text = match decimals_sel {
        DisplayDecimalsSelection::Fixed(d) => d.to_string(),
        DisplayDecimalsSelection::Auto => String::from("\u{2014}"),
        DisplayDecimalsSelection::Mixed => tr(locale, "inspector.mixed").to_owned(),
    };
    let can_dec = dec_enabled && shown_decimals.is_none_or(|d| d > 0);
    let can_inc = dec_enabled && shown_decimals.is_none_or(|d| d < MAX_DISPLAY_DECIMALS);
    let dec_reason = dec_disabled_reason.or_else(|| (shown_decimals == Some(0)).then_some("Minimum 0 decimal places"));
    let inc_reason = dec_disabled_reason.or_else(|| (shown_decimals == Some(MAX_DISPLAY_DECIMALS)).then_some("Maximum 15 decimal places"));

    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
        if studio_chip(
            row,
            tokens,
            meta,
            &StudioChipSpec {
                label: auto_lbl,
                tooltip: tr(locale, "studio.tip.table_decimals_auto"),
                max_w: 64.0,
                selected: is_auto,
                pick_one: false,
                enabled: dec_enabled,
                border: crate::egui_shell::ui_kit::ButtonBorder::None,
                operand_highlight: None,
                widget_id: "inspector.table.decimals.auto",
                role: "button",
                command_id: decimals_cmd_id,
                disabled_reason: dec_disabled_reason,
            },
        ) {
            next_opt = Some(if is_auto { Some(2) } else { None });
        }
        let (dec_clicked, inc_clicked) = studio_stepper(
            row,
            tokens,
            meta,
            &StudioStepperSpec {
                value_text: &val_text,
                tooltip: tr(locale, "inspector.table.display_decimals"),
                dec_widget_id: "inspector.table.decimals.dec",
                inc_widget_id: "inspector.table.decimals.inc",
                can_dec,
                can_inc,
                dec_disabled_reason: dec_reason,
                inc_disabled_reason: inc_reason,
                command_id: decimals_cmd_id,
            },
        );
        if dec_clicked {
            next_opt = Some(Some(shown_decimals.map_or(1, |d| d.saturating_sub(1))));
        } else if inc_clicked {
            next_opt = Some(Some(shown_decimals.map_or(2, |d| d.saturating_add(1).min(MAX_DISPLAY_DECIMALS))));
        }
    });

    if let Some(opt) = next_opt {
        state.table_decimals = opt;
        super::set_studio_table_decimals(ui.ctx(), None);
        if let Some(cmd_id) = decimals_cmd_id {
            for payload in build_set_display_decimals_payloads(app, ds, opt) {
                intents.push_engine(cmd_id, payload);
            }
        }
    }
}

fn render_table_selection_subset_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    ds: &DataSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let doc = app.document();
    studio_section_header(ui, tokens, tr(locale, "inspector.table.selection_subset"), None, true);
    let resolved_sel = crate::egui_shell::data_grid::resolve_grid_selection(app, ds);
    let selection_in_other_sheet = app.grid.selection_sheet_id().is_some_and(|sid| sid != &ds.id);
    let sel_text = resolved_sel.as_ref().map_or_else(
        || {
            String::from(if selection_in_other_sheet {
                tr(locale, "inspector.table.no_cells_in_table")
            } else {
                tr(locale, "inspector.table.no_cells_selected")
            })
        },
        |s| localized_selection_summary(locale, s),
    );
    state.selected_subset_rows_summary = sel_text.clone();
    widgets::dim_name(ui, &sel_text);
    ui.add_space(tokens.metrics.space_xxs);

    let has_selection = resolved_sel.is_some() && !ds.frozen;
    let gap = tokens.metrics.space_xs;
    let half_w = ((ui.available_width() - gap) * 0.5).max(64.0);
    let sel_disabled_reason = ds
        .frozen
        .then_some(tr(locale, "studio.disabled.sheet_frozen"))
        .or_else(|| (!has_selection).then_some(tr(locale, "studio.disabled.select_cells_first")));
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = gap;
        if studio_sized_button(
            row,
            tokens,
            meta,
            half_w,
            &StudioButtonSpec {
                label: tr(locale, "inspector.table.exclude_short"),
                tooltip: tr(locale, "studio.tip.exclude_selected"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled && has_selection,
                primary: false,
                widget_id: "inspector.table.exclude_subset",
                command_id: Some("table.excludeCells"),
                disabled_reason: sel_disabled_reason,
            },
        ) && let Some(sel) = resolved_sel.as_ref()
        {
            crate::egui_shell::data_grid::push_exclude_selection_intent(ds, sel, true, intents);
        }

        if studio_sized_button(
            row,
            tokens,
            meta,
            half_w,
            &StudioButtonSpec {
                label: tr(locale, "inspector.table.include_short"),
                tooltip: tr(locale, "studio.tip.restore_excluded"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled && has_selection,
                primary: false,
                widget_id: "inspector.table.include_subset",
                command_id: Some("table.excludeCells"),
                disabled_reason: sel_disabled_reason,
            },
        ) && let Some(sel) = resolved_sel.as_ref()
        {
            crate::egui_shell::data_grid::push_exclude_selection_intent(ds, sel, false, intents);
        }
    });
    ui.add_space(gap);

    let downstream_graph = find_downstream_graph_for_data(doc, &ds.id);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(locale, "inspector.table.style_subset"),
            tooltip: tr(locale, "studio.tip.style_selected_rows"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled && downstream_graph.is_some(),
            primary: false,
            widget_id: "inspector.table.style_subset",
            command_id: Some("ui.formatPoints.open"),
            disabled_reason: downstream_graph.is_none().then_some(tr(locale, "studio.disabled.no_downstream_graph")),
        },
    ) && let Some(gid) = downstream_graph
    {
        intents.push_ui("ui.formatPoints.open", json!({ "sheet_id": gid.as_str() }));
    }
}

fn render_table_linked_regions_and_format_section(
    ui: &mut egui::Ui,
    doc: &ProjectDocument,
    ds: &DataSheet,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    if !ds.linked_regions.is_empty() {
        ui.add_space(6.0);
        widgets::subheader_name(ui, tr(locale, "inspector.table.linked_regions"));
        for (idx, reg) in ds.linked_regions.iter().enumerate() {
            let up_id = reg.spec.source.upstream_sheet_id().cloned();
            let broken = crate::egui_shell::data_grid::is_linked_region_broken(doc, reg);
            let upstream_exists = up_id.as_ref().is_some_and(|sid| doc.sheet_section(sid).is_some());
            let short_provenance = match &reg.spec.source {
                curvebook_doc::LinkSource::ExternalXlsx { path, .. } | curvebook_doc::LinkSource::ExternalDelimitedFile { path, .. } => {
                    path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path.as_str()).to_owned()
                }
                _ => reg.provenance_summary.clone(),
            };
            let label = if broken { format!("{}: {short_provenance}", tr(locale, "inspector.table.link_broken")) } else { short_provenance };
            let tooltip_owned = if broken {
                format!("Upstream linked source is missing or failed: {}", reg.provenance_summary)
            } else if up_id.is_none() {
                reg.provenance_summary.clone()
            } else {
                String::from("Jump to upstream linked source sheet")
            };
            let tooltip = tooltip_owned.as_str();
            let disabled_reason = if !upstream_exists && up_id.is_some() {
                Some(tr(locale, "studio.disabled.upstream_sheet_missing"))
            } else if up_id.is_none() {
                Some(tr(locale, "studio.disabled.external_link_provenance"))
            } else {
                None
            };
            let wid = format!("inspector.table.link.{idx}");
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec {
                    label: &label,
                    tooltip,
                    selected: false,
                    pick_one: false,
                    enabled: ctx_in.enabled && upstream_exists,
                    primary: false,
                    widget_id: &wid,
                    command_id: up_id.as_ref().map(|_| "sheet.select"),
                    disabled_reason,
                },
            ) && let Some(sid) = up_id
            {
                intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str() }));
            }
        }
    }

    studio_section_header(ui, tokens, tr_or_fallback(locale, "inspector.table.format_section", "Table Format"), None, true);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(locale, "cmd.ui.table.convertArchetype.open"),
            tooltip: tr(locale, "studio.tip.convert_archetype"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.table.format_table",
            command_id: Some("ui.table.convertArchetype.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.table.convertArchetype.open", json!({ "sheet_id": ds.id.as_str() }));
    }
}

fn render_subcolumn_mode_section(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    ds: &DataSheet,
    current_mode: SubcolumnMode,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
) {
    let mutation_seq = rcx.app.mutation_seq();
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let tokens = ctx_in.tokens;
    let kind = ds.kind();
    if state
        .pending_subcolumn_confirm
        .as_ref()
        .is_some_and(|p| p.sheet_id != ds.id || p.source_mode != current_mode || p.mutation_seq != mutation_seq || ds.frozen)
    {
        state.pending_subcolumn_confirm = None;
    }

    studio_section_header(ui, tokens, tr_or_fallback(tokens.locale, "inspector.table.subcolumns", "Subcolumns"), None, true);
    let enabled = ctx_in.enabled && !ds.frozen;
    let disabled_reason = ds.frozen.then_some(tr(tokens.locale, "studio.disabled.sheet_frozen"));

    if !current_mode.is_pre_summarized() {
        if kind == TableKind::Column {
            let lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::Single);
            let col_reason = disabled_reason.or(Some(tr(tokens.locale, "studio.disabled.col_single_only")));
            let badge_resp = paint_quiet_meta_badge(ui, tokens, lbl);
            let a11y_lbl = lbl.to_owned();
            badge_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, false, true, a11y_lbl.clone()));
            if let Some(reason) = col_reason {
                ui.ctx().accesskit_node_builder(badge_resp.id, |node| node.set_description(reason.to_owned()));
            }
            let _ = show_tooltip(
                &badge_resp,
                tokens,
                TooltipSpec {
                    title: lbl,
                    shortcut: None,
                    summary: Some(tr(tokens.locale, "convert.subcolumns.column_single_only")),
                    disabled_reason: col_reason,
                },
            );
            FormCtx::workspace(ui, tokens, meta).record_visible(
                &badge_resp,
                crate::egui_shell::FrameInspectEntryInput::new("inspector.table.subcol.single", "radio", lbl)
                    .command_id(Some("table.setSubcolumnMode"))
                    .value(Some(json!({ "selected": true })))
                    .enabled(false)
                    .disabled_reason(col_reason),
            );
            ui.add_space(tokens.metrics.space_xxs);
            widgets::dim_name(ui, tr(tokens.locale, "convert.subcolumns.column_single_only"));
        } else {
            let single_lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::Single);
            let reps_lbl = subcolumn_mode_label(tokens.locale, SubcolumnMode::RawReplicates(2));
            let mut seg_modes: Vec<(SubcolumnMode, StudioSegmentItem<'_>)> = Vec::with_capacity(2);
            if kind.allows_subcolumn_mode(SubcolumnMode::Single) {
                seg_modes.push((
                    SubcolumnMode::Single,
                    StudioSegmentItem {
                        widget_id: "inspector.table.subcol.single",
                        label: single_lbl,
                        tooltip: single_lbl,
                        selected: matches!(current_mode, SubcolumnMode::Single),
                        enabled,
                    },
                ));
            }
            if kind.allows_subcolumn_mode(SubcolumnMode::RawReplicates(2)) {
                seg_modes.push((
                    SubcolumnMode::RawReplicates(2),
                    StudioSegmentItem {
                        widget_id: "inspector.table.subcol.raw_replicates",
                        label: reps_lbl,
                        tooltip: reps_lbl,
                        selected: matches!(current_mode, SubcolumnMode::RawReplicates(_)),
                        enabled,
                    },
                ));
            }
            let seg_items: Vec<StudioSegmentItem<'_>> = seg_modes
                .iter()
                .map(|(_, item)| StudioSegmentItem {
                    widget_id: item.widget_id,
                    label: item.label,
                    tooltip: item.tooltip,
                    selected: item.selected,
                    enabled: item.enabled,
                })
                .collect();
            if seg_items.len() > 1 {
                widgets::dim_name(ui, tr_or_fallback(tokens.locale, "inspector.table.subcol.mode_label", "Mode"));
                let hit_idx = studio_segmented_bar(ui, tokens, meta, &seg_items);
                if let Some(hit) = hit_idx {
                    let target_mode = seg_modes[hit].0;
                    intents.push(UiIntent::RequestTableSubcolumnMode { sheet_id: ds.id.clone(), target_mode });
                }
            } else if let Some((_, only)) = seg_modes.first() {
                studio_two_col_row(ui, tokens, tr_or_fallback(tokens.locale, "inspector.table.subcol.mode_label", "Mode"), enabled, |right_ui, _| {
                    right_ui.label(egui::RichText::new(only.label).size(tokens.metrics.font_ui_body_pt).color(if enabled {
                        tokens.text_primary
                    } else {
                        tokens.text_disabled
                    }));
                });
            }

            if let SubcolumnMode::RawReplicates(reps) = current_mode {
                ui.add_space(tokens.metrics.space_xs);
                let can_dec = enabled && reps > 1;
                let can_inc = enabled && reps < MAX_SUBCOLUMNS;
                let dec_reason = disabled_reason.or_else(|| (reps <= 1).then_some(tr(tokens.locale, "studio.disabled.min_one_replicate")));
                let reps_text = reps.to_string();
                let mut dec_clicked = false;
                let mut inc_clicked = false;
                let count_label = tr_or_fallback(tokens.locale, "inspector.table.subcol.count_label", "Count");
                studio_two_col_row(ui, tokens, count_label, enabled, |right_ui, _| {
                    let (d, i) = studio_stepper(
                        right_ui,
                        tokens,
                        meta,
                        &StudioStepperSpec {
                            value_text: &reps_text,
                            tooltip: tr(tokens.locale, "convert.subcolumns.replicates_label"),
                            dec_widget_id: "inspector.table.subcol.replicates_dec",
                            inc_widget_id: "inspector.table.subcol.replicates_inc",
                            can_dec,
                            can_inc,
                            dec_disabled_reason: dec_reason,
                            inc_disabled_reason: disabled_reason,
                            command_id: Some("table.setSubcolumnMode"),
                        },
                    );
                    dec_clicked = d;
                    inc_clicked = i;
                });
                if dec_clicked {
                    let next = reps.saturating_sub(1).max(1);
                    let next_mode = if next == 1 && kind == TableKind::Xy { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(next) };
                    intents.push(UiIntent::RequestTableSubcolumnMode { sheet_id: ds.id.clone(), target_mode: next_mode });
                }
                if inc_clicked {
                    let next = reps.saturating_add(1).min(MAX_SUBCOLUMNS);
                    intents.push(UiIntent::RequestTableSubcolumnMode { sheet_id: ds.id.clone(), target_mode: SubcolumnMode::RawReplicates(next) });
                }
            }
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for &mode in SUMMARY_SUBCOLUMN_MODES {
                if !kind.allows_subcolumn_mode(mode) {
                    continue;
                }
                let lbl = subcolumn_mode_label(tokens.locale, mode);
                let wid = format!("inspector.table.subcol.{}", subcolumn_mode_slug(mode));
                if studio_chip(
                    ui,
                    tokens,
                    meta,
                    &StudioChipSpec {
                        label: lbl,
                        tooltip: lbl,
                        max_w: 132.0,
                        selected: current_mode == mode,
                        pick_one: true,
                        enabled,
                        border: crate::egui_shell::ui_kit::ButtonBorder::None,
                        operand_highlight: None,
                        widget_id: &wid,
                        role: "radio",
                        command_id: Some("table.setSubcolumnMode"),
                        disabled_reason,
                    },
                ) && current_mode != mode
                {
                    intents.push(UiIntent::RequestTableSubcolumnMode { sheet_id: ds.id.clone(), target_mode: mode });
                }
            }
        });
    }

    if let Some(pending) = state.pending_subcolumn_confirm.clone().filter(|p| p.sheet_id == ds.id) {
        ui.add_space(4.0);
        egui::Frame::new().fill(tokens.panel_bg).stroke(Stroke::new(1.0, tokens.link_red)).corner_radius(4.0).inner_margin(Vec2::new(6.0, 6.0)).show(
            ui,
            |box_ui| {
                box_ui.label(
                    egui::RichText::new(tr(tokens.locale, "inspector.table.subcol.confirm_title"))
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
                    let apply_lbl = tr(tokens.locale, "btn.apply");
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: apply_lbl,
                            tooltip: tr(tokens.locale, "inspector.table.subcol.confirm_title"),
                            max_w: 116.0,
                            selected: true,
                            pick_one: false,
                            enabled,
                            border: crate::egui_shell::ui_kit::ButtonBorder::DestructiveAccent,
                            operand_highlight: None,
                            widget_id: "inspector.table.subcol.confirm_apply",
                            role: "button",
                            command_id: Some("table.setSubcolumnMode"),
                            disabled_reason,
                        },
                    ) {
                        intents.push(UiIntent::ConfirmTableSubcolumnMode { sheet_id: ds.id.clone() });
                    }
                    let cancel_lbl = tr(tokens.locale, "btn.cancel");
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
                            border: crate::egui_shell::ui_kit::ButtonBorder::None,
                            operand_highlight: None,
                            widget_id: "inspector.table.subcol.confirm_cancel",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                    ) {
                        state.pending_subcolumn_confirm = None;
                    }
                });
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{CellCoord, SheetCellRange};

    #[test]
    fn localized_selection_summary_normalizes_single_and_counts_multi_ranges() {
        let single_rev = ResolvedGridSelection::Ranges(vec![SheetCellRange {
            start: CellCoord { row: 4, col: 3, subcol: 0 },
            end: CellCoord { row: 1, col: 1, subcol: 0 },
        }]);
        assert_eq!(localized_selection_summary("en", &single_rev), "Rows 2\u{2013}5 \u{00b7} Cols 2\u{2013}4");

        let multi_rev = ResolvedGridSelection::Ranges(vec![
            SheetCellRange { start: CellCoord { row: 5, col: 2, subcol: 0 }, end: CellCoord { row: 7, col: 2, subcol: 0 } },
            SheetCellRange { start: CellCoord { row: 1, col: 1, subcol: 0 }, end: CellCoord { row: 2, col: 1, subcol: 0 } },
        ]);
        let summary = localized_selection_summary("en", &multi_rev);
        assert!(summary.starts_with("5 "), "expected 5 discontiguous cells, got {summary:?}");
    }

    #[test]
    fn format_data_sheet_structure_summary_spells_out_type_rows_datasets_and_subcolumns() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, GroupedTable, NestedTable, SurvivalTable, XyTable};

        let xy_rep = DataSheet::new(SheetId::new("ds-xy-rep"), "Dose", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 7, 20)?))?;
        assert_eq!(format_data_sheet_structure_summary(&xy_rep, "en"), "XY table \u{00b7} 20 rows, 7 data sets, 3 replicates");

        let xy_sum = DataSheet::new(SheetId::new("ds-xy-sum"), "Summary", TableArchetype::Xy(XyTable::new(SubcolumnMode::MeanSd, 7, 20)?))?;
        assert_eq!(format_data_sheet_structure_summary(&xy_sum, "en"), "XY table \u{00b7} 20 rows, 7 data sets (Mean/SD)");

        let xy_single = DataSheet::new(SheetId::new("ds-xy-1"), "Single", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 1)?))?;
        assert_eq!(format_data_sheet_structure_summary(&xy_single, "en"), "XY table \u{00b7} 1 row, 1 data set");

        let col_single =
            DataSheet::new(SheetId::new("ds-col"), "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 7, 20)?))?;
        assert_eq!(format_data_sheet_structure_summary(&col_single, "en"), "Column table \u{00b7} 20 rows, 7 columns");

        let col_sem = DataSheet::new(
            SheetId::new("ds-col-sem"),
            "MeanSEM",
            TableArchetype::Column(ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSem, 3, 12)?),
        )?;
        assert_eq!(format_data_sheet_structure_summary(&col_sem, "en"), "Column table \u{00b7} 12 rows, 3 data sets (Mean/SEM)");

        let grp =
            DataSheet::new(SheetId::new("ds-grp"), "TwoWay", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 6)?))?;
        assert_eq!(format_data_sheet_structure_summary(&grp, "en"), "Grouped table \u{00b7} 6 rows, 4 data sets, 2 replicates");

        let surv = DataSheet::new(SheetId::new("ds-surv"), "KM", TableArchetype::Survival(SurvivalTable::new(2, 15)?))?;
        assert_eq!(format_data_sheet_structure_summary(&surv, "en"), "Survival table \u{00b7} 15 rows, 2 cohorts");

        let nested = DataSheet::new(SheetId::new("ds-nest"), "Nested", TableArchetype::Nested(NestedTable::new(2, 3, 5)?))?;
        assert_eq!(format_data_sheet_structure_summary(&nested, "en"), "Nested table \u{00b7} 5 rows, 2 groups, 3 subcolumns");

        // Never use heavy bullet `•` (V8.5).
        assert!(!format_data_sheet_structure_summary(&xy_rep, "en").contains('•'));
        Ok(())
    }
}
