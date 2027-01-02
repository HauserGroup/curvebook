# 2027-01-02 · general-findings

**Now:** step 2 of 6, reproducing candidates · updated 15:16 · deadline 19:03
**So far:** 2 confirmed (CB-2119, CB-2120), 0 fixed
**Decisions for you:** none

Special class, set by the maintainer: general findings of bugs, hardening, performance and simplification (the four passes in [ledger.md](../ledger.md)), with priority on code added or changed in `v0.5.0..HEAD`. Findings get `CB-` numbers and full entries in the ledger, as the maintainer asked, instead of `F` numbers here.

This class has no single rule, so it has no single guard and no old commit to prove one on. Each fix instead carries a test that was seen to fail without the fix.

## Log
- 15:03 Started. Base is `4bd9e580d`. CI on `main` is green up to `7fa564012` and still running for the three newer commits. Open pull requests from earlier runs: 873 and 877.
- 15:07 Six read-only searchers started, one per area: numerics and fitting, statistics and methods text, figures and graphic export, engine and files, desktop/CLI/MCP, interface. Their reports count only once reproduced.
- 15:09 Probed the CLI directly: crop options refuse bad values, and common commands on 10,000 to 40,000 rows take under 1.5 s (estimation plot with 60,000 points 2.9 s, development build). No finding.
- 15:13 CB-2119 confirmed in Chrome: a recoloured point is missing from the SVG (4 of 5 points) and present in the PNG. CB-2120 confirmed in Chrome: a 6,000-point scatter exported at `target_width_pt` 700 has an empty plot.
- 15:16 Four of six searchers have reported. Their candidates are listed below as unverified.

## Candidates not yet reproduced

Reported by reading the code. A candidate becomes a finding, with a `CB-` number, only once a test or a run shows it.

- Figures: signed XY comparison averages mean, SD and N · caption says n = 3 for a mean/SD/N group · DOCX caption counts hidden brackets · exact values ignore the right axis and hidden points · exact values number rows from 0
- Statistics: Kaplan-Meier ignores the table's own status codes once any status option is set · one-sided methods text flips after a category reorder · Kaplan-Meier reference cohort with several status columns · reference denominator stated but not used · paired omissions counted twice · row-wise t test text with parentheses in a title
- Interface: linked axes keep a stale range · dropped image inserted twice · study design draft applied after a column insert · Kaplan-Meier cohort change keeps the old reference · formula chip inserted at an old caret · caption section recompiles the figure every frame · Restore Previous Draft loses parameter rules · equation function picker inserts on the wrong line
- Desktop: bulk recovery discard without confirmation · lost recovery lock names a button that is not shown · Save As in that dialog loops · no `xclip` fallback after `wl-copy` fails · a user's own control token file is swept · unused automatic pruning of kept recovery work

## Findings

Full entries are in [ledger.md](../ledger.md).

## Final report
