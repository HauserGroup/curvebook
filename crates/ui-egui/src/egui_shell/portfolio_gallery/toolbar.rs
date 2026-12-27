//! Portfolio Gallery primary and batch toolbars, sort dropdown, and flow-row layout.

use super::{
    CornerRadius, FontId, FrameInspectEntryInput, FrameInspectMeta, GalleryBtnSpec, GalleryFolderCounts, GalleryFrameIo, GallerySortOrder, Id,
    PendingUiIntents, Pos2, ProjectDocument, RichText, SafeClamp, Sense, SheetFolderKind, SheetId, Stroke, TickSliderSpec, TickSliderStop, Tokens,
    UiApp, UiIntent, Vec2, ZLayer, dropdown, gallery_action_button, inspect_input, json, tick_slider, tr, tr_or_fallback, trigger_gallery_delete,
};

fn gallery_text_item_width(ui: &egui::Ui, tokens: &Tokens, label: &str) -> f32 {
    let min_h = tokens.metrics.min_hit_target_pt;
    let text_w = egui::WidgetText::from(RichText::new(label).small())
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Small)
        .size()
        .x;
    (text_w + ui.spacing().button_padding.x * 2.0 + 4.0).max(min_h)
}

fn pack_flow_rows(widths: &[f32], max_w: f32, gap: f32) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0usize;
    let mut used = 0.0_f32;
    let limit = max_w.max(120.0);
    for (idx, &w) in widths.iter().enumerate() {
        let step = if idx == start { w } else { gap + w };
        if idx > start && used + step > limit {
            rows.push(start..idx);
            start = idx;
            used = w;
        } else {
            used += step;
        }
    }
    if start < widths.len() {
        rows.push(start..widths.len());
    }
    rows
}

pub(super) struct GalleryPrimaryToolbarSpec<'a> {
    pub(super) inner_w: f32,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
    pub(super) visible_ids: &'a [SheetId],
    pub(super) selected_count: usize,
    pub(super) hidden_selected_count: usize,
    pub(super) counts: GalleryFolderCounts,
}

fn render_gallery_sort_dropdown(
    bar: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    enabled: bool,
    (sort_text, sort_w): (&str, f32),
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = app.locale.as_str();
    let cur_sort = app.nav.gallery.sort_order;
    let mut chosen_sort: Option<GallerySortOrder> = None;
    let sort_drop = dropdown("gallery.sort", RichText::new(sort_text).size(tokens.metrics.font_ui_body_pt).color(tokens.text_primary))
        .width(sort_w)
        .height(tokens.metrics.min_hit_target_pt)
        .enabled(enabled)
        .accessible_name(sort_text.to_owned())
        .show_ui(bar, |pop_ui| {
            let row_w = pop_ui.available_width().max(sort_w);
            for opt in GallerySortOrder::ALL {
                let is_sel = opt == cur_sort;
                let opt_lbl = tr_or_fallback(locale, opt.label_key(), opt.slug());
                let (row_r, row_resp) = pop_ui
                    .allocate_exact_size(Vec2::new(row_w, tokens.metrics.min_hit_target_pt), if enabled { Sense::click() } else { Sense::hover() });
                crate::egui_shell::widgets::paint_hover_row(
                    pop_ui,
                    row_r,
                    CornerRadius::same(tokens.metrics.radius_md),
                    row_resp.hovered(),
                    is_sel,
                    tokens,
                );
                let col = if is_sel { tokens.selected_accent_text() } else { tokens.text_primary };
                let font_id = FontId::proportional(tokens.metrics.font_ui_body_pt);
                let galley = pop_ui.painter().layout_no_wrap(opt_lbl.to_owned(), font_id, col);
                let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(pop_ui.painter(), row_r, &galley);
                pop_ui.painter().galley(Pos2::new(row_r.left() + tokens.metrics.space_md, text_y), galley, col);
                let ak_lbl = opt_lbl.to_owned();
                row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::ListBoxOption, enabled, is_sel, ak_lbl.clone()));
                pop_ui.ctx().accesskit_node_builder(row_resp.id, |node| {
                    node.set_selected(is_sel);
                });
                meta.record_response(
                    pop_ui,
                    &row_resp,
                    FrameInspectEntryInput {
                        widget_id: &format!("gallery.sort.{}", opt.slug()),
                        role: "option",
                        label: opt_lbl,
                        command_id: None,
                        value: is_sel.then_some(json!(true)),
                        enabled,
                        disabled_reason: None,
                        z_layer: ZLayer::DropdownMenu,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if row_resp.clicked() && enabled {
                    if !is_sel {
                        chosen_sort = Some(opt);
                    }
                    pop_ui.close();
                }
            }
        });
    meta.record_response(
        bar,
        &sort_drop.response,
        inspect_input("gallery.sort", "combobox", sort_text, None, Some(json!(cur_sort.slug())), enabled, ZLayer::Workspace),
    );
    if let Some(next_sort) = chosen_sort {
        intents.push(UiIntent::SetGalleryViewOptions { search_query: None, sort_order: Some(next_sort), current_family_only: None });
    }
}

pub(super) fn render_gallery_primary_toolbar(ui: &mut egui::Ui, app: &UiApp, spec: GalleryPrimaryToolbarSpec<'_>, io: &mut GalleryFrameIo<'_>) {
    let GalleryPrimaryToolbarSpec { inner_w, tokens, enabled, visible_ids, selected_count, hidden_selected_count, counts } = spec;
    let GalleryFrameIo { views, meta, intents } = io;
    let locale = app.locale.as_str();
    let gap = tokens.metrics.space_xs + 1.0;

    let heading = tr_or_fallback(locale, "w5.gallery.title", "Sheet Gallery");
    let heading_w = egui::WidgetText::from(RichText::new(heading).strong())
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body)
        .size()
        .x
        + 6.0;

    let sel_lbl = (selected_count >= 2 || hidden_selected_count > 0).then(|| {
        if hidden_selected_count > 0 {
            format!("{selected_count} {} ({hidden_selected_count} hidden)", tr(locale, "nav.selected_suffix"))
        } else {
            format!("{selected_count} {}", tr(locale, "nav.selected_suffix"))
        }
    });
    let sel_badge_w = sel_lbl.as_deref().map(|lbl| {
        egui::WidgetText::from(RichText::new(lbl).small().strong())
            .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Small)
            .size()
            .x
            + tokens.metrics.space_sm * 2.0
            + 6.0
    });

    let clear_lbl = tr_or_fallback(locale, "gallery.clear_selection", "Clear");
    let clear_enabled = enabled && selected_count > 0;
    let search_hint = tr_or_fallback(locale, "w5.gallery.search", "Search sheets");
    let search_desired_w = (inner_w * 0.18).clamp_or_lo(96.0, 156.0);

    const FILTER_DEFS: [(Option<SheetFolderKind>, &str, &str, &str); 6] = [
        (None, "all", "gallery.filter.all", "gallery.filter.all_label"),
        (Some(SheetFolderKind::Graphs), "graphs", "gallery.filter.graphs", "nav.graphs"),
        (Some(SheetFolderKind::Layouts), "layouts", "gallery.filter.layouts", "nav.layouts"),
        (Some(SheetFolderKind::Data), "data", "gallery.filter.data", "nav.data_tables"),
        (Some(SheetFolderKind::Results), "results", "gallery.filter.results", "nav.results"),
        (Some(SheetFolderKind::Info), "info", "gallery.filter.info", "nav.info"),
    ];
    let filter_labels: Vec<String> = FILTER_DEFS
        .iter()
        .map(|&(folder_opt, _, _, key)| {
            let base = if key == "gallery.filter.all_label" { tr_or_fallback(locale, key, "All") } else { tr(locale, key) };
            format!("{base} ({})", counts.for_filter(folder_opt))
        })
        .collect();
    let active_filter_idx = FILTER_DEFS.iter().position(|&(f, _, _, _)| f == app.nav.gallery.filter_folder).unwrap_or(0);
    let active_filter_label = filter_labels.get(active_filter_idx).cloned().unwrap_or_else(|| String::from("All"));
    let _ = visible_ids;

    let cur_sort = app.nav.gallery.sort_order;
    let sort_text =
        format!("{}: {}", tr_or_fallback(locale, "gallery.sort.label", "Sort"), tr_or_fallback(locale, cur_sort.label_key(), cur_sort.slug()));
    let close_lbl = tr_or_fallback(locale, "w5.gallery.close", "Close Gallery");

    let sort_measured_w =
        ui.painter().layout_no_wrap(sort_text.clone(), FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_primary).size().x.ceil();
    let sort_w = (sort_measured_w + 34.0).clamp_or_lo(144.0, 210.0);
    let close_sz = tokens.metrics.min_hit_target_pt;

    #[derive(Clone, Copy)]
    enum PrimaryToken {
        Heading,
        SelectionBadge,
        Clear,
        Search,
        FilterDropdown,
        Sort,
        ZoomSlider,
    }

    let mut entries: Vec<(PrimaryToken, f32)> = Vec::with_capacity(7);
    entries.push((PrimaryToken::Heading, heading_w));
    if let Some(bw) = sel_badge_w {
        entries.push((PrimaryToken::SelectionBadge, bw));
        entries.push((PrimaryToken::Clear, gallery_text_item_width(ui, tokens, clear_lbl)));
    }
    entries.extend([
        (PrimaryToken::Search, search_desired_w + 10.0),
        (PrimaryToken::FilterDropdown, 128.0),
        (PrimaryToken::Sort, sort_w + 2.0),
        (PrimaryToken::ZoomSlider, 140.0),
    ]);

    let widths: Vec<f32> = entries.iter().map(|&(_, w)| w).collect();
    let row_pack_w = (inner_w - close_sz - gap).max(160.0);
    for (row_idx, row_range) in pack_flow_rows(&widths, row_pack_w, gap).into_iter().enumerate() {
        if row_idx > 0 {
            ui.add_space(tokens.metrics.space_xs);
        }
        ui.horizontal(|bar| {
            bar.spacing_mut().item_spacing.x = gap;
            bar.spacing_mut().slider_width = 76.0;
            for item_idx in row_range {
                match entries[item_idx].0 {
                    PrimaryToken::Heading => {
                        bar.label(
                            RichText::new(heading)
                                .font(crate::egui_shell::fonts::section_heading_font_id(bar.ctx(), tokens))
                                .color(tokens.text_strong),
                        );
                    }
                    PrimaryToken::SelectionBadge => {
                        if let Some(ref lbl_text) = sel_lbl {
                            let badge_frame = egui::Frame::NONE
                                .fill(tokens.surface_recessed)
                                .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
                                .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
                                .inner_margin(egui::Margin::symmetric(tokens.metrics.space_sm as i8, 3));
                            let lbl_resp = badge_frame
                                .show(bar, |bui| {
                                    let r = bui
                                        .add(egui::Label::new(RichText::new(lbl_text).small().strong().color(tokens.text_strong)).selectable(false));
                                    let a11y = lbl_text.clone();
                                    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y.clone()));
                                    r
                                })
                                .inner;
                            meta.record_response(
                                bar,
                                &lbl_resp,
                                inspect_input(
                                    "gallery.selection_count",
                                    "Label",
                                    lbl_text,
                                    None,
                                    Some(json!(selected_count)),
                                    true,
                                    ZLayer::Workspace,
                                ),
                            );
                        }
                    }
                    PrimaryToken::Clear => {
                        let spec = GalleryBtnSpec::new("gallery.clear_selection", clear_lbl, clear_enabled)
                            .tooltip(tr_or_fallback(locale, "gallery.clear_selection.tip", "Clear gallery selection"))
                            .disabled_reason(Some(tr_or_fallback(locale, "gallery.batch.need_selection", "Select one or more sheets first")));
                        if gallery_action_button(bar, tokens, spec, meta).clicked() && clear_enabled {
                            views.center_stage.gallery_anchor_id = None;
                            intents.push(UiIntent::SetGallerySelection { sheet_ids: Vec::new() });
                        }
                    }
                    PrimaryToken::Search => {
                        let search_resp = crate::egui_shell::ui_kit::input_border_scope(bar, tokens, |bar| {
                            bar.add_enabled(
                                enabled,
                                crate::egui_shell::ui_kit::singleline_text_edit(&mut views.center_stage.gallery_search)
                                    .id(Id::unique("gallery.search_input"))
                                    .desired_width(search_desired_w)
                                    .hint_text(search_hint),
                            )
                        });
                        if search_resp.changed() && enabled {
                            views.center_stage.last_synced_gallery_search = views.center_stage.gallery_search.clone();
                            intents.push(UiIntent::SetGalleryViewOptions {
                                search_query: Some(views.center_stage.gallery_search.clone()),
                                sort_order: None,
                                current_family_only: None,
                            });
                        }
                        meta.record_response(
                            bar,
                            &search_resp,
                            inspect_input("gallery.search_input", "textbox", search_hint, None, None, enabled, ZLayer::Workspace),
                        );
                    }
                    PrimaryToken::FilterDropdown => {
                        let mut chosen_folder: Option<&'static str> = None;
                        let drop_resp = dropdown(
                            "gallery.filter",
                            RichText::new(&active_filter_label).size(tokens.metrics.font_ui_body_pt).color(tokens.text_primary),
                        )
                        .width(126.0)
                        .height(tokens.metrics.min_hit_target_pt)
                        .enabled(enabled)
                        .accessible_name(active_filter_label.clone())
                        .show_ui(bar, |pop_ui| {
                            let row_w = pop_ui.available_width().max(136.0);
                            for (idx, &(folder_opt, folder_param, wid, _)) in FILTER_DEFS.iter().enumerate() {
                                let is_sel = app.nav.gallery.filter_folder == folder_opt;
                                let opt_lbl = filter_labels.get(idx).map(String::as_str).unwrap_or("All");
                                let (row_r, row_resp) = pop_ui.allocate_exact_size(
                                    Vec2::new(row_w, tokens.metrics.min_hit_target_pt),
                                    if enabled { Sense::click() } else { Sense::hover() },
                                );
                                crate::egui_shell::widgets::paint_hover_row(
                                    pop_ui,
                                    row_r,
                                    CornerRadius::same(tokens.metrics.radius_md),
                                    row_resp.hovered(),
                                    is_sel,
                                    tokens,
                                );
                                let col = if is_sel { tokens.selected_accent_text() } else { tokens.text_primary };
                                let font_id = FontId::proportional(tokens.metrics.font_ui_body_pt);
                                let galley = pop_ui.painter().layout_no_wrap(opt_lbl.to_owned(), font_id, col);
                                let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(pop_ui.painter(), row_r, &galley);
                                pop_ui.painter().galley(Pos2::new(row_r.left() + tokens.metrics.space_md, text_y), galley, col);
                                let ak_lbl = opt_lbl.to_owned();
                                row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::ListBoxOption, enabled, is_sel, ak_lbl.clone()));
                                pop_ui.ctx().accesskit_node_builder(row_resp.id, |node| {
                                    node.set_selected(is_sel);
                                });
                                meta.record_response(
                                    pop_ui,
                                    &row_resp,
                                    FrameInspectEntryInput {
                                        widget_id: wid,
                                        role: "option",
                                        label: opt_lbl,
                                        command_id: Some("ui.gallery.toggle"),
                                        value: is_sel.then_some(json!(true)),
                                        enabled,
                                        disabled_reason: (!enabled).then_some("Close the open dialog first"),
                                        z_layer: ZLayer::DropdownMenu,
                                        ellipsized: false,
                                        full_label: None,
                                    },
                                );
                                if row_resp.clicked() && enabled {
                                    if !is_sel {
                                        chosen_folder = Some(folder_param);
                                    }
                                    pop_ui.close();
                                }
                            }
                        });
                        meta.record_response(
                            bar,
                            &drop_resp.response,
                            inspect_input(
                                "gallery.filter",
                                "combobox",
                                &active_filter_label,
                                Some("ui.gallery.toggle"),
                                Some(json!(FILTER_DEFS[active_filter_idx].1)),
                                enabled,
                                ZLayer::Workspace,
                            ),
                        );
                        if let Some(folder_param) = chosen_folder {
                            intents.push_ui("ui.gallery.toggle", json!({ "open": true, "folder": folder_param }));
                        }
                    }
                    PrimaryToken::Sort => {
                        render_gallery_sort_dropdown(bar, app, tokens, enabled, (&sort_text, sort_w), meta, intents);
                    }
                    PrimaryToken::ZoomSlider => {
                        let zoom_lbl = "Thumbnail Zoom";
                        let zoom_val_text = format!("{:.0} pt", views.center_stage.gallery_zoom_pt.round());
                        let zoom_stops = [
                            TickSliderStop { value: 120.0, label: "S", widget_id: None },
                            TickSliderStop { value: 210.0, label: "M", widget_id: None },
                            TickSliderStop { value: 260.0, label: "L", widget_id: None },
                        ];
                        if let Some(next_zoom) = tick_slider(
                            bar,
                            tokens,
                            meta,
                            &TickSliderSpec {
                                widget_id: "gallery.zoom_slider",
                                label: zoom_lbl,
                                value: f64::from(views.center_stage.gallery_zoom_pt),
                                min: 120.0,
                                max: 260.0,
                                step: 10.0,
                                value_text: &zoom_val_text,
                                ticks: &zoom_stops,
                                width: Some(140.0),
                                compact: true,
                                enabled,
                                disabled_reason: (!enabled).then_some("Close the open dialog first"),
                                tooltip: Some("Adjust gallery thumbnail width (120–260 pt)"),
                                z_layer: ZLayer::Workspace,
                            },
                        ) {
                            views.center_stage.gallery_zoom_pt = (next_zoom as f32).clamp_or_lo(120.0, 260.0);
                        }
                    }
                }
            }
            if row_idx == 0 {
                bar.with_layout(egui::Layout::right_to_left(egui::Align::Center), |bar| {
                    let (_, close_alloc) = bar.allocate_exact_size(Vec2::splat(close_sz), if enabled { Sense::click() } else { Sense::hover() });
                    let close_resp = crate::egui_shell::ui_kit::paint_icon_button_state(
                        bar,
                        close_alloc,
                        crate::egui_shell::icons::IconId::X,
                        close_lbl,
                        close_lbl,
                        false,
                        enabled,
                    );
                    meta.record_response(
                        bar,
                        &close_resp,
                        FrameInspectEntryInput {
                            widget_id: "gallery.close",
                            role: "button",
                            label: close_lbl,
                            command_id: Some("ui.gallery.toggle"),
                            value: None,
                            enabled,
                            disabled_reason: (!enabled).then_some("Close the open dialog first"),
                            z_layer: ZLayer::Workspace,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                    if close_resp.clicked() && enabled {
                        intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
                    }
                });
            }
        });
    }
}

pub(super) struct GalleryBatchToolbarSpec<'a> {
    pub(super) doc: &'a ProjectDocument,
    pub(super) inner_w: f32,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
    pub(super) selected_ordered: &'a [SheetId],
    pub(super) visible_ids: &'a [SheetId],
    pub(super) hidden_selected_count: usize,
}

pub(super) fn render_gallery_batch_toolbar(ui: &mut egui::Ui, app: &UiApp, spec: GalleryBatchToolbarSpec<'_>, io: &mut GalleryFrameIo<'_>) {
    let GalleryBatchToolbarSpec { doc, inner_w, tokens, enabled, selected_ordered, visible_ids, hidden_selected_count } = spec;
    let GalleryFrameIo { views, meta, intents } = io;
    let locale = app.locale.as_str();
    let gap = tokens.metrics.space_xs + 1.0;
    if hidden_selected_count > 0 {
        let hidden_notice = if hidden_selected_count == 1 {
            String::from("1 selected sheet is hidden by the active search or filter and is included in batch actions.")
        } else {
            format!("{hidden_selected_count} selected sheets are hidden by the active search or filter and are included in batch actions.")
        };
        ui.horizontal_wrapped(|row| {
            let lbl = row.add(egui::Label::new(RichText::new(&hidden_notice).small().color(tokens.warning)).selectable(false));
            meta.record_response(
                row,
                &lbl,
                inspect_input(
                    "gallery.batch.hidden_selected_notice",
                    "Label",
                    &hidden_notice,
                    None,
                    Some(json!(hidden_selected_count)),
                    true,
                    ZLayer::Workspace,
                ),
            );
            let keep_visible_spec = GalleryBtnSpec::new("gallery.batch.deselect_hidden", "Keep visible only", enabled)
                .tooltip("Deselect sheets hidden by the active search or filter");
            if gallery_action_button(row, tokens, keep_visible_spec, meta).clicked() && enabled {
                let visible_only: Vec<SheetId> = selected_ordered.iter().filter(|id| visible_ids.contains(id)).cloned().collect();
                intents.push(UiIntent::SetGallerySelection { sheet_ids: visible_only });
            }
        });
    }
    let selected_graphs: Vec<SheetId> = selected_ordered.iter().filter(|id| doc.graph_sheet(id).is_some()).cloned().collect();
    let selected_renderables: Vec<SheetId> =
        selected_ordered.iter().filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()).cloned().collect();
    let selected_data: Vec<SheetId> = selected_ordered.iter().filter(|id| doc.data_sheet(id).is_some()).cloned().collect();
    let all_data_frozen = !selected_data.is_empty() && selected_data.iter().all(|id| doc.data_sheet(id).is_some_and(|ds| ds.frozen));
    let any_selected_frozen = selected_ordered.iter().any(|id| doc.data_sheet(id).is_some_and(|ds| ds.frozen));

    let split_en = enabled && selected_ordered.len() == 2;
    let place_en = enabled && !selected_graphs.is_empty();
    let style_en = place_en && doc.graph_sheets.len() >= 2;
    let export_en = enabled && !selected_renderables.is_empty();
    let csv_en = enabled && !selected_data.is_empty();
    let apply_pipe_en = csv_en && crate::dialogs_canvas::has_applicable_pipeline_pair(doc, Some(&selected_data));
    let dup_en = enabled && !selected_ordered.is_empty();
    let del_en = dup_en && !any_selected_frozen;
    let need_sel = Some(tr_or_fallback(locale, "gallery.batch.need_selection", "Select one or more sheets first"));
    let need_renderables = Some(tr_or_fallback(locale, "gallery.batch.need_renderables", "Select one or more Graph or Layout sheets"));
    let need_data = Some(tr_or_fallback(locale, "gallery.batch.need_data", "Select one or more Data tables"));
    let freeze_cmd = if all_data_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
    let freeze_lbl = if all_data_frozen {
        tr_or_fallback(locale, "gallery.batch.unfreeze", "Unfreeze")
    } else {
        tr_or_fallback(locale, "gallery.batch.freeze", "Freeze")
    };

    #[derive(Clone, Copy)]
    enum BatchAction {
        CompareSplit,
        PlaceLayout,
        ApplyStyle,
        ApplyPipeline,
        ExportFigure,
        Print,
        ExportCsv,
        Duplicate,
        Freeze,
        Delete,
    }

    let descriptors: [(BatchAction, GalleryBtnSpec<'_>); 10] = [
        (
            BatchAction::CompareSplit,
            GalleryBtnSpec::new("gallery.batch.compare_split", tr(locale, "nav.ctx.compare_split"), split_en)
                .command("ui.split.toggle")
                .disabled_reason(Some(tr_or_fallback(locale, "gallery.batch.need_two", "Select 2 sheets to compare side by side"))),
        ),
        (
            BatchAction::PlaceLayout,
            GalleryBtnSpec::new("gallery.batch.place_layout", tr_or_fallback(locale, "gallery.batch.place_layout", "Place on New Layout"), place_en)
                .tooltip(tr_or_fallback(locale, "gallery.batch.place_layout.tip", "Create a grid layout containing the selected graphs"))
                .command("layout.create")
                .disabled_reason(Some(tr_or_fallback(locale, "gallery.batch.need_graphs", "Select one or more Graph sheets"))),
        ),
        (
            BatchAction::ApplyStyle,
            GalleryBtnSpec::new("gallery.apply_style_from", tr(locale, "r13.gallery.apply_style_from"), style_en)
                .command("ui.applyStyleFrom.open")
                .disabled_reason(Some(tr_or_fallback(
                    locale,
                    "gallery.batch.need_two_graphs",
                    "Requires a selected graph and at least 2 graphs in the project",
                ))),
        ),
        (
            BatchAction::ApplyPipeline,
            GalleryBtnSpec::new("gallery.apply_pipeline", tr(locale, "gallery.batch.apply_pipeline"), apply_pipe_en)
                .command("ui.applyPipeline.open")
                .disabled_reason(Some(tr(locale, "gallery.batch.need_pipeline_donor"))),
        ),
        (
            BatchAction::ExportFigure,
            GalleryBtnSpec::new("gallery.batch.export", tr_or_fallback(locale, "gallery.batch.export", "Export Selected"), export_en)
                .command("ui.export.figure.open")
                .disabled_reason(need_renderables),
        ),
        (
            BatchAction::Print,
            GalleryBtnSpec::new("gallery.batch.print", tr_or_fallback(locale, "gallery.batch.print", "Print Selected"), export_en)
                .command("ui.print.open")
                .disabled_reason(need_renderables),
        ),
        (
            BatchAction::ExportCsv,
            GalleryBtnSpec::new("gallery.batch.export_csv", tr_or_fallback(locale, "gallery.batch.export_csv", "Export CSV"), csv_en)
                .tooltip(tr_or_fallback(locale, "gallery.batch.export_csv.tip", "Export selected Data tables to CSV or TSV"))
                .command("ui.export.tableCsv.open")
                .disabled_reason(need_data),
        ),
        (
            BatchAction::Duplicate,
            GalleryBtnSpec::new("gallery.batch.duplicate", tr_or_fallback(locale, "gallery.batch.duplicate", "Duplicate"), dup_en)
                .command("sheet.duplicate")
                .disabled_reason(need_sel),
        ),
        (BatchAction::Freeze, GalleryBtnSpec::new("gallery.batch.freeze", freeze_lbl, csv_en).command(freeze_cmd).disabled_reason(need_data)),
        (
            BatchAction::Delete,
            GalleryBtnSpec::new("gallery.batch.delete", tr_or_fallback(locale, "gallery.batch.delete", "Delete"), del_en)
                .command("sheet.delete")
                .disabled_reason(if any_selected_frozen { Some(tr(locale, "nav.frozen_badge")) } else { need_sel }),
        ),
    ];

    let widths: Vec<f32> = descriptors.iter().map(|(_, btn)| gallery_text_item_width(ui, tokens, btn.label)).collect();
    for (row_idx, row_range) in pack_flow_rows(&widths, inner_w, gap).into_iter().enumerate() {
        if row_idx > 0 {
            ui.add_space(tokens.metrics.space_xs);
        }
        ui.horizontal(|bar| {
            bar.spacing_mut().item_spacing.x = gap;
            for idx in row_range {
                let (action, ref btn_spec) = descriptors[idx];
                let btn_enabled = btn_spec.enabled;
                if gallery_action_button(
                    bar,
                    tokens,
                    GalleryBtnSpec {
                        widget_id: btn_spec.widget_id,
                        label: btn_spec.label,
                        tooltip: btn_spec.tooltip,
                        enabled: btn_enabled,
                        selected: btn_spec.selected,
                        command_id: btn_spec.command_id,
                        disabled_reason: btn_spec.disabled_reason,
                    },
                    meta,
                )
                .clicked()
                    && btn_enabled
                {
                    match action {
                        BatchAction::CompareSplit => {
                            intents.push_ui(
                                "ui.split.toggle",
                                json!({
                                    "enabled": true,
                                    "primary_sheet_id": selected_ordered[0].as_str(),
                                    "secondary_sheet_id": selected_ordered[1].as_str(),
                                }),
                            );
                            intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
                        }
                        BatchAction::PlaceLayout => {
                            intents.push(UiIntent::PlaceSelectedOntoNewLayout { graph_ids: selected_graphs.clone() });
                        }
                        BatchAction::ApplyStyle => {
                            let target_ids: Vec<&str> = selected_graphs.iter().map(SheetId::as_str).collect();
                            intents.push(UiIntent::SetLauncherOpen { open: false });
                            intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
                            intents.push_ui("ui.applyStyleFrom.open", json!({ "target_sheet_ids": target_ids }));
                        }
                        BatchAction::ApplyPipeline => {
                            let target_ids: Vec<&str> = selected_data.iter().map(SheetId::as_str).collect();
                            intents.push(UiIntent::SetLauncherOpen { open: false });
                            intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
                            intents.push_ui("ui.applyPipeline.open", json!({ "target_sheet_ids": target_ids }));
                        }
                        BatchAction::ExportFigure => {
                            if let Some(first) = selected_renderables.first() {
                                intents.push(UiIntent::OpenExportFigure {
                                    sheet_id: first.clone(),
                                    target_selected: selected_renderables.len() > 1 || selected_ordered.len() > 1,
                                });
                            }
                        }
                        BatchAction::Print => intents.push(UiIntent::OpenPrintForSheets { sheet_ids: selected_renderables.clone() }),
                        BatchAction::ExportCsv => intents.push(UiIntent::OpenCsvExportForSheets { sheet_ids: selected_data.clone() }),
                        BatchAction::Duplicate => {
                            let cmds =
                                selected_ordered.iter().map(|id| (String::from("sheet.duplicate"), json!({ "sheet_id": id.as_str() }))).collect();
                            intents.push(UiIntent::EngineCommandGroup { commands: cmds });
                        }
                        BatchAction::Freeze => {
                            let cmds = selected_data.iter().map(|id| (String::from(freeze_cmd), json!({ "sheet_id": id.as_str() }))).collect();
                            intents.push(UiIntent::EngineCommandGroup { commands: cmds });
                        }
                        BatchAction::Delete => trigger_gallery_delete(app, selected_ordered, hidden_selected_count > 0, views, intents, bar.ctx()),
                    }
                }
            }
        });
    }
}
