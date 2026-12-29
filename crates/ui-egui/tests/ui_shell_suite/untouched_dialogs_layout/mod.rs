//! Untouched-dialog invariance guards for Graph, Page Layout, and App/Workspace dialogs (`pitfalls.md` #36).
//!
//! Class rule: for a saved layout, graph, table, or preference state with non-default settings,
//! opening the dialog/inspector, visiting every tab/section, and confirming without editing must
//! succeed and leave the saved state JSON-identical.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod adversarial;
mod app_and_workspace;
mod dialog_session_guards;
mod graph_inspector;
mod graph_modals;
mod page_layout;

use crate::prelude::*;
use curvebook_format::ingest_image_asset;
use curvebook_render::RasterImage;
use curvebook_render::png::encode_png;

/// Deterministic SplitMix64 PRNG so seeded non-default cases are reproducible with zero extra crates.
#[derive(Debug, Clone)]
pub(super) struct DetRng(u64);

impl DetRng {
    pub(super) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    pub(super) fn range_f64(&mut self, lo: f64, hi: f64, decimals: u32) -> f64 {
        let frac = ((self.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64);
        let raw = lo + frac * (hi - lo);
        let scale = 10_f64.powi(decimals as i32);
        (raw * scale).round() / scale
    }
}

/// Locales exercised on numeric dialogs (`dot_comma` and `comma_semicolon`).
pub(super) const NUMERIC_TEST_LOCALES: [&str; 2] = ["en", "de"];

/// Build a shell driver with generous `1440x900` viewport, commit-all intents, and merge passes.
pub(super) fn make_guard_driver(app: UiApp) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::new(1440.0, 900.0, 1.0), tokens)
}

/// Build a shell driver at an explicit viewport size (used e.g. for compact-mode tab testing).
pub(super) fn make_guard_driver_at(app: UiApp, width: f64, height: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::new(width, height, 1.0), tokens)
}

/// Apply locale (`"en"` for dot-comma, `"de"` for comma-semicolon) cleanly on `app`.
pub(super) fn set_app_locale(app: &mut UiApp, locale: &str) {
    app.set_locale(locale);
    app.sync_views();
}

/// Compute field-by-field JSON differences between `before` and `after` (capped at 24 paths).
pub(super) fn json_diff(before: &Value, after: &Value) -> Vec<String> {
    let mut diffs = Vec::new();
    collect_json_diff("$", before, after, &mut diffs, 24);
    diffs
}

fn collect_json_diff(path: &str, before: &Value, after: &Value, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit || before == after {
        return;
    }
    match (before, after) {
        (Value::Object(bm), Value::Object(am)) => {
            let mut keys: BTreeSet<&str> = bm.keys().map(String::as_str).collect();
            keys.extend(am.keys().map(String::as_str));
            for key in keys {
                if out.len() >= limit {
                    break;
                }
                let child = format!("{path}.{key}");
                match (bm.get(key), am.get(key)) {
                    (Some(bv), Some(av)) => collect_json_diff(&child, bv, av, out, limit),
                    (Some(bv), None) => out.push(format!("{child}: REMOVED (was {bv})")),
                    (None, Some(av)) => out.push(format!("{child}: ADDED (now {av})")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(ba), Value::Array(aa)) => {
            if ba.len() != aa.len() {
                out.push(format!("{path}: array len {} -> {}", ba.len(), aa.len()));
            }
            for idx in 0..ba.len().min(aa.len()) {
                if out.len() >= limit {
                    break;
                }
                collect_json_diff(&format!("{path}[{idx}]"), &ba[idx], &aa[idx], out, limit);
            }
        }
        _ => out.push(format!("{path}: {before} -> {after}")),
    }
}

/// Return `Err` with a concise field-by-field JSON diff if `before != after`.
pub(super) fn check_json_identical(label: &str, before: &Value, after: &Value) -> Result<(), String> {
    if before == after {
        return Ok(());
    }
    let diffs = json_diff(before, after);
    Err(format!("{label}: saved state mutated ({} diff(s)):\n  - {}", diffs.len(), diffs.join("\n  - ")))
}

/// Check that the driver did not record any intent/command error.
pub(super) fn check_no_intent_error(driver: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> Result<(), String> {
    if let Some(err) = driver.state().last_intent_error.as_deref() {
        return Err(format!("{label}: intent error: {err}"));
    }
    Ok(())
}

/// Click a modal button (`modal.ok`, `modal.apply`, `modal.cancel`), requiring it to be present and enabled.
pub(super) fn click_modal_action(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, label: &str) -> Result<(), String> {
    scroll_modal_until_visible(driver, wid);
    let entry = driver.frame_meta().find_by_widget_id(wid).cloned().ok_or_else(|| format!("{label}: missing `{wid}` button in modal"))?;
    if !entry.enabled {
        return Err(format!("{label}: `{wid}` button is disabled (reason: {:?})", entry.disabled_reason));
    }
    driver.click_widget_id(wid).map_err(|e| format!("{label}: click `{wid}` failed: {e}"))?;
    driver.run_settled();
    check_no_intent_error(driver, label)
}

/// Click a widget if it is currently visible and enabled (scrolling modal first when `in_modal` is true).
pub(super) fn try_click_modal_widget(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> Result<bool, String> {
    scroll_modal_until_visible(driver, wid);
    let Some(entry) = driver.frame_meta().find_by_widget_id(wid).cloned() else {
        return Ok(false);
    };
    if !entry.enabled {
        return Ok(false);
    }
    driver.click_widget_id(wid)?;
    driver.run_settled();
    Ok(true)
}

/// Register a valid tiny 8×6 PNG image asset on `doc` and return its content-addressed `asset_id`.
pub(super) fn seed_test_image_asset(doc: &mut ProjectDocument) -> String {
    let img = RasterImage::new(8, 6, 72, Rgba8::rgb(42, 118, 196)).expect("raster image");
    let png = encode_png(&img).expect("encode png");
    let asset = ingest_image_asset(&png).expect("ingest image");
    let asset_id = asset.asset_id.clone();
    if doc.image_asset(&asset_id).is_none() {
        doc.image_assets.push(asset);
    }
    asset_id
}

/// Assert zero collected failures, formatting every failure clearly on panic.
pub(super) fn assert_zero_failures(suite: &str, failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{suite}: {} failure(s) detected on untouched dialog confirm/visit:\n\n{}",
        failures.len(),
        failures.join("\n\n---\n\n")
    );
}
