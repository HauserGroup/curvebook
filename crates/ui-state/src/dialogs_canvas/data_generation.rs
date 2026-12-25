//! Data-generation and sampling modal state machines (`RandomizeGroups`, `RandomSampleRows`,
//! `SimulateDistributions`, `R9.14`).

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::dialogs_canvas::data_column_title;

fn insert_optional_title_and_info(payload: &mut serde_json::Map<String, Value>, title: &str, info_sheet_id: Option<&SheetId>) {
    if !title.trim().is_empty() {
        payload.insert(String::from("title"), json!(title.trim()));
    }
    if let Some(iid) = info_sheet_id {
        payload.insert(String::from("info_sheet_id"), json!(iid.as_str()));
    }
}

/// Allocation scheme for [`RandomizeGroupsDialogState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RandomizationSchemeKind {
    #[default]
    CompleteBalanced,
    CompleteBalancedUnbiased,
    PermutedBlock,
}

/// Modal state for `Randomize Subjects to Groups...` (`R9.14`, `table.randomizeGroups`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomizeGroupsDialogState {
    pub groups: Vec<(String, usize)>,
    pub subject_count: usize,
    pub subject_ids: Vec<String>,
    pub scheme: RandomizationSchemeKind,
    pub block_sizes: Vec<usize>,
    pub seed: u64,
    pub title: String,
    pub target_info_sheet_id: Option<SheetId>,
}

impl Default for RandomizeGroupsDialogState {
    fn default() -> Self {
        Self {
            groups: vec![(String::from("Control"), 1), (String::from("Treatment"), 1)],
            subject_count: 12,
            subject_ids: Vec::new(),
            scheme: RandomizationSchemeKind::CompleteBalanced,
            block_sizes: vec![4],
            seed: 1,
            title: String::from("Randomization Schedule"),
            target_info_sheet_id: None,
        }
    }
}

impl RandomizeGroupsDialogState {
    /// Maximum JS-safe seed value (`2^53 - 1`, matching `Number.MAX_SAFE_INTEGER`).
    pub const MAX_SEED: u64 = curvebook_platform::MAX_JS_SAFE_SEED;

    /// Return `true` when `seed` lies in the JS-safe non-zero range `1..=2^53-1`.
    #[must_use]
    pub const fn is_valid_seed(seed: u64) -> bool {
        seed >= 1 && seed <= Self::MAX_SEED
    }

    /// Synchronize default InfoSheet destination from `doc` when opening the dialog.
    pub fn open_for_document(&mut self, doc: &ProjectDocument) {
        self.target_info_sheet_id = doc.info_sheets.first().map(|s| s.id.clone());
    }

    /// Synchronize default InfoSheet destination from `doc` and assign a freshly drawn seed.
    pub fn open_for_document_with_seed(&mut self, doc: &ProjectDocument, seed: u64) {
        self.open_for_document(doc);
        self.seed = seed;
    }

    /// Maximum single group allocation ratio accepted in `set_groups_from_str` (`T2C-1`).
    pub const MAX_GROUP_WEIGHT: usize = 1_000;
    /// Maximum summed group allocation weight accepted across all arms (`T2C-1`).
    pub const MAX_TOTAL_GROUP_WEIGHT: usize = 10_000;

    /// Parse comma/semicolon-separated `"Arm, Arm2:2"` group entries.
    pub fn set_groups_from_str(&mut self, raw: &str) -> Result<(), String> {
        let mut parsed = Vec::new();
        let mut total_weight = 0usize;
        for tok in raw.split([',', ';']).map(str::trim).filter(|t| !t.is_empty()) {
            let (label, weight) = if let Some((name, w_str)) = tok.split_once(':') {
                let label = name.trim();
                let weight = w_str.trim().parse::<usize>().map_err(|_| format!("invalid group weight `{w_str}`"))?;
                if label.is_empty() || weight == 0 {
                    return Err(format!("invalid weighted group specification `{tok}`"));
                }
                if weight > Self::MAX_GROUP_WEIGHT {
                    return Err(format!("group weight `{weight}` exceeds maximum ({})", Self::MAX_GROUP_WEIGHT));
                }
                (label, weight)
            } else {
                (tok, 1)
            };
            total_weight = total_weight
                .checked_add(weight)
                .filter(|&sum| sum <= Self::MAX_TOTAL_GROUP_WEIGHT)
                .ok_or_else(|| format!("total group weights exceed maximum ({})", Self::MAX_TOTAL_GROUP_WEIGHT))?;
            parsed.push((label.to_owned(), weight));
        }
        if parsed.is_empty() {
            return Err(String::from("`groups` must contain at least one treatment arm"));
        }
        self.groups = parsed;
        Ok(())
    }

    /// Emit `table.randomizeGroups` engine command intent.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        if self.groups.is_empty() || (self.subject_ids.is_empty() && self.subject_count == 0) || !Self::is_valid_seed(self.seed) {
            return None;
        }
        let groups_json: Vec<Value> = self.groups.iter().map(|(label, weight)| json!({ "label": label, "weight": weight })).collect();
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("groups"), Value::Array(groups_json));
        if self.subject_ids.is_empty() {
            payload.insert(String::from("subject_count"), json!(self.subject_count));
        } else {
            payload.insert(String::from("subject_ids"), json!(self.subject_ids));
        }
        payload.insert(
            String::from("scheme"),
            json!(match self.scheme {
                RandomizationSchemeKind::CompleteBalanced => "complete_balanced",
                RandomizationSchemeKind::CompleteBalancedUnbiased => "complete_balanced_unbiased",
                RandomizationSchemeKind::PermutedBlock => "permuted_block",
            }),
        );
        if self.scheme == RandomizationSchemeKind::PermutedBlock && !self.block_sizes.is_empty() {
            payload.insert(String::from("block_sizes"), json!(self.block_sizes));
        }
        payload.insert(String::from("seed"), json!(self.seed));
        insert_optional_title_and_info(&mut payload, &self.title, self.target_info_sheet_id.as_ref());
        Some(ToolCommandIntent::new("table.randomizeGroups", Value::Object(payload)))
    }
}

/// Modal state for `Random Sample Rows...` (`R9.14`, `table.randomSampleRows`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomSampleRowsDialogState {
    pub source_sheet_id: Option<SheetId>,
    pub sample_size: usize,
    pub seed: u64,
    pub stratify_column: Option<usize>,
    pub proportional_allocation: bool,
    pub title: String,
    pub target_info_sheet_id: Option<SheetId>,
    pub available_columns: Vec<String>,
}

impl Default for RandomSampleRowsDialogState {
    fn default() -> Self {
        Self {
            source_sheet_id: None,
            sample_size: 10,
            seed: 1,
            stratify_column: None,
            proportional_allocation: true,
            title: String::from("Random Sample"),
            target_info_sheet_id: None,
            available_columns: Vec::new(),
        }
    }
}

impl RandomSampleRowsDialogState {
    /// Load source sheet columns and InfoSheet defaults for `source_sheet_id`.
    pub fn open_for_sheet(&mut self, doc: &ProjectDocument, source_sheet_id: &SheetId) -> bool {
        let Some(ds) = doc.data_sheet(source_sheet_id) else {
            return false;
        };
        let switching_sheet = self.source_sheet_id.as_ref() != Some(&ds.id);
        self.source_sheet_id = Some(ds.id.clone());
        self.target_info_sheet_id = ds.info_sheet_id.clone().or_else(|| doc.info_sheets.first().map(|s| s.id.clone()));
        let col_count = ds.archetype.column_count();
        self.available_columns = (0..col_count)
            .map(|i| data_column_title(ds, i).map_or_else(|| format!("Col {}", curvebook_doc::default_column_label(i)), ToOwned::to_owned))
            .collect();
        if switching_sheet || self.stratify_column.is_some_and(|col| col >= col_count) {
            self.stratify_column = None;
        }
        self.sample_size = self.sample_size.max(1).min(ds.archetype.row_count().max(1));
        true
    }

    /// Load source sheet columns and InfoSheet defaults for `source_sheet_id`, assigning a freshly drawn seed.
    pub fn open_for_sheet_with_seed(&mut self, doc: &ProjectDocument, source_sheet_id: &SheetId, seed: u64) -> bool {
        if !self.open_for_sheet(doc, source_sheet_id) {
            return false;
        }
        self.seed = seed;
        true
    }

    /// Emit `table.randomSampleRows` engine command intent.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let src = self.source_sheet_id.as_ref()?;
        if self.sample_size == 0 || !RandomizeGroupsDialogState::is_valid_seed(self.seed) {
            return None;
        }
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("source_sheet_id"), json!(src.as_str()));
        payload.insert(String::from("sample_size"), json!(self.sample_size));
        payload.insert(String::from("seed"), json!(self.seed));
        if let Some(col) = self.stratify_column {
            payload.insert(String::from("stratify_column"), json!(col));
            payload.insert(String::from("proportional_allocation"), json!(self.proportional_allocation));
        }
        insert_optional_title_and_info(&mut payload, &self.title, self.target_info_sheet_id.as_ref());
        Some(ToolCommandIntent::new("table.randomSampleRows", Value::Object(payload)))
    }
}

/// Parametric distribution family for [`SimulateDistributionsDialogState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SimDistKind {
    Uniform,
    #[default]
    Gaussian,
    LogNormal,
    Binomial,
    Poisson,
    Exponential,
}

impl SimDistKind {
    /// Canonical lowercase name accepted by `table.simulateDistributions`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Uniform => "uniform",
            Self::Gaussian => "gaussian",
            Self::LogNormal => "log_normal",
            Self::Binomial => "binomial",
            Self::Poisson => "poisson",
            Self::Exponential => "exponential",
        }
    }
}

/// One column specification in [`SimulateDistributionsDialogState`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulatedDistColumnDraft {
    pub name: String,
    pub distribution: SimDistKind,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub sd: f64,
    pub mean_log: f64,
    pub sd_log: f64,
    pub trials: u64,
    pub p: f64,
    pub lambda: f64,
    pub rate: f64,
}

impl Default for SimulatedDistColumnDraft {
    fn default() -> Self {
        Self {
            name: String::from("Simulated 1"),
            distribution: SimDistKind::Gaussian,
            min: 0.0,
            max: 1.0,
            mean: 0.0,
            sd: 1.0,
            mean_log: 0.0,
            sd_log: 0.5,
            trials: 10,
            p: 0.5,
            lambda: 3.0,
            rate: 1.0,
        }
    }
}

impl SimulatedDistColumnDraft {
    /// Validate that the active distribution's parameters are finite and within domain bounds.
    #[must_use]
    pub fn has_valid_params(&self) -> bool {
        match self.distribution {
            SimDistKind::Uniform => self.min.is_finite() && self.max.is_finite() && self.min < self.max,
            SimDistKind::Gaussian => self.mean.is_finite() && self.sd.is_finite() && self.sd >= 0.0,
            SimDistKind::LogNormal => self.mean_log.is_finite() && self.sd_log.is_finite() && self.sd_log >= 0.0,
            SimDistKind::Binomial => self.p.is_finite() && (0.0..=1.0).contains(&self.p),
            SimDistKind::Poisson => self.lambda.is_finite() && self.lambda >= 0.0,
            SimDistKind::Exponential => self.rate.is_finite() && self.rate > 0.0,
        }
    }

    /// Convert draft column into `table.simulateDistributions` column JSON object.
    #[must_use]
    pub fn to_engine_json(&self) -> Value {
        match self.distribution {
            SimDistKind::Uniform => json!({ "name": self.name, "distribution": "uniform", "min": self.min, "max": self.max }),
            SimDistKind::Gaussian => json!({ "name": self.name, "distribution": "gaussian", "mean": self.mean, "sd": self.sd }),
            SimDistKind::LogNormal => json!({ "name": self.name, "distribution": "log_normal", "mean_log": self.mean_log, "sd_log": self.sd_log }),
            SimDistKind::Binomial => json!({ "name": self.name, "distribution": "binomial", "trials": self.trials, "p": self.p }),
            SimDistKind::Poisson => json!({ "name": self.name, "distribution": "poisson", "lambda": self.lambda }),
            SimDistKind::Exponential => json!({ "name": self.name, "distribution": "exponential", "rate": self.rate }),
        }
    }
}

/// Modal state for `Simulate Distributions...` (`R9.14`, `table.simulateDistributions`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulateDistributionsDialogState {
    pub n_rows: usize,
    pub seed: u64,
    pub use_multiple_variables: bool,
    pub title: String,
    pub columns: Vec<SimulatedDistColumnDraft>,
    #[serde(default)]
    pub selected_col_idx: usize,
}

impl Default for SimulateDistributionsDialogState {
    fn default() -> Self {
        Self {
            n_rows: 30,
            seed: 42,
            use_multiple_variables: false,
            title: String::from("Simulated Distributions"),
            columns: vec![SimulatedDistColumnDraft::default()],
            selected_col_idx: 0,
        }
    }
}

impl SimulateDistributionsDialogState {
    /// Emit `table.simulateDistributions` engine command intent.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        if self.columns.is_empty() || self.n_rows == 0 || !self.columns.iter().all(SimulatedDistColumnDraft::has_valid_params) {
            return None;
        }
        let cols: Vec<Value> = self.columns.iter().map(SimulatedDistColumnDraft::to_engine_json).collect();
        Some(ToolCommandIntent::new(
            "table.simulateDistributions",
            json!({
                "columns": cols,
                "n_rows": self.n_rows,
                "seed": self.seed,
                "use_multiple_variables": self.use_multiple_variables,
                "title": self.title.trim(),
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ColumnTable, DataSheet, ProjectDocument, TableArchetype};
    use serde_json::json;

    #[test]
    fn r9_14_dialogs_validate_and_emit_expected_intents() {
        let mut rand_dlg = RandomizeGroupsDialogState::default();
        rand_dlg.set_groups_from_str("Vehicle:1, DrugA:2").unwrap();
        rand_dlg.subject_count = 9;
        rand_dlg.scheme = RandomizationSchemeKind::PermutedBlock;
        rand_dlg.block_sizes = vec![3, 6];
        rand_dlg.seed = 77;
        rand_dlg.title = String::from("Preclinical Arms");
        let intent = rand_dlg.commit_intent().expect("randomize intent");
        assert_eq!(intent.command_id, "table.randomizeGroups");
        assert_eq!(intent.params["scheme"], "permuted_block");
        assert_eq!(intent.params["block_sizes"], json!([3, 6]));
        assert_eq!(intent.params["subject_count"], 9);

        let mut sample_dlg = RandomSampleRowsDialogState::default();
        let mut col = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 12).unwrap();
        col.data_sets[0].title = String::from("Weight");
        col.data_sets[1].title = String::from("Group");
        let ds = DataSheet::new("data-src", "Cohort", TableArchetype::Column(col)).unwrap();
        let mut doc = ProjectDocument::new("Sample Test").unwrap();
        doc.add_data_sheet(ds).unwrap();
        assert!(sample_dlg.open_for_sheet(&doc, &SheetId::new("data-src")));
        sample_dlg.sample_size = 6;
        sample_dlg.seed = 19;
        sample_dlg.stratify_column = Some(1);
        sample_dlg.proportional_allocation = false;
        let s_intent = sample_dlg.commit_intent().expect("sample intent");
        assert_eq!(s_intent.command_id, "table.randomSampleRows");
        assert_eq!(s_intent.params["stratify_column"], 1);
        assert_eq!(s_intent.params["proportional_allocation"], false);

        let mut sim_dlg = SimulateDistributionsDialogState {
            n_rows: 24,
            seed: 11,
            use_multiple_variables: true,
            columns: vec![
                SimulatedDistColumnDraft {
                    name: String::from("Control"),
                    distribution: SimDistKind::Gaussian,
                    mean: 10.0,
                    sd: 2.0,
                    ..Default::default()
                },
                SimulatedDistColumnDraft { name: String::from("Counts"), distribution: SimDistKind::Poisson, lambda: 4.5, ..Default::default() },
                SimulatedDistColumnDraft { name: String::from("Latency"), distribution: SimDistKind::Exponential, rate: 0.25, ..Default::default() },
            ],
            ..Default::default()
        };
        sim_dlg.title = String::from("Simulated");
        let sim_intent = sim_dlg.commit_intent().expect("sim intent");
        assert_eq!(sim_intent.command_id, "table.simulateDistributions");
        assert_eq!(sim_intent.params["n_rows"], 24);
        assert_eq!(sim_intent.params["use_multiple_variables"], true);
        assert_eq!(sim_intent.params["columns"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn weighted_groups_accept_large_valid_ratios_and_reject_overflow() {
        let mut rg = RandomizeGroupsDialogState::default();
        rg.set_groups_from_str("Control:50, Treatment:50").expect("50:50 ratio is valid");
        assert_eq!(rg.groups, vec![(String::from("Control"), 50), (String::from("Treatment"), 50)]);

        assert!(rg.set_groups_from_str("Control:1001, Treatment:1").is_err(), "single weight above cap must fail cleanly");
        let many_arms = (0..12).map(|i| format!("Arm{i}:900")).collect::<Vec<_>>().join(", ");
        assert!(rg.set_groups_from_str(&many_arms).is_err(), "sum exceeding cap must fail cleanly without overflow");
        assert!(rg.set_groups_from_str(&format!("Control:{}, Treatment:1", usize::MAX / 2)).is_err());
    }

    #[test]
    fn simulate_distributions_rejects_invalid_and_non_finite_parameters() {
        let mut sim = SimulateDistributionsDialogState::default();
        sim.columns[0].sd = -1.0; // Negative Gaussian SD
        assert!(sim.commit_intent().is_none(), "negative Gaussian SD must be rejected");
        sim.columns[0].sd = f64::NAN;
        assert!(sim.commit_intent().is_none(), "NaN SD must be rejected");
        sim.columns[0].sd = 1.5;
        assert!(sim.commit_intent().is_some(), "valid finite Gaussian params must succeed");
    }
}
