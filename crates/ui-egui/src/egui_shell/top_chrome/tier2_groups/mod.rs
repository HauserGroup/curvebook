//! Context-sensitive Tier-2 captioned-group definitions partitioned into three spatially stable
//! landmark zones (`LeftGlobal`, `MiddleContextual`, `RightGlobal`; `DP2.2`, `V4.8`, `V7.7`, `R36.2`).

mod contextual;
mod shared;

use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::icons::IconId;
use crate::menus::{command_disabled_reason_for_app, command_tooltip};
use curvebook_doc::{SheetId, TableArchetype};

use super::dropdowns::{format_command_tooltip, make_engine_action, make_ui_action, resolve_command_shortcut_for_platform};
use super::tier2_ribbon::{BandItemSpec, CaptionedGroupDef, DropdownOptionSpec, landmark_ink_for_widget};
use super::{Tier2ActionInput, Tier2SheetContext, TopChromeLiveViews};

/// Three-zone captioned toolbar partition (`DP2.2`, `V4.8`, `V7.7`, `R36.2`).
#[derive(Clone, Debug)]
pub(super) struct Tier2RibbonZones {
    /// Pinned leading global landmarks (`File`, `Undo`, `Clipboard`; preceded by `Home`).
    pub(super) left_global: Vec<CaptionedGroupDef>,
    /// Single bounded per-sheet contextual middle zone swapping as one unit per sheet kind.
    pub(super) middle_contextual: Vec<CaptionedGroupDef>,
    /// Pinned trailing global landmarks (`Export`, `Pane`, plus `Help` in compact mode;
    /// followed by the trailing `Help`/`Search` utility block).
    pub(super) right_global: Vec<CaptionedGroupDef>,
}

impl Tier2RibbonZones {
    pub(super) fn iter_all(&self) -> impl Iterator<Item = &CaptionedGroupDef> {
        self.left_global.iter().chain(self.middle_contextual.iter()).chain(self.right_global.iter())
    }
}

pub(in crate::egui_shell::top_chrome) fn detect_tier2_context(app: &UiApp) -> Tier2SheetContext {
    let doc = app.document();
    if doc.total_sheet_count() == 0 {
        return Tier2SheetContext::EmptyWorkspace;
    }
    let Some(active_id) = doc.active_sheet_id.as_ref() else {
        return Tier2SheetContext::EmptyWorkspace;
    };
    if let Some(ds) = doc.data_sheet(active_id) {
        return if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
            Tier2SheetContext::DataMultipleVariables
        } else {
            Tier2SheetContext::DataStructured
        };
    }
    if doc.info_sheet(active_id).is_some() {
        return Tier2SheetContext::InfoSheet;
    }
    if doc.result_sheet(active_id).is_some() {
        return Tier2SheetContext::ResultSheet;
    }
    if doc.graph_sheet(active_id).is_some() {
        return Tier2SheetContext::GraphSheet;
    }
    if doc.layout_sheet(active_id).is_some() {
        return Tier2SheetContext::LayoutSheet;
    }
    Tier2SheetContext::EmptyWorkspace
}

impl<'a> Tier2ActionInput<'a> {
    pub(super) fn new(widget_id: &'a str, icon: IconId, label: &'a str, command_id: &'a str, enabled: bool) -> Self {
        Self { widget_id, icon, label, command_id, params: json!({}), enabled, disabled_reason: None, primary: false }
    }

    pub(super) fn params(mut self, params: Value) -> Self {
        self.params = params;
        self
    }

    pub(super) const fn primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    pub(super) const fn disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

/// Optional flags for [`CommandDropdownBuilder::ui_act_with`].
#[derive(Clone, Debug)]
pub(super) struct UiActOpts<'a> {
    pub(super) params: Value,
    pub(super) enabled: bool,
    pub(super) primary: bool,
    pub(super) disabled_reason_override: Option<&'a str>,
}

impl<'a> UiActOpts<'a> {
    pub(super) fn enabled(enabled: bool) -> Self {
        Self { params: json!({}), enabled, primary: false, disabled_reason_override: None }
    }

    pub(super) fn params(mut self, params: Value) -> Self {
        self.params = params;
        self
    }

    pub(super) const fn primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    pub(super) const fn reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason_override = reason;
        self
    }
}

/// Options for [`CommandDropdownBuilder::eng_act`].
#[derive(Clone, Debug)]
pub(super) struct EngActOpts<'a> {
    pub(super) params: Value,
    pub(super) enabled: bool,
    pub(super) primary: bool,
    pub(super) disabled_reason_override: Option<&'a str>,
}

impl<'a> EngActOpts<'a> {
    pub(super) fn new(enabled: bool, params: Value) -> Self {
        Self { params, enabled, primary: false, disabled_reason_override: None }
    }

    pub(super) const fn primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    pub(super) const fn reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason_override = reason;
        self
    }
}

pub(super) struct CommandDropdownBuilder<'a> {
    pub(super) app: &'a UiApp,
    pub(super) modal_enabled: bool,
    pub(super) live: TopChromeLiveViews,
}

impl<'a> CommandDropdownBuilder<'a> {
    pub(super) fn cmd_opt(
        &self,
        wid: &str,
        label: &str,
        command_id: &str,
        is_engine: bool,
        params: Value,
        variant: Option<&str>,
    ) -> DropdownOptionSpec {
        let doc_enabled = self.live.ui_command_enabled(self.app, command_id);
        let eff_enabled = self.modal_enabled && doc_enabled;
        let disabled_reason = if !self.modal_enabled {
            Some(String::from("modal dialog is active"))
        } else if !doc_enabled {
            Some(command_disabled_reason_for_app(self.app, command_id).to_owned())
        } else {
            None
        };
        let tip = command_tooltip(self.app, command_id);
        let shortcut = resolve_command_shortcut_for_platform(self.app, command_id, tip.as_ref());
        DropdownOptionSpec {
            widget_id: wid.to_owned(),
            label: label.to_owned(),
            command_id: command_id.to_owned(),
            variant: variant.map(str::to_owned),
            params,
            is_engine,
            enabled: eff_enabled,
            disabled_reason,
            tooltip: format_command_tooltip(tip.as_ref()),
            shortcut,
            retarget_sheet_id: None,
        }
    }

    pub(super) fn ui_act(&self, wid: &str, icon: IconId, label: &str, cmd: &str, enabled: bool, primary: bool) -> BandItemSpec {
        self.ui_act_with(wid, icon, label, cmd, UiActOpts::enabled(enabled).primary(primary))
    }

    pub(super) fn ui_act_with(&self, wid: &str, icon: IconId, label: &str, cmd: &str, opts: UiActOpts<'a>) -> BandItemSpec {
        let doc_en = cmd.is_empty() || self.live.ui_command_enabled(self.app, cmd);
        let eff = self.modal_enabled && opts.enabled && doc_en;
        let reason = (!eff).then(|| {
            if !self.modal_enabled {
                "modal dialog is active"
            } else if let Some(override_reason) = opts.disabled_reason_override {
                override_reason
            } else if !cmd.is_empty() && !doc_en {
                command_disabled_reason_for_app(self.app, cmd)
            } else {
                crate::tr(&self.app.locale, "toolbar.command_unavailable")
            }
        });
        BandItemSpec::flat(make_ui_action(
            self.app,
            Tier2ActionInput::new(wid, icon, label, cmd, eff).params(opts.params).disabled_reason(reason).primary(opts.primary),
        ))
    }

    pub(super) fn eng_act(&self, wid: &str, icon: IconId, label: &str, cmd: &str, opts: EngActOpts<'a>) -> BandItemSpec {
        let doc_en = cmd.is_empty() || self.live.ui_command_enabled(self.app, cmd);
        let eff = self.modal_enabled && opts.enabled && doc_en;
        let reason = (!eff).then(|| {
            if !self.modal_enabled {
                "modal dialog is active"
            } else if let Some(override_reason) = opts.disabled_reason_override {
                override_reason
            } else if !cmd.is_empty() && !doc_en {
                command_disabled_reason_for_app(self.app, cmd)
            } else {
                crate::tr(&self.app.locale, "toolbar.command_unavailable")
            }
        });
        BandItemSpec::flat(make_engine_action(
            self.app,
            Tier2ActionInput::new(wid, icon, label, cmd, eff).params(opts.params).disabled_reason(reason).primary(opts.primary),
            true,
        ))
    }
}

/// Shared build context passed to `shared` and `contextual` group constructors.
pub(super) struct GroupBuildCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) locale: &'a str,
    pub(super) context: Tier2SheetContext,
    pub(super) modal_enabled: bool,
    pub(super) can_undo: bool,
    pub(super) can_redo: bool,
    pub(super) active_id_str: &'a str,
    pub(super) active_frozen: bool,
    pub(super) host_draws_menu_bar: bool,
    pub(super) layout_dpi: u16,
    pub(super) live: TopChromeLiveViews,
    pub(super) b: CommandDropdownBuilder<'a>,
}

/// Inputs for [`collect_ribbon_zones`].
#[derive(Clone, Copy)]
pub(super) struct RibbonZonesInput<'a> {
    pub(super) app: &'a UiApp,
    pub(super) modal_enabled: bool,
    pub(super) has_pending_edit: bool,
    pub(super) host_draws_menu_bar: bool,
    pub(super) layout_dpi: u16,
    pub(super) live: TopChromeLiveViews,
    pub(super) include_compact_help: bool,
}

pub(super) fn collect_ribbon_zones(input: RibbonZonesInput<'_>) -> Tier2RibbonZones {
    let app = input.app;
    let doc = app.document();
    let locale = app.locale.as_str();
    let context = detect_tier2_context(app);
    let has_pending = input.has_pending_edit || app.egui_views.trailing_studio.has_effective_pending_edit(doc);
    let can_undo = app.session().undo_depth() > 0 || has_pending;
    let can_redo = !has_pending && app.session().redo_depth() > 0;
    let active_id_str = doc.active_sheet_id.as_ref().map_or("", SheetId::as_str);
    let active_frozen = doc.active_sheet_id.as_ref().is_some_and(|id| doc.is_sheet_frozen(id));

    let ctx = GroupBuildCtx {
        app,
        locale,
        context,
        modal_enabled: input.modal_enabled,
        can_undo,
        can_redo,
        active_id_str,
        active_frozen,
        host_draws_menu_bar: input.host_draws_menu_bar,
        layout_dpi: input.layout_dpi,
        live: input.live,
        b: CommandDropdownBuilder { app, modal_enabled: input.modal_enabled, live: input.live },
    };

    let mut left_global = shared::build_left_global_groups(&ctx);
    let mut middle_contextual = contextual::build_middle_contextual_groups(&ctx);
    let mut right_global = shared::build_right_global_groups(&ctx, input.include_compact_help);
    apply_landmark_inks(&mut left_global);
    apply_landmark_inks(&mut middle_contextual);
    apply_landmark_inks(&mut right_global);
    Tier2RibbonZones { left_global, middle_contextual, right_global }
}

/// Assign 4-role landmark inks (`Cyan` create/import, `Purple` analysis/interpret, `Orange` primary
/// per-sheet `Change`, `Blue` export) across the Uniform 2×N Swiss Grid toolbar band, keeping ~80% of
/// glyphs and 100% of utility groups `Neutral` (`docs/design-language.md` V2.2, §8).
pub(super) fn apply_landmark_inks(groups: &mut [CaptionedGroupDef]) {
    for group in groups {
        for item in group.rows.iter_mut().flatten() {
            for act in std::iter::once(&mut item.action).chain(item.split_trigger.as_mut()) {
                act.ink = landmark_ink_for_widget(&act.widget_id);
            }
        }
    }
}
