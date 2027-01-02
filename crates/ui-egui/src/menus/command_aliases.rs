//! Canonical English scientific search aliases for Engine (`cmd::registry()`) and UI (`UI_COMMANDS`)
//! commands (`docs/design-philosophy.md` DP2.3, `docs/interface-design.md` I4.3, Decision #7, `R36.6`).
//!
//! Kept in a sibling module to [`super::ui_commands`] so `curvebook-ui-nav::ui_commands` stays slim
//! while every alias target ID is validated against the live registries in unit tests.
//! Paired localized synonyms live as `syn.<id>` rows in `crates/ui-egui/locales/catalog.tsv`.

/// Canonical English scientific and workflow search aliases attached to one command ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandAliasSpec {
    pub command_id: &'static str,
    pub aliases: &'static [&'static str],
}

/// Canonical English scientific aliases covering high-frequency Engine and UI commands.
///
/// Strictly neutral scientific terminology (zero competitor product names per `docs/clean-room.md`).
pub const COMMAND_ALIASES: &[CommandAliasSpec] = &[
    // =========================================================================
    // Project, Files, Import & Export
    // =========================================================================
    CommandAliasSpec { command_id: "project.new", aliases: &["new project", "blank project", "start fresh", "empty workspace"] },
    CommandAliasSpec { command_id: "file.new", aliases: &["new file", "blank project", "new workspace"] },
    CommandAliasSpec { command_id: "project.open", aliases: &["open file", "load project", ".curvebook", "open workspace"] },
    CommandAliasSpec { command_id: "file.open_unpacked_dir", aliases: &["open unpacked", ".curvebook.d", "unpacked folder", "open directory"] },
    CommandAliasSpec { command_id: "project.save", aliases: &["save file", "write project", ".curvebook"] },
    CommandAliasSpec { command_id: "file.save_as", aliases: &["save as", "save copy", "duplicate file", "write copy"] },
    CommandAliasSpec { command_id: "project.merge", aliases: &["combine projects", "append project", "import sheets from project"] },
    CommandAliasSpec { command_id: "project.saveTemplate", aliases: &["template", ".cbtemplate", "reusable workflow"] },
    CommandAliasSpec { command_id: "project.instantiateTemplate", aliases: &["from template", ".cbtemplate", "new from template"] },
    CommandAliasSpec { command_id: "project.recalculate", aliases: &["recompute", "refresh all", "update results", "recalc"] },
    CommandAliasSpec { command_id: "project.createCheckpoint", aliases: &["snapshot", "milestone", "save version", "bookmark"] },
    CommandAliasSpec { command_id: "project.listCheckpoints", aliases: &["snapshots", "history", "versions"] },
    CommandAliasSpec { command_id: "project.restoreCheckpoint", aliases: &["revert snapshot", "rollback", "restore version"] },
    CommandAliasSpec { command_id: "ui.project.openExample", aliases: &["sample project", "demo", "4PL example", "dose response example"] },
    CommandAliasSpec { command_id: "ui.import.data.open", aliases: &["import", "CSV", "TSV", "Excel", ".xlsx", "spreadsheet", "load data"] },
    CommandAliasSpec { command_id: "table.importCsv", aliases: &["import CSV", "TSV", "delimited", "comma separated", "tab separated"] },
    CommandAliasSpec { command_id: "table.importXlsx", aliases: &["Excel", ".xlsx", "workbook", "spreadsheet import"] },
    CommandAliasSpec { command_id: "table.importPzfx", aliases: &["import .pzfx", ".pzfx file", "XML project"] },
    CommandAliasSpec { command_id: "table.importPrism", aliases: &["import .prism", ".prism file", "archive import"] },
    CommandAliasSpec {
        command_id: "ui.import.reshape.open",
        aliases: &["plate map", "96-well", "384-well", "microplate", "ELISA", "dilution series", "tidy pivot"],
    },
    CommandAliasSpec { command_id: "table.importPlateMap", aliases: &["96-well", "384-well", "microplate", "ELISA", "well plate"] },
    CommandAliasSpec { command_id: "table.importTidyLong", aliases: &["long format", "pivot wider", "tidy data", "reshape"] },
    CommandAliasSpec { command_id: "ui.import.warnings.open", aliases: &["import log", "import issues", "warnings"] },
    CommandAliasSpec {
        command_id: "ui.export.figure.open",
        aliases: &["export", "PDF", "SVG", "PNG", "TIFF", "EMF", "save figure", "vector", "raster", "DPI", "publication figure"],
    },
    CommandAliasSpec { command_id: "export.pdf", aliases: &["export", "PDF", "vector PDF", "CMYK", "print PDF", "publication"] },
    CommandAliasSpec { command_id: "export.svg", aliases: &["export", "SVG", "vector graphics", "scalable vector"] },
    CommandAliasSpec { command_id: "export.png", aliases: &["export", "PNG", "raster image", "bitmap", "DPI", "transparent"] },
    CommandAliasSpec { command_id: "export.tiff", aliases: &["export", "TIFF", "TIF", "lossless raster", "journal image"] },
    CommandAliasSpec { command_id: "export.jpg", aliases: &["export", "JPEG", "JPG", "raster image"] },
    CommandAliasSpec { command_id: "graph.exportPdf", aliases: &["export", "PDF", "graph PDF"] },
    CommandAliasSpec { command_id: "graph.exportSvg", aliases: &["export", "SVG", "graph SVG"] },
    CommandAliasSpec { command_id: "graph.exportPng", aliases: &["export", "PNG", "graph PNG"] },
    CommandAliasSpec { command_id: "graph.exportEmf", aliases: &["export", "EMF", "vector metafile"] },
    CommandAliasSpec { command_id: "layout.exportEmf", aliases: &["export", "EMF", "layout metafile"] },
    CommandAliasSpec { command_id: "ui.export.pptx.open", aliases: &["export", "PowerPoint", "slides", "presentation", ".pptx"] },
    CommandAliasSpec { command_id: "export.pptx", aliases: &["export", "PowerPoint", "slides", ".pptx"] },
    CommandAliasSpec { command_id: "ui.export.docx.open", aliases: &["export", "Word", "manuscript", "report", ".docx"] },
    CommandAliasSpec { command_id: "export.docx", aliases: &["export", "Word", "manuscript", ".docx"] },
    CommandAliasSpec { command_id: "ui.export.tableCsv.open", aliases: &["export", "CSV", "TSV", "data table", "spreadsheet"] },
    CommandAliasSpec { command_id: "table.exportCsv", aliases: &["export", "CSV", "TSV", "table export"] },
    CommandAliasSpec { command_id: "ui.export.resultsCsv.open", aliases: &["export", "results CSV", "statistics table"] },
    CommandAliasSpec { command_id: "analysis.exportCsv", aliases: &["export", "results CSV", "analysis table"] },
    CommandAliasSpec { command_id: "analysis.exportJson", aliases: &["export", "JSON", "structured results"] },
    CommandAliasSpec { command_id: "ui.export.allTablesCsv.open", aliases: &["export", "batch CSV", "all tables"] },
    CommandAliasSpec { command_id: "ui.export.pzfx.open", aliases: &["export", ".pzfx", ".pzfx file"] },
    CommandAliasSpec { command_id: "project.exportPzfx", aliases: &["export", ".pzfx", ".pzfx file"] },
    CommandAliasSpec { command_id: "ui.export.archive.open", aliases: &["export", ".prism", ".prism file"] },
    CommandAliasSpec { command_id: "project.exportPrism", aliases: &["export", ".prism", ".prism file"] },
    CommandAliasSpec { command_id: "ui.print.open", aliases: &["print", "hardcopy", "page setup", "PDF print"] },
    CommandAliasSpec { command_id: "ui.canvas.preflight", aliases: &["preflight", "check figure", "font size audit", "export check"] },
    CommandAliasSpec { command_id: "graph.preflightCheck", aliases: &["preflight", "publication audit", "clipping check"] },
    // =========================================================================
    // Analysis, Curve Fitting, Statistics & Transforms
    // =========================================================================
    CommandAliasSpec {
        command_id: "ui.analyze.open",
        aliases: &[
            "analyze",
            "curve fit",
            "regression",
            "IC50",
            "EC50",
            "dose response",
            "4PL",
            "5PL",
            "t-test",
            "Mann-Whitney",
            "Welch",
            "ANOVA",
            "Kaplan-Meier",
            "survival",
            "Cox",
            "PCA",
            "normalize",
            "baseline",
            "outlier",
            "ROUT",
            "statistics",
        ],
    },
    CommandAliasSpec { command_id: "ui.analyze.quick", aliases: &["quick analyze", "recommended analysis", "auto analyze"] },
    CommandAliasSpec { command_id: "analyze.run", aliases: &["recalculate analyses", "recompute", "refresh results"] },
    CommandAliasSpec { command_id: "analysis.run", aliases: &["run analysis", "statistics", "curve fit", "transform"] },
    CommandAliasSpec { command_id: "analysis.add", aliases: &["add analysis", "new analysis", "statistical test"] },
    CommandAliasSpec {
        command_id: "fit.run",
        aliases: &[
            "curve fit",
            "regression",
            "nonlinear regression",
            "linear regression",
            "IC50",
            "EC50",
            "dose response",
            "4PL",
            "5PL",
            "Michaelis-Menten",
            "Hill",
            "Boltzmann",
            "Gaussian",
            "exponential",
            "fit model",
        ],
    },
    CommandAliasSpec {
        command_id: "stats.run",
        aliases: &[
            "t-test",
            "Mann-Whitney",
            "Welch",
            "Wilcoxon",
            "ANOVA",
            "Kruskal-Wallis",
            "Kaplan-Meier",
            "survival",
            "Cox",
            "PCA",
            "correlation",
            "chi-square",
            "Fisher",
            "ROC",
            "outlier",
            "ROUT",
            "Grubbs",
            "normality",
            "Shapiro-Wilk",
            "hypothesis test",
            "p-value",
        ],
    },
    CommandAliasSpec {
        command_id: "transform.run",
        aliases: &[
            "normalize",
            "baseline",
            "remove baseline",
            "log transform",
            "log10",
            "transpose",
            "AUC",
            "smooth",
            "derivative",
            "integrate",
            "fraction of total",
            "prune",
        ],
    },
    CommandAliasSpec {
        command_id: "stats.pvalueStack",
        aliases: &["p-value adjustment", "FDR", "Bonferroni", "Holm-Sidak", "Benjamini-Hochberg", "q-value", "multiplicity"],
    },
    CommandAliasSpec {
        command_id: "ui.editParams.open",
        aliases: &["parameters", "change test", "post-hoc", "Tukey", "Dunnett", "multiplicity", "confidence interval", "reconfigure"],
    },
    CommandAliasSpec { command_id: "analysis.updateParams", aliases: &["parameters", "change settings", "edit analysis"] },
    CommandAliasSpec { command_id: "analysis.retargetData", aliases: &["change data", "switch input table", "rebind source"] },
    CommandAliasSpec {
        command_id: "ui.powerWizard.open",
        aliases: &[
            "power analysis",
            "sample size",
            "statistical power",
            "MDE",
            "minimum detectable effect",
            "study planning",
            "retrodesign",
            "design analysis",
            "Type S",
            "exaggeration ratio",
            "Type M",
        ],
    },
    CommandAliasSpec {
        command_id: "ui.result.copyMethodsReport",
        aliases: &["methods report", "methods section", "manuscript text", "LaTeX", "Markdown", "reproducible methods"],
    },
    CommandAliasSpec {
        command_id: "ui.result.copyAiBundle",
        aliases: &["copy for ai", "ai summary", "markdown bundle", "assistant summary", "analysis summary"],
    },
    CommandAliasSpec { command_id: "result.generateReport", aliases: &["methods report", "export methods", "statistical summary"] },
    CommandAliasSpec { command_id: "ui.result.inspectDiagnostics", aliases: &["residuals", "Q-Q plot", "assumptions", "diagnostics", "normality"] },
    CommandAliasSpec { command_id: "ui.result.appendClusterColumn", aliases: &["k-means labels", "cluster assignment", "append clusters"] },
    // =========================================================================
    // Sheets, Data Tables & Editing
    // =========================================================================
    CommandAliasSpec { command_id: "edit.undo", aliases: &["undo", "revert", "step back"] },
    CommandAliasSpec { command_id: "edit.redo", aliases: &["redo", "reapply", "step forward"] },
    CommandAliasSpec {
        command_id: "sheet.createData",
        aliases: &["new table", "data table", "XY", "Column", "Grouped", "Survival", "Contingency", "Nested", "Multiple Variables"],
    },
    CommandAliasSpec { command_id: "sheet.delete", aliases: &["remove sheet", "delete table", "delete graph"] },
    CommandAliasSpec { command_id: "sheet.duplicate", aliases: &["copy sheet", "clone sheet"] },
    CommandAliasSpec { command_id: "sheet.duplicateFamily", aliases: &["family", "duplicate family", "copy family", "clone linked sheets"] },
    CommandAliasSpec { command_id: "ui.clonePipeline.open", aliases: &["clone workflow", "duplicate pipeline", "repeat experiment"] },
    CommandAliasSpec { command_id: "ui.applyPipeline.open", aliases: &["apply workflow", "batch analyze", "reuse pipeline"] },
    CommandAliasSpec { command_id: "sheet.freeze", aliases: &["lock table", "lock result", "read-only", "protect raw data", "freeze snapshot"] },
    CommandAliasSpec { command_id: "sheet.unfreeze", aliases: &["unlock table", "unlock result", "make editable", "unfreeze snapshot"] },
    CommandAliasSpec { command_id: "sheet.setColorTag", aliases: &["highlight sheet", "color tag", "sheet color", "clear tag"] },
    CommandAliasSpec { command_id: "sheet.addFloatingNote", aliases: &["sticky note", "comment", "memo", "annotation note"] },
    CommandAliasSpec { command_id: "ui.sheet.find", aliases: &["find", "search cells", "find in table", "find and replace"] },
    CommandAliasSpec { command_id: "ui.select.all", aliases: &["select all", "highlight table", "all cells"] },
    CommandAliasSpec { command_id: "ui.select.row", aliases: &["select row", "highlight row", "entire row"] },
    CommandAliasSpec { command_id: "ui.select.column", aliases: &["select column", "highlight column", "entire column"] },
    CommandAliasSpec { command_id: "ui.select.xColumn", aliases: &["select X", "select time column", "X column", "elapsed time"] },
    CommandAliasSpec { command_id: "ui.select.excludedCells", aliases: &["select excluded", "find excluded", "outliers", "masked cells"] },
    CommandAliasSpec { command_id: "ui.sheet.rename.open", aliases: &["rename", "change title"] },
    CommandAliasSpec { command_id: "ui.sheet.reorder.open", aliases: &["move sheet", "sort sheets", "arrange navigator"] },
    CommandAliasSpec { command_id: "table.paste", aliases: &["paste special", "clipboard import", "paste values"] },
    CommandAliasSpec { command_id: "table.pasteTranspose", aliases: &["transpose paste", "swap rows columns paste"] },
    CommandAliasSpec { command_id: "table.pasteLink", aliases: &["live link", "linked cells", "paste reference"] },
    CommandAliasSpec {
        command_id: "ui.grid.excludeWithReason",
        aliases: &["exclude", "outlier", "mask cell", "flag point", "audit exclusion", "omit value"],
    },
    CommandAliasSpec { command_id: "table.excludeCellsWithReason", aliases: &["exclude", "outlier", "flag cell", "audit exclusion"] },
    CommandAliasSpec { command_id: "table.exclusionAuditReport", aliases: &["exclusions", "audit trail", "omitted values"] },
    CommandAliasSpec { command_id: "ui.table.convertArchetype.open", aliases: &["convert table", "reshape", "change table type"] },
    CommandAliasSpec { command_id: "ui.table.sortRowsAsc", aliases: &["sort ascending", "order rows", "A to Z", "smallest to largest"] },
    CommandAliasSpec { command_id: "ui.table.sortRowsDesc", aliases: &["sort descending", "reverse order", "Z to A", "largest to smallest"] },
    CommandAliasSpec { command_id: "ui.table.sortByRowTitles", aliases: &["sort labels", "alphabetical rows"] },
    CommandAliasSpec { command_id: "ui.table.reverseRows", aliases: &["reverse rows", "flip order", "invert rows", "upside down"] },
    CommandAliasSpec { command_id: "ui.table.deleteRows", aliases: &["remove rows", "drop rows", "delete row"] },
    CommandAliasSpec { command_id: "ui.table.deleteColumns", aliases: &["remove column", "drop column", "delete col", "delete columns"] },
    CommandAliasSpec {
        command_id: "ui.table.fillSeries.open",
        aliases: &["fill series", "sequence", "linear series", "geometric series", "autofill", "dose series"],
    },
    CommandAliasSpec { command_id: "ui.table.randomizeGroups", aliases: &["randomization", "ARRIVE", "block randomization", "assign arms"] },
    CommandAliasSpec { command_id: "ui.table.randomSampleRows", aliases: &["subsample", "stratified sample", "random rows"] },
    CommandAliasSpec { command_id: "ui.table.simulateDistributions", aliases: &["Monte Carlo", "random numbers", "Gaussian", "Poisson", "Binomial"] },
    CommandAliasSpec { command_id: "ui.table.openFormulaBar", aliases: &["formula", "calculated column", "derived variable", "expression"] },
    CommandAliasSpec { command_id: "ui.table.decimalFormat.open", aliases: &["decimals", "significant digits", "rounding", "p-value format"] },
    CommandAliasSpec { command_id: "ui.table.recodeLevels.open", aliases: &["rename categories", "merge levels", "categorical recode"] },
    CommandAliasSpec { command_id: "ui.table.insertColumnOrRows.open", aliases: &["add column", "add rows", "insert data"] },
    // =========================================================================
    // Graphs, Plots & Layouts
    // =========================================================================
    CommandAliasSpec {
        command_id: "ui.graph.create.open",
        aliases: &[
            "new graph",
            "plot",
            "chart",
            "heatmap",
            "volcano",
            "forest plot",
            "bar chart",
            "box plot",
            "violin plot",
            "scatter plot",
            "histogram",
            "Kaplan-Meier",
            "Bland-Altman",
            "bubble plot",
            "estimation plot",
        ],
    },
    CommandAliasSpec {
        command_id: "ui.changeGraphType.open",
        aliases: &[
            "graph type",
            "chart type",
            "plot style",
            "heatmap",
            "volcano",
            "forest plot",
            "bar",
            "box",
            "violin",
            "scatter",
            "error bars",
            "SD",
            "SEM",
        ],
    },
    CommandAliasSpec {
        command_id: "graph.setKind",
        aliases: &["chart type", "heatmap", "volcano", "forest plot", "bar", "box", "violin", "scatter"],
    },
    CommandAliasSpec { command_id: "ui.inspector.open", aliases: &["format graph", "style", "colors", "symbols", "error bars", "legend", "palette"] },
    CommandAliasSpec { command_id: "ui.inspector.openAxes", aliases: &["axes", "log scale", "axis limits", "ticks", "broken axis", "axis range"] },
    CommandAliasSpec { command_id: "graph.setAxes", aliases: &["axes", "log scale", "axis limits", "ticks", "broken axis"] },
    CommandAliasSpec { command_id: "graph.setRegressionOverlay", aliases: &["curve overlay", "confidence band", "prediction band", "fit line"] },
    CommandAliasSpec { command_id: "ui.graph.pairwise.open", aliases: &["significance brackets", "p-value stars", "asterisks", "pairwise"] },
    CommandAliasSpec { command_id: "ui.graph.compactLetterDisplay", aliases: &["CLD", "significance letters", "grouping letters", "Piepho"] },
    CommandAliasSpec { command_id: "ui.graph.insertModelEquation", aliases: &["equation label", "fitted formula", "R-squared", "model equation"] },
    CommandAliasSpec { command_id: "ui.graph.bubblePlot.open", aliases: &["bubble plot", "multivariate encoding", "color ramp", "symbol size"] },
    CommandAliasSpec { command_id: "ui.formatPoints.open", aliases: &["highlight point", "selected points", "point color", "point symbol"] },
    CommandAliasSpec { command_id: "ui.applyStyleFrom.open", aliases: &["copy style", "clone styling", "match graph style"] },
    CommandAliasSpec { command_id: "edit.copyGraphStyle", aliases: &["copy graph style", "copy formatting", "copy visual style"] },
    CommandAliasSpec { command_id: "edit.pasteGraphStyle", aliases: &["paste graph style", "paste formatting", "apply visual style"] },
    CommandAliasSpec { command_id: "ui.layout.distribute", aliases: &["equalize gaps", "distribute panels", "even spacing", "uniform gap"] },
    CommandAliasSpec { command_id: "ui.graph.updateFigureStyle", aliases: &["publication style", "upgrade figure style", "UnifiedV1"] },
    CommandAliasSpec { command_id: "ui.graph.linkConstant.open", aliases: &["hook constant", "live value", "info constant"] },
    CommandAliasSpec { command_id: "graph.linkAxes", aliases: &["sync axes", "shared axis range", "match scale"] },
    CommandAliasSpec { command_id: "ui.layout.composer.open", aliases: &["page layout", "multi-panel", "figure panel", "journal width"] },
    CommandAliasSpec { command_id: "layout.create", aliases: &["new layout", "multi-panel figure", "combine graphs"] },
    CommandAliasSpec {
        command_id: "ui.info.create",
        aliases: &["new info", "info sheet", "experiment metadata", "constants sheet", "protocol notes"],
    },
    CommandAliasSpec { command_id: "info.create", aliases: &["new info", "info sheet", "experiment metadata", "constants sheet", "protocol notes"] },
    CommandAliasSpec { command_id: "ui.layout.equalizeScaling.open", aliases: &["match panel scale", "equalize plot size"] },
    CommandAliasSpec { command_id: "layout.alignOrigins", aliases: &["align axes", "align panels", "plot origins"] },
    CommandAliasSpec { command_id: "ui.canvas.applyPreset", aliases: &["journal size", "single column", "double column", "16:9 slide", "poster"] },
    CommandAliasSpec { command_id: "ui.embeddedTable.format.open", aliases: &["embedded table", "result table on graph", "live table"] },
    CommandAliasSpec { command_id: "ui.image.format.open", aliases: &["crop image", "rotate image", "micrograph", "gel photo", "blot"] },
    // =========================================================================
    // Workspace, Appearance, Accessibility & Help
    // =========================================================================
    CommandAliasSpec { command_id: "ui.palette.open", aliases: &["command palette", "quick search", "jump to", "find command"] },
    CommandAliasSpec { command_id: "ui.navigator.toggle", aliases: &["sidebar", "sheet list", "project tree", "navigator"] },
    CommandAliasSpec { command_id: "ui.inspector.toggle", aliases: &["inspector", "right panel", "properties", "format drawer"] },
    CommandAliasSpec {
        command_id: "ui.family.toggle",
        aliases: &["family", "family pane", "family strip", "lineage", "linked sheets", "dependencies"],
    },
    CommandAliasSpec { command_id: "ui.family.selectInNavigator", aliases: &["family", "select family", "lineage", "linked sheets"] },
    CommandAliasSpec { command_id: "ui.family.goToSource", aliases: &["family", "source table", "upstream", "linked sheets"] },
    CommandAliasSpec { command_id: "ui.family.goToDownstream", aliases: &["family", "downstream", "derived sheets", "linked sheets"] },
    CommandAliasSpec { command_id: "ui.split.toggle", aliases: &["split view", "side by side", "compare sheets", "two panes"] },
    CommandAliasSpec { command_id: "ui.gallery.toggle", aliases: &["thumbnails", "sheet gallery", "overview grid"] },
    CommandAliasSpec { command_id: "ui.rulers.toggle", aliases: &["rulers", "millimeters", "inches", "points"] },
    CommandAliasSpec { command_id: "ui.gridOverlay.toggle", aliases: &["alignment grid", "snap grid", "canvas grid"] },
    CommandAliasSpec { command_id: "ui.zoom.in", aliases: &["magnify", "enlarge", "zoom in"] },
    CommandAliasSpec { command_id: "ui.zoom.out", aliases: &["shrink", "zoom out"] },
    CommandAliasSpec { command_id: "ui.zoom.fitSheet", aliases: &["fit to window", "reset zoom", "zoom fit"] },
    CommandAliasSpec { command_id: "view.zoomActualSize", aliases: &["actual print size", "actual size", "physical size", "100% zoom"] },
    CommandAliasSpec { command_id: "ui.theme.set", aliases: &["dark mode", "light mode", "high contrast", "theme", "appearance"] },
    CommandAliasSpec { command_id: "ui.locale.set", aliases: &["language", "locale", "translation", "decimal comma", "region"] },
    CommandAliasSpec {
        command_id: "ui.previewFilter.set",
        aliases: &["colorblind", "CVD", "deuteranopia", "protanopia", "tritanopia", "grayscale", "accessibility"],
    },
    CommandAliasSpec { command_id: "ui.workspace.preset", aliases: &["workspace layout", "modeling layout", "publication layout"] },
    CommandAliasSpec { command_id: "ui.workspace.reset", aliases: &["default layout", "reset panels"] },
    CommandAliasSpec { command_id: "ui.shortcut.set", aliases: &["keybindings", "hotkeys", "keyboard shortcuts", "rebind"] },
    CommandAliasSpec { command_id: "ui.shortcut.reset", aliases: &["reset hotkeys", "default shortcuts"] },
    CommandAliasSpec { command_id: "app.about", aliases: &["version", "build info", "license", "about"] },
    CommandAliasSpec { command_id: "app.cite", aliases: &["citation", "BibTeX", "reference", "cite software"] },
    CommandAliasSpec { command_id: "app.manual", aliases: &["help", "documentation", "guide", "manual"] },
    CommandAliasSpec { command_id: "app.feedback", aliases: &["bug report", "feature request", "issue", "feedback"] },
    CommandAliasSpec { command_id: "help.copy_troubleshooting_info", aliases: &["diagnostics", "system info", "debug info"] },
];

/// Return the canonical English scientific aliases registered for `command_id` (empty slice if none).
#[must_use]
pub fn command_aliases(command_id: &str) -> &'static [&'static str] {
    COMMAND_ALIASES.iter().find(|spec| spec.command_id == command_id).map_or(&[], |spec| spec.aliases)
}

/// Look up the localized `syn.<command_id>` synonym string from `catalog.tsv` for `locale`.
#[must_use]
pub fn localized_command_synonyms(locale: &str, command_id: &str) -> Option<&'static str> {
    crate::i18n::synonym_for_locale(locale, command_id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{COMMAND_ALIASES, command_aliases, localized_command_synonyms};
    use crate::dialogs_canvas::ANALYSIS_CATALOG;
    use crate::i18n;
    use crate::menus::UI_COMMANDS;

    #[test]
    fn every_command_alias_id_exists_in_engine_or_ui_registry_without_duplicates() {
        let engine_reg = curvebook_engine::cmd::registry();
        let ui_ids: HashSet<&str> = UI_COMMANDS.iter().map(|s| s.id).collect();
        let mut seen = HashSet::new();

        assert!(!COMMAND_ALIASES.is_empty(), "COMMAND_ALIASES must not be empty");
        for spec in COMMAND_ALIASES {
            assert!(seen.insert(spec.command_id), "duplicate command_id `{}` in COMMAND_ALIASES", spec.command_id);
            let known = engine_reg.get(spec.command_id).is_some() || ui_ids.contains(spec.command_id);
            assert!(known, "unknown command_id `{}` in COMMAND_ALIASES (not in cmd::registry() or UI_COMMANDS)", spec.command_id);
            assert!(!spec.aliases.is_empty(), "COMMAND_ALIASES entry `{}` must have at least one alias", spec.command_id);
            for &alias in spec.aliases {
                assert!(!alias.trim().is_empty(), "blank alias on `{}`", spec.command_id);
            }
        }
    }

    #[test]
    fn every_syn_command_key_in_catalog_resolves_to_a_registered_target() {
        let engine_reg = curvebook_engine::cmd::registry();
        let ui_ids: HashSet<&str> = UI_COMMANDS.iter().map(|s| s.id).collect();
        let analysis_ids: HashSet<&str> = ANALYSIS_CATALOG.iter().map(|a| a.id).collect();

        let mut syn_count = 0usize;
        for key in i18n::all_keys() {
            let Some(target) = key.strip_prefix("syn.") else {
                continue;
            };
            syn_count += 1;
            if target.starts_with("eq.") {
                continue;
            }
            let valid = engine_reg.get(target).is_some() || ui_ids.contains(target) || analysis_ids.contains(target);
            assert!(valid, "`{key}` in catalog.tsv does not match any command, analysis, or equation family");
        }
        assert!(syn_count >= 100, "expected >= 100 syn.* entries in catalog.tsv, got {syn_count}");
    }

    #[test]
    fn spot_check_canonical_english_and_localized_command_synonyms() {
        assert!(command_aliases("fit.run").contains(&"IC50"));
        assert!(command_aliases("fit.run").contains(&"curve fit"));
        assert!(command_aliases("stats.run").contains(&"Welch"));
        assert!(command_aliases("ui.export.figure.open").contains(&"PDF"));
        assert!(command_aliases("ui.export.figure.open").contains(&"SVG"));
        assert!(command_aliases("nonexistent.cmd").is_empty());

        let de_export = localized_command_synonyms("de", "ui.export.figure.open").expect("de export synonyms");
        assert!(de_export.contains("Vektorgrafik") && de_export.contains("PDF"));
        let ja_fit = localized_command_synonyms("ja", "fit.run").expect("ja fit synonyms");
        assert!(ja_fit.contains("カーブフィット") && ja_fit.contains("4PL"));
    }
}
