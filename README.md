<!-- Audience: Tier 1 Scientist Guide — keep this overview concise and scientist-friendly; put technical reference details in docs/reference/ and contributor internals in docs/architecture.md. -->
<p align="center">
  <img src="assets/app-icon/curvebook-win95-2508.png" alt="CurveBook logo" width="128" />
</p>

<h1 align="center">CurveBook</h1>

<p align="center"><strong>Free, open-source statistics, curve fitting, and publication graphs for the lab.</strong></p>

<p align="center">
  Enter your data, run the right test, fit a curve, and export a figure ready for your paper.<br />
  CurveBook runs on your own computer, works offline, and opens your existing <code>.pzfx</code> and <code>.prism</code> files.
</p>

<p align="center">
  <a href="https://curvebook.org/releases.html"><img src="https://img.shields.io/github/v/release/HauserGroup/curvebook?include_prereleases&style=flat-square&label=Release&color=D96240" alt="Latest release" /></a>
  <img src="https://img.shields.io/badge/Runs%20on-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-4B5563?style=flat-square" alt="Runs on macOS, Windows, and Linux" />
  <a href="https://apps.microsoft.com/detail/9PJ2H7W5LDWJ"><img src="https://img.shields.io/badge/Microsoft%20Store-Windows-0078D4?style=flat-square&logo=microsoft&logoColor=white" alt="Available on Microsoft Store" /></a>
  <a href="#download"><img src="https://img.shields.io/badge/Homebrew-macOS%20Cask-FBB040?style=flat-square&logo=homebrew&logoColor=white" alt="Homebrew Cask for macOS" /></a>
  <a href="https://curvebook.org/privacy.html"><img src="https://img.shields.io/badge/Telemetry-Zero-059669?style=flat-square" alt="Zero telemetry" /></a>
  <img src="https://img.shields.io/badge/Rust-0%25%20unsafe-CE422B?style=flat-square&logo=rust&logoColor=white" alt="Pure Rust with zero unsafe code" />
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-2563EB?style=flat-square" alt="License: MIT or Apache-2.0" /></a>
  <a href="https://github.com/HauserGroup/curvebook/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/HauserGroup/curvebook/ci.yml?branch=main&style=flat-square&label=CI" alt="CI status" /></a>
  <a href="https://doi.org/10.5281/zenodo.24687273"><img src="https://img.shields.io/badge/DOI-10.5281%2Fzenodo.24687273-1682D4?style=flat-square" alt="DOI: 10.5281/zenodo.24687273" /></a>
</p>

<p align="center">
  <a href="#download"><img src="https://img.shields.io/badge/Download%20the%20Beta-D96240?style=for-the-badge" alt="Download the Beta" height="36" /></a>
</p>

<p align="center">
  <a href="https://curvebook.org">Website</a> &middot;
  <a href="https://curvebook.org/manual/latest/index.html">User Manual</a> &middot;
  <a href="https://curvebook.org/tutorials.html">Tutorials</a> &middot;
  <a href="https://curvebook.org/releases.html">Releases</a> &middot;
  <a href="https://curvebook.org/faq.html">FAQ</a> &middot;
  <a href="https://github.com/HauserGroup/curvebook/issues">Report a problem</a>
</p>

<p align="center">
  <img src="docs/images/workspace-split-fit.png" alt="CurveBook split view with a dose-response data table next to a live nonlinear curve fit with confidence bands" width="100%" />
  <br />
  <sub><strong>Dose-response fit:</strong> edit the data on the left and watch the curve, parameters, and confidence bands update on the right.</sub>
</p>

> [!NOTE]
> **CurveBook is in Beta.** It is ready for real analyses, and we want to hear how it works for you. If a result looks wrong, a file will not open, or something is confusing, please [open an issue](https://github.com/HauserGroup/curvebook/issues). Screenshots and small example files help a lot.

<p align="center">
  <a href="#a-look-around">A look around</a> &middot;
  <a href="#why-curvebook">Why CurveBook</a> &middot;
  <a href="#what-you-can-do">What you can do</a> &middot;
  <a href="#download">Download</a> &middot;
  <a href="#your-first-analysis">First analysis</a> &middot;
  <a href="#bringing-your-existing-lab-files">.pzfx &amp; .prism files</a> &middot;
  <a href="#citing-curvebook">Cite</a> &middot;
  <a href="#help-and-feedback">Help</a>
</p>

---

## A look around

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/workspace-anova-results.png" alt="One-way ANOVA results with assumption checks next to a column graph with significance brackets" width="100%" />
      <p align="center"><sub><strong>Statistics with context:</strong> a one-way ANOVA with assumption checks, multiple comparisons, and significance brackets drawn on the linked graph.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/workspace-layout-dark.png" alt="Dark-theme page layout with two linked graphs, significance brackets, and an embedded summary table" width="100%" />
      <p align="center"><sub><strong>Figure layouts:</strong> arrange graphs and result tables into a multi-panel figure at journal size (shown in the dark theme).</sub></p>
    </td>
  </tr>
</table>

---

## Why CurveBook

- **Free.** No licence keys, no subscriptions, and no seats that expire when a grant ends. Install it on every lab computer and on your own laptop.
- **Private.** Your data never leaves your computer. CurveBook has no telemetry, no crash reporter, and no auto-updater, and it makes no network connections ([privacy policy](https://curvebook.org/privacy.html)).
- **Checked.** Every statistical and fitting method cites its published source and is tested against reference datasets (such as the NIST Statistical Reference Datasets) and independent results from established tools such as R and SciPy.
- **Live.** Tables, analyses, graphs, and layouts stay linked. Fix a typo in your data, and every result and figure that depends on it updates.
- **Compatible.** Open the `.pzfx` and `.prism` files you already have, plus `.csv`, `.tsv`, and `.xlsx`. Export figures as SVG, PDF, PNG, TIFF, or EMF.
- **Everywhere.** The same app on macOS, Windows, and Linux, with the interface available in several languages.

---

## What you can do

| You want to… | CurveBook gives you |
|---|---|
| **Enter and organize data** | Tables built for XY, column, grouped, survival, contingency, nested, and other common lab layouts. Enter replicates or mean ± SD/SEM, exclude outliers with one click, and transform data without touching your raw values. |
| **Compare groups** | *t*-tests (with equivalence tests (TOST), Bayes factors (JZS), and bootstrap confidence intervals), one-, two-, and three-way ANOVA, ANCOVA, repeated measures and mixed models, nonparametric tests (including Brunner–Munzel), and multiple-comparison corrections, each with plain-language assumption checks. |
| **Fit curves** | Nonlinear regression with a large library of built-in models (dose-response, binding, enzyme kinetics, exponential decay, and more), or type in your own equation. Compare models, share parameters across data sets, and read unknowns off a standard curve. |
| **Analyze survival and diagnostics** | Kaplan–Meier curves (with restricted mean survival time, RMST), Cox regression, ROC curves, Bland–Altman plots, and contingency tests. |
| **Explore larger data sets** | Correlation, linear, logistic, and negative binomial regression, PCA, and clustering. |
| **Plan an experiment** | Power and sample-size calculations. |
| **Make publication figures** | Scatter, bar, box, violin, bootstrap estimation, omics volcano, survival, heatmap, forest, and histogram plots with error bars, significance brackets, and Crameri / ColorBrewer colorblind-safe palettes. Lay out multi-panel figures and copy them straight into your slides. |
| **Repeat the same work** | Save a project as a template, rerun it on new data, or run it from the command line. |
| **Work with an AI assistant** *(optional)* | Connect an AI assistant such as Claude or ChatGPT through the Model Context Protocol (MCP), and ask it to build tables, run analyses, and draw graphs. Then open the saved project and check every step yourself. See the [beginner's guide](docs/mcp-for-beginners.md) or browse the MCP server listing on [Glama](https://glama.ai/mcp/servers/@HauserGroup/curvebook). |

The [User Manual](https://curvebook.org/manual/latest/index.html) lists every analysis, model, and graph type.

---

## Download

**The easiest way:** go to **[curvebook.org](https://curvebook.org/#downloads)** and click **Download**.

**On Windows from the Microsoft Store:** install the Microsoft-signed package directly from the **[Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ)** — no SmartScreen warnings.

**On macOS with Homebrew:**

```bash
brew install --cask hausergroup/tap/curvebook
```

This installs **CurveBook.app** into **Applications** and makes the `curvebook-cli` command-line tool available in Terminal.

**Want a specific file?** Every release is on the **[GitHub Releases](https://github.com/HauserGroup/curvebook/releases)** page. Look under **Assets** and pick the file for your computer. You can ignore the *Source code* archives.

| Your computer | Recommended download | First launch |
|---|---|---|
| **Mac** (macOS 11 or later, Apple Silicon or Intel) | `curvebook-<version>-macos-universal.dmg` | Open the disk image and drag **CurveBook** into **Applications**. The app is signed and notarized by Apple. |
| **Windows 10 or 11** | [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) | Signed by Microsoft — installs and opens without Windows security warnings. |
| **Linux** (x86_64 or ARM64) | `curvebook-<version>-linux-x86_64.tar.gz` or `…-linux-aarch64.tar.gz` | Unpack with `tar -xzf` and run `./install.sh` (installs into `~/.local` with menu icon and `curvebook-cli`, no `sudo` or FUSE needed), or run `./bin/curvebook` directly. |

`<version>` is the release number shown at the top of the release page. Each installer includes both the desktop app and the `curvebook-cli` command-line tool.

<details>
<summary>Standalone Windows .msi, verifying your download, FreeBSD, and other details</summary>

- **Standalone Windows `.msi` installers** (`curvebook-<version>-windows-x64.msi` and `…-windows-arm64.msi` on GitHub Releases) cannot be code-signed. Windows Defender SmartScreen warns about them (*"Windows protected your PC"* — click **More info**, then **Run anyway**), and Windows 11 Smart App Control blocks them completely. Use the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) unless you specifically need an unsigned `.msi`.
- **Verify the download:** every release includes `SHA256SUMS.txt` and GitHub build attestations, so you can confirm that the file is genuine and complete. The [install guide](https://curvebook.org/manual/latest/get-started.html#verifying-downloads) walks you through it. We especially recommend this if you use an unsigned Windows `.msi`.
- **Linux system-wide install & uninstall:** run `sudo ./install.sh --prefix /usr/local` for a machine-wide install, or run `~/.local/share/curvebook/uninstall.sh` to remove a user install without touching your projects or settings.
- **FreeBSD:** a command-line-only preview (`…-freebsd-x86_64.tar.gz`) is available for scripting and AI-assistant use. It has no desktop app.
- **Licences and software inventory:** each release includes third-party licence notices and a software bill of materials (SBOM).

</details>

---

## Your first analysis

1. **Add data.** Open CurveBook and pick the table type that matches your experiment, or start from a built-in sample. Type your values, paste them from a spreadsheet, or drag in a file.
2. **Analyze.** Click **Analyze…** and choose a test or a curve fit. CurveBook creates a linked results sheet, warns you about assumptions your data may not meet, and draws a matching graph.
3. **Polish and export.** Style the graph, arrange panels on a page layout if you need a multi-panel figure, then export SVG, PDF, PNG, or TIFF, or copy it into your slides.

The [Get Started guide](https://curvebook.org/manual/latest/get-started.html) covers installation, a guided first project, and how to cite CurveBook. For hands-on practice, open any of the built-in example projects on the start screen (**Welcome Hub**) and follow the matching walkthroughs on the [Tutorials page](https://curvebook.org/tutorials.html).

---

## Bringing your existing lab files

CurveBook opens `.pzfx` and `.prism` files directly: use **File › Open** or drag them onto the window. Data tables, replicates, and excluded values come across intact. For many common analysis designs, CurveBook recalculates the saved results live and tells you if anything disagrees. Other saved results open as read-only snapshots, so nothing is silently changed.

You can export tables as CSV, or as data-only `.pzfx` and `.prism` files. Read more in [Open .pzfx files](https://curvebook.org/open-pzfx-files.html) and the [file guide](https://curvebook.org/manual/latest/files.html).

---

## What "Beta" means

The core of CurveBook is complete. Data entry, statistics, curve fitting, graphs, layouts, import, and export all work end to end, and every reference workflow is tested automatically through the real desktop interface. Before version 1.0, we still plan to:

- finish hands-on desktop QA on macOS, Windows, and Linux;
- have native speakers review the remaining translations (English, Spanish, and Danish are reviewed; other languages are marked **[Draft]** in **View › Set UI Locale**).

A browser version is not currently scheduled. The full list of known issues is in the [troubleshooting guide](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

---

## Citing CurveBook

If you use CurveBook in published research, please cite it and include the exact version you used. You can find the version under **Help › Cite CurveBook** or **About CurveBook**. CurveBook can also write a methods paragraph for each analysis.

```text
Jakob Madsen, CurveBook Contributors (2026). CurveBook [Computer software]. https://doi.org/10.5281/zenodo.24687273
```

<details>
<summary>BibTeX</summary>

```bibtex
@software{curvebook,
  author  = {Madsen, Jakob and {CurveBook Contributors}},
  title   = {{CurveBook}},
  year    = {2026},
  license = {MIT OR Apache-2.0},
  doi     = {10.5281/zenodo.24687273},
  url     = {https://github.com/HauserGroup/curvebook}
}
```

</details>

CurveBook is archived on Zenodo under DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273), which always points to the newest version. Each release also has its own DOI on Zenodo if you need to cite one exact version. Citation managers can read [`CITATION.cff`](CITATION.cff) directly. See [How to cite CurveBook](https://curvebook.org/manual/latest/get-started.html#how-to-cite) for more.

---

## Help and feedback

- **Learn:** [User Manual](https://curvebook.org/manual/latest/index.html) · [FAQ](https://curvebook.org/faq.html) · [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html)
- **Report a bug or request a feature:** [GitHub Issues](https://github.com/HauserGroup/curvebook/issues). Please include your CurveBook version and operating system, and attach a small example file if you can.
- **Security problems:** please report them privately, as described in [SECURITY.md](SECURITY.md).

---

## For developers

CurveBook is written in Rust. To build it from source:

```sh
git clone https://github.com/HauserGroup/curvebook.git
cd curvebook
cargo run --release -p curvebook        # desktop app
cargo build --release -p curvebook-cli  # command-line tool and MCP server
```

Start with the [Contributing Guide](CONTRIBUTING.md), then see the [Development Guide](docs/development.md), [Architecture](docs/architecture.md), [Roadmap](docs/ROADMAP.md), and [current status](docs/STATUS.md). Automation is covered in the [CLI](docs/reference/automation/cli.md) and [MCP](docs/mcp.md) references.

---

## License and credits

CurveBook is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. See [NOTICE](NOTICE), [ATTRIBUTION.md](ATTRIBUTION.md), and [`contributors/`](contributors/) for credits and third-party components.

<sub>CurveBook is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Dotmatics, GraphPad Software, or any other provider of scientific or statistical software. All trademarks and product names are the property of their respective owners.</sub> <!-- brand-ok -->
