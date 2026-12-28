# CurveBook Desktop Smoke & Manual QA Walkthrough (`R10.24`)

This document defines the cross-OS `1.0` release-candidate smoke gate for **CurveBook** on **macOS** (universal `.dmg`), **Windows 11** (`x64` / `arm64` Authenticode-signed `.msi`), and **Linux** (`x86_64` / `aarch64` `.tar.gz`), aligned with the `R0.28` single-format-per-OS download set and [`R10.24`](../ROADMAP.md#r1024-windows--linux-desktop-gui-smoke-qa-10-gate).

It separates what GitHub Actions already verifies automatically across all three operating systems from what has been recorded as cross-OS evidence and what remains strictly **human-only** (~15 minutes on a release candidate).

> **Gate:** this human walkthrough is a **1.0** requirement. **Beta** relies on automated completion of all `65` workflows through the drawn desktop GUI (`R10.25`). Known issues (including Windows SmartScreen guidance) are tracked in [Troubleshooting & Known Issues](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

> [!IMPORTANT]
> **Desktop Recording & Acceptance Rule (`R10.24`):** Execute Section 3 using computer-use (mouse and screen) or manual human operation on real or virtual desktop sessions. Hosted CI runners have no interactive desktop session, and semantic `--control` / `--event-script` / MCP harness runs never count as human GUI proof ([Pitfall #6](../pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). Record the exact **OS version**, **installer/build artifact**, **scaling/display-server configuration**, **steps**, and **results** in [`STATUS.md`](../STATUS.md), and file any regressions as new `R10` items.

---

## 1. Automated Cross-OS CI Coverage

The following checks run automatically in GitHub Actions and do **not** need to be repeated manually during RC smoke testing:

| Coverage area | Workflow & job(s) | What CI verifies automatically |
|---|---|---|
| **Clean-VM install, CLI fit/export, launch & uninstall** | [`.github/workflows/release.yml`](../../.github/workflows/release.yml): `smoke-linux` (`x86_64`, `aarch64`), `smoke-macos` (`universal`), `smoke-windows` (`x64`, `arm64`) | Runs `packaging/linux/smoke-test.sh`, `packaging/macos/smoke-test.sh`, and `packaging/windows/smoke-test.ps1` on clean runners: extracts/mounts/silently installs the release package, verifies Gatekeeper/notarization (`spctl --assess` on signed macOS builds) and Authenticode + RFC 3161 timestamps (`-RequireSigned` on signed Windows MSIs and binaries), runs an end-to-end `curvebook-cli batch` 4PL dose-response fit + regression-overlay graph + `SVG` (`<svg`) / `PDF` (`%PDF-1.7`) / `PNG` magic-byte export + `.curvebook` save + `curvebook-cli info`, launches the installed desktop executable with `--version`, `--headless-once`, and `--headless-once <smoke.curvebook>`, and verifies clean uninstall (`uninstall.sh` on Linux, `msiexec /x` on Windows). An opt-in live-window idle-CPU probe (`--check-window-idle` / `-CheckWindowIdle`) is also available in all three scripts for local/manual desktop runs. |
| **Native OS integration, crash recovery, locks, menus & zero-idle-repaint** | [`.github/workflows/cross-os-check.yml`](../../.github/workflows/cross-os-check.yml): `Check & desktop OS tests (macos-latest)`, `Check & desktop OS tests (windows-latest)`; plus [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml): `tests` (`ubuntu-latest`) | Compiles the full workspace (`--all-targets`) and runs `curvebook-platform` (`--lib`, `platform_suite`), `curvebook-ui-os` (`--lib`, plus live macOS `NSPasteboard` TSV/`%PDF-1.7` round-trip in `macos_clipboard_live`), and `curvebook` (`--lib`, `--bin curvebook`, `desktop_suite`, `desktop_host_loop`, `control_loopback`) on macOS, Windows, and Linux. Covers `>64`-edit undo-eviction crash recovery, concurrent-instance write-conflict locks, read-only file/directory error handling, macOS `muda` menu parity across all Beta locales, and deterministic zero-idle-repaint verification across Welcome, Grid, Graph, Layout, Split, 19 dialogs, Navigator, and Gallery. |
| **Cross-OS figure export parity & LibreOffice `.pptx`/`.docx` QA** | [`.github/workflows/export-parity.yml`](../../.github/workflows/export-parity.yml): `bundled-export-fonts`, `generate` (`ubuntu-latest`, `macos-latest`, `windows-latest`), `compare` (`ubuntu-latest`) | Generates `19` release-mode parity artifacts per OS (including `8` OOXML `.pptx`/`.docx` fixtures spanning scientific graphs, 3-slide multi-panel layouts, native Word result tables, and `Statistical Methods` sections) with bundled Liberation Sans 2.1.5, compares macOS and Windows outputs against Ubuntu (`pdftotext` / `pdftoppm`), and runs `export_parity verify-ooxml --require-tools` in headless LibreOffice (`libreoffice --headless --convert-to pdf` + `pdftoppm -png -r 150` + `pdftotext`) asserting exit `0`, exact `.pptx` slide counts (`1` / `3`), `.docx` page bounds, non-blank raster ink thresholds, and expected text snippets. |
| **Three-platform `1.0×` / `2.0×` UI renders** | [`.github/workflows/renders.yml`](../../.github/workflows/renders.yml): `Render screenshots (macos-latest)`, `Render screenshots (windows-latest)`, `Render screenshots (ubuntu-latest)` | Renders full-window `1.0×` (`1440×900` px) and `2.0×` (`2880×1800` px) PNGs across workspace, `Light`/`Dark`/`HighContrast` specimens, and tutorial views with `--native-chrome` for `design-language.md` §12 visual review. |
| **Rendered GUI workflows, themes, locales & HiDPI layout** | [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml): `tests` (`human_wf_suite`, `ui_shell_suite`) | Automated `65 / 65` five-stage `WorkflowRun` completion through rendered `egui` widgets (`WF-01`–`WF-65` + `WF-66`), plus `Light`/`Dark`/`HighContrast` contrast, all `15` active LTR/CJK Beta locales (`en`/`es`/`da` unmarked, `12` `[Draft]`, `ar`/`he` hidden behind `en` fallback), and `640×420` / `1440×600` layout gates ([`gui-workflows.md`](../gui-workflows.md), [`evidence/user-interface.md`](../evidence/user-interface.md)). |

---

## 2. Recorded Cross-OS Evidence

- **Cross-platform render baseline (`R29.14` / `R29.15`, verified 2026-12-28):** [`.github/workflows/renders.yml`](../../.github/workflows/renders.yml) run [`52376332286`](https://github.com/HauserGroup/curvebook/actions/runs/52376332286) on `main` (`adb7b4cb065d8fd9bed7701102d821ee7cf08177`) succeeded across `ubuntu-latest` (job `162005206334`), `macos-latest` (job `162005206550`), and `windows-latest` (job `162005206630`), producing `66` PNGs (`3` OSes × `2` scales [`1.0×` `1440×900`, `2.0×` `2880×1800`] × `11` views). Representative `1.0×` and `2.0×` renders from all three OSes were inspected against [`docs/design-language.md` §12](../design-language.md#12-visual-review-checklist): **clean pass** with zero OS-specific visual regressions (expected platform differences confirmed: `--native-chrome` macOS menu bar & `⌘K` vs. Windows/Linux in-window menu bar & `Ctrl+K`, host font truncation differences per V5.7; pre-existing known deviation `D22` across all three OSes). *Covers visual appearance only; does not substitute for live desktop interaction (Pitfall #6).*
- **Local Linux headless & CLI export probe (2026-12-28, Ubuntu `26.04.1 LTS` `x86_64`, commit `7420bf881296846d882be40c15d106940e8f2a07`, headless TTY):** Verified `curvebook --headless-once` (exit `0`), no-display fail-fast guidance without blocking `rfd` modal hang (exit `1`, Pitfall #14), and `curvebook-cli export` (`.pdf`, `.svg`, `.pptx`, `.docx`, `.emf`) on `examples/dose-response-ic50.curvebook` and `examples/multi-panel-layout.curvebook` via Poppler `pdftoppm`/`pdffonts` (embedded `LiberationSans` CID TrueType `Identity-H`), Inkscape `1.4.3`, and ZIP/XML/OPC + embedded image payload inspection. *Not verified on this headless host: LibreOffice rendering (`libreoffice` not installed locally — automated in `export-parity.yml` on `ubuntu-latest`), interactive Wayland/X11 session, XDG portal, Print Preview, and `powertop` idle draw.*

---

## 3. True Human-Only `1.0` RC Smoke Checklist (~15 Minutes)

Run **only** these steps on real or virtual interactive desktops for a `1.0` release candidate. Everything outside this list is covered by Section 1.

### Release Asset Matrix (`R0.28`)

| Platform | Release Asset | Target Session |
|---|---|---|
| **macOS** (`universal`: `aarch64` + `x86_64`) | `curvebook-<version>-macos-universal.dmg` (signed & notarized, `R8.10`) | Real macOS desktop (Retina `2.0×`) |
| **Windows 11** (`x64`, `arm64`) | `curvebook-<version>-windows-x64.msi`, `curvebook-<version>-windows-arm64.msi` (Authenticode-signed, `R8.11`) | Windows 11 `x64` at `100%` & `200%` scaling (`arm64` if hardware available) |
| **Linux** (`x86_64`, `aarch64`) | `curvebook-<version>-linux-x86_64.tar.gz`, `curvebook-<version>-linux-aarch64.tar.gz` | Wayland session + X11 session at `1×` & `2×` scaling with XDG portal |
| **FreeBSD** (`x86_64`) | `curvebook-<version>-freebsd-x86_64.tar.gz` *(Tier 2 CLI-only)* | N/A — desktop GUI is not supported on FreeBSD |

### Checklist (~15 minutes per OS)

1. **OS Trust & First Launch (SmartScreen / Gatekeeper / Wayland & X11)**
   - **Windows 11:** Run the signed `.msi` interactively; verify the signed publisher identity and **record SmartScreen / Smart App Control behaviour** for the release notes. Launch from the Start Menu, resize/maximize at `100%` and `200%` scaling, and confirm crisp HiDPI text/hairlines.
   - **macOS:** Mount the signed/notarized `.dmg`, drag `CurveBook.app` to `/Applications`, launch via Finder with zero Gatekeeper warnings, and verify the native macOS menu bar (`CurveBook` app menu + `File`..`Help`) and Retina crispness.
   - **Linux:** Unpack `.tar.gz`, run `./install.sh` (no `sudo`), launch on both **Wayland** and **X11** at `1×` and `2×` scaling, confirm clean rendering, and verify `~/.local/share/curvebook/uninstall.sh` removes the install cleanly without deleting user settings.
2. **Native OS File Picker, XDG Portal & Live Drag-and-Drop**
   - From an open project (e.g. a sample dose-response table + 4PL fit + graph), exercise **File › Save**, **File › Save As…**, **File › Open…**, and unified **Export Figure** (`SVG` / `PDF` / `PNG` / `PPTX` / `DOCX`) through the real OS file dialog (confirming the **XDG file-chooser portal** on Linux Wayland and X11).
   - Drag-and-drop a `.curvebook` or `.csv`/`.pzfx` file from the OS file manager onto the live CurveBook window and confirm clean open/import.
3. **Interactive OS Print Preview (`File › Print…`)**
   - On an active `GraphSheet` or `LayoutSheet`, trigger **File › Print…**, confirm page/margin/orientation controls render cleanly, launch the host/OS print preview, and verify clean preview generation without blocking errors.
4. **Proprietary Office & Vector App Interoperability (Word, PowerPoint, Illustrator)** *(macOS / Windows — LibreOffice `.pptx`/`.docx` is already automated in `export-parity.yml`)*
   - Focus an active `GraphSheet` and `LayoutSheet`, press `Cmd/Ctrl+C`, and paste into **Microsoft Word**, **Microsoft PowerPoint**, and **Adobe Illustrator** to confirm crisp multi-flavor vector/raster clipboard delivery.
   - Open CurveBook-exported `.docx` and `.pptx` files in **Microsoft Word** and **Microsoft PowerPoint** and confirm slide/page layout, embedded figures, and result tables render cleanly without repair warnings.
5. **Live-Session Idle CPU/GPU Glance & Clean Uninstall**
   - Leave the live desktop window idle for ~30 seconds with a project open and glance at **Task Manager** (Windows), **Activity Monitor** (macOS), or `powertop` / system monitor (Linux) to confirm idle CPU/GPU draw settles near zero (complementing CI's deterministic `idle_repaint` tests and the opt-in `--check-window-idle` / `-CheckWindowIdle` probe).
   - Uninstall cleanly via *Settings › Apps* (Windows), dragging `CurveBook.app` to Trash (macOS), or `~/.local/share/curvebook/uninstall.sh` (Linux).

> [!NOTE]
> **Blocked upstream — non-blocking for `1.0` (`R30.9`):** Native macOS Finder double-click / **Open With › CurveBook** (`application:openFile:` / `openURLs:`) is tracked in [`R30.9`](../ROADMAP.md#r309-macos-finder-open-file-delegate-binding-blocked-upstream) and is **blocked upstream** awaiting a safe `NSApplicationDelegate` hook in `winit` / `eframe` under `#![forbid(unsafe_code)]`. Startup file queueing and warm-launch routing are already unit-tested; Finder double-click is explicitly **non-blocking for `1.0`**.

---

## 4. Automated Pre-Tag Verification Commands

Run inside the workspace with a clean environment before release tag sign-off:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask ci quick
cargo xtask status
cargo xtask pending --count
cargo xtask brands
cargo xtask cleanroom
cargo xtask secrets
```
