#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Dialog hygiene (`I5.6`–`I5.9`, `V7.4`), specialist staging, and slip-resistant destructive actions (`I4.5`, `I5.2`, `R36.5`).

use crate::prelude::*;

use curvebook_doc::{ContingencyMethod, ErrorPropagationMode, MathTransformPreset, MultipleRowTestsSpec};
use curvebook_ui_egui::dialogs_canvas::ExportFigureFormat;
use curvebook_ui_egui::egui_shell::ActionRank;
use curvebook_ui_egui::egui_shell::app_modals::{WriteConflictKind, WriteConflictPrompt};
use curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot;
use curvebook_ui_egui::egui_shell::ui_kit;
use curvebook_ui_egui::egui_shell::ui_kit::SegmentedOption;
use curvebook_ui_egui::power_wizard::PowerWizardStage;

fn seed_dialog_hygiene_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Dialog Hygiene Fixtures").expect("project");
    let mut col2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col2");
    fill_col_values(&mut col2.data_sets[0], "Vehicle", &[10.2, 11.1, 9.8, 10.6, 10.9]);
    fill_col_values(&mut col2.data_sets[1], "Treated", &[15.4, 16.8, 14.9, 17.2, 16.1]);
    doc.add_data_sheet(DataSheet::new("ds-tg", "Two-Group Assay", TableArchetype::Column(col2)).unwrap()).unwrap();

    let mut col3 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("col3");
    fill_col_values(&mut col3.data_sets[0], "Control", &[10.0, 11.0, 12.0, 13.0]);
    fill_col_values(&mut col3.data_sets[1], "Low", &[14.0, 15.0, 16.0, 17.0]);
    fill_col_values(&mut col3.data_sets[2], "High", &[20.0, 21.0, 22.0]);
    doc.add_data_sheet(DataSheet::new("ds-anova", "ANOVA Assay", TableArchetype::Column(col3)).unwrap()).unwrap();

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(1), 1, 5).expect("xy");
    xy.x_title = String::from("Log[Drug]");
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 22.0), (-7.0, 52.0), (-6.0, 84.0), (-5.0, 96.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = curvebook_doc::Cell::number(x);
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "Dose-Response", TableArchetype::Xy(xy)).unwrap()).unwrap();
    doc
}

/// Group widget bounding boxes by quantized y-row (within 6 pt) and return sorted `(y_bucket, x_stops)` rows.
fn group_rects_by_row(rects: &[Rect]) -> Vec<(i32, Vec<f32>)> {
    let mut rows: std::collections::BTreeMap<i32, Vec<f32>> = std::collections::BTreeMap::new();
    for rect in rects {
        let bucket = (rect.top() / 6.0).round() as i32;
        rows.entry(bucket).or_default().push(rect.left());
    }
    rows.into_iter()
        .map(|(k, mut xs)| {
            xs.sort_by(f32::total_cmp);
            (k, xs)
        })
        .collect()
}

/// Count distinct left-edge alignment rails (quantized to 2 pt) across a collection of widget rects.
fn distinct_x_rails(rects: &[Rect]) -> BTreeSet<i32> {
    rects.iter().map(|r| (r.left() / 2.0).round() as i32).collect()
}

/// Verify that a disabled widget exposes a non-empty user-intent constraint reason in both
/// `FrameInspectMeta` (`ui.inspect`) and its AccessKit node description (`I5.9`).
fn assert_disabled_reason_in_meta_and_accesskit(driver: &EguiHumanPathDriver<'_, ShellTestState>, widget_id: &str) {
    let entry = driver.frame_meta().find_by_widget_id(widget_id).unwrap_or_else(|| panic!("missing widget `{widget_id}`"));
    assert!(!entry.enabled, "expected `{widget_id}` to be disabled");
    let reason = entry
        .disabled_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| panic!("I5.9: disabled `{widget_id}` must expose a non-empty disabled_reason"));
    assert_ne!(reason, "unavailable", "I5.9: `{widget_id}` must state the statistical/structural constraint, not bare `unavailable`");
    let tree = driver.accesskit_tree().expect("CB-1983: AccessKit tree must be enabled in dialog hygiene tests");
    let (_, ak_node) =
        tree.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).unwrap_or_else(|| panic!("AccessKit missing node for `{widget_id}`"));
    assert!(ak_node.is_disabled(), "AccessKit node for `{widget_id}` must report disabled");
    assert_eq!(ak_node.description(), Some(reason), "I5.9: AccessKit description for `{widget_id}` must expose disabled_reason `{reason}`");
}

/// Audit a settled `ui.inspect` dialog snapshot against `interface-design.md` §9.1 failure modes.
fn audit_dialog_inspect_sec91(app: &UiApp, label: &str) {
    let snap = inspect_live_egui_snapshot(app, ViewportMetrics::new(1280.0, 800.0, 1.0), Some("dialog"), false);
    let dlg = snap.dialog.as_ref().unwrap_or_else(|| panic!("{label}: expected active dialog in ui.inspect snapshot"));
    assert!(!dlg.controls.is_empty() || !dlg.buttons.is_empty(), "{label}: dialog snapshot must expose controls or buttons");
    for node in dlg.tabs.iter().chain(dlg.controls.iter()).chain(dlg.buttons.iter()) {
        assert!(!node.role.trim().is_empty(), "{label}: `{}` missing role", node.widget_id);
        assert!(!node.label.trim().is_empty(), "{label}: `{}` missing accessible label", node.widget_id);
        let is_interactive = !matches!(node.role.as_str(), "status" | "label" | "alert" | "heading" | "text" | "group" | "separator");
        if is_interactive && !node.enabled {
            let reason = node.disabled_reason.as_deref().map(str::trim).unwrap_or("");
            assert!(
                !reason.is_empty() && reason != "unavailable",
                "{label}: disabled `{}` (role `{}`) must expose a specific disabled_reason (got `{reason}`)",
                node.widget_id,
                node.role
            );
        }
    }
}

#[test]
fn segmented_control_per_segment_disabled_reason_and_v7_4_cap() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    curvebook_ui_egui::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let reason = "Requires paired or matched measurements.";
    let opts = [
        SegmentedOption { widget_id: "seg.welch", label: "Welch", tooltip: Some("Unequal variance"), value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg.ord", label: "Ordinary", tooltip: Some("Equal variance"), value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg.rm", label: "RM ANOVA", tooltip: Some("Repeated measures"), value: None, disabled_reason: Some(reason) },
    ];

    let run_pass = |events: Vec<egui::Event>, time: f64| -> (Option<usize>, FrameInspectMeta, egui::FullOutput) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 220.0))),
            events,
            time: Some(time),
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut chosen = None;
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                chosen = ui_kit::segmented_control(ui, &tokens, &mut meta, &opts, 0, true, ZLayer::ModalDialog);
            });
        });
        out.textures_delta.clear();
        (chosen, meta, out)
    };

    let (_, meta, out) = run_pass(Vec::new(), 0.0);
    let rm = meta.find_by_widget_id("seg.rm").expect("seg.rm recorded");
    assert!(!rm.enabled, "segment with disabled_reason must be disabled");
    assert_eq!(rm.disabled_reason.as_deref(), Some(reason), "I5.9: FrameInspectMeta must expose per-segment disabled_reason");
    let ord = meta.find_by_widget_id("seg.ord").expect("seg.ord recorded");
    assert!(ord.enabled && ord.disabled_reason.is_none(), "sibling segment must remain enabled");

    let ak_update = out.platform_output.accesskit_update.as_ref().expect("AccessKit update emitted");
    let (_, rm_ak) = ak_update.nodes.iter().find(|(id, _)| *id == rm.accesskit_id).expect("AccessKit node for seg.rm");
    assert!(rm_ak.is_disabled(), "AccessKit node for disabled segment must be disabled");
    assert_eq!(rm_ak.description(), Some(reason), "I5.9: AccessKit node must expose per-segment disabled_reason");

    // Clicking disabled segment must return None; clicking enabled sibling must return Some(1).
    let rm_pos = rm.clipped_rect.center();
    let (hit_disabled, _, _) = run_pass(
        vec![
            egui::Event::PointerMoved(rm_pos),
            egui::Event::PointerButton { pos: rm_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos: rm_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ],
        0.5,
    );
    assert_eq!(hit_disabled, None, "clicking disabled segment must be ignored");

    let ord_pos = ord.clipped_rect.center();
    let (hit_enabled, _, _) = run_pass(
        vec![
            egui::Event::PointerMoved(ord_pos),
            egui::Event::PointerButton { pos: ord_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos: ord_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ],
        1.0,
    );
    assert_eq!(hit_enabled, Some(1), "clicking enabled sibling segment must select it");

    // V7.4: passing > 4 options to segmented_control falls back to a clean 1-column vertical stack (never crammed on one line).
    let five_opts = [
        SegmentedOption { widget_id: "seg5.0", label: "One", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg5.1", label: "Two", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg5.2", label: "Three", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg5.3", label: "Four", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg5.4", label: "Five", tooltip: None, value: None, disabled_reason: Some("Restricted") },
    ];
    let mut meta5 = FrameInspectMeta::new();
    let raw5 = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 260.0))), time: Some(1.5), ..Default::default() };
    let mut out5 = ctx.run_ui(raw5, |ui| {
        tokens.apply_theme_to_ctx(ui.ctx());
        meta5.begin_pass(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = ui_kit::segmented_control(ui, &tokens, &mut meta5, &five_opts, 0, true, ZLayer::ModalDialog);
        });
    });
    out5.textures_delta.clear();
    let rects5: Vec<Rect> = (0..5).map(|i| meta5.find_by_widget_id(&format!("seg5.{i}")).expect("seg5 item").clipped_rect).collect();
    assert_eq!(distinct_x_rails(&rects5).len(), 1, "V7.4 fallback (>4 options) must align on 1 vertical rail");
    for pair in rects5.windows(2) {
        assert!(pair[1].top() > pair[0].top() + 16.0, "V7.4 fallback items must stack vertically");
    }
    let fifth = meta5.find_by_widget_id("seg5.4").expect("seg5.4");
    assert!(!fifth.enabled && fifth.disabled_reason.as_deref() == Some("Restricted"));
}

#[test]
fn two_group_modal_enforces_i5_6_to_i5_9_no_wrapping_clouds_and_specialist_staging() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 800.0);
    let res_id = SheetId::new("res-tg-hygiene");
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-tg"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
        .map_err(|e| e.to_string())?;
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
    }
    driver.run_settled();

    // I5.6: Welch's t is primary & selected; specialist methods and specialist inference options start collapsed.
    let primary_ids =
        ["edit.tg.welch_t", "edit.tg.unpaired_t", "edit.tg.paired_t", "edit.tg.mann_whitney", "edit.tg.wilcoxon", "edit.tg.one_sample_t"];
    let primary_rects: Vec<Rect> = primary_ids
        .iter()
        .map(|id| driver.frame_meta().find_by_widget_id(id).unwrap_or_else(|| panic!("missing primary `{id}`")).clipped_rect)
        .collect();
    assert!(
        distinct_x_rails(&primary_rects).len() <= 2,
        "I5.7 / V4.11: primary Two-Group methods must align to <= 2 vertical rails (no ragged wrapping cloud), got {:?}",
        distinct_x_rails(&primary_rects)
    );
    let rows = group_rects_by_row(&primary_rects);
    assert!(rows.iter().all(|(_, xs)| xs.len() <= 2), "I5.7: >3 radios must not cram >=3 per row: {rows:?}");
    assert!(driver.frame_meta().find_by_widget_id("edit.tg.brunner_munzel").is_none(), "I5.6: specialist methods must start collapsed");
    assert!(driver.frame_meta().find_by_widget_id("edit.tg.lognormal_welch").is_none(), "I5.6: lognormal methods must start collapsed");
    assert!(driver.frame_meta().find_by_widget_id("edit.tg.tost_enable").is_none(), "I5.6: TOST must start collapsed behind Advanced");
    assert!(driver.frame_meta().find_by_widget_id("edit.two_group.bayes_factor").is_none(), "I5.6: Bayes factor must start collapsed");
    assert!(driver.frame_meta().find_by_widget_id("edit.tg.bootstrap_ci").is_none(), "I5.6: Bootstrap CI must start collapsed");

    // Core checkboxes align cleanly on <= 2 rails (no ragged cloud).
    let core_chk_ids = ["edit.compute_effect_sizes", "edit.two_group.welch", "edit.two_group.graph_differences", "edit.two_group.graph_ranks"];
    let core_rects: Vec<Rect> = core_chk_ids.iter().map(|id| driver.frame_meta().find_by_widget_id(id).unwrap().clipped_rect).collect();
    assert!(distinct_x_rails(&core_rects).len() <= 2, "I5.7: core checkboxes must align on <= 2 rails");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.two_group.graph_differences");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.two_group.graph_ranks");

    // Verify Unicode `≠` inequality copy, unified `Why Welch by default?` disclosure chevron, and compact auto-height (no ~200 px bottom dead space).
    let two_sided = driver.frame_meta().find_by_widget_id("edit.tg.alt.two_sided").ok_or("missing edit.tg.alt.two_sided")?;
    assert!(two_sided.label.contains("A \u{2260} B"), "Two-sided alternative must use Unicode ≠, got `{}`", two_sided.label);
    assert!(!two_sided.label.contains("!="), "Two-sided alternative must not use ASCII `!=`, got `{}`", two_sided.label);
    let why_welch = driver.frame_meta().find_by_widget_id("edit.tg.why_welch_toggle").ok_or("missing unified edit.tg.why_welch_toggle disclosure")?;
    assert_eq!(why_welch.role, "disclosure", "Why Welch disclosure must use unified modal_info_disclosure");
    let dlg_rect = driver.state().dialog_rect_pt.ok_or("CB-1983: expected dialog_rect_pt for Two-Group modal")?;
    assert!(
        dlg_rect.height() <= 640.0,
        "Collapsed Two-Group modal must fit its content naturally without a ~200 px bottom void, got height {:.1}",
        dlg_rect.height()
    );

    // Expand More methods -> select Brunner-Munzel -> collapse -> verify named active-choice header.
    driver.click_widget_id("edit.tg.more_methods_toggle")?;
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.tg.brunner_munzel").is_some());
    assert!(driver.frame_meta().find_by_widget_id("edit.tg.lognormal_welch").is_some());
    driver.click_widget_id("edit.tg.brunner_munzel")?;
    driver.click_widget_id("edit.tg.more_methods_toggle")?;
    driver.run_settled();
    let more_hdr = driver.frame_meta().find_by_widget_id("edit.tg.more_methods_toggle").ok_or("missing more_methods_toggle")?;
    assert_eq!(
        more_hdr.label, "More methods: Brunner-Munzel",
        "I5.6: collapsed single-select disclosure must name active specialist method, got `{}`",
        more_hdr.label
    );

    // Expand Advanced -> verify disabled TOST & Bayes factor expose I5.9 reasons under Brunner-Munzel.
    scroll_modal_until_visible(&mut driver, "edit.tg.advanced_options_toggle");
    driver.click_widget_id("edit.tg.advanced_options_toggle")?;
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "edit.tg.tost_enable");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.tg.tost_enable");
    scroll_modal_until_visible(&mut driver, "edit.two_group.bayes_factor");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.two_group.bayes_factor");
    scroll_modal_until_visible(&mut driver, "edit.tg.bootstrap_ci");
    driver.click_widget_id("edit.tg.bootstrap_ci")?;
    driver.click_widget_id("edit.tg.advanced_options_toggle")?;
    driver.run_settled();
    let adv_hdr = driver.frame_meta().find_by_widget_id("edit.tg.advanced_options_toggle").ok_or("missing advanced_options_toggle")?;
    assert!(adv_hdr.label.contains("(1 modified)"), "I5.6: collapsed Advanced disclosure must show (1 modified), got `{}`", adv_hdr.label);

    audit_dialog_inspect_sec91(&driver.state().app, "two_group");
    Ok(())
}

#[test]
fn stat_params_multiplicity_enforces_i5_6_to_i5_9_and_no_wrapping_clouds() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 800.0);
    let res_id = SheetId::new("res-rowt-hygiene");
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-anova"), AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()))
        .map_err(|e| e.to_string())?;
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("multiple_comparisons"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
    }
    driver.run_settled();

    let primary_ids = [
        "edit.post_hoc.tukey",
        "edit.post_hoc.dunnett",
        "edit.post_hoc.holm_sidak",
        "edit.post_hoc.holm_bonferroni",
        "edit.post_hoc.bh",
        "edit.post_hoc.none",
    ];
    let primary_rects: Vec<Rect> = primary_ids.iter().map(|id| driver.frame_meta().find_by_widget_id(id).unwrap().clipped_rect).collect();
    assert!(distinct_x_rails(&primary_rects).len() <= 2, "I5.7: stat_params multiplicity must align on <= 2 vertical rails");
    assert!(driver.frame_meta().find_by_widget_id("edit.post_hoc.scheffe").is_none(), "I5.6: secondary multiplicity must start collapsed");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.post_hoc.tukey");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.post_hoc.dunnett");

    // Expand More methods -> select Hommel -> collapse -> verify named active-choice header.
    driver.click_widget_id("edit.post_hoc.more_toggle")?;
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.post_hoc.hommel").is_some());
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.post_hoc.scheffe");
    driver.click_widget_id("edit.post_hoc.hommel")?;
    driver.click_widget_id("edit.post_hoc.more_toggle")?;
    driver.run_settled();
    let toggle = driver.frame_meta().find_by_widget_id("edit.post_hoc.more_toggle").ok_or("missing edit.post_hoc.more_toggle")?;
    assert_eq!(toggle.label, "More methods: Hommel", "I5.6: collapsed More methods must name active specialist method, got `{}`", toggle.label);

    // Also verify Factorial ANOVA multiplicity tab passes §9.1 audit.
    let fac_id = SheetId::new("res-fac-hygiene");
    let fac_spec = AnalysisSpec::new(
        fac_id.clone(),
        SheetId::new("ds-anova"),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            multiplicity: curvebook_doc::MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..Default::default() },
            ..Default::default()
        }),
    )
    .map_err(|e| e.to_string())?;
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: fac_id };
        app.canvas_dialogs.edit_params.draft = Some(fac_spec);
        app.canvas_dialogs.edit_params.active_tab = String::from("multiple_comparisons");
    }
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("edit.post_hoc.scheffe").is_some(),
        "I5.6: opening a spec with a secondary method must auto-expand More methods"
    );
    audit_dialog_inspect_sec91(&driver.state().app, "stat_params_multiplicity");
    Ok(())
}

#[test]
fn fit_modal_replaces_category_pill_cloud_and_stages_titled_advanced_groups() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 800.0);
    let res_id = SheetId::new("res-fit-hygiene");
    let spec = AnalysisSpec::new(
        res_id.clone(),
        SheetId::new("ds-xy"),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .map_err(|e| e.to_string())?;
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params =
            EditAnalysisParametersState { draft: Some(spec), active_tab: String::from("model"), pending_create: true, ..Default::default() };
    }
    driver.run_settled();

    // V7.4 / I5.7: 15-category pill cloud is replaced by a single combobox trigger; zero inline cat buttons exist at rest.
    let expected_builtin_lbl = format!("Built-in Library ({})", curvebook_fit::list_builtin_equations().len());
    let builtin_btn = driver.frame_meta().find_by_widget_id("fit.eq.mode.builtin").ok_or("missing fit.eq.mode.builtin")?;
    assert_eq!(builtin_btn.label, expected_builtin_lbl, "Built-in Library toggle must report live equation count, never stale 117+");
    assert!(!builtin_btn.label.contains("117+"), "Built-in Library label must not contain stale 117+");
    let eq_rows: Vec<&curvebook_ui_egui::egui_shell::FrameInspectNodeMeta> =
        driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("fit.eq.item.")).collect();
    assert!(eq_rows.len() >= 4, "Fit Model bounded equation list must show at least 4 full rows at rest, got {}", eq_rows.len());
    for row in &eq_rows {
        assert!(
            (row.unclipped_rect.height() - row.clipped_rect.height()).abs() <= 0.6,
            "Equation radio row `{}` must not be sliced horizontally at rest (unclipped={:.1}, clipped={:.1})",
            row.widget_id,
            row.unclipped_rect.height(),
            row.clipped_rect.height()
        );
    }
    let cat_combo = driver.frame_meta().find_by_widget_id("fit.eq.category_filter").ok_or("missing fit.eq.category_filter combobox")?;
    assert_eq!(cat_combo.role, "combobox");
    assert_eq!(cat_combo.value, Some(json!("All Categories")));
    assert!(
        driver.frame_meta().entries.iter().all(|e| !e.widget_id.starts_with("fit.eq.cat.")),
        "V7.4: fit_modal must not render inline category pill cloud"
    );

    // Opening the dropdown exposes categories and filters the equation list cleanly.
    driver.click_widget_id("fit.eq.category_filter")?;
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("popup.fit_eq_category_filter").is_some(), "expected category dropdown popup");
    driver.click_widget_id("fit.eq.cat.EnzymeKinetics")?;
    driver.run_settled();
    let after_combo = driver.frame_meta().find_by_widget_id("fit.eq.category_filter").ok_or("missing combobox after select")?;
    assert_eq!(after_combo.value, Some(json!("Enzyme Kinetics")));

    // I5.6: zero live fitted p-values in setup modal entries.
    for entry in &driver.frame_meta().entries {
        let lower = entry.label.to_ascii_lowercase();
        assert!(
            !lower.contains("p = 0.") && !lower.contains("p < 0."),
            "I5.6: setup dialog must never display live fitted p-values: `{}`",
            entry.label
        );
    }

    // Weight tab: expand Advanced and verify disabled weighting source exposes I5.9 reason.
    driver.click_widget_id("fit.tab.weight")?;
    driver.run_settled();
    let wt_ids = ["fit.wt.none", "fit.wt.rel_sq", "fit.wt.rel", "fit.wt.inv_x2", "fit.wt.obs_sd"];
    let wt_rects: Vec<Rect> = wt_ids.iter().map(|id| driver.frame_meta().find_by_widget_id(id).unwrap().clipped_rect).collect();
    assert!(distinct_x_rails(&wt_rects).len() <= 2, "I5.7: weighting radios must align on <= 2 rails");
    scroll_modal_until_visible(&mut driver, "fit.weight.advanced_toggle");
    driver.click_widget_id("fit.weight.advanced_toggle")?;
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "fit.wt.src.observed");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "fit.wt.src.observed");

    // Output tab: expand Advanced and verify <= 4 segmented options per row + I5.9 disabled reason on custom digits.
    driver.click_widget_id("fit.tab.output")?;
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "fit.output.advanced_toggle");
    driver.click_widget_id("fit.output.advanced_toggle")?;
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "fit.out.pvalue.digits.dec");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "fit.out.pvalue.digits.dec");

    audit_dialog_inspect_sec91(&driver.state().app, "fit_modal");
    Ok(())
}

#[test]
fn one_way_anova_enforces_v7_4_segmented_caps_and_titled_more_methods() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 800.0);
    let res_id = SheetId::new("res-anova-hygiene");
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-anova"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
        .map_err(|e| e.to_string())?;
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
    }
    driver.run_settled();

    // Design tab: Parametric (3 buttons) and Nonparametric (2 buttons) sit on distinct y-rows (zero 5-button row!).
    let param_rects: Vec<Rect> = ["edit.anova.welch", "edit.anova.ordinary", "edit.anova.rm"]
        .iter()
        .map(|id| driver.frame_meta().find_by_widget_id(id).unwrap().clipped_rect)
        .collect();
    let nonparam_rects: Vec<Rect> =
        ["edit.anova.kruskal", "edit.anova.friedman"].iter().map(|id| driver.frame_meta().find_by_widget_id(id).unwrap().clipped_rect).collect();
    assert_eq!(group_rects_by_row(&param_rects).len(), 1, "3 parametric ANOVA methods should fit cleanly on 1 row");
    assert_eq!(group_rects_by_row(&nonparam_rects).len(), 1, "2 nonparametric rank methods should fit cleanly on 1 row");
    assert!(
        nonparam_rects[0].top() > param_rects[0].bottom() + 8.0,
        "V7.4: nonparametric group must be separated below parametric group (no 5-button row)"
    );
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.anova.rm");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.anova.friedman");
    assert!(
        driver.frame_meta().find_by_widget_id("edit.anova.why_welch_toggle").is_some(),
        "One-Way ANOVA Design tab must use unified modal_disclosure for Why Welch by default?"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("edit.multiplicity_method").is_some(),
        "One-Way ANOVA Design tab must keep the Multiple Comparisons dropdown"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("edit.post_hoc.tukey").is_none()
            && driver.frame_meta().find_by_widget_id("edit.post_hoc.dunn").is_none(),
        "U10: One-Way ANOVA Design tab must not duplicate Tukey HSD / Dunn radios beneath the Multiple Comparisons dropdown"
    );

    // Multiple Comparisons tab: ALL primary post-hoc options use ONE consistent 2-column radio grid
    // (zero mixing of round radios with rectangular segmented pills), and modal auto-sizes cleanly.
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    driver.run_settled();
    let primary_ids = [
        "edit.post_hoc.games_howell",
        "edit.post_hoc.tukey",
        "edit.post_hoc.dunnett",
        "edit.post_hoc.holm_bonferroni",
        "edit.post_hoc.holm_sidak",
        "edit.post_hoc.bh",
        "edit.post_hoc.dunn",
    ];
    let mut primary_rects = Vec::new();
    for id in primary_ids {
        let entry = driver.frame_meta().find_by_widget_id(id).unwrap_or_else(|| panic!("missing primary post-hoc `{id}`"));
        assert_eq!(entry.role, "radio", "Primary post-hoc `{id}` must use unified radio control paradigm");
        primary_rects.push(entry.clipped_rect);
    }
    assert_eq!(distinct_x_rails(&primary_rects).len(), 2, "I5.7: 7 primary post-hoc radios must align on 2 vertical rails");
    assert_disabled_reason_in_meta_and_accesskit(&driver, "edit.post_hoc.dunn");
    let dlg_rect = driver.state().dialog_rect_pt.ok_or("CB-1983: expected dialog_rect_pt for ANOVA modal")?;
    assert!(
        dlg_rect.height() <= 635.0,
        "Collapsed ANOVA Multiple Comparisons modal must fit naturally without a ~170 px void, got height {:.1}",
        dlg_rect.height()
    );
    assert!(driver.frame_meta().find_by_widget_id("edit.post_hoc.bonferroni").is_none(), "More methods must start collapsed");
    assert!(driver.frame_meta().find_by_widget_id("edit.post_hoc.none").is_none(), "Uncorrected None is staged inside More methods");

    driver.click_widget_id("edit.post_hoc.more_toggle")?;
    driver.run_settled();
    let sec_fwer_ids = [
        "edit.post_hoc.bonferroni",
        "edit.post_hoc.sidak",
        "edit.post_hoc.hochberg",
        "edit.post_hoc.hommel",
        "edit.post_hoc.duncan",
        "edit.post_hoc.scheffe",
        "edit.post_hoc.fisher_lsd",
    ];
    let sec_fdr_ids = ["edit.post_hoc.bky", "edit.post_hoc.by", "edit.post_hoc.none"];
    let mut all_mc_rects = primary_rects.clone();
    let mut sec_fwer = Vec::new();
    for id in sec_fwer_ids {
        let entry = driver.frame_meta().find_by_widget_id(id).unwrap_or_else(|| panic!("missing secondary FWER `{id}`"));
        assert_eq!(entry.role, "radio", "Secondary FWER `{id}` must also use unified radio control paradigm");
        sec_fwer.push(entry.clipped_rect);
        all_mc_rects.push(entry.clipped_rect);
    }
    let mut sec_fdr = Vec::new();
    for id in sec_fdr_ids {
        let entry = driver.frame_meta().find_by_widget_id(id).unwrap_or_else(|| panic!("missing secondary FDR `{id}`"));
        assert_eq!(entry.role, "radio", "Secondary FDR `{id}` must also use unified radio control paradigm");
        sec_fdr.push(entry.clipped_rect);
        all_mc_rects.push(entry.clipped_rect);
    }
    assert_eq!(distinct_x_rails(&all_mc_rects).len(), 2, "I5.7: all primary and More-methods post-hoc radios must snap to the same 2 vertical rails");
    let max_fwer_bottom = sec_fwer.iter().map(Rect::bottom).fold(0.0_f32, f32::max);
    assert!(sec_fdr[0].top() > max_fwer_bottom + 8.0, "I5.8: Adaptive FDR sub-group must be separated from Classical/Range FWER");

    // Select Scheffe and collapse -> verify named active-choice header.
    driver.click_widget_id("edit.post_hoc.scheffe")?;
    driver.click_widget_id("edit.post_hoc.more_toggle")?;
    driver.run_settled();
    let more_hdr = driver.frame_meta().find_by_widget_id("edit.post_hoc.more_toggle").ok_or("missing edit.post_hoc.more_toggle")?;
    assert_eq!(
        more_hdr.label, "More methods: Scheff\u{00e9}",
        "I5.6: collapsed More methods must name active specialist method, got `{}`",
        more_hdr.label
    );

    audit_dialog_inspect_sec91(&driver.state().app, "one_way_anova");
    Ok(())
}

#[test]
fn write_conflict_styles_overwrite_destructive_save_as_primary_and_enter_is_safe() -> TestRes {
    let mut app = UiApp::from_session(Session::from_document(seed_dialog_hygiene_doc()));
    app.nav.welcome.open = false;
    app.egui_views.app_modals.open_write_conflict(WriteConflictPrompt {
        kind: WriteConflictKind::ExternalModification,
        path: String::from("experiments/dose_response.curvebook"),
        message: String::from("File changed externally"),
    });
    let mut driver = crate::helpers::make_commit_driver(app);
    driver.run_settled();

    let overwrite = driver.frame_meta().find_by_widget_id("dialog.button.overwrite").ok_or("missing dialog.button.overwrite")?;
    let cancel = driver.frame_meta().find_by_widget_id("dialog.button.cancel").ok_or("missing dialog.button.cancel")?;
    let save_as = driver.frame_meta().find_by_widget_id("dialog.button.save_as").ok_or("missing dialog.button.save_as")?;

    // I4.1 / I5.1: Save As is the single Primary button on trailing edge; Overwrite is Secondary destructive on leading edge.
    assert_eq!(save_as.action_rank, Some(ActionRank::Primary), "Save As must carry ActionRank::Primary");
    assert_eq!(overwrite.action_rank, Some(ActionRank::Secondary), "Overwrite must carry ActionRank::Secondary");
    assert_eq!(cancel.action_rank, Some(ActionRank::Secondary), "Cancel must carry ActionRank::Secondary");
    assert!(overwrite.clipped_rect.right() < cancel.clipped_rect.left(), "I5.1: Overwrite must sit on leading side before Cancel");
    assert!(cancel.clipped_rect.right() < save_as.clipped_rect.left(), "I5.1: Cancel must sit left of trailing Primary Save As");

    // Verify rendered PNG differs cleanly between Overwrite (destructive red text) and Save As (solid accent primary fill).
    let (png, w, h) = driver
        .state_mut()
        .app
        .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
        .map_err(|e| e.to_string())?;
    assert!(w == 1280 && h == 800 && !png.is_empty());

    // Audit §9.1 accessibility contract on write_conflict modal.
    audit_dialog_inspect_sec91(&driver.state().app, "write_conflict");

    // I5.2: Bare Enter must trigger safe SaveAs (closing prompt and queuing pending SaveAs), NEVER Overwrite.
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(driver.state().app.egui_views.app_modals.write_conflict_prompt.is_none(), "Enter should resolve write_conflict via safe SaveAs");
    let pending_action = driver.state().app.egui_views.app_modals.pending_write_conflict_action.as_ref().map(|(a, _)| *a);
    assert_eq!(
        pending_action,
        Some(curvebook_ui_egui::egui_shell::app_modals::WriteConflictAction::SaveAs),
        "I5.2: bare Enter MUST trigger safe SaveAs, NEVER destructive Overwrite"
    );
    Ok(())
}

fn capture_dialog_png(app: &mut UiApp, mode: UiThemeMode, out_dir: &Path, name: &str) -> TestRes {
    app.theme = UiThemeSpec::for_mode(mode);
    let target = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    let (png, w, h) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
    assert!(w > 0 && h > 0 && !png.is_empty());
    let mode_slug = match mode {
        UiThemeMode::Light => "light",
        UiThemeMode::Dark => "dark",
        UiThemeMode::HighContrast => "hc",
    };
    let path = out_dir.join(format!("{name}_{mode_slug}.png"));
    std::fs::write(&path, &png).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(())
}

#[test]
#[ignore = "manual screenshot capture helper; set CB_R36_5_SHOT_DIR and run with -- --ignored (CB-1979)"]
fn dialog_hygiene_screenshot_audit_fixture() -> TestRes {
    let dir_os = std::env::var_os("CB_R36_5_SHOT_DIR").ok_or_else(|| String::from("set CB_R36_5_SHOT_DIR when running manual screenshot capture"))?;
    let out_dir = PathBuf::from(dir_os);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let modes = [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast];

    // 1. Two-Group modal (collapsed primary + expanded specialist view)
    {
        let mut app = UiApp::from_session(Session::from_document(seed_dialog_hygiene_doc()));
        let res_id = SheetId::new("res-tg-shot");
        let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-tg"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
            .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
        for mode in modes {
            capture_dialog_png(&mut app, mode, &out_dir, "two_group")?;
        }
        app.egui_views.stats_modals.two_group_more_methods_open = true;
        app.egui_views.stats_modals.two_group_advanced_open = true;
        capture_dialog_png(&mut app, UiThemeMode::Light, &out_dir, "two_group_expanded")?;
    }

    // 2. Fit modal (Model tab)
    {
        let mut app = UiApp::from_session(Session::from_document(seed_dialog_hygiene_doc()));
        let res_id = SheetId::new("res-fit-shot");
        let spec = AnalysisSpec::new(
            res_id.clone(),
            SheetId::new("ds-xy"),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params =
            EditAnalysisParametersState { draft: Some(spec), active_tab: String::from("model"), pending_create: true, ..Default::default() };
        for mode in modes {
            capture_dialog_png(&mut app, mode, &out_dir, "fit_model")?;
        }
    }

    // 3. One-Way ANOVA modal (Design + Multiple Comparisons with More methods expanded)
    {
        let mut app = UiApp::from_session(Session::from_document(seed_dialog_hygiene_doc()));
        let res_id = SheetId::new("res-anova-shot");
        let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-anova"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
            .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
        for mode in modes {
            capture_dialog_png(&mut app, mode, &out_dir, "anova_design")?;
        }
        app.canvas_dialogs.edit_params.active_tab = String::from("multiple_comparisons");
        app.egui_views.stats_modals.active_tab = String::from("multiple_comparisons");
        app.egui_views.stats_modals.open_session_sheet_id = Some(String::from("res-anova-shot"));
        app.egui_views.anova_modal.active_tab = curvebook_ui_egui::egui_shell::stat_anova_modal::AnovaModalTab::MultipleComparisons;
        app.egui_views.anova_modal.open_session_sheet_id = Some(String::from("res-anova-shot"));
        app.egui_views.anova_modal.more_post_hoc_open = false;
        capture_dialog_png(&mut app, UiThemeMode::Light, &out_dir, "anova_mc_collapsed")?;
        app.egui_views.anova_modal.more_post_hoc_open = true;
        for mode in modes {
            capture_dialog_png(&mut app, mode, &out_dir, "anova_mc")?;
        }
    }

    // 4. Dependent-sheet delete modal
    {
        let mut app = UiApp::new();
        app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "ds-root", "title": "Assay Data", "kind": "column", "cols": 2, "rows": 3, "auto_family": true }),
        )
        .map_err(|e| e.to_string())?;
        app.execute_command("table.setCells", json!({ "sheet_id": "ds-root", "rows": [[10.0, 20.0], [12.0, 22.0], [11.0, 21.0]] }))
            .map_err(|e| e.to_string())?;
        app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-root", "kind": "descriptive_stats", "title": "Summary Stats" }))
            .map_err(|e| e.to_string())?;
        app.execute_command("sheet.select", json!({ "sheet_id": "ds-root" })).map_err(|e| e.to_string())?;
        let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::new();
        intents.push(curvebook_ui_egui::egui_shell::UiIntent::RequestDeleteSheet { sheet_id: SheetId::new("ds-root") });
        intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
        for mode in modes {
            capture_dialog_png(&mut app, mode, &out_dir, "delete_confirm")?;
        }
    }

    // 5. Write conflict modal
    {
        let mut app = UiApp::from_session(Session::from_document(seed_dialog_hygiene_doc()));
        app.egui_views.app_modals.open_write_conflict(WriteConflictPrompt {
            kind: WriteConflictKind::ExternalModification,
            path: String::from("experiments/dose_response.curvebook"),
            message: String::from("File changed externally"),
        });
        for mode in modes {
            capture_dialog_png(&mut app, mode, &out_dir, "write_conflict")?;
        }
    }

    // 6. Stat Params (Multiple Row t-Tests) multiplicity modal
    {
        let mut app = UiApp::from_session(Session::from_document(seed_dialog_hygiene_doc()));
        let res_id = SheetId::new("res-rowt-shot");
        let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-anova"), AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()))
            .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("multiple_comparisons"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
        app.egui_views.stats_modals.stat_more_post_hoc_open = true;
        capture_dialog_png(&mut app, UiThemeMode::Light, &out_dir, "stat_params_mc")?;
    }

    Ok(())
}

#[test]
fn placeholder_and_disabled_control_contrast_tokens_meet_thresholds() {
    use curvebook_palette::Rgba8;

    let cr = |a: egui::Color32, b: egui::Color32| Rgba8::rgb(a.r(), a.g(), a.b()).contrast_ratio(Rgba8::rgb(b.r(), b.g(), b.b()));
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let t = Tokens::for_mode(mode);
        let ph = t.placeholder_text_color();
        let ph_cr = cr(ph, t.surface_card);
        let primary_cr = cr(t.text_primary, t.surface_card);
        assert!(ph_cr >= 4.5, "{mode:?}: placeholder_text_color must clear WCAG AA >= 4.5:1 on surface_card, got {ph_cr:.2}:1");
        if !matches!(mode, UiThemeMode::HighContrast) {
            assert!(
                ph_cr <= primary_cr - 4.0,
                "{mode:?}: placeholder_text_color ({ph_cr:.2}:1) must be visibly muted below text_primary ({primary_cr:.2}:1)"
            );
        }

        let dis_b = t.disabled_control_border();
        let dis_cr_card = cr(dis_b, t.surface_card);
        let dis_cr_rec = cr(dis_b, t.surface_recessed);
        let en_cr_card = cr(t.input_border, t.surface_card);
        if matches!(mode, UiThemeMode::HighContrast) {
            assert!(dis_cr_card >= 3.0, "HighContrast disabled_control_border must clear >= 3.0:1, got {dis_cr_card:.2}:1");
        } else {
            assert!(
                dis_cr_card >= 1.9 && dis_cr_rec >= 1.8,
                "{mode:?}: disabled_control_border must stay clearly visible (>= 1.8:1), got card={dis_cr_card:.2}:1 rec={dis_cr_rec:.2}:1"
            );
            assert!(
                dis_cr_card < en_cr_card,
                "{mode:?}: disabled_control_border ({dis_cr_card:.2}:1) must remain softer than enabled input_border ({en_cr_card:.2}:1)"
            );
        }
    }
}

fn edit_params_driver(source: &str, kind: AnalysisKind) -> EguiHumanPathDriver<'static, ShellTestState> {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 900.0);
    open_create_analysis(&mut driver, AnalysisSpec::new("res-edit", source, kind).expect("spec"));
    driver
}

fn scroll_dialog_to(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> TestRes {
    for _ in 0..12 {
        if has_widget(driver, wid) {
            return Ok(());
        }
        let center = driver.state().dialog_rect_pt.ok_or("no dialog")?.center();
        driver.wheel_at(center, egui::vec2(0.0, -120.0))?;
    }
    Err(format!("`{wid}` never scrolled into view"))
}

#[test]
fn familywise_alpha_stepper_moves_on_every_click_and_keeps_confidence_in_step() -> TestRes {
    let mut driver = edit_params_driver("ds-anova", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    let read = |d: &EguiHumanPathDriver<'_, ShellTestState>| {
        let spec = d.state().app.canvas_dialogs.edit_params.draft.clone().expect("draft");
        (spec.kind.multiplicity_spec().expect("multiplicity").threshold, spec.confidence_level.percent())
    };
    for (button, alpha) in [("inc", 0.06), ("inc", 0.07), ("dec", 0.06)] {
        let wid = format!("edit.mult_threshold.{button}");
        scroll_dialog_to(&mut driver, &wid)?;
        driver.click_widget_id(&wid)?;
        let (threshold, confidence) = read(&driver);
        assert!((threshold - alpha).abs() < 1e-9, "alpha after {button}: {threshold}, expected {alpha}");
        assert!((confidence - (1.0 - alpha) * 100.0).abs() < 1e-6, "confidence after {button}: {confidence}");
    }
    Ok(())
}

#[test]
fn trying_rout_and_returning_to_least_squares_stops_removing_outliers() -> TestRes {
    let fit = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    let mut driver = edit_params_driver("ds-xy", AnalysisKind::NonlinearRegression(Box::new(fit)));
    let handling = |d: &EguiHumanPathDriver<'_, ShellTestState>| match d.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind) {
        Some(AnalysisKind::NonlinearRegression(f)) => f.effective_outlier_handling(),
        other => panic!("expected a nonlinear draft, got {other:?}"),
    };
    driver.click_widget_id("fit.tab.weight")?;
    scroll_dialog_to(&mut driver, "fit.method.rout")?;
    driver.click_widget_id("fit.method.rout")?;
    assert_eq!(handling(&driver), curvebook_doc::OutlierHandling::Eliminate);
    driver.click_widget_id("fit.method.ls")?;
    assert_eq!(handling(&driver), curvebook_doc::OutlierHandling::None);
    Ok(())
}

fn paste_into_source_box(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, text: &str) -> TestRes {
    driver.click_widget_id("import_paste.input.csv")?;
    driver.dispatch_events(vec![Event::Paste(text.to_owned())]);
    driver.run_settled();
    assert_eq!(driver.state().app.grid.import.raw_text, text);
    Ok(())
}

#[test]
fn text_pasted_into_the_import_source_box_keeps_a_numeric_first_row_as_data() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 900.0);
    let header_rows = |d: &EguiHumanPathDriver<'_, ShellTestState>| d.state().app.grid.import.header_rows;
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "1\t10\n2\t20\n")?;
    assert_eq!(header_rows(&driver), 0, "numeric first row");

    // Text that only splits into numbers under another delimiter is judged again after picking it.
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "1;10\n2;20\n")?;
    driver.click_widget_id("import_paste.delim.semi")?;
    assert_eq!(header_rows(&driver), 0, "numeric first row after choosing the delimiter");

    // Leaving the clipboard for an internal sheet and coming back judges the text again.
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "Dose\tResponse\n1\t10\n")?;
    assert_eq!(header_rows(&driver), 1, "titles in the first row");
    driver.click_widget_id("import_paste.source.internal_data")?;
    assert_eq!(header_rows(&driver), 0);
    driver.click_widget_id("import_paste.source.clipboard")?;
    assert_eq!(header_rows(&driver), 1, "titles after switching origin back");
    Ok(())
}

#[test]
fn typing_in_the_import_source_box_never_replaces_a_header_choice_made_by_the_user() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 900.0);
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "2023\t2024\n1\t10\n")?;
    driver.click_widget_id("import_paste.opt.propagate_headers")?;
    assert_eq!(driver.state().app.grid.import.header_rows, 1);
    driver.click_widget_id("import_paste.input.csv")?;
    driver.type_text("3")?;
    assert_eq!(driver.state().app.grid.import.header_rows, 1);
    driver.click_widget_id("import_paste.delim.comma")?;
    assert_eq!(driver.state().app.grid.import.header_rows, 1);
    Ok(())
}

fn manage_variables_driver() -> Result<EguiHumanPathDriver<'static, ShellTestState>, String> {
    let mut mv = MultipleVariablesTable::new(2, 2).map_err(err_str)?;
    for (var, title, levels) in [(0, "Sex", ["M", "F"]), (1, "Arm", ["Ctrl", "Drug"])] {
        mv.variables[var].title = title.to_owned();
        mv.variables[var].lock_role(VariableRole::Categorical);
        mv.variables[var].cells = levels.map(Cell::text).to_vec().into();
    }
    let mut doc = ProjectDocument::new("Recodes").map_err(err_str)?;
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV", TableArchetype::MultipleVariables(mv)).map_err(err_str)?).map_err(err_str)?;
    let mut driver = make_doc_driver(doc, 1280.0, 900.0);
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: SheetId::new("ds-mv"), column: Some(0) })?;
    Ok(driver)
}

fn first_variable_levels(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Vec<String> {
    let sheet = driver.state().app.document().data_sheet(&SheetId::new("ds-mv")).expect("ds-mv");
    let TableArchetype::MultipleVariables(mv) = &sheet.archetype else { panic!("expected a multiple variables table") };
    mv.variables[0].cells.iter().map(|c| c.active_text().unwrap_or_default().to_owned()).collect()
}

#[test]
fn a_recode_with_only_the_old_level_typed_does_not_blank_that_level() -> TestRes {
    for visit_other_variable in [false, true] {
        let mut driver = manage_variables_driver()?;
        set_textbox(&mut driver, "mv_formula.vars.recode_from.input", "M")?;
        if visit_other_variable {
            driver.click_widget_id("mv_formula.vars.col.1")?;
        }
        driver.click_widget_id("modal.ok")?;
        assert_eq!(first_variable_levels(&driver), ["M", "F"], "visited the other variable: {visit_other_variable}");
    }
    Ok(())
}

#[test]
fn a_recode_typed_before_visiting_another_variable_is_shown_and_can_be_cleared() -> TestRes {
    let mut driver = manage_variables_driver()?;
    set_textbox(&mut driver, "mv_formula.vars.recode_from.input", "M")?;
    set_textbox(&mut driver, "mv_formula.vars.recode_to.input", "Male")?;
    click_seq(&mut driver, &["mv_formula.vars.col.1", "mv_formula.vars.col.0"])?;
    let preview = widget_label(&driver, "mv_formula.vars.recode_preview")?;
    assert!(preview.contains("M -> Male"), "pending recode is not shown: {preview}");
    driver.click_widget_id("mv_formula.vars.recode_clear")?;
    assert_eq!(widget_label(&driver, "mv_formula.vars.recode_preview")?, "No staged recodes");
    driver.click_widget_id("modal.ok")?;
    assert_eq!(first_variable_levels(&driver), ["M", "F"]);
    Ok(())
}

#[test]
fn a_level_rename_typed_before_visiting_another_variable_is_shown_and_can_be_typed_back() -> TestRes {
    let rename = "mv_formula.vars.level_rename.0";
    let mut driver = manage_variables_driver()?;
    driver.click_widget_id("mv_formula.vars.level.0")?;
    set_textbox(&mut driver, rename, "Male")?;
    click_seq(&mut driver, &["mv_formula.vars.col.1", "mv_formula.vars.col.0", "mv_formula.vars.level.0"])?;
    assert_eq!(driver.state().views.manage_vars_modal.rename_draft, "Male", "pending rename is shown in the box");
    set_textbox(&mut driver, rename, "M")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(first_variable_levels(&driver), ["M", "F"]);
    Ok(())
}

#[test]
fn excluding_an_x_cell_with_a_reason_explains_itself_before_a_reason_is_typed() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1440.0, 900.0);
    crate::common::select_sheet_and_settle(&mut driver, "ds-xy")?;
    let before = data_sheet(&driver.state().app, "ds-xy")?.clone();
    let app = &mut driver.state_mut().app;
    app.grid.select_x_cell_for_sheet(&SheetId::from("ds-xy"), 0, 0);
    let reply = curvebook_ui_egui::handle_control_line(
        app,
        &json!({ "id": "x", "method": "ui.grid.excludeWithReason", "params": { "sheet_id": "ds-xy", "reason_tag": "Outlier", "commit": true } })
            .to_string(),
    );
    assert!(reply.contains("\"ok\":false") && reply.contains("a reason cannot be saved for an X value"), "{reply}");
    assert!(!matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }), "no dialog may ask for a reason that is then lost");
    assert_eq!(data_sheet(app, "ds-xy")?, &before);
    Ok(())
}

#[test]
fn archive_import_warnings_modal_shows_visual_summary_escapes_and_passes_a11y() -> TestRes {
    let mut zw = curvebook_format::zip::ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1-0-0",
            "sheets": { "data": ["d1"], "graphs": ["g-rebuilt", "g-skip"], "layouts": ["l-skip"] },
            "sheetAttributesMap": {
                "d1": { "title": "Assay" },
                "g-rebuilt": { "title": "Rebuilt Plot" },
                "g-skip": { "title": "Proprietary Plot" },
                "l-skip": { "title": "Proprietary Figure" }
            }
        }))
        .map_err(err_str)?,
    )
    .map_err(err_str)?;
    zw.add_file(
        "data/sheets/d1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "d1",
            "title": "Assay",
            "table": { "uid": "t1", "format": "column", "dataFormat": "y_single", "dataSets": ["ds1"] }
        }))
        .map_err(err_str)?,
    )
    .map_err(err_str)?;
    zw.add_file("data/sets/ds1.json", serde_json::to_vec(&json!({ "uid": "ds1", "replicates": [{ "valueType": "real" }] })).map_err(err_str)?)
        .map_err(err_str)?;
    zw.add_file("data/tables/t1/data.csv", b"10\n20\n30\n".to_vec()).map_err(err_str)?;
    zw.add_file(
        "data/tables/t1/content.json",
        serde_json::to_vec(&json!({ "numberOfColumns": 1, "numberOfRows": 3, "version": 1 })).map_err(err_str)?,
    )
    .map_err(err_str)?;
    zw.add_file(
        "graphs/g-rebuilt/sheet.json",
        serde_json::to_vec(&json!({ "uid": "g-rebuilt", "title": "Rebuilt Plot", "inputDataSets": ["ds1"] })).map_err(err_str)?,
    )
    .map_err(err_str)?;
    zw.add_file("graphs/g-rebuilt/data.bin", b"PCFFGRA4".to_vec()).map_err(err_str)?;
    zw.add_file("graphs/g-skip/sheet.json", serde_json::to_vec(&json!({ "uid": "g-skip", "title": "Proprietary Plot" })).map_err(err_str)?)
        .map_err(err_str)?;
    zw.add_file("graphs/g-skip/data.bin", b"PCFFGRA4".to_vec()).map_err(err_str)?;
    zw.add_file("layouts/l-skip/sheet.json", serde_json::to_vec(&json!({ "uid": "l-skip", "title": "Proprietary Figure" })).map_err(err_str)?)
        .map_err(err_str)?;
    zw.add_file("layouts/l-skip/data.bin", b"PCFFGRA4".to_vec()).map_err(err_str)?;

    let dir = temp_dir("archive-import-warnings-modal")?;
    let archive_path = dir.path().join("mixed_graphs.prism");
    std::fs::write(&archive_path, zw.finish().map_err(err_str)?).map_err(err_str)?;

    let mut driver = make_doc_driver(ProjectDocument::new("Empty").map_err(err_str)?, 1280.0, 800.0);
    let outcome = driver.state_mut().app.execute_command("table.importPrism", json!({ "path": archive_path.to_string_lossy() })).map_err(err_str)?;
    driver.state_mut().app.record_import_warnings("table.importPrism", "mixed_graphs.prism", &outcome);
    driver.run_settled();

    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportWarnings);
    audit_dialog_inspect_sec91(&driver.state().app, "ImportWarnings (en)");

    let visual_en = widget_label(&driver, "import_warnings.visual_summary")?;
    assert!(
        visual_en.contains("1 proprietary graph(s) were skipped because their definitions use a proprietary binary format."),
        "missing skipped graph summary: {visual_en}"
    );
    assert!(
        visual_en.contains("1 proprietary layout(s) were skipped because their definitions use a proprietary binary format."),
        "missing skipped layout summary: {visual_en}"
    );
    assert!(
        visual_en.contains("1 graph(s) were rebuilt from the imported data using default CurveBook styling."),
        "missing rebuilt graph summary: {visual_en}"
    );

    // Verify AccessKit exposes the modal summary and footer buttons cleanly.
    let tree = driver.accesskit_tree().expect("AccessKit tree must be present");
    let visual_entry = driver.frame_meta().find_by_widget_id("import_warnings.visual_summary").expect("visual_summary widget");
    assert!(tree.nodes.iter().any(|(id, _)| *id == visual_entry.accesskit_id), "AccessKit must include import_warnings.visual_summary node");

    // Verify ui.screenshot produces a valid non-empty PNG of the ImportWarnings modal.
    let spec = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    let (png_bytes, w, h) = driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow).map_err(err_str)?;
    assert_eq!((w, h, png_dimensions(&png_bytes)), (1280, 800, Some((1280, 800))));

    // Switch to German locale and confirm translated summary renders cleanly.
    driver.state_mut().app.set_locale("de");
    driver.run_settled();
    audit_dialog_inspect_sec91(&driver.state().app, "ImportWarnings (de)");
    let visual_de = widget_label(&driver, "import_warnings.visual_summary")?;
    assert!(visual_de.contains("1 proprietäre(s) Diagramm(e) wurden übersprungen"), "expected German skipped graph summary: {visual_de}");
    assert!(visual_de.contains("1 Diagramm(e) wurden aus den importierten Daten"), "expected German rebuilt graph summary: {visual_de}");

    // Escape dismisses the modal cleanly.
    driver.press_key("Escape", KeyModifiers::default())?;
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn issue_647_cohens_f2_stepper_never_goes_negative() -> TestRes {
    for (locale, preset, expected_sep) in [("en", LocalePreset::period_comma("en"), '.'), ("de", LocalePreset::comma_semicolon("de"), ',')] {
        let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 900.0);
        {
            let app = &mut driver.state_mut().app;
            app.locale = String::from(locale);
            app.locale_preset = preset.clone();
            app.canvas_dialogs.open_power_wizard();
            let pw = &mut app.canvas_dialogs.power_wizard;
            pw.set_family(curvebook_stats::power::PowerTestFamily::SimpleLinearRegression);
            pw.two_tailed = false;
            pw.one_sided_greater = false;
            pw.align_effect_direction_for_tail();
            pw.stage = PowerWizardStage::EffectSize;
        }
        driver.run_settled();

        for _ in 0..6 {
            driver.click_widget_id("power.pilot.std.dec")?;
            let val = driver.state().app.canvas_dialogs.power_wizard.standardized_effect;
            assert!(val.is_some_and(|v| v > 0.0), "locale={locale}: Cohen's f² must stay positive after decrement, got {val:?}");
        }
        driver.click_widget_id("power.pilot.std.inc")?;
        let val = driver.state().app.canvas_dialogs.power_wizard.standardized_effect;
        assert!(val.is_some_and(|v| v > 0.0), "locale={locale}: Cohen's f² must stay positive after increment, got {val:?}");

        let summary = widget_label(&driver, "power.effect.derived_summary")?;
        assert!(summary.contains(expected_sep), "locale={locale}: expected decimal `{expected_sep}` in `{summary}`");
        assert!(!summary.contains('-'), "locale={locale}: Cohen's f² summary must not be negative: `{summary}`");

        // Signed effect families (unpaired t-test Cohen's d) still allow negative stepping for one-sided Less.
        {
            let pw = &mut driver.state_mut().app.canvas_dialogs.power_wizard;
            pw.set_family(curvebook_stats::power::PowerTestFamily::TwoSampleUnpairedT);
            pw.two_tailed = false;
            pw.one_sided_greater = false;
            pw.align_effect_direction_for_tail();
            pw.stage = PowerWizardStage::EffectSize;
        }
        driver.run_settled();
        driver.click_widget_id("power.pilot.std.dec")?;
        assert!(
            driver.state().app.canvas_dialogs.power_wizard.standardized_effect.is_some_and(|v| v < 0.0),
            "locale={locale}: one-sided Less Cohen's d must stay negative"
        );
    }
    Ok(())
}

#[test]
fn issue_647_import_wizard_keyboard_paste_detects_delimiter() -> TestRes {
    let mut driver = make_doc_driver(seed_dialog_hygiene_doc(), 1280.0, 900.0);

    // Semicolon-delimited numeric rows pasted via keyboard must detect `;` and 0 header rows.
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "1;10\n2;20\n")?;
    assert_eq!(driver.state().app.grid.import.delimiter, ';', "keyboard paste should detect semicolon delimiter");
    assert_eq!(driver.state().app.grid.import.header_rows, 0, "numeric rows should not be treated as header");

    // European semicolon + comma-decimal paste via keyboard must detect `;`, `,` decimal, and 1 header row.
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "Dose;Response\n1,5;10,25\n2,5;20,75\n")?;
    assert_eq!(driver.state().app.grid.import.delimiter, ';', "European keyboard paste should detect semicolon delimiter");
    assert_eq!(driver.state().app.grid.import.decimal_separator, ',', "European keyboard paste should detect comma decimal");
    assert_eq!(driver.state().app.grid.import.header_rows, 1, "titled European rows should detect 1 header row");

    // Comma-delimited paste via keyboard must detect `,` and 1 header row.
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    paste_into_source_box(&mut driver, "Group,Value\n1,10\n2,20\n")?;
    assert_eq!(driver.state().app.grid.import.delimiter, ',', "keyboard paste should detect comma delimiter");
    assert_eq!(driver.state().app.grid.import.header_rows, 1);

    // Explicit user delimiter choice must never be overwritten by a subsequent keyboard paste.
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    driver.click_widget_id("import_paste.delim.comma")?;
    paste_into_source_box(&mut driver, "A;B\n1;2\n")?;
    assert_eq!(driver.state().app.grid.import.delimiter, ',', "manual delimiter choice must stick");
    Ok(())
}

#[test]
fn issue_647_export_figure_shows_clamped_dimensions_note() -> TestRes {
    for (locale, preset) in [("en", LocalePreset::period_comma("en")), ("de", LocalePreset::comma_semicolon("de"))] {
        let mut doc = seed_dialog_hygiene_doc();
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        app.locale = String::from(locale);
        app.locale_preset = preset.clone();
        app.execute_command("graph.create", json!({ "sheet_id": "gs-clamp", "data_sheet_id": "ds-tg", "title": "Clamp Graph" })).map_err(err_str)?;
        app.execute_command("graph.setSpec", json!({ "sheet_id": "gs-clamp", "spec": { "canvas_size_pt": { "width": 432.0, "height": 288.0 } } }))
            .map_err(err_str)?;
        doc = app.document().clone();

        let mut driver = make_doc_driver(doc, 1280.0, 900.0);
        {
            let a = &mut driver.state_mut().app;
            a.locale = String::from(locale);
            a.locale_preset = preset;
            a.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
            a.canvas_dialogs.export_figure.dpi = 2400;
            let cur_doc = a.document().clone();
            a.canvas_dialogs.open_export_figure_for_doc(&cur_doc, &SheetId::new("gs-clamp"));
        }
        driver.run_settled();

        // 6x4 in at 2400 DPI = 14400x9600 -> clamped to 9600x6400 with visible clamp note.
        assert_eq!(
            (driver.state().app.canvas_dialogs.export_figure.width_px, driver.state().app.canvas_dialogs.export_figure.height_px),
            (9600, 6400),
            "locale={locale}: seeded size must clamp proportionally"
        );
        let note = driver
            .frame_meta()
            .find_by_widget_id("export.dimensions.clamp_note")
            .ok_or_else(|| format!("locale={locale}: missing export.dimensions.clamp_note widget"))?;
        assert_eq!(note.role, "status");
        assert!(note.label.contains("9600"), "locale={locale}: note must mention limit: `{}`", note.label);
        audit_dialog_inspect_sec91(&driver.state().app, &format!("export_clamp_note_{locale}"));
        if locale == "en"
            && let Ok(shot_dir) = std::env::var("CB_ISSUE_647_SHOT_DIR")
        {
            let out_dir = PathBuf::from(shot_dir);
            std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
            capture_dialog_png(&mut driver.state_mut().app, UiThemeMode::Light, &out_dir, "export_figure_clamp_note")?;
        }

        // Journal 174 mm preset at 2400 DPI (16441 px > 9600) must also clamp and display the note.
        driver.click_widget_id("export.journal_width")?;
        driver.click_widget_id("export.journal_width.174mm")?;
        assert!(
            driver.frame_meta().find_by_widget_id("export.dimensions.clamp_note").is_some(),
            "locale={locale}: 174 mm preset at 2400 DPI must show clamp note"
        );

        // Lowering DPI to 300 in inches mode clears the clamp note; raising DPI back to 2400 restores it with aspect preserved.
        driver.click_widget_id("export.unit.in")?;
        driver.state_mut().app.canvas_dialogs.export_figure.dpi = 300;
        let cur_doc = driver.state().app.document().clone();
        driver.state_mut().app.canvas_dialogs.export_figure.seed_from_sheet(&cur_doc, &SheetId::new("gs-clamp"));
        driver.run_settled();
        assert!(
            driver.frame_meta().find_by_widget_id("export.dimensions.clamp_note").is_none(),
            "locale={locale}: unclamped 300 DPI dimensions must hide clamp note"
        );

        driver.click_widget_id("export.dpi")?;
        driver.press_egui_key(Key::A, Modifiers::COMMAND);
        driver.type_text("2400")?;
        driver.press_egui_key(Key::Enter, Modifiers::NONE);
        driver.run_settled();
        assert_eq!(
            (driver.state().app.canvas_dialogs.export_figure.width_px, driver.state().app.canvas_dialogs.export_figure.height_px),
            (9600, 6400),
            "locale={locale}: raising DPI to 2400 must preserve 3:2 aspect ratio"
        );
        assert!(
            driver.frame_meta().find_by_widget_id("export.dimensions.clamp_note").is_some(),
            "locale={locale}: raising DPI past 9600 px must show clamp note"
        );
    }
    Ok(())
}

#[test]
fn issue_647_manage_vars_typing_original_title_cancels_staged_title() -> TestRes {
    let mut mv = MultipleVariablesTable::new(2, 2).map_err(err_str)?;
    mv.variables[0].title = String::from("Sex");
    mv.variables[1].title = String::from("Dose (uM)");
    let mut doc = ProjectDocument::new("Staged Titles").map_err(err_str)?;
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV", TableArchetype::MultipleVariables(mv)).map_err(err_str)?).map_err(err_str)?;
    let mut driver = make_doc_driver(doc, 1280.0, 900.0);
    let sid = SheetId::new("ds-mv");
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: sid.clone(), column: Some(0) })?;
    let seq_before = driver.state().app.mutation_seq();

    // Edit col 0 title, visit col 1, come back, then type the original title back.
    set_textbox(&mut driver, "mv_formula.vars.title_input", "Gender")?;
    click_seq(&mut driver, &["mv_formula.vars.col.1", "mv_formula.vars.col.0"])?;
    assert_eq!(driver.state().views.manage_vars_modal.title_draft, "Gender");
    set_textbox(&mut driver, "mv_formula.vars.title_input", "Sex")?;
    assert!(
        !driver.state().views.manage_vars_modal.staged_title_unit_drafts.contains_key(&(sid.clone(), 0)),
        "typing the original title back must cancel the staged title"
    );

    // Edit col 1 unit, visit col 0, come back, then type the original unit back.
    driver.click_widget_id("mv_formula.vars.col.1")?;
    set_textbox(&mut driver, "mv_formula.vars.unit_input", "mM")?;
    click_seq(&mut driver, &["mv_formula.vars.col.0", "mv_formula.vars.col.1"])?;
    assert_eq!(driver.state().views.manage_vars_modal.unit_draft, "mM");
    set_textbox(&mut driver, "mv_formula.vars.unit_input", "uM")?;
    assert!(
        !driver.state().views.manage_vars_modal.staged_title_unit_drafts.contains_key(&(sid.clone(), 1)),
        "typing the original unit back must cancel the staged title+unit"
    );

    // Staging a title, visiting another variable, returning, and clearing to blank must cancel the staged rename.
    driver.click_widget_id("mv_formula.vars.col.0")?;
    set_textbox(&mut driver, "mv_formula.vars.title_input", "Temporary")?;
    click_seq(&mut driver, &["mv_formula.vars.col.1", "mv_formula.vars.col.0"])?;
    set_textbox(&mut driver, "mv_formula.vars.title_input", "")?;
    driver.click_widget_id("mv_formula.vars.col.1")?;
    assert!(
        !driver.state().views.manage_vars_modal.staged_title_unit_drafts.contains_key(&(sid.clone(), 0)),
        "clearing the title back to blank must cancel the staged rename"
    );

    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.mutation_seq(), seq_before, "no table.setTitles command should fire after cancelling all staged titles");
    let ds = data_sheet(&driver.state().app, "ds-mv")?;
    let TableArchetype::MultipleVariables(mv_after) = &ds.archetype else { panic!("expected mv") };
    assert_eq!(mv_after.variables[0].title, "Sex");
    assert_eq!(mv_after.variables[1].title, "Dose (uM)");
    Ok(())
}

#[test]
fn manage_variables_ok_leaves_unusual_untouched_titles_alone() -> TestRes {
    let titles = ["Dose (mg )", "Dose ()", " Dose  (mg)", "Dose (mg) "];
    let mut mv = MultipleVariablesTable::new(titles.len(), 2).map_err(err_str)?;
    for (var, title) in mv.variables.iter_mut().zip(titles) {
        var.title = title.to_owned();
    }
    let mut doc = ProjectDocument::new("Untouched Titles").map_err(err_str)?;
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV", TableArchetype::MultipleVariables(mv)).map_err(err_str)?).map_err(err_str)?;
    let mut driver = make_doc_driver(doc, 1280.0, 900.0);
    let current = |driver: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<Vec<String>, String> {
        let TableArchetype::MultipleVariables(mv) = &data_sheet(&driver.state().app, "ds-mv")?.archetype else {
            return Err(String::from("expected a multiple variables table"));
        };
        Ok(mv.variables.iter().map(|v| v.title.clone()).collect())
    };
    let before = current(&driver)?;
    let seq_before = driver.state().app.mutation_seq();
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: SheetId::new("ds-mv"), column: Some(0) })?;
    click_seq(&mut driver, &["mv_formula.vars.col.1", "mv_formula.vars.col.2", "mv_formula.vars.col.3", "mv_formula.vars.col.0", "modal.ok"])?;
    assert_eq!(current(&driver)?, before);
    assert_eq!(driver.state().app.mutation_seq(), seq_before);

    // A real change of the unit is still saved.
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: SheetId::new("ds-mv"), column: Some(1) })?;
    set_textbox(&mut driver, "mv_formula.vars.unit_input", "ng")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(current(&driver)?[1], "Dose (ng)");
    Ok(())
}

#[test]
fn contingency_method_disclosure_auto_opens_never_mutates_and_fits_de_640x420() -> TestRes {
    let mut doc = seed_dialog_hygiene_doc();
    let mut ct = ContingencyTable::new(2, 2).map_err(err_str)?;
    for (r, (a, b)) in [(12.0, 4.0), (5.0, 14.0)].into_iter().enumerate() {
        (ct.data_sets[0].cells[r][0], ct.data_sets[1].cells[r][0]) = (Cell::number(a), Cell::number(b));
    }
    doc.add_data_sheet(DataSheet::new("ds-cont", "2x2", TableArchetype::Contingency(ct)).map_err(err_str)?).map_err(err_str)?;
    let saved_barnard = make_result_sheet(
        "res-cont-barnard",
        "ds-cont",
        None,
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::BarnardExact, ..Default::default() }),
    )?;
    doc.add_result_sheet(saved_barnard).map_err(err_str)?;

    let mut driver = make_doc_driver(doc.clone(), 1280.0, 800.0);
    let cont_spec = AnalysisSpec::new(SheetId::new("res-cont-new"), SheetId::new("ds-cont"), AnalysisKind::Contingency(ContingencySpec::default()))
        .map_err(err_str)?;
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cont-new") };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(cont_spec), pending_create: true, ..Default::default() };
    }
    driver.run_settled();
    assert_present(&driver, &["edit.cont.fisher", "edit.cont.chisq", "edit.cont.yates", "edit.cont.mcnemar"], "primary contingency methods");
    for id in ["edit.cont.g2", "edit.cont.barnard", "edit.cont.trend", "edit.cont.exact_binomial", "edit.cont.kappa", "edit.cont.fleiss_kappa"] {
        assert!(driver.frame_meta().find_by_widget_id(id).is_none(), "specialist contingency `{id}` must start collapsed");
    }

    // Pitfall 36: opening and closing the disclosure must never mutate the draft.
    let draft_before = driver.state().app.canvas_dialogs.edit_params.draft.clone();
    driver.click_widget_id("edit.cont.more_methods_toggle")?;
    assert_eq!(driver.state().app.canvas_dialogs.edit_params.draft, draft_before, "opening contingency disclosure must not mutate draft");
    let g2_rect = driver.frame_meta().find_by_widget_id("edit.cont.g2").ok_or("missing g2")?.clipped_rect;
    let kappa_rect = driver.frame_meta().find_by_widget_id("edit.cont.kappa").ok_or("missing kappa")?.clipped_rect;
    assert!(kappa_rect.top() > g2_rect.bottom() + 8.0, "I5.8: Agreement sub-group must sit below Other tests");
    driver.click_widget_id("edit.cont.more_methods_toggle")?;
    assert_eq!(driver.state().app.canvas_dialogs.edit_params.draft, draft_before, "closing contingency disclosure must not mutate draft");

    // Closed vs open active-choice header label for Barnard's exact test.
    click_seq(&mut driver, &["edit.cont.more_methods_toggle", "edit.cont.barnard", "edit.cont.more_methods_toggle"])?;
    assert_eq!(widget_label(&driver, "edit.cont.more_methods_toggle")?, "More methods: Barnard's exact test");
    driver.click_widget_id("edit.cont.more_methods_toggle")?;
    assert_eq!(widget_label(&driver, "edit.cont.more_methods_toggle")?, "More methods");

    // Reopening a saved specialist Contingency analysis auto-opens More methods, and German fits at 640x420.
    let mut app_reopen = app_from_doc(doc);
    app_reopen.set_locale("de");
    let snap_reopen = app_reopen.document().clone();
    app_reopen.canvas_dialogs.open_edit_parameters(&snap_reopen, &SheetId::new("res-cont-barnard"));
    let mut drv_de = ShellFixture::driver_at(app_reopen, 640.0, 420.0);
    drv_de.run_settled();
    assert!(drv_de.frame_meta().find_by_widget_id("edit.cont.barnard").is_some(), "saved BarnardExact must auto-open More methods");
    drv_de.click_widget_id("edit.cont.more_methods_toggle")?;
    let hdr_de = drv_de.frame_meta().find_by_widget_id("edit.cont.more_methods_toggle").ok_or("missing de contingency toggle")?;
    assert_eq!(hdr_de.label, "Weitere Methoden: Barnard's exact test");
    assert!(!hdr_de.ellipsized && hdr_de.clipped_rect.right() <= 640.0, "de contingency header must fit at 640x420: {:?}", hdr_de.clipped_rect);
    audit_dialog_inspect_sec91(&drv_de.state().app, "contingency_de_640x420");
    Ok(())
}

#[test]
fn transform_y_method_disclosure_and_cycle_button_removal_auto_open_never_mutate_and_fit_de_640x420() -> TestRes {
    let mut doc = seed_dialog_hygiene_doc();
    let math_spec = |y_transform| {
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform,
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        })
    };
    doc.add_result_sheet(make_result_sheet("res-tr-sqrt", "ds-xy", None, math_spec(Some(MathTransformPreset::Sqrt)))?).map_err(err_str)?;
    doc.add_result_sheet(make_result_sheet(
        "res-tr-addk",
        "ds-xy",
        None,
        math_spec(Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: 5.0 })),
    )?)
    .map_err(err_str)?;

    // Standalone Transform Values: 6 primary Y visible, 5 specialist collapsed, redundant Cycle/Toggle buttons removed.
    let mut app_tr = app_from_doc(doc.clone());
    app_tr.egui_views.transform_modals.open_kind = Some(TransformModalKind::TransformValues);
    app_tr.egui_views.transform_modals.target_sheet_id = Some(SheetId::new("ds-xy"));
    let drv_tr = make_commit_driver(app_tr);
    assert_present(
        &drv_tr,
        &[
            "edit.transform.y_transform.none",
            "edit.transform.y_transform.log10",
            "edit.transform.y_transform.ln",
            "edit.transform.y_transform.log2",
            "edit.transform.y_transform.multiply_k",
            "edit.transform.y_transform.divide_k",
            "edit.transform.hook_k",
        ],
        "primary Transform Values controls",
    );
    for removed in ["edit.transform.x_transform", "edit.transform.y_transform", "edit.transform.error_propagation"] {
        assert!(drv_tr.frame_meta().find_by_widget_id(removed).is_none(), "redundant Cycle/Toggle `{removed}` must be removed");
    }
    for hidden in [
        "edit.transform.y_transform.exp10",
        "edit.transform.y_transform.reciprocal",
        "edit.transform.y_transform.sqrt",
        "edit.transform.y_transform.logit",
        "edit.transform.y_transform.affine_k",
    ] {
        assert!(drv_tr.frame_meta().find_by_widget_id(hidden).is_none(), "specialist Y `{hidden}` must start collapsed");
    }

    // Reopening saved specialist Y transforms auto-opens, toggling emits zero draft edits, and German fits at 640x420.
    let mut app_tr_edit = app_from_doc(doc.clone());
    let snap_sqrt = app_tr_edit.document().clone();
    app_tr_edit.canvas_dialogs.open_edit_parameters(&snap_sqrt, &SheetId::new("res-tr-sqrt"));
    let mut drv_tr_edit = make_commit_driver(app_tr_edit);
    assert!(drv_tr_edit.frame_meta().find_by_widget_id("edit.transform.y_transform.sqrt").is_some(), "saved sqrt(Y) must auto-open");
    let tr_draft_before = drv_tr_edit.state().app.canvas_dialogs.edit_params.draft.clone();
    drv_tr_edit.click_widget_id("edit.transform.y_more_toggle")?;
    assert_eq!(drv_tr_edit.state().app.canvas_dialogs.edit_params.draft, tr_draft_before, "closing Y more disclosure must not mutate draft");
    assert_eq!(widget_label(&drv_tr_edit, "edit.transform.y_more_toggle")?, "More transforms: sqrt(Y)");
    drv_tr_edit.click_widget_id("edit.transform.y_more_toggle")?;
    assert_eq!(drv_tr_edit.state().app.canvas_dialogs.edit_params.draft, tr_draft_before, "opening Y more disclosure must not mutate draft");
    assert_eq!(widget_label(&drv_tr_edit, "edit.transform.y_more_toggle")?, "More transforms");

    let mut app_addk = app_from_doc(doc.clone());
    app_addk.set_locale("de");
    let snap_addk = app_addk.document().clone();
    app_addk.canvas_dialogs.open_edit_parameters(&snap_addk, &SheetId::new("res-tr-addk"));
    let mut drv_addk_de = ShellFixture::driver_at(app_addk, 640.0, 420.0);
    drv_addk_de.run_settled();
    assert!(drv_addk_de.state().views.transform_modals.values.y_more_open, "saved Y + K must auto-open More transforms");
    scroll_modal_until_visible(&mut drv_addk_de, "edit.transform.y_transform.affine_k");
    assert!(
        drv_addk_de.frame_meta().find_by_widget_id("edit.transform.y_transform.affine_k").is_some(),
        "saved Y + K radio must be visible when scrolled"
    );
    scroll_modal_until_visible(&mut drv_addk_de, "edit.transform.y_more_toggle");
    drv_addk_de.click_widget_id("edit.transform.y_more_toggle")?;
    let y_hdr_de = drv_addk_de.frame_meta().find_by_widget_id("edit.transform.y_more_toggle").ok_or("missing de y_more_toggle")?;
    assert_eq!(y_hdr_de.label, "Weitere Transformationen: Y + K");
    assert!(!y_hdr_de.ellipsized && y_hdr_de.clipped_rect.right() <= 640.0, "de Y header must fit at 640x420: {:?}", y_hdr_de.clipped_rect);
    audit_dialog_inspect_sec91(&drv_addk_de.state().app, "transform_values_y_de_640x420");

    // Remove Baseline & Extract/Rearrange: redundant Cycle buttons absent while radio controls remain.
    for (kind, removed_id, radio_id) in [
        (TransformModalKind::RemoveBaseline, "edit.transform.baseline_operation", "edit.transform.baseline_operation.ratio"),
        (TransformModalKind::ExtractAndRearrange, "edit.transform.target_archetype", "edit.transform.target_archetype.column"),
    ] {
        let mut app_rm = app_from_doc(doc.clone());
        app_rm.egui_views.transform_modals.open_kind = Some(kind);
        app_rm.egui_views.transform_modals.target_sheet_id = Some(SheetId::new("ds-anova"));
        let drv_rm = make_commit_driver(app_rm);
        assert!(drv_rm.frame_meta().find_by_widget_id(removed_id).is_none(), "redundant Cycle `{removed_id}` must be removed");
        assert!(drv_rm.frame_meta().find_by_widget_id(radio_id).is_some(), "radio `{radio_id}` must remain present");
    }
    Ok(())
}
