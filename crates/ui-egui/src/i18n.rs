//! Interface localization catalog registry and regional number/delimiter presets for CurveBook.
//!
//! Supports English (`en`), eight Tier-1 scientific locales (`de`, `es`, `fr`, `ja`, `ko`,
//! `pt-BR`, `zh-CN`, `zh-TW`), six Tier-2 European locales (`it`, `nl`, `pl`, `ru`, `tr`, `da`), and
//! two right-to-left (RTL) locales (`ar`, `he`), integrating with
//! [`curvebook_text::LocaleNumberPolicy`] and [`curvebook_format::CsvOptions`].

use std::borrow::Cow;

use curvebook_doc::{SheetSection, TableKind};
use curvebook_format::CsvOptions;
use curvebook_math::{AxisScale, PValueFormat};
use curvebook_text::{LocaleNumberPolicy, format_axis_tick, format_pvalue_label, format_pvalue_label_at_alpha};
use serde::{Deserialize, Serialize};

/// Supported BCP-47 interface locale identifiers (`en` + 8 Tier-1 + 6 Tier-2 European + 2 RTL).
pub const LOCALES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da", "ar", "he"];

/// Beta-active LTR/CJK interface locale identifiers exposed in the Beta desktop GUI language
/// picker (`R15.1`: every non-RTL registered locale, excluding RTL locales `ar`, `fa`, `he`, `ur`
/// which are deferred until CurveBook `1.0`).
pub const BETA_ACTIVE_LOCALES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da"];

/// Single catalog entry containing translations for every registered [`LOCALES`] in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogEntry {
    pub key: &'static str,
    pub translations: [&'static str; 17],
}

/// Legacy shard-slice registry retained empty after consolidating all active entries into
/// [`CATALOG`] (generated from `locales/catalog.tsv` in lexicographic key order).
pub const EXTRA_SHARD_CATALOGS: &[&[CatalogEntry]] = &[];

include!(concat!(env!("OUT_DIR"), "/i18n_catalog.rs"));

fn canonical_locale_index_fast(locale: &str) -> Option<usize> {
    match locale {
        "en" => Some(0),
        "de" => Some(1),
        "es" => Some(2),
        "fr" => Some(3),
        "ja" => Some(4),
        "ko" => Some(5),
        "pt-BR" => Some(6),
        "zh-CN" => Some(7),
        "zh-TW" => Some(8),
        "it" => Some(9),
        "nl" => Some(10),
        "pl" => Some(11),
        "ru" => Some(12),
        "tr" => Some(13),
        "da" => Some(14),
        "ar" => Some(15),
        "he" => Some(16),
        _ => None,
    }
}

/// Return `true` when `code` identifies a right-to-left (RTL) locale (`ar`, `he`, `fa`, `ur`, and
/// regional variants such as `ar-EG` or `he-IL`, plus legacy `iw`), excluding Latin-script
/// transliterations such as `ar-Latn` or `he-Latn` to stay aligned with `curvebook-text`.
#[must_use]
pub fn is_rtl_locale(code: &str) -> bool {
    if let Some(idx) = canonical_locale_index_fast(code) {
        return idx == 15 || idx == 16;
    }
    let mut parts = code.trim().split(['-', '_']);
    let Some(lang) = parts.next() else {
        return false;
    };
    let is_rtl_lang = lang.eq_ignore_ascii_case("ar")
        || lang.eq_ignore_ascii_case("he")
        || lang.eq_ignore_ascii_case("iw")
        || lang.eq_ignore_ascii_case("fa")
        || lang.eq_ignore_ascii_case("ur");
    if !is_rtl_lang {
        return false;
    }
    !parts.any(|sub| sub.eq_ignore_ascii_case("latn"))
}

/// Mirror a horizontal layout coordinate `x` of span `width` inside a `canvas_width`-wide area
/// when `is_rtl` is `true`, using saturating arithmetic so out-of-bounds spans never underflow.
#[must_use]
pub const fn mirror_x_for_rtl(x: u32, width: u32, canvas_width: u32, is_rtl: bool) -> u32 {
    if is_rtl { canvas_width.saturating_sub(x).saturating_sub(width) } else { x }
}

/// Normalize an arbitrary BCP-47 locale tag to a supported [`LOCALES`] tag, falling back to `"en"`.
#[must_use]
pub fn normalize_locale(locale: &str) -> &'static str {
    if let Some(idx) = canonical_locale_index_fast(locale)
        && let Some(&canonical) = LOCALES.get(idx)
    {
        return canonical;
    }
    let trimmed = locale.trim();
    if trimmed.is_empty() {
        return "en";
    }
    if let Some(idx) = canonical_locale_index_fast(trimmed)
        && let Some(&canonical) = LOCALES.get(idx)
    {
        return canonical;
    }
    let normalized = trimmed.replace('_', "-").to_ascii_lowercase();
    let primary = normalized.split('-').next().unwrap_or("en");
    if primary == "pt" {
        return "pt-BR";
    }
    if primary == "zh" {
        let is_traditional = normalized.split('-').skip(1).any(|sub| matches!(sub, "tw" | "hk" | "mo" | "hant"));
        return if is_traditional { "zh-TW" } else { "zh-CN" };
    }
    match primary {
        "de" => "de",
        "es" => "es",
        "fr" => "fr",
        "ja" => "ja",
        "ko" => "ko",
        "it" => "it",
        "nl" => "nl",
        "pl" => "pl",
        "ru" => "ru",
        "tr" => "tr",
        "da" => "da",
        "ar" => "ar",
        "he" | "iw" => "he",
        _ => "en",
    }
}

/// Returns `true` when `locale` normalizes to one of the non-RTL [`BETA_ACTIVE_LOCALES`]
/// enabled for the Beta desktop GUI (`R15.1`).
#[must_use]
pub fn is_beta_active_locale(locale: &str) -> bool {
    !is_rtl_locale(locale) && BETA_ACTIVE_LOCALES.contains(&normalize_locale(locale))
}

/// Normalize an arbitrary or saved `preferences.json` locale tag for the Beta desktop GUI,
/// mapping RTL locales (`ar`, `fa`, `he`, `ur`, and legacy `iw`) cleanly to `"en"` until
/// full RTL GUI support lands in CurveBook `1.0` (`R15.1`).
#[must_use]
pub fn normalize_beta_gui_locale(locale: &str) -> &'static str {
    if is_rtl_locale(locale) {
        return "en";
    }
    normalize_locale(locale)
}

fn exact_locale_index(locale: &str) -> Option<usize> {
    if let Some(idx) = canonical_locale_index_fast(locale) {
        return Some(idx);
    }
    let trimmed = locale.trim();
    if let Some(idx) = canonical_locale_index_fast(trimmed) {
        return Some(idx);
    }
    let lower = trimmed.replace('_', "-").to_ascii_lowercase();
    match lower.as_str() {
        "en" => Some(0),
        "de" => Some(1),
        "es" => Some(2),
        "fr" => Some(3),
        "ja" => Some(4),
        "ko" => Some(5),
        "pt-br" => Some(6),
        "zh-cn" => Some(7),
        "zh-tw" => Some(8),
        "it" => Some(9),
        "nl" => Some(10),
        "pl" => Some(11),
        "ru" => Some(12),
        "tr" => Some(13),
        "da" => Some(14),
        "ar" => Some(15),
        "he" => Some(16),
        _ => None,
    }
}

fn normalized_locale_index(locale: &str) -> usize {
    if let Some(idx) = canonical_locale_index_fast(locale) {
        return idx;
    }
    canonical_locale_index_fast(normalize_locale(locale)).unwrap_or(0)
}

/// Native autonym display label for a supported locale tag.
#[must_use]
pub fn locale_display_name(locale: &str) -> &'static str {
    match normalize_locale(locale) {
        "de" => "Deutsch",
        "es" => "Español",
        "fr" => "Français",
        "ja" => "日本語",
        "ko" => "한국어",
        "pt-BR" => "Português (Brasil)",
        "zh-CN" => "简体中文",
        "zh-TW" => "繁體中文",
        "it" => "Italiano",
        "nl" => "Nederlands",
        "pl" => "Polski",
        "ru" => "Русский",
        "tr" => "Türkçe",
        "da" => "Dansk",
        "ar" => "العربية",
        "he" => "עברית",
        _ => "English",
    }
}

/// Returns `true` when `locale` uses machine-drafted UI strings pending native-speaker review (`R10.21` / `R10.23` / `R8.12`).
///
/// `"en"` is authored directly, and `"es"` and `"da"` have completed native-speaker review; all other
/// [`LOCALES`] are labelled as draft translations in the language picker until native-speaker review completes.
#[must_use]
pub fn is_draft_translation_locale(locale: &str) -> bool {
    !matches!(normalize_locale(locale), "en" | "es" | "da")
}

/// Display caption for a locale row in the UI language picker (`R10.23`).
///
/// Formats reviewed locales (`"en"`, `"es"`, `"da"`) as `"<Autonym> (<code>)"` and appends
/// `" [Draft]"` to [`LOCALES`] still pending native-speaker review.
#[must_use]
pub fn locale_picker_label(locale: &str) -> String {
    let norm = normalize_locale(locale);
    let autonym = locale_display_name(norm);
    if is_draft_translation_locale(norm) { format!("{autonym} ({norm}) [Draft]") } else { format!("{autonym} ({norm})") }
}

/// Iterate over every registered [`CatalogEntry`] across [`CATALOG`] and [`EXTRA_SHARD_CATALOGS`].
pub fn all_entries() -> impl Iterator<Item = &'static CatalogEntry> {
    CATALOG.iter().chain(EXTRA_SHARD_CATALOGS.iter().flat_map(|shard| shard.iter()))
}

fn lookup_catalog_entry(key: &str) -> Option<&'static CatalogEntry> {
    CATALOG.binary_search_by_key(&key, |entry| entry.key).ok().and_then(|idx| CATALOG.get(idx))
}

fn cmp_prefixed_key(entry_key: &str, prefix: &str, suffix: &str) -> std::cmp::Ordering {
    let p_len = prefix.len();
    match entry_key.as_bytes().get(..p_len) {
        Some(head) => head.cmp(prefix.as_bytes()).then_with(|| entry_key.as_bytes()[p_len..].cmp(suffix.as_bytes())),
        None => entry_key.as_bytes().cmp(prefix.as_bytes()),
    }
}

fn lookup_command_entry(command_id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.binary_search_by(|entry| cmp_prefixed_key(entry.key, "cmd.", command_id)).ok().and_then(|idx| CATALOG.get(idx))
}

fn try_tr_in_entries<'a>(entries: impl Iterator<Item = &'a CatalogEntry>, locale: &str, key: &str) -> Option<&'static str> {
    let idx = exact_locale_index(locale)?;
    entries.filter(|entry| entry.key == key).filter_map(|entry| entry.translations.get(idx).copied()).find(|text| !text.trim().is_empty())
}

/// Look up a translation strictly for `locale` across custom [`CatalogEntry`] shard slices.
#[must_use]
pub fn try_tr_in_slices(slices: &[&[CatalogEntry]], locale: &str, key: &str) -> Option<&'static str> {
    try_tr_in_entries(slices.iter().flat_map(|slice| slice.iter()), locale, key)
}

fn try_tr_by_index(idx: usize, key: &str) -> Option<&'static str> {
    if let Some(text) = lookup_catalog_entry(key).and_then(|entry| entry.translations.get(idx).copied()).filter(|text| !text.trim().is_empty()) {
        return Some(text);
    }
    if EXTRA_SHARD_CATALOGS.is_empty() {
        return None;
    }
    EXTRA_SHARD_CATALOGS
        .iter()
        .flat_map(|shard| shard.iter())
        .filter(|entry| entry.key == key)
        .filter_map(|entry| entry.translations.get(idx).copied())
        .find(|text| !text.trim().is_empty())
}

/// Look up a translation strictly for `locale` without falling back to English.
///
/// Returns `None` if `locale` is not a registered code or if `key` is missing/empty in that locale.
#[must_use]
pub fn try_tr(locale: &str, key: &str) -> Option<&'static str> {
    let idx = exact_locale_index(locale)?;
    try_tr_by_index(idx, key)
}

/// Look up a localized string for `(locale, key)`, normalizing BCP-47 tags and falling back to
/// `"en"` when the key is missing in `locale`, or `""` when `key` is unknown.
#[must_use]
pub fn tr(locale: &str, key: &str) -> &'static str {
    let idx = normalized_locale_index(locale);
    try_tr_by_index(idx, key).or_else(|| if idx == 0 { None } else { try_tr_by_index(0, key) }).unwrap_or("")
}

/// Look up a localized string for `(locale, key)`, normalizing BCP-47 tags and falling back to
/// `"en"`, or returning caller-supplied `fallback` when `key` is not registered or empty.
#[must_use]
pub fn tr_or_fallback<'a>(locale: &str, key: &str, fallback: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    try_tr_by_index(idx, key).or_else(|| if idx == 0 { None } else { try_tr_by_index(0, key) }).unwrap_or(fallback)
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static TR_OR_MISSES: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn record_tr_or_miss_if_active(key: &str) {
    if key.is_empty() {
        return;
    }
    let _ = TR_OR_MISSES.try_with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(misses) = guard.as_mut()
        {
            misses.push(key.to_owned());
        }
    });
}

#[cfg(any(test, feature = "test-support"))]
struct TrOrMissGuard {
    previous: Option<Vec<String>>,
    restored: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl TrOrMissGuard {
    fn finish(mut self) -> Vec<String> {
        self.restored = true;
        let prev = self.previous.take();
        TR_OR_MISSES
            .try_with(|slot| slot.try_borrow_mut().ok().and_then(|mut guard| std::mem::replace(&mut *guard, prev)))
            .ok()
            .flatten()
            .unwrap_or_default()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for TrOrMissGuard {
    fn drop(&mut self) {
        if self.restored {
            return;
        }
        let prev = self.previous.take();
        let _ = TR_OR_MISSES.try_with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut() {
                *guard = prev;
            }
        });
    }
}

/// Record every non-empty key that misses the localization catalog inside [`tr_or`] while `f` runs.
///
/// Active only in test and `test-support` builds (`R10.55`). An RAII guard restores any outer
/// recorder state even if `f` unwinds, so panics never poison thread-local storage.
#[cfg(any(test, feature = "test-support"))]
pub fn record_tr_or_misses<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    let previous = TR_OR_MISSES.try_with(|slot| slot.try_borrow_mut().ok().and_then(|mut guard| guard.replace(Vec::new()))).ok().flatten();
    let guard = TrOrMissGuard { previous, restored: false };
    let result = f();
    (result, guard.finish())
}

/// Look up a localized string, returning `key` unchanged if it is not registered in [`CATALOG`] or [`EXTRA_SHARD_CATALOGS`].
#[must_use]
pub fn tr_or<'a>(locale: &str, key: &'a str) -> Cow<'a, str> {
    let resolved = tr(locale, key);
    if resolved.is_empty() {
        #[cfg(any(test, feature = "test-support"))]
        record_tr_or_miss_if_active(key);
        Cow::Borrowed(key)
    } else {
        Cow::Borrowed(resolved)
    }
}

fn try_tr_command_by_index(idx: usize, command_id: &str) -> Option<&'static str> {
    if let Some(text) = lookup_command_entry(command_id).and_then(|entry| entry.translations.get(idx).copied()).filter(|text| !text.trim().is_empty())
    {
        return Some(text);
    }
    if EXTRA_SHARD_CATALOGS.is_empty() {
        return None;
    }
    EXTRA_SHARD_CATALOGS
        .iter()
        .flat_map(|shard| shard.iter())
        .filter(|entry| entry.key.strip_prefix("cmd.") == Some(command_id))
        .filter_map(|entry| entry.translations.get(idx).copied())
        .find(|text| !text.trim().is_empty())
}

/// Look up the localized command label strictly for `(locale, command_id)` (`cmd.<command_id>`).
#[must_use]
pub fn try_tr_command(locale: &str, command_id: &str) -> Option<&'static str> {
    let idx = exact_locale_index(locale)?;
    try_tr_command_by_index(idx, command_id)
}

/// Resolve the localized label for `command_id` in `locale`, falling back to `"en"` or `fallback`.
#[must_use]
pub fn command_label<'a>(locale: &str, command_id: &str, fallback: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    try_tr_command_by_index(idx, command_id).or_else(|| if idx == 0 { None } else { try_tr_command_by_index(0, command_id) }).unwrap_or(fallback)
}

/// Translate an English command `label` across [`LOCALES`] using registered `cmd.*` entries.
#[must_use]
pub fn translate_command_label(locale: &str, english_label: &'static str) -> &'static str {
    let idx = normalized_locale_index(locale);
    let start = CATALOG.partition_point(|entry| entry.key < "cmd.");
    CATALOG[start..]
        .iter()
        .take_while(|entry| entry.key.starts_with("cmd."))
        .filter(|entry| entry.translations[0] == english_label)
        .filter_map(|entry| entry.translations.get(idx).copied())
        .find(|text| !text.trim().is_empty())
        .unwrap_or(english_label)
}

/// Iterate over every unique registered localization key across [`CATALOG`] and [`EXTRA_SHARD_CATALOGS`].
pub fn all_keys() -> impl Iterator<Item = &'static str> {
    let mut seen = std::collections::BTreeSet::new();
    let mut keys = Vec::new();
    for entry in all_entries() {
        if seen.insert(entry.key) {
            keys.push(entry.key);
        }
    }
    keys.into_iter()
}

/// Total number of message entries registered across [`CATALOG`] and [`EXTRA_SHARD_CATALOGS`].
#[must_use]
pub const fn catalog_len() -> usize {
    let mut total = CATALOG.len();
    let mut i = 0;
    while i < EXTRA_SHARD_CATALOGS.len() {
        total += EXTRA_SHARD_CATALOGS[i].len();
        i += 1;
    }
    total
}

/// Collect all `(locale, key)` pairs that are missing or empty across [`LOCALES`] x all registered shards.
#[must_use]
pub fn missing_translations() -> Vec<(&'static str, &'static str)> {
    let mut missing = Vec::new();
    for &locale in LOCALES {
        for key in all_keys() {
            if try_tr(locale, key).is_none() {
                missing.push((locale, key));
            }
        }
    }
    missing
}

/// Return the localized label for one of the eight [`TableKind`] scientific data-table archetypes.
#[must_use]
pub fn table_kind_label(locale: &str, kind: TableKind) -> &'static str {
    let key = match kind {
        TableKind::Xy => "table.xy",
        TableKind::Column => "table.column",
        TableKind::Grouped => "table.grouped",
        TableKind::Contingency => "table.contingency",
        TableKind::Survival => "table.survival",
        TableKind::PartsOfWhole => "table.parts_of_whole",
        TableKind::MultipleVariables => "table.multiple_variables",
        TableKind::Nested => "table.nested",
    };
    tr(locale, key)
}

/// Return the localized navigator folder label for a [`SheetSection`].
#[must_use]
pub fn sheet_section_label(locale: &str, section: SheetSection) -> &'static str {
    let key = match section {
        SheetSection::Data => "nav.data_tables",
        SheetSection::Info => "nav.info",
        SheetSection::Analyses => "nav.results",
        SheetSection::Graphs => "nav.graphs",
        SheetSection::Layouts => "nav.layouts",
    };
    tr(locale, key)
}

/// Regional numeric and CSV delimiter convention bound to a UI locale or explicit user override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalePreset {
    pub locale: String,
    pub decimal_separator: char,
    pub csv_delimiter: char,
    pub thousands_separator: Option<char>,
    pub minus_sign: String,
}

impl Default for LocalePreset {
    fn default() -> Self {
        Self::for_locale("en")
    }
}

impl LocalePreset {
    /// Construct the regional formatting preset for `locale` (`de`/`es`/`fr`/`pt-BR`/`it`/`nl`/
    /// `pl`/`ru`/`tr`/`da` default to comma decimals and semicolon CSV delimiters;
    /// `en`/`ja`/`ko`/`zh-CN`/`zh-TW`/`ar`/`he` use period decimals and comma CSV delimiters).
    #[must_use]
    pub fn for_locale(locale: &str) -> Self {
        let canonical = normalize_locale(locale);
        match canonical {
            "de" | "es" | "fr" | "pt-BR" | "it" | "nl" | "pl" | "ru" | "tr" | "da" => Self::comma_semicolon(canonical),
            _ => Self::period_comma(canonical),
        }
    }

    /// Standard period-decimal (`.` / `,` CSV) preset for reproducible international figures.
    #[must_use]
    pub fn period_comma(locale: &str) -> Self {
        Self {
            locale: normalize_locale(locale).to_owned(),
            decimal_separator: '.',
            csv_delimiter: ',',
            thousands_separator: None,
            minus_sign: String::from("-"),
        }
    }

    /// European/Latin regional preset using comma decimals (`,`) and semicolon CSV delimiter (`;`).
    #[must_use]
    pub fn comma_semicolon(locale: &str) -> Self {
        Self {
            locale: normalize_locale(locale).to_owned(),
            decimal_separator: ',',
            csv_delimiter: ';',
            thousands_separator: Some('.'),
            minus_sign: String::from("-"),
        }
    }

    /// Publication typography variant using Unicode minus (`U+2212`) with `locale`'s decimal rule.
    #[must_use]
    pub fn publication(locale: &str) -> Self {
        let mut base = Self::for_locale(locale);
        base.minus_sign = String::from("\u{2212}");
        base
    }

    /// Whether this preset's locale uses right-to-left (RTL) layout and text direction.
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        is_rtl_locale(&self.locale)
    }

    /// Build the [`LocaleNumberPolicy`] consumed by `curvebook-text` axis and *p*-value formatters.
    #[must_use]
    pub fn number_policy(&self) -> LocaleNumberPolicy {
        LocaleNumberPolicy {
            decimal_separator: self.decimal_separator,
            thousands_separator: self.thousands_separator,
            minus_sign: self.minus_sign.clone(),
        }
    }

    /// Build matching [`CsvOptions`] for `curvebook-format` delimited import/export dialogs.
    #[must_use]
    pub fn csv_options(&self) -> CsvOptions {
        CsvOptions {
            delimiter: self.csv_delimiter,
            decimal_separator: self.decimal_separator,
            thousands_separator: self.thousands_separator,
            ..CsvOptions::csv()
        }
    }

    /// Format a numeric axis tick using this preset's [`LocaleNumberPolicy`].
    #[must_use]
    pub fn format_axis_tick(&self, value: f64, scale: AxisScale) -> String {
        format_axis_tick(value, scale, &self.number_policy())
    }

    /// Format a *p*-value string using this preset's [`LocaleNumberPolicy`].
    #[must_use]
    pub fn format_pvalue(&self, p: f64, format: PValueFormat, include_prefix: bool, include_stars: bool) -> String {
        format_pvalue_label(p, format, include_prefix, include_stars, &self.number_policy())
    }

    /// Format a *p*-value string using this preset's [`LocaleNumberPolicy`], evaluating optional stars against `alpha`.
    #[must_use]
    pub fn format_pvalue_at_alpha(&self, p: f64, format: PValueFormat, include_prefix: bool, include_stars: bool, alpha: f64) -> String {
        format_pvalue_label_at_alpha(p, format, include_prefix, include_stars, &self.number_policy(), alpha)
    }
}

/// Replace ASCII decimal points in a formatted numeric string with `preset.decimal_separator`.
#[must_use]
pub(crate) fn localize_decimal_str(text: String, preset: &LocalePreset) -> String {
    if preset.decimal_separator != '.' { text.replace('.', &preset.decimal_separator.to_string()) } else { text }
}

/// Format a finite floating-point draft value using `preset`'s decimal separator, normalizing `-0.0` to `0.0`.
#[must_use]
pub(crate) fn format_localized_draft_f64(value: f64, preset: &LocalePreset) -> String {
    let normalized = if value == 0.0 { 0.0 } else { value };
    localize_decimal_str(format!("{normalized}"), preset)
}

/// Resolve the active thousands grouping separator for delimited text parsing given `decimal_separator`.
///
/// Comma-decimal imports treat `.` followed by strict 3-digit groups as thousands separators even when
/// no comma-decimal token appeared in the sniffed sample (`CB-125`).
#[must_use]
pub(crate) fn effective_thousands_separator(decimal_separator: char, detected: Option<char>) -> Option<char> {
    if decimal_separator == ',' { Some('.') } else { detected.filter(|&sep| sep != decimal_separator) }
}

fn has_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn has_arabic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

fn has_hebrew(s: &str) -> bool {
    s.chars().any(|c| ('\u{0590}'..='\u{05FF}').contains(&c))
}

/// Named `{token}` placeholders (ASCII lowercase and `_`) in `text`, sorted so that two strings
/// can be compared as multisets. Call sites fill these with `str::replace`, so a translation
/// that drops, renames, or duplicates a token would silently show raw braces or lose the value.
fn placeholder_tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once('{') {
        let Some((inner, after_close)) = after_open.split_once('}') else {
            break;
        };
        if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            tokens.push(inner);
        }
        rest = after_close;
    }
    tokens.sort_unstable();
    tokens
}

/// Every locale must carry exactly the English entry's placeholder tokens.
fn verify_placeholder_tokens() -> Result<(), String> {
    for entry in all_entries() {
        let Some((english, others)) = entry.translations.split_first() else {
            continue;
        };
        let expected = placeholder_tokens(english);
        for (&loc, &text) in LOCALES.iter().skip(1).zip(others) {
            let found = placeholder_tokens(text);
            if found != expected {
                return Err(format!("placeholder mismatch for key `{}` in locale `{loc}`: expected {expected:?}, found {found:?}", entry.key));
            }
        }
    }
    Ok(())
}

pub(crate) fn verify_rtl_and_non_latin_scripts() -> Result<(), String> {
    for rtl_tag in ["ar", "he", "fa", "ur", "ar-EG", "AR_SA", "he-IL", "he_IL", "fa-IR", "ur-PK", " ar-EG "] {
        if !is_rtl_locale(rtl_tag) {
            return Err(format!("expected RTL for `{rtl_tag}`"));
        }
    }
    for ltr_tag in ["en", "en-US", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da", "", "  ", "ar2", "zz"]
    {
        if is_rtl_locale(ltr_tag) {
            return Err(format!("expected LTR for `{ltr_tag}`"));
        }
    }
    let mirror_checks = [
        (mirror_x_for_rtl(10, 20, 100, false), 10),
        (mirror_x_for_rtl(10, 20, 100, true), 70),
        (mirror_x_for_rtl(70, 20, 100, true), 10),
        (mirror_x_for_rtl(15, 0, 100, true), 85),
        (mirror_x_for_rtl(95, 20, 100, true), 0),
        (mirror_x_for_rtl(u32::MAX, 10, 100, true), 0),
        (mirror_x_for_rtl(10, u32::MAX, 100, true), 0),
    ];
    for (got, expected) in mirror_checks {
        if got != expected {
            return Err(format!("mirror_x_for_rtl mismatch: got {got}, expected {expected}"));
        }
    }
    verify_locale_labels_and_scripts()
}

fn verify_locale_labels_and_scripts() -> Result<(), String> {
    if !has_cyrillic(locale_display_name("ru")) || !has_arabic(locale_display_name("ar")) || !has_hebrew(locale_display_name("he")) {
        return Err(String::from("locale display names for ru/ar/he must use native scripts"));
    }
    for tag in ["en", "en-US", "es", "es-ES", "da", "da-DK"] {
        if is_draft_translation_locale(tag) {
            return Err(format!("expected reviewed non-draft locale for `{tag}`"));
        }
    }
    if (locale_picker_label("en").as_str(), locale_picker_label("es").as_str(), locale_picker_label("da").as_str())
        != ("English (en)", "Español (es)", "Dansk (da)")
    {
        return Err(String::from("unexpected reviewed locale picker labels"));
    }
    for &loc in LOCALES.get(1..).unwrap_or(&[]) {
        let expect_draft = !matches!(loc, "es" | "da");
        if is_draft_translation_locale(loc) != expect_draft {
            return Err(format!("unexpected draft status for `{loc}`"));
        }
        let suffix = if expect_draft { " [Draft]" } else { "" };
        let expected_label = format!("{} ({loc}){suffix}", locale_display_name(loc));
        if locale_picker_label(loc) != expected_label {
            return Err(format!("unexpected picker label for `{loc}`: expected `{expected_label}`"));
        }
    }
    verify_non_latin_catalog_keys()
}

fn verify_non_latin_catalog_keys() -> Result<(), String> {
    for key in all_keys() {
        if matches!(key, "table.xy" | "w5.grid_core.n_col" | "w5.grid_core.x_col" | "w5.grid_core.row_number_header") {
            continue;
        }
        let ru = try_tr("ru", key).ok_or_else(|| format!("missing ru translation for `{key}`"))?;
        let ar = try_tr("ar", key).ok_or_else(|| format!("missing ar translation for `{key}`"))?;
        let he = try_tr("he", key).ok_or_else(|| format!("missing he translation for `{key}`"))?;
        if !has_cyrillic(ru) {
            return Err(format!("expected Cyrillic in ru:{key}"));
        }
        if !has_arabic(ar) {
            return Err(format!("expected Arabic script in ar:{key}"));
        }
        if !has_hebrew(he) {
            return Err(format!("expected Hebrew script in he:{key}"));
        }
    }
    Ok(())
}

fn verify_single_command_entry(command_id: &str, english_label: &'static str, missing: &mut Vec<String>) -> Result<(), String> {
    match try_tr_command("en", command_id) {
        Some(en) if en == english_label => {}
        other => missing.push(format!("en:{command_id} (expected `{english_label}`, got {other:?})")),
    }
    for &locale in LOCALES {
        match try_tr_command(locale, command_id) {
            Some(text) if !text.trim().is_empty() => {
                if command_label(locale, command_id, "") != text {
                    return Err(format!("command_label mismatch for {locale}:{command_id}"));
                }
                if translate_command_label(locale, english_label).trim().is_empty() {
                    return Err(format!("empty label translation for `{english_label}` in {locale}"));
                }
            }
            _ => missing.push(format!("{locale}:{command_id}")),
        }
    }
    Ok(())
}

fn verify_command_catalog_coverage() -> Result<(), String> {
    let engine_specs: Vec<_> = curvebook_engine::cmd::registry().specs().collect();
    if engine_specs.is_empty() {
        return Err(String::from("expected non-empty engine CommandSpec registry"));
    }
    if crate::menus::UI_COMMANDS.is_empty() {
        return Err(String::from("expected non-empty UiCommandSpec registry"));
    }
    let mut missing_cmd = Vec::new();
    for spec in &engine_specs {
        verify_single_command_entry(spec.id, spec.label, &mut missing_cmd)?;
    }
    for spec in crate::menus::UI_COMMANDS {
        verify_single_command_entry(spec.id, spec.label, &mut missing_cmd)?;
    }
    if !missing_cmd.is_empty() {
        return Err(format!("untranslated command labels across {} locales: {missing_cmd:?}", LOCALES.len()));
    }
    Ok(())
}

fn verify_catalog_metadata_and_presets() -> Result<(), String> {
    if LOCALES.first().copied() != Some("en") {
        return Err(String::from("English (`en`) must remain the reference first locale"));
    }
    let unique_locales: std::collections::HashSet<&str> = LOCALES.iter().copied().collect();
    if unique_locales.len() != LOCALES.len() {
        return Err(String::from("duplicate locale tag in LOCALES"));
    }
    if CATALOG.is_empty() || catalog_len() != all_keys().count() {
        return Err(String::from("i18n catalog length mismatch or empty catalog"));
    }
    let mut seen_keys = std::collections::HashSet::new();
    for entry in all_entries() {
        if !seen_keys.insert(entry.key) {
            return Err(format!("duplicate i18n catalog key: {}", entry.key));
        }
    }
    let missing = missing_translations();
    if !missing.is_empty() {
        return Err(format!("missing catalog translations: {missing:?}"));
    }
    for &locale in LOCALES {
        let preset = LocalePreset::for_locale(locale);
        if preset.locale != locale || preset.is_rtl() != matches!(locale, "ar" | "he") || locale_display_name(locale).is_empty() {
            return Err(format!("invalid LocalePreset metadata for `{locale}`"));
        }
        for key in all_keys() {
            let direct = try_tr(locale, key).ok_or_else(|| format!("missing translation for {locale}:{key}"))?;
            if tr(locale, key) != direct {
                return Err(format!("tr({locale}, {key}) differed from try_tr"));
            }
        }
    }
    Ok(())
}

/// Verify the complete localization catalog, command translations, regional presets, and RTL/non-Latin scripts.
pub fn verify_untranslated_report() -> Result<String, String> {
    verify_catalog_metadata_and_presets()?;
    verify_command_catalog_coverage()?;
    verify_rtl_and_non_latin_scripts()?;
    verify_placeholder_tokens()?;
    Ok(format!(
        "i18n: {} locale(s) registered ({}); {} locales x {} keys = {} translations verified; 0 missing catalog or command keys",
        LOCALES.len(),
        LOCALES.join(", "),
        LOCALES.len(),
        catalog_len(),
        LOCALES.len() * catalog_len()
    ))
}

#[cfg(test)]
mod tests;
