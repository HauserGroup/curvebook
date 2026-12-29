//! `Apply Pipeline From...` modal state (`sheet.applyPipeline`, `R24.9`).

use std::collections::HashSet;

use curvebook_doc::{LayoutItem, ProjectDocument, SheetId, TableKind};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::ToolCommandIntent;

/// Candidate donor data table that owns at least one live analysis or initialized graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPipelineDonorCandidate {
    pub sheet_id: SheetId,
    pub title: String,
    pub kind: TableKind,
    pub analysis_count: usize,
    pub graph_count: usize,
    pub layout_count: usize,
}

/// Modal state for applying a donor data table's live analysis/graph/layout pipeline onto
/// one or more already-populated data tables (`sheet.applyPipeline`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ApplyPipelineState {
    #[serde(default)]
    pub donor_source_external: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_path: Option<String>,
    #[serde(default)]
    pub donor_path_draft: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_error: Option<String>,
    pub donor_sheet_id: Option<SheetId>,
    pub donor_candidates: Vec<ApplyPipelineDonorCandidate>,
    pub target_sheet_id: Option<SheetId>,
    #[serde(default)]
    pub target_sheet_ids: Vec<SheetId>,
    #[serde(default)]
    pub all_data_candidates: Vec<(SheetId, String, TableKind)>,
    #[serde(default)]
    pub prefix: String,
    pub apply_analyses: bool,
    pub apply_graphs: bool,
    pub apply_layouts: bool,
    pub replace_uninitialized_graphs: bool,
    pub reset_manual_axis_limits: bool,
}

/// Count `(live_analyses, initialized_graphs, layouts)` downstream of `root_data_id`.
#[must_use]
pub fn count_live_pipeline_sheets(doc: &ProjectDocument, root_data_id: &SheetId) -> (usize, usize, usize) {
    let mut family: HashSet<SheetId> = HashSet::from([root_data_id.clone()]);
    let mut analysis_count = 0usize;
    loop {
        let mut progress = false;
        for rs in &doc.result_sheets {
            if rs.is_imported() || family.contains(&rs.id) {
                continue;
            }
            if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| family.contains(src)) {
                family.insert(rs.id.clone());
                analysis_count += 1;
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    let mut graph_ids: HashSet<SheetId> = HashSet::new();
    for gs in &doc.graph_sheets {
        if !gs.initialized {
            continue;
        }
        let refs_family =
            family.contains(&gs.spec.primary_source_sheet_id)
                || gs.spec.series.iter().any(|s| {
                    family.contains(&s.source_sheet_id) || s.regression_overlay.as_ref().is_some_and(|ov| family.contains(&ov.result_sheet_id))
                })
                || gs.spec.compact_letter_display.as_ref().is_some_and(|cld| family.contains(&cld.result_sheet_id))
                || gs.spec.comparisons.iter().any(|c| family.contains(&c.result_sheet_id));
        if refs_family {
            graph_ids.insert(gs.id.clone());
        }
    }
    let layout_count = doc
        .layout_sheets
        .iter()
        .filter(|ls| {
            ls.spec.items.iter().any(|item| match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => graph_ids.contains(graph_sheet_id),
                LayoutItem::LiveTable { source_sheet_id, .. } => family.contains(source_sheet_id),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => false,
            })
        })
        .count();
    (analysis_count, graph_ids.len(), layout_count)
}

/// Return `true` when `doc` has at least one donor data sheet with a live pipeline and at least
/// one other data sheet of the same [`TableKind`] to receive it.
#[must_use]
pub fn has_applicable_pipeline_pair(doc: &ProjectDocument, preferred_targets: Option<&[SheetId]>) -> bool {
    let donors: Vec<(SheetId, TableKind)> = doc
        .data_sheets
        .iter()
        .filter_map(|ds| {
            let (a, g, _) = count_live_pipeline_sheets(doc, &ds.id);
            (a > 0 || g > 0).then_some((ds.id.clone(), ds.kind()))
        })
        .collect();
    if donors.is_empty() {
        return false;
    }
    match preferred_targets {
        Some(targets) if !targets.is_empty() => {
            targets.iter().any(|tid| doc.data_sheet(tid).is_some_and(|tds| donors.iter().any(|(did, dkind)| *dkind == tds.kind() && did != tid)))
        }
        _ => doc.data_sheets.iter().any(|tds| donors.iter().any(|(did, dkind)| *dkind == tds.kind() && *did != tds.id)),
    }
}

/// Discover all donor data tables in `doc` that own at least one live analysis or initialized graph.
#[must_use]
pub fn discover_pipeline_donor_candidates(doc: &ProjectDocument) -> Vec<ApplyPipelineDonorCandidate> {
    doc.data_sheets
        .iter()
        .filter_map(|ds| {
            let (analysis_count, graph_count, layout_count) = count_live_pipeline_sheets(doc, &ds.id);
            (analysis_count > 0 || graph_count > 0).then(|| ApplyPipelineDonorCandidate {
                sheet_id: ds.id.clone(),
                title: ds.title.clone(),
                kind: ds.kind(),
                analysis_count,
                graph_count,
                layout_count,
            })
        })
        .collect()
}

impl ApplyPipelineState {
    /// Discover donor tables with live pipelines and pre-select targets for `targets`.
    pub fn open_for_targets(&mut self, targets: &[SheetId], doc: &ProjectDocument) {
        self.donor_source_external = false;
        self.donor_path = None;
        self.donor_path_draft.clear();
        self.donor_error = None;
        self.all_data_candidates = doc.data_sheets.iter().map(|ds| (ds.id.clone(), ds.title.clone(), ds.kind())).collect();
        self.donor_candidates = discover_pipeline_donor_candidates(doc);

        let mut selected: Vec<SheetId> = Vec::new();
        for tid in targets {
            if doc.data_sheet(tid).is_some() && !selected.contains(tid) {
                selected.push(tid.clone());
            }
        }
        if selected.is_empty()
            && let Some(first) = doc.data_sheets.first()
        {
            selected.push(first.id.clone());
        }

        // Prefer a donor matching the first selected target's archetype that is not the sole target.
        let primary_kind = selected.first().and_then(|id| doc.data_sheet(id)).map(curvebook_doc::DataSheet::kind);
        let chosen_donor = if let Some(kind) = primary_kind {
            self.donor_candidates
                .iter()
                .find(|d| d.kind == kind && !(selected.len() == 1 && selected.first() == Some(&d.sheet_id)))
                .or_else(|| self.donor_candidates.iter().find(|d| d.kind == kind))
                .or_else(|| self.donor_candidates.first())
        } else {
            self.donor_candidates.first()
        };

        self.donor_sheet_id = chosen_donor.map(|d| d.sheet_id.clone());

        // If the user invoked Apply Pipeline while focused on the sole donor table itself,
        // automatically select the other compatible table(s) as targets instead of leaving none selected.
        if let Some(ref donor_id) = self.donor_sheet_id {
            let donor_kind = doc.data_sheet(donor_id).map(curvebook_doc::DataSheet::kind);
            selected.retain(|tid| tid != donor_id && doc.data_sheet(tid).map(curvebook_doc::DataSheet::kind) == donor_kind);
            if selected.is_empty() {
                selected = self
                    .all_data_candidates
                    .iter()
                    .filter(|(id, _, k)| id != donor_id && Some(*k) == donor_kind)
                    .map(|(id, _, _)| id.clone())
                    .collect();
            }
        }

        self.target_sheet_id = selected.first().cloned();
        self.target_sheet_ids = selected;
        self.prefix.clear();
        self.apply_analyses = true;
        self.apply_graphs = true;
        self.apply_layouts = false;
        self.replace_uninitialized_graphs = true;
        self.reset_manual_axis_limits = true;
    }

    /// Switch back to donors from the current in-memory project.
    pub fn use_current_project(&mut self, doc: &ProjectDocument) {
        let prev_targets = self.target_sheet_ids.clone();
        self.donor_source_external = false;
        self.donor_path = None;
        self.donor_error = None;
        self.donor_candidates = discover_pipeline_donor_candidates(doc);
        let primary_kind = prev_targets.first().and_then(|id| doc.data_sheet(id)).map(curvebook_doc::DataSheet::kind);
        let chosen = if let Some(kind) = primary_kind {
            self.donor_candidates
                .iter()
                .find(|d| d.kind == kind && !(prev_targets.len() == 1 && prev_targets.first() == Some(&d.sheet_id)))
                .or_else(|| self.donor_candidates.iter().find(|d| d.kind == kind))
                .or_else(|| self.donor_candidates.first())
        } else {
            self.donor_candidates.first()
        };
        if let Some(donor) = chosen {
            let id = donor.sheet_id.clone();
            self.set_donor(id);
        } else {
            self.donor_sheet_id = None;
        }
    }

    /// Populate cached external donor candidates loaded from `path` (read-only).
    pub fn set_external_donors(&mut self, path: String, donors: Vec<ApplyPipelineDonorCandidate>) {
        self.donor_source_external = true;
        self.donor_path_draft = path.clone();
        self.donor_path = Some(path);
        self.donor_error = None;
        self.donor_candidates = donors;
        let preferred_kind =
            self.target_sheet_ids.first().and_then(|tid| self.all_data_candidates.iter().find(|(id, _, _)| id == tid).map(|(_, _, k)| *k));
        let chosen = preferred_kind
            .and_then(|kind| self.donor_candidates.iter().find(|d| d.kind == kind))
            .or_else(|| self.donor_candidates.first())
            .map(|d| d.sheet_id.clone());
        match chosen {
            Some(id) => self.set_donor(id),
            None => self.donor_sheet_id = None,
        }
    }

    /// Record a failed external donor file load without mutating local target selection.
    pub fn set_external_error(&mut self, path: String, error: String) {
        self.donor_source_external = true;
        self.donor_path_draft = path;
        self.donor_path = None;
        self.donor_candidates.clear();
        self.donor_sheet_id = None;
        self.donor_error = Some(error);
    }

    /// Return the [`TableKind`] of the currently selected donor sheet.
    #[must_use]
    pub fn donor_kind(&self) -> Option<TableKind> {
        let donor_id = self.donor_sheet_id.as_ref()?;
        self.donor_candidates.iter().find(|c| &c.sheet_id == donor_id).map(|c| c.kind)
    }

    /// Return compatible target data sheet candidates (same archetype as the active donor, excluding
    /// the donor when applying within the current project).
    #[must_use]
    pub fn compatible_target_candidates(&self) -> Vec<(SheetId, String)> {
        let Some(donor_id) = self.donor_sheet_id.as_ref() else {
            return Vec::new();
        };
        let Some(donor_kind) = self.donor_kind() else {
            return Vec::new();
        };
        let external = self.donor_path.is_some();
        self.all_data_candidates
            .iter()
            .filter(|(id, _, kind)| (external || id != donor_id) && *kind == donor_kind)
            .map(|(id, title, _)| (id.clone(), title.clone()))
            .collect()
    }

    /// Select a new donor and reconcile the target selection to compatible tables.
    pub fn set_donor(&mut self, donor_id: SheetId) {
        self.donor_sheet_id = Some(donor_id.clone());
        let compatible: Vec<SheetId> = self.compatible_target_candidates().into_iter().map(|(id, _)| id).collect();
        self.target_sheet_ids.retain(|tid| compatible.contains(tid));
        if self.target_sheet_ids.is_empty()
            && let Some(first) = compatible.first()
        {
            self.target_sheet_ids.push(first.clone());
        }
        self.target_sheet_id = self.target_sheet_ids.first().cloned();
    }

    /// Emit a `"sheet.applyPipeline"` command intent when valid donor, targets, and at least one apply flag are selected.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        if self.donor_source_external && self.donor_path.as_deref() != Some(self.donor_path_draft.trim()) {
            return None;
        }
        let donor = self.donor_sheet_id.as_ref()?;
        if !self.apply_analyses && !self.apply_graphs && !self.apply_layouts {
            return None;
        }
        let external = self.donor_path.is_some();
        let targets: Vec<&str> = self.target_sheet_ids.iter().filter(|id| external || *id != donor).map(SheetId::as_str).collect();
        if targets.is_empty() {
            return None;
        }
        let mut payload = json!({
            "donor_sheet_id": donor.as_str(),
            "apply_analyses": self.apply_analyses,
            "apply_graphs": self.apply_graphs,
            "apply_layouts": self.apply_layouts,
        });
        let obj = payload.as_object_mut()?;
        if self.apply_graphs {
            obj.insert(String::from("replace_uninitialized_graphs"), json!(self.replace_uninitialized_graphs));
            obj.insert(String::from("reset_manual_axis_limits"), json!(self.reset_manual_axis_limits));
        }
        if let Some(ref dp) = self.donor_path {
            obj.insert(String::from("donor_path"), json!(dp));
        }
        if let [single] = targets.as_slice() {
            obj.insert(String::from("sheet_id"), json!(single));
        } else {
            obj.insert(String::from("target_sheet_ids"), json!(targets));
        }
        if !self.prefix.trim().is_empty() {
            obj.insert(String::from("prefix"), json!(self.prefix.trim_start()));
        }
        Some(ToolCommandIntent::new("sheet.applyPipeline", payload))
    }
}
