# 2027-01-02 · general-findings

**Now:** step 2 of 6, searching · updated 15:10 · deadline 19:03
**So far:** nothing found yet
**Decisions for you:** none

Special class, set by the maintainer: general findings of bugs, hardening, performance and simplification (the four passes in [ledger.md](../ledger.md)), with priority on code added or changed in `v0.5.0..HEAD`. Findings get `CB-` numbers and full entries in the ledger, as the maintainer asked, instead of `F` numbers here.

This class has no single rule, so it has no single guard and no old commit to prove one on. Each fix instead carries a test that was seen to fail without the fix.

## Log
- 15:03 Started. Base is `4bd9e580d`. CI on `main` is green up to `7fa564012` and still running for the three newer commits. Open pull requests from earlier runs: 873 and 877.
- 15:07 Six read-only searchers started, one per area: numerics and fitting, statistics and methods text, figures and graphic export, engine and files, desktop/CLI/MCP, interface. Their reports count only once reproduced.
- 15:09 Probed the CLI directly: crop options refuse bad values, and common commands on 10,000 to 40,000 rows take under 1.5 s (estimation plot with 60,000 points 2.9 s, development build). No finding.

## Findings

Full entries are in [ledger.md](../ledger.md).

## Final report
