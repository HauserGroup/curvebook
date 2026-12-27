//! Descriptor lookup functions, [`AnalysisKind`] metadata methods, and compile-time registry invariants.

use crate::TableKind;

use super::super::AnalysisKind;
use super::table::ALL_ANALYSIS_DESCRIPTORS;
use super::types::{AnalysisDomainKind, AnalysisKindDescriptor, AnalysisKindId, AnalysisRecomputeStrategy};

/// Return the complete slice of all [`AnalysisKindDescriptor`] records in canonical order.
#[must_use]
pub const fn all_analysis_descriptors() -> &'static [AnalysisKindDescriptor] {
    &ALL_ANALYSIS_DESCRIPTORS
}

/// Return the [`AnalysisKindDescriptor`] for a concrete [`AnalysisKind`] instance.
#[must_use]
pub const fn descriptor_for_kind(kind: &AnalysisKind) -> &'static AnalysisKindDescriptor {
    AnalysisKindId::from_kind(kind).descriptor()
}

/// Return the [`AnalysisKindDescriptor`] for a discriminant [`AnalysisKindId`].
#[must_use]
pub const fn descriptor_for_id(id: AnalysisKindId) -> &'static AnalysisKindDescriptor {
    id.descriptor()
}

/// Look up an [`AnalysisKindDescriptor`] by its exact canonical kebab-case [`AnalysisKindDescriptor::slug`].
#[must_use]
pub fn descriptor_by_slug(slug: &str) -> Option<&'static AnalysisKindDescriptor> {
    let trimmed = slug.trim();
    ALL_ANALYSIS_DESCRIPTORS.iter().find(|desc| desc.slug == trimmed)
}

/// Look up an [`AnalysisKindDescriptor`] by its exact Serde/Rust [`AnalysisKind`] variant name.
#[must_use]
pub fn descriptor_by_serde_variant(variant: &str) -> Option<&'static AnalysisKindDescriptor> {
    let trimmed = variant.trim();
    ALL_ANALYSIS_DESCRIPTORS.iter().find(|desc| desc.serde_variant == trimmed)
}

/// Look up an [`AnalysisKindDescriptor`] by any engine `kind` shorthand alias (trimmed, ASCII case-insensitive).
#[must_use]
pub fn descriptor_by_shorthand(shorthand: &str) -> Option<&'static AnalysisKindDescriptor> {
    let norm = shorthand.trim();
    if norm.is_empty() {
        return None;
    }
    ALL_ANALYSIS_DESCRIPTORS.iter().find(|desc| desc.accepts_shorthand(norm))
}

/// Look up an [`AnalysisKindDescriptor`] by an interactive UI `ANALYSIS_CATALOG` identifier.
#[must_use]
pub fn descriptor_by_ui_catalog_id(catalog_id: &str) -> Option<&'static AnalysisKindDescriptor> {
    let trimmed = catalog_id.trim();
    ALL_ANALYSIS_DESCRIPTORS.iter().find(|desc| desc.has_ui_catalog_id(trimmed))
}

/// Resolve an [`AnalysisKindDescriptor`] from a slug, Serde variant name, shorthand alias, or UI catalog ID.
#[must_use]
pub fn resolve_analysis_descriptor(query: &str) -> Option<&'static AnalysisKindDescriptor> {
    descriptor_by_slug(query)
        .or_else(|| descriptor_by_serde_variant(query))
        .or_else(|| descriptor_by_shorthand(query))
        .or_else(|| descriptor_by_ui_catalog_id(query))
}

/// Return the default [`AnalysisKindId`] selected by `analysis.run` when `kind` is omitted for `table_kind`.
#[must_use]
pub const fn default_analysis_kind_id_for_table(table_kind: TableKind) -> AnalysisKindId {
    match table_kind {
        TableKind::Xy => AnalysisKindId::NonlinearRegression,
        TableKind::Column => AnalysisKindId::OneWayAnova,
        TableKind::Grouped => AnalysisKindId::FactorialAnova,
        TableKind::Contingency => AnalysisKindId::Contingency,
        TableKind::Survival => AnalysisKindId::Survival,
        TableKind::MultipleVariables => AnalysisKindId::Multivariate,
        TableKind::Nested => AnalysisKindId::NestedComparison,
        TableKind::PartsOfWhole => AnalysisKindId::Contingency,
    }
}

impl AnalysisKind {
    /// Return the unit discriminant [`AnalysisKindId`] for this variant.
    #[must_use]
    pub const fn id(&self) -> AnalysisKindId {
        AnalysisKindId::from_kind(self)
    }

    /// Return the static [`AnalysisKindDescriptor`] describing this variant.
    #[must_use]
    pub const fn descriptor(&self) -> &'static AnalysisKindDescriptor {
        descriptor_for_kind(self)
    }

    /// Return the canonical kebab-case documentation/registry slug for this variant.
    #[must_use]
    pub const fn slug(&self) -> &'static str {
        self.descriptor().slug
    }

    /// Return the owning computation domain ([`AnalysisDomainKind`]) for this variant.
    #[must_use]
    pub const fn domain(&self) -> AnalysisDomainKind {
        self.descriptor().domain
    }

    /// Return the reactive DAG recomputation routing strategy for this variant.
    #[must_use]
    pub const fn recompute_strategy(&self) -> AnalysisRecomputeStrategy {
        self.descriptor().recompute_strategy
    }
}

pub(super) const fn table_kind_eq(a: TableKind, b: TableKind) -> bool {
    matches!(
        (a, b),
        (TableKind::Xy, TableKind::Xy)
            | (TableKind::Column, TableKind::Column)
            | (TableKind::Grouped, TableKind::Grouped)
            | (TableKind::Contingency, TableKind::Contingency)
            | (TableKind::Survival, TableKind::Survival)
            | (TableKind::PartsOfWhole, TableKind::PartsOfWhole)
            | (TableKind::MultipleVariables, TableKind::MultipleVariables)
            | (TableKind::Nested, TableKind::Nested)
    )
}

const fn const_str_eq(a: &str, b: &str) -> bool {
    let (mut ab, mut bb) = (a.as_bytes(), b.as_bytes());
    if ab.len() != bb.len() {
        return false;
    }
    while let ([ah, at @ ..], [bh, bt @ ..]) = (ab, bb) {
        if *ah != *bh {
            return false;
        }
        ab = at;
        bb = bt;
    }
    true
}

const fn const_ascii_eq_ignore_case(a: &str, b: &str) -> bool {
    let (mut ab, mut bb) = (a.as_bytes(), b.as_bytes());
    if ab.len() != bb.len() {
        return false;
    }
    while let ([ah, at @ ..], [bh, bt @ ..]) = (ab, bb) {
        if !ah.eq_ignore_ascii_case(bh) {
            return false;
        }
        ab = at;
        bb = bt;
    }
    true
}

const fn const_anchor_matches_slug(anchor: &str, slug: &str) -> bool {
    const PREFIX: &[u8] = b"analysis-";
    let mut ab = anchor.as_bytes();
    let mut sb = slug.as_bytes();
    if ab.len() != PREFIX.len() + sb.len() {
        return false;
    }
    let mut pb = PREFIX;
    while let ([ah, at @ ..], [ph, pt @ ..]) = (ab, pb) {
        if *ah != *ph {
            return false;
        }
        ab = at;
        pb = pt;
    }
    while let ([ah, at @ ..], [sh, st @ ..]) = (ab, sb) {
        if *ah != *sh {
            return false;
        }
        ab = at;
        sb = st;
    }
    true
}

const fn const_slice_contains(haystack: &[&str], needle: &str) -> bool {
    let mut rest = haystack;
    while let [head, tail @ ..] = rest {
        if const_str_eq(head, needle) {
            return true;
        }
        rest = tail;
    }
    false
}

const fn verify_descriptor_entry(idx: usize, expected_id: AnalysisKindId, desc: &AnalysisKindDescriptor) {
    assert!(expected_id as usize == idx);
    assert!(desc.id as usize == idx);
    assert!(desc.id.descriptor().id as usize == idx);
    assert!(!desc.slug.is_empty());
    assert!(!desc.serde_variant.is_empty());
    assert!(!desc.title.is_empty());
    assert!(!desc.short_label.is_empty());
    assert!(!desc.description.is_empty());
    if desc.user_creatable {
        assert!(!desc.canonical_shorthand.is_empty());
        assert!(!desc.shorthands.is_empty());
        assert!(!desc.compatible_table_kinds.is_empty());
        assert!(const_slice_contains(desc.shorthands, desc.canonical_shorthand));
    } else {
        assert!(desc.canonical_shorthand.is_empty());
        assert!(desc.shorthands.is_empty());
        assert!(desc.ui_catalog_ids.is_empty());
    }
    assert!(const_anchor_matches_slug(desc.docs_anchor, desc.slug));
}

const fn verify_pairwise_uniqueness(a: &AnalysisKindDescriptor, b: &AnalysisKindDescriptor) {
    assert!(a.id as usize != b.id as usize);
    assert!(!const_str_eq(a.slug, b.slug));
    assert!(!const_str_eq(a.serde_variant, b.serde_variant));
    assert!(!const_str_eq(a.docs_anchor, b.docs_anchor));
    let mut sa_rest = a.shorthands;
    while let [sa, sa_tail @ ..] = sa_rest {
        assert!(!sa.is_empty());
        let mut sb_rest = b.shorthands;
        while let [sb, sb_tail @ ..] = sb_rest {
            assert!(!const_ascii_eq_ignore_case(sa, sb));
            sb_rest = sb_tail;
        }
        sa_rest = sa_tail;
    }
    let mut ca_rest = a.ui_catalog_ids;
    while let [ca, ca_tail @ ..] = ca_rest {
        assert!(!ca.is_empty());
        let mut cb_rest = b.ui_catalog_ids;
        while let [cb, cb_tail @ ..] = cb_rest {
            assert!(!const_str_eq(ca, cb));
            cb_rest = cb_tail;
        }
        ca_rest = ca_tail;
    }
}

// Compile-time bijection, completeness, and uniqueness invariant verification.
const _: () = {
    let mut i = 0;
    let mut all_ids = AnalysisKindId::ALL.as_slice();
    let mut outer = ALL_ANALYSIS_DESCRIPTORS.as_slice();
    while let ([id, rest_ids @ ..], [a, rest_a @ ..]) = (all_ids, outer) {
        verify_descriptor_entry(i, *id, a);
        let mut inner = rest_a;
        while let [b, rest_b @ ..] = inner {
            verify_pairwise_uniqueness(a, b);
            inner = rest_b;
        }
        all_ids = rest_ids;
        outer = rest_a;
        i += 1;
    }
    assert!(i == AnalysisKindId::COUNT);
    assert!(all_ids.is_empty());
};
