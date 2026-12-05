# CurveBook Audit & Planning Index

**Consolidated:** 2026-12-04 (integrated Wave 3 remediation swarm on `swarm-integrator-b9292a83` over `main` @ `fbffeede`).
**Policy:** Fixed, partially fixed, and superseded items are marked inline (`[FIXED]`, `[PARTIAL]`, `[OPEN]`, `[DONE]`, `[SUPERSEDED]`) and **never deleted**, so all evidence, retest notes, and decision history stay intact.

---

## Documents in this directory

| File | Kind | Baseline | Status (Wave 3 + Pass 5) | Summary |
| --- | --- | --- | --- | --- |
| [`2026-12-03-ledger.md`](2026-12-03-ledger.md) | Code & numerical audit | `ee6003f` → `014094d` | **178 Fixed · 0 Partial · 19 Open** (197 total) | Full `CB-001`–`CB-197` ledger: Wave 3 fixes closed `CB-001`–`CB-178` (`25e057f6`, `ca140720`, `6a8562c7`, `87c5382f`); Pass 5 added open `CB-179`–`CB-197` (`014094d`). |
| [`2026-12-03-docs-site-audit.md`](2026-12-03-docs-site-audit.md) | Docs & website audit | `ee6003f` | **20 Fixed · 0 Partial · 0 Open** (20 total) | `DOC-001`–`DOC-020` all fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`). Site-search appendix superseded by `2026-12-03-site-search-plan.md`. |
| [`2026-12-03-r10-r27-implementation-plan.md`](2026-12-03-r10-r27-implementation-plan.md) | Implementation plan | `a891e3b` | **Mostly done** (8 done · 6 open) | Roadmap order (`6f4f678`, `60a2492`, `fa63e7f`, `b47b37e`), `R10.60`, and `R27.1`–`R27.8` landed (`4cf1a74`, archived `b587486`). Still open: `R10.56`–`R10.58`, `R10.33`, `R10.13`, `R10.24`. |
| [`2026-12-03-site-search-plan.md`](2026-12-03-site-search-plan.md) | Architecture plan | `2026-12-03` | **Approved / in progress on branches** | Supersedes the docs-site audit appendix. `search.curvebook.org` Worker + in-memory MiniSearch (`R12.17`–`R12.19`); branches not yet merged to `main`. |

---

## Code audit (`CB-001`–`CB-197`) status breakdown

| Status | Total | P1 | P2 | P3 | Findings |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 178 | 23 | 84 | 71 | `CB-001`–`CB-035` (`249ec13`, `CB-032` follow-up in `2ef7666`); `CB-036`–`CB-037`, `CB-040`–`CB-047`, `CB-049`–`CB-060` (`2ef7666`); `CB-038`, `CB-039`, `CB-048`, `CB-061`–`CB-178` (Wave 3 swarm: `25e057f6`, `ca140720`, `6a8562c7`, `87c5382f`) |
| **Partially fixed** | 0 | 0 | 0 | 0 | — |
| **Open** | 19 | 2 | 6 | 11 | Pass 5 `CB-179`–`CB-197` (`014094d`) |
| **Total** | **197** | **25** | **90** | **82** | All 197 findings preserved in [`2026-12-03-ledger.md`](2026-12-03-ledger.md) |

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

### Remaining open P1 items (Pass 5)

| ID | Title | Area |
| --- | --- | --- |
| `CB-179` | Two windows or processes can save the same project, and the second save silently erases the first | Desktop / save |
| `CB-180` | Saving a template or exporting .pzfx or .prism to the open project's own path destroys the project | Engine / file writes |

---

## Docs-site audit (`DOC-001`–`DOC-020`) status breakdown

| Status | Total | P1 | P2 | P3 | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| **Fixed** | 20 | 7 | 12 | 1 | `DOC-001`–`DOC-020` fixed on `swarm-docs-audit-54da1a90` (`540e1660`, merged in `51b3a2f0`; earlier partial `DOC-002` in `7bf2fd5`, `6f4f857`). |
| **Partially fixed** | 0 | 0 | 0 | 0 | — |
| **Open** | 0 | 0 | 0 | 0 | — |
| **Total** | **20** | **7** | **12** | **1** | All 20 findings preserved in [`2026-12-03-docs-site-audit.md`](2026-12-03-docs-site-audit.md). |

---

## Remediation & roadmap cross-reference

- **Wave 1 (`249ec13`)**: Fixed `CB-001`–`CB-035` (`CB-032` completed in `2ef7666`; follow-up gaps `CB-051`–`CB-053` fixed in `2ef7666`; `CB-048` partially fixed in `2ef7666`).
- **Wave 2 (`2ef7666`)**: Fixed `CB-032` follow-up, `CB-036`–`CB-037`, `CB-040`–`CB-047`, `CB-049`–`CB-060`; partially fixed `CB-038`, `CB-039`, `CB-048`.
- **Wave 3 remediation swarm (`51b3a2f0`, `25e057f6`, `ca140720`, `6a8562c7`, `87c5382f`, `d69680fd`)**: Fixed `DOC-001`–`DOC-020` (`swarm-docs-audit-54da1a90` @ `540e1660`), completed `CB-038`, `CB-039`, `CB-048`, and fixed `CB-061`–`CB-178` across `charts-render` (`cf4292da`), `engine-links` (`09ba944d`), `stats-fit` (`66174d31`), and `ui-mcp` (`948ac989`).
- **Schema v10/v11 docs (`7bf2fd5`, `6f4f857`)**: Updated `docs/reference/files.md` (`DOC-002` partial).
- **R10 / R27 desktop declutter (`6f4f678`, `60a2492`, `fa63e7f`, `b47b37e`, `4cf1a74`, `b587486`)**: Landed and archived `R10.60`–`R10.62` and `R27.1`–`R27.8`. Remaining open items from [`2026-12-03-r10-r27-implementation-plan.md`](2026-12-03-r10-r27-implementation-plan.md) are `R10.56`, `R10.57`, `R10.58`, `R10.33`, `R10.13`, and `R10.24`.
- **Site search (`R12.17`–`R12.19`)**: Active on feature branches (`docs/R12.17-site-search-roadmap`, `docs/R12.17-search-setup`, `feature/R12.18-search-worker`, `feature/R12.19-search-form`), not yet merged to `main`.
- **Desktop look (`R29.1`–`R29.15`)**. `R29.4` landed in `93fa01d`. The [desktop roadmap](../ROADMAP.md#order-and-dependencies) tracks remaining work, and the [design language](../design-language.md) records the current rules. The [superseded draft](https://github.com/HauserGroup/curvebook/blob/7004ef772c7c789c20a8936ea9b11736a9a6e144/docs/audit/2026-12-04-desktop-look-plan.md) preserves the design rationale.
