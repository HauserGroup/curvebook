//! Typed, source-bound live figure caption spans (`R38.9`, spec `03a` §5).
//!
//! Shares binding, invalidation, poisoning, and review-state rules cleanly for live figure
//! captions (and reusable by future inline results/equations under `R40.27` and `R40.70`).
//!
//! Core invariants:
//! - Missing or deleted targets poison to [`CaptionBindingTarget::Broken`] and
//!   [`CaptionSpanReviewState::SourceMissing`]; they never silently rebind to another group or sheet.
//! - Author-written prose is stored verbatim and never searched for numbers or machine-translated
//!   on locale switches.
//! - Overridden facts retain both literal author wording and the last reviewed typed value + unit
//!   so inspectors and export preflight can display changes like `"6 complete days → 5 complete days"`.
//! - Dismissing a review reminder never certifies stale text: a subsequent change away from the
//!   dismissed value re-flags [`CaptionSpanReviewState::PendingReview`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::{DocError, validate_title};
use crate::ids::SheetId;
use crate::result::CountingUnit;
use crate::schema::{
    SchemaNode, array_schema, bool_schema, enum_schema, integer_schema, nullable_schema, object_schema, one_of_schema, ref_schema, string_schema,
};

/// Bounded maximum number of spans inside a single [`FigureCaptionSpec`].
pub const MAX_CAPTION_SPANS: usize = 128;

/// Axis slot referenced by a [`CaptionBindingTarget::AxisUnit`] binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionAxisSlot {
    /// Horizontal X axis.
    X,
    /// Primary left vertical Y axis.
    Y,
    /// Secondary right vertical Y2 axis.
    Y2,
}

/// Stable, source-bound dependency target for a linked or overridden caption span.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptionBindingTarget {
    /// Bound to the owning graph sheet revision.
    Graph {
        /// Owning graph sheet identifier.
        sheet_id: SheetId,
    },
    /// Bound to an upstream statistical result sheet.
    Result {
        /// Referenced result sheet identifier.
        result_sheet_id: SheetId,
    },
    /// Bound to one pairwise comparison inside an upstream result sheet.
    Comparison {
        /// Referenced result sheet identifier.
        result_sheet_id: SheetId,
        /// Zero-based first group index.
        group_a: usize,
        /// Zero-based second group index.
        group_b: usize,
    },
    /// Bound to one specific group inside a source data table (never relabels another group).
    Group {
        /// Referenced source data sheet identifier.
        source_sheet_id: SheetId,
        /// Zero-based group/column index inside `source_sheet_id`.
        group_index: usize,
        /// Optional expected group/column title recorded at bind time so positional shifts
        /// (for example deleting group 0) poison the link rather than silently relabeling.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_label: Option<String>,
    },
    /// Bound to an axis unit declaration slot.
    AxisUnit {
        /// Axis slot (`X`, `Y`, or `Y2`).
        axis: CaptionAxisSlot,
    },
    /// Bound to a panel identifier inside a multi-panel figure or layout.
    Panel {
        /// Stable panel identifier.
        panel_id: String,
    },
    /// Bound to a specific counting unit on a source/result pair.
    CountingUnit {
        /// Optional result sheet identifier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result_sheet_id: Option<SheetId>,
        /// Owning source data sheet identifier.
        source_sheet_id: SheetId,
        /// Declared counting unit for the span.
        unit: CountingUnit,
    },
    /// Poisoned binding retained when its target sheet or group was removed (never rebinds).
    Broken {
        /// Human-readable reason explaining why the binding broke.
        reason: String,
        /// Former sheet identifier, if known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        former_sheet_id: Option<SheetId>,
        /// Former zero-based group index, if known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        former_group_index: Option<usize>,
    },
}

impl CaptionBindingTarget {
    /// Remap referenced [`SheetId`]s in place without rebinding missing targets.
    pub fn remap_sheet_ids(&mut self, remap: &BTreeMap<SheetId, SheetId>) {
        let apply = |id: &mut SheetId| {
            if let Some(next) = remap.get(id) {
                *id = next.clone();
            }
        };
        match self {
            Self::Graph { sheet_id } => apply(sheet_id),
            Self::Result { result_sheet_id } | Self::Comparison { result_sheet_id, .. } => apply(result_sheet_id),
            Self::Group { source_sheet_id, .. } => apply(source_sheet_id),
            Self::CountingUnit { result_sheet_id, source_sheet_id, .. } => {
                if let Some(rid) = result_sheet_id {
                    apply(rid);
                }
                apply(source_sheet_id);
            }
            Self::Broken { former_sheet_id: Some(fid), .. } => apply(fid),
            Self::Broken { former_sheet_id: None, .. } | Self::AxisUnit { .. } | Self::Panel { .. } => {}
        }
    }

    /// Poison this binding to [`Self::Broken`] if any referenced sheet is absent from `existing_sheets`.
    /// Returns `true` if the binding transitioned into `Broken`.
    pub fn poison_missing_sheet(&mut self, existing_sheets: &BTreeSet<SheetId>) -> bool {
        let missing = match self {
            Self::Graph { sheet_id } if !existing_sheets.contains(sheet_id) => Some((sheet_id.clone(), None, "bound graph sheet deleted")),
            Self::Result { result_sheet_id } if !existing_sheets.contains(result_sheet_id) => {
                Some((result_sheet_id.clone(), None, "bound result sheet deleted"))
            }
            Self::Comparison { result_sheet_id, .. } if !existing_sheets.contains(result_sheet_id) => {
                Some((result_sheet_id.clone(), None, "bound comparison result deleted"))
            }
            Self::Group { source_sheet_id, group_index, .. } if !existing_sheets.contains(source_sheet_id) => {
                Some((source_sheet_id.clone(), Some(*group_index), "bound source group sheet deleted"))
            }
            Self::CountingUnit { result_sheet_id, source_sheet_id, .. } => {
                if let Some(rid) = result_sheet_id
                    && !existing_sheets.contains(rid)
                {
                    Some((rid.clone(), None, "bound result sheet deleted"))
                } else if !existing_sheets.contains(source_sheet_id) {
                    Some((source_sheet_id.clone(), None, "bound source sheet deleted"))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some((former_id, former_group_index, reason)) = missing {
            *self = Self::Broken { reason: reason.to_owned(), former_sheet_id: Some(former_id), former_group_index };
            true
        } else {
            false
        }
    }

    /// Poison a [`Self::Group`] binding when its group index no longer exists in the source table.
    pub fn poison_missing_group(&mut self, reason: impl Into<String>) -> bool {
        if let Self::Group { source_sheet_id, group_index, .. } = self {
            let former_sheet_id = Some(source_sheet_id.clone());
            let former_group_index = Some(*group_index);
            *self = Self::Broken { reason: reason.into(), former_sheet_id, former_group_index };
            true
        } else {
            false
        }
    }

    /// Validate any embedded string/ID lengths.
    pub fn validate(&self) -> Result<(), DocError> {
        match self {
            Self::Graph { sheet_id } | Self::Result { result_sheet_id: sheet_id } | Self::Comparison { result_sheet_id: sheet_id, .. } => {
                sheet_id.validate_non_empty_bounded()
            }
            Self::Group { source_sheet_id, .. } => source_sheet_id.validate_non_empty_bounded(),
            Self::CountingUnit { result_sheet_id, source_sheet_id, .. } => {
                if let Some(rid) = result_sheet_id {
                    rid.validate_non_empty_bounded()?;
                }
                source_sheet_id.validate_non_empty_bounded()
            }
            Self::Panel { panel_id } => validate_title(panel_id),
            Self::Broken { reason, former_sheet_id, .. } => {
                validate_title(reason)?;
                if let Some(fid) = former_sheet_id {
                    fid.validate_non_empty_bounded()?;
                }
                Ok(())
            }
            Self::AxisUnit { .. } => Ok(()),
        }
    }
}

/// Review state attached to an overridden or source-bound caption span.
///
/// [`Self::Dismissed`] is explicitly distinct from [`Self::Current`]: dismissing a reminder
/// records `at_value` without certifying stale text, so a subsequent change away from `at_value`
/// transitions back to [`Self::PendingReview`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CaptionSpanReviewState {
    /// Live source value matches the last reviewed/accepted typed value.
    #[default]
    Current,
    /// Live source value diverged from the last reviewed typed value; requires author review.
    PendingReview {
        /// Plain-English explanation of why review is needed.
        reason: String,
        /// Last reviewed typed value (e.g. `"6"` or `"6 complete days"`).
        previous_value: String,
        /// Current live typed value (e.g. `"5"` or `"5 complete days"`).
        current_value: String,
    },
    /// Author dismissed the reminder at `at_value` without certifying the text as current.
    Dismissed {
        /// Live value present when the reminder was dismissed.
        at_value: String,
        /// Reason or note supplied at dismissal time.
        reason: String,
    },
    /// Bound source sheet, comparison, or group is missing/deleted (never relabels another target).
    SourceMissing {
        /// Human-readable reason explaining the missing link.
        reason: String,
    },
}

/// Ownership and provenance classification for one span inside [`FigureCaptionSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptionSpanKind {
    /// Automatically generated live clause bound to `binding`. Updates and localizes with its source.
    LinkedClause {
        /// Stable factual clause key (e.g. `"group_count:0"`, `"unit_unknown:Y"`).
        clause_key: String,
        /// Source dependency binding.
        binding: CaptionBindingTarget,
        /// Most recently resolved display text for this clause (fallback only when source is unchanged).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_value: Option<String>,
        /// When `true`, removing this qualification cannot suppress it from live output/preflight.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        required_qualification: bool,
    },
    /// Author-written prose preserved verbatim (never searched for numbers or translated).
    AuthorProse {
        /// Verbatim author-written text.
        text: String,
    },
    /// Author-overridden literal wording replacing a factual clause while retaining its former binding
    /// and last reviewed typed value/unit.
    OverriddenFact {
        /// Stable factual clause key that was replaced.
        clause_key: String,
        /// Former source dependency binding (retained for invalidation and review alerts).
        binding: CaptionBindingTarget,
        /// Author's literal wording (never silently rewritten).
        literal_text: String,
        /// Last reviewed typed value (e.g. `"6"`).
        last_reviewed_value: String,
        /// Optional unit or noun paired with `last_reviewed_value` (e.g. `"complete days"`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        /// Most recently observed live typed value, if resolved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_value: Option<String>,
        /// Explicit review status (`Current`, `PendingReview`, `Dismissed`, `SourceMissing`).
        #[serde(default)]
        review_state: CaptionSpanReviewState,
        /// When `true`, the underlying required qualification must still be restored on the figure.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        required_qualification: bool,
    },
    /// Optional placeholder (such as an unrecorded unit notice) intentionally removed by the author.
    /// Kept here so the inspector can still disclose the underlying unknown.
    RemovedOptionalPlaceholder {
        /// Removed optional clause key (e.g. `"unit_unknown:Y"`).
        clause_key: String,
        /// Binding to the omitted optional source.
        binding: CaptionBindingTarget,
        /// Underlying unknown/value retained for inspector display.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_known_value: Option<String>,
    },
}

/// One typed span inside a live editable figure caption (`R38.9`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionSpan {
    /// Stable span identifier unique within its owning [`FigureCaptionSpec`].
    pub id: String,
    /// Ownership, binding, literal text, and review state of this span.
    pub kind: CaptionSpanKind,
}

impl CaptionSpan {
    /// Format a `value [unit]` display string for diffing in inspectors and preflight.
    #[must_use]
    pub fn format_typed_value(value: &str, unit: Option<&str>) -> String {
        match unit.map(str::trim).filter(|u| !u.is_empty()) {
            Some(u) => format!("{value} {u}"),
            None => value.to_owned(),
        }
    }

    /// Borrow the binding target carried by this span, if any (`AuthorProse` has none).
    #[must_use]
    pub const fn binding(&self) -> Option<&CaptionBindingTarget> {
        match &self.kind {
            CaptionSpanKind::LinkedClause { binding, .. }
            | CaptionSpanKind::OverriddenFact { binding, .. }
            | CaptionSpanKind::RemovedOptionalPlaceholder { binding, .. } => Some(binding),
            CaptionSpanKind::AuthorProse { .. } => None,
        }
    }

    /// Mutably borrow the binding target carried by this span, if any.
    pub const fn binding_mut(&mut self) -> Option<&mut CaptionBindingTarget> {
        match &mut self.kind {
            CaptionSpanKind::LinkedClause { binding, .. }
            | CaptionSpanKind::OverriddenFact { binding, .. }
            | CaptionSpanKind::RemovedOptionalPlaceholder { binding, .. } => Some(binding),
            CaptionSpanKind::AuthorProse { .. } => None,
        }
    }

    /// Return the clause key carried by this span, if any.
    #[must_use]
    pub fn clause_key(&self) -> Option<&str> {
        match &self.kind {
            CaptionSpanKind::LinkedClause { clause_key, .. }
            | CaptionSpanKind::OverriddenFact { clause_key, .. }
            | CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, .. } => Some(clause_key.as_str()),
            CaptionSpanKind::AuthorProse { .. } => None,
        }
    }

    /// Validate span identifier and binding invariants.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_title(&self.id)?;
        if let Some(binding) = self.binding() {
            binding.validate()?;
        }
        Ok(())
    }
}

/// Persisted live caption specification stored optionally on [`crate::GraphSpec`] (`R38.9`).
///
/// When `None` on `GraphSpec` or when `auto_generated` is `true` with empty `spans`, live factual
/// clauses regenerate automatically without creating unnecessary archive churn.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FigureCaptionSpec {
    /// Ordered caption spans mixing generated linked clauses, verbatim author prose, overridden
    /// facts, and removed optional placeholders.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<CaptionSpan>,
    /// When `true`, caption regenerates fully from live figure facts.
    #[serde(default)]
    pub auto_generated: bool,
}

impl FigureCaptionSpec {
    /// Construct an empty automatic caption specification.
    #[must_use]
    pub const fn automatic() -> Self {
        Self { spans: Vec::new(), auto_generated: true }
    }

    /// Remap all [`SheetId`] references across all span bindings.
    pub fn remap_sheet_ids(&mut self, remap: &BTreeMap<SheetId, SheetId>) {
        if remap.is_empty() {
            return;
        }
        // Clause keys (and the span ids seeded from them) end in the sheet they describe.
        let remap_key = |key: &mut String| {
            if let Some((prefix, rest)) = key.split_once(':')
                && !matches!(prefix, "display_accounting" | "group_count" | "axis_scale" | "unit_unknown" | "prose")
            {
                let whole = remap.get(&SheetId::new(rest)).map(|next| (next, ""));
                let numbered = || {
                    let (sheet_id, copy) = rest.split_at(rest.rfind(" (")?);
                    remap.get(&SheetId::new(sheet_id)).map(|next| (next, copy))
                };
                if let Some((next, copy)) = whole.or_else(numbered) {
                    *key = format!("{prefix}:{next}{copy}");
                }
            }
        };
        for span in &mut self.spans {
            match &mut span.kind {
                CaptionSpanKind::LinkedClause { clause_key, binding, .. }
                | CaptionSpanKind::OverriddenFact { clause_key, binding, .. }
                | CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, binding, .. } => {
                    if span.id == *clause_key {
                        remap_key(&mut span.id);
                    }
                    remap_key(clause_key);
                    binding.remap_sheet_ids(remap);
                }
                CaptionSpanKind::AuthorProse { .. } => {}
            }
        }
    }

    /// Invoke `visit` for every [`SheetId`] referenced by a caption span binding.
    pub fn visit_referenced_sheet_ids(&self, mut visit: impl FnMut(&SheetId)) {
        for span in &self.spans {
            let binding = match &span.kind {
                CaptionSpanKind::LinkedClause { binding, .. } | CaptionSpanKind::OverriddenFact { binding, .. } => Some(binding),
                CaptionSpanKind::AuthorProse { .. } | CaptionSpanKind::RemovedOptionalPlaceholder { .. } => None,
            };
            if let Some(binding) = binding {
                match binding {
                    CaptionBindingTarget::Graph { sheet_id } => visit(sheet_id),
                    CaptionBindingTarget::Result { result_sheet_id } | CaptionBindingTarget::Comparison { result_sheet_id, .. } => {
                        visit(result_sheet_id);
                    }
                    CaptionBindingTarget::Group { source_sheet_id, .. } => visit(source_sheet_id),
                    CaptionBindingTarget::CountingUnit { result_sheet_id, source_sheet_id, .. } => {
                        if let Some(rid) = result_sheet_id {
                            visit(rid);
                        }
                        visit(source_sheet_id);
                    }
                    CaptionBindingTarget::Broken { former_sheet_id: Some(fid), .. } => visit(fid),
                    CaptionBindingTarget::Broken { former_sheet_id: None, .. }
                    | CaptionBindingTarget::AxisUnit { .. }
                    | CaptionBindingTarget::Panel { .. } => {}
                }
            }
        }
    }

    /// Poison any span binding referencing a deleted sheet to [`CaptionBindingTarget::Broken`]
    /// and mark overridden facts as [`CaptionSpanReviewState::SourceMissing`].
    /// Returns the number of newly poisoned spans.
    pub fn poison_missing_sheets(&mut self, existing_sheets: &BTreeSet<SheetId>) -> usize {
        let mut count = 0_usize;
        for span in &mut self.spans {
            let poisoned = span.binding_mut().is_some_and(|b| b.poison_missing_sheet(existing_sheets));
            if poisoned {
                count += 1;
                if let CaptionSpanKind::OverriddenFact { review_state, .. } = &mut span.kind {
                    *review_state = CaptionSpanReviewState::SourceMissing { reason: String::from("bound source sheet deleted") };
                }
            }
        }
        count
    }

    /// Poison a span whose [`CaptionBindingTarget::Group`] target no longer exists.
    pub fn poison_missing_group(&mut self, span_id: &str, reason: impl Into<String>) -> bool {
        let Some(span) = self.spans.iter_mut().find(|s| s.id == span_id) else {
            return false;
        };
        let reason = reason.into();
        let poisoned = span.binding_mut().is_some_and(|b| b.poison_missing_group(reason.clone()));
        if poisoned && let CaptionSpanKind::OverriddenFact { review_state, .. } = &mut span.kind {
            *review_state = CaptionSpanReviewState::SourceMissing { reason };
        }
        poisoned
    }

    /// Reconcile a span against its latest typed live value and optional unit.
    ///
    /// Never rewrites author prose or literal wording. For [`CaptionSpanKind::OverriddenFact`],
    /// compares `new_value` against `last_reviewed_value` (and `Dismissed::at_value`) so dismissed
    /// reminders re-flag on subsequent material changes.
    /// Returns `true` if the span state changed.
    pub fn reconcile_live_value(&mut self, span_id: &str, new_value: &str, unit: Option<&str>) -> bool {
        let Some(span) = self.spans.iter_mut().find(|s| s.id == span_id) else {
            return false;
        };
        // Never clear or overwrite a poisoned `Broken` link via a matching key/index.
        if matches!(span.binding(), Some(CaptionBindingTarget::Broken { .. })) {
            return false;
        }
        match &mut span.kind {
            CaptionSpanKind::LinkedClause { last_value, .. } => {
                let next = Some(new_value.to_owned());
                if *last_value != next {
                    *last_value = next;
                    true
                } else {
                    false
                }
            }
            CaptionSpanKind::OverriddenFact { last_reviewed_value, unit: stored_unit, current_value, review_state, .. } => {
                let eff_unit = stored_unit.as_deref().or(unit);
                let prev_disp = CaptionSpan::format_typed_value(last_reviewed_value, stored_unit.as_deref());
                let curr_disp = CaptionSpan::format_typed_value(new_value, eff_unit);
                let mut changed = false;
                if current_value.as_deref() != Some(new_value) {
                    *current_value = Some(new_value.to_owned());
                    changed = true;
                }
                if new_value == last_reviewed_value.as_str() {
                    if !matches!(review_state, CaptionSpanReviewState::Current) {
                        *review_state = CaptionSpanReviewState::Current;
                        changed = true;
                    }
                } else {
                    let should_flag = match review_state {
                        CaptionSpanReviewState::Current | CaptionSpanReviewState::SourceMissing { .. } => true,
                        CaptionSpanReviewState::Dismissed { at_value, .. } => at_value.as_str() != new_value,
                        CaptionSpanReviewState::PendingReview { current_value: pv, previous_value: prev, .. } => {
                            pv.as_str() != curr_disp || prev.as_str() != prev_disp
                        }
                    };
                    if should_flag {
                        *review_state = CaptionSpanReviewState::PendingReview {
                            reason: format!("source changed: {prev_disp} \u{2192} {curr_disp}"),
                            previous_value: prev_disp,
                            current_value: curr_disp,
                        };
                        changed = true;
                    }
                }
                changed
            }
            CaptionSpanKind::RemovedOptionalPlaceholder { last_known_value, .. } => {
                let next = Some(new_value.to_owned());
                if *last_known_value != next {
                    *last_known_value = next;
                    true
                } else {
                    false
                }
            }
            CaptionSpanKind::AuthorProse { .. } => false,
        }
    }

    /// Mark an overridden span as reviewed, accepting its current live value as the new baseline.
    pub fn mark_span_reviewed(&mut self, span_id: &str) -> bool {
        let Some(span) = self.spans.iter_mut().find(|s| s.id == span_id) else {
            return false;
        };
        if let CaptionSpanKind::OverriddenFact { last_reviewed_value, current_value, review_state, .. } = &mut span.kind {
            if let Some(curr) = current_value.clone() {
                *last_reviewed_value = curr;
            }
            *review_state = CaptionSpanReviewState::Current;
            true
        } else {
            false
        }
    }

    /// Dismiss a review reminder without certifying stale text as current.
    /// A subsequent change away from the dismissed value will re-flag `PendingReview`.
    pub fn dismiss_span_review(&mut self, span_id: &str, reason: impl Into<String>) -> bool {
        let Some(span) = self.spans.iter_mut().find(|s| s.id == span_id) else {
            return false;
        };
        if let CaptionSpanKind::OverriddenFact { last_reviewed_value, current_value, review_state, .. } = &mut span.kind {
            let at_value = current_value.clone().unwrap_or_else(|| last_reviewed_value.clone());
            *review_state = CaptionSpanReviewState::Dismissed { at_value, reason: reason.into() };
            true
        } else {
            false
        }
    }

    /// Reset this caption back to fully automatic regeneration.
    pub fn reset_to_automatic(&mut self) {
        self.spans.clear();
        self.auto_generated = true;
    }

    /// Return all overridden factual spans for inspector and export-preflight disclosure.
    #[must_use]
    pub fn overridden_facts(&self) -> Vec<&CaptionSpan> {
        self.spans.iter().filter(|s| matches!(s.kind, CaptionSpanKind::OverriddenFact { .. })).collect()
    }

    /// Return all overridden spans awaiting author review.
    #[must_use]
    pub fn pending_review_spans(&self) -> Vec<&CaptionSpan> {
        self.spans
            .iter()
            .filter(|s| matches!(&s.kind, CaptionSpanKind::OverriddenFact { review_state: CaptionSpanReviewState::PendingReview { .. }, .. }))
            .collect()
    }

    /// Return all removed optional placeholders retained for inspector disclosure.
    #[must_use]
    pub fn removed_optional_placeholders(&self) -> Vec<&CaptionSpan> {
        self.spans.iter().filter(|s| matches!(s.kind, CaptionSpanKind::RemovedOptionalPlaceholder { .. })).collect()
    }

    /// Render the caption text using `resolve_clause` for live linked clauses while preserving
    /// verbatim author prose and overridden literal wording.
    ///
    /// - `AuthorProse` is never passed to `resolve_clause` (never translated on locale switches).
    /// - `LinkedClause` with a [`CaptionBindingTarget::Broken`] target emits an explicit missing-link
    ///   placeholder instead of relabeling another group.
    /// - `RemovedOptionalPlaceholder` is omitted from the rendered caption.
    #[must_use]
    pub fn render_with_resolver(&self, resolve_clause: &impl Fn(&str, &CaptionBindingTarget) -> Option<String>) -> String {
        let mut parts: Vec<String> = Vec::new();
        for span in &self.spans {
            match &span.kind {
                CaptionSpanKind::LinkedClause { clause_key, binding, last_value, .. } => {
                    if matches!(binding, CaptionBindingTarget::Broken { .. }) {
                        parts.push(String::from("[source removed]"));
                    } else if let Some(rendered) = resolve_clause(clause_key, binding).or_else(|| last_value.clone())
                        && !rendered.trim().is_empty()
                    {
                        parts.push(rendered);
                    }
                }
                CaptionSpanKind::AuthorProse { text } => {
                    if !text.trim().is_empty() {
                        parts.push(text.clone());
                    }
                }
                CaptionSpanKind::OverriddenFact { literal_text, .. } => {
                    if !literal_text.trim().is_empty() {
                        parts.push(literal_text.clone());
                    }
                }
                CaptionSpanKind::RemovedOptionalPlaceholder { .. } => {}
            }
        }
        parts.join(" ")
    }

    /// Remap positional group bindings on `sheet_id` across column insert/delete/reorder.
    /// Deleted columns poison to [`CaptionBindingTarget::Broken`] without relabeling other groups.
    pub fn map_group_columns(&mut self, sheet_id: &SheetId, mut map_col: impl FnMut(usize) -> Option<usize>) {
        for span in &mut self.spans {
            let (clause_key, binding) = match &mut span.kind {
                CaptionSpanKind::LinkedClause { clause_key, binding, .. }
                | CaptionSpanKind::OverriddenFact { clause_key, binding, .. }
                | CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, binding, .. } => (clause_key, binding),
                CaptionSpanKind::AuthorProse { .. } => continue,
            };
            if let CaptionBindingTarget::Group { source_sheet_id, group_index, expected_label } = binding
                && source_sheet_id == sheet_id
            {
                let old_idx = *group_index;
                match map_col(old_idx) {
                    Some(new_idx) => {
                        *group_index = new_idx;
                        let old_key = format!("group_count:{old_idx}");
                        let new_key = format!("group_count:{new_idx}");
                        if *clause_key == old_key {
                            *clause_key = new_key.clone();
                        }
                        if span.id == old_key {
                            span.id = new_key;
                        }
                    }
                    None => {
                        let lbl = expected_label.clone().unwrap_or_else(|| format!("column {old_idx}"));
                        *binding = CaptionBindingTarget::Broken {
                            reason: format!("bound group `{lbl}` was removed"),
                            former_sheet_id: Some(sheet_id.clone()),
                            former_group_index: Some(old_idx),
                        };
                    }
                }
            }
        }
    }

    /// Update `expected_label` on intact [`CaptionBindingTarget::Group`] bindings after an explicit
    /// column rename so renaming a column does not falsely poison its live caption link.
    pub fn rename_group_label(&mut self, sheet_id: &SheetId, col: usize, new_label: &str) {
        let trimmed = new_label.trim();
        for span in &mut self.spans {
            let binding = match &mut span.kind {
                CaptionSpanKind::LinkedClause { binding, .. }
                | CaptionSpanKind::OverriddenFact { binding, .. }
                | CaptionSpanKind::RemovedOptionalPlaceholder { binding, .. } => binding,
                CaptionSpanKind::AuthorProse { .. } => continue,
            };
            if let CaptionBindingTarget::Group { source_sheet_id, group_index, expected_label } = binding
                && source_sheet_id == sheet_id
                && *group_index == col
            {
                *expected_label = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            }
        }
    }

    /// Validate span count, unique IDs, and embedded bindings.
    pub fn validate(&self) -> Result<(), DocError> {
        if self.spans.len() > MAX_CAPTION_SPANS {
            return Err(DocError::InvalidGraphSpec { field: "graph.caption.spans", reason: "caption exceeds maximum span count" });
        }
        let mut seen = BTreeSet::new();
        for span in &self.spans {
            span.validate()?;
            if !seen.insert(span.id.as_str()) {
                return Err(DocError::InvalidGraphSpec { field: "graph.caption.spans", reason: "duplicate caption span id" });
            }
        }
        Ok(())
    }
}

fn caption_binding_target_schema() -> SchemaNode {
    one_of_schema(vec![
        object_schema(vec![("kind", enum_schema(&["graph"])), ("sheet_id", ref_schema("SheetId"))], &["kind", "sheet_id"], false),
        object_schema(vec![("kind", enum_schema(&["result"])), ("result_sheet_id", ref_schema("SheetId"))], &["kind", "result_sheet_id"], false),
        object_schema(
            vec![
                ("kind", enum_schema(&["comparison"])),
                ("result_sheet_id", ref_schema("SheetId")),
                ("group_a", integer_schema().with_minimum_i64(0)),
                ("group_b", integer_schema().with_minimum_i64(0)),
            ],
            &["kind", "result_sheet_id", "group_a", "group_b"],
            false,
        ),
        object_schema(
            vec![
                ("kind", enum_schema(&["group"])),
                ("source_sheet_id", ref_schema("SheetId")),
                ("group_index", integer_schema().with_minimum_i64(0)),
                ("expected_label", nullable_schema(string_schema())),
            ],
            &["kind", "source_sheet_id", "group_index"],
            false,
        ),
        object_schema(vec![("kind", enum_schema(&["axis_unit"])), ("axis", enum_schema(&["x", "y", "y2"]))], &["kind", "axis"], false),
        object_schema(vec![("kind", enum_schema(&["panel"])), ("panel_id", string_schema())], &["kind", "panel_id"], false),
        object_schema(
            vec![
                ("kind", enum_schema(&["counting_unit"])),
                ("result_sheet_id", nullable_schema(ref_schema("SheetId"))),
                ("source_sheet_id", ref_schema("SheetId")),
                ("unit", string_schema()),
            ],
            &["kind", "source_sheet_id", "unit"],
            false,
        ),
        object_schema(
            vec![
                ("kind", enum_schema(&["broken"])),
                ("reason", string_schema()),
                ("former_sheet_id", nullable_schema(ref_schema("SheetId"))),
                ("former_group_index", nullable_schema(integer_schema().with_minimum_i64(0))),
            ],
            &["kind", "reason"],
            false,
        ),
    ])
    .with_title("CaptionBindingTarget")
}

fn caption_span_review_state_schema() -> SchemaNode {
    one_of_schema(vec![
        object_schema(vec![("state", enum_schema(&["current"]))], &["state"], false),
        object_schema(
            vec![
                ("state", enum_schema(&["pending_review"])),
                ("reason", string_schema()),
                ("previous_value", string_schema()),
                ("current_value", string_schema()),
            ],
            &["state", "reason", "previous_value", "current_value"],
            false,
        ),
        object_schema(
            vec![("state", enum_schema(&["dismissed"])), ("at_value", string_schema()), ("reason", string_schema())],
            &["state", "at_value", "reason"],
            false,
        ),
        object_schema(vec![("state", enum_schema(&["source_missing"])), ("reason", string_schema())], &["state", "reason"], false),
    ])
    .with_title("CaptionSpanReviewState")
}

fn caption_span_kind_schema() -> SchemaNode {
    one_of_schema(vec![
        object_schema(
            vec![
                ("kind", enum_schema(&["linked_clause"])),
                ("clause_key", string_schema()),
                ("binding", caption_binding_target_schema()),
                ("last_value", nullable_schema(string_schema())),
                ("required_qualification", bool_schema()),
            ],
            &["kind", "clause_key", "binding"],
            false,
        ),
        object_schema(vec![("kind", enum_schema(&["author_prose"])), ("text", string_schema())], &["kind", "text"], false),
        object_schema(
            vec![
                ("kind", enum_schema(&["overridden_fact"])),
                ("clause_key", string_schema()),
                ("binding", caption_binding_target_schema()),
                ("literal_text", string_schema()),
                ("last_reviewed_value", string_schema()),
                ("unit", nullable_schema(string_schema())),
                ("current_value", nullable_schema(string_schema())),
                ("review_state", caption_span_review_state_schema()),
                ("required_qualification", bool_schema()),
            ],
            &["kind", "clause_key", "binding", "literal_text", "last_reviewed_value"],
            false,
        ),
        object_schema(
            vec![
                ("kind", enum_schema(&["removed_optional_placeholder"])),
                ("clause_key", string_schema()),
                ("binding", caption_binding_target_schema()),
                ("last_known_value", nullable_schema(string_schema())),
            ],
            &["kind", "clause_key", "binding"],
            false,
        ),
    ])
    .with_title("CaptionSpanKind")
}

/// Draft 2020-12 JSON Schema for [`FigureCaptionSpec`].
pub(crate) fn figure_caption_spec_schema() -> SchemaNode {
    let span_schema =
        object_schema(vec![("id", string_schema()), ("kind", caption_span_kind_schema())], &["id", "kind"], false).with_title("CaptionSpan");
    object_schema(vec![("spans", array_schema(span_schema)), ("auto_generated", bool_schema())], &[], false).with_title("FigureCaptionSpec")
}
