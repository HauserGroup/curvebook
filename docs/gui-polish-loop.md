# GUI polish loop (contributors and coding agents)

> **Who this page is for.** Contributors and coding agents making visual or interaction changes to the desktop GUI. This is an internal Tier 3 page; it is not published to the documentation site.

Polishing the GUI is a tight loop: look at the screen, change the code, rebuild, look again. [`scripts/gui-loop/gui_loop.py`](../scripts/gui-loop/gui_loop.py) makes each turn of that loop one or two commands and makes every screenshot comparable with the last one. It drives the live app over the loopback [control protocol](control-protocol.md), so an agent can see and operate the window without anyone sending it screenshots.

The rules for *what* good looks like are in [`design-language.md`](design-language.md) (visual tokens and scales), [`interface-design.md`](interface-design.md) (behaviour, wording, and the U1–U12 usability review), and the [GUI layout spec](implementation/gui-layout-spec.md). This page covers only *how* to iterate.

## What the helper does

- **`up`** builds `curvebook` and `curvebook-cli` (debug by default) into `CARGO_TARGET_DIR` (default `/tmp/cb-slot-1`), quits any previous instance, and launches `curvebook --control 9123 --portable-dir log/gui-loop/profile` with `--window` when a display is available. It then seeds the fixture project from [`scripts/gui-loop/seed.ndjson`](../scripts/gui-loop/seed.ndjson) as one atomic `command.batch`.
- **`shot [name]`** saves a PNG to `log/gui-loop/shots/<HHMMSS>-<name>-<target>.png` and prints its absolute path.
- **`inspect [scope]`** prints the `ui.inspect` widget tree (widget IDs, enabled state, and bounds with `--bounds`).
- **`call <method> [json]`** sends any control method, for example `ui.invoke_menu`, `ui.pointer_gesture`, `ui.type_text`, `ui.press_key`, or `ui.switch_tab`.
- **`down`** quits the instance.
- **`mcp`** runs `curvebook-cli mcp --control-port 9123` with the same token; the repository's [`.mcp.json`](../.mcp.json) uses it.

All state stays in the gitignored `log/gui-loop/` folder. That includes a persistent development token (mode `0600`) that both the app and the MCP bridge read. The `profile/` folder isolates preferences from your real profile. Each `up` deletes the recovery autosave, so every launch starts from the same fixture. Pass `--keep-recovery` to keep the previous session instead, or `--fresh-profile` to start from first-run state. Run `python3 scripts/gui-loop/gui_loop.py <command> --help` for every flag.

## One-time setup

1. Work in a worktree on a branch (`.cb-worktrees/<task>`), as for any change.
2. Run the loop from a terminal **inside your desktop session**, so `DISPLAY` or `WAYLAND_DISPLAY` is set and the window opens where you can see it. Without a display, `up` falls back to a headless app. Screenshots still work, because they are drawn off-screen, but nobody can watch or click.
3. For an agent, start the agent session from the worktree root so it picks up `.mcp.json` (approve the `curvebook-gui` server when asked). After connecting, the agent must call `enable_toolset` with `{"group": "gui", "enabled": true}` before the `ui_*` tools appear ([`mcp.md`](mcp.md)). The MCP bridge opens a new connection for every call, so it keeps working across app restarts.

## The loop

```sh
python3 scripts/gui-loop/gui_loop.py up --select g-xy      # build, launch, seed, open the XY graph
python3 scripts/gui-loop/gui_loop.py shot before           # baseline
# ...edit crates/ui-egui (or chart/render)...
python3 scripts/gui-loop/gui_loop.py up --select g-xy      # rebuild and relaunch on the same fixture
python3 scripts/gui-loop/gui_loop.py shot after            # compare with the baseline
```

The fixture sheet IDs are `col1` and `xy1` (data), `res-anova` and `res-fit` (results), and `g-col` and `g-xy` (graphs). Use `shot <name> --select <sheet_id>` to switch to a sheet before the capture. Add `--target workspace|canvas|dialog` to crop the shot. Screens that need different data get new lines in `seed.ndjson`, or `up --seed <file>`, or `up --open <project.curvebook>`. To reach a dialog, use `call` and then `shot --target dialog`. For example, `call ui.switch_tab '{"sheet_id": "xy1"}'` followed by `call ui.invoke_menu '{"path": ["Analyze", "Analyze..."]}'` opens the Analyze Data dialog for the XY table. Menu commands act on the active sheet and fail with an error when they do not apply to it.

There is no hot reload. A debug relink keeps each turn of the loop short. Use `--release` only when judging animation smoothness or input latency.

## Know the limits

- **Screenshots are drawn in software.** `ui.screenshot` renders the egui shapes with the CPU rasterizer, not the `wgpu` framebuffer. Antialiasing, font hinting, HiDPI scaling, and native menus can differ slightly from the real window. Make the final judgement of those against the real window, by eye or with computer use.
- **Control input is agent-harness input.** `call ui.*` and the MCP `ui_*` tools act on semantic widget IDs. They are fine for reaching a state to look at. They never count as evidence that a person can operate the GUI ([Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). Pin behaviour fixes with tests in the owning module or a five-stage `WorkflowRun` test ([`extending.md`](extending.md#writing-a-workflow-test)), not with this helper.
- **Screenshots are scratch.** `log/` is never committed. The published images in `docs/images/` are regenerated only by `cargo xtask screenshots`.

## Finishing a polish change

Run the scoped gates while iterating (`cargo xtask ci quick --direct`, plus the `ui-egui` tests for the surface you changed) and `cargo xtask ci quick` before opening the PR. Attach the final before and after shots to the PR description when they help the reviewer.
