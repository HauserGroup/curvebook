# Desktop, Interop, and Editor Engineering Notes

> **Tier 3 internal engineering notes (unpublished).** Captured `2026-12-30` from a cross-project engineering review of pure-Rust `egui` / `wgpu` desktop spreadsheet architectures. Every recommendation is written as an independent CurveBook requirement against CurveBook's actual files and roadmap items (`R30.9`, `R24.2`, `R31.9`, `R37.5`); any new crates.io dependency must still clear [`docs/licences.md`](../licences.md) and [`deny.toml`](../../deny.toml).

---

## 1. macOS Finder Open-File, Dock Quit, and Native Window Menu

### 1.1 Unblocking `R30.9` under `#![forbid(unsafe_code)]`

- **Current state:** [`docs/ROADMAP.md`](../ROADMAP.md#r309-macos-finder-open-file-delegate-binding-blocked-upstream) (`R30.9`) and [`apps/curvebook/src/os_open_file.rs`](../../apps/curvebook/src/os_open_file.rs) treat native macOS Finder double-click / **Open With** / Dock drop as blocked on upstream `winit` / `eframe` because `winit` owns `NSApplicationDelegate` and declaring an Objective-C delegate requires `unsafe`.
- **Candidate safe path:** Instead of replacing `winit`'s `NSApplicationDelegate`, register an `NSAppleEventManager` handler for `kAEOpenDocuments` (`'odoc'`) and `kAEQuitApplication` **before** `eframe::run_native` starts so the launch-time Finder event is captured too. The `MIT OR Apache-2.0` registry crate `fmv-macos-events` (pin exact version after source audit) wraps this behind a safe main-thread API (`Registration::install()` + `Inbox` with a repaint wake hook).
- **Wiring into CurveBook:** Drain `Inbox` on every `step_logic` pass directly into CurveBook's existing [`OsOpenFileQueue`](../../apps/curvebook/src/os_open_file.rs) / `drain_os_open_files` path.
- **Dock Quit activation:** When `kAEQuitApplication` arrives while CurveBook is hidden or minimized behind other apps and triggers the unsaved-changes confirmation dialog, `ViewportCommand::Focus` alone may not surface a minimized or hidden macOS app. Use safe `objc2` / `objc2-app-kit` calls (already present in `Cargo.lock` via `muda` and `winit`) to `unhide`, `deminiaturize` minimized windows, activate the app, and call `requestUserAttention(CriticalRequest)` if activation does not take foreground immediately.

### 1.2 macOS `Window` Menu Registration and Main-Thread AppKit Test

- **Current state:** [`apps/curvebook/src/mac_menu.rs`](../../apps/curvebook/src/mac_menu.rs) builds the `Window` submenu (`menu.window`) and calls `menu.init_for_nsapp()`, but never calls `set_as_windows_menu_for_nsapp()` on that submenu.
- **Improvement:** Call `win_sub.set_as_windows_menu_for_nsapp()` immediately after `menu.init_for_nsapp()` so macOS automatically attaches native window-tiling entries (*Move & Resize*, *Fill*, *Center*), system tiling shortcuts (`Fn+Ctrl+arrows`, `Fn+F`), and open-window tracking to CurveBook's **Window** menu.
- **Verification:** Add a `cfg(target_os = "macos")`, `harness = false` integration test (running on the real main thread) that installs CurveBook's `muda` menu bar and reads back `NSApplication::mainMenu()` and `NSApplication::windowsMenu()` via `objc2-app-kit` to verify top-level menu order and `windowsMenu` registration against real AppKit state.

### 1.3 macOS AccessKit Teardown Check

- On macOS with AccessKit enabled, some `eframe` builds have hit an AppKit KVO exception (`-[_NSTouchBarFinderObservation invalidate]`) during window teardown when AccessKit restores the content view class. Before adding any exit workaround, test interactive quit (`Cmd+Q`, Dock Quit, close button) on physical macOS with stock `egui 0.38` + AccessKit active; only adopt an explicit mitigation if the teardown crash reproduces on `0.38`.

---

## 2. Desktop `wgpu` Startup and Host-Font Validation Hardening

CurveBook already implements `Dx12Compiler::Fxc`, Windows Vulkan avoidance, Linux DRM compositor matching, and a crash-safe persistent `gpu-startup-state.json` sentinel with `FirstFrameHangGuard` in [`apps/curvebook/src/gui_window/gpu_startup.rs`](../../apps/curvebook/src/gui_window/gpu_startup.rs) and [`apps/curvebook/src/gui_window/scale_and_app.rs`](../../apps/curvebook/src/gui_window/scale_and_app.rs). Three targeted hardenings remain worthwhile:

1. **Intel Mac `wgpu` indirect-call validation abort:** Inside `request_device`, `wgpu` compiles compute shaders for indirect-call validation. On older Intel Macs (for example Iris 5100), Metal's shader compiler can abort (`Compiler encountered an internal error`), losing the device before frame 1. Because CurveBook issues no indirect GPU draws or dispatches, stripping `InstanceFlags::VALIDATION_INDIRECT_CALL` on `macos && x86_64` (while preserving `WGPU_VALIDATION_INDIRECT_CALL=1` via `.with_env()`) avoids an unnecessary first-launch crash and step-down to `MacOsGlow`.
2. **Windows hardware OpenGL ahead of CPU WARP:** CurveBook's Windows ladder currently steps `Dx12Hardware -> Dx12Warp -> Gl -> Vulkan`. On machines with an OpenGL driver whose GPU lacks DX12 support or fails `required_limits`, probing DX12 adapters up front (`required.check_limits(&adapter.limits())`) and preferring `Backends::GL` (or `Backends::DX12 | Backends::GL` when only WARP is present) keeps rendering on hardware OpenGL instead of falling directly to slow CPU WARP. An in-process retry on startup graphics failure (`DX12 <-> GL`, never Vulkan by default) also avoids making the user relaunch twice.
3. **Final `skrifa` `charmap().has_map()` font sweep:** [`crates/ui-egui/src/egui_shell/fonts/assembly.rs`](../../crates/ui-egui/src/egui_shell/fonts/assembly.rs) already validates faces through [`sfnt_face_has_vector_outlines`](../../crates/text/src/metrics/sfnt_parse.rs) (blocking macOS `hvgl`-only faces). Extending that gate with `font.charmap().has_map()` rejects truncated or broken faces that parse headers but map no characters, and running a final `drop_unparseable_fonts(&mut egui::FontDefinitions)` pass immediately before `ctx.set_fonts(...)` closes edge paths such as CLI `--ttf` overrides in `scale_and_app.rs` so corrupt fonts can never panic `epaint`.

---

## 3. Data Interchange, Content Sniffing, CSV Export, and HTML Table Paste

### 3.1 Magic-Byte Content Sniffing and Encrypted-Workbook Detection

- **Current state:** [`crates/format/src/registry.rs`](../../crates/format/src/registry.rs) selects importers strictly by file extension (`importer_for_path`).
- **Improvement:** Sniff leading file bytes before trusting the extension:
  - Distinguish ZIP containers (`.curvebook`, `.prism`, `.xlsx`, `.ods`), OLE2 compound files (encrypted OOXML workbooks and legacy `.xls`), XML (`.pzfx`), and delimited text.
  - Lab instruments often emit TSV, CSV, or HTML tables with a `.xls` extension, and password-protected `.xlsx` files are OLE2 containers rather than ZIP archives. Content sniffing routes misnamed files cleanly and surfaces actionable errors (for example *"This workbook is password-protected"* instead of an opaque ZIP header failure).

### 3.2 Pure-Rust `.ods` (OpenDocument Spreadsheet) Import

- Academic and Linux laboratories frequently exchange LibreOffice Calc `.ods` spreadsheets. A pure-Rust `.ods` data importer reuses CurveBook's existing ZIP + `quick-xml` streaming infrastructure (`crates/format-core`, `crates/format-xlsx`) with bounded cell/text/merge budgets and zero new copyleft dependencies.

### 3.3 Conditional `sep=<char>` on CSV Export

- **Current state:** [`crates/format-core/src/csv/mod.rs`](../../crates/format-core/src/csv/mod.rs) parses a leading `sep=<char>` directive on import, while [`crates/format-core/src/csv/export.rs`](../../crates/format-core/src/csv/export.rs) never emits one.
- **Improvement:** Offer (or conditionally emit when round-trip fidelity requires it) a leading `sep=<delim>` line whenever auto-detection on the written CSV text would pick a different delimiter (for example semicolon-delimited European CSV with decimal commas, or a first row whose literal cell starts with `sep=`). Never emit `sep=` on `.tsv`/`.txt` exports where tabs are explicit.

### 3.4 HTML Table Clipboard Paste (`text/html` / `CF_HTML`)

- **Current state:** [`crates/ui-os/src/os_integration/clipboard/bundle.rs`](../../crates/ui-os/src/os_integration/clipboard/bundle.rs) writes `CF_HTML` when copying figures, while grid paste ([`crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs`](../../crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs)) reads plain text only.
- **Improvement:** Parse `text/html` / `CF_HTML` `<table>` payloads before falling back to plain text on grid paste. This preserves multi-line cell values, row/column structure, and spans when scientists copy tables directly from browsers, electronic lab notebooks, Google Sheets, or desktop spreadsheets.

---

## 4. Paginated Table Printing (`R24.2`)

[`docs/ROADMAP.md`](../ROADMAP.md#r242-sheet-freezing-figure-layouts-printing--lab-preferences-post-beta) (`R24.2`) tracks paginated `DataSheet` / `InfoSheet` / `ResultSheet` printing. Two clean-room architectural pieces keep it simple and headless-first:

1. **Single shared paper-size catalog:** Maintain one canonical paper-size table (for example in `curvebook-doc` or `curvebook-pdf`) mapping standard names and common aliases (`Letter` / `US Letter`, `A4`, `Legal`, `Tabloid`, `B5`, etc.) to exact dimensions in points, plus a nearest-size `for_size(width_pt, height_pt)` lookup within a 2 mm tolerance. Share this table across Print Setup UI, layout pages, and PDF export so page-size normalization never drifts.
2. **Headless pure-Rust grid pagination:** Compute page breaks, repeating header rows/columns, right-edge text-overflow expansion for unclipped headers/labels, and `from`/`to` page-range selection in an OS-free layout pass before emitting vector pages through `curvebook-pdf` (retaining CurveBook's full font-subsetting and vector typography pipeline).

---

## 5. Equation DSL Editor, Guarded LaTeX Layout, and Dependency Admission Gates

### 5.1 Pure-Function Syntax-Highlighted & Error-Underlined `egui` Code Editor (`R37.5`)

- **Current state:** [`crates/ui-egui/src/egui_shell/fit_modal/model_data.rs`](../../crates/ui-egui/src/egui_shell/fit_modal/model_data.rs) renders the custom equation DSL draft with a plain monospace `TextEdit::multiline(...).code_editor()`.
- **Improvement:** When investing in live equation-editor diagnostics (`R37.5`) or calculated-variable formulas (`crates/transform-formula`), pair the resilient parser with a small, dependency-free `egui` code editor built from pure functions:
  - Token-based syntax coloring (`Keyword`, `Function`/`Builtin`, `Parameter`, `Number`, `String`, `Comment`) derived from CurveBook's theme tokens (verified against WCAG contrast checks).
  - Byte-range error underlining (`Range<usize>` on char boundaries) that highlights the exact offending span reported by the DSL/formula parser.
  - In-order `Tab` / `Shift+Tab` indentation and `Enter` auto-indentation applied ahead of or in order with buffered typing events in the same frame so rapid keystrokes never drop or reorder.

### 5.2 Guarded LaTeX Math Layout (`RaTeX`) and Third-Party Parser Admission Gates

- **Optional future capability (`R31.9` / equation previews):** `curvebook-fit-models` already formats equations in TeX notation. If CurveBook later needs full typeset mathematical equations (fractions, radicals, stacked sums/integrals, matrices, or `mhchem` chemical formulas) on figures or fit modals, the pure-Rust, `MIT`-licensed `ratex-*` crates (`ratex-parser`, `ratex-layout`, `ratex-types`, `ratex-font`) lay out LaTeX into a backend-neutral display list (`Glyph`, `Rule`, `Path`) that paints identically to `egui`, `curvebook-render`, `curvebook-svg`, and `curvebook-pdf` without bundling KaTeX fonts.
- **Reusable dependency admission gate pattern:** Regardless of whether `ratex-*` is ever adopted, the admission-gate pattern is directly reusable whenever CurveBook evaluates any young third-party parser crate under its never-crash policy:
  1. Static audit of panic sites, `unsafe` usage, clocks, threads, and host I/O before adoption.
  2. One isolated wrapper crate (`L1`/`L2`) enforcing pre-parse DoS caps before calling the parser: source byte cap (for example `4 KiB`), nesting depth cap (for example `32`), macro-definition ban (`\def`, `\newcommand`, `\let` to stop exponential expansion), padded ragged-matrix cell cap, and output coordinate bounds.
  3. `catch_unwind` containment at the wrapper boundary returning a typed error.
  4. **Never parse during paint:** precompute and cache laid-out display lists on document/draft commit (with a per-commit total byte budget), so rendering paths read cached geometry only.
  5. A permanent deterministic fuzz + worst-case ReDoS timing gate test committed in the wrapper crate and re-run on every dependency version bump.

---

## 6. Canvas Zoom, Deterministic GUI Tests, and Corpus Diagnostics

1. **Reversible Ctrl+wheel zoom ladder:** [`crates/ui-egui/src/egui_shell/canvas_view.rs`](../../crates/ui-egui/src/egui_shell/canvas_view.rs) currently forwards raw `ui.input(|i| i.zoom_delta())` multiplicatively. Because `egui` eases scroll-wheel notches over multiple frames, multiplying rounded zoom factors per frame drifts (a notch in plus a notch out does not return cleanly to `100%`). Accumulating discrete wheel notches against a logarithmic ladder (~4 steps per doubling: `25, 30, 35, 42, 50, 60, 70, 85, 100, 120, 140, 170, 200, ...`, never skipping `100%`) while keeping continuous pinch-zoom separate makes wheel zooming predictable and reversible.
2. **Strict non-host-font `egui_kittest` harness:** Keeping `MissingGlyphPolicy::Panic` and explicit `check_accessibility()` assertions enabled in a shared headless test constructor that installs only pinned test fonts (never scanning host system fonts) catches unnamed widgets and missing glyphs deterministically in CI rather than depending on runner-installed fonts.
3. **Mismatch-signature grouping in batch corpus checks:** Grouping batch `.pzfx`/`.prism`/`.xlsx` verification mismatches by compact error signature (`expected_kind -> actual_kind` or root-cause tag) makes it easy to spot a single underlying bug across hundreds of corpus files.

---

## 7. Non-Goals and Existing CurveBook Strengths

Avoid adopting patterns that conflict with CurveBook's invariants or duplicate stronger existing implementations:

- **Stay on stock crates.io `egui` / `eframe` / `winit`:** Do not introduce git forks of `egui`/`winit` or external framework git dependencies; preserve CurveBook's registry-only `deny.toml` policy and clean `cargo xtask layers` boundary.
- **Keep CurveBook's stricter safety and time rules:** Maintain workspace-wide `unwrap_used`/`expect_used`/`panic`/`string_slice` denies and the `no chrono` policy (`AGENTS.md` §1).
- **Keep CurveBook's stronger typography and vector pipeline:** CurveBook already uses `harfrust`, `unicode-bidi`, `vello_cpu`, and `subsetter` for real complex-script shaping and embedded PDF font subsetting.
- **Already solved in CurveBook (no rework needed):** HMAC-SHA256 `--control` challenge-response authentication ([`auth_protocol.rs`](../../crates/ui-egui/src/control_io/transport/auth_protocol.rs)), CoW undo snapshots with retained-cell budgets ([`undo.rs`](../../crates/engine/src/undo.rs)), `Session::execute` panic-guard rollback ([`crates/engine/src/lib.rs`](../../crates/engine/src/lib.rs)), `Dx12Compiler::Fxc` + crash-safe GPU startup sentinel ([`gpu_startup.rs`](../../apps/curvebook/src/gui_window/gpu_startup.rs)), CSV `sep=` import ([`crates/format-core/src/csv/mod.rs`](../../crates/format-core/src/csv/mod.rs)), and macOS `hvgl`-only font filtering ([`sfnt_parse.rs`](../../crates/text/src/metrics/sfnt_parse.rs)).
