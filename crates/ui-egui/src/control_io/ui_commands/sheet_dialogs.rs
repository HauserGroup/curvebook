//! Sheet dialog descriptor table, dialog open handlers, export/print dialog dispatch, and
//! shell action modal openers.

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_render::TiffCompression;
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::control_io::params::{
    bad_input_pointer_err, has_non_null_key, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param, opt_usize_param,
    parse_selected_points_with_subcols, reject_unknown_keys, resolve_renderable_sheet_id, resolve_sheet_id_param, resolve_target_data_id,
    resolve_target_graph_id, resolve_target_layout_id, resolve_target_result_sheet_id, resolve_target_sheet_matching,
};
use crate::dialogs_canvas::{ActiveDialog, ExportFigureFormat};
use crate::error::UiError;
use crate::grid_view::ImportReshapeMode;
use crate::workspace_nav::WelcomeMode;

pub(in crate::control_io) use super::dialog_params::active_dialog_name;
use super::dialog_params::{
    apply_create_graph_params, apply_equalize_scaling_params, apply_insert_model_equation_params, apply_power_wizard_params,
    apply_random_sample_rows_params, apply_randomize_groups_params, apply_simulate_distributions_params,
};
pub(super) use super::dialog_params::{
    dispatch_ui_app_manual, dispatch_ui_decimal_format_open, dispatch_ui_fill_series_open, dispatch_ui_insert_col_or_rows_open,
    dispatch_ui_recode_levels_open, dispatch_ui_sheet_rename_open, dispatch_ui_sheet_reorder_open,
};

const CREATE_GRAPH_ID_KEYS: &[&str] = &["data_sheet_id", "source_sheet_id", "sheet_id", "sheetId"];

#[derive(Clone, Copy)]
enum SheetDialogTarget {
    None,
    ActiveUnfrozenData,
    ActiveDataSource,
    Analyzable,
    Graph,
    Layout,
    Renderable,
}

impl SheetDialogTarget {
    const fn kind_label(self) -> &'static str {
        match self {
            Self::None => "dialog",
            Self::ActiveUnfrozenData | Self::ActiveDataSource => "data sheet",
            Self::Analyzable => "data or analyzable sheet",
            Self::Graph => "graph sheet",
            Self::Layout => "layout sheet",
            Self::Renderable => "graph or layout sheet",
        }
    }

    const fn default_response_id_key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::ActiveUnfrozenData | Self::Renderable => Some("sheet_id"),
            Self::ActiveDataSource | Self::Analyzable => Some("source_sheet_id"),
            Self::Graph => Some("graph_sheet_id"),
            Self::Layout => Some("layout_sheet_id"),
        }
    }

    fn resolve(self, app: &UiApp, params: &Value) -> Result<Option<SheetId>, UiError> {
        let doc = app.session.document();
        match self {
            Self::None => Ok(None),
            Self::ActiveUnfrozenData => {
                let explicit = opt_non_empty_str_param(params, &["source_sheet_id", "sheet_id", "sheetId"])
                    .map_err(UiError::InvalidParam)?
                    .map(|raw| SheetId::try_new(raw).map_err(|err| UiError::InvalidParam(err.to_string())))
                    .transpose()?;
                if explicit.is_none() && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
                    return Err(UiError::InvalidParam(String::from("stage is covered by an overlay or modal")));
                }
                let id = match explicit {
                    Some(id) => id,
                    None => crate::control_io::host_routing::active_data_sheet_id(doc)
                        .ok_or_else(|| UiError::NotFound(String::from("select an unfrozen data table first")))?,
                };
                if doc.data_sheet(&id).is_none() {
                    return Err(UiError::NotFound(format!("data sheet `{}` not found", id.as_str())));
                }
                if doc.is_sheet_frozen(&id) {
                    return Err(UiError::InvalidParam(String::from("sheet is frozen (read-only)")));
                }
                Ok(Some(id))
            }
            Self::ActiveDataSource => {
                let explicit = opt_non_empty_str_param(params, &["source_sheet_id", "sheet_id", "sheetId"])
                    .map_err(UiError::InvalidParam)?
                    .map(|raw| SheetId::try_new(raw).map_err(|err| UiError::InvalidParam(err.to_string())))
                    .transpose()?;
                if explicit.is_none() && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
                    return Err(UiError::InvalidParam(String::from("stage is covered by an overlay or modal")));
                }
                let id = match explicit {
                    Some(id) => id,
                    None => crate::control_io::host_routing::active_data_sheet_id(doc)
                        .ok_or_else(|| UiError::NotFound(String::from("select a data table first")))?,
                };
                if doc.data_sheet(&id).is_none() {
                    return Err(UiError::NotFound(format!("data sheet `{}` not found", id.as_str())));
                }
                Ok(Some(id))
            }
            Self::Analyzable => resolve_target_sheet_matching(
                doc,
                params,
                &[],
                "data or analyzable sheet",
                false,
                |d, id| {
                    d.data_sheet(id).is_some()
                        || d.result_sheet(id).is_some_and(|rs| {
                            rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.column_headers.is_empty() && !t.rows.is_empty())
                        })
                },
                |d| d.data_sheets.first().map(|ds| ds.id.clone()),
            )
            .map(Some)
            .map_err(UiError::NotFound),
            Self::Graph => resolve_target_graph_id(doc, params).map(Some).map_err(UiError::NotFound),
            Self::Layout => resolve_target_layout_id(doc, params).map(Some).map_err(UiError::NotFound),
            Self::Renderable => resolve_renderable_sheet_id(doc, params).map(Some).map_err(UiError::NotFound),
        }
    }
}

enum DialogOpenAction {
    Sheet(fn(&mut crate::UiShellState, &ProjectDocument, &SheetId) -> bool),
    Custom(fn(&mut crate::UiShellState, &ProjectDocument, Option<&SheetId>, &Value) -> Result<(), UiError>),
    CustomApp(fn(&mut UiApp, Option<&SheetId>, &Value) -> Result<(), UiError>),
}

type SheetDialogExtraFn = fn(&UiApp) -> Value;

pub(in crate::control_io) struct SheetDialogSpec {
    command_id: &'static str,
    dialog_name: &'static str,
    target: SheetDialogTarget,
    allowed_keys: &'static [&'static str],
    open: DialogOpenAction,
    extra: Option<SheetDialogExtraFn>,
}

impl SheetDialogSpec {
    const fn new(
        command_id: &'static str,
        dialog_name: &'static str,
        target: SheetDialogTarget,
        allowed_keys: &'static [&'static str],
        open: DialogOpenAction,
    ) -> Self {
        Self { command_id, dialog_name, target, allowed_keys, open, extra: None }
    }
    const fn sheet(
        cmd: &'static str,
        dlg: &'static str,
        t: SheetDialogTarget,
        allowed_keys: &'static [&'static str],
        f: fn(&mut crate::UiShellState, &ProjectDocument, &SheetId) -> bool,
    ) -> Self {
        Self::new(cmd, dlg, t, allowed_keys, DialogOpenAction::Sheet(f))
    }
    const fn custom(
        cmd: &'static str,
        dlg: &'static str,
        t: SheetDialogTarget,
        allowed_keys: &'static [&'static str],
        f: fn(&mut crate::UiShellState, &ProjectDocument, Option<&SheetId>, &Value) -> Result<(), UiError>,
    ) -> Self {
        Self::new(cmd, dlg, t, allowed_keys, DialogOpenAction::Custom(f))
    }
    const fn custom_app(
        cmd: &'static str,
        dlg: &'static str,
        t: SheetDialogTarget,
        allowed_keys: &'static [&'static str],
        f: fn(&mut UiApp, Option<&SheetId>, &Value) -> Result<(), UiError>,
    ) -> Self {
        Self::new(cmd, dlg, t, allowed_keys, DialogOpenAction::CustomApp(f))
    }
    const fn extra(mut self, f: SheetDialogExtraFn) -> Self {
        self.extra = Some(f);
        self
    }
}

fn require_open_ok(opened: bool, target: SheetDialogTarget, id: Option<&SheetId>) -> Result<(), UiError> {
    if opened { Ok(()) } else { Err(UiError::NotFound(format!("{} `{}` not found", target.kind_label(), id.map_or("", SheetId::as_str)))) }
}

const IMPORT_RESHAPE_MODES: &[(ImportReshapeMode, &[&str])] = &[
    (ImportReshapeMode::Plate96, &["plate96", "plate_96", "96"]),
    (ImportReshapeMode::Plate384, &["plate384", "plate_384", "384"]),
    (ImportReshapeMode::TidyLongPivot, &["tidylongpivot", "tidy_long_pivot", "tidylong", "tidy"]),
];

const SHEET_DIALOGS: &[SheetDialogSpec] = &[
    SheetDialogSpec::custom("ui.palette.open", "CommandPalette", SheetDialogTarget::None, &[], |a, _, _, _| {
        a.canvas_dialogs.open_command_palette();
        a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
        a.egui_views.command_palette.just_opened = true;
        Ok(())
    })
    .extra(|a| json!({ "palette_open": matches!(a.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette) })),
    SheetDialogSpec::custom("app.about", "About", SheetDialogTarget::None, &[], |a, _, _, _| {
        a.canvas_dialogs.active_dialog = ActiveDialog::About;
        Ok(())
    })
    .extra(|_| json!({ "version": env!("CARGO_PKG_VERSION") })),
    SheetDialogSpec::custom("app.cite", "Cite", SheetDialogTarget::None, &["sheet_id", "sheetId"], |a, _, _, _| {
        a.canvas_dialogs.active_dialog = ActiveDialog::Cite;
        Ok(())
    })
    .extra(|_| {
        let ver = env!("CARGO_PKG_VERSION");
        json!({
            "version": ver,
            "reference": curvebook_doc::CURVEBOOK_CITATION.plain_text_reference(Some(ver)),
            "bibtex": curvebook_doc::CURVEBOOK_CITATION.bibtex(Some(ver)),
            "doi": curvebook_doc::CURVEBOOK_CITATION.concept_doi,
            "url": curvebook_doc::CURVEBOOK_CITATION.primary_citation_url(),
        })
    }),
    SheetDialogSpec::custom("ui.analyze.open", "AnalyzeSheet", SheetDialogTarget::Analyzable, &["sheet_id", "sheetId"], |a, d, id, _| {
        let sid = id.ok_or_else(|| UiError::NotFound(String::from("no data or analyzable sheet available")))?;
        if a.canvas_dialogs.open_analyze_dialog(d, sid) {
            Ok(())
        } else {
            Err(UiError::InvalidParam(format!("sheet `{}` is not a data sheet or tabular result sheet", sid.as_str())))
        }
    })
    .extra(|a| json!({ "extracted_result_tab_id": a.canvas_dialogs.analyze.extracted_result_tab_id })),
    SheetDialogSpec::custom("ui.powerWizard.open", "PowerAndSampleSize", SheetDialogTarget::None, &["family"], |a, _, _, params| {
        a.canvas_dialogs.open_power_wizard();
        apply_power_wizard_params(a, params)
    })
    .extra(|a| {
        json!({
            "stage": a.canvas_dialogs.power_wizard.stage.label(),
            "stage_index": a.canvas_dialogs.power_wizard.stage.index(),
            "family": a.canvas_dialogs.power_wizard.family,
        })
    }),
    SheetDialogSpec::sheet("ui.changeGraphType.open", "ChangeGraphType", SheetDialogTarget::Graph, &["sheet_id", "sheetId"], |a, d, sid| {
        let Some(graph) = d.graph_sheet(sid) else { return false };
        a.canvas_dialogs.change_graph_type.open_for_graph(graph, d);
        a.canvas_dialogs.active_dialog = ActiveDialog::ChangeGraphType { graph_sheet_id: sid.clone() };
        true
    }),
    SheetDialogSpec::sheet(
        "ui.table.convertArchetype.open",
        "ConvertArchetype",
        SheetDialogTarget::ActiveUnfrozenData,
        &["sheet_id", "sheetId", "source_sheet_id"],
        |a, d, sid| a.canvas_dialogs.open_convert_archetype(d, sid),
    ),
    SheetDialogSpec::sheet("ui.graph.bubblePlot.open", "BubblePlotInspector", SheetDialogTarget::Graph, &["sheet_id", "sheetId"], |a, d, sid| {
        a.canvas_dialogs.open_bubble_plot(d, sid)
    }),
    SheetDialogSpec::sheet("ui.graph.pairwise.open", "PairwiseComparisons", SheetDialogTarget::Graph, &["sheet_id", "sheetId"], |a, d, sid| {
        a.canvas_dialogs.open_pairwise_comparisons(d, sid)
    }),
    SheetDialogSpec::custom(
        "ui.layout.equalizeScaling.open",
        "EqualizeScaling",
        SheetDialogTarget::Layout,
        &["sheet_id", "sheetId", "mode", "percent"],
        |a, d, id, params| {
            let opened = id.is_some_and(|sid| a.canvas_dialogs.open_equalize_scaling(d, sid));
            require_open_ok(opened, SheetDialogTarget::Layout, id)?;
            apply_equalize_scaling_params(a, params)
        },
    )
    .extra(|a| {
        json!({
            "mode": a.canvas_dialogs.equalize_scaling.mode,
            "percent": a.canvas_dialogs.equalize_scaling.explicit_percent,
        })
    }),
    SheetDialogSpec::custom(
        "ui.table.randomizeGroups",
        "RandomizeGroups",
        SheetDialogTarget::None,
        &["sheet_id", "sheetId", "groups", "subject_count", "scheme", "seed"],
        |a, d, _, params| {
            let _ = resolve_sheet_id_param(params).map_err(|msg| bad_input_pointer_err("/sheet_id", msg))?;
            let seed = crate::fresh_seed::fresh_random_seed()?;
            a.canvas_dialogs.open_randomize_groups_with_seed(d, seed);
            apply_randomize_groups_params(a, params)?;
            a.egui_views.stats_modals.numeric_field_errors.remove("rand_groups.seed");
            a.egui_views.stats_modals.open_generation = a.egui_views.stats_modals.open_generation.wrapping_add(1);
            Ok(())
        },
    )
    .extra(|a| json!({
        "groups": a.canvas_dialogs.randomize_groups.groups,
        "subject_count": a.canvas_dialogs.randomize_groups.subject_count,
        "scheme": a.canvas_dialogs.randomize_groups.scheme,
        "seed": a.canvas_dialogs.randomize_groups.seed,
    })),
    SheetDialogSpec::custom(
        "ui.table.randomSampleRows",
        "RandomSampleRows",
        SheetDialogTarget::ActiveDataSource,
        &["source_sheet_id", "sheet_id", "sheetId", "sample_size", "seed", "stratify_column"],
        |a, d, id, params| {
            let seed = crate::fresh_seed::fresh_random_seed()?;
            let opened = id.is_some() && a.canvas_dialogs.open_random_sample_rows_with_seed(d, id, seed);
            require_open_ok(opened, SheetDialogTarget::ActiveDataSource, id)?;
            if let Some(ds) = id.and_then(|sid| d.data_sheet(sid)) {
                apply_random_sample_rows_params(a, ds, params)?;
            }
            a.egui_views.stats_modals.numeric_field_errors.remove("rand_sample.seed");
            a.egui_views.stats_modals.open_generation = a.egui_views.stats_modals.open_generation.wrapping_add(1);
            Ok(())
        },
    )
    .extra(|a| json!({
        "sample_size": a.canvas_dialogs.random_sample_rows.sample_size,
        "seed": a.canvas_dialogs.random_sample_rows.seed,
        "stratify_column": a.canvas_dialogs.random_sample_rows.stratify_column,
    })),
    SheetDialogSpec::custom(
        "ui.table.simulateDistributions",
        "SimulateDistributions",
        SheetDialogTarget::None,
        &["n_rows", "seed", "columns"],
        |a, _, _, params| {
            a.canvas_dialogs.open_simulate_distributions();
            apply_simulate_distributions_params(a, params)
        },
    )
    .extra(|a| {
        json!({
            "n_rows": a.canvas_dialogs.simulate_distributions.n_rows,
            "seed": a.canvas_dialogs.simulate_distributions.seed,
            "column_count": a.canvas_dialogs.simulate_distributions.columns.len(),
        })
    }),
    SheetDialogSpec::custom(
        "ui.graph.insertModelEquation",
        "InsertModelEquation",
        SheetDialogTarget::Graph,
        &["sheet_id", "sheetId", "result_sheet_id", "mode"],
        |a, d, id, params| {
            let opened = id.is_some_and(|sid| a.canvas_dialogs.open_insert_model_equation(d, sid));
            require_open_ok(opened, SheetDialogTarget::Graph, id)?;
            apply_insert_model_equation_params(a, d, params)
        },
    )
    .extra(|a| json!({ "result_sheet_id": a.canvas_dialogs.insert_model_equation.result_sheet_id.as_ref().map(SheetId::as_str), "mode": a.canvas_dialogs.insert_model_equation.mode })),
    SheetDialogSpec::custom(
        "ui.graph.create.open",
        "CreateGraph",
        SheetDialogTarget::None,
        &["data_sheet_id", "source_sheet_id", "sheet_id", "sheetId", "kind", "one_per_data_set", "y_axis_title"],
        |a, d, _, params| {
            let preferred = opt_non_empty_str_param(params, CREATE_GRAPH_ID_KEYS).map_err(UiError::InvalidParam)?.map(SheetId::new);
            if a.canvas_dialogs.open_create_graph(d, preferred.as_ref()) {
                apply_create_graph_params(a, params)
            } else {
                Err(UiError::NotFound(String::from("no source data sheet available to create a graph")))
            }
        },
    )
    .extra(|a| {
        json!({
            "source_sheet_id": a.canvas_dialogs.create_graph.source_sheet_id.as_ref().map(SheetId::as_str),
            "kind": a.canvas_dialogs.create_graph.kind_slug,
            "one_per_data_set": a.canvas_dialogs.create_graph.one_per_data_set,
            "y_axis_title": a.canvas_dialogs.create_graph.y_axis_title,
        })
    }),
    SheetDialogSpec::custom(
        "ui.export.figure.open",
        "ExportFigure",
        SheetDialogTarget::Renderable,
        &["sheet_id", "sheetId", "format", "dpi"],
        |a, d, id, params| {
            let Some(sid) = id else { return require_open_ok(false, SheetDialogTarget::Renderable, None) };
            let mut parsed_format = None;
            if let Some(raw_fmt) = opt_non_empty_str_param(params, &["format"]).map_err(UiError::InvalidParam)? {
                match raw_fmt.trim().to_ascii_lowercase().as_str() {
                    "svg" => parsed_format = Some(ExportFigureFormat::Svg),
                    "pdf" => parsed_format = Some(ExportFigureFormat::Pdf),
                    "png" => parsed_format = Some(ExportFigureFormat::Png),
                    "jpg" | "jpeg" => parsed_format = Some(ExportFigureFormat::Jpg),
                    "tiff" | "tif" | "tiff_deflate" | "deflate" => parsed_format = Some(ExportFigureFormat::Tiff(TiffCompression::Deflate)),
                    "tiff_lzw" | "lzw" => parsed_format = Some(ExportFigureFormat::Tiff(TiffCompression::Lzw)),
                    "tiff_none" => parsed_format = Some(ExportFigureFormat::Tiff(TiffCompression::None)),
                    "emf" => parsed_format = Some(ExportFigureFormat::Emf),
                    other => {
                        return Err(UiError::Engine(bad_input_pointer_err(
                            "/format",
                            format!("unsupported export format `{other}`; expected svg, pdf, png, jpg, tiff, or emf"),
                        )));
                    }
                }
            }
            let mut parsed_dpi = None;
            if let Some(dpi_val) = params.get("dpi").filter(|v| !v.is_null()) {
                let dpi_num = dpi_val
                    .as_u64()
                    .or_else(|| dpi_val.as_f64().filter(|v| v.is_finite() && *v > 0.0).map(|v| v.round() as u64))
                    .ok_or_else(|| UiError::InvalidParam(String::from("ui.export.figure.open 'dpi' must be a positive number between 72 and 2400")))?;
                if !(72..=2400).contains(&dpi_num) {
                    return Err(UiError::InvalidParam(format!("ui.export.figure.open 'dpi' must be between 72 and 2400 (got {dpi_num})")));
                }
                parsed_dpi = Some(dpi_num as u16);
            }
            if let Some(fmt) = parsed_format {
                a.canvas_dialogs.export_figure.format = fmt;
            }
            if let Some(dpi) = parsed_dpi {
                a.canvas_dialogs.export_figure.dpi = dpi;
            }
            a.canvas_dialogs.open_export_figure_for_doc(d, sid);
            a.egui_views.app_modals.reset_export_figure();
            Ok(())
        },
    )
    .extra(|a| json!({ "format": a.canvas_dialogs.export_figure.format })),
    SheetDialogSpec::custom(
        "ui.export.pptx.open",
        "ExportPptx",
        SheetDialogTarget::None,
        &["sheet_ids", "sheet_id", "slide_size", "vector_format"],
        |a, d, _, params| {
            let mut preferred: Vec<SheetId> = Vec::new();
            if has_non_null_key(params, "sheet_ids") && has_non_null_key(params, "sheet_id") {
                return Err(UiError::Engine(bad_input_pointer_err("/sheet_id", "ui.export.pptx.open cannot specify both `sheet_ids` and `sheet_id`")));
            }
            if let Some(raw_arr) = params.get("sheet_ids").filter(|v| !v.is_null()) {
                let Some(arr) = raw_arr.as_array() else {
                    return Err(UiError::Engine(bad_input_pointer_err("/sheet_ids", "`sheet_ids` must be an array of non-empty strings")));
                };
                for (idx, item) in arr.iter().enumerate() {
                    let Some(raw) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        return Err(UiError::Engine(bad_input_pointer_err(
                            format!("/sheet_ids/{idx}"),
                            format!("`sheet_ids[{idx}]` must be a non-empty string"),
                        )));
                    };
                    preferred.push(SheetId::new(raw));
                }
            } else if let Some(raw) = opt_non_empty_str_param(params, &["sheet_id"]).map_err(UiError::InvalidParam)? {
                preferred.push(SheetId::new(raw));
            }
            if !a.canvas_dialogs.open_export_pptx_for_doc(d, &preferred) {
                return Err(UiError::NotFound(String::from("create at least one graph or layout sheet before exporting to PowerPoint")));
            }
            if let Some(raw_size) = opt_non_empty_str_param(params, &["slide_size"]).map_err(UiError::InvalidParam)? {
                match raw_size.trim().to_ascii_lowercase().as_str() {
                    "16:9" | "widescreen" => a.canvas_dialogs.export_pptx.slide_size = crate::dialogs_canvas::PptxSlideSizeChoice::Widescreen16x9,
                    "4:3" | "standard" => a.canvas_dialogs.export_pptx.slide_size = crate::dialogs_canvas::PptxSlideSizeChoice::Standard4x3,
                    other => return Err(UiError::InvalidParam(format!("unsupported slide_size `{other}`; expected 16:9 or 4:3"))),
                }
            }
            if let Some(raw_fmt) = opt_non_empty_str_param(params, &["vector_format"]).map_err(UiError::InvalidParam)? {
                match raw_fmt.trim().to_ascii_lowercase().as_str() {
                    "svg" => a.canvas_dialogs.export_pptx.vector_mode = crate::dialogs_canvas::OoxmlVectorMode::Svg,
                    "emf" => a.canvas_dialogs.export_pptx.vector_mode = crate::dialogs_canvas::OoxmlVectorMode::Emf,
                    "png" => a.canvas_dialogs.export_pptx.vector_mode = crate::dialogs_canvas::OoxmlVectorMode::Png,
                    other => return Err(UiError::InvalidParam(format!("unsupported vector_format `{other}`; expected svg, emf, or png"))),
                }
            }
            Ok(())
        },
    )
    .extra(|a| json!({ "selected_count": a.canvas_dialogs.export_pptx.selected_sheet_ids.len() })),
    SheetDialogSpec::custom("ui.export.docx.open", "ExportDocx", SheetDialogTarget::None, &["vector_format"], |a, d, _, params| {
        if !a.canvas_dialogs.open_export_docx_for_doc(d) {
            return Err(UiError::NotFound(String::from("create at least one graph, layout, or result sheet before exporting to Word")));
        }
        if let Some(raw_fmt) = opt_non_empty_str_param(params, &["vector_format"]).map_err(UiError::InvalidParam)? {
            match raw_fmt.trim().to_ascii_lowercase().as_str() {
                "svg" => a.canvas_dialogs.export_docx.vector_mode = crate::dialogs_canvas::OoxmlVectorMode::Svg,
                "emf" => a.canvas_dialogs.export_docx.vector_mode = crate::dialogs_canvas::OoxmlVectorMode::Emf,
                "png" => a.canvas_dialogs.export_docx.vector_mode = crate::dialogs_canvas::OoxmlVectorMode::Png,
                other => return Err(UiError::InvalidParam(format!("unsupported vector_format `{other}`; expected svg, emf, or png"))),
            }
        }
        Ok(())
    })
    .extra(|a| {
        json!({
            "selected_figures": a.canvas_dialogs.export_docx.selected_figure_ids.len(),
            "selected_results": a.canvas_dialogs.export_docx.selected_result_ids.len(),
        })
    }),
    SheetDialogSpec::custom_app("ui.import.data.open", "ImportDataPreview", SheetDialogTarget::None, &["path"], |a, _, params| {
        let _ = opt_non_empty_str_param(params, &["path"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/path", m)))?;
        let req = crate::import_state::SpreadsheetImportRequest::from_command_params(
            params,
            crate::import_state::SpreadsheetImportTrigger::MenuOrCommand,
        );
        a.open_spreadsheet_import_request(&req)
    })
    .extra(|a| {
        json!({
            "open": true,
            "path": a.grid.import.file_path,
            "file_kind": format!("{:?}", a.grid.import.file_kind),
            "sheets": a.grid.import.xlsx_sheets.len(),
        })
    }),
    SheetDialogSpec::custom("ui.import.warnings.open", "ImportWarnings", SheetDialogTarget::None, &[], |a, _, _, _| {
        a.import_warnings.panel_open = true;
        a.canvas_dialogs.active_dialog = ActiveDialog::ImportWarnings;
        Ok(())
    })
    .extra(|a| json!({ "open": true, "count": a.import_warnings.warnings.len(), "command_id": a.import_warnings.command_id, "source_label": a.import_warnings.source_label })),
    SheetDialogSpec::custom("ui.import.reshape.open", "ImportReshape", SheetDialogTarget::None, &["mode"], |a, _, _, params| {
        if let Some(raw) = opt_non_empty_str_param(params, &["mode"]).map_err(UiError::InvalidParam)? {
            let norm = raw.to_ascii_lowercase();
            a.grid.import_reshape.mode = IMPORT_RESHAPE_MODES
                .iter()
                .find_map(|(m, aliases)| aliases.contains(&norm.as_str()).then_some(*m))
                .ok_or_else(|| UiError::InvalidParam(format!("unknown import reshape mode `{norm}`")))?;
        }
        a.canvas_dialogs.open_import_reshape();
        Ok(())
    })
    .extra(|a| json!({ "mode": format!("{:?}", a.grid.import_reshape.mode) })),
];

pub(in crate::control_io) fn lookup_sheet_dialog(command_id: &str) -> Option<&'static SheetDialogSpec> {
    SHEET_DIALOGS.iter().find(|spec| spec.command_id == command_id)
}

pub(super) fn open_sheet_dialog_spec(app: &mut UiApp, params: &Value, spec: &SheetDialogSpec) -> Result<Value, UiError> {
    reject_unknown_keys(params, spec.command_id, spec.allowed_keys).map_err(UiError::Engine)?;
    let sheet_id = spec.target.resolve(app, params)?;
    match spec.open {
        DialogOpenAction::Sheet(f) => {
            let doc = app.session.document();
            require_open_ok(sheet_id.as_ref().is_some_and(|sid| f(&mut app.shell, doc, sid)), spec.target, sheet_id.as_ref())?;
        }
        DialogOpenAction::Custom(f) => {
            let doc = app.session.document();
            f(&mut app.shell, doc, sheet_id.as_ref(), params)?;
        }
        DialogOpenAction::CustomApp(f) => f(app, sheet_id.as_ref(), params)?,
    }
    let mut obj = Map::new();
    obj.insert(String::from("dialog"), Value::String(spec.dialog_name.to_owned()));
    if let (Some(id_key), Some(sid)) = (spec.target.default_response_id_key(), sheet_id.as_ref()) {
        obj.insert(id_key.to_owned(), Value::String(sid.as_str().to_owned()));
    }
    if let Some(extra_fn) = spec.extra
        && let Value::Object(extra_map) = extra_fn(app)
    {
        obj.extend(extra_map);
    }
    Ok(Value::Object(obj))
}

pub(super) fn dispatch_ui_format_points_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let target_keys = ["sheet_id", "sheetId", "graph_id", "graph_sheet_id"];
    let present_targets: Vec<&str> = target_keys.iter().copied().filter(|k| has_non_null_key(params, k)).collect();
    if present_targets.len() > 1 {
        return Err(UiError::Engine(bad_input_pointer_err(
            format!("/{}", present_targets[1]),
            format!("ui.formatPoints.open cannot combine `{}` with `{}`", present_targets[0], present_targets[1]),
        )));
    }
    let has_explicit_target = !present_targets.is_empty();
    let graph_id = {
        let doc = app.session.document();
        let graph_id = if !has_explicit_target
            && let Some(active_id) = &doc.active_sheet_id
            && let Some(ds) = doc.data_sheet(active_id)
        {
            doc.graph_sheets
                .iter()
                .find(|g| g.spec.primary_source_sheet_id == ds.id || g.spec.series.iter().any(|s| s.source_sheet_id == ds.id))
                .map(|g| g.id.clone())
                .ok_or_else(|| UiError::NotFound(String::from("Create or link a graph for this data table first")))?
        } else {
            resolve_target_sheet_matching(
                doc,
                params,
                &["graph_id", "graph_sheet_id"],
                "graph sheet",
                true,
                |d, id| d.graph_sheet(id).is_some(),
                |d| d.graph_sheets.first().map(|g| g.id.clone()),
            )
            .map_err(|msg| if msg.contains("must be a") || msg.contains("non-empty") { UiError::InvalidParam(msg) } else { UiError::NotFound(msg) })?
        };
        let _graph = doc.graph_sheet(&graph_id).ok_or_else(|| UiError::NotFound(format!("graph sheet `{}` not found", graph_id.as_str())))?;
        graph_id
    };
    let mut points: Vec<(usize, usize, Option<usize>)> = match params.get("points") {
        Some(v) if !v.is_null() => parse_selected_points_with_subcols(v, "points").map_err(UiError::InvalidParam)?,
        _ => crate::modal_predicates::resolve_format_points_targets_for_graph(app, &graph_id),
    };
    points.sort_unstable();
    points.dedup();
    app.shell.canvas_dialogs.open_format_selected_points_with_subcols(app.session.document(), &graph_id, points);
    Ok(json!({
        "dialog": "FormatSelectedPoints",
        "graph_sheet_id": graph_id.as_str(),
        "selected_count": app.canvas_dialogs.format_points.selected_points.len(),
    }))
}

pub(super) fn dispatch_ui_clone_pipeline_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let doc = app.document();
    let target = if let Some(id) = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)? {
        let ds = doc.data_sheet(&id).ok_or_else(|| UiError::NotFound(format!("data sheet `{}` not found for clone pipeline", id.as_str())))?;
        Some((ds.id.clone(), ds.title.clone()))
    } else {
        doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).or_else(|| doc.data_sheets.first()).map(|ds| (ds.id.clone(), ds.title.clone()))
    };
    app.egui_views.welcome_hub.left_mode = crate::egui_shell::welcome_hub::WelcomeLeftMode::ClonePipeline;
    app.egui_views.welcome_hub.reuse_prefers_clone = true;
    if let Some((source_id, title)) = target {
        app.egui_views.welcome_hub.schema.clone_source_sheet_id = Some(source_id.clone());
        app.nav.welcome.trigger_clone_pipeline(source_id.clone(), title);
        Ok(json!({ "dialog": "ClonePipeline", "open": true, "source_sheet_id": source_id.as_str() }))
    } else {
        app.egui_views.welcome_hub.clone_donor.external = true;
        app.nav.welcome.open = true;
        app.nav.welcome.mode = WelcomeMode::ClonePipeline;
        Ok(json!({ "dialog": "ClonePipeline", "open": true, "source_sheet_id": Value::Null }))
    }
}

pub(in crate::control_io) fn dispatch_ui_edit_params_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let has_explicit = opt_non_empty_str_param(params, &["result_sheet_id"]).map_err(UiError::InvalidParam)?.is_some()
        || resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?.is_some();
    let tab_opt = opt_non_empty_str_param(params, &["tab"]).map_err(UiError::InvalidParam)?;
    let rs_id = if has_explicit {
        resolve_target_result_sheet_id(app.session.document(), params).map_err(UiError::NotFound)?
    } else if let Some(focused_or_active) = crate::interaction::resolve_result_sheet_for_shortcut(app, true) {
        focused_or_active
    } else {
        resolve_target_result_sheet_id(app.session.document(), params).map_err(UiError::NotFound)?
    };
    let doc = app.session.document();
    if doc.result_sheet(&rs_id).is_some_and(curvebook_doc::ResultSheet::is_imported) {
        return Err(UiError::InvalidParam(format!(
            "result sheet `{}` is a read-only imported snapshot; re-run it as a CurveBook analysis to edit parameters",
            rs_id.as_str()
        )));
    }
    if !app.shell.canvas_dialogs.open_edit_parameters(doc, &rs_id) {
        return Err(UiError::NotFound(format!("result sheet `{}` not found", rs_id.as_str())));
    }
    if let Some(tab) = tab_opt {
        app.shell.canvas_dialogs.edit_params.active_tab = tab.to_owned();
    }
    Ok(json!({ "dialog": "EditAnalysisParameters", "result_sheet_id": rs_id.as_str(), "opened": true }))
}

fn parse_target_sheet_ids_array(params: &Value) -> Result<Option<Vec<SheetId>>, UiError> {
    let Some(raw) = params.get("target_sheet_ids").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(arr) = raw.as_array() else {
        return Err(UiError::Engine(bad_input_pointer_err("/target_sheet_ids", "`target_sheet_ids` must be an array of non-empty strings")));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(UiError::Engine(bad_input_pointer_err(
                format!("/target_sheet_ids/{idx}"),
                format!("`target_sheet_ids[{idx}]` must be a non-empty string"),
            )));
        };
        out.push(SheetId::new(s));
    }
    Ok(Some(out))
}

pub(super) fn dispatch_ui_apply_style_from_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let doc = app.session.document();
    let multi_targets_response = |canvas_dialogs: &crate::dialogs_canvas::CanvasDialogState| {
        json!({
            "dialog": "ApplyStyleFrom",
            "target_sheet_ids": canvas_dialogs.apply_style.target_graph_ids.iter().map(SheetId::as_str).collect::<Vec<_>>(),
        })
    };
    let explicit_single = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    if let Some(targets) = parse_target_sheet_ids_array(params)? {
        if explicit_single.is_some() {
            return Err(UiError::Engine(bad_input_pointer_err("/target_sheet_ids", "cannot combine `target_sheet_ids` with `sheet_id`")));
        }
        if !targets.is_empty() {
            if !app.shell.canvas_dialogs.open_apply_style_from_targets(doc, &targets) {
                return Err(UiError::NotFound(String::from("none of the requested `target_sheet_ids` matched existing graph sheets")));
            }
            return Ok(multi_targets_response(&app.shell.canvas_dialogs));
        }
    }
    let gallery_graphs: Vec<SheetId> = app.shell.nav.selected_gallery_ids().into_iter().filter(|id| doc.graph_sheet(id).is_some()).collect();
    if gallery_graphs.len() >= 2 && explicit_single.is_none() {
        let _ = app.shell.canvas_dialogs.open_apply_style_from_targets(doc, &gallery_graphs);
        return Ok(multi_targets_response(&app.shell.canvas_dialogs));
    }
    let graph_id = resolve_target_graph_id(doc, params).map_err(UiError::NotFound)?;
    require_open_ok(app.shell.canvas_dialogs.open_apply_style_from(doc, &graph_id), SheetDialogTarget::Graph, Some(&graph_id))?;
    Ok(json!({ "dialog": "ApplyStyleFrom", "graph_sheet_id": graph_id.as_str() }))
}

pub(super) fn dispatch_ui_apply_pipeline_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let doc = app.session.document();
    if doc.data_sheets.is_empty() {
        return Err(UiError::NotFound(String::from("no data sheet available to apply a pipeline onto")));
    }
    let response = |canvas_dialogs: &crate::dialogs_canvas::CanvasDialogState| {
        json!({
            "dialog": "ApplyPipeline",
            "donor_sheet_id": canvas_dialogs.apply_pipeline.donor_sheet_id.as_ref().map(SheetId::as_str),
            "target_sheet_ids": canvas_dialogs.apply_pipeline.target_sheet_ids.iter().map(SheetId::as_str).collect::<Vec<_>>(),
        })
    };
    let explicit_single = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    if let Some(targets) = parse_target_sheet_ids_array(params)? {
        if explicit_single.is_some() {
            return Err(UiError::Engine(bad_input_pointer_err("/target_sheet_ids", "cannot combine `target_sheet_ids` with `sheet_id`")));
        }
        if !targets.is_empty() {
            if !app.shell.canvas_dialogs.open_apply_pipeline_targets(doc, &targets) {
                return Err(UiError::NotFound(String::from("none of the requested `target_sheet_ids` matched existing data sheets")));
            }
            return Ok(response(&app.shell.canvas_dialogs));
        }
    }
    if let Some(sid) = explicit_single {
        if doc.data_sheet(&sid).is_none() {
            return Err(UiError::NotFound(format!("data sheet `{}` not found", sid.as_str())));
        }
        let _ = app.shell.canvas_dialogs.open_apply_pipeline_targets(doc, std::slice::from_ref(&sid));
        return Ok(response(&app.shell.canvas_dialogs));
    }
    let gallery_data: Vec<SheetId> = app.shell.nav.selected_gallery_ids().into_iter().filter(|id| doc.data_sheet(id).is_some()).collect();
    if !gallery_data.is_empty() {
        let _ = app.shell.canvas_dialogs.open_apply_pipeline_targets(doc, &gallery_data);
        return Ok(response(&app.shell.canvas_dialogs));
    }
    let active_targets: Vec<SheetId> = doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()).cloned().into_iter().collect();
    let _ = app.shell.canvas_dialogs.open_apply_pipeline_targets(doc, &active_targets);
    Ok(response(&app.shell.canvas_dialogs))
}

fn resolve_target_embedded_index(doc: &ProjectDocument, sheet_id: &SheetId, explicit_idx: Option<usize>, want_image: bool) -> Option<usize> {
    let match_ann = |a: &curvebook_doc::GraphAnnotation| {
        if want_image {
            matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })
        } else {
            matches!(a, curvebook_doc::GraphAnnotation::EmbeddedResultTable { .. })
        }
    };
    let match_item = |it: &curvebook_doc::LayoutItem| {
        if want_image {
            matches!(it, curvebook_doc::LayoutItem::EmbeddedImage { .. })
        } else {
            matches!(it, curvebook_doc::LayoutItem::LiveTable { .. })
        }
    };
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        return match explicit_idx {
            Some(idx) => gs.spec.annotations.get(idx).is_some_and(match_ann).then_some(idx),
            None => gs.spec.annotations.iter().rposition(match_ann),
        };
    }
    let ls = doc.layout_sheet(sheet_id)?;
    match explicit_idx {
        Some(idx) => ls.spec.items.get(idx).is_some_and(match_item).then_some(idx),
        None => ls.spec.items.iter().rposition(match_item),
    }
}

pub(super) fn dispatch_ui_embedded_object_format_open(app: &mut UiApp, params: &Value, want_image: bool) -> Result<Value, UiError> {
    let doc = app.session.document();
    let sheet_id = resolve_renderable_sheet_id(doc, params).map_err(UiError::NotFound)?;
    let explicit_idx = opt_usize_param(params, &["annotation_index", "panel_index", "item_index"]).map_err(UiError::InvalidParam)?;
    let (label, dialog_name) = if want_image { ("embedded image", "FormatImage") } else { ("embedded result table", "FormatEmbeddedTable") };
    let idx = resolve_target_embedded_index(doc, &sheet_id, explicit_idx, want_image)
        .ok_or_else(|| UiError::NotFound(format!("no {label} found on `{}`", sheet_id.as_str())))?;
    let opened = if want_image {
        app.shell.canvas_dialogs.open_format_image(doc, &sheet_id, idx)
    } else {
        app.shell.canvas_dialogs.open_format_embedded_table(doc, &sheet_id, idx)
    };
    if !opened {
        return Err(UiError::NotFound(format!("failed opening {dialog_name} on `{}` index {idx}", sheet_id.as_str())));
    }
    let is_layout =
        if want_image { app.shell.canvas_dialogs.format_image.is_layout } else { app.shell.canvas_dialogs.format_embedded_table.is_layout };
    Ok(json!({ "dialog": dialog_name, "sheet_id": sheet_id.as_str(), "target_index": idx, "is_layout": is_layout }))
}

pub(super) fn dispatch_ui_sheet_find(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let requested = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    let sheet_id = {
        let doc = app.document();
        if let Some(sid) = requested {
            if doc.data_sheet(&sid).is_some() || doc.result_sheet(&sid).is_some() {
                sid
            } else if doc.sheet_section(&sid).is_some() {
                return Err(UiError::InvalidParam(format!("sheet `{}` is not a searchable data or result sheet", sid.as_str())));
            } else {
                return Err(UiError::NotFound(format!("sheet `{}` not found", sid.as_str())));
            }
        } else {
            doc.active_sheet_id
                .as_ref()
                .filter(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some())
                .or_else(|| doc.data_sheets.first().map(|s| &s.id))
                .or_else(|| doc.result_sheets.first().map(|s| &s.id))
                .cloned()
                .ok_or_else(|| UiError::NotFound(String::from("no data or result sheet available to search")))?
        }
    };
    if app.document().active_sheet_id.as_ref() != Some(&sheet_id) {
        let _ = app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": sheet_id.as_str() }));
    }
    app.egui_views.sheet_find.open_for_sheet(Some(sheet_id.clone()));
    Ok(json!({
        "sheet_find_open": true,
        "sheet_id": sheet_id.as_str(),
    }))
}

#[derive(Clone, Copy)]
pub(super) enum CsvExportOpenMode {
    DataTable,
    ResultSheet,
    AllDataTables,
}

pub(super) fn dispatch_ui_csv_export_open(app: &mut UiApp, params: &Value, mode: CsvExportOpenMode) -> Result<Value, UiError> {
    use crate::dialogs_canvas::CsvExportTargetKind;

    let (target_kind, target_label, sheet_id_opt, table_count_opt) = match mode {
        CsvExportOpenMode::DataTable => {
            let id = resolve_target_data_id(app.document(), params).map_err(UiError::NotFound)?;
            (CsvExportTargetKind::DataTable { sheet_id: id.clone() }, "DataTable", Some(id), None)
        }
        CsvExportOpenMode::ResultSheet => {
            let id = resolve_target_result_sheet_id(app.document(), params).map_err(UiError::NotFound)?;
            (CsvExportTargetKind::ResultSheet { sheet_id: id.clone() }, "ResultSheet", Some(id), None)
        }
        CsvExportOpenMode::AllDataTables => {
            if app.document().data_sheets.is_empty() {
                return Err(UiError::NotFound(String::from("no data tables available to export")));
            }
            (CsvExportTargetKind::AllDataTables, "AllDataTables", None, Some(app.document().data_sheets.len()))
        }
    };
    app.shell.canvas_dialogs.csv_export.reset_for_locale(app.shell.locale_preset.decimal_separator);
    app.canvas_dialogs.active_dialog = ActiveDialog::CsvExportOptions(target_kind);
    let mut payload = json!({
        "dialog": "CsvExportOptions",
        "target": target_label,
        "delimiter": app.canvas_dialogs.csv_export.delimiter.to_string(),
        "decimal_separator": app.canvas_dialogs.csv_export.decimal_separator.to_string(),
    });
    if let Some(obj) = payload.as_object_mut() {
        if let Some(id) = sheet_id_opt {
            obj.insert(String::from("sheet_id"), json!(id.as_str()));
        }
        if let Some(count) = table_count_opt {
            obj.insert(String::from("table_count"), json!(count));
        }
    }
    Ok(payload)
}

pub(super) fn dispatch_ui_export_all_tables_csv_fallback(app: &mut UiApp, _params: &Value) -> Result<Value, UiError> {
    if app.document().data_sheets.is_empty() {
        return Err(UiError::NotFound(String::from("no data tables available to export")));
    }
    Err(UiError::DialogBlocked(String::from("ui.export.allTablesCsv requires the native desktop host folder picker")))
}

fn dispatch_ui_interchange_export_open(app: &mut UiApp, is_archive: bool) -> Result<Value, UiError> {
    let preflight =
        if is_archive { curvebook_format::preflight_archive_export(app.document()) } else { curvebook_format::preflight_pzfx_export(app.document()) };
    let total_dropped = preflight.total_dropped_count();
    if total_dropped > 0 {
        let dialog_name = if is_archive {
            app.canvas_dialogs.active_dialog = ActiveDialog::ArchiveExportConfirm { preflight: preflight.clone() };
            "ArchiveExportConfirm"
        } else {
            app.canvas_dialogs.active_dialog = ActiveDialog::PzfxExportConfirm { preflight: preflight.clone() };
            "PzfxExportConfirm"
        };
        Ok(json!({ "dialog": dialog_name, "prompted": true, "total_dropped_count": total_dropped, "preflight": preflight }))
    } else {
        app.canvas_dialogs.active_dialog = ActiveDialog::None;
        Ok(json!({ "dialog": Value::Null, "prompted": false, "ready_to_export": true, "total_dropped_count": 0, "preflight": preflight }))
    }
}

pub(super) fn dispatch_ui_pzfx_export_open(app: &mut UiApp, _params: &Value) -> Result<Value, UiError> {
    dispatch_ui_interchange_export_open(app, false)
}

pub(super) fn dispatch_ui_archive_export_open(app: &mut UiApp, _params: &Value) -> Result<Value, UiError> {
    dispatch_ui_interchange_export_open(app, true)
}

pub(super) fn dispatch_ui_print_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let sheet_override = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    let copies_opt = opt_usize_param(params, &["copies"]).map_err(UiError::InvalidParam)?;
    let printer_present = params.get("printer").is_some();
    let printer_opt = if printer_present {
        opt_str_param(params, &["printer"]).map_err(UiError::InvalidParam)?.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
    } else {
        None
    };
    let scale_opt = opt_finite_f64_param(params, &["scale_percent"]).map_err(UiError::InvalidParam)?;
    let crop_marks_opt = opt_bool_param(params, &["crop_marks"]).map_err(UiError::InvalidParam)?;
    let bleed_pt_opt = opt_finite_f64_param(params, &["bleed_pt"]).map_err(UiError::InvalidParam)?;
    let spool = opt_bool_param(params, &["spool"]).map_err(UiError::InvalidParam)?.unwrap_or(false);
    let submit = opt_bool_param(params, &["submit_to_os"]).map_err(UiError::InvalidParam)?.unwrap_or(false);

    let active = app.session.document().active_sheet_id.clone();
    app.open_print_dialog_for(sheet_override.as_ref().or(active.as_ref()));
    app.canvas_dialogs.print.submit_to_os = submit;

    if let Some(copies) = copies_opt {
        if !(1..=999).contains(&copies) {
            return Err(UiError::Engine(bad_input_pointer_err("/copies", format!("`copies` ({copies}) must be within 1..=999"))));
        }
        app.update_print_dialog_copies(copies as u16);
    }
    if printer_present {
        app.select_print_dialog_printer(printer_opt);
    }
    if let Some(scale) = scale_opt {
        if !(10.0..=400.0).contains(&scale) {
            return Err(UiError::Engine(bad_input_pointer_err("/scale_percent", format!("`scale_percent` ({scale}) must be within 10.0..=400.0"))));
        }
        app.update_print_dialog_scale(scale);
    }
    if let Some(bleed) = bleed_pt_opt {
        if !(0.0..=144.0).contains(&bleed) {
            return Err(UiError::Engine(bad_input_pointer_err("/bleed_pt", format!("`bleed_pt` {bleed} out of valid range 0.0..=144.0"))));
        }
        if crop_marks_opt == Some(false) && bleed > 0.0 {
            return Err(UiError::Engine(bad_input_pointer_err("/bleed_pt", "`bleed_pt` requires `crop_marks: true`")));
        }
    }
    if let Some(crop_marks) = crop_marks_opt {
        app.update_print_dialog_crop_marks(crop_marks, bleed_pt_opt);
    } else if let Some(bleed) = bleed_pt_opt {
        let enable_crops = app.canvas_dialogs.print.job.crop_marks || bleed > 0.0;
        app.update_print_dialog_crop_marks(enable_crops, Some(bleed));
    }

    if spool {
        let _ = app.execute_print_dialog_spool(submit)?;
    }

    let p = &app.canvas_dialogs.print;
    Ok(json!({
        "dialog": "Print",
        "sheet_ids": p.job.sheet_ids,
        "copies": p.copies,
        "scale_percent": p.job.scale_percent,
        "crop_marks": p.job.crop_marks,
        "bleed_pt": p.job.bleed_pt,
        "selected_printer": p.selected_printer,
        "discovered_printers": p.discovered_printers,
        "last_spool_bytes": p.last_spool_bytes,
        "last_status": p.last_status,
    }))
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use serde_json::json;

    use super::{dispatch_ui_print_open, dispatch_ui_sheet_find};
    use crate::UiApp;

    #[test]
    fn sheet_find_and_print_open_honor_or_validate_parameters_cb1887() {
        let mut doc = ProjectDocument::default();
        let col1 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col1");
        let col2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col2");
        let ds1 = DataSheet::new("d1", "Data 1", TableArchetype::Column(col1)).expect("ds1");
        let gs = GraphSheet::new_uninitialized_for_data("g1", &ds1).expect("gs");
        doc.add_data_sheet(ds1).expect("add d1");
        doc.add_data_sheet(DataSheet::new("d2", "Data 2", TableArchetype::Column(col2)).expect("ds2")).expect("add d2");
        doc.add_graph_sheet(gs).expect("add g1");
        doc.select_in_navigator(&SheetId::new("d1")).expect("select d1");

        let mut app = UiApp::from_session(Session::from_document(doc));
        let out = dispatch_ui_sheet_find(&mut app, &json!({ "sheet_id": "d2" })).expect("find d2");
        assert_eq!(out["sheet_id"], json!("d2"));
        assert_eq!(app.egui_views.sheet_find.last_sheet_id, Some(SheetId::new("d2")));
        assert!(dispatch_ui_sheet_find(&mut app, &json!({ "sheet_id": "g1" })).is_err(), "graph sheet is not searchable");
        assert!(dispatch_ui_sheet_find(&mut app, &json!({ "sheet_id": "missing" })).is_err());

        let print_out = dispatch_ui_print_open(&mut app, &json!({ "bleed_pt": 9.0 })).expect("print with bleed_pt");
        assert_eq!(print_out["bleed_pt"], json!(9.0));
        assert_eq!(print_out["crop_marks"], json!(true));
        assert!(
            dispatch_ui_print_open(&mut app, &json!({ "crop_marks": false, "bleed_pt": 9.0 })).is_err(),
            "positive bleed_pt with crop_marks: false must error"
        );
    }
}
