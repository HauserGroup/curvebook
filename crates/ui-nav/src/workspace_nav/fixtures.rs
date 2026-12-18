//! Clean-room built-in tutorial / sample dataset descriptors and builders.

use super::{
    Cell, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DocError, GroupedTable, MultipleVariablesTable, NestedTable, PartsOfWholeTable,
    SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TableCreationDraft, TableKind, XyTable,
};

/// Curated self-guided tutorial / sample dataset descriptor (`docs/evidence/user-interface.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleFixtureDescriptor {
    pub id: &'static str,
    pub title: &'static str,
    pub kind: TableKind,
    pub summary: &'static str,
    pub row_count: usize,
    pub column_count: usize,
    pub replicates: usize,
}

/// Built-in clean-room tutorial datasets spanning all eight scientific table archetypes.
pub const SAMPLE_FIXTURES: &[SampleFixtureDescriptor] = &[
    SampleFixtureDescriptor {
        id: "dose-response-4pl",
        title: "Ligand Dose-Response Inhibition",
        kind: TableKind::Xy,
        summary: "Log concentration vs. normalized fluorescence with 3 replicates per point.",
        row_count: 6,
        column_count: 2,
        replicates: 3,
    },
    SampleFixtureDescriptor {
        id: "unpaired-treatment-groups",
        title: "Three-Arm Treatment Screen",
        kind: TableKind::Column,
        summary: "Vehicle, Compound A, and Compound B unpaired replicate measurements.",
        row_count: 5,
        column_count: 3,
        replicates: 1,
    },
    SampleFixtureDescriptor {
        id: "paired-baseline-treatment",
        title: "Before vs. After Subject Cohort",
        kind: TableKind::Column,
        summary: "Matched subject measurements before and after dosing with expanded row labels.",
        row_count: 5,
        column_count: 2,
        replicates: 1,
    },
    SampleFixtureDescriptor {
        id: "two-way-time-treatment",
        title: "Time-Course Two-Factor Assay",
        kind: TableKind::Grouped,
        summary: "Wildtype vs. Mutant measured across 3 time points with 3 replicates.",
        row_count: 3,
        column_count: 2,
        replicates: 3,
    },
    SampleFixtureDescriptor {
        id: "contingency-2x2",
        title: "Responder Cross-Tabulation",
        kind: TableKind::Contingency,
        summary: "2x2 integer event counts comparing Placebo vs. Treated cohorts.",
        row_count: 2,
        column_count: 2,
        replicates: 1,
    },
    SampleFixtureDescriptor {
        id: "kaplan-meier-cohorts",
        title: "Time-to-Event Cohort Survival",
        kind: TableKind::Survival,
        summary: "Elapsed days with event (1) and censored (0) indicators for two cohorts.",
        row_count: 6,
        column_count: 2,
        replicates: 1,
    },
    SampleFixtureDescriptor {
        id: "cell-cycle-fractions",
        title: "Cell-Cycle Phase Distribution",
        kind: TableKind::PartsOfWhole,
        summary: "Percentage breakdown of G0/G1, S, G2/M, and Sub-G1 populations.",
        row_count: 4,
        column_count: 1,
        replicates: 1,
    },
    SampleFixtureDescriptor {
        id: "clinical-biomarker-cohort",
        title: "Multivariate Biomarker Cohort",
        kind: TableKind::MultipleVariables,
        summary: "Tidy table mixing Continuous, Categorical, and Calculated BMI variables.",
        row_count: 6,
        column_count: 4,
        replicates: 1,
    },
    SampleFixtureDescriptor {
        id: "nested-animal-replicates",
        title: "Nested Animal & Technical Replicates",
        kind: TableKind::Nested,
        summary: "Control vs. Treated groups with 3 biological subjects and 4 technical reads each.",
        row_count: 4,
        column_count: 2,
        replicates: 3,
    },
];

/// Return concise, original clean-room scientific usage guidance for built-in tutorial sample `fixture_id`.
#[must_use]
pub fn sample_fixture_instructional_note(fixture_id: &str) -> Option<&'static str> {
    match fixture_id {
        "dose-response-4pl" => Some(
            "Log[Inhibitor] (M) vs. normalized response in triplicate.\nSuggested next step: Run Analyze > Nonlinear Regression (4PL inhibition) to estimate LogIC50 and Hill slope for Control vs. Mutant.",
        ),
        "unpaired-treatment-groups" => Some(
            "Three independent treatment arms with unpaired replicates.\nSuggested next step: Run Analyze > One-Way ANOVA with Dunnett or Tukey multiple comparisons to test arm differences.",
        ),
        "paired-baseline-treatment" => Some(
            "Matched subject measurements recorded before and after dosing.\nSuggested next step: Run Analyze > Paired t-test or Wilcoxon matched-pairs test to evaluate within-subject change.",
        ),
        "two-way-time-treatment" => Some(
            "Two-factor design crossing Time (h) with Genotype in triplicate.\nSuggested next step: Run Analyze > Two-Way ANOVA to test main effects and the Time x Genotype interaction.",
        ),
        "contingency-2x2" => Some(
            "2x2 integer outcome counts comparing Placebo and Active cohorts.\nSuggested next step: Run Analyze > Contingency (Fisher's exact or chi-square) to compute odds ratio and risk difference.",
        ),
        "kaplan-meier-cohorts" => Some(
            "Elapsed follow-up times coded 1 = event and 0 = censored across two cohorts.\nSuggested next step: Run Analyze > Survival (Kaplan-Meier) with log-rank testing to compare cohort survival curves.",
        ),
        "cell-cycle-fractions" => Some(
            "Single-series phase percentages summing to 100% of the measured population.\nSuggested next step: Inspect proportions in the linked graph or compare observed shares against expected fractions.",
        ),
        "clinical-biomarker-cohort" => Some(
            "Tidy cohort table mixing categorical, continuous, and formula-derived BMI columns.\nSuggested next step: Edit Body Mass or Height_m to watch BMI recalculate, or run Analyze > Multiple Regression.",
        ),
        "nested-animal-replicates" => Some(
            "Subcolumns represent biological subjects and stacked rows hold technical reads.\nSuggested next step: Run Analyze > Nested t-test to partition biological variance from technical variability.",
        ),
        _ => None,
    }
}

/// Instantiate one of [`SAMPLE_FIXTURES`] as a populated clean-room [`DataSheet`].
pub fn instantiate_sample_fixture(fixture_id: &str, sheet_id: impl Into<SheetId>) -> Result<DataSheet, DocError> {
    let sheet_id = sheet_id.into();
    let Some(meta) = SAMPLE_FIXTURES.iter().find(|f| f.id == fixture_id) else {
        return Err(DocError::SheetNotFound { sheet_id: SheetId::new(fixture_id) });
    };
    let mut sheet = match meta.id {
        "dose-response-4pl" => build_dose_response_fixture(sheet_id, meta.title)?,
        "unpaired-treatment-groups" => build_unpaired_column_fixture(sheet_id, meta.title)?,
        "paired-baseline-treatment" => build_paired_column_fixture(sheet_id, meta.title)?,
        "two-way-time-treatment" => build_grouped_fixture(sheet_id, meta.title)?,
        "contingency-2x2" => build_contingency_fixture(sheet_id, meta.title)?,
        "kaplan-meier-cohorts" => build_survival_fixture(sheet_id, meta.title)?,
        "cell-cycle-fractions" => build_parts_of_whole_fixture(sheet_id, meta.title)?,
        "clinical-biomarker-cohort" => build_multivar_fixture(sheet_id, meta.title)?,
        "nested-animal-replicates" => build_nested_fixture(sheet_id, meta.title)?,
        _ => DataSheet::new(sheet_id, meta.title, TableCreationDraft::for_kind(meta.kind).build_archetype()?)?,
    };
    sheet.floating_notes.clear();
    Ok(sheet)
}

// ============================================================================
// Clean-room built-in tutorial dataset builders
// ============================================================================

fn set_cell(cells: &mut [Vec<Cell>], row: usize, col: usize, val: f64) -> Result<(), DocError> {
    let cell = cells.get_mut(row).and_then(|r| r.get_mut(col)).ok_or_else(|| DocError::SheetNotFound { sheet_id: SheetId::new("fixture-cell") })?;
    *cell = Cell::number(val);
    Ok(())
}

fn build_dose_response_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 6)?;
    xy.x_title = String::from("Log [Inhibitor] (M)");
    let xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let ys_ctrl = [[99.0, 97.5, 101.2], [93.0, 95.2, 91.8], [72.0, 74.5, 70.1], [31.0, 29.4, 33.2], [8.5, 9.2, 7.8], [2.1, 1.9, 2.5]];
    let ys_mut = [[100.0, 98.0, 101.0], [97.0, 96.5, 98.1], [86.0, 88.2, 84.5], [58.0, 55.3, 60.4], [24.0, 22.8, 25.1], [6.0, 5.8, 6.4]];
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
    }
    if let [ds0, ds1, ..] = xy.data_sets.as_mut_slice() {
        ds0.title = String::from("Control");
        ds1.title = String::from("Mutant");
        for r in 0..xs.len() {
            for (s, (&vc, &vm)) in ys_ctrl.get(r).into_iter().flatten().zip(ys_mut.get(r).into_iter().flatten()).enumerate() {
                set_cell(&mut ds0.cells, r, s, vc)?;
                set_cell(&mut ds1.cells, r, s, vm)?;
            }
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::Xy(xy))
}

fn build_unpaired_column_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5)?;
    let titles = ["Vehicle", "Compound A", "Compound B"];
    let vals = [[12.1, 13.4, 11.8, 12.9, 12.5], [18.2, 19.1, 17.5, 18.8, 19.4], [24.0, 25.3, 23.6, 24.8, 25.1]];
    for (c, (&name, series)) in titles.iter().zip(vals.iter()).enumerate() {
        if let Some(ds) = col.data_sets.get_mut(c) {
            ds.title = String::from(name);
            for (r, &v) in series.iter().enumerate() {
                set_cell(&mut ds.cells, r, 0, v)?;
            }
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::Column(col))
}

fn build_paired_column_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5)?;
    let before = [102.0, 98.5, 110.2, 95.0, 104.3];
    let after = [88.4, 84.0, 92.1, 82.5, 89.0];
    if let [ds0, ds1, ..] = col.data_sets.as_mut_slice() {
        ds0.title = String::from("Baseline");
        ds1.title = String::from("Post-Dose");
        for (r, (&b, &a)) in before.iter().zip(after.iter()).enumerate() {
            if let Some(rt) = col.row_titles.get_mut(r) {
                *rt = format!("Subject {}", r + 1);
            }
            set_cell(&mut ds0.cells, r, 0, b)?;
            set_cell(&mut ds1.cells, r, 0, a)?;
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::Column(col))
}

fn build_grouped_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3)?;
    grp.row_factor_title = String::from("Time (h)");
    grp.column_factor_title = String::from("Genotype");
    grp.row_titles = vec![String::from("0 h"), String::from("4 h"), String::from("24 h")];
    if let [ds0, ds1, ..] = grp.data_sets.as_mut_slice() {
        ds0.title = String::from("Wildtype");
        ds1.title = String::from("Knockout");
        for r in 0..3 {
            for s in 0..3 {
                set_cell(&mut ds0.cells, r, s, 10.0 + (r as f64) * 5.0 + (s as f64) * 0.4)?;
                set_cell(&mut ds1.cells, r, s, 10.0 + (r as f64) * 2.5 + (s as f64) * 0.5)?;
            }
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::Grouped(grp))
}

fn build_contingency_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.row_titles = vec![String::from("Responder"), String::from("Non-Responder")];
    if let [ds0, ds1, ..] = cont.data_sets.as_mut_slice() {
        ds0.title = String::from("Placebo");
        ds1.title = String::from("Active");
        set_cell(&mut ds0.cells, 0, 0, 14.0)?;
        set_cell(&mut ds0.cells, 1, 0, 36.0)?;
        set_cell(&mut ds1.cells, 0, 0, 31.0)?;
        set_cell(&mut ds1.cells, 1, 0, 19.0)?;
    }
    DataSheet::new(sheet_id, title, TableArchetype::Contingency(cont))
}

fn build_survival_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut surv = SurvivalTable::new(2, 6)?;
    let times = [12.0, 18.0, 24.0, 30.0, 36.0, 48.0];
    let c0 = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0];
    let c1 = [0.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    if let [coh0, coh1, ..] = surv.cohorts.as_mut_slice() {
        coh0.title = String::from("Standard Care");
        coh1.title = String::from("Experimental");
        for (r, ((&t, &v0), &v1)) in times.iter().zip(c0.iter()).zip(c1.iter()).enumerate() {
            if let Some(cell) = surv.times.get_mut(r) {
                *cell = Cell::number(t);
            }
            set_cell(&mut coh0.cells, r, 0, v0)?;
            set_cell(&mut coh1.cells, r, 0, v1)?;
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::Survival(surv))
}

fn build_parts_of_whole_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut pow = PartsOfWholeTable::new(1, 4)?;
    pow.slice_labels = vec![String::from("G0/G1"), String::from("S"), String::from("G2/M"), String::from("Sub-G1")];
    if let Some(ds0) = pow.data_sets.first_mut() {
        ds0.title = String::from("Population %");
        for (r, &v) in [54.2, 24.8, 17.5, 3.5].iter().enumerate() {
            set_cell(&mut ds0.cells, r, 0, v)?;
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::PartsOfWhole(pow))
}

fn build_multivar_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut mv = MultipleVariablesTable::new(4, 6)?;
    let cohorts = ["Control", "Control", "Treated", "Treated", "Control", "Treated"];
    let masses = [68.0, 74.5, 81.2, 65.0, 72.0, 79.4];
    let heights = [1.72, 1.78, 1.80, 1.66, 1.75, 1.82];
    if let [v0, v1, v2, v3, ..] = mv.variables.as_mut_slice() {
        v0.title = String::from("Cohort");
        v1.title = String::from("Body Mass");
        v2.title = String::from("Height_m");
        v3.title = String::from("BMI");
        for r in 0..6 {
            if let (Some(c0), Some(c1), Some(c2), Some(c3)) = (v0.cells.get_mut(r), v1.cells.get_mut(r), v2.cells.get_mut(r), v3.cells.get_mut(r))
                && let (Some(&cohort), Some(&mass), Some(&height)) = (cohorts.get(r), masses.get(r), heights.get(r))
            {
                *c0 = Cell::text(cohort);
                *c1 = Cell::number(mass);
                *c2 = Cell::number(height);
                *c3 = Cell::number(mass / (height * height));
            }
        }
        v0.refresh_inferred_role();
        v1.refresh_inferred_role();
        v2.refresh_inferred_role();
        v3.set_calculated_formula("= [Body Mass] / ([Height_m]^2)");
    }
    DataSheet::new(sheet_id, title, TableArchetype::MultipleVariables(mv))
}

fn build_nested_fixture(sheet_id: SheetId, title: &str) -> Result<DataSheet, DocError> {
    let mut nested = NestedTable::new(2, 3, 4)?;
    if let [g0, g1, ..] = nested.groups.as_mut_slice() {
        g0.title = String::from("Control");
        g0.subcolumn_titles = vec![String::from("Ctrl:1"), String::from("Ctrl:2"), String::from("Ctrl:3")];
        g1.title = String::from("Treated");
        g1.subcolumn_titles = vec![String::from("Trt:1"), String::from("Trt:2"), String::from("Trt:3")];
        for r in 0..4 {
            for u in 0..3 {
                set_cell(&mut g0.cells, r, u, 20.0 + (u as f64) * 1.5 + (r as f64) * 0.3)?;
                set_cell(&mut g1.cells, r, u, 31.0 + (u as f64) * 1.2 + (r as f64) * 0.4)?;
            }
        }
    }
    DataSheet::new(sheet_id, title, TableArchetype::Nested(nested))
}
