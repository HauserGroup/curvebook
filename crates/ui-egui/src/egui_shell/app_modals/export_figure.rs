//! Conditional `Export Figure / Layout` modal (`gui-layout-spec.md` §8.14).

use curvebook_chart::{PreflightIssue, preflight_check_scene, preflight_check_scene_for_raster};
use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use curvebook_render::TiffCompression;
use curvebook_text::ExportTypography;
use egui::{Context, Key, Ui};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::ExportFigureFormat;
use crate::i18n::{normalize_locale, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem, SegmentItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{
    ButtonRole, ModalCloseSpec, ModalFrameCtx, ScrolledModalCfg, TooltipMode, TooltipSpec, centered_singleline_text_y, egui_button, settings_card,
    show_scrolled_modal_with_close, show_tooltip_with_mode,
};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field, studio_label_galley, studio_two_col_gap, studio_two_col_widths};
use super::super::widgets::dropdown;
use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

fn export_format_is_opaque(format: ExportFigureFormat) -> bool {
    matches!(format, ExportFigureFormat::Pdf | ExportFigureFormat::Emf | ExportFigureFormat::Jpg)
}

fn apply_export_format_change(
    ef: &crate::dialogs_canvas::ExportFigureState,
    next_fmt: ExportFigureFormat,
    state: &mut AppModalsEguiState,
) -> crate::dialogs_canvas::ExportFigureState {
    let mut next = ef.clone();
    let was_opaque = export_format_is_opaque(ef.format);
    let next_opaque = export_format_is_opaque(next_fmt);
    next.format = next_fmt;
    if !was_opaque && next_opaque {
        state.export_saved_transparent_bg = Some(ef.transparent_bg);
        next.transparent_bg = false;
    } else if was_opaque
        && !next_opaque
        && let Some(saved) = state.export_saved_transparent_bg.take()
    {
        next.transparent_bg = saved;
    }
    next
}

const JOURNAL_WIDTH_PRESETS_MM: [f64; 4] = [85.0, 89.0, 114.0, 174.0];

/// Return the matching standard journal column width in mm (`85`, `89`, `114`, or `174`) when `ef`'s
/// physical width `(width_px / dpi) * 25.4` is within `0.5 mm` of a preset, or `None` (`Custom`).
#[must_use]
pub(crate) fn matched_journal_width_preset(ef: &crate::dialogs_canvas::ExportFigureState) -> Option<f64> {
    let dpi = f64::from(ef.dpi.max(72));
    let width_mm = (f64::from(ef.width_px) / dpi) * 25.4;
    JOURNAL_WIDTH_PRESETS_MM.into_iter().find(|&preset_mm| (width_mm - preset_mm).abs() <= 0.5)
}

/// Render a 2-column settings row aligned to the shared `studio_two_col_widths` / `render_scrub_unit_field` rail (`V4.11`).
fn render_export_two_col_row<R>(
    ui: &mut Ui,
    tokens: &Tokens,
    label: &str,
    tooltip: Option<&str>,
    enabled: bool,
    add_control: impl FnOnce(&mut Ui, f32) -> R,
) -> R {
    let avail_w = ui.available_width().max(110.0);
    let gap = studio_two_col_gap(tokens);
    let (label_w, ctrl_w) = studio_two_col_widths(avail_w, tokens);
    let clean_label = label.trim_end_matches([':', '：', ' ']);
    let lbl_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let (galley, ellipsized, row_h) = studio_label_galley(ui.painter(), clean_label, lbl_fg, label_w, tokens);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = gap;
        let (lbl_rect, lbl_resp) = row.allocate_exact_size(egui::Vec2::new(label_w, row_h), egui::Sense::hover());
        if row.is_rect_visible(lbl_rect) {
            let lbl_y = if galley.rows.len() <= 1 {
                centered_singleline_text_y(row.painter(), lbl_rect, &galley)
            } else {
                lbl_rect.center().y - galley.size().y * 0.5
            };
            row.painter().with_clip_rect(lbl_rect).galley(egui::Pos2::new(lbl_rect.left(), lbl_y), galley, lbl_fg);
        }
        if let Some(tip) = tooltip.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = show_tooltip_with_mode(&lbl_resp, tokens, TooltipSpec::new(clean_label).with_summary(tip), TooltipMode::ModalAlwaysOpen);
        } else if ellipsized {
            let _ = show_tooltip_with_mode(&lbl_resp, tokens, TooltipSpec::new(clean_label), TooltipMode::ModalAlwaysOpen);
        }
        row.allocate_ui_with_layout(egui::Vec2::new(ctrl_w, row_h), egui::Layout::top_down(egui::Align::Min), |ctrl_ui| {
            ctrl_ui.set_width(ctrl_w);
            add_control(ctrl_ui, ctrl_w)
        })
        .inner
    })
    .inner
}

#[derive(Clone, Copy)]
struct ExportBodyCtx<'a> {
    app: &'a UiApp,
    sheet_id: &'a SheetId,
    is_graph: bool,
    is_layout: bool,
    target_valid: bool,
    body_w: f32,
    tokens: &'a Tokens,
}

// ============================================================================
// 4. Conditional Export Figure / Layout Modal (§8.14)
// ============================================================================

pub(crate) fn gallery_selected_renderable_ids(app: &UiApp) -> Vec<SheetId> {
    let doc = app.document();
    app.nav.selected_gallery_ids().into_iter().filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()).collect()
}

/// Shared export-figure planner used by both the GUI buttons and `dialog_actions` commits.
///
/// Returns the ordered `(command_id, params)` list: one multi-sheet PDF for two or more
/// selected PDF targets, one command per selected target otherwise, or the single active sheet.
pub(crate) fn build_export_figure_commands(
    app: &UiApp,
    sheet_id: &SheetId,
    batch_scope: bool,
    selected_renderables: &[SheetId],
) -> Vec<(&'static str, serde_json::Value)> {
    let doc = app.document();
    let ef = &app.canvas_dialogs.export_figure;
    if batch_scope && !selected_renderables.is_empty() {
        if matches!(ef.format, ExportFigureFormat::Pdf)
            && let [first, _, ..] = selected_renderables
        {
            let (_, mut params) = export_figure_command_and_params(app, false, first);
            if let Some(obj) = params.as_object_mut() {
                obj.remove("sheet_id");
                let ids: Vec<&str> = selected_renderables.iter().map(SheetId::as_str).collect();
                obj.insert(String::from("sheet_ids"), json!(ids));
            }
            vec![("export.pdf", params)]
        } else {
            selected_renderables
                .iter()
                .map(|sid| {
                    let size_px = ef.batch_dimensions_px(doc, sheet_id, sid);
                    export_figure_command_and_params_at_size(app, doc.layout_sheet(sid).is_some(), sid, size_px)
                })
                .collect()
        }
    } else {
        vec![export_figure_command_and_params(app, doc.layout_sheet(sheet_id).is_some(), sheet_id)]
    }
}

fn emit_export_figure_commits(
    app: &UiApp,
    state: &mut AppModalsEguiState,
    sheet_id: &SheetId,
    selected_renderables: &[SheetId],
    intents: &mut PendingUiIntents,
) {
    for (cmd, params) in build_export_figure_commands(app, sheet_id, state.export_selected_gallery_scope, selected_renderables) {
        intents.push_engine(cmd, params);
    }
    state.reset_export_figure();
    intents.push(UiIntent::SaveExportFigureDefault);
    intents.push(UiIntent::CloseAllModals);
}

pub(super) fn render_export_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    sheet_id: SheetId,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let locale = normalize_locale(&app.locale);
    let doc = app.document();
    let selected_renderables = gallery_selected_renderable_ids(app);
    let is_graph = doc.graph_sheet(&sheet_id).is_some();
    let is_layout = doc.layout_sheet(&sheet_id).is_some();
    let scope_batch = state.export_selected_gallery_scope && !selected_renderables.is_empty();
    let target_valid = is_graph || is_layout || scope_batch;
    let title = if is_layout && !scope_batch { tr(locale, "export.title.layout") } else { tr(locale, "w6.view.modal.export_figure") };
    let (inner_w, base_max_h, body_w) = modal_bounds(ctx, 620.0);
    let max_h = (ctx.content_rect().height() - 48.0).clamp_or_lo(220.0, 672.0).max(base_max_h);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        state.reset_export_figure();
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let close_lbl = tr(locale, "btn.close");
    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);
    let out = show_scrolled_modal_with_close(
        ModalFrameCtx { ctx, tokens, meta },
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique(("egui_shell_app_modal", "dialog.export_figure")),
            scroll_id: "app_modal.export.scroll",
            widget_id: "dialog.export_figure",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h: (max_h - 108.0).max(100.0),
            footer_separator: true,
        },
        ModalCloseSpec { widget_id: "dialog.export_figure.close", label: close_lbl },
        &mut (&mut *state, &mut *intents),
        |_, _, _| {},
        |ui, meta, (state, intents)| {
            ui.set_min_height((max_h - 108.0).max(100.0));
            render_export_body(
                ui,
                ExportBodyCtx { app, sheet_id: &sheet_id, is_graph, is_layout, target_valid, body_w, tokens },
                state,
                meta,
                intents,
            );
        },
        |ui, meta, (state, intents)| {
            let cancel_lbl = tr(locale, "btn.cancel");
            let export_lbl = tr(locale, "btn.export");
            let restore_lbl = tr(locale, "export.figure.restore_defaults");
            let ef = &app.canvas_dialogs.export_figure;
            let mut expected_default = crate::dialogs_canvas::ExportFigureState::default();
            expected_default.seed_from_sheet(app.document(), &sheet_id);
            let is_default = *ef == expected_default && app.saved_export_figure_default().is_none();
            let is_vector = ef.format.is_vector();
            let raster_dims_valid = is_vector || (ef.width_px > 0 && ef.height_px > 0 && ef.dpi > 0);
            let can_export = target_valid && raster_dims_valid;
            let disabled_reason = if !target_valid {
                Some("Select a Graph or Layout sheet to export")
            } else if !raster_dims_valid {
                Some("Raster export requires positive width, height, and DPI")
            } else {
                None
            };
            let restore_disabled_reason = is_default.then_some(tr(locale, "export.figure.restore_defaults.disabled"));
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[restore_lbl], trailing_labels: &[cancel_lbl, export_lbl], tokens },
                &mut (&mut **state, &mut **intents),
                |ui, meta, (_state, intents)| {
                    let resp = app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "export.restore_defaults",
                            label: restore_lbl,
                            command_id: None,
                            selected: false,
                            enabled: !is_default,
                            disabled_reason: restore_disabled_reason,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    );
                    if !is_default {
                        let _ = super::super::ui_kit::show_tooltip_with_mode(
                            &resp,
                            tokens,
                            super::super::ui_kit::TooltipSpec::new(restore_lbl).with_summary(tr(locale, "export.figure.restore_defaults.tooltip")),
                            TooltipMode::ModalAlwaysOpen,
                        );
                    }
                    if resp.clicked() && !is_default {
                        intents.push(UiIntent::RestoreExportFigureDefaults);
                    }
                },
                |ui, meta, (state, intents)| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: cancel_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        state.reset_export_figure();
                        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: export_lbl,
                            command_id: None,
                            selected: true,
                            enabled: can_export,
                            disabled_reason,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        // Keep emitting host-routed `EngineCommand` + `CloseAllModals` so desktop
                        // `gui_window.rs` routes exports through the OS Save File dialog (and preserves
                        // `audit_w1_sec18_01_export` / `audit_w1_sec19_s1` / `r15_6_phase1_pipeline` contracts).
                        emit_export_figure_commits(app, state, &sheet_id, &selected_renderables, intents);
                    }
                },
            );
        },
    );

    if out.close_x_clicked {
        state.reset_export_figure();
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    } else if !state.export_selected_gallery_scope
        && crate::egui_shell::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, intents)
    {
        state.reset_export_figure();
    }

    let ef = &app.canvas_dialogs.export_figure;
    let is_vector = ef.format.is_vector();
    let can_export = target_valid && (is_vector || (ef.width_px > 0 && ef.height_px > 0 && ef.dpi > 0));
    if enter_guard.consume_submit_enter(ctx, can_export) {
        emit_export_figure_commits(app, state, &sheet_id, &selected_renderables, intents);
    }

    out.capture
}

pub(crate) fn export_figure_command_and_params(app: &UiApp, is_layout: bool, sheet_id: &SheetId) -> (&'static str, serde_json::Value) {
    let ef = &app.canvas_dialogs.export_figure;
    export_figure_command_and_params_at_size(app, is_layout, sheet_id, (ef.width_px, ef.height_px))
}

fn export_figure_command_and_params_at_size(
    app: &UiApp,
    is_layout: bool,
    sheet_id: &SheetId,
    (width_px, height_px): (u32, u32),
) -> (&'static str, serde_json::Value) {
    let ef = &app.canvas_dialogs.export_figure;
    let (cmd, mut params) = match ef.format {
        ExportFigureFormat::Emf => {
            let cmd = if is_layout { "layout.exportEmf" } else { "graph.exportEmf" };
            (cmd, json!({ "sheet_id": sheet_id.as_str() }))
        }
        ExportFigureFormat::Svg => {
            let cmd = if is_layout { "export.svg" } else { "graph.exportSvg" };
            let mut params = json!({ "sheet_id": sheet_id.as_str() });
            if ef.transparent_bg
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert(String::from("transparent_bg"), json!(true));
            }
            (cmd, params)
        }
        ExportFigureFormat::Pdf => {
            let cmd = if is_layout { "export.pdf" } else { "graph.exportPdf" };
            let cs = if ef.color_space == "CMYK-Proof" {
                "cmyk"
            } else if ef.color_space.eq_ignore_ascii_case("grayscale") {
                "grayscale"
            } else {
                "srgb"
            };
            (cmd, json!({ "sheet_id": sheet_id.as_str(), "color_space": cs }))
        }
        ExportFigureFormat::Png => {
            let cmd = if is_layout { "export.png" } else { "graph.exportPng" };
            let mut params = json!({
                "sheet_id": sheet_id.as_str(),
                "width_px": width_px,
                "dpi": ef.dpi,
            });
            if let Some(obj) = params.as_object_mut() {
                if !ef.crop_to_content {
                    obj.insert(String::from("height_px"), json!(height_px));
                }
                if ef.transparent_bg {
                    obj.insert(String::from("transparent_bg"), json!(true));
                }
                if ef.color_space.eq_ignore_ascii_case("grayscale") {
                    obj.insert(String::from("grayscale"), json!(true));
                }
            }
            (cmd, params)
        }
        ExportFigureFormat::Tiff(compression) => {
            let comp = match compression {
                TiffCompression::Deflate => "deflate",
                TiffCompression::Lzw => "lzw",
                TiffCompression::None => "none",
            };
            let mut params = json!({
                "sheet_id": sheet_id.as_str(),
                "width_px": width_px,
                "dpi": ef.dpi,
                "compression": comp,
            });
            if let Some(obj) = params.as_object_mut() {
                if !ef.crop_to_content {
                    obj.insert(String::from("height_px"), json!(height_px));
                }
                if ef.transparent_bg {
                    obj.insert(String::from("transparent_bg"), json!(true));
                }
                if ef.color_space.eq_ignore_ascii_case("grayscale") {
                    obj.insert(String::from("grayscale"), json!(true));
                }
            }
            ("export.tiff", params)
        }
        ExportFigureFormat::Jpg => {
            let mut params = json!({
                "sheet_id": sheet_id.as_str(),
                "width_px": width_px,
                "dpi": ef.dpi,
            });
            if let Some(obj) = params.as_object_mut() {
                if !ef.crop_to_content {
                    obj.insert(String::from("height_px"), json!(height_px));
                }
                if ef.color_space.eq_ignore_ascii_case("grayscale") {
                    obj.insert(String::from("grayscale"), json!(true));
                }
            }
            ("export.jpg", params)
        }
    };
    super::export_figure_pub_controls::append_publication_export_params(ef, &mut params);
    (cmd, params)
}

fn render_export_body(
    ui: &mut Ui,
    ctx: ExportBodyCtx<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    render_export_scope_and_target_section(ui, &ctx, state, meta);
    render_export_format_section(ui, &ctx, state, meta, intents);

    let ef = &ctx.app.canvas_dialogs.export_figure;
    let is_vector = ef.format.is_vector();
    let is_opaque_format = matches!(ef.format, ExportFigureFormat::Emf | ExportFigureFormat::Pdf | ExportFigureFormat::Jpg);

    render_export_dimensions_section(ui, &ctx, is_vector, state, meta, intents);
    render_export_appearance_and_defaults_section(ui, &ctx, is_opaque_format, state, meta, intents);
    render_export_preflight_section(ui, &ctx, is_vector, state, meta);
}

/// A sheet to export and its raster size in pixels.
type SheetPixelSize = (SheetId, (u32, u32));

#[derive(Clone)]
struct CachedExportPreflight {
    key: (u64, Vec<SheetPixelSize>, bool, u16, bool, u8, bool),
    warnings: Vec<(String, String)>,
}

/// Compute preflight warnings for `targets` using vector or raster-scaled export checks,
/// recompiling at the selected vector width / crop options before preview (`FIG-A11`).
pub(crate) fn collect_export_preflight_issues(
    ctx: &Context,
    app: &UiApp,
    targets: &[SheetPixelSize],
    is_vector: bool,
    dpi: u16,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let typography = ExportTypography::global_default();
    let ef = &app.canvas_dialogs.export_figure;
    let scene_opts = curvebook_engine::services::ExportSceneOptions {
        crop_to_content: ef.crop_to_content,
        crop_margin_pt: ef.crop_to_content.then_some(f64::from(ef.crop_margin_pt)),
        target_width_pt: super::export_figure_pub_controls::vector_target_width_pt(ef),
    };
    let use_recompiled = scene_opts.crop_to_content || scene_opts.target_width_pt.is_some();
    for (sid, (width_px, height_px)) in targets {
        let recompiled = use_recompiled
            .then(|| {
                curvebook_engine::services::compile_visual_scene_for_export_with_options(app.document(), sid, typography, &scene_opts)
                    .ok()
                    .map(std::sync::Arc::new)
            })
            .flatten();
        let Some(scene) = recompiled.or_else(|| crate::egui_shell::canvas_view::resolve_cached_scene(ctx, app, sid, "canvas")) else {
            continue;
        };
        let issues = if is_vector {
            preflight_check_scene(&scene)
        } else {
            // The crop export fixes the width and derives the height from the cropped scene.
            let export_height = (!ef.crop_to_content).then_some(*height_px);
            match curvebook_engine::services::resolve_strict_raster_target(&scene, Some(*width_px), export_height, Some(dpi)) {
                Ok(target) => preflight_check_scene_for_raster(&scene, typography, target.width_px, target.height_px, target.dpi),
                Err(err) => {
                    vec![PreflightIssue { code: err.code.as_str().to_owned(), severity: String::from("error"), message: err.message().to_owned() }]
                }
            }
        };
        for issue in issues {
            if issue.severity.eq_ignore_ascii_case("info") {
                continue;
            }
            if !out.iter().any(|(c, m)| c == &issue.code && m == &issue.message) {
                out.push((issue.code, issue.message));
            }
        }
        for w in &scene.warnings {
            if w.code == "layout_item_out_of_bounds" && !out.iter().any(|(c, m)| c == &w.code && m == &w.message) {
                out.push((w.code.clone(), w.message.clone()));
            }
        }
    }
    out
}

fn render_export_preflight_section(ui: &mut Ui, ctx: &ExportBodyCtx<'_>, is_vector: bool, state: &AppModalsEguiState, meta: &mut FrameInspectMeta) {
    if !ctx.target_valid {
        return;
    }
    let ef = &ctx.app.canvas_dialogs.export_figure;
    let selected_renderables = gallery_selected_renderable_ids(ctx.app);
    let targets: Vec<(SheetId, (u32, u32))> = if state.export_selected_gallery_scope && !selected_renderables.is_empty() {
        let doc = ctx.app.document();
        selected_renderables
            .into_iter()
            .map(|sid| {
                let size_px = ef.batch_dimensions_px(doc, ctx.sheet_id, &sid);
                (sid, size_px)
            })
            .collect()
    } else {
        vec![(ctx.sheet_id.clone(), (ef.width_px, ef.height_px))]
    };
    let key = (ctx.app.mutation_seq(), targets.clone(), is_vector, ef.dpi, ef.crop_to_content, ef.crop_margin_pt, ef.size_chosen);
    let cache_id = egui::Id::unique("egui_shell.export_modal.preflight_cache");
    let warnings = if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedExportPreflight>(cache_id))
        && cached.key == key
    {
        cached.warnings
    } else {
        let computed = collect_export_preflight_issues(ui.ctx(), ctx.app, &targets, is_vector, ef.dpi);
        ui.ctx().data_mut(|d| {
            d.insert_temp(cache_id, CachedExportPreflight { key, warnings: computed.clone() });
        });
        computed
    };
    if warnings.is_empty() {
        return;
    }

    let tokens = ctx.tokens;
    ui.add_space(tokens.metrics.space_sm);
    let header = if warnings.len() == 1 { String::from("Preflight Warning (1)") } else { format!("Preflight Warnings ({})", warnings.len()) };
    let resp = egui::Frame::new()
        .fill(tokens.warning_bg)
        .stroke(egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width((ctx.body_w - 20.0).max(120.0));
            ui.horizontal(|row| {
                let icon_sz = tokens.metrics.font_ui_body_pt;
                let (ir, _) = row.allocate_exact_size(egui::Vec2::splat(icon_sz), egui::Sense::hover());
                crate::egui_shell::icons::paint_icon_at(
                    row.painter(),
                    ir.center(),
                    icon_sz,
                    crate::egui_shell::icons::IconId::WarningTriangle,
                    crate::egui_shell::icons::IconWeight::Regular,
                    tokens.warning,
                );
                row.label(egui::RichText::new(&header).size(tokens.metrics.font_ui_body_pt).strong().color(tokens.text_strong));
            });
            ui.add_space(tokens.metrics.space_xs);
            for (_, msg) in &warnings {
                ui.add(
                    egui::Label::new(egui::RichText::new(format!("· {msg}")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_primary)).wrap(),
                );
            }
        })
        .response;
    meta.record_response(
        ui,
        &resp,
        crate::egui_shell::FrameInspectEntryInput {
            widget_id: "export.preflight.warnings",
            role: "status",
            label: &header,
            command_id: None,
            value: Some(json!({ "count": warnings.len() })),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn render_export_scope_and_target_section(ui: &mut Ui, ctx: &ExportBodyCtx<'_>, state: &mut AppModalsEguiState, meta: &mut FrameInspectMeta) {
    let ExportBodyCtx { app, sheet_id, is_graph, is_layout, tokens, .. } = *ctx;
    let locale = normalize_locale(&app.locale);
    let selected_renderables = gallery_selected_renderable_ids(app);
    if !selected_renderables.is_empty() && (app.nav.gallery.open || state.export_selected_gallery_scope || selected_renderables.len() > 1) {
        let active_en =
            if is_graph || is_layout { ControlEnablement::enabled() } else { ControlEnablement::disabled("No active Graph or Layout sheet") };
        let sel_lbl = format!("{} ({})", tr(locale, "export.scope.selected"), selected_renderables.len());
        let picked = render_export_two_col_row(
            ui,
            tokens,
            tr(locale, "export.scope.label"),
            Some(tr(locale, "tooltip.app.export.scope")),
            true,
            |ctrl_ui, _| {
                FormCtx::modal(ctrl_ui, tokens, meta).segmented_row([
                    SegmentItem::new("export.scope.active", tr(locale, "export.scope.active"), false, !state.export_selected_gallery_scope)
                        .with_enablement(active_en),
                    SegmentItem::new("export.scope.selected", sel_lbl, true, state.export_selected_gallery_scope),
                ])
            },
        );
        if let Some(use_selected) = picked {
            state.export_selected_gallery_scope = use_selected;
        }
        ui.add_space(tokens.metrics.space_xs);
    }

    let sheet_title = crate::egui_shell::doc_sheet_title(app.document(), sheet_id).unwrap_or_else(|| sheet_id.as_str());
    let target_kind_lbl = if state.export_selected_gallery_scope && !selected_renderables.is_empty() {
        format!("{}: {}", tr(locale, "export.scope.selected"), selected_renderables.len())
    } else if is_layout {
        format!("{}: {sheet_title}", tr(locale, "export.target_layout_sheet"))
    } else if is_graph {
        format!("{}: {sheet_title}", tr(locale, "export.target_graph_sheet"))
    } else {
        format!("Target Sheet ({sheet_title}) is not exportable as figure/layout")
    };
    ui.label(egui::RichText::new(target_kind_lbl).color(tokens.text_muted));
    ui.add_space(tokens.metrics.space_sm);
}

fn render_export_format_section(
    ui: &mut Ui,
    ctx: &ExportBodyCtx<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ExportBodyCtx { app, target_valid, tokens, .. } = *ctx;
    let ef = &app.canvas_dialogs.export_figure;
    let locale = normalize_locale(&app.locale);
    let tiff_selected = matches!(ef.format, ExportFigureFormat::Tiff(_));
    if let ExportFigureFormat::Tiff(compression) = ef.format {
        state.export_tiff_compression = compression;
    }
    // Format selector (`PDF`, `SVG`, `PNG`, `JPG`, `TIFF`; conditional TIFF compression row below).
    let vec_lbl = tr(locale, "export.fmt.vector");
    let ras_lbl = tr(locale, "export.fmt.raster");
    FormCtx::modal(ui, tokens, meta).section_title_with_tooltip(tr(locale, "export.section.format"), tr(locale, "tooltip.app.export.format"));
    settings_card(ui, tokens, None, |ui| {
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        let target_en =
            if target_valid { ControlEnablement::enabled() } else { ControlEnablement::disabled("Select a Graph or Layout sheet to export") };
        let fmt_entries = [
            ("export.fmt.pdf", format!("PDF ({vec_lbl})"), ExportFigureFormat::Pdf, tr(locale, "tooltip.app.export.fmt_pdf")),
            ("export.fmt.svg", format!("SVG ({vec_lbl})"), ExportFigureFormat::Svg, tr(locale, "tooltip.app.export.fmt_svg")),
            ("export.fmt.png", format!("PNG ({ras_lbl})"), ExportFigureFormat::Png, tr(locale, "tooltip.app.export.fmt_png")),
            ("export.fmt.jpg", format!("JPG ({ras_lbl})"), ExportFigureFormat::Jpg, tr(locale, "tooltip.app.export.fmt_jpg")),
            (
                "export.fmt.tiff",
                format!("TIFF ({ras_lbl})"),
                ExportFigureFormat::Tiff(state.export_tiff_compression),
                tr(locale, "tooltip.app.export.fmt_tiff"),
            ),
        ];
        let is_selected = |fmt: ExportFigureFormat| match (fmt, ef.format) {
            (ExportFigureFormat::Tiff(_), ExportFigureFormat::Tiff(_)) => true,
            (a, b) => a == b,
        };
        let mut picked_fmt = None;
        let avail_w = ui.available_width();
        if avail_w >= 400.0 {
            let col_gap = tokens.metrics.space_md;
            let col_w = ((avail_w - col_gap * 2.0) / 3.0).max(80.0);
            egui::Grid::new("export.fmt.grid").num_columns(3).spacing([col_gap, tokens.metrics.space_xs]).min_col_width(col_w).show(ui, |g| {
                for (idx, (wid, lbl, fmt, tip)) in fmt_entries.iter().enumerate() {
                    if FormCtx::modal(g, tokens, meta).modal_radio_with_tooltip(wid, lbl, is_selected(*fmt), &target_en, tip) {
                        picked_fmt = Some(*fmt);
                    }
                    if idx % 3 == 2 {
                        g.end_row();
                    }
                }
            });
        } else {
            let items = fmt_entries
                .into_iter()
                .map(|(wid, lbl, fmt, tip)| RadioItem::new(wid, lbl, fmt).with_enablement(target_en.clone()).with_tooltip(tip));
            picked_fmt = FormCtx::modal(ui, tokens, meta).radio_grid(items, |f| is_selected(*f));
        }
        if let Some(next_fmt) = picked_fmt {
            let next = apply_export_format_change(ef, next_fmt, state);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        if tiff_selected {
            let picked_comp = render_export_two_col_row(
                ui,
                tokens,
                tr(locale, "export.tiff.compression"),
                Some(tr(locale, "tooltip.app.export.tiff_compression")),
                target_valid,
                |ctrl_ui, _| {
                    FormCtx::modal(ctrl_ui, tokens, meta).segmented_row([
                        SegmentItem::new(
                            "export.fmt.tiff_deflate",
                            "Deflate",
                            TiffCompression::Deflate,
                            ef.format == ExportFigureFormat::Tiff(TiffCompression::Deflate),
                        )
                        .with_enablement(target_en.clone()),
                        SegmentItem::new(
                            "export.fmt.tiff_lzw",
                            "LZW",
                            TiffCompression::Lzw,
                            ef.format == ExportFigureFormat::Tiff(TiffCompression::Lzw),
                        )
                        .with_enablement(target_en.clone()),
                        SegmentItem::new(
                            "export.fmt.tiff_none",
                            "None",
                            TiffCompression::None,
                            ef.format == ExportFigureFormat::Tiff(TiffCompression::None),
                        )
                        .with_enablement(target_en.clone()),
                    ])
                },
            );
            if let Some(comp) = picked_comp {
                let mut next = ef.clone();
                next.format = ExportFigureFormat::Tiff(comp);
                intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
            }
        }
    });
}

fn render_export_dimensions_section(
    ui: &mut Ui,
    ctx: &ExportBodyCtx<'_>,
    is_vector: bool,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ExportBodyCtx { app, sheet_id, tokens, .. } = *ctx;
    let ef = &app.canvas_dialogs.export_figure;
    let locale = normalize_locale(&app.locale);
    ui.add_space(tokens.metrics.space_md);
    FormCtx::modal(ui, tokens, meta)
        .section_title_with_tooltip(tr(locale, "export.section.dimensions_resolution"), tr(locale, "tooltip.app.export.dimensions"));
    settings_card(ui, tokens, None, |ui| {
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        let aspect_ratio = ef.target_aspect_ratio(app.document(), sheet_id);
        // DPI (only active for Raster PNG/TIFF; conditionally disabled for pure Vector).
        let dpi_cfg = ScrubUnitFieldConfig {
            step_per_pt: 2.0,
            decimals: 0,
            enabled: !is_vector,
            disabled_reason: is_vector.then_some("Vector formats (PDF/SVG/EMF) are resolution-independent"),
            allow_unit_switch: false,
            ..ScrubUnitFieldConfig::new("export.dpi", tr(locale, "export.dpi_label"), 72.0, 2400.0)
        };
        let dpi_out = render_scrub_unit_field(ui, f64::from(ef.dpi), &mut state.export_dpi_spinner, dpi_cfg, tokens, meta);
        if let Some(dpi) = dpi_out.committed_value {
            let mut next = ef.clone();
            let new_dpi = dpi.clamp_or_lo(72.0, 2400.0).round() as u16;
            next.set_dpi_rescaling_physical(new_dpi, aspect_ratio);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        let dims_disabled = ef.format == ExportFigureFormat::Emf;
        let dim_disabled_reason = dims_disabled.then_some("EMF vector export uses sheet geometry instead of custom dimensions");
        let dim_enablement = match dim_disabled_reason {
            Some(reason) => ControlEnablement::disabled(reason),
            None => ControlEnablement::enabled(),
        };
        // Unit (`px`, `mm`, `in`) aligned on the shared 2-column settings rail (`V4.11`, `V7.4`).
        let picked_unit = render_export_two_col_row(
            ui,
            tokens,
            tr(locale, "export.unit"),
            Some(tr(locale, "tooltip.app.export.unit")),
            !dims_disabled,
            |ctrl_ui, _| {
                FormCtx::modal(ctrl_ui, tokens, meta).segmented_row([
                    SegmentItem::new("export.unit.px", "px", "px", ef.unit == "px").with_enablement(dim_enablement.clone()),
                    SegmentItem::new("export.unit.mm", "mm", "mm", ef.unit == "mm").with_enablement(dim_enablement.clone()),
                    SegmentItem::new("export.unit.in", "in", "in", ef.unit == "in").with_enablement(dim_enablement.clone()),
                ])
            },
        );
        if !dims_disabled && let Some(unit_lbl) = picked_unit {
            let mut next = ef.clone();
            next.unit = String::from(unit_lbl);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        // Journal Width preset dropdown aligned on the same 2-column settings rail (`V4.11`, `V7.4`).
        let matched_mm = matched_journal_width_preset(ef);
        let jw_label = tr(locale, "export.journal_width");
        let jw_tip = tr(locale, "tooltip.app.export.journal_width");
        let jw_options: [(&str, &str, Option<f64>); 5] = [
            ("export.journal_width.custom", tr(locale, "export.journal_width.custom"), None),
            ("export.journal_width.85mm", tr(locale, "export.journal_width.single_85mm"), Some(85.0)),
            ("export.journal_width.89mm", tr(locale, "export.journal_width.single_89mm"), Some(89.0)),
            ("export.journal_width.114mm", tr(locale, "export.journal_width.one_half_114mm"), Some(114.0)),
            ("export.journal_width.174mm", tr(locale, "export.journal_width.double_174mm"), Some(174.0)),
        ];
        let selected_jw_label =
            jw_options.iter().find(|(_, _, mm)| *mm == matched_mm).map_or_else(|| tr(locale, "export.journal_width.custom"), |(_, lbl, _)| *lbl);
        let mut picked_preset_mm: Option<f64> = None;
        let mut popup_items: Vec<(&'static str, &'static str, egui::Response, bool)> = Vec::new();
        render_export_two_col_row(ui, tokens, jw_label, Some(jw_tip), !dims_disabled, |ctrl_ui, ctrl_w| {
            let dd = dropdown("export.journal_width", selected_jw_label)
                .width(ctrl_w)
                .emphasized_border(true)
                .enabled(!dims_disabled)
                .disabled_reason(dim_disabled_reason.map(str::to_owned))
                .accessible_name(jw_label)
                .show_ui(ctrl_ui, |pop_ui| {
                    for &(wid, lbl, mm_opt) in &jw_options {
                        let is_sel = mm_opt == matched_mm;
                        let resp = pop_ui.add_sized(
                            egui::Vec2::new(pop_ui.available_width().max(120.0), tokens.metrics.min_hit_target_pt),
                            egui_button(pop_ui, lbl, ButtonRole::Toggle, is_sel),
                        );
                        if resp.clicked()
                            && let Some(mm) = mm_opt
                        {
                            picked_preset_mm = Some(mm);
                        }
                        popup_items.push((wid, lbl, resp, is_sel));
                    }
                });
            let trigger_resp = if !dims_disabled {
                show_tooltip_with_mode(&dd.response, tokens, TooltipSpec::new(jw_label).with_summary(jw_tip), TooltipMode::ModalAlwaysOpen)
            } else {
                dd.response
            };
            FormCtx::modal(ctrl_ui, tokens, meta).record_modal_entry(
                &trigger_resp,
                FrameInspectEntryInput::new("export.journal_width", "combobox", jw_label)
                    .enabled(!dims_disabled)
                    .disabled_reason(dim_disabled_reason)
                    .value(Some(json!(selected_jw_label)))
                    .ellipsized(dd.ellipsized),
            );
        });
        for (wid, lbl, resp, is_sel) in popup_items {
            let mut entry = FrameInspectEntryInput::new(wid, "menuitem", lbl).value(Some(json!({ "selected": is_sel })));
            entry.z_layer = ZLayer::ModalDropdown;
            meta.record_response(ui, &resp, entry);
        }
        if !dims_disabled && let Some(mm) = picked_preset_mm {
            let mut next = ef.clone();
            let raw_w_px = (mm / 25.4) * f64::from(ef.dpi.max(72));
            next.set_width_f64_preserving_aspect(raw_w_px, aspect_ratio);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
            "export.lock_aspect_ratio",
            tr(locale, "export.lock_aspect_ratio"),
            ef.lock_aspect_ratio,
            &dim_enablement,
            tr(locale, "tooltip.app.export.lock_aspect"),
        ) {
            let mut next = ef.clone();
            next.lock_aspect_ratio = !next.lock_aspect_ratio;
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        let dpi_f = f64::from(ef.dpi.max(72));
        let (w_display, h_display, dim_min, dim_max) = match ef.unit.as_str() {
            "mm" => {
                let w = (f64::from(ef.width_px) / dpi_f) * 25.4;
                let h = (f64::from(ef.height_px) / dpi_f) * 25.4;
                let lo = ((16.0 / dpi_f) * 25.4).min(w).min(h);
                let hi = ((9600.0 / dpi_f) * 25.4).max(1000.0).max(w).max(h);
                (w, h, lo, hi)
            }
            "in" => {
                let w = f64::from(ef.width_px) / dpi_f;
                let h = f64::from(ef.height_px) / dpi_f;
                let lo = (16.0 / dpi_f).min(w).min(h);
                let hi = (9600.0 / dpi_f).max(40.0).max(w).max(h);
                (w, h, lo, hi)
            }
            _ => {
                let w = f64::from(ef.width_px);
                let h = f64::from(ef.height_px);
                (w, h, 1.0_f64.min(w).min(h), 50_000.0_f64.max(w).max(h))
            }
        };
        let w_cfg = ScrubUnitFieldConfig {
            step_per_pt: 2.0,
            decimals: if ef.unit == "px" { 0 } else { 1 },
            allow_unit_switch: false,
            enabled: !dims_disabled,
            disabled_reason: dim_disabled_reason,
            ..ScrubUnitFieldConfig::new("export.width", tr(locale, "export.width"), dim_min, dim_max)
        };
        let w_out = render_scrub_unit_field(ui, w_display, &mut state.export_width_spinner, w_cfg, tokens, meta);
        if !dims_disabled && let Some(val) = w_out.committed_value {
            let mut next = ef.clone();
            let px = match ef.unit.as_str() {
                "mm" => (val / 25.4) * dpi_f,
                "in" => val * dpi_f,
                _ => val,
            };
            next.set_width_f64_preserving_aspect(px, aspect_ratio);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        let is_svg_or_pdf = matches!(ef.format, ExportFigureFormat::Svg | ExportFigureFormat::Pdf);
        let h_disabled = dims_disabled || is_svg_or_pdf || ef.crop_to_content;
        let h_disabled_reason = if dims_disabled {
            dim_disabled_reason
        } else if ef.crop_to_content {
            Some("Height follows the cropped content's aspect ratio")
        } else if is_svg_or_pdf {
            Some("Vector height follows the figure's aspect ratio from the width")
        } else {
            None
        };
        let h_cfg = ScrubUnitFieldConfig {
            step_per_pt: 2.0,
            decimals: if ef.unit == "px" { 0 } else { 1 },
            allow_unit_switch: false,
            enabled: !h_disabled,
            disabled_reason: h_disabled_reason,
            ..ScrubUnitFieldConfig::new("export.height", tr(locale, "export.height"), dim_min, dim_max)
        };
        let h_out = render_scrub_unit_field(ui, h_display, &mut state.export_height_spinner, h_cfg, tokens, meta);
        if !h_disabled && let Some(val) = h_out.committed_value {
            let mut next = ef.clone();
            let px = match ef.unit.as_str() {
                "mm" => (val / 25.4) * dpi_f,
                "in" => val * dpi_f,
                _ => val,
            };
            next.set_height_f64_preserving_aspect(px, aspect_ratio);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        if !is_vector && let Some(note) = ef.dimension_clamp_note.as_deref() {
            ui.add_space(tokens.metrics.space_xs);
            let note_resp = egui::Frame::NONE
                .fill(tokens.warning_bg)
                .stroke(egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning))
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| ui.add(egui::Label::new(egui::RichText::new(note).small().color(tokens.text_primary)).wrap()))
                .inner;
            let note_a11y = note.to_owned();
            note_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, note_a11y.clone()));
            FormCtx::modal(ui, tokens, meta).record_modal(&note_resp, "export.dimensions.clamp_note", "status", note, Some(note.to_owned()), true);
        }
    });
}

fn export_supports_grayscale(format: ExportFigureFormat) -> bool {
    matches!(format, ExportFigureFormat::Pdf | ExportFigureFormat::Png | ExportFigureFormat::Tiff(_) | ExportFigureFormat::Jpg)
}

/// Color-space slug the export actually uses for `ef.format` (mirrors the color-space row's selection).
fn effective_export_color_space(ef: &crate::dialogs_canvas::ExportFigureState) -> &'static str {
    if ef.format == ExportFigureFormat::Pdf && ef.color_space == "CMYK-Proof" {
        "cmyk"
    } else if export_supports_grayscale(ef.format) && ef.color_space.eq_ignore_ascii_case("grayscale") {
        "gray"
    } else {
        "srgb"
    }
}

fn count_export_more_modifications(ef: &crate::dialogs_canvas::ExportFigureState) -> usize {
    let mut count = 0;
    if ef.format == ExportFigureFormat::Emf {
        count += 1;
    }
    // Count only a color space the current format honours; the row shows sRGB otherwise.
    if effective_export_color_space(ef) != "srgb" {
        count += 1;
    }
    if ef.open_folder_after_export {
        count += 1;
    }
    count
}

fn render_export_appearance_and_defaults_section(
    ui: &mut Ui,
    ctx: &ExportBodyCtx<'_>,
    is_opaque_format: bool,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ExportBodyCtx { app, is_layout, target_valid, tokens, .. } = *ctx;
    let ef = &app.canvas_dialogs.export_figure;
    let locale = normalize_locale(&app.locale);
    ui.add_space(tokens.metrics.space_md);
    settings_card(ui, tokens, Some(tr(locale, "export.section.appearance")), |ui| {
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        // Transparency (blocked for opaque PDF / EMF / JPG). Export settings are automatically sticky on commit.
        let transparent = ef.transparent_bg && !is_opaque_format;
        let trans_enablement = if is_opaque_format {
            ControlEnablement::disabled("PDF, EMF, and JPG exports require opaque page backgrounds")
        } else {
            ControlEnablement::enabled()
        };
        if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
            "export.transparent_bg",
            tr(locale, "export.transparent_bg"),
            transparent,
            &trans_enablement,
            tr(locale, "tooltip.app.export.transparent_bg"),
        ) {
            let mut next = ef.clone();
            next.transparent_bg = !next.transparent_bg;
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        super::export_figure_pub_controls::render_publication_export_controls(
            ui,
            locale,
            ef,
            tokens,
            meta,
            intents,
            |row_ui, row_tok, lbl, tip, en, draw| render_export_two_col_row(row_ui, row_tok, lbl, tip, en, draw),
        );

        let more_modified = count_export_more_modifications(ef);
        let emf_selected = ef.format == ExportFigureFormat::Emf;
        let more_open = state.export_more_options_open.get_or_insert(emf_selected);
        if FormCtx::modal(ui, tokens, meta).modal_disclosure_with_tooltip(
            "export.more_options_toggle",
            tr(locale, "export.more_options"),
            *more_open,
            more_modified,
            tr(locale, "tooltip.app.export.more_options"),
        ) {
            *more_open = !*more_open;
        }

        if *more_open {
            let emf_lbl = if is_layout { "EMF (Layout Vector)" } else { "EMF (Graph Vector)" };
            let emf_en =
                if target_valid { ControlEnablement::enabled() } else { ControlEnablement::disabled("EMF requires an active Graph or Layout sheet") };
            if FormCtx::modal(ui, tokens, meta).modal_radio_with_tooltip(
                "export.fmt.emf",
                emf_lbl,
                emf_selected,
                &emf_en,
                tr(locale, "tooltip.app.export.fmt_emf"),
            ) && !emf_selected
            {
                let next = apply_export_format_change(ef, ExportFigureFormat::Emf, state);
                intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
            }
            if let Some(entry) = meta.entries.iter_mut().rev().find(|e| e.widget_id == "export.fmt.emf") {
                entry.command_id = Some(String::from(if is_layout { "layout.exportEmf" } else { "graph.exportEmf" }));
            }

            let is_pdf_export = ef.format == ExportFigureFormat::Pdf;
            let supports_grayscale = export_supports_grayscale(ef.format);
            let effective_cs = effective_export_color_space(ef);
            let gray_en = if supports_grayscale {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled("Grayscale color space is supported for PDF, PNG, TIFF, and JPG exports")
            };
            let cmyk_en = if is_pdf_export {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled("CMYK color space is supported for PDF exports only")
            };
            let p3_en = ControlEnablement::disabled("Display-P3 color space is not yet supported");
            let picked_cs = render_export_two_col_row(
                ui,
                tokens,
                tr(locale, "w5.export.colorspace"),
                Some(tr(locale, "tooltip.app.export.color_space")),
                true,
                |ctrl_ui, _| {
                    FormCtx::modal(ctrl_ui, tokens, meta).segmented_row([
                        SegmentItem::new("export.cs.srgb", "sRGB", "sRGB", effective_cs == "srgb")
                            .with_tooltip(tr(locale, "tooltip.app.export.color_srgb")),
                        SegmentItem::new("export.cs.p3", "Display-P3", "Display-P3", effective_cs == "p3").with_enablement(p3_en),
                        SegmentItem::new("export.cs.gray", "Grayscale", "Grayscale", effective_cs == "gray")
                            .with_enablement(gray_en)
                            .with_tooltip(tr(locale, "tooltip.app.export.color_gray")),
                        SegmentItem::new("export.cs.cmyk", "CMYK-Proof", "CMYK-Proof", effective_cs == "cmyk")
                            .with_enablement(cmyk_en)
                            .with_tooltip(tr(locale, "tooltip.app.export.color_cmyk")),
                    ])
                },
            );
            if let Some(val) = picked_cs {
                let mut next = ef.clone();
                next.color_space = String::from(val);
                intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
            }

            let open_folder_enablement = ControlEnablement::enabled();
            if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
                "export.open_folder_after_export",
                tr(locale, "export.figure.open_folder_after_export"),
                ef.open_folder_after_export,
                &open_folder_enablement,
                tr(locale, "tooltip.app.export.open_folder"),
            ) {
                let mut next = ef.clone();
                next.open_folder_after_export = !next.open_folder_after_export;
                intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
            }
        }
    });
}

#[cfg(test)]
#[path = "export_figure_tests.rs"]
mod tests;
