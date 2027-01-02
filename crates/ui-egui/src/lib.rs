//! Thin desktop and browser UI shell for CurveBook: project navigator, typed data/results
//! spreadsheet grid, statistical parameter dialogs, graph/layout canvas, menus, localization and
//! local JSON-lines control channel.
//!
//! Layer L6 front-end crate: panels inspect engine state and mutate sessions solely by dispatching
//! commands. Governing spec: `docs/evidence/user-interface.md`, `docs/control-protocol.md`, and `docs/development.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)] // Legacy dense layout/UI/lexer indexing (FA-SEC23-03); string_slice remains denied and all 14 I/O/boundary/app crates enforce workspace indexing_slicing = "deny".

mod app_commands;
mod app_methods;
pub mod control_io;
pub mod dialogs_canvas;
pub mod egui_shell;
pub(crate) use curvebook_ui_os::font_discovery;
mod fresh_seed;
pub mod grid_view;
mod headless_render;
pub mod i18n;
pub mod import_state;
pub mod inspect;
pub mod interaction;
pub mod menus;
pub mod modal_predicates;
pub use curvebook_ui_os::{UiOsError, os_integration};
pub mod search_engine;
mod shell_state;
pub use curvebook_ui_state::{error, font_book, power_wizard, text_bridge, theme};
mod workspace_prefs;

pub use curvebook_chart::{ChartScene, PointPt, PreflightIssue, SourceCellId};
pub use curvebook_format::VirtualWorkspaceFolder;
pub use curvebook_palette::CanvasPreviewFilter;
pub use curvebook_render::{RasterImage, RenderError, RenderTargetSpec};
pub use curvebook_tools::{Cursor, GridCellCoord, GridVisibleWindow};
pub use curvebook_ui_nav::{search_match, workspace_nav};
pub use serde_json;

pub use control_io::{
    CONTROL_AUTH_TOKEN_BYTES, CONTROL_HTTP_FORBIDDEN_RESPONSE, ControlAuth, ControlLoopAction, ControlPostRequestContext, ControlRecordedStep,
    ControlRequest, ControlResponse, MAX_CONTROL_LINE_BYTES, MAX_CONTROL_TOKEN_BYTES, PrintJobSpec, PrintSpoolOutput, dispatch_gui_action,
    dispatch_ui_command, handle_control_line, handle_control_line_with_action, is_http_request_line, parse_control_port, parse_control_request,
    serve_control_stream, serve_control_stream_with_quit, serve_control_stream_with_quit_and_hook, serve_control_stream_with_quit_and_token,
};
pub use control_io::{
    bind_control_tcp_listener, build_control_stream_evict_hook, run_control_tcp_server, serve_control_listener, serve_control_listener_with_hook,
    validate_loopback_addr,
};
pub use dialogs_canvas::{
    ActiveDialog, AssumptionDiagnosticBanner, CanvasDialogState, ConvertArchetypeDialogState, CsvExportOptionsState, CsvExportTargetKind,
    ExcludeWithReasonDialogState, InsertModelEquationDialogState, NoticeKey, NoticeSeverity, PrintDialogState, RandomSampleRowsDialogState,
    RandomizeGroupsDialogState, RemediationKind, SimulateDistributionsDialogState, SplitWorkspaceState, StatusNotice, notice_key_for_command,
};
pub use error::UiError;
pub use grid_view::GridViewState;
#[cfg(any(test, feature = "test-support"))]
pub use headless_render::{EguiSurfaceA11yEntry, EguiSurfaceCapture, EguiSurfaceScanner};
pub use i18n::{
    BETA_ACTIVE_LOCALES, LOCALES, LocalePreset, is_beta_active_locale, is_draft_translation_locale, locale_display_name, locale_picker_label,
    normalize_beta_gui_locale, normalize_locale, tr, tr_or_fallback,
};
pub use import_state::{
    ImportCommitMode, ImportOriginKind, ImportReshapeMode, ImportReshapeState, ImportState, ImportWizardStage, SpreadsheetFileKind,
    SpreadsheetImportDestination, SpreadsheetImportRequest, SpreadsheetImportTrigger, SpreadsheetPreviewSnapshot, SpreadsheetPreviewTable,
    SpreadsheetReshapeKind, SpreadsheetReshapeOptions, SpreadsheetRowFilterMode, SpreadsheetRowFilterOptions, SpreadsheetSourceLinkOptions,
    XlsxSheetInfo,
};
pub use inspect::{ImportWarningsSnapshot, ParityReport, ParityViolation, ScreenshotRegionTarget, UiTreeSnapshot, ZLayer};
pub use inspect::{inspect_ui_tree, inspect_ui_tree_for_metrics};
pub use interaction::{
    CanvasDragTarget, InlineEditorState, InlineEditorTarget, InteractionControllerState, KeyModifiers, LayoutResizeHandle, PointerButton,
    UiEventOutcome, UiInputEvent, ViewportMetrics, build_shortcut_candidates, dispatch_mouse_wheel, dispatch_ui_event,
};
pub use menus::{
    ActionRank, CommandTooltip, CuratedMenuNode, CuratedMenuSection, DESKTOP_HOST_ROUTED_COMMANDS, HeadlessReach, MenuSectionTooltips,
    ShortcutBinding, ShortcutExecution, ShortcutMatch, ShortcutRegistry, ShortcutScope, TOOLBAR_BUTTONS, ToolbarButtonSpec, ToolbarButtonTooltip,
    UI_COMMANDS, UiCommandSpec, command_tooltip, curated_menu_bar, default_command_action_rank, format_shortcut_for_os, format_shortcut_for_platform,
    is_desktop_host_routed_command, menu_bar_tooltips, normalize_shortcut_combo, toolbar_caption_command_id, toolbar_tooltips,
};
pub use modal_predicates::ControlEnablement;
pub use os_integration::{
    ClipboardBundle, FIGURE_CLIPBOARD_DPI, GITHUB_FEEDBACK_URL, MANUAL_BASE_URL, MANUAL_TOPIC_URLS, ManualTopic, ManualTopicSpec,
    OsAdapterAvailability, OsAdapterStatus, PlatformClipboardAdapter, PlatformUrlOpener, SystemPlatformClipboardAdapter, SystemPlatformUrlOpener,
    build_cf_html_payload, discover_os_printers, open_allowlisted_external_url, open_github_issue_url, open_os_print_preview_dialog,
    open_os_print_preview_dialog_titled, open_os_system_print_dialog_titled, read_os_clipboard_pdf_bytes, read_os_clipboard_text,
    validate_external_url, validate_github_issue_url,
};
#[cfg(any(test, feature = "test-support"))]
pub use os_integration::{StubPlatformClipboardAdapter, StubPlatformUrlOpener};
pub use os_integration::{
    read_os_pasteboard, submit_os_print_job, submit_os_print_job_with_copies, submit_os_print_pdf_bytes, submit_os_print_pdf_bytes_with_copies,
    write_os_clipboard_bundle, write_os_pasteboard,
};
pub use power_wizard::{PowerWizardStage, PowerWizardState};
#[cfg(any(test, feature = "test-support"))]
pub use text_bridge::DesktopTextMeasurer;
pub use text_bridge::{FontFamilyKind, MeasuredTextMetrics, ShapedGlyphRun, ShapedTextLine, TextMeasurer, UiTextStyle};
pub use theme::{DerivedUiPalette, FontBook, ThemeSeeds, UiThemeMode, UiThemeSpec};
pub use workspace_nav::{NavigatorEntry, WorkspaceNavState};
pub use workspace_prefs::{
    BOOL_PREF_SPECS, BoolPrefSpec, CURRENT_UI_PREFERENCES_VERSION, DEFAULT_INSPECTOR_WIDTH_PT, DEFAULT_NAV_SPLIT_FRACTION,
    DEFAULT_NAVIGATOR_WIDTH_PT, DEFAULT_UI_SCALE, MAX_DISPLAY_PPI_OVERRIDE, MAX_INSPECTOR_WIDTH_PT, MAX_NAV_SPLIT_FRACTION, MAX_NAVIGATOR_WIDTH_PT,
    MAX_RECENT_FILES, MAX_RECENT_FOLDERS, MAX_UI_SCALE, MIN_DISPLAY_PPI_OVERRIDE, MIN_INSPECTOR_WIDTH_PT, MIN_NAV_SPLIT_FRACTION,
    MIN_NAVIGATOR_WIDTH_PT, MIN_UI_SCALE, NumberFormatPreference, RecentItemsPreferences, UI_SCALE_STEP, WorkspaceLayoutFingerprint,
    WorkspaceLayoutPreferences, WorkspacePreset, WorkspacePresetFingerprint, clamp_nav_split_fraction, clamp_ui_scale,
    extract_alt_selects_menu_bar_from_preferences_extra, extract_compact_toolbar_from_preferences_extra,
    extract_descriptive_default_from_preferences_extra, extract_display_ppi_override_from_preferences_extra,
    extract_export_figure_default_from_preferences_extra, extract_import_wizard_preset_from_preferences_extra,
    extract_number_format_from_preferences_extra, extract_recent_items_from_preferences_extra, extract_ui_scale_from_preferences_extra,
    extract_workspace_layout_from_preferences_extra, load_bool_pref_specs, migrate_preferences_value_with_ui_scale, normalize_nav_split_fraction_opt,
    sanitize_display_ppi_override, write_alt_selects_menu_bar_to_preferences_extra, write_changed_bool_pref_specs,
    write_compact_toolbar_to_preferences_extra, write_descriptive_default_to_preferences_extra, write_display_ppi_override_to_preferences_extra,
    write_export_figure_default_to_preferences_extra, write_import_wizard_preset_to_preferences_extra, write_number_format_to_preferences_extra,
    write_recent_items_to_preferences_extra, write_ui_scale_to_preferences_extra, write_workspace_layout_to_preferences_extra,
};

pub(crate) use shell_state::BatchUndoTracker;
pub use shell_state::{
    ActiveModalKind, BackgroundCommandCommit, ImportWarningItem, ImportWarningsState, UiApp, UiAppRollbackSnapshot, UiShellState,
    bundled_fonts_enabled, encode_egui_control_response, format_pzfx_export_status_summary,
};

#[cfg(test)]
mod tests;

pub use curvebook_ui_state::{FIGURE_EXPORT_WARNING_PREFIX, format_figure_export_warnings_banner, is_figure_export_command};

#[cfg(test)]
mod reset_ephemeral_tests {
    use curvebook_doc::SheetId;

    use super::*;

    #[test]
    fn reset_ephemeral_project_state_clears_live_egui_inline_editors_and_menus() {
        let mut app = UiApp::new();
        let sid = SheetId::new("data-1");
        let cell_buf = |txt: &str| egui_shell::data_grid::GridInlineEditBuffer {
            sheet_id: SheetId::new("data-1"),
            target: egui_shell::data_grid::GridInlineEditTarget::ColumnTitle { col: 0 },
            draft: String::from(txt),
            focused_once: true,
        };
        app.egui_views.column_grid.inline_edit = Some(cell_buf("42"));
        app.egui_views.center_stage.secondary_column_grid.inline_edit = Some(cell_buf("99"));
        app.egui_views.canvas_view.inline_text_session =
            Some(curvebook_tools::InlineTextSession::start(curvebook_tools::InlineTextTarget::GraphTitle { sheet_id: sid.clone() }, "Hi"));
        app.egui_views.canvas_view.inline_symbol_popover_open = true;
        app.egui_views.center_stage.secondary_canvas_view.inline_text_session =
            Some(curvebook_tools::InlineTextSession::start(curvebook_tools::InlineTextTarget::GraphTitle { sheet_id: sid.clone() }, "Sec"));
        app.egui_views.canvas_view.graph_context_menu = Some((sid.clone(), None, egui::Pos2::ZERO, [0.0, 0.0]));
        app.egui_views.canvas_view.layout_context_menu = Some((sid, None, egui::Pos2::ZERO));

        app.reset_ephemeral_project_state();

        assert!(app.egui_views.column_grid.inline_edit.is_none());
        assert!(app.egui_views.center_stage.secondary_column_grid.inline_edit.is_none());
        assert!(app.egui_views.canvas_view.inline_text_session.is_none());
        assert!(!app.egui_views.canvas_view.inline_symbol_popover_open);
        assert!(app.egui_views.center_stage.secondary_canvas_view.inline_text_session.is_none());
        assert!(app.egui_views.canvas_view.graph_context_menu.is_none());
        assert!(app.egui_views.canvas_view.layout_context_menu.is_none());

        // An X-cell editor must not survive into the next project in either pane, even if that project has a
        // table with the same id.
        let xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 2).unwrap();
        let mut xy_doc = curvebook_doc::ProjectDocument::new("Aux Reset").unwrap();
        let xy_id = SheetId::new("xy-aux-reset");
        xy_doc.add_data_sheet(curvebook_doc::DataSheet::new(xy_id.clone(), "XY", curvebook_doc::TableArchetype::Xy(xy)).unwrap()).unwrap();
        xy_doc.active_sheet_id = Some(xy_id.clone());
        let mut xy_app = UiApp::from_session(curvebook_engine::Session::from_document(xy_doc));

        let ctx = egui::Context::default();
        let x_buf = |txt: &str| egui_shell::data_grid::GridInlineEditBuffer {
            sheet_id: xy_id.clone(),
            target: egui_shell::data_grid::GridInlineEditTarget::XCell { row: 0, subcol: 0 },
            draft: String::from(txt),
            focused_once: true,
        };
        xy_app.egui_views.column_grid.inline_edit = Some(x_buf("42.5"));
        xy_app.egui_views.center_stage.secondary_column_grid.inline_edit = Some(x_buf("99.5"));
        xy_app.egui_views.column_grid.kept_edits.push(x_buf("7.5"));

        xy_app.reset_ephemeral_project_state();
        assert_eq!(xy_app.egui_views.column_grid.aux_reset_epoch, 1);
        assert_eq!(xy_app.egui_views.center_stage.secondary_column_grid.aux_reset_epoch, 1);

        let tokens = egui_shell::Tokens::default();
        let mut primary_state = std::mem::take(&mut xy_app.egui_views.column_grid);
        let mut secondary_state = std::mem::take(&mut xy_app.egui_views.center_stage.secondary_column_grid);
        let mut meta = egui_shell::FrameInspectMeta::default();
        let mut intents = egui_shell::PendingUiIntents::default();
        let output = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 480.0))), ..Default::default() },
            |ui| {
                let left = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 480.0));
                let right = egui::Rect::from_min_size(egui::pos2(400.0, 0.0), egui::vec2(400.0, 480.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                    let _ = egui_shell::data_grid::render_data_grid_for_sheet(
                        ui,
                        &xy_app,
                        Some(&xy_id),
                        &mut primary_state,
                        egui_shell::data_grid::DataGridRenderContext::new(&tokens, false).with_pane_salt("primary"),
                        &mut meta,
                        &mut intents,
                    );
                });
                ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
                    let _ = egui_shell::data_grid::render_data_grid_for_sheet(
                        ui,
                        &xy_app,
                        Some(&xy_id),
                        &mut secondary_state,
                        egui_shell::data_grid::DataGridRenderContext::new(&tokens, false).with_pane_salt("secondary"),
                        &mut meta,
                        &mut intents,
                    );
                });
            },
        );
        output.drop_without_applying_deltas();
        assert!(primary_state.inline_edit.is_none() && secondary_state.inline_edit.is_none());
        assert!(primary_state.kept_edits.is_empty() && secondary_state.kept_edits.is_empty());
        assert!(intents.is_empty(), "an edit of the closed project must not reach the next one: {:?}", intents.intents());
    }
}
