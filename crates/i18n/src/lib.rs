//! Interface localization catalog registry and regional number/delimiter presets for CurveBook.
//!
//! Supports English (`en`), eight Tier-1 scientific locales (`de`, `es`, `fr`, `ja`, `ko`,
//! `pt-BR`, `zh-CN`, `zh-TW`), six Tier-2 European locales (`it`, `nl`, `pl`, `ru`, `tr`, `da`), and
//! two right-to-left (RTL) locales (`ar`, `he`), integrating with
//! [`curvebook_text::LocaleNumberPolicy`] and [`curvebook_format::CsvOptions`].
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

use std::borrow::Cow;
use std::io::Read as _;
use std::sync::OnceLock;

pub use curvebook_doc::{ResolvedNumberSeparators, resolve_delimited_number_separators};
use curvebook_doc::{SheetSection, TableKind};
use curvebook_format::CsvOptions;
use curvebook_math::{AxisScale, PValueFormat};
use curvebook_text::{LocaleNumberPolicy, format_axis_tick, format_pvalue_label, format_pvalue_label_at_alpha};
use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};

/// Metadata for one registered interface locale (`LOCALE_META` is the single source of truth).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocaleMeta {
    code: &'static str,
    lower: &'static str,
    display_name: &'static str,
    is_rtl: bool,
    is_draft: bool,
}

const LOCALE_META: [LocaleMeta; 17] = [
    LocaleMeta { code: "en", lower: "en", display_name: "English", is_rtl: false, is_draft: false },
    LocaleMeta { code: "de", lower: "de", display_name: "Deutsch", is_rtl: false, is_draft: true },
    LocaleMeta { code: "es", lower: "es", display_name: "Español", is_rtl: false, is_draft: true },
    LocaleMeta { code: "fr", lower: "fr", display_name: "Français", is_rtl: false, is_draft: true },
    LocaleMeta { code: "ja", lower: "ja", display_name: "日本語", is_rtl: false, is_draft: true },
    LocaleMeta { code: "ko", lower: "ko", display_name: "한국어", is_rtl: false, is_draft: true },
    LocaleMeta { code: "pt-BR", lower: "pt-br", display_name: "Português (Brasil)", is_rtl: false, is_draft: true },
    LocaleMeta { code: "zh-CN", lower: "zh-cn", display_name: "简体中文", is_rtl: false, is_draft: true },
    LocaleMeta { code: "zh-TW", lower: "zh-tw", display_name: "繁體中文", is_rtl: false, is_draft: true },
    LocaleMeta { code: "it", lower: "it", display_name: "Italiano", is_rtl: false, is_draft: true },
    LocaleMeta { code: "nl", lower: "nl", display_name: "Nederlands", is_rtl: false, is_draft: true },
    LocaleMeta { code: "pl", lower: "pl", display_name: "Polski", is_rtl: false, is_draft: true },
    LocaleMeta { code: "ru", lower: "ru", display_name: "Русский", is_rtl: false, is_draft: true },
    LocaleMeta { code: "tr", lower: "tr", display_name: "Türkçe", is_rtl: false, is_draft: true },
    LocaleMeta { code: "da", lower: "da", display_name: "Dansk", is_rtl: false, is_draft: true },
    LocaleMeta { code: "ar", lower: "ar", display_name: "العربية", is_rtl: true, is_draft: true },
    LocaleMeta { code: "he", lower: "he", display_name: "עברית", is_rtl: true, is_draft: true },
];

/// Supported BCP-47 interface locale identifiers (`en` + 8 Tier-1 + 6 Tier-2 European + 2 RTL).
pub const LOCALES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da", "ar", "he"];

/// Beta-active LTR/CJK interface locale identifiers exposed in the Beta desktop GUI language
/// picker (`R15.1`: every non-RTL registered locale, excluding RTL locales `ar`, `fa`, `he`, `ur`
/// which are deferred until CurveBook `1.0`).
pub const BETA_ACTIVE_LOCALES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da"];

include!(concat!(env!("OUT_DIR"), "/i18n_catalog.rs"));

/// Maximum decompressed byte size permitted when lazily unpacking a single locale column (`8 MiB`).
pub(crate) const MAX_UNPACKED_CATALOG_BYTES: usize = 8 << 20;

/// Lazily unpacked translations for one non-English locale stored in a single contiguous UTF-8 blob.
#[derive(Debug)]
pub(crate) struct UnpackedLocale {
    blob: String,
    spans: Box<[(u32, u32)]>,
}

impl UnpackedLocale {
    fn empty() -> Self {
        Self { blob: String::new(), spans: Box::new([]) }
    }

    pub(crate) fn get(&self, row_idx: usize) -> Option<&str> {
        let &(start, end) = self.spans.get(row_idx)?;
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        self.blob.get(start..end)
    }
}

pub(crate) fn unpack_deflate_column(compressed: &[u8], expected_count: usize, max_bytes: usize) -> Result<UnpackedLocale, &'static str> {
    let limit = (max_bytes as u64).saturating_add(1);
    let mut raw = Vec::new();
    DeflateDecoder::new(compressed).take(limit).read_to_end(&mut raw).map_err(|_| "deflate decompression failed")?;
    if raw.len() > max_bytes {
        return Err("unpacked i18n catalog exceeds decompression byte budget");
    }
    let header: [u8; 4] = raw.get(..4).and_then(|s| s.try_into().ok()).ok_or("truncated i18n catalog header")?;
    let entry_count = usize::try_from(u32::from_le_bytes(header)).map_err(|_| "i18n entry count overflow")?;
    if entry_count != expected_count {
        return Err("i18n catalog entry count mismatch");
    }
    let mut blob = String::with_capacity(raw.len().saturating_sub(4));
    let mut spans = Vec::with_capacity(entry_count);
    let mut pos: usize = 4;
    for _ in 0..entry_count {
        let len_end = pos.checked_add(4).ok_or("i18n offset overflow")?;
        let len_bytes: [u8; 4] = raw.get(pos..len_end).and_then(|s| s.try_into().ok()).ok_or("truncated i18n entry length")?;
        let str_len = usize::try_from(u32::from_le_bytes(len_bytes)).map_err(|_| "i18n string length overflow")?;
        let str_end = len_end.checked_add(str_len).ok_or("i18n string end overflow")?;
        let bytes = raw.get(len_end..str_end).ok_or("truncated i18n entry payload")?;
        let text = std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8 in i18n catalog payload")?;
        let start_u32 = u32::try_from(blob.len()).map_err(|_| "i18n blob offset overflow")?;
        blob.push_str(text);
        let end_u32 = u32::try_from(blob.len()).map_err(|_| "i18n blob offset overflow")?;
        spans.push((start_u32, end_u32));
        pos = str_end;
    }
    if pos != raw.len() {
        return Err("unexpected trailing bytes in i18n catalog payload");
    }
    Ok(UnpackedLocale { blob, spans: spans.into_boxed_slice() })
}

static PACKED_CACHE: [OnceLock<UnpackedLocale>; 16] = [const { OnceLock::new() }; 16];

/// Test-only pseudo-locale identifier (`⟦…⟧` markers around every resolved catalog string).
#[cfg(any(test, feature = "test-support"))]
pub const PSEUDO_LOCALE: &str = "pseudo";

#[cfg(any(test, feature = "test-support"))]
const PSEUDO_LOCALE_IDX: usize = usize::MAX;

#[cfg(any(test, feature = "test-support"))]
static PSEUDO_CACHE: OnceLock<UnpackedLocale> = OnceLock::new();

#[cfg(any(test, feature = "test-support"))]
fn is_pseudo_locale(locale: &str) -> bool {
    locale.trim().eq_ignore_ascii_case(PSEUDO_LOCALE)
}

#[cfg(any(test, feature = "test-support"))]
fn pseudo_locale() -> &'static UnpackedLocale {
    PSEUDO_CACHE.get_or_init(|| {
        let extra_per_entry = "⟦⟧".len();
        let total_bytes: usize = EN_STRINGS.iter().map(|s| s.len().saturating_add(extra_per_entry)).sum();
        let mut blob = String::with_capacity(total_bytes);
        let mut spans = Vec::with_capacity(EN_STRINGS.len());
        for &en in EN_STRINGS {
            let start_u32 = u32::try_from(blob.len()).unwrap_or(u32::MAX);
            if !en.trim().is_empty() {
                blob.push('⟦');
                blob.push_str(en);
                blob.push('⟧');
            }
            let end_u32 = u32::try_from(blob.len()).unwrap_or(u32::MAX);
            spans.push((start_u32, end_u32));
        }
        UnpackedLocale { blob, spans: spans.into_boxed_slice() }
    })
}

fn unpacked_locale(loc_idx: usize) -> Option<&'static UnpackedLocale> {
    let packed_idx = loc_idx.checked_sub(1)?;
    let slot = PACKED_CACHE.get(packed_idx)?;
    let &(_, compressed, expected_unpacked_len) = PACKED_LOCALES.get(packed_idx)?;
    Some(slot.get_or_init(|| {
        if expected_unpacked_len > MAX_UNPACKED_CATALOG_BYTES {
            return UnpackedLocale::empty();
        }
        unpack_deflate_column(compressed, KEYS.len(), MAX_UNPACKED_CATALOG_BYTES).unwrap_or_else(|_| UnpackedLocale::empty())
    }))
}

fn translation_at(loc_idx: usize, row_idx: usize) -> Option<&'static str> {
    #[cfg(any(test, feature = "test-support"))]
    if loc_idx == PSEUDO_LOCALE_IDX {
        return pseudo_locale().get(row_idx);
    }
    if loc_idx == 0 { EN_STRINGS.get(row_idx).copied() } else { unpacked_locale(loc_idx).and_then(|u| u.get(row_idx)) }
}

fn canonical_locale_index_fast(locale: &str) -> Option<usize> {
    LOCALE_META.iter().position(|m| m.code == locale)
}

/// Return `true` when `code` identifies a right-to-left (RTL) locale (`ar`, `he`, `fa`, `ur`, and
/// regional variants such as `ar-EG` or `he-IL`, plus legacy `iw`), excluding Latin-script
/// transliterations such as `ar-Latn` or `he-Latn` to stay aligned with `curvebook-text`.
#[must_use]
pub fn is_rtl_locale(code: &str) -> bool {
    if let Some(idx) = canonical_locale_index_fast(code) {
        return LOCALE_META.get(idx).is_some_and(|m| m.is_rtl);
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
    #[cfg(any(test, feature = "test-support"))]
    if is_pseudo_locale(locale) {
        return PSEUDO_LOCALE;
    }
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
        // Explicit script (`hans`/`hant`) takes precedence over region (`tw`/`hk`/`mo`) (`CB-1862`).
        let mut subtags = normalized.split('-').skip(1);
        let mut has_traditional_region = false;
        for sub in &mut subtags {
            if sub == "hans" {
                return "zh-CN";
            }
            if sub == "hant" {
                return "zh-TW";
            }
            if matches!(sub, "tw" | "hk" | "mo") {
                has_traditional_region = true;
            }
        }
        return if has_traditional_region { "zh-TW" } else { "zh-CN" };
    }
    if primary == "he" || primary == "iw" {
        return "he";
    }
    LOCALE_META.iter().find(|m| m.lower == primary).map_or("en", |m| m.code)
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
    let norm = normalize_locale(locale);
    if is_rtl_locale(locale) || !BETA_ACTIVE_LOCALES.contains(&norm) {
        return "en";
    }
    norm
}

fn exact_locale_index(locale: &str) -> Option<usize> {
    #[cfg(any(test, feature = "test-support"))]
    if is_pseudo_locale(locale) {
        return Some(PSEUDO_LOCALE_IDX);
    }
    if let Some(idx) = canonical_locale_index_fast(locale) {
        return Some(idx);
    }
    let trimmed = locale.trim();
    if let Some(idx) = canonical_locale_index_fast(trimmed) {
        return Some(idx);
    }
    let lower = trimmed.replace('_', "-").to_ascii_lowercase();
    LOCALE_META.iter().position(|m| m.lower == lower)
}

fn normalized_locale_index(locale: &str) -> usize {
    #[cfg(any(test, feature = "test-support"))]
    if is_pseudo_locale(locale) {
        return PSEUDO_LOCALE_IDX;
    }
    if let Some(idx) = canonical_locale_index_fast(locale) {
        return idx;
    }
    canonical_locale_index_fast(normalize_locale(locale)).unwrap_or(0)
}

/// Native autonym display label for a supported locale tag.
#[must_use]
pub fn locale_display_name(locale: &str) -> &'static str {
    LOCALE_META.get(normalized_locale_index(locale)).map_or("English", |m| m.display_name)
}

/// Returns `true` when `locale` uses machine-translated fallback strings rather than the canonical `"en"` source.
///
/// Only `"en"` is required to have 100% catalog coverage; all other [`LOCALES`] are machine-translated
/// and automatically fall back to English for any untranslated keys (without a `[Draft]` badge in the UI).
#[must_use]
pub fn is_draft_translation_locale(locale: &str) -> bool {
    LOCALE_META.get(normalized_locale_index(locale)).is_some_and(|m| m.is_draft)
}

/// Display caption for a locale row in the UI language picker (`R10.23`).
///
/// Formats every locale cleanly as `"<Autonym> (<code>)"` (for example `"English (en)"`, `"Deutsch (de)"`).
#[must_use]
pub fn locale_picker_label(locale: &str) -> String {
    let norm = normalize_locale(locale);
    let autonym = locale_display_name(norm);
    format!("{autonym} ({norm})")
}

/// Iterate over every `(key, translation)` pair for a registered `locale`.
///
/// Unregistered locale codes yield an empty iterator. English (`"en"`) reads directly from
/// uncompressed static storage without unpacking any compressed non-English locale blobs.
pub fn iter_locale_entries(locale: &str) -> impl Iterator<Item = (&'static str, &'static str)> {
    let loc_idx = exact_locale_index(locale);
    KEYS.iter().enumerate().filter_map(move |(row_idx, &key)| {
        let idx = loc_idx?;
        let text = translation_at(idx, row_idx).unwrap_or("");
        Some((key, text))
    })
}

fn lookup_key_index(key: &str) -> Option<usize> {
    KEYS.binary_search(&key).ok()
}

fn cmp_prefixed_key(entry_key: &str, prefix: &str, suffix: &str) -> std::cmp::Ordering {
    let p_len = prefix.len();
    match entry_key.as_bytes().get(..p_len) {
        Some(head) => head.cmp(prefix.as_bytes()).then_with(|| entry_key.as_bytes().get(p_len..).unwrap_or(b"").cmp(suffix.as_bytes())),
        None => entry_key.as_bytes().cmp(prefix.as_bytes()),
    }
}

fn lookup_prefixed_index(prefix: &str, suffix: &str) -> Option<usize> {
    KEYS.binary_search_by(|entry_key| cmp_prefixed_key(entry_key, prefix, suffix)).ok()
}

fn lookup_command_index(command_id: &str) -> Option<usize> {
    lookup_prefixed_index("cmd.", command_id)
}

fn lookup_synonym_index(synonym_id: &str) -> Option<usize> {
    lookup_prefixed_index("syn.", synonym_id)
}

fn try_tr_prefixed_by_index(idx: usize, prefix: &str, suffix: &str) -> Option<&'static str> {
    lookup_prefixed_index(prefix, suffix).and_then(|row_idx| translation_at(idx, row_idx)).filter(|text| !text.trim().is_empty())
}

fn try_tr_by_index(idx: usize, key: &str) -> Option<&'static str> {
    lookup_key_index(key).and_then(|row_idx| translation_at(idx, row_idx)).filter(|text| !text.trim().is_empty())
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

/// Look up a localized template string for `(locale, key)` (falling back to `"en"`) and replace
/// `{name}` placeholders from `params`. Returns `None` when `key` is not registered.
#[must_use]
pub fn tr_template(locale: &str, key: &str, params: &[(&str, &str)]) -> Option<String> {
    let idx = normalized_locale_index(locale);
    let template = try_tr_by_index(idx, key).or_else(|| if idx == 0 { None } else { try_tr_by_index(0, key) })?;
    let mut out = template.to_owned();
    for &(name, value) in params {
        let token = format!("{{{name}}}");
        if out.contains(&token) {
            out = out.replace(&token, value);
        }
    }
    Some(out)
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

/// Record every non-empty key that misses the localization catalog inside [`tr_or`] while `f` runs.
///
/// Active only in test and `test-support` builds (`R10.55`). An RAII guard restores any outer
/// recorder state even if `f` unwinds, so panics never poison thread-local storage.
#[cfg(any(test, feature = "test-support"))]
pub fn record_tr_or_misses<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    let previous = TR_OR_MISSES.try_with(|slot| slot.try_borrow_mut().ok().and_then(|mut guard| guard.replace(Vec::new()))).ok().flatten();
    let guard = std::mem::DropGuard::new(previous, |prev| {
        let _ = TR_OR_MISSES.try_with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut() {
                *guard = prev;
            }
        });
    });
    let result = f();
    let prev = std::mem::DropGuard::dismiss(guard);
    let recorded = TR_OR_MISSES
        .try_with(|slot| slot.try_borrow_mut().ok().and_then(|mut guard| std::mem::replace(&mut *guard, prev)))
        .ok()
        .flatten()
        .unwrap_or_default();
    (result, recorded)
}

/// Look up a localized string, returning `key` unchanged if it is not registered in the catalog.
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
    lookup_command_index(command_id).and_then(|row_idx| translation_at(idx, row_idx)).filter(|text| !text.trim().is_empty())
}

/// Look up the localized command label strictly for `(locale, command_id)` (`cmd.<command_id>`).
#[must_use]
pub fn try_tr_command(locale: &str, command_id: &str) -> Option<&'static str> {
    let idx = exact_locale_index(locale)?;
    try_tr_command_by_index(idx, command_id)
}

fn try_tr_synonym_by_index(idx: usize, synonym_id: &str) -> Option<&'static str> {
    lookup_synonym_index(synonym_id).and_then(|row_idx| translation_at(idx, row_idx)).filter(|text| !text.trim().is_empty())
}

/// Look up localized search synonyms strictly for `(locale, synonym_id)` (`syn.<synonym_id>`).
#[must_use]
pub fn try_tr_synonym(locale: &str, synonym_id: &str) -> Option<&'static str> {
    let idx = exact_locale_index(locale)?;
    try_tr_synonym_by_index(idx, synonym_id)
}

/// Resolve localized search synonyms for `(locale, synonym_id)` (`syn.<synonym_id>`),
/// normalizing regional BCP-47 tags without falling back to English when the key does not exist.
#[must_use]
pub fn synonym_for_locale(locale: &str, synonym_id: &str) -> Option<&'static str> {
    let idx = normalized_locale_index(locale);
    try_tr_synonym_by_index(idx, synonym_id).or_else(|| if idx == 0 { None } else { try_tr_synonym_by_index(0, synonym_id) })
}

/// Resolve the localized label for `command_id` in `locale`, falling back to `"en"` or `fallback`.
#[must_use]
pub fn command_label<'a>(locale: &str, command_id: &str, fallback: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    try_tr_command_by_index(idx, command_id).or_else(|| if idx == 0 { None } else { try_tr_command_by_index(0, command_id) }).unwrap_or(fallback)
}

/// Resolve the localized description for `command_id` (`cmd_desc.<command_id>`) in `locale`,
/// falling back to `"en"` or `fallback`.
#[must_use]
pub fn command_summary<'a>(locale: &str, command_id: &str, fallback: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    try_tr_prefixed_by_index(idx, "cmd_desc.", command_id)
        .or_else(|| if idx == 0 { None } else { try_tr_prefixed_by_index(0, "cmd_desc.", command_id) })
        .unwrap_or(fallback)
}

/// Resolve the localized title for an analysis catalog item (`analysis.title.<catalog_id>`) in
/// `locale`, falling back to `"en"` or `fallback`.
#[must_use]
pub fn analysis_title<'a>(locale: &str, catalog_id: &str, fallback: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    try_tr_prefixed_by_index(idx, "analysis.title.", catalog_id)
        .or_else(|| if idx == 0 { None } else { try_tr_prefixed_by_index(0, "analysis.title.", catalog_id) })
        .unwrap_or(fallback)
}

/// Resolve the localized description for an analysis catalog item (`analysis.summary.<catalog_id>`)
/// in `locale`, falling back to `"en"` or `fallback`.
#[must_use]
pub fn analysis_summary<'a>(locale: &str, catalog_id: &str, fallback: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    try_tr_prefixed_by_index(idx, "analysis.summary.", catalog_id)
        .or_else(|| if idx == 0 { None } else { try_tr_prefixed_by_index(0, "analysis.summary.", catalog_id) })
        .unwrap_or(fallback)
}

/// Resolve the localized UI category label for an [`curvebook_doc::AnalysisUiCategory`].
#[must_use]
pub fn analysis_category_label(locale: &str, category: curvebook_doc::AnalysisUiCategory) -> &'static str {
    let key = match category {
        curvebook_doc::AnalysisUiCategory::Transform => "analysis.cat.transform",
        curvebook_doc::AnalysisUiCategory::Column => "analysis.cat.column",
        curvebook_doc::AnalysisUiCategory::Grouped => "analysis.cat.grouped",
        curvebook_doc::AnalysisUiCategory::XyAndRegression => "analysis.cat.xy",
        curvebook_doc::AnalysisUiCategory::Survival => "analysis.cat.survival",
        curvebook_doc::AnalysisUiCategory::Contingency => "analysis.cat.contingency",
        curvebook_doc::AnalysisUiCategory::Multivariate => "analysis.cat.multivariate",
    };
    tr(locale, key)
}

/// Translate an English command `label` across [`LOCALES`] using registered `cmd.*` entries.
#[must_use]
pub fn translate_command_label<'a>(locale: &str, english_label: &'a str) -> &'a str {
    let idx = normalized_locale_index(locale);
    let start = KEYS.partition_point(|&key| key < "cmd.");
    KEYS.get(start..)
        .unwrap_or(&[])
        .iter()
        .enumerate()
        .take_while(|(_, key)| key.starts_with("cmd."))
        .filter_map(|(offset, _)| {
            let row_idx = start.checked_add(offset)?;
            (EN_STRINGS.get(row_idx).copied() == Some(english_label)).then_some(row_idx)
        })
        .filter_map(|row_idx| translation_at(idx, row_idx))
        .find(|text| !text.trim().is_empty())
        .unwrap_or(english_label)
}

/// Iterate over every unique registered localization key in the catalog.
pub fn all_keys() -> impl Iterator<Item = &'static str> {
    KEYS.iter().copied()
}

/// Total number of message entries registered in the catalog.
#[must_use]
pub const fn catalog_len() -> usize {
    KEYS.len()
}

/// Collect all `(locale, key)` pairs that are missing or empty for required non-draft locales (`"en"`).
#[must_use]
pub fn missing_translations() -> Vec<(&'static str, &'static str)> {
    let mut missing = Vec::new();
    for &locale in LOCALES.iter().filter(|&&loc| !is_draft_translation_locale(loc)) {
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
pub fn localize_decimal_str(text: String, preset: &LocalePreset) -> String {
    if preset.decimal_separator != '.' { text.replace('.', &preset.decimal_separator.to_string()) } else { text }
}

/// Format a finite floating-point draft value using `preset`'s decimal separator, normalizing `-0.0` to `0.0`.
#[must_use]
pub fn format_localized_draft_f64(value: f64, preset: &LocalePreset) -> String {
    let normalized = if value == 0.0 { 0.0 } else { value };
    localize_decimal_str(format!("{normalized}"), preset)
}

/// Resolve the active thousands grouping separator for delimited text parsing given `decimal_separator`.
///
/// Comma-decimal imports treat `.` followed by strict 3-digit groups as thousands separators even when
/// no comma-decimal token appeared in the sniffed sample (`CB-125`).
#[must_use]
pub fn effective_thousands_separator(decimal_separator: char, detected: Option<char>) -> Option<char> {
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

fn is_placeholder_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first == b'_') && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Named `{token}` placeholders (starting with ASCII lowercase or `_`, followed by ASCII
/// lowercase, digits, or `_`) in `text`, sorted so that two strings can be compared as multisets.
/// Call sites fill these with `str::replace`, so a translation that drops, renames, or duplicates
/// a token would silently show raw braces or lose the value.
fn placeholder_tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once('{') {
        let Some((inner, after_close)) = after_open.split_once('}') else {
            break;
        };
        let candidate = inner.rsplit_once('{').map_or(inner, |(_, tail)| tail);
        if is_placeholder_ident(candidate) {
            tokens.push(candidate);
        }
        rest = after_close;
    }
    tokens.sort_unstable();
    tokens
}

/// Every non-empty draft translation must carry exactly the English entry's placeholder tokens.
fn verify_placeholder_tokens() -> Result<(), String> {
    for (row_idx, &key) in KEYS.iter().enumerate() {
        let Some(&english) = EN_STRINGS.get(row_idx) else {
            continue;
        };
        let expected = placeholder_tokens(english);
        for (offset, &loc) in LOCALES.get(1..).unwrap_or(&[]).iter().enumerate() {
            let loc_idx = offset + 1;
            let text = translation_at(loc_idx, row_idx).unwrap_or("");
            if text.trim().is_empty() {
                continue;
            }
            let found = placeholder_tokens(text);
            if found != expected {
                return Err(format!("placeholder mismatch for key `{key}` in locale `{loc}`: expected {expected:?}, found {found:?}"));
            }
        }
    }
    Ok(())
}

/// Verify RTL detection, coordinate mirroring, reviewed/draft locale labels, and non-Latin scripts.
pub fn verify_rtl_and_non_latin_scripts() -> Result<(), String> {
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
    for tag in ["en", "en-US"] {
        if is_draft_translation_locale(tag) {
            return Err(format!("expected canonical non-draft locale for `{tag}`"));
        }
    }
    if locale_picker_label("en") != "English (en)" {
        return Err(String::from("unexpected canonical English locale picker label"));
    }
    for &loc in LOCALES.get(1..).unwrap_or(&[]) {
        if !is_draft_translation_locale(loc) {
            return Err(format!("expected fallback translation status for `{loc}`"));
        }
        let expected_label = format!("{} ({loc})", locale_display_name(loc));
        if locale_picker_label(loc) != expected_label {
            return Err(format!("unexpected picker label for `{loc}`: expected `{expected_label}`"));
        }
    }
    verify_non_latin_catalog_keys()
}

fn verify_non_latin_catalog_keys() -> Result<(), String> {
    for key in all_keys() {
        if matches!(key, "form.disclosure.active_label" | "table.xy" | "w5.grid_core.n_col" | "w5.grid_core.x_col" | "w5.grid_core.row_number_header")
        {
            continue;
        }
        if let Some(ru) = try_tr("ru", key)
            && !has_cyrillic(ru)
        {
            return Err(format!("expected Cyrillic in ru:{key}"));
        }
        if let Some(ar) = try_tr("ar", key)
            && !has_arabic(ar)
        {
            return Err(format!("expected Arabic script in ar:{key}"));
        }
        if let Some(he) = try_tr("he", key)
            && !has_hebrew(he)
        {
            return Err(format!("expected Hebrew script in he:{key}"));
        }
    }
    Ok(())
}

fn verify_single_command_entry(command_id: &str, english_label: &str, missing: &mut Vec<String>) -> Result<(), String> {
    match try_tr_command("en", command_id) {
        Some(en) if en == english_label => {
            if command_label("en", command_id, "") != english_label {
                return Err(format!("command_label mismatch for en:{command_id}"));
            }
        }
        other => {
            missing.push(format!("en:{command_id} (expected `{english_label}`, got {other:?})"));
            return Ok(());
        }
    }
    for &locale in LOCALES.get(1..).unwrap_or(&[]) {
        match try_tr_command(locale, command_id) {
            Some(text) if !text.trim().is_empty() => {
                if command_label(locale, command_id, "") != text {
                    return Err(format!("command_label mismatch for {locale}:{command_id}"));
                }
                if translate_command_label(locale, english_label).trim().is_empty() {
                    return Err(format!("empty label translation for `{english_label}` in {locale}"));
                }
            }
            _ => {
                if command_label(locale, command_id, "") != english_label {
                    return Err(format!("command_label fallback mismatch for {locale}:{command_id}"));
                }
            }
        }
    }
    Ok(())
}

/// Verify that every `(command_id, english_label)` pair in `commands` has complete, non-empty
/// translations across all [`LOCALES`] and matches the English catalog entry.
pub fn verify_command_catalog_coverage(commands: &[(&str, &str)]) -> Result<(), String> {
    if commands.is_empty() {
        return Err(String::from("expected non-empty command registry"));
    }
    let mut missing_cmd = Vec::new();
    for &(id, label) in commands {
        verify_single_command_entry(id, label, &mut missing_cmd)?;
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
    if KEYS.is_empty() || EN_STRINGS.len() != KEYS.len() || catalog_len() != all_keys().count() {
        return Err(String::from("i18n catalog length mismatch or empty catalog"));
    }
    let mut seen_keys = std::collections::HashSet::new();
    for key in all_keys() {
        if !seen_keys.insert(key) {
            return Err(format!("duplicate i18n catalog key: {key}"));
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
        let is_draft = is_draft_translation_locale(locale);
        for key in all_keys() {
            let en = try_tr("en", key).ok_or_else(|| format!("missing English translation for en:{key}"))?;
            if is_draft {
                match try_tr(locale, key) {
                    Some(direct) => {
                        if tr(locale, key) != direct {
                            return Err(format!("tr({locale}, {key}) differed from try_tr"));
                        }
                    }
                    None => {
                        if tr(locale, key) != en {
                            return Err(format!("tr({locale}, {key}) did not fall back to en"));
                        }
                    }
                }
            } else {
                let direct = try_tr(locale, key).ok_or_else(|| format!("missing translation for {locale}:{key}"))?;
                if tr(locale, key) != direct {
                    return Err(format!("tr({locale}, {key}) differed from try_tr"));
                }
            }
        }
    }
    Ok(())
}

/// Verify the complete localization catalog, the supplied `commands` translations, regional
/// presets, placeholder tokens, and RTL/non-Latin scripts.
pub fn verify_untranslated_report_for_commands(commands: &[(&str, &str)]) -> Result<String, String> {
    verify_catalog_metadata_and_presets()?;
    verify_command_catalog_coverage(commands)?;
    verify_rtl_and_non_latin_scripts()?;
    verify_placeholder_tokens()?;
    let total_keys = catalog_len();
    let draft_stats: Vec<String> = LOCALES
        .iter()
        .copied()
        .filter(|&loc| is_draft_translation_locale(loc))
        .map(|loc| {
            let translated = all_keys().filter(|k| try_tr(loc, k).is_some()).count();
            format!("{loc} {translated}/{total_keys}")
        })
        .collect();
    Ok(format!(
        "i18n: {} locale(s) registered ({}); en {total_keys}/{total_keys} verified; 0 missing catalog or command keys; draft coverage: {}",
        LOCALES.len(),
        LOCALES.join(", "),
        draft_stats.join(", "),
    ))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod zh_script_tests {
    use super::normalize_locale;

    #[test]
    fn zh_hans_script_takes_precedence_over_hk_mo_tw_regions() {
        assert_eq!(normalize_locale("zh-Hans-HK"), "zh-CN");
        assert_eq!(normalize_locale("zh-Hans-MO"), "zh-CN");
        assert_eq!(normalize_locale("zh-Hans-TW"), "zh-CN");
        assert_eq!(normalize_locale("zh-Hant-CN"), "zh-TW");
        assert_eq!(normalize_locale("zh-HK"), "zh-TW");
        assert_eq!(normalize_locale("zh-MO"), "zh-TW");
        assert_eq!(normalize_locale("zh-TW"), "zh-TW");
    }
}
