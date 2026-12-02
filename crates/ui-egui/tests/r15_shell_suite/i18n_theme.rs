//! Integration tests for `curvebook-ui-egui` theming, WCAG 2.1 AA contrast, font feature
//! handling, and multi-locale scientific internationalization, RTL layout helpers, and number formatting.
#![allow(clippy::unwrap_used)]

use std::collections::HashSet;

use curvebook_doc::{CellCoord, SheetSection, SubcolumnMode, TableKind};
use curvebook_format::{export_datasheet_to_csv, import_csv_to_datasheet};
use curvebook_math::{AxisScale, PValueFormat};
use curvebook_palette::Rgba8;
use curvebook_ui_egui::i18n::{
    LOCALES, LocalePreset, all_keys, catalog_len, command_label, is_rtl_locale, locale_display_name, mirror_x_for_rtl, missing_translations,
    normalize_locale, sheet_section_label, table_kind_label, tr, tr_or, translate_command_label, try_tr,
};
use curvebook_ui_egui::theme::{
    UiThemeMode, UiThemeSpec, WCAG_AA_TEXT_MIN_RATIO, WCAG_AA_UI_MIN_RATIO, WCAG_AAA_TEXT_MIN_RATIO, bundled_font_entries, install_fonts,
    wcag_contrast_ratio,
};
use curvebook_ui_egui::{UiApp, bundled_fonts_enabled};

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
    let expected = ["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da", "ar", "he"];
    assert_eq!((LOCALES, LOCALES.len(), catalog_len(), missing_translations().is_empty()), (&expected[..], 17, 1381, true));

    let keys: Vec<&'static str> = all_keys().collect();
    assert_eq!(keys.len(), keys.iter().copied().collect::<HashSet<_>>().len());

    let required_keys = [
        "menu.file",
        "menu.edit",
        "menu.insert",
        "menu.analyze",
        "menu.graph",
        "menu.view",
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
        if matches!(key, "table.xy" | "w5.grid_core.n_col" | "w5.grid_core.x_col" | "w5.grid_core.row_number_header") {
            continue;
        }
        assert!(has_cyr(tr("ru", key)), "ru:{key}");
        assert!(has_ar(tr("ar", key)), "ar:{key}");
        assert!(has_he(tr("he", key)), "he:{key}");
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
        assert_eq!(installed, curvebook_text::BUNDLED_FONTS.iter().filter(|(n, b)| !n.is_empty() && !b.is_empty()).count());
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
    assert!(has_fill_rect_at(&pal_shapes, pill_rect, tokens.accent_strong), "Dark palette selected scope pill must paint accent_strong fill");
    assert!(!has_fill_rect_at(&pal_shapes, pill_rect, tokens.accent), "Dark palette selected scope pill must not paint accent fill behind on_accent");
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

        app.grid.import_preview.open_empty(&ExternalPathPolicy::RejectExternal, false);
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
