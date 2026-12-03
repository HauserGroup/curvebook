# Using CurveBook with your AI assistant

<!-- Audience: Tier 1 Scientist Guide (tutorial) — keep sentences short and plain; put full MCP tool schemas, flags, and protocol details in docs/reference/automation/mcp.md. -->

Connect CurveBook to your AI assistant to run analyses, fit curves, and make graphs in plain English. CurveBook runs offline on your computer and saves standard `.curvebook` files you can open in the [desktop app](reference/desktop-gui.md).

---

## The Easy Way

### One-click install in Claude Desktop (`.mcpb`)

Download the `.mcpb` bundle for your computer from the [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) page (for example `curvebook-<version>-macos-universal.mcpb` on macOS, or `curvebook-<version>-windows-x64.mcpb` / `arm64.mcpb` on Windows):

1. Open Claude Desktop and go to **Settings › Extensions › Advanced › Install Extension** (or double-click the `.mcpb` file).
2. Choose the folder where you keep your research data when prompted.
3. Start a new chat and try the prompt below.

### Or ask your AI assistant to set it up

First, [install CurveBook](reference/get-started.md). Then open your desktop AI app and say:

> "Hey Claude, set up curvebook as an MCP server"

or:

> "Hey ChatGPT, set up curvebook for MCP"

If it asks for a folder, give it the folder where you keep your data. Restart your AI app when it finishes.

Need to set it up by hand (Cursor, Windsurf, VS Code, or ChatGPT/Codex)? Jump to [Manual setup](#manual-setup).

---

## Try it out {#try-it-out}

Start a new chat and paste this prompt:

> Use CurveBook to compare two groups:
> - Control: 10.2, 9.8, 10.5, 10.0, 10.1
> - Treated: 14.1, 13.8, 14.5, 13.9, 14.2
>
> Run a Welch's t test and show the summary and P value. Make a box-and-whisker graph with individual points, export comparison.png and comparison.pdf, and save first-example.curvebook.

CurveBook runs the analysis locally and saves the figures and `first-example.curvebook` in your data folder. Open that file in the CurveBook desktop app to inspect the data, check diagnostics, or polish the graph.

This works both ways. You can edit a project in the desktop app, then ask your AI assistant for follow-up fits or batch exports.

### Things you can ask for

- **Curve fitting:** *"Fit a four-parameter logistic curve to Dose response and report the EC50 with its 95% confidence interval."*
- **Group comparisons:** *"Import experiment.csv, run a one-way ANOVA with Tukey's test, and list significant differences."*
- **Survival analysis:** *"Import survival.csv, plot Kaplan–Meier curves, and compare them with a log-rank test."*
- **Publication figures:** *"Export every graph in study.curvebook as 300 DPI PNG and vector PDF."*
- **Existing `.pzfx` and `.prism` files:** *"Open old-assay.pzfx, list its tables, and run an unpaired t test on the first one."*

---

## Manual setup {#manual-setup}

If the easy way did not work, add CurveBook to your AI app's MCP config file once. Use a desktop AI app, not a web browser, because browser chat cannot run local programs.

### Claude Desktop, Cursor, and Windsurf (JSON)

In Claude Desktop, choose **Settings › Developer › Edit Config**. In Cursor, Windsurf, or other MCP apps, open the app's MCP settings (`mcp.json`). Add this entry, replacing `YOURNAME` and the folder path with your own:

```json
{
  "mcpServers": {
    "curvebook": {
      "command": "/Applications/CurveBook.app/Contents/MacOS/curvebook-cli",
      "args": ["mcp", "--workdir", "/Users/YOURNAME/Documents/MyResearchData"]
    }
  }
}
```

Use the `command` path for your operating system:

```text
macOS:   /Applications/CurveBook.app/Contents/MacOS/curvebook-cli
Windows: C:\Users\YOURNAME\AppData\Local\Programs\CurveBook\curvebook-cli.exe
Linux:   <extracted-folder>/squashfs-root/usr/bin/curvebook-cli
```

- **Windows:** Write each backslash twice (`\\`) in JSON, and type your real username instead of environment variables.
- **Linux:** Extract the AppImage once with `--appimage-extract` ([CLI install locations](reference/automation/cli.md#install-locations)).
- **FreeBSD or source builds:** See [CLI install locations](reference/automation/cli.md#install-locations) or the [developer MCP guide](mcp.md).

Save the file, then fully quit and reopen your AI app.

### ChatGPT and Codex {#chatgpt-work-and-codex}

Add CurveBook in the ChatGPT desktop app's MCP settings, or add this block to `~/.codex/config.toml` (on Windows, `%USERPROFILE%\.codex\config.toml`):

```toml
[mcp_servers.curvebook]
command = "/Applications/CurveBook.app/Contents/MacOS/curvebook-cli"
args = ["mcp", "--workdir", "/Users/YOURNAME/Documents/MyResearchData"]
```

Use the path for your operating system from above. On Windows, single quotes like `'C:\Users\YOURNAME\...'` let you write single backslashes. Save and restart the app.

---

## Privacy and troubleshooting

- **Your data stays local:** CurveBook runs offline, collects no telemetry, and can only access files inside your `--workdir` folder ([Privacy and Security](reference/privacy-security.md)). What your AI app does with the results you share follows that app's own privacy policy ([Privacy Policy](privacy.html)).
- **Tools do not appear:** Check the path and punctuation in your config file, then fully quit and reopen your AI app.
- **"Access denied" error:** Move your files into your `--workdir` folder, or point `--workdir` to a folder that contains them.
- **More help:** See [MCP connection troubleshooting](reference/troubleshooting.md#mcp-connection) or the [MCP reference](reference/automation/mcp.md).
