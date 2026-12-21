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
                    _ => ColorScale::Symlog10 { linthresh: 1.0 },
                },
            };
            if *scale != next {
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
                if lowclip.is_none() {
                    *lowclip = Some(DEFAULT_LOWCLIP);
                }
                if highclip.is_none() {
                    *highclip = Some(DEFAULT_HIGHCLIP);
                }
            } else {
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
            *nan_color = next.then_some(DEFAULT_NAN_COLOR);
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
                tr(locale, "inspector.colormap.center"),
                center_enabled,
                ctx_in.enabled,
            )
            .with_tooltip("Center diverging ramp symmetrically around a reference value (F4.13)."),
            |next| {
                *center = next.then_some(0.0);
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
