//! Example workflow guides: runs the CLI steps from Guide 1 and executes the exact
//! `curvebook.batch.v1` workflow manifests published in Guides 2–5 under
//! `docs/reference/workflows/`, verifying key analytical and export outputs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::r12_8_pzfx_landing_page::{SAMPLE_PZFX, csv_rows, run_cli};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

const CYTOKINE_CSV: &str = "\
Vehicle,Low Dose,High Dose
10.2,14.8,24.1
11.1,15.5,25.8
9.8,14.2,23.4
10.6,16.0,26.2
10.4,15.1,24.9
10.9,15.4,25.0
";

const DOSE_RESPONSE_CSV: &str = "\
Conc (M),Response:Y1,Response:Y2
1e-10,4.8,5.3
1e-9,6.1,6.9
1e-8,15.2,16.4
1e-7,52.1,98.5
1e-6,86.4,88.1
1e-5,95.0,96.2
1e-4,97.8,98.4
,50.0,52.0
,80.0,78.0
";

const SURVIVAL_CSV: &str = "\
Days,Control,Drug A,Combination
12,1,,
18,1,,
22,1,,
25,0,,
28,1,,
35,1,,
24,,1,
34,,1,
42,,0,
48,,1,
56,,1,
64,,0,
40,,,0
55,,,1
68,,,0
75,,,1
84,,,0
90,,,0
";

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("cb_r12_2_{label}_{}_{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn extract_first_json_fence(rel_md: &str) -> String {
    let md = fs::read_to_string(repo_root().join(rel_md)).unwrap_or_else(|e| panic!("read {rel_md}: {e}"));
    let (_, after_open) = md.split_once("```json\n").unwrap_or_else(|| panic!("{rel_md}: missing ```json block"));
    let (json_body, _) = after_open.split_once("\n```").unwrap_or_else(|| panic!("{rel_md}: unclosed ```json block"));
    json_body.to_owned()
}

fn run_batch(dir: &Path, manifest_name: &str) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_curvebook-cli"))
        .current_dir(dir)
        .args(["batch", manifest_name, "--workdir", ".", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "curvebook-cli batch {manifest_name} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn r12_2_guide2_one_way_anova_tukey_and_exports() {
    let tmp = TempDir::new("guide2_anova");
    fs::write(tmp.0.join("cytokine.csv"), CYTOKINE_CSV).unwrap();
    let manifest = extract_first_json_fence("docs/reference/workflows/one-way-anova-tukey-export.md");
    fs::write(tmp.0.join("anova-workflow.json"), manifest).unwrap();

    run_batch(&tmp.0, "anova-workflow.json");

    let csv = fs::read_to_string(tmp.0.join("anova-tukey-results.csv")).unwrap();
    assert!(csv.contains("Tukey") || csv.contains("Vehicle"), "unexpected ANOVA CSV:\n{csv}");

    let json_text = fs::read_to_string(tmp.0.join("anova-tukey-results.json")).unwrap();
    let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert!(val.is_object(), "ANOVA JSON must be an object");
    assert!(json_text.contains("Tukey") || json_text.contains("ANOVA"), "ANOVA JSON missing summary: {json_text}");

    let methods = fs::read_to_string(tmp.0.join("anova-methods.md")).unwrap();
    assert!(methods.to_ascii_lowercase().contains("anova"), "methods report missing ANOVA: {methods}");

    let svg = fs::read_to_string(tmp.0.join("anova-figure.svg")).unwrap();
    assert!(svg.contains("<svg"), "invalid SVG export");
    let pdf = fs::read(tmp.0.join("anova-figure.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-"), "invalid PDF export");
    assert!(tmp.0.join("anova-study.curvebook").is_file(), "missing .curvebook project export");
}

#[test]
fn r12_2_guide3_dose_response_4pl_5pl_rout_ec50() {
    let tmp = TempDir::new("guide3_dose_response");
    fs::write(tmp.0.join("dose-response.csv"), DOSE_RESPONSE_CSV).unwrap();
    let manifest = extract_first_json_fence("docs/reference/workflows/dose-response-curve-ec50.md");
    fs::write(tmp.0.join("dose-response-workflow.json"), manifest).unwrap();

    run_batch(&tmp.0, "dose-response-workflow.json");

    let json_text = fs::read_to_string(tmp.0.join("ec50-fit.json")).unwrap();
    let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert!(val.is_object(), "fit JSON must be an object");
    assert!(json_text.contains("LogEC50") || json_text.contains("EC50"), "fit JSON missing EC50: {json_text}");
    // PR122-01: verify unknown interpolation tab is produced with all seeded unknown rows.
    let tabs = val["tabs"].as_array().expect("fit JSON tabs array");
    let interp_tab = tabs
        .iter()
        .find(|t| t["id"].as_str() == Some("nonlinear_interpolated") || t["title"].as_str() == Some("Interpolated unknowns"))
        .unwrap_or_else(|| panic!("missing `Interpolated unknowns` tab in ec50-fit.json"));
    assert_eq!(
        interp_tab["rows"].as_array().map(Vec::len),
        Some(4),
        "expected 4 interpolated unknown rows in `Interpolated unknowns` tab"
    );

    let methods = fs::read_to_string(tmp.0.join("ec50-methods.md")).unwrap();
    assert!(!methods.trim().is_empty(), "empty methods report");

    let svg = fs::read_to_string(tmp.0.join("ec50-curve.svg")).unwrap();
    assert!(svg.contains("<svg"), "invalid SVG export");
    assert!(tmp.0.join("dose-response.curvebook").is_file(), "missing .curvebook project export");
}

#[test]
fn r12_2_guide4_kaplan_meier_survival_log_rank_and_hr() {
    let tmp = TempDir::new("guide4_survival");
    fs::write(tmp.0.join("survival-cohort.csv"), SURVIVAL_CSV).unwrap();
    let manifest = extract_first_json_fence("docs/reference/workflows/kaplan-meier-survival-log-rank.md");
    fs::write(tmp.0.join("survival-workflow.json"), manifest).unwrap();

    run_batch(&tmp.0, "survival-workflow.json");

    let csv = fs::read_to_string(tmp.0.join("km-three-arm.csv")).unwrap();
    assert!(csv.contains("Control") || csv.contains("Median") || csv.contains("Log-rank"), "unexpected KM CSV:\n{csv}");
    // PR122-03: verify Holm-Sidak multiplicity adjustment is applied and Control vs Drug A is
    // adjusted above alpha=0.05 (~0.0550 vs raw ~0.0279).
    let control_vs_drug_a = csv
        .lines()
        .find(|line| line.contains("Control") && line.contains("Drug A"))
        .unwrap_or_else(|| panic!("missing Control vs Drug A pairwise row in km-three-arm.csv:\n{csv}"));
    assert!(
        control_vs_drug_a.contains("0.055") || control_vs_drug_a.contains("No") || control_vs_drug_a.contains("ns"),
        "expected Holm-Sidak adjusted P (~0.0550, non-significant) for Control vs Drug A, got: {control_vs_drug_a}"
    );

    let json_text = fs::read_to_string(tmp.0.join("km-two-arm-hr.json")).unwrap();
    let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert!(val.is_object(), "KM HR JSON must be an object");
    assert!(json_text.to_ascii_lowercase().contains("hazard") || json_text.contains("Log-rank"), "KM HR JSON missing hazard ratio: {json_text}");

    let methods = fs::read_to_string(tmp.0.join("km-methods.md")).unwrap();
    assert!(methods.to_ascii_lowercase().contains("kaplan"), "methods report missing Kaplan-Meier: {methods}");

    let svg = fs::read_to_string(tmp.0.join("km-survival.svg")).unwrap();
    assert!(svg.contains("<svg"), "invalid SVG export");
    let pdf = fs::read(tmp.0.join("km-survival.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-"), "invalid PDF export");
    assert!(tmp.0.join("survival-study.curvebook").is_file(), "missing .curvebook project export");
}

#[test]
fn r12_2_guide5_publication_figure_two_panel_layout() {
    let tmp = TempDir::new("guide5_figure");
    fs::write(tmp.0.join("cytokine.csv"), CYTOKINE_CSV).unwrap();
    fs::write(tmp.0.join("dose-response.csv"), DOSE_RESPONSE_CSV).unwrap();
    let manifest = extract_first_json_fence("docs/reference/workflows/make-a-publication-figure.md");
    fs::write(tmp.0.join("publication-figure.json"), manifest).unwrap();

    run_batch(&tmp.0, "publication-figure.json");

    let svg = fs::read_to_string(tmp.0.join("figure-1.svg")).unwrap();
    assert!(svg.contains("<svg"), "invalid SVG export");
    let pdf = fs::read(tmp.0.join("figure-1.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-"), "invalid PDF export");
    let png = fs::read(tmp.0.join("figure-1.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "invalid PNG export");
    assert!(tmp.0.join("figure-1.curvebook").is_file(), "missing .curvebook project export");
}

#[test]
fn r12_2_guide1_tsv_and_decimal_comma_csv_exports() {
    let tmp = TempDir::new("guide1_tsv_eu");
    fs::write(tmp.0.join("experiment.pzfx"), SAMPLE_PZFX).unwrap();

    run_cli(&tmp.0, &["convert", "experiment.pzfx", "groups.tsv", "--sheet", "Groups"]);
    assert_eq!(csv_rows(&tmp.0.join("groups.tsv")), ["Control\tTreated", "1.2\t2.3", "1.4\t2.6", "1.1\t2"]);

    run_cli(&tmp.0, &["convert", "experiment.pzfx", "experiment.curvebook"]);
    run_cli(
        &tmp.0,
        &[
            "table.exportCsv",
            "--in",
            "experiment.curvebook",
            "--sheet-id",
            "groups",
            "--path",
            "groups-eu.csv",
            "--delimiter",
            ";",
            "--decimal-separator",
            ",",
        ],
    );
    assert_eq!(csv_rows(&tmp.0.join("groups-eu.csv")), ["Control;Treated", "1,2;2,3", "1,4;2,6", "1,1;2"]);

    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let guide1 = fs::read_to_string(repo_root.join("docs/reference/workflows/convert-pzfx-files-to-csv.md")).unwrap();
    for needle in [
        "curvebook-cli info experiment.pzfx",
        "curvebook-cli convert experiment.pzfx groups.tsv --sheet \"Groups\"",
        "curvebook-cli table.exportCsv",
        "--delimiter \";\"",
        "--decimal-separator \",\"",
        "curvebook-cli convert experiment.pzfx experiment.curvebook",
    ] {
        assert!(guide1.contains(needle), "Guide 1 missing `{needle}`");
    }
}
