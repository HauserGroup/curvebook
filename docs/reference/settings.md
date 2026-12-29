# Settings, shortcuts and languages

<!-- Audience: Tier 2 Technical Reference (reference) — complete preferences schema keys, storage paths, shortcut scopes, and locale rules belong here; keep get-started.md and desktop-gui.md concise for scientists. -->

CurveBook stores interface preferences and custom keyboard bindings locally in plain versioned JSON files, with no cloud accounts or remote syncing. This reference lists the preference keys, operating-system storage paths, shortcut scopes, and locale rules. For installation or everyday workspace controls, start with [Install CurveBook](get-started.md) or [Your first curve fit](desktop-gui.md).

---

## Preference keys and storage paths {#preferences}

The desktop app saves its settings in `preferences.json` (schema version 1, maximum size 4 MiB):

| Key | JSON type | Allowed values & defaults |
|---|---|---|
| `version` | integer (`0` or `1`) | Schema version. Current releases write `1`. |
| `locale` | string \| `null` | BCP-47 UI locale code (e.g., `"en"`, `"de"`, `"pt-BR"`, `"ja"`). Default: `"en"`. |
| `theme` | string \| `null` | Desktop theme: `"light"` (default), `"dark"`, or `"high-contrast"`. |
| `shortcuts` | object \| `null` | Map from command ID to key combination (e.g., `{"ui.gallery.toggle": "Ctrl+Alt+G"}`). Empty by default. |
| `shortcuts_reset` | boolean \| `null` | Recorded as `true` once you clear all custom shortcut overrides, preventing CurveBook from reloading a standalone `shortcuts.json` file on startup. Omitted by default and removed when custom shortcuts are saved. |
| `workspace_layout` | object \| `null` | Optional pane visibility (`navigator_open`, `family_open`, `inspector_open`), collapsed rail state, and dock widths in logical points; omitted when at defaults. |
| `ui_scale` | number \| `null` | Interface zoom scale factor in `0.75`–`3.0`. Default: `1.0` (omitted when at default). |
| `compact_toolbar` | boolean \| `null` | Use compact toolbar height. Default: `false` (omitted when `false`). |
| `alt_selects_menu_bar` | boolean \| `null` | Allow a lone `Alt` press to focus the in-window menu bar. Default: `false` (omitted when `false`). |
| `display_ppi_override` | number \| `null` | Optional manual display calibration override in PPI (`48`–`600`). Unset by default. |
| `recent_items` | object \| `null` | Recently opened or saved paths (`files`, up to 10; `folders`, up to 6) shown in **Open a File**. Empty and omitted by default. |
| `descriptive_stats_default` | object \| `null` | Optional saved defaults for the **Descriptive Statistics** dialog. Unset by default. |
| `export_figure_default` | object \| `null` | Optional saved defaults for the **Export Figure** dialog. Unset by default. |

How CurveBook handles the preference file:

- If `locale` is missing or `null`, CurveBook uses `"en"`. If `theme` is missing or `null`, CurveBook uses `"light"`.
- Entries in `shortcuts` merge on top of CurveBook's built-in defaults. If `preferences.json` does not exist or has no `shortcuts` entries (and no `shortcuts_reset` flag), CurveBook loads overrides from `shortcuts.json` if present and persists them into `preferences.json` on the next preferences save.
- CurveBook refuses to overwrite a file with `version > 1`. Unknown extension keys are preserved on load and upgrade.
- If `preferences.json` or `shortcuts.json` is corrupt, CurveBook prints a warning to `stderr` and starts with built-in defaults.

### Storage paths and environment overrides {#storage-paths}

`curvebook` chooses the directories for configuration (`preferences.json`, `shortcuts.json`) and recovery data (`recovery/`) in this order of priority:

1. `--portable-dir <dir>` CLI flag → `<dir>/curvebook-data/`
2. `CURVEBOOK_CONFIG_DIR` environment variable → `<CURVEBOOK_CONFIG_DIR>/`
3. A `portable.txt` marker file next to the `curvebook` binary → `<exe_dir>/curvebook-data/`
4. Standard platform directories:
   - **macOS:** `~/Library/Application Support/CurveBook/` for both preferences and recovery data.
   - **Windows:** `%APPDATA%\CurveBook\` for preferences and shortcuts, and `%LOCALAPPDATA%\CurveBook\` for recovery data.
   - **Linux and FreeBSD:** `$XDG_CONFIG_HOME/curvebook/` (fallback `~/.config/curvebook/`) and `$XDG_DATA_HOME/curvebook/` (fallback `~/.local/share/curvebook/`). When `$HOME` is not set, CurveBook validates a fallback directory owned by the current UID with `0700` permissions.

Set `CURVEBOOK_NO_PREFS=1` (or `true`, `yes`, `on`) to run without saved state. CurveBook then neither reads nor writes preferences, shortcuts, or recovery journals.

Optional desktop launch flags (see `curvebook --help`) include `--portable-dir <dir>`, `--rulers`, `--in-window-menus`, `--ttf-font <path>`, and `--new-instance`.

### Moving your settings to another computer {#moving-settings}

| Item | What it stores | When to copy it |
|---|---|---|
| `preferences.json` | Locale, theme, UI scale, toolbar and display options, workspace layout, recent items, saved dialog defaults, and custom shortcuts. | Syncing your personal desktop setup to a new machine. |
| `shortcuts.json` | Optional standalone keyboard shortcut overrides map. | Copying key bindings without changing theme or locale (loaded when `preferences.json` is absent or has no `shortcuts`, then saved into `preferences.json`). |
| `--portable-dir` | Full `curvebook-data/` folder (preferences, shortcuts, recovery). | Running a self-contained setup from a USB drive or lab share. |
| `.cbtemplate` | Table structures, formulas, analysis pipelines, and graph styles. | Reusing scientific workflows across projects or sharing with teammates. |

---

## Keyboard shortcut customization {#keyboard-shortcuts}

You can assign custom keyboard shortcuts to desktop commands:

- **Context scopes:** Each binding applies globally, only on results sheets, or only on other sheets. Two custom bindings in different context scopes can share a key without conflict. Default shortcuts do not rely on scope sharing: `Cmd/Ctrl+Shift+R` edits analysis parameters and `Cmd/Ctrl+Shift+T` creates a data table.
- **Saving and conflict checks:** CurveBook saves custom bindings atomically to `preferences.json` (under `shortcuts`), rejecting bindings that conflict in an overlapping scope. If `preferences.json` does not exist or has no `shortcuts` entries, CurveBook also reads overrides from a standalone `shortcuts.json` file on startup and persists them into `preferences.json` on the next save. You can reset individual shortcuts or restore all defaults.

---

## UI locales and Beta translation status (`[Draft]`) {#locales}

Every active Beta UI locale has complete UI string coverage with no missing keys:

| Region or group | Locale codes | Script direction | Beta review status |
|---|---|---|---|
| English | `en` | LTR | Primary reviewed source (`English (en)`) |
| Spanish, Danish | `es`, `da` | LTR | Native-speaker reviewed (`Español (es)`, `Dansk (da)`) |
| Scientific (broad) | `de`, `fr`, `ja`, `ko`, `pt-BR`, `zh-CN`, `zh-TW` | LTR | Marked `[Draft]` until native scientific review |
| European (additional) | `it`, `nl`, `pl`, `ru`, `tr` | LTR | Marked `[Draft]` until native scientific review |
| Right-to-left (RTL) | `ar`, `he` | RTL | Catalog and PDF/SVG BiDi ready; excluded from the Beta desktop locale picker |

- **`[Draft]` indicator:** Unreviewed non-English entries in **View › Language** end with `[Draft]` (`<Autonym> (<code>) [Draft]`) to show that the translation was machine-drafted and awaits native scientific review. Reviewed locales (`en`, `es`, `da`) omit `[Draft]`.
- **Locale normalization:** Regional variants map to supported tags (for example `en-US` → `en`, `zh-Hans` → `zh-CN`, `zh-Hant` → `zh-TW`, `pt` → `pt-BR`).

---

## Right-to-left (RTL) and bidirectional text {#rtl-mirroring}

Full mirroring of the desktop GUI layout for Arabic (`ar`) and Hebrew (`he`) is unscheduled and unlikely. In **View › Language**, CurveBook lists only active LTR and CJK locales; if `preferences.json` contains an RTL tag, CurveBook falls back to `"en"`. Mathematical axes and formulas stay left-to-right.

Unicode bidirectional reordering of visual runs stays active for multi-script figure labels and for PDF and SVG exports, while desktop GUI layout mirroring stays off.

---

## Locale number, tick and delimiter formatting {#locale-formatting}

The UI locale changes how numbers are displayed and which CSV defaults apply, without changing stored values or calculations:

- **Decimal and delimiter defaults:** Continental European locales default to a `,` decimal separator and `;`-delimited CSV presets. English and CJK locales default to `.` decimals and `,`-delimited CSV.
- **Statistical precision:** Every transform, hypothesis test, nonlinear solver, and random number generator computes in IEEE-754 double precision regardless of the display locale.
