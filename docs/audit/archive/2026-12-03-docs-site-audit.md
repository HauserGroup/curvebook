# CurveBook website documentation audit — 2026-12-03

**Status** — Closed (all 20 items fixed on `swarm-docs-audit-54da1a90` @ `540e1660`, merged in `51b3a2f0`; see [`README.md`](../README.md)). `20` fixed (`DOC-001`–`DOC-020`), `0` partial, `0` open. The site-search appendix is superseded by [`2026-12-03-site-search-plan.md`](2026-12-03-site-search-plan.md). *(Prior status at `b587486`: 1 partial (`DOC-002`), 19 open; original 2026-12-03 status: Open.)*

**Baseline** — `main` at `ee6003f`. The live site at <https://curvebook.org/> was deployed from that same commit by the Pages workflow run at 2026-12-03 15:15 UTC. The latest release is `v0.1.0-beta.1` (`9b69691`, 2026-11-30).

**Questions asked** — Is the website documentation current and easy to reach? Is it meaningfully organised? Does it follow [`documentation-design.md`](../../documentation-design.md) and the audience-tier rules in [`release/github-pages.md`](../../release/github-pages.md)?

**Method**
- Ran `cargo xtask docs-site --build-manual target/docs-manual --check`. It exited 0 and built 51 pages.
- Checked the live site with `curl` and the in-app browser at desktop and mobile (375 px) widths.
- Two reviewers read every published page against rules P1–P11, W1–W12 and T1–T11, and spot-checked the pages against the code.
- I re-verified findings DOC-001 to DOC-007 against the source myself. The other findings carry the reviewers' file:line evidence and were not all re-checked.

**Priorities**
- **P1:** wrong or misleading for readers.
- **P2:** a clear guideline breach or a notable gap.
- **P3:** polish.

## Summary

- **Current?** The deployment is current, but the content describes `main`, not the release people download. Several facts are stale, and the statistics added under `R26` are undocumented.
- **Easy to reach?** Yes. Every page loads, internal Markdown returns 404, the sitemap and A–Z index exist, and mobile pages don't scroll sideways. There is no search, which is a deliberate zero-JS choice. That hurts most on `analyses.html`.
- **Meaningfully organised?** Mostly. The top-level structure (Getting started → Example workflows → Reference → Automation → Support) maps onto the Diátaxis page types. The weak spots are `analyses.md` (internal ordering, one huge page), `qol.md` (a mixed page with a misleading name) and the glossary (lags the app's vocabulary).
- **Follows the guidelines?** All automated rules pass. The breaches sit where no gate looks:
  - page types that don't match their banners;
  - Tier 1/Tier 2 assignment;
  - interface labels outside bold menu paths;
  - labels in the HTML landing pages;
  - Rust type names in prose.

## What passes

- `docs-site --check` passes: audience tiers, no roadmap IDs or `.rs` references, Tier 1 readability ceilings, links and fragments.
- **Live site:** deployed from `ee6003f`. `/ROADMAP.md` and `/reference/concepts.md` return 404 as intended. Canonical links point at `/manual/latest/`.
- **The tutorial "Your first curve fit"** ([`desktop-gui.md`](../../reference/desktop-gui.md)) meets T1–T10. Its cited test pastes the exact page dataset, excludes the 98.5 value and exports the figure.
- **Cited tests exist:** every `WorkflowRun` test cited by a page (26 distinct tests in `crates/ui-egui/tests/human_wf_suite/`) exists and starts from `WorkflowRun::start`.
- **Menu paths:** every bold **Menu › Item** path in `docs/reference/` matches the live menu bar (`manual_menu_paths`).
- **Automation docs:** [`automation/mcp.md`](../../reference/automation/mcp.md) and [`automation/control-and-batch.md`](../../reference/automation/control-and-batch.md) match the code on tool names, toolsets, batch and size limits, protocol revisions, prompts and control methods.
- **W10:** no competitor names in the manual (lowercase `.pzfx`/`.prism` only). The homepage exception is covered in DOC-014.

## Findings

### DOC-001 · P1 · [FIXED] · The manual describes `main`, not the release people download

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

Both `/manual/latest/` and the "Published snapshot" `/manual/v0.1/` are byte-identical development builds of `main`. They are 130 commits past `v0.1.0-beta.1`, and every page carries the banner "Development build · main @ ee6003f60a · … May describe features that are not in a release yet". Beta users have no manual that matches the build they installed. The manual versions page also calls v0.1 a published snapshot, which is misleading.

**Fix:** build `/manual/v0.1/` from the release tag and keep `/manual/latest/` for `main`, or make `latest` follow the newest release and publish `main` under a clearly marked development path. Evidence: [`.github/workflows/pages.yml`](../../../.github/workflows/pages.yml) builds from the pushed commit only.

### DOC-002 · P1 · [FIXED] · The project schema version is given as 9, but the code says 10

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`; prior note: Partially fixed. `files.md` was updated to v10 in `7bf2fd5` and v11 in `6f4f857`. `concepts.md:19` and `troubleshooting.md:254` still say `9` while the code is now at schema version `11`.)

- [`files.md:67`](../../reference/files.md#L67): "Current version… | 9" and "Newer versions (`> 9`) are rejected". Also "compact schema-v9 JSON" at [`files.md:27`](../../reference/files.md#L27).
- [`concepts.md:19`](../../reference/concepts.md#L19): "Document schema version | 9".
- [`troubleshooting.md:254`](../../reference/troubleshooting.md#L254): "supports project archives up to schema version 9".
- Code: `CURRENT_SCHEMA_VERSION: u32 = 10` at [`crates/doc/src/error.rs:70`](../../../crates/doc/src/error.rs#L70), landed in `ec77630`.

### DOC-003 · P1 · [FIXED] · The dose-response workflow contradicts itself on ROUT and profile-likelihood intervals

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

[`dose-response-curve-ec50.md:67`](../../reference/workflows/dose-response-curve-ec50.md#L67) says profile-likelihood intervals "are not available together with ROUT". Lines [193](../../reference/workflows/dose-response-curve-ec50.md#L193) and [199](../../reference/workflows/dose-response-curve-ec50.md#L199) then tell the reader to inspect and report the profile-likelihood 95% CI from `fit-4pl-rout`.

### DOC-004 · P1 · [FIXED] · `fitting.md` shows a fit method value that the engine rejects

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

The [`fitting.md:57`](../../reference/fitting.md#L57) heading reads `method: "rout_outlier_elimination"`, and line 55 repeats that name. As a plain string the engine accepts only `"rout"` or the object form ([`crates/engine/src/cmd/analysis.rs:274`](https://github.com/HauserGroup/curvebook/blob/ee6003f/crates/engine/src/cmd/analysis.rs#L274)).

### DOC-005 · P1 · [FIXED] · Recently added statistics are missing from the manual

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

These were added under `R26` (`31ccb4e`, `bf2369c`, `bfb0690`, `b60e9e8`, `def45f8`) and are visible in the GUI, but [`analyses.md`](../../reference/analyses.md) doesn't mention them:

- **Negative Binomial (NB2) GLM.** Line 424 still says GLMs come "from three families".
- **AR(1) REML covariance.** Line 218 lists only `compound_symmetry` and `unstructured`.
- **Brunner–Munzel test.**
- **Restricted mean survival time (RMST)** in Kaplan–Meier.
- **Newcombe ROC AUC interval.** Line 410 lists only `de_long` and `hanley_mc_neil`.

The glossary REML entry ([`glossary.md:69`](../../reference/glossary.md#L69)) has the same gap.

### DOC-006 · P1 · [FIXED] · The `.pzfx` landing page uses export menu labels that no longer exist

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

[`open-pzfx-files.html:141`](../../open-pzfx-files.html#L141) says **File › Export › CSV Table…** and **Export All Data Tables…**. The app shows **Data Table (CSV)** and **All Data Tables (CSV)** (`crates/ui-egui/src/menus/menu_bar.rs`, `catalog.tsv`). This contradicts [`convert-pzfx-files-to-csv.md:62`](../../reference/workflows/convert-pzfx-files-to-csv.md#L62). `manual_menu_paths` does not scan HTML pages.

### DOC-007 · P1 · [FIXED] · `files.md` still describes web storage after the web build was retired

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

[`files.md:83`](../../reference/files.md#L83) mentions a "64 MiB JSON cap in web storage". The browser build was retired in `bceb57b`.

### DOC-008 · P2 · [FIXED] · `analyses.md` is hard to navigate and ordered like the code

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- **Size:** the page is about 16,000 words in one file. Rendered on a 375 px phone, `analyses.html` is about 113,000 px tall.
- **Contents list:** it has 33 H2 sections, and the generated "On this page" list is flat and collapsed.
- **Order:** sections follow the internal analysis list, not the **Analyze** dialog or table type. For example, Simple logistic regression (:610) is far from the GLM section (:422), Levene (:657) comes after spline fitting, and MANOVA (:837) after frequency distribution.
- **Rule:** this conflicts with P4 ("organised like the product").

**Fix:** split the page into one page per analysis, or per Analyze group, with a grouped landing page. This also helps search engines and any future site search.

### DOC-009 · P2 · [FIXED] · `qol.md` is a mixed page with a misleading name

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- The title "Calculators and everyday tools" promises calculators, but the page's own note says standalone calculators "are outside the scope of the Beta release" ([`qol.md:63`](https://github.com/HauserGroup/curvebook/blob/ee6003f/docs/reference/qol.md#L63)).
- It reads like release notes ("now also accept…", "This release also adds", :51).
- It names an "**Import / Reshape**" dialog that doesn't exist (:30). The app calls it **Plate Map Editor**.
- Most of its content repeats `tables.md`, `graphs.md`, `analyses.md` and `using-the-app.md`. The file name and `#active-qol` anchor mean nothing to readers.

**Fix:** fold its content into the owning pages and retire the page, keeping redirect-free anchors where possible.

### DOC-010 · P2 · [FIXED] · Page types don't match their banners (P1/P2)

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- **[`mcp-for-beginners.md`](../../mcp-for-beginners.md):** labelled a tutorial but really a setup how-to.
  - It fails T1 (no duration), T3 (three setup routes plus per-client configs), T5, T6, T9 and T10.
  - Line 31 promises manual setup for VS Code, but no page has VS Code instructions.
  - Lines 23 and 27 present an AI-assistant prompt as a reliable setup path, which can't be tested.
- **[`concepts.md`](../../reference/concepts.md):** labelled "explanation", but it calls itself "This technical reference" and is mostly limit tables (:15–29, :99–103).
- **[`privacy-security.md`](../../reference/privacy-security.md):** labelled "explanation", but it contains a numbered how-to, "Verifying downloads step by step" (:54–118). That duplicates [`get-started.md:74`](../../reference/get-started.md#L74).
- **The six HTML pages:** `index`, `faq`, `open-pzfx-files`, `linux`, `privacy` and `pzfx-format-specification` leave the page type out of their banners. The gate checks only the tier, so it doesn't catch this.

### DOC-011 · P2 · [FIXED] · Tier assignment is inconsistent

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- All five workflow pages and `troubleshooting.md` are labelled Tier 2, which exempts them from the readability gate. Yet Tier 1 pages present them to scientists as worked examples.
- The tier table in [`github-pages.md`](../../release/github-pages.md#audience-tiers-scientist-guides-vs-technical-references) doesn't list the workflow pages at all.
- The workflow pages mix how-to steps with 80–130-line JSON batch manifests, command IDs and export catalogue tables.

**Fix:** decide whether workflows are Tier 1 how-tos and move the JSON into the automation reference, or document why they are Tier 2. Then list them in the tier table.

### DOC-012 · P2 · [FIXED] · Interface labels drift where no gate checks them (P9/W5)

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- [`one-way-anova-tukey-export.md:53,64,66`](../../reference/workflows/one-way-anova-tukey-export.md#L53) gives post-hoc names such as "Tukey HSD (all-pairwise equal variance)". The app shows **Tukey HSD**, **Dunnett** and **Dunn** (`catalog.tsv` `stat_params.post_hoc.*`).
- The Analyze entries in the [`using-the-app.md:115`](../../reference/using-the-app.md#L115) capability map are shortened. For example, **Transform** stands in for **Transform Math (Log / Exp / Scale / Lineweaver–Burk)**, and **Normalize** for **Normalize (0% - 100%)**.
- [`concepts.md:40`](../../reference/concepts.md#L40) calls the navigator section "**Analyses**"; the app label is **Results**.
- `qol.md:30` names an **Import / Reshape** dialog (see DOC-009).
- [`kaplan-meier-survival-log-rank.md:69`](../../reference/workflows/kaplan-meier-survival-log-rank.md#L69) says "Major tick interval"; the app says **Major Tick Interval**. `make-a-publication-figure.md:63` says "TIFF"; the app offers **TIFF (Deflate/LZW/None)**.
- See also DOC-006 (HTML landing page).

**Fix:** extend `manual_menu_paths`, or a sibling test, to cover the HTML landing pages, Analyze-dialog entries and dialog option labels. Every miss found in this audit was outside its current scope.

### DOC-013 · P2 · [FIXED] · Internal names appear in reader-facing prose (W4)

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- [`analyses.md:95,117,214`](../../reference/analyses.md#L95): "a typed `AnalysisKind` object".
- [`troubleshooting.md:88`](../../reference/troubleshooting.md#L88): `KeepTypographyPt` (a Rust enum variant). Line 101: the `wgpu` / `wgpu/angle` crate features.
- [`privacy-security.md:15,122,131`](../../reference/privacy-security.md#L15) and [`settings.md:57`](../../reference/settings.md#L57): `cargo xtask …` commands.
- [`tables.md:36–45`](../../reference/tables.md#L36): subcolumn modes shown as enum names (`RawReplicates(n)`, `MeanSdN`) rather than UI labels.
- `using-the-app.md:4,12,39`: HTML comments with test names ship in the page source.

### DOC-014 · P2 · [FIXED] · The competitor-naming policies disagree with each other

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

[`index.html:115,118,236`](../../index.html#L115) names a competitor product and quotes a "$720 per year" price:

- `brands.rs:37–40` allowlists all four phrases, so the gate passes.
- [`clean-room.md:22`](../../clean-room.md#L22) sanctions only the migration heading and the footer disclaimer, not the price sentence.
- W10 in `documentation-design.md` lists no exception.
- The price is dated (27 November 2026) and will go stale.

**Fix:** align `clean-room.md`, W10 and `brands.rs`, and decide how the price will be kept current or remove it.

### DOC-015 · P2 · [FIXED] · `settings.md` contradicts itself on languages

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

[`settings.md:57`](../../reference/settings.md#L57) says "Every supported BCP-47 locale" and includes `ar`/`he`, and line 15 gives `"ar"` as an example. Line 74 says the picker shows only LTR/CJK locales and RTL tags fall back to `en`, which matches `BETA_ACTIVE_LOCALES`. Calling locale groups "Tier-1 scientific" and "Tier-2 European" also clashes with the documentation tier names.

### DOC-016 · P2 · [FIXED] · `tables.md` doesn't cover changing a table's subcolumn mode

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

Changing the subcolumn mode after a table is created (`R10.53`: **Convert Table Format** and the Table Inspector) is not documented.

### DOC-017 · P2 · [FIXED] · The glossary lags the app's vocabulary

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

Core workspace terms used across pages are not defined: sheet family / Family Strip, Info sheet, Results sheet, origin badge, Calculated Variable, template, frozen sheet and Split Workspace. "Archetype" is defined, but the app says **Table Type** / **Table Format**. Statistical entries lag too (DOC-005). Until this is fixed, the glossary can't serve as the canonical term list that W5 relies on.

### DOC-018 · P2 · [FIXED] · Troubleshooting entries break the Symptom → Cause → Fix pattern

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

- The Gatekeeper fix ([`troubleshooting.md:17–20`](../../reference/troubleshooting.md#L17)), "verify checksum, move to /Applications", doesn't get past the warning (P8).
- "Structured error codes" (:221–255) and "Known issues" (:259–269) are reference catalogues inside a how-to page (P2).
- The heading "Errors after the client connects" (:177) is not a symptom (P6). Fix step 6 (:175, Rust toolchain version) has nothing to do with MCP connections.
- Line 41 promises a signed Microsoft Store MSIX "after Beta", but [`releasing.md:9`](../../release/releasing.md#L9) lists MSIX as deferred.

### DOC-019 · P2 · [FIXED] · `get-started.md` links to the tutorial under its old description

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

[`get-started.md:70,127`](../../reference/get-started.md#L70) calls `desktop-gui.md` "the desktop app overview". It is now the tutorial "Your first curve fit".

### DOC-020 · P3 · [FIXED] · Polish

**Status:** Fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`).

| Page | Issue | Rule |
|---|---|---|
| `open-pzfx-files.html:88,94,116`, `faq.html:146` | "All 8 table types" hard-codes a count | W8 |
| `using-the-app.md:18` | "Eight top-level menus" | W8 |
| `troubleshooting.md:263` | Hard-coded list of draft locales | W8 |
| `open-pzfx-files.html` | About 950 words, near or over the Tier 1 ceiling of 900; advocacy section (:122–129) on a task page | Tier 1, P2 |
| `index.html:223` | Download button uses `releases/latest`. It works today because beta.1 is marked Latest, but `github-pages.md` says not to rely on it | github-pages |
| `index.html:200–217` | `v0.1.0-beta.1` asset URLs are hand-written, and no gate keeps them in sync | maintenance |
| `workflows/*.md:3` | Banners cite an `extending.md` "Writing a tutorial" section that no longer exists | links |
| `workflows/*.md` | "Seeded dataset" / "clean-room synthetic" wording is test-fixture jargon; `experiment.pzfx` and `study.prism` can't be downloaded (`convert…:16,35`) | W1 |
| `kaplan-meier…:53`, `one-way-anova…:41` | No verified-path comment above step 2 | T10 |
| `desktop-gui.md:113` | Detour "To switch or clear the curve later…" | T3 |
| `get-started.md:63–68, 98–121` | Mini quick-start and full citation block on an install page; the citation duplicates `index.html` | P2 |
| `automation/cli.md` | Usage line `info <file> [--json]` omits `--list-sheets` | currency |
| `automation/mcp.md:7`, `analyses.md:11` | Link text doesn't match the target page's title | W11 |
| `analyses.md` | Sidebar title "Statistical analyses reference" differs from the H1 "Statistical analyses and transforms reference" | consistency |
| `analyses.md:133`, `fitting.md:48,59,80` | Explanation or advice inside reference pages | P4 |
| `pzfx-format-specification.html` | Informal H1 "The closest thing we have to an actual specification" | P4 |
| `privacy-security.md:33` | Says the control socket binds to `127.0.0.1`; `privacy.html` and the code allow `::1` too | consistency |
| `settings.md` | `workspace_layout` described as a key in a file that follows `preferences.schema.json`, but the schema has no such key | currency |
| `files.md:105,129` | Corpus details repeat the format specification without linking to it | P2 |
| `linux.html:26` | Points to `get-started.md` as the "full packaging/CLI reference" | links |

## Suggested order of work

1. Fix the wrong facts: DOC-002, DOC-003, DOC-004, DOC-006, DOC-007.
2. Document the new statistics and subcolumn-mode editing: DOC-005, DOC-016, and the glossary part of DOC-017.
3. Publish a manual that matches the release: DOC-001.
4. Fix label drift and widen the label test: DOC-012.
5. Restructure: split `analyses.md` (DOC-008), retire `qol.md` (DOC-009), correct page types and tiers (DOC-010, DOC-011).
6. Align the competitor-naming policies: DOC-014.
7. Work through the P2 remainder and the P3 polish table.

## Appendix: site search (discussion, not decided) [SUPERSEDED]

> **Superseded:** This early options discussion was superseded on 2026-12-03 by [`2026-12-03-site-search-plan.md`](2026-12-03-site-search-plan.md) (`search.curvebook.org` Worker + in-memory MiniSearch index, tracked as `R12.17`–`R12.19`). Kept below for historical context.

The site has no search because it has no JavaScript and no forms by design. These are enforced by `STRICT_CSP` in `xtask/src/docs_site/template.rs`, the forbidden-element check at `xtask/src/docs_site/verify.rs:238`, and the "zero scripts" rule in `github-pages.md`. The privacy policy (`privacy.html:128`) also promises "no JavaScript, cookies, forms".

Options considered:

| Option | Search quality | Pages stay script-free | Privacy policy change | New infrastructure |
|---|---|---|---|---|
| **A. Better navigation:** a header "Search" link to the existing A–Z index with a `Cmd/Ctrl+F` hint, a CSS-only checkbox filter by entry kind, and splitting `analyses.md` | Browsing only | Yes | No | No |
| **B. Self-hosted browser script** filtering a heading index | Headings only | No | Yes (scripts) | No |
| **C. Cloudflare Worker at `/search`** answering a plain HTML form with a server-rendered results page | Full text, ranked | Yes (one form allowed) | Yes (adds Cloudflare) | Yes |
| D. Form to an outside search engine | Depends on crawl | Yes | Yes (third party sees queries) | No |
| E. Own search server | Full text | Yes | Yes | Yes (server to run) |

Hosting facts checked: Cloudflare runs DNS only for `curvebook.org` (nameservers `ashley`/`glen.ns.cloudflare.com`, proxy off). GitHub Pages serves the site (`server: GitHub.com`, GitHub Pages IP addresses). Option C therefore doesn't need a host move: turn on the Cloudflare proxy and route only `/search*` to a Worker.

**Current recommendation:** do option A in any case, since it overlaps DOC-008. If a real search box is wanted, option C is preferred over B because the pages stay script-free.

**Outline of option C:**
1. **Spike.** Worker language (Rust/WebAssembly in a separate `site/search-worker/` workspace, sharing one tokenizer with the index builder), index size against Worker limits, and deploying without Node.
2. **Proxy on, no search.**
   - Update the privacy wording first.
   - Turn off every Cloudflare feature that injects scripts or cookies: Email Address Obfuscation, Rocket Loader, Web Analytics/RUM, Bot Fight Mode, Zaraz and Always Online. Keep Worker logs off.
   - Verify that pages carry no `<script` and set no cookies, and that the GitHub Pages certificate still renews.
3. **Build the index and Worker** on `*.workers.dev`, with tests: tokenizer, BM25, hostile-query `proptest`, and fixed test queries.
4. **Launch.** Allow exactly one form (`action="/search" method="get"`) via `form-action 'self'` and a narrowed `verify.rs` rule. Add `Disallow: /search` to `robots.txt`. Deploy the Worker in `pages.yml` after Pages with a scoped API token, allowlisted in `telemetry.rs`.
5. **Rollback.** Remove the Worker route or turn the proxy off.

**Privacy policy impact of option C:** one paragraph in `privacy.html` ("GitHub Pages (this website)"), the footer line on every page, and the website line in `privacy-security.md`. Those edits would name Cloudflare as a second host that sees requests and IP addresses, state that search words are not stored, and replace "no forms" with "one search form". Nothing about the app changes.

**Open questions:**
- Who holds Cloudflare access?
- Is naming Cloudflare in the privacy policy acceptable, including any university rules on web processors?
- Is WebAssembly acceptable again in a separate site workspace after `bceb57b` (#152)?
- Is there maintainer approval for the small `xtask` change (emitting `sections.json`) under AGENTS rule 8?
