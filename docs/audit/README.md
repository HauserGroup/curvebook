# CurveBook Audit Index

**Consolidated:** 2026-12-07 (integrated audit-remediation swarm on `bugfix/audit-bugs` over `main` @ `a0cf547b`; prior Wave 3 consolidated 2026-12-04 over `fbffeede`).
**Policy:** Fixed, partially fixed, and superseded items are marked inline (`[FIXED]`, `[PARTIAL]`, `[OPEN]`, `[DONE]`, `[SUPERSEDED]`) and **never deleted**, so all evidence, retest notes, and decision history stay intact.

---

## Active records

| Record | Where to follow up |
| --- | --- |
| [December 6 code audit](2026-12-06-ledger.md) | Current findings, the December 7 follow-up at `b4124682`, and the [file-by-file inventory](2026-12-06-source-coverage.md). |
| [Code and numerical audit ledger](2026-12-03-ledger.md) | Evidence and retests for `CB-001`–`CB-197`. The [R30 archive](../history/roadmap/r30.md) records the remediation work. |
| [R10 and R27 implementation plan](2026-12-03-r10-r27-implementation-plan.md) | Planning context for [desktop usability](../ROADMAP.md#current-focus--desktop-usability-docs--undo-polish) and [1.0 desktop QA](../ROADMAP.md#r1024-windows--linux-desktop-gui-smoke-qa-10-gate). The roadmap tracks current status. |

## Archived records

| Record | Outcome |
| --- | --- |
| [Website documentation audit](archive/2026-12-03-docs-site-audit.md) | All 20 findings were fixed in `540e1660`, merged in `51b3a2f0`. The site-search plan superseded the audit appendix. |
| [Site-search plan](archive/2026-12-03-site-search-plan.md) | [R12.17–R12.19](../history/roadmap/r12.md#r1217-set-up-searchcurvebookorg-on-cloudflare) landed on `main` by `bc4065aa`. |

---

## Code audit status (`CB-001`–`CB-263`)

### December 3 ledger (`CB-001`–`CB-197`)

| Status | Total | P1 | P2 | P3 | Findings |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 196 | 25 | 89 | 82 | `CB-001`–`CB-035` (`249ec13`, `CB-032` follow-up in `2ef7666`); `CB-036`–`CB-037`, `CB-040`–`CB-047`, `CB-049`–`CB-060` (`2ef7666`); `CB-038`, `CB-039`, `CB-048`, `CB-061`–`CB-178` (Wave 3 swarm: `25e057f6`, `ca140720`, `6a8562c7`, `87c5382f`); `CB-179`–`CB-182`, `CB-184`–`CB-197` (`b4124682` + `bugfix/audit-bugs`) |
| **Partially fixed** | 0 | 0 | 0 | 0 | — |
| **Open** | 1 | 0 | 1 | 0 | `CB-183` (safe intake queue & URL parser verified on HEAD; native `NSApplicationDelegate` blocked by `#![forbid(unsafe_code)]` / `winit 0.30.13` / `eframe 0.37`) |
| **Total** | **197** | **25** | **90** | **82** | All 197 findings preserved in [`2026-12-03-ledger.md`](2026-12-03-ledger.md) |

### December 6 & 7 ledger (`CB-198`–`CB-263`)

| Status | Total | P1 | P2 | P3 | Findings |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 66 | 19 | 40 | 7 | `CB-198`–`CB-263` (all 66 findings fixed and verified on `bugfix/audit-bugs`) |
| **Partially fixed** | 0 | 0 | 0 | 0 | — |
| **Open** | 0 | 0 | 0 | 0 | — |
| **Total** | **66** | **19** | **40** | **7** | All 66 findings preserved in [`2026-12-06-ledger.md`](2026-12-06-ledger.md) |

### Resolved Wave 2 partial & P1 items (closed in Wave 3)

| ID | Priority | Title | Resolution |
| --- | --- | --- | --- |
| `CB-038` | P1 | Inserting a row through an adjacent column can shift linked observations onto different records | Fixed in `swarm-engine-links-ef3694fe` (`b0d3232c`, merged in `ca140720`). |
| `CB-039` | P3 | Pasting a replacement observation can inherit the previous observation's exclusion reason | Fixed in `swarm-engine-links-ef3694fe` (`3a5ee441`, merged in `ca140720`). |
| `CB-048` | P1 | Refresh deletes manually entered cells that an empty or uneven linked import never wrote | Fixed in `swarm-engine-links-ef3694fe` (`b0d3232c`, merged in `ca140720`). |
| `CB-063` | P1 | Refresh after table conversion can erase manual values beside a ragged link | Fixed in `swarm-engine-links-ef3694fe` (`b0d3232c`, merged in `ca140720`). |
| `CB-064` | P1 | One-tailed rank tests still choose their direction from the observed data | Fixed across `swarm-stats-fit-d5f51428` (`66174d31`, merged in `6a8562c7`) and `swarm-ui-mcp-99892ade` (`5be4d973`, merged in `87c5382f`). |
| `CB-078` | P1 | Monte Carlo bootstrap breaks pairing and resamples Grouped factor levels instead of replicates | Fixed in `swarm-stats-fit-d5f51428` (`64417ea6`/`66174d31`, merged in `6a8562c7`). |
| `CB-089` | P1 | MCP `save_file` and `export` can overwrite the open project with another format while the session still says it is saved | Fixed in `swarm-ui-mcp-99892ade` (`ed43ba7e`/`948ac989`, merged in `87c5382f`). |
| `CB-107` | P1 | Two-way ANOVA comparison brackets are drawn between the wrong bars | Fixed in `swarm-charts-render-043616ba` (`b467a168`/`cf4292da`, merged in `25e057f6`). |
| `CB-115` | P1 | Tidy-long import discards subject identity, so paired and repeated rows are misaligned | Fixed in `swarm-engine-links-ef3694fe` (`b0d3232c`, merged in `ca140720`). |
| `CB-155` | P1 | Extracted result refresh can erase manual labels and silently rebind calculated variables | Fixed in `swarm-engine-links-ef3694fe` (`b0d3232c`, merged in `ca140720`). |
| `CB-157` | P1 | Reopening a project from a different working directory can silently bind a relative link to a different file | Fixed in `swarm-engine-links-ef3694fe` (`b0d3232c`, merged in `ca140720`). |
| `CB-158` | P1 | Retargeting an analysis can draw another study's significance markings on an unchanged figure | Fixed in `swarm-charts-render-043616ba` (`b467a168`/`cf4292da`, merged in `25e057f6`). |

### Remaining open items (`CB-001`–`CB-263`)

Zero P1 items remain open (`CB-179` and `CB-180`, plus all 19 P1 items in `CB-198`–`CB-263`, are fixed). One P2 item remains open:

| ID | Priority | Title | Status |
| --- | --- | --- | --- |
| `CB-183` | P2 | On macOS, double-clicking a project in Finder opens CurveBook without the project | Safe intake queue & URL parser verified on HEAD; native `NSApplicationDelegate` binding is blocked by `#![forbid(unsafe_code)]` and `winit 0.30.13` / `eframe 0.37` exposing no safe delegate hook. |

---

## Docs-site audit (`DOC-001`–`DOC-020`) status breakdown

| Status | Total | P1 | P2 | P3 | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 20 | 7 | 12 | 1 | `DOC-001`–`DOC-020` fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`; earlier partial `DOC-002` in `7bf2fd5`, `6f4f857`). |
| **Partially fixed** | 0 | 0 | 0 | 0 | — |
| **Open** | 0 | 0 | 0 | 0 | — |
| **Total** | **20** | **7** | **12** | **1** | All 20 findings are recorded in the [archived website audit](archive/2026-12-03-docs-site-audit.md). |

---

## Remediation & roadmap cross-reference

- **Wave 1 (`249ec13`)**: Fixed `CB-001`–`CB-035` (`CB-032` completed in `2ef7666`; follow-up gaps `CB-051`–`CB-053` fixed in `2ef7666`; `CB-048` partially fixed in `2ef7666`).
- **Wave 2 (`2ef7666`)**: Fixed `CB-032` follow-up, `CB-036`–`CB-037`, `CB-040`–`CB-047`, `CB-049`–`CB-060`; partially fixed `CB-038`, `CB-039`, `CB-048`.
- **Wave 3 remediation swarm (`51b3a2f0`, `25e057f6`, `ca140720`, `6a8562c7`, `87c5382f`, `d69680fd`)**: Fixed `DOC-001`–`DOC-020` (`swarm-docs-audit-54da1a90` @ `540e1660`), completed `CB-038`, `CB-039`, `CB-048`, and fixed `CB-061`–`CB-178` across `charts-render` (`cf4292da`), `engine-links` (`09ba944d`), `stats-fit` (`66174d31`), and `ui-mcp` (`948ac989`).
- **Schema v10/v11 docs (`7bf2fd5`, `6f4f857`)**: Updated `docs/reference/files.md` (`DOC-002` partial).
- **R10 / R27 desktop declutter (`6f4f678`, `60a2492`, `fa63e7f`, `b47b37e`, `4cf1a74`, `b587486`)** landed and archived `R10.60`–`R10.62` and `R27.1`–`R27.8`. [R10.33](../history/roadmap/r10.md#r1033-live-link-import-reshape-persistence--export-figure-polish) landed in `806c47fd`. The roadmap still tracks `R10.56`–`R10.58`, `R10.13`, and `R10.24`.
- **Site search (`R12.17`–`R12.19`)**: Landed on `main` (`bc4065aa`, archived in [`r12.md`](../history/roadmap/r12.md)) and live at `https://search.curvebook.org/search`.
- **Desktop look (`R29.1`–`R29.15`)**: Landed on `main` (`17a8b266`, archived in [`r29.md`](../history/roadmap/r29.md)). The [design language](../design-language.md) records the current rules; the [superseded draft](https://github.com/HauserGroup/curvebook/blob/7004ef772c7c789c20a8936ea9b11736a9a6e144/docs/audit/2026-12-04-desktop-look-plan.md) preserves the design rationale.
