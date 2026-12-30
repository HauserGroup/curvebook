//! Inline scientific markup tokenizer, HTML/Markdown/LaTeX style parser, and span coalescing.

use curvebook_palette::Rgba8;

use super::entities::{lookup_greek_escape, lookup_latex_escape, lookup_roman_operator, parse_html_entity};
use super::textbox::is_valid_font_family_attr;
use super::{MAX_MARKUP_DEPTH, RichSpan, RichText, SpanScript, SpanSlope, SpanWeight, clamp_finite};

#[derive(Debug, Clone)]
pub(super) struct StyleState {
    bold_depth: usize,
    italic_depth: usize,
    underline_depth: usize,
    base_script: SpanScript,
    script_stack: Vec<SpanScript>,
    color_stack: Vec<Rgba8>,
    font_stack: Vec<String>,
    scale_stack: Vec<f64>,
    pub(super) in_math: bool,
}

impl StyleState {
    pub(super) fn from_script(base_script: SpanScript) -> Self {
        Self {
            bold_depth: 0,
            italic_depth: 0,
            underline_depth: 0,
            base_script,
            script_stack: Vec::new(),
            color_stack: Vec::new(),
            font_stack: Vec::new(),
            scale_stack: Vec::new(),
            in_math: false,
        }
    }

    fn current_weight(&self) -> SpanWeight {
        if self.bold_depth > 0 { SpanWeight::Bold } else { SpanWeight::Regular }
    }

    fn current_slope(&self) -> SpanSlope {
        if self.italic_depth > 0 { SpanSlope::Italic } else { SpanSlope::Upright }
    }

    fn current_underline(&self) -> bool {
        self.underline_depth > 0
    }

    fn current_script(&self) -> SpanScript {
        self.script_stack.last().copied().unwrap_or(self.base_script)
    }

    fn with_script(&self, script: SpanScript) -> Self {
        Self {
            bold_depth: self.bold_depth,
            italic_depth: self.italic_depth,
            underline_depth: self.underline_depth,
            base_script: script,
            script_stack: Vec::new(),
            color_stack: self.color_stack.clone(),
            font_stack: self.font_stack.clone(),
            scale_stack: self.scale_stack.clone(),
            in_math: self.in_math,
        }
    }

    fn with_bold(&self) -> Self {
        Self { bold_depth: self.bold_depth.saturating_add(1), ..self.clone() }
    }

    fn with_italic(&self) -> Self {
        Self { italic_depth: self.italic_depth.saturating_add(1), ..self.clone() }
    }

    fn with_upright(&self) -> Self {
        Self { bold_depth: 0, italic_depth: 0, base_script: self.current_script(), script_stack: Vec::new(), ..self.clone() }
    }

    fn with_roman_operator(&self) -> Self {
        Self { bold_depth: self.bold_depth, italic_depth: 0, base_script: self.current_script(), script_stack: Vec::new(), ..self.clone() }
    }

    pub(super) fn with_math(&self) -> Self {
        Self { in_math: true, ..self.clone() }
    }
}

/// Parse scientific rich-text markup into [`RichText`].
///
/// Supports:
/// - Inline tags: `<b>`..`</b>`, `<i>`..`</i>`, `<sup>`..`</sup>`, `<sub>`..`</sub>` (case-insensitive).
/// - Markdown emphasis: `**bold**`, `*italic*`, `***bold italic***` (preserving unpaired significance stars).
/// - Balanced inline TeX math delimiters (`$...$` / `$$...$$`, preserving currency like `"$100"` or `"Costs $5 to $10"`).
/// - Braced and token super/subscripts: `^{...}`, `^token`, `_{...}`, `_token`.
/// - TeX-subset commands: `\frac{num}{den}`, `\sqrt{expr}`, roman operators (`\log`, `\ln`, `\exp`,
///   `\sin`, `\cos`, `\tan`, `\max`, `\min`, etc.), `\textbf{...}`, `\textit{...}`, `\text{...}`, `\mathrm{...}`,
///   plus LaTeX and HTML named Greek/math escapes (`\alpha`..`\omega`, `\Alpha`..`\Omega`, `\pm`, `\mu`,
///   `\cdot`, `\le`, `\ge`, `\times`, `\approx`, `\infty`, `\neq`, `\Delta`, `\chi`, `&alpha;`, etc.).
#[must_use]
pub fn parse_markup(input: &str) -> RichText {
    parse_markup_mode(input, false)
}

pub(super) fn parse_markup_mode(input: &str, in_math: bool) -> RichText {
    let mut spans = Vec::new();
    let mut state = StyleState::from_script(SpanScript::Baseline);
    if in_math {
        state = state.with_math();
    }
    parse_segment(input, &mut state, &mut spans, 0);
    RichText::new(spans)
}

pub(super) fn parse_segment(input: &str, state: &mut StyleState, spans: &mut Vec<RichSpan>, depth: usize) {
    if depth >= MAX_MARKUP_DEPTH {
        push_styled(spans, input, state);
        return;
    }
    let mut idx = 0usize;
    let mut prev_char: Option<char> = None;
    let mut no_more_closing = [false; 4];

    while let Some(rest) = input.get(idx..) {
        if rest.is_empty() {
            break;
        }

        if let Some((tag, consumed)) = parse_html_tag(rest) {
            apply_html_tag(tag, state);
            idx += consumed;
            prev_char = Some('>');
            continue;
        }

        let Some(ch) = rest.chars().next() else {
            break;
        };

        if ch == '\\'
            && let Some((consumed, next_prev)) = handle_backslash(rest, prev_char, state, spans, depth)
        {
            idx += consumed;
            prev_char = next_prev;
            continue;
        }

        if ch == '&'
            && let Some((decoded, consumed)) = parse_html_entity(rest)
        {
            push_styled(spans, &decoded, state);
            idx += consumed;
            prev_char = decoded.chars().last();
            continue;
        }

        if ch == '$'
            && let Some((consumed, next_prev)) = handle_dollar_math(rest, state, spans, depth)
        {
            idx += consumed;
            prev_char = next_prev;
            continue;
        }

        if ch == '*'
            && !state.in_math
            && let Some((consumed, next_prev)) = handle_asterisk_run(rest, prev_char, state, spans, depth, &mut no_more_closing)
        {
            idx += consumed;
            prev_char = next_prev;
            continue;
        }

        if (ch == '^' || ch == '_')
            && let Some((consumed, next_prev)) = handle_script_marker(input.get(..idx).unwrap_or(""), prev_char, rest, ch, state, spans, depth)
        {
            idx += consumed;
            prev_char = next_prev;
            continue;
        }

        if ch == '{'
            && state.in_math
            && let Some((inner, consumed)) = extract_braced(rest)
        {
            let mut inner_state = state.clone();
            parse_segment(inner, &mut inner_state, spans, depth + 1);
            idx += consumed;
            prev_char = Some('}');
            continue;
        }

        // Batch contiguous non-trigger characters into a single `push_styled` call (`CB-559`).
        let mut run_end = ch.len_utf8();
        let mut last_ch = ch;
        if let Some(after_first) = rest.get(run_end..) {
            for next_ch in after_first.chars() {
                if matches!(next_ch, '\\' | '<' | '&' | '$' | '*' | '^' | '_' | '{') {
                    break;
                }
                run_end += next_ch.len_utf8();
                last_ch = next_ch;
            }
        }
        if let Some(run) = rest.get(..run_end) {
            push_styled(spans, run, state);
        }
        idx += run_end;
        prev_char = Some(last_ch);
    }
}

/// Parse `#RGB`, `#RRGGBB`, or `#RRGGBBAA` hex color strings into [`Rgba8`] (`CB-520`, `CB-587`).
#[must_use]
pub fn parse_hex_rgba8(raw: &str) -> Option<Rgba8> {
    let hex = raw.trim().strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(hex.get(0..1)?, 16).ok()?;
            let g = u8::from_str_radix(hex.get(1..2)?, 16).ok()?;
            let b = u8::from_str_radix(hex.get(2..3)?, 16).ok()?;
            Some(Rgba8::rgb(r * 17, g * 17, b * 17))
        }
        6 | 8 => Rgba8::from_hex(hex),
        _ => None,
    }
}

#[derive(Debug, Clone)]
enum HtmlTag {
    BoldOpen,
    BoldClose,
    ItalicOpen,
    ItalicClose,
    UnderlineOpen,
    UnderlineClose,
    SupOpen,
    SupClose,
    SubOpen,
    SubClose,
    ColorOpen(Rgba8),
    ColorClose,
    FontOpen(String),
    FontClose,
    ScaleOpen(f64),
    ScaleClose,
    NoOp,
}

fn strip_tag_quotes(s: &str) -> &str {
    s.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or_else(|| s.trim())
}

fn parse_html_tag(rest: &str) -> Option<(HtmlTag, usize)> {
    let after = rest.strip_prefix('<')?;
    // Bound scan to 74 bytes so unclosed `<` runs stay O(1) (`CB-536`) while allowing up to
    // `MAX_FONT_ATTR_BYTES` (64 bytes) inside `<font="...">` (`CB-1797`).
    let close_pos = after.as_bytes().iter().take(74).position(|&b| b == b'>')?;
    let inner = after.get(..close_pos)?;
    if inner.is_empty() {
        return None;
    }
    let consumed = 1 + inner.len() + 1;
    let tag = if inner.eq_ignore_ascii_case("b") {
        HtmlTag::BoldOpen
    } else if inner.eq_ignore_ascii_case("/b") {
        HtmlTag::BoldClose
    } else if inner.eq_ignore_ascii_case("i") {
        HtmlTag::ItalicOpen
    } else if inner.eq_ignore_ascii_case("/i") {
        HtmlTag::ItalicClose
    } else if inner.eq_ignore_ascii_case("u") {
        HtmlTag::UnderlineOpen
    } else if inner.eq_ignore_ascii_case("/u") {
        HtmlTag::UnderlineClose
    } else if inner.eq_ignore_ascii_case("sup") {
        HtmlTag::SupOpen
    } else if inner.eq_ignore_ascii_case("/sup") {
        HtmlTag::SupClose
    } else if inner.eq_ignore_ascii_case("sub") {
        HtmlTag::SubOpen
    } else if inner.eq_ignore_ascii_case("/sub") {
        HtmlTag::SubClose
    } else if inner.eq_ignore_ascii_case("/color") {
        HtmlTag::ColorClose
    } else if inner.eq_ignore_ascii_case("/font") {
        HtmlTag::FontClose
    } else if inner.eq_ignore_ascii_case("/scale") {
        HtmlTag::ScaleClose
    } else if inner.eq_ignore_ascii_case("/align") || inner.eq_ignore_ascii_case("/size") {
        HtmlTag::NoOp
    } else if let Some((key, val)) = inner.split_once('=') {
        if key.eq_ignore_ascii_case("color") {
            HtmlTag::ColorOpen(parse_hex_rgba8(strip_tag_quotes(val))?)
        } else if key.eq_ignore_ascii_case("font") {
            let clean = strip_tag_quotes(val);
            if !is_valid_font_family_attr(clean) {
                return None;
            }
            HtmlTag::FontOpen(clean.to_owned())
        } else if key.eq_ignore_ascii_case("scale") {
            let scale = strip_tag_quotes(val).parse::<f64>().ok()?;
            if !scale.is_finite() || scale <= 0.0 {
                return None;
            }
            HtmlTag::ScaleOpen(clamp_finite(scale, 0.25, 4.0))
        } else if key.eq_ignore_ascii_case("align") {
            let clean = strip_tag_quotes(val);
            if matches!(clean.to_ascii_lowercase().as_str(), "left" | "center" | "right") {
                HtmlTag::NoOp
            } else {
                return None;
            }
        } else if key.eq_ignore_ascii_case("size") {
            let pt = strip_tag_quotes(val).parse::<f64>().ok()?;
            if pt.is_finite() && pt > 0.0 {
                HtmlTag::NoOp
            } else {
                return None;
            }
        } else {
            return None;
        }
    } else {
        return None;
    };
    Some((tag, consumed))
}

fn apply_html_tag(tag: HtmlTag, state: &mut StyleState) {
    match tag {
        HtmlTag::BoldOpen => state.bold_depth = state.bold_depth.saturating_add(1),
        HtmlTag::BoldClose => state.bold_depth = state.bold_depth.saturating_sub(1),
        HtmlTag::ItalicOpen => state.italic_depth = state.italic_depth.saturating_add(1),
        HtmlTag::ItalicClose => state.italic_depth = state.italic_depth.saturating_sub(1),
        HtmlTag::UnderlineOpen => state.underline_depth = state.underline_depth.saturating_add(1),
        HtmlTag::UnderlineClose => state.underline_depth = state.underline_depth.saturating_sub(1),
        HtmlTag::SupOpen => {
            if state.script_stack.len() < MAX_MARKUP_DEPTH {
                state.script_stack.push(SpanScript::Superscript);
            }
        }
        HtmlTag::SubOpen => {
            if state.script_stack.len() < MAX_MARKUP_DEPTH {
                state.script_stack.push(SpanScript::Subscript);
            }
        }
        HtmlTag::SupClose => pop_script_tag(state, SpanScript::Superscript),
        HtmlTag::SubClose => pop_script_tag(state, SpanScript::Subscript),
        HtmlTag::ColorOpen(rgba) => {
            if state.color_stack.len() < MAX_MARKUP_DEPTH {
                state.color_stack.push(rgba);
            }
        }
        HtmlTag::ColorClose => {
            let _ = state.color_stack.pop();
        }
        HtmlTag::FontOpen(fam) => {
            if state.font_stack.len() < MAX_MARKUP_DEPTH {
                state.font_stack.push(fam);
            }
        }
        HtmlTag::FontClose => {
            let _ = state.font_stack.pop();
        }
        HtmlTag::ScaleOpen(sc) => {
            if state.scale_stack.len() < MAX_MARKUP_DEPTH {
                state.scale_stack.push(sc);
            }
        }
        HtmlTag::ScaleClose => {
            let _ = state.scale_stack.pop();
        }
        HtmlTag::NoOp => {}
    }
}

fn pop_script_tag(state: &mut StyleState, target: SpanScript) {
    if state.script_stack.last().copied() == Some(target) {
        let _ = state.script_stack.pop();
    } else if let Some(pos) = state.script_stack.iter().rposition(|&s| s == target) {
        let _ = state.script_stack.try_remove(pos);
    }
}

fn handle_backslash(
    rest: &str,
    prev_char: Option<char>,
    state: &StyleState,
    spans: &mut Vec<RichSpan>,
    depth: usize,
) -> Option<(usize, Option<char>)> {
    let after = rest.get(1..)?;
    let first = after.chars().next()?;

    if first.is_ascii_alphabetic() {
        let name_len = after.bytes().take_while(u8::is_ascii_alphabetic).count();
        let (name, tail) = after.split_at_checked(name_len)?;

        if matches!(name, "frac" | "dfrac" | "tfrac")
            && let Some((num, den, args_consumed)) = extract_frac_args(tail)
        {
            let total_consumed = 1 + name_len + args_consumed;
            let after_frac = rest.get(total_consumed..).unwrap_or("");
            let touches_neighbor = prev_char.is_some_and(char::is_alphanumeric) || starts_with_alphanumeric_token(after_frac);
            return emit_parsed_fraction(num, den, state, spans, depth, total_consumed, touches_neighbor);
        }

        if name == "sqrt"
            && let Some((inner, brace_consumed)) = extract_braced_opt_ws(tail)
        {
            return emit_parsed_sqrt(inner, state, spans, depth, 1 + name_len + brace_consumed);
        }

        if matches!(name, "textbf" | "mathbf" | "textit" | "mathit" | "text" | "mathrm" | "textrm" | "operatorname" | "mbox")
            && let Some((inner, brace_consumed)) = extract_braced_opt_ws(tail)
        {
            let mut inner_state = match name {
                "textbf" | "mathbf" => state.with_bold(),
                "textit" | "mathit" => state.with_italic(),
                _ => state.with_upright(),
            };
            parse_segment(inner, &mut inner_state, spans, depth + 1);
            return Some((1 + name_len + brace_consumed, Some('}')));
        }

        if matches!(name, "left" | "right")
            && let Some((delim, delim_consumed)) = parse_tex_delimiter_token(tail)
        {
            let delim_str = delim.as_str();
            push_styled(spans, delim_str, state);
            return Some((1 + name_len + delim_consumed, delim_str.chars().last()));
        }

        if let Some(op) = lookup_roman_operator(name) {
            let op_state = state.with_roman_operator();
            push_styled(spans, op, &op_state);
            return Some((1 + name_len, op.chars().last()));
        }

        if let Some(sym) = lookup_latex_escape(name) {
            let empty_group =
                if matches!(name, "textbackslash" | "textless" | "textgreater" | "textdegree" | "percent") && tail.starts_with("{}") { 2 } else { 0 };
            push_styled(spans, sym, state);
            return Some((1 + name_len + empty_group, sym.chars().last()));
        }

        return None;
    }

    if matches!(first, '\\' | '{' | '}' | '^' | '_' | '*' | '<' | '>' | '&' | '%' | '$' | '#') {
        let mut buf = [0u8; 4];
        let s = first.encode_utf8(&mut buf);
        push_styled(spans, s, state);
        return Some((1 + first.len_utf8(), Some(first)));
    }

    if matches!(first, ',' | ';' | ':' | ' ') {
        push_styled(spans, " ", state);
        return Some((1 + first.len_utf8(), Some(' ')));
    }

    if first == '!' {
        return Some((2, None));
    }

    None
}

fn handle_dollar_math(rest: &str, state: &StyleState, spans: &mut Vec<RichSpan>, depth: usize) -> Option<(usize, Option<char>)> {
    let delim_len = if rest.starts_with("$$") { 2 } else { 1 };
    let (inner, consumed) = match_balanced_math_delimiters(rest, delim_len)?;
    let mut math_state = state.with_math();
    parse_segment(inner, &mut math_state, spans, depth + 1);
    Some((consumed, Some('$')))
}

/// Match balanced `$...$` (`delim_len == 1`) or `$$...$$` (`delim_len == 2`) math delimiters
/// at the start of `rest`, rejecting currency literals like `"$100"` or `"Costs $5 to $10"`.
///
/// Returns `(inner_slice, total_bytes_consumed)` when balanced math-mode content is found.
#[must_use]
pub fn match_balanced_math_delimiters(rest: &str, delim_len: usize) -> Option<(&str, usize)> {
    let after_open = rest.get(delim_len..)?;
    if delim_len == 1 && after_open.starts_with('$') {
        return None;
    }

    let bytes = after_open.as_bytes();
    let mut i = 0usize;
    let mut brace_depth = 0usize;

    while i < bytes.len() {
        let slice = after_open.get(i..)?;
        let ch = slice.chars().next()?;
        if ch == '\\' {
            i += 1;
            if let Some(next_ch) = after_open.get(i..).and_then(|s| s.chars().next()) {
                i += next_ch.len_utf8();
            }
            continue;
        }
        if ch == '{' {
            brace_depth += 1;
            if brace_depth > MAX_MARKUP_DEPTH {
                return None;
            }
            i += 1;
            continue;
        }
        if ch == '}' {
            if brace_depth == 0 {
                return None;
            }
            brace_depth -= 1;
            i += 1;
            continue;
        }
        if brace_depth == 0 && ((delim_len == 1 && ch == '$') || (delim_len == 2 && slice.starts_with("$$"))) {
            let inner = after_open.get(..i)?;
            let after_close = after_open.get(i + delim_len..)?;
            if is_math_mode_content(inner, after_close) {
                return Some((inner, delim_len + i + delim_len));
            }
            return None;
        }
        i += ch.len_utf8();
    }

    None
}

fn has_balanced_parens(s: &str) -> bool {
    let mut depth = 0usize;
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            if depth == 0 {
                return false;
            }
            depth -= 1;
        }
    }
    depth == 0
}

fn is_math_mode_content(inner: &str, after_close: &str) -> bool {
    if inner.trim().is_empty() {
        return false;
    }
    if !has_balanced_parens(inner) {
        return false;
    }
    if after_close.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    if inner.ends_with(char::is_whitespace) && after_close.chars().next().is_some_and(char::is_alphanumeric) {
        return false;
    }
    has_math_indicator(inner) || is_pure_math_identifier(inner)
}

fn has_math_indicator(s: &str) -> bool {
    s.chars().any(is_math_indicator_char)
}

const fn is_math_indicator_char(ch: char) -> bool {
    if matches!(ch, '=' | '\\' | '^' | '_' | '+' | '-' | '/' | '*' | '<' | '>' | '{' | '}') {
        return true;
    }
    let cp = ch as u32;
    matches!(
        cp,
        0x00B0..=0x00B3 | 0x00B5 | 0x00B7 | 0x00B9 | 0x00D7 | 0x00F7 | 0x0370..=0x03FF | 0x2032..=0x2033 | 0x2190..=0x22FF
    )
}

fn is_pure_math_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic() && chars.all(|c| c.is_ascii_alphanumeric() || c == '\'')
}

fn handle_asterisk_run(
    rest: &str,
    prev_char: Option<char>,
    state: &StyleState,
    spans: &mut Vec<RichSpan>,
    depth: usize,
    no_more_closing: &mut [bool; 4],
) -> Option<(usize, Option<char>)> {
    let run_len = rest.bytes().take_while(|&b| b == b'*').count();
    let after_open = rest.get(run_len..)?;
    let next_char = after_open.chars().next()?;

    if run_len >= 4 || next_char.is_whitespace() || next_char == '*' {
        return None;
    }
    // A star run immediately before punctuation (e.g. `Drug A*, Drug B*` or `IC50*, EC50*`)
    // may open emphasis only at the start of text or after whitespace/punctuation, never after
    // a word character (`CB-1789`).
    if !next_char.is_alphanumeric() && prev_char.is_some_and(char::is_alphanumeric) {
        return None;
    }

    if no_more_closing.get(run_len).copied().unwrap_or(false) {
        return None;
    }

    let (needed, exact) = match run_len {
        3 => (3, true),
        2 | 1 => {
            if prev_char.is_some_and(|c| c.is_ascii_digit()) && next_char.is_ascii_digit() {
                return None;
            }
            (run_len, false)
        }
        _ => return None,
    };

    let Some(close_offset) = find_closing_star_run(after_open, needed, exact) else {
        if let Some(slot) = no_more_closing.get_mut(run_len) {
            *slot = true;
        }
        return None;
    };

    let inner = after_open.get(..close_offset)?;
    let mut inner_state = match run_len {
        3 => state.with_bold().with_italic(),
        2 => state.with_bold(),
        _ => state.with_italic(),
    };
    parse_segment(inner, &mut inner_state, spans, depth + 1);
    Some((run_len + close_offset + run_len, Some('*')))
}

fn find_closing_star_run(s: &str, needed: usize, exact: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' {
            i += 1;
            if let Some(ch) = s.get(i..).and_then(|sub| sub.chars().next()) {
                i += ch.len_utf8();
            }
            continue;
        }
        if b != b'*' {
            let Some(ch) = s.get(i..).and_then(|sub| sub.chars().next()) else {
                break;
            };
            i += ch.len_utf8();
            continue;
        }
        let run_len = bytes.get(i..).map_or(0, |tail| tail.iter().take_while(|&&byte| byte == b'*').count());
        let prev_non_space = i > 0 && s.get(..i).and_then(|sub| sub.chars().next_back()).is_some_and(|c| !c.is_whitespace() && c != '*');
        let len_matches = if exact { run_len == needed } else { run_len == needed || (needed == 2 && run_len == 3) };
        if prev_non_space && len_matches {
            let offset = if needed == 2 && run_len == 3 { i + 1 } else { i };
            return Some(offset);
        }
        i += run_len;
    }
    None
}

fn bare_subscript_allowed(prefix: &str, prev_char: Option<char>, token: &str, after_token: &str) -> bool {
    if after_token.starts_with('_') {
        return false;
    }
    // Inspect at most 3 trailing chars on the stack to keep underscore-heavy inputs O(1) (`CB-535`).
    let mut trailing = ['\0'; 2];
    let mut len = 0usize;
    for ch in prefix.chars().rev() {
        if ch == '_' {
            return false;
        }
        if !ch.is_alphanumeric() {
            break;
        }
        if len == 2 {
            return false;
        }
        if let Some(slot) = trailing.get_mut(len) {
            *slot = ch;
        }
        len += 1;
    }
    match len {
        0 => matches!(prev_char, Some('}' | ')' | ']')),
        1 => true,
        2 => {
            let pair = (trailing[1], trailing[0]);
            if pair == ('p', 'K') && matches!(token, "a" | "b") {
                return true;
            }
            let token_starts_digit = token.chars().next().is_some_and(|c| c.is_ascii_digit());
            token_starts_digit
                && matches!(
                    pair,
                    ('E', 'C')
                        | ('I', 'C')
                        | ('L', 'D')
                        | ('L', 'C')
                        | ('G', 'I')
                        | ('E', 'D')
                        | ('C', 'O')
                        | ('S', 'O')
                        | ('N', 'O')
                        | ('N', 'H')
                        | ('P', 'O')
                        | ('C', 'a')
                        | ('M', 'g')
                        | ('F', 'e')
                        | ('N', 'a')
                        | ('Z', 'n')
                        | ('C', 'u')
                        | ('M', 'n')
                        | ('A', 'l')
                )
        }
        _ => false,
    }
}

fn handle_script_marker(
    prefix: &str,
    prev_char: Option<char>,
    rest: &str,
    marker: char,
    state: &StyleState,
    spans: &mut Vec<RichSpan>,
    depth: usize,
) -> Option<(usize, Option<char>)> {
    let target_script = if marker == '^' { SpanScript::Superscript } else { SpanScript::Subscript };
    let after = rest.get(1..)?;
    let first = after.chars().next()?;

    if first == '{' {
        let (inner, consumed) = extract_braced(after)?;
        let mut inner_state = state.with_script(target_script).with_math();
        parse_segment(inner, &mut inner_state, spans, depth + 1);
        return Some((1 + consumed, Some('}')));
    }

    if first == '\\' {
        let after_bs = after.get(1..)?;
        if after_bs.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            let script_state = state.with_script(target_script);
            let (consumed, next_prev) = handle_backslash(after, None, &script_state, spans, depth + 1)?;
            return Some((1 + consumed, next_prev));
        }
        return None;
    }

    let token_len = scan_script_token(after, marker)?;
    let token = after.get(..token_len)?;
    let after_token = after.get(token_len..).unwrap_or("");
    if marker == '_' && !state.in_math && !bare_subscript_allowed(prefix, prev_char, token, after_token) {
        return None;
    }
    let script_state = state.with_script(target_script);
    push_styled(spans, token, &script_state);
    Some((1 + token_len, token.chars().last()))
}

fn scan_script_token(after: &str, marker: char) -> Option<usize> {
    let mut chars = after.char_indices();
    let (_, first) = chars.next()?;

    let (mut end, numeric_token) = if first == '-' || first == '\u{2212}' {
        let (_, second) = chars.next()?;
        if !second.is_alphanumeric() {
            return None;
        }
        (first.len_utf8() + second.len_utf8(), second.is_ascii_digit())
    } else if first.is_ascii_digit() {
        (first.len_utf8(), true)
    } else if first.is_alphanumeric() {
        (first.len_utf8(), false)
    } else {
        return None;
    };

    if numeric_token {
        let mut seen_decimal = false;
        for (idx, ch) in chars {
            if ch.is_ascii_digit() {
                end = idx + ch.len_utf8();
            } else if ch == '.' && !seen_decimal && after.get(idx + 1..).and_then(|s| s.chars().next()).is_some_and(|c| c.is_ascii_digit()) {
                seen_decimal = true;
                end = idx + 1;
            } else {
                break;
            }
        }
        if marker == '^'
            && let Some(tail) = after.get(end..)
            && let Some(sign) = tail.chars().next()
            && matches!(sign, '+' | '-' | '\u{2212}')
            && tail.get(sign.len_utf8()..).and_then(|s| s.chars().next()).is_none_or(|c| !c.is_alphanumeric())
        {
            end += sign.len_utf8();
        }
    } else {
        for (_, ch) in chars {
            if ch.is_alphanumeric() {
                end += ch.len_utf8();
            } else {
                break;
            }
        }
    }
    Some(end)
}

/// Extract a balanced `{...}` group starting at index 0 of `s`, respecting `\` escapes and
/// `MAX_MARKUP_DEPTH`. Returns `(inner_slice, bytes_consumed)`.
#[must_use]
pub fn extract_braced(s: &str) -> Option<(&str, usize)> {
    if !s.starts_with('{') {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '{' {
            depth += 1;
            if depth > MAX_MARKUP_DEPTH {
                return None;
            }
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some((s.get(1..idx)?, idx + 1));
            }
        }
    }
    None
}

/// Extract a balanced `{...}` group after skipping optional leading spaces or tabs.
/// Returns `(inner_slice, total_bytes_consumed)`.
#[must_use]
pub fn extract_braced_opt_ws(s: &str) -> Option<(&str, usize)> {
    let trimmed = s.trim_start_matches([' ', '\t']);
    let ws_len = s.len() - trimmed.len();
    let (inner, consumed) = extract_braced(trimmed)?;
    Some((inner, ws_len + consumed))
}

pub(super) fn extract_frac_args(s: &str) -> Option<(&str, &str, usize)> {
    let (num, num_consumed) = extract_braced_opt_ws(s)?;
    let (den, den_consumed) = extract_braced_opt_ws(s.get(num_consumed..)?)?;
    Some((num, den, num_consumed + den_consumed))
}

pub(super) fn trim_horiz_ws_nonempty(s: &str) -> &str {
    let trimmed = s.trim_matches([' ', '\t']);
    if trimmed.is_empty() { s } else { trimmed }
}

fn spans_plain_text(spans: &[RichSpan]) -> String {
    let mut out = String::new();
    for span in spans {
        out.push_str(&span.text);
    }
    out
}

fn is_enclosed_in_parens(s: &str) -> bool {
    if !(s.starts_with('(') && s.ends_with(')')) {
        return false;
    }
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return idx + ch.len_utf8() == s.len();
                }
            }
            _ => {}
        }
    }
    false
}

fn is_simple_fraction_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '.' | '\u{2032}' | '\u{2033}')
}

fn needs_fraction_parens(spans: &[RichSpan]) -> bool {
    let plain = spans_plain_text(spans);
    if plain.is_empty() {
        return true;
    }
    if is_enclosed_in_parens(&plain) {
        return false;
    }
    !(plain.chars().all(is_simple_fraction_char) && plain.chars().any(char::is_alphanumeric))
}

fn starts_with_alphanumeric_token(after: &str) -> bool {
    let Some(first) = after.chars().next() else {
        return false;
    };
    if first.is_alphanumeric() {
        return true;
    }
    if first == '\\'
        && let Some(tail) = after.get(1..)
    {
        let name_len = tail.bytes().take_while(u8::is_ascii_alphabetic).count();
        if let Some(name) = tail.get(..name_len) {
            return lookup_greek_escape(name).is_some();
        }
    }
    false
}

fn is_pure_number_token(s: &str) -> bool {
    let mut saw_digit = false;
    let mut saw_dot = false;
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            saw_digit = true;
        } else if ch == '.' && !saw_dot {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_digit
}

fn needs_denominator_parens(spans: &[RichSpan], base_script: SpanScript) -> bool {
    if needs_fraction_parens(spans) {
        return true;
    }
    let plain = spans_plain_text(spans);
    if is_enclosed_in_parens(&plain) {
        return false;
    }
    let mut base_chars = String::new();
    for span in spans {
        if span.script == base_script {
            for ch in span.text.chars() {
                if !matches!(ch, '\u{2032}' | '\u{2033}') {
                    base_chars.push(ch);
                }
            }
        }
    }
    if base_chars.is_empty() || is_pure_number_token(&base_chars) || base_chars.chars().count() == 1 {
        return false;
    }
    // Multiple adjacent factors in the denominator (e.g. `2x`, `2π`, `ab`) require parentheses
    // so `\frac{1}{2x}` renders as `1/(2x)` rather than `1/2x` (`CB-1791`).
    true
}

fn emit_parsed_fraction(
    num: &str,
    den: &str,
    state: &StyleState,
    spans: &mut Vec<RichSpan>,
    depth: usize,
    total_consumed: usize,
    touches_neighbor: bool,
) -> Option<(usize, Option<char>)> {
    let mut num_state = state.with_math();
    let mut num_spans = Vec::new();
    parse_segment(trim_horiz_ws_nonempty(num), &mut num_state, &mut num_spans, depth + 1);
    let mut den_state = state.with_math();
    let mut den_spans = Vec::new();
    parse_segment(trim_horiz_ws_nonempty(den), &mut den_state, &mut den_spans, depth + 1);

    let wrap_num = needs_fraction_parens(&num_spans);
    let wrap_den = needs_denominator_parens(&den_spans, state.current_script());

    if touches_neighbor {
        push_styled(spans, "(", state);
    }
    if wrap_num {
        push_styled(spans, "(", state);
    }
    for span in num_spans {
        push_rich_span(spans, span);
    }
    if wrap_num {
        push_styled(spans, ")", state);
    }
    push_styled(spans, "/", state);
    if wrap_den {
        push_styled(spans, "(", state);
    }
    for span in den_spans {
        push_rich_span(spans, span);
    }
    if wrap_den {
        push_styled(spans, ")", state);
    }
    if touches_neighbor {
        push_styled(spans, ")", state);
    }

    let last_ch = spans.last().and_then(|s| s.text.chars().last());
    Some((total_consumed, last_ch))
}

fn emit_parsed_sqrt(
    inner: &str,
    state: &StyleState,
    spans: &mut Vec<RichSpan>,
    depth: usize,
    total_consumed: usize,
) -> Option<(usize, Option<char>)> {
    let mut math_state = state.with_math();
    let mut inner_spans = Vec::new();
    parse_segment(trim_horiz_ws_nonempty(inner), &mut math_state, &mut inner_spans, depth + 1);

    push_styled(spans, "\u{221A}", state);
    let plain = spans_plain_text(&inner_spans);
    if !plain.is_empty() {
        let single_token = inner_spans.len() == 1 && plain.chars().count() == 1 && plain.chars().all(char::is_alphanumeric);
        let wrap = !single_token && !is_enclosed_in_parens(&plain);
        if wrap {
            push_styled(spans, "(", state);
        }
        for span in inner_spans {
            push_rich_span(spans, span);
        }
        if wrap {
            push_styled(spans, ")", state);
        }
    }

    let last_ch = spans.last().and_then(|s| s.text.chars().last());
    Some((total_consumed, last_ch))
}

/// Recognized TeX `\left` / `\right` delimiter token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexDelimiter {
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,
    LeftBrace,
    RightBrace,
    Pipe,
    DoublePipe,
    Null,
}

impl TexDelimiter {
    /// Rendered Unicode text for inline markup flattening (`""` for null delimiter `.`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LeftParen => "(",
            Self::RightParen => ")",
            Self::LeftBracket => "[",
            Self::RightBracket => "]",
            Self::LeftBrace => "{",
            Self::RightBrace => "}",
            Self::Pipe => "|",
            Self::DoublePipe => "\u{2016}",
            Self::Null => "",
        }
    }
}

/// Parse a TeX delimiter token following `\left` or `\right` (skipping leading horizontal whitespace).
#[must_use]
pub fn parse_tex_delimiter_token(s: &str) -> Option<(TexDelimiter, usize)> {
    let trimmed = s.trim_start_matches([' ', '\t']);
    let ws = s.len() - trimmed.len();
    let (delim, len) = if trimmed.starts_with('(') {
        (TexDelimiter::LeftParen, 1)
    } else if trimmed.starts_with(')') {
        (TexDelimiter::RightParen, 1)
    } else if trimmed.starts_with('[') {
        (TexDelimiter::LeftBracket, 1)
    } else if trimmed.starts_with(']') {
        (TexDelimiter::RightBracket, 1)
    } else if trimmed.starts_with('|') {
        (TexDelimiter::Pipe, 1)
    } else if trimmed.starts_with('.') {
        (TexDelimiter::Null, 1)
    } else if trimmed.starts_with("\\{") {
        (TexDelimiter::LeftBrace, 2)
    } else if trimmed.starts_with("\\}") {
        (TexDelimiter::RightBrace, 2)
    } else if trimmed.starts_with("\\|") {
        (TexDelimiter::DoublePipe, 2)
    } else {
        return None;
    };
    Some((delim, ws + len))
}

pub(super) fn push_rich_span(spans: &mut Vec<RichSpan>, span: RichSpan) {
    if span.text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.script == span.script
        && last.weight == span.weight
        && last.slope == span.slope
        && last.underline == span.underline
        && last.color == span.color
        && last.font_family == span.font_family
        && (last.scale - span.scale).abs() <= 1e-9
    {
        last.text.push_str(&span.text);
        return;
    }
    spans.push(span);
}

fn push_styled(spans: &mut Vec<RichSpan>, text: &str, state: &StyleState) {
    if text.is_empty() {
        return;
    }
    let script = state.current_script();
    let base_scale = state.scale_stack.last().copied().unwrap_or(1.0);
    let script_scale = match script {
        SpanScript::Baseline => 1.0,
        SpanScript::Superscript | SpanScript::Subscript => 0.7,
    };
    push_rich_span(
        spans,
        RichSpan {
            text: text.to_owned(),
            script,
            weight: state.current_weight(),
            slope: state.current_slope(),
            underline: state.current_underline(),
            color: state.color_stack.last().copied(),
            font_family: state.font_stack.last().cloned(),
            scale: base_scale * script_scale,
        },
    );
}
