//! Bland–Altman agreement, p-value stack, Levene variance, MANOVA, and multiplicity narratives.

use curvebook_doc::{
    BlandAltmanSpec, DataSheet, LeveneCenter, LeveneTestSpec, ManovaSpec, MultiplicityMethod, MultiplicitySpec, PValueStackMethod, PValueStackSpec,
    ResultCell, ResultSheet, ResultTab, ResultTabKind, TableArchetype,
};

use super::super::{
    ReportBlock, TextRun, clean_alpha_cutoff, code, column_title_at, format_exact_float, math_pm, multiplicity_adjustment_clause, para, plain,
    push_code_list, push_labeled_code,
};

pub(crate) fn describe_bland_altman(s: &BlandAltmanSpec, source_ds: Option<&DataSheet>, conf_percent: f64) -> Vec<ReportBlock> {
    let (col_a, col_b) = match source_ds.map(|ds| &ds.archetype) {
        Some(TableArchetype::Xy(xy)) if s.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1) => {
            let a = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() };
            let y_col = s.effective_xy_y_column();
            let b = xy
                .data_sets
                .get(y_col)
                .map(|c| c.title.as_str())
                .filter(|t| !t.trim().is_empty())
                .map_or_else(|| format!("Column {}", y_col + 1), str::to_owned);
            (a, b)
        }
        _ => (column_title_at(source_ds, s.column_a), column_title_at(source_ds, s.column_b)),
    };
    let scale = if s.percent_difference { "percentage differences relative to the pair mean" } else { "raw paired differences (A - B)" };
    let conf_pct = format_exact_float(conf_percent);
    vec![ReportBlock::Paragraph(vec![
        plain("Method agreement between "),
        code(col_a),
        plain(" and "),
        code(col_b),
        plain(format!(
            " was evaluated via Bland-Altman analysis of {scale} against pair averages, reporting mean bias, standard deviation of differences, and {conf_pct}% limits of agreement with confidence intervals."
        )),
    ])]
}

pub(crate) fn describe_pvalue_stack(s: &PValueStackSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let (threshold_sym, control, citation) = match s.method {
        PValueStackMethod::Bonferroni => ("alpha", "family-wise error rate (FWER)", "Dunn 1961; review: Shaffer 1995"),
        PValueStackMethod::HolmBonferroni => ("alpha", "family-wise error rate (FWER) step-down", "Holm 1979; review: Shaffer 1995"),
        PValueStackMethod::Hochberg => (
            "alpha",
            "family-wise error rate (FWER) step-up (assuming independent or positively dependent tests; Sarkar & Chang 1997; Sarkar 1998)",
            "Hochberg 1988; Wright 1992; review: Shaffer 1995",
        ),
        PValueStackMethod::Hommel => (
            "alpha",
            "family-wise error rate (FWER) closed-testing (assuming independent or positively dependent tests; Sarkar & Chang 1997; Sarkar 1998)",
            "Hommel 1988; Wright 1992; review: Shaffer 1995",
        ),
        PValueStackMethod::Sidak => ("alpha", "family-wise error rate (FWER)", "Šídák 1967; review: Shaffer 1995"),
        PValueStackMethod::HolmSidak => {
            ("alpha", "family-wise error rate (FWER) step-down", "Holm 1979; Holland & Copenhaver 1987; review: Shaffer 1995")
        }
        PValueStackMethod::BenjaminiHochberg => ("Q", "false discovery rate (FDR)", "Benjamini & Hochberg 1995; review: Shaffer 1995"),
        PValueStackMethod::TwoStageBky => {
            ("Q", "two-stage adaptive false discovery rate (FDR)", "Benjamini, Krieger, & Yekutieli 2006; review: Shaffer 1995")
        }
        PValueStackMethod::BenjaminiYekutieli => {
            ("Q", "false discovery rate (FDR) under arbitrary dependence", "Benjamini & Yekutieli 2001; review: Shaffer 1995")
        }
    };
    let mut runs = vec![plain("Raw P values ")];
    if let Some(col) = s.column {
        runs.push(plain("on "));
        runs.push(code(column_title_at(source_ds, col)));
    } else {
        runs.push(plain("across the selected P-value column(s)"));
    }
    let output_noun = match s.method {
        PValueStackMethod::TwoStageBky => "Threshold-dependent two-stage BKY discovery decision values (not threshold-independent FDR q-values)",
        PValueStackMethod::BenjaminiHochberg | PValueStackMethod::BenjaminiYekutieli => "FDR q-values",
        _ => "Adjusted P values",
    };
    runs.push(plain(format!(
        " were evaluated for statistical discovery using the {} procedure ({citation}) to control the {control} at {threshold_sym} = {}. {output_noun} and boolean discovery indicators preserve the original input row order and rank mapping.",
        s.method.label(),
        format_exact_float(s.threshold)
    )));
    vec![ReportBlock::Paragraph(runs)]
}

pub(crate) fn describe_levene_test(s: &LeveneTestSpec) -> Vec<ReportBlock> {
    let text = match s.center {
        LeveneCenter::Median => {
            "Homogeneity of variances across the selected columns was assessed with the Brown-Forsythe test, a one-way ANOVA F test on absolute deviations from each group's median (Brown & Forsythe 1974), with DFn = k - 1 and DFd = N - k."
        }
        LeveneCenter::Mean => {
            "Homogeneity of variances across the selected columns was assessed with Levene's test, a one-way ANOVA F test on absolute deviations from each group's mean (Levene 1960), with DFn = k - 1 and DFd = N - k."
        }
    };
    vec![ReportBlock::Paragraph(vec![plain(text)])]
}

pub(crate) fn describe_manova(s: &ManovaSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let mut runs = vec![plain(
        "Joint differences in group mean vectors across multiple numeric responses were evaluated using one-way multivariate analysis of variance (MANOVA), computing Hypothesis (H) and Error (E) SSCP matrices and all four classical multivariate test criteria—Pillai's trace (Pillai 1955), Wilks' Lambda with Rao's F approximation (Wilks 1932; Rao 1951), Hotelling-Lawley trace, and Roy's largest root (Rencher 2002)—alongside follow-up univariate one-way ANOVA F tests and eta-squared effect sizes for each response.",
    )];
    if let Some(g_col) = s.group_column {
        push_labeled_code(&mut runs, " Grouping variable: ", column_title_at(source_ds, g_col), ".");
    }
    if !s.response_columns.is_empty() {
        runs.push(plain(" Response variables: "));
        push_code_list(&mut runs, s.response_columns.iter().map(|&c| column_title_at(source_ds, c)));
        runs.push(plain("."));
    }
    para(runs)
}

/// Return a copy of `mult` whose `threshold` reflects the executed significance cutoff:
/// FDR procedures retain `mult.threshold` (`Q`), while FWER and unadjusted procedures use
/// `1 - confidence`, matching `MultiplicitySpec::effective_significance_alpha`.
pub(super) fn effective_multiplicity_spec(mult: &MultiplicitySpec, res: &ResultSheet) -> MultiplicitySpec {
    let eff_alpha = clean_alpha_cutoff(mult.effective_significance_alpha(res.analysis.confidence_level.alpha()));
    MultiplicitySpec { threshold: eff_alpha, ..mult.clone() }
}

pub(super) fn result_has_posthoc_ci(res: &ResultSheet) -> bool {
    if !res.is_computed_readable() {
        return true;
    }
    let mc_tabs: Vec<&ResultTab> = res.tabs.iter().filter(|t| t.kind == ResultTabKind::MultipleComparisons).collect();
    if mc_tabs.is_empty() {
        return true;
    }
    mc_tabs.iter().any(|tab| tab.rows.iter().any(|row| row.iter().any(|cell| matches!(cell, ResultCell::ConfidenceInterval { .. }))))
}

pub(crate) fn describe_multiplicity_runs(mult: &MultiplicitySpec, ci_available: bool) -> Vec<TextRun> {
    let thresh = format_exact_float(mult.threshold);
    let ci_note = if mult.report_confidence_intervals && ci_available {
        match mult.method {
            MultiplicityMethod::TukeyHsd
            | MultiplicityMethod::Scheffe
            | MultiplicityMethod::Dunnett { .. }
            | MultiplicityMethod::Sidak
            | MultiplicityMethod::Bonferroni
            | MultiplicityMethod::DunnettT3
            | MultiplicityMethod::GamesHowell
            | MultiplicityMethod::TamhaneT2 => " with multiplicity-adjusted confidence intervals",
            MultiplicityMethod::FisherLsd | MultiplicityMethod::None => " with unadjusted confidence intervals",
            MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::Hochberg
            | MultiplicityMethod::Hommel
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::NewmanKeuls
            | MultiplicityMethod::Duncan
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::BenjaminiYekutieliFdr
            | MultiplicityMethod::TwoStageBkyFdr
            | MultiplicityMethod::DunnRankSum
            | MultiplicityMethod::LinearTrend => "",
        }
    } else {
        ""
    };
    let (kind_lbl, is_fdr) = match mult.method {
        MultiplicityMethod::None => ("no post-hoc multiplicity correction (unadjusted pairwise comparisons)", false),
        MultiplicityMethod::TukeyHsd => ("Tukey's honestly significant difference (HSD) test across all pairs", false),
        MultiplicityMethod::Dunnett { .. } => ("Dunnett's many-to-one comparison against the designated control group", false),
        MultiplicityMethod::Sidak => ("Sidak FWER correction", false),
        MultiplicityMethod::Bonferroni => ("Bonferroni FWER correction", false),
        MultiplicityMethod::HolmBonferroni => ("Holm-Bonferroni step-down FWER correction (Holm 1979; review: Shaffer 1995)", false),
        MultiplicityMethod::Hochberg => (
            "Hochberg step-up FWER correction (Hochberg 1988; Wright 1992; assumes independent or positively dependent tests per Sarkar & Chang 1997 and Sarkar 1998; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::Hommel => (
            "Hommel closed-testing FWER correction (Hommel 1988; Wright 1992; assumes independent or positively dependent tests per Sarkar & Chang 1997 and Sarkar 1998; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::HolmSidak => ("Holm-Sidak step-down FWER correction", false),
        MultiplicityMethod::DunnettT3 => ("Dunnett's T3 unequal-variance pairwise correction", false),
        MultiplicityMethod::GamesHowell => ("Games-Howell unequal-variance pairwise correction", false),
        MultiplicityMethod::TamhaneT2 => ("Tamhane's T2 unequal-variance pairwise correction", false),
        MultiplicityMethod::DunnRankSum => ("Dunn's nonparametric rank-sum post-hoc procedure", false),
        MultiplicityMethod::LinearTrend => ("a post-hoc test for linear trend across ordered group means", false),
        MultiplicityMethod::BenjaminiHochbergFdr => {
            ("Benjamini-Hochberg step-up false discovery rate (FDR) control (Benjamini & Hochberg 1995; review: Shaffer 1995)", true)
        }
        MultiplicityMethod::BenjaminiYekutieliFdr => {
            ("Benjamini-Yekutieli arbitrary-dependence FDR control (Benjamini & Yekutieli 2001; review: Shaffer 1995)", true)
        }
        MultiplicityMethod::TwoStageBkyFdr => ("two-stage Benjamini-Krieger-Yekutieli adaptive FDR control", true),
        MultiplicityMethod::NewmanKeuls => ("Newman-Keuls studentized range step-down test", false),
        MultiplicityMethod::Duncan => (
            "Duncan's multiple range test (Duncan 1955; protection levels alpha_p = 1 - (1 - alpha)^(p - 1); does not guarantee strong FWER control for k > 2)",
            false,
        ),
        MultiplicityMethod::FisherLsd => ("Fisher's unprotected least significant difference (LSD)", false),
        MultiplicityMethod::Scheffe => ("Scheff\u{00e9}'s simultaneous linear-contrast FWER procedure (Scheff\u{00e9} 1953)", false),
    };
    if matches!(mult.method, MultiplicityMethod::None) {
        return vec![plain(format!("Multiple comparisons used {kind_lbl}{ci_note}."))];
    }
    if matches!(mult.method, MultiplicityMethod::FisherLsd) {
        return vec![
            plain(format!(
                "Multiple comparisons used {kind_lbl}; each comparison was tested individually without multiplicity correction at per-comparison "
            )),
            math_pm(format!("alpha = {thresh}"), format!("\\alpha = {thresh}")),
            plain(format!("{ci_note}.")),
        ];
    }
    multiplicity_adjustment_clause(format!("Multiple comparisons used {kind_lbl} at "), is_fdr, &thresh, format!("{ci_note}.")).to_vec()
}

fn dunn_adjustment_desc(method: MultiplicityMethod) -> (&'static str, bool) {
    match method {
        MultiplicityMethod::TamhaneT2 | MultiplicityMethod::Sidak => ("Sidak FWER adjustment", false),
        MultiplicityMethod::HolmBonferroni => ("Holm-Bonferroni step-down FWER adjustment (Holm 1979; review: Shaffer 1995)", false),
        MultiplicityMethod::Hochberg => (
            "Hochberg step-up FWER adjustment (Hochberg 1988; Wright 1992; assumes independent or positively dependent tests; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::Hommel => (
            "Hommel closed-testing FWER adjustment (Hommel 1988; Wright 1992; assumes independent or positively dependent tests; review: Shaffer 1995)",
            false,
        ),
        MultiplicityMethod::HolmSidak => ("Holm-Sidak step-down FWER adjustment", false),
        MultiplicityMethod::BenjaminiHochbergFdr => ("Benjamini-Hochberg step-up FDR control", true),
        MultiplicityMethod::BenjaminiYekutieliFdr => ("Benjamini-Yekutieli arbitrary-dependence FDR control", true),
        MultiplicityMethod::TwoStageBkyFdr => ("two-stage Benjamini-Krieger-Yekutieli adaptive FDR control", true),
        MultiplicityMethod::DunnRankSum
        | MultiplicityMethod::LinearTrend
        | MultiplicityMethod::TukeyHsd
        | MultiplicityMethod::NewmanKeuls
        | MultiplicityMethod::Duncan
        | MultiplicityMethod::Scheffe
        | MultiplicityMethod::GamesHowell
        | MultiplicityMethod::DunnettT3
        | MultiplicityMethod::Bonferroni
        | MultiplicityMethod::Dunnett { .. } => ("Bonferroni FWER adjustment", false),
        MultiplicityMethod::None | MultiplicityMethod::FisherLsd => ("no adjustment", false),
    }
}

pub(crate) fn describe_dunn_multiplicity_runs(mult: &MultiplicitySpec, source_ds: Option<&DataSheet>, rank_scope: &str) -> Vec<TextRun> {
    let thresh = format_exact_float(mult.threshold);
    let (mut runs, lead_prefix, scope_suffix) = if let Some(pairs) = mult.selected_pairs.as_deref() {
        (Vec::new(), "", format!(" across {} selected pair(s)", pairs.len()))
    } else if let Some(control_column) = mult.effective_control_column() {
        (
            vec![plain("Control column for post-hoc comparisons: "), code(column_title_at(source_ds, control_column))],
            ". ",
            String::from(" against the control group"),
        )
    } else {
        (Vec::new(), "", String::new())
    };
    if matches!(mult.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
        runs.push(plain(format!(
            "{lead_prefix}Multiple comparisons used unadjusted Dunn's nonparametric {rank_scope} pairwise z-tests{scope_suffix} (no multiplicity correction applied)."
        )));
    } else {
        let (adj_desc, is_fdr) = dunn_adjustment_desc(mult.method);
        runs.extend(multiplicity_adjustment_clause(
            format!("{lead_prefix}Multiple comparisons used Dunn's nonparametric {rank_scope} pairwise z-tests{scope_suffix} with {adj_desc} at "),
            is_fdr,
            &thresh,
            ".",
        ));
    }
    runs
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BlandAltmanSpec, DataSheet, ProjectDocument, ResultSheet, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    use crate::{ReportFormat, generate_methods_report};

    #[test]
    fn bland_altman_xy_y_column_names_target_y_in_prose_and_selected_columns() -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("BaXyCol")?;
        let mut xy = XyTable::new(SubcolumnMode::Single, 3, 2)?;
        (xy.data_sets[0].title, xy.data_sets[2].title) = ("Y0".into(), "TargetY".into());
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy))?)?;
        let ba_kind = AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), xy_y_column: Some(2), ..Default::default() });
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("ba-1", "xy-1", ba_kind)?)?)?;
        let ba_txt = generate_methods_report(&doc, &SheetId::new("ba-1"), ReportFormat::PlainText)?;
        assert!(ba_txt.contains("Method agreement between X and TargetY"), "{ba_txt}");
        assert!(ba_txt.contains("Selected columns analyzed: TargetY"), "{ba_txt}");
        Ok(())
    }
}
