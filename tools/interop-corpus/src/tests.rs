use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_platform::sha256::sha256_hex;

use super::conformance::{check_verified_design_gates, format_error_subclass, is_documented_safety_cap_error};
use super::observe::{decode_cp1252_for_observation, parse_lazy_zip_cd, read_lazy_entry, split_csv_probe_fields};
use super::{
    CandidateStructure, DeclaredCoverage, DialectProfileBuilder, FeatureOutcome, InteropCorpusOptions, StaticFeatureCoverage, check_conformance,
    discover_corpus_files, enforce_strict_gates, observe_archive_bytes, observe_pzfx_bytes, parse_args, parse_provenance_tsv, run_with_options,
    validate_corpus_root, verify_static_coverage_table,
};
struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!("cb-interop-{label}-{}-{nanos}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn git_repo(label: &str) -> Self {
        let dir = Self::new(label);
        for args in [&["init", "-q"][..], &["config", "user.name", "Test"], &["config", "user.email", "test@example.com"]] {
            dir.run_git(args);
        }
        dir
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn join(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.0.join(rel)
    }
    fn write(&self, rel: &str, content: &str) -> PathBuf {
        self.write_bytes(rel, content.as_bytes())
    }
    fn write_bytes(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&full, bytes).unwrap();
        full
    }
    fn run_git(&self, args: &[&str]) {
        let out = std::process::Command::new("git").current_dir(&self.0).args(args).output().unwrap();
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
    }
    fn git_add_all(&self) {
        self.run_git(&["add", "-A"]);
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct TestZipWriter(Vec<(String, Vec<u8>)>);

impl TestZipWriter {
    fn new() -> Self {
        Self(Vec::new())
    }
    fn add_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.0.push((name.to_owned(), bytes));
        Ok(())
    }
    fn finish(self) -> Result<Vec<u8>, String> {
        use std::io::Write;
        let mut out = Vec::new();
        let mut archive = rawzip::ZipArchiveWriter::new(&mut out);
        for (name, data) in self.0 {
            let (mut entry, config) = archive
                .new_file(&name)
                .compression_method(rawzip::CompressionMethod::STORE)
                .start()
                .map_err(|e| format!("test zip start_file: {e}"))?;
            let mut writer = config.wrap(&mut entry);
            writer.write_all(&data).map_err(|e| format!("test zip write: {e}"))?;
            let (_, desc) = writer.finish().map_err(|e| format!("test zip wrap finish: {e}"))?;
            entry.finish(desc).map_err(|e| format!("test zip entry finish: {e}"))?;
        }
        archive.finish().map_err(|e| format!("test zip finish: {e}"))?;
        Ok(out)
    }
}

fn sample_pzfx_xml(y_format: &str, subcols: usize, trailing: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <PrismFile PrismXMLVersion=\"6.00\">\n\
         <Created><OriginalVersion CreatedByProgram=\"Synthetic\" Login=\"tester\" DateTime=\"2026-01-01\"/></Created>\n\
         <InfoSequence><Ref ID=\"Info0\" Selected=\"1\"/></InfoSequence>\n\
         <TableSequence><Ref ID=\"Table0\" Selected=\"1\"/></TableSequence>\n\
         <Info ID=\"Info0\"><Title>Meta</Title><Constant><Name>Date</Name><Value>2026-11-26</Value></Constant></Info>\n\
         <Table ID=\"Table0\" TableType=\"XY\" XFormat=\"numbers\" YFormat=\"{y_format}\" Subcolumns=\"{subcols}\">\n\
         <Title>Synthetic <Font Face=\"Symbol\">a</Font><sup>2</sup></Title>\n\
         <XColumn Decimals=\"2\"><Title>X</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>\n\
         <YColumn Decimals=\"2\"><Title>Y</Title>\
         <Subcolumn><Title>Mean</Title><d>10</d><d Excluded=\"1\">20</d></Subcolumn>\
         <Subcolumn><Title>Err</Title><d>1.5</d><d>2.5</d></Subcolumn>\
         </YColumn>\n\
         </Table>\n\
         <Template>QUJDRA==</Template>\n\
         </PrismFile>{trailing}"
    )
}

fn build_synthetic_archive(version: &str, with_opaque: bool) -> Vec<u8> {
    let mut zw = TestZipWriter::new();
    let doc = format!(
        "{{\"formatVersion\":\"1\",\"minFormatVersion\":\"1\",\"createdBy\":{{\"version\":\"{version}\"}},\"sheets\":{{\"data\":[\"11111111-1111-1111-1111-111111111111\"],\"analyses\":[\"22222222-2222-2222-2222-222222222222\"]}},\"sheetAttributesMap\":{{\"11111111-1111-1111-1111-111111111111\":{{\"title\":\"Data 1\"}}}}}}"
    );
    zw.add_file("document.json", doc.into_bytes()).unwrap();
    let sheet = r#"{"title":"Data 1","table":{"uid":"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa","dataFormat":"y_sd","xDataSet":"x1","dataSets":["ds1"]}}"#;
    zw.add_file("data/sheets/11111111-1111-1111-1111-111111111111/sheet.json", sheet.as_bytes().to_vec()).unwrap();
    zw.add_file("data/tables/aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa/data.csv", b"1,10.0,1.2\n2,20.0,2.4\n".to_vec()).unwrap();
    let analysis = r#"{"title":"Fit","preferredResultSheet":"33333333-3333-3333-3333-333333333333","parameters":{"method":"ols"}}"#;
    zw.add_file("analyses/22222222-2222-2222-2222-222222222222/sheet.json", analysis.as_bytes().to_vec()).unwrap();
    zw.add_file("graphs/preview.png", b"\x89PNG\r\n\x1a\n".to_vec()).unwrap();
    if with_opaque {
        zw.add_file("cache/blob.bin", b"\x00\x01\x02\x03".to_vec()).unwrap();
    }
    zw.finish().unwrap()
}

#[test]
fn parse_args_handles_flags_and_rejects_unknown() {
    let parsed = parse_args(&[
        String::from("--strict"),
        String::from("--observe"),
        String::from("--structural-only"),
        String::from("--corpus"),
        String::from("my-dir"),
        String::from("--ledger-dir"),
        String::from("plan/format-observations"),
    ])
    .unwrap();
    assert!(parsed.strict && parsed.observe && parsed.structural_only && !parsed.help);
    assert_eq!(parsed.corpus_override.as_deref(), Some(std::path::Path::new("my-dir")));
    assert!(parse_args(&[String::from("--bogus")]).is_err());
    assert!(parse_args(&[String::from("--corpus")]).is_err());
}

#[test]
fn repo_internal_corpus_requires_gitignored_and_untracked() {
    // 1. Non-gitignored directory inside a git repo must be refused.
    let repo = TestDir::git_repo("interop-unignored");
    repo.write("local-corpus/a.pzfx", &sample_pzfx_xml("SD", 2, ""));
    let err = validate_corpus_root(repo.path(), &repo.join("local-corpus")).unwrap_err();
    assert!(err.contains("not gitignored"), "{err}");

    // 2. Gitignored directory with a force-tracked file must be refused.
    repo.write(".gitignore", "/local-corpus\n");
    repo.run_git(&["add", "-f", "--", "local-corpus/a.pzfx"]);
    let err_tracked = validate_corpus_root(repo.path(), &repo.join("local-corpus")).unwrap_err();
    assert!(err_tracked.contains("tracked git files"), "{err_tracked}");

    // 3. Gitignored directory with zero tracked files must succeed.
    repo.run_git(&["rm", "--cached", "--", "local-corpus/a.pzfx"]);
    assert!(validate_corpus_root(repo.path(), &repo.join("local-corpus")).is_ok());
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_escaping_corpus_root_and_broken_symlinks() {
    use std::os::unix::fs::symlink;

    let outside = TestDir::new("interop-outside");
    let secret = outside.write("secret.pzfx", &sample_pzfx_xml("SD", 2, ""));

    let corpus = TestDir::new("interop-sym-escape");
    symlink(&secret, corpus.join("escape.pzfx")).unwrap();
    let canon = std::fs::canonicalize(corpus.path()).unwrap();
    let err = discover_corpus_files(&canon).unwrap_err();
    assert!(err.contains("symlink escaping corpus root"), "{err}");

    let broken = TestDir::new("interop-sym-broken");
    symlink("/nonexistent/missing.pzfx", broken.join("dangling.pzfx")).unwrap();
    let canon_broken = std::fs::canonicalize(broken.path()).unwrap();
    let err_broken = discover_corpus_files(&canon_broken).unwrap_err();
    assert!(err_broken.contains("broken or unresolvable symlink"), "{err_broken}");
}

#[test]
fn provenance_verification_filtering_and_strict_mode() {
    let repo = TestDir::git_repo("interop-prov-e2e");
    repo.write(".gitignore", "/corpus\n/plan/*\n");
    repo.git_add_all();

    let xml_bytes = sample_pzfx_xml("SD", 2, "TRAILING_TAIL").into_bytes();
    let pcff_bytes = b"PCFF\x00\x01\x02legacy_binary".to_vec();
    let zip_bytes = build_synthetic_archive("10.2.1", true);

    repo.write_bytes("corpus/ext/rec1/a.pzfx", &xml_bytes);
    repo.write_bytes("corpus/ext/rec1/legacy.pzfx", &pcff_bytes);
    repo.write_bytes("corpus/ext/rec2/b.prism", &zip_bytes);
    repo.write("corpus/ext/.DS_Store", "mac");
    repo.write("corpus/ext/fetch.log", "log");
    repo.write("corpus/ext/inprogress.pzfx.part", "partial");

    // CRLF provenance.tsv with valid SHA-256 hashes.
    let tsv = format!(
        "source\tid\tdoi\tlicence\turl\tpath\tbytes\tsha256\r\n\
         zenodo\t101\t10.5281/zenodo.101\tCC-BY-4.0\thttps://example.org/1\trec1/a.pzfx\t{}\t{}\r\n\
         zenodo\t101\t10.5281/zenodo.101\tCC-BY-4.0\thttps://example.org/2\trec1/legacy.pzfx\t{}\t{}\r\n\
         dryad\t202\t10.5061/dryad.202\tCC0-1.0\thttps://example.org/3\trec2/b.prism\t{}\t{}\r\n",
        xml_bytes.len(),
        sha256_hex(&xml_bytes),
        pcff_bytes.len(),
        sha256_hex(&pcff_bytes),
        zip_bytes.len(),
        sha256_hex(&zip_bytes),
    );
    repo.write("corpus/ext/provenance.tsv", &tsv);

    let parsed_prov = parse_provenance_tsv(&tsv).unwrap();
    assert_eq!(parsed_prov.len(), 3);

    let opts = InteropCorpusOptions {
        strict: true,
        observe: true,
        structural_only: true,
        help: false,
        corpus_override: Some(repo.join("corpus/ext")),
        ledger_dir_override: Some(repo.join("plan/format-observations")),
    };
    let summary = run_with_options(repo.path(), &opts).unwrap();
    assert!(enforce_strict_gates(&summary).is_ok(), "{summary:?}");
    assert_eq!(summary.provenance_verified, 3);
    assert_eq!(summary.provenance_missing, 0);
    assert_eq!(summary.provenance_hash_mismatch, 0);
    assert_eq!(summary.skipped_dotfiles, 1);
    assert_eq!(summary.skipped_partial_downloads, 1);
    assert_eq!(summary.skipped_manifests_and_logs, 2); // provenance.tsv + fetch.log
    assert_eq!(summary.pzfx_xml_total, 1);
    assert_eq!(summary.pcff_binary_total, 1);
    assert_eq!(summary.pcff_with_pzfx_ext, 1);
    assert_eq!(summary.archive_total, 1);
    assert_eq!(summary.pzfx_with_trailing_non_ws, 1);
    assert_eq!(summary.pzfx_with_template, 1);
    assert_eq!(summary.pzfx_files_with_symbol_font, 1);
    assert_eq!(summary.pzfx_table_seq_refs, 1);
    assert_eq!(summary.archive_opaque_entries_total, 1);
    assert_eq!(summary.archive_major_versions.get(&10), Some(&1));

    // Ledger outputs were written into gitignored plan/format-observations/.
    assert!(repo.join("plan/format-observations/summary.json").is_file());
    assert!(repo.join("plan/format-observations/pzfx-observations.jsonl").is_file());
    assert!(repo.join("plan/format-observations/archive-observations.jsonl").is_file());
    assert!(repo.join("plan/format-observations/pzfx-dialect-profile.json").is_file());
    assert!(repo.join("plan/format-observations/archive-dialect-profile.json").is_file());

    // Tampering with a file must trigger SHA-256 mismatch and fail --strict.
    repo.write_bytes("corpus/ext/rec1/a.pzfx", b"<PrismFile PrismXMLVersion=\"6.00\"/>");
    let bad_summary = run_with_options(repo.path(), &opts).unwrap();
    assert_eq!(bad_summary.provenance_hash_mismatch, 1);
    assert!(enforce_strict_gates(&bad_summary).unwrap_err().contains("SHA-256"));

    // Unrecorded extra file must trigger provenance_missing and fail --strict.
    repo.write_bytes("corpus/ext/rec1/untracked.pzfx", &xml_bytes);
    let miss_summary = run_with_options(repo.path(), &opts).unwrap();
    assert_eq!(miss_summary.provenance_missing, 1);
    assert!(enforce_strict_gates(&miss_summary).unwrap_err().contains("missing provenance.tsv"));
}

#[test]
fn structural_observers_skip_pcff_and_capture_xml_and_archive_details() {
    assert!(observe_pzfx_bytes(b"PCFFbinary", "id", "t", "s", "r", "l").is_none());
    let xml = sample_pzfx_xml("CV", 2, "\n\x00\x01bin");
    let obs = observe_pzfx_bytes(xml.as_bytes(), "sha256:abc", "unix:1", "zenodo", "zenodo:1", "CC-BY-4.0").unwrap();
    assert_eq!(obs.xml_schema_version.as_deref(), Some("6.00"));
    assert_eq!(obs.trailing_class, "binary");
    assert_eq!(obs.template_elements, 1);
    assert_eq!(obs.cv_diagnostics.cv_tables, 1);
    assert_eq!(obs.cv_diagnostics.numeric_pairs, 2);
    assert_eq!(obs.info_constant_shapes.get("iso_date"), Some(&1));
    assert!(!obs.parent_child_orders.contains_key("Title"), "mixed-content rich-text parents must not impose child order");

    let arc_bytes = build_synthetic_archive("11.0.2", false);
    let arc_obs = observe_archive_bytes(&arc_bytes, "sha256:def", "unix:1", "dryad", "dryad:1", "CC0-1.0");
    assert_eq!(arc_obs.dialect, "external_id_indexed");
    assert_eq!(arc_obs.major_version, Some(11));
    assert_eq!(arc_obs.opaque_entries, 0);
    assert!(arc_obs.has_analysis_params_json);
    assert!(arc_obs.has_graph_previews);
    assert_eq!(arc_obs.csv_header_probe.get("row0_all_numeric_headerless"), Some(&1));
}

#[test]
fn conformance_profile_honors_exclusion_list_outcomes_and_static_table_sync() {
    let mut builder = DialectProfileBuilder::new(".pzfx");
    let order = BTreeMap::from([(String::from("<Root>"), vec![String::from("Created"), String::from("Info"), String::from("Table")])]);

    // 3 files across 2 distinct sources share core features + an excluded Login attr.
    // A rare feature appears in 3 files from ONLY 1 source -> InsufficientCorpusCoverage.
    // A two-file feature appears in 2 files from 2 sources -> InsufficientCorpusCoverage.
    for (fid, rec, extra) in [
        ("f1", "srcA:1", &["feat:single_source_only", "feat:two_files_only"][..]),
        ("f2", "srcA:1", &["feat:single_source_only"][..]),
        ("f3", "srcA:1", &["feat:single_source_only"][..]),
        ("f4", "srcB:2", &["feat:two_files_only"][..]),
    ] {
        let mut feats = BTreeSet::from([
            String::from("elem:<Root>/Table"),
            String::from("attr:Table@YFormat"),
            String::from("attr:OriginalVersion@Login"), // on EXCLUSION_LIST despite 100% presence!
            String::from("y_format:SD|Subcolumns=2"),
        ]);
        for &e in extra {
            feats.insert(e.to_owned());
        }
        builder.record_file(fid, rec, &feats, &order);
    }
    let profile = builder.build();

    // Excluded 100%-present attribute MUST NOT appear in required_features().
    let req = profile.required_features();
    assert!(req.contains("elem:<Root>/Table"));
    assert!(!req.contains("attr:OriginalVersion@Login"), "excluded feature must never be required");

    // 1. Conformant candidate (omits excluded Login, includes required features, respects order).
    let good = CandidateStructure {
        emitted_features: BTreeSet::from([
            String::from("elem:<Root>/Table"),
            String::from("attr:Table@YFormat"),
            String::from("y_format:SD|Subcolumns=2"),
        ]),
        parent_child_orders: BTreeMap::from([(String::from("<Root>"), vec![String::from("Info"), String::from("Table")])]),
        coverage_features: BTreeSet::from([
            String::from("y_format:SD|Subcolumns=2"),
            String::from("feat:single_source_only"),
            String::from("feat:two_files_only"),
        ]),
    };
    let good_report = check_conformance(&profile, &good);
    assert!(!good_report.has_non_conformant(), "{good_report:?}");
    assert_eq!(good_report.feature_outcomes.get("y_format:SD|Subcolumns=2"), Some(&FeatureOutcome::Conformant));
    assert_eq!(
        good_report.feature_outcomes.get("feat:single_source_only"),
        Some(&FeatureOutcome::InsufficientCorpusCoverage { files: 3, sources: 1 })
    );
    assert_eq!(good_report.feature_outcomes.get("feat:two_files_only"), Some(&FeatureOutcome::InsufficientCorpusCoverage { files: 2, sources: 2 }));

    // 2. Non-conformant candidate: emits excluded attr, misses required feature, reverses order.
    let bad = CandidateStructure {
        emitted_features: BTreeSet::from([
            String::from("elem:<Root>/Table"),
            String::from("attr:OriginalVersion@Login"),
            String::from("attr:Table@InventedAttr"),
        ]),
        parent_child_orders: BTreeMap::from([(String::from("<Root>"), vec![String::from("Table"), String::from("Info")])]),
        coverage_features: BTreeSet::new(),
    };
    let bad_report = check_conformance(&profile, &bad);
    assert!(bad_report.has_non_conformant());
    assert!(bad_report.violations.iter().any(|v| v.contains("excluded")), "{bad_report:?}");
    assert!(bad_report.violations.iter().any(|v| v.contains("missing required")), "{bad_report:?}");
    assert!(bad_report.violations.iter().any(|v| v.contains("never observed")), "{bad_report:?}");
    assert!(bad_report.violations.iter().any(|v| v.contains("reversed unanimous child order")), "{bad_report:?}");

    // 3. Static coverage table sync gate rejects over-claimed Conformant rows.
    let valid_table = [
        StaticFeatureCoverage { feature: "y_format:SD|Subcolumns=2", declared: DeclaredCoverage::Conformant },
        StaticFeatureCoverage { feature: "feat:single_source_only", declared: DeclaredCoverage::InsufficientCoverage },
    ];
    assert!(verify_static_coverage_table(&profile, &valid_table).is_ok());

    let overclaimed_table = [StaticFeatureCoverage { feature: "feat:single_source_only", declared: DeclaredCoverage::Conformant }];
    let sync_errs = verify_static_coverage_table(&profile, &overclaimed_table).unwrap_err();
    assert_eq!(sync_errs.len(), 1);
    assert!(sync_errs[0].contains("feat:single_source_only"), "{sync_errs:?}");

    // 4. Warned zero-file gaps classify as InsufficientCorpusCoverage instead of NonConformant.
    let gap_cand = CandidateStructure {
        emitted_features: BTreeSet::from([
            String::from("elem:<Root>/Table"),
            String::from("attr:Table@YFormat"),
            String::from("y_format:SD|Subcolumns=2"),
            String::from("y_format:CVN|Subcolumns=<missing>|Replicates=<missing>"),
        ]),
        parent_child_orders: BTreeMap::new(),
        coverage_features: BTreeSet::new(),
    };
    let warned = BTreeSet::from([String::from("y_format:CVN|Subcolumns=<missing>|Replicates=<missing>")]);
    let gap_rep = super::check_conformance_with_warned_gaps(&profile, &gap_cand, &warned);
    assert!(!gap_rep.has_non_conformant(), "{gap_rep:?}");
    assert_eq!(
        gap_rep.feature_outcomes.get("y_format:CVN|Subcolumns=<missing>|Replicates=<missing>"),
        Some(&FeatureOutcome::InsufficientCorpusCoverage { files: 0, sources: 0 })
    );
    assert_eq!(super::classify_pzfx_diff_location("data[0:SecretTable].col[2][4][1].excluded"), "data.col.excluded");
}

#[test]
fn full_pipeline_verifies_pzfx_roundtrip_archive_fidelity_and_analysis_diagnostics() {
    let repo = TestDir::git_repo("interop-full-pipeline");
    repo.write(".gitignore", "/corpus\n/plan/*\n");
    repo.git_add_all();

    let pzfx_xml = sample_pzfx_xml("SD", 2, "");
    let pzfx_bytes = pzfx_xml.as_bytes().to_vec();

    // Build an external ID-indexed `.prism` archive with a 2-column Column table and a
    // T_TESTS_AND_NONPARAMETRIC analysis (parameters + cached results.json).
    let mut zw = TestZipWriter::new();
    let doc = r#"{
        "formatVersion":"1-6-0",
        "minFormatVersion":"1-0-0",
        "createdBy":{"version":"10.4.1.627"},
        "sheets":{"data":["11111111-1111-1111-1111-111111111111"],"analyses":["22222222-2222-2222-2222-222222222222"]},
        "sheetAttributesMap":{"11111111-1111-1111-1111-111111111111":{"title":"Groups"}}
    }"#;
    zw.add_file("document.json", doc.as_bytes().to_vec()).unwrap();
    let sheet = r#"{
        "title":"Groups",
        "table":{
            "uid":"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
            "format":"column",
            "dataFormat":"y_single",
            "dataSets":["ds1","ds2"]
        }
    }"#;
    zw.add_file("data/sheets/11111111-1111-1111-1111-111111111111/sheet.json", sheet.as_bytes().to_vec()).unwrap();
    let ds1 = r#"{"title":"Ctrl","format":"y_single","replicates":[{"valueType":"real","cellAttributes":[{"rows":"2","attributes":["EXCLUDED"]}]}]}"#;
    let ds2 = r#"{"title":"Treat","format":"y_single","replicates":[{"valueType":"real"}]}"#;
    zw.add_file("data/sets/ds1.json", ds1.as_bytes().to_vec()).unwrap();
    zw.add_file("data/sets/ds2.json", ds2.as_bytes().to_vec()).unwrap();
    zw.add_file("data/tables/aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa/data.csv", b"10,20\n12,22\n99,24\n14,26\n".to_vec()).unwrap();
    let an_sheet = r#"{
        "title":"Unpaired t",
        "analysisClass":"T_TESTS_AND_NONPARAMETRIC",
        "inputSheets":[{"uid":"11111111-1111-1111-1111-111111111111","title":"Groups"}]
    }"#;
    let an_params = r#"{"content":{"experimentalDesign":"UNPAIRED_T_TEST","options":{"pValueTailType":"P_VALUE_TWO_TAILED"}}}"#;
    let an_results = r#"{"content":{"status":{"error":"","warning":[]},"pValue":0.001}}"#;
    zw.add_file("analyses/22222222-2222-2222-2222-222222222222/sheet.json", an_sheet.as_bytes().to_vec()).unwrap();
    zw.add_file("analyses/22222222-2222-2222-2222-222222222222/parameters.json", an_params.as_bytes().to_vec()).unwrap();
    zw.add_file("analyses/22222222-2222-2222-2222-222222222222/results.json", an_results.as_bytes().to_vec()).unwrap();
    let arc_bytes = zw.finish().unwrap();

    repo.write_bytes("corpus/ext/rec1/a.pzfx", &pzfx_bytes);
    repo.write_bytes("corpus/ext/rec2/b.prism", &arc_bytes);
    let tsv = format!(
        "source\tid\tdoi\tlicence\turl\tpath\tbytes\tsha256\n\
         zenodo\t101\t10.5281/zenodo.101\tCC-BY-4.0\thttps://example.org/1\trec1/a.pzfx\t{}\t{}\n\
         zenodo\t102\t10.5281/zenodo.102\tCC0-1.0\thttps://example.org/2\trec2/b.prism\t{}\t{}\n",
        pzfx_bytes.len(),
        sha256_hex(&pzfx_bytes),
        arc_bytes.len(),
        sha256_hex(&arc_bytes),
    );
    repo.write("corpus/ext/provenance.tsv", &tsv);

    let opts = InteropCorpusOptions {
        strict: true,
        observe: false,
        structural_only: false,
        help: false,
        corpus_override: Some(repo.join("corpus/ext")),
        ledger_dir_override: None,
    };
    let summary = run_with_options(repo.path(), &opts).unwrap();
    assert!(enforce_strict_gates(&summary).is_ok(), "{summary:?}");
    assert_eq!(summary.pipeline.pzfx_import_ok, 1);
    assert_eq!(summary.pipeline.pzfx_export_ok, 1);
    assert_eq!(summary.pipeline.pzfx_reimport_ok, 1);
    assert_eq!(summary.pipeline.pzfx_reexport_identical, 1);
    assert_eq!(summary.pipeline.pzfx_reexport_diff_files, 0);
    assert_eq!(summary.pipeline.archive_import_ok, 1);
    assert_eq!(summary.pipeline.archive_fidelity_files_checked, 1);
    assert_eq!(summary.pipeline.archive_fidelity_tables_checked, 1);
    assert_eq!(summary.pipeline.archive_fidelity_diff_files, 0);
    assert!(summary.pipeline.archive_fidelity_cells_checked >= 8);
    assert!(summary.pipeline.archive_analysis_diagnostics.len() >= 11);
    let ttest = summary.pipeline.archive_analysis_diagnostics.get("T_TESTS_AND_NONPARAMETRIC").unwrap();
    assert_eq!(ttest.analyses_observed, 1);
    assert_eq!(ttest.translated_clean, 1);
    assert_eq!(ttest.recomputed_ok, 1);
    assert_eq!(ttest.recompute_panics, 0);
    let ttest_variant = ttest.variants.get("T_TESTS_AND_NONPARAMETRIC | UNPAIRED_T_TEST | two-tailed").unwrap();
    assert_eq!(ttest_variant.recomputed_ok, 1);
}

#[test]
fn verified_design_strict_gate_enforces_all_thresholds() {
    use curvebook_format::{CorpusDesignEvidence, DesignTail, VerifiedAnalysisDesign};

    use super::conformance::check_verified_design_gates;
    use super::report::{AnalysisClassDiagnosticSummary, DesignVariantDiagnostic};

    let tukey_design = VerifiedAnalysisDesign {
        foreign_class: "ONE_WAY_ANOVA",
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: Some("ALL_VS_ALL"),
        post_test: Some("TUKEY"),
        requires_pairwise_check: true,
        evidence: CorpusDesignEvidence { analyses_compared: 100, distinct_source_records: 5, analyses_fully_agreed: 100, verified_on: "2026-11-27" },
        notes: "synthetic test design",
    };
    let no_post_test_design = VerifiedAnalysisDesign {
        foreign_class: "ONE_WAY_ANOVA",
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 25, distinct_source_records: 2, analyses_fully_agreed: 25, verified_on: "2026-11-27" },
        notes: "synthetic non-pairwise design",
    };

    let make_diag = |vd: &VerifiedAnalysisDesign, compared: usize, agreed: usize, sources: usize, pw_compared: usize| {
        let key = vd.design_key();
        let label = key.canonical_label();
        let mut src_set = BTreeSet::new();
        for i in 0..sources {
            src_set.insert(format!("src:{i}"));
        }
        let mut cls = AnalysisClassDiagnosticSummary::default();
        cls.variants.insert(
            label,
            DesignVariantDiagnostic {
                design_key: Some(key),
                recomputed_ok: compared,
                analyses_compared: compared,
                analyses_fully_agreed: agreed,
                pairwise_compared: pw_compared,
                pairwise_agreed: pw_compared,
                source_records_compared: src_set,
                disagreed_scalar_keys: BTreeMap::new(),
                ..DesignVariantDiagnostic::default()
            },
        );
        BTreeMap::from([(vd.foreign_class.to_owned(), cls)])
    };

    // 1. Passing case (exact 99% boundary with 2 sources and pairwise coverage).
    let mut failures = Vec::new();
    check_verified_design_gates(&make_diag(&tukey_design, 100, 99, 2, 12), &[tukey_design], &mut failures);
    assert!(failures.is_empty(), "expected pass at 99%/2-source/pairwise bar: {failures:?}");

    // Non-pairwise design passes even with 0 pairwise comparisons.
    let mut no_pw_failures = Vec::new();
    check_verified_design_gates(&make_diag(&no_post_test_design, 20, 20, 2, 0), &[no_post_test_design], &mut no_pw_failures);
    assert!(no_pw_failures.is_empty(), "non-pairwise design should pass with 0 pairwise checks: {no_pw_failures:?}");

    // 2. Missing variant fails.
    let mut missing_failures = Vec::new();
    check_verified_design_gates(&BTreeMap::new(), &[tukey_design], &mut missing_failures);
    assert_eq!(missing_failures.len(), 1);
    assert!(missing_failures[0].contains("missing from corpus diagnostics"), "{missing_failures:?}");

    // 3. Below MIN_VERIFIED_DESIGN_ANALYSES (19 < 20) fails.
    let mut low_n_failures = Vec::new();
    check_verified_design_gates(&make_diag(&tukey_design, 19, 19, 3, 10), &[tukey_design], &mut low_n_failures);
    assert_eq!(low_n_failures.len(), 1);
    assert!(low_n_failures[0].contains("analyses compared"), "{low_n_failures:?}");

    // 4. Below MIN_VERIFIED_DESIGN_SOURCES (1 < 2) fails.
    let mut low_src_failures = Vec::new();
    check_verified_design_gates(&make_diag(&tukey_design, 25, 25, 1, 10), &[tukey_design], &mut low_src_failures);
    assert_eq!(low_src_failures.len(), 1);
    assert!(low_src_failures[0].contains("distinct source record"), "{low_src_failures:?}");

    // 5. Below 99% agreement (98/100) fails.
    let mut low_agree_failures = Vec::new();
    check_verified_design_gates(&make_diag(&tukey_design, 100, 98, 3, 10), &[tukey_design], &mut low_agree_failures);
    assert_eq!(low_agree_failures.len(), 1);
    assert!(low_agree_failures[0].contains("below 99%"), "{low_agree_failures:?}");

    // 6. Pairwise-required design with 0 pairwise comparisons fails.
    let mut zero_pw_failures = Vec::new();
    check_verified_design_gates(&make_diag(&tukey_design, 25, 25, 3, 0), &[tukey_design], &mut zero_pw_failures);
    assert_eq!(zero_pw_failures.len(), 1);
    assert!(zero_pw_failures[0].contains("0 pairwise comparisons"), "{zero_pw_failures:?}");
}

#[test]
fn pcff_named_archive_corrupt_and_safety_cap_strict_classification() {
    let repo = TestDir::git_repo("interop-strict-classes");
    repo.write(".gitignore", "/corpus\n/plan/*\n");
    repo.git_add_all();

    let pzfx_bytes = sample_pzfx_xml("SD", 2, "").into_bytes();
    let pcff_archive_bytes = b"PCFF\x00\x01\x02legacy_binary_with_archive_ext".to_vec();
    let corrupt_zip_bytes = b"PK\x03\x04truncated_without_eocd".to_vec();

    // Construct a valid `.prism` archive whose table declares > MAX_DATA_SETS columns so it
    // cleanly trips the documented `Doc:TooManyDataSets` safety cap.
    let mut zw = TestZipWriter::new();
    let doc = r#"{
        "formatVersion":"1-6-0",
        "createdBy":{"version":"10.4.1.627"},
        "sheets":{"data":["11111111-1111-1111-1111-111111111111"]},
        "sheetAttributesMap":{"11111111-1111-1111-1111-111111111111":{"title":"TooWide"}}
    }"#;
    zw.add_file("document.json", doc.as_bytes().to_vec()).unwrap();
    let over_cap = curvebook_doc::MAX_DATA_SETS + 1;
    let ds_ids = vec!["\"ds-0\""; over_cap];
    let sheet = format!(
        "{{\"title\":\"TooWide\",\"table\":{{\"uid\":\"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa\",\"format\":\"column\",\"dataFormat\":\"y_single\",\"dataSets\":[{}]}}}}",
        ds_ids.join(",")
    );
    zw.add_file("data/sheets/11111111-1111-1111-1111-111111111111/sheet.json", sheet.into_bytes()).unwrap();
    zw.add_file("data/sets/ds-0.json", br#"{"title":"Y","replicates":[{"valueType":"real"}]}"#.to_vec()).unwrap();
    zw.add_file("data/tables/aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa/data.csv", b"1\n".to_vec()).unwrap();
    let cap_archive_bytes = zw.finish().unwrap();

    repo.write_bytes("corpus/ext/rec1/valid.pzfx", &pzfx_bytes);
    repo.write_bytes("corpus/ext/rec1/legacy.prism", &pcff_archive_bytes);
    repo.write_bytes("corpus/ext/rec2/corrupt.prism", &corrupt_zip_bytes);
    repo.write_bytes("corpus/ext/rec2/overcap.prism", &cap_archive_bytes);

    let tsv = format!(
        "source\tid\tdoi\tlicence\turl\tpath\tbytes\tsha256\n\
         zenodo\t1\t10.5281/zenodo.1\tCC-BY-4.0\thttps://example.org/1\trec1/valid.pzfx\t{}\t{}\n\
         zenodo\t1\t10.5281/zenodo.1\tCC-BY-4.0\thttps://example.org/2\trec1/legacy.prism\t{}\t{}\n\
         zenodo\t2\t10.5281/zenodo.2\tCC0-1.0\thttps://example.org/3\trec2/corrupt.prism\t{}\t{}\n\
         zenodo\t2\t10.5281/zenodo.2\tCC0-1.0\thttps://example.org/4\trec2/overcap.prism\t{}\t{}\n",
        pzfx_bytes.len(),
        sha256_hex(&pzfx_bytes),
        pcff_archive_bytes.len(),
        sha256_hex(&pcff_archive_bytes),
        corrupt_zip_bytes.len(),
        sha256_hex(&corrupt_zip_bytes),
        cap_archive_bytes.len(),
        sha256_hex(&cap_archive_bytes),
    );
    repo.write("corpus/ext/provenance.tsv", &tsv);

    let opts = InteropCorpusOptions {
        strict: true,
        observe: false,
        structural_only: false,
        help: false,
        corpus_override: Some(repo.join("corpus/ext")),
        ledger_dir_override: None,
    };
    let summary = run_with_options(repo.path(), &opts).unwrap();
    assert!(enforce_strict_gates(&summary).is_ok(), "{summary:?}");
    assert_eq!(summary.pcff_binary_total, 1);
    assert_eq!(summary.pcff_with_archive_ext, 1);
    assert_eq!(summary.archive_total, 2);
    assert_eq!(summary.pipeline.pzfx_import_ok, 1);
    assert_eq!(summary.pipeline.archive_known_corrupt_err, 1);
    assert_eq!(summary.pipeline.corrupt_file_classes.get(".prism:InvalidZip"), Some(&1));
    assert_eq!(summary.pipeline.archive_safety_cap_err, 1);
    assert_eq!(summary.pipeline.safety_cap_refusal_classes.get(".prism:Doc:TooManyDataSets"), Some(&1));
    assert_eq!(summary.pipeline.archive_valid_import_err, 0);
    assert_eq!(summary.pipeline.pzfx_valid_import_err, 0);

    // Strict gates must reject unexpected valid errors, engine recalc errors, unexpected
    // round-trip errors, and missing ANALYSIS_MAPPINGS rows.
    let mut bad_recalc = summary.clone();
    bad_recalc.pipeline.engine_recalc_err = 1;
    assert!(enforce_strict_gates(&bad_recalc).unwrap_err().contains("engine recalculation"));

    let mut bad_rt = summary.clone();
    bad_rt.pipeline.curvebook_roundtrip_unexpected_err = 1;
    assert!(enforce_strict_gates(&bad_rt).unwrap_err().contains(".curvebook round-trip"));

    let mut bad_mapping = summary;
    bad_mapping.pipeline.archive_analysis_diagnostics.remove("T_TESTS_AND_NONPARAMETRIC");
    assert!(enforce_strict_gates(&bad_mapping).unwrap_err().contains("ANALYSIS_MAPPINGS"));
}

#[test]
fn issue_79_transform_diagnostics_recomputes_and_verifies_cached_values() {
    let repo = TestDir::git_repo("interop-issue79");
    repo.write(".gitignore", "/corpus\n/plan/*\n");
    repo.git_add_all();

    // Build an external `.prism` archive with one XY source table and two `TRNSFORM` analyses:
    // 1. `an-div`: Y/K with K = 100.0 (all datasets)
    // 2. `an-lb`: simultaneous 1/X & 1/Y (Lineweaver-Burk reciprocal)
    let mut zw = TestZipWriter::new();
    let doc = r#"{
        "formatVersion":"1-6-0",
        "createdBy":{"version":"10.4.1.627"},
        "sheets":{"data":["s-xy"],"analyses":["an-div","an-lb"]},
        "sheetAttributesMap":{"s-xy":{"title":"Kinetics"}}
    }"#;
    zw.add_file("document.json", doc.as_bytes().to_vec()).unwrap();
    zw.add_file(
        "data/sheets/s-xy/sheet.json",
        br#"{"title":"Kinetics","table":{"uid":"t-xy","format":"xy","dataFormat":"y_single","xDataSetFormat":"y_single","xDataSet":"ds-x","dataSets":["ds-y1","ds-y2"]}}"#.to_vec(),
    )
    .unwrap();
    zw.add_file("data/sets/ds-x.json", br#"{"title":"X","replicates":[{"valueType":"real"}]}"#.to_vec()).unwrap();
    zw.add_file("data/sets/ds-y1.json", br#"{"title":"Y1","replicates":[{"valueType":"real"}]}"#.to_vec()).unwrap();
    zw.add_file("data/sets/ds-y2.json", br#"{"title":"Y2","replicates":[{"valueType":"real"}]}"#.to_vec()).unwrap();
    zw.add_file("data/tables/t-xy/data.csv", b"2,100,200\n4,50,400\n".to_vec()).unwrap();

    // Analysis 1: Y/K (K=100)
    zw.add_file(
        "analyses/an-div/sheet.json",
        br#"{"uid":"an-div","title":"Div100","analysisClass":"TRNSFORM","isAllDataAnalyzed":true,"inputSheets":[{"uid":"s-xy"}],"resultSheets":[{"uid":"rs-div","title":"Transformed data"}]}"#.to_vec(),
    )
    .unwrap();
    zw.add_file(
        "analyses/an-div/parameters.json",
        br#"{"content":{"data":{"handleReplicatesAs":"INDIVIDUAL"},"calc":{"transformType":"STANDARD","standardFunction":{"interchangeXY":false,"xTransform":{"enabled":false,"function":"X*K","k":"undefined"},"yTransform":{"enabled":true,"function":"Y/K","kSameForAll":true,"k":100.0,"kList":[]},"handleSDAs":"DELETE"}}}}"#.to_vec(),
    )
    .unwrap();
    zw.add_file("analyses/an-div/results.json", br#"{"content":{"status":{"error":"VALID","warning":[]}}}"#.to_vec()).unwrap();
    zw.add_file("analyses/an-div/result_sheets/rs-div.json", br#"{"uid":"rs-div","dataSheet":"v-div"}"#.to_vec()).unwrap();
    zw.add_file(
        "data/sheets/v-div/sheet.json",
        br#"{"uid":"v-div","table":{"uid":"tv-div","format":"view","dataFormat":"y_single","rowTitlesDataSet":"rt-1","xDataSetFormat":"y_single","xDataSet":"vx-1","dataSets":["vy-1","vy-2"]}}"#.to_vec(),
    )
    .unwrap();
    zw.add_file("data/tables/tv-div/data.csv", b",2,1,2\n,4,0.5,4\n".to_vec()).unwrap();

    // Analysis 2: 1/X & 1/Y
    zw.add_file(
        "analyses/an-lb/sheet.json",
        br#"{"uid":"an-lb","title":"Reciprocal","analysisClass":"TRNSFORM","isAllDataAnalyzed":true,"inputSheets":[{"uid":"s-xy"}],"resultSheets":[{"uid":"rs-lb","title":"Transformed data"}]}"#.to_vec(),
    )
    .unwrap();
    zw.add_file(
        "analyses/an-lb/parameters.json",
        br#"{"content":{"data":{"handleReplicatesAs":"INDIVIDUAL"},"calc":{"transformType":"STANDARD","standardFunction":{"interchangeXY":false,"xTransform":{"enabled":true,"function":"1/X","k":"undefined"},"yTransform":{"enabled":true,"function":"1/Y","kSameForAll":true,"k":"undefined","kList":[]},"handleSDAs":"DELETE"}}}}"#.to_vec(),
    )
    .unwrap();
    zw.add_file("analyses/an-lb/results.json", br#"{"content":{"status":{"error":"VALID","warning":[]}}}"#.to_vec()).unwrap();
    zw.add_file("analyses/an-lb/result_sheets/rs-lb.json", br#"{"uid":"rs-lb","dataSheet":"v-lb"}"#.to_vec()).unwrap();
    zw.add_file(
        "data/sheets/v-lb/sheet.json",
        br#"{"uid":"v-lb","table":{"uid":"tv-lb","format":"view","dataFormat":"y_single","rowTitlesDataSet":"rt-2","xDataSetFormat":"y_single","xDataSet":"vx-2","dataSets":["vy-3","vy-4"]}}"#.to_vec(),
    )
    .unwrap();
    zw.add_file("data/tables/tv-lb/data.csv", b",0.5,0.01,0.005\n,0.25,0.02,0.0025\n".to_vec()).unwrap();

    let arc_bytes = zw.finish().unwrap();
    repo.write_bytes("corpus/ext/rec1/transforms.prism", &arc_bytes);
    let tsv = format!(
        "source\tid\tdoi\tlicence\turl\tpath\tbytes\tsha256\n\
         zenodo\t1\t10.5281/zenodo.79\tCC-BY-4.0\thttps://example.org/79\trec1/transforms.prism\t{}\t{}\n",
        arc_bytes.len(),
        sha256_hex(&arc_bytes),
    );
    repo.write("corpus/ext/provenance.tsv", &tsv);

    let opts = InteropCorpusOptions {
        strict: false,
        observe: false,
        structural_only: false,
        help: false,
        corpus_override: Some(repo.join("corpus/ext")),
        ledger_dir_override: None,
    };
    let summary = run_with_options(repo.path(), &opts).unwrap();
    let tr = summary.pipeline.archive_analysis_diagnostics.get("TRNSFORM").unwrap();
    assert_eq!(tr.analyses_observed, 2);
    assert_eq!(tr.translated_clean, 2);
    assert_eq!(tr.translated_blocked, 0);
    assert_eq!(tr.recomputed_ok, 2);
    assert_eq!(tr.recompute_panics, 0);
    assert_eq!(tr.scalars_compared, 12);
    assert_eq!(tr.scalars_agreed, 12);
    assert_eq!(tr.scalars_disagreed, 0);
    assert_eq!(tr.compared_scalar_keys.get("TransformedX"), Some(&4));
    assert_eq!(tr.compared_scalar_keys.get("TransformedY"), Some(&8));
    let div_var = tr.variants.get("TRNSFORM | Y:Y/K").expect("TRNSFORM | Y:Y/K variant");
    assert_eq!((div_var.recomputed_ok, div_var.analyses_compared, div_var.analyses_fully_agreed), (1, 1, 1));
    let lb_var = tr.variants.get("TRNSFORM | X:1/X | Y:1/Y").expect("TRNSFORM | X:1/X | Y:1/Y variant");
    assert_eq!((lb_var.recomputed_ok, lb_var.analyses_compared, lb_var.analyses_fully_agreed), (1, 1, 1));
}

#[test]
fn hardens_ledger_traversal_provenance_zip64_csv_and_strict_gates() {
    let repo = TestDir::git_repo("interop-hardening-w6b");
    repo.write(".gitignore", "/plan/*\n");
    repo.git_add_all();

    // XDC-4: parent traversal escaping canon ancestor must fail even through nonexistent dirs.
    assert!(super::validate_ledger_dir(repo.path(), &repo.join("plan/obs/../../escape")).unwrap_err().contains("traversal"));

    // XDC-4: duplicate path and non-integer bytes column must fail.
    assert!(parse_provenance_tsv("source\tid\tpath\tbytes\tsha256\nz\t1\ta.pzfx\tbad\tabc\n").unwrap_err().contains("invalid integer"));
    assert!(
        parse_provenance_tsv("source\tid\tpath\tbytes\tsha256\nz\t1\ta.pzfx\t10\tabc\nz\t2\ta.pzfx\t10\tabc\n")
            .unwrap_err()
            .contains("duplicate path")
    );

    // XDC-4 & CB-545: read_lazy_entry must reject STORE/decompressed length mismatch before allocation.
    assert!(parse_lazy_zip_cd(b"not a zip archive").is_err());
    let mut zw = TestZipWriter::new();
    zw.add_file("a.txt", b"hello".to_vec()).unwrap();
    let bytes = zw.finish().unwrap();
    let mut meta = parse_lazy_zip_cd(&bytes).unwrap();
    meta.entries[0].uncomp_size = 99;
    let mut budget = 1024;
    assert_eq!(read_lazy_entry(&bytes, &meta.entries[0], 1024, &mut budget).unwrap_err(), "entry_size_mismatch_or_budget_exceeded");

    // XDC-3: quote-aware CSV probe splitting preserves commas inside quotes.
    assert_eq!(split_csv_probe_fields(r#"1,"a,b","c""d",4"#), vec!["1", "a,b", "c\"d", "4"]);

    // R1-2: namespace-prefixed opaque Template skips cleanly.
    let xml = r#"<p:Root><p:Template>QUI=</p:Template></p:Root>"#;
    let obs = observe_pzfx_bytes(xml.as_bytes(), "id", "unix:0", "s", "r", "CC0-1.0").unwrap();
    assert_eq!(obs.parse_error_class, None);
    assert_eq!(obs.template_elements, 1);

    // XDC-1 & R1-5: graph preflight error/panic and silent non-docs-site strict bypass must fail.
    let mut bad_preflight = super::CorpusRunSummary {
        provenance_present: true,
        pipeline: super::EnginePipelineSummary { enabled: true, archive_graphs_preflight_err: 1, ..Default::default() },
        ..Default::default()
    };
    assert!(enforce_strict_gates(&bad_preflight).unwrap_err().contains("preflight"));
    bad_preflight.pipeline.archive_graphs_preflight_err = 0;
    bad_preflight.pipeline.enabled = false;
    assert!(enforce_strict_gates(&bad_preflight).unwrap_err().contains("engine pipeline is disabled"));
}

#[test]
fn hardens_xml_error_subclasses_csv_shape_checks_and_verified_design_gates() {
    use curvebook_format::{FormatError, VERIFIED_ANALYSIS_DESIGNS};

    // I-7 / T1G-4: XML tag names like `</XMax>`, `<Maximum>`, `<LimitLow>`, or `<ExceedanceRate>`
    // inside malformed quick-xml syntax messages must classify as syntax errors, not limit_exceeded.
    let mismatch = FormatError::XmlParse { offset: 10, reason: String::from("mismatched closing tag </XMax>") };
    assert_eq!(format_error_subclass(&mismatch), "XmlParse:mismatched_tag");
    for reason in [
        "malformed XML: ill-formed document: expected </Maximum>, but </LimitLow> was found",
        "malformed XML: close tag </ExceedanceRate> does not match any open tag",
        "malformed XML: start tag not closed: </LimitLow> not found before end of input",
    ] {
        let err = FormatError::XmlParse { offset: 12, reason: reason.to_owned() };
        assert_eq!(format_error_subclass(&err), "XmlParse:xml_malformed", "{reason}");
        assert!(!is_documented_safety_cap_error(&err), "{reason}");
    }
    for cap_reason in ["XML byte length 200 exceeds limit 100", "XML node count exceeds node limit 1000"] {
        let cap = FormatError::XmlParse { offset: 100, reason: cap_reason.to_owned() };
        assert_eq!(format_error_subclass(&cap), "XmlParse:limit_exceeded", "{cap_reason}");
        assert!(is_documented_safety_cap_error(&cap), "{cap_reason}");
    }

    // R1-1: check_verified_design_gates must reject failed recomputes or uncompared cached analyses.
    let vd = &VERIFIED_ANALYSIS_DESIGNS[0];
    let mut diag = super::AnalysisClassDiagnosticSummary::default();
    let mut v = super::DesignVariantDiagnostic {
        design_key: Some(vd.design_key()),
        recomputed_ok: 20,
        recomputed_failed: 1,
        analyses_compared: 20,
        analyses_fully_agreed: 20,
        pairwise_compared: 10,
        pairwise_agreed: 10,
        source_records_compared: BTreeSet::from([String::from("r1"), String::from("r2")]),
        ..Default::default()
    };
    diag.variants.insert(vd.design_key().canonical_label(), v.clone());
    let mut map = BTreeMap::from([(vd.foreign_class.to_owned(), diag)]);
    let mut failures = Vec::new();
    check_verified_design_gates(&map, std::slice::from_ref(vd), &mut failures);
    assert!(failures.iter().any(|f| f.contains("failed recomputation")), "{failures:?}");

    v.recomputed_failed = 0;
    v.cached_uncompared = 2;
    map.get_mut(vd.foreign_class).unwrap().variants.insert(vd.design_key().canonical_label(), v);
    failures.clear();
    check_verified_design_gates(&map, std::slice::from_ref(vd), &mut failures);
    assert!(failures.iter().any(|f| f.contains("compared 0 scalar keys")), "{failures:?}");

    // PR110-04: Windows-1252 ellipsis (0x85) must decode to U+2026 in both default and docs-site builds.
    let decoded = decode_cp1252_for_observation(&[0x85]);
    assert_eq!(decoded, "\u{2026}");
    assert!(!decoded.trim().is_empty(), "0x85 must not decode to U+0085 NEXT LINE whitespace");
}

#[test]
fn archive_observation_handles_uppercase_exts_entry_order_boms_case_keys_and_doctype_subsets() {
    use curvebook_format::VERIFIED_ANALYSIS_DESIGNS;

    // uppercase extension template normalization, preferredResultSheet
    // appearing after its target result JSON in ZIP order, and UTF-8 BOMs on JSON/CSV entries.
    let mut zw = TestZipWriter::new();
    let doc = r#"{"formatVersion":"1","minFormatVersion":"1","sheets":{"data":["11111111-1111-1111-1111-111111111111"],"analyses":["22222222-2222-2222-2222-222222222222"]},"sheetAttributesMap":{"11111111-1111-1111-1111-111111111111":{"title":"Data 1"}}}"#;
    zw.add_file("document.json", doc.as_bytes().to_vec()).unwrap();
    // Uppercase extensions for UID and numeric filenames.
    zw.add_file("images/A1B2C3D4.PNG", b"\x89PNG".to_vec()).unwrap();
    zw.add_file("data/12345.CSV", b"1,2\n".to_vec()).unwrap();
    // Preferred result JSON placed BEFORE the analysis sheet.json referencing it with UTF-8 BOM.
    let pref_uid = "33333333-3333-3333-3333-333333333333";
    let mut pref_bytes = vec![0xEF, 0xBB, 0xBF];
    pref_bytes.extend_from_slice(br#"{"uid":"33333333-3333-3333-3333-333333333333","results":{"p":0.04}}"#);
    zw.add_file(&format!("data/results/{pref_uid}/results.json"), pref_bytes).unwrap();
    // Analysis sheet.json with lowercase analysisClass and UTF-8 BOM.
    let canonical_class = VERIFIED_ANALYSIS_DESIGNS[0].foreign_class;
    let lowered_class = canonical_class.to_ascii_lowercase();
    assert_ne!(lowered_class, canonical_class, "test requires mixed-case foreign_class");
    let mut analysis_bytes = vec![0xEF, 0xBB, 0xBF];
    analysis_bytes.extend_from_slice(
        format!(r#"{{"uid":"22222222-2222-2222-2222-222222222222","analysisClass":"{lowered_class}","preferredResultSheet":"{pref_uid}"}}"#)
            .as_bytes(),
    );
    zw.add_file("data/analyses/22222222-2222-2222-2222-222222222222/sheet.json", analysis_bytes).unwrap();
    // Data sheet.json and CSV with UTF-8 BOM.
    let mut sheet_bytes = vec![0xEF, 0xBB, 0xBF];
    sheet_bytes.extend_from_slice(
        br#"{"uid":"11111111-1111-1111-1111-111111111111","table":{"uid":"44444444-4444-4444-4444-444444444444","dataFormat":"y_single","dataSets":["55555555-5555-5555-5555-555555555555"]}}"#,
    );
    zw.add_file("data/sheets/11111111-1111-1111-1111-111111111111/sheet.json", sheet_bytes).unwrap();
    let mut ds_bytes = vec![0xEF, 0xBB, 0xBF];
    ds_bytes.extend_from_slice(br#"{"uid":"55555555-5555-5555-5555-555555555555","title":"A"}"#);
    zw.add_file("data/sets/55555555-5555-5555-5555-555555555555.json", ds_bytes).unwrap();
    let mut csv_bytes = vec![0xEF, 0xBB, 0xBF];
    csv_bytes.extend_from_slice(b"10\n20\n");
    zw.add_file("data/tables/44444444-4444-4444-4444-444444444444/data.csv", csv_bytes).unwrap();
    let archive_bytes = zw.finish().unwrap();

    let (obs, cache) = super::observe::observe_archive_bytes_with_cache(&archive_bytes, "id", "unix:0", "s", "r", "CC0-1.0");
    let cache = cache.expect("expected observed archive cache");
    assert!(obs.path_templates.contains_key("images/<uid>.png"), "failed: {:?}", obs.path_templates);
    assert!(obs.path_templates.contains_key("data/<num>.csv"), "failed: {:?}", obs.path_templates);
    assert!(obs.role_json_keys.contains_key("preferred_result_json"), "failed: {:?}", obs.role_json_keys);
    assert_eq!(
        cache.csv_entries.get("data/tables/44444444-4444-4444-4444-444444444444/data.csv").map(String::as_str),
        Some("10\n20\n"),
        "failed to strip CSV BOM"
    );

    // diagnostics must key under canonical `foreign_class`, not the raw lowercase variant.
    let mut pipeline = super::EnginePipelineSummary { enabled: true, ..Default::default() };
    let mut durations = Vec::new();
    let mut reexported = Vec::new();
    super::conformance::run_engine_pipeline_for_file(
        super::conformance::PipelineFileInput {
            fmt: super::InteropFormat::ZipArchive,
            bytes: &archive_bytes,
            observed_cache: Some(&cache),
            record_id: "rec-interop",
            known_corrupt: false,
        },
        &mut super::conformance::PipelineRunOutputs {
            pipeline: &mut pipeline,
            durations_ms: &mut durations,
            reexported_pzfx_candidates: &mut reexported,
        },
    );
    assert!(
        pipeline.archive_analysis_diagnostics.contains_key(canonical_class),
        "failed: keys = {:?}",
        pipeline.archive_analysis_diagnostics.keys().collect::<Vec<_>>()
    );
    assert!(!pipeline.archive_analysis_diagnostics.contains_key(&lowered_class));

    // DOCTYPE with internal subset containing inner `<!ENTITY...>` must not leak `]>`.
    let doctype_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
        <!DOCTYPE PrismFile [<!ENTITY e \"v\"> <!-- ]> comment -->]>\
        <PrismFile PrismXMLVersion=\"6.00\"><Table ID=\"T0\" TableType=\"Column\"><Title>Ok</Title></Table></PrismFile>";
    let pzfx_obs = observe_pzfx_bytes(doctype_xml.as_bytes(), "id", "unix:0", "s", "r", "CC0-1.0").unwrap();
    assert!(pzfx_obs.has_doctype);
    assert_eq!(pzfx_obs.parse_error_class, None);
    assert_eq!(pzfx_obs.root_shape, "bare_root");
}

#[test]
fn observes_uppercase_pzfx_rich_text_tags_and_classifies_all_doc_safety_caps() {
    use curvebook_doc::DocError;
    use curvebook_format::FormatError;

    let xml = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<PrismFile PrismXMLVersion=\"6.00\">",
        "<Table ID=\"T0\" TableType=\"Column\">",
        "<Title>H<SUP>2</SUP>O<SUB>2</SUB></Title>",
        "<Note><FONT Face=\"Symbol\">a</FONT><BR/>done</Note>",
        "</Table></PrismFile>",
    );
    let obs = observe_pzfx_bytes(xml.as_bytes(), "id", "unix:0", "s", "r", "CC0-1.0").unwrap();
    assert_eq!(obs.rich_text_tags.get("SUP").copied(), Some(1));
    assert_eq!(obs.rich_text_tags.get("SUB").copied(), Some(1));
    assert_eq!(obs.rich_text_tags.get("FONT").copied(), Some(1));
    assert_eq!(obs.rich_text_tags.get("BR").copied(), Some(1));
    assert!(obs.has_symbol_font);

    assert!(is_documented_safety_cap_error(&FormatError::Doc(DocError::ImageAssetsTooLarge { total_bytes: 100, max_bytes: 50 })));
    assert!(is_documented_safety_cap_error(&FormatError::Doc(DocError::ProjectCellTextTooLarge { total_bytes: 100, max_bytes: 50 })));
    assert!(!is_documented_safety_cap_error(&FormatError::Doc(DocError::EmptyIdentifier)));
    assert!(!is_documented_safety_cap_error(&FormatError::Doc(DocError::TitleTooLong { byte_len: 300, max: 256 })));
}
