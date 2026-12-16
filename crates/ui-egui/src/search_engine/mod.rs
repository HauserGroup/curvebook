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

    /// Short display badge for this result kind.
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
}

impl UnifiedQueryCache {
    /// Return cached results when the key is unchanged, otherwise run [`query_unified`] and cache it.
    pub fn query(&mut self, app: &UiApp, raw_query: &str, max_rows: usize, recents: &SearchRecents) -> Arc<Vec<UnifiedSearchItem>> {
        let active_sheet = app.document().active_sheet_id.as_ref();
        let fresh = self.key.as_ref().is_some_and(|k| {
            k.max_rows == max_rows
                && k.mutation_seq == app.mutation_seq()
                && k.query == raw_query
                && k.active_sheet.as_ref() == active_sheet
                && k.locale == app.locale
                && k.shortcuts == app.shortcuts
                && k.recents == *recents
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
            index_sheets(app.document(), query, &mut results);
            index_analyses(app.document(), &app.locale, query, &mut results);
            index_equations(app.document(), &app.locale, query, &mut results);
            if query.chars().count() >= MIN_UNFILTERED_COLUMN_QUERY_CHARS {
                let mut col_hits = Vec::new();
                index_columns(app.document(), query, &mut col_hits);
                sort_items(&mut col_hits);
                col_hits.truncate(MAX_UNFILTERED_COLUMN_RESULTS);
                results.extend(col_hits);
            }
            index_commands(app, query, &mut results);
        }
        SearchScopeFilter::Sheets => index_sheets(app.document(), query, &mut results),
        SearchScopeFilter::AnalysesAndEquations => {
            index_analyses(app.document(), &app.locale, query, &mut results);
            index_equations(app.document(), &app.locale, query, &mut results);
        }
        SearchScopeFilter::Commands => index_commands(app, query, &mut results),
        SearchScopeFilter::Columns => index_columns(app.document(), query, &mut results),
    }

    sort_items(&mut results);
    results.truncate(max_rows);
    results
}

fn query_empty_default(app: &UiApp, max_rows: usize, recents: &SearchRecents) -> Vec<UnifiedSearchItem> {
    let doc = app.document();
    let mut out = Vec::with_capacity(max_rows);
    let mut seen_keys = HashSet::new();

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
        out.push(UnifiedSearchItem {
            kind: UnifiedSearchKind::Recent,
            title: entry.title.clone(),
            subtitle: entry.subtitle.clone(),
            category_badge: String::from("Recent"),
            shortcut: entry.shortcut.clone(),
            match_spans: Vec::new(),
            enabled: recent_action_is_enabled(app, &entry.action),
            score: 20_000_i32.saturating_sub(offset),
            action: entry.action.clone(),
            completion_text: entry.completion_text.clone(),
        });
    }

    if out.len() < max_rows {
        let mut default_commands = Vec::new();
        index_commands(app, "", &mut default_commands);
        for item in default_commands {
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
        index_sheets(doc, "", &mut default_sheets);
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
                (spec.enabled)(app.session())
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

fn index_sheets(doc: &ProjectDocument, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    for sheet in &doc.data_sheets {
        let subtitle = format!("Data · {} ({} rows)", sheet.kind().label(), sheet.archetype.row_count());
        push_sheet_candidate(query, &sheet.title, subtitle, "Data", sheet.id.clone(), out);
    }
    for sheet in &doc.info_sheets {
        let subtitle = format!("Info · {} constants", sheet.constants.len());
        push_sheet_candidate(query, &sheet.title, subtitle, "Info", sheet.id.clone(), out);
    }
    for sheet in &doc.result_sheets {
        let subtitle = format!("Results · {} tabs", sheet.tabs.len());
        push_sheet_candidate(query, sheet.title(), subtitle, "Results", sheet.id.clone(), out);
    }
    for sheet in &doc.graph_sheets {
        let subtitle =
            if sheet.initialized { format!("Graph · {} series", sheet.spec.series.len()) } else { String::from("Graph · Uninitialized") };
        push_sheet_candidate(query, &sheet.title, subtitle, "Graph", sheet.id.clone(), out);
    }
    for sheet in &doc.layout_sheets {
        let subtitle = format!("Layout · {} items", sheet.spec.items.len());
        push_sheet_candidate(query, &sheet.title, subtitle, "Layout", sheet.id.clone(), out);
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
    for entry in ANALYSIS_CATALOG {
        let cat_label = entry.category().label();
        let (mut score, match_spans) = if query.is_empty() {
            (0, Vec::new())
        } else {
            let en_aliases = synonyms::analysis_english_aliases(entry.id);
            let loc_synonyms = synonyms::analysis_localized_synonyms(locale, entry.id);
            let en_synonyms = if non_english { synonyms::analysis_localized_synonyms("en", entry.id) } else { Vec::new() };
            let mut fields = Vec::with_capacity(5 + en_aliases.len() + loc_synonyms.len() + en_synonyms.len());
            fields.push(WeightedField::primary(entry.label, 30));
            fields.push(WeightedField::secondary(entry.id, 10));
            fields.push(WeightedField::secondary(entry.keywords, 0));
            fields.push(WeightedField::secondary(cat_label, -50));
            fields.push(WeightedField::secondary(entry.summary, -100));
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
            title: entry.label.to_owned(),
            subtitle: entry.summary.to_owned(),
            category_badge: cat_label.to_owned(),
            shortcut: String::new(),
            match_spans,
            enabled: has_data || entry.id == "transform.simulate",
            score,
            action: UnifiedSearchAction::OpenAnalysis { catalog_id: entry.id },
            completion_text: entry.label.to_owned(),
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

fn index_equations(doc: &ProjectDocument, locale: &str, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let has_data = !doc.data_sheets.is_empty();
    let non_english = crate::i18n::normalize_locale(locale) != "en";
    for eq in cached_builtin_equations() {
        let cat_label = equation_category_label(eq.category);
        let (score, match_spans) = if query.is_empty() {
            (0, Vec::new())
        } else {
            let specific_aliases = synonyms::equation_specific_english_aliases(&eq.id);
            let cat_aliases = synonyms::equation_category_english_aliases(eq.category);
            let (loc_fam, loc_cat) = synonyms::equation_localized_synonyms(locale, &eq.id, eq.category);
            let (en_fam, en_cat) =
                if non_english { synonyms::equation_localized_synonyms("en", &eq.id, eq.category) } else { (Vec::new(), Vec::new()) };
            let mut fields = Vec::with_capacity(
                3 + eq.param_names.len() + specific_aliases.len() + cat_aliases.len() + loc_fam.len() + loc_cat.len() + en_fam.len() + en_cat.len(),
            );
            fields.push(WeightedField::primary(&eq.name, 30));
            fields.push(WeightedField::secondary(&eq.id, 15));
            fields.push(WeightedField::secondary(cat_label, -50));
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
            for syn in loc_cat {
                fields.push(WeightedField::secondary(syn, 0));
            }
            for syn in en_fam {
                fields.push(WeightedField::secondary(syn, 10));
            }
            for syn in en_cat {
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
            subtitle: format!("{cat_label} · {}", eq.id),
            category_badge: cat_label.to_owned(),
            shortcut: String::new(),
            match_spans,
            enabled: has_data,
            score,
            action: UnifiedSearchAction::OpenEquation { equation_id: eq.id.clone() },
            completion_text: eq.name.clone(),
        });
    }
}

fn index_columns(doc: &ProjectDocument, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    for sheet in &doc.data_sheets {
        let col_count = sheet.archetype.column_count();
        for col in 0..col_count {
            let raw_title = data_column_title(sheet, col).unwrap_or("");
            let col_letter = curvebook_doc::default_column_label(col);
            let title = if raw_title.trim().is_empty() { format!("Column {col_letter}") } else { raw_title.to_owned() };
            let subtitle = format!("{} · Col {col_letter}", sheet.title);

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
                category_badge: String::from("Column"),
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

fn index_commands(app: &UiApp, query: &str, out: &mut Vec<UnifiedSearchItem>) {
    let entries = crate::egui_shell::command_palette::filter_palette_commands(app, query, 512);
    for entry in entries {
        let subtitle = format_command_subtitle(entry.menu_path, entry.summary);
        let match_spans = if query.is_empty() { Vec::new() } else { match_field(query, entry.label).map_or_else(Vec::new, |(_, spans)| spans) };
        out.push(UnifiedSearchItem {
            kind: UnifiedSearchKind::Command,
            title: entry.label.to_owned(),
            subtitle,
            category_badge: String::from("Command"),
            shortcut: entry.shortcut,
            match_spans,
            enabled: entry.enabled,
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
        format!("{menu_path} — {summary}")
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
