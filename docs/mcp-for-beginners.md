# Using CurveBook with your AI assistant

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put full MCP tool schemas, flags, and protocol details in docs/reference/automation/mcp.md. -->

Connect CurveBook to your AI assistant to run analyses, fit curves, and make graphs in plain English. CurveBook has no built-in AI and never sends your data to an AI service. You bring your own assistant; CurveBook gives it local tools and saves standard `.curvebook` files you can open in the [desktop app](reference/desktop-gui.md).

---

## Two ways to work {#two-ways-to-work}

- **In the background (default):** Your assistant reads and writes files in your data folder without opening the CurveBook window. This is the quickest setup for batch exports, follow-up fits, and everyday chat workflows.
- **With the app open:** Attach your assistant to a running CurveBook window to watch tables, analyses, and graphs update live on screen. See [Attachment modes](reference/automation/mcp.md#attachment-modes-and-filesystem-policy) in the MCP server reference for how to connect to a live window.

---

## The easy way

### One-click install in Claude Desktop (`.mcpb`)

Download the `.mcpb` bundle for your computer from the [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) page (for example `curvebook-<version>-macos-universal.mcpb` on macOS, or `curvebook-<version>-windows-x64.mcpb` / `arm64.mcpb` on Windows):

1. Open Claude Desktop and go to **Settings › Extensions › Advanced › Install Extension** (or double-click the `.mcpb` file).
2. Choose the folder where you keep your research data when prompted.
3. Start a new chat and try the prompt below.

### Other MCP apps

First, [install CurveBook](reference/get-started.md). Then follow the [manual client setup](reference/automation/mcp.md#manual-setup) in the MCP server reference to add CurveBook to Claude Desktop, Cursor, Windsurf, or ChatGPT and Codex.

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
- **Pre-flight audit:** *"Audit study.curvebook before submission and summarize any statistical or exclusion warnings."*
- **Existing `.pzfx` and `.prism` files:** *"Open old-assay.pzfx, list its tables, and run an unpaired t test on the first one."*

---

## Manual setup {#manual-setup}

If the one-click install did not work, or if you use another desktop AI app (such as Cursor, Windsurf, ChatGPT, or Codex), add CurveBook to your AI app's MCP configuration file once. Use a desktop AI app rather than a web browser, because browser chat cannot run local programs.

See [Manual client setup](reference/automation/mcp.md#manual-setup) in the MCP server reference for exact JSON and TOML config snippets for macOS, Windows, Linux, and FreeBSD.

---

## Privacy and troubleshooting

- **Your data stays local:** CurveBook runs offline, collects no telemetry, and can only access files inside your data folder ([Privacy and Security](reference/privacy-security.md)). What your AI app does with the results you share follows that app's own privacy policy ([Privacy Policy](privacy.html)).
- **Tools do not appear:** Check the path and punctuation in your config file, then fully quit and reopen your AI app.
- **"Access denied" error:** Move your files into your data folder, or change the data folder in your extension settings.
- **More help:** See [MCP connection troubleshooting](reference/troubleshooting.md#mcp-connection) or the [MCP server reference](reference/automation/mcp.md).
