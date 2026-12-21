# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## Action needed

- **Project files saved by `0.3.0` use schema v14** — New figure styling options (raincloud plots, `symlog10` and `asinh` axes, aspect-ratio locks, pattern fills, diverging colour-map centring, layout gutters, reverse legend order, frozen result sheets, and linear replicate-fit modes) are saved in a newer project format. CurveBook `0.3.0` opens every earlier `.curvebook` file transparently, while CurveBook `0.2.0` refuses to open v14 files so it cannot drop these settings without warning. Update shared lab installations, or keep a backup copy before sharing project files with people on `0.2.0`. See [Files, import and export](https://curvebook.org/manual/latest/files.html).

## Highlights

- **Expanded publication figures and multi-panel layouts.** You can now build raincloud plots, bi-symmetric `symlog10` and `asinh` axes, diverging colour-map centring, fill patterns, semantic palette slots, layout gutters, reverse legend order, shared page legends, and full **Apply Style From** transfers across figures. See [Graphs and export](https://curvebook.org/manual/latest/graphs.html).
- **Frozen result sheets and sheet colour tags.** Freeze any result sheet to lock its snapshot against upstream edits (with a clear stale badge whenever linked data changes), and organize projects visually with colour tags in the Project Navigator. See [Using the app](https://curvebook.org/manual/latest/using-the-app.html).
- **Faster, sharper desktop workspace.** Zero-copy canvas uploads, compressed lazy translations, smart scrub-unit spinners with preset stops, physical **Actual Print Size** zoom, hold-`Space` canvas panning, command-aware Undo labels, and locale-aware CJK font fallback keep everyday editing smooth and responsive. See [Using the app](https://curvebook.org/manual/latest/using-the-app.html).
- **Redesigned dialogs, tooltips, and offline Releases link.** A unified Material Symbols toolbar, bilingual Command Palette search across analyses and equations, in-situ statistical term definitions, hover tooltips across inspectors and modals, redesigned About, Cite, Help & Feedback, and User Manual dialogs, and a zero-telemetry link to the Releases page make controls self-explaining. See [Using the app](https://curvebook.org/manual/latest/using-the-app.html).
- **Hardened numerical accuracy and vector typography.** Eliminates catastrophic floating-point cancellation across curve-fitting models and normality math, adds cubic-Bezier curve fitting and hit-testing, and improves OpenType text shaping alongside more compact SVG and PDF exports. See [Curve fitting](https://curvebook.org/manual/latest/fitting.html).

## Improvements

- **More flexible data and analysis options.** Linear regression supports fitting individual replicates or row means, tables preserve literal text and categorical entries on edit/paste/import, and CLI and local AI assistant tools now offer "did you mean?" suggestions for unknown parameters and commands. See [Analyses](https://curvebook.org/manual/latest/analyses.html).
- **English-first localization.** Unreviewed interface translations are opt-in via **View › Show Draft Languages**, keeping English, Spanish, and Danish front and centre. See [Settings](https://curvebook.org/manual/latest/settings.html).
- **Stronger desktop reliability and automation parity.** Hardened background-worker commits, GPU device-loss recovery, crash-recovery journal flushing, split-root path enforcement, and consistent CLI, batch, and MCP command coverage. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html).

## Fixes

- **Dialogs, banners, and copy.** Results ambiguity banners, Analyze Data dialog subtitles, leaked internal copy, linear Y-axis auto-range, delimited import reparse ordering, cascade deletes, and narrow/high-DPI modal sizing now behave consistently.
- **XY error bars and figure polish.** XY error bars default to their series colour, small-*n* 95% confidence-interval rules align across plot types, and preview aspect ratios, bracket subtitles, and Z-order glyphs render cleanly.

## Known issues

- **Draft translations:** Interface translations other than English, Spanish, and Danish carry a `[Draft]` label in **View › Set UI Locale** until native-speaker scientific review is complete. Workaround: switch back to English, Spanish, or Danish if a label looks unclear. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
