#![forbid(unsafe_code)]
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared integration-test helpers (`TempDir`, `TempWorkspace`, `unique_temp_path`, command helpers,
//! sheet builders, inspection accessors, `approx_eq`, and Base64 codecs) for `crates/engine`.

use std::error::Error;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, ColorChannelMapping, ColumnDesignHint, ConstantValue, ContingencyTable, DataSheet,
    ErrorCode, GraphSheet, GraphSpec, GroupedTable, HookSource, InfoSheet, LayoutSheet, LevelOrderSpec, MAX_SHEETS_PER_PROJECT,
    MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, ParameterRule, ParameterScope, PartsOfWholeTable, ProjectDocument,
    ResultCell, ResultSheet, SheetId, SizeChannelMapping, SubcolumnMode, SurvivalTable, TableArchetype, VariableRole, XColumnMode, XyTable,
};
use curvebook_engine::cmd::{analysis, edit};
use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
use curvebook_engine::{CommandOutcome, EngineCommand, EngineError, Session};
use curvebook_format::FormatError;
use curvebook_format::recovery::{JournalBackend, JournalLockLease, JournalRecoveryWarning, MemoryJournalBackend};
use curvebook_testkit::{assert_approx_eq, harness};
use serde_json::{Map, Value, json};

static SEQ: AtomicU64 = AtomicU64::new(1);

pub struct TempDir {
    _guard: harness::TempDirGuard,
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        Self::try_new(prefix).expect("create temp dir")
    }

    pub fn try_new(prefix: &str) -> Result<Self, String> {
        let guard = harness::TempDirGuard::new(&format!("eng-{prefix}")).map_err(|e| format!("create temp dir `{prefix}`: {e}"))?;
        let path = guard.path().to_path_buf();
        Ok(Self { _guard: guard, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn child(&self, rel: &str) -> PathBuf {
        self.path.join(rel)
    }
}

pub struct TempWorkspace {
    _pair: harness::WorkdirPairGuard,
    pub root: PathBuf,
    pub workdir: PathBuf,
    pub outside: PathBuf,
}

impl TempWorkspace {
    pub fn new(label: &str) -> Self {
        let pair = harness::WorkdirPairGuard::new(&format!("eng-ws-{label}")).expect("create temp workspace");
        let root = pair.root.clone();
        let workdir = pair.workdir.clone();
        let outside = pair.outside.clone();
        Self { _pair: pair, root, workdir, outside }
    }
}

pub fn unique_temp_path(label: &str, ext: &str) -> PathBuf {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("cb-eng-{label}-{}-{seq}.{ext}", std::process::id()))
}

pub fn ok_cmd(session: &mut Session, id: &str, params: Value) -> CommandOutcome {
    session.execute(id, params).unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
}

pub fn err_cmd(session: &mut Session, id: &str, params: Value) -> EngineError {
    match session.execute(id, params) {
        Ok(out) => panic!("command `{id}` unexpectedly succeeded: {:?}", out.payload),
        Err(err) => err,
    }
}

pub fn try_cmd(session: &mut Session, id: &str, params: Value) -> Result<CommandOutcome, Box<dyn Error>> {
    Ok(session.execute(id, params)?)
}

pub fn ok_payload(session: &mut Session, cmd: &str, params: Value) -> Result<Value, Box<dyn Error>> {
    Ok(session.execute(cmd, params)?.payload)
}

pub fn try_err_cmd(session: &mut Session, cmd: &str, params: Value) -> Result<EngineError, Box<dyn Error>> {
    match session.execute(cmd, params) {
        Ok(out) => Err(format!("expected `{cmd}` to fail, got payload: {:?}", out.payload).into()),
        Err(err) => Ok(err),
    }
}

pub fn run_cmds(session: &mut Session, cmds: &[(&str, Value)]) {
    for (id, params) in cmds {
        ok_cmd(session, id, params.clone());
    }
}

pub fn assert_err_code(session: &mut Session, id: &str, params: Value, expected: ErrorCode) -> EngineError {
    let err = err_cmd(session, id, params);
    assert_eq!(err.code, expected, "command `{id}` expected {expected:?}, got {err:?}");
    err
}

pub fn assert_bad_input(session: &mut Session, id: &str, params: Value) -> EngineError {
    assert_err_code(session, id, params, ErrorCode::BadInput)
}

pub fn assert_bad_inputs(session: &mut Session, cases: &[(&str, Value)]) {
    for (id, params) in cases {
        let _ = assert_bad_input(session, id, params.clone());
    }
}

pub fn assert_err_cases(session: &mut Session, cases: &[(&str, Value, ErrorCode)]) {
    for (id, params, code) in cases {
        let _ = assert_err_code(session, id, params.clone(), *code);
    }
}

pub fn assert_bad_pointer(session: &mut Session, id: &str, params: Value, expected_ptr: &str) {
    let err = assert_bad_input(session, id, params);
    assert_eq!(err.category, ErrorCode::BadInput.category());
    let ptr = err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str);
    assert_eq!(ptr, Some(expected_ptr), "`{id}` details: {:?}", err.details);
}

pub fn assert_bad_ptr_cases(session: &mut Session, cases: &[(&str, Value, &str)]) {
    for (id, params, expected_ptr) in cases {
        assert_bad_pointer(session, id, params.clone(), expected_ptr);
    }
}

pub fn ok_typed(session: &mut Session, cmd: EngineCommand) -> CommandOutcome {
    let id = cmd.command_id();
    session.execute_typed(cmd).unwrap_or_else(|err| panic!("typed command `{id}` failed: {err}"))
}

pub fn err_typed(session: &mut Session, cmd: EngineCommand) -> EngineError {
    let id = cmd.command_id();
    match session.execute_typed(cmd) {
        Ok(out) => panic!("typed command `{id}` unexpectedly succeeded: {:?}", out.payload),
        Err(err) => err,
    }
}

pub fn run_typed(session: &mut Session, cmds: impl IntoIterator<Item = EngineCommand>) {
    for cmd in cmds {
        ok_typed(session, cmd);
    }
}

pub fn assert_typed_err_code(session: &mut Session, cmd: EngineCommand, expected: ErrorCode) -> EngineError {
    let id = cmd.command_id();
    let err = err_typed(session, cmd);
    assert_eq!(err.code, expected, "typed command `{id}` expected {expected:?}, got {err:?}");
    err
}

pub fn assert_typed_err_cases(session: &mut Session, cases: impl IntoIterator<Item = (EngineCommand, ErrorCode)>) {
    for (cmd, expected) in cases {
        let _ = assert_typed_err_code(session, cmd, expected);
    }
}

pub fn undo_cmd() -> EngineCommand {
    EngineCommand::EditUndo(edit::EmptyEditParams {})
}

pub fn redo_cmd() -> EngineCommand {
    EngineCommand::EditRedo(edit::EmptyEditParams {})
}

pub fn run_spec(session: &mut Session, spec: AnalysisSpec) -> CommandOutcome {
    ok_typed(
        session,
        EngineCommand::AnalysisRun(analysis::RunAnalysisParams {
            sheet_id: None,
            source_sheet_id: None,
            spec: Some(serde_json::to_value(spec).expect("serialize AnalysisSpec")),
            kind: None,
            overwrite: None,
            title: None,
            confidence_percent: None,
            selected_data_sets: None,
            p_value_format: None,
            show_significance_stars: None,
            experimental_unit: None,
            target_estimand: None,
            study_intent: None,
            create_graph: None,
            graph_sheet_id: None,
            allow_failed: None,
            extra: Map::new(),
        }),
    )
}

pub fn run_analysis(session: &mut Session, sheet_id: &str, source_sheet_id: &str, kind: AnalysisKind) -> CommandOutcome {
    run_spec(session, AnalysisSpec::new(sheet_id, source_sheet_id, kind).expect("AnalysisSpec"))
}

pub fn run_wire_as_typed(session: &mut Session, cmds: &[(&str, Value)]) {
    for (id, params) in cmds {
        let cmd = EngineCommand::decode_wire(id, params.clone()).unwrap_or_else(|err| panic!("decode `{id}` failed: {err}"));
        ok_typed(session, cmd);
    }
}

#[track_caller]
pub fn assert_report_contains(doc: &ProjectDocument, res_id: &str, fmt: ReportFormat, must_have: &[&str], must_omit: &[&str]) -> String {
    let out = generate_methods_report(doc, &SheetId::new(res_id), fmt).unwrap_or_else(|e| panic!("report `{res_id}` ({fmt:?}) failed: {e}"));
    for needle in must_have {
        assert!(out.contains(needle), "expected `{needle}` in `{res_id}` ({fmt:?}):\n{out}");
    }
    for ban in must_omit {
        assert!(!out.contains(ban), "unexpected `{ban}` in `{res_id}` ({fmt:?}):\n{out}");
    }
    out
}

pub fn approx_eq(actual: f64, expected: f64, tol: f64, label: &str) {
    assert_approx_eq(actual, expected, tol, tol, label);
}

#[track_caller]
pub fn assert_clean_room_prose(text: &str) {
    let lower = text.to_ascii_lowercase();
    for forbidden in ["graphpad", "prism", "dotmatics"] {
        assert!(!lower.contains(forbidden), "forbidden brand token `{forbidden}` in prose:\n{text}");
    }
}

pub fn encode_base64(input: &[u8]) -> String {
    curvebook_platform::base64::encode(input)
}

pub fn decode_base64(input: &str) -> Vec<u8> {
    curvebook_platform::base64::decode(input).expect("decode test base64")
}

// ---------------------------------------------------------------------------
// Sheet & Session builders
// ---------------------------------------------------------------------------

pub fn col_sheet_hint(id: &str, title: &str, hint: ColumnDesignHint, cols: &[(&str, &[f64])]) -> DataSheet {
    harness::column_sheet_with_hint(id, title, hint, cols).expect("col DataSheet")
}

pub fn col_sheet(id: &str, title: &str, cols: &[(&str, &[f64])]) -> DataSheet {
    harness::column_sheet(id, title, cols).expect("col DataSheet")
}

pub fn col_sheet_opts(id: &str, title: &str, hint: ColumnDesignHint, cols: &[(&str, &[Option<f64>])]) -> DataSheet {
    harness::column_sheet_opts(id, title, hint, cols).expect("col opts DataSheet")
}

/// Bracket with a star label between two groups of result `result`.
pub fn bracket(result: &str, group_a: usize, group_b: usize) -> curvebook_doc::PairwiseBracketSpec {
    curvebook_doc::PairwiseBracketSpec {
        result_sheet_id: SheetId::new(result),
        group_a,
        group_b,
        style: curvebook_doc::BracketStyle::Square,
        label_mode: curvebook_doc::BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    }
}

pub fn xy_sheet(id: &str, title: &str, x_title: &str, xs: &[f64], ys: &[(&str, &[f64])]) -> DataSheet {
    harness::xy_sheet(id, title, x_title, xs, ys).expect("xy DataSheet")
}

pub fn xy_rep_sheet(id: &str, title: &str, x_title: &str, xs: &[f64], ys: &[(&str, &[&[f64]])]) -> DataSheet {
    harness::xy_replicates_sheet(id, title, x_title, xs, ys).expect("xy rep DataSheet")
}

/// Standard 10-point 4PL dose-response XY table (`Y = 10 + 90 / (1 + 10^((-6.5 - X) * 1.1))`, 2 replicates).
pub fn xy_4pl_sheet(id: &str) -> DataSheet {
    harness::xy_4pl_sheet(id).expect("4pl DataSheet")
}

pub fn grouped_rep_sheet(id: &str, title: &str, row_titles: &[&str], cols: &[(&str, &[&[f64]])]) -> DataSheet {
    let reps = cols.iter().flat_map(|(_, rows)| rows.iter().map(|r| r.len())).max().unwrap_or(1).max(1);
    let rows = row_titles.len().max(cols.iter().map(|(_, r)| r.len()).max().unwrap_or(0)).max(1);
    let mut table = GroupedTable::new(SubcolumnMode::RawReplicates(reps), cols.len().max(1), rows).expect("grouped table");
    for (r, &rt) in row_titles.iter().enumerate() {
        table.row_titles[r] = rt.to_owned();
    }
    for (ds, (name, ds_rows)) in table.data_sets.iter_mut().zip(cols.iter()) {
        ds.title = (*name).to_owned();
        for (r, vals) in ds_rows.iter().enumerate() {
            for (s, &v) in vals.iter().enumerate() {
                ds.cells[r][s] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Grouped(table)).expect("grouped DataSheet")
}

pub fn survival_sheet(id: &str, title: &str, cohorts: &[&str], rows: &[(f64, &[Option<f64>])]) -> DataSheet {
    let mut table = SurvivalTable::new(cohorts.len().max(1), rows.len().max(1)).expect("survival table");
    for (ch, &name) in table.cohorts.iter_mut().zip(cohorts.iter()) {
        ch.title = name.to_owned();
    }
    for (r, &(t, events)) in rows.iter().enumerate() {
        table.times[r] = Cell::number(t);
        for (c, &ev) in events.iter().enumerate() {
            if let Some(v) = ev {
                table.cohorts[c].cells[r][0] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Survival(table)).expect("survival DataSheet")
}

pub fn contingency_sheet(id: &str, title: &str, row_titles: &[&str], col_titles: &[&str], rows: &[&[f64]]) -> DataSheet {
    let nrows = rows.len().max(row_titles.len()).max(1);
    let ncols = col_titles.len().max(rows.first().map_or(1, |r| r.len())).max(1);
    let mut table = ContingencyTable::new(ncols, nrows).expect("contingency table");
    for (r, &rt) in row_titles.iter().enumerate() {
        table.row_titles[r] = rt.to_owned();
    }
    for (c, &ct) in col_titles.iter().enumerate() {
        table.data_sets[c].title = ct.to_owned();
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            table.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Contingency(table)).expect("contingency DataSheet")
}

pub fn mv_sheet(id: &str, title: &str, row_titles: &[&str], vars: &[(&str, Option<VariableRole>, &[Cell])]) -> DataSheet {
    let rows = row_titles.len().max(vars.iter().map(|(_, _, cs)| cs.len()).max().unwrap_or(0)).max(1);
    let mut table = MultipleVariablesTable::new(vars.len().max(1), rows).expect("mv table");
    for (r, &rt) in row_titles.iter().enumerate() {
        table.row_titles[r] = rt.to_owned();
    }
    for (v, (name, role, cells)) in table.variables.iter_mut().zip(vars.iter()) {
        v.title = (*name).to_owned();
        if let Some(r) = role {
            v.lock_role(*r);
        }
        for (i, cell) in cells.iter().enumerate() {
            v.cells[i] = cell.clone();
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::MultipleVariables(table)).expect("mv DataSheet")
}

pub fn pow_sheet(id: &str, title: &str, labels: &[&str], vals: &[f64]) -> DataSheet {
    let mut pow = PartsOfWholeTable::new(1, vals.len().max(1)).expect("pow table");
    if !labels.is_empty() {
        pow.slice_labels = labels.iter().map(|s| (*s).to_owned()).collect();
    }
    for (r, &v) in vals.iter().enumerate() {
        pow.data_sets[0].cells[r][0] = Cell::number(v);
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::PartsOfWhole(pow)).expect("pow DataSheet")
}

pub fn fill_to_cap(doc: &mut ProjectDocument, leave_slots: usize) {
    let needed = MAX_SHEETS_PER_PROJECT.saturating_sub(doc.total_sheet_count()).saturating_sub(leave_slots);
    for i in 0..needed {
        doc.add_data_sheet(col_sheet(&format!("fill-{i}"), "Fill", &[("A", &[])])).expect("fill sheet");
    }
}

pub fn session_with(title: &str, sheets: Vec<DataSheet>) -> Session {
    let mut doc = ProjectDocument::new(title).expect("project doc");
    for sheet in sheets {
        doc.add_data_sheet(sheet).expect("add data sheet");
    }
    Session::from_document(doc)
}

// ---------------------------------------------------------------------------
// Document inspection & round-trip helpers
// ---------------------------------------------------------------------------

pub fn ds<'a>(session: &'a Session, id: &str) -> &'a DataSheet {
    session.document().data_sheet(&SheetId::new(id)).unwrap_or_else(|| panic!("missing DataSheet `{id}`"))
}

pub fn rs<'a>(session: &'a Session, id: &str) -> &'a ResultSheet {
    session.document().result_sheet(&SheetId::new(id)).unwrap_or_else(|| panic!("missing ResultSheet `{id}`"))
}

pub fn gs<'a>(session: &'a Session, id: &str) -> &'a GraphSheet {
    session.document().graph_sheet(&SheetId::new(id)).unwrap_or_else(|| panic!("missing GraphSheet `{id}`"))
}

pub fn ls<'a>(session: &'a Session, id: &str) -> &'a LayoutSheet {
    session.document().layout_sheet(&SheetId::new(id)).unwrap_or_else(|| panic!("missing LayoutSheet `{id}`"))
}

pub fn info<'a>(session: &'a Session, id: &str) -> &'a InfoSheet {
    session.document().info_sheet(&SheetId::new(id)).unwrap_or_else(|| panic!("missing InfoSheet `{id}`"))
}

pub fn cell_val(session: &Session, sheet_id: &str, row: usize, col: usize, subcol: usize) -> Option<Cell> {
    ds(session, sheet_id).cell(CellCoord::new(row, col, subcol)).cloned()
}

pub fn cell_num(session: &Session, sheet_id: &str, row: usize, col: usize, subcol: usize) -> Option<f64> {
    match ds(session, sheet_id).cell(CellCoord::new(row, col, subcol))?.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    }
}

pub fn x_num(session: &Session, sheet_id: &str, row: usize) -> Option<f64> {
    match ds(session, sheet_id).x_or_time_cell(row, 0)?.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    }
}

pub fn col_nums(session: &Session, sheet_id: &str, col: usize) -> Vec<f64> {
    subcol_nums(session, sheet_id, col, 0)
}

pub fn subcol_nums(session: &Session, sheet_id: &str, col: usize, subcol: usize) -> Vec<f64> {
    let sheet = ds(session, sheet_id);
    (0..sheet.archetype.row_count()).filter_map(|r| sheet.cell(CellCoord::new(r, col, subcol)).and_then(Cell::active_number)).collect()
}

pub fn col_opt_nums(session: &Session, sheet_id: &str, col: usize) -> Vec<Option<f64>> {
    subcol_opt_nums(session, sheet_id, col, 0)
}

pub fn subcol_opt_nums(session: &Session, sheet_id: &str, col: usize, subcol: usize) -> Vec<Option<f64>> {
    let sheet = ds(session, sheet_id);
    (0..sheet.archetype.row_count()).map(|r| sheet.cell(CellCoord::new(r, col, subcol)).and_then(Cell::active_number)).collect()
}

pub fn scalar(session: &Session, res_id: &str, key: &str) -> f64 {
    rs(session, res_id).scalars.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing scalar `{key}` in `{res_id}`")).value
}

pub fn lookup_scalar(session: &Session, res_id: &str, key: &str) -> f64 {
    rs(session, res_id).lookup_scalar(key, None).unwrap_or_else(|| panic!("missing scalar `{key}` in `{res_id}`"))
}

pub fn seed_two_group_col(id: &str) -> DataSheet {
    col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
}

pub fn seed_xy_sheet(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> Result<DataSheet, Box<dyn Error>> {
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows)?;
    for (r, x_row) in xy.x_cells.iter_mut().enumerate() {
        x_row[0] = Cell::number((r + 1) as f64);
        for (c, ds) in xy.data_sets.iter_mut().enumerate() {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
            }
        }
    }
    Ok(DataSheet::new(id, title, TableArchetype::Xy(xy))?)
}

pub fn seed_xy_grid(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> DataSheet {
    seed_xy_sheet(id, title, data_sets, y_sub, rows).expect("seed xy grid")
}

pub fn hook_rule(name: &str, src: HookSource) -> ParameterRule {
    ParameterRule { name: name.to_owned(), scope: ParameterScope::HookedConstant(src), initial_override: None, lower_bound: None, upper_bound: None }
}

#[derive(Clone, Default)]
pub struct FaultyJournalBackend {
    pub inner: MemoryJournalBackend,
    pub fail_snapshot: bool,
    pub snapshot_fail_triggered: bool,
    pub fail_append: Arc<AtomicBool>,
}

impl FaultyJournalBackend {
    pub fn with_append_flag() -> (Self, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        (Self { inner: MemoryJournalBackend::new(), fail_snapshot: false, snapshot_fail_triggered: false, fail_append: Arc::clone(&flag) }, flag)
    }
}

impl JournalBackend for FaultyJournalBackend {
    fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
        self.inner.acquire_lease(lease, now_epoch_ms)
    }

    fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
        self.inner.renew_lease(lease, now_epoch_ms)
    }

    fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
        self.inner.release_lease(owner_id)
    }

    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
        self.inner.read_lease()
    }

    fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        if self.fail_snapshot {
            self.snapshot_fail_triggered = true;
            return Err(FormatError::Io(String::from("injected snapshot write failure")));
        }
        if self.fail_append.load(Ordering::Relaxed) {
            return Err(FormatError::Io(String::from("injected journal snapshot failure")));
        }
        self.inner.write_snapshot_atomic(bytes)
    }

    fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
        if self.fail_snapshot {
            self.snapshot_fail_triggered = true;
            return Err(FormatError::Io(String::from("injected snapshot write failure")));
        }
        if self.fail_append.load(Ordering::Relaxed) {
            return Err(FormatError::Io(String::from("injected journal snapshot failure")));
        }
        self.inner.write_snapshot_with_seq(bytes, covered_seq)
    }

    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
        self.inner.read_snapshot()
    }

    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        self.inner.read_snapshot_covered_seq()
    }

    fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
        self.inner.read_snapshot_covered_seq_for(snapshot_bytes)
    }

    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        self.inner.clear_snapshot_covered_seq()
    }

    fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
        if self.fail_append.load(Ordering::Relaxed) {
            return Err(FormatError::Io(String::from("injected journal append failure")));
        }
        self.inner.append_journal_line(ndjson_line)
    }

    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
        self.inner.read_journal_bytes()
    }

    fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn BufRead + '_>>, FormatError> {
        self.inner.open_journal_stream(max_bytes)
    }

    fn take_recovery_warnings(&mut self) -> Vec<JournalRecoveryWarning> {
        self.inner.take_recovery_warnings()
    }

    fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.inner.replace_journal_bytes_atomic(bytes)
    }

    fn clear_journal(&mut self) -> Result<(), FormatError> {
        self.inner.clear_journal()
    }
}

pub fn scalar_ds(session: &Session, res_id: &str, key: &str, ds_idx: Option<usize>) -> Option<f64> {
    rs(session, res_id).scalars.iter().find(|s| s.key == key && s.data_set_index == ds_idx).map(|s| s.value)
}

pub fn tab_metric(session: &Session, res_id: &str, label: &str) -> Option<f64> {
    for tab in &rs(session, res_id).tabs {
        for (idx, row_label) in tab.row_labels.iter().enumerate() {
            if row_label == label
                && let Some(value) = tab.rows.get(idx).and_then(|r| r.first()).and_then(curvebook_doc::ResultCell::as_f64)
            {
                return Some(value);
            }
        }
    }
    None
}

pub fn save_and_reopen(session: &mut Session, path: &Path) -> Session {
    ok_cmd(session, "project.save", json!({ "path": path.to_string_lossy() }));
    let mut reopened = Session::new();
    ok_cmd(&mut reopened, "project.open", json!({ "path": path.to_string_lossy() }));
    reopened
}

pub fn cleanroom_pzfx_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile>
  <Info Sequence="info-xml">
    <Title>Metadata</Title>
    <Constant><Name>Conc_uM</Name><Value>2.5</Value></Constant>
    <Notes>Clean XML fixture</Notes>
  </Info>
  <Table Sequence="tbl-xml" TableType="OneWay">
    <Title>Cytokine</Title>
    <YColumn Width="80" Subcolumns="1"><Title>Ctrl</Title><Subcolumn><d>11.0</d><d>13.0</d></Subcolumn></YColumn>
    <YColumn Width="80" Subcolumns="1"><Title>Treated</Title><Subcolumn><d>21.0</d><d>24.0</d></Subcolumn></YColumn>
  </Table>
</PrismFile>"#
}

// ---------------------------------------------------------------------------
// Extended table, graph, result, and matrix assertion helpers
// ---------------------------------------------------------------------------

pub fn num_cells(vals: &[f64]) -> Vec<Cell> {
    vals.iter().map(|&v| Cell::number(v)).collect()
}

pub fn txt_cells(vals: &[&str]) -> Vec<Cell> {
    vals.iter().map(|&s| Cell::text(s)).collect()
}

pub fn mv_table<'a>(session: &'a Session, id: &str) -> &'a MultipleVariablesTable {
    let TableArchetype::MultipleVariables(mv) = &ds(session, id).archetype else { panic!("expected MultipleVariables `{id}`") };
    mv
}

pub fn mv_col_nums(session: &Session, id: &str, col: usize) -> Vec<Option<f64>> {
    mv_table(session, id).variables[col].cells.iter().map(Cell::active_number).collect()
}

pub fn tab_metric_ci(session: &Session, res_id: &str, metric_label: &str) -> Option<f64> {
    let tab = rs(session, res_id).tabs.first()?;
    let idx = tab.row_labels.iter().position(|lbl| lbl.eq_ignore_ascii_case(metric_label))?;
    tab.rows.get(idx)?.iter().find_map(ResultCell::as_f64)
}

pub fn info_const<'a>(session: &'a Session, id: &str, name: &str) -> Option<&'a ConstantValue> {
    info(session, id).get_constant(name).map(|c| &c.value)
}

pub fn derived_archetype<'a>(session: &'a Session, res_id: &str) -> &'a TableArchetype {
    &rs(session, res_id).analyzable_data.as_ref().unwrap_or_else(|| panic!("missing analyzable_data on `{res_id}`")).archetype
}

pub fn undo(session: &mut Session) -> CommandOutcome {
    ok_typed(session, undo_cmd())
}

pub fn redo(session: &mut Session) -> CommandOutcome {
    ok_typed(session, redo_cmd())
}

#[track_caller]
pub fn assert_err_named(session: &mut Session, case: &str, id: &str, params: Value, expected: ErrorCode) -> EngineError {
    let err = err_cmd(session, id, params);
    assert_eq!(err.code, expected, "case `{case}` (`{id}`) expected {expected:?}, got {err:?}");
    err
}

#[track_caller]
pub fn assert_err_matrix(session: &mut Session, cases: &[(&str, &str, Value, ErrorCode)]) {
    for (name, id, params, code) in cases {
        let _ = assert_err_named(session, name, id, params.clone(), *code);
    }
}

#[track_caller]
pub fn assert_bad_ptr_named(session: &mut Session, case: &str, id: &str, params: Value, expected_ptr: &str) {
    let err = assert_err_named(session, case, id, params, ErrorCode::BadInput);
    assert_eq!(err.category, ErrorCode::BadInput.category(), "case `{case}` (`{id}`) wrong category");
    let ptr = err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str);
    assert_eq!(ptr, Some(expected_ptr), "case `{case}` (`{id}`) details: {:?}", err.details);
}

#[track_caller]
pub fn assert_bad_ptr_matrix(session: &mut Session, cases: &[(&str, &str, Value, &str)]) {
    for (name, id, params, expected_ptr) in cases {
        assert_bad_ptr_named(session, name, id, params.clone(), expected_ptr);
    }
}

fn with_sheet_id(sheet_id: &str, mut params: Value) -> Value {
    if let Value::Object(ref mut map) = params {
        map.entry("sheet_id").or_insert_with(|| Value::String(sheet_id.to_owned()));
    }
    params
}

#[track_caller]
pub fn assert_sheet_err_matrix(session: &mut Session, sheet_id: &str, cases: &[(&str, &str, Value, ErrorCode)]) {
    for (name, id, params, code) in cases {
        let _ = assert_err_named(session, name, id, with_sheet_id(sheet_id, params.clone()), *code);
    }
}

#[track_caller]
pub fn assert_sheet_bad_inputs(session: &mut Session, sheet_id: &str, cases: &[(&str, &str, Value)]) {
    for (name, id, params) in cases {
        let _ = assert_err_named(session, name, id, with_sheet_id(sheet_id, params.clone()), ErrorCode::BadInput);
    }
}

#[track_caller]
pub fn assert_cmd_bad_ptr_matrix(session: &mut Session, cmd: &str, cases: &[(&str, Value, &str)]) {
    for (name, params, expected_ptr) in cases {
        assert_bad_ptr_named(session, name, cmd, params.clone(), expected_ptr);
    }
}

#[track_caller]
pub fn assert_cmd_err_matrix(session: &mut Session, cmd: &str, code: ErrorCode, cases: &[(&str, Value)]) {
    for (name, params) in cases {
        let _ = assert_err_named(session, name, cmd, params.clone(), code);
    }
}

pub fn add_graph_with_spec(doc: &mut ProjectDocument, id: &str, title: &str, spec: GraphSpec) {
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new(id),
        title: title.to_owned(),
        initialized: true,
        spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .expect("add graph sheet");
}

pub fn add_result(doc: &mut ProjectDocument, id: &str, src: &str, kind: AnalysisKind) {
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(id, src, kind).expect("AnalysisSpec")).expect("ResultSheet")).expect("add result sheet");
}

pub fn add_result_selected(doc: &mut ProjectDocument, id: &str, src: &str, kind: AnalysisKind, selected: Vec<usize>) {
    let mut spec = AnalysisSpec::new(id, src, kind).expect("AnalysisSpec");
    spec.selected_data_sets = selected;
    doc.add_result_sheet(ResultSheet::new(spec).expect("ResultSheet")).expect("add result sheet");
}

#[allow(clippy::too_many_arguments)]
pub fn paste_link_range(
    session: &mut Session,
    src: &str,
    dst: &str,
    r0: usize,
    c0: usize,
    r1: usize,
    c1: usize,
    dst_r: usize,
    dst_c: usize,
    link_id: &str,
) {
    ok_cmd(
        session,
        "table.pasteLink",
        json!({
            "source_sheet_id": src,
            "target_sheet_id": dst,
            "source_range": { "start": { "row": r0, "col": c0, "subcol": 0 }, "end": { "row": r1, "col": c1, "subcol": 0 } },
            "start_row": dst_r,
            "start_col": dst_c,
            "link_id": link_id
        }),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn paste_link_subcol(
    session: &mut Session,
    src: &str,
    dst: &str,
    r0: usize,
    c0: usize,
    s0: usize,
    r1: usize,
    c1: usize,
    s1: usize,
    link_id: &str,
) {
    ok_cmd(
        session,
        "table.pasteLink",
        json!({
            "source_sheet_id": src,
            "target_sheet_id": dst,
            "source_range": { "start": { "row": r0, "col": c0, "subcol": s0 }, "end": { "row": r1, "col": c1, "subcol": s1 } },
            "link_id": link_id
        }),
    );
}

pub fn mv_bubble_enc(
    x: usize,
    y: usize,
    color: ColorChannelMapping,
    size: SizeChannelMapping,
    label: Option<usize>,
    x_order: Option<LevelOrderSpec>,
) -> MultivariateGraphEncoding {
    MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: x,
        y_column: y,
        color,
        size,
        label_column: label,
        x_level_order_override: x_order,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    }
}

pub fn mk_graph(s: &mut Session, id: &str, src: &str, kind: &str) -> CommandOutcome {
    ok_cmd(s, "graph.create", json!({ "sheet_id": id, "data_sheet_id": src, "kind": kind }))
}

pub fn mk_data(s: &mut Session, id: &str, kind: &str, cols: usize, rows: usize) -> CommandOutcome {
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": id, "title": id, "kind": kind, "cols": cols, "rows": rows }))
}

pub fn run_stats(s: &mut Session, id: &str, src: &str, kind: &str) -> CommandOutcome {
    ok_cmd(s, "stats.run", json!({ "sheet_id": id, "source_sheet_id": src, "kind": kind }))
}

pub fn run_fit(s: &mut Session, id: &str, src: &str, kind: &str) -> CommandOutcome {
    ok_cmd(s, "fit.run", json!({ "sheet_id": id, "source_sheet_id": src, "kind": kind }))
}

pub fn set_calc(s: &mut Session, id: &str, title: &str, formula: &str) -> CommandOutcome {
    ok_cmd(s, "table.setCalculatedVariable", json!({ "sheet_id": id, "title": title, "formula": formula }))
}

pub fn convert_arch(s: &mut Session, id: &str, target: &str, allow_lossy: bool) -> CommandOutcome {
    ok_cmd(s, "table.convertArchetype", json!({ "sheet_id": id, "target_kind": target, "allow_lossy": allow_lossy }))
}

pub fn insert_col(s: &mut Session, id: &str, at_col: usize, title: &str) -> CommandOutcome {
    ok_cmd(s, "table.insertColumn", json!({ "sheet_id": id, "at_col": at_col, "title": title }))
}

pub fn set_cell(s: &mut Session, id: &str, row: usize, col: usize, value: Value) -> CommandOutcome {
    ok_cmd(s, "table.setCell", json!({ "sheet_id": id, "row": row, "col": col, "value": value }))
}

pub fn recode(s: &mut Session, id: &str, col: usize, mappings: Value) -> CommandOutcome {
    ok_cmd(s, "table.recodeLevels", json!({ "sheet_id": id, "col": col, "mappings": mappings }))
}

pub fn set_kind(s: &mut Session, id: &str, kind: &str, option_id: &str) -> CommandOutcome {
    ok_cmd(s, "graph.setKind", json!({ "sheet_id": id, "kind": kind, "option_id": option_id }))
}

pub fn apply_style_flags(s: &mut Session, id: &str, donor: &str, pal: bool, frame: bool, eb: bool, marks: bool) -> CommandOutcome {
    ok_cmd(
        s,
        "graph.applyStyleFrom",
        json!({
            "sheet_id": id, "donor_sheet_id": donor,
            "clone_palette": pal, "clone_frame_and_axes": frame,
            "clone_error_bars_and_legend": eb, "clone_marks_and_annotations": marks
        }),
    )
}
