# GitHub Pages Site: Design & Publication

The site consists of 11 hand-written HTML landing pages—[`index.html`](../index.html), [`compare.html`](../compare.html), [`faq.html`](../faq.html), [`linux.html`](../linux.html), [`open-pzfx-files.html`](../open-pzfx-files.html), [`privacy.html`](../privacy.html), [`pzfx-format-specification.html`](../pzfx-format-specification.html), [`releases.html`](../releases.html), [`statistical-methods.html`](../statistical-methods.html), [`tutorials.html`](../tutorials.html), and [`verification.html`](../verification.html)—plus committed [`404.html`](../404.html), shared stylesheet [`site.css`](../site.css), attributed logo and workspace screenshots under [`images/`](../images/), and the CI-generated manual and root metadata tree (`manual/index.html` versions index, canonical `/manual/latest/`, active versioned snapshots under `manual/v<major>.<minor>/`, plus `_root/{sitemap.xml,llms.txt,llms-full.txt,agents.md,skill.md,.well-known/mcp/server-card.json}` staged to the site root — built into a gitignored build directory such as `target/docs-manual/` by `cargo run -p xtask --features docs-site -- docs-site --build-manual` under `R12.10` / `R21.4`). The [design decisions](#design-decisions) below govern content and styling; [preview and checks](#preview-and-checks) and [publishing](#publish-alongside-beta) cover verification and release publication.

## Design decisions

Scope: the 11 public GitHub Pages landing pages, [`404.html`](../404.html), fallback manual index (`manual/index.html`), shared stylesheet ([`site.css`](../site.css)), and generated static reference manual.

### Scope

This record governs the public CurveBook website and its GitHub Pages presentation: page structure, visitor-facing copy, visual styling, links, accessibility, and publication. It does not prescribe the desktop application interface, application themes, menus, dialogs, or scientific graph styles (governed separately by [`design-language.md`](../design-language.md)).

### Visual design and layout

- **Flat two-surface Flexoki/stone design:** Pages use warm stone reading surfaces (`--desktop`, `--paper`, `--surface-subtle`) over a subtle Flexoki Blue drafting-grid backdrop with `1px` hairline borders (`--border`, `--border-strong`), dark navy headings (`--title`), WCAG AA/AAA text and link contrast (`--ink`, `--muted`, `--link`, `--link-hover`), and coral (`--accent`, `--accent-hover`) reserved for primary CTAs and warning accents. Typography enforces a `66ch` reading measure on prose while letting wide tables, code blocks, figures, and card grids span the column cleanly.
- **Navigation, manual sidebar, and footer:** All landing and manual pages share a `1140px` `.site-shell` with a single-row `.site-header` (wordmark, main links, GitHub icon, and plain-`GET` search box to `search.curvebook.org`) and one compact `.site-footer` carrying the `MIT OR Apache-2.0` licence, clean-room statement, zero-telemetry and GitHub Pages IP-log notice, Privacy Policy, FAQ, and source link. The shared affiliation and licence/clean-room paragraphs live once in `xtask/src/docs_site/template.rs` (`FOOTER_AFFILIATION`, `FOOTER_TEXT`), are synced into all landing pages (`<!-- shared-footer:start -->` … `<!-- shared-footer:end -->`) and `docs/404.html` by `docs-site --sitemap`, and are drift-checked by `docs-site --check`. Manual pages pair a sticky `240px` left `.manual-sidebar` with the main reading column, collapsing cleanly on narrow viewports.
- **Homepage download and entry structure (`index.html`):** The hero pairs **Download** (with the current version tag) and **Compare** actions with a native CSS `#cite-popover` (**Cite CurveBook**), followed by the migration preview (`#switching`), `#downloads` with three platform cards—macOS (`.dmg` + Homebrew), Windows (**Microsoft Store** as primary recommendation with Certum-signed `.msi` fallback links, `#252`), and Linux (`x86_64`/`ARM64` `.tar.gz`)—a concise latest-release summary card (`#release`) linking to [`releases.html`](../releases.html), and the hairline-bordered capability grid (`#features`) with attributed `feature-*.svg` icons.
- **Zero-JS static manual and privacy sync:** Pure-CSS `.math`, `.callout-*`, and `<details class="toc">` rules render equations and callouts with zero JavaScript (`@media (forced-colors: active)` and `@media print` supported). `<meta http-equiv="refresh">` redirects are forbidden across all published pages (`docs-site --check` and `pages-stage --check`). `privacy.html` documents local storage paths, CRC-32 `v2` `ops.journal`, and GitHub Pages IP-log collection.

### Workspace sharing claim

Point users sharing studies to `.curvebook` single-file archives, `.curvebook.d/` unpacked directories, and `.cbtemplate` templates (via the **Keep it all in one file** feature card and `manual/latest/files.html#native-formats`). This is manual project-file sharing, not hosted or simultaneous live collaboration.

`ProjectDocument` in [`crates/doc/src/project.rs`](../../crates/doc/src/project.rs) stores data, info/notes, analysis results/specifications, graphs, layouts, and checkpoints; `build_archive_entries` in [`crates/format-core/src/archive/`](../../crates/format-core/src/archive) serializes the whole document, data-sheet CSV entries, and embedded image assets (see [`file-formats.md`](../file-formats.md)). Linked external CSV/TSV files keep provenance paths and are not automatically attached outside the project; recipients need CurveBook to reopen the project.

### Audience tiers (scientist guides vs. technical references)

Published pages are split into two explicit prose tiers (while internal engineering docs remain Tier 3 and unpublished), enforced by `check_guide_readability` inside `cargo run -p xtask --features docs-site -- docs-site --check`:

| Tier | Audience | Pages | Prose rules & automated gate |
|---|---|---|---|
| **Tier 1: Scientist guides** | Bench scientists, students, collaborators | `index.html`, `open-pzfx-files.html`, `tutorials.html`, `verification.html`, `linux.html`, `faq.html`, `reference/get-started.md`, `reference/desktop-gui.md`, `reference/workflows/*.md`, `mcp-for-beginners.md` | Plain language, task-first steps, no wire tags, internal JSON paths, corpus counts, or hash catalogs; summarize the practical effect and link to Tier 2. Gate fails if `avg_sentence > 21.0`, `code_per_100w > 10.0`, `rs_refs > 0`, any roadmap/QoL ID appears, or a Tier 1 HTML landing page exceeds `900` prose words. |
| **Tier 2: Technical references** | Power users, CLI/MCP authors, format developers, reviewers | `compare.html`, `pzfx-format-specification.html`, `statistical-methods.html`, `releases.html`, `privacy.html`, `reference/{files,analyses,fitting,tables,graphs,settings,troubleshooting,privacy-security,concepts,glossary,interpreting-results}.md`, `reference/analyses/*.md`, `reference/automation/*.md` (incl. `reference/automation/batch-recipes.md`), generated `registry/*` | Exhaustive exact flags, schemas, equations, corpus measurements, complete `curvebook.batch.v1` manifests, diagnostic code tables, and wire-format rules belong here. Gate reports readability metrics info-only and still blocks roadmap/QoL IDs. |
| **Tier 3: Internal engineering** | Maintainers and coding agents (unpublished) | `ROADMAP.md`, `STATUS.md`, `evidence/*.md`, `architecture.md`, `file-formats.md`, `pitfalls*.md` | Never staged to GitHub Pages; internal IDs and crate paths live here. |

Each published page carries an `<!-- Audience: Tier 1 ... -->` or `<!-- Audience: Tier 2 ... -->` comment near the top of the file (checked within the first 35 lines by `docs-site --check`), with Tier 1 banners naming the exact Tier 2 page where technical detail should go instead.

### Claims and release honesty

Do not advertise **full feature parity** as achieved or embed mutable feature, test, command, or model counts in hand-written prose ([`pitfalls.md` §2](../pitfalls.md#2-hardcoded-headline-counts-going-stale)). Live engineering status belongs in [`STATUS.md`](../STATUS.md) and [`evidence/overview.md`](../evidence/overview.md).

The clean-room statement refers to implementing CurveBook independently from published scientific references and empirical file-format observations, without inspecting proprietary binaries or copying proprietary code or assets, in accordance with [`AGENTS.md`](../../AGENTS.md) and [`clean-room.md`](../clean-room.md). Retain the explicit **License:** (`MIT OR Apache-2.0`), clean-room disclosure, zero-telemetry + GitHub Pages IP-log privacy notice, and source code link in the footer. All visual assets under [`images/`](../images/) must carry verified attribution rows in [`ASSETS.md`](../../ASSETS.md).

All user-facing documentation on the site (landing pages, FAQ, manual reference pages, guides, and tutorials) should prefer `".pzfx files"` and `".prism files"` naming where appropriate rather than opaque euphemisms such as `"External Archive"` or `"XML Project"`. Lowercase `.prism` and `.pzfx` extensions (`.prism files`, `.pzfx files`, `*.prism`) are specifically allowed over clean-room and branding principles (`AGENTS.md` §1; enforced by `cargo xtask brands`), while bare or capitalised competitor product names, vendor documentation prose/screenshots, and vendor-generated sample files remain disallowed.

### Behavior and maintenance

Use native fragment links, semantic headings, a skip link, keyboard focus on destination sections (`tabindex="-1"`), native `<details>` disclosure for long TOCs, and visible `2px solid` focus outlines (`var(--title)`). Reflow cleanly down to `320px` with zero horizontal overflow. Link to the full GitHub Releases list rather than assuming `/releases/latest` (since prereleases do not populate `/releases/latest`).

Keep the site completely buildless to serve: local HTML/CSS/PNG only, zero scripts, zero meta-refresh redirects, zero external fonts, zero analytics, one search form to `search.curvebook.org` (a plain `GET`, nothing sent until the visitor submits it), and zero background requests across `index.html`, `privacy.html`, `404.html`, and `manual/`. Preserve `Referrer-Policy: no-referrer` and the strict `Content-Security-Policy`, and keep the GitHub Pages IP-log disclosure accurate against [GitHub documentation](https://docs.github.com/en/pages/getting-started-with-github-pages/what-is-github-pages#data-collection).

## Preview and checks

Generate a local preview of the full documentation manual (into the gitignored `target/docs-site/` directory) or build the deployable Pages manual tree (`index.html`, `latest/`, and active versioned snapshots into gitignored `target/docs-manual/`), and serve either `target/docs-site/` or a staged `target/pages-site/` with a local static HTTP server (`python3 -m http.server`). No external build toolchain, scripts, or external fonts are required:

```sh
cargo run -p xtask --features docs-site -- docs-site
cargo run -p xtask --features docs-site -- docs-site --check
cargo run -p xtask --features docs-site -- docs-site --build-manual target/docs-manual --check
```

At release tagging time, refresh screenshots and `docs/404.html`, and verify the release manual and generated `_root/{sitemap.xml,llms.txt,llms-full.txt}` in `target/docs-manual/` (without committing generated HTML or SEO/LLM files under `docs/`):

```sh
cargo run -p xtask --features docs-site -- docs-site --release <version> --refresh-screenshots --check
```

### Search & AI discoverability metadata (`R12.8`, `R12.10`, `R21.4`)

- **Canonical `/manual/latest/` URLs:** `docs-site --build-manual` (and `--release <version>`) emits both the active versioned snapshot under `<manual-dir>/v<major>.<minor>/` and the unversioned canonical mirror at `<manual-dir>/latest/` inside a gitignored build directory (default `target/docs-manual/`), never committed under `docs/manual/`. Every page in `manual/latest/` carries a self-referencing `<link rel="canonical">` to `.../manual/latest/...`; versioned snapshot pages also point their canonical link to `/manual/latest/` and stay out of `sitemap.xml` so search engines and citations accumulate on stable URLs across releases. `manual/index.html` renders a non-redirecting manual versions page (self-canonical `https://curvebook.org/manual/`) linking to `latest/index.html` and each published snapshot; `README.md` and hand-written landing pages link directly to `manual/latest/`.
- **Sitemap (`sitemap.xml`):** Lists the 11 hand-written landing pages (`LANDING_PAGES` in `xtask/src/pages_site.rs`) and every generated manual page under `/manual/latest/`, and nothing else: `manual/index.html` and versioned snapshots stay out so search engines index one copy of each page. It is emitted into `<manual-dir>/_root/sitemap.xml` by `docs-site --build-manual` (and `--sitemap`, which also refreshes `docs/404.html`) and staged to `_site/sitemap.xml` by `pages-stage`.
- **Open Graph & HTML Microdata (zero `<script>`):** All 11 hand-written landing pages and generated manual pages carry Open Graph (`og:type`, `og:site_name`, `og:title`, `og:description`, `og:url`, `og:image`, `og:image:alt`) and `twitter:card="summary_large_image"` metadata pointing to the published base URL. Because the site enforces `script-src 'none'` (`default-src 'none'`), structured data uses HTML Microdata (`itemscope`, `itemtype`, `itemprop`) instead of `<script type="application/ld+json">`: `index.html` declares `schema.org/SoftwareApplication`, and `faq.html` declares both `schema.org/SoftwareApplication` (Quick Facts table) and `schema.org/FAQPage` (Question/Answer items).
- **LLM indexes (`llms.txt` and `llms-full.txt`):** `docs-site --build-manual` generates deterministic Markdown indexes into `<manual-dir>/_root/{llms.txt,llms-full.txt}` (staged to the site root by `pages-stage` and listed in `GENERATED_SITE_FILES` in `xtask/src/pages_site.rs`): `llms.txt` provides a concise structured directory of CurveBook's capabilities, platforms, formats, and canonical `/manual/latest/` links, and `llms-full.txt` bundles the full plain-text reference content (with internal doc links stripped) so AI assistants and retrieval tools can index CurveBook cleanly without scraping HTML chrome.
- **Custom domain (`CUSTOM_DOMAIN` in `pages_site.rs`):** `xtask/src/pages_site.rs` sets `CUSTOM_DOMAIN = Some("curvebook.org")` and `SITE_BASE_URL = "https://curvebook.org/"`, so `pages-stage` automatically emits `CNAME` (`curvebook.org`) and root `robots.txt` (`Sitemap: https://curvebook.org/sitemap.xml`), and `docs/404.html` resolves assets from `/`.
- **Verification & webmaster tools:** `docs-site --check` fails when generated `sitemap.xml`, `llms.txt`, or `llms-full.txt` is stale, when generated manual HTML or `GENERATED_SITE_FILES` are committed under `docs/`, when any published page contains a `<meta http-equiv="refresh">` redirect, or when a landing page lacks its exact canonical link or required Open Graph tags. Canonical links are the only absolute `<link href>` the checks accept, and only inside `SITE_BASE_URL`. With `CUSTOM_DOMAIN` active on `curvebook.org`, `pages-stage` publishes root `robots.txt` and `CNAME`, and Google Search Console / Bing Webmaster Tools can verify the domain directly via DNS `TXT` record (or an HTML file added to `COMMITTED_SITE_FILES` in `xtask/src/pages_site.rs`).

### What Pages publishes (`R12.9`)

Pages serves only the files on the publish list in `xtask/src/pages_site.rs`, not the whole `docs/` folder, so the internal Markdown kept under `docs/` (roadmap, planning, evidence, reference sources, schemas) is never served next to the site and generated manual HTML and SEO/LLM files stay out of git (`R12.10`, `R21.4`). The list combines committed files under `docs/`—landing pages (`LANDING_PAGES`), `COMMITTED_SITE_FILES` (`404.html`, `site.css`), and everything under `images/`—with the CI-generated outputs under `target/docs-manual/` (`manual/index.html`, `manual/latest/`, active versioned snapshots under `manual/v<major>.<minor>/` excluding `manifest.json`, and `GENERATED_SITE_FILES` `_root/{sitemap.xml,llms.txt,llms-full.txt}`, plus generated `CNAME` and `robots.txt` when `CUSTOM_DOMAIN` is set). `404.html` is generated with `site_base_path()`-prefixed asset and navigation URLs so it renders cleanly at any nested missing path. Markdown, symlinks, and `<meta http-equiv="refresh">` redirects are never published.

`.github/workflows/pages.yml` runs on pushes to `main` that touch `docs/`, `xtask/`, `crates/`, `apps/curvebook-cli/src/cli_catalog.rs`, `Cargo.toml`, or the workflow/setup itself (and on demand): it builds and verifies the manual HTML into `target/docs-manual`, stages only the publish list into `_site`, and deploys that folder. Its `deploy` job is the only place outside `release.yml` that may hold `pages: write` and `id-token: write` (`cargo xtask telemetry`). To build, inspect, or stage the publish list locally:

```sh
cargo run -p xtask --features docs-site -- docs-site --build-manual target/docs-manual --check
cargo xtask pages-stage --manual-dir target/docs-manual --list
cargo xtask pages-stage --manual-dir target/docs-manual --check
cargo xtask pages-stage --manual-dir target/docs-manual target/pages-site
```

(When `target/docs-manual/` is already populated by `docs-site --check` or `docs-site --build-manual`, `--manual-dir` may be omitted.) `--check` (also part of `docs-site --check`) fails when a published page contains a `<meta http-equiv="refresh">` redirect, links to a local file that is not published, or when `sitemap.xml` names one. A new top-level page or file needs an entry in the list; otherwise its links fail this check and it is not deployed. The repository stays public, so this keeps internal files off the website, not out of view.

**One-time switch from branch publishing (maintainer, admin access).** Until the source is switched, `pages.yml` runs but its `deploy` job cannot publish, so switch right after the workflow lands on `main`:

1. **Settings → Pages → Build and deployment → Source:** choose **GitHub Actions**. GitHub creates the `github-pages` environment, limited to `main`.
2. **Actions → Pages → Run workflow** on `main`, and wait for the `deploy` job.
3. Check that `/`, `/faq.html`, `/open-pzfx-files.html`, `/privacy.html`, `/sitemap.xml`, `/llms.txt`, `/llms-full.txt`, `/manual/`, and `/manual/latest/get-started.html` return `200` without redirects, and that internal files such as `/ROADMAP.md`, `/pitfalls.md`, `/reference/concepts.md`, and `/schemas/preferences.schema.json` return `404`.
4. Remove `docs/.nojekyll`, which only branch publishing reads. Search engines drop the removed URLs over the following weeks; once the site is verified in Search Console, its Removals tool can speed that up.

Relative asset and page paths (`site.css`, `images/*.png`, `privacy.html`, `manual/index.html`, `index.html`) support deployment below `/curvebook/` or at a domain root. Verify cross-page links (`index.html` ↔ `privacy.html` ↔ `manual/index.html` and generated manual internal `#fragment` links), keyboard focus, WCAG AA text contrast, `@media (forced-colors: active)`, `@media print`, zero external browser network requests, and responsive (`1280px` / `850px` / `700px` / `390px` / `320px`) layouts without horizontal overflow, then run the full gate suite:

```sh
cargo xtask screenshots --check
cargo xtask assets
cargo xtask brands
cargo xtask cleanroom
cargo xtask secrets
cargo xtask telemetry
cargo run -p xtask --features docs-site -- docs-site --check
cargo xtask pages-stage --check
cargo xtask status
git diff --check
```

## Search on search.curvebook.org

Status: live on `search.curvebook.org` (deployed 2026-12-04 in `bc4065aa`).

### Topology

- `curvebook.org` and `www` stay on GitHub Pages. In Cloudflare they are **DNS only** (grey cloud).
- `search.curvebook.org` is a custom domain of a Cloudflare Worker. Only this subdomain goes through Cloudflare.
- Published pages stay script-free. Each page gets one plain `GET` form that sends the search words to `https://search.curvebook.org/search`.
- Cloudflare sees searches only. Visitors who never search never contact it.

> **Never proxy the apex.** If `curvebook.org` or `www` is switched to proxied (orange cloud), GitHub Pages cannot renew its certificate and visitors get HTTP 526 errors. Keep both DNS only.

### Cloudflare settings checklist (maintainer)

- [x] Create an API token limited to one account, with **Workers Scripts: Edit** and nothing else.
- [x] Keep the `curvebook.org` and `www` records DNS only.
- [x] For the zone, turn off Email Address Obfuscation, Rocket Loader, Web Analytics (RUM), Bot Fight Mode, Zaraz and Always Online.
- [x] Keep Workers Logs and Logpush off.
- [x] Do **not** create a manual DNS record for `search.curvebook.org` beforehand; Cloudflare creates a managed Worker record automatically, and a pre-existing A/AAAA/CNAME record blocks Custom Domain attachment.
- [x] After the first Worker deploy (script name `curvebook-search`), open **Workers & Pages → `curvebook-search` → Settings → Domains & Routes → Add → Custom domain** and attach `search.curvebook.org`. Once verified, you may disable the default `*.workers.dev` route.
- [x] Check that `https://curvebook.org/` and `https://www.curvebook.org/` still answer `server: GitHub.com` with no `cf-ray` header, and that `https://search.curvebook.org/search?q=welch` returns HTTP 200 with `X-Robots-Tag: noindex`, `Cache-Control: no-store`, `Referrer-Policy: no-referrer`, and `Content-Security-Policy`.

### GitHub environment (maintainer)

Create an environment named `search-worker` and limit it to the `main` branch. It holds:

- the secret `CLOUDFLARE_API_TOKEN`;
- the variable `CLOUDFLARE_ACCOUNT_ID` (the 32-hex-character account ID).

### How deploy works

`.github/workflows/search-deploy.yml` deploys the `curvebook-search` Worker. It runs:

- after the Pages workflow succeeds on `main`, so search never runs ahead of its pages (and picks up any newer search-only commits on `main` without overwriting them with an older Worker);
- on pushes to `main` that touch only search code or workflows without triggering Pages;
- by hand via `workflow_dispatch` on `main`.

It reruns the tests first. If they fail, nothing is deployed and the live search stays as it was.

### Rollback

- **Keep search online (preferred):** Redeploy the previous Worker version from the Cloudflare dashboard (**Workers & Pages → `curvebook-search` → Deployments**).
- **Emergency stop:** Detach `search.curvebook.org` from the Worker. The rest of `curvebook.org` is unaffected, though submitting the search box returns a browser error until the form is also reverted.

## Target website & documentation architecture (planned Wave-2 integration)

> **Status note ([Pitfall #1](../pitfalls.md#1-documenting-a-commandspec-registry-that-did-not-exist)):** The sections above describe what is **live on `main` today** (11 committed landing pages, single-tag release snapshot caching in `.github/workflows/pages.yml`, and the deployed search worker excluding `manual/latest/registry/*.html`). The items below record the **planned target architecture** being landed across the documentation and website overhaul (Wave-1 companion branches and Wave-2 `xtask` / workflow integration); none of the unshipped files below should be linked from live pages until their generator and publish-list entries land.

- **Automation landing page (`docs/automation.html`, planned Wave-2 integration):** Add a dedicated Tier 2 landing page covering headless CLI execution, `curvebook.batch.v1` manifests, loopback live control, and local MCP automation alongside the existing 11 landing pages. Register it in `LANDING_PAGE_SPECS` / `LANDING_PAGES` (`xtask/src/pages_site.rs`), sync its footer via `<!-- shared-footer:start/end -->`, and include it in `sitemap.xml`, `llms.txt`, and site chrome once shipped. In the same pass, extend `docs-site --check` to drift-check `<!-- shared-org-meta:start/end -->` blocks (deduplicating repeated `sameAs` + `author` microdata across landing pages).
- **Release Atom feed (`releases.xml`, planned Wave-2 integration):** Emit a zero-JS RFC 4287 Atom 1.0 feed at `<manual-dir>/_root/releases.xml` from the structured release metadata that backs `releases.html`, add `releases.xml` to `GENERATED_SITE_FILES` (`xtask/src/pages_site.rs`) so `pages-stage` publishes `/releases.xml`, and advertise it via `<link rel="alternate" type="application/atom+xml" ... href="releases.xml">` across landing pages once shipped.
- **Zero-JS manual version-banner switcher (planned Wave-2 integration):** Render a pure-HTML version banner in `xtask/src/docs_site/template.rs` on `/manual/latest/` and versioned `manual/v<major>.<minor>/` snapshots. The banner identifies the active manual version, warns readers on older snapshots with a direct link to the matching page under `/manual/latest/`, and uses native `<details>` disclosure (zero `<script>`, zero meta-refresh) to jump between published minor snapshots and `manual/index.html`.
- **Multi-minor snapshot caching in `.github/workflows/pages.yml` (planned Wave-2 integration):** Today `pages.yml` resolves only the single latest `v*` tag (`pages-release-manual-<tag>`). The target workflow resolves the latest patch tag for each active minor series, caches each minor snapshot independently by tag key so unchanged older minor snapshots never rebuild on pushes to `main`, and assembles all active `manual/v<major>.<minor>/` directories alongside `manual/latest/` and `manual/index.html` before `pages-stage`.
- **Defaults reference & Tier 1 promotion (planned Wave-2 wiring):** Pair the Tier 1 plain-language defaults guide (`docs/reference/defaults.md`) and Tier 2 power-user hub (`docs/reference/power-users.md`) with a generated `registry/defaults.html` page sourced from `ALL_STATISTICAL_DEFAULT_RATIONALES`, and promote `docs/reference/interpreting-results.md` into the Tier 1 readability gate once Wave-2 updates `xtask/src/docs_site/`.
- **Selective `registry/` search indexing (`site/search-worker/`, target search contract):** Today the deployed search loader skips `manual/latest/registry/*.html`. The target design indexes `manual/latest/registry/*.html` selectively—skipping `<pre>` blocks so multi-hundred-line raw JSON Schema dumps in `commands.html`, `mcp-tools.html`, and `formats.html` never bloat `sections.json` or the MiniSearch Worker bundle—while extracting compact, deep-linkable `<div class="entry-card" id="...">` cards and `<tr id="...">` table rows (commands, CLI flags, shortcuts, palettes, scales, preference keys, equations, and future `registry/defaults.html` entries). `site/search-worker/worker/test/golden.test.mjs` enforces a tight byte-size budget on `out/bundle/index-data.mjs` alongside zero competitor brand-word leakage and [Pitfall #12](../pitfalls.md#12-unbounded-parser-solver-and-control-plane-budgets-and-shutdown-reply-races) runtime budgets.

## Publish alongside Beta

Keep hosting strictly limited to the staged publish list ([What Pages publishes](#what-pages-publishes-r129)). The Actions source deploys the staged folder as is, without Jekyll.

1. Cut and verify the Beta prerelease using [`releasing.md`](releasing.md#alpha-and-beta-releases-with-the-release-workflow). Confirm the release contains `curvebook-<version>-macos-universal.dmg`, `curvebook-<version>-windows-{x64,arm64}.msi`, `curvebook-<version>-linux-{x86_64,aarch64}.tar.gz`, `curvebook-<version>-freebsd-x86_64.tar.gz`, `curvebook-<version>.cdx.json`, `SHA256SUMS.txt`, and `THIRD-PARTY-LICENSES.html` with passing Sigstore attestations. Once the release is published, update [`releases.html`](../releases.html) and [`index.html`](../index.html): refresh `<meta itemprop="softwareVersion">`, the hero **Download** version tag, the `#downloads` badge and direct download buttons (GitHub's version-free `releases/latest` links skip prereleases, so these links must name the version), and the `#release` summary card beneath `#downloads` (plus `#features` if headline capabilities changed).
2. Run `cargo run -p xtask --features docs-site -- docs-site --release <version> --refresh-screenshots --check` from the tagged commit so the 6 clean-room workspace/specimen PNGs and `docs/404.html` are refreshed and the generated manual plus `_root/{sitemap.xml,llms.txt,llms-full.txt}` in `target/docs-manual/` are verified against the release tag SHA (without committing generated outputs under `docs/`), and confirm links in [`index.html`](../index.html) (`#downloads` and the `#switching` / `#features` sections) resolve to `manual/latest/get-started.html`, `manual/latest/troubleshooting.html#known-issues`, and `manual/latest/mcp-for-beginners.html`.
3. Run the local responsive (`1280px` / `850px` / `700px` / `390px` / `320px`), keyboard, contrast, `forced-colors: active`, print, zero-network-request, and `cargo xtask` checks listed in [Preview and checks](#preview-and-checks).
4. Ensure **Settings → Pages → Source** is **GitHub Actions**, so `.github/workflows/pages.yml` publishes the staged site on pushes to `main`.
5. Wait for GitHub Pages deployment to succeed, then verify `https://curvebook.org/`, `https://www.curvebook.org/` (redirect to apex), `/robots.txt`, `/faq.html`, `/open-pzfx-files.html`, `/privacy.html`, `/404.html`, `/llms.txt`, `/llms-full.txt`, `/sitemap.xml`, `/manual/`, `/manual/latest/get-started.html`, and `/manual/latest/troubleshooting.html#known-issues` live in a browser across desktop and narrow mobile widths (with zero meta-refresh redirects).

## Maintainer search-console and directory reminders

- **Webmaster consoles:** Maintain Google Search Console and Bing Webmaster Tools domain verification via DNS `TXT` record on `curvebook.org`, and confirm `https://curvebook.org/sitemap.xml` stays indexed without crawl errors.
- **External directories and registries:** Keep third-party listings (such as bio.tools, AlternativeTo, SaaSHub, SciCrunch, Wikidata, Glama, and the official MCP Registry) aligned with the `sameAs` links in [`index.html`](../index.html) and current release URLs.
- **GitHub repository metadata:** Keep the repository description, social preview image, and discovery topics aligned with CurveBook's capabilities.
- **Policy boundaries:** Never add analytics scripts, tracking pixels, third-party fonts/widgets, or outbound CI pings (such as IndexNow) without an explicit zero-egress decision, and keep competitor comparisons strictly within the dated, factual [`compare.html`](../compare.html) page.
