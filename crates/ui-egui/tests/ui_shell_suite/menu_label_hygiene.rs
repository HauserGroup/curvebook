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
    ("Geisser-Greenhouse", "Geisser\u{2013}Greenhouse"),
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
        let clean = raw_token.trim_start_matches(['(', '[', '"', '\'']).trim_end_matches([')', ']', ',', ':', ';', '"', '\'']);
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
            CuratedMenuNode::Action(tip) => {
                if let Err(err) = validate_title_case_and_eponyms(&format!("menu `{}` at `{path}`", tip.command_id), tip.localized_label) {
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
