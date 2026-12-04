# GitHub Pages Verification Records (Archive)

> **Archive.** Dated local verification records moved out of [`release/github-pages.md`](../../release/github-pages.md) by `R0.31`. They describe the site as it was on the stated dates.

## Landing page (2026-11-17)

Verified on 2026-11-17 on `docs/R0.14-pages-site`, based on `2a948b0` plus the website, icon-attribution, design/publication notes, and scoped roadmap changes. The policy runner was built from this isolated checkout with `CARGO_NET_OFFLINE=true` and a stable `CARGO_TARGET_DIR=/tmp/cb-pages-branch`. `cargo xtask assets`, `brands`, `cleanroom`, `secrets`, `telemetry`, and `status` all passed, as did `git diff --check`. No Rust code, dependencies, generated command/schema files, workflows, or fixtures changed; full workspace CI was not rerun for this static documentation change.

The HTML audit checked IDs, fragment destinations, relative assets, canonical guide paths, documentation links, the unchanged logo bytes, the licence/clean-room statements, and absence of scripts/forms/external assets. Default normal-text color pairs meet AA contrast, with a minimum measured ratio of `4.63:1`. Browser review covered desktop at 1280px, narrow layouts at 390px and 320px without horizontal overflow, workspace/download navigation, destination focus, the skip link, and an empty warning/error console. These checks establish the documentation site's local behavior, not a hosted deployment or full graphical-application readiness.

## Classic coral restyle

Verified on 2026-11-17 against `27f7017` plus the site markup/styles, design notes, and scoped roadmap/publication-note changes. The existing paragraphs, headings, complete set of link destinations, and logo bytes were preserved. The logo now also appears in the document wordmark, using the same attributed PNG. Normal-text color pairs meet AA contrast (minimum `4.54:1`); coral button text measures `5.79:1`, and a darker coral is used for small links on grey chrome.

Browser review covered 1280px desktop and 390px/320px narrow layouts, with no horizontal overflow. Workspace/download fragment links, keyboard destination focus, the visible dotted focus indicator, and the skip-to-main link passed; the warning/error console was empty. Using the same isolated checkout, offline configuration, and stable build directory, `assets`, `brands`, `cleanroom`, `secrets`, `telemetry`, and `status` and whitespace checks passed. No application code, dependencies, assets, schemas, command registries, workflows, or hosting settings changed, so full workspace CI was not rerun for the restyle.

## Privacy policy page (`R8.9`)

Verified on 2026-11-18 on `docs/R8.9-privacy-policy` (`1bccc83` base): [`privacy.html`](../../privacy.html) reuses [`site.css`](../../site.css) and the attributed [`images/curvebook.png`](../../images/curvebook.png) without adding scripts, forms, inline styles, font binaries, or external requests, and [`index.html`](../../index.html) links to `privacy.html` from its navigation and privacy footer. Static HTML/Markdown audits verified strict `Content-Security-Policy` and `Referrer-Policy` metadata, semantic heading order, unique IDs, cross-page relative paths, `#fragment` targets (`tabindex="-1"`), AA color-pair contrast (minimum `4.54:1`), narrow `390px`/`320px` word-wrap bounds (`overflow-wrap: anywhere` on `<code>`), `git diff --check`, and `cargo xtask` (`assets`, `brands`, `cleanroom`, `secrets`, `telemetry`, `status`).

## Live HTTP smoke check (`R12.1`, 2026-11-30)

Run on 2026-11-30 against <https://curvebook.org/> after the [`pages.yml` deploy run `46373999388`](https://github.com/HauserGroup/curvebook/actions/runs/46373999388) for `main` at `e313924` succeeded. Every request was a plain `curl` without following redirects.

- `/sitemap.xml` returned `200` and listed `48` URLs, all on `https://curvebook.org/`. All `48` returned `200`, including `/`.
- `/manual/latest/` returned `200` (`text/html`).
- The publish-list URLs from [Publish alongside Beta](../../release/github-pages.md#publish-alongside-beta) returned `200`: `/robots.txt`, `/faq.html`, `/open-pzfx-files.html`, `/privacy.html`, `/404.html`, `/llms.txt`, `/llms-full.txt`, `/manual/`, `/manual/latest/get-started.html`, and `/manual/latest/troubleshooting.html` (with the `#known-issues` target present).
- `https://www.curvebook.org/` and `http://curvebook.org/` returned `301` to `https://curvebook.org/`. `/`, `/faq.html`, `/manual/latest/`, and `/manual/latest/get-started.html` contain no meta-refresh.
- Internal docs returned `404`: `/ROADMAP.md`, `/docs/ROADMAP.md`, `/STATUS.md`, `/docs/STATUS.md`, `/AGENTS.md`, `/CLAUDE.md`, `/docs/pitfalls.md`, `/Cargo.toml`, `/.github/workflows/ci.yml`, and an unknown path.

This was an HTTP-level check only. It did not repeat the responsive, keyboard, or contrast browser review.

## Live website search verification (`R12.17`–`R12.19`, 2026-12-04)

Run on 2026-12-04 after PR #172 (`bc4065aa`) deployed via [`Pages` run `47339946079`](https://github.com/HauserGroup/curvebook/actions/runs/47339946079) and triggered [`Search deploy` run `47340581078`](https://github.com/HauserGroup/curvebook/actions/runs/47340581078) (`Cloudflare API HTTP 200, success: True`, uploaded with `observability.enabled=false` and `logpush=false`).

- `https://curvebook.org/` returned `HTTP/2 200` with `server: GitHub.com` and no `cf-ray` header; `https://www.curvebook.org/` returned `HTTP/2 301` with `server: GitHub.com` and no `cf-ray` header.
- `https://curvebook.org/` serves `<form class="site-search" role="search" action="https://search.curvebook.org/search" method="get">` and `https://curvebook.org/site.css` serves the `.search-results` rules.
- `https://search.curvebook.org/search?q=welch` returned `HTTP/2 200` with `Cache-Control: no-store`, `Content-Security-Policy: default-src 'none'; style-src https://curvebook.org; img-src https://curvebook.org; base-uri 'none'; form-action 'self'; connect-src 'none'; frame-ancestors 'none'`, `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff`, `X-Robots-Tag: noindex`, zero `Set-Cookie` headers, zero `<script>` / Cloudflare-injected tags, `forms: 1` (confirming `404.html`'s header search form was stripped by the loader), and top results pointing to `one-way-anova`, `one-way-anova-tukey-export`, and `two-group-comparison`.
