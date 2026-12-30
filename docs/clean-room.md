# Clean-Room, Branding & Reference Policy

This document holds the full clean-room, naming, upstream source-reuse, and reference-material rules summarized in [`AGENTS.md`](../AGENTS.md) §1. Enforced by `cargo xtask cleanroom`, `cargo xtask brands`, and `cargo xtask assets`.

---

## Independent Implementation & Copyleft Prohibition

1. **Independent implementation and original design.** Never copy, translate, decompile, disassemble, or inspect the binaries, memory, or bundled assets of proprietary commercial statistical, graphing, or curve-fitting applications. Permitted design sources are publicly observable file format behaviour (such as `.pzfx` and `.prism` files read/written by `crates/format`), public scientific specifications, peer-reviewed statistical literature, and the narrowly limited local JPG references defined below. Public vendor documentation may only [identify which capabilities exist](#public-vendor-documentation); it is not a design source. Keep CurveBook's visual design original. The [Attributed VectorCraft source reuse](#attributed-vectorcraft-source-reuse) policy below governs the sole exception to independent implementation.
2. **No copyleft dependencies or translations.** Never depend on or translate code from `GPL`, `AGPL`, or `LGPL` projects—even permissive-looking ports of GPL codebases (e.g., R, GNU Scientific Library, JASP, PSPP, Veusz, LabPlot, SciDAVis).
3. **Permissively licensed icon assets.** Curated subsets of general-purpose icon sets under a permissive licence (the Phosphor icons, MIT; the Material Symbols Rounded filled glyphs, Apache-2.0, for the toolbar band) MAY be shipped as tracked SVG assets with its notice in [`ATTRIBUTION.md`](../ATTRIBUTION.md) and rows in [`ASSETS.md`](../ASSETS.md) ([`design-language.md` V8.2](design-language.md#8-iconography-and-glyphs)). Copy whole source files; never trace, redraw, or imitate icons or artwork from competitor products or vendor design systems. Scientific-concept icons stay CurveBook's own.

---

## Neutral Terminology, Brand Identity & `.pzfx` / `.prism` Naming

Write code identifiers, UI labels, comments, examples, and documentation in CurveBook's own words. Exclude other suite brands, placeholder template package names, and proprietary competitor product names from the repository except for the source notices and policy identifiers explicitly permitted below (`cargo xtask brands` and `cargo xtask cleanroom` enforce this).

- **`.prism files` and `.pzfx files` are specifically allowed over clean-room and branding principles:** the lowercase file extensions `.prism` and `.pzfx` (for example `.prism files`, `.pzfx files`, `.prism`, `*.prism`, `experiment.prism`) are explicitly permitted on every surface—including UI menus, dialogs, tooltips, documentation, tutorials, and page titles/descriptions—and **all user-facing documentation and GUI copy should prefer `".pzfx files"` and `".prism files"` naming where appropriate** rather than opaque euphemisms such as `"External Archive"` or `"XML Project"`. Do **not** avoid or rewrite `.prism files` out of clean-room or branding caution.
- **Boundaries that still apply:** bare or capitalised competitor product names, capitalised extension spellings, vendor documentation prose or screenshots, and vendor-generated `.prism`/`.pzfx`/`.pzf` sample files remain strictly forbidden (`cargo xtask brands` and `cargo xtask cleanroom`); command and XML identifiers using that token stay strictly limited to file format parser/exporter boundaries. The local archive identifier in [Limited local JPG reference policy](#limited-local-jpg-reference-policy) is permitted solely to define that policy's scope.
- **Single bare `.pzfx` XML root-element constant (decided 2026-11-26):** solely for `.pzfx` export interoperability, the single bare vendor XML root-element name constant (never `<`-prefixed) is permitted exclusively in `crates/format/src/pzfx/export.rs` and referenced by the `.pzfx` importer and tests without re-spelling the literal. All other tracked source files, docs, fixtures, packaged text/archives, copyright or creator notices, and `<`-prefixed root-element XML tags remain strictly forbidden everywhere (`cargo xtask brands` and `cargo xtask cleanroom` enforce both boundaries).
- **Single `.prism` minimum-application-version JSON key:** solely for `.prism` `document.json` write interoperability, the single minimum-application-version wire key constant is permitted exclusively in `export.rs` inside the `.prism` archive module of `crates/format` (`xtask/src/brands.rs` enforces that it cannot appear in any other tracked file).
- **Homepage migration section & trademark disclaimer:** solely in visible body text of `docs/index.html` (never in `<title>`, `<meta>`, HTML comments, attributes, or any other tracked file), `xtask/src/brands.rs` permits the exact migration-section heading, the single factual independent-alternative lead phrase, and the matching footer non-affiliation disclaimer.
- **Dedicated factual comparison page (`docs/compare.html`, decided 2026-12-08):** solely in `docs/compare.html` (neutral URL slug, never in any other tracked file, Rust crate, UI string, manual page, or `llms.txt`), `xtask/src/brands.rs` permits bounded nominative comparison phrases in `<title>`, `<meta name="description">`, `og:title`, `og:description`, and visible factual comparison copy, and requires the explicit non-affiliation trademark disclaimer to be present. All facts must remain objective, verifiable, dated (`Last verified: YYYY-MM-DD`), non-disparaging, and strictly clean-room (zero vendor logos, screenshots, prose, or sample files).

---

## Attributed VectorCraft Source Reuse

- Contributors may copy or adapt permissively licensed (`MIT OR Apache-2.0`) VectorCraft source code and tests — including GUI helpers, widget geometry, layout proportions, spacing/typography tokens, interactive canvas/selection/guide tools, text editing/shaping helpers, and rendering/export utilities — into CurveBook. Verify the licence of the actual source files (excluding any non-permissive code or external `craft-*` crate dependencies) and preserve required copyright, licence, and upstream notices. Record the exact upstream VectorCraft repository URL, commit revision, original file paths, and affected CurveBook files in [`ATTRIBUTION.md`](../ATTRIBUTION.md), and retain required licence text in the shipped [`NOTICE`](../NOTICE).
- The exact upstream VectorCraft GitHub repository URL is permitted solely inside [`ATTRIBUTION.md`](../ATTRIBUTION.md) and [`NOTICE`](../NOTICE) (enforced by `cargo xtask brands` and `cargo xtask cleanroom`); never place external suite org/crate names or doc-comment references in source code, UI strings, documentation, `AGENTS.md`, or this file. Keep CurveBook's own UI terminology, product identity, scientific colour palette, icons, and assets. This permission covers source code and tests only; proprietary-source restrictions, `D1` statistical-rigor requirements, workspace-wide `unsafe_code = "forbid"`, registry-only dependency allowlist ([`deny.toml`](../deny.toml)), layer boundaries (`cargo xtask layers`), zero telemetry, and asset/zero-bundled-font policies remain in force.

---

## Limited local JPG reference policy

- **Scope:** Existing, lawfully obtained JPG/JPEG reference frames beneath the gitignored local `plan/prism/` directory may be inspected to understand high-level workflows, information hierarchy, and functional organization, and to match where commands and regions are placed under the familiarity allowance below. This permission does not override access terms, licences, confidentiality obligations, or third-party rights, and does not extend to other archive contents or proprietary installations.
- **Familiarity allowance (decided 2026-12-05):** So that scientists moving from the application shown in the frames (the *reference application*) find commands and regions where they expect them, CurveBook MAY match the reference application's placement as observed in the frames:
  1. **Menus:** top-level menu names and their order, which commands each menu holds, and how separators group them.
  2. **Command grouping:** which commands share a toolbar group, the order of the groups, plain functional group captions (for example *File*, *Clipboard*, *Analysis*, *Export*), and which groups appear for each sheet kind.
  3. **Region placement:** which edge each region occupies and how regions stack (for example a project browser at the leading edge with a lineage pane below it, an inspector at the trailing edge, a status footer at the bottom, a results page strip above the results grid), and the order of controls in the footer.
  4. **Order within surfaces:** project-browser section order and creation entries, dialog tab order and section order, and the set of options a dialog offers.
  5. **Domain vocabulary:** standard statistical, curve-fitting, and graphing terms, and short generic command names.

  The allowance covers *where* things are, never *how they look*. It does not extend to anything listed under **Independent creation**.
- **Independent creation:** Implement every feature independently. CurveBook's own design governs icons and their placement within a group, colours, proportions, sizes, spacing, typography, surface and control styling, diagrams, branding, tutorial examples and sample data, and all wording beyond generic labels (tooltips, help text, explanatory sub-lines, alerts, and messages). Do not trace, extract, or reproduce screen geometry, and do not rebuild a surface control-by-control with its geometry. Matching a dialog's tabs, sections, and options under item 4 is placement, not geometry; their layout and styling follow [`design-language.md`](design-language.md) and the [GUI layout spec](implementation/gui-layout-spec.md).
- **Review checks:** A change that relies on the familiarity allowance MUST pass two review questions. *Familiarity:* would someone who knows the reference application find each common command where they would look first? *Distinctiveness:* shown side by side with the frames, could the CurveBook screen be mistaken for the reference application? The answer to the second question MUST be no; where it is yes, change the presentation, not the placement.
- **Local handling and provenance:** Keep the frames and their provenance notes gitignored and out of source commits, fixtures, generated assets, packages, and distribution. Record source URLs or archive identifiers, observation dates, and the functional requirements inferred in an honest local provenance note. Tracked design records must explain CurveBook's own requirements and design decisions in neutral terms without embedding the frames or linking into the ignored archive. A tracked record MAY say that a surface follows the familiar placement convention, but MUST NOT name the reference application.
- **Verification:** Do not infer numerical algorithms or reference answers from frames, or use them as visual matching targets, acceptance baselines, or evidence that a workflow works. The familiarity check compares placement only. Review for unintended copying may identify similarities to remove; it must not require visual similarity. Validate numerical behaviour through published scientific references and verified oracles, and validate usability through CurveBook's own requirements and tests. The existing branding, asset-provenance, licence, and human-path evidence gates remain in force.

---

## Public vendor documentation

Public vendor documentation MAY be consulted to identify which capabilities exist, and recorded as neutral facts in a gitignored local ledger. It MUST NOT be used as a source for algorithms, reference values, defaults, wording, layout or visual design. Every capability adopted from the ledger MUST have an independent scientific or user rationale and be implemented from a neutral requirement.

Keep the roles separate: whoever consults the vendor documentation writes the neutral requirement, and a different person or a fresh agent session SHOULD implement from that requirement alone.

The [limited local JPG reference policy](#limited-local-jpg-reference-policy) is separate and unchanged.

---

## Verification

Run the hygiene gates whenever editing user-facing copy, format boundaries, assets, or policy files:

```sh
cargo xtask brands
cargo xtask cleanroom
cargo xtask assets
```
