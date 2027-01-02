# Desktop, Interop, and Editor Engineering Notes

> **Tier 3 internal engineering notes (unpublished).** Captured `2026-12-30` from a cross-project engineering review of pure-Rust `egui` / `wgpu` desktop spreadsheet architectures. Every recommendation is written as an independent CurveBook requirement against CurveBook's actual files and roadmap items (`R30.9`, `R24.1`, `R24.2`, `R26.17`, `R26.18`, `R31.9`, `R37.5`, and parked post-`1.0` items); any new crates.io dependency must still clear [`docs/licences.md`](../licences.md) and [`deny.toml`](../../deny.toml).

## Quick Index

| Horizon | Item | Target / Roadmap | Section |
|---|---|---|---|
| **Quick fix / bug** | `Shift+Space` shadowed by type-to-edit; missing grid-level CJK `IMEOutput` | `data_grid/shortcuts.rs` | [§6.2](#62-grid-input-fixes-shiftspace-shadowing-cjk-ime-pre-activation-and-touch-pan) |
| **Quick fix / bug** | Reset `TextEditState` on reused inline editor `Id`s | `data_grid/inline_edit.rs` | [§6.1](#61-resetting-texteditstate-on-reused-inline-editor-ids-egui-pitfall) |
| **Done (Host/OS quick-fixes PR)** | Track & drain async print-worker `JoinHandle`s across `on_exit` | `os_integration/printing.rs` | [§2.4](#24-tracking-print-submission-worker-lifecycle-on-shutdown) |
| **Done (Host/OS quick-fixes PR)** | Validate Windows `SystemRoot` / `WINDIR` as rooted local drive paths | `crates/platform/src/process.rs` | [§2.5](#25-windows-systemroot--windir-local-drive-path-validation) |
| **Done (Host/OS quick-fixes PR)** | macOS `set_as_windows_menu_for_nsapp()` + `CFBundleLocalizations` | `mac_menu.rs`, `Info.plist.in` | [§1.2](#12-macos-window-menu-registration-and-main-thread-appkit-test), [§1.4](#14-macos-cfbundlelocalizations-for-native-appkit-system-panels) |
| **Host & GPU hardening** | Intel Mac `VALIDATION_INDIRECT_CALL`, Windows GL-before-WARP, `skrifa` `has_map()` | `gpu_startup.rs`, `fonts/assembly.rs` | [§2.1](#21-wgpu-startup-and-host-font-validation-hardening) |
| **Host & Linux UX** | Third-party `log::` -> `startup.log`; Linux `System` theme (`zbus`, `R36.17`) & Wayland CSD | `startup_log.rs`, `preferences.rs`, `R36.17` | [§2.2](#22-bridging-third-party-log-diagnostics-into-startuplog), [§2.3](#23-linux-os-darklight-theme-following-system-mode-and-gnome-wayland-chrome) |
| **Data & clipboard** | Magic-byte sniffing, encrypted-`.xlsx` error, conditional `sep=`, HTML paste, `accepted_losses` | `crates/format*`, `data_grid/shortcuts.rs` | [§3.1](#31-magic-byte-content-sniffing-and-encrypted-workbook-detection)–[§3.5](#35-per-document-accepted_losses-memory-for-repeated-non-native-exports) |
| **Grid & canvas UX** | Reversible Ctrl+wheel zoom ladder; Copy as Markdown & active-row highlight; touch pan; byte-budgeted `Weak<Arc>` caches | `canvas_view.rs`, `tex_cache.rs`, `data_grid/` | [§6.2](#62-grid-input-fixes-shiftspace-shadowing-cjk-ime-pre-activation-and-touch-pan)–[§6.6](#66-byte-budgeted-texture-cache-and-weakarcsheet-derived-layout-invalidation) |
| **Automation & tooling** | `agent-connection.json` + deferred-frame confinement; CLI completions/man pages; `egui_kittest`; corpus & bench diffs; MSI dialog preview | `curvebook-mcp`, `curvebook-cli`, `packaging/windows` | [§7.1](#71-zero-config-live-mcp-discovery-and-deferred-frame-confinement)–[§7.5](#75-no-install-windows-msi-dialog-visual-preview) |
| **Roadmap features** | Safe macOS Finder open-file (`R30.9`), paginated table printing (`R24.2`), DSL code editor (`R37.5`), collapsible range picker (`R24.1`/`R26.17`/`R26.18`), `.ods` import | `R30.9`, `R24.2`, `R37.5`, `R24.1`, `R26.17`–`R26.18` | [§1.1](#11-unblocking-r309-under-forbidunsafe_code), [§3.2](#32-pure-rust-ods-opendocument-spreadsheet-import), [§4](#4-paginated-table-printing-r242), [§5.1](#51-pure-function-syntax-highlighted--error-underlined-egui-code-editor-r375), [§6.5](#65-collapsible-range-picker-bar-with-stable-sheetid-home-tracking-r241-r2617-r2618) |
| **Parked blueprints** | Guarded LaTeX math layout (`ratex-*`) & parser admission gates; stock-`egui` Immediate Viewports multi-window | `R31.9`, [Parked](../ROADMAP.md#parked) | [§5.2](#52-guarded-latex-math-layout-ratex-and-third-party-parser-admission-gates), [§6.7](#67-native-multi-window-blueprint-on-stock-egui-immediate-viewports) |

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

### 1.4 macOS `CFBundleLocalizations` for Native AppKit System Panels

- **Current state:** [`packaging/macos/Info.plist.in`](../../packaging/macos/Info.plist.in) declares only `CFBundleDevelopmentRegion = en` and no `CFBundleLocalizations` array. Because CurveBook embeds its UI catalog in Rust rather than `.lproj` bundle directories, macOS renders native AppKit panels (**Open**, **Save**, overwrite confirmation, Print) in English even on localized macOS installations.
- **Improvement:** Add `<key>CFBundleLocalizations</key>` listing CurveBook's shipped locales (plus a parity check keeping it synced with `crates/i18n`).

---

## 2. Desktop Host Hardening

### 2.1 `wgpu` Startup and Host-Font Validation Hardening

CurveBook already implements `Dx12Compiler::Fxc`, Windows Vulkan avoidance, Linux DRM compositor matching, and a crash-safe persistent `gpu-startup-state.json` sentinel with `FirstFrameHangGuard` in [`apps/curvebook/src/gui_window/gpu_startup.rs`](../../apps/curvebook/src/gui_window/gpu_startup.rs) and [`apps/curvebook/src/gui_window/scale_and_app.rs`](../../apps/curvebook/src/gui_window/scale_and_app.rs). Three targeted hardenings remain worthwhile:

1. **Intel Mac `wgpu` indirect-call validation abort:** Inside `request_device`, `wgpu` compiles compute shaders for indirect-call validation. On older Intel Macs (for example Iris 5100), Metal's shader compiler can abort (`Compiler encountered an internal error`), losing the device before frame 1. Because CurveBook issues no indirect GPU draws or dispatches, stripping `InstanceFlags::VALIDATION_INDIRECT_CALL` on `macos && x86_64` (while preserving `WGPU_VALIDATION_INDIRECT_CALL=1` via `.with_env()`) avoids an unnecessary first-launch crash and step-down to `MacOsGlow`.
2. **Windows hardware OpenGL ahead of CPU WARP:** CurveBook's Windows ladder currently steps `Dx12Hardware -> Dx12Warp -> Gl -> Vulkan`. On machines with an OpenGL driver whose GPU lacks DX12 support or fails `required_limits`, probing DX12 adapters up front (`required.check_limits(&adapter.limits())`) and preferring `Backends::GL` (or `Backends::DX12 | Backends::GL` when only WARP is present) keeps rendering on hardware OpenGL instead of falling directly to slow CPU WARP. An in-process retry on startup graphics failure (`DX12 <-> GL`, never Vulkan by default) also avoids making the user relaunch twice.
3. **Final `skrifa` `charmap().has_map()` font sweep:** [`crates/ui-egui/src/egui_shell/fonts/assembly.rs`](../../crates/ui-egui/src/egui_shell/fonts/assembly.rs) already validates faces through [`sfnt_face_has_vector_outlines`](../../crates/text/src/metrics/sfnt_parse.rs) (blocking macOS `hvgl`-only faces). Extending that gate with `font.charmap().has_map()` rejects truncated or broken faces that parse headers but map no characters, and running a final `drop_unparseable_fonts(&mut egui::FontDefinitions)` pass immediately before `ctx.set_fonts(...)` closes edge paths such as CLI `--ttf` overrides in `scale_and_app.rs` so corrupt fonts can never panic `epaint`.

### 2.2 Bridging Third-Party `log::` Diagnostics into `startup.log`

- **Current state:** [`apps/curvebook/src/startup_log.rs`](../../apps/curvebook/src/startup_log.rs) already writes single-line records to `<data_dir>/startup.log` with a symlink-refusing `ConfinedDir`, `0o600` permissions, `256 KiB` rotation, and quoted-text redaction, **but** [`apps/curvebook/Cargo.toml`](../../apps/curvebook/Cargo.toml) does not depend on `log` or call `log::set_logger`. As a result, internal `log::warn!` / `log::error!` diagnostics from `wgpu`, `naga`, `eframe`, `egui`, `winit`, and `muda` vanish on GUI launches with detached `stderr`.
- **Improvement:** Install a lightweight `log::Log` adapter forwarding into `startup.log` (defaulting third-party crates to `warn` because `wgpu` and `naga` are chatty at `info`, honoring `RUST_LOG` prefix/glob filters, and buffering early startup records in a bounded ring until `<data_dir>` resolves).

### 2.3 Linux OS Dark/Light Theme Following (`System` Mode) and GNOME Wayland Chrome

- **Zero-new-dependency `System` theme on Linux ([`R36.17`](../ROADMAP.md#r3617-os-system-darklight-theme-following-macos-windows-and-linux-freedesktop-portal)):** [`crates/ui-egui/src/egui_shell/app_modals/preferences.rs`](../../crates/ui-egui/src/egui_shell/app_modals/preferences.rs) currently exposes `Light`, `Dark`, and `High Contrast (AAA)` (no `System` mode), and `winit` does not reliably report Linux dark-mode changes across GNOME, KDE, and Wayland compositors. Because [`crates/ui-os/Cargo.toml`](../../crates/ui-os/Cargo.toml) already depends on `zbus` on Linux, adding a `System` theme option can run a non-blocking background watcher thread on `org.freedesktop.portal.Desktop` / `org.freedesktop.portal.Settings` reading the standard XDG `org.freedesktop.appearance` / `color-scheme` (`u32`: `1` = prefer dark, `2` = prefer light, `0` = no preference) with `org.gnome.desktop.interface` / `color-scheme` string (`"prefer-dark"` / `"prefer-light"`) fallback and subscribing to `SettingChanged` signals (with per-call timeouts and automatic reconnect on bus I/O errors) without blocking the UI thread or adding new crates.
- **GNOME Wayland client-side decorations:** [`apps/curvebook/Cargo.toml`](../../apps/curvebook/Cargo.toml) enables `eframe`'s `wayland` feature without Adwaita CSD, leaving GNOME Wayland (which lacks server-side decorations) with `winit`'s bare fallback frame. Enabling `winit`'s `wayland-csd-adwaita-notitle` feature on Linux provides native Adwaita borders and window buttons without embedding a fallback title font.

### 2.4 Tracking Print-Submission Worker Lifecycle on Shutdown

- **Current state:** [`crates/ui-os/src/os_integration/printing.rs`](../../crates/ui-os/src/os_integration/printing.rs) (`launch_xdg_print_portal_async_with_fallback` and `try_launch_xdg_print_portal_async`) spawns `cb-xdg-print-portal` holding `owned_stage_dir` (`StageDirGuard`, keeping the staged PDF alive until the portal replies), then drops `_join_handle` immediately (`map(|(status, _join_handle)| status)`).
- **Improvement:** Retain active print-submission worker `JoinHandle`s, hold window close while a print handoff is in flight, and join/drain pending print workers during `eframe::App::on_exit` so quitting immediately after printing cannot terminate CUPS/PowerShell/XDG portal handoff early or leave orphaned staging directories behind.

### 2.5 Windows `SystemRoot` / `WINDIR` Local-Drive Path Validation

- **Current state:** [`crates/platform/src/process.rs`](../../crates/platform/src/process.rs) (`resolve_windows_system_root_from_pairs`) checks only `is_safe_scalar_env_value(val, 260)` (non-empty, length cap, no control characters) before constructing `{root}\System32;...` for `resolve_program_path`, whereas Unix already enforces `is_safe_unix_abs_path` on inherited directory env vars.
- **Improvement:** Require `SystemRoot` / `WINDIR` to be a rooted local drive path (`X:\...` or `X:/...`) with no `"` and no `..` path segments (rejecting relative or UNC `\\host\share` values and falling back to `C:\Windows`).

---

## 3. Data Interchange and Clipboard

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

### 3.5 Per-Document `accepted_losses` Memory for Repeated Non-Native Exports

- When a scientist exports or saves to a lossy non-native format and acknowledges the pre-export warning, record the exact accepted loss set in session state per document so subsequent re-exports do not re-prompt unless new lossy content has been added since the last acceptance.

---

## 4. Paginated Table Printing (`R24.2`)

[`docs/ROADMAP.md`](../ROADMAP.md#r242-sheet-freezing-figure-layouts-printing--lab-preferences-post-beta) (`R24.2`) tracks paginated `DataSheet` / `InfoSheet` / `ResultSheet` printing. Two clean-room architectural pieces keep it simple and headless-first (pair with [§2.4](#24-tracking-print-submission-worker-lifecycle-on-shutdown) for safe shutdown handoff):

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

## 6. Editor, Grid UX, Caching, and Multi-Window Patterns

### 6.1 Resetting `TextEditState` on Reused Inline Editor `Id`s (`egui` Pitfall)

- **Current state:** [`crates/ui-egui/src/egui_shell/data_grid/inline_edit.rs`](../../crates/ui-egui/src/egui_shell/data_grid/inline_edit.rs) requests focus on the first frame of a fresh inline cell edit without clearing persisted `egui::text_edit::TextEditState` (there are currently no `TextEditState` resets in `crates/ui-egui/src/`).
- **Improvement:** On the first frame of a fresh inline cell or text-box edit session, call `egui::text_edit::TextEditState::default().store(ui.ctx(), id)` so a reused editor `Id` can never inherit the previous edit's caret offset, selection range, or `TextEdit`-internal `Ctrl+Z` undo stack.

### 6.2 Grid Input Fixes: `Shift+Space` Shadowing, CJK IME Pre-Activation, and Touch Pan

1. **`Shift+Space` row selection shadowed by type-to-edit:** [`crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs`](../../crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs) runs `handle_multi_clear_and_edit_shortcuts` (which consumes `Event::Text` whenever `!(command || mac_cmd || ctrl || alt)`) **before** `Shift+Space` (`ui.select.row`). Because `winit` emits both `Event::Key(Key::Space, SHIFT)` and `Event::Text(" ")`, type-to-edit intercepts `" "`, starts an inline edit over the active cell, and returns before row selection runs. Dispatch grid shortcuts ahead of type-to-edit, ignore `Event::Text` on frames where a shortcut fired, and cover it with a regression test emitting both `Event::Key` and `Event::Text(" ")`.
2. **Grid-level CJK IME pre-activation (`PlatformOutput::ime`):** [`crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs`](../../crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs) listens for `Event::Ime(ImeEvent::Commit(_))`, but nothing in `crates/ui-egui/src/` emits `PlatformOutput::ime` (`IMEOutput::new(...)`) while a grid cell is selected before inline edit opens. Because `winit` applies `set_ime_allowed` at the end of each frame from `PlatformOutput::ime`, the first keystroke of a CJK composition (`ja`, `ko`, `zh`) arrives as raw Latin `Event::Text`. Publish `IMEOutput::new(grid_id, generation, IMEPurpose::Normal, cell_rect, cell_rect)` on every frame the grid holds keyboard focus over an editable cell, bumping `generation` on focus gain or active-cell move.
3. **One-finger touch pan vs. tap-to-select on grids:** `crates/ui-egui/src/` currently has no production `Event::Touch` handling, so on touch laptops a single-finger drag triggers `egui-winit`'s emulated primary-button drag and selects cells instead of panning the table. Handle `Event::Touch` so one-finger drags pan scroll offsets while taps continue to select cells.

### 6.3 Reversible Ctrl+Wheel Canvas Zoom Ladder

- [`crates/ui-egui/src/egui_shell/canvas_view.rs`](../../crates/ui-egui/src/egui_shell/canvas_view.rs) currently forwards raw `ui.input(|i| i.zoom_delta())` multiplicatively. Because `egui` eases scroll-wheel notches over multiple frames, multiplying rounded zoom factors per frame drifts (a notch in plus a notch out does not return cleanly to `100%`). Accumulating discrete wheel notches against a logarithmic ladder (~4 steps per doubling: `25, 30, 35, 42, 50, 60, 70, 85, 100, 120, 140, 170, 200, ...`, never skipping `100%`) while keeping continuous pinch-zoom separate makes wheel zooming predictable and reversible.

### 6.4 Scientist Table Ergonomics: Copy as Markdown & Active-Row Highlight

- **Copy Selection as Markdown:** CurveBook exports `methods-report` as Markdown, but has no one-step **Copy as Markdown** command on `DataSheet` / `ResultSheet` grid selections — a high-value shortcut for pasting summary tables into pull requests, electronic lab notebooks, Quarto/Markdown manuscripts, and AI chats.
- **Highlight active row:** An optional subtle full-row highlight band across the active cell's row makes wide `Grouped`, `MultipleVariables`, and multi-column `ResultSheet` tables easier to track across the screen.

### 6.5 Collapsible Range-Picker Bar with Stable `SheetId` Home Tracking (`R24.1`, `R26.17`, `R26.18`)

- For future multi-sheet data/series pickers (compound graphs in `R24.1` and multi-sheet independent-run / pathway pickers in `R26.17` / `R26.18`), let the modal collapse into a compact single-line bar anchored at its top-left corner while the scientist selects ranges across sheets. Track the dialog's home sheet by stable `SheetId` (surviving sheet renames and reorders) and restore the original sheet and selection when the picker confirms or cancels.

### 6.6 Byte-Budgeted Texture Cache and `Weak<Arc<Sheet>>` Derived-Layout Invalidation

- **Byte-budgeted texture cache with header-only admission and 2-frame guard:** [`crates/ui-egui/src/egui_shell/tex_cache.rs`](../../crates/ui-egui/src/egui_shell/tex_cache.rs) cleanly isolates handles per `egui::Context` via `context_tag`, but evicts solely by fixed entry count (FIFO). For multi-panel `LayoutSheet`s and embedded `ImageAsset` annotations, bound caches by decoded RGBA bytes (for example `64 MiB`), inspect image headers **before** decoding so oversized assets never decode-then-evict every frame, protect entries used in the current or previous frame (`used + 1 < frame`) so visible sets never thrash, and key entries on `Weak<Arc<...>>` so replaced or closed assets prune without per-frame byte hashing.
- **`Weak<Arc<Sheet>>` `O(1)` derived-layout cache invalidation:** Keying per-sheet UI caches (row/column prefix sums, layout geometry) on `Weak::upgrade()` + `Arc::ptr_eq` invalidates automatically on copy-on-write sheet mutation and drops cleanly when a sheet is deleted.

### 6.7 Native Multi-Window Blueprint on Stock `egui` Immediate Viewports

- CurveBook currently uses an in-window switcher strip and lists multi-window projects under [Parked](../ROADMAP.md#parked). When revisiting native multi-window projects without leaving stock crates.io `egui`, keep one project in `ViewportId::ROOT` and render additional windows via `ctx.show_viewport_immediate`:
  - Promote a surviving child window into `ViewportId::ROOT` via an `adopt()` handoff when root closes (transferring outer position, inner size, and focus so UI state carries over smoothly).
  - Cascade new windows by `28 pt` from the last focused window on its monitor.
  - On macOS, hide the root window instead of exiting when the last document window closes so the native `NSMenu` bar stays alive.

---

## 7. Automation, CLI Packaging, Testing, and Diagnostics

### 7.1 Zero-Config Live MCP Discovery and Deferred-Frame Confinement

- **Dynamic live desktop discovery (`agent-connection.json`):** Open desktop windows can write a small private connection descriptor (`port`, `pid`, and `token_file` path) inside CurveBook's private data directory and have `curvebook-mcp` re-read it per tool call so live desktop attachment survives restarts and port changes without manual `--control-port` wiring.
- **Deferred-frame confinement for synthetic UI input:** Whenever an MCP or `--control` request queues synthetic input (`ui.press_key`, `ui.pointer_gesture`, `ui.type_text`), keep the agent's read/write folder confinement active across every subsequent UI frame until the queued synthetic input drains completely so synthetic shortcuts (such as `Cmd+S` / `Ctrl+S`) cannot escape the agent's allowed write roots.

### 7.2 CLI Shell Completions and Man Pages

- **Current state:** [`apps/curvebook-cli/Cargo.toml`](../../apps/curvebook-cli/Cargo.toml) ships no generated shell completions or `.1` man pages for Linux, FreeBSD, or Homebrew packages, while [`apps/curvebook-cli/src/cli_catalog.rs`](../../apps/curvebook-cli/src/cli_catalog.rs) already defines a single typed `CliCommandSpec` / `CliFlagSpec` / `CliPositionalSpec` catalog.
- **Improvement:** Generate `bash`, `zsh`, `fish`, `elvish`, and PowerShell completions plus per-subcommand `.1` man pages directly from `cli_catalog.rs` (zero new parser crates). If a `clap`-based tool ever combines `clap_complete` and `clap_mangen`, note that `clap_complete::generate_to` mutates `Command` by inserting a synthetic `help` subcommand, so pass a fresh `Command` to `clap_mangen::generate_to` to avoid spurious `*-help-*.1` man pages.

### 7.3 Strict Non-Host-Font `egui_kittest` Harness

- Keeping `MissingGlyphPolicy::Panic` and explicit `check_accessibility()` assertions enabled in a shared headless test constructor that installs only pinned test fonts (never scanning host system fonts) catches unnamed widgets and missing glyphs deterministically in CI rather than depending on runner-installed fonts.

### 7.4 Batch Corpus Mismatch Grouping and Local Benchmark Baseline Diffing

- **Mismatch-signature grouping in batch corpus checks:** Grouping batch `.pzfx`/`.prism`/`.xlsx` verification mismatches by compact error signature (`expected_kind -> actual_kind` or root-cause tag) makes it easy to spot a single underlying bug across hundreds of corpus files.
- **Local benchmark baseline diffing:** Extending [`apps/curvebook-cli/src/cmd_bench_perf.rs`](../../apps/curvebook-cli/src/cmd_bench_perf.rs) (or a small wrapper around its JSON output without adding unapproved `xtask` subcommands per [`AGENTS.md`](../../AGENTS.md) §3) to store `<target>/bench/{latest,baseline}.json` — deleting stale `latest.json` at run start, refusing `--save` if any scenario fails, refusing cross-workload/row-count comparisons, and printing per-scenario median `%` deltas — keeps local performance tracking crisp and honest.

### 7.5 No-Install Windows MSI Dialog Visual Preview

- A short Windows PowerShell helper using `msi.dll` (`MsiOpenDatabaseW`, `MsiEnableUIPreview`, `MsiPreviewDialogW`) can render and screenshot authored WiX MSI dialogs on Windows CI without installing the package, catching clipped localized strings or layout regressions alongside CurveBook's existing [`check-install-policy.ps1`](../../packaging/windows/check-install-policy.ps1).

---

## 8. Non-Goals and Existing CurveBook Strengths

Avoid adopting patterns that conflict with CurveBook's invariants or duplicate stronger existing implementations:

- **Stay on stock crates.io `egui` / `eframe` / `winit`:** Do not introduce git forks of `egui`/`winit` or external framework git dependencies; preserve CurveBook's registry-only `deny.toml` policy and clean `cargo xtask layers` boundary.
- **Keep CurveBook's stricter safety and time rules:** Maintain workspace-wide `unwrap_used`/`expect_used`/`panic`/`string_slice` denies and the `no chrono` policy (`AGENTS.md` §1).
- **Keep CurveBook's stronger typography and vector pipeline:** CurveBook already uses `harfrust`, `unicode-bidi`, `vello_cpu`, and `subsetter` for real complex-script shaping and embedded PDF font subsetting.
- **Already solved in CurveBook (no rework needed):**
  - *Runtime, engine & GPU:* HMAC-SHA256 `--control` challenge-response auth ([`auth_protocol.rs`](../../crates/ui-egui/src/control_io/transport/auth_protocol.rs)), CoW undo snapshots with retained-cell budgets ([`undo.rs`](../../crates/engine/src/undo.rs)), `Session::execute` panic-guard rollback ([`crates/engine/src/lib.rs`](../../crates/engine/src/lib.rs)), `Dx12Compiler::Fxc` + crash-safe GPU startup sentinel ([`gpu_startup.rs`](../../apps/curvebook/src/gui_window/gpu_startup.rs)), and native startup-error `rfd::MessageDialog` ([`apps/curvebook/src/main.rs`](../../apps/curvebook/src/main.rs)).
  - *Host OS & packaging:* pinned system `PATH` subprocess resolution ([`crates/platform/src/process.rs`](../../crates/platform/src/process.rs)), hardened rotating `startup.log` with `ConfinedDir` / `0o600` / redaction ([`startup_log.rs`](../../apps/curvebook/src/startup_log.rs)), `CURVEBOOK_REQUIRE_WINRES=1` enforcement ([`apps/curvebook/build.rs`](../../apps/curvebook/build.rs)), Linux AppStream metadata ([`org.curvebook.CurveBook.metainfo.xml.in`](../../packaging/linux/org.curvebook.CurveBook.metainfo.xml.in)), Windows MSI install-policy verification ([`check-install-policy.ps1`](../../packaging/windows/check-install-policy.ps1)), and commit-SHA-pinned GitHub Actions in `.github/workflows/`.
  - *Editor, fonts & interop:* `SheetId`-tracked inline grid edits across discarded layout passes ([`inline_edit.rs`](../../crates/ui-egui/src/egui_shell/data_grid/inline_edit.rs)), locale-aware CJK fallback precedence ([`fonts/mod.rs`](../../crates/ui-egui/src/egui_shell/fonts/mod.rs)), macOS `hvgl`-only font filtering ([`sfnt_parse.rs`](../../crates/text/src/metrics/sfnt_parse.rs)), and CSV `sep=` import ([`crates/format-core/src/csv/mod.rs`](../../crates/format-core/src/csv/mod.rs)).
