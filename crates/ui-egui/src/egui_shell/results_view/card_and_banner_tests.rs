//! Tests for content-sized Results Tier-1 card, <= 540 pt wrapped footnotes, wrapped standalone
//! banners with narrow-width stacking, and recognizable bordered resting inline action buttons.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, NonlinearFitSpec, ProjectDocument, ResultCell, ResultProvenance, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SheetId,
};
use egui::{Pos2, Rect, vec2};

use crate::theme::UiThemeMode;

use super::*;

fn make_compact_result_doc(footnotes: Vec<String>) -> (ProjectDocument, SheetId) {
    let mut doc = ProjectDocument::default();
    let rs_id = SheetId::new("res-compact");
    let spec = AnalysisSpec::new(
        rs_id.clone(),
        SheetId::new("ds-1"),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-Fit Values & Confidence Intervals"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Best-fit value"), String::from("Dependency")],
        row_labels: vec![String::from("Bottom"), String::from("Top"), String::from("LogEC50")],
        rows: vec![
            vec![ResultCell::Number { value: 3.5, prefix: None, units: None }, ResultCell::Number { value: 0.12, prefix: None, units: None }],
            vec![ResultCell::Number { value: 98.4, prefix: None, units: None }, ResultCell::Number { value: 0.18, prefix: None, units: None }],
            vec![ResultCell::Number { value: -8.0, prefix: None, units: None }, ResultCell::Number { value: 0.42, prefix: None, units: None }],
        ],
        footnotes,
    });
    doc.result_sheets.push(rs);
    doc.active_sheet_id = Some(rs_id.clone());
    (doc, rs_id)
}

fn max_footnote_galley_width(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<f32> {
    let mut best: Option<f32> = None;
    let mut visit = |s: &egui::Shape| {
        if let egui::Shape::Text(ts) = s
            && ts.galley.text().contains(needle)
        {
            best = Some(best.map_or(ts.galley.size().x, |cur| cur.max(ts.galley.size().x)));
        }
    };
    for cs in shapes {
        match &cs.shape {
            egui::Shape::Vec(v) => v.iter().for_each(&mut visit),
            other => visit(other),
        }
    }
    best
}

#[test]
fn compact_results_card_hugs_content_with_backdrop_margin_and_caps_footnotes_at_540pt() {
    let long_fn = "Status: Converged · R² = 0.9994 · DF = 14 · Sy.x = 1.24 · RSS = 21.5 · Iterations = 8 — with additional diagnostic explanatory prose that must wrap cleanly at or below 540 pt rather than stretching across the entire 1280 pt pane.";
    let (doc, rs_id) = make_compact_result_doc(vec![
        long_fn.to_owned(),
        String::from(
            "Asymptotic SEs omitted under profile-likelihood CIs (enable \"Show Std. Error column\" under Output › Advanced in Parameters or switch to Wald CIs to display).",
        ),
    ]);
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut rv = ResultsViewEguiState::default();
    let mut report = ResultsViewFrameReport::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                report = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
            });
        out.textures_delta.clear();
        shapes = out.shapes;
    }

    let body = report.body_rect_pt.expect("body rect");
    let card = report.card_rect_pt.expect("card rect");
    let m = tokens.metrics.space_md;
    // Crisp 8 pt backdrop margin on leading/top edges.
    assert!((card.left() - (body.left() + m)).abs() <= 1.0, "left backdrop margin: card={card:?}, body={body:?}");
    assert!((card.top() - (body.top() + m)).abs() <= 1.0, "top backdrop margin: card={card:?}, body={body:?}");
    // Compact 2-column table + 540 pt footnotes leaves generous backdrop on the right & bottom.
    assert!(card.right() < body.right() - 200.0, "compact card should hug content width: card={card:?}, body={body:?}");
    assert!(card.bottom() < body.bottom() - 200.0, "compact card should hug content height: card={card:?}, body={body:?}");

    // Footnote prose strictly respects V5.9 <= 540 pt line width.
    let fn_w = max_footnote_galley_width(&shapes, "Status: Converged").expect("rendered footnote galley");
    assert!(fn_w <= super::PROSE_MAX_WIDTH_PT + 1.0, "footnote width {fn_w} exceeded PROSE_MAX_WIDTH_PT (540 pt)");
    let se_w = max_footnote_galley_width(&shapes, "Asymptotic SEs omitted").expect("rendered SE footnote galley");
    assert!(se_w <= super::PROSE_MAX_WIDTH_PT + 1.0, "SE footnote width {se_w} exceeded PROSE_MAX_WIDTH_PT (540 pt)");
}

#[test]
fn wide_and_tall_results_table_caps_card_at_max_card_rect_with_8pt_margin() {
    let mut doc = ProjectDocument::default();
    let rs_id = SheetId::new("res-big");
    let spec = AnalysisSpec::new(
        rs_id.clone(),
        SheetId::new("ds-1"),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    let headers: Vec<String> = (0..12).map(|c| format!("Metric Column {c}")).collect();
    let row_labels: Vec<String> = (0..60).map(|r| format!("Parameter Row {r}")).collect();
    let rows: Vec<Vec<ResultCell>> =
        (0..60).map(|r| (0..12).map(|c| ResultCell::Number { value: (r + c) as f64 + 0.1234, prefix: None, units: None }).collect()).collect();
    rs.tabs.push(ResultTab {
        id: String::from("big"),
        title: String::from("Wide & Tall"),
        kind: ResultTabKind::MainSummary,
        column_headers: headers,
        row_labels,
        rows,
        footnotes: Vec::new(),
    });
    doc.result_sheets.push(rs);
    doc.active_sheet_id = Some(rs_id.clone());

    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut rv = ResultsViewEguiState::default();
    let mut report = ResultsViewFrameReport::default();
    for _ in 0..2 {
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 480.0))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                report = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
            });
        out.textures_delta.clear();
    }

    let body = report.body_rect_pt.expect("body rect");
    let card = report.card_rect_pt.expect("card rect");
    let expected_max = body.shrink(tokens.metrics.space_md);
    assert!((card.left() - expected_max.left()).abs() <= 1.0);
    assert!((card.top() - expected_max.top()).abs() <= 1.0);
    assert!((card.right() - expected_max.right()).abs() <= 1.0, "wide table should cap at max_card_rect right");
    assert!((card.bottom() - expected_max.bottom()).abs() <= 1.0, "tall table should cap at max_card_rect bottom");
}

#[test]
fn standalone_nl_and_imported_banners_wrap_stack_and_render_bordered_24pt_actions() {
    let (mut doc, rs_id) = make_compact_result_doc(Vec::new());
    doc.result_sheets[0].checklist.push(ChecklistItem {
        assumption: String::from("Parameter nonlinearity (Hougaard's skewness)"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(String::from("|g1| = 1.65")),
        explanation: String::from(
            "Hougaard's skewness |g1| > 1.0 on Top and HillSlope in 2 of 4 datasets; inspect profile-likelihood confidence intervals carefully.",
        ),
        remediation: None,
    });
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));

    for mode in UiThemeMode::ALL {
        let tokens = Tokens::for_mode(mode);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        tokens.apply_to_ctx(&ctx);

        let mut rv = ResultsViewEguiState::default();
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480.0, 480.0))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                let _ = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
            });
        out.textures_delta.clear();

        let banner = meta.find_by_widget_id("result.diagnostic_banner").expect("standalone NL banner");
        assert!(!banner.ellipsized, "mode={mode:?}: standalone NL banner must wrap instead of truncating");
        let wids = [
            "result.diagnostic_banner.constraints",
            "result.diagnostic_banner.compare_horizontal",
            "result.diagnostic_banner.why",
            "result.diagnostic_banner.dismiss",
        ];
        for wid in wids {
            let entry = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing {wid}"));
            assert!(entry.clipped_rect.height() >= 23.5, "mode={mode:?} {wid} height < 24 pt: {:?}", entry.clipped_rect);
            assert!(
                entry.clipped_rect.top() >= banner.clipped_rect.bottom() - 1.0,
                "mode={mode:?} narrow 480pt: {wid} must stack below wrapped prose"
            );
        }

        // Imported result banner also wraps and exposes a >= 24 pt bordered action button.
        let (mut imp_doc, imp_id) = make_compact_result_doc(Vec::new());
        imp_doc.result_sheets[0].provenance = ResultProvenance::Imported {
            source_format: String::from(".pzfx"),
            original_kind_label: String::from("Nonlinear regression (4PL)"),
            reason: String::new(),
        };
        imp_doc.result_sheets[0].status = ResultStatus::ImportedStale;
        let imp_app = UiApp::from_session(curvebook_engine::Session::from_document(imp_doc));
        let mut imp_meta = FrameInspectMeta::new();
        let mut imp_intents = PendingUiIntents::new();
        let mut imp_out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480.0, 480.0))), ..Default::default() }, |ui| {
                imp_meta.begin_pass(ui.ctx());
                let _ = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &imp_app, sheet_id: Some(&imp_id), tokens: &tokens, enabled: true },
                    &mut ResultsViewEguiState::default(),
                    &mut imp_meta,
                    &mut imp_intents,
                );
            });
        imp_out.textures_delta.clear();
        let imp_banner = imp_meta.find_by_widget_id("result.imported_banner").expect("imported banner");
        assert!(!imp_banner.ellipsized, "imported banner must wrap without truncating");
        let rerun = imp_meta.find_by_widget_id("result.imported.rerun_analysis").expect("rerun button");
        assert!(rerun.clipped_rect.height() >= 23.5, "imported rerun button height < 24 pt");
    }
}
