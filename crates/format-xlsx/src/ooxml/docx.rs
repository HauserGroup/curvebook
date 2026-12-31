//! Clean-room ECMA-376 WordprocessingML (`.docx`) package writer.

use curvebook_format_core::error::FormatError;

use super::opc::{MAX_OOXML_OUTPUT_BYTES, MAX_OOXML_PARTS, OoxmlXmlWriter, OpcPackage, OpcRelationship, REL_OFFICE_DOC, build_rels_xml};
use super::{NS_A, NS_R, OoxmlFigure, OoxmlFigureImage, fit_clamp_emu, write_blip_element};

const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const NS_WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const NS_PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

const CT_DOCUMENT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const CT_STYLES: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
const REL_STYLES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";

/// Printable width inside US Letter (8.5 in) with 1 in left/right margins (`6.5 in = 9,360 dxa`).
const CONTENT_WIDTH_TWIPS: u32 = 9_360;
/// Maximum number of columns Microsoft Word allows inside a single `<w:tbl>` (`CB-1778`).
const MAX_WORD_TABLE_COLS: usize = 63;
/// Preferred minimum column width in twips (`0.5 in = 720 dxa`) when column count permits.
const MIN_TABLE_COL_TWIPS: u32 = 720;
/// Maximum figure width inside US Letter (8.5 in) with 1 in left/right margins (`6.5 in`).
const MAX_DOC_FIGURE_WIDTH_EMU: i64 = 5_943_600;
/// Maximum figure height inside US Letter (11 in) with 1 in margins plus caption room (`8.5 in`).
const MAX_DOC_FIGURE_HEIGHT_EMU: i64 = 7_772_400;

/// Styled inline text run for Word paragraphs and bullet lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocxTextRun {
    Plain(String),
    Bold(String),
    Italic(String),
    Code(String),
}

/// A single native Word table (e.g. one tab of a `ResultSheet`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocxTable {
    /// Optional sub-heading printed above the table (e.g. tab title).
    pub subtitle: Option<String>,
    /// Column header labels (emitted in a repeating `<w:tblHeader/>` row when non-empty).
    pub headers: Vec<String>,
    /// Table data rows (each row is a sequence of formatted cell strings).
    pub rows: Vec<Vec<String>>,
}

/// Ordered content block inside a generated `.docx` document.
#[derive(Debug, Clone, PartialEq)]
pub enum DocxItem {
    /// Pre-rendered figure scaled to page width with a sequential `Figure N.` caption below.
    Figure { caption: Option<String>, figure: OoxmlFigure },
    /// Result sheet exported as one or more native Word tables.
    ResultTable { title: String, tabs: Vec<DocxTable> },
    /// Plain heading (`level` clamped to `1..=3`).
    Heading { level: u8, text: String },
    /// Ordinary body paragraph composed of styled inline runs.
    Paragraph { runs: Vec<DocxTextRun> },
    /// Bulleted list where each item is a sequence of styled inline runs.
    BulletList { items: Vec<Vec<DocxTextRun>> },
}

/// Structured input for `.docx` export.
#[derive(Debug, Clone, PartialEq)]
pub struct DocxDocumentInput {
    /// Optional top-level document title (also written to `docProps/core.xml`).
    pub title: Option<String>,
    /// Non-empty ordered list of figures, tables, headings, paragraphs, and lists.
    pub items: Vec<DocxItem>,
}

/// Options governing `.docx` package generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocxExportOptions {
    /// Creator metadata written to `docProps/core.xml`.
    pub creator: String,
    /// Maximum cumulative uncompressed bytes permitted in the generated package.
    pub max_output_bytes: usize,
}

impl Default for DocxExportOptions {
    fn default() -> Self {
        Self { creator: String::from("CurveBook"), max_output_bytes: MAX_OOXML_OUTPUT_BYTES }
    }
}

struct DocxBuildState<'a> {
    pkg: &'a mut OpcPackage,
    doc_rels: Vec<OpcRelationship>,
    next_rel_num: usize,
    media_counter: usize,
    doc_pr_id: u32,
    figure_num: usize,
}

impl<'a> DocxBuildState<'a> {
    fn new(pkg: &'a mut OpcPackage) -> Self {
        Self {
            pkg,
            doc_rels: vec![OpcRelationship::new("rId1", REL_STYLES, "styles.xml")],
            next_rel_num: 2,
            media_counter: 0,
            doc_pr_id: 0,
            figure_num: 0,
        }
    }

    fn alloc_doc_pr_id(&mut self) -> Result<u32, FormatError> {
        self.doc_pr_id =
            self.doc_pr_id.checked_add(1).ok_or_else(|| FormatError::ExportRefused { reason: String::from("Word drawing ID overflow") })?;
        Ok(self.doc_pr_id)
    }

    fn register_media(&mut self, image: &OoxmlFigureImage) -> Result<(String, Option<String>), FormatError> {
        self.pkg.register_figure_media(image, "word/media", "media", &mut self.media_counter, &mut self.next_rel_num, &mut self.doc_rels)
    }
}

/// Build a deterministic, ECMA-376-compliant `.docx` byte buffer from structured document items.
pub fn export_docx_bytes(input: &DocxDocumentInput, opts: &DocxExportOptions) -> Result<Vec<u8>, FormatError> {
    if input.items.is_empty() {
        return Err(FormatError::ExportRefused { reason: String::from("cannot export Word document with zero items") });
    }

    let mut pkg = OpcPackage::new(MAX_OOXML_PARTS, opts.max_output_bytes)?;
    pkg.add_root_rel(OpcRelationship::new("rId1", REL_OFFICE_DOC, "word/document.xml"));
    let core_title = input.title.as_deref().unwrap_or("CurveBook Document");
    pkg.add_doc_props(core_title, &opts.creator, "CurveBook")?;
    pkg.add_part("word/styles.xml", Some(CT_STYLES), build_styles_xml()?)?;

    let (doc_xml, doc_rels) = {
        let mut state = DocxBuildState::new(&mut pkg);
        let xml = build_document_xml(input, &mut state)?;
        (xml, state.doc_rels)
    };

    pkg.add_part("word/document.xml", Some(CT_DOCUMENT), doc_xml)?;
    pkg.add_part("word/_rels/document.xml.rels", None, build_rels_xml(&doc_rels)?)?;

    pkg.finish()
}

fn build_document_xml(input: &DocxDocumentInput, state: &mut DocxBuildState<'_>) -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("w:document", &[("xmlns:w", NS_W), ("xmlns:r", NS_R), ("xmlns:wp", NS_WP), ("xmlns:a", NS_A), ("xmlns:pic", NS_PIC)])?;
    w.start("w:body", &[])?;

    if let Some(title) = input.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        write_heading_paragraph(&mut w, 1, title)?;
    }

    for item in &input.items {
        write_docx_item(&mut w, item, state)?;
    }

    write_section_properties(&mut w)?;
    w.end("w:body")?;
    w.end("w:document")?;
    w.into_bytes()
}

fn write_docx_item(w: &mut OoxmlXmlWriter, item: &DocxItem, state: &mut DocxBuildState<'_>) -> Result<(), FormatError> {
    match item {
        DocxItem::Figure { caption, figure } => write_figure_item(w, caption.as_deref(), figure, state),
        DocxItem::ResultTable { title, tabs } => write_result_table_item(w, title, tabs),
        DocxItem::Heading { level, text } => write_heading_paragraph(w, *level, text),
        DocxItem::Paragraph { runs } => write_paragraph_runs(w, None, runs),
        DocxItem::BulletList { items } => write_bullet_list(w, items),
    }
}

fn write_figure_item(w: &mut OoxmlXmlWriter, caption: Option<&str>, figure: &OoxmlFigure, state: &mut DocxBuildState<'_>) -> Result<(), FormatError> {
    let (native_w, native_h) = figure.validate_and_emu()?;
    let (cx, cy) = fit_clamp_emu(native_w, native_h, MAX_DOC_FIGURE_WIDTH_EMU, MAX_DOC_FIGURE_HEIGHT_EMU);
    let (primary_rid, svg_rid) = state.register_media(&figure.image)?;
    let doc_pr_id = state.alloc_doc_pr_id()?;
    state.figure_num = state.figure_num.saturating_add(1);
    let fig_num = state.figure_num;

    let display_name = if figure.name.trim().is_empty() { "Figure" } else { figure.name.as_str() };
    let descr_text = figure.description.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(display_name);
    let cx_s = cx.to_string();
    let cy_s = cy.to_string();
    let id_s = doc_pr_id.to_string();

    w.start("w:p", &[])?;
    w.start("w:pPr", &[])?;
    w.empty("w:keepNext", &[])?;
    w.end("w:pPr")?;
    w.start("w:r", &[])?;
    w.start("w:drawing", &[])?;
    w.start("wp:inline", &[("distT", "0"), ("distB", "0"), ("distL", "0"), ("distR", "0")])?;
    w.empty("wp:extent", &[("cx", &cx_s), ("cy", &cy_s)])?;
    w.empty("wp:effectExtent", &[("l", "0"), ("t", "0"), ("r", "0"), ("b", "0")])?;
    w.empty("wp:docPr", &[("id", &id_s), ("name", display_name), ("descr", descr_text)])?;
    w.start("wp:cNvGraphicFramePr", &[])?;
    w.empty("a:graphicFrameLocks", &[("noChangeAspect", "1")])?;
    w.end("wp:cNvGraphicFramePr")?;

    w.start("a:graphic", &[])?;
    w.start("a:graphicData", &[("uri", NS_PIC)])?;
    w.start("pic:pic", &[])?;
    w.start("pic:nvPicPr", &[])?;
    w.empty("pic:cNvPr", &[("id", &id_s), ("name", display_name), ("descr", descr_text)])?;
    w.start("pic:cNvPicPr", &[])?;
    w.empty("a:picLocks", &[("noChangeAspect", "1")])?;
    w.end("pic:cNvPicPr")?;
    w.end("pic:nvPicPr")?;

    w.start("pic:blipFill", &[])?;
    write_blip_element(w, &primary_rid, svg_rid.as_deref())?;
    w.start("a:stretch", &[])?;
    w.empty("a:fillRect", &[])?;
    w.end("a:stretch")?;
    w.end("pic:blipFill")?;

    w.start("pic:spPr", &[])?;
    w.start("a:xfrm", &[])?;
    w.empty("a:off", &[("x", "0"), ("y", "0")])?;
    w.empty("a:ext", &[("cx", &cx_s), ("cy", &cy_s)])?;
    w.end("a:xfrm")?;
    w.start("a:prstGeom", &[("prst", "rect")])?;
    w.empty("a:avLst", &[])?;
    w.end("a:prstGeom")?;
    w.end("pic:spPr")?;

    w.end("pic:pic")?;
    w.end("a:graphicData")?;
    w.end("a:graphic")?;
    w.end("wp:inline")?;
    w.end("w:drawing")?;
    w.end("w:r")?;
    w.end("w:p")?;

    // Sequential numbered caption below figure.
    let caption_body = caption.map(str::trim).filter(|s| !s.is_empty()).or_else(|| {
        let trimmed = figure.name.trim();
        if trimmed.is_empty() { None } else { Some(trimmed) }
    });
    let mut caption_runs = vec![DocxTextRun::Bold(format!("Figure {fig_num}."))];
    if let Some(text) = caption_body {
        caption_runs.push(DocxTextRun::Plain(format!(" {text}")));
    }
    write_paragraph_runs(w, Some("Caption"), &caption_runs)
}

fn write_result_table_item(w: &mut OoxmlXmlWriter, title: &str, tabs: &[DocxTable]) -> Result<(), FormatError> {
    if !title.trim().is_empty() {
        write_heading_paragraph(w, 2, title)?;
    }
    for tab in tabs {
        if let Some(sub) = tab.subtitle.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            write_heading_paragraph(w, 3, sub)?;
        }
        write_native_table(w, tab)?;
    }
    Ok(())
}

fn write_native_table(w: &mut OoxmlXmlWriter, table: &DocxTable) -> Result<(), FormatError> {
    let col_count = table.headers.len().max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return Ok(());
    }
    if col_count > CONTENT_WIDTH_TWIPS as usize {
        return Err(FormatError::ExportRefused {
            reason: format!("DOCX table column count {col_count} exceeds maximum printable width {CONTENT_WIDTH_TWIPS} twips"),
        });
    }
    if col_count <= MAX_WORD_TABLE_COLS {
        return write_single_native_table(w, table, col_count);
    }

    // Split wide tables into <= 63-column chunks so Microsoft Word can open them without repair (`CB-1778`),
    // repeating column 0 on continuation chunks to preserve row labels.
    let mut start_col = 0_usize;
    while start_col < col_count {
        let repeat_col0 = start_col > 0;
        let max_slice = if repeat_col0 { MAX_WORD_TABLE_COLS - 1 } else { MAX_WORD_TABLE_COLS };
        let end_col = start_col.saturating_add(max_slice).min(col_count);
        let col_indices: Vec<usize> =
            if repeat_col0 { std::iter::once(0).chain(start_col..end_col).collect() } else { (start_col..end_col).collect() };
        let label = format!("Columns {}–{} of {col_count}", start_col + 1, end_col);
        write_paragraph_runs(w, Some("Caption"), &[DocxTextRun::Italic(label)])?;
        let chunk_headers = if table.headers.is_empty() {
            Vec::new()
        } else {
            col_indices.iter().map(|&idx| table.headers.get(idx).cloned().unwrap_or_default()).collect()
        };
        let chunk_rows: Vec<Vec<String>> =
            table.rows.iter().map(|row| col_indices.iter().map(|&idx| row.get(idx).cloned().unwrap_or_default()).collect()).collect();
        let chunk_table = DocxTable { subtitle: None, headers: chunk_headers, rows: chunk_rows };
        write_single_native_table(w, &chunk_table, col_indices.len())?;
        start_col = end_col;
    }
    Ok(())
}

fn write_single_native_table(w: &mut OoxmlXmlWriter, table: &DocxTable, col_count: usize) -> Result<(), FormatError> {
    let col_widths = compute_column_widths(table, col_count);
    let col_right_align = detect_numeric_columns(table, col_count);
    let compact = col_count >= 6;
    let cell_font_half_pt = if compact { "16" } else { "18" };

    w.start("w:tbl", &[])?;
    write_table_properties(w, compact)?;
    write_table_grid(w, &col_widths)?;

    if !table.headers.is_empty() {
        w.start("w:tr", &[])?;
        w.start("w:trPr", &[])?;
        w.empty("w:tblHeader", &[])?;
        w.empty("w:cantSplit", &[])?;
        w.end("w:trPr")?;
        for col_idx in 0..col_count {
            let text = table.headers.get(col_idx).map_or("", String::as_str);
            let width = col_widths.get(col_idx).copied().unwrap_or(MIN_TABLE_COL_TWIPS);
            let right_align = col_right_align.get(col_idx).copied().unwrap_or(false);
            write_table_cell(w, text, width, true, right_align, cell_font_half_pt)?;
        }
        w.end("w:tr")?;
    }

    for row in &table.rows {
        w.start("w:tr", &[])?;
        w.start("w:trPr", &[])?;
        w.empty("w:cantSplit", &[])?;
        w.end("w:trPr")?;
        for col_idx in 0..col_count {
            let text = row.get(col_idx).map_or("", String::as_str);
            let width = col_widths.get(col_idx).copied().unwrap_or(MIN_TABLE_COL_TWIPS);
            let right_align = col_right_align.get(col_idx).copied().unwrap_or(false);
            write_table_cell(w, text, width, false, right_align, cell_font_half_pt)?;
        }
        w.end("w:tr")?;
    }

    w.end("w:tbl")?;
    // Trailing empty spacing paragraph so consecutive tables do not merge in Word.
    w.empty("w:p", &[])
}

/// Compute content-proportional column widths in twips (`dxa`) summing to exactly [`CONTENT_WIDTH_TWIPS`].
fn compute_column_widths(table: &DocxTable, col_count: usize) -> Vec<u32> {
    if col_count == 0 {
        return Vec::new();
    }
    let col_count_u32 = u32::try_from(col_count).unwrap_or(u32::MAX);
    let min_w = MIN_TABLE_COL_TWIPS.min((CONTENT_WIDTH_TWIPS / col_count_u32.max(1)).max(1));

    // Estimate each column's effective character width using header length and 90th-percentile cell length,
    // capped so a single outlier cell cannot starve neighboring columns.
    let mut weights: Vec<u64> = Vec::with_capacity(col_count);
    for col_idx in 0..col_count {
        let hdr_len = table.headers.get(col_idx).map_or(0, |s| s.chars().count()).min(28);
        let mut cell_lens: Vec<usize> = table.rows.iter().filter_map(|r| r.get(col_idx)).map(|s| s.chars().count()).filter(|&n| n > 0).collect();
        let p90_cell = if cell_lens.is_empty() {
            0
        } else {
            cell_lens.sort_unstable();
            let p90_idx = (cell_lens.len().saturating_mul(9) / 10).min(cell_lens.len() - 1);
            cell_lens.get(p90_idx).copied().unwrap_or(0).min(36)
        };
        let eff = hdr_len.max(p90_cell).max(4);
        weights.push(eff as u64);
    }

    // Water-filling: pin any column whose proportional share falls below `min_w`, then re-normalize remaining columns.
    let mut widths = vec![0u32; col_count];
    let mut pinned = vec![false; col_count];
    let mut remaining_budget = CONTENT_WIDTH_TWIPS;

    for _ in 0..col_count {
        let unpinned_weight: u64 =
            weights.iter().enumerate().filter_map(|(i, &wt)| if pinned.get(i).copied().unwrap_or(true) { None } else { Some(wt) }).sum();
        if unpinned_weight == 0 {
            break;
        }
        let mut newly_pinned = false;
        for i in 0..col_count {
            if pinned.get(i).copied().unwrap_or(true) {
                continue;
            }
            let wt = weights.get(i).copied().unwrap_or(4);
            let share = (u64::from(remaining_budget).saturating_mul(wt) / unpinned_weight) as u32;
            if share < min_w {
                if let Some(slot) = widths.get_mut(i) {
                    *slot = min_w;
                }
                if let Some(flag) = pinned.get_mut(i) {
                    *flag = true;
                }
                remaining_budget = remaining_budget.saturating_sub(min_w);
                newly_pinned = true;
            }
        }
        if !newly_pinned {
            for i in 0..col_count {
                if pinned.get(i).copied().unwrap_or(true) {
                    continue;
                }
                let wt = weights.get(i).copied().unwrap_or(4);
                let share = (u64::from(remaining_budget).saturating_mul(wt) / unpinned_weight) as u32;
                if let Some(slot) = widths.get_mut(i) {
                    *slot = share.max(min_w);
                }
            }
            break;
        }
    }

    // Reconcile any integer-division rounding difference so the sum equals CONTENT_WIDTH_TWIPS exactly.
    let total: u32 = widths.iter().copied().fold(0_u32, u32::saturating_add);
    if total < CONTENT_WIDTH_TWIPS {
        let mut diff = CONTENT_WIDTH_TWIPS - total;
        let mut order: Vec<usize> = (0..col_count).collect();
        order.sort_by(|&a, &b| weights.get(b).cmp(&weights.get(a)).then_with(|| a.cmp(&b)));
        for &idx in order.iter().cycle() {
            if diff == 0 {
                break;
            }
            if let Some(slot) = widths.get_mut(idx) {
                *slot = slot.saturating_add(1);
                diff -= 1;
            }
        }
    } else if total > CONTENT_WIDTH_TWIPS {
        let mut excess = total - CONTENT_WIDTH_TWIPS;
        let mut order: Vec<usize> = (0..col_count).collect();
        order.sort_by(|&a, &b| widths.get(b).cmp(&widths.get(a)).then_with(|| a.cmp(&b)));
        while excess > 0 {
            let mut made_progress = false;
            for &idx in &order {
                if excess == 0 {
                    break;
                }
                if let Some(slot) = widths.get_mut(idx)
                    && *slot > 1
                {
                    *slot -= 1;
                    excess -= 1;
                    made_progress = true;
                }
            }
            if !made_progress {
                break;
            }
        }
    }

    widths
}

/// Detect which columns (`col_idx >= 1`) contain numeric, p-value, confidence-interval, or significance-star data.
fn detect_numeric_columns(table: &DocxTable, col_count: usize) -> Vec<bool> {
    let mut flags = vec![false; col_count];
    for (col_idx, flag) in flags.iter_mut().enumerate().skip(1) {
        let mut non_empty_count: usize = 0;
        let mut all_numeric = true;
        for row in &table.rows {
            let Some(cell) = row.get(col_idx) else {
                continue;
            };
            let trimmed = cell.trim();
            if trimmed.is_empty() {
                continue;
            }
            non_empty_count = non_empty_count.saturating_add(1);
            if !is_numeric_like_cell(trimmed) {
                all_numeric = false;
                break;
            }
        }
        *flag = non_empty_count > 0 && all_numeric;
    }
    flags
}

fn is_numeric_like_cell(s: &str) -> bool {
    if matches!(s, "-" | "\u{2014}" | "N/A" | "Unavailable" | "ns" | "*" | "**" | "***" | "****") {
        return true;
    }
    if s.starts_with('[') && s.ends_with(']') {
        return true;
    }
    let stripped = s.trim_start_matches(['<', '>', '~', '+', '-', '\u{2212}', '\u{00b1}', ' ']);
    stripped.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.')
}

fn write_table_properties(w: &mut OoxmlXmlWriter, compact: bool) -> Result<(), FormatError> {
    let total_w = CONTENT_WIDTH_TWIPS.to_string();
    let lr_mar = if compact { "50" } else { "72" };

    // CT_TblPrBase order: w:tblW -> w:tblBorders -> w:tblLayout -> w:tblCellMar.
    w.start("w:tblPr", &[])?;
    w.empty("w:tblW", &[("w:w", &total_w), ("w:type", "dxa")])?;
    w.start("w:tblBorders", &[])?;
    w.empty("w:top", &[("w:val", "single"), ("w:sz", "8"), ("w:space", "0"), ("w:color", "666666")])?;
    w.empty("w:left", &[("w:val", "none")])?;
    w.empty("w:bottom", &[("w:val", "single"), ("w:sz", "8"), ("w:space", "0"), ("w:color", "666666")])?;
    w.empty("w:right", &[("w:val", "none")])?;
    w.empty("w:insideH", &[("w:val", "single"), ("w:sz", "4"), ("w:space", "0"), ("w:color", "DDDDDD")])?;
    w.empty("w:insideV", &[("w:val", "none")])?;
    w.end("w:tblBorders")?;
    w.empty("w:tblLayout", &[("w:type", "fixed")])?;
    w.start("w:tblCellMar", &[])?;
    w.empty("w:top", &[("w:w", "40"), ("w:type", "dxa")])?;
    w.empty("w:left", &[("w:w", lr_mar), ("w:type", "dxa")])?;
    w.empty("w:bottom", &[("w:w", "40"), ("w:type", "dxa")])?;
    w.empty("w:right", &[("w:w", lr_mar), ("w:type", "dxa")])?;
    w.end("w:tblCellMar")?;
    w.end("w:tblPr")
}

fn write_table_grid(w: &mut OoxmlXmlWriter, col_widths: &[u32]) -> Result<(), FormatError> {
    w.start("w:tblGrid", &[])?;
    for &width in col_widths {
        let col_w = width.to_string();
        w.empty("w:gridCol", &[("w:w", &col_w)])?;
    }
    w.end("w:tblGrid")
}

fn write_table_cell(
    w: &mut OoxmlXmlWriter,
    text: &str,
    col_width_dxa: u32,
    is_header: bool,
    right_align: bool,
    font_half_pt: &str,
) -> Result<(), FormatError> {
    let col_w = col_width_dxa.to_string();
    w.start("w:tc", &[])?;

    // CT_TcPrInner order: w:tcW -> w:tcBorders -> w:shd -> w:vAlign.
    w.start("w:tcPr", &[])?;
    w.empty("w:tcW", &[("w:w", &col_w), ("w:type", "dxa")])?;
    if is_header {
        w.start("w:tcBorders", &[])?;
        w.empty("w:bottom", &[("w:val", "single"), ("w:sz", "6"), ("w:space", "0"), ("w:color", "666666")])?;
        w.end("w:tcBorders")?;
        w.empty("w:shd", &[("w:val", "clear"), ("w:color", "auto"), ("w:fill", "F2F2F2")])?;
    }
    w.empty("w:vAlign", &[("w:val", "center")])?;
    w.end("w:tcPr")?;

    w.start("w:p", &[])?;
    // CT_PPrBase order: w:spacing -> w:jc.
    w.start("w:pPr", &[])?;
    w.empty("w:spacing", &[("w:before", "20"), ("w:after", "20"), ("w:line", "240"), ("w:lineRule", "auto")])?;
    w.empty("w:jc", &[("w:val", if right_align { "right" } else { "left" })])?;
    w.end("w:pPr")?;

    if !text.is_empty() {
        w.start("w:r", &[])?;
        // CT_RPr order: w:b -> w:sz -> w:szCs.
        w.start("w:rPr", &[])?;
        if is_header {
            w.empty("w:b", &[])?;
        }
        w.empty("w:sz", &[("w:val", font_half_pt)])?;
        w.empty("w:szCs", &[("w:val", font_half_pt)])?;
        w.end("w:rPr")?;
        write_run_text_content(w, text)?;
        w.end("w:r")?;
    }

    w.end("w:p")?;
    w.end("w:tc")
}

fn write_heading_paragraph(w: &mut OoxmlXmlWriter, level: u8, text: &str) -> Result<(), FormatError> {
    let style = match level {
        0 | 1 => "Heading1",
        2 => "Heading2",
        _ => "Heading3",
    };
    let runs = [DocxTextRun::Plain(text.to_owned())];
    write_paragraph_runs(w, Some(style), &runs)
}

fn write_paragraph_runs(w: &mut OoxmlXmlWriter, style: Option<&str>, runs: &[DocxTextRun]) -> Result<(), FormatError> {
    w.start("w:p", &[])?;
    if let Some(style_id) = style {
        w.start("w:pPr", &[])?;
        w.empty("w:pStyle", &[("w:val", style_id)])?;
        w.end("w:pPr")?;
    }
    for run in runs {
        write_text_run(w, run)?;
    }
    w.end("w:p")
}

fn write_bullet_list(w: &mut OoxmlXmlWriter, items: &[Vec<DocxTextRun>]) -> Result<(), FormatError> {
    for runs in items {
        w.start("w:p", &[])?;
        w.start("w:pPr", &[])?;
        w.empty("w:pStyle", &[("w:val", "ListParagraph")])?;
        w.empty("w:ind", &[("w:left", "360"), ("w:hanging", "180")])?;
        w.end("w:pPr")?;
        write_text_run(w, &DocxTextRun::Plain(String::from("\u{2022} ")))?;
        for run in runs {
            write_text_run(w, run)?;
        }
        w.end("w:p")?;
    }
    Ok(())
}

fn write_text_run(w: &mut OoxmlXmlWriter, run: &DocxTextRun) -> Result<(), FormatError> {
    let text = match run {
        DocxTextRun::Plain(s) | DocxTextRun::Bold(s) | DocxTextRun::Italic(s) | DocxTextRun::Code(s) => s.as_str(),
    };
    w.start("w:r", &[])?;
    match run {
        DocxTextRun::Plain(_) => {}
        DocxTextRun::Bold(_) => {
            w.start("w:rPr", &[])?;
            w.empty("w:b", &[])?;
            w.end("w:rPr")?;
        }
        DocxTextRun::Italic(_) => {
            w.start("w:rPr", &[])?;
            w.empty("w:i", &[])?;
            w.end("w:rPr")?;
        }
        DocxTextRun::Code(_) => {
            w.start("w:rPr", &[])?;
            w.empty("w:rFonts", &[("w:ascii", "Courier New"), ("w:hAnsi", "Courier New")])?;
            w.end("w:rPr")?;
        }
    }
    write_run_text_content(w, text)?;
    w.end("w:r")
}

fn write_run_text_content(w: &mut OoxmlXmlWriter, text: &str) -> Result<(), FormatError> {
    if text.is_empty() {
        return w.text_elem("w:t", &[("xml:space", "preserve")], "");
    }
    let bytes = text.as_bytes();
    let mut seg_start = 0_usize;
    let mut i = 0_usize;
    while i < bytes.len() {
        match bytes.get(i).copied() {
            Some(b'\r') => {
                if seg_start < i
                    && let Some(seg) = text.get(seg_start..i)
                {
                    w.text_elem("w:t", &[("xml:space", "preserve")], seg)?;
                }
                w.empty("w:br", &[])?;
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 2;
                } else {
                    i += 1;
                }
                seg_start = i;
            }
            Some(b'\n') => {
                if seg_start < i
                    && let Some(seg) = text.get(seg_start..i)
                {
                    w.text_elem("w:t", &[("xml:space", "preserve")], seg)?;
                }
                w.empty("w:br", &[])?;
                i += 1;
                seg_start = i;
            }
            Some(b'\t') => {
                if seg_start < i
                    && let Some(seg) = text.get(seg_start..i)
                {
                    w.text_elem("w:t", &[("xml:space", "preserve")], seg)?;
                }
                w.empty("w:tab", &[])?;
                i += 1;
                seg_start = i;
            }
            _ => {
                i += 1;
            }
        }
    }
    if seg_start < bytes.len()
        && let Some(seg) = text.get(seg_start..)
    {
        w.text_elem("w:t", &[("xml:space", "preserve")], seg)?;
    }
    Ok(())
}

fn write_section_properties(w: &mut OoxmlXmlWriter) -> Result<(), FormatError> {
    w.start("w:sectPr", &[])?;
    w.empty("w:pgSz", &[("w:w", "12240"), ("w:h", "15840")])?;
    w.empty(
        "w:pgMar",
        &[
            ("w:top", "1440"),
            ("w:right", "1440"),
            ("w:bottom", "1440"),
            ("w:left", "1440"),
            ("w:header", "720"),
            ("w:footer", "720"),
            ("w:gutter", "0"),
        ],
    )?;
    w.end("w:sectPr")
}

fn build_styles_xml() -> Result<Vec<u8>, FormatError> {
    let mut w = OoxmlXmlWriter::new()?;
    w.start("w:styles", &[("xmlns:w", NS_W)])?;

    w.start("w:docDefaults", &[])?;
    w.start("w:rPrDefault", &[])?;
    w.start("w:rPr", &[])?;
    w.empty("w:sz", &[("w:val", "22")])?;
    w.empty("w:szCs", &[("w:val", "22")])?;
    w.end("w:rPr")?;
    w.end("w:rPrDefault")?;
    w.start("w:pPrDefault", &[])?;
    w.start("w:pPr", &[])?;
    w.empty("w:spacing", &[("w:after", "120"), ("w:line", "276"), ("w:lineRule", "auto")])?;
    w.end("w:pPr")?;
    w.end("w:pPrDefault")?;
    w.end("w:docDefaults")?;

    write_paragraph_style(
        &mut w,
        &ParagraphStyleSpec { id: "Normal", name: "Normal", is_default: true, size_half_pt: None, space_before: None, bold: false, italic: false },
    )?;
    write_paragraph_style(
        &mut w,
        &ParagraphStyleSpec {
            id: "Heading1",
            name: "heading 1",
            is_default: false,
            size_half_pt: Some("32"),
            space_before: Some("240"),
            bold: true,
            italic: false,
        },
    )?;
    write_paragraph_style(
        &mut w,
        &ParagraphStyleSpec {
            id: "Heading2",
            name: "heading 2",
            is_default: false,
            size_half_pt: Some("26"),
            space_before: Some("200"),
            bold: true,
            italic: false,
        },
    )?;
    write_paragraph_style(
        &mut w,
        &ParagraphStyleSpec {
            id: "Heading3",
            name: "heading 3",
            is_default: false,
            size_half_pt: Some("22"),
            space_before: Some("160"),
            bold: true,
            italic: false,
        },
    )?;
    write_paragraph_style(
        &mut w,
        &ParagraphStyleSpec {
            id: "Caption",
            name: "caption",
            is_default: false,
            size_half_pt: Some("20"),
            space_before: Some("80"),
            bold: false,
            italic: true,
        },
    )?;
    write_paragraph_style(
        &mut w,
        &ParagraphStyleSpec {
            id: "ListParagraph",
            name: "List Paragraph",
            is_default: false,
            size_half_pt: None,
            space_before: Some("40"),
            bold: false,
            italic: false,
        },
    )?;

    w.end("w:styles")?;
    w.into_bytes()
}

struct ParagraphStyleSpec<'a> {
    id: &'a str,
    name: &'a str,
    is_default: bool,
    size_half_pt: Option<&'a str>,
    space_before: Option<&'a str>,
    bold: bool,
    italic: bool,
}

fn write_paragraph_style(w: &mut OoxmlXmlWriter, spec: &ParagraphStyleSpec<'_>) -> Result<(), FormatError> {
    if spec.is_default {
        w.start("w:style", &[("w:type", "paragraph"), ("w:default", "1"), ("w:styleId", spec.id)])?;
    } else {
        w.start("w:style", &[("w:type", "paragraph"), ("w:styleId", spec.id)])?;
    }
    w.empty("w:name", &[("w:val", spec.name)])?;
    if !spec.is_default {
        w.empty("w:basedOn", &[("w:val", "Normal")])?;
    }
    if let Some(before) = spec.space_before {
        w.start("w:pPr", &[])?;
        if spec.id.starts_with("Heading") {
            w.empty("w:keepNext", &[])?;
        }
        w.empty("w:spacing", &[("w:before", before), ("w:after", "80")])?;
        w.end("w:pPr")?;
    }
    if spec.size_half_pt.is_some() || spec.bold || spec.italic {
        w.start("w:rPr", &[])?;
        if spec.bold {
            w.empty("w:b", &[])?;
        }
        if spec.italic {
            w.empty("w:i", &[])?;
        }
        if let Some(sz) = spec.size_half_pt {
            w.empty("w:sz", &[("w:val", sz)])?;
            w.empty("w:szCs", &[("w:val", sz)])?;
        }
        w.end("w:rPr")?;
    }
    w.end("w:style")
}

#[cfg(test)]
mod tests {
    use super::{CONTENT_WIDTH_TWIPS, DocxTable, compute_column_widths};

    #[test]
    fn compute_column_widths_terminates_defensively_above_content_width_twips() {
        let col_count = (CONTENT_WIDTH_TWIPS as usize) + 10;
        let table = DocxTable { subtitle: None, headers: vec![String::from("x"); col_count], rows: Vec::new() };
        let widths = compute_column_widths(&table, col_count);
        assert_eq!(widths.len(), col_count);
        assert!(widths.iter().all(|&w| w == 1), "excess reduction must stop once all columns reach width 1");
    }
}
