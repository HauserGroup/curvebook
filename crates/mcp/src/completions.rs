//! MCP `completions/complete` handler for prompt arguments and resource URI template variables.

use serde_json::{Value, json};

use crate::protocol::{ERR_INTERNAL_ERROR, ERR_INVALID_PARAMS};
use crate::tools::McpServerState;

/// Maximum number of completion values returned in a single MCP `completions/complete` response.
pub const MAX_COMPLETION_VALUES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SheetIdScope {
    All,
    Results,
    GraphsAndLayouts,
}

/// Handle an MCP `completions/complete` request for `ref/prompt` and `ref/resource` targets.
///
/// Validates required `ref`, `argument.name`, and `argument.value` fields, filters candidates by
/// case-insensitive prefix match against `argument.value`, and caps the returned `values` list at
/// [`MAX_COMPLETION_VALUES`] (`100`) while reporting accurate `total` and `hasMore` metadata.
pub fn handle_complete(params: &Value, state: &mut McpServerState) -> Result<Value, (i64, String)> {
    let Some(obj) = params.as_object() else {
        return Err((ERR_INVALID_PARAMS, String::from("completions/complete params must be an object")));
    };

    let Some(ref_obj) = obj.get("ref").and_then(Value::as_object) else {
        return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires a `ref` object")));
    };
    let Some(ref_type) = ref_obj.get("type").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires non-empty string `ref.type`")));
    };

    let Some(arg_obj) = obj.get("argument").and_then(Value::as_object) else {
        return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires an `argument` object")));
    };
    let Some(arg_name) = arg_obj.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires non-empty string `argument.name`")));
    };
    let Some(arg_value) = arg_obj.get("value").and_then(Value::as_str) else {
        return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires string `argument.value`")));
    };

    let candidates: Vec<String> = match ref_type {
        "ref/prompt" => {
            let Some(prompt_name) = ref_obj.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires non-empty string `ref.name` for `ref/prompt`")));
            };
            let Some(declared_args) = crate::prompts::prompt_argument_names(prompt_name) else {
                return Err((ERR_INVALID_PARAMS, format!("unknown prompt '{prompt_name}'")));
            };
            if !declared_args.contains(&arg_name) { Vec::new() } else { complete_prompt_argument(arg_name, state)? }
        }
        "ref/resource" => {
            let Some(uri) = ref_obj.get("uri").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                return Err((ERR_INVALID_PARAMS, String::from("completions/complete requires non-empty string `ref.uri` for `ref/resource`")));
            };
            complete_resource_argument(uri, arg_name, state)?
        }
        other => {
            return Err((ERR_INVALID_PARAMS, format!("unsupported completion `ref.type` '{other}'; expected `ref/prompt` or `ref/resource`")));
        }
    };

    let prefix = arg_value.to_ascii_lowercase();
    let matched: Vec<String> = candidates.into_iter().filter(|cand| cand.to_ascii_lowercase().starts_with(&prefix)).collect();
    let total = matched.len();
    let has_more = total > MAX_COMPLETION_VALUES;
    let values: Vec<String> = matched.into_iter().take(MAX_COMPLETION_VALUES).collect();

    Ok(json!({
        "completion": {
            "values": values,
            "total": total,
            "hasMore": has_more,
        }
    }))
}

fn static_candidates(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| (*s).to_owned()).collect()
}

fn complete_prompt_argument(arg_name: &str, state: &mut McpServerState) -> Result<Vec<String>, (i64, String)> {
    match arg_name {
        "sheet_id" => collect_sheet_ids(state, SheetIdScope::All),
        "graph_sheet_id" => collect_sheet_ids(state, SheetIdScope::GraphsAndLayouts),
        "response_type" => Ok(static_candidates(&["agonist", "antagonist"])),
        "paired" => Ok(static_candidates(&["true", "false"])),
        "parametric" => Ok(static_candidates(&["true", "false", "unknown"])),
        "target_format" => Ok(static_candidates(&["pdf", "svg", "tiff", "png", "jpg", "emf"])),
        "design" => Ok(static_candidates(&["one_way", "welch", "kruskal_wallis", "two_way"])),
        "show_cld" => Ok(static_candidates(&["true", "false"])),
        "compare_test" => Ok(static_candidates(&["log_rank", "gehan_breslow_wilcoxon"])),
        _ => Ok(Vec::new()),
    }
}

fn complete_resource_argument(uri: &str, arg_name: &str, state: &mut McpServerState) -> Result<Vec<String>, (i64, String)> {
    if arg_name != "id" {
        return Ok(Vec::new());
    }
    match uri {
        "sheet://{id}" => collect_sheet_ids(state, SheetIdScope::All),
        "result://{id}" => collect_sheet_ids(state, SheetIdScope::Results),
        "graph://{id}" => collect_sheet_ids(state, SheetIdScope::GraphsAndLayouts),
        _ => Ok(Vec::new()),
    }
}

fn collect_sheet_ids(state: &mut McpServerState, scope: SheetIdScope) -> Result<Vec<String>, (i64, String)> {
    if state.control_port().is_some() {
        return collect_live_sheet_ids(state, scope);
    }

    let doc = state.session().document();
    let mut out = Vec::new();
    match scope {
        SheetIdScope::All => {
            out.extend(doc.data_sheets.iter().map(|ds| ds.id.as_str().to_owned()));
            out.extend(doc.info_sheets.iter().map(|info| info.id.as_str().to_owned()));
            out.extend(doc.result_sheets.iter().map(|rs| rs.id.as_str().to_owned()));
            out.extend(doc.graph_sheets.iter().map(|gs| gs.id.as_str().to_owned()));
            out.extend(doc.layout_sheets.iter().map(|ls| ls.id.as_str().to_owned()));
        }
        SheetIdScope::Results => {
            out.extend(doc.result_sheets.iter().map(|rs| rs.id.as_str().to_owned()));
        }
        SheetIdScope::GraphsAndLayouts => {
            out.extend(doc.graph_sheets.iter().map(|gs| gs.id.as_str().to_owned()));
            out.extend(doc.layout_sheets.iter().map(|ls| ls.id.as_str().to_owned()));
        }
    }
    Ok(out)
}

fn collect_live_sheet_ids(state: &mut McpServerState, scope: SheetIdScope) -> Result<Vec<String>, (i64, String)> {
    fn extract_ids(snap: &Value, key: &str, out: &mut Vec<String>) {
        if let Some(arr) = snap.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(id) = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    out.push(id.to_owned());
                }
            }
        }
    }

    let snap = state.send_live_control("doc.inspect", json!({})).map_err(|err| (ERR_INTERNAL_ERROR, err.message))?;
    let mut out = Vec::new();
    match scope {
        SheetIdScope::All => {
            extract_ids(&snap, "data_sheets", &mut out);
            extract_ids(&snap, "info_sheets", &mut out);
            extract_ids(&snap, "result_sheets", &mut out);
            extract_ids(&snap, "graph_sheets", &mut out);
            extract_ids(&snap, "layout_sheets", &mut out);
        }
        SheetIdScope::Results => {
            extract_ids(&snap, "result_sheets", &mut out);
        }
        SheetIdScope::GraphsAndLayouts => {
            extract_ids(&snap, "graph_sheets", &mut out);
            extract_ids(&snap, "layout_sheets", &mut out);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DataSheet, DescriptiveSpec, GraphSheet, LayoutSheet, LayoutSpec, ProjectDocument, ResultSheet, SubcolumnMode,
        TableArchetype, XyTable,
    };
    use curvebook_engine::Session;
    use serde_json::json;

    use super::{MAX_COMPLETION_VALUES, handle_complete};
    use crate::protocol::ERR_INVALID_PARAMS;
    use crate::tools::McpServerState;

    fn sample_state() -> McpServerState {
        let mut doc = ProjectDocument::new("Completion Test").expect("project");
        let xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy");
        let ds = DataSheet::new("xy-dose", "Dose Data", TableArchetype::Xy(xy)).expect("ds");
        let gs = GraphSheet::new_uninitialized_for_data("graph-dose", &ds).expect("gs");
        doc.add_data_sheet(ds).expect("add ds");

        let spec = AnalysisSpec::new("fit-dose", "xy-dose", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
        let rs = ResultSheet::new(spec).expect("rs");
        doc.add_result_sheet(rs).expect("add rs");

        doc.add_graph_sheet(gs).expect("add gs");

        let ls = LayoutSheet::new("layout-fig1", "Figure 1", LayoutSpec::default()).expect("ls");
        doc.add_layout_sheet(ls).expect("add ls");

        McpServerState::from_session(Session::from_document(doc))
    }

    #[test]
    fn prompt_enum_completions_filter_case_insensitively() {
        let mut state = sample_state();
        let res = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "dose_response_curve_fit" },
                "argument": { "name": "response_type", "value": "AG" }
            }),
            &mut state,
        )
        .expect("complete response_type");
        assert_eq!(res["completion"]["values"], json!(["agonist"]));
        assert_eq!(res["completion"]["total"], json!(1));
        assert_eq!(res["completion"]["hasMore"], json!(false));

        let formats = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "publication_figure_checklist" },
                "argument": { "name": "target_format", "value": "p" }
            }),
            &mut state,
        )
        .expect("complete target_format");
        assert_eq!(formats["completion"]["values"], json!(["pdf", "png"]));

        let designs = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "anova_multiple_comparisons" },
                "argument": { "name": "design", "value": "" }
            }),
            &mut state,
        )
        .expect("complete design");
        assert_eq!(designs["completion"]["values"], json!(["one_way", "welch", "kruskal_wallis", "two_way"]));

        let compare = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "survival_kaplan_meier" },
                "argument": { "name": "compare_test", "value": "log" }
            }),
            &mut state,
        )
        .expect("complete compare_test");
        assert_eq!(compare["completion"]["values"], json!(["log_rank"]));

        let cld = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "anova_multiple_comparisons" },
                "argument": { "name": "show_cld", "value": "t" }
            }),
            &mut state,
        )
        .expect("complete show_cld");
        assert_eq!(cld["completion"]["values"], json!(["true"]));

        let paired = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "choose_two_group_test" },
                "argument": { "name": "paired", "value": "" }
            }),
            &mut state,
        )
        .expect("complete paired");
        assert_eq!(paired["completion"]["values"], json!(["true", "false"]));

        let parametric = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "choose_two_group_test" },
                "argument": { "name": "parametric", "value": "u" }
            }),
            &mut state,
        )
        .expect("complete parametric");
        assert_eq!(parametric["completion"]["values"], json!(["unknown"]));
    }

    #[test]
    fn prompt_sheet_and_graph_sheet_completions_reflect_active_document() {
        let mut state = sample_state();
        let all_sheets = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "dose_response_curve_fit" },
                "argument": { "name": "sheet_id", "value": "" }
            }),
            &mut state,
        )
        .expect("complete sheet_id");
        assert_eq!(all_sheets["completion"]["values"], json!(["xy-dose", "fit-dose", "graph-dose", "layout-fig1"]));

        let graphs = handle_complete(
            &json!({
                "ref": { "type": "ref/prompt", "name": "publication_figure_checklist" },
                "argument": { "name": "graph_sheet_id", "value": "" }
            }),
            &mut state,
        )
        .expect("complete graph_sheet_id");
        assert_eq!(graphs["completion"]["values"], json!(["graph-dose", "layout-fig1"]));
    }

    #[test]
    fn resource_completions_filter_by_scheme_and_prefix() {
        let mut state = sample_state();

        let sheet_res = handle_complete(
            &json!({
                "ref": { "type": "ref/resource", "uri": "sheet://{id}" },
                "argument": { "name": "id", "value": "XY-" }
            }),
            &mut state,
        )
        .expect("complete sheet://{id}");
        assert_eq!(sheet_res["completion"]["values"], json!(["xy-dose"]));

        let result_res = handle_complete(
            &json!({
                "ref": { "type": "ref/resource", "uri": "result://{id}" },
                "argument": { "name": "id", "value": "" }
            }),
            &mut state,
        )
        .expect("complete result://{id}");
        assert_eq!(result_res["completion"]["values"], json!(["fit-dose"]));

        let graph_res = handle_complete(
            &json!({
                "ref": { "type": "ref/resource", "uri": "graph://{id}" },
                "argument": { "name": "id", "value": "layout" }
            }),
            &mut state,
        )
        .expect("complete graph://{id}");
        assert_eq!(graph_res["completion"]["values"], json!(["layout-fig1"]));
    }

    #[test]
    fn completions_cap_at_100_and_report_total_and_has_more() {
        let mut doc = ProjectDocument::new("Many Sheets").expect("project");
        for idx in 0..105 {
            let xy = XyTable::new(SubcolumnMode::Single, 1, 1).expect("xy");
            let ds = DataSheet::new(format!("ds-{idx:03}"), format!("Data {idx}"), TableArchetype::Xy(xy)).expect("ds");
            doc.add_data_sheet(ds).expect("add ds");
        }
        let mut state = McpServerState::from_session(Session::from_document(doc));
        let res = handle_complete(
            &json!({
                "ref": { "type": "ref/resource", "uri": "sheet://{id}" },
                "argument": { "name": "id", "value": "ds-" }
            }),
            &mut state,
        )
        .expect("capped completion");
        let values = res["completion"]["values"].as_array().expect("values array");
        assert_eq!(values.len(), MAX_COMPLETION_VALUES);
        assert_eq!(res["completion"]["total"], json!(105));
        assert_eq!(res["completion"]["hasMore"], json!(true));
    }

    #[test]
    fn completions_reject_invalid_params() {
        let mut state = sample_state();
        for bad in [
            json!("not-an-object"),
            json!({ "argument": { "name": "id", "value": "" } }),
            json!({ "ref": { "type": "ref/unknown", "name": "x" }, "argument": { "name": "id", "value": "" } }),
            json!({ "ref": { "type": "ref/prompt" }, "argument": { "name": "sheet_id", "value": "" } }),
            json!({ "ref": { "type": "ref/prompt", "name": "nonexistent_prompt" }, "argument": { "name": "sheet_id", "value": "" } }),
            json!({ "ref": { "type": "ref/resource" }, "argument": { "name": "id", "value": "" } }),
            json!({ "ref": { "type": "ref/prompt", "name": "dose_response_curve_fit" }, "argument": { "name": "", "value": "" } }),
            json!({ "ref": { "type": "ref/prompt", "name": "dose_response_curve_fit" }, "argument": { "name": "sheet_id", "value": 42 } }),
        ] {
            let err = handle_complete(&bad, &mut state).expect_err("must reject invalid params");
            assert_eq!(err.0, ERR_INVALID_PARAMS, "expected ERR_INVALID_PARAMS for {bad}");
        }
    }

    #[test]
    fn prompt_completions_return_empty_for_arguments_not_declared_on_target_prompt() {
        let mut state = sample_state();
        for (prompt, arg) in [
            ("dose_response_curve_fit", "compare_test"),
            ("dose_response_curve_fit", "target_format"),
            ("import_and_audit_legacy_file", "sheet_id"),
            ("survival_kaplan_meier", "design"),
            ("publication_figure_checklist", "sheet_id"),
        ] {
            let res = handle_complete(
                &json!({
                    "ref": { "type": "ref/prompt", "name": prompt },
                    "argument": { "name": arg, "value": "" }
                }),
                &mut state,
            )
            .expect("undeclared prompt argument should succeed with empty completions");
            assert_eq!(res["completion"]["values"], json!([]), "prompt={prompt} arg={arg}");
            assert_eq!(res["completion"]["total"], json!(0), "prompt={prompt} arg={arg}");
            assert_eq!(res["completion"]["hasMore"], json!(false), "prompt={prompt} arg={arg}");
        }
    }
}
