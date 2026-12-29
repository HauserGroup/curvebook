//! Shared continuous colour-map controls (`ColorScale`, stepped `color_bins`,
//! out-of-range `lowclip`/`highclip` caps, and missing/`nan_color`) used by both
//! the Heatmap and Multivariate Continuous-Colour inspectors (`F4.3`, `F4.13`).

use curvebook_doc::{ColorChannelMapping, ColorScale, GraphSheet, MultivariateGraphEncoding};
use curvebook_math::SafeClamp;
use curvebook_palette::{ColorRamp, ColormapKind, Rgba8};
use egui::Id;

use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use crate::egui_shell::{FrameInspectMeta, ui_kit};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::helpers::{
    StudioCtx, StudioDropdownOption, StudioMenuPatchSpec, StudioSegmentedOption, StudioSwitchPatchSpec, effective_disabled_reason,
    studio_dim_label_with_tooltip, studio_menu_patch_row, studio_segmented_patch_row, studio_switch_patch_row,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::GraphInspectorPopup;

const DEFAULT_LOWCLIP: Rgba8 = Rgba8::rgb(24, 52, 92); // design-token-exempt: figure-paper colormap clip default
const DEFAULT_HIGHCLIP: Rgba8 = Rgba8::rgb(176, 30, 42); // design-token-exempt: figure-paper colormap clip default
const DEFAULT_NAN_COLOR: Rgba8 = Rgba8::rgb(200, 200, 200); // design-token-exempt: figure-paper missing-value fill default

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColormapScaleTag {
    Linear,
    Log10,
    Symlog10,
}

impl From<ColorScale> for ColormapScaleTag {
    fn from(value: ColorScale) -> Self {
        match value {
            ColorScale::Linear => Self::Linear,
            ColorScale::Log10 => Self::Log10,
            ColorScale::Symlog10 { .. } => Self::Symlog10,
        }
    }
}

/// Render `ColorScale`, stepped `color_bins`, `lowclip`/`highclip`, and `nan_color`
/// controls for `enc.color` when it is [`ColorChannelMapping::Continuous`].
/// Returns `true` when `enc` was modified and should be committed via `graph.setSpec`.
pub(super) fn render_continuous_colormap_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    enc: &mut MultivariateGraphEncoding,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) -> bool {
    let ColorChannelMapping::Continuous { ramp, scale, color_bins, lowclip, highclip, nan_color, center, .. } = &mut enc.color else {
        return false;
    };
    let is_diverging = matches!(ramp, ColorRamp::Named { id, .. } if id.kind() == ColormapKind::Diverging);

    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let mut changed = false;

    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.colormap.scale"), tr(locale, "studio.tip.colormap_scale"));
    let scale_opts = [
        StudioSegmentedOption::new("inspector.graph.colormap.scale.linear", tr(locale, "inspector.axes.scale.linear"), ColormapScaleTag::Linear),
        StudioSegmentedOption::new("inspector.graph.colormap.scale.log10", "Log10", ColormapScaleTag::Log10),
        StudioSegmentedOption::new(
            "inspector.graph.colormap.scale.symlog10",
            tr(locale, "inspector.colormap.scale.symlog"),
            ColormapScaleTag::Symlog10,
        ),
    ];
    let cur_tag = ColormapScaleTag::from(*scale);
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &scale_opts,
        Some(cur_tag),
        (Some(tr(locale, "studio.tip.colormap_scale")), None),
        ctx_in.enabled,
        |tag| {
            let next = match tag {
                ColormapScaleTag::Linear => ColorScale::Linear,
                ColormapScaleTag::Log10 => ColorScale::Log10,
                ColormapScaleTag::Symlog10 => match *scale {
                    ColorScale::Symlog10 { linthresh } => ColorScale::Symlog10 { linthresh },
                    _ => {
                        ColorScale::Symlog10 { linthresh: state.graph_inspector.saved_colormap_symlog_linthresh.get(&gs.id).copied().unwrap_or(1.0) }
                    }
                },
            };
            if *scale != next {
                if let ColorScale::Symlog10 { linthresh } = *scale {
                    state.graph_inspector.saved_colormap_symlog_linthresh.insert(gs.id.clone(), linthresh);
                }
                *scale = next;
                changed = true;
            }
        },
    );

    if let ColorScale::Symlog10 { linthresh } = *scale {
        ui.add_space(gap);
        let symlog_lbl = tr(locale, "inspector.axes.symlog_linthresh");
        let cfg = ScrubUnitFieldConfig {
            command_id: Some("graph.setSpec"),
            step_per_pt: (linthresh.abs() * 0.05).clamp_or_lo(1e-12, 0.5),
            decimals: 3,
            enabled: ctx_in.enabled,
            disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
            allow_unit_switch: false,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("inspector.graph.colormap.symlog_linthresh", symlog_lbl, 1e-12, 1e6)
        };
        let out = render_scrub_unit_field(ui, linthresh, &mut state.graph_inspector.colormap_linthresh_spinner, cfg, tokens, meta);
        if ctx_in.enabled {
            let _ = ui_kit::show_domain_tooltip(
                &out.response,
                tokens,
                symlog_lbl,
                false,
                ui_kit::TooltipSpec::new(symlog_lbl).with_summary(tr(locale, "tooltip.studio.axes.symlog_linthresh")),
            );
        }
        if let Some(next_val) = out
            .committed_value
            .filter(|v| v.is_finite() && *v > 0.0 && (*v - linthresh).abs() > (linthresh.abs().max(v.abs()) * 1e-12).max(f64::MIN_POSITIVE))
        {
            *scale = ColorScale::Symlog10 { linthresh: next_val };
            changed = true;
        }
    }

    ui.add_space(gap);
    let cont_lbl = tr(locale, "inspector.colormap.bins_continuous");
    let cur_bins_lbl = match *color_bins {
        None => cont_lbl.to_owned(),
        Some(n) => format!("{n} {}", tr(locale, "inspector.colormap.bands_suffix")),
    };
    let opt_5 = format!("5 {}", tr(locale, "inspector.colormap.bands_suffix"));
    let opt_7 = format!("7 {}", tr(locale, "inspector.colormap.bands_suffix"));
    let opt_9 = format!("9 {}", tr(locale, "inspector.colormap.bands_suffix"));
    let opt_11 = format!("11 {}", tr(locale, "inspector.colormap.bands_suffix"));
    let bin_opts = [
        StudioDropdownOption::new("inspector.graph.colormap.bins.continuous", cont_lbl, color_bins.is_none(), None),
        StudioDropdownOption::new("inspector.graph.colormap.bins.5", &opt_5, *color_bins == Some(5), Some(5u8)),
        StudioDropdownOption::new("inspector.graph.colormap.bins.7", &opt_7, *color_bins == Some(7), Some(7u8)),
        StudioDropdownOption::new("inspector.graph.colormap.bins.9", &opt_9, *color_bins == Some(9), Some(9u8)),
        StudioDropdownOption::new("inspector.graph.colormap.bins.11", &opt_11, *color_bins == Some(11), Some(11u8)),
    ];
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::ColormapBins,
            widget_id: "inspector.graph.colormap.bins",
            label: tr(locale, "inspector.colormap.bins"),
            value_text: &cur_bins_lbl,
            is_mixed: false,
            tooltip: tr(locale, "studio.tip.colormap_bins"),
            swatch: None,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSpec"),
            popup_id: Id::unique(("inspector_graph_colormap_bins_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.colormap.bins",
            popup_title: tr(locale, "inspector.colormap.bins"),
        },
        &bin_opts,
        None,
        |picked| {
            if *color_bins != picked {
                *color_bins = picked;
                changed = true;
            }
        },
    );

    ui.add_space(gap);
    let has_clips = lowclip.is_some() || highclip.is_some();
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.colormap.clip_caps", tr(locale, "inspector.colormap.clip_caps"), has_clips, ctx_in.enabled)
            .with_tooltip(tr(locale, "studio.tip.colormap_clip_caps")),
        |next| {
            if next {
                if let Some((saved_lo, saved_hi)) = state.graph_inspector.saved_colormap_clips.get(&gs.id).copied()
                    && (saved_lo.is_some() || saved_hi.is_some())
                {
                    *lowclip = saved_lo;
                    *highclip = saved_hi;
                } else {
                    if lowclip.is_none() {
                        *lowclip = Some(DEFAULT_LOWCLIP);
                    }
                    if highclip.is_none() {
                        *highclip = Some(DEFAULT_HIGHCLIP);
                    }
                }
            } else {
                if lowclip.is_some() || highclip.is_some() {
                    state.graph_inspector.saved_colormap_clips.insert(gs.id.clone(), (*lowclip, *highclip));
                }
                *lowclip = None;
                *highclip = None;
            }
            changed = true;
        },
    );

    let has_nan = nan_color.is_some();
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.colormap.nan_color", tr(locale, "inspector.colormap.nan_color"), has_nan, ctx_in.enabled)
            .with_tooltip(tr(locale, "studio.tip.colormap_nan_color")),
        |next| {
            if next {
                *nan_color = Some(state.graph_inspector.saved_colormap_nan_color.get(&gs.id).copied().unwrap_or(DEFAULT_NAN_COLOR));
            } else {
                if let Some(prev) = *nan_color {
                    state.graph_inspector.saved_colormap_nan_color.insert(gs.id.clone(), prev);
                }
                *nan_color = None;
            }
            changed = true;
        },
    );

    if is_diverging {
        ui.add_space(gap);
        let center_enabled = center.is_some();
        studio_switch_patch_row(
            ui,
            tokens,
            meta,
            &StudioSwitchPatchSpec::new(
                "inspector.graph.colormap.center_enabled",
                tr(locale, "inspector.colormap.center_switch"),
                center_enabled,
                ctx_in.enabled,
            )
            .with_tooltip(tr(locale, "studio.tip.colormap_center")),
            |next| {
                if next {
                    *center = Some(state.graph_inspector.saved_colormap_center.get(&gs.id).copied().unwrap_or(0.0));
                } else {
                    if let Some(prev) = *center {
                        state.graph_inspector.saved_colormap_center.insert(gs.id.clone(), prev);
                    }
                    *center = None;
                }
                changed = true;
            },
        );
        if let Some(c_val) = *center {
            ui.add_space(gap);
            let cfg = ScrubUnitFieldConfig {
                command_id: Some("graph.setSpec"),
                step_per_pt: 0.5,
                decimals: 3,
                enabled: ctx_in.enabled,
                disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
                allow_unit_switch: false,
                z_layer: ZLayer::Workspace,
                ..ScrubUnitFieldConfig::new("inspector.graph.colormap.center", tr(locale, "inspector.colormap.center"), -1e6, 1e6)
            };
            let out = render_scrub_unit_field(ui, c_val, &mut state.graph_inspector.colormap_center_spinner, cfg, tokens, meta);
            if let Some(next_val) = out.committed_value.filter(|v| v.is_finite() && (*v - c_val).abs() > 1e-12) {
                *center = Some(next_val);
                changed = true;
            }
        }
    }

    changed
}

fn scan_heatmap_cell_grid(rows: &[Vec<curvebook_doc::Cell>], record: &mut impl FnMut(f64)) {
    for row in rows {
        for cell in row {
            if !cell.excluded
                && let curvebook_doc::CellValue::Number(v) = cell.value
            {
                record(v);
            }
        }
    }
}

fn scan_heatmap_data_sheet(ds: &curvebook_doc::DataSheet, record: &mut impl FnMut(f64)) {
    use curvebook_doc::{CellValue, TableArchetype, VariableRole};

    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            for var in &mv.variables {
                if matches!(var.role, VariableRole::Continuous | VariableRole::Calculated) {
                    for cell in &var.cells {
                        if !cell.excluded
                            && let CellValue::Number(v) = cell.value
                        {
                            record(v);
                        }
                    }
                }
            }
        }
        TableArchetype::Xy(xy) => xy.data_sets.iter().for_each(|c| scan_heatmap_cell_grid(&c.cells, record)),
        TableArchetype::Column(tbl) => tbl.data_sets.iter().for_each(|c| scan_heatmap_cell_grid(&c.cells, record)),
        TableArchetype::Grouped(grp) => grp.data_sets.iter().for_each(|c| scan_heatmap_cell_grid(&c.cells, record)),
        TableArchetype::Contingency(cont) => cont.data_sets.iter().for_each(|c| scan_heatmap_cell_grid(&c.cells, record)),
        TableArchetype::Nested(nest) => nest.groups.iter().for_each(|g| scan_heatmap_cell_grid(&g.cells, record)),
        TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) => {}
    }
}

/// Compute the drawn continuous heatmap color domain `(lo, hi)` matching `compile_heatmap` (`CB-1807`),
/// so turning off "Auto bounds" seeds from the actual rendered value range instead of `-1..1`.
pub(super) fn compute_drawn_heatmap_range(doc: &curvebook_doc::ProjectDocument, gs: &GraphSheet) -> (f64, f64) {
    use curvebook_doc::{AnalysisKind, ColorScale, FigureStyleProfile, MultivariateSpec, ResultCell, ResultTabKind};
    use curvebook_palette::{ColorRamp, ColormapId};

    let (scale, explicit_ramp, explicit_center) = match gs.spec.multivariate.as_ref().map(|m| &m.color) {
        Some(ColorChannelMapping::Continuous { scale, ramp, center, .. }) => (*scale, Some(ramp.clone()), *center),
        _ => (ColorScale::Linear, None, None),
    };
    let positive_only = matches!(scale, ColorScale::Log10);

    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut record = |v: f64| {
        if v.is_finite() && (!positive_only || v > 0.0) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    };

    let mut extracted_corr = false;
    if let Some(res) = doc.result_sheet(&gs.spec.primary_source_sheet_id)
        && matches!(res.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. }))
        && res.has_displayable_output()
        && let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary)
    {
        for row in &tab.rows {
            for cell in row.iter().skip(1) {
                if let ResultCell::Number { value: v, .. } = *cell {
                    record(v);
                }
            }
        }
        extracted_corr = true;
    }

    if !extracted_corr && let Some(ds) = doc.resolve_source_data_sheet(&gs.spec.primary_source_sheet_id) {
        scan_heatmap_data_sheet(ds, &mut record);
    }

    let fallback = if positive_only { (1.0, 100.0) } else { (0.0, 1.0) };
    let (mut min_v, mut max_v) = if lo.is_finite() && hi.is_finite() {
        if hi > lo {
            (lo, hi)
        } else if positive_only {
            (lo * 0.5, hi * 2.0)
        } else {
            (lo - 1.0, hi + 1.0)
        }
    } else {
        fallback
    };

    let is_diverging = match &explicit_ramp {
        Some(ColorRamp::Named { id, .. }) => ColormapId::DIVERGING.contains(id),
        Some(ColorRamp::Custom { .. }) => false,
        None => min_v < 0.0 && max_v > 0.0,
    };
    let center = explicit_center.or_else(|| {
        (explicit_ramp.is_none() && is_diverging && !matches!(gs.spec.figure_style.profile, FigureStyleProfile::LegacyV1)).then_some(0.0)
    });
    if is_diverging
        && !positive_only
        && let Some(c) = center
        && c.is_finite()
    {
        let half = (min_v - c).abs().max((max_v - c).abs()).max(1e-6);
        min_v = c - half;
        max_v = c + half;
    }

    if min_v.is_finite() && max_v.is_finite() && min_v < max_v { (min_v, max_v) } else { fallback }
}
