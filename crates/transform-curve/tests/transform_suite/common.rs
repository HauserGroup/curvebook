#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{Cell, CellValue, DataSheet, SubcolumnMode, TableArchetype, XColumnMode, XyTable};

pub struct Xy3Col<'a> {
    pub title: &'a str,
    pub triples: &'a [[Option<f64>; 3]],
    pub excl_primary: &'a [bool],
}

pub fn xy_single(id: &str, xs: &[f64], ys: &[&[f64]]) -> DataSheet {
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, ys.len(), xs.len()).unwrap();
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
    }
    for (c, col) in ys.iter().enumerate() {
        for (r, &y) in col.iter().enumerate() {
            xy.data_sets[c].cells[r][0] = Cell::number(y);
        }
    }
    DataSheet::new(id, format!("Sheet {id}"), TableArchetype::Xy(xy)).unwrap()
}

pub fn xy_3sub(id: &str, mode: SubcolumnMode, xs: &[f64], cols: &[Xy3Col<'_>]) -> DataSheet {
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, mode, cols.len(), xs.len()).unwrap();
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
    }
    for (c, col) in cols.iter().enumerate() {
        xy.data_sets[c].title = col.title.to_owned();
        for (r, vals) in col.triples.iter().enumerate() {
            let ex = col.excl_primary.get(r).copied().unwrap_or(false);
            xy.data_sets[c].cells[r] = vec![
                vals[0].map_or_else(|| Cell { value: CellValue::Empty, excluded: ex }, |v| Cell { value: CellValue::Number(v), excluded: ex }),
                vals[1].map_or_else(Cell::empty, Cell::number),
                vals[2].map_or_else(Cell::empty, Cell::number),
            ];
        }
    }
    DataSheet::new(id, format!("Sheet {id}"), TableArchetype::Xy(xy)).unwrap()
}

pub fn xy_3sub_clean(id: &str, mode: SubcolumnMode, xs: &[f64], cols: &[(&str, &[[Option<f64>; 3]])]) -> DataSheet {
    let specs: Vec<Xy3Col<'_>> = cols.iter().map(|&(title, triples)| Xy3Col { title, triples, excl_primary: &[] }).collect();
    xy_3sub(id, mode, xs, &specs)
}
