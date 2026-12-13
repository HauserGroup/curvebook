# Sweep: Cross-Region Duplicate Button Labels (`cross_region_duplicate_labels`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::cross_region_duplicate_labels
```

## Summary
- Checked visible button labels across `start_screen`, `data_xy`, `result_anova`, `graph_xy`, `layout_fig`, and `split_data_graph` at `1440×900`.
- **16 duplicate visible labels** found, including `Copy` (toolbar vs Results tab bar), `Swap`/`Close` (duplicated on both Split View headers), `Graphs`/`Info`/`Layouts`/`Results` (collapsed left rail vs Status Footer), and two intra-toolbar collisions (`More` on `graph_xy`, `Align` on `layout_fig`).

## Findings (16)
```text
[start_screen] duplicate label `Family Pane` -> TopChrome:toolbar.pane_family, Navigator:family.rail.toggle
[start_screen] duplicate label `Graphs` -> StatusFooter:status.kind.graphs, Navigator:nav.rail.graphs
[start_screen] duplicate label `Info` -> StatusFooter:status.kind.info, Navigator:nav.rail.info
[start_screen] duplicate label `Layouts` -> StatusFooter:status.kind.layouts, Navigator:nav.rail.layouts
[start_screen] duplicate label `Project Navigator` -> TopChrome:toolbar.pane_navigator, Navigator:nav.rail.expand
[start_screen] duplicate label `Results` -> StatusFooter:status.kind.results, Navigator:nav.rail.results
[data_xy] duplicate label `Project Navigator` -> TopChrome:toolbar.pane_navigator, Navigator:nav.collapse_rail
[result_anova] duplicate label `Copy` -> TopChrome:toolbar.copy, CenterStage:result.copy_selection
[result_anova] duplicate label `Project Navigator` -> TopChrome:toolbar.pane_navigator, Navigator:nav.collapse_rail
[graph_xy] duplicate label `More` -> TopChrome:toolbar.graph_options, TopChrome:toolbar.text_options
[graph_xy] duplicate label `Project Navigator` -> TopChrome:toolbar.pane_navigator, Navigator:nav.collapse_rail
[layout_fig] duplicate label `Align` -> TopChrome:toolbar.layout_align, TopChrome:toolbar.text_align
[layout_fig] duplicate label `Project Navigator` -> TopChrome:toolbar.pane_navigator, Navigator:nav.collapse_rail
[split_data_graph] duplicate label `Close` -> CenterStage:split.header.close.primary, CenterStage:split.close
[split_data_graph] duplicate label `Project Navigator` -> TopChrome:toolbar.pane_navigator, Navigator:nav.collapse_rail
[split_data_graph] duplicate label `Swap` -> CenterStage:split.header.swap.primary, CenterStage:split.swap
```
