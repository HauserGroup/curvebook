//! Generative `proptest!` import-fidelity guard for `.pzfx` XML imports.
//!
//! Rule: every value written to a file is imported unchanged, or the user is told via an
//! [`ImportWarning`] naming the difference. Raw XML is built directly from ground-truth values
//! (never round-tripping through CurveBook's importer/exporter) and every cell, error side,
//! exclusion, X/Y placement, title, constant, and warning is checked against that ground truth.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use proptest::prelude::*;

use curvebook_doc::{
    Cell, CellValue, ConstantValue, DataSetColumn, DataSheet, SequenceProgression, SubcolumnMode, TableArchetype, VariableRole, XColumnMode,
};
use curvebook_format_core::error::{ImportReport, ImportWarning, ImportWarningKind};
use curvebook_format_pzfx::import_pzfx_str;

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn wrap_pzfx(body: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><PrismFile PrismXMLVersion=\"5.00\">{body}</PrismFile>")
}

fn fmt_d_elem(inner_xml: &str, excluded_attr: Option<&str>) -> String {
    match excluded_attr {
        Some(v) => format!("<d Excluded=\"{v}\">{inner_xml}</d>"),
        None => format!("<d>{inner_xml}</d>"),
    }
}

fn assert_num_close(actual: f64, expected: f64, ctx: &str) -> Result<(), TestCaseError> {
    if expected == 0.0 {
        prop_assert!(actual == 0.0, "{}: expected 0.0, got {:?}", ctx, actual);
    } else {
        let rel = (actual - expected).abs() / expected.abs();
        prop_assert!(actual.is_finite() && rel <= 1e-12, "{}: expected {:?}, got {:?} (rel={:e})", ctx, expected, actual, rel);
    }
    Ok(())
}

fn has_warning(warnings: &[ImportWarning], kind: Option<ImportWarningKind>, src: Option<&str>, needle: &str) -> bool {
    let needle_lc = needle.to_ascii_lowercase();
    warnings.iter().any(|w| {
        kind.is_none_or(|k| w.kind == k)
            && src.is_none_or(|s| w.source == s || w.message.contains(s))
            && w.message.to_ascii_lowercase().contains(&needle_lc)
    })
}

fn has_any_warning(warnings: &[ImportWarning], table_id: &str) -> bool {
    warnings.iter().any(|w| {
        matches!(w.kind, ImportWarningKind::CoercedValue | ImportWarningKind::MissingMetadata | ImportWarningKind::TruncatedMetadata)
            && (w.source == table_id || w.message.contains(table_id))
    })
}

fn import_ok(xml: &str) -> ImportReport {
    import_pzfx_str(xml).unwrap_or_else(|e| panic!("import failed: {e:?}\nXML:\n{xml}"))
}

// ---------------------------------------------------------------------------
// Shared strategies
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct WrittenCell {
    base: String,
    expected: f64,
    excluded_attr: Option<&'static str>,
    attr_excluded: bool,
    star_kind: u8, // 0=none, 1=suffix*, 2=*prefix
}

impl WrittenCell {
    fn render(&self, allow_pre: bool, allow_suf: bool) -> (String, bool) {
        let (raw, star_ex) = match self.star_kind {
            1 if allow_suf => (format!("{}*", self.base), true),
            2 if allow_pre => (format!("*{}", self.base), true),
            _ => (self.base.clone(), false),
        };
        (fmt_d_elem(&xml_escape(&raw), self.excluded_attr), star_ex)
    }
}

fn arb_num_token() -> impl Strategy<Value = (String, f64)> {
    prop_oneof![
        Just((String::from("0"), 0.0)),
        Just((String::from("-0.0"), -0.0)),
        Just((String::from(".5"), 0.5)),
        Just((String::from("-.25"), -0.25)),
        Just((String::from("+12.5"), 12.5)),
        Just((String::from("\u{2212}7.25"), -7.25)),
        Just((String::from("1e-12"), 1e-12)),
        Just((String::from("3.5E+12"), 3.5e12)),
        Just((String::from("2.75e-6"), 2.75e-6)),
        Just((String::from("-9.125e8"), -9.125e8)),
        (-50_000_i32..=50_000_i32).prop_map(|n| {
            let v = f64::from(n) / 100.0;
            (format!("{v:.2}"), v)
        }),
        (-999_i32..=999_i32, -10_i32..=10_i32).prop_map(|(m, e)| {
            let s = format!("{m}e{e}");
            let v = s.parse::<f64>().unwrap();
            (s, v)
        }),
    ]
}

fn arb_excl_attr() -> impl Strategy<Value = (Option<&'static str>, bool)> {
    prop_oneof![
        6 => Just((None, false)),
        2 => Just((Some("1"), true)),
        1 => Just((Some("true"), true)),
        1 => Just((Some("yes"), true)),
        1 => Just((Some("0"), false)),
        1 => Just((Some("false"), false)),
    ]
}

fn arb_cell_opt() -> impl Strategy<Value = Option<WrittenCell>> {
    prop_oneof![
        2 => Just(None),
        5 => (arb_num_token(), arb_excl_attr(), 0_u8..5_u8).prop_map(|((base, expected), (excluded_attr, attr_excluded), star_kind)| {
            Some(WrittenCell { base, expected, excluded_attr, attr_excluded, star_kind })
        }),
    ]
}

fn arb_iso_date() -> impl Strategy<Value = String> {
    (1995_u16..=2035_u16, 1_u8..=12_u8, 1_u8..=28_u8).prop_map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
}

// ---------------------------------------------------------------------------
// 1. Numeric scales, exclusions, sparse/ragged rows & X/Y placement
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum SimpleMode {
    Single,
    Reps(usize),
    MeanSd,
    MeanSem,
    MeanSdN,
    MeanSemN,
    MeanCvN,
}

impl SimpleMode {
    fn y_format(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Reps(_) => "replicates",
            Self::MeanSd => "SD",
            Self::MeanSem => "SEM",
            Self::MeanSdN => "SDN",
            Self::MeanSemN => "SEMN",
            Self::MeanCvN => "CVN",
        }
    }
    fn subcols(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Reps(k) => k,
            Self::MeanSd | Self::MeanSem => 2,
            Self::MeanSdN | Self::MeanSemN | Self::MeanCvN => 3,
        }
    }
    fn expected_mode(self) -> SubcolumnMode {
        match self {
            Self::Single => SubcolumnMode::Single,
            Self::Reps(k) => SubcolumnMode::RawReplicates(k),
            Self::MeanSd => SubcolumnMode::MeanSd,
            Self::MeanSem => SubcolumnMode::MeanSem,
            Self::MeanSdN => SubcolumnMode::MeanSdN,
            Self::MeanSemN => SubcolumnMode::MeanSemN,
            Self::MeanCvN => SubcolumnMode::MeanCvN,
        }
    }
}

fn check_written_cell(actual: &Cell, expected: &Option<WrittenCell>, parent_excl: bool, star_excl: bool, ctx: &str) -> Result<(), TestCaseError> {
    match expected {
        None => {
            prop_assert_eq!(&actual.value, &CellValue::Empty, "{}: expected Empty", ctx);
            prop_assert_eq!(actual.excluded, parent_excl, "{}: empty exclusion mismatch", ctx);
        }
        Some(w) => {
            let exp_excl = parent_excl || w.attr_excluded || star_excl;
            prop_assert_eq!(actual.excluded, exp_excl, "{}: exclusion mismatch for `{}`", ctx, w.base);
            match actual.value {
                CellValue::Number(v) => {
                    assert_num_close(v, w.expected, ctx)?;
                    prop_assert_eq!(actual.active_number().is_none(), exp_excl, "{}: active_number() disagrees with excluded", ctx);
                }
                ref other => prop_assert!(false, "{}: expected Number({}) for `{}`, got {:?}", ctx, w.expected, w.base, other),
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(80))]

    #[test]
    fn import_fidelity_guard_numeric_scales_exclusions_and_xy_placement(
        mode_idx in 0_u8..9,
        ev_idx in 0_u8..4,
        rows in 1_usize..=5,
        cols in 1_usize..=3,
        x_excluded in any::<bool>(),
        col_flags in prop::collection::vec(any::<bool>(), 3),
        sub_flags in prop::collection::vec(any::<bool>(), 3),
        has_row_titles in any::<bool>(),
        x_pool in prop::collection::vec(arb_cell_opt(), 5),
        y_pool in prop::collection::vec(arb_cell_opt(), 45),
    ) {
        let mode = match mode_idx {
            0 => SimpleMode::Single,
            1 => SimpleMode::Reps(1),
            2 => SimpleMode::Reps(2),
            3 => SimpleMode::Reps(3),
            4 => SimpleMode::MeanSd,
            5 => SimpleMode::MeanSem,
            6 => SimpleMode::MeanSdN,
            7 => SimpleMode::MeanSemN,
            _ => SimpleMode::MeanCvN,
        };
        let (ev_attr, suf_star, pre_star) = match ev_idx {
            0 => ("", false, false),
            1 => ("AsteriskAfterNumber", true, false),
            2 => ("AsteriskBeforeNumber", false, true),
            _ => ("Asterisk", true, true),
        };
        let y_subs = mode.subcols();
        let row_titles: Vec<String> = (0..rows).map(|r| format!("R{r}")).collect();
        let ev_part = if ev_attr.is_empty() { String::new() } else { format!(" EVFormat=\"{ev_attr}\"") };
        let rep_part = if matches!(mode, SimpleMode::Reps(_)) { format!(" Replicates=\"{y_subs}\"") } else { String::new() };
        let mut body = format!(
            "<TableSequence><Ref ID=\"t1\"/></TableSequence>\
             <Table ID=\"t1\" TableType=\"XY\" XFormat=\"numbers\" YFormat=\"{}\"{rep_part}{ev_part}><Title>XY Fidelity</Title>",
            mode.y_format()
        );
        if has_row_titles {
            body.push_str("<RowTitlesColumn><Subcolumn>");
            for rt in &row_titles {
                body.push_str(&format!("<d>{rt}</d>"));
            }
            body.push_str("</Subcolumn></RowTitlesColumn>");
        }
        let mut x_stars = Vec::with_capacity(rows);
        body.push_str(&format!("<XColumn Subcolumns=\"1\"{}><Title>Conc_X</Title><Subcolumn>", if x_excluded { " Excluded=\"1\"" } else { "" }));
        for cell in &x_pool[..rows] {
            match cell {
                None => { body.push_str("<d/>"); x_stars.push(false); }
                Some(w) => {
                    let (xml_d, sx) = w.render(pre_star, suf_star);
                    body.push_str(&xml_d);
                    x_stars.push(sx);
                }
            }
        }
        body.push_str("</Subcolumn></XColumn>");
        let mut y_stars = vec![false; cols * y_subs * rows];
        for (c, &col_ex) in col_flags.iter().enumerate().take(cols) {
            let c_ex = if col_ex { " Excluded=\"1\"" } else { "" };
            body.push_str(&format!("<YColumn Subcolumns=\"{y_subs}\"{c_ex}><Title>Y{c}</Title>"));
            for (s, &sub_ex) in sub_flags.iter().enumerate().take(y_subs) {
                let s_ex = if sub_ex { " Excluded=\"1\"" } else { "" };
                body.push_str(&format!("<Subcolumn{s_ex}>"));
                for r in 0..rows {
                    let idx = (c * y_subs + s) * rows + r;
                    match &y_pool[idx] {
                        None => body.push_str("<d/>"),
                        Some(w) => {
                            let (xml_d, sx) = w.render(pre_star, suf_star);
                            body.push_str(&xml_d);
                            y_stars[idx] = sx;
                        }
                    }
                }
                body.push_str("</Subcolumn>");
            }
            body.push_str("</YColumn>");
        }
        body.push_str("</Table>");

        let report = import_ok(&wrap_pzfx(&body));
        let TableArchetype::Xy(ref xy) = report.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected XY table");
            return Ok(());
        };
        prop_assert_eq!(xy.y_subcolumn_mode, mode.expected_mode());
        prop_assert_eq!(xy.x_title.as_str(), "Conc_X");
        prop_assert_eq!(xy.data_sets.len(), cols);
        prop_assert_eq!(xy.row_count(), rows);
        if has_row_titles {
            prop_assert_eq!(&xy.row_titles, &row_titles);
        }
        for r in 0..rows {
            check_written_cell(&xy.x_cells[r][0], &x_pool[r], x_excluded, x_stars[r], &format!("X[{r}]"))?;
        }
        for c in 0..cols {
            prop_assert_eq!(xy.data_sets[c].title.as_str(), format!("Y{c}"));
            for (s, &sub_ex) in sub_flags.iter().enumerate().take(y_subs) {
                let p_ex = col_flags[c] || sub_ex;
                for r in 0..rows {
                    let idx = (c * y_subs + s) * rows + r;
                    check_written_cell(xy.data_sets[c].cell(r, s).unwrap(), &y_pool[idx], p_ex, y_stars[idx], &format!("Y[{c}][{r},{s}]"))?;
                }
            }
        }
        prop_assert!(report.warnings.is_empty(), "clean XY numeric import warned: {:?}", report.warnings);
    }
}

// ---------------------------------------------------------------------------
// 2. Decimal commas & grouped thousands
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(80))]

    #[test]
    fn import_fidelity_guard_decimal_comma_and_grouped_thousands_declared(
        is_comma in any::<bool>(),
        picks in prop::collection::vec(0_u8..10_u8, 2..=6),
        neg_flags in prop::collection::vec(any::<bool>(), 6),
    ) {
        let sep_attr = if is_comma { "comma" } else { "dot" };
        let (t_sep, d_sep) = if is_comma { ('.', ',') } else { (',', '.') };
        let mut d_xml = String::new();
        let mut expected = Vec::with_capacity(picks.len());
        for (idx, p) in picks.into_iter().enumerate() {
            let neg = neg_flags.get(idx).copied().unwrap_or(false);
            let k = (idx as i32) + 1;
            let rem = 100 + (p as i32) * 11;
            let frac = 20 + (p as i32);
            let (raw_pos, exp_pos): (String, f64) = match p % 5 {
                0 => (format!("{}{d_sep}{frac}", k * 100 + 13), format!("{}.{frac}", k * 100 + 13).parse().unwrap()),
                1 => (format!("{k}{t_sep}{rem:03}{d_sep}{frac}"), format!("{k}{rem:03}.{frac}").parse().unwrap()),
                2 => (format!("{k}{t_sep}{rem:03}"), f64::from(k * 1000 + rem)),
                3 => (format!("{k}{t_sep}234{t_sep}567"), f64::from(k * 1_000_000 + 234_567)),
                _ => (format!("{k}{d_sep}{rem:03}"), format!("{k}.{rem:03}").parse().unwrap()),
            };
            let raw = if neg { format!("-{raw_pos}") } else { raw_pos };
            let exp = if neg { -exp_pos } else { exp_pos };
            d_xml.push_str(&format!("<d>{raw}</d>"));
            expected.push((raw, exp));
        }
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"sep\"/></TableSequence>\
             <Table ID=\"sep\" TableType=\"OneWay\" DecimalSeparator=\"{sep_attr}\"><Title>Sep</Title>\
             <YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn>{d_xml}</Subcolumn></YColumn></Table>"
        ));
        let report = import_ok(&xml);
        let TableArchetype::Column(ref col) = report.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected Column");
            return Ok(());
        };
        for (r, (raw, exp)) in expected.iter().enumerate() {
            match col.data_sets[0].cell(r, 0).unwrap().value {
                CellValue::Number(actual) => assert_num_close(actual, *exp, &format!("sep={sep_attr} r={r} raw=`{raw}`"))?,
                ref other => prop_assert!(false, "sep={} r={} raw=`{}`: expected Number({}), got {:?}", sep_attr, r, raw, exp, other),
            }
        }
        prop_assert!(report.warnings.is_empty(), "declared {sep_attr} table warned: {:?}", report.warnings);
    }

    #[test]
    fn import_fidelity_guard_ambiguous_lone_group_warns_or_matches_context(
        int_p in 1_u32..=99,
        frac_p in 100_u32..=999,
        use_dot_sep in any::<bool>(),
        context_kind in 0_u8..3_u8,
        decimals_attr in prop::option::of(0_u8..=4),
    ) {
        let sep = if use_dot_sep { '.' } else { ',' };
        let token = format!("{int_p}{sep}{frac_p:03}");
        let as_decimal: f64 = format!("{int_p}.{frac_p:03}").parse().unwrap();
        let as_thousands = f64::from(int_p * 1000 + frac_p);
        let ctx_cell = match context_kind { 1 => Some("12,5"), 2 => Some("12.5"), _ => None };
        let dec_part = decimals_attr.map_or_else(String::new, |d| format!(" Decimals=\"{d}\""));
        let ctx_xml = ctx_cell.map_or_else(String::new, |c| format!("<d>{c}</d>"));
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"amb\"/></TableSequence>\
             <Table ID=\"amb\" TableType=\"OneWay\"><Title>Ambig</Title>\
             <YColumn Subcolumns=\"1\"{dec_part}><Title>Y</Title><Subcolumn>{ctx_xml}<d>{token}</d></Subcolumn></YColumn></Table>"
        ));
        let report = import_ok(&xml);
        let TableArchetype::Column(ref col) = report.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected Column");
            return Ok(());
        };
        let actual = &col.data_sets[0].cell(usize::from(ctx_cell.is_some()), 0).unwrap().value;
        let warned = has_any_warning(&report.warnings, "amb");
        match (use_dot_sep, context_kind) {
            (false, 0) => prop_assert!(warned, "ambiguous `{token}` without context must warn: {:?}", report.warnings),
            (true, 1) => {
                match actual {
                    CellValue::Number(v) => assert_num_close(*v, as_thousands, &format!("`{token}` beside `12,5`"))?,
                    other => prop_assert!(false, "expected Number({}), got {:?}", as_thousands, other),
                }
                prop_assert!(warned, "lone dot `{token}` beside `12,5` must warn: {:?}", report.warnings);
            }
            (false, 2) => match actual {
                CellValue::Number(v) => assert_num_close(*v, as_thousands, &format!("`{token}` beside `12.5`"))?,
                other => prop_assert!(false, "expected Number({}), got {:?}", as_thousands, other),
            },
            (false, 1) | (true, 0 | 2) => match actual {
                CellValue::Number(v) => assert_num_close(*v, as_decimal, &format!("`{token}` ctx={context_kind}"))?,
                other => prop_assert!(false, "expected Number({}), got {:?}", as_decimal, other),
            },
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Rich text & superscripts/subscripts (CB-1753 + <Font Super/Sub> siblings)
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn import_fidelity_guard_script_numbers_never_concatenate(
        base_int in 1_u32..=999,
        base_frac in prop::option::of(1_u32..=99),
        script_val in "[0-9a-z]{1,2}",
        tag_idx in 0_u8..6,
        in_info in any::<bool>(),
    ) {
        let base = base_frac.map_or_else(|| base_int.to_string(), |f| format!("{base_int}.{f}"));
        let (wrapped, exp_tag) = match tag_idx {
            0 => (format!("<SUP>{script_val}</SUP>"), "sup"),
            1 => (format!("<SUB>{script_val}</SUB>"), "sub"),
            2 => (format!("<Font Super=\"1\">{script_val}</Font>"), "sup"),
            3 => (format!("<Font Superscript=\"1\">{script_val}</Font>"), "sup"),
            4 => (format!("<Font Sub=\"1\">{script_val}</Font>"), "sub"),
            _ => (format!("<Font Subscript=\"1\">{script_val}</Font>"), "sub"),
        };
        let d_inner = format!("{base}{wrapped}");
        let exp_text = format!("{base}<{exp_tag}>{script_val}</{exp_tag}>");
        let glued_num: Option<f64> = format!("{base}{script_val}").parse().ok();

        if in_info {
            let xml = wrap_pzfx(&format!(
                "<InfoSequence><Ref ID=\"I0\"/></InfoSequence>\
                 <Info ID=\"I0\"><Title>Meta</Title><Constant><Name>Val</Name><Value>{d_inner}</Value></Constant></Info><TableSequence/>"
            ));
            let report = import_ok(&xml);
            match &report.document.info_sheets[0].constants[0].value {
                ConstantValue::Text(t) => prop_assert_eq!(t, &exp_text, "info constant mismatch for `{}`", d_inner),
                ConstantValue::Number(v) => prop_assert!(false, "info `{d_inner}` glued into Number({v}) (glued={glued_num:?}); warnings={:?}", report.warnings),
                other => prop_assert!(false, "unexpected info value for `{}`: {:?}", d_inner, other),
            }
            if glued_num.is_some() {
                prop_assert!(has_any_warning(&report.warnings, "I0"), "numeric script constant `{d_inner}` must warn: {:?}", report.warnings);
            }
        } else {
            let xml = wrap_pzfx(&format!(
                "<TableSequence><Ref ID=\"T0\"/></TableSequence>\
                 <Table ID=\"T0\" TableType=\"OneWay\"><Title>ScriptCells</Title>\
                 <YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn><d>{d_inner}</d></Subcolumn></YColumn></Table>"
            ));
            let report = import_ok(&xml);
            let TableArchetype::Column(ref col) = report.document.data_sheets[0].archetype else {
                prop_assert!(false, "expected Column");
                return Ok(());
            };
            match &col.data_sets[0].cell(0, 0).unwrap().value {
                CellValue::Text(t) => prop_assert_eq!(t, &exp_text, "cell script mismatch for `{}`", d_inner),
                CellValue::Number(v) => prop_assert!(false, "cell `{d_inner}` glued into Number({v}) (glued={glued_num:?}); warnings={:?}", report.warnings),
                other => prop_assert!(false, "unexpected cell value for `{}`: {:?}", d_inner, other),
            }
            prop_assert!(has_any_warning(&report.warnings, "T0"), "script cell `{d_inner}` must warn: {:?}", report.warnings);
        }
    }

    #[test]
    fn import_fidelity_guard_richtext_titles_and_entities_preserve_content(
        label in "[A-Za-z0-9 ]{1,10}",
        symbol_ch in prop::sample::select(vec!['a', 'b', 'g', 'm']),
        use_bold in any::<bool>(),
        use_italic in any::<bool>(),
        use_underline in any::<bool>(),
        with_entity in any::<bool>(),
    ) {
        let mut inner = xml_escape(label.trim());
        if inner.is_empty() { inner = String::from("Group"); }
        if with_entity { inner.push_str(" &amp; &lt;x&gt;"); }
        if use_underline { inner = format!("<U>{inner}</U>"); }
        if use_italic { inner = format!("<I>{inner}</I>"); }
        if use_bold { inner = format!("<B>{inner}</B>"); }
        let expected_greek = match symbol_ch { 'a' => 'α', 'b' => 'β', 'g' => 'γ', _ => 'μ' };
        inner.push_str(&format!(" <Font Face=\"Symbol\">{symbol_ch}</Font>"));

        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"RT\"/></TableSequence>\
             <Table ID=\"RT\" TableType=\"OneWay\"><Title>{inner}</Title>\
             <YColumn Subcolumns=\"1\"><Title>{inner}</Title><Subcolumn><d>1.5</d></Subcolumn></YColumn></Table>"
        ));
        let report = import_ok(&xml);
        let ds = &report.document.data_sheets[0];
        prop_assert!(ds.title.contains(expected_greek), "missing {expected_greek} in `{}`", ds.title);
        if use_bold { prop_assert!(ds.title.contains("<b>") && ds.title.contains("</b>"), "lost bold in `{}`", ds.title); }
        if use_italic { prop_assert!(ds.title.contains("<i>") && ds.title.contains("</i>"), "lost italic in `{}`", ds.title); }
        if use_underline { prop_assert!(ds.title.contains("<u>") && ds.title.contains("</u>"), "lost underline in `{}`", ds.title); }
        if with_entity { prop_assert!(ds.title.contains('&') && ds.title.contains("<x>"), "bad entities in `{}`", ds.title); }
        let TableArchetype::Column(ref col) = ds.archetype else {
            prop_assert!(false, "expected Column");
            return Ok(());
        };
        prop_assert_eq!(col.data_sets[0].title.as_str(), ds.title.as_str());
        prop_assert_eq!(col.data_sets[0].cell(0, 0).unwrap().active_number(), Some(1.5));
        prop_assert!(report.warnings.is_empty(), "clean rich-text table warned: {:?}", report.warnings);
    }
}

// ---------------------------------------------------------------------------
// 4. Asymmetric error subcolumns (lower AND upper verified individually)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AsymFmt {
    LowHigh,
    UpperLowerLimits,
    MedianIqr,
}

impl AsymFmt {
    fn attr(self) -> &'static str {
        match self {
            Self::LowHigh => "low-high",
            Self::UpperLowerLimits => "upper-lower-limits",
            Self::MedianIqr => "median-iqr",
        }
    }
    fn mode(self) -> SubcolumnMode {
        match self {
            Self::LowHigh => SubcolumnMode::MeanLowHigh,
            Self::UpperLowerLimits => SubcolumnMode::UpperLowerLimits,
            Self::MedianIqr => SubcolumnMode::MedianIqr,
        }
    }
    fn default_upper_first(self) -> bool {
        matches!(self, Self::UpperLowerLimits)
    }
    fn title_pairs(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::LowHigh => &[("-Error", "+Error"), ("Low", "High"), ("Lower Err", "Upper Err"), ("Minus", "Plus"), ("Min", "Max")],
            Self::UpperLowerLimits => &[("Lower", "Upper"), ("Lower CI", "Upper CI"), ("Low", "High"), ("Min", "Max")],
            Self::MedianIqr => &[("Lower", "Upper"), ("Low", "High"), ("Min", "Max")],
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum TitlePlacement {
    InlineSubcolumn,
    TableShared,
    PerColumnOwnSet,
}

fn check_dataset_asym_row(
    ds: &DataSetColumn,
    row: usize,
    exp: [Option<(f64, bool)>; 3],
    exp_titles: [&str; 3],
    ctx: &str,
) -> Result<(), TestCaseError> {
    for (slot, (exp_cell, exp_title)) in exp.into_iter().zip(exp_titles).enumerate() {
        let actual = ds.cell(row, slot).unwrap();
        match exp_cell {
            None => {
                prop_assert_eq!(&actual.value, &CellValue::Empty, "{} slot {}: expected Empty", ctx, slot);
                prop_assert!(!actual.excluded, "{} slot {}: expected non-excluded Empty", ctx, slot);
            }
            Some((v, ex)) => {
                prop_assert_eq!(actual.excluded, ex, "{} slot {}: exclusion mismatch", ctx, slot);
                match actual.value {
                    CellValue::Number(got) => assert_num_close(got, v, &format!("{ctx} slot {slot}"))?,
                    ref other => prop_assert!(false, "{} slot {}: expected Number({}), got {:?}", ctx, slot, v, other),
                }
            }
        }
        if !exp_title.is_empty() {
            prop_assert_eq!(
                ds.subcolumn_titles.get(slot).map_or("", String::as_str),
                exp_title,
                "{} slot {}: titles={:?}",
                ctx,
                slot,
                ds.subcolumn_titles
            );
        }
    }
    Ok(())
}

fn run_asym_check(
    fmt: AsymFmt,
    archetype_idx: u8,
    placement: TitlePlacement,
    wire_subs: &[(&str, f64, bool)],
    exp_slots: [Option<(f64, bool)>; 3],
    exp_titles: [&str; 3],
) -> Result<(), TestCaseError> {
    let table_type = match archetype_idx {
        0 => "XY",
        1 => "OneWay",
        _ => "TwoWay",
    };
    let mut inner = String::new();
    if matches!(placement, TitlePlacement::TableShared | TitlePlacement::PerColumnOwnSet) {
        let own = usize::from(matches!(placement, TitlePlacement::PerColumnOwnSet));
        inner.push_str(&format!("<SubColumnTitles OwnSet=\"{own}\">"));
        for &(t, _, _) in wire_subs {
            inner.push_str(&format!("<Subcolumn><d>{}</d></Subcolumn>", xml_escape(t)));
        }
        inner.push_str("</SubColumnTitles>");
    }
    if archetype_idx == 0 {
        inner.push_str("<XColumn Subcolumns=\"1\"><Title>X</Title><Subcolumn><d>1</d></Subcolumn></XColumn>");
    }
    inner.push_str(&format!("<YColumn Subcolumns=\"{}\"><Title>A</Title>", wire_subs.len()));
    for &(t, v, ex) in wire_subs {
        let title_xml = if matches!(placement, TitlePlacement::InlineSubcolumn) && !t.is_empty() {
            format!("<Title>{}</Title>", xml_escape(t))
        } else {
            String::new()
        };
        inner.push_str(&format!("<Subcolumn>{title_xml}{}</Subcolumn>", fmt_d_elem(&v.to_string(), ex.then_some("1"))));
    }
    inner.push_str("</YColumn>");
    let xml = wrap_pzfx(&format!(
        "<TableSequence><Ref ID=\"asym\"/></TableSequence>\
         <Table ID=\"asym\" TableType=\"{table_type}\" YFormat=\"{}\"><Title>Asym</Title>{inner}</Table>",
        fmt.attr()
    ));
    let report = import_ok(&xml);
    let ds = match &report.document.data_sheets[0].archetype {
        TableArchetype::Xy(t) => {
            prop_assert_eq!(t.y_subcolumn_mode, fmt.mode());
            &t.data_sets[0]
        }
        TableArchetype::Column(t) => {
            prop_assert_eq!(t.subcolumn_mode, fmt.mode());
            &t.data_sets[0]
        }
        TableArchetype::Grouped(t) => {
            prop_assert_eq!(t.subcolumn_mode, fmt.mode());
            &t.data_sets[0]
        }
        other => {
            prop_assert!(false, "unexpected archetype: {:?}", other);
            return Ok(());
        }
    };
    let ctx = format!("{table_type} {} {placement:?} wire={wire_subs:?}", fmt.attr());
    check_dataset_asym_row(ds, 0, exp_slots, exp_titles, &ctx)?;
    if wire_subs.len() == 2 {
        prop_assert!(
            has_warning(&report.warnings, Some(ImportWarningKind::MissingMetadata), Some("asym"), "left empty"),
            "{ctx}: missing warning: {:?}",
            report.warnings
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(80))]

    #[test]
    fn import_fidelity_guard_asymmetric_error_subcolumns_and_titles(
        fmt_idx in 0_u8..3,
        archetype_idx in 0_u8..3,
        layout_idx in 0_u8..4,
        title_kind in 0_u8..3,
        placement_idx in 0_u8..3,
        center in -200_i32..=200,
        lower_val in 1_i32..=100,
        upper_val in 101_i32..=250,
        ex_flags in prop::collection::vec(any::<bool>(), 3),
    ) {
        let fmt = match fmt_idx { 0 => AsymFmt::LowHigh, 1 => AsymFmt::UpperLowerLimits, _ => AsymFmt::MedianIqr };
        let (low_title, high_title) = fmt.title_pairs()[(center.unsigned_abs() as usize) % fmt.title_pairs().len()];
        let placement = match placement_idx { 0 => TitlePlacement::InlineSubcolumn, 1 => TitlePlacement::TableShared, _ => TitlePlacement::PerColumnOwnSet };
        let c = f64::from(center);
        let lo = if matches!(fmt, AsymFmt::LowHigh) { f64::from(lower_val) / 10.0 } else { c - f64::from(lower_val) / 10.0 };
        let hi = if matches!(fmt, AsymFmt::LowHigh) { f64::from(upper_val) / 10.0 } else { c + f64::from(upper_val) / 10.0 };
        let (ex_c, ex_lo, ex_hi) = (ex_flags[0], ex_flags[1], ex_flags[2]);
        type AsymCase<'a> = (Vec<(&'a str, f64, bool)>, [Option<(f64, bool)>; 3], [&'a str; 3]);
        let (wire_subs, exp_slots, exp_titles): AsymCase<'_> = match layout_idx {
            0 => match title_kind {
                0 => (vec![("Center", c, ex_c), (low_title, lo, ex_lo), (high_title, hi, ex_hi)], [Some((c, ex_c)), Some((lo, ex_lo)), Some((hi, ex_hi))], ["Center", low_title, high_title]),
                1 => (vec![("Center", c, ex_c), (low_title, lo, ex_lo), ("", hi, ex_hi)], [Some((c, ex_c)), Some((lo, ex_lo)), Some((hi, ex_hi))], ["Center", low_title, ""]),
                _ => {
                    let exp = if fmt.default_upper_first() { [Some((c, ex_c)), Some((hi, ex_hi)), Some((lo, ex_lo))] } else { [Some((c, ex_c)), Some((lo, ex_lo)), Some((hi, ex_hi))] };
                    (vec![("Center", c, ex_c), ("", lo, ex_lo), ("", hi, ex_hi)], exp, ["Center", "", ""])
                }
            },
            1 => match title_kind {
                0 => (vec![("Center", c, ex_c), (high_title, hi, ex_hi), (low_title, lo, ex_lo)], [Some((c, ex_c)), Some((lo, ex_lo)), Some((hi, ex_hi))], ["Center", low_title, high_title]),
                1 => (vec![("Center", c, ex_c), (high_title, hi, ex_hi), ("", lo, ex_lo)], [Some((c, ex_c)), Some((lo, ex_lo)), Some((hi, ex_hi))], ["Center", "", high_title]),
                _ => {
                    let exp = if fmt.default_upper_first() { [Some((c, ex_c)), Some((lo, ex_lo)), Some((hi, ex_hi))] } else { [Some((c, ex_c)), Some((hi, ex_hi)), Some((lo, ex_lo))] };
                    (vec![("Center", c, ex_c), ("", hi, ex_hi), ("", lo, ex_lo)], exp, ["Center", "", ""])
                }
            },
            2 => {
                let t1 = if title_kind == 2 && fmt.default_upper_first() { "" } else { high_title };
                (vec![("Center", c, ex_c), (t1, hi, ex_hi)], [Some((c, ex_c)), None, Some((hi, ex_hi))], ["Center", "", t1])
            }
            _ => (vec![("Center", c, ex_c), (low_title, lo, ex_lo)], [Some((c, ex_c)), Some((lo, ex_lo)), None], ["Center", low_title, ""]),
        };
        run_asym_check(fmt, archetype_idx, placement, &wire_subs, exp_slots, exp_titles)?;
    }

    #[test]
    fn import_fidelity_guard_plus_minus_duplicates_error_to_both_sides_with_warning(
        center in -500_i32..=500,
        err in 1_i32..=200,
        ex_err in any::<bool>(),
    ) {
        let c = f64::from(center) / 10.0;
        let e = f64::from(err) / 10.0;
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"pm\"/></TableSequence>\
             <Table ID=\"pm\" TableType=\"TwoWay\" YFormat=\"PlusMinus\"><Title>PM</Title>\
             <YColumn Subcolumns=\"2\"><Title>A</Title><Subcolumn><d>{c}</d></Subcolumn><Subcolumn>{}</Subcolumn></YColumn></Table>",
            fmt_d_elem(&e.to_string(), ex_err.then_some("1"))
        ));
        let report = import_ok(&xml);
        let TableArchetype::Grouped(ref g) = report.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected Grouped");
            return Ok(());
        };
        prop_assert_eq!(g.subcolumn_mode, SubcolumnMode::MeanLowHigh);
        check_dataset_asym_row(&g.data_sets[0], 0, [Some((c, false)), Some((e, ex_err)), Some((e, ex_err))], ["", "", ""], "PlusMinus")?;
        prop_assert!(has_warning(&report.warnings, Some(ImportWarningKind::CoercedValue), Some("pm"), "PlusMinus"));
    }
}

// ---------------------------------------------------------------------------
// 5. Dates, start-end dates, generated sequences & dotted dates
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn import_fidelity_guard_startenddate_preserves_both_dates_and_exclusions(
        rows in 1_usize..=5,
        start_dates in prop::collection::vec(arb_iso_date(), 5),
        end_dates in prop::collection::vec(arb_iso_date(), 5),
        start_excl in prop::collection::vec(any::<bool>(), 5),
        end_excl in prop::collection::vec(any::<bool>(), 5),
        y_vals in prop::collection::vec(-1000_i32..=1000, 5),
        include_adv_end in any::<bool>(),
    ) {
        let (mut x0, mut x1, mut a0, mut a1, mut y_s) = (String::new(), String::new(), String::new(), String::new(), String::new());
        for r in 0..rows {
            x0.push_str(&format!("<d>{}</d>", r * 7));
            x1.push_str(&format!("<d>{}</d>", r * 7 + 3));
            a0.push_str(&fmt_d_elem(&start_dates[r], start_excl[r].then_some("1")));
            if include_adv_end {
                a1.push_str(&fmt_d_elem(&end_dates[r], end_excl[r].then_some("1")));
            }
            y_s.push_str(&format!("<d>{}</d>", y_vals[r]));
        }
        let adv_subs = if include_adv_end { format!("<Subcolumn>{a0}</Subcolumn><Subcolumn>{a1}</Subcolumn>") } else { format!("<Subcolumn>{a0}</Subcolumn>") };
        let adv_n = if include_adv_end { 2 } else { 1 };
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"se\"/></TableSequence>\
             <Table ID=\"se\" TableType=\"XY\" XFormat=\"startenddate\"><Title>Dates</Title>\
             <XColumn Subcolumns=\"2\"><Title>Days</Title><Subcolumn>{x0}</Subcolumn><Subcolumn>{x1}</Subcolumn></XColumn>\
             <XAdvancedColumn Subcolumns=\"{adv_n}\" Version=\"1\"><Title>Calendar</Title>{adv_subs}</XAdvancedColumn>\
             <YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn>{y_s}</Subcolumn></YColumn></Table>"
        ));
        let report = import_ok(&xml);
        let ds = &report.document.data_sheets[0];
        let TableArchetype::Xy(ref xy) = ds.archetype else {
            prop_assert!(false, "expected XY");
            return Ok(());
        };
        let is_date_mode = matches!(xy.x_mode, XColumnMode::DateOrElapsedTime { .. });
        prop_assert!(is_date_mode, "expected DateOrElapsedTime, got {:?}", xy.x_mode);
        for r in 0..rows {
            prop_assert_eq!(xy.x_cells[r][0].active_number(), Some((r * 7) as f64));
            prop_assert_eq!(xy.data_sets[0].cell(r, 0).unwrap().active_number(), Some(f64::from(y_vals[r])));
        }
        let fm = ds.format_metadata.as_ref().expect("format_metadata");
        prop_assert_eq!(&fm.x_time_display.as_ref().expect("x_time_display").formatted_labels, &start_dates[..rows]);
        if start_excl[..rows].iter().any(|&e| e) {
            prop_assert!(
                has_warning(&report.warnings, None, Some("se"), "XAdvancedColumn")
                    && has_warning(&report.warnings, None, Some("se"), "excluded"),
                "dropped Excluded=\"1\" on XAdvancedColumn start dates must warn: {:?}",
                report.warnings
            );
        }
        if include_adv_end {
            prop_assert_eq!(fm.x_error_cells.len(), rows);
            for r in 0..rows {
                prop_assert_eq!(&fm.x_error_cells[r].value, &CellValue::Text(end_dates[r].clone()));
                prop_assert_eq!(fm.x_error_cells[r].excluded, end_excl[r], "end-date exclusion mismatch at row {}", r);
            }
            prop_assert!(!has_warning(&report.warnings, Some(ImportWarningKind::CoercedValue), Some("se"), "XColumn"));
        } else {
            prop_assert!(has_warning(&report.warnings, Some(ImportWarningKind::CoercedValue), Some("se"), "XColumn"), "missing warning: {:?}", report.warnings);
        }
    }

    #[test]
    fn import_fidelity_guard_series_x_and_dotted_date_x(
        start in -500_i32..=500,
        step in 1_i32..=200,
        rows in 1_usize..=5,
        use_comma in any::<bool>(),
        y_vals in prop::collection::vec(-1000_i32..=1000, 5),
        day in 1_u8..=28,
        month in 1_u8..=12,
        has_display in any::<bool>(),
    ) {
        let s_f = f64::from(start) / 10.0;
        let step_f = f64::from(step) / 10.0;
        let fmt_s = |v: f64| if use_comma { v.to_string().replace('.', ",") } else { v.to_string() };
        let y_xml: String = y_vals[..rows].iter().map(|v| format!("<d>{v}</d>")).collect();
        let ser_xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"ser\"/></TableSequence>\
             <Table ID=\"ser\" TableType=\"XY\" XFormat=\"series\" StartAt=\"{}\" Interval=\"{}\"><Title>Seq</Title>\
             <XColumn Subcolumns=\"1\"><Title>X</Title><Subcolumn>{}</Subcolumn></XColumn>\
             <YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn>{y_xml}</Subcolumn></YColumn></Table>",
            fmt_s(s_f), fmt_s(step_f), "<d/>".repeat(rows),
        ));
        let ser_rep = import_ok(&ser_xml);
        let TableArchetype::Xy(ref xy) = ser_rep.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected XY");
            return Ok(());
        };
        prop_assert_eq!(&xy.x_mode, &XColumnMode::GeneratedSequence { start: s_f, step: step_f, progression: SequenceProgression::Arithmetic });
        for (r, &y_val) in y_vals.iter().enumerate().take(rows) {
            assert_num_close(xy.x_value_at(r).unwrap(), s_f + step_f * (r as f64), &format!("series X[{r}]"))?;
            prop_assert_eq!(xy.data_sets[0].cell(r, 0).unwrap().active_number(), Some(f64::from(y_val)));
        }

        let token = format!("{day}.{month:02}");
        let adv = if has_display {
            format!("<XAdvancedColumn Subcolumns=\"1\" Version=\"1\"><Subcolumn><d>{day}-M{month}</d></Subcolumn></XAdvancedColumn>")
        } else {
            String::new()
        };
        let dt_xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"dt\"/></TableSequence>\
             <Table ID=\"dt\" TableType=\"XY\" XFormat=\"date\"><Title>D</Title>\
             <XColumn Subcolumns=\"1\"><Title>Date</Title><Subcolumn><d>{token}</d></Subcolumn></XColumn>{adv}\
             <YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn><d>42</d></Subcolumn></YColumn></Table>"
        ));
        let dt_rep = import_ok(&dt_xml);
        let warned = has_warning(&dt_rep.warnings, Some(ImportWarningKind::CoercedValue), Some("dt"), "day.month");
        if has_display {
            prop_assert!(!warned, "unexpected day.month warning with display dates: {:?}", dt_rep.warnings);
        } else {
            prop_assert!(warned, "missing day.month warning for `{token}`: {:?}", dt_rep.warnings);
        }
    }
}

// ---------------------------------------------------------------------------
// 6. All other archetypes + Info constants + sequence ordering + X errors
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn import_fidelity_guard_all_archetypes_and_info_constants(
        rows in 1_usize..=4,
        n_units_g0 in 1_usize..=3,
        n_units_g1 in 1_usize..=3,
        const_num in -500_i32..=500,
        leading_zero in 1_u8..=99,
        iso_date in arb_iso_date(),
        mv_cat in any::<bool>(),
        seed in any::<u32>(),
    ) {
        let y_int = |r: usize, c: usize| -> i32 { ((seed as usize + r * 17 + c * 31) % 200) as i32 };
        let lz_str = format!("0{leading_zero}");
        let mut body = format!(
            "<InfoSequence><Ref ID=\"i1\"/></InfoSequence>\
             <Info ID=\"i1\"><Title>StudyInfo</Title>\
               <Constant><Name>Temp</Name><Value>{const_num}</Value><Units>C</Units></Constant>\
               <Constant><Name>Code</Name><Value>{lz_str}</Value></Constant>\
               <Constant><Name>Day</Name><Value>{iso_date}</Value></Constant>\
               <Constant><Name/><Value>fallback_val</Value></Constant>\
             </Info>\
             <TableSequence><Ref ID=\"cont\"/><Ref ID=\"surv\"/><Ref ID=\"pow\"/><Ref ID=\"mv\"/><Ref ID=\"nest\"/></TableSequence>"
        );
        body.push_str("<Table ID=\"cont\" TableType=\"Contingency\"><Title>Cont</Title>");
        for c in 0..2 {
            let d: String = (0..rows).map(|r| format!("<d>{}</d>", y_int(r, c))).collect();
            body.push_str(&format!("<YColumn Subcolumns=\"1\"><Title>C{c}</Title><Subcolumn>{d}</Subcolumn></YColumn>"));
        }
        body.push_str("</Table>");

        let times: String = (0..rows).map(|r| format!("<d>{}</d>", (r + 1) * 5)).collect();
        let statuses: Vec<u8> = (0..rows).map(|r| ((seed as usize + r) % 2) as u8).collect();
        let st_xml: String = statuses.iter().map(|s| format!("<d>{s}</d>")).collect();
        body.push_str(&format!(
            "<Table ID=\"surv\" TableType=\"Survival\"><Title>Surv</Title>\
             <XColumn Subcolumns=\"1\"><Title>T</Title><Subcolumn>{times}</Subcolumn></XColumn>\
             <YColumn Subcolumns=\"1\"><Title>Arm</Title><Subcolumn>{st_xml}</Subcolumn></YColumn></Table>"
        ));

        let slices: String = (0..rows).map(|r| format!("<d>S{r}</d>")).collect();
        let pcts: String = (0..rows).map(|r| format!("<d>{}</d>", y_int(r, 3) + 1)).collect();
        body.push_str(&format!(
            "<Table ID=\"pow\" TableType=\"PartsOfWhole\"><Title>PoW</Title>\
             <XColumn Subcolumns=\"1\"><Subcolumn>{slices}</Subcolumn></XColumn>\
             <YColumn Subcolumns=\"1\"><Title>Share</Title><Subcolumn>{pcts}</Subcolumn></YColumn></Table>"
        ));

        let mv_type = if mv_cat { "Categorical" } else { "Continues" };
        let mv_d: String = (0..rows).map(|r| format!("<d>{}</d>", y_int(r, 4))).collect();
        body.push_str(&format!(
            "<Table ID=\"mv\" TableType=\"MultipleVariables\"><Title>MV</Title>\
             <YColumn Subcolumns=\"1\" MVType=\"{mv_type}\"><Title>Var</Title><Subcolumn>{mv_d}</Subcolumn></YColumn></Table>"
        ));

        let max_u = n_units_g0.max(n_units_g1);
        body.push_str(&format!("<Table ID=\"nest\" TableType=\"Nested\" Replicates=\"{max_u}\"><Title>Nest</Title>"));
        for (g, nu) in [(0, n_units_g0), (1, n_units_g1)] {
            body.push_str(&format!("<YColumn Subcolumns=\"{nu}\"><Title>G{g}</Title>"));
            for u in 0..nu {
                let d: String = (0..rows).map(|r| format!("<d>{}</d>", y_int(r, 10 + g * 5 + u))).collect();
                body.push_str(&format!("<Subcolumn><Title>U{g}_{u}</Title>{d}</Subcolumn>"));
            }
            body.push_str("</YColumn>");
        }
        body.push_str("</Table>");

        let report = import_ok(&wrap_pzfx(&body));
        let info = &report.document.info_sheets[0];
        prop_assert_eq!(&info.get_constant("Temp").unwrap().value, &ConstantValue::Number(f64::from(const_num)));
        prop_assert_eq!(info.get_constant("Temp").unwrap().units.as_deref(), Some("C"));
        prop_assert_eq!(&info.get_constant("Code").unwrap().value, &ConstantValue::Text(lz_str));
        prop_assert_eq!(&info.get_constant("Day").unwrap().value, &ConstantValue::Date(iso_date));
        prop_assert_eq!(info.constants.len(), 4);
        prop_assert_eq!(&info.constants[3].value, &ConstantValue::Text(String::from("fallback_val")));

        let TableArchetype::Contingency(ref cont) = report.document.data_sheets[0].archetype else { prop_assert!(false, "expected Contingency"); return Ok(()); };
        prop_assert_eq!(cont.data_sets.len(), 2);
        for (c, ds) in cont.data_sets.iter().enumerate() {
            for r in 0..rows {
                prop_assert_eq!(ds.cell(r, 0).unwrap().active_number(), Some(f64::from(y_int(r, c))));
            }
        }
        let TableArchetype::Survival(ref surv) = report.document.data_sheets[1].archetype else { prop_assert!(false, "expected Survival"); return Ok(()); };
        for (r, &st) in statuses.iter().enumerate() {
            prop_assert_eq!(surv.times[r].active_number(), Some(((r + 1) * 5) as f64));
            prop_assert_eq!(surv.cohorts[0].cell(r, 0).unwrap().active_number(), Some(f64::from(st)));
        }
        let TableArchetype::PartsOfWhole(ref pow) = report.document.data_sheets[2].archetype else { prop_assert!(false, "expected PartsOfWhole"); return Ok(()); };
        for r in 0..rows {
            prop_assert_eq!(pow.slice_labels[r].as_str(), format!("S{r}"));
            prop_assert_eq!(pow.data_sets[0].cell(r, 0).unwrap().active_number(), Some(f64::from(y_int(r, 3) + 1)));
        }
        let TableArchetype::MultipleVariables(ref mv) = report.document.data_sheets[3].archetype else { prop_assert!(false, "expected MultipleVariables"); return Ok(()); };
        prop_assert_eq!(mv.variables[0].role, if mv_cat { VariableRole::Categorical } else { VariableRole::Continuous });
        for r in 0..rows { prop_assert_eq!(mv.variables[0].cells[r].active_number(), Some(f64::from(y_int(r, 4)))); }
        let TableArchetype::Nested(ref nest) = report.document.data_sheets[4].archetype else { prop_assert!(false, "expected Nested"); return Ok(()); };
        for (g, nu) in [(0, n_units_g0), (1, n_units_g1)] {
            prop_assert_eq!(nest.groups[g].biological_unit_count(), nu);
            for u in 0..nu {
                prop_assert_eq!(nest.groups[g].subcolumn_titles[u].as_str(), format!("U{g}_{u}"));
                for r in 0..rows { prop_assert_eq!(nest.groups[g].cells[r][u].active_number(), Some(f64::from(y_int(r, 10 + g * 5 + u)))); }
            }
        }
    }

    #[test]
    fn import_fidelity_guard_non_finite_and_malformed_tokens_preserve_and_warn(
        token in prop::sample::select(vec![
            "NaN", "Inf", "-Inf", "infinity", "1e999", "1e-999", "-1e-999", "1,5e-999", "1e-324",
            "0e-999", "5e-324",
            "12,34.5", "1,2,3", "1.2.3", "1 234,56", "1 234.56",
            "1\u{00a0}234,56", "NA", "#N/A", "NULL", ".",
        ]),
        ex_attr in any::<bool>(),
        in_info in any::<bool>(),
    ) {
        let is_exact_zero = token == "0e-999";
        let is_min_subnormal = token == "5e-324";
        let is_underflow = matches!(token, "1e-999" | "-1e-999" | "1,5e-999" | "1e-324");
        if in_info {
            let xml = wrap_pzfx(&format!(
                "<InfoSequence><Ref ID=\"nf\"/></InfoSequence>\
                 <Info ID=\"nf\"><Title>SpecialInfo</Title><Constant><Name>V</Name><Value>{token}</Value></Constant></Info><TableSequence/>"
            ));
            let report = import_ok(&xml);
            match &report.document.info_sheets[0].constants[0].value {
                ConstantValue::Text(t) => {
                    prop_assert_eq!(t, token, "info token altered");
                    if is_underflow || matches!(token, "1e999" | "12,34.5" | "1,2,3" | "1.2.3") {
                        prop_assert!(has_any_warning(&report.warnings, "nf"), "info kept `{token}` as text without warning: {:?}", report.warnings);
                    }
                }
                ConstantValue::Number(v) => {
                    prop_assert!(is_exact_zero || is_min_subnormal, "info token `{token}` became unexpected Number({v})");
                    if is_exact_zero { prop_assert_eq!(*v, 0.0); }
                    if is_min_subnormal { prop_assert_eq!(*v, 5e-324); }
                    prop_assert!(report.warnings.is_empty(), "exact `{token}` warned unexpectedly: {:?}", report.warnings);
                }
                other => prop_assert!(false, "unexpected info value for `{}`: {:?}", token, other),
            }
            return Ok(());
        }
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"nf\"/></TableSequence>\
             <Table ID=\"nf\" TableType=\"OneWay\"><Title>SpecialTokens</Title>\
             <YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn>{}</Subcolumn></YColumn></Table>",
            fmt_d_elem(token, ex_attr.then_some("1"))
        ));
        let report = import_ok(&xml);
        let TableArchetype::Column(ref col) = report.document.data_sheets[0].archetype else { prop_assert!(false, "expected Column"); return Ok(()); };
        let cell = col.data_sets[0].cell(0, 0).unwrap();
        prop_assert_eq!(cell.excluded, ex_attr, "exclusion flag lost for `{}`", token);
        match &cell.value {
            CellValue::Text(t) => {
                prop_assert_eq!(t, token, "text token altered");
                prop_assert!(has_any_warning(&report.warnings, "nf"), "kept `{token}` as text without warning: {:?}", report.warnings);
            }
            CellValue::Number(v) => {
                prop_assert!(!is_underflow, "`{token}` silently underflowed to Number({v}): {:?}", report.warnings);
                if is_exact_zero {
                    prop_assert_eq!(*v, 0.0);
                    prop_assert!(report.warnings.is_empty(), "`0e-999` warned unexpectedly: {:?}", report.warnings);
                }
                if is_min_subnormal {
                    prop_assert_eq!(*v, 5e-324);
                    prop_assert!(report.warnings.is_empty(), "`5e-324` warned unexpectedly: {:?}", report.warnings);
                }
            }
            CellValue::Empty => prop_assert!(false, "token `{token}` silently became Empty"),
        }
    }

    #[test]
    fn import_fidelity_guard_sequence_ordering_and_duplicate_titles(
        count in 2_usize..=5,
        perm_seed in any::<usize>(),
        shared_title in "[A-Za-z0-9]{1,8}",
        vals in prop::collection::vec(-1000_i32..=1000, 5),
    ) {
        let mut order: Vec<usize> = (0..count).collect();
        for i in 0..count {
            let j = (perm_seed.wrapping_mul(31).wrapping_add(i * 17)) % count;
            order.swap(i, j);
        }
        let mut body = String::from("<TableSequence>");
        for &idx in &order { body.push_str(&format!("<Ref ID=\"T{idx}\"/>")); }
        body.push_str("</TableSequence>");
        for (idx, &val) in vals.iter().enumerate().take(count) {
            body.push_str(&format!(
                "<Table ID=\"T{idx}\" TableType=\"OneWay\"><Title>{shared_title}</Title>\
                 <YColumn Subcolumns=\"1\"><Title>{shared_title}</Title><Subcolumn><d>{val}</d></Subcolumn></YColumn></Table>",
            ));
        }
        let report = import_ok(&wrap_pzfx(&body));
        prop_assert_eq!(report.document.data_sheets.len(), count);
        for (pos, &idx) in order.iter().enumerate() {
            let ds: &DataSheet = &report.document.data_sheets[pos];
            prop_assert_eq!(ds.title.as_str(), shared_title.as_str());
            let TableArchetype::Column(ref col) = ds.archetype else { prop_assert!(false, "expected Column"); return Ok(()); };
            prop_assert_eq!(col.data_sets[0].cell(0, 0).unwrap().active_number(), Some(f64::from(vals[idx])));
        }
        prop_assert!(report.warnings.is_empty(), "clean duplicate-title sequence warned: {:?}", report.warnings);
    }

    #[test]
    fn import_fidelity_guard_x_error_subcolumns_and_exclusions(
        fmt_idx in 0_u8..3,
        reversed in any::<bool>(),
        center in -100_i32..=100,
        lo_val in 1_i32..=50,
        hi_val in 51_i32..=120,
        y_val in -500_i32..=500,
        ex_flags in prop::collection::vec(any::<bool>(), 3),
    ) {
        let fmt = match fmt_idx { 0 => AsymFmt::LowHigh, 1 => AsymFmt::UpperLowerLimits, _ => AsymFmt::MedianIqr };
        let (lo_t, hi_t) = fmt.title_pairs()[0];
        let c = f64::from(center);
        let lo = if matches!(fmt, AsymFmt::LowHigh) { f64::from(lo_val) / 10.0 } else { c - f64::from(lo_val) / 10.0 };
        let hi = if matches!(fmt, AsymFmt::LowHigh) { f64::from(hi_val) / 10.0 } else { c + f64::from(hi_val) / 10.0 };
        let subs = if reversed {
            [("X", c, ex_flags[0]), (hi_t, hi, ex_flags[2]), (lo_t, lo, ex_flags[1])]
        } else {
            [("X", c, ex_flags[0]), (lo_t, lo, ex_flags[1]), (hi_t, hi, ex_flags[2])]
        };
        let x_subs_xml: String = subs.iter()
            .map(|&(t, v, ex)| format!("<Subcolumn><Title>{t}</Title>{}</Subcolumn>", fmt_d_elem(&v.to_string(), ex.then_some("1"))))
            .collect();
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"xe\"/></TableSequence>\
             <Table ID=\"xe\" TableType=\"XY\" XFormat=\"error\" XEVFormat=\"{}\"><Title>XErr</Title>\
             <XColumn Subcolumns=\"3\"><Title>Dose</Title>{x_subs_xml}</XColumn>\
             <YColumn Subcolumns=\"1\"><Title>Resp</Title><Subcolumn><d>{y_val}</d></Subcolumn></YColumn></Table>",
            fmt.attr()
        ));
        let report = import_ok(&xml);
        let TableArchetype::Xy(ref xy) = report.document.data_sheets[0].archetype else { prop_assert!(false, "expected XY"); return Ok(()); };
        prop_assert_eq!(&xy.x_mode, &XColumnMode::Numbers { subcolumn_mode: fmt.mode() });
        for (s, (v, ex)) in [(c, ex_flags[0]), (lo, ex_flags[1]), (hi, ex_flags[2])].into_iter().enumerate() {
            let cell = &xy.x_cells[0][s];
            prop_assert_eq!(cell.excluded, ex, "X err slot {} exclusion mismatch", s);
            match cell.value {
                CellValue::Number(got) => assert_num_close(got, v, &format!("X err {} rev={reversed} slot {s}", fmt.attr()))?,
                ref other => prop_assert!(false, "X err slot {}: expected Number({}), got {:?}", s, v, other),
            }
        }
        prop_assert_eq!(xy.data_sets[0].cell(0, 0).unwrap().active_number(), Some(f64::from(y_val)));
    }

    #[test]
    fn import_fidelity_guard_multi_col_ownset_mixed_error_orders(
        col0_rev in any::<bool>(),
        col1_rev in any::<bool>(),
        fmt_idx in 0_u8..3,
        c0 in -100_i32..=100,
        c1 in -100_i32..=100,
        lo_d in 1_i32..=40,
        hi_d in 41_i32..=90,
        ex_flags in prop::collection::vec(any::<bool>(), 6),
    ) {
        let fmt = match fmt_idx { 0 => AsymFmt::LowHigh, 1 => AsymFmt::UpperLowerLimits, _ => AsymFmt::MedianIqr };
        let (lo_t, hi_t) = fmt.title_pairs()[0];
        let mk_vals = |c: i32| {
            let cf = f64::from(c);
            let lo = if matches!(fmt, AsymFmt::LowHigh) { f64::from(lo_d) / 10.0 } else { cf - f64::from(lo_d) / 10.0 };
            let hi = if matches!(fmt, AsymFmt::LowHigh) { f64::from(hi_d) / 10.0 } else { cf + f64::from(hi_d) / 10.0 };
            (cf, lo, hi)
        };
        let (c0f, lo0, hi0) = mk_vals(c0);
        let (c1f, lo1, hi1) = mk_vals(c1);
        let col0_t = if col0_rev { ["M0", hi_t, lo_t] } else { ["M0", lo_t, hi_t] };
        let col1_t = if col1_rev { ["M1", hi_t, lo_t] } else { ["M1", lo_t, hi_t] };
        let col0_v = if col0_rev { [(c0f, ex_flags[0]), (hi0, ex_flags[2]), (lo0, ex_flags[1])] } else { [(c0f, ex_flags[0]), (lo0, ex_flags[1]), (hi0, ex_flags[2])] };
        let col1_v = if col1_rev { [(c1f, ex_flags[3]), (hi1, ex_flags[5]), (lo1, ex_flags[4])] } else { [(c1f, ex_flags[3]), (lo1, ex_flags[4]), (hi1, ex_flags[5])] };

        let mut sct = String::from("<SubColumnTitles OwnSet=\"1\">");
        for s in 0..3 {
            sct.push_str(&format!("<Subcolumn><d>{}</d><d>{}</d></Subcolumn>", col0_t[s], col1_t[s]));
        }
        sct.push_str("</SubColumnTitles>");
        let mk_col = |name: &str, vals: [(f64, bool); 3]| {
            let subs: String = vals.iter().map(|&(v, ex)| format!("<Subcolumn>{}</Subcolumn>", fmt_d_elem(&v.to_string(), ex.then_some("1")))).collect();
            format!("<YColumn Subcolumns=\"3\"><Title>{name}</Title>{subs}</YColumn>")
        };
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"mc\"/></TableSequence>\
             <Table ID=\"mc\" TableType=\"TwoWay\" YFormat=\"{}\"><Title>MultiColAsym</Title>{sct}{}{}</Table>",
            fmt.attr(), mk_col("A", col0_v), mk_col("B", col1_v)
        ));
        let report = import_ok(&xml);
        let TableArchetype::Grouped(ref g) = report.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected Grouped");
            return Ok(());
        };
        prop_assert_eq!(g.subcolumn_mode, fmt.mode());
        check_dataset_asym_row(&g.data_sets[0], 0, [Some((c0f, ex_flags[0])), Some((lo0, ex_flags[1])), Some((hi0, ex_flags[2]))], ["M0", lo_t, hi_t], "col0")?;
        check_dataset_asym_row(&g.data_sets[1], 0, [Some((c1f, ex_flags[3])), Some((lo1, ex_flags[4])), Some((hi1, ex_flags[5]))], ["M1", lo_t, hi_t], "col1")?;
    }

    #[test]
    fn import_fidelity_guard_mv_leading_zero_ids_preserved_as_text(
        mv_type in prop::sample::select(vec!["Label", "Categorical"]),
        zeros in 1_usize..=3,
        digits in 1_u32..=999,
        excl in any::<bool>(),
    ) {
        let id_str = format!("{}{digits}", "0".repeat(zeros));
        let d_el = fmt_d_elem(&id_str, excl.then_some("1"));
        let xml = wrap_pzfx(&format!(
            "<TableSequence><Ref ID=\"mv_lz\"/></TableSequence>\
             <Table ID=\"mv_lz\" TableType=\"MultipleVariables\"><Title>IDs</Title>\
             <YColumn Subcolumns=\"1\" MVType=\"{mv_type}\"><Title>SampleID</Title>\
             <Subcolumn>{d_el}<d>0</d><d>7</d></Subcolumn></YColumn></Table>"
        ));
        let report = import_ok(&xml);
        let TableArchetype::MultipleVariables(ref mv) = report.document.data_sheets[0].archetype else {
            prop_assert!(false, "expected MultipleVariables");
            return Ok(());
        };
        let c0 = &mv.variables[0].cells[0];
        prop_assert_eq!(c0.excluded, excl, "exclusion mismatch for `{}`", id_str);
        prop_assert_eq!(&c0.value, &CellValue::Text(id_str.clone()), "MVType={} coerced leading-zero `{}`", mv_type, id_str);
        prop_assert_eq!(&mv.variables[0].cells[1].value, &CellValue::Number(0.0));
        prop_assert_eq!(&mv.variables[0].cells[2].value, &CellValue::Number(7.0));
    }
}
