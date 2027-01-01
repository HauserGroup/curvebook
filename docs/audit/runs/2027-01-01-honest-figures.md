# 2027-01-01 · honest-figures

**Now:** stopped at the user's request, in step 3 of 6 (prove the guard) · updated 18:45 · deadline was 22:06
**So far:** guard written; it catches 14 of the 18 known bugs on the old commits; nothing fixed yet
**Decisions for you:** none yet

Scope: surfaces, commands, schemas and UI added or changed in `v0.5.0..HEAD` first.

## Log
- 18:06 Started (`Fri Jan  1 18:06:06 CET 2027`). Deadline 22:06 (4 hours).
- 18:07 `origin/main` is `00356144e`. CI on `main` is red ([run 53167924060](https://github.com/HauserGroup/curvebook/actions/runs/53167924060)): rustdoc links to private items in `curvebook-math`. Unrelated, not touched.
- 18:07 No open `bugfix/run-*` pull requests. Created the run worktree and proof worktrees at `2b4a344b1` and `ce0a6c415`.
- 18:31 First full guard runs on today's code.
- 18:39 Guard mistakes removed: 12 of 16 tests pass on today's code.
- 18:41 Proof run on both old commits: 14 of 18 known bugs caught.
- 18:42 Added cases for the missed bugs: 10 of 16 tests pass on today's code. The proof has not been repeated with them.
- 18:43 The user asked to commit and push everything as it is, with a handoff.
- 18:45 The user stopped the run. Removed the two proof worktrees and this run's build folders.

## Handoff

**State.** Work in progress: no production code is changed, and no pull request is open. The guard is in `crates/engine/tests/core_suite/honest_figures/`. It is not registered in `core_suite/main.rs`, because it still fails. `crates/engine/tests/hf_scratch/main.rs` is a temporary runner:

```bash
cargo test --offline --locked -p curvebook-engine --test hf_scratch -- --skip dump
```

On today's code this gives 10 passed and 6 failed in about 12 s.

**Proof** (18:41 version of the guard; `grouped.aligned_dot` replaced by `grouped.interleaved`, which the old commits have):

| Commit | Caught | Not caught |
|---|---|---|
| `2b4a344b1` | CB-1540, 1710, 1711, 1712, 1716, 1717, 1733, 1734, 1744, 1746, 1851 | CB-1539, 1541, 1743 |
| `ce0a6c415` | CB-2009, 2019, 2020 | CB-2022 |

- CB-1539: the page overlap test looks for the code `inlay_overlap`, but a legend over data gives `inlay_overlaps_data`. This is also why the test fails today.
- CB-1541, 1743, 2022: cases were added after the proof run (window 0-10 and 60-100, data set "wide spread", marker-and-line series). Not yet run on the old commits.

**Candidate findings on today's code** (seen in guard output; no separate smallest case yet, so no `F` numbers):
1. Bars whose value is off the axis leave a sliver of up to 0.5 pt at the axis edge (column, grouped, multiple variables, horizontal). Start in `render_bar_item_oriented`.
2. A violin whose values are all off the axis draws a median line at the axis edge. Start in `render_violin_obs`, branch `profile.len() < 2`.
3. Before-after points outside the axis are left out without a warning.
4. A histogram curve leaves out bins outside the X axis without a warning.
5. A survival curve loses the visible part of a drop that starts above the percent axis.
6. `ScientificE` tick labels on 1000000 to 1000002 name the wrong value: 1000000.5 reads `1.000000e6`.

**Not sorted yet** (bug or guard mistake):
- Lost lines with "wide spread" data on broken axes (column, multiple variables).
- One raincloud symbol drawn in an axis gap.
- Three shared legend pairs. For red circle and red square the page draws both series as circles, so the legend matches the page, but the chosen square is gone.

**Next:**
1. Fix the overlap code, sort the three items above and repeat the proof.
2. Cover the surfaces added since v0.5.0. None has its own case yet: forest, residual and estimation plots, captions, nested data, point overlays.
3. Number, fix and test the findings, then do steps 5 and 6.
4. Before a pull request: delete `hf_scratch/` and `debug_scene` in `axis_window.rs`, put the limit of 400 printed items in `mod.rs` back to 40, make `axis_window` private, register the module in `core_suite/main.rs`.

**Not run:** `cargo fmt`, clippy, `cargo xtask ci quick`, the existing test suites.

**Left on this machine:** only the run worktree `.cb-worktrees/run-2027-01-01-honest-figures`. To repeat the proof, make new worktrees at the two commits and copy the guard and `hf_scratch/` into them.

## Findings

None numbered yet; see the candidates in the handoff.

## Final report

Not written: the run was stopped before step 4.
