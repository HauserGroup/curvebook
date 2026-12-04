# CurveBook Audit & Planning Index

**Consolidated:** 2026-12-04 against `main` @ `b587486`.
**Policy:** Fixed, partially fixed, and superseded items are marked inline (`[FIXED]`, `[PARTIAL]`, `[OPEN]`, `[DONE]`, `[SUPERSEDED]`) and **never deleted**, so all evidence, retest notes, and decision history stay intact.

---

## Documents in this directory

| File | Kind | Baseline | Status | Summary |
| --- | --- | --- | --- | --- |
| [`2026-12-03-ledger.md`](2026-12-03-ledger.md) | Code & numerical audit | `ee6003f` → `014094d` | **57 Fixed · 3 Partial · 137 Open** (197 total) | Full `CB-001`–`CB-197` ledger (pass 5 added `CB-179`–`CB-197` at `014094d`), retest tables (`249ec13`, `f6c12b5`), and coverage log. |
| [`2026-12-03-docs-site-audit.md`](2026-12-03-docs-site-audit.md) | Docs & website audit | `ee6003f` | **0 Fixed · 1 Partial · 19 Open** (20 total) | `DOC-001`–`DOC-020`. `DOC-002` partially fixed (`files.md` → v11; `concepts.md` & `troubleshooting.md` still v9). Site-search appendix superseded by `2026-12-03-site-search-plan.md`. |
| [`2026-12-03-r10-r27-implementation-plan.md`](2026-12-03-r10-r27-implementation-plan.md) | Implementation plan | `a891e3b` | **Mostly done** (8 done · 6 open) | Roadmap order (`6f4f678`, `60a2492`, `fa63e7f`, `b47b37e`), `R10.60`, and `R27.1`–`R27.8` landed (`4cf1a74`, archived `b587486`). Still open: `R10.56`–`R10.58`, `R10.33`, `R10.13`, `R10.24`. |
| [`2026-12-03-site-search-plan.md`](2026-12-03-site-search-plan.md) | Architecture plan | `2026-12-03` | **Approved / in progress on branches** | Supersedes the docs-site audit appendix. `search.curvebook.org` Worker + in-memory MiniSearch (`R12.17`–`R12.19`); branches not yet merged to `main`. |
| [`2026-12-04-desktop-look-plan.md`](2026-12-04-desktop-look-plan.md) | Visual design plan | `b587486` | **Draft / Open** | `R29.1`–`R29.15` desktop visual & rendering plan (Fluent 2 review, surfaces, controls, SVG icons, typography, tick labels, focus/zoom fixes). |

---

## Code audit (`CB-001`–`CB-197`) status breakdown

| Status | Total | P1 | P2 | P3 | Findings |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 57 | 12 | 36 | 9 | `CB-001`–`CB-035` (`249ec13`, `CB-032` follow-up in `2ef7666`); `CB-036`–`CB-037`, `CB-040`–`CB-047`, `CB-049`–`CB-060` (`2ef7666`) |
| **Partially fixed** | 3 | 2 | 0 | 1 | `CB-038`, `CB-039`, `CB-048` (`2ef7666`; remaining gaps verified at `f6c12b5`) |
| **Open** | 137 | 11 | 54 | 72 | `CB-061`–`CB-197` |
| **Total** | **197** | **25** | **90** | **82** | All 197 findings preserved in [`2026-12-03-ledger.md`](2026-12-03-ledger.md) |

### Partially fixed items (remaining work from Wave 2)

| ID | Priority | Title | Remaining gap (`f6c12b5`) |
| --- | --- | --- | --- |
| `CB-038` | P1 | Inserting a row through an adjacent column can shift linked observations onto different records | Clipboard paste fixed; `table.importCsv` and `table.pasteLink` still mispair without warning. |
| `CB-039` | P3 | Pasting a replacement observation can inherit the previous observation's exclusion reason | Clipboard replacement fixed; initial CSV and linked placement still retain the old note. |
| `CB-048` | P1 | Refresh deletes manually entered cells that an empty or uneven linked import never wrote | Newly created sparse/empty footprints fixed; first refresh after migrating a v10 archive can still erase a manual cell within the old bounding rectangle (see also `CB-063`). |

### Open P1 items (highest priority)

| ID | Title | Area |
| --- | --- | --- |
| `CB-063` | Refresh after table conversion can erase manual values beside a ragged link | Live links / conversion |
| `CB-064` | One-tailed rank tests still choose their direction from the observed data | Statistics (`curvebook-stats`) |
| `CB-078` | Monte Carlo bootstrap breaks pairing and resamples Grouped factor levels instead of replicates | Statistics (`curvebook-stats`) |
| `CB-089` | MCP `save_file` and `export` can overwrite the open project with another format while the session still says it is saved | MCP / session state |
| `CB-107` | Two-way ANOVA comparison brackets are drawn between the wrong bars | Charts (`curvebook-chart`) |
| `CB-115` | Tidy-long import discards subject identity, so paired and repeated rows are misaligned | Import / reshape |
| `CB-155` | Extracted result refresh can erase manual labels and silently rebind calculated variables | Live links / formulas |
| `CB-157` | Reopening a project from a different working directory can silently bind a relative link to a different file | Live links / paths |
| `CB-158` | Retargeting an analysis can draw another study's significance markings on an unchanged figure | Analysis / charts |
| `CB-179` | Two windows or processes can save the same project, and the second save silently erases the first | Desktop / save |
| `CB-180` | Saving a template or exporting .pzfx or .prism to the open project's own path destroys the project | Engine / file writes |

---

## Docs-site audit (`DOC-001`–`DOC-020`) status breakdown

| Status | Total | P1 | P2 | P3 | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 0 | 0 | 0 | 0 | — |
| **Partially fixed** | 1 | 1 | 0 | 0 | `DOC-002`: `files.md` updated to v10 (`7bf2fd5`) and v11 (`6f4f857`); `concepts.md:19` and `troubleshooting.md:254` still say `9` while code is now `v11`. |
| **Open** | 19 | 6 | 12 | 1 | `DOC-001`, `DOC-003`–`DOC-007` (P1); `DOC-008`–`DOC-019` (P2); `DOC-020` (P3 polish table). |
| **Total** | **20** | **7** | **12** | **1** | All 20 findings preserved in [`2026-12-03-docs-site-audit.md`](2026-12-03-docs-site-audit.md). |

---

## Remediation & roadmap cross-reference

- **Wave 1 (`249ec13`)**: Fixed `CB-001`–`CB-035` (`CB-032` completed in `2ef7666`; follow-up gaps `CB-051`–`CB-053` fixed in `2ef7666`; `CB-048` partially fixed in `2ef7666`).
- **Wave 2 (`2ef7666`)**: Fixed `CB-032` follow-up, `CB-036`–`CB-037`, `CB-040`–`CB-047`, `CB-049`–`CB-060`; partially fixed `CB-038`, `CB-039`, `CB-048`.
- **Schema v10/v11 docs (`7bf2fd5`, `6f4f857`)**: Updated `docs/reference/files.md` (`DOC-002` partial).
- **R10 / R27 desktop declutter (`6f4f678`, `60a2492`, `fa63e7f`, `b47b37e`, `4cf1a74`, `b587486`)**: Landed and archived `R10.60`–`R10.62` and `R27.1`–`R27.8`. Remaining open items from [`2026-12-03-r10-r27-implementation-plan.md`](2026-12-03-r10-r27-implementation-plan.md) are `R10.56`, `R10.57`, `R10.58`, `R10.33`, `R10.13`, and `R10.24`.
- **Site search (`R12.17`–`R12.19`)**: Active on feature branches (`docs/R12.17-site-search-roadmap`, `docs/R12.17-search-setup`, `feature/R12.18-search-worker`, `feature/R12.19-search-form`), not yet merged to `main`.
- **Desktop look (`R29.1`–`R29.15`)**: Drafted against `b587486` in [`2026-12-04-desktop-look-plan.md`](2026-12-04-desktop-look-plan.md) (`docs/R29-desktop-look-roadmap` branch).
