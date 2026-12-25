//! `<SubColumnTitles>` parsing and assignment to table data sets, including the flattened layout
//! written by older CurveBook releases.

use curvebook_doc::{DataSetColumn, NestedTable, TableArchetype};
use curvebook_format_core::error::ImportWarning;
use curvebook_format_core::xml::XmlElement;

use crate::richtext::pzfx_element_to_markup;

use super::ParsedYColumn;
use super::sheet_id::{clamp_title, is_truthy_attr};

pub(super) struct ParsedSubColumnTitles {
    own_set: bool,
    /// Outer index = replicate subcolumn; inner index = Y-column index (`own_set`) or `0` (shared).
    by_subcol: Vec<Vec<String>>,
}

impl ParsedSubColumnTitles {
    /// Rebuild the replicate-by-column grid from the layout of older CurveBook releases, which wrote every
    /// title of the first Y column, then every title of the second, each in its own `<Subcolumn>`.
    pub(super) fn unflatten_legacy(&mut self, arch: &TableArchetype) {
        if !self.own_set {
            return;
        }
        let titles_per_col: Vec<usize> = match arch {
            TableArchetype::Xy(t) => vec![t.y_subcolumn_mode.subcolumn_count(); t.data_sets.len()],
            TableArchetype::Column(t) => vec![t.subcolumn_mode.subcolumn_count(); t.data_sets.len()],
            TableArchetype::Grouped(t) => vec![t.subcolumn_mode.subcolumn_count(); t.data_sets.len()],
            TableArchetype::Nested(t) => t.groups.iter().map(|g| g.subcolumn_titles.len()).collect(),
            TableArchetype::Contingency(t) => vec![1; t.data_sets.len()],
            TableArchetype::Survival(t) => vec![1; t.cohorts.len()],
            TableArchetype::PartsOfWhole(t) => vec![1; t.data_sets.len()],
            TableArchetype::MultipleVariables(_) => return,
        };
        let mut flat = std::mem::take(&mut self.by_subcol).into_iter().map(|row| row.into_iter().next().unwrap_or_default());
        let by_col: Vec<Vec<String>> = titles_per_col.iter().map(|&n| flat.by_ref().take(n).collect()).collect();
        let subcols = titles_per_col.iter().copied().max().unwrap_or(0);
        self.by_subcol = (0..subcols).map(|s| by_col.iter().map(|col| col.get(s).cloned().unwrap_or_default()).collect()).collect();
    }

    /// Give each Y column its shared titles, whose `+Error` / `Lower` hints decide the subcolumn order.
    pub(super) fn fill_missing_titles(&self, parsed_y: &mut [ParsedYColumn], expected_subcols: usize) {
        for (c_idx, col) in parsed_y.iter_mut().enumerate() {
            col.sub_titles.resize(col.sub_titles.len().max(expected_subcols), None);
            for (s_idx, slot) in col.sub_titles.iter_mut().enumerate() {
                if slot.as_deref().is_none_or(str::is_empty) {
                    *slot = self.title_for(c_idx, s_idx).map(str::to_owned);
                }
            }
        }
    }

    pub(super) fn is_per_column(&self) -> bool {
        self.own_set
    }

    pub(super) fn title_for(&self, col_idx: usize, subcol_idx: usize) -> Option<&str> {
        let row = self.by_subcol.get(subcol_idx)?;
        let title = if self.own_set { row.get(col_idx) } else { row.first() }?;
        (!title.is_empty()).then_some(title.as_str())
    }
}

pub(super) fn parse_subcolumn_titles_element(
    table_el: &XmlElement,
    table_id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> Option<ParsedSubColumnTitles> {
    let sct_el = table_el.first_child("SubColumnTitles")?;
    let own_set = is_truthy_attr(sct_el.attr("OwnSet"));
    let mut by_subcol = Vec::new();
    for sub_el in sct_el.children_named("Subcolumn") {
        let row: Vec<String> = sub_el.children_named("d").map(|d_el| clamp_title(pzfx_element_to_markup(d_el).trim(), table_id, warnings)).collect();
        by_subcol.push(row);
    }
    Some(ParsedSubColumnTitles { own_set, by_subcol })
}

pub(super) fn build_optional_subcolumn_titles(sub_titles: &[Option<String>], expected_subcols: usize) -> Vec<String> {
    if expected_subcols == 0 {
        return Vec::new();
    }
    let any_non_empty = sub_titles.iter().take(expected_subcols).any(|t| t.as_deref().is_some_and(|s| !s.is_empty()));
    if !any_non_empty {
        return Vec::new();
    }
    (0..expected_subcols).map(|idx| sub_titles.get(idx).and_then(|o| o.clone()).unwrap_or_default()).collect()
}

/// `upper_limit_first` says, per Y column, whether the file stores the upper limit before the lower one.
pub(super) fn apply_table_subcolumn_titles(
    arch: &mut TableArchetype,
    parsed_y: &[ParsedYColumn],
    sct: Option<&ParsedSubColumnTitles>,
    upper_limit_first: &[bool],
) {
    let (data_sets, expected_subcols, upper_limit_first) = match arch {
        TableArchetype::Xy(t) => (&mut t.data_sets, t.y_subcolumn_mode.subcolumn_count(), upper_limit_first),
        TableArchetype::Column(t) => (&mut t.data_sets, t.subcolumn_mode.subcolumn_count(), upper_limit_first),
        TableArchetype::Grouped(t) => (&mut t.data_sets, t.subcolumn_mode.subcolumn_count(), upper_limit_first),
        TableArchetype::Contingency(t) => (&mut t.data_sets, 1, &[][..]),
        TableArchetype::Survival(t) => (&mut t.cohorts, 1, &[][..]),
        TableArchetype::PartsOfWhole(t) => (&mut t.data_sets, 1, &[][..]),
        TableArchetype::MultipleVariables(_) => return,
        TableArchetype::Nested(nested) => return apply_nested_subcolumn_titles(nested, parsed_y, sct),
    };
    apply_dataset_subcolumn_titles(data_sets, expected_subcols, upper_limit_first, parsed_y, sct);
}

fn apply_dataset_subcolumn_titles(
    data_sets: &mut [DataSetColumn],
    expected_subcols: usize,
    upper_limit_first: &[bool],
    parsed_y: &[ParsedYColumn],
    sct: Option<&ParsedSubColumnTitles>,
) {
    if expected_subcols == 0 {
        return;
    }
    for (c_idx, ds) in data_sets.iter_mut().enumerate() {
        let mut resolved = vec![String::new(); expected_subcols];
        if let Some(spec) = sct {
            for (s_idx, slot) in resolved.iter_mut().enumerate() {
                let wire_idx = if upper_limit_first.get(c_idx) == Some(&true) {
                    match s_idx {
                        1 => 2,
                        2 => 1,
                        other => other,
                    }
                } else {
                    s_idx
                };
                if let Some(title) = spec.title_for(c_idx, wire_idx) {
                    *slot = title.to_owned();
                }
            }
        }
        if let Some(col) = parsed_y.get(c_idx) {
            for (s_idx, slot) in resolved.iter_mut().enumerate() {
                if slot.is_empty()
                    && let Some(Some(sub_title)) = col.sub_titles.get(s_idx)
                    && !sub_title.is_empty()
                {
                    *slot = sub_title.clone();
                }
            }
        }
        if resolved.iter().any(|t| !t.is_empty()) {
            ds.subcolumn_titles = resolved;
        }
    }
}

fn apply_nested_subcolumn_titles(nested: &mut NestedTable, parsed_y: &[ParsedYColumn], sct: Option<&ParsedSubColumnTitles>) {
    for (g_idx, grp) in nested.groups.iter_mut().enumerate() {
        if let Some(spec) = sct {
            for (s_idx, slot) in grp.subcolumn_titles.iter_mut().enumerate() {
                if let Some(title) = spec.title_for(g_idx, s_idx) {
                    *slot = title.to_owned();
                }
            }
        }
        if let Some(col) = parsed_y.get(g_idx) {
            for (s_idx, maybe_title) in col.sub_titles.iter().enumerate() {
                if let Some(sub_title) = maybe_title
                    && !sub_title.is_empty()
                    && let Some(slot) = grp.subcolumn_titles.get_mut(s_idx)
                {
                    *slot = sub_title.clone();
                }
            }
        }
    }
}
