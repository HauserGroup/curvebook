#![forbid(unsafe_code)]

//! Desktop file loading, startup import orchestration, native file dialog specs,
//! native import execution, and staged batch table/figure export helpers.

use std::path::{Path, PathBuf};

use curvebook_doc::{ProjectDocument, SheetId, SubcolumnMode, TableKind};
use curvebook_engine::Session;
use curvebook_format::{
    FormatKind, FormatRegistry, ImportOptions, MAX_ARCHIVE_FILE_BYTES, instantiate_template_bytes_with_warnings, is_unpacked_project_dir,
};
use curvebook_ui_egui::control_io::host_routing::{
    is_renderable_sheet, resolve_graph_sheet_id, resolve_layout_sheet_id, resolve_renderable_sheet_id, resolve_result_sheet_id,
};
use curvebook_ui_egui::os_integration::{NativeFileDialogKind, NativeFileDialogRequest};
use serde_json::{Value, json};

use super::{DesktopHostError, DesktopWindowSession};

pub(super) fn has_unpacked_dir_suffix(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.to_ascii_lowercase().ends_with(".curvebook.d"))
}

pub(super) fn is_unpacked_project_target(path: &Path) -> bool {
    (has_unpacked_dir_suffix(path) && !path.is_file()) || is_unpacked_project_dir(path)
}

pub(super) fn next_csv_sheet_id(doc: &ProjectDocument, hint_idx: usize) -> SheetId {
    let mut seq = hint_idx.saturating_add(1);
    loop {
        let candidate = SheetId::new(format!("data-{seq}"));
        if doc.sheet_section(&candidate).is_none() {
            return candidate;
        }
        seq = seq.saturating_add(1);
    }
}

fn file_stem_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| String::from("Imported Table"), ToOwned::to_owned)
}

pub(super) enum LoadedPathPayload {
    Project {
        doc: Box<ProjectDocument>,
        archive_path: Option<PathBuf>,
        clean_archive: bool,
        import_warnings: Vec<curvebook_format::ImportWarning>,
        import_command_id: Option<&'static str>,
    },
    DelimitedTable {
        importer_id: &'static str,
        title: String,
        is_tsv: bool,
    },
}

/// Map a `.prism` / `.pzfx` / `.xlsx` path to the File › Import command that imports it
/// (`table.importPrism`, `table.importPzfx`, `table.importXlsx`), or `None` for every other extension.
pub(super) fn interchange_import_command_for_extension(path: &Path) -> Option<&'static str> {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("prism") => Some("table.importPrism"),
        Some("pzfx") => Some("table.importPzfx"),
        Some("xlsx") => Some("table.importXlsx"),
        _ => None,
    }
}

/// Result of [`open_import_mode_prompt_if_needed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportModePrompt {
    /// The window is empty and clean, so the import may replace it without asking.
    NotNeeded,
    /// The replace-or-merge prompt is now open; the caller waits for the user's answer.
    Opened,
    /// Another dialog is open, so neither the prompt nor the import may proceed (`R0.36`).
    Blocked,
}

/// Error shown when File › Import / File › Open of an interchange file is refused because another
/// dialog is already open (`R0.36`).
pub(super) const IMPORT_BLOCKED_BY_DIALOG_MESSAGE: &str = "cannot import while a dialog is open; close or finish the current dialog first";

/// Error shown when File › Open of a project or data file is refused because another dialog is
/// already open (`R0.36`).
pub(super) const OPEN_BLOCKED_BY_DIALOG_MESSAGE: &str = "cannot open files while a dialog is open; close or finish the current dialog first";

/// Map any dropped project, template, or interchange path to its replace-or-merge prompt command
/// (`project.open` for `.curvebook` / `.curvebook.d`, `project.instantiateTemplate` for `.cbtemplate`,
/// or `table.importPrism` / `table.importPzfx` / `table.importXlsx`).
pub(super) fn drop_import_mode_command_for_path(path: &Path) -> Option<&'static str> {
    if is_unpacked_project_target(path) {
        return Some("project.open");
    }
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("curvebook") => Some("project.open"),
        Some("cbtemplate") => Some("project.instantiateTemplate"),
        _ => interchange_import_command_for_extension(path),
    }
}
/// Open the replace-or-merge import prompt (`ActiveDialog::ImportProjectMode`) when importing
/// `path` with `command_id` would otherwise replace a window whose document has sheets or unsaved
/// changes. On [`ImportModePrompt::Opened`] the caller waits for the user's answer, which re-enters
/// the host as `command_id` with explicit `{ "path", "merge" }` params.
///
/// Returns [`ImportModePrompt::Blocked`] whenever any modal dialog is already open, so callers
/// never fall through to a replace import behind (or instead of) a prompt that could not be shown;
/// this matters for the macOS native menu bar, which stays live while an in-window modal is open.
///
/// Shared by File › Import, File › Open…, and file drops so all three use the same condition and prompt.
pub(super) fn open_import_mode_prompt_if_needed(win: &mut DesktopWindowSession, command_id: &str, path: &Path) -> ImportModePrompt {
    if win.app().has_open_modal() {
        return ImportModePrompt::Blocked;
    }
    let has_unsaved = win.has_unsaved_changes();
    if win.app().document().total_sheet_count() == 0 && !has_unsaved {
        return ImportModePrompt::NotNeeded;
    }
    if win.app_mut().open_import_project_mode_dialog(command_id, path.to_string_lossy().into_owned(), has_unsaved) {
        ImportModePrompt::Opened
    } else {
        ImportModePrompt::Blocked
    }
}

pub(super) fn classify_and_load_path(path: &Path) -> Result<LoadedPathPayload, DesktopHostError> {
    let registry = FormatRegistry::default_registry();
    let importer = if is_unpacked_project_target(path) { registry.importer_by_format("curvebook.d") } else { registry.importer_for_path(path) };
    let Some(importer) = importer else {
        if path.is_dir() {
            return Err(DesktopHostError::UnsupportedFile {
                path: path.to_path_buf(),
                reason: format!(
                    "unsupported directory `{}`: expected a `.curvebook.d` unpacked project bundle containing `manifest.json`",
                    path.display()
                ),
            });
        }
        let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        if ext.is_empty() {
            return Err(DesktopHostError::UnsupportedFile {
                path: path.to_path_buf(),
                reason: format!(
                    "file `{}` has no file extension; expected .curvebook, .curvebook.d, .cbtemplate, .prism, .pzfx, .xlsx, .csv, or .tsv",
                    path.display()
                ),
            });
        }
        return Err(DesktopHostError::UnsupportedFile {
            path: path.to_path_buf(),
            reason: format!(
                "unsupported file extension `.{ext}` for `{}`; expected .curvebook, .curvebook.d, .cbtemplate, .prism, .pzfx, .xlsx, .csv, or .tsv",
                path.display()
            ),
        });
    };

    let desc = importer.descriptor();
    match desc.kind {
        FormatKind::ProjectDir | FormatKind::Archive => {
            let payload = importer
                .import_path(path, &ImportOptions::default())
                .map_err(|err| DesktopHostError::InvalidInput(format!("failed to open `{}`: {err}", path.display())))?;
            let (mut doc, mut import_warnings) = payload
                .into_document_and_warnings()
                .ok_or_else(|| DesktopHostError::InvalidInput(format!("archive `{}` did not decode a project document", path.display())))?;
            import_warnings.extend(
                curvebook_engine::normalize_loaded_document(&mut doc)
                    .into_iter()
                    .map(|msg| curvebook_format::ImportWarning::new(curvebook_format::ImportWarningKind::CoercedValue, "project", msg)),
            );
            Ok(LoadedPathPayload::Project {
                doc: Box::new(doc),
                archive_path: Some(path.to_path_buf()),
                clean_archive: true,
                import_warnings,
                import_command_id: Some("project.open"),
            })
        }
        FormatKind::Template => {
            let bytes = curvebook_platform::fs::read_regular_file_bytes(path, MAX_ARCHIVE_FILE_BYTES)
                .map_err(|err| DesktopHostError::InvalidInput(format!("failed to read `{}`: {err}", path.display())))?;
            let (mut doc, loader_warnings) = instantiate_template_bytes_with_warnings(&bytes, None)
                .map_err(|err| DesktopHostError::InvalidInput(format!("failed to instantiate template `{}`: {err}", path.display())))?;
            let mut import_warnings: Vec<curvebook_format::ImportWarning> = loader_warnings
                .into_iter()
                .map(|msg| curvebook_format::ImportWarning::new(curvebook_format::ImportWarningKind::CoercedValue, "project", msg))
                .collect();
            import_warnings.extend(
                curvebook_engine::normalize_loaded_document(&mut doc)
                    .into_iter()
                    .map(|msg| curvebook_format::ImportWarning::new(curvebook_format::ImportWarningKind::CoercedValue, "project", msg)),
            );
            Ok(LoadedPathPayload::Project {
                doc: Box::new(doc),
                archive_path: None,
                clean_archive: false,
                import_warnings,
                import_command_id: Some("project.instantiateTemplate"),
            })
        }
        FormatKind::ForeignProject => {
            let payload = importer
                .import_path(path, &ImportOptions::default())
                .map_err(|err| DesktopHostError::InvalidInput(format!("failed to import `{}`: {err}", path.display())))?;
            let (doc, import_warnings) = match payload {
                curvebook_format::ImportPayload::Report(report) => curvebook_engine::services::finalize_import_report(report)
                    .map_err(|err| DesktopHostError::InvalidInput(format!("failed to finalize imported `{}`: {err}", path.display())))?,
                curvebook_format::ImportPayload::Document(doc) => (doc, Vec::new()),
                curvebook_format::ImportPayload::DataSheet(_) => {
                    return Err(DesktopHostError::InvalidInput(format!("file `{}` did not yield a project document", path.display())));
                }
            };
            let import_command_id = interchange_import_command_for_extension(path);
            Ok(LoadedPathPayload::Project { doc: Box::new(doc), archive_path: None, clean_archive: false, import_warnings, import_command_id })
        }
        FormatKind::DelimitedText => {
            let is_tsv = path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("tsv"));
            Ok(LoadedPathPayload::DelimitedTable { importer_id: desc.id, title: file_stem_title(path), is_tsv })
        }
        FormatKind::ResultTable | FormatKind::FigureVector | FormatKind::FigureRaster => Err(DesktopHostError::UnsupportedFile {
            path: path.to_path_buf(),
            reason: format!("format `{}` cannot be opened directly as a CurveBook project", desc.id),
        }),
    }
}

struct PendingDelimitedStartup {
    index: usize,
    path: PathBuf,
    importer_id: &'static str,
    title: String,
}

/// Non-fatal warnings captured while loading a startup project, template, or interchange file.
#[derive(Debug, Clone)]
pub struct StartupImportWarnings {
    pub path: PathBuf,
    pub command_id: Option<&'static str>,
    pub warnings: Vec<curvebook_format::ImportWarning>,
}

struct PrimaryStartupProject {
    source_path: PathBuf,
    doc: ProjectDocument,
    archive_path: Option<PathBuf>,
    clean_archive: bool,
    startup_warnings: Option<StartupImportWarnings>,
}

/// Load one or more startup files into a [`Session`], also returning any non-fatal import warnings
/// emitted for a primary interchange file (`.prism`, `.pzfx`, `.xlsx`) so the host can record them
/// on the newly opened window.
///
/// # Errors
/// Returns an error if multiple project files are passed, or if any path has an unsupported format
/// or fails to parse.
pub fn open_document_from_files_with_warnings(files: &[PathBuf]) -> Result<(Session, Option<StartupImportWarnings>), DesktopHostError> {
    if files.is_empty() {
        return Ok((Session::new(), None));
    }

    let registry = FormatRegistry::default_registry();
    let mut primary_project: Option<PrimaryStartupProject> = None;
    let mut delimited_files: Vec<PendingDelimitedStartup> = Vec::new();

    for (idx, path) in files.iter().enumerate() {
        match classify_and_load_path(path)? {
            LoadedPathPayload::Project { doc, archive_path, clean_archive, import_warnings, import_command_id } => {
                if let Some(first) = &primary_project {
                    return Err(DesktopHostError::InvalidInput(format!(
                        "cannot open multiple project files together (`{}` and `{}`); pass at most one project file and optional .csv/.tsv files",
                        first.source_path.display(),
                        path.display()
                    )));
                }
                let startup_warnings = (!import_warnings.is_empty()).then(|| StartupImportWarnings {
                    path: path.clone(),
                    command_id: import_command_id.or(Some("project.open")),
                    warnings: import_warnings,
                });
                primary_project = Some(PrimaryStartupProject { source_path: path.clone(), doc: *doc, archive_path, clean_archive, startup_warnings });
            }
            LoadedPathPayload::DelimitedTable { importer_id, title, .. } => {
                delimited_files.push(PendingDelimitedStartup { index: idx, path: path.clone(), importer_id, title });
            }
        }
    }

    let primary_had_project = primary_project.is_some();
    let (mut doc, pre_merge_doc, primary_archive_path, clean_archive, startup_warnings) = match primary_project {
        Some(primary) => {
            let needs_baseline = primary.archive_path.is_some() && (!delimited_files.is_empty() || !primary.clean_archive);
            let baseline = needs_baseline.then(|| primary.doc.clone());
            (primary.doc, baseline, primary.archive_path, primary.clean_archive, primary.startup_warnings)
        }
        None => (ProjectDocument::default(), None, None, false, None),
    };

    let merged_delimited = !delimited_files.is_empty();
    for item in delimited_files {
        let importer = registry
            .importer_by_format(item.importer_id)
            .ok_or_else(|| DesktopHostError::InvalidInput(format!("missing importer `{}`", item.importer_id)))?;
        let sheet_id = next_csv_sheet_id(&doc, item.index);
        let opts = ImportOptions {
            sheet_id: sheet_id.clone(),
            title: item.title,
            table_kind: TableKind::Column,
            subcolumn_mode: SubcolumnMode::Single,
            csv: None,
            xlsx: None,
        };
        let payload = importer
            .import_path(&item.path, &opts)
            .map_err(|err| DesktopHostError::InvalidInput(format!("failed to import `{}`: {err}", item.path.display())))?;
        let sheet = payload
            .into_data_sheet()
            .ok_or_else(|| DesktopHostError::InvalidInput(format!("importer `{}` did not yield a data sheet", item.importer_id)))?;
        doc.add_data_sheet(sheet).map_err(|err| DesktopHostError::InvalidInput(err.to_string()))?;
        if doc.active_sheet_id.is_none() {
            let _ = doc.select_in_navigator(&sheet_id);
        }
    }

    let mut session = Session::from_document(doc);
    if merged_delimited && primary_had_project {
        session
            .execute_typed(curvebook_engine::EngineCommand::ProjectRecalculate(curvebook_engine::cmd::project::RecalculateParams {
                include_external_links: Some(false),
                authorized_external_paths: None,
            }))
            .map_err(|err| DesktopHostError::InvalidInput(format!("failed to recalculate merged startup project: {err}")))?;
    }
    let should_mark_dirty = primary_archive_path.is_none() && (merged_delimited || primary_had_project) || !clean_archive || merged_delimited;
    if let Some(path) = primary_archive_path.clone() {
        session.set_file_path(Some(path), clean_archive && !merged_delimited);
    }
    if should_mark_dirty && !session.is_dirty() {
        let mut baseline = match (primary_archive_path.as_ref(), pre_merge_doc) {
            (Some(path), Some(doc_before)) => {
                let mut b = Session::from_document(doc_before);
                b.set_file_path(Some(path.clone()), true);
                b
            }
            _ => Session::new(),
        };
        if let Some(path) = primary_archive_path {
            baseline.set_file_path(Some(path), true);
        }
        let _ = session.collapse_atomic_group(baseline);
    }
    Ok((session, startup_warnings))
}

/// Load one or more startup files (`.curvebook`, `.curvebook.d`, `.cbtemplate`, `.prism`,
/// `.pzfx`, `.csv`, `.tsv`) into a [`Session`].
///
/// Rejects multiple project archives/templates in one window launch, merges CSV/TSV files before
/// or after a single project file, and marks the resulting session dirty whenever delimited tables
/// are merged into an opened project.
///
/// # Errors
/// Returns an error if multiple project files are passed, or if any path has an unsupported format
/// or fails to parse.
pub fn open_document_from_files(files: &[PathBuf]) -> Result<Session, DesktopHostError> {
    let (session, _) = open_document_from_files_with_warnings(files)?;
    Ok(session)
}

/// Canonical file extensions accepted by native project/data `Open...` dialogs (`classify_and_load_path`).
pub const NATIVE_OPEN_FILE_EXTENSIONS: &[&str] = &["curvebook", "cbtemplate", "prism", "pzfx", "xlsx", "csv", "tsv"];
/// Canonical file extensions accepted by native template save and instantiate dialogs.
pub const NATIVE_TEMPLATE_FILE_EXTENSIONS: &[&str] = &["cbtemplate"];
/// Default filename suggested when saving a reusable `.cbtemplate` archive.
pub const DEFAULT_TEMPLATE_FILE_NAME: &str = "untitled.cbtemplate";

pub(super) fn file_dialog_req(
    command_id: impl Into<String>,
    kind: NativeFileDialogKind,
    filter_label: impl Into<String>,
    extensions: &[&str],
    default_file_name: Option<String>,
) -> NativeFileDialogRequest {
    NativeFileDialogRequest {
        command_id: command_id.into(),
        kind,
        filter_label: filter_label.into(),
        extensions: extensions.iter().map(|s| (*s).to_owned()).collect(),
        default_file_name,
        initial_directory: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NativeExportTargetKind {
    Renderable,
    Graph,
    Layout,
    TableOrResult,
    Result,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct NativeExportSpec {
    pub(super) command: &'static str,
    pub(super) aliases: &'static [&'static str],
    pub(super) filter_label: &'static str,
    pub(super) extensions: &'static [&'static str],
    pub(super) default_name: &'static str,
    pub(super) target_kind: Option<NativeExportTargetKind>,
    pub(super) allowed_keys: &'static [&'static str],
    /// Whether this export honors `export_figure.open_folder_after_export` (`CB-370`).
    /// Kept intentionally decoupled from `curvebook_ui_egui::is_figure_export_command` (`CB-299`).
    pub(super) reveal_in_folder: bool,
}

const SVG_EXPORT_KEYS: &[&str] =
    &["pretty", "include_xml_declaration", "include_metadata", "embed_fonts", "precision", "outline_text", "transparent_bg"];
const PDF_EXPORT_KEYS: &[&str] = &["color_space", "compress_streams", "title", "outline_text", "sheet_ids"];
const PNG_EXPORT_KEYS: &[&str] = &["width_px", "height_px", "dpi", "transparent_bg", "grayscale"];
const TIFF_EXPORT_KEYS: &[&str] = &["width_px", "height_px", "dpi", "compression", "transparent_bg", "grayscale"];
const JPG_EXPORT_KEYS: &[&str] = &["width_px", "height_px", "dpi", "quality", "grayscale"];
const PPTX_EXPORT_KEYS: &[&str] = &["sheet_ids", "slide_size", "include_titles", "vector_format", "outline_text", "dpi"];
const DOCX_EXPORT_KEYS: &[&str] =
    &["figure_sheet_ids", "result_sheet_ids", "include_methods", "methods_scope", "title", "vector_format", "outline_text", "dpi"];

pub(super) const NATIVE_EXPORT_SPECS: &[NativeExportSpec] = {
    use NativeExportTargetKind::{Graph, Layout, Renderable, Result, TableOrResult};
    &[
        NativeExportSpec {
            command: "export.svg",
            aliases: &["file.export_svg"],
            filter_label: "SVG Vector",
            extensions: &["svg"],
            default_name: "figure.svg",
            target_kind: Some(Renderable),
            allowed_keys: SVG_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "export.pdf",
            aliases: &["file.export_pdf"],
            filter_label: "PDF Document",
            extensions: &["pdf"],
            default_name: "figure.pdf",
            target_kind: Some(Renderable),
            allowed_keys: PDF_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "export.png",
            aliases: &["file.export_png"],
            filter_label: "PNG Image",
            extensions: &["png"],
            default_name: "figure.png",
            target_kind: Some(Renderable),
            allowed_keys: PNG_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "export.tiff",
            aliases: &[],
            filter_label: "TIFF Image",
            extensions: &["tiff", "tif"],
            default_name: "figure.tiff",
            target_kind: Some(Renderable),
            allowed_keys: TIFF_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "export.jpg",
            aliases: &[],
            filter_label: "JPEG Image",
            extensions: &["jpg", "jpeg"],
            default_name: "figure.jpg",
            target_kind: Some(Renderable),
            allowed_keys: JPG_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "graph.exportSvg",
            aliases: &[],
            filter_label: "SVG Vector",
            extensions: &["svg"],
            default_name: "figure.svg",
            target_kind: Some(Graph),
            allowed_keys: SVG_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "graph.exportPdf",
            aliases: &[],
            filter_label: "PDF Document",
            extensions: &["pdf"],
            default_name: "figure.pdf",
            target_kind: Some(Graph),
            allowed_keys: PDF_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "graph.exportPng",
            aliases: &[],
            filter_label: "PNG Image",
            extensions: &["png"],
            default_name: "figure.png",
            target_kind: Some(Graph),
            allowed_keys: PNG_EXPORT_KEYS,
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "graph.exportEmf",
            aliases: &[],
            filter_label: "EMF Vector",
            extensions: &["emf"],
            default_name: "figure.emf",
            target_kind: Some(Graph),
            allowed_keys: &[],
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "layout.exportEmf",
            aliases: &[],
            filter_label: "EMF Vector",
            extensions: &["emf"],
            default_name: "layout.emf",
            target_kind: Some(Layout),
            allowed_keys: &[],
            reveal_in_folder: true,
        },
        NativeExportSpec {
            command: "table.exportCsv",
            aliases: &[],
            filter_label: "CSV Table",
            extensions: &["csv", "tsv"],
            default_name: "table.csv",
            target_kind: Some(TableOrResult),
            allowed_keys: &["delimiter", "decimal_separator"],
            reveal_in_folder: false,
        },
        NativeExportSpec {
            command: "analysis.exportJson",
            aliases: &[],
            filter_label: "JSON Results",
            extensions: &["json"],
            default_name: "analysis.json",
            target_kind: Some(Result),
            allowed_keys: &["pretty"],
            reveal_in_folder: false,
        },
        NativeExportSpec {
            command: "analysis.exportCsv",
            aliases: &[],
            filter_label: "CSV Results",
            extensions: &["csv", "tsv"],
            default_name: "analysis.csv",
            target_kind: Some(Result),
            allowed_keys: &["tab_id", "tab_index", "delimiter", "decimal_separator"],
            reveal_in_folder: false,
        },
        NativeExportSpec {
            command: "result.generateReport",
            aliases: &[],
            filter_label: "Methods Report",
            extensions: &["md", "txt", "tex"],
            default_name: "methods-report.md",
            target_kind: Some(Result),
            allowed_keys: &[],
            reveal_in_folder: false,
        },
        NativeExportSpec {
            command: "export.pptx",
            aliases: &[],
            filter_label: "PowerPoint Presentation",
            extensions: &["pptx"],
            default_name: "presentation.pptx",
            target_kind: None,
            allowed_keys: PPTX_EXPORT_KEYS,
            reveal_in_folder: false,
        },
        NativeExportSpec {
            command: "export.docx",
            aliases: &[],
            filter_label: "Word Document",
            extensions: &["docx"],
            default_name: "document.docx",
            target_kind: None,
            allowed_keys: DOCX_EXPORT_KEYS,
            reveal_in_folder: false,
        },
    ]
};

pub(super) fn native_export_spec_for_command(command_id: &str) -> Option<&'static NativeExportSpec> {
    NATIVE_EXPORT_SPECS.iter().find(|spec| spec.command == command_id || spec.aliases.contains(&command_id))
}

/// File extensions accepted when opening an embedded image via the native OS picker (`WF-57`).
pub const NATIVE_IMAGE_FILE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff"];

/// Returns `true` when clicking `command_id` in the native desktop window opens an OS file dialog.
#[must_use]
pub fn menu_action_triggers_native_file_dialog(command_id: &str) -> bool {
    matches!(
        command_id,
        "project.open"
            | "project.merge"
            | "file.open"
            | "file.open_unpacked_dir"
            | "project.save"
            | "file.save"
            | "project.saveAs"
            | "file.save_as"
            | "project.saveTemplate"
            | "project.instantiateTemplate"
            | "project.exportPzfx"
            | "project.exportPrism"
            | "ui.import.data.open"
            | "table.importCsv"
            | "table.importPrism"
            | "table.importPzfx"
            | "table.importXlsx"
            | "graph.insertImage"
            | "layout.insertImage"
            | "ui.export.allTablesCsv"
            | "ui.export.pzfx.open"
            | "ui.export.archive.open"
    ) || native_export_spec_for_command(command_id).is_some()
}

/// Returns `true` when an import command replaces the full active document and must detach any
/// previously associated `.curvebook` archive path so subsequent `Cmd+S` prompts cleanly.
#[must_use]
pub fn native_import_replaces_project_file_path(command_id: &str) -> bool {
    matches!(command_id, "project.instantiateTemplate" | "table.importPrism" | "table.importPzfx" | "table.importXlsx")
}

/// Execute a file-backed import or template instantiation command at `path`, optionally merging
/// into the active project (`table.importPrism`, `table.importPzfx`, `table.importXlsx`), clearing
/// the active session's archive association when replacing the full document, and recording any
/// structured import warnings into `UiApp`.
///
/// # Errors
/// Returns an error string if executing the underlying engine command fails.
pub fn execute_native_import_at_path(win: &mut DesktopWindowSession, command: &str, path: &Path, merge: bool) -> Result<(), DesktopHostError> {
    execute_native_import_at_path_with_params(win, command, path, merge, &json!({}))
}

/// Execute a file-backed import or template instantiation command at `path`, forwarding any caller
/// options from `extra_params` (such as `.xlsx` `sheets`, `sheet_indices`, `has_header`,
/// `header_rows`, `has_row_titles`, `archetype`, `subcolumn_mode`, or `include_hidden`) while
/// setting the resolved `path` and `merge` flags (`AUD-06-10`).
///
/// # Errors
/// Returns [`DesktopHostError`] if executing the underlying engine command fails.
pub fn execute_native_import_at_path_with_params(
    win: &mut DesktopWindowSession,
    command: &str,
    path: &Path,
    merge: bool,
    extra_params: &Value,
) -> Result<(), DesktopHostError> {
    let path_str = path.to_string_lossy().into_owned();
    let mut map = extra_params.as_object().cloned().unwrap_or_default();
    map.remove("new_window");
    map.insert(String::from("path"), json!(path_str));
    if matches!(command, "table.importPrism" | "table.importPzfx" | "table.importXlsx") {
        map.insert(String::from("merge"), json!(merge));
    } else {
        map.remove("merge");
    }
    let outcome = win.execute_and_journal(command, Value::Object(map))?;
    if !merge && native_import_replaces_project_file_path(command) {
        win.app_mut().session_mut().set_file_path(None, false);
        win.sync_journal_document_path();
    }
    let source_label = path.file_name().and_then(|n| n.to_str()).unwrap_or(&path_str);
    win.app_mut().record_import_warnings(command, source_label, &outcome);
    Ok(())
}

/// Maximum UTF-8 byte length of any single filename (`<stem>.<ext>`) planned by Export All Data Tables (`GAP-07-05`).
///
/// Kept safely below the 255-byte POSIX/APFS/ext4/NTFS component limit so sibling atomic staging
/// temp files (`<name>.tmp.<pid>.<seq>`) also stay well within filesystem limits.
pub(super) const MAX_EXPORT_TABLE_FILENAME_BYTES: usize = 200;

static BATCH_EXPORT_STAGE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or("")
}

/// Returns `true` when `stem` (bare or before its first `.`) is a Windows reserved device name
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1`..`COM9`, `LPT1`..`LPT9`, ASCII case-insensitive; `GAP-07-05`).
pub(super) fn is_windows_reserved_device_name(stem: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
        "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let head = stem.split('.').next().unwrap_or(stem).trim_end_matches([' ', '.']);
    RESERVED.iter().any(|&r| head.eq_ignore_ascii_case(r))
}

fn sanitize_raw_export_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_EXPORT_TABLE_FILENAME_BYTES));
    let mut last_was_sep = false;
    for ch in raw.trim().chars() {
        let is_bad = matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control();
        if is_bad {
            if !last_was_sep && !out.is_empty() {
                out.push('_');
                last_was_sep = true;
            }
        } else {
            out.push(ch);
            last_was_sep = false;
        }
    }
    out.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '_').to_owned()
}

fn sanitize_export_table_stem(title: &str, fallback_id: &str) -> String {
    let mut stem = sanitize_raw_export_stem(title);
    if stem.is_empty() {
        stem = sanitize_raw_export_stem(fallback_id);
    }
    if stem.is_empty() {
        stem = String::from("table");
    }
    if is_windows_reserved_device_name(&stem) {
        stem = format!("table_{stem}");
    }
    stem
}

fn build_bounded_export_stem(base: &str, fallback_id: &str, ext: &str, suffix: usize) -> String {
    let suffix_str = if suffix == 1 { String::new() } else { format!("-{suffix}") };
    let reserved_bytes = ext.len().saturating_add(1).saturating_add(suffix_str.len());
    let max_prefix_bytes = MAX_EXPORT_TABLE_FILENAME_BYTES.saturating_sub(reserved_bytes).max(1);

    let mut prefix = truncate_utf8_bytes(base, max_prefix_bytes).trim_end_matches(|c: char| c.is_whitespace() || c == '.' || c == '_').to_owned();
    if prefix.is_empty() {
        let fb = sanitize_export_table_stem(fallback_id, "table");
        prefix = truncate_utf8_bytes(&fb, max_prefix_bytes).trim_end_matches(|c: char| c.is_whitespace() || c == '.' || c == '_').to_owned();
    }
    if prefix.is_empty() {
        prefix = String::from("table");
    }
    if is_windows_reserved_device_name(&prefix) {
        let prefixed = format!("table_{prefix}");
        prefix = truncate_utf8_bytes(&prefixed, max_prefix_bytes).trim_end_matches(|c: char| c.is_whitespace() || c == '.' || c == '_').to_owned();
    }
    format!("{prefix}{suffix_str}")
}

/// Upper bound on `-N` suffix collision attempts per exported table (`CB-621`).
const MAX_EXPORT_NAME_SUFFIX_ATTEMPTS: usize = 100_000;

/// Whether anything already occupies `file_name` directly inside `dir` (`CB-621`).
pub(crate) fn export_entry_is_occupied_in_dir(dir: &curvebook_platform::ConfinedDir, file_name: &str) -> Result<bool, DesktopHostError> {
    dir.symlink_metadata_if_exists(Path::new(file_name))
        .map(|meta| meta.is_some())
        .map_err(|err| DesktopHostError::PathPolicy(format!("failed to inspect export target `{file_name}`: {err}")))
}

/// Plan one output file name per data table strictly within `dir` (`CB-444`, `CB-621`, `GAP-07-05`).
///
/// Tables whose sanitized titles collide under [`export_name_collision_key`] (Unicode canonical
/// normalisation plus full case-folding) get `-2`, `-3`, … suffixes so one batch never writes two
/// tables to the same file on case-insensitive or normalisation-insensitive filesystems
/// (APFS treats NFC `Café` and NFD `Café` as one name; NTFS and APFS fold case). Every filename is
/// bounded safely below 255 bytes on UTF-8 char boundaries and guards Windows reserved device names
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`). With `avoid_existing`, names already present
/// in `dir` are skipped the same way so the batch leaves every pre-existing file untouched.
pub(crate) fn plan_all_tables_export_names_in_dir(
    dir: &curvebook_platform::ConfinedDir,
    sheets: Vec<(SheetId, String)>,
    ext: &str,
    avoid_existing: bool,
) -> Result<Vec<(SheetId, String)>, DesktopHostError> {
    let mut used_stems: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut planned: Vec<(SheetId, String)> = Vec::with_capacity(sheets.len());
    for (sheet_id, title) in sheets {
        let base = sanitize_export_table_stem(&title, sheet_id.as_str());
        let mut suffix = 1usize;
        loop {
            if suffix > MAX_EXPORT_NAME_SUFFIX_ATTEMPTS {
                return Err(DesktopHostError::InvalidInput(format!(
                    "unable to find an unused export filename for table `{}` after {MAX_EXPORT_NAME_SUFFIX_ATTEMPTS} attempts",
                    sheet_id.as_str()
                )));
            }
            let candidate = build_bounded_export_stem(&base, sheet_id.as_str(), ext, suffix);
            let file_name = format!("{candidate}.{ext}");
            let free_on_disk = if avoid_existing { !export_entry_is_occupied_in_dir(dir, &file_name)? } else { true };
            if free_on_disk && used_stems.insert(export_name_collision_key(&candidate)) {
                planned.push((sheet_id, file_name));
                break;
            }
            suffix = suffix.saturating_add(1);
        }
    }
    Ok(planned)
}

/// Key under which two export file names count as the same file: canonical (NFD) decomposition,
/// full lower-casing, then NFC recomposition, so canonically equivalent spellings (NFC vs NFD) and
/// case variants map to one key (`R0.36`). Over-matching only adds a `-N` suffix; under-matching
/// would let one table overwrite another.
pub(super) fn export_name_collision_key(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    let decomposed: String = name.nfd().collect();
    decomposed.to_lowercase().nfc().collect()
}

/// Largest existing file Export All Data Tables copies as a rollback backup when the folder's
/// filesystem cannot hard-link (for example exFAT/FAT removable drives).
const MAX_EXPORT_BACKUP_COPY_BYTES: usize = 256 * 1024 * 1024;

/// Filesystem step reported to the [`write_staged_export_batch_with_hook`] test seam just before
/// it happens, so tests can inject a failure at any point of the batch (`GAP-07-05`, `R0.36`, `CB-372`).
#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(super) enum ExportBatchStep<'a> {
    /// About to rename the staged file of entry `idx` over `target`.
    Commit { idx: usize, target: &'a Path },
    /// Rolling back: about to rename `backup` back over `target` for entry `idx`.
    Restore { idx: usize, target: &'a Path, backup: &'a Path },
}

trait ExportBatchHooks {
    fn on_commit(&mut self, idx: usize, target: &Path) -> Result<(), String>;
    fn on_restore(&mut self, idx: usize, target: &Path, backup: &Path) -> Result<(), String>;
}

struct NoopExportBatchHooks;

impl ExportBatchHooks for NoopExportBatchHooks {
    fn on_commit(&mut self, _idx: usize, _target: &Path) -> Result<(), String> {
        Ok(())
    }

    fn on_restore(&mut self, _idx: usize, _target: &Path, _backup: &Path) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
struct FnExportBatchHooks<F>(F);

#[cfg(test)]
impl<F> ExportBatchHooks for FnExportBatchHooks<F>
where
    F: FnMut(ExportBatchStep<'_>) -> Result<(), String>,
{
    fn on_commit(&mut self, idx: usize, target: &Path) -> Result<(), String> {
        (self.0)(ExportBatchStep::Commit { idx, target })
    }

    fn on_restore(&mut self, idx: usize, target: &Path, backup: &Path) -> Result<(), String> {
        (self.0)(ExportBatchStep::Restore { idx, target, backup })
    }
}

/// Files that Export All Data Tables wrote, plus any rollback backup it could not remove afterwards.
#[derive(Debug, Default)]
pub(super) struct ExportBatchReport {
    pub(super) exported_files: Vec<String>,
    pub(super) leftover_files: Vec<String>,
}

/// One validated batch destination anchored inside a [`curvebook_platform::ConfinedDir`].
struct PreparedConfinedExportTarget<'a> {
    file_name: &'a str,
    display_path: PathBuf,
    bytes: &'a [u8],
    /// Whether a regular file already occupied `file_name` when the batch was prepared.
    existed: bool,
    perms: Option<curvebook_platform::ConfinedPermissions>,
}

/// Validate every destination strictly within `dir` before anything is written: no folders or
/// links, no two entries that name the same file after Unicode normalisation and case folding, and
/// no two entries that already resolve to one file on disk.
fn prepare_confined_export_targets<'a>(
    dir: &curvebook_platform::ConfinedDir,
    entries: &'a [(String, Vec<u8>)],
) -> Result<Vec<PreparedConfinedExportTarget<'a>>, DesktopHostError> {
    let mut keys: std::collections::HashSet<String> = std::collections::HashSet::with_capacity(entries.len());
    let mut existing_identities: Vec<curvebook_platform::FileIdentity> = Vec::new();
    let mut prepared = Vec::with_capacity(entries.len());
    for (file_name, bytes) in entries {
        let display_path = dir.display_root().join(file_name);
        if !keys.insert(export_name_collision_key(file_name)) {
            return Err(DesktopHostError::InvalidInput(format!(
                "cannot export `{}`: another table in this batch uses the same file name",
                display_path.display()
            )));
        }
        let (existed, perms) = match dir.symlink_metadata_if_exists(Path::new(file_name)) {
            Ok(Some(meta)) if meta.is_dir => {
                return Err(DesktopHostError::PathPolicy(format!(
                    "cannot export `{}`: destination path is an existing directory",
                    display_path.display()
                )));
            }
            Ok(Some(meta)) if meta.is_symlink || !meta.is_file => {
                return Err(DesktopHostError::PathPolicy(format!(
                    "cannot export `{}`: destination exists but is not a regular file (for example a link); move it away or choose another folder",
                    display_path.display()
                )));
            }
            Ok(Some(meta)) => {
                if let Some(id) = meta.identity {
                    if existing_identities.contains(&id) {
                        return Err(DesktopHostError::InvalidInput(format!(
                            "cannot export `{}`: two tables in this batch resolve to the same file on this disk",
                            display_path.display()
                        )));
                    }
                    existing_identities.push(id);
                }
                (true, Some(meta.permissions))
            }
            Ok(None) => (false, None),
            Err(err) => return Err(DesktopHostError::PathPolicy(format!("cannot inspect export destination `{}`: {err}", display_path.display()))),
        };
        prepared.push(PreparedConfinedExportTarget { file_name: file_name.as_str(), display_path, bytes, existed, perms });
    }
    Ok(prepared)
}

/// Keep a rollback copy of `prepared.file_name` strictly inside `dir` without moving it, so the
/// target never goes missing: an anchored hard link where supported, otherwise a synced sibling
/// copy written through [`curvebook_platform::ConfinedDir`].
fn create_confined_export_backup(
    dir: &curvebook_platform::ConfinedDir,
    prepared: &PreparedConfinedExportTarget<'_>,
) -> Result<String, DesktopHostError> {
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = BATCH_EXPORT_STAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let backup_name = format!(".cb-export-bak.{pid}.{seq}.tmp");
        match dir.hard_link(Path::new(prepared.file_name), Path::new(&backup_name)) {
            Ok(()) => return Ok(backup_name),
            Err(_) if matches!(dir.symlink_metadata_if_exists(Path::new(&backup_name)), Ok(Some(_))) => {}
            Err(_) => break,
        }
    }
    let bytes = dir.read_regular_file_bytes(Path::new(prepared.file_name), MAX_EXPORT_BACKUP_COPY_BYTES).map_err(|err| {
        DesktopHostError::InvalidInput(format!(
            "cannot keep a backup of `{}` before replacing it: {err}; nothing was exported",
            prepared.display_path.display()
        ))
    })?;
    dir.write_staged_sibling(std::ffi::OsStr::new(prepared.file_name), "cbbak", &bytes, prepared.perms.clone())
        .map(curvebook_platform::StagedConfinedSibling::into_file_name)
        .map_err(|err| {
            DesktopHostError::InvalidInput(format!(
                "cannot keep a backup of `{}` before replacing it: {err}; nothing was exported",
                prepared.display_path.display()
            ))
        })
}

/// Remove rollback backups inside `dir` that are no longer needed, returning a message for each one
/// left behind.
pub(super) fn remove_confined_export_backups(dir: &curvebook_platform::ConfinedDir, backups: &mut [Option<String>]) -> Vec<String> {
    let mut problems = Vec::new();
    for backup_name in backups.iter_mut().filter_map(Option::take) {
        if let Err(err) = dir.remove_file(Path::new(&backup_name)) {
            let backup_display = dir.display_root().join(&backup_name);
            problems.push(format!("could not remove backup `{}` ({err}); it is safe to delete", backup_display.display()));
        }
    }
    problems
}

/// Undo every committed entry in reverse order strictly inside `dir`, returning a message for each
/// step that failed.
///
/// A replaced file is restored by renaming its backup back over the target (an atomic swap, so the
/// target is never missing); a newly created file is removed.
fn rollback_confined_export_batch<H: ExportBatchHooks>(
    dir: &curvebook_platform::ConfinedDir,
    prepared: &[PreparedConfinedExportTarget<'_>],
    committed: &[usize],
    backups: &mut [Option<String>],
    hooks: &mut H,
) -> Vec<String> {
    let mut problems = Vec::new();
    for &idx in committed.iter().rev() {
        let Some(entry) = prepared.get(idx) else {
            continue;
        };
        match backups.get_mut(idx).and_then(Option::take) {
            Some(backup_name) => {
                let backup_display = dir.display_root().join(&backup_name);
                let restored = hooks
                    .on_restore(idx, &entry.display_path, &backup_display)
                    .and_then(|()| dir.rename_entry(Path::new(&backup_name), Path::new(entry.file_name)).map_err(|err| err.to_string()));
                if let Err(err) = restored {
                    problems.push(format!(
                        "could not restore `{}` ({err}); its previous contents are kept in `{}`",
                        entry.display_path.display(),
                        backup_display.display()
                    ));
                }
            }
            None => {
                if let Err(err) = dir.remove_file(Path::new(entry.file_name)) {
                    problems.push(format!("could not remove partially exported `{}` ({err})", entry.display_path.display()));
                }
            }
        }
    }
    problems.extend(remove_confined_export_backups(dir, backups));
    if let Err(err) = dir.sync_all() {
        problems.push(format!("could not sync `{}` after rollback ({err})", dir.display_root().display()));
    }
    problems
}

/// Rename every staged file over its target strictly within `dir`, stopping at the first failure.
/// Returns the indices committed so far and the error that stopped the batch, if any.
fn commit_confined_staged_exports<H: ExportBatchHooks>(
    dir: &curvebook_platform::ConfinedDir,
    prepared: &[PreparedConfinedExportTarget<'_>],
    staged: &mut [Option<curvebook_platform::StagedConfinedSibling>],
    hooks: &mut H,
) -> (Vec<usize>, Option<String>) {
    let mut committed = Vec::with_capacity(prepared.len());
    for (idx, entry) in prepared.iter().enumerate() {
        if let Err(err) = hooks.on_commit(idx, &entry.display_path) {
            return (committed, Some(err));
        }
        // A destination that was free when the batch started but is occupied now was written by
        // an earlier entry under a name this disk treats as the same, or by another program.
        if !entry.existed {
            match export_entry_is_occupied_in_dir(dir, entry.file_name) {
                Ok(true) => {
                    return (
                        committed,
                        Some(format!(
                            "cannot export `{}`: a file with this name appeared during the export (another table may map to the same file name on this disk); it was not overwritten",
                            entry.display_path.display()
                        )),
                    );
                }
                Ok(false) => {}
                Err(err) => return (committed, Some(err.to_string())),
            }
        }
        let Some(stage) = staged.get_mut(idx).and_then(Option::take) else {
            return (committed, Some(format!("internal error: no staged file for `{}`", entry.display_path.display())));
        };
        if let Err(err) = stage.persist_to(std::ffi::OsStr::new(entry.file_name)) {
            return (committed, Some(format!("failed to finalize export `{}`: {err}", entry.display_path.display())));
        }
        committed.push(idx);
    }
    if let Err(err) = dir.sync_all() {
        return (committed, Some(format!("failed to sync export folder `{}`: {err}", dir.display_root().display())));
    }
    (committed, None)
}

/// Write a batch of exported tables all-or-nothing strictly through an anchored [`curvebook_platform::ConfinedDir`]
/// (`CB-444`, `GAP-07-05`, `R0.36`).
///
/// Every destination is validated and every file is staged and synced (through
/// `curvebook-platform`) before any destination changes. Each existing destination first gets a
/// rollback backup (a hard link or copy, never a move), then each staged file is renamed over its
/// destination, so a destination is never missing even if the process dies mid-batch. If any step
/// fails, committed entries are rolled back; the error names every file the rollback could not
/// clean up, including backups that still hold a file's previous contents.
pub(super) fn write_staged_export_batch_in_dir(
    dir: &curvebook_platform::ConfinedDir,
    entries: &[(String, Vec<u8>)],
) -> Result<ExportBatchReport, DesktopHostError> {
    write_staged_export_batch_in_dir_impl(dir, entries, &mut NoopExportBatchHooks)
}

#[cfg(test)]
pub(super) fn write_staged_export_batch_in_dir_with_hook<F>(
    dir: &curvebook_platform::ConfinedDir,
    entries: &[(String, Vec<u8>)],
    hook: F,
) -> Result<ExportBatchReport, DesktopHostError>
where
    F: FnMut(ExportBatchStep<'_>) -> Result<(), String>,
{
    write_staged_export_batch_in_dir_impl(dir, entries, &mut FnExportBatchHooks(hook))
}

fn write_staged_export_batch_in_dir_impl<H: ExportBatchHooks>(
    dir: &curvebook_platform::ConfinedDir,
    entries: &[(String, Vec<u8>)],
    hooks: &mut H,
) -> Result<ExportBatchReport, DesktopHostError> {
    let prepared = prepare_confined_export_targets(dir, entries)?;

    let mut staged: Vec<Option<curvebook_platform::StagedConfinedSibling>> = Vec::with_capacity(prepared.len());
    for entry in &prepared {
        let stage = dir
            .write_staged_sibling(std::ffi::OsStr::new(entry.file_name), "cbexp", entry.bytes, entry.perms.clone())
            .map_err(|err| DesktopHostError::PathPolicy(format!("failed to stage export `{}`: {err}", entry.display_path.display())))?;
        staged.push(Some(stage));
    }

    let mut backups: Vec<Option<String>> = Vec::with_capacity(prepared.len());
    for entry in &prepared {
        let backup = if entry.existed {
            match create_confined_export_backup(dir, entry) {
                Ok(name) => Some(name),
                Err(err) => {
                    let problems = remove_confined_export_backups(dir, &mut backups);
                    return Err(DesktopHostError::InvalidInput(join_export_rollback_problems(err.to_string(), &problems)));
                }
            }
        } else {
            None
        };
        backups.push(backup);
    }

    let (committed, commit_err) = commit_confined_staged_exports(dir, &prepared, &mut staged, hooks);
    drop(staged);
    if let Some(err) = commit_err {
        let problems = rollback_confined_export_batch(dir, &prepared, &committed, &mut backups, hooks);
        return Err(DesktopHostError::InvalidInput(join_export_rollback_problems(format!("{err}; no table was exported"), &problems)));
    }

    let leftover_files = remove_confined_export_backups(dir, &mut backups);
    for problem in &leftover_files {
        eprintln!("curvebook export warning: {problem}");
    }
    Ok(ExportBatchReport { exported_files: prepared.iter().map(|entry| entry.display_path.to_string_lossy().into_owned()).collect(), leftover_files })
}

/// Write a batch of exported tables all-or-nothing (`GAP-07-05`, `R0.36`).
///
/// Opens `dir` as an anchored [`curvebook_platform::ConfinedDir`] and delegates all staging,
/// backup, commit, rollback, and sync operations to [`write_staged_export_batch_in_dir_with_hook`].
#[cfg(test)]
pub(super) fn write_staged_export_batch_with_hook<F>(
    dir: &Path,
    entries: &[(PathBuf, Vec<u8>)],
    hook: F,
) -> Result<ExportBatchReport, DesktopHostError>
where
    F: FnMut(ExportBatchStep<'_>) -> Result<(), String>,
{
    let confined = curvebook_platform::ConfinedDir::open_ambient(dir)
        .map_err(|err| DesktopHostError::PathPolicy(format!("cannot open export folder `{}`: {err}", dir.display())))?;
    let mut named: Vec<(String, Vec<u8>)> = Vec::with_capacity(entries.len());
    for (target, bytes) in entries {
        let Some(name) = target.file_name().and_then(|n| n.to_str()) else {
            return Err(DesktopHostError::InvalidInput(format!(
                "cannot export `{}`: destination path has no valid UTF-8 file name",
                target.display()
            )));
        };
        named.push((name.to_owned(), bytes.clone()));
    }
    write_staged_export_batch_in_dir_with_hook(&confined, &named, hook)
}

pub(super) fn join_export_rollback_problems(err: String, problems: &[String]) -> String {
    if problems.is_empty() { err } else { format!("{err}; rollback incomplete: {}", problems.join("; ")) }
}

pub(super) fn resolve_native_export_sheet_id_with_hint(
    doc: &ProjectDocument,
    kind: NativeExportTargetKind,
    hint: Option<&str>,
    command_id: &str,
) -> Result<SheetId, DesktopHostError> {
    if let Some(raw) = hint.map(str::trim).filter(|s| !s.is_empty()) {
        let id = SheetId::try_new(raw).map_err(|_| DesktopHostError::InvalidInput(format!("invalid target sheet id `{raw}` for `{command_id}`")))?;
        let valid = match kind {
            NativeExportTargetKind::Renderable => is_renderable_sheet(doc, &id),
            NativeExportTargetKind::Graph => doc.graph_sheet(&id).is_some(),
            NativeExportTargetKind::Layout => doc.layout_sheet(&id).is_some(),
            NativeExportTargetKind::TableOrResult => doc.data_sheet(&id).is_some() || doc.result_sheet(&id).is_some(),
            NativeExportTargetKind::Result => doc.result_sheet(&id).is_some(),
        };
        if valid {
            return Ok(id);
        }
        let exists = doc.data_sheet(&id).is_some()
            || doc.info_sheet(&id).is_some()
            || doc.result_sheet(&id).is_some()
            || doc.graph_sheet(&id).is_some()
            || doc.layout_sheet(&id).is_some();
        return Err(DesktopHostError::InvalidInput(if exists {
            format!("sheet `{raw}` is not a valid target for `{command_id}`")
        } else {
            format!("sheet `{raw}` was not found for `{command_id}`")
        }));
    }
    resolve_native_export_sheet_id(doc, kind).ok_or_else(|| DesktopHostError::InvalidInput(format!("no matching sheet available for `{command_id}`")))
}

pub(super) fn resolve_native_export_sheet_id(doc: &ProjectDocument, kind: NativeExportTargetKind) -> Option<SheetId> {
    match kind {
        NativeExportTargetKind::Renderable => resolve_renderable_sheet_id(doc),
        NativeExportTargetKind::Graph => resolve_graph_sheet_id(doc),
        NativeExportTargetKind::Layout => resolve_layout_sheet_id(doc),
        NativeExportTargetKind::TableOrResult => doc
            .active_sheet_id
            .as_ref()
            .filter(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some())
            .cloned()
            .or_else(|| doc.data_sheets.first().map(|d| d.id.clone()))
            .or_else(|| doc.result_sheets.first().map(|r| r.id.clone())),
        NativeExportTargetKind::Result => resolve_result_sheet_id(doc),
    }
}

pub(super) fn session_from_loaded_project(doc: ProjectDocument, archive_path: Option<PathBuf>, clean_archive: bool) -> Session {
    let mut session = Session::from_document(doc);
    if let Some(p) = archive_path {
        session.set_file_path(Some(p), clean_archive);
    } else if !session.is_dirty() {
        let _ = session.collapse_atomic_group(Session::new());
    }
    session
}

#[derive(Debug, Clone, Copy)]
pub(super) enum InterchangeExportKind {
    Pzfx,
    Archive,
}

impl InterchangeExportKind {
    pub(super) const fn open_command(self) -> &'static str {
        match self {
            Self::Pzfx => "ui.export.pzfx.open",
            Self::Archive => "ui.export.archive.open",
        }
    }

    pub(super) const fn export_command(self) -> &'static str {
        match self {
            Self::Pzfx => "project.exportPzfx",
            Self::Archive => "project.exportPrism",
        }
    }

    pub(super) const fn confirm_action(self) -> &'static str {
        match self {
            Self::Pzfx => "native_file_dialog.confirm_pzfx_export:ui.export.pzfx.open",
            Self::Archive => "native_file_dialog.confirm_archive_export:ui.export.archive.open",
        }
    }

    pub(super) const fn blocked_error(self) -> &'static str {
        match self {
            Self::Pzfx => "Close the active dialog before exporting to .pzfx.",
            Self::Archive => "Close the active dialog before exporting to .prism.",
        }
    }

    pub(super) const fn filter_key(self) -> &'static str {
        match self {
            Self::Pzfx => "w6.view.shell.filter_xml_project",
            Self::Archive => "w6.view.shell.filter_archive",
        }
    }

    pub(super) const fn extension(self) -> &'static str {
        match self {
            Self::Pzfx => "pzfx",
            Self::Archive => curvebook_format::registry::DESC_PRISM.id,
        }
    }

    pub(super) const fn default_file_name(self) -> &'static str {
        match self {
            Self::Pzfx => "export.pzfx",
            Self::Archive => "export.prism",
        }
    }

    pub(super) fn is_own_confirm_dialog(self, dialog: &curvebook_ui_egui::dialogs_canvas::ActiveDialog) -> bool {
        match self {
            Self::Pzfx => matches!(dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::PzfxExportConfirm { .. }),
            Self::Archive => matches!(dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::ArchiveExportConfirm { .. }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{NATIVE_EXPORT_SPECS, classify_and_load_path, menu_action_triggers_native_file_dialog, native_export_spec_for_command};
    use crate::desktop_host::DesktopHostRuntime;

    #[test]
    fn extensionless_file_reports_clear_missing_extension_message() {
        let err = match classify_and_load_path(Path::new("/tmp/readme_without_extension")) {
            Ok(_) => panic!("expected extensionless path to fail"),
            Err(err) => err,
        };
        let msg = err.to_string();
        assert!(msg.contains("has no file extension"), "unexpected error: {msg}");
        assert!(!msg.contains("`.`"), "must not format empty extension as `.`: {msg}");
    }

    #[test]
    fn native_export_spec_table_unifies_routing_and_decoupled_reveal_flag() {
        for spec in NATIVE_EXPORT_SPECS {
            for &cmd_id in std::iter::once(&spec.command).chain(spec.aliases.iter()) {
                assert!(native_export_spec_for_command(cmd_id).is_some(), "spec lookup missing `{cmd_id}`");
                assert!(menu_action_triggers_native_file_dialog(cmd_id), "dialog trigger missing `{cmd_id}`");
                assert!(DesktopHostRuntime::is_native_export_command(cmd_id), "runtime export check missing `{cmd_id}`");
            }
        }

        // CB-370 / CB-299 decoupling: OOXML exports stay covered by `is_figure_export_command`
        // for UI export-warning banners, but must NOT trigger Export Figure's `reveal_in_folder`.
        for ooxml in ["export.pptx", "export.docx"] {
            let spec = native_export_spec_for_command(ooxml).expect("ooxml spec registered");
            assert!(spec.target_kind.is_none());
            assert!(!spec.reveal_in_folder, "`{ooxml}` must not set reveal_in_folder");
            assert!(curvebook_ui_egui::is_figure_export_command(ooxml), "`{ooxml}` must remain true in CB-299 is_figure_export_command");
        }
        for fig in [
            "export.svg",
            "export.pdf",
            "export.png",
            "export.tiff",
            "export.jpg",
            "graph.exportSvg",
            "graph.exportPdf",
            "graph.exportPng",
            "graph.exportEmf",
            "layout.exportEmf",
        ] {
            assert!(native_export_spec_for_command(fig).is_some_and(|s| s.reveal_in_folder), "figure export `{fig}` must set reveal_in_folder");
        }
        for non_fig in ["table.exportCsv", "analysis.exportJson", "analysis.exportCsv", "result.generateReport"] {
            assert!(
                native_export_spec_for_command(non_fig).is_some_and(|s| !s.reveal_in_folder),
                "non-figure export `{non_fig}` must not set reveal_in_folder"
            );
        }
    }
}
