use super::{DimTextDraft, PanelDimRowSpec, panel_dim_stepper_ids, render_panel_dim_drag_row, render_selected_panel_bounds_controls};
use crate::UiApp;
use crate::egui_shell::trailing_studio::helpers::StudioCtx;
use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, ShellRenderCtx, Tokens};
use curvebook_doc::{
    ColumnDesignHint, ColumnTable, DataSheet, FigureStyleProfile, GraphSheet, GraphSpec, LayoutItem, LayoutSheet, LayoutSpec, ProjectDocument,
    RectPt, SheetId, TableArchetype,
};
use egui::{Pos2, Rect, Vec2};

#[test]
fn panel_dim_stepper_ids_isolate_layout_and_panel_index() {
    let (d0, e0) = panel_dim_stepper_ids("layout-1", 0, "inspector.layout.panel.width_pt");
    let (d1, e1) = panel_dim_stepper_ids("layout-1", 1, "inspector.layout.panel.width_pt");
    let (d2, e2) = panel_dim_stepper_ids("layout-2", 0, "inspector.layout.panel.width_pt");
    assert_ne!(d0, d1);
    assert_ne!(e0, e1);
    assert_ne!(d0, d2);
    assert_ne!(e0, e2);
}

#[test]
fn cb_1814_clicking_panel_dim_and_losing_focus_without_typing_keeps_exact_value() {
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let (draft_key, _) = panel_dim_stepper_ids("lay-1", 0, "inspector.layout.panel.width_pt");
    // Simulate opening the edit box on a 240.9 pt panel (displays rounded "241") without typing.
    ctx.data_mut(|d| {
        d.insert_temp(draft_key, DimTextDraft { text: String::from("241"), opened_text: String::from("241"), edited: false, needs_focus: false });
    });

    let mut value = 240.9_f64;
    let locale_preset = crate::i18n::LocalePreset::default();
    let mut changed = false;
    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))), ..Default::default() }, |ui| {
            let mut meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let mut sctx = StudioCtx::new(&tokens, &mut meta);
            let res = render_panel_dim_drag_row(
                ui,
                &mut sctx,
                &locale_preset,
                &PanelDimRowSpec {
                    vis_clip: Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0)),
                    layout_id: "lay-1",
                    short_label: "W",
                    a11y_label: "Panel Width",
                    widget_id: "inspector.layout.panel.width_pt",
                    payload_key: "width_pt",
                    target_panel_idx: 0,
                    enabled: true,
                    disabled_reason: None,
                },
                &mut value,
            );
            if let Some(r) = res {
                changed = r.changed;
            }
        });
    out.textures_delta.clear();
    assert!((value - 240.9).abs() < 1e-9, "CB-1814: untyped rounded draft must not alter 240.9 pt, got {value}");
    assert!(!changed, "CB-1814: untyped draft must not emit changed=true");
}

#[test]
fn cb_1815_aligned_protrusion_grid_disables_live_graph_panel_size_controls() {
    let mut doc = ProjectDocument::new("cb1815").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-1"), "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("col")))
        .expect("ds");
    let gs = GraphSheet {
        id: SheetId::new("gs-1"),
        title: String::from("G"),
        initialized: true,
        spec: GraphSpec::default_for_data_sheet(&ds),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let mut lspec = LayoutSpec::from_preset(curvebook_doc::JournalWidthPreset::DoubleColumn183Mm);
    lspec.style_profile = FigureStyleProfile::UnifiedV1;
    lspec.protrusion_grid.enabled = true;
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: SheetId::new("gs-1"),
        bounds_pt: RectPt::new(20.0, 20.0, 200.0, 150.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    let ls = LayoutSheet {
        id: SheetId::new("lay-1"),
        title: String::from("Page 1"),
        spec: lspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.push(ds);
    doc.graph_sheets.push(gs);
    doc.layout_sheets.push(ls.clone());
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut state = TrailingStudioEguiState::default();
    let mut w_enabled = true;
    let mut h_enabled = true;
    let mut w_reason = None;
    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 300.0))), ..Default::default() }, |ui| {
            let mut meta = FrameInspectMeta::new();
            let mut intents = PendingUiIntents::new();
            meta.begin_pass(ui.ctx());
            let mut rcx = ShellRenderCtx::new(&app, &tokens, &mut meta, &mut intents, crate::inspect::ZLayer::Workspace);
            let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::layout::ShellLayoutInput {
                viewport_w_pt: 600.0,
                viewport_h_pt: 300.0,
                empty_workspace: false,
                navigator_open: false,
                inspector_open: true,
                family_open: false,
                leading_user_collapsed: false,
                trailing_user_collapsed: false,
                leading_width_override_pt: None,
                trailing_width_override_pt: None,
                host_draws_menu_bar: false,
                is_rtl: false,
            });
            render_selected_panel_bounds_controls(
                ui,
                &mut rcx,
                &ls,
                0,
                &mut state,
                TrailingStudioContext {
                    tokens: &tokens,
                    layout,
                    enabled: true,
                    focused: false,
                    selected_panel_index: Some(0),
                    selected_graph_annotation: None,
                },
            );
            if let Some(w) = meta.find_by_widget_id("inspector.layout.panel.width_pt") {
                w_enabled = w.enabled;
                w_reason = w.disabled_reason.clone();
            }
            if let Some(h) = meta.find_by_widget_id("inspector.layout.panel.height_pt") {
                h_enabled = h.enabled;
            }
        });
    out.textures_delta.clear();
    assert!(!w_enabled && !h_enabled, "CB-1815: aligned grid must disable LiveGraph W/H controls");
    assert!(
        w_reason.as_deref().is_some_and(|r| r.to_ascii_lowercase().contains("aligned grid")),
        "CB-1815: expected aligned-grid disabled reason, got {w_reason:?}"
    );
}
