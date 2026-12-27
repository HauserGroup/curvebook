//! PlainText, Markdown, and LaTeX block and run renderers with escaping.

use std::fmt::Write as _;

use super::{ReportBlock, ReportFormat, TextRun};

// ---------------------------------------------------------------------------
// Format Renderers (PlainText, Markdown, LaTeX)
// ---------------------------------------------------------------------------

pub(super) fn render_blocks(blocks: &[ReportBlock], format: ReportFormat) -> String {
    let mut out = String::new();
    for (idx, block) in blocks.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        match format {
            ReportFormat::PlainText => render_block_plain(block, &mut out),
            ReportFormat::Markdown => render_block_markdown(block, &mut out),
            ReportFormat::Latex => render_block_latex(block, &mut out),
        }
    }
    out
}

fn render_runs_plain(runs: &[TextRun]) -> String {
    let mut s = String::new();
    for run in runs {
        match run {
            TextRun::Plain(t) | TextRun::Bold(t) | TextRun::Code(t) => s.push_str(t),
            TextRun::Math { plain, .. } => s.push_str(plain),
        }
    }
    s
}

fn collapse_line_breaks_to_space(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_break = false;
    for ch in input.chars() {
        if matches!(ch, '\n' | '\r' | '\t') || ch.is_control() {
            if !in_break {
                out.push(' ');
                in_break = true;
            }
        } else {
            in_break = false;
            out.push(ch);
        }
    }
    out
}

fn render_runs_markdown(runs: &[TextRun], escape_pipes: bool, at_line_start: bool) -> String {
    let mut s = String::new();
    let mut line_start = at_line_start;
    for run in runs {
        let before_len = s.len();
        match run {
            TextRun::Plain(t) => append_md_text(&mut s, t, escape_pipes, line_start),
            TextRun::Bold(t) => {
                let single = collapse_line_breaks_to_space(t);
                let trimmed_start = single.trim_start_matches(' ');
                let leading_spaces = single.len() - trimmed_start.len();
                let core = trimmed_start.trim_end_matches(' ');
                let trailing_spaces = trimmed_start.len() - core.len();
                for _ in 0..leading_spaces {
                    s.push(' ');
                }
                if !core.is_empty() {
                    s.push_str("**");
                    append_md_text(&mut s, core, escape_pipes, false);
                    s.push_str("**");
                }
                for _ in 0..trailing_spaces {
                    s.push(' ');
                }
            }
            TextRun::Code(t) => append_md_code(&mut s, t, escape_pipes),
            TextRun::Math { markdown, .. } => append_md_text(&mut s, markdown, escape_pipes, line_start),
        }
        if s.get(before_len..).is_some_and(|tail| tail.chars().any(|c| !c.is_whitespace())) {
            line_start = false;
        }
    }
    s
}

fn is_html_tag_start(next: Option<char>) -> bool {
    next.is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
}

fn is_html_entity_start(chars: &[char], idx: usize) -> bool {
    let Some(&first) = chars.get(idx + 1) else {
        return false;
    };
    if first == '#' {
        let mut j = idx + 2;
        if chars.get(j).is_some_and(|c| matches!(c, 'x' | 'X')) {
            j += 1;
        }
        let digit_start = j;
        while j < idx + 12 && chars.get(j).is_some_and(char::is_ascii_hexdigit) {
            j += 1;
        }
        return j > digit_start && chars.get(j) == Some(&';');
    }
    if first.is_ascii_alphabetic() {
        let mut j = idx + 2;
        while j < idx + 34 && chars.get(j).is_some_and(char::is_ascii_alphanumeric) {
            j += 1;
        }
        return chars.get(j) == Some(&';');
    }
    false
}

fn find_link_bracket_close(chars: &[char], open_idx: usize, at_line_start: bool) -> Option<usize> {
    let mut j = open_idx + 1;
    while let Some(&c) = chars.get(j) {
        match c {
            '[' => return None,
            ']' => {
                let after = chars.get(j + 1).copied();
                let is_link = matches!(after, Some('(' | '[')) || (at_line_start && after == Some(':'));
                return is_link.then_some(j);
            }
            _ => j += 1,
        }
    }
    None
}

fn should_escape_star_run(chars: &[char], start: usize, end: usize, at_line_start: bool, seen_opener: bool) -> (bool, bool) {
    if at_line_start {
        return (true, true);
    }
    let before = start.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let after = chars.get(end).copied();
    if before.is_none_or(char::is_whitespace) && after.is_none_or(char::is_whitespace) {
        return (false, seen_opener);
    }
    if before == Some('(') && after == Some(')') && !seen_opener && !chars.get(end..).is_some_and(|rest| rest.contains(&'*')) {
        return (false, false);
    }
    if before.is_some_and(char::is_alphanumeric)
        && after.is_none_or(|c| c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':' | ')'))
        && !seen_opener
    {
        return (false, false);
    }
    let next_seen_opener = seen_opener || after.is_some_and(|c| !c.is_whitespace());
    (true, next_seen_opener)
}

fn should_escape_underscore_run(chars: &[char], start: usize, end: usize, at_line_start: bool) -> bool {
    if at_line_start {
        return true;
    }
    let before = start.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let after = chars.get(end).copied();
    if before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric) {
        return false;
    }
    !(before.is_none_or(char::is_whitespace) && after.is_none_or(char::is_whitespace))
}

fn should_escape_tilde_run(chars: &[char], start: usize, end: usize, at_line_start: bool) -> bool {
    if at_line_start || end.saturating_sub(start) >= 2 {
        return true;
    }
    let before = start.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let after = chars.get(end).copied();
    !(before.is_none_or(char::is_whitespace) && after.is_none_or(char::is_whitespace))
}

fn push_md_run(dst: &mut String, ch: char, count: usize, escape: bool) {
    for _ in 0..count {
        if escape {
            dst.push('\\');
        }
        dst.push(ch);
    }
}

fn is_plain_ascii_md_safe(text: &str, at_line_start: bool) -> bool {
    if at_line_start && text.trim_start_matches(' ').as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return false;
    }
    text.bytes().all(|b| {
        (0x20..0x7f).contains(&b) && !matches!(b, b'*' | b'_' | b'~' | b'\\' | b'`' | b'|' | b'<' | b'>' | b'&' | b'#' | b'-' | b'+' | b'[' | b']')
    })
}

fn ordered_list_marker_end(chars: &[char], start: usize) -> Option<usize> {
    let mut end = start;
    while chars.get(end).is_some_and(char::is_ascii_digit) {
        end += 1;
        if end - start > 9 {
            return None;
        }
    }
    if end == start {
        return None;
    }
    if matches!(chars.get(end), Some('.' | ')')) && chars.get(end + 1).is_none_or(|c| c.is_whitespace()) { Some(end) } else { None }
}

pub(super) fn append_md_text(dst: &mut String, text: &str, escape_pipes: bool, at_line_start: bool) {
    if is_plain_ascii_md_safe(text, at_line_start) {
        dst.push_str(text);
        return;
    }
    let clean = collapse_line_breaks_to_space(text);
    let chars: Vec<char> = clean.chars().collect();
    let mut in_html_tag = false;
    let mut seen_star_opener = false;
    let mut line_start = at_line_start;
    let mut pending_close_bracket: Option<usize> = None;
    let mut i = 0_usize;

    while let Some(&ch) = chars.get(i) {
        match ch {
            '*' | '_' | '~' => {
                let mut end = i + 1;
                while chars.get(end) == Some(&ch) {
                    end += 1;
                }
                let escape = match ch {
                    '*' => {
                        let (esc, next_opener) = should_escape_star_run(&chars, i, end, line_start, seen_star_opener);
                        seen_star_opener = next_opener;
                        esc
                    }
                    '_' => should_escape_underscore_run(&chars, i, end, line_start),
                    _ => should_escape_tilde_run(&chars, i, end, line_start),
                };
                push_md_run(dst, ch, end - i, escape);
                line_start = false;
                i = end;
                continue;
            }
            '\\' | '`' => {
                dst.push('\\');
                dst.push(ch);
            }
            '|' if escape_pipes => dst.push_str("\\|"),
            '<' if is_html_tag_start(chars.get(i + 1).copied()) => {
                dst.push_str("\\<");
                in_html_tag = true;
            }
            '>' if in_html_tag || line_start => {
                dst.push_str("\\>");
                in_html_tag = false;
            }
            '&' if is_html_entity_start(&chars, i) => dst.push_str("\\&"),
            '#' | '-' | '+' if line_start => {
                dst.push('\\');
                dst.push(ch);
            }
            '0'..='9' if line_start => {
                if let Some(delim_idx) = ordered_list_marker_end(&chars, i) {
                    for &d in chars.get(i..delim_idx).unwrap_or(&[]) {
                        dst.push(d);
                    }
                    dst.push('\\');
                    if let Some(&delim) = chars.get(delim_idx) {
                        dst.push(delim);
                    }
                    line_start = false;
                    i = delim_idx + 1;
                    continue;
                }
                dst.push(ch);
            }
            '[' if find_link_bracket_close(&chars, i, line_start).is_some() => {
                dst.push_str("\\[");
                pending_close_bracket = find_link_bracket_close(&chars, i, line_start);
            }
            ']' if pending_close_bracket == Some(i) => {
                dst.push_str("\\]");
                pending_close_bracket = None;
            }
            _ => {
                dst.push(ch);
                if !ch.is_whitespace() {
                    line_start = false;
                }
                i += 1;
                continue;
            }
        }
        line_start = false;
        i += 1;
    }
}

fn append_md_code(dst: &mut String, text: &str, escape_pipes: bool) {
    let clean = collapse_line_breaks_to_space(text);
    let body = if escape_pipes { clean.replace('|', "\\|") } else { clean };
    let mut max_run = 0_usize;
    let mut cur_run = 0_usize;
    for ch in body.chars() {
        if ch == '`' {
            cur_run += 1;
            max_run = max_run.max(cur_run);
        } else {
            cur_run = 0;
        }
    }
    let fence = "`".repeat(max_run + 1);
    let pad = if body.starts_with('`') || body.ends_with('`') { " " } else { "" };
    let _ = write!(dst, "{fence}{pad}{body}{pad}{fence}");
}

fn render_runs_latex(runs: &[TextRun], single_line: bool) -> String {
    let esc = |t: &str| escape_latex_with(t, false, single_line);
    let mut s = String::new();
    for run in runs {
        match run {
            TextRun::Plain(t) => s.push_str(&esc(t)),
            TextRun::Bold(t) => {
                let _ = write!(s, "\\textbf{{{}}}", esc(t));
            }
            TextRun::Code(t) => {
                let _ = write!(s, "\\texttt{{{}}}", esc(t));
            }
            TextRun::Math { latex, .. } => {
                s.push('$');
                if single_line {
                    s.push_str(&collapse_line_breaks_to_space(latex));
                } else {
                    s.push_str(latex);
                }
                s.push('$');
            }
        }
    }
    s
}

const UNICODE_LATEX_MATH_TOKENS: &[(char, &str)] = &[
    ('∞', "\\infty"),
    ('≥', "\\ge"),
    ('≤', "\\le"),
    ('≠', "\\ne"),
    ('≈', "\\approx"),
    ('±', "\\pm"),
    ('×', "\\times"),
    ('÷', "\\div"),
    ('·', "\\cdot"),
    ('−', "-"),
    ('°', "^\\circ"),
    ('√', "\\surd"),
    ('α', "\\alpha"),
    ('β', "\\beta"),
    ('γ', "\\gamma"),
    ('δ', "\\delta"),
    ('ε', "\\varepsilon"),
    ('ζ', "\\zeta"),
    ('η', "\\eta"),
    ('θ', "\\theta"),
    ('κ', "\\kappa"),
    ('λ', "\\lambda"),
    ('μ', "\\mu"),
    ('ν', "\\nu"),
    ('ξ', "\\xi"),
    ('π', "\\pi"),
    ('ρ', "\\rho"),
    ('σ', "\\sigma"),
    ('τ', "\\tau"),
    ('φ', "\\phi"),
    ('χ', "\\chi"),
    ('ψ', "\\psi"),
    ('ω', "\\omega"),
    ('Γ', "\\Gamma"),
    ('Δ', "\\Delta"),
    ('Θ', "\\Theta"),
    ('Λ', "\\Lambda"),
    ('Π', "\\Pi"),
    ('Σ', "\\Sigma"),
    ('Φ', "\\Phi"),
    ('Ψ', "\\Psi"),
    ('Ω', "\\Omega"),
];

fn unicode_latex_math_token(ch: char) -> Option<&'static str> {
    if ch.is_ascii() {
        return None;
    }
    UNICODE_LATEX_MATH_TOKENS.iter().find_map(|&(c, tok)| (c == ch).then_some(tok))
}

fn push_escaped_latex_char(ch: char, out: &mut String, math_mode: bool, single_line: bool) {
    if single_line && (matches!(ch, '\n' | '\r' | '\t') || ch.is_control()) {
        out.push(' ');
        return;
    }
    if !single_line && ch.is_control() && !matches!(ch, '\n' | '\r' | '\t') {
        out.push(' ');
        return;
    }
    if let Some(tok) = unicode_latex_math_token(ch) {
        if math_mode {
            out.push_str(tok);
            out.push(' ');
        } else {
            let _ = write!(out, "${tok}$");
        }
        return;
    }
    match ch {
        '\\' => out.push_str(if math_mode { "\\backslash " } else { "\\textbackslash{}" }),
        '{' => out.push_str("\\{"),
        '}' => out.push_str("\\}"),
        '$' => out.push_str("\\$"),
        '&' => out.push_str("\\&"),
        '%' => out.push_str("\\%"),
        '#' => out.push_str("\\#"),
        '_' => out.push_str("\\_"),
        '~' => out.push_str(if math_mode { "\\sim " } else { "\\textasciitilde{}" }),
        '^' => out.push_str(if math_mode { "\\hat{}" } else { "\\textasciicircum{}" }),
        '<' => out.push_str(if math_mode { "<" } else { "\\textless{}" }),
        '>' => out.push_str(if math_mode { ">" } else { "\\textgreater{}" }),
        '–' => out.push_str(if math_mode { "-" } else { "--" }),
        '—' => out.push_str(if math_mode { "-" } else { "---" }),
        '¹' => out.push_str(if math_mode { "^1" } else { "\\textsuperscript{1}" }),
        '²' => out.push_str(if math_mode { "^2" } else { "\\textsuperscript{2}" }),
        '³' => out.push_str(if math_mode { "^3" } else { "\\textsuperscript{3}" }),
        _ => out.push(ch),
    }
}

fn escape_latex_with(input: &str, math_mode: bool, single_line: bool) -> String {
    let owned;
    let src = if single_line {
        owned = collapse_line_breaks_to_space(input);
        owned.as_str()
    } else {
        input
    };
    let mut out = String::with_capacity(src.len() + 8);
    for ch in src.chars() {
        push_escaped_latex_char(ch, &mut out, math_mode, single_line);
    }
    out
}

pub(super) fn escape_latex_inline_text(input: &str) -> String {
    escape_latex_with(input, false, true)
}

pub(super) fn escape_latex_math_mode(input: &str) -> String {
    escape_latex_with(input, true, true)
}

fn guard_latex_leading_bracket(cell: &str) -> String {
    let trimmed = cell.trim_start();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let prefix_len = cell.len().saturating_sub(trimmed.len());
        let prefix = cell.get(..prefix_len).unwrap_or("");
        format!("{prefix}{{[}}{rest}")
    } else {
        cell.to_owned()
    }
}

struct TableRowStyle<'a> {
    prefix: &'a str,
    sep: &'a str,
    suffix: &'a str,
    after_header: Option<&'a str>,
}

fn format_latex_table_cell(col_idx: usize, runs: &[TextRun]) -> String {
    let s = render_runs_latex(runs, true);
    if col_idx == 0 { guard_latex_leading_bracket(&s) } else { s }
}

fn write_formatted_table_rows(
    out: &mut String,
    headers: &[Vec<TextRun>],
    rows: &[Vec<Vec<TextRun>>],
    style: &TableRowStyle<'_>,
    mut format_cell: impl FnMut(usize, &[TextRun]) -> String,
) {
    let mut format_line = |cells: &[Vec<TextRun>]| {
        let formatted: Vec<String> = cells.iter().enumerate().map(|(c_idx, c)| format_cell(c_idx, c)).collect();
        format!("{}{}{}", style.prefix, formatted.join(style.sep), style.suffix)
    };
    let _ = writeln!(out, "{}", format_line(headers));
    if let Some(mid) = style.after_header {
        let _ = writeln!(out, "{mid}");
    }
    for row in rows {
        let _ = writeln!(out, "{}", format_line(row));
    }
}

fn render_block_plain(block: &ReportBlock, out: &mut String) {
    match block {
        ReportBlock::Title(runs) => {
            let text = collapse_line_breaks_to_space(&render_runs_plain(runs));
            let _ = writeln!(out, "{text}");
            let _ = writeln!(out, "{}", "=".repeat(text.chars().count().max(12)));
        }
        ReportBlock::Section(runs) => {
            let text = collapse_line_breaks_to_space(&render_runs_plain(runs));
            let _ = writeln!(out, "{text}");
            let _ = writeln!(out, "{}", "-".repeat(text.chars().count().max(8)));
        }
        ReportBlock::Paragraph(runs) => {
            let _ = writeln!(out, "{}", render_runs_plain(runs));
        }
        ReportBlock::Bullets(items) => {
            for item in items {
                let _ = writeln!(out, "- {}", render_runs_plain(item));
            }
        }
        ReportBlock::Table(tbl) => {
            let _ = writeln!(out, "[{}]", collapse_line_breaks_to_space(&render_runs_plain(&tbl.caption)));
            let style = TableRowStyle { prefix: "  ", sep: " | ", suffix: "", after_header: None };
            write_formatted_table_rows(out, &tbl.headers, &tbl.rows, &style, |_, c| collapse_line_breaks_to_space(&render_runs_plain(c)));
            for note in &tbl.footnotes {
                let _ = writeln!(out, "  Note: {}", render_runs_plain(note));
            }
        }
    }
}

fn render_block_markdown(block: &ReportBlock, out: &mut String) {
    match block {
        ReportBlock::Title(runs) => {
            let _ = writeln!(out, "# {}", render_runs_markdown(runs, false, false));
        }
        ReportBlock::Section(runs) => {
            let _ = writeln!(out, "## {}", render_runs_markdown(runs, false, false));
        }
        ReportBlock::Paragraph(runs) => {
            let _ = writeln!(out, "{}", render_runs_markdown(runs, false, true));
        }
        ReportBlock::Bullets(items) => {
            for item in items {
                let _ = writeln!(out, "- {}", render_runs_markdown(item, false, false));
            }
        }
        ReportBlock::Table(tbl) => {
            let _ = writeln!(out, "### {}", render_runs_markdown(&tbl.caption, false, false));
            let sep_row = format!("| {} |", vec!["---"; tbl.headers.len()].join(" | "));
            let style = TableRowStyle { prefix: "| ", sep: " | ", suffix: " |", after_header: Some(&sep_row) };
            write_formatted_table_rows(out, &tbl.headers, &tbl.rows, &style, |_, c| render_runs_markdown(c, true, false));
            for note in &tbl.footnotes {
                let _ = writeln!(out, "*Note:* {}", render_runs_markdown(note, false, false));
            }
        }
    }
}

fn render_block_latex(block: &ReportBlock, out: &mut String) {
    match block {
        ReportBlock::Title(runs) => {
            let _ = writeln!(out, "\\section*{{{}}}", render_runs_latex(runs, true));
        }
        ReportBlock::Section(runs) => {
            let _ = writeln!(out, "\\subsection*{{{}}}", render_runs_latex(runs, true));
        }
        ReportBlock::Paragraph(runs) => {
            let _ = writeln!(out, "{}", render_runs_latex(runs, true));
        }
        ReportBlock::Bullets(items) => {
            let _ = writeln!(out, "\\begin{{itemize}}");
            for item in items {
                let _ = writeln!(out, "  \\item {}", render_runs_latex(item, true));
            }
            let _ = writeln!(out, "\\end{{itemize}}");
        }
        ReportBlock::Table(tbl) => {
            let _ = writeln!(out, "\\paragraph*{{{}}}", render_runs_latex(&tbl.caption, true));
            let col_spec = "l".repeat(tbl.headers.len().max(1));
            let _ = writeln!(out, "\\begin{{tabular}}{{{col_spec}}}");
            let _ = writeln!(out, "\\hline");
            let style = TableRowStyle { prefix: "", sep: " & ", suffix: " \\\\", after_header: Some("\\hline") };
            write_formatted_table_rows(out, &tbl.headers, &tbl.rows, &style, format_latex_table_cell);
            let _ = writeln!(out, "\\hline");
            let _ = writeln!(out, "\\end{{tabular}}");
            for note in &tbl.footnotes {
                let _ = writeln!(out, "\\par\\noindent\\textit{{Note:}} {}", render_runs_latex(note, true));
            }
        }
    }
}
