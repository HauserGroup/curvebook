# Improvement run

Instructions for an agent that improves CurveBook for a limited time, started by the maintainer with `/goal`. Nothing here runs on its own.

A run does not look for as many bugs as possible. It takes **one class of bug**, builds a **guard** (an automated test that catches the whole class), proves the guard on old code where the bugs are known, and fixes what it finds today. [AGENTS.md](../../AGENTS.md) always applies and wins over this file.

## Starting a run

Paste this in a new session, with your own time and class:

```text
/goal Do one improvement run as described in docs/audit/GOAL.md. Time: 3 hours. Class: next. Report as you go, in this conversation and in the run file, as that file describes. The goal is met only when the final report is printed in this conversation with every line filled in. The run must stop at the deadline it prints at the start, even if work is left; the report then says what is left.
```

- **Time** is a limit, not a target. Without one, use 2 hours.
- **Class** is `next` or a name from [classes.md](classes.md). `next` is the first `open` row there that no open pull request from an earlier run already covers.
- **To follow a run**, read the conversation or open its file in [runs/](runs/README.md). Both are current at all times.
- To stop early, write "stop and report". `/goal clear` ends the run without a report.

## What starting a run allows

| Allowed without asking | Never in a run |
|---|---|
| Create worktrees and branches for this run | Merge, force-push, release, or delete other branches |
| Commit to those branches and push them | Post or comment on issues |
| Open **draft** pull requests | Work on a second class, or on unrelated bugs |

Do not stop to ask questions. Put anything that needs the maintainer under **Decisions for you** in the report and carry on with the rest. That includes every change to:

- a statistical method, a default, a file format, or how the interface behaves beyond restoring what was intended
- `xtask/`, `.github/`, dependencies, `AGENTS.md`, or this file
- an existing test's expected value or tolerance

A possible security hole goes to the maintainer as [SECURITY.md](../../SECURITY.md) says. Keep its details out of commits, pull requests and the run file, because the repository is public.

## Reporting as you go

The maintainer must be able to look in at any moment and see what is happening, what has been found, and what comes next. Report each thing when it happens. Never save results for the end: a run that is cut off must leave behind everything it learned.

**When:** at each event below, and at least every 20 minutes. Before a long build or test, say what you are waiting for and how long it should take.

| Event | Report |
|---|---|
| Run starts | Start, deadline, class, state of `main` |
| A step starts or ends | What it gave, and what comes next |
| The guard catches or misses a known bug | Which one, with the output |
| A finding is verified | Number, severity, what the user sees, the smallest case |
| A fix works, or an attempt fails | What changed or what was tried |
| The plan changes, or something is dropped | Why |
| A decision for the maintainer comes up | The question, at once |

**Where:** the same news goes to two places.

1. **The conversation**, as one or two plain sentences that start with the clock time. Someone who has not followed the run must understand them:
   `14:35 F2 (P1): sorting a grouped table moves the bracket to another pair. Fixing the shared cause next. 1 h 25 min left.`
2. **The run file.** Update its status block, and add a line to its log. Commit after each finding and each step, and push at the end of each step.

The run file has this form:

```markdown
# <date> · <class>

**Now:** step 4 of 6, fixing F2 · updated 14:35 · deadline 16:00
**So far:** guard proven (5 of 7 known bugs) · 3 found, 1 fixed
**Decisions for you:** 1. <question> (or "none")

## Log
- 13:02 Started. `main` is green.
- 13:40 Guard catches CB-1640 and CB-1641 on `2b4a344b1`; misses CB-1642.

## Findings
### F1: <what the user sees>
Severity, location, smallest case, state (open, fixed, left and why).

## Final report
```

The status block is overwritten. The log is only added to: correct a wrong line with a new one.

## Keeping time and evidence

The model that judges the goal sees only the conversation, not files or commands. The run therefore proves its progress there:

1. **At the start**, run `date`, work out the deadline, and report both. If the session is resumed or its history is shortened, read the run file first and keep its deadline; never restart the clock.
2. **At each report**, take the time from `date`, never from a guess.
3. **Print real output** for each proof and check: the command, the number of tests that ran, and the result. A summary without output does not count.

Plan for about half the time on steps 2 and 3, and keep the last fifth for steps 5 and 6. Past that point, start nothing new. If the plan's usage limit is reached, stop; never continue on paid credits.

## Steps

### 1. Set up

- Fetch `origin/main`. Stop with a report if three or more pull requests from earlier runs are still open (`gh pr list --search "head:bugfix/run-"`): they need review more than they need company.
- Check whether CI on `main` is green. If it is red, note the failing run and do not try to fix it.
- Make a worktree `.cb-worktrees/run-<date>` on a branch `bugfix/run-<date>-<class>` from `origin/main`.
- Create the run file `docs/audit/runs/<date>-<class>.md` in the form shown above, and commit it before any other work.
- Use a private build folder, `CARGO_TARGET_DIR=/tmp/cb-run-<date>`, with `CARGO_INCREMENTAL=0`. Other sessions overwrite the shared slots.

### 2. Build the guard

- Start from the class's rule in [classes.md](classes.md). Sharpen it until a program can check it.
- Generate many cases instead of listing the known ones. A guard that only repeats old bugs will miss their siblings.
- Extend the existing test named in the class row. Add no new test binary, `xtask` command or dependency.
- Go through public commands (`Session::execute` with JSON) and compare what a user would see, such as group names, not internal positions. Such a guard also compiles against old code.
- Keep the guard's normal run under about a minute, and make failures repeatable.

### 3. Prove the guard

Run it on the commit in the class row, from before the known bugs were fixed:

```sh
git worktree add --detach .cb-worktrees/proof-<date> <before-commit>
# copy the guard in, and register a new file in the suite's main.rs
CARGO_TARGET_DIR=/tmp/cb-run-<date>-proof CARGO_INCREMENTAL=0 \
  cargo test --locked -p <crate> --test <suite> <guard name>
```

- **It counts only if the guard ran and failed for the right reason.** "0 tests" or a compile error proves nothing. A file missing from `main.rs` gives a clean-looking run of 0 tests.
- Copy shared helpers from `tests/common/` as well, and remove fields that the old code does not have. Change only what the compiler rejects, never what the guard checks.
- Read each failure message. "High" where "Vehicle" was chosen is a catch; "invalid parameter" for an option added later is not.
- A first build of the engine tests took about 2.5 minutes in a trial, and a repeat under one.
- Report each known bug as caught or missed. Improve the guard for the ones it missed.
- Once it is proven, push and open the draft pull request, so that the run can be followed there too.
- If it still misses more than half after two improvements, stop building. Report that the approach did not work for this class; that is a useful result.

### 4. Run it on today's code and fix

- Every failure is a finding. Number them `F1`, `F2` and so on in the run file; do not use `CB-` numbers. Give severity as in [ledger.md](ledger.md), what the user sees, and the smallest case that shows it.
- Fix the shared cause, then look for the same fault in every other entry point.
- Leave a finding unfixed if it needs a decision from the list above, or after two failed attempts. Record it as a strict expected failure that names the finding, so the guard still passes and complains once the bug is gone.
- If nothing fails, the guard is still worth a pull request.

### 5. Have it checked

Start two fresh agents. Tell neither what you think of the work.

- **Reviewer:** gets the diff and the class's rule. Its task is to break the fix: missed entry points, new faults, tests that would pass without the fix.
- **Blind searcher:** gets only the rule and the code, not the guard or the findings. Its task is to find one violation in 20 minutes. If it finds a real one, the guard has a gap: close it if time allows, otherwise report it.

Reproduce what they report before acting on it. Then run `cargo xtask ci quick`.

### 6. Hand over

- Update the class's row in [classes.md](classes.md), then commit and push.
- Complete the draft pull request, or open it now if step 3 did not: one for the whole run, with the guard, the fixes, the run file and the updated row. Fill in the template, and link the run file.
- Remove the proof worktree and this run's build folders in `/tmp`.
- Write the final report into the run file from what is already there, commit and push it, and print it in the conversation. It holds nothing that was not reported earlier.

## Final report

```text
IMPROVEMENT RUN <date> · class <name>
Started / deadline / ended:
Result: <one sentence for someone who has not followed the run>
Guard: <test name> · cases per run · seconds
Proof on old code: <n> of <m> known bugs caught · missed: <ids and why>
Found today: <n>, by severity · fixed <n> · left <n>
Blind search: <what it found, or "nothing in 20 minutes">
Checks: <command and result; what was not run>
Pull request: <link, or why there is none>
Decisions for you: <numbered, each answerable in a few words, or "none">
Not done: <what is left, or "nothing">
Next class: <name>
```
