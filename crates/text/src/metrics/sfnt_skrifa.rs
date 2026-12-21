//! `skrifa`-backed SFNT variable-axis and vertical-metric inspection helpers (`V5.8`).

/// Variable-font axis bounds and default value extracted from an SFNT `fvar` table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SfntVariationAxis {
    pub tag: [u8; 4],
    pub min_value: f32,
    pub default_value: f32,
    pub max_value: f32,
}

/// Vertical font metrics normalized by `units_per_em` for UI cap-height centring (`V5.8`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SfntVerticalMetricsEm {
    pub ascent_em: f32,
    pub descent_em: f32,
    pub leading_em: f32,
    pub cap_height_em: Option<f32>,
}

/// Inspect variable-font axes (`fvar`) on an SFNT or `.ttc` sub-face; returns empty on static or invalid faces.
#[must_use]
pub fn sfnt_variation_axes(sfnt_bytes: &[u8], face_index: u32) -> Vec<SfntVariationAxis> {
    use skrifa::MetadataProvider as _;

    let Ok(font) = skrifa::FontRef::from_index(sfnt_bytes, face_index) else {
        return Vec::new();
    };
    font.axes()
        .iter()
        .map(|axis| SfntVariationAxis {
            tag: axis.tag().into_bytes(),
            min_value: axis.min_value(),
            default_value: axis.default_value(),
            max_value: axis.max_value(),
        })
        .collect()
}

#[derive(Default)]
struct BoundsOutlinePen {
    max_y: Option<f32>,
}

impl BoundsOutlinePen {
    fn record_y(&mut self, y: f32) {
        if y.is_finite() {
            self.max_y = Some(self.max_y.map_or(y, |prev| prev.max(y)));
        }
    }
}

impl skrifa::outline::OutlinePen for BoundsOutlinePen {
    fn move_to(&mut self, _x: f32, y: f32) {
        self.record_y(y);
    }

    fn line_to(&mut self, _x: f32, y: f32) {
        self.record_y(y);
    }

    fn quad_to(&mut self, _cx0: f32, cy0: f32, _x: f32, y: f32) {
        self.record_y(cy0);
        self.record_y(y);
    }

    fn curve_to(&mut self, _cx0: f32, cy0: f32, _cx1: f32, cy1: f32, _x: f32, y: f32) {
        self.record_y(cy0);
        self.record_y(cy1);
        self.record_y(y);
    }

    fn close(&mut self) {}
}

/// Extract vertical alignment metrics in `em` units for `face_index` at `coords` (`V5.8`).
///
/// Falls back to measuring the uppercase `'H'` glyph outline height when `OS/2` omits `sCapHeight`.
#[must_use]
pub fn sfnt_vertical_metrics_em(sfnt_bytes: &[u8], face_index: u32, coords: &[([u8; 4], f32)]) -> Option<SfntVerticalMetricsEm> {
    use skrifa::MetadataProvider as _;

    let font = skrifa::FontRef::from_index(sfnt_bytes, face_index).ok()?;
    let location = font.axes().location(coords.iter().map(|(tag, val)| (skrifa::Tag::new(tag), *val)));
    let m = font.metrics(skrifa::instance::Size::unscaled(), &location);
    let upem = f32::from(m.units_per_em);
    if !upem.is_finite() || upem <= 0.0 {
        return None;
    }
    let mut cap_height_em = m.cap_height.filter(|v| v.is_finite() && *v > 0.0).map(|v| v / upem);
    if cap_height_em.is_none()
        && let Some(gid) = font.charmap().map('H')
        && let Some(glyph) = font.outline_glyphs().get(gid)
    {
        let mut pen = BoundsOutlinePen::default();
        if glyph.draw(skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), &location), &mut pen).is_ok() {
            cap_height_em = pen.max_y.filter(|v| v.is_finite() && *v > 0.0).map(|v| v / upem);
        }
    }
    Some(SfntVerticalMetricsEm { ascent_em: m.ascent / upem, descent_em: m.descent / upem, leading_em: m.leading / upem, cap_height_em })
}
