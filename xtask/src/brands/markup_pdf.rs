//! SVG/HTML markup, data-URI, PDF metadata, and JSON manifest brand scanners.

use crate::rust_lex::count_newlines;
use crate::scan_util::{
    HtmlEvent, HtmlWalkMode, extract_html_tag_name, line_of, line_starts, norm_rel, parse_html_tag_attributes, walk_html_events, words_has,
};
use crate::text_decode::{decode_utf8_or_utf16, decode_utf16, decode_xml_html_entities};

use super::{
    BrandHit, COMPARISON_ALLOWED_META_PHRASES, COMPARISON_ALLOWED_TEXT_PHRASES, COMPARISON_HTML_PATH, HOMEPAGE_ALLOWED_PHRASES, HOMEPAGE_HTML_PATH,
    MAX_SVG_DATA_URI_DEPTH, PrismPolicy, check_gif_metadata_checked, check_icon_container_metadata_checked, check_png_metadata_checked,
    check_raster_metadata_checked, check_single_string_with_extra, dedup_tail_hits, is_generated_docs_html_path, mask_generated_docs_html_tokens,
    mask_page_phrases, scan_suite_lines_with_scope, trailing_ascii_word,
};

pub(super) fn scan_xml_text_fragment(source: &str, start_line: usize, raw: &str, svg_title: bool, out: &mut Vec<BrandHit>) {
    let (decoded, mut prev) = (decode_xml_html_entities(raw), None::<String>);
    for (off, line_text) in decoded.lines().enumerate() {
        let pol = if svg_title { PrismPolicy::SvgTitleOrDesc(prev.as_deref()) } else { PrismPolicy::Strict };
        check_single_string_with_extra(source, start_line + off, line_text, pol, true, out);
        if svg_title {
            let last = trailing_ascii_word(line_text.trim_end());
            if !last.is_empty() {
                prev = Some(last.to_ascii_lowercase());
            }
        }
    }
}

fn percent_decode_utf8_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0usize);
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let (Some(&h), Some(&l)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(hd), Some(ld)) = (char::from(h).to_digit(16), char::from(l).to_digit(16))
        {
            out.push(((hd << 4) | ld) as u8);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn decode_base64_for_data_uri(raw: &str) -> Option<Vec<u8>> {
    let mut clean: String = raw.chars().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect();
    if clean.is_empty() {
        return None;
    }
    match clean.len() % 4 {
        0 => {}
        2 => clean.push_str("=="),
        3 => clean.push('='),
        _ => return None,
    }
    curvebook_platform::base64::decode(&clean).ok()
}

fn find_data_uri_end(decoded: &str, hit: usize, marker_len: usize, inside_attr: bool) -> usize {
    let bytes = decoded.as_bytes();
    let mut back = hit;
    while back.checked_sub(1).and_then(|k| bytes.get(k)).is_some_and(u8::is_ascii_whitespace) {
        back -= 1;
    }
    let closing_delim = match bytes.get(back.saturating_sub(1)).filter(|_| back > 0) {
        Some(b'"') => Some(b'"'),
        Some(b'\'') => Some(b'\''),
        Some(b'(') => Some(b')'),
        _ => None,
    };
    let after = decoded.get(hit + marker_len..).unwrap_or("");
    if let Some(delim) = closing_delim {
        return after.find(char::from(delim)).unwrap_or(after.len());
    }
    if inside_attr && decoded.get(..hit).unwrap_or("").trim().is_empty() {
        return after.len();
    }
    let stops: &[char] = if inside_attr { &['"', '\'', ')', ';'] } else { &['"', '\'', ')', '<', '>', ';'] };
    let stops_no_semi: &[char] = if inside_attr { &['"', '\'', ')'] } else { &['"', '\'', ')', '<', '>'] };
    after.find(stops).filter(|&sep| after.find(',').is_some_and(|comma| sep > comma)).or_else(|| after.find(stops_no_semi)).unwrap_or(after.len())
}

#[derive(Clone, Copy)]
struct MarkupDataUriCtx<'a> {
    path: &'a str,
    line_no: usize,
    depth: usize,
    fail_hard: bool,
}

fn inspect_data_uri_payload(
    ctx: MarkupDataUriCtx<'_>,
    mime: &str,
    is_base64: bool,
    raw_payload: &str,
    out: &mut Vec<BrandHit>,
) -> Result<(), String> {
    let MarkupDataUriCtx { path, line_no, depth, fail_hard } = ctx;
    let mut scan_svg = |svg_text: &str| -> Result<(), String> {
        if depth >= MAX_SVG_DATA_URI_DEPTH {
            return Err(format!("cannot scan {path}:{line_no}: nested SVG data:image/ URI depth exceeded (max {MAX_SVG_DATA_URI_DEPTH})"));
        }
        scan_suite_lines_with_scope(path, svg_text, true, out);
        out.extend(scan_markup_metadata_checked(path, svg_text, false, depth + 1, fail_hard)?);
        Ok(())
    };
    if !is_base64 {
        return if mime == "svg+xml" {
            scan_svg(&percent_decode_utf8_lossy(raw_payload))
        } else {
            Err(format!("cannot scan {path}:{line_no}: unsupported non-base64 data:image/{mime} URI"))
        };
    }
    let decoded = decode_base64_for_data_uri(raw_payload)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| format!("cannot scan {path}:{line_no}: malformed or empty base64 payload in data:image/{mime} URI"))?;
    if mime == "png" || decoded.starts_with(b"\x89PNG\r\n\x1a\n") {
        out.extend(check_png_metadata_checked(path, &decoded)?);
    } else if mime == "gif" || decoded.starts_with(b"GIF87a") || decoded.starts_with(b"GIF89a") {
        out.extend(check_gif_metadata_checked(path, &decoded)?);
    } else if matches!(mime, "x-icon" | "vnd.microsoft.icon") {
        out.extend(check_icon_container_metadata_checked(path, &decoded)?);
    } else if matches!(mime, "jpeg" | "jpg" | "webp" | "tiff" | "tif" | "avif") {
        let ext = match mime {
            "jpeg" => "jpg",
            "tiff" => "tif",
            other => other,
        };
        out.extend(check_raster_metadata_checked(path, ext, &decoded)?);
    } else if mime == "svg+xml" {
        let svg = decode_utf8_or_utf16(&decoded)?
            .ok_or_else(|| format!("cannot scan {path}:{line_no}: base64 data:image/svg+xml payload is not valid UTF-8/UTF-16"))?;
        scan_svg(&svg)?;
    } else {
        return Err(format!("cannot scan {path}:{line_no}: unrecognized data:image/{mime} payload"));
    }
    Ok(())
}

fn inspect_and_strip_data_uris(
    ctx: MarkupDataUriCtx<'_>,
    decoded: &str,
    inside_attr: bool,
    out: &mut Vec<BrandHit>,
) -> Result<Option<String>, String> {
    let MarkupDataUriCtx { path, line_no: base_line, depth, fail_hard } = ctx;
    const MARKER: &str = "data:image/";
    let lower = decoded.to_ascii_lowercase();
    if !lower.contains(MARKER) {
        return Ok(None);
    }
    let (mut stripped, mut last_copied, mut pos, mut line_no) = (String::with_capacity(decoded.len().min(4096)), 0usize, 0usize, base_line);
    while let Some(rel) = lower.get(pos..).and_then(|s| s.find(MARKER)) {
        let hit = pos + rel;
        stripped.push_str(decoded.get(last_copied..hit).unwrap_or(""));
        line_no += count_newlines(decoded.get(pos..hit).unwrap_or("").as_bytes());
        let uri_end = find_data_uri_end(decoded, hit, MARKER.len(), inside_attr);
        let after = decoded.get(hit + MARKER.len()..).unwrap_or("");
        let after_lower = lower.get(hit + MARKER.len()..).unwrap_or("");
        let (uri_body, uri_body_lower) = (after.get(..uri_end).unwrap_or(after), after_lower.get(..uri_end).unwrap_or(after_lower));
        let res = if let Some(comma_rel) = uri_body.find(',') {
            let (meta_raw, meta_lower) = (uri_body.get(..comma_rel).unwrap_or(""), uri_body_lower.get(..comma_rel).unwrap_or(""));
            check_single_string_with_extra(path, line_no, meta_raw, PrismPolicy::Strict, true, out);
            let mime = meta_lower.split(';').next().unwrap_or("").trim();
            let is_base64 = meta_lower.split(';').skip(1).any(|p| p.trim() == "base64");
            inspect_data_uri_payload(
                MarkupDataUriCtx { path, line_no, depth, fail_hard },
                mime,
                is_base64,
                uri_body.get(comma_rel + 1..).unwrap_or(""),
                out,
            )
        } else {
            Err(format!("cannot scan {path}:{line_no}: malformed data:image/ URI missing `,` payload separator"))
        };
        if let Err(err) = res {
            if fail_hard {
                return Err(err);
            }
            out.push(BrandHit { path: path.to_owned(), line: line_no, brand: "prism" });
        }
        let span_newlines = count_newlines(uri_body.as_bytes());
        stripped.push_str("data:image/stripped");
        for _ in 0..span_newlines {
            stripped.push('\n');
        }
        line_no += span_newlines;
        pos = hit + MARKER.len() + uri_end;
        last_copied = pos;
    }
    stripped.push_str(decoded.get(last_copied..).unwrap_or(""));
    Ok(Some(stripped))
}

fn scan_markup_tag_attrs(
    ctx: MarkupDataUriCtx<'_>,
    trimmed: &str,
    is_html: bool,
    is_gen_docs: bool,
    comparison_meta_used: &mut [usize; COMPARISON_ALLOWED_META_PHRASES.len()],
    out: &mut Vec<BrandHit>,
) -> Result<String, String> {
    let MarkupDataUriCtx { path: source, line_no: line, .. } = ctx;
    let raw_name = extract_html_tag_name(trimmed);
    let local = raw_name.rsplit_once(':').map_or(raw_name, |(_, l)| l).to_ascii_lowercase();
    if trimmed.starts_with('/') {
        return Ok(local);
    }
    if !is_gen_docs {
        check_single_string_with_extra(source, line, raw_name, PrismPolicy::Strict, true, out);
    }
    let attrs = parse_html_tag_attributes(trimmed);
    let is_comparison_seo_meta = is_html
        && local == "meta"
        && norm_rel(source) == COMPARISON_HTML_PATH
        && attrs.iter().any(|(k, v)| {
            (k.eq_ignore_ascii_case("name") && v.eq_ignore_ascii_case("description"))
                || (k.eq_ignore_ascii_case("property") && matches!(v.to_ascii_lowercase().as_str(), "og:title" | "og:description"))
        });
    for (k, raw_val) in attrs {
        let stripped = inspect_and_strip_data_uris(ctx, &raw_val, true, out)?;
        let val = stripped.as_deref().unwrap_or(raw_val.as_str());
        if !is_html {
            check_single_string_with_extra(source, line, &k, PrismPolicy::Strict, true, out);
            scan_xml_text_fragment(source, line, val, false, out);
        } else {
            let al = k.to_ascii_lowercase();
            let strict = matches!(al.as_str(), "aria-label" | "alt" | "title") || (local == "meta" && al == "content");
            if !strict && is_gen_docs && al == "id" && val == "format-prism" {
                continue;
            }
            let masked = if is_comparison_seo_meta && al == "content" {
                mask_page_phrases(source, COMPARISON_HTML_PATH, val, COMPARISON_ALLOWED_META_PHRASES, comparison_meta_used, "comparison_allowed_meta")
            } else {
                (!strict && is_gen_docs).then(|| mask_generated_docs_html_tokens(source, val)).flatten()
            };
            check_single_string_with_extra(source, line, masked.as_deref().unwrap_or(val), PrismPolicy::Strict, true, out);
        }
    }
    Ok(local)
}

pub(super) fn scan_markup_metadata_checked(source: &str, doc: &str, is_html: bool, depth: usize, fail_hard: bool) -> Result<Vec<BrandHit>, String> {
    if depth > MAX_SVG_DATA_URI_DEPTH {
        return Err(format!("cannot scan {source}: nested SVG data:image/ URI depth exceeded (max {MAX_SVG_DATA_URI_DEPTH})"));
    }
    let (starts, mut out, mut elem_depth, mut title_depth, mut text_start) = (line_starts(doc), Vec::new(), 0usize, 0usize, 1usize);
    let (mut buf, is_gen_docs) = (String::new(), is_html && is_generated_docs_html_path(source));
    let mut homepage_phrase_used = [0usize; HOMEPAGE_ALLOWED_PHRASES.len()];
    let mut comparison_text_used = [0usize; COMPARISON_ALLOWED_TEXT_PHRASES.len()];
    let mut comparison_meta_used = [0usize; COMPARISON_ALLOWED_META_PHRASES.len()];
    let mut flush = |sl: usize,
                     raw: &str,
                     allow_mask: bool,
                     allow_comparison_title: bool,
                     include_pre: bool,
                     out: &mut Vec<BrandHit>|
     -> Result<(), String> {
        if raw.trim().is_empty() {
            return Ok(());
        }
        let decoded = decode_xml_html_entities(raw);
        let ctx = MarkupDataUriCtx { path: source, line_no: sl, depth, fail_hard };
        let stripped = inspect_and_strip_data_uris(ctx, &decoded, false, out)?;
        let effective = stripped.as_deref().unwrap_or(decoded.as_str());
        if !is_html {
            scan_xml_text_fragment(source, sl, effective, include_pre, out);
            return Ok(());
        }
        for (off, l) in effective.lines().enumerate() {
            let cmp_text =
                |u: &mut [usize]| mask_page_phrases(source, COMPARISON_HTML_PATH, l, COMPARISON_ALLOWED_TEXT_PHRASES, u, "comparison_allowed_phrase");
            let masked = if allow_mask {
                if is_gen_docs {
                    mask_generated_docs_html_tokens(source, l)
                } else {
                    mask_page_phrases(source, HOMEPAGE_HTML_PATH, l, HOMEPAGE_ALLOWED_PHRASES, &mut homepage_phrase_used, "homepage_allowed_phrase")
                        .or_else(|| cmp_text(&mut comparison_text_used))
                }
            } else if allow_comparison_title {
                cmp_text(&mut comparison_text_used)
            } else {
                None
            };
            check_single_string_with_extra(source, sl + off, masked.as_deref().unwrap_or(l), PrismPolicy::Strict, include_pre, out);
        }
        Ok(())
    };
    let raw_tags: &[&str] = if is_html { &["script", "style"] } else { &[] };
    walk_html_events(doc, HtmlWalkMode::Lenient, raw_tags, |ev| {
        match ev {
            HtmlEvent::Text { start, text } | HtmlEvent::Cdata { start, body: text } => {
                if buf.is_empty() {
                    text_start = line_of(&starts, start);
                }
                buf.push_str(text);
            }
            HtmlEvent::Comment { start, body } => {
                flush(line_of(&starts, start), body, false, false, true, &mut out)?;
            }
            HtmlEvent::RawText { start, body, .. } => {
                flush(line_of(&starts, start), body, false, false, true, &mut out)?;
            }
            HtmlEvent::Tag { start, trimmed, is_close, self_closing, .. } => {
                flush(text_start, &buf, elem_depth == 0, title_depth > 0 && elem_depth == title_depth, is_html || elem_depth > 0, &mut out)?;
                buf.clear();
                let ctx = MarkupDataUriCtx { path: source, line_no: line_of(&starts, start), depth, fail_hard };
                let local = scan_markup_tag_attrs(ctx, trimmed, is_html, is_gen_docs, &mut comparison_meta_used, &mut out)?;
                if matches!(local.as_str(), "title" | "desc") || (is_html && local == "metadata") {
                    let delta = usize::from(!self_closing || is_html);
                    elem_depth = if is_close { elem_depth.saturating_sub(1) } else { elem_depth + delta };
                    if is_html && local == "title" {
                        title_depth = if is_close { title_depth.saturating_sub(1) } else { title_depth + delta };
                    }
                }
            }
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    flush(text_start, &buf, elem_depth == 0, title_depth > 0 && elem_depth == title_depth, is_html || elem_depth > 0, &mut out)?;
    if is_html
        && norm_rel(source) == COMPARISON_HTML_PATH
        && (comparison_text_used.iter().sum::<usize>() > 0 || comparison_meta_used.iter().sum::<usize>() > 0)
        && comparison_text_used[0] == 0
    {
        out.push(BrandHit { path: source.to_owned(), line: 1, brand: "graphpad" });
    }
    dedup_tail_hits(&mut out, 0);
    Ok(out)
}

pub fn check_svg_metadata_checked(source: &str, svg: &str) -> Result<Vec<BrandHit>, String> {
    if svg.trim().is_empty() || !svg.contains('<') {
        return Err(format!("cannot scan {source}: empty or invalid SVG markup"));
    }
    scan_markup_metadata_checked(source, svg, false, 0, true)
}

pub fn check_html_metadata_checked(source: &str, html: &str) -> Result<Vec<BrandHit>, String> {
    if html.trim().is_empty() || !html.contains('<') {
        return Err(format!("cannot scan {source}: empty or invalid HTML markup"));
    }
    scan_markup_metadata_checked(source, html, true, 0, true)
}

#[must_use]
pub fn check_svg_metadata(source: &str, svg: &str) -> Vec<BrandHit> {
    scan_markup_metadata_checked(source, svg, false, 0, false).unwrap_or_default()
}
#[must_use]
pub fn check_html_metadata(source: &str, html: &str) -> Vec<BrandHit> {
    scan_markup_metadata_checked(source, html, true, 0, false).unwrap_or_default()
}

pub(super) fn decode_pdf_string(bytes: &[u8], pos: &mut usize, line: &mut usize) -> Option<String> {
    let raw: Vec<u8> = match *bytes.get(*pos)? {
        b'(' => {
            *pos += 1;
            let (mut depth, mut raw) = (1usize, Vec::new());
            while depth > 0
                && let Some(&b) = bytes.get(*pos)
            {
                *pos += 1;
                match b {
                    b'(' => {
                        depth += 1;
                        raw.push(b);
                    }
                    b')' => {
                        depth -= 1;
                        if depth > 0 {
                            raw.push(b);
                        }
                    }
                    b'\\' => {
                        let Some(&e) = bytes.get(*pos) else {
                            raw.push(b);
                            continue;
                        };
                        *pos += 1;
                        match e {
                            b'\n' => *line += 1,
                            b'\r' => {
                                if bytes.get(*pos) == Some(&b'\n') {
                                    *pos += 1;
                                    *line += 1;
                                }
                            }
                            b'0'..=b'7' => {
                                let mut val = e - b'0';
                                for _ in 0..2 {
                                    if let Some(&d) = bytes.get(*pos)
                                        && (b'0'..=b'7').contains(&d)
                                    {
                                        val = val.wrapping_mul(8).wrapping_add(d - b'0');
                                        *pos += 1;
                                    } else {
                                        break;
                                    }
                                }
                                raw.push(val);
                            }
                            b'n' => raw.push(b'\n'),
                            b'r' => raw.push(b'\r'),
                            b't' => raw.push(b'\t'),
                            b'b' => raw.push(0x08),
                            b'f' => raw.push(0x0C),
                            o => raw.push(o),
                        }
                    }
                    b'\n' => {
                        *line += 1;
                        raw.push(b);
                    }
                    o => raw.push(o),
                }
            }
            raw
        }
        b'<' if bytes.get(*pos + 1) != Some(&b'<') => {
            *pos += 1;
            let mut nibs = Vec::new();
            while let Some(&b) = bytes.get(*pos) {
                if b == b'>' {
                    break;
                }
                (*pos, *line) = (*pos + 1, *line + usize::from(b == b'\n'));
                nibs.extend((b as char).to_digit(16).and_then(|n| u8::try_from(n).ok()));
            }
            *pos += usize::from(bytes.get(*pos) == Some(&b'>'));
            if nibs.len() % 2 == 1 {
                nibs.push(0);
            }
            nibs.as_chunks::<2>().0.iter().map(|&[h, l]| (h << 4) | l).collect()
        }
        _ => return None,
    };
    Some(raw.strip_prefix(&[0xFE, 0xFF]).map_or_else(|| String::from_utf8_lossy(&raw).into_owned(), |r| decode_utf16(r, false)))
}

pub fn check_pdf_metadata_checked(source: &str, pdf_bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const KEYS: &str = "Creator Producer Title Author Subject Keywords";
    let header_len = pdf_bytes.len().min(1024);
    if !pdf_bytes.get(..header_len).is_some_and(|h| h.windows(5).any(|w| w == b"%PDF-")) {
        return Err(format!("cannot scan {source}: invalid PDF magic header (missing `%PDF-`)"));
    }
    let (mut out, mut line, mut pos) = (Vec::new(), 1usize, 0usize);
    while let Some(&b) = pdf_bytes.get(pos) {
        if b == b'\n' {
            (line, pos) = (line + 1, pos + 1);
        } else if b == b'/' {
            let start = pos + 1;
            pos = start;
            while let Some(&c) = pdf_bytes.get(pos) {
                if c.is_ascii_whitespace() || matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%') {
                    break;
                }
                pos += 1;
            }
            if pdf_bytes.get(start..pos).is_some_and(|key| std::str::from_utf8(key).is_ok_and(|k| words_has(KEYS, k))) {
                while let Some(&ws) = pdf_bytes.get(pos) {
                    if !matches!(ws, b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0C) {
                        break;
                    }
                    (line, pos) = (line + usize::from(ws == b'\n'), pos + 1);
                }
                let val_line = line;
                if let Some(val) = decode_pdf_string(pdf_bytes, &mut pos, &mut line) {
                    check_single_string_with_extra(source, val_line, &val, PrismPolicy::Strict, true, &mut out);
                }
            }
        } else if pdf_bytes.get(pos..pos + 10) == Some(b"<x:xmpmeta") || pdf_bytes.get(pos..pos + 9) == Some(b"<?xpacket") {
            let tail = pdf_bytes.get(pos..).unwrap_or(&[]);
            let rel_end = tail.windows(9).position(|w| w == b"endstream").unwrap_or(tail.len());
            let xmp = tail.get(..rel_end).unwrap_or(tail);
            scan_xml_text_fragment(source, line, &String::from_utf8_lossy(xmp), false, &mut out);
            (line, pos) = (line + count_newlines(xmp), pos + rel_end);
        } else {
            pos += 1;
        }
    }
    Ok(out)
}

#[must_use]
pub fn check_pdf_metadata(source: &str, pdf_bytes: &[u8]) -> Vec<BrandHit> {
    check_pdf_metadata_checked(source, pdf_bytes).unwrap_or_default()
}
#[must_use]
pub fn check_manifest_metadata(source: &str, manifest_json: &str) -> Vec<BrandHit> {
    let mut out = Vec::new();
    match serde_json::from_str::<serde_json::Value>(manifest_json) {
        Ok(val) => visit_json_strings(source, &val, 1, &mut out),
        Err(_) => {
            manifest_json.lines().enumerate().for_each(|(i, l)| check_single_string_with_extra(source, i + 1, l, PrismPolicy::Strict, true, &mut out))
        }
    }
    out
}

fn visit_json_strings(source: &str, val: &serde_json::Value, idx_hint: usize, out: &mut Vec<BrandHit>) {
    match val {
        serde_json::Value::String(s) => check_single_string_with_extra(source, idx_hint, s, PrismPolicy::Strict, true, out),
        serde_json::Value::Array(items) => items.iter().enumerate().for_each(|(i, x)| visit_json_strings(source, x, i + 1, out)),
        serde_json::Value::Object(map) => map.iter().enumerate().for_each(|(i, (k, v))| {
            check_single_string_with_extra(source, i + 1, k, PrismPolicy::Strict, true, out);
            visit_json_strings(source, v, i + 1, out);
        }),
        _ => {}
    }
}
