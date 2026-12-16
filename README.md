<!-- Audience: Tier 1 Scientist Guide — keep this overview concise and scientist-friendly; put technical reference details in docs/reference/ and contributor internals in docs/architecture.md. -->
<p align="center">
  <img src="assets/app-icon/curvebook-win95-2508.png" alt="CurveBook app icon" width="128" />
</p>

<h1 align="center">CurveBook</h1>

<p align="center">
  <b>Free, open-source statistics, curve fitting, and publication graphs for the lab.</b>
</p>

<p align="center">
  Enter your data, run the right test, fit a curve, and export a figure ready for your paper.<br />
  Runs locally on macOS, Windows, and Linux, and opens existing <code>.pzfx</code> and <code>.prism</code> files.<br />
  Built by the <a href="https://hausergroup.org"><b>Hauser Group</b></a> (<a href="https://hausergroup.org">hausergroup.org</a>).
</p>

<p align="center">
  <a href="https://curvebook.org/releases.html"><img src="https://img.shields.io/github/v/release/HauserGroup/curvebook?style=flat-square&label=release&color=D96240" alt="Latest release" /></a>
  <img src="https://img.shields.io/badge/pure-Rust-B83A24?style=flat-square&logo=rust&logoColor=white" alt="Written in pure Rust" />
  <img src="https://img.shields.io/badge/runs%20on-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-555555?style=flat-square" alt="Runs on macOS, Windows, and Linux" />
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-555555?style=flat-square" alt="License: MIT or Apache-2.0" /></a>
  <a href="https://doi.org/10.5281/zenodo.24687273"><img src="https://img.shields.io/badge/DOI-10.5281%2Fzenodo.24687273-555555?style=flat-square" alt="DOI: 10.5281/zenodo.24687273" /></a>
</p>

<p align="center">
  <a href="#downloads"><img src="https://img.shields.io/badge/Download%20CurveBook-D96240?style=for-the-badge" alt="Download CurveBook" height="36" /></a>
</p>

<p align="center">
  <a href="https://curvebook.org"><b>curvebook.org</b></a> ·
  <a href="https://hausergroup.org"><b>hausergroup.org</b></a> ·
  <a href="https://curvebook.org/manual/latest/index.html">User Manual</a> ·
  <a href="https://curvebook.org/tutorials.html">Tutorials</a> ·
  <a href="https://curvebook.org/releases.html">Releases</a>
</p>

<br />

<p align="center">
  <img src="docs/images/workspace-split-fit.png" alt="Split view showing a dose-response data table next to a live nonlinear curve fit with confidence bands" width="100%" />
  <br /><sub><b>Live curve fitting:</b> edit values on the left and watch the fit, parameters, and confidence bands update on the right · <a href="examples/dose-response-ic50.curvebook"><code>examples/dose-response-ic50.curvebook</code></a>.</sub>
</p>

> [!NOTE]
> **Pre-1.0 release (`v0.2.0`).** The core app is ready for real analyses. If a result looks wrong, a file will not open, or something is unclear, please [open an issue](https://github.com/HauserGroup/curvebook/issues) with a screenshot or small example file.

<p align="center">
  <a href="#a-look-around">A look around</a> ·
  <a href="#why-curvebook">Why CurveBook</a> ·
  <a href="#downloads">Downloads</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#citing-curvebook">Cite</a> ·
  <a href="#license-and-credits">License</a>
</p>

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

- **Free.** No licence keys, subscriptions, or seats that expire when a grant ends. Install it on every lab computer and on your own laptop.
- **Private.** Your data never leaves your computer. CurveBook works offline and makes no network connections ([privacy policy](https://curvebook.org/privacy.html)).
- **Opinionated, and we show our work.** CurveBook takes positions on statistics, figure design, and the interface instead of offering every option equally. Every position states its reason and cites published evidence wherever it exists. Defaults stay visible, and you can usually depart from them.
- **Verified.** Every statistical and fitting method cites its published source and is tested against reference datasets (including NIST StRD) and independent R and SciPy results.
- **Live.** Tables, analyses, graphs, and layouts stay linked. Fix a typo in your data and every dependent result and figure updates.
- **Compatible.** Open `.pzfx` and `.prism` files directly alongside `.csv`, `.tsv`, and `.xlsx`. Export figures as SVG, PDF, PNG, TIFF, JPEG, EMF, Word (`.docx`), or PowerPoint (`.pptx`).
- **Everywhere.** One native desktop app on macOS, Windows, and Linux, plus a command-line tool (`curvebook-cli`) and an optional Model Context Protocol (MCP) server for AI assistants.

See the [User Manual](https://curvebook.org/manual/latest/index.html) for every supported test, curve-fitting model, and graph type, [Open `.pzfx` files](https://curvebook.org/open-pzfx-files.html) for lab file migration, or the [MCP beginner's guide](https://curvebook.org/manual/latest/mcp-for-beginners.html) to pair CurveBook with an AI assistant.

## Downloads

Get the latest installer at **[curvebook.org](https://curvebook.org/#downloads)** or pick a file from **[GitHub Releases](https://github.com/HauserGroup/curvebook/releases)**.

| Platform | Recommended download | Notes |
|---|---|---|
| **macOS** (11+, Apple Silicon & Intel) | `curvebook-<version>-macos-universal.dmg` | Signed and notarized by Apple; drag **CurveBook** to **Applications**. |
| **Windows** (10 & 11) | [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) or `curvebook-<version>-windows-x64.msi` / `…-arm64.msi` | Microsoft Store is recommended for automatic updates; standalone `.msi` installers on GitHub Releases are Authenticode-signed. |
| **Linux** (`x86_64` & `aarch64`) | `curvebook-<version>-linux-x86_64.tar.gz` | Unpack with `tar -xzf` and run `./install.sh` (no `sudo` or FUSE needed), or run `./bin/curvebook` directly (`aarch64` also available). |

Each desktop package includes `curvebook-cli`.

<details>
<summary>Other install options, download verification, and troubleshooting</summary>

- **macOS via Homebrew:** `brew install --cask hausergroup/tap/curvebook` installs **CurveBook.app** and `curvebook-cli`.
- **Standalone Windows `.msi` installers:** `curvebook-<version>-windows-x64.msi` and `…-windows-arm64.msi` on GitHub Releases are Authenticode-signed with RFC 3161 timestamps. On brand-new releases, Windows Defender SmartScreen may still prompt until download reputation builds — use the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) for automatic updates or see [Troubleshooting: Windows security prompts](https://curvebook.org/manual/latest/troubleshooting.html#windows-smartscreen).
- **Verifying downloads:** Every release ships `SHA256SUMS.txt` and GitHub build attestations ([verification guide](https://curvebook.org/manual/latest/get-started.html#verifying-downloads)), plus third-party licence notices and an SBOM.
- **Linux system-wide install & uninstall:** Run `sudo ./install.sh --prefix /usr/local` for a machine-wide install, or `~/.local/share/curvebook/uninstall.sh` to remove a user install without touching your projects or settings.
- **FreeBSD:** A command-line preview (`…-freebsd-x86_64.tar.gz`) is available for scripting and MCP use.
- **Known issues:** See the [FAQ](https://curvebook.org/faq.html) and [troubleshooting guide](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

</details>

## Quick start

1. **Add data.** Open CurveBook and pick a table layout, paste from a spreadsheet, drag in a `.pzfx`/`.prism`/`.csv` file, or open a sample on the start screen.
2. **Analyze.** Click **Analyze…** and choose a test or curve fit. CurveBook creates a linked results sheet, flags assumption checks, and draws a matching graph.
3. **Export.** Style the graph, combine panels on a page layout if needed, and export SVG, PDF, PNG, TIFF, Word (`.docx`), or PowerPoint (`.pptx`).

For a guided walkthrough, see the [Get Started guide](https://curvebook.org/manual/latest/get-started.html) and [Tutorials](https://curvebook.org/tutorials.html).

### Building from source

```sh
git clone https://github.com/HauserGroup/curvebook.git
cd curvebook
cargo run --release -p curvebook        # desktop app
cargo build --release -p curvebook-cli  # CLI and MCP server
```

Start with [CONTRIBUTING.md](CONTRIBUTING.md), then see the [Development Guide](docs/development.md), [Architecture](docs/architecture.md), [Roadmap](docs/ROADMAP.md), and [CLI](docs/reference/automation/cli.md) / [MCP](docs/reference/automation/mcp.md) references.

## Citing CurveBook

If you use CurveBook in published research, please cite it and include the exact version you used (found under **Help › Cite CurveBook** or **About CurveBook**).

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

Citation managers can read [`CITATION.cff`](CITATION.cff) directly. The concept DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273) always resolves to the latest release; see [How to cite CurveBook](https://curvebook.org/manual/latest/get-started.html#how-to-cite) for version-specific DOIs.

## License and credits

CurveBook is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. See [NOTICE](NOTICE), [ATTRIBUTION.md](ATTRIBUTION.md), and [`contributors/`](contributors/) for credits and third-party notices.

Report bugs on [GitHub Issues](https://github.com/HauserGroup/curvebook/issues) and security issues privately per [SECURITY.md](SECURITY.md).

<sub>CurveBook is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Dotmatics, GraphPad Software, or any other provider of scientific or statistical software. All trademarks and product names are the property of their respective owners.</sub> <!-- brand-ok -->

<p align="center">
  <sub>Built by the <a href="https://hausergroup.org"><b>Hauser Group</b></a> (<a href="https://hausergroup.org">hausergroup.org</a>) at the University of Copenhagen.</sub>
</p>
