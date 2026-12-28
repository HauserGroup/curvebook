//! Manifest and parity report schemas plus Markdown summary formatting.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningRecord {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub fixture: String,
    pub mode: String,
    pub relative_path: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub page_count: usize,
    pub warnings: Vec<WarningRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub os: String,
    pub arch: String,
    pub has_bundled_fonts: bool,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ComparisonMetrics {
    pub max_coord_delta: Option<f64>,
    pub max_pixel_delta: Option<u8>,
    pub notes: Vec<String>,
}

impl ComparisonMetrics {
    pub fn record_coord_delta(&mut self, delta: f64) {
        let next = match self.max_coord_delta {
            Some(prev) => prev.max(delta),
            None => delta,
        };
        self.max_coord_delta = Some(next);
    }

    pub fn record_pixel_delta(&mut self, delta: u8) {
        let next = match self.max_pixel_delta {
            Some(prev) => prev.max(delta),
            None => delta,
        };
        self.max_pixel_delta = Some(next);
    }

    pub fn merge_from(&mut self, other: &Self) {
        if let Some(c) = other.max_coord_delta {
            self.record_coord_delta(c);
        }
        if let Some(p) = other.max_pixel_delta {
            self.record_pixel_delta(p);
        }
        self.notes.extend(other.notes.iter().cloned());
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryComparisonReport {
    pub fixture: String,
    pub mode: String,
    pub relative_path: String,
    pub os_label: String,
    pub passed: bool,
    pub byte_match: bool,
    pub baseline_sha256: String,
    pub candidate_sha256: String,
    pub max_coord_delta: Option<f64>,
    pub max_pixel_delta: Option<u8>,
    pub first_diff: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParityReport {
    pub os_label: String,
    pub baseline_os: String,
    pub baseline_arch: String,
    pub candidate_os: String,
    pub candidate_arch: String,
    pub passed: bool,
    pub total_entries: usize,
    pub passed_entries: usize,
    pub byte_exact_entries: usize,
    pub entries: Vec<EntryComparisonReport>,
}

impl ParityReport {
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "### Export Parity Report: `{}` ({}/{} vs {}/{})\n\n",
            self.os_label, self.baseline_os, self.baseline_arch, self.candidate_os, self.candidate_arch
        ));
        out.push_str(&format!(
            "- Status: **{}** ({}/{} passed, {}/{} byte-identical)\n\n",
            if self.passed { "PASS" } else { "FAIL" },
            self.passed_entries,
            self.total_entries,
            self.byte_exact_entries,
            self.total_entries
        ));
        out.push_str("| Fixture | Mode | Status | Byte Match | Max Coord Δ | Max Pixel Δ | First Difference |\n");
        out.push_str("|---|---|---|---|---|---|---|\n");
        for e in &self.entries {
            let status = if e.passed { "PASS" } else { "FAIL" };
            let byte_match = if e.byte_match { "exact" } else { "diff" };
            let coord = e.max_coord_delta.map_or_else(|| String::from("-"), |v| format!("{v:.6}"));
            let pixel = e.max_pixel_delta.map_or_else(|| String::from("-"), |v| format!("{v}"));
            let diff = e.first_diff.as_deref().unwrap_or("-").replace('|', "\\|").replace('\n', " ");
            out.push_str(&format!("| `{}` | `{}` | {} | {} | {} | {} | {} |\n", e.fixture, e.mode, status, byte_match, coord, pixel, diff));
        }
        out
    }
}
