//! Unit tests for the localization catalog, regional presets, and command coverage helpers.

use curvebook_math::{AxisScale, PValueFormat};

use super::{
    EN_STRINGS, KEYS, LOCALES, LocalePreset, MAX_UNPACKED_CATALOG_BYTES, PACKED_LOCALES, catalog_len, iter_locale_entries, normalize_locale,
    synonym_for_locale, tr, try_tr, try_tr_command, try_tr_synonym, unpack_deflate_column, verify_command_catalog_coverage,
    verify_untranslated_report_for_commands,
};

#[test]
fn placeholder_tokens_compare_as_multisets() {
    assert_eq!(super::placeholder_tokens("Fits in {k} of {n} ({names})"), vec!["k", "n", "names"]);
    assert_eq!(super::placeholder_tokens("{n} décimales"), vec!["n"]);
    assert_ne!(super::placeholder_tokens("{n} of {n}"), super::placeholder_tokens("{n}"));
    assert_ne!(super::placeholder_tokens("in {name}"), super::placeholder_tokens("in {nom}"));
    assert!(super::placeholder_tokens("no tokens, { spaced }, {Upper}, unclosed {k").is_empty());
    assert_eq!(super::placeholder_tokens("{foo {count}"), vec!["count"]);
    assert_eq!(super::placeholder_tokens("{a {b {col1} and {x_2}"), vec!["col1", "x_2"]);
    assert_eq!(super::placeholder_tokens("{{name}}"), vec!["name"]);
    assert!(super::placeholder_tokens("{123} {1col}").is_empty());
}

#[test]
fn locale_normalization_and_presets_work_without_panics() {
    assert_eq!(normalize_locale("pt_br"), "pt-BR");
    assert_eq!(normalize_locale("zh-Hant-TW"), "zh-TW");
    assert_eq!(normalize_locale("zh_CN"), "zh-CN");
    assert_eq!(normalize_locale("it-IT"), "it");
    assert_eq!(normalize_locale("nl_BE"), "nl");
    assert_eq!(normalize_locale("pl-PL"), "pl");
    assert_eq!(normalize_locale("ru_RU"), "ru");
    assert_eq!(normalize_locale("tr-TR"), "tr");
    assert_eq!(normalize_locale("da-DK"), "da");
    assert_eq!(normalize_locale("ar-EG"), "ar");
    assert_eq!(normalize_locale("he_IL"), "he");
    assert_eq!(normalize_locale("iw"), "he");
    assert_eq!(normalize_locale("unknown-XX"), "en");

    let de = LocalePreset::for_locale("de");
    assert_eq!(de.decimal_separator, ',');
    assert_eq!(de.csv_delimiter, ';');
    assert!(!de.is_rtl());
    assert_eq!(de.format_axis_tick(12.34, AxisScale::Linear), "12,34");
    assert_eq!(de.format_pvalue(0.0023, PValueFormat::FourDecimal, true, true), "P = 0,0023 **");
    assert_eq!(de.format_pvalue_at_alpha(0.03, PValueFormat::FourDecimal, true, true, 0.01), "P = 0,0300 ns");
    assert_eq!(de.format_pvalue_at_alpha(0.03, PValueFormat::FourDecimal, true, false, 0.01), "P = 0,0300");

    let ar = LocalePreset::for_locale("ar-EG");
    assert_eq!(ar.locale, "ar");
    assert_eq!(ar.decimal_separator, '.');
    assert_eq!(ar.csv_delimiter, ',');
    assert!(ar.is_rtl());
}

#[test]
fn pseudo_locale_wraps_every_resolved_catalog_string_in_brackets() {
    assert_eq!(normalize_locale("pseudo"), super::PSEUDO_LOCALE);
    assert_eq!(normalize_locale("  PSEUDO  "), super::PSEUDO_LOCALE);
    assert!(!LOCALES.contains(&super::PSEUDO_LOCALE));
    assert!(!super::is_rtl_locale(super::PSEUDO_LOCALE));
    assert_eq!(tr(super::PSEUDO_LOCALE, "menu.file"), format!("⟦{}⟧", tr("en", "menu.file")));
    assert_eq!(try_tr(super::PSEUDO_LOCALE, "menu.edit"), Some(tr(super::PSEUDO_LOCALE, "menu.edit")));
    assert_eq!(tr(super::PSEUDO_LOCALE, "nonexistent.key.xyz"), "");
    assert_eq!(
        super::command_label(super::PSEUDO_LOCALE, "project.open", "Open"),
        format!("⟦{}⟧", super::command_label("en", "project.open", "Open"))
    );
    assert_eq!(super::translate_command_label(super::PSEUDO_LOCALE, tr("en", "cmd.project.open")), format!("⟦{}⟧", tr("en", "cmd.project.open")));
}

#[test]
fn rtl_helpers_and_non_latin_scripts_behave_cleanly() {
    super::verify_rtl_and_non_latin_scripts().expect("RTL and non-Latin script check failed");
}

#[test]
fn catalog_is_strictly_sorted_unique_and_matches_binary_search() {
    assert_eq!(KEYS.len(), catalog_len());
    assert_eq!(EN_STRINGS.len(), catalog_len());
    assert_eq!(PACKED_LOCALES.len(), LOCALES.len() - 1);
    for pair in KEYS.windows(2) {
        assert!(pair[0] < pair[1], "KEYS must be strictly sorted with zero duplicates: `{}` vs `{}`", pair[0], pair[1]);
    }
    for &locale in LOCALES {
        let entries: Vec<(&str, &str)> = iter_locale_entries(locale).collect();
        assert_eq!(entries.len(), catalog_len(), "locale `{locale}` must match catalog_len");
        for (key, raw_text) in entries {
            let expected = (!raw_text.trim().is_empty()).then_some(raw_text);
            assert_eq!(try_tr(locale, key), expected, "binary-search mismatch for ({locale}, {key})");
            if let Some(cmd_id) = key.strip_prefix("cmd.") {
                assert_eq!(try_tr_command(locale, cmd_id), expected, "command binary-search mismatch for ({locale}, {cmd_id})");
            }
            if let Some(syn_id) = key.strip_prefix("syn.") {
                assert_eq!(try_tr_synonym(locale, syn_id), expected, "synonym binary-search mismatch for ({locale}, {syn_id})");
                let expected_syn = expected.or_else(|| try_tr_synonym("en", syn_id));
                assert_eq!(synonym_for_locale(locale, syn_id), expected_syn, "normalized synonym mismatch for ({locale}, {syn_id})");
            }
        }
    }
    assert_eq!(try_tr("en", ""), None);
    assert_eq!(try_tr("en", "zzz.nonexistent.key"), None);
    assert_eq!(try_tr_command("en", "nonexistent.command"), None);
    assert_eq!(try_tr_synonym("en", "nonexistent.synonym"), None);
    assert_eq!(synonym_for_locale("de-DE", "stats.one_way_anova"), try_tr_synonym("de", "stats.one_way_anova"));
}

#[test]
fn english_lookup_uses_uncompressed_table_and_corrupt_or_oversized_blobs_fail_closed() {
    use std::io::Write as _;

    // English lookups read directly from EN_STRINGS without needing any compressed locale column.
    for (idx, &key) in KEYS.iter().enumerate() {
        assert_eq!(try_tr("en", key), Some(EN_STRINGS[idx]));
    }

    // Corrupt deflate bytes must fail closed with an error rather than panicking.
    assert!(unpack_deflate_column(b"not valid deflate bytes", 1, MAX_UNPACKED_CATALOG_BYTES).is_err());

    // Valid deflate payload whose unpacked size exceeds the byte budget must fail closed.
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(&vec![b'a'; 2048]).expect("write test payload");
    let oversized = enc.finish().expect("finish deflate");
    assert!(unpack_deflate_column(&oversized, 1, 512).is_err(), "payload exceeding max_bytes must fail closed");

    // Valid deflate payload with entry count mismatch must fail closed.
    let mut enc2 = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    enc2.write_all(&2u32.to_le_bytes()).expect("write count");
    let bad_count = enc2.finish().expect("finish deflate");
    assert!(unpack_deflate_column(&bad_count, 1, MAX_UNPACKED_CATALOG_BYTES).is_err());

    // Valid deflate payload with invalid UTF-8 must fail closed.
    let mut enc3 = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    enc3.write_all(&1u32.to_le_bytes()).expect("write count");
    enc3.write_all(&2u32.to_le_bytes()).expect("write len");
    enc3.write_all(&[0xFF, 0xFE]).expect("write invalid utf8");
    let bad_utf8 = enc3.finish().expect("finish deflate");
    assert!(unpack_deflate_column(&bad_utf8, 1, MAX_UNPACKED_CATALOG_BYTES).is_err());

    // Every embedded compressed locale must actually be smaller than its unpacked column and within budget.
    for &(code, compressed, unpacked_len) in &PACKED_LOCALES {
        assert!(unpacked_len <= MAX_UNPACKED_CATALOG_BYTES, "locale `{code}` exceeds unpack budget");
        assert!(compressed.len() < unpacked_len, "locale `{code}` compressed blob should shrink ({} vs {})", compressed.len(), unpacked_len);
    }
}

#[test]
fn beta_active_locales_excludes_rtl_and_falls_back_saved_rtl_prefs_to_english() {
    use super::{BETA_ACTIVE_LOCALES, LOCALES, is_beta_active_locale, is_draft_translation_locale, is_rtl_locale, normalize_beta_gui_locale};

    assert_eq!(BETA_ACTIVE_LOCALES.len(), 15);
    assert_eq!(BETA_ACTIVE_LOCALES, &LOCALES[..15]);
    assert!(BETA_ACTIVE_LOCALES.iter().all(|loc| !is_rtl_locale(loc)));
    assert_eq!(BETA_ACTIVE_LOCALES.iter().filter(|loc| is_draft_translation_locale(loc)).count(), 14);

    for rtl_tag in ["ar", "ar-EG", "ar-Latn", "ar_Latn", "he", "he-IL", "he-Latn", "iw", "iw-IL", "iw-Latn", "fa", "fa-IR", "ur", "ur-PK"] {
        assert!(!is_beta_active_locale(rtl_tag), "{rtl_tag} must not be Beta-active");
        let resolved = normalize_beta_gui_locale(rtl_tag);
        assert_eq!(resolved, "en", "{rtl_tag} prefs must fall back to English in Beta");
        assert!(is_beta_active_locale(resolved));
    }
    for (input, expected) in
        [("en", "en"), ("de-DE", "de"), ("pt", "pt-BR"), ("zh-Hant-TW", "zh-TW"), ("ru-RU", "ru"), ("tr-TR", "tr"), ("xx-unknown", "en")]
    {
        assert!(is_beta_active_locale(expected));
        assert_eq!(normalize_beta_gui_locale(input), expected);
    }
}

#[test]
fn tr_or_fallback_normalizes_locale_falls_back_to_english_then_caller_fallback() {
    use super::{tr, tr_or_fallback};

    assert_eq!(tr_or_fallback("de-DE", "btn.cancel", "Fallback Cancel"), tr("de", "btn.cancel"));
    assert_eq!(tr_or_fallback("xx-unknown", "btn.cancel", "Fallback Cancel"), tr("en", "btn.cancel"));
    assert_eq!(tr_or_fallback("de-DE", "unregistered.test.key", "Custom Fallback"), "Custom Fallback");
    assert_eq!(tr_or_fallback("en", "unregistered.test.key", "Custom Fallback"), "Custom Fallback");
}

#[test]
fn record_tr_or_misses_tracks_unregistered_keys_and_recovers_after_panic() {
    use super::{record_tr_or_misses, tr_or};

    let (ok_val, misses) = record_tr_or_misses(|| {
        assert_eq!(tr_or("de", "menu.file").as_ref(), tr("de", "menu.file"));
        assert_eq!(tr_or("de", "").as_ref(), "");
        assert_eq!(tr_or("de", "Number at Risk").as_ref(), "Number at Risk");
        let (nested_val, nested_misses) = record_tr_or_misses(|| {
            let _ = tr_or("de", "Inner Fallback");
            7usize
        });
        assert_eq!(nested_val, 7);
        assert_eq!(nested_misses, vec![String::from("Inner Fallback")]);
        let _ = tr_or("de", "Outer Fallback");
        42usize
    });
    assert_eq!(ok_val, 42);
    assert_eq!(misses, vec![String::from("Number at Risk"), String::from("Outer Fallback")]);

    let panicked = std::panic::catch_unwind(|| {
        let _ = record_tr_or_misses(|| {
            let _ = tr_or("de", "Before Panic");
            panic!("simulated panic inside recorder");
        });
    });
    assert!(panicked.is_err());

    // After panic unwind, TLS must be cleanly reset so subsequent recordings see only new misses.
    let (_, after) = record_tr_or_misses(|| {
        let _ = tr_or("de", "menu.file");
    });
    assert!(after.is_empty(), "unexpected leftover misses after panic: {after:?}");
}

#[test]
fn verify_command_catalog_coverage_checks_registered_and_rejects_empty_or_missing() {
    assert!(verify_command_catalog_coverage(&[]).is_err(), "empty command registry must fail");
    assert!(verify_command_catalog_coverage(&[("nonexistent.cmd", "Missing")]).is_err(), "unregistered command must fail");

    let catalog_cmds: Vec<(&str, &str)> = iter_locale_entries("en")
        .filter_map(|(key, en)| {
            let id = key.strip_prefix("cmd.")?;
            Some((id, en))
        })
        .collect();
    assert!(!catalog_cmds.is_empty());
    let summary = verify_untranslated_report_for_commands(&catalog_cmds).expect("catalog cmd.* entries should verify cleanly");
    assert!(summary.contains("0 missing catalog or command keys"));
    assert!(summary.contains("draft coverage:"));
}

#[test]
fn empty_fallback_cells_fall_back_to_english_and_picker_labels_omit_draft_suffix() {
    use super::{is_draft_translation_locale, locale_picker_label, tr_or_fallback};

    assert!(!is_draft_translation_locale("en"));
    assert!(!is_draft_translation_locale("en-US"));
    assert_eq!(locale_picker_label("en"), "English (en)");

    for (tag, expected_label) in
        [("de", "Deutsch (de)"), ("es", "Español (es)"), ("es-ES", "Español (es)"), ("da", "Dansk (da)"), ("da-DK", "Dansk (da)")]
    {
        assert!(is_draft_translation_locale(tag), "expected `{tag}` to use English fallback");
        assert_eq!(locale_picker_label(tag), expected_label);
        assert!(!expected_label.contains("[Draft]"));
    }

    let key = "prefs.language.machine_translated_note";
    let en = try_tr("en", key).expect("English entry must exist for English-only key");
    assert!(!en.is_empty());
    for &loc in &LOCALES[1..] {
        assert_eq!(try_tr(loc, key), None, "expected empty cell for ({loc}, {key})");
        assert_eq!(tr(loc, key), en, "tr({loc}, {key}) must fall back to English");
        assert_eq!(tr_or_fallback(loc, key, "Caller Fallback"), en, "tr_or_fallback({loc}, {key}) must fall back to English");
    }
}

#[test]
fn caption_keys_translate_with_matching_placeholders_and_fall_back_to_english() {
    use super::tr_template;

    let en = tr_template("en", "caption.reconciliation", &[("recorded", "10"), ("analyzed", "8"), ("visible", "5")]).expect("en caption template");
    assert_eq!(en, "Reconciliation: 10 recorded rows; 8 analyzed; 5 visible.");

    let de = tr_template("de", "caption.reconciliation", &[("recorded", "10"), ("analyzed", "8"), ("visible", "5")]).expect("de caption template");
    assert_eq!(de, "Abgleich: 10 erfasste Zeilen; 8 analysiert; 5 sichtbar.");

    let es = tr_template("es", "caption.reconciliation", &[("recorded", "10"), ("analyzed", "8"), ("visible", "5")]).expect("es caption template");
    assert_eq!(es, "Conciliación: 10 filas registradas; 8 analizadas; 5 visibles.");

    // Unpopulated locale falls back cleanly to English.
    let fr = tr_template("fr", "caption.reconciliation", &[("recorded", "10"), ("analyzed", "8"), ("visible", "5")]).expect("fr fallback");
    assert_eq!(fr, en);

    assert_eq!(tr_template("de", "caption.unit_unknown", &[("axis", "Y")]).as_deref(), Some("Einheiten der Y-Achse sind nicht angegeben."));
    assert_eq!(tr_template("en", "caption.does_not_exist", &[]), None);
}
