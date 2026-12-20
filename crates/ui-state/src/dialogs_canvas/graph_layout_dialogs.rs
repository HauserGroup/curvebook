//! Modal dialog state machines for R13 graph/layout workflows (`Create New Graph`, `Equalize Scaling`,
//! `Format Embedded Table`, and `Format Image`).

use curvebook_doc::{
    CropInsetsPt, EmbeddedTableStyle, GraphAnnotation, GraphSheet, ImageBorderSpec, LayoutItem, LayoutSheet, PhysicalUnit, ProjectDocument, RectPt,
    SheetId,
};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// State for the `Create New Graph...` modal dialog (`WF-56` / `R13.3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateGraphDialogState {
    pub source_sheet_id: Option<SheetId>,
    pub source_candidates: Vec<(SheetId, String)>,
    pub kind_slug: String,
    pub one_per_data_set: bool,
    pub y_axis_title: String,
    pub graph_title: String,
}

impl Default for CreateGraphDialogState {
    fn default() -> Self {
        Self {
            source_sheet_id: None,
            source_candidates: Vec::new(),
            kind_slug: String::from("auto"),
            one_per_data_set: false,
            y_axis_title: String::new(),
            graph_title: String::new(),
        }
    }
}

impl CreateGraphDialogState {
    /// Populate candidate upstream tables/analyzable results and select `preferred_source` or the first valid source.
    pub fn open_for_document(&mut self, doc: &ProjectDocument, preferred_source: Option<&SheetId>) {
        *self = Self::default();
        self.source_candidates.extend(doc.data_sheets.iter().map(|ds| (ds.id.clone(), ds.title.clone())));
        self.source_candidates
            .extend(doc.result_sheets.iter().filter(|rs| rs.analyzable_data.is_some()).map(|rs| (rs.id.clone(), rs.title().to_owned())));
        let has_cand = |id: &&SheetId| self.source_candidates.iter().any(|(cid, _)| cid == *id);
        self.source_sheet_id = preferred_source
            .filter(has_cand)
            .or_else(|| doc.active_sheet_id.as_ref().filter(has_cand))
            .cloned()
            .or_else(|| self.source_candidates.first().map(|(id, _)| id.clone()));
    }

    /// Build the `graph.create` engine command intent on confirmation.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let src = self.source_sheet_id.as_ref()?;
        let mut obj = serde_json::Map::from_iter([(String::from("data_sheet_id"), json!(src.as_str()))]);
        if !self.kind_slug.is_empty() && self.kind_slug != "auto" {
            obj.insert(String::from("kind"), json!(self.kind_slug));
        }
        if self.one_per_data_set {
            obj.insert(String::from("one_per_data_set"), json!(true));
        }
        for (key, raw) in [("y_axis_title", &self.y_axis_title), ("title", &self.graph_title)] {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                obj.insert(String::from(key), json!(trimmed));
            }
        }
        Some(ToolCommandIntent::new("graph.create", Value::Object(obj)))
    }
}

/// State for the `Equalize Scaling...` modal dialog (`WF-63` / `R13.5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqualizeScalingDialogState {
    pub layout_sheet_id: Option<SheetId>,
    pub mode: String,
    pub explicit_percent: f64,
    pub selected_panel_ids: Vec<String>,
    pub available_panels: Vec<(String, String)>,
}

impl Default for EqualizeScalingDialogState {
    fn default() -> Self {
        Self {
            layout_sheet_id: None,
            mode: String::from("match_smallest"),
            explicit_percent: 100.0,
            selected_panel_ids: Vec::new(),
            available_panels: Vec::new(),
        }
    }
}

impl EqualizeScalingDialogState {
    /// Populate available live graph panels on `layout` and reset mode defaults.
    pub fn open_for_layout(&mut self, doc: &ProjectDocument, layout: &LayoutSheet) {
        *self = Self { layout_sheet_id: Some(layout.id.clone()), ..Self::default() };
        for (lg_idx, item) in layout.spec.items.iter().filter(|it| matches!(it, LayoutItem::LiveGraph { .. })).enumerate() {
            if let LayoutItem::LiveGraph { id, graph_sheet_id, badge_override, .. } = item {
                let title = doc.graph_sheet(graph_sheet_id).map_or_else(|| graph_sheet_id.as_str().to_owned(), |g| g.title.clone());
                let effective_badge = badge_override.clone().or_else(|| layout.spec.panel_badges.badge_for(lg_idx));
                let display = match effective_badge {
                    Some(b) if !b.is_empty() => format!("{b}: {title}"),
                    _ => title,
                };
                self.available_panels.push((id.clone(), display));
            }
        }
    }

    /// Build the `layout.equalizeScaling` engine command intent on confirmation.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let lid = self.layout_sheet_id.as_ref()?;
        if self.available_panels.is_empty() {
            return None;
        }
        let mut obj = serde_json::Map::from_iter([(String::from("sheet_id"), json!(lid.as_str())), (String::from("mode"), json!(self.mode))]);
        if self.mode == "explicit_percent" {
            if !self.explicit_percent.is_finite() || self.explicit_percent <= 0.0 {
                return None;
            }
            obj.insert(String::from("percent"), json!(self.explicit_percent));
        }
        if !self.selected_panel_ids.is_empty() {
            obj.insert(String::from("panel_ids"), json!(self.selected_panel_ids));
        }
        Some(ToolCommandIntent::new("layout.equalizeScaling", Value::Object(obj)))
    }
}

/// Modal state for `Format Embedded Table...` (`WF-58` / `R13.4`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatEmbeddedTableDialogState {
    pub sheet_id: Option<SheetId>,
    pub target_index: usize,
    pub is_layout: bool,
    pub source_label: String,
    pub bounds_pt: RectPt,
    pub style: EmbeddedTableStyle,
}

impl Default for FormatEmbeddedTableDialogState {
    fn default() -> Self {
        Self {
            sheet_id: None,
            target_index: 0,
            is_layout: false,
            source_label: String::new(),
            bounds_pt: RectPt::new(180.0, 40.0, 180.0, 90.0),
            style: EmbeddedTableStyle::default(),
        }
    }
}

impl FormatEmbeddedTableDialogState {
    fn populate(
        &mut self,
        sheet_id: SheetId,
        target_index: usize,
        is_layout: bool,
        src_title: String,
        tab_id: Option<&String>,
        (bounds_pt, style): (RectPt, EmbeddedTableStyle),
    ) {
        self.sheet_id = Some(sheet_id);
        self.target_index = target_index;
        self.is_layout = is_layout;
        self.source_label = tab_id.map_or(src_title.clone(), |t| format!("{src_title} · {t}"));
        self.bounds_pt = bounds_pt;
        self.style = style;
    }

    /// Populate draft state from `gs.spec.annotations[ann_idx]`.
    pub fn open_for_graph(&mut self, doc: &ProjectDocument, gs: &GraphSheet, ann_idx: usize) -> bool {
        let Some(GraphAnnotation::EmbeddedResultTable { result_sheet_id, tab_id, bounds_pt, style, .. }) = gs.spec.annotations.get(ann_idx) else {
            return false;
        };
        let rs_title = doc.result_sheet(result_sheet_id).map_or_else(|| result_sheet_id.as_str().to_owned(), |r| r.title().to_owned());
        self.populate(gs.id.clone(), ann_idx, false, rs_title, tab_id.as_ref(), (*bounds_pt, *style));
        true
    }

    /// Populate draft state from `ls.spec.items[item_idx]`.
    pub fn open_for_layout(&mut self, doc: &ProjectDocument, ls: &LayoutSheet, item_idx: usize) -> bool {
        let Some(LayoutItem::LiveTable { source_sheet_id, tab_id, bounds_pt, style, .. }) = ls.spec.items.get(item_idx) else {
            return false;
        };
        let src_title = doc
            .result_sheet(source_sheet_id)
            .map(|r| r.title().to_owned())
            .or_else(|| doc.data_sheet(source_sheet_id).map(|d| d.title.clone()))
            .or_else(|| doc.info_sheet(source_sheet_id).map(|i| i.title.clone()))
            .unwrap_or_else(|| source_sheet_id.as_str().to_owned());
        self.populate(ls.id.clone(), item_idx, true, src_title, tab_id.as_ref(), (*bounds_pt, *style));
        true
    }

    /// Build single atomic `graph.setSpec` or `layout.setSpec` intent updating the target table item.
    #[must_use]
    pub fn commit_intent(&self, doc: &ProjectDocument) -> Option<ToolCommandIntent> {
        let sid = self.sheet_id.as_ref()?;
        if !self.bounds_pt.x.is_finite()
            || !self.bounds_pt.y.is_finite()
            || !self.bounds_pt.width.is_finite()
            || !self.bounds_pt.height.is_finite()
            || self.bounds_pt.width <= 0.0
            || self.bounds_pt.height <= 0.0
        {
            return None;
        }
        if self.is_layout {
            let ls = doc.layout_sheet(sid)?;
            let mut items = ls.spec.items.clone();
            let item = items.get_mut(self.target_index)?;
            let LayoutItem::LiveTable { bounds_pt, style, .. } = item else {
                return None;
            };
            *bounds_pt = self.bounds_pt;
            *style = self.style;
            Some(ToolCommandIntent::new("layout.setSpec", json!({ "sheet_id": sid.as_str(), "spec": { "items": items } })))
        } else {
            let gs = doc.graph_sheet(sid)?;
            let mut annotations = gs.spec.annotations.clone();
            let ann = annotations.get_mut(self.target_index)?;
            let GraphAnnotation::EmbeddedResultTable { bounds_pt, style, .. } = ann else {
                return None;
            };
            *bounds_pt = self.bounds_pt;
            *style = self.style;
            Some(ToolCommandIntent::new("graph.setSpec", json!({ "sheet_id": sid.as_str(), "spec": { "annotations": annotations } })))
        }
    }
}

const fn default_points_unit() -> PhysicalUnit {
    PhysicalUnit::Points
}

/// Modal state for `Format Image...` (`WF-57` / `R13.7`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatImageDialogState {
    pub sheet_id: Option<SheetId>,
    pub target_index: usize,
    pub is_layout: bool,
    pub asset_id: String,
    pub pixel_size: Option<(u32, u32)>,
    pub bounds_pt: RectPt,
    #[serde(default = "default_points_unit")]
    pub display_unit: PhysicalUnit,
    pub rotation_deg: f64,
    pub lock_aspect_ratio: bool,
    pub crop: CropInsetsPt,
    pub border_enabled: bool,
    pub border_width_pt: f64,
    pub border_color: Rgba8,
    pub border_dash: LineDashStyle,
}

impl Default for FormatImageDialogState {
    fn default() -> Self {
        Self {
            sheet_id: None,
            target_index: 0,
            is_layout: false,
            asset_id: String::new(),
            pixel_size: None,
            bounds_pt: RectPt::new(24.0, 24.0, 120.0, 90.0),
            display_unit: PhysicalUnit::Points,
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt::default(),
            border_enabled: false,
            border_width_pt: 0.75,
            border_color: Rgba8::BLACK,
            border_dash: LineDashStyle::Solid,
        }
    }
}

struct FormatImageSeed<'a> {
    doc: &'a ProjectDocument,
    sheet_id: SheetId,
    target_index: usize,
    is_layout: bool,
    asset_id: &'a str,
    bounds_pt: RectPt,
    rotation_deg: f64,
    lock_aspect_ratio: bool,
    crop: CropInsetsPt,
    border: Option<ImageBorderSpec>,
}

impl FormatImageDialogState {
    fn populate_common(&mut self, seed: FormatImageSeed<'_>) {
        self.sheet_id = Some(seed.sheet_id);
        self.target_index = seed.target_index;
        self.is_layout = seed.is_layout;
        self.asset_id = seed.asset_id.to_owned();
        self.pixel_size = seed.doc.image_asset(seed.asset_id).map(|a| a.pixel_size);
        self.bounds_pt = seed.bounds_pt;
        self.rotation_deg = seed.rotation_deg;
        self.lock_aspect_ratio = seed.lock_aspect_ratio;
        self.crop = seed.crop;
        if let Some(b) = seed.border {
            self.border_enabled = true;
            self.border_width_pt = b.width_pt;
            self.border_color = b.color;
            self.border_dash = b.dash;
        } else {
            self.border_enabled = false;
            self.border_width_pt = 0.75;
            self.border_color = Rgba8::BLACK;
            self.border_dash = LineDashStyle::Solid;
        }
    }

    /// Populate draft state from `gs.spec.annotations[ann_idx]`.
    pub fn open_for_graph(&mut self, doc: &ProjectDocument, gs: &GraphSheet, ann_idx: usize) -> bool {
        let Some(GraphAnnotation::EmbeddedImage { asset_id, bounds_pt, rotation_deg, lock_aspect_ratio, crop, border }) =
            gs.spec.annotations.get(ann_idx)
        else {
            return false;
        };
        self.populate_common(FormatImageSeed {
            doc,
            sheet_id: gs.id.clone(),
            target_index: ann_idx,
            is_layout: false,
            asset_id,
            bounds_pt: *bounds_pt,
            rotation_deg: *rotation_deg,
            lock_aspect_ratio: *lock_aspect_ratio,
            crop: *crop,
            border: *border,
        });
        true
    }

    /// Populate draft state from `ls.spec.items[item_idx]`.
    pub fn open_for_layout(&mut self, doc: &ProjectDocument, ls: &LayoutSheet, item_idx: usize) -> bool {
        let Some(LayoutItem::EmbeddedImage { asset_id, bounds_pt, rotation_deg, lock_aspect_ratio, crop, border, .. }) = ls.spec.items.get(item_idx)
        else {
            return false;
        };
        self.populate_common(FormatImageSeed {
            doc,
            sheet_id: ls.id.clone(),
            target_index: item_idx,
            is_layout: true,
            asset_id,
            bounds_pt: *bounds_pt,
            rotation_deg: *rotation_deg,
            lock_aspect_ratio: *lock_aspect_ratio,
            crop: *crop,
            border: *border,
        });
        true
    }

    /// Intrinsic height/width aspect ratio falling back to current bounds aspect ratio.
    #[must_use]
    pub fn aspect_h_over_w(&self) -> f64 {
        self.pixel_size
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(w, h)| f64::from(h) / f64::from(w))
            .unwrap_or_else(|| if self.bounds_pt.width > 0.0 { self.bounds_pt.height / self.bounds_pt.width } else { 1.0 })
    }

    /// Build `graph.updateImage` or `layout.updateImage` engine intent cleanly.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let sid = self.sheet_id.as_ref()?;
        if !self.bounds_pt.x.is_finite()
            || !self.bounds_pt.y.is_finite()
            || !self.bounds_pt.width.is_finite()
            || !self.bounds_pt.height.is_finite()
            || self.bounds_pt.width <= 0.0
            || self.bounds_pt.height <= 0.0
            || !self.rotation_deg.is_finite()
            || !self.crop.left_pt.is_finite()
            || !self.crop.right_pt.is_finite()
            || !self.crop.top_pt.is_finite()
            || !self.crop.bottom_pt.is_finite()
            || self.crop.left_pt < 0.0
            || self.crop.right_pt < 0.0
            || self.crop.top_pt < 0.0
            || self.crop.bottom_pt < 0.0
            || (self.border_enabled && (!self.border_width_pt.is_finite() || self.border_width_pt < 0.0))
        {
            return None;
        }
        let dash_slug = match self.border_dash {
            LineDashStyle::Solid => "solid",
            LineDashStyle::Dashed => "dashed",
            LineDashStyle::Dotted => "dotted",
            LineDashStyle::DashDot => "dash_dot",
            LineDashStyle::DashDotDot => "dash_dot_dot",
            LineDashStyle::LongDash => "long_dash",
        };
        let border_val = if self.border_enabled {
            let c = self.border_color;
            json!({
                "width_pt": self.border_width_pt,
                "color": format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a),
                "dash": dash_slug,
            })
        } else {
            Value::Null
        };
        let (cmd_id, idx_key) = if self.is_layout { ("layout.updateImage", "item_index") } else { ("graph.updateImage", "annotation_index") };
        let mut payload = json!({
            "sheet_id": sid.as_str(),
            "bounds_pt": [self.bounds_pt.x, self.bounds_pt.y, self.bounds_pt.width, self.bounds_pt.height],
            "rotation_deg": self.rotation_deg,
            "lock_aspect_ratio": self.lock_aspect_ratio,
            "crop": {
                "left_pt": self.crop.left_pt,
                "right_pt": self.crop.right_pt,
                "top_pt": self.crop.top_pt,
                "bottom_pt": self.crop.bottom_pt,
            },
            "border": border_val,
        });
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(String::from(idx_key), json!(self.target_index));
        }
        Some(ToolCommandIntent::new(cmd_id, payload))
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ProjectDocument, SheetId};

    use super::{EqualizeScalingDialogState, FormatEmbeddedTableDialogState, FormatImageDialogState};

    #[test]
    fn graph_layout_dialogs_reject_non_finite_or_out_of_domain_dimensions() {
        let doc = ProjectDocument::new("graph-layout-dlg").unwrap();

        let eq = EqualizeScalingDialogState {
            layout_sheet_id: Some(SheetId::from("ls-1")),
            available_panels: vec![(String::from("p1"), String::from("A"))],
            mode: String::from("explicit_percent"),
            explicit_percent: f64::NAN,
            ..EqualizeScalingDialogState::default()
        };
        assert!(eq.commit_intent().is_none());

        let mut tbl = FormatEmbeddedTableDialogState { sheet_id: Some(SheetId::from("gs-1")), ..FormatEmbeddedTableDialogState::default() };
        tbl.bounds_pt.width = f64::INFINITY;
        assert!(tbl.commit_intent(&doc).is_none());
        tbl.bounds_pt.width = 0.0;
        assert!(tbl.commit_intent(&doc).is_none());

        let mut img = FormatImageDialogState { sheet_id: Some(SheetId::from("gs-1")), rotation_deg: f64::NAN, ..FormatImageDialogState::default() };
        assert!(img.commit_intent().is_none());
        img.rotation_deg = 0.0;
        img.crop.left_pt = -1.0;
        assert!(img.commit_intent().is_none());
    }
}
