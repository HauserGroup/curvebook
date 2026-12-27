//! Typed and stepped effect inputs of the Power Wizard: a typed value is used as typed or refused
//! with a reason, and the box shows the value the calculation uses.

use crate::prelude::*;
use curvebook_doc::{PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTestFamily};
use curvebook_ui_egui::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState};

type Driver = EguiHumanPathDriver<'static, ShellTestState>;

fn open_stage2(preset: LocalePreset, setup: impl FnOnce(&mut PowerWizardState)) -> Driver {
    let mut app = UiApp::new();
    app.locale_preset = preset;
    app.canvas_dialogs.open_power_wizard();
    let pw = &mut app.canvas_dialogs.power_wizard;
    setup(pw);
    pw.stage = PowerWizardStage::EffectSize;
    let _ = pw.recalculate();
    ShellFixture::driver_at(app, 1280.0, 900.0)
}

fn pw(drv: &Driver) -> &PowerWizardState {
    &drv.state().app.canvas_dialogs.power_wizard
}

fn retype(drv: &mut Driver, wid: &str, text: &str) -> TestRes {
    drv.click_widget_id(wid)?;
    drv.press_egui_key(Key::A, Modifiers::COMMAND);
    drv.type_text(text)?;
    drv.press_egui_key(Key::Tab, Modifiers::NONE);
    drv.run_settled();
    Ok(())
}

fn box_text(drv: &Driver, wid: &str) -> Result<String, String> {
    let w = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
    Ok(w.value.as_ref().and_then(Value::as_str).unwrap_or_default().to_owned())
}

fn log_rank(pw: &mut PowerWizardState) {
    pw.set_family(PowerTestFamily::LogRankSurvival);
}

#[test]
fn typed_values_outside_the_button_range_are_used_and_shown_exactly() -> TestRes {
    for (preset, dec) in [(LocalePreset::period_comma("en"), "."), (LocalePreset::comma_semicolon("de"), ",")] {
        let text = |s: &str| s.replace('.', dec);
        let mut drv = open_stage2(preset.clone(), log_rank);
        retype(&mut drv, "power.pilot.hr.input", &text("0.05"))?;
        retype(&mut drv, "power.pilot.evprob.input", &text("0.0213"))?;
        assert_eq!((pw(&drv).survival_hazard_ratio, pw(&drv).survival_event_prob), (Some(0.05), Some(0.0213)));
        assert_eq!(box_text(&drv, "power.pilot.evprob.input")?, text("0.0213"));
        assert!(pw(&drv).result.is_some());

        let mut drv = open_stage2(preset, |pw| {
            pw.set_family(PowerTestFamily::TwoSamplePairedT);
            pw.effect_mode = PowerEffectInputMode::MeansAndSd;
        });
        retype(&mut drv, "power.pilot.mean_diff.input", &text("0.0015"))?;
        retype(&mut drv, "power.pilot.sd.input", &text("0.003"))?;
        retype(&mut drv, "power.pilot.corr.input", &text("0.975"))?;
        assert_eq!((pw(&drv).sd, pw(&drv).within_pair_correlation), (Some(0.003), Some(0.975)));
        for (wid, shown) in [("power.pilot.mean_diff.input", "0.0015"), ("power.pilot.sd.input", "0.003"), ("power.pilot.corr.input", "0.975")] {
            assert_eq!(box_text(&drv, wid)?, text(shown), "{wid}");
        }
    }
    Ok(())
}

#[test]
fn typed_values_the_engine_cannot_use_are_refused_with_a_reason() -> TestRes {
    let mut drv = open_stage2(LocalePreset::default(), |pw| {
        log_rank(pw);
        pw.survival_hazard_ratio = Some(0.5);
        pw.survival_event_prob = Some(0.4);
        pw.survival_event_prob_set = true;
    });
    assert!(pw(&drv).result.is_some());
    retype(&mut drv, "power.pilot.evprob.input", "1.2")?;
    assert_eq!(box_text(&drv, "power.pilot.evprob.input")?, "1.2", "the refused text stays visible");
    let err = drv.frame_meta().find_by_widget_id("power.pilot.evprob.error").ok_or("missing reason")?.label.clone();
    assert!(err.contains('0') && err.contains('1'), "{err}");
    assert!(pw(&drv).result.is_none(), "no sample size may be shown for a refused value");
    let next = drv.frame_meta().find_by_widget_id("modal.next").ok_or("missing next")?;
    assert!(!next.enabled);

    retype(&mut drv, "power.pilot.evprob.input", "0.3")?;
    assert!(drv.frame_meta().find_by_widget_id("power.pilot.evprob.error").is_none());
    assert!(pw(&drv).result.is_some());
    Ok(())
}

#[test]
fn step_buttons_keep_the_typed_sign_and_never_move_backwards() -> TestRes {
    let mut drv = open_stage2(LocalePreset::default(), |pw| pw.effect_mode = PowerEffectInputMode::MeansAndSd);
    retype(&mut drv, "power.pilot.mean_diff.input", "-5")?;
    drv.click_widget_id("power.pilot.mean_diff.inc")?;
    assert_eq!(pw(&drv).mean_diff, Some(-4.5));
    drv.click_widget_id("power.pilot.mean_diff.dec")?;
    assert_eq!(pw(&drv).mean_diff, Some(-5.0));

    // Below the button range: down leaves the value alone, up starts from the typed value.
    retype(&mut drv, "power.pilot.sd.input", "0.003")?;
    drv.click_widget_id("power.pilot.sd.dec")?;
    assert_eq!(pw(&drv).sd, Some(0.003));
    drv.click_widget_id("power.pilot.sd.inc")?;
    assert_eq!(pw(&drv).sd, Some(0.503));

    let mut drv = open_stage2(LocalePreset::default(), |_| {});
    retype(&mut drv, "power.pilot.std.input", "-0.8")?;
    drv.click_widget_id("power.pilot.std.inc")?;
    assert_eq!(pw(&drv).standardized_effect, Some(-0.75));
    retype(&mut drv, "power.pilot.std.input", "7")?;
    drv.click_widget_id("power.pilot.std.inc")?;
    assert_eq!(pw(&drv).standardized_effect, Some(7.0));

    let mut drv = open_stage2(LocalePreset::default(), |pw| {
        pw.set_family(PowerTestFamily::SimpleLinearRegression);
        pw.effect_mode = PowerEffectInputMode::RegressionSlope;
    });
    retype(&mut drv, "power.pilot.beta1.input", "-1")?;
    drv.click_widget_id("power.pilot.beta1.inc")?;
    assert_eq!(pw(&drv).beta1, Some(-0.8));
    Ok(())
}

#[test]
fn clearing_the_event_probability_does_not_switch_to_events_only() -> TestRes {
    let mut drv = open_stage2(LocalePreset::default(), log_rank);
    retype(&mut drv, "power.pilot.hr.input", "0.5")?;
    assert!(pw(&drv).result.is_some(), "a new plan starts in events-only mode");
    drv.click_widget_id("power.pilot.evprob.events_only")?;
    assert!(pw(&drv).result.is_none());
    assert!(drv.frame_meta().find_by_widget_id("power.effect.empty_prompt").is_some_and(|w| w.label.contains("event probability")));

    retype(&mut drv, "power.pilot.evprob.input", "0.4")?;
    assert!(pw(&drv).result.is_some());
    drv.click_widget_id("power.pilot.evprob.input")?;
    drv.press_egui_key(Key::A, Modifiers::COMMAND);
    drv.press_key("Backspace", KeyModifiers::default())?;
    assert!(pw(&drv).result.is_none(), "a blank probability must not turn subjects into events");
    Ok(())
}

#[test]
fn every_value_used_by_the_calculation_has_a_field() -> TestRes {
    let missing = |drv: &Driver, wids: &[&str]| -> Vec<String> {
        wids.iter().filter(|w| drv.frame_meta().find_by_widget_id(w).is_none()).map(|w| (*w).to_owned()).collect()
    };
    let mut drv = open_stage2(LocalePreset::default(), |pw| {
        log_rank(pw);
        pw.effect_mode = PowerEffectInputMode::Standardized;
        pw.solve_target = PowerSolveTarget::Power;
    });
    assert_eq!(missing(&drv, &["power.pilot.evprob.input", "power.pilot.evprob2.input", "power.pilot.events.input"]), Vec::<String>::new());
    retype(&mut drv, "power.pilot.std.input", "0.5")?;
    retype(&mut drv, "power.pilot.events.input", "66")?;
    assert_eq!(pw(&drv).effect_mode, PowerEffectInputMode::Standardized);
    assert_eq!(pw(&drv).to_doc_spec(None).target_events, Some(66.0));
    assert!(pw(&drv).result.as_ref().is_some_and(|r| r.required_events == Some(66.0)));
    assert!(drv.frame_meta().find_by_widget_id("power.sidebar.n.inc").is_none(), "an event count replaces the sample size");

    let drv = open_stage2(LocalePreset::default(), |pw| {
        pw.set_family(PowerTestFamily::TwoProportions);
        pw.effect_mode = PowerEffectInputMode::Standardized;
        pw.solve_target = PowerSolveTarget::DetectableEffect;
    });
    assert_eq!(missing(&drv, &["power.pilot.p1.input"]), Vec::<String>::new());
    for family in [PowerTestFamily::TwoSampleUnpairedT, PowerTestFamily::TwoSamplePairedT] {
        let drv = open_stage2(LocalePreset::default(), |pw| {
            pw.set_family(family);
            pw.effect_mode = PowerEffectInputMode::MeansAndSd;
        });
        assert_eq!(missing(&drv, &["power.pilot.sd2.input"]), Vec::<String>::new(), "{family:?}");
    }
    Ok(())
}

#[test]
fn confirming_a_reopened_plan_after_visiting_each_stage_keeps_the_saved_spec() -> Result<(), Box<dyn std::error::Error>> {
    let spec = PowerAnalysisSpec {
        solve_target: PowerSolveTarget::DetectableEffect,
        alpha: 0.0004,
        sample_size: Some(26.5),
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: Some(4.0), within_pair_correlation: None },
        ..Default::default()
    };
    let sheet = DataSheet::new("d", "D", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?))?;
    let mut doc = ProjectDocument::new("Plan")?;
    doc.add_data_sheet(sheet)?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let run = app.execute_command("analysis.run", json!({ "source_sheet_id": "d", "kind": AnalysisKind::PowerAnalysis(spec.clone()) }))?;
    let id = SheetId::try_new(run.payload["sheet_id"].as_str().ok_or("sheet_id")?)?;
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, &id));
    let mut drv: Driver = ShellFixture::driver_at(app, 1280.0, 900.0);
    for wid in ["power.stage.2", "power.stage.3", "power.stage.4", "modal.ok"] {
        drv.click_widget_id(wid)?;
    }
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let saved = drv.state().app.document().result_sheet(&id).ok_or("result")?;
    assert_eq!(saved.analysis.kind, AnalysisKind::PowerAnalysis(spec));
    Ok(())
}

#[test]
fn sidebar_alpha_shows_the_value_in_use_and_refuses_typed_values_outside_its_range() -> TestRes {
    let mut drv = open_stage2(LocalePreset::default(), |pw| {
        pw.standardized_effect = Some(0.5);
        pw.alpha = 0.0000125;
    });
    drv.click_widget_id("power.sidebar.alpha")?;
    assert_eq!(drv.state().app.egui_views.power_studio.alpha_spinner.draft_text, "0.0000125");
    drv.press_egui_key(Key::Escape, Modifiers::NONE);
    // The chip has focus again: down keeps a value below the range, up starts from it.
    drv.press_egui_key(Key::ArrowDown, Modifiers::NONE);
    drv.press_egui_key(Key::Tab, Modifiers::NONE);
    drv.run_settled();
    assert_eq!(pw(&drv).alpha, 0.0000125);

    retype(&mut drv, "power.sidebar.alpha", "0.6")?;
    assert_eq!(pw(&drv).alpha, 0.0000125, "a refused value must not be moved to the edge of the range");
    let err = drv.frame_meta().find_by_widget_id("power.sidebar.alpha.error").ok_or("missing reason")?.label.clone();
    assert!(err.contains("0.001") && err.contains("0.25"), "{err}");
    retype(&mut drv, "power.sidebar.alpha", "0.0425")?;
    assert_eq!(pw(&drv).alpha, 0.0425);
    assert!(drv.frame_meta().find_by_widget_id("power.sidebar.alpha.error").is_none());
    Ok(())
}
