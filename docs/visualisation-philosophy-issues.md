# Current Figure & Visualisation Issues Spotted During Philosophy Pass *(working log)*

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This is an informal working log of concrete figure, encoding, and rendering issues spotted in CurveBook while drafting the Visualisation Philosophy. **Agents and contributors MUST NOT treat this file as a binding spec or implement changes directly from it** without converting an item into a scoped issue or roadmap task.

Purpose: capture real, observed figure and chart defects as we encounter them so they stay out of `docs/visualisation-philosophy.md` (which stays architectural) and can later be triaged into `docs/figure-design.md`, `docs/design-language.md` §10, `docs/ROADMAP.md`, or GitHub issues.

---

## 1. Spec audit: `figure-design.md` and `design-language.md` §10 vs. draft `VP1`–`VP7`

*Observed 2026-12-27.*

### 1.1 Direct tensions with existing rules

| # | Observed issue | Relevant draft `VP` | Direction for eventual fix |
|---|---|---|---|
| 1 | `F4.1` currently defaults column and grouped graphs to a **bar with overlaid beeswarm**, contradicting `SP2.2` (points + 95% CI, no bar container). Bar containers on continuous data still induce within-the-bar bias and imply zero-based amounts even with points overlaid. | `VP1.1`, `VP4.2` | Change default continuous column/grouped graphs to points + summary mark + 95% CI (keeping bar + beeswarm one choice away; saved projects preserved under `F2.11`). |
| 2 | `F2.5` cycles six closed polygons (`circle`, `square`, `triangle up`, `triangle down`, `diamond`, `hexagon`) alongside colour (`F4.7`), without distinguishing multi-series XY from single-variable column/strip plots. At `5 pt`, close polygons blur together and redundant shape on single-variable strip plots can confuse typical-vision readers. | `VP5.4` (Decision #2) | Keep uniform circles on single-variable column/strip plots where position already separates groups; revise `F2.5` toward a higher-contrast perceptual shape cycle for multi-series XY/curve plots. |
| 3 | `F3.4` auto-rotates colliding category tick labels (`45°` or `90°`) instead of favouring horizontal bars for long category names. | `VP6.3` | Keep rotation as a fallback for fixed vertical layouts, but prefer or nudge toward horizontal bar orientation when category labels are long. |
| 4 | `F5.10` / §11 #3 keeps donut as the default for parts-of-whole tables (`F1.7` familiarity + Spence & Lewandowsky, 1991) with a dismissible advisory note. | `VP2.1` | Intentional concession aligned in `VP2`'s trade-off note; revisit only if usability data shows scientists misreading category-to-category comparisons on parts-of-whole defaults. |

### 1.2 Gaps where current specs are silent

| # | Observed issue | Relevant draft `VP` | Direction for eventual fix |
|---|---|---|---|
| 5 | `F4.4` requires bars to start at their baseline, but `figure-design.md` does not specify that log-scale bars represent ratios and must start at `1`, that log-scale amounts spanning orders of magnitude should use dots rather than bars, or that Cartesian axes sharing physical units must use 1:1 grid spacing. | `VP3.1`, `VP3.2` | Add explicit log-scale baseline (`1` for ratios; dots for log amounts) and 1:1 shared-unit grid rules to `figure-design.md`. |
| 6 | `F4.8` connects paired points and `F5.4` covers curve-difference plots, but `figure-design.md` has no rules for paired nonparametric summaries (median of paired differences rather than difference of medians, matching `SP8.3`) or direct difference-CI / estimation plots. | `VP1.2`, `VP1.3`, `VP4.3` | Add paired-difference and estimation-plot visual rules alongside `F4.8` / `F5.4` (and Ho et al., 2019 referral). |
| 7 | `F6.2` sets a fixed single-column default (`252 × 180 pt`, `1.4:1`), with no rule for 1:1 identity/calibration aspect ratios or an optional banking-to-45° aid on rate-of-change / time-series curves. | `VP3.4` | Add 1:1 aspect-ratio defaults for identity/calibration plots and an opt-in banking-to-45° aspect-ratio aid for rate-of-change curves. |
| 8 | `F5.8` covers direct labelling for 2–4 line/curve series (`FD7`), and `F3.6` covers text on fills, but `figure-design.md` does not specify matching legend order to visual data order when legends are used or darkening coloured direct-label text relative to fills. | `VP6.3` | Extend `F5.8` / legend rules to match visual data order and enforce contrast on coloured direct-label text. |
| 9 | `F4.5` requires labelling error bars and whiskers, but `figure-design.md` has no rules for pairing intervals with distributional uncertainty views (violin/density/gradient/quantile dotplots) or optional, reversible null-reference / lineup overlays on diagnostic plots. | `VP4.2`, `VP4.4` | Track hybrid distributional uncertainty views and optional diagnostic null-reference overlays for future roadmap work. |
| 10 | `figure-design.md` has no rules for structured non-visual figure equivalents (AccessKit / SVG alt-text combining auto-generated L1 structure + L2 backing-dataset statistics, optional author L3 trends, no auto-L4 editorialising, plus accessible tables). | `VP7.3` | Add a coequal non-visual figure-representation spec bridging `figure-design.md` and `interface-design.md` §9. |
| 11 | `design-language.md` §10 (`V10.1`) and `F4.10`–`F4.13` verify palettes in `crates/palette`, but there is no rendered-figure CVD / greyscale preview rule to catch thin lines or small marks that fail even under CVD-safe palettes. | `VP5.2` | Add an in-app CVD / greyscale preview toggle and include rendered CVD verification in `figure-design.md` §9. |
| 12 | `F5.10` covers most graphical linting, but `figure-design.md` does not specify parameterising histograms by interpretable bin width in data units (with a nudge to test alternative widths) or keeping auto-generated exploratory annotations descriptive of *how* to read rather than editorialising conclusions. | `VP6.4`, `VP7.2` | Add data-unit histogram bin-width rules and descriptive-only exploratory annotation guidance alongside `F4.6` / `F5.10`. |
