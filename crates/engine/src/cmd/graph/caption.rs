//! Live editable figure caption commands, source-binding sync, and export-preflight review checks (`R38.9`).

use std::collections::{BTreeMap, BTreeSet};

use curvebook_chart::{CaptionClause, FigureCaptionFacts, PreflightIssue, compile_graph};
use curvebook_doc::{
    CaptionAxisSlot, CaptionBindingTarget, CaptionSpan, CaptionSpanKind, CaptionSpanReviewState, DocError, FigureCaptionSpec, GraphSheet,
    ProjectDocument, SheetId,
};
use serde_json::{Value, json};

use super::helpers::mutate_graph_sheet;
use super::params::GraphEditCaptionParams;
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, bad_input_ptr, parse_sheet_id, require_graph_sheet};
use crate::{CommandOutcome, EngineError};

/// Resolved live factual entry extracted from one [`CaptionClause`] for source-bound caption sync.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedCaptionEntry {
    pub(crate) clause_key: String,
    pub(crate) binding: CaptionBindingTarget,
    pub(crate) group_label: Option<String>,
    pub(crate) typed_value: String,
    pub(crate) unit: Option<String>,
    pub(crate) rendered_english: String,
    pub(crate) required_qualification: bool,
}

fn axis_slot_from_str(axis: &str) -> CaptionAxisSlot {
    match axis {
        "X" | "x" => CaptionAxisSlot::X,
        "Y2" | "y2" => CaptionAxisSlot::Y2,
        _ => CaptionAxisSlot::Y,
    }
}

/// Extract typed, source-bound live entries from `graph` and `doc` using the same [`FigureCaptionFacts`]
/// compiled from the current [`curvebook_chart::ChartScene`].
///
/// Group counts are emitted **per group index** (`group_count:{idx}`) bound to
/// [`CaptionBindingTarget::Group`], so editing or losing one group never relabels another group.
pub(crate) fn extract_live_caption_entries(doc: &ProjectDocument, graph: &GraphSheet) -> Vec<ResolvedCaptionEntry> {
    let Ok(scene) = compile_graph(graph, doc) else {
        return Vec::new();
    };
    let facts = FigureCaptionFacts::resolve(graph, &scene, doc);
    let primary_id = graph.spec.primary_source_sheet_id.clone();
    let mut entries = Vec::new();

    for clause in &facts.clauses {
        match clause {
            CaptionClause::FigureTitle { title } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: String::from("figure_title"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: title.clone(),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: false,
                });
            }
            CaptionClause::AxisScaleNotice { axis, scale, unit } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("axis_scale:{axis}"),
                    binding: CaptionBindingTarget::AxisUnit { axis: axis_slot_from_str(axis) },
                    group_label: None,
                    typed_value: format!("{scale:?}"),
                    unit: unit.clone(),
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: !matches!(scale, curvebook_doc::AxisScale::Linear),
                });
            }
            CaptionClause::UnitUnknown { axis } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("unit_unknown:{axis}"),
                    binding: CaptionBindingTarget::AxisUnit { axis: axis_slot_from_str(axis) },
                    group_label: None,
                    typed_value: String::from("unknown"),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: false,
                });
            }
            CaptionClause::GroupCounts { groups, .. } => {
                for (idx, g) in groups.iter().enumerate() {
                    let count_str = g.count.to_string();
                    let label = format!("{} (n = {})", g.label, g.count);
                    entries.push(ResolvedCaptionEntry {
                        clause_key: format!("group_count:{idx}"),
                        binding: CaptionBindingTarget::Group {
                            source_sheet_id: primary_id.clone(),
                            group_index: idx,
                            expected_label: Some(g.label.clone()),
                        },
                        group_label: Some(g.label.clone()),
                        typed_value: count_str,
                        unit: Some(if g.summary_only { String::from("entries") } else { String::from("observations") }),
                        rendered_english: label,
                        required_qualification: false,
                    });
                }
            }
            CaptionClause::SelectionRule { label } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("selection_rule:{primary_id}"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: label.clone(),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: false,
                });
            }
            CaptionClause::ExecutedAdjustment { method, threshold, .. } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("adjustment:{primary_id}"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: format!("{method} ({threshold})"),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: true,
                });
            }
            CaptionClause::Normalization(prov) => {
                if !matches!(prov, curvebook_chart::NormalizationProvenance::None) {
                    entries.push(ResolvedCaptionEntry {
                        clause_key: format!("normalization:{primary_id}"),
                        binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                        group_label: None,
                        typed_value: format!("{prov:?}"),
                        unit: None,
                        rendered_english: curvebook_chart::render_clause_english(clause),
                        required_qualification: true,
                    });
                }
            }
            CaptionClause::FitMembership { result_sheet_id, analyzed, counting_unit, .. } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("fit_membership:{result_sheet_id}"),
                    binding: CaptionBindingTarget::CountingUnit {
                        result_sheet_id: Some(result_sheet_id.clone()),
                        source_sheet_id: primary_id.clone(),
                        unit: *counting_unit,
                    },
                    group_label: None,
                    typed_value: analyzed.map_or_else(|| String::from("unavailable"), |n| n.to_string()),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: false,
                });
            }
            CaptionClause::StaleResultNotice { result_sheet_id, state } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("stale_notice:{result_sheet_id}"),
                    binding: CaptionBindingTarget::Result { result_sheet_id: result_sheet_id.clone() },
                    group_label: None,
                    typed_value: format!("{state:?}"),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: true,
                });
            }
            CaptionClause::DisplayAccounting { series_label, layer, visible, .. } => {
                let layer_key = match layer {
                    curvebook_chart::DisplayLayerKind::ActivePoints => "active",
                    curvebook_chart::DisplayLayerKind::ExcludedPoints => "excluded",
                };
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("display_accounting:{series_label}:{layer_key}"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: visible.to_string(),
                    unit: Some(String::from("visible")),
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: false,
                });
            }
            CaptionClause::DispersionRule { label } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("dispersion_rule:{primary_id}"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: label.clone(),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: true,
                });
            }
            CaptionClause::OmissionReconciliation { total_recorded, analyzed, visible_active, .. } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("reconciliation:{primary_id}"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: format!("{total_recorded}/{analyzed}/{visible_active}"),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: false,
                });
            }
            CaptionClause::NestedSummary { label } => {
                entries.push(ResolvedCaptionEntry {
                    clause_key: format!("nested_summary:{primary_id}"),
                    binding: CaptionBindingTarget::Graph { sheet_id: graph.id.clone() },
                    group_label: None,
                    typed_value: label.clone(),
                    unit: None,
                    rendered_english: curvebook_chart::render_clause_english(clause),
                    required_qualification: true,
                });
            }
        }
    }
    entries
}

/// Build an automatic [`FigureCaptionSpec`] seeded with live source-bound spans.
pub(crate) fn build_automatic_caption_spec(doc: &ProjectDocument, graph: &GraphSheet) -> FigureCaptionSpec {
    let entries = extract_live_caption_entries(doc, graph);
    let spans = entries
        .into_iter()
        .map(|entry| CaptionSpan {
            id: entry.clause_key.clone(),
            kind: CaptionSpanKind::LinkedClause {
                clause_key: entry.clause_key,
                binding: entry.binding,
                last_value: Some(entry.rendered_english),
                required_qualification: entry.required_qualification,
            },
        })
        .collect();
    FigureCaptionSpec { spans, auto_generated: true }
}

/// Collect the set of all live sheet IDs in `doc` (data, result, graph, layout, info).
pub(crate) fn collect_existing_sheet_ids(doc: &ProjectDocument) -> BTreeSet<SheetId> {
    let mut ids = BTreeSet::new();
    for s in &doc.data_sheets {
        ids.insert(s.id.clone());
    }
    for s in &doc.result_sheets {
        ids.insert(s.id.clone());
    }
    for s in &doc.graph_sheets {
        ids.insert(s.id.clone());
    }
    for s in &doc.layout_sheets {
        ids.insert(s.id.clone());
    }
    for s in &doc.info_sheets {
        ids.insert(s.id.clone());
    }
    ids
}

/// Poison caption references across all graph sheets referencing deleted sheets.
pub(crate) fn poison_deleted_sheet_caption_bindings(doc: &mut ProjectDocument) {
    let existing = collect_existing_sheet_ids(doc);
    for gs in &mut doc.graph_sheets {
        if let Some(caption) = &mut gs.spec.caption {
            caption.poison_missing_sheets(&existing);
        }
    }
}

/// Reconcile an existing [`FigureCaptionSpec`] against current live facts from `doc` and `graph`.
///
/// Never rewrites `AuthorProse` or `OverriddenFact::literal_text`, never searches prose for
/// numbers, and poisons missing group/sheet links instead of relabeling another group.
pub(crate) fn reconcile_caption_spec(spec: &mut FigureCaptionSpec, doc: &ProjectDocument, graph: &GraphSheet) {
    let existing_sheets = collect_existing_sheet_ids(doc);
    spec.poison_missing_sheets(&existing_sheets);

    let live_entries = extract_live_caption_entries(doc, graph);
    let by_key: BTreeMap<&str, &ResolvedCaptionEntry> = live_entries.iter().map(|e| (e.clause_key.as_str(), e)).collect();

    struct SpanSyncRow {
        span_id: String,
        clause_key: Option<String>,
        expected_group_label: Option<Option<String>>,
        is_broken: bool,
        is_linked: bool,
    }
    let span_rows: Vec<SpanSyncRow> = spec
        .spans
        .iter()
        .map(|s| SpanSyncRow {
            span_id: s.id.clone(),
            clause_key: s.clause_key().map(str::to_owned),
            expected_group_label: match s.binding() {
                Some(CaptionBindingTarget::Group { expected_label, .. }) => Some(expected_label.clone()),
                _ => None,
            },
            is_broken: matches!(s.binding(), Some(CaptionBindingTarget::Broken { .. })),
            is_linked: matches!(s.kind, CaptionSpanKind::LinkedClause { .. }),
        })
        .collect();

    for row in span_rows {
        let SpanSyncRow { span_id, clause_key: key_opt, expected_group_label, is_broken, is_linked } = row;
        // Never clear or overwrite a poisoned `Broken` link even if a key/index matches later.
        if is_broken {
            continue;
        }
        let Some(key) = key_opt else {
            continue;
        };
        if let Some(entry) = by_key.get(key.as_str()) {
            // If a positional Group binding carries an expected label that no longer matches the
            // live group at this index (e.g. group 0 was deleted and group 1 shifted left), poison
            // the binding instead of silently relabeling another group.
            if let Some(Some(expected)) = expected_group_label.as_ref()
                && entry.group_label.as_deref() != Some(expected.as_str())
            {
                spec.poison_missing_group(
                    &span_id,
                    format!(
                        "bound group `{expected}` shifted or was removed (index now holds `{}`)",
                        entry.group_label.as_deref().unwrap_or("unknown")
                    ),
                );
                continue;
            }
            let val = if is_linked { entry.rendered_english.as_str() } else { entry.typed_value.as_str() };
            let unit = if is_linked { None } else { entry.unit.as_deref() };
            spec.reconcile_live_value(&span_id, val, unit);
        } else if expected_group_label.is_some() {
            spec.poison_missing_group(&span_id, format!("group binding `{key}` is no longer present in the source table"));
        } else if let Some(span) = spec.spans.iter_mut().find(|s| s.id == span_id) {
            // Lost non-group live fact: withhold stale linked text and mark overridden facts as
            // missing their source instead of keeping dead wording active.
            match &mut span.kind {
                CaptionSpanKind::LinkedClause { last_value, .. } => {
                    *last_value = None;
                }
                CaptionSpanKind::OverriddenFact { current_value, review_state, .. } => {
                    *current_value = None;
                    if !matches!(review_state, CaptionSpanReviewState::SourceMissing { .. }) {
                        *review_state =
                            CaptionSpanReviewState::SourceMissing { reason: format!("underlying figure fact `{key}` is no longer present") };
                    }
                }
                CaptionSpanKind::AuthorProse { .. } | CaptionSpanKind::RemovedOptionalPlaceholder { .. } => {}
            }
        }
    }

    // Ensure every live required qualification stays represented in the reconciled caption spec.
    let existing_keys: BTreeSet<String> = spec.spans.iter().filter_map(|s| s.clause_key().map(str::to_owned)).collect();
    for entry in &live_entries {
        if entry.required_qualification && !existing_keys.contains(entry.clause_key.as_str()) {
            let mut span_id = entry.clause_key.clone();
            let mut suffix = 1_usize;
            while spec.spans.iter().any(|s| s.id == span_id) {
                span_id = format!("{}:required:{suffix}", entry.clause_key);
                suffix += 1;
            }
            spec.spans.push(CaptionSpan {
                id: span_id,
                kind: CaptionSpanKind::LinkedClause {
                    clause_key: entry.clause_key.clone(),
                    binding: entry.binding.clone(),
                    last_value: Some(entry.rendered_english.clone()),
                    required_qualification: true,
                },
            });
        }
    }
}

/// Compute structured caption-review preflight issues for `graph` without mutating `doc`.
pub(crate) fn caption_preflight_issues(doc: &ProjectDocument, graph: &GraphSheet) -> (Vec<PreflightIssue>, Value) {
    let Some(stored) = &graph.spec.caption else {
        return (
            Vec::new(),
            json!({
                "mode": "automatic",
                "overridden_count": 0,
                "pending_review_count": 0,
                "missing_source_count": 0,
                "withheld_lost_fact_count": 0,
                "missing_required_count": 0
            }),
        );
    };
    let mut reconciled = stored.clone();
    reconcile_caption_spec(&mut reconciled, doc, graph);

    let stored_keys: BTreeSet<&str> = stored.spans.iter().filter_map(CaptionSpan::clause_key).collect();
    let mut issues = Vec::new();
    let mut overridden_json = Vec::new();
    let mut pending_count = 0_usize;
    let mut missing_count = 0_usize;
    let mut withheld_lost_fact_count = 0_usize;
    let mut missing_required_count = 0_usize;

    for span in &reconciled.spans {
        match &span.kind {
            CaptionSpanKind::OverriddenFact {
                clause_key,
                literal_text,
                last_reviewed_value,
                unit,
                current_value,
                review_state,
                required_qualification,
                ..
            } => {
                let prev_disp = CaptionSpan::format_typed_value(last_reviewed_value, unit.as_deref());
                let curr_disp = current_value.as_deref().map(|v| CaptionSpan::format_typed_value(v, unit.as_deref()));
                overridden_json.push(json!({
                    "span_id": span.id,
                    "clause_key": clause_key,
                    "literal_text": literal_text,
                    "last_reviewed_value": prev_disp,
                    "current_value": curr_disp,
                    "required_qualification": required_qualification,
                    "review_state": review_state,
                }));
                match review_state {
                    CaptionSpanReviewState::PendingReview { previous_value, current_value, .. } => {
                        pending_count += 1;
                        issues.push(PreflightIssue {
                            code: String::from("caption_review_pending"),
                            severity: String::from("warn"),
                            message: format!(
                                "overridden caption fact `{}` (\"{literal_text}\") needs review: {previous_value} \u{2192} {current_value}",
                                span.id
                            ),
                        });
                    }
                    CaptionSpanReviewState::Dismissed { at_value, reason } => {
                        let stale_now = current_value.as_deref().is_some_and(|cv| cv != last_reviewed_value.as_str());
                        if stale_now {
                            issues.push(PreflightIssue {
                                code: String::from("caption_dismissed_stale"),
                                severity: String::from("warn"),
                                message: format!(
                                    "overridden caption fact `{span_id}` (\"{literal_text}\") was dismissed at `{at_value}` ({reason}) and remains uncertified (last reviewed: {prev_disp})",
                                    span_id = span.id
                                ),
                            });
                        } else {
                            issues.push(PreflightIssue {
                                code: String::from("caption_overridden_fact"),
                                severity: String::from("info"),
                                message: format!("caption fact `{}` uses author wording \"{literal_text}\" (reviewed: {prev_disp})", span.id),
                            });
                        }
                    }
                    CaptionSpanReviewState::SourceMissing { reason } => {
                        missing_count += 1;
                        issues.push(PreflightIssue {
                            code: String::from("caption_source_missing"),
                            severity: String::from("warn"),
                            message: format!(
                                "caption fact `{span_id}` (\"{literal_text}\") lost its bound source ({reason}); never rebound to another group",
                                span_id = span.id
                            ),
                        });
                    }
                    CaptionSpanReviewState::Current => {
                        issues.push(PreflightIssue {
                            code: String::from("caption_overridden_fact"),
                            severity: String::from("info"),
                            message: format!("caption fact `{}` uses author wording \"{literal_text}\" (reviewed: {prev_disp})", span.id),
                        });
                    }
                }
                if *required_qualification {
                    issues.push(PreflightIssue {
                        code: String::from("caption_required_qualification_overridden"),
                        severity: String::from("warn"),
                        message: format!("required qualification `{}` was overridden; live qualification stays required on the figure", span.id),
                    });
                }
            }
            CaptionSpanKind::LinkedClause { binding: CaptionBindingTarget::Broken { reason, .. }, .. } => {
                missing_count += 1;
                issues.push(PreflightIssue {
                    code: String::from("caption_source_missing"),
                    severity: String::from("warn"),
                    message: format!("linked caption clause `{}` lost its source ({reason}); never rebound to another group", span.id),
                });
            }
            CaptionSpanKind::LinkedClause { clause_key, last_value: None, .. } => {
                withheld_lost_fact_count += 1;
                issues.push(PreflightIssue {
                    code: String::from("caption_lost_fact_withheld"),
                    severity: String::from("warn"),
                    message: format!("linked caption clause `{clause_key}` no longer matches a live figure fact and was withheld"),
                });
            }
            CaptionSpanKind::LinkedClause { clause_key, required_qualification: true, .. } if !stored_keys.contains(clause_key.as_str()) => {
                missing_required_count += 1;
                issues.push(PreflightIssue {
                    code: String::from("caption_missing_required_qualification"),
                    severity: String::from("warn"),
                    message: format!("required qualification `{clause_key}` was missing from the saved caption and was restored for review"),
                });
            }
            CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, last_known_value, .. } => {
                issues.push(PreflightIssue {
                    code: String::from("caption_optional_placeholder_removed"),
                    severity: String::from("info"),
                    message: format!(
                        "optional caption placeholder `{clause_key}` removed by author (underlying value: {})",
                        last_known_value.as_deref().unwrap_or("unknown")
                    ),
                });
            }
            CaptionSpanKind::LinkedClause { .. } | CaptionSpanKind::AuthorProse { .. } => {}
        }
    }

    let summary = json!({
        "mode": if reconciled.auto_generated { "automatic" } else { "custom" },
        "overridden_count": overridden_json.len(),
        "pending_review_count": pending_count,
        "missing_source_count": missing_count,
        "withheld_lost_fact_count": withheld_lost_fact_count,
        "missing_required_count": missing_required_count,
        "overridden_facts": overridden_json,
    });
    (issues, summary)
}

fn ensure_seeded_caption(doc: &ProjectDocument, graph: &GraphSheet) -> FigureCaptionSpec {
    match &graph.spec.caption {
        Some(existing) if !existing.spans.is_empty() => existing.clone(),
        _ => build_automatic_caption_spec(doc, graph),
    }
}

/// Undoable engine command `graph.editCaption` supporting live caption prose edits, fact overrides
/// retaining typed values & bindings, optional placeholder removal, required qualification
/// protection, review/dismiss actions, sync, and reset (`R38.9`).
fn validate_caption_action_params(params: &GraphEditCaptionParams) -> Result<(), EngineError> {
    let (allow_span_id, allow_text, allow_insert_index, allow_reviewed, allow_unit, allow_reason) = match params.action.as_str() {
        "init_auto" | "sync" | "reset" => (false, false, false, false, false, false),
        "set_prose" | "insert_prose" => (true, true, true, false, false, false),
        "override_fact" => (true, true, false, true, true, false),
        "remove_placeholder" | "restore_placeholder" | "mark_reviewed" => (true, false, false, false, false, false),
        "dismiss_review" => (true, false, false, false, false, true),
        other => return Err(bad_input_ptr("/action", format!("unsupported `graph.editCaption` action `{other}`"))),
    };
    if !allow_span_id && params.span_id.is_some() {
        return Err(bad_input_ptr("/span_id", format!("`span_id` does not apply to `graph.editCaption` action `{}`", params.action)));
    }
    if !allow_text && params.text.is_some() {
        return Err(bad_input_ptr("/text", format!("`text` does not apply to `graph.editCaption` action `{}`", params.action)));
    }
    if !allow_insert_index && params.insert_index.is_some() {
        return Err(bad_input_ptr("/insert_index", format!("`insert_index` does not apply to `graph.editCaption` action `{}`", params.action)));
    }
    if !allow_reviewed && params.reviewed_value.is_some() {
        return Err(bad_input_ptr("/reviewed_value", format!("`reviewed_value` does not apply to `graph.editCaption` action `{}`", params.action)));
    }
    if !allow_unit && params.unit.is_some() {
        return Err(bad_input_ptr("/unit", format!("`unit` does not apply to `graph.editCaption` action `{}`", params.action)));
    }
    if !allow_reason && params.reason.is_some() {
        return Err(bad_input_ptr("/reason", format!("`reason` does not apply to `graph.editCaption` action `{}`", params.action)));
    }
    Ok(())
}

pub(crate) fn exec_graph_edit_caption(ctx: &mut Ctx<'_>, params: GraphEditCaptionParams) -> Result<CommandOutcome, EngineError> {
    validate_caption_action_params(&params)?;
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    let snapshot = require_graph_sheet(ctx.session.document(), &graph_id)?.clone();
    let mut next_caption = ensure_seeded_caption(ctx.session.document(), &snapshot);
    let message;
    let mut restored_required = false;

    match params.action.as_str() {
        "init_auto" => {
            next_caption = build_automatic_caption_spec(ctx.session.document(), &snapshot);
            message = format!("initialized live caption for `{graph_id}` ({} spans)", next_caption.spans.len());
        }
        "sync" => {
            reconcile_caption_spec(&mut next_caption, ctx.session.document(), &snapshot);
            message = format!("synced live caption bindings for `{graph_id}`");
        }
        "reset" => {
            next_caption.reset_to_automatic();
            message = format!("reset live caption on `{graph_id}` to automatic");
        }
        "set_prose" | "insert_prose" => {
            let text = params.text.clone().ok_or_else(|| bad_input("`text` is required for `set_prose` / `insert_prose`"))?;
            let span_id = params.span_id.clone().unwrap_or_else(|| format!("prose:{}", next_caption.spans.len()));
            next_caption.auto_generated = false;
            if let Some(existing) = next_caption.spans.iter_mut().find(|s| s.id == span_id) {
                let is_required = matches!(
                    existing.kind,
                    CaptionSpanKind::LinkedClause { required_qualification: true, .. }
                        | CaptionSpanKind::OverriddenFact { required_qualification: true, .. }
                );
                if is_required {
                    return Err(bad_input(format!(
                        "required qualification `{span_id}` cannot be replaced with author prose; add a separate prose span instead"
                    )));
                }
                existing.kind = CaptionSpanKind::AuthorProse { text };
            } else {
                let insert_at = params.insert_index.map_or(next_caption.spans.len(), |i| i.min(next_caption.spans.len()));
                next_caption.spans.insert(insert_at, CaptionSpan { id: span_id.clone(), kind: CaptionSpanKind::AuthorProse { text } });
            }
            message = format!("updated author prose span `{span_id}` on `{graph_id}`");
        }
        "override_fact" => {
            let span_id = params.span_id.clone().ok_or_else(|| bad_input("`span_id` is required for `override_fact`"))?;
            let literal_text = params.text.clone().ok_or_else(|| bad_input("`text` is required for `override_fact`"))?;
            let live_entries = extract_live_caption_entries(ctx.session.document(), &snapshot);
            let live_by_key: BTreeMap<&str, &ResolvedCaptionEntry> = live_entries.iter().map(|e| (e.clause_key.as_str(), e)).collect();

            let Some(span) = next_caption.spans.iter_mut().find(|s| s.id == span_id) else {
                return Err(bad_input(format!("caption span `{span_id}` not found on `{graph_id}`")));
            };
            let (clause_key, binding, required_qualification, prev_val, unit) = match &span.kind {
                CaptionSpanKind::LinkedClause { clause_key, binding, required_qualification, last_value } => {
                    let live = live_by_key.get(clause_key.as_str());
                    let typed = params
                        .reviewed_value
                        .clone()
                        .or_else(|| live.map(|e| e.typed_value.clone()))
                        .or_else(|| last_value.clone())
                        .unwrap_or_default();
                    let unit = params.unit.clone().or_else(|| live.and_then(|e| e.unit.clone()));
                    (clause_key.clone(), binding.clone(), *required_qualification, typed, unit)
                }
                CaptionSpanKind::OverriddenFact { clause_key, binding, required_qualification, last_reviewed_value, unit, .. } => (
                    clause_key.clone(),
                    binding.clone(),
                    *required_qualification,
                    params.reviewed_value.clone().unwrap_or_else(|| last_reviewed_value.clone()),
                    params.unit.clone().or_else(|| unit.clone()),
                ),
                _ => {
                    return Err(bad_input(format!("caption span `{span_id}` is not a factual clause")));
                }
            };
            next_caption.auto_generated = false;
            span.kind = CaptionSpanKind::OverriddenFact {
                clause_key,
                binding,
                literal_text,
                last_reviewed_value: prev_val.clone(),
                unit,
                current_value: Some(prev_val),
                review_state: CaptionSpanReviewState::Current,
                required_qualification,
            };
            message = format!("overrode caption fact `{span_id}` on `{graph_id}`");
        }
        "remove_placeholder" => {
            let span_id = params.span_id.clone().ok_or_else(|| bad_input("`span_id` is required for `remove_placeholder`"))?;
            let Some(span) = next_caption.spans.iter_mut().find(|s| s.id == span_id) else {
                return Err(bad_input(format!("caption span `{span_id}` not found on `{graph_id}`")));
            };
            match &span.kind {
                CaptionSpanKind::LinkedClause { clause_key, binding, last_value, required_qualification } => {
                    if *required_qualification {
                        // Never silently remove a required qualification: keep it linked & flag restoration.
                        restored_required = true;
                        message = format!("required qualification `{span_id}` cannot be removed and was restored on `{graph_id}`");
                    } else {
                        next_caption.auto_generated = false;
                        span.kind = CaptionSpanKind::RemovedOptionalPlaceholder {
                            clause_key: clause_key.clone(),
                            binding: binding.clone(),
                            last_known_value: last_value.clone(),
                        };
                        message = format!("removed optional placeholder `{span_id}` on `{graph_id}` (unknown retained in inspector)");
                    }
                }
                CaptionSpanKind::RemovedOptionalPlaceholder { .. } => {
                    message = format!("optional placeholder `{span_id}` is already removed on `{graph_id}`");
                }
                _ => {
                    return Err(bad_input(format!("caption span `{span_id}` is not a removable placeholder")));
                }
            }
        }
        "restore_placeholder" => {
            let span_id = params.span_id.clone().ok_or_else(|| bad_input("`span_id` is required for `restore_placeholder`"))?;
            let live_entries = extract_live_caption_entries(ctx.session.document(), &snapshot);
            let live_by_key: BTreeMap<&str, &ResolvedCaptionEntry> = live_entries.iter().map(|e| (e.clause_key.as_str(), e)).collect();
            let Some(span) = next_caption.spans.iter_mut().find(|s| s.id == span_id) else {
                return Err(bad_input(format!("caption span `{span_id}` not found on `{graph_id}`")));
            };
            if let CaptionSpanKind::RemovedOptionalPlaceholder { clause_key, binding, last_known_value } = &span.kind {
                let live = live_by_key.get(clause_key.as_str());
                span.kind = CaptionSpanKind::LinkedClause {
                    clause_key: clause_key.clone(),
                    binding: binding.clone(),
                    last_value: live.map(|e| e.rendered_english.clone()).or_else(|| last_known_value.clone()),
                    required_qualification: live.is_some_and(|e| e.required_qualification),
                };
                message = format!("restored placeholder `{span_id}` on `{graph_id}`");
            } else {
                return Err(bad_input(format!("caption span `{span_id}` is not a removed placeholder")));
            }
        }
        "mark_reviewed" => {
            let span_id = params.span_id.clone().ok_or_else(|| bad_input("`span_id` is required for `mark_reviewed`"))?;
            reconcile_caption_spec(&mut next_caption, ctx.session.document(), &snapshot);
            if !next_caption.mark_span_reviewed(&span_id) {
                return Err(bad_input(format!("overridden caption span `{span_id}` not found on `{graph_id}`")));
            }
            message = format!("marked caption span `{span_id}` reviewed on `{graph_id}`");
        }
        "dismiss_review" => {
            let span_id = params.span_id.clone().ok_or_else(|| bad_input("`span_id` is required for `dismiss_review`"))?;
            reconcile_caption_spec(&mut next_caption, ctx.session.document(), &snapshot);
            let reason = params.reason.clone().unwrap_or_else(|| String::from("dismissed by author"));
            if !next_caption.dismiss_span_review(&span_id, reason) {
                return Err(bad_input(format!("overridden caption span `{span_id}` not found on `{graph_id}`")));
            }
            message = format!("dismissed review reminder for `{span_id}` on `{graph_id}` (not certified as current)");
        }
        other => {
            return Err(bad_input(format!("unsupported `graph.editCaption` action `{other}`")));
        }
    }

    next_caption.validate().map_err(|e: DocError| bad_input(e.to_string()))?;
    let is_reset = params.action == "reset";
    let desired_caption = if is_reset { None } else { Some(next_caption.clone()) };
    let payload = json!({
        "sheet_id": graph_id.as_str(),
        "action": params.action,
        "restored_required_qualification": restored_required,
        "caption": if is_reset { Value::Null } else { serde_json::to_value(&next_caption).unwrap_or(Value::Null) },
    });
    if snapshot.spec.caption == desired_caption {
        return Ok(CommandOutcome::read_only("graph.editCaption", message, payload));
    }
    mutate_graph_sheet(&mut ctx.session.doc, &graph_id, false, true, |_, spec| {
        spec.caption = desired_caption.clone();
        Ok(())
    })?;

    Ok(CommandOutcome::mutated("graph.editCaption", message, payload))
}
