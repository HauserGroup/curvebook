//! Command Palette (`Cmd+K`) fuzzy matching over engine and UI commands.

use curvebook_engine::{Session, cmd};
use std::collections::{BTreeMap, HashMap};

use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::menus::shortcuts::ShortcutRegistry;
use crate::menus::ui_commands::UI_COMMANDS;
use crate::menus::{ui_command_enabled_for_doc, ui_command_menu_info};

// ============================================================================
// Command Palette (Cmd+K) Fuzzy Filter Over Engine + UI Commands
// ============================================================================

/// Source layer of a Command Palette entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandOrigin {
    Engine,
    Ui,
}

/// Scored command match displayed inside the Command Palette (`Cmd+K`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPaletteEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub menu_path: &'static str,
    pub shortcut: String,
    pub params_doc: String,
    pub summary: &'static str,
    pub beginner: &'static str,
    pub enabled: bool,
    pub origin: CommandOrigin,
    pub score: i32,
}

impl CommandPaletteEntry {
    /// Resolve the localized label for this command in `locale`, falling back to English [`Self::label`].
    #[must_use]
    pub fn localized_label(&self, locale: &str) -> &'static str {
        crate::i18n::command_label(locale, self.id, self.label)
    }

    fn format_row_header(&self, title: &str) -> String {
        let status = if self.enabled { "" } else { " [disabled]" };
        if self.shortcut.is_empty() {
            format!("{title} ({}){status} — {}", self.id, self.summary)
        } else {
            format!("{title} ({}) [{}]{status} — {}", self.id, self.shortcut, self.summary)
        }
    }

    /// Format compact command palette row copy surfacing `label`, `id`, `shortcut`, and `summary`.
    #[must_use]
    pub fn format_compact_row(&self) -> String {
        self.format_row_header(self.label)
    }

    /// Format compact command palette row copy using the localized label for `locale`.
    #[must_use]
    pub fn format_compact_row_in_locale(&self, locale: &str) -> String {
        self.format_row_header(self.localized_label(locale))
    }

    /// Format rich command palette row copy surfacing `label`, `id`, `shortcut`, `summary`, and `beginner`.
    #[must_use]
    pub fn format_palette_row(&self) -> String {
        self.format_palette_row_in_locale("en")
    }

    /// Format rich localized command palette row copy surfacing `summary` and `beginner`.
    #[must_use]
    pub fn format_palette_row_in_locale(&self, locale: &str) -> String {
        format!("{} | Tip: {}", self.format_row_header(self.localized_label(locale)), self.beginner)
    }
}

struct PaletteCandidate<'a> {
    id: &'static str,
    label: &'static str,
    menu_path: &'static str,
    default_shortcut: &'a str,
    summary: &'static str,
    beginner: &'static str,
    enabled: bool,
    origin: CommandOrigin,
}

/// Command Palette (`Cmd+K`) fuzzy search state spanning Engine + UI commands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected_index: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcut_overrides: BTreeMap<String, String>,
}

impl CommandPaletteState {
    /// Reset search text and selection upon opening `Cmd+K`.
    pub fn open(&mut self) {
        self.query.clear();
        self.selected_index = 0;
    }

    /// Synchronize customized or unbound bindings from `shortcuts` so queries without a registry
    /// reference still surface live active shortcuts.
    pub fn sync_shortcuts(&mut self, shortcuts: &ShortcutRegistry) {
        self.shortcut_overrides.clear();
        for binding in shortcuts.bindings() {
            if binding.is_customized() {
                self.shortcut_overrides.insert(binding.command_id.clone(), binding.active_combo.clone());
            }
        }
    }

    /// Return fuzzy-filtered and relevance-sorted commands from both Engine and UI catalogs.
    #[must_use]
    pub fn matches(&self) -> Vec<CommandPaletteEntry> {
        self.collect_matches(None, None, None, true)
    }

    /// Return fuzzy-filtered and relevance-sorted commands with `enabled` evaluated for `session`.
    #[must_use]
    pub fn matches_for_session(&self, session: &Session) -> Vec<CommandPaletteEntry> {
        self.collect_matches(Some(session), None, None, true)
    }

    /// Return fuzzy-filtered and relevance-sorted commands using live shortcuts from `shortcuts`.
    #[must_use]
    pub fn matches_with_shortcuts(&self, session: Option<&Session>, shortcuts: &ShortcutRegistry) -> Vec<CommandPaletteEntry> {
        self.collect_matches(session, Some(shortcuts), None, true)
    }

    /// Return fuzzy-filtered and relevance-sorted commands using live `shortcuts` and localized
    /// `menu_labels` overrides (scoring both menu labels and spec labels).
    ///
    /// Skips unused `params_doc` schema stringification because the live palette UI does not
    /// display parameter docs (`CB-1894`).
    #[must_use]
    pub(crate) fn matches_with_menu_labels(
        &self,
        session: Option<&Session>,
        shortcuts: &ShortcutRegistry,
        menu_labels: &HashMap<&'static str, &'static str>,
        locale: &str,
    ) -> Vec<CommandPaletteEntry> {
        self.collect_matches(session, Some(shortcuts), Some((menu_labels, locale)), false)
    }

    /// Format visible command palette rows surfacing `summary` and active `beginner` guidance.
    #[must_use]
    pub fn preview_rows(&self, session: Option<&Session>, max_rows: usize) -> Vec<String> {
        self.preview_rows_for_locale(session, "en", max_rows)
    }

    /// Format localized visible command palette rows surfacing `summary` and active `beginner` guidance.
    #[must_use]
    pub fn preview_rows_for_locale(&self, session: Option<&Session>, locale: &str, max_rows: usize) -> Vec<String> {
        self.format_preview_rows(&self.collect_matches(session, None, None, false), locale, max_rows)
    }

    /// Format localized visible command palette rows using live shortcuts from `shortcuts`.
    #[must_use]
    pub fn preview_rows_with_shortcuts(&self, session: Option<&Session>, shortcuts: &ShortcutRegistry, locale: &str, max_rows: usize) -> Vec<String> {
        self.format_preview_rows(&self.collect_matches(session, Some(shortcuts), None, false), locale, max_rows)
    }

    fn format_preview_rows(&self, hits: &[CommandPaletteEntry], locale: &str, max_rows: usize) -> Vec<String> {
        let mut rows = Vec::with_capacity(hits.len().min(max_rows) + 2);
        rows.push(format!("> {}", self.query));
        for (idx, hit) in hits.iter().take(max_rows).enumerate() {
            let marker = if idx == self.selected_index { "* " } else { "  " };
            rows.push(format!("{marker}{}", hit.format_compact_row_in_locale(locale)));
        }
        if let Some(selected) = hits.get(self.selected_index).or_else(|| hits.first()) {
            rows.push(format!("Tip: {}", selected.beginner));
        }
        rows
    }

    fn resolve_shortcut(&self, shortcuts: Option<&ShortcutRegistry>, command_id: &str, default_shortcut: &str) -> String {
        if let Some(reg) = shortcuts
            && let Some(active) = reg.active_combo(command_id)
        {
            return active.to_owned();
        }
        if let Some(override_combo) = self.shortcut_overrides.get(command_id) {
            return override_combo.clone();
        }
        default_shortcut.to_owned()
    }

    fn try_build_entry(
        &self,
        shortcuts: Option<&ShortcutRegistry>,
        spec: PaletteCandidate<'_>,
        search_menu: &str,
        menu_labels: Option<(&HashMap<&'static str, &'static str>, &str)>,
        build_params_doc: impl FnOnce() -> String,
    ) -> Option<CommandPaletteEntry> {
        let q = self.query.trim();
        let shortcut = self.resolve_shortcut(shortcuts, spec.id, spec.default_shortcut);
        let resolved_label = menu_labels
            .map_or(spec.label, |(map, loc)| map.get(spec.id).copied().unwrap_or_else(|| crate::i18n::command_label(loc, spec.id, spec.label)));
        let locale = menu_labels.map_or("en", |(_, loc)| loc);
        let score = score_command(q, &spec, resolved_label, search_menu, &shortcut, locale)?;
        Some(CommandPaletteEntry {
            id: spec.id,
            label: resolved_label,
            menu_path: spec.menu_path,
            shortcut,
            params_doc: build_params_doc(),
            summary: spec.summary,
            beginner: spec.beginner,
            enabled: spec.enabled,
            origin: spec.origin,
            score,
        })
    }

    fn collect_matches(
        &self,
        session: Option<&Session>,
        shortcuts: Option<&ShortcutRegistry>,
        menu_labels: Option<(&HashMap<&'static str, &'static str>, &str)>,
        include_params_doc: bool,
    ) -> Vec<CommandPaletteEntry> {
        let mut results = Vec::new();
        for spec in cmd::registry().specs() {
            let candidate = PaletteCandidate {
                id: spec.id,
                label: spec.label,
                menu_path: spec.menu_path,
                default_shortcut: spec.shortcut,
                summary: spec.summary,
                beginner: spec.beginner,
                enabled: session.is_none_or(|s| (spec.enabled)(s) && crate::menus::tooltips::engine_command_ui_enabled(s.document(), spec.id)),
                origin: CommandOrigin::Engine,
            };
            if let Some(entry) = self.try_build_entry(shortcuts, candidate, spec.menu_path, menu_labels, || {
                if include_params_doc { cached_engine_params_doc(spec) } else { String::new() }
            }) {
                results.push(entry);
            }
        }
        for spec in UI_COMMANDS {
            let (_menu_key, menu_path) = ui_command_menu_info(spec.id);
            let candidate = PaletteCandidate {
                id: spec.id,
                label: spec.label,
                menu_path,
                default_shortcut: spec.shortcut,
                summary: spec.summary,
                beginner: spec.beginner,
                enabled: session.is_none_or(|s| ui_command_enabled_for_doc(s.document(), spec.id)),
                origin: CommandOrigin::Ui,
            };
            if let Some(entry) = self.try_build_entry(shortcuts, candidate, menu_path, menu_labels, || {
                if include_params_doc { spec.params_doc.to_owned() } else { String::new() }
            }) {
                results.push(entry);
            }
        }
        results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(b.id)));
        results
    }
}

impl CommandPaletteState {
    /// Move selection cursor down in the filtered list.
    pub fn select_next(&mut self) {
        let count = self.matches().len();
        if count > 0 {
            self.selected_index = (self.selected_index + 1) % count;
        }
    }

    /// Move selection cursor up in the filtered list.
    pub fn select_prev(&mut self) {
        let count = self.matches().len();
        if count > 0 {
            self.selected_index = if self.selected_index == 0 { count - 1 } else { self.selected_index - 1 };
        }
    }

    /// Emit [`ToolCommandIntent`] for the highlighted entry when no live [`Session`] is supplied.
    #[must_use]
    pub fn activate_selected(&self) -> Option<ToolCommandIntent> {
        self.activate_selected_for_session(None)
    }

    /// Emit [`ToolCommandIntent`] for the highlighted enabled entry, populating schema-required
    /// sheet identifiers and safe defaults from `session` when available.
    #[must_use]
    pub fn activate_selected_for_session(&self, session: Option<&Session>) -> Option<ToolCommandIntent> {
        let list = match session {
            Some(s) => self.matches_for_session(s),
            None => self.matches(),
        };
        let entry = list.get(self.selected_index).or_else(|| list.first())?;
        if session.is_some() && !entry.enabled {
            return None;
        }
        let params = build_default_params(entry.id, session);
        Some(ToolCommandIntent::new(entry.id, params))
    }
}

fn cached_engine_params_doc(spec: &curvebook_engine::cmd::CommandSpec) -> String {
    static CACHE: std::sync::OnceLock<HashMap<&'static str, String>> = std::sync::OnceLock::new();
    let map = CACHE.get_or_init(|| {
        cmd::registry()
            .specs()
            .map(|s| {
                let schema = (s.input_schema)();
                (s.id, format_schema_params_doc(&schema, s.summary))
            })
            .collect()
    });
    map.get(spec.id).cloned().unwrap_or_else(|| {
        let schema = (spec.input_schema)();
        format_schema_params_doc(&schema, spec.summary)
    })
}

fn format_schema_params_doc(schema: &Value, fallback: &str) -> String {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else {
        return fallback.to_owned();
    };
    if props.is_empty() {
        return String::from("{}");
    }
    let required: Vec<&str> =
        schema.get("required").and_then(Value::as_array).map(|arr| arr.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut parts = Vec::with_capacity(props.len());
    for (name, prop_schema) in props {
        let ty = prop_schema
            .get("type")
            .and_then(Value::as_str)
            .or_else(|| prop_schema.get("type").and_then(Value::as_array).and_then(|arr| arr.iter().filter_map(Value::as_str).find(|&t| t != "null")))
            .unwrap_or("value");
        let req = if required.contains(&name.as_str()) { "" } else { "optional " };
        parts.push(format!("\"{name}\":\"{req}{ty}\""));
    }
    format!("{{{}}}", parts.join(","))
}

fn build_default_params(command_id: &str, session: Option<&Session>) -> Value {
    use crate::control_io::host_routing::{
        active_graph_sheet_id, active_layout_sheet_id, active_renderable_sheet_id, build_brush_point_params_for_doc, build_canvas_preset_params,
        first_data_sheet_id, resolve_any_sheet_id, resolve_graph_sheet_id, resolve_layout_sheet_id, resolve_renderable_sheet_id,
        resolve_result_sheet_id, resolve_sheet_target, sheet_id_obj_or_empty, ui_command_sheet_target,
    };

    let Some(doc) = session.map(Session::document) else {
        return json!({});
    };
    if command_id == "ui.brush.point" {
        return build_brush_point_params_for_doc(doc);
    }
    if matches!(command_id, "ui.canvas.applyPreset" | "graph.applyCanvasPreset" | "layout.applyCanvasPreset") {
        let target = match command_id {
            "graph.applyCanvasPreset" => active_graph_sheet_id(doc),
            "layout.applyCanvasPreset" => active_layout_sheet_id(doc),
            _ => active_renderable_sheet_id(doc),
        };
        return build_canvas_preset_params(target, None, "SingleColumn88mm");
    }
    if let Some(target_kind) = ui_command_sheet_target(command_id) {
        return sheet_id_obj_or_empty(resolve_sheet_target(doc, target_kind));
    }

    let mut obj = serde_json::Map::new();
    if let Some(spec) = cmd::registry().get(command_id)
        && let Some(props) = (spec.input_schema)().get("properties").and_then(Value::as_object)
    {
        let active_data = first_data_sheet_id(doc);
        let active_result = resolve_result_sheet_id(doc);
        let active_graph = resolve_graph_sheet_id(doc);
        let active_layout = resolve_layout_sheet_id(doc);
        let active_renderable = resolve_renderable_sheet_id(doc);
        let active_any = resolve_any_sheet_id(doc);

        let preferred = if command_id.starts_with("graph.") {
            active_graph
        } else if command_id.starts_with("layout.") {
            active_layout
        } else if command_id.starts_with("analysis.") || command_id.starts_with("result.") {
            active_result.clone()
        } else if command_id.starts_with("table.") || command_id.starts_with("transform.") {
            active_data.clone()
        } else if command_id.starts_with("export.") {
            active_renderable
        } else {
            active_any.clone()
        };
        if props.contains_key("sheet_id")
            && let Some(id) = preferred.or(active_any)
        {
            obj.insert(String::from("sheet_id"), Value::String(id.as_str().to_owned()));
        }
        if props.contains_key("data_sheet_id")
            && let Some(id) = active_data.as_ref()
        {
            obj.insert(String::from("data_sheet_id"), Value::String(id.as_str().to_owned()));
        }
        if props.contains_key("source_sheet_id")
            && let Some(id) = active_data.as_ref()
        {
            obj.insert(String::from("source_sheet_id"), Value::String(id.as_str().to_owned()));
        }
        if props.contains_key("result_sheet_id")
            && let Some(id) = active_result.as_ref()
        {
            obj.insert(String::from("result_sheet_id"), Value::String(id.as_str().to_owned()));
        }
    }
    Value::Object(obj)
}

fn score_command(query: &str, spec: &PaletteCandidate<'_>, resolved_label: &str, menu_path: &str, shortcut: &str, locale: &str) -> Option<i32> {
    use crate::search_match::{WeightedField, match_multi_field};

    if query.is_empty() {
        return Some(0);
    }
    let aliases = crate::menus::command_aliases::command_aliases(spec.id);
    let loc_summary = crate::i18n::command_summary(locale, spec.id, spec.summary);
    let mut fields = Vec::with_capacity(8 + aliases.len() + 8);
    fields.push(WeightedField::primary(resolved_label, 25));
    fields.push(WeightedField::secondary(spec.id, 20));
    fields.push(WeightedField::secondary(menu_path, 0));
    fields.push(WeightedField::secondary(shortcut, 0));
    fields.push(WeightedField::secondary(spec.summary, -100));
    if loc_summary != spec.summary {
        fields.push(WeightedField::secondary(loc_summary, -100));
    }
    fields.push(WeightedField::secondary(spec.beginner, -150));
    if resolved_label != spec.label {
        fields.push(WeightedField::secondary(spec.label, 25));
    }
    for &alias in aliases {
        fields.push(WeightedField::secondary(alias, 15));
    }
    if let Some(loc_syn) = crate::menus::command_aliases::localized_command_synonyms(locale, spec.id) {
        for phrase in crate::search_engine::split_synonym_phrases(loc_syn) {
            fields.push(WeightedField::secondary(phrase, 15));
        }
    }
    if crate::i18n::normalize_locale(locale) != "en"
        && let Some(en_syn) = crate::menus::command_aliases::localized_command_synonyms("en", spec.id)
    {
        for phrase in crate::search_engine::split_synonym_phrases(en_syn) {
            fields.push(WeightedField::secondary(phrase, 10));
        }
    }
    match_multi_field(query, &fields).map(|(score, _)| score)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::CommandPaletteState;
    use crate::menus::ShortcutRegistry;

    #[test]
    fn live_palette_matches_skip_unused_params_doc_while_public_matches_populate_it_cb1894() {
        let palette = CommandPaletteState { query: String::from("graph.setAxes"), ..Default::default() };
        let shortcuts = ShortcutRegistry::new();
        let labels = HashMap::new();

        let gui_hits = palette.matches_with_menu_labels(None, &shortcuts, &labels, "en");
        let gui_hit = gui_hits.iter().find(|e| e.id == "graph.setAxes").expect("graph.setAxes in gui matches");
        assert!(gui_hit.params_doc.is_empty(), "live GUI palette must skip unused schema params_doc");

        let api_hits = palette.matches();
        let api_hit = api_hits.iter().find(|e| e.id == "graph.setAxes").expect("graph.setAxes in api matches");
        assert!(api_hit.params_doc.contains("sheet_id"), "public matches() keeps cached params_doc");
    }
}
