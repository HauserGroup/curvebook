//! Shared prelude re-exporting the most frequently used test helpers and types across `ui_shell_suite`.
#![forbid(unsafe_code)]
#![allow(unused_imports)]

pub use std::collections::{BTreeSet, HashSet};
pub use std::path::{Path, PathBuf};
pub use std::sync::Arc;

pub use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, ColorChannelMapping, ColumnDesignHint, ColumnTable,
    ConstantValue, ContingencySpec, ContingencyTable, CurveSamplePoint, DataSheet, DescriptiveSpec, DiagnosticPlotKind, EquationDisplayMode,
    ErrorBarMetric, ErrorCode, FactorialAnovaSpec, FittedCurveOverlay, GlmFamily, GlmSpec, GraphAnnotation, GraphKind, GraphSheet,
    GraphicalDataObject, GroupedTable, HookSource, ImportLinkSpec, InfoSheet, InternalLinkKind, JournalWidthPreset, LayoutItem, LayoutSheet,
    LayoutSpec, LinkSource, LinkedDataRegion, MultipleVariablesTable, MultiplicityMethod, MultivariateSpec, NestedTable, NonlinearFitSpec,
    OneWayAnovaSpec, OneWayMethod, ProjectDocument, RectPt, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetCellRange, SheetFolderKind, SheetId, SizeChannelMapping, SubcolumnMode, SummaryMeasure, TableArchetype, TableKind, TransformAnalysisSpec,
    TwoGroupMethod, TwoGroupSpec, VariableRole, XColumnMode, XyTable,
};
pub use curvebook_engine::{ExternalPathPolicy, Session};
pub use curvebook_palette::{LineDashStyle, PaletteId, Rgba8};
pub use curvebook_render::RenderTargetSpec;
pub use curvebook_tools::GridCellCoord;
pub use curvebook_ui_egui::UiApp;
pub use curvebook_ui_egui::control_io::{dispatch_gui_action, dispatch_ui_command};
pub use curvebook_ui_egui::dialogs_canvas::{ANALYSIS_CATALOG, ActiveDialog, EditAnalysisParametersState, default_analysis_kind_for_id};
pub use curvebook_ui_egui::egui_shell::canvas_view::{CanvasViewContext, CanvasViewEguiState, render_canvas_view};
pub use curvebook_ui_egui::egui_shell::driver::{
    BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, accesskit_accessible_name, build_driver_font_definitions,
};
pub use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, check_accesskit_scrollbar_non_overlap, render_egui_shell_frame};
pub use curvebook_ui_egui::egui_shell::rasterizer::EguiSoftwareRasterizer;
pub use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;
pub use curvebook_ui_egui::egui_shell::welcome_hub::WelcomeLeftMode;
pub use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, LayoutMetrics, PendingUiIntents, ShellLayoutInput, Tokens, UiIntent};
pub use curvebook_ui_egui::grid_view::ImportOriginKind;
pub use curvebook_ui_egui::i18n::{LOCALES, LocalePreset, catalog_len, is_rtl_locale, missing_translations, tr};
pub use curvebook_ui_egui::inspect::{ScreenshotRegionTarget, ZLayer, inspect_ui_tree};
pub use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
pub use curvebook_ui_egui::menus::UI_COMMANDS;
pub use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
pub use curvebook_ui_egui::theme::{UiThemeMode, UiThemeSpec};
pub use curvebook_ui_egui::workspace_nav::ActiveWorkspacePane;
pub use egui::{Event, Key, Modifiers, Pos2, Rect, Shape, Vec2, pos2, vec2};
pub use serde_json::{Value, json};

pub use crate::common::*;
pub use crate::fixtures::*;
pub use crate::helpers::*;
