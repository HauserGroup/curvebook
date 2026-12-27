//! Stage 4 `Create` execution for [`PowerWizardState`], emitting a linked Power Curve XY
//! `DataSheet`, `InfoSheet`, `ResultSheet`, and `GraphSheet` through `curvebook-engine`.

use curvebook_doc::SheetId;
#[cfg(any(test, feature = "test-support"))]
use curvebook_engine::Session;
use curvebook_engine::{EngineError, ErrorCode};
use curvebook_stats::power::{PowerAnalysisResult, PowerSolveTarget};
use serde_json::{Value, json};

use super::{PowerWizardCreatedSheets, PowerWizardState};

impl PowerWizardState {
    /// Build the Power Curve DataSheet, ResultSheet, InfoSheet, and GraphSheet using a caller-provided
    /// command executor so batched UI transactions can record each engine step.
    pub fn execute_create_with(
        &mut self,
        exec: &mut dyn FnMut(&str, Value) -> Result<curvebook_engine::CommandOutcome, EngineError>,
    ) -> Result<PowerWizardCreatedSheets, EngineError> {
        self.recalculate().map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))?;
        let res = self.result.clone().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "power calculation produced no result"))?;

        let mut undoable_steps = 0_usize;
        let run_result = self.execute_create_steps(&res, &mut |cmd_id, params| {
            let outcome = exec(cmd_id, params)?;
            if outcome.mutated {
                undoable_steps = undoable_steps.saturating_add(1);
            }
            Ok(outcome)
        });
        match run_result {
            Ok(created) => {
                self.created_sheets = Some(created.clone());
                Ok(created)
            }
            Err(err) => {
                for _ in 0..undoable_steps {
                    let _ = exec("edit.undo", json!({}));
                }
                self.created_sheets = None;
                Err(err)
            }
        }
    }

    fn execute_create_steps(
        &self,
        res: &PowerAnalysisResult,
        exec: &mut dyn FnMut(&str, Value) -> Result<curvebook_engine::CommandOutcome, EngineError>,
    ) -> Result<PowerWizardCreatedSheets, EngineError> {
        let curve_rows = build_power_curve_table_rows(res);
        let create_data_outcome = exec(
            "sheet.createData",
            json!({
                "title": format!("{} — Power Curve Data", res.family.label()),
                "kind": "xy",
                "x_title": "Sample Size (N)",
                "cols": 2,
                "rows": curve_rows.len().max(2),
                "auto_info": true,
                "auto_graph": true,
            }),
        )?;

        let data_id_str = extract_str_field(&create_data_outcome.payload, "sheet_id", "data sheet")?;
        let info_id_str = create_data_outcome.payload.get("info_sheet_id").and_then(Value::as_str).map(ToOwned::to_owned);
        let graph_id_str = create_data_outcome.payload.get("graph_sheet_id").and_then(Value::as_str).map(ToOwned::to_owned);

        let x_values: Vec<f64> = res.power_curve.iter().map(|pt| pt.n).collect();
        let y_rows: Vec<Vec<f64>> = res.power_curve.iter().map(|pt| vec![pt.power, pt.total_n]).collect();

        exec(
            "table.setTitles",
            json!({
                "sheet_id": &data_id_str,
                "x_title": "Sample Size (N)",
                "titles": ["Statistical Power (1 - beta)", "Total N"],
            }),
        )?;
        exec("table.setXCells", json!({ "sheet_id": &data_id_str, "values": x_values }))?;
        exec("table.setCells", json!({ "sheet_id": &data_id_str, "rows": y_rows }))?;

        let planned_events = self.to_doc_spec(None).target_events;
        if let Some(ref info_id) = info_id_str {
            populate_power_info_sheet(exec, info_id, res, planned_events)?;
        }
        if let Some(ref graph_id) = graph_id_str {
            configure_power_graph_sheet(exec, graph_id, res)?;
        }

        let info_sid =
            info_id_str.as_deref().map(SheetId::try_new).transpose().map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string()))?;
        let power_doc_spec = self.to_doc_spec(info_sid.clone());
        let res_outcome = exec(
            "analysis.run",
            json!({
                "source_sheet_id": &data_id_str,
                "title": format!("Power & Sample Size — {}", res.family.label()),
                "kind": {
                    "PowerAnalysis": power_doc_spec
                }
            }),
        )?;
        let result_id_str = extract_str_field(&res_outcome.payload, "sheet_id", "result sheet")?;
        let _ = exec("sheet.select", json!({ "sheet_id": &result_id_str }));

        Ok(PowerWizardCreatedSheets {
            data_sheet_id: SheetId::try_new(&data_id_str).map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string()))?,
            info_sheet_id: info_sid,
            graph_sheet_id: graph_id_str
                .map(|s| SheetId::try_new(&s))
                .transpose()
                .map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string()))?,
            result_sheet_id: SheetId::try_new(&result_id_str).map_err(|e| EngineError::with_code(ErrorCode::InternalError, e.to_string()))?,
        })
    }

    /// Build the Power Curve DataSheet, ResultSheet, InfoSheet, and GraphSheet into `session`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn execute_create(&mut self, session: &mut Session) -> Result<PowerWizardCreatedSheets, EngineError> {
        let res = session.execute_atomic_group(|s| self.execute_create_with(&mut |command_id, params| s.execute_as_ui(command_id, params)));
        if res.is_err() {
            self.created_sheets = None;
        }
        res
    }
}

fn populate_power_info_sheet(
    exec: &mut dyn FnMut(&str, Value) -> Result<curvebook_engine::CommandOutcome, EngineError>,
    info_id: &str,
    res: &PowerAnalysisResult,
    planned_events: Option<f64>,
) -> Result<(), EngineError> {
    let power_label = res.planned_power_label();
    // Recalculation reads this constant back, and a plan fixes either its events or its subjects.
    let planned_size = planned_events.map_or(("N per group", res.n_per_group as f64), |events| ("Target Events", events));
    let entries = [
        ("Test Family", json!(res.family.label()), "text"),
        ("Solve Target", json!(solve_target_label(res.solve_target)), "text"),
        ("Alpha", json!(res.alpha), "number"),
        ("Effect Size", json!(res.effect_size), "number"),
        (planned_size.0, json!(planned_size.1), "number"),
        ("Total N", json!(res.total_n as f64), "number"),
        (power_label.as_str(), json!(res.achieved_power), "number"),
        ("Critical Value", json!(res.critical_value), "number"),
    ];
    for (name, value, kind) in entries {
        exec("info.setConstant", json!({ "sheet_id": info_id, "name": name, "value": value, "kind": kind }))?;
    }
    if let Some(n2) = res.n_group2.filter(|_| planned_events.is_none()) {
        exec("info.setConstant", json!({ "sheet_id": info_id, "name": "N group 2", "value": n2 as f64, "kind": "number" }))?;
    }
    let sensitivity_summary: Vec<String> = res
        .sensitivity_table
        .iter()
        .map(|cell| format!("alpha={:.3}, power={:.2} -> n={}, N={}", cell.alpha, cell.target_power, cell.sample_size, cell.total_n))
        .collect();
    let note = format!("{}\n\nSensitivity Table:\n{}", res.notes.join("\n"), sensitivity_summary.join("\n"));
    exec("info.setNote", json!({ "sheet_id": info_id, "text": note }))?;
    Ok(())
}

fn configure_power_graph_sheet(
    exec: &mut dyn FnMut(&str, Value) -> Result<curvebook_engine::CommandOutcome, EngineError>,
    graph_id: &str,
    res: &PowerAnalysisResult,
) -> Result<(), EngineError> {
    exec("graph.setKind", json!({ "sheet_id": graph_id, "kind": "xy", "reset_series_style": false, "option_id": "xy_points_connecting" }))?;
    exec(
        "graph.setSpec",
        json!({
            "sheet_id": graph_id,
            "title": format!("Power Curve — {}", res.family.label()),
            "initialized": true
        }),
    )?;
    exec(
        "graph.setAxes",
        json!({
            "sheet_id": graph_id,
            "x_axis": { "title": "Sample Size (N)" },
            "y_axis": { "title": "Statistical Power (1 - beta)", "min": 0.0, "max": 1.0 }
        }),
    )?;
    if let Some(tp) = res.target_power {
        exec(
            "graph.setAdditionalTicks",
            json!({
                "sheet_id": graph_id,
                "axis": "y",
                "ticks": [{ "value": tp, "label": format!("Target {:.0}%", tp * 100.0), "draw_gridline": true }]
            }),
        )?;
    }
    Ok(())
}

fn build_power_curve_table_rows(res: &PowerAnalysisResult) -> Vec<[f64; 2]> {
    res.power_curve.iter().map(|pt| [pt.power, pt.total_n]).collect()
}

fn extract_str_field(val: &Value, field: &str, label: &str) -> Result<String, EngineError> {
    val.get(field)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("missing `{field}` in {label} response")))
}

const fn solve_target_label(target: PowerSolveTarget) -> &'static str {
    match target {
        PowerSolveTarget::SampleSize => "Sample Size",
        PowerSolveTarget::Power => "Power",
        PowerSolveTarget::DetectableEffect => "Detectable Effect",
    }
}
