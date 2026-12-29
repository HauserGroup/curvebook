---
name: land-roadmap-item
description: Claim, implement, verify, and open a pull request for one CurveBook roadmap item (R<m>.<n>) end to end. Use when asked to pick up, implement, or land a roadmap item (for example "/land-roadmap-item R10.51" or "work on R16.25").
argument-hint: <R<m>.<n>>
---

# Land a Roadmap Item

This skill runs the roadmap workflow in `AGENTS.md` › Claiming & Git Workflow, `CONTRIBUTING.md` §3–4, and `docs/ci.md`. Those files are the policy; if this skill and they disagree, they win. The run ends when the pull request is open; only the user or a designated integrator merges into `main`.

The argument is the roadmap ID `R<m>.<n>`. If none was given, inspect `origin/main:docs/ROADMAP.md` (or `cargo xtask pending`) and ask which unclaimed `Owner: open` item to take.

## Steps

1. **Read the item from `origin/main`.** Run `git fetch origin main` and inspect `git show origin/main:docs/ROADMAP.md` for `R<m>.<n>`. Also check `gh pr list --state open --search "R<m>.<n>"` and recent `origin/main` commits. If the item is already done or claimed by another open PR, stop and tell the user.
2. **Make an isolated worktree.** Never edit `main` directly, and never place worktrees or scratch files under `/tmp` or `/private/tmp`:
   ```sh
   git worktree add .cb-worktrees/<slug> -b <prefix>/R<m>.<n>-<short-slug> origin/main
   cd .cb-worktrees/<slug>
   export CARGO_TARGET_DIR=/tmp/cb-slot-1   # pick a free slot from /tmp/cb-slot-1..3; add CARGO_INCREMENTAL=0 for one-shot gates
   ```
   Use a valid branch prefix (`feature/`, `bugfix/`, `hotfix/`, `refactor/`, `docs/`, `test/`, `chore/`, or `audit/`).
3. **Ensure pre-commit secret scanning is enabled.** Check `git config --get core.hooksPath`; if unset, enable `.githooks` with `git config core.hooksPath .githooks` (runs `cargo xtask secrets`).
4. **Claim the item.** Mark the claim in `docs/ROADMAP.md` before writing code (or release it if stopping early). Keep the PR scoped to this single `R<m>.<n>` item.
5. **Read task-specific guides.** Read `docs/pitfalls.md`, the relevant topic section of `docs/pitfalls-engineering.md`, and any task guide listed in `AGENTS.md` › "Before You Start — Read by Task" (e.g. `docs/extending.md`, `docs/clean-room.md`, `docs/development.md`).
6. **Implement and regenerate derived files.**
   - Route document/analysis/graph mutations through `curvebook-engine` (`Session::execute`), keep shipped code panic-free and `unsafe`-free, and cite `D1` references/oracles for `crates/{math,stats*,fit*,monte-carlo,transform*}`.
   - Check every applicable row of the [all-entry-points fan-out checklist](#all-entry-points-fan-out-checklist) below so changes do not leave sibling entry points behind.
   - Whenever a registry or schema changes, regenerate derived files (`cargo xtask commands`, `cargo xtask schemas`) in the same commit (`UI_COMMANDS` is single-sourced in `crates/ui-nav` with no codegen step).
   - Add earned tests in the owning crate's single general integration suite (`tests/<crate>_suite/main.rs` or `tests/core_suite/main.rs`), never wave- or audit-named test files.
7. **Verify.** Iterate with `cargo xtask ci quick --direct`; before opening the PR, run `cargo xtask ci quick` (add `--transitive` for cross-crate API/wire/schema changes, and `cargo xtask workflows` if `.github/workflows/` changed). Update `docs/STATUS.md` accurately, and in `docs/ROADMAP.md` change only this item's section (mark it `Status: done — <PR>`); leave the Baseline line, the Order and dependencies table, and removal of finished items to the maintainer's roadmap-tidy PR (ROADMAP "How to use this file" §4).
8. **Commit, push, and open the PR.**
   - Run `git branch --show-current` and `git status` before committing.
   - Ask the user before pushing unless they already instructed you to open the PR.
   - Push by branch name (`git push -u origin <branch>`) and open the PR with `gh pr create`, using a plain-English title ending in `(R<m>.<n>)` and filling in `.github/pull_request_template.md` (**What changed**, exact commands under **Verified**, and anything skipped under **Not verified**).
9. **Clean up when done.** Report the PR URL, summary, and verification results. After the PR merges, remove the worktree (`git worktree remove .cb-worktrees/<slug>`) and prune retired `/tmp/cb-slot-*` caches if no longer needed.

## All-entry-points fan-out checklist

When a change touches any of the areas below, audit every listed entry point in the same PR rather than updating only one caller:

| Surface | Entry points to check together |
|---|---|
| **Statistical options & methods** | Stat/option enum variants + `stats_modals` + `methods_report` + engine params |
| **Data ingestion & parsing** | Typed edit + paste + `importCsv` + `pasteLink` + tidy-long + plate-map + `.pzfx`/`.prism` import |
| **Save & export paths** | Desktop UI + CLI + headless MCP + live-attach MCP save/export |
| **Project & link lifecycle** | Direct edit + refresh + archetype conversion + retarget + merge + save/reload |
| **User docs & defaults** | Code schemas/registries (`CLI_COMMANDS`, `preferences_schema()`, `CommandSpec`, MCP catalog, `ALL_STATISTICAL_DEFAULT_RATIONALES`) + `docs/reference/` (incl. `defaults.md` & owning **Defaults** tables) + `docs/privacy.html` / `skills/curvebook/SKILL.md` + `docs/release/unreleased-notes.md` |
