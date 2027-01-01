#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::ZlibDecoder;

mod external_viewer_qa;
mod format_determinism;
mod forms_and_gstate;
mod ocg_and_shaping;
mod pdf17_truetype_embed;
mod spike_s2_pdf_fidelity;
mod text_and_font_embedding;

pub(crate) fn strip_actual_text_lines(stream: &str) -> String {
    stream.lines().filter(|l| !l.starts_with("/Span << /ActualText ") && *l != "EMC").collect::<Vec<_>>().join("\n")
}

pub(crate) struct ParsedPdf {
    pub(crate) objects: BTreeMap<usize, Vec<u8>>,
    pub(crate) xref_offsets: Vec<(usize, usize, char)>,
    pub(crate) trailer: String,
    pub(crate) streams: Vec<(usize, String, Vec<u8>)>,
}

impl ParsedPdf {
    /// Return only the page content streams referenced by `/Contents <id> 0 R` on `/Type /Page`
    /// objects, excluding embedded `/FontFile2`, `/ToUnicode` CMap, and image XObject streams.
    pub(crate) fn page_content_streams(&self) -> Vec<&(usize, String, Vec<u8>)> {
        let mut content_ids = Vec::new();
        for body in self.objects.values() {
            let text = String::from_utf8_lossy(body);
            if (text.contains("/Type /Page\n") || text.contains("/Type /Page ") || text.contains("/Type /Page/"))
                && !text.contains("/Type /Pages")
                && let Some(id) = extract_pdf_int(&text, "/Contents ")
            {
                content_ids.push(id);
            }
        }
        content_ids.into_iter().filter_map(|id| self.streams.iter().find(|(obj_id, _, _)| *obj_id == id)).collect()
    }

    /// Parse all `/ToUnicode` CMap streams in the document, keyed by Type0 font object ID.
    pub(crate) fn tounicode_maps_by_font_obj(&self) -> BTreeMap<usize, BTreeMap<u16, String>> {
        let mut maps = BTreeMap::new();
        for (&obj_id, body) in &self.objects {
            let text = String::from_utf8_lossy(body);
            if text.contains("/Subtype /Type0")
                && let Some(tu_id) = extract_pdf_int(&text, "/ToUnicode ")
                && let Some((_, _, decoded)) = self.streams.iter().find(|(id, _, _)| *id == tu_id)
                && let Ok(cmap_str) = std::str::from_utf8(decoded)
            {
                maps.insert(obj_id, parse_tounicode_cmap(cmap_str));
            }
        }
        maps
    }

    /// Decode all `Tj` runs (both Type0 `<GGGG...>` hex GID strings via `/ToUnicode` and Core-14
    /// `(...)` literal strings) from `page_idx` into a `|`-joined Unicode string.
    pub(crate) fn decode_page_text(&self, page_idx: usize) -> String {
        let page_objs: Vec<&Vec<u8>> = self
            .objects
            .values()
            .filter(|b| {
                let t = String::from_utf8_lossy(b);
                (t.contains("/Type /Page\n") || t.contains("/Type /Page ") || t.contains("/Type /Page/")) && !t.contains("/Type /Pages")
            })
            .collect();
        let Some(page_body) = page_objs.get(page_idx) else {
            return String::new();
        };
        let page_dict = String::from_utf8_lossy(page_body);
        let Some(content_id) = extract_pdf_int(&page_dict, "/Contents ") else {
            return String::new();
        };
        let Some((_, _, stream_bytes)) = self.streams.iter().find(|(id, _, _)| *id == content_id) else {
            return String::new();
        };
        let Ok(stream_str) = std::str::from_utf8(stream_bytes) else {
            return String::new();
        };

        let tu_by_obj = self.tounicode_maps_by_font_obj();
        let mut tag_to_cmap: BTreeMap<String, &BTreeMap<u16, String>> = BTreeMap::new();
        if let Some((_, after_font)) = page_dict.split_once("/Font <<")
            && let Some((font_block, _)) = after_font.split_once(">>")
        {
            let tokens: Vec<&str> = font_block.split_whitespace().collect();
            let mut i = 0;
            while i + 3 < tokens.len() {
                if let Some(tag) = tokens[i].strip_prefix('/')
                    && tokens[i + 2] == "0"
                    && tokens[i + 3] == "R"
                    && let Ok(obj_id) = tokens[i + 1].parse::<usize>()
                {
                    if let Some(cmap) = tu_by_obj.get(&obj_id) {
                        tag_to_cmap.insert(tag.to_owned(), cmap);
                    }
                    i += 4;
                } else {
                    i += 1;
                }
            }
        }

        let mut active_tag = String::new();
        let mut out = String::new();
        for line in stream_str.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix('/')
                && trimmed.ends_with(" Tf")
                && let Some((tag, _)) = rest.split_once(' ')
            {
                active_tag = tag.to_owned();
                continue;
            }
            if let Some(hex_body) = trimmed.strip_prefix('<').and_then(|s| s.strip_suffix("> Tj")) {
                if let Some(cmap) = tag_to_cmap.get(&active_tag) {
                    decode_hex_cids(hex_body, cmap, &mut out);
                }
                out.push('|');
            } else if let Some(tj_arr) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix("] TJ")) {
                if let Some(cmap) = tag_to_cmap.get(&active_tag) {
                    let mut rest = tj_arr;
                    while let Some((_, after_lt)) = rest.split_once('<') {
                        if let Some((hex_body, tail)) = after_lt.split_once('>') {
                            decode_hex_cids(hex_body, cmap, &mut out);
                            rest = tail;
                        } else {
                            break;
                        }
                    }
                }
                out.push('|');
            } else if let Some(lit_body) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(") Tj")) {
                let bytes = lit_body.as_bytes();
                let mut i = 0;
                while let Some(&b) = bytes.get(i) {
                    if b == b'\\'
                        && let Some(&next) = bytes.get(i + 1)
                    {
                        if (b'0'..=b'7').contains(&next) {
                            let end = (i + 4).min(bytes.len());
                            if let Some(oct_bytes) = bytes.get(i + 1..end)
                                && let Ok(oct_str) = std::str::from_utf8(oct_bytes)
                                && let Ok(code) = u8::from_str_radix(oct_str, 8)
                            {
                                out.push(char::from(code));
                                i = end;
                                continue;
                            }
                        }
                        out.push(char::from(next));
                        i += 2;
                    } else {
                        out.push(char::from(b));
                        i += 1;
                    }
                }
                out.push('|');
            }
        }
        out
    }
}

pub(crate) fn decode_hex_cids(hex_body: &str, cmap: &BTreeMap<u16, String>, out: &mut String) {
    for chunk in hex_body.as_bytes().chunks(4) {
        if let Ok(hex4) = std::str::from_utf8(chunk)
            && let Ok(cid) = u16::from_str_radix(hex4, 16)
            && let Some(mapped) = cmap.get(&cid)
        {
            out.push_str(mapped);
        }
    }
}

pub(crate) fn parse_tounicode_cmap(cmap: &str) -> BTreeMap<u16, String> {
    let mut map = BTreeMap::new();
    let mut in_bfchar = false;
    for line in cmap.lines() {
        let trimmed = line.trim();
        if trimmed.ends_with("beginbfchar") {
            in_bfchar = true;
            continue;
        }
        if trimmed == "endbfchar" {
            in_bfchar = false;
            continue;
        }
        if !in_bfchar {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if let [src_tok, dst_tok] = parts.as_slice()
            && let Some(src_hex) = src_tok.strip_prefix('<').and_then(|s| s.strip_suffix('>'))
            && let Some(dst_hex) = dst_tok.strip_prefix('<').and_then(|s| s.strip_suffix('>'))
            && let Ok(gid) = u16::from_str_radix(src_hex, 16)
        {
            let mut units = Vec::new();
            for chunk in dst_hex.as_bytes().chunks(4) {
                if let Ok(h) = std::str::from_utf8(chunk)
                    && let Ok(u) = u16::from_str_radix(h, 16)
                {
                    units.push(u);
                }
            }
            if let Ok(decoded) = String::from_utf16(&units) {
                map.insert(gid, decoded);
            }
        }
    }
    map
}

pub(crate) fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

pub(crate) fn extract_pdf_int(dict: &str, key: &str) -> Option<usize> {
    let (_, rest) = dict.split_once(key)?;
    rest.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

pub(crate) fn parse_pdf_strict(bytes: &[u8], expected_headers: &[&[u8]], require_binary_comment: bool) -> Result<ParsedPdf, String> {
    if !expected_headers.iter().any(|h| bytes.starts_with(h)) {
        return Err(format!("missing expected PDF header among {expected_headers:?}"));
    }
    if require_binary_comment && !bytes.windows(6).any(|w| w == b"%\xE2\xE3\xCF\xD3\n") {
        return Err("missing PDF binary comment %âãÏÓ".to_owned());
    }
    if !bytes.ends_with(b"%%EOF\n") {
        return Err("missing %%EOF\\n footer".to_owned());
    }

    let startxref_pos = rfind_subslice(bytes, b"startxref\n").ok_or("missing startxref")?;
    let after = std::str::from_utf8(bytes.get(startxref_pos + b"startxref\n".len()..).ok_or("startxref tail")?)
        .map_err(|e| format!("ASCII startxref: {e}"))?;
    let xref_offset: usize = after.lines().next().ok_or("missing xref offset line")?.trim().parse().map_err(|e| format!("xref offset: {e}"))?;
    if xref_offset >= startxref_pos || !bytes.get(xref_offset..).is_some_and(|s| s.starts_with(b"xref\n")) {
        return Err("invalid xref offset".to_owned());
    }

    let xref_to_start = bytes.get(xref_offset..startxref_pos).ok_or("xref slice")?;
    let trailer_rel = find_subslice(xref_to_start, b"trailer\n").ok_or("missing trailer after xref")?;
    let xref_str = std::str::from_utf8(xref_to_start.get(..trailer_rel).ok_or("xref utf8")?).map_err(|e| format!("xref utf8: {e}"))?;
    let trailer = std::str::from_utf8(xref_to_start.get(trailer_rel..).ok_or("trailer utf8")?).map_err(|e| format!("trailer utf8: {e}"))?.to_owned();

    let mut lines = xref_str.lines();
    if lines.next() != Some("xref") {
        return Err("missing xref header line".to_owned());
    }
    let count_parts: Vec<&str> = lines.next().ok_or("missing xref range line")?.split_whitespace().collect();
    let ["0", count_str] = count_parts.as_slice() else {
        return Err(format!("unexpected xref range: {count_parts:?}"));
    };
    let total_entries: usize = count_str.parse().map_err(|e| format!("xref total: {e}"))?;

    let mut xref_offsets = Vec::with_capacity(total_entries);
    for (idx, line) in lines.enumerate() {
        if line.len() != 19 {
            return Err(format!("xref entry must be 20 bytes including LF: `{line}`"));
        }
        let off: usize = line.get(0..10).ok_or("xref off")?.parse().map_err(|e| format!("xref off: {e}"))?;
        let generation: usize = line.get(11..16).ok_or("xref gen")?.parse().map_err(|e| format!("xref gen: {e}"))?;
        let kind = line.chars().nth(17).ok_or("xref kind")?;
        if idx == 0 {
            if (off, generation, kind) != (0, 65535, 'f') {
                return Err(format!("bad xref entry 0: ({off}, {generation}, {kind})"));
            }
        } else if (generation, kind) != (0, 'n') || off >= xref_offset {
            return Err(format!("bad xref entry {idx}: ({off}, {generation}, {kind})"));
        }
        xref_offsets.push((off, generation, kind));
    }
    if xref_offsets.len() != total_entries {
        return Err(format!("xref count mismatch: {} vs {total_entries}", xref_offsets.len()));
    }

    let mut objects = BTreeMap::new();
    let mut streams = Vec::new();
    for (obj_id, &(off, _, kind)) in xref_offsets.iter().enumerate() {
        if kind != 'n' {
            continue;
        }
        let prefix = format!("{obj_id} 0 obj\n");
        let obj_tail = bytes.get(off..xref_offset).ok_or("object range")?;
        if !obj_tail.starts_with(prefix.as_bytes()) {
            return Err(format!("missing object header {prefix} at offset {off}"));
        }
        let after_prefix = obj_tail.get(prefix.len()..).ok_or("object body range")?;
        let endobj_rel = find_subslice(after_prefix, b"endobj\n").ok_or("missing endobj\\n")?;
        let body = after_prefix.get(..endobj_rel).ok_or("object body slice")?;
        objects.insert(obj_id, body.to_vec());

        if let Some(stream_rel) = find_subslice(body, b"\nstream\n") {
            let dict_str = String::from_utf8_lossy(body.get(..stream_rel).ok_or("dict slice")?).into_owned();
            let stream_tail = body.get(stream_rel + b"\nstream\n".len()..).ok_or("stream tail")?;
            let endstream_rel = find_subslice(stream_tail, b"\nendstream").ok_or("missing \\nendstream")?;
            let raw_stream = stream_tail.get(..endstream_rel).ok_or("raw stream slice")?;
            let declared_len = extract_pdf_int(&dict_str, "/Length ").ok_or("missing /Length")?;
            if raw_stream.len() != declared_len {
                return Err(format!("object {obj_id} /Length mismatch: {} vs {declared_len}", raw_stream.len()));
            }
            let decoded = if dict_str.contains("/Filter /FlateDecode") {
                let mut dec = ZlibDecoder::new(raw_stream);
                let mut out = Vec::new();
                dec.read_to_end(&mut out).map_err(|e| format!("zlib FlateDecode: {e}"))?;
                out
            } else {
                raw_stream.to_vec()
            };
            streams.push((obj_id, dict_str, decoded));
        }
    }

    Ok(ParsedPdf { objects, xref_offsets, trailer, streams })
}
