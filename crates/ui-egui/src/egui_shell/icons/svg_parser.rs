//! Bounded SVG subset parser for vector UI icons and graph thumbnails.

use std::fmt;

use curvebook_chart::{FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, RectPt};
use curvebook_math::SafeClamp;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// Maximum accepted SVG source size in bytes (256 KiB).
pub const MAX_SVG_BYTES: usize = 256 * 1024;
/// Maximum XML element nesting depth accepted by [`parse_svg_icon`].
pub const MAX_SVG_DEPTH: usize = 32;
/// Maximum total XML element count accepted by [`parse_svg_icon`].
pub const MAX_SVG_ELEMENTS: usize = 1024;
/// Maximum total [`PathCmd`] segments across a single parsed icon.
pub const MAX_PATH_ELEMENTS: usize = 8192;
/// Maximum coordinate magnitude permitted in parsed SVG geometry.
pub const MAX_SVG_COORD: f64 = 1_000_000.0;
/// Minimum non-degenerate `viewBox` width/height in SVG user units.
pub const MIN_VIEWBOX_EXTENT: f64 = 1e-4;
/// Maximum number of dash segments accepted in a `stroke-dasharray` attribute.
const MAX_DASH_SEGMENTS: usize = 16;

/// Cubic Bezier handle length factor for approximating a 90-degree circular arc.
const CIRCLE_KAPPA: f64 = 0.552_284_749_830_793_6;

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

/// Semantic colour slot referenced by an SVG shape (`docs/design-language.md` V8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum PaintSlot {
    /// Primary foreground ink (`currentColor`, `var(--cb-primary, ...)`, or literal color).
    #[default]
    Primary,
    /// Secondary data accent (`var(--cb-secondary, ...)`).
    Secondary,
    /// Muted structural scaffolding such as axes and reference guides (`var(--cb-muted, ...)`).
    Muted,
    /// Multi-pane Flexoki brand mark slots (`var(--cb-brand-1)` .. `var(--cb-brand-5)`).
    Brand(u8),
}

/// Fill specification parsed from an SVG shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgFillStyle {
    pub rule: FillRule,
    pub slot: PaintSlot,
    pub alpha: f32,
}

/// Stroke specification parsed from an SVG shape.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgStrokeStyle {
    pub width: f64,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f64,
    pub slot: PaintSlot,
    pub alpha: f32,
    pub dash_pattern: Vec<f64>,
}

/// One vector draw command parsed from an SVG icon into a [`Path2D`].
#[derive(Debug, Clone, PartialEq)]
pub struct SvgDrawCommand {
    pub path: Path2D,
    pub fill: Option<SvgFillStyle>,
    pub stroke: Option<SvgStrokeStyle>,
}

/// Parsed SVG icon ready for resolution-independent rasterization.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSvgIcon {
    pub view_box: RectPt,
    pub commands: Vec<SvgDrawCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaintKind {
    None,
    Slot(PaintSlot),
}

#[derive(Debug, Clone)]
struct PresentationState {
    fill: PaintKind,
    fill_rule: FillRule,
    fill_opacity: f64,
    stroke: PaintKind,
    stroke_width: f64,
    stroke_cap: LineCap,
    stroke_join: LineJoin,
    stroke_miter_limit: f64,
    stroke_opacity: f64,
    stroke_dasharray: Vec<f64>,
    opacity: f64,
}

impl Default for PresentationState {
    fn default() -> Self {
        Self {
            fill: PaintKind::Slot(PaintSlot::Primary),
            fill_rule: FillRule::NonZero,
            fill_opacity: 1.0,
            stroke: PaintKind::None,
            stroke_width: 1.0,
            stroke_cap: LineCap::Butt,
            stroke_join: LineJoin::Miter,
            stroke_miter_limit: 4.0,
            stroke_opacity: 1.0,
            stroke_dasharray: Vec::new(),
            opacity: 1.0,
        }
    }
}

impl PresentationState {
    fn resolve_fill(&self) -> Option<SvgFillStyle> {
        let PaintKind::Slot(slot) = self.fill else {
            return None;
        };
        let alpha = (self.fill_opacity * self.opacity).clamp_or_lo(0.0, 1.0);
        if alpha <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(SvgFillStyle { rule: self.fill_rule, slot, alpha: alpha as f32 })
    }

    fn resolve_stroke(&self) -> Option<SvgStrokeStyle> {
        let PaintKind::Slot(slot) = self.stroke else {
            return None;
        };
        if self.stroke_width <= 0.0 {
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
            slot,
            alpha: alpha as f32,
            dash_pattern: self.stroke_dasharray.clone(),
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
    if let Some(inner) = lower.strip_prefix("var(").and_then(|s| s.strip_suffix(')')) {
        let var_name = inner.split(',').next().map_or("", str::trim);
        return match var_name {
            "--cb-primary" => Ok(PaintKind::Slot(PaintSlot::Primary)),
            "--cb-secondary" => Ok(PaintKind::Slot(PaintSlot::Secondary)),
            "--cb-muted" => Ok(PaintKind::Slot(PaintSlot::Muted)),
            "--cb-brand-1" => Ok(PaintKind::Slot(PaintSlot::Brand(0))),
            "--cb-brand-2" => Ok(PaintKind::Slot(PaintSlot::Brand(1))),
            "--cb-brand-3" => Ok(PaintKind::Slot(PaintSlot::Brand(2))),
            "--cb-brand-4" => Ok(PaintKind::Slot(PaintSlot::Brand(3))),
            "--cb-brand-5" => Ok(PaintKind::Slot(PaintSlot::Brand(4))),
            _ => Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() }),
        };
    }
    if matches!(lower.as_str(), "currentcolor" | "inherit" | "black" | "white" | "red" | "green" | "blue" | "gray" | "grey") {
        return Ok(PaintKind::Slot(PaintSlot::Primary));
    }
    if let Some(hex) = lower.strip_prefix('#') {
        if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(PaintKind::Slot(PaintSlot::Primary));
        }
        return Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() });
    }
    if (lower.starts_with("rgb(") || lower.starts_with("rgba(")) && lower.ends_with(')') {
        return Ok(PaintKind::Slot(PaintSlot::Primary));
    }
    Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() })
}

fn parse_dasharray(raw: &str) -> Result<Vec<f64>, SvgIconError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    let mut dashes = Vec::new();
    for tok in trimmed.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|s| !s.is_empty()) {
        if dashes.len() >= MAX_DASH_SEGMENTS {
            return Err(SvgIconError::InvalidNumber { attr: String::from("stroke-dasharray"), value: raw.to_owned() });
        }
        let v = parse_non_negative_number("stroke-dasharray", tok)?;
        dashes.push(v);
    }
    if dashes.iter().all(|&v| v <= 0.0) {
        return Ok(Vec::new());
    }
    Ok(dashes)
}

fn parse_linecap(raw: &str) -> Result<LineCap, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "butt" => Ok(LineCap::Butt),
        "round" => Ok(LineCap::Round),
        "square" => Ok(LineCap::Square),
        _ => Err(SvgIconError::InvalidLineCap { value: raw.to_owned() }),
    }
}

fn parse_linejoin(raw: &str) -> Result<LineJoin, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "miter" => Ok(LineJoin::Miter),
        "round" => Ok(LineJoin::Round),
        "bevel" => Ok(LineJoin::Bevel),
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

fn parse_view_box(raw: &str) -> Result<RectPt, SvgIconError> {
    let parts: Vec<&str> = raw.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    let [p0, p1, p2, p3] = parts.as_slice() else {
        return Err(SvgIconError::InvalidViewBox { detail: format!("expected 4 numbers, got `{raw}`") });
    };
    let min_x = parse_svg_number("viewBox", p0)?;
    let min_y = parse_svg_number("viewBox", p1)?;
    let width = parse_svg_number("viewBox", p2)?;
    let height = parse_svg_number("viewBox", p3)?;
    if width < MIN_VIEWBOX_EXTENT || height < MIN_VIEWBOX_EXTENT {
        return Err(SvgIconError::InvalidViewBox { detail: format!("viewBox extent must be positive (`{raw}`)") });
    }
    Ok(RectPt { x: min_x, y: min_y, width, height })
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
        "stroke-dasharray" => state.stroke_dasharray = parse_dasharray(val)?,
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

fn validate_path(path: &Path2D) -> Result<(), SvgIconError> {
    if path.commands.len() > MAX_PATH_ELEMENTS {
        return Err(SvgIconError::TooManyPathElements { count: path.commands.len(), max_elements: MAX_PATH_ELEMENTS });
    }
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                let _ = validate_coord(p.x)?;
                let _ = validate_coord(p.y)?;
            }
            PathCmd::QuadTo { control, to } => {
                let _ = (validate_coord(control.x)?, validate_coord(control.y)?, validate_coord(to.x)?, validate_coord(to.y)?);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                let _ = (
                    validate_coord(c1.x)?,
                    validate_coord(c1.y)?,
                    validate_coord(c2.x)?,
                    validate_coord(c2.y)?,
                    validate_coord(to.x)?,
                    validate_coord(to.y)?,
                );
            }
            PathCmd::Close => {}
        }
    }
    Ok(())
}

fn parse_points_list(raw: &str) -> Result<Vec<PointPt>, SvgIconError> {
    let tokens: Vec<&str> = raw.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    if !tokens.len().is_multiple_of(2) {
        return Err(SvgIconError::InvalidPoints { detail: format!("odd coordinate count in `{raw}`") });
    }
    let mut pts = Vec::with_capacity(tokens.len() / 2);
    for &[raw_x, raw_y] in tokens.as_chunks::<2>().0 {
        let x = parse_svg_number("points", raw_x)?;
        let y = parse_svg_number("points", raw_y)?;
        pts.push(PointPt::new(x, y));
    }
    Ok(pts)
}

fn ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64) -> Path2D {
    let kx = rx * CIRCLE_KAPPA;
    let ky = ry * CIRCLE_KAPPA;
    Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(cx + rx, cy)),
            PathCmd::CubicTo { c1: PointPt::new(cx + rx, cy + ky), c2: PointPt::new(cx + kx, cy + ry), to: PointPt::new(cx, cy + ry) },
            PathCmd::CubicTo { c1: PointPt::new(cx - kx, cy + ry), c2: PointPt::new(cx - rx, cy + ky), to: PointPt::new(cx - rx, cy) },
            PathCmd::CubicTo { c1: PointPt::new(cx - rx, cy - ky), c2: PointPt::new(cx - kx, cy - ry), to: PointPt::new(cx, cy - ry) },
            PathCmd::CubicTo { c1: PointPt::new(cx + kx, cy - ry), c2: PointPt::new(cx + rx, cy - ky), to: PointPt::new(cx + rx, cy) },
            PathCmd::Close,
        ],
    }
}

fn build_rounded_rect_path(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Path2D {
    if rx <= 1e-9 || ry <= 1e-9 {
        return Path2D::rect(RectPt::new(x, y, w, h));
    }
    let kx = rx * CIRCLE_KAPPA;
    let ky = ry * CIRCLE_KAPPA;
    let p0 = PointPt::new(x + rx, y);
    let p1 = PointPt::new(x + w - rx, y);
    let p2 = PointPt::new(x + w, y + ry);
    let p3 = PointPt::new(x + w, y + h - ry);
    let p4 = PointPt::new(x + w - rx, y + h);
    let p5 = PointPt::new(x + rx, y + h);
    let p6 = PointPt::new(x, y + h - ry);
    let p7 = PointPt::new(x, y + ry);

    let mut commands = Vec::with_capacity(10);
    commands.push(PathCmd::MoveTo(p0));
    if (p1.x - p0.x).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p1));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p1.x + kx, p1.y), c2: PointPt::new(p2.x, p2.y - ky), to: p2 });
    if (p3.y - p2.y).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p3));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p3.x, p3.y + ky), c2: PointPt::new(p4.x + kx, p4.y), to: p4 });
    if (p5.x - p4.x).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p5));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p5.x - kx, p5.y), c2: PointPt::new(p6.x, p6.y + ky), to: p6 });
    if (p7.y - p6.y).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p7));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p7.x, p7.y - ky), c2: PointPt::new(p0.x - kx, p0.y), to: p0 });
    commands.push(PathCmd::Close);
    Path2D { commands }
}

struct SvgPathParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    cur_x: f64,
    cur_y: f64,
    start_x: f64,
    start_y: f64,
    last_cubic_ctrl: Option<(f64, f64)>,
    last_quad_ctrl: Option<(f64, f64)>,
    commands: Vec<PathCmd>,
}

impl<'a> SvgPathParser<'a> {
    fn new(d: &'a str) -> Self {
        Self {
            bytes: d.as_bytes(),
            pos: 0,
            cur_x: 0.0,
            cur_y: 0.0,
            start_x: 0.0,
            start_y: 0.0,
            last_cubic_ctrl: None,
            last_quad_ctrl: None,
            commands: Vec::new(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n' | 0x0C)) {
            self.pos += 1;
        }
    }

    fn skip_wsp_comma(&mut self) {
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
        }
    }

    fn has_more_coords(&mut self) -> Result<bool, SvgIconError> {
        let saved = self.pos;
        self.skip_ws();
        let saw_comma = if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
            true
        } else {
            false
        };
        if matches!(self.peek(), Some(b'0'..=b'9' | b'+' | b'-' | b'.')) {
            return Ok(true);
        }
        if saw_comma {
            return Err(SvgIconError::InvalidPathData { detail: String::from("trailing or unexpected comma in path data") });
        }
        self.pos = saved;
        Ok(false)
    }

    fn next_number(&mut self) -> Result<f64, SvgIconError> {
        self.skip_ws();
        let start = self.pos;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let int_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        let has_int = self.pos > int_start;
        let mut has_frac = false;
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            has_frac = self.pos > frac_start;
        }
        if !has_int && !has_frac {
            return Err(SvgIconError::InvalidPathData { detail: format!("expected numeric coordinate at byte {start}") });
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(SvgIconError::InvalidPathData { detail: format!("malformed exponent in path number at byte {start}") });
            }
        }
        let raw_slice = self.bytes.get(start..self.pos).unwrap_or_default();
        let raw = std::str::from_utf8(raw_slice).map_err(|_| SvgIconError::InvalidPathData { detail: String::from("invalid UTF-8 in path") })?;
        let val: f64 = raw.parse().map_err(|_| SvgIconError::InvalidPathData { detail: format!("invalid path number `{raw}`") })?;
        if !val.is_finite() {
            return Err(SvgIconError::NonFiniteGeometry);
        }
        Ok(val)
    }

    fn next_coord_sep(&mut self) -> Result<f64, SvgIconError> {
        self.skip_wsp_comma();
        self.next_number()
    }

    fn next_flag(&mut self) -> Result<bool, SvgIconError> {
        self.skip_wsp_comma();
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.pos += 1;
                Ok(true)
            }
            _ => Err(SvgIconError::InvalidPathData { detail: format!("expected SVG arc flag `0` or `1` at byte {}", self.pos) }),
        }
    }

    fn push_cmd(&mut self, cmd: PathCmd) -> Result<(), SvgIconError> {
        if self.commands.len() >= MAX_PATH_ELEMENTS {
            return Err(SvgIconError::TooManyPathElements { count: self.commands.len() + 1, max_elements: MAX_PATH_ELEMENTS });
        }
        self.commands.push(cmd);
        Ok(())
    }

    /// Convert an SVG 1.1 Appendix F.6.5 elliptical arc endpoint parameterization into cubic
    /// Bezier segments (following F.6.5 / F.6.6 center parameterization and <= pi/2 splitting).
    #[allow(clippy::too_many_arguments)]
    fn push_svg_arc(&mut self, rx_in: f64, ry_in: f64, x_rot_deg: f64, large_arc: bool, sweep: bool, x2: f64, y2: f64) -> Result<(), SvgIconError> {
        let x1 = self.cur_x;
        let y1 = self.cur_y;
        let _ = (
            validate_coord(x1)?,
            validate_coord(y1)?,
            validate_coord(rx_in)?,
            validate_coord(ry_in)?,
            validate_coord(x_rot_deg)?,
            validate_coord(x2)?,
            validate_coord(y2)?,
        );
        if (x1 - x2).abs() <= 1e-12 && (y1 - y2).abs() <= 1e-12 {
            return Ok(());
        }
        let mut rx = rx_in.abs();
        let mut ry = ry_in.abs();
        if rx <= 1e-12 || ry <= 1e-12 {
            return self.push_cmd(PathCmd::LineTo(PointPt::new(x2, y2)));
        }

        let phi = (x_rot_deg % 360.0).to_radians();
        let (sin_phi, cos_phi) = phi.sin_cos();
        let dx2 = (x1 - x2) * 0.5;
        let dy2 = (y1 - y2) * 0.5;
        let x1p = cos_phi * dx2 + sin_phi * dy2;
        let y1p = -sin_phi * dx2 + cos_phi * dy2;

        let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
        if !lambda.is_finite() {
            return Err(SvgIconError::NonFiniteGeometry);
        }
        if lambda > 1.0 {
            let scale = lambda.sqrt();
            rx *= scale;
            ry *= scale;
        }

        let rx_sq = rx * rx;
        let ry_sq = ry * ry;
        let x1p_sq = x1p * x1p;
        let y1p_sq = y1p * y1p;
        let den = rx_sq * y1p_sq + ry_sq * x1p_sq;
        if !den.is_finite() || den <= 1e-24 {
            return self.push_cmd(PathCmd::LineTo(PointPt::new(x2, y2)));
        }
        let num = (rx_sq * ry_sq - den).max(0.0);
        let sign = if large_arc == sweep { -1.0 } else { 1.0 };
        let factor = sign * (num / den).sqrt();
        let cxp = factor * (rx * y1p / ry);
        let cyp = -factor * (ry * x1p / rx);

        let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) * 0.5;
        let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) * 0.5;

        let ux = (x1p - cxp) / rx;
        let uy = (y1p - cyp) / ry;
        let vx = (-x1p - cxp) / rx;
        let vy = (-y1p - cyp) / ry;

        let theta1 = uy.atan2(ux);
        let mut dtheta = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if !sweep && dtheta > 0.0 {
            dtheta -= std::f64::consts::TAU;
        } else if sweep && dtheta < 0.0 {
            dtheta += std::f64::consts::TAU;
        }

        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let segs = ((dtheta.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).clamp_or_lo(1, 8);
        #[allow(clippy::cast_precision_loss)]
        let delta = dtheta / (segs as f64);
        let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

        let map_unit = |qx: f64, qy: f64| -> PointPt {
            PointPt::new(cx + cos_phi * (rx * qx) - sin_phi * (ry * qy), cy + sin_phi * (rx * qx) + cos_phi * (ry * qy))
        };

        for i in 0..segs {
            #[allow(clippy::cast_precision_loss)]
            let t0 = theta1 + (i as f64) * delta;
            let t1 = t0 + delta;
            let (s0, c0) = t0.sin_cos();
            let (s1, c1) = t1.sin_cos();
            let c1_pt = map_unit(c0 - alpha * s0, s0 + alpha * c0);
            let c2_pt = map_unit(c1 + alpha * s1, s1 - alpha * c1);
            let to = if i + 1 == segs { PointPt::new(x2, y2) } else { map_unit(c1, s1) };
            self.push_cmd(PathCmd::CubicTo { c1: c1_pt, c2: c2_pt, to })?;
        }
        Ok(())
    }

    fn parse(mut self) -> Result<Path2D, SvgIconError> {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return Ok(Path2D::new());
        }
        if !matches!(self.peek(), Some(b'M' | b'm')) {
            return Err(SvgIconError::InvalidPathData { detail: String::from("SVG path data must start with `M` or `m`") });
        }

        loop {
            self.skip_ws();
            let Some(cmd) = self.peek() else { break };
            self.pos += 1;
            match cmd {
                b'M' | b'm' => {
                    let rel = cmd == b'm';
                    let mut x = self.next_number()?;
                    let mut y = self.next_coord_sep()?;
                    if rel {
                        x += self.cur_x;
                        y += self.cur_y;
                    }
                    self.cur_x = x;
                    self.cur_y = y;
                    self.start_x = x;
                    self.start_y = y;
                    self.last_cubic_ctrl = None;
                    self.last_quad_ctrl = None;
                    self.push_cmd(PathCmd::MoveTo(PointPt::new(x, y)))?;
                    while self.has_more_coords()? {
                        let mut lx = self.next_number()?;
                        let mut ly = self.next_coord_sep()?;
                        if rel {
                            lx += self.cur_x;
                            ly += self.cur_y;
                        }
                        self.cur_x = lx;
                        self.cur_y = ly;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(lx, ly)))?;
                    }
                }
                b'L' | b'l' => {
                    let rel = cmd == b'l';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x = self.next_number()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.cur_x = x;
                        self.cur_y = y;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(x, y)))?;
                    }
                }
                b'H' | b'h' => {
                    let rel = cmd == b'h';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x = self.next_number()?;
                        if rel {
                            x += self.cur_x;
                        }
                        self.cur_x = x;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(x, self.cur_y)))?;
                    }
                }
                b'V' | b'v' => {
                    let rel = cmd == b'v';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut y = self.next_number()?;
                        if rel {
                            y += self.cur_y;
                        }
                        self.cur_y = y;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(self.cur_x, y)))?;
                    }
                }
                b'C' | b'c' => {
                    let rel = cmd == b'c';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x1 = self.next_number()?;
                        let mut y1 = self.next_coord_sep()?;
                        let mut x2 = self.next_coord_sep()?;
                        let mut y2 = self.next_coord_sep()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x1 += self.cur_x;
                            y1 += self.cur_y;
                            x2 += self.cur_x;
                            y2 += self.cur_y;
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_cubic_ctrl = Some((x2, y2));
                        self.last_quad_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::CubicTo { c1: PointPt::new(x1, y1), c2: PointPt::new(x2, y2), to: PointPt::new(x, y) })?;
                    }
                }
                b'S' | b's' => {
                    let rel = cmd == b's';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let (x1, y1) = match self.last_cubic_ctrl {
                            Some((cx, cy)) => (2.0 * self.cur_x - cx, 2.0 * self.cur_y - cy),
                            None => (self.cur_x, self.cur_y),
                        };
                        let mut x2 = self.next_number()?;
                        let mut y2 = self.next_coord_sep()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x2 += self.cur_x;
                            y2 += self.cur_y;
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_cubic_ctrl = Some((x2, y2));
                        self.last_quad_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::CubicTo { c1: PointPt::new(x1, y1), c2: PointPt::new(x2, y2), to: PointPt::new(x, y) })?;
                    }
                }
                b'Q' | b'q' => {
                    let rel = cmd == b'q';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x1 = self.next_number()?;
                        let mut y1 = self.next_coord_sep()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x1 += self.cur_x;
                            y1 += self.cur_y;
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_quad_ctrl = Some((x1, y1));
                        self.last_cubic_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::QuadTo { control: PointPt::new(x1, y1), to: PointPt::new(x, y) })?;
                    }
                }
                b'T' | b't' => {
                    let rel = cmd == b't';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let (x1, y1) = match self.last_quad_ctrl {
                            Some((cx, cy)) => (2.0 * self.cur_x - cx, 2.0 * self.cur_y - cy),
                            None => (self.cur_x, self.cur_y),
                        };
                        let mut x = self.next_number()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_quad_ctrl = Some((x1, y1));
                        self.last_cubic_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::QuadTo { control: PointPt::new(x1, y1), to: PointPt::new(x, y) })?;
                    }
                }
                b'A' | b'a' => {
                    let rel = cmd == b'a';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let rx = self.next_number()?;
                        let ry = self.next_coord_sep()?;
                        let x_rot = self.next_coord_sep()?;
                        let large_arc = self.next_flag()?;
                        let sweep = self.next_flag()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.push_svg_arc(rx, ry, x_rot, large_arc, sweep, x, y)?;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                    }
                }
                b'Z' | b'z' => {
                    self.push_cmd(PathCmd::Close)?;
                    self.cur_x = self.start_x;
                    self.cur_y = self.start_y;
                    self.last_cubic_ctrl = None;
                    self.last_quad_ctrl = None;
                }
                other => {
                    return Err(SvgIconError::InvalidPathData { detail: format!("unexpected SVG path token `{}`", other as char) });
                }
            }
        }
        Ok(Path2D { commands: self.commands })
    }
}

fn parse_svg_path_data(d: &str) -> Result<Path2D, SvgIconError> {
    SvgPathParser::new(d).parse()
}

fn shape_to_path(tag: &str, attrs: &[(String, String)]) -> Result<Option<(Path2D, bool)>, SvgIconError> {
    match tag {
        "path" => {
            let d = attr_value(attrs, "d").ok_or_else(|| SvgIconError::InvalidPathData { detail: String::from("missing `d` attribute") })?;
            let path = parse_svg_path_data(d)?;
            validate_path(&path)?;
            Ok((!path.is_empty()).then_some((path, true)))
        }
        "circle" => {
            let cx = attr_value(attrs, "cx").map_or(Ok(0.0), |v| parse_svg_number("cx", v))?;
            let cy = attr_value(attrs, "cy").map_or(Ok(0.0), |v| parse_svg_number("cy", v))?;
            let r = attr_value(attrs, "r").map_or(Ok(0.0), |v| parse_non_negative_number("r", v))?;
            if r <= 0.0 {
                return Ok(None);
            }
            let path = ellipse_path(cx, cy, r, r);
            validate_path(&path)?;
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
            let path = ellipse_path(cx, cy, rx, ry);
            validate_path(&path)?;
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
            let path = build_rounded_rect_path(x, y, w, h, raw_rx.min(w * 0.5), raw_ry.min(h * 0.5));
            validate_path(&path)?;
            Ok(Some((path, true)))
        }
        "line" => {
            let x1 = attr_value(attrs, "x1").map_or(Ok(0.0), |v| parse_svg_number("x1", v))?;
            let y1 = attr_value(attrs, "y1").map_or(Ok(0.0), |v| parse_svg_number("y1", v))?;
            let x2 = attr_value(attrs, "x2").map_or(Ok(0.0), |v| parse_svg_number("x2", v))?;
            let y2 = attr_value(attrs, "y2").map_or(Ok(0.0), |v| parse_svg_number("y2", v))?;
            let path = Path2D::line(PointPt::new(x1, y1), PointPt::new(x2, y2));
            validate_path(&path)?;
            Ok(Some((path, false)))
        }
        "polyline" | "polygon" => {
            let raw =
                attr_value(attrs, "points").ok_or_else(|| SvgIconError::InvalidPoints { detail: String::from("missing `points` attribute") })?;
            let pts = parse_points_list(raw)?;
            let Some(&first) = pts.first() else {
                return Ok(None);
            };
            let mut commands = Vec::with_capacity(pts.len() + usize::from(tag == "polygon"));
            commands.push(PathCmd::MoveTo(first));
            for &pt in pts.get(1..).unwrap_or_default() {
                commands.push(PathCmd::LineTo(pt));
            }
            if tag == "polygon" {
                commands.push(PathCmd::Close);
            }
            let path = Path2D { commands };
            validate_path(&path)?;
            Ok(Some((path, true)))
        }
        _ => Err(SvgIconError::UnsupportedElement { tag: tag.to_owned() }),
    }
}

fn resolve_svg_view_box(attrs: &[(String, String)]) -> Result<RectPt, SvgIconError> {
    if let Some(vb_raw) = attr_value(attrs, "viewBox") {
        return parse_view_box(vb_raw);
    }
    if let (Some(w_raw), Some(h_raw)) = (attr_value(attrs, "width"), attr_value(attrs, "height")) {
        let w = parse_non_negative_number("width", w_raw)?;
        let h = parse_non_negative_number("height", h_raw)?;
        if w >= MIN_VIEWBOX_EXTENT && h >= MIN_VIEWBOX_EXTENT {
            return Ok(RectPt { x: 0.0, y: 0.0, width: w, height: h });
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
    view_box: Option<RectPt>,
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
                let parent = self.style_stack.last().cloned().unwrap_or_default();
                let next = apply_presentation_attrs(parent, &attrs)?;
                if !is_empty {
                    self.push_style(next)?;
                }
                Ok(())
            }
            "svg" => Err(SvgIconError::UnsupportedElement { tag }),
            _ => {
                let parent = self.style_stack.last().cloned().unwrap_or_default();
                let style = apply_presentation_attrs(parent, &attrs)?;
                if !is_empty {
                    self.push_style(style.clone())?;
                }
                if let Some((path, can_fill)) = shape_to_path(tag.as_str(), &attrs)? {
                    let fill = if can_fill { style.resolve_fill() } else { None };
                    let stroke = style.resolve_stroke();
                    // Skip invisible elements such as the base set's `<rect width="256" height="256" fill="none"/>`.
                    if fill.is_some() || stroke.is_some() {
                        self.total_path_elements = self.total_path_elements.saturating_add(path.commands.len());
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

/// Parse an SVG icon document into bounded [`Path2D`] draw commands.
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
