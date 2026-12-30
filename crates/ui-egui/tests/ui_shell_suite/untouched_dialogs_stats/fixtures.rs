//! Rich multi-archetype [`ProjectDocument`] fixtures for `untouched_dialogs_stats`.

use curvebook_doc::{
    Cell, ColumnDesignHint, ColumnTable, ConstantValue, ContingencyTable, DataSheet, GroupedTable, InfoSheet, MultipleVariablesTable, NestedTable,
    PartsOfWholeTable, ProjectDocument, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, ThreeWayColumnGrouping, VariableRole, XColumnMode,
    XyTable,
};

pub(super) const DS_COL_UNPAIRED: &str = "col-unpaired";
pub(super) const DS_COL_PAIRED: &str = "col-paired";
pub(super) const DS_COL_PAIRED_2G: &str = "col-paired-2g";
pub(super) const DS_COL_SUMMARY_SD: &str = "col-summary-sd";
pub(super) const DS_COL_SUMMARY_SEM: &str = "col-summary-sem";
pub(super) const DS_COL_PVAL: &str = "col-pval";
pub(super) const DS_COL_ROC: &str = "col-roc";
pub(super) const DS_GRP_2X3: &str = "grp-2x3";
pub(super) const DS_GRP_3WAY: &str = "grp-3way";
pub(super) const DS_XY_MULTI: &str = "xy-multi";
pub(super) const DS_XY_REP: &str = "xy-rep";
pub(super) const DS_XY_SUMMARY_SD: &str = "xy-summary-sd";
pub(super) const DS_XY_DUP_DEMING: &str = "xy-dup-deming";
pub(super) const DS_XY_BIN: &str = "xy-bin";
pub(super) const DS_CONT_2X2: &str = "cont-2x2";
pub(super) const DS_CONT_3X3: &str = "cont-3x3";
pub(super) const DS_CONT_CMH: &str = "cont-cmh";
pub(super) const DS_POW_2: &str = "pow-2";
pub(super) const DS_POW_3: &str = "pow-3";
pub(super) const DS_SURV_3: &str = "surv-3";
pub(super) const DS_NESTED_3: &str = "nested-3";
pub(super) const DS_MV_RICH: &str = "mv-rich";
pub(super) const INFO_STUDY: &str = "info-study";
pub(super) const INFO_STUDY_2: &str = "info-study-2";

fn add_column_sheet(doc: &mut ProjectDocument, id: &str, title: &str, hint: ColumnDesignHint, cols: &[(&str, &[f64])]) -> Result<(), String> {
    let rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
    let mut tbl = ColumnTable::new(hint, cols.len(), rows).map_err(|e| e.to_string())?;
    for (ci, (col_title, vals)) in cols.iter().enumerate() {
        tbl.data_sets[ci].title = (*col_title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            tbl.data_sets[ci].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(tbl)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn add_column_summary_sheet(
    doc: &mut ProjectDocument,
    id: &str,
    title: &str,
    mode: SubcolumnMode,
    cols: &[(&str, f64, f64, f64)],
) -> Result<(), String> {
    let mut tbl = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, cols.len(), 2).map_err(|e| e.to_string())?;
    for (ci, &(col_title, mean, err_val, n)) in cols.iter().enumerate() {
        tbl.data_sets[ci].title = col_title.to_owned();
        tbl.data_sets[ci].cells[0][0] = Cell::number(mean);
        tbl.data_sets[ci].cells[0][1] = Cell::number(err_val);
        tbl.data_sets[ci].cells[0][2] = Cell::number(n);
    }
    doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(tbl)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

pub(super) fn build_all_stats_archetypes_doc() -> Result<ProjectDocument, String> {
    let mut doc = ProjectDocument::new("Untouched Stats Dialogs Guard").map_err(|e| e.to_string())?;

    // 1. Column tables: unpaired, paired (3-col & 2-col), summary SD/SEM, p-values, ROC.
    add_column_sheet(
        &mut doc,
        DS_COL_UNPAIRED,
        "Column Unpaired 3-Group",
        ColumnDesignHint::UnpairedReplicates,
        &[
            ("Control", &[10.2, 11.4, 9.8, 10.9, 11.1, 10.4, 9.5, 10.7]),
            ("Drug Low", &[13.8, 14.9, 13.1, 14.4, 15.2, 13.6, 14.1, 14.7]),
            ("Drug High", &[18.2, 19.6, 17.5, 18.9, 20.1, 18.4, 17.9, 19.3]),
        ],
    )?;
    add_column_sheet(
        &mut doc,
        DS_COL_PAIRED,
        "Column Paired 3-Timepoint",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[
            ("Baseline", &[8.4, 9.1, 10.2, 7.9, 9.5, 8.8, 10.6, 9.0]),
            ("Week 4", &[11.2, 12.6, 13.1, 10.8, 12.4, 11.9, 13.8, 12.1]),
            ("Week 8", &[14.5, 16.2, 17.0, 13.9, 15.8, 15.1, 17.4, 15.6]),
        ],
    )?;
    add_column_sheet(
        &mut doc,
        DS_COL_PAIRED_2G,
        "Column Paired 2-Group",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Pre", &[12.1, 13.4, 11.8, 14.2, 12.9, 13.7, 11.5, 12.6]), ("Post", &[15.6, 17.1, 14.9, 18.5, 16.2, 17.8, 14.4, 16.0])],
    )?;
    add_column_summary_sheet(
        &mut doc,
        DS_COL_SUMMARY_SD,
        "Column Pre-Summarized Mean SD N",
        SubcolumnMode::MeanSdN,
        &[("Vehicle", 10.5, 1.45, 8.0), ("Dose 1", 14.8, 1.92, 8.0), ("Dose 2", 19.3, 2.35, 9.0)],
    )?;
    add_column_summary_sheet(
        &mut doc,
        DS_COL_SUMMARY_SEM,
        "Column Pre-Summarized Mean SEM N",
        SubcolumnMode::MeanSemN,
        &[("Vehicle", 10.5, 0.52, 8.0), ("Dose 1", 14.8, 0.68, 8.0), ("Dose 2", 19.3, 0.78, 9.0)],
    )?;
    add_column_sheet(
        &mut doc,
        DS_COL_PVAL,
        "Stack of P Values",
        ColumnDesignHint::UnpairedReplicates,
        &[("Raw P A", &[0.0008, 0.007, 0.024, 0.061, 0.14, 0.38, 0.72]), ("Raw P B", &[0.002, 0.015, 0.049, 0.11, 0.28, 0.55, 0.89])],
    )?;
    add_column_sheet(
        &mut doc,
        DS_COL_ROC,
        "ROC Controls vs Cases",
        ColumnDesignHint::UnpairedReplicates,
        &[("Healthy", &[1.2, 2.5, 3.1, 4.0, 4.8, 5.2, 6.1, 6.9, 7.4, 8.2]), ("Diseased", &[5.8, 7.1, 8.4, 9.2, 10.5, 11.3, 12.7, 13.8, 15.1, 16.4])],
    )?;

    // 2. Grouped tables: 2x3 raw replicates, 3-way (2x2x2), summary SD/N & SEM/N.
    {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).map_err(|e| e.to_string())?;
        grp.row_factor_title = String::from("Time");
        grp.column_factor_title = String::from("Treatment");
        grp.row_titles = vec![String::from("Early"), String::from("Late")];
        let titles = ["Vehicle", "Compound A", "Compound B"];
        for (c, title) in titles.iter().enumerate() {
            grp.data_sets[c].title = (*title).to_owned();
            for r in 0..2 {
                for (rep, cell) in grp.data_sets[c].cells[r].iter_mut().enumerate() {
                    let v = 10.0 + (r as f64) * 5.2 + (c as f64) * 3.7 + (rep as f64) * 0.65 + ((r * c + rep) as f64) * 0.21;
                    *cell = Cell::number(v);
                }
            }
        }
        doc.add_data_sheet(DataSheet::new(DS_GRP_2X3, "Grouped 2x3 Raw", TableArchetype::Grouped(grp)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut grp3 = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 2).map_err(|e| e.to_string())?;
        grp3.row_factor_title = String::from("Phase");
        grp3.column_factor_title = String::from("Genotype x Drug");
        grp3.row_titles = vec![String::from("Rest"), String::from("Stress")];
        grp3.three_way_grouping = Some(ThreeWayColumnGrouping {
            factor_1_name: String::from("Genotype"),
            factor_1_levels: [String::from("WT"), String::from("KO")],
            factor_2_name: String::from("Drug"),
            factor_2_levels: [String::from("Saline"), String::from("Active")],
        });
        let titles = ["WT:Saline", "WT:Active", "KO:Saline", "KO:Active"];
        for (c, title) in titles.iter().enumerate() {
            grp3.data_sets[c].title = (*title).to_owned();
            for r in 0..2 {
                for (rep, cell) in grp3.data_sets[c].cells[r].iter_mut().enumerate() {
                    let v = 12.0 + (r as f64) * 4.5 + (c as f64) * 2.8 + (rep as f64) * 0.9 + ((r + c * rep) as f64) * 0.17;
                    *cell = Cell::number(v);
                }
            }
        }
        doc.add_data_sheet(DataSheet::new(DS_GRP_3WAY, "Grouped 3-Way 2x2x2", TableArchetype::Grouped(grp3)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 3. XY tables: multi-series, replicated Y, pre-summarized MeanSdN, duplicate X&Y (Deming), binary outcome.
    {
        let mut xy = XyTable::new(SubcolumnMode::Single, 3, 10).map_err(|e| e.to_string())?;
        xy.x_title = String::from("Time (min)");
        for (c, t) in ["Series A", "Series B", "Series C"].iter().enumerate() {
            xy.data_sets[c].title = (*t).to_owned();
        }
        for r in 0..10 {
            let x = 1.0 + (r as f64) * 3.0;
            xy.x_cells[r][0] = Cell::number(x);
            xy.data_sets[0].cells[r][0] = Cell::number(4.0 + 1.8 * x + (r % 3) as f64 * 0.7);
            xy.data_sets[1].cells[r][0] = Cell::number(6.5 + 2.2 * x - (r % 2) as f64 * 0.6);
            xy.data_sets[2].cells[r][0] = Cell::number(2.5 + 1.4 * x + (r % 4) as f64 * 0.5);
        }
        doc.add_data_sheet(DataSheet::new(DS_XY_MULTI, "XY Multi-Series", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 8).map_err(|e| e.to_string())?;
        xy_rep.x_title = String::from("Hour");
        xy_rep.data_sets[0].title = String::from("Placebo");
        xy_rep.data_sets[1].title = String::from("Drug");
        let curve_a = [2.0, 9.5, 16.0, 14.0, 10.5, 7.0, 4.5, 2.5];
        let curve_b = [2.2, 13.0, 22.5, 20.0, 15.2, 10.1, 6.2, 3.1];
        for r in 0..8 {
            xy_rep.x_cells[r][0] = Cell::number((r as f64) * 2.0);
            for rep in 0..3 {
                let offset = (rep as f64 - 1.0) * 0.6;
                xy_rep.data_sets[0].cells[r][rep] = Cell::number(curve_a[r] + offset);
                xy_rep.data_sets[1].cells[r][rep] = Cell::number(curve_b[r] + offset * 1.2);
            }
        }
        doc.add_data_sheet(DataSheet::new(DS_XY_REP, "XY Replicated Kinetics", TableArchetype::Xy(xy_rep)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut xy_sd = XyTable::new(SubcolumnMode::MeanSdN, 1, 6).map_err(|e| e.to_string())?;
        xy_sd.x_title = String::from("Conc");
        xy_sd.data_sets[0].title = String::from("Signal (Mean/SD/N)");
        for r in 0..6 {
            let x = 1.0 + (r as f64) * 2.0;
            xy_sd.x_cells[r][0] = Cell::number(x);
            xy_sd.data_sets[0].cells[r][0] = Cell::number(3.0 + 2.4 * x);
            xy_sd.data_sets[0].cells[r][1] = Cell::number(0.8 + (r as f64) * 0.15);
            xy_sd.data_sets[0].cells[r][2] = Cell::number(6.0);
        }
        doc.add_data_sheet(DataSheet::new(DS_XY_SUMMARY_SD, "XY Mean SD N", TableArchetype::Xy(xy_sd)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut xy_dup =
            XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::RawReplicates(2), 1, 8)
                .map_err(|e| e.to_string())?;
        xy_dup.x_title = String::from("Ref Assay");
        xy_dup.data_sets[0].title = String::from("New Assay");
        for r in 0..8 {
            let base = 5.0 + (r as f64) * 4.0;
            xy_dup.x_cells[r][0] = Cell::number(base - 0.15);
            xy_dup.x_cells[r][1] = Cell::number(base + 0.18);
            xy_dup.data_sets[0].cells[r][0] = Cell::number(1.2 + 1.05 * base - 0.22);
            xy_dup.data_sets[0].cells[r][1] = Cell::number(1.2 + 1.05 * base + 0.25);
        }
        doc.add_data_sheet(DataSheet::new(DS_XY_DUP_DEMING, "XY Duplicate Deming", TableArchetype::Xy(xy_dup)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut xy_bin = XyTable::new(SubcolumnMode::Single, 2, 10).map_err(|e| e.to_string())?;
        xy_bin.x_title = String::from("Dose");
        xy_bin.data_sets[0].title = String::from("Response A");
        xy_bin.data_sets[1].title = String::from("Response B");
        let y0 = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let y1 = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0];
        for r in 0..10 {
            xy_bin.x_cells[r][0] = Cell::number(1.0 + (r as f64));
            xy_bin.data_sets[0].cells[r][0] = Cell::number(y0[r]);
            xy_bin.data_sets[1].cells[r][0] = Cell::number(y1[r]);
        }
        doc.add_data_sheet(DataSheet::new(DS_XY_BIN, "XY Binary Logistic", TableArchetype::Xy(xy_bin)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 4. Contingency tables: 2x2, 3x3 square, 4-col stratified CMH.
    {
        let mut c2 = ContingencyTable::new(2, 2).map_err(|e| e.to_string())?;
        c2.row_titles = vec![String::from("Exposed"), String::from("Unexposed")];
        c2.data_sets[0].title = String::from("Event");
        c2.data_sets[1].title = String::from("No Event");
        c2.data_sets[0].cells[0][0] = Cell::number(22.0);
        c2.data_sets[1].cells[0][0] = Cell::number(8.0);
        c2.data_sets[0].cells[1][0] = Cell::number(7.0);
        c2.data_sets[1].cells[1][0] = Cell::number(23.0);
        doc.add_data_sheet(DataSheet::new(DS_CONT_2X2, "Contingency 2x2", TableArchetype::Contingency(c2)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut c3 = ContingencyTable::new(3, 3).map_err(|e| e.to_string())?;
        c3.row_titles = vec![String::from("Low"), String::from("Mid"), String::from("High")];
        let vals = [[18.0, 4.0, 2.0], [3.0, 15.0, 5.0], [1.0, 4.0, 19.0]];
        for (c, title) in ["Low", "Mid", "High"].iter().enumerate() {
            c3.data_sets[c].title = (*title).to_owned();
            for r in 0..3 {
                c3.data_sets[c].cells[r][0] = Cell::number(vals[r][c]);
            }
        }
        doc.add_data_sheet(DataSheet::new(DS_CONT_3X3, "Contingency 3x3", TableArchetype::Contingency(c3)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut cmh = ContingencyTable::new(4, 3).map_err(|e| e.to_string())?;
        cmh.row_titles = vec![String::from("Center 1"), String::from("Center 2"), String::from("Center 3")];
        let strata = [[14.0, 6.0, 5.0, 15.0], [18.0, 9.0, 7.0, 16.0], [12.0, 8.0, 4.0, 14.0]];
        for (c, title) in ["a", "b", "c", "d"].iter().enumerate() {
            cmh.data_sets[c].title = (*title).to_owned();
            for r in 0..3 {
                cmh.data_sets[c].cells[r][0] = Cell::number(strata[r][c]);
            }
        }
        doc.add_data_sheet(DataSheet::new(DS_CONT_CMH, "Contingency CMH Strata", TableArchetype::Contingency(cmh)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 5. PartsOfWhole tables (2-category for ExactBinomial, 3-category for GOF).
    {
        let mut pow2 = PartsOfWholeTable::new(1, 2).map_err(|e| e.to_string())?;
        pow2.slice_labels = vec![String::from("Success"), String::from("Failure")];
        pow2.data_sets[0].title = String::from("Outcome");
        pow2.data_sets[0].cells[0][0] = Cell::number(28.0);
        pow2.data_sets[0].cells[1][0] = Cell::number(12.0);
        doc.add_data_sheet(DataSheet::new(DS_POW_2, "Parts Of Whole Binary", TableArchetype::PartsOfWhole(pow2)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    {
        let mut pow = PartsOfWholeTable::new(1, 3).map_err(|e| e.to_string())?;
        pow.slice_labels = vec![String::from("Alpha"), String::from("Beta"), String::from("Gamma")];
        pow.data_sets[0].title = String::from("Observed");
        for (r, v) in [32.0, 46.0, 22.0].into_iter().enumerate() {
            pow.data_sets[0].cells[r][0] = Cell::number(v);
        }
        doc.add_data_sheet(DataSheet::new(DS_POW_3, "Parts Of Whole", TableArchetype::PartsOfWhole(pow)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 6. Survival table (3 cohorts x 12 rows).
    {
        let mut surv = SurvivalTable::new(3, 12).map_err(|e| e.to_string())?;
        surv.time_title = String::from("Months");
        for (c, title) in ["Placebo", "Low Dose", "High Dose"].iter().enumerate() {
            surv.cohorts[c].title = (*title).to_owned();
        }
        let times = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 15.0, 18.0, 21.0, 24.0, 28.0, 32.0];
        let c0 = [1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0];
        let c1 = [0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0];
        let c2 = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0];
        for r in 0..12 {
            surv.times[r] = Cell::number(times[r]);
            surv.cohorts[0].cells[r][0] = Cell::number(c0[r]);
            surv.cohorts[1].cells[r][0] = Cell::number(c1[r]);
            surv.cohorts[2].cells[r][0] = Cell::number(c2[r]);
        }
        doc.add_data_sheet(DataSheet::new(DS_SURV_3, "Survival 3-Cohort", TableArchetype::Survival(surv)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 7. Nested table (3 groups x 3 biological units x 4 technical replicates).
    {
        let mut nested = NestedTable::new(3, 3, 4).map_err(|e| e.to_string())?;
        for (g, title) in ["Control", "Low", "High"].iter().enumerate() {
            nested.groups[g].title = (*title).to_owned();
            for r in 0..4 {
                for (u, cell) in nested.groups[g].cells[r].iter_mut().enumerate() {
                    let v = 10.0 + (g as f64) * 5.0 + (u as f64) * 1.3 + (r as f64) * 0.4;
                    *cell = Cell::number(v);
                }
            }
        }
        doc.add_data_sheet(DataSheet::new(DS_NESTED_3, "Nested 3-Group", TableArchetype::Nested(nested)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 8. Rich MultipleVariables table (12 columns x 18 rows) supporting GLM, Cox, KM, ANCOVA,
    // MANOVA, Factorial MV, TwoGroup MV, OneWay MV, PCA/PCR, Correlation, Clustering, Imputation,
    // CompetingRisks, and CMH.
    {
        let cols: &[(&str, VariableRole)] = &[
            ("Y", VariableRole::Continuous),           // 0
            ("Group3", VariableRole::Categorical),     // 1: Ctrl, Low, High
            ("Cov1", VariableRole::Continuous),        // 2
            ("Time", VariableRole::Continuous),        // 3
            ("EventBin", VariableRole::Continuous),    // 4: 0 or 1
            ("Stratum", VariableRole::Categorical),    // 5: S1, S2
            ("Arm2", VariableRole::Categorical),       // 6: Placebo, Drug
            ("Y2", VariableRole::Continuous),          // 7
            ("Count", VariableRole::Continuous),       // 8: positive integer counts
            ("CrStatus", VariableRole::Continuous),    // 9: 0, 1, 2
            ("Outcome2", VariableRole::Categorical),   // 10: No, Yes
            ("WithMissing", VariableRole::Continuous), // 11: numbers + empty cells
        ];
        let rows = 18usize;
        let mut mv = MultipleVariablesTable::new(cols.len(), rows).map_err(|e| e.to_string())?;
        for (idx, &(name, role)) in cols.iter().enumerate() {
            mv.variables[idx].title = name.to_owned();
            mv.variables[idx].role = role;
            mv.variables[idx].role_inferred = false;
        }
        let g3 = ["Ctrl", "Low", "High"];
        let event_bin = [0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
        let cr_status = [1.0, 2.0, 0.0, 1.0, 1.0, 2.0, 0.0, 1.0, 2.0, 1.0, 0.0, 2.0, 1.0, 0.0, 2.0, 1.0, 2.0, 0.0];
        let counts = [2.0, 4.0, 3.0, 6.0, 5.0, 3.0, 8.0, 4.0, 7.0, 9.0, 5.0, 6.0, 11.0, 7.0, 8.0, 12.0, 9.0, 10.0];
        for r in 0..rows {
            let rf = r as f64;
            let cov = 1.5 + ((r * 7) % 11) as f64 * 0.65;
            let y = 10.0 + (r % 3) as f64 * 4.2 + cov * 1.15 + ((r * 5) % 4) as f64 * 0.4;
            let y2 = 5.0 + (r % 3) as f64 * 2.7 - cov * 0.45 + ((r * 3) % 5) as f64 * 0.8;
            mv.variables[0].cells[r] = Cell::number(y);
            mv.variables[1].cells[r] = Cell::text(g3[r % 3]);
            mv.variables[2].cells[r] = Cell::number(cov);
            mv.variables[3].cells[r] = Cell::number(3.0 + rf * 1.8);
            mv.variables[4].cells[r] = Cell::number(event_bin[r]);
            mv.variables[5].cells[r] = Cell::text(if r % 2 == 0 { "S1" } else { "S2" });
            mv.variables[6].cells[r] = Cell::text(if r < 9 { "Placebo" } else { "Drug" });
            mv.variables[7].cells[r] = Cell::number(y2);
            mv.variables[8].cells[r] = Cell::number(counts[r]);
            mv.variables[9].cells[r] = Cell::number(cr_status[r]);
            mv.variables[10].cells[r] = Cell::text(if (r % 3 != 0) ^ (r >= 9) { "Yes" } else { "No" });
            mv.variables[11].cells[r] = if r % 5 == 2 { Cell::empty() } else { Cell::number(y * 0.5 + 2.0 + (r % 4) as f64 * 0.3) };
        }
        doc.add_data_sheet(DataSheet::new(DS_MV_RICH, "Clinical MV Rich", TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }

    // 9. InfoSheets for PowerAnalysisSpec info_sheet_id linkage (2 sheets to verify non-first ID preservation).
    {
        let mut info = InfoSheet::new_preseeded(INFO_STUDY, "Study Parameters").map_err(|e| e.to_string())?;
        info.set_constant("PriorEffect", ConstantValue::Number(0.65), None).map_err(|e| e.to_string())?;
        doc.add_info_sheet(info).map_err(|e| e.to_string())?;

        let mut info2 = InfoSheet::new_preseeded(INFO_STUDY_2, "Secondary Cohort").map_err(|e| e.to_string())?;
        info2.set_constant("PriorEffect", ConstantValue::Number(0.45), None).map_err(|e| e.to_string())?;
        doc.add_info_sheet(info2).map_err(|e| e.to_string())?;
    }

    doc.active_sheet_id = Some(SheetId::new(DS_COL_UNPAIRED));
    Ok(doc)
}
