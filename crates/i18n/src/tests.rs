//! Unit tests for the localization catalog, regional presets, and command coverage helpers.

use curvebook_math::{AxisScale, PValueFormat};

use super::{
    CATALOG, LOCALES, LocalePreset, catalog_len, normalize_locale, synonym_for_locale, tr, try_tr, try_tr_command, try_tr_in_slices, try_tr_synonym,
    verify_command_catalog_coverage, verify_untranslated_report_for_commands,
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
fn rtl_helpers_and_non_latin_scripts_behave_cleanly() {
    super::verify_rtl_and_non_latin_scripts().expect("RTL and non-Latin script check failed");
}

#[test]
fn shard_catalog_aggregation_searches_extra_slices_cleanly() {
    let eu_slice = &[super::CatalogEntry {
        key: "shard.test.key",
        translations: ["Test Key", "Testschlüssel", "", "", "", "", "", "", "", "", "", "", "", "", "", "", ""],
    }];
    let cjk_slice = &[super::CatalogEntry {
        key: "shard.test.key",
        translations: ["", "", "", "", "テストキー", "", "", "", "", "", "", "", "", "", "", "مفتاح اختبار", ""],
    }];
    let slices: &[&[super::CatalogEntry]] = &[eu_slice, cjk_slice];
    assert_eq!(try_tr_in_slices(slices, "de", "shard.test.key"), Some("Testschlüssel"));
    assert_eq!(try_tr_in_slices(slices, "ja", "shard.test.key"), Some("テストキー"));
    assert_eq!(try_tr_in_slices(slices, "ar", "shard.test.key"), Some("مفتاح اختبار"));
    assert_eq!(try_tr_in_slices(slices, "fr", "shard.test.key"), None);
}

#[test]
fn catalog_is_strictly_sorted_unique_and_matches_binary_search() {
    assert_eq!(CATALOG.len(), catalog_len());
    for pair in CATALOG.windows(2) {
        assert!(pair[0].key < pair[1].key, "CATALOG must be strictly sorted with zero duplicates: `{}` vs `{}`", pair[0].key, pair[1].key);
    }
    for entry in CATALOG {
        for (idx, &locale) in LOCALES.iter().enumerate() {
            let expected = (!entry.translations[idx].trim().is_empty()).then_some(entry.translations[idx]);
            assert_eq!(try_tr(locale, entry.key), expected, "binary-search mismatch for ({locale}, {})", entry.key);
            if let Some(cmd_id) = entry.key.strip_prefix("cmd.") {
                assert_eq!(try_tr_command(locale, cmd_id), expected, "command binary-search mismatch for ({locale}, {cmd_id})");
            }
            if let Some(syn_id) = entry.key.strip_prefix("syn.") {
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

    let catalog_cmds: Vec<(&str, &str)> = CATALOG
        .iter()
        .filter_map(|entry| {
            let id = entry.key.strip_prefix("cmd.")?;
            let en = entry.translations.first().copied()?;
            Some((id, en))
        })
        .collect();
    assert!(!catalog_cmds.is_empty());
    let summary = verify_untranslated_report_for_commands(&catalog_cmds).expect("catalog cmd.* entries should verify cleanly");
    assert!(summary.contains("0 missing catalog or command keys"));
    assert!(summary.contains("draft coverage:"));
}

#[test]
fn empty_draft_cells_fall_back_to_english_and_es_da_are_draft_locales() {
    use super::{is_draft_translation_locale, locale_picker_label, tr_or_fallback};

    assert!(!is_draft_translation_locale("en"));
    assert!(!is_draft_translation_locale("en-US"));
    assert_eq!(locale_picker_label("en"), "English (en)");

    for (tag, expected_label) in
        [("es", "Español (es) [Draft]"), ("es-ES", "Español (es) [Draft]"), ("da", "Dansk (da) [Draft]"), ("da-DK", "Dansk (da) [Draft]")]
    {
        assert!(is_draft_translation_locale(tag), "expected `{tag}` to be a draft locale");
        assert_eq!(locale_picker_label(tag), expected_label);
    }

    for key in ["menu.locale.draft_languages", "prefs.language.draft_languages", "prefs.language.draft_languages_note"] {
        let en = try_tr("en", key).expect("English entry must exist for English-only key");
        assert!(!en.is_empty());
        for &draft_loc in &LOCALES[1..] {
            assert_eq!(try_tr(draft_loc, key), None, "expected empty draft cell for ({draft_loc}, {key})");
            assert_eq!(tr(draft_loc, key), en, "tr({draft_loc}, {key}) must fall back to English");
            assert_eq!(tr_or_fallback(draft_loc, key, "Caller Fallback"), en, "tr_or_fallback({draft_loc}, {key}) must fall back to English");
        }
    }
}
