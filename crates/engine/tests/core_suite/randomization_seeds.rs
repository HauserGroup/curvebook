use crate::prelude::*;

#[test]
fn unpredictable_default_seeds_record_and_reproduce_for_randomize_and_sample() {
    const MAX_JS_SAFE_SEED: u64 = (1u64 << 53) - 1;

    // 1. table.randomizeGroups without seed draws distinct non-zero JS-safe seeds and reproduces from recorded seed.
    let mut s1 = Session::new();
    let base_rand = json!({
        "sheet_id": "rand-a",
        "groups": ["Vehicle", "LowDose", "HighDose"],
        "subject_count": 18,
        "scheme": "permuted_block",
        "block_sizes": [6],
    });
    let out_a = ok_cmd(&mut s1, "table.randomizeGroups", base_rand.clone());
    let seed_a = out_a.payload["seed"].as_u64().expect("randomizeGroups payload must include numeric seed");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&seed_a), "seed_a={seed_a} out of JS-safe 1..=2^53-1 range");
    assert_eq!(out_a.payload["arrive_constants"]["randomization.seed"], json!(seed_a.to_string()));

    let mut s2 = Session::new();
    let out_b = ok_cmd(&mut s2, "table.randomizeGroups", base_rand);
    let seed_b = out_b.payload["seed"].as_u64().expect("second randomizeGroups payload must include numeric seed");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&seed_b), "seed_b={seed_b} out of JS-safe 1..=2^53-1 range");
    assert_ne!(seed_a, seed_b, "two unseeded table.randomizeGroups runs must record different seeds");

    let mut s_repro = Session::new();
    ok_cmd(
        &mut s_repro,
        "table.randomizeGroups",
        json!({
            "sheet_id": "rand-a",
            "groups": ["Vehicle", "LowDose", "HighDose"],
            "subject_count": 18,
            "scheme": "permuted_block",
            "block_sizes": [6],
            "seed": seed_a,
        }),
    );
    assert_eq!(
        ds(&s1, "rand-a").archetype,
        ds(&s_repro, "rand-a").archetype,
        "rerunning table.randomizeGroups with recorded seed must produce identical schedule"
    );

    // 2. table.randomSampleRows without seed draws distinct non-zero JS-safe seeds and reproduces from recorded seed.
    let make_src_session = || {
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "src", "kind": "multiple_variables", "rows": 24, "cols": 2 }));
        for r in 0..24 {
            set_cell(&mut s, "src", r, 0, json!((r + 1) as f64));
            set_cell(&mut s, "src", r, 1, json!(if r % 2 == 0 { "A" } else { "B" }));
        }
        s
    };
    let mut rs1 = make_src_session();
    let rs_out_a = ok_cmd(&mut rs1, "table.randomSampleRows", json!({ "sheet_id": "samp-a", "source_sheet_id": "src", "sample_size": 8 }));
    let rs_seed_a = rs_out_a.payload["seed"].as_u64().expect("randomSampleRows payload must include numeric seed");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&rs_seed_a));
    let rs_info_a = rs_out_a.payload["info_sheet_id"].as_str().expect("sample info sheet");
    assert_eq!(info_const(&rs1, rs_info_a, "sample.seed"), Some(&ConstantValue::Text(rs_seed_a.to_string())));

    let mut rs2 = make_src_session();
    let rs_out_b = ok_cmd(&mut rs2, "table.randomSampleRows", json!({ "sheet_id": "samp-a", "source_sheet_id": "src", "sample_size": 8 }));
    let rs_seed_b = rs_out_b.payload["seed"].as_u64().expect("second randomSampleRows payload must include numeric seed");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&rs_seed_b));
    assert_ne!(rs_seed_a, rs_seed_b, "two unseeded table.randomSampleRows runs must record different seeds");

    let mut rs_repro = make_src_session();
    ok_cmd(&mut rs_repro, "table.randomSampleRows", json!({ "sheet_id": "samp-a", "source_sheet_id": "src", "sample_size": 8, "seed": rs_seed_a }));
    assert_eq!(
        ds(&rs1, "samp-a").archetype,
        ds(&rs_repro, "samp-a").archetype,
        "rerunning table.randomSampleRows with recorded seed must produce identical sample"
    );

    // 3. transform.run (random_sample shorthand) without seed draws distinct non-zero JS-safe seeds and reproduces from recorded seed.
    let mut tr1 = make_src_session();
    let tr_out_a =
        ok_cmd(&mut tr1, "transform.run", json!({ "sheet_id": "res-a", "source_sheet_id": "src", "kind": "random_sample", "sample_size": 8 }));
    let tr_seed_a = tr_out_a.payload["seed"].as_u64().expect("transform.run random_sample payload must include numeric seed");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&tr_seed_a));
    match &tr1.document().result_sheet(&SheetId::new("res-a")).expect("res-a").analysis.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, .. }) => assert_eq!(*seed, tr_seed_a),
        other => panic!("expected RandomSample spec, got {other:?}"),
    }

    let mut tr2 = make_src_session();
    let tr_out_b =
        ok_cmd(&mut tr2, "transform.run", json!({ "sheet_id": "res-a", "source_sheet_id": "src", "kind": "random_sample", "sample_size": 8 }));
    let tr_seed_b = tr_out_b.payload["seed"].as_u64().expect("second transform.run random_sample payload must include numeric seed");
    assert!((1..=MAX_JS_SAFE_SEED).contains(&tr_seed_b));
    assert_ne!(tr_seed_a, tr_seed_b, "two unseeded transform.run random_sample runs must record different seeds");

    let mut tr_repro = make_src_session();
    ok_cmd(
        &mut tr_repro,
        "transform.run",
        json!({ "sheet_id": "res-a", "source_sheet_id": "src", "kind": "random_sample", "sample_size": 8, "seed": tr_seed_a }),
    );
    assert_eq!(
        tr1.document().result_sheet(&SheetId::new("res-a")).unwrap().analyzable_data.as_ref().map(|d| &d.archetype),
        tr_repro.document().result_sheet(&SheetId::new("res-a")).unwrap().analyzable_data.as_ref().map(|d| &d.archetype),
        "rerunning transform.run random_sample with recorded seed must produce identical sample"
    );

    // 4. Simulation commands retain fixed default seeds.
    let mut sim_s = Session::new();
    let sim_out = ok_cmd(
        &mut sim_s,
        "table.simulateDistributions",
        json!({ "n_rows": 5, "columns": [{ "name": "G", "distribution": "gaussian", "mean": 0.0, "sd": 1.0 }] }),
    );
    assert_eq!(sim_out.payload["seed"], json!(1), "table.simulateDistributions must keep fixed default seed 1");
}
