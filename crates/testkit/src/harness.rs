//! Shared test harness primitives (`TempDirGuard`, `assert_close`, `assert_rel_close`,
//! `find_tool_on_path`) and reusable `DataSheet` fixtures
//! for CurveBook integration tests.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, DocError, SheetId, SubcolumnMode, TableArchetype, XyTable};

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

/// RAII temporary directory removed on drop.
///
/// Each directory name embeds the process ID and an atomic sequence counter so concurrent
/// test threads and processes never collide.
#[derive(Debug)]
pub struct TempDirGuard {
    path: PathBuf,
    #[cfg(unix)]
    restore_writable: Vec<PathBuf>,
}

impl TempDirGuard {
    /// Create a unique temporary directory under `std::env::temp_dir()` tagged with `label`.
    ///
    /// # Errors
    /// Returns an I/O error if creating the directory fails.
    pub fn new(label: &str) -> std::io::Result<Self> {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let clean: String = label.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' }).collect();
        let name =
            if clean.is_empty() { format!("cb-test-{}-{seq}", std::process::id()) } else { format!("cb-{clean}-{}-{seq}", std::process::id()) };
        let path = std::env::temp_dir().join(name);
        if path.exists() {
            let _ = std::fs::remove_dir_all(&path);
        }
        std::fs::create_dir_all(&path)?;
        Ok(Self {
            path,
            #[cfg(unix)]
            restore_writable: Vec::new(),
        })
    }

    /// Create a unique temporary directory under `std::env::temp_dir()` tagged with `prefix`
    /// and canonicalize its path (falling back to the raw path if canonicalization fails).
    ///
    /// # Errors
    /// Returns an I/O error if creating the directory fails.
    pub fn new_canonical(prefix: &str) -> std::io::Result<Self> {
        let mut guard = Self::new(prefix)?;
        if let Ok(canonical) = std::fs::canonicalize(&guard.path) {
            guard.path = canonical;
        }
        Ok(guard)
    }

    /// Return the path to the managed temporary directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Return `self.path().join(name)`.
    #[must_use]
    pub fn child(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Record a subdirectory whose permissions should be restored to `0o755` before cleanup on drop.
    #[cfg(unix)]
    pub fn track_chmod_restore(&mut self, dir: PathBuf) {
        self.restore_writable.push(dir);
    }
}

impl AsRef<Path> for TempDirGuard {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for dir in &self.restore_writable {
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
            }
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub use crate::metrics::{assert_close, assert_rel_close};

/// Fallible absolute-tolerance check returning a formatted error instead of panicking.
///
/// # Errors
/// Returns `Err(String)` when `actual`, `expected`, or `tol` is non-finite, `tol < 0.0`,
/// or `|actual - expected| > tol`.
pub fn check_close(actual: f64, expected: f64, tol: f64, label: &str) -> Result<(), String> {
    if !crate::metrics::approx_eq(actual, expected, tol, 0.0) {
        return Err(format!("{label}: expected {expected} +/- {tol}, got {actual}"));
    }
    Ok(())
}

/// RAII workspace pair (`workdir` + sibling `outside` directory) inside a managed [`TempDirGuard`].
#[derive(Debug)]
pub struct WorkdirPairGuard {
    _guard: TempDirGuard,
    /// Root temporary directory containing both `workdir` and `outside`.
    pub root: PathBuf,
    /// Confined working directory (`root/workdir`).
    pub workdir: PathBuf,
    /// Sibling directory outside `workdir` (`root/outside`).
    pub outside: PathBuf,
}

impl WorkdirPairGuard {
    /// Create a fresh temporary root containing empty `workdir/` and `outside/` subdirectories.
    ///
    /// # Errors
    /// Returns an I/O error if creating the root or either subdirectory fails.
    pub fn new(label: &str) -> std::io::Result<Self> {
        let guard = TempDirGuard::new(label)?;
        let root = guard.path().to_path_buf();
        let workdir = root.join("workdir");
        let outside = root.join("outside");
        std::fs::create_dir_all(&workdir)?;
        std::fs::create_dir_all(&outside)?;
        Ok(Self { _guard: guard, root, workdir, outside })
    }
}

/// Locate an external CLI tool on `PATH` (with a macOS `/Library/TeX/texbin` fallback for TeX engines).
#[must_use]
pub fn find_tool_on_path(bin: &str) -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH")
        && let Some(p) = std::env::split_paths(&path_var).map(|d| d.join(bin)).find(|c| c.is_file())
    {
        return Some(p);
    }
    let texbin = Path::new("/Library/TeX/texbin").join(bin);
    texbin.is_file().then_some(texbin)
}

/// Build a `Column` [`DataSheet`] with an explicit [`ColumnDesignHint`].
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`ColumnTable`] or [`DataSheet`] fails.
pub fn column_sheet_with_hint(id: &str, title: &str, hint: ColumnDesignHint, cols: &[(&str, &[f64])]) -> Result<DataSheet, DocError> {
    let rows = cols.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1).max(1);
    let mut table = ColumnTable::new(hint, cols.len().max(1), rows)?;
    for (ds, (name, vals)) in table.data_sets.iter_mut().zip(cols.iter()) {
        ds.title = (*name).to_owned();
        for (row, &v) in ds.cells.iter_mut().zip(vals.iter()) {
            row[0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Column(table))
}

/// Build an unpaired `Column` [`DataSheet`] from `(title, values)` columns.
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`ColumnTable`] or [`DataSheet`] fails.
pub fn column_sheet(id: &str, title: &str, cols: &[(&str, &[f64])]) -> Result<DataSheet, DocError> {
    column_sheet_with_hint(id, title, ColumnDesignHint::UnpairedReplicates, cols)
}

/// Build a `Column` [`DataSheet`] with optional numeric cells (missing cells stay empty).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`ColumnTable`] or [`DataSheet`] fails.
pub fn column_sheet_opts(id: &str, title: &str, hint: ColumnDesignHint, cols: &[(&str, &[Option<f64>])]) -> Result<DataSheet, DocError> {
    let rows = cols.iter().map(|(_, vs)| vs.len()).max().unwrap_or(1).max(1);
    let mut table = ColumnTable::new(hint, cols.len().max(1), rows)?;
    for (ds, (name, vals)) in table.data_sets.iter_mut().zip(cols.iter()) {
        ds.title = (*name).to_owned();
        for (row, &opt) in ds.cells.iter_mut().zip(vals.iter()) {
            if let Some(v) = opt {
                row[0] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Column(table))
}

/// Build a single-replicate `XY` [`DataSheet`].
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`XyTable`] or [`DataSheet`] fails.
pub fn xy_sheet(id: &str, title: &str, x_title: &str, xs: &[f64], ys: &[(&str, &[f64])]) -> Result<DataSheet, DocError> {
    let rows = xs.len().max(ys.iter().map(|(_, vs)| vs.len()).max().unwrap_or(0)).max(1);
    let mut table = XyTable::new(SubcolumnMode::Single, ys.len().max(1), rows)?;
    table.x_title = x_title.to_owned();
    for (i, &x) in xs.iter().enumerate() {
        table.x_cells[i][0] = Cell::number(x);
    }
    for (ds, (name, vals)) in table.data_sets.iter_mut().zip(ys.iter()) {
        ds.title = (*name).to_owned();
        for (row, &v) in ds.cells.iter_mut().zip(vals.iter()) {
            row[0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Xy(table))
}

/// Build a raw-replicates `XY` [`DataSheet`] (collapsing to `SubcolumnMode::Single` when max replicates is 1).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`XyTable`] or [`DataSheet`] fails.
pub fn xy_replicates_sheet(id: &str, title: &str, x_title: &str, xs: &[f64], ys: &[(&str, &[&[f64]])]) -> Result<DataSheet, DocError> {
    let reps = ys.iter().flat_map(|(_, rows)| rows.iter().map(|r| r.len())).max().unwrap_or(1).max(1);
    let mode = if reps == 1 { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(reps) };
    let rows = xs.len().max(ys.iter().map(|(_, r)| r.len()).max().unwrap_or(0)).max(1);
    let mut table = XyTable::new(mode, ys.len().max(1), rows)?;
    table.x_title = x_title.to_owned();
    for (i, &x) in xs.iter().enumerate() {
        table.x_cells[i][0] = Cell::number(x);
    }
    for (ds, (name, ds_rows)) in table.data_sets.iter_mut().zip(ys.iter()) {
        ds.title = (*name).to_owned();
        for (r, vals) in ds_rows.iter().enumerate() {
            for (s, &v) in vals.iter().enumerate() {
                ds.cells[r][s] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Xy(table))
}

/// Standard 10-point 4PL dose-response `XY` fixture (`Y = 10 + 90 / (1 + 10^((-6.5 - X) * 1.1))`, 2 replicates).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`XyTable`] or [`DataSheet`] fails.
pub fn xy_4pl_sheet(id: &str) -> Result<DataSheet, DocError> {
    let xs = [-9.5_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(2), 1, xs.len())?;
    table.x_title = String::from("Log10 Concentration (M)");
    let ds0 = &mut table.data_sets[0];
    ds0.title = String::from("Compound A");
    for ((&x, x_row), row) in xs.iter().zip(table.x_cells.iter_mut()).zip(ds0.cells.iter_mut()) {
        x_row[0] = Cell::number(x);
        let y_true = 10.0 + 90.0 / (1.0 + 10.0_f64.powf((-6.5 - x) * 1.1));
        row[0] = Cell::number(y_true - 0.8);
        row[1] = Cell::number(y_true + 0.8);
    }
    DataSheet::new(SheetId::new(id), "Dose Response", TableArchetype::Xy(table))
}

/// Three-group unpaired column fixture (`Ctrl`, `Low`, `High`, 5 replicates each).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`DataSheet`] fails.
pub fn three_group_column_sheet(id: &str) -> Result<DataSheet, DocError> {
    let cols: [(&str, [f64; 5]); 3] =
        [("Ctrl", [10.0, 11.0, 12.0, 9.5, 10.5]), ("Low", [14.0, 15.0, 14.5, 16.0, 15.5]), ("High", [22.0, 23.0, 21.5, 24.0, 22.5])];
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len(), 5)?;
    for (ds, (title, vals)) in table.data_sets.iter_mut().zip(cols) {
        ds.title = title.to_owned();
        for (row, v) in ds.cells.iter_mut().zip(vals) {
            row[0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), "ThreeGroup", TableArchetype::Column(table))
}

/// Three-group repeated-measures column fixture (`Baseline`, `DoseA`, `DoseB`, 5 matched subjects).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`DataSheet`] fails.
pub fn rm_three_group_column_sheet(id: &str) -> Result<DataSheet, DocError> {
    let cols: [(&str, [f64; 5]); 3] =
        [("Baseline", [10.0, 11.2, 9.8, 10.6, 12.1]), ("DoseA", [13.0, 14.8, 12.6, 13.9, 15.4]), ("DoseB", [19.0, 20.5, 18.4, 19.7, 21.8])];
    let mut table = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, cols.len(), 5)?;
    for (ds, (title, vals)) in table.data_sets.iter_mut().zip(cols) {
        ds.title = title.to_owned();
        for (row, v) in ds.cells.iter_mut().zip(vals) {
            row[0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), "RmCol", TableArchetype::Column(table))
}

/// Two-dataset 10-point 4PL dose-response XY fixture (`Wildtype_A`, `Mutant_B`, 2 replicates per X).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`DataSheet`] fails.
pub fn two_dataset_4pl_xy_sheet(id: &str, title: &str, relative_spread: bool) -> Result<DataSheet, DocError> {
    let xs = [-9.5_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(2), 2, xs.len())?;
    table.x_title = String::from("Log10 [Agonist] (M)");
    for (i, &x) in xs.iter().enumerate() {
        table.x_cells[i][0] = Cell::number(x);
    }
    for (ds, (name, ec50)) in table.data_sets.iter_mut().zip([("Wildtype_A", -6.5_f64), ("Mutant_B", -5.8_f64)]) {
        ds.title = name.to_owned();
        for (r, &x) in xs.iter().enumerate() {
            let y = 10.0 + 90.0 / (1.0 + 10.0_f64.powf((ec50 - x) * 1.1));
            let [lo, hi] = if relative_spread { [y * 0.985, y * 1.015] } else { [y - 0.6, y + 0.6] };
            ds.cells[r][0] = Cell::number(lo);
            ds.cells[r][1] = Cell::number(hi);
        }
    }
    DataSheet::new(SheetId::new(id), title, TableArchetype::Xy(table))
}

/// Paired column fixture with 4 complete pairs and 1 omitted row per reason
/// (missing partner, excluded cell, non-numeric text, and both-empty row).
///
/// # Errors
/// Returns a [`DocError`] if constructing the underlying [`DataSheet`] fails.
pub fn paired_omission_column_sheet(id: &str) -> Result<DataSheet, DocError> {
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 8)?;
    col.data_sets[0].title = String::from("Before");
    col.data_sets[1].title = String::from("After");
    let rows = [
        (Cell::number(10.0), Cell::number(12.0)),
        (Cell::number(11.0), Cell::number(13.5)),
        (Cell::number(9.0), Cell::number(11.0)),
        (Cell::number(12.0), Cell::empty()),
        (Cell::number(10.5), Cell::excluded_number(20.0)),
        (Cell::text("n/a"), Cell::number(14.0)),
        (Cell::empty(), Cell::empty()),
        (Cell::number(13.0), Cell::number(15.2)),
    ];
    for (r, (a, b)) in rows.into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = a;
        col.data_sets[1].cells[r][0] = b;
    }
    DataSheet::new(SheetId::new(id), "Paired data", TableArchetype::Column(col))
}

#[cfg(test)]
mod tests {
    use super::{
        TempDirGuard, assert_close, assert_rel_close, column_sheet, column_sheet_opts, column_sheet_with_hint, paired_omission_column_sheet,
        rm_three_group_column_sheet, three_group_column_sheet, two_dataset_4pl_xy_sheet, xy_4pl_sheet, xy_replicates_sheet, xy_sheet,
    };
    use curvebook_doc::ColumnDesignHint;

    #[test]
    fn temp_dir_guard_creates_unique_dirs_and_cleans_up_on_drop() {
        let g1 = TempDirGuard::new("unit/alpha").expect("create g1");
        let g2 = TempDirGuard::new("unit/alpha").expect("create g2");
        assert_ne!(g1.path(), g2.path());
        assert!(g1.path().is_dir());
        let child = g1.child("sub.txt");
        std::fs::write(&child, b"ok").expect("write child");
        assert!(child.is_file());

        let p1 = g1.path().to_path_buf();
        drop(g1);
        assert!(!p1.exists(), "TempDirGuard must remove directory on drop");
    }

    #[test]
    fn assert_close_and_assert_rel_close_accept_valid_inputs() {
        assert_close(1.000_000_1, 1.0, 1e-6, "abs ok");
        assert_close(0.0, -0.0, 0.0, "zero ok");
        assert_rel_close(100.005, 100.0, 1e-4, "rel ok");
        assert_rel_close(0.0, 0.0, 1e-12, "rel zero ok");
    }

    #[test]
    #[should_panic(expected = "abs fail")]
    fn assert_close_rejects_exceeding_tol() {
        assert_close(1.01, 1.0, 1e-3, "abs fail");
    }

    #[test]
    #[should_panic(expected = "nan fail")]
    fn assert_close_rejects_nan() {
        assert_close(f64::NAN, 1.0, 1.0, "nan fail");
    }

    #[test]
    #[should_panic(expected = "rel fail")]
    fn assert_rel_close_rejects_exceeding_rel_tol() {
        assert_rel_close(101.0, 100.0, 1e-3, "rel fail");
    }

    #[test]
    fn check_close_rejects_non_finite_expected_or_invalid_tol() {
        assert!(super::check_close(1.0, 1.0, 1e-6, "ok").is_ok());
        assert!(super::check_close(1.0, f64::NAN, 1.0, "nan expected").is_err());
        assert!(super::check_close(1.0, f64::INFINITY, 1.0, "inf expected").is_err());
        assert!(super::check_close(1.0, 1.0, f64::NAN, "nan tol").is_err());
        assert!(super::check_close(1.0, 1.0, f64::INFINITY, "inf tol").is_err());
        assert!(super::check_close(1.0, 1.0, -1e-6, "neg tol").is_err());
    }

    #[test]
    fn shared_fixtures_build_cleanly() {
        assert_eq!(column_sheet("c1", "Col", &[("A", &[1.0, 2.0])]).expect("col").archetype.row_count(), 2);
        assert_eq!(
            column_sheet_with_hint("c2", "Paired", ColumnDesignHint::PairedRepeatedMeasures, &[("A", &[1.0]), ("B", &[2.0])])
                .expect("col hint")
                .archetype
                .row_count(),
            1
        );
        assert_eq!(
            column_sheet_opts("c3", "Opts", ColumnDesignHint::UnpairedReplicates, &[("A", &[Some(1.0), None])])
                .expect("col opts")
                .archetype
                .row_count(),
            2
        );
        assert_eq!(xy_sheet("x1", "XY", "X", &[1.0, 2.0], &[("Y", &[3.0, 4.0])]).expect("xy").archetype.row_count(), 2);
        assert_eq!(xy_replicates_sheet("x2", "XYRep", "X", &[1.0], &[("Y", &[&[2.0, 3.0]])]).expect("xy rep").archetype.row_count(), 1);
        assert_eq!(xy_4pl_sheet("x3").expect("4pl").archetype.row_count(), 10);
        assert_eq!(three_group_column_sheet("col-3").expect("three_group").archetype.row_count(), 5);
        assert_eq!(rm_three_group_column_sheet("rm-3").expect("rm_three_group").archetype.row_count(), 5);
        assert_eq!(two_dataset_4pl_xy_sheet("xy-4pl", "4PL", true).expect("4pl").archetype.row_count(), 10);
        assert_eq!(paired_omission_column_sheet("paired").expect("paired").archetype.row_count(), 8);
    }
}
