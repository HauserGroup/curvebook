# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## Action needed

*(None yet since `v0.1.0-beta.3`.)*

## Highlights

- **Interactive graph annotation editing.** You can now move, resize, and edit text inline directly on graph annotations on the canvas instead of configuring every adjustment through a dialog. (#239)
- **Exact *p*-values by default, with opt-in significance stars.** Analyses and comparison brackets now foreground exact *p*-values rather than assuming a default *p* < 0.05 cutoff, while letting you opt in to significance stars when desired. (#237)
- **Actionable error messages and one-click copy.** Error diagnostics across the desktop app and command-line tool now explain concrete next steps, and status-bar, import-preview, and inline modal alerts include a one-click **Copy** button.

## Improvements

- **Faster saving, recalculation, rendering, and matrix math.** Project saves, live dependency updates, figure rasterization, text/vector export, the UI frame loop, and QR/SVD linear-algebra routines run faster with lower memory churn. (#241)
- **Crisper default graph outlines and whiskers.** Bars, boxes, symbols, and whiskers now use black outlines by default across graph styles for clean publication contrast.
- **Consistent Project Navigator alignment.** The Family header and rows align cleanly with the rest of the Navigator sections.
- **Hardened archive I/O.** Project and external ZIP archives now use a dedicated streaming ZIP reader and writer. (#247)

## Fixes

- **macOS Home toolbar group.** The Home toolbar group now displays consistently in the macOS top chrome. (#244)

## Known issues

- **Unsigned Windows Beta `.msi` installers:** The standalone Windows `x64` and `arm64` `.msi` installers ship unsigned during Beta, so Microsoft Defender SmartScreen shows an unknown-publisher warning (and Windows 11 Smart App Control blocks unsigned installers in enforcement mode). Workaround: install from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), or verify `SHA256SUMS.txt` and the GitHub build attestation and select **More info → Run anyway** in SmartScreen. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **Draft translations:** Interface translations other than English, Spanish, and Danish carry a `[Draft]` label in **View › Set UI Locale** until native-speaker scientific review is complete. Workaround: switch back to English, Spanish, or Danish if a label looks unclear. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
