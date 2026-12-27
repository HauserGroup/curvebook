use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_text::metrics::build_minimal_truetype_font;

use super::{
    CLEANROOM_SANS_FALLBACK_FONT_NAME, FontDiscoveryConfig, MANDATORY_UI_AND_SCIENTIFIC_SYMBOLS, SYMBOL_FALLBACK_FONT_NAME, append_symbol_fallback,
    build_egui_font_definitions, build_egui_font_definitions_with_config, install_egui_fonts,
};

fn temp_fonts_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dir = std::env::temp_dir().join(format!("r15-fonts-test-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp fonts dir");
    dir
}

#[test]
fn runtime_font_discovery_covers_all_mandatory_symbols_in_proportional_and_mono() {
    let ctx = egui::Context::default();
    let report = install_egui_fonts(&ctx);
    assert!(report.symbol_fallback_loaded);
    assert!(report.cleanroom_sans_loaded);
    assert!(!report.proportional_chain.is_empty());
    assert!(!report.monospace_chain.is_empty());

    let mandatory_str: String = MANDATORY_UI_AND_SCIENTIFIC_SYMBOLS.iter().collect();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.ctx().fonts_mut(|fonts| {
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                let font_id = egui::FontId::new(13.0, family);
                for &ch in MANDATORY_UI_AND_SCIENTIFIC_SYMBOLS {
                    assert!(
                        fonts.has_glyph(&font_id, ch),
                        "egui font family {font_id:?} reported missing glyph for {ch:?} (U+{:04X})",
                        u32::from(ch)
                    );
                }
                assert!(fonts.has_glyphs(&font_id, &mandatory_str));
            }
            let galley = fonts.layout_no_wrap(mandatory_str.clone(), egui::FontId::proportional(13.0), egui::Color32::WHITE);
            assert!(galley.rect.width() > 0.0, "expected positive laid-out width for mandatory symbols");
        });
    })
    .drop_without_applying_deltas();
}

#[test]
fn cleanroom_headless_without_os_fonts_covers_ascii_and_all_mandatory_symbols() {
    let built =
        build_egui_font_definitions_with_config(&FontDiscoveryConfig { fonts_dir: None, include_os_fonts: false, include_bundled_fonts: false });
    assert_eq!(built.report.env_override_faces, 0);
    assert_eq!(built.report.os_faces, 0);
    assert_eq!(built.report.proportional_chain, vec![CLEANROOM_SANS_FALLBACK_FONT_NAME, SYMBOL_FALLBACK_FONT_NAME]);
    assert_eq!(built.report.monospace_chain, vec![CLEANROOM_SANS_FALLBACK_FONT_NAME, SYMBOL_FALLBACK_FONT_NAME]);

    let ctx = egui::Context::default();
    ctx.set_fonts(built.definitions);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.ctx().fonts_mut(|fonts| {
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                let id = egui::FontId::new(13.0, family);
                assert!(fonts.has_glyphs(&id, "ABCxyz0123 → ▾ ● ✓ ± ≤ ≥ μ χ²"));
            }
        });
    })
    .drop_without_applying_deltas();
}

#[test]
fn automatic_fallback_fires_when_primary_proportional_face_lacks_disclosure_triangle() {
    // 1. Confirm primary minimal sans SFNT on its own lacks '▾' (U+25BE), '→', '●', '✓', '≤', '≥', 'χ'.
    let mut primary_only = egui::FontDefinitions::empty();
    primary_only.font_data.insert(String::from("primary_sans"), Arc::new(egui::FontData::from_owned(build_minimal_truetype_font())));
    primary_only.families.insert(egui::FontFamily::Proportional, vec![String::from("primary_sans")]);

    let primary_ctx = egui::Context::default();
    primary_ctx.set_fonts(primary_only.clone());
    primary_ctx
        .run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                let id = egui::FontId::proportional(13.0);
                assert!(fonts.has_glyph(&id, 'A'));
                assert!(!fonts.has_glyph(&id, '▾'), "fixture precondition: primary face must lack U+25BE");
                assert!(!fonts.has_glyph(&id, '→'), "fixture precondition: primary face must lack U+2192");
            });
        })
        .drop_without_applying_deltas();

    // 2. Append CurveBook symbol fallback onto that custom primary-only definition.
    append_symbol_fallback(&mut primary_only);
    let fallback_ctx = egui::Context::default();
    fallback_ctx.set_fonts(primary_only);
    fallback_ctx
        .run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                let id = egui::FontId::proportional(13.0);
                assert!(fonts.has_glyph(&id, 'A'));
                for &ch in MANDATORY_UI_AND_SCIENTIFIC_SYMBOLS {
                    assert!(
                        fonts.has_glyph(&id, ch),
                        "automatic fallback failed to cover {ch:?} (U+{:04X}) when primary lacked U+25BE",
                        u32::from(ch)
                    );
                }
            });
        })
        .drop_without_applying_deltas();

    // 3. Also verify CURVEBOOK_FONTS_DIR override loading that same U+25BE-lacking face via fontdb.
    let dir = temp_fonts_dir("override-fallback");
    let fonts_sub = dir.join("fonts");
    std::fs::create_dir_all(&fonts_sub).expect("create fonts subdir");
    std::fs::write(fonts_sub.join("MinimalPrimary.ttf"), build_minimal_truetype_font()).expect("write minimal ttf");
    std::fs::write(fonts_sub.join("manifest.txt"), "# primary sans lacking U+25BE\nMinimalPrimary.ttf\n../escape.ttf\n").expect("write manifest");

    let built = build_egui_font_definitions_with_config(&FontDiscoveryConfig {
        fonts_dir: Some(dir.clone()),
        include_os_fonts: false,
        include_bundled_fonts: false,
    });
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(built.report.env_override_faces, 1);
    assert!(built.report.proportional_chain.first().is_some_and(|k| k.starts_with("tier_prop_")));
    assert_eq!(built.report.proportional_chain.last().map(String::as_str), Some(SYMBOL_FALLBACK_FONT_NAME));

    let env_ctx = egui::Context::default();
    env_ctx.set_fonts(built.definitions);
    env_ctx
        .run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                let id = egui::FontId::proportional(13.0);
                assert!(fonts.has_glyphs(&id, "IC50 → ▾ ● ✓ ± ≤ ≥ μ χ²"));
            });
        })
        .drop_without_applying_deltas();
}

#[test]
fn default_build_preserves_zero_bundled_binary_invariant() {
    let built = build_egui_font_definitions();
    if !cfg!(feature = "bundled-fonts") || curvebook_text::UI_FONTS.is_empty() {
        assert_eq!(built.report.bundled_faces, 0);
    }
}

#[test]
fn bold_section_heading_uses_bold_face_or_14pt_fallback() {
    let headless =
        build_egui_font_definitions_with_config(&FontDiscoveryConfig { fonts_dir: None, include_os_fonts: false, include_bundled_fonts: false });
    assert!(!headless.report.bold_face_loaded);
    let headless_ctx = egui::Context::default();
    super::install_font_definitions(&headless_ctx, headless.definitions);
    let tokens = crate::egui_shell::Tokens::default();
    assert_eq!(super::section_heading_font_id(&headless_ctx, &tokens), egui::FontId::proportional(14.0));

    let host = build_egui_font_definitions();
    let host_ctx = egui::Context::default();
    let report = install_egui_fonts(&host_ctx);
    assert_eq!(report.bold_face_loaded, host.report.bold_face_loaded);
    if report.bold_face_loaded {
        assert_eq!(
            super::section_heading_font_id(&host_ctx, &tokens),
            egui::FontId::new(13.0, egui::FontFamily::Name(std::sync::Arc::from(super::BOLD_FONT_FAMILY)))
        );
    } else {
        assert_eq!(super::section_heading_font_id(&host_ctx, &tokens), egui::FontId::proportional(14.0));
    }
}

#[test]
fn runtime_digit_width_check_selects_aligned_numeral_font_family() {
    // Minimal cleanroom fallback TTF has uniform glyph advance widths across ASCII '0'..='9'.
    let minimal = build_minimal_truetype_font();
    assert!(super::face_has_uniform_ascii_digits(&minimal, 0));
    assert!(!super::face_has_uniform_ascii_digits(b"not-a-font", 0));

    let ctx = egui::Context::default();
    let report = install_egui_fonts(&ctx);
    let tokens = crate::egui_shell::Tokens::default();
    assert!(super::has_aligned_numeral_font(&ctx));
    assert_eq!(
        super::aligned_numeral_font_id(&ctx, &tokens),
        egui::FontId::new(13.0, egui::FontFamily::Name(std::sync::Arc::from(super::ALIGNED_NUMERAL_FONT_FAMILY)))
    );
    // Verify all ASCII digits lay out with uniform advance width in the resolved numeral family.
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let num_font = super::aligned_numeral_font_id(ui.ctx(), &tokens);
        let mut widths = Vec::new();
        ui.ctx().fonts_mut(|fonts| {
            for d in '0'..='9' {
                let g = fonts.layout_no_wrap(d.to_string(), num_font.clone(), egui::Color32::WHITE);
                widths.push(g.rect.width());
            }
        });
        let min_w = widths.iter().copied().fold(f32::INFINITY, f32::min);
        let max_w = widths.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((max_w - min_w) <= 0.5, "aligned numeral family ({:?}) produced uneven digit widths: {widths:?}", report.numeral_font_strategy);
    })
    .drop_without_applying_deltas();
}

#[test]
fn manifest_font_loading_rejects_traversal_absolute_and_escaping_symlinks() {
    let root = std::env::temp_dir().join(format!("curvebook-font-manifest-sec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let bundle_dir = root.join("bundle");
    let fonts_dir = bundle_dir.join("fonts");
    let outside_dir = root.join("outside");
    std::fs::create_dir_all(&fonts_dir).expect("create fonts dir");
    std::fs::create_dir_all(&outside_dir).expect("create outside dir");

    let minimal_ttf = build_minimal_truetype_font();
    let outside_font = outside_dir.join("escaped.ttf");
    std::fs::write(&outside_font, &minimal_ttf).expect("write outside font");

    let manifest_lines = {
        #[cfg(unix)]
        let mut lines =
            vec![String::from("../../outside/escaped.ttf"), outside_font.to_string_lossy().into_owned(), String::from("./../../outside/escaped.ttf")];
        #[cfg(not(unix))]
        let lines =
            vec![String::from("../../outside/escaped.ttf"), outside_font.to_string_lossy().into_owned(), String::from("./../../outside/escaped.ttf")];

        #[cfg(unix)]
        {
            let link_path = fonts_dir.join("escape_link.ttf");
            std::os::unix::fs::symlink(&outside_font, &link_path).expect("create symlink");
            lines.push(String::from("escape_link.ttf"));
        }
        lines
    };

    std::fs::write(fonts_dir.join("manifest.txt"), manifest_lines.join("\n")).expect("write manifest");

    let mut db = fontdb::Database::new();
    let mut ids = Vec::new();
    super::load_dir_into_db(&bundle_dir, &mut db, &mut ids);
    assert!(ids.is_empty(), "manifest traversal/escape entries must not load fonts outside base_dir; loaded={ids:?}");

    // Valid in-directory entry still loads cleanly.
    let inside_font = fonts_dir.join("safe.ttf");
    std::fs::write(&inside_font, &minimal_ttf).expect("write safe font");
    std::fs::write(fonts_dir.join("manifest.txt"), "safe.ttf\n").expect("write safe manifest");
    super::load_dir_into_db(&bundle_dir, &mut db, &mut ids);
    assert!(!ids.is_empty(), "valid relative in-dir manifest entry must load");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn r20_13_macos_symbol_fallback_precedes_apple_symbols_and_scales_apple_symbols() {
    const {
        assert!(super::SHORTCUT_PILL_FONT_PT >= 11.5 && super::SHORTCUT_PILL_FONT_PT <= 12.0, "shortcut pill font must be 11.5-12.0 pt");
    }
    let sys_pos = super::OS_SYMBOL_FAMILIES.iter().position(|&f| f == "System Font").expect("System Font in OS_SYMBOL_FAMILIES");
    let lucida_pos = super::OS_SYMBOL_FAMILIES.iter().position(|&f| f == "Lucida Grande").expect("Lucida Grande in OS_SYMBOL_FAMILIES");
    let apple_pos = super::OS_SYMBOL_FAMILIES.iter().position(|&f| f == "Apple Symbols").expect("Apple Symbols in OS_SYMBOL_FAMILIES");
    assert!(sys_pos < apple_pos && lucida_pos < apple_pos, "System Font and Lucida Grande must precede Apple Symbols");

    let built = build_egui_font_definitions();
    if cfg!(target_os = "macos") {
        let prop_chain = &built.report.proportional_chain;
        let mono_chain = &built.report.monospace_chain;
        assert!(
            prop_chain.first().is_some_and(|k| k.starts_with("os_proportional_") && (k.contains("sf") || k.contains("system_font"))),
            "expected macOS system font (.SF NS / System Font) as primary proportional face, chain={prop_chain:?}"
        );
        let apple_idx = prop_chain.iter().position(|k| k.contains("apple_symbols")).expect("Apple Symbols in proportional chain");
        let sys_idx = prop_chain
            .iter()
            .position(|k| k.starts_with("os_symbol_0_") || k.starts_with("os_symbol_1_"))
            .expect("System Font or Lucida Grande in proportional chain");
        assert!(sys_idx < apple_idx, "System Font / Lucida Grande must precede Apple Symbols in proportional chain: {prop_chain:?}");

        let mono_apple_idx = mono_chain.iter().position(|k| k.contains("apple_symbols")).expect("Apple Symbols in monospace chain");
        let mono_sys_idx = mono_chain
            .iter()
            .position(|k| k.starts_with("os_symbol_0_") || k.starts_with("os_symbol_1_"))
            .expect("System Font or Lucida Grande in monospace chain");
        assert!(mono_sys_idx < mono_apple_idx, "System Font / Lucida Grande must precede Apple Symbols in monospace chain: {mono_chain:?}");

        let apple_key = &prop_chain[apple_idx];
        let apple_data = built.definitions.font_data.get(apple_key).expect("Apple Symbols font data");
        assert!(apple_data.tweak.scale >= 1.2, "expected Apple Symbols FontTweak scale >= 1.2, got {}", apple_data.tweak.scale);

        let ctx = egui::Context::default();
        super::install_font_definitions(&ctx, built.definitions);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    let id = egui::FontId::new(super::SHORTCUT_PILL_FONT_PT, family);
                    for ch in ['⌘', '⇧', '⌥', '⌃'] {
                        assert!(fonts.has_glyph(&id, ch), "missing macOS modifier `{ch}` in {id:?}");
                    }
                }
            });
        })
        .drop_without_applying_deltas();
    }
}

fn patch_sfnt_tables(base: &[u8], replacements: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let num_tables = usize::from(u16::from_be_bytes([base[4], base[5]]));
    let mut tables: std::collections::BTreeMap<[u8; 4], Vec<u8>> = std::collections::BTreeMap::new();
    for idx in 0..num_tables {
        let rec = 12 + idx * 16;
        let tag = [base[rec], base[rec + 1], base[rec + 2], base[rec + 3]];
        let off = u32::from_be_bytes([base[rec + 8], base[rec + 9], base[rec + 10], base[rec + 11]]) as usize;
        let len = u32::from_be_bytes([base[rec + 12], base[rec + 13], base[rec + 14], base[rec + 15]]) as usize;
        tables.insert(tag, base[off..off + len].to_vec());
    }
    for (tag, payload) in replacements {
        tables.insert(*tag, payload.clone());
    }
    let n = tables.len() as u16;
    let mut search_range = 16u16;
    let mut entry_selector = 0u16;
    while search_range * 2 <= n * 16 {
        search_range *= 2;
        entry_selector += 1;
    }
    let range_shift = n * 16 - search_range;
    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    let dir_end = 12 + tables.len() * 16;
    let mut offset = dir_end;
    for (tag, payload) in &tables {
        let padded = (payload.len() + 3) & !3;
        let mut sum = 0u32;
        for chunk in payload.chunks(4) {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        offset += padded;
    }
    for payload in tables.values() {
        out.extend_from_slice(payload);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

fn build_name_table_for_family(family: &str) -> Vec<u8> {
    let mut utf16 = Vec::with_capacity(family.len() * 2);
    for unit in family.encode_utf16() {
        utf16.extend_from_slice(&unit.to_be_bytes());
    }
    let entries = [(1u16, utf16.clone()), (2u16, b"\x00R\x00e\x00g\x00u\x00l\x00a\x00r".to_vec()), (6u16, utf16)];
    let count = entries.len() as u16;
    let string_offset = 6 + count * 12;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&string_offset.to_be_bytes());
    let mut str_buf = Vec::new();
    for (name_id, bytes) in &entries {
        out.extend_from_slice(&3u16.to_be_bytes()); // Windows
        out.extend_from_slice(&1u16.to_be_bytes()); // Unicode BMP
        out.extend_from_slice(&0x0409u16.to_be_bytes()); // en-US
        out.extend_from_slice(&name_id.to_be_bytes());
        out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        out.extend_from_slice(&(str_buf.len() as u16).to_be_bytes());
        str_buf.extend_from_slice(bytes);
    }
    out.extend_from_slice(&str_buf);
    out
}

fn build_fvar_wght_opsz_table() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1u16.to_be_bytes()); // majorVersion
    out.extend_from_slice(&0u16.to_be_bytes()); // minorVersion
    out.extend_from_slice(&16u16.to_be_bytes()); // axesArrayOffset
    out.extend_from_slice(&2u16.to_be_bytes()); // reserved
    out.extend_from_slice(&2u16.to_be_bytes()); // axisCount
    out.extend_from_slice(&20u16.to_be_bytes()); // axisSize
    out.extend_from_slice(&0u16.to_be_bytes()); // instanceCount
    out.extend_from_slice(&12u16.to_be_bytes()); // instanceSize
    let fixed = |v: i32| -> [u8; 4] { (v << 16).to_be_bytes() };
    // wght: 100..900, default 400
    out.extend_from_slice(b"wght");
    out.extend_from_slice(&fixed(100));
    out.extend_from_slice(&fixed(400));
    out.extend_from_slice(&fixed(900));
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&256u16.to_be_bytes());
    // opsz: 8..36, default 14
    out.extend_from_slice(b"opsz");
    out.extend_from_slice(&fixed(8));
    out.extend_from_slice(&fixed(14));
    out.extend_from_slice(&fixed(36));
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&257u16.to_be_bytes());
    out
}

fn build_named_variable_ttf(family: &str, ascender: i16, descender: i16, cap_height: i16) -> Vec<u8> {
    let base = build_minimal_truetype_font();
    let num_tables = usize::from(u16::from_be_bytes([base[4], base[5]]));
    let mut hhea = Vec::new();
    let mut os2 = Vec::new();
    for idx in 0..num_tables {
        let rec = 12 + idx * 16;
        let tag = [base[rec], base[rec + 1], base[rec + 2], base[rec + 3]];
        let off = u32::from_be_bytes([base[rec + 8], base[rec + 9], base[rec + 10], base[rec + 11]]) as usize;
        let len = u32::from_be_bytes([base[rec + 12], base[rec + 13], base[rec + 14], base[rec + 15]]) as usize;
        if &tag == b"hhea" {
            hhea = base[off..off + len].to_vec();
        } else if &tag == b"OS/2" {
            os2 = base[off..off + len].to_vec();
        }
    }
    hhea[4..6].copy_from_slice(&ascender.to_be_bytes());
    hhea[6..8].copy_from_slice(&descender.to_be_bytes());
    hhea[8..10].copy_from_slice(&0i16.to_be_bytes());
    if os2.len() >= 90 {
        // Clear USE_TYPO_METRICS (bit 7 of fsSelection at offset 62..64) so skrifa uses hhea line metrics.
        let fs_sel = u16::from_be_bytes([os2[62], os2[63]]) & !(1 << 7);
        os2[62..64].copy_from_slice(&fs_sel.to_be_bytes());
        os2[88..90].copy_from_slice(&cap_height.to_be_bytes());
    }
    patch_sfnt_tables(
        &base,
        &[(*b"name", build_name_table_for_family(family)), (*b"hhea", hhea), (*b"OS/2", os2), (*b"fvar", build_fvar_wght_opsz_table())],
    )
}

#[test]
fn v5_8_variable_face_registers_wght_400_and_590_semibold_with_opsz() {
    let var_ttf = build_named_variable_ttf("TestVariableSans", 950, -250, 700);
    let mut db = fontdb::Database::new();
    let os_ids = db.load_font_source(fontdb::Source::Binary(Arc::new(var_ttf)));
    assert_eq!(os_ids.len(), 1);
    let built = super::assemble_font_definitions_for_platform(
        &db,
        &[],
        &[],
        &os_ids,
        super::FontDiscoveryReport { os_faces: 1, ..Default::default() },
        super::TargetFontPlatform::MacOs,
    );
    assert!(built.report.bold_face_loaded, "variable face must populate BOLD_FONT_FAMILY");

    let prop_key = built.report.proportional_chain.first().expect("primary proportional key");
    let prop_data = built.definitions.font_data.get(prop_key).expect("primary font data");
    assert_eq!(prop_data.tweak.coords, egui::epaint::text::VariationCoords::new([(b"wght", 400.0), (b"opsz", 13.0)]));

    let bold_chain = built.definitions.families.get(&egui::FontFamily::Name(Arc::from(super::BOLD_FONT_FAMILY))).expect("bold chain");
    let bold_key = bold_chain.first().expect("bold key");
    assert_ne!(bold_key, prop_key, "Semibold instance must register a distinct FontData key");
    let bold_data = built.definitions.font_data.get(bold_key).expect("bold font data");
    assert_eq!(bold_data.tweak.coords, egui::epaint::text::VariationCoords::new([(b"wght", 590.0), (b"opsz", 13.0)]));

    let ctx = egui::Context::default();
    super::install_font_definitions(&ctx, built.definitions);
    let tokens = crate::egui_shell::Tokens::default();
    assert_eq!(super::section_heading_font_id(&ctx, &tokens), egui::FontId::new(13.0, egui::FontFamily::Name(Arc::from(super::BOLD_FONT_FAMILY))));
}

#[test]
fn v5_8_bundled_tier_never_precedes_system_face_on_macos_or_windows() {
    let mut db = fontdb::Database::new();
    let mac_os = db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf(".SF NS", 950, -250, 700))));
    let win_var = db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf("Segoe UI Variable Text", 1070, -290, 700))));
    let win_static = db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf("Segoe UI", 1070, -290, 700))));
    let bundled = db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf("BundledOflSans", 950, -250, 700))));

    // Windows picks Segoe UI Variable Text over Segoe UI and ahead of bundled.
    let win_built = super::assemble_font_definitions_for_platform(
        &db,
        &[],
        &bundled,
        &[win_static[0], win_var[0]],
        super::FontDiscoveryReport { bundled_faces: 1, os_faces: 2, ..Default::default() },
        super::TargetFontPlatform::Windows,
    );
    let win_primary = win_built.report.proportional_chain.first().expect("win primary");
    assert!(win_primary.starts_with("os_proportional_") && win_primary.contains("variable"), "expected Segoe UI Variable Text first: {win_built:?}");
    let win_os_idx = win_built.report.proportional_chain.iter().position(|k| k.starts_with("os_proportional_")).unwrap();
    let win_bundled_idx = win_built.report.proportional_chain.iter().position(|k| k.starts_with("tier_prop_")).unwrap();
    assert!(win_os_idx < win_bundled_idx, "bundled face must follow Windows system face: {:?}", win_built.report.proportional_chain);

    // macOS picks .SF NS ahead of bundled.
    let mac_built = super::assemble_font_definitions_for_platform(
        &db,
        &[],
        &bundled,
        &mac_os,
        super::FontDiscoveryReport { bundled_faces: 1, os_faces: 1, ..Default::default() },
        super::TargetFontPlatform::MacOs,
    );
    let mac_os_idx = mac_built.report.proportional_chain.iter().position(|k| k.starts_with("os_proportional_")).unwrap();
    let mac_bundled_idx = mac_built.report.proportional_chain.iter().position(|k| k.starts_with("tier_prop_")).unwrap();
    assert!(mac_os_idx < mac_bundled_idx, "bundled face must follow macOS system face: {:?}", mac_built.report.proportional_chain);

    // Linux prefers bundled OFL face ahead of fontdb system sans.
    let linux_os = db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf("Noto Sans", 950, -250, 700))));
    let linux_built = super::assemble_font_definitions_for_platform(
        &db,
        &[],
        &bundled,
        &linux_os,
        super::FontDiscoveryReport { bundled_faces: 1, os_faces: 1, ..Default::default() },
        super::TargetFontPlatform::Linux,
    );
    let lin_bundled_idx = linux_built.report.proportional_chain.iter().position(|k| k.starts_with("tier_prop_")).unwrap();
    let lin_os_idx = linux_built.report.proportional_chain.iter().position(|k| k.starts_with("os_proportional_")).unwrap();
    assert!(lin_bundled_idx < lin_os_idx, "Linux bundled OFL face must precede fontdb system sans: {:?}", linux_built.report.proportional_chain);
}

#[test]
fn v5_8_cap_height_centering_adjusts_asymmetric_metrics_only() {
    let symmetric = build_named_variable_ttf("SymSans", 950, -250, 700);
    let sym_off = super::cap_height_y_offset_factor(&symmetric, 0, &[]);
    assert!(sym_off.abs() < 1e-4, "symmetric metrics should need zero offset, got {sym_off}");

    // Top-heavy ascender (1080 vs -250, cap_height 700): cap center is 0.065 em below line-box center.
    let top_heavy = build_named_variable_ttf("WinLikeSans", 1080, -250, 700);
    let shift = super::cap_height_y_offset_factor(&top_heavy, 0, &[]);
    assert!((shift - (-0.065)).abs() < 1e-4, "expected -0.065 em shift to centre cap height, got {shift}");
}

#[test]
fn cjk_locale_precedence_reorders_fallback_families() {
    use super::{CjkFontPrecedence, assemble_font_definitions_for_platform_and_precedence, os_cjk_families_for};

    assert_eq!(CjkFontPrecedence::from_locale("ja"), CjkFontPrecedence::Japanese);
    assert_eq!(CjkFontPrecedence::from_locale("ja-JP"), CjkFontPrecedence::Japanese);
    assert_eq!(CjkFontPrecedence::from_locale("zh-TW"), CjkFontPrecedence::TraditionalChinese);
    assert_eq!(CjkFontPrecedence::from_locale("zh_Hant"), CjkFontPrecedence::TraditionalChinese);
    assert_eq!(CjkFontPrecedence::from_locale("zh-HK"), CjkFontPrecedence::TraditionalChinese);
    assert_eq!(CjkFontPrecedence::from_locale("zh-CN"), CjkFontPrecedence::SimplifiedChinese);
    assert_eq!(CjkFontPrecedence::from_locale("zh-Hans"), CjkFontPrecedence::SimplifiedChinese);
    assert_eq!(CjkFontPrecedence::from_locale("zh"), CjkFontPrecedence::SimplifiedChinese);
    assert_eq!(CjkFontPrecedence::from_locale("ko"), CjkFontPrecedence::Korean);
    assert_eq!(CjkFontPrecedence::from_locale("ko-KR"), CjkFontPrecedence::Korean);
    assert_eq!(CjkFontPrecedence::from_locale("en"), CjkFontPrecedence::Default);
    assert_eq!(CjkFontPrecedence::from_locale("de-DE"), CjkFontPrecedence::Default);

    // Verify per-locale family slices put the locale's own script family first.
    assert_eq!(os_cjk_families_for(CjkFontPrecedence::Japanese).first(), Some(&"Hiragino Sans"));
    assert_eq!(os_cjk_families_for(CjkFontPrecedence::TraditionalChinese).first(), Some(&"PingFang TC"));
    assert_eq!(os_cjk_families_for(CjkFontPrecedence::SimplifiedChinese).first(), Some(&"PingFang SC"));
    assert_eq!(os_cjk_families_for(CjkFontPrecedence::Korean).first(), Some(&"Apple SD Gothic Neo"));

    // Build an in-memory fontdb with a primary sans face plus all four regional Noto Sans CJK
    // families and verify actual chain order.
    let mut db = fontdb::Database::new();
    let mut os_ids = Vec::new();
    for fam in ["Noto Sans", "Noto Sans CJK JP", "Noto Sans CJK SC", "Noto Sans CJK TC", "Noto Sans CJK KR"] {
        os_ids.extend(db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf(fam, 950, -250, 700)))));
    }

    let first_cjk_for = |prec: CjkFontPrecedence| -> String {
        let built = assemble_font_definitions_for_platform_and_precedence(
            &db,
            &[],
            &[],
            &os_ids,
            super::FontDiscoveryReport { os_faces: os_ids.len(), ..Default::default() },
            super::TargetFontPlatform::Linux,
            prec,
        );
        built.report.proportional_chain.into_iter().find(|k| k.starts_with("os_cjk_")).expect("expected an os_cjk_ face in proportional_chain")
    };
    assert!(first_cjk_for(CjkFontPrecedence::Japanese).contains("noto_sans_cjk_jp"));
    assert!(first_cjk_for(CjkFontPrecedence::SimplifiedChinese).contains("noto_sans_cjk_sc"));
    assert!(first_cjk_for(CjkFontPrecedence::TraditionalChinese).contains("noto_sans_cjk_tc"));
    assert!(first_cjk_for(CjkFontPrecedence::Korean).contains("noto_sans_cjk_kr"));

    // Windows CJK precedence: zh-TW picks Microsoft JhengHei ahead of Microsoft YaHei (`CB-1989`).
    let mut win_db = fontdb::Database::new();
    let mut win_os_ids = Vec::new();
    for fam in ["Segoe UI", "Microsoft YaHei", "Microsoft JhengHei"] {
        win_os_ids.extend(win_db.load_font_source(fontdb::Source::Binary(Arc::new(build_named_variable_ttf(fam, 950, -250, 700)))));
    }
    let first_win_cjk = |prec: CjkFontPrecedence| -> String {
        let built = assemble_font_definitions_for_platform_and_precedence(
            &win_db,
            &[],
            &[],
            &win_os_ids,
            super::FontDiscoveryReport { os_faces: win_os_ids.len(), ..Default::default() },
            super::TargetFontPlatform::Windows,
            prec,
        );
        built.report.proportional_chain.into_iter().find(|k| k.starts_with("os_cjk_")).expect("expected a Windows os_cjk_ face")
    };
    assert!(first_win_cjk(CjkFontPrecedence::TraditionalChinese).contains("microsoft_jhenghei"));
    assert!(first_win_cjk(CjkFontPrecedence::SimplifiedChinese).contains("microsoft_yahei"));
}

#[test]
fn follow_locale_is_memoized_by_cjk_precedence_group() {
    use super::follow_locale;

    // Verify follow_locale is memoized in ctx.data_mut by CjkFontPrecedence group.
    let ctx = egui::Context::default();
    super::install_default_egui_fonts_cached(&ctx);
    assert!(!follow_locale(&ctx, "en"), "en matches initial Default precedence and must be a no-op");
    assert!(!follow_locale(&ctx, "de"), "de shares Default precedence and must be a no-op");
    assert!(follow_locale(&ctx, "ja"), "switching to ja must reinstall font definitions");
    assert!(!follow_locale(&ctx, "ja-JP"), "repeated ja-JP must be a no-op");
    assert!(follow_locale(&ctx, "zh-TW"), "switching to zh-TW must reinstall font definitions");
    assert!(!follow_locale(&ctx, "zh-HK"), "zh-HK shares TraditionalChinese group and must be a no-op");
    assert!(follow_locale(&ctx, "zh-CN"), "switching to zh-CN must reinstall font definitions");
    assert!(follow_locale(&ctx, "ko"), "switching to ko must reinstall font definitions");
    assert!(follow_locale(&ctx, "en"), "switching back to en must reinstall font definitions");
}

#[test]
fn follow_locale_preserves_primary_ttf_override_across_cjk_switches() {
    use super::{CjkFontPrecedence, definitions_for_follow_locale, follow_locale, install_font_definitions_with_ttf_override};

    let ctx = egui::Context::default();
    let base_defs = super::default_egui_font_definitions_cached();
    let ov_font = Arc::new(egui::FontData::from_owned(build_minimal_truetype_font()));
    install_font_definitions_with_ttf_override(&ctx, base_defs.clone(), Some((String::from("cli-ttf-override"), ov_font)));

    let measure_iw = |c: &egui::Context| -> (f32, f32) {
        let mut wi = 0.0_f32;
        let mut ww = 0.0_f32;
        c.run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|f| {
                let id = egui::FontId::proportional(13.0);
                wi = f.glyph_width(&id, 'i');
                ww = f.glyph_width(&id, 'W');
            });
        })
        .drop_without_applying_deltas();
        (wi, ww)
    };

    let (init_i, init_w) = measure_iw(&ctx);
    assert!(init_i > 0.0 && init_w > 0.0, "override must measure positive glyph widths: {init_i} vs {init_w}");

    for locale in ["ja", "zh-TW", "zh-CN", "ko", "en"] {
        let target = CjkFontPrecedence::from_locale(locale);
        let (defs, _, _) = definitions_for_follow_locale(&ctx, target);
        assert!(defs.font_data.contains_key("cli-ttf-override"), "missing cli-ttf-override font_data for {locale}");
        assert_eq!(
            defs.families.get(&egui::FontFamily::Proportional).and_then(|v| v.first()).map(String::as_str),
            Some("cli-ttf-override"),
            "Proportional must keep cli-ttf-override at index 0 for {locale}"
        );
        assert_eq!(
            defs.families.get(&egui::FontFamily::Monospace).and_then(|v| v.first()).map(String::as_str),
            Some("cli-ttf-override"),
            "Monospace must keep cli-ttf-override at index 0 for {locale}"
        );
        assert!(follow_locale(&ctx, locale), "switching to {locale} must update CJK precedence");
        let (wi, ww) = measure_iw(&ctx);
        assert!((wi - init_i).abs() < 1e-3 && (ww - init_w).abs() < 1e-3, "follow_locale({locale}) dropped cli-ttf-override: ({wi}, {ww})");
    }

    // Reinstalling without an override clears the remembered override.
    super::install_font_definitions(&ctx, base_defs);
    let (cleared_defs, _, _) = definitions_for_follow_locale(&ctx, CjkFontPrecedence::Japanese);
    assert!(!cleared_defs.font_data.contains_key("cli-ttf-override"));
}

fn rename_glyf_to_hvgl(base: &[u8]) -> Vec<u8> {
    let num_tables = usize::from(u16::from_be_bytes([base[4], base[5]]));
    let mut tables: std::collections::BTreeMap<[u8; 4], Vec<u8>> = std::collections::BTreeMap::new();
    for idx in 0..num_tables {
        let rec = 12 + idx * 16;
        let tag = [base[rec], base[rec + 1], base[rec + 2], base[rec + 3]];
        let off = u32::from_be_bytes([base[rec + 8], base[rec + 9], base[rec + 10], base[rec + 11]]) as usize;
        let len = u32::from_be_bytes([base[rec + 12], base[rec + 13], base[rec + 14], base[rec + 15]]) as usize;
        let new_tag = if &tag == b"glyf" { *b"hvgl" } else { tag };
        tables.insert(new_tag, base[off..off + len].to_vec());
    }
    let n = tables.len() as u16;
    let mut search_range = 16u16;
    let mut entry_selector = 0u16;
    while search_range * 2 <= n * 16 {
        search_range *= 2;
        entry_selector += 1;
    }
    let range_shift = n * 16 - search_range;
    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    let mut offset = 12 + tables.len() * 16;
    for (tag, payload) in &tables {
        let padded = (payload.len() + 3) & !3;
        let mut sum = 0u32;
        for chunk in payload.chunks(4) {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        offset += padded;
    }
    for payload in tables.values() {
        out.extend_from_slice(payload);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

#[test]
fn egui_font_assembly_skips_hvgl_only_pingfang_and_falls_through_to_hiragino() {
    use super::{CjkFontPrecedence, assemble_font_definitions_for_platform_and_precedence};

    let sf_ns = build_named_variable_ttf(".SF NS", 950, -250, 700);
    let pingfang_hvgl = rename_glyf_to_hvgl(&build_named_variable_ttf("PingFang SC", 950, -250, 700));
    let hiragino_valid = build_named_variable_ttf("Hiragino Sans GB", 950, -250, 700);

    assert!(!curvebook_text::sfnt_face_has_vector_outlines(&pingfang_hvgl, 0));
    assert!(curvebook_text::sfnt_face_has_vector_outlines(&hiragino_valid, 0));

    let mut db = fontdb::Database::new();
    let mut os_ids = Vec::new();
    os_ids.extend(db.load_font_source(fontdb::Source::Binary(Arc::new(sf_ns))));
    os_ids.extend(db.load_font_source(fontdb::Source::Binary(Arc::new(pingfang_hvgl))));
    os_ids.extend(db.load_font_source(fontdb::Source::Binary(Arc::new(hiragino_valid))));
    assert_eq!(os_ids.len(), 3, "fontdb must catalog all three faces so assembly enforces outline filtering");

    let built = assemble_font_definitions_for_platform_and_precedence(
        &db,
        &[],
        &[],
        &os_ids,
        super::FontDiscoveryReport { os_faces: os_ids.len(), ..Default::default() },
        super::TargetFontPlatform::MacOs,
        CjkFontPrecedence::SimplifiedChinese,
    );

    assert!(
        !built.definitions.font_data.keys().any(|k| k.contains("pingfang")),
        "hvgl-only PingFang SC must never be inserted into egui font_data: {:?}",
        built.definitions.font_data.keys().collect::<Vec<_>>()
    );
    assert!(
        !built.report.proportional_chain.iter().any(|k| k.contains("pingfang")),
        "hvgl-only PingFang SC must not appear in proportional chain: {:?}",
        built.report.proportional_chain
    );
    assert!(
        !built.report.monospace_chain.iter().any(|k| k.contains("pingfang")),
        "hvgl-only PingFang SC must not appear in monospace chain: {:?}",
        built.report.monospace_chain
    );

    let first_cjk = built
        .report
        .proportional_chain
        .iter()
        .find(|k| k.starts_with("os_cjk_"))
        .expect("expected valid Hiragino Sans GB CJK fallback in proportional chain");
    assert!(first_cjk.contains("hiragino_sans_gb"), "expected fallthrough to Hiragino Sans GB, got {first_cjk}");
    assert!(
        built.report.monospace_chain.iter().any(|k| k.contains("hiragino_sans_gb")),
        "expected Hiragino Sans GB in monospace chain: {:?}",
        built.report.monospace_chain
    );
}
