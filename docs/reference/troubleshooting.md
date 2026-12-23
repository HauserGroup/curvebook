# Troubleshooting, error codes, and known issues

<!-- Audience: Tier 2 Technical Reference (how-to) — OS security workarounds, GPU/MCP diagnostics, error code tables, and Beta known issues belong here; keep get-started.md and faq.html concise for scientists. -->

<!-- Entry pattern (adapted from The Good Docs Project troubleshooting template, MIT-0): a heading that names what the reader sees, then **Cause:** in one or two sentences, then **Fix:** as numbered steps. Keep every existing {#anchor}; other pages link to them. -->

Find the heading that matches what you see. Each entry gives the likely cause and numbered fix steps. This page also summarizes error codes and Beta known issues. For a standard installation or first-time MCP setup, start with [Install CurveBook](get-started.md) or [Using CurveBook with your AI assistant](../mcp-for-beginners.md).

---

## Installation and OS security prompts {#install-issues}

### macOS warns that CurveBook cannot be opened {#macos-gatekeeper}

**Cause:** Release universal `.dmg` installers are signed with an Apple Developer ID and notarized. Gatekeeper usually warns only about an unsigned local build or a quarantined copy from another source.

**Fix:**

1. Verify the file's checksum and build attestation ([Verifying downloads step by step](#verify-download-steps)).
2. Move **CurveBook.app** into `/Applications`, then Control-click **CurveBook.app** and choose **Open** (or open **System Settings › Privacy & Security** and click **Open Anyway**). If you compiled an unsigned copy yourself, clear quarantine on the verified bundle with `xattr -dr com.apple.quarantine /Applications/CurveBook.app`.

### Terminal reports `command not found` for `curvebook-cli` on macOS {#macos-cli-path}

**Cause:** `curvebook-cli` is installed inside the app bundle, which is not on your `PATH`.

**Fix:** Add `/Applications/CurveBook.app/Contents/MacOS` to your `PATH` ([where curvebook-cli is installed](automation/cli.md#install-locations)).

### Windows shows "Windows protected your PC" {#windows-smartscreen}

**Cause:** Standalone Windows `.msi` installers (x64 and ARM64) are Authenticode-signed, but SmartScreen can still prompt on a newly published release until download reputation builds.

**Fix:**

1. Install the Microsoft-signed package from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) (recommended), or
2. Verify the `.msi` installer's Authenticode signature, `SHA256SUMS.txt` hash, and `gh attestation verify` result ([Verifying downloads step by step](#verify-download-steps)), then click **More info** and **Run anyway**.

### Smart App Control blocks the installer {#windows-smart-app-control}

**Cause:** In enforcement mode, Windows 11 Smart App Control can block freshly signed `.msi` installers before reputation is established.

**Fix:** Install CurveBook from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) instead. Microsoft signs the Store package on publication.

### The installer reports a duplicate installer scope {#windows-install-scope}

**Cause:** You cannot mix a per-user install with a machine-wide (`ALLUSERS=1`) install.

**Fix:** Uninstall the existing copy before switching scopes ([Windows install scopes](automation/cli.md#install-locations)).

### Verifying downloads step by step {#verify-download-steps}

These steps check that an installer from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) is intact and was built by CurveBook's release workflow. For what these attestations guarantee, see [Privacy, licences and security](privacy-security.md#verification-meaning).

Download your installer and `SHA256SUMS.txt` from the same release into one folder:

1. **Verify the build provenance of `SHA256SUMS.txt`:** Requires the [GitHub CLI](https://cli.github.com/) signed in with `gh auth login`.

   ```sh
   gh attestation verify SHA256SUMS.txt \
     --repo HauserGroup/curvebook \
     --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
   ```

   For a tagged release, pin the tag with `--source-ref refs/tags/v<version>`. Always keep `--signer-workflow` in the command.

2. **Check your file's SHA-256 hash against `SHA256SUMS.txt`:**

   - **macOS** (prints **OK** next to the matching file):

     ```sh
     shasum -a 256 --check --ignore-missing SHA256SUMS.txt
     ```

   - **Linux** (prints **OK** next to the matching file):

     ```sh
     sha256sum --check --ignore-missing SHA256SUMS.txt
     ```

   - **FreeBSD** (exits cleanly on a match and reports any mismatch):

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

3. **Optional — verify the signed CycloneDX 1.5 SBOM attestation on an installer or FreeBSD archive:**

   ```sh
   gh attestation verify <downloaded-file> \
     --repo HauserGroup/curvebook \
     --predicate-type https://cyclonedx.org/bom \
     --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
   ```

   You can also run `gh attestation verify` (without `--predicate-type`) directly on any downloaded installer. If a check fails, delete the file, download a fresh copy, and follow [If a check fails](privacy-security.md#verification-fails).

### Older Linux AppImages fail with a FUSE error {#linux-fuse}

You see `dlopen(): error loading libfuse.so.2` or `AppImages require FUSE to run` when launching a legacy `.AppImage`.

**Cause:** Current Linux releases ship as self-contained `.tar.gz` archives and do not require FUSE.

**Fix:**

1. Download the current `curvebook-<version>-linux-x86_64.tar.gz` (or `aarch64`) archive from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases), unpack it, and run `./install.sh` (or `./bin/curvebook` directly).
2. If you must run an older `.AppImage`, extract it once without FUSE: `./curvebook-<version>-linux-x86_64.AppImage --appimage-extract` and run `./squashfs-root/AppRun`.

---

## Fonts and rendering issues {#fonts-and-rendering}

### CJK, right-to-left, or specialized characters are missing {#missing-glyphs}

**Cause:** Release builds bundle **Liberation Sans 2.1.5** (Latin, Greek, Cyrillic, and scientific symbols) and fall back to `CURVEBOOK_FONTS_DIR`, host system fonts, and then built-in vector stroke outlines (see [Export typography and cross-platform parity](graphs.md#export-typography)). Minimal Linux or FreeBSD systems often lack CJK or RTL system fonts.

**Fix:** Use one of these options:

1. Install system TrueType or OpenType fonts that cover the missing script (for example, Noto Sans CJK).
2. Point `CURVEBOOK_FONTS_DIR` to a folder of `.ttf` or `.otf` files; CurveBook checks it before host fonts for uncovered characters.
3. Pass `--ttf-font <path>` to `curvebook` or `curvebook-cli` to override the font for PDF exports.

### Preflight warns about small text or thin lines {#preflight-warnings}

You see small-font, hairline-stroke, or text-outside-canvas warnings.

**Cause:** Shrinking a figure for a narrow journal column also shrinks its labels and strokes.

**Fix:**

1. Run **File › Export › Check Before Export** to list each flagged label or stroke.
2. In [page-layout resizing](graphs.md#page-layouts), lock typography and line weights at exact point sizes rather than scaling proportionally so labels stay at 5.0 pt or larger and strokes at 0.25 pt or thicker.

### The desktop window is blank or fails with a GPU error {#gpu-graphics}

The window opens blank, closes immediately on launch, or reports a graphics error (`RequestAdapterError`, `RequestDeviceError`, `CreateSurfaceError`, `NoSurfaceFormatsAvailable`, or `GPU device lost`).

**Cause:** The desktop window uses native GPU acceleration (Metal on macOS; DirectX 12 by default on Windows with automatic safe-mode fallback across launches; Vulkan or OpenGL on Linux). Outdated drivers, hybrid-GPU handoffs, or virtual machines without 3D acceleration can cause startup crashes or blank frames.

**Fix:**

1. Update your OS and graphics drivers (in a VM, enable host 3D acceleration).
2. If CurveBook crashes during GPU startup, relaunch it once to trigger automatic compatibility mode (stored in `gpu-startup-state.json` beside `startup.log`; delete that file to retry the default backend).
3. Override the graphics backend from a terminal if needed:
   - **Linux / Windows:** Run `WGPU_BACKEND=gl curvebook` (or `vulkan`, or `dx12` on Windows), or set `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1`.
   - **Windows hybrid-GPU blank window:** Try `$env:WGPU_POWER_PREF = 'high'; $env:WGPU_DX12_PRESENTATION_SYSTEM = 'Visual'; curvebook` in PowerShell.
   - **macOS:** Metal is the only backend; if a virtualized adapter is rejected, try `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1 curvebook`.
4. For headless CPU-only work, use `curvebook-cli` or `curvebook-cli mcp`, which run all statistics, fits, and figure exports without a GPU.

When reporting a Windows startup issue, attach `%LOCALAPPDATA%\CurveBook\startup.log` (or `%LOCALAPPDATA%\Packages\JakobSture.CurveBook_*\LocalCache\Local\CurveBook\startup.log` for Microsoft Store installs).

---

## MCP, CLI, and `--control` automation {#mcp-and-cli}

### A file argument fails with `path_escape` {#path-escape}

**Cause:** Every file argument (`path`, `out`, `image_path`, and linked import paths) must stay inside `--workdir`. Arguments may not use `..` traversal or follow symlinks outside it.

**Fix:** Use paths relative to `--workdir` (such as `study.curvebook` or `exports/figure.pdf`), move the file inside `--workdir`, or choose a wider `--workdir`.

### MCP fails when started through a shell wrapper {#mcp-wrapper-stdout}

**Cause:** `curvebook-cli mcp` reserves `stdout` strictly for JSON-RPC 2.0 messages and writes diagnostics to `stderr`. A shell profile or wrapper that prints banners to `stdout` corrupts the stream.

**Fix:** Run the compiled binary directly. If you must use a wrapper, send its banners and logs to `stderr` ([MCP reference](automation/mcp.md)).

### `--control` refuses to start {#control-binding}

**Cause:** `--control <port>` accepts ports `1` through `65535` and rejects port `0`.

**Fix:** Choose a port in that range. The listener binds only to `127.0.0.1`, so connect locally and pass the authentication token via `CURVEBOOK_CONTROL_TOKEN` or `--control-token-file` rather than on the command line.

### MCP client cannot connect {#mcp-connection}

**Cause:** Usually the client cannot find `curvebook-cli`, the `--workdir` folder is missing, the client expects an explicit transport, or something writes non-JSON output to `stdout`.

**Fix:**

1. Use absolute paths for both `"command"` (for example `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli` on macOS) and `--workdir`, and make sure the `--workdir` folder already exists.
2. Do not rely on `PATH` (fixes `command not found` and `ENOENT` in GUI clients launched from the Dock or Start menu).
3. Add `"type": "stdio"` if your client requires an explicit transport:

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

4. Test the JSON-RPC handshake directly in a terminal:

   ```sh
   printf '%s\n' \
     '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"check","version":"0"}}}' \
     '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
     '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
     | /absolute/path/to/curvebook-cli mcp --workdir /path/to/workspace
   ```

   A healthy server prints an `initialize` result (`serverInfo.name: "curvebook"`) and a `tools/list` result.
5. Keep `stdout` clean of wrapper banners and logs.

### Error codes after the client connects {#mcp-errors-after-connect}

| Symptom | Cause | Fix |
|---|---|---|
| `code: "path_escape"` (`policy`) | Requested path is outside `--workdir` | Move the file inside `--workdir`, or choose a wider `--workdir` |
| `code: "conflict"` on a `ui_*` tool | Headless mode has no desktop window | Attach to a desktop window with `--control-port` |
| `code: "io_error"` (`failed to connect to desktop control port`) | No desktop control listener is running on that port | Start `curvebook --control <port>` first, or omit `--control-port` |
| `code: "bad_input"` (`invalid or missing control authentication token`) | Desktop app rejected the control token | Pass the running instance's token in `CURVEBOOK_CONTROL_TOKEN` or the token file |
| `control token must be at least 16 bytes long` | The token you chose is too short | Use a random token of at least 16 bytes in both the app and the client, or let CurveBook generate one |
| `usage error: invalid --control-port` | Port is out of range | Choose an integer from `1` to `65535` |

Connection notes:

- In headless mode, the MCP server starts even when `--control-port` points to a port with no listener; `io_error` appears when you call a tool (see [attachment modes](automation/mcp.md#attachment-modes-and-filesystem-policy)).
- Never disable control authentication. Use the per-user token described in the [control protocol reference](automation/control-and-batch.md#loopback-desktop-control-protocol---control).

---

## Crash recovery and file loading {#recovery-and-files}

### CurveBook shows a recovery warning after an unexpected exit {#recovery-warning}

**Cause:** After an unexpected exit, CurveBook replays `snapshot.curvebook` and valid lines of `ops.journal` up to the last intact CRC-32 record. If the final line is truncated, CurveBook skips it and displays this warning.

**Fix:** Check that your most recent edits are present, redo any missing edits, and save the project.

### Opening or saving fails with `unsupported_version` {#unsupported-version}

**Cause:** A newer CurveBook schema version saved the file. To protect your data, CurveBook refuses to overwrite newer files.

**Fix:** Open the file with the newer release, or save to a different path.

### Opening fails with `corrupt_data` or a CRC mismatch {#corrupt-data}

**Cause:** Either the `.curvebook` ZIP archive is truncated, or `.curvebook.d/document.json` was edited by hand without updating checksums in `manifest.json`.

**Fix:** Copy the file again from its source, restore from backup, or undo the manual edit to `document.json`.

Related behavior:

- When a `curvebook.lock` lease is already active, CurveBook assigns each new window its own recovery folder and reclaims stale leases from dead local processes.
- Set `CURVEBOOK_NO_PREFS=1` to launch without reading or writing preferences or recovery state.

---

## Error codes and limits {#error-codes}

Every validation, format, policy, solver, and I/O failure reports a stable `snake_case` error code. See the [Tables & Error Codes Registry](registry/tables.html#error-codes) for the full list, [Control protocol and batch errors](automation/control-and-batch.md#error-codes) for wire payload fields, and [Files, import and export](files.md) for container and version limits (schema version 12 for projects, version 1 for `.cbplate` and `preferences.json`).

---

## Known issues and Beta scope {#known-issues}

- **Supported platforms:** CurveBook ships native desktop GUI (`curvebook`), CLI (`curvebook-cli`), and MCP (`curvebook-cli mcp`) binaries for macOS, Windows (x64 and ARM64), and Linux (x86_64 and ARM64). FreeBSD (x86_64) is a CLI-only package. A browser version is unscheduled.
- **Windows packages:** Beta does not ship 32-bit Windows (x86) builds or portable `.zip` archives. The [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) package is recommended for automatic updates; standalone x64 and ARM64 `.msi` installers are Authenticode-signed with RFC 3161 timestamps.
- **Languages and RTL:** English, Spanish, and Danish are native-speaker reviewed; other active Beta languages carry a `[Draft]` label in **View › Language**, and full RTL layout mirroring is unscheduled. See [UI locales and Beta translation status](settings.md#locales) and [Right-to-left (RTL) and bidirectional text](settings.md#rtl-mirroring).
- **Export fonts:** Release builds bundle **Liberation Sans 2.1.5**; CJK, RTL, and specialized scripts rely on `CURVEBOOK_FONTS_DIR`, `--ttf-font`, or host system fonts (see [Export typography and cross-platform parity](graphs.md#export-typography)).
- **Calculated Variables scope:** Numeric math, Boolean and three-valued logic, conditional aggregates, and window functions are supported; date arithmetic is outside the Beta scope.
- **Release notes:** See [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) for release notes, checksums, and build attestations.
