use super::cell_parse::*;
use super::summary_format::*;
use super::*;
use curvebook_format_core::xml::parse_xml;

#[test]
fn estimate_table_cells_matches_allocated_cell_slots_across_all_archetypes() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile>
  <TableSequence>
<Table ID="xy-sd" TableType="XY" XEVFormat="SD" YFormat="replicates" Replicates="2">
  <XColumn><Subcolumn><d>1</d><d>2</d><d>3</d></Subcolumn><Subcolumn><d>0.1</d></Subcolumn><Subcolumn><d>3</d></Subcolumn></XColumn>
  <YColumn><Subcolumn><d>10</d></Subcolumn><Subcolumn><d>11</d></Subcolumn></YColumn>
  <YColumn><Subcolumn><d>20</d></Subcolumn><Subcolumn><d>21</d></Subcolumn></YColumn>
</Table>
<Table ID="xy-seq" TableType="XY" XFormat="sequence" X0="0" DeltaX="5">
  <RowTitlesColumn><Subcolumn><d>r1</d><d>r2</d><d>r3</d><d>r4</d></Subcolumn></RowTitlesColumn>
  <YColumn><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn>
</Table>
<Table ID="surv" TableType="Survival">
  <XColumn><Subcolumn><d>5</d><d>10</d><d>15</d></Subcolumn></XColumn>
  <YColumn><Subcolumn><d>1</d><d>0</d><d>1</d></Subcolumn></YColumn>
  <YColumn><Subcolumn><d>0</d><d>1</d><d>0</d></Subcolumn></YColumn>
</Table>
<Table ID="col" TableType="OneWay" YFormat="SD">
  <YColumn><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>0.2</d></Subcolumn><Subcolumn><d>5</d></Subcolumn></YColumn>
</Table>
<Table ID="grp" TableType="TwoWay" Replicates="3">
  <YColumn><Subcolumn><d>1</d><d>2</d></Subcolumn><Subcolumn><d>3</d><d>4</d></Subcolumn><Subcolumn><d>5</d><d>6</d></Subcolumn></YColumn>
</Table>
<Table ID="cont" TableType="Contingency">
  <YColumn><Subcolumn><d>10</d><d>20</d></Subcolumn></YColumn>
  <YColumn><Subcolumn><d>5</d><d>15</d></Subcolumn></YColumn>
</Table>
<Table ID="pow" TableType="PartsOfWhole">
  <YColumn><Subcolumn><d>25</d><d>75</d></Subcolumn></YColumn>
</Table>
<Table ID="mv" TableType="MultipleVariables">
  <YColumn><Subcolumn><d>A</d><d>B</d><d>C</d></Subcolumn></YColumn>
  <YColumn><Subcolumn><d>1</d><d>2</d><d>3</d></Subcolumn></YColumn>
</Table>
<Table ID="nest" TableType="Nested">
  <YColumn><Subcolumn><d>1</d><d>2</d></Subcolumn><Subcolumn><d>3</d><d>4</d></Subcolumn></YColumn>
  <YColumn><Subcolumn><d>5</d><d>6</d></Subcolumn></YColumn>
</Table>
  </TableSequence>
</PrismFile>"#;

    let root = parse_xml(xml).unwrap();
    let seq = root.first_child("TableSequence").unwrap();
    let mut total_slots = 0_usize;
    for table_el in seq.children_named("Table") {
        let kind = resolve_table_kind(table_el.attr("TableType"), table_el.attr("ExtTableType"), false, "t", &mut Vec::new());
        let reps = parse_replicates_attr(table_el.attr("Replicates"));
        let row_titles = table_el
            .first_child("RowTitlesColumn")
            .map(|el| extract_column_subcolumns(el).into_iter().next().unwrap_or_default())
            .unwrap_or_default();
        let x_cols = table_el.first_child("XColumn").map(extract_column_subcolumns).unwrap_or_default();
        let x_res = resolve_x_mode(
            &PzfxXModeCtx {
                kind,
                table_el,
                x_el: table_el.first_child("XColumn"),
                explicit_x_title: None,
                x_cols: &x_cols,
                x_declared_subs: None,
                scope: NumericParseScope::default(),
                table_id: "t",
            },
            &mut Vec::new(),
        )
        .unwrap();
        let parsed_x = ParsedXColumn {
            source_el: table_el.first_child("XColumn"),
            advanced_el: None,
            title: String::from("X"),
            mode: x_res.mode,
            display_decimals: None,
            scientific: false,
            declared_subs: None,
            sub_titles: Vec::new(),
            cols: x_cols,
            sub_stats: Vec::new(),
            is_text_x: x_res.is_text_x,
            is_start_end_date: x_res.is_start_end_date,
            has_end_dates: false,
        };
        let parsed_y: Vec<ParsedYColumn> = table_el
            .children_named("YColumn")
            .enumerate()
            .map(|(i, y_el)| ParsedYColumn {
                title: default_column_label(i),
                declared_subcolumns: None,
                display_decimals: None,
                scientific: false,
                mv_type: None,
                sub_titles: Vec::new(),
                subcolumns: extract_column_subcolumns(y_el),
                sub_stats: Vec::new(),
            })
            .collect();
        let y_res = resolve_subcolumn_mode(kind, table_el.attr("YFormat"), reps, &parsed_y, "t", &mut Vec::new()).unwrap();
        let mode = y_res.mode;
        let max_y = parsed_y.iter().flat_map(|c| c.subcolumns.iter().map(Vec::len)).max().unwrap_or(0);
        let max_x = parsed_x.cols.iter().map(Vec::len).max().unwrap_or(0);
        let rows = row_titles.len().max(max_x).max(max_y);
        let est = estimate_table_cells(kind, mode, &parsed_x.mode, &parsed_y, rows).unwrap();
        let arch = build_table_archetype(&PzfxTableBuildCtx {
            kind,
            subcolumn_mode: mode,
            parsed_x: &parsed_x,
            parsed_y: &parsed_y,
            row_titles: vec![String::new(); rows],
            has_row_titles: false,
            row_factor_title: None,
            row_count: rows,
        })
        .unwrap();
        assert_eq!(est, arch.allocated_cell_slots(), "estimate mismatch for {kind:?}");
        total_slots += arch.allocated_cell_slots();
    }
    // xy-sd: 3*(3+4)=21, xy-seq: 4*(0+1)=4, surv: 3*(1+2)=9, col: 1*3=3, grp: 2*3=6, cont: 2*2=4, pow: 2*1=2, mv: 3*2=6, nest: 2*(2+1)=6
    assert_eq!(total_slots, 61);
}

#[test]
fn estimate_table_cells_rejects_usize_overflow_cleanly() {
    let parsed_y: Vec<ParsedYColumn> = (0..1_024)
        .map(|_| ParsedYColumn {
            title: String::from("A"),
            declared_subcolumns: None,
            display_decimals: None,
            scientific: false,
            mv_type: None,
            sub_titles: Vec::new(),
            subcolumns: vec![vec![]],
            sub_stats: Vec::new(),
        })
        .collect();
    let x_mode = XColumnMode::default();
    let err = estimate_table_cells(TableKind::Xy, SubcolumnMode::RawReplicates(512), &x_mode, &parsed_y, usize::MAX).unwrap_err();
    assert!(matches!(err, FormatError::XmlLimitExceeded { offset: 0, .. }));

    let surv_err = estimate_table_cells(TableKind::Survival, SubcolumnMode::Single, &x_mode, &parsed_y, usize::MAX).unwrap_err();
    assert!(matches!(surv_err, FormatError::XmlLimitExceeded { offset: 0, .. }));
}

#[test]
fn r1_s06_04_widens_compatible_tables_and_warns_when_subcolumns_discarded() {
    let oneway_xml = r#"<?xml version="1.0"?><PrismFile><TableSequence><Table ID="t-col" TableType="OneWay"><Title>Treatment</Title>
<YColumn Subcolumns="2"><Title>DoseA</Title><Subcolumn><d>1</d><d>2</d></Subcolumn><Subcolumn><d>30</d><d>40</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#;
    let rep = import_pzfx_str(oneway_xml).unwrap();
    assert!(
        rep.warnings.iter().any(|w| {
            w.kind == ImportWarningKind::CoercedValue
                && w.source == "t-col"
                && w.message.contains("Treatment")
                && w.message.contains("DoseA")
                && w.message.contains("discarded 1 subcolumn")
        }),
        "unexpected warnings: {:?}",
        rep.warnings
    );

    let xy_xml = r#"<?xml version="1.0"?><PrismFile><TableSequence><Table ID="t-xy" TableType="XY"><Title>Curve</Title>
<XColumn><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>
<YColumn Subcolumns="3"><Title>Resp</Title><Subcolumn><d>10</d><d>20</d></Subcolumn><Subcolumn><d>11</d><d>21</d></Subcolumn><Subcolumn><d>12</d><d>22</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#;
    let xy_rep = import_pzfx_str(xy_xml).unwrap();
    assert!(xy_rep.warnings.is_empty(), "expected lossless widening without warning, got {:?}", xy_rep.warnings);
    let TableArchetype::Xy(xy) = &xy_rep.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(3));
    assert_eq!(xy.data_sets[0].cell(1, 2).unwrap().active_number(), Some(22.0));

    let grp_xml = r#"<?xml version="1.0"?><PrismFile><TableSequence><Table ID="t-grp" TableType="TwoWay"><Title>Grouped</Title>
<YColumn Subcolumns="2"><Title>Drug</Title><Subcolumn><d>5</d></Subcolumn><Subcolumn><d>6</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#;
    let grp_rep = import_pzfx_str(grp_xml).unwrap();
    assert!(grp_rep.warnings.is_empty(), "expected lossless widening without warning, got {:?}", grp_rep.warnings);
    let TableArchetype::Grouped(grp) = &grp_rep.document.data_sheets[0].archetype else { panic!("expected Grouped") };
    assert_eq!(grp.subcolumn_mode, SubcolumnMode::RawReplicates(2));
    assert_eq!(grp.data_sets[0].cell(0, 1).unwrap().active_number(), Some(6.0));

    let multi_xml = r#"<?xml version="1.0"?><PrismFile><TableSequence>
<Table ID="t-xy2" TableType="XY"><Title>XY-X2</Title>
<XColumn><Title>Conc</Title><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>0.2</d></Subcolumn></XColumn>
<YColumn><Title>Y</Title><Subcolumn><d>5</d></Subcolumn></YColumn></Table>
<Table ID="t-mv2" TableType="MultipleVariables"><Title>MV2</Title>
<YColumn><Title>Age</Title><Subcolumn><d>42</d></Subcolumn><Subcolumn><d>43</d></Subcolumn></YColumn></Table>
<Table ID="t-surv2" TableType="Survival"><Title>Surv2</Title>
<XColumn><Title>Days</Title><Subcolumn><d>10</d></Subcolumn><Subcolumn><d>11</d></Subcolumn></XColumn>
<YColumn><Title>Arm</Title><Subcolumn><d>1</d></Subcolumn></YColumn></Table>
</TableSequence></PrismFile>"#;
    let m_rep = import_pzfx_str(multi_xml).unwrap();
    assert!(m_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "t-xy2" && w.message.contains("Conc")));
    assert!(m_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "t-mv2" && w.message.contains("Age")));
    assert!(m_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "t-surv2" && w.message.contains("Days")));

    let implicit_xml = r#"<?xml version="1.0"?><PrismFile><TableSequence>
<Table ID="t" TableType="OneWay"><Title>T</Title>
<RowTitlesColumn><Subcolumn><d>r1</d><d>r2</d></Subcolumn><Subcolumn><d>extra</d></Subcolumn></RowTitlesColumn>
<YColumn><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn><Subcolumn><d>30</d><d>40</d></Subcolumn></YColumn></Table>
<Table ID="xy-imp" TableType="XY"><Title>XYImp</Title>
<XColumn><Subcolumn><d>1</d></Subcolumn></XColumn>
<YColumn><Title>B</Title><Subcolumn><d>5</d></Subcolumn><Subcolumn><d>6</d></Subcolumn></YColumn></Table>
<Table ID="xy-sd-over" TableType="XY" YFormat="SD"><Title>XYSD</Title>
<YColumn><Title>C</Title><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>0.1</d></Subcolumn><Subcolumn><d>3</d></Subcolumn><Subcolumn><d>99</d></Subcolumn></YColumn></Table>
</TableSequence></PrismFile>"#;
    let imp_rep = import_pzfx_str(implicit_xml).unwrap();
    assert!(imp_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "t" && w.message.contains("RowTitlesColumn")));
    assert!(imp_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "t" && w.message.contains("A")));
    assert!(!imp_rep.warnings.iter().any(|w| w.source == "xy-imp"), "xy-imp warnings: {:?}", imp_rep.warnings);
    let TableArchetype::Xy(xy_imp) = &imp_rep.document.data_sheets[1].archetype else { panic!("expected XY") };
    assert_eq!(xy_imp.y_subcolumn_mode, SubcolumnMode::RawReplicates(2));
    assert_eq!(xy_imp.data_sets[0].cell(0, 1).unwrap().active_number(), Some(6.0));
    assert!(imp_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "xy-sd-over" && w.message.contains("C")));

    let too_many_subs =
        format!("<PrismFile><Table ID=\"big\" TableType=\"XY\"><YColumn Subcolumns=\"{}\"/></Table></PrismFile>", curvebook_doc::MAX_SUBCOLUMNS + 1);
    assert!(matches!(import_pzfx_str(&too_many_subs), Err(FormatError::Doc(curvebook_doc::DocError::TooManySubcolumns { .. }))));

    let mut rows_xml = String::from("<XColumn><Subcolumn>");
    for r in 0..250 {
        rows_xml.push_str(&format!("<d>{r}</d>"));
    }
    rows_xml.push_str("</Subcolumn></XColumn>");
    for c in 0..100 {
        rows_xml.push_str(&format!("<YColumn Subcolumns=\"500\"><Title>Y{c}</Title></YColumn>"));
    }
    let budget_xml = format!("<PrismFile><Table ID=\"budget-widen\" TableType=\"XY\">{rows_xml}</Table></PrismFile>");
    assert!(matches!(import_pzfx_str(&budget_xml), Err(FormatError::XmlLimitExceeded { offset: 0, .. })));
}
