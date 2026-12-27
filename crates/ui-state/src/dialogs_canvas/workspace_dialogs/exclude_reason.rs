//! Auditable exclusion-with-reason (`Cmd+Shift+E`) modal dialog state.

use curvebook_doc::SheetId;
use curvebook_tools::{GridCellCoord, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Modal dialog state for auditable exclusion-with-reason (`QOL-3`, `Cmd+Shift+E`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExcludeWithReasonDialogState {
    pub sheet_id: Option<SheetId>,
    pub coords: Vec<GridCellCoord>,
    pub reason_tag: String,
    pub note: String,
    pub timestamp_utc: Option<String>,
}

impl Default for ExcludeWithReasonDialogState {
    fn default() -> Self {
        Self { sheet_id: None, coords: Vec::new(), reason_tag: String::from("Outlier"), note: String::new(), timestamp_utc: None }
    }
}

impl ExcludeWithReasonDialogState {
    /// Preset reason tags offered in the exclusion audit dialog.
    #[must_use]
    pub const fn preset_reason_tags() -> &'static [&'static str] {
        &["Outlier", "Contamination", "Instrument Fault", "Bubble", "Missing Replicate"]
    }

    /// Initialize dialog state targeting `coords` on `sheet_id`.
    pub fn open_for_coords(&mut self, sheet_id: SheetId, coords: Vec<GridCellCoord>) {
        *self = Self::default();
        self.sheet_id = Some(sheet_id);
        self.coords = coords;
    }

    /// Build the `table.excludeCellsWithReason` command intent.
    ///
    /// # Errors
    /// Returns an error if no cells are selected or `reason_tag` is empty.
    pub fn commit_intent(&self) -> Result<ToolCommandIntent, String> {
        let sheet_id = self.sheet_id.as_ref().ok_or_else(|| String::from("no data sheet selected for exclusion"))?;
        if self.coords.is_empty() {
            return Err(String::from("at least one grid cell must be selected before excluding with reason"));
        }
        let tag = self.reason_tag.trim();
        if tag.is_empty() {
            return Err(String::from("exclusion reason_tag cannot be empty"));
        }
        let coords_json: Vec<Value> = self.coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
        let mut params = json!({
            "sheet_id": sheet_id.as_str(),
            "coords": coords_json,
            "reason_tag": tag,
            "note": self.note,
        });
        if let Some(ts) = &self.timestamp_utc
            && !ts.trim().is_empty()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert(String::from("timestamp_utc"), Value::String(ts.trim().to_owned()));
        }
        Ok(ToolCommandIntent::new("table.excludeCellsWithReason", params))
    }
}
