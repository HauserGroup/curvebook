//! Interactive Format Selected Points modal state and multi-point override intents.

use curvebook_chart::ChartScene;
use curvebook_doc::{ProjectDocument, SheetId, TableArchetype};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
}

impl FormatSelectedPointsState {
    /// Open dialog state targeting `graph_sheet_id` and `points` `(series_index, point_index)`.
    pub fn open_for_graph(&mut self, graph_sheet_id: SheetId, points: Vec<(usize, usize)>) {
        *self = Self::default();
        self.graph_sheet_id = Some(graph_sheet_id);
        self.selected_points = points;
    }

    /// Open dialog state targeting `graph_sheet_id` and `(series_index, point_index, subcol)` tuples.
    pub fn open_for_graph_with_subcols(&mut self, graph_sheet_id: SheetId, targets: Vec<(usize, usize, Option<usize>)>) {
        *self = Self::default();
        self.graph_sheet_id = Some(graph_sheet_id);
        self.set_selected_targets(targets);
    }

    /// Replace selected targets with explicit `(series_index, point_index, subcol)` tuples.
    pub fn set_selected_targets(&mut self, targets: Vec<(usize, usize, Option<usize>)>) {
        self.selected_points = targets.iter().map(|&(s, p, _)| (s, p)).collect();
        self.selected_subcols = targets.into_iter().map(|(_, _, sc)| sc).collect();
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
        let mut insert_patch = |key: &str, val: Option<Value>| {
            if let Some(v) = val {
                payload.insert(String::from(key), v);
                has_patch = true;
            }
        };
        insert_patch("color", self.color.as_ref().map(|v| json!(v)));
        insert_patch("fill_color", self.fill_color.as_ref().map(|v| json!(v)));
        insert_patch("symbol", self.symbol.as_ref().map(|v| json!(v)));
        insert_patch("size_pt", self.size_pt.map(|v| json!(v)));
        insert_patch("border_width_pt", self.border_width_pt.map(|v| json!(v)));
        insert_patch("fill_mode", self.fill_mode.as_ref().map(|v| json!(v)));
        insert_patch("hidden", self.hidden.map(|v| json!(v)));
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
    match arch {
        TableArchetype::Xy(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Column(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Grouped(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Contingency(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Survival(t) => t.row_titles.get(row).cloned(),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).cloned(),
        TableArchetype::MultipleVariables(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Nested(t) => t.row_titles.get(row).cloned(),
    }
}
