//! Multiple-Variables role chips, role-override popup menu, and calculated-column operand
//! highlighting (`R15.4` / `R16.7`).

use curvebook_math::SafeClamp;
use std::collections::HashSet;

use curvebook_doc::{DataSheet, TableArchetype, VariableColumn, VariableRole, VariableSource};
use egui::{Id, Rect, Sense, Ui, WidgetInfo, pos2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::ui_kit::{ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use super::super::{FrameInspectEntryInput, UiIntent};
use super::shared::{MultiGridCtx, MultiGridFrameState, record_meta_with_unclipped_if_enabled};

pub(super) fn active_mv_formula_operands(app: &UiApp, ds: &DataSheet) -> HashSet<usize> {
    let mut out = HashSet::new();
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else { return out };
    let formula_opt = if app.grid.formula_bar.active
        && app.grid.formula_bar.target_sheet_id.as_ref() == Some(&ds.id)
        && !app.grid.formula_bar.input.trim().is_empty()
    {
        Some(app.grid.formula_bar.input.as_str())
    } else if let Some(active) = app.grid.active_cell_for_sheet(&ds.id) {
        mv.variables.get(active.col).and_then(|v| match &v.source {
            VariableSource::Calculated { formula, .. } => Some(formula.as_str()),
            VariableSource::Entered => None,
        })
    } else {
        None
    };
    let Some(formula) = formula_opt else { return out };
    collect_mv_formula_operands(formula, &mv.variables, &mut out);
    out
}

fn resolve_mv_column_name(vars: &[VariableColumn], name: &str) -> Option<usize> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    vars.iter()
        .position(|v| !v.title.trim().is_empty() && v.title == trimmed)
        .or_else(|| vars.iter().position(|v| !v.title.trim().is_empty() && v.title.trim().eq_ignore_ascii_case(trimmed)))
}

fn collect_mv_formula_operands(formula: &str, vars: &[VariableColumn], out: &mut HashSet<usize>) {
    if let Ok(expr) = curvebook_transform::parse_formula(formula) {
        for dep in curvebook_transform::extract_dependencies(&expr) {
            match dep {
                curvebook_transform::DependencyTarget::ColumnIndex(idx) if idx < vars.len() => {
                    out.insert(idx);
                }
                curvebook_transform::DependencyTarget::ColumnName(name) => {
                    if let Some(idx) = resolve_mv_column_name(vars, &name) {
                        out.insert(idx);
                    }
                }
                curvebook_transform::DependencyTarget::ColumnIndex(_) | curvebook_transform::DependencyTarget::InfoConstant(_) => {}
            }
        }
        return;
    }
    scan_formula_operands_fallback(formula, vars, out);
}

fn scan_formula_operands_fallback(formula: &str, vars: &[VariableColumn], out: &mut HashSet<usize>) {
    let bytes = formula.as_bytes();
    let mut i = 0usize;
    while let Some(rest) = formula.get(i..) {
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += ch.len_utf8();
            while let Some(qrest) = formula.get(i..) {
                let Some(c) = qrest.chars().next() else {
                    break;
                };
                i += c.len_utf8();
                if c == '\\'
                    && let Some(esc) = formula.get(i..).and_then(|s| s.chars().next())
                {
                    i += esc.len_utf8();
                } else if c == quote {
                    break;
                }
            }
            continue;
        }
        if ch == '[' {
            let start = i + 1;
            if let Some(after_open) = formula.get(start..)
                && let Some(rel_end) = after_open.find(']')
            {
                if let Some(inner) = after_open.get(..rel_end)
                    && let Some(idx) = resolve_mv_column_name(vars, inner)
                {
                    out.insert(idx);
                }
                i = start + rel_end + 1;
                continue;
            }
            i += 1;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            i += ch.len_utf8();
            while let Some(irest) = formula.get(i..) {
                let Some(c) = irest.chars().next() else {
                    break;
                };
                if c.is_alphanumeric() || c == '_' {
                    i += c.len_utf8();
                } else {
                    break;
                }
            }
            let ident = formula.get(start..i).unwrap_or("");
            let is_call = formula.get(i..).is_some_and(|tail| tail.trim_start().starts_with('('));
            if !is_call && let Some(idx) = resolve_mv_column_name(vars, ident) {
                out.insert(idx);
            }
            continue;
        }
        i += ch.len_utf8();
        if i >= bytes.len() {
            break;
        }
    }
}

pub(super) fn render_mv_tier2_role_chip(
    ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    col: usize,
    var: &VariableColumn,
    rect: Rect,
    unclipped_rect: Rect,
) {
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    let is_calc = matches!(var.source, VariableSource::Calculated { .. });
    let (chip_txt, badge_tone) = if is_calc {
        ("FX=", crate::egui_shell::ui_kit::StatusBadgeTone::Provenance)
    } else {
        match var.role {
            VariableRole::Continuous => ("NUM", crate::egui_shell::ui_kit::StatusBadgeTone::Neutral),
            VariableRole::Categorical => ("CAT", crate::egui_shell::ui_kit::StatusBadgeTone::RoleCat),
            VariableRole::Label => ("LBL", crate::egui_shell::ui_kit::StatusBadgeTone::Neutral),
            VariableRole::Calculated => ("FX=", crate::egui_shell::ui_kit::StatusBadgeTone::Provenance),
        }
    };
    let label = if !is_calc && var.role_inferred { format!("Auto·{chip_txt}") } else { chip_txt.to_owned() };
    let wid = format!("mv_formula.role_badge.{col}");
    let resp = ui.interact(rect, ui.make_persistent_id(&wid), if blocked { Sense::hover() } else { Sense::click() });
    let pill_rect = rect.shrink(tokens.metrics.space_xxs);
    if pill_rect.is_positive() {
        crate::egui_shell::ui_kit::paint_status_badge_in_rect(
            ui.painter(),
            pill_rect,
            tokens,
            crate::egui_shell::ui_kit::StatusBadgeSpec::new(&label, badge_tone).with_dashed_border(!is_calc && var.role_inferred),
        );
    }
    let acc = format!("Variable {} role: {label}", var.title);
    resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, !blocked, acc.clone()));
    let (span_flat_start, _) = mctx.geom.col_span_flat(col);
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_row_index(1);
        node.set_column_index(mctx.a11y.data_col_offset + mctx.geom.x_subcols + span_flat_start);
    });
    record_meta_with_unclipped_if_enabled(
        ui,
        fstate.meta,
        fstate.state.record_inspect_meta,
        &resp,
        unclipped_rect,
        FrameInspectEntryInput {
            widget_id: &wid,
            role: "button",
            label: &label,
            command_id: Some(if is_calc { "ui.table.openFormulaBar" } else { "table.setVariableRole" }),
            value: Some(serde_json::Value::String(label.clone())),
            enabled: !blocked,
            disabled_reason: blocked.then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
    crate::egui_shell::insert_temp_gc(ui.ctx(), Id::unique(("mv_role_anchor", mctx.ds.id.as_str(), col)), rect);
    if resp.clicked() && !blocked {
        if is_calc {
            fstate.aux.active_role_menu_col = None;
            fstate.intents.push_ui("ui.table.openFormulaBar", json!({ "sheet_id": mctx.ds.id.as_str(), "col": col }));
        } else if !mctx.ds.frozen {
            let opening = fstate.aux.active_role_menu_col != Some(col);
            fstate.aux.active_role_menu_col = opening.then_some(col);
            if opening {
                let frame_id = ui.ctx().cumulative_frame_nr();
                crate::egui_shell::insert_temp_gc(ui.ctx(), Id::unique(("mv_role_open_frame", mctx.ds.id.as_str())), frame_id);
            }
        }
    } else if resp.secondary_clicked() && !blocked && is_calc {
        let opening = fstate.aux.active_role_menu_col != Some(col);
        fstate.aux.active_role_menu_col = opening.then_some(col);
        if opening {
            let frame_id = ui.ctx().cumulative_frame_nr();
            crate::egui_shell::insert_temp_gc(ui.ctx(), Id::unique(("mv_role_open_frame", mctx.ds.id.as_str())), frame_id);
        }
    }
}

pub(super) fn render_mv_role_menu_popup(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) {
    let Some(col) = fstate.aux.active_role_menu_col else { return };
    let TableArchetype::MultipleVariables(mv) = &mctx.ds.archetype else {
        fstate.aux.active_role_menu_col = None;
        return;
    };
    let is_calc = mv.variables.get(col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }));
    if mctx.blocked || (!is_calc && mctx.ds.frozen) {
        fstate.aux.active_role_menu_col = None;
        return;
    }
    let geom = mctx.geom;
    let tokens = mctx.tokens;
    let scroll_x = fstate.state.scroll_offset_pt.x;
    let (flat, _) = geom.col_span_flat(col);
    #[allow(clippy::cast_precision_loss)]
    let fallback_x0 = (geom.col_header_rect.min.x + (flat as f32) * geom.subcol_w - scroll_x)
        .clamp_or_lo(geom.grid_outer_rect.min.x, (geom.grid_outer_rect.max.x - geom.subcol_w).max(geom.grid_outer_rect.min.x));
    let fallback_anchor = Rect::from_min_max(
        pos2(fallback_x0, (geom.col_header_rect.max.y - tokens.metrics.min_hit_target_pt).max(geom.col_header_rect.min.y)),
        pos2(fallback_x0 + geom.subcol_w, geom.col_header_rect.max.y),
    );
    let anchor_rect = ui.ctx().data(|d| d.get_temp::<Rect>(Id::unique(("mv_role_anchor", mctx.ds.id.as_str(), col)))).unwrap_or(fallback_anchor);
    let opened_this_frame =
        ui.ctx().data(|d| d.get_temp::<u64>(Id::unique(("mv_role_open_frame", mctx.ds.id.as_str())))) == Some(ui.ctx().cumulative_frame_nr());

    let manage_wid = format!("mv_formula.role_manage.{col}");
    if is_calc {
        let edit_wid = format!("mv_formula.role_edit_formula.{col}");
        let unlink_wid = format!("mv_formula.role_unlink.{col}");
        let frozen_reason = mctx.ds.frozen.then_some("Data sheet is frozen (read-only).");
        let entries = [
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(&edit_wid, tr(mctx.locale, "mv.panel.edit_formula")).command_id(Some("ui.table.openFormulaBar")),
            ),
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(&unlink_wid, tr(mctx.locale, "cmd.table.unlinkCalculatedVariable"))
                    .command_id(Some("table.unlinkCalculatedVariable"))
                    .enabled(!mctx.ds.frozen)
                    .disabled_reason(frozen_reason),
            ),
            ActionMenuEntry::Separator,
            ActionMenuEntry::Item(ActionMenuItem::menu_item(&manage_wid, "Manage Variables & Levels")),
        ];
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            fstate.state.record_inspect_meta.then_some(fstate.meta),
            ActionMenuSpec::dropdown(
                Id::unique(("mv_role_popup", mctx.ds.id.as_str(), col)),
                "popup.mv.role",
                "Calculated Variable",
                ActionMenuAnchor::Trigger(anchor_rect),
            )
            .allow_outside_dismiss(!opened_this_frame),
            &entries,
        );
        if let Some(hit) = out.clicked_entry {
            match hit {
                0 => {
                    fstate.intents.push_ui("ui.table.openFormulaBar", json!({ "sheet_id": mctx.ds.id.as_str(), "col": col }));
                    fstate.aux.active_role_menu_col = None;
                }
                1 if !mctx.ds.frozen => {
                    fstate.intents.push_engine("table.unlinkCalculatedVariable", json!({ "sheet_id": mctx.ds.id.as_str(), "col": col }));
                    fstate.aux.active_role_menu_col = None;
                }
                3 => {
                    fstate.intents.push(UiIntent::OpenManageVariables { sheet_id: mctx.ds.id.clone(), column: Some(col) });
                    fstate.aux.active_role_menu_col = None;
                }
                _ => {}
            }
        } else if out.dismissed {
            fstate.aux.active_role_menu_col = None;
        }
        return;
    }

    let opts =
        [("auto", "Auto (Infer role)"), ("continuous", "NUM · Continuous"), ("categorical", "CAT · Categorical"), ("label", "LBL · Label / ID")];
    let opt_wids: Vec<String> = opts.iter().map(|(slug, _)| format!("mv_formula.role_opt.{col}.{slug}")).collect();

    let mut entries = Vec::with_capacity(opts.len() + 2);
    for ((slug, text), wid) in opts.iter().zip(opt_wids.iter()) {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item(wid, text).command_id(Some("table.setVariableRole")).value(Some(serde_json::Value::String((*slug).to_owned()))),
        ));
    }
    entries.push(ActionMenuEntry::Separator);
    entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(&manage_wid, "Manage Variables & Levels")));

    let out = action_menu_popup(
        ui.ctx(),
        tokens,
        fstate.state.record_inspect_meta.then_some(fstate.meta),
        ActionMenuSpec::dropdown(
            Id::unique(("mv_role_popup", mctx.ds.id.as_str(), col)),
            "popup.mv.role",
            "Variable Role",
            ActionMenuAnchor::Trigger(anchor_rect),
        )
        .allow_outside_dismiss(!opened_this_frame),
        &entries,
    );

    if let Some(hit) = out.clicked_entry {
        if let Some((slug, _)) = opts.get(hit) {
            fstate.intents.push_engine("table.setVariableRole", json!({ "sheet_id": mctx.ds.id.as_str(), "col": col, "role": slug }));
            fstate.aux.active_role_menu_col = None;
        } else if hit == opts.len() + 1 {
            fstate.intents.push(UiIntent::OpenManageVariables { sheet_id: mctx.ds.id.clone(), column: Some(col) });
            fstate.aux.active_role_menu_col = None;
        }
    } else if out.dismissed {
        fstate.aux.active_role_menu_col = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_var(title: &str) -> VariableColumn {
        VariableColumn::new(title, 1).expect("var")
    }

    #[test]
    fn hv124_mv_formula_operands_skip_empty_titles_and_enforce_boundaries() {
        let vars = vec![mk_var(""), mk_var("   "), mk_var("A"), mk_var("log"), mk_var("Area"), mk_var("B")];

        let mut ops = HashSet::new();
        collect_mv_formula_operands("=log10([Area]) + max(B, 1)", &vars, &mut ops);
        assert!(ops.contains(&4), "must match bracketed [Area]");
        assert!(ops.contains(&5), "must match bare identifier B");
        assert!(!ops.contains(&0) && !ops.contains(&1), "must never match empty/whitespace titles");
        assert!(!ops.contains(&2), "must not match 'A' inside 'max' or '[Area]'");
        assert!(!ops.contains(&3), "must not match 'log' inside 'log10'");

        // Incomplete in-progress draft in the formula bar falls back to boundary-aware scan.
        let mut draft_ops = HashSet::new();
        collect_mv_formula_operands("=log10([Area]) + max(B, ", &vars, &mut draft_ops);
        assert_eq!(draft_ops, HashSet::from([4, 5]));
    }
}
