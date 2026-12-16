//! Example workflow guides: runs the CLI steps from Guide 1 and executes the exact
//! `curvebook.batch.v1` workflow manifests linked from Guides 2–5 under
//! `docs/reference/workflows/` (collected in `docs/reference/automation/batch-recipes.md`),
//! verifying key analytical and export outputs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use crate::common::{TempDir, run_cli_in};
use crate::convert_and_info::{SAMPLE_PZFX, csv_rows, run_cli};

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
log10 [Inhibitor] (M),Response:Y1,Response:Y2
-10,97.8,98.4
-9,95.0,96.2
-8,86.4,88.1
-7,52.1,98.5
-6,15.2,16.4
-5,6.1,6.9
-4,4.8,5.3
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

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const BATCH_RECIPES_MD: &str = "docs/reference/automation/batch-recipes.md";

fn extract_section_json_fence(rel_md: &str, section_anchor: &str) -> String {
    let md = fs::read_to_string(repo_root().join(rel_md)).unwrap_or_else(|e| panic!("read {rel_md}: {e}"));
    let (_, after_anchor) = md.split_once(section_anchor).unwrap_or_else(|| panic!("{rel_md}: missing section anchor {section_anchor}"));
    let (_, after_open) = after_anchor.split_once("```json\n").unwrap_or_else(|| panic!("{rel_md} ({section_anchor}): missing ```json block"));
    let (json_body, _) = after_open.split_once("\n```").unwrap_or_else(|| panic!("{rel_md} ({section_anchor}): unclosed ```json block"));
    json_body.to_owned()
}

struct GuideBatchCase {
    label: &'static str,
    inputs: &'static [(&'static str, &'static str)],
    doc_md: &'static str,
    recipe_anchor: &'static str,
    manifest_name: &'static str,
    verify: fn(&Path),
}

fn run_guide_batch(case: &GuideBatchCase) {
    let guide_md = fs::read_to_string(repo_root().join(case.doc_md)).unwrap_or_else(|e| panic!("read {}: {e}", case.doc_md));
    let expected_link = format!("batch-recipes.md#{}", case.recipe_anchor.trim_matches(&['{', '}', '#'][..]));
    assert!(guide_md.contains(&expected_link), "{} missing link to {expected_link}", case.doc_md);
    let tmp = TempDir::new(case.label).unwrap();
    for (filename, content) in case.inputs {
        fs::write(tmp.child(filename), content).unwrap();
    }
    fs::write(tmp.child(case.manifest_name), extract_section_json_fence(BATCH_RECIPES_MD, case.recipe_anchor)).unwrap();
    run_cli_in(tmp.path(), &["batch", case.manifest_name, "--workdir", ".", "--json"]).unwrap();
    (case.verify)(tmp.path());
}

#[test]
fn r12_2_guide2_one_way_anova_tukey_and_exports() {
    run_guide_batch(&GuideBatchCase {
        label: "guide2_anova",
        inputs: &[("cytokine.csv", CYTOKINE_CSV)],
        doc_md: "docs/reference/workflows/one-way-anova-tukey-export.md",
        recipe_anchor: "{#one-way-anova}",
        manifest_name: "anova-workflow.json",
        verify: |dir| {
            let csv = fs::read_to_string(dir.join("anova-tukey-results.csv")).unwrap();
            assert!(csv.contains("Tukey") || csv.contains("Vehicle"), "unexpected ANOVA CSV:\n{csv}");
            let json_text = fs::read_to_string(dir.join("anova-tukey-results.json")).unwrap();
            let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
            assert!(val.is_object() && (json_text.contains("Tukey") || json_text.contains("ANOVA")));
            assert!(fs::read_to_string(dir.join("anova-methods.md")).unwrap().to_ascii_lowercase().contains("anova"));
            assert!(fs::read_to_string(dir.join("anova-figure.svg")).unwrap().contains("<svg"));
            assert!(fs::read(dir.join("anova-figure.pdf")).unwrap().starts_with(b"%PDF-"));
            assert!(dir.join("anova-study.curvebook").is_file());
        },
    });
}

#[test]
fn r12_2_guide3_dose_response_4pl_5pl_rout_ec50() {
    run_guide_batch(&GuideBatchCase {
        label: "guide3_dose_response",
        inputs: &[("dose-response.csv", DOSE_RESPONSE_CSV)],
        doc_md: "docs/reference/workflows/dose-response-curve-ec50.md",
        recipe_anchor: "{#dose-response}",
        manifest_name: "dose-response-workflow.json",
        verify: |dir| {
            let json_text = fs::read_to_string(dir.join("ic50-fit.json")).unwrap();
            let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
            assert!(val.is_object() && (json_text.contains("LogIC50") || json_text.contains("IC50")));
            let interp_tab = val["tabs"]
                .as_array()
                .expect("fit JSON tabs array")
                .iter()
                .find(|t| t["id"].as_str() == Some("nonlinear_interpolated") || t["title"].as_str() == Some("Interpolated unknowns"))
                .expect("missing Interpolated unknowns tab");
            assert_eq!(interp_tab["rows"].as_array().map(Vec::len), Some(4));
            assert!(!fs::read_to_string(dir.join("ic50-methods.md")).unwrap().trim().is_empty());
            assert!(fs::read_to_string(dir.join("ic50-curve.svg")).unwrap().contains("<svg"));
            assert!(dir.join("dose-response.curvebook").is_file());
        },
    });
}

#[test]
fn r12_2_guide4_kaplan_meier_survival_log_rank_and_hr() {
    run_guide_batch(&GuideBatchCase {
        label: "guide4_survival",
        inputs: &[("survival-cohort.csv", SURVIVAL_CSV)],
        doc_md: "docs/reference/workflows/kaplan-meier-survival-log-rank.md",
        recipe_anchor: "{#kaplan-meier}",
        manifest_name: "survival-workflow.json",
        verify: |dir| {
            let csv = fs::read_to_string(dir.join("km-survival.csv")).unwrap();
            assert!(csv.contains("Control") || csv.contains("Median") || csv.contains("Log-rank"));
            let control_vs_drug_a = csv.lines().find(|l| l.contains("Control") && l.contains("Drug A")).expect("missing Control vs Drug A row");
            assert!(
                control_vs_drug_a.contains("0.055") || control_vs_drug_a.contains("No") || control_vs_drug_a.contains("ns"),
                "{control_vs_drug_a}"
            );
            let json_text = fs::read_to_string(dir.join("km-survival.json")).unwrap();
            let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
            assert!(val.is_object() && (json_text.to_ascii_lowercase().contains("survival") || json_text.contains("Log-rank")));
            assert!(fs::read_to_string(dir.join("km-methods.md")).unwrap().to_ascii_lowercase().contains("kaplan"));
            assert!(fs::read_to_string(dir.join("km-survival.svg")).unwrap().contains("<svg"));
            assert!(fs::read(dir.join("km-survival.pdf")).unwrap().starts_with(b"%PDF-"));
            assert!(dir.join("survival-study.curvebook").is_file());
        },
    });
}

#[test]
fn r12_2_guide5_publication_figure_two_panel_layout() {
    run_guide_batch(&GuideBatchCase {
        label: "guide5_figure",
        inputs: &[("endpoint-efficacy.csv", CYTOKINE_CSV), ("dose-response.csv", DOSE_RESPONSE_CSV)],
        doc_md: "docs/reference/workflows/make-a-publication-figure.md",
        recipe_anchor: "{#publication-figure}",
        manifest_name: "publication-figure.json",
        verify: |dir| {
            assert!(fs::read_to_string(dir.join("figure-1.svg")).unwrap().contains("<svg"));
            assert!(fs::read(dir.join("figure-1.pdf")).unwrap().starts_with(b"%PDF-"));
            assert!(fs::read(dir.join("figure-1.png")).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(dir.join("figure-1.curvebook").is_file());
        },
    });
}

#[test]
fn r12_2_guide1_tsv_and_decimal_comma_csv_exports() {
    let tmp = TempDir::new("guide1_tsv_eu").unwrap();
    fs::write(tmp.child("experiment.pzfx"), SAMPLE_PZFX).unwrap();

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "groups.tsv", "--sheet", "Groups"]);
    assert_eq!(csv_rows(&tmp.child("groups.tsv")), ["Control\tTreated", "1.2\t2.3", "1.4\t2.6", "1.1\t2"]);

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "experiment.curvebook"]);
    run_cli(
        tmp.path(),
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
    assert_eq!(csv_rows(&tmp.child("groups-eu.csv")), ["Control;Treated", "1,2;2,3", "1,4;2,6", "1,1;2"]);

    let guide1 = fs::read_to_string(repo_root().join("docs/reference/workflows/convert-pzfx-files-to-csv.md")).unwrap();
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
