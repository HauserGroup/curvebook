# CurveBook Overall GUI Layout Specification

> **Scope:** Canonical clean-room layout, information-hierarchy, responsive-geometry, and interaction specification for the CurveBook desktop GUI (`apps/curvebook`, `crates/ui-egui`). Planned post-Beta extensions (`R24.1`) are noted inline.
> **Related Docs:** [`../design-philosophy.md`](../design-philosophy.md), [`../design-language.md`](../design-language.md), [`../interface-design.md`](../interface-design.md), [`../architecture.md`](../architecture.md), [`../evidence/user-interface.md`](../evidence/user-interface.md), [`../gui-workflows.md`](../gui-workflows.md), [`../localization.md`](../localization.md), [`../ROADMAP.md`](../ROADMAP.md), [`../../AGENTS.md`](../../AGENTS.md).

---

## 1. Purpose, Scope & Binding Layout Invariants

CurveBook is an integrated scientific workbench spanning five reactive artifact classes: **Data Tables**, **Project Info**, **Analysis Results**, **Graphs**, and **Page Layouts**.

1. **Headless-First Engine Parity (`L5` <- `L6`):** Every GUI mutation commits exclusively through `curvebook_engine::Session::execute` (`Caller::Ui`), preserving parity with CLI scripts, crash-recovery journals, undo/redo, and MCP automation. Opt-in semantic GUI automation (`ui_inspect`, `ui_pointer_gesture`, `ui_type_text`, `ui_press_key`, `ui_invoke_menu`, `ui_switch_tab`, `ui_screenshot` via `--control <port>` or MCP `enable_toolset("gui")`) drives the same interactive widget tree.
2. **Single Retained Layout Source (`egui` + AccessKit + `FrameInspectMeta`):** Chrome regions, viewports, hit boxes, clip rectangles, focus rings, and accessibility roles derive from a single settled `egui 0.38` layout pass (`!ctx.will_discard()`) paired with AccessKit output and `FrameInspectMeta`, plus a pure-Rust CPU rasterizer for GPU-less CI screenshots (`verify_pixel_to_hit_box_parity`).
3. **Modeless Inspection First, Modals on Escalation:** Routine edits—symbol styling, axis rescaling, formula editing, diagnostics inspection, point drill-back—happen live in the **Trailing Studio Dock** with immediate undoable feedback. Multi-tab modals (`Edit Analysis Parameters`, `Format Graph`, `Format Axes`, `Import & Paste Special`) handle multi-property configuration with explicit `Apply`, `Cancel`, and primary commit actions.
4. **Surface-First Single Theme & Primary Sheet Browser:** Uses a two-tier scientific header (10-menu bar + captioned-group toolbar band), `Project Navigator` as the primary sheet browser paired with an 11-slot status footer (`interface-design.md` I4.4), a native split-comparison center stage (§2.4), and a context-sensitive right-hand studio rail—built from one canonical theme ([`../design-language.md`](../design-language.md)). Permissively licensed pure-`egui` helpers follow [`../../ATTRIBUTION.md`](../../ATTRIBUTION.md) and [`../../NOTICE`](../../NOTICE).
5. **Zero-Crash, Zero-Telemetry, Multilingual & HiDPI-Exact Geometry:** Saturating/checked arithmetic down to `0×0` viewports; scales across `1.0x`–`4.0x` HiDPI; enforces text fitting across active LTR/CJK locales (RTL desktop mirroring `ar`/`fa`/`he`/`ur` is unscheduled per [`R8.12`](../ROADMAP.md#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review), falling back to `"en"` while keeping math/axes LTR); zero network egress.

---

## 2. Global Window Shell & Spatial Partitioning

### 2.1 Canonical Shell Anatomy (LTR Orientation)

```text
+-----------------------------------------------------------------------------------------------------------------+
| (o o o) [Logo]                              Project Title •                                   [Search ⌘K][Split]|  38 pt  macOS merged title strip (V3.7)
| [File Edit View Insert Analyze Change Arrange Family Window Help] (Win/Linux: below native title bar)          |  28 pt  in-window menu bar (not on macOS)
+-----------------------------------------------------------------------------------------------------------------+
|  .-----------------------------------------------------------------------------------------------------------.  |  106 pt* captioned-group toolbar band
|  | File   | Sheet  | Undo | Clipboard | Analysis   | Change               | Arrange | Draw | ... | Help   |  |  (44 pt compact one-row when H < 560 pt)
|  | [Save] | New Dl | U  R | [Paste] C | [Anz] Q Cl | Type Graph Axes Pt   | Aln Ord | P  S | ... | Help v |  |
|  '-----------------------------------------------------------------------------------------------------------'  |
+-----------------------+-----------------------------------------------+-----------------------------------------+
| Project Navigator [<<]| [Dose-Response v]      | [4PL Curve Fit v] [x]| Graph Inspector · 4PL Fit     [Pin][>>] |  32 pt  Shared Panel Header Baseline
|-----------------------+------------------------+----------------------+-----------------------------------------+
| [Search]    [All v]   |   #  | X     | Y1 | Y2 |                      | Data  Axes  Legend  Annotations  Canvas |
| > Data Tables         |   1  | 0.01  |98.4|97.1|   Live Graph Sheet   | ────                                    |
|   Dose-Response       |   2  | 0.10  |97.9|98.1|  (Fit Zoom Active)   | [x] Data points                         |
|   + New Data Table    |   3  | 1.00  |74.5|71.0|                      | [x] Fitted curve overlay                |
| > Info / Results /    |                        |  Draggable 40/60     |                                         |
|   Graphs / Layouts    |   Unified Virtualized  |  Split (1 pt divider,|  Series: (●) Compound 7                 |
|-----------------------|       DataGrid         |  8 pt hit slop)      |  Shape:  [ ○ | □ | △ | ◇ ]              |
| Family (Lineage)      |   + [Floating Notes]   | + [Bottom Banner]    |  [Format Graph] [Apply Style From]      |
+-----------------------+------------------------+----------------------+-----------------------------------------+
| [<<][< >][Gal][D|I|R|G|L][Sheet v][Link OK] | Quick-Stats / Pointer Coords      | [CVD][Rul][- Fit v +][>>]      |  26 pt  Tier 3: 11-Slot Status Footer
+-----------------------------------------------------------------------------------------------------------------+
   240 pt (180-380 pt)                Protected Flexible Center Stage                  280 pt (220-420 pt)
   * Standard toolbar band: 106 pt card + 4 pt top/bottom margin (114 pt total; compact: 44 pt card / 52 pt total).
     Combined top chrome: 152 pt standard / 90 pt compact on macOS; 142 pt standard / 80 pt compact on Win/Linux.
     Default dock state: Navigator open, Inspector collapsed to its 36 pt rail (interface-design I4.6).
```

### 2.2 Deterministic Z-Layer Stack (`ZLayer`)

| Ordinal | `ZLayer` | Contents & Pointer Capture Rules |
|---:|---|---|
| `0` | `Workspace` | Docked panels (`AppBar`, `ActionStrip`, `Navigator`, `Family`, `CenterStage`, `TrailingDock`, `StatusBar`), virtualized grid cells, chart scenes, scrollbars. |
| `10` | `FloatingOverlay` | Sheet-anchored `FloatingNote` cards, non-blocking bottom diagnostic banners, linked-region hover badges, transient `2 pt` keyboard focus / `F6` landmark cues. |
| `20` | `SplitHandle` | Draggable resize dividers (`Navigator/Center`, `Navigator/Family`, `Left/Right` center split, `Center/Inspector`, column-header resize grips). |
| `30` | `DropdownMenu` | Menu popups, pane sheet selectors, kind filter, toolbar overflow (`⋯`), workspace comboboxes. |
| `40` | `ModalBackdrop` | Dimmed translucent full-window scrim (`rgba(15, 23, 42, 128)`), capturing **100%** of outside pointer clicks and wheel events. |
| `50` | `ModalDialog` | Active modal dialog, `Cmd/Ctrl+K` Command Palette, or nested detail sub-modal. |
| `60` | `ModalDropdown` | Comboboxes, color-swatch popovers, and constant-hook pickers opened inside an active modal. |
| `70` | `ContextMenu` | Right-click context menus (grid cells, column headers, navigator items, graph marks, layout panels, linked regions). |
| `80` | `Tooltip` | Non-interactive hover tooltips (`disabled_reason`, excluded-cell provenance, plotted-point/colorbar readouts, shortcut hints). |

### 2.3 Responsive Viewport Breakpoints & Collapse Priority

Minimum supported desktop window size is **`640 × 420 pt`** (default **`1280 × 800 pt`**); headless viewports remain panic-free down to `0 × 0 px`.

| Breakpoint | Logical Width (`pt`) | Layout Behavior & Auto-Collapse Order |
|---|---|---|
| **Wide Desktop** | `>= 1440 pt` | `Navigator` (`240 pt`), `CenterStage` (`>= 900 pt`), and `TrailingDock` (`280–310 pt`) open comfortably alongside horizontal Split Comparison. |
| **Standard Laptop** | `960 – 1439 pt` | Single-sheet keeps `Navigator` (`180–240 pt`), `CenterStage` (`>= 480 pt`), and `TrailingDock` (`220–280 pt`) visible; toolbar collapses groups in deterministic order before merging into **More ▾** (§3.2). |
| **Compact / Tablet** | `640 – 959 pt` | Preserves `>= 360 pt` for `CenterStage`: (1) search condenses to icon; (2) `TrailingDock` collapses to `36 pt` rail (overlay flyout when expanded); (3) if `< 760 pt`, `Navigator` collapses to `36 pt` rail (overlay flyout when expanded). |

#### Split-Comparison Degradation Cascade

All thresholds evaluate against **settled logical center area** (after OS scaling and `ui_scale`), always preserving both materialized split IDs (`primary_sheet_id`, `secondary_sheet_id`):

- **Preferred horizontal split width (`split_center_preferred_w`):** **`760 pt`** (`40/60` default for `Data + Graph`; `50/50` for symmetric pairs).
- **Hard horizontal floor (`split_center_min_horizontal_w`):** **`720 pt`** (`720–759 pt` is accepted as a compact horizontal band).

Degradation order when Split Comparison is active:
1. Narrow Leading Navigator (`240 -> 180 pt`) and Trailing Studio (`280 -> 220 pt`) proportionally before collapsing either dock.
2. Collapse Trailing Studio to its `36 pt` rail unless user-expanded during the current split session (overlay flyout when `< 960 pt`).
3. Collapse Leading Navigator to its `36 pt` rail unless user-expanded (footer sheet selector remains accessible).
4. **Vertical split (`< 720 pt` width, `>= 520 pt` height):** switch automatically from Horizontal (`Left || Right`) to Vertical (`Top / Bottom`).
5. **Single-pane compact flip (`< 720 pt` width AND `< 520 pt` height):** show one split pane at a time with a `[Sheet A | Sheet B]` header switcher while preserving both materialized split IDs. **Invariant:** the visible pane always holds `doc.active_sheet_id`.

### 2.4 Three-Way Split-View Targeting & Keyboard Focus Contract

Split Comparison separates three independent states:

1. **Contextual Command Target (`doc.active_sheet_id`):** Persisted in `ProjectDocument`, updated solely via `sheet.select` (`Effects::CHANGES_UI_STATE | Effects::IDEMPOTENT` — never creates an undo step, never marks dirty, never writes `ops.journal`). Navigator selection uses `mode: "navigator"` (re-anchoring Family); split-pane activation and compact flip use `mode: "family"` (preserving `family_anchor_sheet_id`). Drives Tier 2 toolbar actions and Navigator/Family selection.
2. **Pane Display Assignment (`primary_sheet_id`, `secondary_sheet_id`):** Ephemeral UI view state materialized on split open; never `None` to drift with `doc.active_sheet_id`. Both panes mount full native renderers parameterized by explicit `sheet_id` (including independent virtualized `DataGrid` scroll/selection).
3. **Keyboard Focus (`focused_pane`) & Inspector Target + Pin (`inspector_target_sheet_id`, `inspector_pinned`):** Ephemeral UI state.
   - Focus controls typing, arrows, `Tab`, `Enter`, and `F6`; shown by a `2 pt` `focus_ring` on the active widget/cell, a `2 pt` top accent bar on the focused split-pane header, and a transient `2 pt` landmark cue during `F6` traversal.
   - When unpinned, `inspector_target_sheet_id` follows `doc.active_sheet_id`. Opening **`Data + Graph`** auto-pins the Inspector to the graph (`inspector_pinned = true`, e.g., `Graph Inspector · 4PL Curve Fit [Pinned]`); `Data + Results` and `2-Up` open unpinned. Pin resets to `false` if the pinned sheet leaves the split pair, is deleted (`sheet.delete`), or split closes.
   - **Explicit `sheet_id` Mandate:** Every Inspector call site passes `inspector_target_sheet_id` and every split `DataGrid` call site passes its pane's `SheetId`—never implicitly reading `doc.active_sheet_id`. `Undo`/`Redo` remain document-scoped; grid shortcuts (`Enter`, `Tab`, arrows, `Copy`/`Paste`, `Exclude`, `Delete`) target the focused pane's `sheet_id`.

| User Action | Pane Display | Keyboard Focus | Command Target (`doc.active_sheet_id`) | Inspector Target & Pin |
|---|---|---|---|---|
| **Click/edit in split `DataGrid`** | Unchanged | Clicked cell (commits to pane `sheet_id`) | Updates via `sheet.select { mode: "family" }` | Stays pinned if pinned; else follows `active_sheet_id` |
| **Click split `Graph`/`Layout` canvas** | Unchanged | Clicked canvas / mark | Updates via `sheet.select { mode: "family" }` | Follows if unpinned; if pinned elsewhere, shows `Switch to <Sheet>` chip |
| **Press `F6` / `Shift+F6`** | Unchanged | Cycles visible landmarks (`Navigator -> Family -> Primary -> Secondary -> Floating Notes -> Trailing Studio`) | Unchanged | Unchanged |
| **Select sheet in Navigator / footer** | Unchanged if already displayed (reveals pane in compact flip); else replaces active pane's `SheetId` | Stays in Navigator (`Enter`/click moves to pane) | Updates via `sheet.select { mode: "navigator" }` | Follows if unpinned; stays pinned if sibling holds pinned sheet; unpins if replaced pane held pinned sheet |
| **Click control in Trailing Studio** | Unchanged | Clicked control | Unchanged (uses explicit `inspector_target_sheet_id`) | Unchanged |
| **Change pane sheet selector** | Updates pane's `SheetId` | Stays in pane | Updates via `mode: "family"` if pane held `active_sheet_id` | Follows if unpinned; unpins if pinned sheet left split pair |
| **Click `Swap` (`split.swap`)** | Exchanges `primary_sheet_id <-> secondary_sheet_id` | Moves with focused sheet | Unchanged | Unchanged |
| **Compact `< 720×520` flip** | Preserves both IDs, flips visible pane | Moves to visible pane | Updates via `mode: "family"` | Preserves pin while both sheets stay in split |
| **Delete pinned sheet / close split** | Clears deleted ID / exits split | Surviving active pane | Engine resolves surviving sheet | Unpins (`false`) and resets to `active_sheet_id` |

*(RTL mirroring is unscheduled per `R8.12`; if ever enabled, horizontal docks/menus/footer mirror while digits, expressions, $\TeX$ equations, and Cartesian X axes stay LTR.)*

---

## 3. Top Chrome: 10-Menu Bar & Captioned-Group Toolbar Band

### 3.1 10-Menu Hierarchy & OS-Adaptive Placement

- **Menus (`File · Edit · View · Insert · Analyze · Change · Arrange · Linked Sheets · Window · Help`):** Shared across native macOS `NSMenu` (`host_draws_menu_bar == true`) and the `28 pt` in-window `egui::MenuBar` (`host_draws_menu_bar == false`, Windows/Linux/FreeBSD/headless) with automated `command_id`/enablement parity.
- **OS-Adaptive Items:** On macOS, the **CurveBook** app menu owns `About CurveBook`, `Settings…`, `Hide`, and `Quit` (omitted from `Help`/`Edit`/`File`), and CurveBook's `Window` items merge into the single system `Window` menu. On Windows/Linux, they live in `File › Quit`, `Edit › Settings…`, and `Help › About CurveBook`.
- **Merged macOS Top Strip (`38 pt`, `V3.7`):** Uses `with_fullsize_content_view(true)` / hidden titlebar, reserves leading traffic-light space (dropped in fullscreen), centers the document title + reserved `•` dirty slot (`Role::TitleBar`), and supports drag-to-move and double-click maximize/minimize. On Windows/Linux, title + `•` sits on the trailing side of the `28 pt` in-window menu bar.
- **Task-Aligned Structure, Named Section Headers & Depth Cap (`I4.3`, `I2.1`, Decision #5; `ID14` / `R36.4`):** Menus group items by scientist task and target object rather than internal architecture, break long menus into small bounded groups with **named section headers**, and enforce **max depth 2** (top-level menu → at most one submenu level) even under narrow-width overflow. Standard host shortcuts (`file.save_as`, `edit.cut`, `edit.copy`) resolve through `ShortcutRegistry` with zero Windows/Linux `Ctrl+Alt+<letter>` `AltGr` collisions.
- **Backed-Only Menu Groups:**
  - **File:** `New Project`, `Open`, `Open Unpacked Folder`, `Open Example`, `Merge Project` · `Save`, `Save As` · `Import ▸` (`Import Data…`, `.pzfx`, `.prism`, `Plate / Tidy Reshape`, `Import Warnings`), `Export ▸` (`Export Figure…`, CSV/JSON, `.pzfx`/`.prism`, `Methods Report`, `Check Before Export`) · `Checkpoints ▸` · `Save Template`, `New from Template` · `Print` · `Close Window`, `Quit` *(Win/Linux)*.
  - **Edit:** `Undo`, `Redo` · `Cut`, `Copy`, `Paste`, `Paste Special ▸` · `Find in Sheet` · `Sort Rows ▸` · `Exclusions ▸`, `Clear` · `Delete Sheet`, `Reorder Sheets`, `Freeze`/`Unfreeze Sheet`, `Rename Sheet` · `Linked Data ▸` (`Go to Source`, `Re-import`, `Unlink`) · `Settings…` *(Win/Linux)*.
  - **View:** `Command Palette` · `Project Navigator`, `Inspector`, `Gallery` · `Canvas Rulers`, `Canvas Grid`, `Row Titles` · `Zoom ▸` · `Theme`, `Preview Filter`, `Language`.
  - **Insert:** `New Data Table…`, `New Analysis…`, `New Graph…`, `Bubble Plot Channels…`, `New Page Layout` · `Duplicate Sheet`, `Duplicate with Linked Sheets`, `Clone Analysis Pipeline…`, `Extract Result Tab` · `Calculated Variable`, `Simulate Distributions` · `Insert Object ▸` (`Add Graph Annotation`, `Insert Fitted Model Equation`, `Insert Image on Graph/Layout`, `Floating Note`), `Pairwise Comparisons`, `Compact Letter Display`.
  - **Analyze:** `Analyze…`, `Change Analysis Parameters…`, `Change Data Analyzed…`, `Recalculate All` · `Power and Sample Size…` · `Inspect Diagnostics`, `Copy Methods Report`, `Append Cluster Column`.
  - **Change:** *Data:* `Convert Table Format…`, `Decimal Format`, `Format Selected Points…`, `Randomize Groups…`, `Sample Rows…` · *Graph:* `Change Graph Type…`, `Format Graph`, `Format Axes`, `Apply Style From…`, `Canvas Preset` · *Layout:* `Format Embedded Table…`, `Format Image…`.
  - **Arrange:** `Page Layout Composer`, `Equalize Scaling…`, `Align Plot Origins` · `Order ▸`.
  - **Linked Sheets:** `Show Linked Sheets`, `Select Linked Sheets in Navigator`, `Go to Source Data`, `Go to Downstream ▸`.
  - **Window:** `Split Comparison ▸` (`Data + Graph`, `Data + Results`, `2-Up`), `Workspace Presets ▸`, `Cycle Pane`.
  - **Help:** `Cite CurveBook`, `Send Feedback`, Manual · `About CurveBook` *(Win/Linux)*.

### 3.2 Captioned-Group Uniform 2×N Swiss Grid Toolbar Band (`106 pt` Two-Row / `44 pt` Compact)

Sits on one Tier-1 card (`elevation_strip`) with `4 pt` top/bottom margin and keeps identical height across all sheet kinds (`V4.8`, `R36.3`):

- **3-Zone Pinned-Landmark Contract (`V4.8`, `V7.7`, Decision #3; `R36.2`, `R36.3`):** The band partitions into three spatially stable zones so learned outer landmark coordinates never shift across sheet switches or viewport resizes:
  1. **Left-pinned global landmarks (`LeftGlobal`):** `Home` (`1×2`: Home / Preferences), `File` (`2×2`, Col 0 paired splits: `Save ▾`, `Open` / `New ▾` Cyan, `Examples ▾`), `Undo` (`1×2`: Undo / Redo), and `Clipboard` (`2×2`, Col 0 paired splits: `Paste ▾`, `Copy` / `Clear ▾`, `Cut`).
  2. **One bounded contextual middle zone (`MiddleContextual`):** swaps as a single unit per sheet type (`DataStructured`, `DataMultipleVariables`, `InfoSheet`, `ResultSheet`, `GraphSheet`, `LayoutSheet`, or empty on `EmptyWorkspace`) for high-frequency sheet-level actions, never mutating on sub-selection (`I4.7`). Elastic whitespace sits strictly **after** `MiddleContextual`'s trailing divider so no open void is ever trapped inside the last middle group (`Import`, `Text`, etc.).
  3. **Right-pinned global landmarks (`RightGlobal`, identical width across all sheets):** `Export` (`2×2`, Col 0 paired splits: `Export ▾` Blue, `Preflight` / `Print ▾`, `Vision ▾`), `Pane` (`2×2`: `Navigator`, `Inspector` / `Linked Sheets`, `Split ▾`), and `Help` (`Search Ctrl+K` pill over `Cite`, `Help`, `About`). Whenever a clear elastic gap (`>= 24 pt`) opens between `MiddleContextual` and `RightGlobal`, a crisp `1 pt` pixel-snapped leading vertical divider (`tokens.divider`) anchors the left edge of `Export` (`| Export | Pane | Help`); when the toolbar narrows and the elastic gap collapses, the boundary collapses cleanly to **one** single `1 pt` divider (never a double line).
- **Uniform 2×N Swiss Grid & Unified Chrome Iconography (`V2.2`, `V4.8`, `V7.6`, `V7.7`, `V8.1`, `V8.2`, `V8.6`, `V8.7`, Decisions #1 & #3; `R36.3`):**
  - **One uniform icon size (`22 pt`) & zero inline button labels:** Every standard Tier-2 button renders at `22 pt` (`ICON_TOOLBAR_PT`) with zero `32 pt` tall anchors, zero `14 pt` inline-label buttons, and zero button text labels outside the `Aa` font glyph and the `Ctrl+K` / `⌘K` Search pill. Visible localized group captions, fast tooltips, the Tier-1 menu bar, and bilingual `Ctrl+K` carry labels.
  - **Strict 2-icon columns & usage-sorted layout:** Every column inside every standard Tier-2 group holds strictly **2 rows** with exact aligned vertical X edges (`±0.5 pt`, zero dangling 1-row columns), sorted by daily bench usage (top-left = #1 action, destructive `Delete` bottom-right of `Sheet`).
  - **Zero-width corner-pip pickers & Mode 2 paired split columns (`V7.6`):** Pure menu/picker buttons stay `36 × 36 pt` squares with a subtle bottom-right corner pip (`◢`, `0 pt` extra width). True split buttons pair vertically in matched `44 × 36 pt` (`28 pt` icon + `16 pt` chevron) columns with a tight `~2 pt` optical gap and hover-only hairline divider (WCAG 2.2 SC 2.5.8 **Equivalent** via right-click on the `28 × 36 pt` primary half, `Alt+Down`, menus, and `Ctrl+K`).
  - **Calm ~80% neutral color budget (`V2.2`):** Utility groups (`Home`, `Undo`, `Clipboard`, `Pane`, `Help`, `Insert`, `Text`) stay **100% neutral monochrome**. ONLY the 4 scientific workflow landmark roles carry Flexoki ink (`Cyan`: `New`, `+Sheet`, `Import`; `Purple`: `Analyze`, `Interpret`; `Orange`: #1 `Change` per sheet; `Blue`: `Export`).
  - **Unified Material Symbols Rounded `weight 500`:** `fill=0` Outlined at rest across toolbar, rails, tabs, footer, and dialogs; `fill=1` Filled strictly for `V8.7` selected/open states, paired with standardized `24×24` custom scientific SVGs (Phosphor retired).
- **Standard Two-Row (`106 pt` card, `114 pt` total) & Compact One-Row (`44 pt` card, `52 pt` total):** Standard mode pairs an `18 pt` caption lane with two `36 pt`-tall action rows (`4 pt` gap, `76 pt` body height, `12 pt` inter-group gutters); Compact mode auto-activates below `560 pt` window height or via Settings as one row of `36 × 36 pt` chevron-marked group pickers with `8 pt` dividers. Every control is command-backed (inapplicable outer landmarks disabled in place), with zero internal duplicates (`U10`).

| Sheet Context | `MiddleContextual` Groups (between `LeftGlobal` and `RightGlobal`) | Primary CTA (`I4.1` / `V2.3`) |
|---|---|---|
| **`EmptyWorkspace` / Launcher** | *(empty — outer landmarks disabled in place where inapplicable)* | **`New`** (`File`) |
| **`DataStructured`** | `Sheet (3×2) · Analysis (3×2) · Change (4×2) · Import (1×2)` | **`Analyze`** (`Analysis`) |
| **`DataMultipleVariables`** | `Sheet (3×2) · Analysis (3×2) · Change (2×2) · Data (3×2) · Import (1×2)` | **`Analyze`** (`Analysis`) |
| **`InfoSheet`** | `Sheet (3×2) · Change (1×2)` | **`+ Constant`** (`Change`) |
| **`ResultSheet`** | `Sheet (3×2) · Analysis (3×2) · Interpret (1×2) · Change (2×2)` | **`Parameters`** (`Analysis`) |
| **`GraphSheet`** | `Sheet (3×2) · Analysis (1×2) · Change (3×2) · Draw (1×2) · Insert (2×2) · Text (3×2)` | **`Export`** (`Export`) |
| **`LayoutSheet`** | `Sheet (3×2) · Change (2×2) · Arrange (1×2) · Insert (2×2) · Text (3×2)` | **`Export`** (`Export`) |

- **Usage-Sorted Group Contents:**
  - `LeftGlobal`: `Home` (`Home` / `Preferences`); `File` (`Save ▾`, `Open` / `New ▾` Cyan, `Examples ▾`); `Undo` (`Undo` / `Redo`); `Clipboard` (`Paste ▾`, `Copy` / `Clear ▾`, `Cut`).
  - `MiddleContextual`: `Sheet` (`+Sheet ▾` Cyan, `Rename`, `Transpose` on Data or `Duplicate` on Graph/Results/Layout/Info / `Note`, `Freeze`, `Delete`); `Analysis` (Data: `Analyze ▾` Purple, quick #1, quick #2 / `Apply Pipeline ▾`, `Transform` or `Clone`, `Normalize/Simulate ▾`; Graph: `Analyze ▾` Purple / `Change Data ▾`; Results: `Analyze ▾` Purple, `Parameters`, `Change Data` / `Recalculate ▾`, `Clone`, `Power`); `Change` (DataStructured: `Exclude ▾` Orange, `Sort ▾`, `Insert Col`, `Decimals` / `Convert Type`, `Prune/Sample ▾`, `Randomize`, `Format Points`; DataMV: `Exclude ▾` Orange, `Insert Col` / `Decimals`, `Format Points`; Graph: `Graph Type ▾` Orange, `Format Axes`, `Palette ▾` / `Format Points`, `Format Graph`, `Gridlines/Guides ▾`; Results: `Extract Table` Orange, `Decimals` / `Sort ▾`, `Clusters`; Layout: `Layout Composer` Orange, `Size ▾` / `Equalize`, `Format Image`; Info: `+ Constant` Orange / `- Constant`); `Data` (MV: `fx`, `Sort ▾`, `Recode` / `Extract/Transform`, `Sample ▾`, `Simulate`); `Import` (`Import ▾` Cyan / `Refresh Links`); `Interpret` (`Interpret` Purple / `Methods Report`); `Draw` (`Pairwise Brackets ▾` / `Shapes & Arrows ▾`); `Arrange` (`Align Origins` / `Order ▾`); `Insert` (`Text Box`, `Image` / `Equation` or `Grid Overlay`, `Link Constant`); `Text` (`Bold`, `Italic`, `Aa ▾` / `Underline`, `Align ▾`, `Color ▾`, 100% Neutral).
  - `RightGlobal`: `Export` (`Export ▾` Blue, `Preflight` / `Print ▾`, `Vision ▾`); `Pane` (`Navigator`, `Inspector` / `Linked Sheets`, `Split ▾`); `Help` (`Search Ctrl+K` pill / `Cite`, `Help`, `About`).
- **Zero Collapses at `1440×900` & `1280×800` + Width Collapse Order (`V4.7`, `V4.8`; `D18`):** Never wraps. Every group stays fully expanded across all sheet kinds at both `1440 × 900` and `1280 × 800` in both `en` and `de`. Below `1280 pt`, `MiddleContextual` collapses first (`Text` → `Insert/Write` → `Arrange` → `Draw` → `Import` → `Sheet` → `Data`/`Interpret`), followed only if still needed by `RightGlobal` (`Help` → `Pane` → `Export`) and `LeftGlobal` (`Clipboard` → `File`), into captioned pickers displaying an explicit dropdown chevron (`▾`) before merging into trailing **More ▾** (`⋯`). `Undo`, `Analysis`, and `Change` never spill to **More**.

---

## 4. Leading Dock: Project Navigator & Scoped Lineage ("Family")

### 4.1 Upper Pane — Project Navigator (`68%` default height, `240 pt` default, `180–380 pt`)

1. **Shared `32 pt` Panel Header** with collapse button, followed by `navigator.search_input` + clear (`×`) paired inline with a compact **Kind Filter dropdown** (`All`, `Data`, `Info`, `Results`, `Graphs`, `Layouts`).
2. **Organization Modes:** Five-Folder Category Mode (default: `Data Tables`, `Info`, `Results`, `Graphs`, `Layouts`) or Nested Pipeline Mode (`Data with Results`, folding derived `ResultSheet`s under their upstream `DataSheet`).
3. **Rows (`26 pt` height, `>= 24 pt` hit box):** Vector disclosure triangles + frameless sheet-kind icons + editable title + trailing badges (`Frozen`, `Color Tag`, `Warning/Unconverged`, never overlapped by scrollbars). Uses `active_bg` when focused, `selection_unemphasized_bg` otherwise. No per-folder Gallery launch icons. Each section ends with a muted inline `+ New <Kind>` row.
4. **Direct Manipulation:** Double-click/`F2` inline rename (cascading default titles), drag-reorder within section, drag `ResultSheet` onto compatible `DataSheet` to open `Retarget Analysis`.

### 4.2 Lower Pane — Scoped Lineage ("Family") (`32%` default height, `Cmd/Ctrl+Shift+L`)

Separated by a `1 pt` `divider` inside a `4 pt` (`8 pt` hit-slop) steady splitter (`68%` Navigator / `32%` lower pane by default, clamped to `30%–85%`, with `140 pt` Navigator and `96 pt` lower-pane temporary minimums that never overwrite the saved fraction; double-click resets to `68%`; persisted in `preferences.json` without clearing the active workspace preset; moves only on splitter drag, double-click, workspace preset apply, or window resize, never on sheet or scope change; collapses to header bar below `420 pt` window height without overwriting `family_open`) and styled as a **distinct secondary sub-pane** (`28 pt` header `family.header.toggle` with disclosure triangle, title, and count of linked sheets only — omitted when `0`; visually subordinate to the five primary sheet folders above, `D22` / `R10.65`). Beneath the header, a fixed `26 pt` scope line outside the scroll area displays `Links for <Title>` whenever a scope exists (even with `0` linked sheets): when the open sheet matches the scope, `<Title>` (`family.scope.target`) is a label; when browsing a different sheet, `<Title>` becomes a `Return to <Title>` button (`mode: "family"`) and `Use current sheet` (`family.scope.use_current`, `mode: "navigator"`) appears on the right, condensing to an icon button with the same accessible name and tooltip whenever the text label would leave `< 80 pt` for `<Title>`.

The scrollable list excludes the scoped sheet (no `Anchor` row) and renders two flat, non-indented groups — **`Sources`** (upstream, ordered by stage `Data -> Info -> Results -> Graphs`, furthest hop first, then Navigator order) and **`Used by`** (downstream, ordered by stage `Data -> Info -> Results -> Graphs -> Layouts`, nearest hop first, then Navigator order), hiding empty group headings and showing `No linked sheets` when neither has rows. Paired `Info` sheets are merged symmetrically via local `linked_data_sheets` adjacency and rendered once as normal rows (`36 pt` with a 1-line note/constants snippet and full tooltip, or `26 pt` if empty). Every row (`26 pt`, or `36 pt` for two-line Info/duplicate-title rows) retains its sheet-type icon (`V8.6`) and `N→` multi-source badge, opens via `sheet.select { mode: "family" }` without re-scoping (including `Data` sheets and double-clicks), marks the open sheet with a leading dot + semibold title + `selection_unemphasized_bg` fill (`V2.7`, no `active_bg` or accent bar), and exposes one rich tooltip on hover.

---

## 5. Center Stage: Multi-Mode Viewport & Overlays

Protected dock target operating in five mutually exclusive modes:

1. **Single-Sheet Mode (Default):** Active `DataSheet`, `InfoSheet`, `ResultSheet`, `GraphSheet`, or `LayoutSheet`.
2. **Split-Comparison Mode (`Cmd/Ctrl+\`):** Materialized `primary_sheet_id`/`secondary_sheet_id` (§2.4), draggable `1 pt` divider (`15%`–`85%` clamp; `40/60` default for `Data + Graph`, double-click resets), shared `32 pt` pane header (frameless icon + sheet-selector dropdown IS the pane title + borderless `Swap`/`Close`), `2 pt` top accent bar on focused pane, unified native renderers (no preview-grid fallbacks), and live two-way point brushing between Data/Residual grids and Graphs.
3. **Multi-Sheet Gallery (`View › Gallery` or footer `Gallery`):** Live-rendered preview grid with folder filter chips, thumbnail zoom slider, click-to-open, multi-card selection (`Shift`/`Cmd/Ctrl+Click`), and batch `Apply Style From`.
4. **Project Launcher Mode:** Shown when `total_sheet_count() == 0` or via `Home` (§8.1).
5. **Power & Sample Size Studio Mode:** Full-stage or large-modal study planner (§8.13).

**Non-Modal Overlays (`ZLayer::FloatingOverlay`):**
- **Floating Callout Notes (`FloatingNote`):** Draggable, collapsible cards pinned in logical `note_positions_pt`, clamped within the viewport.
- **Bottom-Edge Diagnostic & Clipping Banners (`28–36 pt`):** Docked flush at bottom edge for omitted missing rows (`[Show Rows] [Dismiss]`), clipped error bars/bands (`[Why?] [Fit Range]`), or read-only linked data regions (`[Go to Source] [Unlink to Edit]`).

---

## 6. Trailing Dock: Context-Sensitive Live Inspector & Studio Rail

Right-hand dock (`280 pt` default, `220–420 pt`; `Cmd/Ctrl+Shift+I`) aligned on the shared `32 pt` panel-header baseline. Displays mode + target title (`inspector_target_sheet_id`) + interactive **`Pinned`** toggle in Split Comparison (with one-click `Switch to <Sheet>` chip when `active_sheet_id` differs). Uses full-label borderless underline tabs (`2 pt` active underline), leading affirmative checkboxes, equal-width segmented tracks, series dropdowns with color dots, and dot-free escalation links (`Format Graph`, `Apply Style From`, `Format Axes`).

| Target Surface | Studio Mode | Sections / Tabs | Escalation Button |
|---|---|---|---|
| **`DataSheet` (`MultipleVariables`)** | **Variable & Formula Studio** | `Formula (fx)` (name, live `f(x)=` box, operand highlight, searchable variables & functions, signature card) · `Role & Levels` (type, missing summary, level recode/order) | `Manage All Variables` |
| **`DataSheet` (Structured)** | **Table & Selection Studio** | `Structure` (archetype, X/subcolumns, convert) · `Selection & Provenance` (linked-region actions, exclusion audit, selected-row graph overrides) | `Format Data Table` |
| **`InfoSheet`** | **Metadata & Hooks Studio** | `Referenced By` list of hot-linked analyses/annotations + typed format controls (`ISO Date`, `Number`, `Text`, `ORCID/DOI`) | `Open Hook Browser` |
| **`ResultSheet`** | **Interpret & Diagnostics** | `Assumptions` (`Pass`/`Review`/`Violated` checklist) · `Methods` (copyable publication methods paragraph & ARRIVE/ICMJE audit report) | `Edit Parameters (Cmd+Shift+P)` |
| **`GraphSheet` (Default)** | **Graph Inspector** | 5 underline tabs: `Data` · `Axes` · `Legend` · `Annotations` · `Canvas` *(plot-area fill planned: `R24.1`)* | `Format Graph` / `Apply Style From` |
| **`GraphSheet` (Single point clicked)** | **Data Point Drill-Back** | Source table, row #, coordinates, point override controls, `Exclude Point`, `Jump to Row in Data Table` | `Format Selected Point` |
| **`LayoutSheet`** | **Page Layout Composer** | `Page` (journal width presets, margins, DPI preflight) · `Grid & Align` · `Annotations` (`A, B, C` badges, hooked constants; scale bars planned: `R24.1`) | `Export Figure` |

---

## 7. Bottom Status, 11-Slot Navigation & Viewport Footer (`26 pt`)

Quiet borderless **Ghost Actions** on `surface_backdrop`. In Split Comparison, all readouts reflect the focused pane (command target, `I3.6`), and zoom shows the real scale (`I8.4`).

| Slot | Control | Behavior |
|---|---|---|
| `1` | **Navigator toggle** (`status.nav_toggle`) | `ui.navigator.toggle` |
| `2` | **Back, Forward** | Sheet-visit history steppers |
| `3` | **Gallery** (`status.gallery`) | `ui.gallery.toggle` |
| `4` | **Five kind buttons** (`Data`/`Info`/`Results`/`Graphs`/`Layouts`) | Per-kind MRU switch in focused pane (honoring §2.4 split non-duplication; disabled when 0 sheets) |
| `5` | **Permanent Sheet Selector** (`status.sheet_picker`) | Always shown; lists all sheets grouped by kind in Navigator order |
| `6` | **Link status** | Upstream provenance indicator (`link_green` / `link_red`) |
| `7` | **Context Readout** (`status.summary`) | Quick-Stats (`N`, `Excl`, `Mean`, `SD`, `SEM`, `Median`, `Range`/`Sum`, capped at `50,000` cells) on tables; pointer coords on canvases; selection count in Gallery |
| `8` | **Preview filter** | `ui.previewFilter.set` (`Normal`, CVD modes, `Grayscale Print`) |
| `9` | **Rulers** | `ui.rulers.toggle` (`GraphSheet`/`LayoutSheet` only) |
| `10` | **Zoom** | `−`, `Fit`/percentage menu, `+` (no slider; scoped to `GraphSheet`/`LayoutSheet`/Gallery) |
| `11` | **Inspector toggle** (`status.inspector_toggle`) | `ui.inspector.toggle` |

**Width Collapse Order (`1280 -> 640 pt`):** (1) Rulers hides; (2) Preview filter -> icon-only -> hides; (3) Quick-Stats -> `n · Mean · SD` -> `n`; (4) Five kind buttons merge into one dropdown; (5) Gallery hides; (6) Zoom -> `Fit`/percentage only; (7) Sheet selector truncates (full title in tooltip). Panel toggles, Back/Forward, Sheet selector, Link status, and Zoom readout on canvases never hide.

---

## 8. Surface-by-Surface Layout Contracts

### 8.1 Project Launcher (`Welcome`)
Centered card on `CenterStage` when `total_sheet_count() == 0` (docks collapsed, `Cancel` hidden). Left rail order: **`Open`** (`.curvebook`, `.cbtemplate`, `.pzfx`, `.prism`), **`Import`** (`.xlsx`, CSV/TSV/Clipboard, `.pzfx`, `.prism`, Plate/Tidy Reshape), **`New Data Table`** (default; 7 core archetypes in 2-column grid + collapsible `Additional table types` for `Parts of Whole`, conditional schema controls, schematic + auto-graph/info toggles), **`Sample Data`** (`SAMPLE_FIXTURES` browser), divider, **`Reuse an Analysis`** (2-tab `New from Template` + `Clone Pipeline`). Conditional schema controls adapt to all 8 archetypes (`XY`, `Column` with Unpaired/Paired/Summary design hint, `Grouped`, `Contingency` integer counts, `Survival` time + event/censor codes, `PartsOfWhole`, `MultipleVariables` variable count, `Nested` group × replicate subcolumns).

### 8.2 Virtualized Data Grid (`DataSheet`)
- **Performance & Virtualization:** Formats only visible `(row, flat_subcol)` cells (`<= 16.67 ms` at `1,000 × 1,000 = 1M` cells). Inline `TextEdit` commits once via `Session::execute` on `Enter`/`Tab`/blur using the pane's explicit `sheet_id`. Identical virtualized renderer in single and split panes.
- **Two-Tier Frozen Headers & Leading Columns:** Tier 1 holds editable column/group titles; Tier 2 holds subcolumn labels or `MultipleVariables` role chips (`Auto`, `NUM`, `CAT`, `LBL`, `FX=`) and is omitted when absent. Frozen leading `#` (`48 px`) + collapsible `Row Titles` (`112 px` / `34 px`, toggled in header context menu). Archetype badge lives in split-pane header alongside toolbar **Table Format**. Selecting cells highlights only selected cells and matching row/column headers.
- **Cell Styling & Provenance:** Contiguous `surface_content` plane with `1 pt` hairlines, subtle row striping, neutral `header_bg`, right-aligned `13 pt` numerals (runtime equal-digit width check), start-aligned text. Empty = missing; excluded (`Cmd/Ctrl+E` / `Cmd/Ctrl+Shift+E`) = muted italic strikethrough + corner reason indicator + tooltip. `LinkedDataRegion` draws a `2 px` color perimeter + source pill (`Go to Source`, `Re-import`, `Unlink`) with non-destructive read-only guard. Right-clicking selected rows offers `Style Selected Points on Graph`, `Show Row Titles on Graph`, `Reset to Dataset Style`, `Exclude Selected`.

### 8.3 Variable & Formula Studio + Bulk Manager (`MultipleVariables`)
- **Docked Formula Studio (`MvFormulaViewState`):** Editable name, monospace `f(x)=` bar with commit/cancel, inline AST/cycle banner, **live operand column highlighting**, searchable `Variables` and `Functions` pickers (row-wise + whole-column aggregators), and `64 pt` signature/NaN doc footer.
- **Bulk Variable Manager (`Manage Variables`):** Upper filterable master table (`Auto`, `Continuous`/`Categorical`/`Label` radios) + lower Categorical Level Inspector (`Total`/`Excluded` rows, inline rename/merge, `Alphabetical`/`Frequency`/`Custom` order + `Reference Level` pin).

### 8.4 Project Metadata (`InfoSheet`)
38% / 62% draggable split: left structured Constants Table (`Constant Name | Value | Type / Hook Badge` with `🔗 N` reference count); right rich-text Protocol & Experiment Notes editor.

### 8.5 Five-Stage Data Ingestion Wizard (`Import & Paste Special`)
`680 × 520 pt` modal with numbered tabs (`1. Source`, `2. Preview`, `3. Filter & Unstack`, `4. Placement & Reshape` incl. Transpose & Plate/Block $N \times M$ reshape, `5. Metadata`) and persistent bottom bar (`Save as Default`, `Reset Defaults`, `Cancel`, `Import`/`Paste`).

### 8.6 Reactive Transform & Schema Projection Modals
Non-destructive DAG nodes: `Transform Values / Concentrations` (standard/pharmacology/custom, `🔗` K hooks, zero-conc substitution, nonlinear error-bar policy), `Remove Baseline & Column Math`, Multivariable `Filter & Transform` (`Transform` · `Select Rows` with Variable-vs-Value/Variable predicates · `Select Columns`), and Multivariable `Extract & Rearrange` (`Target Table Format` · dynamic `Data Arrangement`).

### 8.7 Analysis Launcher, Disambiguation & Retargeting
- **`Analyze` (`640 × 460 pt`):** Focused search box + 58% categorized method tree (pre-expanding active archetype) + 42% dataset/variable checklist.
- **`DuplicateAnalysisPrompt`:** Offers `Edit Existing Analysis Parameters` vs `Create New Independent Analysis`.
- **`ChangeDataAnalyzed`:** Retargets an analysis to another compatible `DataSheet` and/or dataset selection atomically.

### 8.8 Statistical, GLM, Survival, PCA & Clustering Parameter Modals
- **Standard Anatomy:** Header with live **Resolved-Test Banner**, keyboard-navigable horizontal tabs (locked tabs show hover reason), progressive disclosure body with vector design schematics and declarative enablement predicates (`R1`–`R12`), and footer (`Method Reference`, `Cancel`, `Run`/`Update Analysis`); method settings carry over through each modal's own defaults, not a per-analysis Save as Default.
- **Multivariable `Data` Tab:** Prepended Tab 1 on `MultipleVariables` tables (`Available Variables` with role chips + cardinality-typed `Model Role Slots`).

| Analysis Family | Domain Tabs | Conditional Enablement Predicates (`R1`–`R12`) |
|---|---|---|
| **Two-Group & One-Way / RM / Mixed ANOVA** | `[Data] · Experimental Design · [Repeated Measures] · Multiple Comparisons · Options · Residuals` | **`R1`:** Complete tables enable RM ANOVA; incomplete matched tables switch to `REML` (`Kenward-Roger`/`Satterthwaite`). **`R1b`:** `REML` disables classical sphericity. **`R2`:** Nonparametric disables Gaussian equal-SD and selects Dunn's. **`R3`:** Control picker enabled only for Dunnett/control contrast. **`R4`:** Welch/nonparametric gates equal-variance diagnostics and unlocks Estimation Plot / Hodges-Lehmann. |
| **Multifactor (`N`-Way) ANOVA** | `Data · Model · Multiple Comparisons · Options · Residuals` | Hierarchical term checkboxes + live symbolic formula (`Y ~ A + B + A:B`) + Type I/II/III SS. |
| **Contingency ($\chi^2$ / Fisher)** | `Test & Calculations · Options` | **`R5`:** $2\times 2$ clinical stats disabled on $R\times C > 2\times 2$; Cochran-Armitage trend disabled on $2\times 2$. **`R6`:** Individual CI dropdowns enable only for checked effect sizes. |
| **Linear Regression & Correlation** | `Model & Comparison · Confidence & Range · Residuals` | **`R7`:** Correlation heatmap enabled only for all-pairs $\ge 2$ cols. **`R8`:** Subcolumn aggregation enabled only when subcolumns $> 1$. Includes `Switch to Nonlinear Regression`. |
| **GLM & Cox PH** | `Model · Reference Levels · Predictions · Compare · Options · Diagnostics · Residuals · Graphs` | **`R11`:** Poisson disables Gaussian $R$/normality and enables Deviance/Dispersion/Pseudo-$R^2$. **`R12`:** Single-predictor logistic S-curve enabled only for 1 continuous predictor. |
| **PCA / PCR & Clustering** | `Data · Options · Output · Graphs` | **`R10`:** Checking PCR unlocks Outcome picker and excludes it from predictors. Clustering exposes distance, linkage, direction, dendrogram, $k$ or automatic $k$, and under **Advanced** cut height, $k_{max}$ sweep, algorithm and consensus $k$. Scaling, $k_{min}$ and seed have no control. |
| **Kaplan-Meier Survival** | `[Data] · Model & Options · Multiple Comparisons` | Disables 2-group HR when $\ge 3$ groups; toggles log-log CIs. The Number-at-Risk table is toggled in the Graph Inspector. Censored ticks have no toggle. |

*(Global **`R9`**: Custom P-value precision spinners enable only when `PValueFormat::Custom` is active.)*

### 8.9 Nonlinear Curve Fitting Modal & Constant Hook Browser
- **`FitParamsViewState`:** `[Data] · Equation · Method & Weights · Compare · Constraints · Initial Values · Range & Interpolation · Confidence & Diagnostics`. Includes categorized built-in tree + `+ Custom Equation (Explicit / Implicit / ODE)`, live $\TeX$ preview + Model Guidance Card, unknown interpolation, parameter constraint table with `🔗` hooks, profile-likelihood vs asymptotic CIs, AICc/Extra-SS *F* comparison, weighting, and `ROUT`.
- **`Hook Constant` Browser:** 3-branch tree (`Info Constants`, `Analysis Constants & Equations` incl. live `Equation (TeX)`, `Document Metadata`) with `Unlink`, `Cancel`, `Link Constant`.

### 8.10 Multi-Tab Analysis Results Viewer (`ResultSheet`)
`32 pt` top bar (`Edit Parameters (Cmd/Ctrl+T)` pill + scrollable sub-sheet tabs + `⋯ +N` overflow) above optional diagnostics-only banner (`Open Interpret`). Two tab kinds: *Inferential Report Tabs* (collapsible sections, exact $P$ + stars, `??? (ambiguous)` markers, blank cells for unreached median survival) and *Plot-Ready Derived Matrix Tabs* (`Residuals`, `PC Scores`, `Interpolated Unknowns`, etc. — directly graphable, chainable, and rectangular-copyable to live `EmbeddedResultTable`).

### 8.11 Graph Canvas, Type Switcher & Formatting Modals (`GraphSheet`)
- **Canvas & `Fit` Zoom Contract:** Centered aspect-ratio paper frame on `canvas_mat` with optional rulers and hover-only selection chrome. Opens in **`Fit`** mode (auto-recomputing on resize/split drag, independently per split pane); any manual zoom exits `Fit` until re-selected (`I4.6`). Rich hover tooltips show exact source table/row/value or colorbar value. Supports Pairwise Brackets & Piepho CLD, Dual-Axis Estimation Plots, X-axis-synchronized KM Number-at-Risk tables, and live $\TeX$ Model Equations.
- **`Change Graph Type` / `Create New Graph`:** Family selector + category sub-tabs + vector thumbnails + adaptive `Summary & Error` / MV channel pickers + live preview.
- **`Format Graph` (3 context schemas, with `Change Graph Type`/`Format Axes` cross-jumps + `Cancel`/`Apply`/`OK`):**
  1. *Series-Based:* Scope bar (`Dataset v`, `< >`, `Apply Globally`), composable layer checkboxes (Bars/Boxes, Symbols + alpha, Error Bars, Lines/Curves, Area/CI fill), z-order, Left/Right Y, `Series & Arrangement` (`Interleaved`/`Stacked`/`Superimposed`/`Separated`), and Value Annotations.
  2. *Multivariable Channel & Layer:* `Axis Variables` · `Data Objects` (Layer list: Symbols with Uniform/Continuous/Categorical sizing + out-of-range clamp/omit, Connecting Lines, Confidence Ellipses, Convex Hulls, Dendrogram) · `Legends`.
  3. *Matrix / Heatmap:* `Color Mapping` · `Labels` (incl. `0°/45°/90°` vertical headers) · `Gaps & Borders` · `Legend` (2D categorical aggregation, 3-stop diverging, `'×'` missing marker planned post-Beta).
- **`Format Axes`:** `Frame & Origin` (framing presets, `Origin Placement`) + `X` / `Left Y` / `Right Y` (scales, 2/3-segment breaks, `🔗` hooked range/ticks, Categorical Axis Guard, `Additional Ticks / Thresholds & Shaded Zones`) + `Titles & Typography`.

### 8.12 Composite Page Layout Composer (`LayoutSheet`)
Physical page bounds (`mm`/`in`), margin/bleed guides, live-linked `GraphSheet` panels, `EmbeddedResultTable`, `EmbeddedImage`, text/$\TeX$ callouts, `layout.equalizeScaling`, and z-order (vector scale bars planned: `R24.1`). Dragging snaps outer bounds and inner plot-axis frames (`0.1 pt`); double-clicking a panel drills into its source `GraphSheet` with a `Return to Layout` breadcrumb.

### 8.13 Power & Sample Size Studio (`PowerWizard`)
Persistent `36 pt` 4-step bar (`1. Experiment Design -> 2. Effect Size -> 3. Alpha & Power -> 4. Results & Sensitivity`). Stage 1 offers design cards and a `Calculate with α/Power Defaults →` shortcut that stays disabled until an expected effect size is entered (or when solving for minimum detectable effect). Stage 2 starts with a blank effect-size input (clearing automatically when switching to a different effect-measure family) alongside optional pilot inputs and explicit Cohen benchmarks; methodological defaults remain $\alpha = 0.05$ and target power $0.80$. Stage 4 pairs 65% results tabs (`Summary & Narrative`, interactive `Power Curve`, `Sensitivity Table`, `Design Analysis`) with a 35% live parameter sidebar.

### 8.14 Publication Export, Print & Preferences Modals
- **Unified `Export Figure` (`ExportFigure`):** Single entry point from `File › Export › Export Figure` and Graph/Layout toolbars. Controls: `Target Scope`, `Format` (`PDF`, `SVG`, `EMF`, `PNG`, `TIFF`), `Physical Width` (journal presets `85/114/174 mm` or custom), `DPI` (`300`/`600`/`1200`), `Color Space`, `Background`, `TIFF Compression`. Vector formats disable raster-only controls; non-alpha formats disable transparent background.
- **`Application Preferences`:** Four sidebar categories: `General`, `Appearance`, `Language`, and `Keyboard Shortcuts` (conflict-checked, persisted in `preferences.json`).

---

## 9. Geometry Tokens, Attributed Reuse & Verification Gates

### 9.1 Canonical Geometry & Typography Tokens (`1.0x` Logical `pt`)

| Token | Logical Value | Scaling & Ergonomic Rule |
|---|---|---|
| `chrome.app_bar_h` | `28 pt` (`0 pt` macOS) | In-window 10-menu bar on Win/Linux (`142 pt` std / `80 pt` compact top chrome); `0 pt` on macOS native `NSMenu` |
| `chrome.top_strip_h` | `38 pt` (macOS) | Merged title strip (`152 pt` std / `90 pt` compact top chrome): traffic lights + centered title + `•` (`V3.7`) |
| `chrome.card_margin` | `4 pt` (`space_xs`) | Backdrop margin above and below toolbar card |
| `chrome.action_strip_h` | `106 pt` std / `44 pt` compact | Captioned Uniform 2×N Swiss Grid toolbar card (`114 pt` / `52 pt` total; `36 × 36 pt` uniform cells, `44 × 36 pt` Mode 2 paired split columns; constant across contexts, `V4.8`) |
| `chrome.compact_toolbar_max_h` | `560 pt` | Auto-switch window height threshold for compact one-row toolbar (`V4.8`) |
| `chrome.panel_header_h` | `32 pt` | Shared top header baseline across Navigator, Split panes, and Trailing Studio with `1 pt` bottom `divider` |
| `chrome.status_bar_h` | `26 pt` | Single-line footer with ghost controls and aligned numerals |
| `dock.navigator_w` | `240 pt` (`180–380 pt`) | Narrows to `180 pt` before collapsing to `36 pt` rail (§2.3) |
| `dock.inspector_w` | `280 pt` (`220–420 pt`) | Narrows to `220 pt` before collapsing to `36 pt` rail (§2.3) |
| `split.center_preferred_w` / `min_horizontal_w` | `760 pt` / `720 pt` | Evaluated on settled logical center area: `760 pt` narrows/collapses docks; `720–759 pt` compact horizontal; `< 720 pt` vertical (`H >= 520`) or compact flip (§2.3) |
| `dock.splitter_w` | `4 pt` (`8 pt` hit slop) | Unpainted at rest (`1 pt` `divider` on hover, accent dragging; `divider` at rest in `HighContrast`, `V4.5`) |
| `grid.row_h` / `header_h` | `24 pt` / `24+24 pt` | Default cells `24 × 48+ pt`; standalone controls `>= 24 × 24 pt` (`>= 28 × 28 pt` on toolbars); Tier 2 (`+24 pt`) only when replicates/roles exist |
| `scroll.bar_thickness` | `10 pt` (`12 pt` hover) | Overflow-only muted gutter; **never overlaps controls or row badges** |
| `font.ui_body` / `ui_small` | `13 pt` / `11.5 pt` | System SFNT via `fontdb` (`memmap` off) + CJK/symbol fallback (zero bundled fonts) |
| `icon.toolbar` / `icon.inline` | `22 pt` / `16 pt` | Single uniform Tier-2 toolbar icon size (`22 pt`, zero `32 pt`/`14 pt` toolbar icons) / inline & rail icons (`design-language.md` V8.1) |
| `type.line_height_body` | `18 pt` | Multi-line body text (`design-language.md` §5) |
| `font.grid_numeral` | `13 pt` | Runtime ASCII `'0'..='9'` advance check: primary sans when equal-width, else uniform-digit sans / cap-matched monospace |

### 9.2 Theme & Semantic Color Tokens
Colour, surface tiers, contrast, and figure palettes are specified solely in [`../design-language.md`](../design-language.md) (§2, §3, §10).

### 9.3 Attributed Upstream Adaptation & Clean-Room Rewrite Boundaries
Per [`../clean-room.md`](../clean-room.md#attributed-vectorcraft-source-reuse), exact provenance lives in [`../../ATTRIBUTION.md`](../../ATTRIBUTION.md) and [`../../NOTICE`](../../NOTICE):
- **Direct Pure-`egui` Adaptations:** standalone `egui 0.38` widget primitives (`toggles`, `buttons`, `labels`, `panel_chrome`, `wheel_stream`), responsive top-bar fitting (`fit_right_group`), and AccessKit scrollbar non-overlap gate.
- **Clean-Room CurveBook Rewrites:** scrubbable unit spinners (`mm`/`in`/`pt`) over `Session::execute`, `GeometryStamp` screenshot sync, CJK `Event::Ime` composition, and conflict-checked shortcut rebinding over `UI_COMMANDS` + `preferences.json`.

### 9.4 Mandatory Layout Verification Gates

1. **Pixel-to-Hit-Box & Modal Backdrop (`verify_pixel_to_hit_box_parity`):** Non-zero visible bounds matching CPU-rasterized pixels across `Light`/`Dark`/`HighContrast` and `1.0x`–`3.0x` HiDPI, with `100%` `ZLayer::ModalBackdrop` outside click/wheel capture.
2. **Scrollbar, Non-Overlap & WCAG 2.2 SC 2.5.8 Target Size (`verify_egui_frame_parity` in [`driver/mod.rs`](../../crates/ui-egui/src/egui_shell/driver/mod.rs), [`zz_overlap_probe.rs`](../../crates/ui-egui/tests/ui_shell_suite/zz_overlap_probe.rs)):** Zero `Role::ScrollBar` intersections and zero same-layer clickable chrome overlaps across `640×420`–`1920×1080`. Standalone controls meet `>= 24 × 24 pt` (or **Spacing**); `gridcell`s (`24×48+ pt` default), `Role::Splitter` sashes (**Spacing**/**Equivalent**), canvas grips (**Equivalent** via Inspector numeric fields), and `16 × 36 pt` Mode 2 compact toolbar split chevrons (`toolbar.*.options` / `toolbar.paste_special`, **Equivalent** via right-click on the `28 × 36 pt` primary half, `Alt+Down`, Tier-1 menus, and `Ctrl+K`; still gated at `>= 15.5 × 27.5 pt`) are the sole narrowly scoped exclusions from the standalone-button box assertion.
3. **Text Fitting, Symbols & Ellipsis:** Zero unclipped text bleed across active LTR/CJK locales; required UI/scientific glyph coverage (`→ ▾ ● ✓ ± ≤ ≥ μ χ²`); ellipsized labels expose full text via tooltip and accessible name.
4. **1M-Cell 60-FPS Virtualization:** `<= 16.67 ms` steady-state frame time and `<= 50 ms` input-to-paint latency (`1.0x`/`2.0x` DPI).
5. **Clean-Room & Brand Gate (`cargo xtask brands && cargo xtask cleanroom && cargo xtask assets`):** Zero competitor marks, zero unattributed assets, zero bundled fonts.
6. **Visual System, Split Targeting & `WorkflowRun` Proofs:** `panel_header_baseline_parity`, `split_targeting_parity` (all rows of §2.4), `split_unified_datagrid_parity`, and the five-stage `WorkflowRun` dose-response split acceptance proof.
7. **Region Control Budgets & Uniqueness (`RegionBudgets` & `U10`):** `RegionBudgets::top_chrome` and `RegionBudgets::status_footer` budget catalogue controls (10-menu bar, captioned toolbar band, 11-slot footer) while `check_duplicate_workspace_controls` enforces zero internal toolbar duplicates and tight workspace ceilings on `Navigator`, `CenterStage`, `Inspector`, `DropdownMenu`, and `ModalDialog`.

---

## 10. Visual Design Rules

Visual rules (spacing, typography, radii/strokes, controls, icons, motion, visual review checklist) are specified solely in [`../design-language.md`](../design-language.md). This spec covers shell regions, breakpoints, and per-surface layout.
