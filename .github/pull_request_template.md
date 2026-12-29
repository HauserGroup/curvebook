## Roadmap item or issue

<!-- Planned work: R<m>.<n> from docs/ROADMAP.md; the PR title is plain English ending in (R<m>.<n>).
     Reported bug outside planned work: write "Fixes #<N>" here and as a commit-message trailer, and leave the issue number out of the title. -->

## What changed

<!-- What the user gains (or what the user saw + root cause for bugs), what changed, why the diff is no wider, and any departure from an AGENTS.md SHOULD default with its reason. -->

## Verified

<!-- Exact commands, statistical/oracle dataset checks, and interactive UI/CLI/MCP checks run after your final edit. -->

## Usability

<!-- Required when this PR adds or changes a dialog, menu, analysis flow, shortcut, or user-facing message (docs/interface-design.md §9.1 & §11.2): which of U1–U13 and I-rules (including I9 accessibility checks) it affects, how it meets them, and any Cognitive Dimensions or walkthrough risk. Otherwise write "Not applicable". -->

## Not verified

<!-- State explicitly what was skipped, requires another OS, waits on downstream tasks, or fails pre-existing on `main` (link the failing `main` run instead of touching it). Write "None" if everything applicable ran cleanly. -->

## Checklist

- [ ] Issue fixes only: a regression test named `issue_<N>_*` was proven to fail without the fix (red-first before implementing, or verified once with the fix temporarily reverted if written/rewritten afterwards; a `D1` oracle with a cited reference for numerical results) and passes after it, with no existing oracle tolerance or reference value loosened without a reason under **Not verified**.
- [ ] `cargo xtask ci quick` passes locally. The Workspace CI gate runs the full default suite on GitHub.
- [ ] No panics in shipped code: no `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!` or `unimplemented!` outside tests, and no unchecked indexing on files, parameters, or messages. Errors return typed `Result` values ([AGENTS.md](../AGENTS.md)).
- [ ] Clean-room & neutral wording: nothing copied from proprietary commercial statistical/graphing applications or `GPL`/`AGPL`/`LGPL` codebases, and no competitor or placeholder suite brand names; lowercase `.pzfx files` and `.prism files` naming is specifically allowed and preferred where appropriate ([AGENTS.md](../AGENTS.md)).
- [ ] Every new asset has a row in `ASSETS.md` (and `ATTRIBUTION.md` when third-party), with zero `.ttf`/`.otf`/`.woff`/`.woff2` font files added.
- [ ] Any generated artefacts modified (`ui_catalog.rs`, `commands.md`, `schemas/*.schema.json`) were regenerated cleanly and `docs/ROADMAP.md` / `docs/STATUS.md` reflect the change accurately.
- [ ] User docs & defaults (when user-facing behavior, options, or defaults change): updated `docs/reference/` (and `docs/privacy.html` / `skills/curvebook/SKILL.md` where applicable), documented parameter defaults in code schemas/registries (plus `ALL_STATISTICAL_DEFAULT_RATIONALES` and `docs/reference/defaults.md` for `SP4.1` statistical or figure defaults), and added a `docs/release/unreleased-notes.md` entry (under **Action needed** when defaults change).
- [ ] Simplification delta: report the `tokei` delta for affected crates and what got simpler.
