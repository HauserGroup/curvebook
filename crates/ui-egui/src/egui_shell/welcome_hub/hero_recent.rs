//! Welcome Hub header brand, left mode rail, recent files/folders, Open File pane, and footer dispatch (`§8.1`, `R15.3`).

use curvebook_math::SafeClamp;
use egui::{Align, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, StrokeKind};
use serde_json::json;

use super::gallery::{
    STARTER_TEMPLATES, apply_archetype_selection, build_empty_create_params, build_starter_template_bytes, clone_override_replicates_capability,
    dispatch_sample_by_index, ensure_clone_source_default,
};
use super::{
    ActionButtonSpec, LabelSpec, TextEditSpec, WelcomeFooterCtx, WelcomeHubEguiState, WelcomeImportSource, WelcomeLeftMode, WelcomeMiddleCtx,
    begin_pending_open, clear_pending_open, render_action_button, render_clipped_text_edit, render_clipped_text_label, render_glyph_row_button,
    render_pill_button, render_recent_pill_button, render_wrapped_status_text,
};
use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::SAMPLE_FIXTURES;

pub(super) fn render_card_header(ui: &mut egui::Ui, app: &UiApp, tokens: &Tokens, z_layer: ZLayer, meta: &mut FrameInspectMeta) {
    let title_txt = tr(&app.locale, "welcome.title");
    let sub_txt = tr(&app.locale, "welcome.subtitle");
    let avail_w = ui.available_width();
    ui.horizontal_centered(|ui| {
        let mark_size = crate::egui_shell::brand::WELCOME_MARK_SIZE;
        let (mark_rect, _) = ui.allocate_exact_size(mark_size, Sense::hover());
        crate::egui_shell::brand::paint_mark(ui, mark_rect);
        let text_w = (avail_w - mark_size.x - ui.spacing().item_spacing.x).max(80.0);
        ui.vertical(|ui| {
            ui.set_max_width(text_w);
            render_clipped_text_label(
                ui,
                "welcome.header.title",
                title_txt,
                FontId::proportional(tokens.metrics.font_ui_title_pt),
                tokens.text_strong,
                z_layer,
                meta,
            );
            render_clipped_text_label(
                ui,
                "welcome.header.subtitle",
                sub_txt,
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_muted,
                z_layer,
                meta,
            );
        });
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RailModeGlyph {
    Open,
    Import,
    NewTable,
    SampleData,
    Reuse,
}

pub(super) fn render_left_rail(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    enabled: bool,
    z_layer: ZLayer,
    meta: &mut FrameInspectMeta,
) {
    let locale = &app.locale;
    let outer = ui.max_rect();
    ui.painter().rect_filled(outer, CornerRadius::same(tokens.metrics.radius_lg), tokens.panel_bg);
    ui.painter().rect_stroke(outer, CornerRadius::same(tokens.metrics.radius_lg), Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
    let inner = outer.shrink(6.0);
    let mut rail_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
    rail_ui.set_clip_rect(inner);
    super::super::ui_kit::apply_platform_scroll_style(&mut rail_ui, tokens);

    let max_w = inner.width().max(72.0);
    let has_data = !app.document().data_sheets.is_empty();
    egui::ScrollArea::vertical().id_salt("welcome_left_rail_scroll").auto_shrink([false, false]).show(&mut rail_ui, |ui| {
        let row_w = (ui.available_width() - 12.0).clamp_or_lo(64.0, max_w);
        render_clipped_text_label(
            ui,
            "welcome.rail.start",
            tr(locale, "welcome.rail.start"),
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_muted,
            z_layer,
            meta,
        );
        ui.add_space(tokens.metrics.space_xs);

        // 1. Open
        let open_sel = matches!(state.left_mode, WelcomeLeftMode::OpenFile);
        if render_rail_mode_button(
            ui,
            row_w,
            RailModeGlyph::Open,
            tokens,
            meta,
            LabelSpec::tab("welcome.action.open_existing", tr(locale, "menu.file.open"), open_sel, enabled, z_layer).command("project.open"),
        ) && enabled
        {
            clear_pending_open(state);
            state.left_mode = WelcomeLeftMode::OpenFile;
            state.open_file_error = None;
        }
        ui.add_space(tokens.metrics.space_xxs);

        // 2. Import
        let import_sel = matches!(state.left_mode, WelcomeLeftMode::ImportData);
        if render_rail_mode_button(
            ui,
            row_w,
            RailModeGlyph::Import,
            tokens,
            meta,
            LabelSpec::tab("welcome.mode.import", tr(locale, "menu.file.import"), import_sel, enabled, z_layer),
        ) && enabled
        {
            clear_pending_open(state);
            state.left_mode = WelcomeLeftMode::ImportData;
            state.open_file_error = None;
        }
        ui.add_space(tokens.metrics.space_xxs);

        // 3. New Data Table
        let new_table_sel = matches!(state.left_mode, WelcomeLeftMode::NewTableArchetype(_));
        if render_rail_mode_button(
            ui,
            row_w,
            RailModeGlyph::NewTable,
            tokens,
            meta,
            LabelSpec::tab("welcome.mode.new_table", tr(locale, "welcome.mode.new_table"), new_table_sel, enabled, z_layer),
        ) && enabled
        {
            apply_archetype_selection(state, state.schema.archetype);
        }
        ui.add_space(tokens.metrics.space_xxs);

        // 4. Sample Data
        let sample_sel = matches!(state.left_mode, WelcomeLeftMode::SampleData);
        if render_rail_mode_button(
            ui,
            row_w,
            RailModeGlyph::SampleData,
            tokens,
            meta,
            LabelSpec::tab("welcome.mode.sample_data", tr(locale, "welcome.mode.sample_data"), sample_sel, enabled, z_layer),
        ) && enabled
        {
            clear_pending_open(state);
            state.left_mode = WelcomeLeftMode::SampleData;
            state.sample_error = None;
        }

        ui.add_space(tokens.metrics.space_md);
        ui.painter().hline(ui.available_rect_before_wrap().x_range(), ui.cursor().top(), Stroke::new(1.0, tokens.divider));
        ui.add_space(tokens.metrics.space_md);

        // 5. Reuse an Analysis (groups New from Template + Clone Pipeline)
        let reuse_sel = matches!(state.left_mode, WelcomeLeftMode::StarterTemplates | WelcomeLeftMode::ClonePipeline);
        if render_rail_mode_button(
            ui,
            row_w,
            RailModeGlyph::Reuse,
            tokens,
            meta,
            LabelSpec::tab("welcome.mode.reuse", tr(locale, "welcome.mode.reuse"), reuse_sel, enabled, z_layer),
        ) && enabled
        {
            clear_pending_open(state);
            if !reuse_sel {
                if state.reuse_prefers_clone && has_data {
                    state.left_mode = WelcomeLeftMode::ClonePipeline;
                    ensure_clone_source_default(app, state);
                } else {
                    state.left_mode = WelcomeLeftMode::StarterTemplates;
                }
            }
            state.template_error = None;
        }
    });
}

fn recent_entry_leaf_name(raw_path: &str) -> String {
    let is_win = raw_path.starts_with(r"\\")
        || (raw_path.len() >= 3
            && raw_path.as_bytes()[0].is_ascii_alphabetic()
            && raw_path.as_bytes()[1] == b':'
            && matches!(raw_path.as_bytes()[2], b'\\' | b'/'));
    if is_win {
        let trimmed = raw_path.trim_end_matches(['\\', '/']);
        if let Some(idx) = trimmed.rfind(['\\', '/'])
            && let Some(name) = trimmed.get(idx + 1..)
            && !name.is_empty()
        {
            return name.to_owned();
        }
        return raw_path.to_owned();
    }
    std::path::Path::new(raw_path).file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).map_or_else(|| raw_path.to_owned(), str::to_owned)
}

fn recent_entry_parent_hint(raw_path: &str) -> Option<String> {
    let is_win = raw_path.starts_with(r"\\")
        || (raw_path.len() >= 3
            && raw_path.as_bytes()[0].is_ascii_alphabetic()
            && raw_path.as_bytes()[1] == b':'
            && matches!(raw_path.as_bytes()[2], b'\\' | b'/'));
    let parent = if is_win {
        let trimmed = raw_path.trim_end_matches(['\\', '/']);
        let idx = trimmed.rfind(['\\', '/'])?;
        let p = trimmed.get(..idx)?;
        if p.len() == 2 && p.as_bytes()[1] == b':' { format!("{p}\\") } else { p.to_owned() }
    } else {
        std::path::Path::new(raw_path).parent()?.to_str()?.to_owned()
    };
    if parent.is_empty() {
        return None;
    }
    let leaf = recent_entry_leaf_name(&parent);
    if leaf.is_empty() { Some(parent) } else { Some(leaf) }
}

/// Build display labels for visible recent entries, appending the parent folder name whenever
/// two entries share the same basename (`PR118-05`).
fn recent_entry_display_labels(paths: &[String]) -> Vec<String> {
    let leaves: Vec<String> = paths.iter().map(|p| recent_entry_leaf_name(p)).collect();
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for leaf in &leaves {
        *counts.entry(leaf.to_ascii_lowercase()).or_insert(0) += 1;
    }
    paths
        .iter()
        .zip(leaves)
        .map(|(path, leaf)| {
            if counts.get(&leaf.to_ascii_lowercase()).copied().unwrap_or(0) > 1
                && let Some(parent) = recent_entry_parent_hint(path)
            {
                format!("{leaf} — {parent}")
            } else {
                leaf
            }
        })
        .collect()
}

fn dispatch_open_file_path(app: &UiApp, state: &mut WelcomeHubEguiState, raw_path: &str, frame_nr: u64, intents: &mut PendingUiIntents) {
    let open_path = match app.session().path_policy() {
        curvebook_engine::ExternalPathPolicy::Unconstrained => raw_path.to_owned(),
        curvebook_engine::ExternalPathPolicy::RejectExternal => {
            state.open_file_error = Some(String::from("External file access is disabled by host security policy."));
            return;
        }
        curvebook_engine::ExternalPathPolicy::Workdir(guard) => match guard.resolve(raw_path) {
            Ok(resolved) => resolved.to_string_lossy().into_owned(),
            Err(err) => {
                state.open_file_error = Some(err.to_string());
                return;
            }
        },
    };
    state.open_file_error = None;
    begin_pending_open(app, state, frame_nr, false);
    intents.push_engine("project.open", json!({ "path": open_path }));
}

fn render_recent_items_section(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>, enabled: bool) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let recents = cx.app.recent_items();

    ui.add_space(10.0);
    if recents.is_empty() {
        render_clipped_text_label(
            ui,
            "welcome.open.recent_empty",
            tr(locale, "welcome.open.recent_empty"),
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_muted,
            z_layer,
            cx.meta,
        );
        return;
    }

    let mut chosen_file: Option<String> = None;
    let mut chosen_folder: Option<String> = None;

    if !recents.files.is_empty() {
        ui.horizontal(|ui| {
            render_clipped_text_label(
                ui,
                "welcome.open.recent_files.heading",
                tr(locale, "welcome.open.recent_files"),
                FontId::proportional(tokens.metrics.font_ui_small_pt),
                tokens.text_strong,
                z_layer,
                cx.meta,
            );
            ui.add_space(8.0);
            if render_pill_button(
                ui,
                64.0,
                tokens,
                cx.meta,
                LabelSpec {
                    widget_id: "welcome.open.recent_clear",
                    role: "button",
                    a11y_role: egui::Role::Button,
                    label: tr(locale, "welcome.open.recent_clear"),
                    command_id: None,
                    selected: false,
                    enabled: cx.enabled,
                    disabled_reason: None,
                    z_layer,
                },
            ) && cx.enabled
            {
                cx.intents.push(UiIntent::ClearRecentItems);
            }
        });
        ui.add_space(4.0);
        let visible_files: Vec<String> = recents.files.iter().take(6).cloned().collect();
        let file_labels = recent_entry_display_labels(&visible_files);
        for (idx, (path, label)) in visible_files.iter().zip(file_labels.iter()).enumerate() {
            let wid = format!("welcome.open.recent_file.{idx}");
            let a11y_label = format!("{label} ({path})");
            let clicked = render_recent_pill_button(
                ui,
                (content_w - 8.0).max(120.0),
                tokens,
                cx.meta,
                LabelSpec {
                    widget_id: &wid,
                    role: "button",
                    a11y_role: egui::Role::Button,
                    label,
                    command_id: None,
                    selected: cx.state.open_file_path_draft.trim() == path,
                    enabled,
                    disabled_reason: None,
                    z_layer,
                },
                path,
                &a11y_label,
            );
            if clicked && enabled {
                chosen_file = Some(path.clone());
            }
            ui.add_space(2.0);
        }
    }

    if !recents.folders.is_empty() {
        ui.add_space(6.0);
        render_clipped_text_label(
            ui,
            "welcome.open.recent_folders.heading",
            tr(locale, "welcome.open.recent_folders"),
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            tokens.text_strong,
            z_layer,
            cx.meta,
        );
        ui.add_space(4.0);
        let visible_folders: Vec<String> = recents.folders.iter().take(4).cloned().collect();
        let folder_labels = recent_entry_display_labels(&visible_folders);
        for (idx, (folder, label)) in visible_folders.iter().zip(folder_labels.iter()).enumerate() {
            let wid = format!("welcome.open.recent_folder.{idx}");
            let a11y_label = format!("{label} ({folder})");
            let clicked = render_recent_pill_button(
                ui,
                (content_w - 8.0).max(120.0),
                tokens,
                cx.meta,
                LabelSpec {
                    widget_id: &wid,
                    role: "button",
                    a11y_role: egui::Role::Button,
                    label,
                    command_id: None,
                    selected: cx.state.open_file_path_draft.trim() == folder,
                    enabled,
                    disabled_reason: None,
                    z_layer,
                },
                folder,
                &a11y_label,
            );
            if clicked && enabled {
                chosen_folder = Some(folder.clone());
            }
            ui.add_space(2.0);
        }
    }

    if let Some(path) = chosen_file {
        cx.state.open_file_path_draft = path.clone();
        dispatch_open_file_path(cx.app, cx.state, &path, ui.ctx().cumulative_frame_nr(), cx.intents);
    } else if let Some(folder) = chosen_folder {
        cx.state.open_file_path_draft = folder.clone();
        cx.state.open_file_error = None;
        cx.state.open_file_request_count = cx.state.open_file_request_count.saturating_add(1);
        begin_pending_open(cx.app, cx.state, ui.ctx().cumulative_frame_nr(), false);
        cx.intents.push(UiIntent::OpenProjectFile { initial_directory: Some(folder) });
    }
}

pub(super) fn render_middle_open_file(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>) {
    let locale = cx.app.locale.as_str();
    let tokens = cx.tokens;
    let external_rejected = matches!(cx.app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);
    let enabled = cx.enabled && !external_rejected;
    let z_layer = cx.z_layer;
    let content_w = cx.content_w;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;

    render_clipped_text_label(
        ui,
        "welcome.open.heading",
        tr(locale, "menu.file.open"),
        FontId::proportional(tokens.metrics.font_ui_body_pt),
        tokens.text_strong,
        z_layer,
        meta,
    );
    ui.add_space(4.0);
    render_clipped_text_label(
        ui,
        "welcome.open.subtitle",
        tr(locale, "welcome.open.subtitle"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
        z_layer,
        meta,
    );
    ui.add_space(6.0);
    let prev_draft = state.open_file_path_draft.clone();
    render_clipped_text_edit(
        ui,
        &mut state.open_file_path_draft,
        tokens,
        meta,
        TextEditSpec {
            widget_id: "welcome.input.open_path",
            label: tr(locale, "welcome.open.path_label"),
            hint: tr(locale, "welcome.open.path_placeholder"),
            width: (content_w - 8.0).max(80.0),
            enabled,
            z_layer,
        },
    );
    if state.open_file_path_draft != prev_draft {
        state.open_file_error = None;
    }
    if external_rejected {
        ui.add_space(4.0);
        render_wrapped_status_text(
            ui,
            "welcome.open.policy_notice",
            "External file access is disabled by host security policy.",
            tokens.text_muted,
            false,
            z_layer,
            meta,
        );
    }
    if let Some(err_msg) = state.open_file_error.as_deref() {
        ui.add_space(4.0);
        render_wrapped_status_text(ui, "welcome.open.error", err_msg, tokens.link_red, true, z_layer, meta);
    }
    render_recent_items_section(ui, cx, enabled);
}

pub(super) fn render_card_footer(ui: &mut egui::Ui, cx: &mut WelcomeFooterCtx<'_>) {
    let app = cx.app;
    let locale = &app.locale;
    let tokens = cx.tokens;
    let enabled = cx.enabled;
    let cancel_visible = cx.cancel_visible;
    let z_layer = cx.z_layer;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;

    ui.horizontal(|ui| {
        if cancel_visible
            && render_action_button(
                ui,
                tokens,
                meta,
                ActionButtonSpec {
                    max_w: 92.0,
                    primary: false,
                    enabled,
                    label: tr(locale, "btn.cancel"),
                    widget_id: "welcome.action.cancel",
                    command_id: None,
                    disabled_reason: None,
                    z_layer,
                },
            )
            && enabled
        {
            clear_pending_open(state);
            intents.push(UiIntent::SetLauncherOpen { open: false });
        }

        let external_rejected = matches!(app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);
        let (cta_id, cta_label, cta_cmd, cta_enabled, disabled_reason) = match state.left_mode {
            WelcomeLeftMode::OpenFile => (
                "welcome.btn.open_file",
                tr(locale, "menu.file.open"),
                Some("project.open"),
                enabled && !external_rejected,
                external_rejected.then_some("External file access is disabled by host security policy"),
            ),
            WelcomeLeftMode::ImportData => {
                let blocked = external_rejected && state.import_source.requires_external_file();
                (
                    "welcome.btn.import",
                    tr(locale, "menu.file.import"),
                    state.import_source.command_id(),
                    enabled && !blocked,
                    blocked.then_some("External file access is disabled by host security policy"),
                )
            }
            WelcomeLeftMode::NewTableArchetype(_) => {
                ("welcome.btn.create", tr(locale, "welcome.btn.create_table"), Some("sheet.createData"), enabled, None)
            }
            WelcomeLeftMode::SampleData => {
                let has_fixture = !SAMPLE_FIXTURES.is_empty();
                (
                    "welcome.btn.create",
                    tr(locale, "welcome.btn.load_sample"),
                    Some("sheet.createData"),
                    enabled && has_fixture,
                    (!has_fixture).then(|| tr(locale, "welcome.sample.unavailable")),
                )
            }
            WelcomeLeftMode::StarterTemplates => {
                ("welcome.btn.create", tr(locale, "welcome.btn.instantiate_template"), Some("project.instantiateTemplate"), enabled, None)
            }
            WelcomeLeftMode::ClonePipeline => {
                let has_src = state.schema.clone_source_sheet_id.is_some();
                (
                    "welcome.btn.create",
                    tr(locale, "welcome.btn.clone_pipeline"),
                    Some("sheet.clonePipeline"),
                    enabled && has_src,
                    (!has_src).then_some("Select a Data table to clone"),
                )
            }
        };

        let btn_w = ui.available_width().clamp_or_lo(72.0_f32.min(ui.available_width().max(48.0)), 196.0);
        if ui.available_width() > btn_w {
            ui.add_space(ui.available_width() - btn_w);
        }
        if render_action_button(
            ui,
            tokens,
            meta,
            ActionButtonSpec {
                max_w: btn_w,
                primary: true,
                enabled: cta_enabled,
                label: cta_label,
                widget_id: cta_id,
                command_id: cta_cmd,
                disabled_reason,
                z_layer,
            },
        ) && cta_enabled
        {
            dispatch_welcome_primary_action(app, state, ui.ctx().cumulative_frame_nr(), intents);
        }
    });
}

pub(super) fn dispatch_welcome_primary_action(app: &UiApp, state: &mut WelcomeHubEguiState, frame_nr: u64, intents: &mut PendingUiIntents) {
    match state.left_mode {
        WelcomeLeftMode::OpenFile => {
            if matches!(app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal) {
                state.open_file_error = Some(String::from("External file access is disabled by host security policy."));
                return;
            }
            let trimmed = state.open_file_path_draft.trim().to_owned();
            let is_ordinary_folder = !trimmed.is_empty()
                && (app.recent_items().folders.iter().any(|f| f == &trimmed)
                    || (std::path::Path::new(&trimmed).is_dir() && !std::path::Path::new(&trimmed).join("manifest.json").is_file()));
            if trimmed.is_empty() || is_ordinary_folder {
                state.open_file_error = None;
                state.open_file_request_count = state.open_file_request_count.saturating_add(1);
                begin_pending_open(app, state, frame_nr, false);
                intents.push(UiIntent::OpenProjectFile { initial_directory: (!trimmed.is_empty()).then_some(trimmed) });
            } else {
                dispatch_open_file_path(app, state, &trimmed, frame_nr, intents);
            }
        }
        WelcomeLeftMode::ImportData => {
            let external_rejected = matches!(app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);
            if external_rejected && state.import_source.requires_external_file() {
                state.open_file_error = Some(String::from("External file access is disabled by host security policy."));
                return;
            }
            state.open_file_error = None;
            match state.import_source {
                WelcomeImportSource::SpreadsheetData => {
                    begin_pending_open(app, state, frame_nr, false);
                    intents.push(UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::choose_file(
                        crate::SpreadsheetImportTrigger::WelcomeHub,
                    )));
                }
                WelcomeImportSource::Pzfx => {
                    begin_pending_open(app, state, frame_nr, false);
                    intents.push_engine("table.importPzfx", json!({}));
                }
                WelcomeImportSource::ArchiveFile => {
                    begin_pending_open(app, state, frame_nr, false);
                    intents.push_engine("table.importPrism", json!({}));
                }
                WelcomeImportSource::PlateMapEditor => {
                    intents.push(UiIntent::SetLauncherOpen { open: false });
                    intents.push(UiIntent::UiCommand { command_id: String::from("ui.import.reshape.open"), params: json!({}) });
                }
            }
        }
        WelcomeLeftMode::NewTableArchetype(arch) => {
            let params = build_empty_create_params(arch, &state.schema, &app.locale);
            intents.push_engine("sheet.createData", params);
            intents.push(UiIntent::SetLauncherOpen { open: false });
        }
        WelcomeLeftMode::SampleData => {
            match dispatch_sample_by_index(app, SAMPLE_FIXTURES, &state.schema, intents) {
                Ok(()) => state.sample_error = None,
                Err(msg) => {
                    state.sample_error = Some(msg);
                    return;
                }
            }
            intents.push(UiIntent::SetLauncherOpen { open: false });
        }
        WelcomeLeftMode::StarterTemplates => {
            let Some(tpl) = STARTER_TEMPLATES.get(state.schema.selected_template_index) else {
                state.template_error = Some(format!("Starter template index {} is unavailable.", state.schema.selected_template_index));
                return;
            };
            match build_starter_template_bytes(tpl.id) {
                Ok(bytes) => {
                    state.template_error = None;
                    let b64 = curvebook_platform::base64::encode(&bytes);
                    let title_trim = state.schema.title.trim();
                    let mut obj = json!({ "bytes_base64": b64 });
                    if !title_trim.is_empty()
                        && let Some(map) = obj.as_object_mut()
                    {
                        map.insert(String::from("title"), json!(title_trim));
                    }
                    intents.push_engine("project.instantiateTemplate", obj);
                    intents.push(UiIntent::SetLauncherOpen { open: false });
                }
                Err(err) => {
                    state.template_error = Some(format!("Failed to load starter template `{}`: {err}", tpl.title));
                }
            }
        }
        WelcomeLeftMode::ClonePipeline => {
            if let Some(ref src_id) = state.schema.clone_source_sheet_id {
                let override_replicates = app
                    .document()
                    .data_sheet(src_id)
                    .and_then(|ds| clone_override_replicates_capability(ds, state.schema.clone_clear_values).ok())
                    .filter(|_| state.schema.clone_override_replicates)
                    .map(|range| state.schema.clone_override_replicates_count.clamp_or_lo(*range.start(), *range.end()));
                if override_replicates.is_none() {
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
                    if let Some(reps) = override_replicates {
                        map.insert(String::from("override_replicates"), json!(reps));
                    }
                    let title_trim = state.schema.title.trim();
                    if !title_trim.is_empty() {
                        map.insert(String::from("title"), json!(title_trim));
                    }
                }
                intents.push_engine("sheet.clonePipeline", params);
                state.schema.clone_override_replicates = false;
                intents.push(UiIntent::SetLauncherOpen { open: false });
            }
        }
    }
}

fn render_rail_mode_button(
    ui: &mut egui::Ui,
    width: f32,
    glyph: RailModeGlyph,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: LabelSpec<'_>,
) -> bool {
    render_glyph_row_button(ui, width, tokens, meta, spec, false, |painter, rect, fg| draw_rail_mode_glyph(painter, rect, glyph, fg))
}

fn draw_rail_mode_glyph(painter: &egui::Painter, rect: Rect, glyph: RailModeGlyph, color: Color32) {
    let s = Stroke::new(1.2, color);
    match glyph {
        RailModeGlyph::Open => {
            // Simple vector folder outline
            let tab = Rect::from_min_max(rect.min, Pos2::new(rect.left() + rect.width() * 0.45, rect.top() + 3.0));
            let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 2.5), rect.max);
            painter.rect_stroke(tab, CornerRadius::same(1), s, StrokeKind::Inside);
            painter.rect_stroke(body, CornerRadius::same(1), s, StrokeKind::Inside);
        }
        RailModeGlyph::Import => {
            // Downward arrow into tray
            let cx = rect.center().x;
            painter.vline(cx, rect.top()..=(rect.bottom() - 3.5), s);
            painter.line_segment([Pos2::new(cx - 2.5, rect.bottom() - 5.5), Pos2::new(cx, rect.bottom() - 3.0)], s);
            painter.line_segment([Pos2::new(cx + 2.5, rect.bottom() - 5.5), Pos2::new(cx, rect.bottom() - 3.0)], s);
            painter.hline((rect.left() + 1.0)..=(rect.right() - 1.0), rect.bottom() - 1.0, s);
            painter.vline(rect.left() + 1.0, (rect.bottom() - 3.5)..=(rect.bottom() - 1.0), s);
            painter.vline(rect.right() - 1.0, (rect.bottom() - 3.5)..=(rect.bottom() - 1.0), s);
        }
        RailModeGlyph::NewTable => {
            // 2x2 grid table icon
            painter.rect_stroke(rect, CornerRadius::same(1), s, StrokeKind::Inside);
            painter.hline(rect.x_range(), rect.top() + 3.5, Stroke::new(1.0, color));
            painter.vline(rect.center().x, rect.y_range(), Stroke::new(1.0, color));
        }
        RailModeGlyph::SampleData => {
            // Mini three-bar chart glyph
            painter.vline(rect.left() + 2.5, (rect.bottom() - 4.0)..=rect.bottom(), Stroke::new(1.6, color));
            painter.vline(rect.center().x, (rect.top() + 1.5)..=rect.bottom(), Stroke::new(1.6, color));
            painter.vline(rect.right() - 2.5, (rect.top() + 4.0)..=rect.bottom(), Stroke::new(1.6, color));
        }
        RailModeGlyph::Reuse => {
            // Two overlapping cards (template / clone)
            let back = Rect::from_min_max(rect.min, Pos2::new(rect.right() - 3.0, rect.bottom() - 2.5));
            let front = Rect::from_min_max(Pos2::new(rect.left() + 3.0, rect.top() + 2.5), rect.max);
            painter.rect_stroke(back, CornerRadius::same(1), Stroke::new(1.0, color), StrokeKind::Inside);
            painter.rect_stroke(front, CornerRadius::same(1), s, StrokeKind::Inside);
        }
    }
}
