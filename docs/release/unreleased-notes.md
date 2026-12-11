# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## Action needed

*(None yet since `v0.1.0-beta.3`.)*

## Highlights

- **Word (`.docx`) and PowerPoint (`.pptx`) export.** You can now export publication figures, tables, and layouts directly to `.docx` and `.pptx` files offline without external office software or converters. (#263)
- **Unified publication figure styling and 4-group Apply Graph Style.** New figures now share a consistent publication visual design across axes, typography, legends, and geometry, and **Apply Graph Style** lets you copy Typography, Palette & Fills, Geometry & Strokes, and Axes & Grid independently across graphs while preserving existing projects unchanged. (#320)
- **Upgraded local MCP server for AI assistants.** You can now use built-in guided workflow prompts, inspect rendered figures via `graph://` image resources, receive structured tool outputs and live progress/log updates, and get argument completions when driving CurveBook from MCP clients. (#262)
- **Interactive graph annotation editing.** You can now move, resize, and edit text inline directly on graph annotations on the canvas instead of configuring every adjustment through a dialog. (#239)
- **Exact *p*-values by default, with opt-in significance stars.** Analyses and comparison brackets now foreground exact *p*-values rather than assuming a default *p* < 0.05 cutoff, while letting you opt in to significance stars when desired. (#237)
- **Actionable error messages and one-click copy.** Error diagnostics across the desktop app and command-line tool now explain concrete next steps, and status-bar, import-preview, and inline modal alerts include a one-click **Copy** button.

## Improvements

- **Consistent figure typography and full Unicode PDF exports.** Every release now bundles **Liberation Sans 2.1.5** (SIL Open Font License 1.1; Regular, Bold, Italic, and Bold Italic) as the default figure export font with embedded Unicode Type0 PDF fonts, so Greek letters, mathematical symbols, and publication figures render identically across macOS, Windows, Linux, and FreeBSD while leaving native interface fonts unchanged. Re-exporting an older project produces a one-time change from host-dependent figure fonts to Liberation Sans. (#317)
- **Signed standalone Windows `.msi` installers.** Standalone Windows `x64` and `arm64` `.msi` installers (and bundled executables) are now Authenticode-signed with RFC 3161 timestamps, alongside the Microsoft Store package. (#290, #300)
- **Simpler Linux installs without FUSE.** Linux releases now ship as self-contained `.tar.gz` archives (`x86_64` and `aarch64`) with both `curvebook` and `curvebook-cli` plus zero-root `install.sh` and `uninstall.sh` scripts, removing the FUSE v2 (`libfuse2`) dependency required by older AppImages. (#304)
- **Calmer analysis and export dialogs.** Parameter and export modals now use progressive disclosure to keep common choices front and center while tucking advanced options into expandable sections. (#299)
- **Exact Welch *t*-test power calculations.** Sample-size and statistical power calculations for unequal-variance Welch *t*-tests now use the exact Jan & Shieh (2011) method rather than an approximation. (#279)
- **Stronger workspace isolation and resource safeguards.** Headless CLI and MCP `--workdir` sessions harden symlink containment and external-link authorization, local control tokens enforce tighter OS permissions, and parsers, archives, formula evaluation, and solvers enforce strict memory and work budgets with responsive cancellation. (#265, #272, #276)
- **Cleaner desktop toolbar layout and faster large-project recalculation.** Top-bar anchor buttons use consistent, clearly labelled cells, and dependency-graph updates scale linearly for large multi-sheet projects. (#280)
- **Faster saving, recalculation, rendering, and matrix math.** Project saves, live dependency updates, figure rasterization, text/vector export, the UI frame loop, and QR/SVD linear-algebra routines run faster with lower memory churn. (#241)
- **Crisper default graph outlines and whiskers.** Bars, boxes, symbols, and whiskers now use black outlines by default across graph styles for clean publication contrast.
- **Consistent Project Navigator alignment.** The Family header and rows align cleanly with the rest of the Navigator sections.
- **Hardened archive I/O.** Project and external ZIP archives now use a dedicated streaming ZIP reader and writer. (#247)

## Fixes

- **Windows desktop startup and graphics fallback.** Windows desktop launches now default to DirectX 12 to avoid Intel Vulkan driver crashes, select a compatible graphics adapter more reliably, and report clearer runtime diagnostics when GPU initialization fails. (#278, #284)
- **Model comparison nesting checks, `.xlsx` formula caches, and save state.** Extra sum-of-squares *F*-tests and likelihood-ratio tests now verify model nesting explicitly, `.xlsx` imports warn on empty numeric formula caches alongside propagated archive loader warnings, and failed atomic batches preserve unsaved-changes state accurately. (#280)
- **macOS Home toolbar group.** The Home toolbar group now displays consistently in the macOS top chrome. (#244)

## Known issues

- **Draft translations:** Interface translations other than English, Spanish, and Danish carry a `[Draft]` label in **View › Set UI Locale** until native-speaker scientific review is complete. Workaround: switch back to English, Spanish, or Danish if a label looks unclear. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
