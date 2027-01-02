//! Typed parameter prefill parsers for parameterized sheet/modal opener UI commands
//! and shell action modal openers.

use curvebook_doc::{DataSheet, EquationDisplayMode, PowerTestFamily, ProjectDocument, SheetId, TableArchetype};
use serde_json::{Value, json};

use crate::control_io::params::{
    bad_input_pointer_err, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param, opt_u64_param, opt_usize_param,
    reject_unknown_keys_in_object, resolve_sheet_id_param,
};
use crate::dialogs_canvas::{ActiveDialog, RandomizationSchemeKind, RandomizeGroupsDialogState, SimDistKind, SimulatedDistColumnDraft};
use crate::error::UiError;
use crate::{UiApp, UiShellState};

fn parse_power_test_family(raw: &str) -> Result<PowerTestFamily, UiError> {
    if let Ok(parsed) = serde_json::from_value::<PowerTestFamily>(Value::String(raw.to_owned())) {
        return Ok(parsed);
    }
    let compact: String = raw.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    serde_json::from_value::<PowerTestFamily>(Value::String(compact))
        .map_err(|_| UiError::Engine(bad_input_pointer_err("/family", format!("unsupported power test family `{raw}`"))))
}

pub(super) fn apply_power_wizard_params(shell: &mut UiShellState, params: &Value) -> Result<(), UiError> {
    if let Some(raw_family) = opt_non_empty_str_param(params, &["family"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/family", m)))? {
        let family = parse_power_test_family(raw_family)?;
        shell.canvas_dialogs.power_wizard.set_family(family);
    }
    Ok(())
}

pub(super) fn apply_equalize_scaling_params(shell: &mut UiShellState, params: &Value) -> Result<(), UiError> {
    let mode_opt = opt_non_empty_str_param(params, &["mode"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/mode", m)))?;
    let percent_opt = opt_finite_f64_param(params, &["percent"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/percent", m)))?;

    let normalized_mode: Option<&'static str> = match mode_opt {
        None => None,
        Some(raw) => {
            let norm: String = raw.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
            match norm.as_str() {
                "matchsmallest" | "smallest" => Some("match_smallest"),
                "matchlargest" | "largest" => Some("match_largest"),
                "explicitpercent" | "explicit" => Some("explicit_percent"),
                _ => {
                    return Err(UiError::Engine(bad_input_pointer_err(
                        "/mode",
                        format!("unsupported equalize scaling mode `{raw}`; expected match_smallest, match_largest, or explicit_percent"),
                    )));
                }
            }
        }
    };

    if let Some(percent) = percent_opt {
        if !(5.0..=500.0).contains(&percent) {
            return Err(UiError::Engine(bad_input_pointer_err("/percent", format!("`percent` ({percent}) must be within 5.0..=500.0"))));
        }
        if matches!(normalized_mode, Some("match_smallest" | "match_largest")) {
            return Err(UiError::Engine(bad_input_pointer_err("/percent", "`percent` applies only to `explicit_percent` mode")));
        }
        shell.canvas_dialogs.equalize_scaling.mode = String::from("explicit_percent");
        shell.canvas_dialogs.equalize_scaling.explicit_percent = percent;
    } else if let Some(mode) = normalized_mode {
        shell.canvas_dialogs.equalize_scaling.mode = mode.to_owned();
    }
    Ok(())
}

pub(super) fn apply_randomize_groups_params(shell: &mut UiShellState, params: &Value) -> Result<(), UiError> {
    if let Some(raw_groups) = params.get("groups").filter(|v| !v.is_null()) {
        match raw_groups {
            Value::String(text) => {
                shell
                    .canvas_dialogs
                    .randomize_groups
                    .set_groups_from_str(text)
                    .map_err(|err| UiError::Engine(bad_input_pointer_err("/groups", err)))?;
            }
            Value::Array(items) => {
                if items.is_empty() {
                    return Err(UiError::Engine(bad_input_pointer_err("/groups", "`groups` must contain at least one treatment arm")));
                }
                let mut parsed = Vec::with_capacity(items.len());
                let mut total_weight = 0usize;
                for (idx, item) in items.iter().enumerate() {
                    let (label, weight) = match item {
                        Value::String(s) => {
                            let trimmed = s.trim();
                            if trimmed.is_empty() {
                                return Err(UiError::Engine(bad_input_pointer_err(
                                    format!("/groups/{idx}"),
                                    format!("`groups[{idx}]` must be a non-empty string"),
                                )));
                            }
                            (trimmed.to_owned(), 1usize)
                        }
                        Value::Object(obj) => {
                            reject_unknown_keys_in_object(obj, "ui.table.randomizeGroups", &format!("/groups/{idx}"), &["label", "name", "weight"])
                                .map_err(UiError::Engine)?;
                            let label = opt_non_empty_str_param(item, &["label", "name"])
                                .map_err(|m| UiError::Engine(bad_input_pointer_err(format!("/groups/{idx}"), m)))?
                                .ok_or_else(|| {
                                    UiError::Engine(bad_input_pointer_err(
                                        format!("/groups/{idx}/label"),
                                        format!("`groups[{idx}]` requires a non-empty `label`"),
                                    ))
                                })?;
                            let weight = opt_usize_param(item, &["weight"])
                                .map_err(|m| UiError::Engine(bad_input_pointer_err(format!("/groups/{idx}/weight"), m)))?
                                .unwrap_or(1);
                            if weight == 0 || weight > RandomizeGroupsDialogState::MAX_GROUP_WEIGHT {
                                return Err(UiError::Engine(bad_input_pointer_err(
                                    format!("/groups/{idx}/weight"),
                                    format!("`groups[{idx}].weight` must be in 1..={}", RandomizeGroupsDialogState::MAX_GROUP_WEIGHT),
                                )));
                            }
                            (label.to_owned(), weight)
                        }
                        _ => {
                            return Err(UiError::Engine(bad_input_pointer_err(
                                format!("/groups/{idx}"),
                                format!("`groups[{idx}]` must be a string or `{{label, weight?}}` object"),
                            )));
                        }
                    };
                    total_weight = total_weight
                        .checked_add(weight)
                        .filter(|&sum| sum <= RandomizeGroupsDialogState::MAX_TOTAL_GROUP_WEIGHT)
                        .ok_or_else(|| {
                            UiError::Engine(bad_input_pointer_err(
                                "/groups",
                                format!("total group weights exceed maximum ({})", RandomizeGroupsDialogState::MAX_TOTAL_GROUP_WEIGHT),
                            ))
                        })?;
                    parsed.push((label, weight));
                }
                shell.canvas_dialogs.randomize_groups.groups = parsed;
            }
            _ => {
                return Err(UiError::Engine(bad_input_pointer_err(
                    "/groups",
                    "`groups` must be an array of arm names/objects or a comma-separated string",
                )));
            }
        }
    }

    if let Some(count) = opt_usize_param(params, &["subject_count"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/subject_count", m)))? {
        if count == 0 {
            return Err(UiError::Engine(bad_input_pointer_err("/subject_count", "`subject_count` must be >= 1")));
        }
        shell.canvas_dialogs.randomize_groups.subject_count = count;
    }

    if let Some(raw_scheme) = opt_non_empty_str_param(params, &["scheme"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/scheme", m)))? {
        let scheme = match raw_scheme.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "complete_balanced" => RandomizationSchemeKind::CompleteBalanced,
            "complete_balanced_unbiased" => RandomizationSchemeKind::CompleteBalancedUnbiased,
            "permuted_block" => RandomizationSchemeKind::PermutedBlock,
            _ => {
                return Err(UiError::Engine(bad_input_pointer_err(
                    "/scheme",
                    format!(
                        "unsupported randomization scheme `{raw_scheme}`; expected complete_balanced, complete_balanced_unbiased, or permuted_block"
                    ),
                )));
            }
        };
        shell.canvas_dialogs.randomize_groups.scheme = scheme;
    }

    if let Some(seed) = opt_u64_param(params, &["seed"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/seed", m)))? {
        if !RandomizeGroupsDialogState::is_valid_seed(seed) {
            return Err(UiError::Engine(bad_input_pointer_err("/seed", format!("`seed` must be in 1..={}", RandomizeGroupsDialogState::MAX_SEED))));
        }
        shell.canvas_dialogs.randomize_groups.seed = seed;
    }
    Ok(())
}

pub(super) fn apply_random_sample_rows_params(shell: &mut UiShellState, ds: &DataSheet, params: &Value) -> Result<(), UiError> {
    if let Some(sample_size) = opt_usize_param(params, &["sample_size"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/sample_size", m)))? {
        if sample_size == 0 {
            return Err(UiError::Engine(bad_input_pointer_err("/sample_size", "`sample_size` must be >= 1")));
        }
        shell.canvas_dialogs.random_sample_rows.sample_size = sample_size;
    }
    if let Some(seed) = opt_u64_param(params, &["seed"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/seed", m)))? {
        if !RandomizeGroupsDialogState::is_valid_seed(seed) {
            return Err(UiError::Engine(bad_input_pointer_err("/seed", format!("`seed` must be in 1..={}", RandomizeGroupsDialogState::MAX_SEED))));
        }
        shell.canvas_dialogs.random_sample_rows.seed = seed;
    }
    if let Some(col) = opt_usize_param(params, &["stratify_column"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/stratify_column", m)))? {
        let col_count = ds.archetype.column_count();
        if col >= col_count {
            return Err(UiError::Engine(bad_input_pointer_err(
                "/stratify_column",
                format!("`stratify_column` {col} out of range (sheet has {col_count} columns)"),
            )));
        }
        shell.canvas_dialogs.random_sample_rows.stratify_column = Some(col);
    }
    Ok(())
}

fn parse_simulated_column(idx: usize, item: &Value) -> Result<SimulatedDistColumnDraft, UiError> {
    let prefix = format!("/columns/{idx}");
    let Some(obj) = item.as_object() else {
        return Err(UiError::Engine(bad_input_pointer_err(&prefix, format!("`columns[{idx}]` must be a JSON object"))));
    };
    let raw_dist = opt_non_empty_str_param(item, &["distribution"])
        .map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/distribution"), m)))?
        .ok_or_else(|| {
            UiError::Engine(bad_input_pointer_err(format!("{prefix}/distribution"), format!("`columns[{idx}]` requires `distribution`")))
        })?;
    let (dist, allowed): (SimDistKind, &[&str]) = match raw_dist.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "uniform" => (SimDistKind::Uniform, &["name", "distribution", "min", "max"]),
        "gaussian" | "normal" => (SimDistKind::Gaussian, &["name", "distribution", "mean", "sd"]),
        "log_normal" | "lognormal" => (SimDistKind::LogNormal, &["name", "distribution", "mean_log", "sd_log"]),
        "binomial" => (SimDistKind::Binomial, &["name", "distribution", "trials", "p"]),
        "poisson" => (SimDistKind::Poisson, &["name", "distribution", "lambda"]),
        "exponential" => (SimDistKind::Exponential, &["name", "distribution", "rate"]),
        _ => {
            return Err(UiError::Engine(bad_input_pointer_err(format!("{prefix}/distribution"), format!("unsupported distribution `{raw_dist}`"))));
        }
    };
    reject_unknown_keys_in_object(obj, "ui.table.simulateDistributions", &prefix, allowed).map_err(UiError::Engine)?;

    let mut draft = SimulatedDistColumnDraft {
        name: opt_non_empty_str_param(item, &["name"])
            .map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/name"), m)))?
            .map_or_else(|| format!("Simulated {}", idx + 1), str::to_owned),
        distribution: dist,
        ..SimulatedDistColumnDraft::default()
    };
    match dist {
        SimDistKind::Uniform => {
            if let Some(min) = opt_finite_f64_param(item, &["min"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/min"), m)))? {
                draft.min = min;
            }
            if let Some(max) = opt_finite_f64_param(item, &["max"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/max"), m)))? {
                draft.max = max;
            }
        }
        SimDistKind::Gaussian => {
            if let Some(mean) =
                opt_finite_f64_param(item, &["mean"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/mean"), m)))?
            {
                draft.mean = mean;
            }
            if let Some(sd) = opt_finite_f64_param(item, &["sd"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/sd"), m)))? {
                draft.sd = sd;
            }
        }
        SimDistKind::LogNormal => {
            if let Some(mean_log) =
                opt_finite_f64_param(item, &["mean_log"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/mean_log"), m)))?
            {
                draft.mean_log = mean_log;
            }
            if let Some(sd_log) =
                opt_finite_f64_param(item, &["sd_log"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/sd_log"), m)))?
            {
                draft.sd_log = sd_log;
            }
        }
        SimDistKind::Binomial => {
            if let Some(trials) =
                opt_u64_param(item, &["trials"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/trials"), m)))?
            {
                draft.trials = trials;
            }
            if let Some(p) = opt_finite_f64_param(item, &["p"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/p"), m)))? {
                draft.p = p;
            }
        }
        SimDistKind::Poisson => {
            if let Some(lambda) =
                opt_finite_f64_param(item, &["lambda"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/lambda"), m)))?
            {
                draft.lambda = lambda;
            }
        }
        SimDistKind::Exponential => {
            if let Some(rate) =
                opt_finite_f64_param(item, &["rate"]).map_err(|m| UiError::Engine(bad_input_pointer_err(format!("{prefix}/rate"), m)))?
            {
                draft.rate = rate;
            }
        }
    }
    if !draft.has_valid_params() {
        return Err(UiError::Engine(bad_input_pointer_err(prefix, format!("`columns[{idx}]` has out-of-domain parameters for `{}`", dist.as_str()))));
    }
    Ok(draft)
}

pub(super) fn apply_simulate_distributions_params(shell: &mut UiShellState, params: &Value) -> Result<(), UiError> {
    if let Some(n_rows) = opt_usize_param(params, &["n_rows"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/n_rows", m)))? {
        if !(1..=curvebook_doc::MAX_ROWS).contains(&n_rows) {
            return Err(UiError::Engine(bad_input_pointer_err("/n_rows", format!("`n_rows` must be between 1 and {}", curvebook_doc::MAX_ROWS))));
        }
        shell.canvas_dialogs.simulate_distributions.n_rows = n_rows;
    }
    if let Some(seed) = opt_u64_param(params, &["seed"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/seed", m)))? {
        shell.canvas_dialogs.simulate_distributions.seed = seed;
    }
    if let Some(raw_cols) = params.get("columns").filter(|v| !v.is_null()) {
        let Some(arr) = raw_cols.as_array() else {
            return Err(UiError::Engine(bad_input_pointer_err("/columns", "`columns` must be a non-empty array of distribution column specs")));
        };
        if arr.is_empty() {
            return Err(UiError::Engine(bad_input_pointer_err("/columns", "`columns` must contain at least one column")));
        }
        let mut parsed = Vec::with_capacity(arr.len());
        for (idx, item) in arr.iter().enumerate() {
            parsed.push(parse_simulated_column(idx, item)?);
        }
        shell.canvas_dialogs.simulate_distributions.columns = parsed;
        shell.canvas_dialogs.simulate_distributions.selected_col_idx = 0;
    }
    Ok(())
}

pub(super) fn apply_insert_model_equation_params(shell: &mut UiShellState, doc: &ProjectDocument, params: &Value) -> Result<(), UiError> {
    if let Some(raw_res) =
        opt_non_empty_str_param(params, &["result_sheet_id"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/result_sheet_id", m)))?
    {
        let rid = SheetId::try_new(raw_res).map_err(|e| UiError::Engine(bad_input_pointer_err("/result_sheet_id", e.to_string())))?;
        if doc.result_sheet(&rid).is_none() {
            return Err(UiError::NotFound(format!("result sheet `{raw_res}` not found")));
        }
        if !shell.canvas_dialogs.insert_model_equation.available_result_ids.contains(&rid) {
            return Err(UiError::Engine(bad_input_pointer_err(
                "/result_sheet_id",
                format!("result sheet `{raw_res}` does not contain a regression model equation"),
            )));
        }
        shell.canvas_dialogs.insert_model_equation.result_sheet_id = Some(rid);
    }
    if let Some(raw_mode) = opt_non_empty_str_param(params, &["mode"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/mode", m)))? {
        let mode = match raw_mode.trim().to_ascii_lowercase().as_str() {
            "substituted" => EquationDisplayMode::Substituted,
            "symbolic" => EquationDisplayMode::Symbolic,
            _ => {
                return Err(UiError::Engine(bad_input_pointer_err(
                    "/mode",
                    format!("unsupported model equation mode `{raw_mode}`; expected substituted or symbolic"),
                )));
            }
        };
        shell.canvas_dialogs.insert_model_equation.mode = mode;
    }
    Ok(())
}

pub(super) fn apply_create_graph_params(shell: &mut UiShellState, params: &Value) -> Result<(), UiError> {
    if let Some(raw_kind) = opt_non_empty_str_param(params, &["kind"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/kind", m)))? {
        let norm: String = raw_kind.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        let canonical = match norm.as_str() {
            "auto" => "auto",
            "xy" => "xy",
            "column" => "column",
            "grouped" => "grouped",
            "contingency" => "contingency",
            "survival" => "survival",
            "partsofwhole" => "parts_of_whole",
            "multiplevariables" => "multiple_variables",
            "nested" => "nested",
            "histogram" => "histogram",
            _ => {
                return Err(UiError::Engine(bad_input_pointer_err("/kind", format!("unsupported graph kind `{raw_kind}`"))));
            }
        };
        shell.canvas_dialogs.create_graph.kind_slug = canonical.to_owned();
    }
    if let Some(one_per) =
        opt_bool_param(params, &["one_per_data_set"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/one_per_data_set", m)))?
    {
        shell.canvas_dialogs.create_graph.one_per_data_set = one_per;
    }
    if let Some(y_title) = opt_str_param(params, &["y_axis_title"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/y_axis_title", m)))? {
        shell.canvas_dialogs.create_graph.y_axis_title = y_title.to_owned();
    }
    Ok(())
}

pub(in crate::control_io) const fn active_dialog_name(dialog: &ActiveDialog) -> &'static str {
    match dialog {
        ActiveDialog::None => "None",
        ActiveDialog::AnalyzeSheet { .. } => "AnalyzeSheet",
        ActiveDialog::DuplicateAnalysisPrompt { .. } => "DuplicateAnalysisPrompt",
        ActiveDialog::EditAnalysisParameters { .. } => "EditAnalysisParameters",
        ActiveDialog::ChangeDataAnalyzed { .. } => "ChangeDataAnalyzed",
        ActiveDialog::ConstantHookPicker { .. } => "ConstantHookPicker",
        ActiveDialog::ChangeGraphType { .. } => "ChangeGraphType",
        ActiveDialog::PairwiseComparisons { .. } => "PairwiseComparisons",
        ActiveDialog::BubblePlotInspector { .. } => "BubblePlotInspector",
        ActiveDialog::ApplyStyleFrom { .. } => "ApplyStyleFrom",
        ActiveDialog::ApplyPipeline { .. } => "ApplyPipeline",
        ActiveDialog::PageLayoutComposer { .. } => "PageLayoutComposer",
        ActiveDialog::ExportFigure { .. } => "ExportFigure",
        ActiveDialog::ConvertArchetype { .. } => "ConvertArchetype",
        ActiveDialog::ImportReshape => "ImportReshape",
        ActiveDialog::ImportDataPreview => "ImportDataPreview",
        ActiveDialog::ExcludeWithReason { .. } => "ExcludeWithReason",
        ActiveDialog::FormatSelectedPoints { .. } => "FormatSelectedPoints",
        ActiveDialog::PowerAndSampleSize => "PowerAndSampleSize",
        ActiveDialog::Print { .. } => "Print",
        ActiveDialog::RandomizeGroups => "RandomizeGroups",
        ActiveDialog::RandomSampleRows { .. } => "RandomSampleRows",
        ActiveDialog::SimulateDistributions => "SimulateDistributions",
        ActiveDialog::InsertModelEquation { .. } => "InsertModelEquation",
        ActiveDialog::CreateGraph { .. } => "CreateGraph",
        ActiveDialog::EqualizeScaling { .. } => "EqualizeScaling",
        ActiveDialog::FormatEmbeddedTable { .. } => "FormatEmbeddedTable",
        ActiveDialog::FormatImage { .. } => "FormatImage",
        ActiveDialog::CommandPalette => "CommandPalette",
        ActiveDialog::Checkpoints => "Checkpoints",
        ActiveDialog::About => "About",
        ActiveDialog::Cite => "Cite",
        ActiveDialog::ImportWarnings => "ImportWarnings",
        ActiveDialog::ImportProjectMode { .. } => "ImportProjectMode",
        ActiveDialog::CsvExportOptions(_) => "CsvExportOptions",
        ActiveDialog::ExportAllTablesExistingFiles { .. } => "ExportAllTablesExistingFiles",
        ActiveDialog::PzfxExportConfirm { .. } => "PzfxExportConfirm",
        ActiveDialog::ArchiveExportConfirm { .. } => "ArchiveExportConfirm",
        ActiveDialog::ExportPptx => "ExportPptx",
        ActiveDialog::ExportDocx => "ExportDocx",
    }
}

fn open_shell_action_modal(app: &mut UiApp, modal: crate::egui_shell::app_modals::ShellActionModal) {
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    app.egui_views.app_modals.close_all();
    app.egui_views.app_modals.shell_action = Some(modal);
    app.mutation_seq.0 = app.mutation_seq.0.wrapping_add(1);
}

pub(super) fn dispatch_ui_app_manual(app: &mut UiApp) -> Value {
    open_shell_action_modal(app, crate::egui_shell::app_modals::ShellActionModal::UserManual { section: 0 });
    json!({ "dialog": "UserManual", "open": true })
}

pub(super) fn dispatch_ui_sheet_rename_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let explicit = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    let blocked_by_overlay_or_modal =
        app.nav.welcome.open || app.egui_views.launcher_open || crate::control_io::host_routing::has_blocking_stage_modal(app);
    if explicit.is_none() && blocked_by_overlay_or_modal {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let sheet_id = {
        let doc = app.session.document();
        let resolved = match explicit {
            Some(id) => id,
            None => {
                let gallery_single = (app.nav.gallery.open && app.nav.gallery.selected_ids.len() == 1)
                    .then(|| app.nav.gallery.selected_ids.iter().next().cloned())
                    .flatten()
                    .filter(|id| crate::egui_shell::doc_sheet_title(doc, id).is_some());
                match gallery_single.or_else(|| doc.active_sheet_id.clone()) {
                    Some(id) => id,
                    None => return Ok(json!({ "applied": false, "reason": "no active sheet to rename" })),
                }
            }
        };
        if crate::egui_shell::doc_sheet_title(doc, &resolved).is_none() {
            return Err(UiError::NotFound(format!("sheet `{}` not found", resolved.as_str())));
        }
        if doc.is_sheet_frozen(&resolved) {
            return Ok(json!({ "applied": false, "reason": "sheet is frozen (read-only)" }));
        }
        resolved
    };

    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette) {
        app.canvas_dialogs.active_dialog = ActiveDialog::None;
    }

    if app.nav.gallery.open {
        let title = crate::egui_shell::doc_sheet_title(app.session.document(), &sheet_id).unwrap_or(sheet_id.as_str()).to_owned();
        app.egui_views.center_stage.gallery_renaming =
            Some(crate::egui_shell::center_stage::GalleryInlineRenameState { sheet_id: sheet_id.clone(), draft: title, request_focus: true });
        app.mutation_seq.0 = app.mutation_seq.0.wrapping_add(1);
        return Ok(json!({ "inline_rename": true, "surface": "portfolio_gallery", "sheet_id": sheet_id.as_str() }));
    }

    app.nav.navigator_open = true;
    app.egui_views.leading_collapsed_rail = false;
    if let Some(section) = app.session.document().sheet_section(&sheet_id) {
        app.nav.set_section_collapsed(section, false);
        if !app.egui_views.leading_dock.kind_chip.matches_section(section) {
            app.egui_views.leading_dock.kind_chip = crate::egui_shell::leading_dock::NavigatorKindChip::All;
        }
    }
    let upstream = app.session.document().upstream_dependencies(&sheet_id);
    for up_id in upstream {
        app.nav.set_nested_parent_collapsed(up_id, false);
    }
    if let Some(info) = app.session.document().info_sheet(&sheet_id) {
        let linked: Vec<SheetId> = info.linked_data_sheets.clone();
        for data_id in linked {
            app.nav.set_nested_parent_collapsed(data_id, false);
        }
    }
    let query_lower = app.egui_views.leading_dock.search_draft.trim().to_lowercase();
    if !query_lower.is_empty()
        && app
            .nav
            .all_entries
            .iter()
            .find(|e| e.sheet_id == sheet_id)
            .is_some_and(|e| !crate::egui_shell::leading_dock::entry_matches_query(e, &query_lower))
    {
        app.egui_views.leading_dock.search_draft.clear();
        app.egui_views.leading_dock.last_synced_query.clear();
        app.nav.search_query.clear();
    }
    app.egui_views.leading_dock.request_scroll_to_sheet(sheet_id.clone());
    app.egui_views.leading_dock.focus_cursor = Some(crate::egui_shell::leading_dock::NavigatorTreeNode::Sheet(sheet_id.clone()));
    app.egui_views.leading_dock.focus_cursor_parent = None;
    app.egui_views.leading_dock.rename_reveal_pending = true;
    app.egui_views.leading_dock.rename_return_pane = Some(crate::workspace_nav::ActiveWorkspacePane::Navigator);
    crate::egui_shell::leading_dock::begin_inline_rename(app.session.document(), &mut app.shell.egui_views.leading_dock, sheet_id.clone());
    app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::Navigator;
    app.mutation_seq.0 = app.mutation_seq.0.wrapping_add(1);
    Ok(json!({ "inline_rename": true, "surface": "navigator", "sheet_id": sheet_id.as_str() }))
}

pub(super) fn dispatch_ui_decimal_format_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let explicit = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    if explicit.is_none() && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let (sheet_id, popover) = {
        let doc = app.session.document();
        let sheet_id = match explicit {
            Some(id) => id,
            None => match doc
                .active_sheet_id
                .clone()
                .filter(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen) || doc.result_sheet(id).is_some_and(|rs| !rs.is_imported()))
            {
                Some(id) => id,
                None => return Ok(json!({ "applied": false, "reason": "no active editable data or result sheet" })),
            },
        };
        let preferred_col = opt_usize_param(params, &["col"])
            .map_err(|m| UiError::Engine(bad_input_pointer_err("/col", m)))?
            .or_else(|| app.shell.grid.active_cell_for_sheet(&sheet_id).map(|c| c.col));
        let Some(popover) = crate::egui_shell::app_modals::build_decimal_format_popover(doc, &sheet_id, preferred_col, None) else {
            return Err(UiError::InvalidParam(format!("sheet `{}` does not support Decimal Format", sheet_id.as_str())));
        };
        (sheet_id, popover)
    };
    app.egui_views.app_modals.decimal_format_popover = Some(popover);
    app.mutation_seq.0 = app.mutation_seq.0.wrapping_add(1);
    Ok(json!({ "dialog": "DecimalFormat", "sheet_id": sheet_id.as_str() }))
}

pub(super) fn dispatch_ui_recode_levels_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let explicit = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    if explicit.is_none() && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let (sheet_id, modal) = {
        let doc = app.session.document();
        let sheet_id = match explicit {
            Some(id) => id,
            None => match doc
                .active_sheet_id
                .clone()
                .filter(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen && matches!(ds.archetype, TableArchetype::MultipleVariables(_))))
            {
                Some(id) => id,
                None => return Ok(json!({ "applied": false, "reason": "no active editable Multiple Variables table" })),
            },
        };
        let preferred_col = opt_usize_param(params, &["col"])
            .map_err(|m| UiError::Engine(bad_input_pointer_err("/col", m)))?
            .or_else(|| app.shell.grid.active_cell_for_sheet(&sheet_id).map(|c| c.col));
        let Some(modal) = crate::egui_shell::app_modals::build_recode_levels_modal(doc, &sheet_id, preferred_col) else {
            return Err(UiError::InvalidParam(format!("sheet `{}` is not an editable Multiple Variables table", sheet_id.as_str())));
        };
        (sheet_id, modal)
    };
    open_shell_action_modal(app, modal);
    Ok(json!({ "dialog": "RecodeLevels", "sheet_id": sheet_id.as_str() }))
}

pub(super) fn dispatch_ui_insert_col_or_rows_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let explicit = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    if explicit.is_none() && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let (sheet_id, popover) = {
        let doc = app.session.document();
        let sheet_id = match explicit {
            Some(id) => id,
            None => match doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen)) {
                Some(id) => id,
                None => return Ok(json!({ "applied": false, "reason": "no active editable data sheet" })),
            },
        };
        let default_column = opt_bool_param(params, &["column"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/column", m)))?.unwrap_or(false);
        let active_cell = app.shell.grid.active_cell_for_sheet(&sheet_id);
        let at_row = active_cell.map(|c| c.row).or_else(|| app.shell.grid.active_x_cell_for_sheet(&sheet_id).map(|(r, _)| r));
        let at_col = active_cell.map(|c| c.col);
        let popover = crate::egui_shell::app_modals::build_insert_col_or_rows_popover(doc, &sheet_id, default_column, at_row, at_col, None)
            .ok_or_else(|| UiError::NotFound(format!("data sheet `{}` not found", sheet_id.as_str())))?;
        (sheet_id, popover)
    };
    app.egui_views.app_modals.insert_col_rows_popover = Some(popover);
    Ok(json!({ "dialog": "InsertColumnOrRows", "sheet_id": sheet_id.as_str() }))
}

pub(super) fn dispatch_ui_fill_series_open(app: &mut UiApp, params: &Value) -> Result<Value, UiError> {
    let explicit = resolve_sheet_id_param(params).map_err(UiError::InvalidParam)?;
    if explicit.is_none() && !crate::control_io::host_routing::is_sheet_stage_interactive(app) {
        return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
    }
    let locale = app.locale.clone();
    let (sheet_id, modal) = {
        let doc = app.session.document();
        let sheet_id = match explicit {
            Some(id) => id,
            None => match doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen)) {
                Some(id) => id,
                None => return Ok(json!({ "applied": false, "reason": "no active editable data sheet" })),
            },
        };
        let ds = doc.data_sheet(&sheet_id).ok_or_else(|| UiError::NotFound(format!("data sheet `{}` not found", sheet_id.as_str())))?;
        let active_cell = app.shell.grid.active_cell_for_sheet(&sheet_id);
        let active_x = app.shell.grid.active_x_cell_for_sheet(&sheet_id);
        let explicit_col = opt_usize_param(params, &["col"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/col", m)))?;
        let explicit_subcol = opt_usize_param(params, &["subcol"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/subcol", m)))?;
        let target_opt = opt_non_empty_str_param(params, &["target"]).map_err(|m| UiError::Engine(bad_input_pointer_err("/target", m)))?;
        let preferred_target = match target_opt.map(str::to_ascii_lowercase).as_deref() {
            Some("x_column" | "x" | "time") => {
                if explicit_col.is_some() {
                    return Err(UiError::Engine(bad_input_pointer_err("/col", "`col` does not apply when `target` is `x_column`")));
                }
                Some(curvebook_engine::cmd::table::FillSeriesTarget::XColumn { subcol: explicit_subcol })
            }
            Some("row_titles" | "row_title") => {
                if explicit_col.is_some() {
                    return Err(UiError::Engine(bad_input_pointer_err("/col", "`col` does not apply when `target` is `row_titles`")));
                }
                if explicit_subcol.is_some() {
                    return Err(UiError::Engine(bad_input_pointer_err("/subcol", "`subcol` does not apply when `target` is `row_titles`")));
                }
                Some(curvebook_engine::cmd::table::FillSeriesTarget::RowTitles)
            }
            Some("data_column" | "column" | "data") => Some(curvebook_engine::cmd::table::FillSeriesTarget::DataColumn {
                col: explicit_col.or_else(|| active_cell.map(|c| c.col)).unwrap_or(0),
                subcol: explicit_subcol,
            }),
            Some(other) => {
                return Err(UiError::Engine(bad_input_pointer_err(
                    "/target",
                    format!("unsupported fill series target `{other}`; expected x_column, data_column, or row_titles"),
                )));
            }
            None => {
                if let Some(col) = explicit_col {
                    Some(curvebook_engine::cmd::table::FillSeriesTarget::DataColumn { col, subcol: explicit_subcol })
                } else if let Some((_, sc)) = active_x {
                    Some(curvebook_engine::cmd::table::FillSeriesTarget::XColumn { subcol: Some(sc) })
                } else {
                    active_cell.map(|c| curvebook_engine::cmd::table::FillSeriesTarget::DataColumn { col: c.col, subcol: Some(c.subcol) })
                }
            }
        };
        let start_row = opt_usize_param(params, &["start_row"])
            .map_err(|m| UiError::Engine(bad_input_pointer_err("/start_row", m)))?
            .or_else(|| active_cell.map(|c| c.row))
            .or_else(|| active_x.map(|(r, _)| r))
            .unwrap_or(0);
        let default_count = opt_usize_param(params, &["count"])
            .map_err(|m| UiError::Engine(bad_input_pointer_err("/count", m)))?
            .unwrap_or_else(|| ds.archetype.row_count().saturating_sub(start_row).max(5));
        let modal = crate::egui_shell::app_modals::build_fill_series_modal(doc, &sheet_id, preferred_target, start_row, default_count, &locale)
            .ok_or_else(|| UiError::NotFound(format!("data sheet `{}` not found", sheet_id.as_str())))?;
        (sheet_id, modal)
    };
    open_shell_action_modal(app, modal);
    Ok(json!({ "dialog": "FillSeries", "sheet_id": sheet_id.as_str() }))
}
