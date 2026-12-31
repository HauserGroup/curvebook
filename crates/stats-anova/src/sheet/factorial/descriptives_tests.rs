use crate::ancova::run_ancova_analysis;
use crate::run_factorial_anova;
use crate::sheet::nested::run_nested_analysis;
use crate::sheet::one_way::run_one_way_anova;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, Cell, CiBound, ColumnTable, DataSheet, FactorialAnovaSpec, GroupedTable, MultiplicitySpec,
    NestedAnalysisSpec, NestedTable, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResultCell, SheetId, SubcolumnMode, TableArchetype,
    VariableColumn, VariableRole,
};

fn cell_f(c: &ResultCell) -> f64 {
    match *c {
        ResultCell::Number { value, .. } => value,
        ResultCell::PValue { raw, .. } => raw,
        _ => f64::NAN,
    }
}

fn cell_i(c: &ResultCell) -> i64 {
    match *c {
        ResultCell::Integer(n) => n,
        _ => -1,
    }
}

fn cell_s(c: &ResultCell) -> &str {
    match c {
        ResultCell::Text(s) => s.as_str(),
        _ => "",
    }
}

#[test]
fn sc_a1_1_and_sc_a1_2_factorial_descriptives_and_2x2_interaction_oracle() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Unbalanced 2x2 between-subjects (3, 4, 4, 3) with one extra excluded cell in (A2, B2).
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2)?;
    g.row_factor_title = String::from("Drug");
    g.column_factor_title = String::from("Time");
    g.row_titles = vec![String::from("Ctrl"), String::from("Trt")];
    g.data_sets[0].title = String::from("T0");
    g.data_sets[1].title = String::from("T1");
    let vals: [[&[f64]; 2]; 2] = [[&[10.0, 11.0, 9.5], &[14.0, 15.2, 13.8, 14.5]], [&[12.0, 13.1, 11.8, 12.5], &[22.0, 23.5, 21.8]]];
    for (r, row_vals) in vals.iter().enumerate() {
        for (c, slice) in row_vals.iter().enumerate() {
            for (s, &v) in slice.iter().enumerate() {
                g.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    // User-excluded outlier in (Trt, T1, subcol 3).
    g.data_sets[1].cells[1][3] = Cell::number(999.0);
    g.data_sets[1].cells[1][3].excluded = true;
    let sh = DataSheet::new(SheetId::new("f-22"), "Fac2x2", TableArchetype::Grouped(g))?;
    let spec = AnalysisSpec::new(SheetId::new("r-f22"), sh.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
    let rs = run_factorial_anova(&sh, &spec, &FactorialAnovaSpec::default())?;

    let gd = rs.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing group-descriptives")?;
    assert_eq!(&gd.column_headers[..2], &["Drug", "Time"]);
    assert_eq!(gd.rows.len(), 4);
    assert_eq!(cell_i(&gd.rows[3][2]), 3); // descriptive n
    assert_eq!(cell_i(&gd.rows[3][3]), 0); // missing
    assert_eq!(cell_i(&gd.rows[3][4]), 1); // excluded
    assert_eq!(cell_i(&gd.rows[3][5]), 3); // fitted n

    let ic = rs.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing interaction-contrast-2x2")?;
    // oracle: exact closed-form unbalanced 2x2 interaction verified against R 4.x lm(y ~ a * b), Maxwell et al. (2017) Ch. 7
    assert!((cell_f(&ic.rows[0][1]) - 5.875).abs() < 1e-10);
    assert!((cell_f(&ic.rows[0][2]) - 0.769153575187).abs() < 1e-10);
    assert!((cell_f(&ic.rows[0][3]) - 7.638266517288).abs() < 1e-9);
    assert!((cell_f(&ic.rows[0][4]) - 10.0).abs() < 1e-12);
    match ic.rows[0][5] {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
            // oracle: exact Student-t CI verified against R 4.x confint(lm(y ~ a * b)), Maxwell et al. (2017) Ch. 7
            assert!((lo - 4.161219035983).abs() < 1e-9, "lo={lo}");
            assert!((hi - 7.588780964017).abs() < 1e-9, "hi={hi}");
        }
        ref other => return Err(format!("expected finite CI, got {other:?}").into()),
    }
    assert!((cell_f(&ic.rows[0][6]) - 1.761776747474e-5).abs() < 1e-9);

    // Reversed direction flips sign & CI while preserving two-sided P.
    let rev_cfg = FactorialAnovaSpec { swap_direction: true, ..Default::default() };
    let spec_rev = AnalysisSpec::new(SheetId::new("r-f22-rev"), sh.id.clone(), AnalysisKind::FactorialAnova(rev_cfg.clone()))?;
    let rs_rev = run_factorial_anova(&sh, &spec_rev, &rev_cfg)?;
    let ic_rev = rs_rev.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing reversed interaction")?;
    assert!((cell_f(&ic_rev.rows[0][1]) + 5.875).abs() < 1e-10);
    assert!((cell_f(&ic_rev.rows[0][6]) - 1.761776747474e-5).abs() < 1e-9);

    // 2. Complete 2x2 BothFactorsMatched RM (5 subjects) verified against R 4.x t.test(d).
    let mut g_rm = GroupedTable::new(SubcolumnMode::RawReplicates(5), 2, 2)?;
    g_rm.row_factor_title = String::from("Drug");
    g_rm.column_factor_title = String::from("Time");
    let rm_vals = [[[10.0, 11.2, 9.8, 10.5, 11.0], [13.0, 14.0, 12.5, 13.2, 14.1]], [[12.0, 12.8, 11.5, 12.2, 12.9], [20.0, 22.1, 19.2, 20.8, 21.5]]];
    for (r, rv) in rm_vals.iter().enumerate() {
        for (c, sv) in rv.iter().enumerate() {
            for (s, &v) in sv.iter().enumerate() {
                g_rm.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    let sh_rm = DataSheet::new(SheetId::new("rm-22"), "Rm2x2", TableArchetype::Grouped(g_rm))?;
    let rm_cfg = FactorialAnovaSpec { repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched, ..Default::default() };
    let spec_rm = AnalysisSpec::new(SheetId::new("r-rm22"), sh_rm.id.clone(), AnalysisKind::FactorialAnova(rm_cfg.clone()))?;
    let rs_rm = run_factorial_anova(&sh_rm, &spec_rm, &rm_cfg)?;
    let ic_rm = rs_rm.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing RM interaction")?;
    // oracle: exact paired difference-of-differences t-test verified against R 4.x t.test(d), Maxwell et al. (2017) Ch. 11
    assert!((cell_f(&ic_rm.rows[0][1]) - 5.58).abs() < 1e-10);
    assert!((cell_f(&ic_rm.rows[0][2]) - 0.285306852354).abs() < 1e-10);
    assert!((cell_f(&ic_rm.rows[0][3]) - 19.557889878795).abs() < 1e-9);
    assert!((cell_f(&ic_rm.rows[0][4]) - 4.0).abs() < 1e-12);
    assert!((cell_f(&ic_rm.rows[0][6]) - 4.030247806822e-5).abs() < 1e-9);

    // 3. Empty cell (n = 0) and single-obs cell (n = 1) omit SD / interaction cleanly with notes.
    let mut g_miss = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    g_miss.row_factor_title = String::from("Dose");
    g_miss.column_factor_title = String::from("Genotype");
    g_miss.data_sets[0].cells[0][0] = Cell::number(1.0);
    g_miss.data_sets[0].cells[0][1] = Cell::number(3.0);
    g_miss.data_sets[1].cells[0][0] = Cell::number(5.0); // n = 1 -> SD omitted
    g_miss.data_sets[0].cells[1][0] = Cell::number(2.0);
    g_miss.data_sets[0].cells[1][1] = Cell::number(4.0);
    let sh_m = DataSheet::new(SheetId::new("miss-22"), "Miss2x2", TableArchetype::Grouped(g_miss))?;
    let spec_m = AnalysisSpec::new(SheetId::new("r-m22"), sh_m.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
    let rs_m = run_factorial_anova(&sh_m, &spec_m, &FactorialAnovaSpec::default())?;
    let gd_m = rs_m.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing miss descriptives")?;
    assert_eq!(cell_i(&gd_m.rows[3][2]), 0);
    assert!(matches!(gd_m.rows[1][7], ResultCell::Empty)); // SD omitted for n=1
    assert!(gd_m.footnotes.iter().any(|f| f.contains("n = 0")));
    assert!(gd_m.footnotes.iter().any(|f| f.contains("n < 2")));
    let ic_m = rs_m.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing miss interaction")?;
    assert!(matches!(ic_m.rows[0][1], ResultCell::Empty));
    assert!(matches!(ic_m.rows[0][7], ResultCell::Text(ref s) if s.contains("empty")));
    assert!(!ic_m.footnotes.iter().any(|f| f.contains("swap_direction")), "must not leak raw swap_direction key");

    // 4. Main effects only (max_interaction_order = 1) omits 2x2 interaction contrast tab.
    let me_cfg = FactorialAnovaSpec { max_interaction_order: 1, ..Default::default() };
    let spec_me = AnalysisSpec::new(SheetId::new("r-f22-me"), sh.id.clone(), AnalysisKind::FactorialAnova(me_cfg.clone()))?;
    let rs_me = run_factorial_anova(&sh, &spec_me, &me_cfg)?;
    assert!(!rs_me.tabs.iter().any(|t| t.id == "interaction-contrast-2x2"), "Main effects only must omit 2x2 interaction contrast tab");
    Ok(())
}

#[test]
fn sc_a1_1_reml_2x2_interaction_oracle_and_swap_direction() -> Result<(), Box<dyn std::error::Error>> {
    // Incomplete 2x2 ColumnFactorMatched (split-plot): subject 3 in (Trt, T1) missing.
    // oracle: R 4.x nlme::lme(y ~ drug * time, random = ~1 | subj, method = "REML")
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2)?;
    g.row_factor_title = String::from("Drug");
    g.column_factor_title = String::from("Time");
    g.row_titles = vec![String::from("Ctrl"), String::from("Trt")];
    g.data_sets[0].title = String::from("T0");
    g.data_sets[1].title = String::from("T1");
    let ctrl_t0 = [10.0, 11.2, 9.8, 10.5];
    let ctrl_t1 = [13.0, 14.1, 12.5, 13.4];
    let trt_t0 = [12.0, 12.8, 11.5, 12.4];
    let trt_t1 = [20.5, 22.0, 19.8]; // subject 3 missing
    for s in 0..4 {
        g.data_sets[0].cells[0][s] = Cell::number(ctrl_t0[s]);
        g.data_sets[1].cells[0][s] = Cell::number(ctrl_t1[s]);
        g.data_sets[0].cells[1][s] = Cell::number(trt_t0[s]);
    }
    for (s, &v) in trt_t1.iter().enumerate() {
        g.data_sets[1].cells[1][s] = Cell::number(v);
    }
    let sh = DataSheet::new(SheetId::new("reml-22"), "Reml2x2", TableArchetype::Grouped(g))?;
    let cfg = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        fit_reml_on_missing: true,
        df_method: curvebook_doc::MixedModelDfMethod::Satterthwaite,
        ..Default::default()
    };
    let spec = AnalysisSpec::new(SheetId::new("r-reml22"), sh.id.clone(), AnalysisKind::FactorialAnova(cfg.clone()))?;
    let rs = run_factorial_anova(&sh, &spec, &cfg)?;
    let main = rs.tabs.iter().find(|t| t.id == "factorial-anova").ok_or("missing main tab")?;
    let ic = rs.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing REML interaction contrast")?;

    let est = cell_f(&ic.rows[0][1]);
    let se = cell_f(&ic.rows[0][2]);
    let t = cell_f(&ic.rows[0][3]);
    let df = cell_f(&ic.rows[0][4]);
    let p = cell_f(&ic.rows[0][6]);
    // Satterthwaite uses unadjusted REML GLS covariance Phi, matching nlme::lme directly.
    assert!((est - 5.7844831212726).abs() < 1e-4, "est={est}");
    assert!((se - 0.23829854524507).abs() < 1e-4, "se={se}");
    assert!(df.is_finite() && df > 0.0, "df={df}");
    assert!(p.is_finite() && p > 0.0 && p < 1e-4, "p={p}");
    // Exact consistency with the REML main table's interaction term (row index 2).
    let int_den_df = cell_f(&main.rows[2][1]);
    let int_f = cell_f(&main.rows[2][2]);
    let int_p = cell_f(&main.rows[2][3]);
    assert!((t * t - int_f).abs() < 1e-6 * int_f.max(1.0), "t^2={} vs F={int_f}", t * t);
    assert!((df - int_den_df).abs() < 1e-9, "df={df} vs int_den_df={int_den_df}");
    assert!((p - int_p).abs() < 1e-9, "p={p} vs int_p={int_p}");

    // Kenward-Roger applies small-sample covariance adjustment Phi_A while staying exact with main table F/df/P.
    let cfg_kr = FactorialAnovaSpec { df_method: curvebook_doc::MixedModelDfMethod::KenwardRoger, ..cfg.clone() };
    let spec_kr = AnalysisSpec::new(SheetId::new("r-reml22-kr"), sh.id.clone(), AnalysisKind::FactorialAnova(cfg_kr.clone()))?;
    let rs_kr = run_factorial_anova(&sh, &spec_kr, &cfg_kr)?;
    let main_kr = rs_kr.tabs.iter().find(|t| t.id == "factorial-anova").ok_or("missing KR main tab")?;
    let ic_kr = rs_kr.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing KR interaction")?;
    assert!((cell_f(&ic_kr.rows[0][1]) - est).abs() < 1e-10);
    assert!(cell_f(&ic_kr.rows[0][2]) >= se);
    let t_kr = cell_f(&ic_kr.rows[0][3]);
    let f_kr = cell_f(&main_kr.rows[2][2]);
    assert!((t_kr * t_kr - f_kr).abs() < 1e-6 * f_kr.max(1.0), "KR t^2={} vs F={f_kr}", t_kr * t_kr);
    assert!((cell_f(&ic_kr.rows[0][4]) - cell_f(&main_kr.rows[2][1])).abs() < 1e-9);
    assert!((cell_f(&ic_kr.rows[0][6]) - cell_f(&main_kr.rows[2][3])).abs() < 1e-9);

    // Reversing direction flips estimate sign and keeps SE, df, and two-sided P unchanged.
    let cfg_rev = FactorialAnovaSpec { swap_direction: true, ..cfg };
    let spec_rev = AnalysisSpec::new(SheetId::new("r-reml22-rev"), sh.id.clone(), AnalysisKind::FactorialAnova(cfg_rev.clone()))?;
    let rs_rev = run_factorial_anova(&sh, &spec_rev, &cfg_rev)?;
    let ic_rev = rs_rev.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing reversed REML interaction")?;
    assert!((cell_f(&ic_rev.rows[0][1]) + est).abs() < 1e-10);
    assert!((cell_f(&ic_rev.rows[0][2]) - se).abs() < 1e-10);
    assert!((cell_f(&ic_rev.rows[0][6]) - p).abs() < 1e-12);
    Ok(())
}

#[test]
fn sc_a1_1_zero_residual_df_and_variance_and_split_plot_rm() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Saturated 2x2 (n = 1 per cell -> df_err = 0): engine rejects at source (no bogus SE/CI/P).
    let mut g_sat = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2)?;
    g_sat.data_sets[0].cells[0][0] = Cell::number(10.0);
    g_sat.data_sets[1].cells[0][0] = Cell::number(14.0);
    g_sat.data_sets[0].cells[1][0] = Cell::number(12.0);
    g_sat.data_sets[1].cells[1][0] = Cell::number(22.0);
    let sh_sat = DataSheet::new(SheetId::new("sat-22"), "Sat2x2", TableArchetype::Grouped(g_sat))?;
    let spec_sat = AnalysisSpec::new(SheetId::new("r-sat"), sh_sat.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
    assert!(matches!(
        run_factorial_anova(&sh_sat, &spec_sat, &FactorialAnovaSpec::default()),
        Err(curvebook_stats_core::error::StatsError::InsufficientSampleSize { .. })
    ));

    // 2. Zero residual variance (n = 2 identical replicates in every cell -> MS_err = 0).
    let mut g_zv = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    for (r, row_v) in [[10.0, 14.0], [12.0, 22.0]].iter().enumerate() {
        for (c, &v) in row_v.iter().enumerate() {
            g_zv.data_sets[c].cells[r][0] = Cell::number(v);
            g_zv.data_sets[c].cells[r][1] = Cell::number(v);
        }
    }
    let sh_zv = DataSheet::new(SheetId::new("zv-22"), "Zv2x2", TableArchetype::Grouped(g_zv))?;
    let spec_zv = AnalysisSpec::new(SheetId::new("r-zv"), sh_zv.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
    let rs_zv = run_factorial_anova(&sh_zv, &spec_zv, &FactorialAnovaSpec::default())?;
    let ic_zv = rs_zv.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing zv interaction")?;
    assert!((cell_f(&ic_zv.rows[0][1]) - 6.0).abs() < 1e-12);
    for col in [2, 3, 5, 6] {
        assert!(matches!(ic_zv.rows[0][col], ResultCell::Empty), "col {col} must be empty");
    }
    assert!(cell_s(&ic_zv.rows[0][7]).contains("zero residual variance"));

    // 3. Balanced mixed 2x2 RM: ColumnFactorMatched and RowFactorMatched match interaction F = t^2.
    let mut g_sp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2)?;
    let sp_vals = [[[10.0, 11.2, 9.8, 10.5], [13.0, 14.1, 12.5, 13.4]], [[12.0, 12.8, 11.5, 12.4], [20.5, 22.0, 19.8, 21.1]]];
    for (r, rv) in sp_vals.iter().enumerate() {
        for (c, sv) in rv.iter().enumerate() {
            for (s, &v) in sv.iter().enumerate() {
                g_sp.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    let sh_sp = DataSheet::new(SheetId::new("sp-22"), "Sp2x2", TableArchetype::Grouped(g_sp))?;
    for design in [RepeatedMeasuresDesign::ColumnFactorMatched, RepeatedMeasuresDesign::RowFactorMatched] {
        let cfg = FactorialAnovaSpec { repeated_measures: design, ..Default::default() };
        let spec = AnalysisSpec::new(SheetId::new("r-sp"), sh_sp.id.clone(), AnalysisKind::FactorialAnova(cfg.clone()))?;
        let rs = run_factorial_anova(&sh_sp, &spec, &cfg)?;
        let main = rs.tabs.iter().find(|t| t.id == "factorial-anova").ok_or("missing sp main")?;
        let ic = rs.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing sp interaction")?;
        let t = cell_f(&ic.rows[0][3]);
        let df = cell_f(&ic.rows[0][4]);
        let p = cell_f(&ic.rows[0][6]);
        let int_f = cell_f(&main.rows[2][3]);
        let int_p = cell_f(&main.rows[2][4]);
        assert!((t * t - int_f).abs() < 1e-6 * int_f.max(1.0), "{design:?}: t^2={} vs F={int_f}", t * t);
        assert!((df - 6.0).abs() < 1e-12, "{design:?}: df={df}");
        assert!((p - int_p).abs() < 1e-9, "{design:?}: p={p} vs int_p={int_p}");
    }
    Ok(())
}

#[test]
fn sc_a1_2_duplicate_titles_and_mv_missing_empty_cells() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Duplicate row and column titles in 2x2 GroupedTable stay distinct (matched by index).
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2)?;
    g.row_titles = vec![String::from("Dup"), String::from("Dup")];
    g.data_sets[0].title = String::from("Arm");
    g.data_sets[1].title = String::from("Arm");
    let data = [[[1.0, 2.0, 3.0], [10.0, 11.0, 12.0]], [[20.0, 21.0, 22.0], [100.0, 102.0, 999.0]]];
    for (r, rv) in data.iter().enumerate() {
        for (c, sv) in rv.iter().enumerate() {
            for (s, &v) in sv.iter().enumerate() {
                g.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    g.data_sets[1].cells[1][2].excluded = true;
    let sh = DataSheet::new(SheetId::new("dup-22"), "Dup2x2", TableArchetype::Grouped(g))?;
    let spec = AnalysisSpec::new(SheetId::new("r-dup"), sh.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
    let rs = run_factorial_anova(&sh, &spec, &FactorialAnovaSpec::default())?;
    let gd = rs.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing dup descriptives")?;
    assert_eq!(gd.rows.len(), 4);
    assert!((cell_f(&gd.rows[0][6]) - 2.0).abs() < 1e-12);
    assert!((cell_f(&gd.rows[1][6]) - 11.0).abs() < 1e-12);
    assert!((cell_f(&gd.rows[2][6]) - 21.0).abs() < 1e-12);
    assert!((cell_f(&gd.rows[3][6]) - 101.0).abs() < 1e-12);
    assert_eq!(cell_i(&gd.rows[3][2]), 2); // n
    assert_eq!(cell_i(&gd.rows[3][3]), 0); // missing
    assert_eq!(cell_i(&gd.rows[3][4]), 1); // excluded
    assert_eq!(cell_i(&gd.rows[3][5]), 2); // fitted n

    // 2. MultipleVariables 2x2 with empty cell (A2, B2), excluded y in (A1, B2), and missing factor row.
    let mut col_a = VariableColumn::new("Drug", 0)?;
    col_a.role = VariableRole::Categorical;
    let mut col_b = VariableColumn::new("Time", 0)?;
    col_b.role = VariableRole::Categorical;
    let mut col_y = VariableColumn::new("Resp", 0)?;
    col_y.role = VariableRole::Continuous;
    let rows_mv: [(&str, &str, Option<f64>, bool); 8] = [
        ("A1", "B1", Some(1.0), false),
        ("A1", "B1", Some(3.0), false),
        ("A1", "B2", Some(5.0), false),
        ("A1", "B2", Some(99.0), true), // excluded y in (A1, B2)
        ("A2", "B1", Some(7.0), false),
        ("A2", "B1", Some(9.0), false),
        ("", "B2", Some(11.0), false), // missing factor level -> unassigned
        ("A1", "B2", Some(6.0), false),
    ];
    for &(a, b, y_opt, excl) in &rows_mv {
        col_a.cells.push(if a.is_empty() { Cell::empty() } else { Cell::text(a) });
        col_b.cells.push(Cell::text(b));
        let mut cy = y_opt.map_or_else(Cell::empty, Cell::number);
        cy.excluded = excl;
        col_y.cells.push(cy);
    }
    let mut mv = curvebook_doc::MultipleVariablesTable::new(3, 8)?;
    mv.variables = vec![col_a, col_b, col_y];
    let sh_mv = DataSheet::new(SheetId::new("mv-22"), "Mv2x2", TableArchetype::MultipleVariables(mv))?;
    let mv_cfg = FactorialAnovaSpec { response_column: Some(2), multifactor_columns: vec![0, 1], ..Default::default() };
    let spec_mv = AnalysisSpec::new(SheetId::new("r-mv"), sh_mv.id.clone(), AnalysisKind::FactorialAnova(mv_cfg.clone()))?;
    let rs_mv = run_factorial_anova(&sh_mv, &spec_mv, &mv_cfg)?;
    let gd_mv = rs_mv.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing mv descriptives")?;
    assert_eq!(gd_mv.rows.len(), 4, "Cartesian product must emit empty (A2, B2)");
    // (A1, B2) row has n=2, missing=0, excluded=1, fitted=2.
    let row_a1b2 = gd_mv.rows.iter().find(|r| cell_s(&r[0]) == "A1" && cell_s(&r[1]) == "B2").ok_or("missing A1,B2")?;
    assert_eq!(cell_i(&row_a1b2[2]), 2);
    assert_eq!(cell_i(&row_a1b2[3]), 0);
    assert_eq!(cell_i(&row_a1b2[4]), 1);
    assert_eq!(cell_i(&row_a1b2[5]), 2);
    // (A2, B2) row is empty (n = 0).
    let row_a2b2 = gd_mv.rows.iter().find(|r| cell_s(&r[0]) == "A2" && cell_s(&r[1]) == "B2").ok_or("missing A2,B2")?;
    assert_eq!(cell_i(&row_a2b2[2]), 0);
    assert!(matches!(row_a2b2[6], ResultCell::Empty));
    assert!(gd_mv.footnotes.iter().any(|f| f.contains("n = 0")));
    assert!(gd_mv.footnotes.iter().any(|f| f.contains("1 non-empty row(s)")));

    // 3. 3-way GroupedTable reports real missing/excluded counts (not hardcoded 0).
    let mut g3 = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 2)?;
    g3.three_way_grouping = Some(curvebook_doc::ThreeWayColumnGrouping {
        factor_1_name: String::from("Sex"),
        factor_2_name: String::from("Genotype"),
        factor_1_levels: [String::from("F"), String::from("M")],
        factor_2_levels: [String::from("WT"), String::from("KO")],
    });
    for (c, ds) in g3.data_sets.iter_mut().enumerate() {
        for (r, cell_row) in ds.cells.iter_mut().enumerate().take(2) {
            cell_row[0] = Cell::number((1 + c * 2 + r) as f64);
            cell_row[1] = Cell::number((2 + c * 2 + r) as f64);
        }
    }
    g3.data_sets[3].cells[1][1].excluded = true;
    let sh_g3 = DataSheet::new(SheetId::new("g3-desc"), "G3", TableArchetype::Grouped(g3))?;
    let g3_cfg = FactorialAnovaSpec { three_way: true, ..Default::default() };
    let spec_g3 = AnalysisSpec::new(SheetId::new("r-g3"), sh_g3.id.clone(), AnalysisKind::FactorialAnova(g3_cfg.clone()))?;
    let rs_g3 = run_factorial_anova(&sh_g3, &spec_g3, &g3_cfg)?;
    let gd_g3 = rs_g3.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing 3-way descriptives")?;
    assert_eq!(gd_g3.rows.len(), 8);
    assert_eq!(cell_i(&gd_g3.rows[7][3]), 1); // n
    assert_eq!(cell_i(&gd_g3.rows[7][4]), 0); // missing
    assert_eq!(cell_i(&gd_g3.rows[7][5]), 1); // excluded
    assert_eq!(cell_i(&gd_g3.rows[7][6]), 1); // fitted n
    Ok(())
}

#[test]
fn sc_a1_2_one_way_nested_and_ancova_emit_group_descriptives() -> Result<(), Box<dyn std::error::Error>> {
    // 1. One-way raw variants (Ordinary, Welch, BF+Welch, KW, LognormalOrdinary, Trimmed, RM, Friedman).
    let mut ct = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 3, 5)?;
    ct.data_sets[0].title = String::from("Ctrl");
    ct.data_sets[1].title = String::from("Low");
    ct.data_sets[2].title = String::from("High");
    let cols = [[2.0, 3.0, 4.0, 5.0, 6.0], [10.0, 12.0, 14.0, 16.0, 18.0], [20.0, 22.0, 25.0, 28.0, 30.0]];
    for (c, slice) in cols.iter().enumerate() {
        for (r, &v) in slice.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let sh_ow = DataSheet::new(SheetId::new("ow-gd"), "OneWay", TableArchetype::Column(ct))?;
    for method in [
        OneWayMethod::OrdinaryAnova,
        OneWayMethod::WelchAnova,
        OneWayMethod::BrownForsytheAndWelch,
        OneWayMethod::KruskalWallis,
        OneWayMethod::LognormalOrdinary,
        OneWayMethod::TrimmedMeansAnova,
        OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
        OneWayMethod::Friedman,
    ] {
        let cfg = OneWayAnovaSpec { method, multiplicity: MultiplicitySpec::default(), ..Default::default() };
        let spec = AnalysisSpec::new(SheetId::new("r-ow"), sh_ow.id.clone(), AnalysisKind::OneWayAnova(cfg.clone()))?;
        let rs = run_one_way_anova(&sh_ow, &spec, &cfg)?;
        let gd = rs.tabs.iter().find(|t| t.id == "group-descriptives").ok_or_else(|| format!("missing group-descriptives for {method:?}"))?;
        assert_eq!(gd.rows.len(), 3);
        assert_eq!(cell_i(&gd.rows[0][1]), 5);
        // Original scale check (even for LognormalOrdinary!).
        assert!((cell_f(&gd.rows[0][4]) - 4.0).abs() < 1e-12, "{method:?}: mean={}", cell_f(&gd.rows[0][4]));
        assert!((cell_f(&gd.rows[0][6]) - 4.0).abs() < 1e-12, "{method:?}: median={}", cell_f(&gd.rows[0][6]));
    }

    // 2. Summary-only one-way ANOVA marks Median unavailable.
    let mut ct_sum = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 1)?;
    ct_sum.subcolumn_mode = SubcolumnMode::MeanSdN;
    ct_sum.data_sets[0].title = String::from("Ctrl");
    ct_sum.data_sets[1].title = String::from("Trt");
    ct_sum.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(6.0)];
    ct_sum.data_sets[1].cells[0] = vec![Cell::number(15.0), Cell::number(3.0), Cell::number(6.0)];
    let sh_sum = DataSheet::new(SheetId::new("ow-sum"), "OneWaySum", TableArchetype::Column(ct_sum))?;
    let sum_cfg = OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() };
    let spec_sum = AnalysisSpec::new(SheetId::new("r-sum"), sh_sum.id.clone(), AnalysisKind::OneWayAnova(sum_cfg.clone()))?;
    let rs_sum = run_one_way_anova(&sh_sum, &spec_sum, &sum_cfg)?;
    let gd_sum = rs_sum.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing summary group-descriptives")?;
    assert!(cell_s(&gd_sum.rows[0][6]).contains("Unavailable"));

    // 3. Nested ANOVA reports independent units as n, pooled technical replicates as Measurements, and separate Missing/Excluded.
    let mut nt = NestedTable::new(2, 2, 2)?;
    nt.groups[0].title = String::from("Ctrl");
    nt.groups[1].title = String::from("Trt");
    nt.groups[0].cells = vec![vec![Cell::number(1.0), Cell::number(3.0)], vec![Cell::number(2.0), Cell::number(4.0)]].into();
    nt.groups[1].cells = vec![vec![Cell::number(10.0), Cell::number(12.0)], vec![Cell::number(11.0), Cell::number(999.0)]].into();
    nt.groups[1].cells[1][1].excluded = true;
    let sh_nt = DataSheet::new(SheetId::new("nt-gd"), "Nested", TableArchetype::Nested(nt))?;
    let nt_cfg = NestedAnalysisSpec::default();
    let spec_nt = AnalysisSpec::new(SheetId::new("r-nt"), sh_nt.id.clone(), AnalysisKind::NestedComparison(nt_cfg.clone()))?;
    let rs_nt = run_nested_analysis(&sh_nt, &spec_nt, &nt_cfg)?;
    let gd_nt = rs_nt.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing nested group-descriptives")?;
    assert_eq!(gd_nt.column_headers[1..5], ["n", "Measurements", "Missing", "Excluded"]);
    assert_eq!(gd_nt.rows.len(), 2);
    assert_eq!(cell_i(&gd_nt.rows[1][1]), 2); // independent biological units
    assert_eq!(cell_i(&gd_nt.rows[1][2]), 3); // pooled technical measurements
    assert_eq!(cell_i(&gd_nt.rows[1][3]), 0); // missing
    assert_eq!(cell_i(&gd_nt.rows[1][4]), 1); // excluded
    assert!((cell_f(&gd_nt.rows[1][5]) - 11.0).abs() < 1e-12);

    // 4. ANCOVA emits group-descriptives with per-group omitted counts & unassigned footnote.
    let mut g_col = VariableColumn::new("Arm", 0)?;
    g_col.role = VariableRole::Categorical;
    let mut x_col = VariableColumn::new("Age", 0)?;
    x_col.role = VariableRole::Continuous;
    let mut y_col = VariableColumn::new("Score", 0)?;
    y_col.role = VariableRole::Continuous;
    let anc_rows: [(&str, Option<f64>, Option<f64>, bool); 8] = [
        ("A", Some(20.0), Some(10.0), false),
        ("A", Some(30.0), Some(12.0), false),
        ("A", Some(40.0), Some(14.0), false),
        ("B", Some(22.0), Some(20.0), false),
        ("B", Some(32.0), Some(24.0), false),
        ("B", Some(42.0), Some(28.0), false),
        ("B", Some(50.0), Some(999.0), true), // excluded in group B
        ("", Some(35.0), Some(15.0), false),  // missing group label -> unassigned
    ];
    for &(g, x, y, excl) in &anc_rows {
        g_col.cells.push(if g.is_empty() { Cell::empty() } else { Cell::text(g) });
        x_col.cells.push(x.map_or_else(Cell::empty, Cell::number));
        let mut cy = y.map_or_else(Cell::empty, Cell::number);
        cy.excluded = excl;
        y_col.cells.push(cy);
    }
    let mut mv_anc = curvebook_doc::MultipleVariablesTable::new(3, 8)?;
    mv_anc.variables = vec![g_col, x_col, y_col];
    let sh_anc = DataSheet::new(SheetId::new("anc-gd"), "Ancova", TableArchetype::MultipleVariables(mv_anc))?;
    let anc_cfg = AncovaSpec { response_column: 2, group_column: 0, covariate_columns: vec![1], ..Default::default() };
    let spec_anc = AnalysisSpec::new(SheetId::new("r-anc"), sh_anc.id.clone(), AnalysisKind::Ancova(anc_cfg.clone()))?;
    let rs_anc = run_ancova_analysis(&sh_anc, &spec_anc, &anc_cfg)?;
    let gd_anc = rs_anc.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing ancova group-descriptives")?;
    assert_eq!(gd_anc.column_headers[0], "Arm");
    assert_eq!(gd_anc.rows.len(), 2);
    assert_eq!(cell_i(&gd_anc.rows[1][1]), 3);
    assert_eq!(cell_i(&gd_anc.rows[1][2]), 0); // missing
    assert_eq!(cell_i(&gd_anc.rows[1][3]), 1); // excluded
    assert!((cell_f(&gd_anc.rows[1][4]) - 24.0).abs() < 1e-12);
    assert!(gd_anc.footnotes.iter().any(|f| f.contains("1 omitted row(s)")));
    Ok(())
}
