//! Integration tests proving `compile_graph_with_typography` and `compile_layout_with_typography`
//! thread `&ExportTypography` through tick placement, margin sizing, legend wrapping, and equation
//! annotation wrapping across both standalone graphs and nested multi-panel layouts (`R32.1`).

use std::collections::BTreeSet;

use curvebook_chart::{CompileOptions, ScenePrimitive, compile_graph, compile_graph_with_typography, compile_layout, compile_layout_with_typography};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSheet, EquationDisplayMode, GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec,
    LinearRegressionSpec, ProjectDocument, RectPt, ResultScalarEntry, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_math::AxisScale;
use curvebook_text::ExportTypography;

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

/// Build a minimal valid TrueType (`glyf`) SFNT font at `1000` unitsPerEm covering all printable
/// ASCII (`0x20..=0x7E`) with uniform `advance_units` width.
fn build_uniform_ascii_sfnt(family: &str, postscript: &str, advance_units: u16) -> Vec<u8> {
    const FIRST_CP: u16 = 0x0020;
    const LAST_CP: u16 = 0x007E;
    let count = usize::from(LAST_CP - FIRST_CP) + 1;
    let num_glyphs = u16::try_from(count + 1).expect("glyph count fits u16");

    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    push_u16(&mut hmtx, advance_units);
    push_i16(&mut hmtx, 0);
    for _ in 0..count {
        push_u16(&mut hmtx, advance_units);
        push_i16(&mut hmtx, 10);
    }

    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity((usize::from(num_glyphs) + 1) * 2);
    push_u16(&mut loca, 0); // GID 0 (.notdef) empty
    for _ in 0..count {
        push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("short loca offset"));
        for v in [1i16, 10, 0, 400, 700] {
            push_i16(&mut glyf, v);
        }
        push_u16(&mut glyf, 2); // endPtsOfContours[0]
        push_u16(&mut glyf, 0); // instructionLength
        glyf.extend_from_slice(&[0x37, 0x37, 0x37]);
        glyf.extend_from_slice(&[10, 20, 5]);
        glyf.extend_from_slice(&[10, 0, 25]);
        while !glyf.len().is_multiple_of(4) {
            glyf.push(0);
        }
    }
    push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("short loca end"));

    // cmap format 4 subtable: one contiguous segment 0x0020..=0x007E -> GIDs 1..=95 + 0xFFFF sentinel.
    let delta = i16::from_ne_bytes(u16::try_from((1i32 - i32::from(FIRST_CP)).rem_euclid(65_536)).expect("delta").to_ne_bytes());
    let segments = [(FIRST_CP, LAST_CP, delta, 0u16), (0xFFFF, 0xFFFF, 1, 0)];
    let seg_count = u16::try_from(segments.len()).expect("seg_count");
    let sub_len = u16::try_from(16 + segments.len() * 8).expect("cmap4 len");
    let mut cmap4 = Vec::new();
    for v in [4u16, sub_len, 0, seg_count * 2, 0, 0, 0] {
        push_u16(&mut cmap4, v);
    }
    for &(_, end, _, _) in &segments {
        push_u16(&mut cmap4, end);
    }
    push_u16(&mut cmap4, 0);
    for &(start, _, _, _) in &segments {
        push_u16(&mut cmap4, start);
    }
    for &(_, _, d, _) in &segments {
        push_i16(&mut cmap4, d);
    }
    for &(_, _, _, range_off) in &segments {
        push_u16(&mut cmap4, range_off);
    }
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&cmap4);

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    hhea[8..10].copy_from_slice(&90i16.to_be_bytes());
    hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());
    maxp[6..8].copy_from_slice(&3u16.to_be_bytes());
    maxp[8..10].copy_from_slice(&1u16.to_be_bytes());

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

    let mut str_buf = Vec::new();
    for u in family.encode_utf16() {
        push_u16(&mut str_buf, u);
    }
    let fam_len = u16::try_from(str_buf.len()).expect("fam_len");
    for u in postscript.encode_utf16() {
        push_u16(&mut str_buf, u);
    }
    let ps_len = u16::try_from(str_buf.len()).expect("ps_len") - fam_len;
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, 2);
    push_u16(&mut name, 6 + 2 * 12);
    for (name_id, len, off) in [(1u16, fam_len, 0u16), (6u16, ps_len, fam_len)] {
        for v in [3u16, 1, 0x0409, name_id, len, off] {
            push_u16(&mut name, v);
        }
    }
    name.extend_from_slice(&str_buf);

    let mut tables = vec![
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let dir_size = 12 + tables.len() * 16;
    let mut font = Vec::new();
    push_u32(&mut font, 0x0001_0000);
    push_u16(&mut font, u16::try_from(tables.len()).expect("table count"));
    push_u16(&mut font, 128);
    push_u16(&mut font, 3);
    push_u16(&mut font, 0);

    let mut offset = dir_size;
    for (tag, data) in &tables {
        font.extend_from_slice(tag);
        push_u32(&mut font, 0);
        push_u32(&mut font, u32::try_from(offset).expect("table offset"));
        push_u32(&mut font, u32::try_from(data.len()).expect("table len"));
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        font.extend_from_slice(data);
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
    }
    font
}

fn build_typography_fixture() -> (ProjectDocument, GraphSheet, LayoutSheet) {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 6).expect("xy table");
    xy.data_sets[0].title = String::from("Wild Type Response Cohort Alpha");
    xy.data_sets[1].title = String::from("Mutant Inhibitor Treatment Cohort Beta");
    let xs = [1.0, 100.0, 10_000.0, 100_000.0, 1_000_000.0, 50_000_000.0];
    let ys_a = [1000.0, 12000.0, 35000.0, 62000.0, 88000.0, 120000.0];
    let ys_b = [2000.0, 18000.0, 44000.0, 71000.0, 95000.0, 130000.0];
    for i in 0..xs.len() {
        xy.set_x_cell(i, Cell::number(xs[i])).expect("set x");
        xy.data_sets[0].cells[i][0] = Cell::number(ys_a[i]);
        xy.data_sets[1].cells[i][0] = Cell::number(ys_b[i]);
    }

    let data_id = SheetId::new("data-typo");
    let data = DataSheet::new(data_id.clone(), "Typography Data", TableArchetype::Xy(xy)).expect("datasheet");

    // Add an UpToDate linear-regression ResultSheet so a fixed-width ModelEquation annotation wraps.
    let res_id = SheetId::new("res-linreg");
    let spec = AnalysisSpec::new(res_id.clone(), data_id, AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("analysis spec");
    let mut res = ResultSheet::new(spec).expect("result sheet");
    res.status = ResultStatus::UpToDate;
    res.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 42.125, units: None },
        ResultScalarEntry { key: String::from("Y-intercept"), data_set_index: Some(0), value: 1234.5, units: None },
        ResultScalarEntry { key: String::from("R2"), data_set_index: Some(0), value: 0.9912, units: None },
    ];

    let graph_id = SheetId::new("graph-typo");
    let mut graph = GraphSheet::new_uninitialized_for_data(graph_id.clone(), &data).expect("graph");
    graph.spec.canvas_size_pt = curvebook_doc::SizePt::new(340.0, 240.0);
    // Natural-log X axis exercises `thin_overlapping_major_ticks` using `ExportTypography`.
    graph.spec.x_axis.segments[0].scale = AxisScale::Ln;
    graph.spec.x_axis.title = String::from("Concentration");
    graph.spec.y_axis.title = String::from("Signal Intensity");
    graph.spec.legend.visible = true;
    // Fixed-width ModelEquation box forces TeX line wrapping when glyph widths are wider.
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: res_id,
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(90.0, 34.0, 96.0, 60.0),
        font_size_pt: 9.0,
        bordered: true,
    });

    let layout_id = SheetId::new("layout-typo");
    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-a"),
        graph_sheet_id: graph_id,
        bounds_pt: RectPt::new(24.0, 24.0, 340.0, 240.0),
        scale_percent: 100.0,
        badge_override: Some(String::from("A")),
    });
    let layout = LayoutSheet::new(layout_id, "Figure Layout", layout_spec).expect("layout");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(data).expect("add data");
    doc.add_result_sheet(res).expect("add result");
    doc.add_graph_sheet(graph.clone()).expect("add graph");
    doc.add_layout_sheet(layout.clone()).expect("add layout");
    (doc, graph, layout)
}

fn collect_x_tick_positions(scene: &curvebook_chart::ChartScene, min_y: f64, max_y: f64) -> Vec<i64> {
    let mut xs: Vec<i64> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t)
                if (t.font_size_pt - 8.5).abs() < 0.2
                    && t.anchor_pt.y >= min_y
                    && t.anchor_pt.y <= max_y
                    && !t.rich.plain_text().trim().is_empty() =>
            {
                Some((t.anchor_pt.x * 100.0).round() as i64)
            }
            _ => None,
        })
        .collect();
    xs.sort_unstable();
    xs
}

fn count_distinct_equation_baselines(scene: &curvebook_chart::ChartScene, eq_rect: RectPt) -> usize {
    let mut ys = BTreeSet::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && t.anchor_pt.x >= eq_rect.x - 1.0
            && t.anchor_pt.x <= eq_rect.x + eq_rect.width + 1.0
            && t.anchor_pt.y >= eq_rect.y - 1.0
            && t.anchor_pt.y <= eq_rect.y + eq_rect.height + 1.0
            && (t.font_size_pt - 9.0).abs() < 0.5
            && !t.rich.plain_text().trim().is_empty()
        {
            ys.insert((t.anchor_pt.y * 10.0).round() as i64);
        }
    }
    ys.len()
}

#[test]
fn custom_sfnt_typography_changes_tick_placement_and_annotation_wrapping_in_graph_and_nested_layout() {
    let (doc, graph, layout) = build_typography_fixture();

    let narrow_bytes = build_uniform_ascii_sfnt("SynthNarrow", "SynthNarrow-Regular", 220);
    let wide_bytes = build_uniform_ascii_sfnt("SynthWide", "SynthWide-Regular", 1600);
    let narrow = ExportTypography::with_custom_ttf(&narrow_bytes).expect("narrow sfnt").without_fallbacks();
    let wide = ExportTypography::with_custom_ttf(&wide_bytes).expect("wide sfnt").without_fallbacks();

    // 1. Standalone graph compilation with narrow vs wide custom typography.
    let g_narrow = compile_graph_with_typography(&graph, &doc, &CompileOptions::default(), &narrow).expect("compile graph narrow");
    let g_wide = compile_graph_with_typography(&graph, &doc, &CompileOptions::default(), &wide).expect("compile graph wide");

    // Y-axis tick margin grows with wider glyph metrics -> plot_rect shifts right.
    assert!(
        g_wide.plot_rect_pt.x > g_narrow.plot_rect_pt.x + 2.0,
        "expected wide font to widen left Y-tick margin: narrow x={} vs wide x={}",
        g_narrow.plot_rect_pt.x,
        g_wide.plot_rect_pt.x
    );

    // Ln X-axis tick thinning drops more overlapping labels under the wide font.
    let g_narrow_xticks = collect_x_tick_positions(&g_narrow, g_narrow.plot_rect_pt.bottom(), g_narrow.plot_rect_pt.bottom() + 20.0);
    let g_wide_xticks = collect_x_tick_positions(&g_wide, g_wide.plot_rect_pt.bottom(), g_wide.plot_rect_pt.bottom() + 20.0);
    assert!(
        g_wide_xticks.len() < g_narrow_xticks.len(),
        "expected wide font to thin more Ln X-axis ticks: narrow={} ({g_narrow_xticks:?}), wide={} ({g_wide_xticks:?})",
        g_narrow_xticks.len(),
        g_wide_xticks.len()
    );

    // Fixed-width ModelEquation annotation wraps onto more baseline rows under the wide font.
    let eq_box = RectPt::new(90.0, 34.0, 96.0, 60.0);
    let g_narrow_eq_lines = count_distinct_equation_baselines(&g_narrow, eq_box);
    let g_wide_eq_lines = count_distinct_equation_baselines(&g_wide, eq_box);
    assert!(
        g_wide_eq_lines > g_narrow_eq_lines,
        "expected wide font to wrap ModelEquation onto more lines: narrow={g_narrow_eq_lines}, wide={g_wide_eq_lines}"
    );

    // 2. Nested layout compilation inherits `&ExportTypography` into `LayoutItem::LiveGraph`.
    let l_narrow = compile_layout_with_typography(&layout, &doc, &narrow).expect("compile layout narrow");
    let l_wide = compile_layout_with_typography(&layout, &doc, &wide).expect("compile layout wide");

    // Panel sits at (24, 24) with 1:1 scale (340x240 -> 340x240), so its translated X-tick band and
    // equation box shift by (+24, +24).
    let l_narrow_xticks =
        collect_x_tick_positions(&l_narrow, 24.0 + g_narrow.plot_rect_pt.bottom() - 2.0, 24.0 + g_narrow.plot_rect_pt.bottom() + 20.0);
    let l_wide_xticks = collect_x_tick_positions(&l_wide, 24.0 + g_wide.plot_rect_pt.bottom() - 2.0, 24.0 + g_wide.plot_rect_pt.bottom() + 20.0);
    assert!(
        l_wide_xticks.len() < l_narrow_xticks.len(),
        "expected nested layout panel to inherit custom font tick thinning: narrow={} ({l_narrow_xticks:?}), wide={} ({l_wide_xticks:?})",
        l_narrow_xticks.len(),
        l_wide_xticks.len()
    );

    let layout_eq_box = RectPt::new(24.0 + eq_box.x, 24.0 + eq_box.y, eq_box.width, eq_box.height);
    let l_narrow_eq_lines = count_distinct_equation_baselines(&l_narrow, layout_eq_box);
    let l_wide_eq_lines = count_distinct_equation_baselines(&l_wide, layout_eq_box);
    assert!(
        l_wide_eq_lines > l_narrow_eq_lines,
        "expected nested layout panel to inherit custom font equation wrapping: narrow={l_narrow_eq_lines}, wide={l_wide_eq_lines}"
    );

    // 3. Default entry points delegate identically to OS-free `ExportTypography::bundled_only()`.
    let g_default = compile_graph(&graph, &doc).expect("compile graph default");
    let g_bundled =
        compile_graph_with_typography(&graph, &doc, &CompileOptions::default(), ExportTypography::bundled_only()).expect("compile graph bundled");
    assert_eq!(g_default.plot_rect_pt, g_bundled.plot_rect_pt);
    assert_eq!(g_default.primitives.len(), g_bundled.primitives.len());

    let l_default = compile_layout(&layout, &doc).expect("compile layout default");
    let l_bundled = compile_layout_with_typography(&layout, &doc, ExportTypography::bundled_only()).expect("compile layout bundled");
    assert_eq!(l_default.primitives.len(), l_bundled.primitives.len());
}

#[test]
fn bundled_only_typography_performs_no_host_or_runtime_fallback() {
    use curvebook_text::{ExportFallbackEvent, FontFallbackSource, RichText, measure_text_pt_with_typography, outline_rich_text_with_typography};

    let bundled = ExportTypography::bundled_only();
    let cjk = RichText::plain("浓度 テスト");

    let mut measure_fb: Vec<ExportFallbackEvent> = Vec::new();
    let _ = measure_text_pt_with_typography(&cjk, 12.0, bundled, Some(&mut measure_fb));
    assert!(
        !measure_fb.iter().any(|ev| matches!(ev.source, FontFallbackSource::HostSystemFont { .. } | FontFallbackSource::RuntimeFontsDir { .. })),
        "bundled_only() measurement must not consult host or runtime fonts: {measure_fb:?}"
    );

    let mut outline_fb: Vec<ExportFallbackEvent> = Vec::new();
    let _ = outline_rich_text_with_typography(&cjk, 0.0, 0.0, 12.0, bundled, Some(&mut outline_fb));
    assert!(
        !outline_fb.iter().any(|ev| matches!(ev.source, FontFallbackSource::HostSystemFont { .. } | FontFallbackSource::RuntimeFontsDir { .. })),
        "bundled_only() outlining must not consult host or runtime fonts: {outline_fb:?}"
    );
}
