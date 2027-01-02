//! MCP `prompts/list` and `prompts/get` workflow templates for scientific analysis and publication graphics.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Metadata describing an optional or required argument on an MCP prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptArgument {
    pub name: String,
    pub description: String,
    pub required: bool,
}

/// Prompt entry exposed in MCP `prompts/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDescriptor {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub arguments: Vec<PromptArgument>,
}

/// Content body inside a prompt message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTextContent {
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
}

/// Single turn returned by MCP `prompts/get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptMessage {
    pub role: String,
    pub content: PromptTextContent,
}

/// Complete response payload for MCP `prompts/get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptGetResult {
    pub description: String,
    pub messages: Vec<PromptMessage>,
}

/// Completion source for an MCP prompt argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PromptArgCompletion {
    SheetIdAll,
    SheetIdGraphsAndLayouts,
    Static(&'static [&'static str]),
    None,
}

/// Declarative specification for one prompt argument.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PromptArgSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
    pub completion: PromptArgCompletion,
}

/// Single declarative specification for an MCP workflow prompt.
pub(crate) struct PromptSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub arguments: &'static [PromptArgSpec],
    pub builder: fn(&Map<String, Value>) -> Result<PromptGetResult, String>,
}

const RESPONSE_TYPE_VALUES: &[&str] = &["agonist", "antagonist"];
const BOOL_STR_VALUES: &[&str] = &["true", "false"];
const PARAMETRIC_VALUES: &[&str] = &["true", "false", "unknown"];
const TARGET_FORMAT_VALUES: &[&str] = &["pdf", "svg", "tiff", "png", "jpg", "emf"];
const ANOVA_DESIGN_VALUES: &[&str] = &["one_way", "welch", "kruskal_wallis", "two_way"];
const SURVIVAL_COMPARE_VALUES: &[&str] = &["log_rank", "gehan_breslow_wilcoxon"];

const PROMPTS: &[PromptSpec] = &[
    PromptSpec {
        name: "dose_response_curve_fit",
        title: "Dose-Response 4PL Curve Fit",
        description: "Step-by-step workflow to fit a 4-parameter agonist/antagonist dose-response curve, overlay it on a graph, and inspect EC50/IC50 scalars.",
        arguments: &[
            PromptArgSpec {
                name: "sheet_id",
                description: "Target XY data sheet ID (defaults to xy-1).",
                required: false,
                completion: PromptArgCompletion::SheetIdAll,
            },
            PromptArgSpec {
                name: "response_type",
                description: "Response direction: agonist or antagonist (defaults to agonist).",
                required: false,
                completion: PromptArgCompletion::Static(RESPONSE_TYPE_VALUES),
            },
        ],
        builder: build_dose_response_prompt,
    },
    PromptSpec {
        name: "choose_two_group_test",
        title: "Choose Two-Group Statistical Test",
        description: "Decision checklist and CurveBook command sequence for choosing between parametric and non-parametric two-group comparisons.",
        arguments: &[
            PromptArgSpec {
                name: "sheet_id",
                description: "Column or grouped data sheet ID.",
                required: false,
                completion: PromptArgCompletion::SheetIdAll,
            },
            PromptArgSpec {
                name: "paired",
                description: "String `'true'` or `'false'` indicating whether observations are matched/paired (MCP prompt arguments must be strings).",
                required: false,
                completion: PromptArgCompletion::Static(BOOL_STR_VALUES),
            },
            PromptArgSpec {
                name: "parametric",
                description: "String `'true'`, `'false'`, or `'unknown'` indicating whether normality and variance assumptions hold (MCP prompt arguments must be strings).",
                required: false,
                completion: PromptArgCompletion::Static(PARAMETRIC_VALUES),
            },
        ],
        builder: build_two_group_prompt,
    },
    PromptSpec {
        name: "publication_figure_checklist",
        title: "Publication Figure Preflight & Export",
        description: "Preflight and export workflow for producing vector (SVG/PDF/EMF) or high-DPI raster (TIFF/PNG/JPG) publication figures.",
        arguments: &[
            PromptArgSpec {
                name: "graph_sheet_id",
                description: "GraphSheet or LayoutSheet ID.",
                required: false,
                completion: PromptArgCompletion::SheetIdGraphsAndLayouts,
            },
            PromptArgSpec {
                name: "target_format",
                description: "Desired export format (pdf, svg, emf, tiff, png, jpg).",
                required: false,
                completion: PromptArgCompletion::Static(TARGET_FORMAT_VALUES),
            },
        ],
        builder: build_publication_figure_prompt,
    },
    PromptSpec {
        name: "anova_multiple_comparisons",
        title: "ANOVA & Multiple Comparisons",
        description: "Multi-group comparison workflow covering one-way, Welch, Kruskal-Wallis, and two-way ANOVA with exact multiplicity-adjusted P values and optional compact letter display.",
        arguments: &[
            PromptArgSpec {
                name: "sheet_id",
                description: "Column or grouped data sheet ID (defaults to col-1, or grp-1 for two_way).",
                required: false,
                completion: PromptArgCompletion::SheetIdAll,
            },
            PromptArgSpec {
                name: "design",
                description: "ANOVA design: one_way, welch, kruskal_wallis, or two_way (defaults to one_way).",
                required: false,
                completion: PromptArgCompletion::Static(ANOVA_DESIGN_VALUES),
            },
            PromptArgSpec {
                name: "show_cld",
                description: "String `'true'` or `'false'` to annotate the graph with Compact Letter Display (defaults to `'false'`; MCP prompt arguments must be strings).",
                required: false,
                completion: PromptArgCompletion::Static(BOOL_STR_VALUES),
            },
        ],
        builder: build_anova_prompt,
    },
    PromptSpec {
        name: "survival_kaplan_meier",
        title: "Kaplan-Meier Survival Analysis",
        description: "Kaplan-Meier survival curve estimation, log-rank or Gehan-Breslow-Wilcoxon curve comparison, exact P-value reporting, and survival plot verification.",
        arguments: &[
            PromptArgSpec {
                name: "sheet_id",
                description: "Survival or multiple-variables data sheet ID (defaults to surv-1).",
                required: false,
                completion: PromptArgCompletion::SheetIdAll,
            },
            PromptArgSpec {
                name: "compare_test",
                description: "Curve comparison test: log_rank or gehan_breslow_wilcoxon (defaults to log_rank).",
                required: false,
                completion: PromptArgCompletion::Static(SURVIVAL_COMPARE_VALUES),
            },
        ],
        builder: build_survival_prompt,
    },
    PromptSpec {
        name: "microplate_dose_response",
        title: "Microplate Assay to Dose-Response",
        description: "End-to-end 96/384-well microplate workflow from importing plate readings and mapping well roles to blank subtraction, 4PL dose-response fitting, and figure preview.",
        arguments: &[
            PromptArgSpec {
                name: "plate_path",
                description: "Filesystem path to the microplate readings CSV/TSV/XLSX file (defaults to plate.csv).",
                required: false,
                completion: PromptArgCompletion::None,
            },
            PromptArgSpec {
                name: "response_type",
                description: "Response direction: agonist or antagonist (defaults to agonist).",
                required: false,
                completion: PromptArgCompletion::Static(RESPONSE_TYPE_VALUES),
            },
        ],
        builder: build_microplate_dose_response_prompt,
    },
    PromptSpec {
        name: "import_and_audit_legacy_file",
        title: "Import and Audit .pzfx / .prism File",
        description: "Import a .pzfx or .prism file, inspect import warnings and sheet parity, recalculate analyses, preflight figures, and save as a native .curvebook archive.",
        arguments: &[PromptArgSpec {
            name: "path",
            description: "Filesystem path to the .pzfx or .prism file to import (defaults to study.pzfx).",
            required: false,
            completion: PromptArgCompletion::None,
        }],
        builder: build_import_audit_prompt,
    },
];

/// Return the declarative specification for a registered prompt by name.
#[must_use]
pub(crate) fn find_prompt(name: &str) -> Option<&'static PromptSpec> {
    PROMPTS.iter().find(|spec| spec.name == name)
}

/// Return all registered guided workflow prompts.
#[must_use]
pub fn list_prompts() -> Vec<PromptDescriptor> {
    PROMPTS
        .iter()
        .map(|spec| PromptDescriptor {
            name: String::from(spec.name),
            title: Some(String::from(spec.title)),
            description: String::from(spec.description),
            arguments: spec
                .arguments
                .iter()
                .map(|arg| PromptArgument { name: String::from(arg.name), description: String::from(arg.description), required: arg.required })
                .collect(),
        })
        .collect()
}

const MULTILINGUAL_RESPONSE_GUIDANCE: &str =
    "\nRespond to the user in their language while keeping canonical CurveBook command IDs, parameter names, and statistical test identifiers clear.";

/// Render a prompt by name and argument map, returning `Err(msg)` for unknown names or invalid
/// argument types.
pub fn get_prompt(name: &str, args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let Some(spec) = find_prompt(name) else {
        return Err(format!("unknown prompt: {name}"));
    };
    reject_unknown_prompt_args(spec.name, args, spec.arguments)?;
    let mut rendered = (spec.builder)(args)?;
    if let Some(last) = rendered.messages.last_mut() {
        last.content.text.push_str(MULTILINGUAL_RESPONSE_GUIDANCE);
    }
    Ok(rendered)
}

fn reject_unknown_prompt_args(prompt: &str, args: &Map<String, Value>, allowed: &[PromptArgSpec]) -> Result<(), String> {
    for key in args.keys() {
        if !allowed.iter().any(|arg| arg.name == key.as_str()) {
            let names: Vec<&str> = allowed.iter().map(|arg| arg.name).collect();
            return Err(format!("unknown argument \"{key}\" for prompt \"{prompt}\"; allowed arguments: {}", names.join(", ")));
        }
    }
    Ok(())
}

fn read_opt_str_arg(args: &Map<String, Value>, key: &str, default: &str) -> Result<String, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default.to_owned()),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { Err(format!("prompt argument \"{key}\" must not be empty")) } else { Ok(trimmed.to_owned()) }
        }
        Some(_) => Err(format!("prompt argument \"{key}\" must be a string")),
    }
}

fn validate_enum_arg<'a>(key: &str, raw: &str, allowed: &[&'a str]) -> Result<&'a str, String> {
    allowed
        .iter()
        .copied()
        .find(|cand| raw.eq_ignore_ascii_case(cand))
        .ok_or_else(|| format!("invalid value \"{raw}\" for prompt argument \"{key}\"; expected one of: {}", allowed.join(", ")))
}

fn build_dose_response_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let sheet_id = read_opt_str_arg(args, "sheet_id", "xy-1")?;
    let response_raw = read_opt_str_arg(args, "response_type", "agonist")?;
    let response_type = validate_enum_arg("response_type", &response_raw, RESPONSE_TYPE_VALUES)?;
    let equation = if response_type == "antagonist" { "log_inhibitor_vs_response_4pl" } else { "log_agonist_vs_response_4pl" };

    let text = format!(
        "Run a reproducible 4PL dose-response workflow on XY sheet '{sheet_id}':\n\
         1. Inspect the sheet via `inspect_project` (`{{\"sheet_id\":\"{sheet_id}\",\"include_cells\":true,\"max_rows\":20}}`) or read `sheet://{sheet_id}` to confirm X concentrations are log10-transformed.\n\
         2. If concentrations are linear, run `transform.run` with log10 transform on X before fitting.\n\
         3. Run `fit.run` via `run_command` (or `enable_toolset` group `'analysis'`) with `{{\"sheet_id\":\"fit-1\",\"source_sheet_id\":\"{sheet_id}\",\"equation_id\":\"{equation}\",\"method\":\"rout\",\"identify_unstable_parameters\":true}}` (use `\"method\":\"least_squares\"` for standard OLS or `\"method\":\"rout\"` for automatic ROUT outlier exclusion + OLS refit).\n\
         4. Inspect compact diagnostics via `inspect_project` (`{{\"sheet_id\":\"fit-1\",\"include_cells\":true,\"tab_id\":\"nonlinear_parameters\"}}`) or read `result://fit-1?include_curves=false` (omit dense curve sample arrays) to check `LogEC50`/`LogIC50`, HillSlope, R2, outlier flags, and diagnostic `checklist` warnings.\n\
         5. Overlay the fitted curves on the linked graph via `graph.setRegressionOverlay` (`\"all_series\":true` draws one curve per fitted data set) and visually verify with `render_preview`."
    );

    Ok(PromptGetResult {
        description: String::from("4-parameter dose-response nonlinear regression and figure verification workflow."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

fn build_two_group_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let sheet_id = read_opt_str_arg(args, "sheet_id", "col-1")?;
    let paired_raw = read_opt_str_arg(args, "paired", "false")?;
    let paired = validate_enum_arg("paired", &paired_raw, BOOL_STR_VALUES)?;
    let parametric_raw = read_opt_str_arg(args, "parametric", "unknown")?;
    let parametric = validate_enum_arg("parametric", &parametric_raw, PARAMETRIC_VALUES)?;

    let recommendation: String = match (paired == "true", parametric) {
        (true, "true") => String::from("Paired Student's t-test (assume Gaussian distribution of differences)."),
        (true, "false") => String::from("Wilcoxon matched-pairs signed-rank test (non-parametric paired)."),
        (true, _) => String::from(
            "Start by evaluating paired differences for normality (e.g. Shapiro-Wilk); use Paired t-test if Gaussian or Wilcoxon matched-pairs otherwise.",
        ),
        (false, "true") => String::from("Unpaired Welch's t-test (robust when variances may differ) or Student's t-test if equal SDs are verified."),
        (false, "false") => String::from("Mann-Whitney U test (non-parametric rank test for independent groups)."),
        (false, _) => format!(
            "Inspect `sheet://{sheet_id}` sample size and distribution first; prefer Welch's t-test for roughly Gaussian continuous data or Mann-Whitney for skewed/ordinal data."
        ),
    };

    let text = format!(
        "Selecting a two-group comparison for sheet '{sheet_id}' (paired={paired}, parametric={parametric}):\n\
         - Guidance: {recommendation}\n\
         - Steps in CurveBook:\n\
           1. Read `sheet://{sheet_id}?max_rows=20` (or call `inspect_project` `{{\"sheet_id\":\"{sheet_id}\",\"include_cells\":true,\"max_rows\":20}}`) to check group counts, missing values, and excluded cells.\n\
           2. Execute `stats.run` via `run_command` (`{{\"command_id\":\"stats.run\",\"params\":{{\"sheet_id\":\"stats-1\",\"source_sheet_id\":\"{sheet_id}\",\"kind\":\"welch_t\"}}}}` or `unpaired_t`/`paired_t`/`mann_whitney`/`wilcoxon`; for 3+ groups use `one_way_anova`/`welch_anova`/`kruskal_wallis`).\n\
           3. Read `inspect_project` (`{{\"sheet_id\":\"stats-1\",\"include_cells\":true}}`) or `result://stats-1` to verify assumption diagnostics before plotting comparison brackets via `graph.addComparisonBrackets`."
    );

    Ok(PromptGetResult {
        description: String::from("Statistical decision guide and execution steps for two-group comparisons."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

fn build_publication_figure_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let graph_id = read_opt_str_arg(args, "graph_sheet_id", "graph-1")?;
    let target_raw = read_opt_str_arg(args, "target_format", "pdf")?;
    let target_format = validate_enum_arg("target_format", &target_raw, TARGET_FORMAT_VALUES)?;

    let format_guidance = match target_format {
        "emf" => "vector EMF for Windows Office/PowerPoint placement",
        "jpg" => "compressed JPEG raster (`dpi: 300`, `jpeg_quality: 92` or higher)",
        "tiff" | "png" => "300-600 DPI high-resolution raster",
        _ => "lossless vector PDF/SVG for print",
    };

    let text = format!(
        "Prepare graph/layout '{graph_id}' for '{target_format}' publication export:\n\
         1. Run `graph.preflightCheck` on `{{\"sheet_id\":\"{graph_id}\"}}` to audit font sizes, clipping, overlapping labels, and legend legibility.\n\
         2. Inspect the rendered image via `render_preview` (`dpi: 144` or higher) and check `primitives_count` and `warnings`.\n\
         3. Export via the `export_file` tool (`format: \"{target_format}\"`, `sheet_id: \"{graph_id}\"`, `output_path: \"...\"`) using {format_guidance}."
    );

    Ok(PromptGetResult {
        description: String::from("Publication figure preflight and high-DPI/vector export checklist."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

fn build_anova_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let design_raw = read_opt_str_arg(args, "design", "one_way")?;
    let design = validate_enum_arg("design", &design_raw, ANOVA_DESIGN_VALUES)?;
    let default_sheet = if design == "two_way" { "grp-1" } else { "col-1" };
    let sheet_id = read_opt_str_arg(args, "sheet_id", default_sheet)?;
    let show_cld_raw = read_opt_str_arg(args, "show_cld", "false")?;
    let show_cld = validate_enum_arg("show_cld", &show_cld_raw, BOOL_STR_VALUES)?;

    let (stats_kind, method_notes) = match design {
        "welch" => {
            ("welch_anova", "Brown-Forsythe and Welch ANOVA (robust to unequal variances; pair with Games-Howell / Dunnett T3 post-hoc comparisons).")
        }
        "kruskal_wallis" => (
            "kruskal_wallis",
            "Kruskal-Wallis non-parametric rank test (pair with Dunn's multiple comparisons when distributions are skewed or ordinal).",
        ),
        "two_way" => (
            "two_way_anova",
            "Two-way factorial ANOVA on a Grouped table (inspect main effects, interaction F/P values, and simple-effects or cell-mean comparisons).",
        ),
        _ => (
            "ordinary_one_way_anova",
            "Ordinary one-way ANOVA (verify homoscedasticity and residual normality; pair with Tukey, Dunnett, or Holm-Sidak post-hoc comparisons).",
        ),
    };

    let annotation_step = if show_cld == "true" {
        "4. Annotate the linked graph with Compact Letter Display via `graph.setCompactLetterDisplay` (`{\"sheet_id\":\"graph-1\",\"enabled\":true,\"result_sheet_id\":\"anova-1\",\"pairwise_display_mode\":\"compact_letter_display_only\"}`) and visually verify with `render_preview`."
    } else {
        "4. Optionally add exact-P comparison brackets via `graph.addComparisonBrackets` (or Compact Letter Display via `graph.setCompactLetterDisplay`) and visually verify with `render_preview`."
    };

    let text = format!(
        "Run a reproducible ANOVA and multiple-comparisons workflow on sheet '{sheet_id}' (design={design}, show_cld={show_cld}):\n\
         - Method guidance: {method_notes}\n\
         1. Inspect '{sheet_id}' via `inspect_project` (`{{\"sheet_id\":\"{sheet_id}\",\"include_cells\":true,\"max_rows\":20}}`) or `sheet://{sheet_id}?max_rows=20` to verify group sample sizes, missing values, and excluded cells.\n\
         2. Execute `stats.run` via `run_command` with `{{\"command_id\":\"stats.run\",\"params\":{{\"sheet_id\":\"anova-1\",\"source_sheet_id\":\"{sheet_id}\",\"kind\":\"{stats_kind}\"}}}}`.\n\
         3. Inspect `inspect_project` (`{{\"sheet_id\":\"anova-1\",\"include_cells\":true}}`) or `result://anova-1` to review omnibus diagnostics, assumption checks, effect sizes, 95% confidence intervals, and exact multiplicity-adjusted P values / Q values (always report exact P values rather than relying solely on asterisk thresholds or binary P < 0.05 cutoffs).\n\
         {annotation_step}"
    );

    Ok(PromptGetResult {
        description: String::from("ANOVA and multiplicity-adjusted post-hoc comparison workflow with exact P-value reporting."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

fn build_survival_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let sheet_id = read_opt_str_arg(args, "sheet_id", "surv-1")?;
    let compare_raw = read_opt_str_arg(args, "compare_test", "log_rank")?;
    let compare_test = validate_enum_arg("compare_test", &compare_raw, SURVIVAL_COMPARE_VALUES)?;

    let (test_params, test_guidance) = if compare_test == "gehan_breslow_wilcoxon" {
        (
            "\"gehan_breslow_wilcoxon\":true,\"asymmetrical_greenwood_ci\":true",
            "Gehan-Breslow-Wilcoxon test (weights earlier time points more heavily when early survival differences are expected alongside the Mantel-Cox log-rank test).",
        )
    } else {
        (
            "\"gehan_breslow_wilcoxon\":false,\"asymmetrical_greenwood_ci\":true",
            "Mantel-Cox log-rank test (standard equal-weight comparison across all event times under proportional hazards).",
        )
    };

    let text = format!(
        "Run a reproducible Kaplan-Meier survival analysis on sheet '{sheet_id}' (compare_test={compare_test}):\n\
         - Test guidance: {test_guidance}\n\
         1. Inspect '{sheet_id}' via `inspect_project` (`{{\"sheet_id\":\"{sheet_id}\",\"include_cells\":true,\"max_rows\":25}}`) or `sheet://{sheet_id}?max_rows=25` to verify event (`1`) vs. right-censored (`0`) coding and group columns.\n\
         2. Execute `stats.run` via `run_command` with `{{\"command_id\":\"stats.run\",\"params\":{{\"sheet_id\":\"km-1\",\"source_sheet_id\":\"{sheet_id}\",\"kind\":\"kaplan_meier\",{test_params}}}}}`.\n\
         3. Inspect `inspect_project` (`{{\"sheet_id\":\"km-1\",\"include_cells\":true}}`) or `result://km-1` to check median survival times, hazard ratios with 95% confidence intervals, numbers at risk, censoring counts, and exact P values (report exact P values alongside effect sizes and CIs rather than only significance stars).\n\
         4. Configure the linked survival graph (`graph.setKind` / `graph.setAxes`) and visually verify step curves, censoring ticks, and confidence bands with `render_preview`."
    );

    Ok(PromptGetResult {
        description: String::from("Kaplan-Meier survival estimation, curve comparison, and exact P-value reporting workflow."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

fn build_microplate_dose_response_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let plate_path = read_opt_str_arg(args, "plate_path", "plate.csv")?;
    let response_raw = read_opt_str_arg(args, "response_type", "agonist")?;
    let response_type = validate_enum_arg("response_type", &response_raw, RESPONSE_TYPE_VALUES)?;
    let equation = if response_type == "antagonist" { "log_inhibitor_vs_response_4pl" } else { "log_agonist_vs_response_4pl" };

    let text = format!(
        "Run an end-to-end microplate-to-dose-response workflow from '{plate_path}' (response_type={response_type}):\n\
         1. Import the raw plate readings via `open_file` (`{{\"path\":\"{plate_path}\"}}`; for `.xlsx` workbooks, pass `list_sheets: true` first to identify the readings and layout tabs) and inspect dimensions with `inspect_project`.\n\
         2. Map the 96- or 384-well plate into an XY dose-response table via `table.importPlateMap` (`run_command` with `{{\"command_id\":\"table.importPlateMap\",\"params\":{{\"sheet_id\":\"xy-plate\",\"target_kind\":\"XY\",\"subtract_blank_mean\":true}}}}` plus your `source`/`values` and `template`/`label_grid`/`layout_sheet_id` + `x_grid` parameters).\n\
         3. Confirm X concentrations are log10-transformed (if linear, run `transform.run` with log10 transform on X).\n\
         4. Fit a 4PL model via `fit.run` (`{{\"sheet_id\":\"fit-plate\",\"source_sheet_id\":\"xy-plate\",\"equation_id\":\"{equation}\",\"method\":\"rout\",\"identify_unstable_parameters\":true}}`).\n\
         5. Inspect `inspect_project` (`{{\"sheet_id\":\"fit-plate\",\"include_cells\":true,\"tab_id\":\"nonlinear_parameters\"}}`) or `result://fit-plate?include_curves=false` for LogEC50/LogIC50, 95% profile CIs, HillSlope, R2, ROUT outlier masks, and exact diagnostic checklist items.\n\
         6. Overlay the fitted curves via `graph.setRegressionOverlay` (`\"all_series\":true` draws one curve per fitted data set) and verify the figure with `render_preview`."
    );

    Ok(PromptGetResult {
        description: String::from("Microplate readings import, blank subtraction, 4PL dose-response fit, and figure verification workflow."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

fn build_import_audit_prompt(args: &Map<String, Value>) -> Result<PromptGetResult, String> {
    let path = read_opt_str_arg(args, "path", "study.pzfx")?;

    let text = format!(
        "Import and audit the .pzfx or .prism file at '{path}':\n\
         1. Import the file via `open_file` (`{{\"path\":\"{path}\"}}`) and review every entry in the returned `warnings` array for unsupported constructs, excluded cells, or metadata notes.\n\
         2. Inspect the imported project inventory with `inspect_project` (`{{\"detail\":\"standard\"}}`) to verify all data sheets, info sheets, analyses, graphs, and layouts.\n\
         3. Recompute all derived analyses via `run_command` with `project.recalculate` (`{{\"command_id\":\"project.recalculate\",\"params\":{{}}}}`), then inspect each analysis sheet via `inspect_project` (`include_cells: true`) or `result://<id>` to check status, exact P values, parameter CIs, and diagnostic checklists.\n\
         4. Run `result.generateReport` (`include_audit: true`) on key result sheets for a single-call Markdown summary with settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices, and run `graph.preflightCheck` + `render_preview` on every graph sheet to confirm visual fidelity.\n\
         5. Save the verified project as a native `.curvebook` archive via `save_file` (`{{\"path\":\"...curvebook\",\"format\":\"curvebook\"}}`)."
    );

    Ok(PromptGetResult {
        description: String::from("Import, warning audit, recalculation, figure preflight, and native archival workflow for .pzfx and .prism files."),
        messages: vec![PromptMessage { role: String::from("user"), content: PromptTextContent { kind: String::from("text"), text } }],
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Map;

    use super::{MULTILINGUAL_RESPONSE_GUIDANCE, find_prompt, get_prompt, list_prompts};

    #[test]
    fn find_prompt_matches_list_prompts_exact_inventory() {
        for prompt in list_prompts() {
            let spec = find_prompt(&prompt.name).unwrap_or_else(|| panic!("missing PromptSpec entry for {}", prompt.name));
            let expected: Vec<&str> = prompt.arguments.iter().map(|a| a.name.as_str()).collect();
            let declared: Vec<&str> = spec.arguments.iter().map(|a| a.name).collect();
            assert_eq!(declared, expected, "argument mismatch for prompt {}", prompt.name);
            assert!(!expected.contains(&"language"), "prompt {} must not add a language argument to its schema", prompt.name);
            let rendered = get_prompt(&prompt.name, &Map::new()).expect("default prompt args should render");
            let text = rendered.messages.last().map(|m| m.content.text.as_str()).unwrap_or("");
            assert!(text.contains(MULTILINGUAL_RESPONSE_GUIDANCE.trim()), "prompt {} must include multilingual response guidance", prompt.name);
        }
        assert!(find_prompt("nonexistent_prompt").is_none());
        for token in ["`ui.locale.set`", "`csv_options`", "`delimiter`", "`decimal_separator`", "non-English"] {
            assert!(crate::SERVER_INSTRUCTIONS.contains(token), "SERVER_INSTRUCTIONS missing {token}");
        }
    }
}
