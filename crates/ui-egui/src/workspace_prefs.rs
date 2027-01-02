//! Workspace layout preferences, named workspace presets, UI scale migration, and recent items
//! persistence helpers (`preferences.json`).

use curvebook_math::SafeClamp;

use crate::{dialogs_canvas, egui_shell};

/// Default interface zoom scale factor (`1.0x`).
pub const DEFAULT_UI_SCALE: f32 = 1.0;

/// Minimum allowed interface zoom scale factor (`75%`).
pub const MIN_UI_SCALE: f32 = 0.75;

/// Maximum allowed interface zoom scale factor (`300%`).
pub const MAX_UI_SCALE: f32 = 3.0;

/// Discrete step applied by `Cmd/Ctrl +` and `Cmd/Ctrl -` (`10%`).
pub const UI_SCALE_STEP: f32 = 0.1;

/// Current persisted `preferences.json` schema version supported for `ui_scale` migration.
pub const CURRENT_UI_PREFERENCES_VERSION: u32 = 1;

/// Clamp and quantize a requested `ui_scale` into `[MIN_UI_SCALE, MAX_UI_SCALE]` (2 decimal places).
#[must_use]
pub fn clamp_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() || scale <= 0.0 {
        return DEFAULT_UI_SCALE;
    }
    let clamped = scale.clamp_or_lo(MIN_UI_SCALE, MAX_UI_SCALE);
    (clamped * 100.0).round() / 100.0
}

/// Extract and migrate `ui_scale` (`"ui_scale"` or legacy v0 `"scale"`/`"uiScale"`) from a
/// `PreferencesFile.extra` map.
///
/// # Errors
/// Returns an error if a present `ui_scale` entry is not a finite positive JSON number.
pub fn extract_ui_scale_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>) -> Result<Option<f32>, String> {
    let raw_val = extra.get("ui_scale").or_else(|| extra.get("scale")).or_else(|| extra.get("uiScale"));
    let Some(val) = raw_val else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(num) = val.as_f64() else {
        return Err(String::from("`ui_scale` preference must be a finite positive number"));
    };
    if !num.is_finite() || num <= 0.0 {
        return Err(format!("`ui_scale` preference `{num}` must be finite and positive"));
    }
    #[allow(clippy::cast_possible_truncation)]
    let scale_f32 = num as f32;
    Ok(Some(clamp_ui_scale(scale_f32)))
}

/// Store migrated `ui_scale` cleanly inside a `PreferencesFile.extra` map, clearing legacy v0 keys.
pub fn write_ui_scale_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, scale: f32) {
    extra.remove("scale");
    extra.remove("uiScale");
    let clamped = clamp_ui_scale(scale);
    if (clamped - DEFAULT_UI_SCALE).abs() > 0.001 {
        let rounded_f64 = (f64::from(clamped) * 100.0).round() / 100.0;
        extra.insert(String::from("ui_scale"), serde_json::json!(rounded_f64));
    } else {
        extra.remove("ui_scale");
    }
}

/// Minimum allowed manual display PPI calibration override (`48.0` PPI).
pub const MIN_DISPLAY_PPI_OVERRIDE: f64 = 48.0;
/// Maximum allowed manual display PPI calibration override (`600.0` PPI).
pub const MAX_DISPLAY_PPI_OVERRIDE: f64 = 600.0;

/// Validate and normalize an optional `display_ppi_override` calibration preference.
#[must_use]
pub fn sanitize_display_ppi_override(ppi: Option<f64>) -> Option<f64> {
    let val = ppi?;
    if !val.is_finite() || !(MIN_DISPLAY_PPI_OVERRIDE..=MAX_DISPLAY_PPI_OVERRIDE).contains(&val) {
        return None;
    }
    Some((val * 10.0).round() / 10.0)
}

/// Extract an optional `display_ppi_override` calibration value from `PreferencesFile.extra`.
///
/// # Errors
/// Returns an error if a present `"display_ppi_override"` entry is not a finite number within
/// `[MIN_DISPLAY_PPI_OVERRIDE, MAX_DISPLAY_PPI_OVERRIDE]`.
pub fn extract_display_ppi_override_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>) -> Result<Option<f64>, String> {
    let Some(val) = extra.get("display_ppi_override") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(num) = val.as_f64() else {
        return Err(String::from("`display_ppi_override` preference must be a finite positive number"));
    };
    if !num.is_finite() || !(MIN_DISPLAY_PPI_OVERRIDE..=MAX_DISPLAY_PPI_OVERRIDE).contains(&num) {
        return Err(format!("`display_ppi_override` preference `{num}` must lie in [{MIN_DISPLAY_PPI_OVERRIDE}, {MAX_DISPLAY_PPI_OVERRIDE}]"));
    }
    Ok(sanitize_display_ppi_override(Some(num)))
}

/// User-selectable number and CSV decimal formatting preference decoupled from the UI display language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NumberFormatPreference {
    /// Follow the regional convention of the active UI language (`LocalePreset::for_locale`).
    #[default]
    FollowUiLanguage,
    /// Always use period decimals (`.`) and comma CSV delimiters (`,`).
    DotDecimal,
    /// Always use comma decimals (`,`) and semicolon CSV delimiters (`;`).
    CommaDecimal,
}

impl NumberFormatPreference {
    /// All selectable number format preference variants in UI display order.
    pub const ALL: [Self; 3] = [Self::FollowUiLanguage, Self::DotDecimal, Self::CommaDecimal];

    /// Stable serialized preference string for `preferences.json`.
    #[must_use]
    pub const fn as_pref_str(self) -> &'static str {
        match self {
            Self::FollowUiLanguage => "follow_ui_language",
            Self::DotDecimal => "dot_decimal",
            Self::CommaDecimal => "comma_decimal",
        }
    }

    /// Parse a persisted preference string (case-insensitive, `-` or `_` separated).
    #[must_use]
    pub fn parse_pref_str(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase().replace('-', "_");
        match normalized.as_str() {
            "follow_ui_language" => Some(Self::FollowUiLanguage),
            "dot_decimal" => Some(Self::DotDecimal),
            "comma_decimal" => Some(Self::CommaDecimal),
            _ => None,
        }
    }

    /// Return the explicit decimal separator override (`None` when following UI language).
    #[must_use]
    pub const fn decimal_separator_override(self) -> Option<char> {
        match self {
            Self::FollowUiLanguage => None,
            Self::DotDecimal => Some('.'),
            Self::CommaDecimal => Some(','),
        }
    }

    /// Resolve the effective [`crate::i18n::LocalePreset`] for `locale` under this preference.
    #[must_use]
    pub fn resolve_preset(self, locale: &str) -> crate::i18n::LocalePreset {
        match self {
            Self::FollowUiLanguage => crate::i18n::LocalePreset::for_locale(locale),
            Self::DotDecimal => crate::i18n::LocalePreset::period_comma(locale),
            Self::CommaDecimal => crate::i18n::LocalePreset::comma_semicolon(locale),
        }
    }
}

/// Extract a persisted `number_format` preference from `PreferencesFile.extra`.
///
/// # Errors
/// Returns an error if a present `"number_format"` entry is not a valid preference string.
pub fn extract_number_format_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<NumberFormatPreference>, String> {
    let Some(val) = extra.get("number_format") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(raw) = val.as_str() else {
        return Err(String::from("`number_format` preference must be a string"));
    };
    NumberFormatPreference::parse_pref_str(raw)
        .map(Some)
        .ok_or_else(|| format!("`number_format` preference `{raw}` is invalid; expected `follow_ui_language`, `dot_decimal`, or `comma_decimal`"))
}

/// Store `number_format` inside `PreferencesFile.extra`.
pub fn write_number_format_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, pref: NumberFormatPreference) {
    extra.insert(String::from("number_format"), serde_json::Value::String(pref.as_pref_str().to_owned()));
}

/// Store or clear `display_ppi_override` inside `PreferencesFile.extra`.
pub fn write_display_ppi_override_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, ppi: Option<f64>) {
    if let Some(clean) = sanitize_display_ppi_override(ppi) {
        extra.insert(String::from("display_ppi_override"), serde_json::json!(clean));
    } else {
        extra.remove("display_ppi_override");
    }
}

/// Extract a persisted Descriptive Statistics default [`curvebook_doc::DescriptiveSpec`] from a
/// `PreferencesFile.extra` map.
///
/// # Errors
/// Returns an error if a present `"descriptive_stats_default"` entry is malformed or carries
/// invalid numeric bounds (`custom_upper_percentile`, `hypothetical_value`, or `significant_digits`).
pub fn extract_descriptive_default_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<curvebook_doc::DescriptiveSpec>, String> {
    let Some(val) = extra.get("descriptive_stats_default") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let mut spec: curvebook_doc::DescriptiveSpec =
        serde_json::from_value(val.clone()).map_err(|err| format!("`descriptive_stats_default` preference is invalid: {err}"))?;
    if let Some(p) = spec.custom_upper_percentile
        && (!p.is_finite() || !(50.0..100.0).contains(&p))
    {
        return Err(format!("`descriptive_stats_default.custom_upper_percentile` ({p}) must lie in [50, 100)"));
    }
    if let Some(mu) = spec.hypothetical_value
        && !mu.is_finite()
    {
        return Err(String::from("`descriptive_stats_default.hypothetical_value` must be finite"));
    }
    if let Some(d) = spec.significant_digits
        && !(1..=15).contains(&d)
    {
        return Err(format!("`descriptive_stats_default.significant_digits` ({d}) must lie in 1..=15"));
    }
    spec.save_as_default = false;
    Ok(Some(spec))
}

/// Default left Project Navigator dock width in logical points (`1.0x`).
pub const DEFAULT_NAVIGATOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator).default_w_pt;

/// Minimum left Project Navigator dock width in logical points (`1.0x`).
pub const MIN_NAVIGATOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator).min_w_pt;

/// Maximum left Project Navigator dock width in logical points (`1.0x`).
pub const MAX_NAVIGATOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator).max_w_pt;

/// Default right Format Inspector dock width in logical points (`1.0x`).
pub const DEFAULT_INSPECTOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector).default_w_pt;

/// Minimum right Format Inspector dock width in logical points (`1.0x`).
pub const MIN_INSPECTOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector).min_w_pt;

/// Maximum right Format Inspector dock width in logical points (`1.0x`).
pub const MAX_INSPECTOR_WIDTH_PT: f32 = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector).max_w_pt;

/// Default Navigator / Linked sheets vertical split fraction (`68%` of dock height for Navigator).
pub const DEFAULT_NAV_SPLIT_FRACTION: f32 = 0.68;

/// Minimum Navigator / Linked sheets vertical split fraction (`30%`).
pub const MIN_NAV_SPLIT_FRACTION: f32 = 0.30;

/// Maximum Navigator / Linked sheets vertical split fraction (`85%`).
pub const MAX_NAV_SPLIT_FRACTION: f32 = 0.85;

/// Clamp a Navigator / Linked sheets vertical split fraction into
/// `[MIN_NAV_SPLIT_FRACTION, MAX_NAV_SPLIT_FRACTION]`, falling back to
/// [`DEFAULT_NAV_SPLIT_FRACTION`] for non-finite inputs.
#[must_use]
pub fn clamp_nav_split_fraction(fraction: f32) -> f32 {
    if !fraction.is_finite() {
        return DEFAULT_NAV_SPLIT_FRACTION;
    }
    fraction.clamp_or_lo(MIN_NAV_SPLIT_FRACTION, MAX_NAV_SPLIT_FRACTION)
}

/// Clamp an optional persisted split fraction to canonical bounds, quantize to `0.001`,
/// and omit values matching [`DEFAULT_NAV_SPLIT_FRACTION`].
#[must_use]
pub fn normalize_nav_split_fraction_opt(fraction_opt: Option<f32>) -> Option<f32> {
    let raw = fraction_opt?;
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let clamped = (clamp_nav_split_fraction(raw) * 1000.0).round() / 1000.0;
    if (clamped - DEFAULT_NAV_SPLIT_FRACTION).abs() < 0.0005 { None } else { Some(clamped) }
}

const fn default_true() -> bool {
    true
}

/// Persisted desktop workspace pane visibility, width, and split settings (`preferences.json`, `R10.41`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceLayoutPreferences {
    #[serde(default = "default_true")]
    pub navigator_open: bool,
    #[serde(default = "default_true")]
    pub family_open: bool,
    #[serde(default = "default_true")]
    pub inspector_open: bool,
    #[serde(default)]
    pub leading_collapsed_rail: bool,
    #[serde(default = "default_true")]
    pub trailing_collapsed_rail: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading_width_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing_width_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_split_fraction: Option<f32>,
}

impl Default for WorkspaceLayoutPreferences {
    fn default() -> Self {
        let nav = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator);
        let family = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Family);
        let insp = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector);
        Self {
            navigator_open: nav.default_open,
            family_open: family.default_open,
            inspector_open: insp.default_open,
            leading_collapsed_rail: nav.default_collapsed_rail,
            trailing_collapsed_rail: insp.default_collapsed_rail,
            leading_width_pt: None,
            trailing_width_pt: None,
            nav_split_fraction: None,
        }
    }
}

/// Bit-exact `Eq` snapshot of [`WorkspaceLayoutPreferences`] for host preference change detection
/// and dirty-save tracking (includes `nav_split_bits` so dragging the divider persists to disk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceLayoutFingerprint {
    pub navigator_open: bool,
    pub family_open: bool,
    pub inspector_open: bool,
    pub leading_collapsed_rail: bool,
    pub trailing_collapsed_rail: bool,
    pub leading_width_bits: Option<u32>,
    pub trailing_width_bits: Option<u32>,
    pub nav_split_bits: Option<u32>,
}

/// Bit-exact `Eq` snapshot for matching an active [`WorkspacePreset`] (excludes
/// `nav_split_fraction` so dragging the Navigator / Linked sheets divider does not clear
/// the active preset checkmark).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspacePresetFingerprint {
    pub navigator_open: bool,
    pub family_open: bool,
    pub inspector_open: bool,
    pub leading_collapsed_rail: bool,
    pub trailing_collapsed_rail: bool,
    pub leading_width_bits: Option<u32>,
    pub trailing_width_bits: Option<u32>,
}

impl WorkspaceLayoutPreferences {
    /// Clamp finite widths and split fraction to canonical bounds and clear near-default values.
    #[must_use]
    pub fn normalized(self) -> Self {
        let nav = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Navigator);
        let insp = egui_shell::layout::pane_spec(egui_shell::layout::SidePaneId::Inspector);
        Self {
            navigator_open: self.navigator_open,
            family_open: self.family_open,
            inspector_open: self.inspector_open,
            leading_collapsed_rail: self.leading_collapsed_rail,
            trailing_collapsed_rail: self.trailing_collapsed_rail,
            leading_width_pt: nav.normalize_width_opt(self.leading_width_pt),
            trailing_width_pt: insp.normalize_width_opt(self.trailing_width_pt),
            nav_split_fraction: normalize_nav_split_fraction_opt(self.nav_split_fraction),
        }
    }

    /// Return the effective Navigator / Linked sheets split fraction (`0.68` when unset).
    #[must_use]
    pub fn effective_nav_split_fraction(self) -> f32 {
        normalize_nav_split_fraction_opt(self.nav_split_fraction).unwrap_or(DEFAULT_NAV_SPLIT_FRACTION)
    }

    /// Return a bit-exact `Eq` fingerprint for dirty-save detection after canonical normalization.
    #[must_use]
    pub fn fingerprint(self) -> WorkspaceLayoutFingerprint {
        let norm = self.normalized();
        WorkspaceLayoutFingerprint {
            navigator_open: norm.navigator_open,
            family_open: norm.family_open,
            inspector_open: norm.inspector_open,
            leading_collapsed_rail: norm.leading_collapsed_rail,
            trailing_collapsed_rail: norm.trailing_collapsed_rail,
            leading_width_bits: norm.leading_width_pt.map(f32::to_bits),
            trailing_width_bits: norm.trailing_width_pt.map(f32::to_bits),
            nav_split_bits: norm.nav_split_fraction.map(f32::to_bits),
        }
    }

    /// Return a bit-exact `Eq` fingerprint for active [`WorkspacePreset`] identification
    /// (excluding `nav_split_fraction`).
    #[must_use]
    pub fn preset_fingerprint(self) -> WorkspacePresetFingerprint {
        let norm = self.normalized();
        WorkspacePresetFingerprint {
            navigator_open: norm.navigator_open,
            family_open: norm.family_open,
            inspector_open: norm.inspector_open,
            leading_collapsed_rail: norm.leading_collapsed_rail,
            trailing_collapsed_rail: norm.trailing_collapsed_rail,
            leading_width_bits: norm.leading_width_pt.map(f32::to_bits),
            trailing_width_bits: norm.trailing_width_pt.map(f32::to_bits),
        }
    }
}

/// Named desktop workspace layout presets exposed under `Window › Workspace Presets` (`R31.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspacePreset {
    Default,
    DataPrep,
    Modeling,
    Publication,
    Compact,
}

impl WorkspacePreset {
    /// Ordered list of all shipped workspace presets.
    pub const ALL: [Self; 5] = [Self::Default, Self::DataPrep, Self::Modeling, Self::Publication, Self::Compact];

    /// Parse a preset slug (`default`, `data_prep`, `modeling`, `publication`, `compact`).
    #[must_use]
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "default" => Some(Self::Default),
            "data_prep" | "dataprep" => Some(Self::DataPrep),
            "modeling" | "modelling" => Some(Self::Modeling),
            "publication" | "pub" => Some(Self::Publication),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }

    /// Canonical wire/parameter slug for this preset.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::DataPrep => "data_prep",
            Self::Modeling => "modeling",
            Self::Publication => "publication",
            Self::Compact => "compact",
        }
    }

    /// Pane visibility, collapsed-rail, width, and vertical split settings for this preset.
    #[must_use]
    pub fn preferences(self) -> WorkspaceLayoutPreferences {
        match self {
            Self::Default => WorkspaceLayoutPreferences::default(),
            Self::DataPrep => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: false,
                inspector_open: true,
                leading_collapsed_rail: false,
                trailing_collapsed_rail: false,
                leading_width_pt: Some(220.0),
                trailing_width_pt: None,
                nav_split_fraction: Some(self.nav_split_fraction()),
            }
            .normalized(),
            Self::Modeling => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: true,
                inspector_open: true,
                leading_collapsed_rail: false,
                trailing_collapsed_rail: false,
                leading_width_pt: None,
                trailing_width_pt: Some(300.0),
                nav_split_fraction: Some(self.nav_split_fraction()),
            }
            .normalized(),
            Self::Publication => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: false,
                inspector_open: true,
                leading_collapsed_rail: true,
                trailing_collapsed_rail: false,
                leading_width_pt: None,
                trailing_width_pt: Some(320.0),
                nav_split_fraction: Some(self.nav_split_fraction()),
            }
            .normalized(),
            Self::Compact => WorkspaceLayoutPreferences {
                navigator_open: true,
                family_open: false,
                inspector_open: true,
                leading_collapsed_rail: true,
                trailing_collapsed_rail: true,
                leading_width_pt: None,
                trailing_width_pt: None,
                nav_split_fraction: Some(self.nav_split_fraction()),
            }
            .normalized(),
        }
    }

    /// Default Navigator / Linked sheets vertical split fraction for this preset.
    #[must_use]
    pub const fn nav_split_fraction(self) -> f32 {
        match self {
            Self::DataPrep => 0.65,
            Self::Modeling => 0.60,
            Self::Default | Self::Publication | Self::Compact => DEFAULT_NAV_SPLIT_FRACTION,
        }
    }

    /// Identify which preset (if any) matches `prefs` (ignoring `nav_split_fraction` so
    /// dragging the divider keeps the active preset checkmark intact).
    #[must_use]
    pub fn from_preferences(prefs: WorkspaceLayoutPreferences) -> Option<Self> {
        let fp = prefs.preset_fingerprint();
        Self::ALL.into_iter().find(|preset| preset.preferences().preset_fingerprint() == fp)
    }

    /// Return the next preset in cyclic order (`Default -> DataPrep -> Modeling -> Publication -> Compact -> Default`).
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Default => Self::DataPrep,
            Self::DataPrep => Self::Modeling,
            Self::Modeling => Self::Publication,
            Self::Publication => Self::Compact,
            Self::Compact => Self::Default,
        }
    }
}

/// Extract persisted [`WorkspaceLayoutPreferences`] from a `PreferencesFile.extra` map (`R10.41`).
///
/// # Errors
/// Returns an error if a present `"workspace_layout"` entry is malformed or contains non-finite
/// or non-positive dock widths.
pub fn extract_workspace_layout_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<WorkspaceLayoutPreferences>, String> {
    let Some(val) = extra.get("workspace_layout") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(obj) = val.as_object() else {
        return Err(String::from("`workspace_layout` preference must be a JSON object"));
    };
    for key in ["leading_width_pt", "trailing_width_pt", "nav_split_fraction"] {
        if let Some(w_val) = obj.get(key)
            && !w_val.is_null()
        {
            let Some(num) = w_val.as_f64() else {
                return Err(format!("`workspace_layout.{key}` must be a finite positive number"));
            };
            if !num.is_finite() || num <= 0.0 {
                return Err(format!("`workspace_layout.{key}` ({num}) must be finite and positive"));
            }
        }
    }
    let parsed: WorkspaceLayoutPreferences =
        serde_json::from_value(val.clone()).map_err(|err| format!("`workspace_layout` preference is invalid: {err}"))?;
    Ok(Some(parsed.normalized()))
}

/// Store or clear the user's persisted [`WorkspaceLayoutPreferences`] inside a `PreferencesFile.extra` map.
pub fn write_workspace_layout_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, prefs: WorkspaceLayoutPreferences) {
    let normalized = prefs.normalized();
    if normalized == WorkspaceLayoutPreferences::default() {
        extra.remove("workspace_layout");
        return;
    }
    if let Ok(val) = serde_json::to_value(normalized) {
        extra.insert(String::from("workspace_layout"), val);
    }
}

/// Maximum number of recently used project/data files retained in `preferences.json` (`R10.32`).
pub const MAX_RECENT_FILES: usize = 10;

/// Maximum number of recently used folders retained in `preferences.json` (`R10.32`).
pub const MAX_RECENT_FOLDERS: usize = 6;

const MAX_RECENT_PATH_BYTES: usize = 4_096;

/// Persisted list of recently used files and folders shown in **Open a File** (`R10.32`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentItemsPreferences {
    /// Most-recently-used file paths (newest first, deduplicated, capped at [`MAX_RECENT_FILES`]).
    #[serde(default)]
    pub files: Vec<String>,
    /// Most-recently-used folder paths (newest first, deduplicated, capped at [`MAX_RECENT_FOLDERS`]).
    #[serde(default)]
    pub folders: Vec<String>,
}

fn sanitize_recent_path(raw: &str) -> Option<String> {
    if raw.trim().is_empty() || raw.len() > MAX_RECENT_PATH_BYTES || raw.contains('\0') {
        return None;
    }
    Some(raw.to_owned())
}

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn is_windows_unc_path(path: &str) -> bool {
    path.starts_with(r"\\")
}

fn extract_parent_folder(path: &str) -> Option<String> {
    if is_windows_drive_path(path) {
        let sep = path.as_bytes()[2] as char;
        let trimmed = path.trim_end_matches(['\\', '/']);
        if trimmed.len() <= 2 {
            // Already at drive root (`C:\`).
            return None;
        }
        let idx = trimmed.rfind(['\\', '/'])?;
        let parent = trimmed.get(..idx)?;
        if parent.len() == 2 && parent.as_bytes()[1] == b':' {
            return sanitize_recent_path(&format!("{parent}{sep}"));
        }
        return sanitize_recent_path(parent);
    }
    if is_windows_unc_path(path) {
        let trimmed = path.trim_end_matches(['\\', '/']);
        let idx = trimmed.rfind(['\\', '/'])?;
        if idx <= 1 {
            return None;
        }
        let parent = trimmed.get(..idx)?;
        // Avoid returning bare `\\server` when only `\\server\share` was given.
        if !parent.get(2..).is_some_and(|rest| rest.contains(['\\', '/'])) {
            return None;
        }
        return sanitize_recent_path(parent);
    }
    let parent = std::path::Path::new(path).parent()?;
    let parent_str = parent.to_str()?;
    if parent_str.is_empty() {
        return None;
    }
    sanitize_recent_path(parent_str)
}

fn push_mru(list: &mut Vec<String>, entry: String, cap: usize) {
    list.retain(|existing| existing != &entry);
    list.insert(0, entry);
    list.truncate(cap);
}

impl RecentItemsPreferences {
    /// Returns `true` when neither recent files nor recent folders have any entries.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty() && self.folders.is_empty()
    }

    /// Return a deduplicated, length-bounded copy of the recent files and folders lists.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut out = Self::default();
        for raw in &self.files {
            if let Some(clean) = sanitize_recent_path(raw)
                && !out.files.contains(&clean)
                && out.files.len() < MAX_RECENT_FILES
            {
                out.files.push(clean);
            }
        }
        for raw in &self.folders {
            if let Some(clean) = sanitize_recent_path(raw)
                && !out.folders.contains(&clean)
                && out.folders.len() < MAX_RECENT_FOLDERS
            {
                out.folders.push(clean);
            }
        }
        out
    }

    /// Record a recently opened or saved file path (and its parent folder, when present).
    pub fn record_file(&mut self, raw_path: &str) {
        let Some(clean) = sanitize_recent_path(raw_path) else {
            return;
        };
        if let Some(folder) = extract_parent_folder(&clean) {
            push_mru(&mut self.folders, folder, MAX_RECENT_FOLDERS);
        }
        push_mru(&mut self.files, clean, MAX_RECENT_FILES);
    }

    /// Record a recently used folder path.
    pub fn record_folder(&mut self, raw_path: &str) {
        let Some(clean) = sanitize_recent_path(raw_path) else {
            return;
        };
        push_mru(&mut self.folders, clean, MAX_RECENT_FOLDERS);
    }

    /// Clear all remembered recent files and folders.
    pub fn clear(&mut self) {
        self.files.clear();
        self.folders.clear();
    }
}

/// Extract persisted [`RecentItemsPreferences`] from a `PreferencesFile.extra` map (`R10.32`).
///
/// # Errors
/// Returns an error if a present `"recent_items"` entry is malformed.
pub fn extract_recent_items_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<RecentItemsPreferences>, String> {
    let Some(val) = extra.get("recent_items") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    if !val.is_object() {
        return Err(String::from("`recent_items` preference must be a JSON object"));
    }
    let parsed: RecentItemsPreferences = serde_json::from_value(val.clone()).map_err(|err| format!("`recent_items` preference is invalid: {err}"))?;
    Ok(Some(parsed.normalized()))
}

/// Store or clear the user's persisted [`RecentItemsPreferences`] inside a `PreferencesFile.extra` map (`R10.32`).
pub fn write_recent_items_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, prefs: &RecentItemsPreferences) {
    let normalized = prefs.normalized();
    if normalized.is_empty() {
        extra.remove("recent_items");
        return;
    }
    if let Ok(val) = serde_json::to_value(normalized) {
        extra.insert(String::from("recent_items"), val);
    }
}

/// Store or clear the user's persisted Descriptive Statistics default inside a `PreferencesFile.extra` map.
pub fn write_descriptive_default_to_preferences_extra(
    extra: &mut serde_json::Map<String, serde_json::Value>,
    spec: Option<&curvebook_doc::DescriptiveSpec>,
) {
    let Some(spec) = spec else {
        extra.remove("descriptive_stats_default");
        return;
    };
    let mut normalized = spec.clone();
    normalized.save_as_default = false;
    if normalized == curvebook_doc::DescriptiveSpec::for_new_analysis() {
        extra.remove("descriptive_stats_default");
        return;
    }
    if let Ok(val) = serde_json::to_value(&normalized) {
        extra.insert(String::from("descriptive_stats_default"), val);
    }
}

/// Extract persisted [`dialogs_canvas::ExportFigureState`] default from a `PreferencesFile.extra` map (`R10.33`).
///
/// # Errors
/// Returns an error if a present `"export_figure_default"` entry is malformed.
pub fn extract_export_figure_default_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<dialogs_canvas::ExportFigureState>, String> {
    let Some(val) = extra.get("export_figure_default") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let state: dialogs_canvas::ExportFigureState =
        serde_json::from_value(val.clone()).map_err(|err| format!("`export_figure_default` preference is invalid: {err}"))?;
    Ok(Some(state))
}

/// Store or clear the user's persisted Export Figure default inside a `PreferencesFile.extra` map (`R10.33`).
pub fn write_export_figure_default_to_preferences_extra(
    extra: &mut serde_json::Map<String, serde_json::Value>,
    state: Option<&dialogs_canvas::ExportFigureState>,
) {
    let Some(state) = state else {
        extra.remove("export_figure_default");
        return;
    };
    if *state == dialogs_canvas::ExportFigureState::default() {
        extra.remove("export_figure_default");
        return;
    }
    if let Ok(val) = serde_json::to_value(state) {
        extra.insert(String::from("export_figure_default"), val);
    }
}

const MAX_IMPORT_PRESET_FIELD_BYTES: usize = 4_096;

/// Extract persisted [`dialogs_canvas::ImportWizardSavedPreset`] from a `PreferencesFile.extra` map (`R34.8`).
///
/// # Errors
/// Returns an error if a present `"import_wizard_preset"` entry is malformed, contains invalid
/// separator characters, sets `thousands_separator` equal to `decimal_separator`, or exceeds
/// safe field-length bounds.
pub fn extract_import_wizard_preset_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<dialogs_canvas::ImportWizardSavedPreset>, String> {
    let Some(val) = extra.get("import_wizard_preset") else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    if !val.is_object() {
        return Err(String::from("`import_wizard_preset` preference must be a JSON object"));
    }
    let preset: dialogs_canvas::ImportWizardSavedPreset =
        serde_json::from_value(val.clone()).map_err(|err| format!("`import_wizard_preset` preference is invalid: {err}"))?;
    if preset.delimiter == '\0' || (preset.delimiter.is_control() && preset.delimiter != '\t') {
        return Err(String::from("`import_wizard_preset.delimiter` must be a printable character or tab"));
    }
    if !matches!(preset.decimal_separator, '.' | ',') {
        return Err(format!("`import_wizard_preset.decimal_separator` (`{}`) must be `.` or `,`", preset.decimal_separator));
    }
    if preset.thousands_separator.conflicts_with_decimal(preset.decimal_separator) {
        return Err(String::from("`import_wizard_preset.thousands_separator` cannot match `decimal_separator`"));
    }
    for (field, text) in [
        ("encoding_name", preset.encoding_name.as_str()),
        ("missing_tokens_draft", preset.missing_tokens_draft.as_str()),
        ("filter_predicate_draft", preset.filter_predicate_draft.as_str()),
        ("plate_values_per_row_draft", preset.plate_values_per_row_draft.as_str()),
        ("plate_rows_per_dataset_draft", preset.plate_rows_per_dataset_draft.as_str()),
        ("xlsx_skip_rows_draft", preset.xlsx_skip_rows_draft.as_str()),
        ("split_filter_col_draft", preset.split_filter_col_draft.as_str()),
        ("row_match_equals_draft", preset.row_match_equals_draft.as_str()),
    ] {
        if text.len() > MAX_IMPORT_PRESET_FIELD_BYTES || text.contains('\0') {
            return Err(format!("`import_wizard_preset.{field}` exceeds length limit or contains NUL"));
        }
    }
    Ok(Some(preset))
}

/// Store or clear the user's persisted [`dialogs_canvas::ImportWizardSavedPreset`] inside a
/// `PreferencesFile.extra` map (`R34.8`).
pub fn write_import_wizard_preset_to_preferences_extra(
    extra: &mut serde_json::Map<String, serde_json::Value>,
    preset: Option<&dialogs_canvas::ImportWizardSavedPreset>,
) {
    let Some(preset) = preset else {
        extra.remove("import_wizard_preset");
        return;
    };
    let mut clean = preset.clone();
    if clean.thousands_separator.conflicts_with_decimal(clean.decimal_separator) {
        clean.thousands_separator = dialogs_canvas::ImportThousandsSeparator::None;
    }
    if let Ok(val) = serde_json::to_value(&clean) {
        extra.insert(String::from("import_wizard_preset"), val);
    }
}

/// Migrate a raw `preferences.json` JSON object (`v0` -> `v1`), extracting normalized `ui_scale`
/// while refusing any schema version newer than [`CURRENT_UI_PREFERENCES_VERSION`].
///
/// # Errors
/// Returns an error if the root value is not a JSON object, its `version` field is invalid,
/// `version > CURRENT_UI_PREFERENCES_VERSION`, or `ui_scale` is malformed.
pub fn migrate_preferences_value_with_ui_scale(raw: &serde_json::Value) -> Result<(serde_json::Value, f32), String> {
    let mut obj = raw.as_object().cloned().ok_or_else(|| String::from("preferences root must be a JSON object"))?;
    let version = match obj.get("version") {
        None => 0_u64,
        Some(v) => v.as_u64().ok_or_else(|| String::from("preferences `version` must be an unsigned integer"))?,
    };
    if version > u64::from(CURRENT_UI_PREFERENCES_VERSION) {
        return Err(format!(
            "preferences schema version {version} is newer than supported version {CURRENT_UI_PREFERENCES_VERSION}; refusing to migrate or overwrite"
        ));
    }
    let scale = extract_ui_scale_from_preferences_extra(&obj)?.unwrap_or(DEFAULT_UI_SCALE);
    obj.insert(String::from("version"), serde_json::json!(CURRENT_UI_PREFERENCES_VERSION));
    write_ui_scale_to_preferences_extra(&mut obj, scale);
    Ok((serde_json::Value::Object(obj), scale))
}

/// Declarative specification for a boolean preference stored in `PreferencesFile.extra`.
#[derive(Clone, Copy)]
pub struct BoolPrefSpec {
    /// JSON key inside `PreferencesFile.extra`.
    pub key: &'static str,
    /// Default value used when the key is absent or `null` (and omitted on save).
    pub default: bool,
    /// Read the live value from [`crate::UiApp`].
    pub get: fn(&crate::UiApp) -> bool,
    /// Apply a loaded value to [`crate::UiApp`].
    pub set: fn(&mut crate::UiApp, bool),
}

impl std::fmt::Debug for BoolPrefSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoolPrefSpec").field("key", &self.key).field("default", &self.default).finish_non_exhaustive()
    }
}

const COMPACT_TOOLBAR_PREF_SPEC: BoolPrefSpec =
    BoolPrefSpec { key: "compact_toolbar", default: false, get: |app| app.compact_toolbar, set: |app, value| app.compact_toolbar = value };

const ALT_SELECTS_MENU_BAR_PREF_SPEC: BoolPrefSpec = BoolPrefSpec {
    key: "alt_selects_menu_bar",
    default: false,
    get: |app| app.alt_selects_menu_bar,
    set: |app, value| app.alt_selects_menu_bar = value,
};

/// Canonical declarative table of boolean `PreferencesFile.extra` preferences persisted by desktop hosts.
pub const BOOL_PREF_SPECS: &[BoolPrefSpec] = &[COMPACT_TOOLBAR_PREF_SPEC, ALT_SELECTS_MENU_BAR_PREF_SPEC];

/// Extract a single boolean preference from `extra` according to `spec`.
///
/// Defaults to `spec.default` when absent or `null`.
///
/// # Errors
/// Returns an error if a present entry is neither a boolean nor `null`.
pub fn extract_bool_pref_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>, spec: &BoolPrefSpec) -> Result<bool, String> {
    let Some(val) = extra.get(spec.key) else {
        return Ok(spec.default);
    };
    if val.is_null() {
        return Ok(spec.default);
    }
    val.as_bool().ok_or_else(|| format!("`{}` preference must be a boolean", spec.key))
}

/// Write or clear a single boolean preference inside `extra` according to `spec`.
///
/// Values equal to `spec.default` are omitted so `preferences.json` stays minimal.
pub fn write_bool_pref_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, spec: &BoolPrefSpec, value: bool) {
    if value == spec.default {
        extra.remove(spec.key);
    } else {
        extra.insert(spec.key.to_owned(), serde_json::Value::Bool(value));
    }
}

/// Hydrate all [`BOOL_PREF_SPECS`] entries from `extra` into `app`, returning `(key, warning)`
/// entries for any key whose JSON value has an invalid type (leaving that field unchanged).
#[must_use]
pub fn load_bool_pref_specs(app: &mut crate::UiApp, extra: &serde_json::Map<String, serde_json::Value>) -> Vec<(&'static str, String)> {
    let mut warnings = Vec::new();
    for spec in BOOL_PREF_SPECS {
        match extract_bool_pref_from_preferences_extra(extra, spec) {
            Ok(value) => (spec.set)(app, value),
            Err(err) => warnings.push((spec.key, err)),
        }
    }
    warnings
}

/// Persist every [`BOOL_PREF_SPECS`] entry whose value on `app` differs from `baseline` into `extra`.
///
/// Entries unchanged from `baseline` are left untouched in `extra` so concurrent writers or
/// sibling windows do not overwrite each other's changes.
pub fn write_changed_bool_pref_specs(
    app: &crate::UiApp,
    baseline: &std::collections::BTreeMap<&'static str, bool>,
    extra: &mut serde_json::Map<String, serde_json::Value>,
) {
    for spec in BOOL_PREF_SPECS {
        let current = (spec.get)(app);
        let base = baseline.get(spec.key).copied().unwrap_or(spec.default);
        if current != base {
            write_bool_pref_to_preferences_extra(extra, spec, current);
        }
    }
}

/// Extract the persisted `compact_toolbar` preference from a `PreferencesFile.extra` map.
///
/// Defaults to `false` when absent or `null`.
///
/// # Errors
/// Returns an error if a present `"compact_toolbar"` entry is neither a boolean nor `null`.
pub fn extract_compact_toolbar_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>) -> Result<bool, String> {
    extract_bool_pref_from_preferences_extra(extra, &COMPACT_TOOLBAR_PREF_SPEC)
}

/// Store or clear the user's `compact_toolbar` preference inside a `PreferencesFile.extra` map.
pub fn write_compact_toolbar_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, compact: bool) {
    write_bool_pref_to_preferences_extra(extra, &COMPACT_TOOLBAR_PREF_SPEC, compact);
}

/// Extract the persisted `alt_selects_menu_bar` preference from a `PreferencesFile.extra` map.
///
/// Defaults to `false` when absent or `null` so lone `Alt` presses do not hijack focus into the
/// in-window menu bar unless explicitly opted in.
///
/// # Errors
/// Returns an error if a present `"alt_selects_menu_bar"` entry is neither a boolean nor `null`.
pub fn extract_alt_selects_menu_bar_from_preferences_extra(extra: &serde_json::Map<String, serde_json::Value>) -> Result<bool, String> {
    extract_bool_pref_from_preferences_extra(extra, &ALT_SELECTS_MENU_BAR_PREF_SPEC)
}

/// Store or clear the user's `alt_selects_menu_bar` preference inside a `PreferencesFile.extra` map.
pub fn write_alt_selects_menu_bar_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, enabled: bool) {
    write_bool_pref_to_preferences_extra(extra, &ALT_SELECTS_MENU_BAR_PREF_SPEC, enabled);
}

#[cfg(test)]
mod compact_toolbar_tests {
    use std::collections::BTreeMap;

    use super::{
        BOOL_PREF_SPECS, extract_alt_selects_menu_bar_from_preferences_extra, extract_compact_toolbar_from_preferences_extra, load_bool_pref_specs,
        write_alt_selects_menu_bar_to_preferences_extra, write_changed_bool_pref_specs, write_compact_toolbar_to_preferences_extra,
    };
    use crate::UiApp;

    #[test]
    fn compact_toolbar_preference_round_trips_and_validates() {
        let mut extra = serde_json::Map::new();
        assert_eq!(extract_compact_toolbar_from_preferences_extra(&extra), Ok(false));

        write_compact_toolbar_to_preferences_extra(&mut extra, true);
        assert_eq!(extra.get("compact_toolbar"), Some(&serde_json::Value::Bool(true)));
        assert_eq!(extract_compact_toolbar_from_preferences_extra(&extra), Ok(true));

        write_compact_toolbar_to_preferences_extra(&mut extra, false);
        assert!(!extra.contains_key("compact_toolbar"));
        assert_eq!(extract_compact_toolbar_from_preferences_extra(&extra), Ok(false));

        extra.insert(String::from("compact_toolbar"), serde_json::json!("invalid"));
        assert!(extract_compact_toolbar_from_preferences_extra(&extra).is_err());
    }

    #[test]
    fn bool_pref_specs_round_trip_default_omission_invalid_warning_and_baseline_preservation() {
        let mut app = UiApp::new();
        let mut extra = serde_json::Map::new();
        let default_baseline: BTreeMap<&'static str, bool> = BOOL_PREF_SPECS.iter().map(|spec| (spec.key, spec.default)).collect();

        // 1. Round-trip non-default value.
        app.compact_toolbar = true;
        write_changed_bool_pref_specs(&app, &default_baseline, &mut extra);
        assert_eq!(extra.get("compact_toolbar"), Some(&serde_json::Value::Bool(true)));

        let mut loaded = UiApp::new();
        let warnings = load_bool_pref_specs(&mut loaded, &extra);
        assert!(warnings.is_empty());
        assert!(loaded.compact_toolbar);

        // 2. Default omission when reset back to default from a non-default baseline.
        let true_baseline: BTreeMap<&'static str, bool> = BOOL_PREF_SPECS.iter().map(|spec| (spec.key, true)).collect();
        loaded.compact_toolbar = false;
        write_changed_bool_pref_specs(&loaded, &true_baseline, &mut extra);
        assert!(!extra.contains_key("compact_toolbar"), "default value must be omitted from preferences extra");

        // 3. Invalid-type warning leaves existing field value intact.
        loaded.compact_toolbar = true;
        extra.insert(String::from("compact_toolbar"), serde_json::json!("not-a-bool"));
        let warnings = load_bool_pref_specs(&mut loaded, &extra);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings.first().map(|(k, _)| *k), Some("compact_toolbar"));
        assert!(loaded.compact_toolbar, "invalid-type entry must not clobber existing value");

        // 4. Unchanged-baseline preservation does not overwrite disk state modified elsewhere.
        let mut disk_extra = serde_json::Map::new();
        disk_extra.insert(String::from("compact_toolbar"), serde_json::Value::Bool(true));
        let unchanged_app = UiApp::new();
        write_changed_bool_pref_specs(&unchanged_app, &default_baseline, &mut disk_extra);
        assert_eq!(
            disk_extra.get("compact_toolbar"),
            Some(&serde_json::Value::Bool(true)),
            "unchanged baseline must preserve value already present on disk"
        );
    }

    #[test]
    fn alt_selects_menu_bar_preference_round_trips_and_validates() {
        let mut extra = serde_json::Map::new();
        assert_eq!(extract_alt_selects_menu_bar_from_preferences_extra(&extra), Ok(false));

        write_alt_selects_menu_bar_to_preferences_extra(&mut extra, true);
        assert_eq!(extra.get("alt_selects_menu_bar"), Some(&serde_json::Value::Bool(true)));
        assert_eq!(extract_alt_selects_menu_bar_from_preferences_extra(&extra), Ok(true));

        write_alt_selects_menu_bar_to_preferences_extra(&mut extra, false);
        assert!(!extra.contains_key("alt_selects_menu_bar"));
        assert_eq!(extract_alt_selects_menu_bar_from_preferences_extra(&extra), Ok(false));

        extra.insert(String::from("alt_selects_menu_bar"), serde_json::json!(42));
        assert!(extract_alt_selects_menu_bar_from_preferences_extra(&extra).is_err());
    }

    #[test]
    fn legacy_workspace_prefs_defaults_trailing_collapsed_rail_to_true() {
        let prefs: super::WorkspaceLayoutPreferences = serde_json::from_str("{}").expect("empty JSON deserializes");
        assert!(prefs.trailing_collapsed_rail, "legacy preferences omitting trailing_collapsed_rail must default to true");
        assert_eq!(prefs.nav_split_fraction, None);
        assert!((prefs.effective_nav_split_fraction() - super::DEFAULT_NAV_SPLIT_FRACTION).abs() < 1e-6);
    }

    #[test]
    fn nav_split_fraction_validation_clamping_presets_and_fingerprint_separation() {
        // 1. Preset defaults: Default/Publication/Compact = 0.68, DataPrep = 0.65, Modeling = 0.60.
        assert!((super::WorkspacePreset::Default.nav_split_fraction() - 0.68).abs() < 1e-6);
        assert!((super::WorkspacePreset::Publication.nav_split_fraction() - 0.68).abs() < 1e-6);
        assert!((super::WorkspacePreset::Compact.nav_split_fraction() - 0.68).abs() < 1e-6);
        assert!((super::WorkspacePreset::DataPrep.nav_split_fraction() - 0.65).abs() < 1e-6);
        assert!((super::WorkspacePreset::Modeling.nav_split_fraction() - 0.60).abs() < 1e-6);

        // 2. Clamping and default omission.
        assert_eq!(super::normalize_nav_split_fraction_opt(Some(0.68)), None);
        assert_eq!(super::normalize_nav_split_fraction_opt(Some(0.10)), Some(0.30));
        assert_eq!(super::normalize_nav_split_fraction_opt(Some(0.99)), Some(0.85));
        assert_eq!(super::normalize_nav_split_fraction_opt(Some(f32::NAN)), None);
        assert_eq!(super::normalize_nav_split_fraction_opt(Some(-0.2)), None);

        // 3. Extraction validates finite positive numbers and clamps out-of-range values.
        let mut extra = serde_json::Map::new();
        extra.insert(String::from("workspace_layout"), serde_json::json!({ "family_open": true }));
        let legacy = super::extract_workspace_layout_from_preferences_extra(&extra).expect("legacy object loads").expect("present");
        assert_eq!(legacy.nav_split_fraction, None);
        assert!((legacy.effective_nav_split_fraction() - 0.68).abs() < 1e-6);

        extra.insert(String::from("workspace_layout"), serde_json::json!({ "nav_split_fraction": 0.95 }));
        let clamped = super::extract_workspace_layout_from_preferences_extra(&extra).expect("clamps upper bound").expect("present");
        assert_eq!(clamped.nav_split_fraction, Some(0.85));

        extra.insert(String::from("workspace_layout"), serde_json::json!({ "nav_split_fraction": -0.5 }));
        assert!(super::extract_workspace_layout_from_preferences_extra(&extra).is_err());

        extra.insert(String::from("workspace_layout"), serde_json::json!({ "nav_split_fraction": "bad" }));
        assert!(super::extract_workspace_layout_from_preferences_extra(&extra).is_err());

        // 4. Dirty-save fingerprint includes nav_split_fraction, while preset fingerprint excludes it.
        let base = super::WorkspacePreset::Default.preferences();
        let dragged = super::WorkspaceLayoutPreferences { nav_split_fraction: Some(0.45), ..base }.normalized();
        assert_ne!(base.fingerprint(), dragged.fingerprint(), "dragging divider must dirty save fingerprint");
        assert_eq!(base.preset_fingerprint(), dragged.preset_fingerprint(), "dragging divider must not change preset matching fingerprint");
        assert_eq!(
            super::WorkspacePreset::from_preferences(dragged),
            Some(super::WorkspacePreset::Default),
            "active preset checkmark must remain Default after divider drag"
        );

        let modeling_base = super::WorkspacePreset::Modeling.preferences();
        let modeling_dragged = super::WorkspaceLayoutPreferences { nav_split_fraction: Some(0.77), ..modeling_base }.normalized();
        assert_ne!(modeling_base.fingerprint(), modeling_dragged.fingerprint());
        assert_eq!(super::WorkspacePreset::from_preferences(modeling_dragged), Some(super::WorkspacePreset::Modeling));
    }

    #[test]
    fn descriptive_default_all_twelve_groups_survives_preferences_round_trip() {
        let mut extra = serde_json::Map::new();
        let all_twelve = curvebook_doc::DescriptiveSpec::default();
        super::write_descriptive_default_to_preferences_extra(&mut extra, Some(&all_twelve));
        assert!(extra.contains_key("descriptive_stats_default"), "saving all 12 groups must persist instead of being discarded");
        assert_eq!(super::extract_descriptive_default_from_preferences_extra(&extra), Ok(Some(all_twelve)));

        // Saving the built-in new-analysis default clears the preference override cleanly.
        let new_default = curvebook_doc::DescriptiveSpec::for_new_analysis();
        super::write_descriptive_default_to_preferences_extra(&mut extra, Some(&new_default));
        assert!(!extra.contains_key("descriptive_stats_default"));
        assert_eq!(super::extract_descriptive_default_from_preferences_extra(&extra), Ok(None));
    }
}
