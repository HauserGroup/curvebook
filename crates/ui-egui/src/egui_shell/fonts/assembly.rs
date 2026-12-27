//! Font database discovery, family assembly, bold/numeral chain registration, and OS fallbacks.

use super::{
    ALIGNED_NUMERAL_FONT_FAMILY, APPLE_SYMBOLS_FONT_SCALE, Arc, BOLD_FONT_FAMILY, BuiltEguiFonts, CLEANROOM_SANS_FALLBACK_FONT_NAME,
    CjkFontPrecedence, FontDiscoveryReport, HashMap, HashSet, NumeralFontStrategy, Path, SYMBOL_FALLBACK_FONT_NAME, SharedFontBlob,
    TargetFontPlatform, append_cleanroom_sans_fallback, append_symbol_fallback, discover_env_fonts_in_dir, face_has_uniform_ascii_digits,
    primary_face_tweaks,
};

#[cfg(test)]
pub(super) fn assemble_font_definitions_for_platform(
    db: &fontdb::Database,
    env_ids: &[fontdb::ID],
    bundled_ids: &[fontdb::ID],
    os_ids: &[fontdb::ID],
    report: FontDiscoveryReport,
    platform: TargetFontPlatform,
) -> BuiltEguiFonts {
    assemble_font_definitions_for_platform_and_precedence(db, env_ids, bundled_ids, os_ids, report, platform, CjkFontPrecedence::Default)
}

pub(super) fn assemble_font_definitions_for_platform_and_precedence(
    db: &fontdb::Database,
    env_ids: &[fontdb::ID],
    bundled_ids: &[fontdb::ID],
    os_ids: &[fontdb::ID],
    mut report: FontDiscoveryReport,
    platform: TargetFontPlatform,
    cjk_precedence: CjkFontPrecedence,
) -> BuiltEguiFonts {
    let mut defs = egui::FontDefinitions::empty();
    let mut id_keys: HashMap<fontdb::ID, String> = HashMap::new();
    let mut proportional = Vec::new();
    let mut monospace = Vec::new();
    let mut prop_seen = HashSet::new();
    let mut mono_seen = HashSet::new();
    let mut rctx = FontRegisterCtx { db, defs: &mut defs, id_keys: &mut id_keys };
    let bundled_before_os = matches!(platform, TargetFontPlatform::Linux);

    // Tier 1: explicit CURVEBOOK_FONTS_DIR runtime overrides always come first.
    push_sorted_tier_faces(&mut rctx, env_ids, false, &mut prop_seen, &mut proportional);
    push_sorted_tier_faces(&mut rctx, env_ids, true, &mut mono_seen, &mut monospace);

    // On Linux, bundled OFL faces precede fontdb system sans (V5.8).
    if bundled_before_os {
        push_sorted_tier_faces(&mut rctx, bundled_ids, false, &mut prop_seen, &mut proportional);
        push_sorted_tier_faces(&mut rctx, bundled_ids, true, &mut mono_seen, &mut monospace);
    }

    // Host OS faces selected via fontdb queries (zero memmap, zero fontconfig).
    let os_prop_id = query_primary_proportional_for(rctx.db, platform).or_else(|| first_regular_id(rctx.db, os_ids, false));
    if let Some(id) = os_prop_id {
        register_face_for_family(&mut rctx, id, "os_proportional", &mut prop_seen, &mut proportional);
    }

    let os_mono_id = query_primary_monospace(rctx.db).or_else(|| first_regular_id(rctx.db, os_ids, true));
    if let Some(id) = os_mono_id {
        register_face_for_family(&mut rctx, id, "os_monospace", &mut mono_seen, &mut monospace);
    }

    for (idx, family_name) in OS_SYMBOL_FAMILIES.iter().enumerate() {
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(family_name)],
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        };
        if let Some(id) = rctx.db.query(&query) {
            let prefix = format!("os_symbol_{idx}");
            let tweak = if *family_name == "Apple Symbols" {
                egui::FontTweak { scale: APPLE_SYMBOLS_FONT_SCALE, ..Default::default() }
            } else {
                egui::FontTweak::default()
            };
            register_face_for_family_with_tweak(&mut rctx, id, &prefix, &tweak, &mut prop_seen, &mut proportional);
            register_face_for_family_with_tweak(&mut rctx, id, &prefix, &tweak, &mut mono_seen, &mut monospace);
        }
    }

    for (idx, family_name) in os_cjk_families_for(cjk_precedence).iter().enumerate() {
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(family_name)],
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        };
        if let Some(id) = rctx.db.query(&query) {
            let prefix = format!("os_cjk_{idx}");
            register_face_for_family(&mut rctx, id, &prefix, &mut prop_seen, &mut proportional);
            register_face_for_family(&mut rctx, id, &prefix, &mut mono_seen, &mut monospace);
        }
    }

    for (idx, family_name) in OS_RTL_FAMILIES.iter().enumerate() {
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(family_name)],
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        };
        if let Some(id) = rctx.db.query(&query) {
            let prefix = format!("os_rtl_{idx}");
            register_face_for_family(&mut rctx, id, &prefix, &mut prop_seen, &mut proportional);
            register_face_for_family(&mut rctx, id, &prefix, &mut mono_seen, &mut monospace);
        }
    }

    // Add a bounded tail of other discovered regular OS faces in case a non-standard distro
    // provides an arbitrary family name outside the curated lists above.
    let mut extra_count = 0usize;
    for &id in os_ids {
        if extra_count >= 6 {
            break;
        }
        if is_regular_face(rctx.db, id) && register_face_for_family(&mut rctx, id, "os_extra", &mut prop_seen, &mut proportional) {
            extra_count += 1;
        }
    }

    // On macOS and Windows, bundled faces may only sit behind system OS faces (V5.8).
    if !bundled_before_os {
        push_sorted_tier_faces(&mut rctx, bundled_ids, false, &mut prop_seen, &mut proportional);
        push_sorted_tier_faces(&mut rctx, bundled_ids, true, &mut mono_seen, &mut monospace);
    }

    // Ensure monospace can still fall back through primary proportional & CJK/RTL/symbol OS faces.
    for key in &proportional {
        if !monospace.iter().any(|existing| existing == key) {
            monospace.push(key.clone());
        }
    }

    let primary_prop_id = if bundled_before_os {
        first_regular_nonmono_id(rctx.db, env_ids).or_else(|| first_regular_nonmono_id(rctx.db, bundled_ids)).or(os_prop_id)
    } else {
        first_regular_nonmono_id(rctx.db, env_ids).or(os_prop_id).or_else(|| first_regular_nonmono_id(rctx.db, bundled_ids))
    };

    rctx.defs.families.insert(egui::FontFamily::Proportional, proportional);
    rctx.defs.families.insert(egui::FontFamily::Monospace, monospace);

    // Deterministic cleanroom SFNT layers: sans first, mandatory symbols right after.
    append_cleanroom_sans_fallback(rctx.defs);
    append_symbol_fallback(rctx.defs);

    let (numeral_chain, primary_digits_uniform, numeral_strategy) =
        build_aligned_numeral_chain(&mut rctx, primary_prop_id, env_ids, bundled_ids, os_ids, bundled_before_os);
    rctx.defs.families.insert(egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY)), numeral_chain);
    report.primary_digits_uniform = primary_digits_uniform;
    report.numeral_font_strategy = numeral_strategy;

    register_bold_family(&mut rctx, primary_prop_id, &mut report);

    report.proportional_chain = defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    report.monospace_chain = defs.families.get(&egui::FontFamily::Monospace).cloned().unwrap_or_default();
    report.cleanroom_sans_loaded = defs.font_data.contains_key(CLEANROOM_SANS_FALLBACK_FONT_NAME);
    report.symbol_fallback_loaded = defs.font_data.contains_key(SYMBOL_FALLBACK_FONT_NAME);

    BuiltEguiFonts { definitions: defs, report }
}

struct FontRegisterCtx<'a> {
    db: &'a fontdb::Database,
    defs: &'a mut egui::FontDefinitions,
    id_keys: &'a mut HashMap<fontdb::ID, String>,
}

fn push_sorted_tier_faces(
    rctx: &mut FontRegisterCtx<'_>,
    ids: &[fontdb::ID],
    prefer_mono: bool,
    seen: &mut HashSet<fontdb::ID>,
    chain: &mut Vec<String>,
) {
    let mut ordered: Vec<(u8, fontdb::ID)> = ids
        .iter()
        .copied()
        .map(|id| {
            let Some(face) = rctx.db.face(id) else {
                return (9, id);
            };
            let reg_rank = u8::from(!(face.style == fontdb::Style::Normal && face.weight == fontdb::Weight::NORMAL));
            let mono_rank = if prefer_mono { u8::from(!face.monospaced) * 2 } else { u8::from(face.monospaced) * 2 };
            (reg_rank + mono_rank, id)
        })
        .collect();
    ordered.sort_by_key(|&(rank, _)| rank);
    let prefix = if prefer_mono { "tier_mono" } else { "tier_prop" };
    for (_, id) in ordered {
        register_face_for_family(rctx, id, prefix, seen, chain);
    }
}

fn register_bold_family(rctx: &mut FontRegisterCtx<'_>, primary_prop_id: Option<fontdb::ID>, report: &mut FontDiscoveryReport) {
    let Some(reg_id) = primary_prop_id else {
        return;
    };
    let mut bold_chain = Vec::new();
    let registered = if let Some((fontdb::Source::Binary(blob), face_index)) = rctx.db.face_source(reg_id)
        && let (_, Some(semi_tweak)) = primary_face_tweaks((*blob).as_ref(), face_index)
    {
        register_distinct_face_for_family_with_tweak(rctx, reg_id, "os_proportional_semibold", &semi_tweak, &mut bold_chain)
    } else if let Some(bid) = query_primary_proportional_bold(rctx.db, reg_id) {
        let mut bold_seen = HashSet::new();
        register_face_for_family(rctx, bid, "os_proportional_bold", &mut bold_seen, &mut bold_chain)
    } else {
        false
    };
    if registered {
        if let Some(prop_chain) = rctx.defs.families.get(&egui::FontFamily::Proportional) {
            for key in prop_chain {
                if !bold_chain.iter().any(|existing| existing == key) {
                    bold_chain.push(key.clone());
                }
            }
        }
        rctx.defs.families.insert(egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY)), bold_chain);
        report.bold_face_loaded = true;
    }
}

fn register_face_for_family(
    rctx: &mut FontRegisterCtx<'_>,
    id: fontdb::ID,
    prefix: &str,
    seen: &mut HashSet<fontdb::ID>,
    chain: &mut Vec<String>,
) -> bool {
    let tweak = if let Some((fontdb::Source::Binary(blob), face_index)) = rctx.db.face_source(id) {
        primary_face_tweaks((*blob).as_ref(), face_index).0
    } else {
        egui::FontTweak::default()
    };
    register_face_for_family_with_tweak(rctx, id, prefix, &tweak, seen, chain)
}

fn register_face_for_family_with_tweak(
    rctx: &mut FontRegisterCtx<'_>,
    id: fontdb::ID,
    prefix: &str,
    tweak: &egui::FontTweak,
    seen: &mut HashSet<fontdb::ID>,
    chain: &mut Vec<String>,
) -> bool {
    if !seen.insert(id) {
        return false;
    }
    if let Some(existing_key) = rctx.id_keys.get(&id).cloned() {
        if !chain.iter().any(|existing| existing == &existing_key) {
            chain.push(existing_key);
        }
        return true;
    }
    let Some(key) = insert_font_data_for_id(rctx, id, prefix, tweak) else {
        return false;
    };
    rctx.id_keys.insert(id, key.clone());
    if !chain.iter().any(|existing| existing == &key) {
        chain.push(key);
    }
    true
}

fn register_distinct_face_for_family_with_tweak(
    rctx: &mut FontRegisterCtx<'_>,
    id: fontdb::ID,
    prefix: &str,
    tweak: &egui::FontTweak,
    chain: &mut Vec<String>,
) -> bool {
    let Some(key) = insert_font_data_for_id(rctx, id, prefix, tweak) else {
        return false;
    };
    if !chain.iter().any(|existing| existing == &key) {
        chain.push(key);
    }
    true
}

fn insert_font_data_for_id(rctx: &mut FontRegisterCtx<'_>, id: fontdb::ID, prefix: &str, tweak: &egui::FontTweak) -> Option<String> {
    let (src, face_index) = rctx.db.face_source(id)?;
    let fontdb::Source::Binary(blob) = src;
    if !curvebook_text::sfnt_face_has_vector_outlines(blob.as_ref().as_ref(), face_index) {
        return None;
    }
    let fam_slug = id_to_slug(rctx.db, id);
    let ps_slug = id_to_ps_slug(rctx.db, id);
    let base = if ps_slug.is_empty() || ps_slug == fam_slug {
        format!("{prefix}_{fam_slug}_{face_index}")
    } else {
        format!("{prefix}_{fam_slug}_{ps_slug}_{face_index}")
    };
    let mut key = base.clone();
    let mut suffix = 2usize;
    while rctx.defs.font_data.contains_key(&key) {
        key = format!("{base}_{suffix}");
        suffix += 1;
    }
    let mut font_data = egui::FontData::from_blob(blob, face_index);
    font_data.tweak = tweak.clone();
    rctx.defs.font_data.insert(key.clone(), Arc::new(font_data));
    Some(key)
}

fn id_to_ps_slug(db: &fontdb::Database, id: fontdb::ID) -> String {
    let raw = db.face(id).map_or("", |f| f.post_script_name.as_str());
    raw.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '_' }).collect()
}

fn id_to_slug(db: &fontdb::Database, id: fontdb::ID) -> String {
    let raw = db.face(id).and_then(|f| f.families.first().map(|(name, _)| name.as_str()).or(Some(f.post_script_name.as_str()))).unwrap_or("face");
    let slug: String = raw.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '_' }).collect();
    if slug.is_empty() { String::from("face") } else { slug }
}

fn is_regular_face(db: &fontdb::Database, id: fontdb::ID) -> bool {
    db.face(id).is_some_and(|face| face.style == fontdb::Style::Normal && face.weight == fontdb::Weight::NORMAL)
}

fn first_regular_id(db: &fontdb::Database, ids: &[fontdb::ID], require_mono: bool) -> Option<fontdb::ID> {
    ids.iter()
        .copied()
        .find(|&id| {
            db.face(id).is_some_and(|f| f.style == fontdb::Style::Normal && f.weight == fontdb::Weight::NORMAL && (!require_mono || f.monospaced))
        })
        .or_else(|| ids.iter().copied().find(|&id| !require_mono || db.face(id).is_some_and(|f| f.monospaced)))
}

fn first_regular_nonmono_id(db: &fontdb::Database, ids: &[fontdb::ID]) -> Option<fontdb::ID> {
    ids.iter()
        .copied()
        .find(|&id| db.face(id).is_some_and(|f| f.style == fontdb::Style::Normal && f.weight == fontdb::Weight::NORMAL && !f.monospaced))
}

fn db_face_has_uniform_ascii_digits(db: &fontdb::Database, id: fontdb::ID) -> bool {
    let Some((fontdb::Source::Binary(blob), face_index)) = db.face_source(id) else {
        return false;
    };
    face_has_uniform_ascii_digits((*blob).as_ref(), face_index)
}

fn find_uniform_digit_sans_id(db: &fontdb::Database, exclude_id: Option<fontdb::ID>, tiers: [&[fontdb::ID]; 3]) -> Option<fontdb::ID> {
    for slice in tiers {
        for &id in slice {
            if Some(id) == exclude_id {
                continue;
            }
            let is_reg_sans = db.face(id).is_some_and(|f| f.style == fontdb::Style::Normal && f.weight == fontdb::Weight::NORMAL && !f.monospaced);
            if is_reg_sans && db_face_has_uniform_ascii_digits(db, id) {
                return Some(id);
            }
        }
    }
    None
}

fn build_aligned_numeral_chain(
    rctx: &mut FontRegisterCtx<'_>,
    primary_prop_id: Option<fontdb::ID>,
    env_ids: &[fontdb::ID],
    bundled_ids: &[fontdb::ID],
    os_ids: &[fontdb::ID],
    bundled_before_os: bool,
) -> (Vec<String>, bool, NumeralFontStrategy) {
    let primary_uniform = primary_prop_id.is_some_and(|id| db_face_has_uniform_ascii_digits(rctx.db, id));
    if primary_uniform {
        let chain = rctx.defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        return (chain, true, NumeralFontStrategy::PrimarySans);
    }
    let tiers = if bundled_before_os { [env_ids, bundled_ids, os_ids] } else { [env_ids, os_ids, bundled_ids] };
    if let Some(alt_id) = find_uniform_digit_sans_id(rctx.db, primary_prop_id, tiers) {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        if register_face_for_family(rctx, alt_id, "os_numeral_sans", &mut seen, &mut chain) {
            if let Some(prop_chain) = rctx.defs.families.get(&egui::FontFamily::Proportional) {
                for key in prop_chain {
                    if !chain.iter().any(|existing| existing == key) {
                        chain.push(key.clone());
                    }
                }
            }
            return (chain, false, NumeralFontStrategy::UniformSystemSans);
        }
    }
    let mono_chain = rctx.defs.families.get(&egui::FontFamily::Monospace).cloned().unwrap_or_default();
    (mono_chain, false, NumeralFontStrategy::MonospaceFallback)
}

fn query_primary_proportional_for(db: &fontdb::Database, platform: TargetFontPlatform) -> Option<fontdb::ID> {
    let families: &[fontdb::Family<'_>] = match platform {
        TargetFontPlatform::MacOs => &[
            fontdb::Family::Name(".SF NS"),
            fontdb::Family::Name("System Font"),
            fontdb::Family::Name("SF NS"),
            fontdb::Family::Name("SF NS Text"),
            fontdb::Family::Name("SF Pro Text"),
            fontdb::Family::Name("SF Pro"),
            fontdb::Family::Name("Helvetica Neue"),
            fontdb::Family::Name("Helvetica"),
            fontdb::Family::SansSerif,
        ],
        TargetFontPlatform::Windows => &[
            fontdb::Family::Name("Segoe UI Variable Text"),
            fontdb::Family::Name("Segoe UI Variable"),
            fontdb::Family::Name("Segoe UI"),
            fontdb::Family::Name("Arial"),
            fontdb::Family::SansSerif,
        ],
        TargetFontPlatform::Linux => &[
            fontdb::Family::Name("DejaVu Sans"),
            fontdb::Family::Name("Liberation Sans"),
            fontdb::Family::Name("Noto Sans"),
            fontdb::Family::Name("Ubuntu Sans"),
            fontdb::Family::Name("Ubuntu"),
            fontdb::Family::Name("Inter"),
            fontdb::Family::SansSerif,
        ],
    };
    db.query(&fontdb::Query { families, weight: fontdb::Weight::NORMAL, stretch: fontdb::Stretch::Normal, style: fontdb::Style::Normal })
}

fn query_primary_proportional_bold(db: &fontdb::Database, regular_id: fontdb::ID) -> Option<fontdb::ID> {
    let regular_face = db.face(regular_id)?;
    let family_filters: Vec<fontdb::Family<'_>> = regular_face.families.iter().map(|(name, _)| fontdb::Family::Name(name.as_str())).collect();
    if family_filters.is_empty() {
        return None;
    }
    let bold_id = db.query(&fontdb::Query {
        families: &family_filters,
        weight: fontdb::Weight::BOLD,
        stretch: fontdb::Stretch::Normal,
        style: fontdb::Style::Normal,
    })?;
    let is_distinct_bold =
        bold_id != regular_id && db.face(bold_id).is_some_and(|f| f.style == fontdb::Style::Normal && f.weight.0 >= fontdb::Weight::SEMIBOLD.0);
    is_distinct_bold.then_some(bold_id)
}

fn query_primary_monospace(db: &fontdb::Database) -> Option<fontdb::ID> {
    db.query(&fontdb::Query {
        families: &[
            fontdb::Family::Name("SF Mono"),
            fontdb::Family::Name("Menlo"),
            fontdb::Family::Name("Consolas"),
            fontdb::Family::Name("DejaVu Sans Mono"),
            fontdb::Family::Name("Liberation Mono"),
            fontdb::Family::Name("Noto Sans Mono"),
            fontdb::Family::Name("Courier New"),
            fontdb::Family::Name("Monaco"),
            fontdb::Family::Monospace,
        ],
        weight: fontdb::Weight::NORMAL,
        stretch: fontdb::Stretch::Normal,
        style: fontdb::Style::Normal,
    })
}

pub(super) const OS_SYMBOL_FAMILIES: &[&str] = &[
    "System Font",
    "Lucida Grande",
    "Apple Symbols",
    "Segoe UI Symbol",
    "DejaVu Sans",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Sans Math",
    "Arial Unicode MS",
];

const OS_CJK_FAMILIES: &[&str] = &[
    "Hiragino Sans",
    "Hiragino Sans GB",
    "PingFang SC",
    "PingFang TC",
    "Apple SD Gothic Neo",
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "Noto Sans CJK TC",
    "Noto Sans CJK KR",
    "Microsoft YaHei",
    "Microsoft JhengHei",
    "MS Gothic",
    "Malgun Gothic",
    "Arial Unicode MS",
    "AppleGothic",
];

const OS_CJK_FAMILIES_JA: &[&str] = &[
    "Hiragino Sans",
    "Noto Sans CJK JP",
    "Yu Gothic",
    "Meiryo",
    "MS Gothic",
    "Hiragino Sans GB",
    "PingFang SC",
    "PingFang TC",
    "Noto Sans CJK SC",
    "Noto Sans CJK TC",
    "Apple SD Gothic Neo",
    "Noto Sans CJK KR",
    "Microsoft YaHei",
    "Microsoft JhengHei",
    "Malgun Gothic",
    "Arial Unicode MS",
    "AppleGothic",
];

const OS_CJK_FAMILIES_ZH_TW: &[&str] = &[
    "PingFang TC",
    "Noto Sans CJK TC",
    "Microsoft JhengHei",
    "Hiragino Sans CNS",
    "PingFang SC",
    "Hiragino Sans GB",
    "Noto Sans CJK SC",
    "Hiragino Sans",
    "Noto Sans CJK JP",
    "Apple SD Gothic Neo",
    "Noto Sans CJK KR",
    "Microsoft YaHei",
    "MS Gothic",
    "Malgun Gothic",
    "Arial Unicode MS",
    "AppleGothic",
];

const OS_CJK_FAMILIES_ZH_CN: &[&str] = &[
    "PingFang SC",
    "Noto Sans CJK SC",
    "Microsoft YaHei",
    "Hiragino Sans GB",
    "PingFang TC",
    "Noto Sans CJK TC",
    "Microsoft JhengHei",
    "Hiragino Sans",
    "Noto Sans CJK JP",
    "Apple SD Gothic Neo",
    "Noto Sans CJK KR",
    "MS Gothic",
    "Malgun Gothic",
    "Arial Unicode MS",
    "AppleGothic",
];

const OS_CJK_FAMILIES_KO: &[&str] = &[
    "Apple SD Gothic Neo",
    "Noto Sans CJK KR",
    "Malgun Gothic",
    "AppleGothic",
    "Hiragino Sans",
    "Noto Sans CJK JP",
    "PingFang SC",
    "Noto Sans CJK SC",
    "PingFang TC",
    "Noto Sans CJK TC",
    "Hiragino Sans GB",
    "Microsoft YaHei",
    "Microsoft JhengHei",
    "MS Gothic",
    "Arial Unicode MS",
];

pub(super) const fn os_cjk_families_for(precedence: CjkFontPrecedence) -> &'static [&'static str] {
    match precedence {
        CjkFontPrecedence::Default => OS_CJK_FAMILIES,
        CjkFontPrecedence::Japanese => OS_CJK_FAMILIES_JA,
        CjkFontPrecedence::TraditionalChinese => OS_CJK_FAMILIES_ZH_TW,
        CjkFontPrecedence::SimplifiedChinese => OS_CJK_FAMILIES_ZH_CN,
        CjkFontPrecedence::Korean => OS_CJK_FAMILIES_KO,
    }
}

const OS_RTL_FAMILIES: &[&str] = &[
    "Geeza Pro",
    "Damascus",
    "Arial Hebrew",
    "SF Arabic",
    "Al Bayan",
    "Noto Sans Arabic",
    "Noto Naskh Arabic",
    "Noto Sans Hebrew",
    "Tahoma",
    "Segoe UI",
    "DejaVu Sans",
    "Arial Unicode MS",
];

pub(super) fn load_bundled_into_db(db: &mut fontdb::Database, out_ids: &mut Vec<fontdb::ID>) {
    if !cfg!(feature = "bundled-fonts") {
        return;
    }
    for &(name, bytes) in super::UI_FONTS {
        if !name.is_empty() && !bytes.is_empty() {
            let blob: SharedFontBlob = Arc::new(bytes);
            out_ids.extend(db.load_font_source(fontdb::Source::Binary(blob)));
        }
    }
}

pub(super) fn load_dir_into_db(dir: &Path, db: &mut fontdb::Database, out_ids: &mut Vec<fontdb::ID>) {
    for font in discover_env_fonts_in_dir(dir) {
        let blob: SharedFontBlob = font.bytes;
        out_ids.extend(db.load_font_source(fontdb::Source::Binary(blob)));
    }
}
