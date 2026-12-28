<!-- Audience: Tier 1 Scientist Guide — keep this overview concise and scientist-friendly; put technical reference details in docs/reference/ and contributor internals in docs/architecture.md. -->
<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-header-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/readme-header-light.svg" />
    <img src="docs/images/readme-header-light.svg" alt="CurveBook — Free, open-source statistics, curve fitting, and publication graphs for the lab." width="760" />
  </picture>
</p>

<p>
  Offline on macOS, Windows, and Linux — opens .pzfx, .prism, .xlsx, and .csv files.<br />
  Built by the <a href="https://hausergroup.org">Hauser Group</a>.
</p>

<p>
  <a href="#downloads"><b>Download</b></a> &nbsp;·&nbsp;
  <a href="https://curvebook.org">curvebook.org</a> &nbsp;·&nbsp;
  <a href="https://curvebook.org/manual/latest/index.html">User Manual</a> &nbsp;·&nbsp;
  <a href="https://curvebook.org/tutorials.html">Tutorials</a> &nbsp;·&nbsp;
  <a href="https://curvebook.org/releases.html">Releases</a> &nbsp;·&nbsp;
  <a href="#citing-curvebook">Cite</a>
</p>

<p>
  <a href="https://curvebook.org/releases.html"><img src="https://img.shields.io/github/v/release/HauserGroup/curvebook?style=flat&label=release&labelColor=24292f&color=384454" alt="Latest release" /></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-24837B?style=flat&labelColor=24292f" alt="License: MIT or Apache-2.0" /></a>
  <a href="https://doi.org/10.5281/zenodo.24687273"><img src="https://img.shields.io/badge/DOI-10.5281%2Fzenodo.24687273-205EA6?style=flat&labelColor=24292f" alt="DOI: 10.5281/zenodo.24687273" /></a>
</p>

<p align="center">
  <img src="docs/images/workspace-split-fit.png" alt="Split view showing a dose-response data table next to a live nonlinear curve fit with confidence bands" width="100%" />
  <br /><sub><b>Live curve fitting:</b> edit values on the left and watch the fit, parameters, and confidence bands update on the right · <a href="examples/dose-response-ic50.curvebook"><code>examples/dose-response-ic50.curvebook</code></a>.</sub>
</p>

> [!NOTE]
> **Pre-1.0 release (`v0.4.0`).** Ready for everyday lab work, though the `.curvebook` project format and analysis defaults are still likely to change before `1.0` — newer releases always open earlier `.curvebook` files, while older releases refuse files saved by a newer version, so keep shared lab computers on the same release until `1.0`. Starting with `1.0`, CurveBook commits to keeping `1.x` project files and defaults stable so labs can upgrade and share files without version friction. If a result looks wrong, a file will not open, or something is unclear, please [open an issue](https://github.com/HauserGroup/curvebook/issues) with a screenshot or small example file.

## A look around

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/workspace-anova-results.png" alt="One-way ANOVA results with assumption checks next to a column graph with significance brackets" width="100%" />
      <p align="center"><sub><b>Statistics with context:</b> ANOVA, assumption checks, multiple comparisons, and linked significance brackets · <a href="examples/one-way-anova.curvebook"><code>examples/one-way-anova.curvebook</code></a>.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/workspace-layout-dark.png" alt="Dark-theme page layout with two linked graphs, significance brackets, and an embedded summary table" width="100%" />
      <p align="center"><sub><b>Figure layouts:</b> arrange linked graphs and summary tables into multi-panel figures (dark theme shown) · <a href="examples/multi-panel-layout.curvebook"><code>examples/multi-panel-layout.curvebook</code></a>.</sub></p>
    </td>
  </tr>
</table>

## Why CurveBook

- **Free forever.** No license keys, subscriptions, or seats that expire when a grant ends. Install it on every lab computer and your own laptop.
- **Private and offline.** Your data never leaves your computer — CurveBook makes no network connections ([privacy policy](https://curvebook.org/privacy.html)).
- **Opinionated and transparent.** Defaults follow published statistical and figure-design guidance, stay visible, and let you override them when your experiment calls for it.
- **Verified methods.** Every statistical test and curve-fitting model cites its published source and is checked against standard reference datasets and independent implementations.
- **Live linked workspace.** Tables, analyses, graphs, and page layouts stay linked — fix a typo or exclude an outlier and every result and figure updates.
- **Works with your existing files.** Open `.pzfx`, `.prism`, `.xlsx`, `.csv`, and `.tsv` files directly, and export publication figures as SVG, PDF, PNG, TIFF, JPEG, EMF, Word (`.docx`), or PowerPoint (`.pptx`).
- **Ready for automation.** Includes a command-line tool and optional AI-assistant integration when you want to script repeat analyses ([beginner's guide](https://curvebook.org/manual/latest/mcp-for-beginners.html)).

See the [User Manual](https://curvebook.org/manual/latest/index.html) for every supported test, curve-fitting model, and graph type, or [Open `.pzfx` files](https://curvebook.org/open-pzfx-files.html) for moving existing lab projects.

## Downloads

Get the latest installer at **[curvebook.org](https://curvebook.org/#downloads)** or **[GitHub Releases](https://github.com/HauserGroup/curvebook/releases)**:

| Platform | How to install |
|---|---|
| **macOS** (11+, Apple Silicon & Intel) | Download the signed `.dmg` from [curvebook.org](https://curvebook.org/#downloads), or run `brew install --cask hausergroup/tap/curvebook`. |
| **Windows** (10 & 11) | Install from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) for automatic updates, or download the signed `.msi` installer. |
| **Linux** (`x86_64` & `aarch64`) | Download the `.tar.gz` archive, unpack it, and run `./install.sh` (no `sudo` needed). |

See the [Get Started guide](https://curvebook.org/manual/latest/get-started.html) for download verification, command-line/FreeBSD packages, and [troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html).

## Quick start

1. **Add data.** Pick a table layout, paste from a spreadsheet, drag in a `.pzfx`, `.prism`, `.xlsx`, or `.csv` file, or open a sample from the start screen.
2. **Analyze.** Click **Analyze…** and choose a test or curve fit. CurveBook creates a linked results sheet, flags assumption checks, and draws a matching graph.
3. **Export.** Style the graph, combine panels on a page layout if needed, and export SVG, PDF, PNG, TIFF, Word (`.docx`), or PowerPoint (`.pptx`).

For a guided walkthrough, see the [Get Started guide](https://curvebook.org/manual/latest/get-started.html) and [Tutorials](https://curvebook.org/tutorials.html).

## Citing CurveBook

If you use CurveBook in published research, please cite it and include the exact version you used (**Help › Cite CurveBook** or **About CurveBook**):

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

Citation managers can read [`CITATION.cff`](CITATION.cff) directly. The concept DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273) always resolves to the latest release.

## License, contributing & developers

- **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. See [NOTICE](NOTICE), [ATTRIBUTION.md](ATTRIBUTION.md), and [`contributors/`](contributors/) for credits and third-party notices.
- **Bugs & security:** Report bugs on [GitHub Issues](https://github.com/HauserGroup/curvebook/issues) and security issues privately per [SECURITY.md](SECURITY.md).
- **Building from source & contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md) and the [Development Guide](docs/development.md) (plus [Architecture](docs/architecture.md) and [Roadmap](docs/ROADMAP.md)).

<sub>CurveBook is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Dotmatics, GraphPad Software, or any other provider of scientific or statistical software. All trademarks and product names are the property of their respective owners.</sub> <!-- brand-ok -->

<p align="center">
  <sub>Built by the <a href="https://hausergroup.org"><b>Hauser Group</b></a>.</sub>
</p>
