//! Multi-panel `Page Layout Composer` and `Export Figure` dialog state machines.

use curvebook_doc::{
    EmbeddedTableStyle, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, PageOrientation, PanelBadgeStyle, PhysicalUnit, RectPt, SheetId,
};
use curvebook_math::SafeClamp;
use curvebook_render::TiffCompression;

use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Multi-panel publication figure composer (`LayoutSpec`, journal presets, panel badges, alignment).
const fn default_composer_gutter_pt() -> f64 {
    curvebook_doc::DEFAULT_LAYOUT_GUTTER_PT
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageLayoutComposerState {
    pub layout_sheet_id: Option<SheetId>,
    /// Page size used until a layout is loaded; [`Self::matching_preset`] names the current page.
    pub preset: JournalWidthPreset,
    pub orientation: PageOrientation,
    pub rows: u8,
    pub cols: u8,
    #[serde(default = "default_composer_gutter_pt")]
    pub row_gutter_pt: f64,
    #[serde(default = "default_composer_gutter_pt")]
    pub col_gutter_pt: f64,
    pub align_plot_origins: bool,
    pub panel_badges: PanelBadgeStyle,
    pub items: Vec<LayoutItem>,
    pub new_callout_markdown: String,
    #[serde(default)]
    pub page_width: Option<f64>,
    #[serde(default)]
    pub page_height: Option<f64>,
    #[serde(default)]
    pub page_unit: Option<PhysicalUnit>,
    /// Layout the dialog was opened on. Settings without a control here come from it, and only
    /// differences from it are written back.
    #[serde(default)]
    pub source: Option<LayoutSpec>,
    /// Whether the panels were rearranged into the `rows x cols` grid since the layout was loaded.
    #[serde(default)]
    pub arranged: bool,
}

impl Default for PageLayoutComposerState {
    fn default() -> Self {
        Self {
            layout_sheet_id: None,
            preset: JournalWidthPreset::DoubleColumn174Mm,
            orientation: PageOrientation::Landscape,
            rows: 1,
            cols: 2,
            row_gutter_pt: curvebook_doc::DEFAULT_LAYOUT_GUTTER_PT,
            col_gutter_pt: curvebook_doc::DEFAULT_LAYOUT_GUTTER_PT,
            align_plot_origins: true,
            panel_badges: PanelBadgeStyle::UpperCaseLetters,
            items: Vec::new(),
            new_callout_markdown: String::new(),
            page_width: None,
            page_height: None,
            page_unit: None,
            source: None,
            arranged: false,
        }
    }
}

impl PageLayoutComposerState {
    /// Load layout properties and items from `layout`.
    pub fn sync_from_layout(&mut self, layout: &LayoutSheet) {
        self.layout_sheet_id = Some(layout.id.clone());
        self.orientation = layout.spec.orientation;
        (self.rows, self.cols) = displayed_grid(&layout.spec);
        self.row_gutter_pt = layout.spec.row_gutter_pt;
        self.col_gutter_pt = layout.spec.col_gutter_pt;
        self.align_plot_origins = layout.spec.align_plot_origins;
        self.panel_badges = layout.spec.panel_badges;
        self.items = layout.spec.items.clone();
        self.page_width = Some(layout.spec.width);
        self.page_height = Some(layout.spec.height);
        self.page_unit = Some(layout.spec.unit);
        self.source = Some(layout.spec.clone());
        self.arranged = false;
        if let Some(matched) = self.matching_preset() {
            self.preset = matched;
        }
    }

    /// Switch physical journal/page size preset, rescaling and clamping existing items to the new page.
    pub fn apply_preset(&mut self, preset: JournalWidthPreset) {
        let old_page = self.to_layout_spec().page_size_pt();
        self.preset = preset;
        let derived = LayoutSpec::from_preset(preset);
        self.orientation = derived.orientation;
        self.page_width = Some(derived.width);
        self.page_height = Some(derived.height);
        self.page_unit = Some(derived.unit);
        let new_page = self.to_layout_spec().page_size_pt();
        self.rescale_items_to_page(old_page, new_page);
    }

    /// Update page orientation and rescale/clamp existing items to the rotated page bounds.
    pub fn set_orientation(&mut self, orientation: PageOrientation) {
        if self.orientation == orientation {
            return;
        }
        let old_page = self.to_layout_spec().page_size_pt();
        self.orientation = orientation;
        let new_page = self.to_layout_spec().page_size_pt();
        self.rescale_items_to_page(old_page, new_page);
    }

    /// Proportionally rescale and clamp all existing layout items from `old_page` into `new_page`.
    pub fn rescale_items_to_page(&mut self, old_page: curvebook_doc::SizePt, new_page: curvebook_doc::SizePt) {
        let nw = if new_page.width.is_finite() { new_page.width.max(1.0) } else { return };
        let nh = if new_page.height.is_finite() { new_page.height.max(1.0) } else { return };
        let sx = if old_page.width.is_finite() && old_page.width > 1e-6 { (nw / old_page.width).clamp_or_lo(0.05, 20.0) } else { 1.0 };
        let sy = if old_page.height.is_finite() && old_page.height > 1e-6 { (nh / old_page.height).clamp_or_lo(0.05, 20.0) } else { 1.0 };
        for item in &mut self.items {
            let bounds_pt = match item {
                LayoutItem::LiveGraph { bounds_pt, .. }
                | LayoutItem::LiveTable { bounds_pt, .. }
                | LayoutItem::TextCallout { bounds_pt, .. }
                | LayoutItem::EmbeddedImage { bounds_pt, .. } => bounds_pt,
            };
            let min_w = 16.0_f64.min(nw);
            let min_h = 12.0_f64.min(nh);
            let w = ((bounds_pt.width * sx).clamp_or_lo(min_w, nw) * 10.0).round() / 10.0;
            let h = ((bounds_pt.height * sy).clamp_or_lo(min_h, nh) * 10.0).round() / 10.0;
            let w = w.clamp_or_lo(min_w, nw);
            let h = h.clamp_or_lo(min_h, nh);
            let max_x = (nw - w).max(0.0);
            let max_y = (nh - h).max(0.0);
            let x = (((bounds_pt.x * sx).clamp_or_lo(0.0, max_x)) * 10.0).round() / 10.0;
            let y = (((bounds_pt.y * sy).clamp_or_lo(0.0, max_y)) * 10.0).round() / 10.0;
            *bounds_pt = RectPt::new(x.clamp_or_lo(0.0, max_x), y.clamp_or_lo(0.0, max_y), w, h);
        }
    }

    /// Preset whose page equals the page this dialog will keep, or `None` for a custom size.
    #[must_use]
    pub fn matching_preset(&self) -> Option<JournalWidthPreset> {
        let page = self.to_layout_spec().page_size_pt();
        PAGE_PRESETS.into_iter().find(|&preset| {
            let cand = LayoutSpec::from_preset(preset).page_size_pt();
            (cand.width - page.width).abs() < 0.01 && (cand.height - page.height).abs() < 0.01
        })
    }

    /// Place `graph_ids` neatly across `rows x cols` slots inside the current page dimensions.
    ///
    /// A graph already on the page keeps its item id, so per-panel settings stay with it.
    pub fn arrange_grid(&mut self, graph_ids: &[SheetId], margin_pt: f64, gutter_pt: f64) {
        let page = self.to_layout_spec().page_size_pt();
        let rows = usize::from(self.rows.max(1));
        let cols = usize::from(self.cols.max(1));
        let margin = if margin_pt.is_finite() { margin_pt.max(0.0) } else { 14.0 };
        let gutter = if gutter_pt.is_finite() { gutter_pt.max(0.0) } else { 10.0 };
        let usable_w = (page.width - 2.0 * margin - gutter * ((cols.saturating_sub(1)) as f64)).max(24.0);
        let usable_h = (page.height - 2.0 * margin - gutter * ((rows.saturating_sub(1)) as f64)).max(24.0);
        let cell_w = usable_w / (cols as f64);
        let cell_h = usable_h / (rows as f64);

        let mut used_ids: std::collections::HashSet<String> = self.items.iter().map(|item| item.id().to_owned()).collect();
        let (mut previous, kept): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.items).into_iter().partition(|i| matches!(i, LayoutItem::LiveGraph { .. }));
        self.items = kept;
        self.arranged = true;
        self.rescale_items_to_page(page, page);
        for (idx, gid) in graph_ids.iter().take(rows * cols).enumerate() {
            let r = idx / cols;
            let c = idx % cols;
            let x = margin + (c as f64) * (cell_w + gutter);
            let y = margin + (r as f64) * (cell_h + gutter);
            let badge = self.panel_badges.badge_for(idx);
            let on_page = previous.iter().position(|i| matches!(i, LayoutItem::LiveGraph { graph_sheet_id, .. } if graph_sheet_id == gid));
            let id = on_page.and_then(|pos| previous.try_remove(pos)).map_or_else(
                || {
                    let mut n = idx + 1;
                    while used_ids.contains(&format!("panel-{n}")) {
                        n += 1;
                    }
                    format!("panel-{n}")
                },
                |item| item.id().to_owned(),
            );
            used_ids.insert(id.clone());
            self.items.push(LayoutItem::LiveGraph {
                id,
                graph_sheet_id: gid.clone(),
                bounds_pt: RectPt::new(x, y, cell_w, cell_h),
                scale_percent: 100.0,
                badge_override: badge,
            });
        }
    }

    /// Append a live embedded table item.
    pub fn add_live_table(&mut self, source_sheet_id: SheetId, tab_id: Option<String>, bounds_pt: RectPt) {
        let next = self.items.len() + 1;
        self.items.push(LayoutItem::LiveTable {
            id: format!("table-{next}"),
            source_sheet_id,
            tab_id,
            bounds_pt,
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
    }

    /// Append a Markdown / hook-interpolated callout item.
    pub fn add_text_callout(&mut self, markdown: String, bounds_pt: RectPt, font_size_pt: f64) {
        let next = self.items.len() + 1;
        let size = if font_size_pt.is_finite() { font_size_pt.clamp_or_lo(4.0, 72.0) } else { 10.0 };
        self.items.push(LayoutItem::TextCallout { id: format!("callout-{next}"), markdown, bounds_pt, font_size_pt: size });
    }

    /// Materialize the full [`LayoutSpec`] this dialog describes, starting from the loaded layout.
    #[must_use]
    pub fn to_layout_spec(&self) -> LayoutSpec {
        let mut spec = self.source.clone().unwrap_or_else(|| LayoutSpec::from_preset(self.preset));
        if let (Some(width), Some(height), Some(unit)) = (self.page_width, self.page_height, self.page_unit) {
            (spec.width, spec.height, spec.unit) = (width, height, unit);
        }
        spec.orientation = self.orientation;
        let grid = (self.rows.max(1), self.cols.max(1));
        // A freeform layout stays freeform unless the user picks a grid.
        if self.source.is_none() || self.arranged || grid != displayed_grid(&spec) {
            spec.grid_template = Some(grid);
        }
        spec.row_gutter_pt = self.row_gutter_pt;
        spec.col_gutter_pt = self.col_gutter_pt;
        spec.align_plot_origins = self.align_plot_origins;
        spec.panel_badges = self.panel_badges;
        spec.items = self.items.clone();
        if self.arranged && spec.protrusion_grid.enabled {
            // Explicit cells override panel positions, so earlier ones would undo the arrangement.
            let items = &spec.items;
            spec.protrusion_grid.placements.retain(|p| items.iter().any(|i| i.id() == p.item_id && !matches!(i, LayoutItem::LiveGraph { .. })));
        }
        spec
    }

    /// Emit `layout.setSpec` with the settings that differ from the loaded layout, and
    /// `layout.alignOrigins` when alignment was switched on or panels moved. Empty without an edit.
    #[must_use]
    pub fn commit_intents(&self) -> Vec<ToolCommandIntent> {
        let Some(id) = &self.layout_sheet_id else {
            return Vec::new();
        };
        let spec = self.to_layout_spec();
        let (patch, align) = match &self.source {
            None => (json!(spec), spec.align_plot_origins),
            Some(source) => (
                changed_settings(source, &spec),
                spec.align_plot_origins && (!source.align_plot_origins || live_graph_bounds(source) != live_graph_bounds(&spec)),
            ),
        };
        let mut out = Vec::new();
        if patch.as_object().is_none_or(|p| !p.is_empty()) {
            out.push(ToolCommandIntent::new("layout.setSpec", json!({ "sheet_id": id.as_str(), "spec": patch })));
        }
        if align {
            out.push(ToolCommandIntent::new("layout.alignOrigins", json!({ "sheet_id": id.as_str() })));
        }
        out
    }
}

/// Grid shown in the dialog for `spec`; a freeform layout shows `1 x 2`.
fn displayed_grid(spec: &LayoutSpec) -> (u8, u8) {
    let (rows, cols) = spec.grid_template.unwrap_or((1, 2));
    (rows.max(1), cols.max(1))
}

fn live_graph_bounds(spec: &LayoutSpec) -> Vec<(&str, RectPt)> {
    spec.items.iter().filter(|i| matches!(i, LayoutItem::LiveGraph { .. })).map(|i| (i.id(), i.bounds_pt())).collect()
}

/// Partial `layout.setSpec` patch holding the settings this dialog can edit that differ between the two specs.
fn changed_settings(before: &LayoutSpec, after: &LayoutSpec) -> serde_json::Value {
    let mut patch = serde_json::Map::new();
    let mut put = |key: &str, value: serde_json::Value| {
        patch.insert(key.to_owned(), value);
    };
    if (before.width, before.height, before.unit, before.orientation) != (after.width, after.height, after.unit, after.orientation) {
        // Sent together: the engine derives the missing ones from a partial page size.
        put("width", json!(after.width));
        put("height", json!(after.height));
        put("unit", json!(after.unit));
        put("orientation", json!(after.orientation));
    }
    if before.grid_template != after.grid_template {
        put("grid_template", json!(after.grid_template));
    }
    if (before.row_gutter_pt, before.col_gutter_pt) != (after.row_gutter_pt, after.col_gutter_pt) {
        put("row_gutter_pt", json!(after.row_gutter_pt));
        put("col_gutter_pt", json!(after.col_gutter_pt));
    }
    if before.align_plot_origins != after.align_plot_origins {
        put("align_plot_origins", json!(after.align_plot_origins));
    }
    if before.panel_badges != after.panel_badges {
        put("panel_badges", json!(after.panel_badges));
    }
    if before.items != after.items {
        put("items", json!(after.items));
    }
    if before.protrusion_grid != after.protrusion_grid {
        put("protrusion_grid", json!(after.protrusion_grid));
    }
    serde_json::Value::Object(patch)
}

/// Page sizes offered by the Page Layout dialog.
pub const PAGE_PRESETS: [JournalWidthPreset; 10] = [
    JournalWidthPreset::SingleColumn85Mm,
    JournalWidthPreset::SingleColumn89Mm,
    JournalWidthPreset::OneAndHalfColumn120Mm,
    JournalWidthPreset::OneAndHalfColumn136Mm,
    JournalWidthPreset::DoubleColumn174Mm,
    JournalWidthPreset::DoubleColumn183Mm,
    JournalWidthPreset::A4Portrait,
    JournalWidthPreset::A4Landscape,
    JournalWidthPreset::LetterPortrait,
    JournalWidthPreset::LetterLandscape,
];

/// Output format for [`ExportFigureState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ExportFigureFormat {
    #[default]
    Svg,
    Pdf,
    Png,
    Tiff(TiffCompression),
    Jpg,
    Emf,
}

impl ExportFigureFormat {
    #[must_use]
    pub const fn is_vector(self) -> bool {
        matches!(self, Self::Svg | Self::Pdf | Self::Emf)
    }
}

fn default_export_color_space() -> String {
    String::from("sRGB")
}

fn default_export_unit() -> String {
    String::from("px")
}

const fn default_export_true() -> bool {
    true
}

/// Publication figure export modal state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFigureState {
    pub format: ExportFigureFormat,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    #[serde(default)]
    pub transparent_bg: bool,
    #[serde(default = "default_export_color_space")]
    pub color_space: String,
    #[serde(default = "default_export_unit")]
    pub unit: String,
    #[serde(default = "default_export_true")]
    pub lock_aspect_ratio: bool,
    #[serde(default)]
    pub open_folder_after_export: bool,
    /// Crop exported figure to its exact compiled scene ink bounds plus `crop_margin_pt` (`FIG-A11`).
    #[serde(default)]
    pub crop_to_content: bool,
    /// Minimal margin in PostScript points (`F2.6` scale: `2 / 4 / 6 / 8 / 12 pt`, default `4`).
    #[serde(default = "default_export_crop_margin_pt")]
    pub crop_margin_pt: u8,
    /// Outline text glyphs as vector paths for SVG/PDF (`false` = Editable text, `true` = Outlines).
    #[serde(default)]
    pub outline_text: bool,
    /// Embed bundled font faces in editable SVG export (mutually exclusive with `outline_text`).
    #[serde(default)]
    pub embed_fonts: bool,
    #[serde(default)]
    pub dimension_clamp_note: Option<String>,
    /// Whether width, height or a journal preset was set since the size was last seeded from a sheet.
    #[serde(skip)]
    pub size_chosen: bool,
    /// Physical size asked for before the pixel limits applied, as `(width, height)` in
    /// micro-inches, so a later DPI change can return to it.
    #[serde(skip)]
    pub requested_size_uin: Option<(u64, u64)>,
}

impl Default for ExportFigureState {
    fn default() -> Self {
        Self {
            format: ExportFigureFormat::Png,
            width_px: 1800,
            height_px: 1200,
            dpi: 300,
            transparent_bg: false,
            color_space: default_export_color_space(),
            unit: default_export_unit(),
            lock_aspect_ratio: true,
            open_folder_after_export: false,
            crop_to_content: false,
            crop_margin_pt: default_export_crop_margin_pt(),
            outline_text: false,
            embed_fonts: false,
            dimension_clamp_note: None,
            size_chosen: false,
            requested_size_uin: None,
        }
    }
}

const fn default_export_crop_margin_pt() -> u8 {
    4
}

const EXPORT_MIN_PX: f64 = 16.0;
const EXPORT_MAX_PX: f64 = 9600.0;
const EXPORT_MAX_TOTAL_PX: f64 = curvebook_render::MAX_RASTER_PIXELS as f64;
const MICRO_INCHES_PER_INCH: f64 = 1_000_000.0;

fn clamp_export_dimensions(raw_w: f64, raw_h: f64, preserve_aspect: bool) -> (u32, u32, Option<String>) {
    let mut w = if raw_w.is_finite() { raw_w } else { 1800.0 };
    let mut h = if raw_h.is_finite() { raw_h } else { 1200.0 };
    let mut clamped_hi = false;
    let mut clamped_lo = false;
    if preserve_aspect && w > 0.0 && h > 0.0 {
        let max_side = w.max(h);
        if max_side > EXPORT_MAX_PX {
            let scale = EXPORT_MAX_PX / max_side;
            w *= scale;
            h *= scale;
            clamped_hi = true;
        }
        let min_side = w.min(h);
        if min_side < EXPORT_MIN_PX {
            let scale = EXPORT_MIN_PX / min_side;
            if w * scale <= EXPORT_MAX_PX && h * scale <= EXPORT_MAX_PX {
                w *= scale;
                h *= scale;
            }
            clamped_lo = true;
        }
    }
    let w_side = w.round().clamp_or_lo(EXPORT_MIN_PX, EXPORT_MAX_PX);
    let h_side = h.round().clamp_or_lo(EXPORT_MIN_PX, EXPORT_MAX_PX);
    let over_budget = w_side * h_side > EXPORT_MAX_TOTAL_PX;
    // Round down so the product cannot creep back over the renderer's budget.
    let area_scale = if over_budget { (EXPORT_MAX_TOTAL_PX / (w_side * h_side)).sqrt() } else { 1.0 };
    let w_clamped = (w_side * area_scale).floor() as u32;
    let h_clamped = (h_side * area_scale).floor() as u32;
    if !preserve_aspect {
        if raw_w.round() > EXPORT_MAX_PX || raw_h.round() > EXPORT_MAX_PX {
            clamped_hi = true;
        }
        if raw_w.round() < EXPORT_MIN_PX || raw_h.round() < EXPORT_MIN_PX {
            clamped_lo = true;
        }
    }
    let note = if over_budget {
        Some(format!(
            "Export dimensions scaled to {w_clamped} x {h_clamped} px to stay within the {} megapixel limit.",
            (EXPORT_MAX_TOTAL_PX / 1e6).floor()
        ))
    } else if clamped_hi {
        Some(format!("Export dimensions scaled to {w_clamped} x {h_clamped} px to stay within the {} px limit.", EXPORT_MAX_PX as u32))
    } else if clamped_lo {
        Some(format!("Export dimensions scaled to {w_clamped} x {h_clamped} px to stay above the {} px minimum.", EXPORT_MIN_PX as u32))
    } else {
        None
    };
    (w_clamped, h_clamped, note)
}

impl ExportFigureState {
    /// Resolve the active Graph or Layout sheet's physical geometry in points (`width_pt`, `height_pt`).
    #[must_use]
    pub fn sheet_size_pt(doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) -> Option<curvebook_doc::SizePt> {
        doc.graph_sheet(sheet_id)
            .map(|g| g.spec.canvas_size_pt)
            .or_else(|| doc.layout_sheet(sheet_id).map(|l| l.spec.page_size_pt()))
            .filter(|sz| sz.width.is_finite() && sz.height.is_finite() && sz.width > 0.0 && sz.height > 0.0)
    }

    /// Return the locked physical aspect ratio (`width / height`) for `sheet_id`, falling back to
    /// the current `width_px / height_px` ratio if the sheet has no explicit geometry.
    #[must_use]
    pub fn target_aspect_ratio(&self, doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) -> f64 {
        if let Some(sz) = Self::sheet_size_pt(doc, sheet_id) {
            return sz.width / sz.height;
        }
        f64::from(self.width_px.max(1)) / f64::from(self.height_px.max(1))
    }

    /// Seed pixel dimensions from `sheet_id`'s point geometry at the current `dpi` (`CB-121`, `CB-1866`).
    pub fn seed_from_sheet(&mut self, doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) {
        let Some(sz) = Self::sheet_size_pt(doc, sheet_id) else {
            return;
        };
        let dpi_f = f64::from(self.dpi.max(72));
        let raw_w = (sz.width / 72.0) * dpi_f;
        let raw_h = (sz.height / 72.0) * dpi_f;
        self.apply_requested_px(raw_w, raw_h, true);
        self.size_chosen = false;
    }

    /// Pixel size for `sheet_id` in a batch export opened from `reference_id`.
    ///
    /// A size the user chose (typed, or a journal width) applies to every sheet: with the aspect
    /// locked each sheet gets that width and its own proportional height, otherwise exactly the
    /// chosen width and height. An untouched size only describes `reference_id`, so each sheet then
    /// keeps its own size at the chosen DPI.
    #[must_use]
    pub fn batch_dimensions_px(&self, doc: &curvebook_doc::ProjectDocument, reference_id: &SheetId, sheet_id: &SheetId) -> (u32, u32) {
        let mut out = self.clone();
        out.seed_from_sheet(doc, reference_id);
        // One point of slack absorbs rounding when a DPI change rescaled the seeded size.
        let slack = u32::from(self.dpi.max(72)).div_ceil(72);
        let chosen = self.size_chosen || out.width_px.abs_diff(self.width_px) > slack || out.height_px.abs_diff(self.height_px) > slack;
        out.width_px = self.width_px;
        out.height_px = self.height_px;
        if chosen {
            out.set_width_preserving_aspect(self.width_px, self.target_aspect_ratio(doc, sheet_id));
        } else {
            out.seed_from_sheet(doc, sheet_id);
        }
        (out.width_px, out.height_px)
    }

    /// Store a requested pixel size after limiting it, remembering the physical size it stands for.
    fn apply_requested_px(&mut self, raw_w: f64, raw_h: f64, preserve_aspect: bool) {
        (self.width_px, self.height_px, self.dimension_clamp_note) = clamp_export_dimensions(raw_w, raw_h, preserve_aspect);
        let dpi = f64::from(self.dpi.max(72));
        let to_uin = |px: f64| (px / dpi * MICRO_INCHES_PER_INCH).round() as u64;
        self.requested_size_uin = Some((to_uin(raw_w), to_uin(raw_h)));
    }

    /// Unrounded pixel size to rescale from: the requested size when it still explains the current
    /// pixels, otherwise the pixels themselves.
    fn requested_px(&self) -> (f64, f64) {
        let current = (f64::from(self.width_px), f64::from(self.height_px));
        let Some((w_uin, h_uin)) = self.requested_size_uin else {
            return current;
        };
        let dpi = f64::from(self.dpi.max(72));
        let (w, h) = (w_uin as f64 / MICRO_INCHES_PER_INCH * dpi, h_uin as f64 / MICRO_INCHES_PER_INCH * dpi);
        let explains = [true, false].into_iter().any(|aspect| {
            let (cw, ch, _) = clamp_export_dimensions(w, h, aspect);
            cw.abs_diff(self.width_px) <= 1 && ch.abs_diff(self.height_px) <= 1
        });
        if explains { (w, h) } else { current }
    }

    /// Update `dpi` and, when displaying physical units (`mm`/`in`), rescale pixel dimensions
    /// from the requested physical size while updating `dimension_clamp_note`.
    pub fn set_dpi_rescaling_physical(&mut self, new_dpi: u16, aspect_ratio: f64) {
        let old_dpi = f64::from(self.dpi.max(72));
        let clamped_dpi = new_dpi.clamp_or_lo(72, 2400);
        if clamped_dpi == self.dpi {
            return;
        }
        let (old_w, old_h) = self.requested_px();
        self.dpi = clamped_dpi;
        if self.unit == "px" {
            // The pixel count is the chosen size here, so no physical size is remembered.
            self.requested_size_uin = None;
            return;
        }
        let scale = f64::from(clamped_dpi) / old_dpi;
        let raw_w = old_w * scale;
        let raw_h = if self.lock_aspect_ratio && aspect_ratio.is_finite() && aspect_ratio > 0.0 { raw_w / aspect_ratio } else { old_h * scale };
        self.apply_requested_px(raw_w, raw_h, self.lock_aspect_ratio);
    }

    /// Update `width_px` from an unclamped pixel target and, when `lock_aspect_ratio` is active,
    /// proportionally scale `height_px`, recording `dimension_clamp_note` whenever clamping occurs.
    pub fn set_width_f64_preserving_aspect(&mut self, raw_width_px: f64, aspect_ratio: f64) {
        self.size_chosen = true;
        if self.lock_aspect_ratio && aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            let raw_h = raw_width_px / aspect_ratio;
            self.apply_requested_px(raw_width_px, raw_h, true);
        } else {
            self.apply_requested_px(raw_width_px, f64::from(self.height_px), false);
        }
    }

    /// Update `height_px` from an unclamped pixel target and, when `lock_aspect_ratio` is active,
    /// proportionally scale `width_px`, recording `dimension_clamp_note` whenever clamping occurs.
    pub fn set_height_f64_preserving_aspect(&mut self, raw_height_px: f64, aspect_ratio: f64) {
        self.size_chosen = true;
        if self.lock_aspect_ratio && aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            let raw_w = raw_height_px * aspect_ratio;
            self.apply_requested_px(raw_w, raw_height_px, true);
        } else {
            self.apply_requested_px(f64::from(self.width_px), raw_height_px, false);
        }
    }

    /// Update `width_px` and, when `lock_aspect_ratio` is active, proportionally scale `height_px`.
    pub fn set_width_preserving_aspect(&mut self, width_px: u32, aspect_ratio: f64) {
        self.set_width_f64_preserving_aspect(f64::from(width_px), aspect_ratio);
    }

    /// Update `height_px` and, when `lock_aspect_ratio` is active, proportionally scale `width_px`.
    pub fn set_height_preserving_aspect(&mut self, height_px: u32, aspect_ratio: f64) {
        self.set_height_f64_preserving_aspect(f64::from(height_px), aspect_ratio);
    }

    /// Emit the engine export intent for a graph in the chosen format.
    #[must_use]
    pub fn commit_intent(&self, sheet_id: &SheetId) -> ToolCommandIntent {
        let mut params = json!({ "sheet_id": sheet_id.as_str() });
        let is_grayscale = self.color_space.eq_ignore_ascii_case("grayscale");
        let (cmd, supports_transparency) = match self.format {
            ExportFigureFormat::Svg => ("graph.exportSvg", true),
            ExportFigureFormat::Emf => ("graph.exportEmf", false),
            ExportFigureFormat::Pdf => {
                if let Some(obj) = params.as_object_mut() {
                    let cs = if self.color_space == "CMYK-Proof" {
                        "cmyk"
                    } else if is_grayscale {
                        "grayscale"
                    } else {
                        "srgb"
                    };
                    obj.insert(String::from("color_space"), json!(cs));
                }
                ("graph.exportPdf", false)
            }
            ExportFigureFormat::Png | ExportFigureFormat::Tiff(_) | ExportFigureFormat::Jpg => {
                if let Some(obj) = params.as_object_mut() {
                    obj.insert(String::from("width_px"), json!(self.width_px.max(16)));
                    if !self.crop_to_content {
                        obj.insert(String::from("height_px"), json!(self.height_px.max(16)));
                    }
                    obj.insert(String::from("dpi"), json!(self.dpi.max(72)));
                    if let ExportFigureFormat::Tiff(compression) = self.format {
                        obj.insert(String::from("compression"), json!(format!("{compression:?}")));
                    }
                    if is_grayscale {
                        obj.insert(String::from("grayscale"), json!(true));
                    }
                }
                match self.format {
                    ExportFigureFormat::Tiff(_) => ("export.tiff", true),
                    ExportFigureFormat::Jpg => ("export.jpg", false),
                    _ => ("graph.exportPng", true),
                }
            }
        };
        if supports_transparency
            && self.transparent_bg
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert(String::from("transparent_bg"), json!(true));
        }
        ToolCommandIntent::new(cmd, params)
    }
}

/// Target surface for the CSV Export Options modal (`R10.29`, `R10.35`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CsvExportTargetKind {
    ResultSheet { sheet_id: SheetId },
    DataTable { sheet_id: SheetId },
    DataTables { sheet_ids: Vec<SheetId> },
    AllDataTables,
}

const fn default_csv_delimiter() -> char {
    ','
}

const fn default_csv_decimal_separator() -> char {
    '.'
}

const fn default_true() -> bool {
    true
}

/// Representation of excluded cells when exporting delimited CSV/TSV files (`EW-A04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CsvExcludedExportMode {
    /// Emit numeric values with trailing `*` and text values with `[excluded]:...` (default).
    #[default]
    Marked,
    /// Emit excluded cells as empty delimited fields.
    Blank,
    /// Emit excluded cells as raw full-precision underlying numbers or text without markers.
    #[serde(alias = "plain")]
    PlainValue,
}

impl CsvExcludedExportMode {
    /// Canonical lowercase snake_case wire label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Marked => "marked",
            Self::Blank => "blank",
            Self::PlainValue => "plain_value",
        }
    }

    /// Return `true` when `self` omits exclusion markers (`Blank` or `PlainValue`).
    #[must_use]
    pub const fn omits_exclusion_flags(self) -> bool {
        !matches!(self, Self::Marked)
    }
}

/// Editable options for CSV/TSV export (`R10.29`, `R39.3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvExportOptionsState {
    /// Selected result tab ID (`None` = All tabs tidy). Only used for [`CsvExportTargetKind::ResultSheet`].
    #[serde(default)]
    pub tab_id: Option<String>,
    /// Field delimiter (`','`, `';'`, or `'\t'`).
    #[serde(default = "default_csv_delimiter")]
    pub delimiter: char,
    /// Decimal separator (`'.'` or `','`).
    #[serde(default = "default_csv_decimal_separator")]
    pub decimal_separator: char,
    /// How excluded cells are serialized (`marked` (default), `blank`, or `plain_value`).
    #[serde(default)]
    pub excluded_mode: CsvExcludedExportMode,
    /// Include column header titles row (default `true`).
    #[serde(default = "default_true")]
    pub include_column_titles: bool,
}

impl Default for CsvExportOptionsState {
    fn default() -> Self {
        Self { tab_id: None, delimiter: ',', decimal_separator: '.', excluded_mode: CsvExcludedExportMode::Marked, include_column_titles: true }
    }
}

impl CsvExportOptionsState {
    /// Reset options cleanly using the active locale's default decimal separator, pairing a comma
    /// decimal separator with a semicolon delimiter (`CsvOptions::european_csv()`).
    pub fn reset_for_locale(&mut self, decimal_separator: char) {
        self.tab_id = None;
        self.excluded_mode = CsvExcludedExportMode::Marked;
        self.include_column_titles = true;
        if decimal_separator == ',' {
            self.delimiter = ';';
            self.decimal_separator = ',';
        } else {
            self.delimiter = ',';
            self.decimal_separator = '.';
        }
    }

    /// Normalize delimiter into the supported set `[',', ';', '\t']`.
    #[must_use]
    pub const fn normalized_delimiter(&self) -> char {
        match self.delimiter {
            ';' => ';',
            '\t' => '\t',
            _ => ',',
        }
    }

    /// Normalize decimal separator into the supported set `['.', ',']`.
    #[must_use]
    pub const fn normalized_decimal_separator(&self) -> char {
        if self.decimal_separator == ',' { ',' } else { '.' }
    }
}

/// Vector/raster figure embedding mode for PowerPoint (`.pptx`) and Word (`.docx`) exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OoxmlVectorMode {
    /// Embed crisp SVG alongside a 300 DPI PNG fallback (`asvg:svgBlip`, default).
    #[default]
    Svg,
    /// Embed legacy Windows EMF vector graphics.
    Emf,
    /// Embed 300 DPI PNG raster graphics only.
    Png,
}

impl OoxmlVectorMode {
    /// Engine wire parameter value for `vector_format`.
    #[must_use]
    pub const fn as_param(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Emf => "emf",
            Self::Png => "png",
        }
    }
}

/// Slide aspect ratio choice for PowerPoint (`.pptx`) export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PptxSlideSizeChoice {
    /// 16:9 widescreen (`13.333" × 7.5"`, default).
    #[default]
    Widescreen16x9,
    /// 4:3 standard (`10" × 7.5"`).
    Standard4x3,
}

impl PptxSlideSizeChoice {
    /// Engine wire parameter value for `slide_size`.
    #[must_use]
    pub const fn as_param(self) -> &'static str {
        match self {
            Self::Widescreen16x9 => "16:9",
            Self::Standard4x3 => "4:3",
        }
    }
}

/// Return all renderable (graph + layout) sheet IDs in canonical document order.
fn ordered_renderable_ids(doc: &curvebook_doc::ProjectDocument) -> Vec<SheetId> {
    doc.graph_sheets.iter().map(|g| g.id.clone()).chain(doc.layout_sheets.iter().map(|l| l.id.clone())).collect()
}

/// Editable state for the `Export PowerPoint (.pptx)` modal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPptxState {
    #[serde(default)]
    pub selected_sheet_ids: Vec<SheetId>,
    #[serde(default)]
    pub slide_size: PptxSlideSizeChoice,
    #[serde(default = "default_export_true")]
    pub include_titles: bool,
    #[serde(default)]
    pub vector_mode: OoxmlVectorMode,
}

impl Default for ExportPptxState {
    fn default() -> Self {
        Self {
            selected_sheet_ids: Vec::new(),
            slide_size: PptxSlideSizeChoice::Widescreen16x9,
            include_titles: true,
            vector_mode: OoxmlVectorMode::Svg,
        }
    }
}

fn ordered_exportable_result_ids(doc: &curvebook_doc::ProjectDocument) -> Vec<SheetId> {
    doc.result_sheets.iter().filter(|r| !matches!(r.status, curvebook_doc::ResultStatus::Failed { .. })).map(|r| r.id.clone()).collect()
}

fn toggle_ordered_sheet_id(selected: &mut Vec<SheetId>, order: Vec<SheetId>, sheet_id: &SheetId) {
    if let Some(pos) = selected.iter().position(|id| id == sheet_id) {
        let _ = selected.try_remove(pos);
    } else {
        selected.push(sheet_id.clone());
        *selected = resolve_ordered_sheet_ids(selected, order);
    }
}

fn resolve_ordered_sheet_ids(selected: &[SheetId], order: Vec<SheetId>) -> Vec<SheetId> {
    order.into_iter().filter(|id| selected.contains(id)).collect()
}

impl ExportPptxState {
    /// Seed selected graphs & layouts from `preferred_ids` (e.g. Navigator multi-selection),
    /// falling back to the active renderable sheet, or all renderables in the project.
    pub fn seed_for_doc(&mut self, doc: &curvebook_doc::ProjectDocument, preferred_ids: &[SheetId]) {
        self.slide_size = PptxSlideSizeChoice::default();
        self.include_titles = true;
        self.vector_mode = OoxmlVectorMode::default();
        let all = ordered_renderable_ids(doc);
        let preferred = resolve_ordered_sheet_ids(preferred_ids, all.clone());
        if !preferred.is_empty() {
            self.selected_sheet_ids = preferred;
            return;
        }
        if let Some(active) = doc.active_sheet_id.as_ref()
            && all.contains(active)
        {
            self.selected_sheet_ids = vec![active.clone()];
            return;
        }
        self.selected_sheet_ids = all;
    }

    /// Toggle inclusion of `sheet_id` while preserving canonical document order.
    pub fn toggle_sheet(&mut self, doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) {
        toggle_ordered_sheet_id(&mut self.selected_sheet_ids, ordered_renderable_ids(doc), sheet_id);
    }

    /// Resolved ordered list of currently selected renderable sheet IDs that still exist in `doc`.
    #[must_use]
    pub fn resolved_sheet_ids(&self, doc: &curvebook_doc::ProjectDocument) -> Vec<SheetId> {
        resolve_ordered_sheet_ids(&self.selected_sheet_ids, ordered_renderable_ids(doc))
    }

    /// Return `true` when at least one valid graph or layout sheet is selected.
    #[must_use]
    pub fn can_export(&self, doc: &curvebook_doc::ProjectDocument) -> bool {
        !self.resolved_sheet_ids(doc).is_empty()
    }

    /// Build wire parameters for `export.pptx`.
    #[must_use]
    pub fn commit_params(&self, doc: &curvebook_doc::ProjectDocument) -> serde_json::Value {
        let resolved = self.resolved_sheet_ids(doc);
        let ids: Vec<&str> = resolved.iter().map(SheetId::as_str).collect();
        json!({
            "sheet_ids": ids,
            "slide_size": self.slide_size.as_param(),
            "include_titles": self.include_titles,
            "vector_format": self.vector_mode.as_param(),
        })
    }
}

/// Methods report scope choice for Word (`.docx`) export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DocxMethodsScopeChoice {
    /// Concise methods paragraph only (`"methods"`, default).
    #[default]
    Methods,
    /// Full statistical report (`"full"`).
    Full,
}

impl DocxMethodsScopeChoice {
    /// Engine wire parameter value for `methods_scope`.
    #[must_use]
    pub const fn as_param(self) -> &'static str {
        match self {
            Self::Methods => "methods",
            Self::Full => "full",
        }
    }
}

/// Editable state for the `Export Word (.docx)` modal.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ExportDocxState {
    #[serde(default)]
    pub selected_figure_ids: Vec<SheetId>,
    #[serde(default)]
    pub selected_result_ids: Vec<SheetId>,
    #[serde(default)]
    pub include_methods: bool,
    #[serde(default)]
    pub methods_scope: DocxMethodsScopeChoice,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub vector_mode: OoxmlVectorMode,
}

impl ExportDocxState {
    /// Seed selected figures (graphs & layouts) and non-failed result sheets from `doc`.
    pub fn seed_for_doc(&mut self, doc: &curvebook_doc::ProjectDocument) {
        self.selected_figure_ids = ordered_renderable_ids(doc);
        self.selected_result_ids = ordered_exportable_result_ids(doc);
        self.include_methods = !self.selected_result_ids.is_empty();
        self.methods_scope = DocxMethodsScopeChoice::Methods;
        self.title.clear();
        self.vector_mode = OoxmlVectorMode::default();
    }

    /// Toggle inclusion of a figure sheet (`GraphSheet` or `LayoutSheet`) in canonical document order.
    pub fn toggle_figure(&mut self, doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) {
        toggle_ordered_sheet_id(&mut self.selected_figure_ids, ordered_renderable_ids(doc), sheet_id);
    }

    /// Toggle inclusion of a non-failed `ResultSheet` in canonical document order.
    pub fn toggle_result(&mut self, doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) {
        let exportable = ordered_exportable_result_ids(doc);
        if !exportable.contains(sheet_id) {
            return;
        }
        toggle_ordered_sheet_id(&mut self.selected_result_ids, exportable, sheet_id);
    }

    /// Resolved ordered list of currently selected renderable figure IDs that exist in `doc`.
    #[must_use]
    pub fn resolved_figure_ids(&self, doc: &curvebook_doc::ProjectDocument) -> Vec<SheetId> {
        resolve_ordered_sheet_ids(&self.selected_figure_ids, ordered_renderable_ids(doc))
    }

    /// Resolved ordered list of currently selected non-failed result sheet IDs that exist in `doc`.
    #[must_use]
    pub fn resolved_result_ids(&self, doc: &curvebook_doc::ProjectDocument) -> Vec<SheetId> {
        resolve_ordered_sheet_ids(&self.selected_result_ids, ordered_exportable_result_ids(doc))
    }

    /// Return `true` when at least one non-failed result sheet exists in `doc`.
    #[must_use]
    pub fn has_exportable_results(doc: &curvebook_doc::ProjectDocument) -> bool {
        doc.result_sheets.iter().any(|r| !matches!(r.status, curvebook_doc::ResultStatus::Failed { .. }))
    }

    /// Return `true` when the selection produces a non-empty Word document.
    #[must_use]
    pub fn can_export(&self, doc: &curvebook_doc::ProjectDocument) -> bool {
        !self.resolved_figure_ids(doc).is_empty()
            || !self.resolved_result_ids(doc).is_empty()
            || (self.include_methods && Self::has_exportable_results(doc))
    }

    /// Build wire parameters for `export.docx`.
    #[must_use]
    pub fn commit_params(&self, doc: &curvebook_doc::ProjectDocument) -> serde_json::Value {
        let resolved_figures = self.resolved_figure_ids(doc);
        let resolved_results = self.resolved_result_ids(doc);
        let figure_ids: Vec<&str> = resolved_figures.iter().map(SheetId::as_str).collect();
        let result_ids: Vec<&str> = resolved_results.iter().map(SheetId::as_str).collect();
        let mut params = json!({
            "figure_sheet_ids": figure_ids,
            "result_sheet_ids": result_ids,
            "include_methods": self.include_methods,
        });
        if let Some(obj) = params.as_object_mut() {
            if self.include_methods {
                obj.insert(String::from("methods_scope"), json!(self.methods_scope.as_param()));
            }
            if !figure_ids.is_empty() {
                obj.insert(String::from("vector_format"), json!(self.vector_mode.as_param()));
            }
            let trimmed_title = self.title.trim();
            if !trimmed_title.is_empty() {
                obj.insert(String::from("title"), json!(trimmed_title));
            }
        }
        params
    }
}

#[cfg(test)]
mod tests;
