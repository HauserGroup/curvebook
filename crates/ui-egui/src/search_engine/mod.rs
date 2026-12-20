//! Unified Search & Auto-Suggest Engine for CurveBook (`Cmd/Ctrl+K` Command Palette & Navigator
//! Quick Jump).
//!
//! Indexes five live sources in a single deterministic, OS-free pass:
//! - Project sheets across all 5 folders (`Data`, `Info`, `Results`, `Graphs`, `Layouts`)
//! - Scientific analyses (all 43 entries in `ANALYSIS_CATALOG`, bilingual English + active-locale)
//! - Built-in nonlinear fit equations (all `curvebook_fit::list_builtin_equations()`, cached via
//!   `OnceLock`, bilingual English + active-locale + parameter names)
//! - DataSheet column headers (capped at top 3 in unfiltered `All` mode when query length >= 2;
//!   unbounded under `#`)
//! - Live Engine + UI commands via `CommandPaletteState` / `filter_palette_commands`

use std::collections::HashSet;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_fit::{EquationCatalogEntry, EquationCategory};
use serde::{Deserialize, Serialize};

use crate::UiApp;
use crate::dialogs_canvas::{ANALYSIS_CATALOG, data_column_title};
use crate::menus::ShortcutRegistry;
use crate::search_match::{WeightedField, match_field, match_multi_field};

pub mod synonyms;
#[cfg(test)]
mod tests;

pub(crate) use synonyms::split_synonym_phrases;
pub use synonyms::{
    analysis_english_aliases, analysis_localized_synonyms, equation_category_synonym_key, equation_english_aliases, equation_family_synonym_keys,
    equation_localized_synonyms,
};

/// Maximum number of recent search selections retained in [`SearchRecents`].
pub const MAX_SEARCH_RECENTS: usize = 8;

/// Maximum number of column hits surfaced in unfiltered [`SearchScopeFilter::All`] mode.
pub const MAX_UNFILTERED_COLUMN_RESULTS: usize = 3;

/// Minimum effective query length (in Unicode scalar values) required before DataSheet columns
/// are surfaced in unfiltered [`SearchScopeFilter::All`] mode.
pub const MIN_UNFILTERED_COLUMN_QUERY_CHARS: usize = 2;

// ============================================================================
// Scope Filter & Prefix Parsing
// ============================================================================

/// Optional leading-prefix scope filter for unified search queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SearchScopeFilter {
    /// Search across sheets, analyses, equations, commands, and (when query len >= 2) columns.
    #[default]
    All,
    /// Prefix `@`: search only project sheets across all 5 folders.
    Sheets,
    /// Prefix `=`: search only scientific analyses and built-in fit equations.
    AnalysesAndEquations,
    /// Prefix `>`: search only Engine and UI commands.
    Commands,
    /// Prefix `#`: search only DataSheet column titles (uncapped).
    Columns,
}

impl SearchScopeFilter {
    /// Leading prefix character activating this scope, or `None` for [`Self::All`].
    #[must_use]
    pub const fn prefix(self) -> Option<char> {
        match self {
            Self::All => None,
            Self::Sheets => Some('@'),
            Self::AnalysesAndEquations => Some('='),
            Self::Commands => Some('>'),
            Self::Columns => Some('#'),
        }
    }

    /// Short human-readable label for scope badges and empty-state hints.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Sheets => "Sheets",
            Self::AnalysesAndEquations => "Analyses & Equations",
            Self::Commands => "Commands",
            Self::Columns => "Columns",
        }
    }
}

/// Parse an optional leading scope prefix (`@`, `=`, `>`, `#`) from `raw`, returning the resolved
/// [`SearchScopeFilter`] and the trimmed effective query string.
#[must_use]
pub fn parse_scoped_query(raw: &str) -> (SearchScopeFilter, &str) {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix('@') {
        (SearchScopeFilter::Sheets, rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('=') {
        (SearchScopeFilter::AnalysesAndEquations, rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('>') {
        (SearchScopeFilter::Commands, rest.trim())
    } else if let Some(rest) = trimmed.strip_prefix('#') {
        (SearchScopeFilter::Columns, rest.trim())
    } else {
        (SearchScopeFilter::All, trimmed.trim_end())
    }
}

// ============================================================================
// Unicode-Safe Fuzzy Matching With Byte Spans
// ============================================================================

/// Case-insensitive, diacritic- and typo-tolerant fuzzy match returning
/// `(relevance_score, highlight_byte_spans)` into `haystack`.
///
/// Delegates to [`crate::search_match::match_field`] (`frizbee`-backed Smith-Waterman with
/// deterministic tier bonuses: exact > prefix > word-boundary > substring > fuzzy > typo).
///
/// Every returned [`Range<usize>`] is guaranteed to lie on valid UTF-8 character boundaries within
/// `haystack`.
#[must_use]
pub fn fuzzy_match_with_spans(needle: &str, haystack: &str) -> Option<(i32, Vec<Range<usize>>)> {
    match_field(needle, haystack)
}

// ============================================================================
// Unified Search Result Types & Recents Ring Buffer
// ============================================================================

/// Result category in the unified search surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UnifiedSearchKind {
    Recent,
    Sheet,
    Analysis,
    Equation,
    Column,
    Command,
}

impl UnifiedSearchKind {
    /// All six unified search result kinds in canonical priority order.
    pub const ALL: [Self; 6] = [Self::Recent, Self::Sheet, Self::Analysis, Self::Equation, Self::Column, Self::Command];

    /// Deterministic tie-break priority when two results have equal relevance scores.
    #[must_use]
    pub const fn priority(self) -> u8 {
        match self {
            Self::Recent => 0,
            Self::Sheet => 1,
            Self::Analysis => 2,
            Self::Equation => 3,
            Self::Column => 4,
            Self::Command => 5,
        }
    }

    /// Short English display badge for this result kind.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Recent => "Recent",
            Self::Sheet => "Sheet",
            Self::Analysis => "Analysis",
            Self::Equation => "Equation",
            Self::Column => "Column",
            Self::Command => "Command",
        }
    }

    /// Concise localized kind badge for Rail 1 of the Command Palette (`R36.6`).
    #[must_use]
    pub fn localized_badge(self, locale: &str) -> &'static str {
        let key = match self {
            Self::Recent => "palette.badge.recent",
            Self::Sheet => "palette.badge.sheet",
            Self::Analysis => "palette.badge.analysis",
            Self::Equation => "palette.badge.equation",
            Self::Column => "palette.badge.column",
            Self::Command => "palette.badge.command",
        };
        crate::i18n::tr(locale, key)
    }
}

/// Playful AoE2-inspired in-app search easter egg codes (ephemeral UI-only; never mutates project data).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SearchEasterEgg {
    ConferencePizza,
    GrantFunding,
    LogTransformedAxes,
    DegreesOfFreedom,
}

impl SearchEasterEgg {
    /// Match an exact (case-insensitive, trimmed) classic chat code.
    #[must_use]
    pub fn from_exact_query(raw: &str) -> Option<Self> {
        let lower = raw.trim().to_ascii_lowercase();
        match lower.as_str() {
            "cheese steak jimmy's" | "cheese steak jimmys" => Some(Self::ConferencePizza),
            "robin hood" => Some(Self::GrantFunding),
            "lumberjack" => Some(Self::LogTransformedAxes),
            "rock on" => Some(Self::DegreesOfFreedom),
            _ => None,
        }
    }

    /// Toast message displayed when this code is activated.
    #[must_use]
    pub const fn toast_message(self) -> &'static str {
        match self {
            Self::ConferencePizza => "+1000 conference pizza",
            Self::GrantFunding => "+1000 grant funding",
            Self::LogTransformedAxes => "+1000 log-transformed axes",
            Self::DegreesOfFreedom => "+1000 degrees of freedom",
        }
    }
}

/// Typed dispatch payload executed when the user activates a [`UnifiedSearchItem`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UnifiedSearchAction {
    ActivateSheet(SheetId),
    JumpToColumn { sheet_id: SheetId, col: usize },
    OpenAnalysis { catalog_id: &'static str },
    OpenEquation { equation_id: String },
    RunCommand { command_id: String, is_ui_command: bool },
    EasterEgg(SearchEasterEgg),
}

impl UnifiedSearchAction {
    /// Stable deduplication key identifying this action across recents and live query hits.
    #[must_use]
    pub fn action_key(&self) -> String {
        match self {
            Self::ActivateSheet(id) => format!("sheet:{}", id.as_str()),
            Self::JumpToColumn { sheet_id, col } => format!("col:{}:{col}", sheet_id.as_str()),
            Self::OpenAnalysis { catalog_id } => format!("analysis:{catalog_id}"),
            Self::OpenEquation { equation_id } => format!("equation:{equation_id}"),
            Self::RunCommand { command_id, is_ui_command } => format!("cmd:{is_ui_command}:{command_id}"),
            Self::EasterEgg(egg) => format!("easter_egg:{egg:?}"),
        }
    }
}

/// Memoizes [`query_unified`] across frames (`CB-1005`); shared by the toolbar search and the
/// `Cmd/Ctrl+K` palette.
///
/// Keyed by `(query, max_rows, mutation_seq, active sheet, locale, shortcut bindings, recents)`;
/// any change recomputes. Shortcut bindings are part of the key because applying Preferences
/// rebinds shortcuts without a document mutation, and every row shows its shortcut (`CB-1155`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnifiedQueryCache {
    key: Option<UnifiedQueryKey>,
    items: Arc<Vec<UnifiedSearchItem>>,
    /// Number of times the underlying [`query_unified`] ran (observability for tests).
    pub(crate) computations: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UnifiedQueryKey {
    query: String,
    max_rows: usize,
    mutation_seq: u64,
    active_sheet: Option<SheetId>,
    locale: String,
    shortcuts: ShortcutRegistry,
    recents: SearchRecents,
    has_pending_studio_edit: bool,
    undo_depth: usize,
    redo_depth: usize,
}

impl UnifiedQueryCache {
    /// Return cached results when the key is unchanged, otherwise run [`query_unified`] and cache it.
    pub fn query(&mut self, app: &UiApp, raw_query: &str, max_rows: usize, recents: &SearchRecents) -> Arc<Vec<UnifiedSearchItem>> {
        let doc = app.document();
        let active_sheet = doc.active_sheet_id.as_ref();
        let has_pending_studio_edit = app.egui_views.trailing_studio.has_effective_pending_edit(doc);
        let undo_depth = app.session().undo_depth();
        let redo_depth = app.session().redo_depth();
        let fresh = self.key.as_ref().is_some_and(|k| {
            k.max_rows == max_rows
                && k.mutation_seq == app.mutation_seq()
                && k.query == raw_query
                && k.active_sheet.as_ref() == active_sheet
                && k.locale == app.locale
                && k.shortcuts == app.shortcuts
                && k.recents == *recents
                && k.has_pending_studio_edit == has_pending_studio_edit
                && k.undo_depth == undo_depth
                && k.redo_depth == redo_depth
        });
        if !fresh {
            self.items = Arc::new(query_unified(app, raw_query, max_rows, recents));
            self.computations += 1;
            self.key = Some(UnifiedQueryKey {
                query: raw_query.to_owned(),
                max_rows,
                mutation_seq: app.mutation_seq(),
                active_sheet: active_sheet.cloned(),
                locale: app.locale.clone(),
                shortcuts: app.shortcuts.clone(),
                recents: recents.clone(),
                has_pending_studio_edit,
                undo_depth,
                redo_depth,
            });
        }
        Arc::clone(&self.items)
    }
}

/// Single ranked search result returned by [`query_unified`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedSearchItem {
    pub kind: UnifiedSearchKind,
    pub title: String,
    pub subtitle: String,
    pub category_badge: String,
    pub shortcut: String,
    pub match_spans: Vec<Range<usize>>,
    pub enabled: bool,
    pub score: i32,
    pub action: UnifiedSearchAction,
    pub completion_text: String,
}

/// Persisted-in-memory recent search selection stored inside [`SearchRecents`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentSearchEntry {
    pub title: String,
    pub subtitle: String,
    pub category_badge: String,
    pub shortcut: String,
    pub action: UnifiedSearchAction,
    pub completion_text: String,
    pub original_kind: UnifiedSearchKind,
}

/// Fixed-capacity (`MAX_SEARCH_RECENTS = 8`), deduplicated, most-recent-first ring buffer of
/// recently activated search items.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchRecents {
    entries: Vec<RecentSearchEntry>,
}

impl SearchRecents {
    /// Create an empty recents buffer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an activated search item at the front of the buffer, deduplicating by action key
    /// and evicting the oldest entry past [`MAX_SEARCH_RECENTS`].
    pub fn record(&mut self, item: &UnifiedSearchItem) {
        let key = item.action.action_key();
        self.entries.retain(|existing| existing.action.action_key() != key);
        self.entries.insert(
            0,
            RecentSearchEntry {
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                category_badge: item.category_badge.clone(),
                shortcut: item.shortcut.clone(),
                action: item.action.clone(),
                completion_text: item.completion_text.clone(),
                original_kind: item.kind,
            },
        );
        self.entries.truncate(MAX_SEARCH_RECENTS);
    }

    /// Borrow all recorded recents in most-recent-first order.
    #[must_use]
    pub fn items(&self) -> &[RecentSearchEntry] {
        &self.entries
    }

    /// Number of stored recent entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no recent entries have been recorded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Remove all recorded entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

// ============================================================================
// Unified Query Engine
// ============================================================================

/// Query across sheets, scientific analyses, built-in equations, DataSheet columns, and live
/// Engine/UI commands.
///
/// - When `raw_query` has an empty effective query under [`SearchScopeFilter::All`], returns valid
///   [`SearchRecents`] first, followed by top default sheets and commands.
/// - Respects scope prefixes (`@` Sheets, `=` Analyses & Equations, `>` Commands, `#` Columns).
/// - Under [`SearchScopeFilter::All`], includes up to [`MAX_UNFILTERED_COLUMN_RESULTS`] (`3`)
///   column matches once the effective query length is at least
///   [`MIN_UNFILTERED_COLUMN_QUERY_CHARS`] (`2`). Under `#`, all matching columns are included.
/// - Results are deterministically sorted by `(score desc, kind priority, title asc)`.
#[must_use]
pub fn query_unified(app: &UiApp, raw_query: &str, max_rows: usize, recents: &SearchRecents) -> Vec<UnifiedSearchItem> {
    if max_rows == 0 {
        return Vec::new();
    }
    let (scope, query) = parse_scoped_query(raw_query);

    if query.is_empty() && scope == SearchScopeFilter::All {
        return query_empty_default(app, max_rows, recents);
    }

    let mut results = Vec::new();
    match scope {
        SearchScopeFilter::All => {
            if let Some(egg) = SearchEasterEgg::from_exact_query(query) {
                let msg = egg.toast_message();
                results.push(UnifiedSearchItem {
                    kind: UnifiedSearchKind::Command,
                    title: String::from(msg),
                    subtitle: String::from("Tribute accepted"),
                    category_badge: String::from("Tribute"),
                    shortcut: String::new(),
                    match_spans: Vec::new(),
                    enabled: true,
                    score: 20_000,
                    action: UnifiedSearchAction::EasterEgg(egg),
                    completion_text: String::from(msg),
                });
            }
            index_sheets(app.document(), &app.locale, query, &mut results);
            index_analyses(app.document(), &app.locale, query, &mut results);
            index_equations(app.document(), &app.locale, query, &mut results);
            if query.chars().count() >= MIN_UNFILTERED_COLUMN_QUERY_CHARS {
                let mut col_hits = Vec::new();
                index_columns(app.document(), &app.locale, query, &mut col_hits);
                sort_items(&mut col_hits);
                col_hits.truncate(MAX_UNFILTERED_COLUMN_RESULTS);
                results.extend(col_hits);
            }
            index_commands(app, query, &mut results);
        }
        SearchScopeFilter::Sheets => index_sheets(app.document(), &app.locale, query, &mut results),
        SearchScopeFilter::AnalysesAndEquations => {
            index_analyses(app.document(), &app.locale, query, &mut results);
            index_equations(app.document(), &app.locale, query, &mut results);
        }
        SearchScopeFilter::Commands => index_commands(app, query, &mut results),
        SearchScopeFilter::Columns => index_columns(app.document(), &app.locale, query, &mut results),
    }

    sort_items(&mut results);
    results.truncate(max_rows);
    results
}

fn query_empty_default(app: &UiApp, max_rows: usize, recents: &SearchRecents) -> Vec<UnifiedSearchItem> {
    let doc = app.document();
    let mut out = Vec::with_capacity(max_rows);
    let mut seen_keys = HashSet::new();
    let mut default_commands: Option<Vec<UnifiedSearchItem>> = None;
    let has_recent_command = recents.items().iter().any(|e| matches!(e.action, UnifiedSearchAction::RunCommand { .. }));
    if has_recent_command {
        let mut cmds = Vec::new();
        index_commands(app, "", &mut cmds);
        default_commands = Some(cmds);
    }

    for (idx, entry) in recents.items().iter().enumerate() {
        if out.len() >= max_rows {
            break;
        }
        if !recent_action_is_valid(doc, &entry.action) {
            continue;
        }
        let key = entry.action.action_key();
        if !seen_keys.insert(key) {
            continue;
        }
        let offset = i32::try_from(idx).unwrap_or(0);
        let (title, subtitle, shortcut, completion_text) = resolve_live_recent_fields(app, entry, default_commands.as_deref().unwrap_or(&[]));
        out.push(UnifiedSearchItem {
            kind: UnifiedSearchKind::Recent,
            title,
            subtitle,
            category_badge: UnifiedSearchKind::Recent.localized_badge(&app.locale).to_owned(),
            shortcut,
            match_spans: Vec::new(),
            enabled: recent_action_is_enabled(app, &entry.action),
            score: 20_000_i32.saturating_sub(offset),
            action: entry.action.clone(),
            completion_text,
        });
    }

    if out.len() < max_rows {
        let cmds = default_commands.unwrap_or_else(|| {
            let mut v = Vec::new();
            index_commands(app, "", &mut v);
            v
        });
        for item in cmds {
            if out.len() >= max_rows {
                break;
            }
            if item.enabled && seen_keys.insert(item.action.action_key()) {
                out.push(item);
            }
        }
    }

    if out.len() < max_rows {
        let mut default_sheets = Vec::new();
        index_sheets(doc, &app.locale, "", &mut default_sheets);
        for item in default_sheets {
            if out.len() >= max_rows {
                break;
            }
            if seen_keys.insert(item.action.action_key()) {
                out.push(item);
            }
        }
    }

    out.truncate(max_rows);
    out
}

fn live_sheet_title_and_subtitle(doc: &ProjectDocument, locale: &str, sheet_id: &SheetId) -> Option<(String, String)> {
    if let Some(sheet) = doc.data_sheet(sheet_id) {
        let data_sec = crate::i18n::tr(locale, "menu.data");
        let kind_lbl = crate::i18n::table_kind_label(locale, sheet.kind());
        let subtitle = crate::i18n::tr(locale, "palette.sheet.data_rows")
            .replace("{section}", data_sec)
            .replace("{kind}", kind_lbl)
            .replace("{n}", &sheet.archetype.row_count().to_string());
        return Some((sheet.title.clone(), subtitle));
    }
    if let Some(sheet) = doc.info_sheet(sheet_id) {
        let info_sec = crate::i18n::tr(locale, "nav.info");
        let subtitle =
            crate::i18n::tr(locale, "palette.sheet.info_constants").replace("{section}", info_sec).replace("{n}", &sheet.constants.len().to_string());
        return Some((sheet.title.clone(), subtitle));
    }
    if let Some(sheet) = doc.result_sheet(sheet_id) {
        let res_sec = crate::i18n::tr(locale, "nav.results");
        let subtitle =
            crate::i18n::tr(locale, "palette.sheet.results_tabs").replace("{section}", res_sec).replace("{n}", &sheet.tabs.len().to_string());
        return Some((sheet.title().to_owned(), subtitle));
    }
    if let Some(sheet) = doc.graph_sheet(sheet_id) {
        let graph_sec = crate::i18n::tr(locale, "nav.graphs");
        let subtitle = if sheet.initialized {
            crate::i18n::tr(locale, "palette.sheet.graph_series").replace("{section}", graph_sec).replace("{n}", &sheet.spec.series.len().to_string())
        } else {
            crate::i18n::tr(locale, "palette.sheet.graph_uninit").replace("{section}", graph_sec)
        };
        return Some((sheet.title.clone(), subtitle));
    }
    if let Some(sheet) = doc.layout_sheet(sheet_id) {
        let layout_sec = crate::i18n::tr(locale, "nav.layouts");
        let subtitle = crate::i18n::tr(locale, "palette.sheet.layout_items")
            .replace("{section}", layout_sec)
            .replace("{n}", &sheet.spec.items.len().to_string());
        return Some((sheet.title.clone(), subtitle));
    }
    None
}

fn resolve_live_recent_fields(app: &UiApp, entry: &RecentSearchEntry, live_commands: &[UnifiedSearchItem]) -> (String, String, String, String) {
    let doc = app.document();
    let locale = app.locale.as_str();
    match &entry.action {
        UnifiedSearchAction::ActivateSheet(id) => {
            if let Some((title, subtitle)) = live_sheet_title_and_subtitle(doc, locale, id) {
                return (title.clone(), subtitle, String::new(), title);
            }
        }
        UnifiedSearchAction::JumpToColumn { sheet_id, col } => {
            if let Some(sheet) = doc.data_sheet(sheet_id)
                && *col < sheet.archetype.column_count()
            {
                let raw_title = data_column_title(sheet, *col).unwrap_or("");
                let col_letter = curvebook_doc::default_column_label(*col);
                let title = if raw_title.trim().is_empty() {
                    crate::i18n::tr(locale, "palette.col.title").replace("{col}", &col_letter)
                } else {
                    raw_title.to_owned()
                };
                let subtitle = crate::i18n::tr(locale, "palette.col.subtitle").replace("{sheet}", &sheet.title).replace("{col}", &col_letter);
                return (title.clone(), subtitle, String::new(), title);
            }
        }
        UnifiedSearchAction::OpenAnalysis { catalog_id } => {
            if let Some(spec) = ANALYSIS_CATALOG.iter().find(|e| e.id == *catalog_id) {
                let loc_cat = crate::i18n::analysis_category_label(locale, spec.category());
                let loc_title = crate::i18n::analysis_title(locale, spec.id, spec.label);
                let loc_summary = crate::i18n::analysis_summary(locale, spec.id, spec.summary);
                return (loc_title.to_owned(), format!("{loc_cat} · {loc_summary}"), String::new(), loc_title.to_owned());
            }
        }
        UnifiedSearchAction::OpenEquation { equation_id } => {
            if let Some(eq) = cached_builtin_equations().iter().find(|e| e.id == *equation_id) {
                return (eq.name.clone(), format_equation_subtitle(locale, eq), String::new(), eq.name.clone());
            }
        }
        UnifiedSearchAction::RunCommand { command_id, is_ui_command } => {
            if let Some(live) =
                live_commands.iter().find(|item| matches!(&item.action, UnifiedSearchAction::RunCommand { command_id: id, .. } if id == command_id))
            {
                return (live.title.clone(), live.subtitle.clone(), live.shortcut.clone(), live.completion_text.clone());
            }
            let title = crate::i18n::command_label(locale, command_id, &entry.title).to_owned();
            let subtitle = if *is_ui_command {
                crate::menus::UI_COMMANDS
                    .iter()
                    .find(|spec| spec.id == command_id.as_str())
                    .map_or_else(|| entry.subtitle.clone(), |spec| crate::i18n::command_summary(locale, spec.id, spec.summary).to_owned())
            } else if let Some(spec) = curvebook_engine::cmd::registry().get(command_id.as_str()) {
                let loc_prefix = localize_menu_path_prefix(locale, spec.menu_path);
                let loc_summary = crate::i18n::command_summary(locale, spec.id, spec.summary);
                format_command_subtitle(&loc_prefix, loc_summary)
            } else {
                entry.subtitle.clone()
            };
            let shortcut = app.shortcuts.active_combo(command_id).unwrap_or("").to_owned();
            return (title.clone(), subtitle, shortcut, title);
        }
        UnifiedSearchAction::EasterEgg(_) => {}
    }
    (entry.title.clone(), entry.subtitle.clone(), entry.shortcut.clone(), entry.completion_text.clone())
}

fn recent_action_is_valid(doc: &ProjectDocument, action: &UnifiedSearchAction) -> bool {
    match action {
        UnifiedSearchAction::ActivateSheet(id) => doc.sheet_section(id).is_some(),
        UnifiedSearchAction::JumpToColumn { sheet_id, col } => doc.data_sheet(sheet_id).is_some_and(|ds| *col < ds.archetype.column_count()),
        UnifiedSearchAction::OpenAnalysis { .. } | UnifiedSearchAction::OpenEquation { .. } | UnifiedSearchAction::RunCommand { .. } => true,
        UnifiedSearchAction::EasterEgg(_) => false,
    }
}

fn recent_action_is_enabled(app: &UiApp, action: &UnifiedSearchAction) -> bool {
    let doc = app.document();
    match action {
        UnifiedSearchAction::ActivateSheet(id) => doc.sheet_section(id).is_some(),
        UnifiedSearchAction::JumpToColumn { sheet_id, col } => doc.data_sheet(sheet_id).is_some_and(|ds| *col < ds.archetype.column_count()),
        UnifiedSearchAction::OpenAnalysis { catalog_id } => *catalog_id == "transform.simulate" || !doc.data_sheets.is_empty(),
        UnifiedSearchAction::OpenEquation { .. } => !doc.data_sheets.is_empty(),
        UnifiedSearchAction::EasterEgg(_) => true,
        UnifiedSearchAction::RunCommand { command_id, is_ui_command } => {
            if *is_ui_command {
                crate::menus::ui_command_enabled_for_doc(doc, command_id)
            } else if command_id == "edit.undo" {
                app.session().undo_depth() > 0 || app.egui_views.trailing_studio.has_effective_pending_edit(doc)
            } else if command_id == "edit.redo" {
                !app.egui_views.trailing_studio.has_effective_pending_edit(doc) && app.session().redo_depth() > 0
            } else if let Some(spec) = curvebook_engine::cmd::registry().get(command_id.as_str()) {
                (spec.enabled)(app.session()) && crate::menus::tooltips::engine_command_ui_enabled(doc, command_id)
            } else {
                crate::menus::ui_command_enabled_for_doc(doc, command_id)
            }
        }
    }
}

fn sort_items(items: &mut [UnifiedSearchItem]) {
    items.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.kind.priority().cmp(&b.kind.priority()))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.subtitle.cmp(&b.subtitle))
    });
}

// ============================================================================
// Domain Indexers
// ============================================================================

fn index_sheets(doc: &ProjectDocument, locale: &str, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let sheet_badge = UnifiedSearchKind::Sheet.localized_badge(locale);
    let data_sec = crate::i18n::tr(locale, "menu.data");
    let info_sec = crate::i18n::tr(locale, "nav.info");
    let res_sec = crate::i18n::tr(locale, "nav.results");
    let graph_sec = crate::i18n::tr(locale, "nav.graphs");
    let layout_sec = crate::i18n::tr(locale, "nav.layouts");

    for sheet in &doc.data_sheets {
        let kind_lbl = crate::i18n::table_kind_label(locale, sheet.kind());
        let subtitle = crate::i18n::tr(locale, "palette.sheet.data_rows")
            .replace("{section}", data_sec)
            .replace("{kind}", kind_lbl)
            .replace("{n}", &sheet.archetype.row_count().to_string());
        push_sheet_candidate(query, &sheet.title, subtitle, sheet_badge, sheet.id.clone(), out);
    }
    for sheet in &doc.info_sheets {
        let subtitle =
            crate::i18n::tr(locale, "palette.sheet.info_constants").replace("{section}", info_sec).replace("{n}", &sheet.constants.len().to_string());
        push_sheet_candidate(query, &sheet.title, subtitle, sheet_badge, sheet.id.clone(), out);
    }
    for sheet in &doc.result_sheets {
        let subtitle =
            crate::i18n::tr(locale, "palette.sheet.results_tabs").replace("{section}", res_sec).replace("{n}", &sheet.tabs.len().to_string());
        push_sheet_candidate(query, sheet.title(), subtitle, sheet_badge, sheet.id.clone(), out);
    }
    for sheet in &doc.graph_sheets {
        let subtitle = if sheet.initialized {
            crate::i18n::tr(locale, "palette.sheet.graph_series").replace("{section}", graph_sec).replace("{n}", &sheet.spec.series.len().to_string())
        } else {
            crate::i18n::tr(locale, "palette.sheet.graph_uninit").replace("{section}", graph_sec)
        };
        push_sheet_candidate(query, &sheet.title, subtitle, sheet_badge, sheet.id.clone(), out);
    }
    for sheet in &doc.layout_sheets {
        let subtitle = crate::i18n::tr(locale, "palette.sheet.layout_items")
            .replace("{section}", layout_sec)
            .replace("{n}", &sheet.spec.items.len().to_string());
        push_sheet_candidate(query, &sheet.title, subtitle, sheet_badge, sheet.id.clone(), out);
    }
}

fn push_sheet_candidate(query: &str, title: &str, subtitle: String, badge: &'static str, sheet_id: SheetId, out: &mut Vec<UnifiedSearchItem>) {
    let (score, match_spans) = if query.is_empty() {
        (0, Vec::new())
    } else {
        let fields = [WeightedField::primary(title, 40), WeightedField::secondary(&subtitle, -200)];
        let Some(hit) = match_multi_field(query, &fields) else {
            return;
        };
        hit
    };

    out.push(UnifiedSearchItem {
        kind: UnifiedSearchKind::Sheet,
        title: title.to_owned(),
        subtitle,
        category_badge: badge.to_owned(),
        shortcut: String::new(),
        match_spans,
        enabled: true,
        score,
        action: UnifiedSearchAction::ActivateSheet(sheet_id),
        completion_text: title.to_owned(),
    });
}

fn index_analyses(doc: &ProjectDocument, locale: &str, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let has_data = !doc.data_sheets.is_empty();
    let active_table_kind = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).map(curvebook_doc::DataSheet::kind);
    let non_english = crate::i18n::normalize_locale(locale) != "en";
    let kind_badge = UnifiedSearchKind::Analysis.localized_badge(locale);

    for entry in ANALYSIS_CATALOG {
        let en_cat = entry.category().label();
        let loc_cat = crate::i18n::analysis_category_label(locale, entry.category());
        let loc_title = crate::i18n::analysis_title(locale, entry.id, entry.label);
        let loc_summary = crate::i18n::analysis_summary(locale, entry.id, entry.summary);
        let (mut score, match_spans) = if query.is_empty() {
            (0, Vec::new())
        } else {
            let en_aliases = synonyms::analysis_english_aliases(entry.id);
            let loc_synonyms = synonyms::analysis_localized_synonyms(locale, entry.id);
            let en_synonyms = if non_english { synonyms::analysis_localized_synonyms("en", entry.id) } else { Vec::new() };
            let mut fields = Vec::with_capacity(8 + en_aliases.len() + loc_synonyms.len() + en_synonyms.len());
            fields.push(WeightedField::primary(loc_title, 30));
            if loc_title != entry.label {
                fields.push(WeightedField::secondary(entry.label, 30));
            }
            fields.push(WeightedField::secondary(entry.id, 10));
            fields.push(WeightedField::secondary(entry.keywords, 0));
            fields.push(WeightedField::secondary(loc_cat, -50));
            if loc_cat != en_cat {
                fields.push(WeightedField::secondary(en_cat, -50));
            }
            fields.push(WeightedField::secondary(loc_summary, -100));
            if loc_summary != entry.summary {
                fields.push(WeightedField::secondary(entry.summary, -100));
            }
            for &alias in en_aliases {
                fields.push(WeightedField::secondary(alias, 15));
            }
            for syn in loc_synonyms {
                fields.push(WeightedField::secondary(syn, 20));
            }
            for syn in en_synonyms {
                fields.push(WeightedField::secondary(syn, 10));
            }
            let Some(hit) = match_multi_field(query, &fields) else {
                continue;
            };
            hit
        };

        if !query.is_empty() && active_table_kind.is_some_and(|tk| entry.is_compatible_with(tk)) {
            score = score.saturating_add(150);
        }

        out.push(UnifiedSearchItem {
            kind: UnifiedSearchKind::Analysis,
            title: loc_title.to_owned(),
            subtitle: format!("{loc_cat} · {loc_summary}"),
            category_badge: kind_badge.to_owned(),
            shortcut: String::new(),
            match_spans,
            enabled: has_data || entry.id == "transform.simulate",
            score,
            action: UnifiedSearchAction::OpenAnalysis { catalog_id: entry.id },
            completion_text: loc_title.to_owned(),
        });
    }
}

fn cached_builtin_equations() -> &'static [EquationCatalogEntry] {
    static EQUATIONS: OnceLock<Vec<EquationCatalogEntry>> = OnceLock::new();
    EQUATIONS.get_or_init(curvebook_fit::list_builtin_equations)
}

const fn equation_category_label(category: EquationCategory) -> &'static str {
    match category {
        EquationCategory::DoseResponseStimulation => "Dose-Response (Stimulation)",
        EquationCategory::DoseResponseInhibition => "Dose-Response (Inhibition)",
        EquationCategory::ReceptorBinding => "Receptor Binding",
        EquationCategory::EnzymeKinetics => "Enzyme Kinetics",
        EquationCategory::Exponential => "Exponential",
        EquationCategory::Polynomial => "Polynomial",
        EquationCategory::Gaussian => "Gaussian",
        EquationCategory::SineWave => "Sine Wave",
        EquationCategory::Growth => "Growth",
        EquationCategory::Peak => "Peak",
        EquationCategory::StandardCurve => "Standard Curve",
        EquationCategory::Radiobiology => "Radiobiology",
        EquationCategory::NistBenchmark => "NIST Benchmark",
        EquationCategory::UserDefined => "User Defined",
    }
}

/// Resolve the localized display label for an [`EquationCategory`] via `catalog.tsv`.
#[must_use]
pub fn localized_equation_category_label(locale: &str, category: EquationCategory) -> &'static str {
    let key = match category {
        EquationCategory::DoseResponseStimulation => "eq.cat.dose_response_stimulation",
        EquationCategory::DoseResponseInhibition => "eq.cat.dose_response_inhibition",
        EquationCategory::ReceptorBinding => "eq.cat.receptor_binding",
        EquationCategory::EnzymeKinetics => "eq.cat.enzyme_kinetics",
        EquationCategory::Exponential => "eq.cat.exponential",
        EquationCategory::Polynomial => "eq.cat.polynomial",
        EquationCategory::Gaussian => "eq.cat.gaussian",
        EquationCategory::SineWave => "eq.cat.sine_wave",
        EquationCategory::Growth => "eq.cat.growth",
        EquationCategory::Peak => "eq.cat.peak",
        EquationCategory::StandardCurve => "eq.cat.standard_curve",
        EquationCategory::Radiobiology => "eq.cat.radiobiology",
        EquationCategory::NistBenchmark => "eq.cat.nist_benchmark",
        EquationCategory::UserDefined => "eq.cat.user_defined",
    };
    crate::i18n::tr_or_fallback(locale, key, equation_category_label(category))
}

/// Format a human-readable equation subtitle (`<Category> · <Param1, Param2, ...>`) without exposing
/// raw `snake_case` internal equation identifiers.
#[must_use]
pub(crate) fn format_equation_subtitle(locale: &str, eq: &EquationCatalogEntry) -> String {
    let cat_label = localized_equation_category_label(locale, eq.category);
    if eq.param_names.is_empty() {
        return cat_label.to_owned();
    }
    let params: Vec<String> = eq.param_names.iter().map(|p| p.replace('_', " ")).collect();
    format!("{cat_label} · {}", params.join(", "))
}

fn index_equations(doc: &ProjectDocument, locale: &str, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let has_data = !doc.data_sheets.is_empty();
    let non_english = crate::i18n::normalize_locale(locale) != "en";
    let kind_badge = UnifiedSearchKind::Equation.localized_badge(locale);

    for eq in cached_builtin_equations() {
        let en_cat = equation_category_label(eq.category);
        let loc_cat = localized_equation_category_label(locale, eq.category);
        let (score, match_spans) = if query.is_empty() {
            (0, Vec::new())
        } else {
            let specific_aliases = synonyms::equation_specific_english_aliases(&eq.id);
            let cat_aliases = synonyms::equation_category_english_aliases(eq.category);
            let (loc_fam, loc_cat_syns) = synonyms::equation_localized_synonyms(locale, &eq.id, eq.category);
            let (en_fam, en_cat_syns) =
                if non_english { synonyms::equation_localized_synonyms("en", &eq.id, eq.category) } else { (Vec::new(), Vec::new()) };
            let mut fields = Vec::with_capacity(
                4 + eq.param_names.len()
                    + specific_aliases.len()
                    + cat_aliases.len()
                    + loc_fam.len()
                    + loc_cat_syns.len()
                    + en_fam.len()
                    + en_cat_syns.len(),
            );
            fields.push(WeightedField::primary(&eq.name, 30));
            fields.push(WeightedField::secondary(&eq.id, 15));
            fields.push(WeightedField::secondary(loc_cat, -50));
            if loc_cat != en_cat {
                fields.push(WeightedField::secondary(en_cat, -50));
            }
            for param in &eq.param_names {
                fields.push(WeightedField::secondary(param, 10));
            }
            for alias in specific_aliases {
                fields.push(WeightedField::secondary(alias, 20));
            }
            for &alias in cat_aliases {
                fields.push(WeightedField::secondary(alias, -10));
            }
            for syn in loc_fam {
                fields.push(WeightedField::secondary(syn, 20));
            }
            for syn in loc_cat_syns {
                fields.push(WeightedField::secondary(syn, 0));
            }
            for syn in en_fam {
                fields.push(WeightedField::secondary(syn, 10));
            }
            for syn in en_cat_syns {
                fields.push(WeightedField::secondary(syn, -15));
            }
            let Some(hit) = match_multi_field(query, &fields) else {
                continue;
            };
            hit
        };

        out.push(UnifiedSearchItem {
            kind: UnifiedSearchKind::Equation,
            title: eq.name.clone(),
            subtitle: format_equation_subtitle(locale, eq),
            category_badge: kind_badge.to_owned(),
            shortcut: String::new(),
            match_spans,
            enabled: has_data,
            score,
            action: UnifiedSearchAction::OpenEquation { equation_id: eq.id.clone() },
            completion_text: eq.name.clone(),
        });
    }
}

fn index_columns(doc: &ProjectDocument, locale: &str, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let col_badge = UnifiedSearchKind::Column.localized_badge(locale);
    for sheet in &doc.data_sheets {
        let col_count = sheet.archetype.column_count();
        for col in 0..col_count {
            let raw_title = data_column_title(sheet, col).unwrap_or("");
            let col_letter = curvebook_doc::default_column_label(col);
            let title = if raw_title.trim().is_empty() {
                crate::i18n::tr(locale, "palette.col.title").replace("{col}", &col_letter)
            } else {
                raw_title.to_owned()
            };
            let subtitle = crate::i18n::tr(locale, "palette.col.subtitle").replace("{sheet}", &sheet.title).replace("{col}", &col_letter);

            let (score, match_spans) = if query.is_empty() {
                (0, Vec::new())
            } else {
                let fields =
                    [WeightedField::primary(&title, 20), WeightedField::secondary(&col_letter, -100), WeightedField::secondary(&sheet.title, -250)];
                let Some(hit) = match_multi_field(query, &fields) else {
                    continue;
                };
                hit
            };

            out.push(UnifiedSearchItem {
                kind: UnifiedSearchKind::Column,
                title: title.clone(),
                subtitle,
                category_badge: col_badge.to_owned(),
                shortcut: String::new(),
                match_spans,
                enabled: true,
                score,
                action: UnifiedSearchAction::JumpToColumn { sheet_id: sheet.id.clone(), col },
                completion_text: title,
            });
        }
    }
}

fn localize_menu_segment(locale: &str, segment: &str) -> &'static str {
    match segment.trim() {
        "File" => crate::i18n::tr(locale, "menu.file"),
        "Edit" => crate::i18n::tr(locale, "menu.edit"),
        "View" => crate::i18n::tr(locale, "menu.view"),
        "Insert" => crate::i18n::tr(locale, "menu.insert"),
        "Analyze" => crate::i18n::tr(locale, "menu.analyze"),
        "Change" => crate::i18n::tr(locale, "menu.change"),
        "Arrange" => crate::i18n::tr(locale, "menu.arrange"),
        "Family" => crate::i18n::tr(locale, "menu.family"),
        "Window" => crate::i18n::tr(locale, "menu.window"),
        "Help" => crate::i18n::tr(locale, "menu.help"),
        "Export" => crate::i18n::tr(locale, "menu.file.export"),
        "Import" => crate::i18n::tr(locale, "menu.file.import"),
        "Checkpoints" => crate::i18n::tr(locale, "menu.file.checkpoints"),
        "Exclusions" => crate::i18n::tr(locale, "menu.edit.exclusions"),
        "Paste Special" => crate::i18n::tr(locale, "menu.edit.paste_special"),
        "Settings" => crate::i18n::tr(locale, "menu.edit.settings").trim_end_matches('\u{2026}'),
        "Sort Rows" => crate::i18n::tr(locale, "menu.data.sort_rows"),
        "Zoom" => crate::i18n::tr(locale, "menu.view.zoom"),
        "Insert Object" => crate::i18n::tr(locale, "menu.insert.object"),
        "Order" => crate::i18n::tr(locale, "menu.arrange.order"),
        "Sheet" => crate::i18n::tr(locale, "palette.badge.sheet"),
        "Tools" => crate::i18n::tr(locale, "palette.menu.tools"),
        "User Equations" => crate::i18n::tr(locale, "palette.menu.user_equations"),
        "Inspect" => crate::i18n::tr(locale, "palette.menu.inspect"),
        _ => "",
    }
}

/// Localize a slash- or `>`-delimited command menu path prefix (stripping the trailing leaf item
/// that already appears as the command row title).
#[must_use]
pub(crate) fn localize_menu_path_prefix(locale: &str, raw_menu_path: &str) -> String {
    let trimmed = raw_menu_path.trim();
    if trimmed.is_empty() || trimmed == "UI" {
        return String::new();
    }
    let parts: Vec<&str> = if trimmed.contains(" > ") { trimmed.split(" > ").collect() } else { trimmed.split('/').collect() };
    let prefix_parts = if parts.len() > 1 { &parts[..parts.len() - 1] } else { &parts[..] };
    let localized: Vec<&str> = prefix_parts.iter().map(|seg| localize_menu_segment(locale, seg)).filter(|s| !s.is_empty()).collect();
    localized.join(" \u{203a} ")
}

fn index_commands(app: &UiApp, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let cmd_badge = UnifiedSearchKind::Command.localized_badge(&app.locale);
    let has_pending_edit = app.egui_views.trailing_studio.has_effective_pending_edit(app.document());
    let entries = crate::egui_shell::command_palette::filter_palette_commands(app, query, 512);
    for entry in entries {
        let loc_prefix = localize_menu_path_prefix(&app.locale, entry.menu_path);
        let loc_summary = crate::i18n::command_summary(&app.locale, entry.id, entry.summary);
        let subtitle = format_command_subtitle(&loc_prefix, loc_summary);
        let match_spans = if query.is_empty() { Vec::new() } else { match_field(query, entry.label).map_or_else(Vec::new, |(_, spans)| spans) };
        let enabled = match entry.id {
            "edit.undo" => app.session().undo_depth() > 0 || has_pending_edit,
            "edit.redo" => !has_pending_edit && app.session().redo_depth() > 0,
            _ => entry.enabled,
        };
        out.push(UnifiedSearchItem {
            kind: UnifiedSearchKind::Command,
            title: entry.label.to_owned(),
            subtitle,
            category_badge: cmd_badge.to_owned(),
            shortcut: entry.shortcut,
            match_spans,
            enabled,
            score: entry.score,
            action: UnifiedSearchAction::RunCommand {
                command_id: entry.id.to_owned(),
                is_ui_command: matches!(entry.origin, crate::dialogs_canvas::CommandOrigin::Ui),
            },
            completion_text: entry.label.to_owned(),
        });
    }
}

fn format_command_subtitle(menu_path: &str, summary: &str) -> String {
    if !menu_path.is_empty() && !summary.is_empty() {
        format!("{menu_path} · {summary}")
    } else if !summary.is_empty() {
        summary.to_owned()
    } else {
        menu_path.to_owned()
    }
}

// ============================================================================
// Inline Ghost-Text Completion (Tab to Complete)
// ============================================================================

/// Compute the remaining ghost-text suffix for inline `Tab` completion.
///
/// Strips any leading scope prefix (`@`, `=`, `>`, `#`) and whitespace before the query, while
/// preserving trailing whitespace so `"log "` does not falsely complete `"Log10"`. Returns
/// `Some(suffix)` only when the effective query is non-empty, is a case-insensitive prefix of
/// `top_item.completion_text`, and leaves a non-empty suffix.
#[must_use]
pub fn compute_ghost_completion(raw_query: &str, top_item: Option<&UnifiedSearchItem>) -> Option<String> {
    let item = top_item?;
    let trimmed_start = raw_query.trim_start();
    let effective = match trimmed_start.chars().next() {
        Some('@' | '=' | '>' | '#') => {
            let mut chars = trimmed_start.chars();
            let _ = chars.next();
            chars.as_str().trim_start()
        }
        _ => trimmed_start,
    };
    if effective.is_empty() {
        return None;
    }

    let folded_query: Vec<char> = effective.chars().flat_map(char::to_lowercase).collect();
    if folded_query.is_empty() {
        return None;
    }
    let mut folded_target: Vec<(char, Range<usize>)> = Vec::with_capacity(item.completion_text.len());
    for (byte_idx, ch) in item.completion_text.char_indices() {
        let span = byte_idx..(byte_idx + ch.len_utf8());
        for lower in ch.to_lowercase() {
            folded_target.push((lower, span.clone()));
        }
    }
    if folded_target.len() <= folded_query.len() {
        return None;
    }

    let mut last_end = 0_usize;
    for (idx, &q_ch) in folded_query.iter().enumerate() {
        let (t_ch, t_range) = folded_target.get(idx)?;
        if *t_ch != q_ch {
            return None;
        }
        last_end = t_range.end;
    }

    // Avoid splitting inside a single source character that expanded to multiple lowercase chars.
    if let Some((_, next_range)) = folded_target.get(folded_query.len())
        && next_range.start < last_end
    {
        return None;
    }

    if last_end >= item.completion_text.len() {
        return None;
    }
    item.completion_text.get(last_end..).map(str::to_owned)
}
