# Sweep: Truncated Interactive Tabs & Buttons (`truncation_collision_sweep`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::truncation_collision_sweep
```

## Summary
- Checked all visible interactive `tab`, `button`, and `radio` controls at `1024×700` and `1280×800`.
- **2 truncations** found on `result_anova` (confirms `#34` — Results tab strip ellipsizing long tab titles).

## Findings (2)
```text
[result_anova/1024x700] ellipsized tab `result.tab.variance-homogeneity`: `Test for homogeneity of variances`
[result_anova/1280x800] ellipsized tab `result.tab.variance-homogeneity`: `Test for homogeneity of variances`
```
