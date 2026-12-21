//! Rendered-UI untranslated text audit using the test-only `"pseudo"` (`⟦…⟧`) locale (`PR #7`).
//!
//! Renders CurveBook's main shell views and key modals under `locale = "pseudo"`, extracts every
//! painted [`RenderedTextRun`] via [`extract_rendered_text_runs`], excludes user-content widgets
//! ([`is_user_content_widget`]) and a tight scientific-jargon/user-data allowlist, and fails on
//! any unexpected untranslated ASCII prose outside `⟦…⟧` markers.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use curvebook_ui_egui::egui_shell::driver::{RenderedTextRun, extract_rendered_text_runs, is_user_content_widget};
use curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame;
use curvebook_ui_egui::i18n::{BETA_ACTIVE_LOCALES, PSEUDO_LOCALE, locale_display_name, locale_picker_label};

use crate::prelude::*;

/// Strip `⟦…⟧` pseudo-locale markers from `text`, returning only text painted outside markers.
///
/// Handles wrapped multi-line runs: a closing `⟧` seen at nesting depth `0` closes a marker opened
/// on an earlier wrapped line (e.g., `⟦Data` / `Labels⟧`), so text before that `⟧` on the current
/// line belongs inside the marker and is discarded.
fn strip_pseudo_markers(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '⟦' => depth += 1,
            '⟧' if depth == 0 => out.clear(),
            '⟧' => depth -= 1,
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Returns `true` when `text` contains two or more consecutive ASCII letters outside `⟦…⟧` markers.
fn has_unmarked_english_words(text: &str) -> bool {
    let plain = strip_pseudo_markers(text);
    plain.as_bytes().windows(2).any(|w| w[0].is_ascii_alphabetic() && w[1].is_ascii_alphabetic())
}

/// Strict allowlist of non-prose tokens that legitimately appear untranslated in scientific UIs:
/// brand name, file formats, standard statistical acronyms/units, keyboard chords, and runtime
/// user/document/font/locale autonym names.
struct AuditAllowlist {
    /// Dynamic names belonging to the test project, installed fonts, or native locale autonyms.
    dynamic_names: BTreeSet<String>,
}

impl AuditAllowlist {
    fn from_app(app: &UiApp) -> Self {
        let mut dynamic_names = BTreeSet::new();
        let doc = app.document();
        dynamic_names.insert(doc.title.clone());
        for ds in &doc.data_sheets {
            dynamic_names.insert(ds.title.clone());
            match &ds.archetype {
                TableArchetype::Xy(t) => {
                    dynamic_names.insert(t.x_title.clone());
                    for s in &t.data_sets {
                        dynamic_names.insert(s.title.clone());
                    }
                }
                TableArchetype::Column(t) => {
                    for s in &t.data_sets {
                        dynamic_names.insert(s.title.clone());
                    }
                }
                TableArchetype::MultipleVariables(t) => {
                    for v in &t.variables {
                        dynamic_names.insert(v.title.clone());
                    }
                }
                _ => {}
            }
        }
        for gs in &doc.graph_sheets {
            dynamic_names.insert(gs.title.clone());
            dynamic_names.insert(gs.spec.title.clone());
        }
        for rs in &doc.result_sheets {
            dynamic_names.insert(rs.title().to_owned());
        }
        for info in &doc.info_sheets {
            dynamic_names.insert(info.title.clone());
        }
        for ls in &doc.layout_sheets {
            dynamic_names.insert(ls.title.clone());
        }
        // Native language autonyms and picker rows (`English (en)`, `Deutsch (de) [Draft]`, ...),
        // plus the test-only pseudo locale's own picker label.
        dynamic_names.insert(locale_picker_label(PSEUDO_LOCALE));
        for &loc in BETA_ACTIVE_LOCALES {
            dynamic_names.insert(loc.to_owned());
            dynamic_names.insert(locale_display_name(loc).to_owned());
            dynamic_names.insert(locale_picker_label(loc));
        }
        // Common font family names exposed in typography pickers.
        for font in [
            "Inter",
            "Helvetica",
            "Helvetica Neue",
            "Arial",
            "Calibri",
            "Liberation Sans",
            "DejaVu Sans",
            "DejaVu Serif",
            "Noto Sans",
            "Times New Roman",
            "Georgia",
            "Courier New",
            "Menlo",
            "Consolas",
            "System",
            "Sans",
            "Serif",
            "Monospace",
            "STIX Two Text",
        ] {
            dynamic_names.insert(font.to_owned());
        }
        Self { dynamic_names }
    }

    fn allows_plain_token(&self, raw: &str) -> bool {
        let plain = strip_pseudo_markers(raw);
        let trimmed = plain.trim();
        if trimmed.is_empty() || trimmed.starts_with("egui PERF WARNING:") {
            return true;
        }
        if self.dynamic_names.contains(trimmed) {
            return true;
        }
        // Ellipsized prefix of a dynamic name (e.g. `Dose Resp…`).
        if let Some(stem) = trimmed.strip_suffix('…')
            && stem.chars().count() >= 2
            && self.dynamic_names.iter().any(|n| n.starts_with(stem))
        {
            return true;
        }
        // URLs, email addresses, DOI citations, and About-box verbatim author/license lines.
        if trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || trimmed.contains("https://doi.org/")
            || (trimmed.contains('@') && !trimmed.contains(char::is_whitespace))
            || is_about_box_verbatim_metadata(trimmed)
        {
            return true;
        }
        // Keyboard shortcut chords (`Cmd+Shift+D`, `Ctrl+K`, `Alt+F4`, `⌘K`, `Esc`, `Tab`, etc.).
        if is_shortcut_chord(trimmed) {
            return true;
        }
        // Fixed scientific abbreviations, units, file extensions, and product brand.
        is_scientific_or_brand_token(trimmed)
    }

    /// Check whether every whitespace-separated word outside `⟦…⟧` is individually allowlisted
    /// (handles compound labels like `⟦Export⟧ PDF` or `⟦Scale⟧ 100% (96 DPI)`).
    fn allows(&self, raw: &str) -> bool {
        if self.allows_plain_token(raw) {
            return true;
        }
        let plain = strip_pseudo_markers(raw);
        let trimmed = plain.trim();
        if trimmed.is_empty() {
            return true;
        }
        // Allow dynamic names embedded with punctuation/separators (e.g., `⟦Target Graph Sheet⟧: Assay Curve`).
        let mut remaining = trimmed.to_owned();
        let mut stripped_any_dynamic = false;
        for name in &self.dynamic_names {
            if name.len() >= 2 && remaining.contains(name.as_str()) {
                remaining = remaining.replace(name.as_str(), " ");
                stripped_any_dynamic = true;
            }
        }
        let words: Vec<&str> = remaining
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ':' | ',' | ';' | '·' | '•' | '/' | '—' | '–' | '|' | '↗'))
            .filter(|w| w.as_bytes().windows(2).any(|p| p[0].is_ascii_alphabetic() && p[1].is_ascii_alphabetic()))
            .collect();
        if words.is_empty() {
            return stripped_any_dynamic;
        }
        words.iter().all(|w| self.dynamic_names.contains(*w) || is_shortcut_chord(w) || is_scientific_or_brand_token(w))
    }
}

fn is_shortcut_chord(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return false;
    }
    let is_key_tok = |tok: &str| {
        let stripped = tok.trim_start_matches(['⌃', '⌥', '⇧', '⌘']);
        matches!(
            stripped,
            "Cmd"
                | "Ctrl"
                | "Shift"
                | "Alt"
                | "Opt"
                | "Option"
                | "Meta"
                | "Esc"
                | "Escape"
                | "Tab"
                | "Enter"
                | "Return"
                | "Space"
                | "Del"
                | "Delete"
                | "Backspace"
                | "Home"
                | "End"
                | "PgUp"
                | "PgDn"
                | "Strg"
                | "Up"
                | "Down"
                | "Left"
                | "Right"
        ) || stripped.strip_prefix('F').is_some_and(|rest| !rest.is_empty() && rest.len() <= 2 && rest.chars().all(|c| c.is_ascii_digit()))
            || stripped.chars().count() == 1
    };
    trimmed.split('/').all(|alt| {
        let alt = alt.trim();
        !alt.is_empty() && alt.split('+').all(|part| is_key_tok(part.trim()))
    })
}

fn is_about_box_verbatim_metadata(trimmed: &str) -> bool {
    trimmed.starts_with("© ")
        || trimmed == "— Jakob"
        || trimmed == "GitHub ↗"
        || trimmed == "Releases ↗"
        || trimmed.starts_with("“Hey, thanks for using CurveBook.")
}

fn is_scientific_or_brand_token(token: &str) -> bool {
    let clean = token.trim_matches(|c: char| matches!(c, '.' | '…' | ',' | ':' | ';' | '!' | '?' | '"' | '\''));
    matches!(
        clean,
        "CurveBook"
            | "Okabe-Ito"
            | "Aa"
            | "IC50"
            | "EC50"
            | "Ki"
            | "Kd"
            | "Km"
            | "Vmax"
            | "Hill"
            | "ANOVA"
            | "ANCOVA"
            | "MANOVA"
            | "PCA"
            | "PLS"
            | "GLM"
            | "ROC"
            | "AUC"
            | "AIC"
            | "AICc"
            | "BIC"
            | "RMSE"
            | "SD"
            | "SEM"
            | "CI"
            | "IQR"
            | "CV"
            | "LOESS"
            | "LOWESS"
            | "XY"
            | "CSV"
            | "TSV"
            | "TXT"
            | "SVG"
            | "PDF"
            | "PNG"
            | "TIFF"
            | "TIF"
            | "JPG"
            | "JPEG"
            | "EMF"
            | "XLSX"
            | "PPTX"
            | "DOCX"
            | "PZFX"
            | "JSON"
            | "DPI"
            | "PPI"
            | "RGB"
            | "CMYK"
            | "HEX"
            | "OK"
            | "ID"
            | "UI"
            | "RTL"
            | "LTR"
            | "CJK"
            | "UTF-8"
            | "pt"
            | "px"
            | "mm"
            | "cm"
            | "in"
            | "Hz"
            | "ms"
            | "fps"
            | "NaN"
            | "Inf"
            | "log10"
            | "log2"
            | "ln"
            | "p-value"
            | "prism"
            | "pzfx"
            | "curvebook"
            | "cbtemplate"
            | "Draft"
            | "Beta"
            | "MIT"
            | "Apache"
            | "GPL"
            | "AGPL"
            | "LGPL"
            | "NIST"
            | "StRD"
            | "WCAG"
            | "AccessKit"
            | "GitHub"
            | "macOS"
            | "Windows"
            | "Linux"
    )
}

/// Returns `true` when `run` lies inside a user-content widget or data grid cell recorded in `meta`.
fn is_run_in_user_content(run: &RenderedTextRun, meta: &FrameInspectMeta) -> bool {
    meta.entries.iter().any(|entry| {
        (is_user_content_widget(&entry.widget_id) || entry.role == "gridcell" || entry.role == "textbox")
            && entry.clipped_rect.expand(2.0).intersects(run.text_rect)
    })
}

/// Audit a single frame's rendered [`RenderedTextRun`]s and return any untranslated strings.
fn find_untranslated_runs(runs: &[RenderedTextRun], meta: &FrameInspectMeta, allowlist: &AuditAllowlist) -> Vec<String> {
    let mut leaks = Vec::new();
    for run in runs {
        let text = run.full_text.trim();
        if text.is_empty() || text.starts_with("egui PERF WARNING:") {
            continue;
        }
        if !has_unmarked_english_words(text) {
            continue;
        }
        if is_run_in_user_content(run, meta) {
            continue;
        }
        if allowlist.allows(text) {
            continue;
        }
        leaks.push(text.to_owned());
    }
    leaks
}

fn render_pseudo_shell_frame(ctx: &egui::Context, app: &UiApp, views: &mut EguiShellViewState) -> (Vec<RenderedTextRun>, FrameInspectMeta) {
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0));
    let mut last_runs = Vec::new();
    let mut last_meta = FrameInspectMeta::default();
    for pass in 0..3 {
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let raw = egui::RawInput { screen_rect: Some(screen_rect), time: Some(1.0 + f64::from(pass) * 0.1), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_egui_shell_frame(ui, app, views, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        last_runs = extract_rendered_text_runs(&out.shapes);
        last_meta = meta;
    }
    (last_runs, last_meta)
}

#[test]
fn negative_audit_catches_injected_untranslated_english_label() {
    // 1. Unit-level verification of `strip_pseudo_markers` on complete, nested, and wrapped runs.
    assert_eq!(strip_pseudo_markers("⟦File⟧"), "");
    assert_eq!(strip_pseudo_markers("⟦Data"), "");
    assert_eq!(strip_pseudo_markers("Labels⟧"), "");
    assert_eq!(strip_pseudo_markers("⟦Outer ⟦Inner⟧⟧"), "");
    assert_eq!(strip_pseudo_markers("⟦Translated⟧ Bare English"), " Bare English");
    assert!(!has_unmarked_english_words("⟦File⟧"));
    assert!(!has_unmarked_english_words("Labels⟧"));
    assert!(has_unmarked_english_words("Untranslated Demo"));
    assert!(has_unmarked_english_words("⟦Title⟧ Untranslated Demo"));

    // 2. Rendered-frame negative proof: an injected bare English `ui.label("Untranslated Demo")`
    //    MUST be caught, while a properly pseudo-localized `ui.label(tr("pseudo", "menu.file"))`
    //    passes cleanly.
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let app = UiApp::new();
    let allowlist = AuditAllowlist::from_app(&app);
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 300.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.label(tr(PSEUDO_LOCALE, "menu.file"));
            ui.label("Untranslated Demo");
        });
    });
    out.textures_delta.clear();
    let runs = extract_rendered_text_runs(&out.shapes);
    let leaks = find_untranslated_runs(&runs, &FrameInspectMeta::default(), &allowlist);
    assert!(leaks.iter().any(|s| s == "Untranslated Demo"), "audit must catch injected untranslated label `Untranslated Demo`, got leaks={leaks:?}");
    assert!(!leaks.iter().any(|s| s.contains("File")), "properly localized `tr(\"pseudo\", \"menu.file\")` must not be flagged, got leaks={leaks:?}");
}

/// Ratchet-only list of pre-existing untranslated UI strings that do not yet have keys in
/// `crates/i18n/locales/catalog.tsv`. Entries may only be removed as those views are localized,
/// never expanded for new UI copy.
const KNOWN_UNTRANSLATED_UI_DEBT: &[&str] = &[
    // `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/palette.rs:130`
    "Blue",
    // `crates/ui-egui/src/egui_shell/trailing_studio/table_selection.rs:604,677,684`
    "Mode",
    "Subcolumns",
    // `crates/ui-egui/src/egui_shell/welcome_hub/gallery/preview.rs:77`
    "Data + Info + Graph",
    // `crates/ui-egui/src/egui_shell/stats_modals/analyze_picker.rs:480,574,646,654`
    "All Data Sets",
    "Columns to analyze",
    "X: Conc  |  Y data sets: 1/1",
];

#[test]
fn rendered_ui_pseudo_locale_untranslated_text_audit() -> TestRes {
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());

    let (mut app, ds_id) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0], &[10.0, 25.0, 40.0, 58.0]);
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-audit", "data_sheet_id": ds_id.as_str(), "title": "Assay Curve" }))?;
    assert_eq!(app.set_locale(PSEUDO_LOCALE), PSEUDO_LOCALE);
    app.host_draws_menu_bar = false;
    app.egui_views.canvas_view.synchronous_raster = true;
    app.sync_views();

    let allowlist = AuditAllowlist::from_app(&app);
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut sweep = |state_name: &str, app: &UiApp, views: &mut EguiShellViewState| {
        let (runs, meta) = render_pseudo_shell_frame(&ctx, app, views);
        assert!(runs.iter().any(|r| r.full_text.contains('⟦')), "state `{state_name}` must render pseudo-localized `⟦…⟧` text runs");
        for leak in find_untranslated_runs(&runs, &meta, &allowlist) {
            found.entry(leak).or_default().push(state_name.to_owned());
        }
    };

    // 1. Home / Welcome view
    {
        app.nav.welcome.open = true;
        app.egui_views.launcher_open = false;
        let mut views = app.egui_views.clone();
        sweep("welcome", &app, &mut views);
    }

    // 2. DataSheet view
    {
        app.nav.welcome.open = false;
        exec(&mut app, "sheet.select", json!({ "sheet_id": ds_id.as_str() }))?;
        app.sync_views();
        let mut views = app.egui_views.clone();
        sweep("datasheet", &app, &mut views);
    }

    // 3. Graph view with Inspector open
    {
        exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-audit" }))?;
        app.egui_views.trailing_collapsed_rail = false;
        app.sync_views();
        let mut views = app.egui_views.clone();
        sweep("graph+inspector", &app, &mut views);
    }

    // 4. Preferences modal
    {
        let mut views = app.egui_views.clone();
        let shortcuts = app.shortcuts.clone();
        views.app_modals.open_preferences(&shortcuts, None);
        sweep("modal:preferences", &app, &mut views);
    }

    // 5. Key modals: About, Command Palette, Analyze Picker, Export Figure, Find in Sheet
    {
        let _ = dispatch_ui_command(&mut app, "app.about", &json!({}))?;
        let mut views = app.egui_views.clone();
        sweep("modal:about", &app, &mut views);
        app.canvas_dialogs.close_dialog();
    }
    {
        let _ = dispatch_ui_command(&mut app, "ui.palette.open", &json!({}))?;
        let mut views = app.egui_views.clone();
        sweep("modal:command_palette", &app, &mut views);
        app.canvas_dialogs.close_dialog();
    }
    {
        exec(&mut app, "sheet.select", json!({ "sheet_id": ds_id.as_str() }))?;
        app.sync_views();
        let _ = dispatch_ui_command(&mut app, "ui.analyze.open", &json!({}))?;
        let mut views = app.egui_views.clone();
        sweep("modal:analyze_picker", &app, &mut views);
        app.canvas_dialogs.close_dialog();
    }
    {
        exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-audit" }))?;
        app.sync_views();
        let _ = dispatch_ui_command(&mut app, "ui.export.figure.open", &json!({}))?;
        let mut views = app.egui_views.clone();
        sweep("modal:export_figure", &app, &mut views);
        app.canvas_dialogs.close_dialog();
    }
    {
        exec(&mut app, "sheet.select", json!({ "sheet_id": ds_id.as_str() }))?;
        app.sync_views();
        let mut views = app.egui_views.clone();
        views.sheet_find.open = true;
        sweep("bar:find_in_sheet", &app, &mut views);
    }

    let debt_set: BTreeSet<&str> = KNOWN_UNTRANSLATED_UI_DEBT.iter().copied().collect();
    let unexpected: BTreeMap<String, Vec<String>> =
        found.iter().filter(|(k, _)| !debt_set.contains(k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    if !unexpected.is_empty() {
        let mut report = String::new();
        for (text, mut states) in unexpected {
            states.sort();
            states.dedup();
            report.push_str(&format!("  {:?} (unmarked={:?})  [{}]\n", text, strip_pseudo_markers(&text), states.join(", ")));
        }
        return Err(format!("pseudo-locale audit found unexpected untranslated rendered UI text:\n{report}"));
    }
    // Ratchet check: fail if a previously-tracked debt item has been fixed so the list shrinks.
    let stale_debt: Vec<&str> = KNOWN_UNTRANSLATED_UI_DEBT.iter().copied().filter(|entry| !found.contains_key(*entry)).collect();
    if !stale_debt.is_empty() {
        return Err(format!("stale KNOWN_UNTRANSLATED_UI_DEBT entries were localized — remove them from the ratchet: {stale_debt:?}"));
    }
    Ok(())
}
