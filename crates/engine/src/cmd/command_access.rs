use curvebook_doc::{AnalysisKind, ProjectDocument, SheetId};
use serde_json::Value;

use super::{analysis, project, table};
use crate::{EngineError, ExternalPathPolicy};

/// Typed path-confinement hook implemented by command parameter structs.
///
/// File-touching `*Params` structs enforce [`ExternalPathPolicy`] on their typed path fields
/// (and any open parameter maps / nested `link_spec` payloads) so both wire (`Session::execute`)
/// and typed (`Session::execute_typed`) callers share one security check.
pub(crate) trait CommandPathAccess {
    fn enforce_path_policy(&mut self, _policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        Ok(())
    }
}

impl CommandPathAccess for table::PasteLinkParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        policy.enforce_opt_path_string_read("source_path", &mut self.source_path)?;
        policy.enforce_opt_value_paths_read(&mut self.link_spec)
    }
}

impl CommandPathAccess for project::RecalculateParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        if let Some(paths) = self.authorized_external_paths.as_mut() {
            for p in paths.iter_mut() {
                policy.enforce_path_string_read("authorized_external_paths", p)?;
            }
        }
        Ok(())
    }
}

fn kind_is_frequency_distribution(kind: Option<&Value>, spec: Option<&Value>) -> bool {
    let check = |val: &Value| -> bool {
        if let Some(raw) = val.as_str() {
            let norm: String = raw.trim().chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
            return matches!(norm.as_str(), "frequencydistribution" | "frequency" | "histogram" | "freqdist" | "statsfrequencydistribution");
        }
        val.as_object().is_some_and(|obj| obj.contains_key("FrequencyDistribution") || obj.contains_key("frequency_distribution"))
    };
    if let Some(val) = kind.filter(|v| !v.is_null()) {
        return check(val);
    }
    spec.and_then(|s| s.get("kind")).is_some_and(check)
}

fn rename_frequency_output_alias(map: &mut serde_json::Map<String, Value>) {
    if !map.contains_key("output_mode")
        && let Some(val) = map.remove("output")
    {
        map.insert(String::from("output_mode"), val);
    }
}

impl CommandPathAccess for analysis::RunAnalysisParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, doc: &ProjectDocument) -> Result<(), EngineError> {
        let is_freq = kind_is_frequency_distribution(self.kind.as_ref(), self.spec.as_ref())
            || self
                .sheet_id
                .as_deref()
                .and_then(|sid| doc.result_sheet(&SheetId::new(sid)))
                .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::FrequencyDistribution(_)));
        if is_freq {
            rename_frequency_output_alias(&mut self.extra);
        }
        policy.enforce_open_map_paths(&mut self.extra)
    }
}

impl CommandPathAccess for analysis::AnalysisUpdateParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, doc: &ProjectDocument) -> Result<(), EngineError> {
        let is_freq = kind_is_frequency_distribution(self.kind.as_ref(), None)
            || doc.result_sheet(&SheetId::new(&self.sheet_id)).is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::FrequencyDistribution(_)));
        if is_freq {
            rename_frequency_output_alias(&mut self.extra);
            if let Some(Value::Object(nested)) = self.params.as_mut() {
                rename_frequency_output_alias(nested);
            }
        }
        policy.enforce_open_map_paths(&mut self.extra)?;
        policy.enforce_opt_value_paths(&mut self.params)
    }
}
