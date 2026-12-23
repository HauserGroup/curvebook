//! Shared cross-file & recent-project donor source picker for `Apply Pipeline From`,
//! `Apply Style From`, and `Clone Pipeline` (`R34.3`, Pitfall #20 zero per-frame disk I/O).

use std::path::Path;

use curvebook_math::SafeClamp;
use egui::{Key, RichText, Ui, Vec2};

use crate::UiApp;
use crate::egui_shell::ui_kit::{
    ButtonRole, TooltipMode, TooltipSpec, egui_button, input_border_scope, show_tooltip_with_mode, singleline_text_edit,
};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{DonorPickerTarget, FrameInspectEntryInput, UiIntent};
use crate::inspect::ZLayer;

use super::helpers::{ButtonEntry, GraphModalCtx, record_button};

/// Return recent `.curvebook`, `.cbtemplate`, and `.curvebook.d` project paths from `app`.
#[must_use]
pub(crate) fn recent_donor_project_files(app: &UiApp) -> Vec<String> {
    app.recent_items()
        .files
        .iter()
        .filter(|raw| {
            let trimmed = raw.trim().trim_end_matches(['/', '\\']);
            let lower = trimmed.to_ascii_lowercase();
            lower.ends_with(".curvebook") || lower.ends_with(".cbtemplate") || lower.ends_with(".curvebook.d")
        })
        .take(10)
        .cloned()
        .collect()
}

/// Extract a short display basename for `path` (full path is shown via tooltip per `V5.7`).
#[must_use]
pub(crate) fn donor_file_basename(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    Path::new(trimmed).file_name().and_then(|n| n.to_str()).filter(|s| !s.is_empty()).unwrap_or(trimmed).to_owned()
}

/// Localized labels and state snapshot for [`render_donor_source_picker`].
pub(super) struct DonorSourcePickerSpec<'a> {
    pub(super) target: DonorPickerTarget,
    pub(super) id_prefix: &'a str,
    pub(super) is_external: bool,
    pub(super) loaded_path: Option<&'a str>,
    pub(super) path_draft: &'a str,
    pub(super) error: Option<&'a str>,
    pub(super) str_source_current: &'a str,
    pub(super) str_source_external: &'a str,
    pub(super) str_recent_label: &'a str,
    pub(super) str_recent_placeholder: &'a str,
    pub(super) str_no_recent: &'a str,
    pub(super) str_file_label: &'a str,
    pub(super) str_file_hint: &'a str,
    pub(super) str_load: &'a str,
    pub(super) str_browse: &'a str,
    pub(super) str_external_loaded: &'a str,
    pub(super) str_external_pick_prompt: &'a str,
}

/// Pure UI draft updates returned by [`render_donor_source_picker`].
pub(super) enum DonorSourceAction {
    None,
    SwitchToExternal,
    UpdateDraft(String),
}

/// Render the shared **Current Project / Another File…** donor source selector inside a graph modal.
///
/// Performs **zero** disk I/O inside `show()`: recent-file picks, explicit `Load` clicks, and
/// native `Browse…` requests emit [`UiIntent::LoadDonorProjectFile`] / [`UiIntent::BrowseDonorProjectFile`]
/// to load metadata once outside the render loop (Pitfall #20).
pub(super) fn render_donor_source_picker(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, spec: &DonorSourcePickerSpec<'_>) -> DonorSourceAction {
    let mut action = DonorSourceAction::None;

    ui.horizontal(|ui| {
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: &format!("{}.source.current", spec.id_prefix),
                label: spec.str_source_current,
                command_id: None,
                selected: !spec.is_external,
                enabled: true,
                disabled_reason: None,
            },
            gctx.tokens,
        )
        .clicked()
            && spec.is_external
        {
            gctx.intents.push(UiIntent::ClearDonorProjectFile { target: spec.target });
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: &format!("{}.source.external", spec.id_prefix),
                label: spec.str_source_external,
                command_id: None,
                selected: spec.is_external,
                enabled: true,
                disabled_reason: None,
            },
            gctx.tokens,
        )
        .clicked()
            && !spec.is_external
        {
            action = DonorSourceAction::SwitchToExternal;
        }
    });

    if !spec.is_external {
        return action;
    }

    ui.add_space(gctx.tokens.metrics.space_xs);

    let recents = recent_donor_project_files(gctx.app);
    let recent_wid = format!("{}.recent_project", spec.id_prefix);
    let selected_recent_label =
        spec.loaded_path.filter(|p| recents.iter().any(|r| r == p)).map_or_else(|| spec.str_recent_placeholder.to_owned(), donor_file_basename);

    let mut picked_recent: Option<String> = None;
    let mut popup_items: Vec<(String, String, egui::Response, bool)> = Vec::new();
    ui.horizontal(|ui| {
        ui.label(RichText::new(spec.str_recent_label).color(gctx.tokens.text_muted));
        let drop_w = (gctx.body_w - 130.0).clamp_or_lo(160.0, 340.0);
        let dd = dropdown(recent_wid.as_str(), selected_recent_label.as_str())
            .width(drop_w)
            .emphasized_border(true)
            .enabled(!recents.is_empty())
            .disabled_reason(recents.is_empty().then(|| spec.str_no_recent.to_owned()))
            .accessible_name(spec.str_recent_label)
            .show_ui(ui, |ui| {
                for (idx, path) in recents.iter().enumerate() {
                    let is_sel = spec.loaded_path == Some(path.as_str());
                    let base = donor_file_basename(path);
                    let resp = ui.add(egui_button(ui, &base, ButtonRole::Toggle, is_sel));
                    let resp = show_tooltip_with_mode(&resp, gctx.tokens, TooltipSpec::new(path), TooltipMode::ModalAlwaysOpen);
                    if resp.clicked() {
                        picked_recent = Some(path.clone());
                    }
                    popup_items.push((format!("{}.recent.{idx}", spec.id_prefix), base, resp, is_sel));
                }
            });
        gctx.form(ui).record_response(
            &dd.response,
            FrameInspectEntryInput::new(&recent_wid, "combobox", spec.str_recent_label)
                .enabled(!recents.is_empty())
                .disabled_reason(recents.is_empty().then_some(spec.str_no_recent))
                .value(Some(serde_json::json!(selected_recent_label))),
        );
    });
    for (wid, label, resp, selected) in popup_items {
        let mut entry = FrameInspectEntryInput::new(&wid, "menuitem", &label).value(Some(serde_json::json!({ "selected": selected })));
        entry.z_layer = ZLayer::ModalDropdown;
        gctx.meta.record_response(ui, &resp, entry);
    }
    if let Some(path) = picked_recent {
        gctx.intents.push(UiIntent::LoadDonorProjectFile { target: spec.target, path });
    }

    ui.add_space(gctx.tokens.metrics.space_xs);

    let path_wid = format!("{}.donor_path", spec.id_prefix);
    let mut draft = spec.path_draft.to_owned();
    let mut trigger_load = false;
    let mut trigger_browse = false;
    ui.horizontal(|ui| {
        let btn_reserve = 148.0_f32;
        let field_w = (gctx.body_w - btn_reserve).clamp_or_lo(140.0, 360.0);
        let edit_resp = input_border_scope(ui, gctx.tokens, |ui| {
            ui.add_sized(
                Vec2::new(field_w, gctx.tokens.metrics.min_hit_target_pt),
                singleline_text_edit(&mut draft).id(egui::Id::unique(&path_wid)).hint_text(spec.str_file_hint),
            )
        });
        gctx.form(ui).record_response(
            &edit_resp,
            FrameInspectEntryInput::new(&path_wid, "textbox", spec.str_file_label).value(Some(serde_json::json!(draft))),
        );
        if (edit_resp.has_focus() || edit_resp.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter)) {
            trigger_load = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: &format!("{}.donor_load", spec.id_prefix),
                label: spec.str_load,
                command_id: None,
                selected: false,
                enabled: !draft.trim().is_empty(),
                disabled_reason: draft.trim().is_empty().then_some(spec.str_file_hint),
            },
            gctx.tokens,
        )
        .clicked()
        {
            trigger_load = true;
        }
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: &format!("{}.donor_browse", spec.id_prefix),
                label: spec.str_browse,
                command_id: None,
                selected: false,
                enabled: true,
                disabled_reason: None,
            },
            gctx.tokens,
        )
        .clicked()
        {
            trigger_browse = true;
        }
    });

    if draft != spec.path_draft {
        action = DonorSourceAction::UpdateDraft(draft.clone());
    }
    if trigger_load && !draft.trim().is_empty() {
        gctx.intents.push(UiIntent::LoadDonorProjectFile { target: spec.target, path: draft.trim().to_owned() });
    }
    if trigger_browse {
        gctx.intents.push(UiIntent::BrowseDonorProjectFile { target: spec.target });
    }

    if let Some(err) = spec.error {
        ui.add_space(gctx.tokens.metrics.space_xxs);
        ui.scope(|ui| {
            ui.set_max_width(gctx.body_w.min(540.0));
            ui.label(RichText::new(format!("! {err}")).small().color(gctx.tokens.error));
        });
    } else if let Some(loaded) = spec.loaded_path {
        ui.add_space(gctx.tokens.metrics.space_xxs);
        let base = donor_file_basename(loaded);
        let loaded_text = spec.str_external_loaded.replace("{file}", &base);
        let loaded_resp = ui.label(RichText::new(loaded_text).small().color(gctx.tokens.text_muted));
        let _ = show_tooltip_with_mode(&loaded_resp, gctx.tokens, TooltipSpec::new(loaded), TooltipMode::ModalAlwaysOpen);
    } else {
        ui.add_space(gctx.tokens.metrics.space_xxs);
        ui.scope(|ui| {
            ui.set_max_width(gctx.body_w.min(540.0));
            ui.label(RichText::new(spec.str_external_pick_prompt).small().color(gctx.tokens.text_muted));
        });
    }

    action
}
