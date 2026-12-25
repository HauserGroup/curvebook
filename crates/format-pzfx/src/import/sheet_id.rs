use std::collections::HashSet;

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    FloatingNote, InfoSheet, MAX_FLOATING_NOTE_BODY_BYTES, MAX_FLOATING_NOTES_PER_SHEET, MAX_TITLE_BYTES, ProjectDocument, RectPt, SheetId,
    truncate_utf8_to_bytes,
};
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::xml::XmlElement;

use crate::richtext::{attr_ci, extract_pzfx_color_tag, pzfx_element_to_markup};

pub(super) fn is_truthy_attr(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| {
        let t = v.trim();
        t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
    })
}

pub(super) fn collect_element_notes_text(el: &XmlElement) -> Option<String> {
    let mut parts = Vec::new();
    for tag in ["Notes", "Note", "Description"] {
        for child in el.children_named(tag) {
            let text = pzfx_element_to_markup(child);
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_owned());
            }
        }
    }
    if parts.is_empty() { None } else { Some(parts.join("\n\n")) }
}

fn truncate_note_body(raw: &str, note_id: &str, source: &str, warnings: &mut Vec<ImportWarning>) -> String {
    if raw.len() <= MAX_FLOATING_NOTE_BODY_BYTES {
        return raw.to_owned();
    }
    warnings.push(ImportWarning::new(
        ImportWarningKind::TruncatedMetadata,
        source,
        format!("floating note `{note_id}` body exceeded {MAX_FLOATING_NOTE_BODY_BYTES} UTF-8 bytes and was truncated"),
    ));
    truncate_utf8_to_bytes(raw, MAX_FLOATING_NOTE_BODY_BYTES).to_owned()
}

pub(super) fn push_capped_floating_note(
    notes: &mut Vec<FloatingNote>,
    mut draft: FloatingNote,
    source: &str,
    used_note_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> bool {
    if notes.len() >= MAX_FLOATING_NOTES_PER_SHEET {
        warnings.push(ImportWarning::new(
            ImportWarningKind::TruncatedMetadata,
            source,
            format!("sheet `{source}` exceeded {MAX_FLOATING_NOTES_PER_SHEET} floating notes; excess notes were skipped"),
        ));
        return false;
    }
    let note_id = reserve_unique_note_id(draft.id.as_str(), source, warnings, used_note_ids);
    let body = truncate_note_body(&draft.body_markdown, &note_id, source, warnings);
    draft.id = curvebook_doc::NoteId::new(note_id);
    draft.body_markdown = body;
    notes.push(draft);
    true
}

pub(super) fn extract_floating_notes(
    el: &XmlElement,
    source: &str,
    used_note_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> Vec<FloatingNote> {
    let mut notes = Vec::new();
    for (idx, note_el) in el.children_named("FloatingNote").enumerate() {
        let body = pzfx_element_to_markup(note_el);
        let trimmed = body.trim();
        if trimmed.is_empty() {
            continue;
        }
        let raw_id = note_el.attr("ID").map(str::trim).filter(|s| !s.is_empty());
        let base_id = raw_id.map_or_else(|| format!("note-{}", idx + 1), str::to_owned);
        let mut draft = FloatingNote::new(base_id, parse_floating_note_bounds(note_el), trimmed.to_owned());
        if let Some(fill) = extract_pzfx_color_tag(note_el) {
            draft.fill_color = fill;
        }
        if !push_capped_floating_note(&mut notes, draft, source, used_note_ids, warnings) {
            break;
        }
    }
    notes
}

fn reserve_unique_note_id(base: &str, source: &str, warnings: &mut Vec<ImportWarning>, used: &mut HashSet<String>) -> String {
    let trimmed_base = base.trim();
    if trimmed_base.len() > MAX_SHEET_ID_BYTES {
        warnings.push(ImportWarning::new(
            ImportWarningKind::TruncatedMetadata,
            source,
            format!("floating note ID on `{source}` exceeded {MAX_SHEET_ID_BYTES} UTF-8 bytes and was truncated"),
        ));
    }
    let bounded = truncate_utf8_to_bytes(trimmed_base, MAX_SHEET_ID_BYTES).trim_end();
    let clean = if bounded.is_empty() { "note" } else { bounded };
    if used.insert(clean.to_owned()) {
        return clean.to_owned();
    }
    let mut suffix = 1_usize;
    loop {
        let tag = format!("-{suffix}");
        let budget = MAX_SHEET_ID_BYTES.saturating_sub(tag.len());
        let stem = truncate_utf8_to_bytes(clean, budget).trim_end();
        let candidate = if stem.is_empty() { format!("note{tag}") } else { format!("{stem}{tag}") };
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn parse_floating_note_bounds(note_el: &XmlElement) -> RectPt {
    let parse_f64 = |key: &str, default: f64| -> f64 {
        attr_ci(note_el, key).and_then(|s| s.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(default)
    };
    let x = parse_f64("left", 16.0);
    let y = parse_f64("top", 16.0);
    let width = parse_f64("width", 220.0).max(0.0);
    let height = parse_f64("height", 64.0).max(0.0);
    RectPt::new(x, y, width, height)
}

pub(super) fn attach_root_notes(
    root: &XmlElement,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> Result<(), FormatError> {
    let Some(root_notes) = collect_element_notes_text(root) else {
        return Ok(());
    };
    if let Some(info) = doc.info_sheets.first_mut() {
        if info.notes_markdown.trim().is_empty() {
            info.notes_markdown = root_notes;
        } else {
            info.notes_markdown.push_str("\n\n");
            info.notes_markdown.push_str(&root_notes);
        }
    } else if let Some(ds) = doc.data_sheets.first_mut() {
        let mut used_notes: HashSet<String> = ds.floating_notes.iter().map(|n| n.id.as_str().to_owned()).collect();
        let source = ds.id.as_str().to_owned();
        let draft = FloatingNote::new("note-project", RectPt::new(16.0, 16.0, 240.0, 72.0), root_notes);
        push_capped_floating_note(&mut ds.floating_notes, draft, &source, &mut used_notes, warnings);
    } else {
        let id = allocate_valid_unique_sheet_id(Some("info-notes"), "info", 1, used_ids, warnings);
        let mut sheet = InfoSheet::new_preseeded(id.as_str().to_owned(), "Project Notes")?;
        sheet.constants.clear();
        sheet.notes_markdown = root_notes;
        doc.add_info_sheet(sheet)?;
    }
    Ok(())
}

const SHEET_ID_SANITIZE_HEADROOM_BYTES: usize = 24;

pub fn allocate_valid_unique_sheet_id(
    raw: Option<&str>,
    prefix: &str,
    idx: usize,
    used: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> SheetId {
    let fallback = || format!("{prefix}-{idx}");
    let base = match raw {
        None | Some("") => fallback(),
        Some(raw_id) if SheetId::try_new(raw_id).is_ok() => raw_id.to_owned(),
        Some(raw_id) => {
            let sanitized = sanitize_sheet_id_candidate(raw_id, &fallback());
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                raw_id,
                format!("imported sheet ID `{raw_id}` is invalid and was sanitized to `{sanitized}`"),
            ));
            sanitized
        }
    };
    let unique = reserve_unique_sheet_id(&base, used);
    SheetId::try_new(&unique).unwrap_or_else(|_| SheetId::new(reserve_unique_sheet_id(&fallback(), used)))
}

fn sanitize_sheet_id_candidate(raw: &str, fallback: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_whitespace() || ch.is_control() || matches!(ch, ':' | '{' | '}') {
            if !last_dash && !cleaned.is_empty() {
                cleaned.push('-');
                last_dash = true;
            }
        } else {
            cleaned.push(ch);
            last_dash = ch == '-';
        }
    }
    let trimmed = cleaned.trim_matches('-');
    let max_base_bytes = MAX_SHEET_ID_BYTES.saturating_sub(SHEET_ID_SANITIZE_HEADROOM_BYTES);
    let truncated = truncate_utf8_to_bytes(trimmed, max_base_bytes).trim_end_matches('-');
    if truncated.is_empty() || SheetId::try_new(truncated).is_err() {
        truncate_utf8_to_bytes(fallback, max_base_bytes).to_owned()
    } else {
        truncated.to_owned()
    }
}

fn reserve_unique_sheet_id(base: &str, used: &mut HashSet<String>) -> String {
    let initial = truncate_utf8_to_bytes(base, MAX_SHEET_ID_BYTES).to_owned();
    if used.insert(initial.clone()) {
        return initial;
    }
    let mut suffix = 1_usize;
    loop {
        let tag = format!("-{suffix}");
        let budget = MAX_SHEET_ID_BYTES.saturating_sub(tag.len());
        let stem = truncate_utf8_to_bytes(base, budget);
        let candidate = format!("{stem}{tag}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

pub fn clamp_title(raw: &str, source: &str, warnings: &mut Vec<ImportWarning>) -> String {
    if raw.len() <= MAX_TITLE_BYTES {
        return raw.to_owned();
    }
    warnings.push(ImportWarning::new(ImportWarningKind::TruncatedTitle, source, format!("title exceeded {MAX_TITLE_BYTES} bytes and was truncated")));
    truncate_utf8_to_bytes(raw, MAX_TITLE_BYTES).to_owned()
}

/// Hands out `Constant N` names for unnamed info constants, skipping every name the sheet already uses.
pub struct UnnamedConstantNames {
    used: HashSet<String>,
    last: usize,
}

impl UnnamedConstantNames {
    /// Collect the names already used on one info sheet; blank names are ignored.
    #[must_use]
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        let used = names.into_iter().map(|name| name.trim().to_ascii_lowercase()).filter(|name| name.starts_with("constant ")).collect();
        Self { used, last: 0 }
    }

    /// Return the next free name.
    pub fn allocate(&mut self) -> String {
        loop {
            self.last = self.last.saturating_add(1);
            if !self.used.contains(&format!("constant {}", self.last)) {
                return format!("Constant {}", self.last);
            }
        }
    }
}
