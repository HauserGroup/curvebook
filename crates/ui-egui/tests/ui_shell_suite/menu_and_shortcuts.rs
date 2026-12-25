//! Regression tests for menu named sections, depth-<=2 narrow overflow,
//! accurate `ui.inspect` menu disabled reasons, and shortcut registry / AltGr hygiene (`R36.4`).
#![forbid(unsafe_code)]

use crate::prelude::*;

use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use curvebook_ui_egui::egui_shell::top_chrome::{
    InWindowMenuNode, collect_in_window_menu_sections, flatten_nodes_for_overflow, max_menu_nesting_depth,
};
use curvebook_ui_egui::menus::{CuratedMenuNode, ShortcutRegistry, curated_menu_bar, format_shortcut_for_os};
use egui::{PointerButton, RawInput, ViewportId, ViewportInfo};

fn make_demo_app(locale: &str) -> Result<UiApp, String> {
    let mut app = UiApp::new();
    app.locale = locale.to_owned();
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "title": "Dose Response", "auto_graph": true }))?;
    exec(&mut app, "layout.create", json!({ "sheet_id": "ls-1", "title": "Figure 1" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-1" }))?;
    app.sync_views();
    Ok(app)
}

fn section_headers_in_curated(nodes: &[CuratedMenuNode]) -> Vec<&'static str> {
    nodes
        .iter()
        .filter_map(|n| match n {
            CuratedMenuNode::SectionHeader(title) => Some(*title),
            _ => None,
        })
        .collect()
}

fn collect_in_window_action_ids(nodes: &[InWindowMenuNode], out: &mut Vec<String>) {
    for node in nodes {
        match node {
            InWindowMenuNode::Action(item) => out.push(item.command_id.clone()),
            InWindowMenuNode::SectionHeader(_) | InWindowMenuNode::Separator => {}
            InWindowMenuNode::Submenu { children, .. } => collect_in_window_action_ids(children, out),
        }
    }
}

#[test]
fn named_section_headers_render_cleanly_and_stay_non_interactive_in_inspect_and_accesskit() -> TestRes {
    let app = make_demo_app("en")?;
    let sections = curated_menu_bar(&app);
    let find_sec = |key: &str| sections.iter().find(|s| s.menu_key == key).ok_or_else(|| format!("missing curated menu `{key}`"));

    // 1. Named scientist-task section headers across File, Edit, Insert, and Change (Decision #5).
    let file_sec = find_sec("menu.file")?;
    assert_eq!(section_headers_in_curated(&file_sec.nodes), ["Project", "Save", "Import & Export", "Templates & Checkpoints", "Print"]);
    let proj_idx = file_sec.nodes.iter().position(|n| matches!(n, CuratedMenuNode::SectionHeader("Project"))).ok_or("missing Project header")?;
    let save_idx = file_sec.nodes.iter().position(|n| matches!(n, CuratedMenuNode::SectionHeader("Save"))).ok_or("missing Save header")?;
    let unpacked_idx = file_sec
        .nodes
        .iter()
        .position(|n| matches!(n, CuratedMenuNode::Action(tip) if tip.command_id == "file.open_unpacked_dir"))
        .ok_or("missing file.open_unpacked_dir")?;
    assert!(proj_idx < unpacked_idx && unpacked_idx < save_idx, "Open Unpacked Folder must live under Project section");

    let edit_sec = find_sec("menu.edit")?;
    assert_eq!(section_headers_in_curated(&edit_sec.nodes), ["History", "Clipboard", "Data & Exclusions", "Sheet"]);
    let paste_special_children = edit_sec
        .nodes
        .iter()
        .find_map(|n| match n {
            CuratedMenuNode::Submenu { id, children, .. } if *id == "menu.edit.paste_special" => Some(children),
            _ => None,
        })
        .ok_or("missing Paste Special submenu")?;
    assert_eq!(section_headers_in_curated(paste_special_children), ["Linked Data"]);

    let insert_sec = find_sec("menu.insert")?;
    assert_eq!(section_headers_in_curated(&insert_sec.nodes), ["Sheets", "Duplicate & Reuse", "Data Table", "Graph & Canvas"]);
    let data_tbl_hdr_idx =
        insert_sec.nodes.iter().position(|n| matches!(n, CuratedMenuNode::SectionHeader("Data Table"))).ok_or("missing Data Table header")?;
    let graph_canvas_hdr_idx =
        insert_sec.nodes.iter().position(|n| matches!(n, CuratedMenuNode::SectionHeader("Graph & Canvas"))).ok_or("missing Graph & Canvas header")?;
    let insert_col_idx = insert_sec
        .nodes
        .iter()
        .position(|n| matches!(n, CuratedMenuNode::Action(tip) if tip.command_id == "ui.table.insertColumnOrRows.open"))
        .ok_or("missing ui.table.insertColumnOrRows.open")?;
    assert!(
        data_tbl_hdr_idx < insert_col_idx && insert_col_idx < graph_canvas_hdr_idx,
        "Insert Column or Rows must sit in Data Table section, not Duplicate & Reuse"
    );
    let insert_obj_children = insert_sec
        .nodes
        .iter()
        .find_map(|n| match n {
            CuratedMenuNode::Submenu { id, children, .. } if *id == "menu.insert.object" => Some(children),
            _ => None,
        })
        .ok_or("missing Insert Object submenu")?;
    assert_eq!(section_headers_in_curated(insert_obj_children), ["Graph Annotations", "Images", "Notes"]);

    let view_sec = find_sec("menu.view")?;
    assert_eq!(section_headers_in_curated(&view_sec.nodes), ["Panels", "Canvas", "Appearance"]);

    let analyze_sec = find_sec("menu.analyze")?;
    assert_eq!(section_headers_in_curated(&analyze_sec.nodes), ["Analysis", "Run & Design", "Results"]);

    let change_sec = find_sec("menu.change")?;
    assert_eq!(section_headers_in_curated(&change_sec.nodes), ["Data Table", "Graph", "Layout & Objects", "Info Sheet"]);

    // 2. Render each menu in live EguiShellDriver and inspect FrameInspectMeta, ui.inspect, and AccessKit.
    for (menu_key, expected_headers) in [
        ("menu.file", &["Project", "Save", "Import & Export", "Templates & Checkpoints", "Print"][..]),
        ("menu.edit", &["History", "Clipboard", "Data & Exclusions", "Sheet"][..]),
        ("menu.view", &["Panels", "Canvas", "Appearance"][..]),
        ("menu.insert", &["Sheets", "Duplicate & Reuse", "Data Table", "Graph & Canvas"][..]),
        ("menu.analyze", &["Analysis", "Run & Design", "Results"][..]),
        ("menu.change", &["Data Table", "Graph", "Layout & Objects", "Info Sheet"][..]),
    ] {
        let mut driver = ShellFixture::merge_driver_at(make_demo_app("en")?, 1280.0, 800.0);
        driver.click_widget_id(menu_key)?;
        let parity = driver.verify_pixel_to_hit_box_parity();
        ensure(parity.violations.is_empty(), format!("menu `{menu_key}` parity violations: {:?}", parity.violations))?;

        let snap = build_ui_tree_snapshot_from_egui(
            &driver.state().app,
            driver.frame_meta(),
            driver.accesskit_tree(),
            Some("menus"),
            true,
            ViewportMetrics::new(1280.0, 800.0, 1.0),
        );
        let ak_nodes = driver.accesskit_tree().ok_or("missing AccessKit tree")?.nodes.as_slice();
        for (idx, &hdr_label) in expected_headers.iter().enumerate() {
            let wid = format!("menu.section.{menu_key}.{idx}");
            let meta_entry = driver
                .frame_meta()
                .find_by_widget_id(&wid)
                .ok_or_else(|| format!("missing section header `{wid}` (`{hdr_label}`) in `{menu_key}`"))?;
            assert_eq!(meta_entry.role, "label", "section header `{wid}` must have non-interactive role `label`");
            assert_eq!(meta_entry.label, hdr_label);
            assert_eq!(meta_entry.command_id, None, "section header `{wid}` must not bind a command_id");

            assert!(
                snap.find_widget(&wid).is_none(),
                "non-interactive section header `{wid}` must not appear as an interactive menuitem in ui.inspect `menus`"
            );

            let (_, ak_node) =
                ak_nodes.iter().find(|(id, _)| *id == meta_entry.accesskit_id).ok_or_else(|| format!("missing AccessKit node for `{wid}`"))?;
            assert_eq!(ak_node.role(), egui::accesskit::Role::Label, "AccessKit role for `{wid}` must be Label");
            assert!(!ak_node.supports_action(egui::accesskit::Action::Click), "section header `{wid}` must not be clickable");
        }
    }

    // 3. Localized German section headers render cleanly with zero parity violations.
    let mut de_driver = ShellFixture::merge_driver_at(make_demo_app("de")?, 1280.0, 800.0);
    de_driver.click_widget_id("menu.change")?;
    let de_parity = de_driver.verify_pixel_to_hit_box_parity();
    ensure(de_parity.violations.is_empty(), format!("German Change menu parity violations: {:?}", de_parity.violations))?;
    let de_hdr0 = de_driver.frame_meta().find_by_widget_id("menu.section.menu.change.0").ok_or("missing de Change header 0")?;
    assert_eq!(de_hdr0.label, "Datentabelle");
    Ok(())
}

#[test]
fn narrow_overflow_flattens_submenus_to_max_depth_two() -> TestRes {
    let app = make_demo_app("en")?;
    let sections = collect_in_window_menu_sections(&app);
    for sec in &sections {
        let normal_depth = max_menu_nesting_depth(&sec.nodes, false);
        let overflow_depth = max_menu_nesting_depth(&sec.nodes, true);
        assert!(normal_depth <= 2, "`{}` normal menu depth {normal_depth} exceeds 2", sec.menu_key);
        assert!(overflow_depth <= 2, "`{}` overflow menu depth {overflow_depth} exceeds 2", sec.menu_key);

        let flattened = flatten_nodes_for_overflow(&sec.nodes);
        assert!(
            !flattened.iter().any(|n| matches!(n, InWindowMenuNode::Submenu { .. })),
            "`{}` flattened overflow nodes still contain a nested submenu",
            sec.menu_key
        );
        let mut orig_ids = Vec::new();
        let mut flat_ids = Vec::new();
        collect_in_window_action_ids(&sec.nodes, &mut orig_ids);
        collect_in_window_action_ids(&flattened, &mut flat_ids);
        assert_eq!(flat_ids, orig_ids, "`{}` overflow flattening must preserve all actions in order", sec.menu_key);
    }

    // Narrow 400x420 viewport overflows Arrange, Family, Window, Help into `menu.bar.overflow`.
    let mut driver = ShellFixture::merge_driver_at(make_demo_app("en")?, 400.0, 420.0);
    let ov_closed = driver.frame_meta().find_by_widget_id("menu.bar.overflow").ok_or("expected menu.bar.overflow at 400x420")?;
    assert_eq!(ov_closed.value, Some(json!(false)), "closed overflow trigger must report open=false");
    assert!(driver.frame_meta().find_by_widget_id("menu.arrange").is_none(), "expected Arrange to overflow at 400x420");
    driver.click_widget_id("menu.bar.overflow")?;
    let ov_open = driver.frame_meta().find_by_widget_id("menu.bar.overflow").ok_or("missing open overflow trigger")?;
    assert_eq!(ov_open.value, Some(json!(true)), "open overflow trigger must report active open state");
    let tokens = Tokens::default();
    let ov_rect = ov_open.clipped_rect;
    let has_active_fill = driver.clipped_shapes().iter().any(|cs| {
        fn has_rect_fill(shape: &egui::Shape, target: Rect, fill: egui::Color32) -> bool {
            match shape {
                egui::Shape::Rect(r) => r.fill == fill && r.rect.intersects(target),
                egui::Shape::Vec(v) => v.iter().any(|c| has_rect_fill(c, target, fill)),
                _ => false,
            }
        }
        has_rect_fill(&cs.shape, ov_rect, tokens.active_bg)
    });
    assert!(has_active_fill, "open `menu.bar.overflow` trigger must paint active_bg highlight");
    assert!(driver.frame_meta().find_by_widget_id("menu.arrange").is_some(), "Arrange must appear inside overflow menu");
    driver.hover_widget_id("menu.arrange")?;

    // Order submenu inside overflowed Arrange MUST flatten under a non-interactive SectionHeader at depth 2
    // styled in muted grey (distinct from primary command text) matching top-level menu section headers.
    assert!(
        driver.frame_meta().find_by_widget_id("menu.arrange.order").is_none(),
        "overflowed Arrange must not render a 3rd-level `Order` submenu trigger"
    );
    let order_hdr = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("menu.section.menu.arrange.") && e.label == "Order")
        .ok_or("expected flattened `Order` section header inside overflowed Arrange")?;
    assert_eq!(order_hdr.role, "label");
    fn find_text_style(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<(egui::Color32, f32)> {
        fn walk(shape: &egui::Shape, needle: &str) -> Option<(egui::Color32, f32)> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    let sec = t.galley.job.sections.first()?;
                    Some((sec.format.color, sec.format.font_id.size))
                }
                egui::Shape::Vec(v) => v.iter().find_map(|c| walk(c, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }
    let (order_color, order_size) = find_text_style(driver.clipped_shapes(), "Order").ok_or("missing painted `Order` text galley")?;
    assert_ne!(order_color, tokens.text_primary, "flattened `Order` header must not use full-contrast text_primary");
    assert_ne!(order_color, tokens.text_disabled, "flattened `Order` header must stay legible above disabled text");
    assert!((order_size - tokens.metrics.font_ui_small_pt).abs() < 0.05, "flattened `Order` header size ({order_size}) must equal font_ui_small_pt");
    let mut file_drv = ShellFixture::merge_driver_at(make_demo_app("en")?, 1280.0, 800.0);
    file_drv.click_widget_id("menu.file")?;
    let (project_color, project_size) = find_text_style(file_drv.clipped_shapes(), "Project").ok_or("missing painted `Project` header")?;
    assert_eq!(order_color, project_color, "flattened overflow header color must match top-level File section header");
    assert!((order_size - project_size).abs() < 0.05, "flattened overflow header size must match File section header");
    let header_cr = curvebook_palette::Rgba8::rgb(order_color.r(), order_color.g(), order_color.b()).contrast_ratio(curvebook_palette::Rgba8::rgb(
        tokens.surface_card.r(),
        tokens.surface_card.g(),
        tokens.surface_card.b(),
    ));
    assert!(header_cr >= 4.5, "menu section header contrast on surface_card ({header_cr:.2}) must clear WCAG AA >= 4.5:1");
    for cmd_wid in ["menu.ui.layout.bringToFront", "menu.ui.layout.bringForward", "menu.ui.layout.sendBackward", "menu.ui.layout.sendToBack"] {
        assert!(driver.frame_meta().find_by_widget_id(cmd_wid).is_some(), "missing flattened Arrange > Order item `{cmd_wid}` at depth 2");
    }

    // Hover Window inside overflow: variant submenus (`Split Comparison`, `Workspace Presets`) must also flatten at depth 2.
    driver.hover_widget_id("menu.window")?;
    assert!(
        driver.frame_meta().find_by_widget_id("menu.ui.split.toggle").is_none(),
        "overflowed Window must flatten `Split Comparison` instead of opening a 3rd-level submenu"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("popup.menu.ui.split.toggle.opt.toggle").is_some(),
        "Split Comparison variants must render directly at depth 2 in overflowed Window"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("popup.menu.ui.workspace.preset.opt.default").is_some(),
        "Workspace Presets variants must render directly at depth 2 in overflowed Window"
    );

    // Narrow 640x420 German viewport (wider menu labels trigger overflow even at 640 pt!).
    let mut de_narrow = ShellFixture::merge_driver_at(make_demo_app("de")?, 640.0, 420.0);
    if de_narrow.frame_meta().find_by_widget_id("menu.bar.overflow").is_some() {
        de_narrow.click_widget_id("menu.bar.overflow")?;
        if de_narrow.frame_meta().find_by_widget_id("menu.window").is_some() {
            de_narrow.hover_widget_id("menu.window")?;
            assert!(
                de_narrow.frame_meta().find_by_widget_id("popup.menu.ui.workspace.preset.opt.default").is_some(),
                "640x420 German overflowed Window must flatten variants at depth 2"
            );
        }
    }
    Ok(())
}

#[test]
fn disabled_menu_items_report_real_disabled_reason_in_ui_inspect() -> TestRes {
    // Empty workspace (no sheets, no undo stack, NO modal dialog active).
    let mut app = UiApp::new();
    app.locale = String::from("en");
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.sync_views();

    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    driver.click_widget_id("menu.edit")?;
    let edit_snap = build_ui_tree_snapshot_from_egui(
        &driver.state().app,
        driver.frame_meta(),
        driver.accesskit_tree(),
        Some("menus"),
        true,
        ViewportMetrics::new(1280.0, 800.0, 1.0),
    );
    let undo_node = edit_snap.find_widget("menu.edit.undo").ok_or("missing menu.edit.undo in ui.inspect")?;
    assert!(!undo_node.enabled, "Undo must be disabled on an empty project");
    let undo_reason = undo_node.disabled_reason.as_deref().ok_or("Undo must expose a disabled_reason")?;
    assert_ne!(undo_reason, "modal dialog is active", "menu disabled_reason must not hardcode `modal dialog is active`");
    assert_ne!(undo_reason, "unavailable", "menu disabled_reason must not hardcode generic `unavailable`");
    assert_eq!(undo_reason, driver.state().app.tr("tooltip.disabled.nothing_undo"));

    // Verify FrameInspectMeta and AccessKit node expose the real disabled reason (§9.1).
    let undo_meta = driver.frame_meta().find_by_widget_id("menu.edit.undo").ok_or("missing undo meta")?;
    assert_eq!(undo_meta.disabled_reason.as_deref(), Some(undo_reason));
    let ak_nodes = driver.accesskit_tree().ok_or("missing AccessKit tree")?.nodes.as_slice();
    let (_, undo_ak) = ak_nodes.iter().find(|(id, _)| *id == undo_meta.accesskit_id).ok_or("missing undo AccessKit node")?;
    assert!(undo_ak.is_disabled(), "AccessKit must mark disabled menu item as disabled");
    assert_eq!(undo_ak.description(), Some(undo_reason), "AccessKit description must expose the real disabled reason");

    // Check Change menu on empty workspace: graph items must report need_graph, not modal_reason.
    let mut app2 = UiApp::new();
    app2.locale = String::from("en");
    app2.host_draws_menu_bar = false;
    app2.nav.welcome.open = false;
    app2.sync_views();
    let mut change_driver = ShellFixture::merge_driver_at(app2, 1280.0, 800.0);
    change_driver.click_widget_id("menu.change")?;
    let change_snap = build_ui_tree_snapshot_from_egui(
        &change_driver.state().app,
        change_driver.frame_meta(),
        change_driver.accesskit_tree(),
        Some("menus"),
        true,
        ViewportMetrics::new(1280.0, 800.0, 1.0),
    );
    let graph_type_node = change_snap.find_widget("menu.ui.changeGraphType.open").ok_or("missing menu.ui.changeGraphType.open in ui.inspect")?;
    assert!(!graph_type_node.enabled);
    assert_eq!(graph_type_node.disabled_reason.as_deref(), Some(change_driver.state().app.tr("tooltip.disabled.need_graph")));
    for entry in &change_driver.frame_meta().entries {
        if entry.widget_id.starts_with("menu.") && entry.role == "menuitem" && !entry.enabled {
            assert_ne!(
                entry.disabled_reason.as_deref(),
                Some("modal dialog is active"),
                "disabled menu item `{}` leaked hardcoded modal reason",
                entry.widget_id
            );
            assert!(
                entry.disabled_reason.as_deref().is_some_and(|s| !s.is_empty()),
                "disabled menu item `{}` missing disabled_reason",
                entry.widget_id
            );
        }
    }
    let menus = change_snap.menus.as_ref().ok_or("CB-1983: expected menus in ui.inspect snapshot")?;
    assert!(!menus.is_empty(), "CB-1983: ui.inspect snapshot menus must not be empty");
    for m in menus {
        for w in &m.items {
            if !w.enabled {
                assert_ne!(
                    w.disabled_reason.as_deref(),
                    Some("modal dialog is active"),
                    "ui.inspect menu item `{}` leaked hardcoded modal reason",
                    w.widget_id
                );
                assert_ne!(
                    w.disabled_reason.as_deref(),
                    Some("unavailable"),
                    "ui.inspect menu item `{}` leaked generic unavailable reason",
                    w.widget_id
                );
            }
        }
    }
    Ok(())
}

#[test]
fn shortcut_registry_seeds_host_shortcuts_and_has_zero_altgr_defaults() -> TestRes {
    let mut reg = ShortcutRegistry::new();

    // 1. Standard host shortcuts are seeded in ShortcutRegistry with zero conflicts (I2.1, I2.4).
    for (cmd_id, expected_combo) in [("file.save_as", "Cmd+Shift+S"), ("edit.cut", "Cmd+X"), ("edit.copy", "Cmd+C")] {
        assert_eq!(reg.active_combo(cmd_id), Some(expected_combo), "host command `{cmd_id}` must be seeded in ShortcutRegistry");
        assert_eq!(reg.find_conflict(expected_combo, Some(cmd_id)), None, "seeded host shortcut `{cmd_id}` conflicts");
        assert!(
            reg.set_shortcut("ui.gallery.toggle", expected_combo).is_err(),
            "conflict detector must reject rebinding onto seeded host shortcut `{expected_combo}`"
        );
    }

    // Menu bar reads live registry values (rebind reflects directly, no hardcoded fallback).
    let mut app = make_demo_app("en")?;
    app.shortcuts.set_shortcut("file.save_as", "Cmd+Shift+F12")?;
    let file_sec = curated_menu_bar(&app).into_iter().find(|s| s.menu_key == "menu.file").ok_or("missing menu.file")?;
    let save_as = file_sec.flat_actions().into_iter().find(|t| t.command_id == "file.save_as").ok_or("missing file.save_as")?;
    assert_eq!(save_as.shortcut, "Cmd+Shift+F12");

    // 2. Updated AltGr-safe bindings replace Cmd+Alt+P/G/I and sync with UI_COMMANDS.
    for (cmd_id, expected) in
        [("ui.editParams.open", "Cmd+Shift+R"), ("ui.changeGraphType.open", "Cmd+Shift+C"), ("ui.import.data.open", "Cmd+Shift+D")]
    {
        assert_eq!(reg.active_combo(cmd_id), Some(expected));
        assert!(UI_COMMANDS.iter().any(|c| c.id == cmd_id && c.shortcut == expected), "UI_COMMANDS `{cmd_id}` out of sync");
    }

    // 3. ZERO default bindings format as Windows/Linux Ctrl+Alt+<letter> (AltGr clash).
    for binding in reg.bindings() {
        let win_linux = format_shortcut_for_os(&binding.default_combo, false);
        let has_ctrl_alt = win_linux.starts_with("Ctrl+Alt+");
        let key_part = win_linux.rsplit('+').next().unwrap_or("");
        let is_ascii_letter = key_part.len() == 1 && key_part.bytes().all(|b| b.is_ascii_alphabetic());
        assert!(
            !(has_ctrl_alt && is_ascii_letter),
            "default shortcut for `{}` (`{}`) formats as `{win_linux}` on Windows/Linux (AltGr clash)",
            binding.command_id,
            binding.default_combo
        );
    }

    // 4. All default bindings remain conflict-free.
    for binding in reg.bindings() {
        if !binding.active_combo.is_empty() {
            assert_eq!(reg.find_conflict(&binding.active_combo, Some(&binding.command_id)), None, "conflict on `{}`", binding.command_id);
        }
    }
    Ok(())
}

struct InteractiveShotHarness {
    ctx: egui::Context,
    rasterizer: EguiSoftwareRasterizer,
    app: UiApp,
    views: EguiShellViewState,
    meta: FrameInspectMeta,
    w_pt: f32,
    h_pt: f32,
    time_sec: f64,
    last_output: Option<egui::FullOutput>,
}

impl InteractiveShotHarness {
    fn new(app: UiApp, w_pt: f32, h_pt: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(build_driver_font_definitions());
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        tokens.apply_theme_to_ctx(&ctx);
        ctx.all_styles_mut(|style| {
            style.visuals.text_cursor.blink = false;
            style.scroll_animation = egui::style::ScrollAnimation::none();
            style.animation_time = 0.0;
        });
        let mut h = Self {
            ctx,
            rasterizer: EguiSoftwareRasterizer::new(),
            app,
            views: EguiShellViewState::default(),
            meta: FrameInspectMeta::new(),
            w_pt,
            h_pt,
            time_sec: 0.0,
            last_output: None,
        };
        h.step(Vec::new());
        h.step(Vec::new());
        h
    }

    fn step(&mut self, events: Vec<Event>) {
        if let Some(mut prev) = self.last_output.take() {
            self.rasterizer.consume_textures_set(&mut prev.textures_delta);
            self.rasterizer.consume_textures_free(&mut prev.textures_delta);
        }
        self.time_sec += 1.0 / 60.0;
        let raw_input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(self.w_pt, self.h_pt))),
            time: Some(self.time_sec),
            events,
            viewports: [(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
            ..Default::default()
        };
        let mut intents = PendingUiIntents::default();
        let out = self.ctx.run_ui(raw_input, |ui| {
            let _ = render_egui_shell_frame(ui, &self.app, &mut self.views, &mut self.meta, &mut intents);
        });
        if !intents.is_empty() {
            let _ = intents.commit_all_if_settled(&mut self.app, false);
        }
        self.last_output = Some(out);
    }

    fn click_widget(&mut self, wid: &str) -> Result<(), String> {
        let pos = self.meta.find_by_widget_id(wid).map(|e| e.clipped_rect.center()).ok_or_else(|| format!("widget `{wid}` not found in meta"))?;
        self.step(vec![Event::PointerMoved(pos)]);
        self.step(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        self.step(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        self.step(Vec::new());
        self.step(Vec::new());
        Ok(())
    }

    fn hover_widget(&mut self, wid: &str) -> Result<(), String> {
        let pos = self.meta.find_by_widget_id(wid).map(|e| e.clipped_rect.center()).ok_or_else(|| format!("widget `{wid}` not found in meta"))?;
        self.step(vec![Event::PointerMoved(pos)]);
        self.step(Vec::new());
        self.step(Vec::new());
        Ok(())
    }

    fn save_png(&mut self, path: &PathBuf) -> Result<(), String> {
        let mut out = self.last_output.take().ok_or("no frame output")?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let target = RenderTargetSpec { width_px: self.w_pt as u32, height_px: self.h_pt as u32, dpi: 96 };
        let tokens = Tokens::from_theme_spec(&self.app.theme, &self.app.locale);
        let (png, _, _) = self
            .rasterizer
            .render_egui_screenshot_png(
                &self.ctx,
                &mut out,
                target,
                ScreenshotRegionTarget::FullWindow,
                EguiScreenshotRegions::default(),
                tokens.surface_bg,
            )
            .map_err(|e| e.to_string())?;
        std::fs::write(path, png).map_err(|e| format!("write {}: {e}", path.display()))?;
        self.last_output = Some(out);
        Ok(())
    }
}

#[test]
fn german_window_submenu_localizes_all_variants_and_strg_shortcut() -> TestRes {
    let mut driver = ShellFixture::merge_driver_at(make_demo_app("de")?, 400.0, 460.0);
    driver.click_widget_id("menu.bar.overflow")?;
    driver.hover_widget_id("menu.window")?;

    let expected_de = [
        ("popup.menu.ui.split.toggle.opt.toggle", "Geteilter Arbeitsbereich"),
        ("popup.menu.ui.split.toggle.opt.data_graph", "Daten + Diagramm"),
        ("popup.menu.ui.split.toggle.opt.data_results", "Daten + Ergebnisse"),
        ("popup.menu.ui.split.toggle.opt.two_up", "2-fach nebeneinander"),
        ("popup.menu.ui.workspace.preset.opt.default", "Standard"),
        ("popup.menu.ui.workspace.preset.opt.data_prep", "Datenaufbereitung"),
        ("popup.menu.ui.workspace.preset.opt.modeling", "Modellierung"),
        ("popup.menu.ui.workspace.preset.opt.publication", "Publikation"),
        ("popup.menu.ui.workspace.preset.opt.compact", "Kompakt"),
    ];
    for (wid, expected_lbl) in expected_de {
        let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing German Window variant `{wid}`"))?;
        assert_eq!(entry.label, expected_lbl, "German Window variant `{wid}` must be localized");
    }

    #[cfg(not(target_os = "macos"))]
    {
        fn has_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> bool {
            fn walk(shape: &egui::Shape, needle: &str) -> bool {
                match shape {
                    egui::Shape::Text(t) => t.galley.text() == needle,
                    egui::Shape::Vec(v) => v.iter().any(|c| walk(c, needle)),
                    _ => false,
                }
            }
            shapes.iter().any(|cs| walk(&cs.shape, needle))
        }
        assert!(has_text(driver.clipped_shapes(), "Strg+\\"), "German Window menu must render `Strg+\\` on non-macOS");
        assert!(!has_text(driver.clipped_shapes(), "Ctrl+\\"), "German Window menu must not leak English `Ctrl+\\`");
    }
    Ok(())
}

#[test]
fn language_menu_popup_english_first_collapses_draft_locales_until_expanded() -> TestRes {
    use curvebook_ui_egui::i18n::{BETA_ACTIVE_LOCALES, locale_picker_label};

    let mut driver = ShellFixture::merge_driver_at(make_demo_app("en")?, 1280.0, 800.0);
    driver.click_widget_id("menu.view")?;
    driver.hover_widget_id("menu.ui.locale.set")?;

    // Top-level English (en) is immediately visible; draft locales are collapsed behind Draft languages.
    let en_opt = driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.opt.0").ok_or("missing English option")?;
    assert_eq!(en_opt.label, "English (en)");
    assert_eq!(en_opt.value, Some(json!(true)));
    let toggle = driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.draft_toggle").ok_or("missing Draft languages toggle")?;
    assert_eq!(toggle.label, "Draft languages");
    assert_eq!(toggle.value, Some(json!(false)));
    for idx in 1..BETA_ACTIVE_LOCALES.len() {
        assert!(
            driver.frame_meta().find_by_widget_id(&format!("popup.menu.ui.locale.set.opt.{idx}")).is_none(),
            "draft locale index {idx} must stay hidden while Draft languages is collapsed"
        );
    }

    // Expanding Draft languages keeps the popup open, reveals draft locales, and allows selecting one cleanly.
    driver.click_widget_id("popup.menu.ui.locale.set.draft_toggle")?;
    let toggle_open =
        driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.draft_toggle").ok_or("popup closed after expanding Draft languages")?;
    assert_eq!(toggle_open.value, Some(json!(true)));
    let de_opt = driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.opt.1").ok_or("missing de option after expanding")?;
    assert_eq!(de_opt.label, locale_picker_label("de"));
    let es_opt = driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.opt.2").ok_or("missing es option after expanding")?;
    assert_eq!(es_opt.label, "Español (es) [Draft]");
    driver.click_widget_id("popup.menu.ui.locale.set.opt.1")?;
    assert_eq!(driver.state().app.locale, "de");

    // Reopening View -> Language while active locale is a draft locale defaults Draft languages to expanded.
    driver.click_widget_id("menu.view")?;
    driver.hover_widget_id("menu.ui.locale.set")?;
    let toggle_reopen = driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.draft_toggle").ok_or("missing toggle on reopen")?;
    assert_eq!(toggle_reopen.value, Some(json!(true)));
    let de_selected = driver.frame_meta().find_by_widget_id("popup.menu.ui.locale.set.opt.1").ok_or("missing de option on reopen")?;
    assert_eq!(de_selected.value, Some(json!(true)));
    Ok(())
}

#[test]
#[ignore = "manual screenshot capture helper; set CB_CAPTURE_MENU_SHOTS_DIR and run with -- --ignored (CB-1979)"]
fn capture_optional_menu_screenshots() -> TestRes {
    let dir = std::env::var("CB_CAPTURE_MENU_SHOTS_DIR")
        .map_err(|_| String::from("set CB_CAPTURE_MENU_SHOTS_DIR when running manual screenshot capture"))?;
    let prefix = std::env::var("CB_SHOT_PREFIX").unwrap_or_else(|_| String::from("shot"));
    let out_dir = PathBuf::from(dir);

    let mut h_change = InteractiveShotHarness::new(make_demo_app("en")?, 1280.0, 800.0);
    h_change.click_widget("menu.change")?;
    h_change.save_png(&out_dir.join(format!("{prefix}_change_menu.png")))?;

    let mut h_file = InteractiveShotHarness::new(make_demo_app("en")?, 1280.0, 800.0);
    h_file.click_widget("menu.file")?;
    h_file.save_png(&out_dir.join(format!("{prefix}_file_menu.png")))?;

    let mut h_narrow = InteractiveShotHarness::new(make_demo_app("en")?, 400.0, 420.0);
    h_narrow.click_widget("menu.bar.overflow")?;
    h_narrow.hover_widget("menu.arrange")?;
    h_narrow.save_png(&out_dir.join(format!("{prefix}_narrow_overflow.png")))?;

    let mut h_narrow_640 = InteractiveShotHarness::new(make_demo_app("de")?, 640.0, 420.0);
    if h_narrow_640.meta.find_by_widget_id("menu.bar.overflow").is_some() {
        h_narrow_640.click_widget("menu.bar.overflow")?;
        if h_narrow_640.meta.find_by_widget_id("menu.window").is_some() {
            h_narrow_640.hover_widget("menu.window")?;
        }
        h_narrow_640.save_png(&out_dir.join(format!("{prefix}_narrow_640_de_overflow.png")))?;
    }
    Ok(())
}

#[test]
fn change_menu_exposes_update_figure_style_for_graphs_and_layouts() -> TestRes {
    use curvebook_doc::{FigureStyleProfile, JournalWidthPreset, LayoutSheet, LayoutSpec, ProjectDocument, SheetId};
    use curvebook_ui_egui::control_io::dispatch_gui_action;

    let mut doc = ProjectDocument::new("MenuUpdateStyle").map_err(|e| e.to_string())?;
    let mut legacy_layout = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    legacy_layout.style_profile = FigureStyleProfile::LegacyV1;
    doc.add_layout_sheet(LayoutSheet::new("ls-legacy", "Legacy Layout", legacy_layout).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(SheetId::new("ls-legacy"));

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.sync_views();

    let change_sec = curated_menu_bar(&app).into_iter().find(|s| s.menu_key == "menu.change").ok_or("missing Change menu")?;
    let update_item = change_sec
        .nodes
        .iter()
        .find_map(|n| match n {
            CuratedMenuNode::Action(tip) if tip.command_id == "ui.graph.updateFigureStyle" => Some(tip),
            _ => None,
        })
        .ok_or("ui.graph.updateFigureStyle must appear at top level of Change menu")?;
    assert!(update_item.enabled, "ui.graph.updateFigureStyle must be enabled on a LayoutSheet");

    let res =
        dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "path": "Change/Update to Current Figure Style" })).map_err(|e| e.to_string())?;
    assert_eq!(res["command_id"], json!("ui.graph.updateFigureStyle"));
    assert_eq!(app.document().layout_sheet(&SheetId::new("ls-legacy")).ok_or("missing layout")?.spec.style_profile, FigureStyleProfile::UnifiedV1);
    Ok(())
}

fn open_preferences_shortcuts_driver(
    locale: &str,
    theme: UiThemeMode,
    w_pt: f64,
    h_pt: f64,
) -> Result<EguiHumanPathDriver<'static, ShellTestState>, String> {
    let mut app = make_demo_app(locale)?;
    app.set_theme_mode(theme);
    app.sync_views();
    let mut driver = ShellFixture::driver_at(app, w_pt, h_pt);
    driver
        .state_mut()
        .intents
        .push(UiIntent::OpenPreferences { category: Some(curvebook_ui_egui::egui_shell::app_modals::PreferencesCategory::KeyboardShortcuts) });
    commit_shell_intents(&mut driver)?;
    Ok(driver)
}

#[test]
fn armed_shortcut_capture_ignores_keys_typed_into_the_search_box() -> TestRes {
    let mut driver = open_preferences_shortcuts_driver("en", UiThemeMode::Light, 1280.0, 800.0)?;
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;
    let prefs = |d: &EguiHumanPathDriver<'static, ShellTestState>| {
        let p = &d.state().views.app_modals.preferences;
        (p.shortcut_capture_armed, p.shortcut_combo_draft.clone())
    };
    let (_, combo_before) = prefs(&driver);
    driver.click_widget_id("prefs.shortcuts.capture")?;
    assert!(prefs(&driver).0, "capture must be armed");

    driver.click_widget_id("prefs.shortcuts.search")?;
    driver.press_egui_key(egui::Key::K, egui::Modifiers::NONE);
    assert_eq!(prefs(&driver), (false, combo_before), "a key typed into the search box must not become the shortcut");

    // Without a focused text field, an armed capture still takes the next key.
    driver.click_widget_id("prefs.shortcuts.capture")?;
    driver.press_egui_key(egui::Key::F9, egui::Modifiers::NONE);
    assert_eq!(prefs(&driver), (false, String::from("F9")));
    Ok(())
}

#[test]
fn preferences_shortcuts_redesign_hides_ids_preserves_target_size_zero_jump_and_default_order() -> TestRes {
    let mut driver = open_preferences_shortcuts_driver("en", UiThemeMode::Light, 1280.0, 800.0)?;

    // Legacy internal-architecture checkbox must be gone; user-facing filter segments must be present.
    assert!(driver.frame_meta().find_by_widget_id("prefs.shortcuts.ui_only").is_none());
    for seg_id in ["prefs.shortcuts.filter.all", "prefs.shortcuts.filter.assigned", "prefs.shortcuts.filter.modified"] {
        assert!(driver.frame_meta().find_by_widget_id(seg_id).is_some(), "missing filter segment `{seg_id}`");
    }

    // AC #2 & #3: Collect visible rows before clicking anything.
    let list_before = driver.frame_meta().find_by_widget_id("prefs.shortcuts.list").ok_or("missing prefs.shortcuts.list")?.unclipped_rect;
    let initial_rows: Vec<_> = driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("prefs.shortcuts.row.")).cloned().collect();
    assert!(initial_rows.len() >= 5, "expected at least 5 visible shortcut rows, got {}", initial_rows.len());

    // AC #3: Default ordering must surface assigned shortcuts at the top (never unbound `analysis.*` entries).
    for row in initial_rows.iter().take(5) {
        let combo = row.value.as_ref().and_then(|v| v.get("combo")).and_then(serde_json::Value::as_str).unwrap_or("");
        assert!(!combo.is_empty(), "top default row `{}` must have an assigned shortcut, got unbound", row.widget_id);
        assert!(
            !row.widget_id.starts_with("prefs.shortcuts.row.analysis."),
            "unbound analysis command `{}` must not dominate top of default list",
            row.widget_id
        );
    }

    // AC #1 & #2: Zero raw `[command.id]` strings and every visible row strictly >= 24 pt tall (`V4.6`, `I6.8`).
    for row in &initial_rows {
        assert!(
            row.unclipped_rect.height() >= 24.0 - 0.5,
            "row `{}` height {} pt is below WCAG 2.5.8 24 pt minimum",
            row.widget_id,
            row.unclipped_rect.height()
        );
        let cmd_id = row.command_id.as_deref().unwrap_or("");
        assert!(
            !row.label.contains(&format!("[{cmd_id}]")) && !row.label.contains(cmd_id),
            "row `{}` leaked raw command id `{cmd_id}` in label `{}`",
            row.widget_id,
            row.label
        );
        assert!(!row.label.contains("(Unbound)"), "row `{}` leaked hardcoded English `(Unbound)`", row.widget_id);
    }

    let first_row_y_before = initial_rows.first().ok_or("no visible rows")?.unclipped_rect.min.y;

    // Select `project.save` and verify zero layout jump (`V4.12`) and clean localized editor heading (`I6.8`).
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;
    let list_after_select = driver.frame_meta().find_by_widget_id("prefs.shortcuts.list").ok_or("missing list after select")?.unclipped_rect;
    let first_row_y_after_select = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("prefs.shortcuts.row."))
        .ok_or("missing first row after select")?
        .unclipped_rect
        .min
        .y;
    assert!(
        (list_after_select.min.y - list_before.min.y).abs() <= 0.5,
        "selecting a row shifted list container y from {} to {}",
        list_before.min.y,
        list_after_select.min.y
    );
    assert!(
        (first_row_y_after_select - first_row_y_before).abs() <= 0.5,
        "selecting a row shifted first row y from {} to {}",
        first_row_y_before,
        first_row_y_after_select
    );

    let heading = driver.frame_meta().find_by_widget_id("prefs.shortcuts.editing_heading").ok_or("missing editing_heading")?;
    assert!(!heading.label.contains("project.save"), "editor heading leaked raw command id: `{}`", heading.label);
    assert!(heading.label.contains("Save"), "editor heading should show localized Save label: `{}`", heading.label);

    // Trigger conflict with `edit.undo` (`Cmd+Z`) and verify human-readable conflict + zero layout jump.
    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("Cmd+Z");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;
    let conflict = driver.frame_meta().find_by_widget_id("prefs.shortcuts.conflict").ok_or("missing conflict error")?;
    assert!(!conflict.label.contains("edit.undo"), "conflict error leaked raw command id `edit.undo`: `{}`", conflict.label);
    assert!(conflict.label.contains("Undo"), "conflict error must name localized Undo command: `{}`", conflict.label);

    let list_after_conflict = driver.frame_meta().find_by_widget_id("prefs.shortcuts.list").ok_or("missing list after conflict")?.unclipped_rect;
    assert!(
        (list_after_conflict.min.y - list_before.min.y).abs() <= 0.5,
        "showing conflict shifted list container y from {} to {}",
        list_before.min.y,
        list_after_conflict.min.y
    );
    Ok(())
}

#[test]
fn preferences_shortcuts_filter_segments_reset_disabled_reasons_and_clear() -> TestRes {
    let mut driver = open_preferences_shortcuts_driver("en", UiThemeMode::Light, 1280.0, 800.0)?;

    // AC #4: Reset All is disabled with an explicit `disabled_reason` when nothing is customized (`I5.9`).
    let reset_all = driver.frame_meta().find_by_widget_id("prefs.shortcuts.reset_all").ok_or("missing reset_all")?;
    assert!(!reset_all.enabled, "Reset All must be disabled when no shortcuts are customized");
    assert!(reset_all.disabled_reason.as_deref().is_some_and(|s| !s.is_empty()), "Reset All missing disabled_reason");

    // Select `project.save`: Reset is disabled with reason; Clear is enabled.
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;
    let reset_one = driver.frame_meta().find_by_widget_id("prefs.shortcuts.reset_one").ok_or("missing reset_one")?;
    assert!(!reset_one.enabled, "Reset must be disabled when selected shortcut is unchanged");
    assert!(reset_one.disabled_reason.as_deref().is_some_and(|s| !s.is_empty()), "Reset missing disabled_reason");
    let clear_btn = driver.frame_meta().find_by_widget_id("prefs.shortcuts.clear").ok_or("missing clear")?;
    assert!(clear_btn.enabled, "Clear must be enabled for a bound shortcut");

    // Modified filter shows empty state before customization.
    driver.click_widget_id("prefs.shortcuts.filter.modified")?;
    assert!(
        !driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("prefs.shortcuts.row.")),
        "Modified filter must show zero rows when nothing is customized"
    );

    // Stage custom binding on `project.save` and verify Reset All + Reset re-enable.
    driver.click_widget_id("prefs.shortcuts.filter.all")?;
    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("Ctrl+Alt+Y");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;

    let reset_all_after = driver.frame_meta().find_by_widget_id("prefs.shortcuts.reset_all").ok_or("missing reset_all after edit")?;
    let reset_one_after = driver.frame_meta().find_by_widget_id("prefs.shortcuts.reset_one").ok_or("missing reset_one after edit")?;
    assert!(reset_all_after.enabled && reset_all_after.disabled_reason.is_none(), "Reset All must re-enable after customizing");
    assert!(reset_one_after.enabled && reset_one_after.disabled_reason.is_none(), "Reset must re-enable after customizing");

    // Modified filter now shows `project.save` with non-colour-only Modified cue (not raw ` *`).
    driver.click_widget_id("prefs.shortcuts.filter.modified")?;
    let save_row = driver.frame_meta().find_by_widget_id("prefs.shortcuts.row.project.save").ok_or("modified project.save missing")?;
    assert!(save_row.label.contains("Modified"), "customized row should include Modified cue: `{}`", save_row.label);
    assert!(!save_row.label.ends_with(" *"), "customized row must not use raw ` *` suffix");

    // Clear unbinds the command and disables Clear with a `disabled_reason`.
    driver.click_widget_id("prefs.shortcuts.clear")?;
    let save_row_cleared = driver.frame_meta().find_by_widget_id("prefs.shortcuts.row.project.save").ok_or("cleared project.save missing")?;
    assert!(save_row_cleared.label.contains("Not set"), "unbound row must use localized `Not set`: `{}`", save_row_cleared.label);
    let clear_after = driver.frame_meta().find_by_widget_id("prefs.shortcuts.clear").ok_or("missing clear after unbind")?;
    assert!(!clear_after.enabled && clear_after.disabled_reason.as_deref().is_some_and(|s| !s.is_empty()));

    // Reset restores default and disables both Reset and Reset All again.
    driver.click_widget_id("prefs.shortcuts.reset_one")?;
    let reset_all_restored = driver.frame_meta().find_by_widget_id("prefs.shortcuts.reset_all").ok_or("missing reset_all after reset")?;
    assert!(!reset_all_restored.enabled && reset_all_restored.disabled_reason.as_deref().is_some_and(|s| !s.is_empty()));
    Ok(())
}

#[test]
fn preferences_shortcuts_multi_theme_viewport_and_locale_parity() -> TestRes {
    let capture_dir = std::env::var("CB_CAPTURE_PREFS_SHORTCUTS_DIR").ok().map(PathBuf::from);
    if let Some(dir) = &capture_dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("create capture dir: {e}"))?;
    }

    let matrix: &[(&str, UiThemeMode, f64, f64, &str)] = &[
        ("01_default_light_1280x800_en", UiThemeMode::Light, 1280.0, 800.0, "en"),
        ("02_selected_dark_1280x800_en", UiThemeMode::Dark, 1280.0, 800.0, "en"),
        ("03_capture_hc_1280x800_en", UiThemeMode::HighContrast, 1280.0, 800.0, "en"),
        ("04_conflict_light_1440x600_de", UiThemeMode::Light, 1440.0, 600.0, "de"),
        ("05_selected_light_640x420_de", UiThemeMode::Light, 640.0, 420.0, "de"),
        ("06_conflict_dark_640x420_en", UiThemeMode::Dark, 640.0, 420.0, "en"),
    ];

    for &(slug, theme, w_pt, h_pt, locale) in matrix {
        let mut driver = open_preferences_shortcuts_driver(locale, theme, w_pt, h_pt)?;

        if slug.contains("selected") || slug.contains("capture") || slug.contains("conflict") {
            if driver.frame_meta().find_by_widget_id("prefs.shortcuts.row.project.save").is_none() {
                driver.click_widget_id("prefs.shortcuts.search")?;
                driver.type_text("Save")?;
            }
            driver.click_widget_id("prefs.shortcuts.row.project.save")?;
        }
        if slug.contains("capture") {
            driver.click_widget_id("prefs.shortcuts.capture")?;
            assert!(driver.state().views.app_modals.preferences.shortcut_capture_armed, "{slug}: capture must be armed");
        }
        if slug.contains("conflict") {
            let conflict_draft = if cfg!(target_os = "macos") {
                "Cmd+Z"
            } else if locale == "de" {
                "Strg+Z"
            } else {
                "Ctrl+Z"
            };
            driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from(conflict_draft);
            driver.run_settled();
            driver.click_widget_id("prefs.shortcuts.apply")?;
            let conflict_entry =
                driver.frame_meta().find_by_widget_id("prefs.shortcuts.conflict").ok_or_else(|| format!("{slug}: conflict error must show"))?;
            assert!(
                conflict_entry.clipped_rect.height() >= conflict_entry.unclipped_rect.height() - 1.0,
                "{slug}: conflict error clipped vertically: clipped={:?}, unclipped={:?}",
                conflict_entry.clipped_rect,
                conflict_entry.unclipped_rect
            );
        }
        if slug.contains("selected") || slug.contains("capture") || slug.contains("conflict") {
            let apply_entry = driver
                .frame_meta()
                .find_by_widget_id("prefs.shortcuts.apply")
                .ok_or_else(|| format!("{slug}: Apply button must be visible without vertical clipping"))?;
            assert!(
                apply_entry.clipped_rect.height() >= apply_entry.unclipped_rect.height() - 1.0,
                "{slug}: Apply button clipped vertically: clipped={:?}, unclipped={:?}",
                apply_entry.clipped_rect,
                apply_entry.unclipped_rect
            );
        }

        // Verify parity invariants (WCAG 2.5.8 target size, scrollbar non-overlap, clickable non-overlap, ellipsis).
        let violations = curvebook_ui_egui::egui_shell::driver::verify_egui_frame_parity(
            driver.accesskit_tree(),
            driver.frame_meta(),
            &[],
            driver.viewport_rect(),
            curvebook_ui_egui::egui_shell::driver::TextBleedPolicy::AllowVerticalScrollClip,
        );
        let modal_violations: Vec<_> = violations
            .violations
            .iter()
            .filter(|v| {
                v.widget_id.starts_with("prefs.shortcuts")
                    || v.widget_id.starts_with("edit.tab.prefs")
                    || v.widget_id.starts_with("dialog.preferences")
                    || v.check == "scrollbar_overlap"
                    || v.check == "clickable_overlap"
            })
            .collect();
        assert!(modal_violations.is_empty(), "{slug}: parity violations: {modal_violations:#?}");

        // AccessKit inspection (`docs/interface-design.md` §9.1).
        let snap = build_ui_tree_snapshot_from_egui(
            &driver.state().app,
            driver.frame_meta(),
            driver.accesskit_tree(),
            None,
            true,
            ViewportMetrics::new(w_pt, h_pt, 1.0),
        );
        let ra = snap.find_widget("prefs.shortcuts.reset_all").ok_or_else(|| format!("{slug}: ui.inspect missing prefs.shortcuts.reset_all"))?;
        assert!(!ra.enabled && ra.disabled_reason.as_deref().is_some_and(|s| !s.is_empty()), "{slug}: ui.inspect reset_all disabled_reason missing");
        let save_row = snap
            .find_widget("prefs.shortcuts.row.project.save")
            .ok_or_else(|| format!("{slug}: ui.inspect missing prefs.shortcuts.row.project.save"))?;
        assert_eq!(save_row.role, "option", "{slug}: row role must remain option");
        assert!(!save_row.label.contains("project.save"), "{slug}: ui.inspect row leaked command id: `{}`", save_row.label);
        let ak_nodes = driver.accesskit_tree().ok_or("missing AccessKit tree")?.nodes.as_slice();
        let ra_meta = driver.frame_meta().find_by_widget_id("prefs.shortcuts.reset_all").ok_or("missing reset_all meta")?;
        let (_, ra_ak) = ak_nodes.iter().find(|(id, _)| *id == ra_meta.accesskit_id).ok_or("missing reset_all AccessKit node")?;
        assert!(ra_ak.is_disabled(), "{slug}: AccessKit must mark Reset All disabled");
        assert!(ra_ak.description().is_some_and(|s| !s.is_empty()), "{slug}: AccessKit description missing disabled_reason on Reset All");

        if let Some(dir) = &capture_dir {
            let inspect_json = serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{slug}.inspect.json")), inspect_json).map_err(|e| e.to_string())?;

            let mut shot = InteractiveShotHarness::new(driver.state().app.clone(), w_pt as f32, h_pt as f32);
            shot.views.app_modals = driver.state().views.app_modals.clone();
            shot.views.app_modals.preferences_open = true;
            shot.step(Vec::new());
            shot.step(Vec::new());
            shot.save_png(&dir.join(format!("{slug}.png")))?;
        }
    }
    Ok(())
}

#[test]
fn top_menu_bar_targets_enablement_checked_a11y_localization_and_overflow_headers() -> TestRes {
    let mut app = make_demo_app("en")?;
    let sections = curated_menu_bar(&app);
    let find_sec = |key: &str| sections.iter().find(|s| s.menu_key == key).ok_or_else(|| format!("missing `{key}`"));

    // 1. File > New Project binds `file.new` with Cmd+N shortcut.
    let file_sec = find_sec("menu.file")?;
    let new_item = file_sec.flat_actions().into_iter().find(|t| t.command_id == "file.new").ok_or("File > New Project must bind file.new")?;
    assert_eq!(new_item.shortcut, "Cmd+N");

    // 2. Copy Graph Style sits in Edit > Clipboard (outside Paste Special); Paste Graph Style disabled without copied style.
    let edit_sec = find_sec("menu.edit")?;
    assert!(
        edit_sec.nodes.iter().any(|n| matches!(n, CuratedMenuNode::Action(t) if t.command_id == "edit.copyGraphStyle")),
        "Copy Graph Style must be a top-level Edit > Clipboard action"
    );
    let paste_special = edit_sec
        .nodes
        .iter()
        .find_map(|n| match n {
            CuratedMenuNode::Submenu { id, children, .. } if *id == "menu.edit.paste_special" => Some(children),
            _ => None,
        })
        .ok_or("missing Paste Special")?;
    assert!(!paste_special.iter().any(|n| matches!(n, CuratedMenuNode::Action(t) if t.command_id == "edit.copyGraphStyle")));
    let paste_style = edit_sec.flat_actions().into_iter().find(|t| t.command_id == "edit.pasteGraphStyle").ok_or("missing edit.pasteGraphStyle")?;
    assert!(!paste_style.enabled, "Paste Graph Style must disable when copied_graph_style is None");

    // 3. View > Language label (not "Set UI Locale"), Change > Format Object (not "Insert Object"), Remove Constant in Info Sheet.
    let view_sec = find_sec("menu.view")?;
    let lang = view_sec.flat_actions().into_iter().find(|t| t.command_id == "ui.locale.set").ok_or("missing ui.locale.set")?;
    assert_eq!(lang.localized_label, "Language");
    let change_sec = find_sec("menu.change")?;
    let obj_sub = change_sec
        .nodes
        .iter()
        .find_map(|n| match n {
            CuratedMenuNode::Submenu { id, title, .. } if *id == "menu.change.object" => Some(title.as_str()),
            _ => None,
        })
        .ok_or("missing menu.change.object")?;
    assert_eq!(obj_sub, "Format Object");
    let info_hdr_idx = change_sec.nodes.iter().position(|n| matches!(n, CuratedMenuNode::SectionHeader("Info Sheet"))).ok_or("missing Info Sheet")?;
    let rm_const_idx = change_sec
        .nodes
        .iter()
        .position(|n| matches!(n, CuratedMenuNode::Action(t) if t.command_id == "ui.info.removeConstant"))
        .ok_or("missing rm")?;
    assert!(rm_const_idx > info_hdr_idx, "Remove Constant must live under Info Sheet section");

    // 4. On figures Cut is disabled, while Paste places pictures and result tables; frozen data tables accept neither.
    let edit_enabled = |app: &UiApp, cid: &str| -> Result<bool, String> {
        let edit = curated_menu_bar(app).into_iter().find(|s| s.menu_key == "menu.edit").ok_or("missing edit")?;
        Ok(edit.flat_actions().into_iter().find(|t| t.command_id == cid).ok_or(cid)?.enabled)
    };
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ls-1" }))?;
    assert!(!edit_enabled(&app, "edit.cut")?, "edit.cut must be disabled on a layout");
    assert!(edit_enabled(&app, "edit.paste")?, "edit.paste must be enabled on an editable layout");
    let data_id = app.document().data_sheets.first().map(|d| d.id.as_str().to_owned()).ok_or("missing data sheet")?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": data_id }))?;
    assert!(edit_enabled(&app, "edit.paste")?, "edit.paste must be enabled on an editable data table");
    exec(&mut app, "sheet.freeze", json!({ "sheet_id": data_id }))?;
    for cid in ["edit.cut", "edit.paste"] {
        assert!(!edit_enabled(&app, cid)?, "{cid} must be disabled on a frozen data table");
    }
    exec(&mut app, "sheet.unfreeze", json!({ "sheet_id": data_id }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ls-1" }))?;

    // 5. Compact Letter Display disabled reason on XY-only graph states categorical-graph requirement.
    let cld_tip = curvebook_ui_egui::menus::command_tooltip(&app, "ui.graph.compactLetterDisplay").ok_or("missing cld")?;
    assert!(!cld_tip.enabled);

    // 6. Flattening Insert for overflow produces zero consecutive SectionHeaders.
    let win_sections = collect_in_window_menu_sections(&app);
    for sec in &win_sections {
        let flat = flatten_nodes_for_overflow(&sec.nodes);
        for pair in flat.windows(2) {
            assert!(
                !(matches!(pair[0], InWindowMenuNode::SectionHeader(_)) && matches!(pair[1], InWindowMenuNode::SectionHeader(_))),
                "`{}` overflow flattening emitted consecutive section headers: {:?}",
                sec.menu_key,
                pair
            );
        }
    }

    // 7. Live top menu buttons >= 24 pt height (V4.6) and checked View toggles expose AccessKit Toggled state (I9.3).
    let mut driver = ShellFixture::merge_driver_at(make_demo_app("en")?, 1280.0, 800.0);
    for key in ["menu.file", "menu.edit", "menu.view", "menu.insert", "menu.analyze", "menu.change"] {
        let btn = driver.frame_meta().find_by_widget_id(key).ok_or(key)?;
        assert!(btn.unclipped_rect.height() >= 24.0, "top menu button `{key}` height {} < 24 pt", btn.unclipped_rect.height());
    }
    driver.click_widget_id("menu.view")?;
    let nav_toggle = driver.frame_meta().find_by_widget_id("menu.ui.navigator.toggle").ok_or("missing menu.ui.navigator.toggle")?;
    let ak_nodes = driver.accesskit_tree().ok_or("missing AccessKit tree")?.nodes.as_slice();
    let (_, nav_ak) = ak_nodes.iter().find(|(id, _)| *id == nav_toggle.accesskit_id).ok_or("missing nav AccessKit node")?;
    assert!(nav_ak.toggled().is_some(), "checked View menu item must expose AccessKit toggled state");

    // 8. Theme & Vision submenu variants localize in German.
    let mut de_driver = ShellFixture::merge_driver_at(make_demo_app("de")?, 1280.0, 800.0);
    de_driver.click_widget_id("menu.view")?;
    de_driver.hover_widget_id("menu.ui.theme.set")?;
    let dark_opt = de_driver.frame_meta().find_by_widget_id("popup.menu.ui.theme.set.opt.dark").ok_or("missing de dark theme opt")?;
    assert_eq!(dark_opt.label, "Dunkel");
    Ok(())
}
