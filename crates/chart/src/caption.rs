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
    NormalizeAnchor, ProjectDocument, ResolvedMembership, ResultSheet, SheetId, SubcolumnMode, TableArchetype, TransformAnalysisSpec,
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
    /// `true` when `count` is a number of pre-summarized entries because the table records no
    /// sample size for them.
    pub summary_only: bool,
}

impl GroupSampleCount {
    /// Count the observations behind one data set, never the cells that store its summary.
    ///
    /// `[mean, SD, N]` rows contribute their recorded `N`. When any row lacks a usable `N`, only the
    /// number of entries is known.
    fn from_rows<'a>(label: String, mode: SubcolumnMode, raw_unit: CountingUnit, rows: impl Iterator<Item = &'a [Cell]>) -> Self {
        if !mode.is_pre_summarized() {
            let count = rows.flatten().filter(|c| c.active_number().is_some()).count();
            return Self { label, count, counting_unit: raw_unit, summary_only: false };
        }
        let mut entries = 0_usize;
        let mut recorded_n = mode.supports_parametric_moments().then_some(0_usize);
        for row in rows.filter(|row| row.first().and_then(Cell::active_number).is_some()) {
            entries += 1;
            let n = row.get(2).and_then(Cell::active_number).filter(|n| *n >= 1.0 && n.fract() == 0.0 && *n <= f64::from(u32::MAX));
            recorded_n = recorded_n.zip(n).map(|(sum, n)| sum.saturating_add(n as usize));
        }
        match recorded_n {
            Some(count) if entries > 0 => Self { label, count, counting_unit: raw_unit, summary_only: false },
            _ => Self { label, count: entries, counting_unit: CountingUnit::SummaryValues, summary_only: true },
        }
    }

    /// Group label with its count, as shown in captions.
    #[must_use]
    pub fn render_english(&self) -> String {
        if self.summary_only {
            let noun = if self.count == 1 { "entry" } else { "entries" };
            format!("{} ({} summary {noun}, n not recorded)", self.label, self.count)
        } else {
            format!("{} (n = {})", self.label, self.count)
        }
    }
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

/// One factual clause under the stable key that saved captions, the caption editor and exports use.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyedCaptionClause<'a> {
    /// Key unique within the figure.
    pub key: String,
    /// The clause the key addresses.
    pub clause: &'a CaptionClause,
    /// Position and count of the one group addressed inside [`CaptionClause::GroupCounts`].
    pub group: Option<(usize, &'a GroupSampleCount)>,
    /// Current English wording.
    pub rendered_english: String,
    /// `true` when a caption must keep the clause.
    pub required_qualification: bool,
}

impl FigureCaptionFacts {
    /// List the clauses of `graph` by key, splitting group counts into one entry per group.
    ///
    /// A repeated key, as from series that share a title, ends in ` (2)`, ` (3)` and so on, because
    /// saved captions need unique keys.
    #[must_use]
    pub fn keyed_clauses(&self, graph: &GraphSheet) -> Vec<KeyedCaptionClause<'_>> {
        let primary_id = &graph.spec.primary_source_sheet_id;
        let mut keyed = Vec::with_capacity(self.clauses.len());
        let mut used = HashSet::new();
        for clause in &self.clauses {
            let (key, required_qualification) = match clause {
                CaptionClause::GroupCounts { groups, .. } => {
                    keyed.extend(groups.iter().enumerate().map(|(idx, g)| KeyedCaptionClause {
                        key: format!("group_count:{idx}"),
                        clause,
                        group: Some((idx, g)),
                        rendered_english: g.render_english(),
                        required_qualification: false,
                    }));
                    continue;
                }
                CaptionClause::Normalization(NormalizationProvenance::None) => continue,
                CaptionClause::FigureTitle { .. } => (String::from("figure_title"), false),
                CaptionClause::AxisScaleNotice { axis, scale, .. } => (format!("axis_scale:{axis}"), *scale != AxisScale::Linear),
                CaptionClause::UnitUnknown { axis } => (format!("unit_unknown:{axis}"), false),
                CaptionClause::SelectionRule { .. } => (format!("selection_rule:{primary_id}"), false),
                CaptionClause::ExecutedAdjustment { .. } => (format!("adjustment:{primary_id}"), true),
                CaptionClause::Normalization(_) => (format!("normalization:{primary_id}"), true),
                CaptionClause::FitMembership { result_sheet_id, .. } => (format!("fit_membership:{result_sheet_id}"), false),
                CaptionClause::StaleResultNotice { result_sheet_id, .. } => (format!("stale_notice:{result_sheet_id}"), true),
                CaptionClause::DisplayAccounting { series_label, layer, .. } => {
                    let layer = match layer {
                        DisplayLayerKind::ActivePoints => "active",
                        DisplayLayerKind::ExcludedPoints => "excluded",
                    };
                    (format!("display_accounting:{series_label}:{layer}"), false)
                }
                CaptionClause::DispersionRule { .. } => (format!("dispersion_rule:{primary_id}"), true),
                CaptionClause::OmissionReconciliation { .. } => (format!("reconciliation:{primary_id}"), false),
                CaptionClause::NestedSummary { .. } => (format!("nested_summary:{primary_id}"), true),
            };
            let base = key;
            let mut key = base.clone();
            let mut copy = 2_usize;
            while !used.insert(key.clone()) {
                key = format!("{base} ({copy})");
                copy = copy.saturating_add(1);
            }
            keyed.push(KeyedCaptionClause { key, clause, group: None, rendered_english: render_clause_english(clause), required_qualification });
        }
        keyed
    }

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
        MultiplicityMethod::LinearTrend => None,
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
            let parts: Vec<String> = groups.iter().map(GroupSampleCount::render_english).collect();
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
    match &ds.archetype {
        TableArchetype::Column(t) => t
            .data_sets
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, col)| {
                let label = if col.title.trim().is_empty() { format!("Column {}", idx + 1) } else { col.title.trim().to_owned() };
                GroupSampleCount::from_rows(label, t.subcolumn_mode, CountingUnit::Observations, col.cells.iter().map(|r| &r[..]))
            })
            .collect(),
        TableArchetype::Grouped(t) => t
            .data_sets
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, col)| {
                let label = if col.title.trim().is_empty() { format!("Group {}", idx + 1) } else { col.title.trim().to_owned() };
                GroupSampleCount::from_rows(label, t.subcolumn_mode, CountingUnit::Observations, col.cells.iter().map(|r| &r[..]))
            })
            .collect(),
        TableArchetype::Xy(t) => t
            .data_sets
            .iter()
            .enumerate()
            .filter(|(idx, _)| include_idx(*idx))
            .map(|(idx, col)| {
                let label = if col.title.trim().is_empty() { format!("Series {}", idx + 1) } else { col.title.trim().to_owned() };
                let rows = col.cells.iter().enumerate().filter(|(r, _)| t.x_value_at(*r).is_some()).map(|(_, row)| &row[..]);
                GroupSampleCount::from_rows(label, t.y_subcolumn_mode, CountingUnit::FittedObservations, rows)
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

fn executed_factorial_multiplicity_method(res: &ResultSheet, spec: &curvebook_doc::FactorialAnovaSpec) -> MultiplicityMethod {
    if spec.multiplicity.method == MultiplicityMethod::Scheffe {
        let mc_tabs: Vec<_> = res.tabs.iter().filter(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons).collect();
        if !mc_tabs.is_empty()
            && mc_tabs.iter().all(|t| {
                t.footnotes
                    .iter()
                    .any(|f| f.contains("Scheffe correction was replaced with Sidak") || f.contains("Correction: \u{0160}\u{00ed}d\u{00e1}k"))
                    || t.column_headers.iter().any(|h| h.eq_ignore_ascii_case("Sidak Adjusted P"))
            })
        {
            return MultiplicityMethod::Sidak;
        }
    }
    spec.multiplicity.method
}

fn has_executed_multiple_comparisons(res: &ResultSheet) -> bool {
    !res.pairwise_comparisons.is_empty() || res.tabs.iter().any(|t| t.kind == curvebook_doc::ResultTabKind::MultipleComparisons && !t.rows.is_empty())
}

fn append_executed_adjustment(clauses: &mut Vec<CaptionClause>, res: &ResultSheet) {
    let confidence_alpha = res.analysis.confidence_level.alpha();
    let effective_threshold = |executed: MultiplicityMethod, mult: &curvebook_doc::MultiplicitySpec| -> f64 {
        if executed.is_fdr() { mult.threshold } else { confidence_alpha }
    };
    let (executed, threshold) = match &res.analysis.kind {
        AnalysisKind::OneWayAnova(ow) => {
            if !has_executed_multiple_comparisons(res) {
                return;
            }
            let executed = curvebook_stats::anova::executed_one_way_multiplicity_method(ow);
            (executed, effective_threshold(executed, &ow.multiplicity))
        }
        AnalysisKind::FactorialAnova(fac) => {
            if !has_executed_multiple_comparisons(res) {
                return;
            }
            let executed = executed_factorial_multiplicity_method(res, fac);
            (executed, effective_threshold(executed, &fac.multiplicity))
        }
        AnalysisKind::NestedComparison(n) => {
            if !has_executed_multiple_comparisons(res) {
                return;
            }
            (n.multiplicity.method, effective_threshold(n.multiplicity.method, &n.multiplicity))
        }
        AnalysisKind::TwoGroupComparison(tg) => {
            if !res.lookup_scalar("MultiplicityFamilySize", None).is_some_and(|m| m.is_finite() && m >= 2.0) {
                return;
            }
            (tg.multiplicity.method, effective_threshold(tg.multiplicity.method, &tg.multiplicity))
        }
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            if !has_executed_multiple_comparisons(res) {
                return;
            }
            let executed = curvebook_stats::survival::executed_survival_multiplicity_method(multiplicity);
            (executed, effective_threshold(executed, multiplicity))
        }
        AnalysisKind::MultipleRowTTests(mr) => {
            let has_tested_rows = res
                .tabs
                .iter()
                .any(|t| !t.rows.is_empty() && (t.id == "multiple-row-results" || t.kind == curvebook_doc::ResultTabKind::MultipleComparisons));
            if !has_tested_rows {
                return;
            }
            (mr.multiplicity.method, mr.multiplicity.threshold)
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

        // CB-2122: summary rows report their recorded N, or say that it is not recorded.
        let counted = |mode: SubcolumnMode, rows: &[&[f64]]| {
            let cells: Vec<Vec<Cell>> = rows.iter().map(|r| r.iter().copied().map(Cell::number).collect()).collect();
            GroupSampleCount::from_rows(String::from("Ctrl"), mode, CountingUnit::Observations, cells.iter().map(|r| &r[..])).render_english()
        };
        assert_eq!(counted(SubcolumnMode::MeanSdN, &[&[10.0, 2.0, 12.0]]), "Ctrl (n = 12)");
        assert_eq!(counted(SubcolumnMode::MeanSemN, &[&[10.0, 2.0, 12.0], &[9.0, 2.0, 5.0]]), "Ctrl (n = 17)");
        assert_eq!(counted(SubcolumnMode::MeanSdN, &[&[10.0, 2.0, 12.0], &[9.0, 2.0]]), "Ctrl (2 summary entries, n not recorded)");
        assert_eq!(counted(SubcolumnMode::MeanSd, &[&[10.0, 2.0]]), "Ctrl (1 summary entry, n not recorded)");
        assert_eq!(counted(SubcolumnMode::RawReplicates(3), &[&[10.0, 2.0, 12.0]]), "Ctrl (n = 3)");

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

    #[test]
    fn survival_caption_reports_executed_multiplicity_and_effective_alpha() {
        use curvebook_doc::{AnalysisSpec, GraphKind, MultiplicitySpec, ResultStatus, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, SurvivalTable};
        use curvebook_math::ConfidenceLevel;
        use curvebook_stats::survival::run_survival_analysis;

        // F8 reproducer: 3 cohorts of 3 subjects each, requesting Tukey HSD on Kaplan-Meier.
        // The estimator executes Bonferroni and discloses the fallback; the caption must report Bonferroni.
        let mut surv = SurvivalTable::new(3, 3).expect("surv");
        for (c, name) in ["Cohort A", "Cohort B", "Cohort C"].into_iter().enumerate() {
            surv.cohorts[c].title = String::from(name);
        }
        for (r, t) in [2.0, 5.0, 8.0].into_iter().enumerate() {
            surv.times[r] = Cell::number(t);
            surv.cohorts[0].cells[r][0] = Cell::number(1.0);
            surv.cohorts[1].cells[r][0] = Cell::number(if r == 2 { 0.0 } else { 1.0 });
            surv.cohorts[2].cells[r][0] = Cell::number(if r == 0 { 1.0 } else { 0.0 });
        }
        let ds = DataSheet::new(SheetId::new("surv-f8"), "SurvF8", TableArchetype::Survival(surv)).expect("ds");

        let make_km_spec = |mult: MultiplicitySpec| SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: mult,
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        };

        // 1. Requested Tukey HSD -> executed Bonferroni (alpha = 0.05).
        let km_tukey = make_km_spec(MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..MultiplicitySpec::default() });
        let an_tukey = AnalysisSpec::new("km-tukey", ds.id.clone(), AnalysisKind::Survival(km_tukey.clone())).expect("an");
        let res_tukey = run_survival_analysis(&ds, &an_tukey, &km_tukey).expect("km tukey");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        doc.add_result_sheet(res_tukey).expect("add res");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f8"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Survival;
        gs.spec.primary_source_sheet_id = SheetId::new("km-tukey");
        let scene = crate::compile_graph(&gs, &doc).expect("compile f8");
        let text = FigureCaptionFacts::resolve(&gs, &scene, &doc).render_english();
        assert!(text.contains("Multiplicity adjustment executed: Bonferroni (alpha = 0.05)."), "{text}");
        assert!(!text.contains("Tukey HSD"), "caption must never name unexecuted requested method: {text}");

        // 2. Targeted Tamhane T2 with 99% confidence -> executed Šídák (alpha = 0.01, not stale threshold 0.05).
        let km_t2 = make_km_spec(MultiplicitySpec {
            method: MultiplicityMethod::TamhaneT2,
            control_column: Some(0),
            threshold: 0.05,
            ..MultiplicitySpec::default()
        });
        let mut an_t2 = AnalysisSpec::new("km-t2", ds.id.clone(), AnalysisKind::Survival(km_t2.clone())).expect("an t2");
        an_t2.confidence_level = ConfidenceLevel::new(99.0).expect("99%");
        let res_t2 = run_survival_analysis(&ds, &an_t2, &km_t2).expect("km t2");
        let mut doc_t2 = ProjectDocument::default();
        doc_t2.add_data_sheet(ds.clone()).expect("add ds");
        doc_t2.add_result_sheet(res_t2).expect("add res");
        gs.spec.primary_source_sheet_id = SheetId::new("km-t2");
        let scene_t2 = crate::compile_graph(&gs, &doc_t2).expect("compile t2");
        let text_t2 = FigureCaptionFacts::resolve(&gs, &scene_t2, &doc_t2).render_english();
        assert!(text_t2.contains("Multiplicity adjustment executed: Šídák (alpha = 0.01)."), "{text_t2}");
        assert!(!text_t2.contains("Tamhane T2"), "caption must report executed Šídák: {text_t2}");

        // 3. Fisher LSD on Kaplan-Meier -> unadjusted (no Multiplicity adjustment executed claim).
        let km_lsd = make_km_spec(MultiplicitySpec { method: MultiplicityMethod::FisherLsd, threshold: 0.05, ..MultiplicitySpec::default() });
        let an_lsd = AnalysisSpec::new("km-lsd", ds.id.clone(), AnalysisKind::Survival(km_lsd.clone())).expect("an lsd");
        let res_lsd = run_survival_analysis(&ds, &an_lsd, &km_lsd).expect("km lsd");
        let mut doc_lsd = ProjectDocument::default();
        doc_lsd.add_data_sheet(ds.clone()).expect("add ds");
        doc_lsd.add_result_sheet(res_lsd).expect("add res");
        gs.spec.primary_source_sheet_id = SheetId::new("km-lsd");
        let scene_lsd = crate::compile_graph(&gs, &doc_lsd).expect("compile lsd");
        let text_lsd = FigureCaptionFacts::resolve(&gs, &scene_lsd, &doc_lsd).render_english();
        assert!(!text_lsd.contains("Multiplicity adjustment executed"), "Fisher LSD on KM is unadjusted: {text_lsd}");

        // 4. Sibling: FactorialAnova requesting Scheffé replaced with Šídák on 2-level simple effects.
        let mut fac_spec = curvebook_doc::FactorialAnovaSpec::default();
        fac_spec.multiplicity.method = MultiplicityMethod::Scheffe;
        let mut fac_res =
            ResultSheet::new(AnalysisSpec::new("fac-scheffe", "c5", AnalysisKind::FactorialAnova(fac_spec)).expect("fac")).expect("res");
        fac_res.status = ResultStatus::UpToDate;
        fac_res.tabs.push(curvebook_doc::ResultTab {
            id: String::from("mc-simple"),
            title: String::from("Simple Effects"),
            kind: curvebook_doc::ResultTabKind::MultipleComparisons,
            column_headers: vec![String::from("Adjusted P")],
            row_labels: vec![String::from("A vs B")],
            rows: vec![vec![curvebook_doc::ResultCell::Number { value: 0.02, prefix: None, units: None }]],
            footnotes: vec![String::from(
                "Scheffe correction was replaced with Sidak for 2-level simple effects (1 df per slice), adjusted across all 2 simple-effect comparisons.",
            )],
        });
        let mut clauses = Vec::new();
        append_executed_adjustment(&mut clauses, &fac_res);
        assert_eq!(
            clauses,
            vec![CaptionClause::ExecutedAdjustment { method: "Šídák", is_fdr: false, threshold: 0.05 }],
            "FactorialAnova caption must report Šídák when Scheffé was replaced"
        );

        // 5. Reviewer polish (#23): header-only "Sidak Adjusted P" fallback without footnotes.
        fac_res.tabs[0].footnotes.clear();
        fac_res.tabs[0].column_headers = vec![String::from("Sidak Adjusted P")];
        let mut header_clauses = Vec::new();
        append_executed_adjustment(&mut header_clauses, &fac_res);
        assert_eq!(
            header_clauses,
            vec![CaptionClause::ExecutedAdjustment { method: "Šídák", is_fdr: false, threshold: 0.05 }],
            "FactorialAnova caption must also detect Sidak Adjusted P header fallback"
        );

        // 6. F13: Do not emit ExecutedAdjustment when no multiplicity-adjusted family actually executed.
        // 6a. 2-cohort KM skips pairwise comparisons -> no ExecutedAdjustment.
        let mut surv2 = SurvivalTable::new(2, 3).expect("surv2");
        surv2.cohorts[0].title = String::from("Arm 1");
        surv2.cohorts[1].title = String::from("Arm 2");
        for (r, t) in [2.0, 5.0, 8.0].into_iter().enumerate() {
            surv2.times[r] = Cell::number(t);
            surv2.cohorts[0].cells[r][0] = Cell::number(1.0);
            surv2.cohorts[1].cells[r][0] = Cell::number(if r == 2 { 0.0 } else { 1.0 });
        }
        let ds2 = DataSheet::new(SheetId::new("surv-2c"), "Surv2C", TableArchetype::Survival(surv2)).expect("ds2");
        let km2 = make_km_spec(MultiplicitySpec { method: MultiplicityMethod::Bonferroni, threshold: 0.05, ..MultiplicitySpec::default() });
        let res_km2 =
            run_survival_analysis(&ds2, &AnalysisSpec::new("km-2c", ds2.id.clone(), AnalysisKind::Survival(km2.clone())).expect("an"), &km2)
                .expect("km2");
        let mut c_km2 = Vec::new();
        append_executed_adjustment(&mut c_km2, &res_km2);
        assert!(c_km2.is_empty(), "2-cohort KM ran no pairwise comparisons; must not claim ExecutedAdjustment: {c_km2:?}");

        // 6b. NestedComparison with two_group_t_test (no MultipleComparisons tab) -> no ExecutedAdjustment.
        let nested_spec = curvebook_doc::NestedAnalysisSpec {
            two_group_t_test: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..curvebook_doc::NestedAnalysisSpec::default()
        };
        let mut nested_res =
            ResultSheet::new(AnalysisSpec::new("nest-2", "c5", AnalysisKind::NestedComparison(nested_spec)).expect("n")).expect("res");
        nested_res.status = ResultStatus::UpToDate;
        let mut c_nest = Vec::new();
        append_executed_adjustment(&mut c_nest, &nested_res);
        assert!(c_nest.is_empty(), "NestedComparison without MultipleComparisons tab must not claim ExecutedAdjustment: {c_nest:?}");

        // 6c. TwoGroupComparison without MultiplicityFamilySize >= 2 -> no ExecutedAdjustment.
        let mut tg_spec = curvebook_doc::TwoGroupSpec::default();
        tg_spec.multiplicity.method = MultiplicityMethod::HolmBonferroni;
        let mut tg_res = ResultSheet::new(AnalysisSpec::new("tg-1", "c5", AnalysisKind::TwoGroupComparison(tg_spec)).expect("tg")).expect("res");
        tg_res.status = ResultStatus::UpToDate;
        let mut c_tg = Vec::new();
        append_executed_adjustment(&mut c_tg, &tg_res);
        assert!(c_tg.is_empty(), "TwoGroupComparison without MultiplicityFamilySize >= 2 must not claim ExecutedAdjustment: {c_tg:?}");

        // 6d. LinearTrend is a single 1-df contrast, never a multiplicity adjustment.
        assert_eq!(multiplicity_method_label(MultiplicityMethod::LinearTrend), None);
        let mut ow_trend = curvebook_doc::OneWayAnovaSpec::default();
        ow_trend.multiplicity.method = MultiplicityMethod::LinearTrend;
        let mut trend_res = ResultSheet::new(AnalysisSpec::new("ow-trend", "c5", AnalysisKind::OneWayAnova(ow_trend)).expect("ow")).expect("res");
        trend_res.status = ResultStatus::UpToDate;
        trend_res.tabs.push(fac_res.tabs[0].clone());
        let mut c_trend = Vec::new();
        append_executed_adjustment(&mut c_trend, &trend_res);
        assert!(c_trend.is_empty(), "LinearTrend must never emit ExecutedAdjustment: {c_trend:?}");
    }

    #[test]
    fn pre_summarized_caption_counts_central_tendency_entries_not_sd_or_n_subcolumns() {
        use curvebook_doc::{GroupedTable, SubcolumnMode, XyTable};

        // F10-caption reproducer: 2-series MeanSdN XY table with 1 row (Mean=10, SD=2, N=6)
        // must report n = 1 summary entries per series, not n = 3.
        let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 2, 1).expect("xy");
        xy.data_sets[0].title = String::from("Series A");
        xy.data_sets[1].title = String::from("Series B");
        xy.x_cells[0][0] = Cell::number(1.0);
        for (col_idx, vals) in [(0, [10.0, 2.0, 6.0]), (1, [4.0, 1.0, 6.0])] {
            for (sub, v) in vals.into_iter().enumerate() {
                xy.data_sets[col_idx].cells[0][sub] = Cell::number(v);
            }
        }
        let ds_xy = DataSheet::new(SheetId::new("xy-sum"), "XySum", TableArchetype::Xy(xy)).expect("ds_xy");
        let mut doc_xy = ProjectDocument::default();
        doc_xy.add_data_sheet(ds_xy.clone()).expect("add ds_xy");
        let gs_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-sum"), &ds_xy).expect("gs_xy");
        let sc_xy = ChartScene::new("g-xy-sum", "XySum", 300.0, 200.0, None);
        let text_xy = FigureCaptionFacts::resolve(&gs_xy, &sc_xy, &doc_xy).render_english();
        assert!(text_xy.contains("Series A (n = 1 summary entries), Series B (n = 1 summary entries)."), "{text_xy}");

        // Same invariant for GroupedTable with SubcolumnMode::MeanSdN (2 rows -> n = 2, not n = 6).
        let mut grp = GroupedTable::new(SubcolumnMode::MeanSdN, 1, 2).expect("grp");
        grp.data_sets[0].title = String::from("Treated");
        for r in 0..2 {
            for (sub, v) in [10.0 + r as f64, 1.5, 5.0].into_iter().enumerate() {
                grp.data_sets[0].cells[r][sub] = Cell::number(v);
            }
        }
        let ds_grp = DataSheet::new(SheetId::new("grp-sum"), "GrpSum", TableArchetype::Grouped(grp)).expect("ds_grp");
        let mut doc_grp = ProjectDocument::default();
        doc_grp.add_data_sheet(ds_grp.clone()).expect("add ds_grp");
        let gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-sum"), &ds_grp).expect("gs_grp");
        let sc_grp = ChartScene::new("g-grp-sum", "GrpSum", 300.0, 200.0, None);
        let text_grp = FigureCaptionFacts::resolve(&gs_grp, &sc_grp, &doc_grp).render_english();
        assert!(text_grp.contains("Treated (n = 2 summary entries)."), "{text_grp}");
    }
}
