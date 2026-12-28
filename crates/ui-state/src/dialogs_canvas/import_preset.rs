//! Serializable user-saved default preset and separator/reshape enums for the five-stage
//! `Import & Paste Special` wizard (`R34.8`).
//!
//! Stores strictly format, filter, and reshape preferences — never file paths or dataset contents.

use curvebook_doc::PlacementMode;
use serde::{Deserialize, Serialize};

/// User-selectable thousands grouping separator override in the Import Wizard (`R34.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportThousandsSeparator {
    /// Automatically infer thousands grouping from the numeric tokens and delimiter.
    #[default]
    Auto,
    /// Disable thousands grouping so only the selected decimal separator is parsed.
    None,
    /// Comma `,` thousands grouping (forbidden when `decimal_separator == ','`).
    Comma,
    /// Period `.` thousands grouping (forbidden when `decimal_separator == '.'`).
    Period,
    /// ASCII space ` ` thousands grouping (e.g. `1 234,5` or `1 234.5`).
    Space,
}

impl ImportThousandsSeparator {
    /// Ordered selector options shown in the Import Wizard UI.
    pub const ALL: [Self; 5] = [Self::Auto, Self::None, Self::Comma, Self::Period, Self::Space];

    /// Explicit grouping character, or `None` for [`Self::Auto`] and [`Self::None`].
    #[must_use]
    pub const fn as_char(self) -> Option<char> {
        match self {
            Self::Auto | Self::None => None,
            Self::Comma => Some(','),
            Self::Period => Some('.'),
            Self::Space => Some(' '),
        }
    }

    /// Stable widget-ID slug for dropdown menu items.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::None => "none",
            Self::Comma => "comma",
            Self::Period => "period",
            Self::Space => "space",
        }
    }

    /// Localization catalog key for this option label.
    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Auto => "import.wizard.thousands.auto",
            Self::None => "import.wizard.thousands.none",
            Self::Comma => "import.wizard.thousands.comma",
            Self::Period => "import.wizard.thousands.period",
            Self::Space => "import.wizard.thousands.space",
        }
    }

    /// Wire parameter string passed to `table.importCsv` / `table.paste` (`None` when `Auto`).
    #[must_use]
    pub const fn wire_param(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::None => Some("none"),
            Self::Comma => Some(","),
            Self::Period => Some("."),
            Self::Space => Some(" "),
        }
    }

    /// Returns `true` when this explicit thousands separator matches `decimal_separator`.
    #[must_use]
    pub const fn conflicts_with_decimal(self, decimal_separator: char) -> bool {
        matches!(self.as_char(), Some(ch) if ch == decimal_separator)
    }
}

/// Plate or block reshape mode offered in Stage 4 (`Placement & Plate/Block Reshape`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WizardBlockReshape {
    #[default]
    None,
    RowWrapBlock,
    Plate96,
    Plate384,
}

/// Column split / row-match mode in Stage 3 of `ImportWizard` (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WizardColumnSplitMode {
    #[default]
    None,
    SplitByColumn,
    MatchColumnValue,
}

const fn default_delimiter() -> char {
    '\t'
}

const fn default_decimal_separator() -> char {
    '.'
}

const fn default_true() -> bool {
    true
}

fn default_encoding_name() -> String {
    String::from("UTF-8")
}

fn default_missing_tokens_draft() -> String {
    String::from("NA, NaN, .")
}

fn default_plate_values_per_row_draft() -> String {
    String::from("12")
}

fn default_plate_rows_per_dataset_draft() -> String {
    String::from("8")
}

fn default_split_filter_col_draft() -> String {
    String::from("0")
}

/// User-saved default preset for the 5-stage `Import & Paste Special` wizard.
///
/// Persisted optionally under `preferences.json` (`extra["import_wizard_preset"]`). Contains only
/// pure format, filter, and reshape preferences — never file paths or dataset contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportWizardSavedPreset {
    #[serde(default = "default_delimiter")]
    pub delimiter: char,
    #[serde(default = "default_decimal_separator")]
    pub decimal_separator: char,
    #[serde(default)]
    pub thousands_separator: ImportThousandsSeparator,
    #[serde(default = "default_true")]
    pub propagate_title_header: bool,
    #[serde(default = "default_true")]
    pub parse_asterisk_exclusions: bool,
    #[serde(default = "default_encoding_name")]
    pub encoding_name: String,
    #[serde(default = "default_missing_tokens_draft")]
    pub missing_tokens_draft: String,
    #[serde(default)]
    pub filter_predicate_draft: String,
    #[serde(default)]
    pub placement_mode: PlacementMode,
    #[serde(default)]
    pub transpose: bool,
    #[serde(default)]
    pub skip_contiguous_blanks: bool,
    #[serde(default)]
    pub block_reshape: WizardBlockReshape,
    #[serde(default = "default_plate_values_per_row_draft")]
    pub plate_values_per_row_draft: String,
    #[serde(default = "default_plate_rows_per_dataset_draft")]
    pub plate_rows_per_dataset_draft: String,
    #[serde(default = "default_true")]
    pub record_in_info_sheet: bool,
    #[serde(default)]
    pub extract_info_metadata: bool,
    #[serde(default)]
    pub add_floating_note: bool,
    #[serde(default)]
    pub xlsx_skip_rows_draft: String,
    #[serde(default)]
    pub xlsx_fill_merged_cells: bool,
    #[serde(default)]
    pub split_filter_mode: WizardColumnSplitMode,
    #[serde(default = "default_split_filter_col_draft")]
    pub split_filter_col_draft: String,
    #[serde(default)]
    pub row_match_equals_draft: String,
    #[serde(default = "default_true")]
    pub row_match_drop_column: bool,
}

impl Default for ImportWizardSavedPreset {
    fn default() -> Self {
        Self {
            delimiter: default_delimiter(),
            decimal_separator: default_decimal_separator(),
            thousands_separator: ImportThousandsSeparator::Auto,
            propagate_title_header: true,
            parse_asterisk_exclusions: true,
            encoding_name: default_encoding_name(),
            missing_tokens_draft: default_missing_tokens_draft(),
            filter_predicate_draft: String::new(),
            placement_mode: PlacementMode::Overwrite,
            transpose: false,
            skip_contiguous_blanks: false,
            block_reshape: WizardBlockReshape::None,
            plate_values_per_row_draft: default_plate_values_per_row_draft(),
            plate_rows_per_dataset_draft: default_plate_rows_per_dataset_draft(),
            record_in_info_sheet: true,
            extract_info_metadata: false,
            add_floating_note: false,
            xlsx_skip_rows_draft: String::new(),
            xlsx_fill_merged_cells: false,
            split_filter_mode: WizardColumnSplitMode::None,
            split_filter_col_draft: default_split_filter_col_draft(),
            row_match_equals_draft: String::new(),
            row_match_drop_column: true,
        }
    }
}
