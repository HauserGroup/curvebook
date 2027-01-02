//! Build provenance recorded on natively computed [`crate::ResultSheet`] objects (`R39.34`).

use serde::{Deserialize, Serialize};

use crate::error::{DocError, validate_title};

/// Build provenance identifying which CurveBook release last successfully computed a [`crate::ResultSheet`].
///
/// Populated **only** on successful native calculation — never filled on open, save, import, or
/// frozen snapshots. Saving a project from a newer binary preserves `None` and older revisions verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProducerRevision {
    /// Semantic version string of the producing CurveBook build (for example `"0.5.0"`).
    pub app_version: String,
    /// Persisted document schema version active when the calculation ran (for example `17`).
    pub schema_version: u32,
    /// Optional build revision identifier (for example a short commit SHA embedded at build time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision_id: Option<String>,
}

impl ProducerRevision {
    /// Construct a validated-shape [`ProducerRevision`] from explicit build metadata.
    #[must_use]
    pub fn new(app_version: impl Into<String>, schema_version: u32, revision_id: Option<String>) -> Self {
        let rev = revision_id.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        Self { app_version: app_version.into(), schema_version, revision_id: rev }
    }

    /// Validate non-empty bounded strings on [`Self`].
    pub fn validate(&self) -> Result<(), DocError> {
        if self.app_version.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        validate_title(&self.app_version)?;
        if let Some(rev) = &self.revision_id {
            if rev.trim().is_empty() {
                return Err(DocError::EmptyIdentifier);
            }
            validate_title(rev)?;
        }
        Ok(())
    }

    /// Human-readable provenance label suitable for inspectors and reports.
    #[must_use]
    pub fn display_label(&self) -> String {
        match self.revision_id.as_deref() {
            Some(rev) => format!("CurveBook {} ({rev}, schema v{})", self.app_version, self.schema_version),
            None => format!("CurveBook {} (schema v{})", self.app_version, self.schema_version),
        }
    }
}

/// Historical-default advisory provenance carried separately from [`ResultSheet::producer_revision`] (`F7`).
///
/// When a legacy result sheet is recalculated by a newer CurveBook build without explicitly confirming
/// or editing its analysis settings, `producer_revision` is stamped with the current build that
/// computed the numbers while `legacy_advisory_origin` retains the historical origin so `AUDIT-16`
/// advisories remain visible until `analysis.updateParams` clears them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LegacyAdvisoryOrigin {
    /// Confirmed historical build whose `schema_version` triggered an active legacy-default advisory.
    Confirmed {
        /// Original historical producing revision before recalculation.
        revision: ProducerRevision,
    },
    /// Original result lacked `producer_revision`, so historical-default provenance remained uncertain.
    UnknownOrigin,
}

impl LegacyAdvisoryOrigin {
    /// Validate any embedded [`ProducerRevision`] metadata on [`Self`].
    pub fn validate(&self) -> Result<(), DocError> {
        match self {
            Self::Confirmed { revision } => revision.validate(),
            Self::UnknownOrigin => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LegacyAdvisoryOrigin, ProducerRevision};

    #[test]
    fn producer_revision_serde_and_validation() {
        let rev = ProducerRevision::new("0.5.0", 17, Some(String::from("8279b9e9f")));
        rev.validate().expect("valid revision");
        let json = serde_json::to_string(&rev).expect("serialize");
        let decoded: ProducerRevision = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, rev);
        assert_eq!(decoded.display_label(), "CurveBook 0.5.0 (8279b9e9f, schema v17)");

        let no_id = ProducerRevision::new("0.4.2", 12, None);
        let json_no_id = serde_json::to_string(&no_id).expect("serialize");
        assert!(!json_no_id.contains("revision_id"));
        assert_eq!(no_id.display_label(), "CurveBook 0.4.2 (schema v12)");

        assert!(ProducerRevision::new("   ", 17, None).validate().is_err());
        let bad_rev = ProducerRevision { app_version: String::from("0.5.0"), schema_version: 17, revision_id: Some(String::from("  ")) };
        assert!(bad_rev.validate().is_err());

        let confirmed = LegacyAdvisoryOrigin::Confirmed { revision: no_id };
        confirmed.validate().expect("valid confirmed origin");
        let confirmed_json = serde_json::to_string(&confirmed).expect("serialize confirmed");
        assert!(confirmed_json.contains(r#""kind":"confirmed""#), "{confirmed_json}");
        assert_eq!(serde_json::from_str::<LegacyAdvisoryOrigin>(&confirmed_json).expect("decode confirmed"), confirmed);

        let unknown = LegacyAdvisoryOrigin::UnknownOrigin;
        unknown.validate().expect("valid unknown origin");
        let unknown_json = serde_json::to_string(&unknown).expect("serialize unknown");
        assert_eq!(unknown_json, r#"{"kind":"unknown_origin"}"#);
        assert_eq!(serde_json::from_str::<LegacyAdvisoryOrigin>(&unknown_json).expect("decode unknown"), unknown);

        assert!(LegacyAdvisoryOrigin::Confirmed { revision: bad_rev }.validate().is_err());
    }
}
