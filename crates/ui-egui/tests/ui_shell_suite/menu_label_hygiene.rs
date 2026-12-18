#![forbid(unsafe_code)]

//! Menu and analysis catalog Title Case and eponym en-dash hygiene tests.

use curvebook_ui_egui::dialogs_canvas::ANALYSIS_CATALOG;
use curvebook_ui_egui::{CuratedMenuNode, UiApp, curated_menu_bar};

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
