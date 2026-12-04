# Troubleshooting, error codes, and known issues

<!-- Audience: Tier 2 Technical Reference (how-to) — OS security workarounds, GPU/MCP diagnostics, error code tables, and Beta known issues belong here; keep get-started.md and faq.html concise for scientists. -->

<!-- Entry pattern (adapted from The Good Docs Project troubleshooting template, MIT-0): a heading that names what the reader sees, then **Cause:** in one or two sentences, then **Fix:** as numbered steps. Keep every existing {#anchor}; other pages link to them. -->

Find the heading that matches what you see. Each entry names the likely cause and then the fix. The page also lists the structured error codes and the known issues in the Beta release. For a standard installation or a first-time MCP setup, start with [Install CurveBook](get-started.md) or [MCP setup for beginners](../mcp-for-beginners.md).

---

## Installation and OS security prompts {#install-issues}

### macOS warns that CurveBook cannot be opened {#macos-gatekeeper}

**Cause:** Beta universal `.dmg` releases are signed with an Apple Developer ID and notarized. Gatekeeper usually warns only about a copy that reached your Mac another way, such as from unsigned local media.

**Fix:**

1. Verify the file's checksum and build attestation ([Verifying downloads step by step](#verify-download-steps)).
2. Move **CurveBook.app** into `/Applications`.

### Terminal reports `command not found` for `curvebook-cli` on macOS {#macos-cli-path}

**Cause:** `curvebook-cli` is installed inside the app bundle, which is not on your `PATH`.

**Fix:** Add `/Applications/CurveBook.app/Contents/MacOS` to your `PATH` ([where curvebook-cli is installed](automation/cli.md#install-locations)).

### Windows shows "Windows protected your PC" {#windows-smartscreen}

**Cause:** Defender SmartScreen warns about the Beta Windows `.msi` installers (x64 and ARM64) because they are currently unsigned.

**Fix:**

1. Verify the installer against `SHA256SUMS.txt` and with `gh attestation verify` ([Verifying downloads step by step](#verify-download-steps)).
2. Click **More info**, then **Run anyway**.

### Smart App Control blocks the installer {#windows-smart-app-control}

**Cause:** In enforcement mode, Windows 11 Smart App Control blocks unsigned installers and offers no override.

**Fix:** There is no workaround during Beta. Signed Windows installers or a signed Microsoft Store MSIX package will address this after Beta.

### The installer reports a duplicate installer scope {#windows-install-scope}

**Cause:** You cannot mix a per-user install with a machine-wide (`ALLUSERS=1`) install.

**Fix:** Uninstall the existing copy before you switch scopes ([Windows install scopes](automation/cli.md#install-locations)).

### Verifying downloads step by step {#verify-download-steps}

These steps check that an installer from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) is complete and was built by CurveBook's release workflow. For what these attestations guarantee, see [Privacy, licences and security](privacy-security.md#verification-meaning).

Download your installer and `SHA256SUMS.txt` from the same release into one folder:

1. **Verify the build provenance of `SHA256SUMS.txt`:** Needs the [GitHub CLI](https://cli.github.com/) signed in with `gh auth login`.

   ```sh
   gh attestation verify SHA256SUMS.txt \
     --repo HauserGroup/curvebook \
     --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
   ```

   For a tagged release, also pin the tag by adding `--source-ref refs/tags/v<version>`. Always keep `--signer-workflow` in the command.

2. **Check your file's SHA-256 hash against `SHA256SUMS.txt`:**

   - **macOS** (prints **OK** next to the matching file):

     ```sh
     shasum -a 256 --check --ignore-missing SHA256SUMS.txt
     ```

   - **Linux** (prints **OK** next to the matching file):

     ```sh
     sha256sum --check --ignore-missing SHA256SUMS.txt
     ```

   - **FreeBSD** (finishes without error on a match and reports any mismatch):

     ```sh
     f=curvebook-<version>-freebsd-x86_64.tar.gz
     sha256 -c "$(awk -v f="$f" '$2 == f { print $1 }' SHA256SUMS.txt)" "$f"
     ```

   - **Windows PowerShell** (prints **True** on a match; change the filename for ARM64 if needed):

     ```powershell
     $f = "curvebook-<version>-windows-x64.msi"
     $expected = (Select-String -Path SHA256SUMS.txt -SimpleMatch "  $f").Line.Split(" ")[0]
     (Get-FileHash $f -Algorithm SHA256).Hash -eq $expected.ToUpper()
     ```

   You can also run `gh attestation verify` directly on any downloaded installer. If a check fails, delete the file, download a fresh copy, and follow [If a check fails](privacy-security.md#verification-fails).

### The AppImage fails with a FUSE error {#linux-fuse}

You see `dlopen(): error loading libfuse.so.2` or `AppImages require FUSE to run`.

**Cause:** Your system does not have FUSE version 2 (`libfuse2`), which the AppImage runtime needs.

**Fix:** First make sure the `.AppImage` is marked executable (`chmod +x`). Then use one of these workarounds:

1. Extract the AppImage once and run the extracted copy, which does not need FUSE:

```sh
./curvebook-<version>-linux-x86_64.AppImage --appimage-extract
./squashfs-root/AppRun
```

2. Run the headless CLI directly from `squashfs-root/usr/bin/curvebook-cli`. The CLI needs neither FUSE nor a display server.

---

## Fonts and rendering issues {#fonts-and-rendering}

### CJK, right-to-left, or mathematical characters are missing {#missing-glyphs}

**Cause:** CurveBook bundles no binary fonts and uses the TrueType and OpenType fonts installed on your system. Minimal Linux or FreeBSD systems often lack Noto Sans CJK or DejaVu Sans.

**Fix:** Use one of these options:

1. Install system fonts that cover the characters.
2. Set `CURVEBOOK_FONTS_DIR` to a folder of `.ttf` or `.otf` files. Fonts in this folder load before system fonts.
3. Pass `--ttf-font <path>` to `curvebook`.

If no matching font is found, built-in fallback metrics keep canvas text and PDF export working.

### Preflight warns about small text or thin lines {#preflight-warnings}

You see `min_font_size`, `hairline_stroke`, or `text_outside_canvas` warnings.

**Cause:** Shrinking a figure for a narrow journal column also shrinks its labels and strokes.

**Fix:** Run `graph.preflightCheck` to find the problems, or set the [page-layout resize mode](graphs.md#page-layouts) to `KeepTypographyPt`. That mode keeps labels at 5.0 pt or larger and strokes at 0.25 pt or thicker.

### The desktop window fails with a GPU error {#gpu-graphics}

The error appears at startup or when you resize the window. Typical messages are `RequestAdapterError`, `RequestDeviceError`, `CreateSurfaceError`, `NoSurfaceFormatsAvailable`, and `GPU device lost`.

**Cause:** The desktop window uses native GPU acceleration: Metal only on macOS; DirectX 12, Vulkan, or OpenGL on Windows; and Vulkan or OpenGL on Linux. Older Macs without full Metal support, virtualized desktops, and outdated GPU drivers can fail to provide it.

**Fix:** Try these steps in order:

1. Update your operating system or graphics drivers. On macOS, use a supported macOS release with native Metal acceleration; in a virtual machine, enable host 3D acceleration in the VM settings. On Windows and Linux, install current Vulkan, DirectX 12, or OpenGL drivers.
2. From a terminal, try another graphics backend that your platform supports, or override the adapter check:

   - macOS: CurveBook builds `wgpu` with the native Metal backend only. `WGPU_BACKEND=gl` is therefore unavailable on macOS, because `wgpu/angle` is not enabled. If your GPU or virtualized adapter is flagged as non-compliant, try:

     ```sh
     WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1 curvebook
     ```

   - Linux and Windows: Select another compiled backend (`vulkan` or `gl`, or `dx12` on Windows), or allow non-compliant adapters:

     ```sh
     WGPU_BACKEND=gl curvebook
     ```

     You can also use `WGPU_BACKEND=vulkan`, `WGPU_BACKEND=dx12` on Windows, or `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1`.

3. Fall back to the CPU-only CLI or MCP mode. Both `curvebook-cli` and `curvebook-cli mcp` run every statistical test, curve fit, and SVG/PDF/PNG/TIFF export on the CPU, without a GPU.

Note that `curvebook --headless-once` is a startup diagnostic, not a general headless export mode. It renders a single 800×520 software smoke-test frame, discards it, and exits.

---

## MCP, CLI, and `--control` automation {#mcp-and-cli}

### A file argument fails with `path_escape` {#path-escape}

**Cause:** Every file argument (`path`, `out`, `image_path`, and linked import paths) must stay inside `--workdir`. Arguments may not use `..` traversal or follow symlinks to locations outside it.

**Fix:** Use paths relative to `--workdir`, such as `study.curvebook` or `exports/figure.pdf`. Move the file inside `--workdir`, or choose a wider `--workdir`.

### MCP fails when started through a shell wrapper {#mcp-wrapper-stdout}

**Cause:** `curvebook-cli mcp` reserves `stdout` strictly for JSON-RPC 2.0 messages and writes diagnostics to `stderr`. A shell profile or wrapper script that prints banners to `stdout` corrupts the message stream.

**Fix:** Run the compiled binary directly. If you must use a wrapper, send its banners and logs to `stderr` ([MCP reference](automation/mcp.md)).

### `--control` refuses to start {#control-binding}

**Cause:** `--control <port>` accepts ports `1` through `65535` and rejects port `0`.

**Fix:** Choose a port in that range. The listener binds only to `127.0.0.1`, so connect from the same machine. Pass the authentication token in `CURVEBOOK_CONTROL_TOKEN` rather than on the command line.

### MCP client cannot connect {#mcp-connection}

**Cause:** Usually the client cannot find or start `curvebook-cli`, the `--workdir` folder is missing, the client expects an explicit transport, or something writes non-JSON output to `stdout`.

**Fix:** First check that your AI client can launch `curvebook-cli`. Then verify the JSON-RPC handshake.

1. Use absolute paths for both `"command"` and `--workdir`. Set `"command"` to the full path of `curvebook-cli`, such as `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli` on macOS. Make sure the `--workdir` folder already exists (`mkdir -p /path/to/your/data-folder`). If the folder is missing or unreadable, the server exits immediately with status `2` and prints `usage error: --workdir ... is inaccessible`.
2. Do not rely on `PATH`. This fixes `command not found` and `ENOENT` errors. Desktop apps launched from the macOS Dock, the Finder, or a desktop menu rarely inherit the `PATH` from your terminal. Always write the full binary path rather than a bare `curvebook-cli` or a wrapper such as `cargo run`.
3. Add `"type": "stdio"` if your client requires it. Some clients ignore server entries that do not name a transport explicitly:

   ```json
   {
     "mcpServers": {
       "curvebook": {
         "type": "stdio",
         "command": "/absolute/path/to/curvebook-cli",
         "args": ["mcp", "--workdir", "/path/to/workspace"]
       }
     }
   }
   ```

4. Test the server directly in a terminal. Run the exact command from your configuration with the same arguments. If a flag is wrong or `--workdir` is unreadable, the server prints one line to `stderr` and exits. A healthy server prints nothing and waits for input. To confirm the handshake, run:

   ```sh
   printf '%s\n' \
     '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"check","version":"0"}}}' \
     '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
     '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
     | /absolute/path/to/curvebook-cli mcp --workdir /path/to/workspace
   ```

   You should see two JSON lines: an `initialize` result, in which `serverInfo.name` is `"curvebook"`, and a `tools/list` result. If this works, check your client's configuration file and protocol logs, and whether the client needs a full restart.
5. Keep `stdout` clean. Any wrapper script must send startup banners and logs to `stderr`. Where possible, run the compiled binary directly.
6. A source build fails on older Rust versions. Inside the repository, check `rustc --version` and `cargo --version`. Both must report `1.99.1` or newer ([development prerequisites](../development.md#prerequisites)).

### Errors after the client connects {#mcp-errors-after-connect}

| Symptom | Cause | Fix |
|---|---|---|
| `code: "path_escape"` (`policy`) | The requested path is outside `--workdir` | Move the file inside `--workdir`, or choose a wider `--workdir` |
| `code: "conflict"` on a `ui_*` tool | Headless mode has no desktop window | Attach to a desktop window with `--control-port` |
| `code: "io_error"` (`failed to connect to desktop control port`) | No desktop control listener is running on that port | Start `curvebook --control <port>` first, or omit `--control-port` |
| `code: "bad_input"` (`invalid or missing control authentication token`) | The desktop app rejected the control token | Pass the running instance's token in `CURVEBOOK_CONTROL_TOKEN` or the token file |
| `usage error: invalid --control-port` | The port is out of range | Choose an integer from `1` to `65535` |

Connection notes:

- In headless mode, the MCP server starts even when `--control-port` points to a port with no listener. The `io_error` appears only when you call a tool. See [attachment modes](automation/mcp.md#attachment-modes-and-filesystem-policy) for setup details.
- Never disable control authentication. Use the per-user token described in the [control protocol reference](automation/control-and-batch.md#loopback-desktop-control-protocol---control). The MCP server reports a raw `unauthorized` response from the control channel as the MCP error `bad_input`.

---

## Crash recovery and file loading {#recovery-and-files}

### CurveBook shows a recovery warning after an unexpected exit {#recovery-warning}

**Cause:** After an unexpected exit, CurveBook replays `snapshot.curvebook` and the valid lines of `ops.journal`, up to the last intact CRC-32 record. If the final line is incomplete, CurveBook skips it and shows this warning.

**Fix:** Check that your most recent edits are present, redo any that are missing, and save the project.

### Opening or saving fails with `unsupported_version` {#unsupported-version}

**Cause:** A newer CurveBook schema version saved the file. To protect your data, CurveBook refuses to overwrite newer files.

**Fix:** Open the file with the newer release, or save to a different path.

### Opening fails with `corrupt_data` or a CRC mismatch {#corrupt-data}

**Cause:** Either the `.curvebook` ZIP archive is truncated, or someone edited `.curvebook.d/document.json` by hand without updating the checksums in `manifest.json`.

**Fix:** Copy the file again from its source, or restore it from a backup. If you edited `document.json` by hand, undo that edit.

Related behaviour:

- Multiple windows and lock files: When a `curvebook.lock` lease is already active, CurveBook automatically gives each new window its own recovery folder. It safely reclaims stale leases left by local processes that are no longer running.
- To start CurveBook without reading or modifying preferences or recovery state, set `CURVEBOOK_NO_PREFS=1`.

---

## Structured error codes {#error-codes}

Every validation, format, policy, solver, and I/O failure reports one of these `snake_case` error codes:

| Code | Category | Typical cause |
|---|---|---|
| `bad_input` | Input | Invalid argument, syntax error, or out-of-range option |
| `not_found` | State | Unknown sheet ID, checkpoint, column index, or equation ID |
| `already_exists` | State | Duplicate sheet ID or checkpoint without `overwrite: true` |
| `conflict` | State | The command is disabled in the current session, the request conflicts with the current state (for example, a result sheet that is no longer linked to its data), or a diagnostics-only policy refuses it |
| `frozen_sheet` | State | Attempt to edit a locked data sheet |
| `cycle_detected` | State | Circular reference in formulas, hooks, or linked regions |
| `unsupported_format` | Format | Unrecognized file header or unsupported container format |
| `unsupported_version` | Format | File, preferences, or plate-map version is newer than this release |
| `corrupt_data` | Format | Malformed JSON/XML/ZIP data or failed CRC-32 check |
| `io_error` | IO | Missing file, permission denied, or filesystem failure |
| `path_escape` | Policy | Path traversal (`..`), external absolute path, or symlink that points outside the allowed folder |
| `resource_limit` | Policy | Input, export, or formula exceeded a safety limit |
| `solver_failed` | Compute | Non-convergence, zero variance, singular matrix, or invalid weights |
| `insufficient_data` | Compute | Empty input, too few observations for `df`, or missing raw replicates |
| `cancelled` | Compute | Operation cancelled through MCP or an engine cancellation token |
| `internal_panic` | Internal | Unexpected internal fault, caught before it could crash CurveBook |
| `internal_error` | Internal | Unclassified internal dispatch or serialization error |

Error details and limits:

- Unlocking sheets (`frozen_sheet`): Run `sheet.unfreeze` before you modify a locked data sheet.
- Resource limits (`resource_limit`): Safety limits prevent runaway memory or disk use.
  - Project archives are limited to 128 MiB, CSV files to 64 MiB, and sheets to 30 million cells.
  - Raster exports are limited to 16,384 px per edge (67 million pixels in total).
  - PDF exports are limited to 64 pages or 32 MiB.
  - Formulas run with bounded step limits.
- Missing replicates (`insufficient_data`): Some tests need raw replicate values. They cannot run when you have entered only summary columns (mean, SD/SEM, and N).
- Version limits (`unsupported_version`): CurveBook supports project archives up to schema version 11, plate-map files up to version 1, and preferences files up to version 1.
- Diagnostics-only policy (`conflict`): Assumption banners only report diagnostics. They reject requests for automatic remediation.

---

## Known issues and Beta scope {#known-issues}

- Supported interfaces and verification: CurveBook supports the native desktop GUI (`curvebook`) alongside `curvebook-cli` and `curvebook-cli mcp`. For Beta, automated desktop interface suites verify workflows that use widgets, menus, dialogs, and the canvas. Recorded manual walkthroughs across operating systems are part of release verification for 1.0. FreeBSD (x86_64) is a Tier 2, CLI-only package with no desktop GUI.
- Windows packages and signing: Beta does not include 32-bit Windows (x86) builds or portable `.zip` archives. The Windows x64 and ARM64 `.msi` installers are unsigned during Beta. Verify the checksums and build attestations before you click **More info** and **Run anyway** in SmartScreen. In enforcement mode, Windows 11 Smart App Control blocks unsigned installers until Windows code signing or Microsoft Store MSIX distribution is available. If you have an Alpha 32-bit copy, uninstall it manually before you install the 64-bit `.msi`.
- Draft translations: Until native-speaker scientific review is finished, unreviewed non-English Beta interface languages show a `[Draft]` label in **View › Set UI Locale** (English, Spanish, and Danish are human-reviewed). The remaining draft languages are German, French, Italian, Dutch, Polish, Portuguese, Russian, Turkish, Japanese, Korean, and Simplified and Traditional Chinese.
- Right-to-left interface languages: Full right-to-left mirroring of the desktop layout (for Arabic, Hebrew, Persian, and Urdu) is unscheduled and unlikely. CurveBook hides right-to-left languages in the language picker, and falls back to English if an existing preferences file requests one. Mathematical axes and formulas stay left-to-right.
- A browser version of CurveBook is unscheduled.
- No bundled binary fonts: CJK, RTL, and special scientific symbols depend on system TrueType and OpenType fonts, or on fonts you supply through `CURVEBOOK_FONTS_DIR` or `--ttf-font` ([Fonts](#fonts-and-rendering)).
- Legacy archives are rejected: CurveBook rejects early pre-CurveBook archive files with `unsupported_format`. It opens current `.curvebook` and `.curvebook.d/` projects, `.cbtemplate` templates, `.cbplate` plate maps, and `.csv`, `.tsv`, `.xlsx`, `.pzfx`, and `.prism` files.
- Calculated Variables support numeric math, Boolean and three-valued logic, conditional aggregates, and window functions. Text manipulation and date arithmetic are outside the Beta scope.
- Release notes: See [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) for the notes, checksums, and build attestations of each release.
