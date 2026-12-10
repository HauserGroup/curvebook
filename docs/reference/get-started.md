# Install CurveBook

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put command-line, checksum, and troubleshooting details in automation/cli.md, privacy-security.md, or troubleshooting.md. -->

CurveBook is free and runs on your own computer. It works offline and never sends your data anywhere. Installing it takes about two minutes.

---

## 1. Download CurveBook {#installing-packages}

Go to [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) for Mac and Linux, or use the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) on Windows:

| Your computer | Recommended download |
|---|---|
| **Mac** (macOS 11 or later) | `curvebook-<version>-macos-universal.dmg` |
| **Windows 10 or 11** | [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) (signed by Microsoft) |
| **Linux** (most PCs) | `curvebook-<version>-linux-x86_64.tar.gz` |
| **Linux on ARM** | `curvebook-<version>-linux-aarch64.tar.gz` |

`<version>` is the release number. On Windows, use the Microsoft Store: standalone `.msi` installers on GitHub Releases cannot be code-signed and may be blocked by Windows. You can ignore other release files such as **Source code**.

---

## 2. Install and open it {#install}

### Mac {#install-macos}

1. Double-click the downloaded `.dmg` file.
2. Drag **CurveBook** into the **Applications** folder.
3. Open **CurveBook** from **Applications**.

Or install with [Homebrew](https://brew.sh/), which also puts `curvebook-cli` on your `PATH`:

```bash
brew install --cask hausergroup/tap/curvebook
```

The Mac app is signed and checked by Apple, so it opens without warnings.

### Windows {#install-windows}

Install CurveBook from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ). Microsoft signs Store packages, so they install without security warnings.

Standalone `.msi` installers cannot be code-signed. Windows Defender SmartScreen warns about them, and Windows 11 Smart App Control blocks them completely. Use the Microsoft Store unless you specifically need an unsigned `.msi`:

1. Double-click the downloaded `.msi` file.
2. If Windows shows *"Windows protected your PC"*, click **More info**, then **Run anyway**.
3. Follow the installer. Then open **CurveBook** from the Start menu.

If Windows blocks the `.msi` installer completely, install from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) or see [Windows security prompts](troubleshooting.md#windows-smartscreen).

### Linux {#install-linux}

1. Unpack the downloaded `.tar.gz` archive (double-click in your file manager, or run `tar -xzf curvebook-<version>-linux-x86_64.tar.gz`).
2. Open a terminal in the unpacked folder and run `./install.sh`.
3. Open **CurveBook** from your application menu (no `sudo` or FUSE required).

You can also run `./bin/curvebook` or `./bin/curvebook-cli` directly from the unpacked folder without installing. For custom install paths or command-line setup, see [Where curvebook-cli is installed](automation/cli.md#install-locations).

### FreeBSD {#install-freebsd}

FreeBSD has a command-line-only version without the desktop app. See [Where curvebook-cli is installed](automation/cli.md#install-locations).

---

## 3. Make your first graph {#first-project}

1. When CurveBook opens, click **Sample Data** on the welcome screen to load an example. Or click **New Data Table** to type or paste your own data.
2. Click **Analyze** on the toolbar and choose a test or curve fit to create a results sheet. If your project does not already have a graph for that table (for example after running ordinary descriptive statistics), choose **Insert › New Graph…** to add a linked graph.
3. Change any value in the table. The results and the graph update right away.
4. To save the graph for a paper or slide, choose **File › Export › Figure…**.

Continue with [Your first curve fit](desktop-gui.md) to walk through the rest of the workspace.

---

## Checking your download (optional) {#verifying-downloads}

Each release includes a list of checksums. With it, you can confirm that your file downloaded completely and really came from CurveBook. This is especially important if you use an unsigned Windows `.msi` installer instead of the Microsoft Store. The [step-by-step commands](troubleshooting.md#verify-download-steps) take a few minutes.

If a check fails, do not install the file. Download it again, and [report the problem](privacy-security.md#security-reporting) if it keeps failing.

---

## Updating and uninstalling {#updating-and-uninstalling}

### Updating {#updating}

CurveBook never connects to the internet, so it does not update itself. To update, download the new version from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases) and install it over the old one (or run `brew upgrade --cask hausergroup/tap/curvebook` if you installed with Homebrew). On Linux, unpack the new archive and run `./install.sh` again. Your settings and projects are kept.

### Uninstalling {#uninstalling}

- **Mac:** Drag **CurveBook** from **Applications** to the Trash (or run `brew uninstall --cask curvebook` if you installed with Homebrew; add `--zap` to remove saved settings too).
- **Windows:** Open **Settings › Apps › Installed apps** and uninstall **CurveBook**.
- **Linux:** Run `~/.local/share/curvebook/uninstall.sh` (or delete the unpacked folder if you ran it without installing).

Your project files stay where you saved them. To remove saved settings too, see [settings and storage paths](settings.md#storage-paths).

---

## How to cite CurveBook {#how-to-cite}

If you publish results made with CurveBook, please cite it and say which version you used. The quickest way is **Help › Cite CurveBook**, which copies a ready-made reference. The **Cite** button in a result's **Methods** panel does the same.

Reference (add your version number):

```text
Jakob Madsen, CurveBook Contributors (2026). CurveBook [Computer software]. https://doi.org/10.5281/zenodo.24687273
```

BibTeX:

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

The DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273) always points to the newest version. Each release also has its own DOI on Zenodo. Reference managers can read [`CITATION.cff`](https://github.com/HauserGroup/curvebook/blob/main/CITATION.cff) directly.

---

## Next steps {#next-steps}

- Follow the [Your first curve fit](desktop-gui.md) tutorial.
- Follow a worked example:
  - [Convert `.prism` and `.pzfx` files to CSV](workflows/convert-pzfx-files-to-csv.md)
  - [One-way ANOVA with Tukey, and exporting the results](workflows/one-way-anova-tukey-export.md)
  - [Fit a dose-response curve and find the EC50](workflows/dose-response-curve-ec50.md)
  - [Kaplan–Meier survival with log-rank and number at risk](workflows/kaplan-meier-survival-log-rank.md)
  - [Make a publication figure](workflows/make-a-publication-figure.md)
- Open your [.pzfx and .prism files](../open-pzfx-files.html).
- Connect an AI assistant with [Using CurveBook with your AI assistant](../mcp-for-beginners.md).
- Something not working? See [Troubleshooting](troubleshooting.md).
