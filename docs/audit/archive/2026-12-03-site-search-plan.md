# Plan: site search for curvebook.org (revised)

**Completed.** R12.17–R12.19 landed on `main` by `bc4065aa` and were verified on 2026-12-04. [Roadmap history](../../history/roadmap/r12.md#r1217-set-up-searchcurvebookorg-on-cloudflare) · [Deployment verification](../../history/release/pages-verification.md#live-website-search-verification-r1217r1219-2026-12-04)

The design was approved on 2026-12-03 after two coworker reviews and the spike findings below. At the `b587486` checkpoint on 2026-12-04, implementation was still on `docs/R12.17-site-search-roadmap`, `docs/R12.17-search-setup`, `feature/R12.18-search-worker`, and `feature/R12.19-search-form`. This record preserves the design decisions. [Audit index](../README.md)

## Final design

- **Hosting.** `curvebook.org` stays on GitHub Pages, and Cloudflare stays DNS-only for the apex and `www`. Search runs at `https://search.curvebook.org/search`, served by a Cloudflare Worker on a custom domain.
- **Pages.** Pages stay script-free and cookie-free. Each page has one plain GET form pointing at the search subdomain, and the CSP gets `form-action https://search.curvebook.org`.
- **Engine.** An in-memory MiniSearch index, with no database. CI prebuilds the index. The Worker loads it with `MiniSearch.loadJSON` once, at module start-up, so each search stays inside the free plan's 10 ms per-request CPU limit. MiniSearch 7.2.0 (MIT, no dependencies) is vendored as one file.
- **Code** (all in `site/search-worker/`):
  - a Rust loader (staged site to `sections.json` plus `shell.html`);
  - a Node index build (to the ES modules `index-data.mjs` and `shell.mjs`, which Node and Workers import the same way);
  - a JavaScript Worker (`createHandler`/`handle` in `search.mjs`, with a small `index.mjs` entry).
- **CI.**
  - `search.yml` is a reusable workflow, called from `ci.yml` when `classify` sets `needs_search`, and `gate` requires it.
  - `search-deploy.yml` runs after Pages succeeds on `main`, or on pushes that touch `site/search-worker/**`, and uploads with `curl -K` from `env`.

## Why JavaScript

AGENTS says production code is Rust. The Worker is the one exception:
- Cloudflare's runtime needs JavaScript;
- `workers-rs` depends on `chrono`;
- `worker-build` downloads esbuild and wasm-opt during the build.

The JavaScript runs only on Cloudflare and is never sent to visitors. The loader stays in Rust.

## Why it changed

| Earlier plan | Problem | Now |
|---|---|---|
| Proxy all of `curvebook.org` through Cloudflare | GitHub Pages certificate renewal often fails behind the proxy, and the whole site then returns HTTP 526. Cloudflare would also see every visit. | Search moves to its own subdomain, and the apex is untouched. Cloudflare sees only searches. |
| Write a Rust tokenizer, index format, BM25 and snippets, compiled to WebAssembly | That is a lot of code to own. | A library does the ranking. |
| Write the Worker in Rust with `workers-rs` | `chrono`, plus binary downloads at build time. | A JavaScript Worker. |
| Emit the corpus from xtask | That couples search to xtask, and `brands` would flag the homepage competitor phrases. | The loader reads the staged site as a black box and leaves out the `switching-title` section. |
| D1 with SQLite FTS5 | It adds a database, a second token scope and a load step. The site is small enough to keep in memory. | An in-memory MiniSearch index, with D1 FTS5 as the escape hatch if the index outgrows the Worker size limit. |
| Build MiniSearch inside `fetch()` (review 2) | A cold build would exceed the free plan's 10 ms per-request CPU limit (error 1102). | CI prebuilds the index, and the Worker loads it once at start-up. |
| Import `shell.html`/`index.json` directly (review 2) | Node cannot import `.html`, and JSON imports need extra attributes. | Emit ES data modules instead. |
| Separate `search.yml` with a docs-only classify (review 2) | The required gate would pass without waiting for the search tests. | `ci.yml` calls `search.yml` as a reusable workflow, and `gate` requires it. |
| Deploy on `site/**` and `docs/**` pushes (review 2) | That misses registry changes in `crates/**` that rebuild the A–Z page. | Deploy runs after Pages succeeds. |

Coworker review points folded in:
- **First review:**
  - the 404 page links to the A–Z index;
  - `show_search` becomes an explicit flag;
  - the header layout is checked at 980 px;
  - the form gets focus, print and forced-colors styles;
  - the results page prefills the search box with the query;
  - the loader decodes entities and keeps intro text;
  - the loader gets a full `cargo deny check`;
  - the token is passed through `env`;
  - the privacy text changes only at go-live.
- **Second review:**
  - accent folding (Šídák, Scheffé);
  - prefix matching only on the last word;
  - skipping `[popover]` elements;
  - exactly one form on the results page;
  - no CSP meta in the shell, so `frame-ancestors` goes only in the header;
  - 404 for unknown paths and 405 with `Allow` for wrong methods;
  - `deny.toml` without the Linux-only ignores, plus bans on HTTP crates;
  - the `R12.17` branch renamed.

## Order

1. R12.18 code and tests (needs no Cloudflare access).
2. R12.17 Cloudflare setup (maintainer) and its docs.
3. R12.18 first deploy to `*.workers.dev`, then attach the custom domain.
4. R12.19 form, CSP, gates and privacy text, then go live.
