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

use super::super::form_ctx::{FormCtx, RadioItem};
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{
    ButtonRole, ButtonSpec, ButtonWidth, ModalCloseSpec, ModalFrameCtx, ScrolledModalCfg, TooltipMode, button, settings_card,
    show_scrolled_modal_with_close,
};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::AppModalsEguiState;
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};

fn export_toggle_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, entry: AppBtn<'_>) -> bool {
    export_toggle_button_with_tooltip(ui, tokens, meta, entry, None)
}

fn export_toggle_button_with_tooltip(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, entry: AppBtn<'_>, tooltip: Option<&str>) -> bool {
    let role = if entry.selected { ButtonRole::Toggle } else { ButtonRole::Ghost };
    let (_, clicked) = button(
        ui,
        tokens,
        Some(meta),
        role,
        ButtonSpec {
            widget_id: entry.widget_id,
            role: "button",
            a11y_selectable: true,
            tooltip,
            command_id: entry.command_id,
            width: ButtonWidth::FitText { min_w: 36.0, max_w: f32::INFINITY, pad_x: 16.0 },
            height: tokens.metrics.min_hit_target_pt,
            font_size: tokens.metrics.font_ui_body_pt,
            radius: Some(tokens.metrics.radius_md),
            selected: entry.selected,
            enabled: entry.enabled,
            border_override: (!entry.selected).then_some(tokens.divider),
            disabled_reason: entry.disabled_reason,
            value: Some(json!(entry.selected)),
            z_layer: ZLayer::ModalDialog,
            tooltip_mode: TooltipMode::ModalAlwaysOpen,
            domain_help: true,
            ..ButtonSpec::new(entry.label)
        },
    );
    clicked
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
    state: &AppModalsEguiState,
    sheet_id: &SheetId,
    selected_renderables: &[SheetId],
    intents: &mut PendingUiIntents,
) {
    for (cmd, params) in build_export_figure_commands(app, sheet_id, state.export_selected_gallery_scope, selected_renderables) {
        intents.push_engine(cmd, params);
    }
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
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 620.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let close_lbl = tr(locale, "btn.close");
    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let (capture, close_clicked) = show_scrolled_modal_with_close(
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

    if close_clicked {
        intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    }

    let ef = &app.canvas_dialogs.export_figure;
    let is_vector = ef.format.is_vector();
    let can_export = target_valid && (is_vector || (ef.width_px > 0 && ef.height_px > 0 && ef.dpi > 0));
    if can_export
        && !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
    {
        emit_export_figure_commits(app, state, &sheet_id, &selected_renderables, intents);
    }

    capture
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
    match ef.format {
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
                "height_px": height_px,
                "dpi": ef.dpi,
            });
            if let Some(obj) = params.as_object_mut() {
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
                "height_px": height_px,
                "dpi": ef.dpi,
                "compression": comp,
            });
            if let Some(obj) = params.as_object_mut() {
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
                "height_px": height_px,
                "dpi": ef.dpi,
            });
            if ef.color_space.eq_ignore_ascii_case("grayscale")
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert(String::from("grayscale"), json!(true));
            }
            ("export.jpg", params)
        }
    }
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
    key: (u64, Vec<SheetPixelSize>, bool, u16),
    warnings: Vec<(String, String)>,
}

/// Compute preflight warnings for `targets` using vector or raster-scaled export checks.
pub(crate) fn collect_export_preflight_issues(
    ctx: &Context,
    app: &UiApp,
    targets: &[SheetPixelSize],
    is_vector: bool,
    dpi: u16,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let typography = ExportTypography::global_default();
    for (sid, (width_px, height_px)) in targets {
        let Some(scene) = crate::egui_shell::canvas_view::resolve_cached_scene(ctx, app, sid, "canvas") else {
            continue;
        };
        let issues: Vec<PreflightIssue> =
            if is_vector { preflight_check_scene(&scene) } else { preflight_check_scene_for_raster(&scene, typography, *width_px, *height_px, dpi) };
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
    let key = (ctx.app.mutation_seq(), targets.clone(), is_vector, ef.dpi);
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
    let ExportBodyCtx { app, sheet_id, is_graph, is_layout, body_w, tokens, .. } = *ctx;
    let locale = normalize_locale(&app.locale);
    let selected_renderables = gallery_selected_renderable_ids(app);
    if !selected_renderables.is_empty() && (app.nav.gallery.open || state.export_selected_gallery_scope || selected_renderables.len() > 1) {
        FormCtx::modal(ui, tokens, meta).section_title_with_tooltip(tr(locale, "export.scope.label"), tr(locale, "tooltip.app.export.scope"));
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(body_w);
            if export_toggle_button(
                ui,
                tokens,
                meta,
                AppBtn {
                    widget_id: "export.scope.active",
                    label: tr(locale, "export.scope.active"),
                    command_id: None,
                    selected: !state.export_selected_gallery_scope,
                    enabled: is_graph || is_layout,
                    disabled_reason: (!(is_graph || is_layout)).then_some("No active Graph or Layout sheet"),
                    role: AppBtnRole::Toggle,
                },
            ) {
                state.export_selected_gallery_scope = false;
            }
            let sel_lbl = format!("{} ({})", tr(locale, "export.scope.selected"), selected_renderables.len());
            if export_toggle_button(
                ui,
                tokens,
                meta,
                AppBtn {
                    widget_id: "export.scope.selected",
                    label: &sel_lbl,
                    command_id: None,
                    selected: state.export_selected_gallery_scope,
                    enabled: !selected_renderables.is_empty(),
                    disabled_reason: None,
                    role: AppBtnRole::Toggle,
                },
            ) {
                state.export_selected_gallery_scope = true;
            }
        });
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
    ui.add_space(tokens.metrics.space_xs);
    settings_card(ui, tokens, None, |ui| {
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
            let mut next = ef.clone();
            next.format = next_fmt;
            if matches!(next_fmt, ExportFigureFormat::Pdf | ExportFigureFormat::Jpg) {
                next.transparent_bg = false;
            }
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        if tiff_selected {
            ui.add_space(tokens.metrics.space_xs);
            ui.horizontal_wrapped(|ui| {
                FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
                    .label_with_tooltip(tr(locale, "export.tiff.compression"), tr(locale, "tooltip.app.export.tiff_compression"));
                for (wid, lbl, comp) in [
                    ("export.fmt.tiff_deflate", "Deflate", TiffCompression::Deflate),
                    ("export.fmt.tiff_lzw", "LZW", TiffCompression::Lzw),
                    ("export.fmt.tiff_none", "None", TiffCompression::None),
                ] {
                    let fmt = ExportFigureFormat::Tiff(comp);
                    let selected = ef.format == fmt;
                    if export_toggle_button(
                        ui,
                        tokens,
                        meta,
                        AppBtn {
                            widget_id: wid,
                            label: lbl,
                            command_id: None,
                            selected,
                            enabled: target_valid,
                            disabled_reason: None,
                            role: AppBtnRole::Toggle,
                        },
                    ) {
                        let mut next = ef.clone();
                        next.format = fmt;
                        intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
                    }
                }
            });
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
    ui.add_space(tokens.metrics.space_xs);
    settings_card(ui, tokens, None, |ui| {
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
            let old_dpi = f64::from(ef.dpi.max(72));
            let new_dpi = dpi.clamp_or_lo(72.0, 2400.0).round() as u16;
            if ef.unit != "px" && new_dpi != ef.dpi {
                let scale = f64::from(new_dpi) / old_dpi;
                next.width_px = (f64::from(ef.width_px) * scale).round().clamp_or_lo(16.0, 9600.0) as u32;
                next.height_px = (f64::from(ef.height_px) * scale).round().clamp_or_lo(16.0, 9600.0) as u32;
            }
            next.dpi = new_dpi;
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        let aspect_ratio = ef.target_aspect_ratio(app.document(), sheet_id);
        let dim_disabled_reason = is_vector.then_some("Vector formats (PDF/SVG/EMF) use sheet geometry instead of pixel dimensions");
        ui.add_space(tokens.metrics.space_xs);
        // Physical Dimension units + spinners (`px`, `mm`, `in`) + Journal presets (`85/114/174 mm`).
        ui.horizontal_wrapped(|ui| {
            FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip(tr(normalize_locale(&app.locale), "export.unit"), tr(locale, "tooltip.app.export.unit"));
            for (wid, unit_lbl) in [("export.unit.px", "px"), ("export.unit.mm", "mm"), ("export.unit.in", "in")] {
                let selected = ef.unit == unit_lbl;
                let role = if selected { ButtonRole::Toggle } else { ButtonRole::Secondary };
                let (_, clicked) = button(
                    ui,
                    tokens,
                    Some(meta),
                    role,
                    ButtonSpec {
                        widget_id: wid,
                        role: "radio",
                        a11y_role: egui::Role::RadioButton,
                        a11y_selectable: true,
                        width: ButtonWidth::FitText { min_w: 34.0, max_w: f32::INFINITY, pad_x: 14.0 },
                        height: tokens.metrics.min_hit_target_pt,
                        font_size: tokens.metrics.font_ui_body_pt,
                        radius: Some(tokens.metrics.radius_md),
                        selected,
                        enabled: !is_vector,
                        border_override: (!selected && !is_vector).then_some(tokens.border),
                        disabled_reason: dim_disabled_reason,
                        value: Some(json!(selected)),
                        z_layer: ZLayer::ModalDialog,
                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                        ..ButtonSpec::new(unit_lbl)
                    },
                );
                if clicked && !is_vector {
                    let mut next = ef.clone();
                    next.unit = String::from(unit_lbl);
                    intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
                }
            }
            FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip(tr(normalize_locale(&app.locale), "export.journal_width"), tr(locale, "tooltip.app.export.journal_width"));
            let preset_stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
                egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border)
            } else {
                egui::Stroke::NONE
            };
            #[allow(clippy::cast_possible_truncation)]
            egui::Frame::NONE
                .fill(tokens.surface_recessed)
                .stroke(preset_stroke)
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(egui::Margin::same(tokens.metrics.space_xxs as i8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = tokens.metrics.space_sm;
                        for mm in [85.0_f64, 114.0_f64, 174.0_f64] {
                            if export_toggle_button(
                                ui,
                                tokens,
                                meta,
                                AppBtn {
                                    widget_id: &format!("export.preset.{}mm", mm as u32),
                                    label: &format!("{} mm", mm as u32),
                                    command_id: None,
                                    selected: false,
                                    enabled: !is_vector,
                                    disabled_reason: dim_disabled_reason,
                                    role: AppBtnRole::Ghost,
                                },
                            ) {
                                let mut next = ef.clone();
                                let w_px = ((mm / 25.4) * f64::from(ef.dpi.max(72))).round().clamp_or_lo(16.0, 9600.0) as u32;
                                next.set_width_preserving_aspect(w_px, aspect_ratio);
                                intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
                            }
                        }
                    });
                });
        });

        ui.add_space(tokens.metrics.space_xs);
        let lock_enablement = match dim_disabled_reason {
            Some(reason) => ControlEnablement::disabled(reason),
            None => ControlEnablement::enabled(),
        };
        if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
            "export.lock_aspect_ratio",
            tr(locale, "export.lock_aspect_ratio"),
            ef.lock_aspect_ratio,
            &lock_enablement,
            tr(locale, "tooltip.app.export.lock_aspect"),
        ) {
            let mut next = ef.clone();
            next.lock_aspect_ratio = !next.lock_aspect_ratio;
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        ui.add_space(tokens.metrics.space_xs);
        let dpi_f = f64::from(ef.dpi.max(72));
        let (w_display, h_display, dim_max) = match ef.unit.as_str() {
            "mm" => ((f64::from(ef.width_px) / dpi_f) * 25.4, (f64::from(ef.height_px) / dpi_f) * 25.4, 1000.0),
            "in" => (f64::from(ef.width_px) / dpi_f, f64::from(ef.height_px) / dpi_f, 40.0),
            _ => (f64::from(ef.width_px), f64::from(ef.height_px), 9600.0),
        };
        let w_cfg = ScrubUnitFieldConfig {
            step_per_pt: 2.0,
            decimals: if ef.unit == "px" { 0 } else { 1 },
            allow_unit_switch: false,
            enabled: !is_vector,
            disabled_reason: dim_disabled_reason,
            ..ScrubUnitFieldConfig::new("export.width", tr(locale, "export.width"), 1.0, dim_max)
        };
        let w_out = render_scrub_unit_field(ui, w_display, &mut state.export_width_spinner, w_cfg, tokens, meta);
        if !is_vector && let Some(val) = w_out.committed_value {
            let mut next = ef.clone();
            let px = match ef.unit.as_str() {
                "mm" => (val / 25.4) * dpi_f,
                "in" => val * dpi_f,
                _ => val,
            };
            next.set_width_preserving_aspect(px.round().clamp_or_lo(16.0, 9600.0) as u32, aspect_ratio);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
        }

        ui.add_space(tokens.metrics.space_xs);
        let h_cfg = ScrubUnitFieldConfig {
            step_per_pt: 2.0,
            decimals: if ef.unit == "px" { 0 } else { 1 },
            allow_unit_switch: false,
            enabled: !is_vector,
            disabled_reason: dim_disabled_reason,
            ..ScrubUnitFieldConfig::new("export.height", tr(locale, "export.height"), 1.0, dim_max)
        };
        let h_out = render_scrub_unit_field(ui, h_display, &mut state.export_height_spinner, h_cfg, tokens, meta);
        if !is_vector && let Some(val) = h_out.committed_value {
            let mut next = ef.clone();
            let px = match ef.unit.as_str() {
                "mm" => (val / 25.4) * dpi_f,
                "in" => val * dpi_f,
                _ => val,
            };
            next.set_height_preserving_aspect(px.round().clamp_or_lo(16.0, 9600.0) as u32, aspect_ratio);
            intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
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

        ui.add_space(tokens.metrics.space_sm);
        let more_modified = count_export_more_modifications(ef);
        let emf_selected = ef.format == ExportFigureFormat::Emf;
        let more_open = state.export_more_options_open.get_or_insert(emf_selected);
        let more_base = tr(locale, "export.more_options");
        let arrow = if *more_open { "▾" } else { "▸" };
        let more_lbl =
            if !*more_open && more_modified > 0 { format!("{arrow} {more_base} ({more_modified})") } else { format!("{arrow} {more_base}") };
        let (more_resp, more_clicked) = button(
            ui,
            tokens,
            Some(meta),
            if *more_open { ButtonRole::Toggle } else { ButtonRole::Secondary },
            ButtonSpec {
                widget_id: "export.more_options_toggle",
                role: "button",
                a11y_selectable: true,
                tooltip: Some(tr(locale, "tooltip.app.export.more_options")),
                width: ButtonWidth::FitText { min_w: 36.0, max_w: f32::INFINITY, pad_x: 16.0 },
                height: tokens.metrics.min_hit_target_pt,
                font_size: tokens.metrics.font_ui_body_pt,
                radius: Some(tokens.metrics.radius_md),
                selected: *more_open,
                enabled: true,
                border_override: (!*more_open).then_some(tokens.border),
                value: Some(json!({ "expanded": *more_open, "modified": more_modified })),
                z_layer: ZLayer::ModalDialog,
                tooltip_mode: TooltipMode::ModalAlwaysOpen,
                domain_help: true,
                ..ButtonSpec::new(&more_lbl)
            },
        );
        if let Some(resp) = more_resp {
            let is_open = *more_open;
            ui.ctx().accesskit_node_builder(resp.id, |b| b.set_expanded(is_open));
        }
        if more_clicked {
            *more_open = !*more_open;
        }

        if *more_open {
            ui.add_space(tokens.metrics.space_xs);
            let emf_lbl = if is_layout { "EMF (Layout Vector)" } else { "EMF (Graph Vector)" };
            let emf_disabled = if !target_valid { Some("EMF requires an active Graph or Layout sheet") } else { None };
            ui.horizontal_wrapped(|ui| {
                if export_toggle_button_with_tooltip(
                    ui,
                    tokens,
                    meta,
                    AppBtn {
                        widget_id: "export.fmt.emf",
                        label: emf_lbl,
                        command_id: Some(if is_layout { "layout.exportEmf" } else { "graph.exportEmf" }),
                        selected: emf_selected,
                        enabled: target_valid,
                        disabled_reason: emf_disabled,
                        role: AppBtnRole::Toggle,
                    },
                    Some(tr(locale, "tooltip.app.export.fmt_emf")),
                ) && !emf_selected
                {
                    let mut next = ef.clone();
                    next.format = ExportFigureFormat::Emf;
                    intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
                }
            });

            ui.add_space(tokens.metrics.space_xs);
            let is_pdf_export = ef.format == ExportFigureFormat::Pdf;
            let supports_grayscale = export_supports_grayscale(ef.format);
            let effective_cs = effective_export_color_space(ef);
            ui.horizontal_wrapped(|ui| {
                FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
                    .label_with_tooltip(tr(locale, "w5.export.colorspace"), tr(locale, "tooltip.app.export.color_space"));
                for (slug, lbl, val, tip_key) in [
                    ("srgb", "sRGB", "sRGB", Some("tooltip.app.export.color_srgb")),
                    ("p3", "Display-P3", "Display-P3", None),
                    ("gray", "Grayscale", "Grayscale", Some("tooltip.app.export.color_gray")),
                    ("cmyk", "CMYK-Proof", "CMYK-Proof", Some("tooltip.app.export.color_cmyk")),
                ] {
                    let cs_enabled = match slug {
                        "srgb" => true,
                        "gray" => supports_grayscale,
                        "cmyk" => is_pdf_export,
                        _ => false,
                    };
                    let cs_reason = match slug {
                        "cmyk" if !is_pdf_export => Some("CMYK color space is supported for PDF exports only"),
                        "gray" if !supports_grayscale => Some("Grayscale color space is supported for PDF, PNG, TIFF, and JPG exports"),
                        "p3" => Some("Display-P3 color space is not yet supported"),
                        _ => None,
                    };
                    let cs_selected = slug == effective_cs;
                    if export_toggle_button_with_tooltip(
                        ui,
                        tokens,
                        meta,
                        AppBtn {
                            widget_id: &format!("export.cs.{slug}"),
                            label: lbl,
                            command_id: None,
                            selected: cs_selected,
                            enabled: cs_enabled,
                            disabled_reason: cs_reason,
                            role: AppBtnRole::Toggle,
                        },
                        tip_key.map(|k| tr(locale, k)),
                    ) {
                        let mut next = ef.clone();
                        next.color_space = String::from(val);
                        intents.push(UiIntent::UpdateExportFigureState(Box::new(next)));
                    }
                }
            });

            ui.add_space(tokens.metrics.space_xs);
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
mod tests {
    use super::*;

    #[test]
    fn export_preflight_surfaces_raster_shrink_warnings_before_export() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
            .expect("create data");
        app.execute_command("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "title": "G1" })).expect("create graph");
        let gs_id = app.document().graph_sheets.first().expect("created graph").id.clone();
        let ctx = Context::default();
        let issues = collect_export_preflight_issues(&ctx, &app, &[(gs_id, (120, 80))], false, 600);
        assert!(!issues.is_empty(), "expected preflight warnings for tiny high-DPI raster export");
    }

    #[test]
    fn cb_1865_batch_export_computes_per_sheet_pixel_dimensions() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
            .expect("create data");
        app.execute_command("graph.create", json!({ "sheet_id": "g-wide", "data_sheet_id": "ds-1", "title": "Wide" })).expect("wide");
        app.execute_command("graph.create", json!({ "sheet_id": "g-sq", "data_sheet_id": "ds-1", "title": "Square" })).expect("sq");
        app.execute_command("graph.setSpec", json!({ "sheet_id": "g-wide", "spec": { "canvas_size_pt": { "width": 432.0, "height": 288.0 } } }))
            .expect("6x4 in");
        app.execute_command("graph.setSpec", json!({ "sheet_id": "g-sq", "spec": { "canvas_size_pt": { "width": 288.0, "height": 288.0 } } }))
            .expect("4x4 in");
        let wide_id = SheetId::new("g-wide");
        let sq_id = SheetId::new("g-sq");
        app.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
        app.canvas_dialogs.export_figure.dpi = 300;
        app.canvas_dialogs.export_figure.width_px = 1800;
        app.canvas_dialogs.export_figure.height_px = 1200;

        let cmds = build_export_figure_commands(&app, &wide_id, true, &[wide_id.clone(), sq_id.clone()]);
        assert_eq!(cmds.len(), 2);
        assert_eq!(
            (cmds[0].1["sheet_id"].as_str(), cmds[0].1["width_px"].as_u64(), cmds[0].1["height_px"].as_u64()),
            (Some("g-wide"), Some(1800), Some(1200))
        );
        assert_eq!(
            (cmds[1].1["sheet_id"].as_str(), cmds[1].1["width_px"].as_u64(), cmds[1].1["height_px"].as_u64()),
            (Some("g-sq"), Some(1200), Some(1200))
        );
    }

    fn two_graph_export_app(second_size_pt: (f64, f64)) -> (UiApp, [SheetId; 2]) {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
            .expect("create data");
        for (id, (w, h)) in [("g-a", (432.0, 288.0)), ("g-b", second_size_pt)] {
            app.execute_command("graph.create", json!({ "sheet_id": id, "data_sheet_id": "ds-1", "title": id })).expect("graph");
            app.execute_command("graph.setSpec", json!({ "sheet_id": id, "spec": { "canvas_size_pt": { "width": w, "height": h } } })).expect("size");
        }
        let ids = [SheetId::new("g-a"), SheetId::new("g-b")];
        let doc = app.document().clone();
        app.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
        app.canvas_dialogs.open_export_figure_for_doc(&doc, &ids[0]);
        (app, ids)
    }

    fn batch_sizes(app: &UiApp, ids: &[SheetId; 2]) -> Vec<(u64, u64)> {
        build_export_figure_commands(app, &ids[0], true, ids)
            .iter()
            .map(|(_, p)| (p["width_px"].as_u64().expect("width"), p["height_px"].as_u64().expect("height")))
            .collect()
    }

    #[test]
    fn batch_raster_export_honours_chosen_width_and_keeps_each_aspect() {
        let (mut app, ids) = two_graph_export_app((288.0, 288.0));
        // 85 mm at 300 DPI.
        app.canvas_dialogs.export_figure.set_width_preserving_aspect(1004, 1.5);
        assert_eq!(batch_sizes(&app, &ids), vec![(1004, 669), (1004, 1004)]);

        app.canvas_dialogs.export_figure.lock_aspect_ratio = false;
        app.canvas_dialogs.export_figure.set_height_preserving_aspect(700, 1.5);
        assert_eq!(batch_sizes(&app, &ids), vec![(1004, 700), (1004, 700)]);
    }

    #[test]
    fn batch_raster_export_applies_a_chosen_width_equal_to_the_active_sheet_width() {
        let (mut app, ids) = two_graph_export_app((288.0, 288.0));
        app.canvas_dialogs.export_figure.set_width_preserving_aspect(1800, 1.5);
        assert_eq!(batch_sizes(&app, &ids), vec![(1800, 1200), (1800, 1800)]);
    }

    #[test]
    fn batch_raster_export_keeps_aspect_when_a_tall_sheet_hits_the_pixel_limit() {
        let (mut app, ids) = two_graph_export_app((100.0, 1000.0));
        app.canvas_dialogs.export_figure.set_width_preserving_aspect(1800, 1.5);
        assert_eq!(batch_sizes(&app, &ids), vec![(1800, 1200), (960, 9600)]);
    }
}
