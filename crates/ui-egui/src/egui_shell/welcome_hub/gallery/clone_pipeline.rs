//! Clone-pipeline source selection (current project, recent project, or external `.curvebook`/`.cbtemplate`),
//! replicate/subcolumn-format overrides, and clone-options submodal (`R34.3`).

use curvebook_doc::{SheetId, SubcolumnMode, TableKind};
use serde_json::{Value, json};

use super::{
    ActionButtonSpec, Align, DataSheet, FontId, FrameInspectMeta, Id, Key, LabelSpec, Layout, Modifiers, ProjectDocument, Rect, SafeClamp,
    StepperSpec, TableArchetype, Tokens, UiApp, Vec2, WelcomeHubEguiState, WelcomeMiddleCtx, WelcomeSchemaDraft, ZLayer, doc_sheet_title,
    render_action_button, render_check_toggle_mut, render_clipped_text_label, render_pill_button, render_plain_clipped_label, render_radio_list,
    render_title_field, render_usize_stepper, tr, tr_or_fallback,
};
use crate::dialogs_canvas::{SUMMARY_SUBCOLUMN_MODES, subcolumn_mode_label, subcolumn_mode_slug};
use crate::egui_shell::graph_modals::donor_picker::{donor_file_basename, recent_donor_project_files};
use crate::egui_shell::ui_kit::{
    ButtonRole, ModalFrameCtx, ModalScrollMode, ModalShellSpec, TooltipMode, TooltipSpec, egui_button, input_border_scope, show_modal_shell,
    show_tooltip_with_mode, singleline_text_edit,
};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{DonorPickerTarget, FrameInspectEntryInput, UiIntent};

/// Cached lightweight metadata for one donor `DataSheet` loaded from an external `.curvebook` / `.cbtemplate` file (`R34.3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneExternalDonorInfo {
    pub sheet_id: SheetId,
    pub title: String,
    pub kind: TableKind,
    pub subcolumn_mode: Option<SubcolumnMode>,
    pub nested_units: Option<usize>,
}

impl CloneExternalDonorInfo {
    /// Extract lightweight clone metadata from `ds` once on file load (zero per-frame disk I/O).
    #[must_use]
    pub fn from_data_sheet(ds: &DataSheet) -> Self {
        let nested_units = match &ds.archetype {
            TableArchetype::Nested(t) => Some(t.groups.first().map_or(3, |g| g.biological_unit_count())),
            _ => None,
        };
        Self {
            sheet_id: ds.id.clone(),
            title: ds.title.clone(),
            kind: ds.kind(),
            subcolumn_mode: ds.archetype.primary_subcolumn_mode(),
            nested_units,
        }
    }
}

/// Cached external-file donor state for Welcome Hub `Clone Pipeline` (zero per-frame disk I/O).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloneExternalDonorState {
    pub external: bool,
    pub path_draft: String,
    pub path: Option<String>,
    pub error: Option<String>,
    pub donors: Vec<CloneExternalDonorInfo>,
}

impl WelcomeHubEguiState {
    /// Cache external donor tables loaded read-only from `path` (`R34.3`).
    pub fn set_external_clone_donors(&mut self, path: String, donors: Vec<CloneExternalDonorInfo>) {
        self.clone_donor.external = true;
        self.clone_donor.path_draft = path.clone();
        self.clone_donor.path = Some(path);
        self.clone_donor.error = None;
        self.clone_donor.donors = donors;
        if let Some(first) = self.clone_donor.donors.first() {
            self.schema.clone_source_sheet_id = Some(first.sheet_id.clone());
            sync_clone_replicates_for_info(&mut self.schema, first);
        } else {
            self.schema.clone_source_sheet_id = None;
            self.schema.clone_override_replicates = false;
            self.schema.clone_override_subcolumn_mode = None;
        }
    }

    /// Record a failed external donor file load in `Clone Pipeline`.
    pub fn set_external_clone_error(&mut self, path: String, error: String) {
        self.clone_donor.external = true;
        self.clone_donor.path_draft = path;
        self.clone_donor.path = None;
        self.clone_donor.donors.clear();
        self.clone_donor.error = Some(error);
        self.schema.clone_source_sheet_id = None;
        self.schema.clone_override_replicates = false;
        self.schema.clone_override_subcolumn_mode = None;
    }

    /// Switch `Clone Pipeline` back to donors from the current project.
    pub fn clear_external_clone_donor(&mut self, doc: &ProjectDocument) {
        self.clone_donor.external = false;
        self.clone_donor.path = None;
        self.clone_donor.error = None;
        self.clone_donor.donors.clear();
        let active_ds = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id));
        let chosen = active_ds.or_else(|| doc.data_sheets.first());
        self.schema.clone_source_sheet_id = chosen.map(|ds| ds.id.clone());
        if let Some(ds) = chosen {
            sync_clone_replicates_for_source(&mut self.schema, ds);
        } else {
            self.schema.clone_override_replicates = false;
            self.schema.clone_override_subcolumn_mode = None;
        }
    }
}

fn info_replicate_count(info: &CloneExternalDonorInfo) -> Option<(usize, std::ops::RangeInclusive<usize>)> {
    match info.kind {
        TableKind::Xy | TableKind::Grouped => {
            let count = info.subcolumn_mode.map_or(1, SubcolumnMode::subcolumn_count).clamp_or_lo(1, 256);
            Some((count, 1..=256))
        }
        TableKind::Nested => {
            let units = info.nested_units.unwrap_or(3).clamp_or_lo(2, 64);
            Some((units, 2..=64))
        }
        TableKind::Column | TableKind::Contingency | TableKind::Survival | TableKind::PartsOfWhole | TableKind::MultipleVariables => None,
    }
}

fn info_override_capability(info: &CloneExternalDonorInfo, clear_y_values: bool) -> Result<std::ops::RangeInclusive<usize>, &'static str> {
    match info.kind {
        TableKind::Xy | TableKind::Grouped if info.subcolumn_mode.is_some_and(SubcolumnMode::is_pre_summarized) && !clear_y_values => {
            Err("Enable Clear Y response cells to convert pre-summarized subcolumns into raw replicates")
        }
        TableKind::Xy | TableKind::Grouped => Ok(1..=256),
        TableKind::Column if !clear_y_values => Err("Enable Clear Y response cells to change Column subcolumn format"),
        TableKind::Column => Ok(1..=3),
        TableKind::Nested => Ok(2..=64),
        TableKind::Contingency | TableKind::Survival | TableKind::PartsOfWhole | TableKind::MultipleVariables => {
            Err("Subcolumn overrides only apply to XY, Column, Grouped, and Nested tables")
        }
    }
}

#[cfg(test)]
pub(in crate::egui_shell::welcome_hub) fn clone_override_replicates_capability(
    ds: &DataSheet,
    clear_y_values: bool,
) -> Result<std::ops::RangeInclusive<usize>, &'static str> {
    match &ds.archetype {
        TableArchetype::Xy(t) if t.y_subcolumn_mode.is_pre_summarized() && !clear_y_values => {
            Err("Enable Clear Y response cells to convert pre-summarized subcolumns into raw replicates")
        }
        TableArchetype::Grouped(t) if t.subcolumn_mode.is_pre_summarized() && !clear_y_values => {
            Err("Enable Clear Y response cells to convert pre-summarized subcolumns into raw replicates")
        }
        TableArchetype::Xy(_) | TableArchetype::Grouped(_) => Ok(1..=256),
        TableArchetype::Nested(_) => Ok(2..=64),
        TableArchetype::Column(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_)
        | TableArchetype::MultipleVariables(_) => Err("Replicate subcolumn overrides only apply to XY, Grouped, and Nested tables"),
    }
}

fn active_clone_donor_info(app: &UiApp, state: &WelcomeHubEguiState) -> Option<CloneExternalDonorInfo> {
    let id = state.schema.clone_source_sheet_id.as_ref()?;
    if state.clone_donor.external {
        state.clone_donor.donors.iter().find(|d| &d.sheet_id == id).cloned()
    } else {
        app.document().data_sheet(id).map(CloneExternalDonorInfo::from_data_sheet)
    }
}

fn compatible_subcolumn_modes_for_clone(info: &CloneExternalDonorInfo, clear_y_values: bool, reps: usize) -> Vec<SubcolumnMode> {
    let mut modes = Vec::new();
    let current = info.subcolumn_mode;
    let allow_mode = |m: SubcolumnMode| {
        if !info.kind.allows_subcolumn_mode(m) {
            return false;
        }
        if !clear_y_values && current != Some(m) && (current.is_some_and(SubcolumnMode::is_pre_summarized) || m.is_pre_summarized()) {
            return false;
        }
        true
    };
    let raw_mode = SubcolumnMode::RawReplicates(reps.clamp_or_lo(1, 256));
    if allow_mode(raw_mode) {
        modes.push(raw_mode);
    }
    if allow_mode(SubcolumnMode::Single) {
        modes.push(SubcolumnMode::Single);
    }
    for &summary in SUMMARY_SUBCOLUMN_MODES {
        if allow_mode(summary) {
            modes.push(summary);
        }
    }
    modes
}

fn sync_clone_replicates_for_info(schema: &mut WelcomeSchemaDraft, info: &CloneExternalDonorInfo) {
    if let Some((count, _range)) = info_replicate_count(info) {
        schema.clone_override_replicates_count = count;
    }
    schema.clone_override_replicates = false;
    schema.clone_override_subcolumn_mode = None;
}

pub(in crate::egui_shell::welcome_hub) fn sync_clone_replicates_for_source(schema: &mut WelcomeSchemaDraft, ds: &DataSheet) {
    let info = CloneExternalDonorInfo::from_data_sheet(ds);
    sync_clone_replicates_for_info(schema, &info);
}

fn mode_display_label(locale: &str, mode: SubcolumnMode, reps: usize) -> String {
    match mode {
        SubcolumnMode::RawReplicates(_) => format!("Raw replicates (N = {reps})"),
        other => subcolumn_mode_label(locale, other).to_owned(),
    }
}

pub(in crate::egui_shell::welcome_hub) fn format_clone_pipeline_summary(doc: &ProjectDocument, schema: &WelcomeSchemaDraft, locale: &str) -> String {
    let override_suffix = schema
        .clone_source_sheet_id
        .as_ref()
        .and_then(|id| doc.data_sheet(id))
        .map(CloneExternalDonorInfo::from_data_sheet)
        .filter(|_| schema.clone_override_replicates)
        .and_then(|info| {
            let range = info_override_capability(&info, schema.clone_clear_values).ok()?;
            let reps = schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end());
            match schema.clone_override_subcolumn_mode {
                Some(m) if !matches!(m, SubcolumnMode::RawReplicates(_)) && info.kind != TableKind::Nested => {
                    Some(format!(" · {}", subcolumn_mode_label(locale, m)))
                }
                _ => Some(format!(" · {}: {}", tr_or_fallback(locale, "welcome.clone.replicates_count", "Replicates"), reps)),
            }
        })
        .unwrap_or_default();
    let title_suffix = match (schema.clone_clear_column_titles, schema.clone_clear_row_titles) {
        (true, true) => " · Clear col/row titles",
        (true, false) => " · Clear col titles",
        (false, true) => " · Clear row titles",
        (false, false) => "",
    };
    format!(
        "Links: {} · Data: {} · Analyses: {}{}{}",
        if schema.clone_include_downstream { "Preserve" } else { "Table only" },
        if schema.clone_clear_values { "Clear" } else { "Copy" },
        if schema.clone_rerun_analyses { "Re-run" } else { "Deferred" },
        title_suffix,
        override_suffix,
    )
}

pub(in crate::egui_shell::welcome_hub) fn ensure_clone_source_default(app: &UiApp, state: &mut WelcomeHubEguiState) {
    if state.clone_donor.external {
        let valid_ext = state.schema.clone_source_sheet_id.as_ref().is_some_and(|id| state.clone_donor.donors.iter().any(|d| &d.sheet_id == id));
        if !valid_ext {
            if let Some(first) = state.clone_donor.donors.first() {
                state.schema.clone_source_sheet_id = Some(first.sheet_id.clone());
                sync_clone_replicates_for_info(&mut state.schema, first);
            } else {
                state.schema.clone_source_sheet_id = None;
                state.schema.clone_override_replicates = false;
                state.schema.clone_override_subcolumn_mode = None;
            }
        }
        return;
    }
    let doc = app.document();
    let valid_existing = state.schema.clone_source_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some());
    if !valid_existing {
        let active_ds = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id));
        let chosen = active_ds.or_else(|| doc.data_sheets.first());
        state.schema.clone_source_sheet_id = chosen.map(|ds| ds.id.clone());
        if let Some(ds) = chosen {
            sync_clone_replicates_for_source(&mut state.schema, ds);
        } else {
            state.schema.clone_override_replicates = false;
            state.schema.clone_override_subcolumn_mode = None;
        }
    } else if let Some(ds) = state.schema.clone_source_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
        let info = CloneExternalDonorInfo::from_data_sheet(ds);
        match info_override_capability(&info, state.schema.clone_clear_values) {
            Ok(range) => {
                state.schema.clone_override_replicates_count = state.schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end());
            }
            Err(_) => {
                state.schema.clone_override_replicates = false;
            }
        }
    }
}

/// Build the `"sheet.clonePipeline"` wire JSON payload from current Welcome Hub state.
pub(in crate::egui_shell::welcome_hub) fn build_clone_pipeline_params(app: &UiApp, state: &mut WelcomeHubEguiState) -> Option<Value> {
    if state.clone_donor.external && state.clone_donor.path.is_none() {
        return None;
    }
    let src_id = state.schema.clone_source_sheet_id.as_ref()?.clone();
    let donor_info = active_clone_donor_info(app, state);
    let mut override_replicates: Option<usize> = None;
    let mut override_subcolumn_mode_slug: Option<&'static str> = None;

    if state.schema.clone_override_replicates
        && let Some(ref info) = donor_info
        && let Ok(range) = info_override_capability(info, state.schema.clone_clear_values)
    {
        let reps = state.schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end());
        let compatible = compatible_subcolumn_modes_for_clone(info, state.schema.clone_clear_values, reps);
        let chosen_mode = state
            .schema
            .clone_override_subcolumn_mode
            .map(|m| match m {
                SubcolumnMode::RawReplicates(_) => SubcolumnMode::RawReplicates(reps),
                other => other,
            })
            .filter(|m| compatible.contains(m));
        match chosen_mode {
            Some(SubcolumnMode::RawReplicates(n)) => {
                override_replicates = Some(n);
                if info.kind != TableKind::Nested {
                    override_subcolumn_mode_slug = Some(subcolumn_mode_slug(SubcolumnMode::RawReplicates(n)));
                }
            }
            Some(other) => {
                override_subcolumn_mode_slug = Some(subcolumn_mode_slug(other));
            }
            None if info.kind != TableKind::Column => {
                override_replicates = Some(reps);
            }
            None => {}
        }
    }
    if override_replicates.is_none() && override_subcolumn_mode_slug.is_none() {
        state.schema.clone_override_replicates = false;
    }

    let mut params = json!({
        "sheet_id": src_id.as_str(),
        "keep_x_values": state.schema.clone_keep_x,
        "clear_y_values": state.schema.clone_clear_values,
        "clear_column_titles": state.schema.clone_clear_column_titles,
        "clear_row_titles": state.schema.clone_clear_row_titles,
        "clone_analyses": state.schema.clone_include_downstream,
        "clone_graphs": state.schema.clone_include_downstream && state.schema.clone_graphs,
        "clone_layouts": state.schema.clone_include_downstream && state.schema.clone_layouts,
        "clear_results": !state.schema.clone_rerun_analyses,
    });
    if let Some(map) = params.as_object_mut() {
        if state.clone_donor.external
            && let Some(ref dp) = state.clone_donor.path
        {
            map.insert(String::from("donor_path"), json!(dp));
        }
        if let Some(reps) = override_replicates {
            map.insert(String::from("override_replicates"), json!(reps));
        }
        if let Some(slug) = override_subcolumn_mode_slug {
            map.insert(String::from("override_subcolumn_mode"), json!(slug));
        }
        let title_trim = state.schema.title.trim();
        if !title_trim.is_empty() {
            map.insert(String::from("title"), json!(title_trim));
        }
    }
    Some(params)
}

fn render_clone_donor_source_selector(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let half_w = ((cx.content_w - tokens.metrics.space_xs) * 0.5).clamp_or_lo(84.0, 148.0);

    ui.horizontal(|ui| {
        if render_pill_button(
            ui,
            half_w,
            tokens,
            cx.meta,
            LabelSpec::radio("welcome.clone.source.current", tr(locale, "clone.source_current"), !cx.state.clone_donor.external, enabled, z_layer),
        ) && enabled
            && cx.state.clone_donor.external
        {
            cx.intents.push(UiIntent::ClearDonorProjectFile { target: DonorPickerTarget::ClonePipeline });
        }
        if render_pill_button(
            ui,
            half_w,
            tokens,
            cx.meta,
            LabelSpec::radio("welcome.clone.source.external", tr(locale, "clone.source_external"), cx.state.clone_donor.external, enabled, z_layer),
        ) && enabled
            && !cx.state.clone_donor.external
        {
            cx.state.clone_donor.external = true;
            if cx.state.clone_donor.path.is_none() {
                cx.state.schema.clone_source_sheet_id = None;
            }
        }
    });

    if !cx.state.clone_donor.external {
        return;
    }

    ui.add_space(tokens.metrics.space_xs);

    let recents = recent_donor_project_files(cx.app);
    let selected_recent = cx
        .state
        .clone_donor
        .path
        .as_deref()
        .filter(|p| recents.iter().any(|r| r == p))
        .map_or_else(|| tr(locale, "clone.recent_placeholder").to_owned(), donor_file_basename);

    let mut picked_recent: Option<String> = None;
    let mut popup_items: Vec<(String, String, egui::Response, bool)> = Vec::new();
    let drop_w = cx.content_w.clamp_or_lo(140.0, 290.0);
    let dd = dropdown("welcome.clone.recent_project", selected_recent.as_str())
        .width(drop_w)
        .emphasized_border(true)
        .enabled(enabled && !recents.is_empty())
        .disabled_reason(recents.is_empty().then(|| tr(locale, "clone.no_recent").to_owned()))
        .accessible_name(tr(locale, "clone.recent_label"))
        .show_ui(ui, |ui| {
            for (idx, path) in recents.iter().enumerate() {
                let is_sel = cx.state.clone_donor.path.as_deref() == Some(path.as_str());
                let base = donor_file_basename(path);
                let resp = ui.add(egui_button(ui, &base, ButtonRole::Toggle, is_sel));
                let resp = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(path), TooltipMode::Standard);
                if resp.clicked() {
                    picked_recent = Some(path.clone());
                }
                popup_items.push((format!("welcome.clone.recent.{idx}"), base, resp, is_sel));
            }
        });
    let mut dd_entry = FrameInspectEntryInput::new("welcome.clone.recent_project", "combobox", tr(locale, "clone.recent_label"))
        .enabled(enabled && !recents.is_empty())
        .disabled_reason(recents.is_empty().then(|| tr(locale, "clone.no_recent")))
        .value(Some(json!(selected_recent)));
    dd_entry.z_layer = z_layer;
    cx.meta.record_response(ui, &dd.response, dd_entry);
    for (wid, label, resp, selected) in popup_items {
        let mut entry = FrameInspectEntryInput::new(&wid, "menuitem", &label).value(Some(json!({ "selected": selected })));
        entry.z_layer = ZLayer::ModalDropdown;
        cx.meta.record_response(ui, &resp, entry);
    }
    if let Some(path) = picked_recent {
        cx.intents.push(UiIntent::LoadDonorProjectFile { target: DonorPickerTarget::ClonePipeline, path });
    }

    ui.add_space(tokens.metrics.space_xs);

    let mut trigger_load = false;
    let prev_draft = cx.state.clone_donor.path_draft.clone();
    let edit_w = cx.content_w.clamp_or_lo(140.0, 290.0);
    let edit_resp = input_border_scope(ui, tokens, |ui| {
        ui.add_sized(
            Vec2::new(edit_w, tokens.metrics.min_hit_target_pt),
            singleline_text_edit(&mut cx.state.clone_donor.path_draft)
                .id(Id::unique("welcome.clone.donor_path"))
                .hint_text(tr(locale, "clone.file_hint")),
        )
    });
    let mut edit_entry = FrameInspectEntryInput::new("welcome.clone.donor_path", "textbox", tr(locale, "clone.file_hint"))
        .enabled(enabled)
        .value(Some(json!(cx.state.clone_donor.path_draft)));
    edit_entry.z_layer = z_layer;
    cx.meta.record_response(ui, &edit_resp, edit_entry);
    if cx.state.clone_donor.path_draft != prev_draft {
        cx.state.clone_donor.error = None;
    }
    if enabled && edit_resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        trigger_load = true;
    }

    ui.add_space(tokens.metrics.space_xs);
    let btn_w = ((cx.content_w - tokens.metrics.space_xs) * 0.5).clamp_or_lo(72.0, 128.0);
    let has_draft = !cx.state.clone_donor.path_draft.trim().is_empty();
    ui.horizontal(|ui| {
        if render_pill_button(
            ui,
            btn_w,
            tokens,
            cx.meta,
            LabelSpec {
                widget_id: "welcome.clone.donor_load",
                role: "button",
                a11y_role: egui::Role::Button,
                label: tr(locale, "clone.load_file"),
                command_id: None,
                selected: false,
                enabled: enabled && has_draft,
                disabled_reason: (!has_draft).then(|| tr(locale, "clone.file_hint")),
                z_layer,
            },
        ) && enabled
            && has_draft
        {
            trigger_load = true;
        }
        if render_pill_button(
            ui,
            btn_w,
            tokens,
            cx.meta,
            LabelSpec::button("welcome.clone.donor_browse", tr(locale, "clone.browse"), false, enabled, z_layer),
        ) && enabled
        {
            cx.intents.push(UiIntent::BrowseDonorProjectFile { target: DonorPickerTarget::ClonePipeline });
        }
    });

    if trigger_load && has_draft {
        cx.intents.push(UiIntent::LoadDonorProjectFile {
            target: DonorPickerTarget::ClonePipeline,
            path: cx.state.clone_donor.path_draft.trim().to_owned(),
        });
    }

    if let Some(ref err) = cx.state.clone_donor.error {
        ui.add_space(tokens.metrics.space_xxs);
        ui.label(egui::RichText::new(format!("! {err}")).small().color(tokens.error));
    } else if let Some(ref loaded) = cx.state.clone_donor.path {
        ui.add_space(tokens.metrics.space_xxs);
        let base = donor_file_basename(loaded);
        let msg = tr(locale, "clone.external_loaded").replace("{file}", &base);
        let loaded_resp = ui.label(egui::RichText::new(msg).small().color(tokens.text_muted));
        let _ = show_tooltip_with_mode(&loaded_resp, tokens, TooltipSpec::new(loaded.as_str()), TooltipMode::Standard);
    } else {
        ui.add_space(tokens.metrics.space_xxs);
        ui.label(egui::RichText::new(tr(locale, "clone.external_pick_prompt")).small().color(tokens.text_muted));
    }
}

pub(super) fn render_middle_clone_pipeline(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;

    render_clipped_text_label(
        ui,
        "welcome.clone.heading",
        tr(locale, "welcome.clone.heading"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        cx.meta,
    );
    ui.add_space(4.0);

    render_clone_donor_source_selector(ui, cx);
    ui.add_space(tokens.metrics.space_xs);

    if cx.state.clone_donor.external {
        if cx.state.clone_donor.donors.is_empty() {
            if cx.state.clone_donor.path.is_some() {
                render_plain_clipped_label(
                    ui,
                    tr(locale, "clone.external_no_donors"),
                    FontId::proportional(tokens.metrics.font_ui_small_pt),
                    tokens.text_muted,
                );
            }
            return;
        }
        render_plain_clipped_label(ui, tr(locale, "welcome.clone.source"), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
        let donors = cx.state.clone_donor.donors.clone();
        for donor in &donors {
            let selected = cx.state.schema.clone_source_sheet_id.as_ref() == Some(&donor.sheet_id);
            let wid = format!("welcome.clone.source.{}", donor.sheet_id.as_str());
            if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(&wid, &donor.title, selected, enabled, z_layer))
                && enabled
                && cx.state.schema.clone_source_sheet_id.as_ref() != Some(&donor.sheet_id)
            {
                cx.state.schema.clone_source_sheet_id = Some(donor.sheet_id.clone());
                sync_clone_replicates_for_info(&mut cx.state.schema, donor);
            }
            ui.add_space(2.0);
        }
    } else {
        if cx.app.document().data_sheets.is_empty() {
            render_plain_clipped_label(
                ui,
                "Create or open a Data table before cloning a pipeline.",
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
            );
            return;
        }

        render_plain_clipped_label(ui, tr(locale, "welcome.clone.source"), FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
        for ds in &cx.app.document().data_sheets {
            let selected = cx.state.schema.clone_source_sheet_id.as_ref() == Some(&ds.id);
            let wid = format!("welcome.clone.source.{}", ds.id.as_str());
            let title = doc_sheet_title(cx.app.document(), &ds.id).unwrap_or(ds.id.as_str()).to_owned();
            if render_pill_button(ui, content_w, tokens, cx.meta, LabelSpec::radio(&wid, &title, selected, enabled, z_layer))
                && enabled
                && cx.state.schema.clone_source_sheet_id.as_ref() != Some(&ds.id)
            {
                cx.state.schema.clone_source_sheet_id = Some(ds.id.clone());
                sync_clone_replicates_for_source(&mut cx.state.schema, ds);
            }
            ui.add_space(2.0);
        }
    }

    ui.add_space(6.0);
    render_title_field(ui, cx, "Cloned Run");

    ui.add_space(6.0);
    let summary = format_clone_pipeline_summary(cx.app.document(), &cx.state.schema, locale);
    render_plain_clipped_label(ui, &summary, FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_muted);
    ui.add_space(4.0);

    if render_pill_button(
        ui,
        content_w.min(180.0),
        tokens,
        cx.meta,
        LabelSpec::button("welcome.btn.clone_options", "Clone Options", cx.state.clone_options_open, enabled, z_layer),
    ) && enabled
    {
        cx.state.clone_options_snapshot = Some(cx.state.schema.clone());
        cx.state.clone_options_open = true;
    }
}

pub(in crate::egui_shell::welcome_hub) fn render_clone_options_submodal(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
) -> Option<Rect> {
    let ctx = ui.ctx();
    let locale = &app.locale;
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 24.0).clamp_or_lo(260.0, 440.0);
    let modal_h = (screen.height() - 24.0).clamp_or_lo(240.0, 500.0);

    if enabled && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if let Some(snap) = state.clone_options_snapshot.take() {
            state.schema = snap;
        }
        state.clone_options_open = false;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        return None;
    }

    let z = ZLayer::ModalDialog;
    let mut spec = ModalShellSpec::new(Id::unique("welcome_clone_options_modal"), "welcome.clone_modal", "Clone Options");
    spec.scroll_id_salt = Some(Id::unique("welcome_clone_options_scroll"));
    spec.min_size = Vec2::new(modal_w, 0.0);
    spec.max_size = Vec2::new(modal_w, modal_h);
    spec.render_default_title = false;
    spec.show_close_x = false;
    spec.post_header_space = tokens.metrics.space_xs;
    spec.scroll_mode = ModalScrollMode::Vertical { drag_scroll: true, gutter_pt: 0.0, always_visible: false };
    spec.scroll_max_height = Some((modal_h - 86.0).max(96.0));
    spec.footer_separator = true;
    spec.constrain_to_screen = true;

    let mut cancel_clicked = false;
    let mut ok_clicked = false;
    let mut shared = (&mut *state, &mut cancel_clicked, &mut ok_clicked);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |ui, meta, _| {
            render_clipped_text_label(
                ui,
                "welcome.clone_modal.heading",
                "Clone Options",
                crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens),
                tokens.text_strong,
                z,
                meta,
            );
        },
        |ui, _w, _h, meta, (state, _, _)| {
            let downstream_en = enabled && state.schema.clone_include_downstream;
            let graphs_reason =
                (!downstream_en).then_some(if !enabled { "Blocked by modal" } else { "Enable Preserve linked analyses to clone downstream graphs" });
            let layouts_reason =
                (!downstream_en).then_some(if !enabled { "Blocked by modal" } else { "Enable Preserve linked analyses to clone page layouts" });
            let rerun_reason = (!downstream_en).then_some(if !enabled {
                "Blocked by modal"
            } else {
                "Enable Preserve linked analyses to re-run analyses immediately"
            });
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.preserve_links",
                tr(locale, "welcome.clone.analyses"),
                &mut state.schema.clone_include_downstream,
                (enabled, (!enabled).then_some("Blocked by modal"), z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.graphs",
                tr(locale, "welcome.clone.graphs"),
                &mut state.schema.clone_graphs,
                (downstream_en, graphs_reason, z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.layouts",
                tr(locale, "welcome.clone.layouts"),
                &mut state.schema.clone_layouts,
                (downstream_en, layouts_reason, z),
            );

            ui.add_space(tokens.metrics.space_md);
            let row_w = (ui.available_width() - tokens.metrics.space_md).max(120.0);
            let data_opts =
                [(0, "welcome.clone.copy_data", "Copy existing data"), (1, "welcome.clone.clear_data", tr(locale, "welcome.clone.clear_y"))];
            if let Some(choice) =
                render_radio_list(ui, row_w, tokens, meta, &data_opts, usize::from(state.schema.clone_clear_values), (enabled, z, 2.0))
            {
                state.schema.clone_clear_values = choice == 1;
            }

            ui.add_space(tokens.metrics.space_xxs);
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.keep_x",
                tr(locale, "welcome.clone.keep_x"),
                &mut state.schema.clone_keep_x,
                (enabled, (!enabled).then_some("Blocked by modal"), z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.clear_column_titles",
                tr(locale, "clone.opt.clear_column_titles"),
                &mut state.schema.clone_clear_column_titles,
                (enabled, (!enabled).then_some("Blocked by modal"), z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.clear_row_titles",
                tr(locale, "clone.opt.clear_row_titles"),
                &mut state.schema.clone_clear_row_titles,
                (enabled, (!enabled).then_some("Blocked by modal"), z),
            );
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.rerun_analyses",
                "Re-run analyses immediately",
                &mut state.schema.clone_rerun_analyses,
                (downstream_en, rerun_reason, z),
            );

            ui.add_space(tokens.metrics.space_xs);
            let donor_info = active_clone_donor_info(app, state);
            let override_cap = match donor_info.as_ref() {
                Some(info) => info_override_capability(info, state.schema.clone_clear_values),
                None => Err("Select a Data table to clone"),
            };
            let (override_allowed, override_range, override_disabled_reason) = match override_cap {
                Ok(range) => (true, range, (!enabled).then_some("Blocked by modal")),
                Err(reason) => {
                    state.schema.clone_override_replicates = false;
                    (false, 1..=256, Some(reason))
                }
            };
            let override_checkbox_enabled = enabled && override_allowed;
            render_check_toggle_mut(
                ui,
                tokens,
                meta,
                "welcome.clone.override_replicates",
                tr(locale, "clone.opt.override_subcolumns"),
                &mut state.schema.clone_override_replicates,
                (override_checkbox_enabled, override_disabled_reason, z),
            );

            let reps_clamped = state.schema.clone_override_replicates_count.clamp_or_lo(*override_range.start(), *override_range.end());
            let mut mode_uses_replicates = true;
            let show_replicate_stepper = donor_info.as_ref().is_none_or(|info| info.kind != TableKind::Column);
            if !state.schema.clone_override_replicates {
                state.schema.clone_override_subcolumn_mode = None;
            }
            if let Some(ref info) = donor_info
                && info.kind != TableKind::Nested
            {
                let modes = compatible_subcolumn_modes_for_clone(info, state.schema.clone_clear_values, reps_clamped);
                if !modes.is_empty() {
                    let selected_mode = state
                        .schema
                        .clone_override_subcolumn_mode
                        .map(|m| match m {
                            SubcolumnMode::RawReplicates(_) => SubcolumnMode::RawReplicates(reps_clamped),
                            other => other,
                        })
                        .filter(|m| modes.contains(m))
                        .unwrap_or_else(|| modes[0]);
                    if state.schema.clone_override_replicates {
                        state.schema.clone_override_subcolumn_mode = Some(selected_mode);
                    }
                    mode_uses_replicates = matches!(selected_mode, SubcolumnMode::RawReplicates(_));

                    let mode_dropdown_enabled = override_checkbox_enabled && state.schema.clone_override_replicates;
                    let selected_lbl = mode_display_label(locale, selected_mode, reps_clamped);
                    let mut picked_mode: Option<SubcolumnMode> = None;
                    let mut popup_items: Vec<(String, String, egui::Response, bool)> = Vec::new();
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr(locale, "clone.opt.subcolumn_mode")).color(tokens.text_muted));
                        let drop_w = (ui.available_width() - tokens.metrics.space_xs).clamp_or_lo(140.0, 220.0);
                        let dd = dropdown("welcome.clone.override_subcolumn_mode", selected_lbl.as_str())
                            .width(drop_w)
                            .emphasized_border(true)
                            .enabled(mode_dropdown_enabled)
                            .disabled_reason(override_disabled_reason.map(str::to_owned))
                            .accessible_name(tr(locale, "clone.opt.subcolumn_mode"))
                            .show_ui(ui, |ui| {
                                for &m in &modes {
                                    let is_sel = m == selected_mode;
                                    let lbl = mode_display_label(locale, m, reps_clamped);
                                    let resp = ui.add(egui_button(ui, &lbl, ButtonRole::Toggle, is_sel));
                                    if resp.clicked() {
                                        picked_mode = Some(m);
                                    }
                                    popup_items.push((format!("welcome.clone.subcolumn_mode.{}", subcolumn_mode_slug(m)), lbl, resp, is_sel));
                                }
                            });
                        let mut dd_entry =
                            FrameInspectEntryInput::new("welcome.clone.override_subcolumn_mode", "combobox", tr(locale, "clone.opt.subcolumn_mode"))
                                .enabled(mode_dropdown_enabled)
                                .disabled_reason(override_disabled_reason)
                                .value(Some(json!(subcolumn_mode_slug(selected_mode))));
                        dd_entry.z_layer = z;
                        meta.record_response(ui, &dd.response, dd_entry);
                    });
                    for (wid, lbl, resp, is_sel) in popup_items {
                        let mut entry = FrameInspectEntryInput::new(&wid, "menuitem", &lbl).value(Some(json!({ "selected": is_sel })));
                        entry.z_layer = ZLayer::ModalDropdown;
                        meta.record_response(ui, &resp, entry);
                    }
                    if let Some(next_mode) = picked_mode {
                        state.schema.clone_override_subcolumn_mode = Some(next_mode);
                        mode_uses_replicates = matches!(next_mode, SubcolumnMode::RawReplicates(_));
                    }
                    if !state.schema.clone_clear_values && matches!(info.kind, TableKind::Xy | TableKind::Grouped) {
                        ui.label(egui::RichText::new(tr(locale, "clone.opt.subcolumn_need_clear_y")).small().color(tokens.text_muted));
                    }
                } else {
                    mode_uses_replicates = false;
                }
            }

            if show_replicate_stepper {
                let stepper_enabled = override_checkbox_enabled && state.schema.clone_override_replicates && mode_uses_replicates;
                state.schema.clone_override_replicates_count = render_usize_stepper(
                    ui,
                    tokens,
                    meta,
                    StepperSpec {
                        widget_id: "welcome.clone.override_replicates_count",
                        label: tr_or_fallback(locale, "welcome.clone.replicates_count", "Replicates"),
                        value: reps_clamped,
                        range: override_range,
                        enabled: stepper_enabled,
                        z_layer: z,
                    },
                );
                if matches!(state.schema.clone_override_subcolumn_mode, Some(SubcolumnMode::RawReplicates(_))) {
                    state.schema.clone_override_subcolumn_mode = Some(SubcolumnMode::RawReplicates(state.schema.clone_override_replicates_count));
                }
            }
        },
        |ui, meta, (_, cancel_clicked, ok_clicked)| {
            ui.add_space(tokens.metrics.space_xs);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if render_action_button(
                    ui,
                    tokens,
                    meta,
                    ActionButtonSpec {
                        max_w: 92.0,
                        primary: true,
                        enabled,
                        label: tr(locale, "btn.ok"),
                        widget_id: "welcome.clone_modal.apply",
                        command_id: None,
                        disabled_reason: (!enabled).then_some("Blocked by modal"),
                        z_layer: z,
                    },
                ) && enabled
                {
                    **ok_clicked = true;
                }
                ui.add_space(tokens.metrics.space_md);
                if render_action_button(
                    ui,
                    tokens,
                    meta,
                    ActionButtonSpec {
                        max_w: 92.0,
                        primary: false,
                        enabled,
                        label: tr(locale, "btn.cancel"),
                        widget_id: "welcome.clone_modal.close",
                        command_id: None,
                        disabled_reason: (!enabled).then_some("Blocked by modal"),
                        z_layer: z,
                    },
                ) && enabled
                {
                    **cancel_clicked = true;
                }
            });
        },
    );

    if enabled && (out.backdrop_clicked || cancel_clicked) {
        if let Some(snap) = state.clone_options_snapshot.take() {
            state.schema = snap;
        }
        state.clone_options_open = false;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    } else if enabled
        && (ok_clicked || (!ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)))
    {
        state.clone_options_snapshot = None;
        state.clone_options_open = false;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    out.capture.dialog_rect_pt
}
