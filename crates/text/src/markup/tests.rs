use super::{EquationSegment, RichText, SpanScript, SpanSlope, SpanWeight, parse_equation_segments, parse_markup};

fn concat_segment_plain(segments: &[EquationSegment]) -> String {
    let mut out = String::new();
    for seg in segments {
        match seg {
            EquationSegment::Inline(rich) => out.push_str(&rich.plain_text()),
            EquationSegment::Fraction { numerator, denominator } => {
                out.push('(');
                out.push_str(&concat_segment_plain(numerator));
                out.push_str(")/(");
                out.push_str(&concat_segment_plain(denominator));
                out.push(')');
            }
        }
    }
    out
}

#[test]
fn parse_markup_strips_math_dollars_and_preserves_currency_and_unpaired_dollars() {
    assert_eq!(parse_markup("$100").plain_text(), "$100");
    assert_eq!(parse_markup("Costs $5 to $10").plain_text(), "Costs $5 to $10");
    assert_eq!(parse_markup("Costs $5 - $10 or $20").plain_text(), "Costs $5 - $10 or $20");
    assert_eq!(parse_markup("$50 + $100 = $150").plain_text(), "$50 + $100 = $150");
    assert_eq!(parse_markup("Costs $5 + tax, or $x = 1$").plain_text(), "Costs $5 + tax, or x = 1");
    assert_eq!(parse_markup(r"\$5 + \$10").plain_text(), "$5 + $10");
    assert_eq!(parse_markup("$$").plain_text(), "$$");
    assert_eq!(parse_markup("$x$ + $y$").plain_text(), "x + y");
    assert_eq!(parse_markup(r"$\alpha + \beta = \gamma$").plain_text(), "α + β = γ");
    assert_eq!(parse_markup(r"$$Y = \frac{1}{2}$$").plain_text(), "Y = 1/2");
}

#[test]
fn parse_markup_renders_dose_response_4pl_and_michaelis_menten_and_decay() {
    let eq_4pl = r"$Y = \text{Bottom} + \frac{\text{Top} - \text{Bottom}}{1 + 10^{(\log\text{EC}_{50} - X) \cdot \text{HillSlope}}}$";
    let rich_4pl = parse_markup(eq_4pl);
    assert_eq!(rich_4pl.plain_text(), "Y = Bottom + (Top - Bottom)/(1 + 10(logEC50 - X) · HillSlope)");
    assert!(rich_4pl.spans.iter().any(|s| s.text == "50" && s.script == SpanScript::Subscript));
    assert!(rich_4pl.spans.iter().any(|s| s.text.contains("HillSlope") && s.script == SpanScript::Superscript));
    assert!(rich_4pl.spans.iter().all(|s| !s.text.contains('$') && !s.text.contains('\\')));

    let mm = r"Y = \frac{V_{\max} \cdot X}{K_m + X}";
    let rich_mm = parse_markup(mm);
    assert_eq!(rich_mm.plain_text(), "Y = (Vmax · X)/(Km + X)");
    assert!(rich_mm.spans.iter().any(|s| s.text == "max" && s.script == SpanScript::Subscript && s.slope == SpanSlope::Upright));
    assert!(rich_mm.spans.iter().any(|s| s.text == "m" && s.script == SpanScript::Subscript));

    let decay = r"Y = (Y_0 - \text{Plateau}) \cdot \exp(-K \cdot X) + \text{Plateau}";
    let rich_decay = parse_markup(decay);
    assert_eq!(rich_decay.plain_text(), "Y = (Y0 - Plateau) · exp(-K · X) + Plateau");
    assert!(rich_decay.spans.iter().any(|s| s.text == "0" && s.script == SpanScript::Subscript));
    assert!(rich_decay.spans.iter().any(|s| s.text.contains("exp") && s.slope == SpanSlope::Upright));
}

#[test]
fn parse_markup_handles_sqrt_roman_operators_math_symbols_and_nested_braces() {
    let sq_multi = parse_markup(r"\sqrt{a^2 + b^2}");
    assert_eq!(sq_multi.plain_text(), "√(a2 + b2)");
    assert!(sq_multi.spans.iter().any(|s| s.text == "2" && s.script == SpanScript::Superscript));

    assert_eq!(parse_markup(r"\sqrt{x}").plain_text(), "√x");
    assert_eq!(parse_markup(r"\sqrt{(a + b)}").plain_text(), "√(a + b)");
    assert_eq!(parse_markup(r"\sqrt").plain_text(), "√");

    let ops = parse_markup(r"<i>\log x + \ln y + \exp z + \sin\theta + \cos\phi + \tan\psi + \max(a) + \min(b)</i>");
    assert_eq!(ops.plain_text(), "log x + ln y + exp z + sinθ + cos\u{03D5} + tanψ + max(a) + min(b)");
    for op in ["log", "ln", "exp", "sin", "cos", "tan", "max", "min"] {
        assert!(ops.spans.iter().any(|s| s.text.contains(op) && s.slope == SpanSlope::Upright), "missing upright op {op}");
    }

    let bold_max = parse_markup(r"\textbf{V_{\max}}");
    assert_eq!(bold_max.plain_text(), "Vmax");
    assert!(bold_max.spans.iter().any(|s| s.text == "max" && s.weight == SpanWeight::Bold && s.script == SpanScript::Subscript));

    let nested_frac = parse_markup(r"\frac{1 + \frac{a}{b}}{c + {d + e}}");
    assert_eq!(nested_frac.plain_text(), "(1 + a/b)/(c + d + e)");

    let simple_frac = parse_markup(r"\frac{a}{b}");
    assert_eq!(simple_frac.plain_text(), "a/b");

    let symbols = parse_markup(r"$a \cdot b \times c \pm d \le e \leq f \ge g \geq h \infty \approx i \ne j \neq k$");
    assert_eq!(symbols.plain_text(), "a · b × c ± d ≤ e ≤ f ≥ g ≥ h ∞ ≈ i ≠ j ≠ k");

    let left_right = parse_markup(r"$\left(\frac{a + b}{c}\right)$");
    assert_eq!(left_right.plain_text(), "((a + b)/c)");
}

#[test]
fn parse_equation_segments_builds_stacked_ast_for_models() {
    let eq_4pl = r"$Y = \text{Bottom} + \frac{\text{Top} - \text{Bottom}}{1 + 10^{(\log\text{EC}_{50} - X) \cdot \text{HillSlope}}}$";
    let segs_4pl = parse_equation_segments(eq_4pl);
    assert_eq!(segs_4pl.len(), 2);
    assert!(matches!(&segs_4pl[0], EquationSegment::Inline(rich) if rich.plain_text() == "Y = Bottom + "));
    let EquationSegment::Fraction { numerator, denominator } = &segs_4pl[1] else {
        panic!("expected fraction segment, got {:?}", segs_4pl[1]);
    };
    assert_eq!(numerator, &[EquationSegment::Inline(RichText::plain("Top - Bottom"))]);
    assert_eq!(denominator.len(), 1);
    let EquationSegment::Inline(rich) = &denominator[0] else {
        panic!("expected inline denominator, got {:?}", denominator[0]);
    };
    assert_eq!(rich.plain_text(), "1 + 10(logEC50 - X) · HillSlope");
    assert!(rich.spans.iter().any(|s| s.text == "50" && s.script == SpanScript::Subscript));

    let mm = r"Y = \frac{V_{\max} \cdot X}{K_m + X}";
    let segs_mm = parse_equation_segments(mm);
    assert_eq!(segs_mm.len(), 2);
    assert_eq!(concat_segment_plain(&segs_mm), "Y = (Vmax · X)/(Km + X)");

    let nested = parse_equation_segments(r"$Y = \frac{1}{1 + \frac{a}{b}}$");
    assert_eq!(nested.len(), 2);
    let EquationSegment::Fraction { numerator, denominator } = &nested[1] else {
        panic!("expected outer fraction, got {:?}", nested[1]);
    };
    assert_eq!(numerator, &[EquationSegment::Inline(RichText::plain("1"))]);
    assert_eq!(denominator.len(), 2);
    assert!(matches!(&denominator[0], EquationSegment::Inline(r) if r.plain_text() == "1 + "));
    assert!(matches!(&denominator[1], EquationSegment::Fraction { .. }));
}

#[test]
fn parse_equation_segments_handles_braced_scripts_currency_and_empty_inputs() {
    // Top-level frac inside superscript stays inline rather than splitting braced scripts.
    let exp_frac = parse_equation_segments(r"$Y = e^{\frac{-x}{2}}$");
    assert_eq!(exp_frac.len(), 1);
    assert!(matches!(&exp_frac[0], EquationSegment::Inline(r) if r.plain_text() == "Y = e(-x)/2"));

    // Currency and empty inputs.
    assert_eq!(parse_equation_segments("$100"), vec![EquationSegment::Inline(RichText::plain("$100"))]);
    assert_eq!(parse_equation_segments("Costs $5 to $10"), vec![EquationSegment::Inline(RichText::plain("Costs $5 to $10"))]);
    assert!(parse_equation_segments("").is_empty());
    assert!(parse_equation_segments("<b></b>").is_empty());

    // Omit empty inline segments when fraction is standalone.
    let standalone = parse_equation_segments(r"\frac{a}{b}");
    assert_eq!(standalone.len(), 1);
    assert!(matches!(standalone[0], EquationSegment::Fraction { .. }));
}

#[test]
fn parse_markup_unmatched_asterisks_scale_linearly() {
    fn min_parse_secs(input: &str) -> (RichText, f64) {
        let mut best = f64::INFINITY;
        let mut out = RichText::plain("");
        for _ in 0..3 {
            let t0 = std::time::Instant::now();
            out = parse_markup(input);
            best = best.min(t0.elapsed().as_secs_f64());
        }
        (out, best)
    }

    for pattern in ["*a ", "**a ", "***a ", "****a "] {
        let small = pattern.repeat(4_000);
        let big = pattern.repeat(16_000);

        let (parsed_small, dt_small) = min_parse_secs(&small);
        let (parsed_big, dt_big) = min_parse_secs(&big);

        assert_eq!(parsed_small.plain_text(), small);
        assert_eq!(parsed_big.plain_text(), big);
        assert!(dt_big / dt_small.max(1e-6) < 8.0, "non-linear growth for `{pattern}`: small={dt_small:.6}s, big={dt_big:.6}s");
    }

    let large_120kb = "*a ".repeat(40_000);
    let t_large = std::time::Instant::now();
    let parsed_large = parse_markup(&large_120kb);
    let elapsed_large = t_large.elapsed();
    assert_eq!(parsed_large.plain_text(), large_120kb);
    assert!(elapsed_large.as_millis() < 50, "expected 120 KB unmatched `*a ` input < 50 ms, took {elapsed_large:?}");
}

#[test]
fn parse_markup_mixed_matched_and_unmatched_asterisks() {
    // Leading `**` without closing `**` drops first `*` and second `*` pairs with `italic*`.
    let mixed = parse_markup("**unmatched *italic* and *unmatched");
    assert_eq!(mixed.plain_text(), "*unmatched *italic and *unmatched");
    assert!(mixed.spans.iter().any(|s| s.text == "unmatched *italic" && s.slope == SpanSlope::Italic && s.weight == SpanWeight::Regular));

    let bold_then_unmatched = parse_markup("**boldok** and *u1 *u2 **u3 ***u4");
    assert_eq!(bold_then_unmatched.plain_text(), "boldok and *u1 *u2 **u3 ***u4");
    assert!(bold_then_unmatched.spans.iter().any(|s| s.text == "boldok" && s.weight == SpanWeight::Bold));

    let triple_fallback = parse_markup("***doublefallback** *tail* *end");
    assert_eq!(triple_fallback.plain_text(), "*doublefallback tail *end");
    assert!(triple_fallback.spans.iter().any(|s| s.text == "doublefallback" && s.weight == SpanWeight::Bold));
    assert!(triple_fallback.spans.iter().any(|s| s.text == "tail" && s.slope == SpanSlope::Italic));

    let escaped = parse_markup(r"\*plain *yes* **unmatched");
    assert_eq!(escaped.plain_text(), "*plain yes **unmatched");
    assert!(escaped.spans.iter().any(|s| s.text == "yes" && s.slope == SpanSlope::Italic));
}

#[test]
fn parse_markup_renders_tex_text_escapes_cleanly() {
    let math_callout = parse_markup(r"$Y = \text{a\textless{}b\textbackslash{}c\textgreater{}d\*e}$");
    assert_eq!(math_callout.plain_text(), r"Y = a<b\c>d*e");

    let plain_callout = parse_markup(r"Y = \text{a\textless{}b\textbackslash{}c\textgreater{}d\*e}");
    assert_eq!(plain_callout.plain_text(), r"Y = a<b\c>d*e");
    assert!(plain_callout.spans.iter().all(|s| !s.text.contains("\\text")));
}

#[test]
fn parse_markup_accepts_mixed_case_attr_tags_short_hex_and_trailing_ws_directives() {
    use super::{TextBoxAlign, TextBoxStylePatch, apply_text_box_style_patch, parse_hex_rgba8, parse_text_box_directives};
    use curvebook_palette::Rgba8;

    assert_eq!(parse_hex_rgba8("#F0A"), Some(Rgba8::rgb(0xFF, 0x00, 0xAA)));
    assert_eq!(parse_hex_rgba8("#112233"), Some(Rgba8::rgb(0x11, 0x22, 0x33)));
    assert_eq!(parse_hex_rgba8("#11223344"), Some(Rgba8::rgba(0x11, 0x22, 0x33, 0x44)));

    let rich = parse_markup(r##"<Color="#F0A"><Font="Arial"><Scale="1.5">Hi</Scale></Font></Color>"##);
    assert_eq!(rich.plain_text(), "Hi");
    assert_eq!(rich.spans.len(), 1);
    assert_eq!(rich.spans[0].color, Some(Rgba8::rgb(0xFF, 0x00, 0xAA)));
    assert_eq!(rich.spans[0].font_family.as_deref(), Some("Arial"));
    assert!((rich.spans[0].scale - 1.5).abs() < 1e-9);

    let (align, size_pt, body) = parse_text_box_directives("  <align=\"center\"><size=\"14\">Note</size></align>  \n");
    assert_eq!(align, TextBoxAlign::Center);
    assert_eq!(size_pt, Some(14.0));
    assert_eq!(body, "Note");

    let (patched, _) = apply_text_box_style_patch(
        "<align=\"center\">Note</align>  ",
        12.0,
        &TextBoxStylePatch { align: Some(TextBoxAlign::Right), ..Default::default() },
    );
    assert_eq!(patched, "<align=\"right\">Note</align>");
}

#[test]
fn parse_equation_segments_preserves_enclosing_style_across_frac_and_math() {
    use curvebook_palette::Rgba8;

    let segs = parse_equation_segments(r#"<b>a \frac{b}{c} d</b>"#);
    assert_eq!(segs.len(), 3);
    match &segs[0] {
        EquationSegment::Inline(rt) => {
            assert_eq!(rt.plain_text(), "a ");
            assert_eq!(rt.spans[0].weight, SpanWeight::Bold);
        }
        other => panic!("expected Inline, got {other:?}"),
    }
    match &segs[1] {
        EquationSegment::Fraction { numerator, denominator } => {
            let EquationSegment::Inline(num_rt) = &numerator[0] else { panic!("expected num inline") };
            let EquationSegment::Inline(den_rt) = &denominator[0] else { panic!("expected den inline") };
            assert_eq!(num_rt.spans[0].weight, SpanWeight::Bold);
            assert_eq!(den_rt.spans[0].weight, SpanWeight::Bold);
        }
        other => panic!("expected Fraction, got {other:?}"),
    }
    match &segs[2] {
        EquationSegment::Inline(rt) => {
            assert_eq!(rt.plain_text(), " d");
            assert_eq!(rt.spans[0].weight, SpanWeight::Bold);
        }
        other => panic!("expected trailing Inline, got {other:?}"),
    }

    let colored = parse_equation_segments(r##"<color="#FF0000">$Y = \frac{1}{2}$</color>"##);
    assert_eq!(colored.len(), 2);
    let EquationSegment::Inline(lhs) = &colored[0] else { panic!("expected lhs") };
    assert_eq!(lhs.spans[0].color, Some(Rgba8::rgb(0xFF, 0x00, 0x00)));
    let EquationSegment::Fraction { numerator, denominator } = &colored[1] else { panic!("expected frac") };
    let EquationSegment::Inline(num) = &numerator[0] else { panic!("expected num") };
    let EquationSegment::Inline(den) = &denominator[0] else { panic!("expected den") };
    assert_eq!(num.spans[0].color, Some(Rgba8::rgb(0xFF, 0x00, 0x00)));
    assert_eq!(den.spans[0].color, Some(Rgba8::rgb(0xFF, 0x00, 0x00)));
}

#[test]
fn parse_markup_unclosed_angles_and_underscore_runs_are_linear_time() {
    use super::{TextBoxStylePatch, apply_text_box_style_patch};

    let underscores = "gene_sample_replicate_".repeat(5_000);
    let t0 = std::time::Instant::now();
    let parsed_u = parse_markup(&underscores);
    assert!(t0.elapsed().as_millis() < 250, "underscore-heavy parse took {:?}", t0.elapsed());
    assert_eq!(parsed_u.plain_text(), underscores);

    let angles = "<".repeat(50_000);
    let t1 = std::time::Instant::now();
    let parsed_a = parse_markup(&angles);
    assert!(t1.elapsed().as_millis() < 250, "unclosed `<` parse took {:?}", t1.elapsed());
    assert_eq!(parsed_a.plain_text(), angles);

    let unclosed_font = "<font=\"a".repeat(10_000);
    let t2 = std::time::Instant::now();
    let _ = apply_text_box_style_patch(&unclosed_font, 12.0, &TextBoxStylePatch { font_family: Some(String::from("Arial")), ..Default::default() });
    assert!(t2.elapsed().as_millis() < 250, "unclosed `<font=\"a` patch took {:?}", t2.elapsed());
}

#[test]
fn shape_bidi_runs_fast_path_and_rtl_combining_mirroring() {
    use super::{TextDirection, reorder_visual_bidi, shape_bidi_runs};

    // Pure ASCII LTR fast path
    let ascii = shape_bidi_runs("Dose (uM) = 12.5", TextDirection::Ltr);
    assert_eq!(ascii.len(), 1);
    assert_eq!(ascii[0].direction, TextDirection::Ltr);
    assert_eq!(ascii[0].text, "Dose (uM) = 12.5");

    // Non-ASCII pure LTR (Greek) fast path
    let greek = shape_bidi_runs("α + β = γ", TextDirection::Ltr);
    assert_eq!(greek.len(), 1);
    assert_eq!(greek[0].direction, TextDirection::Ltr);
    assert_eq!(greek[0].text, "α + β = γ");

    // RTL combining mark stays attached to its base character after reversal
    let hebrew_with_mark = "\u{05D0}\u{05B8}\u{05D1}";
    let visual = reorder_visual_bidi(hebrew_with_mark, TextDirection::Rtl);
    assert_eq!(visual, "\u{05D1}\u{05D0}\u{05B8}");
}

#[test]
fn unwrap_outer_math_delimiters_matches_only_full_balanced_wrappers() {
    use super::unwrap_outer_math_delimiters;

    assert_eq!(unwrap_outer_math_delimiters("$x + y$"), Some("x + y"));
    assert_eq!(unwrap_outer_math_delimiters(r"$$\frac{a}{b}$$"), Some(r"\frac{a}{b}"));
    assert_eq!(unwrap_outer_math_delimiters("$a$ + $b$"), None);
    assert_eq!(unwrap_outer_math_delimiters("$$a$$ extra"), None);
    assert_eq!(unwrap_outer_math_delimiters("$100"), None);
    assert_eq!(unwrap_outer_math_delimiters("plain text"), None);
    assert_eq!(unwrap_outer_math_delimiters(""), None);
}

#[test]
fn sanitize_metadata_text_strips_directives_markup_controls_and_ignorables() {
    use super::sanitize_metadata_text;

    assert_eq!(sanitize_metadata_text("<align=\"center\"><size=\"14\">CO<sub>2</sub>\n\t<b>Flux</b></size></align>"), "CO2 Flux");
    assert_eq!(sanitize_metadata_text("\x00\x07\u{200B}Dose\r\n\tResponse\x1F\u{FEFF}"), "Dose Response");
    assert_eq!(sanitize_metadata_text("  \n\t\r  "), "");
}

#[test]
fn parse_markup_adversarial_unclosed_delimiters_complete_in_linear_time() {
    fn repeat_to_len(pattern: &str, target_len: usize) -> String {
        let reps = (target_len / pattern.len().max(1)).max(1);
        pattern.repeat(reps)
    }

    fn min_secs(f: impl Fn()) -> f64 {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let t0 = std::time::Instant::now();
            f();
            best = best.min(t0.elapsed().as_secs_f64());
        }
        best
    }

    // Deeply nested unclosed `*`, `**`, `_`, `$`, `$$`, `\frac`, and mixed delimiters at
    // lengths 1,000 and 8,000 (8x growth). Must complete quickly with linear scaling and zero panics.
    let patterns: &[(&str, &str)] = &[
        ("unclosed_single_star", "*a"),
        ("unclosed_double_star", "**a"),
        ("unclosed_mixed_stars", "**a *b "),
        ("unclosed_sub_braces", "_{"),
        ("unclosed_sub_nested", "a_{b"),
        ("unclosed_sub_bare", "_a"),
        ("unclosed_dollar_math", "$a{"),
        ("unclosed_dollar_currency", "$1 + "),
        ("unclosed_double_dollar", "$$a "),
        ("unclosed_frac_open", r"\frac{"),
        ("unclosed_frac_second_arg", r"\frac{a}{"),
        ("unclosed_frac_missing_second", r"\frac{a}"),
        ("unclosed_mixed_all", r"*$**\frac{_{"),
    ];

    for &(label, pat) in patterns {
        let s1k = repeat_to_len(pat, 1_000);
        let s8k = repeat_to_len(pat, 8_000);

        let dt_1k = min_secs(|| {
            let out = parse_markup(&s1k);
            assert!(!out.spans.is_empty(), "{label} 1k produced empty spans");
        });
        let dt_8k = min_secs(|| {
            let out = parse_markup(&s8k);
            assert!(!out.spans.is_empty(), "{label} 8k produced empty spans");
        });
        assert!(dt_8k < 0.15, "parse_markup({label}, 8k) took {dt_8k:.4}s (> 150ms)");
        // 8x input length should stay well below quadratic (64x); allow 25x headroom for jitter.
        let ratio = dt_8k / dt_1k.max(2e-4);
        assert!(ratio < 25.0, "super-linear growth in parse_markup({label}): 1k={dt_1k:.6}s, 8k={dt_8k:.6}s (ratio={ratio:.1}x)");

        let eq_t0 = std::time::Instant::now();
        let segs = parse_equation_segments(&s8k);
        let eq_elapsed = eq_t0.elapsed();
        assert!(!segs.is_empty(), "parse_equation_segments({label}, 8k) produced empty segments");
        assert!(eq_elapsed.as_millis() < 200, "parse_equation_segments({label}, 8k) took {eq_elapsed:?}");
    }

    // Single unclosed `$$` followed by thousands of `$a` and unclosed `\frac{` tail.
    let mut hybrid = String::from("$$");
    hybrid.push_str(&"$a".repeat(2_000));
    hybrid.push_str(&r"\frac{".repeat(500));
    let t0 = std::time::Instant::now();
    let out = parse_markup(&hybrid);
    assert!(!out.spans.is_empty());
    assert!(t0.elapsed().as_millis() < 150, "hybrid adversarial parse took {:?}", t0.elapsed());
}

#[test]
fn textbox_directives_and_style_patch_cap_nesting_and_sanitize_font_family() {
    use super::{TextBoxAlign, TextBoxStylePatch, apply_text_box_style_patch, parse_explicit_text_align, parse_text_box_directives};

    // parse_explicit_text_align shares directive peeling with parse_text_box_directives.
    assert_eq!(parse_explicit_text_align("<size=\"14\"><align=\"right\">Hi</align></size>"), Some(TextBoxAlign::Right));
    assert_eq!(parse_text_box_directives("<size=\"14\"><align=\"right\">Hi</align></size>"), (TextBoxAlign::Right, Some(14.0), "Hi"));
    assert_eq!(parse_explicit_text_align("<size=\"14\">NoAlign</size>"), None);
    assert_eq!(parse_text_box_directives("<size=\"14\">NoAlign</size>"), (TextBoxAlign::Left, Some(14.0), "NoAlign"));

    // deeply nested outer tags are capped in O(MAX_MARKUP_DEPTH * N), never O(N^2).
    let deep_bold = format!("{}x{}", "<b>".repeat(5_000), "</b>".repeat(5_000));
    let deep_align = format!("{}x{}", "<align=\"center\">".repeat(5_000), "</align>".repeat(5_000));
    let t0 = std::time::Instant::now();
    let (al, _, _) = parse_text_box_directives(&deep_align);
    assert_eq!(al, TextBoxAlign::Center);
    assert_eq!(parse_explicit_text_align(&deep_align), Some(TextBoxAlign::Center));
    let (patched, _) = apply_text_box_style_patch(&deep_bold, 12.0, &TextBoxStylePatch { toggle_italic: true, ..Default::default() });
    assert!(patched.contains("<i>"));
    assert!(t0.elapsed().as_millis() < 250, "deeply nested textbox tags took {:?}", t0.elapsed());

    // font_family strips attribute-breaking/control chars and truncates <= 64 bytes on UTF-8 boundary.
    let (sanitized, _) = apply_text_box_style_patch(
        "Label",
        12.0,
        &TextBoxStylePatch { font_family: Some(String::from("Inter\"><b>Bad\r\nName")), ..Default::default() },
    );
    assert_eq!(sanitized, "<font=\"InterbBadName\">Label</font>");
    // Second patch replaces cleanly without breaking round-trip.
    let (replaced, _) = apply_text_box_style_patch(&sanitized, 12.0, &TextBoxStylePatch { font_family: Some("あ".repeat(30)), ..Default::default() });
    assert!(replaced.starts_with("<font=\"") && replaced.ends_with("\">Label</font>"));
    let fam_val = replaced.strip_prefix("<font=\"").and_then(|s| s.strip_suffix("\">Label</font>")).unwrap_or("");
    assert!(fam_val.len() <= 64 && !fam_val.is_empty());
    let (cleared, _) = apply_text_box_style_patch(&replaced, 12.0, &TextBoxStylePatch { font_family: Some(String::new()), ..Default::default() });
    assert_eq!(cleared, "Label", "truncated font tag must strip cleanly on subsequent patch");
}

#[test]
fn significance_and_footnote_stars_before_punctuation_do_not_open_italics() {
    for sample in ["Drug A*, Drug B*", "IC50*, EC50*", "Control**, Treated**", "Group A*), Group B*"] {
        let rich = parse_markup(sample);
        assert_eq!(rich.plain_text(), sample, "stars must be preserved literally in `{sample}`");
        assert!(
            rich.spans.iter().all(|s| s.slope == SpanSlope::Upright && s.weight == SpanWeight::Regular),
            "unexpected emphasis in `{sample}`: {rich:?}"
        );
    }
    // Real emphasis starting at string start, after whitespace, or after punctuation still works.
    let emph = parse_markup("*p* < 0.05, *(n = 5)*, (*italic*)");
    assert_eq!(emph.plain_text(), "p < 0.05, (n = 5), (italic)");
    let italic_texts: Vec<&str> = emph.spans.iter().filter(|s| s.slope == SpanSlope::Italic).map(|s| s.text.as_str()).collect();
    assert_eq!(italic_texts, vec!["p", "(n = 5)", "italic"]);
}

#[test]
fn unbraced_numeric_script_tokens_include_decimal_fractional_part() {
    let half_log = parse_markup("10^-6.5 M");
    assert_eq!(half_log.spans.len(), 3, "got {:?}", half_log.spans);
    assert_eq!(half_log.spans[0].text, "10");
    assert_eq!(half_log.spans[0].script, SpanScript::Baseline);
    assert_eq!(half_log.spans[1].text, "-6.5");
    assert_eq!(half_log.spans[1].script, SpanScript::Superscript);
    assert_eq!(half_log.spans[2].text, " M");
    assert_eq!(half_log.spans[2].script, SpanScript::Baseline);

    let unicode_minus = parse_markup("10^\u{2212}6.5 M");
    assert_eq!(unicode_minus.spans[1].text, "\u{2212}6.5");
    assert_eq!(unicode_minus.spans[1].script, SpanScript::Superscript);

    // Trailing sentence period not followed by a digit remains baseline.
    let sentence = parse_markup("R^2. Next");
    assert_eq!(sentence.spans.len(), 3, "got {:?}", sentence.spans);
    assert_eq!(sentence.spans[1].text, "2");
    assert_eq!(sentence.spans[1].script, SpanScript::Superscript);
    assert_eq!(sentence.spans[2].text, ". Next");
    assert_eq!(sentence.spans[2].script, SpanScript::Baseline);

    // At most one decimal point per numeric token.
    let multi_dot = parse_markup("10^1.2.3");
    assert_eq!(multi_dot.spans[1].text, "1.2");
    assert_eq!(multi_dot.spans[2].text, ".3");
}

#[test]
fn inline_fractions_parenthesize_adjacent_tokens_and_compound_denominators() {
    assert_eq!(parse_markup(r"3\frac{1}{2}").plain_text(), "3(1/2)");
    assert_eq!(parse_markup(r"\frac{1}{2}x").plain_text(), "(1/2)x");
    assert_eq!(parse_markup(r"\frac{1}{2x}").plain_text(), "1/(2x)");
    assert_eq!(parse_markup(r"\frac{1}{2\pi}").plain_text(), "1/(2\u{03C0})");
    assert_eq!(parse_markup(r"\frac{1}{2}\pi").plain_text(), "(1/2)\u{03C0}");
    assert_eq!(parse_markup(r"\frac{1}{2}").plain_text(), "1/2");
    assert_eq!(parse_markup(r"\frac{V}{K_m}").plain_text(), "V/Km");
}

#[test]
fn tex_varepsilon_varphi_follow_tex_forms_while_html_entities_stay_unchanged() {
    assert_eq!(parse_markup(r"\varepsilon").plain_text(), "\u{03B5}");
    assert_eq!(parse_markup(r"\epsilon").plain_text(), "\u{03F5}");
    assert_eq!(parse_markup(r"\varphi").plain_text(), "\u{03C6}");
    assert_eq!(parse_markup(r"\phi").plain_text(), "\u{03D5}");
    assert_eq!(parse_markup("&epsilon;").plain_text(), "\u{03B5}");
    assert_eq!(parse_markup("&phi;").plain_text(), "\u{03C6}");
}

#[test]
fn currency_pairs_with_unbalanced_parentheses_preserve_dollar_signs() {
    assert_eq!(parse_markup("Cost ($/kg) and Price ($/L)").plain_text(), "Cost ($/kg) and Price ($/L)");
    assert_eq!(parse_markup("($10/hr) vs ($20/hr)").plain_text(), "($10/hr) vs ($20/hr)");
    // Balanced math expressions still enter math mode.
    assert_eq!(parse_markup("$f(x) = a/b$").plain_text(), "f(x) = a/b");
}

#[test]
fn font_family_attr_rule_is_shared_between_textbox_writer_and_markup_parser() {
    use super::{TextBoxStylePatch, apply_text_box_style_patch};

    for fam in ["Foo, Bar", "Georgia, serif", "游ゴシック", &"a".repeat(60)] {
        let (patched, _) = apply_text_box_style_patch("Label", 12.0, &TextBoxStylePatch { font_family: Some(fam.to_owned()), ..Default::default() });
        let parsed = parse_markup(&patched);
        assert_eq!(parsed.plain_text(), "Label", "parser must accept writer output `{patched}` for font `{fam}`");
        assert_eq!(parsed.spans.first().and_then(|s| s.font_family.as_deref()), Some(fam));
    }
}
