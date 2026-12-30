//! `graph.formatSelectedPoints` command handler and per-point style patch helpers.

use curvebook_doc::{ErrorCode, PointStyleOverride};
use curvebook_palette::{MarkerFillMode, MarkerShape, Rgba8};
use serde_json::{Value, json};

use super::super::annotation_patch::{parse_marker_fill_mode, parse_marker_shape};
use super::super::helpers::parse_rgba8;
use super::super::params::GraphFormatSelectedPointsParams;
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input_ptr, parse_sheet_id, require_graph_sheet, require_graph_sheet_mut, validate_point_override_in_bounds};
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Copy, Default)]
enum OptionalPatch<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

#[derive(Debug, Clone, Default)]
struct PointStylePatch {
    color: OptionalPatch<Rgba8>,
    symbol: OptionalPatch<MarkerShape>,
    size_pt: OptionalPatch<f64>,
    border_width_pt: OptionalPatch<f64>,
    fill_color: OptionalPatch<Rgba8>,
    fill_mode: OptionalPatch<MarkerFillMode>,
    hidden: Option<bool>,
}

impl PointStylePatch {
    fn has_any_change(&self) -> bool {
        !matches!(self.color, OptionalPatch::Keep)
            || !matches!(self.symbol, OptionalPatch::Keep)
            || !matches!(self.size_pt, OptionalPatch::Keep)
            || !matches!(self.border_width_pt, OptionalPatch::Keep)
            || !matches!(self.fill_color, OptionalPatch::Keep)
            || !matches!(self.fill_mode, OptionalPatch::Keep)
            || self.hidden.is_some()
    }
}

fn parse_present_patch<T, R>(val: Option<&Option<T>>, parser: fn(&T) -> Result<R, EngineError>) -> Result<OptionalPatch<R>, EngineError> {
    match val {
        None => Ok(OptionalPatch::Keep),
        Some(None) => Ok(OptionalPatch::Clear),
        Some(Some(v)) => Ok(OptionalPatch::Set(parser(v)?)),
    }
}

fn parse_positive_f64(val: &f64) -> Result<f64, EngineError> {
    let v = *val;
    if !v.is_finite() || v <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("point `size_pt` must be finite and > 0 (got {v})")));
    }
    Ok(v)
}

fn parse_non_negative_f64(val: &f64) -> Result<f64, EngineError> {
    let v = *val;
    if !v.is_finite() || v < 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("point `border_width_pt` must be finite and >= 0 (got {v})")));
    }
    Ok(v)
}

fn parse_marker_shape_str(s: &str) -> Result<MarkerShape, EngineError> {
    parse_marker_shape(&Value::String(s.to_owned()))
}

fn parse_marker_fill_mode_str(s: &str) -> Result<MarkerFillMode, EngineError> {
    parse_marker_fill_mode(&Value::String(s.to_owned()))
}

fn parse_point_style_patch_fields(
    color: Option<&Option<Value>>,
    symbol: Option<&Option<String>>,
    size_pt: Option<&Option<f64>>,
    border_width_pt: Option<&Option<f64>>,
    fill_color: Option<&Option<Value>>,
    fill_mode: Option<&Option<String>>,
    hidden: Option<bool>,
) -> Result<PointStylePatch, EngineError> {
    Ok(PointStylePatch {
        color: parse_present_patch(color, parse_rgba8)?,
        symbol: parse_present_patch(symbol, |s| parse_marker_shape_str(s))?,
        size_pt: parse_present_patch(size_pt, parse_positive_f64)?,
        border_width_pt: parse_present_patch(border_width_pt, parse_non_negative_f64)?,
        fill_color: parse_present_patch(fill_color, parse_rgba8)?,
        fill_mode: parse_present_patch(fill_mode, |s| parse_marker_fill_mode_str(s))?,
        hidden,
    })
}

fn apply_optional_patch<T>(slot: &mut Option<T>, patch: &OptionalPatch<T>)
where
    T: Clone,
{
    match patch {
        OptionalPatch::Keep => {}
        OptionalPatch::Clear => *slot = None,
        OptionalPatch::Set(v) => *slot = Some(v.clone()),
    }
}

fn apply_point_style_patch(ov: &mut PointStyleOverride, patch: &PointStylePatch) {
    apply_optional_patch(&mut ov.color, &patch.color);
    apply_optional_patch(&mut ov.symbol, &patch.symbol);
    apply_optional_patch(&mut ov.size_pt, &patch.size_pt);
    apply_optional_patch(&mut ov.border_width_pt, &patch.border_width_pt);
    apply_optional_patch(&mut ov.fill_color, &patch.fill_color);
    apply_optional_patch(&mut ov.fill_mode, &patch.fill_mode);
    if let Some(hidden) = patch.hidden {
        ov.hidden = hidden;
    }
}

fn is_empty_point_override(ov: &PointStyleOverride) -> bool {
    ov.color.is_none()
        && ov.symbol.is_none()
        && ov.size_pt.is_none()
        && ov.border_width_pt.is_none()
        && ov.fill_color.is_none()
        && ov.fill_mode.is_none()
        && !ov.hidden
}

type ParsedOverrideEntry = (usize, usize, Option<usize>, PointStylePatch);

fn parse_override_entries(params: &GraphFormatSelectedPointsParams) -> Result<Vec<ParsedOverrideEntry>, EngineError> {
    let shared = parse_point_style_patch_fields(
        params.color.as_ref(),
        params.symbol.as_ref(),
        params.size_pt.as_ref(),
        params.border_width_pt.as_ref(),
        params.fill_color.as_ref(),
        params.fill_mode.as_ref(),
        params.hidden,
    )?;
    let mut entries = Vec::new();
    if let Some(ref overrides) = params.overrides {
        for item in overrides {
            let patch = parse_point_style_patch_fields(
                item.color.as_ref().or(params.color.as_ref()),
                item.symbol.as_ref().or(params.symbol.as_ref()),
                item.size_pt.as_ref().or(params.size_pt.as_ref()),
                item.border_width_pt.as_ref().or(params.border_width_pt.as_ref()),
                item.fill_color.as_ref().or(params.fill_color.as_ref()),
                item.fill_mode.as_ref().or(params.fill_mode.as_ref()),
                item.hidden.or(params.hidden),
            )?;
            entries.push((item.series_index, item.point_index, item.subcol, patch));
        }
    }
    if let Some(ref points) = params.points {
        for item in points {
            entries.push((item.series_index, item.point_index, item.subcol, shared.clone()));
        }
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointFormatMode {
    Merge,
    Replace,
    Clear,
}

impl PointFormatMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Replace => "replace",
            Self::Clear => "clear",
        }
    }

    fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw {
            "merge" => Ok(Self::Merge),
            "replace" => Ok(Self::Replace),
            "clear" => Ok(Self::Clear),
            other => Err(bad_input_ptr(
                "/mode",
                format!("invalid `mode` `{other}` for graph.formatSelectedPoints (expected `merge`, `replace`, or `clear`)"),
            )),
        }
    }
}

pub(crate) fn exec_graph_format_selected_points(ctx: &mut Ctx<'_>, params: GraphFormatSelectedPointsParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;

    let mode = match params.mode.as_deref() {
        Some(m) => {
            let parsed = PointFormatMode::parse(m)?;
            if params.clear == Some(true) && parsed != PointFormatMode::Clear {
                return Err(bad_input_ptr("/clear", "`clear: true` conflicts with `mode` (expected `mode: \"clear\"` or omit `mode`)")
                    .with_remediation("Remove `clear: true` when using `mode: \"merge\"` or `mode: \"replace\"`, or set `mode: \"clear\"`."));
            }
            if params.clear == Some(false) && parsed == PointFormatMode::Clear {
                return Err(bad_input_ptr("/clear", "`clear: false` conflicts with `mode: \"clear\"`")
                    .with_remediation("Remove `clear: false` or choose `mode: \"merge\"` / `mode: \"replace\"`."));
            }
            parsed
        }
        None if params.clear == Some(true) => PointFormatMode::Clear,
        None => PointFormatMode::Merge,
    };

    if mode == PointFormatMode::Clear {
        for (present, ptr, name) in [
            (params.color.is_some(), "/color", "color"),
            (params.symbol.is_some(), "/symbol", "symbol"),
            (params.size_pt.is_some(), "/size_pt", "size_pt"),
            (params.border_width_pt.is_some(), "/border_width_pt", "border_width_pt"),
            (params.fill_color.is_some(), "/fill_color", "fill_color"),
            (params.fill_mode.is_some(), "/fill_mode", "fill_mode"),
            (params.hidden.is_some(), "/hidden", "hidden"),
        ] {
            if present {
                return Err(bad_input_ptr(ptr, format!("style attribute `{name}` cannot be supplied with `mode: \"clear\"`")));
            }
        }
        if let Some(ref overrides) = params.overrides {
            for (idx, item) in overrides.iter().enumerate() {
                for (present, field) in [
                    (item.color.is_some(), "color"),
                    (item.symbol.is_some(), "symbol"),
                    (item.size_pt.is_some(), "size_pt"),
                    (item.border_width_pt.is_some(), "border_width_pt"),
                    (item.fill_color.is_some(), "fill_color"),
                    (item.fill_mode.is_some(), "fill_mode"),
                    (item.hidden.is_some(), "hidden"),
                ] {
                    if present {
                        return Err(bad_input_ptr(
                            &format!("/overrides/{idx}/{field}"),
                            format!("style attribute `{field}` cannot be supplied with `mode: \"clear\"`"),
                        ));
                    }
                }
            }
        }
    }

    let entries = parse_override_entries(&params)?;
    if mode != PointFormatMode::Clear && entries.is_empty() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "graph.formatSelectedPoints requires non-empty `overrides` or `points` unless `mode` is `clear`",
        ));
    }
    if mode != PointFormatMode::Clear && entries.iter().all(|(_, _, _, p)| !p.has_any_change()) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "graph.formatSelectedPoints requires at least one style attribute (`color`, `symbol`, `size_pt`, `border_width_pt`, `fill_color`, `fill_mode`, or `hidden`)",
        ));
    }
    if mode != PointFormatMode::Clear {
        let doc = ctx.session.document();
        let current_spec = &require_graph_sheet(doc, &id)?.spec;
        for (series_index, point_index, subcol, _) in &entries {
            validate_point_override_in_bounds(doc, current_spec, *series_index, *point_index, *subcol)?;
        }
    }

    let graph = require_graph_sheet_mut(&mut ctx.session.doc, &id)?;
    match mode {
        PointFormatMode::Clear => {
            if entries.is_empty() {
                graph.spec.point_overrides.clear();
            } else {
                graph.spec.point_overrides.retain(|existing| {
                    !entries
                        .iter()
                        .any(|(s, p, sc, _)| existing.series_index == *s && existing.point_index == *p && (sc.is_none() || existing.subcol == *sc))
                });
            }
        }
        PointFormatMode::Merge | PointFormatMode::Replace => {
            if mode == PointFormatMode::Replace {
                graph.spec.point_overrides.clear();
            }
            for (series_index, point_index, subcol, patch) in entries {
                if let Some(existing) = graph
                    .spec
                    .point_overrides
                    .iter_mut()
                    .find(|ov| ov.series_index == series_index && ov.point_index == point_index && ov.subcol == subcol)
                {
                    apply_point_style_patch(existing, &patch);
                } else {
                    let mut ov = PointStyleOverride { series_index, point_index, subcol, ..PointStyleOverride::default() };
                    apply_point_style_patch(&mut ov, &patch);
                    graph.spec.point_overrides.push(ov);
                }
            }
        }
    }

    graph.spec.point_overrides.retain(|ov| !is_empty_point_override(ov));
    graph.spec.point_overrides.sort_by_key(|ov| (ov.series_index, ov.point_index, ov.subcol));
    graph.spec.validate()?;
    let override_count = graph.spec.point_overrides.len();

    Ok(CommandOutcome::mutated(
        "graph.formatSelectedPoints",
        format!("updated {override_count} point override(s) on `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "mode": mode.as_str(),
            "override_count": override_count,
            "point_overrides": graph.spec.point_overrides,
        }),
    ))
}
