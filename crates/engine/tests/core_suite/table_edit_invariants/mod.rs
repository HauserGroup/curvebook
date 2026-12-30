//! Editing a table's layout never changes which groups an analysis or graph compares.
//!
//! Sorting, blank rows and columns, reordered levels, renames, structural edits, templates,
//! merges, layouts, and simulations must preserve named group identity — or fail naming what is
//! missing.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use crate::prelude::*;

mod named_errors;
mod pipeline_and_reshape;
mod structure_edits;
mod workflows_and_hooks;
mod worlds_groups;
mod worlds_xy_mv;

/// Random edit sequences per table, on top of every single edit.
const SEQUENCES: usize = 12;
const SEQUENCE_LENGTH: usize = 4;

/// One table, the analyses and graphs built on it, and the edits that leave its data alone.
struct World {
    name: &'static str,
    base: Session,
    edits: Vec<Edit>,
}

#[derive(Clone)]
struct Edit {
    command: &'static str,
    params: Value,
    /// The names that the edit changes, old to new. `col` of a title change follows the old name.
    renames: Vec<(&'static str, &'static str)>,
    effect: Effect,
}

/// What an edit does to the data, and so what must stay the same.
#[derive(Clone, Copy, PartialEq)]
enum Effect {
    /// Nothing: every name and number stays.
    Layout,
    /// A new row with values: numbers change and names are added, but none is lost.
    FilledRow,
    /// A copy of a column: names are added, but none is lost.
    CopiedColumn,
    /// Leaves out the data of a group and brings it back: meanwhile nothing new is compared.
    ExcludeAndRestore,
}

fn edit(command: &'static str, params: Value) -> Edit {
    Edit { command, params, renames: Vec::new(), effect: Effect::Layout }
}

fn rename(command: &'static str, params: Value, old: &'static str, new: &'static str) -> Edit {
    Edit { command, params, renames: vec![(old, new)], effect: Effect::Layout }
}

/// Exclude every value of row or column `at` of table `d`, then include it again.
fn exclude(axis: &str, at: usize) -> Edit {
    Edit { command: "table.excludeCells", params: json!({ axis: at }), renames: Vec::new(), effect: Effect::ExcludeAndRestore }
}

fn filled_row(at: usize) -> Edit {
    Edit { command: "table.insertRows", params: json!({ "sheet_id": "d", "at_row": at, "count": 1 }), renames: Vec::new(), effect: Effect::FilledRow }
}

fn copied_column(col: usize) -> Edit {
    Edit {
        command: "table.duplicateColumn",
        params: json!({ "sheet_id": "d", "col": col, "title": "Copy" }),
        renames: Vec::new(),
        effect: Effect::CopiedColumn,
    }
}

/// Repeatable values without ties or exact patterns.
fn value(row: usize, col: usize, rep: usize) -> f64 {
    let wobble = ((row * 37 + col * 101 + rep * 59 + row * col * 13) % 97) as f64 / 97.0;
    12.0 + 1.9 * col as f64 + 0.6 * row as f64 + 2.3 * wobble
}

fn table(kind: &str, titles: &[&str], rows: usize, replicates: usize) -> Session {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": kind, "cols": titles.len(), "rows": rows, "replicates": replicates }));
    if !titles.is_empty() {
        ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "d", "titles": titles }));
    }
    s
}

fn fill(s: &mut Session, rows: usize, cols: usize, replicates: usize, cell: impl Fn(usize, usize, usize) -> Value) {
    let mut edits = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            for rep in 0..replicates {
                edits.push(json!({ "row": row, "col": col, "subcol": rep, "value": cell(row, col, rep) }));
            }
        }
    }
    ok_cmd(s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
}

/// Run `command` for each `(id, params)`, on table `d` unless the parameters name another source.
fn run_all(s: &mut Session, command: &str, analyses: &[(&str, Value)]) {
    let mut broken = Vec::new();
    for (id, params) in analyses {
        let mut all = json!({ "sheet_id": id, "source_sheet_id": "d" });
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        if let Err(err) = s.execute(command, all) {
            broken.push(format!("{id}: {err}"));
        }
    }
    assert!(broken.is_empty(), "these must work before any edit:\n{}", broken.join("\n"));
}

/// Graph of table `d` with a bracket over comparison number `nth` of `result`.
fn graph(s: &mut Session, id: &str, kind: &str, bracket: Option<(&str, usize)>) {
    ok_cmd(s, "graph.create", json!({ "sheet_id": id, "data_sheet_id": "d", "kind": kind }));
    if let Some((result, nth)) = bracket {
        let cells = |label: &str| kind != "grouped_bar" || label.contains(" | ") || label.contains(':');
        let pair = rs(s, result).pairwise_comparisons.iter().filter(|c| cells(&c.label_a)).nth(nth).unwrap();
        let (a, b) = (pair.group_a, pair.group_b);
        ok_cmd(s, "graph.addComparisonBrackets", json!({ "sheet_id": id, "result_sheet_id": result, "group_a": a, "group_b": b }));
    }
}

/// Text on graph `id` that quotes one number of a result, such as `Carla mean {{result:desc:2:mean}}`.
fn quote(s: &mut Session, id: &str, text: &str) {
    ok_cmd(s, "graph.addAnnotation", json!({ "sheet_id": id, "kind": "text", "text": text, "x_pt": 40, "y_pt": 40 }));
}

/// A parameter fixed to a number of another result.
fn quoted_scalar(result: &str, key: &str, number: usize) -> Value {
    json!({ "ResultScalar": { "result_sheet_id": result, "parameter_key": key, "data_set_index": number } })
}

/// Blank rows and columns at every position, and every sort that `sorts` lists.
fn layout_edits(rows: usize, cols: usize, sorts: &[Value]) -> Vec<Edit> {
    let mut out: Vec<Edit> = sorts
        .iter()
        .map(|sort| {
            let mut params = json!({ "sheet_id": "d" });
            params.as_object_mut().unwrap().extend(sort.as_object().unwrap().clone());
            edit("table.sortRows", params)
        })
        .collect();
    out.extend((0..=rows).map(|row| edit("table.insertRows", json!({ "sheet_id": "d", "at_row": row, "count": 1 + row % 2 }))));
    out.extend((0..=cols).map(|col| edit("table.insertColumn", json!({ "sheet_id": "d", "at_col": col, "title": "New" }))));
    out.extend((0..cols).map(copied_column));
    out
}

fn by_column(cols: &[usize]) -> Vec<Value> {
    cols.iter().flat_map(|col| ["asc", "desc"].map(|direction| json!({ "col": col, "direction": direction }))).collect()
}

/// What a reader learns from one result or graph: names with their numbers, never positions.
#[derive(Clone, Debug, PartialEq)]
enum Seen {
    /// Text that must be equal, with numbers that must agree within rounding.
    Facts(BTreeMap<String, Vec<f64>>),
    Failed(String),
}

fn column_name(doc: &ProjectDocument, sheet: &SheetId, col: usize) -> String {
    let data = doc.data_sheet(sheet).or_else(|| doc.result_sheet(sheet).and_then(|r| r.analyzable_data.as_ref()));
    data.and_then(|d| d.archetype.column_title(col)).map_or_else(|| format!("missing column {col}"), str::to_owned)
}

fn result_facts(doc: &ProjectDocument, res: &ResultSheet) -> Seen {
    if let ResultStatus::Failed { message, .. } = &res.status {
        return Seen::Failed(message.clone());
    }
    let mut facts: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for c in &res.pairwise_comparisons {
        // Reordered levels may swap the two sides, which only turns the sign around.
        let (a, b, sign) = if c.label_a <= c.label_b { (&c.label_a, &c.label_b, 1.0) } else { (&c.label_b, &c.label_a, -1.0) };
        facts.entry(format!("difference: {a} minus {b}")).or_default().push(sign * c.estimate_diff.unwrap_or(f64::NAN));
        facts.entry(format!("P: {a} and {b}")).or_default().push(c.raw_p_or_q);
    }
    let source = res.analysis.source_sheet_id.as_ref();
    for label in res.tabs.iter().filter(|tab| tab.id == "curve_parameter_contrasts").flat_map(|tab| &tab.row_labels) {
        facts.insert(format!("contrast {label}"), Vec::new());
    }
    // These numbers count groups, not columns.
    let by_column = source.filter(|_| match &res.analysis.kind {
        AnalysisKind::Survival(_) | AnalysisKind::CompetingRisks(_) => false,
        AnalysisKind::TwoGroupComparison(two) => two.mv_group_column.is_none(),
        AnalysisKind::NonlinearRegression(fit) => fit.mv_group_columns.is_empty() && fit.plot_distribution.is_none() && !fit.plot_function_only,
        _ => true,
    });
    for entry in &res.scalars {
        // Durbin-Watson is about the order of the rows.
        // The leading contrast is whichever comes first.
        // RowCount reflects physical table row count (blank rows change it without changing fractions).
        if ["Durbin", "contrast_leading", "RowCount"].iter().any(|prefix| entry.key.starts_with(prefix)) {
            continue;
        }
        // Turning the two groups around swaps the limits of their difference.
        if by_column.is_none() && ["CILower", "CIUpper"].contains(&entry.key.as_str()) {
            continue;
        }
        let column = by_column.zip(entry.data_set_index).map(|(sheet, col)| column_name(doc, sheet, col));
        if column.as_deref() == Some("New") {
            continue;
        }
        let of = column.map_or_else(String::new, |name| format!(" of {name}"));
        // Reordered levels may turn a sign around; the comparisons above check the direction.
        // `[DS2]` is the position of a curve.
        let key = entry.key.split(" [DS").next().unwrap_or_default();
        facts.entry(format!("{key}{of}")).or_default().push(entry.value.abs());
    }
    if let Some(data) = &res.analyzable_data {
        for col in 0..data.archetype.column_count() {
            let mut values = Vec::new();
            for row in 0..data.archetype.row_count() {
                for rep in 0..3 {
                    values.extend(data.cell(CellCoord::new(row, col, rep)).and_then(|cell| cell.active_number()));
                }
            }
            if !values.is_empty() {
                facts.insert(format!("column {}", column_name(doc, &res.id, col)), values);
            }
        }
    }
    for values in facts.values_mut() {
        values.sort_by(f64::total_cmp);
    }
    Seen::Facts(facts)
}

fn graph_facts(doc: &ProjectDocument, graph: &GraphSheet) -> Seen {
    let mut facts = BTreeMap::new();
    for series in &graph.spec.series {
        let name = column_name(doc, &series.source_sheet_id, series.data_set_index);
        if let Some(overlay) = &series.regression_overlay {
            facts.insert(format!("{name} shows the fit of {}", overlay.result_sheet_id), Vec::new());
        }
        if name != "New" {
            facts.insert(format!("series {name}"), Vec::new());
        }
    }
    for bracket in &graph.spec.comparisons {
        let Some(res) = doc.result_sheet(&bracket.result_sheet_id) else { continue };
        if matches!(res.status, ResultStatus::Failed { .. }) {
            facts.insert(String::from("bracket on a failed result"), Vec::new());
            continue;
        }
        let pair = BTreeSet::from([bracket.group_a, bracket.group_b]);
        let named = res.pairwise_comparisons.iter().find(|c| BTreeSet::from([c.group_a, c.group_b]) == pair);
        let names = named.map_or_else(
            || String::from("nothing"),
            |c| BTreeSet::from([c.label_a.as_str(), c.label_b.as_str()]).into_iter().collect::<Vec<_>>().join(" and "),
        );
        facts.insert(format!("bracket over {names}"), named.map(|c| c.raw_p_or_q).into_iter().collect());
    }
    for annotation in &graph.spec.annotations {
        let GraphAnnotation::TextBox { markdown, .. } = annotation else { continue };
        let name = markdown.split("{{").next().unwrap_or_default().trim();
        facts.insert(format!("text {name}"), extract_template_hooks(markdown).iter().filter_map(|hook| quoted_value(doc, hook)).collect());
    }
    Seen::Facts(facts)
}

/// The number that `hook` quotes.
fn quoted_value(doc: &ProjectDocument, hook: &HookSource) -> Option<f64> {
    let HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } = hook else { return None };
    let scalars = &doc.result_sheet(result_sheet_id)?.scalars;
    scalars.iter().find(|s| s.key.eq_ignore_ascii_case(parameter_key) && s.data_set_index == *data_set_index).map(|s| s.value)
}

fn look(s: &Session) -> BTreeMap<String, Seen> {
    let doc = s.document();
    let results = doc.result_sheets.iter().map(|r| (r.id.to_string(), result_facts(doc, r)));
    let graphs = doc.graph_sheets.iter().map(|g| (g.id.to_string(), graph_facts(doc, g)));
    results.chain(graphs).collect()
}

/// `seen` with the names that an edit gave.
fn renamed(seen: &BTreeMap<String, Seen>, renames: &[(&str, &str)]) -> BTreeMap<String, Seen> {
    let mut out = seen.clone();
    for (old, new) in renames {
        for facts in out.values_mut() {
            let Seen::Facts(map) = facts else { continue };
            let mut moved: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for (name, values) in std::mem::take(map) {
                // The words of a graph text are the user's own.
                let mut name = if name.starts_with("text ") { name } else { name.replace(old, new) };
                let mut values = values;
                // The two sides of a comparison are named in alphabetical order.
                for (prefix, between) in [("difference: ", " minus "), ("P: ", " and "), ("bracket over ", " and ")] {
                    let pair = name.strip_prefix(prefix).and_then(|pair| pair.split_once(between)).map(|(a, b)| (a.to_owned(), b.to_owned()));
                    if let Some((a, b)) = pair.filter(|(a, b)| a > b) {
                        name = format!("{prefix}{b}{between}{a}");
                        if prefix == "difference: " {
                            values.iter_mut().for_each(|v| *v = -*v);
                        }
                    }
                }
                values.sort_by(f64::total_cmp);
                moved.insert(name, values);
            }
            *map = moved;
        }
    }
    out
}

fn close(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a == b || (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1e-3)
}

/// The first difference between two looks at one result, or `None`.
fn difference(before: &Seen, after: &Seen) -> Option<String> {
    match (before, after) {
        (Seen::Facts(before), Seen::Facts(after)) => {
            let missing: Vec<&String> = before.keys().filter(|k| !after.contains_key(*k)).collect();
            let extra: Vec<&String> = after.keys().filter(|k| !before.contains_key(*k)).collect();
            if !missing.is_empty() || !extra.is_empty() {
                return Some(format!("lost {:?}, gained {:?}", &missing[..missing.len().min(4)], &extra[..extra.len().min(4)]));
            }
            before.iter().find_map(|(name, old)| {
                let new = &after[name];
                let same = old.len() == new.len() && old.iter().zip(new).all(|(a, b)| close(*a, *b));
                (!same).then(|| format!("{name}: {old:?} became {new:?}"))
            })
        }
        // A failure is a correct answer when it names the blank column, or clearly explains
        // grouped three-way ANOVA's structural 4-column requirement (F6).
        (Seen::Facts(_), Seen::Failed(message)) => {
            let acceptable =
                message.contains("New") || (message.contains("requires exactly 4 columns") && message.contains("explicitly select 4 columns"));
            (!acceptable).then(|| format!("now fails: {message}"))
        }
        _ => None,
    }
}

fn describe(edits: &[Edit]) -> String {
    edits.iter().map(|e| format!("{} {}", e.command, e.params)).collect::<Vec<_>>().join("; ")
}

/// Apply one edit. A refused edit changes nothing, which is also a correct answer.
fn apply(s: &mut Session, e: &Edit) -> bool {
    let mut params = e.params.clone();
    if let ("table.setGroupTitles", [(old, _)]) = (e.command, e.renames.as_slice()) {
        let table = &ds(s, "d").archetype;
        let Some(col) = (0..table.column_count()).find(|col| table.column_title(*col) == Some(*old)) else { return false };
        params["col"] = json!(col);
    }
    if s.execute(e.command, params).is_err() {
        return false;
    }
    if e.effect == Effect::FilledRow {
        let row = e.params["at_row"].as_u64().unwrap() as usize;
        let table = &ds(s, "d").archetype;
        // Untitled rows are named by position, so the new row needs a name of its own.
        let mut titles: Vec<String> = table.row_titles().to_vec();
        titles.resize(table.row_count(), String::new());
        titles[row] = format!("Extra {}", table.row_count());
        let reps = subcolumns(s);
        let cells: Vec<Value> = (0..table.column_count())
            .filter(|col| table.column_title(*col) != Some("New"))
            .flat_map(|col| (0..reps).map(move |rep| json!({ "row": row, "col": col, "subcol": rep, "value": 3.0 + value(row + 5, col, rep) })))
            .collect();
        ok_cmd(s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": titles }));
        ok_cmd(s, "table.setCells", json!({ "sheet_id": "d", "edits": cells }));
    }
    true
}

/// Exclude or include all values of the row or column that `params` names.
fn set_excluded(s: &mut Session, params: &Value, excluded: bool) {
    let table = &ds(s, "d").archetype;
    let (rows, cols) = (table.row_count(), table.column_count());
    if let Some(level) = params.get("level").and_then(Value::as_str) {
        // All responses of one dose; both columns are found by name because edits move them.
        let named = |name: &str| (0..cols).find(|col| table.column_title(*col) == Some(name)).unwrap();
        let (response, dose) = (named("Response"), named("Dose"));
        let holds = |row: &usize| cell_val(s, "d", *row, dose, 0).is_some_and(|c| c.value == CellValue::Text(level.to_owned()));
        let cells: Vec<Value> = (0..rows).filter(holds).map(|row| json!({ "row": row, "col": response })).collect();
        if !cells.is_empty() {
            ok_cmd(s, "table.excludeCells", json!({ "sheet_id": "d", "cells": cells, "excluded": excluded }));
        }
        return;
    }
    let line = |axis: &str| params.get(axis).and_then(Value::as_u64).map(|at| at as usize);
    let (rows, cols) = match (line("row"), line("col")) {
        (Some(row), _) => (row..row + 1, 0..cols),
        (_, Some(col)) => (0..rows, col..col + 1),
        _ => (0..0, 0..0),
    };
    let reps = subcolumns(s);
    let cells: Vec<Value> =
        rows.flat_map(|row| cols.clone().flat_map(move |col| (0..reps).map(move |rep| json!({ "row": row, "col": col, "subcol": rep })))).collect();
    ok_cmd(s, "table.excludeCells", json!({ "sheet_id": "d", "cells": cells, "excluded": excluded }));
}

fn subcolumns(s: &Session) -> usize {
    (0..3).filter(|rep| ds(s, "d").cell(CellCoord::new(0, 0, *rep)).is_some()).count().max(1)
}

/// Comparisons in `after` that `before` did not have.
fn new_comparisons(before: &Seen, after: &Seen) -> Option<String> {
    let (Seen::Facts(before), Seen::Facts(after)) = (before, after) else { return None };
    let gained: Vec<&String> = after.keys().filter(|k| (k.starts_with("P: ") || k.starts_with("contrast ")) && !before.contains_key(*k)).collect();
    (!gained.is_empty()).then(|| format!("without that data it compares {:?}", &gained[..gained.len().min(4)]))
}

/// Comparisons and brackets in `before` that `after` lost, or a failure.
fn lost_comparisons(before: &Seen, after: &Seen) -> Option<String> {
    match (before, after) {
        (Seen::Facts(before), Seen::Facts(after)) => {
            let named = |k: &&String| {
                k.starts_with("text ") || k.starts_with("P: ") || k.starts_with("contrast ") || k.starts_with("bracket ") || k.starts_with("series ")
            };
            let lost: Vec<&String> = before.keys().filter(named).filter(|k| !after.contains_key(*k)).collect();
            let now: Vec<&String> = after.keys().filter(named).filter(|k| !before.contains_key(*k)).collect();
            (!lost.is_empty()).then(|| format!("with more data it lost {:?}, gained {:?}", &lost[..lost.len().min(4)], &now[..now.len().min(4)]))
        }
        _ => difference(before, after),
    }
}

fn compare_all(before: &BTreeMap<String, Seen>, after: &BTreeMap<String, Seen>, by: fn(&Seen, &Seen) -> Option<String>) -> Vec<(String, String)> {
    let compare = |(id, before): (&String, &Seen)| {
        let problem = after.get(id).map_or_else(|| Some(String::from("is gone")), |after| by(before, after))?;
        Some((id.clone(), problem))
    };
    before.iter().filter_map(compare).collect()
}

/// Apply `edits` in order and list every result or graph that no longer says the same.
fn check(world: &World, edits: &[Edit]) -> Vec<(String, String)> {
    let mut s = Session::from_document(world.base.document().clone());
    let mut expected = look(&s);
    for (step, e) in edits.iter().enumerate() {
        let mut wrong = Vec::new();
        if e.effect == Effect::ExcludeAndRestore {
            set_excluded(&mut s, &e.params, true);
            wrong = compare_all(&expected, &look(&s), new_comparisons);
            set_excluded(&mut s, &e.params, false);
        } else if apply(&mut s, e) {
            expected = renamed(&expected, &e.renames);
        }
        let now = look(&s);
        if matches!(e.effect, Effect::FilledRow | Effect::CopiedColumn) {
            wrong.extend(compare_all(&expected, &now, lost_comparisons));
            expected = now;
        } else {
            wrong.extend(compare_all(&expected, &now, difference));
        }
        if !wrong.is_empty() {
            let steps = describe(&edits[..=step]);
            return wrong.into_iter().map(|(id, problem)| (id, format!("{steps} -> {problem}"))).collect();
        }
    }
    Vec::new()
}

/// Every single edit, then random sequences. Reports the first case for each result or graph.
///
/// `known` lists open findings as `(result, finding)`. Each must still show, so that a fix removes it here.
fn guard(world: &World, known: &[(&str, &str)]) {
    let mut sequences: Vec<Vec<Edit>> = world.edits.iter().map(|e| vec![e.clone()]).collect();
    let mut state = 0x9E37_79B9_u64;
    for _ in 0..SEQUENCES {
        let sequence = (0..SEQUENCE_LENGTH).map(|_| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            world.edits[(state >> 33) as usize % world.edits.len()].clone()
        });
        sequences.push(sequence.collect());
    }
    let mut first: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for sequence in &sequences {
        for (id, problem) in check(world, sequence) {
            first.entry(id).or_insert((0, problem)).0 += 1;
        }
    }
    println!("{}: {} edit sequences on {} results and graphs", world.name, sequences.len(), look(&world.base).len());
    for (id, finding) in known {
        assert!(first.remove(*id).is_some(), "{} / {id}: {finding} no longer shows; remove it from the known findings", world.name);
    }
    let report: Vec<String> = first.iter().map(|(id, (count, problem))| format!("{} / {id} ({count} cases): {problem}", world.name)).collect();
    assert!(report.is_empty(), "{} results or graphs changed their meaning:\n{}", report.len(), report.join("\n"));
}

/// Compile-time exhaustive classifier over all 33 [`AnalysisKind`] variants (zero `_ =>` wildcard!).
/// Adding a new `AnalysisKind` variant breaks compilation here until explicitly guarded.
fn analysis_kind_bucket(kind: &AnalysisKind) -> &'static str {
    match kind {
        AnalysisKind::Transform(_) => "Transform",
        AnalysisKind::DescriptiveStats(_) => "DescriptiveStats",
        AnalysisKind::OutlierDetection(_) => "OutlierDetection",
        AnalysisKind::TwoGroupComparison(_) => "TwoGroupComparison",
        AnalysisKind::BlandAltman(_) => "BlandAltman",
        AnalysisKind::MultipleRowTTests(_) => "MultipleRowTTests",
        AnalysisKind::PassingBablok(_) => "PassingBablok",
        AnalysisKind::OneWayAnova(_) => "OneWayAnova",
        AnalysisKind::FactorialAnova(_) => "FactorialAnova",
        AnalysisKind::NestedComparison(_) => "NestedComparison",
        AnalysisKind::Contingency(_) => "Contingency",
        AnalysisKind::Survival(_) => "Survival",
        AnalysisKind::RocCurve(_) => "RocCurve",
        AnalysisKind::GeneralizedLinearModel(_) => "GeneralizedLinearModel",
        AnalysisKind::Multivariate(_) => "Multivariate",
        AnalysisKind::LinearRegression(_) => "LinearRegression",
        AnalysisKind::NonlinearRegression(_) => "NonlinearRegression",
        AnalysisKind::FitSplineLowess(_) => "FitSplineLowess",
        AnalysisKind::PValueStack(_) => "PValueStack",
        AnalysisKind::PowerAnalysis(_) => "PowerAnalysis",
        AnalysisKind::SimpleLogisticRegression(_) => "SimpleLogisticRegression",
        AnalysisKind::LeveneTest(_) => "LeveneTest",
        AnalysisKind::AreaUnderCurve(_) => "AreaUnderCurve",
        AnalysisKind::ImportedSnapshot(_) => "ImportedSnapshot",
        AnalysisKind::RowStatistics(_) => "RowStatistics",
        AnalysisKind::FractionOfTotal(_) => "FractionOfTotal",
        AnalysisKind::CurveCalculus(_) => "CurveCalculus",
        AnalysisKind::MonteCarloSimulation(_) => "MonteCarloSimulation",
        AnalysisKind::FrequencyDistribution(_) => "FrequencyDistribution",
        AnalysisKind::Ancova(_) => "Ancova",
        AnalysisKind::Manova(_) => "Manova",
        AnalysisKind::CompetingRisks(_) => "CompetingRisks",
        AnalysisKind::CochranMantelHaenszel(_) => "CochranMantelHaenszel",
    }
}

/// Compile-time exhaustive classifier over all 8 [`TransformAnalysisSpec`] variants (zero `_ =>`).
fn transform_kind_bucket(tx: &TransformAnalysisSpec) -> &'static str {
    match tx {
        TransformAnalysisSpec::Math { .. } => "Math",
        TransformAnalysisSpec::Normalize { .. } => "Normalize",
        TransformAnalysisSpec::RemoveBaseline { .. } => "RemoveBaseline",
        TransformAnalysisSpec::Transpose { .. } => "Transpose",
        TransformAnalysisSpec::PruneRows { .. } => "PruneRows",
        TransformAnalysisSpec::SelectAndTransform { .. } => "SelectAndTransform",
        TransformAnalysisSpec::Simulate { .. } => "Simulate",
        TransformAnalysisSpec::RandomSample { .. } => "RandomSample",
    }
}

const ALL_ANALYSIS_BUCKETS: [&str; 33] = [
    "Transform",
    "DescriptiveStats",
    "OutlierDetection",
    "TwoGroupComparison",
    "BlandAltman",
    "MultipleRowTTests",
    "PassingBablok",
    "OneWayAnova",
    "FactorialAnova",
    "NestedComparison",
    "Contingency",
    "Survival",
    "RocCurve",
    "GeneralizedLinearModel",
    "Multivariate",
    "LinearRegression",
    "NonlinearRegression",
    "FitSplineLowess",
    "PValueStack",
    "PowerAnalysis",
    "SimpleLogisticRegression",
    "LeveneTest",
    "AreaUnderCurve",
    "ImportedSnapshot",
    "RowStatistics",
    "FractionOfTotal",
    "CurveCalculus",
    "MonteCarloSimulation",
    "FrequencyDistribution",
    "Ancova",
    "Manova",
    "CompetingRisks",
    "CochranMantelHaenszel",
];

const ALL_TRANSFORM_BUCKETS: [&str; 8] =
    ["Math", "Normalize", "RemoveBaseline", "Transpose", "PruneRows", "SelectAndTransform", "Simulate", "RandomSample"];

/// Compile-time + runtime completeness guard: every one of the 33 `AnalysisKind` variants and 8
/// `TransformAnalysisSpec` variants must be instantiated and verified in the `table-edits` guard.
#[test]
fn every_analysis_kind_and_transform_is_accounted_for_in_guard() {
    let mut seen_analyses: BTreeSet<&'static str> = BTreeSet::new();
    let mut seen_transforms: BTreeSet<&'static str> = BTreeSet::new();

    let sessions = [
        worlds_groups::column_world().base,
        worlds_groups::pair_world().base,
        worlds_groups::grouped_world().base,
        worlds_groups::contingency_world().base,
        worlds_groups::nested_world().base,
        worlds_groups::parts_of_whole_world().base,
        worlds_groups::extended_column_world().base,
        worlds_groups::pvalue_stack_world().base,
        worlds_groups::row_stats_world().base,
        worlds_xy_mv::small_xy_world("one Y", &["Alfa"]).base,
        worlds_xy_mv::xy_world().base,
        worlds_xy_mv::survival_world().base,
        worlds_xy_mv::variables_world().base,
        worlds_xy_mv::extended_xy_world().base,
        worlds_xy_mv::simple_logistic_world().base,
        worlds_xy_mv::extended_mv_world().base,
        worlds_xy_mv::hooked_simulate_and_distribution_world().base,
        workflows_and_hooks::standalone_and_monte_carlo_world(),
    ];

    for session in &sessions {
        for res in &session.document().result_sheets {
            seen_analyses.insert(analysis_kind_bucket(&res.analysis.kind));
            if let AnalysisKind::Transform(tx) = &res.analysis.kind {
                seen_transforms.insert(transform_kind_bucket(tx));
            }
        }
    }

    let missing_analyses: Vec<&str> = ALL_ANALYSIS_BUCKETS.iter().copied().filter(|b| !seen_analyses.contains(b)).collect();
    let missing_transforms: Vec<&str> = ALL_TRANSFORM_BUCKETS.iter().copied().filter(|b| !seen_transforms.contains(b)).collect();
    assert!(
        missing_analyses.is_empty() && missing_transforms.is_empty(),
        "table-edits guard is missing coverage for AnalysisKind={missing_analyses:?}, TransformAnalysisSpec={missing_transforms:?}"
    );
}
