//! Column, curve, P-value, and scalar formatting helpers for statistical methods reports.

use curvebook_doc::{AnalysisKind, DataSheet, PValueFormat, ResultSheet, TableArchetype};
use curvebook_math::SafeClamp;

use crate::format_exact_float;

pub(crate) fn column_title_at(source_ds: Option<&DataSheet>, col_idx: usize) -> String {
    match source_ds.and_then(|ds| ds.archetype.column_title(col_idx)) {
        Some(t) if !t.trim().is_empty() => t.to_owned(),
        _ => format!("Column {}", col_idx + 1),
    }
}

pub(crate) fn passing_bablok_column_title(source_ds: Option<&DataSheet>, col_idx: usize) -> String {
    if let Some(ds) = source_ds
        && let TableArchetype::Xy(xy) = &ds.archetype
    {
        if col_idx == 0 {
            let t = xy.x_title.trim();
            return if t.is_empty() { String::from("X") } else { t.to_owned() };
        }
        return match xy.data_sets.get(col_idx - 1).map(|d| d.title.trim()) {
            Some(t) if !t.is_empty() => t.to_owned(),
            _ => format!("Y{col_idx}"),
        };
    }
    column_title_at(source_ds, col_idx)
}

pub(crate) fn dataset_or_curve_label(res: &ResultSheet, source_ds: Option<&DataSheet>, idx: usize) -> String {
    if let Some(numbering) = res.analysis.level_numbering.first().filter(|n| !n.levels.is_empty()) {
        if let Some(tokens) = numbering.levels.get(idx)
            && let (AnalysisKind::NonlinearRegression(nl), Some(ds @ DataSheet { archetype: TableArchetype::MultipleVariables(_), .. })) =
                (&res.analysis.kind, source_ds)
            && let Some(last) = tokens.last()
            && let Some(y_slot_str) = last.strip_prefix("__cb_y_")
            && let Ok(y_slot) = y_slot_str.parse::<usize>()
        {
            let y_cols = nl.effective_mv_y_columns();
            if let Some(&y_col) = y_cols.get(y_slot) {
                let y_lbl = column_title_at(Some(ds), y_col);
                let grp = tokens.get(..tokens.len().saturating_sub(1)).map_or_else(String::new, |head| head.join(" / "));
                return if grp.trim().is_empty() { y_lbl } else { format!("{y_lbl} | {grp}") };
            }
        }
        if let Some(label) = numbering.label(idx)
            && !label.trim().is_empty()
        {
            return label;
        }
        return format!("Group {}", idx + 1);
    }
    if let Some(ds) = source_ds {
        match (&res.analysis.kind, &ds.archetype) {
            (AnalysisKind::Multivariate(_), TableArchetype::Xy(_)) => {
                return passing_bablok_column_title(Some(ds), idx);
            }
            (AnalysisKind::NonlinearRegression(nl), TableArchetype::MultipleVariables(mv)) => {
                let y_cols = nl.effective_mv_y_columns();
                if nl.mv_group_columns.is_empty() {
                    if !y_cols.is_empty() {
                        return y_cols.get(idx).and_then(|&col| mv.variables.get(col).map(|v| (col, v.title.trim()))).map_or_else(
                            || format!("Group {}", idx + 1),
                            |(col, title)| if title.is_empty() { format!("Column {}", col + 1) } else { title.to_owned() },
                        );
                    }
                } else {
                    if let Ok(keys) = curvebook_fit::extract_mv_curve_keys(ds, &nl.mv_group_columns, &nl.mv_x_columns, &y_cols)
                        && let Some((y_slot, tokens)) = keys.get(idx)
                    {
                        let grp = tokens.join(" / ");
                        if y_cols.len() > 1
                            && let Some(&y_col) = y_cols.get(*y_slot)
                        {
                            let y_lbl = column_title_at(Some(ds), y_col);
                            return if grp.is_empty() { y_lbl } else { format!("{y_lbl} | {grp}") };
                        }
                        if !grp.is_empty() {
                            return grp;
                        }
                    }
                    return format!("Group {}", idx + 1);
                }
            }
            (
                AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { mv_group_column, mv_group_columns, .. }),
                TableArchetype::MultipleVariables(_),
            ) if mv_group_column.is_some() || !mv_group_columns.is_empty() => {
                return format!("Group {}", idx + 1);
            }
            (AnalysisKind::CompetingRisks(cr), TableArchetype::MultipleVariables(_)) if cr.group_column.is_some() => {
                return format!("Group {}", idx + 1);
            }
            _ => {}
        }
    }
    column_title_at(source_ds, idx)
}

pub(crate) fn p_format_label(fmt: PValueFormat) -> String {
    match fmt {
        PValueFormat::FourDecimal => String::from("0.0001 style (4 decimals)"),
        PValueFormat::Apa => String::from("APA style (3 decimals, no leading zero)"),
        PValueFormat::Nejm => String::from("NEJM style (3 decimals with leading zero)"),
        PValueFormat::Custom { decimals, scientific_below } => {
            let clamped_decimals = decimals.clamp_or_lo(1, 15);
            match scientific_below.filter(|v| v.is_finite() && *v > 0.0) {
                Some(thresh) => format!("custom ({clamped_decimals} decimals, scientific below {})", format_exact_float(thresh)),
                None => format!("custom ({clamped_decimals} decimals)"),
            }
        }
    }
}

pub(crate) fn format_stat_value(v: f64) -> String {
    let exact = format_exact_float(v);
    if !v.is_finite() || (v.fract() == 0.0 && v.abs() < 1e12) {
        return exact;
    }
    let clean = if v == 0.0 { 0.0 } else { v };
    if clean != 0.0 && (clean.abs() < 1e-4 || clean.abs() >= 1e7) {
        if exact.len() <= 12 { exact } else { format!("{clean:.6e}") }
    } else if exact.len() <= 10 {
        exact
    } else {
        format!("{clean:.6}")
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, LevelNumbering, MultipleVariablesTable,
        NonlinearFitSpec, ParameterRule, ParameterScope, ProjectDocument, ResultSheet, SheetId, TableArchetype, VariableRole,
    };

    use super::dataset_or_curve_label;
    use crate::{ReportFormat, generate_methods_report};

    #[test]
    fn f45_dataset_or_curve_label_preserves_multi_y_names_with_level_numbering() -> Result<(), Box<dyn std::error::Error>> {
        let mut mv = MultipleVariablesTable::new(4, 4)?;
        mv.variables[0].title = "Dose".into();
        mv.variables[1].title = "ResponseA".into();
        mv.variables[2].title = "ResponseB".into();
        mv.variables[3].title = "Genotype".into();
        mv.variables[3].lock_role(VariableRole::Categorical);
        for (r, g) in ["WT", "WT", "KO", "KO"].into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
            mv.variables[1].cells[r] = Cell::number(10.0 + r as f64);
            mv.variables[2].cells[r] = Cell::number(20.0 + r as f64);
            mv.variables[3].cells[r] = Cell::text(g);
        }
        let ds = DataSheet::new("mv-my", "MvMy", TableArchetype::MultipleVariables(mv))?;
        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.mv_x_columns = vec![0];
        nl.mv_y_columns = vec![1, 2];
        nl.mv_group_columns = vec![3];
        nl.parameter_contrasts =
            Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 2 }, ..Default::default() });
        nl.parameter_rules = vec![ParameterRule {
            name: "Slope".into(),
            scope: ParameterScope::PerDatasetConstant(vec![(0, 1.5), (2, 2.5)]),
            lower_bound: None,
            upper_bound: None,
            initial_override: None,
        }];
        let mut spec = AnalysisSpec::new("fit-my", "mv-my", AnalysisKind::NonlinearRegression(Box::new(nl)))?;
        spec.selected_data_sets = vec![0, 2];
        spec.level_numbering = vec![LevelNumbering {
            columns: vec![3],
            levels: vec![
                vec!["WT".into(), "__cb_y_0".into()],
                vec!["KO".into(), "__cb_y_0".into()],
                vec!["WT".into(), "__cb_y_1".into()],
                vec!["KO".into(), "__cb_y_1".into()],
            ],
        }];
        let rs = ResultSheet::new(spec)?;
        assert_eq!(dataset_or_curve_label(&rs, Some(&ds), 0), "ResponseA | WT");
        assert_eq!(dataset_or_curve_label(&rs, Some(&ds), 1), "ResponseA | KO");
        assert_eq!(dataset_or_curve_label(&rs, Some(&ds), 2), "ResponseB | WT");
        assert_eq!(dataset_or_curve_label(&rs, Some(&ds), 3), "ResponseB | KO");

        let mut doc = ProjectDocument::new("MultiYNumbering")?;
        doc.add_data_sheet(ds)?;
        doc.add_result_sheet(rs)?;
        let report = generate_methods_report(&doc, &SheetId::new("fit-my"), ReportFormat::PlainText)?;
        assert!(report.contains("Selected curves analyzed: ResponseA | WT, ResponseB | WT"), "{report}");
        assert!(report.contains("versus control ResponseB | WT"), "{report}");
        assert!(report.contains("ResponseA | WT = 1.5, ResponseB | WT = 2.5"), "{report}");
        Ok(())
    }
}
