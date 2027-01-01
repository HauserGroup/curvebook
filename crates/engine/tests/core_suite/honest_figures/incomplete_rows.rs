//! Rows that a figure cannot draw because a cell is blank, excluded or negative are announced.

use super::*;

const A: [f64; 9] = [1.0, 0.4, 0.5, 2.5, 0.9, 1.2, 1.4, 0.2, 2.1];
const LOW: [f64; 9] = [0.5, 0.1, 0.2, 1.5, 0.3, 0.7, 0.9, 0.1, 1.1];
const HIGH: [f64; 9] = [1.9, 0.8, 1.4, 3.5, 1.5, 2.2, 1.9, 0.9, 3.3];
/// Rows with one blank cell.
const HOLES: [usize; 2] = [2, 5];

/// A table with one value missing in each of `HOLES`, and with an empty last row.
fn table(s: &mut Session, kind: &str, holes: &[usize]) {
    let cols: Vec<Col> = [A, LOW, HIGH]
        .iter()
        .enumerate()
        .map(|(c, v)| {
            let mut col: Col = v.iter().enumerate().map(|(r, v)| (c != r % 2 || !holes.contains(&r)).then_some(*v)).collect();
            col.push(None);
            col
        })
        .collect();
    if kind == "column" {
        column_table(s, "d", &cols);
        return;
    }
    let cells = |c: &Col| c.iter().map(|v| v.map_or_else(|| json!(""), |v| json!(v))).collect::<Vec<_>>();
    let vars: Vec<(&str, &str, Vec<Value>)> =
        ["Effect", "Low", "High"].iter().zip(&cols).map(|(title, c)| (*title, "Continuous", cells(c))).collect();
    super::mv_table(s, "d", &vars);
}

#[test]
fn a_row_with_a_blank_cell_is_drawn_or_announced() {
    let mut r = Report::default();
    let cases = [
        ("multiple_variables", "diag.volcano"),
        ("multiple_variables", "diag.bland_altman"),
        ("multiple_variables", "diag.forest"),
        ("multiple_variables", "diag.pca_biplot"),
        ("multiple_variables", "diag.dendrogram"),
        ("multiple_variables", "diag.gap_statistic"),
        ("column", "diag.bland_altman"),
        ("column", "diag.forest"),
        ("column", "diag.pca_biplot"),
    ];
    for (kind, option) in cases {
        for holes in [&HOLES[..0], &HOLES[..1], &HOLES[..]] {
            let mut s = Session::new();
            table(&mut s, kind, holes);
            graph(&mut s, "g", "d", None, Some(option));
            let sc = scene(&s, "g");
            let case = format!("{option} from a {kind} table, {} rows with a blank", holes.len());
            r.cases += 1;
            assert!(!data_shapes(&sc).is_empty(), "{case}: nothing drawn, {}", warning_list(&sc));
            let counted = sc.warnings.iter().any(|w| w.message.starts_with(&format!("{} row(s) left out", holes.len())));
            if holes.is_empty() && says_data_missing(&sc) {
                r.push("FALSE_ALARM", case, format!("no row is missing, yet: {}", warning_list(&sc)));
            } else if !holes.is_empty() && !counted {
                r.push("SILENT_ROWS", case, format!("warnings: [{}]", warning_list(&sc)));
            }
        }
    }
    r.finish("rows with a blank cell", &[]);
}

#[test]
fn a_negative_slice_is_announced() {
    let mut r = Report::default();
    for (kind, option) in [("column", "parts.pie"), ("column", "parts.donut"), ("column", "parts.stacked_bar"), ("parts_of_whole", "parts.pie")] {
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": kind, "cols": 1, "rows": 4 }));
        fill_cells(&mut s, "d", &[vec![some(&[40.0, 30.0, -10.0, 30.0])]]);
        graph(&mut s, "g", "d", None, Some(option));
        let sc = scene(&s, "g");
        r.cases += 1;
        if !sc.warnings.iter().any(|w| w.message.contains("negative") || w.message.contains(">= 0")) {
            r.push("SILENT_SLICE", format!("{option} from a {kind} table"), format!("warnings: [{}]", warning_list(&sc)));
        }
    }
    r.finish("negative slices", &[]);
}
