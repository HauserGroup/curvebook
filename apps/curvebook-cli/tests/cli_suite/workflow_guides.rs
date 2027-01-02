//! Example workflow guides: runs the CLI steps from Guide 1 and executes the exact
//! `curvebook.batch.v1` workflow manifests linked from Guides 2–5 under
//! `docs/reference/workflows/` (collected in `docs/reference/automation/batch-recipes.md`),
//! verifying the executed method, the numbers each guide promises, and the export outputs.
//! Each recipe runs once with its guide's own table (read from the page) and, where a smaller
//! table covers more behaviour (outliers, unknowns, three arms), once with that table too.
//! Expected statistics come from R (`aov`, `TukeyHSD`, `oneway.test`, `nls`, `survival`).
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

/// The example table of a workflow guide (first table under `{#dataset}`), as CSV.
fn guide_table_csv(rel_md: &str) -> String {
    let md = fs::read_to_string(repo_root().join(rel_md)).unwrap_or_else(|e| panic!("read {rel_md}: {e}"));
    let (_, section) = md.split_once("{#dataset}").unwrap_or_else(|| panic!("{rel_md}: missing dataset section"));
    let rows = section.lines().skip_while(|l| !l.starts_with('|')).take_while(|l| l.starts_with('|'));
    let mut csv = String::new();
    for (_, row) in rows.enumerate().filter(|(i, _)| *i != 1) {
        let cells: Vec<String> = row.trim().trim_matches('|').split('|').map(|c| c.trim().replace('\u{2212}', "-")).collect();
        csv.push_str(&cells.join(","));
        csv.push('\n');
    }
    assert!(csv.lines().count() > 3, "{rel_md}: no example table found");
    csv
}

struct GuideBatchCase {
    label: &'static str,
    inputs: Vec<(&'static str, String)>,
    doc_md: &'static str,
    recipe_anchor: &'static str,
    manifest_name: &'static str,
    verify: fn(&Path, &serde_json::Value),
}

fn run_guide_batch(case: &GuideBatchCase) {
    let guide_md = fs::read_to_string(repo_root().join(case.doc_md)).unwrap_or_else(|e| panic!("read {}: {e}", case.doc_md));
    let expected_link = format!("batch-recipes.md#{}", case.recipe_anchor.trim_matches(&['{', '}', '#'][..]));
    assert!(guide_md.contains(&expected_link), "{} missing link to {expected_link}", case.doc_md);
    let tmp = TempDir::new(case.label).unwrap();
    for (filename, content) in &case.inputs {
        fs::write(tmp.child(filename), content).unwrap();
    }
    fs::write(tmp.child(case.manifest_name), extract_section_json_fence(BATCH_RECIPES_MD, case.recipe_anchor)).unwrap();
    let out = run_cli_in(tmp.path(), &["batch", case.manifest_name, "--workdir", ".", "--json"]).unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    (case.verify)(tmp.path(), &reply);
}

/// The `result` payload of the first batch step running `cmd` whose sheet is `sheet_id`.
fn step_result<'a>(reply: &'a serde_json::Value, cmd: &str, sheet_id: &str) -> &'a serde_json::Value {
    reply["results"]
        .as_array()
        .and_then(|steps| steps.iter().find(|s| s["cmd"] == cmd && s["result"]["sheet_id"] == sheet_id))
        .map_or_else(|| panic!("no `{cmd}` step for `{sheet_id}` in {reply}"), |s| &s["result"])
}

fn assert_ordinary_anova_with_tukey(reply: &serde_json::Value, sheet_id: &str) {
    let step = step_result(reply, "stats.run", sheet_id);
    assert_eq!(step["method"], "OrdinaryAnova", "{step}");
    assert_eq!(step["executed_multiplicity_method"], "TukeyHsd", "{step}");
}

fn assert_welch_anova_with_games_howell(reply: &serde_json::Value, sheet_id: &str) {
    let step = step_result(reply, "stats.run", sheet_id);
    assert_eq!(step["method"], "WelchAnova", "{step}");
    assert_eq!(step["executed_multiplicity_method"], "GamesHowell", "{step}");
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    assert!((actual - expected).abs() <= tolerance, "{what}: got {actual}, expected {expected}");
}

/// Data sets of `sheet_id` whose fitted curve is drawn on the graph.
fn drawn_curves(doc: &curvebook_doc::ProjectDocument, graph_id: &str) -> Vec<bool> {
    let graph = doc.graph_sheets.iter().find(|g| g.id.as_str() == graph_id).unwrap();
    graph.spec.series.iter().map(|s| s.regression_overlay.is_some()).collect()
}

fn scalar_value(val: &serde_json::Value, predicate: impl Fn(&str) -> bool) -> Option<f64> {
    val["scalars"].as_array()?.iter().find_map(|entry| {
        let key = entry["key"].as_str()?;
        predicate(key).then(|| entry["value"].as_f64()).flatten()
    })
}

fn pairwise_entry<'a>(val: &'a serde_json::Value, a: &str, b: &str) -> Option<&'a serde_json::Value> {
    val["pairwise_comparisons"].as_array()?.iter().find(|cmp| {
        let la = cmp["label_a"].as_str().unwrap_or("");
        let lb = cmp["label_b"].as_str().unwrap_or("");
        (la == a && lb == b) || (la == b && lb == a)
    })
}

#[test]
fn r12_2_guide2_one_way_anova_tukey_and_exports() {
    run_guide_batch(&GuideBatchCase {
        label: "guide2_anova",
        inputs: vec![("cytokine.csv", CYTOKINE_CSV.to_owned())],
        doc_md: "docs/reference/workflows/one-way-anova-tukey-export.md",
        recipe_anchor: "{#one-way-anova}",
        manifest_name: "anova-workflow.json",
        verify: |dir, reply| {
            assert_welch_anova_with_games_howell(reply, "anova-welch");
            assert_ordinary_anova_with_tukey(reply, "anova-tukey");
            let csv = fs::read_to_string(dir.join("anova-welch-results.csv")).unwrap();
            assert!(
                csv.contains("Vehicle") && csv.contains("Low Dose") && csv.contains("High Dose") && csv.contains("Games-Howell"),
                "unexpected ANOVA CSV:\n{csv}"
            );
            let json_text = fs::read_to_string(dir.join("anova-welch-results.json")).unwrap();
            let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
            assert_eq!(val["status"], serde_json::json!("UpToDate"), "ANOVA result must be UpToDate");
            let omnibus_w = scalar_value(&val, |k| k == "Welch W").unwrap_or_else(|| panic!("missing Welch W scalar in {}", val["scalars"]));
            assert!(omnibus_w > 400.0, "expected large Welch W, got {omnibus_w}");
            let omnibus_p = scalar_value(&val, |k| k == "P value").unwrap_or_else(|| panic!("missing P scalar in {}", val["scalars"]));
            assert!(omnibus_p < 1e-8, "expected tiny Welch P, got {omnibus_p}");
            for (a, b, expected_diff) in
                [("Vehicle", "Low Dose", 4.666_667_f64), ("Vehicle", "High Dose", 14.4_f64), ("Low Dose", "High Dose", 9.733_333_f64)]
            {
                let cmp =
                    pairwise_entry(&val, a, b).unwrap_or_else(|| panic!("missing Games-Howell pair {a} vs {b} in {}", val["pairwise_comparisons"]));
                assert_eq!(cmp["significant"], serde_json::json!(true), "{a} vs {b}: {cmp}");
                let adj_p = cmp["raw_p_or_q"].as_f64().expect("raw_p_or_q");
                assert!(adj_p < 1e-3, "{a} vs {b} raw_p_or_q={adj_p}");
                let diff = cmp["estimate_diff"].as_f64().expect("estimate_diff");
                assert!((diff.abs() - expected_diff).abs() < 1e-2, "{a} vs {b} diff={diff} expected {expected_diff}");
            }
            let methods = fs::read_to_string(dir.join("anova-methods.md")).unwrap();
            assert!(methods.to_ascii_lowercase().contains("welch") && methods.contains("Games"), "methods:\n{methods}");
            let svg = fs::read_to_string(dir.join("anova-figure.svg")).unwrap();
            assert!(svg.contains("<svg") && svg.contains("Cytokine Dose Screen"), "SVG missing title");
            let pdf = fs::read(dir.join("anova-figure.pdf")).unwrap();
            assert!(pdf.starts_with(b"%PDF-") && pdf.windows(5).any(|w| w == b"%%EOF"));
            let opened = curvebook_format::open_project_file(&dir.join("anova-study.curvebook")).unwrap();
            assert_eq!(opened.data_sheets.len(), 1);
            assert_eq!(opened.result_sheets.len(), 4);
            assert_eq!(opened.graph_sheets.len(), 1);
            let tukey_rs = opened.result_sheets.iter().find(|r| r.id.as_str() == "anova-tukey").expect("anova-tukey result sheet");
            let omnibus_f = tukey_rs.scalars.iter().find(|s| s.key == "F").map(|s| s.value).expect("F scalar");
            assert_close(omnibus_f, 574.700_32, 1e-4, "F");
            let tukey_p = tukey_rs.scalars.iter().find(|s| s.key == "P value").map(|s| s.value).expect("P value scalar");
            assert_close(tukey_p / 6.6821e-15, 1.0, 1e-3, "P / P(R)");
        },
    });
}

#[test]
fn r12_2_guide3_dose_response_4pl_5pl_rout_ec50() {
    run_guide_batch(&GuideBatchCase {
        label: "guide3_dose_response",
        inputs: vec![("dose-response.csv", DOSE_RESPONSE_CSV.to_owned())],
        doc_md: "docs/reference/workflows/dose-response-curve-ec50.md",
        recipe_anchor: "{#dose-response}",
        manifest_name: "dose-response-workflow.json",
        verify: |dir, _| {
            let json_text = fs::read_to_string(dir.join("ic50-fit.json")).unwrap();
            let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
            assert_eq!(val["status"], serde_json::json!("UpToDate"), "OLS fit result must be UpToDate");
            let ols_ic50 =
                scalar_value(&val, |k| k.eq_ignore_ascii_case("IC50")).unwrap_or_else(|| panic!("missing IC50 scalar in {}", val["scalars"]));
            assert!((1e-8..=1e-6).contains(&ols_ic50), "expected OLS IC50 near 2.5e-7, got {ols_ic50}");
            let ols_r2 = scalar_value(&val, |k| k == "R²" || k.eq_ignore_ascii_case("R2") || k == "R_squared")
                .unwrap_or_else(|| panic!("missing R² scalar in {}", val["scalars"]));
            assert!((0.90..=0.99).contains(&ols_r2), "expected OLS R² degraded by spike (0.90..0.99), got {ols_r2}");
            let tab = |id: &str| {
                let tabs = val["tabs"].as_array().expect("fit JSON tabs array");
                tabs.iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("missing `{id}` tab"))
            };
            assert_eq!(tab("nonlinear_interpolated_mean_x")["rows"].as_array().map(Vec::len), Some(2), "one row per unknown");
            let interp_tab = tab("nonlinear_interpolated_replicates");
            let interp_rows = interp_tab["rows"].as_array().expect("interpolated rows");
            assert_eq!(interp_rows.len(), 4);
            for (idx, row) in interp_rows.iter().enumerate() {
                let interp_x = row
                    .as_array()
                    .and_then(|cells| cells.get(1))
                    .and_then(|cell| cell.get("Number"))
                    .and_then(|num| num.get("value"))
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or_else(|| panic!("interpolated unknown row {idx} missing numeric X: {row}"));
                assert!((-8.5..=-6.2).contains(&interp_x), "interpolated unknown row {idx} X={interp_x} outside [-8.5, -6.2]: {row}");
            }
            let methods = fs::read_to_string(dir.join("ic50-methods.md")).unwrap();
            assert!(methods.contains("four parameters"), "unexpected fit methods:\n{methods}");
            let svg = fs::read_to_string(dir.join("ic50-curve.svg")).unwrap();
            assert!(svg.contains("<svg") && svg.contains("Dose-Response 4PL Inhibition"));
            let opened = curvebook_format::open_project_file(&dir.join("dose-response.curvebook")).unwrap();
            assert_eq!(opened.result_sheets.len(), 3);
            assert_eq!(opened.graph_sheets.len(), 1);
            // Verify the companion ROUT sensitivity sheet flags the 98.5 spike at X=-7 and recovers R² > 0.99.
            let rout_rs = opened.result_sheets.iter().find(|r| r.id.as_str() == "fit-4pl-rout").expect("fit-4pl-rout sheet");
            assert!(!rout_rs.eliminated_outliers.is_empty(), "ROUT must flag the 98.5 spike at X=-7");
            let rout_scalar = |name: &str| rout_rs.scalars.iter().find(|s| s.key.eq_ignore_ascii_case(name)).map(|s| s.value);
            let log_ic50 = rout_scalar("LogIC50").expect("ROUT LogIC50");
            assert!((-7.2..=-6.8).contains(&log_ic50), "expected ROUT LogIC50 near -7.0, got {log_ic50}");
            let top = rout_scalar("Top").expect("ROUT Top");
            assert!((94.0..=102.0).contains(&top), "expected ROUT Top near 98, got {top}");
            let bottom = rout_scalar("Bottom").expect("ROUT Bottom");
            assert!((2.0..=8.0).contains(&bottom), "expected ROUT Bottom near 4.5, got {bottom}");
            let r2 = rout_rs
                .scalars
                .iter()
                .find(|s| s.key == "R²" || s.key.eq_ignore_ascii_case("R2") || s.key == "R_squared")
                .map(|s| s.value)
                .expect("ROUT R²");
            assert!(r2 > 0.99, "expected ROUT R² > 0.99 after outlier removal, got {r2}");
        },
    });
}

#[test]
fn r12_2_guide4_kaplan_meier_survival_log_rank_and_hr() {
    run_guide_batch(&GuideBatchCase {
        label: "guide4_survival",
        inputs: vec![("survival-cohort.csv", SURVIVAL_CSV.to_owned())],
        doc_md: "docs/reference/workflows/kaplan-meier-survival-log-rank.md",
        recipe_anchor: "{#kaplan-meier}",
        manifest_name: "survival-workflow.json",
        verify: |dir, _| {
            let csv = fs::read_to_string(dir.join("km-survival.csv")).unwrap();
            assert!(
                csv.contains("Control") && csv.contains("Drug A") && csv.contains("Combination") && csv.contains("Log-rank"),
                "unexpected KM CSV:\n{csv}"
            );
            let json_text = fs::read_to_string(dir.join("km-survival.json")).unwrap();
            let val: serde_json::Value = serde_json::from_str(&json_text).unwrap();
            assert_eq!(val["status"], serde_json::json!("UpToDate"), "KM result must be UpToDate");
            let log_rank_p = scalar_value(&val, |k| k == "LogRank_P" || k == "Log-rank P value" || k == "P value" || k.contains("LogRank_P"))
                .unwrap_or_else(|| panic!("missing log-rank P scalar in {}", val["scalars"]));
            assert!(log_rank_p < 0.01, "expected omnibus log-rank P < 0.01, got {log_rank_p}");
            let ctrl_vs_drug =
                pairwise_entry(&val, "Control", "Drug A").unwrap_or_else(|| panic!("missing Control vs Drug A in {}", val["pairwise_comparisons"]));
            assert_eq!(ctrl_vs_drug["significant"], serde_json::json!(false), "Control vs Drug A must be non-significant: {ctrl_vs_drug}");
            let ctrl_drug_p = ctrl_vs_drug["raw_p_or_q"].as_f64().expect("Control vs Drug A raw_p_or_q");
            assert!((0.05..=0.25).contains(&ctrl_drug_p), "unexpected Control vs Drug A raw_p_or_q={ctrl_drug_p}");
            let ctrl_vs_combo = pairwise_entry(&val, "Control", "Combination")
                .unwrap_or_else(|| panic!("missing Control vs Combination in {}", val["pairwise_comparisons"]));
            assert_eq!(ctrl_vs_combo["significant"], serde_json::json!(true), "Control vs Combination must be significant: {ctrl_vs_combo}");
            let methods = fs::read_to_string(dir.join("km-methods.md")).unwrap();
            assert!(methods.to_ascii_lowercase().contains("kaplan") && methods.to_ascii_lowercase().contains("log-rank"));
            let svg = fs::read_to_string(dir.join("km-survival.svg")).unwrap();
            assert!(svg.contains("<svg") && svg.contains("Kaplan-Meier Survival"));
            let pdf = fs::read(dir.join("km-survival.pdf")).unwrap();
            assert!(pdf.starts_with(b"%PDF-") && pdf.windows(5).any(|w| w == b"%%EOF"));
            let opened = curvebook_format::open_project_file(&dir.join("survival-study.curvebook")).unwrap();
            assert_eq!(opened.data_sheets.len(), 1);
            assert_eq!(opened.result_sheets.len(), 1);
            assert_eq!(opened.graph_sheets.len(), 1);
        },
    });
}

#[test]
fn r12_2_guide5_publication_figure_two_panel_layout() {
    run_guide_batch(&GuideBatchCase {
        label: "guide5_figure",
        inputs: vec![("endpoint-efficacy.csv", CYTOKINE_CSV.to_owned()), ("dose-response.csv", DOSE_RESPONSE_CSV.to_owned())],
        doc_md: "docs/reference/workflows/make-a-publication-figure.md",
        recipe_anchor: "{#publication-figure}",
        manifest_name: "publication-figure.json",
        verify: |dir, reply| {
            assert_welch_anova_with_games_howell(reply, "res-anova");
            let svg = fs::read_to_string(dir.join("figure-1.svg")).unwrap();
            assert!(svg.contains("<svg") && svg.contains("</svg>") && svg.len() > 2_000, "figure-1.svg unexpectedly tiny ({} bytes)", svg.len());
            let pdf = fs::read(dir.join("figure-1.pdf")).unwrap();
            assert!(pdf.starts_with(b"%PDF-") && pdf.windows(5).any(|w| w == b"%%EOF"));
            let png = fs::read(dir.join("figure-1.png")).unwrap();
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n") && png.len() > 24);
            let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
            let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
            assert!(width >= 100 && height >= 100, "unexpected figure-1.png dims {width}x{height}");
            let opened = curvebook_format::open_project_file(&dir.join("figure-1.curvebook")).unwrap();
            assert_eq!(opened.data_sheets.len(), 2);
            assert_eq!(opened.graph_sheets.len(), 2);
            assert_eq!(opened.layout_sheets.len(), 1);
        },
    });
}

const ANOVA_GUIDE: &str = "docs/reference/workflows/one-way-anova-tukey-export.md";
const DOSE_GUIDE: &str = "docs/reference/workflows/dose-response-curve-ec50.md";
const SURVIVAL_GUIDE: &str = "docs/reference/workflows/kaplan-meier-survival-log-rank.md";
const FIGURE_GUIDE: &str = "docs/reference/workflows/make-a-publication-figure.md";

#[test]
fn anova_recipe_gives_the_guides_numbers_on_the_guides_table() {
    run_guide_batch(&GuideBatchCase {
        label: "guide_table_anova",
        inputs: vec![("cytokine.csv", guide_table_csv(ANOVA_GUIDE))],
        doc_md: ANOVA_GUIDE,
        recipe_anchor: "{#one-way-anova}",
        manifest_name: "anova-workflow.json",
        verify: |dir, reply| {
            assert_welch_anova_with_games_howell(reply, "anova-welch");
            assert_ordinary_anova_with_tukey(reply, "anova-tukey");
            let welch_json = read_json(&dir.join("anova-welch-results.json"));
            assert_close(scalar_value(&welch_json, |k| k == "Welch W").unwrap(), 581.18, 0.01, "W");
            let welch_pairs = welch_json["pairwise_comparisons"].as_array().unwrap();
            assert_eq!(welch_pairs.len(), 6);
            let welch_nearest = pairwise_entry(&welch_json, "Vehicle", "Low (1 µM)").unwrap();
            assert_close(welch_nearest["raw_p_or_q"].as_f64().unwrap(), 0.001_114_05, 1e-7, "Games-Howell, Vehicle vs Low");

            let dunnett = step_result(reply, "stats.run", "anova-dunnett");
            assert_eq!(dunnett["method"], "OrdinaryAnova");
            assert_eq!(dunnett["executed_multiplicity_method"], serde_json::json!({ "Dunnett": { "control_column": 0 } }));
            let doc = curvebook_format::open_project_file(&dir.join("anova-study.curvebook")).unwrap();
            let tukey_rs = doc.result_sheets.iter().find(|r| r.id.as_str() == "anova-tukey").unwrap();
            assert_close(tukey_rs.scalars.iter().find(|s| s.key == "F").unwrap().value, 599.94, 0.01, "F");
            assert_close(tukey_rs.scalars.iter().find(|s| s.key == "Eta squared").unwrap().value, 0.98901, 1e-5, "eta squared");
            assert_eq!(tukey_rs.pairwise_comparisons.len(), 6);
            assert!(tukey_rs.pairwise_comparisons.iter().all(|p| p.raw_p_or_q < 1e-4));
            let tukey_nearest = tukey_rs
                .pairwise_comparisons
                .iter()
                .find(|p| (p.label_a == "Vehicle" && p.label_b == "Low (1 µM)") || (p.label_b == "Vehicle" && p.label_a == "Low (1 µM)"))
                .unwrap();
            assert_close(tukey_nearest.raw_p_or_q, 1.452e-5, 1e-8, "Vehicle vs Low");
            let games_howell = &doc.result_sheets.iter().find(|r| r.id.as_str() == "anova-welch").unwrap().pairwise_comparisons;
            assert_close(games_howell[0].raw_p_or_q, 0.001_114_05, 1e-7, "Games-Howell, Vehicle vs Low");
            assert!(games_howell.len() == 6 && games_howell[1..].iter().all(|p| p.raw_p_or_q < 1e-4));
            assert!(reply.get("warnings").is_none(), "{}", reply["warnings"]);
        },
    });
}

#[test]
fn dose_response_recipe_fits_and_draws_both_compounds_of_the_guides_table() {
    run_guide_batch(&GuideBatchCase {
        label: "guide_table_dose",
        inputs: vec![("dose-response.csv", guide_table_csv(DOSE_GUIDE))],
        doc_md: DOSE_GUIDE,
        recipe_anchor: "{#dose-response}",
        manifest_name: "dose-response-workflow.json",
        verify: |dir, reply| {
            assert_eq!(step_result(reply, "fit.run", "fit-4pl-rout")["fitted_curves_count"], 2, "one curve per compound");
            let fit = read_json(&dir.join("ic50-fit.json"));
            let log_ic50: Vec<f64> = fit["scalars"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|s| s["key"] == "LogIC50" && !s["data_set_index"].is_null())
                .map(|s| s["value"].as_f64().unwrap())
                .collect();
            assert_eq!(log_ic50.len(), 2, "{log_ic50:?}");
            assert_close(log_ic50[0], -8.200_899, 1e-3, "Compound A LogIC50");
            assert_close(log_ic50[1], -7.100_383, 1e-3, "Compound B LogIC50");
            let doc = curvebook_format::open_project_file(&dir.join("dose-response.curvebook")).unwrap();
            assert_eq!(drawn_curves(&doc, "graph-ic50"), [true, true]);
        },
    });
}

#[test]
fn survival_recipe_gives_the_guides_numbers_on_the_guides_table() {
    run_guide_batch(&GuideBatchCase {
        label: "guide_table_survival",
        inputs: vec![("survival-cohort.csv", guide_table_csv(SURVIVAL_GUIDE))],
        doc_md: SURVIVAL_GUIDE,
        recipe_anchor: "{#kaplan-meier}",
        manifest_name: "survival-workflow.json",
        verify: |dir, _| {
            let km = read_json(&dir.join("km-survival.json"));
            assert_close(scalar_value(&km, |k| k == "Median survival (Control)").unwrap(), 22.0, 0.0, "Control median");
            assert_close(scalar_value(&km, |k| k == "Median survival (Treatment)").unwrap(), 60.0, 0.0, "Treatment median");
            assert_close(scalar_value(&km, |k| k == "Log-rank P value").unwrap(), 0.000_759_552_7, 1e-9, "log-rank P");
        },
    });
}

#[test]
fn publication_figure_recipe_passes_preflight_on_the_guides_tables() {
    run_guide_batch(&GuideBatchCase {
        label: "guide_table_figure",
        inputs: vec![("endpoint-efficacy.csv", guide_table_csv(FIGURE_GUIDE)), ("dose-response.csv", guide_table_csv(DOSE_GUIDE))],
        doc_md: FIGURE_GUIDE,
        recipe_anchor: "{#publication-figure}",
        manifest_name: "publication-figure.json",
        verify: |dir, reply| {
            assert_welch_anova_with_games_howell(reply, "res-anova");
            assert_eq!(step_result(reply, "fit.run", "res-4pl")["fitted_curves_count"], 2);
            let preflight = step_result(reply, "graph.preflightCheck", "layout-fig1");
            assert_eq!(preflight["passed"], true, "{preflight}");
            assert!(reply.get("warnings").is_none(), "{}", reply["warnings"]);
            let doc = curvebook_format::open_project_file(&dir.join("figure-1.curvebook")).unwrap();
            assert_eq!(drawn_curves(&doc, "graph-panel-a"), [true, true]);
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
