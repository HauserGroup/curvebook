use quick_xml::events::{BytesEnd, BytesRef, BytesStart, Event};
use quick_xml::{Reader as XmlReader, XmlVersion};

use super::SvgError;
use super::format::is_valid_xml_char;
use crate::SVG_XMLNS;

#[derive(Default)]
struct TagValidationState {
    root_seen: bool,
    root_closed: bool,
    has_xmlns: bool,
    has_viewbox: bool,
    depth: usize,
}

/// Verify well-formed SVG XML structure: balanced tags, `<svg>` root with standard `xmlns` and
/// `viewBox`, valid XML entities, and finite numeric SVG attributes.
///
/// # Errors
/// Returns [`SvgError::ValidationFailed`] on structural, namespace, balance, or non-finite
/// attribute errors.
pub fn validate_svg_structure(svg: &str) -> Result<(), SvgError> {
    if svg.trim().is_empty() {
        return Err(SvgError::ValidationFailed { message: String::from("SVG content is empty") });
    }
    if let Some(bad_ch) = svg.chars().find(|&c| !is_valid_xml_char(c)) {
        return Err(SvgError::ValidationFailed { message: format!("forbidden XML 1.0 character U+{:04X} in SVG content", bad_ch as u32) });
    }

    let mut reader = XmlReader::from_str(svg);
    reader.config_mut().enable_all_checks(true);

    let mut state = TagValidationState::default();
    loop {
        let event = reader.read_event().map_err(|err| SvgError::ValidationFailed { message: format!("malformed SVG XML: {err}") })?;
        match event {
            Event::Start(start) => validate_start_tag(&start, false, &mut state)?,
            Event::Empty(empty) => validate_start_tag(&empty, true, &mut state)?,
            Event::End(end) => validate_end_tag(&end, &mut state)?,
            Event::Text(text) => {
                let decoded: &str = text.as_ref();
                if (!state.root_seen || state.root_closed) && !decoded.trim().is_empty() {
                    return Err(SvgError::ValidationFailed { message: String::from("unexpected character data outside <svg> root") });
                }
            }
            Event::GeneralRef(entity) => validate_general_ref(&entity, &state)?,
            Event::CData(_) => {
                if !state.root_seen || state.root_closed {
                    return Err(SvgError::ValidationFailed { message: String::from("CDATA outside <svg> root") });
                }
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
            Event::Eof => break,
        }
    }

    if !state.root_seen || !state.root_closed || state.depth != 0 {
        return Err(SvgError::ValidationFailed { message: String::from("unclosed or missing <svg> root element") });
    }
    if !state.has_xmlns {
        return Err(SvgError::ValidationFailed { message: String::from("missing standard SVG XML namespace") });
    }
    if !state.has_viewbox {
        return Err(SvgError::ValidationFailed { message: String::from("missing viewBox attribute") });
    }
    Ok(())
}

fn validate_start_tag(start: &BytesStart<'_>, self_closing: bool, state: &mut TagValidationState) -> Result<(), SvgError> {
    if state.root_closed {
        return Err(SvgError::ValidationFailed { message: String::from("unexpected element after closing </svg>") });
    }
    let qname = start.name();
    let tag_name: &str = qname.as_ref();
    if !is_valid_xml_name(tag_name) {
        return Err(SvgError::ValidationFailed { message: format!("invalid XML tag name `{tag_name}`") });
    }
    let is_root = if !state.root_seen {
        if tag_name != "svg" {
            return Err(SvgError::ValidationFailed { message: format!("missing <svg> root element (found <{tag_name}>)") });
        }
        state.root_seen = true;
        true
    } else {
        false
    };

    validate_tag_attributes(start, is_root, state)?;

    if !self_closing {
        state.depth = state.depth.saturating_add(1);
    } else if is_root {
        state.root_closed = true;
    }
    Ok(())
}

fn validate_end_tag(end: &BytesEnd<'_>, state: &mut TagValidationState) -> Result<(), SvgError> {
    let qname = end.name();
    let name: &str = qname.as_ref();
    if !is_valid_xml_name(name) {
        return Err(SvgError::ValidationFailed { message: format!("invalid closing tag name `{name}`") });
    }
    let Some(next_depth) = state.depth.checked_sub(1) else {
        return Err(SvgError::ValidationFailed { message: format!("mismatched closing tag </{name}>") });
    };
    state.depth = next_depth;
    if state.depth == 0 {
        state.root_closed = true;
    }
    Ok(())
}

fn validate_general_ref(entity: &BytesRef<'_>, state: &TagValidationState) -> Result<(), SvgError> {
    if !state.root_seen || state.root_closed {
        return Err(SvgError::ValidationFailed { message: String::from("unexpected character data outside <svg> root") });
    }
    match entity.resolve_char_ref() {
        Ok(Some(ch)) => {
            if !is_valid_xml_char(ch) {
                return Err(SvgError::ValidationFailed { message: format!("invalid XML numeric character reference U+{:04X}", ch as u32) });
            }
            Ok(())
        }
        Ok(None) => {
            let name: &str = entity.as_ref();
            if name.is_empty() || name.chars().any(|c| c.is_ascii_whitespace() || c == '&' || c == '<') {
                return Err(SvgError::ValidationFailed { message: String::from("malformed XML entity reference") });
            }
            Ok(())
        }
        Err(err) => Err(SvgError::ValidationFailed { message: format!("invalid XML numeric character reference: {err}") }),
    }
}

fn validate_tag_attributes(start: &BytesStart<'_>, is_root: bool, state: &mut TagValidationState) -> Result<(), SvgError> {
    for raw_attr in start.attributes().with_checks(true) {
        let attr = raw_attr.map_err(|err| SvgError::ValidationFailed { message: format!("malformed XML attribute: {err}") })?;
        let name: &str = attr.key.as_ref();
        if !is_valid_xml_name(name) {
            return Err(SvgError::ValidationFailed { message: format!("invalid XML attribute name `{name}`") });
        }
        if attr.value.contains('<') {
            return Err(SvgError::ValidationFailed { message: String::from("unescaped '<' inside attribute value") });
        }
        let val = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|err| SvgError::ValidationFailed { message: format!("invalid XML attribute `{name}`: {err}") })?;
        if let Some(bad_ch) = val.chars().find(|&c| !is_valid_xml_char(c)) {
            return Err(SvgError::ValidationFailed {
                message: format!("invalid XML numeric character reference U+{:04X} in attribute `{name}`", bad_ch as u32),
            });
        }
        if is_root {
            if name == "xmlns" {
                if val.as_ref() != SVG_XMLNS {
                    return Err(SvgError::ValidationFailed { message: String::from("missing standard SVG XML namespace") });
                }
                state.has_xmlns = true;
            } else if name == "viewBox" {
                state.has_viewbox = true;
            }
        }
        validate_attribute_value(name, val.as_ref())?;
    }
    Ok(())
}

fn validate_attribute_value(name: &str, val: &str) -> Result<(), SvgError> {
    match name {
        "viewBox" => validate_viewbox_attr(val),
        "width" | "height" | "font-size" | "stroke-width" | "r" | "rx" | "ry" => validate_length_list(val, false, name),
        "x" | "y" | "dx" | "dy" | "x1" | "y1" | "x2" | "y2" | "cx" | "cy" => validate_length_list(val, true, name),
        "fill-opacity" | "stroke-opacity" | "opacity" => validate_finite_number_list(val, false, name),
        "stroke-dasharray" => {
            if val.trim() == "none" {
                Ok(())
            } else {
                validate_finite_number_list(val, false, name)
            }
        }
        "d" => validate_path_data(val),
        "transform" => validate_transform_attr(val),
        _ => Ok(()),
    }
}

fn validate_viewbox_attr(val: &str) -> Result<(), SvgError> {
    let nums = parse_number_tokens(val, "viewBox")?;
    if nums.len() != 4 {
        return Err(SvgError::ValidationFailed { message: String::from("viewBox must contain 4 finite numbers") });
    }
    let w = nums.get(2).copied().unwrap_or(-1.0);
    let h = nums.get(3).copied().unwrap_or(-1.0);
    if w < 0.0 || h < 0.0 {
        return Err(SvgError::ValidationFailed { message: String::from("viewBox width and height must be non-negative") });
    }
    Ok(())
}

fn validate_length_list(val: &str, allow_negative: bool, attr: &str) -> Result<(), SvgError> {
    let mut found = false;
    for raw in val.split(|c: char| c.is_ascii_whitespace() || c == ',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        found = true;
        let num_part = strip_svg_unit(token);
        let parsed: f64 =
            num_part.parse().map_err(|_| SvgError::ValidationFailed { message: format!("invalid numeric `{attr}` attribute `{val}`") })?;
        if !parsed.is_finite() || (!allow_negative && parsed < 0.0) {
            return Err(SvgError::ValidationFailed { message: format!("non-finite or negative `{attr}` attribute `{val}`") });
        }
    }
    if !found {
        return Err(SvgError::ValidationFailed { message: format!("empty `{attr}` attribute") });
    }
    Ok(())
}

fn validate_finite_number_list(val: &str, allow_negative: bool, attr: &str) -> Result<(), SvgError> {
    let nums = parse_number_tokens(val, attr)?;
    if nums.is_empty() {
        return Err(SvgError::ValidationFailed { message: format!("empty numeric `{attr}` attribute") });
    }
    if !allow_negative && nums.iter().any(|&v| v < 0.0) {
        return Err(SvgError::ValidationFailed { message: format!("negative `{attr}` attribute `{val}`") });
    }
    Ok(())
}

fn parse_number_tokens(val: &str, attr: &str) -> Result<Vec<f64>, SvgError> {
    let mut nums = Vec::new();
    for raw in val.split(|c: char| c.is_ascii_whitespace() || c == ',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let parsed: f64 = token.parse().map_err(|_| SvgError::ValidationFailed { message: format!("invalid numeric `{attr}` value `{token}`") })?;
        if !parsed.is_finite() {
            return Err(SvgError::ValidationFailed { message: format!("non-finite `{attr}` value `{token}`") });
        }
        nums.push(parsed);
    }
    Ok(nums)
}

fn validate_path_data(d: &str) -> Result<(), SvgError> {
    let is_cmd =
        |c: char| matches!(c, 'M' | 'm' | 'L' | 'l' | 'H' | 'h' | 'V' | 'v' | 'C' | 'c' | 'S' | 's' | 'Q' | 'q' | 'T' | 't' | 'A' | 'a' | 'Z' | 'z');
    for raw in d.split(|c: char| c.is_ascii_whitespace() || c == ',' || is_cmd(c)) {
        if raw.is_empty() {
            continue;
        }
        validate_compact_number_run(raw, "d")?;
    }
    Ok(())
}

fn validate_compact_number_run(run: &str, attr: &str) -> Result<(), SvgError> {
    let bytes = run.as_bytes();
    let mut start = 0usize;
    for i in 1..bytes.len() {
        let b = bytes.get(i).copied().unwrap_or_default();
        let prev = bytes.get(i - 1).copied().unwrap_or_default();
        if (b == b'+' || b == b'-') && prev != b'e' && prev != b'E' {
            let part = run.get(start..i).ok_or_else(|| SvgError::ValidationFailed { message: format!("invalid `{attr}` slice") })?;
            parse_finite_f64(part, attr)?;
            start = i;
        }
    }
    let tail = run.get(start..).ok_or_else(|| SvgError::ValidationFailed { message: format!("invalid `{attr}` tail") })?;
    parse_finite_f64(tail, attr)?;
    Ok(())
}

fn parse_finite_f64(token: &str, attr: &str) -> Result<f64, SvgError> {
    let parsed: f64 = token.parse().map_err(|_| SvgError::ValidationFailed { message: format!("invalid `{attr}` token `{token}`") })?;
    if !parsed.is_finite() {
        return Err(SvgError::ValidationFailed { message: format!("non-finite `{attr}` value `{token}`") });
    }
    Ok(parsed)
}

fn validate_transform_attr(t: &str) -> Result<(), SvgError> {
    let mut rest = t.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or_else(|| SvgError::ValidationFailed { message: format!("malformed transform `{t}`") })?;
        let fname = rest.get(..open).map_or("", str::trim);
        if fname.is_empty() || !fname.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(SvgError::ValidationFailed { message: format!("invalid transform function `{fname}`") });
        }
        let after_open = rest.get(open + 1..).ok_or_else(|| SvgError::ValidationFailed { message: format!("malformed transform `{t}`") })?;
        let close = after_open.find(')').ok_or_else(|| SvgError::ValidationFailed { message: format!("unclosed transform `{t}`") })?;
        let args = after_open.get(..close).unwrap_or_default();
        let nums = parse_number_tokens(args, "transform")?;
        if nums.is_empty() {
            return Err(SvgError::ValidationFailed { message: format!("empty transform arguments in `{t}`") });
        }
        rest = after_open.get(close + 1..).unwrap_or_default().trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }
    Ok(())
}

fn strip_svg_unit(token: &str) -> &str {
    for unit in ["pt", "px", "mm", "cm", "in", "pc", "em", "ex", "%"] {
        if let Some(prefix) = token.strip_suffix(unit) {
            return prefix;
        }
    }
    token
}

fn is_valid_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == ':') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}
