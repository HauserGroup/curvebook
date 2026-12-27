//! In-memory TrueType/OpenType font collection ([`FontBook`]) combining embedded fallbacks and
//! optional host system font faces for multi-script glyph shaping and rasterization.

use curvebook_palette::Rgba8;

#[derive(Debug, Clone)]
struct FontFaceEntry {
    name: String,
    bytes: std::sync::Arc<Vec<u8>>,
    sfnt_offset: usize,
}

const MAX_GLYPH_FACE_CACHE_ENTRIES: usize = 4096;

#[derive(Clone)]
struct GlyphFaceCache(std::sync::Arc<curvebook_platform::sync::Mutex<std::collections::HashMap<char, Option<usize>>>>);

impl GlyphFaceCache {
    fn new() -> Self {
        Self(std::sync::Arc::new(curvebook_platform::sync::Mutex::named("fontbook_glyph_face_cache", std::collections::HashMap::new())))
    }

    fn get(&self, ch: char) -> Option<Option<usize>> {
        self.0.lock().ok().and_then(|guard| guard.get(&ch).copied())
    }

    fn insert(&self, ch: char, face_idx: Option<usize>) {
        if let Ok(mut guard) = self.0.lock() {
            if guard.len() >= MAX_GLYPH_FACE_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(ch, face_idx);
        }
    }
}

impl std::fmt::Debug for GlyphFaceCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphFaceCache").finish_non_exhaustive()
    }
}

fn collect_font_entries_shared(path: &str, shared: std::sync::Arc<Vec<u8>>, out: &mut Vec<FontFaceEntry>) {
    let offsets: Vec<usize> = curvebook_text::TrueTypeFont::parse_collection(&shared).into_iter().map(|(off, _)| off).collect();
    if offsets.is_empty() {
        return;
    }
    let multi = offsets.len() > 1;
    for (idx, sfnt_offset) in offsets.into_iter().enumerate() {
        let name = if multi && idx > 0 { format!("{path}#{idx}") } else { path.to_owned() };
        out.push(FontFaceEntry { name, bytes: std::sync::Arc::clone(&shared), sfnt_offset });
    }
}

fn collect_font_entries(path: &str, bytes: Vec<u8>, out: &mut Vec<FontFaceEntry>) {
    let shared: std::sync::Arc<Vec<u8>> = std::sync::Arc::new(bytes);
    collect_font_entries_shared(path, shared, out);
}

/// In-memory TrueType/OpenType font collection combining embedded fallbacks and optional
/// host system font faces for multi-script glyph shaping and rasterization.
#[derive(Debug, Clone)]
pub struct FontBook {
    faces: Vec<FontFaceEntry>,
    glyph_face_cache: GlyphFaceCache,
}

impl Default for FontBook {
    fn default() -> Self {
        Self::with_embedded_fallback()
    }
}

impl FontBook {
    /// Load bundled fonts (when compiled with `bundled-fonts`) plus the deterministic minimal TTF fallback.
    #[must_use]
    pub fn with_embedded_fallback() -> Self {
        let mut faces = Vec::new();
        if crate::bundled_fonts_enabled() && curvebook_text::has_bundled_fonts_feature() {
            for &(name, bytes) in curvebook_text::UI_FONTS {
                if !name.is_empty() && curvebook_text::TrueTypeFont::parse(bytes).is_some() {
                    faces.push(FontFaceEntry { name: name.to_owned(), bytes: std::sync::Arc::new(bytes.to_vec()), sfnt_offset: 0 });
                }
            }
        }
        let minimal = curvebook_text::build_minimal_truetype_font();
        if curvebook_text::TrueTypeFont::parse(&minimal).is_some() {
            faces.push(FontFaceEntry { name: String::from("CurveBook Minimal Fallback"), bytes: std::sync::Arc::new(minimal), sfnt_offset: 0 });
        }
        Self { faces, glyph_face_cache: GlyphFaceCache::new() }
    }

    /// Construct a [`FontBook`] probing optional `CURVEBOOK_FONTS_DIR` and standard host OS system
    /// TrueType/OpenType font files when available on native targets, always retaining the embedded
    /// fallback faces.
    #[must_use]
    pub fn with_system_and_fallback() -> Self {
        let mut book = Self::with_embedded_fallback();
        let mut host_entries = Vec::new();
        for font in crate::font_discovery::cached_host_fonts() {
            collect_font_entries_shared(&font.label, std::sync::Arc::clone(&font.bytes), &mut host_entries);
        }
        if !host_entries.is_empty() {
            book.faces.splice(0..0, host_entries);
        }
        let _ = book.load_env_fonts_dir();
        book
    }

    /// Probe `.ttf` / `.otf` / `.ttc` / `.otc` files from `CURVEBOOK_FONTS_DIR` when set on native targets,
    /// using the shared manifest + bounded recursive discovery pipeline (`CB-407`, `CB-436`, `CB-488`).
    pub fn load_env_fonts_dir(&mut self) -> usize {
        let Some(dir_os) = std::env::var_os("CURVEBOOK_FONTS_DIR").filter(|v| !v.is_empty()) else {
            return 0;
        };
        self.load_env_fonts_from_dir(std::path::Path::new(&dir_os))
    }

    /// Probe bounded SFNT font files from an explicit override directory (supporting `fonts/manifest.txt`,
    /// `manifest.txt`, and bounded recursive traversal with symlink containment checks).
    pub fn load_env_fonts_from_dir(&mut self, dir: &std::path::Path) -> usize {
        let discovered = crate::font_discovery::discover_env_fonts_in_dir(dir);
        let mut prepended = Vec::new();
        for font in discovered {
            collect_font_entries_shared(&font.label, font.bytes, &mut prepended);
        }
        let loaded = prepended.len();
        if loaded > 0 {
            self.faces.splice(0..0, prepended);
            self.glyph_face_cache = GlyphFaceCache::new();
        }
        loaded
    }

    /// Parse and prepend a single SFNT or `.ttc` TrueType collection from raw `bytes`,
    /// returning how many sub-faces were registered.
    pub fn prepend_font_bytes(&mut self, name: &str, bytes: Vec<u8>) -> usize {
        let mut out = Vec::new();
        collect_font_entries(name, bytes, &mut out);
        let count = out.len();
        if count > 0 {
            self.faces.splice(0..0, out);
            self.glyph_face_cache = GlyphFaceCache::new();
        }
        count
    }

    /// Read and register valid SFNT/TrueType or `.ttc` collection faces from explicit `paths`,
    /// prepending them ahead of fallbacks within bounded file-count and aggregate byte budgets.
    pub fn load_host_font_paths(&mut self, paths: &[&str]) -> usize {
        let mut prepended = Vec::new();
        let mut files_loaded = 0usize;
        let mut remaining_budget = crate::font_discovery::MAX_TOTAL_FONT_BYTES;
        for &path in paths {
            if files_loaded >= crate::font_discovery::MAX_ENV_FONT_FILES || remaining_budget == 0 {
                break;
            }
            let Some(bytes) = crate::font_discovery::read_font_bytes_bounded(std::path::Path::new(path), &mut remaining_budget, false) else {
                continue;
            };
            files_loaded += 1;
            collect_font_entries_shared(path, bytes, &mut prepended);
        }
        let loaded = prepended.len();
        if loaded > 0 {
            self.faces.splice(0..0, prepended);
            self.glyph_face_cache = GlyphFaceCache::new();
        }
        loaded
    }

    /// Names/paths of loaded font faces in priority order.
    #[must_use]
    pub fn face_names(&self) -> Vec<&str> {
        self.faces.iter().map(|entry| entry.name.as_str()).collect()
    }

    /// Parse all loaded faces as zero-copy [`curvebook_text::TrueTypeFont`] readers.
    #[must_use]
    pub fn parsed_faces(&self) -> Vec<(&str, curvebook_text::TrueTypeFont<'_>)> {
        self.faces
            .iter()
            .filter_map(|entry| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset).map(|ttf| (entry.name.as_str(), ttf)))
            .collect()
    }

    /// Parse the face at `index` in priority order (supporting both standalone SFNT and `.ttc` sub-faces).
    #[must_use]
    pub fn parsed_face(&self, index: usize) -> Option<curvebook_text::TrueTypeFont<'_>> {
        self.faces.get(index).and_then(|entry| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset))
    }

    /// Raw `(face_name, sfnt_bytes)` slices in priority order.
    #[must_use]
    pub fn raw_faces(&self) -> Vec<(&str, &[u8])> {
        self.faces.iter().map(|entry| (entry.name.as_str(), entry.bytes.as_slice())).collect()
    }

    /// Stable FNV-1a fingerprint over loaded face names, byte lengths, and SFNT offsets.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for entry in &self.faces {
            for b in entry.name.as_bytes() {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            for b in (entry.bytes.len() as u64).to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            for b in (entry.sfnt_offset as u64).to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    /// Shape `text` cleanly (applying BiDi visual reordering for RTL locales) and rasterize via
    /// loaded [`curvebook_text::TrueTypeFont`] glyph outlines + vector fallback into an RGBA pixmap.
    ///
    /// Returns `(ttf_mapped_glyph_count, image)`.
    ///
    /// # Errors
    /// Returns a [`curvebook_render::RenderError`] if scene rasterization fails for invalid `spec`.
    pub fn rasterize_shaped_text(
        &self,
        text: &str,
        locale: &str,
        font_size_pt: f64,
        spec: curvebook_render::RenderTargetSpec,
        foreground: Rgba8,
        background: Rgba8,
    ) -> Result<(usize, curvebook_render::RasterImage), curvebook_render::RenderError> {
        let is_rtl = curvebook_text::is_rtl_locale(locale);
        let direction = if is_rtl { curvebook_text::TextDirection::Rtl } else { curvebook_text::TextDirection::Ltr };
        let visual = curvebook_text::reorder_visual_bidi(text, direction);
        let mut parsed_slots: Vec<Option<Option<curvebook_text::TrueTypeFont<'_>>>> = vec![None; self.faces.len()];

        let page_w = f64::from(spec.width_px.max(1)) * 72.0 / f64::from(spec.dpi.max(1));
        let page_h = f64::from(spec.height_px.max(1)) * 72.0 / f64::from(spec.dpi.max(1));
        let mut scene = curvebook_chart::ChartScene::new(String::from("fontbook-qa"), String::from(locale), page_w, page_h, Some(background));

        let mut pen_x = 12.0;
        let baseline_y = (font_size_pt * 1.4).max(16.0);
        let mut ttf_mapped = 0usize;

        for ch in visual.chars() {
            if ch.is_control() {
                continue;
            }
            if let Some((adv, path)) = self.first_ttf_glyph_path_lazy(&mut parsed_slots, ch, pen_x, baseline_y, font_size_pt) {
                if !path.commands.is_empty() {
                    scene.primitives.push(curvebook_chart::ScenePrimitive::Path {
                        path,
                        fill: Some(curvebook_chart::FillPaint::solid(foreground)),
                        stroke: None,
                        clip: None,
                    });
                    ttf_mapped += 1;
                }
                pen_x += adv.max(font_size_pt * 0.25);
            } else {
                let rich = curvebook_text::RichText::plain(ch.to_string());
                let metrics = curvebook_text::measure_text_pt(&rich, font_size_pt);
                scene.primitives.push(curvebook_chart::ScenePrimitive::Text(curvebook_chart::PositionedText {
                    rich,
                    anchor_pt: curvebook_chart::PointPt::new(pen_x, baseline_y),
                    anchor: curvebook_chart::TextAnchor::Start,
                    font_size_pt,
                    rotation_deg: 0.0,
                    color: foreground,
                }));
                pen_x += metrics.width_pt.max(font_size_pt * 0.45);
            }
        }

        let img = curvebook_render::render_scene(&scene, spec)?;
        Ok((ttf_mapped, img))
    }

    fn first_ttf_glyph_path_lazy<'a>(
        &'a self,
        parsed_slots: &mut [Option<Option<curvebook_text::TrueTypeFont<'a>>>],
        ch: char,
        pen_x: f64,
        baseline_y: f64,
        font_size_pt: f64,
    ) -> Option<(f64, curvebook_chart::Path2D)> {
        let face_idx = if let Some(cached) = self.glyph_face_cache.get(ch) {
            cached?
        } else {
            let mut found = None;
            for (idx, entry) in self.faces.iter().enumerate() {
                let slot = parsed_slots.get_mut(idx)?;
                let parsed = slot.get_or_insert_with(|| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset));
                if let Some(ttf) = parsed.as_ref()
                    && ttf.glyph_id(ch).is_some()
                {
                    found = Some(idx);
                    break;
                }
            }
            self.glyph_face_cache.insert(ch, found);
            found?
        };
        let entry = self.faces.get(face_idx)?;
        let slot = parsed_slots.get_mut(face_idx)?;
        let ttf = slot.get_or_insert_with(|| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset)).as_ref()?;
        let cmds = curvebook_text::glyph_paths::outline_ttf_glyph(ttf, ch, pen_x, baseline_y, font_size_pt, false)?;
        let adv = ttf.advance_em(ch).unwrap_or(0.55) * font_size_pt;
        Some((adv, glyph_cmds_to_path(&cmds)))
    }
}

fn glyph_cmds_to_path(cmds: &[curvebook_text::GlyphOutlineCmd]) -> curvebook_chart::Path2D {
    let mut path = curvebook_chart::Path2D::new();
    for cmd in cmds {
        match *cmd {
            curvebook_text::GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::MoveTo(curvebook_chart::PointPt::new(x_pt, y_pt)));
            }
            curvebook_text::GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::LineTo(curvebook_chart::PointPt::new(x_pt, y_pt)));
            }
            curvebook_text::GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::QuadTo {
                    control: curvebook_chart::PointPt::new(cx_pt, cy_pt),
                    to: curvebook_chart::PointPt::new(x_pt, y_pt),
                });
            }
            curvebook_text::GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::CubicTo {
                    c1: curvebook_chart::PointPt::new(c1x_pt, c1y_pt),
                    c2: curvebook_chart::PointPt::new(c2x_pt, c2y_pt),
                    to: curvebook_chart::PointPt::new(x_pt, y_pt),
                });
            }
            curvebook_text::GlyphOutlineCmd::Close => path.commands.push(curvebook_chart::PathCmd::Close),
        }
    }
    path
}
