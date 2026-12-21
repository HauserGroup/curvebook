//! PDF 1.7 Optional Content Groups (OCGs / named layers) for semantic scene groups.
//!
//! Maps `ScenePrimitive::PushGroup` / `PopGroup` hierarchies (`background`, `grid`, `ticks`,
//! `axes`, `titles`, `error-bars`, `series-*`, `annotations`, `legend`, `panel-*`) to ISO
//! 32000-1 §8.11 `/Type /OCG` objects, Catalog `/OCProperties` (with nested `/Order` arrays),
//! and balanced `/OC /OCn BDC ... EMC` marked-content blocks. Gated on `PdfVersion::Pdf17` so
//! `PdfVersion::Pdf14` output remains bit-identical.

use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;

use super::{format_pdf_info_string, write_pdf_obj};

/// A single registered PDF Optional Content Group (layer).
#[derive(Debug, Clone)]
pub(super) struct PdfOcgEntry {
    /// Human-readable layer name written to `/Name` in the `/OCG` dictionary.
    pub(super) name: String,
    /// Optional parent OCG index for nested semantic groups (e.g. `panel-0` -> `grid`).
    pub(super) parent: Option<usize>,
}

/// Document-wide registry of PDF Optional Content Groups (`PdfVersion::Pdf17` only).
#[derive(Default)]
pub(super) struct PdfOcgRegistry {
    pub(super) entries: Vec<PdfOcgEntry>,
    /// Deduplication map from `(parent_idx, canonical_name)` -> `ocg_idx`.
    lookup: BTreeMap<(Option<usize>, String), usize>,
}

impl PdfOcgRegistry {
    /// Register a semantic group `raw_id` under optional `parent`, returning its 0-based OCG index.
    ///
    /// Repeated occurrences of the same `(parent, name)` across pages or within a page reuse the
    /// same OCG index so each logical layer appears once in `/OCProperties /Order`.
    pub(super) fn register(&mut self, parent: Option<usize>, raw_id: &str) -> usize {
        let trimmed = raw_id.trim();
        let name = if trimmed.is_empty() { format!("layer-{}", self.entries.len() + 1) } else { trimmed.to_owned() };
        if let Some(&existing) = self.lookup.get(&(parent, name.clone())) {
            return existing;
        }
        let idx = self.entries.len();
        self.lookup.insert((parent, name.clone()), idx);
        self.entries.push(PdfOcgEntry { name, parent });
        idx
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Emit all `/Type /OCG` indirect objects for this document.
    pub(super) fn write_ocg_objects(&self, pdf: &mut Vec<u8>, offsets: &mut [usize], ocg_obj_ids: &[usize]) {
        for (entry, &obj_id) in self.entries.iter().zip(ocg_obj_ids.iter()) {
            let name_str = format_pdf_info_string(&entry.name);
            let dict = format!("<< /Type /OCG /Name {name_str} /Usage << /View << /ViewState /ON >> /Print << /PrintState /ON >> >> >>\n");
            write_pdf_obj(pdf, offsets, obj_id, dict.as_bytes());
        }
    }

    /// Format the Catalog `/OCProperties << ... >>` entry listing all OCGs and their hierarchical
    /// `/Order` array in paint order (ISO 32000-1 §8.11.4.3).
    pub(super) fn format_oc_properties(&self, ocg_obj_ids: &[usize]) -> String {
        let mut children: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
        for (idx, entry) in self.entries.iter().enumerate() {
            children.entry(entry.parent).or_default().push(idx);
        }

        let mut all_refs = String::with_capacity(ocg_obj_ids.len() * 8);
        for (i, &obj_id) in ocg_obj_ids.iter().enumerate() {
            if i > 0 {
                all_refs.push(' ');
            }
            let _ = write!(all_refs, "{obj_id} 0 R");
        }

        let mut order = String::with_capacity(ocg_obj_ids.len() * 10);
        write_order_tree(&children, ocg_obj_ids, None, &mut order);

        format!(
            "/OCProperties << /OCGs [{all_refs}] /D << /Name (Layers) /BaseState /ON /Order [{order}] /AS [<< /Event /Print /OCGs [{all_refs}] /Category [/Print] >>] >> >>"
        )
    }
}

fn write_order_tree(children: &BTreeMap<Option<usize>, Vec<usize>>, ocg_obj_ids: &[usize], parent: Option<usize>, out: &mut String) {
    let Some(list) = children.get(&parent) else {
        return;
    };
    let mut wrote_any = false;
    for &idx in list {
        let Some(&obj_id) = ocg_obj_ids.get(idx) else {
            continue;
        };
        if wrote_any {
            out.push(' ');
        }
        wrote_any = true;
        let _ = write!(out, "{obj_id} 0 R");
        if children.get(&Some(idx)).is_some_and(|sub| !sub.is_empty()) {
            out.push_str(" [");
            write_order_tree(children, ocg_obj_ids, Some(idx), out);
            out.push(']');
        }
    }
}
