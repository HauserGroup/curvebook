//! Welcome Hub header brand, left mode rail, recent files/folders, Open File pane, and footer dispatch (`§8.1`, `R15.3`).

use curvebook_math::SafeClamp;
use egui::{Align, CornerRadius, FontId, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use super::gallery::{
    STARTER_TEMPLATES, apply_archetype_selection, build_clone_pipeline_params, build_empty_create_params, build_starter_template_bytes,
    dispatch_sample_by_index, ensure_clone_source_default,
};
use super::recent_summary::{format_recent_status_badge, format_recent_summary_line, resolve_recent_card_data};
use super::{
    ActionButtonSpec, LabelSpec, StepperSpec, TextEditSpec, WelcomeFooterCtx, WelcomeHubEguiState, WelcomeImportSource, WelcomeLeftMode,
    WelcomeMiddleCtx, begin_pending_open, clear_pending_open, rect_visible_in_clip, render_action_button, render_clipped_text_edit,
    render_clipped_text_label, render_glyph_row_button, render_pill_button, render_plain_clipped_label_w, render_recent_pill_button,
    render_wrapped_status_text, show_welcome_scroll,
};

const WELCOME_LAST_ACTIVE_PASS_KEY: &str = "welcome_hub.last_active_pass";
const WELCOME_FOCUS_TARGET_KEY: &str = "welcome_hub.focus_target_req";
const WELCOME_FOCUS_CLAIMED_KEY: &str = "welcome_hub.focus_claimed";

pub(super) fn prepare_welcome_focus_target(ctx: &egui::Context, state: &mut WelcomeHubEguiState, card_enabled: bool) {
    let pass_nr = ctx.cumulative_pass_nr();
    let pass_key = egui::Id::unique(WELCOME_LAST_ACTIVE_PASS_KEY);
    let reopened = ctx.data(|d| d.get_temp::<u64>(pass_key)).is_none_or(|prev| pass_nr.saturating_sub(prev) > 2);
    ctx.data_mut(|d| {
        d.insert_temp(pass_key, pass_nr);
        d.remove::<bool>(egui::Id::unique(WELCOME_FOCUS_CLAIMED_KEY));
    });
    if reopened {
        state.focus_requested = true;
    }
    let target = if card_enabled && state.focus_requested {
        Some(match state.left_mode {
            WelcomeLeftMode::NewTableArchetype(arch) => arch.widget_id(),
            WelcomeLeftMode::OpenFile => "welcome.action.open_existing",
            WelcomeLeftMode::ImportData => "welcome.mode.import",
            WelcomeLeftMode::OpenExample | WelcomeLeftMode::SampleData => "welcome.mode.sample_data",
            WelcomeLeftMode::StarterTemplates | WelcomeLeftMode::ClonePipeline => "welcome.mode.reuse",
        })
    } else {
        None
    };
    let req_key = egui::Id::unique(WELCOME_FOCUS_TARGET_KEY);
    ctx.data_mut(|d| {
        if let Some(wid) = target {
            d.insert_temp(req_key, wid);
        } else {
            d.remove::<&'static str>(req_key);
        }
    });
}

pub(super) fn apply_welcome_focus_and_enter_hint(ctx: &egui::Context, resp: &egui::Response, widget_id: &str, passthrough_enter: bool) {
    let req_key = egui::Id::unique(WELCOME_FOCUS_TARGET_KEY);
    if ctx.data(|d| d.get_temp::<&'static str>(req_key)) == Some(widget_id) {
        resp.request_focus();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(WELCOME_FOCUS_CLAIMED_KEY), true));
    }
    if passthrough_enter && resp.has_focus() {
        super::super::ui_kit::mark_modal_enter_passthrough_focus(ctx, resp.id);
    }
}

pub(super) fn finish_welcome_focus_target(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| {
        d.remove::<&'static str>(egui::Id::unique(WELCOME_FOCUS_TARGET_KEY));
        let claimed = d.get_temp::<bool>(egui::Id::unique(WELCOME_FOCUS_CLAIMED_KEY)).unwrap_or(false);
        d.remove::<bool>(egui::Id::unique(WELCOME_FOCUS_CLAIMED_KEY));
        claimed
    })
}

pub(super) fn render_int_stepper_accessible(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: StepperSpec<'_, i64>) -> i64 {
    let StepperSpec { widget_id, label, value, range, enabled, z_layer } = spec;
    let mut out = value.clamp_or_lo(*range.start(), *range.end());
    let slot = Vec2::new(ui.available_width().max(40.0), 26.0);
    if !rect_visible_in_clip(ui, slot) {
        ui.allocate_space(slot);
        return out;
    }
    let clean_label = label.trim().trim_end_matches(':').trim();
    let locale = tokens.locale;
    let dec_name = if clean_label.is_empty() {
        tr(locale, "a11y.stepper.decrease").to_owned()
    } else {
        tr(locale, "a11y.stepper.decrease_named").replace("{name}", clean_label)
    };
    let inc_name = if clean_label.is_empty() {
        tr(locale, "a11y.stepper.increase").to_owned()
    } else {
        tr(locale, "a11y.stepper.increase_named").replace("{name}", clean_label)
    };
    let (dec_id, inc_id) = (format!("{widget_id}.dec"), format!("{widget_id}.inc"));
    let off = (!enabled).then_some("Enable the option above to edit");
    let dec_reason = off.or_else(|| (out <= *range.start()).then_some("Already at minimum value"));
    let inc_reason = off.or_else(|| (out >= *range.end()).then_some("Already at maximum value"));
    let tooltip_mode =
        if z_layer == ZLayer::ModalDialog { super::super::ui_kit::TooltipMode::ModalAlwaysOpen } else { super::super::ui_kit::TooltipMode::Standard };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let lbl_w = (ui.available_width() - 96.0).max(40.0);
        super::super::ui_kit::plain_clipped_label(
            ui,
            label,
            lbl_w,
            22.0,
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            tokens.text_primary,
            false,
        );
        let can_dec = enabled && out > *range.start();
        let (dec_resp, dec_clicked) = super::super::ui_kit::button(
            ui,
            tokens,
            None,
            super::super::ui_kit::ButtonRole::Secondary,
            super::super::ui_kit::ButtonSpec {
                widget_id: &dec_id,
                width: super::super::ui_kit::ButtonWidth::Fixed(24.0),
                height: 26.0,
                font_size: tokens.metrics.font_ui_body_pt,
                enabled: can_dec,
                disabled_reason: (!can_dec).then(|| dec_reason.unwrap_or("unavailable")),
                z_layer,
                tooltip_mode,
                tooltip_title: Some(&dec_name),
                a11y_label_override: Some(&dec_name),
                skip_offscreen: true,
                ..super::super::ui_kit::ButtonSpec::new("-")
            },
        );
        if let Some(ref dec_r) = dec_resp {
            super::super::ui_kit::record_widget(
                ui,
                meta,
                dec_r,
                super::super::ui_kit::WidgetMetaSpec {
                    enabled: can_dec,
                    disabled_reason: (!can_dec).then(|| dec_reason.unwrap_or("unavailable")),
                    ..super::super::ui_kit::WidgetMetaSpec::new(&dec_id, "button", &dec_name, z_layer)
                },
            );
        }
        if dec_clicked && can_dec {
            out -= 1;
        }
        render_plain_clipped_label_w(ui, &out.to_string(), 32.0, FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_strong);
        let can_inc = enabled && out < *range.end();
        let (inc_resp, inc_clicked) = super::super::ui_kit::button(
            ui,
            tokens,
            None,
            super::super::ui_kit::ButtonRole::Secondary,
            super::super::ui_kit::ButtonSpec {
                widget_id: &inc_id,
                width: super::super::ui_kit::ButtonWidth::Fixed(24.0),
                height: 26.0,
                font_size: tokens.metrics.font_ui_body_pt,
                enabled: can_inc,
                disabled_reason: (!can_inc).then(|| inc_reason.unwrap_or("unavailable")),
                z_layer,
                tooltip_mode,
                tooltip_title: Some(&inc_name),
                a11y_label_override: Some(&inc_name),
                skip_offscreen: true,
                ..super::super::ui_kit::ButtonSpec::new("+")
            },
        );
        if let Some(ref inc_r) = inc_resp {
            super::super::ui_kit::record_widget(
                ui,
                meta,
                inc_r,
                super::super::ui_kit::WidgetMetaSpec {
                    enabled: can_inc,
                    disabled_reason: (!can_inc).then(|| inc_reason.unwrap_or("unavailable")),
                    ..super::super::ui_kit::WidgetMetaSpec::new(&inc_id, "button", &inc_name, z_layer)
                },
            );
        }
        if inc_clicked && can_inc {
            out += 1;
        }
    });
    out
}
use crate::UiApp;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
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
                crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens),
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
    let _ = show_welcome_scroll(&mut rail_ui, "welcome_left_rail_scroll", tokens, |ui| {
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

        // 4. Examples & Starter Datasets (unified 10-workflow catalog)
        let sample_sel = matches!(state.left_mode, WelcomeLeftMode::SampleData | WelcomeLeftMode::OpenExample);
        if render_rail_mode_button(
            ui,
            row_w,
            RailModeGlyph::SampleData,
            tokens,
            meta,
            LabelSpec::tab("welcome.mode.sample_data", tr(locale, "welcome.mode.open_example"), sample_sel, enabled, z_layer),
        ) && enabled
        {
            clear_pending_open(state);
            state.left_mode = WelcomeLeftMode::OpenExample;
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
        curvebook_engine::ExternalPathPolicy::SplitRoots(roots) => match roots.resolve_read(raw_path) {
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
        let cache_epoch = cx.app.mutation_seq().wrapping_add(cx.state.open_file_request_count.wrapping_mul(31));
        let path_policy = cx.app.session().path_policy();
        for (idx, (path, label)) in visible_files.iter().zip(file_labels.iter()).enumerate() {
            let wid = format!("welcome.open.recent_file.{idx}");
            let (summary, texture) = resolve_recent_card_data(ui.ctx(), path, cache_epoch, path_policy);
            let parent_hint = recent_entry_parent_hint(path);
            let summary_line = format_recent_summary_line(&summary, parent_hint.as_deref(), locale);
            let status_badge = format_recent_status_badge(&summary, locale);
            let stale_count = summary.counts.map_or(0, |c| c.stale);
            let clicked = render_recent_project_card(
                ui,
                (content_w - 8.0).max(120.0),
                tokens,
                cx.meta,
                RecentProjectCardSpec {
                    widget_id: &wid,
                    title: label,
                    summary_line: &summary_line,
                    status_badge: status_badge.as_ref().map(|(text, warn)| (text.as_str(), *warn)),
                    stale_count,
                    full_path: path,
                    texture: texture.as_ref(),
                    selected: cx.state.open_file_path_draft.trim() == path,
                    enabled,
                    z_layer,
                },
            );
            if clicked && enabled {
                chosen_file = Some(path.clone());
            }
            ui.add_space(4.0);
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
        match cx.app.session().path_policy().resolve_read_path(&folder, "path") {
            Ok(resolved) => {
                cx.state.open_file_error = None;
                cx.state.open_file_request_count = cx.state.open_file_request_count.saturating_add(1);
                begin_pending_open(cx.app, cx.state, ui.ctx().cumulative_frame_nr(), false);
                cx.intents.push(UiIntent::OpenProjectFile { initial_directory: Some(resolved.to_string_lossy().into_owned()) });
            }
            Err(err) => {
                cx.state.open_file_error = Some(err.to_string());
            }
        }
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
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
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
        render_wrapped_status_text(ui, "welcome.open.error", err_msg, tokens.error, true, z_layer, meta);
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
        WelcomeLeftMode::OpenExample => {
            let has_example = !curvebook_engine::EXAMPLE_PROJECTS.is_empty();
            let label = match state.schema.example_open_mode {
                curvebook_engine::ExampleOpenMode::CompleteProject => tr(locale, "welcome.btn.open_example"),
                curvebook_engine::ExampleOpenMode::StarterData => tr(locale, "welcome.btn.open_starter_data"),
            };
            (
                "welcome.btn.open_example",
                label,
                Some("ui.project.openExample"),
                enabled && has_example,
                (!has_example).then_some("No example projects available"),
            )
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
            let external_ready =
                !state.clone_donor.external || state.clone_donor.path.as_deref().is_some_and(|p| p == state.clone_donor.path_draft.trim());
            let has_src = state.schema.clone_source_sheet_id.is_some() && external_ready;
            (
                "welcome.btn.create",
                tr(locale, "welcome.btn.clone_pipeline"),
                Some("sheet.clonePipeline"),
                enabled && has_src,
                (!has_src).then_some("Select a Data table to clone"),
            )
        }
    };

    let enter_guard = cx.enter_guard;
    let mut primary_clicked = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let cancel_reserve = if cancel_visible { 92.0 + tokens.metrics.space_md } else { 0.0 };
        let avail_for_cta = (ui.available_width() - cancel_reserve).max(48.0);
        let btn_w = avail_for_cta.clamp_or_lo(72.0_f32.min(avail_for_cta), 240.0);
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
            primary_clicked = true;
            dispatch_welcome_primary_action(app, state, ui.ctx().cumulative_frame_nr(), intents);
        }
        if cancel_visible {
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
                    widget_id: "welcome.action.cancel",
                    command_id: None,
                    disabled_reason: (!enabled).then_some("Blocked by modal"),
                    z_layer,
                },
            ) && enabled
            {
                clear_pending_open(state);
                intents.push(UiIntent::SetLauncherOpen { open: false });
            }
        }
    });
    if !primary_clicked && cta_enabled && enter_guard.consume_submit_enter(ui.ctx(), cta_enabled) {
        dispatch_welcome_primary_action(app, state, ui.ctx().cumulative_frame_nr(), intents);
    }
}

pub(super) fn dispatch_welcome_primary_action(app: &UiApp, state: &mut WelcomeHubEguiState, frame_nr: u64, intents: &mut PendingUiIntents) {
    match state.left_mode {
        WelcomeLeftMode::OpenFile => {
            let policy = app.session().path_policy();
            if matches!(policy, curvebook_engine::ExternalPathPolicy::RejectExternal) {
                state.open_file_error = Some(String::from("External file access is disabled by host security policy."));
                return;
            }
            let trimmed = state.open_file_path_draft.trim().to_owned();
            if trimmed.is_empty() {
                state.open_file_error = None;
                state.open_file_request_count = state.open_file_request_count.saturating_add(1);
                begin_pending_open(app, state, frame_nr, false);
                intents.push(UiIntent::OpenProjectFile { initial_directory: None });
                return;
            }
            let resolved = match policy.resolve_read_path(&trimmed, "path") {
                Ok(path) => path.to_string_lossy().into_owned(),
                Err(err) => {
                    state.open_file_error = Some(err.to_string());
                    return;
                }
            };
            let is_dir_not_unpacked = match (policy.is_dir(&trimmed), policy.is_unpacked_project_dir(&trimmed)) {
                (Ok(true), Ok(false)) => true,
                (Ok(_), Ok(_)) => false,
                (Err(err), _) | (_, Err(err)) => {
                    state.open_file_error = Some(err.to_string());
                    return;
                }
            };
            let is_ordinary_folder = app.recent_items().folders.iter().any(|f| f == &trimmed) || is_dir_not_unpacked;
            if is_ordinary_folder {
                state.open_file_error = None;
                state.open_file_request_count = state.open_file_request_count.saturating_add(1);
                begin_pending_open(app, state, frame_nr, false);
                intents.push(UiIntent::OpenProjectFile { initial_directory: Some(resolved) });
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
        WelcomeLeftMode::OpenExample => {
            let idx = state.schema.selected_example_index.min(curvebook_engine::EXAMPLE_PROJECTS.len().saturating_sub(1));
            let slug = curvebook_engine::EXAMPLE_PROJECTS.get(idx).map_or(curvebook_engine::ExampleProjectId::DoseResponse4pl.slug(), |ex| ex.slug);
            intents.push(UiIntent::UiCommand {
                command_id: String::from("ui.project.openExample"),
                params: json!({
                    "example_id": slug,
                    "mode": state.schema.example_open_mode.as_wire(),
                }),
            });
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
                    if !app.session.is_dirty() {
                        intents.push(UiIntent::SetLauncherOpen { open: false });
                    }
                }
                Err(err) => {
                    state.template_error = Some(format!("Failed to load starter template `{}`: {err}", tpl.title));
                }
            }
        }
        WelcomeLeftMode::ClonePipeline => {
            if let Some(params) = build_clone_pipeline_params(app, state) {
                intents.push_engine("sheet.clonePipeline", params);
                state.schema.clone_override_replicates = false;
                intents.push(UiIntent::SetLauncherOpen { open: false });
            }
        }
    }
}

struct RecentProjectCardSpec<'a> {
    widget_id: &'a str,
    title: &'a str,
    summary_line: &'a str,
    /// Optional right-aligned status pill: `(text, is_warning)`.
    status_badge: Option<(&'a str, bool)>,
    stale_count: usize,
    full_path: &'a str,
    texture: Option<&'a egui::TextureHandle>,
    selected: bool,
    enabled: bool,
    z_layer: ZLayer,
}

/// Elide `text` to fit within `max_w` using a single Unicode ellipsis `…`, stripping any
/// trailing `.` or whitespace immediately before `…` so filenames never render as `name....`.
fn elide_single_line_unicode(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: egui::Color32,
    max_w: f32,
) -> (std::sync::Arc<egui::Galley>, bool) {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_w {
        return (full, false);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let prefix: String = chars.iter().take(mid).collect();
        let trimmed = prefix.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
        let candidate = format!("{trimmed}…");
        let w = painter.layout_no_wrap(candidate, font.clone(), color).size().x;
        if w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let prefix: String = chars.iter().take(lo).collect();
    let trimmed = prefix.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let elided_text = if trimmed.is_empty() { String::from("…") } else { format!("{trimmed}…") };
    (painter.layout_no_wrap(elided_text, font, color), true)
}

fn render_recent_project_card(ui: &mut egui::Ui, width: f32, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: RecentProjectCardSpec<'_>) -> bool {
    let card_w = width.max(120.0);
    let card_h = 46.0_f32;
    let (id, rect) = ui.allocate_space(Vec2::new(card_w, card_h));
    if !ui.clip_rect().intersects(rect) {
        return false;
    }
    let sense = if spec.enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, id, sense);

    let radius = CornerRadius::same(tokens.metrics.radius_md);
    let fill = if spec.selected {
        tokens.active_bg
    } else if spec.enabled && resp.hovered() {
        tokens.hover_bg
    } else {
        tokens.surface_recessed
    };
    let border_color = if spec.selected || (spec.enabled && resp.hovered()) { tokens.accent } else { tokens.divider };
    crate::egui_shell::ui_kit::paint_rect_snapped(
        ui.painter(),
        rect,
        radius,
        fill,
        Stroke::new(tokens.metrics.stroke_thin_pt, border_color),
        StrokeKind::Inside,
    );

    let pad_x = tokens.metrics.space_sm;
    let mut text_left = rect.left() + pad_x;

    if let Some(tex) = spec.texture {
        let thumb_w = 40.0_f32;
        let thumb_h = 32.0_f32;
        let thumb_rect = Rect::from_min_size(Pos2::new(text_left, rect.center().y - thumb_h * 0.5), Vec2::new(thumb_w, thumb_h));
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            thumb_rect,
            CornerRadius::same(tokens.metrics.radius_sm),
            tokens.surface_bg,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
            StrokeKind::Inside,
        );
        let inner = thumb_rect.shrink(1.0);
        let img_size = tex.resolution_vec2();
        let fit_rect = if img_size.x > 0.0 && img_size.y > 0.0 {
            let scale = (inner.width() / img_size.x).min(inner.height() / img_size.y);
            let draw_size = Vec2::new((img_size.x * scale).max(1.0), (img_size.y * scale).max(1.0));
            Rect::from_center_size(inner.center(), draw_size)
        } else {
            inner
        };
        ui.painter().image(tex.id(), fit_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
        text_left = thumb_rect.right() + tokens.metrics.space_sm;
    }

    let text_right = rect.right() - pad_x;
    let mut title_right = text_right;
    let line1_y = rect.top() + 14.0;
    let line2_y = rect.top() + 32.0;

    if let Some((badge, is_warning)) = spec.status_badge {
        let badge_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let badge_fg = if !spec.enabled {
            tokens.text_disabled
        } else if is_warning {
            tokens.text_primary
        } else {
            tokens.text_muted
        };
        let badge_fill = if is_warning { tokens.warning_bg } else { tokens.surface_bg };
        let badge_stroke = if is_warning { tokens.warning } else { tokens.divider };
        let badge_galley = ui.painter().layout_no_wrap(badge.to_owned(), badge_font, badge_fg);
        let badge_w = (badge_galley.size().x + 10.0).min((text_right - text_left) * 0.48).max(24.0);
        let badge_h = 16.0_f32;
        let badge_rect = Rect::from_min_size(Pos2::new(text_right - badge_w, line1_y - badge_h * 0.5), Vec2::new(badge_w, badge_h));
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            badge_rect,
            CornerRadius::same(tokens.metrics.radius_sm),
            badge_fill,
            Stroke::new(tokens.metrics.stroke_thin_pt, badge_stroke),
            StrokeKind::Inside,
        );
        ui.painter().with_clip_rect(badge_rect.shrink(1.0)).galley(
            Pos2::new(badge_rect.center().x - badge_galley.size().x * 0.5, badge_rect.center().y - badge_galley.size().y * 0.5),
            badge_galley,
            badge_fg,
        );
        title_right = badge_rect.left() - tokens.metrics.space_xs;
    }

    let title_max_w = (title_right - text_left).max(24.0);
    let title_fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_strong
    };
    let (title_galley, title_elided) =
        elide_single_line_unicode(ui.painter(), spec.title, FontId::proportional(tokens.metrics.font_ui_body_pt), title_fg, title_max_w);
    ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(text_left, rect.top() + 2.0), Pos2::new(title_right, rect.top() + 24.0))).galley(
        Pos2::new(text_left, line1_y - title_galley.size().y * 0.5),
        title_galley,
        title_fg,
    );

    if !spec.summary_line.is_empty() {
        let sub_max_w = (text_right - text_left).max(24.0);
        let sub_fg = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
        let (sub_galley, _) =
            elide_single_line_unicode(ui.painter(), spec.summary_line, FontId::proportional(tokens.metrics.font_ui_small_pt), sub_fg, sub_max_w);
        ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(text_left, rect.top() + 22.0), Pos2::new(text_right, rect.bottom() - 2.0))).galley(
            Pos2::new(text_left, line2_y - sub_galley.size().y * 0.5),
            sub_galley,
            sub_fg,
        );
    }

    let badge_text = spec.status_badge.map(|(text, _)| text);
    let tooltip_summary = match (spec.summary_line.is_empty(), badge_text) {
        (true, None) => spec.full_path.to_owned(),
        (false, None) => format!("{}\n{}", spec.summary_line, spec.full_path),
        (true, Some(badge)) => format!("{badge}\n{}", spec.full_path),
        (false, Some(badge)) => format!("{} · {badge}\n{}", spec.summary_line, spec.full_path),
    };
    resp = crate::egui_shell::ui_kit::show_tooltip(
        &resp,
        tokens,
        crate::egui_shell::ui_kit::TooltipSpec { title: spec.title, shortcut: None, summary: Some(&tooltip_summary), disabled_reason: None },
    );

    let a11y_label = match (spec.summary_line.is_empty(), badge_text) {
        (true, None) => format!("{} ({})", spec.title, spec.full_path),
        (false, None) => format!("{} — {} ({})", spec.title, spec.summary_line, spec.full_path),
        (true, Some(badge)) => format!("{} — {badge} ({})", spec.title, spec.full_path),
        (false, Some(badge)) => format!("{} — {}, {badge} ({})", spec.title, spec.summary_line, spec.full_path),
    };
    let enabled = spec.enabled;
    let a11y_clone = a11y_label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_clone.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "button",
            label: &a11y_label,
            command_id: None,
            value: Some(json!({
                "selected": spec.selected,
                "path": spec.full_path,
                "summary": spec.summary_line,
                "stale_count": spec.stale_count,
                "has_thumbnail": spec.texture.is_some(),
            })),
            enabled: spec.enabled,
            disabled_reason: None,
            z_layer: spec.z_layer,
            ellipsized: title_elided,
            full_label: title_elided.then_some(spec.title),
        },
    );

    resp.clicked() && spec.enabled
}

fn render_rail_mode_button(
    ui: &mut egui::Ui,
    width: f32,
    glyph: RailModeGlyph,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: LabelSpec<'_>,
) -> bool {
    use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconWeight, paint_icon_at};
    let icon_id = match glyph {
        RailModeGlyph::Open => IconId::Folder,
        RailModeGlyph::Import => IconId::DownloadSimple,
        RailModeGlyph::NewTable => IconId::Table,
        RailModeGlyph::SampleData => IconId::BarChart,
        RailModeGlyph::Reuse => IconId::CopySimple,
    };
    render_glyph_row_button(ui, width, tokens, meta, spec, false, |painter, rect, fg| {
        paint_icon_at(painter, rect.center(), ICON_TEXT_PT, icon_id, IconWeight::Regular, fg);
    })
}
