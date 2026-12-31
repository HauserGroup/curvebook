//! Dismissible figure-design advisory `ChartWarning` checks (`F5.10`, `FD11`).
//!
//! Advisory warnings surface likely design pitfalls alongside a plain-language suggestion without
//! mutating the user's graph. Each warning can be dismissed per graph via
//! `GraphSpec::dismissed_advisories`.

use std::collections::{HashMap, HashSet};

use curvebook_doc::{
    AxisSpec, CartesianOrientation, ColorChannelMapping, DiagnosticPlotKind, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject,
    MultivariatePlotMode, PartsOfWholeLayout, ProjectDocument, SizeChannelMapping, TableArchetype,
};
use curvebook_math::AxisScale;
use curvebook_palette::{ColorRamp, ColormapKind, MarkerFillMode, PaletteId};

use crate::resolve_data_sheet_or_upstream;
use crate::scene::{ChartScene, ChartWarning, DisplayLayerKind, DisplayOmissionReason};

/// Advisory code: more than 8 colour-coded categories or exceeding the active palette's distinct count (`F5.10`).
pub const ADVISORY_TOO_MANY_COLORS: &str = "advisory_too_many_colors";
/// Advisory code: three or more simultaneous non-positional encodings in one panel (`F5.10`).
pub const ADVISORY_CONJUNCTIVE_ENCODING: &str = "advisory_conjunctive_encoding";
/// Advisory code: heavy marker overplotting density (`F5.10`).
pub const ADVISORY_OVERPLOTTING: &str = "advisory_overplotting";
/// Advisory code: summary graph categories ordered strictly alphabetically (`F5.10`).
pub const ADVISORY_ALPHABETICAL_ORDER: &str = "advisory_alphabetical_order";
/// Advisory code: angle encoding (pie or donut chart) (`F5.10`).
pub const ADVISORY_ANGLE_ENCODING: &str = "advisory_angle_encoding";
/// Advisory code: diverging colour map applied to one-sided data (`F4.13`, `F5.10`).
pub const ADVISORY_ONE_SIDED_DIVERGING: &str = "advisory_one_sided_diverging";
/// Advisory code: box plot with fewer than 5 observations in at least one group (Krzywinski & Altman, 2014).
pub const ADVISORY_SMALL_N_BOXPLOT: &str = "advisory_small_n_boxplot";
/// Advisory code: bar chart on a nonlinear or broken value axis (`F4.4`, `F5.10`).
pub const ADVISORY_BAR_NONLINEAR_OR_BROKEN_AXIS: &str = "advisory_bar_nonlinear_or_broken_axis";
/// Advisory code: magnitude bar or filled-area plot hides its quantity baseline (`0` for amounts,
/// `1` for declared ratios) or uses a logarithmic axis without ratio semantics (`R38.10`, `VPD4`).
pub const ADVISORY_HIDDEN_BAR_BASELINE: &str = "advisory_hidden_bar_baseline";

/// Non-dismissible factual warning code: observations omitted as non-positive on a logarithmic axis (`R38.4`, `R38.10`).
pub const WARNING_DISPLAY_OMISSION_NON_POSITIVE_LOG: &str = "display_omission_non_positive_log";
/// Non-dismissible factual warning code: observations omitted outside another nonlinear axis domain (`R38.4`, `R38.10`).
pub const WARNING_DISPLAY_OMISSION_OUT_OF_DOMAIN: &str = "display_omission_out_of_domain";
/// Non-dismissible factual warning code: observations falling inside a broken-axis gap (`R38.4`, `R38.10`).
pub const WARNING_DISPLAY_OMISSION_AXIS_BREAK: &str = "display_omission_axis_break";
/// Non-dismissible factual warning code: finite in-domain observations clipped outside manual axis bounds (`R38.4`, `R38.10`).
pub const WARNING_DISPLAY_OMISSION_FRAME_CLIPPED: &str = "display_omission_frame_clipped";

/// Evaluate all `F5.10` / `VPD4` figure-design advisory checks for `graph` and append any
/// non-dismissed advisory warnings to `scene.warnings`.
#[doc(hidden)]
pub fn append_advisory_warnings(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) {
    let spec = &graph.spec;
    let is_dismissed = |code: &str| spec.dismissed_advisories.iter().any(|d| d == code);

    if !is_dismissed(ADVISORY_TOO_MANY_COLORS)
        && let Some(w) = check_too_many_colors(spec, doc)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_CONJUNCTIVE_ENCODING)
        && let Some(w) = check_conjunctive_encoding(spec)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_OVERPLOTTING)
        && let Some(w) = check_overplotting(spec, scene)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_ALPHABETICAL_ORDER)
        && let Some(w) = check_alphabetical_order(spec, doc)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_ANGLE_ENCODING)
        && let Some(w) = check_angle_encoding(spec)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_ONE_SIDED_DIVERGING)
        && let Some(w) = check_one_sided_diverging(spec, doc)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_SMALL_N_BOXPLOT)
        && let Some(w) = check_small_n_boxplot(spec, doc)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_BAR_NONLINEAR_OR_BROKEN_AXIS)
        && let Some(w) = check_bar_nonlinear_or_broken_axis(spec)
    {
        scene.warnings.push(w);
    }
    if !is_dismissed(ADVISORY_HIDDEN_BAR_BASELINE)
        && let Some(w) = check_hidden_bar_baseline(spec, doc)
    {
        scene.warnings.push(w);
    }
}

/// Derive deduplicated, non-dismissible factual omission warnings from `scene.display_accounting`
/// (`R38.4`, `R38.10`).
///
/// Clears any prior `display_omission_*` warnings before appending so repeated passes never
/// produce duplicates. Never consults `GraphSpec::dismissed_advisories`.
#[doc(hidden)]
pub fn append_display_omission_warnings(scene: &mut ChartScene) {
    scene.warnings.retain(|w| {
        !matches!(
            w.code.as_str(),
            WARNING_DISPLAY_OMISSION_NON_POSITIVE_LOG
                | WARNING_DISPLAY_OMISSION_OUT_OF_DOMAIN
                | WARNING_DISPLAY_OMISSION_AXIS_BREAK
                | WARNING_DISPLAY_OMISSION_FRAME_CLIPPED
        )
    });

    let mut log_active = 0_usize;
    let mut log_excl = 0_usize;
    let mut zero_active = 0_usize;
    let mut zero_excl = 0_usize;
    let mut domain_active = 0_usize;
    let mut domain_excl = 0_usize;
    let mut break_active = 0_usize;
    let mut break_excl = 0_usize;
    let mut clip_active = 0_usize;
    let mut clip_excl = 0_usize;

    for entry in &scene.display_accounting {
        let log_n = entry.omitted_count(DisplayOmissionReason::NonPositiveOnLogAxis);
        let domain_n = entry.omitted_count(DisplayOmissionReason::OutOfScaleDomain);
        let break_n = entry.omitted_count(DisplayOmissionReason::AxisBreakGap);
        let clip_n = entry.omitted_count(DisplayOmissionReason::FrameClipped);
        match entry.layer {
            DisplayLayerKind::ActivePoints => {
                log_active = log_active.saturating_add(log_n);
                zero_active = zero_active.saturating_add(entry.zero_on_log_count);
                domain_active = domain_active.saturating_add(domain_n);
                break_active = break_active.saturating_add(break_n);
                clip_active = clip_active.saturating_add(clip_n);
            }
            DisplayLayerKind::ExcludedPoints => {
                log_excl = log_excl.saturating_add(log_n);
                zero_excl = zero_excl.saturating_add(entry.zero_on_log_count);
                domain_excl = domain_excl.saturating_add(domain_n);
                break_excl = break_excl.saturating_add(break_n);
                clip_excl = clip_excl.saturating_add(clip_n);
            }
        }
    }

    let push_omission = |warnings: &mut Vec<ChartWarning>, code: &str, active: usize, excl: usize, detail: &str, extra: Option<String>| {
        if active == 0 && excl == 0 {
            return;
        }
        let mut parts = Vec::with_capacity(2);
        if active > 0 {
            parts.push(format!("{active} active point(s)"));
        }
        if excl > 0 {
            parts.push(format!("{excl} excluded point(s)"));
        }
        let msg = match extra {
            Some(note) => format!("{} {detail} ({note})", parts.join(" and ")),
            None => format!("{} {detail}", parts.join(" and ")),
        };
        warnings.push(ChartWarning::new(code, msg));
    };

    let zero_total = zero_active.saturating_add(zero_excl);
    let log_extra = (zero_total > 0).then(|| format!("{zero_total} exact zero"));
    push_omission(
        &mut scene.warnings,
        WARNING_DISPLAY_OMISSION_NON_POSITIVE_LOG,
        log_active,
        log_excl,
        "omitted as non-positive on logarithmic axis",
        log_extra,
    );
    push_omission(
        &mut scene.warnings,
        WARNING_DISPLAY_OMISSION_OUT_OF_DOMAIN,
        domain_active,
        domain_excl,
        "omitted outside nonlinear axis domain",
        None,
    );
    push_omission(&mut scene.warnings, WARNING_DISPLAY_OMISSION_AXIS_BREAK, break_active, break_excl, "omitted inside broken-axis gap", None);
    push_omission(&mut scene.warnings, WARNING_DISPLAY_OMISSION_FRAME_CLIPPED, clip_active, clip_excl, "clipped outside manual axis frame", None);
}

/// 1. `> 8` colour-coded categories or exceeding active palette's distinct count (Wong, 2010a).
fn check_too_many_colors(spec: &GraphSpec, doc: &ProjectDocument) -> Option<ChartWarning> {
    let (category_count, palette_id): (usize, PaletteId) = match spec.kind {
        GraphKind::MultipleVariables => {
            let mv = spec.multivariate.as_ref()?;
            let ColorChannelMapping::Categorical { column, palette, .. } = &mv.color else {
                return None;
            };
            let ds = resolve_data_sheet_or_upstream(doc, &spec.primary_source_sheet_id)?;
            let TableArchetype::MultipleVariables(table) = &ds.archetype else {
                return None;
            };
            let var = table.variables.get(*column)?;
            let mut levels = HashSet::new();
            for cell in &var.cells {
                if let Some(s) = cell.active_text() {
                    levels.insert(s.trim().to_owned());
                } else if let Some(v) = cell.active_number()
                    && v.is_finite()
                {
                    levels.insert(format!("{v}"));
                }
            }
            (levels.len(), *palette)
        }
        GraphKind::PartsOfWhole => {
            let count = resolve_data_sheet_or_upstream(doc, &spec.primary_source_sheet_id)
                .and_then(|ds| match &ds.archetype {
                    TableArchetype::PartsOfWhole(p) => {
                        let first_ds_idx = spec.series.first().map_or(0, |s| s.data_set_index);
                        let ds_col = p.data_sets.get(first_ds_idx).or_else(|| p.data_sets.first())?;
                        let active = ds_col
                            .cells
                            .iter()
                            .filter(|row| row.first().and_then(curvebook_doc::Cell::active_number).is_some_and(|v| v.is_finite() && v > 0.0))
                            .count();
                        Some(active)
                    }
                    _ => None,
                })
                .unwrap_or(spec.series.len());
            (count, spec.palette)
        }
        GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Contingency | GraphKind::Survival | GraphKind::Histogram => {
            let distinct_colors: HashSet<_> = spec.series.iter().filter_map(|s| series_primary_color(&s.gdo)).collect();
            if distinct_colors.len() <= 1 {
                return None;
            }
            let palette_len = spec.palette.descriptor().swatches.len();
            // Count distinct colours unless every swatch in a <=8-colour palette was exhausted and wrapped.
            let count = if palette_len <= 8 && distinct_colors.len() >= palette_len && spec.series.len() > palette_len {
                spec.series.len()
            } else {
                distinct_colors.len()
            };
            (count, spec.palette)
        }
        GraphKind::Diagnostic(_) => return None,
    };

    let palette_limit = palette_id.descriptor().swatches.len();
    let effective_limit = palette_limit.min(8);
    if category_count > effective_limit {
        let reason = if category_count > palette_limit && palette_limit <= 8 {
            format!(
                "{category_count} colour-coded categories exceed the {} distinct colours in palette '{}' (colours will wrap)",
                palette_limit,
                palette_id.label()
            )
        } else {
            format!("{category_count} colour-coded categories exceed the recommended limit of 8 distinct colours")
        };
        return Some(ChartWarning::advisory(
            ADVISORY_TOO_MANY_COLORS,
            reason,
            "Split into separate panels (small multiples) or add redundant shape or line-dash encoding.",
        ));
    }
    None
}

fn series_primary_color(gdo: &GraphicalDataObject) -> Option<curvebook_palette::Rgba8> {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => line.as_ref().map(|l| l.color).or_else(|| marker.map(|m| m.fill_color)),
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::Raincloud { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => Some(*fill_color),
        GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(marker.fill_color),
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => Some(*line_color),
        GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

/// 2. `>= 3` simultaneous non-positional encodings in one panel (Wong, 2010d).
fn check_conjunctive_encoding(spec: &GraphSpec) -> Option<ChartWarning> {
    if spec.kind == GraphKind::MultipleVariables {
        let mv = spec.multivariate.as_ref()?;
        if !matches!(mv.plot_mode, MultivariatePlotMode::BubbleScatter) {
            return None;
        }
        let mut encodings: Vec<&'static str> = Vec::new();
        match &mv.color {
            ColorChannelMapping::Constant(_) => {}
            ColorChannelMapping::Categorical { .. } => {
                encodings.push("colour");
                // Categorical multivariate scatter also cycles marker shape per group.
                encodings.push("shape");
            }
            ColorChannelMapping::Continuous { .. } => encodings.push("colour"),
        }
        if matches!(mv.size, SizeChannelMapping::Variable { .. }) {
            encodings.push("size");
        }
        if mv.label_column.is_some() {
            encodings.push("point labels");
        }
        if encodings.len() >= 3 {
            return Some(ChartWarning::advisory(
                ADVISORY_CONJUNCTIVE_ENCODING,
                format!("{} simultaneous non-positional encodings ({}) in one panel", encodings.len(), encodings.join(", ")),
                "Separate variables into small-multiple panels so readers compare position on a common scale.",
            ));
        }
        return None;
    }

    if spec.series.len() < 2 {
        return None;
    }
    let mut colors = HashSet::new();
    let mut shapes = HashSet::new();
    let mut sizes = HashSet::new();
    let mut dashes = HashSet::new();
    let mut fills = HashSet::new();

    for s in &spec.series {
        if let Some(c) = series_primary_color(&s.gdo) {
            colors.insert(c);
        }
        match &s.gdo {
            GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
                if let Some(m) = marker {
                    shapes.insert(m.shape);
                    sizes.insert((m.size_pt * 10.0).round() as i64);
                    fills.insert(m.fill_mode);
                }
                if let Some(l) = line {
                    dashes.insert(l.dash_style);
                }
            }
            GraphicalDataObject::AlignedDotPlot { marker, .. } => {
                shapes.insert(marker.shape);
                sizes.insert((marker.size_pt * 10.0).round() as i64);
                fills.insert(marker.fill_mode);
            }
            _ => {}
        }
    }

    let mut active = Vec::new();
    if colors.len() >= 2 {
        active.push("colour");
    }
    if shapes.len() >= 2 {
        active.push("shape");
    }
    if sizes.len() >= 2 {
        active.push("size");
    }
    if dashes.len() >= 2 {
        active.push("line dash");
    }
    if fills.len() >= 2 {
        active.push("fill style");
    }
    if active.len() >= 3 {
        return Some(ChartWarning::advisory(
            ADVISORY_CONJUNCTIVE_ENCODING,
            format!("{} simultaneous non-positional encodings ({}) in one panel", active.len(), active.join(", ")),
            "Reduce visual clutter by splitting groups into separate panels (small multiples).",
        ));
    }
    None
}

/// 3. Heavy marker overplotting in scatter/XY/beeswarm plots (Krzywinski & Wong, 2013).
fn check_overplotting(spec: &GraphSpec, scene: &ChartScene) -> Option<ChartWarning> {
    if !matches!(spec.kind, GraphKind::Xy | GraphKind::MultipleVariables | GraphKind::Column | GraphKind::Grouped | GraphKind::Diagnostic(_)) {
        return None;
    }
    let pts = &scene.plotted_points;
    let unmitigated_count = pts.len().saturating_sub(scene.overplotting_mitigated_points.len());
    if unmitigated_count < 30 {
        return None;
    }
    // Skip if all plotted series markers are already open circles or semi-transparent.
    if !spec.series.is_empty() && all_series_markers_mitigate_overplotting(spec) {
        return None;
    }

    let plot_area = scene.plot_rect_pt.width * scene.plot_rect_pt.height;
    if !plot_area.is_finite() || plot_area <= 0.0 {
        return None;
    }

    // Bounded spatial grid check (sample at most 2,000 points evenly to stay O(N)).
    let stride = (unmitigated_count / 2_000).max(1);
    let mut sampled: Vec<(f64, f64, f64)> = Vec::with_capacity(unmitigated_count.min(2_000));
    let mut total_marker_area = 0.0_f64;
    let mut sum_r = 0.0_f64;
    for (idx, p) in pts
        .iter()
        .enumerate()
        .filter(|(i, p)| !scene.overplotting_mitigated_points.contains(i) && p.center_pt.x.is_finite() && p.center_pt.y.is_finite())
    {
        let r = if p.radius_pt.is_finite() && p.radius_pt > 0.0 { p.radius_pt } else { 2.5 };
        total_marker_area += std::f64::consts::PI * r * r;
        if idx % stride == 0 {
            sampled.push((p.center_pt.x, p.center_pt.y, r));
            sum_r += r;
        }
    }
    if sampled.is_empty() {
        return None;
    }

    let mean_r = (sum_r / (sampled.len() as f64)).max(1.0);
    let cell_size = (mean_r * 2.0).max(2.0);
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::with_capacity(sampled.len());
    for (i, &(x, y, _)) in sampled.iter().enumerate() {
        let cx = (x / cell_size).floor() as i32;
        let cy = (y / cell_size).floor() as i32;
        grid.entry((cx, cy)).or_default().push(i);
    }

    let mut overlapping = 0usize;
    for (i, &(x, y, r)) in sampled.iter().enumerate() {
        let cx = (x / cell_size).floor() as i32;
        let cy = (y / cell_size).floor() as i32;
        let mut hit = false;
        'cell_scan: for dx in -1..=1 {
            for dy in -1..=1 {
                let (Some(nx), Some(ny)) = (cx.checked_add(dx), cy.checked_add(dy)) else {
                    continue;
                };
                let Some(bucket) = grid.get(&(nx, ny)) else {
                    continue;
                };
                for &j in bucket {
                    if j == i {
                        continue;
                    }
                    if let Some(&(ox, oy, or)) = sampled.get(j) {
                        let thresh = (r + or) * 0.75;
                        let ddx = x - ox;
                        let ddy = y - oy;
                        if ddx * ddx + ddy * ddy < thresh * thresh {
                            hit = true;
                            break 'cell_scan;
                        }
                    }
                }
            }
        }
        if hit {
            overlapping += 1;
        }
    }

    let overlap_frac = (overlapping as f64) / (sampled.len() as f64);
    let area_ratio = total_marker_area / plot_area;
    if (overlap_frac >= 0.50 && overlapping >= 25) || (area_ratio >= 0.35 && unmitigated_count >= 60) {
        return Some(ChartWarning::advisory(
            ADVISORY_OVERPLOTTING,
            format!("Heavy marker overplotting detected ({unmitigated_count} plotted points with high overlap)"),
            "Use open circles, lower marker opacity, or smaller marker sizes to reveal point density.",
        ));
    }
    None
}

fn all_series_markers_mitigate_overplotting(spec: &GraphSpec) -> bool {
    let mut saw_marker = false;
    for s in &spec.series {
        let marker = match &s.gdo {
            GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } | GraphicalDataObject::AlignedDotPlot { marker: m, .. } => Some(m),
            _ => None,
        };
        if let Some(m) = marker {
            saw_marker = true;
            let is_open = matches!(m.fill_mode, MarkerFillMode::Open);
            let is_transparent = m.fill_color.a <= 180;
            if !is_open && !is_transparent {
                return false;
            }
        }
    }
    saw_marker
}

/// 4. Alphabetical category order on a summary graph (`>= 4` categories).
fn check_alphabetical_order(spec: &GraphSpec, doc: &ProjectDocument) -> Option<ChartWarning> {
    let ds = resolve_data_sheet_or_upstream(doc, &spec.primary_source_sheet_id)?;
    let labels: Vec<String> = match (spec.kind, &ds.archetype) {
        (GraphKind::Column, TableArchetype::Column(col)) => {
            if spec.series.is_empty() {
                col.data_sets.iter().map(|c| c.title.clone()).collect()
            } else {
                spec.series
                    .iter()
                    .map(|s| s.legend_label.clone().or_else(|| col.data_sets.get(s.data_set_index).map(|c| c.title.clone())).unwrap_or_default())
                    .collect()
            }
        }
        (GraphKind::Grouped, TableArchetype::Grouped(grp)) => grp.row_titles.clone(),
        (GraphKind::Contingency, TableArchetype::Contingency(cont)) => cont.row_titles.clone(),
        (GraphKind::MultipleVariables, TableArchetype::MultipleVariables(mv_table)) => {
            let mv = spec.multivariate.as_ref()?;
            if !matches!(mv.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }) {
                return None;
            }
            let var = mv_table.variables.get(mv.x_column)?;
            let mut seen = HashSet::new();
            let mut order = Vec::new();
            for cell in &var.cells {
                if let Some(s) = cell.active_text() {
                    let t = s.trim();
                    if !t.is_empty() && seen.insert(t.to_owned()) {
                        order.push(t.to_owned());
                    }
                }
            }
            order
        }
        _ => return None,
    };

    let trimmed: Vec<&str> = labels.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if !is_strictly_alphabetical_non_ordinal(&trimmed) {
        return None;
    }
    Some(ChartWarning::advisory(
        ADVISORY_ALPHABETICAL_ORDER,
        format!("{} categories are listed in alphabetical order", trimmed.len()),
        "Order categories by mean, median, or experimental sequence to make patterns easier to read.",
    ))
}

fn is_strictly_alphabetical_non_ordinal(labels: &[&str]) -> bool {
    if labels.len() < 4 {
        return false;
    }
    // Reject purely numeric labels (e.g. "1", "2", "3", "4").
    if labels.iter().all(|s| s.parse::<f64>().is_ok()) {
        return false;
    }
    // Reject shared-prefix numbered sequences (e.g. "Group 1", "Group 2", ... or "Day 1", "Day 2", ...).
    fn split_prefix_num(s: &str) -> Option<(&str, i64)> {
        let prefix = s.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = s.get(prefix.len()..)?;
        if digits.is_empty() {
            return None;
        }
        let num = digits.parse::<i64>().ok()?;
        Some((prefix.trim(), num))
    }
    if let Some(parsed) = labels.iter().map(|s| split_prefix_num(s)).collect::<Option<Vec<_>>>()
        && let Some((first_prefix, _)) = parsed.first()
        && parsed.iter().all(|(p, _)| p.eq_ignore_ascii_case(first_prefix))
        && parsed.windows(2).all(|w| w.first().zip(w.get(1)).is_some_and(|(a, b)| a.1 < b.1))
    {
        return false;
    }

    let lowered: Vec<String> = labels.iter().map(|s| s.to_lowercase()).collect();
    lowered.windows(2).all(|w| w.first().zip(w.get(1)).is_some_and(|(a, b)| a < b))
}

/// 5. Angle encodings (pie / donut charts) (`F5.10`).
fn check_angle_encoding(spec: &GraphSpec) -> Option<ChartWarning> {
    if spec.kind != GraphKind::PartsOfWhole {
        return None;
    }
    let uses_angle = if spec.series.is_empty() {
        true
    } else {
        spec.series
            .iter()
            .any(|s| matches!(s.gdo, GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Pie | PartsOfWholeLayout::Donut, .. }))
    };
    if !uses_angle {
        return None;
    }
    Some(ChartWarning::advisory(
        ADVISORY_ANGLE_ENCODING,
        "Pie and donut charts encode proportions as angles",
        "Consider a bar chart when comparing categories with each other for higher reading accuracy.",
    ))
}

/// 6. Diverging colour map on one-sided data (`F4.13`, `F5.10`).
fn check_one_sided_diverging(spec: &GraphSpec, doc: &ProjectDocument) -> Option<ChartWarning> {
    let is_heatmap = matches!(spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap));
    if !is_heatmap && spec.kind != GraphKind::MultipleVariables {
        return None;
    }
    let mv = spec.multivariate.as_ref()?;
    let ColorChannelMapping::Continuous { column, ramp, center, .. } = &mv.color else {
        return None;
    };
    let ColorRamp::Named { id, .. } = ramp else {
        return None;
    };
    if id.kind() != ColormapKind::Diverging {
        return None;
    }

    let ds = resolve_data_sheet_or_upstream(doc, &spec.primary_source_sheet_id)?;
    let center = center.filter(|c| c.is_finite()).unwrap_or(0.0);
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;

    match &ds.archetype {
        TableArchetype::MultipleVariables(table) => {
            if is_heatmap {
                for var in &table.variables {
                    for cell in &var.cells {
                        if let Some(v) = cell.active_number()
                            && v.is_finite()
                        {
                            min_v = min_v.min(v);
                            max_v = max_v.max(v);
                        }
                    }
                }
            } else if let Some(var) = table.variables.get(*column) {
                for cell in &var.cells {
                    if let Some(v) = cell.active_number()
                        && v.is_finite()
                    {
                        min_v = min_v.min(v);
                        max_v = max_v.max(v);
                    }
                }
            }
        }
        TableArchetype::Grouped(grp) if is_heatmap => {
            for col in &grp.data_sets {
                for row in &col.cells {
                    for cell in row {
                        if let Some(v) = cell.active_number()
                            && v.is_finite()
                        {
                            min_v = min_v.min(v);
                            max_v = max_v.max(v);
                        }
                    }
                }
            }
        }
        TableArchetype::Column(col_tbl) if is_heatmap => {
            for col in &col_tbl.data_sets {
                for row in &col.cells {
                    for cell in row {
                        if let Some(v) = cell.active_number()
                            && v.is_finite()
                        {
                            min_v = min_v.min(v);
                            max_v = max_v.max(v);
                        }
                    }
                }
            }
        }
        _ => return None,
    }

    if !min_v.is_finite() || !max_v.is_finite() {
        return None;
    }
    if min_v >= center || max_v <= center {
        return Some(ChartWarning::advisory(
            ADVISORY_ONE_SIDED_DIVERGING,
            format!("Diverging colour map '{}' is applied to one-sided data ([{min_v:.3}, {max_v:.3}])", id.label()),
            "Switch to a perceptually uniform sequential colour map (such as Viridis, Cividis, or Batlow).",
        ));
    }
    None
}

/// 7. Box plot with any group `n < 5` (Krzywinski & Altman, 2014).
fn check_small_n_boxplot(spec: &GraphSpec, doc: &ProjectDocument) -> Option<ChartWarning> {
    let ds = resolve_data_sheet_or_upstream(doc, &spec.primary_source_sheet_id)?;
    let mut small_groups: Vec<(String, usize)> = Vec::new();

    match (spec.kind, &ds.archetype) {
        (GraphKind::Column, TableArchetype::Column(table)) => {
            if !matches!(table.subcolumn_mode, curvebook_doc::SubcolumnMode::Single | curvebook_doc::SubcolumnMode::RawReplicates(_)) {
                return None;
            }
            for s in &spec.series {
                if !matches!(s.gdo, GraphicalDataObject::BoxAndWhisker { .. }) {
                    continue;
                }
                if let Some(col) = table.data_sets.get(s.data_set_index) {
                    let n = col.cells.iter().flat_map(|row| row.iter()).filter(|c| c.active_number().is_some_and(f64::is_finite)).count();
                    if (1..5).contains(&n) {
                        let name = s.legend_label.clone().unwrap_or_else(|| col.title.clone());
                        small_groups.push((name, n));
                    }
                }
            }
        }
        (GraphKind::Grouped, TableArchetype::Grouped(table)) => {
            if !matches!(table.subcolumn_mode, curvebook_doc::SubcolumnMode::Single | curvebook_doc::SubcolumnMode::RawReplicates(_)) {
                return None;
            }
            for s in &spec.series {
                if !matches!(s.gdo, GraphicalDataObject::BoxAndWhisker { .. }) {
                    continue;
                }
                if let Some(col) = table.data_sets.get(s.data_set_index) {
                    for (r_idx, row) in col.cells.iter().enumerate() {
                        let n = row.iter().filter(|c| c.active_number().is_some_and(f64::is_finite)).count();
                        if (1..5).contains(&n) {
                            let row_lbl = table.row_titles.get(r_idx).cloned().unwrap_or_else(|| format!("Row {}", r_idx + 1));
                            small_groups.push((format!("{}/{row_lbl}", col.title), n));
                        }
                    }
                }
            }
        }
        (GraphKind::MultipleVariables, TableArchetype::MultipleVariables(table)) => {
            let mv = spec.multivariate.as_ref()?;
            let MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BoxAndWhisker { .. }, .. } = &mv.plot_mode else {
                return None;
            };
            let (Some(x_var), Some(y_var)) = (table.variables.get(mv.x_column), table.variables.get(mv.y_column)) else {
                return None;
            };
            let mut counts: HashMap<String, usize> = HashMap::new();
            for (xc, yc) in x_var.cells.iter().zip(y_var.cells.iter()) {
                if let Some(lbl) = xc.active_text()
                    && !lbl.trim().is_empty()
                    && yc.active_number().is_some_and(f64::is_finite)
                {
                    *counts.entry(lbl.trim().to_owned()).or_insert(0) += 1;
                }
            }
            for (name, n) in counts {
                if (1..5).contains(&n) {
                    small_groups.push((name, n));
                }
            }
        }
        _ => return None,
    }

    if small_groups.is_empty() {
        return None;
    }
    let min_n = small_groups.iter().map(|(_, n)| *n).min().unwrap_or(1);
    Some(ChartWarning::advisory(
        ADVISORY_SMALL_N_BOXPLOT,
        format!("Box plot has {} group(s) with n < 5 (smallest n = {min_n}; Krzywinski & Altman, 2014)", small_groups.len()),
        "Plot individual observations (dot plot or beeswarm) instead of quartiles when group n < 5.",
    ))
}

/// 8. Bar chart on a log/nonlinear or broken value axis (`F4.4`, `F5.10`).
fn check_bar_nonlinear_or_broken_axis(spec: &GraphSpec) -> Option<ChartWarning> {
    let has_bar = match spec.kind {
        GraphKind::Contingency | GraphKind::Histogram => true,
        GraphKind::MultipleVariables => spec.multivariate.as_ref().is_some_and(|mv| {
            matches!(mv.plot_mode, MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BarWithReplicates { .. }, .. })
        }),
        GraphKind::Column | GraphKind::Grouped | GraphKind::Xy => {
            spec.series.iter().any(|s| s.show_raw_data && matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }))
        }
        GraphKind::Survival | GraphKind::PartsOfWhole | GraphKind::Diagnostic(_) => false,
    };
    if !has_bar {
        return None;
    }

    let axis_is_nonlinear_or_broken = |axis: &AxisSpec| -> (bool, bool) {
        let broken = axis.segments.len() > 1;
        let nonlinear = axis.segments.iter().any(|seg| seg.scale != AxisScale::Linear);
        (nonlinear, broken)
    };

    let primary_value_axis = match spec.orientation {
        CartesianOrientation::Vertical => &spec.y_axis,
        CartesianOrientation::Horizontal => &spec.x_axis,
    };
    let (mut nonlinear, mut broken) = axis_is_nonlinear_or_broken(primary_value_axis);
    if matches!(spec.orientation, CartesianOrientation::Vertical)
        && let Some(y2) = &spec.y2_axis
        && spec.series.iter().any(|s| s.bind_to_right_y2 && matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }))
    {
        let (nl2, br2) = axis_is_nonlinear_or_broken(y2);
        nonlinear |= nl2;
        broken |= br2;
    }

    if !nonlinear && !broken {
        return None;
    }
    let detail = match (nonlinear, broken) {
        (true, true) => "nonlinear and broken",
        (true, false) => "nonlinear (log/transformed)",
        (false, true) => "broken",
        (false, false) => return None,
    };
    Some(ChartWarning::advisory(
        ADVISORY_BAR_NONLINEAR_OR_BROKEN_AXIS,
        format!("Bar chart uses a {detail} value axis, distorting visual bar-length ratios"),
        "Use a linear, unbroken value axis for bars or switch to markers/dot plots.",
    ))
}

/// 9. Magnitude bar or filled-area plot whose axis hides its quantity baseline (`0` for amounts,
///    `1` for declared ratios) or uses a log axis without ratio semantics (`R38.10`, `VPD4`).
fn check_hidden_bar_baseline(spec: &GraphSpec, doc: &ProjectDocument) -> Option<ChartWarning> {
    let is_bar_or_area = |s: &curvebook_doc::SeriesSpec| {
        s.show_raw_data
            && matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::ScatterAndLine { area_fill: Some(_), .. })
    };
    let primary_declared_ratio = crate::xy::sheet_declares_ratio(doc, &spec.primary_source_sheet_id);

    let (check_primary, check_y2, has_area) = match spec.kind {
        GraphKind::Contingency | GraphKind::Histogram => (true, false, false),
        GraphKind::MultipleVariables => {
            let is_mv_bar = spec.multivariate.as_ref().is_some_and(|mv| {
                matches!(mv.plot_mode, MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BarWithReplicates { .. }, .. })
            });
            (is_mv_bar, false, false)
        }
        GraphKind::Column | GraphKind::Grouped | GraphKind::Xy => {
            let prim = spec.series.iter().any(|s| !s.bind_to_right_y2 && is_bar_or_area(s));
            let y2 = matches!(spec.orientation, CartesianOrientation::Vertical)
                && spec.y2_axis.is_some()
                && spec.series.iter().any(|s| s.bind_to_right_y2 && is_bar_or_area(s));
            let area = spec.series.iter().any(|s| s.show_raw_data && matches!(s.gdo, GraphicalDataObject::ScatterAndLine { area_fill: Some(_), .. }));
            (prim, y2, area)
        }
        GraphKind::Survival | GraphKind::PartsOfWhole | GraphKind::Diagnostic(_) => (false, false, false),
    };
    if !check_primary && !check_y2 {
        return None;
    }

    let axis_baseline_issue = |axis: &AxisSpec, declared_ratio: bool| -> Option<(f64, bool)> {
        if axis.segments.is_empty() {
            return None;
        }
        let anchor = if declared_ratio { 1.0 } else { 0.0 };
        let is_log = axis.segments.iter().any(|seg| crate::xy::is_log_like(seg.scale));
        if is_log {
            if !declared_ratio {
                return Some((0.0, true));
            }
            let hides_one = axis
                .segments
                .iter()
                .all(|seg| seg.min.is_some_and(|lo| lo.is_finite() && lo > 1.0) || seg.max.is_some_and(|hi| hi.is_finite() && hi < 1.0));
            return hides_one.then_some((1.0, false));
        }
        let hides_anchor = axis
            .segments
            .iter()
            .all(|seg| seg.min.is_some_and(|lo| lo.is_finite() && lo > anchor) || seg.max.is_some_and(|hi| hi.is_finite() && hi < anchor));
        hides_anchor.then_some((anchor, false))
    };

    let primary_axis = match spec.orientation {
        CartesianOrientation::Vertical => &spec.y_axis,
        CartesianOrientation::Horizontal => &spec.x_axis,
    };
    let prim_ratio = match spec.kind {
        GraphKind::Xy => {
            spec.series.iter().filter(|s| !s.bind_to_right_y2 && is_bar_or_area(s)).all(|s| crate::xy::sheet_declares_ratio(doc, &s.source_sheet_id))
        }
        _ => primary_declared_ratio,
    };
    let issue = if check_primary { axis_baseline_issue(primary_axis, prim_ratio) } else { None }.or_else(|| {
        if !check_y2 {
            return None;
        }
        let y2 = spec.y2_axis.as_ref()?;
        let y2_ratio =
            spec.series.iter().filter(|s| s.bind_to_right_y2 && is_bar_or_area(s)).all(|s| crate::xy::sheet_declares_ratio(doc, &s.source_sheet_id));
        axis_baseline_issue(y2, y2_ratio)
    });

    let (baseline, log_without_ratio) = issue?;
    let subject = if has_area { "Magnitude bar/area plot" } else { "Magnitude bar chart" };
    if log_without_ratio {
        return Some(ChartWarning::advisory(
            ADVISORY_HIDDEN_BAR_BASELINE,
            format!("{subject} uses a logarithmic axis without declared ratio semantics, hiding baseline 0"),
            "Use individual dot or strip plots for log-scale amounts, declare a fold-change/reference ratio basis (baseline 1), or use a linear axis starting at 0.",
        ));
    }
    let baseline_label = if baseline == 1.0 { "1 (ratio baseline)" } else { "0" };
    Some(ChartWarning::advisory(
        ADVISORY_HIDDEN_BAR_BASELINE,
        format!("{subject} manual axis range hides baseline {baseline_label}; the chosen axis limits are preserved"),
        format!("Include baseline {baseline_label} for length comparisons, or switch to dot/strip plots to display values on the truncated range."),
    ))
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};

    use super::check_overplotting;
    use crate::compile_graph;

    #[test]
    fn issue_cb920_overplotting_ignores_non_finite_and_huge_coordinates() {
        let mut doc = ProjectDocument::default();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 40).expect("xy");
        for r in 0..40 {
            xy.x_cells[r][0] = Cell::number(5.0 + (r as f64) * 0.001);
            xy.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64) * 0.001);
        }
        let ds = DataSheet::new(SheetId::new("d"), "D", TableArchetype::Xy(xy)).expect("ds");
        let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g"), &ds).expect("graph");
        doc.add_data_sheet(ds).expect("add");
        doc.add_graph_sheet(graph.clone()).expect("add");
        let mut scene = compile_graph(&graph, &doc).expect("compile");
        assert!(scene.plotted_points.len() >= 30);
        for (i, v) in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1e300, -1e300].into_iter().enumerate() {
            if let Some(p) = scene.plotted_points.get_mut(i) {
                p.center_pt.x = v;
            }
        }
        // Must not panic (i32 overflow in neighbour-cell lookup) on non-finite or saturating coordinates.
        let _ = check_overplotting(&graph.spec, &scene);
    }
}
