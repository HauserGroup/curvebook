//! PDF structural, embedded-font, content-stream, `pdftotext`, and `pdftoppm` comparator.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use curvebook_platform::process::ProcessCommand;
use flate2::read::ZlibDecoder;

use super::compare_raster::compare_rgba_images_with_mae;
use super::manifest::{ComparisonMetrics, WarningRecord};
use super::sha256::sha256_hex;

const PDF_COORD_TOL: f64 = 1e-2;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
struct PdfObject {
    dict: String,
    compressed_stream: Option<Vec<u8>>,
    decompressed_stream: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
struct ParsedPdf {
    objects: BTreeMap<u32, PdfObject>,
    page_count: usize,
    page_content_ids: Vec<u32>,
    base_fonts: Vec<String>,
    font_names: Vec<String>,
    w_arrays: Vec<String>,
    font_file2_hashes: Vec<(String, String)>, // (compressed_sha256, uncompressed_sha256)
    tounicode_cmaps: Vec<Vec<u8>>,
    cid_to_gid_maps: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
enum StreamToken {
    Number(f64, String),
    CidHex(String),
    Operator(String),
    Other(String),
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_indirect_ref(dict: &str, key: &str) -> Option<u32> {
    let idx = dict.find(key)?;
    let rest = dict.get(idx + key.len()..)?.trim_start();
    let mut parts = rest.split_whitespace();
    let obj_num = parts.next()?.parse::<u32>().ok()?;
    let gen_num = parts.next()?;
    let r_tok = parts.next()?;
    if gen_num == "0" && r_tok == "R" { Some(obj_num) } else { None }
}

fn parse_name_value(dict: &str, key: &str) -> Option<String> {
    let idx = dict.find(key)?;
    let rest = dict.get(idx + key.len()..)?.trim_start();
    let rest = rest.strip_prefix('/')?;
    let end = rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '<' | '>' | '[' | ']' | '(' | ')')).unwrap_or(rest.len());
    Some(rest.get(..end)?.to_owned())
}

fn parse_w_array(dict: &str) -> Option<String> {
    let idx = dict.find("/W ")?;
    let rest = dict.get(idx + 3..)?.trim_start();
    let rest = rest.strip_prefix('[')?;
    let mut depth = 1usize;
    let mut end_idx = None;
    for (i, ch) in rest.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end_idx?;
    Some(rest.get(..end)?.trim().to_owned())
}

fn parse_direct_stream_length(dict: &str) -> Option<usize> {
    let idx = dict.find("/Length ")?;
    let rest = dict.get(idx + "/Length ".len()..)?.trim_start();
    let digits_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    if digits_end == 0 {
        return None;
    }
    if rest.get(digits_end..)?.trim_start().starts_with("0 R") {
        return None;
    }
    rest.get(..digits_end)?.parse::<usize>().ok()
}

fn parse_pdf_objects(bytes: &[u8]) -> Result<BTreeMap<u32, PdfObject>, String> {
    let mut objects = BTreeMap::new();
    let mut pos = 0usize;

    while pos < bytes.len() {
        // Look for `<digits> 0 obj`
        let Some(obj_rel) = find_subslice(bytes.get(pos..).unwrap_or(&[]), b" 0 obj") else {
            break;
        };
        let obj_marker = pos + obj_rel;
        let mut num_start = obj_marker;
        while num_start > pos && bytes.get(num_start - 1).is_some_and(u8::is_ascii_digit) {
            num_start -= 1;
        }
        let prev_ok = num_start == 0 || bytes.get(num_start - 1).is_some_and(|b| matches!(b, b'\n' | b'\r' | b' '));
        let num_str = std::str::from_utf8(bytes.get(num_start..obj_marker).unwrap_or(&[])).unwrap_or("");
        let obj_num = if prev_ok { num_str.parse::<u32>().ok() } else { None };
        let body_start = obj_marker + b" 0 obj".len();
        let Some(end_rel) = find_subslice(bytes.get(body_start..).unwrap_or(&[]), b"endobj") else {
            break;
        };
        let body_end = body_start + end_rel;
        pos = body_end + b"endobj".len();

        let Some(obj_id) = obj_num else {
            continue;
        };
        let body = bytes.get(body_start..body_end).unwrap_or(&[]);

        if let Some(stream_rel) = find_subslice(body, b"stream") {
            let dict_bytes = body.get(..stream_rel).unwrap_or(&[]);
            let dict = String::from_utf8_lossy(dict_bytes).into_owned();
            let mut s_start = stream_rel + b"stream".len();
            if body.get(s_start) == Some(&b'\r') && body.get(s_start + 1) == Some(&b'\n') {
                s_start += 2;
            } else if body.get(s_start) == Some(&b'\n') {
                s_start += 1;
            }
            let exact_stream = parse_direct_stream_length(&dict).and_then(|exact_len| {
                let abs_start = body_start.checked_add(s_start)?;
                let abs_end = abs_start.checked_add(exact_len)?;
                let slice = bytes.get(abs_start..abs_end)?;
                let trailer = bytes.get(abs_end..)?;
                let valid_end = trailer.starts_with(b"endstream") || trailer.starts_with(b"\nendstream") || trailer.starts_with(b"\r\nendstream");
                valid_end.then_some((slice, abs_end))
            });
            let raw_stream = if let Some((exact_slice, abs_end)) = exact_stream {
                if let Some(after_rel) = find_subslice(bytes.get(abs_end..).unwrap_or(&[]), b"endobj") {
                    pos = abs_end + after_rel + b"endobj".len();
                }
                exact_slice
            } else {
                let s_end = find_subslice(body.get(s_start..).unwrap_or(&[]), b"endstream").map_or(body.len(), |r| s_start + r);
                let mut fallback = body.get(s_start..s_end).unwrap_or(&[]);
                if fallback.ends_with(b"\r\n") {
                    fallback = fallback.get(..fallback.len() - 2).unwrap_or(fallback);
                } else if fallback.ends_with(b"\n") {
                    fallback = fallback.get(..fallback.len() - 1).unwrap_or(fallback);
                }
                fallback
            };

            let compressed = raw_stream.to_vec();
            let decompressed = if dict.contains("/FlateDecode") {
                let mut decoder = ZlibDecoder::new(raw_stream);
                let mut out = Vec::new();
                decoder.read_to_end(&mut out).map_err(|e| format!("failed to inflate PDF object {obj_id} stream: {e}"))?;
                out
            } else {
                compressed.clone()
            };
            objects.insert(obj_id, PdfObject { dict, compressed_stream: Some(compressed), decompressed_stream: Some(decompressed) });
        } else {
            let dict = String::from_utf8_lossy(body).into_owned();
            objects.insert(obj_id, PdfObject { dict, compressed_stream: None, decompressed_stream: None });
        }
    }

    Ok(objects)
}

fn parse_pdf(bytes: &[u8]) -> Result<ParsedPdf, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err(String::from("file does not start with %PDF- header"));
    }
    let objects = parse_pdf_objects(bytes)?;
    let mut page_count = 0usize;
    let mut page_content_ids = Vec::new();
    let mut base_fonts = Vec::new();
    let mut font_names = Vec::new();
    let mut w_arrays = Vec::new();
    let mut font_file2_ids = Vec::new();
    let mut tounicode_ids = Vec::new();
    let mut cid_to_gid_ids = Vec::new();

    for obj in objects.values() {
        let d = &obj.dict;
        if d.contains("/Type /Pages")
            && let Some(idx) = d.find("/Count ")
            && let Some(rest) = d.get(idx + 7..)
            && let Some(num_tok) = rest.split_whitespace().next()
            && let Ok(c) = num_tok.parse::<usize>()
        {
            page_count = c;
        }
        if d.contains("/Type /Page")
            && !d.contains("/Type /Pages")
            && let Some(cid) = parse_indirect_ref(d, "/Contents ")
        {
            page_content_ids.push(cid);
        }
        if let Some(bf) = parse_name_value(d, "/BaseFont ") {
            base_fonts.push(bf);
        }
        if let Some(fnm) = parse_name_value(d, "/FontName ") {
            font_names.push(fnm);
        }
        if let Some(w) = parse_w_array(d) {
            w_arrays.push(w);
        }
        if let Some(ff2) = parse_indirect_ref(d, "/FontFile2 ") {
            font_file2_ids.push(ff2);
        }
        if let Some(tu) = parse_indirect_ref(d, "/ToUnicode ") {
            tounicode_ids.push(tu);
        }
        if let Some(ctg) = parse_indirect_ref(d, "/CIDToGIDMap ") {
            cid_to_gid_ids.push(ctg);
        }
    }

    let mut font_file2_hashes = Vec::new();
    for id in font_file2_ids {
        let obj = objects.get(&id).ok_or_else(|| format!("missing /FontFile2 object {id}"))?;
        let comp = obj.compressed_stream.as_deref().ok_or_else(|| format!("/FontFile2 object {id} has no stream"))?;
        let uncomp = obj.decompressed_stream.as_deref().ok_or_else(|| format!("/FontFile2 object {id} has no decompressed stream"))?;
        font_file2_hashes.push((sha256_hex(comp), sha256_hex(uncomp)));
    }

    let mut tounicode_cmaps = Vec::new();
    for id in tounicode_ids {
        let obj = objects.get(&id).ok_or_else(|| format!("missing /ToUnicode object {id}"))?;
        let uncomp = obj.decompressed_stream.as_ref().ok_or_else(|| format!("/ToUnicode object {id} has no stream"))?;
        tounicode_cmaps.push(uncomp.clone());
    }

    let mut cid_to_gid_maps = Vec::new();
    for id in cid_to_gid_ids {
        let obj = objects.get(&id).ok_or_else(|| format!("missing /CIDToGIDMap object {id}"))?;
        let uncomp = obj.decompressed_stream.as_ref().ok_or_else(|| format!("/CIDToGIDMap object {id} has no stream"))?;
        cid_to_gid_maps.push(uncomp.clone());
    }

    Ok(ParsedPdf { objects, page_count, page_content_ids, base_fonts, font_names, w_arrays, font_file2_hashes, tounicode_cmaps, cid_to_gid_maps })
}

fn tokenize_content_stream(stream: &str) -> Vec<StreamToken> {
    let bytes = stream.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Hex string `<XXXX>` (glyph CID sequence)
        if b == b'<' && bytes.get(i + 1) != Some(&b'<') {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes.get(i) != Some(&b'>') {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            if let Some(s) = stream.get(start..i) {
                tokens.push(StreamToken::CidHex(s.to_owned()));
            }
            continue;
        }
        // Literal string `(...)`
        if b == b'(' {
            let start = i;
            i += 1;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                let c = bytes.get(i).copied().unwrap_or(0);
                if c == b'\\' {
                    i += 2;
                    continue;
                }
                if c == b'(' {
                    depth += 1;
                } else if c == b')' {
                    depth -= 1;
                }
                i += 1;
            }
            if let Some(s) = stream.get(start..i) {
                tokens.push(StreamToken::Other(s.to_owned()));
            }
            continue;
        }
        // Dict delimiters `<<` and `>>`
        if (b == b'<' && bytes.get(i + 1) == Some(&b'<')) || (b == b'>' && bytes.get(i + 1) == Some(&b'>')) {
            if let Some(s) = stream.get(i..i + 2) {
                tokens.push(StreamToken::Other(s.to_owned()));
            }
            i += 2;
            continue;
        }
        // Array delimiters or stray angle brackets
        if matches!(b, b'[' | b']' | b'>' | b')') {
            tokens.push(StreamToken::Other(String::from(char::from(b))));
            i += 1;
            continue;
        }
        // Name `/F1`
        if b == b'/' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && !bytes.get(i).is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'[' | b']' | b'<' | b'>' | b'(' | b')' | b'/'))
            {
                i += 1;
            }
            if let Some(s) = stream.get(start..i) {
                tokens.push(StreamToken::Other(s.to_owned()));
            }
            continue;
        }
        // Word (number or PDF operator)
        let start = i;
        while i < bytes.len() && !bytes.get(i).is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'[' | b']' | b'<' | b'>' | b'(' | b')' | b'/'))
        {
            i += 1;
        }
        if let Some(word) = stream.get(start..i) {
            if let Ok(num) = word.parse::<f64>() {
                tokens.push(StreamToken::Number(num, word.to_owned()));
            } else {
                tokens.push(StreamToken::Operator(word.to_owned()));
            }
        }
    }
    tokens
}

fn compare_content_streams(
    page_idx: usize,
    base_bytes: &[u8],
    cand_bytes: &[u8],
    exempt_paths: bool,
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let base_str = String::from_utf8_lossy(base_bytes);
    let cand_str = String::from_utf8_lossy(cand_bytes);
    let base_toks = tokenize_content_stream(&base_str);
    let cand_toks = tokenize_content_stream(&cand_str);

    if exempt_paths {
        // For fallback_repertoire, verify glyph CID sequences (<XXXX>) match exactly while
        // exempting host-outlined vector path operators/coordinates.
        let base_cids: Vec<&str> = base_toks.iter().filter_map(|t| if let StreamToken::CidHex(s) = t { Some(s.as_str()) } else { None }).collect();
        let cand_cids: Vec<&str> = cand_toks.iter().filter_map(|t| if let StreamToken::CidHex(s) = t { Some(s.as_str()) } else { None }).collect();
        if base_cids != cand_cids {
            return Err(format!(
                "PDF page {page_idx} covered glyph CID sequence differs (baseline {} CIDs vs candidate {} CIDs)",
                base_cids.len(),
                cand_cids.len()
            ));
        }
        return Ok(());
    }

    let min_len = base_toks.len().min(cand_toks.len());
    for i in 0..min_len {
        match (base_toks.get(i), cand_toks.get(i)) {
            (Some(StreamToken::Number(a, sa)), Some(StreamToken::Number(b, sb))) => {
                let delta = (a - b).abs();
                metrics.record_coord_delta(delta);
                if delta > PDF_COORD_TOL {
                    return Err(format!(
                        "PDF page {page_idx} content token[{i}] coordinate differs: baseline {sa} vs candidate {sb} (delta {delta:.6} > {PDF_COORD_TOL})"
                    ));
                }
            }
            (Some(StreamToken::CidHex(a)), Some(StreamToken::CidHex(b))) => {
                if a != b {
                    return Err(format!("PDF page {page_idx} content token[{i}] glyph CID differs: baseline {a} vs candidate {b}"));
                }
            }
            (Some(StreamToken::Operator(a)), Some(StreamToken::Operator(b))) => {
                if a != b {
                    return Err(format!("PDF page {page_idx} content token[{i}] drawing operator differs: baseline {a:?} vs candidate {b:?}"));
                }
            }
            (Some(StreamToken::Other(a)), Some(StreamToken::Other(b))) => {
                if a != b {
                    return Err(format!("PDF page {page_idx} content token[{i}] differs: baseline {a:?} vs candidate {b:?}"));
                }
            }
            (Some(a), Some(b)) => {
                return Err(format!("PDF page {page_idx} content token[{i}] kind differs: baseline {a:?} vs candidate {b:?}"));
            }
            _ => {}
        }
    }

    if base_toks.len() != cand_toks.len() {
        return Err(format!("PDF page {page_idx} content stream token count differs: baseline {} vs candidate {}", base_toks.len(), cand_toks.len()));
    }
    Ok(())
}

fn tool_available(tool: &str) -> bool {
    ProcessCommand::new(tool).arg("-v").run().is_ok()
}

fn run_pdftotext(pdf_path: &Path) -> Result<String, String> {
    let out = ProcessCommand::new("pdftotext")
        .arg(pdf_path.to_string_lossy())
        .arg("-")
        .run()
        .map_err(|e| format!("failed to run pdftotext on {}: {e}", pdf_path.display()))?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("pdftotext failed on {}: {stderr}", pdf_path.display()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn make_temp_dir(prefix: &str) -> Result<PathBuf, String> {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cb-export-parity-{prefix}-{}-{seq}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create temp dir {}: {e}", dir.display()))?;
    Ok(dir)
}

fn render_pdf_with_pdftoppm(pdf_path: &Path, out_dir: &Path, prefix: &str) -> Result<Vec<PathBuf>, String> {
    let out_prefix = out_dir.join(prefix);
    let out = ProcessCommand::new("pdftoppm")
        .arg("-png")
        .arg("-r")
        .arg("150")
        .arg(pdf_path.to_string_lossy())
        .arg(out_prefix.to_string_lossy())
        .run()
        .map_err(|e| format!("failed to run pdftoppm on {}: {e}", pdf_path.display()))?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("pdftoppm failed on {}: {stderr}", pdf_path.display()));
    }
    let mut pages = Vec::new();
    let entries = fs::read_dir(out_dir).map_err(|e| format!("failed to read {}: {e}", out_dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("dir entry error: {e}"))?.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with(prefix)
            && name.ends_with(".png")
        {
            pages.push(path);
        }
    }
    pages.sort();
    Ok(pages)
}

fn compare_pdf_tools(
    fixture: &str,
    base_path: &Path,
    cand_path: &Path,
    require_pdf_tools: bool,
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let has_pdftotext = tool_available("pdftotext");
    let has_pdftoppm = tool_available("pdftoppm");
    if require_pdf_tools && (!has_pdftotext || !has_pdftoppm) {
        return Err(format!("--require-pdf-tools was set, but poppler tools are missing (pdftotext={has_pdftotext}, pdftoppm={has_pdftoppm})"));
    }

    if has_pdftotext {
        let bt = run_pdftotext(base_path)?;
        let ct = run_pdftotext(cand_path)?;
        if bt != ct {
            return Err(format!("pdftotext output differs:\n  baseline: {:?}\n  candidate: {:?}", bt, ct));
        }
    } else {
        metrics.notes.push(String::from("pdftotext unavailable; skipped text extraction check"));
    }

    if fixture == "fallback_repertoire" {
        metrics.notes.push(String::from("fallback_repertoire PDF: exempted pdftoppm pixel diff for host-outlined fallback glyphs"));
        return Ok(());
    }

    if has_pdftoppm {
        let tmp_dir = make_temp_dir("pdftoppm")?;
        let res = (|| -> Result<(), String> {
            let base_pages = render_pdf_with_pdftoppm(base_path, &tmp_dir, "base")?;
            let cand_pages = render_pdf_with_pdftoppm(cand_path, &tmp_dir, "cand")?;
            if base_pages.len() != cand_pages.len() {
                return Err(format!("pdftoppm rendered page count differs: baseline {} vs candidate {}", base_pages.len(), cand_pages.len()));
            }
            for (idx, (bp, cp)) in base_pages.iter().zip(cand_pages.iter()).enumerate() {
                let bi = image::open(bp).map_err(|e| format!("failed to open {}: {e}", bp.display()))?.to_rgba8();
                let ci = image::open(cp).map_err(|e| format!("failed to open {}: {e}", cp.display()))?.to_rgba8();
                compare_rgba_images_with_mae(&bi, &ci, 1, 0.05, &format!("pdftoppm page {}", idx + 1), metrics)?;
            }
            Ok(())
        })();
        let _ = fs::remove_dir_all(&tmp_dir);
        res?;
    } else {
        metrics.notes.push(String::from("pdftoppm unavailable; skipped rasterized PDF pixel check"));
    }

    Ok(())
}

pub fn compare_pdf_files(
    fixture: &str,
    base_path: &Path,
    cand_path: &Path,
    base_warnings: &[WarningRecord],
    cand_warnings: &[WarningRecord],
    require_pdf_tools: bool,
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let base_bytes = fs::read(base_path).map_err(|e| format!("failed to read {}: {e}", base_path.display()))?;
    let cand_bytes = fs::read(cand_path).map_err(|e| format!("failed to read {}: {e}", cand_path.display()))?;

    let base = parse_pdf(&base_bytes)?;
    let cand = parse_pdf(&cand_bytes)?;

    if base.page_count != cand.page_count {
        return Err(format!("PDF page count differs: baseline {} vs candidate {}", base.page_count, cand.page_count));
    }
    if base.base_fonts != cand.base_fonts {
        return Err(format!("PDF /BaseFont list differs: baseline {:?} vs candidate {:?}", base.base_fonts, cand.base_fonts));
    }
    if base.font_names != cand.font_names {
        return Err(format!("PDF /FontName list differs: baseline {:?} vs candidate {:?}", base.font_names, cand.font_names));
    }
    if base.font_file2_hashes != cand.font_file2_hashes {
        return Err(format!(
            "PDF /FontFile2 SHA-256 (compressed, uncompressed) differs: baseline {:?} vs candidate {:?}",
            base.font_file2_hashes, cand.font_file2_hashes
        ));
    }
    if base.tounicode_cmaps != cand.tounicode_cmaps {
        return Err(String::from("PDF decompressed /ToUnicode CMap differs"));
    }
    if base.cid_to_gid_maps != cand.cid_to_gid_maps {
        return Err(String::from("PDF decompressed /CIDToGIDMap differs"));
    }
    if base.w_arrays != cand.w_arrays {
        return Err(format!("PDF /W width array differs: baseline {:?} vs candidate {:?}", base.w_arrays, cand.w_arrays));
    }

    if base.page_content_ids.len() != cand.page_content_ids.len() {
        return Err(format!(
            "PDF page content stream count differs: baseline {} vs candidate {}",
            base.page_content_ids.len(),
            cand.page_content_ids.len()
        ));
    }

    let is_fallback = fixture == "fallback_repertoire";
    if is_fallback {
        let base_has_fb = base_warnings.iter().any(|w| w.code.starts_with("font_fallback_") || w.code == "missing_export_font");
        let cand_has_fb = cand_warnings.iter().any(|w| w.code.starts_with("font_fallback_") || w.code == "missing_export_font");
        if base_has_fb != cand_has_fb {
            return Err(format!("fallback_repertoire fallback warning presence differs: baseline {base_has_fb} vs candidate {cand_has_fb}"));
        }
    }

    for (page_idx, (&bid, &cid)) in base.page_content_ids.iter().zip(cand.page_content_ids.iter()).enumerate() {
        let b_stream = base
            .objects
            .get(&bid)
            .and_then(|o| o.decompressed_stream.as_deref())
            .ok_or_else(|| format!("baseline PDF missing content stream object {bid}"))?;
        let c_stream = cand
            .objects
            .get(&cid)
            .and_then(|o| o.decompressed_stream.as_deref())
            .ok_or_else(|| format!("candidate PDF missing content stream object {cid}"))?;
        compare_content_streams(page_idx + 1, b_stream, c_stream, is_fallback, metrics)?;
    }

    compare_pdf_tools(fixture, base_path, cand_path, require_pdf_tools, metrics)?;

    Ok(())
}
