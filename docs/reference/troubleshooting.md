# Troubleshooting, error codes, and known issues

<!-- Audience: Tier 2 Technical Reference (how-to) — OS security workarounds, GPU/MCP diagnostics, error code tables, and Beta known issues belong here; keep get-started.md and faq.html concise for scientists. -->

<!-- Entry pattern (adapted from The Good Docs Project troubleshooting template, MIT-0): a heading that names what the reader sees, then **Cause:** in one or two sentences, then **Fix:** as numbered steps. Keep every existing {#anchor}; other pages link to them. -->

Find the heading that matches what you see. Each entry names the likely cause and then the fix. The page also lists the structured error codes and the known issues in the Beta release. For a standard installation or a first-time MCP setup, start with [Install CurveBook](get-started.md) or [Using CurveBook with your AI assistant](../mcp-for-beginners.md).

---

## Installation and OS security prompts {#install-issues}

### macOS warns that CurveBook cannot be opened {#macos-gatekeeper}

**Cause:** Beta universal `.dmg` releases are signed with an Apple Developer ID and notarized. Gatekeeper usually warns only about an unsigned local build or a quarantined copy carried over from another source.

**Fix:**

1. Verify the file's checksum and build attestation ([Verifying downloads step by step](#verify-download-steps)).
2. Move **CurveBook.app** into `/Applications`, then Control-click **CurveBook.app** and choose **Open** (or open **System Settings › Privacy & Security** and click **Open Anyway**). If you compiled an unsigned copy yourself, clear quarantine on the verified bundle with `xattr -dr com.apple.quarantine /Applications/CurveBook.app`.

### Terminal reports `command not found` for `curvebook-cli` on macOS {#macos-cli-path}

**Cause:** `curvebook-cli` is installed inside the app bundle, which is not on your `PATH`.

**Fix:** Add `/Applications/CurveBook.app/Contents/MacOS` to your `PATH` ([where curvebook-cli is installed](automation/cli.md#install-locations)).

### Windows shows "Windows protected your PC" {#windows-smartscreen}

**Cause:** Standalone Windows `.msi` installers (x64 and ARM64) are Authenticode-signed from `v0.1.0-beta.4` onward, but SmartScreen can still prompt on a freshly published release until download reputation builds (earlier Beta releases shipped unsigned).

**Fix:**

1. Install the Microsoft-signed package from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) (recommended), or
2. Verify the `.msi` installer's Authenticode signature, `SHA256SUMS.txt` hash, and `gh attestation verify` result ([Verifying downloads step by step](#verify-download-steps)), then click **More info** and **Run anyway**.

### Smart App Control blocks the installer {#windows-smart-app-control}

**Cause:** In enforcement mode, Windows 11 Smart App Control can block freshly signed `.msi` installers before reputation is established (and blocked unsigned installers prior to `v0.1.0-beta.4`).

**Fix:** Install CurveBook from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) instead. Microsoft signs the Store package on publication.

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

### Older Linux AppImages fail with a FUSE error {#linux-fuse}

You see `dlopen(): error loading libfuse.so.2` or `AppImages require FUSE to run` when running an earlier Beta (`v0.1.0-beta.1`–`v0.1.0-beta.3`) `.AppImage`.

**Cause:** Those older releases used the AppImage runtime, which required FUSE version 2 (`libfuse2`). Current Linux releases ship as self-contained `.tar.gz` archives and do not need FUSE.

**Fix:**

1. Download the current `curvebook-<version>-linux-x86_64.tar.gz` (or `aarch64`) archive from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases), unpack it, and run `./install.sh` (or `./bin/curvebook` directly).
2. If you must run an older `.AppImage`, extract it once without FUSE:

```sh
./curvebook-<version>-linux-x86_64.AppImage --appimage-extract
./squashfs-root/AppRun
```

---

## Fonts and rendering issues {#fonts-and-rendering}

### CJK, right-to-left, or specialized characters are missing {#missing-glyphs}

**Cause:** Release builds include **Liberation Sans 2.1.5** (Regular, Bold, Italic, and Bold Italic) as the default figure export font, covering Latin, Greek, Cyrillic, punctuation, arrows, and standard scientific/mathematical symbols. Characters outside that repertoire—such as CJK, right-to-left scripts, or specialized symbols—and custom source builds compiled without staged fonts fall back in order to `CURVEBOOK_FONTS_DIR` at runtime, then to host operating-system fonts, and finally to built-in vector stroke outlines. Minimal Linux or FreeBSD systems often lack CJK or RTL fonts.

**Fix:** Use one of these options:

1. Install system TrueType or OpenType fonts that cover the missing characters (for example, Noto Sans CJK).
2. Set `CURVEBOOK_FONTS_DIR` at runtime to a folder of `.ttf` or `.otf` files. CurveBook checks this folder before host operating-system fonts for any characters not covered by the export font.
3. Pass `--ttf-font <path>` to `curvebook` or `curvebook-cli` to use a specific TrueType font for figure exports. `--ttf-font` applies to exports only; the interactive canvas preview continues to use the default export font.

When an export falls back to a runtime or host font (or when the bundled export font is unavailable in a custom source build), CurveBook records that fallback in the export result. If no matching font is found, built-in stroke outlines keep text readable in vector and raster exports.

### Preflight warns about small text or thin lines {#preflight-warnings}

You see `min_font_size`, `hairline_stroke`, or `text_outside_canvas` warnings.

**Cause:** Shrinking a figure for a narrow journal column also shrinks its labels and strokes.

**Fix:** Run `graph.preflightCheck` to find the problems, or configure [page-layout resizing](graphs.md#page-layouts) to lock typography and line weights at their exact point sizes rather than scaling proportionally. That keeps labels at 5.0 pt or larger and strokes at 0.25 pt or thicker.

### The desktop window is blank or fails with a GPU error {#gpu-graphics}

The window opens blank, closes immediately on launch, or shows an error at startup or when you resize the window. Typical messages are `RequestAdapterError`, `RequestDeviceError`, `CreateSurfaceError`, `NoSurfaceFormatsAvailable`, and `GPU device lost`.

**Cause:** The desktop window uses native GPU acceleration: Metal only on macOS; DirectX 12 by default on Windows (with automatic safe-mode fallback to software WARP, OpenGL, or Vulkan across launches if startup crashes, or manual override via `WGPU_BACKEND`); and Vulkan or OpenGL on Linux. Older Macs without full Metal support, hybrid-GPU driver handoffs, virtualized desktops, and buggy or outdated GPU drivers—such as older Intel Iris Plus Vulkan drivers (`igvk64.dll`) on `v0.1.0-beta.3`—can cause silent startup crashes, blank frames, or initialization failures.

**Fix:** Try these steps in order:

1. Update your operating system or graphics drivers. On macOS, use a supported macOS release with native Metal acceleration; in a virtual machine, enable host 3D acceleration in the VM settings. On Windows and Linux, install current Vulkan, DirectX 12, or OpenGL drivers.
2. From a terminal (or Windows User Environment Variables for Start Menu / Microsoft Store launches), try another graphics backend or Windows presentation setting that your platform supports, or override the adapter check:

   - macOS: CurveBook uses the native Metal graphics backend on macOS, so OpenGL fallback (`WGPU_BACKEND=gl`) is unavailable there. If your GPU or virtualized adapter is flagged as non-compliant, try:

     ```sh
     WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1 curvebook
     ```

   - Linux and Windows: Select another compiled backend (`vulkan` or `gl`, or `dx12` on Windows), or allow non-compliant adapters:

     ```sh
     WGPU_BACKEND=gl curvebook
     ```

     You can also use `WGPU_BACKEND=vulkan`, `WGPU_BACKEND=dx12` on Windows, or `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1`.

   - Microsoft Store on Windows (`v0.1.0-beta.3` workaround): If `v0.1.0-beta.3` closes immediately before opening, open Windows Search, choose **Edit environment variables for your account**, add a new User variable `WGPU_BACKEND` set to `dx12`, click **OK**, and relaunch CurveBook from the Start menu (try `WGPU_BACKEND=gl` if DirectX 12 also fails). Remove this User variable after updating to a newer release, since it applies globally to all `wgpu`-based applications on your account.

   - Automatic compatibility mode: If CurveBook crashes during GPU startup, relaunching automatically steps down to a safer graphics mode (for example DirectX 12 software WARP, OpenGL, or Vulkan on Windows; OpenGL on Linux) and records the state in `gpu-startup-state.json` beside `startup.log`. Upgrading CurveBook resets this state automatically, or you can delete `gpu-startup-state.json` to retry the default backend immediately.

   - Windows blank window: On hybrid-GPU laptops, Windows defaults to the low-power integrated adapter; try `WGPU_POWER_PREF=high` to switch to the discrete adapter. If the window still opens blank under DirectX 12, try `WGPU_DX12_PRESENTATION_SYSTEM=Visual`:

     ```powershell
     $env:WGPU_POWER_PREF = 'high'
     $env:WGPU_DX12_PRESENTATION_SYSTEM = 'Visual'
     curvebook
     ```

3. Fall back to the CPU-only CLI or MCP mode. Both `curvebook-cli` and `curvebook-cli mcp` run every statistical test, curve fit, and SVG/PDF/PNG/TIFF export on the CPU, without a GPU.

When reporting a Windows startup or blank-window issue, attach the diagnostic log file at `%LOCALAPPDATA%\CurveBook\startup.log` (or `%LOCALAPPDATA%\Packages\JakobSture.CurveBook_*\LocalCache\Local\CurveBook\startup.log` for Microsoft Store installs).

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

### Error codes after the client connects {#mcp-errors-after-connect}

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

## Error codes and limits {#error-codes}

Every validation, format, policy, solver, and I/O failure reports a stable `snake_case` error code. See the [Tables & Error Codes Registry](registry/tables.html#error-codes) for the full code list, [Control protocol and batch errors](automation/control-and-batch.md#error-codes) for wire payload fields, and [Files, import and export](files.md) for container and version limits (schema version 11 for projects, version 1 for `.cbplate` and `preferences.json`).

---

## Known issues and Beta scope {#known-issues}

- Supported interfaces and verification: CurveBook supports the native desktop GUI (`curvebook`) alongside `curvebook-cli` and `curvebook-cli mcp`. For Beta, automated desktop interface suites verify workflows that use widgets, menus, dialogs, and the canvas. Recorded manual walkthroughs across operating systems are part of release verification for 1.0. FreeBSD (x86_64) is a Tier 2, CLI-only package with no desktop GUI.
- Windows packages and signing: Beta does not include 32-bit Windows (x86) builds or portable `.zip` archives. The [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) package is recommended for automatic updates; standalone x64 and ARM64 `.msi` installers are Authenticode-signed with RFC 3161 timestamps from `v0.1.0-beta.4` onward (SmartScreen may still briefly prompt on newly published releases while reputation builds). If you have an Alpha 32-bit copy, uninstall it manually before installing a 64-bit copy.
- Draft translations: Until native-speaker scientific review is finished, unreviewed non-English Beta interface languages show a `[Draft]` label in **View › Set UI Locale** (English, Spanish, and Danish are human-reviewed). The 12 active Beta draft languages are German (`de`), French (`fr`), Italian (`it`), Dutch (`nl`), Polish (`pl`), Portuguese (`pt-BR`), Russian (`ru`), Turkish (`tr`), Japanese (`ja`), Korean (`ko`), Simplified Chinese (`zh-CN`), and Traditional Chinese (`zh-TW`).
- Right-to-left interface languages: Full right-to-left mirroring of the desktop layout (for Arabic, Hebrew, Persian, and Urdu) is unscheduled and unlikely. CurveBook hides right-to-left languages in the language picker, and falls back to English if an existing preferences file requests one. Mathematical axes and formulas stay left-to-right.
- A browser version of CurveBook is unscheduled.
- Export font coverage: Release builds bundle **Liberation Sans 2.1.5** for figure exports (covering Latin, Greek, Cyrillic, arrows, and standard scientific symbols). CJK, RTL, and other scripts outside that repertoire depend on fonts you supply through `CURVEBOOK_FONTS_DIR` or `--ttf-font`, or on host operating-system fonts ([Fonts](#fonts-and-rendering)).
- Legacy archives are rejected: CurveBook rejects early pre-CurveBook archive files with `unsupported_format`. It opens current `.curvebook` and `.curvebook.d/` projects, `.cbtemplate` templates, `.cbplate` plate maps, and `.csv`, `.tsv`, `.xlsx`, `.pzfx`, and `.prism` files.
- Calculated Variables support numeric math, Boolean and three-valued logic, conditional aggregates, and window functions. Text manipulation and date arithmetic are outside the Beta scope.
- Release notes: See [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) for the notes, checksums, and build attestations of each release.
