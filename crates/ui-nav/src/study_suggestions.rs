//! Pure UI-toolkit-free study-role suggestions, diff review, and source labeling (`R38.8`).
//!
//! Heading-based suggestions are strictly **proposals requiring explicit human acceptance**.
//! Neutral headings, positional pairing, and column order never infer roles or independence.

use curvebook_doc::{DataSheet, StudyDeclaration, StudyNormalizationBasis, StudyRoleSlot, StudySourceRef, TableArchetype, default_column_label};

/// One heading-derived suggestion requiring explicit user acceptance before staging or saving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudySuggestion {
    /// Target role slot on [`StudyDeclaration`].
    pub slot: StudyRoleSlot,
    /// Stable column binding proposed for the slot.
    pub source: StudySourceRef,
    /// Original heading text that triggered the suggestion.
    pub heading: String,
    /// Plain-language explanation of why the heading matched.
    pub reason: String,
}

/// Optional quantity label / units extracted from an explicit parenthetical unit in a heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantitySuggestion {
    /// Label prefix before the parenthetical unit.
    pub quantity_label: String,
    /// Explicit unit string found inside parentheses (never invented when absent).
    pub units: String,
}

/// One human-readable field difference between saved and drafted [`StudyDeclaration`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudyDesignDiffEntry {
    /// Field label shown during contextual review.
    pub field: &'static str,
    /// Previous persisted value (or `"Unspecified"`).
    pub before: String,
    /// Drafted value (or `"Unspecified"`).
    pub after: String,
}

/// Return the display title of zero-based data column `col` on `ds`, or `""` if unnamed.
#[must_use]
pub fn data_sheet_column_title(ds: &DataSheet, col: usize) -> &str {
    match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.get(col).map_or("", |d| d.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(col).map_or("", |d| d.title.as_str()),
        TableArchetype::Xy(t) => t.data_sets.get(col).map_or("", |d| d.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(col).map_or("", |g| g.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(col).map_or("", |d| d.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(col).map_or("", |d| d.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).map_or("", |d| d.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(col).map_or("", |v| v.title.as_str()),
    }
}

/// Format a column binding option without inventing dummy labels for unnamed groups.
#[must_use]
pub fn format_study_column_option(ds: &DataSheet, col: usize) -> String {
    let ref_tag = format!("Col {}", default_column_label(col));
    let title = data_sheet_column_title(ds, col).trim();
    if title.is_empty() { ref_tag } else { format!("{ref_tag} \u{00b7} {title}") }
}

/// Format a [`StudySourceRef`] for compact contextual review (`"Unspecified"` when `None`).
#[must_use]
pub fn format_study_source_label(ds: &DataSheet, source: Option<&StudySourceRef>) -> String {
    let Some(src) = source else {
        return String::from("Unspecified");
    };
    let col_count = ds.archetype.column_count();
    match src {
        StudySourceRef::Column { col } => {
            if *col >= col_count {
                format!("Conflict: Col {} (out of range)", default_column_label(*col))
            } else {
                format_study_column_option(ds, *col)
            }
        }
        StudySourceRef::Level { col, level_index, label } => {
            let base = if *col >= col_count {
                format!("Conflict: Col {} (out of range)", default_column_label(*col))
            } else {
                format_study_column_option(ds, *col)
            };
            match (label.as_deref().map(str::trim).filter(|s| !s.is_empty()), level_index) {
                (Some(lbl), _) => format!("{base} = \"{lbl}\""),
                (None, Some(idx)) => format!("{base} [level {}]", idx.saturating_add(1)),
                (None, None) => base,
            }
        }
        StudySourceRef::Sheet { sheet_id, col } => match col {
            Some(c) => format!("{} ({})", sheet_id.as_str(), default_column_label(*c)),
            None => sheet_id.as_str().to_owned(),
        },
        StudySourceRef::Broken { previous_col, reason } => {
            let detail = reason.as_deref().unwrap_or("missing source");
            match previous_col {
                Some(prev) => format!("Conflict: {detail} (was Col {})", default_column_label(*prev)),
                None => format!("Conflict: {detail}"),
            }
        }
    }
}

fn format_normalization_label(ds: &DataSheet, norm: Option<&StudyNormalizationBasis>) -> String {
    match norm {
        None => String::from("Unspecified"),
        Some(StudyNormalizationBasis::None) => String::from("None (raw)"),
        Some(StudyNormalizationBasis::Reference { source }) => format!("Reference: {}", format_study_source_label(ds, Some(source))),
        Some(StudyNormalizationBasis::Denominator { source }) => format!("Denominator: {}", format_study_source_label(ds, Some(source))),
        Some(StudyNormalizationBasis::Custom { description }) => description.clone(),
    }
}

fn normalize_tokens(heading: &str) -> Vec<String> {
    heading.split(|c: char| !c.is_alphanumeric()).filter(|tok| !tok.is_empty()).map(str::to_ascii_lowercase).collect()
}

fn classify_heading_slot(heading: &str) -> Option<(StudyRoleSlot, &'static str)> {
    let tokens = normalize_tokens(heading);
    if tokens.is_empty() {
        return None;
    }
    const BLOCK_WORDS: &[&str] = &["day", "days", "block", "blocks", "batch", "plate", "run", "session"];
    const PARENT_WORDS: &[&str] = &["culture", "litter", "donor", "patient", "subject", "mouse", "animal", "well", "dish"];
    const ALLOC_WORDS: &[&str] = &["group", "treatment", "arm", "condition", "drug", "genotype", "cohort"];

    if tokens.iter().any(|t| BLOCK_WORDS.contains(&t.as_str())) {
        return Some((StudyRoleSlot::Block, "heading names a blocking/batch factor"));
    }
    if tokens.iter().any(|t| PARENT_WORDS.contains(&t.as_str())) {
        return Some((StudyRoleSlot::Parent, "heading names a parent/nested grouping factor"));
    }
    if tokens.iter().any(|t| ALLOC_WORDS.contains(&t.as_str())) {
        return Some((StudyRoleSlot::Allocation, "heading names a treatment/allocation factor"));
    }
    None
}

/// Propose optional study-role bindings from unambiguous column heading nouns (`R38.8`).
///
/// Guarantees:
/// - **Never** suggests [`StudyRoleSlot::IndependentUnit`]: statistical independence must always
///   be declared explicitly by the analyst.
/// - **Never** proposes bindings for neutral headings (`G1`, `G2`, `G3`, `A`, `B`, `C`, empty) or
///   positional pairing (`PairedRepeatedMeasures`).
/// - Skips slots already populated on `current`.
#[must_use]
pub fn suggest_study_roles(ds: &DataSheet, current: Option<&StudyDeclaration>) -> Vec<StudySuggestion> {
    let mut out = Vec::new();
    let mut seen_slots = [false; 3]; // [Allocation, Block, Parent]
    if let Some(cur) = current {
        seen_slots[0] = cur.allocation.is_some();
        seen_slots[1] = cur.block.is_some();
        seen_slots[2] = cur.parent.is_some();
    }

    for col in 0..ds.archetype.column_count() {
        let heading = data_sheet_column_title(ds, col).trim();
        let Some((slot, reason)) = classify_heading_slot(heading) else {
            continue;
        };
        let slot_idx = match slot {
            StudyRoleSlot::Allocation => 0,
            StudyRoleSlot::Block => 1,
            StudyRoleSlot::Parent => 2,
            StudyRoleSlot::IndependentUnit | StudyRoleSlot::ReferenceGroup | StudyRoleSlot::NormalizationBasis => continue,
        };
        if seen_slots.get(slot_idx).copied().unwrap_or(true) {
            continue;
        }
        if let Some(flag) = seen_slots.get_mut(slot_idx) {
            *flag = true;
        }
        out.push(StudySuggestion { slot, source: StudySourceRef::Column { col }, heading: heading.to_owned(), reason: String::from(reason) });
    }
    out
}

/// Extract an explicit parenthetical unit from a heading (e.g. `"Response (%)"`) as a suggestion.
/// Returns `None` when no explicit unit is present — never invents units.
#[must_use]
pub fn suggest_quantity_from_heading(heading: &str) -> Option<QuantitySuggestion> {
    let trimmed = heading.trim();
    let open = trimmed.rfind('(')?;
    let rest = trimmed.get(open + 1..)?;
    let close = rest.strip_suffix(')')?;
    let units = close.trim();
    let label = trimmed.get(..open)?.trim();
    if label.is_empty() || units.is_empty() {
        return None;
    }
    Some(QuantitySuggestion { quantity_label: label.to_owned(), units: units.to_owned() })
}

/// Compute human-readable field differences between `saved` and `draft` [`StudyDeclaration`]s.
#[must_use]
pub fn diff_study_designs(ds: &DataSheet, saved: Option<&StudyDeclaration>, draft: Option<&StudyDeclaration>) -> Vec<StudyDesignDiffEntry> {
    let s = saved.cloned().unwrap_or_default();
    let d = draft.cloned().unwrap_or_default();
    let mut out = Vec::new();
    let mut push_if_changed = |field: &'static str, before: String, after: String| {
        if before != after {
            out.push(StudyDesignDiffEntry { field, before, after });
        }
    };
    push_if_changed("Allocation", format_study_source_label(ds, s.allocation.as_ref()), format_study_source_label(ds, d.allocation.as_ref()));
    push_if_changed("Block", format_study_source_label(ds, s.block.as_ref()), format_study_source_label(ds, d.block.as_ref()));
    push_if_changed("Parent", format_study_source_label(ds, s.parent.as_ref()), format_study_source_label(ds, d.parent.as_ref()));
    push_if_changed(
        "Independent unit",
        format_study_source_label(ds, s.independent_unit.as_ref()),
        format_study_source_label(ds, d.independent_unit.as_ref()),
    );
    push_if_changed(
        "Quantity label",
        s.quantity_label.as_deref().map(str::trim).filter(|v| !v.is_empty()).unwrap_or("Unspecified").to_owned(),
        d.quantity_label.as_deref().map(str::trim).filter(|v| !v.is_empty()).unwrap_or("Unspecified").to_owned(),
    );
    push_if_changed(
        "Units",
        s.units.as_deref().map(str::trim).filter(|v| !v.is_empty()).unwrap_or("Unspecified").to_owned(),
        d.units.as_deref().map(str::trim).filter(|v| !v.is_empty()).unwrap_or("Unspecified").to_owned(),
    );
    push_if_changed(
        "Reference group",
        format_study_source_label(ds, s.reference_group.as_ref()),
        format_study_source_label(ds, d.reference_group.as_ref()),
    );
    push_if_changed(
        "Normalization",
        format_normalization_label(ds, s.normalization_basis.as_ref()),
        format_normalization_label(ds, d.normalization_basis.as_ref()),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ColumnDesignHint, ColumnTable, MultipleVariablesTable};

    #[test]
    fn neutral_headings_and_positional_pairing_never_suggest_roles_or_independence() {
        let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
        col.data_sets[0].title = String::from("G1");
        col.data_sets[1].title = String::from("G2");
        col.data_sets[2].title = String::from("G3");
        let ds = DataSheet::new("c1", "Neutral", TableArchetype::Column(col)).unwrap();
        assert!(suggest_study_roles(&ds, None).is_empty(), "neutral headings & positional pairing must yield zero suggestions");
        assert!(suggest_quantity_from_heading("G1").is_none());
    }

    #[test]
    fn suggestive_headings_propose_only_non_independence_roles_and_respect_existing_bindings() {
        let mut mv = MultipleVariablesTable::new(4, 3).unwrap();
        mv.variables[0].title = String::from("Treatment");
        mv.variables[1].title = String::from("DayBlock");
        mv.variables[2].title = String::from("Culture");
        mv.variables[3].title = String::from("Response (%)");
        let ds = DataSheet::new("m1", "Suggestive", TableArchetype::MultipleVariables(mv)).unwrap();

        let suggestions = suggest_study_roles(&ds, None);
        assert!(suggestions.iter().any(|s| s.slot == StudyRoleSlot::Allocation && s.source == StudySourceRef::Column { col: 0 }));
        assert!(suggestions.iter().any(|s| s.slot == StudyRoleSlot::Parent && s.source == StudySourceRef::Column { col: 2 }));
        // "DayBlock" is one token so only explicit tokens match; verify IndependentUnit is NEVER suggested.
        assert!(!suggestions.iter().any(|s| s.slot == StudyRoleSlot::IndependentUnit));

        let qty = suggest_quantity_from_heading("Response (%)").expect("explicit parenthetical unit");
        assert_eq!(qty.quantity_label, "Response");
        assert_eq!(qty.units, "%");

        // Already-declared allocation suppresses duplicate suggestion.
        let existing = StudyDeclaration { allocation: Some(StudySourceRef::Column { col: 0 }), ..StudyDeclaration::default() };
        assert!(!suggest_study_roles(&ds, Some(&existing)).iter().any(|s| s.slot == StudyRoleSlot::Allocation));
    }

    #[test]
    fn diff_study_designs_reports_exact_changes_and_unspecified_fallbacks() {
        let mut mv = MultipleVariablesTable::new(2, 2).unwrap();
        mv.variables[0].title = String::from("Arm");
        mv.variables[1].title = String::new();
        let ds = DataSheet::new("m2", "Diff", TableArchetype::MultipleVariables(mv)).unwrap();
        let draft = StudyDeclaration {
            allocation: Some(StudySourceRef::Column { col: 0 }),
            parent: Some(StudySourceRef::Column { col: 1 }),
            ..StudyDeclaration::default()
        };
        let diffs = diff_study_designs(&ds, None, Some(&draft));
        assert_eq!(diffs.len(), 2);
        assert_eq!(diffs[0].field, "Allocation");
        assert_eq!(diffs[0].before, "Unspecified");
        assert_eq!(diffs[0].after, "Col A \u{00b7} Arm");
        assert_eq!(diffs[1].field, "Parent");
        assert_eq!(diffs[1].after, "Col B");
        assert!(diff_study_designs(&ds, Some(&draft), Some(&draft)).is_empty());
    }
}
