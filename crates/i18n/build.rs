//! Build-time env tracking and sorted multi-locale i18n catalog generation for `curvebook-i18n`.
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use flate2::Compression;
use flate2::write::DeflateEncoder;

const EXPECTED_HEADER: &str = "key\ten\tde\tes\tfr\tja\tko\tpt-BR\tzh-CN\tzh-TW\tit\tnl\tpl\tru\ttr\tda\tar\the";
const LOCALE_CODES: [&str; 17] = ["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da", "ar", "he"];
const LOCALE_COUNT: usize = LOCALE_CODES.len();

fn unescape_tsv_field(raw: &str, line_no: usize, col_idx: usize) -> Result<String, String> {
    if !raw.contains('\\') {
        return Ok(raw.to_owned());
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(esc) = chars.next() else {
            return Err(format!("locales/catalog.tsv:{line_no} col {col_idx}: trailing backslash"));
        };
        match esc {
            '\\' => out.push('\\'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            other => {
                return Err(format!("locales/catalog.tsv:{line_no} col {col_idx}: unsupported escape `\\{other}`"));
            }
        }
    }
    Ok(out)
}

fn parse_catalog_tsv(src: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut saw_header = false;
    let mut seen_keys = HashSet::new();
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();

    for (idx, raw_line) in src.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !saw_header {
            if line != EXPECTED_HEADER {
                return Err(format!("locales/catalog.tsv:{line_no}: header mismatch (expected `{EXPECTED_HEADER}`)"));
            }
            saw_header = true;
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 2 || cols.len() > LOCALE_COUNT + 1 {
            return Err(format!(
                "locales/catalog.tsv:{line_no}: expected between 2 and {} tab-separated columns, found {}",
                LOCALE_COUNT + 1,
                cols.len()
            ));
        }
        let key = unescape_tsv_field(cols[0], line_no, 0)?;
        if key.trim().is_empty() {
            return Err(format!("locales/catalog.tsv:{line_no}: empty i18n key"));
        }
        if !seen_keys.insert(key.clone()) {
            return Err(format!("locales/catalog.tsv:{line_no}: duplicate i18n key `{key}`"));
        }
        let mut translations = Vec::with_capacity(LOCALE_COUNT);
        for (loc_idx, raw_val) in cols[1..].iter().enumerate() {
            let val = unescape_tsv_field(raw_val, line_no, loc_idx + 1)?;
            if loc_idx == 0 && val.trim().is_empty() {
                return Err(format!("locales/catalog.tsv:{line_no}: empty English (`en`) translation for key `{key}`"));
            }
            translations.push(val);
        }
        translations.resize(LOCALE_COUNT, String::new());
        entries.push((key, translations));
    }

    if !saw_header {
        return Err(String::from("locales/catalog.tsv: missing header row"));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

fn serialize_and_compress_column(entries: &[(String, Vec<String>)], loc_idx: usize) -> Result<(Vec<u8>, usize), String> {
    let entry_count = u32::try_from(entries.len()).map_err(|_| String::from("catalog entry count exceeds u32::MAX"))?;
    let mut raw = Vec::with_capacity(entries.len().saturating_mul(24));
    raw.extend_from_slice(&entry_count.to_le_bytes());
    for (_, translations) in entries {
        let text = translations.get(loc_idx).map_or("", String::as_str);
        let len = u32::try_from(text.len()).map_err(|_| format!("translation byte length exceeds u32::MAX at locale index {loc_idx}"))?;
        raw.extend_from_slice(&len.to_le_bytes());
        raw.extend_from_slice(text.as_bytes());
    }
    let unpacked_len = raw.len();
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&raw).map_err(|e| format!("deflate write failed for locale index {loc_idx}: {e}"))?;
    let compressed = encoder.finish().map_err(|e| format!("deflate finish failed for locale index {loc_idx}: {e}"))?;
    Ok((compressed, unpacked_len))
}

fn generate_catalog_rs(entries: &[(String, Vec<String>)], out_dir: &Path) -> Result<String, String> {
    let mut out = String::with_capacity(entries.len() * 64 + 2048);
    out.push_str("/// Sorted localization keys generated from `locales/catalog.tsv`.\n");
    out.push_str("pub(crate) const KEYS: &[&str] = &[\n");
    for (key, _) in entries {
        let _ = writeln!(out, "    {key:?},");
    }
    out.push_str("];\n\n");

    out.push_str("/// Uncompressed English (`en`) translations aligned with `KEYS` for zero-unpack startup.\n");
    out.push_str("pub(crate) const EN_STRINGS: &[&str] = &[\n");
    for (_, translations) in entries {
        let en = translations.first().map_or("", String::as_str);
        let _ = writeln!(out, "    {en:?},");
    }
    out.push_str("];\n\n");

    out.push_str("/// Deflate-compressed non-English locale columns aligned with `KEYS` and `LOCALES[1..]`.\n");
    out.push_str("pub(crate) const PACKED_LOCALES: [(&str, &[u8], usize); 16] = [\n");
    for (offset, &code) in LOCALE_CODES[1..].iter().enumerate() {
        let loc_idx = offset + 1;
        let (compressed, unpacked_len) = serialize_and_compress_column(entries, loc_idx)?;
        let slug = code.to_ascii_lowercase().replace('-', "_");
        let file_name = format!("locale_{slug}.deflate");
        let blob_path = out_dir.join(&file_name);
        fs::write(&blob_path, &compressed).map_err(|e| format!("failed to write `{}`: {e}", blob_path.display()))?;
        let _ = writeln!(out, "    ({code:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file_name}\")), {unpacked_len}),");
    }
    out.push_str("];\n");
    Ok(out)
}

fn run() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=locales/catalog.tsv");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").map_err(|e| format!("CARGO_MANIFEST_DIR: {e}"))?);
    let out_dir = PathBuf::from(env::var("OUT_DIR").map_err(|e| format!("OUT_DIR: {e}"))?);
    let tsv_path = manifest_dir.join("locales").join("catalog.tsv");
    let src = fs::read_to_string(&tsv_path).map_err(|e| format!("failed to read `{}`: {e}", tsv_path.display()))?;
    let entries = parse_catalog_tsv(&src)?;
    let generated = generate_catalog_rs(&entries, &out_dir)?;
    let dest = out_dir.join("i18n_catalog.rs");
    fs::write(&dest, generated).map_err(|e| format!("failed to write `{}`: {e}", dest.display()))?;
    Ok(())
}

fn main() -> ExitCode {
    if let Err(err) = run() {
        eprintln!("curvebook-i18n build.rs error: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
