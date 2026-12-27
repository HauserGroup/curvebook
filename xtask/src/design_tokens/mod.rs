//! `cargo xtask design-tokens`: ratcheting gate on raw colour constructors and raw size pairs
//! inside `crates/ui-egui/src/` (`docs/design-language.md` §11) plus `R20.16` popup sizing parity.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use crate::rust_lex::{
    CfgTestSubmoduleCache, RustLexer, Tok, TokKind, blank_comments_and_literals, find_fn_body_braces, find_matching_delim, is_ident_byte,
    mask_cfg_test_items, split_top_level_delim, strip_trailing_as_cast, tokenize_blanked_code, unwrap_outer_parens,
};
use crate::scan_util::{line_of, words_has};

pub const MAX_RAW_COLORS: usize = 52;
pub const MAX_RAW_SIZE_PAIRS: usize = 169;
pub const MAX_CHART_STYLE_LITERALS: usize = 27;
pub const MAX_RAW_HOVER_TOOLTIPS: usize = 0;

const UI_SRC_PREFIX: &str = "crates/ui-egui/src/";
const UI_KIT_SRC_PREFIX: &str = "crates/ui-kit/src/";
const CHART_SRC_PREFIX: &str = "crates/chart/src/";
const CHART_CORE_SRC_PREFIX: &str = "crates/chart-core/src/";
const CHART_EXEMPT_FILES: &str = "";
const TOKENS_MOD_REL: &str = "crates/ui-kit/src/tokens.rs";
const TOOLTIPS_MOD_REL: &str = "crates/ui-kit/src/widgets/tooltips.rs";
const UI_KIT_DIR_PREFIX: &str = "crates/ui-kit/src/widgets/";
const EXEMPT_MARKER: &str = concat!("design-token-", "exempt:");
const BARE_EXEMPT_MARKER: &str = concat!("design-token-", "exempt");
const POPUP_EXEMPT_MARKER: &str = concat!("popup-size-", "exempt:");
const BARE_POPUP_EXEMPT_MARKER: &str = concat!("popup-size-", "exempt");
const BLUE_EXEMPT_MARKER: &str = concat!("blue-text-", "exempt:");
const BARE_BLUE_EXEMPT_MARKER: &str = concat!("blue-text-", "exempt");
const POPUP_PRIMITIVE_FILES: &str = "crates/ui-kit/src/widgets/action_menu.rs";
const EXEMPT_FILES: &str = "crates/ui-kit/src/theme.rs crates/ui-egui/src/egui_shell/brand.rs";
const COLOR32_CTORS: &str = "from_rgb from_rgba_unmultiplied from_rgba_premultiplied from_gray from_black_alpha from_white_alpha from_rgb_additive from_rgba_unmultiplied_const from_hex";
const COLOR32_CONSTS: &str = "WHITE BLACK RED GREEN BLUE YELLOW CYAN MAGENTA GRAY LIGHT_GRAY DARK_GRAY LIGHT_RED DARK_RED LIGHT_GREEN DARK_GREEN LIGHT_BLUE DARK_BLUE LIGHT_YELLOW GOLD BROWN KHAKI ORANGE PURPLE PLACEHOLDER";
const RGBA8_CTORS: &str = "rgb rgba";
const VEC2_CTORS: &str = "new splat";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignTokenScanReport {
    pub raw_colors: usize,
    pub raw_size_pairs: usize,
    pub tokens_mod_raw_colors: usize,
    pub per_file_colors: BTreeMap<String, usize>,
    pub per_file_sizes: BTreeMap<String, usize>,
    pub raw_font_sizes: Vec<String>,
    pub invalid_exemptions: Vec<String>,
    pub stale_exemptions: Vec<String>,
    pub unconstrained_area_popups: Vec<String>,
    pub invalid_popup_exemptions: Vec<String>,
    pub stale_popup_exemptions: Vec<String>,
    pub unauthorized_blue_text: Vec<String>,
    pub invalid_blue_exemptions: Vec<String>,
    pub stale_blue_exemptions: Vec<String>,
    pub raw_singleline_text_edits: Vec<String>,
    pub chart_style_literals: usize,
    pub per_file_chart_literals: BTreeMap<String, usize>,
    pub raw_hover_tooltips: usize,
    pub per_file_hover_tooltips: BTreeMap<String, usize>,
    pub stale_whole_file_exemptions: Vec<String>,
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let verbose = match args {
        [] => false,
        [flag] if flag == "--verbose" => true,
        _ => return Err(String::from("usage: cargo xtask design-tokens [--verbose]")),
    };
    let mut cfg_test_cache = CfgTestSubmoduleCache::default();
    let mut sources = Vec::new();
    for rel in crate::repo_files(root)? {
        if (rel.starts_with(UI_SRC_PREFIX)
            || rel.starts_with(UI_KIT_SRC_PREFIX)
            || rel.starts_with(CHART_SRC_PREFIX)
            || rel.starts_with(CHART_CORE_SRC_PREFIX))
            && rel.ends_with(".rs")
            && !cfg_test_cache.is_cfg_test_only_submodule(root, &rel)
        {
            sources.push((rel.clone(), fs::read_to_string(root.join(&rel)).map_err(|e| format!("read {rel}: {e}"))?));
        }
    }
    let mut report = scan_sources(&sources);
    check_stale_whole_file_exemptions(&sources, &mut report.stale_whole_file_exemptions);
    if verbose {
        report.per_file_colors.iter().for_each(|(f, n)| println!("  raw-color  {n:>4}  {f}"));
        report.per_file_sizes.iter().for_each(|(f, n)| println!("  raw-size   {n:>4}  {f}"));
        report.per_file_chart_literals.iter().for_each(|(f, n)| println!("  chart-lit  {n:>4}  {f}"));
        report.per_file_hover_tooltips.iter().for_each(|(f, n)| println!("  raw-tip    {n:>4}  {f}"));
    }
    enforce_ceilings(&report, MAX_RAW_COLORS, MAX_RAW_SIZE_PAIRS)?;
    println!(
        "design-tokens: OK (raw_colors={}/{MAX_RAW_COLORS}, raw_size_pairs={}/{MAX_RAW_SIZE_PAIRS}, chart_style_literals={}/{MAX_CHART_STYLE_LITERALS}, raw_hover_tooltips={}/{MAX_RAW_HOVER_TOOLTIPS}, raw_font_sizes=0, tokens_mod_raw_colors=0, unconstrained_area_popups=0, unauthorized_blue_text=0, raw_singleline_text_edits=0)",
        report.raw_colors, report.raw_size_pairs, report.chart_style_literals, report.raw_hover_tooltips
    );
    Ok(())
}

#[must_use]
pub fn scan_sources(sources: &[(String, String)]) -> DesignTokenScanReport {
    let mut report = DesignTokenScanReport::default();
    for (rel, content) in sources {
        if words_has(EXEMPT_FILES, rel) {
            continue;
        }
        let blanked = blank_comments_and_literals(content);
        let (mut prod_bytes, mut raw_bytes) = (blanked.as_bytes().to_vec(), content.as_bytes().to_vec());
        mask_cfg_test_items(blanked.as_bytes(), &mut [&mut prod_bytes, &mut raw_bytes]);
        let prod_code = String::from_utf8(prod_bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let raw_prod = String::from_utf8(raw_bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let [mut exempt_lines, mut popup_exempt_lines, mut blue_exempt_lines] = collect_all_exemption_lines(
            rel,
            &raw_prod,
            &mut [&mut report.invalid_exemptions, &mut report.invalid_popup_exemptions, &mut report.invalid_blue_exemptions],
        );
        let line_starts: Vec<usize> =
            std::iter::once(0).chain(prod_code.as_bytes().iter().enumerate().filter_map(|(i, &b)| (b == b'\n').then_some(i + 1))).collect();
        let toks = tokenize_blanked_code(&prod_code);
        if rel.starts_with(CHART_SRC_PREFIX) || rel.starts_with(CHART_CORE_SRC_PREFIX) {
            if !words_has(CHART_EXEMPT_FILES, rel) {
                let n = count_chart_style_literals(&prod_code, &toks, &line_starts, &mut exempt_lines);
                if n > 0 {
                    report.chart_style_literals += n;
                    report.per_file_chart_literals.insert(rel.clone(), n);
                }
            }
        } else {
            let (file_colors, tokens_mod_colors) =
                count_color_calls(&prod_code, &raw_prod, &toks, &line_starts, &mut exempt_lines, rel == TOKENS_MOD_REL);
            let file_sizes = count_raw_size_calls(&prod_code, &toks, &line_starts, &mut exempt_lines);
            find_raw_font_sizes(rel, &prod_code, &toks, &line_starts, &mut exempt_lines, &mut report.raw_font_sizes);
            if !words_has(POPUP_PRIMITIVE_FILES, rel) {
                find_unconstrained_area_popups(rel, &prod_code, &toks, &line_starts, &mut popup_exempt_lines, &mut report.unconstrained_area_popups);
            }
            let in_ui_kit = rel.starts_with(UI_KIT_DIR_PREFIX);
            let link_button_span = in_ui_kit.then(|| find_fn_span(&prod_code, &toks, "link_button")).flatten();
            find_unauthorized_blue_text(
                rel,
                &prod_code,
                &toks,
                &line_starts,
                &mut blue_exempt_lines,
                link_button_span,
                &mut report.unauthorized_blue_text,
            );
            if !in_ui_kit {
                find_raw_singleline_text_edits(rel, &toks, &line_starts, &mut report.raw_singleline_text_edits);
            }
            if rel != TOOLTIPS_MOD_REL {
                let file_tips = count_raw_hover_tooltips(&prod_code, &toks, &line_starts, &mut exempt_lines);
                if file_tips > 0 {
                    report.raw_hover_tooltips += file_tips;
                    report.per_file_hover_tooltips.insert(rel.clone(), file_tips);
                }
            }
            report.tokens_mod_raw_colors += tokens_mod_colors;
            if file_colors > 0 {
                report.raw_colors += file_colors;
                report.per_file_colors.insert(rel.clone(), file_colors);
            }
            if file_sizes > 0 {
                report.raw_size_pairs += file_sizes;
                report.per_file_sizes.insert(rel.clone(), file_sizes);
            }
        }
        for line in exempt_lines.stale_lines() {
            report.stale_exemptions.push(format!("{rel}:{line}: stale `{EXEMPT_MARKER}` comment (no exempted construct on this line); remove it"));
        }
        for line in popup_exempt_lines.stale_lines() {
            report
                .stale_popup_exemptions
                .push(format!("{rel}:{line}: stale `{POPUP_EXEMPT_MARKER}` comment (no exempted popup on this span); remove it"));
        }
        for line in blue_exempt_lines.stale_lines() {
            report
                .stale_blue_exemptions
                .push(format!("{rel}:{line}: stale `{BLUE_EXEMPT_MARKER}` comment (no exempted blue text on this line); remove it"));
        }
    }
    report
}

pub fn enforce_ceilings(report: &DesignTokenScanReport, max_colors: usize, max_sizes: usize) -> Result<(), String> {
    let fmt_map = |m: &BTreeMap<String, usize>| m.iter().map(|(f, n)| format!("  {n:>4}  {f}")).collect::<Vec<_>>().join("\n");
    let mut errors = Vec::new();
    for (label, list) in [
        ("malformed design-token exemption comment(s)", &report.invalid_exemptions),
        ("stale design-token exemption comment(s)", &report.stale_exemptions),
        ("malformed popup-size exemption comment(s)", &report.invalid_popup_exemptions),
        ("stale popup-size exemption comment(s)", &report.stale_popup_exemptions),
        ("malformed blue-text exemption comment(s)", &report.invalid_blue_exemptions),
        ("stale blue-text exemption comment(s)", &report.stale_blue_exemptions),
        ("stale whole-file exemption entry/entries", &report.stale_whole_file_exemptions),
    ] {
        if !list.is_empty() {
            errors.push(format!("{label}:\n  {}", list.join("\n  ")));
        }
    }
    if !report.unconstrained_area_popups.is_empty() {
        errors.push(format!(
            "unconstrained `egui::Area::new` popup anti-pattern(s) detected (R20.16):\n  {}",
            report.unconstrained_area_popups.join("\n  ")
        ));
    }
    if !report.unauthorized_blue_text.is_empty() {
        errors.push(format!(
            "unauthorized blue foreground text outside `ui_kit::link_button` (R20.14):\n  {}",
            report.unauthorized_blue_text.join("\n  ")
        ));
    }
    if report.tokens_mod_raw_colors > 0 {
        errors.push(format!(
            "`{TOKENS_MOD_REL}` contains {} raw colour literal(s); derive `Tokens` colours from `ThemeSeeds` in `crates/ui-kit/src/theme.rs` instead",
            report.tokens_mod_raw_colors
        ));
    }
    if report.raw_colors > max_colors {
        errors.push(format!("raw UI colour count {} exceeds ceiling {max_colors}; use `Tokens` fields (or document canvas math with `// {EXEMPT_MARKER} <reason>`):\n{}", report.raw_colors, fmt_map(&report.per_file_colors)));
    }
    if report.raw_size_pairs > max_sizes {
        errors.push(format!("raw UI size-pair count {} exceeds ceiling {max_sizes}; use `LayoutMetrics` tokens (or document canvas geometry with `// {EXEMPT_MARKER} <reason>`):\n{}", report.raw_size_pairs, fmt_map(&report.per_file_sizes)));
    }
    if !report.raw_font_sizes.is_empty() {
        errors.push(format!(
            "raw UI font-size literal(s) detected (R10.62b V5.1–V5.3); use `LayoutMetrics` font tokens or `section_heading_font_id` (or `// {EXEMPT_MARKER} <reason>`):\n  {}",
            report.raw_font_sizes.join("\n  ")
        ));
    }
    if !report.raw_singleline_text_edits.is_empty() {
        errors.push(format!(
            "raw `egui::TextEdit::singleline` outside `ui_kit::singleline_text_edit` (R29.7 V5.8):\n  {}",
            report.raw_singleline_text_edits.join("\n  ")
        ));
    }
    if report.chart_style_literals > MAX_CHART_STYLE_LITERALS {
        errors.push(format!(
            "raw chart font/stroke literal count {} exceeds ceiling {MAX_CHART_STYLE_LITERALS} (F2.1); read from `ResolvedFigureStyle` (or document with `// {EXEMPT_MARKER} <reason>`):\n{}",
            report.chart_style_literals,
            fmt_map(&report.per_file_chart_literals)
        ));
    }
    if report.raw_hover_tooltips > MAX_RAW_HOVER_TOOLTIPS {
        errors.push(format!(
            "raw hover tooltip count {} exceeds ceiling {MAX_RAW_HOVER_TOOLTIPS}; use `ui_kit::tooltips` helpers (or document with `// {EXEMPT_MARKER} <reason>`):\n{}",
            report.raw_hover_tooltips,
            fmt_map(&report.per_file_hover_tooltips)
        ));
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n\n")) }
}

#[derive(Default)]
struct ExemptSet {
    lines: BTreeSet<usize>,
    used: BTreeSet<usize>,
}

impl ExemptSet {
    fn insert(&mut self, line: usize) {
        self.lines.insert(line);
    }

    fn mark_line(&mut self, line: usize) -> bool {
        if self.lines.contains(&line) {
            self.used.insert(line);
            true
        } else {
            false
        }
    }

    fn mark_line_range(&mut self, start_line: usize, end_line: usize) -> bool {
        let mut matched = false;
        for &line in self.lines.range(start_line..=end_line) {
            self.used.insert(line);
            matched = true;
        }
        matched
    }

    fn mark_span(&mut self, line_starts: &[usize], start_off: usize, end_off: usize) -> bool {
        self.mark_line_range(line_of(line_starts, start_off), line_of(line_starts, end_off))
    }

    fn stale_lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines.difference(&self.used).copied()
    }
}

fn count_raw_hover_tooltips(code: &str, toks: &[Tok<'_>], line_starts: &[usize], exempt_lines: &mut ExemptSet) -> usize {
    let mut count = 0usize;
    for w in toks.windows(3) {
        if let [t0, t1, t2] = w
            && t0.kind == TokKind::Dot
            && matches!(t1.kind, TokKind::Ident("on_hover_text" | "on_disabled_hover_text"))
            && t2.kind == TokKind::LParen
        {
            let end_off = balanced_body(code, t2.start, b'(', b')').map_or(t2.end, |(_, e)| e);
            if !exempt_lines.mark_span(line_starts, t0.start, end_off) {
                count += 1;
            }
        }
    }
    count
}

fn count_chart_style_literals(code: &str, toks: &[Tok<'_>], line_starts: &[usize], exempt: &mut ExemptSet) -> usize {
    let bytes = code.as_bytes();
    let mut count = 0;
    for w in toks.windows(3) {
        if let [t0, t1, t2] = w
            && matches!(t0.kind, TokKind::Ident("font_size_pt" | "stroke_width_pt"))
            && t1.kind == TokKind::Other
            && bytes.get(t1.start) == Some(&b':')
            && bytes.get(t2.start).is_some_and(u8::is_ascii_digit)
        {
            let line = line_of(line_starts, t0.start);
            if !exempt.mark_line(line) {
                count += 1;
            }
        }
    }
    count
}

const EXEMPTION_SPECS: [(&str, &str); 3] =
    [(EXEMPT_MARKER, BARE_EXEMPT_MARKER), (POPUP_EXEMPT_MARKER, BARE_POPUP_EXEMPT_MARKER), (BLUE_EXEMPT_MARKER, BARE_BLUE_EXEMPT_MARKER)];

fn collect_all_exemption_lines(rel: &str, raw_prod: &str, invalid: &mut [&mut Vec<String>; 3]) -> [ExemptSet; 3] {
    let mut exempt = [ExemptSet::default(), ExemptSet::default(), ExemptSet::default()];
    let mut lex = RustLexer::new(raw_prod);
    while !lex.is_eof() {
        if let Some((line_no, text)) = lex.try_read_comment() {
            for ((&(marker, bare_marker), inv), ex) in EXEMPTION_SPECS.iter().zip(invalid.iter_mut()).zip(exempt.iter_mut()) {
                if let Some((_, tail)) = text.split_once(marker) {
                    if tail.trim().is_empty() {
                        inv.push(format!("{rel}:{line_no}: `{marker}` requires a non-empty reason"));
                    } else {
                        ex.insert(line_no);
                    }
                } else if text.contains(bare_marker) {
                    inv.push(format!("{rel}:{line_no}: use `{marker} <reason>` with an explicit justification"));
                }
            }
        } else if lex.try_read_raw_string().is_none() && !lex.try_skip_char_literal() && lex.try_read_quoted_string().is_none() {
            lex.advance_one();
        }
    }
    exempt
}

fn slice_toks_in_range<'a, 'b>(toks: &'b [Tok<'a>], start: usize, end: usize) -> &'b [Tok<'a>] {
    let lo = toks.partition_point(|t| t.start < start);
    let tail = toks.get(lo..).unwrap_or(&[]);
    let rel_hi = tail.partition_point(|t| t.end <= end);
    tail.get(..rel_hi).unwrap_or(&[])
}

fn find_bound_area_var<'a>(code: &str, toks: &[Tok<'a>], i: usize) -> Option<&'a str> {
    let mut stmt_start = i;
    while let Some(prev) = stmt_start.checked_sub(1).and_then(|k| toks.get(k)) {
        if matches!(prev.kind, TokKind::LBrace) || (prev.kind == TokKind::Other && matches!(code.as_bytes().get(prev.start), Some(b';' | b'}'))) {
            break;
        }
        stmt_start -= 1;
    }
    if !matches!(toks.get(stmt_start).map(|t| t.kind), Some(TokKind::Ident("let"))) {
        return None;
    }
    let mut k = stmt_start + 1;
    if matches!(toks.get(k).map(|t| t.kind), Some(TokKind::Ident("mut"))) {
        k += 1;
    }
    match toks.get(k).map(|t| t.kind) {
        Some(TokKind::Ident(name)) if name != "_" => Some(name),
        _ => None,
    }
}

fn find_area_show_span<'a>(code: &'a str, toks: &[Tok<'a>], start_idx: usize, bound_var: Option<&str>) -> Option<(&'a str, usize)> {
    let mut j = start_idx;
    let (mut brace_depth, mut semicolons) = (0usize, 0usize);
    let mut shadowed_at_depth: Option<usize> = None;
    while let Some(&tok) = toks.get(j) {
        match tok.kind {
            TokKind::LBrace => brace_depth += 1,
            TokKind::Other if code.as_bytes().get(tok.start) == Some(&b'}') => {
                if brace_depth == 0 {
                    return None;
                }
                if shadowed_at_depth == Some(brace_depth) {
                    shadowed_at_depth = None;
                }
                brace_depth -= 1;
            }
            TokKind::Other if brace_depth == 0 && code.as_bytes().get(tok.start) == Some(&b';') => {
                semicolons += 1;
                if bound_var.is_none() || semicolons > 16 {
                    return None;
                }
            }
            TokKind::Ident("let") if bound_var.is_some() => {
                let next_idx = if matches!(toks.get(j + 1).map(|t| t.kind), Some(TokKind::Ident("mut"))) { j + 2 } else { j + 1 };
                if toks.get(next_idx).map(|t| t.kind) == bound_var.map(TokKind::Ident) {
                    if brace_depth == 0 {
                        return None;
                    }
                    if shadowed_at_depth.is_none() {
                        shadowed_at_depth = Some(brace_depth);
                    }
                }
            }
            TokKind::Dot
                if brace_depth == 0
                    && semicolons == 0
                    && matches!(toks.get(j + 1).map(|t| t.kind), Some(TokKind::Ident("show" | "show_open_close")))
                    && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(j + 2).copied() =>
            {
                return balanced_body(code, open_pos, b'(', b')');
            }
            TokKind::Ident(ident)
                if bound_var == Some(ident)
                    && shadowed_at_depth.is_none()
                    && toks.get(j + 1).map(|t| t.kind) == Some(TokKind::Dot)
                    && matches!(toks.get(j + 2).map(|t| t.kind), Some(TokKind::Ident("show" | "show_open_close")))
                    && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(j + 3).copied() =>
            {
                return balanced_body(code, open_pos, b'(', b')');
            }
            _ => {}
        }
        j += 1;
    }
    None
}

fn check_area_show_body(
    rel: &str,
    body_toks: &[Tok<'_>],
    start_line: usize,
    end_line: usize,
    popup_exempt_lines: &mut ExemptSet,
    violations: &mut Vec<String>,
) {
    let (mut has_min_width, mut has_width_bound, mut has_menu_z_layer) = (false, false, false);
    for (k, &tok) in body_toks.iter().enumerate() {
        if tok.kind == TokKind::Dot
            && matches!(body_toks.get(k + 2).map(|t| t.kind), Some(TokKind::LParen))
            && let Some(Tok { kind: TokKind::Ident(method), .. }) = body_toks.get(k + 1).copied()
        {
            match method {
                "set_min_width" => has_min_width = true,
                "set_width" | "set_max_width" => has_width_bound = true,
                _ => {}
            }
        } else if matches!(tok.kind, TokKind::Ident("ZLayer"))
            && matches!(body_toks.get(k + 1).map(|t| t.kind), Some(TokKind::ColonColon))
            && matches!(body_toks.get(k + 2).map(|t| t.kind), Some(TokKind::Ident("DropdownMenu" | "ContextMenu")))
        {
            has_menu_z_layer = true;
        }
    }
    let unconstrained = has_min_width && !has_width_bound;
    if !unconstrained && !has_menu_z_layer {
        return;
    }
    if popup_exempt_lines.mark_line_range(start_line.saturating_sub(1), end_line) {
        return;
    }
    if unconstrained {
        violations.push(format!("{rel}:{start_line}: `egui::Area::new` calls `set_min_width(` without `set_width`/`set_max_width`; use `ui_kit::action_menu_popup` or bound width (or `// {POPUP_EXEMPT_MARKER} <reason>`)"));
    } else if has_menu_z_layer {
        violations.push(format!("{rel}:{start_line}: ad-hoc menu `egui::Area::new` uses `ZLayer::DropdownMenu`/`ContextMenu` outside `ui_kit::action_menu_popup` (or `// {POPUP_EXEMPT_MARKER} <reason>`)"));
    }
}

fn find_unconstrained_area_popups(
    rel: &str,
    code: &str,
    toks: &[Tok<'_>],
    line_starts: &[usize],
    popup_exempt_lines: &mut ExemptSet,
    violations: &mut Vec<String>,
) {
    let mut i = 0usize;
    while let Some(&tok) = toks.get(i) {
        let is_area_new = matches!(tok.kind, TokKind::Ident("Area"))
            && i.checked_sub(1).and_then(|k| toks.get(k)).is_none_or(|t| t.kind != TokKind::Dot)
            && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::ColonColon))
            && matches!(toks.get(i + 2).map(|t| t.kind), Some(TokKind::Ident("new")));
        let Some(Tok { kind: TokKind::LParen, start: new_open, .. }) = is_area_new.then(|| toks.get(i + 3).copied()).flatten() else {
            i += 1;
            continue;
        };
        let Some((_, new_close_off)) = balanced_body(code, new_open, b'(', b')') else {
            i += 4;
            continue;
        };
        let bound_var = find_bound_area_var(code, toks, i);
        let mut j = i + 4;
        while toks.get(j).is_some_and(|t| t.start <= new_close_off) {
            j += 1;
        }
        if let Some((body, close_off)) = find_area_show_span(code, toks, j, bound_var) {
            let start_line = line_of(line_starts, tok.start);
            let end_line = line_of(line_starts, close_off);
            let body_start = body.as_ptr() as usize - code.as_ptr() as usize;
            let body_toks = slice_toks_in_range(toks, body_start, body_start + body.len());
            check_area_show_body(rel, body_toks, start_line, end_line, popup_exempt_lines, violations);
        }
        i += 4;
    }
}

fn balanced_body(code: &str, open_pos: usize, open: u8, close: u8) -> Option<(&str, usize)> {
    let end = find_matching_delim(code.as_bytes(), open_pos, open, close)?;
    Some((code.get(open_pos + 1..end)?, end))
}

fn count_color_calls(
    code: &str,
    raw_prod: &str,
    toks: &[Tok<'_>],
    line_starts: &[usize],
    exempt_lines: &mut ExemptSet,
    is_tokens_mod: bool,
) -> (usize, usize) {
    let (mut regular, mut tokens_mod, mut i) = (0usize, 0usize, 0usize);
    let mut record = |exempt: bool, has_literal: bool| {
        if is_tokens_mod {
            tokens_mod += usize::from(!exempt || has_literal);
        } else if !exempt {
            regular += 1;
        }
    };
    while let Some(&tok) = toks.get(i) {
        let TokKind::Ident(head) = tok.kind else {
            i += 1;
            continue;
        };
        if (head == "Color32" || head == "Rgba8")
            && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::ColonColon))
            && let Some(Tok { kind: TokKind::Ident(member), end: member_end, .. }) = toks.get(i + 2).copied()
        {
            let is_ctor = (head == "Color32" && words_has(COLOR32_CTORS, member)) || (head == "Rgba8" && words_has(RGBA8_CTORS, member));
            if is_ctor && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(i + 3).copied() {
                let body_opt = balanced_body(code, open_pos, b'(', b')');
                let has_lit =
                    body_opt.is_none_or(|(args, end)| has_numeric_token(args) || raw_prod.get(open_pos + 1..end).is_some_and(|r| r.contains('"')));
                record(exempt_lines.mark_span(line_starts, tok.start, body_opt.map_or(tok.start, |(_, e)| e)), has_lit);
                i += 4;
                continue;
            }
            if head == "Color32" && words_has(COLOR32_CONSTS, member) {
                record(exempt_lines.mark_span(line_starts, tok.start, member_end.saturating_sub(1)), true);
                i += 3;
                continue;
            }
        } else if head == "Rgba8"
            && let Some(Tok { kind: TokKind::LBrace, start: open_pos, .. }) = toks.get(i + 1).copied()
        {
            let body_opt = balanced_body(code, open_pos, b'{', b'}');
            record(
                exempt_lines.mark_span(line_starts, tok.start, body_opt.map_or(tok.start, |(_, e)| e)),
                body_opt.is_none_or(|(b, _)| has_numeric_token(b)),
            );
            i += 2;
            continue;
        }
        i += 1;
    }
    (regular, tokens_mod)
}

fn count_raw_size_calls(code: &str, toks: &[Tok<'_>], line_starts: &[usize], exempt_lines: &mut ExemptSet) -> usize {
    let (mut count, mut i) = (0usize, 0usize);
    while let Some(&tok) = toks.get(i) {
        let TokKind::Ident(head) = tok.kind else {
            i += 1;
            continue;
        };
        let (delim, open_pos, is_struct, step) = if head == "Vec2"
            && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::ColonColon))
            && matches!(toks.get(i + 2).map(|t| t.kind), Some(TokKind::Ident(m)) if words_has(VEC2_CTORS, m))
            && let Some(Tok { kind: TokKind::LParen, start, .. }) = toks.get(i + 3).copied()
        {
            ((b'(', b')'), start, false, 4)
        } else if head == "Vec2"
            && let Some(Tok { kind: TokKind::LBrace, start, .. }) = toks.get(i + 1).copied()
        {
            ((b'{', b'}'), start, true, 2)
        } else if head == "vec2"
            && i.checked_sub(1).and_then(|k| toks.get(k)).is_none_or(|t| t.kind != TokKind::Dot)
            && let Some(Tok { kind: TokKind::LParen, start, .. }) = toks.get(i + 1).copied()
        {
            ((b'(', b')'), start, false, 2)
        } else {
            i += 1;
            continue;
        };
        if let Some((body, end)) = balanced_body(code, open_pos, delim.0, delim.1)
            && has_nonzero_literal(body, is_struct)
            && !exempt_lines.mark_span(line_starts, tok.start, end)
        {
            count += 1;
        }
        i += step;
    }
    count
}

fn find_raw_font_sizes(rel: &str, code: &str, toks: &[Tok<'_>], line_starts: &[usize], exempt_lines: &mut ExemptSet, violations: &mut Vec<String>) {
    let mut i = 0usize;
    while let Some(&tok) = toks.get(i) {
        if matches!(tok.kind, TokKind::Ident("FontId"))
            && i.checked_sub(1).and_then(|k| toks.get(k)).is_none_or(|t| t.kind != TokKind::Dot)
            && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::ColonColon))
            && let Some(Tok { kind: TokKind::Ident(ctor), .. }) = toks.get(i + 2).copied()
            && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(i + 3).copied()
        {
            if let Some((body, end)) = balanced_body(code, open_pos, b'(', b')')
                && has_nonzero_literal(body, false)
                && !exempt_lines.mark_span(line_starts, tok.start, end)
            {
                let line = line_of(line_starts, tok.start);
                violations.push(format!("{rel}:{line}: raw font size literal in `FontId::{ctor}(...)`"));
            }
            i += 4;
            continue;
        }
        if tok.kind == TokKind::Dot
            && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::Ident("size")))
            && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(i + 2).copied()
        {
            if let Some((body, end)) = balanced_body(code, open_pos, b'(', b')')
                && split_top_level_delim(body, b',').len() == 1
                && has_nonzero_literal(body, false)
                && !exempt_lines.mark_span(line_starts, tok.start, end)
            {
                let line = line_of(line_starts, tok.start);
                violations.push(format!("{rel}:{line}: raw font size literal in `.size(...)`"));
            }
            i += 3;
            continue;
        }
        i += 1;
    }
}

fn find_raw_singleline_text_edits(rel: &str, toks: &[Tok<'_>], line_starts: &[usize], violations: &mut Vec<String>) {
    let mut i = 0usize;
    while let Some(&tok) = toks.get(i) {
        if matches!(tok.kind, TokKind::Ident("TextEdit"))
            && i.checked_sub(1).and_then(|k| toks.get(k)).is_none_or(|t| t.kind != TokKind::Dot)
            && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::ColonColon))
            && matches!(toks.get(i + 2).map(|t| t.kind), Some(TokKind::Ident("singleline")))
            && matches!(toks.get(i + 3).map(|t| t.kind), Some(TokKind::LParen))
        {
            let line = line_of(line_starts, tok.start);
            violations.push(format!("{rel}:{line}: raw `TextEdit::singleline(...)` outside `ui_kit::singleline_text_edit`"));
            i += 4;
            continue;
        }
        i += 1;
    }
}

fn has_numeric_token(s: &str) -> bool {
    let b = s.as_bytes();
    b.iter().enumerate().any(|(i, &c)| c.is_ascii_digit() && i.checked_sub(1).and_then(|k| b.get(k)).is_none_or(|&p| !is_ident_byte(p)))
}

fn parse_numeric_literal(part: &str) -> Option<f64> {
    const SUFFIXES: &str = "_f32 f32 _f64 f64 _u8 u8 _u16 u16 _u32 u32 _i32 i32 _usize usize";
    let mut t = part.trim();
    loop {
        let u = unwrap_outer_parens(t);
        let next = strip_trailing_as_cast(u).or_else(|| u.strip_prefix(['-', '+'])).map_or(u, str::trim);
        if next == t {
            break;
        }
        t = next;
    }
    if let Some(stem) = SUFFIXES.split_ascii_whitespace().find_map(|sfx| t.strip_suffix(sfx)) {
        t = stem;
    }
    if !t.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    for (lo, hi, radix) in [("0x", "0X", 16), ("0b", "0B", 2), ("0o", "0O", 8)] {
        if let Some(d) = t.strip_prefix(lo).or_else(|| t.strip_prefix(hi)) {
            return u128::from_str_radix(&d.replace('_', ""), radix).ok().map(|v| v as f64);
        }
    }
    t.replace('_', "").parse::<f64>().ok()
}

fn has_nonzero_literal(body: &str, is_struct: bool) -> bool {
    split_top_level_delim(body, b',').into_iter().any(|seg| {
        let t = seg.trim();
        !(is_struct && (t.is_empty() || t.starts_with("..")))
            && parse_numeric_literal(if is_struct { t.split_once(':').map_or(t, |(_, r)| r) } else { t }).is_some_and(|v| v.abs() > 0.0)
    })
}

fn find_fn_span(code: &str, toks: &[Tok<'_>], fn_name: &str) -> Option<(usize, usize)> {
    for (i, t) in toks.iter().enumerate() {
        if matches!(t.kind, TokKind::Ident("fn"))
            && let Some(name_tok) = toks.get(i + 1)
            && name_tok.kind == TokKind::Ident(fn_name)
            && let Some((_, close_off)) = find_fn_body_braces(code.as_bytes(), name_tok.end)
        {
            return Some((t.start, close_off));
        }
    }
    None
}

struct BlueVarTracker<'a> {
    scopes: Vec<BTreeMap<&'a str, Option<bool>>>,
    active: HashMap<&'a str, bool>,
}

impl<'a> BlueVarTracker<'a> {
    fn new() -> Self {
        Self { scopes: vec![BTreeMap::new()], active: HashMap::new() }
    }

    fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1
            && let Some(scope) = self.scopes.pop()
        {
            for (name, prev) in scope {
                match prev {
                    Some(v) => {
                        self.active.insert(name, v);
                    }
                    None => {
                        self.active.remove(name);
                    }
                }
            }
        }
    }

    fn set_var(&mut self, name: &'a str, is_blue: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.entry(name).or_insert_with(|| self.active.get(name).copied());
            self.active.insert(name, is_blue);
        }
    }

    fn is_blue(&self, name: &str) -> bool {
        self.active.get(name).copied().unwrap_or(false)
    }

    fn has_any_blue(&self) -> bool {
        self.active.values().any(|&v| v)
    }
}

fn expr_has_blue_text_token_or_var(code: &str, all_toks: &[Tok<'_>], expr: &str, blue_vars: &BlueVarTracker<'_>) -> bool {
    if expr.trim_start().starts_with("non_blue_text_color(") {
        return false;
    }
    let start = expr.as_ptr() as usize - code.as_ptr() as usize;
    let toks = slice_toks_in_range(all_toks, start, start + expr.len());
    if toks
        .windows(2)
        .any(|w| matches!(w, [t0, t1] if t0.kind == TokKind::Dot && matches!(t1.kind, TokKind::Ident("accent" | "link_blue" | "text_link"))))
    {
        return true;
    }
    blue_vars.has_any_blue()
        && toks.iter().enumerate().any(|(idx, t)| {
            matches!(t.kind, TokKind::Ident(id) if blue_vars.is_blue(id))
                && idx.checked_sub(1).and_then(|k| toks.get(k)).is_none_or(|p| !matches!(p.kind, TokKind::Dot | TokKind::ColonColon))
                && !matches!(toks.get(idx + 1).map(|n| n.kind), Some(TokKind::ColonColon | TokKind::LParen))
        })
}

fn collect_rhs_tuple_slot_blues(
    code: &str,
    all_toks: &[Tok<'_>],
    rhs: &str,
    arity: usize,
    blue_vars: &BlueVarTracker<'_>,
    slot_blues: &mut [bool],
) -> bool {
    let mut found_tuple = false;
    let rhs_start = rhs.as_ptr() as usize - code.as_ptr() as usize;
    let rtoks = slice_toks_in_range(all_toks, rhs_start, rhs_start + rhs.len());
    for (idx, t) in rtoks.iter().enumerate() {
        if t.kind != TokKind::LParen {
            continue;
        }
        let is_call = idx.checked_sub(1).and_then(|k| rtoks.get(k)).is_some_and(|p| matches!(p.kind, TokKind::Ident(_)));
        if is_call {
            continue;
        }
        if let Some((body, _)) = balanced_body(code, t.start, b'(', b')') {
            let elems = split_top_level_delim(body, b',');
            if elems.len() == arity {
                found_tuple = true;
                for (slot_blue, elem) in slot_blues.iter_mut().zip(elems.iter()) {
                    if expr_has_blue_text_token_or_var(code, all_toks, elem, blue_vars) {
                        *slot_blue = true;
                    }
                }
            }
        }
    }
    found_tuple
}

fn update_blue_var_from_let<'a>(code: &'a str, toks: &[Tok<'a>], i: usize, blue_vars: &mut BlueVarTracker<'a>) {
    let mut k = i + 1;
    let (mut bdepth, mut pdepth, mut eq_pos, mut semi_pos) = (0usize, 0usize, None, None);
    while let Some(&tok) = toks.get(k) {
        match tok.kind {
            TokKind::LBrace => bdepth += 1,
            TokKind::LParen => pdepth += 1,
            TokKind::Other => match code.as_bytes().get(tok.start) {
                Some(b'}') if bdepth > 0 => bdepth -= 1,
                Some(b')') if pdepth > 0 => pdepth -= 1,
                Some(b'=') if bdepth == 0 && pdepth == 0 && eq_pos.is_none() => eq_pos = Some(k),
                Some(b';') if bdepth == 0 && pdepth == 0 => {
                    semi_pos = Some(k);
                    break;
                }
                _ => {}
            },
            _ => {}
        }
        k += 1;
    }
    let (Some(eq), Some(semi)) = (eq_pos, semi_pos) else { return };
    let (Some(eq_tok), Some(semi_tok)) = (toks.get(eq), toks.get(semi)) else { return };
    let Some(rhs) = code.get(eq_tok.end..semi_tok.start) else { return };
    if let Some(Tok { kind: TokKind::LParen, start: lhs_open, .. }) = toks.get(i + 1).copied()
        && let Some((lhs_body, _)) = balanced_body(code, lhs_open, b'(', b')')
    {
        let lhs_elems = split_top_level_delim(lhs_body, b',');
        if lhs_elems.len() >= 2 {
            let mut slot_blues = vec![false; lhs_elems.len()];
            let matched = collect_rhs_tuple_slot_blues(code, toks, rhs, lhs_elems.len(), blue_vars, &mut slot_blues);
            if matched {
                for (elem, &is_blue) in lhs_elems.iter().zip(&slot_blues) {
                    let elem_start = elem.as_ptr() as usize - code.as_ptr() as usize;
                    for tok in slice_toks_in_range(toks, elem_start, elem_start + elem.len()) {
                        if let TokKind::Ident(name) = tok.kind
                            && !matches!(name, "mut" | "_")
                        {
                            blue_vars.set_var(name, is_blue);
                        }
                    }
                }
                return;
            }
        }
    }
    let has_blue = expr_has_blue_text_token_or_var(code, toks, rhs, blue_vars);
    for lhs_tok in toks.get(i + 1..eq).unwrap_or(&[]) {
        if let TokKind::Ident(name) = lhs_tok.kind
            && !matches!(name, "mut" | "_")
        {
            blue_vars.set_var(name, has_blue);
        }
    }
}

fn check_ident_blue_usage<'a>(code: &str, toks: &[Tok<'a>], i: usize, head: &str, blue_vars: &BlueVarTracker<'_>) -> Option<(usize, usize, String)> {
    let not_method = i.checked_sub(1).and_then(|k| toks.get(k)).is_none_or(|t| t.kind != TokKind::Dot);
    if matches!(head, "TextFormat" | "CellTextStyle" | "LayoutJob")
        && matches!(toks.get(i + 1).map(|t| t.kind), Some(TokKind::ColonColon))
        && let Some(Tok { kind: TokKind::Ident(member), .. }) = toks.get(i + 2).copied()
        && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(i + 3).copied()
        && let Some((body, close_off)) = balanced_body(code, open_pos, b'(', b')')
    {
        let bad_arg_idx = match (head, member) {
            ("TextFormat", "simple") | ("CellTextStyle", "plain") => Some(1),
            ("LayoutJob", "simple" | "simple_singleline") => Some(2),
            _ => None,
        };
        if let Some(idx) = bad_arg_idx {
            let args = split_top_level_delim(body, b',');
            if let Some(expr) = args.get(idx)
                && expr_has_blue_text_token_or_var(code, toks, expr, blue_vars)
            {
                return Some((
                    4,
                    close_off,
                    format!(
                        "blue text color passed to `{head}::{member}(...)` outside `ui_kit::link_button` (or `// {BLUE_EXEMPT_MARKER} <reason>`)"
                    ),
                ));
            }
        }
        return Some((4, close_off, String::new()));
    }

    if not_method
        && matches!(
            head,
            "multi_text_style"
                | "elided_galley"
                | "paint_ellipsized_cell_text"
                | "paint_outline_badge"
                | "layout_palette_line"
                | "paint_pill_badge"
                | "layout_highlighted_search_title"
        )
        && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(i + 1).copied()
        && let Some((body, close_off)) = balanced_body(code, open_pos, b'(', b')')
    {
        let args = split_top_level_delim(body, b',');
        let check_arg = |idx: usize| args.get(idx).is_some_and(|e| expr_has_blue_text_token_or_var(code, toks, e, blue_vars));
        let flagged = match head {
            "multi_text_style" => check_arg(2),
            "elided_galley" | "paint_ellipsized_cell_text" | "paint_outline_badge" | "layout_palette_line" => check_arg(3),
            "paint_pill_badge" => check_arg(4),
            "layout_highlighted_search_title" => check_arg(4) || check_arg(5),
            _ => false,
        };
        let msg = if flagged {
            format!("blue text color passed to `{head}(...)` outside `ui_kit::link_button` (or `// {BLUE_EXEMPT_MARKER} <reason>`)")
        } else {
            String::new()
        };
        return Some((2, close_off, msg));
    }

    if matches!(head, "TextFormat" | "CellTextStyle" | "ClippedTextSpec" | "ClippedLabelSpec" | "FooterChipSpec")
        && let Some(Tok { kind: TokKind::LBrace, start: open_pos, .. }) = toks.get(i + 1).copied()
        && let Some((body, close_off)) = balanced_body(code, open_pos, b'{', b'}')
    {
        let target_field = if head == "FooterChipSpec" { "accent_override" } else { "color" };
        let flagged = split_top_level_delim(body, b',').into_iter().any(|seg| {
            seg.split_once(':').is_some_and(|(lhs, rhs)| lhs.trim() == target_field && expr_has_blue_text_token_or_var(code, toks, rhs, blue_vars))
        });
        let msg = if flagged {
            format!("blue text color in `{head} {{ {target_field}: ... }}` outside `ui_kit::link_button` (or `// {BLUE_EXEMPT_MARKER} <reason>`)")
        } else {
            String::new()
        };
        return Some((2, close_off, msg));
    }
    None
}

fn find_unauthorized_blue_text(
    rel: &str,
    code: &str,
    toks: &[Tok<'_>],
    line_starts: &[usize],
    exempt_lines: &mut ExemptSet,
    link_button_span: Option<(usize, usize)>,
    violations: &mut Vec<String>,
) {
    let in_link_button = |off: usize| link_button_span.is_some_and(|(s, e)| off >= s && off <= e);
    let mut push_if_flagged = |start_off: usize, end_off: usize, msg: &str| {
        if !in_link_button(start_off) && !exempt_lines.mark_span(line_starts, start_off, end_off) {
            violations.push(format!("{rel}:{}: {msg}", line_of(line_starts, start_off)));
        }
    };

    let mut blue_vars = BlueVarTracker::new();
    let mut i = 0usize;
    while let Some(&tok) = toks.get(i) {
        if tok.kind == TokKind::LBrace {
            blue_vars.push_scope();
        } else if tok.kind == TokKind::Other && code.as_bytes().get(tok.start) == Some(&b'}') {
            blue_vars.pop_scope();
        } else if matches!(tok.kind, TokKind::Ident("let")) {
            let is_cond_let = i.checked_sub(1).and_then(|k| toks.get(k)).is_some_and(|prev| {
                matches!(prev.kind, TokKind::Ident("if" | "while")) || (prev.kind == TokKind::Other && code.as_bytes().get(prev.start) == Some(&b'&'))
            });
            if !is_cond_let {
                update_blue_var_from_let(code, toks, i, &mut blue_vars);
            }
        } else if rel != TOKENS_MOD_REL
            && tok.kind == TokKind::Dot
            && let Some(Tok { kind: TokKind::Ident("text_link"), end, .. }) = toks.get(i + 1).copied()
        {
            push_if_flagged(tok.start, end, "`text_link` token is reserved strictly for `ui_kit::link_button`");
            i += 2;
            continue;
        } else if tok.kind == TokKind::Dot
            && let Some(Tok { kind: TokKind::Ident(method), .. }) = toks.get(i + 1).copied()
            && let Some(Tok { kind: TokKind::LParen, start: open_pos, .. }) = toks.get(i + 2).copied()
        {
            let bad_arg_idx = match method {
                "color" | "text_color" | "colored_label" => Some(0),
                "galley" | "layout_no_wrap" => Some(2),
                "text" => Some(4),
                _ => None,
            };
            if let Some(idx) = bad_arg_idx
                && let Some((body, close_off)) = balanced_body(code, open_pos, b'(', b')')
            {
                let args = split_top_level_delim(body, b',');
                if (method != "text" || args.len() >= 5)
                    && let Some(expr) = args.get(idx)
                    && expr_has_blue_text_token_or_var(code, toks, expr, &blue_vars)
                {
                    push_if_flagged(
                        tok.start,
                        close_off,
                        &format!("blue text color passed to `.{method}(...)` outside `ui_kit::link_button` (or `// {BLUE_EXEMPT_MARKER} <reason>`)"),
                    );
                }
            }
            i += 3;
            continue;
        } else if let TokKind::Ident(head) = tok.kind
            && let Some((advance, close_off, msg)) = check_ident_blue_usage(code, toks, i, head, &blue_vars)
        {
            if !msg.is_empty() {
                push_if_flagged(tok.start, close_off, &msg);
            }
            i += advance;
            continue;
        }
        i += 1;
    }
}

#[must_use]
fn check_file_has_exempted_construct(rel: &str, content: &str, list_kind: &str) -> bool {
    let blanked = blank_comments_and_literals(content);
    let (mut prod_bytes, mut raw_bytes) = (blanked.as_bytes().to_vec(), content.as_bytes().to_vec());
    mask_cfg_test_items(blanked.as_bytes(), &mut [&mut prod_bytes, &mut raw_bytes]);
    let prod_code = String::from_utf8(prod_bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let raw_prod = String::from_utf8(raw_bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let line_starts: Vec<usize> =
        std::iter::once(0).chain(prod_code.as_bytes().iter().enumerate().filter_map(|(i, &b)| (b == b'\n').then_some(i + 1))).collect();
    let toks = tokenize_blanked_code(&prod_code);
    let mut dummy_exempt = ExemptSet::default();
    match list_kind {
        "EXEMPT_FILES" => {
            let (c, t) = count_color_calls(&prod_code, &raw_prod, &toks, &line_starts, &mut dummy_exempt, false);
            let s = count_raw_size_calls(&prod_code, &toks, &line_starts, &mut dummy_exempt);
            let mut fonts = Vec::new();
            find_raw_font_sizes(rel, &prod_code, &toks, &line_starts, &mut dummy_exempt, &mut fonts);
            let mut blue = Vec::new();
            find_unauthorized_blue_text(rel, &prod_code, &toks, &line_starts, &mut dummy_exempt, None, &mut blue);
            c + t + s > 0 || !fonts.is_empty() || !blue.is_empty()
        }
        "POPUP_PRIMITIVE_FILES" => {
            let mut popups = Vec::new();
            find_unconstrained_area_popups(rel, &prod_code, &toks, &line_starts, &mut dummy_exempt, &mut popups);
            !popups.is_empty() || prod_code.contains("Area::new")
        }
        "CHART_EXEMPT_FILES" => count_chart_style_literals(&prod_code, &toks, &line_starts, &mut dummy_exempt) > 0,
        _ => true,
    }
}

pub fn check_stale_whole_file_exemptions(sources: &[(String, String)], out: &mut Vec<String>) {
    let by_path: HashMap<&str, &str> = sources.iter().map(|(rel, content)| (rel.as_str(), content.as_str())).collect();
    for (list_name, list) in
        [("EXEMPT_FILES", EXEMPT_FILES), ("POPUP_PRIMITIVE_FILES", POPUP_PRIMITIVE_FILES), ("CHART_EXEMPT_FILES", CHART_EXEMPT_FILES)]
    {
        for entry in list.split_whitespace() {
            match by_path.get(entry) {
                None => out.push(format!("{entry}: missing file listed in `{list_name}`; remove it")),
                Some(content) => {
                    if !check_file_has_exempted_construct(entry, content, list_name) {
                        out.push(format!("{entry}: stale `{list_name}` entry (file no longer needs this exemption); remove it"));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
