# Search for curvebook.org (`search.curvebook.org`)

This directory holds everything behind the search box on curvebook.org (roadmap `R12.17`–`R12.19`). It is deliberately separate from the rest of the repository:
- it reads the **staged website** (the `pages-stage` output) as a black box;
- it never links to xtask or the app crates;
- it has its own Cargo workspace and its own workflows.

## How it works

1. **The loader** (`loader/`, Rust) reads the staged site and writes `out/sections.json` (every searchable section) and `out/shell.html` (the results-page template).
2. **The index build** (`worker/build-index.mjs`, Node) builds a [MiniSearch](https://github.com/lucaong/minisearch) index from the sections and writes the deploy bundle to `out/bundle/`:
   - the Worker modules;
   - `index-data.mjs` (the serialised index);
   - `shell.mjs` (the template).
3. **The Worker** (`worker/index.mjs` and `worker/search.mjs`, JavaScript, on Cloudflare) answers `https://search.curvebook.org/search?q=…`.
   - It loads the index once, when it starts. Each request then only queries the index (about 1–2 ms), well inside the free plan's 10 ms CPU limit per request.
   - It renders an escaped results page inside the site's own header and footer.

There is no database, and nothing is stored. Search words are used only to build the response. The Worker sets no cookies and logs nothing.

### Why JavaScript

CurveBook is written in Rust, and this Worker is the one exception:
- Cloudflare's runtime needs JavaScript;
- `workers-rs` depends on `chrono`, which the repository forbids;
- `worker-build` downloads esbuild and wasm-opt during the build.

The JavaScript runs only on Cloudflare and is never sent to visitors. The pages on curvebook.org stay script-free. It has no npm dependencies. MiniSearch 7.2.0 (MIT) is vendored unmodified as one file in `worker/vendor/`, with its licence, and recorded in `ATTRIBUTION.md`.

## The HTML contract

The loader relies on the markup below. If any of it is missing, the loader stops with an error naming the page and this file, and the search check fails. The deployed search stays as it was.

**Pages indexed:**
- `<main>` of every `manual/latest/**/*.html` page, except:
  - `az-index.html` (indexed separately as A–Z entries);
  - `section-*.html` hub pages;
  - `reference.html`, `support.html` and the manual `index.html`;
- pages under `manual/latest/registry/` are indexed selectively: `<pre>` dumps and `<thead>` rows are skipped, while entry cards and anchored table rows become compact deep-linked sections;
- the root landing pages (`*.html` at the top level), except `404.html` and `compare.html`.

| Contract | Used for |
|---|---|
| Every indexed page has exactly one `<main>` with an `<h1>` and indexable content inside it. | The page title and sections |
| `<h2 id>` and `<h3 id>` start sections; text before the first one is the page intro. | One result per section, linked to `page.html#id` |
| On `manual/latest/registry/*.html`, `<pre>` blocks and `<thead>` rows are skipped; `<div class="entry-card" id>` cards (heading from `<h3>`/`<h4>`, body from descriptions, badges, and non-`<pre>` tables) and `<tr id>` rows (first cell or human format label as heading, remaining cells as body) become deep-linked sections at `page.html#id`. | Compact, deep-linkable registry results without JSON Schema bloat |
| `<nav>`, `<details class="toc">`, `<script>`, `<style>`, `<button>`, `<form>`, `<svg>`, and elements with `popover`, `hidden` or `aria-hidden="true"` are skipped. | Keeps navigation, the citation dialog and decoration out of results |
| The homepage section that names competitors is `<section aria-labelledby="switching-title">`. If `switching-title` appears anywhere without that marker, the loader refuses. | Competitor names are allowed only on the homepage itself (`docs/clean-room.md`) |
| `manual/latest/az-index.html` lists entries as `<li><a href>term</a> <span class="badge">category</span></li>`. | One result per A–Z entry |
| `404.html` has a CSP `<meta http-equiv>`, a single `<title>`, a single `<main>`, no unexpected `<form>`, and contains no `{{`. | The results-page shell |

**How the shell is built from `404.html`:**
- root-absolute and relative links become `https://curvebook.org/…`;
- the CSP meta and the description meta are removed, because the Worker sends its own CSP header;
- the header search form (`form.site-search`) is removed (any other `<form>` is a hard error);
- `<title>` and `<main>` become the `{{TITLE}}` and `{{MAIN}}` slots, and the Worker wraps `<main>` content in `<article class="overview doc-body">`.

The results page therefore always has exactly one search box: the one the Worker puts in `<main>`.

## Ranking

The options in `worker/options.mjs` are shared by the build and the Worker.

| Option | Setting |
|---|---|
| Field boosts | title 4, heading 3, body 1, A–Z category 1. A–Z terms are stored as headings. |
| Accents | Folded: "sidak" finds "Šídák", and "scheffe" finds "Scheffé". |
| Word splitting | On spaces, punctuation and symbols, so "<4PL>" is one word. |
| Prefix matching | Only for the last word, and only from two letters. |
| Typo tolerance | Only for words of four letters or more. |
| Combining words | All words first, then any word. |
| Results | At most 20, and at most 3 sections of any one page. |

## Run it locally

From the repository root:

```bash
cargo run --locked -p xtask --features docs-site -- docs-site --build-manual target/docs-manual --check
```

```bash
cargo run --locked -p xtask --features docs-site -- pages-stage --manual-dir target/docs-manual target/site-stage
```

```bash
cargo run --locked --manifest-path site/search-worker/loader/Cargo.toml -- target/site-stage site/search-worker/out
```

```bash
node site/search-worker/worker/build-index.mjs site/search-worker/out
```

```bash
node --test site/search-worker/worker/test/*.test.mjs
```

The golden test (`worker/test/golden.test.mjs`) runs real queries against `out/bundle/index.mjs`, and checks the output for competitor names using the list in `xtask/src/brands.rs`. Locally it is skipped until the bundle exists. In CI a missing bundle fails it.

Loader checks, run in `loader/`:

```bash
cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked && cargo deny --config ../deny.toml check
```

## CI and deployment

- **`.github/workflows/search.yml`** is reusable and holds all the tests. When a change touches `site/search-worker/`, `xtask/src/docs_site/`, `xtask/src/pages_site.rs`, `xtask/src/brands.rs`, a landing page, or a published manual Markdown guide, `ci.yml` calls it, and the required "Workspace CI gate" waits for it.
- **`.github/workflows/search-deploy.yml`** resolves a safe commit first, runs the tests on it, and then uploads the bundle with `curl` from the `search-worker` environment to the Workers script-upload API as the Worker `curvebook-search`. It runs:
  - after the Pages workflow succeeds on `main` (and includes newer search-only commits on `main` without running ahead of a newer Pages change);
  - on pushes to `main` that touch only search code or workflows without triggering Pages;
  - by hand on `main`.
- **The token** is written to a private `curl` config file and never placed on the command line.

**Setup:**
- the maintainer's Cloudflare and GitHub steps are in `docs/release/github-pages.md` ("Search on search.curvebook.org");
- the API token needs only *Workers Scripts Edit* for one account;
- the environment holds `CLOUDFLARE_API_TOKEN` (secret) and `CLOUDFLARE_ACCOUNT_ID` (variable).

**Check on the first deploy:**
- that Cloudflare accepts the module path `vendor/minisearch.mjs` as uploaded (if not, flatten it in the bundle and in the `index.mjs` import);
- start-up and per-request CPU time in the Worker metrics;
- the `*.workers.dev` address, before the custom domain is attached.

**Rollback:** redeploy the previous Worker version in the Cloudflare dashboard, or detach the `search.curvebook.org` custom domain. curvebook.org itself is unaffected either way.
