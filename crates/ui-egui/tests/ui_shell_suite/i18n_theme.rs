//! Integration tests for `curvebook-ui-egui` theming, WCAG 2.1 AA contrast, font feature
//! handling, and multi-locale scientific internationalization, RTL layout helpers, and number formatting.
#![allow(clippy::unwrap_used)]

use crate::prelude::*;

use curvebook_doc::SheetSection;
use curvebook_format::{export_datasheet_to_csv, import_csv_to_datasheet};
use curvebook_math::{AxisScale, PValueFormat};
use curvebook_ui_egui::bundled_fonts_enabled;
use curvebook_ui_egui::i18n::{
    all_keys, command_label, locale_display_name, mirror_x_for_rtl, normalize_locale, sheet_section_label, table_kind_label, tr_or,
    translate_command_label, try_tr,
};
use curvebook_ui_egui::theme::{
    WCAG_AA_TEXT_MIN_RATIO, WCAG_AA_UI_MIN_RATIO, WCAG_AAA_TEXT_MIN_RATIO, bundled_font_entries, install_fonts, wcag_contrast_ratio,
};

#[test]
fn wcag_contrast_meets_aa_for_light_dark_and_high_contrast() {
    assert!((wcag_contrast_ratio(Rgba8::BLACK, Rgba8::WHITE) - 21.0).abs() < 1e-9);
    assert!((wcag_contrast_ratio(Rgba8::rgb(29, 78, 216), Rgba8::WHITE) - wcag_contrast_ratio(Rgba8::WHITE, Rgba8::rgb(29, 78, 216))).abs() < 1e-12);

    for mode in UiThemeMode::ALL {
        let spec = UiThemeSpec::for_mode(mode);
        assert_eq!((spec.mode, spec.bg, spec.surface, spec.paper_white), (mode, spec.panel_bg, spec.surface_bg, Rgba8::WHITE));
        for (lbl, fg, bg, min) in [
            ("primary/surface", spec.text_primary, spec.surface, WCAG_AA_TEXT_MIN_RATIO),
            ("primary/bg", spec.text_primary, spec.bg, WCAG_AA_TEXT_MIN_RATIO),
            ("muted/surface", spec.text_muted, spec.surface, WCAG_AA_TEXT_MIN_RATIO),
            ("muted/bg", spec.text_muted, spec.bg, WCAG_AA_TEXT_MIN_RATIO),
            ("accent/surface", spec.accent, spec.surface, WCAG_AA_TEXT_MIN_RATIO),
            ("border/surface", spec.border, spec.surface, WCAG_AA_UI_MIN_RATIO),
            ("border/bg", spec.border, spec.bg, WCAG_AA_UI_MIN_RATIO),
        ] {
            let ratio = wcag_contrast_ratio(fg, bg);
            assert!(ratio >= min, "{mode:?} {lbl}={ratio:.2}");
        }
        assert!(spec.meets_wcag_aa() && spec.meets_wcag_aa_borders());
        let decoded: UiThemeSpec = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
        assert_eq!(decoded, spec);
    }

    let hc = UiThemeSpec::high_contrast();
    assert!(hc.primary_text_contrast() >= WCAG_AAA_TEXT_MIN_RATIO && hc.muted_text_contrast() >= WCAG_AAA_TEXT_MIN_RATIO);
    assert!(
        hc.primary_text_contrast() > UiThemeSpec::light().primary_text_contrast()
            && hc.primary_text_contrast() > UiThemeSpec::dark().primary_text_contrast()
    );
}

#[test]
fn all_locales_are_complete_and_genuinely_translated() {
    assert!(!LOCALES.is_empty() && LOCALES[0] == "en");

    let keys: Vec<&'static str> = all_keys().collect();
    assert!(!keys.is_empty());
    assert_eq!((catalog_len(), missing_translations().is_empty()), (keys.len(), true));
    assert_eq!(keys.len(), keys.iter().copied().collect::<HashSet<_>>().len());

    let required_keys = [
        "menu.file",
        "menu.edit",
        "menu.view",
        "menu.insert",
        "menu.analyze",
        "menu.change",
        "menu.arrange",
        "menu.family",
        "menu.window",
        "menu.help",
        "nav.data_tables",
        "nav.info",
        "nav.results",
        "nav.graphs",
        "nav.layouts",
        "nav.family",
        "table.xy",
        "table.column",
        "table.grouped",
        "table.contingency",
        "table.survival",
        "table.parts_of_whole",
        "table.multiple_variables",
        "table.nested",
        "analysis.one_way_anova",
        "analysis.nonlinear_regression",
        "analysis.kaplan_meier",
        "analysis.dose_response",
        "btn.ok",
        "btn.cancel",
        "btn.analyze",
        "btn.clone_pipeline",
        "btn.freeze",
        "btn.import",
        "btn.export",
        "btn.change_data_analyzed",
        "btn.apply_style_from",
        "inspector.graph_type",
        "inspector.axis_scale",
        "inspector.bubble_plot",
        "inspector.decimal_separator",
        "inspector.csv_delimiter",
        "theme.light",
        "theme.dark",
        "theme.high_contrast",
    ];
    for &locale in LOCALES {
        assert!(!locale_display_name(locale).is_empty());
        for &key in &required_keys {
            assert!(try_tr(locale, key).is_some(), "missing ({locale}, {key})");
        }
        for kind in TableKind::ALL {
            assert!(!table_kind_label(locale, kind).trim().is_empty());
        }
        for sec in [SheetSection::Data, SheetSection::Info, SheetSection::Analyses, SheetSection::Graphs, SheetSection::Layouts] {
            assert!(!sheet_section_label(locale, sec).trim().is_empty());
        }
    }

    let translated_sample = [
        "menu.file",
        "menu.edit",
        "menu.analyze",
        "nav.data_tables",
        "nav.results",
        "table.grouped",
        "table.survival",
        "table.multiple_variables",
        "btn.cancel",
        "btn.clone_pipeline",
        "btn.change_data_analyzed",
        "inspector.decimal_separator",
        "theme.high_contrast",
    ];
    for &locale in &LOCALES[1..] {
        for &key in &translated_sample {
            assert_ne!(tr(locale, key), tr("en", key), "{locale}:{key} stayed English");
        }
    }

    let has_cyr = |s: &str| s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
    let has_ar = |s: &str| s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
    let has_he = |s: &str| s.chars().any(|c| ('\u{0590}'..='\u{05FF}').contains(&c));
    assert!(has_cyr(locale_display_name("ru")) && has_ar(locale_display_name("ar")) && has_he(locale_display_name("he")));
    for &key in &keys {
        if matches!(key, "form.disclosure.active_label" | "table.xy" | "w5.grid_core.n_col" | "w5.grid_core.x_col" | "w5.grid_core.row_number_header")
        {
            continue;
        }
        assert!(try_tr("ru", key).is_none_or(has_cyr), "ru:{key}");
        assert!(try_tr("ar", key).is_none_or(has_ar), "ar:{key}");
        assert!(try_tr("he", key).is_none_or(has_he), "he:{key}");
    }

    for (raw, norm) in [
        ("EN_us", "en"),
        ("de-DE", "de"),
        ("pt_br", "pt-BR"),
        ("zh-Hans", "zh-CN"),
        ("zh-Hant-HK", "zh-TW"),
        ("it-IT", "it"),
        ("nl_NL", "nl"),
        ("pl-PL", "pl"),
        ("ru_RU", "ru"),
        ("tr-TR", "tr"),
        ("da-DK", "da"),
        ("da_DK", "da"),
        ("ar-EG", "ar"),
        ("he_IL", "he"),
        ("zz-Unknown", "en"),
    ] {
        assert_eq!(normalize_locale(raw), norm);
    }
    assert_eq!(
        (tr("zz-Unknown", "menu.file"), try_tr("en", "no.such.key"), tr("de", "no.such.key"), tr_or("de", "custom.literal").as_ref()),
        ("File", None, "", "custom.literal")
    );
    assert_eq!(command_label("de", "project.save", ""), "Projekt speichern");
    assert_eq!(command_label("ja", "ui.palette.open", ""), "コマンドパレットを開く");
    assert_eq!(translate_command_label("fr", "About CurveBook"), "À propos de CurveBook");
}

#[test]
fn locale_presets_integrate_number_policy_and_csv_options() {
    for &locale in LOCALES {
        let preset = LocalePreset::for_locale(locale);
        let comma = matches!(locale, "de" | "es" | "fr" | "pt-BR" | "it" | "nl" | "pl" | "ru" | "tr" | "da");
        assert_eq!(
            (preset.decimal_separator, preset.csv_delimiter, preset.is_rtl()),
            (if comma { ',' } else { '.' }, if comma { ';' } else { ',' }, matches!(locale, "ar" | "he")),
            "{locale}"
        );
        let csv = preset.csv_options();
        assert_eq!((csv.delimiter, csv.decimal_separator), (preset.csv_delimiter, preset.decimal_separator));
        assert_eq!(preset.format_axis_tick(12.34, AxisScale::Linear), if comma { "12,34" } else { "12.34" });
        assert_eq!(preset.format_pvalue(0.0023, PValueFormat::FourDecimal, true, true), if comma { "P = 0,0023 **" } else { "P = 0.0023 **" });
        assert_eq!(preset.format_pvalue(0.0004, PValueFormat::Apa, false, false), if comma { "< ,001" } else { "< .001" });
        assert_eq!(serde_json::from_str::<LocalePreset>(&serde_json::to_string(&preset).unwrap()).unwrap(), preset);
    }

    assert_eq!(LocalePreset::publication("fr").format_axis_tick(-2.5, AxisScale::Linear), "\u{2212}2,5");
    assert_eq!((LocalePreset::comma_semicolon("en").decimal_separator, LocalePreset::comma_semicolon("en").csv_delimiter), (',', ';'));
    assert_eq!((LocalePreset::period_comma("de").decimal_separator, LocalePreset::period_comma("de").csv_delimiter), ('.', ','));

    let de_opts = LocalePreset::for_locale("de").csv_options();
    let sheet = import_csv_to_datasheet("csv-de", "Dose", "X;Y\n1,5;2,75\n3,0;4,25\n", TableKind::Xy, SubcolumnMode::Single, &de_opts).unwrap();
    assert_eq!(
        (sheet.x_or_time_cell(0, 0).unwrap().active_number(), sheet.cell(CellCoord::new(0, 0, 0)).unwrap().active_number()),
        (Some(1.5), Some(2.75))
    );
    assert_eq!(
        (sheet.x_or_time_cell(1, 0).unwrap().active_number(), sheet.cell(CellCoord::new(1, 0, 0)).unwrap().active_number()),
        (Some(3.0), Some(4.25))
    );
    assert!(export_datasheet_to_csv(&sheet, &de_opts).unwrap().contains("1,5;2,75"));
    assert!(export_datasheet_to_csv(&sheet, &LocalePreset::for_locale("en").csv_options()).unwrap().contains("1.5,2.75"));
}

#[test]
fn rtl_locale_predicates_and_mirroring_work_cleanly() {
    for code in ["ar", "he", "fa", "ur", "ar-EG", "ar_SA", "he-IL", "he_IL", "fa-IR", "ur-PK", " ar-EG "] {
        assert!(is_rtl_locale(code), "{code}");
    }
    for code in ["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da", "", "unknown"] {
        assert!(!is_rtl_locale(code), "{code}");
    }
    for (loc, rtl) in [("ar", true), ("ar-EG", true), ("he", true), ("he-IL", true), ("it", false), ("ru", false)] {
        assert_eq!(LocalePreset::for_locale(loc).is_rtl(), rtl);
    }
    assert!(LocalePreset::publication("ar").is_rtl());
    for (x, w, total, rtl, expected) in [
        (24, 120, 800, false, 24),
        (24, 120, 800, true, 656),
        (656, 120, 800, true, 24),
        (0, 800, 800, true, 0),
        (750, 100, 800, true, 0),
        (u32::MAX, 50, 800, true, 0),
    ] {
        assert_eq!(mirror_x_for_rtl(x, w, total, rtl), expected);
    }
}

#[test]
fn bundled_fonts_and_ui_app_defaults_handle_feature_modes_cleanly() {
    let (installed, entries) = (install_fonts(), bundled_font_entries());
    assert_eq!(installed, entries.len());
    if bundled_fonts_enabled() {
        assert_eq!(installed, curvebook_text::UI_FONTS.iter().filter(|(n, b)| !n.is_empty() && !b.is_empty()).count());
    } else {
        assert_eq!(installed, 0);
    }
    let app = UiApp::new();
    assert_eq!((app.theme.mode, app.theme.paper_white), (UiThemeMode::Light, Rgba8::WHITE));
    assert!(app.theme.meets_wcag_aa() && app.theme.scaled_pt(12.0) > 0.0);
}

#[test]
fn gallery_checkbox_and_palette_scope_pills_pass_wcag_contrast_across_all_themes() {
    use curvebook_doc::{DataSheet, ProjectDocument, SheetId, TableArchetype, XyTable};
    use curvebook_engine::Session;
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
    use curvebook_ui_egui::egui_shell::{Tokens, color32_to_rgba8, fonts};

    for mode in UiThemeMode::ALL {
        let t = Tokens::for_mode(mode);
        let old_ratio = wcag_contrast_ratio(color32_to_rgba8(t.on_accent), color32_to_rgba8(t.accent));
        if matches!(mode, UiThemeMode::Dark | UiThemeMode::HighContrast) {
            assert!(old_ratio < 3.0, "{mode:?} old on_accent/accent failure baseline unexpectedly high: {old_ratio:.2}");
        }
        let selected_fg_bg = wcag_contrast_ratio(color32_to_rgba8(t.on_accent), color32_to_rgba8(t.accent_strong));
        assert!(selected_fg_bg >= 4.5, "{mode:?} selected checkbox/pill on_accent/accent_strong ratio {selected_fg_bg:.2} < 4.5");

        let border_panel = wcag_contrast_ratio(color32_to_rgba8(t.accent), color32_to_rgba8(t.panel_bg));
        assert!(border_panel >= 3.0, "{mode:?} gallery checkbox accent/panel_bg border ratio {border_panel:.2} < 3.0");

        let border_surface = wcag_contrast_ratio(color32_to_rgba8(t.accent), color32_to_rgba8(t.surface_bg));
        assert!(border_surface >= 3.0, "{mode:?} palette pill accent/surface_bg border ratio {border_surface:.2} < 3.0");

        let unselected_pill = wcag_contrast_ratio(color32_to_rgba8(t.text_muted), color32_to_rgba8(t.surface_bg));
        assert!(unselected_pill >= 4.5, "{mode:?} unselected pill text_muted/surface_bg ratio {unselected_pill:.2} < 4.5");
    }

    let mut doc = ProjectDocument::new("Theme Contrast Test").unwrap();
    let ds = DataSheet::new("ds-xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap();
    doc.add_data_sheet(ds).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.theme = UiThemeSpec::for_mode(UiThemeMode::Dark);
    let tokens = Tokens::for_mode(UiThemeMode::Dark);
    app.nav.gallery.open = true;
    app.nav.gallery.selected_ids.insert(SheetId::from("ds-xy"));
    let mut views = curvebook_ui_egui::egui_shell::EguiShellViewState::default();
    let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
    let ctx = egui::Context::default();
    fonts::install_font_definitions(&ctx, fonts::build_egui_font_definitions().definitions);
    let mut gallery_meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
    let mut gallery_out = ctx.run_ui(
        egui::RawInput {
            time: Some(1.0),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            ..Default::default()
        },
        |ui| {
            let _ = curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame(ui, &app, &mut views, &mut gallery_meta, &mut intents);
        },
    );
    gallery_out.textures_delta.clear();

    fn has_fill_rect_at(shapes: &[egui::Shape], region: egui::Rect, target: egui::Color32) -> bool {
        shapes.iter().any(|s| match s {
            egui::Shape::Rect(r) => region.contains(r.rect.center()) && r.fill == target,
            egui::Shape::Vec(v) => has_fill_rect_at(v, region, target),
            _ => false,
        })
    }
    let chk_rect = gallery_meta.find_by_widget_id("gallery.card.select.ds-xy").expect("selected gallery checkbox inspect entry").clipped_rect;
    let gallery_shapes: Vec<egui::Shape> = gallery_out.shapes.into_iter().map(|c| c.shape).collect();
    assert!(has_fill_rect_at(&gallery_shapes, chk_rect, tokens.accent_strong), "Dark gallery selected checkbox must paint accent_strong fill");
    assert!(
        !has_fill_rect_at(&gallery_shapes, chk_rect, tokens.accent),
        "Dark gallery selected checkbox must not paint accent fill behind on_accent"
    );

    app.nav.gallery.open = false;
    app.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette;
    let mut pal_meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
    let mut pal_shapes = Vec::new();
    for step in 2..=4 {
        pal_meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
        let mut pal_out = ctx.run_ui(
            egui::RawInput {
                time: Some(step as f64),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                let _ = curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame(ui, &app, &mut views, &mut pal_meta, &mut intents);
            },
        );
        pal_out.textures_delta.clear();
        pal_shapes = pal_out.shapes.into_iter().map(|c| c.shape).collect();
    }
    let pill_rect = pal_meta.find_by_widget_id("palette.scope.all").expect("selected scope pill inspect entry").clipped_rect;
    assert!(has_fill_rect_at(&pal_shapes, pill_rect, tokens.active_bg), "Dark palette selected scope pill must paint active_bg toggle fill");
    assert!(!has_fill_rect_at(&pal_shapes, pill_rect, tokens.accent), "Dark palette selected scope pill must not paint accent fill");
}

#[test]
fn localized_failed_fit_banners_and_import_preview_render_non_english_strings() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DataSheet, ErrorCode, ProjectDocument, ResultSheet, ResultStatus, SheetId, TableArchetype, XyTable,
    };
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
    use curvebook_ui_egui::egui_shell::fonts;

    let keys = [
        "results.analysis_failed",
        "results.status.imported",
        "results.imported.banner_prefix",
        "status.copy_message",
        "import_preview.btn.import",
        "import_preview.err.choose_file",
        "import_preview.err.external_paths_disabled",
        "import_preview.err.must_be_integer_ge",
        "import_preview.link_source_disabled",
    ];
    for locale in ["de", "ja"] {
        for key in keys {
            let en = tr("en", key);
            let loc = tr(locale, key);
            assert!(!loc.is_empty(), "{locale} translation missing for {key}");
            assert_ne!(loc, en, "{locale} fell back to English for {key}: {loc:?}");
        }
    }

    for (locale, expected_failed, expected_copy, expected_import_btn, expected_load_btn, expected_path_err, expected_choose_err) in [
        (
            "de",
            "Analyse fehlgeschlagen",
            "Kopieren",
            "Importieren",
            "Laden",
            "Geben Sie zuerst einen Dateipfad für die Tabelle ein.",
            "Wählen Sie vor dem Importieren eine Tabellendatei aus.",
        ),
        (
            "ja",
            "解析に失敗しました",
            "コピー",
            "インポート",
            "読み込み",
            "最初にスプレッドシートファイルのパスを入力してください。",
            "インポートする前にスプレッドシートファイルを選択してください。",
        ),
    ] {
        let mut doc = ProjectDocument::new("Localized UI Test").unwrap();
        let ds = DataSheet::new("ds-xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap();
        doc.add_data_sheet(ds).unwrap();
        let spec = AnalysisSpec::new("res-failed", "ds-xy", AnalysisKind::DescriptiveStats(Default::default())).unwrap();
        let mut rs = ResultSheet::new(spec).unwrap();
        rs.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("insufficient observations") };
        doc.add_result_sheet(rs).unwrap();
        doc.active_sheet_id = Some(SheetId::from("res-failed"));

        let mut app = UiApp::from_session(Session::from_document(doc));
        app.locale = locale.to_owned();
        app.locale_preset = LocalePreset::for_locale(locale);
        let mut views = curvebook_ui_egui::egui_shell::EguiShellViewState::default();
        let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
        let ctx = egui::Context::default();
        fonts::install_font_definitions(&ctx, fonts::build_egui_font_definitions().definitions);
        let mut meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() },
            |ui| {
                let _ = curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();

        let failed_banner = meta.find_by_widget_id("result.failed.message").expect("failed result message inspect entry");
        assert!(
            failed_banner.label.contains(expected_failed) && !failed_banner.label.contains("Analysis failed"),
            "{locale} failed banner remained unlocalized: {}",
            failed_banner.label
        );
        let copy_btn = meta.find_by_widget_id("result.failed.copy").expect("failed result copy button");
        assert_eq!(copy_btn.label, expected_copy);

        app.grid.import.open_empty(&ExternalPathPolicy::RejectExternal, false);
        app.canvas_dialogs.active_dialog = ActiveDialog::ImportDataPreview;
        let mut preview_meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
        for _ in 0..2 {
            preview_meta = curvebook_ui_egui::egui_shell::FrameInspectMeta::default();
            let mut preview_out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() },
                |ui| {
                    let _ =
                        curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame(ui, &app, &mut views, &mut preview_meta, &mut intents);
                },
            );
            preview_out.textures_delta.clear();
        }

        let ok_btn = preview_meta.find_by_widget_id("modal.ok").expect("import preview ok button");
        assert_eq!(ok_btn.label, expected_import_btn);
        assert_eq!(ok_btn.disabled_reason.as_deref(), Some(expected_choose_err));
        let load_btn = preview_meta.find_by_widget_id("import_preview.btn.load_path").expect("load path button");
        assert_eq!(load_btn.label, expected_load_btn);
        assert_eq!(load_btn.disabled_reason.as_deref(), Some(expected_path_err));
    }
}

#[test]
fn import_preview_role_strip_accesskit_click_live_link_gate_and_cancel() {
    use curvebook_doc::{Cell, TableArchetype, TableKind, VariableRole};
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
    use curvebook_ui_egui::egui_shell::{FrameInspectMeta, PendingUiIntents, fonts, inspect_bridge::render_egui_shell_frame};
    use curvebook_ui_egui::import_state::{ImportState, SpreadsheetFileKind, commit_spreadsheet_import_preview};

    let mut app = UiApp::new();
    let mut views = curvebook_ui_egui::egui_shell::EguiShellViewState::default();
    let ctx = egui::Context::default();
    fonts::install_font_definitions(&ctx, fonts::build_egui_font_definitions().definitions);
    app.grid.import = ImportState {
        file_kind: SpreadsheetFileKind::Csv,
        file_name: String::from("samples.csv"),
        delimiter: ',',
        decimal_separator: '.',
        header_rows: 1,
        raw_text: String::from("Code,Concentration\n00123,1.5\n1e2,oops\nNA,2.5\n*tag,3.5\n"),
        target_kind: Some(TableKind::MultipleVariables),
        ..ImportState::default()
    };
    app.canvas_dialogs.active_dialog = ActiveDialog::ImportDataPreview;

    let render_once =
        |app: &mut UiApp, views: &mut curvebook_ui_egui::egui_shell::EguiShellViewState, events: Vec<egui::Event>| -> FrameInspectMeta {
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::new();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_egui_shell_frame(ui, app, views, &mut meta, &mut intents);
                },
            );
            out.textures_delta.clear();
            let _ = intents.commit_all_if_settled(app, false);
            meta
        };

    // Stabilize layout and verify initial AccessKit cues (including malformed cell cue "! oops").
    let _ = render_once(&mut app, &mut views, Vec::new());
    let meta = render_once(&mut app, &mut views, Vec::new());
    let role0 = meta.find_by_widget_id("import_preview.col_role.0").expect("col_role.0 pill");
    assert!(role0.enabled, "non-linked CSV role pill must be enabled");
    assert_eq!(role0.label, "Categorical", "leading-zero ID column should start Categorical");
    let role1 = meta.find_by_widget_id("import_preview.col_role.1").expect("col_role.1 pill");
    assert_eq!(role1.label, "Categorical", "mixed numeric/text column is inferred Categorical until overridden");
    let warn1 = meta.find_by_widget_id("import_preview.col_warn.1").expect("col_warn.1 badge");
    assert_eq!(warn1.label, "! 1");
    let bad_cell = meta.find_by_widget_id("import_preview.cell.1.1").expect("malformed cell inspect entry");
    assert!(bad_cell.label.contains("! oops"), "AccessKit must include malformed cue, got {:?}", bad_cell.label);

    // Click col_role.0 pill: Categorical -> Label; verify preview + commit parity.
    let center = role0.clipped_rect.center();
    let _ = render_once(
        &mut app,
        &mut views,
        vec![
            egui::Event::PointerMoved(center),
            egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let after_meta = render_once(&mut app, &mut views, Vec::new());
    let role0_after = after_meta.find_by_widget_id("import_preview.col_role.0").expect("col_role.0 after click");
    assert_eq!(role0_after.label, "Label", "clicking Categorical pill must cycle to Label");
    assert_eq!(app.grid.import.column_roles.get(&0), Some(&VariableRole::Label));

    // When Live Link is active on a file-backed CSV, role pills must disable and preview must ignore overrides.
    app.grid.import.file_path = String::from("samples.csv");
    app.grid.import.is_live_link = true;
    app.grid.import.touch();
    assert!(app.grid.import.supports_live_link());
    let linked_meta = render_once(&mut app, &mut views, Vec::new());
    let linked_role0 = linked_meta.find_by_widget_id("import_preview.col_role.0").expect("linked col_role.0");
    assert!(!linked_role0.enabled, "role override pill must disable while Live Link is enabled");
    assert!(
        linked_role0.disabled_reason.as_deref().is_some_and(|r| r.contains("Live Link")),
        "disabled role pill must expose Live Link disabled_reason in inspection data, got {:?}",
        linked_role0.disabled_reason
    );
    let linked_snap = app.grid.import.compute_preview();
    let linked_tbl = linked_snap.table.expect("linked preview table");
    assert!(linked_tbl.column_role_inferred[0], "live-linked preview must ignore column_roles overrides");

    // Disable Live Link, commit the non-linked override, verify 1:1 parity, then verify Cancel leaves zero sheets.
    app.grid.import.is_live_link = false;
    app.grid.import.file_path.clear();
    app.grid.import.touch();
    commit_spreadsheet_import_preview(&mut app).expect("commit overridden CSV");
    let TableArchetype::MultipleVariables(mv) = &app.document().data_sheets[0].archetype else { panic!("expected MV") };
    assert_eq!(mv.variables[0].role, VariableRole::Label);
    assert_eq!(mv.variables[0].cells.as_slice(), &[Cell::text("00123"), Cell::text("1e2"), Cell::text("NA"), Cell::text("*tag")]);
    app.execute_command("edit.undo", serde_json::json!({})).expect("undo commit");
    assert!(app.document().data_sheets.is_empty());

    app.canvas_dialogs.active_dialog = ActiveDialog::ImportDataPreview;
    let mut cancel_intents = PendingUiIntents::new();
    cancel_intents.push(curvebook_ui_egui::egui_shell::UiIntent::CloseImportDataPreview);
    let _ = cancel_intents.commit_all_if_settled(&mut app, false);
    assert!(app.grid.import.column_roles.is_empty());
    assert!(app.document().data_sheets.is_empty());
}

fn is_allowed_studio_invariant_label(widget_id: &str, label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return true;
    }
    // User-authored dataset/series/variable/constant/graph/formula-function chips carry user or math identifiers.
    if widget_id.starts_with("inspector.mv.fn.")
        || widget_id.starts_with("inspector.mv.var.")
        || widget_id.starts_with("inspector.mv.insert_var.")
        || widget_id.starts_with("inspector.info.const.")
        || widget_id.starts_with("inspector.layout.add.")
        || widget_id.starts_with("inspector.graph.mv.level.")
        || widget_id.starts_with("inspector.graph.series.")
            && widget_id.strip_prefix("inspector.graph.series.").is_some_and(|s| s.chars().all(|c| c.is_ascii_digit()))
    {
        return true;
    }
    // Pure symbols, punctuation, numeric/unit/hex/percentage/ratio/angle tokens.
    if matches!(
        trimmed,
        "«" | "»"
            | "-"
            | "+"
            | "●"
            | "■"
            | "▲"
            | "◆"
            | "•"
            | "fx"
            | "⊞"
            | "ⓘ"
            | "✓"
            | "◈"
            | "⌖"
            | "▤"
            | "f(x) ="
            | "X"
            | "Y"
            | "Y2"
            | "A4"
            | "25%"
            | "50%"
            | "75%"
            | "100%"
            | "85 mm"
            | "88 mm"
            | "114 mm"
            | "130 mm"
            | "174 mm"
            | "180 mm"
            | "300 DPI"
            | "600 DPI"
            | "1200 DPI"
            | "1×1"
            | "1×2"
            | "2×1"
            | "2×2"
            | "2×3"
            | "0°"
            | "-45°"
            | "45°"
            | "90°"
            | "A, B"
            | "a, b"
            | "A"
            | "B"
            | "(A)"
            | "(a)"
            | "Log10"
            | "Log2"
            | "Ln"
            | "10^x"
            | "1e-3"
            | "SD"
            | "SEM"
            | "IQR"
            | "CLD"
            | "Txt"
            | "MD"
            | "TeX"
            // Proper palette / author names.
            | "Okabe-Ito"
            | "Tol Bright"
            | "Tol Muted"
            | "Paul Tol Bright"
            | "Paul Tol Muted"
            | "Paul Tol Vibrant"
            | "Set2"
            | "Dark2"
            | "ColorBrewer Set2"
            | "ColorBrewer Dark2"
            | "Viridis"
            | "Plasma"
            | "Batlow"
            | "Lipari"
            | "Bam"
            | "Berlin"
            | "PuOr"
            | "Tufte"
            // Authentic German/English scientific cognates identical in both languages.
            | "Auto"
            | "Min"
            | "Max"
            | "Linear"
            | "Logit"
            | "Logit (0..1)"
            | "Probit"
            | "Antilog"
            | "Normal"
            | "Deutan"
            | "Protan"
            | "Tritan"
            | "Radius"
            | "Text"
            // Text annotation row whose kind ("Text") is a German cognate and whose body ("Note") is fixture text.
            | "✕ Text: Note"
    ) {
        return true;
    }
    // Pure numeric, hex color, or "N / M" counter strings (no Latin letters except hex digits after '#').
    if trimmed.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())) {
        return true;
    }
    if !trimmed.chars().any(|c| c.is_alphabetic()) {
        return true;
    }
    // Explicit fixture sheet/series/constant names if rendered standalone.
    matches!(
        trimmed,
        "Wildtype"
            | "Mutant"
            | "Control"
            | "Low"
            | "High"
            | "Male"
            | "Female"
            | "Dose (mg)"
            | "Treatment"
            | "PatientID"
            | "LogDose"
            | "VehicleMass"
            | "XY Dose"
            | "Column Assay"
            | "Grouped Factorial"
            | "KM Survival"
            | "MV Study"
            | "Assay Notes"
            | "DoseGraph"
            | "DoseGraphY2"
            | "SurvGraph"
            | "GrpGraph"
            | "ViolinGraph"
            | "ForestGraph"
            | "EstGraph"
            | "HeatGraph"
            | "MvGraph"
            | "MainLayout"
            | "Conc (nM)"
            | "Days"
            | "FitRes"
    )
}

#[test]
fn studio_inspector_de_renders_zero_tr_or_misses_and_translates_all_surfaces() {
    use std::collections::BTreeMap;

    use curvebook_doc::{
        AdditionalTick, AnalysisKind, AnnotationShapeKind, AxisSegment, AxisSpec, AxisThreshold, ColorChannelMapping, CurveSamplePoint,
        DiagnosticPlotKind, FittedCurveOverlay, GraphAnnotation, GraphAxisScale, GraphKind, GraphicalDataObject, LayoutItem, LayoutSpec,
        MultivariateGraphEncoding, MultivariatePlotMode, NonlinearFitSpec, RectPt, RegressionOverlaySpec, ResultStatus, SheetId, SizeChannelMapping,
        SourceCellId,
    };
    use curvebook_palette::{LineDashStyle, PaletteId};
    use curvebook_ui_egui::egui_shell::trailing_studio::{
        GraphStudioTab, ResultsStudioTab, StudioContextSurface, TrailingStudioContext, TrailingStudioEguiState, render_trailing_studio,
    };
    use curvebook_ui_egui::egui_shell::{FrameInspectMeta, LayoutMetrics, PendingUiIntents, ShellLayoutInput, Tokens, fonts};
    use curvebook_ui_egui::i18n::record_tr_or_misses;

    use crate::common::ShellFixture;

    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-1"),
        graph_sheet_id: SheetId::new("g-xy"),
        bounds_pt: RectPt::new(18.0, 20.0, 220.0, 160.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-2"),
        graph_sheet_id: SheetId::new("g-grp"),
        bounds_pt: RectPt::new(252.0, 20.0, 220.0, 160.0),
        scale_percent: 100.0,
        badge_override: None,
    });

    let base_app = ShellFixture::all_eight_archetypes()
        .with_result("rs-fit", "FitRes", "ds-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))), |res| {
            res.analysis.custom_title = Some(String::from("FitRes"));
            res.status = ResultStatus::UpToDate;
            res.checklist.clear();
            res.fitted_curves.push(FittedCurveOverlay {
                data_set_index: 0,
                equation_id: String::from("linear"),
                converged: true,
                ambiguous: false,
                points: vec![
                    CurveSamplePoint { x: 10.0, y: 98.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
                    CurveSamplePoint { x: 40.0, y: 62.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
                ],
            });
        })
        .with_graph_custom("g-xy", "DoseGraph", "ds-xy", |g| {
            g.initialized = true;
            g.spec.kind = GraphKind::Xy;
            if let Some(s0) = g.spec.series.first_mut() {
                s0.regression_overlay = Some(RegressionOverlaySpec {
                    result_sheet_id: SheetId::new("rs-fit"),
                    sample_segments: 32,
                    show_confidence_band: false,
                    show_prediction_band: false,
                    shaded_ribbon: false,
                });
            }
            g.spec.y_axis.segments = vec![
                AxisSegment { min: Some(0.0), max: Some(50.0), scale: GraphAxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
                AxisSegment { min: Some(60.0), max: Some(120.0), scale: GraphAxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
            ];
            g.spec.y_axis.additional_ticks.push(AdditionalTick { value: 25.0, label: Some(String::from("IC50")), draw_gridline: true });
            g.spec.y_axis.thresholds.push(AxisThreshold {
                value: 80.0,
                shade_to: Some(100.0),
                color: Rgba8::rgb(200, 60, 60),
                dash_style: LineDashStyle::Dashed,
                stroke_width_pt: 1.0,
                label: Some(String::from("Cut")),
            });
            g.spec.y2_axis = None;
        })
        .with_graph_custom("g-xy-y2", "DoseGraphY2", "ds-xy", |g| {
            g.initialized = true;
            g.spec.kind = GraphKind::Xy;
            g.spec.y2_axis = Some(AxisSpec::linear("Y2"));
            g.spec.annotations.push(GraphAnnotation::TextBox {
                bounds_pt: RectPt::new(20.0, 20.0, 80.0, 24.0),
                markdown: String::from("Note"),
                bordered: true,
            });
            g.spec.annotations.push(GraphAnnotation::LineOrArrow {
                start_pt: (10.0, 10.0),
                end_pt: (40.0, 40.0),
                arrowhead: true,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: None,
            });
            g.spec.annotations.push(GraphAnnotation::Shape {
                kind: AnnotationShapeKind::Rectangle,
                bounds_pt: RectPt::new(30.0, 30.0, 40.0, 20.0),
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 1.0,
                dash: LineDashStyle::Solid,
                fill_color: None,
            });
        })
        .with_graph("g-surv", "SurvGraph", "ds-surv", Some(GraphKind::Survival), true)
        .with_graph("g-grp", "GrpGraph", "ds-grp", Some(GraphKind::Grouped), true)
        .with_graph_custom("g-violin", "ViolinGraph", "ds-col", |g| {
            g.initialized = true;
            g.spec.kind = GraphKind::Column;
            for s in &mut g.spec.series {
                s.gdo = GraphicalDataObject::Violin {
                    fill_color: Rgba8::rgb(40, 120, 220),
                    stroke_color: Rgba8::BLACK,
                    clip_to_observed_range: true,
                    show_median_and_quartiles: true,
                    half_violin_with_points: false,
                };
            }
        })
        .with_graph("g-forest", "ForestGraph", "ds-col", Some(GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot)), true)
        .with_graph("g-est", "EstGraph", "ds-col", Some(GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot)), true)
        .with_graph("g-hm", "HeatGraph", "ds-mv", Some(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)), true)
        .with_graph_custom("g-mv", "MvGraph", "ds-mv", |g| {
            g.initialized = true;
            g.spec.kind = GraphKind::MultipleVariables;
            g.spec.multivariate = Some(MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 0,
                y_column: 3,
                color: ColorChannelMapping::Categorical { column: 1, palette: PaletteId::OkabeIto, level_order_override: None },
                size: SizeChannelMapping::Variable { column: 0, min_radius_pt: 3.0, max_radius_pt: 12.0 },
                label_column: Some(2),
                x_level_order_override: None,
                show_convex_hulls: true,
                show_confidence_ellipses: true,
            });
        })
        .with_layout("l-main", "MainLayout", layout_spec)
        .into_app();

    let ctx = egui::Context::default();
    fonts::install_font_definitions(&ctx, fonts::build_egui_font_definitions().definitions);
    let shell_layout = LayoutMetrics::CANONICAL.solve_shell_layout(ShellLayoutInput {
        viewport_w_pt: 1280.0,
        viewport_h_pt: 4800.0,
        empty_workspace: false,
        navigator_open: true,
        inspector_open: true,
        family_open: false,
        leading_user_collapsed: false,
        trailing_user_collapsed: false,
        leading_width_override_pt: None,
        trailing_width_override_pt: None,
        host_draws_menu_bar: false,
        is_rtl: false,
    });
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 4800.0));

    type ConfigureFn = Box<dyn Fn(&mut UiApp, &mut TrailingStudioEguiState)>;
    let select_sheet = |app: &mut UiApp, sheet_id: &str| {
        app.execute_command("sheet.select", serde_json::json!({ "sheet_id": sheet_id })).unwrap();
    };
    let scenarios: Vec<(&str, &str, StudioContextSurface, ConfigureFn)> = vec![
        (
            "GraphInspector::Data(XY+Overlay+Advanced)",
            "g-xy",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Data(Survival+NumberAtRisk)",
            "g-surv",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = false;
            }),
        ),
        (
            "GraphInspector::Data(Grouped+Orientation+Advanced)",
            "g-grp",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Data(Violin)",
            "g-violin",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Data(Forest)",
            "g-forest",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Data(Estimation)",
            "g-est",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Data(Heatmap+Advanced)",
            "g-hm",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Data(MV+Advanced)",
            "g-mv",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Data;
                st.graph_inspector.data_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Axes(Y+Broken+Advanced)",
            "g-xy",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Axes;
                st.graph_axis_target = 1;
                st.graph_inspector.axes_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Axes(Y2-Disabled)",
            "g-xy",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Axes;
                st.graph_axis_target = 2;
                st.graph_inspector.axes_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Axes(Y2-Enabled)",
            "g-xy-y2",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Axes;
                st.graph_axis_target = 2;
                st.graph_inspector.axes_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Axes(CategoricalGuard)",
            "g-grp",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Axes;
                st.graph_axis_target = 0;
                st.graph_inspector.axes_advanced_open = true;
                st.graph_inspector.guard_pending_axis = Some(0);
                st.graph_inspector.guard_pending_scale = Some(GraphAxisScale::Linear);
            }),
        ),
        (
            "GraphInspector::Legends",
            "g-xy",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Legends;
            }),
        ),
        (
            "GraphInspector::Annotations(Empty+Advanced)",
            "g-xy",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Annotations;
                st.graph_inspector.annotations_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Annotations(Populated+Advanced)",
            "g-xy-y2",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Annotations;
                st.graph_inspector.annotations_advanced_open = true;
            }),
        ),
        (
            "GraphInspector::Canvas",
            "g-xy",
            StudioContextSurface::GraphInspector,
            Box::new(|_app, st| {
                st.graph_tab = GraphStudioTab::Canvas;
            }),
        ),
        ("PageLayoutComposer(SelectedPanel)", "l-main", StudioContextSurface::PageLayoutComposer, Box::new(|_app, _st| {})),
        ("TableSelection", "ds-col", StudioContextSurface::TableSelection, Box::new(|_app, _st| {})),
        (
            "DataPointDrillBack",
            "g-xy",
            StudioContextSurface::DataPointDrillBack,
            Box::new(|app, _st| {
                app.brushed_cell = Some(SourceCellId { sheet_id: SheetId::new("ds-xy"), row: 0, col: 0, subcol: 0 });
            }),
        ),
        ("MetadataHooks", "info-1", StudioContextSurface::MetadataHooks, Box::new(|_app, _st| {})),
        (
            "MultipleVariablesFormula(Editor)",
            "ds-mv",
            StudioContextSurface::MultipleVariablesFormula,
            Box::new(|_app, st| {
                st.mv.sub_tab = 0;
            }),
        ),
        (
            "MultipleVariablesFormula(RoleAndLevels)",
            "ds-mv",
            StudioContextSurface::MultipleVariablesFormula,
            Box::new(|_app, st| {
                st.mv.sub_tab = 1;
            }),
        ),
        (
            "ResultsInterpret(Assumptions-Empty)",
            "rs-fit",
            StudioContextSurface::ResultsInterpret,
            Box::new(|_app, st| {
                st.results_tab = ResultsStudioTab::Assumptions;
            }),
        ),
        (
            "ResultsInterpret(Methods)",
            "rs-fit",
            StudioContextSurface::ResultsInterpret,
            Box::new(|_app, st| {
                st.results_tab = ResultsStudioTab::Methods;
            }),
        ),
    ];

    let render_one = |locale: &str,
                      sheet_id: &str,
                      cfg: &ConfigureFn|
     -> (StudioContextSurface, BTreeMap<String, String>, BTreeMap<String, String>, Vec<String>) {
        let mut app = base_app.clone();
        select_sheet(&mut app, sheet_id);
        app.locale = locale.to_owned();
        app.locale_preset = LocalePreset::for_locale(locale);
        let mut st = TrailingStudioEguiState::default();
        cfg(&mut app, &mut st);
        let tokens = Tokens::from_theme_spec(&app.theme, locale);
        tokens.apply_to_ctx(&ctx);
        let mut meta = FrameInspectMeta { viewport_rect: screen, ..Default::default() };
        let mut intents = PendingUiIntents::default();
        let mut surface_out = StudioContextSurface::TableSelection;
        let (_, misses) = record_tr_or_misses(|| {
            let mut out = ctx.run_ui(egui::RawInput { time: Some(1.0), screen_rect: Some(screen), ..Default::default() }, |ui| {
                meta.viewport_rect = screen;
                let report = render_trailing_studio(
                    ui,
                    &app,
                    &mut st,
                    TrailingStudioContext {
                        tokens: &tokens,
                        layout: shell_layout,
                        enabled: true,
                        focused: true,
                        selected_panel_index: Some(0),
                        selected_graph_annotation: None,
                    },
                    &mut meta,
                    &mut intents,
                );
                surface_out = report.surface;
            });
            out.textures_delta.clear();
        });
        let mut labels = BTreeMap::new();
        let mut disabled_reasons = BTreeMap::new();
        for e in meta.entries.into_iter().filter(|e| e.widget_id.starts_with("inspector.")) {
            if let Some(reason) = e.disabled_reason.filter(|t| !t.trim().is_empty()) {
                disabled_reasons.insert(e.widget_id.clone(), reason);
            }
            let text = e.full_label.unwrap_or(e.label);
            labels.insert(e.widget_id, text);
        }
        (surface_out, labels, disabled_reasons, misses)
    };

    let mut total_translated = 0usize;
    let mut all_misses: Vec<String> = Vec::new();
    let mut untranslated_violations: Vec<String> = Vec::new();

    for (name, sheet_id, expected_surface, cfg) in &scenarios {
        let (en_surface, en_labels, en_disabled, en_misses) = render_one("en", sheet_id, cfg);
        let (de_surface, de_labels, de_disabled, de_misses) = render_one("de", sheet_id, cfg);
        assert_eq!(en_surface, *expected_surface, "{name}: unexpected en surface");
        assert_eq!(de_surface, *expected_surface, "{name}: unexpected de surface");
        for m in en_misses {
            all_misses.push(format!("{name} [en]: {m}"));
        }
        for m in de_misses {
            all_misses.push(format!("{name} [de]: {m}"));
        }

        let mut scenario_translated = 0usize;
        for (wid, de_lbl) in &de_labels {
            if let Some(en_lbl) = en_labels.get(wid) {
                if de_lbl != en_lbl {
                    scenario_translated += 1;
                } else if !is_allowed_studio_invariant_label(wid, de_lbl) {
                    untranslated_violations.push(format!("{name}: {wid} stayed English (`{de_lbl}`)"));
                }
            }
        }
        for (wid, de_reason) in &de_disabled {
            if let Some(en_reason) = en_disabled.get(wid)
                && de_reason == en_reason
                && !is_allowed_studio_invariant_label(wid, de_reason)
            {
                untranslated_violations.push(format!("{name}: {wid} disabled_reason stayed English (`{de_reason}`)"));
            }
        }
        assert!(scenario_translated > 0, "{name}: expected at least one translated Studio label in de (saw {} entries)", de_labels.len());
        total_translated += scenario_translated;
    }

    assert!(all_misses.is_empty(), "Studio tr_or catalog misses detected:\n{}", all_misses.join("\n"));
    assert!(untranslated_violations.is_empty(), "Studio labels remained untranslated in de:\n{}", untranslated_violations.join("\n"));
    assert!(total_translated >= 80, "expected broad translated Studio coverage across all 7 surfaces, got {total_translated}");

    // Verify an actually rendered German hover tooltip on an icon-only Studio button (`inspector.collapse_rail`).
    let mut hover_app = base_app.clone();
    select_sheet(&mut hover_app, "g-xy");
    hover_app.set_locale("de");
    hover_app.nav.inspector_open = true;
    hover_app.egui_views.trailing_collapsed_rail = false;
    let mut driver = crate::common::make_default_driver(hover_app);
    driver.hover_widget_id("inspector.collapse_rail").expect("hover Studio collapse rail button");
    let visible_tips = driver.visible_tooltip_texts();
    assert!(
        visible_tips.iter().any(|t| t.contains("Studio einklappen")),
        "expected German rendered hover tooltip for collapse button, got {visible_tips:?}"
    );
    assert!(
        visible_tips.iter().all(|t| !t.contains("Collapse Studio")),
        "rendered German hover tooltip must not retain English text: {visible_tips:?}"
    );
}

#[test]
fn cb_1321_preferences_general_and_disclosure_modified_count_are_localized() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, MultiplicityMethod, OneWayAnovaSpec, SheetId};
    use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};

    let mut app = UiApp::new();
    app.set_locale("de");
    let shortcuts = app.shortcuts.clone();
    app.egui_views.app_modals.open_preferences(&shortcuts, None);
    let mut driver = crate::common::make_default_driver(app);
    driver.run_settled();
    let alt_chk = driver.frame_meta().find_by_widget_id("prefs.general.alt_selects_menu_bar").expect("missing alt checkbox");
    assert_ne!(alt_chk.label, "Alt key focuses the menu bar", "CB-1321: Preferences checkbox must be localized in de");
    assert!(alt_chk.label.contains("Alt-Taste"), "unexpected de label: `{}`", alt_chk.label);

    let mut app2 = UiApp::new();
    app2.set_locale("de");
    app2.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-1", "kind": "column", "cols": 3, "rows": 3 })).expect("create data");
    let mut anova = OneWayAnovaSpec::default();
    anova.multiplicity.method = MultiplicityMethod::Hommel;
    let spec = AnalysisSpec::new(SheetId::new("res-1"), SheetId::new("ds-1"), AnalysisKind::OneWayAnova(anova)).expect("spec");
    app2.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-1") };
    app2.canvas_dialogs.edit_params = EditAnalysisParametersState {
        draft: Some(spec),
        active_tab: String::from("multiple_comparisons"),
        pending_create: true,
        ..Default::default()
    };
    let mut drv2 = crate::common::make_default_driver(app2);
    drv2.run_settled();
    let more_hdr = drv2.frame_meta().find_by_widget_id("edit.post_hoc.more_toggle").expect("missing more_toggle");
    assert_eq!(
        more_hdr.label, "Weitere Methoden: Hommel",
        "CB-1321/R36.13: collapsed single-select method disclosure must show localized active-choice label in de, got `{}`",
        more_hdr.label
    );

    // Multi-option Advanced disclosure must still use the localized "(1 geändert)" modified badge in de.
    let mut app3 = UiApp::new();
    app3.set_locale("de");
    app3.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-tg", "kind": "column", "cols": 2, "rows": 4 }))
        .expect("create data");
    let tg = curvebook_doc::TwoGroupSpec { bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()), ..Default::default() };
    let tg_spec = AnalysisSpec::new(SheetId::new("res-tg"), SheetId::new("ds-tg"), AnalysisKind::TwoGroupComparison(tg)).expect("tg spec");
    app3.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-tg") };
    app3.canvas_dialogs.edit_params = EditAnalysisParametersState { draft: Some(tg_spec), pending_create: true, ..Default::default() };
    let mut drv3 = crate::common::make_default_driver(app3);
    drv3.run_settled();
    // Auto-opened because bootstrap_ci is enabled; collapse to inspect the "(1 geändert)" badge.
    drv3.click_widget_id("edit.tg.advanced_options_toggle").expect("collapse Advanced");
    drv3.run_settled();
    let adv_hdr = drv3.frame_meta().find_by_widget_id("edit.tg.advanced_options_toggle").expect("missing advanced_options_toggle");
    assert!(
        adv_hdr.label.contains("1 geändert") && !adv_hdr.label.contains("modified"),
        "CB-1321: collapsed multi-option Advanced disclosure modified suffix must stay localized in de, got `{}`",
        adv_hdr.label
    );
}

#[test]
fn preferences_language_lists_all_active_locales_directly_without_draft_suffix() {
    use curvebook_ui_egui::egui_shell::app_modals::PreferencesCategory;
    use curvebook_ui_egui::i18n::{BETA_ACTIVE_LOCALES, locale_picker_label};

    let mut app = UiApp::new();
    let shortcuts = app.shortcuts.clone();
    app.egui_views.app_modals.open_preferences(&shortcuts, Some(PreferencesCategory::Language));
    let mut driver = crate::common::make_default_driver(app);
    driver.run_settled();

    assert!(driver.frame_meta().find_by_widget_id("prefs.language.draft_toggle").is_none(), "Draft languages toggle must be retired");
    for &code in BETA_ACTIVE_LOCALES {
        let entry = driver
            .frame_meta()
            .find_by_widget_id(&format!("prefs.locale.{code}"))
            .unwrap_or_else(|| panic!("active locale `{code}` missing in Preferences > Language"));
        assert_eq!(entry.label, locale_picker_label(code));
        assert!(!entry.label.contains("[Draft]"), "unexpected [Draft] suffix for `{code}`: `{}`", entry.label);
    }
    driver.click_widget_id("prefs.locale.es").expect("select Spanish locale");
    assert_eq!(driver.state().app.locale, "es");
}
