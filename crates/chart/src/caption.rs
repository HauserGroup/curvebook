//! Locale-free factual figure caption clauses resolved from the same revision as [`ChartScene`].
//!
//! Combines per-fit membership ([`resolve_graph_fit_memberships`]), per-layer display accounting
//! ([`ChartScene::display_accounting`]), executed analysis parameters (never unexecuted spec
//! intent), and upstream normalisation provenance without inventing missing units or asserting
//! causal claims.

use std::collections::HashSet;
use std::fmt::Write as _;

use curvebook_doc::{
    AnalysisKind, AxisScale, BaselineKind, BaselineOperation, Cell, CountingUnit, DataSheet, GraphSheet, MembershipResultState, MultiplicityMethod,
    NormalizeAnchor, ProjectDocument, ResolvedMembership, ResultSheet, SheetId, TableArchetype, TransformAnalysisSpec, table_is_summary_only,
};
use curvebook_math::format_exact_float;

use crate::{ChartScene, DisplayLayerKind, DisplayOmissionReason, SeriesDisplayAccounting, resolve_graph_fit_memberships};

/// Per-group independent sample count included in a factual figure caption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSampleCount {
    /// Display label of the group, cohort, or series.
    pub label: String,
    /// Active numeric observation count (or entry count when `summary_only` is `true`).
    pub count: usize,
    /// Counting unit for `count`.
    pub counting_unit: CountingUnit,
    /// `true` when the underlying table stores pre-summarized entries rather than raw replicates.
    pub summary_only: bool,
}

/// Provenance describing whether values were normalised before analysis, for display only, or not
/// at all. A logarithmic display axis is never reported as data normalisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NormalizationProvenance {
    /// No upstream normalising transform was applied to plotted or fitted values.
    None,
    /// Normalisation ran upstream of the linked statistical analysis/fit.
    PreAnalysis {
        /// Plain factual description of the executed normalising operation.
        description: String,
        /// Optional kind of sample-estimated control reference divided into values.
        control_reference: Option<&'static str>,
    },
    /// Plotted values come from a normalising transform while a linked analysis used unnormalised
    /// input values.
    DisplayOnly {
        /// Plain factual description of the display-side normalising operation.
        description: String,
    },
}

/// Typed, locale-free factual caption clause derived from a graph revision and its [`ChartScene`].
#[derive(Debug, Clone, PartialEq)]
pub enum CaptionClause {
    /// Figure title text.
    FigureTitle { title: String },
    /// Display axis scale notice (`unit` is `None` when no structured unit is recorded).
    AxisScaleNotice { axis: &'static str, scale: AxisScale, unit: Option<String> },
    /// Explicit notice that no structured unit is recorded for an axis (never invented).
    UnitUnknown { axis: &'static str },
    /// Independent per-group sample counts where known.
    GroupCounts { groups: Vec<GroupSampleCount>, unequal: bool },
    /// Executed row/column selection rule (for example `x_range_filter` or column subset).
    SelectionRule { label: String },
    /// Executed multiplicity adjustment (omitted when the linked result is stale or failed).
    ExecutedAdjustment { method: &'static str, is_fdr: bool, threshold: f64 },
    /// Normalisation provenance distinguishing pre-analysis vs display-only normalisation.
    Normalization(NormalizationProvenance),
    /// Executed fit membership summary for one linked result sheet.
    FitMembership {
        result_sheet_id: SheetId,
        state: MembershipResultState,
        counting_unit: CountingUnit,
        analyzed: Option<usize>,
        omitted_excluded: usize,
        omitted_non_numeric: usize,
        omitted_invalid: usize,
        omitted_out_of_range: usize,
        omitted_missing: usize,
    },
    /// Explicit notice emitted when a linked result is stale or failed (withholding `analyzed`
    /// and adjustment claims).
    StaleResultNotice { result_sheet_id: SheetId, state: MembershipResultState },
    /// Per-layer display accounting for one series.
    DisplayAccounting {
        series_label: String,
        layer: DisplayLayerKind,
        visible: usize,
        zero_on_log: usize,
        omitted_by_reason: Vec<(DisplayOmissionReason, usize)>,
    },
    /// Explicit per-series or uniform uncertainty/dispersion rule label (`F4.5`, `FD24`).
    DispersionRule { label: String },
    /// Nested hierarchy summary separating unit and observation counts and distinguishing declared
    /// independence from grouping-only layout (`FIG-A1`, `R38.35`).
    NestedSummary { label: String },
    /// Cross-layer reconciliation linking recorded rows, analyzed count, exclusion counts, and
    /// display-omission counts (emitted only when counting units match and result is readable).
    OmissionReconciliation {
        total_recorded: usize,
        analyzed: usize,
        visible_active: usize,
        visible_excluded: usize,
        excluded_total: usize,
        excluded_hidden: usize,
        non_positive_on_log: usize,
        zero_on_log: usize,
        other_display_omitted: usize,
    },
}

/// Complete set of factual caption clauses resolved from one graph revision.
#[derive(Debug, Clone, PartialEq)]
pub struct FigureCaptionFacts {
    /// Graph sheet identifier.
    pub graph_sheet_id: SheetId,
    /// Graph title at resolution time.
    pub graph_title: String,
    /// Ordered, scoped factual clauses.
    pub clauses: Vec<CaptionClause>,
}

impl FigureCaptionFacts {
    /// Resolve factual caption clauses from `graph`, its compiled `scene`, and `doc`.
    ///
    /// Both `scene` and `doc` must come from the same revision so display accounting and fit
    /// membership remain consistent.
    #[must_use]
    pub fn resolve(graph: &GraphSheet, scene: &ChartScene, doc: &ProjectDocument) -> Self {
        let mut clauses = Vec::new();
        let title = if graph.title.trim().is_empty() { graph.spec.title.trim().to_owned() } else { graph.title.trim().to_owned() };
        if !title.is_empty() {
            clauses.push(CaptionClause::FigureTitle { title: title.clone() });
        }

        // Axis scale notices: always keep logarithmic display scales distinct from normalisation,
        // and never guess missing units.
        for (axis, spec) in [("X", &graph.spec.x_axis), ("Y", &graph.spec.y_axis)] {
            if let Some(seg) = spec.segments.first()
                && seg.scale != AxisScale::Linear
            {
                clauses.push(CaptionClause::AxisScaleNotice { axis, scale: seg.scale, unit: None });
            }
        }
        // Structured per-axis units are not stored on AxisSpec yet; omit the unknown-unit notice
        // when the axis title already embeds a parenthesized or bracketed unit (e.g. "Response (%)").
        if !axis_title_has_unit(&graph.spec.y_axis.title) {
            clauses.push(CaptionClause::UnitUnknown { axis: "Y" });
        }

        let memberships = resolve_graph_fit_memberships(graph, doc);

        // Normalisation provenance: distinguish pre-analysis vs display-only normalisation.
        // Exclude pure `Transform` sheets when checking linked statistical analyses so plotting a
        // normalised transform alongside a fit computed on raw data reports `DisplayOnly`.
        let plotted_norm = trace_normalisation_chain(doc, Some(&graph.spec.primary_source_sheet_id));
        let has_analysis_fit = memberships.iter().any(|m| {
            m.result_sheet_id
                .as_ref()
                .and_then(|rid| doc.result_sheet(rid))
                .is_some_and(|res| !matches!(res.analysis.kind, AnalysisKind::Transform(_)))
        });
        let fit_norm = memberships.iter().find_map(|m| {
            m.result_sheet_id
                .as_ref()
                .and_then(|rid| doc.result_sheet(rid))
                .filter(|res| !matches!(res.analysis.kind, AnalysisKind::Transform(_)))
                .and_then(|res| trace_normalisation_chain(doc, Some(&res.id)))
        });
        let norm_prov = match (fit_norm, plotted_norm) {
            (Some((desc, ctrl)), _) => NormalizationProvenance::PreAnalysis { description: desc, control_reference: ctrl },
            (None, Some((desc, _))) if has_analysis_fit => NormalizationProvenance::DisplayOnly { description: desc },
            (None, Some((desc, ctrl))) => NormalizationProvenance::PreAnalysis { description: desc, control_reference: ctrl },
            (None, None) => NormalizationProvenance::None,
        };
        clauses.push(CaptionClause::Normalization(norm_prov));

        // Independent per-group sample counts for plotted series only.
        let source_ds = doc.resolve_source_data_sheet(&graph.spec.primary_source_sheet_id);
        if let Some(ds) = source_ds {
            let groups = collect_group_sample_counts(ds, graph);
            if !groups.is_empty() {
                let first_n = groups.first().map(|g| g.count).unwrap_or(0);
                let unequal = groups.len() > 1 && groups.iter().any(|g| g.count != first_n);
                clauses.push(CaptionClause::GroupCounts { groups, unequal });
            }
        }

        // Fit memberships, selection rules, executed adjustments, and stale notices.
        let mut seen_adj_results: HashSet<SheetId> = HashSet::new();
        for mem in &memberships {
            let Some(rid) = mem.result_sheet_id.clone() else {
                continue;
            };
            match mem.result_state {
                MembershipResultState::Stale | MembershipResultState::Failed => {
                    clauses.push(CaptionClause::StaleResultNotice { result_sheet_id: rid, state: mem.result_state });
                    continue;
                }
                MembershipResultState::Imported | MembershipResultState::Unlinked => {
                    clauses.push(CaptionClause::FitMembership {
                        result_sheet_id: rid,
                        state: mem.result_state,
                        counting_unit: mem.counting_unit,
                        analyzed: None,
                        omitted_excluded: 0,
                        omitted_non_numeric: 0,
                        omitted_invalid: 0,
                        omitted_out_of_range: 0,
                        omitted_missing: 0,
                    });
                    continue;
                }
                MembershipResultState::Current | MembershipResultState::FrozenSnapshot => {
                    if let Some(res) = doc.result_sheet(&rid) {
                        append_selection_rules(&mut clauses, res);
                        if seen_adj_results.insert(rid.clone()) {
                            append_executed_adjustment(&mut clauses, res);
                        }
                    }
                    let (analyzed, ox, onn, oi, oor, om) = match mem.accounting {
                        Some(acc) => (
                            Some(acc.analyzed),
                            acc.omitted_excluded,
                            acc.omitted_non_numeric,
                            acc.omitted_invalid,
                            acc.omitted_out_of_range,
                            acc.omitted_missing,
                        ),
                        None => (None, 0, 0, 0, 0, 0),
                    };
                    clauses.push(CaptionClause::FitMembership {
                        result_sheet_id: rid,
                        state: mem.result_state,
                        counting_unit: mem.counting_unit,
                        analyzed,
                        omitted_excluded: ox,
                        omitted_non_numeric: onn,
                        omitted_invalid: oi,
                        omitted_out_of_range: oor,
                        omitted_missing: om,
                    });
                }
            }
        }

        // Also check bracket comparison sheets for executed multiplicity adjustments (only when current/frozen).
        for cmp in &graph.spec.comparisons {
            if seen_adj_results.insert(cmp.result_sheet_id.clone())
                && let Some(res) = doc.result_sheet(&cmp.result_sheet_id)
            {
                let mem = ResolvedMembership::resolve_for_result(res, doc);
                match mem.result_state {
                    MembershipResultState::Current | MembershipResultState::FrozenSnapshot => append_executed_adjustment(&mut clauses, res),
                    MembershipResultState::Stale | MembershipResultState::Failed => {
                        clauses.push(CaptionClause::StaleResultNotice { result_sheet_id: cmp.result_sheet_id.clone(), state: mem.result_state });
                    }
                    MembershipResultState::Imported | MembershipResultState::Unlinked => {}
                }
            }
        }

        // Display accounting clauses (already deduplicated by `(series_index, layer)` in ChartScene).
        for entry in &scene.display_accounting {
            clauses.push(CaptionClause::DisplayAccounting {
                series_label: entry.series_label.clone(),
                layer: entry.layer,
                visible: entry.visible_count,
                zero_on_log: entry.zero_on_log_count,
                omitted_by_reason: entry.omitted_by_reason.clone(),
            });
        }

        // Nested hierarchy summary (separates unit vs observation counts; never infers independence).
        if let Some(ds) = source_ds
            && let TableArchetype::Nested(nested) = &ds.archetype
            && let Some(summary) = crate::nested_graph_unit_summary_for_sheet(graph, ds, nested)
        {
            clauses.push(CaptionClause::NestedSummary { label: summary });
        }

        // Uncertainty/dispersion rule (names each series when series use different rules, `FD24`).
        if let Some(disp_label) = curvebook_chart_core::scales::dispersion_caption_for_graph(&graph.spec, doc) {
            clauses.push(CaptionClause::DispersionRule { label: disp_label });
        }

        // Single-series reconciliation linking recorded rows, analyzed count, and display visibility
        // (never subtracting across incompatible counting units or stale results).
        if let Some(rec) = build_single_series_reconciliation(&memberships, &scene.display_accounting) {
            clauses.push(rec);
        }

        Self { graph_sheet_id: graph.id.clone(), graph_title: title, clauses }
    }

    /// Render all clauses in concise, neutral English without causal claims.
    #[must_use]
    pub fn render_english(&self) -> String {
        self.render_with_formatter(&|_| None)
    }

    /// Render all clauses using a caller-supplied formatter (for example `curvebook-i18n`),
    /// falling back to [`render_clause_english`] whenever `fmt` returns `None`.
    #[must_use]
    pub fn render_with_formatter(&self, fmt: &dyn Fn(&CaptionClause) -> Option<String>) -> String {
        self.clauses
            .iter()
            .filter_map(|clause| {
                let text = fmt(clause).unwrap_or_else(|| render_clause_english(clause));
                let trimmed = text.trim();
                if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Factual label for an executed [`MultiplicityMethod`], or `None` when unadjusted.
#[must_use]
pub const fn multiplicity_method_label(method: MultiplicityMethod) -> Option<&'static str> {
    match method {
        MultiplicityMethod::None => None,
        MultiplicityMethod::TukeyHsd => Some("Tukey HSD"),
        MultiplicityMethod::Dunnett { .. } => Some("Dunnett"),
        MultiplicityMethod::Sidak => Some("Šídák"),
        MultiplicityMethod::Bonferroni => Some("Bonferroni"),
        MultiplicityMethod::HolmSidak => Some("Holm–Šídák"),
        MultiplicityMethod::HolmBonferroni => Some("Holm–Bonferroni"),
        MultiplicityMethod::Hochberg => Some("Hochberg"),
        MultiplicityMethod::Hommel => Some("Hommel"),
        MultiplicityMethod::Duncan => Some("Duncan"),
        MultiplicityMethod::DunnettT3 => Some("Dunnett T3"),
        MultiplicityMethod::GamesHowell => Some("Games–Howell"),
        MultiplicityMethod::TamhaneT2 => Some("Tamhane T2"),
        MultiplicityMethod::DunnRankSum => Some("Dunn rank-sum"),
        MultiplicityMethod::LinearTrend => Some("linear trend"),
        MultiplicityMethod::BenjaminiHochbergFdr => Some("Benjamini–Hochberg FDR"),
        MultiplicityMethod::BenjaminiYekutieliFdr => Some("Benjamini–Yekutieli FDR"),
        MultiplicityMethod::TwoStageBkyFdr => Some("two-stage Benjamini–Krieger–Yekutieli FDR"),
        MultiplicityMethod::NewmanKeuls => Some("Student–Newman–Keuls"),
        MultiplicityMethod::FisherLsd => Some("Fisher LSD (unadjusted)"),
        MultiplicityMethod::Scheffe => Some("Scheffé"),
    }
}

/// Plain factual English rendering for a single [`CaptionClause`].
#[must_use]
pub fn render_clause_english(clause: &CaptionClause) -> String {
    match clause {
        CaptionClause::FigureTitle { title } => format!("Figure: {title}."),
        CaptionClause::AxisScaleNotice { axis, scale, unit } => {
            let scale_name = axis_scale_name(*scale);
            let unit_suffix = match unit.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(u) => format!(" ({u})"),
                None => String::new(),
            };
            if is_log_scale(*scale) {
                format!("{axis} axis uses a {scale_name} display scale{unit_suffix} (not data normalisation).")
            } else {
                format!("{axis} axis uses a {scale_name} display scale{unit_suffix}.")
            }
        }
        CaptionClause::UnitUnknown { axis } => format!("{axis}-axis units are not recorded."),
        CaptionClause::GroupCounts { groups, unequal } => {
            let parts: Vec<String> =
                groups
                    .iter()
                    .map(|g| {
                        if g.summary_only {
                            format!("{} (n = {} summary entries)", g.label, g.count)
                        } else {
                            format!("{} (n = {})", g.label, g.count)
                        }
                    })
                    .collect();
            if *unequal { format!("Group sizes (unequal): {}.", parts.join(", ")) } else { format!("Group sizes: {}.", parts.join(", ")) }
        }
        CaptionClause::SelectionRule { label } => format!("Selection rule: {label}."),
        CaptionClause::ExecutedAdjustment { method, is_fdr, threshold } => {
            if *method == "Fisher LSD (unadjusted)" {
                String::from("Pairwise comparison method: Fisher LSD (no multiplicity correction applied).")
            } else {
                let thresh = format_exact_float(*threshold);
                let metric = if *is_fdr { "Q" } else { "alpha" };
                format!("Multiplicity adjustment executed: {method} ({metric} = {thresh}).")
            }
        }
        CaptionClause::Normalization(NormalizationProvenance::None) => String::new(),
        CaptionClause::Normalization(NormalizationProvenance::PreAnalysis { description, control_reference }) => {
            if let Some(ctrl) = control_reference {
                format!("Pre-analysis normalisation: {description} (control reference: {ctrl}).")
            } else {
                format!("Pre-analysis normalisation: {description}.")
            }
        }
        CaptionClause::Normalization(NormalizationProvenance::DisplayOnly { description }) => {
            format!("Display-only normalisation: {description}; linked analysis used unnormalised input values.")
        }
        CaptionClause::FitMembership {
            result_sheet_id,
            state,
            counting_unit,
            analyzed,
            omitted_excluded,
            omitted_non_numeric,
            omitted_invalid,
            omitted_out_of_range,
            omitted_missing,
        } => {
            let unit_lbl = counting_unit_label(*counting_unit);
            let state_note = if *state == MembershipResultState::FrozenSnapshot { " (frozen snapshot)" } else { "" };
            let Some(n) = analyzed else {
                return format!("Linked result `{result_sheet_id}`{state_note} has no readable observation count.");
            };
            let mut omitted = Vec::new();
            for (count, why) in [
                (*omitted_excluded, "excluded"),
                (*omitted_non_numeric, "non-numeric"),
                (*omitted_invalid, "invalid"),
                (*omitted_out_of_range, "outside range"),
                (*omitted_missing, "missing"),
            ] {
                if count > 0 {
                    omitted.push(format!("{count} {why}"));
                }
            }
            if omitted.is_empty() {
                format!("Linked analysis{state_note} analyzed {n} {unit_lbl}.")
            } else {
                format!("Linked analysis{state_note} analyzed {n} {unit_lbl} ({} omitted).", omitted.join(", "))
            }
        }
        CaptionClause::StaleResultNotice { result_sheet_id, state } => {
            let reason = match state {
                MembershipResultState::Failed => "failed",
                MembershipResultState::Stale => "stale (pending recalculation)",
                _ => "unavailable",
            };
            format!("Linked result `{result_sheet_id}` is {reason}; analyzed count and adjustment claims are withheld.")
        }
        CaptionClause::DisplayAccounting { series_label, layer, visible, zero_on_log, omitted_by_reason } => {
            let layer_lbl = match layer {
                DisplayLayerKind::ActivePoints => "active points",
                DisplayLayerKind::ExcludedPoints => "excluded marks",
            };
            if omitted_by_reason.is_empty() {
                return format!("Display ({series_label}, {layer_lbl}): {visible} visible.");
            }
            let reasons: Vec<String> = omitted_by_reason
                .iter()
                .map(|(reason, count)| {
                    if *reason == DisplayOmissionReason::NonPositiveOnLogAxis && *zero_on_log > 0 {
                        format!("{count} {} ({zero_on_log} equal to zero)", omission_reason_label(*reason))
                    } else {
                        format!("{count} {}", omission_reason_label(*reason))
                    }
                })
                .collect();
            format!("Display ({series_label}, {layer_lbl}): {visible} visible; {} omitted.", reasons.join(", "))
        }
        CaptionClause::DispersionRule { label } => format!("{label}."),
        CaptionClause::NestedSummary { label } => format!("Nested summary: {label}."),
        CaptionClause::OmissionReconciliation {
            total_recorded,
            analyzed,
            visible_active,
            visible_excluded,
            excluded_total,
            excluded_hidden,
            non_positive_on_log,
            zero_on_log,
            other_display_omitted,
        } => {
            let mut out = format!("Data summary: {total_recorded} recorded rows; {analyzed} analyzed");
            if *excluded_total > 0 {
                let excluded_omitted = excluded_total.saturating_sub(*visible_excluded);
                if *visible_excluded == 0 && *excluded_hidden == *excluded_total {
                    let _ = write!(out, " ({excluded_total} excluded, hidden from display)");
                } else if excluded_omitted == 0 {
                    let _ = write!(out, " ({excluded_total} excluded, shown as separate marks)");
                } else if *visible_excluded == 0 {
                    let _ = write!(out, " ({excluded_total} excluded, {excluded_omitted} omitted from display)");
                } else {
                    let _ = write!(out, " ({excluded_total} excluded, {visible_excluded} drawn, {excluded_omitted} omitted from display)");
                }
            }
            let total_visible = visible_active.saturating_add(*visible_excluded);
            if *visible_excluded > 0 {
                let _ = write!(out, "; {total_visible} visible ({visible_active} active, {visible_excluded} excluded)");
            } else {
                let _ = write!(out, "; {visible_active} visible");
            }
            let mut display_omits = Vec::new();
            if *non_positive_on_log > 0 {
                if *zero_on_log > 0 {
                    display_omits.push(format!("{non_positive_on_log} non-positive on log axis ({zero_on_log} equal to zero)"));
                } else {
                    display_omits.push(format!("{non_positive_on_log} non-positive on log axis"));
                }
            }
            if *other_display_omitted > 0 {
                display_omits.push(format!("{other_display_omitted} omitted by other display bounds"));
            }
            if !display_omits.is_empty() {
                let _ = write!(out, " ({})", display_omits.join(", "));
            }
            out.push('.');
            out
        }
    }
}

/// Factual short label for a [`DisplayOmissionReason`].
#[must_use]
pub const fn omission_reason_label(reason: DisplayOmissionReason) -> &'static str {
    match reason {
        DisplayOmissionReason::ExcludedHidden => "excluded (hidden from display)",
        DisplayOmissionReason::PointHidden => "hidden by point override",
        DisplayOmissionReason::NonFinite => "non-finite",
        DisplayOmissionReason::NonPositiveOnLogAxis => "non-positive on log axis",
        DisplayOmissionReason::OutOfScaleDomain => "outside scale domain",
        DisplayOmissionReason::AxisBreakGap => "inside axis break gap",
        DisplayOmissionReason::FrameClipped => "outside manual axis bounds",
    }
}

const fn is_log_scale(scale: AxisScale) -> bool {
    matches!(scale, AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln)
}

const fn axis_scale_name(scale: AxisScale) -> &'static str {
    match scale {
        AxisScale::Linear => "linear",
        AxisScale::Log10 => "log10",
        AxisScale::Log2 => "log2",
        AxisScale::Ln => "natural log",
        AxisScale::Logit(_) => "logit",
        AxisScale::Probit => "probit",
        AxisScale::Reciprocal => "reciprocal",
        AxisScale::Symlog10 { .. } => "symlog10",
        AxisScale::Asinh { .. } => "asinh",
    }
}

const fn counting_unit_label(unit: CountingUnit) -> &'static str {
    match unit {
        CountingUnit::CompletePairs => "complete pair(s)",
        CountingUnit::CompleteBlocksOrRows => "complete block(s)/row(s)",
        CountingUnit::ActiveMeasurements => "active measurement(s)",
        CountingUnit::FittedObservations => "fitted observation(s)",
        CountingUnit::Subjects => "subject(s)",
        CountingUnit::Observations => "observation(s)",
        CountingUnit::SummaryValues => "summary value(s)",
    }
}

fn axis_title_has_unit(title: &str) -> bool {
    let trimmed = title.trim();
    if let (Some(open), Some(close)) = (trimmed.rfind('('), trimmed.rfind(')'))
        && close > open + 1
        && trimmed.get(open + 1..close).is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    if let (Some(open), Some(close)) = (trimmed.rfind('['), trimmed.rfind(']'))
        && close > open + 1
        && trimmed.get(open + 1..close).is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    false
}

fn collect_group_sample_counts(ds: &DataSheet, graph: &GraphSheet) -> Vec<GroupSampleCount> {
    let plotted_indices: HashSet<usize> = graph.spec.series.iter().map(|s| s.data_set_index).collect();
    let include_idx = |idx: usize| plotted_indices.is_empty() || plotted_indices.contains(&idx);
    let summary_only = table_is_summary_only(ds);
    let counting_unit = if summary_only { CountingUnit::SummaryValues } else { CountingUnit::Observations };
    match &ds.archetype {
        TableArchetype::Column(t) => t
            .data_sets
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, col)| GroupSampleCount {
                label: if col.title.trim().is_empty() { format!("Column {}", idx + 1) } else { col.title.trim().to_owned() },
                count: col.cells.iter().flat_map(|r| r.iter()).filter(|c| c.active_number().is_some()).count(),
                counting_unit,
                summary_only,
            })
            .collect(),
        TableArchetype::Grouped(t) => t
            .data_sets
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, col)| GroupSampleCount {
                label: if col.title.trim().is_empty() { format!("Group {}", idx + 1) } else { col.title.trim().to_owned() },
                count: col.cells.iter().flat_map(|r| r.iter()).filter(|c| c.active_number().is_some()).count(),
                counting_unit,
                summary_only,
            })
            .collect(),
        TableArchetype::Xy(t) => t
            .data_sets
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, col)| GroupSampleCount {
                label: if col.title.trim().is_empty() { format!("Series {}", idx + 1) } else { col.title.trim().to_owned() },
                count: col
                    .cells
                    .iter()
                    .enumerate()
                    .filter(|(r, _)| t.x_value_at(*r).is_some())
                    .flat_map(|(_, row)| row.iter())
                    .filter(|c| c.active_number().is_some())
                    .count(),
                counting_unit: if summary_only { CountingUnit::SummaryValues } else { CountingUnit::FittedObservations },
                summary_only,
            })
            .collect(),
        TableArchetype::Survival(t) => t
            .cohorts
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, cohort)| GroupSampleCount {
                label: if cohort.title.trim().is_empty() { format!("Cohort {}", idx + 1) } else { cohort.title.trim().to_owned() },
                count: cohort
                    .cells
                    .iter()
                    .enumerate()
                    .filter(|(r, row)| t.times.get(*r).and_then(Cell::active_number).is_some() && row.first().and_then(Cell::active_number).is_some())
                    .count(),
                counting_unit: CountingUnit::Subjects,
                summary_only: false,
            })
            .collect(),
        TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) | TableArchetype::Nested(_) => {
            Vec::new()
        }
    }
}

fn append_selection_rules(clauses: &mut Vec<CaptionClause>, res: &ResultSheet) {
    let x_range = match &res.analysis.kind {
        AnalysisKind::LinearRegression(lr) => lr.x_range_filter,
        AnalysisKind::NonlinearRegression(nl) => nl.x_range_filter,
        _ => None,
    };
    if let Some((min_x, max_x)) = x_range {
        let label = match (min_x, max_x) {
            (Some(lo), Some(hi)) => format!("X restricted to [{}, {}]", format_exact_float(lo), format_exact_float(hi)),
            (Some(lo), None) => format!("X >= {}", format_exact_float(lo)),
            (None, Some(hi)) => format!("X <= {}", format_exact_float(hi)),
            (None, None) => return,
        };
        clauses.push(CaptionClause::SelectionRule { label });
    }
    if !res.analysis.selected_data_sets.is_empty() {
        clauses.push(CaptionClause::SelectionRule { label: format!("{} selected column(s)", res.analysis.selected_data_sets.len()) });
    }
}

fn append_executed_adjustment(clauses: &mut Vec<CaptionClause>, res: &ResultSheet) {
    let (executed, threshold) = match &res.analysis.kind {
        AnalysisKind::OneWayAnova(ow) => (curvebook_stats::anova::executed_one_way_multiplicity_method(ow), ow.multiplicity.threshold),
        AnalysisKind::FactorialAnova(fac) => (fac.multiplicity.method, fac.multiplicity.threshold),
        AnalysisKind::NestedComparison(n) => (n.multiplicity.method, n.multiplicity.threshold),
        AnalysisKind::TwoGroupComparison(tg) => (tg.multiplicity.method, tg.multiplicity.threshold),
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            (multiplicity.method, multiplicity.threshold)
        }
        _ => return,
    };
    if let Some(method) = multiplicity_method_label(executed) {
        clauses.push(CaptionClause::ExecutedAdjustment { method, is_fdr: executed.is_fdr(), threshold });
    }
}

fn trace_normalisation_chain(doc: &ProjectDocument, start: Option<&SheetId>) -> Option<(String, Option<&'static str>)> {
    let mut visited = HashSet::new();
    let mut cursor = start;
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        let Some(res) = doc.result_sheet(sid) else {
            break;
        };
        match &res.analysis.kind {
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, .. }) => {
                let is_control = matches!(zero_anchor, NormalizeAnchor::ControlColumnMean { .. })
                    || matches!(hundred_anchor, NormalizeAnchor::ControlColumnMean { .. });
                let desc = describe_normalize_short(zero_anchor, hundred_anchor, *output_percent);
                return Some((desc, is_control.then_some("control reference")));
            }
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, baseline_kind, .. }) => {
                let desc = match operation {
                    BaselineOperation::Ratio => "ratio to baseline",
                    BaselineOperation::PercentChange => "percent change from baseline",
                    BaselineOperation::FractionalChange => "fractional change from baseline",
                    _ => {
                        cursor = res.analysis.source_sheet_id.as_ref();
                        continue;
                    }
                };
                let is_control = match baseline_kind {
                    None => !baseline_columns.is_empty(),
                    Some(BaselineKind::ColumnsRowWise(_) | BaselineKind::ColumnsMean(_) | BaselineKind::PairedEveryOtherColumn) => true,
                    Some(
                        BaselineKind::Constant(_)
                        | BaselineKind::RowRangeMean { .. }
                        | BaselineKind::FirstAndLastLinear { .. }
                        | BaselineKind::OlsLinearWithX { .. },
                    ) => false,
                };
                return Some((String::from(desc), is_control.then_some("control baseline")));
            }
            _ => {}
        }
        cursor = res.analysis.source_sheet_id.as_ref();
    }
    None
}

fn describe_normalize_short(zero_anchor: &NormalizeAnchor, hundred_anchor: &NormalizeAnchor, output_percent: bool) -> String {
    let anchor_label = |a: &NormalizeAnchor| match a {
        NormalizeAnchor::ColumnMin => String::from("column minimum"),
        NormalizeAnchor::ColumnMax => String::from("column maximum"),
        NormalizeAnchor::ColumnSum => String::from("column sum"),
        NormalizeAnchor::FirstRow => String::from("first row"),
        NormalizeAnchor::LastRow => String::from("last row"),
        NormalizeAnchor::FixedValue(v) => format_exact_float(*v),
        NormalizeAnchor::ControlColumnMean { column } => format!("control column {} mean", column + 1),
        NormalizeAnchor::Hooked(_) => String::from("linked scalar"),
    };
    let z = anchor_label(zero_anchor);
    let h = anchor_label(hundred_anchor);
    let suffix = if output_percent { " × 100%" } else { "" };
    if matches!(zero_anchor, NormalizeAnchor::FixedValue(v) if *v == 0.0) {
        format!("divided by {h}{suffix}")
    } else {
        format!("rescaled between {z} and {h}{suffix}")
    }
}

fn build_single_series_reconciliation(memberships: &[ResolvedMembership], display_accounting: &[SeriesDisplayAccounting]) -> Option<CaptionClause> {
    let [mem] = memberships else {
        return None;
    };
    if !matches!(mem.result_state, MembershipResultState::Current | MembershipResultState::FrozenSnapshot) {
        return None;
    }
    let acc = mem.accounting?;
    let total_recorded = mem.recorded_rows?;
    let mut series_ids: Vec<usize> = display_accounting.iter().map(|d| d.series_index).collect();
    series_ids.sort_unstable();
    series_ids.dedup();
    let [series_idx] = series_ids.as_slice() else {
        return None;
    };
    let active = display_accounting.iter().find(|d| d.series_index == *series_idx && d.layer == DisplayLayerKind::ActivePoints)?;
    let excl = display_accounting.iter().find(|d| d.series_index == *series_idx && d.layer == DisplayLayerKind::ExcludedPoints);
    let excl_total = excl.map_or(0, SeriesDisplayAccounting::total_accounted);
    let visible_excluded = excl.map_or(0, |e| e.visible_count);
    let excluded_hidden = excl.map_or(0, |e| e.omitted_count(DisplayOmissionReason::ExcludedHidden));
    // Guard against mismatched counting units or populations (e.g., summary-only tables,
    // multi-replicate subcolumns, or extra analysis-side omissions not reconciled by display).
    let total_accounted = active.total_accounted().saturating_add(excl_total);
    if mem.summary_only || total_accounted != total_recorded || excl_total != acc.omitted_excluded || acc.analyzed != active.total_accounted() {
        return None;
    }
    let non_pos_log = active.omitted_count(DisplayOmissionReason::NonPositiveOnLogAxis);
    let other_display_omitted = active.total_omitted().saturating_sub(non_pos_log);
    Some(CaptionClause::OmissionReconciliation {
        total_recorded,
        analyzed: acc.analyzed,
        visible_active: active.visible_count,
        visible_excluded,
        excluded_total: excl_total,
        excluded_hidden,
        non_positive_on_log: non_pos_log,
        zero_on_log: active.zero_on_log_count,
        other_display_omitted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, GraphSheet, SheetId};

    #[test]
    fn caption_filters_plotted_columns_omits_unit_unknown_with_axis_unit_and_handles_fisher_lsd() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 5, 3).expect("col");
        for (i, name) in ["G1", "G2", "G3", "G4", "G5"].into_iter().enumerate() {
            col.data_sets[i].title = String::from(name);
            for r in 0..3 {
                col.data_sets[i].cells[r][0] = Cell::number((i + r + 1) as f64);
            }
        }
        let ds = DataSheet::new(SheetId::new("c5"), "FiveGroups", TableArchetype::Column(col)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-c5"), &ds).expect("gs");
        gs.spec.y_axis.title = String::from("Concentration (nM)");
        gs.spec.series.retain(|s| s.data_set_index == 1 || s.data_set_index == 3);
        let scene = ChartScene::new("g-c5", "FiveGroups", 300.0, 200.0, None);
        let spec = FigureCaptionFacts::resolve(&gs, &scene, &doc);
        let text = spec.render_english();
        assert!(!text.contains("Y-axis units are not recorded"), "unit in axis title must suppress UnitUnknown: {text}");
        assert!(text.contains("G2 (n = 3)") && text.contains("G4 (n = 3)"), "must include plotted columns: {text}");
        assert!(!text.contains("G1") && !text.contains("G3") && !text.contains("G5"), "must omit unplotted columns: {text}");

        // Excluded 0 omitted on log axis must not say "shown as separate marks".
        let rec_text = render_clause_english(&CaptionClause::OmissionReconciliation {
            total_recorded: 5,
            analyzed: 4,
            visible_active: 4,
            visible_excluded: 0,
            excluded_total: 1,
            excluded_hidden: 0,
            non_positive_on_log: 0,
            zero_on_log: 0,
            other_display_omitted: 0,
        });
        assert!(!rec_text.contains("shown as separate marks"), "must not falsely claim excluded point drawn: {rec_text}");
        assert!(rec_text.contains("1 omitted from display"), "{rec_text}");

        // Fisher LSD must not claim a multiplicity adjustment was executed.
        let lsd_text = render_clause_english(&CaptionClause::ExecutedAdjustment {
            method: multiplicity_method_label(MultiplicityMethod::FisherLsd).unwrap(),
            is_fdr: false,
            threshold: 0.05,
        });
        assert!(lsd_text.contains("no multiplicity correction applied"), "{lsd_text}");
        assert!(!lsd_text.contains("Multiplicity adjustment executed"), "{lsd_text}");
    }
}
