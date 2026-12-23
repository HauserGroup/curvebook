# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## Action needed

- **Project files saved by `<version>` use schema v15** — Live links to Excel workbooks, table formatting kept from `.prism` files and `.pzfx` files, and file-name placeholders are saved in a newer project format. CurveBook `<version>` opens every earlier `.curvebook` file, but CurveBook `0.3.0` and older refuse to open v15 files, so they cannot drop these settings without warning. Update shared lab installations, or keep a backup copy before sharing project files with people on `0.3.0`. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Control tokens you choose yourself must be at least 16 bytes long** — If you set `CURVEBOOK_CONTROL_TOKEN` or use `--control-token-file` with a shorter token, replace it with a longer random one in both the app and the client. Tokens that CurveBook generates are not affected. See [Control and batch](https://curvebook.org/manual/latest/automation/control-and-batch.html).

## Highlights

- **Live links to Excel workbooks.** Link a data table to a named table, a named range, or a cell range in an `.xlsx` file, and refresh it when the workbook changes. CurveBook warns you about formula cells that have no saved value. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Your own equations, saved for reuse.** Save, copy, and delete your own equations while setting up a nonlinear fit, and add constraints that relate one parameter to another. See [Curve fitting](https://curvebook.org/manual/latest/fitting.html).
- **Faster figure layout.** Nudge objects with the arrow keys, duplicate them with `Alt`+drag, copy a graph's style and paste it onto another graph, and space layout panels evenly. See [Graphs and export](https://curvebook.org/manual/latest/graphs.html).
- **Redesigned keyboard shortcut settings.** Search, filter, and change shortcuts in one list. See [Settings](https://curvebook.org/manual/latest/settings.html).

## Improvements

- **More analysis options in the dialogs.** Survival, factorial ANOVA, principal component, and clustering dialogs now offer settings that previously needed a script. See [Analyses](https://curvebook.org/manual/latest/analyses.html).
- **More detail kept from `.prism` files and `.pzfx` files.** Imports keep analysis notes, layouts, number formats, underlined and coloured text, and info-sheet alerts. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Paste onto graphs from the menu.** **Edit › Paste** places a copied picture or result table on the open graph or layout instead of in the data table. See [Using the app](https://curvebook.org/manual/latest/using-the-app.html).

## Fixes

- **Keyboard and dialogs.** Moving through the Command Palette with `Tab` no longer skips items, and typing in the shortcut search box no longer changes a shortcut.

## Known issues

- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
