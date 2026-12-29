#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Error-bar propagation (`CB-2109` & siblings), chart/SVG error-bar integrity, and empty/singleton/
//! all-excluded/zero-margin/rank-deficient guards.

use curvebook_transform::{MathTransformOp, TransformContext, execute_math_op};

use super::{
    AuditOpts, ExpectedFinding, MvCol, Report, ViolationKind, audit_result_sheet, create_column_nums, create_column_sheet, create_contingency_sheet,
    create_mv_sheet, create_xy_single, create_xy_subcols, new_session, run_allow_failed,
};
use crate::prelude::*;

type ModeRowBuilder = (&'static str, fn(f64, f64) -> Vec<Option<f64>>);

// ---------------------------------------------------------------------------
// 1. Math Transform Error Propagation (CB-2109 & siblings)
// ---------------------------------------------------------------------------

fn read_derived_xy_row0(sheet: &ResultSheet) -> Option<(SubcolumnMode, Vec<Option<f64>>)> {
    let ad = sheet.analyzable_data.as_ref()?;
    let TableArchetype::Xy(xy) = &ad.archetype else {
        return None;
    };
    let row = xy.data_sets.first()?.cells.first()?;
    let vals = row.iter().map(Cell::active_number).collect();
    Some((xy.y_subcolumn_mode, vals))
}

fn check_spread_bounds_valid(mode: SubcolumnMode, vals: &[Option<f64>], case: &str, report: &mut Report) {
    for &v in vals.iter().flatten() {
        if !v.is_finite() {
            report.push(ViolationKind::ImpossibleTransformErrorBar, case, format!("non-finite derived cell {v}"));
            return;
        }
    }
    match mode {
        SubcolumnMode::MeanLowHigh => {
            if let (Some(lo), Some(hi)) = (vals.get(1).copied().flatten(), vals.get(2).copied().flatten())
                && (lo < 0.0 || hi < 0.0)
            {
                report.push(ViolationKind::ImpossibleTransformErrorBar, case, format!("negative MeanLowHigh offsets: lo={lo}, hi={hi}"));
            }
        }
        SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            // Subcolumn order in CurveBook (`crates/doc/src/cell.rs`): [center, lower, upper].
            if let (Some(mean), Some(lo), Some(hi)) =
                (vals.first().copied().flatten(), vals.get(1).copied().flatten(), vals.get(2).copied().flatten())
                && (lo > mean + 1e-12 * mean.abs().max(1.0) || hi < mean - 1e-12 * mean.abs().max(1.0))
            {
                report.push(ViolationKind::ImpossibleTransformErrorBar, case, format!("estimate {mean} lies outside derived interval [{lo}, {hi}]"));
            }
        }
        SubcolumnMode::MeanSd | SubcolumnMode::MeanSem | SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN => {
            if let Some(spread) = vals.get(1).copied().flatten()
                && spread < 0.0
            {
                report.push(ViolationKind::ImpossibleTransformErrorBar, case, format!("negative spread {spread}"));
            }
        }
        _ => {}
    }
}

fn derived_spread_is_present_and_finite(mode: SubcolumnMode, vals: &[Option<f64>]) -> bool {
    match mode {
        SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            vals.get(1).copied().flatten().is_some() || vals.get(2).copied().flatten().is_some()
        }
        _ => vals.get(1).copied().flatten().is_some(),
    }
}

fn derived_spread_magnitude(mode: SubcolumnMode, vals: &[Option<f64>]) -> Option<f64> {
    match mode {
        SubcolumnMode::MeanLowHigh => match (vals.get(1).copied().flatten(), vals.get(2).copied().flatten()) {
            (Some(lo), Some(hi)) => Some(lo.max(hi)),
            (Some(lo), None) => Some(lo),
            (None, Some(hi)) => Some(hi),
            (None, None) => None,
        },
        SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            let lo = vals.get(1).copied().flatten()?;
            let hi = vals.get(2).copied().flatten()?;
            Some((hi - lo).abs())
        }
        _ => vals.get(1).copied().flatten(),
    }
}

#[test]
fn transform_math_error_propagation_turning_points_poles_and_domains() {
    let mut report = Report::default();

    let mode_builders: &[ModeRowBuilder] = &[
        ("mean_low_high", |m, s| vec![Some(m), Some(s), Some(s * 2.0)]),
        ("mean_sd_n", |m, s| vec![Some(m), Some(s), Some(5.0)]),
        ("mean_sem_n", |m, s| vec![Some(m), Some(s), Some(5.0)]),
        ("mean_cv_n", |m, s| vec![Some(m), Some(if m.abs() > 1e-30 { (s / m.abs()) * 100.0 } else { 50.0 }), Some(5.0)]),
        ("mean_sd", |m, s| vec![Some(m), Some(s)]),
        ("mean_sem", |m, s| vec![Some(m), Some(s)]),
        // CurveBook UpperLowerLimits subcolumn order: [center, lower, upper].
        ("upper_lower_limits", |m, s| vec![Some(m), Some(m - s), Some(m + s * 2.0)]),
    ];

    for &(mode_str, mk_row) in mode_builders {
        for &ep_mode in &["first_order_delta_method", "replicate_endpoints"] {
            audit_math_turning_points(mode_str, mk_row, ep_mode, &mut report);
            audit_math_pole_and_domains(mode_str, mk_row, ep_mode, &mut report);
        }
    }

    audit_user_expr_pole(&mut report);
    const F22_PIN: &str = "crates/transform/tests/transform_suite/d1_normalization.rs:390-396, 539-575";
    const EXPECTED: &[ExpectedFinding] = &[
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/mean_low_high/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/mean_low_high/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/mean_low_high/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/mean_low_high/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/mean_sd_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/mean_sd_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/mean_sd_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/mean_sd_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/mean_sem_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/mean_sem_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/mean_sem_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/mean_sem_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/mean_cv_n/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/mean_sd/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/mean_sd/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/mean_sd/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/mean_sd/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/mean_sem/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/mean_sem/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/mean_sem/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/mean_sem/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/upper_lower_limits/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/upper_lower_limits/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/upper_lower_limits/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/upper_lower_limits/first_order_delta_method",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log10_domain_cross/upper_lower_limits/replicate_endpoints",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/ln_domain_cross/upper_lower_limits/replicate_endpoints",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/log2_domain_cross/upper_lower_limits/replicate_endpoints",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
        ExpectedFinding {
            id: "F22-GUM",
            kind: ViolationKind::ImpossibleTransformErrorBar,
            case: "math_errbar/sqrt_domain_cross/upper_lower_limits/replicate_endpoints",
            expected_count: 1,
            pinned_by: F22_PIN,
        },
    ];
    report.finish_with_expected("transform_math_error_propagation_turning_points_poles_and_domains", EXPECTED);
}

fn audit_math_turning_points(mode_str: &str, mk_row: fn(f64, f64) -> Vec<Option<f64>>, ep_mode: &str, report: &mut Report) {
    if mode_str == "mean_cv_n" {
        return; // %CV is undefined at/near mean = 0.
    }
    for &(tp_lbl, mean) in &[("exact_0", 0.0), ("near_0_1e-16", 1e-16)] {
        let row = mk_row(mean, 1.0);
        let mut s = new_session();
        create_xy_subcols(&mut s, "xy", mode_str, None, &[1.0], &[&[&row]]);
        let case = format!("math_errbar/square_{tp_lbl}/{mode_str}/{ep_mode}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "transform.run",
            json!({ "source_sheet_id": "xy", "sheet_id": "r", "kind": "math", "y_transform": "square", "error_propagation": ep_mode }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if sheet.is_computed_up_to_date()
                && let Some((out_mode, vals)) = read_derived_xy_row0(&sheet)
            {
                check_spread_bounds_valid(out_mode, &vals, &case, report);
                if let Some(mag) = derived_spread_magnitude(out_mode, &vals)
                    && mag < 1e-12
                {
                    report.push(
                        ViolationKind::ImpossibleTransformErrorBar,
                        &case,
                        format!("turning point produced collapsed error bar magnitude={mag:.3e} for non-zero spread=1.0 (vals={vals:?})"),
                    );
                }
            }
        }
    }
}

fn audit_math_pole_and_domains(mode_str: &str, mk_row: fn(f64, f64) -> Vec<Option<f64>>, ep_mode: &str, report: &mut Report) {
    let row_pole = mk_row(1.0, 2.0);
    let mut s = new_session();
    create_xy_subcols(&mut s, "xy-p", mode_str, None, &[1.0], &[&[&row_pole]]);
    let case_p = format!("math_errbar/reciprocal_pole/{mode_str}/{ep_mode}");
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-p", "sheet_id": "rp", "kind": "math", "y_transform": "reciprocal", "error_propagation": ep_mode }),
        &case_p,
        report,
    ) {
        audit_result_sheet(&sheet, &case_p, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date()
            && let Some((out_mode, vals)) = read_derived_xy_row0(&sheet)
        {
            check_spread_bounds_valid(out_mode, &vals, &case_p, report);
            if derived_spread_is_present_and_finite(out_mode, &vals) {
                report.push(
                    ViolationKind::ImpossibleTransformErrorBar,
                    &case_p,
                    format!("finite error bar emitted across 1/0 pole (out_mode={out_mode:?}, vals={vals:?})"),
                );
            }
        }
    }

    let row_dom = mk_row(1.0, 1.5);
    create_xy_subcols(&mut s, "xy-d", mode_str, None, &[1.0], &[&[&row_dom]]);
    for &tr in &["log10", "ln", "log2", "sqrt"] {
        let case = format!("math_errbar/{tr}_domain_cross/{mode_str}/{ep_mode}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "transform.run",
            json!({ "source_sheet_id": "xy-d", "sheet_id": "rd", "kind": "math", "y_transform": tr, "error_propagation": ep_mode }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if sheet.is_computed_up_to_date()
                && let Some((out_mode, vals)) = read_derived_xy_row0(&sheet)
            {
                check_spread_bounds_valid(out_mode, &vals, &case, report);
                if derived_spread_is_present_and_finite(out_mode, &vals) {
                    report.push(
                        ViolationKind::ImpossibleTransformErrorBar,
                        &case,
                        format!("finite error bar emitted across `{tr}` domain boundary mean-spread=-0.5 <= 0 (vals={vals:?})"),
                    );
                }
            }
        }
    }
}

fn audit_user_expr_pole(report: &mut Report) {
    let mut s = new_session();
    let row = [Some(1.0), Some(2.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-ue", "mean_sd_n", None, &[1.0], &[&[&row]]);
    let src = ds(&s, "xy-ue").clone();
    let ctx = TransformContext::default();
    let case = "math_errbar/user_expr_1_over_y/mean_sd_n/first_order_delta_method";
    match execute_math_op(&src, &MathTransformOp::UserExpression(String::from("1/Y")), ErrorPropagationMode::FirstOrderDeltaMethod, &ctx) {
        Ok(out) => {
            if let TableArchetype::Xy(xy) = &out.data_sheet.archetype
                && let Some(vals) = xy.data_sets.first().and_then(|d| d.cells.first())
            {
                let nums: Vec<Option<f64>> = vals.iter().map(Cell::active_number).collect();
                if derived_spread_is_present_and_finite(xy.y_subcolumn_mode, &nums) {
                    report.push(
                        ViolationKind::ImpossibleTransformErrorBar,
                        case,
                        format!("UserExpression(\"1/Y\") emitted finite delta-method error bar across pole (vals={nums:?})"),
                    );
                }
            }
        }
        Err(err) => {
            report.push(ViolationKind::UnexpectedCommandError, case, format!("execute_math_op failed: {err}"));
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Chart / SVG Error Bars
// ---------------------------------------------------------------------------

pub(super) fn svg_has_error_bars(svg: &str) -> bool {
    svg.contains("-error-bars\"")
}

/// Extract the `<g id="...-error-bars">...</g>` XML slice without panicking string indexing.
pub(super) fn extract_error_bar_group(svg: &str) -> Option<&str> {
    let (before, after_marker) = svg.split_once("-error-bars\"")?;
    let (g_start_prefix, _) = before.rsplit_once("<g ")?;
    let tail = svg.get(g_start_prefix.len()..)?;
    let (body, _) = after_marker.split_once("</g>")?;
    let total_len = (before.len() - g_start_prefix.len()) + "-error-bars\"".len() + body.len() + "</g>".len();
    tail.get(..total_len)
}

/// Extract all vertical Y coordinates from `<line .../>` or compact `<path d="M12 34 V56 v-12 ..."/>` inside a group.
pub(super) fn extract_svg_y_coords(fragment: &str) -> Vec<f64> {
    let mut ys = Vec::new();
    for attr in ["y1=\"", "y2=\"", "cy=\""] {
        let mut rest = fragment;
        while let Some((_, after)) = rest.split_once(attr) {
            let Some((val_s, tail)) = after.split_once('"') else {
                break;
            };
            if let Ok(v) = val_s.parse::<f64>() {
                ys.push(v);
            }
            rest = tail;
        }
    }
    let mut rest = fragment;
    while let Some((_, after)) = rest.split_once(" d=\"") {
        let Some((d, tail)) = after.split_once('"') else {
            break;
        };
        parse_svg_path_y_coords(d, &mut ys);
        rest = tail;
    }
    ys
}

fn parse_svg_path_y_coords(d: &str, ys: &mut Vec<f64>) {
    // Split command letters (`M`, `m`, `L`, `l`, `H`, `h`, `V`, `v`, `Z`, `z`) away from attached numbers.
    let mut spaced = String::with_capacity(d.len() + 16);
    for ch in d.chars() {
        if matches!(ch, 'M' | 'm' | 'L' | 'l' | 'H' | 'h' | 'V' | 'v' | 'Z' | 'z') {
            spaced.push(' ');
            spaced.push(ch);
            spaced.push(' ');
        } else if ch == ',' {
            spaced.push(' ');
        } else {
            spaced.push(ch);
        }
    }
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut cur_y = 0.0_f64;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "M" | "L" if i + 2 < tokens.len() => {
                if let Ok(y) = tokens[i + 2].parse::<f64>() {
                    cur_y = y;
                    ys.push(cur_y);
                }
                i += 3;
            }
            "m" | "l" if i + 2 < tokens.len() => {
                if let Ok(dy) = tokens[i + 2].parse::<f64>() {
                    cur_y += dy;
                    ys.push(cur_y);
                }
                i += 3;
            }
            "V" if i + 1 < tokens.len() => {
                if let Ok(y) = tokens[i + 1].parse::<f64>() {
                    cur_y = y;
                    ys.push(cur_y);
                }
                i += 2;
            }
            "v" if i + 1 < tokens.len() => {
                if let Ok(dy) = tokens[i + 1].parse::<f64>() {
                    cur_y += dy;
                    ys.push(cur_y);
                }
                i += 2;
            }
            "H" | "h" if i + 1 < tokens.len() => {
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }
}

pub(super) fn export_svg_and_preflight(session: &mut Session, graph_id: &str, case: &str, report: &mut Report) -> Option<(String, Vec<String>)> {
    let mut all_warnings = Vec::new();
    match session.execute("graph.preflightCheck", json!({ "sheet_id": graph_id })) {
        Ok(pf) => {
            all_warnings.extend(pf.warnings);
            if let Some(issues) = pf.payload.get("issues").and_then(Value::as_array) {
                for issue in issues {
                    if let Some(code) = issue.get("code").and_then(Value::as_str) {
                        all_warnings.push(code.to_owned());
                    }
                    if let Some(msg) = issue.get("message").and_then(Value::as_str) {
                        all_warnings.push(msg.to_owned());
                    }
                }
            }
        }
        Err(err) => {
            report.push(ViolationKind::ImpossibleChartErrorBar, case, format!("graph.preflightCheck failed: {err}"));
        }
    }
    match session.execute("graph.exportSvg", json!({ "sheet_id": graph_id })) {
        Ok(outcome) => {
            let Some(svg) = outcome.payload.get("svg").and_then(Value::as_str).map(str::to_owned) else {
                report.push(ViolationKind::ImpossibleChartErrorBar, case, "graph.exportSvg returned no inline svg");
                return None;
            };
            if svg.contains("NaN") || svg.contains("inf\"") || svg.contains("-inf\"") {
                report.push(ViolationKind::ImpossibleChartErrorBar, case, "SVG contains non-finite coordinate token");
            }
            all_warnings.extend(outcome.warnings);
            Some((svg, all_warnings))
        }
        Err(err) => {
            if matches!(err.code, ErrorCode::InternalError | ErrorCode::InternalPanic) {
                report.push(ViolationKind::InternalErrorOrPanic, case, format!("graph.exportSvg internal error: {err}"));
            }
            None
        }
    }
}

#[test]
fn chart_svg_error_bars_impossible_and_degenerate_cases() {
    let mut report = Report::default();
    audit_chart_presummarized_n1(&mut report);
    audit_chart_center_outside_bounds(&mut report);
    audit_chart_overflow_error_bars(&mut report);
    audit_chart_log_axis_offscale_low(&mut report);
    audit_chart_raw_n1_and_empty(&mut report);
    report.finish("chart_svg_error_bars_impossible_and_degenerate_cases");
}

fn audit_chart_presummarized_n1(report: &mut Report) {
    for &(mode, row) in &[
        ("mean_sd_n", [Some(10.0), Some(2.0), Some(1.0)]),
        ("mean_sem_n", [Some(10.0), Some(2.0), Some(1.0)]),
        ("mean_cv_n", [Some(10.0), Some(20.0), Some(1.0)]),
    ] {
        for &metric in &["sd", "sem"] {
            let mut s = new_session();
            create_xy_subcols(&mut s, "xy", mode, None, &[1.0, 2.0], &[&[&row, &row]]);
            ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "xy", "kind": "xy" }));
            ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "y_error_bars": { "metric": metric } }));
            let case = format!("chart_svg/presummarized_n1/xy/{mode}/{metric}");
            if let Some((svg, _)) = export_svg_and_preflight(&mut s, "g", &case, report)
                && svg_has_error_bars(&svg)
            {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    &case,
                    format!("drew `{metric}` error bars in SVG for pre-summarized `{mode}` with N=1"),
                );
            }

            let mut sc = new_session();
            ok_cmd(&mut sc, "sheet.createData", json!({ "sheet_id": "c", "kind": "column", "cols": 1, "rows": 1, "subcolumn_mode": mode }));
            ok_cmd(
                &mut sc,
                "table.setCells",
                json!({ "sheet_id": "c", "edits": [
                    { "row": 0, "col": 0, "subcol": 0, "value": row[0] },
                    { "row": 0, "col": 0, "subcol": 1, "value": row[1] },
                    { "row": 0, "col": 0, "subcol": 2, "value": row[2] },
                ] }),
            );
            ok_cmd(&mut sc, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "c", "kind": "column" }));
            ok_cmd(&mut sc, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "y_error_bars": { "metric": metric } }));
            let case_c = format!("chart_svg/presummarized_n1/column/{mode}/{metric}");
            if let Some((svg, _)) = export_svg_and_preflight(&mut sc, "g", &case_c, report)
                && svg_has_error_bars(&svg)
            {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    &case_c,
                    format!("drew `{metric}` error bars in SVG for pre-summarized column `{mode}` with N=1"),
                );
            }
        }
    }
}

fn audit_chart_center_outside_bounds(report: &mut Report) {
    for &mode in &["upper_lower_limits", "median_iqr"] {
        let mut s = new_session();
        // Subcolumn order: [center=5, lower=6, upper=10] (center < lower!).
        let bad_row = [Some(5.0), Some(6.0), Some(10.0)];
        create_xy_subcols(&mut s, "xy", mode, None, &[1.0, 2.0], &[&[&bad_row, &bad_row]]);
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "xy", "kind": "xy" }));
        ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g", "all_series": true, "y_error_bars": { "metric": "explicit" } }));
        let case = format!("chart_svg/center_outside_bounds/{mode}");
        if let Some((svg, warnings)) = export_svg_and_preflight(&mut s, "g", &case, report) {
            if svg_has_error_bars(&svg) {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    &case,
                    format!("`{mode}` with center=5 outside [6, 10] drew impossible error bars in SVG"),
                );
            }
            let has_warn = warnings.iter().any(|w| {
                let l = w.to_ascii_lowercase();
                l.contains("inconsistent_explicit_error_bounds") || l.contains("outside") || l.contains("inconsistent")
            });
            if !has_warn {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    &case,
                    format!("`{mode}` with center=5 outside [6, 10] omitted expected bounds warning (warnings={warnings:?})"),
                );
            }
        }
    }
}

fn audit_chart_overflow_error_bars(report: &mut Report) {
    let mut s = new_session();
    // ln([1e100, 1e300, 1e300]) has mu + sd ≈ 803.15 > 709.78, so exp(mu + sd) overflows f64::MAX.
    create_column_nums(&mut s, "col-geo", "unpaired", &[&[1e100, 1e300, 1e300]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gc", "data_sheet_id": "col-geo", "kind": "column" }));
    ok_cmd(
        &mut s,
        "graph.setSeries",
        json!({ "sheet_id": "gc", "all_series": true, "summary_measure": "geometric_mean", "y_error_bars": { "metric": "sd" } }),
    );
    let case_geo = "chart_svg/overflow_error_bar/geometric_mean_wide_scale";
    if let Some((svg, warnings)) = export_svg_and_preflight(&mut s, "gc", case_geo, report) {
        if svg_has_error_bars(&svg) {
            report.push(ViolationKind::ImpossibleChartErrorBar, case_geo, "GeometricMean SD overflow still drew error bars in SVG");
        }
        if !warnings.iter().any(|w| w.to_ascii_lowercase().contains("overflow")) {
            report.push(
                ViolationKind::ImpossibleChartErrorBar,
                case_geo,
                format!("GeometricMean SD overflow missing expected overflow warning (warnings={warnings:?})"),
            );
        }
    }

    // [0.0, 1.5e308, 1.5e308] has mean = 1.0e308, sd ≈ 8.66e307, so mean + sd ≈ 1.87e308 > f64::MAX.
    let row_big = [Some(0.0), Some(1.5e308), Some(1.5e308)];
    create_xy_subcols(&mut s, "xy-big", "raw_replicates", Some(3), &[1.0], &[&[&row_big]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gb", "data_sheet_id": "xy-big", "kind": "xy" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gb", "all_series": true, "y_error_bars": { "metric": "sd" } }));
    let case_big = "chart_svg/overflow_error_bar/mean_sd_near_f64_max";
    if let Some((svg, warnings)) = export_svg_and_preflight(&mut s, "gb", case_big, report) {
        if !warnings.iter().any(|w| w.to_ascii_lowercase().contains("overflow")) {
            report.push(
                ViolationKind::ImpossibleChartErrorBar,
                case_big,
                format!("Mean±SD overflow at [0.0, 1.5e308, 1.5e308] missing expected overflow warning (warnings={warnings:?})"),
            );
        }
        if svg_has_error_bars(&svg)
            && let Some(eb_grp) = extract_error_bar_group(&svg)
            && extract_svg_y_coords(eb_grp).iter().any(|y| !y.is_finite())
        {
            report.push(ViolationKind::ImpossibleChartErrorBar, case_big, "Mean±SD overflow emitted non-finite error-bar coords");
        }
    }
}

fn audit_chart_log_axis_offscale_low(report: &mut Report) {
    let mut s = new_session();
    // Point at Y=5.0 (< log10 min=10.0) with SD=6.0 (lower = -1.0 <= 0) under lower_only error bar.
    let row = [Some(5.0), Some(6.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-log", "mean_sd_n", None, &[1.0], &[&[&row]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gl", "data_sheet_id": "xy-log", "kind": "xy" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "gl", "y_axis": { "scale": "log10", "min": 10.0, "max": 1000.0 } }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gl", "all_series": true, "y_error_bars": { "metric": "sd", "direction": "lower_only" } }));
    let case_log = "chart_svg/log_axis_offscale_low_point_lower_only";
    if let Some((svg, _warnings)) = export_svg_and_preflight(&mut s, "gl", case_log, report)
        && let Some(eb_grp) = extract_error_bar_group(&svg)
    {
        let ys = extract_svg_y_coords(eb_grp);
        if ys.len() >= 2 {
            let y_min = ys.iter().copied().fold(f64::INFINITY, f64::min);
            let y_max = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if (y_max - y_min).abs() > 0.5 {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    case_log,
                    format!("log-axis lower_only whisker for off-scale low point (center=5 < min=10, lower=-1) drew inverted vertical span [{y_min:.2}, {y_max:.2}]"),
                );
            }
        }
    }

    // Visible point near log floor (Y=15.0 >= min=10.0) with SD=20.0 (lower = -5.0 <= 0) under lower_only:
    // clamping must clip cleanly down to floor and emit log_axis_floor_clip warning without inversion.
    let vis_row = [Some(15.0), Some(20.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-log-vis", "mean_sd_n", None, &[1.0], &[&[&vis_row]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "glv", "data_sheet_id": "xy-log-vis", "kind": "xy" }));
    ok_cmd(&mut s, "graph.setAxes", json!({ "sheet_id": "glv", "y_axis": { "scale": "log10", "min": 10.0, "max": 1000.0 } }));
    ok_cmd(
        &mut s,
        "graph.setSeries",
        json!({ "sheet_id": "glv", "all_series": true, "y_error_bars": { "metric": "sd", "direction": "lower_only" } }),
    );
    let case_vis = "chart_svg/log_axis_visible_near_floor_lower_only";
    if let Some((svg, warnings)) = export_svg_and_preflight(&mut s, "glv", case_vis, report) {
        if !svg_has_error_bars(&svg) {
            report.push(ViolationKind::ImpossibleChartErrorBar, case_vis, "visible point near log floor omitted clamped lower whisker");
        }
        if !warnings.iter().any(|w| w.to_ascii_lowercase().contains("log_axis_floor_clip") || w.to_ascii_lowercase().contains("floor")) {
            report.push(
                ViolationKind::ImpossibleChartErrorBar,
                case_vis,
                format!("visible point near log floor missing log_axis_floor_clip warning (warnings={warnings:?})"),
            );
        }
    }
}

fn audit_chart_raw_n1_and_empty(report: &mut Report) {
    let mut s = new_session();
    create_column_nums(&mut s, "c-n1", "unpaired", &[&[42.0]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gn1", "data_sheet_id": "c-n1", "kind": "column" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "gn1", "all_series": true, "y_error_bars": { "metric": "sd" } }));
    let case_n1 = "chart_svg/raw_n1_no_error_bars";
    if let Some((svg, _)) = export_svg_and_preflight(&mut s, "gn1", case_n1, report)
        && svg_has_error_bars(&svg)
    {
        report.push(ViolationKind::ImpossibleChartErrorBar, case_n1, "drew error bars for raw n=1 column");
    }

    create_column_nums(&mut s, "c-ex", "unpaired", &[&[1.0, 2.0, 3.0]]);
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "c-ex", "row_start": 0, "row_end": 2, "col_start": 0, "col_end": 0, "excluded": true }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gex", "data_sheet_id": "c-ex", "kind": "column" }));
    let _ = export_svg_and_preflight(&mut s, "gex", "chart_svg/all_excluded_series", report);

    create_column_sheet(&mut s, "c-emp", "unpaired", &[&[None, None, None]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gemp", "data_sheet_id": "c-emp", "kind": "column" }));
    let _ = export_svg_and_preflight(&mut s, "gemp", "chart_svg/all_empty_series", report);
}

// ---------------------------------------------------------------------------
// 3. Empty, Singleton (n=1, n=2), All-Excluded, Zero-Margin, Rank-Deficient, n <= k
// ---------------------------------------------------------------------------

#[test]
fn empty_singleton_all_excluded_zero_margin_and_rank_deficient() {
    let mut report = Report::default();
    audit_sparse_ks_and_variance_f(&mut report);
    audit_sparse_all_excluded_and_zero_margin(&mut report);
    audit_rank_deficient_collinear(&mut report);
    audit_sparse_nonlinear_calculus_and_spline(&mut report);
    report.finish("empty_singleton_all_excluded_zero_margin_and_rank_deficient");
}

fn audit_sparse_ks_and_variance_f(report: &mut Report) {
    let mut s = new_session();
    create_column_nums(&mut s, "c11", "unpaired", &[&[1.0], &[5.0]]);
    let case_ks = "sparse/ks_two_sample/n1_n1";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "c11", "sheet_id": "r", "kind": "kolmogorov_smirnov" }), case_ks, report)
    {
        audit_result_sheet(&sheet, case_ks, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date() {
            report.push(
                ViolationKind::DegenerateSparseOrRankFailure,
                case_ks,
                "kolmogorov_smirnov succeeded with n1=1, n2=1 instead of rejecting insufficient sample size",
            );
        }
    }

    create_column_nums(&mut s, "c0v", "unpaired", &[&[5.0, 5.0, 5.0, 5.0], &[1.0, 2.0, 3.0, 4.0]]);
    let case_f = "sparse/unpaired_t_f_test/one_zero_var_group";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "c0v", "sheet_id": "rf", "kind": "unpaired_t" }), case_f, report)
    {
        audit_result_sheet(&sheet, case_f, AuditOpts::basic_hygiene(), report);
        for tab in &sheet.tabs {
            for (r_idx, row) in tab.rows.iter().enumerate() {
                let lbl = tab.row_labels.get(r_idx).map_or("", String::as_str).to_ascii_lowercase();
                if lbl.contains("f test") || lbl.contains("variance") {
                    for cell in row {
                        if let ResultCell::PValue { raw, .. } = *cell
                            && raw == 0.0
                        {
                            report.push(
                                ViolationKind::ZeroSeInfiniteStatOrZeroP,
                                case_f,
                                format!("tab `{}` row `{lbl}` emitted exact P=0.0 when one group has zero variance", tab.id),
                            );
                        }
                    }
                }
            }
        }
    }
}

fn audit_sparse_all_excluded_and_zero_margin(report: &mut Report) {
    let mut s = new_session();
    create_column_nums(&mut s, "c-ex", "unpaired", &[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]]);
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "c-ex", "row_start": 0, "row_end": 2, "col_start": 0, "col_end": 1, "excluded": true }));
    for kind in ["ordinary_one_way_anova", "welch_anova", "unpaired_t", "descriptive_stats", "correlation"] {
        let case = format!("sparse/all_excluded/{kind}");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "c-ex", "sheet_id": "r", "kind": kind }), &case, report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if sheet.is_computed_up_to_date() {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, &case, "succeeded on all-excluded table");
            }
        }
    }
    create_xy_single(&mut s, "xy-ex", &[1.0, 2.0, 3.0], &[&[2.0, 4.0, 6.0]]);
    ok_cmd(
        &mut s,
        "table.excludeCells",
        json!({ "sheet_id": "xy-ex", "row_start": 0, "row_end": 2, "col_start": 0, "col_end": 0, "excluded": true }),
    );
    for (kind, extra) in [("linear", json!({})), ("nonlinear", json!({ "equation_id": "straight_line" }))] {
        let mut p = extra;
        p["source_sheet_id"] = json!("xy-ex");
        p["sheet_id"] = json!("r");
        p["kind"] = json!(kind);
        let case = format!("sparse/all_excluded/{kind}");
        if let Some(sheet) = run_allow_failed(&mut s, "fit.run", p, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if sheet.is_computed_up_to_date() {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, &case, "succeeded on all-excluded XY table");
            }
        }
    }

    create_contingency_sheet(&mut s, "ct-zm", &[&[0.0, 0.0], &[5.0, 10.0]]);
    for kind in ["chi_square", "fisher_exact", "barnard_exact"] {
        let case = format!("sparse/zero_margin/{kind}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "ct-zm", "sheet_id": "r", "kind": kind }), &case, report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }
    create_contingency_sheet(&mut s, "ct-cmh-zm", &[&[0.0, 0.0, 5.0, 5.0], &[0.0, 0.0, 3.0, 7.0]]);
    let case_cmh = "sparse/zero_margin/cmh";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "ct-cmh-zm", "sheet_id": "rcmh", "kind": "cmh" }), case_cmh, report)
    {
        audit_result_sheet(&sheet, case_cmh, AuditOpts::constant_null(), report);
    }
}

fn audit_rank_deficient_collinear(report: &mut Report) {
    let mut s = new_session();
    let x1: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(Some).collect();
    let x2: Vec<Option<f64>> = x1.iter().map(|v| v.map(|x| 2.0 * x)).collect();
    let y_lin: Vec<Option<f64>> = [2.1, 3.9, 6.2, 8.1, 9.8, 12.2, 14.0, 16.3].into_iter().map(Some).collect();
    let y_bin: Vec<Option<f64>> = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0].into_iter().map(Some).collect();
    let y_cnt: Vec<Option<f64>> = [1.0, 2.0, 3.0, 5.0, 7.0, 11.0, 14.0, 19.0].into_iter().map(Some).collect();
    let grp = ["A", "A", "A", "A", "B", "B", "B", "B"];
    create_mv_sheet(
        &mut s,
        "mv-col",
        &[
            MvCol::Num("Y_lin", &y_lin),
            MvCol::Num("Y_bin", &y_bin),
            MvCol::Num("Y_cnt", &y_cnt),
            MvCol::Num("X1", &x1),
            MvCol::Num("X2", &x2),
            MvCol::Cat("G", &grp),
        ],
    );
    for (tag, params) in [
        ("linear_glm", json!({ "kind": "linear_glm", "response_column": 0, "predictor_columns": [3, 4] })),
        ("logistic_glm", json!({ "kind": "logistic_glm", "response_column": 1, "predictor_columns": [3, 4] })),
        ("poisson_glm", json!({ "kind": "poisson_glm", "response_column": 2, "predictor_columns": [3, 4] })),
        ("ancova", json!({ "kind": "ancova", "response_column": 0, "group_column": 5, "covariate_columns": [3, 4] })),
        ("manova", json!({ "kind": "manova", "group_column": 5, "response_columns": [3, 4] })),
        ("pca", json!({ "kind": "pca", "selected_data_sets": [3, 4], "parallel_analysis_seed": 42 })),
    ] {
        let mut p = params;
        p["source_sheet_id"] = json!("mv-col");
        p["sheet_id"] = json!("r");
        let case = format!("rank_deficient/collinear/{tag}");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
        }
    }
}

fn audit_sparse_nonlinear_calculus_and_spline(report: &mut Report) {
    let mut s = new_session();
    create_xy_single(&mut s, "xy-n2", &[1.0, 2.0], &[&[3.0, 5.0]]);
    let case_n2 = "sparse/nonlinear_n_eq_k/straight_line_n2";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-n2", "sheet_id": "r", "kind": "nonlinear", "equation_id": "straight_line", "profile_likelihood_ci": true }),
        case_n2,
        report,
    ) {
        audit_result_sheet(&sheet, case_n2, AuditOpts::basic_hygiene(), report);
    }
    create_xy_single(&mut s, "xy-n3", &[-8.0, -6.0, -4.0], &[&[10.0, 50.0, 90.0]]);
    let case_n3 = "sparse/nonlinear_n_lt_k/4pl_n3";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-n3", "sheet_id": "r3", "kind": "nonlinear", "equation_id": "log_agonist_vs_response_4pl" }),
        case_n3,
        report,
    ) {
        audit_result_sheet(&sheet, case_n3, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date() {
            report.push(ViolationKind::DegenerateSparseOrRankFailure, case_n3, "4PL (k=4) succeeded on n=3 observations");
        }
    }
    create_xy_single(&mut s, "xy-n4", &[-8.0, -7.0, -5.0, -4.0], &[&[10.0, 25.0, 75.0, 90.0]]);
    let case_n4 = "sparse/nonlinear_n_eq_k/4pl_n4";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-n4", "sheet_id": "r4", "kind": "nonlinear", "equation_id": "log_agonist_vs_response_4pl" }),
        case_n4,
        report,
    ) {
        audit_result_sheet(&sheet, case_n4, AuditOpts::basic_hygiene(), report);
    }

    create_xy_single(&mut s, "xy-cc", &[0.0, 1.0], &[&[1.0, 4.0]]);
    let case_cc = "sparse/curve_calculus/second_derivative_n2";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-cc", "sheet_id": "rcc", "kind": "curve_calculus", "operation": "second_derivative" }),
        case_cc,
        report,
    ) {
        audit_result_sheet(&sheet, case_cc, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date() {
            report.push(
                ViolationKind::DegenerateSparseOrRankFailure,
                case_cc,
                "CurveCalculus second_derivative silently succeeded on n=2 (emitting 0.0 instead of failing for n < 3)",
            );
        }
    }

    create_xy_single(&mut s, "xy-sp", &[-1e308, 0.0, 1e308], &[&[1.0, 2.0, 3.0]]);
    for kind in ["point_to_point", "spline", "akima"] {
        let case_sp = format!("sparse/spline_extreme_x/{kind}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "transform.run", json!({ "source_sheet_id": "xy-sp", "sheet_id": "rsp", "kind": kind }), &case_sp, report)
        {
            audit_result_sheet(&sheet, &case_sp, AuditOpts::basic_hygiene(), report);
            if !sheet.is_computed_up_to_date() {
                report.push(
                    ViolationKind::DegenerateSparseOrRankFailure,
                    &case_sp,
                    format!("expected `{kind}` on [-1e308, 0, 1e308] to succeed UpToDate, got {:?}", sheet.status),
                );
            } else {
                for fc in &sheet.fitted_curves {
                    if fc.points.iter().any(|pt| !pt.x.is_finite() || !pt.y.is_finite()) {
                        report.push(
                            ViolationKind::DegenerateSparseOrRankFailure,
                            &case_sp,
                            "spline curve sampling overflowed to non-finite coordinates on [-1e308, 1e308]",
                        );
                        break;
                    }
                }
            }
        }
    }
}
