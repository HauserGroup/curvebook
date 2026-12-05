# Sprint <N> Contract — <Short Title>

- **Run:** `<run-slug>`
- **Scope:** (1–2 sentences describing the focused visual/UX slice for this sprint)
- **Target Scenes to Render:**
  - `desktop/dense-results-light.png`
  - `desktop/dense-datasheet-light.png`
  - `desktop/dense-graph-light.png`
  - `desktop/dense-split-light.png`
  - `desktop/dense-results-dark.png`
  - `macos/dense-results-light.png`
  - `macos/dense-datasheet-light.png`
  - `macos/dense-graph-light.png`
  - `macos/dense-split-light.png`
  - `macos/dense-results-dark.png`

## Binary Acceptance Criteria (Default: FAIL)

| # | Criterion | Rule IDs | Status |
|---|---|---|---|
| 1 | | | `FAIL` |
| 2 | | | `FAIL` |
| 3 | | | `FAIL` |

## Subtraction Target
- What visual noise, redundant control, or chrome will be **removed or simplified** in this sprint?

## Automated Checks Required Before Evaluation
- `cargo run -p curvebook-ui-egui --example ui_harness_scenes -- --out .cb-harness/<run-slug>/sprint-<N>-renders --chrome both`
- `cargo xtask ci quick --direct`
