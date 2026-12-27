//! Structural tests for PDF 1.7 Optional Content Groups (OCGs / named layers) and OpenType
//! (`harfrust`) shaping, `TJ` kerning, `/ToUnicode` cluster round-trip, and `/W` advance parity.

use curvebook_chart::{ChartScene, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};
use curvebook_palette::Rgba8;
use curvebook_pdf::{PdfExportOptions, PdfVersion, render_pdf, render_pdf_with_typography};
use curvebook_text::{ExportTypography, RichSpan, RichText};

use super::{extract_pdf_int, parse_pdf_strict};

fn rect_prim(x: f64, y: f64, w: f64, h: f64, color: Rgba8) -> ScenePrimitive {
    ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(x, y, w, h)),
        fill: Some(FillPaint::solid(color)),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    }
}

fn build_grouped_scene(include_groups: bool) -> ChartScene {
    let mut scene = ChartScene::new("ocg-chart", "OCG Layers", 320.0, 220.0, None);
    let semantic_layers = [
        ("background", 0.0, 0.0, 320.0, 220.0, Rgba8::WHITE),
        ("grid", 40.0, 20.0, 240.0, 160.0, Rgba8::rgb(230, 230, 230)),
        ("axes", 40.0, 180.0, 240.0, 2.0, Rgba8::BLACK),
        ("ticks", 40.0, 182.0, 2.0, 5.0, Rgba8::BLACK),
        ("error-bars", 100.0, 80.0, 2.0, 40.0, Rgba8::rgb(80, 80, 80)),
        ("series-0", 100.0, 95.0, 10.0, 10.0, Rgba8::rgb(31, 119, 180)),
        ("legend", 220.0, 30.0, 50.0, 20.0, Rgba8::rgb(245, 245, 245)),
    ];
    for (name, x, y, w, h, color) in semantic_layers {
        if include_groups {
            scene.primitives.push(ScenePrimitive::PushGroup { id: name.to_owned() });
        }
        scene.primitives.push(rect_prim(x, y, w, h, color));
        if include_groups {
            scene.primitives.push(ScenePrimitive::PopGroup);
        }
    }
    scene
}

#[test]
fn pdf17_ocg_layers_emit_balanced_bdc_emc_and_catalog_order() {
    let scene = build_grouped_scene(true);
    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: true, ..PdfExportOptions::default() };
    let pdf = render_pdf(&scene, &opts).expect("render PDF 1.7 with OCGs");
    let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.7\n"], true).expect("parse strict PDF 1.7");

    let catalog = String::from_utf8_lossy(parsed.objects.get(&1).expect("catalog obj 1"));
    assert!(catalog.contains("/OCProperties << /OCGs ["), "Catalog must contain /OCProperties:\n{catalog}");
    assert!(catalog.contains("/D << /Name (Layers) /BaseState /ON /Order ["), "Catalog /OCProperties must define /Order:\n{catalog}");
    assert!(catalog.contains("/AS [<< /Event /Print"), "Catalog /OCProperties must define /AS print usage:\n{catalog}");

    let expected_names = ["background", "grid", "axes", "ticks", "error-bars", "series-0", "legend"];
    let mut found_ocg_ids = Vec::new();
    for (&obj_id, body) in &parsed.objects {
        let s = String::from_utf8_lossy(body);
        if s.contains("/Type /OCG") {
            assert!(s.contains("/ViewState /ON") && s.contains("/PrintState /ON"), "OCG {obj_id} missing /Usage:\n{s}");
            found_ocg_ids.push((obj_id, s.into_owned()));
        }
    }
    assert_eq!(found_ocg_ids.len(), expected_names.len(), "expected one /OCG per semantic group");
    for (expected, (_, body)) in expected_names.iter().zip(found_ocg_ids.iter()) {
        assert!(body.contains(&format!("/Name ({expected})")), "expected /Name ({expected}) in:\n{body}");
    }

    // Verify /Order lists all OCG object IDs in exact paint order.
    let expected_order: String = found_ocg_ids.iter().map(|(id, _)| format!("{id} 0 R")).collect::<Vec<_>>().join(" ");
    assert!(catalog.contains(&format!("/Order [{expected_order}]")), "Catalog /Order mismatch:\n{catalog}");

    // Verify Page /Resources /Properties maps /OC0../OC6 to the OCG object IDs.
    let page_body = parsed
        .objects
        .values()
        .find_map(|b| {
            let s = String::from_utf8_lossy(b);
            (s.contains("/Type /Page ") && !s.contains("/Type /Pages")).then(|| s.into_owned())
        })
        .expect("page dict");
    assert!(page_body.contains("/Properties <<"), "Page /Resources must include /Properties:\n{page_body}");
    for (idx, (obj_id, _)) in found_ocg_ids.iter().enumerate() {
        assert!(page_body.contains(&format!("/OC{idx} {obj_id} 0 R")), "missing /OC{idx} {obj_id} 0 R in:\n{page_body}");
    }

    // Verify balanced /OC /OCn BDC ... EMC in the page content stream.
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let mut depth = 0_i32;
    let mut bdc_count = 0_usize;
    let mut emc_count = 0_usize;
    for line in stream.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("/OC /OC") && trimmed.ends_with(" BDC") {
            depth += 1;
            bdc_count += 1;
        } else if trimmed == "EMC" {
            depth -= 1;
            emc_count += 1;
            assert!(depth >= 0, "EMC without matching BDC in:\n{stream}");
        }
    }
    assert_eq!(depth, 0, "unclosed BDC in:\n{stream}");
    assert_eq!(bdc_count, expected_names.len());
    assert_eq!(emc_count, expected_names.len());
}

#[test]
fn pdf17_ocg_nested_panels_and_unclosed_groups_stay_balanced() {
    let mut scene = ChartScene::new("nested-ocg", "Nested Panels", 300.0, 200.0, None);
    // Panel 0 with nested grid + series-0
    scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("panel-0") });
    scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("grid") });
    scene.primitives.push(rect_prim(10.0, 10.0, 80.0, 80.0, Rgba8::rgb(220, 220, 220)));
    scene.primitives.push(ScenePrimitive::PopGroup);
    scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("Série α") });
    scene.primitives.push(rect_prim(20.0, 20.0, 20.0, 20.0, Rgba8::rgb(31, 119, 180)));
    scene.primitives.push(ScenePrimitive::PopGroup);
    scene.primitives.push(ScenePrimitive::PopGroup);

    // Panel 1 with its own nested grid (deliberately omit PopGroup for both to verify auto-close)
    scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("panel-1") });
    scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("grid") });
    scene.primitives.push(rect_prim(150.0, 10.0, 80.0, 80.0, Rgba8::rgb(220, 220, 220)));

    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, ..PdfExportOptions::default() };
    let pdf = render_pdf(&scene, &opts).expect("render nested OCG PDF");
    let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.7\n"], true).expect("parse nested OCG PDF");

    // 5 distinct OCGs: panel-0, panel-0/grid, panel-0/Série α, panel-1, panel-1/grid.
    let ocg_bodies: Vec<(usize, String)> = parsed
        .objects
        .iter()
        .filter_map(|(&id, b)| {
            let s = String::from_utf8_lossy(b);
            s.contains("/Type /OCG").then(|| (id, s.into_owned()))
        })
        .collect();
    assert_eq!(ocg_bodies.len(), 5, "expected 5 OCGs across nested panels: {ocg_bodies:?}");
    assert!(ocg_bodies.iter().any(|(_, b)| b.contains("/Name <FEFF")), "non-ASCII group name must encode as UTF-16BE hex string: {ocg_bodies:?}");

    // Verify nested sub-arrays in Catalog /Order: panel0 [grid0 series0] panel1 [grid1].
    let catalog = String::from_utf8_lossy(parsed.objects.get(&1).expect("catalog"));
    let expected_order = format!(
        "/Order [{} 0 R [{} 0 R {} 0 R] {} 0 R [{} 0 R]]",
        ocg_bodies[0].0, ocg_bodies[1].0, ocg_bodies[2].0, ocg_bodies[3].0, ocg_bodies[4].0
    );
    assert!(catalog.contains(&expected_order), "expected nested /Order `{expected_order}` in:\n{catalog}");

    // Verify BDC/EMC balance even with intentionally unclosed groups.
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let bdc = stream.lines().filter(|l| l.trim().ends_with(" BDC")).count();
    let emc = stream.lines().filter(|l| l.trim() == "EMC").count();
    assert_eq!(bdc, 5);
    assert_eq!(emc, 5, "auto-closed unclosed groups must balance BDC/EMC:\n{stream}");
}

#[test]
fn pdf14_output_is_bit_identical_with_or_without_semantic_groups() {
    let grouped = build_grouped_scene(true);
    let flat = build_grouped_scene(false);
    let opts14 = PdfExportOptions { version: PdfVersion::Pdf14, compress_streams: false, ..PdfExportOptions::default() };

    let pdf_grouped = render_pdf(&grouped, &opts14).expect("render PDF 1.4 grouped");
    let pdf_flat = render_pdf(&flat, &opts14).expect("render PDF 1.4 flat");

    assert_eq!(pdf_grouped, pdf_flat, "PDF 1.4 output must be bit-identical regardless of PushGroup/PopGroup");
    let text = String::from_utf8_lossy(&pdf_grouped);
    assert!(!text.contains("/OCProperties"), "PDF 1.4 must not emit /OCProperties");
    assert!(!text.contains("/Type /OCG"), "PDF 1.4 must not emit /Type /OCG");
    assert!(!text.contains(" BDC"), "PDF 1.4 must not emit /OC BDC");

    // Also verify PDF 1.7 with zero groups emits no /OCProperties.
    let opts17 = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, ..PdfExportOptions::default() };
    let pdf17_flat = render_pdf(&flat, &opts17).expect("render PDF 1.7 flat");
    let text17 = String::from_utf8_lossy(&pdf17_flat);
    assert!(!text17.contains("/OCProperties"), "PDF 1.7 without PushGroup must not emit empty /OCProperties");
}

// ---------------------------------------------------------------------------
// Item #13: OpenType shaping, TJ kerning, /ToUnicode clusters, and /W parity
// ---------------------------------------------------------------------------

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn put_bytes(buf: &mut [u8], off: usize, bytes: &[u8]) {
    if let Some(dst) = buf.get_mut(off..off + bytes.len()) {
        dst.copy_from_slice(bytes);
    }
}

/// Build a valid TrueType SFNT font with:
/// - GID 0: `.notdef` (width 500)
/// - GID 1: `'A'` (U+0041, width 667)
/// - GID 2: `'V'` (U+0056, width 700)
/// - GID 3: `'f'` (U+0066, width 333)
/// - GID 4: `'i'` (U+0069, width 278)
/// - GID 5: `'x'` (U+0078, width 556)
/// - GID 6: `'\u{0304}'` combining macron (width 0)
/// - GID 7: `fi` ligature (unmapped in cmap, width 560, produced by `GSUB` `liga` lookup)
/// - `kern` table format 0: pair `(V, A)` -> `-120` units
/// - `GSUB` table: `DFLT` / `dflt` -> `liga` -> Type 4 ligature `f` + `i` -> GID 7
fn build_opentype_test_ttf() -> Vec<u8> {
    let num_glyphs: u16 = 8;
    let widths: [u16; 8] = [500, 667, 700, 333, 278, 556, 0, 560];

    let mut head = vec![0u8; 54];
    put_bytes(&mut head, 0, &0x0001_0000u32.to_be_bytes());
    put_bytes(&mut head, 12, &0x5F0F_3CF5u32.to_be_bytes());
    put_bytes(&mut head, 18, &1000u16.to_be_bytes()); // unitsPerEm = 1000
    put_bytes(&mut head, 36, &0i16.to_be_bytes());
    put_bytes(&mut head, 38, &(-200i16).to_be_bytes());
    put_bytes(&mut head, 40, &700i16.to_be_bytes());
    put_bytes(&mut head, 42, &800i16.to_be_bytes());
    put_bytes(&mut head, 50, &0i16.to_be_bytes()); // indexToLocFormat = 0 (short)

    let mut hhea = vec![0u8; 36];
    put_bytes(&mut hhea, 0, &0x0001_0000u32.to_be_bytes());
    put_bytes(&mut hhea, 4, &800i16.to_be_bytes());
    put_bytes(&mut hhea, 6, &(-200i16).to_be_bytes());
    put_bytes(&mut hhea, 8, &90i16.to_be_bytes());
    put_bytes(&mut hhea, 34, &num_glyphs.to_be_bytes());

    let mut maxp = vec![0u8; 6];
    put_bytes(&mut maxp, 0, &0x0001_0000u32.to_be_bytes());
    put_bytes(&mut maxp, 4, &num_glyphs.to_be_bytes());

    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    for &w in &widths {
        push_u16(&mut hmtx, w);
        push_i16(&mut hmtx, 0);
    }

    // Minimal empty glyf + short loca (all 8 glyphs empty contours, valid SFNT).
    let loca = vec![0u8; (usize::from(num_glyphs) + 1) * 2];
    let glyf = vec![0u8; 4];

    // cmap format 4 mapping 6 individual codepoints + sentinel 0xFFFF (7 segments).
    let entries: [(u16, u16); 6] = [
        (0x0041, 1), // A
        (0x0056, 2), // V
        (0x0066, 3), // f
        (0x0069, 4), // i
        (0x0078, 5), // x
        (0x0304, 6), // combining macron
    ];
    let seg_count = u16::try_from(entries.len() + 1).unwrap();
    let seg_count_x2 = seg_count * 2;
    let search_range = 8u16; // 2 * 2^floor(log2(7)) = 2 * 4 = 8
    let entry_selector = 2u16;
    let range_shift = seg_count_x2 - search_range;
    let fmt4_len = 16 + seg_count_x2 * 4;
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0); // version
    push_u16(&mut cmap, 1); // numTables
    push_u16(&mut cmap, 3); // platformID Windows
    push_u16(&mut cmap, 1); // encodingID Unicode BMP
    push_u32(&mut cmap, 12); // offset
    push_u16(&mut cmap, 4); // format 4
    push_u16(&mut cmap, fmt4_len);
    push_u16(&mut cmap, 0); // language
    push_u16(&mut cmap, seg_count_x2);
    push_u16(&mut cmap, search_range);
    push_u16(&mut cmap, entry_selector);
    push_u16(&mut cmap, range_shift);
    for &(cp, _) in &entries {
        push_u16(&mut cmap, cp);
    }
    push_u16(&mut cmap, 0xFFFF);
    push_u16(&mut cmap, 0); // reservedPad
    for &(cp, _) in &entries {
        push_u16(&mut cmap, cp);
    }
    push_u16(&mut cmap, 0xFFFF);
    for &(cp, gid) in &entries {
        let delta = i16::try_from(i32::from(gid) - i32::from(cp)).unwrap();
        push_i16(&mut cmap, delta);
    }
    push_i16(&mut cmap, 1);
    for _ in 0..seg_count {
        push_u16(&mut cmap, 0); // idRangeOffset
    }

    // Legacy `kern` table format 0: 1 pair (GID 2 'V', GID 1 'A') => -120.
    let mut kern = Vec::new();
    push_u16(&mut kern, 0); // version
    push_u16(&mut kern, 1); // nTables
    push_u16(&mut kern, 0); // subtable version
    push_u16(&mut kern, 20); // subtable length (6 header + 8 fmt0 header + 6 pair)
    push_u16(&mut kern, 1); // coverage: horizontal (bit 0)
    push_u16(&mut kern, 1); // nPairs
    push_u16(&mut kern, 6); // searchRange
    push_u16(&mut kern, 0); // entrySelector
    push_u16(&mut kern, 0); // rangeShift
    push_u16(&mut kern, 2); // left = V
    push_u16(&mut kern, 1); // right = A
    push_i16(&mut kern, -120); // value = -120

    // GSUB v1.0 with `DFLT`/`dflt` + `latn`/`dflt` -> `liga` -> Lookup 0 (Type 4: f(3) + i(4) -> 7).
    // Layout offsets from GSUB start:
    //   0..10:  Header (10 bytes)
    //  10..34:  ScriptList (24 bytes: count=2, DFLT@14, latn@14, Script@14: defaultLangSys=4, langCount=0, LangSys@18: req=0xFFFF, featCount=1, featIdx=0)
    //  34..48:  FeatureList (14 bytes: count=1, 'liga'@8, Feature@8: params=0, count=1, lookupIdx=0)
    //  48..84:  LookupList (36 bytes):
    //           +0: count=1, lookupOff=4
    //           +4: Lookup(type=4, flag=0, subCount=1, subOff=8)
    //           +12: LigatureSubstFormat1(fmt=1, covOff=8, ligSetCount=1, ligSetOff=14)
    //           +20: CoverageFormat1(fmt=1, glyphCount=1, glyph=3)
    //           +26: LigatureSet(ligCount=1, ligOff=4)
    //           +30: Ligature(ligGlyph=7, compCount=2, comp=4)
    let mut gsub = Vec::new();
    // Header (10)
    push_u16(&mut gsub, 1); // majorVersion
    push_u16(&mut gsub, 0); // minorVersion
    push_u16(&mut gsub, 10); // scriptListOffset
    push_u16(&mut gsub, 34); // featureListOffset
    push_u16(&mut gsub, 48); // lookupListOffset
    // ScriptList at 10 (24 bytes)
    push_u16(&mut gsub, 2); // scriptCount
    gsub.extend_from_slice(b"DFLT");
    push_u16(&mut gsub, 14); // offset from ScriptList to Script table
    gsub.extend_from_slice(b"latn");
    push_u16(&mut gsub, 14);
    // Script table at ScriptList+14 (4 bytes)
    push_u16(&mut gsub, 4); // defaultLangSysOffset from Script table
    push_u16(&mut gsub, 0); // langSysCount
    // LangSys table at ScriptList+18 (8 bytes) — wait: 2 + 12 + 4 + 8 = 26 bytes! Adjust offsets accordingly.
    gsub.clear();
    let script_list_off = 10u16;
    let feature_list_off = 36u16; // 10 + 26
    let lookup_list_off = 50u16; // 36 + 14
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, script_list_off);
    push_u16(&mut gsub, feature_list_off);
    push_u16(&mut gsub, lookup_list_off);
    // ScriptList (26 bytes)
    push_u16(&mut gsub, 2); // scriptCount = 2
    gsub.extend_from_slice(b"DFLT");
    push_u16(&mut gsub, 14); // Script at +14
    gsub.extend_from_slice(b"latn");
    push_u16(&mut gsub, 14); // Script at +14
    // Script at +14 (4 bytes)
    push_u16(&mut gsub, 4); // defaultLangSys at +18
    push_u16(&mut gsub, 0);
    // LangSys at +18 (8 bytes)
    push_u16(&mut gsub, 0); // lookupOrder
    push_u16(&mut gsub, 0xFFFF); // requiredFeatureIndex
    push_u16(&mut gsub, 1); // featureIndexCount
    push_u16(&mut gsub, 0); // featureIndices[0] = 0
    // FeatureList at 36 (14 bytes)
    push_u16(&mut gsub, 1); // featureCount
    gsub.extend_from_slice(b"liga");
    push_u16(&mut gsub, 8); // Feature at +8
    // Feature at +8 (6 bytes)
    push_u16(&mut gsub, 0); // featureParams
    push_u16(&mut gsub, 1); // lookupIndexCount
    push_u16(&mut gsub, 0); // lookupListIndices[0] = 0
    // LookupList at 50 (36 bytes)
    push_u16(&mut gsub, 1); // lookupCount
    push_u16(&mut gsub, 4); // Lookup at +4
    // Lookup at +4 (8 bytes)
    push_u16(&mut gsub, 4); // lookupType = 4 (Ligature)
    push_u16(&mut gsub, 0); // lookupFlag
    push_u16(&mut gsub, 1); // subTableCount
    push_u16(&mut gsub, 8); // subtable at Lookup+8 (LookupList+12)
    // LigatureSubstFormat1 at LookupList+12 (8 bytes)
    push_u16(&mut gsub, 1); // substFormat
    push_u16(&mut gsub, 8); // coverageOffset (LookupList+20)
    push_u16(&mut gsub, 1); // ligatureSetCount
    push_u16(&mut gsub, 14); // ligatureSetOffsets[0] (LookupList+26)
    // CoverageFormat1 at LookupList+20 (6 bytes)
    push_u16(&mut gsub, 1); // coverageFormat
    push_u16(&mut gsub, 1); // glyphCount
    push_u16(&mut gsub, 3); // glyphArray[0] = GID 3 ('f')
    // LigatureSet at LookupList+26 (4 bytes)
    push_u16(&mut gsub, 1); // ligatureCount
    push_u16(&mut gsub, 4); // ligatureOffsets[0] (LookupList+30)
    // Ligature at LookupList+30 (6 bytes)
    push_u16(&mut gsub, 7); // ligatureGlyph = GID 7 ('fi')
    push_u16(&mut gsub, 2); // componentCount = 2
    push_u16(&mut gsub, 4); // componentGlyphIDs[0] = GID 4 ('i')

    let ps = "OtShapingTest";
    let mut str_buf = Vec::new();
    for unit in ps.encode_utf16() {
        push_u16(&mut str_buf, unit);
    }
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, 2);
    push_u16(&mut name, 30);
    for name_id in [1u16, 6u16] {
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, name_id);
        push_u16(&mut name, u16::try_from(str_buf.len()).unwrap());
        push_u16(&mut name, 0);
    }
    name.extend_from_slice(&str_buf);

    let mut post = vec![0u8; 32];
    put_bytes(&mut post, 0, &0x0003_0000u32.to_be_bytes());

    let mut os2 = vec![0u8; 96];
    put_bytes(&mut os2, 0, &4u16.to_be_bytes());
    put_bytes(&mut os2, 4, &400u16.to_be_bytes());
    put_bytes(&mut os2, 62, &0x0040u16.to_be_bytes());
    put_bytes(&mut os2, 68, &800i16.to_be_bytes());
    put_bytes(&mut os2, 70, &(-200i16).to_be_bytes());
    put_bytes(&mut os2, 88, &700i16.to_be_bytes());

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"GSUB", gsub),
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"kern", kern),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let num_tables = u16::try_from(tables.len()).unwrap();
    let header_len = 12 + usize::from(num_tables) * 16;
    let mut sfnt = Vec::new();
    push_u32(&mut sfnt, 0x0001_0000);
    push_u16(&mut sfnt, num_tables);
    push_u16(&mut sfnt, 128);
    push_u16(&mut sfnt, 3);
    push_u16(&mut sfnt, 64);

    let mut offset = header_len;
    for (tag, data) in &tables {
        sfnt.extend_from_slice(tag);
        push_u32(&mut sfnt, 0);
        push_u32(&mut sfnt, u32::try_from(offset).unwrap());
        push_u32(&mut sfnt, u32::try_from(data.len()).unwrap());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        sfnt.extend_from_slice(data);
        while !sfnt.len().is_multiple_of(4) {
            sfnt.push(0);
        }
    }
    sfnt
}

#[test]
fn pdf_opentype_shaping_emits_tj_kerning_ligature_tounicode_and_w_advance_parity() {
    let ttf = build_opentype_test_ttf();
    let typography = ExportTypography::with_custom_ttf(&ttf).expect("parse synthetic OT font").without_fallbacks();
    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, ..PdfExportOptions::default() };

    let mut scene = ChartScene::new("ot-shape", "OT Shaping", 320.0, 200.0, None);
    for (y, text, anchor) in
        [(40.0, "VA", TextAnchor::End), (70.0, "AV", TextAnchor::End), (100.0, "fi", TextAnchor::Start), (130.0, "x\u{0304}", TextAnchor::Start)]
    {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(text),
            anchor_pt: PointPt::new(200.0, y),
            font_size_pt: 10.0,
            anchor,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }

    let pdf = render_pdf_with_typography(&scene, &opts, &typography, None).expect("render OT-shaped PDF");
    let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.7\n"], true).expect("parse OT-shaped PDF");
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");

    // 1. Kerning pair "VA" must emit a `TJ` array with positive kerning adjustment `120`.
    assert!(stream.contains(" 120 <") && stream.contains("] TJ\n"), "expected `120` kerning adjustment in TJ array:\n{stream}");

    // 2. Unkerned "AV" emits compact `Tj` (no unnecessary TJ adjustment).
    assert!(stream.contains("> Tj\n"), "expected compact Tj for unkerned runs:\n{stream}");

    // 3. `/ToUnicode` round-trips all 4 runs including `fi` ligature and `x\u{0304}` combining cluster!
    //    `x\u{0304}` splits across a `Ts` rise transition (`<x> Tj`, `0.62 Ts`, `[278 <macron> -278] TJ`, `0 Ts`)
    //    because `harfrust` synthesizes vertical + horizontal mark attachment offsets.
    let decoded = parsed.decode_page_text(0);
    assert_eq!(decoded, "VA|AV|fi|x|\u{0304}|", "ToUnicode round-trip mismatch:\n{decoded}\nstream:\n{stream}");
    assert!(stream.contains(" Ts\n") && stream.contains("0 Ts\n"), "expected GPOS/fallback mark Ts rise & restore:\n{stream}");

    // 4. Verify `fi` was shaped into a SINGLE ligature CID (4 hex chars before `> Tj`) mapped to `<00660069>`.
    let tu_maps = parsed.tounicode_maps_by_font_obj();
    let cmap = tu_maps.values().next().expect("Type0 ToUnicode CMap");
    let (&fi_cid, _) = cmap.iter().find(|(_, v)| v.as_str() == "fi").expect("expected single-CID 'fi' ligature entry in /ToUnicode");
    assert!(stream.contains(&format!("<{fi_cid:04X}> Tj\n")), "expected single ligature CID <{fi_cid:04X}> Tj in stream:\n{stream}");

    // 5. Verify `x\u{0304}` stayed selectable (zero vector outline paths emitted in the entire stream).
    assert!(!stream.contains(" m\n"), "covered combining mark x\\u0304 must stay selectable, not outline:\n{stream}");

    // 6. Verify `/W` advance parity:
    //    - CIDFontType2 `/W` records nominal hmtx widths (V=700, A=667, fi=560, x=556, macron=0).
    //    - End-anchored "VA" at x=200 has width (700 + 667 - 120) / 1000 * 10 = 12.47 pt -> tx = 187.53.
    //    - End-anchored "AV" at x=200 has width (667 + 700) / 1000 * 10 = 13.67 pt -> tx = 186.33.
    let cid_dict = parsed
        .objects
        .values()
        .find_map(|b| {
            let s = String::from_utf8_lossy(b);
            s.contains("/Subtype /CIDFontType2").then(|| s.into_owned())
        })
        .expect("CIDFontType2 dict");
    assert!(cid_dict.contains("/W [1 [700 667 560 556 0]]"), "unexpected nominal /W widths:\n{cid_dict}");
    let tm_xs: Vec<f64> = stream.lines().filter_map(|l| l.strip_suffix(" Tm")?.split_whitespace().nth(4)?.parse::<f64>().ok()).collect();
    assert!(tm_xs.len() >= 2, "expected Tm entries for VA and AV: {tm_xs:?}");
    let va_width = 200.0 - tm_xs[0];
    let av_width = 200.0 - tm_xs[1];
    assert!((va_width - 12.47).abs() < 0.02, "VA kerned width expected 12.47 pt, got {va_width}");
    assert!((av_width - 13.67).abs() < 0.02, "AV unkerned width expected 13.67 pt, got {av_width}");
    assert!(((av_width - va_width) - 1.20).abs() < 0.02, "VA must be narrower than AV by exact 120/1000 em (1.20 pt): av={av_width}, va={va_width}");
}

#[test]
fn pdf_bundled_font_shapes_combining_mark_and_tabular_ticks_selectably() {
    let typography = ExportTypography::bundled_only();
    if !typography.has_primary_face() {
        curvebook_testkit::Requirement::new("CURVEBOOK_REQUIRE_EXPORT_FONTS")
            .skip("pdf_bundled_font_shapes_combining_mark_and_tabular_ticks_selectably", "no bundled export fonts staged");
        return;
    }
    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, ..PdfExportOptions::default() };

    let mut scene = ChartScene::new("bundled-ot", "Bundled OT", 320.0, 200.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Value x\u{0304} VA To"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![RichSpan { font_family: Some(String::from("tabular")), ..RichSpan::plain("0123456789") }]),
        anchor_pt: PointPt::new(20.0, 90.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf = render_pdf_with_typography(&scene, &opts, typography, None).expect("render bundled OT PDF");
    let parsed = parse_pdf_strict(&pdf, &[b"%PDF-1.7\n"], true).expect("parse bundled OT PDF");
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let decoded = parsed.decode_page_text(0);

    // Liberation Sans GPOS mark positioning shifts `\u{0304}` vertically via a `Ts` rise/restore
    // transition (same as the synthetic-font test above), so `decode_page_text` splits the run at `Ts`.
    assert!(decoded.contains("Value x|\u{0304}| VA To|"), "bundled Liberation Sans must keep x\\u0304 selectable:\n{decoded}");
    assert!(stream.contains(" Ts\n") && stream.contains("0 Ts\n"), "expected GPOS mark Ts rise & restore:\n{stream}");
    assert!(decoded.contains("0123456789|"), "tabular ticks must round-trip via /ToUnicode:\n{decoded}");
    assert!(!stream.contains(" m\n"), "bundled Liberation Sans covers x\\u0304 without outline fallback:\n{stream}");
    let cid_id =
        parsed.objects.iter().find_map(|(&id, b)| String::from_utf8_lossy(b).contains("/Subtype /CIDFontType2").then_some(id)).expect("CIDFontType2");
    assert!(extract_pdf_int(&String::from_utf8_lossy(&parsed.objects[&cid_id]), "/DW ").is_some());
}

#[test]
fn pdf_inline_named_font_resolves_requested_face_and_warns_when_missing() {
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, SystemFontSet, build_minimal_truetype_font, parse_markup};

    let primary_bytes = build_minimal_truetype_font();
    let georgia_bytes = build_minimal_truetype_font();
    let runtime = SystemFontSet::from_sfnt_bytes(&[("Georgia", &georgia_bytes)]);
    let typo = ExportTypography::from_export_faces(&[("PrimarySans", &primary_bytes)]).with_fallbacks(runtime, SystemFontSet::cleanroom_only());
    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, outline_text: false, ..PdfExportOptions::default() };

    // 1. Named font available in runtime dir is drawn via outlines with /ActualText and zero warnings.
    let mut scene_found = ChartScene::new("named-found", "Named Found", 200.0, 100.0, None);
    scene_found.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<font=\"Georgia\">AV</font>"),
        anchor_pt: PointPt::new(20.0, 50.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut found_fb: Vec<ExportFallbackEvent> = Vec::new();
    let pdf_found = render_pdf_with_typography(&scene_found, &opts, &typo, Some(&mut found_fb)).expect("render named font pdf");
    let parsed_found = parse_pdf_strict(&pdf_found, &[b"%PDF-1.7\n"], true).expect("parse named font pdf");
    let stream_found = String::from_utf8(parsed_found.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    assert!(stream_found.contains(" m\n"), "named non-primary font must render Georgia outlines:\n{stream_found}");
    assert!(stream_found.contains("/ActualText <FEFF00410056>"), "outlined named font must retain /ActualText:\n{stream_found}");
    assert!(found_fb.is_empty(), "resolved requested font must not emit fallback warnings: {found_fb:?}");

    // 2. Missing named sans font (e.g. non-serif `MissingCustomSans`) must NOT silently stay in PrimarySans without warning.
    let mut scene_missing = ChartScene::new("named-missing", "Named Missing", 200.0, 100.0, None);
    scene_missing.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<font=\"MissingCustomSans\">AV</font>"),
        anchor_pt: PointPt::new(20.0, 50.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut missing_fb: Vec<ExportFallbackEvent> = Vec::new();
    let _pdf_missing = render_pdf_with_typography(&scene_missing, &opts, &typo, Some(&mut missing_fb)).expect("render missing font pdf");
    assert!(
        missing_fb.iter().any(|ev| matches!(&ev.source, FontFallbackSource::HostSystemFont { face_name } if face_name.contains("MissingCustomSans"))),
        "missing inline font family in PDF must emit fallback warning, got: {missing_fb:?}"
    );
}
