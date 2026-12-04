//! Declarative SVG icon registry, bounded subset parser, `vello_cpu` alpha-mask rasterizer,
//! and pixel-snapped `egui::Context` texture cache (`docs/design-language.md` §8, V6.7, V8.2, V8.7).

use std::collections::BTreeMap;
use std::fmt;

use curvebook_math::SafeClamp;
use egui::{Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use kurbo::{
    Affine, Arc as KurboArc, BezPath, Cap, Circle, Ellipse, Join, Point, Rect as KurboRect, RoundedRect, Shape as _, Stroke as KurboStroke, SvgArc,
    Vec2 as KurboVec2,
};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::peniko::Fill as FillRule;
use vello_cpu::{Pixmap, RenderContext, Resources};

/// Maximum accepted SVG source size in bytes (256 KiB).
pub const MAX_SVG_BYTES: usize = 256 * 1024;
/// Maximum XML element nesting depth accepted by [`parse_svg_icon`].
pub const MAX_SVG_DEPTH: usize = 32;
/// Maximum total XML element count accepted by [`parse_svg_icon`].
pub const MAX_SVG_ELEMENTS: usize = 1024;
/// Maximum total `kurbo::PathEl` segments across a single parsed icon.
pub const MAX_PATH_ELEMENTS: usize = 8192;
/// Maximum coordinate magnitude permitted in parsed SVG geometry.
pub const MAX_SVG_COORD: f64 = 1_000_000.0;
/// Minimum non-degenerate `viewBox` width/height in SVG user units.
pub const MIN_VIEWBOX_EXTENT: f64 = 1e-4;
/// Maximum rasterized physical icon dimension in pixels per axis.
pub const MAX_ICON_PX: u16 = 512;
/// Maximum cached per-size icon textures retained in `egui::Context` temporary storage.
const MAX_CACHED_ICON_TEXTURES: usize = 256;

/// Curve fitting tolerance for converting circles, ellipses, and rounded rectangles to `BezPath`
/// in SVG user units.
const SHAPE_TO_PATH_TOLERANCE: f64 = 0.02;

/// Canonical logical-point icon sizes (`docs/design-language.md` V8.1).
pub const ICON_TOOLBAR_PT: f32 = 20.0;
pub const ICON_INLINE_PT: f32 = 16.0;
pub const ICON_TEXT_PT: f32 = 14.0;
pub const ICON_BADGE_PT: f32 = 12.0;

/// Icon weight (`docs/design-language.md` V8.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconWeight {
    /// Outline weight used at rest on actions, badges, rails, and tabs.
    Regular,
    /// Filled weight used strictly for selected/open rails, tabs, and toggles (V8.7).
    Fill,
}

/// Declarative descriptor linking an [`IconId`] to its tracked SVG asset(s) (`V8.2`, `V8.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconSpec {
    pub id: IconId,
    /// Stable snake_case name describing the icon's visual motif.
    pub name: &'static str,
    /// Repository-relative path to the regular-weight SVG source.
    pub regular_asset_path: &'static str,
    /// Embedded regular-weight SVG source.
    pub regular_svg: &'static str,
    /// Optional repository-relative path to the fill-weight SVG source (V8.7).
    pub fill_asset_path: Option<&'static str>,
    /// Optional embedded fill-weight SVG source (V8.7).
    pub fill_svg: Option<&'static str>,
}

macro_rules! define_icon_registry {
    (
        $(
            $variant:ident => ($name:literal, $reg_path:literal, $($fill_path:tt)+)
        ),* $(,)?
    ) => {
        /// Canonical registry IDs for CurveBook's vector UI icon set (`docs/design-language.md` V8.2).
        ///
        /// Variant names describe what each icon depicts rather than the command or surface meaning.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum IconId {
            $($variant,)*
        }

        /// Declarative icon registry table (`V8.2`).
        pub const ICON_REGISTRY: &[IconSpec] = &[
            $(
                IconSpec {
                    id: IconId::$variant,
                    name: $name,
                    regular_asset_path: concat!("assets/ui/icons/", $reg_path),
                    regular_svg: include_str!(concat!("../../../../assets/ui/icons/", $reg_path)),
                    fill_asset_path: define_icon_registry!(@fill_path $($fill_path)+),
                    fill_svg: define_icon_registry!(@fill_svg $($fill_path)+),
                },
            )*
        ];

        impl IconId {
            /// Complete ordered list of all registered icon IDs.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// Look up this icon's declarative [`IconSpec`].
            #[must_use]
            pub const fn spec(self) -> &'static IconSpec {
                let mut idx = 0usize;
                while idx < ICON_REGISTRY.len() {
                    if matches_icon_id(ICON_REGISTRY[idx].id, self) {
                        return &ICON_REGISTRY[idx];
                    }
                    idx += 1;
                }
                &ICON_REGISTRY[0]
            }
        }
    };
    (@fill_path None) => { None };
    (@fill_path Some($p:literal)) => { Some(concat!("assets/ui/icons/", $p)) };
    (@fill_svg None) => { None };
    (@fill_svg Some($p:literal)) => { Some(include_str!(concat!("../../../../assets/ui/icons/", $p))) };
}

const fn matches_icon_id(a: IconId, b: IconId) -> bool {
    (a as usize) == (b as usize)
}

define_icon_registry! {
    ArrowUUpLeft => ("arrow_u_up_left", "base/arrow-u-up-left.svg", None),
    ArrowUUpRight => ("arrow_u_up_right", "base/arrow-u-up-right.svg", None),
    Axes => ("axes", "axes.svg", None),
    BarChart => ("bar_chart", "bar_chart.svg", Some("bar_chart_fill.svg")),
    CaretDoubleLeft => ("caret_double_left", "base/caret-double-left.svg", None),
    CaretDoubleRight => ("caret_double_right", "base/caret-double-right.svg", None),
    CaretLeft => ("caret_left", "base/caret-left.svg", None),
    CaretRight => ("caret_right", "base/caret-right.svg", None),
    ChartDonut => ("chart_donut", "base/chart-donut.svg", None),
    Check => ("check", "base/check.svg", None),
    CheckCircle => ("check_circle", "base/check-circle.svg", Some("base/check-circle-fill.svg")),
    ClipboardText => ("clipboard_text", "base/clipboard-text.svg", None),
    Code => ("code", "base/code.svg", None),
    Copy => ("copy", "base/copy.svg", None),
    CopySimple => ("copy_simple", "base/copy-simple.svg", None),
    Crosshair => ("crosshair", "base/crosshair.svg", Some("base/crosshair-fill.svg")),
    CurveFit => ("curve_fit", "curve_fit.svg", None),
    CurvePlus => ("curve_plus", "analyze.svg", None),
    DotsThree => ("dots_three", "base/dots-three.svg", None),
    DownloadSimple => ("download_simple", "base/download-simple.svg", None),
    Export => ("export", "base/export.svg", None),
    FloppyDisk => ("floppy_disk", "base/floppy-disk.svg", None),
    Folder => ("folder", "base/folder.svg", Some("base/folder-fill.svg")),
    Function => ("function", "base/function.svg", Some("base/function-fill.svg")),
    Funnel => ("funnel", "base/funnel.svg", Some("base/funnel-fill.svg")),
    Gear => ("gear", "base/gear.svg", None),
    GitFork => ("git_fork", "base/git-fork.svg", Some("base/git-fork-fill.svg")),
    InfoCircle => ("info_circle", "base/info.svg", Some("base/info-fill.svg")),
    InfoCircleDoc => ("info_circle_doc", "info_sheet.svg", Some("info_sheet_fill.svg")),
    LayoutMosaic => ("layout_mosaic", "layout_mosaic.svg", Some("layout_mosaic_fill.svg")),
    Link => ("link", "base/link.svg", None),
    LinkBreak => ("link_break", "base/link-break.svg", None),
    ListBullets => ("list_bullets", "base/list-bullets.svg", None),
    ListChecks => ("list_checks", "interpret.svg", None),
    ListNumbers => ("list_numbers", "base/list-numbers.svg", None),
    MagnifyingGlass => ("magnifying_glass", "base/magnifying-glass.svg", Some("base/magnifying-glass-fill.svg")),
    Minus => ("minus", "base/minus.svg", None),
    Note => ("note", "base/note.svg", None),
    PairwiseBrackets => ("pairwise_brackets", "pairwise_brackets.svg", None),
    Palette => ("palette", "base/palette.svg", None),
    PencilSimple => ("pencil_simple", "base/pencil-simple.svg", None),
    PlateMap => ("plate_map", "plate_map.svg", Some("plate_map_fill.svg")),
    Plus => ("plus", "base/plus.svg", None),
    Printer => ("printer", "base/printer.svg", None),
    PushPin => ("push_pin", "base/push-pin.svg", Some("base/push-pin-fill.svg")),
    Question => ("question", "base/question.svg", None),
    Ruler => ("ruler", "base/ruler.svg", Some("base/ruler-fill.svg")),
    ScatterCurve => ("scatter_curve", "scatter_curve.svg", Some("scatter_curve_fill.svg")),
    Sigma => ("sigma", "sigma.svg", Some("sigma_fill.svg")),
    Sliders => ("sliders", "parameters.svg", None),
    SlidersHorizontal => ("sliders_horizontal", "base/sliders-horizontal.svg", None),
    Snowflake => ("snowflake", "base/snowflake.svg", None),
    SquareSplitHorizontal => ("square_split_horizontal", "base/square-split-horizontal.svg", Some("base/square-split-horizontal-fill.svg")),
    SquaresFour => ("squares_four", "base/squares-four.svg", Some("base/squares-four-fill.svg")),
    SurvivalSteps => ("survival_steps", "survival_steps.svg", None),
    Table => ("table", "table.svg", Some("table_fill.svg")),
    TextB => ("text_b", "base/text-b.svg", None),
    TextH => ("text_h", "base/text-h.svg", None),
    TextItalic => ("text_italic", "base/text-italic.svg", None),
    Trash => ("trash", "base/trash.svg", None),
    WarningTriangle => ("warning_triangle", "base/warning.svg", Some("base/warning-fill.svg")),
    X => ("x", "base/x.svg", None),
    XCircle => ("x_circle", "base/x-circle.svg", Some("base/x-circle-fill.svg")),
}

/// Canonical sheet-section icon (`docs/design-language.md` V8.2).
#[must_use]
pub const fn sheet_section_icon(section: curvebook_doc::SheetSection) -> IconId {
    match section {
        curvebook_doc::SheetSection::Data => IconId::Table,
        curvebook_doc::SheetSection::Info => IconId::InfoCircleDoc,
        curvebook_doc::SheetSection::Analyses => IconId::Sigma,
        curvebook_doc::SheetSection::Graphs => IconId::ScatterCurve,
        curvebook_doc::SheetSection::Layouts => IconId::LayoutMosaic,
    }
}

impl IconId {
    /// Stable snake_case icon name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// Whether this icon provides a distinct filled weight asset (`V8.7`).
    #[must_use]
    pub const fn has_fill(self) -> bool {
        self.spec().fill_svg.is_some()
    }

    /// Effective cached weight for `requested` (`Regular` fallback when no fill asset exists).
    #[must_use]
    pub const fn effective_weight(self, requested: IconWeight) -> IconWeight {
        match requested {
            IconWeight::Regular => IconWeight::Regular,
            IconWeight::Fill if self.has_fill() => IconWeight::Fill,
            IconWeight::Fill => IconWeight::Regular,
        }
    }

    /// Embedded SVG source for `requested` weight (falling back to regular if fill is absent).
    #[must_use]
    pub const fn svg_source(self, requested: IconWeight) -> &'static str {
        let spec = self.spec();
        match requested {
            IconWeight::Fill => match spec.fill_svg {
                Some(svg) => svg,
                None => spec.regular_svg,
            },
            IconWeight::Regular => spec.regular_svg,
        }
    }
}

/// Typed errors produced by SVG icon parsing and rasterization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgIconError {
    EmptyInput,
    InputTooLarge { bytes: usize, max_bytes: usize },
    TooDeep { depth: usize, max_depth: usize },
    TooManyElements { count: usize, max_elements: usize },
    TooManyPathElements { count: usize, max_elements: usize },
    XmlSyntax { detail: String },
    MissingRootSvg,
    InvalidViewBox { detail: String },
    InvalidNumber { attr: String, value: String },
    NegativeDimension { attr: String, value: String },
    InvalidPaint { attr: String, value: String },
    InvalidLineCap { value: String },
    InvalidLineJoin { value: String },
    InvalidFillRule { value: String },
    InvalidPathData { detail: String },
    InvalidPoints { detail: String },
    UnsupportedElement { tag: String },
    NonFiniteGeometry,
    InvalidPixelSize { width: u16, height: u16 },
    StrokeTooWideForTarget { width_px: u32 },
}

impl fmt::Display for SvgIconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "SVG icon source is empty"),
            Self::InputTooLarge { bytes, max_bytes } => write!(f, "SVG source is {bytes} bytes (max {max_bytes})"),
            Self::TooDeep { depth, max_depth } => write!(f, "SVG element nesting depth {depth} exceeds max {max_depth}"),
            Self::TooManyElements { count, max_elements } => write!(f, "SVG element count {count} exceeds max {max_elements}"),
            Self::TooManyPathElements { count, max_elements } => write!(f, "SVG path segment count {count} exceeds max {max_elements}"),
            Self::XmlSyntax { detail } => write!(f, "SVG XML syntax error: {detail}"),
            Self::MissingRootSvg => write!(f, "SVG document is missing a root <svg> element"),
            Self::InvalidViewBox { detail } => write!(f, "invalid SVG viewBox: {detail}"),
            Self::InvalidNumber { attr, value } => write!(f, "invalid numeric value for `{attr}`: `{value}`"),
            Self::NegativeDimension { attr, value } => write!(f, "negative value not allowed for `{attr}`: `{value}`"),
            Self::InvalidPaint { attr, value } => write!(f, "invalid paint value for `{attr}`: `{value}`"),
            Self::InvalidLineCap { value } => write!(f, "invalid stroke-linecap `{value}`"),
            Self::InvalidLineJoin { value } => write!(f, "invalid stroke-linejoin `{value}`"),
            Self::InvalidFillRule { value } => write!(f, "invalid fill-rule `{value}`"),
            Self::InvalidPathData { detail } => write!(f, "invalid SVG path data: {detail}"),
            Self::InvalidPoints { detail } => write!(f, "invalid SVG points list: {detail}"),
            Self::UnsupportedElement { tag } => write!(f, "unsupported SVG element <{tag}>"),
            Self::NonFiniteGeometry => write!(f, "SVG geometry contains non-finite or out-of-range coordinates"),
            Self::InvalidPixelSize { width, height } => write!(f, "invalid icon target dimensions {width}x{height}"),
            Self::StrokeTooWideForTarget { width_px } => write!(f, "effective SVG stroke width ({width_px} px) exceeds safe render limit"),
        }
    }
}

impl std::error::Error for SvgIconError {}

/// Single-colour mask fill specification parsed from an SVG shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgFillStyle {
    pub rule: FillRule,
    pub alpha: f32,
}

/// Stroke specification parsed from an SVG shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgStrokeStyle {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub miter_limit: f64,
    pub alpha: f32,
}

/// One vector draw command parsed from an SVG icon into a [`kurbo::BezPath`].
#[derive(Debug, Clone, PartialEq)]
pub struct SvgDrawCommand {
    pub path: BezPath,
    pub fill: Option<SvgFillStyle>,
    pub stroke: Option<SvgStrokeStyle>,
}

/// Parsed SVG icon ready for resolution-independent rasterization.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSvgIcon {
    pub view_box: KurboRect,
    pub commands: Vec<SvgDrawCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaintKind {
    None,
    Solid,
}

#[derive(Debug, Clone, Copy)]
struct PresentationState {
    fill: PaintKind,
    fill_rule: FillRule,
    fill_opacity: f64,
    stroke: PaintKind,
    stroke_width: f64,
    stroke_cap: Cap,
    stroke_join: Join,
    stroke_miter_limit: f64,
    stroke_opacity: f64,
    opacity: f64,
}

impl Default for PresentationState {
    fn default() -> Self {
        Self {
            fill: PaintKind::Solid,
            fill_rule: FillRule::NonZero,
            fill_opacity: 1.0,
            stroke: PaintKind::None,
            stroke_width: 1.0,
            stroke_cap: Cap::Butt,
            stroke_join: Join::Miter,
            stroke_miter_limit: 4.0,
            stroke_opacity: 1.0,
            opacity: 1.0,
        }
    }
}

impl PresentationState {
    fn resolve_fill(self) -> Option<SvgFillStyle> {
        if self.fill == PaintKind::None {
            return None;
        }
        let alpha = (self.fill_opacity * self.opacity).clamp_or_lo(0.0, 1.0);
        if alpha <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(SvgFillStyle { rule: self.fill_rule, alpha: alpha as f32 })
    }

    fn resolve_stroke(self) -> Option<SvgStrokeStyle> {
        if self.stroke == PaintKind::None || self.stroke_width <= 0.0 {
            return None;
        }
        let alpha = (self.stroke_opacity * self.opacity).clamp_or_lo(0.0, 1.0);
        if alpha <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(SvgStrokeStyle {
            width: self.stroke_width,
            cap: self.stroke_cap,
            join: self.stroke_join,
            miter_limit: self.stroke_miter_limit,
            alpha: alpha as f32,
        })
    }
}

fn validate_coord(val: f64) -> Result<f64, SvgIconError> {
    if val.is_finite() && val.abs() <= MAX_SVG_COORD { Ok(val) } else { Err(SvgIconError::NonFiniteGeometry) }
}

fn parse_svg_number(attr: &str, raw: &str) -> Result<f64, SvgIconError> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_suffix("px").map_or(trimmed, str::trim);
    let val: f64 = stripped.parse().map_err(|_| SvgIconError::InvalidNumber { attr: attr.to_owned(), value: raw.to_owned() })?;
    if !val.is_finite() || val.abs() > MAX_SVG_COORD {
        return Err(SvgIconError::InvalidNumber { attr: attr.to_owned(), value: raw.to_owned() });
    }
    Ok(val)
}

fn parse_non_negative_number(attr: &str, raw: &str) -> Result<f64, SvgIconError> {
    let val = parse_svg_number(attr, raw)?;
    if val < 0.0 {
        return Err(SvgIconError::NegativeDimension { attr: attr.to_owned(), value: raw.to_owned() });
    }
    Ok(val)
}

fn parse_paint(attr: &str, raw: &str) -> Result<PaintKind, SvgIconError> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "none" | "transparent") {
        return Ok(PaintKind::None);
    }
    if matches!(lower.as_str(), "currentcolor" | "inherit" | "black" | "white" | "red" | "green" | "blue" | "gray" | "grey") {
        return Ok(PaintKind::Solid);
    }
    if let Some(hex) = lower.strip_prefix('#') {
        if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(PaintKind::Solid);
        }
        return Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() });
    }
    if (lower.starts_with("rgb(") || lower.starts_with("rgba(")) && lower.ends_with(')') {
        return Ok(PaintKind::Solid);
    }
    Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() })
}

fn parse_linecap(raw: &str) -> Result<Cap, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "butt" => Ok(Cap::Butt),
        "round" => Ok(Cap::Round),
        "square" => Ok(Cap::Square),
        _ => Err(SvgIconError::InvalidLineCap { value: raw.to_owned() }),
    }
}

fn parse_linejoin(raw: &str) -> Result<Join, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "miter" => Ok(Join::Miter),
        "round" => Ok(Join::Round),
        "bevel" => Ok(Join::Bevel),
        _ => Err(SvgIconError::InvalidLineJoin { value: raw.to_owned() }),
    }
}

fn parse_fill_rule(raw: &str) -> Result<FillRule, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "nonzero" => Ok(FillRule::NonZero),
        "evenodd" => Ok(FillRule::EvenOdd),
        _ => Err(SvgIconError::InvalidFillRule { value: raw.to_owned() }),
    }
}

fn parse_view_box(raw: &str) -> Result<KurboRect, SvgIconError> {
    let parts: Vec<&str> = raw.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    if parts.len() != 4 {
        return Err(SvgIconError::InvalidViewBox { detail: format!("expected 4 numbers, got `{raw}`") });
    }
    let min_x = parse_svg_number("viewBox", parts[0])?;
    let min_y = parse_svg_number("viewBox", parts[1])?;
    let width = parse_svg_number("viewBox", parts[2])?;
    let height = parse_svg_number("viewBox", parts[3])?;
    if width < MIN_VIEWBOX_EXTENT || height < MIN_VIEWBOX_EXTENT {
        return Err(SvgIconError::InvalidViewBox { detail: format!("viewBox extent must be positive (`{raw}`)") });
    }
    Ok(KurboRect::from_origin_size((min_x, min_y), (width, height)))
}

fn collect_attrs(start: &BytesStart<'_>) -> Result<Vec<(String, String)>, SvgIconError> {
    let mut attrs = Vec::new();
    for attr_res in start.attributes() {
        let attr = attr_res.map_err(|e| SvgIconError::XmlSyntax { detail: e.to_string() })?;
        let key = attr.key.local_name().as_ref().to_owned();
        let val = attr.normalized_value(XmlVersion::Implicit1_0).map_err(|e| SvgIconError::XmlSyntax { detail: e.to_string() })?.into_owned();
        attrs.push((key, val));
    }
    Ok(attrs)
}

fn apply_presentation_pair(state: &mut PresentationState, key: &str, val: &str) -> Result<(), SvgIconError> {
    match key {
        "fill" => state.fill = parse_paint("fill", val)?,
        "fill-rule" => state.fill_rule = parse_fill_rule(val)?,
        "fill-opacity" => state.fill_opacity = parse_non_negative_number("fill-opacity", val)?.clamp_or_lo(0.0, 1.0),
        "stroke" => state.stroke = parse_paint("stroke", val)?,
        "stroke-width" => state.stroke_width = parse_non_negative_number("stroke-width", val)?,
        "stroke-linecap" => state.stroke_cap = parse_linecap(val)?,
        "stroke-linejoin" => state.stroke_join = parse_linejoin(val)?,
        "stroke-miterlimit" => {
            let ml = parse_non_negative_number("stroke-miterlimit", val)?;
            if ml < 1.0 {
                return Err(SvgIconError::InvalidNumber { attr: String::from("stroke-miterlimit"), value: val.to_owned() });
            }
            state.stroke_miter_limit = ml;
        }
        "stroke-opacity" => state.stroke_opacity = parse_non_negative_number("stroke-opacity", val)?.clamp_or_lo(0.0, 1.0),
        "opacity" => state.opacity = parse_non_negative_number("opacity", val)?.clamp_or_lo(0.0, 1.0),
        _ => {}
    }
    Ok(())
}

fn apply_presentation_attrs(parent: PresentationState, attrs: &[(String, String)]) -> Result<PresentationState, SvgIconError> {
    let mut state = parent;
    for (k, v) in attrs {
        if k == "style" {
            for decl in v.split(';') {
                let trimmed = decl.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some((sk, sv)) = trimmed.split_once(':') {
                    apply_presentation_pair(&mut state, sk.trim(), sv.trim())?;
                }
            }
        } else {
            apply_presentation_pair(&mut state, k.as_str(), v.as_str())?;
        }
    }
    Ok(state)
}

fn attr_value<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn validate_bezpath(path: &BezPath) -> Result<(), SvgIconError> {
    if path.elements().len() > MAX_PATH_ELEMENTS {
        return Err(SvgIconError::TooManyPathElements { count: path.elements().len(), max_elements: MAX_PATH_ELEMENTS });
    }
    for el in path.elements() {
        match *el {
            kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => {
                let _ = validate_coord(p.x)?;
                let _ = validate_coord(p.y)?;
            }
            kurbo::PathEl::QuadTo(p1, p2) => {
                let _ = (validate_coord(p1.x)?, validate_coord(p1.y)?, validate_coord(p2.x)?, validate_coord(p2.y)?);
            }
            kurbo::PathEl::CurveTo(p1, p2, p3) => {
                let _ = (
                    validate_coord(p1.x)?,
                    validate_coord(p1.y)?,
                    validate_coord(p2.x)?,
                    validate_coord(p2.y)?,
                    validate_coord(p3.x)?,
                    validate_coord(p3.y)?,
                );
            }
            kurbo::PathEl::ClosePath => {}
        }
    }
    Ok(())
}

fn parse_points_list(raw: &str) -> Result<Vec<Point>, SvgIconError> {
    let tokens: Vec<&str> = raw.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    if !tokens.len().is_multiple_of(2) {
        return Err(SvgIconError::InvalidPoints { detail: format!("odd coordinate count in `{raw}`") });
    }
    let mut pts = Vec::with_capacity(tokens.len() / 2);
    for &[raw_x, raw_y] in tokens.as_chunks::<2>().0 {
        let x = parse_svg_number("points", raw_x)?;
        let y = parse_svg_number("points", raw_y)?;
        pts.push(Point::new(x, y));
    }
    Ok(pts)
}

fn build_rounded_rect_path(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Result<BezPath, SvgIconError> {
    if rx <= 0.0 || ry <= 0.0 {
        return Ok(KurboRect::from_origin_size((x, y), (w, h)).to_path(SHAPE_TO_PATH_TOLERANCE));
    }
    if (rx - ry).abs() <= 1e-9 {
        return Ok(RoundedRect::new(x, y, x + w, y + h, rx).to_path(SHAPE_TO_PATH_TOLERANCE));
    }
    let mut path = BezPath::new();
    let p0 = Point::new(x + rx, y);
    let p1 = Point::new(x + w - rx, y);
    let p2 = Point::new(x + w, y + ry);
    let p3 = Point::new(x + w, y + h - ry);
    let p4 = Point::new(x + w - rx, y + h);
    let p5 = Point::new(x + rx, y + h);
    let p6 = Point::new(x, y + h - ry);
    let p7 = Point::new(x, y + ry);
    path.move_to(p0);
    if (p1.x - p0.x).abs() > 1e-9 {
        path.line_to(p1);
    }
    push_elliptical_quarter_arc(&mut path, p1, p2, rx, ry)?;
    if (p3.y - p2.y).abs() > 1e-9 {
        path.line_to(p3);
    }
    push_elliptical_quarter_arc(&mut path, p3, p4, rx, ry)?;
    if (p5.x - p4.x).abs() > 1e-9 {
        path.line_to(p5);
    }
    push_elliptical_quarter_arc(&mut path, p5, p6, rx, ry)?;
    if (p7.y - p6.y).abs() > 1e-9 {
        path.line_to(p7);
    }
    push_elliptical_quarter_arc(&mut path, p7, p0, rx, ry)?;
    path.close_path();
    Ok(path)
}

fn push_elliptical_quarter_arc(path: &mut BezPath, from: Point, to: Point, rx: f64, ry: f64) -> Result<(), SvgIconError> {
    let svg_arc = SvgArc { from, to, radii: KurboVec2::new(rx, ry), x_rotation: 0.0, large_arc: false, sweep: true };
    if let Some(arc) = KurboArc::from_svg_arc(&svg_arc) {
        arc.to_cubic_beziers(SHAPE_TO_PATH_TOLERANCE, |c1, c2, end| path.curve_to(c1, c2, end));
    } else {
        path.line_to(to);
    }
    validate_bezpath(path)
}

fn shape_to_bezpath(tag: &str, attrs: &[(String, String)]) -> Result<Option<(BezPath, bool)>, SvgIconError> {
    match tag {
        "path" => {
            let d = attr_value(attrs, "d").ok_or_else(|| SvgIconError::InvalidPathData { detail: String::from("missing `d` attribute") })?;
            let path = BezPath::from_svg(d).map_err(|e| SvgIconError::InvalidPathData { detail: e.to_string() })?;
            validate_bezpath(&path)?;
            Ok((!path.elements().is_empty()).then_some((path, true)))
        }
        "circle" => {
            let cx = attr_value(attrs, "cx").map_or(Ok(0.0), |v| parse_svg_number("cx", v))?;
            let cy = attr_value(attrs, "cy").map_or(Ok(0.0), |v| parse_svg_number("cy", v))?;
            let r = attr_value(attrs, "r").map_or(Ok(0.0), |v| parse_non_negative_number("r", v))?;
            if r <= 0.0 {
                return Ok(None);
            }
            let path = Circle::new((cx, cy), r).to_path(SHAPE_TO_PATH_TOLERANCE);
            validate_bezpath(&path)?;
            Ok(Some((path, true)))
        }
        "ellipse" => {
            let cx = attr_value(attrs, "cx").map_or(Ok(0.0), |v| parse_svg_number("cx", v))?;
            let cy = attr_value(attrs, "cy").map_or(Ok(0.0), |v| parse_svg_number("cy", v))?;
            let rx = attr_value(attrs, "rx").map_or(Ok(0.0), |v| parse_non_negative_number("rx", v))?;
            let ry = attr_value(attrs, "ry").map_or(Ok(0.0), |v| parse_non_negative_number("ry", v))?;
            if rx <= 0.0 || ry <= 0.0 {
                return Ok(None);
            }
            let path = Ellipse::new((cx, cy), (rx, ry), 0.0).to_path(SHAPE_TO_PATH_TOLERANCE);
            validate_bezpath(&path)?;
            Ok(Some((path, true)))
        }
        "rect" => {
            let x = attr_value(attrs, "x").map_or(Ok(0.0), |v| parse_svg_number("x", v))?;
            let y = attr_value(attrs, "y").map_or(Ok(0.0), |v| parse_svg_number("y", v))?;
            let w = attr_value(attrs, "width").map_or(Ok(0.0), |v| parse_non_negative_number("width", v))?;
            let h = attr_value(attrs, "height").map_or(Ok(0.0), |v| parse_non_negative_number("height", v))?;
            if w <= 0.0 || h <= 0.0 {
                return Ok(None);
            }
            let rx_opt = attr_value(attrs, "rx").map(|v| parse_non_negative_number("rx", v)).transpose()?;
            let ry_opt = attr_value(attrs, "ry").map(|v| parse_non_negative_number("ry", v)).transpose()?;
            let (raw_rx, raw_ry) = match (rx_opt, ry_opt) {
                (None, None) => (0.0, 0.0),
                (Some(rx), None) => (rx, rx),
                (None, Some(ry)) => (ry, ry),
                (Some(rx), Some(ry)) => (rx, ry),
            };
            let path = build_rounded_rect_path(x, y, w, h, raw_rx.min(w * 0.5), raw_ry.min(h * 0.5))?;
            validate_bezpath(&path)?;
            Ok(Some((path, true)))
        }
        "line" => {
            let x1 = attr_value(attrs, "x1").map_or(Ok(0.0), |v| parse_svg_number("x1", v))?;
            let y1 = attr_value(attrs, "y1").map_or(Ok(0.0), |v| parse_svg_number("y1", v))?;
            let x2 = attr_value(attrs, "x2").map_or(Ok(0.0), |v| parse_svg_number("x2", v))?;
            let y2 = attr_value(attrs, "y2").map_or(Ok(0.0), |v| parse_svg_number("y2", v))?;
            let mut path = BezPath::new();
            path.move_to((x1, y1));
            path.line_to((x2, y2));
            Ok(Some((path, false)))
        }
        "polyline" | "polygon" => {
            let raw =
                attr_value(attrs, "points").ok_or_else(|| SvgIconError::InvalidPoints { detail: String::from("missing `points` attribute") })?;
            let pts = parse_points_list(raw)?;
            let Some(&first) = pts.first() else {
                return Ok(None);
            };
            let mut path = BezPath::new();
            path.move_to(first);
            for &pt in pts.get(1..).unwrap_or_default() {
                path.line_to(pt);
            }
            if tag == "polygon" {
                path.close_path();
            }
            validate_bezpath(&path)?;
            Ok(Some((path, true)))
        }
        _ => Err(SvgIconError::UnsupportedElement { tag: tag.to_owned() }),
    }
}

fn resolve_svg_view_box(attrs: &[(String, String)]) -> Result<KurboRect, SvgIconError> {
    if let Some(vb_raw) = attr_value(attrs, "viewBox") {
        return parse_view_box(vb_raw);
    }
    if let (Some(w_raw), Some(h_raw)) = (attr_value(attrs, "width"), attr_value(attrs, "height")) {
        let w = parse_non_negative_number("width", w_raw)?;
        let h = parse_non_negative_number("height", h_raw)?;
        if w >= MIN_VIEWBOX_EXTENT && h >= MIN_VIEWBOX_EXTENT {
            return Ok(KurboRect::from_origin_size((0.0, 0.0), (w, h)));
        }
    }
    Err(SvgIconError::InvalidViewBox { detail: String::from("missing `viewBox` (and positive numeric `width`/`height`)") })
}

struct SvgParseTracker {
    style_stack: Vec<PresentationState>,
    commands: Vec<SvgDrawCommand>,
    element_count: usize,
    total_path_elements: usize,
    ignored_depth: usize,
    view_box: Option<KurboRect>,
    saw_root_svg: bool,
    root_closed: bool,
}

impl SvgParseTracker {
    fn new() -> Self {
        Self {
            style_stack: Vec::new(),
            commands: Vec::new(),
            element_count: 0,
            total_path_elements: 0,
            ignored_depth: 0,
            view_box: None,
            saw_root_svg: false,
            root_closed: false,
        }
    }

    fn count_element(&mut self) -> Result<(), SvgIconError> {
        self.element_count += 1;
        if self.element_count > MAX_SVG_ELEMENTS {
            return Err(SvgIconError::TooManyElements { count: self.element_count, max_elements: MAX_SVG_ELEMENTS });
        }
        Ok(())
    }

    fn push_style(&mut self, state: PresentationState) -> Result<(), SvgIconError> {
        if self.style_stack.len() >= MAX_SVG_DEPTH {
            return Err(SvgIconError::TooDeep { depth: self.style_stack.len() + 1, max_depth: MAX_SVG_DEPTH });
        }
        self.style_stack.push(state);
        Ok(())
    }

    fn handle_start(&mut self, start: &BytesStart<'_>, is_empty: bool) -> Result<(), SvgIconError> {
        self.count_element()?;
        let tag = start.local_name().as_ref().to_owned();
        if self.ignored_depth > 0 {
            if !is_empty {
                self.ignored_depth += 1;
            }
            return Ok(());
        }
        let attrs = collect_attrs(start)?;
        if !self.saw_root_svg {
            if tag != "svg" {
                return Err(SvgIconError::MissingRootSvg);
            }
            self.saw_root_svg = true;
            self.view_box = Some(resolve_svg_view_box(&attrs)?);
            let root_style = apply_presentation_attrs(PresentationState::default(), &attrs)?;
            if !is_empty {
                self.push_style(root_style)?;
            } else {
                self.root_closed = true;
            }
            return Ok(());
        }
        if self.root_closed {
            return Err(SvgIconError::XmlSyntax { detail: String::from("unexpected element after </svg>") });
        }
        match tag.as_str() {
            "title" | "desc" | "metadata" => {
                if !is_empty {
                    self.ignored_depth = 1;
                }
                Ok(())
            }
            "g" => {
                let parent = self.style_stack.last().copied().unwrap_or_default();
                let next = apply_presentation_attrs(parent, &attrs)?;
                if !is_empty {
                    self.push_style(next)?;
                }
                Ok(())
            }
            "svg" => Err(SvgIconError::UnsupportedElement { tag }),
            _ => {
                let parent = self.style_stack.last().copied().unwrap_or_default();
                let style = apply_presentation_attrs(parent, &attrs)?;
                if !is_empty {
                    self.push_style(style)?;
                }
                if let Some((path, can_fill)) = shape_to_bezpath(tag.as_str(), &attrs)? {
                    let fill = if can_fill { style.resolve_fill() } else { None };
                    let stroke = style.resolve_stroke();
                    // Skip invisible elements such as the base set's `<rect width="256" height="256" fill="none"/>`.
                    if fill.is_some() || stroke.is_some() {
                        self.total_path_elements = self.total_path_elements.saturating_add(path.elements().len());
                        if self.total_path_elements > MAX_PATH_ELEMENTS {
                            return Err(SvgIconError::TooManyPathElements { count: self.total_path_elements, max_elements: MAX_PATH_ELEMENTS });
                        }
                        self.commands.push(SvgDrawCommand { path, fill, stroke });
                    }
                }
                Ok(())
            }
        }
    }

    fn handle_end(&mut self, tag: &str) -> Result<(), SvgIconError> {
        if self.ignored_depth > 0 {
            self.ignored_depth -= 1;
            return Ok(());
        }
        let _ = self.style_stack.pop();
        if tag == "svg" {
            self.root_closed = true;
        }
        Ok(())
    }
}

/// Parse an SVG icon document into bounded [`kurbo::BezPath`] draw commands.
///
/// Supports `<svg>`, `<g>`, `<title>`, `<desc>`, `<metadata>`, and shape elements
/// `path`, `circle`, `ellipse`, `rect` (`rx`/`ry`), `line`, `polyline`, and `polygon`,
/// with `fill`, `stroke`, `stroke-width`, `stroke-linecap`, `stroke-linejoin`, `fill-rule`,
/// and any positive `viewBox`. Invisible elements (`fill="none"` with no stroke) are skipped.
///
/// # Errors
/// Returns a typed [`SvgIconError`] on empty, oversized, deeply nested, unsupported, or
/// malformed SVG input without panicking.
pub fn parse_svg_icon(svg: &str) -> Result<ParsedSvgIcon, SvgIconError> {
    if svg.len() > MAX_SVG_BYTES {
        return Err(SvgIconError::InputTooLarge { bytes: svg.len(), max_bytes: MAX_SVG_BYTES });
    }
    if svg.trim().is_empty() {
        return Err(SvgIconError::EmptyInput);
    }

    let mut reader = Reader::from_str(svg);
    reader.config_mut().trim_text(true);
    let mut tracker = SvgParseTracker::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(start)) => tracker.handle_start(&start, false)?,
            Ok(Event::Empty(start)) => tracker.handle_start(&start, true)?,
            Ok(Event::End(end)) => {
                let local = end.local_name();
                let tag: &str = local.as_ref();
                tracker.handle_end(tag)?;
            }
            Ok(Event::DocType(_)) => {
                return Err(SvgIconError::XmlSyntax { detail: String::from("<!DOCTYPE> is not allowed in icon SVGs") });
            }
            Ok(Event::Eof) => break,
            Ok(Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::Text(_) | Event::CData(_)) => {}
            Ok(Event::GeneralRef(_)) => {
                return Err(SvgIconError::XmlSyntax { detail: String::from("unexpected XML entity reference") });
            }
            Err(err) => return Err(SvgIconError::XmlSyntax { detail: err.to_string() }),
        }
    }

    if !tracker.saw_root_svg || !tracker.root_closed {
        return Err(if tracker.saw_root_svg {
            SvgIconError::XmlSyntax { detail: String::from("unclosed <svg> root element") }
        } else {
            SvgIconError::MissingRootSvg
        });
    }
    let view_box = tracker.view_box.ok_or(SvgIconError::MissingRootSvg)?;
    Ok(ParsedSvgIcon { view_box, commands: tracker.commands })
}

/// Rasterize a [`ParsedSvgIcon`] as an alpha-mask [`ColorImage`] at exact physical pixel
/// dimensions `(phys_w, phys_h)`.
///
/// Pixels are premultiplied white (`[a, a, a, a]`) so `egui::Painter::image` applies any single
/// token tint cleanly without color-channel fringing.
///
/// # Errors
/// Returns [`SvgIconError`] when pixel dimensions are zero/oversized or stroke geometry exceeds
/// safe bounds.
pub fn rasterize_svg_icon(parsed: &ParsedSvgIcon, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    if phys_w == 0 || phys_h == 0 || phys_w > MAX_ICON_PX || phys_h > MAX_ICON_PX {
        return Err(SvgIconError::InvalidPixelSize { width: phys_w, height: phys_h });
    }
    let vb = parsed.view_box;
    if !vb.is_finite() || vb.width() < MIN_VIEWBOX_EXTENT || vb.height() < MIN_VIEWBOX_EXTENT {
        return Err(SvgIconError::InvalidViewBox { detail: String::from("non-finite or degenerate viewBox") });
    }

    let scale_x = f64::from(phys_w) / vb.width();
    let scale_y = f64::from(phys_h) / vb.height();
    let scale = scale_x.min(scale_y);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(SvgIconError::NonFiniteGeometry);
    }
    let tx = (f64::from(phys_w) - vb.width() * scale) * 0.5 - vb.x0 * scale;
    let ty = (f64::from(phys_h) - vb.height() * scale) * 0.5 - vb.y0 * scale;
    let transform = Affine::new([scale, 0.0, 0.0, scale, tx, ty]);

    let max_stroke_px = f64::from(MAX_ICON_PX) * 4.0;
    for cmd in &parsed.commands {
        if let Some(stroke) = cmd.stroke {
            let eff_px = stroke.width * scale;
            if !eff_px.is_finite() || eff_px > max_stroke_px {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let width_px = eff_px.min(f64::from(u32::MAX)).max(0.0) as u32;
                return Err(SvgIconError::StrokeTooWideForTarget { width_px });
            }
        }
    }

    let mut ctx = RenderContext::new(phys_w, phys_h);
    ctx.set_transform(transform);

    for cmd in &parsed.commands {
        if let Some(fill) = cmd.fill {
            ctx.set_fill_rule(fill.rule);
            ctx.set_paint(AlphaColor::<Srgb>::new([1.0, 1.0, 1.0, fill.alpha]));
            ctx.fill_path(&cmd.path);
        }
        if let Some(stroke) = cmd.stroke {
            let kurbo_stroke = KurboStroke::new(stroke.width).with_caps(stroke.cap).with_join(stroke.join).with_miter_limit(stroke.miter_limit);
            ctx.set_stroke(kurbo_stroke);
            ctx.set_paint(AlphaColor::<Srgb>::new([1.0, 1.0, 1.0, stroke.alpha]));
            ctx.stroke_path(&cmd.path);
        }
    }

    let mut pixmap = Pixmap::new(phys_w, phys_h);
    let mut resources = Resources::new();
    ctx.flush();
    ctx.render(&mut pixmap, &mut resources);

    Ok(ColorImage::from_rgba_premultiplied([usize::from(phys_w), usize::from(phys_h)], pixmap.data_as_u8_slice()))
}

/// Parse and rasterize one registered [`IconId`] at exact physical pixel dimensions `(phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_icon(id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(id.svg_source(weight))?;
    rasterize_svg_icon(&parsed, phys_w, phys_h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct IconCacheKey {
    id: IconId,
    weight: IconWeight,
    phys_w: u16,
    phys_h: u16,
}

#[derive(Clone, Default)]
struct IconTextureCache {
    map: BTreeMap<IconCacheKey, TextureHandle>,
    lru_order: Vec<IconCacheKey>,
}

impl IconTextureCache {
    fn get(&self, key: IconCacheKey) -> Option<TextureHandle> {
        self.map.get(&key).cloned()
    }

    fn insert(&mut self, key: IconCacheKey, handle: TextureHandle) {
        if self.map.contains_key(&key) {
            self.lru_order.retain(|k| *k != key);
        } else if self.map.len() >= MAX_CACHED_ICON_TEXTURES
            && let Some(oldest) = self.lru_order.first().copied()
        {
            let _ = self.lru_order.remove(0);
            let _ = self.map.remove(&oldest);
        }
        self.lru_order.push(key);
        let _ = self.map.insert(key, handle);
    }
}

fn icon_cache_id() -> Id {
    Id::unique("curvebook-svg-icon-cache")
}

/// Return (or upload and cache) the alpha-mask [`TextureHandle`] for `(id, effective_weight, phys_w, phys_h)`
/// stored in `egui::Context` temporary storage (following [`super::brand`]'s caching pattern).
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn icon_texture(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<TextureHandle, SvgIconError> {
    let eff_weight = id.effective_weight(weight);
    let key = IconCacheKey { id, weight: eff_weight, phys_w, phys_h };
    let cache_id = icon_cache_id();

    if let Some(tex) = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconTextureCache>(cache_id).get(key)) {
        return Ok(tex);
    }

    let img = rasterize_icon(id, eff_weight, phys_w, phys_h)?;
    let options = TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    };
    let weight_tag = match eff_weight {
        IconWeight::Regular => "regular",
        IconWeight::Fill => "fill",
    };
    let tex = ctx.load_texture(format!("curvebook-icon-{}-{weight_tag}-{phys_w}x{phys_h}", id.name()), img, options);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(cache_id).insert(key, tex.clone());
    });
    Ok(tex)
}

fn safe_pixels_per_point(ctx: &Context) -> f32 {
    let ppp = ctx.pixels_per_point();
    if ppp.is_finite() { ppp.clamp_or_lo(0.5, 8.0) } else { 1.0 }
}

/// Compute the exact physical-pixel target dimensions `(phys_w, phys_h)` and pixel-snapped
/// logical painting rectangle inside `rect` for the current `pixels_per_point` (`V6.7`).
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn snap_icon_rect(ctx: &Context, rect: Rect) -> Option<(Rect, u16, u16)> {
    if !rect.is_finite() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let ppp = safe_pixels_per_point(ctx);
    let phys_w = (rect.width() * ppp).round().clamp_or_lo(1.0, f32::from(MAX_ICON_PX)) as u16;
    let phys_h = (rect.height() * ppp).round().clamp_or_lo(1.0, f32::from(MAX_ICON_PX)) as u16;

    let snapped_w_pt = f32::from(phys_w) / ppp;
    let snapped_h_pt = f32::from(phys_h) / ppp;
    let ideal_min_x = rect.center().x - snapped_w_pt * 0.5;
    let ideal_min_y = rect.center().y - snapped_h_pt * 0.5;
    let snapped_min_x = (ideal_min_x * ppp).round() / ppp;
    let snapped_min_y = (ideal_min_y * ppp).round() / ppp;

    let snapped_rect = Rect::from_min_size(pos2(snapped_min_x, snapped_min_y), Vec2::new(snapped_w_pt, snapped_h_pt));
    Some((snapped_rect, phys_w, phys_h))
}

/// Paint `id` at `weight` inside `rect`, rasterized at exact device pixels, placed at a
/// pixel-snapped origin (`V6.7`), and tinted with a single token colour `tint` (`V8.2`).
///
/// # Errors
/// Returns [`SvgIconError`] if SVG parsing or rasterization fails.
pub fn try_paint_icon(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, tint: Color32) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let tex = icon_texture(painter.ctx(), id, weight, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, tint);
    Ok(())
}

/// Paint `id` at `weight` inside `rect` with single-token `tint`, failing silently on invalid rect.
pub fn paint_icon(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, tint: Color32) {
    let _ = try_paint_icon(painter, rect, id, weight, tint);
}

/// Paint `id` at `weight` centered on `center` with square logical extent `size_pt` and single-token `tint`.
pub fn paint_icon_at(painter: &Painter, center: egui::Pos2, size_pt: f32, id: IconId, weight: IconWeight, tint: Color32) {
    paint_icon(painter, Rect::from_center_size(center, Vec2::splat(size_pt)), id, weight, tint);
}

/// Expose the cached [`egui::TextureId`] for a given `(IconId, IconWeight, phys_w, phys_h)` in tests.
#[cfg(test)]
pub(crate) fn texture_id_for_icon(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<egui::TextureId, SvgIconError> {
    icon_texture(ctx, id, weight, phys_w, phys_h).map(|tex| tex.id())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egui_shell::Tokens;
    use kurbo::PathEl;
    use proptest::prelude::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    #[test]
    fn registry_ids_are_unique_tracked_in_assets_md_and_rasterize_at_all_dpis() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().and_then(|p| p.parent()).expect("ui-egui lives under crates/ui-egui");
        let assets_md = std::fs::read_to_string(repo_root.join("ASSETS.md")).expect("read ASSETS.md");

        assert_eq!(ICON_REGISTRY.len(), IconId::ALL.len(), "ICON_REGISTRY and IconId::ALL must match 1:1");
        let mut seen_ids = BTreeSet::new();
        let mut seen_names = BTreeSet::new();

        for &id in IconId::ALL {
            let spec = id.spec();
            assert_eq!(spec.id, id, "IconSpec::id mismatch for {}", spec.name);
            assert!(seen_ids.insert(id), "duplicate IconId {id:?}");
            assert!(seen_names.insert(spec.name), "duplicate icon name {}", spec.name);
            assert!(spec.regular_asset_path.starts_with("assets/ui/icons/"));
            assert!(repo_root.join(spec.regular_asset_path).is_file(), "missing asset {}", spec.regular_asset_path);
            assert!(assets_md.contains(&format!("`{}`", spec.regular_asset_path)), "{} missing from ASSETS.md", spec.regular_asset_path);

            let mut weights = vec![IconWeight::Regular];
            if let Some(fill_path) = spec.fill_asset_path {
                assert!(fill_path.starts_with("assets/ui/icons/"));
                assert!(repo_root.join(fill_path).is_file(), "missing fill asset {fill_path}");
                assert!(assets_md.contains(&format!("`{fill_path}`")), "{fill_path} missing from ASSETS.md");
                assert!(spec.fill_svg.is_some(), "{} has fill_asset_path without fill_svg", spec.name);
                weights.push(IconWeight::Fill);
            }

            for weight in weights {
                let parsed = parse_svg_icon(id.svg_source(weight)).unwrap_or_else(|e| panic!("parse {:?} ({weight:?}): {e}", id));
                assert!(!parsed.commands.is_empty(), "{id:?} ({weight:?}) parsed to zero draw commands");
                for &ppp in &[1.0_f32, 1.5, 2.0] {
                    let px = (16.0 * ppp).round() as u16;
                    let img = rasterize_icon(id, weight, px, px).unwrap_or_else(|e| panic!("rasterize {id:?} ({weight:?}) at {px}px: {e}"));
                    assert_eq!(img.size, [usize::from(px), usize::from(px)]);
                    assert!(img.pixels.iter().any(|p| p.a() > 0), "{id:?} ({weight:?}) at {ppp}x rendered all-transparent");
                    // Alpha mask invariant: premultiplied white mask has r == g == b == a.
                    for p in &img.pixels {
                        assert_eq!([p.r(), p.g(), p.b()], [p.a(), p.a(), p.a()], "alpha mask RGB mismatch for {id:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn parser_skips_invisible_bounding_rect_and_handles_svg_subset_primitives() {
        let svg = r#"
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -20 120 80" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="square" stroke-linejoin="bevel">
          <title>Subset</title>
          <desc>Exercises every required SVG primitive.</desc>
          <rect x="-10" y="-20" width="120" height="80" fill="none" stroke="none"/>
          <rect x="0" y="0" width="20" height="10" rx="3" ry="5"/>
          <circle cx="40" cy="10" r="8" fill="currentColor" stroke="none"/>
          <ellipse cx="65" cy="10" rx="10" ry="5"/>
          <line x1="0" y1="20" x2="100" y2="20" stroke-linecap="round"/>
          <polyline points="10,30 30,45 50,30" stroke-linejoin="round"/>
          <polygon points="70,30 90,45 75,50" fill="currentColor"/>
          <path d="M5 55 Q15 45 25 55 T45 55"/>
        </svg>"#;

        let parsed = parse_svg_icon(svg).expect("valid SVG subset should parse");
        assert_eq!(parsed.view_box, KurboRect::new(-10.0, -20.0, 110.0, 60.0));
        // Bounding rect skipped -> 7 drawable commands remain.
        assert_eq!(parsed.commands.len(), 7);
        assert!(parsed.commands[0].stroke.is_some());
        assert_eq!(parsed.commands[0].stroke.expect("stroke").cap, Cap::Square);
        assert_eq!(parsed.commands[0].stroke.expect("stroke").join, Join::Bevel);
        assert!(parsed.commands[1].fill.is_some() && parsed.commands[1].stroke.is_none());
        assert_eq!(parsed.commands[3].stroke.expect("line stroke").cap, Cap::Round);
        assert!(parsed.commands[3].fill.is_none(), "<line> is never filled");
        assert_eq!(parsed.commands[4].stroke.expect("polyline stroke").join, Join::Round);
        assert!(matches!(parsed.commands[5].path.elements().last(), Some(PathEl::ClosePath)));

        let img = rasterize_svg_icon(&parsed, 48, 32).expect("non-square arbitrary viewBox rasterizes");
        assert_eq!(img.size, [48, 32]);
        assert!(img.pixels.iter().any(|p| p.a() > 0));
    }

    #[test]
    fn svg_icons_upload_once_per_physical_size_snap_to_pixels_and_tint_cleanly() {
        let ctx = Context::default();
        let tint = Tokens::get(&ctx).icon;
        let run_at_dpi = |ppp: f32, size_pt: f32, weight: IconWeight| {
            let mut raw = egui::RawInput::default();
            if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                vp.native_pixels_per_point = Some(ppp);
            }
            let mut painted_rect = Rect::NOTHING;
            let mut out = ctx.run_ui(raw, |ui| {
                // Deliberately offset the allocated rect by fractional logical points to verify V6.7 snapping.
                let min = pos2(12.37, 18.61);
                let rect = Rect::from_min_size(min, Vec2::splat(size_pt));
                painted_rect = snap_icon_rect(ui.ctx(), rect).expect("valid rect").0;
                paint_icon(ui.painter(), rect, IconId::BarChart, weight, tint);
            });
            let px = (size_pt * ppp).round() as u16;
            let uploads: Vec<[usize; 2]> = out
                .textures_delta
                .set
                .iter()
                .filter(|(id, _)| **id != egui::TextureId::Managed(0))
                .flat_map(|(_, deltas)| deltas.iter())
                .map(|d| d.image.size())
                .collect();
            out.textures_delta.clear();
            let tex_id = texture_id_for_icon(&ctx, IconId::BarChart, weight, px, px).expect("cached texture");
            let mesh = out
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Mesh(m) if m.texture_id == tex_id => Some(m),
                    _ => None,
                })
                .expect("expected icon mesh");
            // Verify pixel-snapped origin and exact 1:1 physical dimensions (V6.7).
            let min_px_x = painted_rect.min.x * ppp;
            let min_px_y = painted_rect.min.y * ppp;
            assert!((min_px_x - min_px_x.round()).abs() < 1e-4, "unsnapped x origin at {ppp}x: {min_px_x}");
            assert!((min_px_y - min_px_y.round()).abs() < 1e-4, "unsnapped y origin at {ppp}x: {min_px_y}");
            assert!((painted_rect.width() * ppp - f32::from(px)).abs() < 1e-4);
            assert!((painted_rect.height() * ppp - f32::from(px)).abs() < 1e-4);
            // Verify single-token tint applied uniformly across mesh vertices.
            assert!(mesh.vertices.iter().all(|v| v.color == tint), "vertex color must equal single token tint");
            (uploads, [usize::from(px), usize::from(px)])
        };

        for &(ppp, size_pt, weight) in &[(1.0_f32, 16.0_f32, IconWeight::Regular), (1.5, 16.0, IconWeight::Regular), (2.0, 20.0, IconWeight::Fill)] {
            let (u1, expected) = run_at_dpi(ppp, size_pt, weight);
            assert_eq!(u1, vec![expected], "first frame at {ppp}x should upload once");
            let (u2, _) = run_at_dpi(ppp, size_pt, weight);
            assert!(u2.is_empty(), "second frame at {ppp}x should reuse cached texture");
        }
    }

    #[test]
    fn hostile_and_malformed_svgs_return_typed_errors() {
        assert_eq!(parse_svg_icon(""), Err(SvgIconError::EmptyInput));
        assert_eq!(parse_svg_icon("   \n\t "), Err(SvgIconError::EmptyInput));

        let huge = format!("<svg viewBox=\"0 0 256 256\">{}</svg>", " ".repeat(MAX_SVG_BYTES + 1));
        assert!(matches!(parse_svg_icon(&huge), Err(SvgIconError::InputTooLarge { .. })));

        assert!(matches!(parse_svg_icon("<g/>"), Err(SvgIconError::MissingRootSvg)));
        assert!(matches!(parse_svg_icon("<svg/>"), Err(SvgIconError::InvalidViewBox { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 -10 10"/>"#), Err(SvgIconError::InvalidViewBox { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><circle r="-1"/></svg>"#), Err(SvgIconError::NegativeDimension { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><path d="L 1 2"/></svg>"#), Err(SvgIconError::InvalidPathData { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><polyline points="1 2 3"/></svg>"#), Err(SvgIconError::InvalidPoints { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><line stroke-linecap="wat"/></svg>"#), Err(SvgIconError::InvalidLineCap { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><path d="M0 0 L1e300 0"/></svg>"#), Err(SvgIconError::NonFiniteGeometry)));
        assert!(matches!(parse_svg_icon(r#"<!DOCTYPE svg><svg viewBox="0 0 10 10"/>"#), Err(SvgIconError::XmlSyntax { .. })));

        let deep = format!("<svg viewBox=\"0 0 10 10\">{}{}</svg>", "<g>".repeat(MAX_SVG_DEPTH + 2), "</g>".repeat(MAX_SVG_DEPTH + 2));
        assert!(matches!(parse_svg_icon(&deep), Err(SvgIconError::TooDeep { .. })));

        let tiny_vb_huge_stroke =
            parse_svg_icon(r#"<svg viewBox="0 0 0.001 0.001"><line x1="0" y1="0" x2="1" y2="1" stroke="currentColor" stroke-width="100000"/></svg>"#)
                .expect("parses within SVG coord bounds");
        assert!(matches!(rasterize_svg_icon(&tiny_vb_huge_stroke, 32, 32), Err(SvgIconError::StrokeTooWideForTarget { .. })));
        assert!(matches!(rasterize_svg_icon(&tiny_vb_huge_stroke, 0, 16), Err(SvgIconError::InvalidPixelSize { .. })));
    }

    proptest! {
        #[test]
        fn hostile_arbitrary_svg_strings_never_panic(raw in ".*") {
            let res = parse_svg_icon(&raw);
            if let Ok(parsed) = res {
                let _ = rasterize_svg_icon(&parsed, 16, 16);
            }
        }

        #[test]
        fn hostile_attribute_fuzzing_never_panics(
            vb in "[0-9a-zA-Z., \\-]{0,40}",
            d in "[MmLlHhVvCcSsQqTtAaZz0-9., \\-eE+]{0,80}",
            pts in "[0-9., \\-a-z]{0,60}",
            sw in "[0-9.\\-a-z]{0,16}",
            rx in "[0-9.\\-a-z]{0,16}",
        ) {
            let svg = format!(
                r#"<svg viewBox="{vb}"><path d="{d}" stroke="currentColor" stroke-width="{sw}"/><rect x="0" y="0" width="20" height="20" rx="{rx}"/><polyline points="{pts}"/></svg>"#
            );
            if let Ok(parsed) = parse_svg_icon(&svg) {
                let _ = rasterize_svg_icon(&parsed, 24, 24);
            }
        }
    }
}
