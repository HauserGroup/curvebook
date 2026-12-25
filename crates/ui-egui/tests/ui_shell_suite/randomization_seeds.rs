use crate::common::{
    TestRes, assert_modal_parity, assert_widget_enabled, make_doc_driver, open_edit_params_driver, push_and_commit_intent, run_sheet_cmd,
    seed_column_doc, set_textbox,
};
use crate::prelude::*;
use curvebook_doc::{AnalysisKind, ColumnDesignHint, ConstantValue, TransformAnalysisSpec};
use curvebook_platform::MAX_JS_SAFE_SEED;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::UiIntent;
use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;

#[test]
fn randomize_groups_and_random_sample_dialogs_draw_fresh_seeds_and_validate_textbox() -> TestRes {
    let (doc, col_id) = seed_column_doc(
        "Randomization Dialogs",
        "col-rand",
        "Cohort",
        ColumnDesignHint::UnpairedReplicates,
        &[("GroupA", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), ("GroupB", &[7.0, 8.0, 9.0, 10.0, 11.0, 12.0])],
    )?;
    let mut driver = make_doc_driver(doc, 1280.0, 800.0);

    // 1. Opening Randomize Groups twice via UI command draws distinct non-zero JS-safe seeds.
    let r1 = curvebook_ui_egui::dispatch_ui_command(&mut driver.state_mut().app, "ui.table.randomizeGroups", &json!({}))?
        .ok_or("ui.table.randomizeGroups not handled")?;
    let seed1 = r1["seed"].as_u64().ok_or("missing seed on first open")?;
    assert!((1..=MAX_JS_SAFE_SEED).contains(&seed1));
    driver.run_settled();
    assert_modal_parity(&driver, "RandomizeGroups modal")?;
    let seed_entry = driver.frame_meta().find_by_widget_id("rand_groups.seed").ok_or("missing rand_groups.seed textbox")?;
    assert_eq!(seed_entry.role, "textbox", "rand_groups.seed must be an editable textbox");
    assert_eq!(seed_entry.value, Some(json!(seed1.to_string())));
    let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree for RandomizeGroups")?;
    let (_, ak_node) = ak_tree.nodes.iter().find(|(id, _)| *id == seed_entry.accesskit_id).ok_or("missing AccessKit node for rand_groups.seed")?;
    assert!(
        ak_node.label().is_some_and(|l| !l.trim().is_empty()) || !ak_node.labelled_by().is_empty(),
        "rand_groups.seed textbox must carry an AccessKit label or labelled_by reference"
    );

    // Validation rejects 0 and > 2^53-1 and disables OK; typing a valid explicit seed commits that seed.
    set_textbox(&mut driver, "rand_groups.seed", "0")?;
    assert_widget_enabled(&driver, "modal.ok", false)?;
    assert!(driver.frame_meta().find_by_widget_id("rand_groups.seed.error").is_some(), "invalid seed 0 must render inline alert");

    set_textbox(&mut driver, "rand_groups.seed", &(MAX_JS_SAFE_SEED + 1).to_string())?;
    assert_widget_enabled(&driver, "modal.ok", false)?;

    driver.click_widget_id("modal.cancel")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);

    let r2 = curvebook_ui_egui::dispatch_ui_command(&mut driver.state_mut().app, "ui.table.randomizeGroups", &json!({}))?
        .ok_or("second ui.table.randomizeGroups not handled")?;
    let seed2 = r2["seed"].as_u64().ok_or("missing seed on second open")?;
    assert!((1..=MAX_JS_SAFE_SEED).contains(&seed2));
    assert_ne!(seed1, seed2, "reopening Randomize Groups must draw a fresh seed");
    driver.run_settled();
    assert_widget_enabled(&driver, "modal.ok", true)?;

    set_textbox(&mut driver, "rand_groups.seed", "424242")?;
    assert_widget_enabled(&driver, "modal.ok", true)?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let rand_ds = driver.state().app.document().data_sheets.last().ok_or("missing randomized sheet")?;
    let rand_info_id = rand_ds.info_sheet_id.as_ref().ok_or("missing randomization info sheet")?;
    let rand_info = driver.state().app.document().info_sheet(rand_info_id).ok_or("missing info sheet")?;
    assert!(
        rand_info.constants.iter().any(|c| c.name == "randomization.seed" && c.value == ConstantValue::Text(String::from("424242"))),
        "committed Randomize Groups must record typed seed 424242"
    );

    // 2. Opening Random Sample Rows twice draws distinct seeds, validates textbox, and commits typed seed.
    let s1 =
        curvebook_ui_egui::dispatch_ui_command(&mut driver.state_mut().app, "ui.table.randomSampleRows", &json!({ "sheet_id": col_id.as_str() }))?
            .ok_or("ui.table.randomSampleRows not handled")?;
    let s_seed1 = s1["seed"].as_u64().ok_or("missing sample seed on first open")?;
    assert!((1..=MAX_JS_SAFE_SEED).contains(&s_seed1));
    driver.run_settled();
    assert_modal_parity(&driver, "RandomSampleRows modal")?;
    let rs_entry = driver.frame_meta().find_by_widget_id("rand_sample.seed").ok_or("missing rand_sample.seed textbox")?;
    assert_eq!(rs_entry.role, "textbox");
    set_textbox(&mut driver, "rand_sample.seed", "0")?;
    assert_widget_enabled(&driver, "modal.ok", false)?;
    driver.click_widget_id("modal.cancel")?;

    let s2 =
        curvebook_ui_egui::dispatch_ui_command(&mut driver.state_mut().app, "ui.table.randomSampleRows", &json!({ "sheet_id": col_id.as_str() }))?
            .ok_or("second ui.table.randomSampleRows not handled")?;
    let s_seed2 = s2["seed"].as_u64().ok_or("missing sample seed on second open")?;
    assert!((1..=MAX_JS_SAFE_SEED).contains(&s_seed2));
    assert_ne!(s_seed1, s_seed2, "reopening Random Sample Rows must draw a fresh seed");
    driver.run_settled();
    set_textbox(&mut driver, "rand_sample.seed", "314159")?;
    assert_widget_enabled(&driver, "modal.ok", true)?;
    driver.click_widget_id("modal.ok")?;
    let samp_ds = driver.state().app.document().data_sheets.last().ok_or("missing sampled sheet")?;
    let samp_info_id = samp_ds.info_sheet_id.as_ref().ok_or("missing sample info sheet")?;
    let samp_info = driver.state().app.document().info_sheet(samp_info_id).ok_or("missing sample info sheet")?;
    assert!(
        samp_info.constants.iter().any(|c| c.name == "sample.seed" && c.value == ConstantValue::Text(String::from("314159"))),
        "committed Random Sample Rows must record typed seed 314159"
    );

    // 3. Standalone TransformModalKind::RandomSample draws fresh seeds on each open,
    //    while Edit Analysis Parameters preserves an existing saved seed untouched (SP4.3).
    let _ = push_and_commit_intent(&mut driver, UiIntent::OpenTransformModal { sheet_id: col_id.clone(), kind: TransformModalKind::RandomSample });
    let tm_seed1: u64 = driver.state().views.transform_modals.random_sample.seed_draft.trim().parse().map_err(|e| format!("{e}"))?;
    assert!((1..=MAX_JS_SAFE_SEED).contains(&tm_seed1));
    driver.click_widget_id("modal.cancel")?;

    let _ = push_and_commit_intent(&mut driver, UiIntent::OpenTransformModal { sheet_id: col_id.clone(), kind: TransformModalKind::RandomSample });
    let tm_seed2: u64 = driver.state().views.transform_modals.random_sample.seed_draft.trim().parse().map_err(|e| format!("{e}"))?;
    assert!((1..=MAX_JS_SAFE_SEED).contains(&tm_seed2));
    assert_ne!(tm_seed1, tm_seed2, "reopening Transform RandomSample modal must draw a fresh seed");
    driver.click_widget_id("modal.cancel")?;

    let saved_rs_id = run_sheet_cmd(
        &mut driver.state_mut().app,
        "transform.run",
        json!({ "source_sheet_id": col_id.as_str(), "kind": "random_sample", "sample_size": 4, "seed": 777 }),
    )?;
    open_edit_params_driver(&mut driver, &saved_rs_id)?;
    assert_eq!(driver.state().views.transform_modals.random_sample.seed_draft, "777", "SP4.3: saved RandomSample seed must remain untouched");
    driver.click_widget_id("modal.cancel")?;

    // 4. AnalyzeSheet -> transform.random_sample stages a fresh unpredictable seed on each open.
    let mut analyze_seeds = Vec::new();
    for _ in 0..2 {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&snap, &col_id));
        driver.state_mut().app.canvas_dialogs.analyze.select_catalog_entry("transform.random_sample");
        driver.state_mut().app.canvas_dialogs.analyze.force_create_new_once = true;
        driver.run_settled();
        driver.click_widget_id("modal.ok")?;
        let draft = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("expected staged pending create draft")?;
        match &draft.kind {
            AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, .. }) => {
                assert!((1..=MAX_JS_SAFE_SEED).contains(seed));
                analyze_seeds.push(*seed);
            }
            other => return Err(format!("expected staged RandomSample draft, got {other:?}")),
        }
        driver.click_widget_id("modal.cancel")?;
    }
    assert_ne!(analyze_seeds[0], analyze_seeds[1], "AnalyzeSheet -> RandomSample must draw a fresh seed each time");
    Ok(())
}
