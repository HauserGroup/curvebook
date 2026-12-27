//! Headless `InlineTextSession` tests: click selection, keyboard navigation, formatting shortcuts,
//! and declarative `ToolCommandIntent` emission for graph titles, axis titles, and text boxes.

use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GraphAnnotation, GraphSheet, RectPt as DocRectPt, SheetId, TableArchetype};
use curvebook_text::{SpanScript, SpanSlope, SpanWeight, StyleToggle, parse_markup};
use curvebook_tools::{AxisKind, ImeEvent, InlineTextKey, InlineTextModifiers, InlineTextOutcome, InlineTextSession, InlineTextTarget};

fn sample_graph_sheet() -> Result<GraphSheet, Box<dyn std::error::Error>> {
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    let ds = DataSheet::new("d-1", "Assay", TableArchetype::Column(col))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds)?;
    gs.title = String::from("Graph 1");
    gs.spec.title = String::from("Dose Response");
    gs.spec.x_axis.title = String::from("Concentration (μM)");
    gs.spec.y_axis.title = String::from("Response (%)");
    gs.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(40.0, 40.0, 120.0, 36.0),
        markdown: String::from("<b>IC<sub>50</sub></b> = 12 nM"),
        bordered: false,
    });
    Ok(gs)
}

#[test]
fn click_double_click_and_triple_click_selection() {
    let target = InlineTextTarget::TextBoxAnnotation { sheet_id: SheetId::new("g-1"), annotation_index: 0 };
    let mut session = InlineTextSession::start(target, "First line\nSecond alpha_1 line");

    // Single click collapses caret
    session.click(2, 1, false);
    assert_eq!(session.selection(), (2, 2));
    assert!(!session.has_selection());

    // Shift+click extends selection
    session.click(5, 1, true);
    assert_eq!(session.selection(), (2, 5));

    // Double click selects word
    let plain = session.plain_text();
    let alpha_off = plain.find("alpha_1").map_or(0, |p| p + 2);
    assert!(alpha_off > 0);
    session.click(alpha_off, 2, false);
    let (a, b) = session.selection();
    assert_eq!(plain.get(a..b), Some("alpha_1"));

    // Triple click selects entire paragraph
    session.click(alpha_off, 3, false);
    let (pa, pb) = session.selection();
    assert_eq!(plain.get(pa..pb), Some("Second alpha_1 line"));
}

#[test]
fn keyboard_shortcuts_toggle_bold_italic_sup_sub_and_emit_intents() -> Result<(), Box<dyn std::error::Error>> {
    let gs = sample_graph_sheet()?;
    let target = InlineTextTarget::AxisTitle { sheet_id: gs.id.clone(), axis: AxisKind::X };
    let mut session = InlineTextSession::start(target, "Concentration (μM)");

    // Unmodified session emits no commit intent.
    assert!(!session.is_dirty());
    assert!(session.commit_intent(Some(&gs)).is_none());

    // Select "Concentration" via double-click, toggle Bold + Italic via Ctrl/Cmd+B, Ctrl/Cmd+I.
    session.click(3, 2, false);
    let cmd = InlineTextModifiers { command: true, ..Default::default() };
    assert_eq!(session.handle_key(InlineTextKey::Char('b'), cmd), InlineTextOutcome::Continue);
    assert!(session.has_style(StyleToggle::Bold));
    assert_eq!(session.handle_key(InlineTextKey::Char('i'), cmd), InlineTextOutcome::Continue);
    assert!(session.has_style(StyleToggle::Italic));

    // Collapse at end and type "2" with superscript toggled via Cmd+Shift+.
    assert_eq!(session.handle_key(InlineTextKey::End, InlineTextModifiers::default()), InlineTextOutcome::Continue);
    let cmd_shift = InlineTextModifiers { command: true, shift: true, alt: false };
    assert_eq!(session.handle_key(InlineTextKey::Char('.'), cmd_shift), InlineTextOutcome::Continue);
    assert!(session.has_style(StyleToggle::Superscript));
    assert_eq!(session.handle_key(InlineTextKey::Char('2'), InlineTextModifiers::default()), InlineTextOutcome::Continue);

    // Enter confirms
    assert_eq!(session.handle_key(InlineTextKey::Enter, InlineTextModifiers::default()), InlineTextOutcome::Commit);
    let intent = session.commit_intent(Some(&gs)).ok_or("missing commit intent")?;
    assert_eq!(intent.command_id, "graph.setAxes");
    assert_eq!(intent.params.get("sheet_id").and_then(|v| v.as_str()), Some("g-1"));
    assert_eq!(intent.params.get("axis").and_then(|v| v.as_str()), Some("x"));

    let committed_title = intent.params.get("title").and_then(|v| v.as_str()).ok_or("missing title")?;
    let reparsed = parse_markup(committed_title);
    assert_eq!(reparsed.plain_text(), "Concentration (μM)2");
    assert_eq!(reparsed.spans.first().map(|s| s.weight), Some(SpanWeight::Bold));
    assert_eq!(reparsed.spans.first().map(|s| s.slope), Some(SpanSlope::Italic));
    assert_eq!(reparsed.spans.last().map(|s| s.script), Some(SpanScript::Superscript));
    Ok(())
}

#[test]
fn escape_cancels_and_graph_title_and_textbox_emit_expected_intents() -> Result<(), Box<dyn std::error::Error>> {
    let gs = sample_graph_sheet()?;

    // GraphTitle intent
    let mut title_session = InlineTextSession::start(InlineTextTarget::GraphTitle { sheet_id: gs.id.clone() }, &gs.spec.title);
    assert_eq!(title_session.handle_key(InlineTextKey::Escape, InlineTextModifiers::default()), InlineTextOutcome::Cancel);
    title_session.insert_text("IC50 Curve");
    let title_intent = title_session.commit_intent(Some(&gs)).ok_or("missing title intent")?;
    assert_eq!(title_intent.command_id, "graph.setSpec");
    assert_eq!(title_intent.params.pointer("/spec/title").and_then(|v| v.as_str()), Some("IC50 Curve"));

    // TextBoxAnnotation multiline Shift+Enter + subscript shortcut + commit intent
    let mut tb_session = InlineTextSession::start_at_caret(
        InlineTextTarget::TextBoxAnnotation { sheet_id: gs.id.clone(), annotation_index: 0 },
        "<b>IC<sub>50</sub></b> = 12 nM",
        2,
    );
    assert!(tb_session.multiline);
    // Sync plain text edit in the middle preserves bold/subscript on untouched spans
    tb_session.sync_plain_text("IC50 = 15 nM");
    assert_eq!(tb_session.handle_key(InlineTextKey::End, InlineTextModifiers::default()), InlineTextOutcome::Continue);
    let shift = InlineTextModifiers { shift: true, ..Default::default() };
    assert_eq!(tb_session.handle_key(InlineTextKey::Enter, shift), InlineTextOutcome::Continue);
    tb_session.insert_text("p < 0.01");

    let tb_intent = tb_session.commit_intent(Some(&gs)).ok_or("missing textbox intent")?;
    assert_eq!(tb_intent.command_id, "graph.setSpec");
    let ann_val = tb_intent.params.pointer("/spec/annotations/0").ok_or("missing annotation 0")?.clone();
    let updated_ann: GraphAnnotation = serde_json::from_value(ann_val)?;
    let updated_md = match updated_ann {
        GraphAnnotation::TextBox { markdown, .. } => markdown,
        _ => return Err("expected TextBox annotation".into()),
    };
    let reparsed = parse_markup(&updated_md);
    assert_eq!(reparsed.plain_text(), "IC50 = 15 nM\np < 0.01");
    assert_eq!(reparsed.spans.first().map(|s| s.weight), Some(SpanWeight::Bold));
    assert_eq!(reparsed.spans.get(1).map(|s| s.script), Some(SpanScript::Subscript));
    Ok(())
}

#[test]
fn ime_preedit_commit_and_cancel_preserve_rich_span_offsets() {
    let target = InlineTextTarget::GraphTitle { sheet_id: SheetId::new("g-1") };
    let mut session = InlineTextSession::start_at_caret(target, "<b>IC<sub>50</sub></b> (nM)", 2);
    let spans_before = session.rich.spans.clone();

    // IME Enabled + Preedit does not mutate rich spans or corrupt byte offsets
    session.handle_ime(ImeEvent::Enabled);
    session.handle_ime(ImeEvent::Preedit(String::from("に")));
    assert_eq!(session.preedit_text.as_deref(), Some("に"));
    assert_eq!(session.rich.spans, spans_before);
    assert_eq!(session.display_plain_text(), "ICに50 (nM)");

    // Updating preedit replaces previous composition string cleanly
    session.handle_ime(ImeEvent::Preedit(String::from("日本")));
    assert_eq!(session.display_plain_text(), "IC日本50 (nM)");
    assert_eq!(session.rich.spans, spans_before);

    // Commit inserts composition at caret inheriting bold style and clears preedit
    session.handle_ime(ImeEvent::Commit(String::from("日本")));
    assert!(session.preedit_text.is_none());
    assert_eq!(session.plain_text(), "IC日本50 (nM)");
    assert_eq!(session.rich.spans.first().map(|s| s.weight), Some(SpanWeight::Bold));

    // Preedit followed by Disabled cancels without mutating text
    let text_before_cancel = session.plain_text();
    session.handle_ime(ImeEvent::Preedit(String::from("仮")));
    assert_eq!(session.preedit_text.as_deref(), Some("仮"));
    session.handle_ime(ImeEvent::Disabled);
    assert!(session.preedit_text.is_none());
    assert_eq!(session.plain_text(), text_before_cancel);
}

#[test]
fn copy_cut_paste_and_equals_script_shortcuts_work() {
    let target = InlineTextTarget::AxisTitle { sheet_id: SheetId::new("g-1"), axis: AxisKind::Y };
    let mut session = InlineTextSession::start(target, "Response (%)");

    // Copy selected word
    session.click(2, 2, false);
    assert_eq!(session.copy_selected_text().as_deref(), Some("Response"));

    // Cut selected word
    assert_eq!(session.cut_selected_text().as_deref(), Some("Response"));
    assert_eq!(session.plain_text(), " (%)");

    // Paste plain text with control characters stripped
    session.paste_plain_text("Signal\x07 Value");
    assert_eq!(session.plain_text(), "Signal Value (%)");

    // Cmd+Shift+= toggles superscript, Cmd+= toggles subscript
    session.click(1, 2, false);
    let cmd_shift = InlineTextModifiers { command: true, shift: true, alt: false };
    let cmd_only = InlineTextModifiers { command: true, shift: false, alt: false };
    assert_eq!(session.handle_key(InlineTextKey::Char('='), cmd_shift), InlineTextOutcome::Continue);
    assert!(session.has_style(StyleToggle::Superscript));
    assert_eq!(session.handle_key(InlineTextKey::Char('='), cmd_only), InlineTextOutcome::Continue);
    assert!(session.has_style(StyleToggle::Subscript));
}

#[test]
fn caret_at_a_style_boundary_reports_and_toggles_the_style_it_will_type() {
    let target = InlineTextTarget::GraphTitle { sheet_id: SheetId::new("g-1") };
    let mut session = InlineTextSession::start(target, "<b>Bold</b> plain");
    session.click(4, 1, false);

    // Typing at the boundary extends the bold run, so the button must read as on.
    assert!(session.has_style(StyleToggle::Bold));
    assert!(!session.toggle_style(StyleToggle::Bold), "pressing Bold must turn it off");
    session.paste_plain_text("X");
    assert_eq!(session.plain_text(), "BoldX plain");
    let spans = &session.rich.spans;
    assert_eq!(spans.iter().filter(|s| s.weight == SpanWeight::Bold).map(|s| s.text.as_str()).collect::<String>(), "Bold");
}

#[test]
fn apply_style_patch_handles_selection_collapsed_caret_and_title_alignment() {
    use curvebook_palette::Rgba8;
    use curvebook_text::{TextBoxAlign, TextBoxStylePatch};

    let target = InlineTextTarget::GraphTitle { sheet_id: SheetId::new("g-1") };
    let mut session = InlineTextSession::start(target, "Dose-Response 4PL");

    // Partial selection: highlight "4PL" (chars 14..17) and apply bold + blue color.
    session.set_selection_chars(14, 17);
    assert_eq!(session.selection_chars(), (14, 17));
    session.apply_style_patch(12.0, &TextBoxStylePatch { toggle_bold: true, color: Some(Rgba8::rgb(0x00, 0x72, 0xB2)), ..Default::default() });
    let partial_md = session.serialized_markup();
    assert!(partial_md.contains("<color=\"#0072B2\"><b>4PL</b></color>"), "unexpected markup: {partial_md}");
    assert!(partial_md.starts_with("Dose-Response "));

    // Collapsed caret at end of non-empty title applies font/size/alignment across the whole title.
    session.set_selection_chars(17, 17);
    session.apply_style_patch(
        12.0,
        &TextBoxStylePatch {
            font_family: Some(String::from("ChartSerif")),
            font_size_pt: Some(15.0),
            align: Some(TextBoxAlign::Left),
            ..Default::default()
        },
    );
    let styled_md = session.serialized_markup();
    assert!(styled_md.starts_with("<align=\"left\">") && styled_md.ends_with("</align>"), "expected explicit left align: {styled_md}");
    assert!(styled_md.contains("<font=\"ChartSerif\">"), "expected font tag: {styled_md}");
    assert!(styled_md.contains("<scale=\"1.2500\">"), "expected 15/12 = 1.25 scale tag: {styled_md}");
    assert!(session.is_dirty());

    // Axis title rejects alignment patches and preserves UTF-8 char index round-trip.
    let mut axis_session = InlineTextSession::start(InlineTextTarget::AxisTitle { sheet_id: SheetId::new("g-1"), axis: AxisKind::X }, "Dose (μM)");
    assert!(!axis_session.supports_align());
    axis_session.set_selection_chars(6, 8);
    assert_eq!(axis_session.selection_chars(), (6, 8));
    axis_session.apply_style_patch(10.0, &TextBoxStylePatch { align: Some(TextBoxAlign::Right), ..Default::default() });
    assert_eq!(axis_session.align, None);
    assert!(!axis_session.is_dirty());
}

#[test]
fn inline_text_target_allows_multiline_only_for_text_box_annotations() {
    let sheet_id = SheetId::new("g-1");
    assert!(!InlineTextTarget::GraphTitle { sheet_id: sheet_id.clone() }.allows_multiline());
    assert!(!InlineTextTarget::AxisTitle { sheet_id: sheet_id.clone(), axis: AxisKind::X }.allows_multiline());
    assert!(!InlineTextTarget::AxisTitle { sheet_id: sheet_id.clone(), axis: AxisKind::Y }.allows_multiline());
    assert!(!InlineTextTarget::AxisTitle { sheet_id: sheet_id.clone(), axis: AxisKind::Y2 }.allows_multiline());
    assert!(InlineTextTarget::TextBoxAnnotation { sheet_id, annotation_index: 0 }.allows_multiline());
}

#[test]
fn inline_text_session_cluster_cursor_moves_and_deletes_combining_marks_atomically() {
    let target = InlineTextTarget::GraphTitle { sheet_id: SheetId::new("g-cluster") };
    let mut session = InlineTextSession::start_at_caret(target, "x\u{0304} + y\u{0302}", 0);
    let mods = InlineTextModifiers::default();

    // Right moves across the entire `x̄` cluster (3 UTF-8 bytes) in one key press.
    assert_eq!(session.handle_key(InlineTextKey::Right, mods), InlineTextOutcome::Continue);
    assert_eq!(session.caret, "x\u{0304}".len());
    assert_eq!(session.cursor.byte_offset, session.caret);

    // Backspace deletes the entire `x̄` cluster cleanly without leaving an orphan combining mark.
    assert_eq!(session.handle_key(InlineTextKey::Backspace, mods), InlineTextOutcome::Continue);
    assert_eq!(session.plain_text(), " + y\u{0302}");
    assert_eq!(session.buffer.text(), " + y\u{0302}");
    assert_eq!(session.caret, 0);
}

#[test]
fn inline_text_insert_collapses_crlf_without_doubling_newlines() {
    let box_target = InlineTextTarget::TextBoxAnnotation { sheet_id: SheetId::new("g-crlf"), annotation_index: 0 };
    let mut multi = InlineTextSession::start_at_caret(box_target, "", 0);
    multi.insert_text("Line 1\r\nLine 2\r\n\r\nLine 3\rLine 4\nLine 5");
    assert_eq!(multi.plain_text(), "Line 1\nLine 2\n\nLine 3\nLine 4\nLine 5");

    let title_target = InlineTextTarget::GraphTitle { sheet_id: SheetId::new("g-crlf") };
    let mut single = InlineTextSession::start_at_caret(title_target, "", 0);
    single.insert_text("Part A\r\nPart B\rPart C\nPart D");
    assert_eq!(single.plain_text(), "Part APart BPart CPart D");
}
