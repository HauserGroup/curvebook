#![forbid(unsafe_code)]

//! Menu and analysis catalog Title Case and eponym en-dash hygiene tests.

use crate::prelude::*;
use curvebook_ui_egui::{CuratedMenuNode, curated_menu_bar};

const FORBIDDEN_ASCII_EPONYMS: &[(&str, &str)] = &[
    ("Kaplan-Meier", "Kaplan\u{2013}Meier"),
    ("Bland-Altman", "Bland\u{2013}Altman"),
    ("Passing-Bablok", "Passing\u{2013}Bablok"),
    ("Brown-Forsythe", "Brown\u{2013}Forsythe"),
    ("Cochran-Mantel-Haenszel", "Cochran\u{2013}Mantel\u{2013}Haenszel"),
    ("Mantel-Haenszel", "Mantel\u{2013}Haenszel"),
    ("Lineweaver-Burk", "Lineweaver\u{2013}Burk"),
    ("Holm-Bonferroni", "Holm\u{2013}Bonferroni"),
    ("Holm-Sidak", "Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k"),
    ("Holm-\u{0160}\u{00ed}d\u{00e1}k", "Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k"),
    ("Games-Howell", "Games\u{2013}Howell"),
    ("Newman-Keuls", "Newman\u{2013}Keuls"),
    ("Kruskal-Wallis", "Kruskal\u{2013}Wallis"),
    ("Kenward-Roger", "Kenward\u{2013}Roger"),
    ("Geisser-Greenhouse", "Greenhouse\u{2013}Geisser"),
    ("Geisser\u{2013}Greenhouse", "Greenhouse\u{2013}Geisser"),
    ("Greenhouse-Geisser", "Greenhouse\u{2013}Geisser"),
    ("Cox-Snell", "Cox\u{2013}Snell"),
];

const TITLE_CASE_MINOR_WORDS: &[&str] =
    &["a", "an", "and", "as", "at", "by", "for", "from", "in", "of", "on", "or", "per", "the", "to", "vs", "vs.", "with"];

fn validate_title_case_and_eponyms(source: &str, label: &str) -> Result<(), String> {
    let lower = label.to_lowercase();
    for &(bad, good) in FORBIDDEN_ASCII_EPONYMS {
        if label.contains(bad) || lower.contains(&bad.to_lowercase()) {
            return Err(format!("eponym en-dash violation in {source} (`{label}`): use `{good}` instead of `{bad}`"));
        }
    }

    let tokens: Vec<&str> = label.split_whitespace().collect();
    for (idx, &raw_token) in tokens.iter().enumerate() {
        let prev_token = idx.checked_sub(1).and_then(|i| tokens.get(i)).copied().unwrap_or("");
        let clean = raw_token.trim_start_matches(['(', '[', '"', '\'']).trim_end_matches([')', ']', ',', ':', ';', '"', '\'', '\u{2026}']);
        if clean.is_empty()
            || clean.starts_with('.')
            || clean.chars().next().is_some_and(|c| c.is_ascii_digit())
            || !clean.chars().any(char::is_alphabetic)
        {
            continue;
        }
        // Allow lowercase "file" / "files" immediately after a file extension (e.g. ".pzfx file", ".prism files").
        if matches!(clean, "file" | "files") && prev_token.trim_start_matches(['(', '[']).starts_with('.') {
            continue;
        }
        let at_phrase_start = idx == 0 || raw_token.starts_with('(') || prev_token == "/" || prev_token.ends_with(':');
        if !at_phrase_start && TITLE_CASE_MINOR_WORDS.contains(&clean) {
            continue;
        }
        let segments: Vec<&str> = clean.split(['-', '\u{2013}', '/']).collect();
        for (seg_idx, &seg) in segments.iter().enumerate() {
            if seg.is_empty() || seg.chars().next().is_some_and(|c| c.is_ascii_digit()) || !seg.chars().any(char::is_alphabetic) {
                continue;
            }
            if seg_idx == 0 {
                let next_seg = segments.get(1).copied().unwrap_or("");
                if (seg == "t" && matches!(next_seg, "Test" | "Tests")) || (seg == "p" && matches!(next_seg, "Value" | "Values")) {
                    continue;
                }
            } else if TITLE_CASE_MINOR_WORDS.contains(&seg) {
                continue;
            }
            if let Some(first_alpha) = seg.chars().find(|c| c.is_alphabetic())
                && !first_alpha.is_uppercase()
            {
                return Err(format!("Title Case violation in {source} (`{label}`): token `{raw_token}` (segment `{seg}`) must be capitalized"));
            }
        }
    }
    Ok(())
}

fn check_menu_title_case(nodes: &[CuratedMenuNode], path: &str, errors: &mut Vec<String>) {
    for node in nodes {
        match node {
            CuratedMenuNode::Separator => {}
            CuratedMenuNode::SectionHeader(title) => {
                if let Err(err) = validate_title_case_and_eponyms(&format!("section header at `{path}`"), title) {
                    errors.push(err);
                }
            }
            CuratedMenuNode::Action(tip) => {
                if let Err(err) = validate_title_case_and_eponyms(&format!("menu `{}` at `{path}`", tip.command_id), &tip.localized_label) {
                    errors.push(err);
                }
            }
            CuratedMenuNode::Submenu { id, title, children, .. } => {
                if let Err(err) = validate_title_case_and_eponyms(&format!("submenu `{id}` at `{path}`"), title) {
                    errors.push(err);
                }
                check_menu_title_case(children, &format!("{path}/{id}"), errors);
            }
        }
    }
}

#[test]
fn title_case_and_eponym_en_dash_hygiene() -> Result<(), String> {
    let mut errors = Vec::new();

    let mut app = UiApp::new();
    app.locale = "en".to_owned();
    app.host_draws_menu_bar = false;
    for sec in curated_menu_bar(&app) {
        if let Err(err) = validate_title_case_and_eponyms(&format!("top-level menu `{}`", sec.menu_key), sec.title) {
            errors.push(err);
        }
        check_menu_title_case(&sec.nodes, sec.menu_key, &mut errors);
    }

    for item in ANALYSIS_CATALOG {
        if let Err(err) = validate_title_case_and_eponyms(&format!("ANALYSIS_CATALOG `{}`", item.id), item.label) {
            errors.push(err);
        }
    }

    if !errors.is_empty() {
        return Err(format!("label hygiene violations ({}):\n{}", errors.len(), errors.join("\n")));
    }
    Ok(())
}

#[test]
fn i6_ellipsis_toggle_eponym_and_palette_verbatim_labels() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::command_palette::filter_palette_commands;
    use curvebook_ui_egui::menus::{UI_COMMANDS, command_needs_more_input};

    let mut app = UiApp::new();
    app.locale = "en".to_owned();
    app.host_draws_menu_bar = false;

    let mut menu_labels = std::collections::HashMap::new();
    let mut errors = Vec::new();
    for sec in curated_menu_bar(&app) {
        for tip in sec.flat_actions() {
            menu_labels.entry(tip.command_id).or_insert_with(|| tip.localized_label.clone());
            if tip.localized_label.starts_with("Toggle ") {
                errors.push(format!("I6.7: menu `{}` still starts with `Toggle `: `{}`", tip.command_id, tip.localized_label));
            }
            if tip.localized_label.ends_with("...") {
                errors.push(format!("I6.3: menu `{}` uses ASCII `...`: `{}`", tip.command_id, tip.localized_label));
            }
            let wants_ellipsis = command_needs_more_input(tip.command_id);
            let has_ellipsis = tip.localized_label.ends_with('\u{2026}');
            if wants_ellipsis != has_ellipsis {
                errors.push(format!(
                    "I6.3: menu `{}` (`{}`) ellipsis mismatch: needs_more_input={wants_ellipsis}, has_ellipsis={has_ellipsis}",
                    tip.command_id, tip.localized_label
                ));
            }
        }
    }

    for spec in UI_COMMANDS {
        if spec.label.starts_with("Toggle ") {
            errors.push(format!("I6.7: UI_COMMANDS `{}` still starts with `Toggle `: `{}`", spec.id, spec.label));
        }
    }

    let palette_rows = filter_palette_commands(&app, "", 512);
    assert!(!palette_rows.is_empty(), "command palette must surface commands");
    for row in &palette_rows {
        if let Some(menu_label) = menu_labels.get(row.id)
            && row.label != menu_label.as_ref()
        {
            errors.push(format!("I6.1: command palette `{}` label `{}` does not match menu label `{menu_label}` verbatim", row.id, row.label));
        }
    }

    let well_id_label = app.tr("plate.match_wells.by_id");
    if well_id_label.contains('\u{2026}') || well_id_label.contains("...") {
        errors.push(format!("I6.3: `plate.match_wells.by_id` must not use ellipsis as example marker: `{well_id_label}`"));
    }

    let gg_label = app.tr("stat_params.fac.sphericity.gg");
    if !gg_label.contains("Greenhouse\u{2013}Geisser") {
        errors.push(format!("I6.5: `stat_params.fac.sphericity.gg` must use Greenhouse–Geisser: `{gg_label}`"));
    }

    if !errors.is_empty() {
        return Err(format!("I6 label/ellipsis violations ({}):\n{}", errors.len(), errors.join("\n")));
    }
    Ok(())
}

#[test]
fn issue_390_catalog_tsv_field_labels_have_no_trailing_colons() -> Result<(), String> {
    // Only full prose sentences introducing a following list/error message may end with a colon.
    const ALLOWED_PROSE_COLON_KEYS: &[&str] = &[
        "export.archive.dropped_heading",
        "export.csv.existing_body",
        "export.pzfx.dropped_heading",
        "gallery.layout_limit_placed",
        "welcome.sample.load_failed",
    ];
    let catalog = include_str!("../../../i18n/locales/catalog.tsv");
    let mut violations = Vec::new();
    for (line_no, line) in catalog.lines().enumerate().skip(1) {
        let mut cols = line.split('\t');
        let Some(key) = cols.next() else {
            continue;
        };
        if ALLOWED_PROSE_COLON_KEYS.contains(&key) {
            continue;
        }
        for (col_idx, val) in cols.enumerate() {
            let trimmed = val.trim();
            if trimmed.ends_with(':') || trimmed.ends_with('：') {
                violations.push(format!("line {} `{key}` col[{col_idx}] ends with colon: `{trimmed}`", line_no + 1));
            }
        }
    }
    if !violations.is_empty() {
        return Err(format!("catalog.tsv trailing-colon violations ({}):\n{}", violations.len(), violations.join("\n")));
    }
    Ok(())
}

#[test]
fn linked_sheets_rename_locales_aliases_and_disambiguation() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::command_palette::filter_palette_commands;
    use curvebook_ui_egui::i18n::{LOCALES, tr};
    use curvebook_ui_egui::menus::command_aliases;

    // 1. Canonical English labels for the renamed Linked sheets surfaces.
    assert_eq!(tr("en", "nav.family"), "Linked sheets");
    assert_eq!(tr("en", "menu.family"), "Linked Sheets");
    assert_eq!(tr("en", "menu.family.show_family_pane"), "Show Linked Sheets");
    assert_eq!(tr("en", "menu.view.family_pane"), "Linked Sheets");
    assert_eq!(tr("en", "cmd.ui.family.toggle"), "Linked Sheets");
    assert_eq!(tr("en", "cmd.ui.family.selectInNavigator"), "Select Linked Sheets in Navigator");
    assert_eq!(tr("en", "cmd.sheet.duplicateFamily"), "Duplicate with Linked Sheets");

    // 2. Zero stale "Family" translations across all 17 locales for every renamed key.
    const RENAMED_KEYS: &[&str] = &[
        "nav.family",
        "menu.family",
        "menu.family.show_family_pane",
        "menu.view.family_pane",
        "cmd.ui.family.toggle",
        "cmd.ui.family.selectInNavigator",
        "cmd.sheet.duplicateFamily",
        "cmd_desc.sheet.delete",
        "cmd_desc.sheet.select",
        "cmd_desc.ui.family.selectInNavigator",
        "cmd_desc.ui.family.toggle",
        "gallery.filter.current_family",
    ];
    const STALE_FAMILY_TOKENS: &[&str] = &[
        "family",
        "familie",
        "famille",
        "família",
        "familia",
        "famiglia",
        "ファミリー",
        "패밀리",
        "关联族",
        "關聯群組",
        "关联家族",
        "rodzin",
        "семейств",
        "aile",
        "عائل",
        "משפח",
    ];
    for &loc in LOCALES {
        for &key in RENAMED_KEYS {
            let val = tr(loc, key);
            assert!(!val.trim().is_empty(), "empty translation for ({loc}, {key})");
            let lower = val.to_lowercase();
            for &stale in STALE_FAMILY_TOKENS {
                assert!(!lower.contains(stale), "stale family token `{stale}` in ({loc}, {key}) = `{val}`");
            }
        }
    }

    // 3. Command IDs, shortcut, and "family" search aliases stay intact.
    let app = ShellFixture::rich_workspace_app();
    assert_eq!(app.shortcuts.active_combo("ui.family.toggle"), Some("Cmd+Shift+L"));
    for cid in ["ui.family.toggle", "ui.family.selectInNavigator", "ui.family.goToSource", "ui.family.goToDownstream", "sheet.duplicateFamily"] {
        assert!(command_aliases(cid).contains(&"family"), "`{cid}` must retain `family` search alias");
    }
    let family_hits: Vec<&str> = filter_palette_commands(&app, "family", 64).into_iter().map(|r| r.id).collect();
    for expected in ["ui.family.toggle", "ui.family.selectInNavigator", "sheet.duplicateFamily"] {
        assert!(family_hits.contains(&expected), "command palette query `family` missing `{expected}`; hits={family_hits:?}");
    }

    // 4. Linked-data disambiguation: tooltips and badges clearly say "linked data".
    for key in [
        "status.link.linked_sheet",
        "status.link.linked_source",
        "w5.grid_core.linked_badge",
        "w5.grid_core.linked_read_only_prompt",
        "linked_region.prompt.external",
    ] {
        let val = tr("en", key).to_lowercase();
        assert!(val.contains("linked data"), "`{key}` should disambiguate as linked data, got `{val}`");
    }
    Ok(())
}

#[test]
fn linked_sheets_narrow_menu_bar_fit_and_accesskit() -> Result<(), String> {
    let app = ShellFixture::rich_workspace_app();
    let shot_dir = std::env::var_os("CB_CAPTURE_LINKED_SHEETS_NAMES_DIR").map(std::path::PathBuf::from);
    let cases = [
        ("en", 1280.0_f64, 800.0_f64, "Linked Sheets", "Linked sheets", true),
        ("en", 800.0_f64, 600.0_f64, "Linked Sheets", "Linked sheets", false),
        ("de", 1280.0_f64, 800.0_f64, "Verknüpfte Blätter", "Verknüpfte Blätter", true),
        ("de", 1024.0_f64, 700.0_f64, "Verknüpfte Blätter", "Verknüpfte Blätter", false),
    ];
    for (loc, w, h, expected_menu, expected_pane, capture_shot) in cases {
        let mut case_app = app.clone();
        case_app.host_draws_menu_bar = false;
        case_app.family_open = true;
        case_app.nav.navigator_open = true;
        let driver = ShellFixture::driver_for_locale(case_app, loc, 1.0, w, h);
        let meta = driver.frame_meta();
        assert!(
            meta.find_by_widget_id("menu.bar.overflow").is_none(),
            "[{loc} {w}x{h}] in-window menu bar unexpectedly overflowed into `menu.bar.overflow`"
        );
        for menu_key in [
            "menu.file",
            "menu.edit",
            "menu.view",
            "menu.insert",
            "menu.analyze",
            "menu.change",
            "menu.arrange",
            "menu.family",
            "menu.window",
            "menu.help",
        ] {
            let entry = meta.find_by_widget_id(menu_key).ok_or_else(|| format!("[{loc} {w}x{h}] missing `{menu_key}`"))?;
            assert!(!entry.ellipsized, "[{loc} {w}x{h}] top-level menu `{menu_key}` (`{}`) was clipped/ellipsized", entry.label);
        }
        let fam_menu = meta.find_by_widget_id("menu.family").ok_or("missing menu.family")?;
        assert_eq!(fam_menu.label, expected_menu, "[{loc} {w}x{h}] menu.family title mismatch");

        let pane_hdr = meta.find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
        assert!(pane_hdr.label.contains(expected_pane), "[{loc} {w}x{h}] family.header.toggle label `{}` missing `{expected_pane}`", pane_hdr.label);
        let splitter = meta.find_by_widget_id("nav.splitter").ok_or("missing nav.splitter")?;
        assert_eq!(splitter.label, "Navigator / Linked sheets split", "[{loc} {w}x{h}] nav.splitter label mismatch");

        if capture_shot {
            let ak_tree = driver.accesskit_tree().ok_or_else(|| format!("[{loc}] missing AccessKit tree"))?;
            let ak_labels: Vec<&str> = ak_tree.nodes.iter().filter_map(|(_, n)| n.label()).collect();
            assert!(ak_labels.contains(&expected_menu), "[{loc}] AccessKit tree missing menu label `{expected_menu}`");
            assert!(ak_labels.iter().any(|l| l.contains(expected_pane)), "[{loc}] AccessKit tree missing pane header `{expected_pane}`");
            assert!(
                ak_labels.contains(&"Navigator / Linked sheets split"),
                "[{loc}] AccessKit tree missing splitter label `Navigator / Linked sheets split`"
            );

            let mut cap_app = driver.state().app.clone();
            cap_app.host_draws_menu_bar = false;
            cap_app.family_open = true;
            cap_app.nav.navigator_open = true;
            cap_app.locale = loc.to_owned();
            cap_app.sync_views();
            let snap = inspect_ui_tree(&cap_app, None, true);
            assert!(
                snap.menus.as_ref().is_some_and(|ms| ms.iter().any(|m| m.menu_key == "menu.family" && m.title == expected_menu)),
                "[{loc}] ui.inspect menus missing `menu.family` == `{expected_menu}`"
            );
            if let Some(ref out_dir) = shot_dir {
                std::fs::create_dir_all(out_dir).map_err(|e| format!("create shot dir: {e}"))?;
                let spec = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
                let (png, _, _) = cap_app
                    .render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)
                    .map_err(|e| format!("screenshot `{loc}` failed: {e}"))?;
                std::fs::write(out_dir.join(format!("linked-sheets-names-{loc}-1280x800.png")), png)
                    .map_err(|e| format!("write png `{loc}`: {e}"))?;
            }
        }
    }
    Ok(())
}

#[test]
fn anova_and_survival_result_tab_titles_satisfy_i6_2_and_i6_5() -> Result<(), String> {
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod};

    let mut session = Session::new();

    // 1. Column table for One-Way ANOVA variants (Welch+Games-Howell, Ordinary+Tukey, Kruskal-Wallis+Dunn, Friedman).
    let col_id = SheetId::new("col-titles");
    session
        .execute("sheet.createData", json!({ "sheet_id": "col-titles", "title": "ANOVA Titles", "kind": "column", "cols": 3, "rows": 6 }))
        .map_err(|e| e.to_string())?;
    for (c, vals) in
        [[10.0, 11.0, 12.0, 13.0, 14.0, 15.0], [20.0, 21.0, 22.0, 23.0, 24.0, 25.0], [31.0, 33.0, 35.0, 37.0, 39.0, 41.0]].into_iter().enumerate()
    {
        for (r, v) in vals.into_iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "col-titles", "col": c, "row": r, "value": v })).map_err(|e| e.to_string())?;
        }
    }

    let mut checked_sheets: Vec<(&str, Vec<String>)> = Vec::new();
    let run_anova = |sess: &mut Session, id: &str, spec: OneWayAnovaSpec| -> Result<Vec<String>, String> {
        let kind = serde_json::to_value(AnalysisKind::OneWayAnova(spec)).map_err(|e| e.to_string())?;
        sess.execute("analysis.run", json!({ "sheet_id": id, "source_sheet_id": col_id.as_str(), "kind": kind })).map_err(|e| e.to_string())?;
        let rs = sess.document().result_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing {id}"))?;
        Ok(rs.tabs.iter().map(|t| t.title.clone()).collect())
    };

    let welch_tabs = run_anova(
        &mut session,
        "res-welch",
        OneWayAnovaSpec {
            method: OneWayMethod::WelchAnova,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..Default::default() },
            ..Default::default()
        },
    )?;
    // Option A (#667): omnibus eta²/omega² Effect Sizes tab is omitted under Welch's ANOVA.
    assert!(!welch_tabs.iter().any(|t| t == "Effect Sizes"), "unexpected `Effect Sizes` tab under Welch ANOVA: {welch_tabs:?}");
    assert!(welch_tabs.iter().any(|t| t == "Test for Homogeneity of Variances"), "got {welch_tabs:?}");
    assert!(welch_tabs.iter().any(|t| t == "Multiple Comparisons (Games\u{2013}Howell)"), "got {welch_tabs:?}");
    checked_sheets.push(("welch_anova", welch_tabs));

    checked_sheets.push((
        "ordinary_anova",
        run_anova(
            &mut session,
            "res-ord",
            OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            },
        )?,
    ));
    checked_sheets.push((
        "kruskal_wallis",
        run_anova(
            &mut session,
            "res-kw",
            OneWayAnovaSpec {
                method: OneWayMethod::KruskalWallis,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, ..Default::default() },
                ..Default::default()
            },
        )?,
    ));
    checked_sheets.push((
        "friedman",
        run_anova(
            &mut session,
            "res-fr",
            OneWayAnovaSpec {
                method: OneWayMethod::Friedman,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, ..Default::default() },
                ..Default::default()
            },
        )?,
    ));

    // 2. Survival table for Kaplan–Meier (2 cohorts with curve comparison & hazard ratio).
    session
        .execute("sheet.createData", json!({ "sheet_id": "surv-titles", "title": "Survival Titles", "kind": "survival", "cols": 2, "rows": 8 }))
        .map_err(|e| e.to_string())?;
    let km_rows: [(f64, Option<f64>, Option<f64>); 8] = [
        (2.0, Some(1.0), None),
        (4.0, Some(1.0), None),
        (6.0, Some(0.0), None),
        (8.0, Some(1.0), None),
        (5.0, None, Some(1.0)),
        (10.0, None, Some(0.0)),
        (14.0, None, Some(1.0)),
        (18.0, None, Some(1.0)),
    ];
    for (r, (t, a, b)) in km_rows.into_iter().enumerate() {
        session.execute("table.setXCells", json!({ "sheet_id": "surv-titles", "row": r, "value": t })).map_err(|e| e.to_string())?;
        if let Some(v) = a {
            session.execute("table.setCell", json!({ "sheet_id": "surv-titles", "col": 0, "row": r, "value": v })).map_err(|e| e.to_string())?;
        }
        if let Some(v) = b {
            session.execute("table.setCell", json!({ "sheet_id": "surv-titles", "col": 1, "row": r, "value": v })).map_err(|e| e.to_string())?;
        }
    }
    session
        .execute("analysis.run", json!({ "sheet_id": "res-km", "source_sheet_id": "surv-titles", "kind": "survival" }))
        .map_err(|e| e.to_string())?;
    let km_tabs: Vec<String> =
        session.document().result_sheet(&SheetId::new("res-km")).ok_or("missing res-km")?.tabs.iter().map(|t| t.title.clone()).collect();
    assert!(km_tabs.iter().any(|t| t == "Kaplan\u{2013}Meier Cohort Summary"), "got {km_tabs:?}");
    assert!(km_tabs.iter().any(|t| t == "Survival Schedule & Number at Risk"), "got {km_tabs:?}");
    assert!(km_tabs.iter().any(|t| t == "Comparison of Survival Curves"), "got {km_tabs:?}");
    assert!(km_tabs.iter().any(|t| t == "Hazard Ratio"), "got {km_tabs:?}");
    checked_sheets.push(("kaplan_meier", km_tabs));

    let mut errors = Vec::new();
    for (sheet_kind, titles) in checked_sheets {
        for title in titles {
            if let Err(err) = validate_title_case_and_eponyms(&format!("result tab in `{sheet_kind}`"), &title) {
                errors.push(err);
            }
        }
    }
    if !errors.is_empty() {
        return Err(format!("ANOVA/Survival tab title hygiene violations ({}):\n{}", errors.len(), errors.join("\n")));
    }
    Ok(())
}
