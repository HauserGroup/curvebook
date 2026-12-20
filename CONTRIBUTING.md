# Contributing to CurveBook

Thank you for contributing to **CurveBook**! This repository is built in Rust (`edition = "2024"`, `rust-version = "1.99.1"`, pinned via `rust-toolchain.toml`) under `MIT OR Apache-2.0`.

Before writing code or opening a pull request, read [AGENTS.md](AGENTS.md) and [docs/pitfalls.md](docs/pitfalls.md)—all engineering, clean-room, statistical, and verification rules apply equally to human contributors and AI coding agents.

---

## 1. Where to Start

- **Engineering & governance rules:** [AGENTS.md](AGENTS.md)
- **Known pitfalls to avoid:** [docs/pitfalls.md](docs/pitfalls.md)
- **How to add features cleanly:** [docs/extending.md](docs/extending.md)
- **Build prerequisites & harnesses:** [docs/development.md](docs/development.md) (check `rustc --version` and `cargo --version` report **`1.99.1+`** per [docs/development.md#prerequisites](docs/development.md#prerequisites), then build with `cargo build --release -p curvebook-cli` or `cargo build --release -p curvebook`)
- **Architecture, formats & protocols:** [docs/architecture.md](docs/architecture.md) · [docs/command-ids.md](docs/command-ids.md) · [docs/commands.md](docs/commands.md) · [docs/file-formats.md](docs/file-formats.md) · [docs/licences.md](docs/licences.md) · [docs/mcp.md](docs/mcp.md) · [docs/control-protocol.md](docs/control-protocol.md) · [docs/implementation/scripting-and-automation.md](docs/implementation/scripting-and-automation.md)
- **Scientific & UI specifications:** [docs/implementation/data-tables-and-transforms.md](docs/implementation/data-tables-and-transforms.md) · [docs/implementation/statistics-implementation.md](docs/implementation/statistics-implementation.md) · [docs/implementation/curve-fitting-implementation.md](docs/implementation/curve-fitting-implementation.md) · [docs/implementation/graphing-and-layouts.md](docs/implementation/graphing-and-layouts.md) · [docs/gui-workflows.md](docs/gui-workflows.md) · [docs/evidence/user-interface.md](docs/evidence/user-interface.md) · [docs/evidence/overview.md](docs/evidence/overview.md)
- **Current plan & claimable tasks (`R<m>.<n>`):** [docs/ROADMAP.md](docs/ROADMAP.md)
- **Live project status & metrics:** [docs/STATUS.md](docs/STATUS.md)
- **Documentation index & issues:** [docs/README.md](docs/README.md) · [Bug report](.github/ISSUE_TEMPLATE/bug_report.yml) · [Numerical result report](.github/ISSUE_TEMPLATE/numerical_result.yml) · [Feature request](.github/ISSUE_TEMPLATE/feature_request.yml)

---

## 2. Rules Every PR Must Respect

1. **Independent implementation and original design:** Never inspect the binaries, memory, or bundled assets of proprietary commercial statistical or curve-fitting applications or copy their code, wording, assets, or distinctive visual design. The [limited local JPG reference policy](docs/clean-room.md#limited-local-jpg-reference-policy) permits high-level workflow, information-hierarchy, and functional-organization observations from the designated existing frames, and its familiarity allowance permits matching where commands and regions are placed (never how they look); its provenance, handling, review, and verification restrictions apply. Never depend on or translate copyleft (`GPL-*`, `AGPL-*`, `LGPL-*`) code. Write everything in CurveBook's own words (`cargo xtask cleanroom` and `cargo xtask brands` verify this). Lowercase `.pzfx files` and `.prism files` naming is specifically allowed over clean-room and branding principles and should be preferred across user-facing documentation and GUI labels where appropriate, while bare or capitalised competitor product names and vendor-authored prose or sample files stay forbidden. See [docs/clean-room.md](docs/clean-room.md) for the full policy.
2. **Never crash:** Workspace clippy lints deny `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable`, and `unsafe_code`. Handle malformed files, empty selections, degenerate numerical inputs, and RPC/MCP calls via typed `Result` / `Option` errors and bounds-checked slices.
3. **Statistical rigor & `D1` oracles:** Every routine in `crates/math`, `crates/stats*`, `crates/fit*`, `crates/monte-carlo`, and `crates/transform*` must cite a peer-reviewed reference, document degenerate/edge cases, and validate against verified published/oracle datasets (such as NIST StRD) rather than unverified approximations.
4. **Assets & zero bundled fonts:** Every asset added to the repository needs a row in [ASSETS.md](ASSETS.md) (and [ATTRIBUTION.md](ATTRIBUTION.md) if third-party). Never commit `.ttf`, `.otf`, `.woff`, or `.woff2` files (`cargo xtask assets`).
5. **No `chrono` crate & no hardcoded prose counts:** Do not add `chrono` to `Cargo.toml` or hand-roll calendar math; use `std::time::SystemTime::UNIX_EPOCH` / `curvebook-platform` timestamps (see [AGENTS.md](AGENTS.md)). Never hardcode volatile counts (commands, tests, lines) in prose outside machine-checked/generated files (`docs/STATUS.md`, `docs/commands.md`).
6. **Permissive licences only:** New dependencies must conform to the allowlist in [docs/licences.md](docs/licences.md).

---

## 3. Claiming Work in `docs/ROADMAP.md`

1. Browse [docs/ROADMAP.md](docs/ROADMAP.md) for an unclaimed `Owner: open` task (`R<m>.<n>`), and check open PRs/issues so nobody duplicates work. Items marked `Owner: maintainers` are maintainer-steered foundation, security, or release tasks; ownership is never assigned to an individual handle as a permanent lock.
2. Claim the item first in `docs/ROADMAP.md` with a date (`Status: in progress — claimed: <handle>, YYYY-MM-DD, branch <branch-name>`) and/or a comment on an issue referencing its `R<m>.<n>` ID before branching.
3. Keep each PR focused on a single `R<m>.<n>` task unless splitting/grouping is explicitly planned in `docs/ROADMAP.md`.
4. If you step away before finishing, unclaim the task in `docs/ROADMAP.md` or on the issue and note partial findings cleanly.
5. **Claim expiry:** A comment-only or roadmap claim with no visible progress (no draft PR or pushed commits) expires after **24 hours** for automated agents (**48 hours** for human contributors working offline on statistical or oracle verification). An open draft PR or pushed branch holds a claim for **7 days** of inactivity, after which a maintainer may release it.
6. **Settling duplicate PRs:** If two PRs solve the same issue or roadmap item, maintainers decide which to keep using four questions:
   1. Did one contributor claim first and stay within the expiry window?
   2. Which PR has the smaller, cleaner, better-scoped diff?
   3. Which PR has stronger verification (`D1` oracles, five-stage GUI workflow tests, edge-case coverage)?
   4. Which PR needs fewer review rounds to reach merge-ready quality?
   When reusing tests or ideas from the closed PR, credit that contributor in the merge commit.

---

## 4. Branching, Editing & Pull Requests

1. **Read first:** [AGENTS.md](AGENTS.md), [docs/pitfalls.md](docs/pitfalls.md), [docs/pitfalls-engineering.md](docs/pitfalls-engineering.md), [docs/extending.md](docs/extending.md), and the relevant task guide listed in `AGENTS.md`.
2. **Branch & worktree isolation:** Never make code changes directly on `main` unless explicitly directed. Create a dedicated branch and isolated `git worktree` inside the repo (e.g. `.cb-worktrees/<task-name>`), or continue working in the current checkout if it is already a task-specific feature branch/worktree, and remove the worktree once integrated. Only the user or a designated integrator merges into `main`. Prefix branch names with one of `feature/`, `bugfix/`, `hotfix/`, `refactor/`, `docs/`, `test/`, `chore/`, or `audit/` and include the roadmap ID (`R<m>.<n>`):
   ```sh
   git checkout -b feature/R0.10-atomic-platform-writes
   ```
3. **Regenerate derived files when touching source registries/schemas:**
   - UI commands (`UI_COMMANDS`) -> `cargo xtask ui-commands`
   - Engine / UI command catalog -> `cargo xtask commands`
   - Persisted schemas -> `cargo xtask schemas`
   - Windows icons -> `cargo xtask ico`
4. **Pull request title & merge policy:** **All merges into `main` must be squash merges** (GitHub squash PRs or local integrator `git merge --squash`; no merge commits on `main`). Use a plain-English PR title **ending with `(R<m>.<n>)`**, for example:
   `Use atomic temp-and-rename saves via curvebook-platform (R0.10)`
   *(Replaces the legacy `M1.1: ...` title-prefix convention.)*
5. **Before you finish:** Fill out [.github/pull_request_template.md](.github/pull_request_template.md) honestly and pass `cargo xtask ci quick` (which runs every policy gate below, Clippy across changed packages and their workspace reverse dependents, and tests for directly modified packages; pass `--transitive` when verifying cross-crate API/wire changes locally):
   ```sh
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo xtask test
   cargo xtask layers
   cargo xtask assets
   cargo xtask brands
   cargo xtask cleanroom
   cargo xtask ui-commands --check
   cargo xtask secrets
   cargo xtask licenses
   cargo xtask telemetry
   cargo xtask workflows
   cargo xtask commands --check
   cargo xtask schemas --check
   cargo xtask docs-site --check
   cargo xtask citations
   cargo xtask status
   cargo xtask pending
   ```
   Or run `cargo xtask ci quick` for the policy gates, reverse-dependent Clippy, and direct-crate tests (with `--direct` for inner-loop iteration or `--transitive` for local reverse-dependent tests); hosted CI runs the full `cargo xtask ci` stages on every pull request.

### Fixing a reported bug

Bug reports arrive through the **Bug report** and **Wrong numerical result** issue templates, labelled `bug` (and `numerical` for wrong results).

1. **Triage:** a maintainer tries the reported steps. If the bug reproduces, add `confirmed`; if the steps are missing or do not reproduce it, add `needs-repro` and ask the reporter. Apply both labels by hand after reading the report, never on submission.
2. **Claim:** comment on the issue before branching. A fix that is not planned roadmap work needs no `R<m>.<n>` ID: branch as `bugfix/issue-<N>-short-slug` (or `hotfix/issue-<N>-short-slug`) and keep the PR to that one issue.
3. **Test first:** add a regression test named `issue_<N>_*` that fails before the fix (run red-first before implementing, or verified once with the fix temporarily reverted if the test was written or substantially rewritten afterwards). For a wrong numerical result, make it a `D1` oracle test that cites a published reference and documents its tolerance. Never loosen an existing oracle tolerance or reference value in a bug fix without explaining why under **Not verified** in the PR.
4. **Fix and verify:** fix the cause, then run `cargo xtask ci quick`. (Coding agents can follow [`.claude/skills/fix-issue/SKILL.md`](.claude/skills/fix-issue/SKILL.md).)
5. **Link:** put `Fixes #<N>` in the PR body and as a commit-message trailer; leave the issue number out of the PR title. Merging to `main` closes the issue and links the fixing commit.
6. **Tell the reporter:** when a release ships, the release checklist ([releasing.md](docs/release/releasing.md#4-closing-roadmap-items-after-release)) comments on each issue closed since the previous release.

### Auditing a slice

Trusted auditors review one slice of the codebase at a time and file an **Audit report** issue (title `Audit: Slice <N> (<name>)`, label `audit`). The report gives the commit reviewed and one checklist line per finding, each marked **verified** (confirmed with a concrete input or failing test) or **unverified** (suspected from reading). File a report even when you find nothing. Security problems go through [SECURITY.md](SECURITY.md), never into a report.

**Trusted auditors:** repository maintainers and the people listed here. Reports from anyone else are triaged as ordinary bug reports.

- `jsture` (maintainer)
- `pablobaceiredo` (contributor)

**Fixing findings:** follow [Fixing a reported bug](#fixing-a-reported-bug) steps 2–4 using the report's issue number, but write `Refs #<N>` instead of `Fixes #<N>` so the merge does not close the whole report. A maintainer ticks the finding once the fix lands and closes the report when every box is ticked or the remaining findings have their own issues.

**Slices.** Each slice is a set of folders and includes the tests for that code. A new file belongs to the slice that owns its folder; "rest of" means everything in that crate not claimed by an earlier slice.

| Slice | Name | Paths |
|---|---|---|
| 1 | Math & text | `crates/math`, `crates/text` |
| 2 | Stats: ANOVA | `crates/stats-anova` |
| 3 | Stats: group tests & regression | `crates/{stats, stats-core, stats-regression, stats-power}` |
| 4 | Stats: multivariate, categorical & survival | `crates/{stats-multivariate, stats-categorical, stats-survival}` |
| 5 | Fit: solver & results | `crates/fit`, `crates/monte-carlo` |
| 6 | Fit: model library & formulas | `crates/fit-models` |
| 7 | Transform | `crates/{transform, transform-core, transform-curve, transform-formula}` |
| 8 | Document model | `crates/doc` |
| 9 | File formats (incl. .pzfx and .prism files) | `crates/{format, format-core, format-pzfx, format-archive, format-xlsx}` |
| 10 | Engine commands | `crates/engine/src/cmd` |
| 11 | Engine core | rest of `crates/engine`, `crates/methods-report` |
| 12 | Charts | `crates/chart`, `crates/chart-core` |
| 13 | Rendering & platform | `crates/{render, svg, pdf, palette, platform}`, `apps/curvebook` |
| 14 | MCP & CLI | `crates/{mcp, tools}`, `apps/curvebook-cli` |
| 15 | GUI: analysis dialogs | `crates/ui-egui/src/egui_shell/{stats_modals, graph_modals, transform_modals, fit_modal, stat_anova_modal, power_studio, app_modals, dialog_actions.rs}` |
| 16 | GUI: data & results | `crates/ui-egui/src/egui_shell/{data_grid, results_view, canvas_view, inspect_bridge, center_stage, import_wizard}` |
| 17 | GUI: workspace layout | `crates/ui-egui/src/egui_shell/{trailing_studio, leading_dock, welcome_hub, top_chrome, top_chrome.rs, status_footer, portfolio_gallery}` |
| 18 | GUI: shell plumbing | rest of `crates/ui-egui/src/egui_shell` |
| 19 | GUI: outside the shell | rest of `crates/ui-egui`, `crates/{ui-kit, ui-nav, ui-os, i18n}` |
| 20 | Tooling & CI | `xtask`, `crates/testkit`, `.github`, `packaging` |

When folders are reorganized, update this table and the slice list in [`audit_report.yml`](.github/ISSUE_TEMPLATE/audit_report.yml) together.

---

## 5. AI Coding Agents

AI assistants working in this repository must read [AGENTS.md](AGENTS.md) and [CLAUDE.md](CLAUDE.md) (which pulls in [docs/pitfalls.md](docs/pitfalls.md)) before making edits, respect non-overlapping crate ownership (`CARGO_TARGET_DIR` isolation for parallel agents), and never invent unimplemented abstractions in docs or skip failed checks.

---

## 6. Licensing, Attribution & Security

- **Contributions:** All contributions are licensed under **`MIT OR Apache-2.0`** ([Cargo.toml](Cargo.toml)); see [docs/licences.md](docs/licences.md) for dependency and asset rules.
- **Contributor credits:** Never omit or remove existing credits in [`contributors/`](contributors/), [ATTRIBUTION.md](ATTRIBUTION.md), or [NOTICE](NOTICE). CurveBook builds its in-app **About -> Contributors** credit list from two tracked files:
  - [`contributors/people.toml`](contributors/people.toml): optional opt-in display overrides keyed by GitHub login (`real_name`, `display_name`, or `unlisted = true`). Never add another person's real name without their explicit consent via pull request.
  - [`contributors/contributors.json`](contributors/contributors.json): machine-generated contributor roster refreshed via `cargo xtask contributors` (run automatically by `.github/workflows/release.yml` prior to release builds).
- **Security issues:** Report vulnerabilities privately according to [SECURITY.md](SECURITY.md)—do not open public issues with exploit details.
