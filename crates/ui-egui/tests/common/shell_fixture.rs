//! Reusable shell test fixture builder, driver presets, offscreen frame-settle helpers,
//! and dialog/widget interaction utilities for `curvebook-ui-egui` integration suites.
#![forbid(unsafe_code)]
#![allow(dead_code, unused_imports, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ColumnDesignHint, ColumnTable, ConstantValue, ContingencyTable, DataSheet, GraphKind, GraphSheet,
    GroupedTable, InfoConstant, InfoSheet, LayoutSheet, LayoutSpec, MultipleVariablesTable, NestedTable, PartsOfWholeTable, ProjectDocument,
    ResultSheet, SequenceProgression, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, VariableRole, XColumnMode, XyTable,
};
use curvebook_engine::Session;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver;
use curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame;
use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;
use curvebook_ui_egui::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::grid_view::ImportOriginKind;
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use curvebook_ui_egui::theme::{UiThemeMode, UiThemeSpec};
use egui::{Key, Modifiers, Pos2, Rect, Vec2};
use serde_json::{Value, json};

use super::{
    ShellTestState, TestRes, commit_shell_intents, ensure, fill_col_values, make_default_driver, make_shell_driver, make_shell_driver_with_state,
    sync_app_to_driver, widget_center,
};

/// Fluent test-project and shell-driver fixture builder covering all 8 CurveBook table archetypes
/// (`Xy`, `Column`, `Grouped`, `Contingency`, `Survival`, `PartsOfWhole`, `MultipleVariables`,
/// `Nested`) plus `InfoSheet`, `ResultSheet`, `GraphSheet`, and `LayoutSheet` sheets.
#[derive(Debug, Clone)]
pub struct ShellFixture {
    doc: ProjectDocument,
}

impl ShellFixture {
    /// Start an empty fixture with the given project title.
    #[must_use]
    pub fn new(title: &str) -> Self {
        Self { doc: ProjectDocument::new(title).expect("project document") }
    }

    /// Start an empty fixture from [`ProjectDocument::default`].
    #[must_use]
    pub fn default_project() -> Self {
        Self { doc: ProjectDocument::default() }
    }

    /// Wrap an existing [`ProjectDocument`].
    #[must_use]
    pub fn from_doc(doc: ProjectDocument) -> Self {
        Self { doc }
    }

    /// Build a rich project containing all 8 table archetypes (`ds-xy`, `ds-col`, `ds-grp`,
    /// `ds-cont`, `ds-surv`, `ds-pow`, `ds-mv`, `ds-nest`), a generated-sequence XY sheet
    /// (`ds-xy-seq`), and a preseeded Info sheet (`info-1`), with `ds-xy` selected.
    #[must_use]
    pub fn all_eight_archetypes() -> Self {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(2), 2, 4)
            .expect("xy");
        xy.x_title = String::from("Conc (nM)");
        xy.data_sets[0].title = String::from("Wildtype");
        xy.data_sets[1].title = String::from("Mutant");
        for r in 0..4 {
            xy.x_cells[r][0] = Cell::number((r as f64 + 1.0) * 10.0);
            xy.data_sets[0].cells[r][0] = Cell::number(100.0 - r as f64 * 12.0);
            xy.data_sets[0].cells[r][1] = Cell::number(98.0 - r as f64 * 12.0);
            xy.data_sets[1].cells[r][0] = Cell::number(82.0 - r as f64 * 8.0);
            xy.data_sets[1].cells[r][1] = Cell::number(80.0 - r as f64 * 8.0);
        }

        let xy_seq = XyTable::new_with_x_mode(
            XColumnMode::GeneratedSequence { start: 0.0, step: 2.5, progression: SequenceProgression::Arithmetic },
            SubcolumnMode::Single,
            1,
            4,
        )
        .expect("xy_seq");

        Self::new("R15.4 All 8 Archetypes")
            .with_data_sheet(DataSheet::new("ds-xy", "XY Dose", TableArchetype::Xy(xy)).unwrap())
            .with_column(
                "ds-col",
                "Column Assay",
                ColumnDesignHint::UnpairedReplicates,
                &[("Control", &[10.0, 11.0, 12.0, 13.0]), ("Low", &[14.0, 15.0, 16.0, 17.0]), ("High", &[19.0, 20.0, 21.0, 22.0])],
            )
            .with_grouped(
                "ds-grp",
                "Grouped Factorial",
                SubcolumnMode::RawReplicates(2),
                &["Vehicle", "Agonist", "Antagonist"],
                &["Male", "Female"],
                |grp| {
                    for r in 0..3 {
                        for (c, ds) in grp.data_sets.iter_mut().enumerate() {
                            ds.cells[r][0] = Cell::number(20.0 + (r * 3 + c) as f64);
                            ds.cells[r][1] = Cell::number(21.5 + (r * 3 + c) as f64);
                        }
                    }
                },
            )
            .with_contingency_matrix("ds-cont", "Contingency 2x2", &["Responder", "NonResponder"], &[&[24.0, 12.0], &[6.0, -3.0]])
            .with_survival("ds-surv", "KM Survival", "Days", &[7.0, 14.0, 21.0, 28.0], &[&[1.0, 0.0, 1.0, 0.0], &[1.0, 1.0, 1.0, 1.0]])
            .with_parts_of_whole("ds-pow", "Cell Cycle", &["G1", "S", "G2/M"], &[52.0, 31.0, 17.0])
            .with_multiple_variables(
                "ds-mv",
                "MV Study",
                &[
                    ("Dose (mg)", VariableRole::Continuous),
                    ("Treatment", VariableRole::Categorical),
                    ("PatientID", VariableRole::Label),
                    ("LogDose", VariableRole::Continuous),
                ],
                4,
                |mv| {
                    mv.variables[3].set_calculated_formula("ln([Dose (mg)])");
                    for (r, trt) in ["Control", "Low", "High", "Low"].iter().enumerate() {
                        mv.variables[0].cells[r] = Cell::number((r as f64 + 1.0) * 10.0);
                        mv.variables[1].cells[r] = Cell::text(*trt);
                        mv.variables[2].cells[r] = Cell::text(format!("SUBJ-{r:02}"));
                    }
                },
            )
            .with_nested("ds-nest", "Nested Assay", 2, 3, 4, |nest| {
                nest.groups[0].title = String::from("Placebo");
                nest.groups[0].subcolumn_titles = vec![String::from("Mouse1"), String::from("Mouse2"), String::from("Mouse3")];
                nest.groups[1].title = String::from("Drug");
                nest.groups[1].subcolumn_titles.pop();
                for r in &mut nest.groups[1].cells {
                    r.pop();
                }
                for r in 0..4 {
                    for (s, cell) in nest.groups[0].cells[r].iter_mut().enumerate() {
                        *cell = Cell::number(10.0 + r as f64 + s as f64 * 0.5);
                    }
                    for (s, cell) in nest.groups[1].cells[r].iter_mut().enumerate() {
                        *cell = Cell::number(18.0 + r as f64 + s as f64 * 0.5);
                    }
                }
            })
            .with_data_sheet(DataSheet::new("ds-xy-seq", "XY Generated Seq", TableArchetype::Xy(xy_seq)).unwrap())
            .with_info("info-1", "Assay Notes", &[("VehicleMass", ConstantValue::Number(12.5), Some("mg"))], "")
            .select_in_navigator("ds-xy")
    }

    /// Build a command-seeded rich multi-sheet workspace (`ds-xy`, `info-notes`, `ds-col`, `ds-grp`,
    /// `ds-mv`, `rs-desc`, `rs-anova`, `rs-fit`, `rs-xfm`, `gs-xy`, `gs-col`, `ls-fig`) with
    /// `host_draws_menu_bar = false`.
    #[must_use]
    pub fn rich_workspace_app() -> UiApp {
        let mut app = UiApp::new();
        app.host_draws_menu_bar = false;
        for (cmd, params) in [
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-xy", "title": "Dose Response", "kind": "xy", "cols": 2, "rows": 5, "auto_info": true, "info_sheet_id": "info-notes" }),
            ),
            ("table.setXCells", json!({ "sheet_id": "ds-xy", "values": [-8.0, -7.0, -6.0, -5.0, -4.0] })),
            ("table.setCells", json!({ "sheet_id": "ds-xy", "rows": [[8.0, 10.0], [22.0, 25.0], [52.0, 50.0], [82.0, 79.0], [94.0, 92.0]] })),
            ("sheet.createData", json!({ "sheet_id": "ds-col", "title": "Treatment Groups", "kind": "column", "cols": 3, "rows": 5 })),
            (
                "table.setCells",
                json!({ "sheet_id": "ds-col", "rows": [[10.2, 21.4, 35.1], [11.0, 22.8, 36.4], [9.8, 20.5, 34.0], [10.6, 23.1, 37.2], [10.4, 21.9, 35.8]] }),
            ),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-grp", "title": "Two-Factor Assay", "kind": "grouped", "cols": 2, "rows": 4, "replicates": 2 }),
            ),
            ("sheet.createData", json!({ "sheet_id": "ds-mv", "title": "Cohort MV", "kind": "multiple_variables", "cols": 3, "rows": 4 })),
            ("analysis.run", json!({ "sheet_id": "rs-desc", "source_sheet_id": "ds-xy", "kind": "descriptive_stats" })),
            ("stats.run", json!({ "sheet_id": "rs-anova", "source_sheet_id": "ds-col", "kind": "one_way_anova", "multiplicity": "tukey_hsd" })),
            ("fit.run", json!({ "sheet_id": "rs-fit", "source_sheet_id": "ds-xy", "kind": "four_parameter_logistic" })),
            ("transform.run", json!({ "sheet_id": "rs-xfm", "source_sheet_id": "ds-xy", "kind": "normalize" })),
            ("graph.create", json!({ "sheet_id": "gs-xy", "data_sheet_id": "ds-xy", "title": "Dose Curve" })),
            ("graph.create", json!({ "sheet_id": "gs-col", "data_sheet_id": "ds-col", "kind": "column", "title": "Group Bars" })),
            ("layout.create", json!({ "sheet_id": "ls-fig", "title": "Figure 1" })),
            ("layout.addPanel", json!({ "sheet_id": "ls-fig", "kind": "graph", "graph_sheet_id": "gs-xy", "bounds_pt": [18.0, 22.0, 200.0, 160.0] })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "ls-fig", "kind": "graph", "graph_sheet_id": "gs-col", "bounds_pt": [232.0, 22.0, 200.0, 160.0] }),
            ),
        ] {
            app.execute_command(cmd, params).unwrap();
        }
        app
    }

    /// Add an existing [`DataSheet`] directly.
    #[must_use]
    pub fn with_data_sheet(mut self, ds: DataSheet) -> Self {
        self.doc.add_data_sheet(ds).unwrap();
        self
    }

    /// Add a single-subcolumn `XY` [`DataSheet`] with numeric `X` and `Y` series.
    #[must_use]
    pub fn with_xy(mut self, id: &str, title: &str, x_title: &str, xs: &[f64], ys: &[(&str, &[f64])]) -> Self {
        let rows = xs.len().max(ys.iter().map(|(_, v)| v.len()).max().unwrap_or(1)).max(1);
        let mut xy =
            XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, ys.len().max(1), rows)
                .unwrap();
        xy.x_title = x_title.to_owned();
        for (r, &x) in xs.iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(x);
        }
        for (c, &(col_title, values)) in ys.iter().enumerate() {
            fill_col_values(&mut xy.data_sets[c], col_title, values);
        }
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Xy(xy)).unwrap()).unwrap();
        self
    }

    /// Add a `Column` [`DataSheet`] populated from `(title, values)` pairs.
    #[must_use]
    pub fn with_column(mut self, id: &str, title: &str, design: ColumnDesignHint, cols: &[(&str, &[f64])]) -> Self {
        let max_rows = cols.iter().map(|(_, vals)| vals.len()).max().unwrap_or(1).max(1);
        let mut table = ColumnTable::new(design, cols.len().max(1), max_rows).unwrap();
        for (c, &(col_title, values)) in cols.iter().enumerate() {
            fill_col_values(&mut table.data_sets[c], col_title, values);
        }
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(table)).unwrap()).unwrap();
        self
    }

    /// Add a `Column` [`DataSheet`] with `cols × rows` synthetic values (`r + c * 10 + 1`).
    #[must_use]
    pub fn with_column_grid(mut self, id: &str, title: &str, cols: usize, rows: usize) -> Self {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, rows).unwrap();
        for (c, ds) in table.data_sets.iter_mut().enumerate() {
            ds.title = format!("Group {}", c + 1);
            for r in 0..rows {
                ds.cells[r][0] = Cell::number((r as f64) + (c as f64) * 10.0 + 1.0);
            }
        }
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(table)).unwrap()).unwrap();
        self
    }

    /// Add a `Grouped` [`DataSheet`] with row/column titles and a closure populating cells.
    #[must_use]
    pub fn with_grouped(
        mut self,
        id: &str,
        title: &str,
        subcolumn_mode: SubcolumnMode,
        row_titles: &[&str],
        col_titles: &[&str],
        populate: impl FnOnce(&mut GroupedTable),
    ) -> Self {
        let mut grp = GroupedTable::new(subcolumn_mode, col_titles.len().max(1), row_titles.len().max(1)).unwrap();
        grp.row_titles = row_titles.iter().map(|s| (*s).to_owned()).collect();
        for (c, &ct) in col_titles.iter().enumerate() {
            grp.data_sets[c].title = ct.to_owned();
        }
        populate(&mut grp);
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Grouped(grp)).unwrap()).unwrap();
        self
    }

    /// Add a `Contingency` [`DataSheet`] populated by column `(title, values)` pairs.
    #[must_use]
    pub fn with_contingency(mut self, id: &str, title: &str, row_titles: &[&str], cols: &[(&str, &[f64])]) -> Self {
        let rows = row_titles.len().max(cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1)).max(1);
        let mut cont = ContingencyTable::new(cols.len().max(1), rows).unwrap();
        if !row_titles.is_empty() {
            cont.row_titles = row_titles.iter().map(|s| (*s).to_owned()).collect();
        }
        for (c, &(ct, vals)) in cols.iter().enumerate() {
            fill_col_values(&mut cont.data_sets[c], ct, vals);
        }
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Contingency(cont)).unwrap()).unwrap();
        self
    }

    /// Add a `Contingency` [`DataSheet`] populated from a row-major `rows × cols` matrix.
    #[must_use]
    pub fn with_contingency_matrix(mut self, id: &str, title: &str, row_titles: &[&str], matrix: &[&[f64]]) -> Self {
        let rows = matrix.len().max(row_titles.len()).max(1);
        let cols = matrix.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
        let mut cont = ContingencyTable::new(cols, rows).unwrap();
        if !row_titles.is_empty() {
            cont.row_titles = row_titles.iter().map(|s| (*s).to_owned()).collect();
        }
        let mut ds = DataSheet::new(id, title, TableArchetype::Contingency(cont)).unwrap();
        for (r, row) in matrix.iter().enumerate() {
            for (c, &v) in row.iter().enumerate() {
                ds.set_cell(CellCoord::new(r, c, 0), Cell::number(v)).unwrap();
            }
        }
        self.doc.add_data_sheet(ds).unwrap();
        self
    }

    /// Add a `Survival` [`DataSheet`] with `times` and per-group status columns (`1.0`/`0.0`).
    #[must_use]
    pub fn with_survival(mut self, id: &str, title: &str, time_title: &str, times: &[f64], groups: &[&[f64]]) -> Self {
        let rows = times.len().max(groups.iter().map(|g| g.len()).max().unwrap_or(1)).max(1);
        let mut surv = SurvivalTable::new(groups.len().max(1), rows).unwrap();
        surv.time_title = time_title.to_owned();
        for (r, &t) in times.iter().enumerate() {
            surv.times[r] = Cell::number(t);
        }
        let mut ds = DataSheet::new(id, title, TableArchetype::Survival(surv)).unwrap();
        for (c, group) in groups.iter().enumerate() {
            for (r, &v) in group.iter().enumerate() {
                ds.set_cell(CellCoord::new(r, c, 0), Cell::number(v)).unwrap();
            }
        }
        self.doc.add_data_sheet(ds).unwrap();
        self
    }

    /// Add a `PartsOfWhole` [`DataSheet`] with slice labels and numeric values.
    #[must_use]
    pub fn with_parts_of_whole(mut self, id: &str, title: &str, slice_labels: &[&str], values: &[f64]) -> Self {
        let rows = slice_labels.len().max(values.len()).max(1);
        let mut pow = PartsOfWholeTable::new(1, rows).unwrap();
        pow.slice_labels = slice_labels.iter().map(|s| (*s).to_owned()).collect();
        let mut ds = DataSheet::new(id, title, TableArchetype::PartsOfWhole(pow)).unwrap();
        for (r, &v) in values.iter().enumerate() {
            ds.set_cell(CellCoord::new(r, 0, 0), Cell::number(v)).unwrap();
        }
        self.doc.add_data_sheet(ds).unwrap();
        self
    }

    /// Add a `MultipleVariables` [`DataSheet`] with named typed columns and a cell populator.
    #[must_use]
    pub fn with_multiple_variables(
        mut self,
        id: &str,
        title: &str,
        vars: &[(&str, VariableRole)],
        rows: usize,
        populate: impl FnOnce(&mut MultipleVariablesTable),
    ) -> Self {
        let mut mv = MultipleVariablesTable::new(vars.len().max(1), rows.max(1)).unwrap();
        for (idx, &(var_title, role)) in vars.iter().enumerate() {
            mv.variables[idx].title = var_title.to_owned();
            mv.variables[idx].role = role;
        }
        populate(&mut mv);
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
        self
    }

    /// Add a `Nested` [`DataSheet`] with a populator closure for groups and subcolumns.
    #[must_use]
    pub fn with_nested(
        mut self,
        id: &str,
        title: &str,
        groups: usize,
        subcolumns: usize,
        rows: usize,
        populate: impl FnOnce(&mut NestedTable),
    ) -> Self {
        let mut nest = NestedTable::new(groups, subcolumns, rows).unwrap();
        populate(&mut nest);
        self.doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Nested(nest)).unwrap()).unwrap();
        self
    }

    /// Add a preseeded [`InfoSheet`] with constants and optional markdown notes.
    #[must_use]
    pub fn with_info(mut self, id: &str, title: &str, constants: &[(&str, ConstantValue, Option<&str>)], notes_markdown: &str) -> Self {
        let mut info = InfoSheet::new_preseeded(id, title).unwrap();
        for (name, val, units) in constants {
            info.set_constant(*name, val.clone(), units.map(str::to_owned)).unwrap();
        }
        if !notes_markdown.is_empty() {
            info.notes_markdown = notes_markdown.to_owned();
        }
        self.doc.add_info_sheet(info).unwrap();
        self
    }

    /// Add an existing [`InfoSheet`] directly.
    #[must_use]
    pub fn with_info_sheet(mut self, info: InfoSheet) -> Self {
        self.doc.add_info_sheet(info).unwrap();
        self
    }

    /// Add a [`GraphSheet`] backed by `data_sheet_id` with optional customization.
    #[must_use]
    pub fn with_graph(self, id: &str, title: &str, data_sheet_id: &str, kind: Option<GraphKind>, initialized: bool) -> Self {
        self.with_graph_custom(id, title, data_sheet_id, |gs| {
            gs.initialized = initialized;
            if let Some(k) = kind {
                gs.spec.kind = k;
            }
        })
    }

    /// Add a [`GraphSheet`] backed by `data_sheet_id` and customize it via closure.
    #[must_use]
    pub fn with_graph_custom(mut self, id: &str, title: &str, data_sheet_id: &str, customize: impl FnOnce(&mut GraphSheet)) -> Self {
        let ds = self.doc.data_sheet(&SheetId::new(data_sheet_id)).expect("missing source data sheet for graph").clone();
        let mut gs = GraphSheet::new_uninitialized_for_data(id, &ds).unwrap();
        gs.title = title.to_owned();
        customize(&mut gs);
        self.doc.add_graph_sheet(gs).unwrap();
        self
    }

    /// Add a [`ResultSheet`] backed by `source_sheet_id` and customize it via closure.
    #[must_use]
    pub fn with_result(mut self, id: &str, title: &str, source_sheet_id: &str, kind: AnalysisKind, customize: impl FnOnce(&mut ResultSheet)) -> Self {
        let mut spec = AnalysisSpec::new(title, source_sheet_id, kind).unwrap();
        spec.id = SheetId::new(id);
        let mut rs = ResultSheet::new(spec).unwrap();
        customize(&mut rs);
        self.doc.add_result_sheet(rs).unwrap();
        self
    }

    /// Add a [`LayoutSheet`] with the supplied [`LayoutSpec`].
    #[must_use]
    pub fn with_layout(mut self, id: &str, title: &str, spec: LayoutSpec) -> Self {
        self.doc.add_layout_sheet(LayoutSheet::new(id, title, spec).unwrap()).unwrap();
        self
    }

    /// Set `active_sheet_id` directly on the fixture document.
    #[must_use]
    pub fn with_active_sheet(mut self, id: &str) -> Self {
        self.doc.active_sheet_id = Some(SheetId::new(id));
        self
    }

    /// Select `id` via `ProjectDocument::select_in_navigator`.
    #[must_use]
    pub fn select_in_navigator(mut self, id: &str) -> Self {
        self.doc.select_in_navigator(&SheetId::new(id)).unwrap();
        self
    }

    /// Apply arbitrary mutations to the underlying [`ProjectDocument`].
    #[must_use]
    pub fn with_doc_mut(mut self, f: impl FnOnce(&mut ProjectDocument)) -> Self {
        f(&mut self.doc);
        self
    }

    /// Consume the fixture into its [`ProjectDocument`].
    #[must_use]
    pub fn into_doc(self) -> ProjectDocument {
        self.doc
    }

    /// Consume the fixture into a view-synced [`UiApp`].
    #[must_use]
    pub fn into_app(self) -> UiApp {
        let mut app = UiApp::from_session(Session::from_document(self.doc));
        app.sync_views();
        app
    }

    /// Consume the fixture into a settled [`EguiHumanPathDriver`] at logical `w × h` (`1.0x`).
    #[must_use]
    pub fn into_driver(self, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
        Self::driver_at(self.into_app(), w, h)
    }

    /// Consume the fixture into a settled [`EguiHumanPathDriver`] at default `1280 × 800`.
    #[must_use]
    pub fn into_default_driver(self) -> EguiHumanPathDriver<'static, ShellTestState> {
        make_default_driver(self.into_app())
    }

    /// Consume the fixture into a human-path-only settled [`EguiHumanPathDriver`] (`1280 × 800`).
    #[must_use]
    pub fn into_human_driver(self) -> EguiHumanPathDriver<'static, ShellTestState> {
        make_shell_driver_with_state(ShellTestState::from_doc_human(self.doc), ViewportMetrics::default(), Tokens::default())
    }

    /// Consume the fixture into a multi-pass merge settled [`EguiHumanPathDriver`] at `w × h`.
    #[must_use]
    pub fn into_merge_driver(self, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
        Self::merge_driver_at(self.into_app(), w, h)
    }

    /// Build a settled [`EguiHumanPathDriver`] for an existing `app` at logical `w × h` (`1.0x`).
    #[must_use]
    pub fn driver_at(app: UiApp, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
        make_shell_driver(app, ViewportMetrics::new(w, h, 1.0))
    }

    /// Build a settled multi-pass merge [`EguiHumanPathDriver`] for `app` at logical `w × h` (`1.0x`).
    #[must_use]
    pub fn merge_driver_at(app: UiApp, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(w, h, 1.0), tokens)
    }

    /// Build a settled merge-pass [`EguiHumanPathDriver`] configured for `locale`, `ui_scale`, and `w × h`.
    #[must_use]
    pub fn driver_for_locale(mut app: UiApp, locale: &str, ui_scale: f32, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
        let _ = app.set_locale(locale);
        app.theme = UiThemeSpec::for_mode(UiThemeMode::Light);
        app.theme.ui_scale = ui_scale;
        app.sync_views();
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(w, h, 1.0), tokens)
    }
}

/// Flatten nested `egui::Shape::Vec` items from clipped shapes into `out`.
pub fn collect_shell_shapes(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<egui::Shape>) {
    fn push_sh(sh: &egui::Shape, out: &mut Vec<egui::Shape>) {
        match sh {
            egui::Shape::Vec(children) => {
                for ch in children {
                    push_sh(ch, out);
                }
            }
            other => out.push(other.clone()),
        }
    }
    for cs in shapes {
        push_sh(&cs.shape, out);
    }
}

/// Run a single offscreen `egui` shell frame with raw input events and return flattened shapes,
/// [`FrameInspectMeta`], and requested repaint delay.
pub fn run_shell_raw_frame(
    ctx: &egui::Context,
    app: &mut UiApp,
    size: Vec2,
    events: Vec<egui::Event>,
    t: f64,
) -> (Vec<egui::Shape>, FrameInspectMeta, Option<Duration>) {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    tokens.apply_to_ctx(ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        time: Some(t),
        predicted_dt: 1.0 / 60.0,
        focused: true,
        events,
        ..Default::default()
    };
    raw.viewports.entry(egui::ViewportId::ROOT).and_modify(|vp| vp.native_pixels_per_point = Some(1.0));
    let mut meta = FrameInspectMeta::new();
    let mut views = app.egui_views.clone();
    let mut intents = PendingUiIntents::new();
    let output = ctx.run_ui(raw, |ui| {
        let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
    });
    let will_discard = ctx.will_discard();
    app.egui_views = views;
    if !will_discard {
        let _ = intents.commit_all_if_settled(app, false);
    }
    let mut shapes = Vec::new();
    collect_shell_shapes(&output.shapes, &mut shapes);
    let repaint_delay = output.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
    output.drop_without_applying_deltas();
    (shapes, meta, repaint_delay)
}

/// Step offscreen `egui` shell frames until settled (up to 6 frames) and return the final
/// flattened shapes and [`FrameInspectMeta`].
pub fn settle_shell_raw_frames(ctx: &egui::Context, app: &mut UiApp, size: Vec2, t0: f64) -> (Vec<egui::Shape>, FrameInspectMeta) {
    let mut last = run_shell_raw_frame(ctx, app, size, Vec::new(), t0);
    for step in 1..6 {
        if !last.1.entries.is_empty() && last.2 != Some(Duration::ZERO) {
            break;
        }
        last = run_shell_raw_frame(ctx, app, size, Vec::new(), t0 + f64::from(step) * 0.016);
    }
    (last.0, last.1)
}

/// Locate the clipped rect of `widget_id` whose center lies inside split-pane container `pane_wid`.
#[must_use]
pub fn find_widget_in_pane(meta: &FrameInspectMeta, pane_wid: &str, widget_id: &str) -> Option<Rect> {
    let pane_rect = meta.find_by_widget_id(pane_wid)?.clipped_rect;
    meta.entries.iter().find(|e| e.widget_id == widget_id && pane_rect.contains(e.clipped_rect.center())).map(|e| e.clipped_rect)
}

/// Click `widget_id` inside split-pane container `pane_wid`.
pub fn click_widget_in_pane(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, pane_wid: &str, widget_id: &str) -> TestRes {
    let rect = find_widget_in_pane(driver.frame_meta(), pane_wid, widget_id).ok_or_else(|| format!("missing `{widget_id}` inside `{pane_wid}`"))?;
    driver.click_at(rect.center())
}

/// Push `intent` onto `driver.state_mut().intents`, commit it, and settle.
pub fn push_and_commit_intent(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, intent: UiIntent) -> TestRes {
    driver.state_mut().intents.push(intent);
    commit_shell_intents(driver)
}

/// Open a Transform modal (`kind`) for `sheet_id` via `UiIntent::OpenTransformModal` and settle.
pub fn open_transform_modal(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, sheet_id: &str, kind: TransformModalKind) -> TestRes {
    push_and_commit_intent(driver, UiIntent::OpenTransformModal { sheet_id: SheetId::from(sheet_id), kind })
}

/// Open the Import Wizard modal via `UiIntent::OpenImportWizard` and settle.
pub fn open_import_wizard(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    origin: ImportOriginKind,
    is_live_link: bool,
    target_sheet_id: Option<&str>,
) -> TestRes {
    push_and_commit_intent(driver, UiIntent::OpenImportWizard { origin, is_live_link, target_sheet_id: target_sheet_id.map(SheetId::new) })
}

/// Open the `EditAnalysisParameters` modal pre-populated with a draft [`AnalysisSpec`] and settle.
pub fn open_create_analysis(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, spec: AnalysisSpec) {
    let target_id = spec.id.clone();
    let app = &mut driver.state_mut().app;
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: target_id };
    app.canvas_dialogs.edit_params.draft = Some(spec);
    app.canvas_dialogs.edit_params.sync_rule_flags_from_kind();
    sync_app_to_driver(driver);
}

/// Open the `ExportFigure` modal for `sheet_id` and settle.
pub fn open_export_figure(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, sheet_id: &str) {
    let doc = driver.state().app.document().clone();
    driver.state_mut().app.canvas_dialogs.open_export_figure_for_doc(&doc, &SheetId::from(sheet_id));
    driver.run_settled();
}

/// Double-click `wid`, replace its focused text with `text`, and commit with `Enter`.
pub fn double_click_and_commit(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, text: &str) -> TestRes {
    let pos = widget_center(driver, wid)?;
    driver.click_at(pos)?;
    driver.click_at(pos)?;
    driver.press_egui_key(Key::A, Modifiers::COMMAND);
    driver.type_text(text)?;
    driver.press_key("Enter", KeyModifiers::default())
}

/// Look up a settled [`FrameInspectNodeMeta`] by `widget_id`, returning an informative error if absent.
pub fn settled_widget<'a, S>(driver: &'a EguiHumanPathDriver<'_, S>, wid: &str) -> Result<&'a FrameInspectNodeMeta, String> {
    driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing widget `{wid}`"))
}

/// Assert that `wid` is present in the settled frame with `value == Some(expected)`.
pub fn assert_widget_value<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str, expected: Value) -> TestRes {
    let actual = settled_widget(driver, wid)?.value.clone();
    ensure(actual == Some(expected.clone()), format!("widget `{wid}` value mismatch: expected {expected}, got {actual:?}"))
}
