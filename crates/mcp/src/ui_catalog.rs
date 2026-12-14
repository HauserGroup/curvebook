//! Desktop UI command catalogue for headless MCP discovery (`ui: true`).
//! Generated from `crates/ui-egui/src/menus/ui_commands.rs` by `cargo xtask ui-commands`.
//! Do not edit by hand; re-run the xtask when that table changes.

/// Structural importance tier for a UI action slot or command (`docs/interface-design.md` I4.1–I4.2).
///
/// Toolbars shrink deterministically by dropping [`Self::Overflow`] slots into `"⋯"` first, then
/// [`Self::Secondary`] slots, while preserving [`Self::Primary`] until last. Each panel or modal
/// dialog exposes at most one [`Self::Primary`] action.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionRank {
    /// Main action on a surface (at most one per panel or modal dialog).
    Primary,
    /// Core contextual action kept visible while horizontal room permits.
    Secondary,
    /// Lower-frequency action that moves first into `"⋯"`, menus, or the Command Palette.
    Overflow,
}

impl ActionRank {
    /// Higher weight means higher retention priority when horizontal space shrinks.
    #[must_use]
    pub const fn retention_priority(self) -> u8 {
        match self {
            Self::Primary => 2,
            Self::Secondary => 1,
            Self::Overflow => 0,
        }
    }

    /// Returns `true` when this rank marks a surface's single primary action.
    #[must_use]
    pub const fn is_primary(self) -> bool {
        matches!(self, Self::Primary)
    }
}

/// Whether a front-end `UI_COMMANDS` action is reachable headlessly via CLI / MCP
/// (`curvebook_engine::cmd::registry()`), and why if not.
///
/// Verified by `crates/mcp` tests: every command ID listed in [`Self::Engine`] or
/// [`Self::Partial`] must be registered in `curvebook_engine::cmd::registry()`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HeadlessReach {
    /// Fully reachable headlessly via the listed engine command ID(s) in `cmd::registry()`
    /// (the UI command is a dialog launcher, menu shortcut, or thin front-end wrapper).
    Engine(&'static [&'static str]),
    /// Partially reachable headlessly: the listed engine command(s) cover the core document or
    /// export primitives, while the UI command adds front-end orchestration or OS integration.
    Partial(&'static [&'static str]),
    /// Not reachable headlessly because the action operates strictly on window, viewport, focus,
    /// layout-chrome, or interactive UI-only state.
    NeedsWindow,
    /// Not reachable headlessly because the action requires an OS service (system clipboard,
    /// native print spooler/dialog, or default web browser).
    NeedsOsService,
    /// Not reachable headlessly yet: candidate capability to expose in `curvebook_engine::cmd`.
    EngineGap,
}

impl HeadlessReach {
    /// Short machine-readable reachability status (`"yes"`, `"partial"`, or `"no"`).
    #[must_use]
    pub const fn status(self) -> &'static str {
        match self {
            Self::Engine(_) => "yes",
            Self::Partial(_) => "partial",
            Self::NeedsWindow | Self::NeedsOsService | Self::EngineGap => "no",
        }
    }

    /// Machine-readable reason when [`Self::status`] is `"no"` (`None` for `"yes"` and `"partial"`).
    #[must_use]
    pub const fn no_reason(self) -> Option<&'static str> {
        match self {
            Self::Engine(_) | Self::Partial(_) => None,
            Self::NeedsWindow => Some("needs_window"),
            Self::NeedsOsService => Some("needs_os_service"),
            Self::EngineGap => Some("engine_gap"),
        }
    }

    /// Backing `cmd::registry()` engine command ID(s), or an empty slice when none exist.
    #[must_use]
    pub const fn engine_commands(self) -> &'static [&'static str] {
        match self {
            Self::Engine(ids) | Self::Partial(ids) => ids,
            Self::NeedsWindow | Self::NeedsOsService | Self::EngineGap => &[],
        }
    }
}

/// Declarative metadata for a front-end UI command.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UiCommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub params_doc: &'static str,
    pub summary: &'static str,
    pub beginner: &'static str,
    pub rank: ActionRank,
    pub headless: HeadlessReach,
}

/// Returns `true` when `command_id` opens a dialog, wizard, or file picker to collect more input
/// before running (`docs/interface-design.md` I6.3).
///
/// Commands matching this predicate carry a trailing Unicode ellipsis (`…`, U+2026) on menu items
/// and buttons. Commands that act immediately or merely show/hide a view or panel return `false`.
#[must_use]
pub fn command_needs_more_input(command_id: &str) -> bool {
    matches!(
        command_id,
        "project.open"
            | "file.open"
            | "file.open_unpacked_dir"
            | "project.merge"
            | "project.saveAs"
            | "file.save_as"
            | "project.saveTemplate"
            | "project.instantiateTemplate"
            | "ui.import.data.open"
            | "table.importPzfx"
            | "table.importPrism"
            | "table.importCsv"
            | "table.importXlsx"
            | "ui.import.reshape.open"
            | "sheet.createData"
            | "table.paste"
            | "ui.export.figure.open"
            | "ui.export.pptx.open"
            | "ui.export.docx.open"
            | "ui.export.tableCsv.open"
            | "ui.export.allTablesCsv.open"
            | "ui.export.resultsCsv.open"
            | "analysis.exportJson"
            | "ui.export.pzfx.open"
            | "ui.export.archive.open"
            | "result.generateReport"
            | "ui.print.open"
            | "ui.sheet.find"
            | "ui.grid.excludeWithReason"
            | "app.preferences"
            | "ui.graph.create.open"
            | "ui.graph.insertModelEquation"
            | "graph.insertImage"
            | "layout.insertImage"
            | "ui.table.simulateDistributions"
            | "ui.table.convertArchetype.open"
            | "ui.table.randomizeGroups"
            | "ui.table.randomSampleRows"
            | "ui.clonePipeline.open"
            | "ui.applyPipeline.open"
            | "ui.analyze.open"
            | "analysis.add"
            | "ui.editParams.open"
            | "analysis.retargetData"
            | "ui.powerWizard.open"
            | "ui.changeGraphType.open"
            | "ui.formatPoints.open"
            | "ui.sheet.reorder.open"
            | "ui.sheet.rename.open"
            | "ui.table.decimalFormat.open"
            | "ui.table.recodeLevels.open"
            | "ui.table.insertColumnOrRows.open"
            | "ui.graph.linkConstant.open"
            | "ui.graph.pairwise.open"
            | "ui.applyStyleFrom.open"
            | "ui.graph.updateFigureStyle"
            | "ui.layout.equalizeScaling.open"
            | "ui.embeddedTable.format.open"
            | "ui.image.format.open"
    )
}

/// Front-end UI commands handled by the desktop shell (`curvebook-ui-egui`).
pub const UI_COMMANDS: &[UiCommandSpec] = &[
    UiCommandSpec {
        id: "ui.navigator.toggle",
        label: "Project Navigator",
        shortcut: "Cmd+B",
        params_doc: "{}",
        summary: "Show or hide the left Project Navigator sheet tree.",
        beginner: "Opens or closes the left sidebar listing Data, Info, Results, Graphs, and Layouts sheets.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.inspector.toggle",
        label: "Format Inspector",
        shortcut: "Cmd+Shift+I",
        params_doc: "{}",
        summary: "Show or hide the right-hand Format Inspector drawer.",
        beginner: "Opens or closes the right sidebar for styling axes, symbols, curves, and layout properties.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.inspector.open",
        label: "Open Format Inspector",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\",\"tab\":\"optional data|axes|legends|annotations|canvas\",\"axis\":\"optional x|y|y2\",\"series_index\":\"optional usize\"}",
        summary: "Open and focus the Graph Format Inspector drawer on the requested tab, axis, or series.",
        beginner: "Expands the right-hand Format Inspector for the active graph to edit series, axes, legends, annotations, or canvas settings.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.inspector.openAxes",
        label: "Format Axes",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\",\"axis\":\"optional x|y|y2\"}",
        summary: "Open the Format Inspector on the Axes tab for the active graph.",
        beginner: "Expands the right-hand Format Inspector directly on the Axes tab to adjust axis scales, limits, ticks, and breaks.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.family.toggle",
        label: "Family Pane",
        shortcut: "Cmd+Shift+L",
        params_doc: "{}",
        summary: "Show or hide the bottom linked-sheet Family Strip.",
        beginner: "Displays linked data tables, analyses, graphs, and layouts connected to the current sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.family.selectInNavigator",
        label: "Select Family in Navigator",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Highlight and reveal the active sheet's linked family in the Project Navigator.",
        beginner: "Opens the Project Navigator and selects the current sheet together with its linked upstream and downstream sheets.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.family.goToSource",
        label: "Go to Source Data",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Jump to the upstream source sheet feeding the active result, graph, or layout.",
        beginner: "Selects the primary upstream data or result sheet that feeds the current sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.family.goToDownstream",
        label: "Go to Downstream",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\",\"target_sheet_id\":\"optional SheetId\"}",
        summary: "Jump to a downstream analysis, graph, or layout linked to the active sheet.",
        beginner: "Selects the first (or requested) downstream sheet derived from the current sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.palette.open",
        label: "Open Command Palette",
        shortcut: "Cmd+K",
        params_doc: "{}",
        summary: "Open the fuzzy-searchable Cmd+K Command Palette.",
        beginner: "Type any action name, shortcut, or command ID to search and run engine or UI commands.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.sheet.find",
        label: "Find in Sheet\u{2026}",
        shortcut: "Cmd+F",
        params_doc: "{}",
        summary: "Open the floating Find bar to search cells, headers, or results in the active sheet.",
        beginner: "Search values and titles inside the active Data or Results sheet and jump between matches with Enter / Shift+Enter.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.analyze.open",
        label: "Analyze\u{2026}",
        shortcut: "Cmd+Shift+A",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Open the scientific analysis wizard for the selected data sheet.",
        beginner: "Choose a statistical test, curve fit, or data transform matched to the active table archetype.",
        rank: ActionRank::Primary,
        headless: HeadlessReach::Engine(&["analysis.run", "analyze.run", "stats.run", "fit.run", "transform.run"]),
    },
    UiCommandSpec {
        id: "ui.editParams.open",
        label: "Change Analysis Parameters\u{2026}",
        shortcut: "Cmd+Alt+P",
        params_doc: "{\"sheet_id\":\"optional ResultSheetId\"}",
        summary: "Open the Change Analysis Parameters dialog for the active or specified result sheet.",
        beginner: "Reopen and edit statistical or curve-fitting parameters for the active result sheet.",
        rank: ActionRank::Primary,
        headless: HeadlessReach::Engine(&["analysis.updateParams"]),
    },
    UiCommandSpec {
        id: "ui.changeGraphType.open",
        label: "Change Graph Type\u{2026}",
        shortcut: "Cmd+Alt+G",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\"}",
        summary: "Open the dialog to switch chart style or summary error bars.",
        beginner: "Change the active graph's plot family, bar mode, scatter overlay, or SD/SEM/CI error-bar style.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["graph.setKind", "graph.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.clonePipeline.open",
        label: "Clone Analysis Pipeline\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Open the wizard to clone a sheet and its downstream pipeline.",
        beginner: "Duplicate a data table together with its linked analyses, graphs, and formatting for new data.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["sheet.clonePipeline"]),
    },
    UiCommandSpec {
        id: "ui.applyPipeline.open",
        label: "Apply Pipeline From\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"target_sheet_ids\":\"optional [DataSheetId]\"}",
        summary: "Open the dialog to apply another table's analyses and graphs onto populated data tables.",
        beginner: "Repeat an existing table's live analyses and styled graphs onto one or more populated data tables of the same type.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["sheet.applyPipeline"]),
    },
    UiCommandSpec {
        id: "ui.zoom.in",
        label: "Zoom In",
        shortcut: "Cmd+=",
        params_doc: "{}",
        summary: "Zoom in on the active graph or layout canvas.",
        beginner: "Increases canvas zoom magnification around the center of the sheet viewport.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.zoom.out",
        label: "Zoom Out",
        shortcut: "Cmd+-",
        params_doc: "{}",
        summary: "Zoom out on the active graph or layout canvas.",
        beginner: "Decreases canvas zoom magnification so more of the sheet fits on screen.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.zoom.fitSheet",
        label: "Zoom to Fit Sheet",
        shortcut: "Cmd+0",
        params_doc: "{}",
        summary: "Reset canvas zoom so the active sheet fits the viewport.",
        beginner: "Centers and scales the current graph or layout sheet to fill the visible workspace window.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.gallery.toggle",
        label: "Sheet Gallery",
        shortcut: "",
        params_doc: "{\"folder\":\"optional all|data|info|results|graphs|layouts\",\"open\":\"optional bool\"}",
        summary: "Show or hide the multi-sheet gallery thumbnail view.",
        beginner: "Browse visual thumbnails across Data, Info, Results, Graphs, or Layouts folders in one grid.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.rulers.toggle",
        label: "Canvas Rulers",
        shortcut: "",
        params_doc: "{\"unit\":\"optional pt|in|mm\",\"visible\":\"optional bool\"}",
        summary: "Toggle physical pt/in/mm rulers around the graph and layout canvas.",
        beginner: "Displays calibrated print rulers in points, inches, or millimeters for precise figure sizing.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.pane.cycle",
        label: "Cycle Active Workspace Pane",
        shortcut: "F6",
        params_doc: "{\"reverse\":false}",
        summary: "Move keyboard focus to the next or previous workspace pane.",
        beginner: "Cycles focus between Navigator, main Sheet/Canvas, Family Strip, and Format Inspector.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.shortcut.set",
        label: "Customize Keyboard Shortcut",
        shortcut: "",
        params_doc: "{\"command_id\":\"string\",\"shortcut\":\"string\"}",
        summary: "Assign a custom key combination to an engine or UI command.",
        beginner: "Rebinds a command's keyboard shortcut after checking for conflicts with existing bindings.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.shortcut.reset",
        label: "Reset Keyboard Shortcut",
        shortcut: "",
        params_doc: "{\"command_id\":\"optional string\"}",
        summary: "Restore one or all keyboard shortcuts to built-in defaults.",
        beginner: "Clears a customized shortcut for one command, or resets every shortcut when command_id is omitted.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.locale.set",
        label: "Set UI Locale",
        shortcut: "",
        params_doc: "{\"locale\":\"en|de|es|fr|ja|ko|pt-BR|zh-CN|zh-TW|it|nl|pl|ru|tr|da|ar|he\"}",
        summary: "Switch interface language and regional number/CSV formatting.",
        beginner: "Updates UI labels, decimal separators, and RTL layout mirroring to one of the 16 supported locales.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.theme.set",
        label: "Set UI Theme Mode",
        shortcut: "",
        params_doc: "{\"mode\":\"light|dark|high_contrast\"}",
        summary: "Switch the desktop UI between Light, Dark, and High Contrast themes.",
        beginner: "Applies a light, dark, or WCAG high-contrast color palette across workspace panels and dialogs.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.screenshot",
        label: "Capture Workspace Screenshot PNG",
        shortcut: "",
        params_doc: "{\"target\":\"optional full_window|workspace|viewport|canvas|dialog\",\"width_px\":\"optional 64..=4096 (default 1024)\",\"height_px\":\"optional 64..=4096 (default 640)\",\"dpi\":\"optional 72..=600 (default 144)\",\"path\":\"optional.png\"}",
        summary: "Render the full compositor workspace layout to an RGBA PNG image.",
        beginner: "Captures the active panes, sheet view, and overlays at the requested pixel dimensions and DPI.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.event.dispatch",
        label: "Dispatch Interactive Input Event",
        shortcut: "",
        params_doc: "{\"event\":{\"PointerDown\":{\"x\":0.0,\"y\":0.0,\"button\":\"Primary\",\"modifiers\":{}}},\"metrics\":{\"logical_width\":1024.0,\"logical_height\":640.0,\"scale_factor\":1.0}}",
        summary: "Inject a synthetic pointer or keyboard event into the workspace.",
        beginner: "Simulates clicks, drags, wheel scrolls, or key presses for deterministic UI testing and automation.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.split.toggle",
        label: "Split Workspace",
        shortcut: "Cmd+\\",
        params_doc: "{\"enabled\":\"optional bool\",\"ratio\":\"optional 0.2..0.8\",\"primary_sheet_id\":\"optional SheetId\",\"secondary_sheet_id\":\"optional SheetId\"}",
        summary: "Show or resize a side-by-side split view of two sheets.",
        beginner: "Displays a primary data table alongside a linked graph or result sheet for interactive brushing.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.brush.point",
        label: "Brush Point",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"SheetId\",\"row\":0,\"col\":0,\"subcol\":0,\"clear\":\"optional bool\"}",
        summary: "Highlight a data cell and its corresponding plotted point across panes.",
        beginner: "Selects or clears a linked point highlight shared between the spreadsheet grid and active graph.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.result.copyMethodsReport",
        label: "Copy Methods Report",
        shortcut: "",
        params_doc: "{\"result_sheet_id\":\"optional ResultSheetId\",\"format\":\"optional plain|markdown|latex\"}",
        summary: "Copy reproducible statistical methods text for a result sheet.",
        beginner: "Formats assumption checks, sample sizes, test parameters, and exact citations as plain, Markdown, or LaTeX text.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Partial(&["result.generateReport"]),
    },
    UiCommandSpec {
        id: "ui.result.applyRemediation",
        label: "Diagnostic Remediation (Disabled)",
        shortcut: "",
        params_doc: "{\"result_sheet_id\":\"optional ResultSheetId\"}",
        summary: "Deprecated under diagnostics-only policy; does not create sibling analyses or mutate the project.",
        beginner: "Diagnostics remain observational only. Inspect Residuals/Diagnostics tabs or press Cmd+Alt+P to change test parameters explicitly.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.result.inspectDiagnostics",
        label: "Inspect Diagnostics",
        shortcut: "",
        params_doc: "{\"result_sheet_id\":\"optional ResultSheetId\",\"tab_id\":\"optional string\"}",
        summary: "Switch to the Diagnostics, Normal Q-Q, Residuals, Covariance, or Log-Minus-Log tab on the same ResultSheet.",
        beginner: "Jumps directly to statistical diagnostic tables on the active result sheet without altering data or creating new analyses.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.canvas.applyPreset",
        label: "Canvas Preset",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\",\"preset\":\"SingleColumn88mm|ColumnAndHalf130mm|DoubleColumn180mm|FullPagePortrait|Slide16x9|PosterPanel\",\"resize_mode\":\"KeepTypographyPt|ProportionalScale\"}",
        summary: "Resize a graph or layout sheet to a publication or slide preset.",
        beginner: "Applies standard journal column widths or 16:9 slide sizes while preserving point typography or scaling.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["graph.applyCanvasPreset", "layout.applyCanvasPreset"]),
    },
    UiCommandSpec {
        id: "ui.canvas.preflight",
        label: "Publication Preflight",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Audit figure typography, contrast, clipping, and print dimensions.",
        beginner: "Checks font sizes, axis margins, color contrast, and resolution against publication standards.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.preflightCheck"]),
    },
    UiCommandSpec {
        id: "ui.previewFilter.set",
        label: "Color Vision Preview",
        shortcut: "",
        params_doc: "{\"filter\":\"normal|deuteranopia|protanopia|tritanopia|grayscale\"}",
        summary: "Simulate color-vision deficiency or grayscale printing on the canvas.",
        beginner: "Previews graphs under deuteranopia, protanopia, tritanopia, or grayscale to verify accessible palettes.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.workspace.preset",
        label: "Workspace Presets",
        shortcut: "",
        params_doc: "{\"preset\":\"default|data_prep|modeling|publication|compact\"}",
        summary: "Apply a named workspace layout preset (Default, Data Prep, Modeling, Publication, or Compact).",
        beginner: "Reconfigures Navigator, Family Pane, and Trailing Studio visibility and widths for a specific workflow.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.workspace.reset",
        label: "Reset Workspace",
        shortcut: "",
        params_doc: "{}",
        summary: "Restore the default workspace pane visibility and widths (Navigator shown, Family collapsed).",
        beginner: "Shows the Navigator and Inspector at their default widths and collapses the Family pane.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.grid.excludeWithReason",
        label: "Exclude with Reason\u{2026}",
        shortcut: "Cmd+Shift+E",
        params_doc: "{\"sheet_id\":\"optional SheetId\",\"reason_tag\":\"optional string\",\"note\":\"optional string\"}",
        summary: "Mark selected cells as excluded with a structured reason tag and note.",
        beginner: "Excludes outlier or QC-flagged cells from calculations while keeping values visible and logged.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.excludeCellsWithReason"]),
    },
    UiCommandSpec {
        id: "ui.table.convertArchetype.open",
        label: "Convert Table Format\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Open the non-destructive table format conversion preview dialog.",
        beginner: "Reshape a table between XY, Column, Grouped, Contingency, or Survival layouts with a live diff preview.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.convertArchetype"]),
    },
    UiCommandSpec {
        id: "ui.project.openExample",
        label: "Open Example",
        shortcut: "",
        params_doc: "{\"example_id\":\"optional string (default: dose-response-4pl)\",\"force\":\"optional bool\"}",
        summary: "Open a complete, editable example project on its finished figure.",
        beginner: "Loads an untitled 4PL dose-response project with data, fit results, and a styled curve plot so you can edit values and watch them update.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::EngineGap,
    },
    UiCommandSpec {
        id: "ui.import.data.open",
        label: "Import Data\u{2026}",
        shortcut: "Cmd+Alt+I",
        params_doc: "{\"path\":\"optional string\"}",
        summary: "Import spreadsheet data (.xlsx, .csv, .tsv) with live table preview.",
        beginner: "Choose a spreadsheet file, adjust worksheet, skipped rows, headers, and table type in one preview before importing.",
        rank: ActionRank::Primary,
        headless: HeadlessReach::Engine(&["table.importCsv", "table.importXlsx"]),
    },
    UiCommandSpec {
        id: "ui.import.reshape.open",
        label: "Plate Map Editor\u{2026}",
        shortcut: "",
        params_doc: "{\"mode\":\"optional Plate96|Plate384|TidyLongPivot\"}",
        summary: "Open the interactive microplate layout and dose-response editor.",
        beginner: "Maps 96/384-well microplate values, dilution series, and controls into structured CurveBook data tables.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.importPlateMap", "table.importTidyLong"]),
    },
    UiCommandSpec {
        id: "ui.print.open",
        label: "Print\u{2026}",
        shortcut: "Cmd+P",
        params_doc: "{\"sheet_id\":\"optional SheetId\",\"copies\":\"optional u16\",\"printer\":\"optional string\",\"spool\":\"optional bool\"}",
        summary: "Open the publication-scale Print Setup dialog for graphs and layouts.",
        beginner: "Select a printer, adjust copy count or scale percentage, preview crop marks, and spool a physical-scale PDF print job.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsOsService,
    },
    UiCommandSpec {
        id: "ui.powerWizard.open",
        label: "Power and Sample Size\u{2026}",
        shortcut: "",
        params_doc: "{\"family\":\"optional PowerTestFamily\"}",
        summary: "Open the interactive 4-stage Power and Sample Size Wizard.",
        beginner: "Plan sample sizes or minimum detectable effects across 8 statistical families with live power curves and sensitivity tables.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["analysis.run", "stats.run"]),
    },
    UiCommandSpec {
        id: "ui.formatPoints.open",
        label: "Format Selected Points\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\",\"points\":\"optional array\"}",
        summary: "Open the Format Selected Points dialog to override symbol shape, color, size, or row labels.",
        beginner: "Customize individual highlighted or brushed data points on the active graph without changing the whole series.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.formatSelectedPoints"]),
    },
    UiCommandSpec {
        id: "ui.table.randomizeGroups",
        label: "Randomize Groups\u{2026}",
        shortcut: "",
        params_doc: "{\"groups\":\"optional list\",\"subject_count\":\"optional usize\",\"scheme\":\"complete_balanced|permuted_block\",\"seed\":\"optional u64\"}",
        summary: "Open the Randomize Subjects to Groups dialog for complete balanced or permuted-block assignment.",
        beginner: "Assign experimental subjects across treatment arms reproducibly and record ARRIVE randomization constants.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.randomizeGroups"]),
    },
    UiCommandSpec {
        id: "ui.table.randomSampleRows",
        label: "Sample Rows\u{2026}",
        shortcut: "",
        params_doc: "{\"source_sheet_id\":\"optional SheetId\",\"sample_size\":\"optional usize\",\"seed\":\"optional u64\",\"stratify_column\":\"optional usize\"}",
        summary: "Open the Random Sample Rows dialog for simple or stratified subsampling without replacement.",
        beginner: "Draw a reproducible subset of rows from the active table with optional proportional stratification.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.randomSampleRows"]),
    },
    UiCommandSpec {
        id: "ui.table.simulateDistributions",
        label: "Simulate Distributions\u{2026}",
        shortcut: "",
        params_doc: "{\"n_rows\":\"optional usize\",\"seed\":\"optional u64\",\"columns\":\"optional array\"}",
        summary: "Open the Simulate Distributions dialog to generate Uniform, Gaussian, LogNormal, Binomial, Poisson, or Exponential data.",
        beginner: "Create synthetic columns sampled from parametric probability distributions using an explicit random seed.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.simulateDistributions"]),
    },
    UiCommandSpec {
        id: "ui.table.openFormulaBar",
        label: "Open Formula Bar",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"column\":\"optional usize or variable title\",\"title\":\"optional string\"}",
        summary: "Focus and open the inline formula bar for a MultipleVariables column to define or inspect a formula-derived calculated variable.",
        beginner: "Click a variable column header or run this command to edit a live calculated-variable formula (`= ...`).",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.setCalculatedVariable", "table.unlinkCalculatedVariable"]),
    },
    UiCommandSpec {
        id: "ui.result.appendClusterColumn",
        label: "Append Cluster Column",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional ResultSheetId\",\"column_title\":\"optional string\"}",
        summary: "Read k-means cluster assignments from a Clustering ResultSheet and append/update a Categorical Cluster column on the source MultipleVariables table.",
        beginner: "Copy cluster labels (`Cluster 1`, `Cluster 2`, ...) back onto your source data sheet for graphing and downstream tests.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Partial(&["table.paste", "table.setCells", "table.setGroupTitles", "table.setVariableRole"]),
    },
    UiCommandSpec {
        id: "ui.graph.insertModelEquation",
        label: "Insert Fitted Model Equation\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\",\"result_sheet_id\":\"optional ResultSheetId\",\"mode\":\"substituted|symbolic\"}",
        summary: "Open the Insert Model Equation dialog to add or toggle a symbolic or substituted regression equation on a graph.",
        beginner: "Places a live model equation callout bound to an existing linear, nonlinear, or GLM fit sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.addAnnotation"]),
    },
    UiCommandSpec {
        id: "ui.graph.bubblePlot.open",
        label: "Bubble Plot Channels",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\"}",
        summary: "Open the Bubble Plot 5-channel encoding inspector (X, Y, color, size, label, convex hulls, ellipses).",
        beginner: "Map multivariate columns onto bubble position, fill palette/ramp, radius, and data-point labels.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.graph.pairwise.open",
        label: "Pairwise Comparisons\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\"}",
        summary: "Open Pairwise Comparisons to auto-add and style significance brackets from an upstream result sheet.",
        beginner: "Hook P-value stars or exact numeric p/q labels cleanly above bars and dot plots.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.addComparisonBrackets"]),
    },
    UiCommandSpec {
        id: "ui.applyStyleFrom.open",
        label: "Apply Style From\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\"}",
        summary: "Open Apply Style From to clone palette, stroke, axis, or legend styling from another graph sheet.",
        beginner: "Copy visual styling from an existing graph onto the active graph sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.applyStyleFrom"]),
    },
    UiCommandSpec {
        id: "ui.graph.updateFigureStyle",
        label: "Update to Current Figure Style",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\",\"all_graphs\":\"optional bool\"}",
        summary: "Upgrade the active graph or all legacy graphs to the current UnifiedV1 publication figure style.",
        beginner: "Updates legacy saved figures to the current unified publication style while preserving custom overrides.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.updateFigureStyle"]),
    },
    UiCommandSpec {
        id: "ui.layout.composer.open",
        label: "Page Layout Composer",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional LayoutSheetId\"}",
        summary: "Open Page Layout Composer for journal width presets, grid slots, origin alignment, and panel badges.",
        beginner: "Arrange multi-panel publication figures and add Markdown callouts on millimeter/inch presets.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["layout.create", "layout.addPanel", "layout.alignOrigins", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.export.figure.open",
        label: "Export Figure\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\",\"format\":\"svg|pdf|png|tiff|emf\",\"dpi\":\"optional 72..=2400\"}",
        summary: "Open Export Figure options for SVG, PDF, PNG, TIFF, or EMF output format, resolution, and DPI.",
        beginner: "Choose publication vector (SVG/PDF/EMF) or high-DPI raster (PNG/TIFF) export settings for the active graph or layout.",
        rank: ActionRank::Primary,
        headless: HeadlessReach::Engine(&["export.svg", "export.pdf", "export.png", "export.tiff", "graph.exportEmf", "layout.exportEmf"]),
    },
    UiCommandSpec {
        id: "app.about",
        label: "About CurveBook",
        shortcut: "",
        params_doc: "{}",
        summary: "Open the About CurveBook version and build information dialog.",
        beginner: "Displays the application version, bundled font status, and workspace licensing information.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "app.cite",
        label: "Cite CurveBook",
        shortcut: "",
        params_doc: "{}",
        summary: "Open the Cite CurveBook dialog with plain-text reference, BibTeX, and citation link.",
        beginner: "Copy a ready-to-paste software citation or BibTeX entry for the running version of CurveBook.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "app.feedback",
        label: "Send Feedback",
        shortcut: "",
        params_doc: "{}",
        summary: "Open CurveBook's GitHub issue template chooser in your default web browser.",
        beginner: "Opens GitHub in your browser so you can submit a bug report, feature request, or numerical result issue.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsOsService,
    },
    UiCommandSpec {
        id: "ui.view.rowTitles.toggle",
        label: "Row Titles",
        shortcut: "",
        params_doc: "{\"collapsed\":\"optional bool\"}",
        summary: "Toggle or explicitly expand/collapse the Row Titles column band in the data table grid.",
        beginner: "Shows or hides the Row Titles column along the left edge of the active data table.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.graph.create.open",
        label: "New Graph\u{2026}",
        shortcut: "",
        params_doc: "{\"data_sheet_id\":\"optional SheetId\",\"kind\":\"optional GraphKind\",\"one_per_data_set\":\"optional bool\",\"y_axis_title\":\"optional string\"}",
        summary: "Open the Create New Graph dialog to choose source table, graph kind, Y-axis title, or one-graph-per-data-set creation.",
        beginner: "Creates one or more graphs linked to an existing data or transform result sheet.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["graph.create"]),
    },
    UiCommandSpec {
        id: "ui.layout.equalizeScaling.open",
        label: "Equalize Scaling\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional LayoutSheetId\",\"mode\":\"optional match_smallest|match_largest|explicit_percent\",\"percent\":\"optional f64\"}",
        summary: "Open the Equalize Scaling dialog to match inner plot scaling across graph panels on a layout.",
        beginner: "Aligns visual data scale across multiple panels on a publication layout page.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["layout.equalizeScaling"]),
    },
    UiCommandSpec {
        id: "ui.gridOverlay.toggle",
        label: "Canvas Grid",
        shortcut: "",
        params_doc: "{\"visible\":\"optional bool\",\"spacing_pt\":\"optional number\"}",
        summary: "Toggle the non-exported alignment grid overlay on GraphSheet and LayoutSheet canvases.",
        beginner: "Displays a lightweight screen-only alignment grid over the figure page without affecting exports.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.embeddedTable.format.open",
        label: "Format Embedded Table\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId|LayoutSheetId\",\"annotation_index\":\"optional usize\",\"panel_index\":\"optional usize\"}",
        summary: "Open the Format Embedded Table dialog for a pasted ResultSheet or LiveTable annotation.",
        beginner: "Customize transposition, row/column titles, bold headers, borders, and font size on embedded tables.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.image.format.open",
        label: "Format Image\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId|LayoutSheetId\",\"annotation_index\":\"optional usize\",\"panel_index\":\"optional usize\"}",
        summary: "Open the Format Image dialog to edit bounds, aspect lock, rotation, 4-edge crop, and border.",
        beginner: "Resize, rotate, crop, and frame an embedded PNG, JPEG, or TIFF image.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.updateImage", "layout.updateImage"]),
    },
    UiCommandSpec {
        id: "ui.clipboard.copyForSlides",
        label: "Copy for Slides (Deprecated)",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId|LayoutSheetId\",\"dpi\":\"optional u16 (72..=1200, default 300)\"}",
        summary: "Deprecated alias for ordinary figure Copy (`edit.copy`). Copies a graph or layout figure at the requested DPI (default 300) without raw SVG XML plain-text fallback.",
        beginner: "Compatibility alias for ordinary Copy (`edit.copy`) with optional `sheet_id` and `dpi` overrides.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsOsService,
    },
    UiCommandSpec {
        id: "ui.import.warnings.open",
        label: "Import Warnings",
        shortcut: "",
        params_doc: "{}",
        summary: "Open the Import Warnings panel showing non-fatal warnings from the latest file import.",
        beginner: "Review skipped parts, notes, or formatting warnings reported when importing .pzfx files, .prism files, or .xlsx workbooks.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.export.tableCsv.open",
        label: "Export Data Table (CSV)\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\"}",
        summary: "Open CSV Export Options for the active data table (delimiter and decimal separator).",
        beginner: "Choose comma, semicolon, or tab delimiter and decimal separator before saving a data table.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.exportCsv"]),
    },
    UiCommandSpec {
        id: "ui.export.resultsCsv.open",
        label: "Export Results (CSV)\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional ResultSheetId\"}",
        summary: "Open CSV Export Options for the active result sheet (all tabs tidy or single tab, delimiter, decimal separator).",
        beginner: "Export all result tabs in tidy format or a single result tab with your preferred delimiter and decimal separator.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["analysis.exportCsv"]),
    },
    UiCommandSpec {
        id: "ui.export.allTablesCsv.open",
        label: "Export All Data Tables\u{2026}",
        shortcut: "",
        params_doc: "{}",
        summary: "Open CSV Export Options to batch-export every data table in the project to a folder.",
        beginner: "Choose delimiter and decimal separator, then pick a folder to write one CSV/TSV file per data table.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Partial(&["table.exportCsv"]),
    },
    UiCommandSpec {
        id: "ui.export.allTablesCsv",
        label: "Export All Data Tables",
        shortcut: "",
        params_doc: "{\"delimiter\":\"optional ,|;|\\t\",\"decimal_separator\":\"optional .|,\",\"on_existing\":\"optional replace|keep_both|cancel (answers the existing-files prompt)\"}",
        summary: "Export every data table in the project as one delimited file per table into a chosen folder, asking before replacing files already there.",
        beginner: "Writes one CSV or TSV file per data table into a folder you choose.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Partial(&["table.exportCsv"]),
    },
    UiCommandSpec {
        id: "ui.export.pzfx.open",
        label: ".pzfx file\u{2026}",
        shortcut: "",
        params_doc: "{}",
        summary: "Preflight and export data tables and info sheets as a .pzfx file.",
        beginner: "Saves your data tables and info sheets to .pzfx (confirming any dropped analyses, graphs, or layouts first) without changing your open .curvebook project.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["project.exportPzfx"]),
    },
    UiCommandSpec {
        id: "ui.export.archive.open",
        label: ".prism file\u{2026}",
        shortcut: "",
        params_doc: "{}",
        summary: "Preflight and export data tables, info sheets, and data-sheet floating notes as a .prism file.",
        beginner: "Saves your data tables, info sheets, and data-sheet floating notes to .prism (confirming any dropped analyses, graphs, or layouts first) without changing your open .curvebook project.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["project.exportPrism"]),
    },
    UiCommandSpec {
        id: "ui.export.pptx.open",
        label: "PowerPoint (.pptx)\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_ids\":\"optional [GraphSheetId|LayoutSheetId]\",\"slide_size\":\"optional 16:9|4:3\",\"vector_format\":\"optional svg|emf|png\"}",
        summary: "Open the PowerPoint export dialog to save graphs and layouts as slides.",
        beginner: "Choose graphs or layouts, slide aspect ratio, titles, and vector format to save a .pptx presentation.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["export.pptx"]),
    },
    UiCommandSpec {
        id: "ui.export.docx.open",
        label: "Word (.docx)\u{2026}",
        shortcut: "",
        params_doc: "{\"vector_format\":\"optional svg|emf|png\"}",
        summary: "Open the Word export dialog to save figures, result tables, and a methods report.",
        beginner: "Choose figures, analysis result tables, and optional methods text to save a .docx manuscript document.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["export.docx"]),
    },
    UiCommandSpec {
        id: "ui.table.sortRowsAsc",
        label: "Sort Rows Ascending",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"by\":\"optional column|x|row_title\",\"col\":\"optional usize\",\"subcol\":\"optional usize\",\"empty_placement\":\"optional last|first\",\"row_start\":\"optional usize\",\"row_end\":\"optional usize\"}",
        summary: "Sort rows in ascending order by the active column or X column.",
        beginner: "Sorts the active data table rows from lowest to highest (or A to Z) while keeping row values, exclusions, and row titles aligned.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.sortRows"]),
    },
    UiCommandSpec {
        id: "ui.table.sortRowsDesc",
        label: "Sort Rows Descending",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"by\":\"optional column|x|row_title\",\"col\":\"optional usize\",\"subcol\":\"optional usize\",\"empty_placement\":\"optional last|first\",\"row_start\":\"optional usize\",\"row_end\":\"optional usize\"}",
        summary: "Sort rows in descending order by the active column or X column.",
        beginner: "Sorts the active data table rows from highest to lowest (or Z to A) while keeping row values, exclusions, and row titles aligned.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.sortRows"]),
    },
    UiCommandSpec {
        id: "ui.table.sortByRowTitles",
        label: "Sort by Row Titles",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"direction\":\"optional asc|desc\",\"empty_placement\":\"optional last|first\",\"row_start\":\"optional usize\",\"row_end\":\"optional usize\"}",
        summary: "Sort rows alphabetically by their row titles.",
        beginner: "Orders rows by the Row Titles column using natural alphabetical order while keeping all data cells aligned.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.sortRows"]),
    },
    UiCommandSpec {
        id: "ui.table.clear",
        label: "Clear",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\"}",
        summary: "Clear active values in the selected grid cells of the active data table.",
        beginner: "Clears selected cells in the active data table cleanly via undoable history.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.clearCells", "table.setXCells"]),
    },
    UiCommandSpec {
        id: "ui.sheet.reorder.open",
        label: "Reorder Sheets\u{2026}",
        shortcut: "",
        params_doc: "{}",
        summary: "Open the dialog to reorder sheets within a navigator section.",
        beginner: "Lets you reorder Data, Info, Result, Graph, or Layout sheets without dragging.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["sheet.reorder"]),
    },
    UiCommandSpec {
        id: "ui.sheet.rename.open",
        label: "Rename Sheet\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\"}",
        summary: "Open the dialog to rename the active sheet.",
        beginner: "Renames the currently active Data, Info, Result, Graph, or Layout sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["sheet.rename"]),
    },
    UiCommandSpec {
        id: "ui.table.decimalFormat.open",
        label: "Decimal Format\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional SheetId\",\"col\":\"optional usize\"}",
        summary: "Open the Decimal Format dialog for display decimals, significant digits, or P-value formatting.",
        beginner: "Configures fixed decimal places for data columns or P-value/digit formatting on results.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.setDisplayDecimals", "analysis.updateParams"]),
    },
    UiCommandSpec {
        id: "ui.table.recodeLevels.open",
        label: "Recode Levels\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional MultipleVariables SheetId\",\"col\":\"optional usize\"}",
        summary: "Open the dialog to rename or merge categorical levels in a Multiple Variables column.",
        beginner: "Maps existing text categories in a Multiple Variables column to unified level names.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["table.recodeLevels"]),
    },
    UiCommandSpec {
        id: "ui.info.removeConstant",
        label: "Remove Constant",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional InfoSheetId\",\"name\":\"optional string\"}",
        summary: "Remove the selected or named constant from the active Info sheet.",
        beginner: "Deletes the currently selected metadata constant from the active Info sheet.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["info.removeConstant"]),
    },
    UiCommandSpec {
        id: "ui.graph.compactLetterDisplay",
        label: "Compact Letter Display",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\",\"enabled\":\"optional bool\",\"result_sheet_id\":\"optional ResultSheetId\"}",
        summary: "Toggle or configure compact letter display significance letters on the active categorical graph.",
        beginner: "Shows or hides letter groupings from post-hoc pairwise comparisons on bars or boxes.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["graph.setCompactLetterDisplay"]),
    },
    UiCommandSpec {
        id: "ui.layout.bringToFront",
        label: "Bring to Front",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional LayoutSheetId\",\"panel_index\":\"optional usize\"}",
        summary: "Move the selected layout item to the top of the paint stacking order.",
        beginner: "Brings the selected graph, table, image, or callout on a layout in front of all other items.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["layout.reorderPanel"]),
    },
    UiCommandSpec {
        id: "ui.layout.bringForward",
        label: "Bring Forward",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional LayoutSheetId\",\"panel_index\":\"optional usize\"}",
        summary: "Move the selected layout item one step forward in the paint stacking order.",
        beginner: "Raises the selected item one layer closer to the front on a page layout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["layout.reorderPanel"]),
    },
    UiCommandSpec {
        id: "ui.layout.sendBackward",
        label: "Send Backward",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional LayoutSheetId\",\"panel_index\":\"optional usize\"}",
        summary: "Move the selected layout item one step backward in the paint stacking order.",
        beginner: "Lowers the selected item one layer further back on a page layout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["layout.reorderPanel"]),
    },
    UiCommandSpec {
        id: "ui.layout.sendToBack",
        label: "Send to Back",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional LayoutSheetId\",\"panel_index\":\"optional usize\"}",
        summary: "Move the selected layout item to the bottom of the paint stacking order.",
        beginner: "Sends the selected item behind all other items on a page layout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["layout.reorderPanel"]),
    },
    UiCommandSpec {
        id: "ui.table.insertColumnOrRows.open",
        label: "Insert Column or Rows\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"column\":\"optional bool\"}",
        summary: "Open the dialog to insert blank rows or a new column into the active data table.",
        beginner: "Inserts empty rows or adds a new dataset/variable column cleanly at your cursor or at the end.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::Engine(&["table.insertColumn", "table.insertRows"]),
    },
    UiCommandSpec {
        id: "ui.graph.goToSourceData",
        label: "Go to Source Data",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId\"}",
        summary: "Navigate from the active graph directly to its primary source data table.",
        beginner: "Jumps from a graph back to the underlying Data or Result table it plots.",
        rank: ActionRank::Secondary,
        headless: HeadlessReach::NeedsWindow,
    },
    UiCommandSpec {
        id: "ui.graph.linkConstant.open",
        label: "Link Constant\u{2026}",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional GraphSheetId|LayoutSheetId\"}",
        summary: "Open the constant picker to embed or link an Info or Result constant on the active figure or layout.",
        beginner: "Inserts a live value hook referencing an Info constant or fitted parameter into a figure or layout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.addAnnotation", "graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.setFont",
        label: "Text Font",
        shortcut: "",
        params_doc: "{\"font_family\":\"string\"}",
        summary: "Set the font family for the selected text annotation or callout.",
        beginner: "Changes the font family (Sans, Serif, or Mono) on the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.setSize",
        label: "Text Size",
        shortcut: "",
        params_doc: "{\"font_size_pt\":\"number\"}",
        summary: "Set an explicit font size in points for the selected text annotation or callout.",
        beginner: "Applies an explicit point size to the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.larger",
        label: "Increase Text Size",
        shortcut: "",
        params_doc: "{}",
        summary: "Increase the font size of the selected text annotation or callout by 2 pt.",
        beginner: "Steps up the text size of the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.smaller",
        label: "Decrease Text Size",
        shortcut: "",
        params_doc: "{}",
        summary: "Decrease the font size of the selected text annotation or callout by 2 pt.",
        beginner: "Steps down the text size of the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.toggleBold",
        label: "Bold Text",
        shortcut: "",
        params_doc: "{}",
        summary: "Bold or unbold the selected text annotation or callout.",
        beginner: "Switches bold weight on or off for the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.toggleItalic",
        label: "Italic Text",
        shortcut: "",
        params_doc: "{}",
        summary: "Italicize or unitalicize the selected text annotation or callout.",
        beginner: "Switches italic style on or off for the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.toggleUnderline",
        label: "Underline Text",
        shortcut: "",
        params_doc: "{}",
        summary: "Underline or un-underline the selected text annotation or callout.",
        beginner: "Switches underline decoration on or off for the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.setColor",
        label: "Text Color",
        shortcut: "",
        params_doc: "{\"color\":\"#RRGGBB\"}",
        summary: "Set the foreground color for the selected text annotation or callout.",
        beginner: "Applies a hex color to the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.text.setAlign",
        label: "Align Text",
        shortcut: "",
        params_doc: "{\"align\":\"left|center|right\"}",
        summary: "Set horizontal text alignment (left, center, or right) on the selected text annotation or callout.",
        beginner: "Aligns lines within the selected graph text box or layout callout.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::Engine(&["graph.setSpec", "layout.setSpec"]),
    },
    UiCommandSpec {
        id: "ui.analyze.quick",
        label: "Quick Analysis",
        shortcut: "",
        params_doc: "{\"sheet_id\":\"optional DataSheetId\",\"preset\":\"optional AnalysisKind\"}",
        summary: "Run an archetype-matched preset statistical or curve-fitting analysis on the active data table.",
        beginner: "Immediately runs the primary recommended analysis for the active table archetype.",
        rank: ActionRank::Primary,
        headless: HeadlessReach::Engine(&["analysis.run"]),
    },
    UiCommandSpec {
        id: "app.manual",
        label: "User Manual",
        shortcut: "",
        params_doc: "{}",
        summary: "Open the offline CurveBook User Manual guide.",
        beginner: "Opens the built-in scientist guide covering tables, analyses, graphs, and keyboard shortcuts.",
        rank: ActionRank::Overflow,
        headless: HeadlessReach::NeedsWindow,
    },
];
