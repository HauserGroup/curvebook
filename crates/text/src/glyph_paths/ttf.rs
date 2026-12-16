use std::cell::Cell;
use std::sync::Arc;

use read_fonts::model::Error as FontModelError;
use read_fonts::ps::cff::CffFontRef;
use read_fonts::ps::cff::blend::BlendState;
use read_fonts::ps::cff::index::Index;
use read_fonts::ps::charstring::{self, CharstringContext, CharstringKind};
use read_fonts::tables::glyf::{Glyf, Glyph};
use read_fonts::tables::loca::Loca;
use read_fonts::types::{GlyphId, Tag};
use read_fonts::{FontRef, TableProvider};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::pen::PathStyle;
use skrifa::outline::{DrawSettings, OutlineGlyphCollection, OutlineGlyphFormat, OutlinePen};

use crate::metrics::TrueTypeFont;
use crate::shaping::cached_unit_em_outline_for_ttf;

use super::GlyphOutlineCmd;

const MAX_TTF_CONTOURS: usize = 256;
const MAX_TTF_POINTS: usize = 4096;
const MAX_TTF_TOTAL_POINTS: usize = 16_384;
const MAX_TTF_TOTAL_COMPONENTS: usize = 256;
const MAX_TTF_COMPONENT_DEPTH: usize = 8;
const MAX_CFF_SUBR_CALLS: usize = 1024;
const MAX_CFF_TOTAL_BYTECODE: usize = 65_536;

#[derive(Debug)]
struct GlyfBudgetState {
    remaining_components: usize,
    remaining_points: usize,
    active_gids: [u16; MAX_TTF_COMPONENT_DEPTH],
}

impl GlyfBudgetState {
    const fn new() -> Self {
        Self { remaining_components: MAX_TTF_TOTAL_COMPONENTS, remaining_points: MAX_TTF_TOTAL_POINTS, active_gids: [0; MAX_TTF_COMPONENT_DEPTH] }
    }

    fn consume_component(&mut self) -> Option<()> {
        self.remaining_components = self.remaining_components.checked_sub(1)?;
        Some(())
    }

    fn consume_points(&mut self, points: usize) -> Option<()> {
        self.remaining_points = self.remaining_points.checked_sub(points)?;
        Some(())
    }
}

/// Decode a single glyph's SFNT outline (`glyf`, `CFF`, or `CFF2`) from `ttf` into Y-down `GlyphOutlineCmd`s.
/// Returns `None` if `ch` is not mapped in `cmap`, `ttf` lacks outline tables, or decoding
/// exceeds depth, cycle, component, or point budgets.
#[must_use]
pub fn outline_ttf_glyph(
    ttf: &TrueTypeFont<'_>,
    ch: char,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    italic_slant: bool,
) -> Option<Vec<GlyphOutlineCmd>> {
    let gid = ttf.glyph_id(ch)?;
    outline_ttf_glyph_cached_by_gid(ttf, gid, origin_x_pt, origin_y_pt, font_size_pt, italic_slant)
}

pub(super) fn outline_ttf_glyph_cached_by_gid(
    ttf: &TrueTypeFont<'_>,
    gid: u16,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    italic_slant: bool,
) -> Option<Vec<GlyphOutlineCmd>> {
    if !origin_x_pt.is_finite() || !origin_y_pt.is_finite() || !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return None;
    }
    let unit_cmds = cached_unit_em_outline_for_ttf(ttf, gid)?;
    materialize_unit_em_outline(&unit_cmds, origin_x_pt, origin_y_pt, font_size_pt, italic_slant)
}

pub(crate) fn outline_ttf_glyph_unit_em_by_gid(ttf: &TrueTypeFont<'_>, gid: u16) -> Option<Arc<[GlyphOutlineCmd]>> {
    let cmds = outline_ttf_glyph_by_gid(ttf, gid, 0.0, 0.0, 1.0, false)?;
    Some(Arc::from(cmds))
}

pub(crate) fn materialize_unit_em_outline(
    unit_cmds: &[GlyphOutlineCmd],
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    italic_slant: bool,
) -> Option<Vec<GlyphOutlineCmd>> {
    if !origin_x_pt.is_finite() || !origin_y_pt.is_finite() || !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return None;
    }
    let slant = if italic_slant { 0.2125 } else { 0.0 };
    let map = |ux: f64, uy: f64| -> Option<(f64, f64)> {
        let x_pt = origin_x_pt + (ux - uy * slant) * font_size_pt;
        let y_pt = origin_y_pt + uy * font_size_pt;
        (x_pt.is_finite() && y_pt.is_finite()).then_some((x_pt, y_pt))
    };
    let mut out = Vec::with_capacity(unit_cmds.len());
    for &cmd in unit_cmds {
        match cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                let (x_pt, y_pt) = map(x_pt, y_pt)?;
                out.push(GlyphOutlineCmd::MoveTo { x_pt, y_pt });
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                let (x_pt, y_pt) = map(x_pt, y_pt)?;
                out.push(GlyphOutlineCmd::LineTo { x_pt, y_pt });
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                let (cx_pt, cy_pt) = map(cx_pt, cy_pt)?;
                let (x_pt, y_pt) = map(x_pt, y_pt)?;
                out.push(GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt });
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                let (c1x_pt, c1y_pt) = map(c1x_pt, c1y_pt)?;
                let (c2x_pt, c2y_pt) = map(c2x_pt, c2y_pt)?;
                let (x_pt, y_pt) = map(x_pt, y_pt)?;
                out.push(GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt });
            }
            GlyphOutlineCmd::Close => out.push(GlyphOutlineCmd::Close),
        }
    }
    Some(out)
}

pub(super) fn outline_ttf_glyph_by_gid(
    ttf: &TrueTypeFont<'_>,
    gid: u16,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    italic_slant: bool,
) -> Option<Vec<GlyphOutlineCmd>> {
    if !origin_x_pt.is_finite() || !origin_y_pt.is_finite() || !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return None;
    }
    let upem = f64::from(ttf.units_per_em());
    if upem <= 0.0 {
        return None;
    }
    let font_ref = ttf.font_ref();
    let outlines = OutlineGlyphCollection::new(font_ref);
    let format = outlines.format()?;
    let mut cmds = Vec::new();
    let mut pen = GlyphOutlinePen {
        origin_x: origin_x_pt,
        origin_y: origin_y_pt,
        scale: font_size_pt / upem,
        slant: if italic_slant { 0.2125 } else { 0.0 },
        contour_start: None,
        last_was_line_to: false,
        contours: 0,
        segments: 0,
        failed: false,
        out: &mut cmds,
    };
    match format {
        OutlineGlyphFormat::Cff => {
            draw_cff_outline_checked(font_ref, &outlines, gid, ttf.units_per_em(), false, &mut pen)?;
        }
        OutlineGlyphFormat::Cff2 => {
            draw_cff_outline_checked(font_ref, &outlines, gid, ttf.units_per_em(), true, &mut pen)?;
        }
        OutlineGlyphFormat::Glyf => {
            validate_glyf_budgets(font_ref, gid, ttf.index_to_loc_format() == 1)?;
            let outline_glyph = outlines.get(GlyphId::from(gid))?;
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default()).with_path_style(PathStyle::HarfBuzz);
            outline_glyph.draw(settings, &mut pen).ok()?;
        }
        _ => {
            if ttf.has_glyf_outlines() {
                validate_glyf_budgets(font_ref, gid, ttf.index_to_loc_format() == 1)?;
            }
            let outline_glyph = outlines.get(GlyphId::from(gid))?;
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default()).with_path_style(PathStyle::HarfBuzz);
            outline_glyph.draw(settings, &mut pen).ok()?;
        }
    }
    if pen.failed {
        return None;
    }
    Some(cmds)
}

fn validate_glyf_budgets(font: &FontRef<'_>, gid: u16, is_long_loca: bool) -> Option<()> {
    let loca = font.loca(Some(is_long_loca)).ok()?;
    let glyf = font.glyf().ok()?;
    let mut state = GlyfBudgetState::new();
    validate_glyf_budgets_rec(&loca, &glyf, gid, 0, &mut state)
}

fn validate_glyf_budgets_rec(loca: &Loca<'_>, glyf: &Glyf<'_>, gid: u16, depth: usize, state: &mut GlyfBudgetState) -> Option<()> {
    if depth >= MAX_TTF_COMPONENT_DEPTH {
        return None;
    }
    if state.active_gids.get(..depth)?.contains(&gid) {
        return None;
    }
    state.consume_component()?;
    let Some(glyph) = loca.get_glyf(GlyphId::from(gid), glyf).ok()? else {
        return Some(());
    };
    match glyph {
        Glyph::Simple(simple) => {
            let num_contours = simple.number_of_contours();
            if num_contours == 0 {
                return Some(());
            }
            let count = usize::try_from(num_contours).ok()?;
            let end_pts = simple.end_pts_of_contours();
            if count > MAX_TTF_CONTOURS || end_pts.len() != count {
                return None;
            }
            let points = simple.num_points();
            if points > MAX_TTF_POINTS {
                return None;
            }
            state.consume_points(points)
        }
        Glyph::Composite(composite) => {
            *state.active_gids.get_mut(depth)? = gid;
            for (comp_gid, _) in composite.component_glyphs_and_flags() {
                let comp_gid_u16 = u16::try_from(comp_gid.to_u32()).ok()?;
                validate_glyf_budgets_rec(loca, glyf, comp_gid_u16, depth + 1, state)?;
            }
            Some(())
        }
    }
}

struct BoundedCharstringContext<'a> {
    inner: (&'a [u8], &'a Index<'a>, &'a Index<'a>, &'a Index<'a>),
    remaining_calls: Cell<usize>,
    remaining_bytes: Cell<usize>,
}

impl BoundedCharstringContext<'_> {
    fn consume_call(&self, bytes_len: usize) -> Result<(), FontModelError> {
        let calls = self.remaining_calls.get();
        if calls == 0 {
            return Err(FontModelError::LimitExceeded);
        }
        self.remaining_calls.set(calls - 1);
        let rem = self.remaining_bytes.get();
        let Some(next_rem) = rem.checked_sub(bytes_len) else {
            return Err(FontModelError::LimitExceeded);
        };
        self.remaining_bytes.set(next_rem);
        Ok(())
    }
}

impl CharstringContext for BoundedCharstringContext<'_> {
    fn kind(&self) -> CharstringKind {
        CharstringKind::Type2
    }

    fn seac_components(&self, base_code: i32, accent_code: i32) -> Result<[&[u8]; 2], FontModelError> {
        let [base, accent] = self.inner.seac_components(base_code, accent_code)?;
        self.consume_call(base.len().saturating_add(accent.len()))?;
        Ok([base, accent])
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], FontModelError> {
        let subr = self.inner.global_subr(index)?;
        self.consume_call(subr.len())?;
        Ok(subr)
    }

    fn subr(&self, index: i32) -> Result<&[u8], FontModelError> {
        let subr = self.inner.subr(index)?;
        self.consume_call(subr.len())?;
        Ok(subr)
    }
}

struct NullOutlinePen;

impl OutlinePen for NullOutlinePen {
    fn move_to(&mut self, _x: f32, _y: f32) {}
    fn line_to(&mut self, _x: f32, _y: f32) {}
    fn quad_to(&mut self, _cx0: f32, _cy0: f32, _x: f32, _y: f32) {}
    fn curve_to(&mut self, _cx0: f32, _cy0: f32, _cx1: f32, _cy1: f32, _x: f32, _y: f32) {}
    fn close(&mut self) {}
}

fn draw_cff_outline_checked(
    font: &FontRef<'_>,
    outlines: &OutlineGlyphCollection<'_>,
    gid: u16,
    upem: u16,
    is_cff2: bool,
    pen: &mut GlyphOutlinePen<'_>,
) -> Option<()> {
    let table_bytes = if is_cff2 { font.table_data(Tag::new(b"CFF2"))?.as_bytes() } else { font.table_data(Tag::new(b"CFF "))?.as_bytes() };
    let cff = if is_cff2 {
        CffFontRef::new_cff2(table_bytes, Some(i32::from(upem))).ok()?
    } else {
        CffFontRef::new_cff(table_bytes, 0, Some(i32::from(upem))).ok()?
    };
    let gid_t = GlyphId::from(gid);
    let subfont_idx = cff.subfont_index(gid_t)?;
    let subfont = cff.subfont(subfont_idx, &[]).ok()?;
    let charstrings = cff.charstrings();
    let charstring_data = charstrings.get(usize::from(gid))?;
    let remaining_bytes = MAX_CFF_TOTAL_BYTECODE.checked_sub(charstring_data.len())?;
    let local_subrs = if subfont.subrs_offset() != 0 {
        let subr_slice = cff.data().get(usize::try_from(subfont.subrs_offset()).ok()?..)?;
        Index::new(subr_slice, is_cff2).ok()?
    } else {
        Index::Empty
    };
    let blend = cff.var_store().and_then(|store| BlendState::new(store.clone(), &[], subfont.vs_index()).ok());
    let ctx = BoundedCharstringContext {
        inner: (cff.data(), charstrings, cff.global_subrs(), &local_subrs),
        remaining_calls: Cell::new(MAX_CFF_SUBR_CALLS),
        remaining_bytes: Cell::new(remaining_bytes),
    };
    if cff.matrix().is_some() || subfont.matrix().is_some() {
        // Custom CFF FontMatrix (e.g., CID-keyed CJK or oblique subfonts): validate subroutine and
        // bytecode budgets first, then delegate to skrifa so the FontMatrix transform is applied.
        let mut null_pen = NullOutlinePen;
        charstring::evaluate(&ctx, blend, charstring_data, &mut null_pen).ok()?;
        let outline_glyph = outlines.get(gid_t)?;
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default()).with_path_style(PathStyle::HarfBuzz);
        outline_glyph.draw(settings, pen).ok()?;
    } else {
        charstring::evaluate(&ctx, blend, charstring_data, pen).ok()?;
    }
    (!pen.failed).then_some(())
}

struct GlyphOutlinePen<'a> {
    origin_x: f64,
    origin_y: f64,
    scale: f64,
    slant: f64,
    contour_start: Option<(f64, f64)>,
    last_was_line_to: bool,
    contours: usize,
    segments: usize,
    failed: bool,
    out: &'a mut Vec<GlyphOutlineCmd>,
}

impl GlyphOutlinePen<'_> {
    fn map_pt(&self, fx: f32, fy: f32) -> Option<(f64, f64)> {
        let x = f64::from(fx);
        let y = f64::from(fy);
        let mx = self.origin_x + (x + y * self.slant) * self.scale;
        let my = self.origin_y - y * self.scale;
        (mx.is_finite() && my.is_finite()).then_some((mx, my))
    }

    fn consume_segment(&mut self, is_contour_start: bool) -> bool {
        if self.failed {
            return false;
        }
        if is_contour_start {
            self.contours = self.contours.saturating_add(1);
            if self.contours > MAX_TTF_CONTOURS {
                self.failed = true;
                return false;
            }
        }
        self.segments = self.segments.saturating_add(1);
        if self.segments > MAX_TTF_TOTAL_POINTS {
            self.failed = true;
            return false;
        }
        true
    }
}

impl OutlinePen for GlyphOutlinePen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        if !self.consume_segment(true) {
            return;
        }
        let Some((x_pt, y_pt)) = self.map_pt(x, y) else {
            self.failed = true;
            return;
        };
        self.contour_start = Some((x_pt, y_pt));
        self.last_was_line_to = false;
        self.out.push(GlyphOutlineCmd::MoveTo { x_pt, y_pt });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if !self.consume_segment(false) {
            return;
        }
        let Some((x_pt, y_pt)) = self.map_pt(x, y) else {
            self.failed = true;
            return;
        };
        self.last_was_line_to = true;
        self.out.push(GlyphOutlineCmd::LineTo { x_pt, y_pt });
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        if !self.consume_segment(false) {
            return;
        }
        let (Some((cx_pt, cy_pt)), Some((x_pt, y_pt))) = (self.map_pt(cx0, cy0), self.map_pt(x, y)) else {
            self.failed = true;
            return;
        };
        self.last_was_line_to = false;
        self.out.push(GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt });
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        if !self.consume_segment(false) {
            return;
        }
        let (Some((c1x_pt, c1y_pt)), Some((c2x_pt, c2y_pt)), Some((x_pt, y_pt))) = (self.map_pt(cx0, cy0), self.map_pt(cx1, cy1), self.map_pt(x, y))
        else {
            self.failed = true;
            return;
        };
        self.last_was_line_to = false;
        self.out.push(GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt });
    }

    fn close(&mut self) {
        if self.failed {
            return;
        }
        if let Some((sx, sy)) = self.contour_start.take()
            && self.last_was_line_to
        {
            self.out.push(GlyphOutlineCmd::LineTo { x_pt: sx, y_pt: sy });
        }
        self.last_was_line_to = false;
        self.out.push(GlyphOutlineCmd::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyf_budget_state_enforces_component_and_point_limits() {
        let mut comp_budget = GlyfBudgetState::new();
        for _ in 0..MAX_TTF_TOTAL_COMPONENTS {
            assert_eq!(comp_budget.consume_component(), Some(()));
        }
        assert_eq!(comp_budget.remaining_components, 0);
        assert_eq!(comp_budget.consume_component(), None);

        let mut pt_budget = GlyfBudgetState::new();
        assert_eq!(pt_budget.consume_points(MAX_TTF_TOTAL_POINTS - 10), Some(()));
        assert_eq!(pt_budget.remaining_points, 10);
        assert_eq!(pt_budget.consume_points(11), None);
        assert_eq!(pt_budget.consume_points(10), Some(()));
        assert_eq!(pt_budget.remaining_points, 0);
        assert_eq!(pt_budget.consume_points(1), None);
    }

    #[test]
    fn bounded_charstring_context_enforces_call_and_byte_limits() {
        let empty = Index::Empty;

        let byte_limited =
            BoundedCharstringContext { inner: (&[], &empty, &empty, &empty), remaining_calls: Cell::new(10), remaining_bytes: Cell::new(8) };
        assert_eq!(byte_limited.consume_call(5), Ok(()));
        assert_eq!(byte_limited.remaining_calls.get(), 9);
        assert_eq!(byte_limited.remaining_bytes.get(), 3);
        assert!(matches!(byte_limited.consume_call(4), Err(FontModelError::LimitExceeded)));
        assert_eq!(byte_limited.consume_call(3), Ok(()));
        assert_eq!(byte_limited.remaining_bytes.get(), 0);

        let call_limited =
            BoundedCharstringContext { inner: (&[], &empty, &empty, &empty), remaining_calls: Cell::new(2), remaining_bytes: Cell::new(1024) };
        assert_eq!(call_limited.consume_call(1), Ok(()));
        assert_eq!(call_limited.consume_call(1), Ok(()));
        assert!(matches!(call_limited.consume_call(0), Err(FontModelError::LimitExceeded)));
    }
}
