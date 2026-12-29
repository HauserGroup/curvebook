//! Interactive Format Selected Points modal state and multi-point override intents.

use curvebook_chart::ChartScene;
use curvebook_doc::{GraphSheet, PointStyleOverride, ProjectDocument, SheetId, TableArchetype};
use curvebook_palette::Rgba8;
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn format_rgba_hex(c: Rgba8) -> String {
    if c.a == 255 { format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b) } else { format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a) }
}

fn common_opt<T: PartialEq + Clone>(mut iter: impl Iterator<Item = Option<T>>) -> Option<T> {
    let first = iter.next()??;
    if iter.all(|item| item.as_ref() == Some(&first)) { Some(first) } else { None }
}

fn find_override_for_target(
    overrides: &[PointStyleOverride],
    series_index: usize,
    point_index: usize,
    subcol: Option<usize>,
) -> Option<&PointStyleOverride> {
    overrides.iter().find(|ov| ov.series_index == series_index && ov.point_index == point_index && ov.subcol == subcol).or_else(|| {
        if subcol.is_some() {
            return overrides.iter().find(|ov| ov.series_index == series_index && ov.point_index == point_index && ov.subcol.is_none());
        }
        let mut matches = overrides.iter().filter(|ov| ov.series_index == series_index && ov.point_index == point_index);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    })
}

/// Modal dialog state for styling selected graph points (`Format > Format Selected Points...`, `WF-22`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FormatSelectedPointsState {
    pub graph_sheet_id: Option<SheetId>,
    pub selected_points: Vec<(usize, usize)>,
    #[serde(default)]
    pub selected_subcols: Vec<Option<usize>>,
    pub color: Option<String>,
    pub fill_color: Option<String>,
    pub symbol: Option<String>,
    pub size_pt: Option<f64>,
    pub border_width_pt: Option<f64>,
    pub fill_mode: Option<String>,
    pub hidden: Option<bool>,
    pub show_row_labels: bool,
    pub clear_overrides: bool,
    /// True when at least one selected point already carries a saved `PointStyleOverride` on open.
    #[serde(default)]
    pub had_existing_overrides: bool,
    #[serde(default)]
    pub initial_color: Option<String>,
    #[serde(default)]
    pub initial_fill_color: Option<String>,
    #[serde(default)]
    pub initial_symbol: Option<String>,
    #[serde(default)]
    pub initial_size_pt: Option<f64>,
    #[serde(default)]
    pub initial_border_width_pt: Option<f64>,
    #[serde(default)]
    pub initial_fill_mode: Option<String>,
    #[serde(default)]
    pub initial_hidden: Option<bool>,
    #[serde(skip)]
    pub open_session_seq: u64,
}

impl FormatSelectedPointsState {
    /// Open dialog state targeting `graph_sheet_id` and `points` `(series_index, point_index)`.
    pub fn open_for_graph(&mut self, graph_sheet_id: SheetId, points: Vec<(usize, usize)>) {
        let next_seq = self.open_session_seq.wrapping_add(1);
        *self = Self { open_session_seq: next_seq, graph_sheet_id: Some(graph_sheet_id), selected_points: points, ..Self::default() };
    }

    /// Open dialog state targeting `graph_sheet_id` and `(series_index, point_index, subcol)` tuples.
    pub fn open_for_graph_with_subcols(&mut self, graph_sheet_id: SheetId, targets: Vec<(usize, usize, Option<usize>)>) {
        let next_seq = self.open_session_seq.wrapping_add(1);
        *self = Self { open_session_seq: next_seq, graph_sheet_id: Some(graph_sheet_id), ..Self::default() };
        self.set_selected_targets(targets);
    }

    /// Replace selected targets with explicit `(series_index, point_index, subcol)` tuples.
    pub fn set_selected_targets(&mut self, targets: Vec<(usize, usize, Option<usize>)>) {
        self.selected_points = targets.iter().map(|&(s, p, _)| (s, p)).collect();
        self.selected_subcols = targets.into_iter().map(|(_, _, sc)| sc).collect();
    }

    /// Populate dialog fields and initial snapshot from saved `PointStyleOverride`s on `graph`.
    pub fn seed_from_graph(&mut self, graph: &GraphSheet) {
        self.seed_from_graph_inner(graph, false);
    }

    /// Populate initial snapshot and fill only unset (`None`) draft fields from saved overrides on `graph`,
    /// preserving any explicit edits staged before fallback targets were resolved.
    pub fn seed_from_graph_preserving_edits(&mut self, graph: &GraphSheet) {
        self.seed_from_graph_inner(graph, true);
    }

    fn seed_from_graph_inner(&mut self, graph: &GraphSheet, preserve_existing_edits: bool) {
        let matched: Vec<Option<&PointStyleOverride>> = self
            .selected_points
            .iter()
            .enumerate()
            .map(|(idx, &(s, p))| {
                let sc = self.selected_subcols.get(idx).copied().flatten();
                find_override_for_target(&graph.spec.point_overrides, s, p, sc)
            })
            .collect();
        self.had_existing_overrides = matched.iter().any(Option::is_some);
        if !self.had_existing_overrides {
            return;
        }
        self.initial_color = common_opt(matched.iter().map(|ov| ov.and_then(|o| o.color).map(format_rgba_hex)));
        self.initial_fill_color = common_opt(matched.iter().map(|ov| ov.and_then(|o| o.fill_color).map(format_rgba_hex)));
        self.initial_symbol = common_opt(matched.iter().map(|ov| ov.and_then(|o| o.symbol).map(|sym| format!("{sym:?}"))));
        self.initial_size_pt = common_opt(matched.iter().map(|ov| ov.and_then(|o| o.size_pt)));
        self.initial_border_width_pt = common_opt(matched.iter().map(|ov| ov.and_then(|o| o.border_width_pt)));
        self.initial_fill_mode = common_opt(matched.iter().map(|ov| ov.and_then(|o| o.fill_mode).map(|fm| format!("{fm:?}"))));
        self.initial_hidden = common_opt(matched.iter().map(|ov| Some(ov.is_some_and(|o| o.hidden))));
        if !preserve_existing_edits || self.color.is_none() {
            self.color = self.initial_color.clone();
        }
        if !preserve_existing_edits || self.fill_color.is_none() {
            self.fill_color = self.initial_fill_color.clone();
        }
        if !preserve_existing_edits || self.symbol.is_none() {
            self.symbol = self.initial_symbol.clone();
        }
        if !preserve_existing_edits || self.size_pt.is_none() {
            self.size_pt = self.initial_size_pt;
        }
        if !preserve_existing_edits || self.border_width_pt.is_none() {
            self.border_width_pt = self.initial_border_width_pt;
        }
        if !preserve_existing_edits || self.fill_mode.is_none() {
            self.fill_mode = self.initial_fill_mode.clone();
        }
        if !preserve_existing_edits || self.hidden.is_none() {
            self.hidden = self.initial_hidden;
        }
    }

    /// Build `graph.formatSelectedPoints` command intent across all selected points.
    #[must_use]
    pub fn build_commit_intent(&self) -> Option<ToolCommandIntent> {
        let sheet_id = self.graph_sheet_id.as_ref()?;
        if self.selected_points.is_empty() {
            return None;
        }
        let points_json: Vec<Value> = self
            .selected_points
            .iter()
            .enumerate()
            .map(|(idx, &(series_index, point_index))| {
                let mut entry = json!({ "series_index": series_index, "point_index": point_index });
                if let Some(Some(sc)) = self.selected_subcols.get(idx)
                    && let Some(obj) = entry.as_object_mut()
                {
                    obj.insert(String::from("subcol"), json!(sc));
                }
                entry
            })
            .collect();
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
        payload.insert(String::from("points"), Value::Array(points_json));
        if self.clear_overrides {
            payload.insert(String::from("mode"), json!("clear"));
            return Some(ToolCommandIntent::new("graph.formatSelectedPoints", Value::Object(payload)));
        }

        let mut has_patch = false;
        let mut insert_clearable = |key: &str, val: Option<Value>| {
            payload.insert(String::from(key), val.unwrap_or(Value::Null));
            has_patch = true;
        };
        if self.color != self.initial_color {
            insert_clearable("color", self.color.as_ref().map(|v| json!(v)));
        }
        if self.fill_color != self.initial_fill_color {
            insert_clearable("fill_color", self.fill_color.as_ref().map(|v| json!(v)));
        }
        if self.symbol != self.initial_symbol {
            insert_clearable("symbol", self.symbol.as_ref().map(|v| json!(v)));
        }
        if self.size_pt != self.initial_size_pt {
            insert_clearable("size_pt", self.size_pt.map(|v| json!(v)));
        }
        if self.border_width_pt != self.initial_border_width_pt {
            insert_clearable("border_width_pt", self.border_width_pt.map(|v| json!(v)));
        }
        if self.fill_mode != self.initial_fill_mode {
            insert_clearable("fill_mode", self.fill_mode.as_ref().map(|v| json!(v)));
        }
        if self.hidden != self.initial_hidden
            && let Some(h) = self.hidden
        {
            payload.insert(String::from("hidden"), json!(h));
            has_patch = true;
        }
        if has_patch {
            payload.insert(String::from("mode"), json!("merge"));
            Some(ToolCommandIntent::new("graph.formatSelectedPoints", Value::Object(payload)))
        } else {
            None
        }
    }

    /// Build optional `graph.addAnnotation` intents displaying row labels when `show_row_labels` is true.
    #[must_use]
    pub fn build_row_label_intents(&self, doc: &ProjectDocument) -> Vec<ToolCommandIntent> {
        self.build_row_label_intents_for_scene(doc, None)
    }

    /// Build `graph.addAnnotation` row-label intents placed near each point's plotted coordinates
    /// (with deterministic collision-staggered fallback offsets when a point is off-scene).
    #[must_use]
    pub fn build_row_label_intents_for_scene(&self, doc: &ProjectDocument, scene: Option<&ChartScene>) -> Vec<ToolCommandIntent> {
        if !self.show_row_labels {
            return Vec::new();
        }
        let Some(ref graph_id) = self.graph_sheet_id else {
            return Vec::new();
        };
        let Some(gs) = doc.graph_sheet(graph_id) else {
            return Vec::new();
        };
        let ds = doc
            .data_sheet(&gs.spec.primary_source_sheet_id)
            .or_else(|| doc.result_sheet(&gs.spec.primary_source_sheet_id).and_then(|rs| rs.analyzable_data.as_ref()));
        let mut intents = Vec::new();
        let mut placed_positions: Vec<(f64, f64)> = Vec::new();
        for (idx, &(series_idx, point_idx)) in self.selected_points.iter().enumerate() {
            let subcol_filter = self.selected_subcols.get(idx).copied().flatten();
            let label =
                ds.and_then(|d| row_title_at(&d.archetype, point_idx)).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Row {}", point_idx + 1));
            let plotted = scene.and_then(|sc| {
                sc.plotted_points
                    .iter()
                    .find(|pt| {
                        pt.source_cell.row == point_idx
                            && pt.source_cell.col == series_idx
                            && subcol_filter.is_none_or(|s| pt.source_cell.subcol == s)
                    })
                    .or_else(|| sc.plotted_points.iter().find(|pt| pt.source_cell.row == point_idx))
            });
            let (mut x_pt, mut y_pt) = if let Some(pt) = plotted {
                (pt.center_pt.x + 8.0, (pt.center_pt.y - 18.0).max(4.0))
            } else {
                let col_slot = (idx % 3) as f64;
                let row_slot = (idx / 3) as f64;
                (72.0 + col_slot * 124.0, 48.0 + row_slot * 30.0)
            };
            while placed_positions.iter().any(|&(px, py)| (px - x_pt).abs() < 48.0 && (py - y_pt).abs() < 18.0) {
                y_pt += 20.0;
                if y_pt > 260.0 {
                    y_pt = 24.0;
                    x_pt += 88.0;
                }
            }
            placed_positions.push((x_pt, y_pt));
            intents.push(ToolCommandIntent::new(
                "graph.addAnnotation",
                json!({
                    "sheet_id": graph_id.as_str(),
                    "kind": "text",
                    "text": label,
                    "x_pt": x_pt,
                    "y_pt": y_pt,
                }),
            ));
        }
        intents
    }
}

fn row_title_at(arch: &TableArchetype, row: usize) -> Option<String> {
    crate::dialogs_canvas::data_row_title(arch, row).map(str::to_owned)
}
