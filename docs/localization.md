# Localization Guide

How CurveBook's interface strings, locales, text direction, and fonts work today, and how to extend them. Everything here describes code that exists in the repository; planned work is labelled **planned**. Mutable totals (locale count, key count) are deliberately not repeated here: read them from `LOCALES` / `catalog_len()` in [`crates/i18n/src/lib.rs`](../crates/i18n/src/lib.rs), from the `cargo xtask i18n-report` output, or from [STATUS.md](STATUS.md) (see [pitfalls.md](pitfalls.md), item 2).

Related: [design-philosophy.md](design-philosophy.md) and [design-philosophy-sources.md](design-philosophy-sources.md#decision-log) (Decisions #1 and #7), [design-language.md](design-language.md) (`V4.11`, `V5.7`, `V7.7`), [interface-design.md](interface-design.md) (`I4.3`, `I5.7`), [extending.md](extending.md) (extension matrix), [evidence/overview.md](evidence/overview.md) and [STATUS.md](STATUS.md) (capability status and human-GUI caveats), [licences.md](licences.md) and [../ASSETS.md](../ASSETS.md) (font and asset rules).

---

## 1. Where the strings live

Interface translations are stored in an externalized TSV table at [`crates/i18n/locales/catalog.tsv`](../crates/i18n/locales/catalog.tsv) and compiled at build time by [`crates/i18n/build.rs`](../crates/i18n/build.rs) into a static binary-searched `CATALOG` inside [`crates/i18n/src/lib.rs`](../crates/i18n/src/lib.rs) (re-exported via [`crates/ui-egui/src/i18n.rs`](../crates/ui-egui/src/i18n.rs)):

- `LOCALES` is the ordered list of registered BCP-47 tags. English (`en`) is first and is the canonical, complete reference locale (`100%` coverage required). All other registered locales are marked `[Draft]` and automatically fall back to `en` at runtime for any empty/untranslated key.
- `BETA_ACTIVE_LOCALES` is the active subset of LTR/CJK locales exposed in the desktop **View › Language** and **Preferences › Language** pickers: `English (en)` is shown directly at the top, while all non-English LTR/CJK locales are opt-in inside a collapsible **Draft languages** section (collapsed by default unless a draft locale is active, with `[Draft]` labels; RTL desktop GUI locales `ar`/`he` are hidden and unscheduled/unlikely per [`ROADMAP.md` (`R8.12`)](ROADMAP.md#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)).
- Each data row in `catalog.tsv` carries a unique dotted key followed by a required non-empty `en` column and optional tab-separated draft locale columns in `LOCALES` order (between `2` and `LOCALES.len() + 1` columns). `build.rs` validates column bounds, key uniqueness, and non-empty `en` cells at compile time, pads omitted trailing draft columns with `""`, and emits the static `CATALOG` slice (replacing legacy hand-written per-shard `entry!` Rust arrays).

## 2. Adding a key

1. Choose a dotted, lowercase-ish key that groups by area. Follow the neighbouring entries in `catalog.tsv`: `menu.*` for menus, `table.*` for data-table archetypes, and `cmd.<command_id>` for command labels (the id after `cmd.` must match the engine `CommandSpec` or `UiCommandSpec` id; see [command-ids.md](command-ids.md)).
2. Add a row to [`crates/i18n/locales/catalog.tsv`](../crates/i18n/locales/catalog.tsv) in sorted key order (no unescaped tabs or newlines inside cells). An English-only key only needs `key<TAB>English text` — omitted trailing draft columns are padded with `""` by `build.rs` and fall back to `en` at runtime. Keys must be unique and the `en` column must be non-empty (`build.rs` and tests fail on duplicates, empty `en` cells, or rows with more than `LOCALES.len() + 1` columns).
3. Use it from UI code:
   - `app.tr("your.key")` on `UiApp` (uses the app's current locale), or
   - `i18n::tr(locale, "your.key")` when you only have a locale tag.
   - `i18n::try_tr(locale, key)` returns `None` instead of falling back (useful for tests and tooling).
   - `i18n::tr_or(locale, key)` returns the key text itself when the key is not in the catalog, which makes a missing registration visible on screen instead of blank.
4. Pass the key as a plain string literal. A unit test (`tr_string_literal_calls_all_exist_in_catalog`) scans `crates/ui-egui/src` for string-literal `tr` / `try_tr` / `tr_or` calls and fails when a literal key is not registered. Keys built at run time (for example with `format!`) are not checked by that scan, so prefer literals.
5. Run the checks in section 8.

Adding or changing a command also means updating its label row in `catalog.tsv`; the report test cross-checks every engine and UI command against the catalog (see section 8).

### 2.1 Bilingual search aliases (`syn.<id>`, planned in `R36.6`)

Under [Decision #7](design-philosophy-sources.md#decision-log) (`DP2.3`, [`interface-design.md` I4.3](interface-design.md#4-commands-and-action-hierarchy), **planned** in [`R36.6`](ROADMAP.md#r366-bilingual-command-palette-aliases-full-analysisequation-search-and-persistent-descriptions) and tracked by [`ID16`](interface-design.md#14-known-deviations)):

- **Canonical English scientific aliases** live alongside their Rust registries: `UiCommandSpec` (`crates/ui-egui/src/menus/ui_commands.rs`) and the analysis and equation registries.
- **Localized search aliases** live in [`crates/i18n/locales/catalog.tsv`](../crates/i18n/locales/catalog.tsv) as `syn.<id>` rows (one tab-separated translation column per registered locale, validated by `build.rs` and `cargo xtask i18n-report` alongside `cmd.<id>`).
- **Combined bilingual indexing:** Command-palette search indexes both the active locale's `syn.<id>` entries and the canonical English scientific aliases across commands, analyses, and equations, so scientists running CurveBook in a non-English locale can search in either local terminology or standard English statistical terms while always seeing both the canonical name and a brief description (`I4.3`).

## 3. Placeholders and interpolation

`tr` returns a `&'static str` taken verbatim from the catalog. The lookup layer does not substitute values or apply plural rules.

- Prefer a complete, standalone phrase for each catalog string. When a message needs a value, keep a complete translated label separate from the formatted value (for example `Label: 3`). Do not concatenate translated sentence fragments in an English-specific order.
- A small number of entries contain named placeholder tokens (lowercase letters and `_` in braces, such as `{name}` or `{n}`) that the calling code fills in with `str::replace`. Search `catalog.tsv` for `{` to find them. Translators must keep every token exactly as written, though they may move it within the sentence. `cargo xtask i18n-report` fails if any locale adds, drops, renames, or repeats a token relative to the English entry (section 8).
- Add a new placeholder only when the value has to sit inside the sentence. Placeholders do not handle plural forms or grammatical agreement; messages that need those require a separately designed formatting mechanism.
- Numbers are not formatted by the catalog. Decimal separator, grouping, CSV delimiter, axis ticks and p-value text come from `LocalePreset` (built on `curvebook_text::LocaleNumberPolicy`), selected per locale by `LocalePreset::for_locale`. Format numbers through those helpers rather than embedding digits in translated text.
- Keep command labels and menu labels free of mnemonics or markup; shortcuts are rendered separately from `UiCommandSpec`.

### 3.1 Plain source English and translation expansion headroom (Decision #1)

Under [Decision #1](design-philosophy-sources.md#decision-log) (`DP3`, [`design-language.md` V4.11, V5.7, V7.7](design-language.md#4-spacing-metrics-and-target-sizes), [`interface-design.md` I5.7](interface-design.md#5-dialogs)):

- **Plain, idiom-free English source copy:** Write English UI labels, warnings, tooltips, and descriptions in direct, unambiguous scientific English without idioms, colloquialisms, or wordplay, benefiting both international scientists working in English and translators producing target-locale copy.
- **2×–3× short-label expansion headroom & taller CJK line heights:** Short English UI strings (`<= 10–20` characters) commonly expand **2×–3×** in European translations (such as German, French, and Italian), while CJK scripts require taller vertical line heights even with fewer characters. UI layouts MUST absorb expansion through flexible label widths, stacked label-above-control rows, and clean fallbacks from horizontal peer rows to vertical stacks, aligned grids, or dropdowns (`V4.11`, `V5.7`, `I5.7`) rather than truncating control labels or breaking vertical alignment rails.

## 4. Adding a locale

A locale is a new column in `catalog.tsv`. Update the expected header and column count in `build.rs` as part of the change. In `crates/i18n/locales/catalog.tsv`, `crates/i18n/build.rs`, and `crates/i18n/src/lib.rs`:

1. Append the tag to `LOCALES` in `i18n.rs` (and to `BETA_ACTIVE_LOCALES` if active in the Beta desktop picker).
2. Add the new tag column to the `catalog.tsv` header row and supply translations (empty cells fall back to `en` at runtime).
3. Wire the tag into `exact_locale_index` / `normalize_locale` (so regional variants resolve cleanly) and `locale_display_name` (native autonym).
4. If it is a right-to-left language, check `is_rtl_locale` and the Beta vs. `1.0` RTL boundary (section 6). If it needs a different number or CSV convention, extend `LocalePreset::for_locale`.
5. If it uses a script that no installed font may cover, add per-script handling in `curvebook-text` font selection (section 7) and, for CJK-style fallbacks, `system_cjk_font_candidates` in `crates/text/src/metrics.rs`.
6. Update the locale-normalization and Beta-active locale tests in `crates/i18n/src/tests.rs` (note that `untranslated_report` in `crates/ui-egui/src/i18n/tests.rs` derives its key, locale, and command totals dynamically from `LOCALES`, `all_keys()`, `cmd::registry()`, and `UI_COMMANDS`). The test file is the authority on which assertions exist; read it before editing.
7. Update [STATUS.md](STATUS.md) and the locale entry in [extending.md](extending.md#locale--ui-string) if the process changes. Do not add a count to prose.

Fallback behaviour for draft locales is described in section 5: `untranslated_report` requires **zero** missing or empty entries in canonical `"en"`, verifies that every non-empty draft cell matches `tr()` and preserves `{token}` placeholders, verifies that empty draft cells fall back to `"en"`, and reports per-draft-locale coverage statistics.

## 5. Locale matching and fallback order

Matching is done by `normalize_locale(tag)`:

1. Trim; an empty tag is `en`.
2. Underscores become hyphens and the tag is lower-cased.
3. Only the primary subtag is used, with these special cases: `pt` (any region) maps to `pt-BR`; `zh` maps to `zh-TW` when a `tw`, `hk`, `mo`, or `hant` subtag is present and to `zh-CN` otherwise; `iw` (legacy) maps to `he`.
4. Any primary subtag that is not registered maps to `en`.

Lookup is done by `tr(locale, key)`:

1. Normalize the locale.
2. Return the entry for that locale if it exists and is non-blank.
3. Otherwise return the `en` entry.
4. Otherwise return the empty string (unknown key). `tr_or` substitutes the key itself in that last case.

Command labels follow the same order through `command_label(locale, command_id, fallback)`: locale entry, then `en`, then the caller-supplied fallback.

The active desktop locale is stored on `UiApp` and changed through **View › Language** or the control/MCP operation `ui.locale.set`. The desktop shell normalizes through `normalize_beta_gui_locale(tag)` so active LTR/CJK locales select normally (`de-DE` -> `de`, `zh-Hant-TW` -> `zh-TW`, `unknown-XX` -> `en`), while RTL tags fall back to `en`.

## 6. Right-to-left locales

- **Desktop GUI state (`ar` / `he` unlikely):** `LOCALES` and `catalog.tsv` contain `ar` and `he` translation columns, and `is_rtl_locale(tag)` is true for primary subtags `ar`, `he`, `iw`, `fa`, and `ur` (including regional forms such as `ar-EG`; `fa`/`ur` have no catalog and normalize to `en`). However, full desktop GUI RTL layout mirroring for `ar` and `he` (and `fa`/`ur`) is **unlikely and unscheduled** (not a `1.0` gate; see [`ROADMAP.md` (`R8.12`)](ROADMAP.md#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)): the desktop **View › Language** picker hides RTL locales (`BETA_ACTIVE_LOCALES`), and `normalize_beta_gui_locale` falls back cleanly to `"en"` when an RTL locale is loaded from `preferences.json` or passed to `ui.locale.set`.
- **Active BiDi text reordering:** Unicode bidirectional visual run reordering (`reorder_visual_bidi` / `TextDirection` in `curvebook-text`) remains active for multi-script figure labels, SVG exports, and PDF exports (`FontBook::rasterize_shaped_text`).
- **Mirroring primitives & telemetry:** `mirror_x_for_rtl(x, width, canvas_width, is_rtl)` and `control_io` `is_rtl` status reporting remain compiled in. When adding or updating UI code, avoid hard-coding assumptions that break BiDi text flow.

Rendering and human usability are separate from catalog coverage. Check the current implementation, [STATUS.md](STATUS.md), and [evidence/user-interface.md](evidence/user-interface.md), together with the `R10.9` typography and `R10.21` translation acceptance work. A complete catalog entry does not prove that a person sees correct glyphs, direction, clipping, or layout in a rendered screen.

## 7. Fonts and glyph coverage

CurveBook ships **zero font files** (enforced by `cargo xtask assets`; see [../AGENTS.md](../AGENTS.md)). Coverage therefore depends on fonts that exist at run time:

- `SystemFontSet` in `crates/text/src/shaping.rs` discovers faces in this order: (1) a directory named by the `CURVEBOOK_FONTS_DIR` environment variable, read at run time; (2) faces compiled in via the optional `bundled-fonts` feature, if any; (3) host OS font files; (4) built-in deterministic metrics and vector outlines, which are not a substitute for a real font covering CJK, Arabic, or Hebrew.
- At build time `crates/text/build.rs` also reads `CURVEBOOK_FONTS_DIR` (expects `fonts/manifest.txt`) to embed external faces when `bundled-fonts` is enabled; `CURVEBOOK_FONTS_REQUIRED=1` makes a missing directory a build error. Those fonts stay outside the repository, and any OFL face you stage needs its licence text and attribution ([licences.md](licences.md)). [development.md](development.md) describes the build-time workflow.
- `font_diagnostics(locale)` in `crates/ui-egui/src/theme.rs` reports how many bundled faces are active, the CJK family names the locale would look for (`system_cjk_font_candidates`), and whether the locale routes as RTL. It does not probe the filesystem.

Practical limits to document for users: a locale whose script has no installed font may render with missing or substitute glyphs even though its catalog is complete. Before declaring a locale usable, confirm the target OS has a font for its script, or provide one through `CURVEBOOK_FONTS_DIR`.

## 8. Checking coverage: `cargo xtask i18n-report`

`cargo xtask i18n-report` (also run inside `cargo xtask ci`) runs exactly one test, `i18n::tests::untranslated_report` in `curvebook-ui-egui`, with output shown, and fails unless exactly that one test ran and passed. That test currently:

- checks the registered locale list, rejects duplicate keys, fails if canonical `"en"` has any missing or blank entry, and verifies that every draft locale cell either returns its non-empty translation or falls back to `"en"`;
- checks that every engine `CommandSpec` and every `UiCommandSpec` has a `cmd.<id>` entry whose English text equals the command's label, and that draft locales return their translation when present or fall back to the English label when empty;
- checks that non-empty Russian, Arabic, and Hebrew entries contain characters from their script (skipping the four symbol/identifier keys `table.xy`, `w5.grid_core.n_col`, `w5.grid_core.x_col`, `w5.grid_core.row_number_header`), which catches untranslated English left in those columns while allowing empty draft cells to fall back to `en`;
- checks that every non-empty draft translation keeps exactly the English entry's `{token}` placeholders (section 3);
- prints a one-line summary of locales, canonical English coverage, and per-draft-locale coverage statistics.

The same file also contains the `tr` literal-key scan and normalization tests, run by `cargo test -p curvebook-ui-egui`.

Not covered by `untranslated_report` alone: the report cannot tell whether a non-English string was merely copied from English for scripts other than Cyrillic, Arabic, and Hebrew, and it does not look for user-visible literals that bypass `tr()`. In test and `test-support` builds (`R10.55`), `i18n::record_tr_or_misses` captures any `tr_or` catalog miss during UI rendering, and `ui_shell_suite::i18n_theme` renders the Trailing Studio surfaces under both `en` and `de` to assert zero `tr_or` misses and genuine German translations. Review new UI code for hard-coded text.

**Planned cross-locale layout verification (`R36.9`, Decision #1):** Single-locale overlap probes do not catch regressions where translated text expands past its container, breaks Inspector alignment rails, or wraps sibling rows. Under [`R36.9`](ROADMAP.md#r369-cross-locale-en-vs-de-differential-layout-invariant-tests-and-localized-sanity-sweeps) (tracked by [`ID19`](interface-design.md#14-known-deviations)), `ui_shell_suite` (`zz_overlap_probe.rs`, `i18n_theme.rs`, and `gui_sanity_sweeps.rs`) will add **`en` vs. `de` differential bounding-box invariant tests** (verifying containment, non-overlap, aligned rails, and no unexpected row wrapping under expansion) alongside localized `gui_sanity_sweeps`.

`untranslated_report` derives its expected locale, key, and command totals from `LOCALES`, `all_keys()`, `cmd::registry()`, and `UI_COMMANDS`, so adding keys or commands does not require updating pinned counts; keep mutable totals out of prose docs.

## 9. Review policy for machine-drafted translations

The repository has no field or flag in `CATALOG` that marks a translation as machine-drafted or reviewed, and no tool that enforces review. The following is the contribution policy for this guide; it is a process rule, not an automated gate.

- Machine-drafted translations (from any translation tool or language model) are acceptable as a starting point only when disclosed. Say so in the pull request description, naming the locales and the tool class used, and list the keys affected.
- Do not present a machine draft as reviewed. A translation counts as reviewed only when a fluent human reviewer, ideally with scientific or statistical background, has read it in context and said so in the PR thread. Reviewers are community contributors; maintainers merge but are not expected to read every language.
- Statistical terminology (test names, effect sizes, "confidence interval", fit terms) must follow the standard usage of the target language's scientific literature, not a literal word-for-word rendering.
- Translations must be written from CurveBook's own English strings and public terminology. Do not copy interface text from other statistical or graphing applications, and keep bare or capitalised competitor product names out of strings (`cargo xtask brands` and `cargo xtask cleanroom` check the repository). Lowercase `.pzfx` and `.prism` file extensions (`.pzfx files`, `.prism files` and localized equivalents keeping the literal `.pzfx` / `.prism` extension) are specifically allowed over clean-room and branding principles and are preferred over opaque labels such as `"External Archive"` or `"XML Project"`.
- Unreviewed drafts may land when clearly disclosed; do not describe them as linguistically verified. Record pending locale review in [ROADMAP.md](ROADMAP.md#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review) and [STATUS.md](STATUS.md), with the affected keys or a link to the PR, so the review state survives the PR discussion. Do not weaken the coverage checks to hide missing work.

## 10. Before you open a PR

For catalog or UI text changes:

```sh
cargo test -p curvebook-ui-egui
cargo xtask i18n-report
cargo xtask brands
cargo xtask cleanroom
cargo xtask ui-commands --check   # when UI commands changed
cargo xtask commands --check      # when engine commands changed
```

Select the additional checks affected by the change using the verification policy in [../AGENTS.md](../AGENTS.md); documentation-only edits do not require a full workspace rebuild. If you added a command, also regenerate derived files per [extending.md](extending.md).
